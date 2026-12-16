//! The dense matrix of the group and the names of ring_bridge_matrix.zig that take one, ported from
//! engine/src/matrix.zig (stzlib 9f08c4dec).
//!
//! A matrix crosses the seam by handle. The null handle 0 is "no matrix", and every name answers it as the Zig's
//! `stz_matrix_*` answers a null pointer: 0 rows, a sum of 0, a determinant of 0, a condition number of NaN, a rank
//! of -1, no matrix (the null handle 0) for a function of one, nothing done for a mutation. A stale handle, a handle
//! to another library's object or to a sparse matrix is refused; the Zig read a stale one as null, and cast the
//! others.
//!
//! Rows and columns are counted from 0 by Set and Get, as the Zig bridge counts them, and from 1 by UpdateRegion.
//! A negative index stops the Zig host (an @intCast of a negative i32 to usize); here it is refused, before the
//! matrix is touched.
//!
//! The Zig bridge drops a matrix's resident ggml tensors on every mutation and on free (neural_matmul.zig's
//! noteMutation, called from Set, AddScalar, MultiplyScalar, UpdateRegion, AddMatrix, Power and Free); so does each of
//! those names here, before it changes the matrix (src/ggml.rs). The Zig keys a matrix's tensors by its address; a
//! matrix here carries a key of its own, given once when it is made and never reused, which is what the address is to
//! the Zig while the matrix lives (the Zig drops the tensors at Free, before an address can be used again).
//!
//! The data sits behind a Mutex, since a handle lends the matrix by shared reference; a function of two matrices
//! copies the second's data first, so a matrix given twice (AddMatrix(h, h)) reads as the Zig reads it.

use crate::eigen::{self, FunErr};
use crate::linalg;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub struct Matrix {
    rows: usize,
    cols: usize,
    data: Mutex<Vec<f64>>,
    /// this matrix's key in the product's cache of resident tensors (src/ggml.rs)
    key: u64,
}

/// The next matrix's key: from 1, never reused.
static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

impl Matrix {
    /// A matrix of these dimensions over `data`, which holds rows * cols values.
    pub fn from_vec(rows: usize, cols: usize, data: Vec<f64>) -> Matrix {
        Matrix { rows, cols, data: Mutex::new(data), key: NEXT_KEY.fetch_add(1, Ordering::Relaxed) }
    }

    /// The matrix's key in the product's cache: its own, for as long as it lives.
    pub fn key(&self) -> u64 {
        self.key
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    /// The data, its lock taken back if a refused call left it poisoned.
    pub fn lock(&self) -> MutexGuard<'_, Vec<f64>> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A copy of the data.
    pub fn snapshot(&self) -> Vec<f64> {
        self.lock().clone()
    }
}

/// n zeros, or None when no memory holds them (the Zig's allocator failing answers the null handle).
pub fn zeros(n: usize) -> Option<Vec<f64>> {
    let mut v: Vec<f64> = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0.0);
    Some(v)
}

/// A new rows * cols matrix of zeros.
fn alloc(rows: usize, cols: usize) -> Option<Matrix> {
    let n = rows.checked_mul(cols)?;
    Some(Matrix::from_vec(rows, cols, zeros(n)?))
}

/// An index the Zig converts with @intCast from i32 to usize.
fn index(v: i32, what: &str) -> usize {
    usize::try_from(v).unwrap_or_else(|_| panic!("the {what} index {v} is negative (the Zig engine stops the host on it)"))
}

/// A count the Zig converts with @intCast from usize to i32; it always fits, since a matrix is made from i32s.
fn small(v: usize) -> i32 {
    i32::try_from(v).expect("a matrix dimension past i32")
}

// ---- making and freeing ------------------------------------------------------------------------------------------

