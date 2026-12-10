//! STATS-SPLIT-01 part (d): linear algebra and signal -- the eigen systems (`eigen_general.zig`), the principal
//! components (`pca.zig`, on `linalg.zig`'s one-sided Jacobi SVD), polynomial roots (`poly.zig`, `complex.zig`), the FFT
//! and convolution (`fft.zig`), binning and the text plots (`plot.zig`, in the module [`plot`] below), and the data
//! frame's describe, correlation matrix and regression (`frame.zig`) -- 24 names, every one taking or answering a list,
//! so every one a hand-written native through `lists::native`. Ported from stzlib 9f08c4dec, function for function, the
//! Zig arithmetic in the Zig order.
//!
//! WHAT IS EXACT. The arithmetic is Zig's, operation for operation, so every double that involves only +, -, *, / and
//! the square root (all correctly rounded on both sides) is Zig's double bit for bit: the eigenvalues and eigenvectors,
//! the polynomial roots, the SVD and PCA, the frame. The functions the Zig takes from its maths library are the Zig's
//! own here too, from `part_e::zmath`: compiler_rt's `@cos` and `@sin` (the FFT's twiddles) and `@log2` (Sturges' bin
//! count), std.math's `atan2` (the phases) and `pow` (the plots' rounding), so an FFT answer is the Zig's to the bit.
//! `hypot` is Zig's own algorithm, ported (`zig_hypot`), because it decides the SVD's singular values and the
//! eigenvectors' phases.
//!
//! THE INPUT RULE at these bridges. A list goes through `lists::numbers` (flat, or rows walked row by row; None for an
//! empty or ragged list, where the Zig bridge answers 0 or the empty text; an item that is not a number is refused, where
//! Zig reads 0). A count (`@intFromFloat` into usize) through `Args::usize`, so a negative number, a fraction, NaN or a
//! text is refused where Zig stops the host or cuts the fraction. A flag (`g(p, k) != 0`) through `Args::f64`. An option
//! of a plot (`@intFromFloat` into a u32 field) must be a whole number from 0 to 4294967295 ([`opt_u32`]), and a
//! character option must not be a surrogate half, which no text can hold ([`opt_char`]).
//!
//! DIVERGENCES from the Zig column, each in part (d)'s report:
//! * eigengeneral of a matrix larger than 64 x 64: Zig keeps the balancing scale and the Hessenberg permutation in two
//!   stack arrays of 64 and, past them, runs the QR iteration on the FULL matrix, which its own comment calls a different
//!   (wrong) computation; here every size is balanced and reduced first, as the 64 x 64 case is.
//! * framedescribe and framedescribeall refuse a column holding NaN: Zig sorts it with a comparison NaN breaks, and its
//!   median and quartiles then depend on the sort's internal order.
//! * a plot whose renderer would stop the host in Zig (an overflow, a value out of range, text that is not UTF-8) is
//!   refused; Zig's own errors (out of memory, a bad shape) answer the empty text, as Zig answers them. The plot module
//!   answers a text whole where Zig's fixed buffers cut or empty it (its own header lists each place).
//! * a fraction where a count or an option is wanted is refused (Zig cuts it).

use crate::lists::{self, Reply};
use crate::numeric::{self, VarianceKind, f64_of};
use crate::part_e::zmath;
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal};

// ---- complex.zig ---------------------------------------------------------------------------------------------------

/// complex.zig's `Complex`: the parts the eigen solver and the roots use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Complex {
    pub re: f64,
    pub im: f64,
}

impl Complex {
    pub fn new(re: f64, im: f64) -> Complex {
        Complex { re, im }
    }

    pub fn real(re: f64) -> Complex {
        Complex { re, im: 0.0 }
    }

    pub fn add(a: Complex, b: Complex) -> Complex {
        Complex::new(a.re + b.re, a.im + b.im)
    }

    pub fn sub(a: Complex, b: Complex) -> Complex {
        Complex::new(a.re - b.re, a.im - b.im)
    }

    pub fn mul(a: Complex, b: Complex) -> Complex {
        Complex::new(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re)
    }

    /// Smith's formula, as complex.zig divides: through the larger part of the divisor first; NaN for a zero divisor.
    pub fn div(a: Complex, b: Complex) -> Complex {
        if b.re.abs() >= b.im.abs() {
            if b.re == 0.0 && b.im == 0.0 {
                return Complex::new(f64::NAN, f64::NAN);
            }
            let r = b.im / b.re;
            let d = b.re + b.im * r;
            return Complex::new((a.re + a.im * r) / d, (a.im - a.re * r) / d);
        }
        let r = b.re / b.im;
        let d = b.re * r + b.im;
        Complex::new((a.re * r + a.im) / d, (a.im * r - a.re) / d)
    }

    pub fn conj(a: Complex) -> Complex {
        Complex::new(a.re, -a.im)
    }

    /// |z| through Zig's hypot.
    pub fn abs(a: Complex) -> f64 {
        zig_hypot(a.re, a.im)
    }

    pub fn abs_squared(a: Complex) -> f64 {
        a.re * a.re + a.im * a.im
    }
}

/// std.math.hypot of Zig 0.15.2 for f64, step for step (the fused path): the larger magnitude alone when the smaller is
/// below its rounding; scaled near the ends of the range; else a square root of a fused multiply-add, corrected once.
pub fn zig_hypot(x: f64, y: f64) -> f64 {
    let lower = f64::MIN_POSITIVE.sqrt();
    let upper = (f64::MAX / 2.0).sqrt();
    let incre = (f64::EPSILON / 2.0).sqrt();
    // floatEpsAt(incre): the distance to the double whose last bit differs
    let scale = (incre - f64::from_bits(incre.to_bits() ^ 1)).abs();
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let mut major = x.abs();
    let mut minor = y.abs();
    if minor > major {
        std::mem::swap(&mut major, &mut minor);
    }
    if major * incre >= minor {
        return major;
    }
    if major > upper {
        return hypot_fused(major * scale, minor * scale) / scale;
    }
    if minor < lower {
        return hypot_fused(major / scale, minor / scale) * scale;
    }
    hypot_fused(major, minor)
}

fn hypot_fused(x: f64, y: f64) -> f64 {
    let r = x.mul_add(x, y * y).sqrt();
    let rr = r * r;
    let xx = x * x;
    let z = (-y).mul_add(y, rr - xx) + r.mul_add(r, -rr) - x.mul_add(x, -xx);
    r - z / (2.0 * r)
}

// ---- eigen_general.zig ---------------------------------------------------------------------------------------------

/// eigen_general.zig's `EigenError.DidNotConverge`: the QR iteration gave up after 30 steps on one eigenvalue.
#[derive(Debug, PartialEq, Eq)]
pub struct DidNotConverge;

const RADIX: f64 = 2.0;

/// A loop index the Zig keeps at 0 or above, as a usize.
fn ux(v: i64) -> usize {
    usize::try_from(v).expect("an index the loop keeps at 0 or above")
}

/// A size as the signed index the Zig loops count down with.
fn sx(v: usize) -> i64 {
    i64::try_from(v).expect("a size below 2^63")
}

/// Parlett and Reinsch balancing by powers of two; `scale` receives each index's factor.
fn balance(a: &mut [f64], n: usize, scale: &mut [f64]) {
    scale[..n].fill(1.0);
    let mut done = false;
    while !done {
        done = true;
        for i in 0..n {
            let mut r = 0.0;
            let mut c = 0.0;
            for j in 0..n {
                if j != i {
                    r += a[i * n + j].abs();
                    c += a[j * n + i].abs();
                }
            }
            if r == 0.0 || c == 0.0 {
                continue;
            }
            let mut g = r / RADIX;
            let mut f = 1.0;
            let s = c + r;
            while c < g {
                f *= RADIX;
                c *= RADIX * RADIX;
            }
            g = r * RADIX;
            while c > g {
                f /= RADIX;
                c /= RADIX * RADIX;
            }
            if (c + r) / f < 0.95 * s {
                done = false;
                let gi = 1.0 / f;
                scale[i] *= f;
                for j in 0..n {
                    a[i * n + j] *= gi;
                }
                for j in 0..n {
                    a[j * n + i] *= f;
                }
            }
        }
    }
}

fn balance_back(v: &mut [f64], n: usize, scale: &[f64]) {
    for i in 0..n {
        for j in 0..n {
            v[i * n + j] *= scale[i];
        }
    }
}

/// Upper Hessenberg by Gaussian elimination with pivoting; the multipliers stay below the subdiagonal.
fn to_hessenberg(a: &mut [f64], n: usize, perm: &mut [usize]) {
    perm[..n].fill(0);
    if n < 3 {
        return;
    }
    for m in 1..n - 1 {
        let mut x = 0.0;
        let mut i = m;
        for j in m..n {
            if a[j * n + (m - 1)].abs() > f64::abs(x) {
                x = a[j * n + (m - 1)];
                i = j;
            }
        }
        perm[m] = i;
        if i != m {
            for j in m - 1..n {
                a.swap(i * n + j, m * n + j);
            }
            for j in 0..n {
                a.swap(j * n + i, j * n + m);
            }
        }
        if x != 0.0 {
            for i in m + 1..n {
                let mut y = a[i * n + (m - 1)];
                if y != 0.0 {
                    y /= x;
                    a[i * n + (m - 1)] = y;
                    for j in m..n {
                        a[i * n + j] -= y * a[m * n + j];
                    }
                    for j in 0..n {
                        a[j * n + m] += y * a[j * n + i];
                    }
                }
            }
        }
    }
}

/// The accumulated Hessenberg transformation, rebuilt from the multipliers.
fn hessenberg_transform(a: &[f64], n: usize, perm: &[usize], z: &mut [f64]) {
    z.fill(0.0);
    for i in 0..n {
        z[i * n + i] = 1.0;
    }
    if n < 3 {
        return;
    }
    let mut mp = n - 2;
    while mp >= 1 {
        for k in mp + 1..n {
            z[k * n + mp] = a[k * n + (mp - 1)];
        }
        let ix = perm[mp];
        if ix != mp {
            for j in mp..n {
                z[mp * n + j] = z[ix * n + j];
                z[ix * n + j] = 0.0;
            }
            z[ix * n + mp] = 1.0;
        }
        if mp == 1 {
            break;
        }
        mp -= 1;
    }
}

fn clear_below_hessenberg(a: &mut [f64], n: usize) {
    for r in 2..n {
        for c in 0..r - 1 {
            a[r * n + c] = 0.0;
        }
    }
}

/// eigen_general.zig's `eigenvalues`: `a` (n x n, row-major) is consumed; `out` receives n eigenvalues, a complex pair
/// as (+im, -im). Every size is balanced and reduced to Hessenberg form before the QR iteration (see the divergence in
/// this module's header).
pub fn eigenvalues(a: &mut [f64], n: usize, out: &mut [Complex]) -> Result<(), DidNotConverge> {
    if n == 0 {
        return Ok(());
    }
    if n == 1 {
        out[0] = Complex::real(a[0]);
        return Ok(());
    }
    let mut scale = vec![0.0; n];
    let mut perm = vec![0usize; n];
    balance(a, n, &mut scale);
    to_hessenberg(a, n, &mut perm);
    clear_below_hessenberg(a, n);
    hqr_shared(a, n, out, None)
}

/// The shared Francis double-shift QR: with `z`, the Schur form and the accumulated transformation too.
fn hqr_shared(a: &mut [f64], n: usize, wr_wi: &mut [Complex], mut z_opt: Option<&mut [f64]>) -> Result<(), DidNotConverge> {
    let accumulate = z_opt.is_some();
    let mut anorm = 0.0;
    for i in 0..n {
        let j0 = if i >= 1 { i - 1 } else { 0 };
        for j in j0..n {
            anorm += a[i * n + j].abs();
        }
    }
    if anorm == 0.0 {
        anorm = 1.0;
    }

    let mut nn: i64 = sx(n) - 1;
    let mut t = 0.0;
    while nn >= 0 {
        let mut its: usize = 0;
        loop {
            let mut l = nn;
            while l >= 1 {
                let ll = ux(l);
                let s = a[(ll - 1) * n + (ll - 1)].abs() + a[ll * n + ll].abs();
                let sc = if s == 0.0 { anorm } else { s };
                if a[ll * n + (ll - 1)].abs() + sc == sc {
                    a[ll * n + (ll - 1)] = 0.0;
                    break;
                }
                l -= 1;
            }
            if l < 0 {
                l = 0;
            }

            let un = ux(nn);
            let mut x = a[un * n + un];
            if l == nn {
                a[un * n + un] = x + t;
                wr_wi[un] = Complex::real(x + t);
                nn -= 1;
                break;
            }

            let un1 = un - 1;
            let mut y = a[un1 * n + un1];
            let mut w = a[un * n + un1] * a[un1 * n + un];
            if l == nn - 1 {
                let p = 0.5 * (y - x);
                let q = p * p + w;
                let mut zz = q.abs().sqrt();
                x += t;
                a[un * n + un] = x;
                a[un1 * n + un1] = y + t;
                if q >= 0.0 {
                    zz = p + if p >= 0.0 { zz } else { -zz };
                    wr_wi[un1] = Complex::real(x + zz);
                    wr_wi[un] = if zz != 0.0 { Complex::real(x - w / zz) } else { Complex::real(x + zz) };
                    if let Some(zv) = z_opt.as_deref_mut() {
                        // rotate the 2x2 block to upper triangular for the back-substitution
                        let xx = a[un * n + un1];
                        let s2 = xx.abs() + zz.abs();
                        let pp = xx / s2;
                        let qq = zz / s2;
                        let r2 = (pp * pp + qq * qq).sqrt();
                        let pn = pp / r2;
                        let qn = qq / r2;
                        for j in un1..n {
                            let zt = a[un1 * n + j];
                            a[un1 * n + j] = qn * zt + pn * a[un * n + j];
                            a[un * n + j] = qn * a[un * n + j] - pn * zt;
                        }
                        for i in 0..=un {
                            let zt = a[i * n + un1];
                            a[i * n + un1] = qn * zt + pn * a[i * n + un];
                            a[i * n + un] = qn * a[i * n + un] - pn * zt;
                        }
                        for i in 0..n {
                            let zt = zv[i * n + un1];
                            zv[i * n + un1] = qn * zt + pn * zv[i * n + un];
                            zv[i * n + un] = qn * zv[i * n + un] - pn * zt;
                        }
                    }
                } else {
                    // a complex pair, stored (+im, -im): the back-substitution finds it by the negative second part
                    wr_wi[un1] = Complex::new(x + p, zz);
                    wr_wi[un] = Complex::new(x + p, -zz);
                }
                nn -= 2;
                break;
            }

            if its == 30 {
                return Err(DidNotConverge);
            }
            if its == 10 || its == 20 {
                t += x;
                for i in 0..=un {
                    a[i * n + i] -= x;
                }
                let s = a[un * n + un1].abs() + a[un1 * n + (un - 2)].abs();
                y = 0.75 * s;
                x = y;
                w = -0.4375 * s * s;
            }
            its += 1;

            let mut m: i64 = nn - 2;
            let mut p = 0.0;
            let mut q = 0.0;
            let mut r = 0.0;
            while m >= l {
                let um = ux(m);
                let zz = a[um * n + um];
                let rr = x - zz;
                let ss = y - zz;
                p = (rr * ss - w) / a[(um + 1) * n + um] + a[um * n + (um + 1)];
                q = a[(um + 1) * n + (um + 1)] - zz - rr - ss;
                r = a[(um + 2) * n + (um + 1)];
                let sc = p.abs() + q.abs() + r.abs();
                p /= sc;
                q /= sc;
                r /= sc;
                if m == l {
                    break;
                }
                let u = a[um * n + (um - 1)].abs() * (q.abs() + r.abs());
                let v = p.abs() * (a[(um - 1) * n + (um - 1)].abs() + zz.abs() + a[(um + 1) * n + (um + 1)].abs());
                if u + v == v {
                    break;
                }
                m -= 1;
            }
            if m < l {
                m = l;
            }

            let mut i: i64 = m + 2;
            while i <= nn {
                let ui = ux(i);
                a[ui * n + (ui - 2)] = 0.0;
                if i != m + 2 {
                    a[ui * n + (ui - 3)] = 0.0;
                }
                i += 1;
            }

            let mut k: i64 = m;
            while k <= nn - 1 {
                let uk = ux(k);
                if k != m {
                    p = a[uk * n + (uk - 1)];
                    q = a[(uk + 1) * n + (uk - 1)];
                    r = if k != nn - 1 { a[(uk + 2) * n + (uk - 1)] } else { 0.0 };
                    x = p.abs() + q.abs() + r.abs();
                    if x != 0.0 {
                        p /= x;
                        q /= x;
                        r /= x;
                    }
                }
                if x == 0.0 && k != m {
                    k += 1;
                    continue;
                }
                let mut s = (p * p + q * q + r * r).sqrt();
                if p < 0.0 {
                    s = -s;
                }
                if s == 0.0 {
                    k += 1;
                    continue;
                }
                if k == m {
                    if l != m {
                        a[uk * n + (uk - 1)] = -a[uk * n + (uk - 1)];
                    }
                } else {
                    a[uk * n + (uk - 1)] = -s * x;
                }
                p += s;
                let px = p / s;
                let py = q / s;
                let pz = r / s;
                q /= p;
                r /= p;

                // accumulating, the row update runs to the end of the matrix: the Schur form's upper right is the answer too
                let jhi = if accumulate { n - 1 } else { ux(nn) };
                for j in uk..=jhi {
                    let mut pp = a[uk * n + j] + q * a[(uk + 1) * n + j];
                    if k != nn - 1 {
                        pp += r * a[(uk + 2) * n + j];
                        a[(uk + 2) * n + j] -= pp * pz;
                    }
                    a[(uk + 1) * n + j] -= pp * py;
                    a[uk * n + j] -= pp * px;
                }
                let mmin = if accumulate {
                    if uk + 3 < n { uk + 3 } else { n - 1 }
                } else if nn < sx(uk + 3) {
                    ux(nn)
                } else {
                    uk + 3
                };
                let ilo = if accumulate { 0 } else { ux(l) };
                for i in ilo..=mmin {
                    let mut pp = px * a[i * n + uk] + py * a[i * n + (uk + 1)];
                    if k != nn - 1 {
                        pp += pz * a[i * n + (uk + 2)];
                        a[i * n + (uk + 2)] -= pp * r;
                    }
                    a[i * n + (uk + 1)] -= pp * q;
                    a[i * n + uk] -= pp;
                }
                if let Some(zv) = z_opt.as_deref_mut() {
                    for i in 0..n {
                        let mut pp = px * zv[i * n + uk] + py * zv[i * n + (uk + 1)];
                        if k != nn - 1 {
                            pp += pz * zv[i * n + (uk + 2)];
                            zv[i * n + (uk + 2)] -= pp * r;
                        }
                        zv[i * n + (uk + 1)] -= pp * q;
                        zv[i * n + uk] -= pp;
                    }
                }
                k += 1;
            }
        }
    }
    Ok(())
}

/// EISPACK's hqr2 tail: the eigenvectors of the quasi-triangular Schur form, multiplied into the transformation.
fn back_substitute(a: &mut [f64], n: usize, w: &[Complex], z: &mut [f64]) {
    let mut anorm = 0.0;
    for i in 0..n {
        for j in i..n {
            anorm += a[i * n + j].abs();
        }
    }
    if anorm == 0.0 {
        return;
    }
    let eps = f64::EPSILON;

    let mut nn: i64 = sx(n) - 1;
    while nn >= 0 {
        let un = ux(nn);
        let p = w[un].re;
        let q = w[un].im;

        if q == 0.0 {
            // a real eigenvalue
            let mut m = un;
            a[un * n + un] = 1.0;
            if nn != 0 {
                let mut i: i64 = nn - 1;
                while i >= 0 {
                    let ui = ux(i);
                    let wv = a[ui * n + ui] - p;
                    let mut r = 0.0;
                    for j in m..=un {
                        r += a[ui * n + j] * a[j * n + un];
                    }
                    if w[ui].im < 0.0 {
                        // the second row of a 2x2 block: handled with its partner
                        i -= 1;
                        continue;
                    }
                    m = ui;
                    if w[ui].im == 0.0 {
                        let mut tv = wv;
                        if tv == 0.0 {
                            tv = eps * anorm;
                        }
                        a[ui * n + un] = -r / tv;
                    } else {
                        // the first row of a 2x2 block, with a real eigenvalue to the right: a 2x2 solve
                        let x = a[ui * n + (ui + 1)];
                        let y = a[(ui + 1) * n + ui];
                        let mut r2 = 0.0;
                        for j in m..=un {
                            r2 += a[(ui + 1) * n + j] * a[j * n + un];
                        }
                        let qq = (w[ui].re - p) * (w[ui].re - p) + w[ui].im * w[ui].im;
                        let tv = (x * r2 - (a[(ui + 1) * n + (ui + 1)] - p) * r) / qq;
                        a[ui * n + un] = tv;
                        if x.abs() > (a[(ui + 1) * n + (ui + 1)] - p).abs() {
                            a[(ui + 1) * n + un] = (-r - wv * tv) / x;
                        } else {
                            a[(ui + 1) * n + un] = (-r2 - y * tv) / (a[(ui + 1) * n + (ui + 1)] - p);
                        }
                        i -= 1;
                    }
                    let tt = a[ui * n + un].abs();
                    if eps * tt * tt > 1.0 {
                        for jj in ui..=un {
                            a[jj * n + un] /= tt;
                        }
                    }
                    i -= 1;
                }
            }
        } else if q < 0.0 {
            // a complex pair: columns nn-1 and nn hold Re and Im
            let un1 = un - 1;
            let mut m = un1;
            if a[un * n + un1].abs() > a[un1 * n + un].abs() {
                a[un1 * n + un1] = q / a[un * n + un1];
                a[un1 * n + un] = -(a[un * n + un] - p) / a[un * n + un1];
            } else {
                let c = Complex::div(Complex::new(0.0, -a[un1 * n + un]), Complex::new(a[un1 * n + un1] - p, q));
                a[un1 * n + un1] = c.re;
                a[un1 * n + un] = c.im;
            }
            a[un * n + un1] = 0.0;
            a[un * n + un] = 1.0;

            if nn >= 2 {
                let mut i: i64 = nn - 2;
                while i >= 0 {
                    let ui = ux(i);
                    let mut ra = 0.0;
                    let mut sa = 0.0;
                    for j in m..=un {
                        ra += a[ui * n + j] * a[j * n + un1];
                        sa += a[ui * n + j] * a[j * n + un];
                    }
                    let wv = a[ui * n + ui] - p;
                    if w[ui].im < 0.0 {
                        i -= 1;
                        continue;
                    }
                    m = ui;
                    if w[ui].im == 0.0 {
                        let c = Complex::div(Complex::new(-ra, -sa), Complex::new(wv, q));
                        a[ui * n + un1] = c.re;
                        a[ui * n + un] = c.im;
                    } else {
                        let x = a[ui * n + (ui + 1)];
                        let y = a[(ui + 1) * n + ui];
                        let mut vr = (w[ui].re - p) * (w[ui].re - p) + w[ui].im * w[ui].im - q * q;
                        let vi = 2.0 * q * (w[ui].re - p);
                        if vr == 0.0 && vi == 0.0 {
                            vr = eps
                                * anorm
                                * (wv.abs() + q.abs() + x.abs() + y.abs() + (a[(ui + 1) * n + (ui + 1)] - p).abs());
                        }
                        let mut ra2 = 0.0;
                        let mut sa2 = 0.0;
                        for j in m..=un {
                            ra2 += a[(ui + 1) * n + j] * a[j * n + un1];
                            sa2 += a[(ui + 1) * n + j] * a[j * n + un];
                        }
                        let c = Complex::div(
                            Complex::new(
                                x * ra2 - (a[(ui + 1) * n + (ui + 1)] - p) * ra + q * sa,
                                x * sa2 - (a[(ui + 1) * n + (ui + 1)] - p) * sa - q * ra,
                            ),
                            Complex::new(vr, vi),
                        );
                        a[ui * n + un1] = c.re;
                        a[ui * n + un] = c.im;
                        if x.abs() > (a[(ui + 1) * n + (ui + 1)] - p).abs() + q.abs() {
                            a[(ui + 1) * n + un1] = (-ra - wv * a[ui * n + un1] + q * a[ui * n + un]) / x;
                            a[(ui + 1) * n + un] = (-sa - wv * a[ui * n + un] - q * a[ui * n + un1]) / x;
                        } else {
                            let c2 = Complex::div(
                                Complex::new(-ra - y * a[ui * n + un1], -sa - y * a[ui * n + un]),
                                Complex::new(a[(ui + 1) * n + (ui + 1)] - p, q),
                            );
                            a[(ui + 1) * n + un1] = c2.re;
                            a[(ui + 1) * n + un] = c2.im;
                        }
                        i -= 1;
                    }
                    let tt = a[ui * n + un1].abs().max(a[ui * n + un].abs());
                    if eps * tt * tt > 1.0 {
                        for jj in ui..=un {
                            a[jj * n + un1] /= tt;
                            a[jj * n + un] /= tt;
                        }
                    }
                    i -= 1;
                }
            }
        }
        nn -= 1;
    }

    // multiply the Schur-form eigenvectors into the accumulated transformation
    let mut j: i64 = sx(n) - 1;
    while j >= 0 {
        let uj = ux(j);
        for i in 0..n {
            let mut sum = 0.0;
            for k in 0..=uj {
                sum += z[i * n + k] * a[k * n + uj];
            }
            z[i * n + uj] = sum;
        }
        j -= 1;
    }
}

