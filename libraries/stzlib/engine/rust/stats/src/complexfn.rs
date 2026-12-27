//! MATH-BRANCH-CUT-01 -- the mathematics plane's M7 row 6: the complex logarithm, exponential, square root and power,
//! under a WRITTEN branch-cut policy. Calls the Zig never had (engine/rust/PORTING.md section 5), written by the group's
//! owning desk, stzlib-math; going back to the kept Zig file loses these four names, which stzComplex then says in
//! words. complex.zig's header refused them until a policy existed: "guessing a branch cut is how a library acquires a
//! wrong answer it cannot remove later".
//!
//! THE POLICY is C99 Annex G's and Python's cmath's, so a program moved here from either reads the same answers:
//! * arg z = atan2(Im z, Re z), in (-pi, pi];
//! * log z = ln|z| + i arg z, cut along the negative real axis; the SIGN OF ZERO names the side of a point on the cut:
//!   log(-1 + 0i) = i pi, approached from above, and log(-1 - 0i) = -i pi, from below; log 0 is refused;
//! * sqrt z is the root with a real part of at least 0, with the same cut: sqrt(-4 + 0i) = 2i, sqrt(-4 - 0i) = -2i;
//! * exp z has no cut, and is refused past the largest float;
//! * z ** w is Python's complex power: a whole exponent of size at most 100 by repeated products (it meets no cut, and
//!   a Gaussian integer stays exact), otherwise |z|^Re w / exp(arg z Im w) at the angle arg z Re w + Im w ln|z|, which
//!   inherits log's cut; 0 ** 0 = 1, 0 ** w = 0 for a real w > 0, and every other power of 0 is refused.
//!   Where a whole power's product leaves the floats, the polar form answers (the stzlib-rust desk's read,
//!   2026-12-27; guard base/test/math/complex_cut_limits_narrated.haro): (1e200 + 1e200 i) ** -2 is 0, where Python
//!   answers nan+nanj, and 1e-200 ** -2 is refused as past the largest float, not as a power of 0.
//!
//! Each function is CPython's, line for line (Modules/cmathmodule.c c_log, c_sqrt, c_exp; Objects/complexobject.c
//! complex_pow, c_powi, _Py_c_pow, _Py_c_prod, _Py_c_quot), over the engine's own elementary functions (zmath, the
//! Zig's to the last bit), so its answers are cmath's to the last bit or one rounding off. log1p is std's, as zmath
//! has none. A part of an answer that is a whole number crosses into Haro as an integer, so a zero there loses its
//! sign; stzComplex reads every part back as a float.

use crate::part_e::zmath;

const LARGE: f64 = f64::MAX / 4.0;
/// CM_SCALE_UP and CM_SCALE_DOWN of cmathmodule.c: 2 (53 / 2) + 1 and -(CM_SCALE_UP + 1) / 2
const SCALE_UP: i32 = 53;
const SCALE_DOWN: i32 = -27;
const LN2: f64 = std::f64::consts::LN_2;

fn finite(re: f64, im: f64, what: &str) -> Result<Vec<f64>, String> {
    if re.is_finite() && im.is_finite() {
        Ok(vec![re, im])
    } else {
        Err(format!("{what} is past the largest float"))
    }
}

/// complexlog(re, im) -> [re, im] of the principal logarithm; refused at 0
pub fn log(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let (ax, ay) = (re.abs(), im.abs());
    let real = if ax > LARGE || ay > LARGE {
        zmath::log(zmath::hypot(ax / 2.0, ay / 2.0)) + LN2
    } else if ax < f64::MIN_POSITIVE && ay < f64::MIN_POSITIVE {
        if ax > 0.0 || ay > 0.0 {
            // hypot(ax, ay) would be subnormal: scale up, then take the scale back out
            zmath::log(zmath::hypot(zmath::ldexp(ax, 53), zmath::ldexp(ay, 53))) - 53.0 * LN2
        } else {
            return Err(String::from(
                "the logarithm of 0 has no value: log z goes to minus infinity as z goes to 0",
            ));
        }
    } else {
        let h = zmath::hypot(ax, ay);
        if (0.71..=1.73).contains(&h) {
            let (am, an) = if ax > ay { (ax, ay) } else { (ay, ax) };
            ((am - 1.0) * (am + 1.0) + an * an).ln_1p() / 2.0
        } else {
            zmath::log(h)
        }
    };
    Ok(vec![real, zmath::atan2(im, re)])
}

