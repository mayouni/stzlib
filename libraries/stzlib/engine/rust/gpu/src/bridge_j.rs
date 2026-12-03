//! Part J's bridge functions (GPU-SPLIT-01): the names of ring_bridge_gpu.zig at stzlib 9f08c4dec whose bridge does
//! more than pass its numbers through to gpu_scene.rs -- a packed colour read, a flag read from a number, two points
//! made a stroke, an answer made a list or bytes, a supersampling factor clamped. Each follows its bridge, answer for
//! answer.
//!
//! Colours cross as PACKED 0xRRGGBBAA numbers. Where the bridge reads one with `packedColor` (clear, rect, gradient,
//! circle, line, polyline, polygon and the three texts) a number outside 0 to 2^32 - 1 is 0 and a fraction is cut
//! toward zero; NaN, which the Zig's @intFromFloat stops the host on, is refused. Where it reads one with a bare
//! @intFromFloat (the stroked circle and ellipse, the rounded rectangles, the ellipse, the image's tint) the seam reads
//! a u32 (seam.decl). A flag is any number other than 0 (NaN included, as `!= 0` reads it).

use crate::gpu_scene as scene;
use stz_gpucore::num::{cut_u32, f64_of_i64};

/// `packedColor`: 0xRRGGBBAA as a number; 0 outside the u32 range.
pub(crate) fn packed_color(v: f64, what: &str) -> Result<u32, String> {
    if v < 0.0 || v > 4_294_967_295.0 {
        return Ok(0);
    }
    cut_u32(v, what)
}

/// The bridge's ss argument, @intFromFloat'd then clamped to 1 to 4.
fn ss_of(ss: i64) -> u32 {
    u32::try_from(ss.clamp(1, 4)).unwrap_or(1)
}

pub fn clear(id: i64, col: f64) -> Result<i32, String> {
    Ok(scene::scene_clear(id, packed_color(col, "argument 2")?))
}

pub fn rect(id: i64, x: f64, y: f64, w: f64, h: f64, col: f64) -> Result<i32, String> {
    let c = packed_color(col, "argument 6")?;
    Ok(scene::scene_rect(id, x, y, w, h, c))
}

#[allow(clippy::too_many_arguments)]
pub fn rect_gradient(id: i64, x: f64, y: f64, w: f64, h: f64, c0: f64, c1: f64, vertical: f64) -> Result<i32, String> {
    let a = packed_color(c0, "argument 6")?;
    let b = packed_color(c1, "argument 7")?;
    Ok(scene::scene_rect_gradient(id, x, y, w, h, a, b, vertical != 0.0))
}

pub fn circle(id: i64, cx: f64, cy: f64, r: f64, col: f64) -> Result<i32, String> {
    let c = packed_color(col, "argument 5")?;
    Ok(scene::scene_circle(id, cx, cy, r, c))
}

/// stzenginegpusceneline(nId, x0, y0, x1, y1, nWidth, nRGBA): a 2-point stroke.
#[allow(clippy::too_many_arguments)]
pub fn line(id: i64, x0: f64, y0: f64, x1: f64, y1: f64, width: f64, col: f64) -> Result<i32, String> {
    let c = packed_color(col, "argument 7")?;
    Ok(scene::scene_stroke(id, &[x0, y0, x1, y1], width, c))
}

pub fn circle_stroke(id: i64, cx: f64, cy: f64, r: f64, width: f64, col: u32) -> i32 {
    scene::scene_circle_stroke(id, cx, cy, r, width, col)
}

#[allow(clippy::too_many_arguments)]
pub fn round_rect(id: i64, x: f64, y: f64, w: f64, h: f64, r: f64, col: u32) -> i32 {
    scene::scene_round_rect(id, x, y, w, h, r, col)
}

#[allow(clippy::too_many_arguments)]
pub fn round_rect_stroke(id: i64, x: f64, y: f64, w: f64, h: f64, r: f64, width: f64, col: u32) -> i32 {
    scene::scene_round_rect_stroke(id, x, y, w, h, r, width, col)
}

pub fn ellipse(id: i64, cx: f64, cy: f64, rx: f64, ry: f64, col: u32) -> i32 {
    scene::scene_ellipse(id, cx, cy, rx, ry, col)
}

#[allow(clippy::too_many_arguments)]
pub fn ellipse_stroke(id: i64, cx: f64, cy: f64, rx: f64, ry: f64, width: f64, col: u32) -> i32 {
    scene::scene_ellipse_stroke(id, cx, cy, rx, ry, width, col)
}

/// stzenginegpuscenetext(nId, hFont, cText, x, y, nSize, nRGBA): a line at its natural width.
#[allow(clippy::too_many_arguments)]
pub fn text(id: i64, font: i64, s: &[u8], x: f64, y: f64, size: f64, col: f64) -> Result<i32, String> {
    let c = packed_color(col, "argument 7")?;
    Ok(scene::scene_text_just(id, font, s, x, y, size, c, false, 0.0))
}

