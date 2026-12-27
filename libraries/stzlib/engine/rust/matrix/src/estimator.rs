//! RADAR-ESTIMATOR-01 -- a linear estimator (a Kalman filter) with a gate, a journal, and a state that says it is
//! lost. Calls the Zig never had (engine/rust/PORTING.md section 5), written by the group's owning desk, stzlib-math;
//! going back to the kept Zig file loses these ten names, which stzEstimator then says in words.
//!
//! It keeps n unknowns x with their certainty P (a covariance) and joins two sources: a drifting one through Predict,
//!     x <- F x + B u,   P <- F P F' + Q        (u a known input, such as a measured speed)
//! and occasional measurements z of H x with noise R through Correct,
//!     v = z - H x,  S = H P H' + R,  d2 = v' S^-1 v,  the distance sqrt(d2) in deviations,
//!     K = P H' S^-1,  x <- x + K v,  P <- P - K (H P)            (when the correction is accepted).
//!
//! THE GATE refuses a correction whose distance passes g deviations (d2 > g^2). A gate alone can be fooled for good: a
//! wrong correction accepted moves the estimate, and every true one after it is refused (in Radar's case, one run in a
//! hundred). So the estimator keeps its last w decisions, and SAYS IT IS LOST when they hold at least k refusals, k the
//! smallest count whose binomial tail P(at least k of w refused) under the declared share of wrong corrections p is at
//! most alpha: refusals that the declared noise does not explain. The correction that says it is not applied.
//!
//! WHILE LOST, no correction is applied until two in a row agree with each other, (v - v_held)' (2R)^-1 (v - v_held)
//! <= g^2: one wrong correction cannot reopen it, two wrong ones that agree rarely do. It then widens its certainty by
//! the evidence, P <- max(1, d2) P, applies the correction, and is on PROBATION for the next two: a refusal there says
//! lost again at once. Studied on Radar's case, 4,000 runs (base/test/math/_gen_estimator_reference.py): the runs that
//! end lost go from 42 with the gate alone to the few the study prints, and the estimator says so in most of them.
//!
//! Every correction is written in the journal: the step (Predicts so far), accepted or refused, its distance, and its
//! event (0 none, 1 said lost, 2 reopened).

use crate::linalg;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Normal,
    Lost,
    Probation,
}

struct State {
    n: usize,
    m: usize,
    k_in: usize,
    x: Vec<f64>,
    p: Vec<f64>,
    f: Vec<f64>,
    q: Vec<f64>,
    b: Vec<f64>,
    h: Vec<f64>,
    r: Vec<f64>,
    gate: f64,
    window: usize,
    lost_at: usize,
    mode: Mode,
    recent: VecDeque<bool>,
    held: Option<Vec<f64>>,
    probation: usize,
    step: u64,
    journal: Vec<[f64; 4]>,
}

/// The estimator a handle names: its state behind a lock, since Predict and Correct change it through a shared handle.
pub struct Estimator {
    s: Mutex<State>,
}

const PROBATION: usize = 2;

