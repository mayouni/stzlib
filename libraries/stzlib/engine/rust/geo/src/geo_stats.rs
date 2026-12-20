//! POINT PATTERNS ON THE SPHERE (GE7a), ported from engine/src/geo_stats.zig: great-circle distances by the chord,
//! the study window, uniform sampling on the sphere, nearest neighbours, Clark-Evans with Donnelly's correction,
//! Ripley's K, the G and F functions, the simulation envelope, centres, the standard deviational ellipse, and two
//! more processes (Matern cluster, hard core). The same arithmetic in the same order; the random draws are Zig's own
//! DefaultPrng, so a seed answers the Zig's points.

use crate::geo_projection;
use crate::zig::{Prng, ff};
use std::f64::consts::PI;
use stz_zmath::ZigMath;

const DEG: f64 = PI / 180.0;
const EARTH_KM: f64 = 6371.0088;

#[derive(Clone, Copy)]
pub struct V3 {
    x: f64,
    y: f64,
    z: f64,
}

fn unit(lon_deg: f64, lat_deg: f64) -> V3 {
    let l = lon_deg * DEG;
    let f = lat_deg * DEG;
    let c = f.zcos();
    V3 { x: c * l.zcos(), y: c * l.zsin(), z: f.zsin() }
}

fn to_lon_lat(v: V3) -> [f64; 2] {
    let n = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
    if n < 1e-300 {
        return [0.0, 0.0];
    }
    [v.y.zatan2(v.x) / DEG, (v.z / n).zasin() / DEG]
}

fn dist_km(a: V3, b: V3) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    let dz = a.z - b.z;
    let chord = (dx * dx + dy * dy + dz * dz).sqrt();
    let mut h = chord / 2.0;
    if h > 1.0 {
        h = 1.0;
    }
    2.0 * EARTH_KM * h.zasin()
}

/// great-circle distance in km between two places, by the chord
pub fn distance_km(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    dist_km(unit(lon1, lat1), unit(lon2, lat2))
}

fn to_units(lonlat: &[f64]) -> Vec<V3> {
    let n = lonlat.len() / 2;
    (0..n).map(|i| unit(lonlat[i * 2], lonlat[i * 2 + 1])).collect()
}

/// the length of a ring in km along great circles, closed
pub fn ring_length_km(lonlat: &[f64]) -> f64 {
    let n = lonlat.len() / 2;
    if n < 2 {
        return 0.0;
    }
    let mut total: f64 = 0.0;
    let first = unit(lonlat[0], lonlat[1]);
    let mut prev = first;
    for i in 1..n {
        let cur = unit(lonlat[i * 2], lonlat[i * 2 + 1]);
        total += dist_km(prev, cur);
        prev = cur;
    }
    total + dist_km(prev, first)
}

/// The study region as outer rings and its box [lon0, lat0, lon1, lat1]; a point is inside when any ring holds it.
pub struct Window {
    pub rings: Vec<Vec<f64>>,
    pub bbox: [f64; 4],
}

impl Window {
    pub fn contains(&self, lon: f64, lat: f64) -> bool {
        self.rings.iter().any(|r| geo_projection::ring_contains(r, lon, lat))
    }
}

