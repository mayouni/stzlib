//! RADAR-SMOOTHLSQ-01 (RUST-ODE-SEAM-01 part (b)) -- least squares with a smoothing term, calls the Zig never had
//! (engine/rust/PORTING.md section 5), written by the group's owning desk, stzlib-math. Going back to the kept Zig
//! file loses these two names, which stzMatrix then says in words.
//!
//! The x that minimises |A x - b|^2 + s |D x|^2, where D takes the differences of x of order 0 (x itself: ridge), 1 or
//! 2 (the curvature), is the least-squares solution of the STACKED system [A; sqrt(s) D] x = [b; 0], solved here by
//! the crate's Householder QR (`linalg::qr`, `linalg::qr_solve`), so no matrix is squared and the condition number
//! met is A's, not A'A's.
//!
//! With no s given, s is chosen by GENERALISED CROSS-VALIDATION (Golub, Heath and Wahba, 1979):
//!     GCV(s) = m |A x_s - b|^2 / (m - trace(H_s))^2,    H_s = A (A'A + s D'D)^-1 A',
//! and trace(H_s) comes from the same factorisation: the stacked matrix is Q R, its first m rows are A = Q1 R, so
//! H_s = Q1 R (R'R)^-1 R' Q1' = Q1 Q1', whose trace is the squared norm of Q1. s runs over rho 10^g, with
//! rho = |A|_F^2 / |D|_F^2 so the choice does not move when A and b are given in other units, on the grid
//! g = -12 + k/10, k = 0 ... 140; the best point is refused when it is not finite and refined by golden section on g
//! within one grid step on each side, to a width of 1e-6. Each score costs a QR of an (m + rows of D) x n matrix and
//! its thin Q, so the choice costs about 170 of them: milliseconds for n = 40, about a minute for n = 500.

use crate::linalg;
use crate::matrix::Matrix;

/// D, the differences of order 0, 1 or 2 over n values, row by row: (its values, its row count).
fn differences(n: usize, order: usize) -> (Vec<f64>, usize) {
    let rows = n - order;
    let mut d = vec![0.0; rows * n];
    for i in 0..rows {
        match order {
            0 => d[i * n + i] = 1.0,
            1 => {
                d[i * n + i] = -1.0;
                d[i * n + i + 1] = 1.0;
            }
            _ => {
                d[i * n + i] = 1.0;
                d[i * n + i + 1] = -2.0;
                d[i * n + i + 2] = 1.0;
            }
        }
    }
    (d, rows)
}

/// One problem: A (m x n, row by row), b, and D (p x n).
struct Problem {
    a: Vec<f64>,
    m: usize,
    n: usize,
    b: Vec<f64>,
    d: Vec<f64>,
    p: usize,
}

/// The checks both calls make, then the problem.
fn problem(a: &Matrix, b: &[f64], order: usize) -> Result<Problem, String> {
    let (m, n) = (a.rows(), a.cols());
    if m == 0 || n == 0 {
        return Err(String::from("the matrix is empty"));
    }
    if b.len() != m {
        return Err(format!("the observations hold {} values for {m} rows: give one observation per row", b.len()));
    }
    if order > 2 {
        return Err(format!("the order of the differences is 0, 1 or 2, not {order}"));
    }
    if n <= order {
        return Err(format!("differences of order {order} need at least {} unknowns, and the matrix has {n} columns", order + 1));
    }
    let (d, p) = differences(n, order);
    if m + p < n {
        return Err(format!("the smoothed system has {} rows for {n} unknowns", m + p));
    }
    Ok(Problem { a: a.snapshot(), m, n, b: b.to_vec(), d, p })
}

impl Problem {
    /// The QR factorisation of [A; sqrt(s) D].
    fn factor(&self, s: f64) -> linalg::Qr {
        let r = s.sqrt();
        let mut st = Vec::with_capacity((self.m + self.p) * self.n);
        st.extend_from_slice(&self.a[..self.m * self.n]);
        st.extend(self.d.iter().map(|v| r * v));
        linalg::qr(&st, self.m + self.p, self.n)
    }

