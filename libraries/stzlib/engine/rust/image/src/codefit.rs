//! Where a decoded QR lies, to a fraction of a pixel: the twin of engine/src/code_fit.zig, whose header says the method.
//! Every border between a dark and a light square is found in the gray picture where the brightness crosses half way, and
//! one perspective, with one spread of the ink, is fitted to them. Coordinates are on pixel EDGES, as quirc's corners are.

use crate::lens::Glass;
use crate::imcore::{f64_of, usize_of};

pub struct Fit {
    /// the four corners, from the top left, clockwise
    pub pts: [f64; 8],
    /// how many borders the fit rests on
    pub edges: usize,
    /// the standard error of the least certain corner, in pixels
    pub sigma: f64,
}

/// eight numbers of the perspective, and the spread
const N: usize = 9;

const SQUARE: [[f64; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];

struct Persp {
    h: [f64; 8],
}

impl Persp {
    fn at(&self, u: f64, v: f64) -> [f64; 3] {
        let h = &self.h;
        let d = h[6] * u + h[7] * v + 1.0;
        [(h[0] * u + h[1] * v + h[2]) / d, (h[3] * u + h[4] * v + h[5]) / d, d]
    }
}

/// Solves a x = b by elimination with pivoting; None when a is singular.
fn solve<const M: usize>(mut a: [[f64; M]; M], mut b: [f64; M]) -> Option<[f64; M]> {
    for k in 0..M {
        let mut p = k;
        for r in k + 1..M {
            if a[r][k].abs() > a[p][k].abs() {
                p = r;
            }
        }
        if a[p][k].abs() < 1e-12 {
            return None;
        }
        a.swap(k, p);
        b.swap(k, p);
        let top = a[k];
        for r in k + 1..M {
            let f = a[r][k] / top[k];
            if f == 0.0 {
                continue;
            }
            for c in k..M {
                a[r][c] -= f * top[c];
            }
            b[r] -= f * b[k];
        }
    }
    for i in (0..M).rev() {
        let mut s = b[i];
        for c in i + 1..M {
            s -= a[i][c] * b[c];
        }
        b[i] = s / a[i][i];
    }
    Some(b)
}

fn from_corners(c: &[f64; 8]) -> Option<Persp> {
    let mut a = [[0.0f64; 8]; 8];
    let mut b = [0.0f64; 8];
    for (k, s) in SQUARE.iter().enumerate() {
        let (u, v) = (s[0], s[1]);
        let (x, y) = (c[2 * k], c[2 * k + 1]);
        a[2 * k] = [u, v, 1.0, 0.0, 0.0, 0.0, -u * x, -v * x];
        a[2 * k + 1] = [0.0, 0.0, 0.0, u, v, 1.0, -u * y, -v * y];
        b[2 * k] = x;
        b[2 * k + 1] = y;
    }
    solve(a, b).map(|h| Persp { h })
}

/// The gray picture, read about the middle of the code.
struct Pic<'a> {
    g: &'a [u8],
    w: usize,
    h: usize,
    ox: f64,
    oy: f64,
    /// the lens the picture was taken through: the fit is then in the straight picture
    glass: Option<&'a Glass>,
}

impl Pic<'_> {
    /// The brightness at a point, between pixel centres by straight lines; None outside the picture.
    fn at(&self, x: f64, y: f64) -> Option<f64> {
        let mut fx = x + self.ox - 0.5;
        let mut fy = y + self.oy - 0.5;
        if let Some(g) = self.glass {
            [fx, fy] = g.bent(fx, fy)?;
        }
        if !(fx >= 0.0 && fy >= 0.0) || fx > f64_of(self.w - 1) || fy > f64_of(self.h - 1) {
            return None;
        }
        let x0 = usize_of(fx.trunc());
        let y0 = usize_of(fy.trunc());
        let x1 = (x0 + 1).min(self.w - 1);
        let y1 = (y0 + 1).min(self.h - 1);
        let ax = fx - f64_of(x0);
        let ay = fy - f64_of(y0);
        let a = f64::from(self.g[y0 * self.w + x0]);
        let b = f64::from(self.g[y0 * self.w + x1]);
        let c = f64::from(self.g[y1 * self.w + x0]);
        let d = f64::from(self.g[y1 * self.w + x1]);
        Some((a * (1.0 - ax) + b * ax) * (1.0 - ay) + (c * (1.0 - ax) + d * ax) * ay)
    }
}

