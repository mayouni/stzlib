//! The fast Fourier transform of the sound group: engine/src/fft.zig at stzlib 9f08c4dec, ported as the Zig has it
//! (SOUND-SPLIT-01 part (d)). The stats and gpu groups port FFTs of their own; this one is sound's.
//!
//! Two algorithms: radix-2 Cooley-Tukey for a power of two, and Bluestein's chirp-z convolution for every other length,
//! so every length is O(n log n) and every length is the true DFT of the samples given -- nothing is padded behind the
//! caller's back. One direction is implemented: the inverse is conj(fft(conj(x))) / n.
//!
//! The arithmetic is the Zig's, in its order: the twiddle factors are recomputed with cos and sin at every k (never
//! carried by recurrence), j^2 is reduced mod 2n before it becomes an angle, and the scalings are the same products.
//! Where the Zig's allocator answers OutOfMemory, this answers `FftError::OutOfMemory`.

use crate::num::f64_of_usize;
use stz_zmath::ZigMath;

#[derive(Debug, PartialEq)]
pub enum FftError {
    OutOfMemory,
}

pub fn is_power_of_two(n: usize) -> bool {
    n != 0 && (n & (n - 1)) == 0
}

/// The smallest power of two at least n (1 for 0 and 1).
fn next_power_of_two(n: usize) -> Result<usize, FftError> {
    let mut m: usize = 1;
    while m < n {
        // a length past half the address space cannot be allocated anyway
        m = m.checked_shl(1).filter(|&x| x != 0).ok_or(FftError::OutOfMemory)?;
    }
    Ok(m)
}

/// `m` zeros, or OutOfMemory.
fn zeros(m: usize) -> Result<Vec<f64>, FftError> {
    let mut v = Vec::new();
    v.try_reserve_exact(m).map_err(|_| FftError::OutOfMemory)?;
    v.resize(m, 0.0);
    Ok(v)
}

