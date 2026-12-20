//! Map work on many points in ONE call (RADAR-CUGEO-01 (a)): geo_locate.zig at stzlib 78c115901, in Rust.
//!
//! THE ANSWERS ARE THE ONE-POINT ANSWERS, BIT FOR BIT: locate answers what stzGeoFeatures.IndexAt answers, the first
//! feature whose box holds the place and one of whose parts holds it outside that part's holes. A ring's containment
//! is the parity of the edges that flip it (geo_projection::ring_edge_flips); the band index only chooses WHICH edges
//! to ask, and an edge that cannot flip the place is never needed, so the parity is the same.

use crate::geo_projection as gp;
use crate::zig::fmod_zig;
use std::f64::consts::PI;

const DEG: f64 = PI / 180.0;

/// geo_locate.zig's own wrapPi, through Zig's @mod.
fn wrap_pi(x: f64) -> f64 {
    let mut y = fmod_zig(x + PI, 2.0 * PI);
    if y < 0.0 {
        y += 2.0 * PI;
    }
    y - PI
}

/// A ring with its edges sorted into longitude bands. A ring the bands cannot describe safely (wider than 179
/// degrees, or with an edge of 180 degrees or more) is not indexed, and its test is the plain one over every edge.
pub struct RingIndex<'r> {
    ring: &'r [f64],
    pub n: usize,
    lon0: f64,
    span: f64,
    w: f64,
    /// 0 = not indexed
    pub bands: usize,
    starts: Vec<u32>,
    edges: Vec<u32>,
}

impl<'r> RingIndex<'r> {
    pub fn new(ring: &'r [f64]) -> RingIndex<'r> {
        let mut r = RingIndex { ring, n: ring.len() / 2, lon0: 0.0, span: 0.0, w: 1.0, bands: 0, starts: Vec::new(), edges: Vec::new() };
        if r.n < 3 {
            return r;
        }
        let mut lo = ring[0];
        let mut hi = ring[0];
        for k in 0..r.n {
            let x = ring[k * 2];
            if x < lo {
                lo = x;
            }
            if x > hi {
                hi = x;
            }
            let y = ring[((k + 1) % r.n) * 2];
            if (y - x).abs() >= 180.0 {
                return r;
            }
        }
        if hi - lo >= 179.0 {
            return r;
        }
        let nb: usize = (r.n / 2).min(4096).max(1);
        r.lon0 = lo;
        r.span = hi - lo;
        r.w = if r.span > 0.0 { r.span / nb as f64 } else { 1.0 };
        if r.w < 1e-7 {
            return r;
        }
        let mut counts = vec![0u32; nb + 1];
        for k in 0..r.n {
            let (b0, b1) = r.band_range(k, nb);
            for t in b0..=b1 {
                counts[t] += 1;
            }
        }
        let mut starts = vec![0u32; nb + 1];
        let mut acc: u32 = 0;
        for t in 0..nb {
            starts[t] = acc;
            acc += counts[t];
        }
        starts[nb] = acc;
        let mut edges = vec![0u32; acc as usize];
        counts.iter_mut().for_each(|c| *c = 0);
        for k in 0..r.n {
            let (b0, b1) = r.band_range(k, nb);
            for t in b0..=b1 {
                edges[(starts[t] + counts[t]) as usize] = k as u32;
                counts[t] += 1;
            }
        }
        r.bands = nb;
        r.starts = starts;
        r.edges = edges;
        r
    }

    fn band_of(&self, t_deg: f64, nb: usize) -> usize {
        let f = (t_deg / self.w).floor();
        if !(f > 0.0) {
            return 0;
        }
        f.min((nb - 1) as f64) as usize
    }

    fn band_range(&self, k: usize, nb: usize) -> (usize, usize) {
        let x = self.ring[k * 2] - self.lon0;
        let y = self.ring[((k + 1) % self.n) * 2] - self.lon0;
        let mut b0 = self.band_of(x.min(y), nb);
        let mut b1 = self.band_of(x.max(y), nb);
        if b0 > 0 {
            b0 -= 1;
        }
        if b1 + 1 < nb {
            b1 += 1;
        }
        (b0, b1)
    }

    /// The answer gp::ring_contains gives for this ring and place.
    pub fn contains(&self, lon_deg: f64, lat_deg: f64) -> bool {
        if self.bands == 0 {
            return gp::ring_contains(self.ring, lon_deg, lat_deg);
        }
        let l0 = lon_deg * DEG;
        let f0 = lat_deg * DEG;
        let t = wrap_pi(l0 - self.lon0 * DEG) / DEG;
        if t < -self.w || t > self.span + self.w {
            return false;
        }
        let b = self.band_of(t, self.bands);
        let mut inside = false;
        for e in self.starts[b]..self.starts[b + 1] {
            if gp::ring_edge_flips(self.ring, self.edges[e as usize] as usize, self.n, l0, f0) {
                inside = !inside;
            }
        }
        inside
    }
}

/// One part of a feature: its outer ring and its holes.
pub struct Part<'r> {
    pub outer: RingIndex<'r>,
    pub holes: Vec<RingIndex<'r>>,
}

