//! The orthogonal Schur decomposition and the functions of a general (non-symmetric) real matrix, ported from
//! engine/src/eigen_general.zig (stzlib 9f08c4dec): the parts the bridge reaches -- Householder reduction to
//! Hessenberg form, the Francis double-shift QR with the transformation accumulated, the Schur inverse, the square
//! root by the Parlett block recurrence, the exponential (Pade 6,6 with scaling and squaring), the logarithm (inverse
//! scaling and squaring), the general power, and the circular and hyperbolic families with their inverses.
//!
//! The QR iteration is the Zig's `hqrShared` with accumulation on, the only way the bridge calls it (through
//! `schur`). Its eigenvalue output is not kept: no caller reads it. The eigenvector pipeline of eigen_general.zig
//! (balance, elimination Hessenberg, back-substitution) has no name in the bridge and is not ported.

use crate::linalg;
use crate::zmath;

/// Why a matrix function has no real answer.
#[derive(Debug)]
pub enum FunErr {
    NoRealResult,
    Singular,
    DidNotConverge,
}

type Res = Result<(), FunErr>;

/// A = Q T Q': Q orthogonal, T quasi-upper-triangular.
pub struct Schur {
    pub q: Vec<f64>,
    pub t: Vec<f64>,
}

/// An index the Zig reads through @intCast: a negative one stops the Zig host, and panics here.
fn ix(v: i64) -> usize {
    usize::try_from(v).expect("a negative index in the QR iteration")
}

/// Householder reduction to upper Hessenberg form, accumulating the orthogonal transform (orthes/ortran).
fn hessenberg_orthogonal(a: &mut [f64], n: usize, q: &mut [f64], v: &mut [f64]) {
    q.fill(0.0);
    for i in 0..n {
        q[i * n + i] = 1.0;
    }
    if n < 3 {
        return;
    }
    let mut k = 1;
    while k + 1 < n {
        let mut norm: f64 = 0.0;
        for i in k..n {
            norm += a[i * n + (k - 1)] * a[i * n + (k - 1)];
        }
        norm = norm.sqrt();
        if norm == 0.0 {
            v[k..n].fill(0.0);
            k += 1;
            continue;
        }
        if a[k * n + (k - 1)] < 0.0 {
            norm = -norm;
        }
        for i in k..n {
            v[i] = a[i * n + (k - 1)];
        }
        v[k] += norm;

        let mut vnorm: f64 = 0.0;
        for i in k..n {
            vnorm += v[i] * v[i];
        }
        if vnorm == 0.0 {
            k += 1;
            continue;
        }

        // A <- H A
        for j in 0..n {
            let mut dot: f64 = 0.0;
            for i in k..n {
                dot += v[i] * a[i * n + j];
            }
            let f = 2.0 * dot / vnorm;
            for i in k..n {
                a[i * n + j] -= f * v[i];
            }
        }
        // A <- A H
        for i in 0..n {
            let mut dot: f64 = 0.0;
            for j in k..n {
                dot += a[i * n + j] * v[j];
            }
            let f = 2.0 * dot / vnorm;
            for j in k..n {
                a[i * n + j] -= f * v[j];
            }
        }
        // Q <- Q H
        for i in 0..n {
            let mut dot: f64 = 0.0;
            for j in k..n {
                dot += q[i * n + j] * v[j];
            }
            let f = 2.0 * dot / vnorm;
            for j in k..n {
                q[i * n + j] -= f * v[j];
            }
        }
        k += 1;
    }
}

fn clear_below_hessenberg(a: &mut [f64], n: usize) {
    for r in 2..n {
        for c in 0..r - 1 {
            a[r * n + c] = 0.0;
        }
    }
}

