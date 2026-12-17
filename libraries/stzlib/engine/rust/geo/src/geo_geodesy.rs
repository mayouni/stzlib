//! GEODESY ON THE ELLIPSOID (GE8), ported from engine/src/geo_geodesy.zig: fifteen reference ellipsoids, the
//! geodesic inverse and direct problems by Bessel's reduction with Gauss-Legendre quadrature (the nodes computed at
//! first use, never typed), geodesic and rhumb lines, the meridian arc and its inverse, ECEF and ENU, and the area of
//! a polygon with geodesic edges. The same arithmetic in the same order.
//!
//! The quadrature table is Zig's file-level `gl_x`, `gl_w`: built once, read only after, so a OnceLock.

use crate::zig::{ff, fmod_zig, usize_from};
use std::f64::consts::PI;
use std::sync::OnceLock;
use stz_zmath::ZigMath;

pub const DEG: f64 = PI / 180.0;

#[derive(Clone, Copy, Debug)]
pub struct Ellipsoid {
    pub a: f64,
    pub f: f64,
}

impl Ellipsoid {
    pub const fn from_inv_f(a: f64, inv_f: f64) -> Ellipsoid {
        Ellipsoid { a, f: if inv_f == 0.0 { 0.0 } else { 1.0 / inv_f } }
    }
    pub const fn sphere(r: f64) -> Ellipsoid {
        Ellipsoid { a: r, f: 0.0 }
    }
    pub fn b(&self) -> f64 {
        self.a * (1.0 - self.f)
    }
    pub fn e2(&self) -> f64 {
        self.f * (2.0 - self.f)
    }
    pub fn ep2(&self) -> f64 {
        let t = self.e2();
        t / (1.0 - t)
    }
    pub fn ecc(&self) -> f64 {
        self.e2().sqrt()
    }
    pub fn third_flattening(&self) -> f64 {
        self.f / (2.0 - self.f)
    }
    pub fn surface_area(&self) -> f64 {
        let bb = self.b();
        if self.f == 0.0 {
            return 4.0 * PI * self.a * self.a;
        }
        let e = self.ecc();
        2.0 * PI * (self.a * self.a + bb * bb * atanh(e) / e)
    }
    pub fn authalic_radius(&self) -> f64 {
        (self.surface_area() / (4.0 * PI)).sqrt()
    }
}

pub struct Named {
    pub name: &'static str,
    pub e: Ellipsoid,
}

pub const TABLE: [Named; 15] = [
    Named { name: "WGS84", e: Ellipsoid::from_inv_f(6378137.0, 298.257223563) },
    Named { name: "GRS80", e: Ellipsoid::from_inv_f(6378137.0, 298.257222101) },
    Named { name: "WGS72", e: Ellipsoid::from_inv_f(6378135.0, 298.26) },
    Named { name: "GRS67", e: Ellipsoid::from_inv_f(6378160.0, 298.247167427) },
    Named { name: "Airy1830", e: Ellipsoid::from_inv_f(6377563.396, 299.3249646) },
    Named { name: "AiryModified", e: Ellipsoid::from_inv_f(6377340.189, 299.3249646) },
    Named { name: "Bessel1841", e: Ellipsoid::from_inv_f(6377397.155, 299.1528128) },
    Named { name: "Clarke1866", e: Ellipsoid::from_inv_f(6378206.4, 294.9786982) },
    Named { name: "Clarke1880", e: Ellipsoid::from_inv_f(6378249.145, 293.465) },
    Named { name: "International1924", e: Ellipsoid::from_inv_f(6378388.0, 297.0) },
    Named { name: "Krassovsky1940", e: Ellipsoid::from_inv_f(6378245.0, 298.3) },
    Named { name: "Everest1830", e: Ellipsoid::from_inv_f(6377276.345, 300.8017) },
    Named { name: "AustralianNational", e: Ellipsoid::from_inv_f(6378160.0, 298.25) },
    Named { name: "SouthAmerican1969", e: Ellipsoid::from_inv_f(6378160.0, 298.25) },
    Named { name: "Sphere", e: Ellipsoid::sphere(6371008.8) },
];

