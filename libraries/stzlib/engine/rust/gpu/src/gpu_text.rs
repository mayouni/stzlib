//! Part C (GPU-SPLIT-01): the text pipeline, ported from engine/src/gpu_text.zig at stzlib 9f08c4dec function for
//! function -- SheenBidi splits the first paragraph into visual-order runs with levels, HarfBuzz shapes each run (split
//! by what each font of the fallback chain can draw), stb_truetype fills glyph shapes. CPU-side: no device.
//!
//! WHO READS THE FONT FILE: HarfBuzz, and nobody else, as in the Zig since stzlib 191627a86 (RADAR-USB2SHELL-01 (a)).
//! stb_truetype says of itself "do not use this on untrusted font files": it follows the file's offsets unchecked, and
//! an altered font ended the program or read outside its memory. HarfBuzz checks every table before it reads it, so the
//! outlines and boxes come from HarfBuzz, and stb_truetype only fills shapes this module hands it.
//!
//! The Zig's file-level `fonts` table and its reused HarfBuzz buffer are one static Mutex here; ids are the Zig's own
//! integers, (generation << 32) | (slot + 1). Every number is computed as the Zig computes it, in the same order.
//!
//! Where the Zig stops the host, the call is refused instead (`TextError::Refused`, which the bridge turns into a
//! refusal naming the native): a size whose `size * 64` rounds past a C int or is NaN (`@intFromFloat` for HarfBuzz's
//! scale), a text that is not UTF-8 handed to
//! justification (the Zig's Utf8Iterator reaches `catch unreachable`), and a length past a C int. Two fixed arrays of
//! the Zig are not kept: a bidi run split into more than 64 font segments shapes every segment here, where the Zig
//! drops the segments past the 64th; and an SVG outline number past 32 characters is written whole, where the Zig's
//! 32-byte buffer fails the outline. Both are divergences, listed with the port.

use crate::ffi_c as c;
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_i32, f32_of, f64_of_usize};

pub const OK: i32 = 0;
pub const STALE: i32 = 2;
pub const BAD_ARG: i32 = 3;

pub const MAX_FALLBACK: usize = 8;

/// Why a layout, a raster or an outline was not made. `Refused` is where the Zig stops the host.
#[derive(Debug, Clone, PartialEq)]
pub enum TextError {
    StaleFont,
    BadArg,
    BidiFailed,
    OutOfMemory,
    /// a glyph no picture can hold: the box is the font file's word
    TooLarge,
    Refused(String),
}

// ---------------------------------------------------------------- font table

struct FontSlot {
    /// owned copy of the font file bytes: HarfBuzz's blob reads it in place, through its pointer, so it is held and
    /// never read here
    #[allow(dead_code)]
    data: Vec<u8>,
    blob: *mut c::HbBlob,
    face: *mut c::HbFace,
    font: *mut c::HbFont,
    /// the face at one unit per font unit: glyph outlines and boxes
    outline: *mut c::HbFont,
    /// cubic outlines (CFF); else quadratic (glyf)
    cff: bool,
    upem: u32,
    generation: u32,
    live: bool,
    fallbacks: [i64; MAX_FALLBACK],
    n_fallbacks: u8,
}

impl FontSlot {
    fn new() -> FontSlot {
        FontSlot {
            data: Vec::new(),
            blob: std::ptr::null_mut(),
            face: std::ptr::null_mut(),
            font: std::ptr::null_mut(),
            outline: std::ptr::null_mut(),
            cff: false,
            upem: 0,
            generation: 1,
            live: false,
            fallbacks: [0; MAX_FALLBACK],
            n_fallbacks: 0,
        }
    }
}

struct Text {
    fonts: Vec<FontSlot>,
    /// reused; single-threaded contract
    shape_buf: *mut c::HbBuffer,
    /// the outline callbacks below, made once
    pen: *mut c::HbDrawFuncs,
}

// SAFETY: the HarfBuzz objects and the font bytes they point into are owned by this table alone and reached only
// through the Mutex below, one caller at a time -- the Zig's single-threaded contract, kept by the lock.
unsafe impl Send for Text {}

static TEXT: Mutex<Text> = Mutex::new(Text { fonts: Vec::new(), shape_buf: std::ptr::null_mut(), pen: std::ptr::null_mut() });

fn text() -> MutexGuard<'static, Text> {
    TEXT.lock().unwrap_or_else(|p| p.into_inner())
}

fn make_id(slot: usize, generation: u32) -> i64 {
    let idx = i64::try_from(slot + 1).unwrap_or(i64::MAX);
    (i64::from(generation) << 32) | idx
}

fn slot_of(t: &Text, id: i64) -> Option<usize> {
    let idx = id & 0xffff_ffff;
    let len = i64::try_from(t.fonts.len()).unwrap_or(i64::MAX);
    if idx <= 0 || idx > len {
        return None;
    }
    let slot = usize::try_from(idx - 1).ok()?;
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    let s = &t.fonts[slot];
    if !s.live || s.generation != generation {
        return None;
    }
    Some(slot)
}

/// NAME A FONT TO ASK when this one cannot answer: OK, STALE for an unknown primary, BAD_ARG for an unknown fallback,
/// a font naming itself, or a chain at its limit; adding one already there is OK and changes nothing.
pub fn font_add_fallback(font_id: i64, fb_id: i64) -> i32 {
    let mut t = text();
    let Some(slot) = slot_of(&t, font_id) else { return STALE };
    if slot_of(&t, fb_id).is_none() {
        return BAD_ARG;
    }
    if fb_id == font_id {
        return BAD_ARG;
    }
    let s = &mut t.fonts[slot];
    if usize::from(s.n_fallbacks) >= MAX_FALLBACK {
        return BAD_ARG;
    }
    for i in 0..usize::from(s.n_fallbacks) {
        if s.fallbacks[i] == fb_id {
            return OK;
        }
    }
    s.fallbacks[usize::from(s.n_fallbacks)] = fb_id;
    s.n_fallbacks += 1;
    OK
}

pub fn font_fallback_count(font_id: i64) -> i32 {
    let t = text();
    let Some(slot) = slot_of(&t, font_id) else { return -1 };
    i32::from(t.fonts[slot].n_fallbacks)
}

pub fn font_clear_fallbacks(font_id: i64) -> i32 {
    let mut t = text();
    let Some(slot) = slot_of(&t, font_id) else { return STALE };
    t.fonts[slot].n_fallbacks = 0;
    OK
}

/// Whether the face has a table of that name, with bytes in it.
fn has_table(face: *mut c::HbFace, tag: [u8; 4]) -> bool {
    // SAFETY: a live face; the blob is ours to release, once.
    unsafe {
        let b = c::hb_face_reference_table(face, u32::from_be_bytes(tag));
        let n = c::hb_blob_get_length(b);
        c::hb_blob_destroy(b);
        n > 0
    }
}