/// The squares of a code, `n` a side, one bit each; what lies outside is the quiet zone, light.
struct Squares<'a> {
    bits: &'a [u8],
    n: usize,
}

impl Squares<'_> {
    fn dark(&self, r: usize, c: usize) -> bool {
        let i = r * self.n + c;
        self.bits.get(i >> 3).is_some_and(|b| b & (1 << (i & 7)) != 0)
    }
    /// The squares before and after a grid line, at a place along it.
    fn beside(&self, upright: bool, line: usize, pos: usize) -> (bool, bool) {
        let one = |l: usize| if upright { self.dark(pos, l) } else { self.dark(l, pos) };
        (line > 0 && one(line - 1), line < self.n && one(line))
    }
}

/// The half-way brightness around each square, and the contrast there: from the mean of the dark and the mean of the
/// light squares within three squares of it.
fn levels(pic: &Pic, p: &Persp, sq: &Squares, out: &mut [[f64; 2]], sums: &mut [[f64; 4]]) {
    let n = sq.n;
    let nf = f64_of(n);
    let w = n + 1;
    for i in 0..w {
        sums[i] = [0.0; 4];
        sums[i * w] = [0.0; 4];
    }
    for r in 0..n {
        for c in 0..n {
            let q = p.at((f64_of(c) + 0.5) / nf * 2.0 - 1.0, (f64_of(r) + 0.5) / nf * 2.0 - 1.0);
            let v = match pic.at(q[0], q[1]) {
                Some(g) if sq.dark(r, c) => [g, 1.0, 0.0, 0.0],
                Some(g) => [0.0, 0.0, g, 1.0],
                None => [0.0; 4],
            };
            for k in 0..4 {
                sums[(r + 1) * w + c + 1][k] = v[k] + sums[r * w + c + 1][k] + sums[(r + 1) * w + c][k] - sums[r * w + c][k];
            }
        }
    }
    for r in 0..n {
        for c in 0..n {
            let (r0, c0) = (r.saturating_sub(3), c.saturating_sub(3));
            let (r1, c1) = (n.min(r + 4), n.min(c + 4));
            let mut s = [0.0f64; 4];
            for (k, x) in s.iter_mut().enumerate() {
                *x = sums[r1 * w + c1][k] - sums[r0 * w + c1][k] - sums[r1 * w + c0][k] + sums[r0 * w + c0][k];
            }
            out[r * n + c] =
                if s[1] > 0.0 && s[3] > 0.0 { [f64::midpoint(s[0] / s[1], s[2] / s[3]), s[2] / s[3] - s[0] / s[1]] } else { [0.0, 0.0] };
        }
    }
}

struct Border {
    row: [f64; N],
    d: f64,
}

impl Border {
    fn gap(&self, x: &[f64; N]) -> f64 {
        let mut e = self.d;
        for i in 0..N {
            e -= self.row[i] * x[i];
        }
        e
    }
}

/// One border as it is looked for.
struct Look {
    gx: f64,
    gy: f64,
    upright: bool,
    dark_first: bool,
    level: f64,
    win: f64,
}

