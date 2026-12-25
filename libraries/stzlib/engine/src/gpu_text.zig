//! stz_gpu text pipeline -- GR2 of SOFTANZA_GRAPHICS_PLAN.md.
//!
//! THE three-stage pipeline the plan mandates, one engine entry serving
//! every renderer (GPU batch and SVG emitter alike), so the two backends
//! cannot disagree about where letters sit:
//!
//!   1. SheenBidi  -- UAX#9: the paragraph is split into VISUAL-ORDER runs
//!                    with embedding levels (mixed RTL/LTR handled here).
//!   2. HarfBuzz   -- OpenType shaping per run: Arabic contextual joining,
//!                    mandatory ligatures (lam-alef), GSUB/GPOS. Codepoints
//!                    go in; positioned GLYPH IDS come out. Shaping is run
//!                    with full-paragraph context (item offset/length), so
//!                    joining sees its neighbors even across run edges.
//!   3. stb_truetype -- rasterization BY GLYPH ID (exactly what a shaper
//!                    outputs; stb never sees codepoints).
//!
//! Everything here is CPU-side: fonts and layout work with NO device --
//! the SVG tier and CI shape Arabic without a GPU. Per-codepoint Arabic
//! is WRONG, not degraded (the plan's words); this file is why the
//! library never has to do it.
//!
//! Scale contract: HarfBuzz positions are computed at scale size_px*64
//! against the face's units-per-em and divided out to px (1/64 px
//! precision). Glyph rasters use px = size / upem -- the SAME em->px
//! mapping -- so metrics and bitmaps agree.
//!
//! WHO READS THE FONT FILE: HarfBuzz, and nobody else (since 2026-12-25,
//! RADAR-USB2SHELL-01 (a)). stb_truetype says of itself "do not use this on
//! untrusted font files": it follows the file's offsets unchecked, and an
//! altered font ended the program or read outside its memory. HarfBuzz checks
//! every table before it reads it, so the outlines come from HarfBuzz, and
//! stb_truetype only fills shapes this module hands it.
//!
//! Single-line contract (GR2a): layout covers the FIRST paragraph of the
//! text (up to a paragraph separator); line breaking is a later, workload-
//! justified increment. Baseline at y=0, x advancing right; glyph y is the
//! HarfBuzz y-offset (positive up, as HarfBuzz reports it).
//!
//! Threading: single-threaded by contract, like the whole bridge.

const std = @import("std");

const c = @cImport({
    @cInclude("hb.h");
    @cInclude("hb-ot.h");
    @cInclude("SheenBidi/SheenBidi.h");
    @cInclude("stb_truetype.h");
});

const alloc = std.heap.c_allocator;

pub const OK: i32 = 0;
pub const STALE: i32 = 2;
pub const BAD_ARG: i32 = 3;

// ---------------------------------------------------------------- font table
// Gen-keyed like every other handle table in this DLL. CPU-side resources:
// no VRAM budget, explicit Free only (fonts are few and long-lived).

const FontSlot = struct {
    data: []u8 = &.{}, // owned copy of the font file bytes
    blob: ?*c.hb_blob_t = null,
    face: ?*c.hb_face_t = null,
    font: ?*c.hb_font_t = null,
    outline: ?*c.hb_font_t = null, // the face at one unit per font unit: glyph outlines and boxes
    cff: bool = false, // cubic outlines (CFF); else quadratic (glyf)
    upem: u32 = 0,
    gen: u32 = 1,
    live: bool = false,

    // THE FALLBACK CHAIN (GR2c). One font rarely covers all scripts: Segoe
    // UI carries Latin, Greek, Cyrillic and Arabic and has NO Korean, so
    // five codepoints of "안녕하세요" shape to .notdef and draw as five
    // hollow boxes -- silently, since nothing counted them. A font may
    // name fonts to ask when it cannot answer; the chain is ordered and
    // the primary is always asked first.
    //
    // Fixed-size on purpose: a chain is 2-4 fonts in every real use (text,
    // a CJK face, an emoji face), and a fixed array keeps a FontSlot
    // copyable and frees no memory on a Free path that already exists.
    fallbacks: [MAX_FALLBACK]i64 = @splat(0),
    n_fallbacks: u8 = 0,
};

pub const MAX_FALLBACK: usize = 8;

var fonts: std.ArrayList(FontSlot) = .{};

fn makeId(slot: usize, gen: u32) i64 {
    return (@as(i64, gen) << 32) | @as(i64, @intCast(slot + 1));
}

fn slotOf(id: i64) ?usize {
    const idx = id & 0xffff_ffff;
    if (idx <= 0 or idx > @as(i64, @intCast(fonts.items.len))) return null;
    const slot: usize = @intCast(idx - 1);
    const gen: u32 = @intCast((id >> 32) & 0xffff_ffff);
    if (!fonts.items[slot].live or fonts.items[slot].gen != gen) return null;
    return slot;
}

/// NAME A FONT TO ASK when this one cannot answer. Ordered: the first
/// fallback that covers a codepoint wins. Refused, by returning BAD_ARG,
/// for an unknown or stale id, for a font naming ITSELF (which would make
/// coverage a loop), and for a chain already at its limit -- a refusal
/// that says which, rather than a chain that silently did not grow.
pub fn fontAddFallback(font_id: i64, fb_id: i64) i32 {
    const slot = slotOf(font_id) orelse return STALE;
    if (slotOf(fb_id) == null) return BAD_ARG;
    if (fb_id == font_id) return BAD_ARG;
    const s = &fonts.items[slot];
    if (s.n_fallbacks >= MAX_FALLBACK) return BAD_ARG;
    var i: usize = 0;
    while (i < s.n_fallbacks) : (i += 1) {
        if (s.fallbacks[i] == fb_id) return OK; // already there: idempotent
    }
    s.fallbacks[s.n_fallbacks] = fb_id;
    s.n_fallbacks += 1;
    return OK;
}

pub fn fontFallbackCount(font_id: i64) i32 {
    const slot = slotOf(font_id) orelse return -1;
    return @intCast(fonts.items[slot].n_fallbacks);
}

pub fn fontClearFallbacks(font_id: i64) i32 {
    const slot = slotOf(font_id) orelse return STALE;
    fonts.items[slot].n_fallbacks = 0;
    return OK;
}

fn hasTable(face: ?*c.hb_face_t, comptime tag: *const [4]u8) bool {
    const b = c.hb_face_reference_table(face, std.mem.readInt(u32, tag, .big));
    defer c.hb_blob_destroy(b);
    return c.hb_blob_get_length(b) > 0;
}

/// Load a font from memory (TTF/OTF bytes): one font, not a collection, with a
/// character map, its metrics and outlines of one of the two kinds.
/// Returns a gen-keyed id, 0 on refusal.
pub fn fontLoad(bytes: []const u8) i64 {
    if (bytes.len < 12) return 0;
    const copy = alloc.dupe(u8, bytes) catch return 0;

    const blob = c.hb_blob_create(copy.ptr, @intCast(copy.len), c.HB_MEMORY_MODE_READONLY, null, null);
    const face = c.hb_face_create(blob, 0);
    const quad = hasTable(face, "glyf") and hasTable(face, "loca");
    const cff = !quad and hasTable(face, "CFF ");
    const whole = !std.mem.eql(u8, copy[0..4], "ttcf") and (quad or cff) and
        hasTable(face, "cmap") and hasTable(face, "head") and hasTable(face, "hhea") and hasTable(face, "hmtx");
    if (!whole or c.hb_face_get_glyph_count(face) == 0) {
        c.hb_face_destroy(face);
        c.hb_blob_destroy(blob);
        alloc.free(copy);
        return 0;
    }
    const font = c.hb_font_create(face);

    var slot: usize = fonts.items.len;
    for (fonts.items, 0..) |s, i| {
        if (!s.live) {
            slot = i;
            break;
        }
    }
    if (slot == fonts.items.len) {
        fonts.append(alloc, .{}) catch {
            c.hb_font_destroy(font);
            c.hb_face_destroy(face);
            c.hb_blob_destroy(blob);
            alloc.free(copy);
            return 0;
        };
    }
    const s = &fonts.items[slot];
    s.data = copy;
    s.blob = blob;
    s.face = face;
    s.font = font;
    s.upem = c.hb_face_get_upem(face);
    s.outline = c.hb_font_create(face); // its scale is the upem: one unit is one font unit
    s.cff = cff;
    s.live = true;
    return makeId(slot, s.gen);
}

