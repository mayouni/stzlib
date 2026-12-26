//! A shape thinned to its centre line, and the line followed as curves (IM10, REQ-05 item 5). Ported from
//! engine/src/thin.zig, whose header says the two answers and the rules; the same operations in the same order.

use crate::image::{Image, OUT_OF_MEMORY, gray_of, try_vec, with};
use crate::imcore::{f64_of, f64_of_i, usize_of};

type Pt = [f64; 2];

const NONE: usize = usize::MAX;
/// The most line ends at one crossing whose pairs are looked for; where more meet, each line ends there.
const MOST_ENDS: usize = 8;
const HALF_TURN: f64 = 0.5;

/// A gray plane and the shape's lines, with a border of one pixel that is not shape.
struct Field {
    w: usize,
    h: usize,
    gray: Vec<u8>,
    on: Vec<bool>,
}

impl Field {
    fn of(im: &Image) -> Option<Field> {
        let w = im.wu() + 2;
        let h = im.hu() + 2;
        let mut gray = try_vec(w.checked_mul(h)?, 0u8)?;
        let mut on = try_vec(w * h, false)?;
        for y in 0..im.hu() {
            for x in 0..im.wu() {
                let g = gray_of(im, y * im.wu() + x);
                let i = (y + 1) * w + x + 1;
                gray[i] = g;
                on[i] = g > 127;
            }
        }
        Some(Field { w, h, gray, on })
    }

    /// The pixel around i in direction k; a line's pixel always has one, for the border is never shape.
    fn step(&self, i: usize, k: usize) -> usize {
        match k {
            0 => i - self.w,
            1 => i - self.w + 1,
            2 => i + 1,
            3 => i + self.w + 1,
            4 => i + self.w,
            5 => i + self.w - 1,
            6 => i - 1,
            _ => i - self.w - 1,
        }
    }

    /// The eight pixels around i, from the one above and clockwise.
    fn ring(&self, i: usize) -> [bool; 8] {
        std::array::from_fn(|k| self.on[self.step(i, k)])
    }

    fn degree(&self, i: usize) -> usize {
        self.ring(i).iter().filter(|&&x| x).count()
    }

    fn at(&self, i: usize) -> Pt {
        [f64_of(i % self.w), f64_of(i / self.w)]
    }

    /// The gray at a place between pixels, by the four around it; 0 outside.
    fn level(&self, p: Pt) -> f64 {
        let wide = f64_of(self.w - 1);
        let high = f64_of(self.h - 1);
        if !(p[0] >= 0.0 && p[1] >= 0.0 && p[0] < wide && p[1] < high) {
            return 0.0;
        }
        let fx = p[0] - p[0].floor();
        let fy = p[1] - p[1].floor();
        let i = usize_of(p[1].floor()) * self.w + usize_of(p[0].floor());
        let g = |j: usize| f64::from(self.gray[j]);
        let a = g(i) * (1.0 - fx) + g(i + 1) * fx;
        let b = g(i + self.w) * (1.0 - fx) + g(i + self.w + 1) * fx;
        a * (1.0 - fy) + b * fy
    }

    /// How far the nearest pixel that is not shape lies from pixel i: the shape's half width there.
    fn half_width(&self, i: usize) -> f64 {
        let signed = |v: usize| i64::try_from(v).unwrap_or(i64::MAX);
        let (x, y, w, h) = (signed(i % self.w), signed(i / self.w), signed(self.w), signed(self.h));
        let mut best = i64::MAX;
        let mut r: i64 = 1;
        while r * r < best {
            for d in -r..=r {
                for (qx, qy) in [(d, -r), (d, r), (-r, d), (r, d)] {
                    let (nx, ny) = (x + qx, y + qy);
                    let off = nx < 0
                        || ny < 0
                        || nx >= w
                        || ny >= h
                        || usize::try_from(ny * w + nx).is_ok_and(|j| self.gray[j] < 128);
                    if off {
                        best = best.min(qx * qx + qy * qy);
                    }
                }
            }
            r += 1;
        }
        f64_of_i(best).sqrt()
    }
}

/// Guo and Hall's rule for one pixel in one of the two half steps.
fn goes(p: [bool; 8], second: bool) -> bool {
    let [n, ne, e, se, s, sw, w, nw] = p;
    let count = |v: [bool; 4]| v.iter().filter(|&&x| x).count();
    let c = count([!n && (ne || e), !e && (se || s), !s && (sw || w), !w && (nw || n)]);
    if c != 1 {
        return false;
    }
    let a = count([nw || n, ne || e, se || s, sw || w]);
    let b = count([n || ne, e || se, s || sw, w || nw]);
    let least = a.min(b);
    if !(2..=3).contains(&least) {
        return false;
    }
    if second { !((s || sw || !nw) && w) } else { !((n || ne || !se) && e) }
}

