//! L-BFGS: limited-memory quasi-Newton minimisation of a smooth function, with the strong Wolfe line search (Nocedal
//! and Wright, algorithms 3.5 and 3.6, the zoom by bisection) and the curvature safeguard that drops a pair whose s'y
//! is not comfortably positive. Ported from `engine/src/lbfgs.zig` at stzlib 9f08c4dec (its production code, lines
//! 1-334), function for function. umap.zig fits its a/b curve with it.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! The arithmetic is Zig's, in Zig's order; every dot product is similarity.zig's lane-parallel one
//! (`similarity::stz_sim_dot_product`), as lbfgs.zig calls it, and the curvature sums s'y and y'y are the scalar loops
//! lbfgs.zig writes. Nothing here calls a transcendental function, so an answer is the Zig's to the bit for the same
//! objective.
//!
//! Mapped as the brief of part (e) maps every Zig file: `minimize(alloc, f, user, x, opts)` is
//! `minimize(f, user, x, opts)`. The objective is `fn(ctx, x, grad) -> f64` in both: Zig's untyped `?*anyopaque`
//! context is a typed `&mut C` here (`()` when there is none), so `ObjectiveFn<C>` is a plain function pointer over it.
//! The enum's tags are `Status::ConvergedGradient` and so on, with the Zig's numbering (0 to 4).
//!
//! Differences from the Zig:
//! * a vector longer than the largest i32 panics (the seam refuses the call) at the first dot product, where Zig's
//!   `@intCast` stops the host -- the same refusal, by another road;
//! * the history and the scratch vectors start at zero (Zig leaves them undefined; nothing reads them before writing).
//!
//! Part (c)'s `minimize` native calls `minimize` here, as the Zig bridge calls lbfgs.zig's (part (c) kept a copy of its
//! own until the two were made one).

use super::similarity;

/// An accepted line-search step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub alpha: f64,
    pub value: f64,
}

/// The objective: given the context, the point x, and a buffer for the gradient (as long as x), it writes the gradient
/// and answers the value.
pub type ObjectiveFn<C> = fn(&mut C, &[f64], &mut [f64]) -> f64;

/// How a minimisation finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    ConvergedGradient = 0,
    ConvergedStep = 1,
    MaxIterations = 2,
    LineSearchFailed = 3,
    NotFinite = 4,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub max_iterations: usize,
    /// stop when the infinity norm of the gradient falls below this
    pub gradient_tolerance: f64,
    /// stop when a step moves the value by less than this, relatively
    pub value_tolerance: f64,
    /// how many (s, y) pairs to remember
    pub history: usize,
    /// Armijo (sufficient decrease) and Wolfe (curvature) constants
    pub c1: f64,
    pub c2: f64,
    pub max_line_search: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            max_iterations: 500,
            gradient_tolerance: 1e-8,
            value_tolerance: 1e-12,
            history: 7,
            c1: 1e-4,
            c2: 0.9,
            max_line_search: 40,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Result {
    pub status: Status,
    pub value: f64,
    pub iterations: usize,
    /// evaluations of the objective, the honest cost measure
    pub evaluations: usize,
    pub gradient_norm: f64,
}

/// The objective, its context and its count of evaluations.
struct Ctx<'u, C: ?Sized> {
    f: ObjectiveFn<C>,
    user: &'u mut C,
    evals: usize,
}

impl<C: ?Sized> Ctx<'_, C> {
    fn call(&mut self, x: &[f64], g: &mut [f64]) -> f64 {
        self.evals += 1;
        (self.f)(self.user, x, g)
    }
}

/// The engine's one dot product (similarity.zig's, eight lanes then the tail), over a.len() elements.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let dim = i32::try_from(a.len()).unwrap_or_else(|_| panic!("a vector past the largest i32"));
    similarity::stz_sim_dot_product(a, b, dim)
}

fn inf_norm(a: &[f64]) -> f64 {
    let mut m = 0.0;
    for v in a {
        let t = v.abs();
        if t > m {
            m = t;
        }
    }
    m
}

