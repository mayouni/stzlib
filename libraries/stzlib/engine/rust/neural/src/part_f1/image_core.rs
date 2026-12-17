//! The pixel kernels the neural group shares with the image group (NEURAL-SPLIT-01 part F1), ported from
//! engine/src/image_core.zig at stzlib 9f08c4dec: OpenCV 5's gray, the histogram, the bilinear resize the OCR
//! pipeline was measured on, the replicated crop, the quarter turn, connected components and the 24-bit BMP. Pure: no
//! codec, no table. A view is w x h pixels of c bytes (1, 3 or 4), rows top-down, tightly packed.
//!
//! stz_image ports the same Zig file as engine/rust/image/src/imcore.rs. That file is not taken here by path: it names
//! `crate::image::try_vec`, a module of stz_image that this crate does not have, and it holds neither the histogram
//! nor the replicated crop nor the components of pixels below a threshold, which the OCR pipeline (part F2) and vision
//! (part G) call. The arithmetic below is the Zig's, line for line, as imcore.rs's is, so a gray level, a resize or a
//! component means one thing in both libraries; the tests check the two against each other's values.
//!
//! What uses this: part F2 (ocr_pipeline.zig: every kernel) and part G (vision.zig: the resize and the crop).
//!
//! Differences from the Zig column, each by rule (no stop of the host): a view whose bytes are fewer than w*h*c, a
//! source with no pixel, and a destination too small are answered `false` (or None) where the Zig reads or writes
//! past a slice or underflows `w - 1` and stops; memory that cannot be had is None, where the Zig answers OutOfMemory.

/// A view of pixels: w x h pixels of c bytes, rows top-down, tightly packed (the Zig's RawConst).
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub w: usize,
    pub h: usize,
    pub c: usize,
    pub px: &'a [u8],
}

/// A view written to (the Zig's Raw).
pub struct ViewMut<'a> {
    pub w: usize,
    pub h: usize,
    pub c: usize,
    pub px: &'a mut [u8],
}

/// w*h*c, None past usize.
fn bytes_of(w: usize, h: usize, c: usize) -> Option<usize> {
    w.checked_mul(h)?.checked_mul(c)
}

impl View<'_> {
    /// True when the view's bytes hold its w*h*c.
    pub fn whole(&self) -> bool {
        bytes_of(self.w, self.h, self.c).is_some_and(|n| n <= self.px.len())
    }

    /// The pixel at (x, y): its c bytes.
    fn at(&self, x: usize, y: usize) -> &[u8] {
        let i = (y * self.w + x) * self.c;
        &self.px[i..i + self.c]
    }
}

impl<'a> ViewMut<'a> {
    /// True when the view's bytes hold its w*h*c.
    pub fn whole(&self) -> bool {
        bytes_of(self.w, self.h, self.c).is_some_and(|n| n <= self.px.len())
    }

    /// The same pixels, read only (the Zig's `view`).
    pub fn view(&self) -> View<'_> {
        View { w: self.w, h: self.h, c: self.c, px: self.px }
    }
}

/// A vector of n copies of v, or None when the memory cannot be had.
pub fn try_vec<T: Clone>(n: usize, v: T) -> Option<Vec<T>> {
    let mut x: Vec<T> = Vec::new();
    x.try_reserve_exact(n).ok()?;
    x.resize(n, v);
    Some(x)
}

/// usize to f64, as Zig's @floatFromInt: exact below 2^53, the nearest double above.
#[allow(clippy::cast_precision_loss)]
fn f64_of(v: usize) -> f64 {
    // a widening of the value's kind: Zig's @floatFromInt rounds the same way
    v as f64
}

/// A whole f64 from 0, as a usize (every caller passes the floor of a non-negative value); 0 for anything else.
fn usize_of(v: f64) -> usize {
    stz_seam::exact_u64(v).and_then(|x| usize::try_from(x).ok()).unwrap_or(0)
}

/// A whole f64 inside 0..=255 as a u8 (the caller clamps first); 0 for anything else.
fn u8_of(v: f64) -> u8 {
    stz_seam::exact_u64(v).and_then(|x| u8::try_from(x).ok()).unwrap_or(0)
}

