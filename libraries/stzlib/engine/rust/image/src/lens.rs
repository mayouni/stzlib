//! A camera's lens: how it bends a picture, measured from pictures of a flat sheet and removed. Ported from
//! engine/src/lens.zig, whose header says the model, the fit and the fold; the same operations in the same order.

use crate::image::{Made, OUT_OF_MEMORY, round8, with};
use crate::imcore::f64_of;

#[derive(Clone, Copy)]
pub struct Lens {
    pub f: f64,
    pub cx: f64,
    pub cy: f64,
    pub k1: f64,
    pub k2: f64,
    pub p1: f64,
    pub p2: f64,
    pub k3: f64,
}

/// Eight finite numbers, the first above 0.
pub fn lens_of(v: &[f64]) -> Option<Lens> {
    let &[f, cx, cy, k1, k2, p1, p2, k3] = v else { return None };
    if v.iter().any(|x| !x.is_finite()) || f <= 0.0 {
        return None;
    }
    Some(Lens { f, cx, cy, k1, k2, p1, p2, k3 })
}

/// A lens and its fold, for many readings.
pub struct Glass {
    pub lens: Lens,
    edge: f64,
}

impl Glass {
    pub fn of(lens: Lens) -> Glass {
        Glass { lens, edge: fold(&lens) }
    }

    /// Where a point of the straight picture is in the bent one; None past the fold.
    pub fn bent(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        let l = &self.lens;
        let u = (x - l.cx) / l.f;
        let v = (y - l.cy) / l.f;
        if !(u * u + v * v <= self.edge) {
            return None;
        }
        let b = bend(l, u, v);
        Some([b[0] * l.f + l.cx, b[1] * l.f + l.cy])
    }
}

/// A point about the centre, bent, and how that moves with the point: [ x, y, dx/du, dx/dv = dy/du, dy/dv ].
fn bend(l: &Lens, u: f64, v: f64) -> [f64; 5] {
    let r = u * u + v * v;
    let g = 1.0 + r * (l.k1 + r * (l.k2 + r * l.k3));
    let dg = l.k1 + r * (2.0 * l.k2 + r * 3.0 * l.k3);
    [
        u * g + 2.0 * l.p1 * u * v + l.p2 * (r + 2.0 * u * u),
        v * g + l.p1 * (r + 2.0 * v * v) + 2.0 * l.p2 * u * v,
        g + 2.0 * u * u * dg + 2.0 * l.p1 * v + 6.0 * l.p2 * u,
        2.0 * u * v * dg + 2.0 * l.p1 * u + 2.0 * l.p2 * v,
        g + 2.0 * v * v * dg + 6.0 * l.p1 * v + 2.0 * l.p2 * u,
    ]
}

/// The squared radius, in units of f, where the bent radius stops growing; 100 when it does not within ten f.
fn fold(l: &Lens) -> f64 {
    for i in 1..=10_000usize {
        let r = f64_of(i) * 0.001;
        let q = r * r;
        if 1.0 + q * (3.0 * l.k1 + q * (5.0 * l.k2 + q * 7.0 * l.k3)) <= 0.0 {
            return (r - 0.001) * (r - 0.001);
        }
    }
    100.0
}

/// Where a point of the straight picture is in the bent one; None past the fold.
pub fn to_bent(l: &Lens, p: [f64; 2]) -> Option<[f64; 2]> {
    Glass::of(*l).bent(p[0], p[1])
}

/// Where a point of the bent picture is in the straight one, by Newton's steps; None when no point before the fold is
/// seen there.
pub fn to_straight(l: &Lens, p: [f64; 2]) -> Option<[f64; 2]> {
    let far = fold(l);
    let x = (p[0] - l.cx) / l.f;
    let y = (p[1] - l.cy) / l.f;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let (mut u, mut v) = (x, y);
    let r0 = u * u + v * v;
    if r0 > far {
        let s = 0.98 * (far / r0).sqrt();
        u *= s;
        v *= s;
    }
    for _ in 0..60 {
        let b = bend(l, u, v);
        let ex = x - b[0];
        let ey = y - b[1];
        if ex.abs() < 1e-13 && ey.abs() < 1e-13 {
            break;
        }
        let det = b[2] * b[4] - b[3] * b[3];
        if !(det.abs() > 1e-9) {
            return None;
        }
        let mut du = (ex * b[4] - ey * b[3]) / det;
        let mut dv = (ey * b[2] - ex * b[3]) / det;
        // a step stays this side of the fold
        let mut k = 0;
        while (u + du) * (u + du) + (v + dv) * (v + dv) > far {
            if k == 40 {
                return None;
            }
            du *= 0.5;
            dv *= 0.5;
            k += 1;
        }
        u += du;
        v += dv;
    }
    let b = bend(l, u, v);
    if !((x - b[0]).abs() < 1e-9 && (y - b[1]).abs() < 1e-9) {
        return None;
    }
    Some([u * l.f + l.cx, v * l.f + l.cy])
}

