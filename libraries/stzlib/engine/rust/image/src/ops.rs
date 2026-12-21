//! The image plane's analysis operations, ported from engine/src/image_ops.zig (stzlib 9f08c4dec): morphology, median,
//! histogram equalisation, Sobel and Scharr, Canny, the integral image, adaptive and Sauvola thresholds, template
//! matching, connected components with statistics, the 2D FFT, grid argmax, comparison and the border-flood foreground.
//! OpenCV's conventions, read through BT.601 gray where an operation is defined on gray.

use crate::fft;
use crate::image::{self, Image, Made, NO_IMAGE, OUT_OF_MEMORY, State, gray_of, round8, try_vec, with};
use crate::imcore;
use crate::zmath;

fn oom() -> String {
    String::from(OUT_OF_MEMORY)
}

fn gray_plane(im: &Image) -> Result<Vec<u8>, String> {
    let n = im.wu() * im.hu();
    let mut g = try_vec(n, 0u8).ok_or_else(oom)?;
    for (i, v) in g.iter_mut().enumerate() {
        *v = gray_of(im, i);
    }
    Ok(g)
}

fn clamp_idx(i: i64, n: i64) -> usize {
    usize::try_from(0.max((n - 1).min(i))).unwrap_or(0)
}

fn iu(v: usize) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn ui(v: i64) -> usize {
    usize::try_from(v).unwrap_or(0)
}

/// A floor of a finite f64 as i64, saturating at the ends of i64. The thresholds it reads compare against magnitudes a
/// few million at most, so a saturated threshold decides exactly as the true one; the Zig stops the host past i64.
fn sat_i64(v: f64) -> i64 {
    let f = v.floor();
    if f >= 9_223_372_036_854_775_807.0 {
        i64::MAX
    } else if f <= -9_223_372_036_854_775_808.0 {
        i64::MIN
    } else {
        stz_seam::exact_i64(f).unwrap_or(0)
    }
}

// ------------------------------------------------------------------ morphology

/// OpenCV's getStructuringElement(shape, (k, k)): 0 rect, 1 cross, 2 ellipse.
fn structuring(shape: u32, k: usize, mask: &mut [bool]) {
    mask.fill(false);
    let r = iu(k / 2);
    match shape {
        0 => mask.fill(true),
        1 => {
            for i in 0..k {
                mask[ui(r) * k + i] = true;
                mask[i * k + ui(r)] = true;
            }
        }
        _ => {
            let inv_r2: f64 = if r > 0 { 1.0 / imcore::f64_of_i(r * r) } else { 0.0 };
            for i in 0..iu(k) {
                let dy = i - r;
                let mut j1: i64 = 0;
                let mut j2: i64 = 0;
                if dy.abs() <= r {
                    let v = imcore::f64_of_i(r) * (imcore::f64_of_i(r * r - dy * dy) * inv_r2).sqrt();
                    let dx = stz_seam::exact_i64(v.round()).unwrap_or(0);
                    j1 = (r - dx).max(0);
                    j2 = (r + dx + 1).min(iu(k));
                }
                let mut j = j1;
                while j < j2 {
                    mask[ui(i) * k + ui(j)] = true;
                    j += 1;
                }
            }
        }
    }
}

/// One erosion (min) or dilation (max) pass; pixels outside the image are ignored.
fn morph_pass(im: &Image, src: &[u8], dst: &mut [u8], mask: &[bool], k: usize, dilate: bool) {
    let r = iu(k / 2);
    let wi = i64::from(im.w);
    let hi = i64::from(im.h);
    let (w, c) = (im.wu(), im.cu());
    for y in 0..hi {
        for x in 0..wi {
            for ch in 0..c {
                let mut best: u8 = if dilate { 0 } else { 255 };
                for dy in -r..=r {
                    let yy = y + dy;
                    if yy < 0 || yy >= hi {
                        continue;
                    }
                    for dx in -r..=r {
                        if !mask[ui(dy + r) * k + ui(dx + r)] {
                            continue;
                        }
                        let xx = x + dx;
                        if xx < 0 || xx >= wi {
                            continue;
                        }
                        let v = src[(ui(yy) * w + ui(xx)) * c + ch];
                        best = if dilate { best.max(v) } else { best.min(v) };
                    }
                }
                dst[(ui(y) * w + ui(x)) * c + ch] = best;
            }
        }
    }
}

