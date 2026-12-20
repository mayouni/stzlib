//! INTERPOLATION (GE7c), ported from engine/src/geo_interp.zig: inverse distance weighting, the empirical variogram
//! and its weighted least-squares fit (range by search, sills by algebra), and ordinary kriging by one LU
//! factorisation with partial pivoting, with leave-one-out cross-validation. The same arithmetic in the same order.

use crate::geo_stats;
use crate::zig::{ff, pow, usize_from};
use stz_zmath::ZigMath;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Spherical,
    Exponential,
    Gaussian,
}

impl Model {
    pub fn at(i: i64) -> Option<Model> {
        match i {
            0 => Some(Model::Spherical),
            1 => Some(Model::Exponential),
            2 => Some(Model::Gaussian),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Model::Spherical => 0,
            Model::Exponential => 1,
            Model::Gaussian => 2,
        }
    }
}

fn shape(m: Model, t: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    match m {
        Model::Spherical => {
            if t >= 1.0 {
                1.0
            } else {
                1.5 * t - 0.5 * t * t * t
            }
        }
        Model::Exponential => 1.0 - (-3.0 * t).zexp(),
        Model::Gaussian => 1.0 - (-3.0 * t * t).zexp(),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Variogram {
    pub model: Model,
    pub nugget: f64,
    pub sill: f64,
    pub range_km: f64,
    pub rss: f64,
}

impl Variogram {
    /// gamma(h): 0 at h = 0, the nugget being the limit and not the value
    pub fn gamma(&self, h: f64) -> f64 {
        if h <= 0.0 {
            return 0.0;
        }
        if self.range_km <= 0.0 {
            return self.nugget + self.sill;
        }
        self.nugget + self.sill * shape(self.model, h / self.range_km)
    }
}

/// Inverse distance weighting at one place; exact at a sample (within a metre).
pub fn idw_at(lonlatz: &[f64], lon: f64, lat: f64, power: f64) -> f64 {
    let n = lonlatz.len() / 3;
    if n == 0 {
        return f64::NAN;
    }
    let mut acc: f64 = 0.0;
    let mut wsum: f64 = 0.0;
    for i in 0..n {
        let d = geo_stats::distance_km(lon, lat, lonlatz[i * 3], lonlatz[i * 3 + 1]);
        if d < 1e-6 {
            return lonlatz[i * 3 + 2];
        }
        let w = 1.0 / pow(d, power);
        acc += w * lonlatz[i * 3 + 2];
        wsum += w;
    }
    if wsum <= 0.0 {
        return f64::NAN;
    }
    acc / wsum
}

#[derive(Clone, Copy, Debug)]
pub struct Bin {
    pub h_km: f64,
    pub gamma: f64,
    pub pairs: usize,
}

/// The empirical variogram: every pair binned by distance, half the mean squared difference in each; `max_km` of 0
/// means half the greatest distance. Answers the bins that hold a pair, at most `lags`.
pub fn empirical_variogram(lonlatz: &[f64], lags: usize, max_km: f64) -> Vec<Bin> {
    let n = lonlatz.len() / 3;
    if n < 2 || lags == 0 {
        return Vec::new();
    }
    let mut hi = max_km;
    if hi <= 0.0 {
        let mut far: f64 = 0.0;
        for i in 0..n {
            for j in i + 1..n {
                let d = geo_stats::distance_km(lonlatz[i * 3], lonlatz[i * 3 + 1], lonlatz[j * 3], lonlatz[j * 3 + 1]);
                if d > far {
                    far = d;
                }
            }
        }
        hi = far / 2.0;
    }
    if hi <= 0.0 {
        return Vec::new();
    }
    let k = lags;
    let mut sums = vec![0.0f64; k];
    let mut hsum = vec![0.0f64; k];
    let mut cnt = vec![0usize; k];
    let w = hi / ff(k);
    for i in 0..n {
        for j in i + 1..n {
            let d = geo_stats::distance_km(lonlatz[i * 3], lonlatz[i * 3 + 1], lonlatz[j * 3], lonlatz[j * 3 + 1]);
            if d <= 0.0 || d > hi {
                continue;
            }
            let mut b = usize_from((d / w).floor());
            if b >= k {
                b = k - 1;
            }
            let dz = lonlatz[i * 3 + 2] - lonlatz[j * 3 + 2];
            sums[b] += dz * dz;
            hsum[b] += d;
            cnt[b] += 1;
        }
    }
    let mut out = Vec::new();
    for b in 0..k {
        if cnt[b] == 0 {
            continue;
        }
        let c = ff(cnt[b]);
        out.push(Bin { h_km: hsum[b] / c, gamma: sums[b] / (2.0 * c), pairs: cnt[b] });
    }
    out
}

/// Fit one model to the binned variogram by weighted least squares: the range swept, the sills solved.
pub fn fit_variogram(bins: &[Bin], m: Model) -> Variogram {
    let mut best = Variogram { model: m, nugget: 0.0, sill: 0.0, range_km: 0.0, rss: f64::INFINITY };
    if bins.len() < 2 {
        return best;
    }
    let mut hmax: f64 = 0.0;
    for b in bins {
        if b.h_km > hmax {
            hmax = b.h_km;
        }
    }
    if hmax <= 0.0 {
        return best;
    }
    let mut lo = hmax * 0.05;
    let mut hi = hmax * 2.0;
    for _ in 0..3 {
        let steps: usize = 60;
        for s in 0..=steps {
            let a = lo + (hi - lo) * ff(s) / ff(steps);
            if a <= 0.0 {
                continue;
            }
            let cand = solve_sills(bins, m, a);
            if cand.rss < best.rss {
                best = cand;
            }
        }
        let span = (hi - lo) / 8.0;
        lo = (best.range_km - span).max(hmax * 0.01);
        hi = best.range_km + span;
    }
    best
}

fn solve_sills(bins: &[Bin], m: Model, range: f64) -> Variogram {
    let mut s11: f64 = 0.0;
    let mut s12: f64 = 0.0;
    let mut s22: f64 = 0.0;
    let mut b1: f64 = 0.0;
    let mut b2: f64 = 0.0;
    for bn in bins {
        let w = ff(bn.pairs);
        let f = shape(m, bn.h_km / range);
        s11 += w;
        s12 += w * f;
        s22 += w * f * f;
        b1 += w * bn.gamma;
        b2 += w * f * bn.gamma;
    }
    let det = s11 * s22 - s12 * s12;
    let mut c0: f64 = 0.0;
    let mut c1: f64 = 0.0;
    if det.abs() > 1e-300 {
        c0 = (b1 * s22 - b2 * s12) / det;
        c1 = (s11 * b2 - s12 * b1) / det;
    }
    if c0 < 0.0 {
        c0 = 0.0;
        let mut num: f64 = 0.0;
        let mut den: f64 = 0.0;
        for bn in bins {
            let w = ff(bn.pairs);
            let f = shape(m, bn.h_km / range);
            num += w * f * bn.gamma;
            den += w * f * f;
        }
        c1 = if den > 1e-300 { num / den } else { 0.0 };
        if c1 < 0.0 {
            c1 = 0.0;
        }
    } else if c1 < 0.0 {
        c1 = 0.0;
        let mut num: f64 = 0.0;
        let mut den: f64 = 0.0;
        for bn in bins {
            let w = ff(bn.pairs);
            num += w * bn.gamma;
            den += w;
        }
        c0 = if den > 1e-300 { num / den } else { 0.0 };
    }
    let mut v = Variogram { model: m, nugget: c0, sill: c1, range_km: range, rss: 0.0 };
    for bn in bins {
        let w = ff(bn.pairs);
        let r = bn.gamma - v.gamma(bn.h_km);
        v.rss += w * r * r;
    }
    v
}

/// the best of the three models, by the same weighted residual
pub fn fit_best(bins: &[Bin]) -> Variogram {
    let mut best = fit_variogram(bins, Model::Spherical);
    for m in [Model::Exponential, Model::Gaussian] {
        let c = fit_variogram(bins, m);
        if c.rss < best.rss {
            best = c;
        }
    }
    best
}

/// LU with partial pivoting, row-major n x n.
struct Lu {
    a: Vec<f64>,
    piv: Vec<usize>,
    n: usize,
    singular: bool,
}

impl Lu {
    fn solve(&self, b: &mut [f64]) {
        let n = self.n;
        for i in 0..n {
            let p = self.piv[i];
            if p != i {
                b.swap(i, p);
            }
            for k in 0..i {
                b[i] -= self.a[i * n + k] * b[k];
            }
        }
        let mut i = n;
        while i > 0 {
            i -= 1;
            for k in i + 1..n {
                b[i] -= self.a[i * n + k] * b[k];
            }
            b[i] /= self.a[i * n + i];
        }
    }
}

fn factorise(mut m: Vec<f64>, n: usize) -> Lu {
    let mut piv = vec![0usize; n];
    for k in 0..n {
        let mut p = k;
        let mut big = m[k * n + k].abs();
        for i in k + 1..n {
            let v = m[i * n + k].abs();
            if v > big {
                big = v;
                p = i;
            }
        }
        piv[k] = p;
        if big < 1e-300 {
            return Lu { a: m, piv, n, singular: true };
        }
        if p != k {
            for j in 0..n {
                m.swap(k * n + j, p * n + j);
            }
        }
        for i in k + 1..n {
            m[i * n + k] /= m[k * n + k];
            let f = m[i * n + k];
            if f == 0.0 {
                continue;
            }
            for j in k + 1..n {
                m[i * n + j] -= f * m[k * n + j];
            }
        }
    }
    Lu { a: m, piv, n, singular: false }
}

pub struct Kriged {
    pub estimate: f64,
    pub variance: f64,
}

/// The factorised sample-to-sample system, reusable for every target.
pub struct Krig<'a> {
    lu: Lu,
    v: Variogram,
    xyz: &'a [f64],
    n: usize,
    rhs: Vec<f64>,
}

impl Krig<'_> {
    /// The estimate and its variance at one place.
    pub fn at(&mut self, lon: f64, lat: f64) -> Kriged {
        let n = self.n;
        for i in 0..n {
            self.rhs[i] =
                self.v.gamma(geo_stats::distance_km(lon, lat, self.xyz[i * 3], self.xyz[i * 3 + 1]));
        }
        self.rhs[n] = 1.0;
        if self.lu.singular {
            return Kriged { estimate: f64::NAN, variance: f64::NAN };
        }
        let g0 = self.rhs.clone();
        self.lu.solve(&mut self.rhs);
        let mut est: f64 = 0.0;
        let mut vr: f64 = self.rhs[n];
        for i in 0..n {
            est += self.rhs[i] * self.xyz[i * 3 + 2];
            vr += self.rhs[i] * g0[i];
        }
        if vr < 0.0 {
            vr = 0.0;
        }
        Kriged { estimate: est, variance: vr }
    }
}