/// A trial point inside [lo, hi] by bisection until the strong Wolfe conditions hold; None when the bracket
/// collapses or the trials run out.
#[allow(clippy::too_many_arguments)]
fn zoom<C: ?Sized>(
    c: &mut Ctx<C>,
    x0: &[f64],
    d: &[f64],
    x: &mut [f64],
    g: &mut [f64],
    f0: f64,
    dg0: f64,
    opts: Options,
    lo_in: f64,
    hi_in: f64,
    f_lo_in: f64,
) -> Option<Step> {
    let mut lo = lo_in;
    let mut hi = hi_in;
    let mut f_lo = f_lo_in;
    for _ in 0..opts.max_line_search {
        let a = 0.5 * (lo + hi);
        if (hi - lo).abs() < 1e-16 {
            return None;
        }
        for k in 0..x0.len() {
            x[k] = x0[k] + a * d[k];
        }
        let fa = c.call(x, g);
        if !fa.is_finite() {
            hi = a;
            continue;
        }
        if fa > f0 + opts.c1 * a * dg0 || fa >= f_lo {
            hi = a;
        } else {
            let dga = dot(g, d);
            if dga.abs() <= -opts.c2 * dg0 {
                return Some(Step { alpha: a, value: fa });
            }
            if dga * (hi - lo) >= 0.0 {
                hi = lo;
            }
            lo = a;
            f_lo = fa;
        }
    }
    None
}

/// The strong Wolfe line search along `d` from `x0`, doubling from a step of 1. On success `x` and `g` hold the
/// accepted point and its gradient.
#[allow(clippy::too_many_arguments)]
fn line_search<C: ?Sized>(
    c: &mut Ctx<C>,
    x0: &[f64],
    d: &[f64],
    x: &mut [f64],
    g: &mut [f64],
    f0: f64,
    dg0: f64,
    opts: Options,
) -> Option<Step> {
    let mut a_prev = 0.0;
    let mut f_prev = f0;
    let mut a = 1.0;
    let mut i = 0;
    while i < opts.max_line_search {
        for k in 0..x0.len() {
            x[k] = x0[k] + a * d[k];
        }
        let fa = c.call(x, g);

        if !fa.is_finite() {
            // stepped where the objective is not defined: pull back (Zig's `continue` still counts the trial)
            a = 0.5 * (a_prev + a);
            if a <= 1e-30 {
                return None;
            }
            i += 1;
            continue;
        }

        if fa > f0 + opts.c1 * a * dg0 || (i > 0 && fa >= f_prev) {
            return zoom(c, x0, d, x, g, f0, dg0, opts, a_prev, a, f_prev);
        }
        let dga = dot(g, d);
        if dga.abs() <= -opts.c2 * dg0 {
            return Some(Step { alpha: a, value: fa });
        }
        if dga >= 0.0 {
            return zoom(c, x0, d, x, g, f0, dg0, opts, a, a_prev, fa);
        }
        a_prev = a;
        f_prev = fa;
        a *= 2.0;
        i += 1;
    }
    None
}