/// (image, op 0..6 erode dilate open close gradient tophat blackhat, shape 0 rect 1 cross 2 ellipse, k)
pub fn morph(id: i64, op: u32, shape: u32, k: u32) -> i64 {
    with(|s| {
        if op > 6 || shape > 2 {
            return s.fail("image: morphology op 0..6 and shape 0..2");
        }
        s.op(id, |im| {
            if k < 1 || k % 2 == 0 || k > 255 {
                return Err(format!("image: a morphology kernel is odd, 1..255, not {k}"));
            }
            let ku = usize::try_from(k).unwrap_or(1);
            let n = im.px.len();
            let mut mask = try_vec(ku * ku, false).ok_or_else(oom)?;
            structuring(shape, ku, &mut mask);
            let mut a = try_vec(n, 0u8).ok_or_else(oom)?;
            let mut b = try_vec(n, 0u8).ok_or_else(oom)?;
            match op {
                0 => morph_pass(im, &im.px, &mut a, &mask, ku, false),
                1 => morph_pass(im, &im.px, &mut a, &mask, ku, true),
                2 => {
                    morph_pass(im, &im.px, &mut b, &mask, ku, false);
                    morph_pass(im, &b, &mut a, &mask, ku, true);
                }
                3 => {
                    morph_pass(im, &im.px, &mut b, &mask, ku, true);
                    morph_pass(im, &b, &mut a, &mask, ku, false);
                }
                4 => {
                    morph_pass(im, &im.px, &mut a, &mask, ku, true);
                    morph_pass(im, &im.px, &mut b, &mask, ku, false);
                    for (x, &y) in a.iter_mut().zip(b.iter()) {
                        *x -= y;
                    }
                }
                5 => {
                    morph_pass(im, &im.px, &mut b, &mask, ku, false);
                    morph_pass(im, &b, &mut a, &mask, ku, true);
                    for (x, &sv) in a.iter_mut().zip(im.px.iter()) {
                        *x = sv.saturating_sub(*x);
                    }
                }
                _ => {
                    morph_pass(im, &im.px, &mut b, &mask, ku, true);
                    morph_pass(im, &b, &mut a, &mask, ku, false);
                    for (x, &sv) in a.iter_mut().zip(im.px.iter()) {
                        *x = x.saturating_sub(sv);
                    }
                }
            }
            Ok((im.w, im.h, im.c, a))
        })
    })
}

/// cv2.medianBlur(k): the median of the k x k window, border REPLICATE.
pub fn median(id: i64, k: u32) -> i64 {
    with(|s| {
        s.op(id, |im| {
            if k < 1 || k % 2 == 0 || k > 255 {
                return Err(format!("image: a median window is odd, 1..255, not {k}"));
            }
            let mut out = try_vec(im.px.len(), 0u8).ok_or_else(oom)?;
            let r = i64::from(k / 2);
            let half: u32 = (k * k) / 2;
            let wi = i64::from(im.w);
            let hi = i64::from(im.h);
            let (w, c) = (im.wu(), im.cu());
            for y in 0..hi {
                for x in 0..wi {
                    for ch in 0..c {
                        let mut hist = [0u32; 256];
                        for dy in -r..=r {
                            let yy = clamp_idx(y + dy, hi);
                            for dx in -r..=r {
                                let xx = clamp_idx(x + dx, wi);
                                hist[usize::from(im.px[(yy * w + xx) * c + ch])] += 1;
                            }
                        }
                        let mut acc: u32 = 0;
                        let mut v: usize = 0;
                        while v < 256 {
                            acc += hist[v];
                            if acc > half {
                                break;
                            }
                            v += 1;
                        }
                        out[(ui(y) * w + ui(x)) * c + ch] = u8::try_from(v.min(255)).unwrap_or(255);
                    }
                }
            }
            Ok((im.w, im.h, im.c, out))
        })
    })
}

/// cv2.equalizeHist on the gray.
pub fn equalize(id: i64) -> i64 {
    with(|s| {
        s.op(id, |im| {
            let mut g = gray_plane(im)?;
            let mut hist = [0u64; 256];
            for &v in &g {
                hist[usize::from(v)] += 1;
            }
            let mut first: usize = 0;
            while first < 255 && hist[first] == 0 {
                first += 1;
            }
            let total = u64::try_from(g.len()).unwrap_or(u64::MAX);
            let mut lut = [0u8; 256];
            if hist[first] == total {
                for (i, l) in lut.iter_mut().enumerate() {
                    *l = u8::try_from(i).unwrap_or(255);
                }
            } else {
                let scale = 255.0 / u64_f(total - hist[first]);
                let mut sum: u64 = 0;
                for j in first + 1..256 {
                    sum += hist[j];
                    lut[j] = round8(u64_f(sum) * scale);
                }
            }
            for v in &mut g {
                *v = lut[usize::from(*v)];
            }
            Ok((im.w, im.h, 1, g))
        })
    })
}

