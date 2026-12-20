//! The matrix decompositions, ported from engine/src/linalg.zig (stzlib 9f08c4dec): LU with partial pivoting,
//! Cholesky, Householder QR and least squares, the factors handed out as matrices, symmetric eigenvalues by cyclic
//! Jacobi, the one-sided Jacobi SVD of any shape, and the pseudo-inverse. The same arithmetic in the same order as
//! the Zig, function by function.
//!
//! The Zig LU spreads its elimination over eight threads from n = 1024 (the calibration gate cpu.lu.par_min_n); each
//! row is eliminated by one worker in the serial order, so the threaded answer is the serial one, bit for bit. This
//! port does the same from n = 1024 (measured at n = 1536: 493 to 557 ms on one thread against the Zig's 144 to 153).
//! The gate is the Zig's default; the calibration file that moves the Zig's gate moves no answer.

use crate::zmath;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

// ---- LU ----------------------------------------------------------------------------------------------------------

/// PA = LU, packed in one n*n buffer: U on and above the diagonal, L's multipliers below it.
pub struct Lu {
    pub lu: Vec<f64>,
    /// perm[i] is the original row now at row i
    pub perm: Vec<usize>,
    pub sign: f64,
    pub n: usize,
    /// a pivot column was numerically zero: the matrix has no inverse and its determinant is 0
    pub singular: bool,
}

impl Lu {
    fn at(&self, r: usize, c: usize) -> f64 {
        self.lu[r * self.n + c]
    }
}

/// dst -= factor * src, over two row tails that do not overlap.
fn axpy_neg(dst: &mut [f64], src: &[f64], factor: f64) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d -= factor * s;
    }
}

fn lu_eliminate_rows(lu: &mut [f64], n: usize, k: usize, r0: usize, r1: usize) {
    let pivot = lu[k * n + k];
    for r in r0..r1 {
        let factor = lu[r * n + k] / pivot;
        lu[r * n + k] = factor;
        if factor != 0.0 {
            // r > k always, so the pivot row lies wholly before row r
            let (head, tail) = lu.split_at_mut(r * n);
            axpy_neg(&mut tail[k + 1..n], &head[k * n + k + 1..k * n + n], factor);
        }
    }
}

/// linalg.zig's gate and its two constants: workers from n = 1024, eight at most, and a step with fewer than 64
/// rows below the pivot runs on the calling thread.
const LU_PAR_MIN_N: usize = 1024;
const LU_WORKERS: usize = 8;
const LU_MIN_ROWS_PER_STEP: usize = 64;

/// What the workers of one factorisation share (linalg.zig's LuPar). `lu` is set before each step from the
/// buffer the calling thread owns; the calling thread touches the buffer again only after every worker has counted
/// itself in `done`.
struct LuPar {
    lu: AtomicPtr<f64>,
    n: usize,
    k: AtomicUsize,
    r#gen: AtomicUsize,
    done: AtomicUsize,
    nt: usize,
    quit: AtomicBool,
}

