//! POINT PROCESSES AS THINGS (GE7d), ported from engine/src/geo_process.zig: seven processes (Poisson, binomial,
//! inhomogeneous by thinning, Matern cluster, Thomas, Matern II by deletion, SSI), Knuth's Poisson count split above
//! a rate of 500, Box-Muller normals, independent thinning, the expected count, the envelope of K, L or G, and where
//! an observed pattern escapes it. The draws are Zig's own DefaultPrng, so a seed answers the Zig's points.
//!
//! Every generator writes at most `cap` points onto a list it is given, where the Zig writes into a buffer of `cap`
//! points: the same points, without a buffer allocated before it is known how many there are.

use crate::geo_field::Grid;
use crate::geo_stats::{self, Window, nth_seed};
use crate::zig::{Prng, ff, usize_from};
use std::f64::consts::PI;
use stz_zmath::ZigMath;

const DEG: f64 = PI / 180.0;
const EARTH_KM: f64 = 6371.0088;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Poisson,
    Binomial,
    Inhomogeneous,
    MaternCluster,
    Thomas,
    MaternII,
    Ssi,
}

impl Kind {
    pub fn at(i: usize) -> Option<Kind> {
        match i {
            0 => Some(Kind::Poisson),
            1 => Some(Kind::Binomial),
            2 => Some(Kind::Inhomogeneous),
            3 => Some(Kind::MaternCluster),
            4 => Some(Kind::Thomas),
            5 => Some(Kind::MaternII),
            6 => Some(Kind::Ssi),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Poisson => "Poisson",
            Kind::Binomial => "Binomial",
            Kind::Inhomogeneous => "Inhomogeneous",
            Kind::MaternCluster => "MaternCluster",
            Kind::Thomas => "Thomas",
            Kind::MaternII => "MaternII",
            Kind::Ssi => "SSI",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Process {
    pub kind: Kind,
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

fn knuth(rnd: &mut Prng, lambda: f64) -> usize {
    let limit = (-lambda).zexp();
    let mut k: usize = 0;
    let mut p: f64 = 1.0;
    loop {
        p *= rnd.float();
        if p <= limit {
            return k;
        }
        k += 1;
        if k > 1_000_000 {
            return k;
        }
    }
}

/// A Poisson count for any rate, by Knuth's method split into rates of 500.
pub fn poisson_count(rnd: &mut Prng, lambda: f64) -> usize {
    if lambda <= 0.0 {
        return 0;
    }
    let mut left = lambda;
    let mut total: usize = 0;
    while left > 500.0 {
        total += knuth(rnd, 500.0);
        left -= 500.0;
    }
    total + knuth(rnd, left)
}

fn normal(rnd: &mut Prng) -> f64 {
    let mut ua = rnd.float();
    if ua < 1e-300 {
        ua = 1e-300;
    }
    let ub = rnd.float();
    (-2.0 * ua.zln()).sqrt() * (2.0 * PI * ub).zcos()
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

fn box_point(w: &Window, rnd: &mut Prng) -> [f64; 2] {
    let s0 = (w.bbox[1] * DEG).zsin();
    let s1 = (w.bbox[3] * DEG).zsin();
    let lon = w.bbox[0] + (w.bbox[2] - w.bbox[0]) * rnd.float();
    let lat = (s0 + (s1 - s0) * rnd.float()).zasin() / DEG;
    [lon, lat]
}

pub fn poisson(w: &Window, intensity_per_km2: f64, area_km2: f64, seed: u64, cap: usize, out: &mut Vec<f64>) -> usize {
    let mut rnd = Prng::init(seed);
    let n = poisson_count(&mut rnd, intensity_per_km2 * area_km2);
    place_uniform(w, n, &mut rnd, cap, out)
}

pub fn binomial(w: &Window, n: usize, seed: u64, cap: usize, out: &mut Vec<f64>) -> usize {
    let mut rnd = Prng::init(seed);
    place_uniform(w, n, &mut rnd, cap, out)
}

fn place_uniform(w: &Window, n: usize, rnd: &mut Prng, cap: usize, out: &mut Vec<f64>) -> usize {
    let mut placed: usize = 0;
    let mut tries: usize = 0;
    let budget: usize = n * 400 + 4000;
    while placed < n && placed < cap && tries < budget {
        let q = box_point(w, rnd);
        tries += 1;
        if !w.contains(q[0], q[1]) {
            continue;
        }
        out.push(q[0]);
        out.push(q[1]);
        placed += 1;
    }
    placed
}

pub fn inhomogeneous(
    w: &Window,
    g: &Grid,
    lambda: &[f64],
    area_km2: f64,
    seed: u64,
    cap: usize,
    out: &mut Vec<f64>,
) -> usize {
    let mut rnd = Prng::init(seed);
    let mut lmax: f64 = 0.0;
    for &v in lambda {
        if !v.is_nan() && v > lmax {
            lmax = v;
        }
    }
    if lmax <= 0.0 {
        return 0;
    }
    let n = poisson_count(&mut rnd, lmax * area_km2);
    let mut placed: usize = 0;
    let mut made: usize = 0;
    let mut tries: usize = 0;
    let budget: usize = n * 400 + 4000;
    while made < n && placed < cap && tries < budget {
        let q = box_point(w, &mut rnd);
        tries += 1;
        if !w.contains(q[0], q[1]) {
            continue;
        }
        made += 1;
        let lam = bilinear(g, lambda, q[0], q[1]);
        if lam.is_nan() || lam <= 0.0 {
            continue;
        }
        if rnd.float() * lmax > lam {
            continue;
        }
        out.push(q[0]);
        out.push(q[1]);
        placed += 1;
    }
    placed
}

fn bilinear(g: &Grid, v: &[f64], lon: f64, lat: f64) -> f64 {
    if g.nx == 0 || g.ny == 0 || g.dlon == 0.0 || g.dlat == 0.0 {
        return f64::NAN;
    }
    let fx = (lon - g.lon0) / g.dlon;
    let fy = (lat - g.lat0) / g.dlat;
    if fx < 0.0 || fy < 0.0 {
        return f64::NAN;
    }
    let ix = usize_from(fx.floor());
    let jy = usize_from(fy.floor());
    if ix + 1 >= g.nx || jy + 1 >= g.ny {
        return f64::NAN;
    }
    let tx = fx - fx.floor();
    let ty = fy - fy.floor();
    let a = v[jy * g.nx + ix];
    let b = v[jy * g.nx + ix + 1];
    let c = v[(jy + 1) * g.nx + ix];
    let d = v[(jy + 1) * g.nx + ix + 1];
    if a.is_nan() || b.is_nan() || c.is_nan() || d.is_nan() {
        return f64::NAN;
    }
    a * (1.0 - tx) * (1.0 - ty) + b * tx * (1.0 - ty) + c * (1.0 - tx) * ty + d * tx * ty
}

#[allow(clippy::too_many_arguments)]
pub fn matern_cluster(
    w: &Window,
    parent_per_km2: f64,
    mean_children: f64,
    radius_km: f64,
    box_area_km2: f64,
    seed: u64,
    cap: usize,
    out: &mut Vec<f64>,
) -> usize {
    let mut rnd = Prng::init(seed ^ 0xA5A5_A5A5);
    let np = poisson_count(&mut rnd, parent_per_km2 * box_area_km2);
    let mut placed: usize = 0;
    for _ in 0..np {
        let p = box_point(w, &mut rnd);
        let nc = poisson_count(&mut rnd, mean_children);
        for _ in 0..nc {
            if placed >= cap {
                return placed;
            }
            let r = radius_km * rnd.float().sqrt();
            let b = 360.0 * rnd.float();
            let q = destination(p[0], p[1], b, r);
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

#[allow(clippy::too_many_arguments)]
pub fn thomas(
    w: &Window,
    parent_per_km2: f64,
    mean_children: f64,
    sigma_km: f64,
    box_area_km2: f64,
    seed: u64,
    cap: usize,
    out: &mut Vec<f64>,
) -> usize {
    let mut rnd = Prng::init(seed ^ 0x7C0F_FEE7);
    let np = poisson_count(&mut rnd, parent_per_km2 * box_area_km2);
    let mut placed: usize = 0;
    for _ in 0..np {
        let p = box_point(w, &mut rnd);
        let nc = poisson_count(&mut rnd, mean_children);
        for _ in 0..nc {
            if placed >= cap {
                return placed;
            }
            let dx = sigma_km * normal(&mut rnd);
            let dy = sigma_km * normal(&mut rnd);
            let r = (dx * dx + dy * dy).sqrt();
            let b = dx.zatan2(dy) / DEG;
            let q = destination(p[0], p[1], b, r);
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

/// Matern II: inhibition by deletion, the survival scan gridded. None when the proposal cannot be allocated, as
/// Zig's alloc fails.
#[allow(clippy::too_many_arguments)]
pub fn matern_ii(
    w: &Window,
    intensity_per_km2: f64,
    min_km: f64,
    area_km2: f64,
    seed: u64,
    cap: usize,
    out: &mut Vec<f64>,
) -> Option<usize> {
    let mut rnd = Prng::init(seed ^ 0x2222_AAAA);
    let n = poisson_count(&mut rnd, intensity_per_km2 * area_km2);
    if n == 0 {
        return Some(0);
    }
    let mut prop: Vec<f64> = Vec::new();
    prop.try_reserve_exact(n * 2).ok()?;
    let got = place_uniform(w, n, &mut rnd, n, &mut prop);
    if got == 0 {
        return Some(0);
    }
    let age: Vec<f64> = (0..got).map(|_| rnd.float()).collect();
    let lat_mid = (w.bbox[1] + w.bbox[3]) / 2.0;
    let km_per_deg_lat = EARTH_KM * DEG;
    let cos_lat = 0.01f64.max((lat_mid * DEG).zcos());
    let cell_lat = min_km / km_per_deg_lat;
    let cell_lon = min_km / (km_per_deg_lat * cos_lat);
    let nx = 1usize.max(2048usize.min(usize_from(((w.bbox[2] - w.bbox[0]) / 1e-12f64.max(cell_lon)).ceil() + 1.0)));
    let ny = 1usize.max(2048usize.min(usize_from(((w.bbox[3] - w.bbox[1]) / 1e-12f64.max(cell_lat)).ceil() + 1.0)));
    let ncell = nx * ny;
    let mut head = vec![0usize; ncell + 1];
    let mut cell_of = vec![0usize; got];
    for i in 0..got {
        let cx = (nx - 1).min(usize_from(0.0f64.max((prop[i * 2] - w.bbox[0]) / 1e-12f64.max(cell_lon))));
        let cy = (ny - 1).min(usize_from(0.0f64.max((prop[i * 2 + 1] - w.bbox[1]) / 1e-12f64.max(cell_lat))));
        cell_of[i] = cy * nx + cx;
        head[cell_of[i] + 1] += 1;
    }
    for c in 1..ncell + 1 {
        head[c] += head[c - 1];
    }
    let mut bucket = vec![0usize; got];
    let mut fill = vec![0usize; ncell];
    for i in 0..got {
        let c = cell_of[i];
        bucket[head[c] + fill[c]] = i;
        fill[c] += 1;
    }
    let to_i64 = |n: usize| i64::try_from(n).expect("@intCast: a cell index fits an i64");
    let mut placed: usize = 0;
    for i in 0..got {
        if placed >= cap {
            break;
        }
        let cx = cell_of[i] % nx;
        let cy = cell_of[i] / nx;
        let mut survives = true;
        'outer: for dy in -1i64..=1 {
            let yy = to_i64(cy) + dy;
            if yy < 0 || yy >= to_i64(ny) {
                continue;
            }
            for dx in -1i64..=1 {
                let xx = to_i64(cx) + dx;
                if xx < 0 || xx >= to_i64(nx) {
                    continue;
                }
                let c = usize::try_from(yy * to_i64(nx) + xx).expect("@intCast: a cell is not negative");
                for &j in &bucket[head[c]..head[c + 1]] {
                    if i == j {
                        continue;
                    }
                    if age[j] >= age[i] {
                        continue;
                    }
                    let d = geo_stats::distance_km(prop[i * 2], prop[i * 2 + 1], prop[j * 2], prop[j * 2 + 1]);
                    if d < min_km {
                        survives = false;
                        break 'outer;
                    }
                }
            }
        }
        if !survives {
            continue;
        }
        out.push(prop[i * 2]);
        out.push(prop[i * 2 + 1]);
        placed += 1;
    }
    Some(placed)
}

/// SSI: GE7a's hard core, at most `cap` points kept.
pub fn ssi(w: &Window, n: usize, min_km: f64, seed: u64, cap: usize, out: &mut Vec<f64>) -> Option<usize> {
    // Zig writes the hard core into a buffer of `cap` points: a hard core that places more than cap writes past
    // it, which ReleaseSafe stops; here it is the same stop, refused
    let got = geo_stats::hard_core(w, n, min_km, seed, out)?;
    assert!(got <= cap, "index out of bounds: the hard core placed {got} points in a buffer of {cap}");
    Some(got)
}

/// Independent thinning: keep each point with probability p; at most `cap` points.
pub fn thin(points: &[f64], p: f64, seed: u64, cap: usize, out: &mut Vec<f64>) -> usize {
    let mut rnd = Prng::init(seed ^ 0x7417);
    let n = points.len() / 2;
    let mut placed: usize = 0;
    for i in 0..n {
        if placed >= cap {
            break;
        }
        if rnd.float() > p {
            continue;
        }
        out.push(points[i * 2]);
        out.push(points[i * 2 + 1]);
        placed += 1;
    }
    placed
}

/// Generate from a declared process; None when an allocation fails as Zig's would.
#[allow(clippy::too_many_arguments)]
pub fn generate(
    w: &Window,
    pr: Process,
    g: &Grid,
    lambda: &[f64],
    area_km2: f64,
    box_area_km2: f64,
    seed: u64,
    cap: usize,
    out: &mut Vec<f64>,
) -> Option<usize> {
    Some(match pr.kind {
        Kind::Poisson => poisson(w, pr.a, area_km2, seed, cap, out),
        Kind::Binomial => binomial(w, usize_from(0.0f64.max(pr.a)), seed, cap, out),
        Kind::Inhomogeneous => inhomogeneous(w, g, lambda, area_km2, seed, cap, out),
        Kind::MaternCluster => matern_cluster(w, pr.a, pr.b, pr.c, box_area_km2, seed, cap, out),
        Kind::Thomas => thomas(w, pr.a, pr.b, pr.c, box_area_km2, seed, cap, out),
        Kind::MaternII => matern_ii(w, pr.a, pr.c, area_km2, seed, cap, out)?,
        Kind::Ssi => ssi(w, usize_from(0.0f64.max(pr.a)), pr.c, seed, cap, out)?,
    })
}

/// How many points a process produces on average.
pub fn expected_count(pr: Process, lambda: &[f64], area_km2: f64, box_area_km2: f64) -> f64 {
    match pr.kind {
        Kind::Poisson => pr.a * area_km2,
        Kind::Inhomogeneous => mean_of(lambda) * area_km2,
        Kind::MaternII => matern_ii_intensity(pr.a, pr.c) * area_km2,
        Kind::Binomial | Kind::Ssi => pr.a,
        Kind::MaternCluster | Kind::Thomas => pr.a * box_area_km2 * pr.b * (area_km2 / box_area_km2),
    }
}

fn mean_of(v: &[f64]) -> f64 {
    let mut sum: f64 = 0.0;
    let mut n: usize = 0;
    for &x in v {
        if x.is_nan() {
            continue;
        }
        sum += x;
        n += 1;
    }
    if n == 0 {
        return 0.0;
    }
    sum / ff(n)
}

/// The ceiling of Matern II, per km2.
pub fn matern_ii_intensity(proposal: f64, r_km: f64) -> f64 {
    if r_km <= 0.0 {
        return proposal;
    }
    let t = proposal * PI * r_km * r_km;
    if t <= 0.0 {
        return 0.0;
    }
    (1.0 - (-t).zexp()) / (PI * r_km * r_km)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    K,
    L,
    G,
}

/// The envelope of any declared process: per radius [lo, hi, mean] over `sims` patterns. Answers how many patterns
/// counted; None when an allocation fails as Zig's would.
#[allow(clippy::too_many_arguments)]
pub fn envelope(
    w: &Window,
    pr: Process,
    g: &Grid,
    lambda: &[f64],
    area_km2: f64,
    box_area_km2: f64,
    radii: &[f64],
    sims: usize,
    seed: u64,
    stat: Stat,
    out: &mut [f64],
) -> Option<usize> {
    let room = usize_from(64.0f64.max(expected_count(pr, lambda, area_km2, box_area_km2) * 6.0 + 256.0));
    let mut pts: Vec<f64> = Vec::new();
    pts.try_reserve_exact(room * 2).ok()?;
    let mut v = vec![0.0f64; radii.len()];
    for r in 0..radii.len() {
        out[r * 3] = f64::INFINITY;
        out[r * 3 + 1] = f64::NEG_INFINITY;
        out[r * 3 + 2] = 0.0;
    }
    let mut done: usize = 0;
    for s in 0..sims {
        pts.clear();
        let got = generate(w, pr, g, lambda, area_km2, box_area_km2, nth_seed(seed, s, 1), room, &mut pts)?;
        if got < 2 {
            continue;
        }
        let sample = &pts[..got * 2];
        match stat {
            Stat::K => geo_stats::ripley_k(sample, area_km2, radii, &mut v),
            Stat::L => {
                geo_stats::ripley_k(sample, area_km2, radii, &mut v);
                for r in 0..radii.len() {
                    v[r] = (v[r] / PI).sqrt() - radii[r];
                }
            }
            Stat::G => {
                let mut nn = vec![0.0f64; got];
                geo_stats::nearest_neighbour_km(sample, &mut nn);
                geo_stats::cdf_at(&nn, radii, &mut v);
            }
        }
        done += 1;
        for r in 0..radii.len() {
            if v[r] < out[r * 3] {
                out[r * 3] = v[r];
            }
            if v[r] > out[r * 3 + 1] {
                out[r * 3 + 1] = v[r];
            }
            out[r * 3 + 2] += v[r];
        }
    }
    if done > 0 {
        let df = ff(done);
        for r in 0..radii.len() {
            out[r * 3 + 2] /= df;
        }
    } else {
        for r in 0..radii.len() {
            out[r * 3] = 0.0;
            out[r * 3 + 1] = 0.0;
        }
    }
    Some(done)
}

/// Per radius: -1 below the band, 0 inside, +1 above.
pub fn escapes(observed: &[f64], env: &[f64], out: &mut [f64]) {
    for r in 0..observed.len() {
        out[r] = if observed[r] < env[r * 3] {
            -1.0
        } else if observed[r] > env[r * 3 + 1] {
            1.0
        } else {
            0.0
        };
    }
}