/// Load a font from memory (TTF/OTF bytes): one font, not a collection, with a character map, its metrics and outlines
/// of one of the two kinds. A generation-keyed id, 0 on refusal. A reused slot keeps the fallback chain it had, as the Zig's does.
pub fn font_load(bytes: &[u8]) -> Result<i64, String> {
    if bytes.len() < 12 {
        return Ok(0);
    }
    let Ok(length) = c_uint::try_from(bytes.len()) else {
        return Err(format!(
            "the font is {} bytes, past the 4 GB a HarfBuzz blob holds (the Zig's @intCast stops the host there)",
            bytes.len()
        ));
    };
    let mut copy: Vec<u8> = Vec::new();
    if copy.try_reserve_exact(bytes.len()).is_err() {
        return Ok(0);
    }
    copy.extend_from_slice(bytes);
    let mut t = text();
    // SAFETY: the blob reads `copy`, whose heap buffer does not move while the slot owns it, and is destroyed before
    // the bytes are freed (font_free, or the refusals below); the face and font are HarfBuzz's own objects.
    let (blob, face, nglyphs) = unsafe {
        let blob = c::hb_blob_create(copy.as_ptr().cast::<c_char>(), length, c::HB_MEMORY_MODE_READONLY, std::ptr::null_mut(), None);
        let face = c::hb_face_create(blob, 0);
        (blob, face, c::hb_face_get_glyph_count(face))
    };
    let quad = has_table(face, *b"glyf") && has_table(face, *b"loca");
    let cff = !quad && has_table(face, *b"CFF ");
    let whole = !copy.starts_with(b"ttcf")
        && (quad || cff)
        && [*b"cmap", *b"head", *b"hhea", *b"hmtx"].into_iter().all(|t| has_table(face, t));
    if !whole || nglyphs == 0 {
        // SAFETY: the face and blob made just above, destroyed once.
        unsafe {
            c::hb_face_destroy(face);
            c::hb_blob_destroy(blob);
        }
        return Ok(0);
    }
    // SAFETY: a face HarfBuzz made just above.
    let font = unsafe { c::hb_font_create(face) };

    let mut slot = t.fonts.len();
    for (i, s) in t.fonts.iter().enumerate() {
        if !s.live {
            slot = i;
            break;
        }
    }
    if slot == t.fonts.len() {
        if t.fonts.try_reserve(1).is_err() {
            // SAFETY: the font, face and blob made above, destroyed once.
            unsafe {
                c::hb_font_destroy(font);
                c::hb_face_destroy(face);
                c::hb_blob_destroy(blob);
            }
            return Ok(0);
        }
        t.fonts.push(FontSlot::new());
    }
    let s = &mut t.fonts[slot];
    s.data = copy;
    s.blob = blob;
    s.face = face;
    s.font = font;
    // SAFETY: the face made above; the outline font's scale is the units per em, so one unit is one font unit.
    (s.upem, s.outline) = unsafe { (c::hb_face_get_upem(face), c::hb_font_create(face)) };
    s.cff = cff;
    s.live = true;
    Ok(make_id(slot, s.generation))
}

pub fn font_free(id: i64) -> i32 {
    let mut t = text();
    let Some(slot) = slot_of(&t, id) else { return STALE };
    let s = &mut t.fonts[slot];
    // SAFETY: the slot's own HarfBuzz objects, each destroyed once (the pointers are cleared below), before the bytes
    // they read are freed.
    unsafe {
        for f in [s.font, s.outline] {
            if !f.is_null() {
                c::hb_font_destroy(f);
            }
        }
        if !s.face.is_null() {
            c::hb_face_destroy(s.face);
        }
        if !s.blob.is_null() {
            c::hb_blob_destroy(s.blob);
        }
    }
    s.data = Vec::new();
    s.font = std::ptr::null_mut();
    s.outline = std::ptr::null_mut();
    s.face = std::ptr::null_mut();
    s.blob = std::ptr::null_mut();
    s.live = false;
    s.generation = s.generation.wrapping_add(1);
    OK
}

pub fn font_glyph_count(id: i64) -> f64 {
    let t = text();
    let Some(slot) = slot_of(&t, id) else { return -1.0 };
    // SAFETY: a live slot's face.
    f64::from(unsafe { c::hb_face_get_glyph_count(t.fonts[slot].face) })
}

// ---------------------------------------------------------------- layout

#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    /// post-shaping: a GLYPH id, never a codepoint
    pub gid: u32,
    /// which font answered: the gid means nothing without it
    pub font: i64,
    /// pen position + x-offset, px, visual left to right: the DRAW x
    pub x: f64,
    /// y-offset from the baseline, px (positive up, HarfBuzz's convention)
    pub y: f64,
    /// BYTE index into the UTF-8 input: the cluster's first byte
    pub cluster: u32,
    /// pen position, px, before this glyph's offset
    pub pen: f64,
    /// x-advance, px
    pub adv: f64,
    /// BYTE index one past the cluster's last byte
    pub cl_end: u32,
    /// UAX#9 embedding level of the glyph's run; odd = RTL
    pub level: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub glyphs: Vec<Glyph>,
    /// total advance, px
    pub width: f64,
    /// visual runs
    pub run_count: usize,
    pub ascender: f64,
    pub descender: f64,
    pub line_gap: f64,
    pub para_rtl: bool,
    /// the column's extent when the flow is vertical; 0 for horizontal text
    pub height: f64,
    pub vertical: bool,
    pub fallback_glyphs: u32,
    pub notdef_glyphs: u32,
    pub ink_top: f64,
    pub ink_bottom: f64,
    pub justified: bool,
    pub kashidas: u32,
    pub space_stretch: f64,
}

impl Layout {
    pub fn line_height(&self) -> f64 {
        self.ascender + self.descender + self.line_gap
    }
}

/// HarfBuzz's scale for a size: round(size * 64), a C int. The Zig's @intFromFloat stops the host for NaN or past
/// a C int; here that is a refusal.
fn hb_scale_of(size_px: f64) -> Result<c_int, TextError> {
    cut_i32((size_px * 64.0).round(), "the size times 64").map_err(TextError::Refused)
}

fn c_int_of(n: usize, what: &str) -> Result<c_int, TextError> {
    c_int::try_from(n).map_err(|_| TextError::Refused(format!("{what} is {n}, past a C int (the Zig's @intCast stops the host there)")))
}

fn c_uint_of(n: usize, what: &str) -> Result<c_uint, TextError> {
    c_uint::try_from(n).map_err(|_| TextError::Refused(format!("{what} is {n}, past a C unsigned int (the Zig's @intCast stops the host there)")))
}

fn u32_of(n: usize, what: &str) -> Result<u32, TextError> {
    u32::try_from(n).map_err(|_| TextError::Refused(format!("{what} is {n}, past a 32-bit count (the Zig's @intCast stops the host there)")))
}

fn push(out: &mut Vec<Glyph>, g: Glyph) -> Result<(), TextError> {
    out.try_reserve(1).map_err(|_| TextError::OutOfMemory)?;
    out.push(g);
    Ok(())
}

/// Fill cl_end for one run's glyphs. Within a run HarfBuzz clusters are monotonic in LOGICAL order, so the byte a
/// cluster ends at is the next DISTINCT cluster value logically after it -- the next entry forward in an LTR run's
/// array, the next entry backward in an RTL one. The logically last cluster ends at the run's end.
fn fill_cluster_ends(slice: &mut [Glyph], rtl: bool, run_end: u32) {
    if slice.is_empty() {
        return;
    }
    let mut next = run_end;
    if !rtl {
        let mut i = slice.len();
        while i > 0 {
            i -= 1;
            if i + 1 < slice.len() && slice[i].cluster != slice[i + 1].cluster {
                next = slice[i + 1].cluster;
            }
            slice[i].cl_end = next;
        }
    } else {
        for i in 0..slice.len() {
            if i > 0 && slice[i].cluster != slice[i - 1].cluster {
                next = slice[i - 1].cluster;
            }
            slice[i].cl_end = next;
        }
    }
}

/// Does this face have a glyph for this codepoint? Asked of HarfBuzz's cmap, the table the shaper reads.
fn covers_cp(t: &Text, slot: usize, cp: u32) -> bool {
    let mut gid: c::HbCodepoint = 0;
    // SAFETY: a live slot's font; gid is a place for the answer.
    if unsafe { c::hb_font_get_nominal_glyph(t.fonts[slot].font, cp, &raw mut gid) } == 0 {
        return false;
    }
    gid != 0
}

/// A combining mark or a format character inherits the segment it arrives in.
fn is_attaching(cp: u32) -> bool {
    // SAFETY: HarfBuzz's default Unicode functions, a static object.
    let cat = unsafe { c::hb_unicode_general_category(c::hb_unicode_funcs_get_default(), cp) };
    cat == c::HB_UNICODE_GENERAL_CATEGORY_NON_SPACING_MARK
        || cat == c::HB_UNICODE_GENERAL_CATEGORY_SPACING_MARK
        || cat == c::HB_UNICODE_GENERAL_CATEGORY_ENCLOSING_MARK
        || cat == c::HB_UNICODE_GENERAL_CATEGORY_FORMAT
}

