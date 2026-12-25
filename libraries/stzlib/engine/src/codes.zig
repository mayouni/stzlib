//! codes.zig -- the codes in a picture: QR and the common 1D barcodes (IM9c of SOFTANZA_IMAGE_INTELLIGENCE.md).
//!
//! QR is read by quirc (vendor/quirc, ISC, v1.2): finder patterns, perspective, the format and version, Reed-Solomon,
//! the data modes. A code quirc finds but cannot decode is tried once mirrored. The 1D symbologies are read natively
//! (codes_1d.zig: EAN-13, EAN-8, UPC-A, Code 128), by scanning at many angles and accepting only a read whose own
//! check digit agrees -- so a read is a statement, never a guess.
//!
//! What it returns is a LIST of codes, each its kind, its text (the bytes of the payload) and its place in the picture:
//! four corners for a QR (from the top left, clockwise) or the two ends of the scan line for a 1D code. Pixels are
//! 0-based here, in two frames: a QR's corners are quirc's, on pixel EDGES (the outer corners of the symbol; the left
//! edge of pixel 0 is 0), and a 1D code's ends are sampled at pixel CENTRES (the centre of pixel 0 is 0). The face
//! (stzImage.Codes) turns both into image points. A picture with no code answers an empty list.
//!
//! quirc's corners are whole pixels of the buffer it read. Each decoded QR is then fitted to the picture itself by the
//! borders of all its squares (code_fit.zig), which places its corners to a fraction of a pixel and says how well.

const std = @import("std");
const image = @import("image.zig");
const core = @import("image_core.zig");
const one = @import("codes_1d.zig");
const fitting = @import("code_fit.zig");
const optics = @import("lens.zig");
const qr = @cImport({
    @cInclude("quirc.h");
});
extern fn stz_quirc_full(q: ?*const qr.struct_quirc) c_int;

const alloc = std.heap.c_allocator;

pub const Code = struct {
    kind: []const u8, // a static string: "qr", "ean13", "ean8", "upca", "code128"
    text: []u8, // owned
    pts: [8]f64 = [_]f64{0} ** 8,
    npts: u8 = 0, // 8 numbers (4 corners) for a QR, 4 (two ends) for a 1D code
    sigma: f64 = -1, // the standard error of the least certain corner, in pixels; -1 when the corners were not fitted
    edges: usize = 0, // how many borders between squares the fit rests on
    seen: [8]f64 = [_]f64{0} ** 8, // a QR's corners in the picture as it is, whatever lens `pts` went through
    n: usize = 0, // a QR's squares a side
    squares: []u8 = &.{}, // owned: a QR's squares as they lie between its corners, a bit each
};

pub fn freeAll(list: []Code) void {
    for (list) |c| {
        alloc.free(c.text);
        alloc.free(c.squares);
    }
    alloc.free(list);
}

const Plane = struct { g: []const u8, w: usize, h: usize };
const Part = struct { x: usize, y: usize, w: usize, h: usize };