impl Estimator {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.s.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// The smallest k with P(at least k of w refused) <= alpha when each is refused with probability p; w + 1 when none is.
fn lost_count(w: usize, p: f64, alpha: f64) -> usize {
    for k in 1..=w {
        let mut tail = 0.0;
        for j in k..=w {
            tail += binomial(w, j) * p.powi(i32::try_from(j).unwrap_or(i32::MAX))
                * (1.0 - p).powi(i32::try_from(w - j).unwrap_or(i32::MAX));
        }
        if tail <= alpha {
            return k;
        }
    }
    w + 1
}

fn binomial(n: usize, k: usize) -> f64 {
    let mut c = 1.0;
    for i in 0..k {
        // exact: n and k are window sizes, far below 2^53
        #[allow(clippy::cast_precision_loss)]
        let (num, den) = ((n - i) as f64, (i + 1) as f64);
        c = c * num / den;
    }
    c
}

/// a (r x k) times b (k x c), row by row.
fn mul(a: &[f64], b: &[f64], r: usize, k: usize, c: usize) -> Vec<f64> {
    let mut out = vec![0.0; r * c];
    for i in 0..r {
        for j in 0..c {
            let mut s = 0.0;
            for t in 0..k {
                s += a[i * k + t] * b[t * c + j];
            }
            out[i * c + j] = s;
        }
    }
    out
}

fn transpose(a: &[f64], r: usize, c: usize) -> Vec<f64> {
    let mut out = vec![0.0; r * c];
    for i in 0..r {
        for j in 0..c {
            out[j * r + i] = a[i * c + j];
        }
    }
    out
}

/// S^-1 y for a symmetric positive-definite S (m x m), symmetrised first: rounding can leave H P H' + R a little
/// asymmetric, and the factorisation reads exact symmetry.
fn solve_sym(s: &[f64], m: usize, y: &[f64]) -> Result<Vec<f64>, String> {
    let mut sym = s.to_vec();
    for i in 0..m {
        for j in 0..i {
            let v = 0.5 * (s[i * m + j] + s[j * m + i]);
            sym[i * m + j] = v;
            sym[j * m + i] = v;
        }
    }
    let f = linalg::cholesky(&sym, m);
    let mut out = vec![0.0; m];
    if linalg::cholesky_solve(&f, y, &mut out) {
        Ok(out)
    } else {
        Err(String::from("the certainty of the measurement, H P H' + R, is not positive definite"))
    }
}

fn square(len: usize, n: usize, what: &str) -> Result<(), String> {
    if len == n * n { Ok(()) } else { Err(format!("{what} holds {len} values where {n} x {n} = {} are wanted", n * n)) }
}

/// estimatornew(x0, P0, F, Q, H, R) -> an estimator; every matrix row by row, n from x0 and m from H
pub fn new(x0: &[f64], p0: &[f64], f: &[f64], q: &[f64], h: &[f64], r: &[f64]) -> Result<Estimator, String> {
    let n = x0.len();
    if n == 0 {
        return Err(String::from("the estimate has no unknown: x0 is empty"));
    }
    square(p0.len(), n, "the starting certainty P0")?;
    square(f.len(), n, "the motion F")?;
    square(q.len(), n, "the motion's noise Q")?;
    if h.is_empty() || h.len() % n != 0 {
        return Err(format!("the measurement H holds {} values, which is no whole number of rows of {n}", h.len()));
    }
    let m = h.len() / n;
    square(r.len(), m, "the measurement's noise R")?;
    if !linalg::cholesky(r, m).positive_definite {
        return Err(String::from("the measurement's noise R is not symmetric and positive definite"));
    }
    let st = State {
        n,
        m,
        k_in: 0,
        x: x0.to_vec(),
        p: p0.to_vec(),
        f: f.to_vec(),
        q: q.to_vec(),
        b: Vec::new(),
        h: h.to_vec(),
        r: r.to_vec(),
        gate: 4.0,
        window: 6,
        lost_at: lost_count(6, 0.05, 0.002),
        mode: Mode::Normal,
        recent: VecDeque::new(),
        held: None,
        probation: 0,
        step: 0,
        journal: Vec::new(),
    };
    Ok(Estimator { s: Mutex::new(st) })
}

/// estimatorsetinput(estimator, B) -> 0; B is n x k, row by row, and Predict then takes k inputs
pub fn set_input(e: &Estimator, b: &[f64]) -> Result<(), String> {
    let mut s = e.lock();
    if b.len() % s.n != 0 {
        return Err(format!("the input B holds {} values, which is no whole number of columns for {} rows", b.len(), s.n));
    }
    s.k_in = b.len() / s.n;
    s.b = b.to_vec();
    Ok(())
}

/// estimatorsetgate(estimator, deviations, share of wrong corrections, window, alpha) -> 0; deviations 0 accepts every
/// correction, window 0 never says lost
pub fn set_gate(e: &Estimator, deviations: f64, share: f64, window: usize, alpha: f64) -> Result<(), String> {
    if !(deviations >= 0.0) {
        return Err(format!("the gate is 0 or more deviations, not {deviations}"));
    }
    if !(share >= 0.0 && share < 1.0) {
        return Err(format!("the share of wrong corrections is from 0 to below 1, not {share}"));
    }
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(format!("alpha is above 0 and below 1, not {alpha}"));
    }
    let mut s = e.lock();
    s.gate = deviations;
    s.window = window;
    s.lost_at = lost_count(window, share, alpha);
    s.recent.clear();
    Ok(())
}

/// estimatorpredict(estimator, u) -> 0; one step of the motion, with the known input u (empty when there is none)
pub fn predict(e: &Estimator, u: &[f64]) -> Result<(), String> {
    let mut s = e.lock();
    if u.len() != s.k_in {
        return Err(format!("the input holds {} values where the estimator was given {}", u.len(), s.k_in));
    }
    let n = s.n;
    let mut x = mul(&s.f, &s.x, n, n, 1);
    if s.k_in > 0 {
        let bu = mul(&s.b, u, n, s.k_in, 1);
        for i in 0..n {
            x[i] += bu[i];
        }
    }
    let fp = mul(&s.f, &s.p, n, n, n);
    let mut p = mul(&fp, &transpose(&s.f, n, n), n, n, n);
    for i in 0..n * n {
        p[i] += s.q[i];
    }
    s.x = x;
    s.p = p;
    s.step += 1;
    Ok(())
}

impl State {
    /// H P H' + R
    fn innovation_cov(&self) -> Vec<f64> {
        let (n, m) = (self.n, self.m);
        let hp = mul(&self.h, &self.p, m, n, n);
        let mut sm = mul(&hp, &transpose(&self.h, m, n), m, n, m);
        for i in 0..m * m {
            sm[i] += self.r[i];
        }
        sm
    }