#[allow(clippy::cast_precision_loss)]
fn u64_f(v: u64) -> f64 {
    v as f64
}

// ------------------------------------------------------------------ derivatives

/// The gray's first derivative: Sobel 3x3 (smooth 1 2 1) or Scharr (3 10 3), border REFLECT_101 or REPLICATE.
#[allow(clippy::too_many_arguments)]
fn derivative(g: &[u8], w: u32, h: u32, dx: u32, dy: u32, scharr: bool, replicate: bool, out: &mut [f64]) {
    let sm: [f64; 3] = if scharr { [3.0, 10.0, 3.0] } else { [1.0, 2.0, 1.0] };
    let de: [f64; 3] = [-1.0, 0.0, 1.0];
    let kx = if dx == 1 { de } else { sm };
    let ky = if dy == 1 { de } else { sm };
    let wi = i64::from(w);
    let hi = i64::from(h);
    let wu = usize::try_from(w).unwrap_or(0);
    for y in 0..hi {
        for x in 0..wi {
            let mut acc: f64 = 0.0;
            for j in -1i64..=1 {
                let yy = if replicate { clamp_idx(y + j, hi) } else { image::reflect101(y + j, hi) };
                for i in -1i64..=1 {
                    let xx = if replicate { clamp_idx(x + i, wi) } else { image::reflect101(x + i, wi) };
                    acc += ky[ui(j + 1)] * kx[ui(i + 1)] * f64::from(g[yy * wu + xx]);
                }
            }
            out[ui(y) * wu + ui(x)] = acc;
        }
    }
}

/// (image, dx, dy, scharr) -> the derivative grid
pub fn sobel(id: i64, dx: u32, dy: u32, scharr: f64) -> i64 {
    let scharr = scharr != 0.0;
    with(|s| {
        s.grid_op(id, |im| {
            if dx > 1 || dy > 1 || dx + dy == 0 {
                return Err(String::from("image: a first derivative takes dx, dy in 0..1, not both 0"));
            }
            if scharr && dx + dy != 1 {
                return Err(String::from("image: Scharr is one direction at a time"));
            }
            let g = gray_plane(im)?;
            let mut out = try_vec(g.len(), 0.0f64).ok_or_else(oom)?;
            derivative(&g, im.w, im.h, dx, dy, scharr, false, &mut out);
            Ok((im.hu(), im.wu(), out))
        })
    })
}

fn mag_at(mg: &[i64], w: usize, h: usize, x: i64, y: i64) -> i64 {
    if x < 0 || y < 0 || x >= iu(w) || y >= iu(h) {
        return 0;
    }
    mg[ui(y) * w + ui(x)]
}