/// Both half steps, turn about, until neither takes a pixel away. A pixel is asked again only when one of its eight has
/// gone since that half step last asked it.
fn thin_field(f: &mut Field) -> Option<()> {
    let mut asked = try_vec(f.on.len(), [false; 2])?;
    let mut todo: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
    for i in 0..f.on.len() {
        if !f.on[i] || f.degree(i) == 8 {
            continue;
        }
        asked[i] = [true; 2];
        todo[0].push(i);
        todo[1].push(i);
    }
    let mut half = 0;
    while !(todo[0].is_empty() && todo[1].is_empty()) {
        let asks = std::mem::take(&mut todo[half]);
        let mut now = Vec::new();
        for i in asks {
            asked[i][half] = false;
            if f.on[i] && goes(f.ring(i), half == 1) {
                now.push(i);
            }
        }
        for &i in &now {
            f.on[i] = false;
        }
        for &i in &now {
            for k in 0..8 {
                let j = f.step(i, k);
                if !f.on[j] {
                    continue;
                }
                for (s, t) in todo.iter_mut().enumerate() {
                    if !asked[j][s] {
                        asked[j][s] = true;
                        t.push(j);
                    }
                }
            }
        }
        half = 1 - half;
    }
    Some(())
}

/// The shape of a picture as lines one pixel wide: a one-channel picture, 255 on the lines and 0 elsewhere.
pub fn thin(id: i64) -> i64 {
    with(|s| s.op(id, |im| thinned(im).ok_or_else(|| String::from(OUT_OF_MEMORY))))
}

fn thinned(im: &Image) -> Option<(u32, u32, u8, Vec<u8>)> {
    let mut f = Field::of(im)?;
    thin_field(&mut f)?;
    let mut out = try_vec(im.wu() * im.hu(), 0u8)?;
    for y in 0..im.hu() {
        for x in 0..im.wu() {
            if f.on[(y + 1) * f.w + x + 1] {
                out[y * im.wu() + x] = 255;
            }
        }
    }
    Some((im.w, im.h, 1, out))
}

/// One place of a curve: x and y counted from 0 at the first pixel's centre, and the shape's width there.
pub type Place = [f64; 3];

pub struct Curve {
    pub closed: bool,
    pub places: Vec<Place>,
}

/// A run of line pixels between two ends; an end is a crossing (its number) or NONE.
struct Branch {
    px: Vec<usize>,
    from: usize,
    to: usize,
    half: f64,
    dead: bool,
    ring: bool,
}

impl Branch {
    fn end(&self, last: bool) -> usize {
        if last { self.to } else { self.from }
    }

    /// The pixel s steps from end e.
    fn pixel_from(&self, e: usize, s: usize) -> usize {
        self.px[if e % 2 == 1 { self.px.len() - 1 - s } else { s }]
    }
}

struct Crossing {
    at: Pt,
    n: f64,
    half: f64,
    into: usize,
    first: usize,
    last: usize,
}

/// Takes away the pixels a line one pixel wide does not need, the corners of its staircase.
fn trim(f: &mut Field) {
    for i in 0..f.on.len() {
        if !f.on[i] {
            continue;
        }
        let p = f.ring(i);
        let n = p.iter().filter(|&&x| x).count();
        if n < 2 {
            continue;
        }
        let groups = [0usize, 2, 4, 6].iter().filter(|&&k| !p[k] && (p[k + 1] || p[(k + 2) % 8])).count();
        if groups == 1 && n <= 3 {
            f.on[i] = false;
        }
    }
}

struct Net<'a> {
    f: &'a Field,
    owner: Vec<usize>,
    seen: Vec<bool>,
    branches: Vec<Branch>,
    crossings: Vec<Crossing>,
    next: Vec<usize>,
}

