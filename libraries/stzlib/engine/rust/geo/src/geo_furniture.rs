//! FURNITURE AND FLOW (GE10), ported from engine/src/geo_furniture.zig: the Julian day, the subsolar point, the
//! terminator and the night cap, solar elevation, the scale bar and how much the map's scale varies, and the flow of
//! a vector field (one streamline by fourth-order Runge-Kutta, evenly spaced streamlines, the speed, the arrows).
//! The same arithmetic in the same order.
//!
//! A line is written onto a list it is given, where the Zig writes into a buffer allocated up front: the same points,
//! and no buffer of the largest size a caller may ask for allocated before it is known how many there are.

use crate::geo_distortion;
use crate::geo_field::Grid;
use crate::geo_geodesy;
use crate::geo_projection::{self, Projection};
use crate::zig::{clamp, ff, fmod_zig, pow, usize_from};
use std::f64::consts::PI;
use stz_zmath::ZigMath;

const DEG: f64 = PI / 180.0;

#[derive(Clone, Copy)]
pub struct Sun {
    pub lat: f64,
    pub lon: f64,
    pub declination: f64,
    pub equation_of_time: f64,
}

pub fn julian_day(year: i32, month: i32, day: i32, hour: f64) -> f64 {
    let mut y = year;
    let mut m = month;
    if m <= 2 {
        y -= 1;
        m += 12;
    }
    let a = y.div_euclid(100);
    let b = 2 - a + a.div_euclid(4);
    let yf = f64::from(y);
    let mf = f64::from(m);
    let df = f64::from(day);
    (365.25 * (yf + 4716.0)).floor() + (30.6001 * (mf + 1.0)).floor() + df + f64::from(b) - 1524.5 + hour / 24.0
}

pub fn sun_at(jd: f64) -> Sun {
    let n = jd - 2451545.0;
    let mean_lon = wrap360(280.460 + 0.9856474 * n);
    let mean_anom = wrap360(357.528 + 0.9856003 * n) * DEG;
    let ecl_lon = (mean_lon + 1.915 * mean_anom.zsin() + 0.020 * (2.0 * mean_anom).zsin()) * DEG;
    let obliq = (23.439 - 0.0000004 * n) * DEG;
    let sin_dec = obliq.zsin() * ecl_lon.zsin();
    let dec = clamp(sin_dec, -1.0, 1.0).zasin() / DEG;
    let ra = (obliq.zcos() * ecl_lon.zsin()).zatan2(ecl_lon.zcos()) / DEG;
    let gmst_h = fmod_zig(18.697374558 + 24.06570982441908 * n, 24.0);
    let gmst_deg = gmst_h * 15.0;
    let lon = wrap180(ra - gmst_deg);
    let eot_deg = wrap180(mean_lon - ra);
    Sun { lat: dec, lon, declination: dec, equation_of_time: eot_deg * 4.0 }
}

fn wrap360(x: f64) -> f64 {
    let t = fmod_zig(x, 360.0);
    if t < 0.0 { t + 360.0 } else { t }
}

fn wrap180(x: f64) -> f64 {
    let mut t = fmod_zig(x + 180.0, 360.0);
    if t < 0.0 {
        t += 360.0;
    }
    t - 180.0
}

/// The small circle `angle_deg` from the subsolar point, n points closed; out holds n * 2. Answers n, or 0 below 3.
pub fn terminator(sun: Sun, angle_deg: f64, n: usize, out: &mut [f64]) -> usize {
    if n < 3 || out.len() < n * 2 {
        return 0;
    }
    let r = angle_deg * DEG;
    let f0 = sun.lat * DEG;
    let l0 = sun.lon * DEG;
    for i in 0..n {
        let b = 2.0 * PI * ff(i) / ff(n - 1);
        let sf = f0.zsin() * r.zcos() + f0.zcos() * r.zsin() * b.zcos();
        let f2 = clamp(sf, -1.0, 1.0).zasin();
        let l2 = l0 + (b.zsin() * r.zsin() * f0.zcos()).zatan2(r.zcos() - f0.zsin() * sf);
        out[i * 2] = wrap180(l2 / DEG);
        out[i * 2 + 1] = f2 / DEG;
    }
    n
}