/// StzEngineMatrixNew(rows, cols): zeros; the null handle for a dimension below 1 or no memory.
pub fn new(rows: i32, cols: i32) -> Option<Matrix> {
    if rows <= 0 || cols <= 0 {
        return None;
    }
    alloc(index(rows, "row"), index(cols, "column"))
}

/// The matrix NewFromList makes: rows * cols, each cell read by `cell`, which answers None for a cell the list does
/// not reach (left 0, as the Zig leaves it).
pub fn from_cells(
    rows: usize,
    cols: usize,
    mut cell: impl FnMut(usize, usize) -> Result<Option<f64>, String>,
) -> Result<Option<Matrix>, String> {
    let Some(m) = alloc(rows, cols) else {
        return Ok(None);
    };
    {
        let mut d = m.lock();
        for r in 0..rows {
            for c in 0..cols {
                if let Some(v) = cell(r, c)? {
                    d[r * cols + c] = v;
                }
            }
        }
    }
    Ok(Some(m))
}

/// StzEngineMatrixFree: the matrix, taken out of Haro's table, is dropped, its resident tensors first; a stale or null
/// handle frees nothing.
pub fn free(m: Option<Matrix>) {
    crate::ggml::note_mutation(m.as_ref());
    drop(m);
}

// ---- reading ----------------------------------------------------------------------------------------------------

pub fn rows(m: Option<&Matrix>) -> i32 {
    m.map_or(0, |mat| small(mat.rows))
}

pub fn cols(m: Option<&Matrix>) -> i32 {
    m.map_or(0, |mat| small(mat.cols))
}

/// StzEngineMatrixGet(h, row, col), 0-based; 0 outside the matrix.
pub fn get(m: Option<&Matrix>, row: i32, col: i32) -> f64 {
    let Some(mat) = m else {
        return 0.0;
    };
    let r = index(row, "row");
    let c = index(col, "column");
    if r >= mat.rows || c >= mat.cols {
        return 0.0;
    }
    mat.lock()[r * mat.cols + c]
}

pub fn sum(m: Option<&Matrix>) -> f64 {
    let Some(mat) = m else {
        return 0.0;
    };
    let mut total: f64 = 0.0;
    for &v in mat.lock().iter() {
        total += v;
    }
    total
}

pub fn min(m: Option<&Matrix>) -> f64 {
    let Some(mat) = m else {
        return 0.0;
    };
    let d = mat.lock();
    let mut result = d[0];
    for &v in &d[1..] {
        if v < result {
            result = v;
        }
    }
    result
}

pub fn max(m: Option<&Matrix>) -> f64 {
    let Some(mat) = m else {
        return 0.0;
    };
    let d = mat.lock();
    let mut result = d[0];
    for &v in &d[1..] {
        if v > result {
            result = v;
        }
    }
    result
}

pub fn mean(m: Option<&Matrix>) -> f64 {
    let Some(mat) = m else {
        return 0.0;
    };
    // @floatFromInt
    sum(m) / (mat.rows * mat.cols) as f64
}

// ---- mutations ---------------------------------------------------------------------------------------------------

/// StzEngineMatrixSet(h, row, col, value), 0-based; a cell outside the matrix is ignored.
pub fn set(m: Option<&Matrix>, row: i32, col: i32, val: f64) {
    crate::ggml::note_mutation(m);
    let Some(mat) = m else {
        return;
    };
    let r = index(row, "row");
    let c = index(col, "column");
    if r >= mat.rows || c >= mat.cols {
        return;
    }
    mat.lock()[r * mat.cols + c] = val;
}

pub fn add_scalar(m: Option<&Matrix>, val: f64) {
    crate::ggml::note_mutation(m);
    let Some(mat) = m else {
        return;
    };
    for v in mat.lock().iter_mut() {
        *v += val;
    }
}

pub fn multiply_scalar(m: Option<&Matrix>, val: f64) {
    crate::ggml::note_mutation(m);
    let Some(mat) = m else {
        return;
    };
    for v in mat.lock().iter_mut() {
        *v *= val;
    }
}