/// Where along its own normal the brightness crosses the level from dark to light, nearest to where it is expected.
fn measure(pic: &Pic, p: &Persp, n: usize, l: &Look) -> Option<Border> {
    let nf = f64_of(n);
    let u = l.gx / nf * 2.0 - 1.0;
    let v = l.gy / nf * 2.0 - 1.0;
    let q = p.at(u, v);
    let dd = q[2];
    let h = &p.h;
    let k = 2.0 / nf / dd;
    let du = [(h[0] - q[0] * h[6]) * k, (h[3] - q[1] * h[6]) * k];
    let dv = [(h[1] - q[0] * h[7]) * k, (h[4] - q[1] * h[7]) * k];
    let (along, across) = if l.upright { (dv, du) } else { (du, dv) };
    let len = (along[0] * along[0] + along[1] * along[1]).sqrt();
    if len.is_nan() || len <= 0.5 {
        return None;
    }
    let mut nx = -along[1] / len;
    let mut ny = along[0] / len;
    let mut m = nx * across[0] + ny * across[1];
    if m < 0.0 {
        nx = -nx;
        ny = -ny;
        m = -m;
    }
    if m.is_nan() || m <= 0.8 {
        return None;
    }
    if !l.dark_first {
        nx = -nx;
        ny = -ny;
    }
    let reach = l.win * m;
    let count = usize_of((2.0 * reach / 0.25).ceil().min(400.0));
    let step = 2.0 * reach / f64_of(count);
    let mut best: Option<f64> = None;
    let mut before = pic.at(q[0] - reach * nx, q[1] - reach * ny)?;
    for i in 1..=count {
        let t = -reach + step * f64_of(i);
        let now = pic.at(q[0] + t * nx, q[1] + t * ny)?;
        if before < l.level && now >= l.level {
            let at = t - step * (now - l.level) / (now - before);
            if best.is_none_or(|b| at.abs() < b.abs()) {
                best = Some(at);
            }
        }
        before = now;
    }
    let away = -(nx * q[0] + ny * q[1]);
    Some(Border {
        d: best?,
        row: [nx * u / dd, nx * v / dd, nx / dd, ny * u / dd, ny * v / dd, ny / dd, away * u / dd, away * v / dd, 1.0],
    })
}

/// What the weighted fit of the borders answers: the step, its normal matrix, the borders used and their squared gaps.
struct Step {
    x: [f64; N],
    normal: [[f64; N]; N],
    used: usize,
    sum2: f64,
}

/// Tukey's weights about the present fit, a few times: a border that is hidden or misread loses its say.
fn settle(list: &[Border], gaps: &mut Vec<f64>, module: f64) -> Option<Step> {
    let mut s = Step { x: [0.0; N], normal: [[0.0; N]; N], used: 0, sum2: 0.0 };
    for inner in 0..5 {
        gaps.clear();
        gaps.extend(list.iter().map(|b| b.gap(&s.x).abs()));
        gaps.sort_by(f64::total_cmp);
        let scale = (1.4826 * gaps[gaps.len() / 2]).max(0.01);
        let far = if inner == 0 { (4.7 * scale).max(0.6 * module) } else { 4.7 * scale };
        let mut a = [[0.0f64; N]; N];
        let mut r = [0.0f64; N];
        s.used = 0;
        s.sum2 = 0.0;
        for b in list {
            let e = b.gap(&s.x);
            if e.abs() >= far {
                continue;
            }
            let z = 1.0 - (e / far) * (e / far);
            let wt = z * z;
            s.used += 1;
            s.sum2 += e * e;
            for i in 0..N {
                r[i] += wt * b.row[i] * b.d;
                for j in 0..N {
                    a[i][j] += wt * b.row[i] * b.row[j];
                }
            }
        }
        if s.used < 40 {
            return None;
        }
        s.normal = a;
        s.x = solve(a, r)?;
    }
    Some(s)
}

/// The standard error of the least certain corner, from the borders' scatter.
fn least_certain(p: &Persp, now: &[f64; 8], normal: &[[f64; N]; N], rms: f64) -> Option<f64> {
    let mut worst = 0.0f64;
    for (k, s) in SQUARE.iter().enumerate() {
        let dd = p.h[6] * s[0] + p.h[7] * s[1] + 1.0;
        let (u, v) = (s[0] / dd, s[1] / dd);
        let mut var2 = 0.0f64;
        for axis in 0..2 {
            let mut g = [0.0f64; N];
            g[3 * axis] = u;
            g[3 * axis + 1] = v;
            g[3 * axis + 2] = 1.0 / dd;
            g[6] = -now[2 * k + axis] * u;
            g[7] = -now[2 * k + axis] * v;
            let x = solve(*normal, g)?;
            for i in 0..N {
                var2 += g[i] * x[i];
            }
        }
        worst = worst.max(var2.sqrt() * rms);
    }
    Some(worst)
}