/// The first font in the chain that can answer, the primary first; the primary when nobody can.
fn font_for_cp(t: &Text, prim_slot: usize, cp: u32) -> usize {
    if covers_cp(t, prim_slot, cp) {
        return prim_slot;
    }
    let s = &t.fonts[prim_slot];
    for i in 0..usize::from(s.n_fallbacks) {
        let Some(fb) = slot_of(t, s.fallbacks[i]) else { continue };
        if covers_cp(t, fb, cp) {
            return fb;
        }
    }
    prim_slot
}

/// Zig's std.unicode.utf8ByteSequenceLength: the length a first byte announces, or None for a byte that starts no
/// sequence (10xxxxxx, 11111xxx).
fn utf8_seq_len(b: u8) -> Option<usize> {
    match b {
        0x00..=0x7f => Some(1),
        0xc0..=0xdf => Some(2),
        0xe0..=0xef => Some(3),
        0xf0..=0xf7 => Some(4),
        _ => None,
    }
}

/// Zig's std.unicode.utf8Decode: one byte is its own value, whatever it is; 2 to 4 bytes are checked for
/// continuation bytes, overlong forms, surrogates and the Unicode range. None for an error.
fn utf8_decode(b: &[u8]) -> Option<u32> {
    let cont = |x: u8| x & 0b1100_0000 == 0b1000_0000;
    match b.len() {
        1 => Some(u32::from(b[0])),
        2 => {
            if !cont(b[1]) {
                return None;
            }
            let v = (u32::from(b[0] & 0b0001_1111) << 6) | u32::from(b[1] & 0b0011_1111);
            if v < 0x80 { None } else { Some(v) }
        }
        3 => {
            if !cont(b[1]) || !cont(b[2]) {
                return None;
            }
            let v = (u32::from(b[0] & 0b0000_1111) << 12) | (u32::from(b[1] & 0b0011_1111) << 6) | u32::from(b[2] & 0b0011_1111);
            if v < 0x800 || (0xd800..=0xdfff).contains(&v) { None } else { Some(v) }
        }
        4 => {
            if !cont(b[1]) || !cont(b[2]) || !cont(b[3]) {
                return None;
            }
            let v = (u32::from(b[0] & 0b0000_0111) << 18)
                | (u32::from(b[1] & 0b0011_1111) << 12)
                | (u32::from(b[2] & 0b0011_1111) << 6)
                | u32::from(b[3] & 0b0011_1111);
            if !(0x10000..=0x10ffff).contains(&v) { None } else { Some(v) }
        }
        _ => None,
    }
}

struct Seg {
    start: usize,
    len: usize,
    slot: usize,
}