// ------------------------------------------------------------------ the fit

/// A place on the sheet and where it is seen (0-based pixels).
pub struct Pair {
    s: [f64; 2],
    q: [f64; 2],
}

pub struct Fit {
    pub lens: Lens,
    /// the root mean square distance between a corner seen and the fit, in pixels, for the numbers left over
    pub rms: f64,
    /// the largest such distance
    pub worst: f64,
    /// how far from the centre the corners went, as a part of the way to the farthest corner of the picture
    pub reach: f64,
}

const L: usize = 7;
const P: usize = 8;

fn solve<const N: usize>(a_in: &[[f64; N]; N], b_in: &[f64; N]) -> Option<[f64; N]> {
    let mut a = *a_in;
    let mut b = *b_in;
    for k in 0..N {
        let mut p = k;
        for r in k + 1..N {
            if a[r][k].abs() > a[p][k].abs() {
                p = r;
            }
        }
        if !(a[p][k].abs() > 1e-300) {
            return None;
        }
        a.swap(k, p);
        b.swap(k, p);
        for r in k + 1..N {
            let f = a[r][k] / a[k][k];
            if f == 0.0 {
                continue;
            }
            for c in k..N {
                a[r][c] -= f * a[k][c];
            }
            b[r] -= f * b[k];
        }
    }
    for i in (0..N).rev() {
        let mut s = b[i];
        for c in i + 1..N {
            s -= a[i][c] * b[c];
        }
        b[i] = s / a[i][i];
    }
    Some(b)
}

/// A picture's own perspective, sheet to straight picture, both about their middle and near 1.
#[derive(Clone, Copy)]
struct Look {
    h: [f64; P],
    mid: [f64; 2],
    scale: f64,
}

impl Look {
    fn place(&self, s: [f64; 2]) -> [f64; 2] {
        [(s[0] - self.mid[0]) * self.scale, (s[1] - self.mid[1]) * self.scale]
    }
}

/// The first perspective of a picture, as if its lens did not bend: linear, by least squares.
fn first(pairs: &[Pair], mid: [f64; 2], f: f64) -> Option<Look> {
    let mut k = Look { h: [0.0; P], mid: [0.0; 2], scale: 1.0 };
    let nf = f64_of(pairs.len());
    for p in pairs {
        k.mid[0] += p.s[0] / nf;
        k.mid[1] += p.s[1] / nf;
    }
    let mut far = 0.0f64;
    for p in pairs {
        far = far.max((p.s[0] - k.mid[0]).abs().max((p.s[1] - k.mid[1]).abs()));
    }
    if !(far > 0.0) {
        return None;
    }
    k.scale = 1.0 / far;
    let mut a = [[0.0f64; P]; P];
    let mut b = [0.0f64; P];
    for p in pairs {
        let s = k.place(p.s);
        let x = (p.q[0] - mid[0]) / f;
        let y = (p.q[1] - mid[1]) / f;
        let rows = [
            [s[0], s[1], 1.0, 0.0, 0.0, 0.0, -s[0] * x, -s[1] * x],
            [0.0, 0.0, 0.0, s[0], s[1], 1.0, -s[0] * y, -s[1] * y],
        ];
        for (row, want) in rows.iter().zip([x, y]) {
            for i in 0..P {
                b[i] += row[i] * want;
                for j in 0..P {
                    a[i][j] += row[i] * row[j];
                }
            }
        }
    }
    k.h = solve(&a, &b)?;
    Some(k)
}

/// The seven of the lens: the centre's move from the picture's middle, k1, k2, k3, p1, p2, in units of f.
fn lens_from(v: &[f64; L], mid: [f64; 2], f: f64) -> Lens {
    Lens { f, cx: mid[0] + v[0] * f, cy: mid[1] + v[1] * f, k1: v[2], k2: v[3], k3: v[4], p1: v[5], p2: v[6] }
}