// ---- gray -----------------------------------------------------------------------------------------------------------------

/// OpenCV 5's COLOR_RGB2GRAY, bit for bit: 15-bit coefficients with blue taking the remainder so they sum to 2^15,
/// rounded.
pub fn gray(r: u8, g: u8, b: u8) -> u8 {
    let v: u32 = u32::from(r) * 9798 + u32::from(g) * 19235 + u32::from(b) * 3735 + 16384;
    // v >> 15 is at most 255: the coefficients sum to 2^15 and 255 * 2^15 + 16384 < 256 * 2^15
    u8::try_from(v >> 15).unwrap_or(u8::MAX)
}

/// The gray of every pixel into `out` (w*h bytes); a 1-channel view is copied. False, and nothing written, when the
/// view or `out` is short, or a pixel has 2 channels (the Zig reads a third byte that is the next pixel's).
pub fn to_gray(src: View, out: &mut [u8]) -> bool {
    let Some(n) = src.w.checked_mul(src.h) else { return false };
    if !src.whole() || out.len() < n || src.c == 0 {
        return false;
    }
    if src.c == 1 {
        out[..n].copy_from_slice(&src.px[..n]);
        return true;
    }
    if src.c < 3 {
        return false;
    }
    for (i, o) in out.iter_mut().enumerate().take(n) {
        let p = &src.px[i * src.c..];
        *o = gray(p[0], p[1], p[2]);
    }
    true
}

/// How many pixels have each gray level.
pub fn histogram(g: &[u8]) -> [usize; 256] {
    let mut hist = [0usize; 256];
    for &v in g {
        hist[usize::from(v)] += 1;
    }
    hist
}

// ---- geometry -------------------------------------------------------------------------------------------------------------

/// Bilinear resize with half-pixel centres (OpenCV's INTER_LINEAR geometry), rounded to 8 bits: the OCR pipeline's
/// arithmetic, kept exactly, the one the PP-OCR parity with onnxruntime was measured on. None when the scratch rows
/// cannot be had, or the views do not fit (a source with no pixel, channels that differ, bytes short).
pub fn resize_bilinear(src: View, dst: ViewMut) -> Option<()> {
    let (dw, dh, c) = (dst.w, dst.h, src.c);
    if !src.whole() || !dst.whole() || src.w == 0 || src.h == 0 || dst.c != c {
        return None;
    }
    let sx = f64_of(src.w) / f64_of(dw);
    let sy = f64_of(src.h) / f64_of(dh);
    let mut xs: Vec<usize> = try_vec(dw.checked_mul(2)?, 0usize)?;
    let mut xa: Vec<f64> = try_vec(dw, 0.0f64)?;
    for x in 0..dw {
        let f = (f64_of(x) + 0.5) * sx - 0.5;
        let mut x0f = f.floor();
        let mut a = f - x0f;
        if x0f < 0.0 {
            x0f = 0.0;
            a = 0.0;
        }
        let mut x0 = usize_of(x0f);
        if x0 >= src.w - 1 {
            x0 = src.w - 1;
            a = 0.0;
        }
        xs[x * 2] = x0;
        xs[x * 2 + 1] = (x0 + 1).min(src.w - 1);
        xa[x] = a;
    }
    for y in 0..dh {
        let f = (f64_of(y) + 0.5) * sy - 0.5;
        let mut y0f = f.floor();
        let mut b = f - y0f;
        if y0f < 0.0 {
            y0f = 0.0;
            b = 0.0;
        }
        let mut y0 = usize_of(y0f);
        if y0 >= src.h - 1 {
            y0 = src.h - 1;
            b = 0.0;
        }
        let y1 = (y0 + 1).min(src.h - 1);
        for x in 0..dw {
            let a = xa[x];
            let p00 = src.at(xs[x * 2], y0);
            let p10 = src.at(xs[x * 2 + 1], y0);
            let p01 = src.at(xs[x * 2], y1);
            let p11 = src.at(xs[x * 2 + 1], y1);
            let o = (y * dw + x) * c;
            for k in 0..c {
                let top = f64::from(p00[k]) * (1.0 - a) + f64::from(p10[k]) * a;
                let bot = f64::from(p01[k]) * (1.0 - a) + f64::from(p11[k]) * a;
                let v = top * (1.0 - b) + bot * b;
                dst.px[o + k] = u8_of(255.0f64.min(0.0f64.max(v.round())));
            }
        }
    }
    Some(())
}