/// eigen_general.zig's `eigensystem`: n eigenvalues and n x n eigenvectors (column j for value j), each column of unit
/// length with its largest component real and positive. `a` is consumed.
pub fn eigensystem(a: &mut [f64], n: usize, values: &mut [Complex], vectors: &mut [Complex]) -> Result<(), DidNotConverge> {
    if n == 0 {
        return Ok(());
    }
    if n == 1 {
        values[0] = Complex::real(a[0]);
        vectors[0] = Complex::real(1.0);
        return Ok(());
    }
    let mut scale = vec![0.0; n];
    let mut perm = vec![0usize; n];
    let mut z = vec![0.0; n * n];
    balance(a, n, &mut scale);
    to_hessenberg(a, n, &mut perm);
    hessenberg_transform(a, n, &perm, &mut z);
    clear_below_hessenberg(a, n);

    hqr_shared(a, n, values, Some(&mut z))?;
    back_substitute(a, n, values, &mut z);
    balance_back(&mut z, n, &scale);

    let mut j = 0;
    while j < n {
        if values[j].im == 0.0 {
            for i in 0..n {
                vectors[i * n + j] = Complex::real(z[i * n + j]);
            }
        } else if j + 1 < n {
            for i in 0..n {
                let re = z[i * n + j];
                let im = z[i * n + (j + 1)];
                vectors[i * n + j] = Complex::new(re, im);
                vectors[i * n + (j + 1)] = Complex::new(re, -im);
            }
            j += 1;
        }
        j += 1;
    }
    normalize_columns(vectors, n);
    Ok(())
}

fn normalize_columns(v: &mut [Complex], n: usize) {
    for j in 0..n {
        let mut norm = 0.0;
        let mut big = 0;
        let mut bigmag = -1.0;
        for i in 0..n {
            let m = Complex::abs_squared(v[i * n + j]);
            norm += m;
            if m > bigmag {
                bigmag = m;
                big = i;
            }
        }
        norm = f64::sqrt(norm);
        if norm == 0.0 {
            continue;
        }
        let p = v[big * n + j];
        let pm = Complex::abs(p);
        let phase = if pm == 0.0 { Complex::real(1.0) } else { Complex::new(p.re / pm, -p.im / pm) };
        for i in 0..n {
            let scaled = Complex::mul(v[i * n + j], phase);
            v[i * n + j] = Complex::new(scaled.re / norm, scaled.im / norm);
        }
    }
}

/// eigen_general.zig's `independentCount`: the rank of the eigenvector matrix by Gram-Schmidt, a column counting when
/// its remainder is longer than 1e-8.
pub fn independent_count(v: &[Complex], n: usize) -> usize {
    let mut work = v.to_vec();
    let mut rank = 0;
    for j in 0..n {
        for k in 0..rank {
            let mut dot = Complex::real(0.0);
            for i in 0..n {
                dot = Complex::add(dot, Complex::mul(Complex::conj(work[i * n + k]), work[i * n + j]));
            }
            for i in 0..n {
                work[i * n + j] = Complex::sub(work[i * n + j], Complex::mul(dot, work[i * n + k]));
            }
        }
        let mut norm = 0.0;
        for ix in 0..n {
            norm += Complex::abs_squared(work[ix * n + j]);
        }
        norm = f64::sqrt(norm);
        if norm > 1e-8 {
            for ix in 0..n {
                work[ix * n + rank] = Complex::new(work[ix * n + j].re / norm, work[ix * n + j].im / norm);
            }
            rank += 1;
        }
    }
    rank
}

// ---- poly.zig ------------------------------------------------------------------------------------------------------

/// The coefficients after the leading zeros (highest degree first).
fn effective(coeffs: &[f64]) -> &[f64] {
    let i = coeffs.iter().position(|&c| c != 0.0).unwrap_or(coeffs.len());
    &coeffs[i..]
}

/// poly.zig's `degreeOf`: the degree once the leading zeros are gone; 0 for a constant or nothing.
pub fn degree_of(coeffs: &[f64]) -> usize {
    effective(coeffs).len().saturating_sub(1)
}

/// poly.zig's `companion`: the monic companion matrix, row-major n x n, n the degree; None for a constant.
pub fn companion(coeffs: &[f64]) -> Option<Vec<f64>> {
    let c = effective(coeffs);
    if c.len() < 2 {
        return None;
    }
    let n = c.len() - 1;
    let lead = c[0];
    let mut out = vec![0.0; n * n];
    for j in 0..n {
        out[j] = -c[j + 1] / lead;
    }
    for i in 1..n {
        out[i * n + (i - 1)] = 1.0;
    }
    Some(out)
}

/// poly.zig's `roots`: the eigenvalues of the companion matrix; none for a constant.
pub fn roots(coeffs: &[f64]) -> Result<Vec<Complex>, DidNotConverge> {
    let Some(mut m) = companion(coeffs) else { return Ok(Vec::new()) };
    let n = degree_of(coeffs);
    let mut out = vec![Complex::real(0.0); n];
    eigenvalues(&mut m, n, &mut out)?;
    Ok(out)
}

// ---- fft.zig -------------------------------------------------------------------------------------------------------

fn is_power_of_two(n: usize) -> bool {
    n != 0 && n & (n - 1) == 0
}

fn next_power_of_two(n: usize) -> usize {
    let mut m: usize = 1;
    while m < n {
        m <<= 1;
    }
    m
}

/// In-place forward radix-2 Cooley-Tukey; the twiddles recomputed with cos and sin at every k.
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
        let base = -2.0 * std::f64::consts::PI / f64_of(span);
        let mut start = 0;
        while start < n {
            for k in 0..half {
                let ang = base * f64_of(k);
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

/// In-place forward DFT of any length by Bluestein's chirp-z convolution.
fn bluestein_forward(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    if n < 2 {
        return;
    }
    let m = next_power_of_two(2 * n - 1);
    let mut ar = vec![0.0; m];
    let mut ai = vec![0.0; m];
    let mut br = vec![0.0; m];
    let mut bi = vec![0.0; m];
    let nf = f64_of(n);
    for j in 0..n {
        let q = (j * j) % (2 * n);
        let ang = std::f64::consts::PI * f64_of(q) / nf;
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
    for v in ai.iter_mut() {
        *v = -*v;
    }
    radix2_forward(&mut ar, &mut ai);
    let invm = 1.0 / f64_of(m);
    for t in 0..m {
        ar[t] *= invm;
        ai[t] = -ai[t] * invm;
    }
    for k in 0..n {
        let q = (k * k) % (2 * n);
        let ang = std::f64::consts::PI * f64_of(q) / nf;
        let cr = zmath::cos(ang);
        let ci = zmath::sin(ang);
        re[k] = ar[k] * cr + ai[k] * ci;
        im[k] = ai[k] * cr - ar[k] * ci;
    }
}

/// fft.zig's `transform`: in place, any length, forward (no scaling) or inverse (divided by n).
pub fn transform(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    if n != im.len() || n < 2 {
        return;
    }
    if inverse {
        for v in im.iter_mut() {
            *v = -*v;
        }
    }
    if is_power_of_two(n) {
        radix2_forward(re, im);
    } else {
        bluestein_forward(re, im);
    }
    if inverse {
        let inv = 1.0 / f64_of(n);
        for i in 0..n {
            re[i] *= inv;
            im[i] = -im[i] * inv;
        }
    }
}

/// fft.zig's `convolveReal`: the linear convolution of two real sequences, a.len() + b.len() - 1 values.
pub fn convolve_linear(a: &[f64], b: &[f64]) -> Vec<f64> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let need = a.len() + b.len() - 1;
    let m = next_power_of_two(need);
    let mut ar = vec![0.0; m];
    let mut ai = vec![0.0; m];
    let mut br = vec![0.0; m];
    let mut bi = vec![0.0; m];
    ar[..a.len()].copy_from_slice(a);
    br[..b.len()].copy_from_slice(b);
    radix2_forward(&mut ar, &mut ai);
    radix2_forward(&mut br, &mut bi);
    for t in 0..m {
        let pr = ar[t] * br[t] - ai[t] * bi[t];
        let pi = ar[t] * bi[t] + ai[t] * br[t];
        ar[t] = pr;
        ai[t] = -pi;
    }
    radix2_forward(&mut ar, &mut ai);
    let invm = 1.0 / f64_of(m);
    (0..need).map(|t| ar[t] * invm).collect()
}

/// fft.zig's `dominantBin`: the bin of most energy in the first half, DC excluded, 0-based; 0 below two samples.
pub fn dominant_bin(re: &mut [f64], im: &mut [f64]) -> usize {
    let n = re.len();
    if n < 2 {
        return 0;
    }
    transform(re, im, false);
    let half = n / 2 + 1;
    let mut best: usize = 1;
    let mut bestv = -1.0;
    for k in 1..half {
        let m = re[k] * re[k] + im[k] * im[k];
        if m > bestv {
            bestv = m;
            best = k;
        }
    }
    best
}

// ---- frame.zig, on the arithmetic of stats.zig (numeric.rs) ----------------------------------------------------------

/// frame.zig's `describeColumn`: count, mean, median, standard deviation (the sample one), min, max, first and third
/// quartiles -- each as stats.zig's data set answers it. Zeros for no value.
pub fn describe_column(values: &[f64]) -> [f64; 8] {
    if values.is_empty() {
        return [0.0; 8];
    }
    let mut sorted = values.to_vec();
    numeric::sort_asc(&mut sorted);
    let mean = numeric::mean(values);
    [
        f64_of(values.len()),
        mean,
        numeric::percentile(&sorted, 50.0),
        numeric::variance_about(values, numeric::mean(values), VarianceKind::Sample).sqrt(),
        sorted[0],
        sorted[sorted.len() - 1],
        numeric::percentile(&sorted, 25.0),
        numeric::percentile(&sorted, 75.0),
    ]
}

/// stats.zig's `stz_stats_correlation` over two columns: Pearson's r over the shorter length; 0 below two values or
/// for a column with no spread.
fn correlation(x: &[f64], y: &[f64]) -> f64 {
    let n = x.len().min(y.len());
    if n < 2 {
        return 0.0;
    }
    let (x, y) = (&x[..n], &y[..n]);
    let ma = numeric::mean(x);
    let mb = numeric::mean(y);
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let da = x[i] - ma;
        let db = y[i] - mb;
        cov += da * db;
        va += da * da;
        vb += db * db;
    }
    let denom = (va * vb).sqrt();
    if denom == 0.0 {
        return 0.0;
    }
    cov / denom
}

/// The columns of a row-major nrows x ncols matrix.
fn columns(data: &[f64], nrows: usize, ncols: usize) -> Vec<Vec<f64>> {
    (0..ncols).map(|c| (0..nrows).map(|r| data[r * ncols + c]).collect()).collect()
}

/// frame.zig's `correlationMatrix`: 1 on the diagonal and symmetric by construction.
pub fn correlation_matrix(data: &[f64], nrows: usize, ncols: usize) -> Vec<f64> {
    let cols = columns(data, nrows, ncols);
    let mut out = vec![0.0; ncols * ncols];
    for i in 0..ncols {
        out[i * ncols + i] = 1.0;
        for j in i + 1..ncols {
            let r = correlation(&cols[i], &cols[j]);
            out[i * ncols + j] = r;
            out[j * ncols + i] = r;
        }
    }
    out
}

/// frame.zig's `regression`: slope, intercept and r squared of y on x over the shorter length (stats.zig's
/// `stz_stats_regression` and the squared correlation); None below two points or for an x with no spread.
pub fn regression(x: &[f64], y: &[f64]) -> Option<[f64; 3]> {
    let n = x.len().min(y.len());
    if n < 2 {
        return None;
    }
    let (x, y) = (&x[..n], &y[..n]);
    let ma = numeric::mean(x);
    let mb = numeric::mean(y);
    let (mut ss_xy, mut ss_xx) = (0.0, 0.0);
    for i in 0..n {
        let da = x[i] - ma;
        ss_xy += da * (y[i] - mb);
        ss_xx += da * da;
    }
    if ss_xx == 0.0 {
        return None;
    }
    let slope = ss_xy / ss_xx;
    let intercept = mb - slope * ma;
    let r = correlation(x, y);
    Some([slope, intercept, r * r])
}

// ---- linalg.zig's SVD and pca.zig ----------------------------------------------------------------------------------

/// linalg.zig's `Svd`: values (descending), U (m x n row-major) and V (n x n row-major), as `svd` leaves them.
struct Svd {
    values: Vec<f64>,
    u: Vec<f64>,
    v: Vec<f64>,
    converged: bool,
}

const SVD_SWEEPS: usize = 60;

/// linalg.zig's `svd`: the thin SVD of an m x n matrix, m >= n, by one-sided Jacobi rotations.
fn svd(data: &[f64], m: usize, n: usize) -> Svd {
    let mut u = data[..m * n].to_vec();
    let mut v = vec![0.0; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    let mut values = vec![0.0; n];
    let mut converged = false;
    for _sweep in 0..SVD_SWEEPS {
        let mut off: f64 = 0.0;
        for p in 0..n {
            for q in p + 1..n {
                let (mut alpha, mut beta, mut gamma) = (0.0, 0.0, 0.0);
                for i in 0..m {
                    let up = u[i * n + p];
                    let uq = u[i * n + q];
                    alpha += up * up;
                    beta += uq * uq;
                    gamma += up * uq;
                }
                let scale = (alpha * beta).sqrt();
                if scale == 0.0 {
                    continue;
                }
                let rel = gamma.abs() / scale;
                off = off.max(rel);
                if rel <= 1e-15 {
                    continue;
                }
                let zeta = (beta - alpha) / (2.0 * gamma);
                let sgn = if zeta >= 0.0 { 1.0 } else { -1.0 };
                let t = sgn / (zeta.abs() + (1.0 + zeta * zeta).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;
                for i in 0..m {
                    let up = u[i * n + p];
                    let uq = u[i * n + q];
                    u[i * n + p] = c * up - s * uq;
                    u[i * n + q] = s * up + c * uq;
                }
                for i in 0..n {
                    let vp = v[i * n + p];
                    let vq = v[i * n + q];
                    v[i * n + p] = c * vp - s * vq;
                    v[i * n + q] = s * vp + c * vq;
                }
            }
        }
        if off <= 1e-15 {
            converged = true;
            break;
        }
    }
    for j in 0..n {
        let mut norm = 0.0;
        for i in 0..m {
            norm = zig_hypot(norm, u[i * n + j]);
        }
        values[j] = norm;
        if norm > 0.0 {
            for i in 0..m {
                u[i * n + j] /= norm;
            }
        }
    }
    for i in 0..n {
        let mut best = i;
        for j in i + 1..n {
            if values[j] > values[best] {
                best = j;
            }
        }
        if best != i {
            values.swap(i, best);
            for k in 0..m {
                u.swap(k * n + i, k * n + best);
            }
            for k in 0..n {
                v.swap(k * n + i, k * n + best);
            }
        }
    }
    Svd { values, u, v, converged }
}

/// linalg.zig's `svdAnyShape`: a wide matrix is decomposed through its transpose, the factors swapped back (U is then
/// m x m and V n x m).
fn svd_any_shape(data: &[f64], m: usize, n: usize) -> Svd {
    if m >= n {
        return svd(data, m, n);
    }
    let mut bt = vec![0.0; m * n];
    for i in 0..m {
        for j in 0..n {
            bt[j * m + i] = data[i * n + j];
        }
    }
    let d = svd(&bt, n, m);
    Svd { values: d.values, u: d.v, v: d.u, converged: d.converged }
}

/// pca.zig's fitted model, in the order the bridge answers it.
pub struct PcaModel {
    pub k: usize,
    pub total_variance: f64,
    pub means: Vec<f64>,
    pub scales: Vec<f64>,
    pub loadings: Vec<f64>,
    pub values: Vec<f64>,
    pub variance: Vec<f64>,
    pub scores: Vec<f64>,
}

/// pca.zig's `fit` on n samples of p features (row-major): centered, scaled by the standard deviation under the same
/// convention when `standardize`, decomposed by the SVD, each component's sign fixed by its largest loading. None where
/// Zig answers an error: no feature, fewer than two samples, or an SVD that did not converge.
pub fn pca_fit_model(x: &[f64], n: usize, p: usize, standardize: bool, kind: VarianceKind) -> Option<PcaModel> {
    if p == 0 || n < 2 {
        return None;
    }
    let div = numeric::variance_divisor(n, kind);
    if div == 0.0 {
        return None;
    }
    let mut means = vec![0.0; p];
    for i in 0..n {
        for j in 0..p {
            means[j] += x[i * p + j];
        }
    }
    for m in means.iter_mut() {
        *m /= f64_of(n);
    }
    let mut scales = vec![1.0; p];
    if standardize {
        for j in 0..p {
            let mut ss = 0.0;
            for i in 0..n {
                let d = x[i * p + j] - means[j];
                ss += d * d;
            }
            let sd = (ss / div).sqrt();
            // a constant column has no spread to normalise: it is left alone
            scales[j] = if sd > 0.0 { sd } else { 1.0 };
        }
    }
    let mut prepared = vec![0.0; n * p];
    for i in 0..n {
        for j in 0..p {
            prepared[i * p + j] = (x[i * p + j] - means[j]) / scales[j];
        }
    }
    let mut total = 0.0;
    for j in 0..p {
        let mut ss = 0.0;
        for i in 0..n {
            let v = prepared[i * p + j];
            ss += v * v;
        }
        total += ss / div;
    }
    let d = svd_any_shape(&prepared, n, p);
    if !d.converged {
        return None;
    }
    let k = n.min(p);
    let mut loadings = d.v[..p * k].to_vec();
    let values = d.values[..k].to_vec();
    let variance: Vec<f64> = (0..k).map(|j| (d.values[j] * d.values[j]) / div).collect();
    let mut scores = vec![0.0; n * k];
    for i in 0..n {
        for j in 0..k {
            scores[i * k + j] = d.u[i * k + j] * d.values[j];
        }
    }
    // a direction has no preferred sign: the largest loading of each component is made positive
    for j in 0..k {
        let mut big = 0.0;
        for i in 0..p {
            if loadings[i * k + j].abs() > f64::abs(big) {
                big = loadings[i * k + j];
            }
        }
        if big < 0.0 {
            for i in 0..p {
                loadings[i * k + j] = -loadings[i * k + j];
            }
            for i in 0..n {
                scores[i * k + j] = -scores[i * k + j];
            }
        }
    }
    Some(PcaModel { k, total_variance: total, means, scales, loadings, values, variance, scores })
}

/// pca.zig's `transform`, stateless as the bridge calls it: m rows of p features into m x k scores.
pub fn pca_project(rows: &[f64], m: usize, p: usize, k: usize, means: &[f64], scales: &[f64], loadings: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; m * k];
    for i in 0..m {
        for j in 0..k {
            let mut acc = 0.0;
            for t in 0..p {
                let v = (rows[i * p + t] - means[t]) / scales[t];
                acc += v * loadings[t * k + j];
            }
            out[i * k + j] = acc;
        }
    }
    out
}

/// ring_PcaInverse's loop: m x k scores back to m rows of p features, the scale and the mean put back.
pub fn pca_unproject(sc: &[f64], m: usize, p: usize, k: usize, means: &[f64], scales: &[f64], load: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; m * p];
    for i in 0..m {
        for t in 0..p {
            let mut acc = 0.0;
            for j in 0..k {
                acc += sc[i * k + j] * load[t * k + j];
            }
            out[i * p + t] = acc * scales[t] + means[t];
        }
    }
    out
}

// ---- reading the arguments ------------------------------------------------------------------------------------------

fn zero() -> Reply {
    Reply::Value(Answer::Int(0))
}

fn empty_text() -> Reply {
    Reply::Value(Answer::Text(Vec::new()))
}

/// A product of counts, as Zig multiplies them: past usize, the Zig stops the host; here the call is refused.
fn times(a: &Args, x: usize, y: usize) -> Result<usize, Refusal> {
    x.checked_mul(y).ok_or_else(|| a.refuse(format!("{x} times {y} passes the largest size of this machine")))
}

/// Option `i` (0-based) of the options list, argument `k`, as Zig's `@intFromFloat` into a u32 field: a whole number
/// from 0 to 4294967295; anything else is refused (Zig cuts a fraction and stops the host on the rest).
fn opt_u32(a: &Args, k: usize, o: &[f64], i: usize) -> Result<u32, Refusal> {
    let v = o[i];
    stz_seam::exact_u64(v).and_then(|x| u32::try_from(x).ok()).ok_or_else(|| {
        a.refuse(format!(
            "argument {k}, option {}, is {}: a whole number from 0 to 4294967295 is wanted",
            i + 1,
            numeric::zig_decimal(v)
        ))
    })
}

/// A character option: as `opt_u32`, and a surrogate half (U+D800 to U+DFFF) is refused -- no text can hold one, and
/// Zig's renderers then write a byte of memory they never set.
fn opt_char(a: &Args, k: usize, o: &[f64], i: usize) -> Result<u32, Refusal> {
    let c = opt_u32(a, k, o, i)?;
    if (0xD800..=0xDFFF).contains(&c) {
        return Err(a.refuse(format!("argument {k}, option {}, is {c}: a surrogate half is no character", i + 1)));
    }
    Ok(c)
}

/// A switch of the options list: Zig's `o[i] != 0`.
fn opt_flag(o: &[f64], i: usize) -> u8 {
    if o[i] != 0.0 { 1 } else { 0 }
}

/// A renderer's answer: the text; the empty text for Zig's own errors (out of memory, a bad shape), as the bridges
/// answer them; a refusal where the Zig renderer stops the host.
fn plot_reply(a: &Args, r: Result<Vec<u8>, plot::PlotError>) -> Result<Reply, Refusal> {
    match r {
        Ok(t) => Ok(Reply::Value(Answer::Text(t))),
        Err(plot::PlotError::OutOfMemory | plot::PlotError::BadShape) => Ok(empty_text()),
        Err(e) => Err(a.refuse(format!("the plot cannot be drawn: {e}"))),
    }
}

/// [re, im, re, im, ...] of complex numbers.
fn pairs(v: &[Complex]) -> Vec<f64> {
    v.iter().flat_map(|z| [z.re, z.im]).collect()
}

// ---- the natives ----------------------------------------------------------------------------------------------------

/// eigengeneral(matrix, n): the n eigenvalues as [re, im, ...], a complex pair (+im, -im); 0 for an empty list, n of 0,
/// a list that is not n x n, or an iteration that gave up.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn eigen_general(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineeigengeneral", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(mut flat) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            let n = a.usize(2)?;
            if n == 0 || flat.len() != times(a, n, n)? {
                return Ok(zero());
            }
            let mut w = vec![Complex::real(0.0); n];
            match eigenvalues(&mut flat, n, &mut w) {
                Ok(()) => Ok(Reply::numbers(pairs(&w))),
                Err(DidNotConverge) => Ok(zero()),
            }
        })
    }
}

/// eigensystem(matrix, n): [independent count, n eigenvalues as re, im, then n x n eigenvector entries as re, im, row by
/// row, column j the vector of eigenvalue j]; 0 as eigengeneral answers it.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn eigen_system(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineeigensystem", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(mut flat) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            let n = a.usize(2)?;
            if n == 0 || flat.len() != times(a, n, n)? {
                return Ok(zero());
            }
            let mut w = vec![Complex::real(0.0); n];
            let mut v = vec![Complex::real(0.0); n * n];
            if eigensystem(&mut flat, n, &mut w, &mut v).is_err() {
                return Ok(zero());
            }
            let rank = independent_count(&v, n);
            let mut list = vec![f64_of(rank)];
            list.extend(pairs(&w));
            list.extend(pairs(&v));
            Ok(Reply::numbers(list))
        })
    }
}

/// The FFT readings' shared bridge (fftRead): the real parts, and the imaginary ones when the second list has the same
/// length (zeros otherwise); 0 for an empty first list.
fn fft_read(a: &Args, vals: &[RppVal], which: u8) -> Result<Reply, Refusal> {
    a.expect(2)?;
    let Some(mut re) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
    let n = re.len();
    let mut im = vec![0.0; n];
    if let Some(given) = lists::numbers(a, vals, 2)?
        && given.len() == n
    {
        im = given;
    }
    if which == 3 {
        let bin = dominant_bin(&mut re, &mut im);
        return Ok(Reply::Value(Answer::Int(i64::try_from(bin).map_err(|_| a.refuse(String::from("a bin past i64")))?)));
    }
    transform(&mut re, &mut im, false);
    let out: Vec<f64> = match which {
        0 => re.iter().zip(&im).map(|(r, i)| (r * r + i * i).sqrt()).collect(),
        1 => re.iter().zip(&im).map(|(r, i)| zmath::atan2(*i, *r)).collect(),
        _ => re.iter().zip(&im).map(|(r, i)| r * r + i * i).collect(),
    };
    Ok(Reply::numbers(out))
}

/// fftmagnitudes(re, im): |X_k| per bin.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn fft_magnitudes(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { lists::native("stzenginefftmagnitudes", args, argc, out, |a, vals| fft_read(a, vals, 0)) }
}

/// fftphases(re, im): the phase of each bin, atan2(im, re).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn fft_phases(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { lists::native("stzenginefftphases", args, argc, out, |a, vals| fft_read(a, vals, 1)) }
}

/// fftpower(re, im): |X_k|^2 per bin.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn fft_power(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { lists::native("stzenginefftpower", args, argc, out, |a, vals| fft_read(a, vals, 2)) }
}

/// fftdominantbin(re, im): the 0-based bin of most energy, DC excluded, first half only; 0 below two samples.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn fft_dominant_bin(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { lists::native("stzenginefftdominantbin", args, argc, out, |a, vals| fft_read(a, vals, 3)) }
}