    /// Applies the correction v with its S: K = P H' S^-1, x <- x + K v, P <- P - K (H P).
    fn apply(&mut self, v: &[f64], sm: &[f64]) -> Result<(), String> {
        let (n, m) = (self.n, self.m);
        let pht = mul(&self.p, &transpose(&self.h, m, n), n, n, m);
        let mut k = vec![0.0; n * m];
        for i in 0..n {
            // row i of K solves S k' = (row i of P H')', S being symmetric
            let row = solve_sym(sm, m, &pht[i * m..i * m + m])?;
            k[i * m..i * m + m].copy_from_slice(&row);
        }
        let kv = mul(&k, v, n, m, 1);
        for i in 0..n {
            self.x[i] += kv[i];
        }
        let hp = mul(&self.h, &self.p, m, n, n);
        let khp = mul(&k, &hp, n, m, n);
        for i in 0..n * n {
            self.p[i] -= khp[i];
        }
        Ok(())
    }
}

/// estimatorcorrect(estimator, z) -> [accepted (1 or 0), distance in deviations, event (0 none, 1 said lost,
/// 2 reopened)]
pub fn correct(e: &Estimator, z: &[f64]) -> Result<Vec<f64>, String> {
    let mut s = e.lock();
    let (n, m) = (s.n, s.m);
    if z.len() != m {
        return Err(format!("the measurement holds {} values where H measures {m}", z.len()));
    }
    let hx = mul(&s.h, &s.x, m, n, 1);
    let v: Vec<f64> = (0..m).map(|i| z[i] - hx[i]).collect();
    let mut sm = s.innovation_cov();
    let sv = solve_sym(&sm, m, &v)?;
    let d2: f64 = (0..m).map(|i| v[i] * sv[i]).sum();
    let g2 = s.gate * s.gate;
    let mut ok = s.gate == 0.0 || d2 <= g2;
    let mut event = 0.0;
    if s.mode == Mode::Lost {
        let agrees = match &s.held {
            Some(hv) => {
                let dv: Vec<f64> = (0..m).map(|i| v[i] - hv[i]).collect();
                let r2: Vec<f64> = s.r.iter().map(|x| 2.0 * x).collect();
                let w = solve_sym(&r2, m, &dv)?;
                (0..m).map(|i| dv[i] * w[i]).sum::<f64>() <= g2
            }
            None => false,
        };
        if agrees {
            let c = d2.max(1.0);
            for x in s.p.iter_mut() {
                *x *= c;
            }
            sm = s.innovation_cov();
            s.apply(&v, &sm)?;
            s.mode = Mode::Probation;
            s.probation = PROBATION;
            s.recent.clear();
            s.held = None;
            ok = true;
            event = 2.0;
        } else {
            s.held = Some(v.clone());
            ok = false;
        }
    } else {
        if s.window > 0 {
            s.recent.push_back(!ok);
            while s.recent.len() > s.window {
                s.recent.pop_front();
            }
        }
        let refused = s.recent.iter().filter(|r| **r).count();
        if s.mode == Mode::Probation {
            s.probation -= 1;
            if !ok {
                s.mode = Mode::Lost;
                s.held = Some(v.clone());
                event = 1.0;
            } else if s.probation == 0 {
                s.mode = Mode::Normal;
            }
        } else if s.window > 0 && s.gate > 0.0 && s.recent.len() == s.window && refused >= s.lost_at {
            s.mode = Mode::Lost;
            s.held = if ok { None } else { Some(v.clone()) };
            ok = false;
            event = 1.0;
        }
        if ok {
            s.apply(&v, &sm)?;
        }
    }
    // exact: a step count is far below 2^53
    #[allow(clippy::cast_precision_loss)]
    let step = s.step as f64;
    let entry = [step, if ok { 1.0 } else { 0.0 }, d2.sqrt(), event];
    s.journal.push(entry);
    Ok(entry[1..].to_vec())
}

/// estimatorstate(estimator) -> the estimate x
pub fn state(e: &Estimator) -> Result<Vec<f64>, String> {
    Ok(e.lock().x.clone())
}

/// estimatorcertainty(estimator) -> P, n x n row by row
pub fn certainty(e: &Estimator) -> Result<Vec<f64>, String> {
    Ok(e.lock().p.clone())
}

/// estimatorislost(estimator) -> 1 while it says it is lost, else 0
pub fn is_lost(e: &Estimator) -> Result<i32, String> {
    Ok(i32::from(e.lock().mode == Mode::Lost))
}

/// estimatorjournal(estimator) -> one [step, accepted, distance, event] per correction, in order
pub fn journal(e: &Estimator) -> Result<Vec<Vec<f64>>, String> {
    Ok(e.lock().journal.iter().map(|j| j.to_vec()).collect())
}

/// estimatorfree(estimator) -> 1, or 0 for the null handle; the handle is released
pub fn free(e: Option<Estimator>) -> Result<i32, String> {
    Ok(i32::from(e.is_some()))
}
