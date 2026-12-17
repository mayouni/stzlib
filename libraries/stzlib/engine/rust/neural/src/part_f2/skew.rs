//! A scanned page turned level and sharpened (O4), ported from engine/src/ocr_pipeline.zig at stzlib 9f08c4dec
//! (`inkPoints`, `profileScore`, `skewOf`, `deskew`, `sharpnessOf`, `unsharp`, `prepare`): the skew is the angle at
//! which the page's ink falls into the sharpest rows (the projection-profile method), searched within +-3 degrees to
//! 0.02 degree; the sharpness is the mean of the steepest 0.1% of horizontal steps over the page's contrast; the
//! sharpening is PIL's UnsharpMask(1.2, 160, 2). The arithmetic is the Zig's, in its types and order, its `@tan`,
//! `@sin`, `@cos` and `@exp` compiler_rt's (num.rs).
//!
//! Differences from the Zig column: none by rule. A page whose sharpness has no step to measure (an image of at most
//! 21 columns or 21 rows, its border taking all of it) answers the Zig's own value: the division 0 / 0, NaN.

use super::Fail;
use super::image::{Image, bilinear_at, byte_of, load_image, new_image, write_bmp, zeros};
use super::marks::{gray_of, levels_of};
use super::num::{cosf, cut_usize32, expf, fu, fu32, sinf, tanf};

/// The ink points that vote on the skew: text strokes, sparse in their neighbourhood (at most 15 of the 5x5 sampled
/// points around them are ink), away from the image's border (a twentieth of each side).
fn ink_points(gray: &[u8], w: usize, h: usize, ink: u8, step: usize) -> Result<Vec<[f32; 2]>, Fail> {
    let sw = w.div_ceil(step);
    let sh = h.div_ceil(step);
    let mut m: Vec<u8> = zeros(sw * sh)?;
    for j in 0..sh {
        for i in 0..sw {
            m[j * sw + i] = u8::from(gray[(j * step) * w + i * step] < ink);
        }
    }
    let mx = sw / 20;
    let my = sh / 20;
    let mut pts: Vec<[f32; 2]> = Vec::new();
    for j in 0..sh {
        if j < my || j + my >= sh {
            continue;
        }
        for i in 0..sw {
            if i < mx || i + mx >= sw {
                continue;
            }
            if m[j * sw + i] == 0 {
                continue;
            }
            let mut n: u32 = 0;
            for jj in j.saturating_sub(2)..=(j + 2).min(sh - 1) {
                for ii in i.saturating_sub(2)..=(i + 2).min(sw - 1) {
                    n += u32::from(m[jj * sw + ii]);
                }
            }
            if n > 15 {
                continue;
            }
            pts.try_reserve(1).map_err(|_| Fail::Err("OutOfMemory"))?;
            pts.push([fu32(i * step), fu32(j * step)]);
        }
    }
    Ok(pts)
}

fn profile_score(pts: &[[f32; 2]], h: usize, deg: f32) -> Result<f64, Fail> {
    let t = tanf(deg * std::f32::consts::PI / 180.0);
    let n_bins = h + 4096;
    let mut bins: Vec<u32> = zeros(n_bins)?;
    for p in pts {
        // (a bin as wide as the sampling step)
        let yy = (p[1] - p[0] * t + 2048.0) / 2.0;
        if yy < 0.0 {
            continue;
        }
        // yy is finite and at least 0 here: the cut cannot fail
        let b = cut_usize32(yy, "a bin")?;
        if b < n_bins {
            bins[b] += 1;
        }
    }
    let mut sc: f64 = 0.0;
    for &v in &bins {
        sc += f64::from(v) * f64::from(v);
    }
    Ok(sc)
}

/// The page's skew in degrees, searched within +-3 degrees to 0.02 degree.
pub fn skew_of(gray: &[u8], w: usize, h: usize, ink: u8) -> Result<f32, Fail> {
    let pts = ink_points(gray, w, h, ink, 2)?;
    if pts.len() < 200 {
        return Ok(0.0);
    }
    let mut best: f32 = 0.0;
    let mut best_sc: f64 = -1.0;
    let mut d: f32 = -3.0;
    while d <= 3.0001 {
        let sc = profile_score(&pts, h, d)?;
        if sc > best_sc {
            best_sc = sc;
            best = d;
        }
        d += 0.1;
    }
    let centre = best;
    d = centre - 0.1;
    while d <= centre + 0.1001 {
        let sc = profile_score(&pts, h, d)?;
        if sc > best_sc {
            best_sc = sc;
            best = d;
        }
        d += 0.02;
    }
    Ok(best)
}