/// How far a pair is from the fit, and how that moves with the lens and with the picture's perspective.
struct Gap {
    e: [f64; 2],
    jl: [[f64; L]; 2],
    jh: [[f64; P]; 2],
}

fn gap(v: &[f64; L], l: &Lens, k: &Look, p: &Pair, mid: [f64; 2]) -> Option<Gap> {
    let s = k.place(p.s);
    let h = &k.h;
    let d = h[6] * s[0] + h[7] * s[1] + 1.0;
    if !(d > 1e-6) {
        return None;
    }
    let x = (h[0] * s[0] + h[1] * s[1] + h[2]) / d;
    let y = (h[3] * s[0] + h[4] * s[1] + h[5]) / d;
    let u = x - v[0];
    let w = y - v[1];
    let r = u * u + w * w;
    let b = bend(l, u, w);
    let dx = [[b[2], b[3]], [b[3], b[4]]];
    let jl = [
        [1.0 - b[2], -b[3], u * r, u * r * r, u * r * r * r, 2.0 * u * w, r + 2.0 * u * u],
        [-b[3], 1.0 - b[4], w * r, w * r * r, w * r * r * r, r + 2.0 * w * w, 2.0 * u * w],
    ];
    let mut jh = [[0.0f64; P]; 2];
    for t in 0..2 {
        let a = dx[t][0] / d;
        let c = dx[t][1] / d;
        jh[t] = [a * s[0], a * s[1], a, c * s[0], c * s[1], c, -(a * x + c * y) * s[0], -(a * x + c * y) * s[1]];
    }
    Some(Gap { e: [(p.q[0] - mid[0]) / l.f - (b[0] + v[0]), (p.q[1] - mid[1]) / l.f - (b[1] + v[1])], jl, jh })
}

fn total(v: &[f64; L], looks: &[Look], views: &[Vec<Pair>], mid: [f64; 2], f: f64) -> Option<f64> {
    let l = lens_from(v, mid, f);
    let mut sum = 0.0f64;
    for (pairs, look) in views.iter().zip(looks) {
        for p in pairs {
            let g = gap(v, &l, look, p, mid)?;
            sum += g.e[0] * g.e[0] + g.e[1] * g.e[1];
        }
    }
    sum.is_finite().then_some(sum)
}

struct Block {
    a: [[f64; P]; P],
    b: [[f64; P]; L],
    g: [f64; P],
    y: [[f64; P]; L + 1],
}

const EMPTY: Block = Block { a: [[0.0; P]; P], b: [[0.0; P]; L], g: [0.0; P], y: [[0.0; P]; L + 1] };

/// The step of the lens's seven for one damping, each picture's eight eliminated first; their own parts stay in `y`.
fn step_of(c: &[[f64; L]; L], g: &[f64; L], blocks: &mut [Block], damp: f64) -> Option<[f64; L]> {
    let mut cc = *c;
    let mut gg = *g;
    for i in 0..L {
        cc[i][i] += damp * c[i][i] + 1e-12;
    }
    for bk in blocks.iter_mut() {
        let mut a = bk.a;
        for i in 0..P {
            a[i][i] += damp * bk.a[i][i] + 1e-15;
        }
        bk.y[L] = solve(&a, &bk.g)?;
        for i in 0..L {
            bk.y[i] = solve(&a, &bk.b[i])?;
        }
        for i in 0..L {
            for k in 0..P {
                gg[i] -= bk.b[i][k] * bk.y[L][k];
            }
            for j in 0..L {
                for k in 0..P {
                    cc[i][j] -= bk.b[i][k] * bk.y[j][k];
                }
            }
        }
    }
    solve(&cc, &gg)
}