/// One feature: the box stzGeoFeatures keeps for it (lon0, lat0, lon1, lat1) and its parts.
pub struct Feature<'r> {
    pub bbox: [f64; 4],
    pub parts: Vec<Part<'r>>,
}

/// Features in the order stzGeoFeatures holds them: a feature is a list of parts, a part a list of flat
/// [lon, lat, ...] rings, the outer edge first and its holes after. The rings are borrowed.
pub struct Locator<'r> {
    pub feats: Vec<Feature<'r>>,
}

impl<'r> Locator<'r> {
    pub fn new(rings: &'r [Vec<Vec<Vec<f64>>>]) -> Locator<'r> {
        let mut feats = Vec::with_capacity(rings.len());
        for fr in rings {
            let mut bbox = [0.0f64; 4];
            let mut seen = false;
            for pr in fr {
                for rg in pr {
                    let mut k = 0;
                    while k + 1 < rg.len() {
                        let (x, y) = (rg[k], rg[k + 1]);
                        if !seen {
                            bbox = [x, y, x, y];
                            seen = true;
                        } else {
                            if x < bbox[0] {
                                bbox[0] = x;
                            }
                            if x > bbox[2] {
                                bbox[2] = x;
                            }
                            if y < bbox[1] {
                                bbox[1] = y;
                            }
                            if y > bbox[3] {
                                bbox[3] = y;
                            }
                        }
                        k += 2;
                    }
                }
            }
            let mut parts = Vec::with_capacity(fr.len());
            for pr in fr {
                // a part with no ring is skipped, as its outer ring has no vertex
                let outer_ring: &[f64] = pr.first().map_or(&[], |r| r.as_slice());
                let outer = RingIndex::new(outer_ring);
                let holes = pr.iter().skip(1).map(|h| RingIndex::new(h)).collect();
                parts.push(Part { outer, holes });
            }
            feats.push(Feature { bbox, parts });
        }
        Locator { feats }
    }

    /// The position, from 1, of the first feature holding the place, or 0.
    pub fn locate(&self, lon: f64, lat: f64) -> usize {
        for (i, f) in self.feats.iter().enumerate() {
            if lon < f.bbox[0] || lon > f.bbox[2] || lat < f.bbox[1] || lat > f.bbox[3] {
                continue;
            }
            for p in &f.parts {
                if p.outer.n == 0 || !p.outer.contains(lon, lat) {
                    continue;
                }
                let mut hole = false;
                for h in &p.holes {
                    if h.contains(lon, lat) {
                        hole = true;
                    }
                }
                if !hole {
                    return i + 1;
                }
            }
        }
        0
    }
}

#[cfg(test)]
mod locate_tests {
    use super::*;
    use stz_zmath::ZigMath;

    #[test]
    fn band_index_answers_the_plain_test() {
        let mut ring = vec![0.0f64; 697 * 2];
        for i in 0..697 {
            let t = i as f64 / 697.0 * 2.0 * PI;
            let r = 5.0 + 1.5 * (7.0 * t).zsin();
            ring[i * 2] = 8.0 + r * t.zcos();
            ring[i * 2 + 1] = 17.0 + 0.8 * r * t.zsin();
        }
        let ix = RingIndex::new(&ring);
        assert!(ix.bands > 0);
        let (mut agree, mut inside) = (0usize, 0usize);
        for k in 0..40000usize {
            let lon = -2.0 + (k % 200) as f64 * 0.1;
            let lat = 8.0 + (k / 200) as f64 * 0.09;
            let p = gp::ring_contains(&ring, lon, lat);
            if p == ix.contains(lon, lat) {
                agree += 1;
            }
            if p {
                inside += 1;
            }
        }
        for v in 0..697 {
            let p = gp::ring_contains(&ring, ring[v * 2], ring[v * 2 + 1] - 0.01);
            if p == ix.contains(ring[v * 2], ring[v * 2 + 1] - 0.01) {
                agree += 1;
            }
        }
        assert_eq!(agree, 40000 + 697);
        assert!(inside > 1000 && inside < 39000);
    }

    #[test]
    fn a_wide_ring_falls_back() {
        let wide = [-170.0, 10.0, 170.0, 10.0, 170.0, 20.0, -170.0, 20.0];
        let ix = RingIndex::new(&wide);
        assert_eq!(ix.bands, 0);
        assert_eq!(gp::ring_contains(&wide, 179.0, 15.0), ix.contains(179.0, 15.0));
        assert_eq!(gp::ring_contains(&wide, 0.0, 15.0), ix.contains(0.0, 15.0));
    }

    #[test]
    fn locate_first_feature_and_holes() {
        let sq1 = vec![0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0];
        let hole = vec![4.0, 4.0, 6.0, 4.0, 6.0, 6.0, 4.0, 6.0];
        let sq2 = vec![5.0, 5.0, 15.0, 5.0, 15.0, 15.0, 5.0, 15.0];
        let feats = vec![vec![vec![sq1, hole]], vec![vec![sq2]]];
        let loc = Locator::new(&feats);
        assert_eq!(loc.locate(2.0, 2.0), 1);
        assert_eq!(loc.locate(5.5, 5.5), 2);
        assert_eq!(loc.locate(8.0, 8.0), 1);
        assert_eq!(loc.locate(20.0, 20.0), 0);
    }
}