impl Net<'_> {
    /// The crossing k has become.
    fn root(&self, k: usize) -> usize {
        let mut i = k;
        while self.crossings[i].into != i {
            i = self.crossings[i].into;
        }
        i
    }

    /// The same, the way there shortened for the next to ask.
    fn root_short(&mut self, k: usize) -> usize {
        let mut i = k;
        while self.crossings[i].into != i {
            let up = self.crossings[self.crossings[i].into].into;
            self.crossings[i].into = up;
            i = up;
        }
        i
    }

    /// Hangs every branch end on its crossing.
    fn hang(&mut self) {
        self.next = vec![NONE; self.branches.len() * 2];
        for (i, b) in self.branches.iter().enumerate() {
            for last in [false, true] {
                let k = b.end(last);
                if k == NONE {
                    continue;
                }
                let x = &mut self.crossings[k];
                let e = end_of(i, last);
                if x.last == NONE {
                    x.first = e;
                } else {
                    self.next[x.last] = e;
                }
                x.last = e;
            }
        }
    }

    /// The pixels where three lines or more meet, those that touch as one crossing.
    fn find_crossings(&mut self) {
        let mut todo: Vec<usize> = Vec::new();
        for first in 0..self.f.on.len() {
            if !self.f.on[first] || self.owner[first] != NONE || self.f.degree(first) < 3 {
                continue;
            }
            let k = self.crossings.len();
            let mut sum: Pt = [0.0, 0.0];
            let mut count = 0.0;
            let mut half = 0.0f64;
            self.owner[first] = k;
            todo.push(first);
            while let Some(i) = todo.pop() {
                let q = self.f.at(i);
                sum[0] += q[0];
                sum[1] += q[1];
                count += 1.0;
                half = half.max(self.f.half_width(i));
                for d in 0..8 {
                    let j = self.f.step(i, d);
                    if !self.f.on[j] || self.owner[j] != NONE || self.f.degree(j) < 3 {
                        continue;
                    }
                    self.owner[j] = k;
                    todo.push(j);
                }
            }
            self.crossings.push(Crossing {
                at: [sum[0] / count, sum[1] / count],
                n: count,
                half,
                into: k,
                first: NONE,
                last: NONE,
            });
        }
    }

    /// Walks from pixel `first` until the line ends or meets a crossing.
    fn walk(&mut self, first: usize, from: usize, ring: bool) {
        let mut px: Vec<usize> = Vec::new();
        let mut i = first;
        let mut to = NONE;
        loop {
            self.seen[i] = true;
            px.push(i);
            let mut next = NONE;
            let mut meets = NONE;
            for d in 0..8 {
                let j = self.f.step(i, d);
                if !self.f.on[j] {
                    continue;
                }
                if self.owner[j] != NONE {
                    // the crossing it came from counts again only once the line has left it
                    if self.owner[j] != from || px.len() > 2 {
                        meets = self.owner[j];
                    }
                } else if !self.seen[j] && next == NONE {
                    next = j;
                }
            }
            if meets != NONE {
                to = meets;
                break;
            }
            if next == NONE {
                break;
            }
            i = next;
        }
        let half = median(px.iter().map(|&i| self.f.half_width(i)).collect());
        self.branches.push(Branch { px, from, to, half, dead: false, ring });
    }

    fn find_branches(&mut self) {
        let n = self.f.on.len();
        for i in 0..n {
            if !self.f.on[i] || self.owner[i] == NONE {
                continue;
            }
            for d in 0..8 {
                let j = self.f.step(i, d);
                if self.f.on[j] && self.owner[j] == NONE && !self.seen[j] {
                    self.walk(j, self.owner[i], false);
                }
            }
        }
        for i in 0..n {
            if self.f.on[i] && self.owner[i] == NONE && !self.seen[i] && self.f.degree(i) == 1 {
                self.walk(i, NONE, false);
            }
        }
        for i in 0..n {
            if self.f.on[i] && self.owner[i] == NONE && !self.seen[i] && self.f.degree(i) != 0 {
                self.walk(i, NONE, true);
            }
        }
    }

    /// Takes away what the shape's outline adds to its middle: a free end into a corner of it, which lies the square root
    /// of two half widths from the crossing, and the bridge between the two halves of one crossing.
    fn clean(&mut self) {
        self.hang();
        for i in 0..self.branches.len() {
            let b = &self.branches[i];
            if b.ring || (b.from == NONE) == (b.to == NONE) {
                continue;
            }
            let k = if b.from == NONE { b.to } else { b.from };
            if self.length_of(b) <= 1.5 * self.crossings[k].half {
                self.branches[i].dead = true;
            }
        }
        for i in 0..self.branches.len() {
            let Some((p, q)) = self.between(i) else { continue };
            let half = self.crossings[p].half.max(self.crossings[q].half);
            if self.length_of(&self.branches[i]) > 2.0 * half {
                continue;
            }
            self.merge(i, p, q, half);
        }
        // two lines that cross at a small angle are one shape for a while: the bridge is then longer
        for i in 0..self.branches.len() {
            let Some((p, q)) = self.between(i) else { continue };
            if p == q || !self.shared(i, p, q) {
                continue;
            }
            let px = &self.branches[i].px;
            let middle = self.f.at(px[px.len() / 2]);
            let half = self.crossings[p].half.max(self.crossings[q].half);
            self.merge(i, p, q, half);
            self.crossings[p].at = middle;
        }
    }

    /// The two crossings a live branch lies between.
    fn between(&mut self, i: usize) -> Option<(usize, usize)> {
        let (dead, from, to) = (self.branches[i].dead, self.branches[i].from, self.branches[i].to);
        if dead || from == NONE || to == NONE {
            return None;
        }
        Some((self.root_short(from), self.root_short(to)))
    }

    fn merge(&mut self, i: usize, p: usize, q: usize, half: f64) {
        self.branches[i].dead = true;
        if p == q {
            return;
        }
        let (yat, yn, yfirst, ylast) =
            (self.crossings[q].at, self.crossings[q].n, self.crossings[q].first, self.crossings[q].last);
        self.crossings[q].into = p;
        let x = &mut self.crossings[p];
        let all = x.n + yn;
        x.at = [(x.at[0] * x.n + yat[0] * yn) / all, (x.at[1] * x.n + yat[1] * yn) / all];
        x.n = all;
        x.half = half;
        if yfirst == NONE {
            return;
        }
        if x.last == NONE {
            x.first = yfirst;
        } else {
            self.next[x.last] = yfirst;
        }
        x.last = ylast;
    }

    /// The live branch ends at crossing k, but for those of branch `but`; no more than MOST_ENDS + 1 of them.
    fn ends_at(&self, k: usize, but: usize) -> Vec<usize> {
        let mut ends = Vec::new();
        let mut e = self.crossings[k].first;
        while e != NONE && ends.len() <= MOST_ENDS {
            if e / 2 != but && !self.branches[e / 2].dead {
                ends.push(e);
            }
            e = self.next[e];
        }
        ends.sort_unstable();
        ends
    }

    /// Whether branch i is the stretch two crossing lines have in common: at each of its ends two others leave, both of
    /// them going on from it and not from each other, and it is about as long as their width and their angle make it.
    fn shared(&self, i: usize, p: usize, q: usize) -> bool {
        let mut expected = 0.0;
        for (k, last) in [(p, false), (q, true)] {
            let ends = self.ends_at(k, i);
            let &[g, h] = ends.as_slice() else { return false };
            let own = self.branches[g / 2].half;
            let d = self.leaving(&self.branches[i], last, own, 3.0 * own);
            let a = self.leaving(&self.branches[g / 2], g % 2 == 1, own, 5.0 * own);
            let c = self.leaving(&self.branches[h / 2], h % 2 == 1, own, 5.0 * own);
            if dot(d, a) > -HALF_TURN.sqrt() || dot(d, c) > -HALF_TURN.sqrt() || dot(a, c) < 0.0 {
                return false;
            }
            // two bands of half width h that part at an angle t are clear of each other h / sin(t/2) from where they cross
            let parting = ((1.0 - dot(a, c)) / 2.0).max(0.0).sqrt();
            if parting < 0.05 {
                return false;
            }
            expected += own / parting;
        }
        self.length_of(&self.branches[i]) <= 1.5 * expected
    }

    /// For each branch end at a crossing, how far from the crossing its line is again apart from all the others there.
    fn clearings(&self) -> Vec<f64> {
        let mut clear = vec![0.0; self.branches.len() * 2];
        for (k, x) in self.crossings.iter().enumerate() {
            if x.into != k {
                continue;
            }
            let ends = self.ends_at(k, NONE);
            if ends.len() > MOST_ENDS {
                continue;
            }
            for &e in &ends {
                let b = &self.branches[e / 2];
                let least = 2.2 * b.half;
                let most = usize_of((24.0 * b.half).ceil());
                let mut s = 0;
                while s + 1 < b.px.len() && s < most {
                    let p = self.f.at(b.pixel_from(e, s));
                    if apart(p, x.at) >= b.half && self.alone(p, e, &ends, least, most) {
                        break;
                    }
                    s += 1;
                }
                clear[e] = apart(self.f.at(b.pixel_from(e, s)), x.at);
            }
        }
        clear
    }

    fn alone(&self, p: Pt, e: usize, ends: &[usize], least: f64, most: usize) -> bool {
        ends.iter().filter(|&&g| g != e).all(|&g| {
            let c = &self.branches[g / 2];
            (0..c.px.len().min(most)).all(|t| !(apart(p, self.f.at(c.pixel_from(g, t))) < least))
        })
    }

    /// Whether a branch end is the shape's own: no crossing, or one where nothing else is left.
    fn loose(&self, e: usize) -> bool {
        let k = self.branches[e / 2].end(e % 2 == 1);
        k == NONE || self.ends_at(self.root(k), NONE).len() == 1
    }

    fn length_of(&self, b: &Branch) -> f64 {
        let mut sum = 0.0;
        for w in b.px.windows(2) {
            sum += apart(self.f.at(w[1]), self.f.at(w[0]));
        }
        sum
    }

    /// The way a branch leaves its crossing, seen from `near` to `far` pixels out, or as near that as its length allows.
    fn leaving(&self, b: &Branch, last: bool, near: f64, far: f64) -> Pt {
        let len = b.px.len();
        let from = usize_of(near.ceil()).min((len - 1) / 2);
        let to = (usize_of(far.ceil()) + 2).min(len - 1);
        let i = if last { len - 1 - from } else { from };
        let j = if last { len - 1 - to } else { to };
        let a = if i == j { self.crossings[self.root(b.end(last))].at } else { self.f.at(b.px[i]) };
        let c = self.f.at(b.px[j]);
        let d = apart(a, c);
        if d == 0.0 {
            return [0.0, 0.0];
        }
        [(c[0] - a[0]) / d, (c[1] - a[1]) / d]
    }

    /// Which branch end goes on into which. Two ends alone at a crossing are one line, whatever the turn.
    fn pair_up(&self, clear: &[f64]) -> Vec<usize> {
        let mut mate = vec![NONE; self.branches.len() * 2];
        for (k, x) in self.crossings.iter().enumerate() {
            if x.into != k {
                continue;
            }
            let v = self.ends_at(k, NONE);
            if let &[a, b] = v.as_slice() {
                mate[a] = b;
                mate[b] = a;
            }
            if v.len() < 3 || v.len() > MOST_ENDS {
                continue;
            }
            let out: Vec<Leaver> = v
                .iter()
                .map(|&e| {
                    let b = &self.branches[e / 2];
                    let mut at = 0;
                    while at + 1 < b.px.len() && apart(self.f.at(b.pixel_from(e, at)), x.at) < clear[e] {
                        at += 1;
                    }
                    at = at.min((b.px.len() - 1) / 2);
                    let from = f64_of(at);
                    Leaver {
                        p: self.f.at(b.pixel_from(e, at)),
                        d: self.leaving(b, e % 2 == 1, from, from + 2.0 * x.half),
                    }
                })
                .collect();
            let mut s = Pairing {
                cost: [[None; MOST_ENDS]; MOST_ENDS],
                n: v.len(),
                now: [NONE; MOST_ENDS],
                best: [NONE; MOST_ENDS],
                pairs: 0,
                turn: 0.0,
            };
            for i in 0..v.len() {
                for j in i + 1..v.len() {
                    s.cost[i][j] = turn_of(&out[i], &out[j]);
                }
            }
            s.look(0, 0, 0.0);
            for (i, &e) in v.iter().enumerate() {
                if s.best[i] != NONE {
                    mate[e] = v[s.best[i]];
                }
            }
        }
        mate
    }

    /// Adds a branch's pixels, but for those that are not yet clear of the others at a crossing it goes on through.
    fn add_branch(&self, line: &mut Vec<Raw>, index: usize, backwards: bool, clear: &[f64], mate: &[usize]) {
        let b = &self.branches[index];
        let len = b.px.len();
        for s in 0..len {
            let p = self.f.at(b.px[if backwards { len - 1 - s } else { s }]);
            let inside = [false, true].iter().any(|&last| {
                let k = b.end(last);
                let e = end_of(index, last);
                k != NONE && mate[e] != NONE && apart(p, self.crossings[self.root(k)].at) < clear[e]
            });
            if !inside {
                line.push(Raw { p, seen: true });
            }
        }
    }
}