/// The lens that `views` were taken through, each a flat sheet's places and where they are seen in a picture of w by h.
/// None when there are too few places to tell, or when they agree with no lens of the model.
fn fit(views: &[Vec<Pair>], w: usize, h: usize) -> Option<Fit> {
    if views.is_empty() || w < 2 || h < 2 || views.iter().any(|v| v.len() < 12) {
        return None;
    }
    let count: usize = views.iter().map(Vec::len).sum();
    let free = 2 * count - (L + P * views.len());
    let f = f64_of(w.max(h));
    let mid = [(f64_of(w) - 1.0) / 2.0, (f64_of(h) - 1.0) / 2.0];
    let mut looks: Vec<Look> = Vec::new();
    for v in views {
        looks.push(first(v, mid, f)?);
    }
    let mut v = [0.0f64; L];
    let mut now = total(&v, &looks, views, mid, f)?;
    let mut damp = 1e-3f64;
    for _ in 0..100 {
        // the normal equations: the lens's block, each picture's, and what ties the two
        let l = lens_from(&v, mid, f);
        let mut c = [[0.0f64; L]; L];
        let mut g = [0.0f64; L];
        let mut blocks: Vec<Block> = Vec::new();
        for (pairs, look) in views.iter().zip(&looks) {
            let mut bk = EMPTY;
            for p in pairs {
                let q = gap(&v, &l, look, p, mid)?;
                for t in 0..2 {
                    for i in 0..L {
                        g[i] += q.jl[t][i] * q.e[t];
                        for j in 0..L {
                            c[i][j] += q.jl[t][i] * q.jl[t][j];
                        }
                        for j in 0..P {
                            bk.b[i][j] += q.jl[t][i] * q.jh[t][j];
                        }
                    }
                    for i in 0..P {
                        bk.g[i] += q.jh[t][i] * q.e[t];
                        for j in 0..P {
                            bk.a[i][j] += q.jh[t][i] * q.jh[t][j];
                        }
                    }
                }
            }
            blocks.push(bk);
        }
        let mut better = false;
        let mut gain = 0.0f64;
        for _ in 0..12 {
            if let Some(step) = step_of(&c, &g, &mut blocks, damp) {
                let mut vv = v;
                for i in 0..L {
                    vv[i] += step[i];
                }
                let mut tries = looks.clone();
                for (bk, look) in blocks.iter().zip(&mut tries) {
                    for k in 0..P {
                        let mut s = bk.y[L][k];
                        for i in 0..L {
                            s -= bk.y[i][k] * step[i];
                        }
                        look.h[k] += s;
                    }
                }
                if let Some(then) = total(&vv, &tries, views, mid, f) {
                    if then <= now {
                        better = true;
                        gain = now - then;
                        now = then;
                        v = vv;
                        looks = tries;
                    }
                }
            }
            damp = if better { (damp * 0.2).max(1e-12) } else { damp * 8.0 };
            if better {
                break;
            }
        }
        if !better || gain <= 1e-13 * now {
            break;
        }
    }
    let l = lens_from(&v, mid, f);
    // what the corners say about the fit, in pixels
    let mut worst = 0.0f64;
    let mut out2 = 0.0f64;
    let edge = fold(&l);
    for (pairs, look) in views.iter().zip(&looks) {
        for p in pairs {
            let e = gap(&v, &l, look, p, mid)?.e;
            worst = worst.max((e[0] * e[0] + e[1] * e[1]).sqrt() * f);
            let s = to_straight(&l, p.q)?;
            let a = (s[0] - l.cx) / f;
            let b = (s[1] - l.cy) / f;
            if !(a * a + b * b < edge) {
                return None;
            }
            let qx = p.q[0] - l.cx;
            let qy = p.q[1] - l.cy;
            out2 = out2.max(qx * qx + qy * qy);
        }
    }
    let rx = (l.cx + 0.5).max(f64_of(w) - 0.5 - l.cx);
    let ry = (l.cy + 0.5).max(f64_of(h) - 0.5 - l.cy);
    // a centre far outside the picture is a fit that found no lens
    if !(v[0].abs() < 0.25 && v[1].abs() < 0.25) {
        return None;
    }
    Some(Fit { lens: l, rms: (now * f * f / f64_of(free) * 2.0).sqrt(), worst, reach: (out2 / (rx * rx + ry * ry)).sqrt().min(1.0) })
}

// ------------------------------------------------------------------ the picture

fn invert(m: &[f64; 9]) -> Option<[f64; 9]> {
    let c = [
        m[4] * m[8] - m[5] * m[7],
        m[2] * m[7] - m[1] * m[8],
        m[1] * m[5] - m[2] * m[4],
        m[5] * m[6] - m[3] * m[8],
        m[0] * m[8] - m[2] * m[6],
        m[2] * m[3] - m[0] * m[5],
        m[3] * m[7] - m[4] * m[6],
        m[1] * m[6] - m[0] * m[7],
        m[0] * m[4] - m[1] * m[3],
    ];
    let det = m[0] * c[0] + m[1] * c[3] + m[2] * c[6];
    (det.abs() > 1e-300).then(|| c.map(|x| x / det))
}