/// cv2.Canny(gray, low, high, aperture 3, L2gradient): Sobel with BORDER_REPLICATE, |dx|+|dy| (or dx^2+dy^2 against
/// squared thresholds), OpenCV's fixed-point non-maximum suppression, 8-connected hysteresis.
pub fn canny(id: i64, low_in: f64, high_in: f64, l2: f64) -> i64 {
    let l2 = l2 != 0.0;
    with(|s| {
        s.op(id, |im| {
            let (mut low, mut high) = (low_in, high_in);
            if low > high {
                std::mem::swap(&mut low, &mut high);
            }
            let g = gray_plane(im)?;
            let n = g.len();
            let (w, h) = (im.wu(), im.hu());
            let mut gx = try_vec(n, 0.0f64).ok_or_else(oom)?;
            let mut gy = try_vec(n, 0.0f64).ok_or_else(oom)?;
            derivative(&g, im.w, im.h, 1, 0, false, true, &mut gx);
            derivative(&g, im.w, im.h, 0, 1, false, true, &mut gy);
            let mut mag = try_vec(n, 0i64).ok_or_else(oom)?;
            let (mut lo, mut hi) = (sat_i64(low), sat_i64(high));
            if l2 {
                lo = sat_i64(low.min(32767.0) * low.min(32767.0));
                hi = sat_i64(high.min(32767.0) * high.min(32767.0));
            }
            for ((m, &a), &b) in mag.iter_mut().zip(gx.iter()).zip(gy.iter()) {
                let ia = sat_i64(a.trunc());
                let ib = sat_i64(b.trunc());
                *m = if l2 { ia * ia + ib * ib } else { ia.abs() + ib.abs() };
            }
            let mut st = try_vec(n, 0u8).ok_or_else(oom)?;
            const TG22: i64 = 13573;
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let m = mag[i];
                    if m <= lo {
                        continue;
                    }
                    let xs = sat_i64(gx[i].trunc());
                    let ys = sat_i64(gy[i].trunc());
                    let ax = xs.abs();
                    let ay = ys.abs() << 15;
                    let tg22x = ax * TG22;
                    let (xi, yi) = (iu(x), iu(y));
                    let keep = if ay < tg22x {
                        m > mag_at(&mag, w, h, xi - 1, yi) && m >= mag_at(&mag, w, h, xi + 1, yi)
                    } else {
                        let tg67x = tg22x + (ax << 16);
                        if ay > tg67x {
                            m > mag_at(&mag, w, h, xi, yi - 1) && m >= mag_at(&mag, w, h, xi, yi + 1)
                        } else {
                            let sgn: i64 = if (xs ^ ys) < 0 { -1 } else { 1 };
                            m > mag_at(&mag, w, h, xi - sgn, yi - 1) && m > mag_at(&mag, w, h, xi + sgn, yi + 1)
                        }
                    };
                    if keep {
                        st[i] = if m > hi { 2 } else { 1 };
                    }
                }
            }
            let mut stack: Vec<usize> = Vec::new();
            for (iseed, &v) in st.iter().enumerate() {
                if v == 2 {
                    stack.try_reserve(1).map_err(|_| oom())?;
                    stack.push(iseed);
                }
            }
            while let Some(i) = stack.pop() {
                let cx = iu(i % w);
                let cy = iu(i / w);
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let nx = cx + dx;
                        let ny = cy + dy;
                        if nx < 0 || ny < 0 || nx >= iu(w) || ny >= iu(h) {
                            continue;
                        }
                        let j = ui(ny) * w + ui(nx);
                        if st[j] == 1 {
                            st[j] = 2;
                            stack.try_reserve(1).map_err(|_| oom())?;
                            stack.push(j);
                        }
                    }
                }
            }
            let mut out = try_vec(n, 0u8).ok_or_else(oom)?;
            for (o, &v) in out.iter_mut().zip(st.iter()) {
                *o = if v == 2 { 255 } else { 0 };
            }
            Ok((im.w, im.h, 1, out))
        })
    })
}

// ------------------------------------------------------------------ integral / local thresholds

/// cv2.integral: an (h+1) x (w+1) table, S(y, x) = the sum of the pixels above and left of (x, y).
fn integral_of(g: &[u8], w: usize, h: usize, sq: bool, out: &mut [f64]) {
    out[..=w].fill(0.0);
    for y in 0..h {
        out[(y + 1) * (w + 1)] = 0.0;
        let mut row: f64 = 0.0;
        for x in 0..w {
            let v = f64::from(g[y * w + x]);
            row += if sq { v * v } else { v };
            out[(y + 1) * (w + 1) + x + 1] = out[y * (w + 1) + x + 1] + row;
        }
    }
}

pub fn integral(id: i64) -> i64 {
    with(|s| {
        s.grid_op(id, |im| {
            let g = gray_plane(im)?;
            let (w, h) = (im.wu(), im.hu());
            let mut out = try_vec((w + 1).checked_mul(h + 1).ok_or_else(oom)?, 0.0f64).ok_or_else(oom)?;
            integral_of(&g, w, h, false, &mut out);
            Ok((h + 1, w + 1, out))
        })
    })
}

/// Window sums through the integral images of the REPLICATE-padded gray.
struct Padded {
    w: usize,
    r: usize,
    s: Vec<f64>,
    q: Vec<f64>,
}