fn dot(a: Pt, b: Pt) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn apart(a: Pt, b: Pt) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

/// One end of a branch, as a number: twice the branch, plus one for its last pixel.
fn end_of(b: usize, last: bool) -> usize {
    b * 2 + usize::from(last)
}

/// An end that leaves a crossing: where it is clear of the others, and which way it goes on from there.
struct Leaver {
    p: Pt,
    d: Pt,
}

/// How much a line must turn to come in by a and go out by b: the two angles its straight middle makes with them, squared
/// and added; None when either is past 45 degrees.
fn turn_of(a: &Leaver, b: &Leaver) -> Option<f64> {
    let l = apart(a.p, b.p);
    if l == 0.0 {
        return None;
    }
    let m = [(b.p[0] - a.p[0]) / l, (b.p[1] - a.p[1]) / l];
    let c1 = -dot(m, a.d);
    let c2 = dot(m, b.d);
    if c1 < HALF_TURN.sqrt() || c2 < HALF_TURN.sqrt() {
        return None;
    }
    Some(4.0 - 2.0 * c1 - 2.0 * c2)
}

/// The pairing of the ends at one crossing that joins the most of them and, of those, turns the least.
struct Pairing {
    cost: [[Option<f64>; MOST_ENDS]; MOST_ENDS],
    n: usize,
    now: [usize; MOST_ENDS],
    best: [usize; MOST_ENDS],
    pairs: usize,
    turn: f64,
}