pub fn fontFree(id: i64) i32 {
    const slot = slotOf(id) orelse return STALE;
    const s = &fonts.items[slot];
    if (s.font) |f| c.hb_font_destroy(f);
    if (s.outline) |f| c.hb_font_destroy(f);
    if (s.face) |f| c.hb_face_destroy(f);
    if (s.blob) |b| c.hb_blob_destroy(b);
    alloc.free(s.data);
    s.data = &.{};
    s.font = null;
    s.outline = null;
    s.face = null;
    s.blob = null;
    s.live = false;
    s.gen +%= 1;
    return OK;
}

pub fn fontGlyphCount(id: i64) f64 {
    const slot = slotOf(id) orelse return -1;
    return @floatFromInt(c.hb_face_get_glyph_count(fonts.items[slot].face));
}

/// The top of a character's box above the baseline, in pixels at a size: gui_font.zig reads the 'x' for RmlUi's
/// x-height. Null when the id is stale or the font has no such character.
pub fn charTop(id: i64, cp: u32, size_px: f64) ?f64 {
    const slot = slotOf(id) orelse return null;
    const s = &fonts.items[slot];
    var gid: c.hb_codepoint_t = 0;
    if (c.hb_font_get_nominal_glyph(s.outline, cp, &gid) == 0 or gid == 0) return null;
    var e: c.hb_glyph_extents_t = undefined;
    if (c.hb_font_get_glyph_extents(s.outline, gid, &e) == 0) return null;
    return @as(f64, @floatFromInt(e.y_bearing)) * emScale(s, size_px);
}

fn emScale(s: *const FontSlot, size_px: f64) f32 {
    return @as(f32, @floatCast(size_px)) / @as(f32, @floatFromInt(s.upem));
}

// ---------------------------------------------------------------- outlines, read by HarfBuzz
//
// Each glyph's outline as stb_truetype's own vertices, in whole font units, rounded down as stb rounded the middle of
// two control points. Against stb reading the same files (`fuzz_media font-compare`, 347 fonts of Windows, 137,026
// glyphs at 24 px, 2026-12-25): 99.6% the same to the pixel. The few apart are mostly glyphs whose left edge is not
// their declared left bearing: HarfBuzz puts them at the bearing, as TrueType asks, and stb did not.

const Pen = struct { v: std.ArrayList(c.stbtt_vertex) = .{}, failed: bool = false };

fn unit(x: f32) i16 {
    if (!(x > -32768.0)) return -32768; // and a NaN
    if (x >= 32767.0) return 32767;
    return @intFromFloat(@floor(x));
}
fn put(p: ?*anyopaque, kind: u8, x: f32, y: f32, cx: f32, cy: f32, cx1: f32, cy1: f32) void {
    const pen: *Pen = @ptrCast(@alignCast(p.?));
    if (pen.v.items.len >= 1 << 20) pen.failed = true; // no glyph is a million strokes
    if (pen.failed) return;
    pen.v.append(alloc, .{ .x = unit(x), .y = unit(y), .cx = unit(cx), .cy = unit(cy), .cx1 = unit(cx1), .cy1 = unit(cy1), .type = kind, .padding = 0 }) catch {
        pen.failed = true;
    };
}
const DF = ?*c.hb_draw_funcs_t;
const DS = [*c]c.hb_draw_state_t;
fn penMove(_: DF, p: ?*anyopaque, _: DS, x: f32, y: f32, _: ?*anyopaque) callconv(.c) void {
    put(p, 1, x, y, 0, 0, 0, 0);
}
fn penLine(_: DF, p: ?*anyopaque, _: DS, x: f32, y: f32, _: ?*anyopaque) callconv(.c) void {
    put(p, 2, x, y, 0, 0, 0, 0);
}
fn penQuad(_: DF, p: ?*anyopaque, _: DS, cx: f32, cy: f32, x: f32, y: f32, _: ?*anyopaque) callconv(.c) void {
    put(p, 3, x, y, cx, cy, 0, 0);
}
fn penCubic(_: DF, p: ?*anyopaque, _: DS, cx: f32, cy: f32, cx1: f32, cy1: f32, x: f32, y: f32, _: ?*anyopaque) callconv(.c) void {
    put(p, 4, x, y, cx, cy, cx1, cy1);
}
var pen_funcs: DF = null;

/// A glyph's outline; the caller frees it with alloc. Empty for a glyph with no ink or an unknown one.
pub fn glyphVertices(font_id: i64, gid: u32) ![]c.stbtt_vertex {
    const slot = slotOf(font_id) orelse return error.StaleFont;
    if (pen_funcs == null) {
        const f = c.hb_draw_funcs_create();
        c.hb_draw_funcs_set_move_to_func(f, penMove, null, null);
        c.hb_draw_funcs_set_line_to_func(f, penLine, null, null);
        c.hb_draw_funcs_set_quadratic_to_func(f, penQuad, null, null);
        c.hb_draw_funcs_set_cubic_to_func(f, penCubic, null, null);
        c.hb_draw_funcs_make_immutable(f);
        pen_funcs = f;
    }
    var pen = Pen{};
    errdefer pen.v.deinit(alloc);
    c.hb_font_draw_glyph(fonts.items[slot].outline, gid, pen_funcs, &pen);
    if (pen.failed) return error.TooLarge;
    return pen.v.toOwnedSlice(alloc);
}

/// Widen a box to hold a quadratic outline: its points, and where a curve turns between them.
fn holdQuads(b: *[4]i32, verts: []const c.stbtt_vertex) void {
    var px: f32 = 0;
    var py: f32 = 0;
    for (verts) |v| {
        const x: f32 = @floatFromInt(v.x);
        const y: f32 = @floatFromInt(v.y);
        var xs = [2]f32{ x, x };
        var ys = [2]f32{ y, y };
        if (v.type == 3) {
            xs[1] = turn(px, @floatFromInt(v.cx), x);
            ys[1] = turn(py, @floatFromInt(v.cy), y);
        }
        for (xs) |q| {
            b[0] = @min(b[0], @as(i32, @intFromFloat(@floor(q))));
            b[2] = @max(b[2], @as(i32, @intFromFloat(@ceil(q))));
        }
        for (ys) |q| {
            b[1] = @min(b[1], @as(i32, @intFromFloat(@floor(q))));
            b[3] = @max(b[3], @as(i32, @intFromFloat(@ceil(q))));
        }
        px = x;
        py = y;
    }
}
/// where a quadratic a, k, z turns on one axis; z when it does not turn between its ends
fn turn(a: f32, k: f32, z: f32) f32 {
    const d = a - 2 * k + z;
    if (d == 0) return z;
    const t = (a - k) / d;
    if (!(t > 0 and t < 1)) return z;
    return (1 - t) * (1 - t) * a + 2 * (1 - t) * t * k + t * t * z;
}

/// The box of a glyph in font units, x0 y0 x1 y1: the one the font declares, widened to what is really drawn (a font
/// whose box is smaller than its glyph stopped stb's filler on an assertion); or for a CFF glyph, which declares none,
/// the box of its points.
fn glyphBox(s: *const FontSlot, gid: u32, verts: []const c.stbtt_vertex) [4]i32 {
    if (!s.cff) {
        var e: c.hb_glyph_extents_t = undefined;
        if (c.hb_font_get_glyph_extents(s.outline, gid, &e) == 0) return @splat(0);
        var d = [4]i32{ e.x_bearing, e.y_bearing +| e.height, e.x_bearing +| e.width, e.y_bearing };
        holdQuads(&d, verts);
        return d;
    }
    if (verts.len == 0) return @splat(0);
    var b = [4]i32{ verts[0].x, verts[0].y, verts[0].x, verts[0].y };
    for (verts) |v| {
        const pts = [_][2]i32{ .{ v.x, v.y }, .{ v.cx, v.cy }, .{ v.cx1, v.cy1 } };
        for (pts[0..if (v.type == 4) 3 else 1]) |q| {
            b = .{ @min(b[0], q[0]), @min(b[1], q[1]), @max(b[2], q[0]), @max(b[3], q[1]) };
        }
    }
    return b;
}