/// fft(re, im, inverse): [re, im, re, im, ...] of the forward transform (no scaling), or the inverse (divided by n) when
/// the third argument is not 0; the imaginary list is used when it has the same length; 0 for an empty first list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn fft(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginefft", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(mut re) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            let n = re.len();
            let mut im = vec![0.0; n];
            if let Some(given) = lists::numbers(a, vals, 2)?
                && given.len() == n
            {
                im = given;
            }
            let inverse = a.f64(3)? != 0.0;
            transform(&mut re, &mut im, inverse);
            Ok(Reply::numbers(re.iter().zip(&im).flat_map(|(r, i)| [*r, *i])))
        })
    }
}

/// convolvereal(a, b): the linear convolution, a.len() + b.len() - 1 values; 0 for an empty list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn convolve_real(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineconvolvereal", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(x) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            let Some(y) = lists::numbers(a, vals, 2)? else { return Ok(zero()) };
            Ok(Reply::numbers(convolve_linear(&x, &y)))
        })
    }
}

/// polyroots(coefficients, highest degree first): the roots as [re, im, ...] (the eigenvalues of the companion matrix);
/// an empty list for a constant; 0 for an empty list or an iteration that gave up.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn poly_roots(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginepolyroots", args, argc, out, |a, vals| {
            a.expect(1)?;
            let Some(c) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            if degree_of(&c) == 0 {
                return Ok(Reply::List(Vec::new()));
            }
            match roots(&c) {
                Ok(r) => Ok(Reply::numbers(pairs(&r))),
                Err(DidNotConverge) => Ok(zero()),
            }
        })
    }
}

/// polycompanion(coefficients): [n, the monic companion matrix row by row, n x n]; 0 for an empty list or a constant.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn poly_companion(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginepolycompanion", args, argc, out, |a, vals| {
            a.expect(1)?;
            let Some(c) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            let deg = degree_of(&c);
            let Some(m) = companion(&c) else { return Ok(zero()) };
            let mut list = vec![f64_of(deg)];
            list.extend(m);
            Ok(Reply::numbers(list))
        })
    }
}

/// pcafit(x, n, cols, standardize, sample): [k, total variance, means (cols), scales (cols), loadings (cols x k), singular
/// values (k), explained variances (k), scores (n x k)]; 0 for an empty list, a size of 0, a list that is not n x cols,
/// fewer than two samples, or an SVD that did not converge.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pca_fit(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginepcafit", args, argc, out, |a, vals| {
            a.expect(5)?;
            let Some(x) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            let n = a.usize(2)?;
            let cols = a.usize(3)?;
            let standardize = a.f64(4)? != 0.0;
            let sample = a.f64(5)? != 0.0;
            if n == 0 || cols == 0 || x.len() != times(a, n, cols)? {
                return Ok(zero());
            }
            let kind = if sample { VarianceKind::Sample } else { VarianceKind::Population };
            let Some(m) = pca_fit_model(&x, n, cols, standardize, kind) else { return Ok(zero()) };
            let mut list = vec![f64_of(m.k), m.total_variance];
            for part in [&m.means, &m.scales, &m.loadings, &m.values, &m.variance, &m.scores] {
                list.extend_from_slice(part);
            }
            Ok(Reply::numbers(list))
        })
    }
}

/// The model a stateless PCA call carries: rows (or scores), m, cols, k, means, scales, loadings; None (the bridge's 0)
/// for an empty list, a size of 0, or lengths that do not fit together. `per_row` is the length of one row of the first
/// list: cols for transform, k for inverse.
#[allow(clippy::type_complexity)]
fn pca_call(a: &Args, vals: &[RppVal], inverse: bool) -> Result<Option<(Vec<f64>, usize, usize, usize, Vec<f64>, Vec<f64>, Vec<f64>)>, Refusal> {
    a.expect(7)?;
    let Some(first) = lists::numbers(a, vals, 1)? else { return Ok(None) };
    let m = a.usize(2)?;
    let cols = a.usize(3)?;
    let k = a.usize(4)?;
    let Some(means) = lists::numbers(a, vals, 5)? else { return Ok(None) };
    let Some(scales) = lists::numbers(a, vals, 6)? else { return Ok(None) };
    let Some(load) = lists::numbers(a, vals, 7)? else { return Ok(None) };
    if m == 0 || cols == 0 || k == 0 {
        return Ok(None);
    }
    let per_row = if inverse { k } else { cols };
    if first.len() != times(a, m, per_row)? || means.len() != cols || scales.len() != cols || load.len() != times(a, cols, k)? {
        return Ok(None);
    }
    Ok(Some((first, m, cols, k, means, scales, load)))
}

/// pcatransform(rows, m, cols, k, means, scales, loadings): the m x k scores of the rows, centered and scaled by the
/// fit's means and scales; 0 when the model and the rows do not fit together.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pca_transform(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginepcatransform", args, argc, out, |a, vals| {
            let Some((rows, m, cols, k, means, scales, load)) = pca_call(a, vals, false)? else { return Ok(zero()) };
            Ok(Reply::numbers(pca_project(&rows, m, cols, k, &means, &scales, &load)))
        })
    }
}

/// pcainverse(scores, m, cols, k, means, scales, loadings): the m rows of cols features back, the transpose of the
/// projection with the scale and the mean put back; 0 when they do not fit together.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pca_inverse(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginepcainverse", args, argc, out, |a, vals| {
            let Some((sc, m, cols, k, means, scales, load)) = pca_call(a, vals, true)? else { return Ok(zero()) };
            Ok(Reply::numbers(pca_unproject(&sc, m, cols, k, &means, &scales, &load)))
        })
    }
}

/// binvalues(values, wanted bins): [bins, edges (bins + 1), counts (bins)]; Sturges' rule (floored at 5) for 0 wanted;
/// the last bin holds the maximum; a sample with no spread gets one unit-wide first bin. 0 for an empty list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn bin_values(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginebinvalues", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(v) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            let want = a.usize(2)?;
            let nb = plot::bin_count_for(v.len(), want).map_err(|e| a.refuse(format!("{e}")))?;
            let edges_len = nb.checked_add(1).ok_or_else(|| a.refuse(format!("{nb} bins and one more edge pass the largest size")))?;
            let mut edges: Vec<f64> = Vec::new();
            let mut counts: Vec<u32> = Vec::new();
            // the room as Zig asks its allocator for it: a failure answers 0
            if edges.try_reserve_exact(edges_len).is_err() || counts.try_reserve_exact(nb).is_err() {
                return Ok(zero());
            }
            edges.resize(edges_len, 0.0);
            counts.resize(nb, 0);
            let got = match plot::bin_values(&v, want, &mut edges, &mut counts) {
                Ok(g) => g,
                Err(plot::PlotError::OutOfMemory | plot::PlotError::BadShape) => return Ok(zero()),
                Err(e) => return Err(a.refuse(format!("the values cannot be binned: {e}"))),
            };
            let mut list = vec![f64_of(got)];
            list.extend_from_slice(&edges[..=got]);
            list.extend(counts[..got].iter().map(|&c| f64::from(c)));
            Ok(Reply::numbers(list))
        })
    }
}

/// plotbar(values, labels, options): the vertical bar plot as a text; the empty text for an empty list. The options, in
/// plot.BarOptions' order: height, bar width, inter space, axis width, axis padding, label width, then the switches
/// h axis, v axis, labels, axis labels, values, percent, average, then the characters bar, top, h axis, v axis
/// (codepoints; 0 keeps the default). A short list keeps the defaults it does not reach.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn plot_bar(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineplotbar", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(v) = lists::numbers(a, vals, 1)? else { return Ok(empty_text()) };
            let lab = a.bytes(2)?;
            let mut o_ = plot::BarOptions::default();
            if let Some(o) = lists::numbers(a, vals, 3)? {
                let n = o.len();
                if n > 0 { o_.height = opt_u32(a, 3, &o, 0)?; }
                if n > 1 { o_.bar_width = opt_u32(a, 3, &o, 1)?; }
                if n > 2 { o_.inter_space = opt_u32(a, 3, &o, 2)?; }
                if n > 3 { o_.v_axis_width = opt_u32(a, 3, &o, 3)?; }
                if n > 4 { o_.axis_padding = opt_u32(a, 3, &o, 4)?; }
                if n > 5 { o_.max_label_width = opt_u32(a, 3, &o, 5)?; }
                if n > 6 { o_.show_h_axis = opt_flag(&o, 6); }
                if n > 7 { o_.show_v_axis = opt_flag(&o, 7); }
                if n > 8 { o_.show_labels = opt_flag(&o, 8); }
                if n > 9 { o_.show_axis_labels = opt_flag(&o, 9); }
                if n > 10 { o_.show_values = opt_flag(&o, 10); }
                if n > 11 { o_.show_percent = opt_flag(&o, 11); }
                if n > 12 { o_.show_average = opt_flag(&o, 12); }
                if n > 13 { o_.bar_char = opt_char(a, 3, &o, 13)?; }
                if n > 14 { o_.top_char = opt_char(a, 3, &o, 14)?; }
                if n > 15 { o_.h_axis_char = opt_char(a, 3, &o, 15)?; }
                if n > 16 { o_.v_axis_char = opt_char(a, 3, &o, 16)?; }
            }
            plot_reply(a, plot::render_bar(&v, lab, o_))
        })
    }
}

/// plothbar(values, labels, options): the horizontal bar plot. Options: width, bar height, max height, label width,
/// inter space, axis padding, then the switches h axis, v axis, labels, axis labels, values, percent, then the
/// characters bar, h axis, v axis.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn plot_hbar(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineplothbar", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(v) = lists::numbers(a, vals, 1)? else { return Ok(empty_text()) };
            let lab = a.bytes(2)?;
            let mut o_ = plot::HBarOptions::default();
            if let Some(o) = lists::numbers(a, vals, 3)? {
                let n = o.len();
                if n > 0 { o_.width = opt_u32(a, 3, &o, 0)?; }
                if n > 1 { o_.bar_height = opt_u32(a, 3, &o, 1)?; }
                if n > 2 { o_.max_height = opt_u32(a, 3, &o, 2)?; }
                if n > 3 { o_.max_label_width = opt_u32(a, 3, &o, 3)?; }
                if n > 4 { o_.inter_space = opt_u32(a, 3, &o, 4)?; }
                if n > 5 { o_.axis_padding = opt_u32(a, 3, &o, 5)?; }
                if n > 6 { o_.show_h_axis = opt_flag(&o, 6); }
                if n > 7 { o_.show_v_axis = opt_flag(&o, 7); }
                if n > 8 { o_.show_labels = opt_flag(&o, 8); }
                if n > 9 { o_.show_axis_labels = opt_flag(&o, 9); }
                if n > 10 { o_.show_values = opt_flag(&o, 10); }
                if n > 11 { o_.show_percent = opt_flag(&o, 11); }
                if n > 12 { o_.bar_char = opt_char(a, 3, &o, 12)?; }
                if n > 13 { o_.h_axis_char = opt_char(a, 3, &o, 13)?; }
                if n > 14 { o_.v_axis_char = opt_char(a, 3, &o, 14)?; }
            }
            plot_reply(a, plot::render_hbar(&v, lab, o_))
        })
    }
}

/// plotsurface(values, labels, options): the treemap. Options: width, height, min width, max width, min label width,
/// then the switches borders, labels, values, percent.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn plot_surface(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineplotsurface", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(v) = lists::numbers(a, vals, 1)? else { return Ok(empty_text()) };
            let lab = a.bytes(2)?;
            let mut o_ = plot::SurfaceOptions::default();
            if let Some(o) = lists::numbers(a, vals, 3)? {
                let n = o.len();
                if n > 0 { o_.width = opt_u32(a, 3, &o, 0)?; }
                if n > 1 { o_.height = opt_u32(a, 3, &o, 1)?; }
                if n > 2 { o_.min_width = opt_u32(a, 3, &o, 2)?; }
                if n > 3 { o_.max_width = opt_u32(a, 3, &o, 3)?; }
                if n > 4 { o_.min_label_width = opt_u32(a, 3, &o, 4)?; }
                if n > 5 { o_.show_borders = opt_flag(&o, 5); }
                if n > 6 { o_.show_labels = opt_flag(&o, 6); }
                if n > 7 { o_.show_values = opt_flag(&o, 7); }
                if n > 8 { o_.show_percent = opt_flag(&o, 8); }
            }
            plot_reply(a, plot::render_surface(&v, lab, o_))
        })
    }
}

/// plotscatter(xs, ys, options): the scatter plot. Options: max width, max height, h axis height, right margin, then the
/// switches h axis, v axis, letters, then the point character.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn plot_scatter(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineplotscatter", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(hs) = lists::numbers(a, vals, 1)? else { return Ok(empty_text()) };
            let Some(vs) = lists::numbers(a, vals, 2)? else { return Ok(empty_text()) };
            let mut o_ = plot::ScatterOptions::default();
            if let Some(o) = lists::numbers(a, vals, 3)? {
                let n = o.len();
                if n > 0 { o_.max_width = opt_u32(a, 3, &o, 0)?; }
                if n > 1 { o_.max_height = opt_u32(a, 3, &o, 1)?; }
                if n > 2 { o_.h_axis_height = opt_u32(a, 3, &o, 2)?; }
                if n > 3 { o_.right_margin = opt_u32(a, 3, &o, 3)?; }
                if n > 4 { o_.show_h_axis = opt_flag(&o, 4); }
                if n > 5 { o_.show_v_axis = opt_flag(&o, 5); }
                if n > 6 { o_.show_letters = opt_flag(&o, 6); }
                if n > 7 { o_.point_char = opt_char(a, 3, &o, 7)?; }
            }
            plot_reply(a, plot::render_scatter(&hs, &vs, o_))
        })
    }
}

/// plotmbar(values series by series, series, categories, series names, category names, options, series characters):
/// the grouped bar plot; the empty text for an empty list, 0 series or categories, or fewer values than they need.
/// Options: bar width, height, series space, category space, label width, axis width, axis padding, then the switches
/// h axis, v axis, labels, axis labels, legend.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn plot_mbar(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineplotmbar", args, argc, out, |a, vals| {
            a.expect(7)?;
            let Some(v) = lists::numbers(a, vals, 1)? else { return Ok(empty_text()) };
            let ns = a.usize(2)?;
            let nc = a.usize(3)?;
            if ns == 0 || nc == 0 || v.len() < times(a, ns, nc)? {
                return Ok(empty_text());
            }
            let snames = a.bytes(4)?;
            let cats = a.bytes(5)?;
            let schars = a.bytes(7)?;
            let mut o_ = plot::MBarOptions::default();
            if let Some(o) = lists::numbers(a, vals, 6)? {
                let n = o.len();
                if n > 0 { o_.bar_width = opt_u32(a, 6, &o, 0)?; }
                if n > 1 { o_.height = opt_u32(a, 6, &o, 1)?; }
                if n > 2 { o_.series_space = opt_u32(a, 6, &o, 2)?; }
                if n > 3 { o_.category_space = opt_u32(a, 6, &o, 3)?; }
                if n > 4 { o_.max_label_width = opt_u32(a, 6, &o, 4)?; }
                if n > 5 { o_.v_axis_width = opt_u32(a, 6, &o, 5)?; }
                if n > 6 { o_.axis_padding = opt_u32(a, 6, &o, 6)?; }
                if n > 7 { o_.show_h_axis = opt_flag(&o, 7); }
                if n > 8 { o_.show_v_axis = opt_flag(&o, 8); }
                if n > 9 { o_.show_labels = opt_flag(&o, 9); }
                if n > 10 { o_.show_axis_labels = opt_flag(&o, 10); }
                if n > 11 { o_.show_legend = opt_flag(&o, 11); }
            }
            plot_reply(a, plot::render_mbar(&v, ns, nc, snames, cats, o_, schars))
        })
    }
}

/// plothistogram(counts, edges, options): the histogram; the empty text for an empty list. Each count is a whole number
/// from 0 to 4294967295 (Zig's `@intFromFloat` into a u32). Options: bar width, height, label width, bar inter space,
/// label inter space, axis padding, axis width, then the switches h axis, v axis, labels, frequency, percent, then the
/// characters bar and final bar.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn plot_histogram(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineplothistogram", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(cf) = lists::numbers(a, vals, 1)? else { return Ok(empty_text()) };
            let mut counts = Vec::with_capacity(cf.len());
            for (i, &c) in cf.iter().enumerate() {
                let Some(x) = stz_seam::exact_u64(c).and_then(|x| u32::try_from(x).ok()) else {
                    return Err(a.refuse(format!(
                        "argument 1, item {}, is {}: a count is a whole number from 0 to 4294967295",
                        i + 1,
                        numeric::zig_decimal(c)
                    )));
                };
                counts.push(x);
            }
            let Some(edges) = lists::numbers(a, vals, 2)? else { return Ok(empty_text()) };
            let mut o_ = plot::HistOptions::default();
            if let Some(o) = lists::numbers(a, vals, 3)? {
                let n = o.len();
                if n > 0 { o_.bar_width = opt_u32(a, 3, &o, 0)?; }
                if n > 1 { o_.height = opt_u32(a, 3, &o, 1)?; }
                if n > 2 { o_.max_label_width = opt_u32(a, 3, &o, 2)?; }
                if n > 3 { o_.bar_inter_space = opt_u32(a, 3, &o, 3)?; }
                if n > 4 { o_.label_inter_space = opt_u32(a, 3, &o, 4)?; }
                if n > 5 { o_.axis_padding = opt_u32(a, 3, &o, 5)?; }
                if n > 6 { o_.v_axis_width = opt_u32(a, 3, &o, 6)?; }
                if n > 7 { o_.show_h_axis = opt_flag(&o, 7); }
                if n > 8 { o_.show_v_axis = opt_flag(&o, 8); }
                if n > 9 { o_.show_labels = opt_flag(&o, 9); }
                if n > 10 { o_.show_frequency = opt_flag(&o, 10); }
                if n > 11 { o_.show_percent = opt_flag(&o, 11); }
                if n > 12 { o_.bar_char = opt_char(a, 3, &o, 12)?; }
                if n > 13 { o_.final_bar_char = opt_char(a, 3, &o, 13)?; }
            }
            plot_reply(a, plot::render_histogram(&counts, &edges, o_))
        })
    }
}

/// Refused when one of the values a description sorts is NaN (see the module's divergences).
fn no_nan(a: &Args, v: &[f64]) -> Result<(), Refusal> {
    if v.iter().any(|x| x.is_nan()) {
        return Err(a.refuse(String::from("argument 1 holds NaN, which a column to describe cannot sort")));
    }
    Ok(())
}

/// framedescribe(column): count, mean, median, standard deviation (sample), min, max, q1, q3; 0 for an empty list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn frame_describe(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineframedescribe", args, argc, out, |a, vals| {
            a.expect(1)?;
            let Some(col) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            no_nan(a, &col)?;
            Ok(Reply::numbers(describe_column(&col)))
        })
    }
}

/// The rows x cols values a frame name reads; None (the bridge's 0) for an empty list, a size of 0, or fewer values.
fn frame_data(a: &Args, vals: &[RppVal]) -> Result<Option<(Vec<f64>, usize, usize)>, Refusal> {
    a.expect(3)?;
    let Some(flat) = lists::numbers(a, vals, 1)? else { return Ok(None) };
    let nr = a.usize(2)?;
    let nc = a.usize(3)?;
    if nr == 0 || nc == 0 || flat.len() < times(a, nr, nc)? {
        return Ok(None);
    }
    Ok(Some((flat, nr, nc)))
}

/// framedescribeall(values row by row, rows, cols): the eight numbers of each column in turn, cols x 8.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn frame_describe_all(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineframedescribeall", args, argc, out, |a, vals| {
            let Some((flat, nr, nc)) = frame_data(a, vals)? else { return Ok(zero()) };
            let used = &flat[..nr * nc];
            no_nan(a, used)?;
            let mut list = Vec::with_capacity(nc * 8);
            for col in columns(used, nr, nc) {
                list.extend(describe_column(&col));
            }
            Ok(Reply::numbers(list))
        })
    }
}

/// framecorrmatrix(values row by row, rows, cols): the cols x cols Pearson correlations, 1 on the diagonal, symmetric.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn frame_corr_matrix(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineframecorrmatrix", args, argc, out, |a, vals| {
            let Some((flat, nr, nc)) = frame_data(a, vals)? else { return Ok(zero()) };
            Ok(Reply::numbers(correlation_matrix(&flat[..nr * nc], nr, nc)))
        })
    }
}