/// one quirc pass over a part of a gray buffer `w` wide; every code it decodes is added unless the same text is already there from
/// about the same place. `scale` is how many times larger this buffer is than the picture `pic` (corners are divided by
/// it, and then fitted to the picture itself, never to the enlarged or sharpened buffer). It answers whether quirc was full: it keeps
/// 32 finder patterns, those of about ten codes, and what it met after them it never looked at.
fn scanQrPass(gray: []const u8, w: usize, part: Part, scale: f64, pic: Plane, out: *std.ArrayList(Code)) bool {
    const q = qr.quirc_new() orelse return false;
    defer qr.quirc_destroy(q);
    if (qr.quirc_resize(q, @intCast(part.w), @intCast(part.h)) < 0) return false;
    const buf = qr.quirc_begin(q, null, null);
    for (0..part.h) |y| @memcpy(buf[y * part.w ..][0..part.w], gray[(part.y + y) * w + part.x ..][0..part.w]);
    qr.quirc_end(q);
    const n: usize = @intCast(qr.quirc_count(q));
    var i: usize = 0;
    while (i < n) : (i += 1) {
        var code: qr.quirc_code = undefined;
        var data: qr.quirc_data = undefined;
        qr.quirc_extract(q, @intCast(i), &code);
        // the finder patterns of three different codes can pass for one far larger than a QR ever is. quirc_extract then
        // leaves its squares out, and quirc_flip would write past them (HARNESS-CODES-WHOLEPICTURE-01)
        if (code.size < 21 or code.size > qr.QUIRC_MAX_GRID_SIZE) continue;
        var err = qr.quirc_decode(&code, &data);
        // the squares as they lie between the corners: quirc_flip mirrors them in place, and leaves the corners
        const squares = code.cell_bitmap;
        if (err != qr.QUIRC_SUCCESS) {
            qr.quirc_flip(&code);
            err = qr.quirc_decode(&code, &data);
        }
        if (err != qr.QUIRC_SUCCESS) continue;
        const payload = data.payload[0..@intCast(data.payload_len)];
        var c = Code{ .kind = "qr", .text = undefined, .npts = 8 };
        var k: usize = 0;
        var cx: f64 = 0;
        var cy: f64 = 0;
        while (k < 4) : (k += 1) {
            c.pts[k * 2] = (@as(f64, @floatFromInt(code.corners[k].x)) + @as(f64, @floatFromInt(part.x))) / scale;
            c.pts[k * 2 + 1] = (@as(f64, @floatFromInt(code.corners[k].y)) + @as(f64, @floatFromInt(part.y))) / scale;
            cx += c.pts[k * 2] / 4;
            cy += c.pts[k * 2 + 1] / 4;
        }
        const side = @abs(c.pts[0] - c.pts[4]) + @abs(c.pts[1] - c.pts[5]);
        var dup = false;
        for (out.items) |o| {
            if (!std.mem.eql(u8, o.kind, "qr") or !std.mem.eql(u8, o.text, payload)) continue;
            const ox = (o.pts[0] + o.pts[2] + o.pts[4] + o.pts[6]) / 4;
            const oy = (o.pts[1] + o.pts[3] + o.pts[5] + o.pts[7]) / 4;
            // one code read twice has one middle; two labels of one text side by side have two
            if (@abs(ox - cx) + @abs(oy - cy) < side / 4) dup = true;
        }
        if (dup) continue;
        if (fitting.fit(alloc, pic.g, pic.w, pic.h, @intCast(code.size), &squares, c.pts, null)) |f| {
            c.pts = f.pts;
            c.sigma = f.sigma;
            c.edges = f.edges;
        }
        c.text = alloc.dupe(u8, payload) catch continue;
        c.n = @intCast(code.size);
        c.seen = c.pts;
        c.squares = alloc.dupe(u8, squares[0 .. (c.n * c.n + 7) / 8]) catch {
            alloc.free(c.text);
            continue;
        };
        out.append(alloc, c) catch {
            alloc.free(c.text);
            alloc.free(c.squares);
        };
    }
    return stz_quirc_full(q) != 0;
}

/// `f` times the size, bilinear: a code whose modules are 3 or 4 pixels gets modules quirc's geometry can measure
fn upscale(gray: []const u8, w: usize, h: usize, f: usize) ?[]u8 {
    const ff: f32 = @floatFromInt(f);
    const W = w * f;
    const H = h * f;
    const out = alloc.alloc(u8, W * H) catch return null;
    var y: usize = 0;
    while (y < H) : (y += 1) {
        const fy = @max(0.0, (@as(f32, @floatFromInt(y)) + 0.5) / ff - 0.5);
        const y0: usize = @min(h - 1, @as(usize, @intFromFloat(fy)));
        const y1 = @min(h - 1, y0 + 1);
        const ay = fy - @as(f32, @floatFromInt(y0));
        var x: usize = 0;
        while (x < W) : (x += 1) {
            const fx = @max(0.0, (@as(f32, @floatFromInt(x)) + 0.5) / ff - 0.5);
            const x0: usize = @min(w - 1, @as(usize, @intFromFloat(fx)));
            const x1 = @min(w - 1, x0 + 1);
            const ax = fx - @as(f32, @floatFromInt(x0));
            const a = @as(f32, @floatFromInt(gray[y0 * w + x0]));
            const b = @as(f32, @floatFromInt(gray[y0 * w + x1]));
            const c = @as(f32, @floatFromInt(gray[y1 * w + x0]));
            const d = @as(f32, @floatFromInt(gray[y1 * w + x1]));
            const v = (a * (1 - ax) + b * ax) * (1 - ay) + (c * (1 - ax) + d * ax) * ay;
            out[y * W + x] = @intFromFloat(@max(0.0, @min(255.0, v + 0.5)));
        }
    }
    return out;
}