/// The Francis double-shift QR of hqrShared, with the transformation accumulated into `z`: `a` ends as the real
/// Schur form T, and `z` as the product of every transformation.
fn hqr(a: &mut [f64], n: usize, z: &mut [f64]) -> Res {
    let mut anorm: f64 = 0.0;
    for i in 0..n {
        let j0 = if i >= 1 { i - 1 } else { 0 };
        for j in j0..n {
            anorm += a[i * n + j].abs();
        }
    }
    if anorm == 0.0 {
        anorm = 1.0;
    }

    let mut nn: i64 = i64::try_from(n).expect("a matrix order past i64") - 1;
    let mut t: f64 = 0.0;
    while nn >= 0 {
        let mut its: usize = 0;
        loop {
            let mut l = nn;
            while l >= 1 {
                let ll = ix(l);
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

            let un = ix(nn);
            let mut x = a[un * n + un];
            if l == nn {
                // one real eigenvalue, x + t
                a[un * n + un] = x + t;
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
                    // a real pair: the 2x2 block is rotated to upper triangular
                    zz = p + (if p >= 0.0 { zz } else { -zz });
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
                        let zt = z[i * n + un1];
                        z[i * n + un1] = qn * zt + pn * z[i * n + un];
                        z[i * n + un] = qn * z[i * n + un] - pn * zt;
                    }
                }
                // a complex pair stays a 2x2 block; only its eigenvalues were written, and nothing reads them
                nn -= 2;
                break;
            }

            if its == 30 {
                return Err(FunErr::DidNotConverge);
            }
            if its == 10 || its == 20 {
                // the exceptional shift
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
            let mut p: f64 = 0.0;
            let mut q: f64 = 0.0;
            let mut r: f64 = 0.0;
            while m >= l {
                let um = ix(m);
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

            let mut i = m + 2;
            while i <= nn {
                let ui = ix(i);
                a[ui * n + (ui - 2)] = 0.0;
                if i != m + 2 {
                    a[ui * n + (ui - 3)] = 0.0;
                }
                i += 1;
            }

            let mut k = m;
            while k <= nn - 1 {
                let uk = ix(k);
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

                // the row update runs to the end of the matrix: the Schur form's upper-right block is the answer
                for j in uk..n {
                    let mut pp = a[uk * n + j] + q * a[(uk + 1) * n + j];
                    if k != nn - 1 {
                        pp += r * a[(uk + 2) * n + j];
                        a[(uk + 2) * n + j] -= pp * pz;
                    }
                    a[(uk + 1) * n + j] -= pp * py;
                    a[uk * n + j] -= pp * px;
                }
                let mmin = if uk + 3 < n { uk + 3 } else { n - 1 };
                for i in 0..=mmin {
                    let mut pp = px * a[i * n + uk] + py * a[i * n + (uk + 1)];
                    if k != nn - 1 {
                        pp += pz * a[i * n + (uk + 2)];
                        a[i * n + (uk + 2)] -= pp * r;
                    }
                    a[i * n + (uk + 1)] -= pp * q;
                    a[i * n + uk] -= pp;
                }
                for i in 0..n {
                    let mut pp = px * z[i * n + uk] + py * z[i * n + (uk + 1)];
                    if k != nn - 1 {
                        pp += pz * z[i * n + (uk + 2)];
                        z[i * n + (uk + 2)] -= pp * r;
                    }
                    z[i * n + (uk + 1)] -= pp * q;
                    z[i * n + uk] -= pp;
                }
                k += 1;
            }
        }
    }
    Ok(())
}

/// A = Q T Q' with Q orthogonal; `data` is not modified. No balancing: it would break the orthogonality.
pub fn schur(data: &[f64], n: usize) -> Result<Schur, FunErr> {
    let mut t = data[..n * n].to_vec();
    let mut q = vec![0.0; n * n];
    let mut v = vec![0.0; n];
    hessenberg_orthogonal(&mut t, n, &mut q, &mut v);
    clear_below_hessenberg(&mut t, n);
    hqr(&mut t, n, &mut q)?;
    Ok(Schur { q, t })
}

/// Solve T x = b for a quasi-upper-triangular T, solving each 2x2 block as a pair.
fn quasi_triangular_solve(t: &[f64], n: usize, b: &[f64], x: &mut [f64], tol: f64) -> bool {
    x[..n].copy_from_slice(&b[..n]);
    let mut i = n;
    while i > 0 {
        let k = i - 1;
        let two_by_two = k > 0 && t[k * n + (k - 1)].abs() > tol;
        if two_by_two {
            let p = k - 1;
            let mut b0 = x[p];
            let mut b1 = x[k];
            for j in k + 1..n {
                b0 -= t[p * n + j] * x[j];
                b1 -= t[k * n + j] * x[j];
            }
            let a11 = t[p * n + p];
            let a12 = t[p * n + k];
            let a21 = t[k * n + p];
            let a22 = t[k * n + k];
            let det = a11 * a22 - a12 * a21;
            if det.abs() <= tol {
                return false;
            }
            x[p] = (b0 * a22 - a12 * b1) / det;
            x[k] = (a11 * b1 - b0 * a21) / det;
            i -= 2;
        } else {
            let mut acc = x[k];
            for j in k + 1..n {
                acc -= t[k * n + j] * x[j];
            }
            if t[k * n + k].abs() <= tol {
                return false;
            }
            x[k] = acc / t[k * n + k];
            i -= 1;
        }
    }
    true
}

/// A^-1 = Q T^-1 Q'; false when T has a negligible pivot.
pub fn schur_inverse(data: &[f64], n: usize, out: &mut [f64]) -> Result<bool, FunErr> {
    if n == 0 {
        return Ok(false);
    }
    let d = schur(data, n)?;
    let mut largest: f64 = 0.0;
    for &v in &d.t {
        largest = largest.max(v.abs());
    }
    // @floatFromInt
    let tol = 1e-12 * largest * n as f64;
    let mut col = vec![0.0; n];
    let mut y = vec![0.0; n * n];
    let mut rhs = vec![0.0; n];
    for j in 0..n {
        for i in 0..n {
            rhs[i] = d.q[j * n + i];
        }
        if !quasi_triangular_solve(&d.t, n, &rhs, &mut col, tol) {
            return Ok(false);
        }
        for i in 0..n {
            y[i * n + j] = col[i];
        }
    }
    for i in 0..n {
        for j in 0..n {
            let mut acc: f64 = 0.0;
            for t in 0..n {
                acc += d.q[i * n + t] * y[t * n + j];
            }
            out[i * n + j] = acc;
        }
    }
    Ok(true)
}

/// The square root of a 2x2 block with a complex conjugate pair; false when the pair is real.
fn sqrt_2x2(b: [f64; 4], out: &mut [f64; 4]) -> bool {
    let p = (b[0] + b[3]) / 2.0;
    let q = b[1];
    let r = b[2];
    let disc = q * r + ((b[0] - b[3]) / 2.0) * ((b[0] - b[3]) / 2.0);
    if disc >= 0.0 {
        return false;
    }
    let s = (-disc).sqrt();
    let modulus = (p * p + s * s).sqrt();
    let u = ((modulus + p) / 2.0).sqrt();
    if u == 0.0 {
        return false;
    }
    let v = s / (2.0 * u);
    let k = v / s;
    out[0] = u + k * (b[0] - p);
    out[1] = k * q;
    out[2] = k * r;
    out[3] = u + k * (b[3] - p);
    true
}

/// Fii Z - Z Fjj = C for blocks of order 1 or 2, as a dense system of at most four unknowns.
fn sylvester_small(fii: &[f64], ni: usize, fjj: &[f64], nj: usize, c: &[f64], z: &mut [f64]) -> bool {
    let dim = ni * nj;
    let mut m = vec![0.0; dim * dim];
    let mut rhs = vec![0.0; dim];
    for a in 0..ni {
        for b in 0..nj {
            let row = a * nj + b;
            rhs[row] = c[a * nj + b];
            for k in 0..ni {
                m[row * dim + (k * nj + b)] += fii[a * ni + k];
            }
            for k in 0..nj {
                m[row * dim + (a * nj + k)] -= fjj[k * nj + b];
            }
        }
    }
    linalg::solve(&m, dim, &rhs, z)
}

/// sqrt(T) for a quasi-upper-triangular T: diagonal blocks directly, the rest by the block recurrence.
fn sqrt_quasi_triangular(t: &[f64], n: usize, f: &mut [f64]) -> Res {
    f.fill(0.0);
    let mut starts = vec![0usize; n + 1];
    let mut nb = 0;
    let mut i = 0;
    let mut largest: f64 = 0.0;
    for &v in t {
        largest = largest.max(v.abs());
    }
    // @floatFromInt
    let tol = 1e-12 * largest * n as f64;
    while i < n {
        starts[nb] = i;
        nb += 1;
        if i + 1 < n && t[(i + 1) * n + i].abs() > tol {
            i += 2;
        } else {
            i += 1;
        }
    }
    starts[nb] = n;

    for b in 0..nb {
        let sbeg = starts[b];
        let sz = starts[b + 1] - sbeg;
        if sz == 1 {
            let v = t[sbeg * n + sbeg];
            if v < -tol {
                return Err(FunErr::NoRealResult);
            }
            f[sbeg * n + sbeg] = v.max(0.0).sqrt();
        } else {
            let blk = [t[sbeg * n + sbeg], t[sbeg * n + (sbeg + 1)], t[(sbeg + 1) * n + sbeg], t[(sbeg + 1) * n + (sbeg + 1)]];
            let mut out = [0.0; 4];
            if !sqrt_2x2(blk, &mut out) {
                return Err(FunErr::NoRealResult);
            }
            f[sbeg * n + sbeg] = out[0];
            f[sbeg * n + (sbeg + 1)] = out[1];
            f[(sbeg + 1) * n + sbeg] = out[2];
            f[(sbeg + 1) * n + (sbeg + 1)] = out[3];
        }
    }

    for d in 1..nb {
        let mut bi = 0;
        while bi + d < nb {
            let bj = bi + d;
            let ibeg = starts[bi];
            let ni = starts[bi + 1] - ibeg;
            let jbeg = starts[bj];
            let nj = starts[bj + 1] - jbeg;

            let mut c = vec![0.0; ni * nj];
            for a in 0..ni {
                for b in 0..nj {
                    c[a * nj + b] = t[(ibeg + a) * n + (jbeg + b)];
                }
            }
            for bk in bi + 1..bj {
                let kbeg = starts[bk];
                let nk = starts[bk + 1] - kbeg;
                for a in 0..ni {
                    for b in 0..nj {
                        let mut acc: f64 = 0.0;
                        for kk in 0..nk {
                            acc += f[(ibeg + a) * n + (kbeg + kk)] * f[(kbeg + kk) * n + (jbeg + b)];
                        }
                        c[a * nj + b] -= acc;
                    }
                }
            }

            let mut fii = vec![0.0; ni * ni];
            for a in 0..ni {
                for b in 0..ni {
                    fii[a * ni + b] = f[(ibeg + a) * n + (ibeg + b)];
                }
            }
            let mut fjj = vec![0.0; nj * nj];
            for a in 0..nj {
                for b in 0..nj {
                    fjj[a * nj + b] = f[(jbeg + a) * n + (jbeg + b)];
                }
            }
            let mut z = vec![0.0; ni * nj];
            // Fii Z + Z Fjj = C: the Sylvester form with Fjj negated
            let neg: Vec<f64> = fjj.iter().map(|v| -v).collect();
            if !sylvester_small(&fii, ni, &neg, nj, &c, &mut z) {
                return Err(FunErr::Singular);
            }
            for a in 0..ni {
                for b in 0..nj {
                    f[(ibeg + a) * n + (jbeg + b)] = z[a * nj + b];
                }
            }
            bi += 1;
        }
    }
    Ok(())
}

/// X with X*X = A, by Schur and the block recurrence; refused at a negative real eigenvalue.
pub fn sqrt_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let d = schur(data, n)?;
    let mut f = vec![0.0; n * n];
    sqrt_quasi_triangular(&d.t, n, &mut f)?;
    let mut tmp = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..n {
            let mut acc: f64 = 0.0;
            for k in 0..n {
                acc += d.q[i * n + k] * f[k * n + j];
            }
            tmp[i * n + j] = acc;
        }
    }
    for i in 0..n {
        for j in 0..n {
            let mut acc: f64 = 0.0;
            for k in 0..n {
                acc += tmp[i * n + k] * d.q[j * n + k];
            }
            out[i * n + j] = acc;
        }
    }
    Ok(())
}