/// frameregression(x, y): [slope, intercept, r squared] of y on x over the shorter length; 0 below two points, for an x
/// with no spread, or for an empty list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn frame_regression(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineframeregression", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(x) = lists::numbers(a, vals, 1)? else { return Ok(zero()) };
            let Some(y) = lists::numbers(a, vals, 2)? else { return Ok(zero()) };
            match regression(&x, &y) {
                Some(r) => Ok(Reply::numbers(r)),
                None => Ok(zero()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(m: &[f64], n: usize) -> Vec<f64> {
        let mut a = m.to_vec();
        let mut w = vec![Complex::real(0.0); n];
        eigenvalues(&mut a, n, &mut w).unwrap();
        pairs(&w)
    }

    /// eigen_general.zig's maxResidual: max |A v - lambda v| over the columns, relative to |A|.
    fn residual(m: &[f64], n: usize) -> (f64, usize) {
        let mut a = m.to_vec();
        let mut w = vec![Complex::real(0.0); n];
        let mut v = vec![Complex::real(0.0); n * n];
        eigensystem(&mut a, n, &mut w, &mut v).unwrap();
        let mut anorm: f64 = m.iter().map(|x| x.abs()).sum();
        if anorm == 0.0 {
            anorm = 1.0;
        }
        let mut worst: f64 = 0.0;
        for j in 0..n {
            for i in 0..n {
                let mut acc = Complex::real(0.0);
                for k in 0..n {
                    acc = Complex::add(acc, Complex::mul(Complex::real(m[i * n + k]), v[k * n + j]));
                }
                let d = Complex::abs(Complex::sub(acc, Complex::mul(w[j], v[i * n + j])));
                worst = worst.max(d);
            }
        }
        (worst / anorm, independent_count(&v, n))
    }

    #[test]
    fn eigenvalues_and_systems_as_the_guard_works_them_out() {
        assert_eq!(ev(&[2.0, 0.0, 0.0, 3.0], 2), vec![2.0, 0.0, 3.0, 0.0]);
        assert_eq!(ev(&[0.0, -1.0, 1.0, 0.0], 2), vec![0.0, 1.0, 0.0, -1.0]);
        assert_eq!(ev(&[1.0, 2.0, 3.0, 0.0, 4.0, 5.0, 0.0, 0.0, 6.0], 3), vec![1.0, 0.0, 4.0, 0.0, 6.0, 0.0]);
        assert_eq!(ev(&[1.0, 1.0, 0.0, 1.0], 2), vec![1.0, 0.0, 1.0, 0.0]);
        let mut a = vec![2.0, 0.0, 0.0, 3.0];
        let mut w = vec![Complex::real(0.0); 2];
        let mut v = vec![Complex::real(0.0); 4];
        eigensystem(&mut a, 2, &mut w, &mut v).unwrap();
        assert_eq!(pairs(&w), vec![2.0, 0.0, 3.0, 0.0]);
        assert_eq!(pairs(&v), vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        assert_eq!(independent_count(&v, 2), 2);
        assert_eq!(residual(&[1.0, 1.0, 0.0, 1.0], 2).1, 1);
        assert_eq!(residual(&[2.0, 0.0, 0.0, 2.0], 2).1, 2);
        // the Zig file's own spread of matrices: A v = lambda v
        for (m, n) in [
            (vec![1.0, -2.0, 3.0, 4.0, 5.0, -6.0, 7.0, 8.0, 9.0], 3),
            (vec![4.0, 1.0, 0.0, 1.0, 3.0, 1.0, 0.0, 1.0, 2.0], 3),
            (vec![2.0, 1.0, 1.0, 2.0], 2),
            (vec![0.0, 1.0, -1.0, 0.0], 2),
            (vec![6.0, -11.0, 6.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], 3),
            (vec![1.0, 2.0, 0.0, 0.0, 3.0, 0.0, 2.0, -4.0, 2.0], 3),
            (vec![5.0, 4.0, 3.0, 2.0, 1.0, 0.0, -1.0, -2.0, -3.0], 3),
            (vec![0.001, 1000.0, 0.0, 0.0, 0.002, 0.0, 0.0, 0.0, 3.0], 3),
        ] {
            assert!(residual(&m, n).0 < 1e-10, "{m:?}");
        }
        // larger than 64: balanced and reduced (Zig runs QR on the full matrix there); a lower triangle of 1..=70
        let n = 70;
        let mut big = vec![0.0; n * n];
        for i in 0..n {
            for j in 0..=i {
                big[i * n + j] = if i == j { f64_of(i + 1) } else { 0.5 };
            }
        }
        let mut got: Vec<f64> = ev(&big, n).chunks(2).map(|z| z[0]).collect();
        got.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for (i, g) in got.iter().enumerate() {
            assert!((g - f64_of(i + 1)).abs() < 1e-8, "eigenvalue {i}: {g}");
        }
    }

    #[test]
    fn roots_fft_frame_pca_bins() {
        let r = |c: &[f64]| pairs(&roots(c).unwrap());
        assert_eq!(r(&[1.0, -3.0, 2.0]), vec![2.0, 0.0, 1.0, 0.0]);
        assert_eq!(r(&[0.0, 0.0, 1.0, -3.0]), vec![3.0, 0.0]);
        assert_eq!(r(&[1.0, 0.0, 1.0]), vec![0.0, 1.0, 0.0, -1.0]);
        assert!(r(&[5.0]).is_empty());
        assert_eq!(companion(&[2.0, -6.0, 4.0]).unwrap(), vec![3.0, -2.0, 1.0, 0.0]);

        let (mut re, mut im) = (vec![1.0, 2.0], vec![0.0, 0.0]);
        transform(&mut re, &mut im, false);
        assert_eq!((re.clone(), im.clone()), (vec![3.0, -1.0], vec![0.0, 0.0]));
        transform(&mut re, &mut im, true);
        assert_eq!(re, vec![1.0, 2.0]);
        let (mut re, mut im) = (vec![1.0, 1.0, 1.0], vec![0.0; 3]);
        transform(&mut re, &mut im, false);
        let mags: Vec<f64> = re.iter().zip(&im).map(|(r, i)| (r * r + i * i).sqrt()).collect();
        assert!((mags[0] - 3.0).abs() < 1e-12 && mags[1].abs() < 1e-12 && mags[2].abs() < 1e-12);
        let c = convolve_linear(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]);
        for (g, w) in c.iter().zip([4.0, 13.0, 28.0, 27.0, 18.0]) {
            assert!((g - w).abs() < 1e-12);
        }
        assert_eq!(dominant_bin(&mut vec![0.0, 1.0, 0.0, -1.0], &mut vec![0.0; 4]), 1);

        let d = describe_column(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]);
        assert_eq!((d[0], d[1], d[2], d[4], d[5], d[6], d[7]), (8.0, 5.0, 4.5, 2.0, 9.0, 4.0, 5.5));
        assert!((d[3] - 2.138089935299395).abs() < 1e-12);
        let m = correlation_matrix(&[1.0, 2.0, 3.0, 2.0, 4.0, 1.0, 3.0, 6.0, 2.0], 3, 3);
        assert_eq!(m, vec![1.0, 1.0, -0.5, 1.0, 1.0, -0.5, -0.5, -0.5, 1.0]);
        let g = regression(&[1.0, 2.0, 3.0, 4.0, 5.0], &[3.0, 2.0, 2.0, 3.0, 5.0]).unwrap();
        assert_eq!((g[0], g[1]), (0.5, 1.5));
        assert!((g[2] - 0.4166666666666667).abs() < 1e-12);
        assert!(regression(&[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0]).is_none());

        let p = pca_fit_model(&[1.0, 1.0, -1.0, -1.0], 2, 2, false, VarianceKind::Sample).unwrap();
        assert_eq!((p.k, p.total_variance, p.means.clone(), p.scales.clone()), (2, 4.0, vec![0.0, 0.0], vec![1.0, 1.0]));
        let h = 0.7071067811865475;
        assert_eq!(p.loadings, vec![h, h, h, -h]);
        assert!((p.values[0] - 2.0).abs() < 1e-12 && p.values[1] == 0.0);
        assert!((p.variance[0] - 4.0).abs() < 1e-12 && p.variance[1] == 0.0);
        assert!((p.scores[0] - std::f64::consts::SQRT_2).abs() < 1e-12 && p.scores[1] == 0.0);
        assert!((p.scores[2] + std::f64::consts::SQRT_2).abs() < 1e-12 && p.scores[3] == 0.0);
        let s = pca_project(&[2.0, 0.0], 1, 2, 2, &[1.0, 1.0], &[1.0, 2.0], &[1.0, 0.0, 0.0, 1.0]);
        assert_eq!(s, vec![1.0, -0.5]);
        assert_eq!(pca_unproject(&s, 1, 2, 2, &[1.0, 1.0], &[1.0, 2.0], &[1.0, 0.0, 0.0, 1.0]), vec![2.0, 0.0]);

        let mut e = vec![0.0; 5];
        let mut c = vec![0u32; 4];
        let v: Vec<f64> = (0..9).map(|i| f64::from(i)).collect();
        assert_eq!(plot::bin_values(&v, 4, &mut e, &mut c), Ok(4));
        assert_eq!((e, c), (vec![0.0, 2.0, 4.0, 6.0, 8.0], vec![2, 2, 2, 3]));
        let mut e = vec![0.0; 3];
        let mut c = vec![0u32; 2];
        assert_eq!(plot::bin_values(&[5.0, 5.0, 5.0], 2, &mut e, &mut c), Ok(2));
        assert_eq!((e, c), (vec![5.0, 6.0, 6.0], vec![3, 0]));
        assert_eq!(zig_hypot(3.0, 4.0), 5.0);
    }

    /// More values of scenes d1 to d5, worked out by hand.
    #[test]
    fn more_guard_values() {
        let bins = |v: &[f64], want: usize| {
            let nb = plot::bin_count_for(v.len(), want).unwrap();
            let (mut e, mut c) = (vec![0.0; nb + 1], vec![0u32; nb]);
            let got = plot::bin_values(v, want, &mut e, &mut c).unwrap();
            let mut l = vec![f64_of(got)];
            l.extend(&e[..=got]);
            l.extend(c[..got].iter().map(|&x| f64::from(x)));
            l
        };
        assert_eq!(bins(&[10.0, 20.0, 30.0, 40.0], 2), vec![2.0, 10.0, 25.0, 40.0, 2.0, 2.0]);
        let s = bins(&[1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 4.0, 5.0], 0);
        assert_eq!(s, vec![5.0, 1.0, 1.8, 2.6, 3.4000000000000004, 4.2, 5.0, 1.0, 2.0, 3.0, 2.0, 1.0]);
        assert_eq!(describe_column(&[1.0, 2.0, 3.0]), [3.0, 2.0, 2.0, 1.0, 1.0, 3.0, 1.5, 2.5]);
        assert_eq!(correlation_matrix(&[1.0, 5.0, 2.0, 5.0, 3.0, 5.0], 3, 2), vec![1.0, 0.0, 0.0, 1.0]);
        assert_eq!(regression(&[1.0, 2.0, 3.0], &[2.0, 4.0]), Some([2.0, 0.0, 1.0]));
        assert_eq!(regression(&[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0]), Some([2.0, 0.0, 1.0]));
        let c = companion(&[1.0, 0.0, -1.0]).unwrap();
        assert_eq!(c, vec![0.0, 1.0, 1.0, 0.0]);
        let (mut re, mut im) = (vec![1.0, 0.0, 0.0, 0.0], vec![0.0; 4]);
        transform(&mut re, &mut im, false);
        assert_eq!(re.iter().zip(&im).map(|(r, i)| r * r + i * i).collect::<Vec<_>>(), vec![1.0; 4]);
        let p = pca_fit_model(&[1.0, 1.0, -1.0, -1.0], 2, 2, false, VarianceKind::Population).unwrap();
        assert_eq!(p.total_variance, 2.0);
        let q = pca_fit_model(&[1.0, 2.0, 3.0, 6.0], 2, 2, true, VarianceKind::Sample).unwrap();
        assert!((q.total_variance - 2.0).abs() < 1e-12, "{}", q.total_variance);
        assert!(pca_fit_model(&[1.0, 2.0], 1, 2, false, VarianceKind::Sample).is_none());
    }

    /// The two plot cases scene d6 asserts as refusals, where the Zig renderer stops the host.
    #[test]
    fn the_plot_host_stops_answer_an_error() {
        let hb = plot::HBarOptions { width: 0, ..plot::HBarOptions::default() };
        assert_eq!(plot::render_hbar(&[3.0, 7.0, 5.0], b"A\nB\nC", hb), Err(plot::PlotError::OutOfRange));
        let ho = plot::HistOptions { bar_width: 2, height: 1, ..plot::HistOptions::default() };
        let edges = [1.0, 1.8, 2.6, 3.4000000000000004, 4.2, 5.0];
        assert_eq!(plot::render_histogram(&[1, 2, 3, 2, 1], &edges, ho), Err(plot::PlotError::OutOfRange));
    }
}

/// plot.zig, ported: the text plots and the binning, the renderers' own header saying where they differ from Zig.
pub mod plot {
use crate::numeric::zig_decimal;
// plot_port.rs -- the Rust twin of libraries/stzlib/engine/src/plot.zig at 9f08c4dec.
//
// A module body: every production item of plot.zig that the bridges ring_PlotBar,
// ring_PlotHBar, ring_PlotSurface, ring_PlotScatter, ring_PlotMBar, ring_PlotHistogram
// and ring_BinValues reach, function for function, then every Zig `test` block as a
// #[test] at the end.
//
// THE ARITHMETIC IS THE ZIG ARITHMETIC. Every f64 operation is the same operation in
// the same order. Every integer operation the Zig ReleaseSafe build checks (overflow,
// `@intFromFloat`, `@intCast`, an index past the end) is checked here at the SAME width
// -- u32 where Zig computes in u32, usize where it computes in usize -- and where the
// Zig would stop the host the Rust answers Err(PlotError::OutOfRange) or
// Err(PlotError::InvalidUtf8) instead.
//
// THE TEXT IS THE ZIG TEXT, with one class of exception: where the Zig formats into a
// fixed stack buffer and empties, cuts or leaves uncut a text when the buffer is too
// small, the Rust answers the text whole. Each such place says DIVERGENCE and names its
// Zig line.
//
// Conversions: `as` appears only for widening (u32 -> usize, char -> u32), for
// int -> f64 (Zig's @floatFromInt rounds the same way), and for f64 -> int inside
// int_from_float_usize / int_from_float_i64, after the range check that makes the
// conversion exact.


/// Zig `PlotError` (plot.zig line 24), plus the two answers the Rust gives where the Zig
/// stops the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotError {
    /// Zig `error.OutOfMemory`: an allocation failed.
    OutOfMemory,
    /// Zig `error.BadShape`: no values, or lists whose lengths do not fit together.
    BadShape,
    /// A number does not fit where the Zig converts or computes it -- integer overflow,
    /// `@intFromFloat` or `@intCast` out of range, an index past the end. The Zig
    /// ReleaseSafe build stops the host at that point.
    OutOfRange,
    /// Bytes that are not UTF-8 reach a `std.unicode.Utf8Iterator`, whose
    /// `catch unreachable` stops the host in the Zig ReleaseSafe build.
    InvalidUtf8,
}

impl std::fmt::Display for PlotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            PlotError::OutOfMemory => "out of memory",
            PlotError::BadShape => "bad shape",
            PlotError::OutOfRange => "a number out of range for the plot",
            PlotError::InvalidUtf8 => "text that is not UTF-8",
        };
        f.write_str(s)
    }
}

impl std::error::Error for PlotError {}

// usize is at least 32 bits, so u32 -> usize is a widening.
const _: () = assert!(usize::BITS >= 32);

/// u32 -> usize, the widening Zig does when a u32 field meets a usize.
fn uz(x: u32) -> usize {
    x as usize
}

fn add(a: usize, b: usize) -> Result<usize, PlotError> {
    a.checked_add(b).ok_or(PlotError::OutOfRange)
}
fn sub(a: usize, b: usize) -> Result<usize, PlotError> {
    a.checked_sub(b).ok_or(PlotError::OutOfRange)
}
fn mul(a: usize, b: usize) -> Result<usize, PlotError> {
    a.checked_mul(b).ok_or(PlotError::OutOfRange)
}
fn add32(a: u32, b: u32) -> Result<u32, PlotError> {
    a.checked_add(b).ok_or(PlotError::OutOfRange)
}
fn sub32(a: u32, b: u32) -> Result<u32, PlotError> {
    a.checked_sub(b).ok_or(PlotError::OutOfRange)
}
fn mul32(a: u32, b: u32) -> Result<u32, PlotError> {
    a.checked_mul(b).ok_or(PlotError::OutOfRange)
}
fn addi(a: i64, b: i64) -> Result<i64, PlotError> {
    a.checked_add(b).ok_or(PlotError::OutOfRange)
}
fn subi(a: i64, b: i64) -> Result<i64, PlotError> {
    a.checked_sub(b).ok_or(PlotError::OutOfRange)
}
/// Zig `@as(i64, @intCast(n))` on a usize length.
fn i64_len(n: usize) -> Result<i64, PlotError> {
    i64::try_from(n).map_err(|_| PlotError::OutOfRange)
}
/// Zig `@as(usize, @intCast(n))` on an i64.
fn usize_of(n: i64) -> Result<usize, PlotError> {
    usize::try_from(n).map_err(|_| PlotError::OutOfRange)
}

/// Zig `@intFromFloat` into usize: truncates toward zero, and the ReleaseSafe build stops
/// the host unless the integer part fits -- -1 < x < 2^64 (NaN and infinities never fit).
fn int_from_float_usize(x: f64) -> Result<usize, PlotError> {
    let limit = usize::MAX as f64 + 1.0; // 2^64 exactly (2^32 on a 32-bit target)
    if x > -1.0 && x < limit {
        Ok(x as usize) // in range: exact truncation, never a saturation
    } else {
        Err(PlotError::OutOfRange)
    }
}

/// Zig `@intFromFloat` into i64: truncates toward zero, and the ReleaseSafe build stops
/// the host unless the integer part fits -- -2^63 <= x < 2^63.
fn int_from_float_i64(x: f64) -> Result<i64, PlotError> {
    if x >= -9223372036854775808.0 && x < 9223372036854775808.0 {
        Ok(x as i64) // in range: exact truncation, never a saturation
    } else {
        Err(PlotError::OutOfRange)
    }
}

// ── the options, field for field and default for default ──────────────────────────

/// Zig `BarOptions` (plot.zig line 41): the vertical bar renderer's knobs.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarOptions {
    pub height: u32,
    pub bar_width: u32,
    pub inter_space: u32,
    pub v_axis_width: u32,
    pub axis_padding: u32,
    pub max_label_width: u32,
    pub show_h_axis: u8,
    pub show_v_axis: u8,
    pub show_labels: u8,
    pub show_axis_labels: u8,
    pub show_values: u8,
    pub show_percent: u8,
    pub show_average: u8,
    pub bar_char: u32,
    pub top_char: u32,
    pub h_axis_char: u32,
    pub v_axis_char: u32,
}

impl Default for BarOptions {
    fn default() -> Self {
        BarOptions {
            height: 7,
            bar_width: 2,
            inter_space: 1,
            v_axis_width: 1,
            axis_padding: 1,
            max_label_width: 12,
            show_h_axis: 1,
            show_v_axis: 1,
            show_labels: 1,
            show_axis_labels: 1,
            show_values: 0,
            show_percent: 0,
            show_average: 0,
            bar_char: 0,
            top_char: 0,
            h_axis_char: 0,
            v_axis_char: 0,
        }
    }
}

/// Zig `HBarOptions` (plot.zig line 64): the horizontal bar renderer's knobs.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HBarOptions {
    pub width: u32,
    pub bar_height: u32,
    pub max_height: u32,
    pub max_label_width: u32,
    pub inter_space: u32,
    pub axis_padding: u32,
    pub show_h_axis: u8,
    pub show_v_axis: u8,
    pub show_labels: u8,
    pub show_axis_labels: u8,
    pub show_values: u8,
    pub show_percent: u8,
    pub bar_char: u32,
    pub h_axis_char: u32,
    pub v_axis_char: u32,
}

impl Default for HBarOptions {
    fn default() -> Self {
        HBarOptions {
            width: 18,
            bar_height: 1,
            max_height: 30,
            max_label_width: 12,
            inter_space: 0,
            axis_padding: 1,
            show_h_axis: 1,
            show_v_axis: 1,
            show_labels: 1,
            show_axis_labels: 1,
            show_values: 0,
            show_percent: 0,
            bar_char: 0,
            h_axis_char: 0,
            v_axis_char: 0,
        }
    }
}

/// Zig `HistOptions` (plot.zig line 765): the histogram renderer's knobs.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistOptions {
    pub bar_width: u32,
    pub height: u32,
    pub max_label_width: u32,
    pub bar_inter_space: u32,
    pub label_inter_space: u32,
    pub axis_padding: u32,
    pub v_axis_width: u32,
    pub show_h_axis: u8,
    pub show_v_axis: u8,
    pub show_labels: u8,
    pub show_frequency: u8,
    pub show_percent: u8,
    pub bar_char: u32,
    pub final_bar_char: u32,
}

impl Default for HistOptions {
    fn default() -> Self {
        HistOptions {
            bar_width: 2,
            height: 10,
            max_label_width: 12,
            bar_inter_space: 1,
            label_inter_space: 1,
            axis_padding: 1,
            v_axis_width: 1,
            show_h_axis: 1,
            show_v_axis: 1,
            show_labels: 1,
            show_frequency: 0,
            show_percent: 0,
            bar_char: 0,
            final_bar_char: 0,
        }
    }
}

/// Zig `MBarOptions` (plot.zig line 1035): the multi-series bar renderer's knobs.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MBarOptions {
    pub bar_width: u32,
    pub height: u32,
    pub series_space: u32,
    pub category_space: u32,
    pub max_label_width: u32,
    pub v_axis_width: u32,
    pub axis_padding: u32,
    pub show_h_axis: u8,
    pub show_v_axis: u8,
    pub show_labels: u8,
    pub show_axis_labels: u8,
    pub show_legend: u8,
}

impl Default for MBarOptions {
    fn default() -> Self {
        MBarOptions {
            bar_width: 2,
            height: 7,
            series_space: 1,
            category_space: 2,
            max_label_width: 12,
            v_axis_width: 1,
            axis_padding: 1,
            show_h_axis: 1,
            show_v_axis: 1,
            show_labels: 1,
            show_axis_labels: 1,
            show_legend: 1,
        }
    }
}

/// Zig `ScatterOptions` (plot.zig line 1309): the scatter renderer's knobs.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScatterOptions {
    pub max_width: u32,
    pub max_height: u32,
    pub h_axis_height: u32,
    pub right_margin: u32,
    pub show_h_axis: u8,
    pub show_v_axis: u8,
    pub show_letters: u8,
    pub point_char: u32,
}

impl Default for ScatterOptions {
    fn default() -> Self {
        ScatterOptions {
            max_width: 42,
            max_height: 12,
            h_axis_height: 2,
            right_margin: 2,
            show_h_axis: 1,
            show_v_axis: 1,
            show_letters: 1,
            point_char: 0,
        }
    }
}

/// Zig `SurfaceOptions` (plot.zig line 1608): the surface (treemap) renderer's knobs.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceOptions {
    pub width: u32,
    pub height: u32,
    pub min_width: u32,
    pub max_width: u32,
    pub min_label_width: u32,
    pub show_borders: u8,
    pub show_labels: u8,
    pub show_values: u8,
    pub show_percent: u8,
}

impl Default for SurfaceOptions {
    fn default() -> Self {
        SurfaceOptions {
            width: 40,
            height: 12,
            min_width: 40,
            max_width: 120,
            min_label_width: 3,
            show_borders: 1,
            show_labels: 1,
            show_values: 0,
            show_percent: 0,
        }
    }
}

// ── glyphs: Zig's u21 constants, as codepoints ─────────────────────────────────────

const CH_HBAR: u32 = 0x2587; // ▇
const CH_BAR: u32 = 0x2588; // █
const CH_VAXIS: u32 = 0x2502; // │
const CH_HAXIS: u32 = 0x2500; // ─
const CH_VARROW: u32 = 0x25B2; // ▲
const CH_HARROW: u32 = 0x25BA; // ►
const CH_ORIGIN: u32 = 0x2570; // ╰
const CH_AVERAGE: u32 = 0x2D; // -
const SPACE: u32 = 0x20;

const SERIES_GLYPHS: [u32; 8] = [0x2588, 0x2592, 0x2593, 0x2591, 0x258C, 0x2590, 0x2580, 0x2584];

const CH_POINT: u32 = 0x25CF; // ●
const CH_HTICK: u32 = 0x252C; // ┬
const CH_VTICK: u32 = 0x2524; // ┤

const CH_TL: u32 = 0x256D; // ╭
const CH_TR: u32 = 0x256E; // ╮
const CH_BL: u32 = 0x2570; // ╰
const CH_BR: u32 = 0x256F; // ╯
const CH_TEE_DOWN: u32 = 0x252C; // ┬
const CH_TEE_UP: u32 = 0x2534; // ┴
const CH_TEE_RIGHT: u32 = 0x251C; // ├
const CH_TEE_LEFT: u32 = 0x2524; // ┤
const CH_CROSS: u32 = 0x253C; // ┼

/// The byte Zig's ReleaseSafe build writes into `undefined` memory (langref: "In Debug and
/// ReleaseSafe mode, Zig writes 0xaa bytes to undefined memory").
const ZIG_UNDEFINED_BYTE: u8 = 0xAA;

// ── UTF-8, exactly as std.unicode does it ──────────────────────────────────────────

/// Zig `std.unicode.utf8ByteSequenceLength`: the length a lead byte announces.
fn utf8_byte_sequence_length(first_byte: u8) -> Option<usize> {
    match first_byte {
        0x00..=0x7F => Some(1),
        0xC0..=0xDF => Some(2),
        0xE0..=0xEF => Some(3),
        0xF0..=0xF7 => Some(4),
        _ => None,
    }
}

/// Zig `std.unicode.utf8Encode` into `out`, `catch 1`: answers the number of bytes to
/// append. On a codepoint it cannot encode (a surrogate half) Zig writes nothing and the
/// caller appends ONE byte of whatever `out` already held -- this mirrors that.
fn utf8_encode_or_one(cp: u32, out: &mut [u8; 4]) -> usize {
    match char::from_u32(cp) {
        Some(ch) => ch.encode_utf8(out).len(),
        None => 1,
    }
}

/// Zig `std.unicode.Utf8Iterator` built straight from raw bytes, as plot.zig builds it.
/// Where the Zig iterator stops the host -- a byte that cannot start a sequence, a
/// sequence cut off by the end, a sequence that does not decode -- this answers
/// Err(InvalidUtf8).
struct Utf8Iter<'a> {
    bytes: &'a [u8],
    i: usize,
}

impl<'a> Utf8Iter<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Utf8Iter { bytes, i: 0 }
    }

    /// Zig `Utf8Iterator.nextCodepointSlice`: the next sequence by its lead byte alone --
    /// its continuation bytes are NOT checked.
    fn next_codepoint_slice(&mut self) -> Result<Option<&'a [u8]>, PlotError> {
        if self.i >= self.bytes.len() {
            return Ok(None);
        }
        let cp_len = utf8_byte_sequence_length(self.bytes[self.i]).ok_or(PlotError::InvalidUtf8)?;
        self.i += cp_len;
        match self.bytes.get(self.i - cp_len..self.i) {
            Some(s) => Ok(Some(s)),
            None => Err(PlotError::InvalidUtf8), // Zig: slice index out of bounds
        }
    }

    /// Zig `Utf8Iterator.nextCodepoint`: the next sequence, decoded and validated
    /// (continuation bytes, overlong forms, surrogates, > U+10FFFF).
    fn next_codepoint(&mut self) -> Result<Option<u32>, PlotError> {
        let Some(slice) = self.next_codepoint_slice()? else {
            return Ok(None);
        };
        match std::str::from_utf8(slice) {
            Ok(s) => match s.chars().next() {
                Some(c) => Ok(Some(u32::from(c))),
                None => Err(PlotError::InvalidUtf8),
            },
            Err(_) => Err(PlotError::InvalidUtf8),
        }
    }
}

/// A vector with room for `n` items, or Err(OutOfMemory): Zig's `try alloc.alloc` and
/// ArrayList growth answer error.OutOfMemory where a growing Rust Vec would abort.
fn vec_with_room<T>(n: usize) -> Result<Vec<T>, PlotError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| PlotError::OutOfMemory)?;
    Ok(v)
}

/// Every piece of `std.mem.splitScalar(u8, s, '\n')`, empty ones included.
fn split_all(s: &[u8]) -> Result<Vec<&[u8]>, PlotError> {
    let pieces = add(s.iter().filter(|&&b| b == b'\n').count(), 1)?;
    let mut out = vec_with_room(pieces)?;
    for piece in s.split(|&b| b == b'\n') {
        out.push(piece);
    }
    Ok(out)
}

/// The `std.mem.splitScalar(u8, joined, '\n')` walk each renderer opens with: an empty
/// text gives no pieces, anything else gives every piece, empty ones included.
fn split_joined(joined: &[u8]) -> Result<Vec<&[u8]>, PlotError> {
    if joined.is_empty() {
        return Ok(Vec::new());
    }
    split_all(joined)
}

// ── the canvas ─────────────────────────────────────────────────────────────────────

/// Zig `Canvas` (plot.zig line 93): one codepoint per cell.
struct Canvas {
    cells: Vec<u32>,
    w: usize,
    h: usize,
}

impl Canvas {
    /// Zig `Canvas.init`: `w * h` is a checked usize product (a stop of the host on
    /// overflow); the allocation of `w * h` u21 cells answers OutOfMemory when it fails or
    /// when its byte count overflows, as Zig's Allocator.alloc does.
    fn init(w: usize, h: usize) -> Result<Canvas, PlotError> {
        let n = mul(w, h)?;
        let mut cells: Vec<u32> = Vec::new();
        cells.try_reserve_exact(n).map_err(|_| PlotError::OutOfMemory)?;
        cells.resize(n, SPACE);
        Ok(Canvas { cells, w, h })
    }

    /// Zig `Canvas.put`: 1-based, anything off the canvas silently ignored.
    fn put(&mut self, row: usize, col: usize, c: u32) {
        if row == 0 || col == 0 || row > self.h || col > self.w {
            return;
        }
        self.cells[(row - 1) * self.w + (col - 1)] = c;
    }