/// Sets the workers' quit flag when dropped, so that a scope is never left with a worker still waiting.
struct QuitOnDrop<'a>(&'a AtomicBool);
impl Drop for QuitOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// One worker: waits for a step, eliminates its band of the rows below the pivot, counts itself done.
fn lu_worker(sh: &LuPar, tid: usize) {
    let mut seen = 0usize;
    loop {
        while sh.r#gen.load(Ordering::Acquire) == seen {
            if sh.quit.load(Ordering::Acquire) {
                return;
            }
            std::hint::spin_loop();
        }
        seen = sh.r#gen.load(Ordering::Acquire);
        let n = sh.n;
        let k = sh.k.load(Ordering::Acquire);
        let rows = n - (k + 1);
        let per = rows.div_ceil(sh.nt);
        let r0 = k + 1 + tid * per;
        let r1 = (r0 + per).min(n);
        let base = sh.lu.load(Ordering::Acquire);
        if r0 < r1 {
            // SAFETY: `base` is the n*n buffer of this factorisation, set by the calling thread for this step, and
            // the calling thread does not touch the buffer until `done` reaches `nt`. The pivot row k is read by
            // every worker and written by none. Row r (r0 <= r < r1, r > k) is written by this worker alone: the
            // bands of two workers do not overlap. So each slice below is in bounds and no write is shared.
            unsafe {
                let pivot_row = std::slice::from_raw_parts(base.add(k * n + k), n - k);
                for r in r0..r1 {
                    let row = std::slice::from_raw_parts_mut(base.add(r * n + k), n - k);
                    let factor = row[0] / pivot_row[0];
                    row[0] = factor;
                    if factor != 0.0 {
                        axpy_neg(&mut row[1..], &pivot_row[1..], factor);
                    }
                }
            }
        }
        sh.done.fetch_add(1, Ordering::Release);
    }
}

/// Factorise a square row-major matrix; `data` is copied.
pub fn decompose(data: &[f64], n: usize) -> Lu {
    let mut lu = data[..n * n].to_vec();
    let mut perm: Vec<usize> = (0..n).collect();
    let mut sign = 1.0;
    let mut singular = false;
    let mut largest_entry: f64 = 0.0;
    for &v in data {
        largest_entry = largest_entry.max(v.abs());
    }

    // Workers exist for the whole factorisation or not at all; each step below only decides who eliminates.
    let want = if n >= LU_PAR_MIN_N {
        LU_WORKERS.min(std::thread::available_parallelism().map_or(1, |c| c.get()))
    } else {
        0
    };
    let mut par = LuPar {
        lu: AtomicPtr::new(std::ptr::null_mut()),
        n,
        k: AtomicUsize::new(0),
        r#gen: AtomicUsize::new(0),
        done: AtomicUsize::new(0),
        nt: want,
        quit: AtomicBool::new(false),
    };
    if want < 2 {
        par.nt = 0;
    }
    let par = &par;
    std::thread::scope(|sc| {
    // every worker starts, or none is used: a band has exactly one owner, so a missing worker cannot be skipped
    let mut started = 0;
    for tid in 0..par.nt {
        if std::thread::Builder::new().spawn_scoped(sc, move || lu_worker(par, tid)).is_err() {
            break;
        }
        started += 1;
    }
    let threaded = par.nt > 1 && started == par.nt;
    // the workers end when this block is left, by its last line or by a panic
    let _quit = QuitOnDrop(&par.quit);

    for k in 0..n {
        let mut pivot_row = k;
        let mut pivot_mag = lu[k * n + k].abs();
        for r in k + 1..n {
            let v = lu[r * n + k].abs();
            if v > pivot_mag {
                pivot_mag = v;
                pivot_row = r;
            }
        }
        if pivot_mag <= negligible_threshold(largest_entry, n) {
            singular = true;
            continue;
        }
        if pivot_row != k {
            for c in 0..n {
                lu.swap(k * n + c, pivot_row * n + c);
            }
            perm.swap(k, pivot_row);
            sign = -sign;
        }
        let rows_below = n - (k + 1);
        if threaded && rows_below >= LU_MIN_ROWS_PER_STEP {
            par.lu.store(lu.as_mut_ptr(), Ordering::Release);
            par.k.store(k, Ordering::Release);
            par.done.store(0, Ordering::Release);
            par.r#gen.fetch_add(1, Ordering::Release);
            while par.done.load(Ordering::Acquire) < par.nt {
                std::hint::spin_loop();
            }
        } else if rows_below > 0 {
            lu_eliminate_rows(&mut lu, n, k, k + 1, n);
        }
    }
    });
    Lu { lu, perm, sign, n, singular }
}

/// The determinant from a factorisation: the permutation's sign times U's diagonal.
pub fn determinant_of(f: &Lu) -> f64 {
    if f.singular {
        return 0.0;
    }
    let mut d = f.sign;
    for i in 0..f.n {
        d *= f.at(i, i);
    }
    d
}

