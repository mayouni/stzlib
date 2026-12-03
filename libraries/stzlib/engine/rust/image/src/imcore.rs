//! The pixel kernels the image group shares, ported from engine/src/image_core.zig (stzlib 9f08c4dec): OpenCV 5's gray,
//! the bilinear resize the OCR pipeline was measured on, the quarter turn, connected components and the 24-bit BMP.
//! Pure: no codec, no table. A view is w x h pixels of c bytes, rows top-down, tightly packed.

/// OpenCV 5's COLOR_RGB2GRAY, bit for bit: 15-bit coefficients summing to 2^15, rounded.
pub fn gray(r: u8, g: u8, b: u8) -> u8 {
    let v: u32 = u32::from(r) * 9798 + u32::from(g) * 19235 + u32::from(b) * 3735 + 16384;
    // v >> 15 is at most 255: the coefficients sum to 2^15 and 255 * 2^15 + 16384 < 256 * 2^15
    u8::try_from(v >> 15).unwrap_or(u8::MAX)
}

/// The gray of every pixel into `out` (w*h bytes); a 1-channel view is copied.
pub fn to_gray(w: usize, h: usize, c: usize, px: &[u8], out: &mut [u8]) {
    let n = w * h;
    if c == 1 {
        out[..n].copy_from_slice(&px[..n]);
        return;
    }
    for i in 0..n {
        let p = &px[i * c..];
        out[i] = gray(p[0], p[1], p[2]);
    }
}

/// A whole f64 inside 0..=255 as a u8 (every caller clamps first); 0 for anything else.
pub fn u8_of(v: f64) -> u8 {
    stz_seam::exact_u64(v).and_then(|x| u8::try_from(x).ok()).unwrap_or(0)
}

/// A whole, non-negative f64 as a usize; 0 for anything else (every caller passes a floor of a non-negative value).
pub fn usize_of(v: f64) -> usize {
    stz_seam::exact_u64(v).and_then(|x| usize::try_from(x).ok()).unwrap_or(0)
}

/// usize to f64, as Zig's @floatFromInt: exact below 2^53, rounded to nearest above.
#[allow(clippy::cast_precision_loss)]
pub fn f64_of(v: usize) -> f64 {
    // a widening of the value's kind: Zig's @floatFromInt rounds the same way
    v as f64
}

/// i64 to f64, as Zig's @floatFromInt.
#[allow(clippy::cast_precision_loss)]
pub fn f64_of_i(v: i64) -> f64 {
    v as f64
}

/// Bilinear resize with half-pixel centres (OpenCV's INTER_LINEAR geometry), rounded to 8 bits; None when the scratch
/// rows cannot be had. `dst` holds dw*dh*c bytes.
#[allow(clippy::too_many_arguments)]
pub fn resize_bilinear(sw: usize, sh: usize, c: usize, src: &[u8], dw: usize, dh: usize, dst: &mut [u8]) -> Option<()> {
    let sx = f64_of(sw) / f64_of(dw);
    let sy = f64_of(sh) / f64_of(dh);
    let mut xs: Vec<usize> = crate::image::try_vec(dw.checked_mul(2)?, 0usize)?;
    let mut xa: Vec<f64> = crate::image::try_vec(dw, 0.0f64)?;
    for x in 0..dw {
        let f = (f64_of(x) + 0.5) * sx - 0.5;
        let mut x0f = f.floor();
        let mut a = f - x0f;
        if x0f < 0.0 {
            x0f = 0.0;
            a = 0.0;
        }
        let mut x0 = usize_of(x0f);
        if x0 >= sw - 1 {
            x0 = sw - 1;
            a = 0.0;
        }
        xs[x * 2] = x0;
        xs[x * 2 + 1] = (x0 + 1).min(sw - 1);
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
        if y0 >= sh - 1 {
            y0 = sh - 1;
            b = 0.0;
        }
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..dw {
            let a = xa[x];
            let p00 = (y0 * sw + xs[x * 2]) * c;
            let p10 = (y0 * sw + xs[x * 2 + 1]) * c;
            let p01 = (y1 * sw + xs[x * 2]) * c;
            let p11 = (y1 * sw + xs[x * 2 + 1]) * c;
            let o = (y * dw + x) * c;
            for k in 0..c {
                let top = f64::from(src[p00 + k]) * (1.0 - a) + f64::from(src[p10 + k]) * a;
                let bot = f64::from(src[p01 + k]) * (1.0 - a) + f64::from(src[p11 + k]) * a;
                let v = top * (1.0 - b) + bot * b;
                dst[o + k] = u8_of(255.0f64.min(0.0f64.max(v.round())));
            }
        }
    }
    Some(())
}

/// `q` clockwise quarter turns (0..3); dst is h x w for an odd q.
#[allow(clippy::too_many_arguments)]
pub fn quarter_turn(sw: usize, sh: usize, c: usize, src: &[u8], q: u8, dw: usize, dh: usize, dst: &mut [u8]) {
    for y in 0..dh {
        for x in 0..dw {
            let (sx, sy) = match q {
                1 => (y, sh - 1 - x),
                2 => (sw - 1 - x, sh - 1 - y),
                3 => (sw - 1 - y, x),
                _ => (x, y),
            };
            let s = (sy * sw + sx) * c;
            let d = (y * dw + x) * c;
            dst[d..d + c].copy_from_slice(&src[s..s + c]);
        }
    }
}

/// One connected component: its box, its pixel count, the sums of its x and y.
#[derive(Clone, Copy)]
pub struct Comp {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    pub n: usize,
    pub sx: f64,
    pub sy: f64,
}

/// The connected components of the pixels whose gray is > 0, numbered in raster order of each one's first pixel (8- or
/// 4-connected). `lab` (w*h) receives 0 for the background and 1.. per component. None when memory runs out.
pub fn components(g: &[u8], w: usize, h: usize, conn8: bool, lab: &mut [u32]) -> Option<Vec<Comp>> {
    lab.fill(0);
    let mut stack: Vec<u32> = Vec::new();
    let mut out: Vec<Comp> = Vec::new();
    let mut next: u32 = 0;
    for start in 0..w * h {
        if lab[start] != 0 || g[start] == 0 {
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
                    if lab[q] == 0 && g[q] > 0 {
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

/// A 24-bit BMP of the view (gray repeated, alpha dropped); None when memory runs out or the size has no BMP field.
pub fn bmp24(w: usize, h: usize, c: usize, px: &[u8]) -> Option<Vec<u8>> {
    let row: usize = (w.checked_mul(3)?.checked_add(3)?) & !3usize;
    let size: usize = row.checked_mul(h)?.checked_add(54)?;
    let size32 = u32::try_from(size).ok()?;
    let w32 = i32::try_from(w).ok()?;
    let h32 = i32::try_from(h).ok()?;
    let img32 = u32::try_from(row * h).ok()?;
    let mut out = crate::image::try_vec(size, 0u8)?;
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
            let p = (y * w + x) * c;
            let r = px[p];
            let g = if c >= 3 { px[p + 1] } else { r };
            let b = if c >= 3 { px[p + 2] } else { r };
            out[dst + x * 3] = b;
            out[dst + x * 3 + 1] = g;
            out[dst + x * 3 + 2] = r;
        }
    }
    Some(out)
}
