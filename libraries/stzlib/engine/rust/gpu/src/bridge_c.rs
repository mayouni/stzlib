//! Part C's bridge functions (GPU-SPLIT-01): ring_bridge_gpu.zig's own at stzlib 9f08c4dec, the GR2 text pipeline
//! and the atlas's two names, each named by its registered name. CPU-side: none opens a device.
//!
//! Every number is answered as the Zig's bridge answers it, a double (Haro turns a whole one back into an integer). A
//! layout, rect, hit or bitmap the Zig answers as the empty list on an error answers the empty list here; where the Zig
//! stops the host (`TextError::Refused`) the call is refused, naming the native. The arguments are read by the seam
//! (seam.decl): a font id an i64, a text its bytes, a size a finite double, a byte offset or a glyph id a u32; a flag,
//! an x and a justification target are doubles the Zig takes whole (an infinity included), and NaN is refused for
//! them here, where the Zig reads NaN as a flag that is set, an x left of nothing, a target no line is narrower than.

use crate::gpu_atlas as atlas;
use crate::gpu_text::{self as gtext, Layout, Rect, TextError};
use stz_gpucore::num::{f64_of_i64, f64_of_usize};
use stz_seam::Item;

fn num(x: f64) -> Item {
    Item::Num(x)
}

fn flag(b: bool) -> Item {
    Item::Num(if b { 1.0 } else { 0.0 })
}

fn not_nan(x: f64, k: usize) -> Result<f64, String> {
    if x.is_nan() { Err(format!("argument {k} is NaN, and a number is wanted")) } else { Ok(x) }
}

/// The answer of a layout that failed: the empty list, or the refusal where the Zig stops the host.
fn failed(e: TextError) -> Result<Vec<Item>, String> {
    match e {
        TextError::Refused(s) => Err(s),
        _ => Ok(Vec::new()),
    }
}

/// emitLayout: [ width, runs, [ [gid, x, y, cluster, pen, adv, clusterend, level, font], ... ], ascender, descender,
/// linegap, parartl, inktop, inkbottom, fallbackglyphs, notdefglyphs, height, vertical, justified, kashidas,
/// spacestretch ] -- one emitter for the three layout names.
fn emit_layout(l: &Layout) -> Vec<Item> {
    let glyphs: Vec<Item> = l
        .glyphs
        .iter()
        .map(|g| {
            Item::List(vec![
                num(f64::from(g.gid)),
                num(g.x),
                num(g.y),
                num(f64::from(g.cluster)),
                num(g.pen),
                num(g.adv),
                num(f64::from(g.cl_end)),
                num(f64::from(g.level)),
                num(f64_of_i64(g.font)), // which font drew it
            ])
        })
        .collect();
    vec![
        num(l.width),
        num(f64_of_usize(l.run_count)),
        Item::List(glyphs),
        num(l.ascender),
        num(l.descender),
        num(l.line_gap),
        flag(l.para_rtl),
        num(l.ink_top),
        num(l.ink_bottom),
        num(f64::from(l.fallback_glyphs)),
        num(f64::from(l.notdef_glyphs)),
        num(l.height),
        flag(l.vertical),
        // what justification did (GR2e): items 14, 15, 16
        flag(l.justified),
        num(f64::from(l.kashidas)),
        num(l.space_stretch),
    ]
}

fn rect_items(r: &Rect) -> Vec<Item> {
    vec![num(r.x), num(r.top), num(r.w), num(r.h)]
}

/// stzenginegpufontload(cFontBytes): a gen-keyed id, 0 on refusal.
pub fn font_load(bytes: &[u8]) -> Result<i64, String> {
    gtext::font_load(bytes)
}

/// stzenginegpufontfree(hFont): 0, or 2 (STALE).
pub fn font_free(id: i64) -> i32 {
    gtext::font_free(id)
}

/// stzenginegpufontglyphcount(hFont): the face's glyph count, -1 for a stale id.
pub fn font_glyph_count(id: i64) -> f64 {
    gtext::font_glyph_count(id)
}

/// stzenginegputextlayout(hFont, cUtf8, nSizePx): the layout's list, or the empty list.
pub fn text_layout(id: i64, utf8: &[u8], size_px: f64) -> Result<Vec<Item>, String> {
    match gtext::text_layout(id, utf8, size_px) {
        Ok(l) => Ok(emit_layout(&l)),
        Err(e) => failed(e),
    }
}