    /// Zig `Canvas.putText`: one cell per codepoint. The whole text is decoded, so text
    /// that is not UTF-8 answers Err(InvalidUtf8) where Zig stops the host.
    fn put_text(&mut self, row: usize, col: usize, text: &[u8]) -> Result<(), PlotError> {
        let mut it = Utf8Iter::new(text);
        let mut c = col;
        while let Some(cp) = it.next_codepoint()? {
            self.put(row, c, cp);
            c = add(c, 1)?;
        }
        Ok(())
    }

    /// Zig renderSurface's `cell`: the cell at a signed 1-based position, a SPACE off the
    /// canvas.
    fn cell_at(&self, row: i64, col: i64) -> u32 {
        let (Ok(r), Ok(c)) = (usize::try_from(row), usize::try_from(col)) else {
            return SPACE; // row < 1 or col < 1
        };
        if r < 1 || c < 1 || r > self.h || c > self.w {
            return SPACE;
        }
        self.cells[(r - 1) * self.w + (c - 1)]
    }

    /// Zig renderSurface's `setc`: set a cell at a signed 1-based position, ignoring
    /// anything off the canvas.
    fn set_at(&mut self, row: i64, col: i64, ch: u32) {
        let (Ok(r), Ok(c)) = (usize::try_from(row), usize::try_from(col)) else {
            return;
        };
        self.put(r, c, ch);
    }

    /// The exact length of the encoded text, so the output is allocated once and an
    /// allocation failure answers OutOfMemory rather than aborting.
    fn reserve_text(&self, cells_bytes: usize, newlines: usize) -> Result<Vec<u8>, PlotError> {
        let total = cells_bytes.checked_add(newlines).ok_or(PlotError::OutOfMemory)?;
        let mut out: Vec<u8> = Vec::new();
        out.try_reserve_exact(total).map_err(|_| PlotError::OutOfMemory)?;
        Ok(out)
    }

    /// Zig `Canvas.toString`: UTF-8, rows joined by '\n', no trailing newline, every row
    /// padded to the full width.
    ///
    /// A cell Zig cannot encode (a surrogate half the caller chose as a glyph) appends one
    /// byte of the encode buffer, which is declared ONCE for the whole walk: the first byte
    /// of the last cell encoded, or 0xAA (ReleaseSafe's undefined fill) before any.
    fn to_string(&self) -> Result<Vec<u8>, PlotError> {
        let mut bytes: usize = 0;
        for &c in &self.cells {
            bytes = bytes
                .checked_add(char::from_u32(c).map_or(1, |ch| ch.len_utf8()))
                .ok_or(PlotError::OutOfMemory)?;
        }
        let mut out = self.reserve_text(bytes, self.h.saturating_sub(1))?;
        let mut buf = [ZIG_UNDEFINED_BYTE; 4];
        for r in 0..self.h {
            if r > 0 {
                out.push(b'\n');
            }
            for c in 0..self.w {
                let n = utf8_encode_or_one(self.cells[r * self.w + c], &mut buf);
                out.extend_from_slice(&buf[..n]);
            }
        }
        Ok(out)
    }

    /// Zig `Canvas.toStringTrimmed`: like to_string, but every row RIGHT-TRIMMED of spaces.
    ///
    /// Here the encode buffer is declared inside the cell loop, so ReleaseSafe refills it
    /// with 0xAA for every cell: a cell Zig cannot encode appends 0xAA.
    fn to_string_trimmed(&self) -> Result<Vec<u8>, PlotError> {
        let mut bytes: usize = 0;
        for &c in &self.cells {
            bytes = bytes
                .checked_add(char::from_u32(c).map_or(1, |ch| ch.len_utf8()))
                .ok_or(PlotError::OutOfMemory)?;
        }
        let mut out = self.reserve_text(bytes, self.h.saturating_sub(1))?;
        for r in 0..self.h {
            let mut last: usize = 0;
            for c in 0..self.w {
                if self.cells[r * self.w + c] != SPACE {
                    last = c + 1;
                }
            }
            for c in 0..last {
                let mut b = [ZIG_UNDEFINED_BYTE; 4];
                let n = utf8_encode_or_one(self.cells[r * self.w + c], &mut b);
                out.extend_from_slice(&b[..n]);
            }
            if r + 1 < self.h {
                out.push(b'\n');
            }
        }
        Ok(out)
    }
}

// ── Zig's float formatting with a precision: `{d:.N}` ──────────────────────────────

/// Zig fmt/float.zig `decimalLength` on a u64: the number of decimal digits, 1 for 0.
fn decimal_length(v: u64) -> usize {
    let mut n = 1;
    let mut x = v;
    while x >= 10 {
        x /= 10;
        n += 1;
    }
    n
}

/// Zig fmt/float.zig `isPowerOf10`, verbatim: it answers true only for 0 -- every nonzero
/// number has a nonzero leading digit -- so its "9999 -> 10000" branch never runs.
fn is_power_of_10(n_: u64) -> bool {
    let mut n = n_;
    while n != 0 {
        if n % 10 != 0 {
            return false;
        }
        n /= 10;
    }
    true
}

/// The shortest round-trip digits of a finite f64 as (sign, mantissa, exponent) --
/// Zig's `FloatDecimal` -- read back from `zig_decimal`, the twin of Zig's `{d}`, so the
/// digits are the very ones Zig's Ryu produced. Trailing zeros are folded into the
/// exponent (the result of round + formatDecimal does not depend on them).
fn shortest_parts(s: &str) -> Option<(bool, u64, i32)> {
    let b = s.as_bytes();
    let (sign, body) = match b.first() {
        Some(&b'-') => (true, &b[1..]),
        _ => (false, b),
    };
    let mut digits: Vec<u8> = Vec::new();
    let mut frac: i32 = 0;
    let mut point = false;
    for &c in body {
        match c {
            b'.' if !point => point = true,
            b'0'..=b'9' => {
                digits.push(c - b'0');
                if point {
                    frac = frac.checked_add(1)?;
                }
            }
            _ => return None,
        }
    }
    if digits.is_empty() {
        return None;
    }
    let Some(start) = digits.iter().position(|&d| d != 0) else {
        return Some((sign, 0, 0));
    };
    let mut end = digits.len();
    let mut exponent: i32 = frac.checked_neg()?;
    while digits[end - 1] == 0 {
        end -= 1;
        exponent = exponent.checked_add(1)?;
    }
    let mut m: u64 = 0;
    for &d in &digits[start..end] {
        m = m.checked_mul(10)?.checked_add(u64::from(d))?;
    }
    Some((sign, m, exponent))
}

/// Zig fmt/float.zig `round(.decimal, precision)`: rounds HALF-UP on the SHORTEST decimal
/// digits (not on the exact binary value), keeping one extra digit when it rounds down --
/// formatDecimal's precision cut drops it.
fn zig_round_decimal(mantissa: u64, exponent: i32, precision: usize) -> (u64, i32) {
    let mut round_digit: usize = 0;
    let mut output = mantissa;
    let mut exp = exponent;
    let olength = decimal_length(output);
    if exponent > 0 {
        round_digit = (olength - 1) + precision + uz(exponent.unsigned_abs());
    } else {
        let min_exp_required = uz(exponent.unsigned_abs());
        if precision + olength > min_exp_required {
            round_digit = precision + olength - min_exp_required;
        }
    }
    if round_digit < olength {
        for _ in round_digit + 1..olength {
            output /= 10;
            exp += 1;
        }
        if output % 10 >= 5 {
            output /= 10;
            output += 1;
            exp += 1;
            if is_power_of_10(output) {
                output /= 10;
                exp += 1;
            }
        }
    }
    (output, exp)
}

/// Zig 0.15.2 `{d:.N}` on an f64 -- std.Io.Writer.printFloat -> std.fmt.float.render with
/// mode .decimal and a precision: copySpecialStr for nan/inf, else round() then
/// formatDecimal(), which pads with zeros to exactly `precision` decimals and drops the
/// point when the precision is 0.
fn zig_decimal_fixed(v: f64, precision: usize) -> String {
    if v.is_nan() {
        return String::from(if v.is_sign_negative() { "-nan" } else { "nan" });
    }
    if v.is_infinite() {
        return String::from(if v.is_sign_negative() { "-inf" } else { "inf" });
    }
    let shortest = zig_decimal(v);
    let Some((sign, mantissa, exponent)) = shortest_parts(&shortest) else {
        // unreachable: zig_decimal prints a finite f64 as [-]digits[.digits] with at most
        // 17 significant digits
        return shortest;
    };
    let (output, exp) = zig_round_decimal(mantissa, exponent, precision);
    let digits = format!("{output}");
    let olength = digits.len();
    let mut s = String::new();
    if sign {
        s.push('-');
    }
    if exp >= 0 {
        // 123456000: the digits, the zeros up to the point, then `precision` zeros
        s.push_str(&digits);
        for _ in 0..uz(exp.unsigned_abs()) {
            s.push('0');
        }
        if precision != 0 {
            s.push('.');
            for _ in 0..precision {
                s.push('0');
            }
        }
    } else {
        let q = uz(exp.unsigned_abs());
        let mut frac = String::new();
        if olength <= q {
            // 0.000001234
            s.push_str("0.");
            for _ in 0..q - olength {
                frac.push('0');
            }
            frac.push_str(&digits);
        } else {
            // 12345.6789
            let dp = olength - q;
            s.push_str(&digits[..dp]);
            s.push('.');
            frac.push_str(&digits[dp..]);
        }
        while frac.len() < precision {
            frac.push('0');
        }
        if precision == 0 {
            s.pop(); // the point goes with a zero precision
        } else {
            s.push_str(&frac[..precision]);
        }
    }
    s
}

/// Zig `std.math.pow(f64, 10, @floatFromInt(places))`: `zmath::pow`, the group's one port of math/pow.zig.
fn zig_pow10(places: u32) -> f64 {
    crate::part_e::zmath::pow(10.0, f64::from(places))
}

// ── the small helpers ──────────────────────────────────────────────────────────────

/// Zig `chosen` (plot.zig line 36): the caller's character, or the renderer's own when
/// the caller gave 0 or a number past U+10FFFF. A surrogate half passes, as in Zig.
fn chosen(cp: u32, dflt: u32) -> u32 {
    if cp == 0 || cp > 0x10FFFF {
        return dflt;
    }
    cp
}

/// Zig `cpLen` (plot.zig line 166): the codepoint count of valid UTF-8, the BYTE count of
/// anything else (`utf8CountCodepoints(s) catch s.len`; Zig's validation rejects exactly
/// what Rust's from_utf8 rejects).
fn cp_len(s: &[u8]) -> usize {
    match std::str::from_utf8(s) {
        Ok(t) => t.chars().count(),
        Err(_) => s.len(),
    }
}

/// Zig `plotRound` (plot.zig line 171): round half away from zero to `places` decimals,
/// `@round(x * m) / m` with m = std.math.pow(f64, 10, places).
fn plot_round(x: f64, places: u32) -> f64 {
    let m = zig_pow10(places);
    (x * m).round() / m
}

/// Zig `fmtPct` (plot.zig line 180): `{d:.1}%` of the value rounded to one place.
///
/// DIVERGENCE (Zig line 181): Zig prints into the caller's 64-byte buffer and answers ""
/// when the text does not fit (|x| of about 1e61 and over); the Rust answers it whole.
fn fmt_pct(x: f64) -> String {
    let mut s = zig_decimal_fixed(plot_round(x, 1), 1);
    s.push('%');
    s
}

/// Zig `fmtNum` (plot.zig line 186): a whole number below 1e15 prints as an integer,
/// anything else as Zig's `{d}` of the rounded value.
///
/// DIVERGENCE (Zig lines 189, 191): Zig prints into the caller's fixed buffer (64 bytes,
/// 63 under binLabel) and answers "" when the text does not fit -- any |x| of about 1e63
/// and over; the Rust answers it whole.
fn fmt_num(x: f64, places: u32) -> String {
    let r = plot_round(x, places);
    if r == r.trunc() && r.abs() < 1e15 {
        // whole and below 1e15: Zig's @intFromFloat to i64 always fits here
        if let Ok(k) = int_from_float_i64(r) {
            return format!("{k}");
        }
    }
    zig_decimal(r)
}

// ── the vertical bar plot ──────────────────────────────────────────────────────────

/// Zig `renderBar` (plot.zig line 198): a vertical bar plot, complete, as UTF-8 text.
pub fn render_bar(values: &[f64], labels_joined: &[u8], opts: BarOptions) -> Result<Vec<u8>, PlotError> {
    let n = values.len();
    if n == 0 {
        return Err(PlotError::BadShape);
    }

    let labels = split_joined(labels_joined)?;

    let mut sum: f64 = 0.0;
    let mut maxv: f64 = 0.0;
    for &v in values {
        sum += v;
        if v > maxv {
            maxv = v;
        }
    }
    let avg = sum / (n as f64);

    let show_v = opts.show_v_axis != 0;
    let show_h = opts.show_h_axis != 0;
    let show_lab = opts.show_labels != 0 && opts.show_axis_labels != 0;
    let show_val = opts.show_values != 0;
    let show_pct = opts.show_percent != 0 && !show_val;

    // ── element widths: a column is as wide as the widest of bar, label, value ──
    let mut ew: Vec<usize> = vec_with_room(n)?;
    for i in 0..n {
        let mut w: usize = uz(opts.bar_width);
        if show_lab && i < labels.len() {
            let lw = cp_len(labels[i]).min(uz(opts.max_label_width));
            if lw > w {
                w = lw;
            }
        }
        if show_val {
            let t = fmt_num(values[i], 1);
            if t.len() > w {
                w = t.len();
            }
        } else if show_pct && sum > 0.0 {
            let t = fmt_pct(values[i] * 100.0 / sum);
            if t.len() > w {
                w = t.len();
            }
        }
        ew.push(w);
    }

    let mut bars_w: usize = 0;
    for &w in &ew {
        bars_w = add(bars_w, w)?;
    }
    bars_w = add(bars_w, mul(n - 1, uz(opts.inter_space))?)?;

    // `opts.v_axis_width + opts.axis_padding` is a u32 sum in Zig
    let axis_part: u32 = if show_v { add32(opts.v_axis_width, opts.axis_padding)? } else { 0 };
    let mut total_w = add(add(bars_w, 2)?, uz(axis_part))?;
    if opts.show_average != 0 {
        let t = fmt_num(avg, 1);
        total_w = add(total_w, add(2, t.len())?)?;
    }

    // ── rows, allocated only for the parts that are shown ──
    let mut row: usize = 1;
    if show_v {
        row = 2; // the arrow occupies row 1
    }
    let mut values_row: usize = 0;
    if show_val || show_pct {
        values_row = row;
        row += 1;
    }
    let bars_end_row = sub(add(row, uz(opts.height))?, 1)?;
    row = add(bars_end_row, 1)?;
    let mut h_axis_row: usize = 0;
    if show_h {
        h_axis_row = row;
        row = add(row, 1)?;
    }
    let mut labels_row: usize = 0;
    if show_lab {
        labels_row = row;
        row = add(row, 1)?;
    }
    let total_h = row - 1;

    // `opts.v_axis_width + opts.axis_padding + 1` is a u32 sum in Zig
    let bars_start_col: usize = if show_v {
        uz(add32(add32(opts.v_axis_width, opts.axis_padding)?, 1)?)
    } else {
        1
    };
    let v_axis_start: usize = if show_v { 2 } else { 1 };

    let mut cv = Canvas::init(total_w, total_h)?;

    // ── the axes ──
    if show_v {
        cv.put(1, 1, CH_VARROW);
        let mut r = v_axis_start;
        while r <= bars_end_row {
            cv.put(r, 1, chosen(opts.v_axis_char, CH_VAXIS));
            r = add(r, 1)?;
        }
    }
    if show_h {
        cv.put(h_axis_row, 1, if show_v { CH_ORIGIN } else { chosen(opts.h_axis_char, CH_HAXIS) });
        let mut c: usize = 2;
        while c < total_w {
            cv.put(h_axis_row, c, chosen(opts.h_axis_char, CH_HAXIS));
            c += 1;
        }
        cv.put(h_axis_row, total_w, CH_HARROW);
    }

    // ── the bars, and the value and label that belong to each ──
    let mut col = bars_start_col;
    for i in 0..n {
        let v = values[i];
        let mut bh: usize = 0;
        if maxv > 0.0 && v > 0.0 {
            // CEIL, not round (Zig line 306)
            bh = int_from_float_usize((v / maxv * f64::from(opts.height)).ceil())?;
            if bh == 0 {
                bh = 1; // a positive value is never invisible
            }
            if bh > uz(opts.height) {
                bh = uz(opts.height);
            }
        }
        // the bar is as wide as the BAR width, centred in the element
        let bw = uz(opts.bar_width).min(ew[i]);
        let off = (ew[i] - bw) / 2;
        let mut r = bars_end_row;
        let mut done: usize = 0;
        while done < bh {
            // the TOP row of a bar can carry its own glyph -- SetTopChar
            let glyph = if done + 1 == bh {
                chosen(opts.top_char, chosen(opts.bar_char, CH_BAR))
            } else {
                chosen(opts.bar_char, CH_BAR)
            };
            let mut c: usize = 0;
            while c < bw {
                cv.put(r, add(add(col, off)?, c)?, glyph);
                c += 1;
            }
            if r == 0 {
                break;
            }
            r -= 1;
            done += 1;
        }

        if values_row != 0 {
            let t = if show_val {
                fmt_num(v, 1)
            } else {
                fmt_pct(if sum > 0.0 { v * 100.0 / sum } else { 0.0 })
            };
            // DIRECTLY ABOVE ITS OWN BAR (Zig line 333)
            let mut vr = if bars_end_row > bh { bars_end_row - bh } else { 1 };
            if vr < 1 {
                vr = 1;
            }
            let toff = if ew[i] > t.len() { (ew[i] - t.len()) / 2 } else { 0 };
            cv.put_text(vr, add(col, toff)?, t.as_bytes())?;
        }

        if labels_row != 0 && i < labels.len() {
            let lab = labels[i];
            let lw = cp_len(lab).min(uz(opts.max_label_width));
            let loff = if ew[i] > lw { (ew[i] - lw) / 2 } else { 0 };
            cv.put_text(labels_row, add(col, loff)?, lab)?;
        }

        col = add(col, add(ew[i], uz(opts.inter_space))?)?;
    }

    // ── the average line ──
    if opts.show_average != 0 && maxv > 0.0 {
        let mut ah = int_from_float_usize((avg / maxv * f64::from(opts.height)).ceil())?;
        if ah == 0 {
            ah = 1;
        }
        if ah > uz(opts.height) {
            ah = uz(opts.height);
        }
        // `ah - 1` underflows when the height is 0: a stop of the host in Zig
        let ar = sub(bars_end_row, sub(ah, 1)?)?;
        let mut c = bars_start_col;
        while c < add(bars_start_col, bars_w)? {
            let idx = add(mul(sub(ar, 1)?, cv.w)?, sub(c, 1)?)?;
            let cur = *cv.cells.get(idx).ok_or(PlotError::OutOfRange)?;
            if cur == SPACE {
                cv.put(ar, c, CH_AVERAGE);
            }
            c += 1;
        }
        let t = fmt_num(avg, 1);
        cv.put_text(ar, add(add(bars_start_col, bars_w)?, 1)?, t.as_bytes())?;
    }

    cv.to_string()
}

// ── the horizontal bar plot ────────────────────────────────────────────────────────

/// Zig `renderHBar` (plot.zig line 493): a horizontal bar plot, complete, as UTF-8 text.
pub fn render_hbar(values: &[f64], labels_joined: &[u8], opts: HBarOptions) -> Result<Vec<u8>, PlotError> {
    let n = values.len();
    if n == 0 {
        return Err(PlotError::BadShape);
    }

    let labels = split_joined(labels_joined)?;

    let mut sum: f64 = 0.0;
    let mut maxv: f64 = 0.0;
    for &v in values {
        sum += v;
        if v > maxv {
            maxv = v;
        }
    }

    let show_v = opts.show_v_axis != 0;
    let show_h = opts.show_h_axis != 0;
    let show_lab = opts.show_labels != 0 && opts.show_axis_labels != 0;
    let show_val = opts.show_values != 0;
    let show_pct = opts.show_percent != 0 && !show_val;

    // Zig's @min(n, max_height) is a u32 (the result type refines to the narrower
    // operand), so `to_show * bar_height` is a u32 product.
    let to_show: u32 = if uz(opts.max_height) < n {
        opts.max_height
    } else {
        u32::try_from(n).map_err(|_| PlotError::OutOfRange)? // n <= max_height: always fits
    };
    let bars_h: u32 = mul32(to_show, opts.bar_height)?;

    let mut max_lab: usize = 0;
    if show_lab {
        for i in 0..uz(to_show) {
            if i < labels.len() {
                let lw = cp_len(labels[i]).min(uz(opts.max_label_width));
                if lw > max_lab {
                    max_lab = lw;
                }
            }
        }
    }

    // ── columns, left to right ──
    let mut col: usize = 1;
    let mut labels_col: usize = 0;
    if show_lab && max_lab > 0 {
        labels_col = col;
        col = add(col, add(max_lab, uz(opts.axis_padding))?)?;
    }
    let mut v_axis_col: usize = 0;
    if show_v {
        v_axis_col = col;
        // `1 + opts.axis_padding` is a u32 sum in Zig
        col = add(col, uz(add32(1, opts.axis_padding)?))?;
    }
    let bars_start = col;
    let bars_end = sub(add(col, uz(opts.width))?, 1)?;
    col = add(bars_end, 1)?;

    let mut values_col: usize = 0;
    if show_val || show_pct {
        values_col = add(col, 1)?;
        let mut max_vw: usize = 0;
        for i in 0..uz(to_show) {
            let t = if show_val {
                fmt_num(values[i], 1)
            } else {
                fmt_pct(if sum > 0.0 { values[i] * 100.0 / sum } else { 0.0 })
            };
            if t.len() > max_vw {
                max_vw = t.len();
            }
        }
        col = add(col, add(max_vw, 1)?)?;
    }
    let total_w = col - 1;

    // ── rows ──
    let mut row: usize = 1;
    if show_v {
        row = 2; // the arrow occupies row 1
    }
    let bars_start_row = row;
    let bars_end_row = sub(add(row, uz(bars_h))?, 1)?;
    row = add(bars_end_row, 1)?;
    let mut h_axis_row: usize = 0;
    if show_h {
        h_axis_row = row;
        row = add(row, 1)?;
    }
    let total_h = row - 1;

    let mut cv = Canvas::init(total_w, total_h)?;

    if show_v {
        cv.put(1, v_axis_col, CH_VARROW);
        let mut r = bars_start_row;
        while r <= bars_end_row {
            cv.put(r, v_axis_col, chosen(opts.v_axis_char, CH_VAXIS));
            r = add(r, 1)?;
        }
    }
    if show_h {
        cv.put(h_axis_row, v_axis_col, if show_v { CH_ORIGIN } else { chosen(opts.h_axis_char, CH_HAXIS) });
        let mut c = add(v_axis_col, 1)?;
        while c < total_w {
            cv.put(h_axis_row, c, chosen(opts.h_axis_char, CH_HAXIS));
            c += 1;
        }
        cv.put(h_axis_row, total_w, CH_HARROW);
    }

    // `bars_end - bars_start` underflows when the width is 0: a stop of the host in Zig
    let bars_w = add(sub(bars_end, bars_start)?, 1)?;
    let mut r = bars_start_row;
    for i in 0..uz(to_show) {
        let v = values[i];
        let mut bw: usize = 0;
        if maxv > 0.0 && v > 0.0 {
            bw = int_from_float_usize((v / maxv * (bars_w as f64)).ceil())?;
            if bw == 0 {
                bw = 1;
            }
            if bw > bars_w {
                bw = bars_w;
            }
        }
        let mut k: usize = 0;
        while k < bw {
            cv.put(r, add(bars_start, k)?, chosen(opts.bar_char, CH_HBAR));
            k += 1;
        }

        if labels_col != 0 && i < labels.len() {
            // RIGHT-ALIGNED against the axis (Zig line 608)
            let mut lab: Vec<u8> = labels[i].to_vec();
            let mut lw = cp_len(&lab);
            if lw > uz(opts.max_label_width) && opts.max_label_width > 2 {
                // too long: cut and mark the cut, the way the Ring renderer did
                let keep = uz(opts.max_label_width - 2);
                let mut it2 = Utf8Iter::new(labels[i]);
                let mut taken: usize = 0;
                let mut end: usize = 0;
                while taken < keep {
                    match it2.next_codepoint_slice()? {
                        Some(sl) => end += sl.len(),
                        None => break,
                    }
                    taken += 1;
                }
                // DIVERGENCE (Zig line 623): Zig cuts only when the kept bytes plus ".."
                // fit its 256-byte buffer, and otherwise draws the label uncut; the Rust
                // always cuts.
                let mut cut = labels[i][..end].to_vec();
                cut.extend_from_slice(b"..");
                lab = cut;
                lw = taken + 2;
            }
            let off = if max_lab > lw { max_lab - lw } else { 0 };
            cv.put_text(r, add(labels_col, off)?, &lab)?;
        }
        if values_col != 0 {
            let t = if show_val {
                fmt_num(v, 1)
            } else {
                fmt_pct(if sum > 0.0 { v * 100.0 / sum } else { 0.0 })
            };
            // RIGHT AFTER THE BAR ENDS, one space along
            cv.put_text(r, add(add(bars_start, bw)?, 1)?, t.as_bytes())?;
        }
        r = add(r, uz(opts.bar_height))?;
    }

    cv.to_string()
}

// ── binning ────────────────────────────────────────────────────────────────────────

