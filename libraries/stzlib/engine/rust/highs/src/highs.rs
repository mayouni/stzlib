//! The highs group: linear and integer programming through HiGHS 1.16.0, vendored (stzlib-logic R7). Ported from
//! engine/src/highs.zig (stzlib 9f08c4dec) function for function; the bridge, ring_bridge_highs.zig, is native.rs.
//!
//! HiGHS stands BESIDE the engine's own simplex (optim.zig): it takes the same dense model -- objective, bounds,
//! integrality, a row-major matrix, a sense per row (-1 <=, 0 =, 1 >=) and the right-hand sides. EVERY SOLUTION IS
//! CHECKED before it is returned (`violation`), and one that fails is reported as such (status 6), never as optimal.
//! HiGHS runs with one thread, its output off, and a time limit when one is given; its extras library is not loaded.
//!
//! Every HiGHS call is here, each with its SAFETY comment; the declarations are ffi.rs.

use crate::ffi::{self, HighsInt};
use std::ffi::{CStr, c_void};

pub const TOL: f64 = 1e-6;

/// The codes of optim.zig, and two of HiGHS's own: 0 optimal, 1 unbounded, 2 infeasible, 3 a limit stopped it, 4
/// refused (the model does not hold together), 6 a solution that failed its check.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Optimal = 0,
    Unbounded = 1,
    Infeasible = 2,
    Limit = 3,
    Refused = 4,
    CheckFailed = 6,
}

pub struct Answer {
    pub status: Status,
    pub objective: f64,
    /// simplex iterations
    pub iterations: HighsInt,
    /// branch-and-bound nodes
    pub nodes: i64,
    /// the largest violation the check found
    pub worst: f64,
    /// the values, when optimal
    pub values: Vec<f64>,
    /// HiGHS's own model status, for the record
    pub highs_status: HighsInt,
}

impl Answer {
    fn of(status: Status) -> Answer {
        Answer { status, objective: 0.0, iterations: 0, nodes: 0, worst: 0.0, values: Vec::new(), highs_status: 0 }
    }
}

/// The dense model, as the bridge reads it.
pub struct Model {
    pub n: usize,
    pub m: usize,
    pub obj: Vec<f64>,
    pub maximize: bool,
    pub lb: Vec<f64>,
    /// f64::INFINITY for none
    pub ub: Vec<f64>,
    pub is_int: Vec<bool>,
    /// m * n, row-major
    pub mat: Vec<f64>,
    /// -1 <=, 0 =, 1 >=
    pub sense: Vec<i8>,
    pub rhs: Vec<f64>,
}

fn scaled(x: f64) -> f64 {
    TOL * (1.0 + x.abs())
}

/// The largest violation of the model by x; 0 when x keeps every row, bound and integrality within tolerance.
pub fn violation(m: &Model, x: &[f64]) -> f64 {
    let mut worst: f64 = 0.0;
    for j in 0..m.n {
        if x[j] < m.lb[j] - scaled(m.lb[j]) {
            worst = worst.max(m.lb[j] - x[j]);
        }
        if !m.ub[j].is_infinite() && x[j] > m.ub[j] + scaled(m.ub[j]) {
            worst = worst.max(x[j] - m.ub[j]);
        }
        if m.is_int[j] && (x[j] - x[j].round()).abs() > scaled(x[j]) {
            worst = worst.max((x[j] - x[j].round()).abs());
        }
    }
    for i in 0..m.m {
        let mut act: f64 = 0.0;
        for j in 0..m.n {
            act += m.mat[i * m.n + j] * x[j];
        }
        let r = m.rhs[i];
        let over = act - r;
        match m.sense[i] {
            -1 => {
                if over > scaled(r) {
                    worst = worst.max(over);
                }
            }
            1 => {
                if -over > scaled(r) {
                    worst = worst.max(-over);
                }
            }
            _ => {
                if over.abs() > scaled(r) {
                    worst = worst.max(over.abs());
                }
            }
        }
    }
    worst
}

/// A HiGHS instance, destroyed when dropped.
struct Highs(*mut c_void);

impl Drop for Highs {
    fn drop(&mut self) {
        // SAFETY: self.0 is the instance Highs_create made, destroyed once, here.
        unsafe { ffi::Highs_destroy(self.0) };
    }
}