/// The determinant; direct formulae for n <= 3, which are exact on integer entries.
pub fn determinant(data: &[f64], n: usize) -> f64 {
    if n == 0 {
        return 0.0;
    }
    if n == 1 {
        return data[0];
    }
    if n == 2 {
        return data[0] * data[3] - data[1] * data[2];
    }
    if n == 3 {
        return data[0] * (data[4] * data[8] - data[5] * data[7]) - data[1] * (data[3] * data[8] - data[5] * data[6])
            + data[2] * (data[3] * data[7] - data[4] * data[6]);
    }
    determinant_of(&decompose(data, n))
}

/// Solve Ax = b given a factorisation; false when it is singular.
pub fn solve_with(f: &Lu, b: &[f64], x: &mut [f64]) -> bool {
    if f.singular {
        return false;
    }
    let n = f.n;
    for i in 0..n {
        let mut acc = b[f.perm[i]];
        for j in 0..i {
            acc -= f.at(i, j) * x[j];
        }
        x[i] = acc;
    }
    let mut i = n;
    while i > 0 {
        i -= 1;
        let mut acc = x[i];
        for j in i + 1..n {
            acc -= f.at(i, j) * x[j];
        }
        let d = f.at(i, i);
        if d == 0.0 {
            return false;
        }
        x[i] = acc / d;
    }
    true
}

/// Solve Ax = b, factorising as it goes.
pub fn solve(data: &[f64], n: usize, b: &[f64], x: &mut [f64]) -> bool {
    if n == 0 {
        return false;
    }
    solve_with(&decompose(data, n), b, x)
}

/// A^-1 through its LU factors, a column at a time; false when a pivot is numerically zero.
pub fn lu_inverse(data: &[f64], n: usize, out: &mut [f64]) -> bool {
    if n == 0 {
        return false;
    }
    let f = decompose(data, n);
    if f.singular {
        return false;
    }
    let mut e = vec![0.0; n];
    let mut col = vec![0.0; n];
    for j in 0..n {
        e.fill(0.0);
        e[j] = 1.0;
        if !solve_with(&f, &e, &mut col) {
            return false;
        }
        for i in 0..n {
            out[i * n + j] = col[i];
        }
    }
    true
}

// ---- Cholesky ----------------------------------------------------------------------------------------------------

/// A = L L' for a symmetric positive-definite A; `l` is n*n with zeros above the diagonal.
pub struct Cholesky {
    pub l: Vec<f64>,
    pub n: usize,
    pub positive_definite: bool,
}

impl Cholesky {
    fn at(&self, r: usize, c: usize) -> f64 {
        self.l[r * self.n + c]
    }
}

pub fn cholesky(data: &[f64], n: usize) -> Cholesky {
    // symmetry is checked: the algorithm reads only the lower triangle
    if n > 0 && !is_symmetric(data, n) {
        return Cholesky { l: vec![0.0; n * n], n, positive_definite: false };
    }
    let mut l = vec![0.0; n * n];
    let mut pd = true;
    for j in 0..n {
        let mut d = data[j * n + j];
        for k in 0..j {
            let ljk = l[j * n + k];
            d -= ljk * ljk;
        }
        if !(d > 0.0) {
            pd = false;
            break;
        }
        let ljj = d.sqrt();
        l[j * n + j] = ljj;
        for i in j + 1..n {
            let mut sum = data[i * n + j];
            for k in 0..j {
                sum -= l[i * n + k] * l[j * n + k];
            }
            l[i * n + j] = sum / ljj;
        }
    }
    Cholesky { l, n, positive_definite: pd }
}

