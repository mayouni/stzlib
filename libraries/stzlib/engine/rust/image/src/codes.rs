//! The codes in a picture, ported from engine/src/codes.zig (stzlib 9f08c4dec): QR read by the vendored quirc in passes
//! whose results are merged (as it is, sharpened, at 2 and 3 times the size, plain and sharpened; a code quirc finds but
//! cannot decode is tried once mirrored), and the 1D symbologies read natively (oned.rs). Each code: its kind, its
//! text, and its place -- four corners for a QR, the two ends of the scan line for a 1D code -- 0-based. A QR's corners
//! are then fitted to the picture by the borders of its squares (codefit.rs).

use crate::codefit;
use crate::ffi;
use crate::image::{State, try_vec};
use crate::imcore;
use crate::oned;
use crate::lens::{Glass, Lens, to_straight};
use std::ffi::c_int;
use std::fmt::Write;

pub struct Code {
    pub kind: &'static str,
    pub text: Vec<u8>,
    pub pts: Vec<f64>,
    /// the standard error of the least certain corner, in pixels; -1 when the corners were not fitted
    pub sigma: f64,
    /// how many borders between squares the fit rests on
    pub edges: usize,
    /// a QR's squares a side, 0 for a 1D code
    n: usize,
    /// a QR's squares as they lie between its corners, a bit each
    squares: Vec<u8>,
    /// a QR's corners in the picture as it is, whatever lens `pts` went through
    seen: Vec<f64>,
}

#[derive(Clone, Copy)]
struct Part {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// The gray picture itself, whatever buffer a pass reads.
#[derive(Clone, Copy)]
struct Plane<'a> {
    g: &'a [u8],
    w: usize,
    h: usize,
}

