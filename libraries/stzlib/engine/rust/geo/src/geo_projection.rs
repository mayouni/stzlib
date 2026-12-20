//! THE SPHERE (GE0, GE0c, GE1, GE2, GE9), ported from engine/src/geo_projection.zig: forty-four projections, the
//! rotation that turns the sphere first, the resampling, the clipping, the cutting and rejoining of a ring at the
//! map's edge, holes bridged into a polygon, hexagonal bins, and the fit of a projection to a box. Degrees in,
//! pixels out; radians inside. The same arithmetic in the same order as the Zig, function by function.
//!
//! Constants Zig folds at compile time in 128-bit precision are written here as the double that folding gives where
//! it differs from a double product: 0.005916 * 11, 3 * -0.081106 and 7 * 0.000893.

use crate::zig::{clamp, ff, i64_from, pow, sign};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Mutex;

const HALF_PI: f64 = PI / 2.0;
const TAU: f64 = PI * 2.0;
const DEG: f64 = PI / 180.0;
const EPS: f64 = 1e-6;

/// The forty-four projections, in the order of the Zig enum: the number is what crosses the bridge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Equirectangular,
    Mercator,
    TransverseMercator,
    CylindricalEqualArea,
    NaturalEarth,
    Mollweide,
    Sinusoidal,
    ConicEqualArea,
    ConicConformal,
    ConicEquidistant,
    Orthographic,
    Stereographic,
    Gnomonic,
    AzimuthalEqualArea,
    AzimuthalEquidistant,
    EqualEarth,
    Miller,
    CentralCylindrical,
    Cassini,
    GallStereographic,
    GallPeters,
    Behrmann,
    HoboDyer,
    Eckert1,
    Eckert2,
    Eckert3,
    Eckert4,
    Eckert5,
    Eckert6,
    Wagner6,
    Kavrayskiy7,
    Winkel1,
    Aitoff,
    Hammer,
    WinkelTripel,
    Craster,
    Collignon,
    Bonne,
    Werner,
    Polyconic,
    Loximuthal,
    Bottomley,
    Fahey,
    SinusoidalMollweide,
}

use Kind::*;
use stz_zmath::ZigMath;

const ALL: [Kind; 44] = [
    Equirectangular,
    Mercator,
    TransverseMercator,
    CylindricalEqualArea,
    NaturalEarth,
    Mollweide,
    Sinusoidal,
    ConicEqualArea,
    ConicConformal,
    ConicEquidistant,
    Orthographic,
    Stereographic,
    Gnomonic,
    AzimuthalEqualArea,
    AzimuthalEquidistant,
    EqualEarth,
    Miller,
    CentralCylindrical,
    Cassini,
    GallStereographic,
    GallPeters,
    Behrmann,
    HoboDyer,
    Eckert1,
    Eckert2,
    Eckert3,
    Eckert4,
    Eckert5,
    Eckert6,
    Wagner6,
    Kavrayskiy7,
    Winkel1,
    Aitoff,
    Hammer,
    WinkelTripel,
    Craster,
    Collignon,
    Bonne,
    Werner,
    Polyconic,
    Loximuthal,
    Bottomley,
    Fahey,
    SinusoidalMollweide,
];

impl Kind {
    /// How many projections this engine knows, asked of the table.
    pub fn count() -> usize {
        ALL.len()
    }

    /// The kind at this index, or None past the table.
    pub fn at(i: usize) -> Option<Kind> {
        ALL.get(i).copied()
    }

    /// The index that crosses the bridge.
    pub fn index(self) -> usize {
        ALL.iter().position(|&k| k == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Equirectangular => "Equirectangular",
            Mercator => "Mercator",
            TransverseMercator => "TransverseMercator",
            CylindricalEqualArea => "CylindricalEqualArea",
            NaturalEarth => "NaturalEarth",
            Mollweide => "Mollweide",
            Sinusoidal => "Sinusoidal",
            ConicEqualArea => "ConicEqualArea",
            ConicConformal => "ConicConformal",
            ConicEquidistant => "ConicEquidistant",
            Orthographic => "Orthographic",
            Stereographic => "Stereographic",
            Gnomonic => "Gnomonic",
            AzimuthalEqualArea => "AzimuthalEqualArea",
            AzimuthalEquidistant => "AzimuthalEquidistant",
            EqualEarth => "EqualEarth",
            Miller => "Miller",
            CentralCylindrical => "CentralCylindrical",
            Cassini => "Cassini",
            GallStereographic => "GallStereographic",
            GallPeters => "GallPeters",
            Behrmann => "Behrmann",
            HoboDyer => "HoboDyer",
            Eckert1 => "EckertI",
            Eckert2 => "EckertII",
            Eckert3 => "EckertIII",
            Eckert4 => "EckertIV",
            Eckert5 => "EckertV",
            Eckert6 => "EckertVI",
            Wagner6 => "WagnerVI",
            Kavrayskiy7 => "KavrayskiyVII",
            Winkel1 => "WinkelI",
            Aitoff => "Aitoff",
            Hammer => "Hammer",
            WinkelTripel => "WinkelTripel",
            Craster => "CrasterParabolic",
            Collignon => "Collignon",
            Bonne => "Bonne",
            Werner => "Werner",
            Polyconic => "Polyconic",
            Loximuthal => "Loximuthal",
            Bottomley => "Bottomley",
            Fahey => "Fahey",
            SinusoidalMollweide => "SinuMollweide",
        }
    }

    pub fn is_azimuthal(self) -> bool {
        matches!(self, Orthographic | Stereographic | Gnomonic | AzimuthalEqualArea | AzimuthalEquidistant)
    }

    pub fn default_clip_angle(self) -> f64 {
        match self {
            Orthographic => 90.0,
            Stereographic => 142.0,
            Gnomonic => 60.0,
            AzimuthalEqualArea | AzimuthalEquidistant => 180.0 - 1e-3,
            _ => 0.0,
        }
    }

    pub fn is_equal_area(self) -> bool {
        matches!(
            self,
            CylindricalEqualArea
                | Mollweide
                | Sinusoidal
                | ConicEqualArea
                | AzimuthalEqualArea
                | EqualEarth
                | GallPeters
                | Behrmann
                | HoboDyer
                | Eckert2
                | Eckert4
                | Eckert6
                | Craster
                | Collignon
                | Bonne
                | Werner
                | Hammer
                | Bottomley
                | SinusoidalMollweide
        )
    }

    pub fn is_conformal(self) -> bool {
        matches!(self, Mercator | TransverseMercator | ConicConformal | Stereographic)
    }