/// StzEngineMatrixPower(h, p): every element raised to p, by Zig's std.math.pow (an elementwise map; MatrixPower is
/// the matrix function).
pub fn power(m: Option<&Matrix>, p: f64) {
    crate::ggml::note_mutation(m);
    let Some(mat) = m else {
        return;
    };
    for v in mat.lock().iter_mut() {
        *v = crate::zmath::pow(*v, p);
    }
}

/// StzEngineMatrixUpdateRegion(h, op, r1, r2, c1, c2, val): add val (op other than 1) or multiply by it (op 1) over
/// rows r1..r2 and columns c1..c2, counted from 1 and inclusive, clamped to the matrix.
///
/// The Zig computes each cell's index in i32, which overflows on a matrix of more than 2^31 cells and stops the
/// host partway through the region; here the largest index is checked first, so a refused call changes nothing.
pub fn update_region(m: Option<&Matrix>, op: i32, r1: i32, r2: i32, c1: i32, c2: i32, val: f64) {
    crate::ggml::note_mutation(m);
    let Some(mat) = m else {
        return;
    };
    let nrows = small(mat.rows);
    let ncols = small(mat.cols);
    let rr1 = if r1 < 1 { 1 } else { r1 };
    let cc1 = if c1 < 1 { 1 } else { c1 };
    let rr2 = if r2 > nrows { nrows } else { r2 };
    let cc2 = if c2 > ncols { ncols } else { c2 };
    if rr1 <= rr2 && cc1 <= cc2 {
        (rr2 - 1)
            .checked_mul(ncols)
            .and_then(|x| x.checked_add(cc2 - 1))
            .expect("a cell index past i32 (the Zig engine stops the host partway through the region)");
    }
    let mut d = mat.lock();
    for r in rr1..=rr2 {
        for c in cc1..=cc2 {
            let idx = index((r - 1) * ncols + (c - 1), "cell");
            if op == 1 {
                d[idx] *= val;
            } else {
                d[idx] += val;
            }
        }
    }
}

/// StzEngineMatrixAddMatrix(a, b): a += b; 0, or -1 for a missing matrix, -2 for shapes that differ.
pub fn add_matrix(a: Option<&Matrix>, b: Option<&Matrix>) -> i32 {
    crate::ggml::note_mutation(a);
    let (Some(ma), Some(mb)) = (a, b) else {
        return -1;
    };
    if ma.rows != mb.rows || ma.cols != mb.cols {
        return -2;
    }
    let bd = mb.snapshot();
    for (va, vb) in ma.lock().iter_mut().zip(&bd) {
        *va += vb;
    }
    0
}

// ---- products and shapes -----------------------------------------------------------------------------------------

/// The rows `r0..` of C = A*B that `c_rows` holds, i-k-j: each output element sums its products in ascending k.
fn multiply_rows(av: &[f64], bv: &[f64], c_rows: &mut [f64], k_dim: usize, n: usize, r0: usize) {
    if n == 0 {
        return;
    }
    for (di, c_row) in c_rows.chunks_exact_mut(n).enumerate() {
        let i = r0 + di;
        for k in 0..k_dim {
            let aik = av[i * k_dim + k];
            let b_row = &bv[k * n..k * n + n];
            for (c, bk) in c_row.iter_mut().zip(b_row) {
                *c += aik * bk;
            }
        }
    }
}

/// The Zig's thread count for a product (matrix.zig, matmulThreads): one below 2*256^3 flops, six below 2*512^3,
/// twelve from there; never more than the processors or the rows.
fn matmul_threads(flops: f64, rows: usize) -> usize {
    let t = if flops < 2.0 * 256.0 * 256.0 * 256.0 {
        return 1;
    } else if flops < 2.0 * 512.0 * 512.0 * 512.0 {
        6
    } else {
        12
    };
    let cpus = std::thread::available_parallelism().map_or(1, |c| c.get());
    t.min(cpus).min(rows).max(1)
}