/// In-place forward radix-2 Cooley-Tukey. `re.len()` must be a power of two.
fn radix2_forward(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    if n < 2 {
        return;
    }

    // bit-reversal permutation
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
        let base = -2.0 * std::f64::consts::PI / f64_of_usize(span);
        let mut start: usize = 0;
        while start < n {
            for k in 0..half {
                let ang = base * f64_of_usize(k);
                let wr = ang.zcos();
                let wi = ang.zsin();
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

/// In-place forward DFT for ANY length, via Bluestein's chirp-z convolution.
fn bluestein_forward(re: &mut [f64], im: &mut [f64]) -> Result<(), FftError> {
    let n = re.len();
    if n < 2 {
        return Ok(());
    }

    // the convolution must not wrap: it needs 2n-1 distinct lags
    let two_n = n.checked_mul(2).ok_or(FftError::OutOfMemory)?;
    let m = next_power_of_two(two_n - 1)?;

    let mut ar = zeros(m)?;
    let mut ai = zeros(m)?;
    let mut br = zeros(m)?;
    let mut bi = zeros(m)?;

    let nf = f64_of_usize(n);

    // a_j = x_j * exp(-i*pi*j^2/n) and b_t = exp(+i*pi*t^2/n); j^2 reduced mod 2n before it becomes an angle
    for j in 0..n {
        let q = j.wrapping_mul(j) % two_n;
        let ang = std::f64::consts::PI * f64_of_usize(q) / nf;
        let cr = ang.zcos();
        let ci = ang.zsin();
        // a = x * conj(chirp)
        ar[j] = re[j] * cr + im[j] * ci;
        ai[j] = im[j] * cr - re[j] * ci;
        // b = chirp, stored symmetrically so index (k-j) works cyclically
        br[j] = cr;
        bi[j] = ci;
        if j != 0 {
            br[m - j] = cr;
            bi[m - j] = ci;
        }
    }

    radix2_forward(&mut ar, &mut ai);
    radix2_forward(&mut br, &mut bi);

    // pointwise product
    for t in 0..m {
        let pr = ar[t] * br[t] - ai[t] * bi[t];
        let pi = ar[t] * bi[t] + ai[t] * br[t];
        ar[t] = pr;
        ai[t] = pi;
    }

    // inverse transform of the product: conj -> forward -> conj, scaled by 1/m
    for v in ai.iter_mut() {
        *v = -*v;
    }
    radix2_forward(&mut ar, &mut ai);
    let invm = 1.0 / f64_of_usize(m);
    for t in 0..m {
        ar[t] *= invm;
        ai[t] = -ai[t] * invm;
    }

    // X_k = conj(chirp_k) * c_k
    for k in 0..n {
        let q = k.wrapping_mul(k) % two_n;
        let ang = std::f64::consts::PI * f64_of_usize(q) / nf;
        let cr = ang.zcos();
        let ci = ang.zsin();
        re[k] = ar[k] * cr + ai[k] * ci;
        im[k] = ai[k] * cr - ar[k] * ci;
    }
    Ok(())
}

/// THE TRANSFORM, in place, any length, forward or inverse: forward uses exp(-2*pi*i*j*k/n) and no scaling; inverse
/// the opposite sign and 1/n (NumPy's fft/ifft convention). Mismatched lengths and a length below 2 are left as they
/// are.
pub fn transform(re: &mut [f64], im: &mut [f64], inverse: bool) -> Result<(), FftError> {
    let n = re.len();
    if n != im.len() {
        return Ok(());
    }
    if n < 2 {
        return Ok(()); // the DFT of a single sample is that sample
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
        let inv = 1.0 / f64_of_usize(n);
        for i in 0..n {
            re[i] *= inv;
            im[i] = -im[i] * inv;
        }
    }
    Ok(())
}

/// LINEAR convolution of two real sequences (polynomial multiplication), padded to a power of two; `out` takes the
/// first a.len() + b.len() - 1 values it has room for.
pub fn convolve_real(a: &[f64], b: &[f64], out: &mut [f64]) -> Result<(), FftError> {
    if a.is_empty() || b.is_empty() {
        return Ok(());
    }
    let need = a.len() + b.len() - 1;
    let m = next_power_of_two(need)?;

    let mut ar = zeros(m)?;
    let mut ai = zeros(m)?;
    let mut br = zeros(m)?;
    let mut bi = zeros(m)?;
    ar[..a.len()].copy_from_slice(a);
    br[..b.len()].copy_from_slice(b);

    radix2_forward(&mut ar, &mut ai);
    radix2_forward(&mut br, &mut bi);

    for t in 0..m {
        let pr = ar[t] * br[t] - ai[t] * bi[t];
        let pi = ar[t] * bi[t] + ai[t] * br[t];
        ar[t] = pr;
        ai[t] = -pi; // conjugate for the inverse pass
    }
    radix2_forward(&mut ar, &mut ai);

    let invm = 1.0 / f64_of_usize(m);
    let lim = need.min(out.len());
    for t in 0..lim {
        out[t] = ar[t] * invm;
    }
    Ok(())
}

/// |X_k| per bin.
pub fn magnitudes(re: &mut [f64], im: &mut [f64], out: &mut [f64]) -> Result<(), FftError> {
    transform(re, im, false)?;
    for ((o, r), i) in out.iter_mut().zip(re.iter()).zip(im.iter()) {
        *o = (r * r + i * i).sqrt();
    }
    Ok(())
}

/// The phase angle of each bin, in radians.
pub fn phases(re: &mut [f64], im: &mut [f64], out: &mut [f64]) -> Result<(), FftError> {
    transform(re, im, false)?;
    for ((o, r), i) in out.iter_mut().zip(re.iter()).zip(im.iter()) {
        *o = i.zatan2(*r);
    }
    Ok(())
}

/// |X_k|^2, energy per bin.
pub fn power_spectrum(re: &mut [f64], im: &mut [f64], out: &mut [f64]) -> Result<(), FftError> {
    transform(re, im, false)?;
    for ((o, r), i) in out.iter_mut().zip(re.iter()).zip(im.iter()) {
        *o = r * r + i * i;
    }
    Ok(())
}

/// The bin carrying the most energy, 0-based (0 for a signal too short to have one): bin 0 (the mean) is excluded and
/// only the first half is searched.
pub fn dominant_bin(re: &mut [f64], im: &mut [f64]) -> Result<usize, FftError> {
    let n = re.len();
    if n < 2 {
        return Ok(0);
    }
    transform(re, im, false)?;
    let half = n / 2 + 1;
    let mut best: usize = 1;
    let mut bestv: f64 = -1.0;
    for k in 1..half {
        let m = re[k] * re[k] + im[k] * im[k];
        if m > bestv {
            bestv = m;
            best = k;
        }
    }
    Ok(best)
}

/// The dominant frequency in cycles per sample-interval.
pub fn dominant_frequency(re: &mut [f64], im: &mut [f64]) -> Result<f64, FftError> {
    let n = re.len();
    if n < 2 {
        return Ok(0.0);
    }
    let b = dominant_bin(re, im)?;
    Ok(f64_of_usize(b) / f64_of_usize(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol, "{a} vs {b}");
    }

    #[test]
    fn readings_exclude_dc() {
        let n = 16;
        let mk = || -> Vec<f64> {
            (0..n).map(|j| 10.0 + (2.0 * std::f64::consts::PI * 3.0 * f64_of_usize(j) / f64_of_usize(n)).cos()).collect()
        };
        let (mut re, mut im) = (mk(), vec![0.0; n]);
        let mut mag = vec![0.0; n];
        magnitudes(&mut re, &mut im, &mut mag).unwrap_or(());
        close(mag[0], 160.0, 1e-9);
        close(mag[3], 8.0, 1e-9);
        close(mag[13], 8.0, 1e-9);
        let (mut re, mut im) = (mk(), vec![0.0; n]);
        assert_eq!(dominant_bin(&mut re, &mut im), Ok(3));
        let (mut re, mut im) = (mk(), vec![0.0; n]);
        close(dominant_frequency(&mut re, &mut im).unwrap_or(0.0), 3.0 / 16.0, 1e-12);
    }

    #[test]
    fn round_trip_at_a_power_of_two_and_a_prime() {
        for n in [32usize, 17] {
            let re0: Vec<f64> = (0..n).map(|i| (0.7 * f64_of_usize(i)).sin() + 0.3 * f64_of_usize(i)).collect();
            let im0: Vec<f64> = (0..n).map(|i| (0.2 * f64_of_usize(i)).cos()).collect();
            let (mut re, mut im) = (re0.clone(), im0.clone());
            transform(&mut re, &mut im, false).unwrap_or(());
            transform(&mut re, &mut im, true).unwrap_or(());
            for i in 0..n {
                close(re[i], re0[i], 1e-10);
                close(im[i], im0[i], 1e-10);
            }
        }
    }

    #[test]
    fn bluestein_agrees_with_radix2() {
        let n = 64;
        let mut rr: Vec<f64> = (0..n).map(|i| (0.31 * f64_of_usize(i)).sin() * (1.0 + 0.1 * f64_of_usize(i))).collect();
        let mut ri = vec![0.0; n];
        let mut br = rr.clone();
        let mut bi = vec![0.0; n];
        radix2_forward(&mut rr, &mut ri);
        bluestein_forward(&mut br, &mut bi).unwrap_or(());
        for k in 0..n {
            close(rr[k], br[k], 1e-9);
            close(ri[k], bi[k], 1e-9);
        }
    }

    #[test]
    fn convolution_is_polynomial_multiplication() {
        let mut out = [0.0; 4];
        convolve_real(&[1.0, 2.0, 3.0], &[4.0, 5.0], &mut out).unwrap_or(());
        for (w, g) in [4.0, 13.0, 22.0, 15.0].iter().zip(out.iter()) {
            close(*w, *g, 1e-10);
        }
    }

    #[test]
    fn degenerate_lengths() {
        let mut three = [1.0, 2.0, 4.0];
        let mut three_i = [0.0; 3];
        transform(&mut three, &mut three_i, false).unwrap_or(());
        close(three[0], 7.0, 1e-12);
        transform(&mut three, &mut three_i, true).unwrap_or(());
        close(three[0], 1.0, 1e-12);
        close(three[1], 2.0, 1e-12);
        close(three[2], 4.0, 1e-12);
    }
}