/// Solve Ax = b given a Cholesky factorisation: forward through L, back through L'.
pub fn cholesky_solve(f: &Cholesky, b: &[f64], x: &mut [f64]) -> bool {
    if !f.positive_definite {
        return false;
    }
    let n = f.n;
    for i in 0..n {
        let mut acc = b[i];
        for k in 0..i {
            acc -= f.at(i, k) * x[k];
        }
        x[i] = acc / f.at(i, i);
    }
    let mut i = n;
    while i > 0 {
        i -= 1;
        let mut acc = x[i];
        for k in i + 1..n {
            acc -= f.at(k, i) * x[k];
        }
        x[i] = acc / f.at(i, i);
    }
    true
}

/// A^-1 through its Cholesky factor; false when A is not positive definite.
pub fn cholesky_inverse(data: &[f64], n: usize, out: &mut [f64]) -> bool {
    let f = cholesky(data, n);
    if !f.positive_definite {
        return false;
    }
    let mut e = vec![0.0; n];
    let mut col = vec![0.0; n];
    for j in 0..n {
        e.fill(0.0);
        e[j] = 1.0;
        if !cholesky_solve(&f, &e, &mut col) {
            return false;
        }
        for i in 0..n {
            out[i * n + j] = col[i];
        }
    }
    true
}

/// L^-1, the inverse of the triangular factor.
pub fn cholesky_factor_inverse(data: &[f64], n: usize, out: &mut [f64]) -> bool {
    let f = cholesky(data, n);
    if !f.positive_definite {
        return false;
    }
    out.fill(0.0);
    for j in 0..n {
        out[j * n + j] = 1.0 / f.at(j, j);
        for i in j + 1..n {
            let mut acc: f64 = 0.0;
            for t in j..i {
                acc += f.at(i, t) * out[t * n + j];
            }
            out[i * n + j] = -acc / f.at(i, i);
        }
    }
    true
}

// ---- QR ----------------------------------------------------------------------------------------------------------

/// Householder QR, packed: R strictly above the diagonal, the reflections on and below it, R's diagonal in `rdiag`.
pub struct Qr {
    pub qr: Vec<f64>,
    pub rdiag: Vec<f64>,
    pub m: usize,
    pub n: usize,
}

impl Qr {
    /// Every diagonal entry of R is non-negligible: A's columns are independent.
    pub fn is_full_rank(&self) -> bool {
        let mut largest: f64 = 0.0;
        for &d in &self.rdiag {
            largest = largest.max(d.abs());
        }
        if largest == 0.0 {
            return false;
        }
        let tol = negligible_threshold(largest, self.m.max(self.n));
        for &d in &self.rdiag {
            if d.abs() <= tol {
                return false;
            }
        }
        true
    }
}

/// Factorise an m*n matrix, m >= n; `data` is copied.
pub fn qr(data: &[f64], m: usize, n: usize) -> Qr {
    let mut a = data[..m * n].to_vec();
    let mut rdiag = vec![0.0; n];
    for k in 0..n {
        let mut nrm: f64 = 0.0;
        for i in k..m {
            nrm = zmath::hypot(nrm, a[i * n + k]);
        }
        if nrm != 0.0 {
            if a[k * n + k] < 0.0 {
                nrm = -nrm;
            }
            for i in k..m {
                a[i * n + k] /= nrm;
            }
            a[k * n + k] += 1.0;
            for j in k + 1..n {
                let mut s: f64 = 0.0;
                for i in k..m {
                    s += a[i * n + k] * a[i * n + j];
                }
                s = -s / a[k * n + k];
                for i in k..m {
                    a[i * n + j] += s * a[i * n + k];
                }
            }
        }
        rdiag[k] = -nrm;
    }
    Qr { qr: a, rdiag, m, n }
}