/// Straightens a scanned page: measures its skew and, when it is at least `min_deg`, writes the image turned level to
/// `out_path` (BMP; the corners filled with the paper's grey). Answers the skew in degrees (0 when level).
pub fn deskew(image_path: &[u8], out_path: &[u8], min_deg: f32) -> Result<f32, Fail> {
    let im = load_image(image_path)?;
    let (w, h) = (im.w, im.h);
    let gray = gray_of(&im)?;
    let lv = levels_of(&gray);
    let deg = skew_of(&gray, w, h, lv.ink)?;
    if deg.abs() < min_deg {
        return Ok(0.0);
    }
    // turn by -deg about the centre: each output pixel samples the input bilinearly
    let paper: u8 = lv.tint.saturating_add(6);
    let mut out = new_image(w, h)?;
    let t = -deg * std::f32::consts::PI / 180.0;
    let cs = cosf(t);
    let sn = sinf(t);
    let cx = fu32(w) / 2.0;
    let cy = fu32(h) / 2.0;
    let wl = fu32(w - 1);
    let hl = fu32(h - 1);
    for y in 0..h {
        for x in 0..w {
            let dx = fu32(x) - cx;
            let dy = fu32(y) - cy;
            // the source of an output pixel: the output rotated back by +deg
            let sx = cs * dx + sn * dy + cx;
            let sy = -sn * dx + cs * dy + cy;
            let o = (y * w + x) * 3;
            if sx < 0.0 || sy < 0.0 || sx > wl || sy > hl {
                out.px[o..o + 3].fill(paper);
                continue;
            }
            // sx and sy are inside the image here: the cuts cannot fail
            let x0 = cut_usize32(sx.floor(), "a source column")?;
            let y0 = cut_usize32(sy.floor(), "a source row")?;
            for k in 0..3 {
                let v = bilinear_at(&im, sx, sy, k, x0, y0);
                out.px[o + k] = byte_of(f64::from(v));
            }
        }
    }
    write_bmp(out_path, &out)?;
    Ok(deg)
}

/// A scan softer than this reads worse on the platform's OCR.
pub const SHARP_LIMIT: f32 = 0.76;
/// ... and sharpening is used only from here up.
pub const SHARP_FLOOR: f32 = 0.5;

/// The mean of the steepest 0.1% of horizontal grey steps over the page's contrast (paper minus its darkest 1%), the
/// image's border left out; 1 when the page has no contrast.
pub fn sharpness_of(gray: &[u8], w: usize, h: usize) -> f32 {
    let mut hist = [0usize; 256];
    for &v in gray {
        hist[usize::from(v)] += 1;
    }
    let mut paper: usize = 255;
    let mut best: usize = 0;
    for (v, &n) in hist.iter().enumerate().skip(128) {
        if n > best {
            best = n;
            paper = v;
        }
    }
    let mut acc: usize = 0;
    let mut ink: usize = 0;
    while ink < 255 && acc + hist[ink] < gray.len() / 100 {
        acc += hist[ink];
        ink += 1;
    }
    if paper <= ink + 10 {
        return 1.0;
    }
    let mut steps = [0usize; 256];
    let mut n: usize = 0;
    let mx = w / 20;
    let my = h / 20;
    for y in my..h - my {
        let row = &gray[y * w..y * w + w];
        for x in mx + 1..w - mx {
            let d = row[x].abs_diff(row[x - 1]);
            steps[usize::from(d)] += 1;
            n += 1;
        }
    }
    let want = (n / 1000).max(1);
    let mut got: usize = 0;
    let mut sum: f64 = 0.0;
    let mut v: usize = 255;
    while got < want {
        let take = steps[v].min(want - got);
        got += take;
        sum += fu(take * v);
        if v == 0 {
            break;
        }
        v -= 1;
    }
    super::num::f32_of(sum / fu(got) / fu(paper - ink))
}