// ---------------------------------------------------------------- layout

pub const Glyph = struct {
    gid: u32,
    // WHICH FONT ANSWERED. The gid is meaningless without it -- gid 47 is a
    // different letter in every face -- and the atlas is keyed by (font,
    // gid, size), so a fallback glyph rasterizes from ITS font or from the
    // wrong one. Equal to the layout's own font unless the chain was used.
    font: i64 = 0,
    x: f64, // pen position + x-offset, px, visual left-to-right -- the DRAW x
    y: f64, // y-offset from baseline, px (positive up, HarfBuzz convention)
    cluster: u32, // BYTE index into the utf8 input: the cluster's FIRST byte
    // --- the reversibility fields (§0 of SOFTANZA_GUI_PLAN.md) ---------
    // x is the draw position and carries the mark x-offset, so it is NOT
    // the hit-test box. pen/adv are: the glyph occupies [pen, pen+adv).
    pen: f64, // pen position, px, before this glyph's offset
    adv: f64, // x-advance, px
    cl_end: u32, // BYTE index one past the cluster's last byte
    level: u8, // UAX#9 embedding level of the glyph's run; odd = RTL
};

pub const Layout = struct {
    glyphs: []Glyph,
    width: f64, // total advance, px
    run_count: usize, // visual runs (bidi witness: "abc عربي xyz" = 3)
    // --- vertical metrics, px (y grows DOWN from the baseline at 0) -----
    ascender: f64, // distance ABOVE the baseline, positive
    descender: f64, // distance BELOW the baseline, positive
    line_gap: f64,
    para_rtl: bool, // the paragraph's own base direction (UAX#9 base level)
    // --- THE INK, not the em box (DN12). The union of the shaped glyphs'
    // extents: how far above the baseline the highest ink reaches and how
    // far below the lowest, both positive, px. A capital's ink_bottom is
    // 0; the em box's descender is not, and a renderer that centres the
    // em box sits every capital low by half that gap -- measured at
    // +0.6px for 11px type and +1.6px at 28px. ink_top of "H" IS the cap
    // height, read from the font rather than guessed at 0.7em.
    // THE COLUMN'S EXTENT when the flow is vertical: the distance the pen
    // travelled DOWN, as `width` is the distance it travelled right. Zero
    // for horizontal text, so a caller reading it can tell which it got.
    height: f64 = 0,
    vertical: bool = false,
    // WHAT THE CHAIN DID, so a caller is never guessing. fallback_glyphs is
    // how many glyphs came from a font other than the one asked; notdef is
    // how many the WHOLE chain could not answer and which will draw as a
    // box. A record that drops counts what it dropped.
    fallback_glyphs: u32 = 0,
    notdef_glyphs: u32 = 0,
    ink_top: f64,
    ink_bottom: f64,
    // --- WHAT JUSTIFICATION DID (GR2e), so a caller never has to guess
    // whether a line was stretched or merely fitted. justified is true only
    // when a target was given AND reached; kashidas is how many tatweels
    // were inserted to reach it; space_stretch is the px added to EACH
    // inter-word space to close what the tatweels could not. A line that
    // was already wide enough comes back justified=false with both at zero,
    // which is the honest answer: nothing was done to it.
    justified: bool = false,
    kashidas: u32 = 0,
    space_stretch: f64 = 0,

    pub fn deinit(self: *const Layout) void {
        alloc.free(self.glyphs);
    }

    pub fn lineHeight(self: *const Layout) f64 {
        return self.ascender + self.descender + self.line_gap;
    }
};

var shape_buf: ?*c.hb_buffer_t = null; // reused; single-threaded contract

/// Shape ONE bidi run (a byte range of `utf8` with full-text context) and
/// append positioned glyphs, advancing the pen.
/// Fill cl_end for one run's glyphs. Within a run HarfBuzz clusters are
/// monotonic in LOGICAL order, so the byte a cluster ends at is the next
/// DISTINCT cluster value logically after it -- the next entry FORWARD in
/// an LTR run's array, and the next entry BACKWARD in an RTL one, because
/// RTL glyphs come out visually, i.e. logically reversed. The logically
/// last cluster ends at the run's end.
fn fillClusterEnds(slice: []Glyph, rtl: bool, run_end: u32) void {
    if (slice.len == 0) return;
    var next: u32 = run_end;
    if (!rtl) {
        var i: usize = slice.len;
        while (i > 0) {
            i -= 1;
            if (i + 1 < slice.len and slice[i].cluster != slice[i + 1].cluster) next = slice[i + 1].cluster;
            slice[i].cl_end = next;
        }
    } else {
        for (0..slice.len) |i| {
            if (i > 0 and slice[i].cluster != slice[i - 1].cluster) next = slice[i - 1].cluster;
            slice[i].cl_end = next;
        }
    }
}

/// Does this face have a glyph for this codepoint? Asked of HarfBuzz, which
/// reads the cmap -- the same table the shaper will read a moment later, so
/// coverage and shaping cannot disagree.
fn coversCp(slot: usize, cp: u32) bool {
    var gid: c.hb_codepoint_t = 0;
    if (c.hb_font_get_nominal_glyph(fonts.items[slot].font, cp, &gid) == 0) return false;
    return gid != 0;
}

/// A MARK STAYS WITH ITS BASE, whatever the chain thinks of it on its own.
/// A combining mark or a format character (ZWJ, a variation selector) is
/// not a thing to be shaped alone: splitting "é" written as e + U+0301, or
/// an emoji ZWJ sequence, between two fonts produces two wrong glyphs
/// instead of one right one. So these inherit the segment they arrive in.
fn isAttaching(cp: u32) bool {
    const funcs = c.hb_unicode_funcs_get_default();
    const cat = c.hb_unicode_general_category(funcs, cp);
    return cat == c.HB_UNICODE_GENERAL_CATEGORY_NON_SPACING_MARK or
        cat == c.HB_UNICODE_GENERAL_CATEGORY_SPACING_MARK or
        cat == c.HB_UNICODE_GENERAL_CATEGORY_ENCLOSING_MARK or
        cat == c.HB_UNICODE_GENERAL_CATEGORY_FORMAT;
}

/// The first font in the chain that can answer, the primary first. When
/// nobody can, the PRIMARY keeps it: one .notdef in the font the author
/// chose is a better picture than one in a font they never named, and it
/// keeps the glyph's metrics consistent with its neighbours.
fn fontForCp(prim_slot: usize, cp: u32) usize {
    if (coversCp(prim_slot, cp)) return prim_slot;
    const s = &fonts.items[prim_slot];
    var i: usize = 0;
    while (i < s.n_fallbacks) : (i += 1) {
        const fb = slotOf(s.fallbacks[i]) orelse continue;
        if (coversCp(fb, cp)) return fb;
    }
    return prim_slot;
}

const Seg = struct { start: usize, len: usize, slot: usize };

/// ONE BIDI RUN, SPLIT BY WHAT EACH FONT CAN DRAW, then shaped piece by
/// piece. The split is inside the run and never across it, so UAX#9 still
/// owns the visual order of the runs themselves.
///
/// AND THE PIECES OF AN RTL RUN ARE EMITTED BACKWARDS. HarfBuzz returns one
/// RTL run already in visual order; two RTL pieces shaped separately come
/// back each in visual order but in LOGICAL order with respect to each
/// other, so laying them left to right puts the first-written piece on the
/// left -- which is exactly backwards for Arabic or Hebrew. Reversing the
/// piece order restores it. A mixed-script RTL line is where this shows.
fn shapeRunChained(prim_slot: usize, utf8: []const u8, offset: usize, length: usize, level: u8, size_px: f64, pen_x: *f64, out: *std.ArrayList(Glyph), vertical: bool) !void {
    var segs: [64]Seg = undefined;
    var n_seg: usize = 0;
    const end = offset + length;

    var seg_start = offset;
    var seg_slot: usize = prim_slot;
    var open = false;
    var i = offset;
    while (i < end) {
        const n = std.unicode.utf8ByteSequenceLength(utf8[i]) catch 1;
        if (i + n > end) break;
        const cp: u32 = std.unicode.utf8Decode(utf8[i .. i + n]) catch {
            i += n;
            continue;
        };
        const want = if (open and isAttaching(cp)) seg_slot else fontForCp(prim_slot, cp);
        if (!open) {
            seg_slot = want;
            open = true;
        } else if (want != seg_slot) {
            if (n_seg < segs.len) {
                segs[n_seg] = .{ .start = seg_start, .len = i - seg_start, .slot = seg_slot };
                n_seg += 1;
            }
            seg_start = i;
            seg_slot = want;
        }
        i += n;
    }
    if (open and end > seg_start and n_seg < segs.len) {
        segs[n_seg] = .{ .start = seg_start, .len = end - seg_start, .slot = seg_slot };
        n_seg += 1;
    }
    if (n_seg == 0) return;

    const rtl = (level & 1) == 1;
    var k: usize = 0;
    while (k < n_seg) : (k += 1) {
        // a vertical run reads top to bottom whatever its bidi level, so
        // the piece order is logical there and reversed only for RTL
        const sg = segs[if (rtl and !vertical) n_seg - 1 - k else k];
        try shapeRun(sg.slot, utf8, sg.start, sg.len, level, size_px, pen_x, out, vertical);
    }
}