/// One quirc pass over a part of a gray buffer `w` wide; every decoded code is added unless the same text is there already from about the
/// same place. `scale` is how many times larger this buffer is than the picture `pic`. Answers whether quirc was full: it
/// keeps 32 finder patterns, those of about ten codes, and what it met after them it never looked at.
fn scan_qr_pass(gray: &[u8], w: usize, part: Part, scale: f64, pic: Plane, out: &mut Vec<Code>) -> bool {
    let (Ok(wi), Ok(hi)) = (c_int::try_from(part.w), c_int::try_from(part.h)) else { return false };
    // SAFETY: quirc_new allocates a decoder or answers null; it is destroyed below on every path.
    let q = unsafe { ffi::quirc_new() };
    if q.is_null() {
        return false;
    }
    // SAFETY: q is the live decoder; the buffer quirc_begin answers holds part.w * part.h bytes after quirc_resize succeeded.
    unsafe {
        if ffi::quirc_resize(q, wi, hi) < 0 {
            ffi::quirc_destroy(q);
            return false;
        }
        let buf = ffi::quirc_begin(q, std::ptr::null_mut(), std::ptr::null_mut());
        if buf.is_null() {
            ffi::quirc_destroy(q);
            return false;
        }
        let whole = std::slice::from_raw_parts_mut(buf, part.w * part.h);
        for (y, row) in whole.chunks_exact_mut(part.w).enumerate() {
            let from = (part.y + y) * w + part.x;
            row.copy_from_slice(&gray[from..from + part.w]);
        }
        ffi::quirc_end(q);
    }
    // SAFETY: q is the live decoder.
    let n = usize::try_from(unsafe { ffi::quirc_count(q) }).unwrap_or(0);
    let mut code = Box::new(ffi::QuircCode {
        corners: [ffi::QuircPoint { x: 0, y: 0 }; 4],
        size: 0,
        cell_bitmap: [0; ffi::QUIRC_MAX_BITMAP],
    });
    let mut data = Box::new(ffi::QuircData {
        version: 0,
        ecc_level: 0,
        mask: 0,
        data_type: 0,
        payload: [0; ffi::QUIRC_MAX_PAYLOAD],
        payload_len: 0,
        eci: 0,
    });
    for i in 0..n {
        let Ok(ii) = c_int::try_from(i) else { break };
        // SAFETY: q is live, i < quirc_count, and code is the structure quirc.h names, owned here.
        unsafe { ffi::quirc_extract(q, ii, &raw mut *code) };
        // the finder patterns of three different codes can pass for one far larger than a QR ever is. quirc_extract then
        // leaves its squares out, and quirc_flip would write past them (HARNESS-CODES-WHOLEPICTURE-01)
        if code.size < 21 || code.size > ffi::QUIRC_MAX_GRID_SIZE {
            continue;
        }
        // the squares as they lie between the corners: quirc_flip mirrors them in place, and leaves the corners
        let squares = code.cell_bitmap;
        // SAFETY: code and data are the structures quirc.h names, owned here.
        let err = unsafe {
            let mut e = ffi::quirc_decode(&raw const *code, &raw mut *data);
            if e != ffi::QUIRC_SUCCESS {
                ffi::quirc_flip(&raw mut *code);
                e = ffi::quirc_decode(&raw const *code, &raw mut *data);
            }
            e
        };
        if err != ffi::QUIRC_SUCCESS {
            continue;
        }
        let len = usize::try_from(data.payload_len).unwrap_or(0).min(ffi::QUIRC_MAX_PAYLOAD);
        let payload = &data.payload[..len];
        let mut pts = [0.0f64; 8];
        let (mut cx, mut cy) = (0.0f64, 0.0f64);
        for k in 0..4 {
            pts[k * 2] = (f64::from(code.corners[k].x) + imcore::f64_of(part.x)) / scale;
            pts[k * 2 + 1] = (f64::from(code.corners[k].y) + imcore::f64_of(part.y)) / scale;
            cx += pts[k * 2] / 4.0;
            cy += pts[k * 2 + 1] / 4.0;
        }
        let side = (pts[0] - pts[4]).abs() + (pts[1] - pts[5]).abs();
        let mut dup = false;
        for o in out.iter() {
            if o.kind != "qr" || o.text != payload {
                continue;
            }
            let ox = (o.pts[0] + o.pts[2] + o.pts[4] + o.pts[6]) / 4.0;
            let oy = (o.pts[1] + o.pts[3] + o.pts[5] + o.pts[7]) / 4.0;
            // one code read twice has one middle; two labels of one text side by side have two
            if (ox - cx).abs() + (oy - cy).abs() < side / 4.0 {
                dup = true;
            }
        }
        if dup {
            continue;
        }
        let size = usize::try_from(code.size).unwrap_or(0);
        let fitted = codefit::fit(pic.g, pic.w, pic.h, size, &squares, &pts, None);
        let (at, sigma, edges) = fitted.map_or((pts, -1.0, 0), |f| (f.pts, f.sigma, f.edges));
        let kept = squares[..(size * size).div_ceil(8)].to_vec();
        out.push(Code { kind: "qr", text: payload.to_vec(), pts: at.to_vec(), sigma, edges, n: size, squares: kept, seen: at.to_vec() });
    }
    // SAFETY: q is the live decoder, asked, then destroyed once.
    unsafe {
        let full = ffi::stz_quirc_full(q) != 0;
        ffi::quirc_destroy(q);
        full
    }
}

#[allow(clippy::cast_precision_loss)]
fn fu(v: usize) -> f32 {
    v as f32
}

fn u8_of_f32(v: f32) -> u8 {
    imcore::u8_of(f64::from(v.trunc()))
}

/// `f` times the size, bilinear, in f32 as the Zig computes it.
fn upscale(gray: &[u8], w: usize, h: usize, f: usize) -> Option<Vec<u8>> {
    let ff = fu(f);
    let ww = w * f;
    let hh = h * f;
    let mut out = try_vec(ww.checked_mul(hh)?, 0u8)?;
    for y in 0..hh {
        let fy = 0.0f32.max((fu(y) + 0.5) / ff - 0.5);
        let y0 = (h - 1).min(imcore::usize_of(f64::from(fy.trunc())));
        let y1 = (h - 1).min(y0 + 1);
        let ay = fy - fu(y0);
        for x in 0..ww {
            let fx = 0.0f32.max((fu(x) + 0.5) / ff - 0.5);
            let x0 = (w - 1).min(imcore::usize_of(f64::from(fx.trunc())));
            let x1 = (w - 1).min(x0 + 1);
            let ax = fx - fu(x0);
            let a = f32::from(gray[y0 * w + x0]);
            let b = f32::from(gray[y0 * w + x1]);
            let c = f32::from(gray[y1 * w + x0]);
            let d = f32::from(gray[y1 * w + x1]);
            let v = (a * (1.0 - ax) + b * ax) * (1.0 - ay) + (c * (1.0 - ax) + d * ax) * ay;
            out[y * ww + x] = u8_of_f32(0.0f32.max(255.0f32.min(v + 0.5)));
        }
    }
    Some(out)
}

