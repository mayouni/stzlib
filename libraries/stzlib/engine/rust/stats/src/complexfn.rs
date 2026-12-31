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
    let (r, i) = c_sqrt(re, im);
    Ok(vec![r, i])
}

/// c_sqrt: the principal square root as a pair, for the inverse functions that are built on it
fn c_sqrt(re: f64, im: f64) -> (f64, f64) {
    if re == 0.0 && im == 0.0 {
        return (0.0, im);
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
    if re >= 0.0 { (s, d.copysign(im)) } else { (d, s.copysign(im)) }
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

// MATH-TRIG-CUT-01 -- the trigonometric and hyperbolic functions and their inverses, under the same policy, C99
// Annex G's and Python's cmath's:
// * sin, cos, tan, sinh, cosh and tanh have no cut, and are refused past the largest float;
// * asin and acos cut the real axis outside [-1, 1]: asin's real part lies in [-pi/2, pi/2], acos's in [0, pi];
// * atan and asinh cut the imaginary axis outside [-i, i]: atan's real part and asinh's imaginary part lie in
//   [-pi/2, pi/2];
// * acosh cuts the real axis left of 1, its real part at least 0 and its imaginary part in [-pi, pi];
// * atanh cuts the real axis outside [-1, 1], its imaginary part in [-pi/2, pi/2];
// * on a cut, the sign of zero of the other part names the side: asin(2 + 0i) = pi/2 + 1.317i, asin(2 - 0i) =
//   pi/2 - 1.317i;
// * atan(i), atan(-i), atanh(1) and atanh(-1) have no value and are refused.
// Each is CPython's (Modules/cmathmodule.c cmath_*_impl) for finite arguments, line for line: asin, atan, sin and tan
// through the hyperbolic twin of iz, cos as cosh(iz). sinh, cosh and asinh of a real number are std's, as zmath has
// none; the others are zmath's.

/// CM_LOG_LARGE_DOUBLE of cmathmodule.c, ln(largest float / 4): past it, sinh and cosh are computed from x - 1
fn log_large() -> f64 {
    LARGE.ln()
}

/// CM_SQRT_LARGE_DOUBLE of cmathmodule.c
fn sqrt_large() -> f64 {
    LARGE.sqrt()
}

const ATANH_NONE: &str = "atanh of 1 and of -1 has no value: it goes to infinity there";
const ATAN_NONE: &str = "atan of i and of -i has no value: it goes to infinity there";

/// cmath_acos_impl
fn c_acos(re: f64, im: f64) -> (f64, f64) {
    if re.abs() > LARGE || im.abs() > LARGE {
        // avoid an overflow for a large argument
        let r = zmath::atan2(im.abs(), re);
        let l = zmath::log(zmath::hypot(re / 2.0, im / 2.0)) + LN2 * 2.0;
        // split so that the cut keeps the right side on a system without signed zeros
        let i = if re < 0.0 { -l.copysign(im) } else { l.copysign(-im) };
        (r, i)
    } else {
        let s1 = c_sqrt(1.0 - re, -im);
        let s2 = c_sqrt(1.0 + re, im);
        (2.0 * zmath::atan2(s1.0, s2.0), (s2.0 * s1.1 - s2.1 * s1.0).asinh())
    }
}

/// cmath_acosh_impl
fn c_acosh(re: f64, im: f64) -> (f64, f64) {
    if re.abs() > LARGE || im.abs() > LARGE {
        (zmath::log(zmath::hypot(re / 2.0, im / 2.0)) + LN2 * 2.0, zmath::atan2(im, re))
    } else {
        let s1 = c_sqrt(re - 1.0, im);
        let s2 = c_sqrt(re + 1.0, im);
        ((s1.0 * s2.0 + s1.1 * s2.1).asinh(), 2.0 * zmath::atan2(s1.1, s2.0))
    }
}

/// cmath_asinh_impl
fn c_asinh(re: f64, im: f64) -> (f64, f64) {
    if re.abs() > LARGE || im.abs() > LARGE {
        let l = zmath::log(zmath::hypot(re / 2.0, im / 2.0)) + LN2 * 2.0;
        let r = if im >= 0.0 { l.copysign(re) } else { -l.copysign(-re) };
        (r, zmath::atan2(im, re.abs()))
    } else {
        let s1 = c_sqrt(1.0 + im, -re);
        let s2 = c_sqrt(1.0 - im, re);
        ((s1.0 * s2.1 - s2.0 * s1.1).asinh(), zmath::atan2(im, s1.0 * s2.0 - s1.1 * s2.1))
    }
}

/// cmath_atanh_impl; None at 1 and -1, where it has no value
fn c_atanh(re: f64, im: f64) -> Option<(f64, f64)> {
    // reduce to a real part of at least 0: atanh(z) = -atanh(-z)
    if re < 0.0 {
        return c_atanh(-re, -im).map(|(r, i)| (-r, -i));
    }
    let ay = im.abs();
    if re > sqrt_large() || ay > sqrt_large() {
        // |z| large: atanh(z) is about 1/z +/- i pi/2, the sign of the imaginary part's
        let h = zmath::hypot(re / 2.0, im / 2.0);
        Some((re / 4.0 / h / h, -std::f64::consts::FRAC_PI_2.copysign(-im)))
    } else if re == 1.0 && ay < f64::MIN_POSITIVE.sqrt() {
        // C99: atanh(1 +/- 0i) is infinite, so it has no value here
        if ay == 0.0 {
            None
        } else {
            Some((-zmath::log(ay.sqrt() / zmath::hypot(ay, 2.0).sqrt()), (zmath::atan2(2.0, -ay) / 2.0).copysign(im)))
        }
    } else {
        Some((
            (4.0 * re / ((1.0 - re) * (1.0 - re) + ay * ay)).ln_1p() / 4.0,
            -zmath::atan2(-2.0 * im, (1.0 - re) * (1.0 + re) - ay * ay) / 2.0,
        ))
    }
}

/// cmath_sinh_impl
fn c_sinh(re: f64, im: f64) -> (f64, f64) {
    if re.abs() > log_large() {
        let x1 = re - 1.0_f64.copysign(re);
        (zmath::cos(im) * x1.sinh() * std::f64::consts::E, zmath::sin(im) * x1.cosh() * std::f64::consts::E)
    } else {
        (zmath::cos(im) * re.sinh(), zmath::sin(im) * re.cosh())
    }
}

/// cmath_cosh_impl
fn c_cosh(re: f64, im: f64) -> (f64, f64) {
    if re.abs() > log_large() {
        let x1 = re - 1.0_f64.copysign(re);
        (zmath::cos(im) * x1.cosh() * std::f64::consts::E, zmath::sin(im) * x1.sinh() * std::f64::consts::E)
    } else {
        (zmath::cos(im) * re.cosh(), zmath::sin(im) * re.sinh())
    }
}

/// cmath_tanh_impl: tanh(x + iy) = (tanh x (1 + tan^2 y) + i tan y (1 - tanh^2 x)) / (1 + tan^2 y tanh^2 x), with
/// 1 - tanh^2 x computed as 1 / cosh^2 x, and as 4 e^(-2|x|) where cosh x would overflow
fn c_tanh(re: f64, im: f64) -> (f64, f64) {
    if re.abs() > log_large() {
        (1.0_f64.copysign(re), 4.0 * zmath::sin(im) * zmath::cos(im) * zmath::exp(-2.0 * re.abs()))
    } else {
        let tx = zmath::tanh(re);
        let ty = zmath::tan(im);
        let cx = 1.0 / re.cosh();
        let txty = tx * ty;
        let denom = 1.0 + txty * txty;
        (tx * (1.0 + ty * ty) / denom, ((ty / denom) * cx) * cx)
    }
}

/// complexsin(re, im) -> [re, im] of sin z = -i sinh(iz); refused past the largest float
pub fn sin(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_sinh(-im, re);
    finite(s.1, -s.0, "sin(z)")
}

/// complexcos(re, im) -> [re, im] of cos z = cosh(iz); refused past the largest float
pub fn cos(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_cosh(-im, re);
    finite(s.0, s.1, "cos(z)")
}

/// complextan(re, im) -> [re, im] of tan z = -i tanh(iz)
pub fn tan(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_tanh(-im, re);
    finite(s.1, -s.0, "tan(z)")
}

/// complexsinh(re, im) -> [re, im] of sinh z; refused past the largest float
pub fn sinh(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_sinh(re, im);
    finite(s.0, s.1, "sinh(z)")
}

/// complexcosh(re, im) -> [re, im] of cosh z; refused past the largest float
pub fn cosh(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_cosh(re, im);
    finite(s.0, s.1, "cosh(z)")
}

/// complextanh(re, im) -> [re, im] of tanh z
pub fn tanh(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_tanh(re, im);
    finite(s.0, s.1, "tanh(z)")
}

/// complexasin(re, im) -> [re, im] of the principal asin z = -i asinh(iz), its real part in [-pi/2, pi/2]
pub fn asin(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_asinh(-im, re);
    finite(s.1, -s.0, "asin(z)")
}

/// complexacos(re, im) -> [re, im] of the principal acos z, its real part in [0, pi]
pub fn acos(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_acos(re, im);
    finite(s.0, s.1, "acos(z)")
}

/// complexatan(re, im) -> [re, im] of the principal atan z = -i atanh(iz), its real part in [-pi/2, pi/2]; refused at
/// i and -i
pub fn atan(re: f64, im: f64) -> Result<Vec<f64>, String> {
    match c_atanh(-im, re) {
        Some(s) => finite(s.1, -s.0, "atan(z)"),
        None => Err(String::from(ATAN_NONE)),
    }
}

/// complexasinh(re, im) -> [re, im] of the principal asinh z, its imaginary part in [-pi/2, pi/2]
pub fn asinh(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_asinh(re, im);
    finite(s.0, s.1, "asinh(z)")
}

/// complexacosh(re, im) -> [re, im] of the principal acosh z, its real part at least 0, its imaginary part in [-pi, pi]
pub fn acosh(re: f64, im: f64) -> Result<Vec<f64>, String> {
    let s = c_acosh(re, im);
    finite(s.0, s.1, "acosh(z)")
}

/// complexatanh(re, im) -> [re, im] of the principal atanh z, its imaginary part in [-pi/2, pi/2]; refused at 1 and -1
pub fn atanh(re: f64, im: f64) -> Result<Vec<f64>, String> {
    match c_atanh(re, im) {
        Some(s) => finite(s.0, s.1, "atanh(z)"),
        None => Err(String::from(ATANH_NONE)),
    }
}