/// complexsqrt(re, im) -> [re, im] of the principal square root, its real part at least 0
pub fn sqrt(re: f64, im: f64) -> Result<Vec<f64>, String> {
    if re == 0.0 && im == 0.0 {
        return Ok(vec![0.0, im]);
    }
    let (mut ax, ay) = (re.abs(), im.abs());
    let s = if ax < f64::MIN_POSITIVE && ay < f64::MIN_POSITIVE {
        ax = zmath::ldexp(ax, SCALE_UP);
        zmath::ldexp((ax + zmath::hypot(ax, zmath::ldexp(ay, SCALE_UP))).sqrt(), SCALE_DOWN)
    } else {
        ax /= 8.0;
        2.0 * (ax + zmath::hypot(ax, ay / 8.0)).sqrt()
    };
    let d = ay / (2.0 * s);
    if re >= 0.0 { Ok(vec![s, d.copysign(im)]) } else { Ok(vec![d, s.copysign(im)]) }
}

/// complexexp(re, im) -> [re, im] of e^z; refused past the largest float
pub fn exp(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let (r, i) = if re > LARGE.ln() {
        let l = zmath::exp(re - 1.0);
        (l * zmath::cos(im) * std::f64::consts::E, l * zmath::sin(im) * std::f64::consts::E)
    } else {
        let l = zmath::exp(re);
        (l * zmath::cos(im), l * zmath::sin(im))
    };
    finite(r, i, "exp(z)")
}

fn prod(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

/// _Py_c_quot: Smith's division; None when the divisor is 0
fn quot(a: (f64, f64), b: (f64, f64)) -> Option<(f64, f64)> {
    let (abs_r, abs_i) = (b.0.abs(), b.1.abs());
    if abs_r >= abs_i {
        if abs_r == 0.0 {
            return None;
        }
        let ratio = b.1 / b.0;
        let denom = b.0 + b.1 * ratio;
        Some(((a.0 + a.1 * ratio) / denom, (a.1 - a.0 * ratio) / denom))
    } else {
        let ratio = b.0 / b.1;
        let denom = b.0 * ratio + b.1;
        Some(((a.0 * ratio + a.1) / denom, (a.1 * ratio - a.0) / denom))
    }
}

/// c_powu: x to a whole power from 0 up, by squaring
fn powu(x: (f64, f64), n: i64) -> (f64, f64) {
    let (mut r, mut p, mut mask) = ((1.0, 0.0), x, 1_i64);
    while mask > 0 && n >= mask {
        if n & mask != 0 {
            r = prod(r, p);
        }
        mask <<= 1;
        p = prod(p, p);
    }
    r
}

const ZERO_POWER: &str = "0 to a negative or complex power has no value";

/// _Py_c_pow: z ** w through |z| and arg z, for z not 0
fn polar(re: f64, im: f64, wre: f64, wim: f64) -> (f64, f64) {
    let vabs = zmath::hypot(re, im);
    let mut len = zmath::pow(vabs, wre);
    let at = zmath::atan2(im, re);
    let mut phase = at * wre;
    if wim != 0.0 {
        len /= zmath::exp(at * wim);
        phase += wim * zmath::log(vabs);
    }
    (len * zmath::cos(phase), len * zmath::sin(phase))
}

/// complexpow(re, im, wre, wim) -> [re, im] of z ** w, as Python computes it -- except where a whole power's product
/// leaves the floats: there the polar form answers (Python answers nan+nanj, or refuses with the sentence meant for
/// a power of 0, though z is not 0), so (1e200 + 1e200 i) ** -2 is 0 and 1e-200 ** -2 is past the largest float
pub fn pow(re: f64, im: f64, wre: f64, wim: f64) -> Result<Vec<f64>, String> {
    let z = (re, im);
    let zero = re == 0.0 && im == 0.0;
    let r = if wim == 0.0 && wre == wre.floor() && wre.abs() <= 100.0 {
        // exact: a whole number of size at most 100
        #[allow(clippy::cast_possible_truncation)]
        let n = wre as i64;
        let p = if n >= 0 { Some(powu(z, n)) } else { quot((1.0, 0.0), powu(z, -n)) };
        match p {
            Some(v) if v.0.is_finite() && v.1.is_finite() => v,
            _ if zero => return Err(String::from(ZERO_POWER)),
            _ => polar(re, im, wre, wim),
        }
    } else if wre == 0.0 && wim == 0.0 {
        (1.0, 0.0)
    } else if zero {
        if wim != 0.0 || wre < 0.0 {
            return Err(String::from(ZERO_POWER));
        }
        (0.0, 0.0)
    } else {
        polar(re, im, wre, wim)
    };
    finite(r.0, r.1, "z ** w")
}
