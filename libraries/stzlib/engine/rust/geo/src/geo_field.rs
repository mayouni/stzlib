//! A FIELD: A QUANTITY THAT HAS A VALUE EVERYWHERE (GE7b), ported from engine/src/geo_field.zig: the node-centred
//! lon/lat grid (row 0 south), the window mask, kernel density with Diggle's edge correction, field statistics,
//! bilinear sampling over the known neighbours, the raster resampled through a projection with an antialiased clip,
//! marching squares, and the ESRI ASCII grid reader. The same arithmetic in the same order.

use crate::geo_projection::{self, Pieces, Projection};
use crate::geo_stats::{self, Window};
use crate::zig::{ff, ffi, i64_from, parse_float, parse_usize, usize_from};
use std::cmp::Ordering;
use std::f64::consts::PI;
use stz_zmath::ZigMath;

const DEG: f64 = PI / 180.0;
const EARTH_KM: f64 = 6371.0088;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kernel {
    Quartic,
    Gaussian,
}

/// A regular lon/lat lattice; values row-major, row 0 south.
#[derive(Clone, Copy)]
pub struct Grid {
    pub lon0: f64,
    pub lat0: f64,
    pub dlon: f64,
    pub dlat: f64,
    pub nx: usize,
    pub ny: usize,
}

impl Grid {
    pub fn count(&self) -> usize {
        self.nx * self.ny
    }

    pub fn lon_at(&self, i: usize) -> f64 {
        self.lon0 + ff(i) * self.dlon
    }

    pub fn lat_at(&self, j: usize) -> f64 {
        self.lat0 + ff(j) * self.dlat
    }

    pub fn cell_area_km2(&self, j: usize) -> f64 {
        let lat = self.lat_at(j);
        EARTH_KM * EARTH_KM * (self.dlon * DEG) * (self.dlat * DEG) * (lat * DEG).zcos()
    }
}

/// A grid that covers this ground with roughly square cells of `cell_km`.
pub fn grid_over(bbox: [f64; 4], cell_km: f64) -> Grid {
    let lat_mid = (bbox[1] + bbox[3]) / 2.0;
    let dlat = (cell_km / EARTH_KM) / DEG;
    let mut c = (lat_mid * DEG).zcos();
    if c < 0.05 {
        c = 0.05;
    }
    let dlon = dlat / c;
    let mut nx = usize_from(((bbox[2] - bbox[0]) / dlon).floor() + 1.0);
    let mut ny = usize_from(((bbox[3] - bbox[1]) / dlat).floor() + 1.0);
    if nx < 2 {
        nx = 2;
    }
    if ny < 2 {
        ny = 2;
    }
    Grid { lon0: bbox[0], lat0: bbox[1], dlon, dlat, nx, ny }
}

/// which nodes stand on the window
pub fn mask_inside(g: &Grid, w: &Window, out: &mut [bool]) {
    for j in 0..g.ny {
        let lat = g.lat_at(j);
        for i in 0..g.nx {
            out[j * g.nx + i] = w.contains(g.lon_at(i), lat);
        }
    }
}

fn kernel_at(k: Kernel, u: f64) -> f64 {
    match k {
        Kernel::Quartic => {
            if u >= 1.0 {
                0.0
            } else {
                (3.0 / PI) * (1.0 - u * u) * (1.0 - u * u)
            }
        }
        Kernel::Gaussian => {
            if u >= 4.0 {
                0.0
            } else {
                (1.0 / (2.0 * PI)) * (-0.5 * u * u).zexp()
            }
        }
    }
}

fn kernel_reach(k: Kernel) -> f64 {
    match k {
        Kernel::Quartic => 1.0,
        Kernel::Gaussian => 4.0,
    }
}

fn to_i64(n: usize) -> i64 {
    // Zig's @intCast(usize -> i64): stops the host past i64's range
    i64::try_from(n).expect("@intCast: the size fits an i64")
}

fn to_usize(n: i64) -> usize {
    // Zig's @intCast(i64 -> usize), after a test that n is not negative
    usize::try_from(n).expect("@intCast: the index is not negative")
}

