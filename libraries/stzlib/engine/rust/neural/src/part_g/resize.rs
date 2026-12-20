//! The pixel arithmetic of the vision faculties, ported from vision.zig at stzlib 9f08c4dec: the RGB copy, PIL's
//! antialiased resize in its own fixed-point arithmetic (bilinear, bicubic, Lanczos), and the float resizes PyTorch's
//! bicubic and bilinear post-processing interpolate with. image_core's bilinear resize and replicated crop are part
//! F1's (`crate::part_f1::image_core`).
//!
//! Every function here is handed sizes its caller has checked (a dimension of at least 1 and a buffer of its size): the
//! Zig file's own functions assume the same, and stop the host when a caller does not hold to it.
use stz_zmath::ZigMath;

/// A whole, non-negative f64 as a usize; 0 for anything else (every caller passes a floor or a rounding of a
/// non-negative value).
pub fn usize_of(v: f64) -> usize {
    stz_seam::exact_u64(v).and_then(|x| usize::try_from(x).ok()).unwrap_or(0)
}

/// A whole f64 as an i64, toward zero as Zig's @intFromFloat; 0 for a value past i64.
pub fn i64_trunc(v: f64) -> i64 {
    stz_seam::exact_i64(v.trunc()).unwrap_or(0)
}

/// usize to f64, as Zig's @floatFromInt.
#[allow(clippy::cast_precision_loss)]
pub fn f64_of(v: usize) -> f64 {
    v as f64
}

/// i64 to f64, as Zig's @floatFromInt.
#[allow(clippy::cast_precision_loss)]
pub fn f64_of_i(v: i64) -> f64 {
    v as f64
}

/// usize to f32, as Zig's @floatFromInt.
#[allow(clippy::cast_precision_loss)]
pub fn f32_of(v: usize) -> f32 {
    v as f32
}

/// f64 to f32, nearest, as Zig's @floatCast.
#[allow(clippy::cast_possible_truncation)]
pub fn narrow(v: f64) -> f32 {
    v as f32
}

/// An RGB (3-channel) copy of a pixel buffer of c bytes a pixel: a 1- or 2-byte pixel's first byte is its gray, a pixel
/// of 3 or more is its first three bytes.
pub fn to_rgb(px: &[u8], w: usize, h: usize, c: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 3];
    for i in 0..w * h {
        let s = &px[i * c..];
        out[i * 3] = s[0];
        out[i * 3 + 1] = if c >= 3 { s[1] } else { s[0] };
        out[i * 3 + 2] = if c >= 3 { s[2] } else { s[0] };
    }
    out
}

/// The filters of PIL's Image.resize.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PilFilter {
    Bilinear,
    Bicubic,
    Lanczos,
}

