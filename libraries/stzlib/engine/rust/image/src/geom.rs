//! The image plane's geometry, ported from engine/src/image_geom.zig and the point-text reader of
//! ring_bridge_image.zig (stzlib 9f08c4dec): warps, the matrices that drive them, contours (OpenCV's border following,
//! RETR_EXTERNAL), Douglas-Peucker, the convex hull and the minimum-area rectangle.
//!
//! Points cross as text, "x y;x y;...", each number read as Zig's std.fmt.parseFloat reads it (and 0 when it cannot):
//! that reader is ported here, its grammar and its hexadecimal conversion, so a point text means the same number in
//! both libraries.

use crate::image::{Made, OUT_OF_MEMORY, gray_of, round8, try_vec, with};
use crate::imcore;
use crate::zmath;

// ------------------------------------------------------------------ matrices

/// Solves A x = b (n x n, row-major) by Gaussian elimination with partial pivoting; false when A is singular.
fn solve(n: usize, a: &mut [f64], b: &mut [f64]) -> bool {
    for col in 0..n {
        let mut piv = col;
        for r in col + 1..n {
            if a[r * n + col].abs() > a[piv * n + col].abs() {
                piv = r;
            }
        }
        if a[piv * n + col].abs() < 1e-12 {
            return false;
        }
        if piv != col {
            for k in 0..n {
                a.swap(col * n + k, piv * n + k);
            }
            b.swap(col, piv);
        }
        for r in col + 1..n {
            let f = a[r * n + col] / a[col * n + col];
            for k in col..n {
                a[r * n + k] -= f * a[col * n + k];
            }
            b[r] -= f * b[col];
        }
    }
    let mut i = n;
    while i > 0 {
        i -= 1;
        let mut s = b[i];
        for k in i + 1..n {
            s -= a[i * n + k] * b[k];
        }
        b[i] = s / a[i * n + i];
    }
    true
}

/// cv2.getPerspectiveTransform: the homography (m[8] = 1) taking four src points onto four dst points.
pub fn perspective_from(src: &[[f64; 2]], dst: &[[f64; 2]]) -> Option<[f64; 9]> {
    let mut a = [0.0f64; 64];
    let mut b = [0.0f64; 8];
    for i in 0..4 {
        let (x, y, u, v) = (src[i][0], src[i][1], dst[i][0], dst[i][1]);
        let r0 = i * 8;
        let r1 = (i + 4) * 8;
        a[r0..r0 + 8].copy_from_slice(&[x, y, 1.0, 0.0, 0.0, 0.0, -x * u, -y * u]);
        a[r1..r1 + 8].copy_from_slice(&[0.0, 0.0, 0.0, x, y, 1.0, -x * v, -y * v]);
        b[i] = u;
        b[i + 4] = v;
    }
    if !solve(8, &mut a, &mut b) {
        return None;
    }
    let mut m = [0.0f64; 9];
    m[..8].copy_from_slice(&b);
    m[8] = 1.0;
    Some(m)
}

/// cv2.getAffineTransform: the 2x3 matrix (a 3x3 with last row 0 0 1) taking three src points onto three dst points.
pub fn affine_from(src: &[[f64; 2]], dst: &[[f64; 2]]) -> Option<[f64; 9]> {
    let mut a = [0.0f64; 36];
    let mut b = [0.0f64; 6];
    for i in 0..3 {
        let r0 = i * 6;
        let r1 = (i + 3) * 6;
        a[r0..r0 + 6].copy_from_slice(&[src[i][0], src[i][1], 1.0, 0.0, 0.0, 0.0]);
        a[r1..r1 + 6].copy_from_slice(&[0.0, 0.0, 0.0, src[i][0], src[i][1], 1.0]);
        b[i] = dst[i][0];
        b[i + 3] = dst[i][1];
    }
    if !solve(6, &mut a, &mut b) {
        return None;
    }
    Some([b[0], b[1], b[2], b[3], b[4], b[5], 0.0, 0.0, 1.0])
}

/// cv2.getRotationMatrix2D(centre, angle, scale): degrees, positive counter-clockwise on screen.
pub fn rotation_matrix(cx: f64, cy: f64, deg: f64, scale: f64) -> [f64; 9] {
    let a = deg * std::f64::consts::PI / 180.0;
    let al = scale * zmath::cos(a);
    let be = scale * zmath::sin(a);
    [al, be, (1.0 - al) * cx - be * cy, -be, al, be * cx + (1.0 - al) * cy, 0.0, 0.0, 1.0]
}