fn mat_mul(a: &[f64], b: &[f64], n: usize, out: &mut [f64]) {
    for i in 0..n {
        for j in 0..n {
            let mut acc: f64 = 0.0;
            for t in 0..n {
                acc += a[i * n + t] * b[t * n + j];
            }
            out[i * n + j] = acc;
        }
    }
}

/// The largest absolute row sum.
fn row_norm(data: &[f64], n: usize) -> f64 {
    let mut norm: f64 = 0.0;
    for i in 0..n {
        let mut row: f64 = 0.0;
        for j in 0..n {
            row += data[i * n + j].abs();
        }
        norm = norm.max(row);
    }
    norm
}

/// sin and cos (or sinh and cosh) together: scale below 1/4, a Taylor series in X^2, then the double-angle climb.
fn trig_pair(data: &[f64], n: usize, sin_out: &mut [f64], cos_out: &mut [f64], hyperbolic: bool) {
    if n == 0 {
        return;
    }
    let mut norm = row_norm(data, n);
    let mut k: usize = 0;
    while norm > 0.25 && k < 60 {
        norm /= 2.0;
        k += 1;
    }
    // @floatFromInt
    let scale = zmath::pow(2.0, -(k as f64));
    let x: Vec<f64> = data[..n * n].iter().map(|v| v * scale).collect();
    let mut x2 = vec![0.0; n * n];
    mat_mul(&x, &x, n, &mut x2);

    let mut term = vec![0.0; n * n];
    let mut tmp = vec![0.0; n * n];
    let mut sfac = vec![0.0; n * n];
    cos_out.fill(0.0);
    for i in 0..n {
        cos_out[i * n + i] = 1.0;
        sfac[i * n + i] = 1.0;
        term[i * n + i] = 1.0;
    }

    for m in 1..=10usize {
        mat_mul(&term, &x2, n, &mut tmp);
        term.copy_from_slice(&tmp);
        // the one line that differs between the two families
        let sign: f64 = if hyperbolic || m % 2 == 0 { 1.0 } else { -1.0 };
        let mut cfac: f64 = 1.0;
        for q in 1..=2 * m {
            // @floatFromInt
            cfac *= q as f64;
        }
        let mut sf: f64 = 1.0;
        for q in 1..=2 * m + 1 {
            // @floatFromInt
            sf *= q as f64;
        }
        for i in 0..n * n {
            cos_out[i] += sign * term[i] / cfac;
            sfac[i] += sign * term[i] / sf;
        }
    }
    mat_mul(&x, &sfac, n, sin_out);

    for _ in 0..k {
        // sin(2X) = 2 sin cos, first, since the cosine update overwrites what it needs
        mat_mul(sin_out, cos_out, n, &mut tmp);
        for v in tmp.iter_mut() {
            *v *= 2.0;
        }
        mat_mul(cos_out, cos_out, n, &mut term);
        for i in 0..n * n {
            cos_out[i] = 2.0 * term[i];
        }
        for i in 0..n {
            cos_out[i * n + i] -= 1.0;
        }
        sin_out.copy_from_slice(&tmp);
    }
}