fn shapeRun(slot: usize, utf8: []const u8, offset: usize, length: usize, level: u8, size_px: f64, pen_x: *f64, out: *std.ArrayList(Glyph), vertical: bool) !void {
    const rtl = (level & 1) == 1;
    const first = out.items.len;
    const fs = &fonts.items[slot];
    const font = fs.font.?;
    const fid = makeId(slot, fs.gen);
    // the scale contract holds for EVERY font in the chain, not only the
    // one the caller named -- a fallback shaped at another scale would sit
    // at the right x and the wrong size
    const seg_scale: c_int = @intFromFloat(@round(size_px * 64.0));
    c.hb_font_set_scale(font, seg_scale, seg_scale);
    if (shape_buf == null) shape_buf = c.hb_buffer_create();
    const buf = shape_buf.?;
    c.hb_buffer_reset(buf);
    // full text in, item window = this run: joining context crosses run edges
    c.hb_buffer_add_utf8(buf, utf8.ptr, @intCast(utf8.len), @intCast(offset), @intCast(length));
    c.hb_buffer_guess_segment_properties(buf); // script + language from content
    // THE FLOW AXIS. Top-to-bottom is not a rotation of left-to-right: it
    // selects the font's VERTICAL metrics (vmtx) and its vertical features
    // (vert/vrt2), so a comma sits in the corner a vertical reader expects
    // and brackets take their upright forms. HarfBuzz does all of that
    // from this one call -- which is why the plan could say CJK vertical
    // was an opportunity bought with the shaper and no new vendor.
    c.hb_buffer_set_direction(buf, if (vertical) c.HB_DIRECTION_TTB else if (rtl) c.HB_DIRECTION_RTL else c.HB_DIRECTION_LTR);
    c.hb_shape(font, buf, null, 0);

    var n: c_uint = 0;
    const infos = c.hb_buffer_get_glyph_infos(buf, &n);
    const poss = c.hb_buffer_get_glyph_positions(buf, &n);
    for (0..n) |i| {
        const info = infos[i];
        const pos = poss[i];
        if (vertical) {
            // HarfBuzz reports a vertical advance as NEGATIVE (its y grows
            // up); the pen travels DOWN, so the advance is negated once,
            // here, and every consumer downstream sees a positive distance.
            //
            // The glyph's y is written NEGATIVE because the renderer draws
            // at `k.y - g.y` -- the convention a horizontal layout's
            // y-offset already uses. So a column needs no renderer change
            // at all: the same subtraction that lifts a mark above a
            // baseline walks a column down the page.
            const vadv = -@as(f64, @floatFromInt(pos.y_advance)) / 64.0;
            try out.append(alloc, .{
                .gid = info.codepoint,
                .font = fid,
                .x = @as(f64, @floatFromInt(pos.x_offset)) / 64.0,
                .y = -(pen_x.*) + @as(f64, @floatFromInt(pos.y_offset)) / 64.0,
                .cluster = info.cluster,
                .pen = pen_x.*,
                .adv = vadv,
                .cl_end = 0,
                .level = level,
            });
            pen_x.* += vadv;
            continue;
        }
        const adv = @as(f64, @floatFromInt(pos.x_advance)) / 64.0;
        try out.append(alloc, .{
            .gid = info.codepoint, // post-shaping: a GLYPH id, not a codepoint
            .font = fid,
            .x = pen_x.* + @as(f64, @floatFromInt(pos.x_offset)) / 64.0,
            .y = @as(f64, @floatFromInt(pos.y_offset)) / 64.0,
            .cluster = info.cluster,
            .pen = pen_x.*,
            .adv = adv,
            .cl_end = 0, // filled below, once the whole run is known
            .level = level,
        });
        pen_x.* += adv;
    }
    fillClusterEnds(out.items[first..], rtl, @intCast(offset + length));
}

/// The pipeline entry: utf8 text + font + pixel size -> positioned glyph
/// ids in VISUAL order (SheenBidi's runs left to right, each run shaped by
/// HarfBuzz). Caller owns the returned Layout (deinit frees).
pub fn textLayout(font_id: i64, utf8: []const u8, size_px: f64) !Layout {
    return textLayoutXT(font_id, utf8, size_px, false);
}