impl Pairing {
    fn look(&mut self, first: usize, pairs: usize, turn: f64) {
        let mut i = first;
        while i < self.n && self.now[i] != NONE {
            i += 1;
        }
        if i >= self.n {
            if pairs > self.pairs || (pairs == self.pairs && pairs > 0 && turn < self.turn) {
                self.best = self.now;
                self.pairs = pairs;
                self.turn = turn;
            }
            return;
        }
        for j in i + 1..self.n {
            if self.now[j] != NONE {
                continue;
            }
            let Some(c) = self.cost[i][j] else { continue };
            self.now[i] = j;
            self.now[j] = i;
            self.look(i + 1, pairs + 1, turn + c);
            self.now[i] = NONE;
            self.now[j] = NONE;
        }
        self.look(i + 1, pairs, turn);
    }
}

/// A place of the line being made: where it is, and whether it was seen or stands for a stretch inside a crossing.
#[derive(Clone, Copy)]
struct Raw {
    p: Pt,
    seen: bool,
}

/// Fills a gap between two places by the curve that leaves and arrives in the line's own directions, a place a pixel.
fn bridge(line: &[Raw], i: usize, j: usize, reach: usize, out: &mut Vec<Raw>, closed: bool) {
    let a = line[i].p;
    let b = line[j].p;
    let gap = apart(a, b);
    if gap <= 1.5 {
        return;
    }
    let len = line.len();
    let first = if i >= reach {
        i - reach
    } else if closed {
        (i + len - reach % len) % len
    } else {
        0
    };
    let last = if j + reach < len {
        j + reach
    } else if closed {
        (j + reach) % len
    } else {
        len - 1
    };
    let p = line[first].p;
    let q = line[last].p;
    let mut ta = [b[0] - a[0], b[1] - a[1]];
    let mut tb = ta;
    let dp = apart(p, a);
    let dq = apart(q, b);
    if dp > 0.0 {
        ta = [(a[0] - p[0]) / dp * gap, (a[1] - p[1]) / dp * gap];
    }
    if dq > 0.0 {
        tb = [(q[0] - b[0]) / dq * gap, (q[1] - b[1]) / dq * gap];
    }
    let steps = usize_of(gap.round()).max(2);
    for s in 1..steps {
        let t = f64_of(s) / f64_of(steps);
        let h1 = (1.0 + 2.0 * t) * (1.0 - t) * (1.0 - t);
        let h2 = t * (1.0 - t) * (1.0 - t);
        let h3 = t * t * (3.0 - 2.0 * t);
        let h4 = t * t * (t - 1.0);
        let on = |c: usize| h1 * a[c] + h2 * ta[c] + h3 * b[c] + h4 * tb[c];
        out.push(Raw { p: [on(0), on(1)], seen: false });
    }
}

