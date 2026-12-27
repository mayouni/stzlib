//! RUST-ODE-SEAM-01 -- the mathematics plane's M7 row 5 (MATH-RK45-01): a system of ordinary differential equations
//! y' = f(t, y), each f_i a tape of part (c) over (t, y1, ..., yn), solved by Dormand-Prince 5(4) with error control,
//! and kept with its continuous extension. A call the Zig never had (engine/rust/PORTING.md section 5), written by the
//! group's owning desk, stzlib-math: there is no Zig twin, and going back to the kept Zig file loses these eight
//! names, which stzOdeSolver then says in words.
//!
//! The method is SciPy's RK45, step for step, so a step count can be compared with SciPy's:
//! * Dormand and Prince's 1980 tableau, first-same-as-last; the step advances with the order-5 solution, and its error
//!   estimate is h K E, with SciPy's E (the difference from the order-4 solution);
//! * the error norm is the root mean square over the components of err_i / (atol + rtol max(|y_i|, |y_new_i|)); a step
//!   is accepted when the norm is below 1, and the next one is h min(10, 0.9 norm^(-1/5)) -- never above h after a
//!   rejection -- while a rejected step shrinks by max(0.2, 0.9 norm^(-1/5));
//! * the first step is Hairer and Wanner's, as SciPy's `select_initial_step` chooses it, with the order 4;
//! * the smallest step is 10 times the spacing of floats at t, as SciPy's;
//! * the continuous extension is Shampine's order-4 interpolant, Q = K^T P with SciPy's P, kept per accepted step:
//!   y(t_old + x h) = y_old + h sum_j Q_j x^(j+1), and its derivative sum_j (j+1) Q_j x^j.
//!
//! Beside SciPy, the DEFECT: at the midpoint of every accepted step the extension's derivative is compared with f at the
//! extension's value, and the largest |y'_i - f_i| / (|f_i| + atol) over the steps and the components is kept. It needs
//! no reference answer (RADAR-PILNO-01).
//!
//! Where SciPy goes on with a NaN, a stage whose f is not finite here rejects the step, which shrinks by the smallest
//! factor, 0.2, as SciPy's arithmetic does with a NaN norm; and a solve that ends on it says so. A y_new that is not
//! finite rejects the step the same way (its infinite scale would make the error 0 and accept it), and a solve that
//! ends on it says the solution, not the right-hand side, left the range of floats. An interval whose length t1 - t0
//! is not finite is refused at the start: its first step would be infinite, and no rejection shrinks an infinite step
//! (both found by the stzlib-rust desk's read, 2026-12-27; base/test/math/ode_limits_narrated.haro holds them).
//!
//! What cannot be solved: a dead handle, or one that names no tape, is refused by the seam, naming the item
//! (`Args::handle_in_list`); every other case answers the null handle 0, and odewhy says why -- no right-hand side, a
//! start of the wrong length, a tape over other variables than t and the unknowns, an interval that does not run
//! forward or is longer than a float can hold, a tolerance not above 0, a start or a right-hand side that is not
//! finite, a solution that leaves the range of floats, the step limit reached, a step below the spacing of floats, or
//! a solution past the size this machine is given.

use crate::lists::{self, Reply};
use crate::part_c::Grad;
use std::ffi::c_int;
use std::sync::Mutex;
use stz_seam::{Answer, RppVal};

// ---- the tableau: Dormand and Prince 1980, as scipy.integrate RK45 holds it -----------------------------------------