/// The smoothed intensity of a point pattern, in points per km2; out holds one value per node.
#[allow(clippy::too_many_arguments)]
pub fn kernel_density(
    lonlat: &[f64],
    g: &Grid,
    bandwidth_km: f64,
    kind: Kernel,
    mask: Option<&[bool]>,
    edge_correct: bool,
    out: &mut [f64],
) {
    for o in out.iter_mut() {
        *o = 0.0;
    }
    if bandwidth_km <= 0.0 {
        return;
    }
    let reach_km = bandwidth_km * kernel_reach(kind);
    let inv_h2 = 1.0 / (bandwidth_km * bandwidth_km);
    let n = lonlat.len() / 2;
    let dlat_km = g.dlat * DEG * EARTH_KM;
    let jr = usize_from((reach_km / dlat_km).ceil() + 1.0);
    let ny_i = to_i64(g.ny);
    let nx_i = to_i64(g.nx);

    for p in 0..n {
        let plon = lonlat[p * 2];
        let plat = lonlat[p * 2 + 1];
        let jc_f = (plat - g.lat0) / g.dlat;
        if jc_f < -ff(jr) || jc_f > ff(g.ny + jr) {
            continue;
        }
        let jc = i64_from(jc_f.round());
        let jr_i = to_i64(jr);
        let mut j = jc - jr_i;
        while j <= jc + jr_i {
            if j < 0 || j >= ny_i {
                j += 1;
                continue;
            }
            let ju = to_usize(j);
            let lat = g.lat_at(ju);
            let mut c = (lat * DEG).zcos();
            if c < 0.01 {
                c = 0.01;
            }
            let dlon_km = g.dlon * DEG * EARTH_KM * c;
            let ir = usize_from((reach_km / dlon_km).ceil() + 1.0);
            let ic = i64_from(((plon - g.lon0) / g.dlon).round());
            let ir_i = to_i64(ir);
            let mut i = ic - ir_i;
            while i <= ic + ir_i {
                if i < 0 || i >= nx_i {
                    i += 1;
                    continue;
                }
                let iu = to_usize(i);
                let d = geo_stats::distance_km(g.lon_at(iu), lat, plon, plat);
                if d > reach_km {
                    i += 1;
                    continue;
                }
                out[ju * g.nx + iu] += inv_h2 * kernel_at(kind, d / bandwidth_km);
                i += 1;
            }
            j += 1;
        }
    }

    let Some(m) = mask else {
        return;
    };

    if edge_correct {
        let mut corr = vec![0.0f64; g.count()];
        for j in 0..g.ny {
            let lat = g.lat_at(j);
            let mut c = (lat * DEG).zcos();
            if c < 0.01 {
                c = 0.01;
            }
            let dlon_km = g.dlon * DEG * EARTH_KM * c;
            let ir = usize_from((reach_km / dlon_km).ceil() + 1.0);
            for i in 0..g.nx {
                if !m[j * g.nx + i] {
                    continue;
                }
                let lon = g.lon_at(i);
                let mut acc: f64 = 0.0;
                let mut jj = to_i64(j) - to_i64(jr);
                while jj <= to_i64(j) + to_i64(jr) {
                    if jj < 0 || jj >= ny_i {
                        jj += 1;
                        continue;
                    }
                    let jv = to_usize(jj);
                    let lat2 = g.lat_at(jv);
                    let area = g.cell_area_km2(jv);
                    let mut ii = to_i64(i) - to_i64(ir);
                    while ii <= to_i64(i) + to_i64(ir) {
                        if ii < 0 || ii >= nx_i {
                            ii += 1;
                            continue;
                        }
                        let iv = to_usize(ii);
                        if !m[jv * g.nx + iv] {
                            ii += 1;
                            continue;
                        }
                        let dd = geo_stats::distance_km(lon, lat, g.lon_at(iv), lat2);
                        if dd > reach_km {
                            ii += 1;
                            continue;
                        }
                        acc += inv_h2 * kernel_at(kind, dd / bandwidth_km) * area;
                        ii += 1;
                    }
                    jj += 1;
                }
                corr[j * g.nx + i] = acc;
            }
        }
        for k in 0..g.count() {
            if !m[k] {
                continue;
            }
            if corr[k] > 0.02 {
                out[k] /= corr[k];
            }
        }
    }

    for k in 0..g.count() {
        if !m[k] {
            out[k] = f64::NAN;
        }
    }
}

pub struct Stats {
    pub min: f64,
    pub max: f64,
    pub known: usize,
    pub unknown: usize,
}