fn invert3(m: [f64; 9]) -> Option<[f64; 9]> {
    let [a, b, c, d, e, f, g, h, i] = m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if det.abs() < 1e-15 {
        return None;
    }
    let r = 1.0 / det;
    Some([
        (e * i - f * h) * r,
        (c * h - b * i) * r,
        (b * f - c * e) * r,
        (f * g - d * i) * r,
        (a * i - c * g) * r,
        (c * d - a * f) * r,
        (d * h - e * g) * r,
        (b * g - a * h) * r,
        (a * e - b * d) * r,
    ])
}

// ------------------------------------------------------------------ warps

pub fn tap(im: &crate::image::Image, x: i64, y: i64, k: usize, fill: u8) -> f64 {
    if x < 0 || y < 0 || x >= i64::from(im.w) || y >= i64::from(im.h) {
        return f64::from(fill);
    }
    let (xu, yu) = (usize::try_from(x).unwrap_or(0), usize::try_from(y).unwrap_or(0));
    f64::from(im.px[(yu * im.wu() + xu) * im.cu() + k])
}

/// (image, perspective, dw, dh, fill, m0..m8) -> the warped image (cv2.warpAffine / warpPerspective, INTER_LINEAR,
/// BORDER_CONSTANT with `fill`; the forward matrix inverted; continuous source positions). A target whose size passes
/// 64 bits is out of memory (the Zig stops the host).
#[allow(clippy::too_many_arguments)]
pub fn warp(
    id: i64,
    perspective: f64,
    dw: u32,
    dh: u32,
    fill: u32,
    m0: f64,
    m1: f64,
    m2: f64,
    m3: f64,
    m4: f64,
    m5: f64,
    m6: f64,
    m7: f64,
    m8: f64,
) -> i64 {
    let perspective = perspective != 0.0;
    let fill = u8::try_from(fill.min(255)).unwrap_or(255);
    let mut mfwd = [m0, m1, m2, m3, m4, m5, m6, m7, m8];
    with(|s| {
        s.op(id, |im| -> Made {
            if dw == 0 || dh == 0 {
                return Err(String::from("image: a warp needs a target size"));
            }
            if !perspective {
                mfwd[6] = 0.0;
                mfwd[7] = 0.0;
                mfwd[8] = 1.0;
            }
            let mm = invert3(mfwd).ok_or_else(|| String::from("image: the warp matrix is singular"))?;
            let c = im.cu();
            let mut out = crate::image::new_blank(dw, dh, im.c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let wf = f64::from(im.w);
            let hf = f64::from(im.h);
            let (dwu, dhu) = (usize::try_from(dw).unwrap_or(0), usize::try_from(dh).unwrap_or(0));
            for y in 0..dhu {
                let fy = imcore::f64_of(y);
                for x in 0..dwu {
                    let fx = imcore::f64_of(x);
                    let mut xs = mm[0] * fx + mm[1] * fy + mm[2];
                    let mut ys = mm[3] * fx + mm[4] * fy + mm[5];
                    if perspective {
                        let w = mm[6] * fx + mm[7] * fy + mm[8];
                        if w == 0.0 {
                            xs = -1e9;
                            ys = -1e9;
                        } else {
                            xs /= w;
                            ys /= w;
                        }
                    }
                    let o = (y * dwu + x) * c;
                    if !(xs > -2.0 && ys > -2.0 && xs < wf + 1.0 && ys < hf + 1.0) {
                        out[o..o + c].fill(fill);
                        continue;
                    }
                    let x0f = xs.floor();
                    let y0f = ys.floor();
                    let ax = xs - x0f;
                    let ay = ys - y0f;
                    let ix = stz_seam::exact_i64(x0f).unwrap_or(-2);
                    let iy = stz_seam::exact_i64(y0f).unwrap_or(-2);
                    for k in 0..c {
                        let p00 = tap(im, ix, iy, k, fill);
                        let p10 = tap(im, ix + 1, iy, k, fill);
                        let p01 = tap(im, ix, iy + 1, k, fill);
                        let p11 = tap(im, ix + 1, iy + 1, k, fill);
                        let v = (p00 * (1.0 - ax) + p10 * ax) * (1.0 - ay) + (p01 * (1.0 - ax) + p11 * ax) * ay;
                        out[o + k] = round8(v);
                    }
                }
            }
            Ok((dw, dh, im.c, out))
        })
    })
}

// ------------------------------------------------------------------ contours

// OpenCV's chain codes: 0 E, 1 NE, 2 N, 3 NW, 4 W, 5 SW, 6 S, 7 SE (y down)
const DX: [i64; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
const DY: [i64; 8] = [0, -1, -1, -1, 0, 1, 1, 1];

/// The OUTER contours of the nonzero pixels (cv2.findContours, RETR_EXTERNAL), each a list of (x, y), 0-based; with
/// `simple`, only the points where the chain turns. None for no image.
pub fn contours(id: i64, simple: f64) -> Option<Vec<Vec<[i64; 2]>>> {
    let simple = simple != 0.0;
    with(|s| {
        let im = s.images.get(id)?;
        let w = im.wu() + 2;
        let h = im.hu() + 2;
        let mut f = try_vec(w.checked_mul(h)?, 0u8)?;
        for y in 0..im.hu() {
            for x in 0..im.wu() {
                if gray_of(im, y * im.wu() + x) != 0 {
                    f[(y + 1) * w + x + 1] = 1;
                }
            }
        }
        let mut outside = try_vec(w * h, 0u8)?;
        let mut stack: Vec<usize> = vec![0];
        outside[0] = 1;
        let (wi, hi) = (i64::try_from(w).ok()?, i64::try_from(h).ok()?);
        while let Some(p) = stack.pop() {
            let px = i64::try_from(p % w).ok()?;
            let py = i64::try_from(p / w).ok()?;
            for d in [[-1i64, 0], [1, 0], [0, -1], [0, 1]] {
                let nx = px + d[0];
                let ny = py + d[1];
                if nx < 0 || ny < 0 || nx >= wi || ny >= hi {
                    continue;
                }
                let q = usize::try_from(ny).ok()? * w + usize::try_from(nx).ok()?;
                if f[q] == 0 && outside[q] == 0 {
                    outside[q] = 1;
                    stack.try_reserve(1).ok()?;
                    stack.push(q);
                }
            }
        }
        let mut seen = try_vec(w * h, 0u8)?;
        let mut out: Vec<Vec<[i64; 2]>> = Vec::new();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let p = y * w + x;
                if f[p] == 0 || seen[p] != 0 {
                    continue;
                }
                let mut external = false;
                stack.push(p);
                seen[p] = 1;
                while let Some(q) = stack.pop() {
                    let qx = i64::try_from(q % w).ok()?;
                    let qy = i64::try_from(q / w).ok()?;
                    if outside[q - 1] != 0 || outside[q + 1] != 0 || outside[q - w] != 0 || outside[q + w] != 0 {
                        external = true;
                    }
                    for sd in 0..8 {
                        let nq = usize::try_from(qy + DY[sd]).ok()? * w + usize::try_from(qx + DX[sd]).ok()?;
                        if f[nq] != 0 && seen[nq] == 0 {
                            seen[nq] = 1;
                            stack.try_reserve(1).ok()?;
                            stack.push(nq);
                        }
                    }
                }
                if !external {
                    continue;
                }
                out.push(trace_outer(&f, w, x, y, simple)?);
            }
        }
        Some(out)
    })
}