    pub fn is_equator_symmetric(self) -> bool {
        !matches!(
            self,
            Bonne
                | Werner
                | Polyconic
                | Loximuthal
                | Bottomley
                | ConicEqualArea
                | ConicConformal
                | ConicEquidistant
                | Cassini
                | Collignon
                | SinusoidalMollweide
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub kind: Kind,
    /// radians: yaw about the poles, then pitch, then roll
    pub rot: [f64; 3],
    /// the standard parallels, radians
    pub par: [f64; 2],
    pub scale: f64,
    pub tx: f64,
    pub ty: f64,
    /// radians; zero means not clipped on the sphere
    pub clip_angle: f64,
    /// px
    pub precision: f64,
}

impl Projection {
    pub fn from_kind(k: Kind) -> Projection {
        let par = match k {
            ConicEqualArea | ConicConformal | ConicEquidistant => [30.0 * DEG, 30.0 * DEG],
            GallPeters => [45.0 * DEG, 0.0],
            Behrmann => [30.0 * DEG, 0.0],
            HoboDyer => [37.5 * DEG, 0.0],
            Bonne => [45.0 * DEG, 0.0],
            Winkel1 => [(2.0 / PI).zacos(), 0.0],
            _ => [0.0, 0.0],
        };
        Projection {
            kind: k,
            rot: [0.0, 0.0, 0.0],
            par,
            scale: 150.0,
            tx: 480.0,
            ty: 250.0,
            clip_angle: k.default_clip_angle() * DEG,
            precision: 0.7,
        }
    }
}

// ---- rotation -----------------------------------------------------------------------------------------------------

fn rot_lambda(l: f64, delta: f64) -> f64 {
    let mut r = l + delta;
    if r > PI {
        r -= TAU;
    } else if r < -PI {
        r += TAU;
    }
    r
}

fn rot_phi_gamma(lambda: f64, phi: f64, d_phi: f64, d_gamma: f64) -> [f64; 2] {
    let cos_d_phi = d_phi.zcos();
    let sin_d_phi = d_phi.zsin();
    let cos_d_gamma = d_gamma.zcos();
    let sin_d_gamma = d_gamma.zsin();
    let cos_phi = phi.zcos();
    let x = lambda.zcos() * cos_phi;
    let y = lambda.zsin() * cos_phi;
    let z = phi.zsin();
    let k = z * cos_d_phi + x * sin_d_phi;
    [
        (y * cos_d_gamma - k * sin_d_gamma).zatan2(x * cos_d_phi - z * sin_d_phi),
        clamp(k * cos_d_gamma + y * sin_d_gamma, -1.0, 1.0).zasin(),
    ]
}

fn rot_phi_gamma_inv(lambda: f64, phi: f64, d_phi: f64, d_gamma: f64) -> [f64; 2] {
    let cos_d_phi = d_phi.zcos();
    let sin_d_phi = d_phi.zsin();
    let cos_d_gamma = d_gamma.zcos();
    let sin_d_gamma = d_gamma.zsin();
    let cos_phi = phi.zcos();
    let x = lambda.zcos() * cos_phi;
    let y = lambda.zsin() * cos_phi;
    let z = phi.zsin();
    let k = z * cos_d_gamma - y * sin_d_gamma;
    [
        (y * cos_d_gamma + z * sin_d_gamma).zatan2(x * cos_d_phi + k * sin_d_phi),
        clamp(k * cos_d_phi - x * sin_d_phi, -1.0, 1.0).zasin(),
    ]
}

/// the sphere, turned: geographic (lambda, phi) -> the rotated frame
pub fn rotate(p: &Projection, lambda: f64, phi: f64) -> [f64; 2] {
    let l = rot_lambda(lambda, p.rot[0]);
    let mut r = [l, phi];
    if p.rot[1] != 0.0 || p.rot[2] != 0.0 {
        r = rot_phi_gamma(l, phi, p.rot[1], p.rot[2]);
    }
    if p.kind == TransverseMercator {
        r = rot_phi_gamma(r[0], r[1], 0.0, HALF_PI);
    }
    r
}

pub fn unrotate(p: &Projection, lambda: f64, phi: f64) -> [f64; 2] {
    let mut l = lambda;
    let mut f = phi;
    if p.kind == TransverseMercator {
        let t = rot_phi_gamma_inv(l, f, 0.0, HALF_PI);
        l = t[0];
        f = t[1];
    }
    if p.rot[1] != 0.0 || p.rot[2] != 0.0 {
        let r = rot_phi_gamma_inv(l, f, p.rot[1], p.rot[2]);
        l = r[0];
        f = r[1];
    }
    [rot_lambda(l, -p.rot[0]), f]
}

// ---- the raw projections ------------------------------------------------------------------------------------------

const MERCATOR_LIMIT: f64 = 85.0511287798 * DEG;

/// 0.005916 * 11, as Zig folds it at compile time
const NE_C11: f64 = 0.065076;
/// 3 * -0.081106, 7 * 0.000893 and 9 * 0.003796, as Zig folds them
const EE_3A2: f64 = -0.243318;
const EE_7A3: f64 = 0.006251;
const EE_9A4: f64 = 0.034164;
const EE_A1: f64 = 1.340264;
const EE_A2: f64 = -0.081106;
const EE_A3: f64 = 0.000893;
const EE_A4: f64 = 0.003796;

fn sqrt3_over_2() -> f64 {
    3.0f64.sqrt() / 2.0
}

fn raw_forward(p: &Projection, l: f64, f: f64) -> Option<[f64; 2]> {
    match p.kind {
        Miller | CentralCylindrical | Cassini | GallStereographic | GallPeters | Behrmann | HoboDyer | Eckert1
        | Eckert2 | Eckert3 | Eckert4 | Eckert5 | Eckert6 | Wagner6 | Kavrayskiy7 | Winkel1 | Aitoff | Hammer
        | WinkelTripel | Craster | Collignon | Bonne | Werner | Polyconic | Loximuthal | Bottomley | Fahey
        | SinusoidalMollweide => raw_forward_gallery(p, l, f),
        Equirectangular => Some([l, f]),
        Mercator => {
            if f.abs() > MERCATOR_LIMIT {
                return None;
            }
            Some([l, ((HALF_PI + f) / 2.0).ztan().zln()])
        }
        TransverseMercator => {
            if f.abs() > MERCATOR_LIMIT {
                return None;
            }
            Some([((HALF_PI + f) / 2.0).ztan().zln(), -l])
        }
        CylindricalEqualArea => {
            let c = p.par[0].zcos();
            Some([l * c, f.zsin() / c])
        }
        NaturalEarth => {
            let f2 = f * f;
            let f4 = f2 * f2;
            Some([
                l * (0.8707 - 0.131979 * f2 + f4 * (-0.013791 + f4 * (0.003971 * f2 - 0.001529 * f4))),
                f * (1.007226 + f2 * (0.015085 + f4 * (-0.044475 + 0.028874 * f2 - 0.005916 * f4))),
            ])
        }
        EqualEarth => {
            let m = sqrt3_over_2();
            let t = clamp(m * f.zsin(), -1.0, 1.0).zasin();
            let t2 = t * t;
            let t6 = t2 * t2 * t2;
            Some([
                l * t.zcos() / (m * (EE_A1 + EE_3A2 * t2 + t6 * (EE_7A3 + EE_9A4 * t2))),
                t * (EE_A1 + EE_A2 * t2 + t6 * (EE_A3 + EE_A4 * t2)),
            ])
        }
        Mollweide => {
            let k = PI * f.zsin();
            let mut t = f;
            let mut i = 0;
            while i < 30 {
                let d = (t + t.zsin() - k) / (1.0 + t.zcos());
                t -= d;
                if d.abs() < 1e-12 {
                    break;
                }
                i += 1;
            }
            t /= 2.0;
            Some([2.0 * 2.0f64.sqrt() / PI * l * t.zcos(), 2.0f64.sqrt() * t.zsin()])
        }
        Sinusoidal => Some([l * f.zcos(), f]),
        ConicEqualArea => {
            let sy0 = p.par[0].zsin();
            let n = (sy0 + p.par[1].zsin()) / 2.0;
            if n.abs() < EPS {
                let c = p.par[0].zcos();
                return Some([l * c, f.zsin() / c]);
            }
            let cc = 1.0 + sy0 * (2.0 * n - sy0);
            let r0 = cc.sqrt() / n;
            let rr = (cc - 2.0 * n * f.zsin()).sqrt() / n;
            Some([rr * (l * n).zsin(), r0 - rr * (l * n).zcos()])
        }
        ConicConformal => {
            let y0 = p.par[0];
            let y1 = p.par[1];
            let cy0 = y0.zcos();
            let n = if (y0 - y1).abs() < EPS {
                y0.zsin()
            } else {
                (cy0 / y1.zcos()).zln() / ((HALF_PI / 2.0 + y1 / 2.0).ztan() / (HALF_PI / 2.0 + y0 / 2.0).ztan()).zln()
            };
            if n.abs() < EPS {
                return Some([l, ((HALF_PI + f) / 2.0).ztan().zln()]);
            }
            let ff = cy0 * pow((HALF_PI / 2.0 + y0 / 2.0).ztan(), n) / n;
            if ff * n > 0.0 {
                if f < -HALF_PI + EPS {
                    return None;
                }
            } else if f > HALF_PI - EPS {
                return None;
            }
            let rr = ff / pow((HALF_PI / 2.0 + f / 2.0).ztan(), n);
            Some([rr * (n * l).zsin(), ff - rr * (n * l).zcos()])
        }
        ConicEquidistant => {
            let y0 = p.par[0];
            let y1 = p.par[1];
            let cy0 = y0.zcos();
            let n = if (y0 - y1).abs() < EPS { y0.zsin() } else { (cy0 - y1.zcos()) / (y1 - y0) };
            if n.abs() < EPS {
                return Some([l, f]);
            }
            let g = cy0 / n + y0;
            let rr = g - f;
            Some([rr * (n * l).zsin(), g - rr * (n * l).zcos()])
        }
        Orthographic => {
            if f.zcos() * l.zcos() < 0.0 {
                return None;
            }
            Some([f.zcos() * l.zsin(), f.zsin()])
        }
        Stereographic => {
            let cy = f.zcos();
            let k = 1.0 + l.zcos() * cy;
            if k < EPS {
                return None;
            }
            Some([cy * l.zsin() / k, f.zsin() / k])
        }
        Gnomonic => {
            let cy = f.zcos();
            let k = l.zcos() * cy;
            if k < EPS {
                return None;
            }
            Some([cy * l.zsin() / k, f.zsin() / k])
        }
        AzimuthalEqualArea => {
            let cy = f.zcos();
            let c = 1.0 + l.zcos() * cy;
            if c < 1e-14 {
                return None;
            }
            let k = (2.0 / c).sqrt();
            Some([k * cy * l.zsin(), k * f.zsin()])
        }
        AzimuthalEquidistant => {
            let cy = f.zcos();
            let cc = clamp(l.zcos() * cy, -1.0, 1.0);
            let c = cc.zacos();
            let k = if c < EPS { 1.0 } else { c / c.zsin() };
            Some([k * cy * l.zsin(), k * f.zsin()])
        }
    }
}

fn azimuthal_invert(x: f64, y: f64, angle: fn(f64) -> f64) -> Option<[f64; 2]> {
    let z = (x * x + y * y).sqrt();
    let c = angle(z);
    let sc = c.zsin();
    let cc = c.zcos();
    Some([(x * sc).zatan2(z * cc), (if z == 0.0 { 0.0 } else { clamp(y * sc / z, -1.0, 1.0) }).zasin()])
}
fn ang_ortho(z: f64) -> f64 {
    clamp(z, -1.0, 1.0).zasin()
}
fn ang_stereo(z: f64) -> f64 {
    2.0 * z.zatan()
}
fn ang_gnomonic(z: f64) -> f64 {
    z.zatan()
}
fn ang_aeqa(z: f64) -> f64 {
    2.0 * clamp(z / 2.0, -1.0, 1.0).zasin()
}
fn ang_aeqd(z: f64) -> f64 {
    z
}

fn raw_forward_gallery(p: &Projection, l: f64, f: f64) -> Option<[f64; 2]> {
    match p.kind {
        Miller => Some([l, 1.25 * (PI / 4.0 + 0.4 * f).ztan().zln()]),
        CentralCylindrical => {
            if f.abs() > 1.4 {
                return None;
            }
            Some([l, f.ztan()])
        }
        Cassini => Some([clamp(f.zcos() * l.zsin(), -1.0, 1.0).zasin(), f.ztan().zatan2(l.zcos())]),
        GallStereographic => {
            let r = 2.0f64.sqrt();
            Some([l / r, (1.0 + r / 2.0) * (f / 2.0).ztan()])
        }
        GallPeters | Behrmann | HoboDyer => {
            let c = p.par[0].zcos();
            Some([l * c, f.zsin() / c])
        }
        Eckert1 => {
            let k = (4.0 / (3.0 * PI)).sqrt();
            Some([k * l * (1.0 - f.abs() / PI), k * f])
        }
        Eckert2 => {
            let a = (4.0 - 3.0 * f.abs().zsin()).sqrt();
            let sg: f64 = if f < 0.0 { -1.0 } else { 1.0 };
            Some([2.0 / (6.0 * PI).sqrt() * l * a, sg * (2.0 * PI / 3.0).sqrt() * (2.0 - a)])
        }
        Eckert3 => {
            let k = (PI * (4.0 + PI)).sqrt();
            let t = 2.0 * f / PI;
            Some([2.0 / k * l * (1.0 + 0.0f64.max(1.0 - t * t).sqrt()), 4.0 / k * f])
        }
        Eckert4 => {
            let k = (2.0 + HALF_PI) * f.zsin();
            let mut t = f / 2.0;
            let mut i = 0;
            while i < 40 {
                let c = t.zcos();
                let sn = t.zsin();
                let den = 2.0 * c * (1.0 + c);
                if den.abs() < 1e-14 {
                    break;
                }
                let d = (t + sn * c + 2.0 * sn - k) / den;
                t -= d;
                if d.abs() < 1e-14 {
                    break;
                }
                i += 1;
            }
            Some([2.0 / (PI * (4.0 + PI)).sqrt() * l * (1.0 + t.zcos()), 2.0 * (PI / (4.0 + PI)).sqrt() * t.zsin()])
        }
        Eckert5 => Some([l * (1.0 + f.zcos()) / (2.0 + PI).sqrt(), 2.0 * f / (2.0 + PI).sqrt()]),
        Eckert6 => {
            let k = (1.0 + HALF_PI) * f.zsin();
            let mut t = f;
            let mut i = 0;
            while i < 40 {
                let den = 1.0 + t.zcos();
                if den.abs() < 1e-14 {
                    break;
                }
                let d = (t + t.zsin() - k) / den;
                t -= d;
                if d.abs() < 1e-14 {
                    break;
                }
                i += 1;
            }
            Some([l * (1.0 + t.zcos()) / (2.0 + PI).sqrt(), 2.0 * t / (2.0 + PI).sqrt()])
        }
        Wagner6 => {
            let t = f / PI;
            Some([l * 0.0f64.max(1.0 - 3.0 * t * t).sqrt(), f])
        }
        Kavrayskiy7 => {
            let t = f / PI;
            Some([1.5 * l * 0.0f64.max(1.0 / 3.0 - t * t).sqrt(), f])
        }
        Winkel1 => Some([l * (f.zcos() + p.par[0].zcos()) / 2.0, f]),
        Craster => {
            let t = f / 3.0;
            Some([(3.0 / PI).sqrt() * l * (2.0 * (2.0 * t).zcos() - 1.0), (3.0 * PI).sqrt() * t.zsin()])
        }
        Collignon => {
            let a = 0.0f64.max(1.0 - f.zsin()).sqrt();
            Some([2.0 / PI.sqrt() * l * a, PI.sqrt() * (1.0 - a)])
        }
        Aitoff => {
            let a = aitoff_alpha(l, f);
            let sc = sinc_inv(a);
            Some([2.0 * f.zcos() * (l / 2.0).zsin() * sc, f.zsin() * sc])
        }
        Hammer => {
            let b = (1.0 + f.zcos() * (l / 2.0).zcos()).sqrt();
            if b == 0.0 {
                return None;
            }
            Some([2.0 * 2.0f64.sqrt() * f.zcos() * (l / 2.0).zsin() / b, 2.0f64.sqrt() * f.zsin() / b])
        }
        WinkelTripel => {
            let a = aitoff_alpha(l, f);
            let sc = sinc_inv(a);
            let c0 = 2.0 / PI;
            Some([(2.0 * f.zcos() * (l / 2.0).zsin() * sc + l * c0) / 2.0, (f.zsin() * sc + f) / 2.0])
        }
        Bottomley => {
            let sf = p.par[0].zsin();
            let den = if sf.abs() < 1e-12 { 1.0 } else { sf };
            let r = HALF_PI - f;
            if r.abs() < 1e-12 {
                return Some([0.0, HALF_PI]);
            }
            let e = l * f.zcos() / r * den;
            Some([r * e.zsin() / den, HALF_PI - r * e.zcos()])
        }
        Bonne | Werner => {
            let f1 = if p.kind == Werner { HALF_PI } else { p.par[0] };
            if f1.zsin().abs() < 1e-12 {
                return Some([l * f.zcos(), f]);
            }
            let cot = f1.zcos() / f1.zsin();
            let r = cot + f1 - f;
            if r.abs() < 1e-12 {
                return Some([0.0, cot]);
            }
            let e = l * f.zcos() / r;
            Some([r * e.zsin(), cot - r * e.zcos()])
        }
        Polyconic => {
            if f.abs() < 1e-10 {
                return Some([l, 0.0]);
            }
            let cot = f.zcos() / f.zsin();
            let e = l * f.zsin();
            Some([cot * e.zsin(), f + cot * (1.0 - e.zcos())])
        }
        Loximuthal => {
            let f0 = p.par[0];
            let df = f - f0;
            if df.abs() < 1e-10 {
                return Some([l * f0.zcos(), df]);
            }
            let a = (PI / 4.0 + f / 2.0).ztan().zln() - (PI / 4.0 + f0 / 2.0).ztan().zln();
            if a.abs() < 1e-12 {
                return Some([l * f0.zcos(), df]);
            }
            Some([l * df / a, df])
        }
        Fahey => {
            let t = (f / 2.0).ztan();
            let k = 0.0f64.max(1.0 - t * t).sqrt();
            Some([l * k * 0.819152, 1.819152 * t])
        }
        SinusoidalMollweide => {
            let break_lat = 0.7109307642;
            if f.abs() <= break_lat {
                return Some([l * f.zcos(), f]);
            }
            let k = PI * f.zsin();
            let mut t = f;
            let mut i = 0;
            while i < 40 {
                let den = 1.0 + t.zcos();
                if den.abs() < 1e-14 {
                    break;
                }
                let d = (t + t.zsin() - k) / den;
                t -= d;
                if d.abs() < 1e-14 {
                    break;
                }
                i += 1;
            }
            t /= 2.0;
            let y0 = 2.0f64.sqrt() * mollweide_theta(break_lat).zsin() - break_lat;
            let sg: f64 = if f < 0.0 { -1.0 } else { 1.0 };
            Some([2.0 * 2.0f64.sqrt() / PI * l * t.zcos(), 2.0f64.sqrt() * t.zsin() - sg * y0])
        }
        _ => None,
    }
}

fn mollweide_theta(f: f64) -> f64 {
    let k = PI * f.zsin();
    let mut t = f;
    let mut i = 0;
    while i < 40 {
        let den = 1.0 + t.zcos();
        if den.abs() < 1e-14 {
            break;
        }
        let d = (t + t.zsin() - k) / den;
        t -= d;
        if d.abs() < 1e-14 {
            break;
        }
        i += 1;
    }
    t / 2.0
}

fn aitoff_alpha(l: f64, f: f64) -> f64 {
    clamp(f.zcos() * (l / 2.0).zcos(), -1.0, 1.0).zacos()
}

fn sinc_inv(a: f64) -> f64 {
    if a.abs() < 1e-9 {
        return 1.0;
    }
    a / a.zsin()
}

fn raw_invert(p: &Projection, x: f64, y: f64) -> Option<[f64; 2]> {
    match p.kind {
        Cassini | GallStereographic | Eckert1 | Eckert2 | Eckert3 | Eckert4 | Eckert5 | Eckert6 | Wagner6
        | Kavrayskiy7 | Winkel1 | Aitoff | Hammer | WinkelTripel | Craster | Collignon | Bonne | Werner | Polyconic
        | Loximuthal | Bottomley | Fahey | SinusoidalMollweide => None,
        Miller => Some([x, 2.5 * ((0.8 * y).zexp().zatan() - PI / 4.0)]),
        CentralCylindrical => Some([x, y.zatan()]),
        GallPeters | Behrmann | HoboDyer => {
            let c = p.par[0].zcos();
            Some([x / c, clamp(y * c, -1.0, 1.0).zasin()])
        }
        Equirectangular => Some([x, y]),
        Mercator => Some([x, 2.0 * y.zexp().zatan() - HALF_PI]),
        TransverseMercator => Some([-y, 2.0 * x.zexp().zatan() - HALF_PI]),
        CylindricalEqualArea => {
            let c = p.par[0].zcos();
            Some([x / c, clamp(y * c, -1.0, 1.0).zasin()])
        }
        NaturalEarth => {
            let mut f = y;
            let mut i = 0;
            while i < 25 {
                let f2 = f * f;
                let f4 = f2 * f2;
                let fy = f * (1.007226 + f2 * (0.015085 + f4 * (-0.044475 + 0.028874 * f2 - 0.005916 * f4))) - y;
                let dfy = 1.007226 + f2 * (0.045255 + f4 * (-0.311325 + 0.259866 * f2 - NE_C11 * f4));
                let d = fy / dfy;
                f -= d;
                if d.abs() < 1e-12 {
                    break;
                }
                i += 1;
            }
            let f2 = f * f;
            let f4 = f2 * f2;
            Some([x / (0.8707 - 0.131979 * f2 + f4 * (-0.013791 + f4 * (0.003971 * f2 - 0.001529 * f4))), f])
        }
        EqualEarth => {
            let m = sqrt3_over_2();
            let mut t = y;
            let mut i = 0;
            while i < 12 {
                let t2 = t * t;
                let t6 = t2 * t2 * t2;
                let fy = t * (EE_A1 + EE_A2 * t2 + t6 * (EE_A3 + EE_A4 * t2)) - y;
                let dfy = EE_A1 + EE_3A2 * t2 + t6 * (EE_7A3 + EE_9A4 * t2);
                let d = fy / dfy;
                t -= d;
                if d.abs() < 1e-12 {
                    break;
                }
                i += 1;
            }
            let t2 = t * t;
            let t6 = t2 * t2 * t2;
            Some([
                m * x * (EE_A1 + EE_3A2 * t2 + t6 * (EE_7A3 + EE_9A4 * t2)) / t.zcos(),
                clamp(t.zsin() / m, -1.0, 1.0).zasin(),
            ])
        }
        Mollweide => {
            let t = clamp(y / 2.0f64.sqrt(), -1.0, 1.0).zasin();
            Some([
                PI * x / (2.0 * 2.0f64.sqrt() * t.zcos()),
                clamp((2.0 * t + (2.0 * t).zsin()) / PI, -1.0, 1.0).zasin(),
            ])
        }
        Sinusoidal => Some([x / y.zcos(), y]),
        ConicEqualArea => {
            let sy0 = p.par[0].zsin();
            let n = (sy0 + p.par[1].zsin()) / 2.0;
            if n.abs() < EPS {
                let c = p.par[0].zcos();
                return Some([x / c, clamp(y * c, -1.0, 1.0).zasin()]);
            }
            let cc = 1.0 + sy0 * (2.0 * n - sy0);
            let r0 = cc.sqrt() / n;
            let r0y = r0 - y;
            let mut lx = x.zatan2(r0y.abs()) * sign(r0y);
            if r0y * n < 0.0 {
                lx -= PI * sign(x) * sign(r0y);
            }
            Some([lx / n, clamp((cc - (x * x + r0y * r0y) * n * n) / (2.0 * n), -1.0, 1.0).zasin()])
        }
        ConicConformal => {
            let y0 = p.par[0];
            let y1 = p.par[1];
            let cy0 = y0.zcos();
            let n = if (y0 - y1).abs() < EPS {
                y0.zsin()
            } else {
                (cy0 / y1.zcos()).zln() / ((HALF_PI / 2.0 + y1 / 2.0).ztan() / (HALF_PI / 2.0 + y0 / 2.0).ztan()).zln()
            };
            if n.abs() < EPS {
                return Some([x, 2.0 * y.zexp().zatan() - HALF_PI]);
            }
            let ff = cy0 * pow((HALF_PI / 2.0 + y0 / 2.0).ztan(), n) / n;
            let fy = ff - y;
            let rr = sign(n) * (x * x + fy * fy).sqrt();
            let mut lx = x.zatan2(fy.abs()) * sign(fy);
            if fy * n < 0.0 {
                lx -= PI * sign(x) * sign(fy);
            }
            Some([lx / n, 2.0 * pow(ff / rr, 1.0 / n).zatan() - HALF_PI])
        }
        ConicEquidistant => {
            let y0 = p.par[0];
            let y1 = p.par[1];
            let cy0 = y0.zcos();
            let n = if (y0 - y1).abs() < EPS { y0.zsin() } else { (cy0 - y1.zcos()) / (y1 - y0) };
            if n.abs() < EPS {
                return Some([x, y]);
            }
            let g = cy0 / n + y0;
            let gy = g - y;
            let mut lx = x.zatan2(gy.abs()) * sign(gy);
            if gy * n < 0.0 {
                lx -= PI * sign(x) * sign(gy);
            }
            Some([lx / n, g - sign(n) * (x * x + gy * gy).sqrt()])
        }
        Orthographic => azimuthal_invert(x, y, ang_ortho),
        Stereographic => azimuthal_invert(x, y, ang_stereo),
        Gnomonic => azimuthal_invert(x, y, ang_gnomonic),
        AzimuthalEqualArea => azimuthal_invert(x, y, ang_aeqa),
        AzimuthalEquidistant => azimuthal_invert(x, y, ang_aeqd),
    }
}

// ---- the point ----------------------------------------------------------------------------------------------------

fn visible(p: &Projection, l: f64, f: f64) -> bool {
    if p.clip_angle > 0.0 {
        let cos_c = f.zcos() * l.zcos();
        if cos_c < p.clip_angle.zcos() - 1e-9 {
            return false;
        }
    }
    raw_forward(p, l, f).is_some()
}

fn place(p: &Projection, raw: [f64; 2]) -> [f64; 2] {
    [raw[0] * p.scale + p.tx, p.ty - raw[1] * p.scale]
}

/// The whole stream for one point: degrees in, pixels out, None behind the globe or where there is no image.
pub fn forward(p: &Projection, lon_deg: f64, lat_deg: f64) -> Option<[f64; 2]> {
    let r = rotate(p, lon_deg * DEG, lat_deg * DEG);
    if !visible(p, r[0], r[1]) {
        return None;
    }
    let raw = raw_forward(p, r[0], r[1])?;
    Some(place(p, raw))
}

/// The map without the paper: rotation and the formula, not the fit's scale and translation.
pub fn forward_no_place(p: &Projection, lon_deg: f64, lat_deg: f64) -> Option<[f64; 2]> {
    let r = rotate(p, lon_deg * DEG, lat_deg * DEG);
    if !visible(p, r[0], r[1]) {
        return None;
    }
    raw_forward(p, r[0], r[1])
}

const JSTEP: f64 = 1e-6;

#[derive(Clone, Copy)]
pub struct Jacobian {
    pub xl: f64,
    pub xp: f64,
    pub yl: f64,
    pub yp: f64,
    pub ok: bool,
}

impl Jacobian {
    pub fn det(&self) -> f64 {
        self.xl * self.yp - self.xp * self.yl
    }
}

/// The derivative of the projection at a place, by central differences.
pub fn jacobian(p: &Projection, lon_deg: f64, lat_deg: f64) -> Jacobian {
    let hs = JSTEP / DEG;
    let a = forward_no_place(p, lon_deg - hs, lat_deg);
    let b = forward_no_place(p, lon_deg + hs, lat_deg);
    let c = forward_no_place(p, lon_deg, lat_deg - hs);
    let d = forward_no_place(p, lon_deg, lat_deg + hs);
    let (Some(a), Some(b), Some(c), Some(d)) = (a, b, c, d) else {
        return Jacobian { xl: 0.0, xp: 0.0, yl: 0.0, yp: 0.0, ok: false };
    };
    let two = 2.0 * JSTEP;
    Jacobian {
        xl: (b[0] - a[0]) / two,
        xp: (d[0] - c[0]) / two,
        yl: (b[1] - a[1]) / two,
        yp: (d[1] - c[1]) / two,
        ok: true,
    }
}

/// The inverse of any projection, by Newton in two dimensions from a coarse search's nearest node.
pub fn invert_numeric(p: &Projection, x: f64, y: f64) -> Option<[f64; 2]> {
    if p.scale == 0.0 {
        return None;
    }
    let tx = (x - p.tx) / p.scale;
    let ty = (p.ty - y) / p.scale;
    let mut best_l: f64 = 0.0;
    let mut best_f: f64 = 0.0;
    let mut best_d = f64::INFINITY;
    for j in 0..=36usize {
        let lat = -90.0 + 180.0 * ff(j) / 36.0;
        for i in 0..=72usize {
            let lon = -180.0 + 360.0 * ff(i) / 72.0;
            let Some(r) = forward_no_place(p, lon, lat) else {
                continue;
            };
            let dx = r[0] - tx;
            let dy = r[1] - ty;
            let d = dx * dx + dy * dy;
            if d < best_d {
                best_d = d;
                best_l = lon;
                best_f = lat;
            }
        }
    }
    if !best_d.is_finite() {
        return None;
    }
    let mut l = best_l;
    let mut f = best_f;
    let mut it = 0;
    while it < 60 {
        let r = forward_no_place(p, l, f)?;
        let ex = r[0] - tx;
        let ey = r[1] - ty;
        if ex.abs() < 1e-13 && ey.abs() < 1e-13 {
            break;
        }
        let jc = jacobian(p, l, f);
        if !jc.ok {
            return None;
        }
        let dt = jc.det();
        if dt.abs() < 1e-14 {
            return None;
        }
        let dl = (jc.yp * ex - jc.xp * ey) / dt;
        let df = (-jc.yl * ex + jc.xl * ey) / dt;
        let mut nl = l - dl / DEG;
        let mut nf = f - df / DEG;
        if nf > 90.0 {
            nf = 90.0;
        }
        if nf < -90.0 {
            nf = -90.0;
        }
        if nl > 180.0 {
            nl = 180.0;
        }
        if nl < -180.0 {
            nl = -180.0;
        }
        let moved = (nl - l).abs() + (nf - f).abs();
        l = nl;
        f = nf;
        if moved < 1e-13 {
            break;
        }
        it += 1;
    }
    let chk = forward_no_place(p, l, f)?;
    if (chk[0] - tx).abs() > 1e-6 || (chk[1] - ty).abs() > 1e-6 {
        return None;
    }
    Some([l, f])
}

/// ...and back: pixels in, degrees out, None off the sphere. Every inverse checks its own answer.
pub fn invert(p: &Projection, x: f64, y: f64) -> Option<[f64; 2]> {
    let rx = (x - p.tx) / p.scale;
    let ry = (p.ty - y) / p.scale;
    let Some(r) = raw_invert(p, rx, ry) else {
        return invert_numeric(p, x, y);
    };
    if r[0].is_nan() || r[1].is_nan() {
        return invert_numeric(p, x, y);
    }
    if !visible(p, r[0], r[1]) {
        return None;
    }
    let g = unrotate(p, r[0], r[1]);
    let out = [g[0] / DEG, g[1] / DEG];
    let back = forward(p, out[0], out[1])?;
    let tol = 1e-6 * 1.0f64.max(p.scale.abs());
    if (back[0] - x).abs() > tol || (back[1] - y).abs() > tol {
        return None;
    }
    Some(out)
}

// ---- spherical geometry -------------------------------------------------------------------------------------------

fn to_vec(l: f64, f: f64) -> [f64; 3] {
    let c = f.zcos();
    [c * l.zcos(), c * l.zsin(), f.zsin()]
}

fn from_vec(v: [f64; 3]) -> [f64; 2] {
    [v[1].zatan2(v[0]), clamp(v[2], -1.0, 1.0).zasin()]
}

/// The point a fraction t of the way from a to b along the great circle, radians.
pub fn interpolate(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    let va = to_vec(a[0], a[1]);
    let vb = to_vec(b[0], b[1]);
    let dot = clamp(va[0] * vb[0] + va[1] * vb[1] + va[2] * vb[2], -1.0, 1.0);
    let d = dot.zacos();
    if d < 1e-12 {
        return a;
    }
    let sd = d.zsin();
    let ka = ((1.0 - t) * d).zsin() / sd;
    let kb = (t * d).zsin() / sd;
    from_vec([ka * va[0] + kb * vb[0], ka * va[1] + kb * vb[1], ka * va[2] + kb * vb[2]])
}

/// The signed area of a ring on the unit sphere, steradians, counter-clockwise positive.
pub fn ring_area(lonlat: &[f64]) -> f64 {
    let n = lonlat.len() / 2;
    if n < 3 {
        return 0.0;
    }
    let a = to_vec(lonlat[0] * DEG, lonlat[1] * DEG);
    let mut sum: f64 = 0.0;
    let mut i = 1;
    while i + 1 < n {
        let b = to_vec(lonlat[i * 2] * DEG, lonlat[i * 2 + 1] * DEG);
        let c = to_vec(lonlat[(i + 1) * 2] * DEG, lonlat[(i + 1) * 2 + 1] * DEG);
        let triple = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
        let ab = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let bc = b[0] * c[0] + b[1] * c[1] + b[2] * c[2];
        let ca = c[0] * a[0] + c[1] * a[1] + c[2] * a[2];
        sum += 2.0 * triple.zatan2(1.0 + ab + bc + ca);
        i += 1;
    }
    sum
}

/// A circle of angular radius r around (lon, lat), n points, closed: n + 1 pairs.
pub fn circle(out: &mut Vec<f64>, lon_deg: f64, lat_deg: f64, radius_deg: f64, n: usize) {
    let l0 = lon_deg * DEG;
    let f0 = lat_deg * DEG;
    let r = radius_deg * DEG;
    let sf0 = f0.zsin();
    let cf0 = f0.zcos();
    let sr = r.zsin();
    let cr = r.zcos();
    for i in 0..=n {
        let bearing = TAU * ff(i % n) / ff(n);
        let f = clamp(sf0 * cr + cf0 * sr * bearing.zcos(), -1.0, 1.0).zasin();
        let l = l0 + (bearing.zsin() * sr * cf0).zatan2(cr - sf0 * f.zsin());
        out.push(rot_lambda(l, 0.0) / DEG);
        out.push(f / DEG);
    }
}

// ---- the stream: lines on paper -----------------------------------------------------------------------------------

/// Flat pixel coordinates of every piece, back to back, and where each begins.
#[derive(Default)]
pub struct Pieces {
    pub xy: Vec<f64>,
    pub starts: Vec<usize>,
}

impl Pieces {
    pub fn begin(&mut self) {
        if let Some(&last) = self.starts.last()
            && last == self.xy.len()
        {
            return;
        }
        self.starts.push(self.xy.len());
    }

    pub fn point(&mut self, xy: [f64; 2]) {
        let n = self.xy.len();
        let start = self.starts.last().copied().unwrap_or(0);
        if n >= start + 2 {
            let dx = self.xy[n - 2] - xy[0];
            let dy = self.xy[n - 1] - xy[1];
            if dx * dx + dy * dy < 1e-12 {
                return;
            }
        }
        self.xy.push(xy[0]);
        self.xy.push(xy[1]);
    }

    /// Each piece as its flat list, an empty piece left out, as the bridge's retPieces does.
    pub fn lists(&self) -> Vec<Vec<f64>> {
        let n = self.starts.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let from = self.starts[i];
            let to = if i + 1 < n { self.starts[i + 1] } else { self.xy.len() };
            if to <= from {
                continue;
            }
            out.push(self.xy[from..to].to_vec());
        }
        out
    }
}

const MAX_DEPTH: u8 = 16;

fn crosses_seam(p: &Projection, la: f64, lb: f64) -> bool {
    if p.kind.is_azimuthal() {
        return false;
    }
    (lb - la).abs() > PI
}

struct Sampler<'a> {
    p: &'a Projection,
    out: &'a mut Pieces,
    open: bool,
}