/// C = A*B. Rows are spread over threads as the Zig spreads them; each row is computed by one thread in the serial
/// order and no sum crosses threads, so the answer is the serial one, bit for bit. A band whose thread cannot start
/// is computed here: the answer does not depend on threads being available.
pub fn multiply(a: Option<&Matrix>, b: Option<&Matrix>) -> Option<Matrix> {
    let ma = a?;
    let mb = b?;
    if ma.cols != mb.rows {
        return None;
    }
    let m = ma.rows;
    let k_dim = ma.cols;
    let n = mb.cols;
    let av = ma.snapshot();
    let bv = mb.snapshot();
    let mut cv = zeros(m.checked_mul(n)?)?;
    let nt = matmul_threads(2.0 * m as f64 * k_dim as f64 * n as f64, m);
    if nt <= 1 || n == 0 {
        multiply_rows(&av, &bv, &mut cv, k_dim, n, 0);
        return Some(Matrix::from_vec(m, n, cv));
    }
    let band = m.div_ceil(nt);
    let (av, bv) = (&av[..], &bv[..]);
    std::thread::scope(|s| {
        for (t, c_rows) in cv.chunks_mut(band * n).enumerate() {
            let r0 = t * band;
            // the band is held where both the thread and this loop can take it, once
            let rows = std::sync::Arc::new(std::sync::Mutex::new(Some(c_rows)));
            let theirs = std::sync::Arc::clone(&rows);
            let started = std::thread::Builder::new().spawn_scoped(s, move || {
                if let Some(c) = theirs.lock().ok().and_then(|mut g| g.take()) {
                    multiply_rows(av, bv, c, k_dim, n, r0);
                }
            });
            if started.is_err() {
                if let Some(c) = rows.lock().ok().and_then(|mut g| g.take()) {
                    multiply_rows(av, bv, c, k_dim, n, r0);
                }
            }
        }
    });
    Some(Matrix::from_vec(m, n, cv))
}

pub fn transpose(m: Option<&Matrix>) -> Option<Matrix> {
    let mat = m?;
    let d = mat.lock();
    let mut out = zeros(mat.rows * mat.cols)?;
    for i in 0..mat.rows {
        for j in 0..mat.cols {
            out[j * mat.rows + i] = d[i * mat.cols + j];
        }
    }
    Some(Matrix::from_vec(mat.cols, mat.rows, out))
}

/// Gauss-Jordan with partial pivoting; no matrix when a pivot is below 1e-15.
pub fn inverse(m: Option<&Matrix>) -> Option<Matrix> {
    let mat = m?;
    if mat.rows != mat.cols {
        return None;
    }
    let n = mat.rows;
    let w = 2 * n;
    let mut aug = vec![0.0; n * w];
    {
        let d = mat.lock();
        for i in 0..n {
            for j in 0..n {
                aug[i * w + j] = d[i * n + j];
                aug[i * w + n + j] = if i == j { 1.0 } else { 0.0 };
            }
        }
    }
    for i in 0..n {
        let mut pivot_row = i;
        let mut pivot_val = aug[i * w + i].abs();
        for r in i + 1..n {
            let v = aug[r * w + i].abs();
            if v > pivot_val {
                pivot_val = v;
                pivot_row = r;
            }
        }
        if pivot_val < 1e-15 {
            return None;
        }
        if pivot_row != i {
            for c in 0..w {
                aug.swap(i * w + c, pivot_row * w + c);
            }
        }
        let div = aug[i * w + i];
        for c in 0..w {
            aug[i * w + c] /= div;
        }
        for r in 0..n {
            if r == i {
                continue;
            }
            let factor = aug[r * w + i];
            for c in 0..w {
                aug[r * w + c] -= factor * aug[i * w + c];
            }
        }
    }
    let mut out = zeros(n * n)?;
    for i in 0..n {
        for j in 0..n {
            out[i * n + j] = aug[i * w + n + j];
        }
    }
    Some(Matrix::from_vec(n, n, out))
}