/// unsharp mask: the picture plus twice its difference from a [1 2 1] x [1 2 1] blur -- a blurred code's edges back
fn sharpen(gray: []const u8, w: usize, h: usize) ?[]u8 {
    const out = alloc.alloc(u8, w * h) catch return null;
    var y: usize = 0;
    while (y < h) : (y += 1) {
        var x: usize = 0;
        while (x < w) : (x += 1) {
            var acc: f32 = 0;
            var dy: i32 = -1;
            while (dy <= 1) : (dy += 1) {
                var dx: i32 = -1;
                while (dx <= 1) : (dx += 1) {
                    const yy: usize = @intCast(@max(0, @min(@as(i32, @intCast(h)) - 1, @as(i32, @intCast(y)) + dy)));
                    const xx: usize = @intCast(@max(0, @min(@as(i32, @intCast(w)) - 1, @as(i32, @intCast(x)) + dx)));
                    const wgt: f32 = @floatFromInt((2 - @abs(dx)) * (2 - @abs(dy)));
                    acc += wgt * @as(f32, @floatFromInt(gray[yy * w + xx]));
                }
            }
            const blur = acc / 16.0;
            const g = @as(f32, @floatFromInt(gray[y * w + x]));
            out[y * w + x] = @intFromFloat(@max(0.0, @min(255.0, g + 2.0 * (g - blur) + 0.5)));
        }
    }
    return out;
}

/// From this many codes on, the next pass begins with them painted over: it is quicker, and quirc has room for the others.
const CROWD = 4;

/// Paints the codes from `list` over in a buffer `scale` times the picture's size, half a square past their edges.
fn paintOver(buf: []u8, w: usize, h: usize, scale: f64, list: []const Code) void {
    for (list) |c| {
        var pts: [8]f64 = undefined;
        var mx: f64 = 0;
        var my: f64 = 0;
        for (0..4) |k| {
            mx += c.pts[2 * k] * scale / 4.0;
            my += c.pts[2 * k + 1] * scale / 4.0;
        }
        var lo = [2]f64{ 1e18, 1e18 };
        var hi = [2]f64{ -1e18, -1e18 };
        for (0..4) |k| {
            pts[2 * k] = mx + (c.pts[2 * k] * scale - mx) * 1.05;
            pts[2 * k + 1] = my + (c.pts[2 * k + 1] * scale - my) * 1.05;
            for (0..2) |a| {
                lo[a] = @min(lo[a], pts[2 * k + a]);
                hi[a] = @max(hi[a], pts[2 * k + a]);
            }
        }
        const x0: usize = @intFromFloat(@max(0.0, @min(@as(f64, @floatFromInt(w)), @floor(lo[0]))));
        const y0: usize = @intFromFloat(@max(0.0, @min(@as(f64, @floatFromInt(h)), @floor(lo[1]))));
        const x1: usize = @intFromFloat(@max(0.0, @min(@as(f64, @floatFromInt(w)), @ceil(hi[0]))));
        const y1: usize = @intFromFloat(@max(0.0, @min(@as(f64, @floatFromInt(h)), @ceil(hi[1]))));
        // the light: the mean of what is brighter than the mean
        var level: f64 = -1;
        var round: usize = 0;
        while (round < 2) : (round += 1) {
            var sum: f64 = 0;
            var count: f64 = 0;
            for (y0..y1) |y| {
                for (x0..x1) |x| {
                    const g: f64 = @floatFromInt(buf[y * w + x]);
                    if (g <= level) continue;
                    if (!insideQuad(@as(f64, @floatFromInt(x)) + 0.5, @as(f64, @floatFromInt(y)) + 0.5, pts)) continue;
                    sum += g;
                    count += 1;
                }
            }
            if (count > 0) level = sum / count;
        }
        if (level < 0) continue;
        const paint: u8 = @intFromFloat(@min(255.0, level + 0.5));
        for (y0..y1) |y| {
            for (x0..x1) |x| {
                if (insideQuad(@as(f64, @floatFromInt(x)) + 0.5, @as(f64, @floatFromInt(y)) + 0.5, pts)) buf[y * w + x] = paint;
            }
        }
    }
}

/// A pass; and when quirc was full, the found codes are painted over with the light around their squares and the rest is
/// read again, then in halves, until quirc has seen all there is.
fn readPass(buf: []const u8, w: usize, h: usize, scale: f64, pic: Plane, out: *std.ArrayList(Code)) void {
    const all = Part{ .x = 0, .y = 0, .w = w, .h = h };
    if (out.items.len < CROWD and !scanQrPass(buf, w, all, scale, pic, out)) return;
    const own = alloc.dupe(u8, buf[0 .. w * h]) catch return;
    defer alloc.free(own);
    paintOver(own, w, h, scale, out.items);
    readCrowd(own, w, h, all, scale, pic, out, 3);
}