/// A w x h rectangle at (x0, y0), rows and columns clamped at the border (OpenCV's BORDER_REPLICATE): it may start or
/// end outside the image. False, and nothing written, when the views do not fit (a source with no pixel, channels
/// that differ, bytes short).
pub fn crop_replicate(src: View, x0: i64, y0: i64, dst: ViewMut) -> bool {
    let c = src.c;
    if !src.whole() || !dst.whole() || src.w == 0 || src.h == 0 || dst.c != c {
        return false;
    }
    let (Ok(wmax), Ok(hmax)) = (i64::try_from(src.w - 1), i64::try_from(src.h - 1)) else { return false };
    for y in 0..dst.h {
        let yy = i64::try_from(y).map_or(hmax, |v| y0.saturating_add(v));
        let sy = usize::try_from(yy.clamp(0, hmax)).unwrap_or(0);
        for x in 0..dst.w {
            let xx = i64::try_from(x).map_or(wmax, |v| x0.saturating_add(v));
            let sx = usize::try_from(xx.clamp(0, wmax)).unwrap_or(0);
            let d = (y * dst.w + x) * c;
            dst.px[d..d + c].copy_from_slice(src.at(sx, sy));
        }
    }
    true
}

/// `q` clockwise quarter turns (0..3, the Zig's u2: a larger q is taken modulo 4); dst is h x w for an odd q. One
/// counter-clockwise turn (numpy's rot90) is q = 3. False, and nothing written, when dst is not the turned source.
pub fn quarter_turn(src: View, q: u8, dst: ViewMut) -> bool {
    let q = q % 4;
    let (tw, th) = if q % 2 == 1 { (src.h, src.w) } else { (src.w, src.h) };
    if !src.whole() || !dst.whole() || dst.w != tw || dst.h != th || dst.c != src.c {
        return false;
    }
    let c = src.c;
    for y in 0..dst.h {
        for x in 0..dst.w {
            let (sx, sy) = match q {
                1 => (y, src.h - 1 - x),
                2 => (src.w - 1 - x, src.h - 1 - y),
                3 => (src.w - 1 - y, x),
                _ => (x, y),
            };
            let d = (y * dst.w + x) * c;
            dst.px[d..d + c].copy_from_slice(src.at(sx, sy));
        }
    }
    true
}

// ---- components -----------------------------------------------------------------------------------------------------------

/// One connected component: its box, its pixel count, the sums of its x and y (for the centroid).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comp {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    pub n: usize,
    pub sx: f64,
    pub sy: f64,
}

/// Which pixels a component is made of.
#[derive(Clone, Copy)]
pub enum Select {
    /// pixels with gray < t (the OCR pipeline's ink)
    Below(u8),
    /// pixels with gray > 0 (OpenCV's foreground)
    Nonzero,
}

fn selected(sel: Select, v: u8) -> bool {
    match sel {
        Select::Below(t) => v < t,
        Select::Nonzero => v > 0,
    }
}