fn pil_support(f: PilFilter) -> f64 {
    match f {
        PilFilter::Bilinear => 1.0,
        PilFilter::Bicubic => 2.0,
        PilFilter::Lanczos => 3.0,
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let px = x * std::f64::consts::PI;
    px.zsin() / px
}

fn pil_weight(f: PilFilter, x: f64) -> f64 {
    match f {
        PilFilter::Bilinear => {
            if x.abs() < 1.0 {
                1.0 - x.abs()
            } else {
                0.0
            }
        }
        PilFilter::Lanczos => {
            if x > -3.0 && x < 3.0 {
                sinc(x) * sinc(x / 3.0)
            } else {
                0.0
            }
        }
        PilFilter::Bicubic => {
            // PIL's bicubic_filter, a = -0.5
            let a = -0.5;
            let t = x.abs();
            if t < 1.0 {
                ((a + 2.0) * t - (a + 3.0)) * t * t + 1.0
            } else if t < 2.0 {
                (((t - 5.0) * t + 8.0) * t - 4.0) * a
            } else {
                0.0
            }
        }
    }
}

/// PIL's precomputed coefficients of one axis: for each output pixel its first input pixel and count (`bounds`), and
/// `ksize` fixed-point weights (22 fractional bits).
fn pil_coeffs(f: PilFilter, in_size: usize, out_size: usize) -> (Vec<usize>, Vec<i32>, usize) {
    let scale = f64_of(in_size) / f64_of(out_size);
    let fscale = scale.max(1.0);
    let support = pil_support(f) * fscale;
    let ksize = usize_of(support.ceil()) * 2 + 1;
    let mut kk = vec![0i32; out_size * ksize];
    let mut bounds = vec![0usize; out_size * 2];
    let mut w = vec![0.0f64; ksize];
    let in_i = i64::try_from(in_size).unwrap_or(i64::MAX);
    for xx in 0..out_size {
        let center = (f64_of(xx) + 0.5) * scale;
        let ss = 1.0 / fscale;
        let mut xmin = i64_trunc(center - support + 0.5);
        if xmin < 0 {
            xmin = 0;
        }
        let mut xmax = i64_trunc(center + support + 0.5);
        if xmax > in_i {
            xmax = in_i;
        }
        xmax -= xmin;
        let n = usize::try_from(xmax).unwrap_or(0).min(ksize);
        let mut total = 0.0f64;
        for (x, wx) in w.iter_mut().enumerate().take(n) {
            let d = (f64_of_i(i64::try_from(x).unwrap_or(0) + xmin) - center + 0.5) * ss;
            let wt = pil_weight(f, d);
            *wx = wt;
            total += wt;
        }
        for x in 0..n {
            let k = if total != 0.0 { w[x] / total } else { 0.0 };
            let fixed = if k < 0.0 { k * f64::from(1u32 << 22) - 0.5 } else { k * f64::from(1u32 << 22) + 0.5 };
            kk[xx * ksize + x] = i32::try_from(i64_trunc(fixed)).unwrap_or(0);
        }
        bounds[xx * 2] = usize::try_from(xmin).unwrap_or(0);
        bounds[xx * 2 + 1] = n;
    }
    (bounds, kk, ksize)
}

fn clip8(v: i64) -> u8 {
    let s = v >> 22;
    u8::try_from(s.clamp(0, 255)).unwrap_or(0)
}

/// PIL's Image.resize for a filter and nc interleaved channels (1 to 4), in its fixed-point arithmetic: the horizontal
/// pass, an 8-bit image between, then the vertical pass.
#[allow(clippy::too_many_arguments)]
pub fn resize_pil(f: PilFilter, nc: usize, src: &[u8], w: usize, h: usize, ow: usize, oh: usize, out: &mut [u8]) {
    let (bx, kx, nx) = pil_coeffs(f, w, ow);
    let (by, ky, ny) = pil_coeffs(f, h, oh);
    let mut mid = vec![0u8; ow * h * nc];
    for y in 0..h {
        for xx in 0..ow {
            let x0 = bx[xx * 2];
            let n = bx[xx * 2 + 1];
            let k = &kx[xx * nx..];
            for ch in 0..nc {
                let mut ss: i64 = 1 << 21;
                for x in 0..n {
                    ss += i64::from(src[(y * w + x0 + x) * nc + ch]) * i64::from(k[x]);
                }
                mid[(y * ow + xx) * nc + ch] = clip8(ss);
            }
        }
    }
    for yy in 0..oh {
        let y0 = by[yy * 2];
        let n = by[yy * 2 + 1];
        let k = &ky[yy * ny..];
        for xx in 0..ow {
            for ch in 0..nc {
                let mut ss: i64 = 1 << 21;
                for y in 0..n {
                    ss += i64::from(mid[((y0 + y) * ow + xx) * nc + ch]) * i64::from(k[y]);
                }
                out[(yy * ow + xx) * nc + ch] = clip8(ss);
            }
        }
    }
}

fn cubic_w(t0: f64) -> f64 {
    let a = -0.75;
    let t = t0.abs();
    if t <= 1.0 {
        return ((a + 2.0) * t - (a + 3.0)) * t * t + 1.0;
    }
    if t < 2.0 {
        return ((a * t - 5.0 * a) * t + 8.0 * a) * t - 4.0 * a;
    }
    0.0
}

/// A float map resized by PyTorch's bicubic (align_corners false, a = -0.75, borders clamped), one axis then the other.
pub fn resize_cubic_f(src: &[f32], w: usize, h: usize, ow: usize, oh: usize, out: &mut [f32]) {
    let mut mid = vec![0.0f32; ow * h];
    let sx = f64_of(w) / f64_of(ow);
    let sy = f64_of(h) / f64_of(oh);
    let (wi, hi) = (i64::try_from(w).unwrap_or(i64::MAX), i64::try_from(h).unwrap_or(i64::MAX));
    for x in 0..ow {
        let cx = (f64_of(x) + 0.5) * sx - 0.5;
        let fx = i64_trunc(cx.floor());
        let mut wts = [0.0f64; 4];
        let mut idx = [0usize; 4];
        for k in 0..4 {
            let kk = fx - 1 + i64::try_from(k).unwrap_or(0);
            wts[k] = cubic_w(cx - f64_of_i(kk));
            idx[k] = usize::try_from(kk.clamp(0, wi - 1)).unwrap_or(0);
        }
        for y in 0..h {
            let mut acc = 0.0f64;
            for k in 0..4 {
                acc += wts[k] * f64::from(src[y * w + idx[k]]);
            }
            mid[y * ow + x] = narrow(acc);
        }
    }
    for y in 0..oh {
        let cy = (f64_of(y) + 0.5) * sy - 0.5;
        let fy = i64_trunc(cy.floor());
        let mut wts = [0.0f64; 4];
        let mut idx = [0usize; 4];
        for k in 0..4 {
            let kk = fy - 1 + i64::try_from(k).unwrap_or(0);
            wts[k] = cubic_w(cy - f64_of_i(kk));
            idx[k] = usize::try_from(kk.clamp(0, hi - 1)).unwrap_or(0);
        }
        for x in 0..ow {
            let mut acc = 0.0f64;
            for k in 0..4 {
                acc += wts[k] * f64::from(mid[idx[k] * ow + x]);
            }
            out[y * ow + x] = narrow(acc);
        }
    }
}

/// A float map resized as PyTorch's bilinear without aligned corners (half-pixel centres, borders clamped); the source
/// rows are `sw` apart, so a crop of a wider map is read in place.
#[allow(clippy::too_many_arguments)]
pub fn resize_linear_f(src: &[f32], w: usize, h: usize, sw: usize, ow: usize, oh: usize, out: &mut [f32]) {
    let mut fx = vec![0.0f32; ow];
    let mut ix = vec![0usize; ow];
    let sx = f64_of(w) / f64_of(ow);
    let sy = f64_of(h) / f64_of(oh);
    for x in 0..ow {
        let cx = 0.0f64.max((f64_of(x) + 0.5) * sx - 0.5);
        let x0 = usize_of(cx.floor()).min(w - 1);
        ix[x] = x0;
        fx[x] = narrow(cx - f64_of(x0));
    }
    for y in 0..oh {
        let cy = 0.0f64.max((f64_of(y) + 0.5) * sy - 0.5);
        let y0 = usize_of(cy.floor()).min(h - 1);
        let y1 = (y0 + 1).min(h - 1);
        let ly = narrow(cy - f64_of(y0));
        for x in 0..ow {
            let x0 = ix[x];
            let x1 = (x0 + 1).min(w - 1);
            let lx = fx[x];
            let top = src[y0 * sw + x0] * (1.0 - lx) + src[y0 * sw + x1] * lx;
            let bot = src[y1 * sw + x0] * (1.0 - lx) + src[y1 * sw + x1] * lx;
            out[y * ow + x] = top * (1.0 - ly) + bot * ly;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_picture_stays_flat_under_every_filter() {
        let src = vec![128u8; 5 * 3 * 3];
        for f in [PilFilter::Bilinear, PilFilter::Bicubic, PilFilter::Lanczos] {
            let mut out = vec![0u8; 7 * 9 * 3];
            resize_pil(f, 3, &src, 5, 3, 7, 9, &mut out);
            assert!(out.iter().all(|&v| v == 128));
        }
    }

    /// The guard's synthetic picture: channel ch of (x, y) is (x*7 + y*13 + ch*29 + seed) % 256.
    fn gpic(w: usize, h: usize, c: usize, seed: usize) -> Vec<u8> {
        let mut b = Vec::with_capacity(w * h * c);
        for y in 0..h {
            for x in 0..w {
                for ch in 0..c {
                    b.push(u8::try_from((x * 7 + y * 13 + ch * 29 + seed) % 256).unwrap());
                }
            }
        }
        b
    }

    fn fnv(b: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &x in b {
            h ^= u64::from(x);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    /// PIL 12.3.0's own Image.resize of the same pictures (sum and FNV-1a of the bytes), computed outside this crate.
    #[test]
    fn pil_resize_byte_for_byte() {
        let cases = [
            ((40, 30, 3, 5), (768, 768), PilFilter::Bicubic, 224_403_586u64, 0xe675_21df_d5bb_b0bfu64),
            ((97, 61, 3, 9), (23, 17), PilFilter::Bilinear, 149_524, 0x22be_3814_93f3_d6d9),
            ((97, 61, 3, 9), (23, 17), PilFilter::Lanczos, 149_535, 0x1e76_25b3_bb7f_92f6),
            ((50, 40, 1, 3), (320, 320), PilFilter::Lanczos, 13_025_328, 0x8673_f89f_e8b1_e029),
            ((300, 200, 3, 1), (518, 518), PilFilter::Bicubic, 102_621_212, 0xa2cb_a4db_5055_f9a3),
            ((333, 251, 3, 2), (1024, 772), PilFilter::Bilinear, 302_379_834, 0xc105_a12a_0efa_1391),
        ];
        for ((w, h, c, s), (ow, oh), f, sum, digest) in cases {
            let src = gpic(w, h, c, s);
            let mut out = vec![0u8; ow * oh * c];
            resize_pil(f, c, &src, w, h, ow, oh, &mut out);
            assert_eq!(out.iter().map(|&v| u64::from(v)).sum::<u64>(), sum, "{w} x {h} -> {ow} x {oh}");
            assert_eq!(fnv(&out), digest, "{w} x {h} -> {ow} x {oh}");
        }
    }

    #[test]
    fn the_float_resizes_keep_a_constant() {
        let src = vec![0.25f32; 6 * 4];
        let mut out = vec![0.0f32; 9 * 5];
        resize_cubic_f(&src, 6, 4, 9, 5, &mut out);
        assert!(out.iter().all(|&v| (v - 0.25).abs() < 1e-6));
        resize_linear_f(&src, 6, 4, 6, 9, 5, &mut out);
        assert!(out.iter().all(|&v| v == 0.25));
    }
}