fn joined(line: &[Raw], reach: usize, closed: bool) -> Vec<Raw> {
    let mut out = Vec::new();
    let len = line.len();
    for i in 0..len {
        out.push(line[i]);
        if i + 1 < len {
            bridge(line, i, i + 1, reach, &mut out, closed);
        } else if closed && len > 2 {
            bridge(line, i, 0, reach, &mut out, true);
        }
    }
    out
}

/// The place `off` steps along from i: round again on a closed line, None past the end of an open one.
fn along(i: usize, off: i64, len: usize, closed: bool) -> Option<usize> {
    let j = i64::try_from(i).ok()? + off;
    let l = i64::try_from(len).ok()?;
    if closed {
        return usize::try_from(j.rem_euclid(l)).ok();
    }
    usize::try_from(j).ok().filter(|&j| j < len)
}

/// The direction of the line at i, by the straight line of least squares through the places `reach` to either side, not
/// past the line's end nor over a gap in it.
fn heading(line: &[Raw], i: usize, reach: i64, closed: bool) -> Pt {
    let place = |off: i64| along(i, off, line.len(), closed).map(|j| line[j].p);
    let run = |way: i64| {
        let mut n = 0i64;
        while n < reach {
            match (place(way * n), place(way * (n + 1))) {
                (Some(a), Some(b)) if !(apart(b, a) > 3.0) => n += 1,
                _ => break,
            }
        }
        way * n
    };
    let (from, to) = (run(-1), run(1));
    let n = f64_of_i(to - from + 1);
    let mid = f64_of_i(from + to) / 2.0;
    let mut sum = [0.0, 0.0];
    for p in (from..=to).filter_map(place) {
        sum[0] += p[0];
        sum[1] += p[1];
    }
    let mut d = [0.0, 0.0];
    for off in from..=to {
        let Some(p) = place(off) else { continue };
        let t = f64_of_i(off) - mid;
        d[0] += t * (p[0] - sum[0] / n);
        d[1] += t * (p[1] - sum[1] / n);
    }
    let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if l == 0.0 {
        return [1.0, 0.0];
    }
    [d[0] / l, d[1] / l]
}