pub fn cos_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    let mut throwaway = vec![0.0; n * n];
    trig_pair(data, n, &mut throwaway, out, false);
    Ok(())
}

pub fn sin_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    let mut throwaway = vec![0.0; n * n];
    trig_pair(data, n, out, &mut throwaway, false);
    Ok(())
}

pub fn cosh_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    let mut throwaway = vec![0.0; n * n];
    trig_pair(data, n, &mut throwaway, out, true);
    Ok(())
}

pub fn sinh_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    let mut throwaway = vec![0.0; n * n];
    trig_pair(data, n, out, &mut throwaway, true);
    Ok(())
}

/// acos/asin (or acosh/asinh) of A^-1.
fn arc_reciprocal(data: &[f64], n: usize, out: &mut [f64], hyperbolic: bool, want_sine: bool) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut inv = vec![0.0; n * n];
    if !linalg::lu_inverse(data, n, &mut inv) {
        return Err(FunErr::Singular);
    }
    match (hyperbolic, want_sine) {
        (true, true) => asinh_general(&inv, n, out),
        (true, false) => acosh_general(&inv, n, out),
        (false, true) => asin_general(&inv, n, out),
        (false, false) => acos_general(&inv, n, out),
    }
}

pub fn asec_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    arc_reciprocal(data, n, out, false, false)
}