impl Sampler<'_> {
    fn emit(&mut self, r: [f64; 2]) {
        let Some(raw) = raw_forward(self.p, r[0], r[1]) else {
            self.open = false;
            return;
        };
        if !self.open {
            self.out.begin();
            self.open = true;
        }
        self.out.point(place(self.p, raw));
    }

    fn close(&mut self) {
        self.open = false;
    }

    fn arc(&mut self, a: [f64; 2], b: [f64; 2], depth: u8) {
        if depth < MAX_DEPTH {
            let pa = raw_forward(self.p, a[0], a[1]);
            let pb = raw_forward(self.p, b[0], b[1]);
            let m = interpolate(a, b, 0.5);
            let pm = raw_forward(self.p, m[0], m[1]);
            if let (Some(pa), Some(pb), Some(pm)) = (pa, pb, pm) {
                let cx = (pa[0] + pb[0]) / 2.0;
                let cy = (pa[1] + pb[1]) / 2.0;
                let dx = (pm[0] - cx) * self.p.scale;
                let dy = (pm[1] - cy) * self.p.scale;
                let chord2 = ((pb[0] - pa[0]) * (pb[0] - pa[0]) + (pb[1] - pa[1]) * (pb[1] - pa[1]))
                    * self.p.scale
                    * self.p.scale;
                if dx * dx + dy * dy > self.p.precision * self.p.precision && chord2 > 1e-6 {
                    self.arc(a, m, depth + 1);
                    self.arc(m, b, depth + 1);
                    return;
                }
            }
        }
        self.emit(b);
    }
}