/// Unsharp mask: the picture plus twice its difference from a [1 2 1] x [1 2 1] blur.
fn sharpen(gray: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    let mut out = try_vec(w.checked_mul(h)?, 0u8)?;
    let (wi, hi) = (i64::try_from(w).ok()?, i64::try_from(h).ok()?);
    for y in 0..h {
        let yi = i64::try_from(y).ok()?;
        for x in 0..w {
            let xi = i64::try_from(x).ok()?;
            let mut acc: f32 = 0.0;
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let yy = usize::try_from(0.max((hi - 1).min(yi + dy))).ok()?;
                    let xx = usize::try_from(0.max((wi - 1).min(xi + dx))).ok()?;
                    let wgt = f32::from(u8::try_from((2 - dx.abs()) * (2 - dy.abs())).ok()?);
                    acc += wgt * f32::from(gray[yy * w + xx]);
                }
            }
            let blur = acc / 16.0;
            let g = f32::from(gray[y * w + x]);
            out[y * w + x] = u8_of_f32(0.0f32.max(255.0f32.min(g + 2.0 * (g - blur) + 0.5)));
        }
    }
    Some(out)
}

/// From this many codes on, the next pass begins with them painted over: it is quicker, and quirc has room for the others.
const CROWD: usize = 4;

/// Paints the codes of `list` over in a buffer `scale` times the picture's size, half a square past their edges.
fn paint_over(buf: &mut [u8], w: usize, h: usize, scale: f64, list: &[Code]) {
    for c in list {
        let (mut mx, mut my) = (0.0f64, 0.0f64);
        for k in 0..4 {
            mx += c.pts[2 * k] * scale / 4.0;
            my += c.pts[2 * k + 1] * scale / 4.0;
        }
        let mut pts = [0.0f64; 8];
        let mut lo = [1e18f64; 2];
        let mut hi = [-1e18f64; 2];
        for k in 0..4 {
            pts[2 * k] = mx + (c.pts[2 * k] * scale - mx) * 1.05;
            pts[2 * k + 1] = my + (c.pts[2 * k + 1] * scale - my) * 1.05;
            for a in 0..2 {
                lo[a] = lo[a].min(pts[2 * k + a]);
                hi[a] = hi[a].max(pts[2 * k + a]);
            }
        }
        let (wf, hf) = (imcore::f64_of(w), imcore::f64_of(h));
        let x0 = imcore::usize_of(lo[0].floor().min(wf).max(0.0));
        let y0 = imcore::usize_of(lo[1].floor().min(hf).max(0.0));
        let x1 = imcore::usize_of(hi[0].ceil().min(wf).max(0.0));
        let y1 = imcore::usize_of(hi[1].ceil().min(hf).max(0.0));
        // the light: the mean of what is brighter than the mean
        let mut level = -1.0f64;
        for _ in 0..2 {
            let (mut sum, mut count) = (0.0f64, 0.0f64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let g = f64::from(buf[y * w + x]);
                    if g <= level || !inside_quad(imcore::f64_of(x) + 0.5, imcore::f64_of(y) + 0.5, &pts) {
                        continue;
                    }
                    sum += g;
                    count += 1.0;
                }
            }
            if count > 0.0 {
                level = sum / count;
            }
        }
        if level < 0.0 {
            continue;
        }
        let paint = u8::try_from(imcore::usize_of((level + 0.5).min(255.0).trunc())).unwrap_or(255);
        for y in y0..y1 {
            for x in x0..x1 {
                if inside_quad(imcore::f64_of(x) + 0.5, imcore::f64_of(y) + 0.5, &pts) {
                    buf[y * w + x] = paint;
                }
            }
        }
    }
}