pub fn acsc_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    arc_reciprocal(data, n, out, false, true)
}

pub fn asech_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    arc_reciprocal(data, n, out, true, false)
}

pub fn acsch_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    arc_reciprocal(data, n, out, true, true)
}

/// acot(A) = (pi/2) I - atan(A).
pub fn acot_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    atan_general(data, n, out)?;
    for v in out[..n * n].iter_mut() {
        *v = -*v;
    }
    for i in 0..n {
        out[i * n + i] += std::f64::consts::PI / 2.0;
    }
    Ok(())
}

/// acoth(A) = atanh(A^-1).
pub fn acoth_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut inv = vec![0.0; n * n];
    if !linalg::lu_inverse(data, n, &mut inv) {
        return Err(FunErr::Singular);
    }
    atanh_general(&inv, n, out)
}

/// cot = cos sin^-1, coth = cosh sinh^-1.
fn cot_pair(data: &[f64], n: usize, out: &mut [f64], hyperbolic: bool) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut sn = vec![0.0; n * n];
    let mut cs = vec![0.0; n * n];
    trig_pair(data, n, &mut sn, &mut cs, hyperbolic);
    let mut inv = vec![0.0; n * n];
    if !linalg::lu_inverse(&sn, n, &mut inv) {
        return Err(FunErr::Singular);
    }
    mat_mul(&cs, &inv, n, out);
    Ok(())
}