/// Zig `binCountFor` (plot.zig line 680): the caller's count, or Sturges' rule
/// ceil(1 + log2(n)) floored at 5.
///
/// The Result carries the checked float-to-int conversion; for n >= 1, 1 + log2(n) lies in
/// [1, 65], so it never fails.
pub fn bin_count_for(n: usize, requested: usize) -> Result<usize, PlotError> {
    if requested > 0 {
        return Ok(requested);
    }
    if n == 0 {
        return Ok(0);
    }
    let lg = crate::part_e::zmath::log2(crate::numeric::f64_of(n));
    let sturges = int_from_float_usize((1.0 + lg).ceil())?;
    Ok(5usize.max(sturges))
}

/// Zig `binValues` (plot.zig line 690): bin `values` into nbins (0 asks for Sturges),
/// writing nbins+1 edges and nbins counts; answers the number of bins filled.
pub fn bin_values(
    values: &[f64],
    requested: usize,
    out_edges: &mut [f64],
    out_counts: &mut [u32],
) -> Result<usize, PlotError> {
    if values.is_empty() {
        return Ok(0);
    }
    let nb = bin_count_for(values.len(), requested)?;
    if out_edges.len() < add(nb, 1)? || out_counts.len() < nb {
        return Err(PlotError::BadShape);
    }

    let mut lo = values[0];
    let mut hi = values[0];
    for &v in values {
        if v < lo {
            lo = v;
        }
        if v > hi {
            hi = v;
        }
    }
    let span = hi - lo;
    // a constant sample has no spread; give it a unit-wide bin
    let wide = if span == 0.0 { 1.0 } else { span / (nb as f64) };

    for i in 0..nb + 1 {
        out_edges[i] = lo + (i as f64) * wide;
    }
    out_edges[nb] = if span == 0.0 { lo + 1.0 } else { hi };

    for c in out_counts[..nb].iter_mut() {
        *c = 0;
    }
    for &v in values {
        let mut idx: usize = 0;
        if span > 0.0 {
            let f = (v - lo) / wide;
            // NaN, or an infinity in the sample, makes this a stop of the host in Zig
            idx = int_from_float_usize(f.floor())?;
            if idx >= nb {
                idx = nb - 1; // the maximum belongs to the last bin
            }
        }
        out_counts[idx] = out_counts[idx].checked_add(1).ok_or(PlotError::OutOfRange)?;
    }
    Ok(nb)
}

/// Zig `binLabel` (plot.zig line 789): a bin edge as text, rounded to one decimal and
/// compacted with K, M or B.
///
/// DIVERGENCE (Zig lines 793, 798, 803, via fmtNum): Zig formats into 63 bytes and, when
/// the number does not fit, answers the bare suffix ("B"); the Rust answers it whole.
pub fn bin_label(x: f64) -> String {
    let r = plot_round(x, 1);
    let a = r.abs();
    if a >= 1_000_000_000.0 {
        let mut q = fmt_num(plot_round(r / 1_000_000_000.0, 1), 1);
        q.push('B');
        return q;
    }
    if a >= 1_000_000.0 {
        let mut q = fmt_num(plot_round(r / 1_000_000.0, 1), 1);
        q.push('M');
        return q;
    }
    if a >= 1000.0 {
        let mut q = fmt_num(plot_round(r / 1000.0, 1), 1);
        q.push('K');
        return q;
    }
    fmt_num(r, 1)
}

/// Zig renderHistogram's `barHeightOf` (plot.zig line 852): the count itself when the
/// largest fits the area, else a ceiled share of the area, never below 1.
fn bar_height_of(v: u32, mx: u32, area: usize) -> Result<usize, PlotError> {
    if v == 0 {
        return Ok(0);
    }
    if uz(mx) <= area {
        return Ok(uz(v)); // a frequency of two draws two rows
    }
    let h = int_from_float_usize(((area as f64) * f64::from(v) / f64::from(mx)).ceil())?;
    Ok(1usize.max(h))
}

/// Zig `renderHistogram` (plot.zig line 830): bins along the bottom, frequency upward,
/// edges beneath, every row right-trimmed.
pub fn render_histogram(counts: &[u32], edges: &[f64], opts: HistOptions) -> Result<Vec<u8>, PlotError> {
    let nb = counts.len();
    if nb == 0 || edges.len() < add(nb, 1)? {
        return Err(PlotError::BadShape);
    }

    let mut maxv: u32 = 0;
    let mut total: u32 = 0;
    for &c in counts {
        if c > maxv {
            maxv = c;
        }
        total = add32(total, c)?; // a u32 sum in Zig
    }

    let show_lab = opts.show_labels != 0;
    let show_val = opts.show_frequency != 0;
    let show_pct = opts.show_percent != 0 && !show_val;

    // ── pass one: how tall does this actually need to be? ──
    // `est` is a u32, and `est - 1 - 2` / `est - 1 - 1` are u32 differences: a height of
    // 1 (or 2 with values shown) underflows, a stop of the host in Zig.
    let est: u32 = if opts.height == 0 { 20 } else { opts.height };
    let area1: u32 = if show_val || show_pct { sub32(sub32(est, 1)?, 2)? } else { sub32(sub32(est, 1)?, 1)? };
    let mut tallest: usize = 0;
    for &c in counts {
        let h = bar_height_of(c, maxv, uz(area1))?;
        if h > tallest {
            tallest = h;
        }
    }
    let mut required = add(tallest, 2)?; // one row for values above, one for the axis
    if show_lab {
        required = add(required, 2)?; // two label rows
    }

    let axis_row = required;
    let bars_area_h = required - 2;
    let total_rows = if show_lab { add(required, 2)? } else { required };

    // ── widths: an element is as wide as the widest thing that must sit in it ──
    let mut ew: Vec<usize> = vec_with_room(nb)?;
    for i in 0..nb {
        let mut w: usize = uz(opts.bar_width);
        if show_lab {
            let l1 = bin_label(edges[i]);
            let l2 = bin_label(edges[i + 1]);
            let mut lw = cp_len(l1.as_bytes()).max(cp_len(l2.as_bytes()));
            if lw > uz(opts.max_label_width) {
                lw = uz(opts.max_label_width);
            }
            if lw > w {
                w = lw;
            }
        }
        if show_val {
            let t = fmt_num(f64::from(counts[i]), 1);
            if t.len() > w {
                w = t.len();
            }
        } else if show_pct && total > 0 {
            let t = fmt_pct(f64::from(counts[i]) * 100.0 / f64::from(total));
            if t.len() > w {
                w = t.len();
            }
        }
        ew.push(w);
    }
    let gap: u32 = add32(opts.bar_inter_space, opts.label_inter_space)?; // a u32 sum in Zig
    let mut area_w: usize = 0;
    for &w in &ew {
        area_w = add(area_w, w)?;
    }
    if nb > 1 {
        area_w = add(area_w, mul(uz(gap), nb - 1)?)?;
    }

    let v_axis_col: usize = 1;
    let v_axis_end = sub(add(v_axis_col, uz(opts.v_axis_width))?, 1)?;
    let mut bars_start = add(v_axis_end, 1)?;
    if opts.show_v_axis != 0 {
        bars_start = add(bars_start, uz(opts.axis_padding))?;
    }
    let bars_end = sub(add(bars_start, area_w)?, 1)?;
    let h_axis_start: usize = if opts.show_v_axis != 0 {
        add(v_axis_end, uz(opts.axis_padding))?
    } else {
        v_axis_col
    };
    let h_axis_end = add(bars_end, uz(opts.axis_padding))?;
    let total_w = add(h_axis_end, 1)?;

    let mut cv = Canvas::init(total_w, total_rows)?;

    if opts.show_v_axis != 0 {
        cv.put(1, v_axis_col, CH_VARROW);
        let mut r: usize = 2;
        while r < axis_row {
            cv.put(r, v_axis_col, CH_VAXIS);
            r += 1;
        }
    }
    if opts.show_h_axis != 0 {
        let mut c = h_axis_start;
        while c <= h_axis_end {
            cv.put(axis_row, c, CH_HAXIS);
            c = add(c, 1)?;
        }
        if opts.show_v_axis != 0 {
            cv.put(axis_row, v_axis_col, CH_ORIGIN);
        }
        cv.put(axis_row, h_axis_end, CH_HARROW);
    }

    let mut x = bars_start;
    for i in 0..nb {
        let h = bar_height_of(counts[i], maxv, bars_area_h)?;
        let bx = add(x, sub(ew[i], uz(opts.bar_width))? / 2)?;
        let mut j: usize = 1;
        while j <= h {
            let rr = sub(axis_row, j)?;
            if rr < 1 {
                break;
            }
            let glyph = if j == h {
                chosen(opts.final_bar_char, chosen(opts.bar_char, CH_BAR))
            } else {
                chosen(opts.bar_char, CH_BAR)
            };
            let mut k: usize = 0;
            while k < uz(opts.bar_width) {
                cv.put(rr, add(bx, k)?, glyph);
                k += 1;
            }
            j += 1;
        }

        if show_val || show_pct {
            let t = if show_val {
                fmt_num(f64::from(counts[i]), 1)
            } else {
                fmt_pct(if total > 0 { f64::from(counts[i]) * 100.0 / f64::from(total) } else { 0.0 })
            };
            let vr = if axis_row > add(h, 1)? { axis_row - h - 1 } else { 1 };
            let off = if ew[i] > t.len() { (ew[i] - t.len()) / 2 } else { 0 };
            cv.put_text(vr, add(x, off)?, t.as_bytes())?;
        }

        if show_lab {
            let l1 = bin_label(edges[i]);
            let w1 = cp_len(l1.as_bytes());
            let o1 = if ew[i] > w1 { (ew[i] - w1) / 2 } else { 0 };
            cv.put_text(add(axis_row, 1)?, add(x, o1)?, l1.as_bytes())?;

            let l2 = bin_label(edges[i + 1]);
            let w2 = cp_len(l2.as_bytes());
            let o2 = if ew[i] > w2 { (ew[i] - w2) / 2 } else { 0 };
            cv.put_text(add(axis_row, 2)?, add(x, o2)?, l2.as_bytes())?;
        }

        if i + 1 < nb {
            x = add(x, add(ew[i], uz(gap))?)?;
        }
    }

    cv.to_string_trimmed()
}

// ── the grouped (multi-series) bar plot ────────────────────────────────────────────

/// Zig `capitalised` (plot.zig line 1061): upper-case the first byte when it is a-z,
/// leave the rest.
///
/// DIVERGENCE (Zig lines 1219, 1252, 2057): Zig copies into the caller's fixed buffer
/// (128 bytes for mbar categories and series names, 256 for surface tiles) and so CUTS a
/// longer name, possibly inside a codepoint; the Rust answers it whole.
fn capitalised(src: &[u8]) -> Vec<u8> {
    if src.is_empty() {
        return Vec::new();
    }
    let mut buf = src.to_vec();
    if buf[0] >= b'a' && buf[0] <= b'z' {
        buf[0] -= 32;
    }
    buf
}

/// Zig renderMBar's `glyphOf` (plot.zig line 1106): the caller's glyph for series `idx`,
/// or the house palette's.
fn glyph_of(list: &[u32], idx: usize) -> u32 {
    if idx < list.len() && list[idx] != 0 {
        return list[idx];
    }
    SERIES_GLYPHS[idx % SERIES_GLYPHS.len()]
}

/// Zig `renderMBar` (plot.zig line 1082): a grouped bar plot, legend and all.
/// `values` is series-major: series s, category c is values[s * ncats + c].
pub fn render_mbar(
    values: &[f64],
    nseries: usize,
    ncats: usize,
    series_joined: &[u8],
    cats_joined: &[u8],
    opts: MBarOptions,
    series_chars: &[u8],
) -> Result<Vec<u8>, PlotError> {
    // ONE GLYPH PER SERIES: the first codepoint of each newline-joined piece
    let mut chars: Vec<u32> = Vec::new();
    if !series_chars.is_empty() {
        let pieces = split_all(series_chars)?;
        chars = vec_with_room(pieces.len())?;
        for piece in pieces {
            let mut pi = Utf8Iter::new(piece);
            chars.push(pi.next_codepoint()?.unwrap_or(0));
        }
    }
    if nseries == 0 || ncats == 0 || values.len() < mul(nseries, ncats)? {
        return Err(PlotError::BadShape);
    }

    let snames = split_joined(series_joined)?;
    let cats = split_joined(cats_joined)?;

    let mut maxv: f64 = 0.0;
    for &v in &values[..nseries * ncats] {
        if v > maxv {
            maxv = v;
        }
    }

    let show_lab = opts.show_labels != 0 && opts.show_axis_labels != 0;
    let show_leg = opts.show_legend != 0;

    // a category's bars sit side by side, with a gap between series
    let group_w = add(mul(nseries, uz(opts.bar_width))?, mul(nseries - 1, uz(opts.series_space))?)?;

    let mut ew: Vec<usize> = vec_with_room(ncats)?;
    for c in 0..ncats {
        let mut w = group_w;
        if show_lab && c < cats.len() {
            let lw = cp_len(cats[c]).min(uz(opts.max_label_width));
            if lw > w {
                w = lw;
            }
        }
        ew.push(w);
    }

    let mut base_w: usize = 0;
    for &w in &ew {
        base_w = add(base_w, w)?;
    }
    base_w = add(base_w, mul(ncats - 1, uz(opts.category_space))?)?;

    let mut total_w = add(base_w, 2)?;
    if opts.show_v_axis != 0 {
        total_w = add(total_w, uz(add32(opts.v_axis_width, opts.axis_padding)?))?; // u32 sum in Zig
    }

    // THE LEGEND CAN BE THE WIDER THING, and then it decides the width
    let mut legend_w: usize = 0;
    if show_leg {
        for i in 0..nseries {
            let nm: &[u8] = if i < snames.len() { snames[i] } else { b"" };
            legend_w = add(legend_w, add(3, cp_len(nm))?)?; // glyph, glyph, space, name
            if i + 1 < nseries {
                legend_w = add(legend_w, 3)?;
            }
        }
        if add(legend_w, 2)? > total_w {
            total_w = legend_w + 2;
        }
    }

    let v_axis_col: usize = 1;
    let mut bars_start: usize = v_axis_col;
    if opts.show_v_axis != 0 {
        bars_start = add(bars_start, uz(add32(opts.v_axis_width, opts.axis_padding)?))?; // u32 sum in Zig
    }

    let bars_start_row: usize = 2;
    let bars_end_row = sub(add(bars_start_row, uz(opts.height))?, 1)?;
    let h_axis_row = add(bars_end_row, 1)?;
    let labels_row = add(h_axis_row, 1)?;
    let legend_row = add(labels_row, 2)?; // one blank row between
    let total_h = if show_leg { legend_row } else { labels_row };

    let mut cv = Canvas::init(total_w, total_h)?;

    if opts.show_v_axis != 0 {
        cv.put(1, v_axis_col, CH_VARROW);
        let mut r = bars_start_row;
        while r <= bars_end_row {
            cv.put(r, v_axis_col, CH_VAXIS);
            r = add(r, 1)?;
        }
    }
    if opts.show_h_axis != 0 {
        let mut c: usize = v_axis_col + 1;
        while c < total_w {
            cv.put(h_axis_row, c, CH_HAXIS);
            c += 1;
        }
        cv.put(h_axis_row, v_axis_col, CH_ORIGIN);
        cv.put(h_axis_row, total_w, CH_HARROW);
    }

    let mut x = bars_start;
    for c in 0..ncats {
        // THE GROUP IS CENTRED IN ITS ELEMENT
        let mut bx = add(x, (ew[c] - group_w) / 2)?;
        for s_idx in 0..nseries {
            let v = values[s_idx * ncats + c];
            let mut h: usize = 0;
            if maxv > 0.0 && v > 0.0 {
                h = int_from_float_usize((v / maxv * f64::from(opts.height)).ceil())?;
                if h == 0 {
                    h = 1;
                }
                if h > uz(opts.height) {
                    h = uz(opts.height);
                }
            }
            let glyph = glyph_of(&chars, s_idx);
            let mut j: usize = 0;
            while j < h {
                let rr = sub(bars_end_row, j)?;
                let mut k: usize = 0;
                while k < uz(opts.bar_width) {
                    cv.put(rr, add(bx, k)?, glyph);
                    k += 1;
                }
                j += 1;
            }
            bx = add(bx, uz(add32(opts.bar_width, opts.series_space)?))?; // u32 sum in Zig
        }

        if show_lab && c < cats.len() {
            let mut nm = capitalised(cats[c]);
            let mut w = cp_len(&nm);
            if w > uz(opts.max_label_width) && opts.max_label_width > 2 {
                let keep = uz(opts.max_label_width - 2);
                let mut it2 = Utf8Iter::new(&nm);
                let mut taken: usize = 0;
                let mut end: usize = 0;
                while taken < keep {
                    match it2.next_codepoint_slice()? {
                        Some(sl) => end += sl.len(),
                        None => break,
                    }
                    taken += 1;
                }
                // DIVERGENCE (Zig lines 1231-1233): Zig writes the cut and its ".." into a
                // 128-byte buffer and stops the host (index out of bounds) when the kept
                // bytes reach 127; the Rust answers the cut name whole.
                let mut cut = nm[..end].to_vec();
                cut.extend_from_slice(b"..");
                nm = cut;
                w = taken + 2;
            }
            let off = if ew[c] > w { (ew[c] - w) / 2 } else { 0 };
            cv.put_text(labels_row, add(x, off)?, &nm)?;
        }

        if c + 1 < ncats {
            x = add(x, add(ew[c], uz(opts.category_space))?)?;
        }
    }

    if show_leg {
        let mut lx: usize = 1;
        for i in 0..nseries {
            let glyph = glyph_of(&chars, i);
            cv.put(legend_row, lx, glyph);
            cv.put(legend_row, add(lx, 1)?, glyph);
            let raw: &[u8] = if i < snames.len() { snames[i] } else { b"" };
            let nm = capitalised(raw);
            cv.put_text(legend_row, add(lx, 3)?, &nm)?;
            lx = add(lx, add(add(3, cp_len(&nm))?, 3)?)?;
        }
    }

    cv.to_string()
}

// ── the scatter plot ───────────────────────────────────────────────────────────────

/// Zig renderScatter's `fmtv` (plot.zig line 1362): integers bare, anything else to one
/// decimal.
fn scatter_fmtv(x: f64, ints: bool) -> String {
    fmt_num(if ints { x.floor() } else { plot_round(x, 1) }, 1)
}

/// Zig renderScatter's `rowOf` (plot.zig line 1431).
fn scatter_row_of(v: f64, lo: f64, hi: f64, endr: usize, ph: usize) -> Result<usize, PlotError> {
    if hi == lo {
        return Ok(endr);
    }
    let t = (v - lo) * (sub(ph, 1)? as f64) / (hi - lo);
    let off = int_from_float_usize(t.floor())?;
    Ok(if endr > off { endr - off } else { 1 })
}

/// Zig renderScatter's `colOf` (plot.zig line 1439).
fn scatter_col_of(h: f64, lo: f64, hi: f64, startc: usize, pw: usize) -> Result<usize, PlotError> {
    if hi == lo {
        return Ok(startc);
    }
    let t = (h - lo) * (sub(pw, 1)? as f64) / (hi - lo);
    add(startc, int_from_float_usize(t.floor())?)
}

/// Zig `std.mem.sort(f64, items, {}, std.sort.asc(f64))` on the de-duplicated axis values.
///
/// The values are distinct under `==`, so without NaN every stable sort agrees with Zig's
/// block sort. With NaN, every `<` that involves a NaN is false: when at most one value is
/// not NaN, EVERY comparison is false and the stable block sort keeps the order -- so does
/// this. With two or more non-NaN values beside a NaN, the order Zig's sort makes is not
/// defined by any ordering, and the axis is then certain to stop the host at the point
/// loop (rowOf/colOf on NaN, Zig lines 1488/1492): this answers Err(OutOfRange) at once.
fn scatter_sort_asc(a: &mut [f64]) -> Result<(), PlotError> {
    if a.iter().any(|x| x.is_nan()) {
        if a.iter().filter(|x| !x.is_nan()).count() <= 1 {
            return Ok(());
        }
        return Err(PlotError::OutOfRange);
    }
    a.sort_by(|x, y| x.total_cmp(y));
    Ok(())
}

/// Zig `appendCp` (plot.zig line 1569): append one codepoint's UTF-8; a codepoint Zig
/// cannot encode appends one byte of its undefined buffer, 0xAA in ReleaseSafe.
fn append_cp(out: &mut Vec<u8>, cp: u32) {
    let mut b = [ZIG_UNDEFINED_BYTE; 4];
    let k = utf8_encode_or_one(cp, &mut b);
    out.extend_from_slice(&b[..k]);
}

/// Zig `renderScatter` (plot.zig line 1333): points in a plane, with labelled axes.
pub fn render_scatter(hs: &[f64], vs: &[f64], opts: ScatterOptions) -> Result<Vec<u8>, PlotError> {
    let n = hs.len().min(vs.len());
    if n == 0 {
        return Err(PlotError::BadShape);
    }

    let mut hmin = hs[0];
    let mut hmax = hs[0];
    let mut vmin = vs[0];
    let mut vmax = vs[0];
    for i in 0..n {
        if hs[i] < hmin {
            hmin = hs[i];
        }
        if hs[i] > hmax {
            hmax = hs[i];
        }
        if vs[i] < vmin {
            vmin = vs[i];
        }
        if vs[i] > vmax {
            vmax = vs[i];
        }
    }

    // integers print bare; anything else to one decimal -- decided once over BOTH sets
    let mut all_int = true;
    for i in 0..n {
        if hs[i] != hs[i].floor() || vs[i] != vs[i].floor() {
            all_int = false;
        }
    }

    // ── unique, sorted values on each axis
    let mut uv: Vec<f64> = vec_with_room(n)?;
    let mut uh: Vec<f64> = vec_with_room(n)?;
    for i in 0..n {
        let mut seen = false;
        for k in 0..uv.len() {
            if uv[k] == vs[i] {
                seen = true;
            }
        }
        if !seen {
            uv.push(vs[i]);
        }
        seen = false;
        for k in 0..uh.len() {
            if uh[k] == hs[i] {
                seen = true;
            }
        }
        if !seen {
            uh.push(hs[i]);
        }
    }
    scatter_sort_asc(&mut uv)?;
    scatter_sort_asc(&mut uh)?;

    // ── the vertical axis is as wide as its widest label, plus room for the tick
    let mut v_axis_w: usize = 0;
    if opts.show_v_axis != 0 {
        let mut widest: usize = 0;
        for &u in &uv {
            let t = scatter_fmtv(u, all_int);
            if t.len() > widest {
                widest = t.len();
            }
        }
        v_axis_w = 4usize.max(add(widest, 3)?);
    }

    let h_axis_space: usize = if opts.show_h_axis != 0 { uz(opts.h_axis_height) } else { 0 };
    let top_margin: usize = 1;

    let mut plot_w: usize = 20;
    if uz(opts.max_width) > add(v_axis_w, uz(opts.right_margin))? {
        plot_w = 20usize.max(sub(sub(uz(opts.max_width), v_axis_w)?, uz(opts.right_margin))?);
    }
    let mut plot_h: usize = 8;
    if uz(opts.max_height) > add(h_axis_space, top_margin)? {
        plot_h = 8usize.max(sub(sub(uz(opts.max_height), h_axis_space)?, top_margin)?);
    }

    let v_axis_col = v_axis_w;
    let plot_start_col = add(v_axis_col, 1)?;
    let plot_end_col = sub(add(plot_start_col, plot_w)?, 1)?;
    let plot_start_row = top_margin + 1;
    let h_axis_row = add(plot_start_row, plot_h)?;
    let plot_end_row = h_axis_row - 1;
    let total_w = add(plot_end_col, uz(opts.right_margin))?;
    let total_h = add(h_axis_row, h_axis_space)?;

    let mut cv = Canvas::init(total_w, total_h)?;

    // ── vertical axis, its arrow, and a tick + label at every distinct value
    if opts.show_v_axis != 0 {
        let mut r = plot_start_row;
        while r <= plot_end_row {
            cv.put(r, v_axis_col, CH_VAXIS);
            r += 1;
        }
        cv.put(plot_start_row - 1, v_axis_col, CH_VARROW);

        for &u in &uv {
            let rr = scatter_row_of(u, vmin, vmax, plot_end_row, plot_h)?;
            if rr < plot_start_row || rr > plot_end_row {
                continue;
            }
            cv.put(rr, v_axis_col, CH_VTICK);
            let t = scatter_fmtv(u, all_int);
            // RIGHT-ALIGNED against the tick, one space clear of it
            if v_axis_col >= add(t.len(), 2)? {
                cv.put_text(rr, v_axis_col - 1 - t.len(), t.as_bytes())?;
            }
        }
    }

    // ── horizontal axis, its arrow, ticks and labels
    if opts.show_h_axis != 0 {
        let mut c = plot_start_col;
        while c <= plot_end_col {
            cv.put(h_axis_row, c, CH_HAXIS);
            c += 1;
        }
        if add(plot_end_col, 1)? <= total_w {
            cv.put(h_axis_row, plot_end_col + 1, CH_HARROW);
        }
        if opts.show_v_axis != 0 {
            cv.put(h_axis_row, v_axis_col, CH_ORIGIN);
        }

        for &u in &uh {
            let cc = scatter_col_of(u, hmin, hmax, plot_start_col, plot_w)?;
            if cc < plot_start_col || cc > plot_end_col {
                continue;
            }
            cv.put(h_axis_row, cc, CH_HTICK);
            let t = scatter_fmtv(u, all_int);
            if add(h_axis_row, 1)? <= total_h {
                cv.put_text(h_axis_row + 1, cc, t.as_bytes())?;
            }
        }
    }

    // ── the points themselves, drawn last so nothing overwrites them
    for i in 0..n {
        let rr = if vmax == vmin {
            add(plot_start_row, plot_h / 2)?
        } else {
            scatter_row_of(vs[i], vmin, vmax, plot_end_row, plot_h)?
        };
        let cc = if hmax == hmin {
            add(plot_start_col, plot_w / 2)?
        } else {
            scatter_col_of(hs[i], hmin, hmax, plot_start_col, plot_w)?
        };
        if rr >= plot_start_row && rr <= plot_end_row && cc >= plot_start_col && cc <= plot_end_col {
            cv.put(rr, cc, chosen(opts.point_char, CH_POINT));
        }
    }

    let body = cv.to_string()?;

    // ── assembly, in the order the Ring renderer does it ──
    let rows: Vec<&[u8]> = split_all(&body)?;
    let keep = if rows.len() > 1 { rows.len() - 1 } else { rows.len() };

    // WITH NO VERTICAL AXIS THE TOP ROW IS DEAD SPACE
    let first: usize = if opts.show_v_axis == 0 { 1 } else { 0 };

    let pad = if v_axis_col > 0 { v_axis_col - 1 } else { 0 };

    let mut out: Vec<u8> = Vec::new();
    let room = add(add(body.len(), mul(pad, 2)?)?, 16)?;
    out.try_reserve(room).map_err(|_| PlotError::OutOfMemory)?;

    if opts.show_letters != 0 && opts.show_v_axis != 0 {
        for _ in 0..pad {
            out.push(b' ');
        }
        out.extend_from_slice(b"X\n");
    }

    if first > keep {
        return Err(PlotError::OutOfRange); // Zig: a `for (first..keep)` range that runs backwards
    }
    for ri in first..keep {
        let row = rows[ri];
        if opts.show_v_axis != 0 && ri == plot_start_row - 2 {
            // the arrow row: arrow, then the axis resumes on its own line beneath it
            let cut = add(pad, 3)?;
            let head = row.get(..cut).ok_or(PlotError::OutOfRange)?; // spaces + the 3-byte arrow
            out.extend_from_slice(head);
            out.push(b'\n');
            for _ in 0..pad {
                out.push(b' ');
            }
            append_cp(&mut out, CH_VAXIS);
            out.extend_from_slice(&row[cut..]);
        } else if opts.show_letters != 0 && opts.show_h_axis != 0 && ri == h_axis_row - 1 {
            // the Y letter, with the axis extended to make room for it
            let mut wrote = false;
            let mut itc = Utf8Iter::new(row);
            while let Some(sl) = itc.next_codepoint_slice()? {
                if !wrote && sl == "\u{25BA}".as_bytes() {
                    append_cp(&mut out, CH_HAXIS);
                    append_cp(&mut out, CH_HAXIS);
                    out.extend_from_slice(sl);
                    out.extend_from_slice(b" Y");
                    wrote = true;
                } else {
                    out.extend_from_slice(sl);
                }
            }
        } else {
            out.extend_from_slice(row);
        }
        if ri + 1 < keep {
            out.push(b'\n');
        }
    }

    Ok(out)
}