pub fn stats(values: &[f64]) -> Stats {
    let mut s = Stats { min: f64::INFINITY, max: f64::NEG_INFINITY, known: 0, unknown: 0 };
    for &v in values {
        if v.is_nan() {
            s.unknown += 1;
            continue;
        }
        s.known += 1;
        if v < s.min {
            s.min = v;
        }
        if v > s.max {
            s.max = v;
        }
    }
    if s.known == 0 {
        s.min = 0.0;
        s.max = 0.0;
    }
    s
}

/// Bilinear over the neighbours that are known; off the grid, or with nothing known nearby, NaN.
pub fn sample_at(values: &[f64], g: &Grid, lon: f64, lat: f64) -> f64 {
    let fx = (lon - g.lon0) / g.dlon;
    let fy = (lat - g.lat0) / g.dlat;
    if fx < 0.0 || fy < 0.0 {
        return f64::NAN;
    }
    if fx > ff(g.nx - 1) || fy > ff(g.ny - 1) {
        return f64::NAN;
    }
    let mut ci = i64_from(fx.floor());
    let mut cj = i64_from(fy.floor());
    if ci < 0 {
        ci = 0;
    }
    if cj < 0 {
        cj = 0;
    }
    if ci > to_i64(g.nx) - 2 {
        ci = to_i64(g.nx) - 2;
    }
    if cj > to_i64(g.ny) - 2 {
        cj = to_i64(g.ny) - 2;
    }
    let iu = to_usize(ci);
    let ju = to_usize(cj);
    let tx = fx - ff(iu);
    let ty = fy - ff(ju);
    let corners = [
        values[ju * g.nx + iu],
        values[ju * g.nx + iu + 1],
        values[(ju + 1) * g.nx + iu],
        values[(ju + 1) * g.nx + iu + 1],
    ];
    let weights = [(1.0 - tx) * (1.0 - ty), tx * (1.0 - ty), (1.0 - tx) * ty, tx * ty];
    let mut acc: f64 = 0.0;
    let mut wsum: f64 = 0.0;
    for (v, wgt) in corners.iter().zip(weights.iter()) {
        if v.is_nan() {
            continue;
        }
        acc += v * wgt;
        wsum += wgt;
    }
    if wsum > 1e-12 {
        return acc / wsum;
    }
    let mut acc2: f64 = 0.0;
    let mut w2: f64 = 0.0;
    let mut jj = to_i64(ju) - 1;
    while jj <= to_i64(ju) + 2 {
        if jj < 0 || jj >= to_i64(g.ny) {
            jj += 1;
            continue;
        }
        let mut ii = to_i64(iu) - 1;
        while ii <= to_i64(iu) + 2 {
            if ii < 0 || ii >= to_i64(g.nx) {
                ii += 1;
                continue;
            }
            let v = values[to_usize(jj) * g.nx + to_usize(ii)];
            if v.is_nan() {
                ii += 1;
                continue;
            }
            let dx = ffi(ii) - fx;
            let dy = ffi(jj) - fy;
            let wgt = 1.0 / (dx * dx + dy * dy + 0.25);
            acc2 += v * wgt;
            w2 += wgt;
            ii += 1;
        }
        jj += 1;
    }
    if w2 > 0.0 {
        return acc2 / w2;
    }
    f64::NAN
}

/// Which class a value falls in, 1-based, or 0 for none; the last edge is closed.
pub fn class_of(v: f64, edges: &[f64]) -> usize {
    if v.is_nan() || edges.len() < 2 {
        return 0;
    }
    if v < edges[0] {
        return 0;
    }
    for (k, &e) in edges.iter().enumerate().skip(1) {
        if v <= e {
            return k;
        }
    }
    0
}