pub fn cot_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    cot_pair(data, n, out, false)
}

pub fn coth_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    cot_pair(data, n, out, true)
}

/// sec, csc, sech, csch: one inverse of a matrix already computed.
fn reciprocal(data: &[f64], n: usize, out: &mut [f64], hyperbolic: bool, want_sine: bool) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut sn = vec![0.0; n * n];
    let mut cs = vec![0.0; n * n];
    trig_pair(data, n, &mut sn, &mut cs, hyperbolic);
    let src = if want_sine { &sn } else { &cs };
    if !linalg::lu_inverse(src, n, out) {
        return Err(FunErr::Singular);
    }
    Ok(())
}

pub fn sec_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    reciprocal(data, n, out, false, false)
}

pub fn csc_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    reciprocal(data, n, out, false, true)
}

pub fn sech_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    reciprocal(data, n, out, true, false)
}

pub fn csch_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    reciprocal(data, n, out, true, true)
}

/// asin(A) = atan( A (I - A^2)^(-1/2) ).
pub fn asin_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut sq = vec![0.0; n * n];
    mat_mul(data, data, n, &mut sq);
    for v in sq.iter_mut() {
        *v = -*v;
    }
    for i in 0..n {
        sq[i * n + i] += 1.0;
    }
    let mut rt = vec![0.0; n * n];
    sqrt_general(&sq, n, &mut rt)?;
    let mut inv = vec![0.0; n * n];
    if !linalg::lu_inverse(&rt, n, &mut inv) {
        return Err(FunErr::Singular);
    }
    let mut arg = vec![0.0; n * n];
    mat_mul(data, &inv, n, &mut arg);
    atan_general(&arg, n, out)
}

/// acos(A) = (pi/2) I - asin(A).
pub fn acos_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    asin_general(data, n, out)?;
    for v in out[..n * n].iter_mut() {
        *v = -*v;
    }
    for i in 0..n {
        out[i * n + i] += std::f64::consts::PI / 2.0;
    }
    Ok(())
}

/// asinh(A) = log( A + sqrt(A^2 + I) ).
pub fn asinh_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut sq = vec![0.0; n * n];
    mat_mul(data, data, n, &mut sq);
    for i in 0..n {
        sq[i * n + i] += 1.0;
    }
    let mut rt = vec![0.0; n * n];
    sqrt_general(&sq, n, &mut rt)?;
    for i in 0..n * n {
        rt[i] += data[i];
    }
    log_general(&rt, n, out)
}

/// acosh(A) = log( A + sqrt(A^2 - I) ).
pub fn acosh_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut sq = vec![0.0; n * n];
    mat_mul(data, data, n, &mut sq);
    for i in 0..n {
        sq[i * n + i] -= 1.0;
    }
    let mut rt = vec![0.0; n * n];
    sqrt_general(&sq, n, &mut rt)?;
    for i in 0..n * n {
        rt[i] += data[i];
    }
    log_general(&rt, n, out)
}

