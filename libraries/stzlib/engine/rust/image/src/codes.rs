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
use std::ffi::c_int;

pub struct Code {
    pub kind: &'static str,
    pub text: Vec<u8>,
    pub pts: Vec<f64>,
    /// the standard error of the least certain corner, in pixels; -1 when the corners were not fitted
    pub sigma: f64,
    /// how many borders between squares the fit rests on
    pub edges: usize,
}

/// The gray picture itself, whatever buffer a pass reads.
#[derive(Clone, Copy)]
struct Plane<'a> {
    g: &'a [u8],
    w: usize,
    h: usize,
}

/// One quirc pass over a gray buffer; every decoded code is added unless the same text is there already from about the
/// same place. `scale` is how many times larger this buffer is than the picture `pic`.
fn scan_qr_pass(gray: &[u8], w: usize, h: usize, scale: f64, pic: Plane, out: &mut Vec<Code>) {
    let (Ok(wi), Ok(hi)) = (c_int::try_from(w), c_int::try_from(h)) else { return };
    // SAFETY: quirc_new allocates a decoder or answers null; it is destroyed below on every path.
    let q = unsafe { ffi::quirc_new() };
    if q.is_null() {
        return;
    }
    // SAFETY: q is the live decoder; the buffer quirc_begin answers holds w*h bytes after quirc_resize succeeded.
    unsafe {
        if ffi::quirc_resize(q, wi, hi) < 0 {
            ffi::quirc_destroy(q);
            return;
        }
        let buf = ffi::quirc_begin(q, std::ptr::null_mut(), std::ptr::null_mut());
        if buf.is_null() {
            ffi::quirc_destroy(q);
            return;
        }
        std::slice::from_raw_parts_mut(buf, w * h).copy_from_slice(&gray[..w * h]);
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
            pts[k * 2] = f64::from(code.corners[k].x) / scale;
            pts[k * 2 + 1] = f64::from(code.corners[k].y) / scale;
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
            if (ox - cx).abs() + (oy - cy).abs() < side {
                dup = true;
            }
        }
        if dup {
            continue;
        }
        let size = usize::try_from(code.size).unwrap_or(0);
        let fitted = codefit::fit(pic.g, pic.w, pic.h, size, &squares, &pts);
        let (at, sigma, edges) = fitted.map_or((pts, -1.0, 0), |f| (f.pts, f.sigma, f.edges));
        out.push(Code { kind: "qr", text: payload.to_vec(), pts: at.to_vec(), sigma, edges });
    }
    // SAFETY: q is the live decoder, destroyed once.
    unsafe { ffi::quirc_destroy(q) };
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

fn scan_qr(gray: &[u8], w: usize, h: usize, out: &mut Vec<Code>) {
    let pic = Plane { g: gray, w, h };
    scan_qr_pass(gray, w, h, 1.0, pic, out);
    let sh = sharpen(gray, w, h);
    if let Some(x) = &sh {
        scan_qr_pass(x, w, h, 1.0, pic, out);
    }
    for f in [2usize, 3] {
        if w * h * f * f > 12_000_000 {
            break;
        }
        if let Some(big) = upscale(gray, w, h, f) {
            scan_qr_pass(&big, w * f, h * f, imcore::f64_of(f), pic, out);
        }
        if let Some(x) = &sh {
            if let Some(big) = upscale(x, w, h, f) {
                scan_qr_pass(&big, w * f, h * f, imcore::f64_of(f), pic, out);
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

/// Every code the picture holds; None for a handle that is not an image.
pub fn scan(s: &State, id: i64) -> Option<Vec<Code>> {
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
        list.push(Code { kind: b.kind, text: b.text, pts: vec![b.x0, b.y0, b.x1, b.y1], sigma: -1.0, edges: 0 });
    }
    Some(list)
}