/// The least-squares solution given a factorisation; false when A is rank deficient.
pub fn qr_solve(f: &Qr, b: &[f64], x: &mut [f64], scratch: &mut [f64]) -> bool {
    if !f.is_full_rank() {
        return false;
    }
    let m = f.m;
    let n = f.n;
    scratch[..m].copy_from_slice(&b[..m]);
    for k in 0..n {
        let mut s: f64 = 0.0;
        for i in k..m {
            s += f.qr[i * n + k] * scratch[i];
        }
        s = -s / f.qr[k * n + k];
        for i in k..m {
            scratch[i] += s * f.qr[i * n + k];
        }
    }
    let mut k = n;
    while k > 0 {
        k -= 1;
        x[k] = scratch[k] / f.rdiag[k];
        for i in 0..k {
            scratch[i] -= x[k] * f.qr[i * n + k];
        }
    }
    true
}

/// min ||Ax - b|| for an m*n A with m >= n.
pub fn least_squares(data: &[f64], m: usize, n: usize, b: &[f64], x: &mut [f64]) -> bool {
    if n == 0 || m < n {
        return false;
    }
    let f = qr(data, m, n);
    let mut scratch = vec![0.0; m];
    qr_solve(&f, b, x, &mut scratch)
}

/// L (unit lower) and U (upper) of a factorisation, into two n*n buffers.
pub fn lu_split(f: &Lu, l: &mut [f64], u: &mut [f64]) {
    let n = f.n;
    for r in 0..n {
        for c in 0..n {
            let v = f.lu[r * n + c];
            l[r * n + c] = if c < r {
                v
            } else if c == r {
                1.0
            } else {
                0.0
            };
            u[r * n + c] = if c >= r { v } else { 0.0 };
        }
    }
}

/// The permutation matrix P with P*A = L*U.
pub fn lu_permutation(f: &Lu, p: &mut [f64]) {
    let n = f.n;
    p[..n * n].fill(0.0);
    for i in 0..n {
        p[i * n + f.perm[i]] = 1.0;
    }
}

/// Q of a QR factorisation, thin: m*n with orthonormal columns.
pub fn qr_form_q(f: &Qr, q: &mut [f64]) {
    let m = f.m;
    let n = f.n;
    q[..m * n].fill(0.0);
    let mut k = n;
    while k > 0 {
        k -= 1;
        q[k * n + k] = 1.0;
        for j in k..n {
            if f.qr[k * n + k] != 0.0 {
                let mut s: f64 = 0.0;
                for i in k..m {
                    s += f.qr[i * n + k] * q[i * n + j];
                }
                s = -s / f.qr[k * n + k];
                for i in k..m {
                    q[i * n + j] += s * f.qr[i * n + k];
                }
            }
        }
    }
}

/// R of a QR factorisation: n*n upper triangular.
pub fn qr_form_r(f: &Qr, r: &mut [f64]) {
    let n = f.n;
    for i in 0..n {
        for j in 0..n {
            r[i * n + j] = if i < j {
                f.qr[i * n + j]
            } else if i == j {
                f.rdiag[i]
            } else {
                0.0
            };
        }
    }
}

/// A^-1 (or, for a tall A, its pseudo-inverse) through QR; false when A is rank deficient.
pub fn qr_inverse(data: &[f64], m: usize, n: usize, out: &mut [f64]) -> bool {
    if n == 0 || m < n {
        return false;
    }
    let f = qr(data, m, n);
    if !f.is_full_rank() {
        return false;
    }
    let mut scratch = vec![0.0; m];
    let mut e = vec![0.0; m];
    let mut col = vec![0.0; n];
    for j in 0..m {
        e.fill(0.0);
        e[j] = 1.0;
        if !qr_solve(&f, &e, &mut col, &mut scratch) {
            return false;
        }
        for i in 0..n {
            out[i * m + j] = col[i];
        }
    }
    true
}

// ---- symmetric eigenvalues -----------------------------------------------------------------------------------------

/// Eigenvalues sorted descending; column j of `vectors` is the unit eigenvector of values[j].
pub struct Eigen {
    pub values: Vec<f64>,
    pub vectors: Vec<f64>,
    pub n: usize,
    pub symmetric: bool,
    pub converged: bool,
}