/// icvFetchContour for an outer border starting at (x0, y0), whose left neighbour is background; points in IMAGE
/// coordinates (the frame removed).
fn trace_outer(f: &[u8], w: usize, x0: usize, y0: usize, simple: bool) -> Option<Vec<[i64; 2]>> {
    let at = |x: i64, y: i64| -> u8 {
        let (xu, yu) = (usize::try_from(x).unwrap_or(0), usize::try_from(y).unwrap_or(0));
        f[yu * w + xu]
    };
    let mut pts: Vec<[i64; 2]> = Vec::new();
    let sx = i64::try_from(x0).ok()?;
    let sy = i64::try_from(y0).ok()?;
    let mut s: usize = 4;
    let s_end0: usize = 4;
    let mut found = false;
    loop {
        s = (s + 7) & 7;
        if at(sx + DX[s], sy + DY[s]) != 0 {
            found = true;
            break;
        }
        if s == s_end0 {
            break;
        }
    }
    if !found {
        pts.push([sx - 1, sy - 1]);
        return Some(pts);
    }
    let x1 = sx + DX[s];
    let y1 = sy + DY[s];
    let (mut x3, mut y3) = (sx, sy);
    let mut prev_s = s ^ 4;
    let (mut ptx, mut pty) = (sx, sy);
    loop {
        let s_end = s;
        let (mut x4, mut y4);
        loop {
            s = (s + 1) & 7;
            x4 = x3 + DX[s];
            y4 = y3 + DY[s];
            if at(x4, y4) != 0 {
                break;
            }
            if s == s_end {
                break;
            }
        }
        if !simple || s != prev_s {
            pts.try_reserve(1).ok()?;
            pts.push([ptx - 1, pty - 1]);
            prev_s = s;
        }
        ptx += DX[s];
        pty += DY[s];
        if x4 == sx && y4 == sy && x3 == x1 && y3 == y1 {
            break;
        }
        x3 = x4;
        y3 = y4;
        s = (s + 4) & 7;
    }
    Some(pts)
}