/// ONE BIDI RUN, SPLIT BY WHAT EACH FONT CAN DRAW, then shaped piece by piece; the pieces of an RTL run are emitted
/// backwards (a vertical run reads top to bottom whatever its level, so its pieces stay in logical order). Every
/// segment is kept: the Zig keeps the first 64.
#[allow(clippy::too_many_arguments)]
fn shape_run_chained(
    t: &mut Text,
    prim_slot: usize,
    utf8: &[u8],
    offset: usize,
    length: usize,
    level: u8,
    size_px: f64,
    pen_x: &mut f64,
    out: &mut Vec<Glyph>,
    vertical: bool,
) -> Result<(), TextError> {
    let mut segs: Vec<Seg> = Vec::new();
    let end = offset + length;

    let mut seg_start = offset;
    let mut seg_slot = prim_slot;
    let mut open = false;
    let mut i = offset;
    while i < end {
        let n = utf8_seq_len(utf8[i]).unwrap_or(1);
        if i + n > end {
            break;
        }
        let Some(cp) = utf8_decode(&utf8[i..i + n]) else {
            i += n;
            continue;
        };
        let want = if open && is_attaching(cp) { seg_slot } else { font_for_cp(t, prim_slot, cp) };
        if !open {
            seg_slot = want;
            open = true;
        } else if want != seg_slot {
            segs.try_reserve(1).map_err(|_| TextError::OutOfMemory)?;
            segs.push(Seg { start: seg_start, len: i - seg_start, slot: seg_slot });
            seg_start = i;
            seg_slot = want;
        }
        i += n;
    }
    if open && end > seg_start {
        segs.try_reserve(1).map_err(|_| TextError::OutOfMemory)?;
        segs.push(Seg { start: seg_start, len: end - seg_start, slot: seg_slot });
    }
    let n_seg = segs.len();
    if n_seg == 0 {
        return Ok(());
    }

    let rtl = (level & 1) == 1;
    for k in 0..n_seg {
        let sg = &segs[if rtl && !vertical { n_seg - 1 - k } else { k }];
        shape_run(t, sg.slot, utf8, sg.start, sg.len, level, size_px, pen_x, out, vertical)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn shape_run(
    t: &mut Text,
    slot: usize,
    utf8: &[u8],
    offset: usize,
    length: usize,
    level: u8,
    size_px: f64,
    pen_x: &mut f64,
    out: &mut Vec<Glyph>,
    vertical: bool,
) -> Result<(), TextError> {
    let rtl = (level & 1) == 1;
    let first = out.len();
    let font = t.fonts[slot].font;
    let fid = make_id(slot, t.fonts[slot].generation);
    // the scale contract holds for EVERY font in the chain
    let seg_scale = hb_scale_of(size_px)?;
    let text_len = c_int_of(utf8.len(), "the text's length")?;
    let item_offset = c_uint_of(offset, "a run's offset")?;
    let item_len = c_int_of(length, "a run's length")?;
    let run_end = u32_of(offset + length, "a run's end")?;
    // SAFETY: a live slot's font and the module's own buffer, made once and reused; the text is lent for the call and
    // HarfBuzz copies what it reads from it.
    let (infos, poss) = unsafe {
        c::hb_font_set_scale(font, seg_scale, seg_scale);
        if t.shape_buf.is_null() {
            t.shape_buf = c::hb_buffer_create();
        }
        let buf = t.shape_buf;
        c::hb_buffer_reset(buf);
        // full text in, item window = this run: joining context crosses run edges
        c::hb_buffer_add_utf8(buf, utf8.as_ptr().cast::<c_char>(), text_len, item_offset, item_len);
        c::hb_buffer_guess_segment_properties(buf);
        c::hb_buffer_set_direction(
            buf,
            if vertical {
                c::HB_DIRECTION_TTB
            } else if rtl {
                c::HB_DIRECTION_RTL
            } else {
                c::HB_DIRECTION_LTR
            },
        );
        c::hb_shape(font, buf, std::ptr::null(), 0);
        let mut n: c_uint = 0;
        let infos = c::hb_buffer_get_glyph_infos(buf, &raw mut n);
        let poss = c::hb_buffer_get_glyph_positions(buf, &raw mut n);
        let n = usize::try_from(n).unwrap_or(0);
        let infos: Vec<c::HbGlyphInfo> = if n == 0 || infos.is_null() { Vec::new() } else { std::slice::from_raw_parts(infos, n).to_vec() };
        let poss: Vec<c::HbGlyphPosition> = if n == 0 || poss.is_null() { Vec::new() } else { std::slice::from_raw_parts(poss, n).to_vec() };
        (infos, poss)
    };
    for (info, pos) in infos.iter().zip(poss.iter()) {
        if vertical {
            // HarfBuzz reports a vertical advance as NEGATIVE (its y grows up); the pen travels DOWN, so the advance is
            // negated once, here. The glyph's y is written negative, as the renderer draws at `k.y - g.y`.
            let vadv = -f64::from(pos.y_advance) / 64.0;
            push(
                out,
                Glyph {
                    gid: info.codepoint,
                    font: fid,
                    x: f64::from(pos.x_offset) / 64.0,
                    y: -*pen_x + f64::from(pos.y_offset) / 64.0,
                    cluster: info.cluster,
                    pen: *pen_x,
                    adv: vadv,
                    cl_end: 0,
                    level,
                },
            )?;
            *pen_x += vadv;
            continue;
        }
        let adv = f64::from(pos.x_advance) / 64.0;
        push(
            out,
            Glyph {
                gid: info.codepoint,
                font: fid,
                x: *pen_x + f64::from(pos.x_offset) / 64.0,
                y: f64::from(pos.y_offset) / 64.0,
                cluster: info.cluster,
                pen: *pen_x,
                adv,
                cl_end: 0,
                level,
            },
        )?;
        *pen_x += adv;
    }
    fill_cluster_ends(&mut out[first..], rtl, run_end);
    Ok(())
}

/// The SheenBidi objects of one layout, released in the Zig's order (line, paragraph, algorithm) when it ends.
struct Bidi {
    algorithm: *mut c::SbAlgorithm,
    paragraph: *mut c::SbParagraph,
    line: *mut c::SbLine,
}

impl Drop for Bidi {
    fn drop(&mut self) {
        // SAFETY: each object was made by SheenBidi for this layout and is released once; a null one was never made.
        unsafe {
            if !self.line.is_null() {
                c::SBLineRelease(self.line);
            }
            if !self.paragraph.is_null() {
                c::SBParagraphRelease(self.paragraph);
            }
            if !self.algorithm.is_null() {
                c::SBAlgorithmRelease(self.algorithm);
            }
        }
    }
}

/// The pipeline entry: UTF-8 text + font + pixel size -> positioned glyph ids in VISUAL order.
pub fn text_layout(font_id: i64, utf8: &[u8], size_px: f64) -> Result<Layout, TextError> {
    text_layout_xt(font_id, utf8, size_px, false)
}

/// ...and which way it flows: vertical is the writing mode of a column (HarfBuzz's TTB direction).
pub fn text_layout_xt(font_id: i64, utf8: &[u8], size_px: f64, vertical: bool) -> Result<Layout, TextError> {
    let mut t = text();
    layout_xt(&mut t, font_id, utf8, size_px, vertical)
}

fn layout_xt(t: &mut Text, font_id: i64, utf8: &[u8], size_px: f64, vertical: bool) -> Result<Layout, TextError> {
    let slot = slot_of(t, font_id).ok_or(TextError::StaleFont)?;
    if size_px <= 0.0 || utf8.is_empty() {
        return Err(TextError::BadArg);
    }

    // scale contract: size_px * 64 across the em
    let hb_scale = hb_scale_of(size_px)?;
    // SAFETY: a live slot's font.
    unsafe { c::hb_font_set_scale(t.fonts[slot].font, hb_scale, hb_scale) };

    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut pen_x: f64 = 0.0;
    let mut run_count: usize = 0;

    // UAX#9: first paragraph, visual-order runs with levels
    let seq = c::SbCodepointSequence {
        string_encoding: c::SB_STRING_ENCODING_UTF8,
        string_buffer: utf8.as_ptr().cast_mut().cast::<c_void>(),
        string_length: utf8.len(),
    };
    let mut bidi = Bidi { algorithm: std::ptr::null_mut(), paragraph: std::ptr::null_mut(), line: std::ptr::null_mut() };
    // SAFETY: SheenBidi reads the text through `seq` while the algorithm lives, which `bidi` ends within this
    // function, while `utf8` is lent; the paragraph and line are made from the algorithm and released before it.
    let runs: Vec<c::SbRun> = unsafe {
        bidi.algorithm = c::SBAlgorithmCreate(&raw const seq);
        if bidi.algorithm.is_null() {
            return Err(TextError::BidiFailed);
        }
        bidi.paragraph = c::SBAlgorithmCreateParagraph(bidi.algorithm, 0, utf8.len(), c::SB_LEVEL_DEFAULT_LTR);
        if bidi.paragraph.is_null() {
            return Err(TextError::BidiFailed);
        }
        let par_len = c::SBParagraphGetLength(bidi.paragraph);
        bidi.line = c::SBParagraphCreateLine(bidi.paragraph, 0, par_len);
        if bidi.line.is_null() {
            return Err(TextError::BidiFailed);
        }
        let n_runs = c::SBLineGetRunCount(bidi.line);
        let p = c::SBLineGetRunsPtr(bidi.line);
        if n_runs == 0 || p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p, n_runs).to_vec() }
    };
    // SAFETY: the paragraph made above, alive until `bidi` drops.
    let para_level = unsafe { c::SBParagraphGetBaseLevel(bidi.paragraph) };

    if vertical {
        // ONE COLUMN, ONE FLOW: the runs in LOGICAL order, the visual reordering not applied
        run_count = runs.len();
        for r in &runs {
            if r.length == 0 {
                continue;
            }
            shape_run_chained(t, slot, utf8, r.offset, r.length, r.level, size_px, &mut pen_x, &mut glyphs, true)?;
        }
    } else {
        for r in &runs {
            if r.length == 0 {
                continue;
            }
            run_count += 1;
            shape_run_chained(t, slot, utf8, r.offset, r.length, r.level, size_px, &mut pen_x, &mut glyphs, false)?;
        }
    }

    // what the chain did, counted from the glyphs themselves
    let mut n_fb: u32 = 0;
    let mut n_nd: u32 = 0;
    let prim_id = make_id(slot, t.fonts[slot].generation);
    for g in &glyphs {
        if g.font != prim_id {
            n_fb += 1;
        }
        if g.gid == 0 {
            n_nd += 1;
        }
    }

    // vertical metrics from the SAME scaled font the positions came from
    let mut ext = c::HbFontExtents::default();
    let mut asc: f64 = 0.0;
    let mut desc: f64 = 0.0;
    let mut gap: f64 = 0.0;
    // SAFETY: a live slot's font; ext is a place for the answer.
    if unsafe { c::hb_font_get_h_extents(t.fonts[slot].font, &raw mut ext) } != 0 {
        asc = f64::from(ext.ascender) / 64.0;
        desc = -f64::from(ext.descender) / 64.0; // hb reports it negative
        gap = f64::from(ext.line_gap) / 64.0;
    }

    // the ink, per glyph, from the glyph's OWN font
    let mut ink_top: f64 = 0.0;
    let mut ink_bottom: f64 = 0.0;
    for g in &glyphs {
        let mut ge = c::HbGlyphExtents::default();
        let gslot = slot_of(t, g.font).unwrap_or(slot);
        // SAFETY: a live slot's font; ge is a place for the answer.
        if unsafe { c::hb_font_get_glyph_extents(t.fonts[gslot].font, g.gid, &raw mut ge) } == 0 {
            continue;
        }
        if ge.width == 0 && ge.height == 0 {
            continue;
        }
        let top = g.y + f64::from(ge.y_bearing) / 64.0;
        let bottom = g.y + f64::from(ge.y_bearing + ge.height) / 64.0;
        if top > ink_top {
            ink_top = top;
        }
        if -bottom > ink_bottom {
            ink_bottom = -bottom;
        }
    }

    Ok(Layout {
        glyphs,
        width: if vertical { 0.0 } else { pen_x },
        height: if vertical { pen_x } else { 0.0 },
        vertical,
        run_count,
        fallback_glyphs: n_fb,
        notdef_glyphs: n_nd,
        ascender: asc,
        descender: desc,
        line_gap: gap,
        para_rtl: (para_level & 1) == 1,
        ink_top,
        ink_bottom,
        justified: false,
        kashidas: 0,
        space_stretch: 0.0,
    })
}

// ------------------------------------------------ justification (GR2e)
//
// Kashida first, at ONE position per word (the join before its last letter, where this face joins those two
// characters and the word keeps its ink), re-shaping after every tatweel; the remainder on the spaces. Never
// compressed. The reasons are in gpu_text.zig's own header to this section.

const TATWEEL: &[u8] = b"\xd9\x80"; // U+0640 ARABIC TATWEEL, 2 bytes in UTF-8
const TATWEEL_CP: u32 = 0x0640;
const MAX_JUST_ROUNDS: usize = 400;
const MAX_TATWEEL_PER_POINT: u32 = 10;