/// ...AND WHICH WAY IT FLOWS. Vertical is the writing mode of Japanese and
/// Chinese down a column, not a rotated line: HarfBuzz selects the font's
/// vertical metrics and vertical features from the direction alone.
///
/// WHAT IS NOT HERE, and is named rather than implied: a Latin word inside
/// a vertical column should lie on its side (UAX#50 calls it a rotated
/// orientation) and here it stands upright, one letter under the next.
/// That is a legitimate typographic style and it is not the default a
/// reader expects, so it is a LIMIT and not a feature. Rotation needs the
/// renderer to turn a glyph, which the atlas cannot express today.
pub fn textLayoutXT(font_id: i64, utf8: []const u8, size_px: f64, vertical: bool) !Layout {
    const slot = slotOf(font_id) orelse return error.StaleFont;
    if (size_px <= 0 or utf8.len == 0) return error.BadArg;
    const s = &fonts.items[slot];

    // scale contract: size_px * 64 across the em (see file header)
    const hb_scale: c_int = @intFromFloat(@round(size_px * 64.0));
    c.hb_font_set_scale(s.font, hb_scale, hb_scale);

    var glyphs: std.ArrayList(Glyph) = .{};
    errdefer glyphs.deinit(alloc);
    var pen_x: f64 = 0;
    var run_count: usize = 0;

    // UAX#9: first paragraph, visual-order runs with levels
    var seq = c.SBCodepointSequence{
        .stringEncoding = c.SBStringEncodingUTF8,
        .stringBuffer = @constCast(@ptrCast(utf8.ptr)),
        .stringLength = @intCast(utf8.len),
    };
    const algorithm = c.SBAlgorithmCreate(&seq) orelse return error.BidiFailed;
    defer c.SBAlgorithmRelease(algorithm);
    const paragraph = c.SBAlgorithmCreateParagraph(algorithm, 0, @intCast(utf8.len), c.SBLevelDefaultLTR) orelse return error.BidiFailed;
    defer c.SBParagraphRelease(paragraph);
    const par_len = c.SBParagraphGetLength(paragraph);
    const line = c.SBParagraphCreateLine(paragraph, 0, par_len) orelse return error.BidiFailed;
    defer c.SBLineRelease(line);

    const n_runs = c.SBLineGetRunCount(line);
    const runs = c.SBLineGetRunsPtr(line);
    if (vertical) {
        // ONE COLUMN, ONE FLOW. UAX#9 reorders a horizontal line; a column
        // is read top to bottom whatever the scripts in it, so the runs are
        // walked in LOGICAL order and the visual reordering is not applied.
        // Mixed RTL inside a vertical column is a real typographic question
        // and it is not answered here -- it is named in the limits.
        run_count = n_runs;
        var vi: usize = 0;
        while (vi < n_runs) : (vi += 1) {
            const r = runs[vi];
            if (r.length == 0) continue;
            try shapeRunChained(slot, utf8, @intCast(r.offset), @intCast(r.length), @intCast(r.level), size_px, &pen_x, &glyphs, true);
        }
    } else for (0..n_runs) |i| {
        const run = runs[i];
        if (run.length == 0) continue;
        run_count += 1;
        try shapeRunChained(slot, utf8, @intCast(run.offset), @intCast(run.length), @intCast(run.level), size_px, &pen_x, &glyphs, false);
    }

    // what the chain did, counted from the glyphs themselves
    var n_fb: u32 = 0;
    var n_nd: u32 = 0;
    const prim_id = makeId(slot, s.gen);
    for (glyphs.items) |g| {
        if (g.font != prim_id) n_fb += 1;
        if (g.gid == 0) n_nd += 1;
    }

    // Vertical metrics from the SAME scaled font the positions came from,
    // so a caret rect and the glyphs it sits among agree by construction.
    var ext: c.hb_font_extents_t = undefined;
    var asc: f64 = 0;
    var desc: f64 = 0;
    var gap: f64 = 0;
    if (c.hb_font_get_h_extents(s.font, &ext) != 0) {
        asc = @as(f64, @floatFromInt(ext.ascender)) / 64.0;
        desc = -@as(f64, @floatFromInt(ext.descender)) / 64.0; // hb reports it negative
        gap = @as(f64, @floatFromInt(ext.line_gap)) / 64.0;
    }

    // The ink, per glyph, from the same scaled font: y_bearing is the top
    // of the glyph above its origin and height is NEGATIVE (hb's y grows
    // up), so the bottom edge is y_bearing + height. Each is offset by the
    // glyph's own y-offset (a mark riding above a base). Empty extents --
    // a space -- contribute nothing.
    var ink_top: f64 = 0;
    var ink_bottom: f64 = 0;
    for (glyphs.items) |g| {
        var ge: c.hb_glyph_extents_t = undefined;
        // the glyph's OWN font: a fallback glyph's extents are in the face
        // that drew it, and asking the primary would measure a different
        // letter with the same number
        const gslot = slotOf(g.font) orelse slot;
        if (c.hb_font_get_glyph_extents(fonts.items[gslot].font, g.gid, &ge) == 0) continue;
        if (ge.width == 0 and ge.height == 0) continue;
        const top = g.y + @as(f64, @floatFromInt(ge.y_bearing)) / 64.0;
        const bottom = g.y + @as(f64, @floatFromInt(ge.y_bearing + ge.height)) / 64.0;
        if (top > ink_top) ink_top = top;
        if (-bottom > ink_bottom) ink_bottom = -bottom;
    }

    return .{
        .glyphs = try glyphs.toOwnedSlice(alloc),
        .width = if (vertical) 0 else pen_x,
        .height = if (vertical) pen_x else 0,
        .vertical = vertical,
        .run_count = run_count,
        .fallback_glyphs = n_fb,
        .notdef_glyphs = n_nd,
        .ascender = asc,
        .descender = desc,
        .line_gap = gap,
        .para_rtl = (c.SBParagraphGetBaseLevel(paragraph) & 1) == 1,
        .ink_top = ink_top,
        .ink_bottom = ink_bottom,
    };
}

// ------------------------------------------------ justification (GR2e)
//
// A JUSTIFIED LINE FILLS A GIVEN WIDTH, and Arabic does not fill it the
// way Latin does. Latin stretches the spaces BETWEEN words; Arabic
// stretches the words THEMSELVES, by elongating the stroke that joins two
// letters -- the kashida. A page of Arabic justified by spaces alone has
// rivers of white running down it and reads as a page set by somebody who
// did not know the script; a page justified by kashida reads as a page.
//
// SO THIS IS TYPOGRAPHY, NOT ARITHMETIC, and the file is careful about
// three things that arithmetic would get wrong:
//
//   1. WHERE a kashida may go is a property of the FONT, not of a table
//      this file could carry. Two letters join only if the face has the
//      joined forms, so the question is asked of the shaper (below) and
//      the answer is true for the face in hand.
//   2. WHAT a kashida is worth is not constant. Measured on Amiri at 32px:
//      the first tatweel inside one word bought 10.96px and the second
//      bought 5.96px, because the first ALSO changed the neighbouring
//      letters' forms. Any formula dividing a deficit by a per-kashida
//      width is wrong on its first step, so this inserts and RE-SHAPES.
//   3. A LINE MUST FILL ITS WIDTH EXACTLY, and kashidas are discrete. The
//      remainder is closed on the spaces, which are continuous -- so the
//      bulk is Arabic and the last fraction of a pixel is arithmetic.
//
// WHERE THE KASHIDA GOES IS NOT "EVERYWHERE IT FITS", and the first
// version of this file thought it was. It elongated every join the font
// allowed, and the Principal -- who reads this script -- marked the render
// up in red and said it plainly: in Arabic calligraphy a kashida does not
// apply to all letters, only to the one before the last. A word takes ONE
// elongation, at the join before its final letter, and a longer kashida is
// that one join drawn longer, never five joins drawn a little longer. What
// the first version produced was not an elongated word; it was a word
// pulled apart at every seam.
//
// AND AN ELONGATION MUST CHANGE NOTHING BUT THE JOIN IT SITS IN. The same
// render lost the SHADDA over the name of God: Amiri writes lam-lam-heh
// with a contextual glyph that CARRIES that mark, a tatweel dropped
// between the letters stopped the rule matching, and the mark simply went
// away. A diacritic is a letter here and its absence changes the word, so
// no picture may lose one to fit a column. The test is exact and asks the
// font rather than a table: insert the tatweel, re-shape, and REFUSE the
// position unless every original character still has the same glyph it had.
// That catches a broken ligature, a lost mark and a contextual form alike,
// without this file knowing which of the three it was.
//
// WHAT IS STILL NOT HERE, named rather than implied: the rest of the
// tradition's priority order -- which of several eligible words should be
// stretched first, and by how much relative to one another -- is not
// modelled; eligible words take the elongation in turn. Compression is
// refused outright: a target narrower than the text returns the text.

const TATWEEL = "\xd9\x80"; // U+0640 ARABIC TATWEEL, 2 bytes in UTF-8
const TATWEEL_CP: u32 = 0x0640;
const MAX_JUST_ROUNDS: usize = 400;
// AND A KASHIDA HAS A LENGTH BEYOND WHICH IT IS NOT A KASHIDA. Ten
// tatweels is about two ems on the face measured here; past that a
// typesetter stops stretching the word and lets the spaces take the rest,
// because a stroke longer than the word it joins stops reading as writing.
const MAX_TATWEEL_PER_POINT: u32 = 10;

/// Shape a short string and answer the glyph id whose cluster is the byte
/// asked for. Zero when nothing claims that byte.
fn gidOfCluster(slot: usize, utf8: []const u8, want: u32) u32 {
    const fs = &fonts.items[slot];
    const font = fs.font orelse return 0;
    if (shape_buf == null) shape_buf = c.hb_buffer_create();
    const buf = shape_buf.?;
    c.hb_buffer_reset(buf);
    c.hb_buffer_add_utf8(buf, utf8.ptr, @intCast(utf8.len), 0, @intCast(utf8.len));
    c.hb_buffer_guess_segment_properties(buf);
    c.hb_shape(font, buf, null, 0);
    var n: c_uint = 0;
    const infos = c.hb_buffer_get_glyph_infos(buf, &n);
    for (0..n) |i| if (infos[i].cluster == want) return infos[i].codepoint;
    return 0;
}

/// The glyph a face gives `cp` when the NEXT character is `next`.
fn gidBefore(slot: usize, cp: u32, next: u32) u32 {
    var buf: [8]u8 = undefined;
    const n1 = std.unicode.utf8Encode(@intCast(cp), buf[0..]) catch return 0;
    const n2 = std.unicode.utf8Encode(@intCast(next), buf[n1..]) catch return 0;
    return gidOfCluster(slot, buf[0 .. n1 + n2], 0);
}

/// ...and the glyph it gives `cp` when the PREVIOUS character is `prev`.
fn gidAfter(slot: usize, cp: u32, prev: u32) u32 {
    var buf: [8]u8 = undefined;
    const n1 = std.unicode.utf8Encode(@intCast(prev), buf[0..]) catch return 0;
    const n2 = std.unicode.utf8Encode(@intCast(cp), buf[n1..]) catch return 0;
    return gidOfCluster(slot, buf[0 .. n1 + n2], @intCast(n1));
}