// ------------------------------------------------------------------ polygons

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let l2 = dx * dx + dy * dy;
    if l2 == 0.0 {
        return ((p[0] - a[0]) * (p[0] - a[0]) + (p[1] - a[1]) * (p[1] - a[1])).sqrt();
    }
    (dy * (p[0] - a[0]) - dx * (p[1] - a[1])).abs() / l2.sqrt()
}

/// Douglas-Peucker on the span lo..hi of the ring: the Zig's recursion, run from a stack of spans (each span's choice
/// depends on the span alone, so the kept set is the same; a long ring cannot exhaust the native stack).
fn dp(pts: &[[f64; 2]], lo0: usize, hi0: usize, eps: f64, keep: &mut [bool]) {
    let mut work: Vec<(usize, usize)> = vec![(lo0, hi0)];
    while let Some((lo, hi)) = work.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let mut best: f64 = -1.0;
        let mut at = lo;
        for i in lo + 1..hi {
            let d = seg_dist(pts[i], pts[lo], pts[hi]);
            if d > best {
                best = d;
                at = i;
            }
        }
        if best > eps {
            keep[at] = true;
            work.push((at, hi));
            work.push((lo, at));
        }
    }
}

/// Douglas-Peucker on a CLOSED polygon (cv2.approxPolyDP(closed=True)): split at the first point and the point farthest
/// from it, each half simplified to `eps`; the kept vertices in order.
pub fn approx_poly(src: &[[f64; 2]], eps: f64) -> Option<Vec<[f64; 2]>> {
    let n = src.len();
    if n < 3 {
        return Some(src.to_vec());
    }
    let mut far: usize = 0;
    let mut fd: f64 = -1.0;
    for (i, p) in src.iter().enumerate() {
        let d = (p[0] - src[0][0]) * (p[0] - src[0][0]) + (p[1] - src[0][1]) * (p[1] - src[0][1]);
        if d > fd {
            fd = d;
            far = i;
        }
    }
    let mut ring: Vec<[f64; 2]> = Vec::new();
    ring.try_reserve_exact(n + 1).ok()?;
    ring.extend_from_slice(src);
    ring.push(src[0]);
    let mut keep = try_vec(n + 1, false)?;
    keep[0] = true;
    keep[far] = true;
    dp(&ring, 0, far, eps, &mut keep);
    dp(&ring, far, n, eps, &mut keep);
    Some((0..n).filter(|&i| keep[i]).map(|i| src[i]).collect())
}

fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn less_pt(a: &[f64; 2], b: &[f64; 2]) -> bool {
    a[0] < b[0] || (a[0] == b[0] && a[1] < b[1])
}