impl Padded {
    /// Every buffer is had before any is filled: a window too large for the machine is refused before memory is
    /// touched (the Zig fills the padded gray first).
    fn make(g: &[u8], w: usize, h: usize, r: usize) -> Option<Padded> {
        let pw = w.checked_add(r.checked_mul(2)?)?;
        let ph = h.checked_add(r.checked_mul(2)?)?;
        let tn = (pw + 1).checked_mul(ph + 1)?;
        let mut pg: Vec<u8> = Vec::new();
        pg.try_reserve_exact(pw.checked_mul(ph)?).ok()?;
        let mut s: Vec<f64> = Vec::new();
        s.try_reserve_exact(tn).ok()?;
        let mut q: Vec<f64> = Vec::new();
        q.try_reserve_exact(tn).ok()?;
        pg.resize(pw * ph, 0);
        s.resize(tn, 0.0);
        q.resize(tn, 0.0);
        for y in 0..ph {
            for x in 0..pw {
                let sy = clamp_idx(iu(y) - iu(r), iu(h));
                let sx = clamp_idx(iu(x) - iu(r), iu(w));
                pg[y * pw + x] = g[sy * w + sx];
            }
        }
        integral_of(&pg, pw, ph, false, &mut s);
        integral_of(&pg, pw, ph, true, &mut q);
        Some(Padded { w: pw, r, s, q })
    }

    /// The sum over the (2r+1)^2 window centred on (x, y) of the original image.
    fn sum(&self, t: &[f64], x: usize, y: usize) -> f64 {
        let k = 2 * self.r + 1;
        let w1 = self.w + 1;
        t[(y + k) * w1 + x + k] - t[y * w1 + x + k] - t[(y + k) * w1 + x] + t[y * w1 + x]
    }
}

/// cv2.adaptiveThreshold(gray, 255, MEAN_C, BINARY, block, C): 255 where src - round(mean) > -ceil(C).
pub fn adaptive_mean(id: i64, block: u32, c: f64) -> i64 {
    with(|s| {
        s.op(id, |im| {
            if block < 3 || block % 2 == 0 {
                return Err(format!("image: an adaptive block is odd and >= 3, not {block}"));
            }
            let g = gray_plane(im)?;
            let r = usize::try_from(block / 2).unwrap_or(0);
            let p = Padded::make(&g, im.wu(), im.hu(), r).ok_or_else(oom)?;
            let bu = u64::from(block);
            let area = u64_f(bu * bu);
            // ceil(C) saturated: src - mean lies in -255..255, so a saturated delta decides as the true one
            let idelta = sat_i64(-c).saturating_neg();
            let mut out = try_vec(g.len(), 0u8).ok_or_else(oom)?;
            let w = im.wu();
            for y in 0..im.hu() {
                for x in 0..w {
                    let mean = i64::from(round8(p.sum(&p.s, x, y) / area));
                    let sv = i64::from(g[y * w + x]);
                    out[y * w + x] = if sv - mean > idelta.saturating_neg() { 255 } else { 0 };
                }
            }
            Ok((im.w, im.h, 1, out))
        })
    })
}

/// Sauvola: T = m * (1 + k * (s / R - 1)) over a block x block window; 255 where gray > T.
pub fn sauvola(id: i64, block: u32, k: f64, rr: f64) -> i64 {
    with(|s| {
        s.op(id, |im| {
            if block < 3 || block % 2 == 0 {
                return Err(format!("image: a Sauvola window is odd and >= 3, not {block}"));
            }
            if !(rr > 0.0) {
                return Err(String::from("image: Sauvola's R is > 0"));
            }
            let g = gray_plane(im)?;
            let p = Padded::make(&g, im.wu(), im.hu(), usize::try_from(block / 2).unwrap_or(0)).ok_or_else(oom)?;
            let bu = u64::from(block);
            let area = u64_f(bu * bu);
            let mut out = try_vec(g.len(), 0u8).ok_or_else(oom)?;
            let w = im.wu();
            for y in 0..im.hu() {
                for x in 0..w {
                    let m = p.sum(&p.s, x, y) / area;
                    let v = 0.0f64.max(p.sum(&p.q, x, y) / area - m * m);
                    let t = m * (1.0 + k * (v.sqrt() / rr - 1.0));
                    out[y * w + x] = if f64::from(g[y * w + x]) > t { 255 } else { 0 };
                }
            }
            Ok((im.w, im.h, 1, out))
        })
    })
}

// ------------------------------------------------------------------ template matching