fn horizon_between(p: &Projection, a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let mut lo: f64 = 0.0;
    let mut hi: f64 = 1.0;
    let a_vis = visible(p, a[0], a[1]);
    for _ in 0..24 {
        let t = (lo + hi) / 2.0;
        let m = interpolate(a, b, t);
        if visible(p, m[0], m[1]) == a_vis {
            lo = t;
        } else {
            hi = t;
        }
    }
    interpolate(a, b, lo)
}

fn seam_between(a: [f64; 2], b: [f64; 2]) -> [[f64; 2]; 2] {
    let mut lo: f64 = 0.0;
    let mut hi: f64 = 1.0;
    let side_a = a[0] > 0.0;
    for _ in 0..24 {
        let t = (lo + hi) / 2.0;
        let m = interpolate(a, b, t);
        if (m[0] > 0.0) == side_a {
            lo = t;
        } else {
            hi = t;
        }
    }
    let m = interpolate(a, b, (lo + hi) / 2.0);
    let s: f64 = if side_a { PI } else { -PI };
    [[s, m[1]], [-s, m[1]]]
}

/// A polyline in degrees, projected: the pieces of it that are on the page.
pub fn project_line(p: &Projection, lonlat: &[f64], out: &mut Pieces) {
    let n = lonlat.len() / 2;
    if n == 0 {
        return;
    }
    let mut s = Sampler { p, out, open: false };
    let mut prev = rotate(p, lonlat[0] * DEG, lonlat[1] * DEG);
    let mut prev_vis = visible(p, prev[0], prev[1]);
    if prev_vis {
        s.emit(prev);
    }
    for i in 1..n {
        let cur = rotate(p, lonlat[i * 2] * DEG, lonlat[i * 2 + 1] * DEG);
        let cur_vis = visible(p, cur[0], cur[1]);
        if prev_vis && cur_vis {
            if crosses_seam(p, prev[0], cur[0]) {
                let x = seam_between(prev, cur);
                s.arc(prev, x[0], 0);
                s.close();
                s.emit(x[1]);
                s.arc(x[1], cur, 0);
            } else {
                s.arc(prev, cur, 0);
            }
        } else if prev_vis && !cur_vis {
            let h = horizon_between(p, prev, cur);
            s.arc(prev, h, 0);
            s.close();
        } else if !prev_vis && cur_vis {
            let h = horizon_between(p, cur, prev);
            s.emit(h);
            s.arc(h, cur, 0);
        }
        prev = cur;
        prev_vis = cur_vis;
    }
}