    /// x_s, with the factorisation it came from; None when the stacked system's columns are dependent.
    fn solve(&self, s: f64) -> Option<(Vec<f64>, linalg::Qr)> {
        let f = self.factor(s);
        let rows = self.m + self.p;
        let mut rhs = vec![0.0; rows];
        rhs[..self.m].copy_from_slice(&self.b);
        let mut x = vec![0.0; self.n];
        let mut scratch = vec![0.0; rows];
        if linalg::qr_solve(&f, &rhs, &mut x, &mut scratch) { Some((x, f)) } else { None }
    }

    /// GCV(s); infinite when it cannot be computed (dependent columns, a trace of m, a value that is not finite).
    fn gcv(&self, s: f64) -> f64 {
        let Some((x, f)) = self.solve(s) else {
            return f64::INFINITY;
        };
        let (m, n) = (self.m, self.n);
        let mut q = vec![0.0; (m + self.p) * n];
        linalg::qr_form_q(&f, &mut q);
        let trace: f64 = q[..m * n].iter().map(|v| v * v).sum();
        let mut resid = 0.0;
        for i in 0..m {
            let mut r = -self.b[i];
            for j in 0..n {
                r += self.a[i * n + j] * x[j];
            }
            resid += r * r;
        }
        // exact: a row count is far below 2^53
        #[allow(clippy::cast_precision_loss)]
        let mf = m as f64;
        let den = (mf - trace) * (mf - trace);
        let g = mf * resid / den;
        if g.is_finite() { g } else { f64::INFINITY }
    }

    /// rho = |A|_F^2 / |D|_F^2, the unit the grid of s is counted in.
    fn rho(&self) -> f64 {
        let fa: f64 = self.a.iter().map(|v| v * v).sum();
        let fd: f64 = self.d.iter().map(|v| v * v).sum();
        fa / fd
    }

    /// The s with the least GCV: the grid, then golden section on g around its best point.
    fn choose(&self) -> Result<f64, String> {
        let rho = self.rho();
        if !(rho > 0.0) || !rho.is_finite() {
            return Err(format!("the matrix's size, |A|^2 / |D|^2 = {rho}, gives no scale for the smoothing"));
        }
        let score = |g: f64| self.gcv(rho * 10f64.powf(g));
        let grid = |k: usize| -> f64 {
            // exact: k is at most 140
            #[allow(clippy::cast_precision_loss)]
            let kf = k as f64;
            -12.0 + kf / 10.0
        };
        let (mut best, mut best_k) = (f64::INFINITY, None);
        for k in 0..=140 {
            let v = score(grid(k));
            if v < best {
                best = v;
                best_k = Some(k);
            }
        }
        let Some(k) = best_k else {
            return Err(String::from(
                "no smoothing on the grid gives a finite cross-validation score: the columns stay dependent",
            ));
        };
        let (mut lo, mut hi) = (grid(k.saturating_sub(1)), grid((k + 1).min(140)));
        let phi = (5.0_f64.sqrt() - 1.0) / 2.0;
        let (mut a, mut c) = (hi - phi * (hi - lo), lo + phi * (hi - lo));
        let (mut fa, mut fc) = (score(a), score(c));
        while hi - lo > 1e-6 {
            if fa < fc {
                hi = c;
                c = a;
                fc = fa;
                a = hi - phi * (hi - lo);
                fa = score(a);
            } else {
                lo = a;
                a = c;
                fa = fc;
                c = lo + phi * (hi - lo);
                fc = score(c);
            }
        }
        Ok(rho * 10f64.powf((lo + hi) / 2.0))
    }
}

/// matrixsmoothedleastsquares(A, b, s, order) -> the x that minimises |A x - b|^2 + s |D x|^2, one value per column
pub fn solve(a: &Matrix, b: &[f64], s: f64, order: usize) -> Result<Vec<f64>, String> {
    if !(s >= 0.0) {
        return Err(format!("the smoothing is 0 or above, not {s}"));
    }
    let pr = problem(a, b, order)?;
    match pr.solve(s) {
        Some((x, _)) => Ok(x),
        None => Err(format!(
            "the columns are dependent even with the smoothing s = {s}: no single x minimises the sum; give a larger \
             smoothing or another order"
        )),
    }
}

/// matrixchoosesmoothing(A, b, order) -> the s with the least generalised cross-validation score
pub fn choose(a: &Matrix, b: &[f64], order: usize) -> Result<f64, String> {
    problem(a, b, order)?.choose()
}
