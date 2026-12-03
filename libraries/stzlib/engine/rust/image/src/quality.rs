//! Is a picture sharp, and is it the same as another -- ported from engine/src/image_quality.zig (stzlib 9f08c4dec):
//! the variance of the Laplacian of the gray (OpenCV's cv2.Laplacian ksize 1, REFLECT_101, then numpy's population
//! variance), and imagehash's 64-bit perceptual hash (the gray reduced to 32 x 32 by the engine's AREA resize, its
//! unnormalised 2D DCT-II, the 8 x 8 low-frequency block, one bit per coefficient above the block's median).

use crate::image::{self, try_vec, with};
use crate::imcore;
use crate::zmath;

fn gray(im: &image::Image) -> Option<Vec<u8>> {
    let (w, h) = (im.wu(), im.hu());
    let mut g = try_vec(w.checked_mul(h)?, 0u8)?;
    imcore::to_gray(w, h, im.cu(), &im.px, &mut g);
    Some(g)
}

#[allow(clippy::cast_precision_loss)]
fn fi(v: i64) -> f64 {
    v as f64
}

/// The variance of the Laplacian of the gray picture; -1 for a handle that is not an image.
pub fn laplacian_variance(id: i64) -> f64 {
    with(|s| {
        let Some(im) = s.images.get(id) else { return -1.0 };
        let Some(g) = gray(im) else { return -1.0 };
        let w = i64::from(im.w);
        let h = i64::from(im.h);
        let wu = im.wu();
        let mut sum: i64 = 0;
        let mut sumsq: i64 = 0;
        for y in 0..h {
            let ym = image::reflect101(y - 1, h);
            let yp = image::reflect101(y + 1, h);
            let uy = usize::try_from(y).unwrap_or(0);
            for x in 0..w {
                let xm = image::reflect101(x - 1, w);
                let xp = image::reflect101(x + 1, w);
                let ux = usize::try_from(x).unwrap_or(0);
                let c = i64::from(g[uy * wu + ux]);
                let v = i64::from(g[ym * wu + ux]) + i64::from(g[yp * wu + ux]) + i64::from(g[uy * wu + xm])
                    + i64::from(g[uy * wu + xp])
                    - 4 * c;
                sum += v;
                sumsq += v * v;
            }
        }
        let n = fi(w * h);
        let mean = fi(sum) / n;
        fi(sumsq) / n - mean * mean
    })
}

/// The 64-bit perceptual hash; None for a handle that is not an image. The gray and its 32 x 32 reduction pass through
/// the plane's table as the Zig's do (each made and freed), so the handles that follow are the Zig's.
pub fn phash(id: i64) -> Option<u64> {
    with(|s| {
        let im = s.images.get(id)?;
        let g = gray(im)?;
        let (w, h) = (im.w, im.h);
        let tmp = s.adopt(w, h, 1, g);
        if tmp == 0 {
            return None;
        }
        let small = s.resize_image(tmp, 32, 32, 2);
        if small == 0 {
            s.free_image(tmp);
            return None;
        }
        let px: Vec<u8> = s.images.get(small).map(|sm| sm.px.clone()).unwrap_or_default();
        s.free_image(small);
        s.free_image(tmp);
        if px.len() < 32 * 32 {
            return None;
        }
        let mut cs = [[0.0f64; 32]; 32];
        for (k, row) in cs.iter_mut().enumerate() {
            for (n, v) in row.iter_mut().enumerate() {
                *v = zmath::cos(std::f64::consts::PI * imcore::f64_of(k) * (2.0 * imcore::f64_of(n) + 1.0) / 64.0);
            }
        }
        let mut tmp1 = [[0.0f64; 32]; 8];
        for k in 0..8 {
            for col in 0..32 {
                let mut acc: f64 = 0.0;
                for row in 0..32 {
                    acc += cs[k][row] * f64::from(px[row * 32 + col]);
                }
                tmp1[k][col] = 2.0 * acc;
            }
        }
        let mut flat = [0.0f64; 64];
        for k in 0..8 {
            for l in 0..8 {
                let mut acc: f64 = 0.0;
                for col in 0..32 {
                    acc += tmp1[k][col] * cs[l][col];
                }
                flat[k * 8 + l] = 2.0 * acc;
            }
        }
        let mut sorted = flat;
        sorted.sort_by(f64::total_cmp);
        let med = (sorted[31] + sorted[32]) / 2.0;
        let mut hsh: u64 = 0;
        for v in flat {
            hsh = (hsh << 1) | u64::from(v > med);
        }
        Some(hsh)
    })
}

/// (image) -> its perceptual hash as 16 lowercase hex digits; "" for a handle that is not an image
pub fn phash_text(id: i64) -> Vec<u8> {
    phash(id).map(|h| format!("{h:016x}").into_bytes()).unwrap_or_default()
}