// ---- GE0c: filling a cut ring -------------------------------------------------------------------------------------

fn lat_limit(p: &Projection) -> f64 {
    match p.kind {
        ConicConformal => 80.0 * DEG,
        Mercator | TransverseMercator => MERCATOR_LIMIT,
        _ => HALF_PI - 1e-7,
    }
}

const SEAM_EPS: f64 = 1e-7;

fn boundary_point(p: &Projection, u: f64) -> [f64; 2] {
    let uu = u - u.floor();
    if p.kind.is_azimuthal() {
        let r = p.clip_angle;
        let t = -uu * TAU;
        return [(t.zsin() * r.zsin()).zatan2(r.zcos()), clamp(r.zsin() * t.zcos(), -1.0, 1.0).zasin()];
    }
    let l = lat_limit(p);
    let e = SEAM_EPS;
    if uu < 0.25 {
        [PI - e, -l + 2.0 * l * (uu / 0.25)]
    } else if uu < 0.5 {
        [PI - e - (TAU - 2.0 * e) * ((uu - 0.25) / 0.25), l]
    } else if uu < 0.75 {
        [-PI + e, l - 2.0 * l * ((uu - 0.5) / 0.25)]
    } else {
        [-PI + e + (TAU - 2.0 * e) * ((uu - 0.75) / 0.25), -l]
    }
}