pub fn night_cap(sun: Sun, below_horizon_deg: f64, n: usize, out: &mut [f64]) -> usize {
    let anti = Sun { lat: -sun.lat, lon: wrap180(sun.lon + 180.0), declination: -sun.declination, equation_of_time: 0.0 };
    terminator(anti, 90.0 - below_horizon_deg, n, out)
}

pub fn solar_elevation(sun: Sun, lon_deg: f64, lat_deg: f64) -> f64 {
    let f1 = sun.lat * DEG;
    let f2 = lat_deg * DEG;
    let dl = (lon_deg - sun.lon) * DEG;
    let cz = f1.zsin() * f2.zsin() + f1.zcos() * f2.zcos() * dl.zcos();
    90.0 - clamp(cz, -1.0, 1.0).zacos() / DEG
}

pub struct ScaleBar {
    pub km: f64,
    pub pixels: f64,
    pub at_lat: f64,
    pub variation: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn scale_bar(p: &Projection, target_px: f64, ref_lat: f64, ref_lon: f64, x0: f64, y0: f64, x1: f64, y1: f64) -> ScaleBar {
    let ppk = pixels_per_km_at(p, ref_lon, ref_lat);
    let mut out = ScaleBar { km: 0.0, pixels: 0.0, at_lat: ref_lat, variation: 1.0 };
    if !(ppk > 0.0) || !ppk.is_finite() {
        return out;
    }
    let raw = target_px / ppk;
    out.km = nice_number(raw);
    out.pixels = out.km * ppk;
    out.variation = scale_variation(p, x0, y0, x1, y1);
    out
}

fn pixels_per_km_at(p: &Projection, lon: f64, lat: f64) -> f64 {
    let d = 0.05;
    let Some(a) = geo_projection::forward(p, lon - d, lat) else {
        return 0.0;
    };
    let Some(b) = geo_projection::forward(p, lon + d, lat) else {
        return 0.0;
    };
    let px = ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
    let km = ground_km(lon - d, lat, lon + d, lat);
    if km <= 0.0 {
        return 0.0;
    }
    px / km
}

fn ground_km(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    geo_geodesy::inverse(geo_geodesy::WGS84, lat1, lon1, lat2, lon2).s12 / 1000.0
}

fn scale_variation(p: &Projection, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    if !(x1 > x0) || !(y1 > y0) {
        return 1.0;
    }
    let mut lo = f64::INFINITY;
    let mut hi: f64 = 0.0;
    let mut seen: usize = 0;
    for j in 0..=12usize {
        let py = y0 + (y1 - y0) * ff(j) / 12.0;
        for i in 0..=12usize {
            let px = x0 + (x1 - x0) * ff(i) / 12.0;
            let Some(g) = geo_projection::invert(p, px, py) else {
                continue;
            };
            let d = geo_distortion::distortion_at(p, g[0], g[1]);
            if !d.ok || !d.a.is_finite() || !d.b.is_finite() {
                continue;
            }
            if d.b > 0.0 && d.b < lo {
                lo = d.b;
            }
            if d.a > hi {
                hi = d.a;
            }
            seen += 1;
        }
    }
    if seen == 0 || !lo.is_finite() || lo <= 0.0 {
        return 1.0;
    }
    hi / lo
}

fn nice_number(x: f64) -> f64 {
    if !(x > 0.0) || !x.is_finite() {
        return 0.0;
    }
    let e = x.zlog10().floor();
    let p10 = pow(10.0, e);
    let m = x / p10;
    let nice: f64 = if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.0
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    nice * p10
}

// ---- flow ---------------------------------------------------------------------------------------------------------

fn sample_at(g: &Grid, u: &[f64], v: &[f64], lon: f64, lat: f64) -> Option<[f64; 2]> {
    if g.nx < 2 || g.ny < 2 || g.dlon == 0.0 || g.dlat == 0.0 {
        return None;
    }
    let fx = (lon - g.lon0) / g.dlon;
    let fy = (lat - g.lat0) / g.dlat;
    if fx < 0.0 || fy < 0.0 {
        return None;
    }
    let ix = usize_from(fx.floor());
    let jy = usize_from(fy.floor());
    if ix + 1 >= g.nx || jy + 1 >= g.ny {
        return None;
    }
    let tx = fx - fx.floor();
    let ty = fy - fy.floor();
    let c00 = jy * g.nx + ix;
    let c10 = c00 + 1;
    let c01 = c00 + g.nx;
    let c11 = c01 + 1;
    if c11 >= u.len() || c11 >= v.len() {
        return None;
    }
    let wu = u[c00] * (1.0 - tx) * (1.0 - ty) + u[c10] * tx * (1.0 - ty) + u[c01] * (1.0 - tx) * ty + u[c11] * tx * ty;
    let wv = v[c00] * (1.0 - tx) * (1.0 - ty) + v[c10] * tx * (1.0 - ty) + v[c01] * (1.0 - tx) * ty + v[c11] * tx * ty;
    if wu.is_nan() || wv.is_nan() {
        return None;
    }
    Some([wu, wv])
}

fn deriv_at(g: &Grid, u: &[f64], v: &[f64], lon: f64, lat: f64) -> Option<[f64; 2]> {
    let w = sample_at(g, u, v, lon, lat)?;
    let cf = (lat * DEG).zcos();
    if cf.abs() < 1e-6 {
        return None;
    }
    let du = w[0] / cf;
    let dv = w[1];
    let m = (du * du + dv * dv).sqrt();
    if m < 1e-12 {
        return Some([0.0, 0.0]);
    }
    Some([du / m, dv / m])
}

/// One streamline from (lon0, lat0), at most `max_steps` points and at most `cap`; pushed onto out.
#[allow(clippy::too_many_arguments)]
pub fn streamline(
    g: &Grid,
    u: &[f64],
    v: &[f64],
    lon0: f64,
    lat0: f64,
    step_deg: f64,
    max_steps: usize,
    cap: usize,
    out: &mut Vec<f64>,
) -> usize {
    let mut lon = lon0;
    let mut lat = lat0;
    let mut n: usize = 0;
    let mut s: usize = 0;
    while s < max_steps && n < cap {
        out.push(lon);
        out.push(lat);
        n += 1;
        let Some(k1) = deriv_at(g, u, v, lon, lat) else { break };
        let Some(k2) = deriv_at(g, u, v, lon + step_deg * k1[0] / 2.0, lat + step_deg * k1[1] / 2.0) else { break };
        let Some(k3) = deriv_at(g, u, v, lon + step_deg * k2[0] / 2.0, lat + step_deg * k2[1] / 2.0) else { break };
        let Some(k4) = deriv_at(g, u, v, lon + step_deg * k3[0], lat + step_deg * k3[1]) else { break };
        let dlon = step_deg * (k1[0] + 2.0 * k2[0] + 2.0 * k3[0] + k4[0]) / 6.0;
        let dlat = step_deg * (k1[1] + 2.0 * k2[1] + 2.0 * k3[1] + k4[1]) / 6.0;
        if dlon.abs() < 1e-12 && dlat.abs() < 1e-12 {
            break;
        }
        lon += dlon;
        lat += dlat;
        if lat > 89.9 || lat < -89.9 {
            break;
        }
        s += 1;
    }
    n
}

/// The box and the bucket grid evenStreamlines shares with its helpers.
struct Field<'a> {
    g: &'a Grid,
    u: &'a [f64],
    v: &'a [f64],
    lon0: f64,
    lat0: f64,
    lon1: f64,
    lat1: f64,
    cell: f64,
    nx: usize,
    ny: usize,
}