/// How far from p, going along d, the shape ends: None when it does not within `most`.
fn edge_from(f: &Field, p: Pt, d: Pt, most: f64) -> Option<f64> {
    const STEP: f64 = 0.25;
    let mut before = f.level(p);
    if before < 127.5 {
        return None;
    }
    let mut t = STEP;
    while t <= most {
        let now = f.level([p[0] + d[0] * t, p[1] + d[1] * t]);
        if now < 127.5 {
            return Some(t - STEP * (127.5 - now) / (before - now));
        }
        before = now;
        t += STEP;
    }
    None
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_unstable_by(f64::total_cmp);
    v[v.len() / 2]
}

/// A small whole f64 as an i64.
fn whole(v: f64) -> i64 {
    i64::try_from(usize_of(v)).unwrap_or(0)
}

/// Moves each place that was seen to the middle of the shape across the line there, and measures the width; 0 where the
/// cut does not end.
fn to_middle(f: &Field, line: &mut [Raw], half: f64, closed: bool) -> Vec<f64> {
    let reach = whole((half * 1.5).ceil().max(3.0));
    let most = 3.0 * half + 2.0;
    let mut width = Vec::with_capacity(line.len());
    let mut moved = Vec::with_capacity(line.len());
    for (i, q) in line.iter().enumerate() {
        let mut to = q.p;
        let mut wide = 0.0;
        if q.seen {
            let d = heading(line, i, reach, closed);
            let side = [-d[1], d[0]];
            if let Some(a) = edge_from(f, q.p, side, most)
                && let Some(b) = edge_from(f, q.p, [-side[0], -side[1]], most)
            {
                let m = (a - b) / 2.0;
                to = [q.p[0] + side[0] * m, q.p[1] + side[1] * m];
                wide = a + b;
            }
        }
        moved.push(to);
        width.push(wide);
    }
    for (q, m) in line.iter_mut().zip(moved) {
        q.p = m;
    }
    width
}

/// The places of a line without gaps, each in the middle of the shape and smoothed, with the width there.
fn centre(f: &Field, line: &mut [Raw], half: f64, closed: bool, free: [bool; 2]) -> Vec<Place> {
    let len = line.len();
    let width = to_middle(f, line, half, closed);
    let seen: Vec<f64> = width.iter().copied().filter(|&x| x > 0.0).collect();
    let usual = if seen.is_empty() { 2.0 * half } else { median(seen) };
    // the staircase left in the places is taken out by a mean over a few of them, fewer towards an open end
    let soft = whole(half.round().clamp(2.0, 4.0));
    let mut out: Vec<Place> = Vec::with_capacity(len);
    for i in 0..len {
        let mut r = soft;
        if !closed {
            r = r.min(i64::try_from(i.min(len - 1 - i)).unwrap_or(soft));
        }
        let mut sum = [0.0, 0.0];
        let mut n = 0.0;
        for j in (-r..=r).filter_map(|off| along(i, off, len, closed)) {
            sum[0] += line[j].p[0];
            sum[1] += line[j].p[1];
            n += 1.0;
        }
        out.push([sum[0] / n, sum[1] / n, if width[i] > 0.0 { width[i] } else { usual }]);
    }
    if !closed {
        if free[1] {
            out.reverse();
            at_tip(f, &mut out, half);
            out.reverse();
        }
        if free[0] {
            at_tip(f, &mut out, half);
        }
    }
    // the border of one pixel is taken off again
    for q in &mut out {
        q[0] -= 1.0;
        q[1] -= 1.0;
    }
    out
}