fn boundary_param_of(p: &Projection, pt: [f64; 2]) -> f64 {
    if p.kind.is_azimuthal() {
        let t = (pt[0].zsin() * pt[1].zcos()).zatan2(pt[1].zsin());
        let mut u = -t / TAU;
        u -= u.floor();
        return u;
    }
    let l = lat_limit(p);
    let lat = clamp(pt[1], -l, l);
    if pt[0] > 0.0 && (pt[0].abs() - PI).abs() < 1e-4 {
        return 0.25 * (lat + l) / (2.0 * l);
    }
    if pt[0] < 0.0 && (pt[0].abs() - PI).abs() < 1e-4 {
        return 0.5 + 0.25 * (l - lat) / (2.0 * l);
    }
    if pt[1] > 0.0 {
        return 0.25 + 0.25 * ((PI - pt[0]) / TAU);
    }
    0.75 + 0.25 * ((pt[0] + PI) / TAU)
}

/// An angle into (-pi, pi] by whole turns, as Zig's loop does. A number so large that a turn no longer changes it
/// never leaves Zig's loop; it is refused here instead.
fn wrap_pi(x: f64) -> f64 {
    let mut r = x;
    assert!(!(r > PI && r - TAU == r) && !(r <= -PI && r + TAU == r), "the angle {x} is too large to wrap");
    while r > PI {
        r -= TAU;
    }
    while r <= -PI {
        r += TAU;
    }
    r
}

/// Does this ring contain this place on the sphere? Crossings of the half-meridian north of the place.
pub fn ring_contains(lonlat: &[f64], lon_deg: f64, lat_deg: f64) -> bool {
    let n = lonlat.len() / 2;
    if n < 3 {
        return false;
    }
    let l0 = lon_deg * DEG;
    let f0 = lat_deg * DEG;
    let mut inside = false;
    for i in 0..n {
        if ring_edge_flips(lonlat, i, n, l0, f0) {
            inside = !inside;
        }
    }
    inside
}

/// Does edge i of a ring (from vertex i to vertex i + 1, the last edge closing the ring) flip the inside-ness of the
/// place at l0, f0 (RADIANS)? The whole containment test is the parity of these flips, so a caller that knows which
/// edges can flip (geo_locate.rs's band index) asks only those and gets the same answer, bit for bit (geo_projection.zig
/// ringEdgeFlips at stzlib 78c115901).
#[inline]
pub fn ring_edge_flips(lonlat: &[f64], i: usize, n: usize, l0: f64, f0: f64) -> bool {
    let j = (i + 1) % n;
    let la = lonlat[i * 2] * DEG;
    let fa = lonlat[i * 2 + 1] * DEG;
    let lb = lonlat[j * 2] * DEG;
    let fb = lonlat[j * 2 + 1] * DEG;
    let d = wrap_pi(lb - la);
    if d.abs() < 1e-12 {
        return false;
    }
    let u = wrap_pi(l0 - la);
    let on_it = if d > 0.0 { u >= 0.0 && u < d } else { u >= d && u < 0.0 };
    if !on_it {
        return false;
    }
    let sab = (lb - la).zsin();
    if sab.abs() < 1e-12 {
        return false;
    }
    let tf = (fa.ztan() * (lb - l0).zsin() + fb.ztan() * (l0 - la).zsin()) / sab;
    tf.zatan() > f0
}

#[derive(Default)]
struct Seg {
    pts: Vec<[f64; 2]>,
    entry: Option<f64>,
    exit: Option<f64>,
    used: bool,
}

fn edge_between(p: &Projection, a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    horizon_between(p, a, b)
}

fn cur_mut(cur: &mut Option<Seg>) -> &mut Seg {
    // Zig's `cur.?`: a segment is open whenever the walk is inside; were it not, ReleaseSafe would stop the host
    cur.as_mut().expect("a ring walk inside the map has an open segment")
}