/// Shape a short string and answer the glyph id whose cluster is the byte asked for; 0 when nothing claims it.
fn gid_of_cluster(t: &mut Text, slot: usize, utf8: &[u8], want: u32) -> u32 {
    let font = t.fonts[slot].font;
    if font.is_null() {
        return 0;
    }
    let Ok(len) = c_int::try_from(utf8.len()) else { return 0 };
    // SAFETY: a live slot's font and the module's own buffer; the text is lent for the call.
    unsafe {
        if t.shape_buf.is_null() {
            t.shape_buf = c::hb_buffer_create();
        }
        let buf = t.shape_buf;
        c::hb_buffer_reset(buf);
        c::hb_buffer_add_utf8(buf, utf8.as_ptr().cast::<c_char>(), len, 0, len);
        c::hb_buffer_guess_segment_properties(buf);
        c::hb_shape(font, buf, std::ptr::null(), 0);
        let mut n: c_uint = 0;
        let infos = c::hb_buffer_get_glyph_infos(buf, &raw mut n);
        let n = usize::try_from(n).unwrap_or(0);
        if n == 0 || infos.is_null() {
            return 0;
        }
        for info in std::slice::from_raw_parts(infos, n) {
            if info.cluster == want {
                return info.codepoint;
            }
        }
    }
    0
}

/// A codepoint's UTF-8 bytes, as Zig's utf8Encode makes them; None for a surrogate or past U+10FFFF.
fn utf8_encode(cp: u32, buf: &mut [u8]) -> Option<usize> {
    let ch = char::from_u32(cp)?;
    Some(ch.encode_utf8(buf).len())
}

/// The glyph a face gives `cp` when the NEXT character is `next`.
fn gid_before(t: &mut Text, slot: usize, cp: u32, next: u32) -> u32 {
    let mut buf = [0u8; 8];
    let Some(n1) = utf8_encode(cp, &mut buf[..]) else { return 0 };
    let Some(n2) = utf8_encode(next, &mut buf[n1..]) else { return 0 };
    gid_of_cluster(t, slot, &buf[..n1 + n2], 0)
}

/// ...and the glyph it gives `cp` when the PREVIOUS character is `prev`.
fn gid_after(t: &mut Text, slot: usize, cp: u32, prev: u32) -> u32 {
    let mut buf = [0u8; 8];
    let Some(n1) = utf8_encode(prev, &mut buf[..]) else { return 0 };
    let Some(n2) = utf8_encode(cp, &mut buf[n1..]) else { return 0 };
    let want = u32::try_from(n1).unwrap_or(0);
    gid_of_cluster(t, slot, &buf[..n1 + n2], want)
}

/// Does this letter join to the one after it, in THIS face: a tatweel after it changes its glyph where a space does
/// not.
fn joins_forward(t: &mut Text, slot: usize, cp: u32) -> bool {
    let with_join = gid_before(t, slot, cp, TATWEEL_CP);
    let alone = gid_before(t, slot, cp, u32::from(b' '));
    with_join != 0 && with_join != alone
}

fn joins_backward(t: &mut Text, slot: usize, cp: u32) -> bool {
    let with_join = gid_after(t, slot, cp, TATWEEL_CP);
    let alone = gid_after(t, slot, cp, u32::from(b' '));
    with_join != 0 && with_join != alone
}

/// Four shapings per distinct codepoint, asked once; 64 kept, as the Zig keeps them (a codepoint past them is asked
/// again, with the same answer).
struct JoinCache {
    cps: [u32; 64],
    fwd: [bool; 64],
    bwd: [bool; 64],
    n: usize,
}

impl JoinCache {
    fn get(&mut self, t: &mut Text, slot: usize, cp: u32) -> (bool, bool) {
        for i in 0..self.n {
            if self.cps[i] == cp {
                return (self.fwd[i], self.bwd[i]);
            }
        }
        let f = joins_forward(t, slot, cp);
        let b = joins_backward(t, slot, cp);
        if self.n < self.cps.len() {
            self.cps[self.n] = cp;
            self.fwd[self.n] = f;
            self.bwd[self.n] = b;
            self.n += 1;
        }
        (f, b)
    }
}

fn is_space_cp(cp: u32) -> bool {
    cp == u32::from(b' ') || cp == u32::from(b'\t') || cp == u32::from(b'\n') || cp == u32::from(b'\r') || cp == 0x00A0
}

/// Zig's std.unicode.Utf8Iterator.nextCodepoint, whose `catch unreachable` stops the host on a byte that starts no
/// sequence, a sequence cut by the text's end, or a sequence that does not decode: a refusal here.
fn next_codepoint(bytes: &[u8], i: &mut usize) -> Result<Option<u32>, TextError> {
    if *i >= bytes.len() {
        return Ok(None);
    }
    let bad = || TextError::Refused(String::from("the text is not UTF-8, which justification reads codepoint by codepoint (the Zig stops the host there)"));
    let n = utf8_seq_len(bytes[*i]).ok_or_else(bad)?;
    if *i + n > bytes.len() {
        return Err(bad());
    }
    let cp = utf8_decode(&bytes[*i..*i + n]).ok_or_else(bad)?;
    *i += n;
    Ok(Some(cp))
}

/// ONE POSITION PER WORD: the join before the word's LAST letter, where this face joins those two characters and an
/// elongation there keeps the word's ink.
fn kashida_points(t: &mut Text, slot: usize, font_id: i64, utf8: &[u8], size_px: f64) -> Result<Vec<usize>, TextError> {
    let mut out: Vec<usize> = Vec::new();
    let mut cache = JoinCache { cps: [0; 64], fwd: [false; 64], bwd: [false; 64], n: 0 };
    let mut it: usize = 0;
    let mut w_start: usize = 0;
    let mut p_cp: u32 = 0;
    let mut l_off: usize = 0;
    let mut l_cp: u32 = 0;
    let mut n_in_word: usize = 0;

    loop {
        let at = it;
        let cp_opt = next_codepoint(utf8, &mut it)?;
        let ended = match cp_opt {
            None => true,
            Some(cp) => is_space_cp(cp),
        };
        if ended {
            if n_in_word >= 2 {
                let a = cache.get(t, slot, p_cp);
                let b = cache.get(t, slot, l_cp);
                if a.0 && b.1 && word_keeps_its_ink(t, font_id, &utf8[w_start..at], l_off - w_start, size_px) {
                    out.try_reserve(1).map_err(|_| TextError::OutOfMemory)?;
                    out.push(l_off);
                }
            }
            n_in_word = 0;
            if cp_opt.is_none() {
                break;
            }
            w_start = it;
            continue;
        }
        if n_in_word == 0 {
            w_start = at;
        }
        p_cp = l_cp;
        l_off = at;
        l_cp = cp_opt.unwrap_or(0);
        n_in_word += 1;
    }
    Ok(out)
}

/// AN ELONGATION MAY ADD INK; IT MAY NEVER LOSE ANY: refused when the candidate reaches less far, above the baseline or
/// below it, than the text it replaces (by more than 2% of the size).
fn keeps_its_ink(nat_top: f64, nat_bottom: f64, cand: &Layout, size_px: f64) -> bool {
    let eps = 0.02 * size_px;
    cand.ink_top >= nat_top - eps && cand.ink_bottom >= nat_bottom - eps
}

/// The word with one tatweel inserted at `at`, shaped -- and whether that cost it any ink.
fn word_keeps_its_ink(t: &mut Text, font_id: i64, word: &[u8], at: usize, size_px: f64) -> bool {
    let Ok(nat) = layout_xt(t, font_id, word, size_px, false) else { return false };
    let mut buf: Vec<u8> = Vec::new();
    if buf.try_reserve_exact(word.len() + TATWEEL.len()).is_err() {
        return false;
    }
    buf.extend_from_slice(&word[..at]);
    buf.extend_from_slice(TATWEEL);
    buf.extend_from_slice(&word[at..]);
    let Ok(cand) = layout_xt(t, font_id, &buf, size_px, false) else { return false };
    keeps_its_ink(nat.ink_top, nat.ink_bottom, &cand, size_px)
}

/// The text with `counts[i]` tatweels inserted before `points[i]`.
fn elongated(utf8: &[u8], points: &[usize], counts: &[u32]) -> Result<Vec<u8>, TextError> {
    let mut total: usize = utf8.len();
    for &k in counts {
        total += usize::try_from(k).unwrap_or(0) * TATWEEL.len();
    }
    let mut buf: Vec<u8> = Vec::new();
    buf.try_reserve_exact(total).map_err(|_| TextError::OutOfMemory)?;
    let mut r: usize = 0;
    for (i, &pt) in points.iter().enumerate() {
        buf.extend_from_slice(&utf8[r..pt]);
        r = pt;
        for _ in 0..counts[i] {
            buf.extend_from_slice(TATWEEL);
        }
    }
    buf.extend_from_slice(&utf8[r..]);
    Ok(buf)
}