/// A pass; and when quirc was full, the found codes are painted over with the light around their squares and the rest is
/// read again, then in halves, until quirc has seen all there is.
fn read_pass(buf: &[u8], w: usize, h: usize, scale: f64, pic: Plane, out: &mut Vec<Code>) {
    let all = Part { x: 0, y: 0, w, h };
    if out.len() < CROWD && !scan_qr_pass(buf, w, all, scale, pic, out) {
        return;
    }
    let Some(mut own) = try_vec(w * h, 0u8) else { return };
    own.copy_from_slice(&buf[..w * h]);
    paint_over(&mut own, w, h, scale, out);
    read_crowd(&mut own, w, h, all, scale, pic, out, 3);
}

#[allow(clippy::too_many_arguments)]
fn read_crowd(own: &mut [u8], w: usize, h: usize, part: Part, scale: f64, pic: Plane, out: &mut Vec<Code>, depth: usize) {
    loop {
        let seen = out.len();
        if !scan_qr_pass(own, w, part, scale, pic, out) {
            return;
        }
        if out.len() == seen {
            break;
        }
        paint_over(own, w, h, scale, &out[seen..]);
    }
    // full of patterns that make no code: two halves, a quarter of the part in both
    if depth == 0 || part.w < 128 || part.h < 128 {
        return;
    }
    let (mut a, mut b) = (part, part);
    if part.w >= part.h {
        a.w = part.w * 5 / 8;
        b.w = a.w;
        b.x = part.x + part.w - b.w;
    } else {
        a.h = part.h * 5 / 8;
        b.h = a.h;
        b.y = part.y + part.h - b.h;
    }
    let seen = out.len();
    read_crowd(own, w, h, a, scale, pic, out, depth - 1);
    paint_over(own, w, h, scale, &out[seen..]);
    read_crowd(own, w, h, b, scale, pic, out, depth - 1);
}

fn scan_qr(gray: &[u8], w: usize, h: usize, out: &mut Vec<Code>) {
    let pic = Plane { g: gray, w, h };
    read_pass(gray, w, h, 1.0, pic, out);
    let sh = sharpen(gray, w, h);
    if let Some(x) = &sh {
        read_pass(x, w, h, 1.0, pic, out);
    }
    for f in [2usize, 3] {
        if w * h * f * f > 12_000_000 {
            break;
        }
        if let Some(big) = upscale(gray, w, h, f) {
            read_pass(&big, w * f, h * f, imcore::f64_of(f), pic, out);
        }
        if let Some(x) = &sh {
            if let Some(big) = upscale(x, w, h, f) {
                read_pass(&big, w * f, h * f, imcore::f64_of(f), pic, out);
            }
        }
    }
}

/// The point lies inside the quadrilateral of four corners (convex, either winding).
fn inside_quad(px: f64, py: f64, pts: &[f64]) -> bool {
    let (mut pos, mut neg) = (0, 0);
    for k in 0..4 {
        let ax = pts[k * 2];
        let ay = pts[k * 2 + 1];
        let bx = pts[((k + 1) % 4) * 2];
        let by = pts[((k + 1) % 4) * 2 + 1];
        let cr = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
        if cr > 0.0 {
            pos += 1;
        }
        if cr < 0.0 {
            neg += 1;
        }
    }
    pos == 0 || neg == 0
}

impl Code {
    /// What a QR needs to be fitted again without being looked for: "n squares x0 y0 .. x3 y3", its squares a side, their
    /// bits in hexadecimal, and its corners in the picture as it is. Empty for a 1D code.
    pub fn known(&self) -> String {
        let mut t = String::new();
        if self.n > 0 {
            let _ = write!(t, "{} ", self.n);
            for b in &self.squares {
                let _ = write!(t, "{b:02x}");
            }
            for v in &self.seen {
                let _ = write!(t, " {v}");
            }
        }
        t
    }