// ---- one square matrix in, a number out ----------------------------------------------------------------------------

pub fn determinant(m: Option<&Matrix>) -> f64 {
    let Some(mat) = m else {
        return 0.0;
    };
    if mat.rows != mat.cols {
        return 0.0;
    }
    linalg::determinant(&mat.lock(), mat.rows)
}

pub fn is_positive_definite(m: Option<&Matrix>) -> i32 {
    let Some(mat) = m else {
        return 0;
    };
    if mat.rows != mat.cols || mat.rows == 0 {
        return 0;
    }
    i32::from(linalg::cholesky(&mat.lock(), mat.rows).positive_definite)
}

/// The 2-norm condition number of a symmetric matrix: infinity when singular, NaN when not symmetric or square.
pub fn condition_number(m: Option<&Matrix>) -> f64 {
    let Some(mat) = m else {
        return f64::NAN;
    };
    if mat.rows != mat.cols || mat.rows == 0 {
        return f64::NAN;
    }
    linalg::condition_number_symmetric(&mat.lock(), mat.rows)
}

/// The rank of a symmetric matrix; -1 when not square, 0 when not symmetric.
pub fn rank(m: Option<&Matrix>) -> i32 {
    let Some(mat) = m else {
        return -1;
    };
    if mat.rows != mat.cols || mat.rows == 0 {
        return -1;
    }
    small(linalg::rank_symmetric(&mat.lock(), mat.rows))
}

/// The rank of any matrix, from its singular values.
pub fn rank_general(m: Option<&Matrix>) -> i32 {
    let Some(mat) = m else {
        return -1;
    };
    small(linalg::rank_of(&mat.lock(), mat.rows, mat.cols))
}

pub fn condition_general(m: Option<&Matrix>) -> f64 {
    let Some(mat) = m else {
        return f64::NAN;
    };
    linalg::condition_number_of(&mat.lock(), mat.rows, mat.cols)
}

// ---- systems ----------------------------------------------------------------------------------------------------

/// Ax = b in one LU: A square, b n*1; no matrix when A is singular or the shapes disagree.
pub fn solve(a: Option<&Matrix>, b: Option<&Matrix>) -> Option<Matrix> {
    let ma = a?;
    let mb = b?;
    if ma.rows != ma.cols {
        return None;
    }
    let n = ma.rows;
    if mb.rows != n || mb.cols != 1 {
        return None;
    }
    let bd = mb.snapshot();
    let mut out = zeros(n)?;
    if !linalg::solve(&ma.lock(), n, &bd, &mut out) {
        return None;
    }
    Some(Matrix::from_vec(n, 1, out))
}

/// min ||Ax - b|| for an m*n A with m >= n, by QR; no matrix when A is rank deficient or the shapes disagree.
pub fn least_squares(a: Option<&Matrix>, b: Option<&Matrix>) -> Option<Matrix> {
    let ma = a?;
    let mb = b?;
    if mb.cols != 1 || mb.rows != ma.rows {
        return None;
    }
    if ma.rows < ma.cols || ma.cols == 0 {
        return None;
    }
    let bd = mb.snapshot();
    let mut out = zeros(ma.cols)?;
    if !linalg::least_squares(&ma.lock(), ma.rows, ma.cols, &bd, &mut out) {
        return None;
    }
    Some(Matrix::from_vec(ma.cols, 1, out))
}