/// `seed +% (k + 1) *% 0x9E3779B97F4A7C15`: Zig's seed of the k-th simulation (the inner add is checked, the rest
/// wraps)
pub fn nth_seed(seed: u64, k: usize, add: usize) -> u64 {
    let kk = u64::try_from(k).expect("a usize fits a u64") + u64::try_from(add).expect("a usize fits a u64");
    seed.wrapping_add(kk.wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// Up to `n` points uniform on the sphere inside the window, by rejection in the box: pushed onto `out`.
pub fn sample_inside(w: &Window, n: usize, seed: u64, out: &mut Vec<f64>) -> usize {
    let mut prng = Prng::init(seed);
    let lon0 = w.bbox[0];
    let lon1 = w.bbox[2];
    let s0 = (w.bbox[1] * DEG).zsin();
    let s1 = (w.bbox[3] * DEG).zsin();
    let mut placed: usize = 0;
    let mut tries: usize = 0;
    let cap: usize = n * 400 + 4000;
    while placed < n && tries < cap {
        let lon = lon0 + (lon1 - lon0) * prng.float();
        let lat = (s0 + (s1 - s0) * prng.float()).zasin() / DEG;
        tries += 1;
        if !w.contains(lon, lat) {
            continue;
        }
        out.push(lon);
        out.push(lat);
        placed += 1;
    }
    placed
}

/// the distance from every point to its nearest other point, km; out holds one per point
pub fn nearest_neighbour_km(lonlat: &[f64], out: &mut [f64]) {
    let u = to_units(lonlat);
    let n = u.len();
    for o in out.iter_mut().take(n) {
        *o = f64::INFINITY;
    }
    for i in 0..n {
        for j in i + 1..n {
            let d = dist_km(u[i], u[j]);
            if d < out[i] {
                out[i] = d;
            }
            if d < out[j] {
                out[j] = d;
            }
        }
    }
}

pub struct ClarkEvans {
    pub r: f64,
    pub z: f64,
    pub observed_km: f64,
    pub expected_km: f64,
}

/// Clark and Evans (1954), with Donnelly's edge correction (1978); a perimeter of 0 gives the uncorrected index.
pub fn clark_evans(nn_km: &[f64], area_km2: f64, perimeter_km: f64) -> ClarkEvans {
    let n = ff(nn_km.len());
    if nn_km.len() < 2 || area_km2 <= 0.0 {
        return ClarkEvans { r: 0.0, z: 0.0, observed_km: 0.0, expected_km: 0.0 };
    }
    let mut s: f64 = 0.0;
    for &d in nn_km {
        s += d;
    }
    let obs = s / n;
    let exp = 0.5 * (area_km2 / n).sqrt() + (0.0514 + 0.041 / n.sqrt()) * perimeter_km / n;
    let variance = 0.070 * area_km2 / (n * n) + 0.037 * perimeter_km * (area_km2 / (n * n * n * n * n)).sqrt();
    let se = variance.sqrt();
    ClarkEvans { r: obs / exp, z: (obs - exp) / se, observed_km: obs, expected_km: exp }
}

/// first index whose radius is >= d, or radii.len() when d is beyond them all
fn bin_of(radii: &[f64], d: f64) -> usize {
    let mut lo = 0;
    let mut hi = radii.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if radii[mid] < d {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Ripley's K at each radius, uncorrected for the edge; out holds one per radius.
pub fn ripley_k(lonlat: &[f64], area_km2: f64, radii: &[f64], out: &mut [f64]) {
    let u = to_units(lonlat);
    let n = u.len();
    let mut counts = vec![0.0f64; radii.len() + 1];
    for i in 0..n {
        for j in i + 1..n {
            counts[bin_of(radii, dist_km(u[i], u[j]))] += 2.0;
        }
    }
    let nf = ff(n);
    let scale = if n > 1 { area_km2 / (nf * (nf - 1.0)) } else { 0.0 };
    let mut acc: f64 = 0.0;
    for k in 0..radii.len() {
        acc += counts[k];
        out[k] = acc * scale;
    }
}

/// the fraction of values <= each radius; out holds one per radius
pub fn cdf_at(values: &[f64], radii: &[f64], out: &mut [f64]) {
    for o in out.iter_mut().take(radii.len()) {
        *o = 0.0;
    }
    if values.is_empty() {
        return;
    }
    for &v in values {
        let b = bin_of(radii, v);
        if b < radii.len() {
            out[b] += 1.0;
        }
    }
    let n = ff(values.len());
    let mut acc: f64 = 0.0;
    for k in 0..radii.len() {
        acc += out[k];
        out[k] = acc / n;
    }
}

/// distance from each of up to m uniform test points in the window to the nearest data point, pushed onto out;
/// None when the test points cannot be allocated, as Zig's alloc fails
pub fn empty_space_km(lonlat: &[f64], w: &Window, m: usize, seed: u64, out: &mut Vec<f64>) -> Option<usize> {
    let mut tests: Vec<f64> = Vec::new();
    tests.try_reserve_exact(m * 2).ok()?;
    let got = sample_inside(w, m, seed, &mut tests);
    let u = to_units(lonlat);
    for t in 0..got {
        let tv = unit(tests[t * 2], tests[t * 2 + 1]);
        let mut best = f64::INFINITY;
        for &pv in &u {
            let d = dist_km(tv, pv);
            if d < best {
                best = d;
            }
        }
        out.push(best);
    }
    Some(got)
}

/// The envelope by simulation: `sims` uniform patterns of n points, K of each, and per radius [lo, hi, mean]; None
/// when the points cannot be allocated, as Zig's alloc fails.
pub fn k_envelope(w: &Window, n: usize, area_km2: f64, radii: &[f64], sims: usize, seed: u64, out: &mut [f64]) -> Option<()> {
    let mut pts: Vec<f64> = Vec::new();
    pts.try_reserve_exact(n * 2).ok()?;
    let mut k = vec![0.0f64; radii.len()];
    for r in 0..radii.len() {
        out[r * 3] = f64::INFINITY;
        out[r * 3 + 1] = f64::NEG_INFINITY;
        out[r * 3 + 2] = 0.0;
    }
    let mut done: usize = 0;
    for s in 0..sims {
        pts.clear();
        let got = sample_inside(w, n, nth_seed(seed, s, 1), &mut pts);
        if got < 2 {
            continue;
        }
        ripley_k(&pts[..got * 2], area_km2, radii, &mut k);
        done += 1;
        for r in 0..radii.len() {
            if k[r] < out[r * 3] {
                out[r * 3] = k[r];
            }
            if k[r] > out[r * 3 + 1] {
                out[r * 3 + 1] = k[r];
            }
            out[r * 3 + 2] += k[r];
        }
    }
    if done > 0 {
        let df = ff(done);
        for r in 0..radii.len() {
            out[r * 3 + 2] /= df;
        }
    }
    Some(())
}

/// the mean centre: the normalised sum of the unit vectors
pub fn mean_centre(lonlat: &[f64]) -> [f64; 2] {
    let mut s = V3 { x: 0.0, y: 0.0, z: 0.0 };
    let n = lonlat.len() / 2;
    for i in 0..n {
        let v = unit(lonlat[i * 2], lonlat[i * 2 + 1]);
        s.x += v.x;
        s.y += v.y;
        s.z += v.z;
    }
    to_lon_lat(s)
}

/// the spatial median, by Weiszfeld's iteration on the sphere from the mean centre
pub fn spatial_median(lonlat: &[f64]) -> [f64; 2] {
    let u = to_units(lonlat);
    if u.is_empty() {
        return [0.0, 0.0];
    }
    let mc = mean_centre(lonlat);
    let mut c = unit(mc[0], mc[1]);
    for _ in 0..200 {
        let mut s = V3 { x: 0.0, y: 0.0, z: 0.0 };
        let mut wsum: f64 = 0.0;
        for &p in &u {
            let d = dist_km(c, p);
            if d < 1e-6 {
                continue;
            }
            let wgt = 1.0 / d;
            s.x += p.x * wgt;
            s.y += p.y * wgt;
            s.z += p.z * wgt;
            wsum += wgt;
        }
        if wsum == 0.0 {
            break;
        }
        let nrm = (s.x * s.x + s.y * s.y + s.z * s.z).sqrt();
        if nrm < 1e-300 {
            break;
        }
        let next = V3 { x: s.x / nrm, y: s.y / nrm, z: s.z / nrm };
        let moved = dist_km(c, next);
        c = next;
        if moved < 1e-7 {
            break;
        }
    }
    to_lon_lat(c)
}

pub struct Ellipse {
    pub lon: f64,
    pub lat: f64,
    pub sd_km: f64,
    pub major_km: f64,
    pub minor_km: f64,
    pub bearing_deg: f64,
}

/// The standard deviational ellipse, in a tangent plane about the mean centre.
pub fn ellipse(lonlat: &[f64]) -> Ellipse {
    let n = lonlat.len() / 2;
    let c = mean_centre(lonlat);
    if n < 2 {
        return Ellipse { lon: c[0], lat: c[1], sd_km: 0.0, major_km: 0.0, minor_km: 0.0, bearing_deg: 0.0 };
    }
    let cosl = (c[1] * DEG).zcos();
    let mut sxx: f64 = 0.0;
    let mut syy: f64 = 0.0;
    let mut sxy: f64 = 0.0;
    for i in 0..n {
        let mut dl = lonlat[i * 2] - c[0];
        if dl > 180.0 {
            dl -= 360.0;
        }
        if dl < -180.0 {
            dl += 360.0;
        }
        let x = dl * DEG * cosl * EARTH_KM;
        let y = (lonlat[i * 2 + 1] - c[1]) * DEG * EARTH_KM;
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
    }
    let nf = ff(n);
    let a = sxx / nf;
    let b = sxy / nf;
    let d = syy / nf;
    let theta = 0.5 * (2.0 * b).zatan2(a - d);
    let half = (a + d) / 2.0;
    let rad = (((a - d) / 2.0) * ((a - d) / 2.0) + b * b).sqrt();
    let mut l1 = half + rad;
    let mut l2 = half - rad;
    if l1 < 0.0 {
        l1 = 0.0;
    }
    if l2 < 0.0 {
        l2 = 0.0;
    }
    let mut bearing = 90.0 - theta / DEG;
    while bearing < 0.0 {
        bearing += 180.0;
    }
    while bearing >= 180.0 {
        bearing -= 180.0;
    }
    Ellipse {
        lon: c[0],
        lat: c[1],
        sd_km: (a + d).sqrt(),
        major_km: (2.0 * l1).sqrt(),
        minor_km: (2.0 * l2).sqrt(),
        bearing_deg: bearing,
    }
}

/// the ellipse as a ring of `points` lon/lat points; out holds points * 2
pub fn ellipse_ring(lon: f64, lat: f64, major_km: f64, minor_km: f64, bearing_deg: f64, points: usize, out: &mut [f64]) {
    let theta = (90.0 - bearing_deg) * DEG;
    let ct = theta.zcos();
    let st = theta.zsin();
    let cosl = (lat * DEG).zcos();
    for i in 0..points {
        let t = 2.0 * PI * ff(i) / ff(points);
        let u = major_km * t.zcos();
        let v = minor_km * t.zsin();
        let x = u * ct - v * st;
        let y = u * st + v * ct;
        out[i * 2] = lon + (x / (EARTH_KM * cosl)) / DEG;
        out[i * 2 + 1] = lat + (y / EARTH_KM) / DEG;
    }
}

fn destination(lon: f64, lat: f64, bearing_deg: f64, km: f64) -> [f64; 2] {
    let f1 = lat * DEG;
    let l1 = lon * DEG;
    let br = bearing_deg * DEG;
    let ad = km / EARTH_KM;
    let f2 = (f1.zsin() * ad.zcos() + f1.zcos() * ad.zsin() * br.zcos()).zasin();
    let l2 = l1 + (br.zsin() * ad.zsin() * f1.zcos()).zatan2(ad.zcos() - f1.zsin() * f2.zsin());
    [l2 / DEG, f2 / DEG]
}

/// A Matern cluster process: `parents` in the window, `children` round each in a disk of radius_km, kept inside
/// the window; at most `cap` points, pushed onto out.
pub fn matern_cluster(
    w: &Window,
    parents: usize,
    children: usize,
    radius_km: f64,
    seed: u64,
    cap: usize,
    out: &mut Vec<f64>,
) -> usize {
    let mut prng = Prng::init(seed ^ 0xA5A5_A5A5);
    let mut placed: usize = 0;
    let mut pbuf: Vec<f64> = Vec::with_capacity(2);
    for k in 0..parents {
        pbuf.clear();
        let got = sample_inside(w, 1, nth_seed(seed, k, 7), &mut pbuf);
        if got == 0 {
            continue;
        }
        for _ in 0..children {
            if placed >= cap {
                return placed;
            }
            let r = radius_km * prng.float().sqrt();
            let b = 360.0 * prng.float();
            let q = destination(pbuf[0], pbuf[1], b, r);
            if !w.contains(q[0], q[1]) {
                continue;
            }
            out.push(q[0]);
            out.push(q[1]);
            placed += 1;
        }
    }
    placed
}

/// A hard-core process by simple sequential inhibition; stops at n, at twenty thousand refusals in a row, or when
/// the try budget is spent. None when the list of kept points cannot be allocated, as Zig's alloc fails.
pub fn hard_core(w: &Window, n: usize, min_km: f64, seed: u64, out: &mut Vec<f64>) -> Option<usize> {
    let mut prng = Prng::init(seed ^ 0x5A5A_5A5A);
    let mut kept: Vec<V3> = Vec::new();
    kept.try_reserve_exact(n).ok()?;
    let lon0 = w.bbox[0];
    let lon1 = w.bbox[2];
    let s0 = (w.bbox[1] * DEG).zsin();
    let s1 = (w.bbox[3] * DEG).zsin();
    let mut placed: usize = 0;
    let mut tries: usize = 0;
    let mut refused: usize = 0;
    let cap: usize = n * 2000 + 4000;
    while placed < n && tries < cap {
        let lon = lon0 + (lon1 - lon0) * prng.float();
        let lat = (s0 + (s1 - s0) * prng.float()).zasin() / DEG;
        tries += 1;
        if !w.contains(lon, lat) {
            continue;
        }
        let v = unit(lon, lat);
        let ok = !kept.iter().any(|&k| dist_km(v, k) < min_km);
        if !ok {
            refused += 1;
            if refused > 20000 {
                break;
            }
            continue;
        }
        refused = 0;
        kept.push(v);
        out.push(lon);
        out.push(lat);
        placed += 1;
    }
    Some(placed)
}