const C: [f64; 6] = [0.0, 1.0 / 5.0, 3.0 / 10.0, 4.0 / 5.0, 8.0 / 9.0, 1.0];
const A: [[f64; 5]; 6] = [
    [0.0, 0.0, 0.0, 0.0, 0.0],
    [1.0 / 5.0, 0.0, 0.0, 0.0, 0.0],
    [3.0 / 40.0, 9.0 / 40.0, 0.0, 0.0, 0.0],
    [44.0 / 45.0, -56.0 / 15.0, 32.0 / 9.0, 0.0, 0.0],
    [19372.0 / 6561.0, -25360.0 / 2187.0, 64448.0 / 6561.0, -212.0 / 729.0, 0.0],
    [9017.0 / 3168.0, -355.0 / 33.0, 46732.0 / 5247.0, 49.0 / 176.0, -5103.0 / 18656.0],
];
const B: [f64; 6] = [35.0 / 384.0, 0.0, 500.0 / 1113.0, 125.0 / 192.0, -2187.0 / 6784.0, 11.0 / 84.0];
const E: [f64; 7] = [
    -71.0 / 57600.0,
    0.0,
    71.0 / 16695.0,
    -71.0 / 1920.0,
    17253.0 / 339200.0,
    -22.0 / 525.0,
    1.0 / 40.0,
];
/// Shampine's interpolant: Q = K^T P, row s of P for stage s.
const P: [[f64; 4]; 7] = [
    [1.0, -8048581381.0 / 2820520608.0, 8663915743.0 / 2820520608.0, -12715105075.0 / 11282082432.0],
    [0.0, 0.0, 0.0, 0.0],
    [0.0, 131558114200.0 / 32700410799.0, -68118460800.0 / 10900136933.0, 87487479700.0 / 32700410799.0],
    [0.0, -1754552775.0 / 470086768.0, 14199869525.0 / 1410260304.0, -10690763975.0 / 1880347072.0],
    [0.0, 127303824393.0 / 49829197408.0, -318862633887.0 / 49829197408.0, 701980252875.0 / 199316789632.0],
    [0.0, -282668133.0 / 205662961.0, 2019193451.0 / 616988883.0, -1453857185.0 / 822651844.0],
    [0.0, 40617522.0 / 29380423.0, -110615467.0 / 29380423.0, 69997945.0 / 29380423.0],
];
const SAFETY: f64 = 0.9;
const MIN_FACTOR: f64 = 0.2;
const MAX_FACTOR: f64 = 10.0;
/// -1 / (the error estimator's order + 1)
const ERROR_EXPONENT: f64 = -1.0 / 5.0;
/// The most numbers a solution keeps -- 64 Mi doubles, 512 MB -- because this machine stops dead under memory pressure.
const MOST_KEPT: usize = 1 << 26;

/// A solved system: the accepted steps' times, and for every step the start value and Q, from which the continuous
/// extension and its derivative are read.
pub struct OdeSolution {
    n: usize,
    times: Vec<f64>,
    /// steps x n: the value at each step's start
    y_old: Vec<f64>,
    /// steps x n x 4: each step's Q, row by row
    q: Vec<f64>,
    largest_defect: f64,
}

/// Why the last solve answered 0, process-wide, as gradwhy keeps its reason.
static ODE_WHY: Mutex<String> = Mutex::new(String::new());

fn set_why(w: String) {
    *ODE_WHY.lock().unwrap_or_else(|p| p.into_inner()) = w;
}

/// The right-hand side: one tape per unknown, each over (t, y1, ..., yn), with a node buffer each.
struct Rhs<'g> {
    tapes: Vec<&'g Grad>,
    x: Vec<f64>,
    val: Vec<Vec<f64>>,
}

impl Rhs<'_> {
    /// f(t, y) into `out`; false when a component is not finite.
    fn eval(&mut self, t: f64, y: &[f64], out: &mut [f64]) -> bool {
        self.x[0] = t;
        self.x[1..].copy_from_slice(y);
        let mut finite = true;
        for (i, g) in self.tapes.iter().enumerate() {
            let v = g.value_into(&self.x, &mut self.val[i]);
            out[i] = v;
            finite &= v.is_finite();
        }
        finite
    }
}

/// A number for a reason text: as Rust writes it, or with an exponent when it is very large or very small, so 1.7e308
/// reads as 1.7e308 and not as its 309 digits.
fn num(x: f64) -> String {
    if x != 0.0 && x.is_finite() && (x.abs() >= 1e16 || x.abs() < 1e-4) { format!("{x:e}") } else { format!("{x}") }
}

/// The root mean square of `v`, as SciPy's `norm`: |v|_2 / sqrt(len).
fn rms(v: &[f64]) -> f64 {
    let s: f64 = v.iter().map(|x| x * x).sum();
    // exact: a list's length is far below 2^53
    #[allow(clippy::cast_precision_loss)]
    let n = v.len() as f64;
    (s / n).sqrt()
}