/// atan(A) by the halving identity atan(A) = 2 atan(A (I + sqrt(I + A^2))^-1), then the series.
pub fn atan_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut x = data[..n * n].to_vec();
    let mut sq = vec![0.0; n * n];
    let mut rt = vec![0.0; n * n];
    let mut inv = vec![0.0; n * n];
    let mut tmp = vec![0.0; n * n];

    let mut k: usize = 0;
    while k < 40 {
        if row_norm(&x, n) < 0.25 {
            break;
        }
        mat_mul(&x, &x, n, &mut sq);
        for i in 0..n {
            sq[i * n + i] += 1.0;
        }
        sqrt_general(&sq, n, &mut rt)?;
        for i in 0..n {
            rt[i * n + i] += 1.0;
        }
        if !linalg::lu_inverse(&rt, n, &mut inv) {
            return Err(FunErr::Singular);
        }
        mat_mul(&x, &inv, n, &mut tmp);
        x.copy_from_slice(&tmp);
        k += 1;
    }

    let mut x2 = vec![0.0; n * n];
    mat_mul(&x, &x, n, &mut x2);
    let mut term = x.clone();
    out[..n * n].fill(0.0);
    let mut odd: usize = 1;
    while odd <= 31 {
        let sign: f64 = if (odd / 2) % 2 == 0 { 1.0 } else { -1.0 };
        // @floatFromInt
        let c = sign / odd as f64;
        for i in 0..n * n {
            out[i] += c * term[i];
        }
        mat_mul(&term, &x2, n, &mut tmp);
        term.copy_from_slice(&tmp);
        odd += 2;
    }
    // @floatFromInt
    let factor = zmath::pow(2.0, k as f64);
    for v in out[..n * n].iter_mut() {
        *v *= factor;
    }
    Ok(())
}

/// atanh(A) = (1/2) [ log(I + A) - log(I - A) ].
pub fn atanh_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut plus = vec![0.0; n * n];
    let mut minus = vec![0.0; n * n];
    for i in 0..n * n {
        plus[i] = data[i];
        minus[i] = -data[i];
    }
    for i in 0..n {
        plus[i * n + i] += 1.0;
        minus[i * n + i] += 1.0;
    }
    let mut lp = vec![0.0; n * n];
    let mut lm = vec![0.0; n * n];
    log_general(&plus, n, &mut lp)?;
    log_general(&minus, n, &mut lm)?;
    for i in 0..n * n {
        out[i] = 0.5 * (lp[i] - lm[i]);
    }
    Ok(())
}

/// tan = sin cos^-1, tanh = sinh cosh^-1.
fn tan_pair(data: &[f64], n: usize, out: &mut [f64], hyperbolic: bool) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut sn = vec![0.0; n * n];
    let mut cs = vec![0.0; n * n];
    trig_pair(data, n, &mut sn, &mut cs, hyperbolic);
    let mut inv = vec![0.0; n * n];
    if !linalg::lu_inverse(&cs, n, &mut inv) {
        return Err(FunErr::Singular);
    }
    mat_mul(&sn, &inv, n, out);
    Ok(())
}

pub fn tan_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    tan_pair(data, n, out, false)
}

pub fn tanh_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    tan_pair(data, n, out, true)
}