pub const WGS84: Ellipsoid = Ellipsoid::from_inv_f(6378137.0, 298.257223563);

fn atanh(x: f64) -> f64 {
    0.5 * ((1.0 + x) / (1.0 - x)).zln()
}

// ---- quadrature, built not typed ----------------------------------------------------------------------------------

const GL_N: usize = 16;

fn quadrature() -> &'static ([f64; GL_N], [f64; GL_N]) {
    static GL: OnceLock<([f64; GL_N], [f64; GL_N])> = OnceLock::new();
    GL.get_or_init(|| {
        let mut gl_x = [0.0f64; GL_N];
        let mut gl_w = [0.0f64; GL_N];
        let n = GL_N;
        let nf = ff(n);
        for i in 0..n {
            let if_ = ff(i);
            let mut x = (PI * (if_ + 0.75) / (nf + 0.5)).zcos();
            let mut dp: f64 = 0.0;
            for _ in 0..100 {
                let mut p0: f64 = 1.0;
                let mut p1: f64 = x;
                for k in 2..=n {
                    let kf = ff(k);
                    let p2 = ((2.0 * kf - 1.0) * x * p1 - (kf - 1.0) * p0) / kf;
                    p0 = p1;
                    p1 = p2;
                }
                dp = nf * (x * p1 - p0) / (x * x - 1.0);
                let dx = p1 / dp;
                x -= dx;
                if dx.abs() < 1e-16 {
                    break;
                }
            }
            gl_x[i] = x;
            gl_w[i] = 2.0 / ((1.0 - x * x) * dp * dp);
        }
        (gl_x, gl_w)
    })
}

fn integrate(sigma: f64, f: impl Fn(f64) -> f64) -> f64 {
    integrate_range(0.0, sigma, f)
}

fn integrate_range(lo: f64, hi: f64, f: impl Fn(f64) -> f64) -> f64 {
    if hi == lo {
        return 0.0;
    }
    let (gl_x, gl_w) = quadrature();
    let span = (hi - lo).abs();
    let mut panels = usize_from((span / (PI / 2.0)).ceil());
    if panels < 1 {
        panels = 1;
    }
    let h = (hi - lo) / ff(panels);
    let mut total: f64 = 0.0;
    for p in 0..panels {
        let a0 = lo + h * ff(p);
        let b0 = a0 + h;
        let mid = (a0 + b0) / 2.0;
        let half = (b0 - a0) / 2.0;
        let mut s: f64 = 0.0;
        for i in 0..GL_N {
            s += gl_w[i] * f(mid + half * gl_x[i]);
        }
        total += s * half;
    }
    total
}

#[derive(Clone, Copy)]
struct Arc {
    k2: f64,
    f: f64,
}

impl Arc {
    fn d_i1(&self, s: f64) -> f64 {
        let ss = s.zsin();
        (1.0 + self.k2 * ss * ss).sqrt()
    }
    fn d_i2(&self, s: f64) -> f64 {
        let ss = s.zsin();
        1.0 / (1.0 + self.k2 * ss * ss).sqrt()
    }
    fn d_i3(&self, s: f64) -> f64 {
        self.d_i3_sin(s.zsin())
    }
    fn d_i3_sin(&self, ss: f64) -> f64 {
        let t = (1.0 + self.k2 * ss * ss).sqrt();
        (2.0 - self.f) / (1.0 + (1.0 - self.f) * t)
    }
}

fn int_i1(arc: Arc, sigma: f64) -> f64 {
    integrate(sigma, |s| arc.d_i1(s))
}
fn int_i2(arc: Arc, sigma: f64) -> f64 {
    integrate(sigma, |s| arc.d_i2(s))
}
fn int_i3(arc: Arc, sigma: f64) -> f64 {
    integrate(sigma, |s| arc.d_i3(s))
}