/// Sets the first place where a round tip has its centre: half a width inside the shape's end.
fn at_tip(f: &Field, out: &mut Vec<Place>, half: f64) {
    let far = usize_of((2.0 * half).ceil().max(4.0)).min(out.len() - 1);
    let a = [out[0][0], out[0][1]];
    let b = [out[far][0], out[far][1]];
    let l = apart(a, b);
    if l == 0.0 {
        return;
    }
    let d = [(a[0] - b[0]) / l, (a[1] - b[1]) / l];
    let Some(more) = edge_from(f, a, d, 3.0 * half + 2.0) else { return };
    let wide = out[far][2];
    let go = more - wide / 2.0;
    let tip = [a[0] + d[0] * go, a[1] + d[1] * go, wide];
    if go >= 0.0 {
        if go > 0.25 {
            out.insert(0, tip);
        }
        return;
    }
    let mut k = 0;
    while k < far && -go > (a[0] - out[k][0]) * d[0] + (a[1] - out[k][1]) * d[1] {
        k += 1;
    }
    if k == 0 {
        return;
    }
    out[k - 1] = tip;
    out.drain(..k - 1);
}

/// What one line of raw places gives: nothing when it is shorter than it is wide, for that is a spot and not a curve.
fn finish(f: &Field, raw: &mut [Raw], half: f64, closed: bool, free: [bool; 2]) -> Option<Curve> {
    if raw.len() < 2 {
        return None;
    }
    // the middle first, so that a stretch filled in starts from it
    to_middle(f, raw, half, closed);
    let mut line = joined(raw, usize_of((2.0 * half).ceil().max(3.0)), closed);
    let mut long = 0.0;
    for w in line.windows(2) {
        long += apart(w[1].p, w[0].p);
    }
    if long < 2.0 * half {
        return None;
    }
    Some(Curve { closed, places: centre(f, &mut line, half, closed, free) })
}

fn follow(f: &mut Field) -> Option<Vec<Curve>> {
    thin_field(f)?;
    trim(f);
    let n = f.on.len();
    let f = &*f;
    let mut net = Net {
        f,
        owner: try_vec(n, NONE)?,
        seen: try_vec(n, false)?,
        branches: Vec::new(),
        crossings: Vec::new(),
        next: Vec::new(),
    };
    net.find_crossings();
    net.find_branches();
    net.clean();
    let clear = net.clearings();
    let mate = net.pair_up(&clear);

    let mut list = Vec::new();
    let mut used = vec![false; net.branches.len()];
    // first the lines with an end, each from its end; what is left goes round
    for round in [false, true] {
        for (first, b) in net.branches.iter().enumerate() {
            if b.dead || used[first] {
                continue;
            }
            let mut at = end_of(first, false);
            if !round && !b.ring {
                if mate[at] != NONE {
                    at = end_of(first, true);
                }
                if mate[at] != NONE {
                    continue;
                }
            }
            let mut raw = Vec::new();
            let mut widths = Vec::new();
            let mut closed = b.ring;
            let mut free = [net.loose(at), false];
            loop {
                let k = at / 2;
                used[k] = true;
                let backwards = at % 2 == 1;
                net.add_branch(&mut raw, k, backwards, &clear, &mate);
                widths.push(net.branches[k].half);
                if b.ring {
                    break;
                }
                let out = end_of(k, !backwards);
                free[1] = net.loose(out);
                let next = mate[out];
                if next == NONE {
                    break;
                }
                if used[next / 2] {
                    closed = true;
                    break;
                }
                at = next;
            }
            list.extend(finish(f, &mut raw, median(widths), closed, free));
        }
    }
    Some(list)
}

/// The curves of the shape in a picture; None, with the reason said, when there is no answer.
pub fn curves(id: i64) -> Option<Vec<Curve>> {
    with(|s| {
        let Some(im) = s.images.get(id) else {
            s.fail("image: no such image");
            return None;
        };
        let found = Field::of(im).and_then(|mut f| follow(&mut f));
        if found.is_none() {
            s.fail(OUT_OF_MEMORY);
        }
        found
    })
}