/// x = A+ b, the minimum-norm least-squares solution, for any shape and rank.
pub fn min_norm_solve(a: Option<&Matrix>, b: Option<&Matrix>) -> Option<Matrix> {
    let ma = a?;
    let mb = b?;
    if mb.cols != 1 || mb.rows != ma.rows {
        return None;
    }
    if ma.rows == 0 || ma.cols == 0 {
        return None;
    }
    let bd = mb.snapshot();
    let mut out = zeros(ma.cols)?;
    if !linalg::minimum_norm_solve(&ma.lock(), ma.rows, ma.cols, &bd, &mut out) {
        return None;
    }
    Some(Matrix::from_vec(ma.cols, 1, out))
}

// ---- one square matrix in, one out --------------------------------------------------------------------------------

/// A square matrix's data and order, or None for no matrix or one that is not square.
fn square(m: Option<&Matrix>) -> Option<(&Matrix, usize)> {
    let mat = m?;
    if mat.rows == 0 || mat.rows != mat.cols {
        return None;
    }
    Some((mat, mat.rows))
}

/// The shape every matrix function shares: square in, square out, no matrix on refusal.
fn mat_fn(m: Option<&Matrix>, f: fn(&[f64], usize, &mut [f64]) -> Result<(), FunErr>) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let mut out = zeros(n * n)?;
    f(&mat.lock(), n, &mut out).ok()?;
    Some(Matrix::from_vec(n, n, out))
}

/// Square in, square out, through a linalg routine answering whether it succeeded.
fn square_bool(m: Option<&Matrix>, f: fn(&[f64], usize, &mut [f64]) -> bool) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let mut out = zeros(n * n)?;
    if !f(&mat.lock(), n, &mut out) {
        return None;
    }
    Some(Matrix::from_vec(n, n, out))
}

/// The Cholesky factor L (zeros above the diagonal); no matrix when A is not symmetric positive definite.
pub fn cholesky(m: Option<&Matrix>) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let f = linalg::cholesky(&mat.lock(), n);
    if !f.positive_definite {
        return None;
    }
    let mut out = zeros(n * n)?;
    out.copy_from_slice(&f.l);
    Some(Matrix::from_vec(n, n, out))
}

/// The eigenvalues of a symmetric matrix, descending, as n*1.
pub fn eigenvalues(m: Option<&Matrix>) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let e = linalg::eigen_symmetric(&mat.lock(), n);
    if !e.symmetric {
        return None;
    }
    let mut out = zeros(n)?;
    out.copy_from_slice(&e.values);
    Some(Matrix::from_vec(n, 1, out))
}

/// The eigenvectors of a symmetric matrix: column j belongs to eigenvalue j.
pub fn eigenvectors(m: Option<&Matrix>) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let e = linalg::eigen_symmetric(&mat.lock(), n);
    if !e.symmetric {
        return None;
    }
    let mut out = zeros(n * n)?;
    out.copy_from_slice(&e.vectors);
    Some(Matrix::from_vec(n, n, out))
}

pub fn cholesky_inverse(m: Option<&Matrix>) -> Option<Matrix> {
    square_bool(m, linalg::cholesky_inverse)
}

pub fn cholesky_factor_inverse(m: Option<&Matrix>) -> Option<Matrix> {
    square_bool(m, linalg::cholesky_factor_inverse)
}

pub fn lu_inverse(m: Option<&Matrix>) -> Option<Matrix> {
    square_bool(m, linalg::lu_inverse)
}

/// A^p through the eigendecomposition of a symmetric matrix.
pub fn matrix_power(m: Option<&Matrix>, p: f64) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let mut out = zeros(n * n)?;
    linalg::symmetric_power(&mat.lock(), n, p, &mut out).ok()?;
    Some(Matrix::from_vec(n, n, out))
}

/// A rebuilt from its k leading eigenpairs; no matrix for k below 1.
pub fn eigen_reconstruct(m: Option<&Matrix>, k: i32) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    if k <= 0 {
        return None;
    }
    let mut out = zeros(n * n)?;
    linalg::symmetric_reconstruct(&mat.lock(), n, index(k, "eigenpair count"), &mut out).ok()?;
    Some(Matrix::from_vec(n, n, out))
}