/// DOES THIS LETTER JOIN TO THE ONE AFTER IT? Asked of the shaper rather
/// than of a joining-type table, because a table answers for Unicode and
/// the question is about THIS FACE: a letter joins forward exactly when
/// putting a join-causing character after it changes the glyph the face
/// chooses. Tatweel is join-causing by definition and a space is not, so
/// the two shapings differ exactly where a join exists. A face missing its
/// medial forms then reports honestly instead of being assumed.
fn joinsForward(slot: usize, cp: u32) bool {
    const with_join = gidBefore(slot, cp, TATWEEL_CP);
    const alone = gidBefore(slot, cp, ' ');
    return with_join != 0 and with_join != alone;
}

fn joinsBackward(slot: usize, cp: u32) bool {
    const with_join = gidAfter(slot, cp, TATWEEL_CP);
    const alone = gidAfter(slot, cp, ' ');
    return with_join != 0 and with_join != alone;
}

/// Four shapings per distinct codepoint, asked once. A line repeats its
/// letters; the probe should not repeat with them.
const JoinCache = struct {
    cps: [64]u32 = [_]u32{0} ** 64,
    fwd: [64]bool = [_]bool{false} ** 64,
    bwd: [64]bool = [_]bool{false} ** 64,
    n: usize = 0,

    fn get(self: *JoinCache, slot: usize, cp: u32) struct { f: bool, b: bool } {
        for (0..self.n) |i| if (self.cps[i] == cp) return .{ .f = self.fwd[i], .b = self.bwd[i] };
        const f = joinsForward(slot, cp);
        const b = joinsBackward(slot, cp);
        if (self.n < self.cps.len) {
            self.cps[self.n] = cp;
            self.fwd[self.n] = f;
            self.bwd[self.n] = b;
            self.n += 1;
        }
        return .{ .f = f, .b = b };
    }
};

fn isSpaceCp(cp: u32) bool {
    return cp == ' ' or cp == '\t' or cp == '\n' or cp == '\r' or cp == 0x00A0;
}

/// ONE POSITION PER WORD: the join before the word's LAST letter, and only
/// where this face actually joins those two characters. Not every join --
/// that is the calligraphic rule, and the reason is in the header.
///
/// A word whose last two characters do not join takes nothing. So does a
/// word of one character. Both are answers, not failures: a line of Latin,
/// or a line of words ending in reh or dal-after-alef, offers no
/// elongation at all and the spaces carry the whole stretch.
fn kashidaPoints(slot: usize, font_id: i64, utf8: []const u8, size_px: f64, out: *std.ArrayList(usize)) !void {
    var cache = JoinCache{};
    var it = std.unicode.Utf8Iterator{ .bytes = utf8, .i = 0 };
    // the last two characters SEEN IN THE CURRENT WORD, and where it began
    var w_start: usize = 0;
    var p_cp: u32 = 0;
    var l_off: usize = 0;
    var l_cp: u32 = 0;
    var n_in_word: usize = 0;

    while (true) {
        const at = it.i;
        const cp_opt = it.nextCodepoint();
        const ended = (cp_opt == null) or isSpaceCp(cp_opt.?);
        if (ended) {
            if (n_in_word >= 2) {
                const a = cache.get(slot, p_cp);
                const b = cache.get(slot, l_cp);
                if (a.f and b.b and
                    wordKeepsItsInk(font_id, utf8[w_start..at], l_off - w_start, size_px))
                {
                    try out.append(alloc, l_off);
                }
            }
            n_in_word = 0;
            if (cp_opt == null) break;
            w_start = it.i;
            continue;
        }
        if (n_in_word == 0) w_start = at;
        p_cp = l_cp;
        l_off = at;
        l_cp = cp_opt.?;
        n_in_word += 1;
    }
}

/// AN ELONGATION MAY ADD INK. IT MAY NEVER LOSE ANY.
///
/// This is the Principal's second finding, and it took three tries to say
/// correctly. The first render lost the SHADDA over the name of God: Amiri
/// writes lam-lam-heh with a contextual glyph that CARRIES that mark, a
/// tatweel dropped between the letters stopped the rule matching, and the
/// mark simply went away. A diacritic is a letter here -- its absence
/// changes the word -- so no picture may lose one to fit a column.
///
/// WHAT DOES NOT WORK, both learnt at the cost of a rebuild:
///
///   asking WHICH GLYPH IS THE TATWEEL. Its own cmap glyph is 65 on the
///   face measured here and the shaper draws 1190, because an elongation
///   stroke takes a contextual form like any other letter.
///
///   demanding that every original GLYPH survive. It does not, and it
///   should not: with a tatweel before it, this face draws the last two
///   letters of العالمين as 405 and 407 where it drew 836 and 844 --
///   legitimate contextual alternates, the same letters better fitted to
///   a longer join. A test that forbids them forbids justification.
///
/// WHAT DOES WORK IS THE INK. A variant form is the same letter drawn
/// differently and reaches about as far; a LOST MARK is ink that is no
/// longer on the page. Measured on the word that found this, at 32px: the
/// natural form reaches 35.13px above the baseline and the broken one
/// 21.17px. So a candidate is refused when it reaches LESS FAR than the
/// text it replaces, above the baseline or below it. The font answers the
/// question; no table of ligatures is consulted, and a face whose marks
/// live somewhere else entirely is judged by the same rule.
fn keepsItsInk(nat: *const Layout, cand: *const Layout, size_px: f64) bool {
    const eps = 0.02 * size_px; // a variant form may differ by a hair
    return cand.ink_top >= nat.ink_top - eps and cand.ink_bottom >= nat.ink_bottom - eps;
}

/// The word with one tatweel inserted at `at`, shaped -- and whether that
/// cost it any ink. Asked of the WORD and not of the line, because a line's
/// ink is a maximum over all of it: another word reaching higher would hide
/// exactly the loss this is looking for.
fn wordKeepsItsInk(font_id: i64, word: []const u8, at: usize, size_px: f64) bool {
    const nat = textLayoutXT(font_id, word, size_px, false) catch return false;
    defer nat.deinit();
    const buf = alloc.alloc(u8, word.len + TATWEEL.len) catch return false;
    defer alloc.free(buf);
    @memcpy(buf[0..at], word[0..at]);
    @memcpy(buf[at .. at + TATWEEL.len], TATWEEL);
    @memcpy(buf[at + TATWEEL.len ..], word[at..]);
    const cand = textLayoutXT(font_id, buf, size_px, false) catch return false;
    defer cand.deinit();
    return keepsItsInk(&nat, &cand, size_px);
}

/// The text with `counts[i]` tatweels inserted before `points[i]`.
fn elongated(utf8: []const u8, points: []const usize, counts: []const u32) ![]u8 {
    var total: usize = utf8.len;
    for (counts) |k| total += @as(usize, k) * TATWEEL.len;
    const buf = try alloc.alloc(u8, total);
    var w: usize = 0;
    var r: usize = 0;
    for (points, 0..) |pt, i| {
        @memcpy(buf[w .. w + (pt - r)], utf8[r..pt]);
        w += pt - r;
        r = pt;
        var k: u32 = 0;
        while (k < counts[i]) : (k += 1) {
            @memcpy(buf[w .. w + TATWEEL.len], TATWEEL);
            w += TATWEEL.len;
        }
    }
    @memcpy(buf[w .. w + (utf8.len - r)], utf8[r..]);
    return buf;
}

/// A byte offset in the ELONGATED text, back in the CALLER'S text. Without
/// this a justified layout's clusters index a string the caller never saw,
/// and every reversibility query -- the caret rect, the index at a point --
/// answers about the wrong character while looking perfectly well. A byte
/// inside an inserted run maps to the join it was inserted at.
fn originalByte(b: u32, points: []const usize, counts: []const u32, orig_len: usize) u32 {
    var inserted: usize = 0;
    for (points, 0..) |pt, i| {
        const at = pt + inserted; // where this run of tatweels begins
        const run = @as(usize, counts[i]) * TATWEEL.len;
        if (b <= at) break;
        if (b < at + run) return @intCast(pt);
        inserted += run;
    }
    const o = @as(usize, b) -| inserted;
    return @intCast(if (o > orig_len) orig_len else o);
}

