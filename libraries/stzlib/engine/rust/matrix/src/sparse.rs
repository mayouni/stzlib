//! Compressed Sparse Row matrices, ported from engine/src/sparse.zig (stzlib 9f08c4dec), and the eight sparse names
//! of the bridge.
//!
//! The Zig stores a sparse matrix in the same handle table, under the same tag, as a dense one, and casts whichever
//! it is handed: a dense handle given to a sparse name is read as a sparse matrix. Here the two are two types, and a
//! handle of the one given where the other is wanted is refused at the seam.

use crate::matrix::{self, Matrix};

/// CSR: row i's stored values are values[row_ptr[i] .. row_ptr[i + 1]], with their columns in col_idx.
pub struct Sparse {
    values: Vec<f64>,
    col_idx: Vec<usize>,
    row_ptr: Vec<usize>,
    rows: usize,
    cols: usize,
}

impl Sparse {
    fn density(&self) -> f64 {
        let total = self.rows * self.cols;
        if total == 0 {
            return 0.0;
        }
        // @floatFromInt, twice
        self.values.len() as f64 / total as f64
    }
}

/// Build CSR from a dense matrix, dropping every |v| <= tol.
fn from_dense(m: &Matrix, tol: f64) -> Sparse {
    let data = m.lock();
    let count = data.iter().filter(|v| v.abs() > tol).count();
    let mut values = Vec::with_capacity(count);
    let mut col_idx = Vec::with_capacity(count);
    let mut row_ptr = Vec::with_capacity(m.rows() + 1);
    for i in 0..m.rows() {
        row_ptr.push(values.len());
        let base = i * m.cols();
        for j in 0..m.cols() {
            let v = data[base + j];
            if v.abs() > tol {
                values.push(v);
                col_idx.push(j);
            }
        }
    }
    row_ptr.push(values.len());
    Sparse { values, col_idx, row_ptr, rows: m.rows(), cols: m.cols() }
}

/// StzEngineSparseFromMatrix(matrix, tol): the null handle 0 for no matrix.
pub fn from_matrix(m: Option<&Matrix>, tol: f64) -> Option<Sparse> {
    m.map(|mat| from_dense(mat, tol))
}

/// StzEngineSparseFree: a stale or null handle frees nothing.
pub fn free(s: Option<Sparse>) {
    drop(s);
}

pub fn nnz(s: Option<&Sparse>) -> usize {
    s.map_or(0, |sp| sp.values.len())
}

pub fn density(s: Option<&Sparse>) -> f64 {
    s.map_or(0.0, Sparse::density)
}

pub fn rows(s: Option<&Sparse>) -> usize {
    s.map_or(0, |sp| sp.rows)
}

pub fn cols(s: Option<&Sparse>) -> usize {
    s.map_or(0, |sp| sp.cols)
}

/// The dense form back; at tol 0 it is the original, bit for bit.
pub fn to_matrix(s: Option<&Sparse>) -> Option<Matrix> {
    let sp = s?;
    let mut out = matrix::zeros(sp.rows * sp.cols)?;
    for i in 0..sp.rows {
        let base = i * sp.cols;
        for k in sp.row_ptr[i]..sp.row_ptr[i + 1] {
            out[base + sp.col_idx[k]] = sp.values[k];
        }
    }
    Some(Matrix::from_vec(sp.rows, sp.cols, out))
}

/// C = A*B with A sparse (m*k) and B dense (k*n); the null handle 0 when the shapes disagree. Each output element
/// sums its terms in ascending k, as the dense kernel does.
pub fn multiply(s: Option<&Sparse>, b: Option<&Matrix>) -> Option<Matrix> {
    let sp = s?;
    let b = b?;
    if sp.cols != b.rows() {
        return None;
    }
    let n = b.cols();
    let bd = b.snapshot();
    let mut out = matrix::zeros(sp.rows * n)?;
    for i in 0..sp.rows {
        let c_row = &mut out[i * n..i * n + n];
        for k in sp.row_ptr[i]..sp.row_ptr[i + 1] {
            let a = sp.values[k];
            let b_row = &bd[sp.col_idx[k] * n..sp.col_idx[k] * n + n];
            for (c, bv) in c_row.iter_mut().zip(b_row) {
                *c += a * bv;
            }
        }
    }
    Some(Matrix::from_vec(sp.rows, n, out))
}