/// The place of a decoded code whose squares are `bits` (quirc's `cell_bitmap`, `n` squares a side), starting from the
/// corners quirc gave. None when the borders do not agree on a place near them; the caller then keeps what it had.
pub fn fit(gray: &[u8], w: usize, h: usize, n: usize, bits: &[u8], start: &[f64; 8], glass: Option<&Glass>) -> Option<Fit> {
    if n < 21 || w < 2 || h < 2 {
        return None;
    }
    let mut pic = Pic { g: gray, w, h, ox: 0.0, oy: 0.0, glass };
    for k in 0..4 {
        pic.ox += start[2 * k] / 4.0;
        pic.oy += start[2 * k + 1] / 4.0;
    }
    let mut c = *start;
    for k in 0..4 {
        c[2 * k] -= pic.ox;
        c[2 * k + 1] -= pic.oy;
    }
    let mut p = from_corners(&c)?;
    let sq = Squares { bits, n };
    let mut round = 0.0f64;
    for k in 0..4 {
        round += stz_zmath::hypot(c[2 * k] - c[(2 * k + 2) % 8], c[2 * k + 1] - c[(2 * k + 3) % 8]);
    }
    let module = round / 4.0 / f64_of(n);
    if module.is_nan() || module <= 1.0 {
        return None;
    }
    // a long side of a large square is read at several places; a very large code is read at every few borders
    let reads = usize_of((module / 3.0).floor().clamp(1.0, 4.0));
    let skip = 1 + n * n * reads / 8000;

    let mut lv = crate::image::try_vec(n * n, [0.0f64; 2])?;
    let mut sums = crate::image::try_vec((n + 1) * (n + 1), [0.0f64; 4])?;
    let mut list: Vec<Border> = Vec::new();
    let mut gaps: Vec<f64> = Vec::new();
    let mut result: Option<Fit> = None;
    let mut rms_last = 0.0f64;
    for it in 0..12 {
        levels(&pic, &p, &sq, &mut lv, &mut sums);
        list.clear();
        let win = if it < 4 { 0.95 } else { 0.6 };
        let mut tried = 0usize;
        let mut turn = 0usize;
        for upright in [true, false] {
            for line in 0..=n {
                for pos in 0..n {
                    let (first, second) = sq.beside(upright, line, pos);
                    if first == second {
                        continue;
                    }
                    turn += 1;
                    if turn % skip != 0 {
                        continue;
                    }
                    let near = line.min(n - 1);
                    let level = if upright { lv[pos * n + near] } else { lv[near * n + pos] };
                    if level[1] < 12.0 {
                        continue;
                    }
                    for k in 0..reads {
                        let f = f64_of(pos) + (f64_of(k) + 0.5) / f64_of(reads);
                        let g = f64_of(line);
                        tried += 1;
                        let (gx, gy) = if upright { (g, f) } else { (f, g) };
                        let look = Look { gx, gy, upright, dark_first: first, level: level[0], win };
                        list.extend(measure(&pic, &p, n, &look));
                    }
                }
            }
        }
        if list.len() < 40 || list.len() * 2 < tried {
            return None;
        }
        let s = settle(&list, &mut gaps, module)?;
        for i in 0..8 {
            p.h[i] += s.x[i];
        }
        let mut moved = 0.0f64;
        let mut now = [0.0f64; 8];
        for (k, z) in SQUARE.iter().enumerate() {
            let q = p.at(z[0], z[1]);
            if q[2].is_nan() || q[2] <= 0.0 {
                return None;
            }
            now[2 * k] = q[0];
            now[2 * k + 1] = q[1];
            let far = stz_zmath::hypot(q[0] - c[2 * k], q[1] - c[2 * k + 1]);
            if far.is_nan() {
                return None;
            }
            moved = moved.max(far);
        }
        if moved >= 2.0 * module + 1.0 {
            return None;
        }
        if it < 4 || s.used * 10 < list.len() * 6 {
            continue;
        }
        let rms = (s.sum2 / f64_of(s.used - N)).sqrt();
        let sigma = least_certain(&p, &now, &s.normal, rms)?;
        for k in 0..4 {
            now[2 * k] += pic.ox;
            now[2 * k + 1] += pic.oy;
        }
        let step = result.as_ref().map(|b| (0..8).fold(0.0f64, |m, i| m.max((b.pts[i] - now[i]).abs())));
        result = Some(Fit { pts: now, edges: s.used, sigma });
        rms_last = rms;
        if step.is_some_and(|x| x < 0.0005) {
            break;
        }
    }
    if rms_last > 0.25 * module { None } else { result }
}