/// A byte offset in the ELONGATED text, back in the CALLER'S text; a byte inside an inserted run maps to the join it
/// was inserted at.
fn original_byte(b: u32, points: &[usize], counts: &[u32], orig_len: usize) -> u32 {
    let bu = usize::try_from(b).unwrap_or(usize::MAX);
    let mut inserted: usize = 0;
    for (i, &pt) in points.iter().enumerate() {
        let at = pt + inserted; // where this run of tatweels begins
        let run = usize::try_from(counts[i]).unwrap_or(0) * TATWEEL.len();
        if bu <= at {
            break;
        }
        if bu < at + run {
            return u32::try_from(pt).unwrap_or(u32::MAX);
        }
        inserted += run;
    }
    let o = bu.saturating_sub(inserted);
    u32::try_from(if o > orig_len { orig_len } else { o }).unwrap_or(u32::MAX)
}

fn remap_clusters(l: &mut Layout, points: &[usize], counts: &[u32], orig_len: usize) {
    for g in &mut l.glyphs {
        g.cluster = original_byte(g.cluster, points, counts, orig_len);
        g.cl_end = original_byte(g.cl_end, points, counts, orig_len);
    }
}

fn is_space_at(utf8: &[u8], cluster: u32) -> bool {
    usize::try_from(cluster).ok().and_then(|i| utf8.get(i)).is_some_and(|&b| b == b' ')
}

/// THE REMAINDER, ON THE SPACES: what the last whole tatweel could not buy, shared over the inter-word spaces. What
/// each space grew by; 0 when there was no space to grow.
fn stretch_spaces(l: &mut Layout, utf8: &[u8], deficit: f64) -> f64 {
    if deficit <= 0.0 {
        return 0.0;
    }
    let mut n_sp: usize = 0;
    for g in &l.glyphs {
        if is_space_at(utf8, g.cluster) {
            n_sp += 1;
        }
    }
    if n_sp == 0 {
        return 0.0;
    }
    let each = deficit / f64_of_usize(n_sp);
    let mut shift: f64 = 0.0;
    for g in &mut l.glyphs {
        g.pen += shift;
        g.x += shift;
        if is_space_at(utf8, g.cluster) {
            g.adv += each;
            shift += each;
        }
    }
    l.width += shift;
    each
}

/// A LINE, STRETCHED TO FILL A WIDTH: kashida first, spaces last. The natural line comes back untouched,
/// justified = false, when the target is no wider than the text or when the line offers nothing to stretch.
pub fn text_layout_justified(font_id: i64, utf8: &[u8], size_px: f64, target_px: f64) -> Result<Layout, TextError> {
    let mut t = text();
    layout_justified(&mut t, font_id, utf8, size_px, target_px)
}

fn layout_justified(t: &mut Text, font_id: i64, utf8: &[u8], size_px: f64, target_px: f64) -> Result<Layout, TextError> {
    let slot = slot_of(t, font_id).ok_or(TextError::StaleFont)?;
    let natural = layout_xt(t, font_id, utf8, size_px, false)?;
    if !(target_px > natural.width) {
        return Ok(natural); // never compress
    }

    let points = kashida_points(t, slot, font_id, utf8, size_px)?;

    let nat_top = natural.ink_top;
    let nat_bottom = natural.ink_bottom;
    let mut best = natural;
    let mut counts: Vec<u32> = vec![0; points.len()];
    let mut n_kashida: u32 = 0;

    if !points.is_empty() {
        let mut retired = vec![false; points.len()];

        let mut idx: usize = 0;
        let mut round: usize = 0;
        let mut stalled: usize = 0; // consecutive points that could take no more
        while round < MAX_JUST_ROUNDS && stalled < points.len() {
            if retired[idx] || counts[idx] >= MAX_TATWEEL_PER_POINT {
                stalled += 1;
                idx = (idx + 1) % points.len();
                round += 1;
                continue;
            }
            counts[idx] += 1;
            let Ok(txt) = elongated(utf8, &points, &counts) else {
                counts[idx] -= 1;
                break;
            };
            let Ok(cand) = layout_xt(t, font_id, &txt, size_px, false) else {
                counts[idx] -= 1;
                break;
            };
            if cand.width > target_px {
                // ONE TOO MANY, given back: the spaces close the difference a moment later
                counts[idx] -= 1;
                break;
            }
            if !keeps_its_ink(nat_top, nat_bottom, &cand, size_px) {
                // a safety net behind the per-word test: the point is retired rather than retried
                counts[idx] -= 1;
                retired[idx] = true;
                stalled += 1;
                idx = (idx + 1) % points.len();
                round += 1;
                continue;
            }
            best = cand;
            n_kashida += 1;
            stalled = 0;
            idx = (idx + 1) % points.len();
            round += 1;
        }
        if n_kashida > 0 {
            remap_clusters(&mut best, &points, &counts, utf8.len());
        }
    }

    let deficit = target_px - best.width;
    let each = stretch_spaces(&mut best, utf8, deficit);
    best.kashidas = n_kashida;
    best.space_stretch = each;
    best.justified = n_kashida > 0 || each > 0.0;
    Ok(best)
}

// ------------------------------------------------- reversibility (§0, GUI)
//
// The two queries every platform IME demands of a layout: the screen rect of a byte range, and the byte at a point
// with its leading/trailing affinity. Coordinates: x from the text's origin, y DOWN from the baseline at 0.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub top: f64,
    pub w: f64,
    pub h: f64,
}

fn rect_over(l: &Layout, x0: f64, x1: f64) -> Rect {
    Rect { x: x0, top: -l.ascender, w: x1 - x0, h: l.ascender + l.descender }
}