/// log(A) by inverse scaling and squaring: square roots until A is near I, then the Gregory series.
pub fn log_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    if linalg::decompose(data, n).singular {
        return Err(FunErr::Singular);
    }
    let mut x = data[..n * n].to_vec();
    let mut tmp = vec![0.0; n * n];

    let mut k: usize = 0;
    while k < 40 {
        let mut dist: f64 = 0.0;
        for i in 0..n {
            let mut row: f64 = 0.0;
            for j in 0..n {
                let want: f64 = if i == j { 1.0 } else { 0.0 };
                row += (x[i * n + j] - want).abs();
            }
            dist = dist.max(row);
        }
        if dist < 0.25 {
            break;
        }
        sqrt_general(&x, n, &mut tmp)?;
        x.copy_from_slice(&tmp);
        k += 1;
    }

    // Z = (X - I)(X + I)^-1
    let mut minus = x.clone();
    let mut plus = x.clone();
    for i in 0..n {
        minus[i * n + i] -= 1.0;
        plus[i * n + i] += 1.0;
    }
    let mut pinv = vec![0.0; n * n];
    if !linalg::lu_inverse(&plus, n, &mut pinv) {
        return Err(FunErr::Singular);
    }
    let mut z = vec![0.0; n * n];
    mat_mul(&minus, &pinv, n, &mut z);

    // 2 * (Z + Z^3/3 + Z^5/5 + ...)
    let mut z2 = vec![0.0; n * n];
    mat_mul(&z, &z, n, &mut z2);
    let mut term = z.clone();
    out[..n * n].fill(0.0);
    let mut odd: usize = 1;
    while odd <= 31 {
        // @floatFromInt
        let c = 1.0 / odd as f64;
        for i in 0..n * n {
            out[i] += c * term[i];
        }
        mat_mul(&term, &z2, n, &mut tmp);
        term.copy_from_slice(&tmp);
        odd += 2;
    }
    // @floatFromInt
    let factor = 2.0 * zmath::pow(2.0, k as f64);
    for v in out[..n * n].iter_mut() {
        *v *= factor;
    }
    Ok(())
}

/// A^p = exp(p log A).
pub fn power_general(data: &[f64], n: usize, p: f64, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut lg = vec![0.0; n * n];
    log_general(data, n, &mut lg)?;
    for v in lg.iter_mut() {
        *v *= p;
    }
    exp_general(&lg, n, out)
}

/// exp(A) by scaling and squaring with a Pade(6,6) approximant.
///
/// The Zig halves the norm while it is above 1/2 with no bound on the count, so a matrix holding an infinity never
/// leaves that loop and the host hangs. Here that matrix is refused, before any work.
pub fn exp_general(data: &[f64], n: usize, out: &mut [f64]) -> Res {
    if n == 0 {
        return Ok(());
    }
    let mut norm = row_norm(data, n);
    assert!(
        !norm.is_infinite(),
        "the matrix holds an infinity: its exponential's scaling never ends (the Zig engine hangs on it)"
    );
    let mut s: usize = 0;
    while norm > 0.5 {
        norm /= 2.0;
        s += 1;
    }
    // @floatFromInt
    let scale = zmath::pow(2.0, -(s as f64));
    let a: Vec<f64> = data[..n * n].iter().map(|v| v * scale).collect();

    let mut num = vec![0.0; n * n];
    let mut den = vec![0.0; n * n];
    let mut powk = vec![0.0; n * n];
    let mut tmp = vec![0.0; n * n];
    for i in 0..n {
        num[i * n + i] = 1.0;
        den[i * n + i] = 1.0;
        powk[i * n + i] = 1.0;
    }
    let mut c: f64 = 1.0;
    let q: usize = 6;
    for k in 1..=q {
        // @floatFromInt, three times
        c = c * (q - k + 1) as f64 / ((k as f64) * ((2 * q - k + 1) as f64));
        mat_mul(&powk, &a, n, &mut tmp);
        powk.copy_from_slice(&tmp);
        let sign: f64 = if k % 2 == 0 { 1.0 } else { -1.0 };
        for i in 0..n * n {
            num[i] += c * powk[i];
            den[i] += sign * c * powk[i];
        }
    }

    // den * X = num, a column at a time
    let mut col = vec![0.0; n];
    let mut rhs = vec![0.0; n];
    let f = linalg::decompose(&den, n);
    if f.singular {
        return Err(FunErr::Singular);
    }
    for j in 0..n {
        for i in 0..n {
            rhs[i] = num[i * n + j];
        }
        if !linalg::solve_with(&f, &rhs, &mut col) {
            return Err(FunErr::Singular);
        }
        for i in 0..n {
            out[i * n + j] = col[i];
        }
    }

    for _ in 0..s {
        mat_mul(out, out, n, &mut tmp);
        out[..n * n].copy_from_slice(&tmp);
    }
    Ok(())
}