fn remapClusters(l: *Layout, points: []const usize, counts: []const u32, orig_len: usize) void {
    for (l.glyphs) |*g| {
        g.cluster = originalByte(g.cluster, points, counts, orig_len);
        g.cl_end = originalByte(g.cl_end, points, counts, orig_len);
    }
}

/// THE REMAINDER, ON THE SPACES. Kashidas are discrete and a target is not,
/// so what the last whole tatweel could not buy is shared over the
/// inter-word spaces, which stretch continuously. The glyphs are in visual
/// order with the pen ascending, so one walk carries the shift forward.
/// Answers what each space grew by; zero when there was no space to grow.
fn stretchSpaces(l: *Layout, utf8: []const u8, deficit: f64) f64 {
    if (deficit <= 0) return 0;
    var n_sp: usize = 0;
    for (l.glyphs) |g| {
        if (g.cluster < utf8.len and utf8[g.cluster] == ' ') n_sp += 1;
    }
    if (n_sp == 0) return 0;
    const each = deficit / @as(f64, @floatFromInt(n_sp));
    var shift: f64 = 0;
    for (l.glyphs) |*g| {
        g.pen += shift;
        g.x += shift;
        if (g.cluster < utf8.len and utf8[g.cluster] == ' ') {
            g.adv += each;
            shift += each;
        }
    }
    l.width += shift;
    return each;
}

/// A LINE, STRETCHED TO FILL A WIDTH: kashida first, spaces last. The
/// natural line comes back untouched, justified=false, when the target is
/// no wider than the text or when the line offers nothing to stretch.
///
/// THE COST IS RE-SHAPING, and it is bounded rather than argued: one shape
/// per tatweel added, capped at MAX_JUST_ROUNDS, plus four two-glyph
/// shapings per DISTINCT codepoint for the joining probe. Justification is
/// something a layout does once per line, never once per frame.
pub fn textLayoutJustified(font_id: i64, utf8: []const u8, size_px: f64, target_px: f64) !Layout {
    const slot = slotOf(font_id) orelse return error.StaleFont;
    const natural = try textLayoutXT(font_id, utf8, size_px, false);
    if (!(target_px > natural.width)) return natural; // never compress

    var points: std.ArrayList(usize) = .{};
    defer points.deinit(alloc);
    try kashidaPoints(slot, font_id, utf8, size_px, &points);

    var best = natural;
    var counts: []u32 = &.{};
    defer if (counts.len > 0) alloc.free(counts);
    var n_kashida: u32 = 0;

    if (points.items.len > 0) {
        counts = try alloc.alloc(u32, points.items.len);
        @memset(counts, 0);
        // the natural line's ink, kept to judge every candidate against
        var nat_keep = natural;
        nat_keep.glyphs = &.{};

        const retired = try alloc.alloc(bool, points.items.len);
        defer alloc.free(retired);
        @memset(retired, false);

        var idx: usize = 0;
        var round: usize = 0;
        var stalled: usize = 0; // consecutive points that could take no more
        while (round < MAX_JUST_ROUNDS and stalled < points.items.len) : (round += 1) {
            if (retired[idx] or counts[idx] >= MAX_TATWEEL_PER_POINT) {
                stalled += 1;
                idx = (idx + 1) % points.items.len;
                continue;
            }
            counts[idx] += 1;
            const txt = elongated(utf8, points.items, counts) catch {
                counts[idx] -= 1;
                break;
            };
            defer alloc.free(txt);
            const cand = textLayoutXT(font_id, txt, size_px, false) catch {
                counts[idx] -= 1;
                break;
            };
            if (cand.width > target_px) {
                // ONE TOO MANY, given back. A line that OVERFLOWS its column
                // is worse than one a fraction short, and the spaces close
                // the difference a moment later.
                cand.deinit();
                counts[idx] -= 1;
                break;
            }
            if (!keepsItsInk(&nat_keep, &cand, size_px)) {
                // A SAFETY NET BEHIND THE PER-WORD TEST, not a substitute
                // for it: each point was already judged on its own word,
                // and this catches anything a longer run does to the line
                // as a whole. The point is retired rather than retried.
                cand.deinit();
                counts[idx] -= 1;
                retired[idx] = true;
                stalled += 1;
                idx = (idx + 1) % points.items.len;
                continue;
            }
            best.deinit();
            best = cand;
            n_kashida += 1;
            stalled = 0;
            idx = (idx + 1) % points.items.len;
        }
        if (n_kashida > 0) remapClusters(&best, points.items, counts, utf8.len);
    }

    const each = stretchSpaces(&best, utf8, target_px - best.width);
    best.kashidas = n_kashida;
    best.space_stretch = each;
    best.justified = (n_kashida > 0 or each > 0);
    return best;
}

// ------------------------------------------------- reversibility (§0, GUI)
//
// Every platform IME -- Windows TSF (GetTextExt, GetACPFromPoint), macOS
// (firstRectForCharacterRange:, characterIndexForPoint:), Android, and the
// Web's EditContext -- demands the same two queries of a text layout:
//
//   1. the screen rect of a character range
//   2. the character index at a point, with a leading/trailing affinity bit
//
// If a layout cannot answer those, IME is not expensive: it is IMPOSSIBLE,
// and that is discovered late. They live here, beside the layout that owns
// the data, rather than being re-derived (differently, and wrongly) by each
// consumer. Coordinates: x from the text origin, y DOWN from the baseline
// at 0, so `top` is negative for the ascender.

pub const Rect = struct {
    x: f64,
    top: f64,
    w: f64,
    h: f64,
};

fn rectOver(self: *const Layout, x0: f64, x1: f64) Rect {
    return .{ .x = x0, .top = -self.ascender, .w = x1 - x0, .h = self.ascender + self.descender };
}

/// Every visual rect covering the LOGICAL byte range [start, end).
/// Bidi makes this a LIST and not a rect: one logical range can be several
/// disjoint visual spans (select across the seam of "abc عربي xyz" and the
/// selection is genuinely in two pieces). An EMPTY range selects nothing --
/// that is `caretRect`'s job, not this one's.
pub fn rectsForRange(self: *const Layout, start: u32, end: u32, out: *std.ArrayList(Rect)) !void {
    if (end <= start) return;
    var i: usize = 0;
    while (i < self.glyphs.len) {
        const g = self.glyphs[i];
        if (!(g.cluster < end and g.cl_end > start)) {
            i += 1;
            continue;
        }
        // a maximal VISUAL span of selected glyphs = one rect
        var x0 = g.pen;
        var x1 = g.pen + g.adv;
        i += 1;
        while (i < self.glyphs.len) : (i += 1) {
            const h = self.glyphs[i];
            if (!(h.cluster < end and h.cl_end > start)) break;
            x0 = @min(x0, h.pen);
            x1 = @max(x1, h.pen + h.adv);
        }
        try out.append(alloc, rectOver(self, x0, x1));
    }
}

pub const Hit = struct {
    index: u32, // the cluster's FIRST byte -- what the platform APIs return
    trailing: bool, // the caret belongs at the cluster's trailing edge
    caret: u32, // the resolved byte: trailing ? cl_end : cluster
};

/// The character at a point, with affinity. `x` is measured from the text
/// origin. Off either end clamps to the nearest glyph rather than refusing:
/// a click in the margin is a real click, and every platform resolves it.
pub fn indexAtPoint(self: *const Layout, x: f64) Hit {
    if (self.glyphs.len == 0) return .{ .index = 0, .trailing = false, .caret = 0 };
    var pick: usize = 0;
    for (self.glyphs, 0..) |g, i| {
        pick = i;
        if (x < g.pen + g.adv) break;
    }
    const g = self.glyphs[pick];
    // the visually-left half is the LEADING half of an LTR glyph and the
    // TRAILING half of an RTL one -- that asymmetry IS the affinity bit
    const left_half = x < g.pen + g.adv / 2.0;
    const rtl = (g.level & 1) == 1;
    const trailing = if (rtl) left_half else !left_half;
    return .{ .index = g.cluster, .trailing = trailing, .caret = if (trailing) g.cl_end else g.cluster };
}