impl Eigen {
    fn vec(&self, i: usize, j: usize) -> f64 {
        self.vectors[i * self.n + j]
    }
}

const JACOBI_SWEEPS: usize = 100;

/// Symmetric to within 1e-12 of the largest entry.
pub fn is_symmetric(data: &[f64], n: usize) -> bool {
    let mut scale: f64 = 0.0;
    for &v in &data[..n * n] {
        scale = scale.max(v.abs());
    }
    if scale == 0.0 {
        return true;
    }
    let tol = 1e-12 * scale;
    for i in 0..n {
        for j in i + 1..n {
            if (data[i * n + j] - data[j * n + i]).abs() > tol {
                return false;
            }
        }
    }
    true
}

pub fn eigen_symmetric(data: &[f64], n: usize) -> Eigen {
    let mut values = vec![0.0; n];
    let mut vectors = vec![0.0; n * n];
    if !is_symmetric(data, n) {
        return Eigen { values, vectors, n, symmetric: false, converged: false };
    }
    let mut a = data[..n * n].to_vec();
    for i in 0..n {
        vectors[i * n + i] = 1.0;
    }

    let mut converged = false;
    let mut sweep = 0;
    while sweep < JACOBI_SWEEPS {
        let mut off: f64 = 0.0;
        for i in 0..n {
            for j in i + 1..n {
                off += a[i * n + j] * a[i * n + j];
            }
        }
        if off <= 1e-30 {
            converged = true;
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq.abs() <= 1e-300 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let sgn: f64 = if theta >= 0.0 { 1.0 } else { -1.0 };
                let t = sgn / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let sn = t * c;
                for k in 0..n {
                    if k != p && k != q {
                        let akp = a[k * n + p];
                        let akq = a[k * n + q];
                        let newp = c * akp - sn * akq;
                        let newq = sn * akp + c * akq;
                        a[k * n + p] = newp;
                        a[p * n + k] = newp;
                        a[k * n + q] = newq;
                        a[q * n + k] = newq;
                    }
                }
                let app = a[p * n + p];
                let aqq = a[q * n + q];
                a[p * n + p] = app - t * apq;
                a[q * n + q] = aqq + t * apq;
                a[p * n + q] = 0.0;
                a[q * n + p] = 0.0;
                for k in 0..n {
                    let vkp = vectors[k * n + p];
                    let vkq = vectors[k * n + q];
                    vectors[k * n + p] = c * vkp - sn * vkq;
                    vectors[k * n + q] = sn * vkp + c * vkq;
                }
            }
        }
        sweep += 1;
    }

    for i in 0..n {
        values[i] = a[i * n + i];
    }
    // selection sort, descending, carrying each column with its value
    for i in 0..n {
        let mut best = i;
        for j in i + 1..n {
            if values[j] > values[best] {
                best = j;
            }
        }
        if best != i {
            values.swap(i, best);
            for k in 0..n {
                vectors.swap(k * n + i, k * n + best);
            }
        }
    }
    Eigen { values, vectors, n, symmetric: true, converged }
}

/// Why a symmetric power or reconstruction has no answer.
#[derive(Debug)]
pub enum PowerError {
    NotSymmetric,
    Singular,
    NotPositive,
    DidNotConverge,
}