/// Minimises `f` from `x`, in place: `x` holds the last accepted point after. Answers how it finished.
pub fn minimize<C: ?Sized>(f: ObjectiveFn<C>, user: &mut C, x: &mut [f64], opts: Options) -> Result {
    let n = x.len();
    let m = opts.history.max(1);

    let mut c = Ctx { f, user, evals: 0 };

    let mut g = vec![0.0; n];
    let mut g_new = vec![0.0; n];
    let mut x_new = vec![0.0; n];
    let mut d = vec![0.0; n];
    let mut q = vec![0.0; n];

    let mut s_hist = vec![0.0; m * n];
    let mut y_hist = vec![0.0; m * n];
    let mut rho = vec![0.0; m];
    let mut alpha_i = vec![0.0; m];

    let mut stored: usize = 0;
    let mut head: usize = 0; // where the NEXT pair goes

    let mut fx = c.call(x, &mut g);
    if !fx.is_finite() {
        return Result { status: Status::NotFinite, value: fx, iterations: 0, evaluations: c.evals, gradient_norm: 0.0 };
    }

    let mut it: usize = 0;
    while it < opts.max_iterations {
        let gnorm = inf_norm(&g);
        if gnorm <= opts.gradient_tolerance {
            return Result {
                status: Status::ConvergedGradient,
                value: fx,
                iterations: it,
                evaluations: c.evals,
                gradient_norm: gnorm,
            };
        }

        // two-loop recursion: d = -H*g without ever forming H
        q.copy_from_slice(&g);
        let mut k: usize = 0;
        while k < stored {
            // the history newest first
            let idx = (head + m - 1 - k) % m;
            let s_i = &s_hist[idx * n..idx * n + n];
            let y_i = &y_hist[idx * n..idx * n + n];
            alpha_i[idx] = rho[idx] * dot(s_i, &q);
            for (j, yv) in y_i.iter().enumerate() {
                q[j] -= alpha_i[idx] * yv;
            }
            k += 1;
        }

        // initial inverse-Hessian scaling, gamma = s'y / y'y from the newest pair
        let mut gamma = 1.0;
        if stored > 0 {
            let idx = (head + m - 1) % m;
            let s_i = &s_hist[idx * n..idx * n + n];
            let y_i = &y_hist[idx * n..idx * n + n];
            let yy = dot(y_i, y_i);
            if yy > 0.0 {
                gamma = dot(s_i, y_i) / yy;
            }
        }
        for v in q.iter_mut() {
            *v *= gamma;
        }

        k = 0;
        while k < stored {
            let idx = (head + m - stored + k) % m; // oldest first
            let s_i = &s_hist[idx * n..idx * n + n];
            let y_i = &y_hist[idx * n..idx * n + n];
            let beta = rho[idx] * dot(y_i, &q);
            for (j, sv) in s_i.iter().enumerate() {
                q[j] += sv * (alpha_i[idx] - beta);
            }
            k += 1;
        }

        for (dj, v) in d.iter_mut().zip(&q) {
            *dj = -v;
        }

        let mut dg0 = dot(&g, &d);
        if dg0 >= 0.0 {
            // not a descent direction: restart from steepest descent and drop the history
            for (dj, gv) in d.iter_mut().zip(&g) {
                *dj = -gv;
            }
            dg0 = dot(&g, &d);
            stored = 0;
            head = 0;
            if dg0 >= 0.0 {
                return Result {
                    status: Status::ConvergedGradient,
                    value: fx,
                    iterations: it,
                    evaluations: c.evals,
                    gradient_norm: gnorm,
                };
            }
        }

        let Some(ls) = line_search(&mut c, x, &d, &mut x_new, &mut g_new, fx, dg0, opts) else {
            return Result {
                status: Status::LineSearchFailed,
                value: fx,
                iterations: it,
                evaluations: c.evals,
                gradient_norm: gnorm,
            };
        };

        let f_new = ls.value;
        let denom = fx.abs().max(1.0);
        let rel = (fx - f_new).abs() / denom;

        // store the pair, unless the curvature condition says it would poison the approximation
        let idx = head % m;
        let mut sy = 0.0;
        let mut yy = 0.0;
        for j in 0..n {
            let sv = x_new[j] - x[j];
            let yv = g_new[j] - g[j];
            s_hist[idx * n + j] = sv;
            y_hist[idx * n + j] = yv;
            sy += sv * yv;
            yy += yv * yv;
        }
        let ss = dot(&s_hist[idx * n..idx * n + n], &s_hist[idx * n..idx * n + n]);
        if sy > 1e-16 * yy.sqrt() * ss.sqrt() {
            rho[idx] = 1.0 / sy;
            head = (head + 1) % m;
            if stored < m {
                stored += 1;
            }
        }

        x.copy_from_slice(&x_new);
        g.copy_from_slice(&g_new);
        fx = f_new;

        if rel <= opts.value_tolerance {
            return Result {
                status: Status::ConvergedStep,
                value: fx,
                iterations: it + 1,
                evaluations: c.evals,
                gradient_norm: inf_norm(&g),
            };
        }
        it += 1;
    }

    Result { status: Status::MaxIterations, value: fx, iterations: it, evaluations: c.evals, gradient_norm: inf_norm(&g) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    fn quadratic(_: &mut (), x: &[f64], g: &mut [f64]) -> f64 {
        // (x-1)^2 + (y-2)^2, minimum 0 at (1, 2)
        g[0] = 2.0 * (x[0] - 1.0);
        g[1] = 2.0 * (x[1] - 2.0);
        (x[0] - 1.0) * (x[0] - 1.0) + (x[1] - 2.0) * (x[1] - 2.0)
    }

    fn rosenbrock(_: &mut (), x: &[f64], g: &mut [f64]) -> f64 {
        let a = 1.0 - x[0];
        let b = x[1] - x[0] * x[0];
        g[0] = -2.0 * a - 400.0 * x[0] * b;
        g[1] = 200.0 * b;
        a * a + 100.0 * b * b
    }

    fn ill_conditioned(_: &mut (), x: &[f64], g: &mut [f64]) -> f64 {
        g[0] = 2.0 * x[0];
        g[1] = 2e6 * x[1];
        x[0] * x[0] + 1e6 * x[1] * x[1]
    }

    /// The context carries a count of its own calls, which must equal the evaluations reported.
    fn counted(calls: &mut usize, x: &[f64], g: &mut [f64]) -> f64 {
        *calls += 1;
        quadratic(&mut (), x, g)
    }

    #[test]
    fn a_quadratic_in_two_steps_or_so() {
        let mut x = [-5.0, 8.0];
        let r = minimize(quadratic, &mut (), &mut x, Options::default());
        assert_eq!(r.status, Status::ConvergedGradient);
        assert!(close(x[0], 1.0, 1e-7));
        assert!(close(x[1], 2.0, 1e-7));
        assert!(r.iterations <= 5);
    }

    #[test]
    fn rosenbrock_which_a_bad_line_search_cannot_solve() {
        let mut x = [-1.2, 1.0];
        let r = minimize(rosenbrock, &mut (), &mut x, Options { max_iterations: 500, ..Options::default() });
        assert!(close(x[0], 1.0, 1e-4));
        assert!(close(x[1], 1.0, 1e-4));
        assert!(r.value < 1e-8);
    }

    #[test]
    fn ill_conditioning_is_what_quasi_newton_is_for() {
        let mut x = [1.0, 1.0];
        let r = minimize(ill_conditioned, &mut (), &mut x, Options::default());
        assert!(r.value < 1e-10);
        assert!(r.iterations < 50);
    }

    #[test]
    fn starting_at_the_minimum_is_recognised() {
        let mut x = [1.0, 2.0];
        let r = minimize(quadratic, &mut (), &mut x, Options::default());
        assert_eq!(r.status, Status::ConvergedGradient);
        assert_eq!(r.iterations, 0);
        assert_eq!(x[0], 1.0);
    }

    #[test]
    fn it_is_deterministic() {
        let mut a = [-1.2, 1.0];
        let mut b = [-1.2, 1.0];
        let ra = minimize(rosenbrock, &mut (), &mut a, Options::default());
        let rb = minimize(rosenbrock, &mut (), &mut b, Options::default());
        assert_eq!(ra.iterations, rb.iterations);
        assert_eq!(ra.evaluations, rb.evaluations);
        assert_eq!(a, b);
    }

    #[test]
    fn a_high_dimensional_quadratic() {
        fn f(_: &mut (), xx: &[f64], gg: &mut [f64]) -> f64 {
            let mut s = 0.0;
            for (i, v) in xx.iter().enumerate() {
                let w = f64::from(u32::try_from(i + 1).unwrap_or(0));
                let t = v - 1.0;
                s += w * t * t;
                gg[i] = 2.0 * w * t;
            }
            s
        }
        let mut x: Vec<f64> = (0..200u32).map(|i| f64::from(i % 7)).collect();
        let r = minimize(f, &mut (), &mut x, Options { max_iterations: 1000, ..Options::default() });
        assert!(r.value < 1e-9);
        assert!(x.iter().all(|v| close(*v, 1.0, 1e-4)));
    }

    #[test]
    fn the_context_reaches_the_objective() {
        let mut calls = 0usize;
        let mut x = [-5.0, 8.0];
        let r = minimize(counted, &mut calls, &mut x, Options::default());
        assert_eq!(r.evaluations, calls);
        assert!(calls > 0);
    }

    #[test]
    fn a_value_that_is_not_finite_at_the_start_stops_at_once() {
        fn nan(_: &mut (), _x: &[f64], g: &mut [f64]) -> f64 {
            g[0] = 0.0;
            f64::NAN
        }
        let mut x = [3.0];
        let r = minimize(nan, &mut (), &mut x, Options::default());
        assert_eq!(r.status, Status::NotFinite);
        assert_eq!((r.iterations, r.evaluations), (0, 1));
        assert_eq!(Status::NotFinite as u8, 4);
    }
}