/// The connected components of the selected pixels, numbered in raster order of each one's first pixel (8- or
/// 4-connected). When `labels` is given (w*h), it receives 0 for unselected pixels and 1.. per component. None when
/// memory runs out, or `g` or `labels` is shorter than w*h, or w*h passes the u32 a pixel's index is kept in.
pub fn components(g: &[u8], w: usize, h: usize, sel: Select, conn8: bool, labels: Option<&mut [u32]>) -> Option<Vec<Comp>> {
    let n = w.checked_mul(h)?;
    if g.len() < n || u32::try_from(n).is_err() {
        return None;
    }
    let mut own: Vec<u32>;
    let lab: &mut [u32] = match labels {
        Some(l) => {
            if l.len() < n {
                return None;
            }
            l
        }
        None => {
            own = try_vec(n, 0u32)?;
            &mut own
        }
    };
    lab[..n].fill(0);
    let mut stack: Vec<u32> = Vec::new();
    let mut out: Vec<Comp> = Vec::new();
    let mut next: u32 = 0;
    for start in 0..n {
        if lab[start] != 0 || !selected(sel, g[start]) {
            continue;
        }
        next += 1;
        let mut cm = Comp { x0: start % w, y0: start / w, x1: start % w, y1: start / w, n: 0, sx: 0.0, sy: 0.0 };
        lab[start] = next;
        stack.try_reserve(1).ok()?;
        stack.push(u32::try_from(start).ok()?);
        while let Some(p32) = stack.pop() {
            let p = usize::try_from(p32).ok()?;
            let px = p % w;
            let py = p / w;
            cm.n += 1;
            cm.sx += f64_of(px);
            cm.sy += f64_of(py);
            cm.x0 = cm.x0.min(px);
            cm.x1 = cm.x1.max(px);
            cm.y0 = cm.y0.min(py);
            cm.y1 = cm.y1.max(py);
            let ylo = if py > 0 { py - 1 } else { py };
            let yhi = (py + 1).min(h - 1);
            let xlo = if px > 0 { px - 1 } else { px };
            let xhi = (px + 1).min(w - 1);
            for yy in ylo..=yhi {
                for xx in xlo..=xhi {
                    if !conn8 && xx != px && yy != py {
                        continue;
                    }
                    let q = yy * w + xx;
                    if lab[q] == 0 && selected(sel, g[q]) {
                        lab[q] = next;
                        stack.try_reserve(1).ok()?;
                        stack.push(u32::try_from(q).ok()?);
                    }
                }
            }
        }
        out.try_reserve(1).ok()?;
        out.push(cm);
    }
    Some(out)
}

// ---- BMP ------------------------------------------------------------------------------------------------------------------