/// (image, matrix, lens, dw, dh, fill) -> the bent picture made straight and moved by the matrix, in one reading of the
/// pixels: bilinear as `geom::warp`; what the picture does not hold, or the lens folds, is `fill`.
pub fn warp(id: i64, m: &[u8], lens: &[u8], dw: u32, dh: u32, fill: u32) -> i64 {
    let fill = u8::try_from(fill.min(255)).unwrap_or(255);
    let mv: Option<[f64; 9]> = finite(m);
    let lv: Option<[f64; 8]> = finite(lens);
    with(|s| {
        s.op(id, |im| -> Made {
            let m = mv.ok_or_else(|| String::from("image: a matrix has nine finite numbers"))?;
            let v = lv.ok_or_else(|| String::from("image: a lens has eight finite numbers"))?;
            let l = lens_of(&v).ok_or_else(|| String::from("image: the scale of a lens is above 0"))?;
            if dw == 0 || dh == 0 {
                return Err(String::from("image: a straightened picture needs a target size"));
            }
            let inv = invert(&m).ok_or_else(|| String::from("image: the matrix of a straightened picture is singular"))?;
            let c = im.cu();
            let mut out = crate::image::new_blank(dw, dh, im.c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let (wf, hf) = (f64::from(im.w), f64::from(im.h));
            let glass = Glass::of(l);
            let (dwu, dhu) = (usize::try_from(dw).unwrap_or(0), usize::try_from(dh).unwrap_or(0));
            for y in 0..dhu {
                let fy = f64_of(y);
                for x in 0..dwu {
                    let fx = f64_of(x);
                    let o = (y * dwu + x) * c;
                    let d = inv[6] * fx + inv[7] * fy + inv[8];
                    let seen = glass.bent((inv[0] * fx + inv[1] * fy + inv[2]) / d, (inv[3] * fx + inv[4] * fy + inv[5]) / d);
                    let Some([xs, ys]) = seen.filter(|q| q[0] > -1.0 && q[1] > -1.0 && q[0] < wf && q[1] < hf) else {
                        out[o..o + c].fill(fill);
                        continue;
                    };
                    let x0 = xs.floor();
                    let y0 = ys.floor();
                    let ax = xs - x0;
                    let ay = ys - y0;
                    let ix = stz_seam::exact_i64(x0).unwrap_or(-2);
                    let iy = stz_seam::exact_i64(y0).unwrap_or(-2);
                    for k in 0..c {
                        let p00 = crate::geom::tap(im, ix, iy, k, fill);
                        let p10 = crate::geom::tap(im, ix + 1, iy, k, fill);
                        let p01 = crate::geom::tap(im, ix, iy + 1, k, fill);
                        let p11 = crate::geom::tap(im, ix + 1, iy + 1, k, fill);
                        out[o + k] = round8((p00 * (1.0 - ax) + p10 * ax) * (1.0 - ay) + (p01 * (1.0 - ax) + p11 * ax) * ay);
                    }
                }
            }
            Ok((dw, dh, im.c, out))
        })
    })
}

// ------------------------------------------------------------------ the texts the numbers cross in

/// The numbers of a text, between blanks; None when one is not a number.
fn numbers(t: &[u8]) -> Option<Vec<f64>> {
    t.split(|&b| b == b' ' || b == b',').filter(|x| !x.is_empty()).map(crate::geom::zig_parse_f64).collect()
}

/// Exactly N finite numbers.
pub fn finite<const N: usize>(t: &[u8]) -> Option<[f64; N]> {
    let v: [f64; N] = numbers(t)?.try_into().ok()?;
    v.iter().all(|x| x.is_finite()).then_some(v)
}

/// "sx sy x y;sx sy x y|..." : a picture's pairs between bars; None when it is not so written.
pub fn fit_text(t: &[u8], w: usize, h: usize) -> Option<Fit> {
    let mut views: Vec<Vec<Pair>> = Vec::new();
    for pic in t.split(|&b| b == b'|').filter(|x| !x.is_empty()) {
        let mut pairs = Vec::new();
        for r in pic.split(|&b| b == b';').filter(|x| !x.is_empty()) {
            let v: [f64; 4] = finite(r)?;
            pairs.push(Pair { s: [v[0], v[1]], q: [v[2], v[3]] });
        }
        views.push(pairs);
    }
    fit(&views, w, h)
}