    fn read_known(t: &[u8]) -> Option<Code> {
        let mut f = t.split(|&b| b == b' ').filter(|x| !x.is_empty());
        let n: usize = std::str::from_utf8(f.next()?).ok()?.parse().ok()?;
        if n < 21 || n > usize::try_from(ffi::QUIRC_MAX_GRID_SIZE).unwrap_or(0) {
            return None;
        }
        let hex = f.next()?;
        if hex.len() != 2 * (n * n).div_ceil(8) {
            return None;
        }
        let digit = |b: u8| char::from(b).to_digit(16).and_then(|d| u8::try_from(d).ok());
        let mut squares = Vec::new();
        for pair in hex.chunks_exact(2) {
            squares.push(digit(pair[0])? * 16 + digit(pair[1])?);
        }
        let mut pts = Vec::new();
        for _ in 0..8 {
            pts.push(crate::geom::zig_parse_f64(f.next()?).filter(|v| v.is_finite())?);
        }
        if f.next().is_some() {
            return None;
        }
        Some(Code { kind: "qr", text: Vec::new(), seen: pts.clone(), pts, sigma: -1.0, edges: 0, n, squares })
    }

    /// The code's place in the straight picture; false when the lens cannot have shown a point of it.
    fn straighten(&mut self, gray: &[u8], w: usize, h: usize, glass: &Glass) -> bool {
        // a QR's corners are on pixel edges, a 1D code's ends at pixel centres
        let off = if self.pts.len() == 8 { 0.5 } else { 0.0 };
        for p in self.pts.chunks_exact_mut(2) {
            let Some(q) = to_straight(&glass.lens, [p[0] - off, p[1] - off]) else { return false };
            p[0] = q[0] + off;
            p[1] = q[1] + off;
        }
        if self.n > 0 {
            self.sigma = -1.0;
            self.edges = 0;
            let mut start = [0.0f64; 8];
            start.copy_from_slice(&self.pts);
            if let Some(f) = codefit::fit(gray, w, h, self.n, &self.squares, &start, Some(glass)) {
                self.pts = f.pts.to_vec();
                self.sigma = f.sigma;
                self.edges = f.edges;
            }
        }
        true
    }
}

/// The places in the straight picture of codes already found, `text` holding what `known` said of each, between ';'. One
/// for each, in their order; None where the lens cannot have shown it, or the text is not so written.
pub fn refit(s: &State, id: i64, l: Lens, text: &[u8]) -> Vec<Option<Code>> {
    let Some(im) = s.images.get(id) else { return Vec::new() };
    let (w, h) = (im.wu(), im.hu());
    let Some(mut gray) = w.checked_mul(h).and_then(|n| try_vec(n, 0u8)) else { return Vec::new() };
    imcore::to_gray(w, h, im.cu(), &im.px, &mut gray);
    let glass = Glass::of(l);
    text.split(|&b| b == b';').map(|t| Code::read_known(t).and_then(|mut c| c.straighten(&gray, w, h, &glass).then_some(c))).collect()
}

/// Every code the picture holds; None for a handle that is not an image. With the lens the picture was taken through,
/// their places are the straight picture's, and a code with a point the lens cannot have shown is left out.
pub fn scan(s: &State, id: i64, lens: Option<Lens>) -> Option<Vec<Code>> {
    let im = s.images.get(id)?;
    let (w, h) = (im.wu(), im.hu());
    let mut gray = try_vec(w.checked_mul(h)?, 0u8)?;
    imcore::to_gray(w, h, im.cu(), &im.px, &mut gray);
    let mut list: Vec<Code> = Vec::new();
    scan_qr(&gray, w, h, &mut list);
    let mut bars: Vec<oned::Hit> = Vec::new();
    oned::scan(&gray, w, h, &mut bars);
    for b in bars {
        // a QR's rows look like bars: a 1D read with both ends inside a decoded QR is a part of that QR
        let inside = list.iter().any(|q| q.kind == "qr" && inside_quad(b.x0, b.y0, &q.pts) && inside_quad(b.x1, b.y1, &q.pts));
        if inside {
            continue;
        }
        list.push(Code { kind: b.kind, text: b.text, pts: vec![b.x0, b.y0, b.x1, b.y1], sigma: -1.0, edges: 0, n: 0, squares: Vec::new(), seen: Vec::new() });
    }
    if let Some(l) = lens {
        let glass = Glass::of(l);
        list.retain_mut(|c| c.straighten(&gray, w, h, &glass));
    }
    Some(list)
}