/// A 24-bit BMP of the view (gray repeated, alpha dropped); None when memory runs out, the view is short, or a size
/// has no BMP field (the Zig's @intCast stops there).
pub fn bmp24(src: View) -> Option<Vec<u8>> {
    if !src.whole() || src.c == 0 {
        return None;
    }
    let (w, h, c) = (src.w, src.h, src.c);
    let row: usize = (w.checked_mul(3)?.checked_add(3)?) & !3usize;
    let img = row.checked_mul(h)?;
    let size: usize = img.checked_add(54)?;
    let size32 = u32::try_from(size).ok()?;
    let w32 = i32::try_from(w).ok()?;
    let h32 = i32::try_from(h).ok()?;
    let img32 = u32::try_from(img).ok()?;
    let mut out = try_vec(size, 0u8)?;
    out[0] = b'B';
    out[1] = b'M';
    out[2..6].copy_from_slice(&size32.to_le_bytes());
    out[10..14].copy_from_slice(&54u32.to_le_bytes());
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&w32.to_le_bytes());
    out[22..26].copy_from_slice(&h32.to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    out[34..38].copy_from_slice(&img32.to_le_bytes());
    for y in 0..h {
        let dst = 54 + (h - 1 - y) * row;
        for x in 0..w {
            let p = src.at(x, y);
            let r = p[0];
            let g = if c >= 3 { p[1] } else { r };
            let b = if c >= 3 { p[2] } else { r };
            out[dst + x * 3] = b;
            out[dst + x * 3 + 1] = g;
            out[dst + x * 3 + 2] = r;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gray_is_opencv_5s_formula_at_known_points() {
        let _serial = crate::ocr_error::serial();
        // image_core.zig's own test
        assert_eq!(gray(0, 1, 201), 23); // 23.501 rounds DOWN in OpenCV 5
        assert_eq!(gray(255, 0, 0), 76);
        assert_eq!(gray(0, 255, 0), 150);
        assert_eq!(gray(0, 0, 255), 29);
        assert_eq!(gray(255, 255, 255), 255);
    }

    #[test]
    fn a_two_by_two_resized_to_four_by_four() {
        let _serial = crate::ocr_error::serial();
        // by hand: sx = 0.5; x = 0 -> f = -0.25 -> 0, a 0; x = 1 -> f = 0.25, a 0.25; x = 2 -> 0.75; x = 3 -> 1.25 -> x0 1,
        // a 0 (clamped); rows the same. Row 0 of [0, 100 / 200, 40]: 0, 25, 75, 100.
        let src = [0u8, 100, 200, 40];
        let mut dst = [0u8; 16];
        resize_bilinear(View { w: 2, h: 2, c: 1, px: &src }, ViewMut { w: 4, h: 4, c: 1, px: &mut dst }).expect("fits");
        assert_eq!(&dst[..4], &[0, 25, 75, 100]);
        // row 1 (y 0.25 of the way to row 1): x = 1: top 25, bottom 200*0.75 + 40*0.25 = 160 -> 25*0.75 + 160*0.25 = 58.75
        assert_eq!(dst[5], 59);
        assert_eq!(&dst[12..], &[200, 160, 80, 40]);
        assert!(resize_bilinear(View { w: 0, h: 2, c: 1, px: &[] }, ViewMut { w: 1, h: 1, c: 1, px: &mut [0] }).is_none());
    }

    #[test]
    fn crops_turns_components_and_the_bmp() {
        let _serial = crate::ocr_error::serial();
        // a 3 x 2 gray image: 1 2 3 / 4 5 6
        let px = [1u8, 2, 3, 4, 5, 6];
        let v = View { w: 3, h: 2, c: 1, px: &px };
        let mut c = [0u8; 4];
        assert!(crop_replicate(v, -1, 1, ViewMut { w: 2, h: 2, c: 1, px: &mut c }));
        assert_eq!(c, [4, 4, 4, 4]);
        assert!(crop_replicate(v, 2, -5, ViewMut { w: 2, h: 2, c: 1, px: &mut c }));
        assert_eq!(c, [3, 3, 3, 3]);
        let mut t = [0u8; 6];
        assert!(quarter_turn(v, 1, ViewMut { w: 2, h: 3, c: 1, px: &mut t }));
        assert_eq!(t, [4, 1, 5, 2, 6, 3]);
        assert!(quarter_turn(v, 3, ViewMut { w: 2, h: 3, c: 1, px: &mut t }));
        assert_eq!(t, [3, 6, 2, 5, 1, 4]);
        assert!(!quarter_turn(v, 1, ViewMut { w: 3, h: 2, c: 1, px: &mut t }));
        let g = [0u8, 9, 0, 9, 0, 0, 0, 0, 9];
        let mut lab = [7u32; 9];
        let four = components(&g, 3, 3, Select::Nonzero, false, Some(&mut lab)).expect("memory");
        assert_eq!(four.len(), 3);
        assert_eq!(lab, [0, 1, 0, 2, 0, 0, 0, 0, 3]);
        let eight = components(&g, 3, 3, Select::Nonzero, true, None).expect("memory");
        assert_eq!(eight.len(), 2);
        assert_eq!((eight[0].x0, eight[0].y0, eight[0].x1, eight[0].y1, eight[0].n), (0, 0, 1, 1, 2));
        assert_eq!((eight[0].sx, eight[0].sy), (1.0, 1.0));
        let ink = components(&g, 3, 3, Select::Below(1), true, None).expect("memory");
        assert_eq!(ink.len(), 1);
        assert_eq!(ink[0].n, 6);
        assert_eq!(histogram(&g)[9], 3);
        let bmp = bmp24(View { w: 1, h: 1, c: 3, px: &[10, 20, 30] }).expect("memory");
        assert_eq!(bmp.len(), 58);
        assert_eq!(&bmp[54..57], &[30, 20, 10]);
        let mut out = [0u8; 1];
        assert!(to_gray(View { w: 1, h: 1, c: 3, px: &[255, 0, 0] }, &mut out));
        assert_eq!(out[0], 76);
    }
}