/// One ring, cut and rejoined: closed polygons in the rotated frame.
fn cut_and_rejoin(p: &Projection, rot: &[[f64; 2]], out: &mut Vec<Vec<[f64; 2]>>) {
    let n = rot.len();
    if n < 3 {
        return;
    }
    let mut any_out = false;
    let mut any_seam = false;
    for q in rot {
        if !visible(p, q[0], q[1]) {
            any_out = true;
        }
    }
    for i in 0..n {
        let a = rot[i];
        let b = rot[(i + 1) % n];
        if crosses_seam(p, a[0], b[0]) {
            any_seam = true;
        }
    }
    if !any_out && !any_seam {
        out.push(rot.to_vec());
        return;
    }

    let mut segs: Vec<Seg> = Vec::new();
    let mut cur: Option<Seg> = None;
    if visible(p, rot[0][0], rot[0][1]) {
        let mut s = Seg::default();
        s.pts.push(rot[0]);
        cur = Some(s);
    }

    for i in 0..n {
        let a = rot[i];
        let b = rot[(i + 1) % n];
        let a_in = visible(p, a[0], a[1]);
        let b_in = visible(p, b[0], b[1]);
        if a_in && b_in {
            if crosses_seam(p, a[0], b[0]) {
                let x = seam_between(a, b);
                let c = cur_mut(&mut cur);
                c.pts.push(x[0]);
                c.exit = Some(boundary_param_of(p, x[0]));
                if let Some(done) = cur.take() {
                    segs.push(done);
                }
                let mut s = Seg { entry: Some(boundary_param_of(p, x[1])), ..Seg::default() };
                s.pts.push(x[1]);
                s.pts.push(b);
                cur = Some(s);
            } else {
                cur_mut(&mut cur).pts.push(b);
            }
        } else if a_in && !b_in {
            let h = edge_between(p, a, b);
            let c = cur_mut(&mut cur);
            c.pts.push(h);
            c.exit = Some(boundary_param_of(p, h));
            if let Some(done) = cur.take() {
                segs.push(done);
            }
        } else if !a_in && b_in {
            let h = edge_between(p, b, a);
            let mut s = Seg { entry: Some(boundary_param_of(p, h)), ..Seg::default() };
            s.pts.push(h);
            s.pts.push(b);
            cur = Some(s);
        }
    }

    if let Some(mut c) = cur.take()
        && !segs.is_empty()
        && segs[0].entry.is_none()
    {
        let first = std::mem::take(&mut segs[0]);
        c.pts.extend_from_slice(&first.pts);
        c.exit = first.exit;
        segs[0] = c;
    }

    if segs.is_empty() {
        return;
    }

    let mut order: Vec<usize> = (0..segs.len()).collect();
    let mut a2 = 1;
    while a2 < order.len() {
        let key = order[a2];
        let ku = segs[key].entry.unwrap_or(0.0);
        let mut b2 = a2;
        while b2 > 0 && segs[order[b2 - 1]].entry.unwrap_or(0.0) > ku {
            order[b2] = order[b2 - 1];
            b2 -= 1;
        }
        order[b2] = key;
        a2 += 1;
    }

    const STEP: f64 = 1.0 / 720.0;

    for start in 0..segs.len() {
        if segs[start].used {
            continue;
        }
        let mut poly: Vec<[f64; 2]> = Vec::new();
        let mut at = start;
        let mut guard = 0;
        while guard < segs.len() * 4 {
            segs[at].used = true;
            poly.extend_from_slice(&segs[at].pts);
            let Some(ex) = segs[at].exit else {
                break;
            };
            let mut best: Option<usize> = None;
            let mut best_gap: f64 = 2.0;
            for &k in &order {
                let Some(en) = segs[k].entry else {
                    continue;
                };
                let mut gap = en - ex;
                while gap < 0.0 {
                    gap += 1.0;
                }
                if gap < best_gap {
                    best_gap = gap;
                    best = Some(k);
                }
            }
            let Some(nxt) = best else {
                break;
            };
            let mut u = ex;
            let mut walked: f64 = 0.0;
            while walked < best_gap {
                u += STEP;
                walked += STEP;
                if walked >= best_gap {
                    break;
                }
                poly.push(boundary_point(p, u));
            }
            if nxt == start {
                break;
            }
            at = nxt;
            guard += 1;
        }
        if poly.len() >= 3 {
            out.push(poly);
        }
    }
}

/// A ring, closed on the paper: polygons that can be filled.
pub fn project_ring_filled(p: &Projection, lonlat: &[f64], out: &mut Pieces) {
    let mut polys: Vec<Vec<[f64; 2]>> = Vec::new();
    rotate_and_cut(p, lonlat, &mut polys);
    for pl in &polys {
        emit_poly(p, pl, out);
    }
}

// ---- GE1: a ring with holes ---------------------------------------------------------------------------------------

