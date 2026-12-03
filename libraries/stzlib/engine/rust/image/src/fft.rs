//! The forward and inverse DFT of any length, ported from engine/src/fft.zig (stzlib 9f08c4dec) -- the part the image
//! group calls (`transform`): radix-2 Cooley-Tukey for a power of two, Bluestein's chirp-z for any other length, the
//! twiddles recomputed with cos and sin at every k, as the Zig does.

use crate::image::try_vec;
use crate::zmath;
use std::f64::consts::PI;

fn is_power_of_two(n: usize) -> bool {
    n != 0 && (n & (n - 1)) == 0
}

fn next_power_of_two(n: usize) -> usize {
    let mut m: usize = 1;
    while m < n {
        m <<= 1;
    }
    m
}

#[allow(clippy::cast_precision_loss)]
fn f(v: usize) -> f64 {
    v as f64
}

fn radix2_forward(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    if n < 2 {
        return;
    }
    let mut j: usize = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut span: usize = 2;
    while span <= n {
        let half = span / 2;
        let base = -2.0 * PI / f(span);
        let mut start: usize = 0;
        while start < n {
            for k in 0..half {
                let ang = base * f(k);
                let wr = zmath::cos(ang);
                let wi = zmath::sin(ang);
                let lo = start + k;
                let hi = lo + half;
                let xr = re[hi] * wr - im[hi] * wi;
                let xi = re[hi] * wi + im[hi] * wr;
                re[hi] = re[lo] - xr;
                im[hi] = im[lo] - xi;
                re[lo] += xr;
                im[lo] += xi;
            }
            start += span;
        }
        span <<= 1;
    }
}

fn bluestein_forward(re: &mut [f64], im: &mut [f64]) -> Option<()> {
    let n = re.len();
    if n < 2 {
        return Some(());
    }
    let m = next_power_of_two(2 * n - 1);
    let mut ar = try_vec(m, 0.0f64)?;
    let mut ai = try_vec(m, 0.0f64)?;
    let mut br = try_vec(m, 0.0f64)?;
    let mut bi = try_vec(m, 0.0f64)?;
    let nf = f(n);
    for j in 0..n {
        let q = (j * j) % (2 * n);
        let ang = PI * f(q) / nf;
        let cr = zmath::cos(ang);
        let ci = zmath::sin(ang);
        ar[j] = re[j] * cr + im[j] * ci;
        ai[j] = im[j] * cr - re[j] * ci;
        br[j] = cr;
        bi[j] = ci;
        if j != 0 {
            br[m - j] = cr;
            bi[m - j] = ci;
        }
    }
    radix2_forward(&mut ar, &mut ai);
    radix2_forward(&mut br, &mut bi);
    for t in 0..m {
        let pr = ar[t] * br[t] - ai[t] * bi[t];
        let pi = ar[t] * bi[t] + ai[t] * br[t];
        ar[t] = pr;
        ai[t] = pi;
    }
    for v in &mut ai {
        *v = -*v;
    }
    radix2_forward(&mut ar, &mut ai);
    let invm = 1.0 / f(m);
    for t in 0..m {
        ar[t] *= invm;
        ai[t] = -ai[t] * invm;
    }
    for k in 0..n {
        let q = (k * k) % (2 * n);
        let ang = PI * f(q) / nf;
        let cr = zmath::cos(ang);
        let ci = zmath::sin(ang);
        re[k] = ar[k] * cr + ai[k] * ci;
        im[k] = ai[k] * cr - ar[k] * ci;
    }
    Some(())
}

/// In place, any length, forward (exp(-2 pi i j k / n), unscaled) or inverse (the opposite sign, divided by n). None when
/// memory runs out.
pub fn transform(re: &mut [f64], im: &mut [f64], inverse: bool) -> Option<()> {
    let n = re.len();
    if n != im.len() || n < 2 {
        return Some(());
    }
    if inverse {
        for v in im.iter_mut() {
            *v = -*v;
        }
    }
    if is_power_of_two(n) {
        radix2_forward(re, im);
    } else {
        bluestein_forward(re, im)?;
    }
    if inverse {
        let inv = 1.0 / f(n);
        for i in 0..n {
            re[i] *= inv;
            im[i] = -im[i] * inv;
        }
    }
    Some(())
}