/// A^p = Q L^p Q' for a symmetric A.
pub fn symmetric_power(data: &[f64], n: usize, p: f64, out: &mut [f64]) -> Result<(), PowerError> {
    let e = eigen_symmetric(data, n);
    if !e.symmetric {
        return Err(PowerError::NotSymmetric);
    }
    if !e.converged {
        return Err(PowerError::DidNotConverge);
    }
    let mut largest: f64 = 0.0;
    for &v in &e.values {
        largest = largest.max(v.abs());
    }
    let tol = negligible_threshold(largest, n);
    let fractional = p != p.trunc();
    let mut f = vec![0.0; n];
    for (j, &v) in e.values.iter().enumerate() {
        if p < 0.0 && v.abs() <= tol {
            return Err(PowerError::Singular);
        }
        if fractional && v < -tol {
            return Err(PowerError::NotPositive);
        }
        let base = if fractional && v < 0.0 { 0.0 } else { v };
        f[j] = if base == 0.0 && p > 0.0 { 0.0 } else { zmath::pow(base, p) };
    }
    for i in 0..n {
        for j in 0..n {
            let mut acc: f64 = 0.0;
            for t in 0..n {
                acc += e.vec(i, t) * f[t] * e.vec(j, t);
            }
            out[i * n + j] = acc;
        }
    }
    Ok(())
}

/// A rebuilt from its k leading eigenpairs.
pub fn symmetric_reconstruct(data: &[f64], n: usize, k: usize, out: &mut [f64]) -> Result<(), PowerError> {
    let e = eigen_symmetric(data, n);
    if !e.symmetric {
        return Err(PowerError::NotSymmetric);
    }
    let kk = k.min(n);
    for i in 0..n {
        for j in 0..n {
            let mut acc: f64 = 0.0;
            for t in 0..kk {
                acc += e.vec(i, t) * e.values[t] * e.vec(j, t);
            }
            out[i * n + j] = acc;
        }
    }
    Ok(())
}

/// What counts as zero, relative to the largest value and scaled by the dimension: the one threshold every rank,
/// condition number and singularity test asks.
pub fn negligible_threshold(largest: f64, dim: usize) -> f64 {
    // @floatFromInt
    1e-12 * largest * dim as f64
}

/// The 2-norm condition number of a symmetric matrix: infinity when singular, NaN when not symmetric.
pub fn condition_number_symmetric(data: &[f64], n: usize) -> f64 {
    let e = eigen_symmetric(data, n);
    if !e.symmetric {
        return f64::NAN;
    }
    let mut lo = f64::INFINITY;
    let mut hi: f64 = 0.0;
    for &v in &e.values {
        let m = v.abs();
        lo = lo.min(m);
        hi = hi.max(m);
    }
    if lo <= negligible_threshold(hi, n) {
        return f64::INFINITY;
    }
    hi / lo
}

/// The rank of a symmetric matrix, by eigenvalues non-negligible relative to the largest.
pub fn rank_symmetric(data: &[f64], n: usize) -> usize {
    let e = eigen_symmetric(data, n);
    if !e.symmetric {
        return 0;
    }
    let mut hi: f64 = 0.0;
    for &v in &e.values {
        hi = hi.max(v.abs());
    }
    if hi == 0.0 {
        return 0;
    }
    let tol = negligible_threshold(hi, n);
    e.values.iter().filter(|v| v.abs() > tol).count()
}

// ---- SVD -----------------------------------------------------------------------------------------------------------

/// A thin SVD: min(m,n) values descending; u is m*k and v is n*k, column j the j-th singular vector.
pub struct Svd {
    pub values: Vec<f64>,
    pub u: Vec<f64>,
    pub v: Vec<f64>,
    pub converged: bool,
}

const SVD_SWEEPS: usize = 60;

/// The SVD of any shape: a wide matrix is decomposed through its transpose, with U and V swapped back.
pub fn svd_any_shape(data: &[f64], m: usize, n: usize) -> Svd {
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
    // A = d.v * S * d.u': U_A = V_B, V_A = U_B
    Svd { values: d.values, u: d.v, v: d.u, converged: d.converged }
}

