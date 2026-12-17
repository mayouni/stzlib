//! THE GALLERY'S DISTORTION (GE9), ported from engine/src/geo_distortion.zig: Tissot's indicatrix as numbers from
//! the projection's Jacobian, a whole-map summary weighted by area, the indicatrix as a ring to draw, and UTM zones.
//! The same arithmetic in the same order.

use crate::geo_projection::{self, Kind, Projection};
use crate::zig::{clamp, ff, i32_from, usize_from};
use std::f64::consts::PI;
use stz_zmath::ZigMath;

const DEG: f64 = PI / 180.0;

pub struct Distortion {
    pub h: f64,
    pub k: f64,
    pub a: f64,
    pub b: f64,
    pub areal: f64,
    pub angular: f64,
    pub crossing: f64,
    pub ok: bool,
}

pub fn distortion_at(p: &Projection, lon_deg: f64, lat_deg: f64) -> Distortion {
    let j = geo_projection::jacobian(p, lon_deg, lat_deg);
    let none = Distortion { h: 0.0, k: 0.0, a: 0.0, b: 0.0, areal: 0.0, angular: 0.0, crossing: 0.0, ok: false };
    if !j.ok {
        return none;
    }
    let cf = (lat_deg * DEG).zcos();
    if cf.abs() < 1e-9 {
        return none;
    }
    let h = (j.xp * j.xp + j.yp * j.yp).sqrt();
    let k = (j.xl * j.xl + j.yl * j.yl).sqrt() / cf;
    let areal = j.det().abs() / cf;
    if h <= 0.0 || k <= 0.0 {
        return none;
    }
    let sin_t = clamp(areal / (h * k), -1.0, 1.0);
    let sum = 0.0f64.max(h * h + k * k + 2.0 * h * k * sin_t).sqrt();
    let dif = 0.0f64.max(h * h + k * k - 2.0 * h * k * sin_t).sqrt();
    let a = (sum + dif) / 2.0;
    let b = (sum - dif) / 2.0;
    let mut ang: f64 = 0.0;
    if a + b > 0.0 {
        ang = 2.0 * clamp((a - b) / (a + b), -1.0, 1.0).zasin() / DEG;
    }
    Distortion { h, k, a, b, areal, angular: ang, crossing: sin_t.zasin() / DEG, ok: true }
}

pub struct Summary {
    pub areal_min: f64,
    pub areal_max: f64,
    pub areal_mean: f64,
    pub angular_max: f64,
    pub angular_mean: f64,
    pub sampled: usize,
}

pub fn summarise(p: &Projection, nx: usize, ny: usize) -> Summary {
    let mut out = Summary {
        areal_min: f64::INFINITY,
        areal_max: 0.0,
        areal_mean: 0.0,
        angular_max: 0.0,
        angular_mean: 0.0,
        sampled: 0,
    };
    let mut wsum: f64 = 0.0;
    for j in 0..ny {
        let t = (ff(j) + 0.5) / ff(ny);
        let lat = -90.0 + 180.0 * t;
        let w = (lat * DEG).zcos();
        if w <= 0.0 {
            continue;
        }
        for i in 0..nx {
            let u = (ff(i) + 0.5) / ff(nx);
            let lon = -180.0 + 360.0 * u;
            let d = distortion_at(p, lon, lat);
            if !d.ok || !d.areal.is_finite() || !d.angular.is_finite() {
                continue;
            }
            if d.areal < out.areal_min {
                out.areal_min = d.areal;
            }
            if d.areal > out.areal_max {
                out.areal_max = d.areal;
            }
            if d.angular > out.angular_max {
                out.angular_max = d.angular;
            }
            out.areal_mean += d.areal * w;
            out.angular_mean += d.angular * w;
            wsum += w;
            out.sampled += 1;
        }
    }
    if wsum > 0.0 {
        out.areal_mean /= wsum;
        out.angular_mean /= wsum;
    }
    if out.sampled == 0 {
        out.areal_min = 0.0;
    }
    out
}

/// Tissot's indicatrix as a ring of up to n projected points: a small circle round the place, projected; pushed
/// onto out. Answers how many projected.
pub fn indicatrix(p: &Projection, lon_deg: f64, lat_deg: f64, radius_deg: f64, n: usize, out: &mut Vec<f64>) -> usize {
    if n < 3 {
        return 0;
    }
    let mut got: usize = 0;
    let f0 = lat_deg * DEG;
    let l0 = lon_deg * DEG;
    let r = radius_deg * DEG;
    for i in 0..n {
        let b = 2.0 * PI * ff(i) / ff(n);
        let sf = f0.zsin() * r.zcos() + f0.zcos() * r.zsin() * b.zcos();
        let f2 = clamp(sf, -1.0, 1.0).zasin();
        let l2 = l0 + (b.zsin() * r.zsin() * f0.zcos()).zatan2(r.zcos() - f0.zsin() * sf);
        let Some(q) = geo_projection::forward(p, l2 / DEG, f2 / DEG) else {
            continue;
        };
        out.push(q[0]);
        out.push(q[1]);
        got += 1;
    }
    got
}

pub struct Utm {
    pub zone: u8,
    pub north: bool,
    pub central_meridian: f64,
    pub band: u8,
}

pub fn utm_zone_of(lon_deg: f64, lat_deg: f64) -> Utm {
    let mut lon = lon_deg;
    // Zig's loops never end on a longitude a turn of 360 no longer changes (an infinity, or past 2^61); refused here
    assert!(
        !(lon < -180.0 && lon + 360.0 == lon) && !(lon >= 180.0 && lon - 360.0 == lon),
        "the longitude {lon_deg} is too large to wrap"
    );
    while lon < -180.0 {
        lon += 360.0;
    }
    while lon >= 180.0 {
        lon -= 360.0;
    }
    let mut z = i32_from(((lon + 180.0) / 6.0).floor() + 1.0);
    if z < 1 {
        z = 1;
    }
    if z > 60 {
        z = 60;
    }
    if (56.0..64.0).contains(&lat_deg) && (3.0..12.0).contains(&lon) {
        z = 32;
    }
    if (72.0..84.0).contains(&lat_deg) {
        if (0.0..9.0).contains(&lon) {
            z = 31;
        } else if (9.0..21.0).contains(&lon) {
            z = 33;
        } else if (21.0..33.0).contains(&lon) {
            z = 35;
        } else if (33.0..42.0).contains(&lon) {
            z = 37;
        }
    }
    Utm {
        zone: u8::try_from(z).expect("@intCast: a zone from 1 to 60"),
        north: lat_deg >= 0.0,
        central_meridian: -183.0 + 6.0 * f64::from(z),
        band: utm_band(lat_deg),
    }
}

fn utm_band(lat: f64) -> u8 {
    if lat < -80.0 || lat > 84.0 {
        return b'Z';
    }
    let letters = b"CDEFGHJKLMNPQRSTUVWX";
    let mut i = usize_from(((lat + 80.0) / 8.0).floor());
    if i > 19 {
        i = 19;
    }
    letters[i]
}

pub fn utm_projection(zone: u8) -> Projection {
    let mut p = Projection::from_kind(Kind::TransverseMercator);
    let cm = -183.0 + 6.0 * f64::from(zone);
    p.rot = [-cm * DEG, 0.0, 0.0];
    p.scale = 0.9996;
    p.tx = 0.0;
    p.ty = 0.0;
    p
}

pub fn utm_false_easting() -> f64 {
    500000.0
}

pub fn utm_false_northing(north: bool) -> f64 {
    if north { 0.0 } else { 10000000.0 }
}