/// SciPy's `select_initial_step` (Hairer, Norsett and Wanner, II.4), with no largest step.
fn initial_step(rhs: &mut Rhs, t0: f64, y0: &[f64], f0: &[f64], span: f64, rtol: f64, atol: f64) -> f64 {
    let n = y0.len();
    let scale: Vec<f64> = y0.iter().map(|y| atol + y.abs() * rtol).collect();
    let d0 = rms(&(0..n).map(|i| y0[i] / scale[i]).collect::<Vec<_>>());
    let d1 = rms(&(0..n).map(|i| f0[i] / scale[i]).collect::<Vec<_>>());
    let mut h0 = if d0 < 1e-5 || d1 < 1e-5 { 1e-6 } else { 0.01 * d0 / d1 };
    h0 = h0.min(span);
    let y1: Vec<f64> = (0..n).map(|i| y0[i] + h0 * f0[i]).collect();
    let mut f1 = vec![0.0; n];
    rhs.eval(t0 + h0, &y1, &mut f1);
    let d2 = rms(&(0..n).map(|i| (f1[i] - f0[i]) / scale[i]).collect::<Vec<_>>()) / h0;
    let h1 = if d1 <= 1e-15 && d2 <= 1e-15 { (h0 * 1e-3).max(1e-6) } else { (0.01 / d1.max(d2)).powf(1.0 / 5.0) };
    (100.0 * h0).min(h1).min(span)
}

/// Why the last attempt at a step was rejected, for the reason a solve that stops there gives.
enum Rejection {
    /// its error estimate was too large
    Error,
    /// a stage's f was not finite
    RightHandSide,
    /// a value of y_new was not finite: the solution left the range of floats
    Solution,
}