impl Field<'_> {
    fn cell_of(&self, lon: f64, lat: f64) -> Option<[usize; 2]> {
        if lon < self.lon0 || lat < self.lat0 {
            return None;
        }
        let i = usize_from((lon - self.lon0) / self.cell);
        let j = usize_from((lat - self.lat0) / self.cell);
        if i >= self.nx || j >= self.ny {
            return None;
        }
        Some([i, j])
    }

    fn near(&self, bs: &[Vec<[f64; 2]>], lon: f64, lat: f64, d: f64) -> bool {
        let Some(ce) = self.cell_of(lon, lat) else {
            return false;
        };
        let to_i64 = |n: usize| i64::try_from(n).expect("@intCast: a cell fits an i64");
        for dj in -1i64..=1 {
            let jj = to_i64(ce[1]) + dj;
            if jj < 0 || jj >= to_i64(self.ny) {
                continue;
            }
            for di in -1i64..=1 {
                let ii = to_i64(ce[0]) + di;
                if ii < 0 || ii >= to_i64(self.nx) {
                    continue;
                }
                let at = usize::try_from(jj * to_i64(self.nx) + ii).expect("@intCast: a cell is not negative");
                for q in &bs[at] {
                    let ddl = q[0] - lon;
                    let ddf = q[1] - lat;
                    if ddl * ddl + ddf * ddf < d * d {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Zig's `grow`: one direction of a streamline from the seed, written at `base` of `buf` (whose length is base),
    /// at most `cap` points; `prior` is the range of buf the other direction wrote.
    #[allow(clippy::too_many_arguments)]
    fn grow(
        &self,
        seed: [f64; 2],
        step: f64,
        max_steps: usize,
        d_test: f64,
        buckets: &[Vec<[f64; 2]>],
        buf: &mut Vec<f64>,
        base: usize,
        cap: usize,
        prior: (usize, usize),
    ) -> usize {
        let (g, u, v) = (self.g, self.u, self.v);
        let mut lon = seed[0];
        let mut lat = seed[1];
        let mut n: usize = 0;
        let mut s: usize = 0;
        while s < max_steps && n < cap {
            buf.push(lon);
            buf.push(lat);
            n += 1;
            let Some(k1) = deriv_at(g, u, v, lon, lat) else { break };
            let Some(k2) = deriv_at(g, u, v, lon + step * k1[0] / 2.0, lat + step * k1[1] / 2.0) else { break };
            let Some(k3) = deriv_at(g, u, v, lon + step * k2[0] / 2.0, lat + step * k2[1] / 2.0) else { break };
            let Some(k4) = deriv_at(g, u, v, lon + step * k3[0], lat + step * k3[1]) else { break };
            let dlon = step * (k1[0] + 2.0 * k2[0] + 2.0 * k3[0] + k4[0]) / 6.0;
            let dlat = step * (k1[1] + 2.0 * k2[1] + 2.0 * k3[1] + k4[1]) / 6.0;
            if dlon.abs() < 1e-12 && dlat.abs() < 1e-12 {
                break;
            }
            lon += dlon;
            lat += dlat;
            if lon < self.lon0 || lon > self.lon1 || lat < self.lat0 || lat > self.lat1 {
                break;
            }
            if n > 2 && self.near(buckets, lon, lat, d_test) {
                break;
            }
            let skip_f = d_test / step.abs() + 2.0;
            let skip: usize = if skip_f < 3.0 { 3 } else { usize_from(1000.0f64.min(skip_f)) };
            if n > skip {
                let mut q = 0;
                while q + skip < n {
                    let ddl = buf[base + q * 2] - lon;
                    let ddf = buf[base + q * 2 + 1] - lat;
                    if ddl * ddl + ddf * ddf < d_test * d_test {
                        return n;
                    }
                    q += 1;
                }
            }
            let prior_len = prior.1 - prior.0;
            if prior_len >= 2 && n > skip {
                let pn = prior_len / 2;
                let mut q = 0;
                while q + skip < pn {
                    let ddl = buf[prior.0 + q * 2] - lon;
                    let ddf = buf[prior.0 + q * 2 + 1] - lat;
                    if ddl * ddl + ddf * ddf < d_test * d_test {
                        return n;
                    }
                    q += 1;
                }
            }
            s += 1;
        }
        n
    }
}

/// Evenly spaced streamlines (Jobard and Lefer): every line's points back to back in `out`, and where each ends
/// (a count of points) in `ends`, at most `max_lines` lines. `room` is the length of the Zig's buffer, which decides
/// when the loop stops.
#[allow(clippy::too_many_arguments)]
pub fn even_streamlines(
    g: &Grid,
    u: &[f64],
    v: &[f64],
    lon0: f64,
    lat0: f64,
    lon1: f64,
    lat1: f64,
    d_sep: f64,
    step_deg: f64,
    max_steps: usize,
    room: usize,
    max_lines: usize,
    out: &mut Vec<f64>,
    ends: &mut Vec<usize>,
) -> usize {
    if d_sep <= 0.0 || step_deg <= 0.0 || max_lines == 0 {
        return 0;
    }
    let d_test = d_sep * 0.5;
    let cell = d_sep;
    let nx = 1usize.max(4096usize.min(usize_from(((lon1 - lon0) / cell).ceil() + 1.0)));
    let ny = 1usize.max(4096usize.min(usize_from(((lat1 - lat0) / cell).ceil() + 1.0)));
    let fld = Field { g, u, v, lon0, lat0, lon1, lat1, cell, nx, ny };
    let mut buckets: Vec<Vec<[f64; 2]>> = vec![Vec::new(); nx * ny];

    let mut written: usize = 0;
    let mut lines: usize = 0;
    let mut queue: Vec<[f64; 2]> = vec![[(lon0 + lon1) / 2.0, (lat0 + lat1) / 2.0]];
    let prime: usize = 7;
    for pj in 0..prime {
        for pi in 0..prime {
            let fx = (ff(pi) + 0.5) / ff(prime);
            let fy = (ff(pj) + 0.5) / ff(prime);
            queue.push([lon0 + (lon1 - lon0) * fx, lat0 + (lat1 - lat0) * fy]);
        }
    }

    let mut head: usize = 0;
    while head < queue.len() && lines < max_lines {
        let seed = queue[head];
        head += 1;
        if seed[0] < lon0 || seed[0] > lon1 || seed[1] < lat0 || seed[1] > lat1 {
            continue;
        }
        if fld.near(&buckets, seed[0], seed[1], d_sep) {
            continue;
        }
        let start = written;
        out.truncate(written);
        let b0 = fld.grow(seed, -step_deg, max_steps / 2, d_test, &buckets, out, written, (room - written) / 2, (0, 0));
        reverse_pairs(&mut out[written..written + b0 * 2]);
        written += b0 * 2;
        let b1 = fld.grow(seed, step_deg, max_steps / 2, d_test, &buckets, out, written, (room - written) / 2, (start, written));
        written += b1 * 2;
        let n = b0 + b1;
        if n < 8 {
            written = start;
            continue;
        }
        for k in 0..n {
            let lon = out[start + k * 2];
            let lat = out[start + k * 2 + 1];
            let Some(ce) = fld.cell_of(lon, lat) else {
                continue;
            };
            buckets[ce[1] * nx + ce[0]].push([lon, lat]);
            if k % 4 != 0 || k + 1 >= n {
                continue;
            }
            let dx = out[start + (k + 1) * 2] - lon;
            let dy = out[start + (k + 1) * 2 + 1] - lat;
            let m = (dx * dx + dy * dy).sqrt();
            if m < 1e-9 {
                continue;
            }
            queue.push([lon - dy / m * d_sep, lat + dx / m * d_sep]);
            queue.push([lon + dy / m * d_sep, lat - dx / m * d_sep]);
        }
        ends.push(written / 2);
        lines += 1;
        if written + 4 * max_steps > room {
            break;
        }
    }
    out.truncate(written);
    lines
}

/// Zig's reverseInPlace: the (lon, lat) pairs of a flat list in the opposite order.
fn reverse_pairs(xy: &mut [f64]) {
    let n = xy.len() / 2;
    let mut i = 0;
    while i < n / 2 {
        let j = n - 1 - i;
        xy.swap(i * 2, j * 2);
        xy.swap(i * 2 + 1, j * 2 + 1);
        i += 1;
    }
}

pub fn speed_at(g: &Grid, u: &[f64], v: &[f64], lon: f64, lat: f64) -> f64 {
    let Some(w) = sample_at(g, u, v, lon, lat) else {
        return 0.0;
    };
    (w[0] * w[0] + w[1] * w[1]).sqrt()
}

/// The arrows: [lon, lat, u, v, speed] at every `every`-th node, at most `cap`; pushed onto out.
pub fn vector_field(g: &Grid, u: &[f64], v: &[f64], every: usize, cap: usize, out: &mut Vec<f64>) -> usize {
    let step = if every < 1 { 1 } else { every };
    let mut n: usize = 0;
    let mut j: usize = 0;
    while j < g.ny {
        let mut i: usize = 0;
        while i < g.nx {
            if n >= cap {
                return n;
            }
            let idx = j * g.nx + i;
            if idx >= u.len() || idx >= v.len() {
                i += step;
                continue;
            }
            let wu = u[idx];
            let wv = v[idx];
            if wu.is_nan() || wv.is_nan() {
                i += step;
                continue;
            }
            out.push(g.lon_at(i));
            out.push(g.lat_at(j));
            out.push(wu);
            out.push(wv);
            out.push((wu * wu + wv * wv).sqrt());
            n += 1;
            i += step;
        }
        j += step;
    }
    n
}