/// cv2.matchTemplate(gray, tmpl, TM_CCOEFF_NORMED): an (H-h+1) x (W-w+1) grid in -1..1; a flat window scores 0 unless
/// the template is flat too, then 1.
pub fn match_template(id: i64, tid: i64) -> i64 {
    with(|s| {
        let r: Result<(usize, usize, Vec<f64>), String> = (|| {
            let im = s.images.get(id).ok_or_else(|| String::from(NO_IMAGE))?;
            let tm = s.images.get(tid).ok_or_else(|| String::from("image: no such template"))?;
            if tm.w > im.w || tm.h > im.h {
                return Err(format!("image: the template ({}x{}) is larger than the image ({}x{})", tm.w, tm.h, im.w, im.h));
            }
            let g = gray_plane(im)?;
            let t = gray_plane(tm)?;
            let (tw, th) = (tm.wu(), tm.hu());
            let tn = imcore::f64_of(tw * th);
            let mut tmean: f64 = 0.0;
            for &v in &t {
                tmean += f64::from(v);
            }
            tmean /= tn;
            let mut tvar: f64 = 0.0;
            let mut tz = try_vec(t.len(), 0.0f64).ok_or_else(oom)?;
            for (z, &v) in tz.iter_mut().zip(t.iter()) {
                *z = f64::from(v) - tmean;
                tvar += *z * *z;
            }
            let ow = im.wu() - tw + 1;
            let oh = im.hu() - th + 1;
            let mut out = try_vec(ow * oh, 0.0f64).ok_or_else(oom)?;
            let w = im.wu();
            for y in 0..oh {
                for x in 0..ow {
                    let (mut sm, mut s2, mut cr) = (0.0f64, 0.0f64, 0.0f64);
                    for j in 0..th {
                        for i in 0..tw {
                            let v = f64::from(g[(y + j) * w + x + i]);
                            sm += v;
                            s2 += v * v;
                            cr += v * tz[j * tw + i];
                        }
                    }
                    let wvar = s2 - sm * sm / tn;
                    let den = (0.0f64.max(wvar) * tvar).sqrt();
                    out[y * ow + x] = if den > 1e-9 {
                        cr / den
                    } else if tvar < 1e-9 && wvar < 1e-9 {
                        1.0
                    } else {
                        0.0
                    };
                }
            }
            Ok((oh, ow, out))
        })();
        match r {
            Ok((rows, cols, data)) => s.adopt_grid(rows, cols, data),
            Err(m) => s.fail(m),
        }
    })
}

// ------------------------------------------------------------------ components

/// Connected components of the NONZERO gray (cv2.connectedComponentsWithStats, 4 or 8): [labels grid, stats grid], the
/// stats one row per component -- left, top (1-based), width, height, area, centroid x, centroid y (1-based) -- and
/// made first, as the Zig makes it; [0, 0] when refused.
pub fn components(id: i64, conn8: f64) -> [i64; 2] {
    let conn8 = conn8 != 0.0;
    with(|s| components_in(s, id, conn8))
}

fn components_in(s: &mut State, id: i64, conn8: bool) -> [i64; 2] {
    let r: Result<(usize, usize, Vec<f64>, usize, Vec<f64>), String> = (|| {
        let im = s.images.get(id).ok_or_else(|| String::from(NO_IMAGE))?;
        let (w, h) = (im.wu(), im.hu());
        let n = w * h;
        let g = gray_plane(im)?;
        let mut lab = try_vec(n, 0u32).ok_or_else(oom)?;
        let comps = imcore::components(&g, w, h, conn8, &mut lab).ok_or_else(oom)?;
        let mut lg = try_vec(n, 0.0f64).ok_or_else(oom)?;
        for (o, &l) in lg.iter_mut().zip(lab.iter()) {
            *o = f64::from(l);
        }
        let mut sg = try_vec(comps.len().max(1) * 7, 0.0f64).ok_or_else(oom)?;
        for (k, c) in comps.iter().enumerate() {
            let a = imcore::f64_of(c.n);
            sg[k * 7] = imcore::f64_of(c.x0 + 1);
            sg[k * 7 + 1] = imcore::f64_of(c.y0 + 1);
            sg[k * 7 + 2] = imcore::f64_of(c.x1 - c.x0 + 1);
            sg[k * 7 + 3] = imcore::f64_of(c.y1 - c.y0 + 1);
            sg[k * 7 + 4] = a;
            sg[k * 7 + 5] = c.sx / a + 1.0;
            sg[k * 7 + 6] = c.sy / a + 1.0;
        }
        Ok((h, w, lg, comps.len(), sg))
    })();
    match r {
        Ok((h, w, lg, nc, sg)) => {
            let st = s.adopt_grid(nc, 7, sg);
            let lgid = s.adopt_grid(h, w, lg);
            [lgid, st]
        }
        Err(m) => {
            s.fail(m);
            [0, 0]
        }
    }
}