// ── the surface (treemap) plot ─────────────────────────────────────────────────────

/// Zig `SurfItem` (plot.zig line 1630).
#[derive(Clone, Copy)]
struct SurfItem<'a> {
    value: f64,
    label: &'a [u8],
}

/// Zig `SurfRect` (plot.zig line 1635): a tile in 1-based canvas coordinates, signed.
#[derive(Clone, Copy)]
struct SurfRect<'a> {
    h: i64,
    v: i64,
    w: i64,
    ht: i64,
    value: f64,
    label: &'a [u8],
}

/// Zig `surfPart` (plot.zig line 1649): split `span` in the ratio num/den, never below 1;
/// the division first, the multiplication second.
fn surf_part(num: f64, den: f64, span: i64) -> Result<i64, PlotError> {
    if den == 0.0 || !den.is_finite() || !num.is_finite() {
        return Ok(1);
    }
    let t = ((num / den) * (span as f64)).floor();
    if !t.is_finite() || t > 1e9 {
        return Ok(1i64.max(span));
    }
    // t below -2^63 (a negative share of a big span) stops the host in Zig
    let k = int_from_float_i64(t)?;
    Ok(1i64.max(k))
}

/// Zig `surfSquarify` (plot.zig line 1659): lay the sorted items into the space.
fn surf_squarify<'a>(
    out: &mut Vec<SurfRect<'a>>,
    items: &[SurfItem<'a>],
    h: i64,
    v: i64,
    w: i64,
    ht: i64,
) -> Result<(), PlotError> {
    let n = items.len();
    if n == 0 {
        return Ok(());
    }
    if n == 1 {
        out.push(SurfRect { h, v, w, ht, value: items[0].value, label: items[0].label });
        return Ok(());
    }
    if n <= 4 {
        return surf_grid(out, items, h, v, w, ht);
    }
    surf_divide(out, items, h, v, w, ht)
}

/// Zig `surfPush` (plot.zig line 1678).
fn surf_push<'a>(out: &mut Vec<SurfRect<'a>>, h: i64, v: i64, w: i64, ht: i64, it: SurfItem<'a>) {
    out.push(SurfRect { h, v, w, ht, value: it.value, label: it.label });
}

/// Zig `surfGrid` (plot.zig line 1698): two, three or four tiles, placed by hand -- two
/// and three split on `w > ht`, four on `w >= ht`, as drawn.
fn surf_grid<'a>(
    out: &mut Vec<SurfRect<'a>>,
    items: &[SurfItem<'a>],
    h: i64,
    v: i64,
    w: i64,
    ht: i64,
) -> Result<(), PlotError> {
    if items.len() == 2 {
        let total = items[0].value + items[1].value;
        if w > ht {
            let w1 = surf_part(items[0].value, total, w)?;
            surf_push(out, h, v, w1, ht, items[0]);
            surf_push(out, addi(h, w1)?, v, subi(w, w1)?, ht, items[1]);
        } else {
            let h1 = surf_part(items[0].value, total, ht)?;
            surf_push(out, h, v, w, h1, items[0]);
            surf_push(out, h, addi(v, h1)?, w, subi(ht, h1)?, items[1]);
        }
        return Ok(());
    }

    if items.len() == 3 {
        let largest = items[0].value;
        let second = items[1].value;
        let third = items[2].value;
        let total = largest + second + third;
        let sub_total = second + third;
        if w > ht {
            // largest down the left, the other two stacked on the right
            let w1 = surf_part(largest, total, w)?;
            let w2 = subi(w, w1)?;
            surf_push(out, h, v, w1, ht, items[0]);
            let h1 = surf_part(second, sub_total, ht)?;
            surf_push(out, addi(h, w1)?, v, w2, h1, items[1]);
            surf_push(out, addi(h, w1)?, addi(v, h1)?, w2, subi(ht, h1)?, items[2]);
        } else {
            // largest across the top, the other two side by side beneath it
            let h1 = surf_part(largest, total, ht)?;
            let h2 = subi(ht, h1)?;
            surf_push(out, h, v, w, h1, items[0]);
            let w1 = surf_part(second, sub_total, w)?;
            surf_push(out, h, addi(v, h1)?, w1, h2, items[1]);
            surf_push(out, addi(h, w1)?, addi(v, h1)?, subi(w, w1)?, h2, items[2]);
        }
        return Ok(());
    }

    // four: a 2x2 grid, the outer split weighted by the two PAIRS
    let sum1 = items[0].value + items[1].value;
    let sum2 = items[2].value + items[3].value;
    let total = sum1 + sum2;
    if w >= ht {
        let w1 = surf_part(sum1, total, w)?;
        let w2 = subi(w, w1)?;
        let h1 = surf_part(items[0].value, sum1, ht)?;
        surf_push(out, h, v, w1, h1, items[0]);
        surf_push(out, h, addi(v, h1)?, w1, subi(ht, h1)?, items[1]);
        let h3 = surf_part(items[2].value, sum2, ht)?;
        surf_push(out, addi(h, w1)?, v, w2, h3, items[2]);
        surf_push(out, addi(h, w1)?, addi(v, h3)?, w2, subi(ht, h3)?, items[3]);
    } else {
        let h1 = surf_part(sum1, total, ht)?;
        let h2 = subi(ht, h1)?;
        let w1 = surf_part(items[0].value, sum1, w)?;
        surf_push(out, h, v, w1, h1, items[0]);
        surf_push(out, addi(h, w1)?, v, subi(w, w1)?, h1, items[1]);
        let w3 = surf_part(items[2].value, sum2, w)?;
        surf_push(out, h, addi(v, h1)?, w3, h2, items[2]);
        surf_push(out, addi(h, w3)?, addi(v, h1)?, subi(w, w3)?, h2, items[3]);
    }
    Ok(())
}

/// Zig `surfDivide` (plot.zig line 1775): five or more -- halve the list by count, weight
/// the cut by the halves' totals, recurse.
fn surf_divide<'a>(
    out: &mut Vec<SurfRect<'a>>,
    items: &[SurfItem<'a>],
    h: i64,
    v: i64,
    w: i64,
    ht: i64,
) -> Result<(), PlotError> {
    let mid = items.len() / 2;
    let mut sum1: f64 = 0.0;
    for it in &items[..mid] {
        sum1 += it.value;
    }
    let mut sum2: f64 = 0.0;
    for it in &items[mid..] {
        sum2 += it.value;
    }
    let total = sum1 + sum2;

    if w >= ht {
        let w1 = surf_part(sum1, total, w)?;
        surf_squarify(out, &items[..mid], h, v, w1, ht)?;
        surf_squarify(out, &items[mid..], addi(h, w1)?, v, subi(w, w1)?, ht)?;
    } else {
        let h1 = surf_part(sum1, total, ht)?;
        surf_squarify(out, &items[..mid], h, v, w, h1)?;
        surf_squarify(out, &items[mid..], h, addi(v, h1)?, w, subi(ht, h1)?)?;
    }
    Ok(())
}

/// Zig `cpLeft` (plot.zig line 1803): the leading `n` codepoints of `s`, walked by lead
/// bytes only (Err(InvalidUtf8) where the Zig iterator stops the host).
fn cp_left(s: &[u8], n: usize) -> Result<&[u8], PlotError> {
    if n == 0 {
        return Ok(&s[..0]);
    }
    let mut it = Utf8Iter::new(s);
    let mut k: usize = 0;
    while it.next_codepoint_slice()?.is_some() {
        k += 1;
        if k == n {
            break;
        }
    }
    s.get(..it.i).ok_or(PlotError::OutOfRange)
}

/// Zig `surfTruncate` (plot.zig line 1815): shorten a label to fit, marking the cut with a
/// full stop.
///
/// DIVERGENCE (Zig line 1819): Zig drops the full stop when the kept head is 256 bytes or
/// more (its buffer); the Rust always marks the cut.
fn surf_truncate(label: &[u8], max_w: i64, min_label_w: i64) -> Result<Vec<u8>, PlotError> {
    if i64_len(cp_len(label))? <= max_w {
        return Ok(label.to_vec());
    }
    let keep: i64 = if max_w <= min_label_w { 1i64.max(subi(max_w, 1)?) } else { subi(max_w, 1)? };
    let head = cp_left(label, usize_of(0i64.max(keep))?)?;
    let mut out = head.to_vec();
    out.push(b'.');
    Ok(out)
}

/// The vertical-border test of renderSurface's junction pass (plot.zig line 1970).
fn surf_vert(c: u32) -> bool {
    c == CH_VAXIS || c == CH_TEE_DOWN || c == CH_TEE_UP || c == CH_CROSS || c == CH_TEE_LEFT || c == CH_TEE_RIGHT
}

/// The horizontal-border test of renderSurface's junction pass (plot.zig line 1976).
fn surf_horz(c: u32) -> bool {
    c == CH_HAXIS || c == CH_TEE_LEFT || c == CH_TEE_RIGHT || c == CH_CROSS || c == CH_TEE_DOWN || c == CH_TEE_UP
}

/// Zig `renderSurface` (plot.zig line 1839): a rectangle cut into tiles in proportion to
/// the values, each tile carrying its own label.
pub fn render_surface(values: &[f64], labels_joined: &[u8], opts_in: SurfaceOptions) -> Result<Vec<u8>, PlotError> {
    let n = values.len();
    if n == 0 {
        return Err(PlotError::BadShape);
    }
    let mut opts = opts_in;

    let labels = split_joined(labels_joined)?;

    let mut sum: f64 = 0.0;
    for &v in values {
        sum += v;
    }

    // ── auto-resize: only the WIDTH grows, and only up to the maximum
    let mut widest: usize = 0;
    for i in 0..n.min(labels.len()) {
        let l = cp_len(labels[i]);
        if l > widest {
            widest = l;
        }
    }
    // `@as(u32, @intCast(widest + 4))`: a label of 2^32 - 4 codepoints or more stops the host
    let needed: u32 = opts.min_width.max(u32::try_from(add(widest, 4)?).map_err(|_| PlotError::OutOfRange)?);
    if opts.width < needed {
        opts.width = needed.min(opts.max_width);
    }

    let big_w: i64 = i64::from(opts.width);
    let big_h: i64 = i64::from(opts.height);
    if big_w <= 0 || big_h <= 0 {
        return Err(PlotError::BadShape);
    }

    // ── sort descending, by the same walk the Ring renderer uses (ties keep their order)
    let mut items: Vec<SurfItem> = vec_with_room(n)?;
    for i in 0..n {
        items.push(SurfItem { value: values[i], label: if i < labels.len() { labels[i] } else { b"" } });
    }
    if n > 1 {
        for i in 0..n - 1 {
            for j in i + 1..n {
                if items[i].value < items[j].value {
                    items.swap(i, j);
                }
            }
        }
    }

    let mut avail_w = big_w;
    let mut avail_h = big_h;
    if opts.show_borders != 0 {
        avail_w -= 2;
        avail_h -= 2;
    }

    let mut rects: Vec<SurfRect> = vec_with_room(n)?; // one tile per item
    surf_squarify(&mut rects, &items, 1, 1, avail_w, avail_h)?;

    let mut cv = Canvas::init(usize_of(big_w)?, usize_of(big_h)?)?;

    if opts.show_borders != 0 {
        // ── the outer frame
        cv.set_at(1, 1, CH_TL);
        cv.set_at(1, big_w, CH_TR);
        for i in 2..=big_w - 1 {
            cv.set_at(1, i, CH_HAXIS);
        }
        cv.set_at(big_h, 1, CH_BL);
        cv.set_at(big_h, big_w, CH_BR);
        for i in 2..=big_w - 1 {
            cv.set_at(big_h, i, CH_HAXIS);
        }
        for i in 2..=big_h - 1 {
            cv.set_at(i, 1, CH_VAXIS);
            cv.set_at(i, big_w, CH_VAXIS);
        }

        // ── one right edge and one bottom edge per tile, onto blank cells only
        for r in &rects {
            let rh = addi(r.h, 1)?;
            let rv = addi(r.v, 1)?;
            let right = addi(rh, r.w)?;
            if right < big_w {
                let last = subi(addi(rv, r.ht)?, 1)?;
                let mut j = rv;
                while j <= last {
                    if j >= 1 && j <= big_h && cv.cell_at(j, right) == SPACE {
                        cv.set_at(j, right, CH_VAXIS);
                    }
                    j = addi(j, 1)?;
                }
            }
            let bottom = addi(rv, r.ht)?;
            if bottom < big_h && bottom > 1 {
                let last = subi(addi(rh, r.w)?, 1)?;
                let mut j = rh;
                while j <= last {
                    if j >= 1 && j <= big_w && cv.cell_at(bottom, j) == SPACE {
                        cv.set_at(bottom, j, CH_HAXIS);
                    }
                    j = addi(j, 1)?;
                }
            }
        }

        // ── every plain border cell becomes the junction its neighbours call for
        for row in 1..=big_h {
            for col in 1..=big_w {
                let cur = cv.cell_at(row, col);
                if cur != CH_VAXIS && cur != CH_HAXIS {
                    continue;
                }

                let up = row > 1 && surf_vert(cv.cell_at(row - 1, col));
                let down = row < big_h && surf_vert(cv.cell_at(row + 1, col));
                let left = col > 1 && surf_horz(cv.cell_at(row, col - 1));
                let right = col < big_w && surf_horz(cv.cell_at(row, col + 1));

                let mut links: u8 = 0;
                if up {
                    links += 1;
                }
                if down {
                    links += 1;
                }
                if left {
                    links += 1;
                }
                if right {
                    links += 1;
                }
                if links < 2 {
                    continue;
                }

                if up && down && left && right {
                    cv.set_at(row, col, CH_CROSS);
                } else if up && down && right && !left {
                    cv.set_at(row, col, CH_TEE_RIGHT);
                } else if up && down && left && !right {
                    cv.set_at(row, col, CH_TEE_LEFT);
                } else if left && right && down && !up {
                    cv.set_at(row, col, CH_TEE_DOWN);
                } else if left && right && up && !down {
                    cv.set_at(row, col, CH_TEE_UP);
                } else if up && right && !down && !left {
                    cv.set_at(row, col, CH_BL);
                } else if up && left && !down && !right {
                    cv.set_at(row, col, CH_BR);
                } else if down && right && !up && !left {
                    cv.set_at(row, col, CH_TL);
                } else if down && left && !up && !right {
                    cv.set_at(row, col, CH_TR);
                }
            }
        }

        // ── and where an internal border still runs into a plain frame edge, tee it
        for j in 2..=big_w - 1 {
            if cv.cell_at(2, j) == CH_VAXIS {
                cv.set_at(1, j, CH_TEE_DOWN);
            }
            if cv.cell_at(big_h - 1, j) == CH_VAXIS {
                cv.set_at(big_h, j, CH_TEE_UP);
            }
        }
        for k in 2..=big_h - 1 {
            if cv.cell_at(k, 2) == CH_HAXIS {
                cv.set_at(k, 1, CH_TEE_RIGHT);
            }
            if cv.cell_at(k, big_w - 1) == CH_HAXIS {
                cv.set_at(k, big_w, CH_TEE_LEFT);
            }
        }
    }

    // ── the tile contents
    for r in &rects {
        let mut rh = r.h;
        let mut rv = r.v;
        if opts.show_borders != 0 {
            rh = addi(rh, 1)?;
            rv = addi(rv, 1)?;
        }
        let content_h = rh;
        let content_v = rv;
        let mut content_w = r.w;
        let mut content_ht = r.ht;
        if opts.show_borders != 0 {
            if addi(rh, r.w)? < big_w {
                content_w = subi(content_w, 1)?;
            }
            if addi(rv, r.ht)? < big_h {
                content_ht = subi(content_ht, 1)?;
            }
        }
        if content_w < 3 || content_ht < 1 {
            continue;
        }

        // the label
        let mut main: Vec<u8> = Vec::new();
        if opts.show_labels != 0 && !r.label.is_empty() {
            let cap = capitalised(r.label);
            main = surf_truncate(&cap, content_w, i64::from(opts.min_label_width))?;
        }

        // the value and the percentage, in that order, the percentage in brackets
        let mut vstr: Vec<u8> = Vec::new();
        if opts.show_values != 0 {
            vstr = fmt_num(r.value, 1).into_bytes();
        }
        let mut sub_txt: Vec<u8> = Vec::new();
        if opts.show_percent != 0 {
            let pct = fmt_num(if sum == 0.0 { 0.0 } else { (r.value / sum) * 100.0 }, 1);
            if !vstr.is_empty() {
                // DIVERGENCE (Zig line 2068): Zig answers the value alone when
                // "value (pct%)" passes its 160-byte buffer; the Rust answers it whole.
                sub_txt = vstr.clone();
                sub_txt.extend_from_slice(b" (");
                sub_txt.extend_from_slice(pct.as_bytes());
                sub_txt.extend_from_slice(b"%)");
            } else {
                // DIVERGENCE (Zig line 2070): Zig answers "" when "pct%" passes its
                // 160-byte buffer; the Rust answers it whole.
                sub_txt = pct.into_bytes();
                sub_txt.push(b'%');
            }
        } else if !vstr.is_empty() {
            sub_txt = vstr.clone();
        }
        if i64_len(cp_len(&sub_txt))? > content_w {
            if content_w > 3 {
                let head = cp_left(&sub_txt, usize_of(content_w - 1)?)?;
                // DIVERGENCE (Zig line 2078): Zig drops the full stop when the head is 320
                // bytes or more (its buffer); the Rust always marks the cut.
                let mut t = head.to_vec();
                t.push(b'.');
                sub_txt = t;
            } else {
                sub_txt = cp_left(&sub_txt, usize_of(content_w)?)?.to_vec();
            }
        }

        let main_len = cp_len(&main);
        let sub_len = cp_len(&sub_txt);
        let show_main = main_len > 0 && i64_len(main_len)? <= content_w;
        let show_sub = sub_len > 0 && i64_len(sub_len)? <= content_w;

        let mut lines: Vec<Vec<u8>> = Vec::new();
        if show_main && show_sub {
            if content_ht >= 2 {
                lines.push(main.clone());
                lines.push(sub_txt.clone());
            } else if content_w >= i64_len(add(add(main_len, sub_len)?, 1)?)? {
                // DIVERGENCE (Zig line 2100): Zig answers the label alone when
                // "label value" passes its 512-byte buffer; the Rust answers it whole.
                let mut joined = main.clone();
                joined.push(b' ');
                joined.extend_from_slice(&sub_txt);
                lines.push(joined);
            } else {
                // no room for both: the number wins when the caller asked for one
                lines.push(if opts.show_percent != 0 || opts.show_values != 0 { sub_txt.clone() } else { main.clone() });
            }
        } else if show_main {
            lines.push(main.clone());
        } else if show_sub {
            lines.push(sub_txt.clone());
        }
        if lines.is_empty() {
            continue;
        }
        let nlines = lines.len();

        // centred both ways, and never over a border: only BLANK cells are written
        let start_v = addi(content_v, 0i64.max(subi(content_ht, i64_len(nlines)?)?.div_euclid(2)))?;
        for (li, line) in lines.iter().enumerate() {
            let line_len = i64_len(cp_len(line))?;
            let cur_v = addi(start_v, i64_len(li)?)?;
            let center_h = addi(content_h, 0i64.max(subi(content_w, line_len)?.div_euclid(2)))?;
            if cur_v < content_v || cur_v >= addi(content_v, content_ht)? || cur_v < 1 || cur_v > big_h {
                continue;
            }
            let mut it = Utf8Iter::new(line);
            let mut jj: i64 = 0;
            while let Some(cp) = it.next_codepoint()? {
                let col = addi(center_h, jj)?;
                if col >= content_h && col < addi(content_h, content_w)? && col >= 1 && col <= big_w {
                    if cv.cell_at(cur_v, col) == SPACE {
                        cv.set_at(cur_v, col, cp);
                    }
                }
                jj = addi(jj, 1)?;
            }
        }
    }

    cv.to_string()
}