/// The zero-width caret rect for `(index, trailing)` -- exactly the pair
/// `indexAtPoint` returns, so the round trip is closed and testable.
///
/// `trailing` is not decoration. At a bidi seam one byte offset has TWO
/// legitimate screen positions, and nothing in the text can choose between
/// them; the caller's affinity does. UAX#9 specifies reordering for DISPLAY
/// and says nothing about carets, so this is the implementation's call, and
/// the house makes it LOGICALLY (Blink left visual movement in Chrome M76
/// calling it "hacks with many bugs").
pub fn caretRect(self: *const Layout, index: u32, trailing: bool) Rect {
    if (self.glyphs.len == 0) return rectOver(self, 0, 0);
    var i: usize = 0;
    while (i < self.glyphs.len) : (i += 1) {
        const g = self.glyphs[i];
        if (!(g.cluster <= index and index < g.cl_end)) continue;
        // the whole cluster's visual extent (a cluster can be many glyphs)
        var x0 = g.pen;
        var x1 = g.pen + g.adv;
        var j = i + 1;
        while (j < self.glyphs.len and self.glyphs[j].cluster == g.cluster) : (j += 1) {
            x0 = @min(x0, self.glyphs[j].pen);
            x1 = @max(x1, self.glyphs[j].pen + self.glyphs[j].adv);
        }
        const rtl = (g.level & 1) == 1;
        const at = if (rtl) (if (trailing) x0 else x1) else (if (trailing) x1 else x0);
        return rectOver(self, at, at);
    }
    // past the last character: the paragraph's own direction decides which
    // END of the line the caret sits at
    const at: f64 = if (self.para_rtl) 0 else self.width;
    return rectOver(self, at, at);
}

// ---------------------------------------------------------------- glyph raster

pub const GlyphBitmap = struct {
    w: u32,
    h: u32,
    xoff: i32, // bitmap left relative to pen position
    yoff: i32, // bitmap TOP relative to baseline (stbtt convention: negative = above)
    gray: []u8, // w*h, 0..255 coverage

    pub fn deinit(self: *const GlyphBitmap) void {
        alloc.free(self.gray);
    }
};

/// Raster one glyph BY GLYPH ID at the given pixel size (em-mapped, the
/// same scale contract as layout). Whitespace glyphs yield w=h=0 -- a
/// valid, ink-free answer, not an error.
pub fn glyphBitmap(font_id: i64, gid: u32, size_px: f64) !GlyphBitmap {
    const slot = slotOf(font_id) orelse return error.StaleFont;
    if (size_px <= 0) return error.BadArg;
    const s = &fonts.items[slot];
    const scale = emScale(s, size_px);
    const verts = try glyphVertices(font_id, gid);
    defer alloc.free(verts);
    if (verts.len == 0) return .{ .w = 0, .h = 0, .xoff = 0, .yoff = 0, .gray = &.{} };

    const box = glyphBox(s, gid, verts);
    // the box is the FILE's word: a glyph no picture can hold is refused, not allocated
    var edge: [4]f32 = undefined;
    for (box, 0..) |v, i| edge[i] = @as(f32, @floatFromInt(v)) * scale;
    for (edge) |v| if (!(@abs(v) < 32768)) return error.TooLarge;
    const x0: i32 = @intFromFloat(@floor(edge[0]));
    const y0: i32 = @intFromFloat(@floor(-edge[3]));
    const x1: i32 = @intFromFloat(@ceil(edge[2]));
    const y1: i32 = @intFromFloat(@ceil(-edge[1]));
    const w: u32 = @intCast(@max(0, x1 - x0));
    const h: u32 = @intCast(@max(0, y1 - y0));
    if (w == 0 or h == 0) return .{ .w = 0, .h = 0, .xoff = 0, .yoff = 0, .gray = &.{} };
    if (@as(u64, w) * h > 64 << 20) return error.TooLarge;

    const gray = try alloc.alloc(u8, @as(usize, w) * h);
    @memset(gray, 0);
    var bm = c.stbtt__bitmap{ .w = @intCast(w), .h = @intCast(h), .stride = @intCast(w), .pixels = gray.ptr };
    c.stbtt_Rasterize(&bm, 0.35, verts.ptr, @intCast(verts.len), scale, scale, 0, 0, x0, y0, 1, null);
    return .{ .w = w, .h = h, .xoff = x0, .yoff = y0, .gray = gray };
}

// ---------------------------------------------------------------- outlines
// The SVG tier's text (GR2b). Emitting glyph OUTLINES rather than <text>
// keeps the two backends honest: the SVG carries the exact positions this
// pipeline computed, and needs no font installed on the viewer's machine to
// look right. (A selectable-<text> emitter is a later knob, and it would
// hand shaping back to the consumer -- the thing this pipeline exists to
// own.) Font units are y-UP from the baseline; scene space is y-DOWN with
// the baseline at oy, so y_svg = oy - y_font * scale.

fn appendNum(out: *std.ArrayList(u8), v: f64) !void {
    var tmp: [32]u8 = undefined;
    var s = try std.fmt.bufPrint(&tmp, "{d:.2}", .{v});
    if (std.mem.indexOfScalar(u8, s, '.') != null) {
        var end = s.len;
        while (end > 0 and s[end - 1] == '0') end -= 1;
        if (end > 0 and s[end - 1] == '.') end -= 1;
        s = s[0..end];
    }
    try out.appendSlice(alloc, s);
}

/// Append this glyph's outline as SVG path data ("M.. L.. Q.. C.. Z"),
/// placed with its pen at (ox, oy) in scene pixels. An ink-free glyph
/// appends nothing and answers false.
pub fn glyphOutlineSvg(font_id: i64, gid: u32, size_px: f64, ox: f64, oy: f64, out: *std.ArrayList(u8)) !bool {
    const slot = slotOf(font_id) orelse return error.StaleFont;
    if (size_px <= 0) return error.BadArg;
    const s = &fonts.items[slot];
    const scale: f64 = @floatCast(emScale(s, size_px));

    const verts = try glyphVertices(font_id, gid);
    defer alloc.free(verts);
    if (verts.len == 0) return false;

    var open = false;
    for (verts) |v| {
        const px = ox + @as(f64, @floatFromInt(v.x)) * scale;
        const py = oy - @as(f64, @floatFromInt(v.y)) * scale;
        switch (v.type) {
            1 => { // move
                if (open) try out.appendSlice(alloc, "Z");
                try out.appendSlice(alloc, "M");
                try appendNum(out, px);
                try out.appendSlice(alloc, " ");
                try appendNum(out, py);
                open = true;
            },
            2 => { // line
                try out.appendSlice(alloc, "L");
                try appendNum(out, px);
                try out.appendSlice(alloc, " ");
                try appendNum(out, py);
            },
            3 => { // quadratic
                try out.appendSlice(alloc, "Q");
                try appendNum(out, ox + @as(f64, @floatFromInt(v.cx)) * scale);
                try out.appendSlice(alloc, " ");
                try appendNum(out, oy - @as(f64, @floatFromInt(v.cy)) * scale);
                try out.appendSlice(alloc, " ");
                try appendNum(out, px);
                try out.appendSlice(alloc, " ");
                try appendNum(out, py);
            },
            4 => { // cubic
                try out.appendSlice(alloc, "C");
                try appendNum(out, ox + @as(f64, @floatFromInt(v.cx)) * scale);
                try out.appendSlice(alloc, " ");
                try appendNum(out, oy - @as(f64, @floatFromInt(v.cy)) * scale);
                try out.appendSlice(alloc, " ");
                try appendNum(out, ox + @as(f64, @floatFromInt(v.cx1)) * scale);
                try out.appendSlice(alloc, " ");
                try appendNum(out, oy - @as(f64, @floatFromInt(v.cy1)) * scale);
                try out.appendSlice(alloc, " ");
                try appendNum(out, px);
                try out.appendSlice(alloc, " ");
                try appendNum(out, py);
            },
            else => {},
        }
    }
    if (open) try out.appendSlice(alloc, "Z");
    return open;
}

test {
    // table arithmetic only; the pipeline is guarded end-to-end through the
    // DLL (base/test/gpu/gpu_text_narrated.ring) with the committed fixture
    const id = makeId(2, 7);
    try std.testing.expectEqual(@as(i64, (7 << 32) | 3), id);
}