/// Solves the model with HiGHS within `ms` milliseconds (0: no limit). None when HiGHS could not start.
pub fn solve(m: &Model, ms: u32) -> Option<Answer> {
    // SAFETY: Highs_create takes nothing and answers a new instance or null.
    let raw = unsafe { ffi::Highs_create() };
    if raw.is_null() {
        return None;
    }
    let h = Highs(raw);
    // SAFETY: h.0 is a live instance; the option names are zero-terminated texts HiGHS defines.
    unsafe {
        let _ = ffi::Highs_setBoolOptionValue(h.0, c"output_flag".as_ptr(), 0);
        let _ = ffi::Highs_setIntOptionValue(h.0, c"threads".as_ptr(), 1);
        if ms > 0 {
            let _ = ffi::Highs_setDoubleOptionValue(h.0, c"time_limit".as_ptr(), f64::from(ms) / 1000.0);
        }
    }
    // SAFETY: h.0 is a live instance.
    let inf = unsafe { ffi::Highs_getInfinity(h.0) };
    // rows as HiGHS wants them: lower and upper bounds, and the matrix's nonzeros row by row
    let mut row_lo = Vec::with_capacity(m.m);
    let mut row_up = Vec::with_capacity(m.m);
    for i in 0..m.m {
        row_lo.push(if m.sense[i] == -1 { -inf } else { m.rhs[i] });
        row_up.push(if m.sense[i] == 1 { inf } else { m.rhs[i] });
    }
    let mut col_up = Vec::with_capacity(m.n);
    let mut integ: Vec<HighsInt> = Vec::with_capacity(m.n);
    for j in 0..m.n {
        col_up.push(if m.ub[j].is_infinite() { inf } else { m.ub[j] });
        integ.push(HighsInt::from(m.is_int[j]));
    }
    let mut start: Vec<HighsInt> = Vec::with_capacity(m.m + 1);
    let mut index: Vec<HighsInt> = Vec::new();
    let mut value: Vec<f64> = Vec::new();
    // HiGHS counts in 32 bits: a column, a row or a nonzero past i32 is a model it cannot hold (Zig's @intCast stops
    // the host there; here it is refused)
    let Ok(n32) = HighsInt::try_from(m.n) else { return Some(Answer::of(Status::Refused)) };
    let Ok(m32) = HighsInt::try_from(m.m) else { return Some(Answer::of(Status::Refused)) };
    for i in 0..m.m {
        let Ok(s) = HighsInt::try_from(index.len()) else { return Some(Answer::of(Status::Refused)) };
        start.push(s);
        for j in 0..m.n {
            let v = m.mat[i * m.n + j];
            if v != 0.0 {
                let Ok(jj) = HighsInt::try_from(j) else { return Some(Answer::of(Status::Refused)) };
                index.push(jj);
                value.push(v);
            }
        }
    }
    let Ok(nz) = HighsInt::try_from(index.len()) else { return Some(Answer::of(Status::Refused)) };
    start.push(nz);
    // an empty matrix still needs valid pointers
    let one_i: [HighsInt; 1] = [0];
    let one_f: [f64; 1] = [0.0];
    let index_ptr = if index.is_empty() { one_i.as_ptr() } else { index.as_ptr() };
    let value_ptr = if value.is_empty() { one_f.as_ptr() } else { value.as_ptr() };
    // SAFETY: h.0 is live; every array holds the length HiGHS reads for these counts (n columns, m rows, m + 1
    // starts, nz indexes and values, or one element each when nz is 0), and lives for the call.
    let rc = unsafe {
        ffi::Highs_passMip(
            h.0,
            n32,
            m32,
            nz,
            ffi::FORMAT_ROWWISE,
            if m.maximize { ffi::SENSE_MAX } else { ffi::SENSE_MIN },
            0.0,
            m.obj.as_ptr(),
            m.lb.as_ptr(),
            col_up.as_ptr(),
            row_lo.as_ptr(),
            row_up.as_ptr(),
            start.as_ptr(),
            index_ptr,
            value_ptr,
            integ.as_ptr(),
        )
    };
    if rc < 0 {
        return Some(Answer::of(Status::Refused));
    }
    // SAFETY: h.0 is live and holds the model just passed.
    let highs_status = unsafe {
        let _ = ffi::Highs_run(h.0);
        ffi::Highs_getModelStatus(h.0)
    };
    let mut res = Answer::of(match highs_status {
        7 => Status::Optimal,
        8 | 9 => Status::Infeasible,
        10 => Status::Unbounded,
        13 | 14 | 16 | 17 | 19 => Status::Limit,
        _ => Status::Refused,
    });
    res.highs_status = highs_status;
    let mut it: HighsInt = 0;
    let mut nodes: i64 = 0;
    // SAFETY: h.0 is live; the info names are zero-terminated texts HiGHS defines; each value is written by its call.
    unsafe {
        let _ = ffi::Highs_getIntInfoValue(h.0, c"simplex_iteration_count".as_ptr(), &mut it);
        let _ = ffi::Highs_getInt64InfoValue(h.0, c"mip_node_count".as_ptr(), &mut nodes);
    }
    res.iterations = it;
    res.nodes = nodes.max(0);
    if res.status == Status::Optimal {
        let mut values = vec![0.0; m.n];
        // SAFETY: h.0 is live; values holds n doubles, one per column; the duals and row values are not asked.
        unsafe {
            let _ = ffi::Highs_getSolution(h.0, values.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            res.objective = ffi::Highs_getObjectiveValue(h.0);
        }
        res.worst = violation(m, &values);
        res.values = values;
        if res.worst > 0.0 {
            res.status = Status::CheckFailed;
        }
    }
    Some(res)
}

/// The version of the vendored HiGHS, such as "1.16.0".
pub fn version() -> Vec<u8> {
    // SAFETY: Highs_version answers a zero-terminated text HiGHS holds for the life of the process.
    let v = unsafe { ffi::Highs_version() };
    if v.is_null() {
        return Vec::new();
    }
    // SAFETY: v is non-null and zero-terminated, as above.
    unsafe { CStr::from_ptr(v) }.to_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> Model {
        Model {
            n: 2,
            m: 2,
            obj: vec![3.0, 2.0],
            maximize: true,
            lb: vec![0.0, 0.0],
            ub: vec![40.0, f64::INFINITY],
            is_int: vec![false, true],
            mat: vec![1.0, 1.0, 2.0, 1.0],
            sense: vec![-1, -1],
            rhs: vec![50.0, 80.0],
        }
    }

    #[test]
    fn the_check() {
        let m = model();
        assert_eq!(violation(&m, &[30.0, 20.0]), 0.0);
        assert_eq!(violation(&m, &[31.0, 20.0]), 2.0);
        assert_eq!(violation(&m, &[30.0, 20.5]), 0.5);
    }

    #[test]
    fn highs_solves_the_first_model() {
        let r = solve(&model(), 0).expect("HiGHS starts");
        assert_eq!(r.status, Status::Optimal);
        assert!((r.objective - 130.0).abs() <= 1e-6 * 131.0);
        assert_eq!(version(), b"1.16.0");
    }
}