/// The convex hull (Andrew's monotone chain), collinear points dropped; None when a coordinate is not a number (the
/// Zig sorts points that have no order, and its answer is whatever its sort leaves).
pub fn convex_hull(src: &[[f64; 2]]) -> Option<Vec<[f64; 2]>> {
    if src.iter().any(|p| p[0].is_nan() || p[1].is_nan()) {
        return None;
    }
    let mut p: Vec<[f64; 2]> = src.to_vec();
    // a stable sort, as Zig's std.mem.sort is; with no NaN the order is total
    p.sort_by(|a, b| {
        if less_pt(a, b) {
            std::cmp::Ordering::Less
        } else if less_pt(b, a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    let n = p.len();
    if n < 3 {
        return Some(p);
    }
    let mut h = try_vec(2 * n, [0.0f64; 2])?;
    let mut k: usize = 0;
    for &q in &p {
        while k >= 2 && cross(h[k - 2], h[k - 1], q) <= 0.0 {
            k -= 1;
        }
        h[k] = q;
        k += 1;
    }
    let t = k + 1;
    let mut i = n - 1;
    while i > 0 {
        i -= 1;
        while k >= t && cross(h[k - 2], h[k - 1], p[i]) <= 0.0 {
            k -= 1;
        }
        h[k] = p[i];
        k += 1;
    }
    h.truncate(k - 1);
    Some(h)
}

/// The minimum-area enclosing rectangle over the hull: its four corners and its area. No box (no point, or a
/// coordinate that is not finite, where the Zig answers corners it never wrote) is four corners at 0 and an area of 0.
pub fn min_area_rect(src: &[[f64; 2]]) -> ([[f64; 2]; 4], f64) {
    let none = ([[0.0f64; 2]; 4], 0.0);
    if src.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
        return none;
    }
    let Some(hp) = convex_hull(src) else { return none };
    if hp.is_empty() {
        return none;
    }
    if hp.len() == 1 {
        return ([hp[0]; 4], 0.0);
    }
    let mut best = f64::INFINITY;
    let mut boxed: Option<[[f64; 2]; 4]> = None;
    for i in 0..hp.len() {
        let a = hp[i];
        let b = hp[(i + 1) % hp.len()];
        let mut ux = b[0] - a[0];
        let mut uy = b[1] - a[1];
        let l = (ux * ux + uy * uy).sqrt();
        if l == 0.0 {
            continue;
        }
        ux /= l;
        uy /= l;
        let (mut lo_u, mut hi_u, mut lo_v, mut hi_v) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for q in &hp {
            let du = (q[0] - a[0]) * ux + (q[1] - a[1]) * uy;
            let dv = -(q[0] - a[0]) * uy + (q[1] - a[1]) * ux;
            lo_u = lo_u.min(du);
            hi_u = hi_u.max(du);
            lo_v = lo_v.min(dv);
            hi_v = hi_v.max(dv);
        }
        let area = (hi_u - lo_u) * (hi_v - lo_v);
        if area < best {
            best = area;
            let corner = |u: f64, v: f64| -> [f64; 2] { [a[0] + u * ux - v * uy, a[1] + u * uy + v * ux] };
            boxed = Some([corner(lo_u, lo_v), corner(hi_u, lo_v), corner(hi_u, hi_v), corner(lo_u, hi_v)]);
        }
    }
    match boxed {
        Some(b) => (b, best),
        None => none,
    }
}

// ------------------------------------------------------------------ the point text

/// "x y;x y;..." -> the points: items split at ';', each item's numbers split at spaces and commas, the first two read
/// (a third ends the item), a number Zig's parseFloat cannot read is 0, an item with fewer than two numbers is dropped.
pub fn points_of(arg: &[u8]) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for item in arg.split(|&b| b == b';') {
        let mut p = [0.0f64; 2];
        let mut n: usize = 0;
        for num in item.split(|&b| b == b' ' || b == b',').filter(|t| !t.is_empty()) {
            if n >= 2 {
                break;
            }
            p[n] = zig_parse_f64(num).unwrap_or(0.0);
            n += 1;
        }
        if n >= 2 {
            out.push(p);
        }
    }
    out
}

/// Zig 0.15's std.fmt.parseFloat(f64, s): an optional sign, then a decimal number (digits, an optional point, at least
/// one digit, an optional e/E exponent), a hexadecimal one (0x, hex digits, an optional point, an optional p/P
/// exponent), or inf, infinity, nan in any case; '_' between digits; the whole text consumed.
pub fn zig_parse_f64(s: &[u8]) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let negative = s[0] == b'-';
    let body = if s[0] == b'-' || s[0] == b'+' { &s[1..] } else { s };
    if body.is_empty() {
        return None;
    }
    let number = if body.len() >= 2 && body[0] == b'0' && body[1].eq_ignore_ascii_case(&b'x') {
        parse_hex(&body[2..], negative)
    } else {
        parse_decimal(body, negative)
    };
    if number.is_some() {
        return number;
    }
    inf_or_nan(body, negative)
}