/// An unsharp mask (Gaussian sigma `radius`, `amount` of the difference added back, differences under `threshold`
/// grey levels left alone), in place on every channel.
fn unsharp(im: &mut Image, radius: f32, amount: f32, threshold: f32) -> Result<(), Fail> {
    let r = cut_usize32((3.0 * radius).ceil(), "3 * the radius")?;
    let mut k: Vec<f32> = zeros(2 * r + 1)?;
    let mut ks: f32 = 0.0;
    let rf = fu32(r);
    for (i, kv) in k.iter_mut().enumerate() {
        let x = fu32(i) - rf;
        *kv = expf(-x * x / (2.0 * radius * radius));
        ks += *kv;
    }
    for v in &mut k {
        *v /= ks;
    }
    let (w, h) = (im.w, im.h);
    let mut tmp: Vec<f32> = zeros(w * h)?;
    let mut blur: Vec<f32> = zeros(w * h)?;
    let wl = i64::try_from(w - 1).unwrap_or(i64::MAX);
    let hl = i64::try_from(h - 1).unwrap_or(i64::MAX);
    let ri = i64::try_from(r).unwrap_or(0);
    for ch in 0..3 {
        for y in 0..h {
            for x in 0..w {
                let mut s: f32 = 0.0;
                for (i, &kv) in k.iter().enumerate() {
                    let xx = (i64::try_from(x).unwrap_or(0) + i64::try_from(i).unwrap_or(0) - ri).clamp(0, wl);
                    s += kv * f32::from(im.at(usize::try_from(xx).unwrap_or(0), y)[ch]);
                }
                tmp[y * w + x] = s;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let mut s: f32 = 0.0;
                for (i, &kv) in k.iter().enumerate() {
                    let yy = (i64::try_from(y).unwrap_or(0) + i64::try_from(i).unwrap_or(0) - ri).clamp(0, hl);
                    s += kv * tmp[usize::try_from(yy).unwrap_or(0) * w + x];
                }
                blur[y * w + x] = s;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let p = (y * w + x) * 3 + ch;
                let o = f32::from(im.px[p]);
                let d = o - blur[y * w + x];
                if d.abs() < threshold {
                    continue;
                }
                im.px[p] = byte_of(f64::from(o + amount * d));
            }
        }
    }
    Ok(())
}

/// What `prepare` did: the skew, the sharpness, whether it sharpened and whether it wrote.
#[derive(Clone, Copy, Debug)]
pub struct Prepared {
    pub skew: f32,
    pub sharpness: f32,
    pub sharpened: bool,
    pub written: bool,
}

/// Prepares a scanned page for OCR: turned level when its skew is at least `min_deg`, sharpened when its sharpness is
/// under SHARP_LIMIT (and at least SHARP_FLOOR) and `may_sharpen`; the result is written to `out_path` (BMP) when
/// either applies.
pub fn prepare(image_path: &[u8], out_path: &[u8], min_deg: f32, may_sharpen: bool) -> Result<Prepared, Fail> {
    let mut res = Prepared { skew: 0.0, sharpness: 1.0, sharpened: false, written: false };
    // the sharpness of the page as it was scanned
    {
        let im0 = load_image(image_path)?;
        let g0 = gray_of(&im0)?;
        res.sharpness = sharpness_of(&g0, im0.w, im0.h);
    }
    let deg = deskew(image_path, out_path, min_deg)?;
    res.skew = deg;
    let src = if deg != 0.0 { out_path } else { image_path };
    let mut im = load_image(src)?;
    if may_sharpen && res.sharpness < SHARP_LIMIT && res.sharpness >= SHARP_FLOOR {
        unsharp(&mut im, 1.2, 1.6, 2.0)?;
        write_bmp(out_path, &im)?;
        res.sharpened = true;
    }
    res.written = deg != 0.0 || res.sharpened;
    Ok(res)
}

/// The rounding of a bilinear sample (kept for the tests: `byte_of` of a value in 0..=255).
#[cfg(test)]
fn rounded(v: f32) -> u8 {
    byte_of(super::num::zclamp(f64::from(v), 0.0, 255.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_page_has_no_contrast_and_reads_sharp() {
        let _serial = crate::ocr_error::serial();
        let g = vec![200u8; 100 * 100];
        assert_eq!(sharpness_of(&g, 100, 100), 1.0);
    }

    #[test]
    fn a_hard_edge_is_sharp() {
        let _serial = crate::ocr_error::serial();
        // half black, half white: the steepest steps are 255, the contrast 255
        let (w, h) = (100usize, 100usize);
        let mut g = vec![255u8; w * h];
        for y in 0..h {
            for x in 0..30 {
                g[y * w + x] = 0;
            }
        }
        assert_eq!(sharpness_of(&g, w, h), 1.0);
    }

    #[test]
    fn rounding_halves_away_from_zero() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(rounded(2.5), 3);
        assert_eq!(rounded(254.6), 255);
        assert_eq!(rounded(-3.0), 0);
    }
}