fn segs_cross(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let d1 = cross2(c, d, a);
    let d2 = cross2(c, d, b);
    let d3 = cross2(a, b, c);
    let d4 = cross2(a, b, d);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn cross2(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn hits_ring(ring: &[[f64; 2]], a: [f64; 2], b: [f64; 2], skip_i: usize, has_skip: bool) -> bool {
    let n = ring.len();
    for i in 0..n {
        let j = (i + 1) % n;
        if has_skip && (i == skip_i || j == skip_i) {
            continue;
        }
        if segs_cross(a, b, ring[i], ring[j]) {
            return true;
        }
    }
    false
}

fn bridge_hole(outer: &[[f64; 2]], hole: &[[f64; 2]], others: &[&[[f64; 2]]]) -> Option<Vec<[f64; 2]>> {
    if outer.len() < 3 || hole.len() < 3 {
        return None;
    }
    let mut hm = 0;
    for (i, q) in hole.iter().enumerate() {
        if q[0] > hole[hm][0] {
            hm = i;
        }
    }
    let m = hole[hm];
    let key = |pt: [f64; 2], q: [f64; 2]| {
        let dx = pt[0] - q[0];
        let dy = pt[1] - q[1];
        dx * dx + dy * dy
    };
    let mut order: Vec<usize> = (0..outer.len()).collect();
    let mut a = 1;
    while a < order.len() {
        let k = order[a];
        let kk = key(m, outer[k]);
        let mut b = a;
        while b > 0 && key(m, outer[order[b - 1]]) > kk {
            order[b] = order[b - 1];
            b -= 1;
        }
        order[b] = k;
        a += 1;
    }
    for &vi in &order {
        let v = outer[vi];
        if hits_ring(outer, m, v, vi, true) {
            continue;
        }
        if hits_ring(hole, m, v, hm, true) {
            continue;
        }
        if others.iter().any(|o| hits_ring(o, m, v, 0, false)) {
            continue;
        }
        let mut outp: Vec<[f64; 2]> = Vec::with_capacity(outer.len() + hole.len() + 2);
        for k in 0..outer.len() {
            outp.push(outer[(vi + k) % outer.len()]);
        }
        outp.push(v);
        for k in 0..hole.len() {
            outp.push(hole[(hm + hole.len() - k) % hole.len()]);
        }
        outp.push(m);
        return Some(outp);
    }
    None
}

/// How many holes the last polygon read could not be given: Zig's file-level `holes_dropped`.
static HOLES_DROPPED: Mutex<u32> = Mutex::new(0);

pub fn holes_dropped() -> u32 {
    *HOLES_DROPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn set_holes_dropped(n: u32) {
    *HOLES_DROPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = n;
}

/// A polygon -- an outer ring and its holes -- closed on the paper. The count of holes dropped is kept only once
/// the call has its answer, so a refused call leaves the count of the last answered one.
pub fn project_polygon_filled(p: &Projection, rings: &[Vec<f64>], out: &mut Pieces) {
    let dropped = polygon_filled(p, rings, out);
    set_holes_dropped(dropped);
}

fn polygon_filled(p: &Projection, rings: &[Vec<f64>], out: &mut Pieces) -> u32 {
    if rings.is_empty() {
        return 0;
    }
    if rings.len() == 1 {
        project_ring_filled(p, &rings[0], out);
        return 0;
    }
    let mut outer_polys: Vec<Vec<[f64; 2]>> = Vec::new();
    rotate_and_cut(p, &rings[0], &mut outer_polys);
    if outer_polys.len() != 1 {
        let dropped = u32::try_from(rings.len() - 1).expect("@intCast: the holes of one polygon fit a u32");
        for pl in &outer_polys {
            emit_poly(p, pl, out);
        }
        return dropped;
    }
    let mut dropped: u32 = 0;
    let mut holes: Vec<Vec<[f64; 2]>> = Vec::new();
    for r in &rings[1..] {
        let mut hp: Vec<Vec<[f64; 2]>> = Vec::new();
        rotate_and_cut(p, r, &mut hp);
        if hp.len() == 1 {
            holes.push(std::mem::take(&mut hp[0]));
        } else {
            dropped += 1;
        }
    }
    let mut cur: Vec<[f64; 2]> = outer_polys[0].clone();
    for (hi, h) in holes.iter().enumerate() {
        let others: Vec<&[[f64; 2]]> =
            holes.iter().enumerate().filter(|(oi, _)| *oi != hi).map(|(_, o)| o.as_slice()).collect();
        match bridge_hole(&cur, h, &others) {
            Some(mm) => cur = mm,
            None => dropped += 1,
        }
    }
    emit_poly(p, &cur, out);
    dropped
}

fn rotate_and_cut(p: &Projection, lonlat: &[f64], out: &mut Vec<Vec<[f64; 2]>>) {
    let n0 = lonlat.len() / 2;
    if n0 < 3 {
        return;
    }
    let mut n = n0;
    if lonlat[0] == lonlat[(n - 1) * 2] && lonlat[1] == lonlat[(n - 1) * 2 + 1] {
        n -= 1;
    }
    if n < 3 {
        return;
    }
    let ccw = ring_area(lonlat) >= 0.0;
    let mut rot: Vec<[f64; 2]> = Vec::with_capacity(n);
    for i in 0..n {
        let k = if ccw { i } else { n - 1 - i };
        rot.push(rotate(p, lonlat[k * 2] * DEG, lonlat[k * 2 + 1] * DEG));
    }
    cut_and_rejoin(p, &rot, out);
}

fn emit_poly(p: &Projection, pl: &[[f64; 2]], out: &mut Pieces) {
    if pl.len() < 3 {
        return;
    }
    out.begin();
    let mut s = Sampler { p, out, open: true };
    s.emit(pl[0]);
    for i in 1..=pl.len() {
        s.arc(pl[i - 1], pl[i % pl.len()], 0);
    }
}

/// A closed ring, projected as a line.
pub fn project_ring(p: &Projection, lonlat: &[f64], out: &mut Pieces) {
    let n = lonlat.len() / 2;
    if n < 2 {
        return;
    }
    let closed = lonlat[0] == lonlat[(n - 1) * 2] && lonlat[1] == lonlat[(n - 1) * 2 + 1];
    if closed {
        project_line(p, lonlat, out);
        return;
    }
    let mut buf: Vec<f64> = Vec::with_capacity(lonlat.len() + 2);
    buf.extend_from_slice(lonlat);
    buf.push(lonlat[0]);
    buf.push(lonlat[1]);
    project_line(p, &buf, out);
}

/// Meridians and parallels every `step_deg` degrees, sampled every 2.5.
pub fn graticule(p: &Projection, step_deg: f64, out: &mut Pieces) {
    let sample: f64 = 2.5;
    let mut line: Vec<f64> = Vec::new();
    let mut lon: f64 = -180.0;
    while lon < 180.0 - 1e-9 {
        line.clear();
        let mut lat: f64 = -80.0;
        while lat <= 80.0 + 1e-9 {
            line.push(lon);
            line.push(lat);
            lat += sample;
        }
        project_line(p, &line, out);
        lon += step_deg;
    }
    let mut lat: f64 = -80.0;
    while lat <= 80.0 + 1e-9 {
        line.clear();
        let mut l2: f64 = -180.0;
        while l2 <= 180.0 + 1e-9 {
            line.push(l2);
            line.push(lat);
            l2 += sample;
        }
        project_line(p, &line, out);
        lat += step_deg;
    }
}

/// The outline of the world on this projection.
pub fn outline(p: &Projection, out: &mut Pieces) {
    let n: usize = 360;
    out.begin();
    if p.kind.is_azimuthal() {
        let r = p.clip_angle;
        for i in 0..=n {
            let t = TAU * ff(i % n) / ff(n);
            let f = clamp(r.zsin() * t.zcos(), -1.0, 1.0).zasin();
            let l = (t.zsin() * r.zsin()).zatan2(r.zcos());
            let Some(raw) = raw_forward(p, l, f) else {
                continue;
            };
            out.point(place(p, raw));
        }
        return;
    }
    let e: f64 = 1e-7;
    let lat_lim: f64 = match p.kind {
        ConicConformal => 80.0 * DEG,
        Mercator | TransverseMercator => MERCATOR_LIMIT,
        _ => HALF_PI - e,
    };
    for i in 0..=n / 2 {
        let f = -lat_lim + 2.0 * lat_lim * ff(i) / ff(n / 2);
        if let Some(raw) = raw_forward(p, -PI + e, f) {
            out.point(place(p, raw));
        }
    }
    for i in 0..=n {
        let l = -PI + e + (TAU - 2.0 * e) * ff(i) / ff(n);
        if let Some(raw) = raw_forward(p, l, lat_lim) {
            out.point(place(p, raw));
        }
    }
    for i in 0..=n / 2 {
        let f = lat_lim - 2.0 * lat_lim * ff(i) / ff(n / 2);
        if let Some(raw) = raw_forward(p, PI - e, f) {
            out.point(place(p, raw));
        }
    }
    for i in 0..=n {
        let l = PI - e - (TAU - 2.0 * e) * ff(i) / ff(n);
        if let Some(raw) = raw_forward(p, l, -lat_lim) {
            out.point(place(p, raw));
        }
    }
}

// ---- GE2: hexagonal bins ------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Bin {
    pub cx: f64,
    pub cy: f64,
    pub n: u32,
}

/// Paper coordinates counted into hexagonal cells, rows staggered by a half.
pub fn hexbin(xy: &[f64], radius: f64, out: &mut Vec<Bin>) {
    if radius <= 0.0 {
        return;
    }
    let n = xy.len() / 2;
    if n == 0 {
        return;
    }
    let dx = radius * 3.0f64.sqrt();
    let dy = radius * 1.5;
    let mut table: HashMap<i64, usize> = HashMap::new();
    for k in 0..n {
        let x = xy[k * 2];
        let y = xy[k * 2 + 1];
        let py = y / dy;
        let mut pj = py.round();
        // (Zig also sets px = pi in the swap below; px is not read again, so that store is left out)
        let px = x / dx - crate::zig::fmod_zig(pj, 2.0) / 2.0;
        let mut pi = px.round();
        let py1 = py - pj;
        if py1.abs() * 3.0 > 1.0 {
            let px1 = px - pi;
            let pi2 = pi + (if px < pi { -1.0 } else { 1.0 }) / 2.0;
            let pj2 = pj + (if py < pj { -1.0 } else { 1.0 });
            let px2 = px - pi2;
            let py2 = py - pj2;
            if px1 * px1 + py1 * py1 > px2 * px2 + py2 * py2 {
                pi = pi2 + (if crate::zig::fmod_zig(pj, 2.0) != 0.0 { 1.0 } else { -1.0 }) / 2.0;
                pj = pj2;
            }
        }
        let ii = i64_from(pi.round());
        let jj = i64_from(pj);
        let key = ii * 1_000_003 + jj;
        if let Some(&at) = table.get(&key) {
            out[at].n += 1;
        } else {
            table.insert(key, out.len());
            out.push(Bin {
                cx: (crate::zig::ffi(ii) + crate::zig::fmod_zig(crate::zig::ffi(jj), 2.0) / 2.0) * dx,
                cy: crate::zig::ffi(jj) * dy,
                n: 1,
            });
        }
    }
}

/// One hexagon's six corners, flat.
pub fn hexagon(cx: f64, cy: f64, radius: f64, out: &mut Vec<f64>) {
    for i in 0..6usize {
        let a = (PI / 3.0) * ff(i) + PI / 6.0;
        out.push(cx + radius * a.zcos());
        out.push(cy + radius * a.zsin());
    }
}

// ---- fit ----------------------------------------------------------------------------------------------------------

/// Scale and translate so the projected bounds of `lonlat` fill the box with `pad` of air; false when nothing
/// projects.
pub fn fit_points(p: &mut Projection, lonlat: &[f64], x0: f64, y0: f64, x1: f64, y1: f64, pad: f64) -> bool {
    let saved = (p.scale, p.tx, p.ty);
    p.scale = 1.0;
    p.tx = 0.0;
    p.ty = 0.0;
    let mut minx = f64::INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    let n = lonlat.len() / 2;
    for i in 0..n {
        let Some(q) = forward(p, lonlat[i * 2], lonlat[i * 2 + 1]) else {
            continue;
        };
        if q[0] < minx {
            minx = q[0];
        }
        if q[0] > maxx {
            maxx = q[0];
        }
        if q[1] < miny {
            miny = q[1];
        }
        if q[1] > maxy {
            maxy = q[1];
        }
    }
    if minx > maxx {
        (p.scale, p.tx, p.ty) = saved;
        return false;
    }
    fit_box(p, minx, miny, maxx, maxy, x0, y0, x1, y1, pad);
    true
}

#[allow(clippy::too_many_arguments)]
fn fit_box(p: &mut Projection, minx: f64, miny: f64, maxx: f64, maxy: f64, x0: f64, y0: f64, x1: f64, y1: f64, pad: f64) {
    let w = maxx - minx;
    let h = maxy - miny;
    let bw = x1 - x0 - 2.0 * pad;
    let bh = y1 - y0 - 2.0 * pad;
    let k = (if w > 0.0 { bw / w } else { f64::INFINITY }).min(if h > 0.0 { bh / h } else { f64::INFINITY });
    p.scale = k;
    p.tx = x0 + pad + (bw - w * k) / 2.0 - minx * k;
    p.ty = y0 + pad + (bh - h * k) / 2.0 - miny * k;
}

/// Fit the whole sphere -- the outline -- into the box.
pub fn fit_sphere(p: &mut Projection, x0: f64, y0: f64, x1: f64, y1: f64, pad: f64) -> bool {
    let saved = (p.scale, p.tx, p.ty);
    p.scale = 1.0;
    p.tx = 0.0;
    p.ty = 0.0;
    let mut pieces = Pieces::default();
    outline(p, &mut pieces);
    let mut minx = f64::INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    let mut i = 0;
    while i + 1 < pieces.xy.len() {
        let x = pieces.xy[i];
        let y = pieces.xy[i + 1];
        if x < minx {
            minx = x;
        }
        if x > maxx {
            maxx = x;
        }
        if y < miny {
            miny = y;
        }
        if y > maxy {
            maxy = y;
        }
        i += 2;
    }
    if minx > maxx {
        (p.scale, p.tx, p.ty) = saved;
        return false;
    }
    fit_box(p, minx, miny, maxx, maxy, x0, y0, x1, y1, pad);
    true
}