/// stzenginegpuscenetextxt(nId, hFont, cText, x, y, nSize, nRGBA, bVertical): the same, down a column when the flag
/// is not 0.
#[allow(clippy::too_many_arguments)]
pub fn text_xt(id: i64, font: i64, s: &[u8], x: f64, y: f64, size: f64, col: f64, vertical: f64) -> Result<i32, String> {
    let c = packed_color(col, "argument 7")?;
    Ok(scene::scene_text_just(id, font, s, x, y, size, c, vertical != 0.0, 0.0))
}

/// stzenginegpuscenetextjustified(nId, hFont, cText, x, y, nSize, nRGBA, nWidth): the same, stretched to fill the
/// width (0, or a width narrower than the line, leaves it natural).
#[allow(clippy::too_many_arguments)]
pub fn text_justified(id: i64, font: i64, s: &[u8], x: f64, y: f64, size: f64, col: f64, width: f64) -> Result<i32, String> {
    let c = packed_color(col, "argument 7")?;
    Ok(scene::scene_text_just(id, font, s, x, y, size, c, false, width))
}

/// stzenginegpuscenestats(nId): the ten numbers of gpu_scene::stats; the empty list for an id not live.
pub fn stats(id: i64) -> Result<Vec<f64>, String> {
    Ok(scene::stats(id)?.map_or_else(Vec::new, |s| s.to_vec()))
}

/// stzenginegpuscenetosvg(nId): the SVG text; the empty text for an id not live.
pub fn to_svg(id: i64) -> Result<Vec<u8>, String> {
    Ok(scene::to_svg(id)?.unwrap_or_default())
}

/// stzenginegpuscenepick(nId, x, y, nTol): the tag, as the double the Zig answers.
pub fn pick(id: i64, x: f64, y: f64, tol: f64) -> f64 {
    f64_of_i64(scene::pick(id, x, y, tol))
}

/// stzenginegpuscenesetview(nId, x, y, w, h): 1 set, 0 for an id not live.
pub fn set_view(id: i64, x: f64, y: f64, w: f64, h: f64) -> Result<i32, String> {
    Ok(i32::from(scene::set_view(id, x, y, w, h)?))
}

/// stzenginegpuscenetopng(nId, nLevel): PNG bytes; the empty text with no device or on any failure.
pub fn to_png(id: i64, level: i32) -> Result<Vec<u8>, String> {
    Ok(scene::to_png(id, level)?.unwrap_or_default())
}

/// stzenginegpuscenetopngss(nId, nLevel, nSS): the same, supersampled ss times each way (clamped to 1 to 4).
pub fn to_png_ss(id: i64, level: i32, ss: i64) -> Result<Vec<u8>, String> {
    Ok(scene::to_png_ss(id, level, ss_of(ss))?.unwrap_or_default())
}

/// stzenginegpuscenetopixels(nId): RGBA8 bytes, rows top to bottom; the empty text with no device or on any failure.
pub fn to_pixels(id: i64) -> Result<Vec<u8>, String> {
    Ok(scene::to_pixels(id)?.unwrap_or_default())
}

/// stzenginegpuscenetopixelsss(nId, nSS): the same, supersampled and box-averaged.
pub fn to_pixels_ss(id: i64, ss: i64) -> Result<Vec<u8>, String> {
    Ok(scene::to_pixels_ss(id, ss_of(ss))?.unwrap_or_default())
}

/// stzenginegpuscenedrawtotarget(nId, nTarget, nFormat, nW, nH): 1 drawn, 0 not.
pub fn draw_to_target(id: i64, target: i64, tfmt: i32, w: u32, h: u32) -> Result<i32, String> {
    Ok(i32::from(scene::draw_to_target(id, target, tfmt, w, h)?))
}

/// stzenginegpuscenedrawovertarget(nId, nTarget, nFormat, nW, nH): 1 drawn, 0 not.
pub fn draw_over_target(id: i64, target: i64, tfmt: i32, w: u32, h: u32) -> Result<i32, String> {
    Ok(i32::from(scene::draw_over_target(id, target, tfmt, w, h)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_factors() {
        assert_eq!(packed_color(-1.0, "x"), Ok(0));
        assert_eq!(packed_color(4_294_967_296.0, "x"), Ok(0));
        assert_eq!(packed_color(255.9, "x"), Ok(255));
        assert!(packed_color(f64::NAN, "x").is_err());
        assert_eq!((ss_of(-3), ss_of(0), ss_of(2), ss_of(9)), (1, 1, 2, 4));
        assert!(stats(1).unwrap().is_empty());
        assert!(to_svg(1).unwrap().is_empty());
        assert_eq!(pick(1, 0.0, 0.0, 0.0), 0.0);
        assert_eq!(set_view(1, 0.0, 0.0, 4.0, 4.0), Ok(0));
        assert_eq!(draw_to_target(1, 2, 0, 0, 0), Ok(0));
    }
}