// ── tests: every Zig `test` block of plot.zig, then checks of the port's own choices ──

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected text of the Zig test whose `want` starts at plot.zig line 382.
    const WANT_382: &str = concat!(
        "▲           \n",
        "│    ██     \n",
        "│    ██     \n",
        "│    ██ ██  \n",
        "│    ██ ██  \n",
        "│ ██ ██ ██  \n",
        "│ ██ ██ ██  \n",
        "│ ██ ██ ██  \n",
        "╰──────────►\n",
        "  A  B  C   ",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 403.
    const WANT_403: &str = concat!(
        "▲        \n",
        "│    ██  \n",
        "│    ██  \n",
        "│    ██  \n",
        "│    ██  \n",
        "│ ██ ██  \n",
        "│ ██ ██  \n",
        "│ ██ ██  \n",
        "╰───────►\n",
        "  X  Y   ",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 657.
    const WANT_657: &str = concat!(
        "  ▲                   ",
        "\n",
        "A │ ▇▇▇▇▇▇▇▇          ",
        "\n",
        "B │ ▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇",
        "\n",
        "C │ ▇▇▇▇▇▇▇▇▇▇▇▇▇     ",
        "\n",
        "  ╰──────────────────►",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 981.
    const WANT_981: &str = concat!(
        "▲",
        "\n",
        "│",
        "\n",
        "│",
        "\n",
        "│           ██",
        "\n",
        "│      ██   ██   ██",
        "\n",
        "│ ██   ██   ██   ██   ██",
        "\n",
        "╰────────────────────────►",
        "\n",
        "   1   1.8  2.6  3.4  4.2",
        "\n",
        "  1.8  2.6  3.4  4.2   5",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 1270.
    const WANT_1270: &str = concat!(
        "▲                    ",
        "\n",
        "│        ██          ",
        "\n",
        "│        ██          ",
        "\n",
        "│ ██     ██          ",
        "\n",
        "│ ██     ██ ▒▒       ",
        "\n",
        "│ ██ ▒▒  ██ ▒▒       ",
        "\n",
        "│ ██ ▒▒  ██ ▒▒       ",
        "\n",
        "│ ██ ▒▒  ██ ▒▒       ",
        "\n",
        "╰───────────────────►",
        "\n",
        "   Q1     Q2         ",
        "\n",
        "                     ",
        "\n",
        "██ Sales   ▒▒ Costs  ",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 1590.
    const WANT_1590: &str = concat!(
        "   X",
        "\n",
        "   \u{25b2}",
        "\n",
        "   \u{2502}                                      ",
        "\n",
        " 6 \u{2524}                          \u{25cf}           ",
        "\n",
        "   \u{2502}                                      ",
        "\n",
        " 5 \u{2524}        \u{25cf}                 \u{25cf}           ",
        "\n",
        "   \u{2502}                                      ",
        "\n",
        " 4 \u{2524}        \u{25cf}        \u{25cf}                    ",
        "\n",
        " 3 \u{2524}                                   \u{25cf}  ",
        "\n",
        "   \u{2502}                                      ",
        "\n",
        " 2 \u{2524}                 \u{25cf}                    ",
        "\n",
        " 1 \u{2524}\u{25cf}                                     ",
        "\n",
        "   \u{2570}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{25ba} Y ",
        "\n",
        "    1       2        3        4        5  ",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2168.
    const WANT_2168: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}          Sales           \u{2502}   Dev     \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}        Marketing         \u{2502} Support   \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2187.
    const WANT_2187: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}          Alpha           \u{2502}   Beta    \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2206.
    const WANT_2206: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                   \u{2502}                  \u{2502}",
        "\n",
        "\u{2502}                   \u{2502}                  \u{2502}",
        "\n",
        "\u{2502}                   \u{2502}      Beta        \u{2502}",
        "\n",
        "\u{2502}                   \u{2502}                  \u{2502}",
        "\n",
        "\u{2502}      Alpha        \u{2502}                  \u{2502}",
        "\n",
        "\u{2502}                   \u{2502}                  \u{2502}",
        "\n",
        "\u{2502}                   \u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}                   \u{2502}      Gamma       \u{2502}",
        "\n",
        "\u{2502}                   \u{2502}                  \u{2502}",
        "\n",
        "\u{2502}                   \u{2502}                  \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2225.
    const WANT_2225: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{2502}       \u{2502}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{2502}       \u{2502}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{2502}  D    \u{2502}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{2502}       \u{2502}",
        "\n",
        "\u{2502}      A       \u{2502}   B     \u{2502} C   \u{2502}       \u{2502}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{2502}       \u{2502}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{2502}  E    \u{2502}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{2502}       \u{2502}",
        "\n",
        "\u{2502}              \u{2502}         \u{2502}     \u{2502}       \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2244.
    const WANT_2244: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}           \u{2502}              \u{2502}    \u{2502}      \u{2502}",
        "\n",
        "\u{2502}           \u{2502}     Bb       \u{2502}    \u{2502}      \u{2502}",
        "\n",
        "\u{2502}           \u{2502}              \u{2502}    \u{2502} Ee   \u{2502}",
        "\n",
        "\u{2502}           \u{2502}              \u{2502}    \u{2502}      \u{2502}",
        "\n",
        "\u{2502}    Aa     \u{2502}              \u{2502}Dd  \u{2502}      \u{2502}",
        "\n",
        "\u{2502}           \u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}    \u{2502}      \u{2502}",
        "\n",
        "\u{2502}           \u{2502}              \u{2502}    \u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}           \u{2502}     Cc       \u{2502}    \u{2502} Ff   \u{2502}",
        "\n",
        "\u{2502}           \u{2502}              \u{2502}    \u{2502}      \u{2502}",
        "\n",
        "\u{2502}           \u{2502}              \u{2502}    \u{2502}      \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2263.
    const WANT_2263: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2502}                 Only                 \u{2502}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2502}                                      \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2282.
    const WANT_2282: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}          Sales           \u{2502}   Dev     \u{2502}",
        "\n",
        "\u{2502}           45             \u{2502}    20     \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}        Marketing         \u{2502} Support   \u{2502}",
        "\n",
        "\u{2502}           25             \u{2502}    10     \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2301.
    const WANT_2301: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}          Sales           \u{2502}   Dev     \u{2502}",
        "\n",
        "\u{2502}           45%            \u{2502}   20%     \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}        Marketing         \u{2502} Support   \u{2502}",
        "\n",
        "\u{2502}           25%            \u{2502}   10%     \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2320.
    const WANT_2320: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}          Sales           \u{2502}   Dev     \u{2502}",
        "\n",
        "\u{2502}        45 (45%)          \u{2502} 20 (20%)  \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}        Marketing         \u{2502} Support   \u{2502}",
        "\n",
        "\u{2502}        25 (25%)          \u{2502} 10 (10%)  \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2339.
    const WANT_2339: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}          Sales           \u{2502}   Dev     \u{2502}",
        "\n",
        "\u{2502}      45.5 (45.5%)        \u{2502} 20 (20%)  \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}        Marketing         \u{2502} Support   \u{2502}",
        "\n",
        "\u{2502}      25.3 (25.3%)        \u{2502}9.3 (9.3%) \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2358.
    const WANT_2358: &str = concat!(
        "                                        ",
        "\n",
        "                                        ",
        "\n",
        "                                        ",
        "\n",
        "           Sales                Dev     ",
        "\n",
        "                                        ",
        "\n",
        "                                        ",
        "\n",
        "                                        ",
        "\n",
        "                                        ",
        "\n",
        "                                        ",
        "\n",
        "         Marketing            Support   ",
        "\n",
        "                                        ",
        "\n",
        "                                        ",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2377.
    const WANT_2377: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}           45             \u{2502}    20     \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}           25             \u{2502}    10     \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2396.
    const WANT_2396: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502} Internationaloperations  \u{2502}   Dev     \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}        Marketing         \u{2502} Support   \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2502}                          \u{2502}           \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    /// The expected text of the Zig test whose `want` starts at plot.zig line 2415.
    const WANT_2415: &str = concat!(
        "\u{256d}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256e}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                 Sales                  \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}      Dev        \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{251c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2524}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}               Marketing                \u{2502}    Support      \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2502}                                        \u{2502}                 \u{2502}",
        "\n",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
    );

    fn rows_of(s: &[u8]) -> Vec<&[u8]> {
        s.split(|&b| b == b'\n').collect()
    }

    fn count_cp(s: &[u8]) -> usize {
        std::str::from_utf8(s).expect("valid UTF-8").chars().count()
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    fn expect_text(want: &str, got: &[u8]) {
        assert!(
            got == want.as_bytes(),
            "\n--- want ---\n{}\n--- got ---\n{}\n",
            want,
            String::from_utf8_lossy(got)
        );
    }

    // Zig line 374
    #[test]
    fn a_bar_plot_renders_exactly_what_the_ring_implementation_rendered() {
        let vals = [3.0, 7.0, 5.0];
        let out = render_bar(&vals, b"A\nB\nC", BarOptions::default()).unwrap();
        expect_text(WANT_382, &out);
    }

    // Zig line 396
    #[test]
    fn a_bar_is_ceiled_to_its_share_never_rounded_down() {
        let vals = [100.0, 300.0];
        let out = render_bar(&vals, b"X\nY", BarOptions::default()).unwrap();
        expect_text(WANT_403, &out);
    }

    // Zig line 417
    #[test]
    fn the_canvas_counts_codepoints_not_bytes() {
        let vals = [1.0, 1.0];
        let out = render_bar(&vals, b"aa\nbb", BarOptions { height: 1, ..Default::default() }).unwrap();
        let mut first: Option<usize> = None;
        for line in rows_of(&out) {
            let len = count_cp(line);
            match first {
                Some(f) => assert_eq!(f, len),
                None => first = Some(len),
            }
        }
        assert!(first.is_some());
    }

    // Zig line 434
    #[test]
    fn hiding_a_part_removes_its_row_or_column_rather_than_blanking_it() {
        let vals = [2.0, 4.0];
        let full = render_bar(&vals, b"a\nb", BarOptions { height: 3, ..Default::default() }).unwrap();
        let noaxis = render_bar(
            &vals,
            b"a\nb",
            BarOptions { height: 3, show_v_axis: 0, show_h_axis: 0, show_labels: 0, ..Default::default() },
        )
        .unwrap();
        assert!(noaxis.len() < full.len());
        assert_eq!(rows_of(&noaxis).len(), 3); // bars only
    }

    // Zig line 456
    #[test]
    fn values_and_percentages_widen_the_column_that_needs_it() {
        let vals = [100.0, 300.0];
        let withv = render_bar(&vals, b"a\nb", BarOptions { height: 2, show_values: 1, ..Default::default() }).unwrap();
        assert!(contains(&withv, b"100"));
        assert!(contains(&withv, b"300"));

        let withp = render_bar(&vals, b"a\nb", BarOptions { height: 2, show_percent: 1, ..Default::default() }).unwrap();
        assert!(contains(&withp, b"25.0%"));
        assert!(contains(&withp, b"75.0%"));
    }

    // Zig line 473
    #[test]
    fn a_positive_value_is_never_rendered_as_nothing() {
        let vals = [1.0, 1000.0];
        let out = render_bar(&vals, b"a\nb", BarOptions { height: 5, ..Default::default() }).unwrap();
        let block = "\u{2588}".as_bytes();
        let mut count = 0;
        let mut i = 0;
        while let Some(p) = out[i..].windows(block.len()).position(|w| w == block) {
            count += 1;
            i += p + 1;
        }
        // the tall bar is 5 rows x 2 cells, the short one at least 1 row x 2 cells
        assert!(count >= 12);
    }

    // Zig line 648
    #[test]
    fn a_horizontal_bar_plot_renders_exactly_what_the_ring_implementation_rendered() {
        let vals = [3.0, 7.0, 5.0];
        let out = render_hbar(&vals, b"A\nB\nC", HBarOptions::default()).unwrap();
        expect_text(WANT_657, &out);
    }

    // Zig line 727
    #[test]
    fn binning_counts_every_value_exactly_once_maximum_included() {
        let vals = [1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 4.0, 5.0];
        let mut edges = [0.0f64; 32];
        let mut counts = [0u32; 32];
        let nb = bin_values(&vals, 0, &mut edges, &mut counts).unwrap();

        // Sturges on 9 samples: ceil(1 + log2(9)) = ceil(4.17) = 5, and the floor is 5
        assert_eq!(nb, 5);
        assert!((edges[0] - 1.0).abs() <= 1e-12);
        assert!((edges[nb] - 5.0).abs() <= 1e-12);

        let total: u32 = counts[..nb].iter().sum();
        assert_eq!(total, 9);
        assert!(counts[nb - 1] >= 1); // the 5 landed somewhere
    }

    // Zig line 746
    #[test]
    fn an_explicit_bin_count_overrides_sturges_and_a_flat_sample_still_bins() {
        let vals = [10.0, 20.0, 30.0, 40.0];
        let mut edges = [0.0f64; 32];
        let mut counts = [0u32; 32];
        assert_eq!(bin_values(&vals, 2, &mut edges, &mut counts).unwrap(), 2);
        assert_eq!(counts[0], 2);
        assert_eq!(counts[1], 2);

        // a sample with NO SPREAD
        let flat = [7.0, 7.0, 7.0];
        let nb = bin_values(&flat, 3, &mut edges, &mut counts).unwrap();
        assert_eq!(nb, 3);
        assert!((edges[0] - 7.0).abs() <= 1e-12);
        assert!((edges[nb] - 8.0).abs() <= 1e-12);
        assert_eq!(counts[0], 3);
    }

    // Zig line 971
    #[test]
    fn a_histogram_renders_exactly_what_the_ring_implementation_rendered() {
        let counts = [1u32, 2, 3, 2, 1];
        let edges = [1.0, 1.8, 2.6, 3.4000000000000004, 4.2, 5.0];
        let out = render_histogram(&counts, &edges, HistOptions::default()).unwrap();
        expect_text(WANT_981, &out);
        // and the float artefact never reaches a label
        assert!(!contains(&out, b"3.40000"));
    }

    // Zig line 997
    #[test]
    fn a_frequency_of_two_draws_two_rows_until_the_counts_outgrow_the_space() {
        let small = [1u32, 3, 2];
        let e3 = [0.0, 1.0, 2.0, 3.0];
        let a = render_histogram(&small, &e3, HistOptions::default()).unwrap();
        // tallest bar 3 -> required 3 + 2 + 2 = 7, plus two label rows = 9
        assert_eq!(rows_of(&a).len(), 9);

        let big = [10u32, 100, 40];
        let b = render_histogram(&big, &e3, HistOptions::default()).unwrap();
        assert!(rows_of(&b).len() < 20);
    }

    // Zig line 1021
    #[test]
    fn bin_labels_compact_only_when_they_need_to() {
        assert_eq!(bin_label(1.0), "1");
        assert_eq!(bin_label(1.8), "1.8");
        assert_eq!(bin_label(3.4000000000000004), "3.4");
        assert_eq!(bin_label(5.0), "5");
        assert_eq!(bin_label(1200.0), "1.2K");
        assert_eq!(bin_label(2000.0), "2K");
        assert_eq!(bin_label(2666.6666), "2.7K");
        assert_eq!(bin_label(1234567.0), "1.2M");
        assert_eq!(bin_label(1000000000.0), "1B");
    }

    // Zig line 1261
    #[test]
    fn a_grouped_bar_plot_renders_exactly_what_the_ring_implementation_rendered() {
        let vals = [25.0, 35.0, 15.0, 20.0];
        let out = render_mbar(&vals, 2, 2, b"Sales\nCosts", b"Q1\nQ2", MBarOptions::default(), b"").unwrap();
        expect_text(WANT_1270, &out);
    }

    // Zig line 1286
    #[test]
    fn the_legend_can_decide_the_width_and_each_series_gets_its_own_glyph() {
        let one = [25.0, 35.0];
        let a = render_mbar(&one, 1, 2, b"Sales", b"Q1\nQ2", MBarOptions::default(), b"").unwrap();
        assert_eq!(cp_len(rows_of(&a)[0]), 10);

        let three = [25.0, 35.0, 30.0, 15.0, 20.0, 18.0, 10.0, 15.0, 12.0];
        let b = render_mbar(&three, 3, 3, b"Sales\nCosts\nProfit", b"Q1\nQ2\nQ3", MBarOptions::default(), b"").unwrap();
        assert_eq!(cp_len(rows_of(&b)[0]), 33);
        assert!(contains(&b, "\u{2588}".as_bytes()));
        assert!(contains(&b, "\u{2592}".as_bytes()));
        assert!(contains(&b, "\u{2593}".as_bytes()));
    }

    // Zig line 1575
    #[test]
    fn a_scatter_plot_renders_exactly_what_the_ring_implementation_rendered() {
        let hs = [1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 5.0];
        let vs = [1.0, 5.0, 4.0, 2.0, 4.0, 5.0, 6.0, 3.0];
        let out = render_scatter(&hs, &vs, ScatterOptions::default()).unwrap();
        expect_text(WANT_1590, &out);
    }

    // ── SURFACE PARITY (Zig line 2138) ──

    const SF_D4: [f64; 4] = [45.0, 25.0, 20.0, 10.0];
    const SF_D4_L: &[u8] = b"sales\nmarketing\ndev\nsupport";
    const SF_TWO: [f64; 2] = [70.0, 30.0];
    const SF_TWO_L: &[u8] = b"alpha\nbeta";
    const SF_THREE: [f64; 3] = [50.0, 30.0, 20.0];
    const SF_THREE_L: &[u8] = b"alpha\nbeta\ngamma";
    const SF_FIVE: [f64; 5] = [40.0, 25.0, 15.0, 12.0, 8.0];
    const SF_FIVE_L: &[u8] = b"a\nb\nc\nd\ne";
    const SF_SIX: [f64; 6] = [30.0, 22.0, 18.0, 14.0, 10.0, 6.0];
    const SF_SIX_L: &[u8] = b"aa\nbb\ncc\ndd\nee\nff";
    const SF_ONE: [f64; 1] = [99.0];
    const SF_ONE_L: &[u8] = b"only";
    const SF_FRAC: [f64; 4] = [45.5, 25.25, 20.0, 9.25];
    const SF_LONG: [f64; 4] = [45.0, 25.0, 20.0, 10.0];
    const SF_LONG_L: &[u8] = b"internationaloperations\nmarketing\ndev\nsupport";

    // Zig line 2164
    #[test]
    fn surface_four_tiles() {
        let out = render_surface(&SF_D4, SF_D4_L, SurfaceOptions::default()).unwrap();
        expect_text(WANT_2168, &out);
    }

    // Zig line 2183
    #[test]
    fn surface_two_tiles() {
        let out = render_surface(&SF_TWO, SF_TWO_L, SurfaceOptions::default()).unwrap();
        expect_text(WANT_2187, &out);
    }

    // Zig line 2202
    #[test]
    fn surface_three_tiles() {
        let out = render_surface(&SF_THREE, SF_THREE_L, SurfaceOptions::default()).unwrap();
        expect_text(WANT_2206, &out);
    }

    // Zig line 2221
    #[test]
    fn surface_five_tiles_the_recursive_split() {
        let out = render_surface(&SF_FIVE, SF_FIVE_L, SurfaceOptions::default()).unwrap();
        expect_text(WANT_2225, &out);
    }

    // Zig line 2240
    #[test]
    fn surface_six_tiles() {
        let out = render_surface(&SF_SIX, SF_SIX_L, SurfaceOptions::default()).unwrap();
        expect_text(WANT_2244, &out);
    }

    // Zig line 2259
    #[test]
    fn surface_one_tile_fills_the_frame() {
        let out = render_surface(&SF_ONE, SF_ONE_L, SurfaceOptions::default()).unwrap();
        expect_text(WANT_2263, &out);
    }

    // Zig line 2278
    #[test]
    fn surface_values_under_the_labels() {
        let out = render_surface(&SF_D4, SF_D4_L, SurfaceOptions { show_values: 1, ..Default::default() }).unwrap();
        expect_text(WANT_2282, &out);
    }

    // Zig line 2297
    #[test]
    fn surface_percentages_under_the_labels() {
        let out = render_surface(&SF_D4, SF_D4_L, SurfaceOptions { show_percent: 1, ..Default::default() }).unwrap();
        expect_text(WANT_2301, &out);
    }

    // Zig line 2316
    #[test]
    fn surface_value_and_percentage_together() {
        let out = render_surface(
            &SF_D4,
            SF_D4_L,
            SurfaceOptions { show_values: 1, show_percent: 1, ..Default::default() },
        )
        .unwrap();
        expect_text(WANT_2320, &out);
    }

    // Zig line 2335
    #[test]
    fn surface_fractional_values_round_to_one_place() {
        let out = render_surface(
            &SF_FRAC,
            SF_D4_L,
            SurfaceOptions { show_values: 1, show_percent: 1, ..Default::default() },
        )
        .unwrap();
        expect_text(WANT_2339, &out);
    }

    // Zig line 2354
    #[test]
    fn surface_no_borders() {
        let out = render_surface(&SF_D4, SF_D4_L, SurfaceOptions { show_borders: 0, ..Default::default() }).unwrap();
        expect_text(WANT_2358, &out);
    }

    // Zig line 2373
    #[test]
    fn surface_no_labels() {
        let out = render_surface(
            &SF_D4,
            SF_D4_L,
            SurfaceOptions { show_labels: 0, show_values: 1, ..Default::default() },
        )
        .unwrap();
        expect_text(WANT_2377, &out);
    }

    // Zig line 2392
    #[test]
    fn surface_a_label_too_long_for_its_tile() {
        let out = render_surface(&SF_LONG, SF_LONG_L, SurfaceOptions::default()).unwrap();
        expect_text(WANT_2396, &out);
    }

    // Zig line 2411
    #[test]
    fn surface_a_larger_canvas() {
        let out = render_surface(&SF_D4, SF_D4_L, SurfaceOptions { width: 60, height: 20, ..Default::default() }).unwrap();
        expect_text(WANT_2415, &out);
    }

    // ── not ported from Zig: checks of the port's own choices ──

    // `{d:.1}` rounds half-up on the SHORTEST digits (fmt/float.zig round), so 0.25 is
    // "0.3" where a correctly rounded formatter says "0.2"; -0.0 keeps its sign.
    #[test]
    fn port_check_zig_fixed_precision_formatting() {
        assert_eq!(zig_decimal_fixed(25.0, 1), "25.0");
        assert_eq!(zig_decimal_fixed(0.0, 1), "0.0");
        assert_eq!(zig_decimal_fixed(-0.0, 1), "-0.0");
        assert_eq!(zig_decimal_fixed(33.3, 1), "33.3");
        assert_eq!(zig_decimal_fixed(0.25, 1), "0.3");
        assert_eq!(zig_decimal_fixed(0.05, 1), "0.1");
        assert_eq!(zig_decimal_fixed(0.04, 1), "0.0");
        assert_eq!(zig_decimal_fixed(9.96, 1), "10.0");
        assert_eq!(zig_decimal_fixed(2.675, 2), "2.68");
        assert_eq!(zig_decimal_fixed(1e21, 1), "1000000000000000000000.0");
        assert_eq!(zig_decimal_fixed(0.0051, 1), "0.0");
        assert_eq!(zig_decimal_fixed(12.5, 0), "13");
        assert_eq!(zig_decimal_fixed(f64::NAN, 1), "nan");
        assert_eq!(zig_decimal_fixed(f64::NEG_INFINITY, 1), "-inf");
        assert_eq!(fmt_pct(25.0), "25.0%");
        assert_eq!(fmt_num(-0.0, 1), "0");
    }

    #[test]
    fn port_check_pow_and_round() {
        assert_eq!(zig_pow10(0), 1.0);
        assert_eq!(zig_pow10(1), 10.0);
        assert_eq!(zig_pow10(2), 100.0);
        assert_eq!(zig_pow10(22), 1e22);
        assert!(zig_pow10(400).is_infinite());
        assert_eq!(plot_round(2.45, 1), 2.5);
        assert_eq!(plot_round(-2.45, 1), -2.5);
    }

    // Where Zig's ReleaseSafe build stops the host, the Rust answers Err.
    #[test]
    fn port_check_host_stops_answer_err() {
        // a negative mean under SetShowAverage: @intFromFloat of a negative into usize
        let r = render_bar(&[5.0, -100.0], b"", BarOptions { show_average: 1, ..Default::default() });
        assert_eq!(r, Err(PlotError::OutOfRange));
        // the average line at height 0: `ah - 1` underflows
        let r = render_bar(&[5.0], b"", BarOptions { show_average: 1, height: 0, ..Default::default() });
        assert_eq!(r, Err(PlotError::OutOfRange));
        // an infinite value: inf / inf is NaN under @intFromFloat
        let r = render_bar(&[1.0, f64::INFINITY], b"", BarOptions::default());
        assert_eq!(r, Err(PlotError::OutOfRange));
        // a label that is not UTF-8 reaches putText
        let r = render_bar(&[1.0], b"\xFFx", BarOptions::default());
        assert_eq!(r, Err(PlotError::InvalidUtf8));
        // ... but not when labels are hidden: cpLen counts its bytes and nothing decodes it
        assert!(render_bar(&[1.0], b"\xFFx", BarOptions { show_labels: 0, ..Default::default() }).is_ok());
        // a horizontal plot of width 0: `bars_end - bars_start` underflows
        let r = render_hbar(&[1.0], b"", HBarOptions { width: 0, ..Default::default() });
        assert_eq!(r, Err(PlotError::OutOfRange));
        // a histogram of height 1: `est - 1 - 1` underflows a u32
        let r = render_histogram(&[1], &[0.0, 1.0], HistOptions { height: 1, ..Default::default() });
        assert_eq!(r, Err(PlotError::OutOfRange));
        // NaN in a sample with a spread
        let mut e = [0.0f64; 8];
        let mut c = [0u32; 8];
        assert_eq!(bin_values(&[1.0, f64::NAN, 3.0], 2, &mut e, &mut c), Err(PlotError::OutOfRange));
        // NaN on a scatter axis that has a spread
        let r = render_scatter(&[1.0, 2.0, 3.0], &[1.0, f64::NAN, 3.0], ScatterOptions::default());
        assert_eq!(r, Err(PlotError::OutOfRange));
        // the shape checks are Zig's
        assert_eq!(render_bar(&[], b"", BarOptions::default()), Err(PlotError::BadShape));
        assert_eq!(render_mbar(&[1.0], 2, 1, b"", b"", MBarOptions::default(), b""), Err(PlotError::BadShape));
    }

    // The fixed-buffer cases answer the text whole.
    #[test]
    fn port_check_fixed_buffers_answer_whole_text() {
        // Zig's 63-byte binLabel buffer would answer "B"
        let label = bin_label(1e80);
        assert!(label.ends_with('B') && label.len() > 63);
        // Zig's 64-byte fmtNum buffer would answer ""
        assert!(fmt_num(1e70, 1).len() > 64);
    }

    // A surrogate half chosen as a glyph: Zig's toString cannot encode it and appends one
    // byte of its encode buffer -- 0xAA before anything was encoded, else the first byte
    // of the last cell encoded.
    #[test]
    fn port_check_unencodable_glyph_bytes() {
        let out = render_bar(
            &[1.0],
            b"",
            BarOptions { height: 1, show_v_axis: 0, show_h_axis: 0, show_labels: 0, bar_char: 0xD800, ..Default::default() },
        )
        .unwrap();
        // one row: width = bar 2 + 2 = 4 cells: two unencodable bar cells, two spaces
        assert_eq!(out, vec![0xAA, 0xAA, b' ', b' ']);
        // two rows: the top row 'A' 'A' ' ' ' ' is encoded first, so the bottom row's
        // unencodable cells each append the first byte of the last cell encoded -- a space
        let out = render_bar(
            &[1.0],
            b"",
            BarOptions { height: 2, show_v_axis: 0, show_h_axis: 0, show_labels: 0, bar_char: 0xD800, top_char: 0x41, ..Default::default() },
        )
        .unwrap();
        assert_eq!(out, b"AA  \n    ".to_vec());
    }
}
}