/// Zig's std.sort.asc on doubles, which a stable sort keeps: two equal values (0 and -0) stay in their order.
fn asc(a: &f64, b: &f64) -> Ordering {
    if a.is_nan() || b.is_nan() {
        return a.is_nan().cmp(&b.is_nan());
    }
    if a < b {
        Ordering::Less
    } else if b < a {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// How much of each pixel the window covers, in [0, 1]: four sub-rows per pixel row, even-odd.
#[allow(clippy::too_many_arguments)]
pub fn polygon_coverage(
    rings: &[Vec<f64>],
    p: &Projection,
    x0: f64,
    y0: f64,
    w: usize,
    h: usize,
    out: &mut [f32],
) {
    for o in out.iter_mut() {
        *o = 0.0;
    }
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    for r in rings {
        starts.push(xs.len());
        let n = r.len() / 2;
        for k in 0..n {
            let Some(q) = geo_projection::forward(p, r[k * 2], r[k * 2 + 1]) else {
                continue;
            };
            xs.push(q[0]);
            ys.push(q[1]);
        }
    }
    starts.push(xs.len());
    if xs.len() < 3 {
        return;
    }
    const SS: usize = 4;
    let mut xcross: Vec<f64> = Vec::new();
    let xr = x0 + ff(w);
    for py in 0..h {
        for k in 0..SS {
            let y = y0 + ff(py) + (ff(k) + 0.5) / ff(SS);
            xcross.clear();
            for ri in 0..starts.len() - 1 {
                let a = starts[ri];
                let b = starts[ri + 1];
                if b - a < 3 {
                    continue;
                }
                for i in a..b {
                    let j = if i + 1 < b { i + 1 } else { a };
                    let ya = ys[i];
                    let yb = ys[j];
                    if (ya <= y) == (yb <= y) {
                        continue;
                    }
                    let xa = xs[i];
                    let xb = xs[j];
                    xcross.push(xa + (y - ya) * (xb - xa) / (yb - ya));
                }
            }
            if xcross.len() < 2 {
                continue;
            }
            xcross.sort_by(asc);
            let mut c = 0;
            while c + 1 < xcross.len() {
                let xa = xcross[c].max(x0);
                let xb = xcross[c + 1].min(xr);
                if xb <= xa {
                    c += 2;
                    continue;
                }
                let mut px = usize_from((xa - x0).floor());
                let pe = usize_from((xb - x0).floor());
                while px <= pe && px < w {
                    let pl = x0 + ff(px);
                    let l = xa.max(pl);
                    let rr = xb.min(pl + 1.0);
                    if rr > l {
                        // @floatCast: the nearest f32
                        out[py * w + px] += (rr - l) as f32;
                    }
                    px += 1;
                }
                c += 2;
            }
        }
    }
    let inv: f32 = 1.0 / 4.0;
    for v in out.iter_mut() {
        *v *= inv;
        if *v > 1.0 {
            *v = 1.0;
        }
    }
}

/// The field as a picture, resampled through the projection: an RGBA buffer of w x h.
#[allow(clippy::too_many_arguments)]
pub fn field_image(
    values: &[f64],
    g: &Grid,
    p: &Projection,
    x0: f64,
    y0: f64,
    w: usize,
    h: usize,
    edges: &[f64],
    palette: &[u8],
    alpha: u8,
    clip: &[Vec<f64>],
    out: &mut [u8],
) {
    for o in out.iter_mut() {
        *o = 0;
    }
    let classes = if edges.len() >= 2 { edges.len() - 1 } else { 0 };
    let cover: Option<Vec<f32>> = if clip.is_empty() {
        None
    } else {
        let mut c = vec![0.0f32; w * h];
        polygon_coverage(clip, p, x0, y0, w, h, &mut c);
        Some(c)
    };
    let af = f64::from(alpha);
    for py in 0..h {
        let y = y0 + ff(py) + 0.5;
        for px in 0..w {
            let mut cv: f64 = 1.0;
            if let Some(c) = &cover {
                cv = f64::from(c[py * w + px]);
                if cv <= 0.002 {
                    continue;
                }
            }
            let x = x0 + ff(px) + 0.5;
            let Some(gpos) = geo_projection::invert(p, x, y) else {
                continue;
            };
            let v = sample_at(values, g, gpos[0], gpos[1]);
            let cl = class_of(v, edges);
            if cl == 0 || cl > classes {
                continue;
            }
            let o = (py * w + px) * 4;
            out[o] = palette[(cl - 1) * 3];
            out[o + 1] = palette[(cl - 1) * 3 + 1];
            out[o + 2] = palette[(cl - 1) * 3 + 2];
            out[o + 3] = u8::try_from(usize_from((af * cv).round())).expect("@intFromFloat: an alpha fits a byte");
        }
    }
}

fn cross(va: f64, vb: f64, level: f64) -> f64 {
    let d = vb - va;
    if d.abs() < 1e-300 {
        return 0.5;
    }
    let t = (level - va) / d;
    if t < 0.0 {
        return 0.0;
    }
    if t > 1.0 {
        return 1.0;
    }
    t
}

/// The contour at one level, as joined lon/lat polylines (marching squares, the saddle by the centre value).
pub fn contour(values: &[f64], g: &Grid, level: f64, out: &mut Pieces) {
    if g.nx < 2 || g.ny < 2 {
        return;
    }
    let nh = (g.nx - 1) * g.ny;
    let nv = g.nx * (g.ny - 1);
    let total = nh + nv;
    let mut ex = vec![0.0f64; total];
    let mut ey = vec![0.0f64; total];
    let mut link = vec![-1i32; total * 2];
    let mut segs: Vec<[usize; 2]> = Vec::new();
    let hid = |i: usize, j: usize| j * (g.nx - 1) + i;
    let vid = |i: usize, j: usize| nh + j * g.nx + i;

    for j in 0..g.ny - 1 {
        for i in 0..g.nx - 1 {
            let v00 = values[j * g.nx + i];
            let v10 = values[j * g.nx + i + 1];
            let v01 = values[(j + 1) * g.nx + i];
            let v11 = values[(j + 1) * g.nx + i + 1];
            if v00.is_nan() || v10.is_nan() || v01.is_nan() || v11.is_nan() {
                continue;
            }
            let mut code: u8 = 0;
            if v00 >= level {
                code |= 1;
            }
            if v10 >= level {
                code |= 2;
            }
            if v11 >= level {
                code |= 4;
            }
            if v01 >= level {
                code |= 8;
            }
            if code == 0 || code == 15 {
                continue;
            }
            let fi = ff(i);
            let fj = ff(j);
            let e_b = hid(i, j);
            let e_t = hid(i, j + 1);
            let e_l = vid(i, j);
            let e_r = vid(i + 1, j);
            ex[e_b] = fi + cross(v00, v10, level);
            ey[e_b] = fj;
            ex[e_t] = fi + cross(v01, v11, level);
            ey[e_t] = fj + 1.0;
            ex[e_l] = fi;
            ey[e_l] = fj + cross(v00, v01, level);
            ex[e_r] = fi + 1.0;
            ey[e_r] = fj + cross(v10, v11, level);

            let mut pairs: [[usize; 2]; 2] = [[0, 0], [0, 0]];
            let np: usize = match code {
                1 | 14 => {
                    pairs[0] = [e_l, e_b];
                    1
                }
                2 | 13 => {
                    pairs[0] = [e_b, e_r];
                    1
                }
                3 | 12 => {
                    pairs[0] = [e_l, e_r];
                    1
                }
                4 | 11 => {
                    pairs[0] = [e_r, e_t];
                    1
                }
                6 | 9 => {
                    pairs[0] = [e_b, e_t];
                    1
                }
                7 | 8 => {
                    pairs[0] = [e_l, e_t];
                    1
                }
                5 | 10 => {
                    let centre = (v00 + v10 + v01 + v11) / 4.0;
                    let joined = (centre >= level) == (code == 5);
                    if joined {
                        pairs[0] = [e_l, e_t];
                        pairs[1] = [e_b, e_r];
                    } else {
                        pairs[0] = [e_l, e_b];
                        pairs[1] = [e_r, e_t];
                    }
                    2
                }
                _ => 0,
            };
            for pair in pairs.iter().take(np) {
                let idx = i32::try_from(segs.len()).expect("@intCast: the segment count fits an i32");
                segs.push(*pair);
                for &e in pair {
                    if link[e * 2] < 0 {
                        link[e * 2] = idx;
                    } else if link[e * 2 + 1] < 0 {
                        link[e * 2 + 1] = idx;
                    }
                }
            }
        }
    }
    if segs.is_empty() {
        return;
    }

    let mut used = vec![false; segs.len()];
    let other = |sg: [usize; 2], e: usize| if sg[0] == e { sg[1] } else { sg[0] };
    let next_seg = |lk: &[i32], e: usize, from: usize| -> Option<usize> {
        let a = lk[e * 2];
        let b = lk[e * 2 + 1];
        if a >= 0 && usize::try_from(a).ok() != Some(from) {
            return usize::try_from(a).ok();
        }
        if b >= 0 && usize::try_from(b).ok() != Some(from) {
            return usize::try_from(b).ok();
        }
        None
    };
    let mut chain: Vec<usize> = Vec::new();
    for pass in 0..2 {
        for s0 in 0..segs.len() {
            if used[s0] {
                continue;
            }
            let mut start_edge = segs[s0][0];
            if pass == 0 {
                let e0 = segs[s0][0];
                let e1 = segs[s0][1];
                if link[e0 * 2 + 1] < 0 {
                    start_edge = e0;
                } else if link[e1 * 2 + 1] < 0 {
                    start_edge = e1;
                } else {
                    continue;
                }
            }
            chain.clear();
            chain.push(start_edge);
            let mut cur = s0;
            let mut e = start_edge;
            loop {
                used[cur] = true;
                e = other(segs[cur], e);
                chain.push(e);
                let Some(nx) = next_seg(&link, e, cur) else {
                    break;
                };
                if used[nx] {
                    break;
                }
                cur = nx;
            }
            if chain.len() < 2 {
                continue;
            }
            out.begin();
            for &ee in &chain {
                out.point([g.lon0 + ex[ee] * g.dlon, g.lat0 + ey[ee] * g.dlat]);
            }
        }
    }
}

// ---- ESRI ASCII grid ----------------------------------------------------------------------------------------------

fn next_token<'a>(text: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let ws = |c: u8| c == b' ' || c == b'\t' || c == b'\r' || c == b'\n';
    let mut i = *at;
    while i < text.len() && ws(text[i]) {
        i += 1;
    }
    if i >= text.len() {
        return None;
    }
    let s = i;
    while i < text.len() && !ws(text[i]) {
        i += 1;
    }
    *at = i;
    Some(&text[s..i])
}

/// The ESRI ASCII grid: the header, then the data with its first row the northernmost, flipped; NODATA becomes NaN.
/// None for what Zig answers an error for (a bad header, short data, a bad number).
pub fn read_ascii_grid(text: &[u8]) -> Option<(Grid, Vec<f64>)> {
    let mut at: usize = 0;
    let mut ncols: usize = 0;
    let mut nrows: usize = 0;
    let mut xll: f64 = 0.0;
    let mut yll: f64 = 0.0;
    let mut cell: f64 = 0.0;
    let mut nodata: f64 = -9999.0;
    let mut centred = false;
    let mut seen: u8 = 0;
    loop {
        let save = at;
        let key = next_token(text, &mut at)?;
        if key.is_empty() || key[0].is_ascii_digit() || key[0] == b'-' || key[0] == b'.' {
            at = save;
            break;
        }
        let val = next_token(text, &mut at)?;
        let is = |k: &str| key.eq_ignore_ascii_case(k.as_bytes());
        if is("ncols") {
            ncols = parse_usize(val)?;
            seen += 1;
        } else if is("nrows") {
            nrows = parse_usize(val)?;
            seen += 1;
        } else if is("xllcorner") || is("xllcenter") || is("xllcentre") {
            xll = parse_float(val)?;
            centred = !is("xllcorner");
            seen += 1;
        } else if is("yllcorner") || is("yllcenter") || is("yllcentre") {
            yll = parse_float(val)?;
            seen += 1;
        } else if is("cellsize") {
            cell = parse_float(val)?;
            seen += 1;
        } else if is("nodata_value") {
            nodata = parse_float(val)?;
        } else {
            return None;
        }
    }
    if seen < 5 || ncols < 2 || nrows < 2 || cell <= 0.0 {
        return None;
    }
    // Zig allocates ncols * nrows first (an overflow stops the host; it panics here too). A text shorter than that
    // many numbers ends in ShortData whatever is allocated, so it is answered so before allocating.
    let count = ncols * nrows;
    if count > text.len() - at {
        return None;
    }
    let mut values = vec![f64::NAN; count];
    for row in 0..nrows {
        let j = nrows - 1 - row;
        for col in 0..ncols {
            let tok = next_token(text, &mut at)?;
            let v = parse_float(tok)?;
            values[j * ncols + col] = if v == nodata { f64::NAN } else { v };
        }
    }
    let half: f64 = if centred { 0.0 } else { cell / 2.0 };
    Some((Grid { lon0: xll + half, lat0: yll + half, dlon: cell, dlat: cell, nx: ncols, ny: nrows }, values))
}