/// Thin SVD of an m*n matrix with m >= n, by one-sided Jacobi.
pub fn svd(data: &[f64], m: usize, n: usize) -> Svd {
    let mut u = data[..m * n].to_vec();
    let mut v = vec![0.0; n * n];
    let mut values = vec![0.0; n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }

    let mut converged = false;
    let mut sweep = 0;
    while sweep < SVD_SWEEPS {
        let mut off: f64 = 0.0;
        for p in 0..n {
            for q in p + 1..n {
                let mut alpha: f64 = 0.0;
                let mut beta: f64 = 0.0;
                let mut gamma: f64 = 0.0;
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
                let sgn: f64 = if zeta >= 0.0 { 1.0 } else { -1.0 };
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
        sweep += 1;
    }

    for j in 0..n {
        let mut norm: f64 = 0.0;
        for i in 0..m {
            norm = zmath::hypot(norm, u[i * n + j]);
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

/// The best rank-k approximation U_k S_k V_k'; answers whether the SVD converged.
pub fn low_rank_approximation(data: &[f64], m: usize, n: usize, k: usize, out: &mut [f64]) -> bool {
    let d = svd_any_shape(data, m, n);
    let r = d.values.len();
    let kk = k.min(r);
    out.fill(0.0);
    for i in 0..m {
        for j in 0..n {
            let mut acc: f64 = 0.0;
            for t in 0..kk {
                acc += d.u[i * r + t] * d.values[t] * d.v[j * r + t];
            }
            out[i * n + j] = acc;
        }
    }
    d.converged
}

/// The rank of any m*n matrix, from its singular values.
pub fn rank_of(data: &[f64], m: usize, n: usize) -> usize {
    if m == 0 || n == 0 {
        return 0;
    }
    let d = svd_any_shape(data, m, n);
    let hi = d.values[0];
    if hi == 0.0 {
        return 0;
    }
    let tol = negligible_threshold(hi, m.max(n));
    d.values.iter().filter(|&&sv| sv > tol).count()
}

/// The 2-norm condition number of any m*n matrix: infinity when rank deficient.
pub fn condition_number_of(data: &[f64], m: usize, n: usize) -> f64 {
    if m == 0 || n == 0 {
        return f64::NAN;
    }
    let d = svd_any_shape(data, m, n);
    let k = m.min(n);
    let hi = d.values[0];
    let lo = d.values[k - 1];
    if lo <= negligible_threshold(hi, m.max(n)) {
        return f64::INFINITY;
    }
    hi / lo
}

/// A+ for any m*n matrix, into `out` as n*m.
pub fn pseudo_inverse(data: &[f64], m: usize, n: usize, out: &mut [f64]) -> bool {
    if m == 0 || n == 0 {
        return false;
    }
    if m < n {
        let mut at = vec![0.0; n * m];
        for i in 0..m {
            for j in 0..n {
                at[j * m + i] = data[i * n + j];
            }
        }
        let mut pt = vec![0.0; m * n];
        if !pseudo_inverse(&at, n, m, &mut pt) {
            return false;
        }
        for i in 0..m {
            for j in 0..n {
                out[j * m + i] = pt[i * n + j];
            }
        }
        return true;
    }

    let d = svd(data, m, n);
    let tol = negligible_threshold(d.values[0], m.max(n));
    out[..n * m].fill(0.0);
    for k in 0..n {
        let s = d.values[k];
        if s <= tol {
            continue;
        }
        let inv = 1.0 / s;
        for i in 0..n {
            let vik = d.v[i * n + k] * inv;
            if vik == 0.0 {
                continue;
            }
            for j in 0..m {
                out[i * m + j] += vik * d.u[j * n + k];
            }
        }
    }
    true
}

/// The minimum-norm least-squares solution x = A+ b.
pub fn minimum_norm_solve(data: &[f64], m: usize, n: usize, b: &[f64], x: &mut [f64]) -> bool {
    if m == 0 || n == 0 {
        return false;
    }
    let mut pinv = vec![0.0; n * m];
    if !pseudo_inverse(data, m, n, &mut pinv) {
        return false;
    }
    for i in 0..n {
        let mut acc: f64 = 0.0;
        for j in 0..m {
            acc += pinv[i * m + j] * b[j];
        }
        x[i] = acc;
    }
    true
}