/// Solves y' = f(t, y) from y(t0) = y0 to t1; Err is the reason odewhy gives.
#[allow(clippy::too_many_arguments)]
fn integrate(
    tapes: Vec<&Grad>,
    y0: &[f64],
    t0: f64,
    t1: f64,
    rtol: f64,
    atol: f64,
    max_steps: usize,
) -> Result<OdeSolution, String> {
    let n = tapes.len();
    if n == 0 {
        return Err(String::from("there is no right-hand side"));
    }
    if y0.len() != n {
        return Err(format!("the start holds {} values for {n} right-hand sides", y0.len()));
    }
    for (i, g) in tapes.iter().enumerate() {
        if g.vars() != n + 1 {
            return Err(format!(
                "right-hand side {} is a tape over {} variable(s), and it must read t and the {n} unknown(s): {} in all",
                i + 1,
                g.vars(),
                n + 1
            ));
        }
    }
    if !(t1 > t0) {
        return Err(format!("the interval does not run forward: from {} to {}", num(t0), num(t1)));
    }
    if !(t1 - t0).is_finite() {
        return Err(format!(
            "the interval from {} to {} is longer than a float can hold: t1 - t0 is not finite",
            num(t0),
            num(t1)
        ));
    }
    if !(rtol > 0.0) || !(atol > 0.0) {
        return Err(format!("both tolerances are above 0: relative {}, absolute {}", num(rtol), num(atol)));
    }
    if let Some(i) = y0.iter().position(|y| !y.is_finite()) {
        return Err(format!("the start's value {} is {}", i + 1, num(y0[i])));
    }
    if max_steps == 0 {
        return Err(String::from("a solve takes at least one step"));
    }
    let mut rhs = Rhs { x: vec![0.0; n + 1], val: tapes.iter().map(|g| vec![0.0; g.nodes()]).collect(), tapes };

    let mut sol = OdeSolution { n, times: vec![t0], y_old: Vec::new(), q: Vec::new(), largest_defect: 0.0 };
    let mut t = t0;
    let mut y = y0.to_vec();
    let mut f = vec![0.0; n];
    if !rhs.eval(t, &y, &mut f) {
        return Err(format!("the right-hand side is not finite at the start, t = {}", num(t0)));
    }
    let mut h_abs = initial_step(&mut rhs, t0, &y, &f, t1 - t0, rtol, atol);

    let mut k = vec![0.0; 7 * n];
    let mut ys = vec![0.0; n];
    let mut y_new = vec![0.0; n];
    let mut f_new = vec![0.0; n];
    let mut scaled = vec![0.0; n];
    let mut steps = 0_usize;
    while t < t1 {
        if steps == max_steps {
            return Err(format!("stopped after {max_steps} steps at t = {}, before {}", num(t), num(t1)));
        }
        if (steps + 2) * (1 + 5 * n) > MOST_KEPT {
            return Err(format!(
                "the solution would keep more than {MOST_KEPT} numbers ({n} unknowns, {steps} steps by t = {}); loosen \
                 the tolerances or shorten the interval",
                num(t)
            ));
        }
        // ---- one step, SciPy's _step_impl ----
        let min_step = 10.0 * (t.next_up() - t).abs();
        if h_abs < min_step {
            h_abs = min_step;
        }
        let mut rejected = false;
        let mut cause = Rejection::Error;
        let (h, t_new) = loop {
            if !h_abs.is_finite() {
                return Err(format!("the step is not finite at t = {}", num(t)));
            }
            if h_abs < min_step {
                return Err(match cause {
                    Rejection::RightHandSide => format!(
                        "the right-hand side is not finite near t = {}, and the step fell below the spacing of floats \
                         there",
                        num(t)
                    ),
                    Rejection::Solution => format!(
                        "the solution left the range of floats near t = {}: no step from there keeps every value finite",
                        num(t)
                    ),
                    Rejection::Error => format!("the step fell below the spacing of floats at t = {}", num(t)),
                });
            }
            let mut t_new = t + h_abs;
            if t_new > t1 {
                t_new = t1;
            }
            let h = t_new - t;
            h_abs = h.abs();
            // the stages
            k[..n].copy_from_slice(&f);
            let mut finite = true;
            for s in 1..6 {
                for i in 0..n {
                    let mut d = 0.0;
                    for j in 0..s {
                        d += k[j * n + i] * A[s][j];
                    }
                    ys[i] = y[i] + d * h;
                }
                let (_, rest) = k.split_at_mut(s * n);
                finite &= rhs.eval(t + C[s] * h, &ys, &mut rest[..n]);
            }
            for i in 0..n {
                let mut d = 0.0;
                for j in 0..6 {
                    d += k[j * n + i] * B[j];
                }
                y_new[i] = y[i] + h * d;
            }
            finite &= rhs.eval(t + h, &y_new, &mut f_new);
            k[6 * n..].copy_from_slice(&f_new);
            // a y_new past the floats would make the error's scale infinite, and the error 0
            let finite_y = y_new.iter().all(|v| v.is_finite());
            // the error norm
            let norm = if finite && finite_y {
                for i in 0..n {
                    let mut e = 0.0;
                    for s in 0..7 {
                        e += k[s * n + i] * E[s];
                    }
                    let scale = atol + y[i].abs().max(y_new[i].abs()) * rtol;
                    scaled[i] = e * h / scale;
                }
                rms(&scaled)
            } else {
                f64::INFINITY
            };
            if norm < 1.0 {
                let mut factor = if norm == 0.0 { MAX_FACTOR } else { MAX_FACTOR.min(SAFETY * norm.powf(ERROR_EXPONENT)) };
                if rejected {
                    factor = factor.min(1.0);
                }
                h_abs *= factor;
                break (h, t_new);
            }
            cause = if !finite {
                Rejection::RightHandSide
            } else if !finite_y {
                Rejection::Solution
            } else {
                Rejection::Error
            };
            h_abs *= MIN_FACTOR.max(SAFETY * norm.powf(ERROR_EXPONENT));
            rejected = true;
        };
        // ---- accepted: keep the step's continuous extension, and measure its defect at the midpoint ----
        let at = sol.q.len();
        for i in 0..n {
            for j in 0..4 {
                let mut qij = 0.0;
                for s in 0..7 {
                    qij += k[s * n + i] * P[s][j];
                }
                sol.q.push(qij);
            }
        }
        sol.y_old.extend_from_slice(&y);
        let q = &sol.q[at..];
        let (x, mut dy) = (0.5, vec![0.0; n]);
        for i in 0..n {
            let qi = &q[i * 4..i * 4 + 4];
            let (p1, p2, p3) = (x, x * x, x * x * x);
            let p4 = p3 * x;
            ys[i] = h * (qi[0] * p1 + qi[1] * p2 + qi[2] * p3 + qi[3] * p4) + y[i];
            dy[i] = qi[0] + 2.0 * qi[1] * x + 3.0 * qi[2] * p2 + 4.0 * qi[3] * p3;
        }
        let mut fm = vec![0.0; n];
        if rhs.eval(t + 0.5 * h, &ys, &mut fm) {
            for i in 0..n {
                let d = (dy[i] - fm[i]).abs() / (fm[i].abs() + atol);
                if d > sol.largest_defect {
                    sol.largest_defect = d;
                }
            }
        } else {
            sol.largest_defect = f64::INFINITY;
        }
        t = t_new;
        sol.times.push(t);
        std::mem::swap(&mut y, &mut y_new);
        std::mem::swap(&mut f, &mut f_new);
        steps += 1;
    }
    Ok(sol)
}