fn inf_or_nan(s: &[u8], negative: bool) -> Option<f64> {
    let lower: Vec<u8> = s.iter().map(u8::to_ascii_lowercase).collect();
    if lower == b"inf" || lower == b"infinity" {
        return Some(if negative { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    if lower == b"nan" {
        return Some(f64::NAN);
    }
    None
}

fn is_digit(c: u8, base: u32) -> bool {
    if base == 16 { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }
}

/// parse.zig's validUnderscores: every '_' lies between two digits.
fn valid_underscores(s: &[u8], base: u32) -> bool {
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'_' {
            if i == 0 || i + 1 == s.len() {
                return false;
            }
            if !is_digit(s[i - 1], base) || !is_digit(s[i + 1], base) {
                return false;
            }
            i += 1;
        }
        i += 1;
    }
    true
}

/// FloatStream: a position, and the underscores skipped.
struct Stream<'a> {
    s: &'a [u8],
    off: usize,
    under: usize,
}

impl Stream<'_> {
    fn first(&self) -> Option<u8> {
        self.s.get(self.off).copied()
    }
    fn true_off(&self) -> usize {
        self.off - self.under
    }
    /// scanDigit: the next digit's value, skipping underscores.
    fn digit(&mut self, base: u32) -> Option<u32> {
        loop {
            let c = self.first()?;
            if c == b'_' {
                self.off += 1;
                self.under += 1;
                continue;
            }
            let v = char::from(c).to_digit(base)?;
            if base == 10 && !c.is_ascii_digit() {
                return None;
            }
            self.off += 1;
            return Some(v);
        }
    }
    /// parseScientific: an optional sign and decimal digits, the value saturating before it could overflow.
    fn scientific(&mut self) -> Option<i64> {
        let mut e: i64 = 0;
        let mut neg = false;
        if let Some(c) = self.first() {
            neg = c == b'-';
            if c == b'-' || c == b'+' {
                self.off += 1;
            }
        }
        if !self.first().is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        while let Some(d) = self.digit(10) {
            if e < 0x1000_0000 {
                e = 10 * e + i64::from(d);
            }
        }
        Some(if neg { -e } else { e })
    }
}

/// A decimal number by Zig's grammar, its value correctly rounded (as Zig's Eisel-Lemire and slow paths give it); the
/// exponent saturated as Zig's parseScientific saturates it.
fn parse_decimal(s: &[u8], negative: bool) -> Option<f64> {
    let mut st = Stream { s, off: 0, under: 0 };
    let mut int_digits = String::new();
    while let Some(d) = st.digit(10) {
        int_digits.push(char::from_digit(d, 10)?);
    }
    let mut frac_digits = String::new();
    if st.first() == Some(b'.') {
        st.off += 1;
        while let Some(d) = st.digit(10) {
            frac_digits.push(char::from_digit(d, 10)?);
        }
    }
    if int_digits.is_empty() && frac_digits.is_empty() {
        return None;
    }
    let mut exp: i64 = 0;
    if st.first().is_some_and(|c| c | 0x20 == b'e') {
        st.off += 1;
        exp = st.scientific()?;
    }
    if st.off != s.len() {
        return None;
    }
    if st.under > 0 && !valid_underscores(s, 10) {
        return None;
    }
    let text = format!(
        "{}{}.{}e{}",
        if negative { "-" } else { "" },
        if int_digits.is_empty() { "0" } else { &int_digits },
        if frac_digits.is_empty() { "0" } else { &frac_digits },
        exp
    );
    text.parse::<f64>().ok()
}