/// P*A = L*U: which factor.
#[derive(PartialEq)]
enum LuPart {
    L,
    U,
    P,
}

fn lu_part(m: Option<&Matrix>, which: LuPart) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let f = linalg::decompose(&mat.lock(), n);
    if f.singular {
        return None;
    }
    let mut out = zeros(n * n)?;
    if which == LuPart::P {
        linalg::lu_permutation(&f, &mut out);
    } else {
        let mut other = vec![0.0; n * n];
        if which == LuPart::L {
            linalg::lu_split(&f, &mut out, &mut other);
        } else {
            linalg::lu_split(&f, &mut other, &mut out);
        }
    }
    Some(Matrix::from_vec(n, n, out))
}

pub fn lu_l(m: Option<&Matrix>) -> Option<Matrix> {
    lu_part(m, LuPart::L)
}

pub fn lu_u(m: Option<&Matrix>) -> Option<Matrix> {
    lu_part(m, LuPart::U)
}

pub fn lu_p(m: Option<&Matrix>) -> Option<Matrix> {
    lu_part(m, LuPart::P)
}

/// Q (m*n) or R (n*n) of a thin QR; no matrix for a wide one.
fn qr_part(m: Option<&Matrix>, want_q: bool) -> Option<Matrix> {
    let mat = m?;
    let rows = mat.rows;
    let cols = mat.cols;
    if cols == 0 || rows < cols {
        return None;
    }
    let f = linalg::qr(&mat.lock(), rows, cols);
    if want_q {
        let mut out = zeros(rows * cols)?;
        linalg::qr_form_q(&f, &mut out);
        Some(Matrix::from_vec(rows, cols, out))
    } else {
        let mut out = zeros(cols * cols)?;
        linalg::qr_form_r(&f, &mut out);
        Some(Matrix::from_vec(cols, cols, out))
    }
}

pub fn qr_q(m: Option<&Matrix>) -> Option<Matrix> {
    qr_part(m, true)
}

pub fn qr_r(m: Option<&Matrix>) -> Option<Matrix> {
    qr_part(m, false)
}

/// A^-1 (A+ for a tall A) through QR, as n*m; no matrix when A is rank deficient or wide.
pub fn qr_inverse(m: Option<&Matrix>) -> Option<Matrix> {
    let mat = m?;
    if mat.rows == 0 || mat.cols == 0 || mat.rows < mat.cols {
        return None;
    }
    let mut out = zeros(mat.cols * mat.rows)?;
    if !linalg::qr_inverse(&mat.lock(), mat.rows, mat.cols, &mut out) {
        return None;
    }
    Some(Matrix::from_vec(mat.cols, mat.rows, out))
}

/// The singular values of any matrix, descending, as min(m,n)*1.
pub fn singular_values(m: Option<&Matrix>) -> Option<Matrix> {
    let mat = m?;
    if mat.cols == 0 || mat.rows == 0 {
        return None;
    }
    let d = linalg::svd_any_shape(&mat.lock(), mat.rows, mat.cols);
    let k = mat.rows.min(mat.cols);
    let mut out = zeros(k)?;
    out.copy_from_slice(&d.values[..k]);
    Some(Matrix::from_vec(k, 1, out))
}

/// The Moore-Penrose pseudo-inverse of any matrix, as n*m.
pub fn pseudo_inverse(m: Option<&Matrix>) -> Option<Matrix> {
    let mat = m?;
    if mat.rows == 0 || mat.cols == 0 {
        return None;
    }
    let mut out = zeros(mat.cols * mat.rows)?;
    if !linalg::pseudo_inverse(&mat.lock(), mat.rows, mat.cols, &mut out) {
        return None;
    }
    Some(Matrix::from_vec(mat.cols, mat.rows, out))
}