fn readCrowd(own: []u8, w: usize, h: usize, part: Part, scale: f64, pic: Plane, out: *std.ArrayList(Code), depth: usize) void {
    while (true) {
        const seen = out.items.len;
        if (!scanQrPass(own, w, part, scale, pic, out)) return;
        if (out.items.len == seen) break;
        paintOver(own, w, h, scale, out.items[seen..]);
    }
    // full of patterns that make no code: two halves, a quarter of the part in both
    if (depth == 0 or part.w < 128 or part.h < 128) return;
    var a = part;
    var b = part;
    if (part.w >= part.h) {
        a.w = part.w * 5 / 8;
        b.w = a.w;
        b.x = part.x + part.w - b.w;
    } else {
        a.h = part.h * 5 / 8;
        b.h = a.h;
        b.y = part.y + part.h - b.h;
    }
    const seen = out.items.len;
    readCrowd(own, w, h, a, scale, pic, out, depth - 1);
    paintOver(own, w, h, scale, out.items[seen..]);
    readCrowd(own, w, h, b, scale, pic, out, depth - 1);
}

/// The QR codes of a picture, read in passes whose results are MERGED: as it is, sharpened, at 2 and 3 times the size, plain
/// and sharpened. A code any pass decodes is returned once; a pass never removes what another found. The enlarged passes are
/// skipped for a picture too large to enlarge cheaply (the plain and sharpened passes still run).
fn scanQr(gray: []const u8, w: usize, h: usize, out: *std.ArrayList(Code)) void {
    const pic = Plane{ .g = gray, .w = w, .h = h };
    readPass(gray, w, h, 1.0, pic, out);
    const sh = sharpen(gray, w, h);
    defer if (sh) |x| alloc.free(x);
    if (sh) |x| readPass(x, w, h, 1.0, pic, out);
    const factors = [_]usize{ 2, 3 };
    for (factors) |f| {
        if (w * h * f * f > 12_000_000) break;
        if (upscale(gray, w, h, f)) |big| {
            defer alloc.free(big);
            readPass(big, w * f, h * f, @floatFromInt(f), pic, out);
        }
        if (sh) |x| {
            if (upscale(x, w, h, f)) |big| {
                defer alloc.free(big);
                readPass(big, w * f, h * f, @floatFromInt(f), pic, out);
            }
        }
    }
}

/// the point lies inside the quadrilateral of four corners (convex, either winding)
fn insideQuad(px: f64, py: f64, pts: [8]f64) bool {
    var pos: usize = 0;
    var neg: usize = 0;
    var k: usize = 0;
    while (k < 4) : (k += 1) {
        const ax = pts[k * 2];
        const ay = pts[k * 2 + 1];
        const bx = pts[((k + 1) % 4) * 2];
        const by = pts[((k + 1) % 4) * 2 + 1];
        const cr = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
        if (cr > 0) pos += 1;
        if (cr < 0) neg += 1;
    }
    return pos == 0 or neg == 0;
}

/// What a QR needs to be fitted again without being looked for: "n squares x0 y0 .. x3 y3", its squares a side, their bits in
/// hexadecimal, and its corners in the picture as it is. Empty for a 1D code. The caller frees it.
pub fn known(c: *const Code) ?[]u8 {
    var t: std.ArrayList(u8) = .{};
    defer t.deinit(alloc);
    if (c.n > 0) {
        t.writer(alloc).print("{d} ", .{c.n}) catch return null;
        for (c.squares) |b| t.writer(alloc).print("{x:0>2}", .{b}) catch return null;
        for (c.seen) |v| t.writer(alloc).print(" {d}", .{v}) catch return null;
    }
    return t.toOwnedSlice(alloc) catch null;
}

pub const Place = struct { pts: [8]f64, npts: u8, sigma: f64, edges: usize };

/// The places in the straight picture of codes already found, `text` holding what `known` said of each, between ';'. One
/// for each, in their order; no points where the lens cannot have shown it, or the text is not so written.
pub fn refit(id: i64, l: optics.Lens, text: []const u8, out: *std.ArrayList(Place)) void {
    const im = image.get(id) orelse return;
    const w: usize = im.w;
    const h: usize = im.h;
    const gray = alloc.alloc(u8, w * h) catch return;
    defer alloc.free(gray);
    core.toGray(core.view(.{ .w = w, .h = h, .c = @as(usize, im.c), .px = im.px }), gray);
    const glass = optics.Glass.of(l);
    var it = std.mem.splitScalar(u8, text, ';');
    while (it.next()) |one_text| {
        var place = Place{ .pts = [_]f64{0} ** 8, .npts = 0, .sigma = -1, .edges = 0 };
        if (readKnown(one_text)) |got| {
            var c = got;
            defer alloc.free(c.squares);
            if (straightenOne(gray, w, h, &l, &glass, &c)) place = .{ .pts = c.pts, .npts = 8, .sigma = c.sigma, .edges = c.edges };
        }
        out.append(alloc, place) catch return;
    }
}