// ------------------------------------------------------------------ 2D FFT

/// |FFT2(gray)| as an h x w grid, the zero frequency moved to the centre when `shift`, log(1 + m) when `log`.
pub fn fft2(id: i64, shift: f64, log: f64) -> i64 {
    let (shift, log) = (shift != 0.0, log != 0.0);
    with(|s| {
        s.grid_op(id, |im| {
            let (w, h) = (im.wu(), im.hu());
            let n = w * h;
            let mut re = try_vec(n, 0.0f64).ok_or_else(oom)?;
            let mut imv = try_vec(n, 0.0f64).ok_or_else(oom)?;
            for (i, v) in re.iter_mut().enumerate() {
                *v = f64::from(gray_of(im, i));
            }
            for y in 0..h {
                fft::transform(&mut re[y * w..(y + 1) * w], &mut imv[y * w..(y + 1) * w], false).ok_or_else(oom)?;
            }
            let mut cr = try_vec(h, 0.0f64).ok_or_else(oom)?;
            let mut ci = try_vec(h, 0.0f64).ok_or_else(oom)?;
            for x in 0..w {
                for y in 0..h {
                    cr[y] = re[y * w + x];
                    ci[y] = imv[y * w + x];
                }
                fft::transform(&mut cr, &mut ci, false).ok_or_else(oom)?;
                for y in 0..h {
                    re[y * w + x] = cr[y];
                    imv[y * w + x] = ci[y];
                }
            }
            let mut out = try_vec(n, 0.0f64).ok_or_else(oom)?;
            for y in 0..h {
                for x in 0..w {
                    let sy = if shift { (y + h - h / 2) % h } else { y };
                    let sx = if shift { (x + w - w / 2) % w } else { x };
                    let k = sy * w + sx;
                    let m = (re[k] * re[k] + imv[k] * imv[k]).sqrt();
                    out[y * w + x] = if log { zmath::log(1.0 + m) } else { m };
                }
            }
            Ok((h, w, out))
        })
    })
}

/// [row, column, value] of a grid's largest value, 1-based, the first on a tie; None for no grid.
pub fn grid_arg_max(gid: i64) -> Option<[f64; 3]> {
    with(|s| {
        let g = s.grids.get(gid)?;
        if g.data.is_empty() || g.cols == 0 {
            return None;
        }
        let mut best: usize = 0;
        for (i, &v) in g.data.iter().enumerate() {
            if v > g.data[best] {
                best = i;
            }
        }
        Some([imcore::f64_of(best / g.cols + 1), imcore::f64_of(best % g.cols + 1), g.data[best]])
    })
}

/// [pixels that differ in any channel, largest channel difference, mean, mean squared] of two images of one shape;
/// None when they cannot be compared.
pub fn compare(a: i64, b: i64) -> Option<[f64; 4]> {
    with(|s| {
        let x = s.images.get(a)?;
        let y = s.images.get(b)?;
        if x.w != y.w || x.h != y.h || x.c != y.c {
            return None;
        }
        let n = x.wu() * x.hu();
        let c = x.cu();
        let mut npx: usize = 0;
        let mut mx: u32 = 0;
        let mut sum: f64 = 0.0;
        let mut sq: f64 = 0.0;
        for i in 0..n {
            let mut differs = false;
            for k in 0..c {
                let d = (i32::from(x.px[i * c + k]) - i32::from(y.px[i * c + k])).unsigned_abs();
                if d != 0 {
                    differs = true;
                }
                mx = mx.max(d);
                sum += f64::from(d);
                sq += f64::from(d) * f64::from(d);
            }
            if differs {
                npx += 1;
            }
        }
        let m = imcore::f64_of(n * c);
        Some([imcore::f64_of(npx), f64::from(mx), sum / m, sq / m])
    })
}

/// The picture of how two images of one size and channel count differ (IM10, image_ops.zig difference): each channel
/// |a - b| (OpenCV's absdiff), or with `largest` one channel of the largest channel difference at each pixel. Refused
/// when they cannot be compared.
pub fn difference(a: i64, b: i64, largest: f64) -> i64 {
    let largest = largest != 0.0;
    with(|s| {
        let r = match (s.images.get(a), s.images.get(b)) {
            (Some(x), Some(y)) => difference_of(x, y, largest),
            _ => Err(String::from(NO_IMAGE)),
        };
        s.made(r)
    })
}