/// Every visual rect covering the LOGICAL byte range [start, end): one per maximal visual span of selected glyphs.
/// An empty range selects nothing.
pub fn rects_for_range(l: &Layout, start: u32, end: u32) -> Vec<Rect> {
    let mut out = Vec::new();
    if end <= start {
        return out;
    }
    let mut i: usize = 0;
    while i < l.glyphs.len() {
        let g = &l.glyphs[i];
        if !(g.cluster < end && g.cl_end > start) {
            i += 1;
            continue;
        }
        let mut x0 = g.pen;
        let mut x1 = g.pen + g.adv;
        i += 1;
        while i < l.glyphs.len() {
            let h = &l.glyphs[i];
            if !(h.cluster < end && h.cl_end > start) {
                break;
            }
            x0 = x0.min(h.pen);
            x1 = x1.max(h.pen + h.adv);
            i += 1;
        }
        out.push(rect_over(l, x0, x1));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// the cluster's FIRST byte
    pub index: u32,
    /// the caret belongs at the cluster's trailing edge
    pub trailing: bool,
    /// the resolved byte: trailing ? cl_end : cluster
    pub caret: u32,
}

/// The character at a point, with affinity; off either end clamps to the nearest glyph.
pub fn index_at_point(l: &Layout, x: f64) -> Hit {
    if l.glyphs.is_empty() {
        return Hit { index: 0, trailing: false, caret: 0 };
    }
    let mut pick: usize = 0;
    for (i, g) in l.glyphs.iter().enumerate() {
        pick = i;
        if x < g.pen + g.adv {
            break;
        }
    }
    let g = &l.glyphs[pick];
    let left_half = x < g.pen + g.adv / 2.0;
    let rtl = (g.level & 1) == 1;
    let trailing = if rtl { left_half } else { !left_half };
    Hit { index: g.cluster, trailing, caret: if trailing { g.cl_end } else { g.cluster } }
}

/// The zero-width caret rect for (index, trailing): exactly the pair `index_at_point` answers.
pub fn caret_rect(l: &Layout, index: u32, trailing: bool) -> Rect {
    if l.glyphs.is_empty() {
        return rect_over(l, 0.0, 0.0);
    }
    for i in 0..l.glyphs.len() {
        let g = &l.glyphs[i];
        if !(g.cluster <= index && index < g.cl_end) {
            continue;
        }
        let mut x0 = g.pen;
        let mut x1 = g.pen + g.adv;
        let mut j = i + 1;
        while j < l.glyphs.len() && l.glyphs[j].cluster == g.cluster {
            x0 = x0.min(l.glyphs[j].pen);
            x1 = x1.max(l.glyphs[j].pen + l.glyphs[j].adv);
            j += 1;
        }
        let rtl = (g.level & 1) == 1;
        let at = if rtl {
            if trailing { x0 } else { x1 }
        } else if trailing {
            x1
        } else {
            x0
        };
        return rect_over(l, at, at);
    }
    // past the last character: the paragraph's own direction decides which END of the line the caret sits at
    let at: f64 = if l.para_rtl { 0.0 } else { l.width };
    rect_over(l, at, at)
}

// ---------------------------------------------------------------- glyph raster

pub struct GlyphBitmap {
    pub w: u32,
    pub h: u32,
    /// bitmap left relative to the pen position
    pub xoff: i32,
    /// bitmap TOP relative to the baseline (negative = above)
    pub yoff: i32,
    /// w * h, 0..255 coverage
    pub gray: Vec<u8>,
}

/// The em-to-pixel scale of a font at a size: size / units per em, the mapping the layout uses.
fn em_scale(s: &FontSlot, size_px: f64) -> f32 {
    f32_of(size_px) / f32_of(f64::from(s.upem))
}

/// The top of a character's box above the baseline, in pixels at a size: gui_font.rs reads the 'x' for RmlUi's
/// x-height. None when the id is stale or the font has no such character.
#[allow(dead_code)] // stz_gui's alone; stz_gpu compiles this file too
pub fn char_top(id: i64, cp: u32, size_px: f64) -> Option<f64> {
    let t = text();
    let s = &t.fonts[slot_of(&t, id)?];
    let mut gid: c::HbCodepoint = 0;
    let mut e = c::HbGlyphExtents::default();
    // SAFETY: a live slot's font; the two answers are locals.
    let has = unsafe {
        c::hb_font_get_nominal_glyph(s.outline, cp, &raw mut gid) != 0
            && gid != 0
            && c::hb_font_get_glyph_extents(s.outline, gid, &raw mut e) != 0
    };
    has.then(|| f64::from(e.y_bearing) * f64::from(em_scale(s, size_px)))
}

// Each glyph's outline as stb_truetype's own vertices, in whole font units, rounded down as stb rounded the middle of two
// control points.

struct Pen {
    v: Vec<c::StbttVertex>,
    failed: bool,
}

/// A coordinate as the 16 bits of a vertex, rounded down and held inside them; NaN is the lowest.
fn unit(x: f32) -> i16 {
    if x.is_nan() || x <= -32768.0 {
        return i16::MIN;
    }
    if x >= 32767.0 {
        return i16::MAX;
    }
    i16::try_from(whole(x.floor())).unwrap_or(0)
}

/// A whole f32 as an i32; every caller's value is inside one.
fn whole(x: f32) -> i32 {
    cut_i32(f64::from(x), "a glyph's edge").unwrap_or(0)
}

fn put(pen: *mut c_void, kind: u8, p: [f32; 6]) {
    // SAFETY: the Pen glyph_vertices lends for the drawing of one glyph.
    let pen = unsafe { &mut *pen.cast::<Pen>() };
    if pen.v.len() >= 1 << 20 || pen.v.try_reserve(1).is_err() {
        pen.failed = true; // no glyph is a million strokes
    }
    if !pen.failed {
        let [x, y, cx, cy, cx1, cy1] = p.map(unit);
        pen.v.push(c::StbttVertex { x, y, cx, cy, cx1, cy1, kind, padding: 0 });
    }
}

type Funcs = *mut c::HbDrawFuncs;
type State = *mut c::HbDrawState;

unsafe extern "C" fn pen_move(_: Funcs, p: *mut c_void, _: State, x: f32, y: f32, _: *mut c_void) {
    put(p, 1, [x, y, 0.0, 0.0, 0.0, 0.0]);
}
unsafe extern "C" fn pen_line(_: Funcs, p: *mut c_void, _: State, x: f32, y: f32, _: *mut c_void) {
    put(p, 2, [x, y, 0.0, 0.0, 0.0, 0.0]);
}
unsafe extern "C" fn pen_quad(_: Funcs, p: *mut c_void, _: State, cx: f32, cy: f32, x: f32, y: f32, _: *mut c_void) {
    put(p, 3, [x, y, cx, cy, 0.0, 0.0]);
}
#[allow(clippy::too_many_arguments)] // hb-draw.h's own signature
unsafe extern "C" fn pen_cubic(_: Funcs, p: *mut c_void, _: State, cx: f32, cy: f32, cx1: f32, cy1: f32, x: f32, y: f32, _: *mut c_void) {
    put(p, 4, [x, y, cx, cy, cx1, cy1]);
}

/// A glyph's outline. Empty for a glyph with no ink or an unknown one.
fn glyph_vertices(t: &mut Text, slot: usize, gid: u32) -> Result<Vec<c::StbttVertex>, TextError> {
    if t.pen.is_null() {
        // SAFETY: HarfBuzz's own object, made once and kept; the callbacks take exactly hb-draw.h's arguments.
        unsafe {
            let f = c::hb_draw_funcs_create();
            c::hb_draw_funcs_set_move_to_func(f, pen_move, std::ptr::null_mut(), None);
            c::hb_draw_funcs_set_line_to_func(f, pen_line, std::ptr::null_mut(), None);
            c::hb_draw_funcs_set_quadratic_to_func(f, pen_quad, std::ptr::null_mut(), None);
            c::hb_draw_funcs_set_cubic_to_func(f, pen_cubic, std::ptr::null_mut(), None);
            c::hb_draw_funcs_make_immutable(f);
            t.pen = f;
        }
    }
    let mut pen = Pen { v: Vec::new(), failed: false };
    // SAFETY: a live slot's font and the callbacks above; `pen` is lent for this call only.
    unsafe { c::hb_font_draw_glyph(t.fonts[slot].outline, gid, t.pen, (&raw mut pen).cast()) };
    if pen.failed { Err(TextError::TooLarge) } else { Ok(pen.v) }
}

/// Where a quadratic a, k, z turns on one axis; z when it does not turn between its ends.
fn turn(a: f32, k: f32, z: f32) -> f32 {
    let d = a - 2.0 * k + z;
    if d == 0.0 {
        return z;
    }
    let t = (a - k) / d;
    if t > 0.0 && t < 1.0 { (1.0 - t) * (1.0 - t) * a + 2.0 * (1.0 - t) * t * k + t * t * z } else { z }
}

/// Widen a box to hold a quadratic outline: its points, and where a curve turns between them.
fn hold_quads(b: &mut [i32; 4], verts: &[c::StbttVertex]) {
    let (mut px, mut py) = (0.0f32, 0.0f32);
    for v in verts {
        let (x, y) = (f32::from(v.x), f32::from(v.y));
        let (mut xs, mut ys) = ([x, x], [y, y]);
        if v.kind == 3 {
            xs[1] = turn(px, f32::from(v.cx), x);
            ys[1] = turn(py, f32::from(v.cy), y);
        }
        for (axis, q) in xs.map(|q| (0, q)).into_iter().chain(ys.map(|q| (1, q))) {
            b[axis] = b[axis].min(whole(q.floor()));
            b[axis + 2] = b[axis + 2].max(whole(q.ceil()));
        }
        (px, py) = (x, y);
    }
}

/// The box of a glyph in font units, x0 y0 x1 y1: the one the font declares, widened to what is really drawn (a font
/// whose box is smaller than its glyph stopped stb's filler on an assertion); or for a CFF glyph, which declares none,
/// the box of its points.
fn glyph_box(s: &FontSlot, gid: u32, verts: &[c::StbttVertex]) -> [i32; 4] {
    if !s.cff {
        let mut e = c::HbGlyphExtents::default();
        // SAFETY: a live slot's font; the answer is a local.
        if unsafe { c::hb_font_get_glyph_extents(s.outline, gid, &raw mut e) } == 0 {
            return [0; 4];
        }
        let mut d = [e.x_bearing, e.y_bearing.saturating_add(e.height), e.x_bearing.saturating_add(e.width), e.y_bearing];
        hold_quads(&mut d, verts);
        return d;
    }
    let Some(v) = verts.first() else { return [0; 4] };
    let mut b = [v.x, v.y, v.x, v.y].map(i32::from);
    for v in verts {
        let pts = [(v.x, v.y), (v.cx, v.cy), (v.cx1, v.cy1)];
        for &(x, y) in &pts[..if v.kind == 4 { 3 } else { 1 }] {
            let (x, y) = (i32::from(x), i32::from(y));
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    b
}

/// Raster one glyph BY GLYPH ID at the given pixel size (em-mapped, the scale contract of the layout). Whitespace
/// glyphs yield w = h = 0: a valid, ink-free answer.
pub fn glyph_bitmap(font_id: i64, gid: u32, size_px: f64) -> Result<GlyphBitmap, TextError> {
    const EMPTY: GlyphBitmap = GlyphBitmap { w: 0, h: 0, xoff: 0, yoff: 0, gray: Vec::new() };
    let mut t = text();
    let slot = slot_of(&t, font_id).ok_or(TextError::StaleFont)?;
    if size_px <= 0.0 {
        return Err(TextError::BadArg);
    }
    let mut verts = glyph_vertices(&mut t, slot, gid)?;
    if verts.is_empty() {
        return Ok(EMPTY);
    }
    let s = &t.fonts[slot];
    let scale = em_scale(s, size_px);
    // the box is the FILE's word: a glyph no picture can hold is refused, not allocated
    let edge = glyph_box(s, gid, &verts).map(|v| f32_of(f64::from(v)) * scale);
    if !edge.iter().all(|v| v.abs() < 32768.0) {
        return Err(TextError::TooLarge);
    }
    let (x0, y0) = (whole(edge[0].floor()), whole((-edge[3]).floor()));
    let (x1, y1) = (whole(edge[2].ceil()), whole((-edge[1]).ceil()));
    let (wi, hi) = ((x1 - x0).max(0), (y1 - y0).max(0));
    let (w, h) = (u32::try_from(wi).unwrap_or(0), u32::try_from(hi).unwrap_or(0));
    if w == 0 || h == 0 {
        return Ok(EMPTY);
    }
    let n = u64::from(w) * u64::from(h);
    if n > 64 << 20 {
        return Err(TextError::TooLarge);
    }
    let n = usize::try_from(n).map_err(|_| TextError::OutOfMemory)?;
    let mut gray: Vec<u8> = Vec::new();
    gray.try_reserve_exact(n).map_err(|_| TextError::OutOfMemory)?;
    gray.resize(n, 0);
    let count = c_int_of(verts.len(), "a glyph's outline")?;
    let mut bm = c::StbttBitmap { w: wi, h: hi, stride: wi, pixels: gray.as_mut_ptr() };
    // SAFETY: `verts` holds `count` vertices; `gray` holds w * h bytes, the bitmap's size at stride w; stb keeps neither.
    unsafe {
        c::stbtt_Rasterize(&raw mut bm, 0.35, verts.as_mut_ptr(), count, scale, scale, 0.0, 0.0, x0, y0, 1, std::ptr::null_mut());
    }
    Ok(GlyphBitmap { w, h, xoff: x0, yoff: y0, gray })
}

// ---------------------------------------------------------------- outlines
//
// The SVG tier's text (GR2b): glyph OUTLINES as SVG path data, placed with the pen at (ox, oy) in scene pixels.
// Font units are y-UP from the baseline; scene space is y-DOWN with the baseline at oy, so y_svg = oy - y_font * scale.

/// Zig's `{d:.2}` with the trailing zeros, then a trailing point, removed.
fn append_num(out: &mut Vec<u8>, v: f64) {
    // zig_decimal, not format!: Rust rounds an exact tie to even (61.125 gives 61.12) where Zig gives 61.13
    let s = crate::zig_fmt::zig_decimal(v, 2);
    let mut t: &str = &s;
    if t.contains('.') {
        t = t.trim_end_matches('0');
        t = t.strip_suffix('.').unwrap_or(t);
    }
    out.extend_from_slice(t.as_bytes());
}

/// Append this glyph's outline as SVG path data ("M.. L.. Q.. C.. Z"); an ink-free glyph appends nothing and answers
/// false.
pub fn glyph_outline_svg(font_id: i64, gid: u32, size_px: f64, ox: f64, oy: f64, out: &mut Vec<u8>) -> Result<bool, TextError> {
    let mut t = text();
    let slot = slot_of(&t, font_id).ok_or(TextError::StaleFont)?;
    if size_px <= 0.0 {
        return Err(TextError::BadArg);
    }
    let scale = f64::from(em_scale(&t.fonts[slot], size_px));
    let vs = glyph_vertices(&mut t, slot, gid)?;

    let mut open = false;
    for v in &vs {
        let px = ox + f64::from(v.x) * scale;
        let py = oy - f64::from(v.y) * scale;
        match v.kind {
            1 => {
                if open {
                    out.extend_from_slice(b"Z");
                }
                out.extend_from_slice(b"M");
                append_num(out, px);
                out.extend_from_slice(b" ");
                append_num(out, py);
                open = true;
            }
            2 => {
                out.extend_from_slice(b"L");
                append_num(out, px);
                out.extend_from_slice(b" ");
                append_num(out, py);
            }
            3 => {
                out.extend_from_slice(b"Q");
                append_num(out, ox + f64::from(v.cx) * scale);
                out.extend_from_slice(b" ");
                append_num(out, oy - f64::from(v.cy) * scale);
                out.extend_from_slice(b" ");
                append_num(out, px);
                out.extend_from_slice(b" ");
                append_num(out, py);
            }
            4 => {
                out.extend_from_slice(b"C");
                append_num(out, ox + f64::from(v.cx) * scale);
                out.extend_from_slice(b" ");
                append_num(out, oy - f64::from(v.cy) * scale);
                out.extend_from_slice(b" ");
                append_num(out, ox + f64::from(v.cx1) * scale);
                out.extend_from_slice(b" ");
                append_num(out, oy - f64::from(v.cy1) * scale);
                out.extend_from_slice(b" ");
                append_num(out, px);
                out.extend_from_slice(b" ");
                append_num(out, py);
            }
            _ => {}
        }
    }
    if open {
        out.extend_from_slice(b"Z");
    }
    Ok(open)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_the_zigs() {
        // table arithmetic only, as gpu_text.zig's own test
        assert_eq!(make_id(2, 7), (7 << 32) | 3);
    }

    #[test]
    fn utf8_reads_as_zigs_std_unicode() {
        assert_eq!(utf8_seq_len(0x80), None);
        assert_eq!(utf8_seq_len(0xc0), Some(2));
        assert_eq!(utf8_decode(&[0xff]), Some(0xff));
        assert_eq!(utf8_decode(&[0xc0, 0x80]), None); // overlong
        assert_eq!(utf8_decode(&[0xed, 0xa0, 0x80]), None); // a surrogate
        assert_eq!(utf8_decode(&[0xd8, 0xaf]), Some(0x062f));
    }

    #[test]
    fn tatweels_map_back_to_their_join() {
        // "ab" with two tatweels before byte 1: a, T, T, b
        let points = [1usize];
        let counts = [2u32];
        assert_eq!(original_byte(0, &points, &counts, 2), 0);
        assert_eq!(original_byte(1, &points, &counts, 2), 1);
        assert_eq!(original_byte(3, &points, &counts, 2), 1);
        assert_eq!(original_byte(5, &points, &counts, 2), 1);
        assert_eq!(original_byte(6, &points, &counts, 2), 2);
    }

    #[test]
    fn numbers_print_as_zigs_two_decimals() {
        let mut out = Vec::new();
        append_num(&mut out, 12.5);
        out.push(b' ');
        append_num(&mut out, 3.0);
        out.push(b' ');
        append_num(&mut out, -0.004);
        assert_eq!(out, b"12.5 3 -0".to_vec());
    }
}