fn readKnown(t: []const u8) ?Code {
    var f = std.mem.tokenizeScalar(u8, t, ' ');
    const n = std.fmt.parseInt(usize, f.next() orelse return null, 10) catch return null;
    if (n < 21 or n > qr.QUIRC_MAX_GRID_SIZE) return null;
    const hex = f.next() orelse return null;
    if (hex.len != 2 * ((n * n + 7) / 8)) return null;
    var c = Code{ .kind = "qr", .text = &.{}, .npts = 8, .n = n };
    for (0..8) |k| {
        c.pts[k] = std.fmt.parseFloat(f64, f.next() orelse return null) catch return null;
        if (!std.math.isFinite(c.pts[k])) return null;
    }
    if (f.next() != null) return null;
    const bits = alloc.alloc(u8, hex.len / 2) catch return null;
    _ = std.fmt.hexToBytes(bits, hex) catch {
        alloc.free(bits);
        return null;
    };
    c.squares = bits;
    return c;
}

/// One code's place in the straight picture; false when the lens cannot have shown a point of it.
fn straightenOne(gray: []const u8, w: usize, h: usize, l: *const optics.Lens, glass: *const optics.Glass, c: *Code) bool {
    // a QR's corners are on pixel edges, a 1D code's ends at pixel centres
    const off: f64 = if (c.npts == 8) 0.5 else 0.0;
    for (0..c.npts / 2) |k| {
        const q = optics.toStraight(l, .{ c.pts[2 * k] - off, c.pts[2 * k + 1] - off }) orelse return false;
        c.pts[2 * k] = q[0] + off;
        c.pts[2 * k + 1] = q[1] + off;
    }
    if (c.n > 0) {
        c.sigma = -1;
        c.edges = 0;
        if (fitting.fit(alloc, gray, w, h, c.n, c.squares, c.pts, glass)) |f| {
            c.pts = f.pts;
            c.sigma = f.sigma;
            c.edges = f.edges;
        }
    }
    return true;
}

/// The place of each code in the picture its lens would have made without bending: a QR is fitted again, on the same
/// pixels and through the lens. A code with a point the lens cannot have shown is left out.
fn straighten(gray: []const u8, w: usize, h: usize, l: optics.Lens, list: *std.ArrayList(Code)) void {
    const glass = optics.Glass.of(l);
    var kept: usize = 0;
    for (list.items) |found| {
        var c = found;
        if (!straightenOne(gray, w, h, &l, &glass, &c)) {
            alloc.free(c.text);
            alloc.free(c.squares);
            continue;
        }
        list.items[kept] = c;
        kept += 1;
    }
    list.shrinkRetainingCapacity(kept);
}

/// Every code the picture holds, or null for a handle that is not an image. The caller frees with freeAll. With the lens
/// the picture was taken through, their places are the straight picture's.
pub fn scan(id: i64, lens: ?optics.Lens) ?[]Code {
    const im = image.get(id) orelse return null;
    const w: usize = im.w;
    const h: usize = im.h;
    const gray = alloc.alloc(u8, w * h) catch return null;
    defer alloc.free(gray);
    core.toGray(core.view(.{ .w = w, .h = h, .c = @as(usize, im.c), .px = im.px }), gray);
    var list: std.ArrayList(Code) = .{};
    scanQr(gray, w, h, &list);
    var bars: std.ArrayList(one.Hit) = .{};
    defer bars.deinit(alloc);
    one.scan(gray, w, h, &bars);
    for (bars.items) |b| {
        // a QR's rows look like bars: a 1D read whose ends both lie inside a decoded QR is a part of that QR, not a code
        var inside = false;
        for (list.items) |q| {
            if (std.mem.eql(u8, q.kind, "qr") and insideQuad(b.x0, b.y0, q.pts) and insideQuad(b.x1, b.y1, q.pts)) inside = true;
        }
        if (inside) {
            alloc.free(b.text);
            continue;
        }
        var c = Code{ .kind = b.kind, .text = b.text, .npts = 4 };
        c.pts[0] = b.x0;
        c.pts[1] = b.y0;
        c.pts[2] = b.x1;
        c.pts[3] = b.y1;
        list.append(alloc, c) catch alloc.free(b.text);
    }
    if (lens) |l| straighten(gray, w, h, l, &list);
    return list.toOwnedSlice(alloc) catch null;
}