impl OdeSolution {
    /// The step that holds time t, and t's place in it, x from 0 to 1; refused outside [t0, t1].
    fn place(&self, t: f64) -> Result<(usize, f64, f64), String> {
        let last = self.times.len() - 1;
        let (t0, t1) = (self.times[0], self.times[last]);
        if !(t >= t0 && t <= t1) {
            return Err(format!("the time {} is outside the solved interval, {} to {}", num(t), num(t0), num(t1)));
        }
        let s = self.times.partition_point(|&x| x <= t).saturating_sub(1).min(last - 1);
        let h = self.times[s + 1] - self.times[s];
        Ok((s, (t - self.times[s]) / h, h))
    }
}

/// odesolve(tapes, start, t0, t1, relative tolerance, absolute tolerance, most steps) -> a solution's handle, or 0
/// (odewhy says why)
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn solve(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineodesolve", args, argc, out, |a, vals| {
            a.expect(7)?;
            let ids = a.list_f64(1)?;
            let mut tapes = Vec::with_capacity(ids.len());
            for (i, id) in ids.iter().enumerate() {
                tapes.push(a.handle_in_list::<Grad>(1, i + 1, *id)?);
            }
            let y0 = lists::numbers(a, vals, 2)?.unwrap_or_default();
            let (t0, t1, rtol, atol) = (a.finite(3)?, a.finite(4)?, a.finite(5)?, a.finite(6)?);
            let max_steps = a.usize(7)?;
            match integrate(tapes, &y0, t0, t1, rtol, atol, max_steps) {
                Ok(sol) => {
                    set_why(String::new());
                    Ok(Reply::Value(stz_seam::store(sol, a)?))
                }
                Err(w) => {
                    set_why(w);
                    Ok(Reply::Value(Answer::Int(0)))
                }
            }
        })
    }
}

/// odewhy() -> why the last solve answered 0, in words; empty after a solve that finished
pub fn why() -> Result<Vec<u8>, String> {
    Ok(ODE_WHY.lock().unwrap_or_else(|p| p.into_inner()).as_bytes().to_vec())
}

/// odesteps(solution) -> the accepted steps
pub fn steps(s: &OdeSolution) -> Result<usize, String> {
    Ok(s.times.len() - 1)
}

/// odetimes(solution) -> the accepted steps' times, t0 first and t1 last
pub fn times(s: &OdeSolution) -> Result<Vec<f64>, String> {
    Ok(s.times.clone())
}

/// odeat(solution, t) -> y(t), from the continuous extension of the step that holds t
pub fn at(s: &OdeSolution, t: f64) -> Result<Vec<f64>, String> {
    let (st, x, h) = s.place(t)?;
    let (p1, p2, p3) = (x, x * x, x * x * x);
    let p4 = p3 * x;
    Ok((0..s.n)
        .map(|i| {
            let qi = &s.q[(st * s.n + i) * 4..(st * s.n + i) * 4 + 4];
            h * (qi[0] * p1 + qi[1] * p2 + qi[2] * p3 + qi[3] * p4) + s.y_old[st * s.n + i]
        })
        .collect())
}

/// odederivativeat(solution, t) -> y'(t), the derivative of the same extension
pub fn derivative_at(s: &OdeSolution, t: f64) -> Result<Vec<f64>, String> {
    let (st, x, _) = s.place(t)?;
    Ok((0..s.n)
        .map(|i| {
            let qi = &s.q[(st * s.n + i) * 4..(st * s.n + i) * 4 + 4];
            qi[0] + 2.0 * qi[1] * x + 3.0 * qi[2] * x * x + 4.0 * qi[3] * x * x * x
        })
        .collect())
}

/// odelargestdefect(solution) -> the largest |y'_i - f_i| / (|f_i| + atol) at the accepted steps' midpoints
pub fn largest_defect(s: &OdeSolution) -> Result<f64, String> {
    Ok(s.largest_defect)
}

/// odefree(solution) -> 1, or 0 for the null handle; the handle is released, so every copy of it goes stale
pub fn free(s: Option<OdeSolution>) -> Result<i32, String> {
    Ok(i32::from(s.is_some()))
}