/// The best rank-k approximation; no matrix for k below 1, or when the SVD did not converge.
pub fn low_rank(m: Option<&Matrix>, k: i32) -> Option<Matrix> {
    let mat = m?;
    if mat.rows == 0 || mat.cols == 0 || k <= 0 {
        return None;
    }
    let mut out = zeros(mat.rows * mat.cols)?;
    if !linalg::low_rank_approximation(&mat.lock(), mat.rows, mat.cols, index(k, "rank"), &mut out) {
        return None;
    }
    Some(Matrix::from_vec(mat.rows, mat.cols, out))
}

/// [converged, k, U (m*k), S (k), V (n*k)] for SvdFull; None for no matrix.
pub fn svd_full(m: Option<&Matrix>) -> Option<Vec<f64>> {
    let mat = m?;
    if mat.rows == 0 || mat.cols == 0 {
        return None;
    }
    let d = linalg::svd_any_shape(&mat.lock(), mat.rows, mat.cols);
    let k = mat.rows.min(mat.cols);
    let mut out = Vec::with_capacity(2 + mat.rows * k + k + mat.cols * k);
    out.push(if d.converged { 1.0 } else { 0.0 });
    // @floatFromInt
    out.push(k as f64);
    out.extend_from_slice(&d.u[..mat.rows * k]);
    out.extend_from_slice(&d.values[..k]);
    out.extend_from_slice(&d.v[..mat.cols * k]);
    Some(out)
}

// ---- the Schur decomposition and the functions of a general matrix ---------------------------------------------

fn schur_part(m: Option<&Matrix>, want_q: bool) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let d = eigen::schur(&mat.lock(), n).ok()?;
    let mut out = zeros(n * n)?;
    out.copy_from_slice(if want_q { &d.q } else { &d.t });
    Some(Matrix::from_vec(n, n, out))
}

pub fn schur_q(m: Option<&Matrix>) -> Option<Matrix> {
    schur_part(m, true)
}

pub fn schur_t(m: Option<&Matrix>) -> Option<Matrix> {
    schur_part(m, false)
}

pub fn schur_inverse(m: Option<&Matrix>) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let mut out = zeros(n * n)?;
    if !eigen::schur_inverse(&mat.lock(), n, &mut out).ok()? {
        return None;
    }
    Some(Matrix::from_vec(n, n, out))
}

pub fn power_general(m: Option<&Matrix>, p: f64) -> Option<Matrix> {
    let (mat, n) = square(m)?;
    let mut out = zeros(n * n)?;
    eigen::power_general(&mat.lock(), n, p, &mut out).ok()?;
    Some(Matrix::from_vec(n, n, out))
}

pub fn sqrt_general(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::sqrt_general)
}
pub fn exp(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::exp_general)
}
pub fn log(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::log_general)
}
pub fn sin(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::sin_general)
}
pub fn cos(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::cos_general)
}
pub fn tan(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::tan_general)
}
pub fn sinh(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::sinh_general)
}
pub fn cosh(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::cosh_general)
}
pub fn tanh(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::tanh_general)
}
pub fn sec(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::sec_general)
}
pub fn csc(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::csc_general)
}
pub fn cot(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::cot_general)
}
pub fn sech(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::sech_general)
}
pub fn csch(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::csch_general)
}
pub fn coth(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::coth_general)
}
pub fn asin(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::asin_general)
}
pub fn acos(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::acos_general)
}
pub fn atan(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::atan_general)
}
pub fn asinh(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::asinh_general)
}
pub fn acosh(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::acosh_general)
}
pub fn atanh(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::atanh_general)
}
pub fn asec(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::asec_general)
}
pub fn acsc(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::acsc_general)
}
pub fn asech(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::asech_general)
}
pub fn acsch(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::acsch_general)
}
pub fn acot(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::acot_general)
}
pub fn acoth(m: Option<&Matrix>) -> Option<Matrix> {
    mat_fn(m, eigen::acoth_general)
}