/// A hexadecimal number, read and converted as parse.zig's parsePartialNumberBase(16) and convert_hex.zig do,
/// including their limits (a mantissa of at most 10^15 when the digits run past sixteen).
fn parse_hex(s: &[u8], negative: bool) -> Option<f64> {
    let mut st = Stream { s, off: 0, under: 0 };
    let mut mantissa: u64 = 0;
    while let Some(d) = st.digit(16) {
        mantissa = mantissa.wrapping_mul(16).wrapping_add(u64::from(d));
    }
    let int_end = st.true_off();
    let mut n_digits = i64::try_from(st.true_off()).ok()?;
    let mut exponent: i64 = 0;
    if st.first() == Some(b'.') {
        st.off += 1;
        let marker = st.true_off();
        while let Some(d) = st.digit(16) {
            mantissa = mantissa.wrapping_mul(16).wrapping_add(u64::from(d));
        }
        let after = i64::try_from(st.true_off() - marker).ok()?;
        exponent = -after;
        n_digits += after;
    }
    exponent *= 4;
    if n_digits == 0 {
        return None;
    }
    let mut exp_number: i64 = 0;
    if st.first().is_some_and(|c| c | 0x20 == b'p') {
        st.off += 1;
        exp_number = st.scientific()?;
        exponent += exp_number;
    }
    if st.off != s.len() {
        return None;
    }
    if st.under > 0 && !valid_underscores(s, 16) {
        return None;
    }
    let mut many_digits = false;
    if n_digits > 16 {
        n_digits -= 16;
        let mut rs = Stream { s, off: 0, under: 0 };
        while let Some(c) = rs.first() {
            if c != b'0' && c != b'.' && c != b'_' {
                break;
            }
            if c == b'_' {
                rs.under += 1;
            } else {
                n_digits -= i64::from(c.saturating_sub(b'0' - 1));
            }
            rs.off += 1;
        }
        if n_digits > 0 {
            many_digits = true;
            mantissa = 0;
            let mut rs = Stream { s, off: 0, under: 0 };
            // tryParseNDigits: while the mantissa is below min_n_digit_int(16), which is 10^15 (a power of ten even here)
            const MIN16: u64 = 1_000_000_000_000_000;
            let take = |rs: &mut Stream, m: &mut u64| {
                while *m < MIN16 {
                    match rs.digit(16) {
                        Some(d) => *m = m.wrapping_mul(16).wrapping_add(u64::from(d)),
                        None => break,
                    }
                }
            };
            take(&mut rs, &mut mantissa);
            exponent = if mantissa >= MIN16 {
                i64::try_from(int_end).ok()? - i64::try_from(rs.true_off()).ok()?
            } else {
                rs.off += 1;
                let marker = rs.true_off();
                take(&mut rs, &mut mantissa);
                i64::try_from(marker).ok()? - i64::try_from(rs.true_off()).ok()?
            };
            exponent *= 4;
            exponent += exp_number;
        }
    }
    Some(convert_hex(mantissa, exponent, negative, many_digits))
}

/// convert_hex.zig for f64.
fn convert_hex(mantissa0: u64, exponent0: i64, negative: bool, many_digits: bool) -> f64 {
    const MAX_EXP: i64 = 1023;
    const MIN_EXP: i64 = -1022;
    const MANT_BITS: u32 = 52;
    const FRAC_BITS: u32 = 52;
    const EXP_BIAS: i64 = MIN_EXP - 1;
    let mut m = mantissa0;
    let mut e = exponent0;
    if m == 0 {
        return if negative { -0.0 } else { 0.0 };
    }
    e += i64::from(FRAC_BITS);
    while m != 0 && m >> (MANT_BITS + 2) == 0 {
        m <<= 1;
        e -= 1;
    }
    if many_digits {
        m |= 1;
    }
    while m >> (1 + FRAC_BITS + 2) != 0 {
        m = (m >> 1) | (m & 1);
        e += 1;
    }
    while m > 1 && e < MIN_EXP - 2 {
        m = (m >> 1) | (m & 1);
        e += 1;
    }
    let mut round = m & 3;
    m >>= 2;
    round |= m & 1;
    e += 2;
    if round == 3 {
        m += 1;
        if m == 1u64 << (1 + FRAC_BITS) {
            m >>= 1;
            e += 1;
        }
    }
    if m >> FRAC_BITS == 0 {
        e = EXP_BIAS;
    }
    if e > MAX_EXP {
        return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let mut bits = m & ((1u64 << MANT_BITS) - 1);
    bits |= u64::try_from((e - EXP_BIAS) & 0x7ff).unwrap_or(0) << MANT_BITS;
    if negative {
        bits |= 1u64 << 63;
    }
    f64::from_bits(bits)
}