/// stzenginegputextlayoutxt(hFont, cUtf8, nSizePx, bVertical): the same list, shaped down a column when the flag is
/// not 0.
pub fn text_layout_xt(id: i64, utf8: &[u8], size_px: f64, vertical: f64) -> Result<Vec<Item>, String> {
    match gtext::text_layout_xt(id, utf8, size_px, vertical != 0.0) {
        Ok(l) => Ok(emit_layout(&l)),
        Err(e) => failed(e),
    }
}

/// stzenginegputextlayoutjustified(hFont, cUtf8, nSizePx, nTargetPx): the same list, stretched to fill the target.
pub fn text_layout_justified(id: i64, utf8: &[u8], size_px: f64, target_px: f64) -> Result<Vec<Item>, String> {
    let target_px = not_nan(target_px, 4)?;
    match gtext::text_layout_justified(id, utf8, size_px, target_px) {
        Ok(l) => Ok(emit_layout(&l)),
        Err(e) => failed(e),
    }
}

/// stzenginegpufontaddfallback(hFont, hFallback): 0, 2 (STALE primary) or 3 (BAD_ARG).
pub fn font_add_fallback(id: i64, fallback: i64) -> i32 {
    gtext::font_add_fallback(id, fallback)
}

/// stzenginegpufontfallbackcount(hFont): how many fallbacks are named, -1 for a stale id.
pub fn font_fallback_count(id: i64) -> i32 {
    gtext::font_fallback_count(id)
}

/// stzenginegpufontclearfallbacks(hFont): 0, or 2 (STALE).
pub fn font_clear_fallbacks(id: i64) -> i32 {
    gtext::font_clear_fallbacks(id)
}

/// stzenginegputextrects(hFont, cUtf8, nSizePx, nStartByte, nEndByte): [ [x, top, w, h], ... ], the visual rects
/// covering a LOGICAL byte range; the empty list for an empty range or a layout that failed.
pub fn text_rects(id: i64, utf8: &[u8], size_px: f64, start: u32, end: u32) -> Result<Vec<Item>, String> {
    let l = match gtext::text_layout(id, utf8, size_px) {
        Ok(l) => l,
        Err(e) => return failed(e),
    };
    Ok(gtext::rects_for_range(&l, start, end).iter().map(|r| Item::List(rect_items(r))).collect())
}

/// stzenginegputextcaretrect(hFont, cUtf8, nSizePx, nIndex, nTrailing): [x, top, w, h], zero-width, full line height.
pub fn text_caret_rect(id: i64, utf8: &[u8], size_px: f64, index: u32, trailing: f64) -> Result<Vec<Item>, String> {
    let trailing = not_nan(trailing, 5)?;
    let l = match gtext::text_layout(id, utf8, size_px) {
        Ok(l) => l,
        Err(e) => return failed(e),
    };
    Ok(rect_items(&gtext::caret_rect(&l, index, trailing != 0.0)))
}

/// stzenginegputextindexat(hFont, cUtf8, nSizePx, nX): [nIndex, nTrailing, nCaretByte].
pub fn text_index_at(id: i64, utf8: &[u8], size_px: f64, x: f64) -> Result<Vec<Item>, String> {
    let x = not_nan(x, 4)?;
    let l = match gtext::text_layout(id, utf8, size_px) {
        Ok(l) => l,
        Err(e) => return failed(e),
    };
    let h = gtext::index_at_point(&l, x);
    Ok(vec![num(f64::from(h.index)), flag(h.trailing), num(f64::from(h.caret))])
}

/// stzenginegpuglyphbitmap(hFont, nGlyphId, nSizePx): [w, h, xoff, yoff, cGrayBytes], or the empty list; an ink-free
/// glyph answers [0, 0, 0, 0, ""].
pub fn glyph_bitmap(id: i64, gid: u32, size_px: f64) -> Result<Vec<Item>, String> {
    match gtext::glyph_bitmap(id, gid, size_px) {
        Ok(bm) => Ok(vec![
            num(f64::from(bm.w)),
            num(f64::from(bm.h)),
            num(f64::from(bm.xoff)),
            num(f64::from(bm.yoff)),
            Item::Text(bm.gray),
        ]),
        Err(e) => failed(e),
    }
}

/// stzenginegpuatlasstats(): [width, height, entries, uploads, dropped].
pub fn atlas_stats() -> Vec<Item> {
    atlas::stats().iter().map(|&v| num(v)).collect()
}

/// stzenginegpuatlasreset(): everything dropped, back to 1024 x 1024; answers 1.
pub fn atlas_reset() -> i32 {
    atlas::reset();
    1
}