/// Factorise once: the samples against each other, bordered by a row and a column of ones.
pub fn prepare(lonlatz: &[f64], v: Variogram) -> Krig<'_> {
    let n = lonlatz.len() / 3;
    let w = n + 1;
    let mut m = vec![0.0f64; w * w];
    for i in 0..n {
        for j in 0..n {
            m[i * w + j] = if i == j {
                0.0
            } else {
                v.gamma(geo_stats::distance_km(lonlatz[i * 3], lonlatz[i * 3 + 1], lonlatz[j * 3], lonlatz[j * 3 + 1]))
            };
        }
        m[i * w + n] = 1.0;
        m[n * w + i] = 1.0;
    }
    m[n * w + n] = 0.0;
    let lu = factorise(m, w);
    Krig { lu, v, xyz: lonlatz, n, rhs: vec![0.0f64; w] }
}

/// Leave-one-out cross-validation: [mean error, root mean squared error].
pub fn cross_validate(lonlatz: &[f64], v: Variogram) -> [f64; 2] {
    let n = lonlatz.len() / 3;
    if n < 3 {
        return [0.0, 0.0];
    }
    let mut sub = vec![0.0f64; (n - 1) * 3];
    let mut se: f64 = 0.0;
    let mut me: f64 = 0.0;
    for k in 0..n {
        let mut w = 0;
        for i in 0..n {
            if i == k {
                continue;
            }
            sub[w * 3] = lonlatz[i * 3];
            sub[w * 3 + 1] = lonlatz[i * 3 + 1];
            sub[w * 3 + 2] = lonlatz[i * 3 + 2];
            w += 1;
        }
        let mut kr = prepare(&sub, v);
        let r = kr.at(lonlatz[k * 3], lonlatz[k * 3 + 1]);
        if r.estimate.is_nan() {
            continue;
        }
        let e = r.estimate - lonlatz[k * 3 + 2];
        me += e;
        se += e * e;
    }
    let nf = ff(n);
    [me / nf, (se / nf).sqrt()]
}