fn difference_of(x: &Image, y: &Image, largest: bool) -> Made {
    if x.w != y.w || x.h != y.h || x.c != y.c {
        return Err(String::from("image: the two images differ in size or channels"));
    }
    let n = x.wu() * x.hu();
    let c = x.cu();
    let oc: u8 = if largest { 1 } else { x.c };
    let mut out = try_vec(n * usize::from(oc), 0u8).ok_or_else(oom)?;
    for i in 0..n {
        let mut mx: u8 = 0;
        for k in 0..c {
            let d = x.px[i * c + k].abs_diff(y.px[i * c + k]);
            if largest {
                mx = mx.max(d);
            } else {
                out[i * c + k] = d;
            }
        }
        if largest {
            out[i] = mx;
        }
    }
    Ok((x.w, x.h, oc, out))
}

/// The tolerance the last foreground used.
pub fn foreground_tolerance() -> i32 {
    with(|s| s.last_tolerance)
}

/// What is NOT the background: 255 everywhere but the pixels 4-connected to the border whose gray is within `tol` of the
/// border's median gray (tol 0: three robust sigmas of the border's gray, at least 4). A tolerance past i32 is refused
/// by name (the Zig narrows it to i32 and stops the host).
pub fn foreground(id: i64, tol: u32) -> i64 {
    with(|s| {
        let Some(im) = s.images.get(id) else { return s.fail(NO_IMAGE) };
        let (w, h) = (im.wu(), im.hu());
        let g = match gray_plane(im) {
            Ok(g) => g,
            Err(m) => return s.fail(m),
        };
        let Ok(t_in) = i32::try_from(tol) else {
            return s.fail(format!("image: a foreground tolerance is 0..2147483647, not {tol}"));
        };
        let mut hist = [0usize; 256];
        let mut nb: usize = 0;
        for x in 0..w {
            hist[usize::from(g[x])] += 1;
            hist[usize::from(g[(h - 1) * w + x])] += 1;
            nb += 2;
        }
        for y in 1..h.saturating_sub(1) {
            hist[usize::from(g[y * w])] += 1;
            hist[usize::from(g[y * w + w - 1])] += 1;
            nb += 2;
        }
        let mut acc: usize = 0;
        let mut bg: i32 = 0;
        for (v, &c) in hist.iter().enumerate() {
            acc += c;
            if acc * 2 >= nb {
                bg = i32::try_from(v).unwrap_or(0);
                break;
            }
        }
        let mut tt: i32 = t_in;
        if tol == 0 {
            let (mut q25, mut q75) = (0i32, 0i32);
            let mut a2: usize = 0;
            let mut got25 = false;
            for (v, &c) in hist.iter().enumerate() {
                a2 += c;
                if !got25 && a2 * 4 >= nb {
                    q25 = i32::try_from(v).unwrap_or(0);
                    got25 = true;
                }
                if a2 * 4 >= nb * 3 {
                    q75 = i32::try_from(v).unwrap_or(0);
                    break;
                }
            }
            let sigma = f64::from(q75 - q25) / 1.349;
            tt = 4.max(i32::try_from(sat_i64((3.0 * sigma).ceil())).unwrap_or(i32::MAX));
        }
        s.last_tolerance = tt;
        let near = |v: u8| -> bool {
            let d = i32::from(v) - bg;
            d <= tt && d >= -tt
        };
        let mut out = match try_vec(w * h, 255u8) {
            Some(o) => o,
            None => return s.fail(OUT_OF_MEMORY),
        };
        let mut stack: Vec<usize> = Vec::new();
        for i in 0..w * h {
            let x = i % w;
            let y = i / w;
            if x != 0 && y != 0 && x != w - 1 && y != h - 1 {
                continue;
            }
            if out[i] == 255 && near(g[i]) {
                out[i] = 0;
                stack.push(i);
            }
        }
        while let Some(p) = stack.pop() {
            let px = iu(p % w);
            let py = iu(p / w);
            for d in [[-1i64, 0], [1, 0], [0, -1], [0, 1]] {
                let nx = px + d[0];
                let ny = py + d[1];
                if nx < 0 || ny < 0 || nx >= iu(w) || ny >= iu(h) {
                    continue;
                }
                let q = ui(ny) * w + ui(nx);
                if out[q] == 255 && near(g[q]) {
                    out[q] = 0;
                    stack.push(q);
                }
            }
        }
        let (iw, ih) = (im.w, im.h);
        let r: Made = Ok((iw, ih, 1, out));
        s.made(r)
    })
}