// ---- the geodesic problems ----------------------------------------------------------------------------------------

pub struct Inverse {
    pub s12: f64,
    pub azi1: f64,
    pub azi2: f64,
    pub m12: f64,
    pub a12: f64,
    pub iterations: usize,
}

pub struct Direct {
    pub lat2: f64,
    pub lon2: f64,
    pub azi2: f64,
    pub m12: f64,
    pub a12: f64,
}

fn hypot2(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

fn reduced(e: Ellipsoid, phi: f64) -> f64 {
    ((1.0 - e.f) * phi.zsin()).zatan2(phi.zcos())
}

fn geodetic(e: Ellipsoid, beta: f64) -> f64 {
    beta.zsin().zatan2((1.0 - e.f) * beta.zcos())
}

fn wrap_pi(x: f64) -> f64 {
    let mut t = fmod_zig(x + PI, 2.0 * PI);
    if t < 0.0 {
        t += 2.0 * PI;
    }
    t - PI
}

struct Leg {
    lam12: f64,
    s12: f64,
    azi2: f64,
    m12: f64,
    sig12: f64,
}

fn leg_for(e: Ellipsoid, beta1: f64, beta2: f64, alpha1: f64) -> Leg {
    let f = e.f;
    let sb1 = beta1.zsin();
    let cb1 = beta1.zcos();
    let sb2 = beta2.zsin();
    let cb2 = beta2.zcos();
    let sa1 = alpha1.zsin();
    let ca1 = alpha1.zcos();
    let sa0 = sa1 * cb1;
    let ca0 = hypot2(ca1, sa1 * sb1);
    let sig1 = sb1.zatan2(ca1 * cb1);
    let om1 = (sa0 * sig1.zsin()).zatan2(sig1.zcos());
    let sa2 = if cb2 == 0.0 { 1.0 } else { sa0 / cb2 };
    let mut ca2sq = (ca1 * cb1) * (ca1 * cb1) + (cb2 * cb2 - cb1 * cb1);
    if ca2sq < 0.0 {
        ca2sq = 0.0;
    }
    let ca2 = ca2sq.sqrt() / (if cb2 == 0.0 { 1.0 } else { cb2 });
    let sig2 = sb2.zatan2(ca2 * cb2);
    let om2 = (sa0 * sig2.zsin()).zatan2(sig2.zcos());
    let arc = Arc { k2: e.ep2() * ca0 * ca0, f };
    let lam1 = om1 - f * sa0 * int_i3(arc, sig1);
    let lam2 = om2 - f * sa0 * int_i3(arc, sig2);
    let j1 = int_i1(arc, sig1) - int_i2(arc, sig1);
    let j2 = int_i1(arc, sig2) - int_i2(arc, sig2);
    let b = e.b();
    let m12 = b
        * (arc.d_i1(sig2) * sig2.zsin() * sig1.zcos()
            - arc.d_i1(sig1) * sig1.zsin() * sig2.zcos()
            - sig1.zcos() * sig2.zcos() * (j2 - j1));
    Leg {
        lam12: lam2 - lam1,
        s12: b * (int_i1(arc, sig2) - int_i1(arc, sig1)),
        azi2: sa2.zatan2(ca2),
        m12,
        sig12: sig2 - sig1,
    }
}

/// The inverse problem: two points, and what the shortest path between them measures. Degrees in, metres and
/// degrees out.
pub fn inverse(e: Ellipsoid, lat1d: f64, lon1d: f64, lat2d: f64, lon2d: f64) -> Inverse {
    let f = e.f;
    let a = e.a;
    let mut lon12 = wrap_pi((lon2d - lon1d) * DEG);
    let lon_sign: f64 = if lon12 < 0.0 { -1.0 } else { 1.0 };
    lon12 = lon12.abs();
    let mut phi1 = lat1d * DEG;
    let mut phi2 = lat2d * DEG;
    let mut swapped = false;
    if phi1.abs() < phi2.abs() {
        std::mem::swap(&mut phi1, &mut phi2);
        swapped = true;
    }
    let mut lat_sign: f64 = 1.0;
    if phi1 > 0.0 {
        phi1 = -phi1;
        phi2 = -phi2;
        lat_sign = -1.0;
    }
    let beta1 = reduced(e, phi1);
    let beta2 = reduced(e, phi2);
    let mut out = Inverse { s12: 0.0, azi1: 0.0, azi2: 0.0, m12: 0.0, a12: 0.0, iterations: 0 };

    if lon12 == 0.0 || (lon12 - PI).abs() < 1e-14 {
        let arc = Arc { k2: e.ep2(), f };
        let b = e.b();
        if lon12 == 0.0 {
            let s = b * (int_i1(arc, beta2) - int_i1(arc, beta1));
            out.s12 = s.abs();
            out.azi1 = if beta2 >= beta1 { 0.0 } else { PI };
            out.azi2 = out.azi1;
            out.a12 = (beta2 - beta1).abs();
            let j1 = int_i1(arc, beta1) - int_i2(arc, beta1);
            let j2 = int_i1(arc, beta2) - int_i2(arc, beta2);
            out.m12 = b
                * (arc.d_i1(beta2) * beta2.zsin() * beta1.zcos()
                    - arc.d_i1(beta1) * beta1.zsin() * beta2.zcos()
                    - beta1.zcos() * beta2.zcos() * (j2 - j1));
        } else {
            let quarter = b * int_i1(arc, PI / 2.0);
            let up = (quarter - b * int_i1(arc, beta1)) + (quarter - b * int_i1(arc, beta2));
            let down = (quarter + b * int_i1(arc, beta1)) + (quarter + b * int_i1(arc, beta2));
            if up <= down {
                out.s12 = up;
                out.azi1 = 0.0;
                out.azi2 = PI;
                out.a12 = (PI / 2.0 - beta1) + (PI / 2.0 - beta2);
            } else {
                out.s12 = down;
                out.azi1 = PI;
                out.azi2 = 0.0;
                out.a12 = (PI / 2.0 + beta1) + (PI / 2.0 + beta2);
            }
            out.m12 = 0.0;
        }
    } else if beta1 == 0.0 && beta2 == 0.0 && lon12 <= (1.0 - f) * PI {
        out.s12 = a * lon12;
        out.azi1 = PI / 2.0;
        out.azi2 = PI / 2.0;
        out.a12 = lon12 / (1.0 - f);
        out.m12 = a * (lon12 / (1.0 - f)).zsin() * (1.0 - f);
    } else {
        let mut lo: f64 = 0.0;
        let mut hi: f64 = PI;
        let mut al: f64 = PI / 2.0;
        let mut leg = leg_for(e, beta1, beta2, al);
        let mut it: usize = 0;
        while it < 100 {
            let err = leg.lam12 - lon12;
            if err.abs() < 1e-15 {
                break;
            }
            if err > 0.0 {
                hi = al;
            } else {
                lo = al;
            }
            let mut next = (lo + hi) / 2.0;
            let ca2 = leg.azi2.zcos();
            let den = a * ca2 * beta2.zcos();
            if den.abs() > 1e-12 && leg.m12 != 0.0 {
                let step = err * den / leg.m12;
                let cand = al - step;
                if cand > lo && cand < hi {
                    next = cand;
                }
            }
            if (next - al).abs() < 1e-16 {
                break;
            }
            al = next;
            leg = leg_for(e, beta1, beta2, al);
            it += 1;
        }
        out.iterations = it;
        out.s12 = leg.s12;
        out.azi1 = al;
        out.azi2 = leg.azi2;
        out.m12 = leg.m12;
        out.a12 = leg.sig12;
    }

    let mut a1 = out.azi1;
    let mut a2 = out.azi2;
    if swapped {
        let t = a1;
        a1 = PI - a2;
        a2 = PI - t;
    }
    if lat_sign < 0.0 {
        a1 = PI - a1;
        a2 = PI - a2;
    }
    if lon_sign < 0.0 {
        a1 = -a1;
        a2 = -a2;
    }
    out.azi1 = wrap_pi(a1) / DEG;
    out.azi2 = wrap_pi(a2) / DEG;
    out.a12 /= DEG;
    out
}

/// The direct problem: from a point, an azimuth and a distance in metres, where you arrive.
pub fn direct(e: Ellipsoid, lat1d: f64, lon1d: f64, azi1d: f64, s12: f64) -> Direct {
    let f = e.f;
    let b = e.b();
    let phi1 = lat1d * DEG;
    let alpha1 = azi1d * DEG;
    let beta1 = reduced(e, phi1);
    let sb1 = beta1.zsin();
    let cb1 = beta1.zcos();
    let sa1 = alpha1.zsin();
    let ca1 = alpha1.zcos();
    let sa0 = sa1 * cb1;
    let ca0 = hypot2(ca1, sa1 * sb1);
    let sig1 = sb1.zatan2(ca1 * cb1);
    let om1 = (sa0 * sig1.zsin()).zatan2(sig1.zcos());
    let arc = Arc { k2: e.ep2() * ca0 * ca0, f };
    let i1_1 = int_i1(arc, sig1);
    let target = s12 / b + i1_1;
    let mut sig2 = sig1 + s12 / b;
    for _ in 0..60 {
        let g = int_i1(arc, sig2) - target;
        let dg = arc.d_i1(sig2);
        let dx = g / dg;
        sig2 -= dx;
        if dx.abs() < 1e-14 {
            break;
        }
    }
    let sb2 = ca0 * sig2.zsin();
    let cb2 = hypot2(sa0, ca0 * sig2.zcos());
    let beta2 = sb2.zatan2(cb2);
    let om2 = (sa0 * sig2.zsin()).zatan2(sig2.zcos());
    let lam12 = (om2 - f * sa0 * int_i3(arc, sig2)) - (om1 - f * sa0 * int_i3(arc, sig1));
    let j1 = i1_1 - int_i2(arc, sig1);
    let j2 = int_i1(arc, sig2) - int_i2(arc, sig2);
    let m12 = b
        * (arc.d_i1(sig2) * sig2.zsin() * sig1.zcos()
            - arc.d_i1(sig1) * sig1.zsin() * sig2.zcos()
            - sig1.zcos() * sig2.zcos() * (j2 - j1));
    Direct {
        lat2: geodetic(e, beta2) / DEG,
        lon2: wrap_pi(lon1d * DEG + lam12) / DEG,
        azi2: wrap_pi(sa0.zatan2(ca0 * sig2.zcos())) / DEG,
        m12,
        a12: (sig2 - sig1) / DEG,
    }
}

/// n points along the geodesic, endpoints exactly as given; out holds n * 2. Answers n, or 0 below 2.
pub fn line(e: Ellipsoid, lat1: f64, lon1: f64, lat2: f64, lon2: f64, n: usize, out: &mut [f64]) -> usize {
    if n < 2 || out.len() < n * 2 {
        return 0;
    }
    let inv = inverse(e, lat1, lon1, lat2, lon2);
    for i in 0..n {
        let t = ff(i) / ff(n - 1);
        let d = direct(e, lat1, lon1, inv.azi1, inv.s12 * t);
        out[i * 2] = d.lon2;
        out[i * 2 + 1] = d.lat2;
    }
    out[0] = lon1;
    out[1] = lat1;
    out[(n - 1) * 2] = lon2;
    out[(n - 1) * 2 + 1] = lat2;
    n
}

/// The meridian arc from the equator to a latitude, metres.
pub fn meridian_arc(e: Ellipsoid, latd: f64) -> f64 {
    let arc = Arc { k2: e.ep2(), f: e.f };
    e.b() * int_i1(arc, reduced(e, latd * DEG))
}

pub fn quarter_meridian(e: Ellipsoid) -> f64 {
    meridian_arc(e, 90.0)
}

/// the length of a whole parallel of latitude, metres
pub fn parallel_length(e: Ellipsoid, latd: f64) -> f64 {
    let phi = latd * DEG;
    let s = phi.zsin();
    let nrad = e.a / (1.0 - e.e2() * s * s).sqrt();
    2.0 * PI * nrad * phi.zcos()
}

pub struct Rhumb {
    pub s12: f64,
    pub azi12: f64,
}

fn isometric(e: Ellipsoid, phi: f64) -> f64 {
    let ecc = e.ecc();
    let s = phi.zsin();
    atanh(phi.zsin()) - ecc * atanh(ecc * s)
}

pub fn rhumb_inverse(e: Ellipsoid, lat1d: f64, lon1d: f64, lat2d: f64, lon2d: f64) -> Rhumb {
    let phi1 = lat1d * DEG;
    let phi2 = lat2d * DEG;
    let dlon = wrap_pi((lon2d - lon1d) * DEG);
    let dpsi = isometric(e, phi2) - isometric(e, phi1);
    let azi = dlon.zatan2(dpsi);
    let dm = meridian_arc(e, lat2d) - meridian_arc(e, lat1d);
    let s = if dpsi.abs() > 1e-12 {
        (dm / azi.zcos()).abs()
    } else {
        let s1 = phi1.zsin();
        let nrad = e.a / (1.0 - e.e2() * s1 * s1).sqrt();
        dlon.abs() * nrad * phi1.zcos()
    };
    Rhumb { s12: s, azi12: wrap_pi(azi) / DEG }
}

/// [lon, lat] reached on a constant bearing
pub fn rhumb_direct(e: Ellipsoid, lat1d: f64, lon1d: f64, azi12d: f64, s12: f64) -> [f64; 2] {
    let azi = azi12d * DEG;
    let phi1 = lat1d * DEG;
    let m1 = meridian_arc(e, lat1d);
    let m2 = m1 + s12 * azi.zcos();
    let lat2 = inverse_meridian_arc(e, m2);
    let phi2 = lat2 * DEG;
    let dpsi = isometric(e, phi2) - isometric(e, phi1);
    let dlon = if dpsi.abs() > 1e-12 {
        azi.ztan() * dpsi
    } else {
        let s1 = phi1.zsin();
        let nrad = e.a / (1.0 - e.e2() * s1 * s1).sqrt();
        s12 * azi.zsin() / (nrad * phi1.zcos())
    };
    [wrap_pi(lon1d * DEG + dlon) / DEG, lat2]
}

/// the latitude whose meridian arc is this, degrees -- Newton on the meridional radius
pub fn inverse_meridian_arc(e: Ellipsoid, m: f64) -> f64 {
    let quarter = quarter_meridian(e);
    if quarter == 0.0 {
        return 0.0;
    }
    let mut phi = (m / quarter) * (PI / 2.0);
    for _ in 0..60 {
        let g = meridian_arc(e, phi / DEG) - m;
        let s = phi.zsin();
        let w = 1.0 - e.e2() * s * s;
        let rho = e.a * (1.0 - e.e2()) / (w * w.sqrt());
        let dx = g / rho;
        phi -= dx;
        if dx.abs() < 1e-15 {
            break;
        }
    }
    phi / DEG
}

pub fn rhumb_line(e: Ellipsoid, lat1: f64, lon1: f64, lat2: f64, lon2: f64, n: usize, out: &mut [f64]) -> usize {
    if n < 2 || out.len() < n * 2 {
        return 0;
    }
    let r = rhumb_inverse(e, lat1, lon1, lat2, lon2);
    for i in 0..n {
        let t = ff(i) / ff(n - 1);
        let p = rhumb_direct(e, lat1, lon1, r.azi12, r.s12 * t);
        out[i * 2] = p[0];
        out[i * 2 + 1] = p[1];
    }
    out[0] = lon1;
    out[1] = lat1;
    out[(n - 1) * 2] = lon2;
    out[(n - 1) * 2 + 1] = lat2;
    n
}

// ---- ECEF and ENU -------------------------------------------------------------------------------------------------

pub fn to_ecef(e: Ellipsoid, latd: f64, lond: f64, h: f64) -> [f64; 3] {
    let phi = latd * DEG;
    let lam = lond * DEG;
    let sp = phi.zsin();
    let cp = phi.zcos();
    let nrad = e.a / (1.0 - e.e2() * sp * sp).sqrt();
    [(nrad + h) * cp * lam.zcos(), (nrad + h) * cp * lam.zsin(), (nrad * (1.0 - e.e2()) + h) * sp]
}

/// ECEF back to latitude, longitude and height: Bowring's step, then Newton.
pub fn from_ecef(e: Ellipsoid, x: f64, y: f64, z: f64) -> [f64; 3] {
    let a = e.a;
    let b = e.b();
    let e2v = e.e2();
    let ep2v = e.ep2();
    let p = hypot2(x, y);
    let lon = y.zatan2(x) / DEG;
    if p < 1e-9 {
        let sign: f64 = if z >= 0.0 { 1.0 } else { -1.0 };
        return [sign * 90.0, 0.0, z.abs() - b];
    }
    let th = (z * a).zatan2(p * b);
    let st = th.zsin();
    let ct = th.zcos();
    let mut phi = (z + ep2v * b * st * st * st).zatan2(p - e2v * a * ct * ct * ct);
    for _ in 0..4 {
        let sp = phi.zsin();
        let nrad = a / (1.0 - e2v * sp * sp).sqrt();
        let hh = p / phi.zcos() - nrad;
        let next = z.zatan2(p * (1.0 - e2v * nrad / (nrad + hh)));
        if (next - phi).abs() < 1e-16 {
            phi = next;
            break;
        }
        phi = next;
    }
    let sp = phi.zsin();
    let nrad = a / (1.0 - e2v * sp * sp).sqrt();
    let h = p / phi.zcos() - nrad;
    [phi / DEG, lon, h]
}

#[allow(clippy::too_many_arguments)]
pub fn to_enu(e: Ellipsoid, lat0: f64, lon0: f64, h0: f64, latd: f64, lond: f64, h: f64) -> [f64; 3] {
    let o = to_ecef(e, lat0, lon0, h0);
    let p = to_ecef(e, latd, lond, h);
    let dx = p[0] - o[0];
    let dy = p[1] - o[1];
    let dz = p[2] - o[2];
    let sp = (lat0 * DEG).zsin();
    let cp = (lat0 * DEG).zcos();
    let sl = (lon0 * DEG).zsin();
    let cl = (lon0 * DEG).zcos();
    [-sl * dx + cl * dy, -sp * cl * dx - sp * sl * dy + cp * dz, cp * cl * dx + cp * sl * dy + sp * dz]
}

#[allow(clippy::too_many_arguments)]
pub fn from_enu(e: Ellipsoid, lat0: f64, lon0: f64, h0: f64, en: f64, nn: f64, un: f64) -> [f64; 3] {
    let sp = (lat0 * DEG).zsin();
    let cp = (lat0 * DEG).zcos();
    let sl = (lon0 * DEG).zsin();
    let cl = (lon0 * DEG).zcos();
    let o = to_ecef(e, lat0, lon0, h0);
    let x = o[0] - sl * en - sp * cl * nn + cp * cl * un;
    let y = o[1] + cl * en - sp * sl * nn + cp * sl * un;
    let z = o[2] + cp * nn + sp * un;
    from_ecef(e, x, y, z)
}

// ---- the area -----------------------------------------------------------------------------------------------------

fn zone_area(e: Ellipsoid, phi: f64) -> f64 {
    let bb = e.b();
    if e.f == 0.0 {
        return e.a * e.a * phi.zsin();
    }
    let ecc = e.ecc();
    let s = phi.zsin();
    (bb * bb / 2.0) * (s / (1.0 - e.e2() * s * s) + atanh(ecc * s) / ecc)
}

#[derive(Clone, Copy)]
struct EdgeCtx {
    e: Ellipsoid,
    arc: Arc,
    sa0: f64,
    ca0: f64,
}

fn edge_integrand(c: EdgeCtx, om: f64) -> f64 {
    let so = om.zsin();
    let co = om.zcos();
    let d = hypot2(so, c.sa0 * co);
    if d == 0.0 {
        return 0.0;
    }
    let sgn: f64 = if c.sa0 < 0.0 { -1.0 } else { 1.0 };
    let ss = sgn * so / d;
    let cs = c.sa0.abs() * co / d;
    let sb = c.ca0 * ss;
    let cb = hypot2(c.sa0, c.ca0 * cs);
    let phi = sb.zatan2((1.0 - c.e.f) * cb);
    let dlam = 1.0 - c.e.f * c.arc.d_i3_sin(ss) * (1.0 - c.ca0 * c.ca0 * ss * ss);
    zone_area(c.e, phi) * dlam
}

pub struct AreaResult {
    pub area: f64,
    pub perimeter: f64,
}

/// The area of a polygon with geodesic edges, m^2, and its perimeter, m.
pub fn polygon_area(e: Ellipsoid, lonlat: &[f64]) -> AreaResult {
    let n = lonlat.len() / 2;
    if n < 3 {
        return AreaResult { area: 0.0, perimeter: 0.0 };
    }
    let mut area: f64 = 0.0;
    let mut perim: f64 = 0.0;
    let mut sweep: f64 = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        let lon1 = lonlat[i * 2];
        let lat1 = lonlat[i * 2 + 1];
        let lon2 = lonlat[j * 2];
        let lat2 = lonlat[j * 2 + 1];
        if lon1 == lon2 && lat1 == lat2 {
            continue;
        }
        let inv = inverse(e, lat1, lon1, lat2, lon2);
        perim += inv.s12;
        let phi1 = lat1 * DEG;
        let beta1 = reduced(e, phi1);
        let alpha1 = inv.azi1 * DEG;
        let sb1 = beta1.zsin();
        let cb1 = beta1.zcos();
        let sa1 = alpha1.zsin();
        let ca1 = alpha1.zcos();
        let sa0 = sa1 * cb1;
        let ca0 = hypot2(ca1, sa1 * sb1);
        let sig1 = sb1.zatan2(ca1 * cb1);
        let sig12 = inv.a12 * DEG;
        let sig2 = sig1 + sig12;
        let ctx = EdgeCtx { e, arc: Arc { k2: e.ep2() * ca0 * ca0, f: e.f }, sa0, ca0 };
        let dlam = wrap_pi((lon2 - lon1) * DEG);
        let dom = dlam + e.f * sa0 * (int_i3(ctx.arc, sig2) - int_i3(ctx.arc, sig1));
        let om1 = (sa0 * sig1.zsin()).zatan2(sig1.zcos());
        area += integrate_range(om1, om1 + dom, |om| edge_integrand(ctx, om));
        sweep += dlam;
    }
    let total = e.surface_area();
    let mut s = area.abs();
    if sweep.abs() > PI {
        s = (s - total / 2.0).abs();
    }
    if s > total {
        s = total;
    }
    AreaResult { area: s, perimeter: perim }
}
