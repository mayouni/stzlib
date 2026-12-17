//! The image plane's models on ggml (IM3, IM5, IM6), ported from vision.zig at stzlib 9f08c4dec, over part F1's graph
//! runner and image_core (`super::graph`, `crate::part_f1::image_core`):
//!   classify   MobileNetV3-Large: shorter side to 256/224 of the model's side (bilinear), centre crop, RGB, ImageNet
//!              mean and std -> softmax -> the k best labels
//!   faces      YuNet 2023mar: letterbox to the side (pad 0), BGR, raw 0..255 -> per anchor score = sqrt(cls * obj),
//!              box and five landmarks decoded on strides 8, 16 and 32 -> NMS
//!   objects    YOLOX nano/tiny: letterbox (pad 114), BGR, raw 0..255 -> boxes on strides 8, 16, 32, score = obj *
//!              best class -> per-class NMS; with tiles = 2, four overlapping tiles too
//!   embed      SigLIP2: a picture (PIL bilinear to the side, (x/255 - 0.5)/0.5) or a text (bpe.rs) -> a vector,
//!              L2-normalised
//!   saliency   U2-Net-p as rembg runs it: PIL Lanczos to 320, x / max, ImageNet mean and std; the mask min-max to
//!              0..255 and Lanczos back
//!   depth      Depth-Anything-V2-Small: PIL bicubic to 518, ImageNet mean and std; the map back by PyTorch's bicubic
//!   sam        MobileSAM: the longest side to 1024 (PIL bilinear), the rest the pixel mean; an embedding kept per
//!              picture; a prompt of two points -> four masks, one chosen as the export chooses, resized as SAM does
//! Boxes come back in the input picture's pixels.
//!
//! Differences from the Zig column, by rule: pixels shorter than w x h x c, a dimension of 0, and an output of a size the
//! decoding does not expect stop the Zig host (an index past the end, a division by zero turned into an integer); here
//! each is a failure with its sentence, and so is a pixel of 0 bytes (which the Zig reads as a picture of its first
//! byte). A picture embedding and the OWL features are kept by the SHA-256 of what
//! they were computed from (the Zig keys them by a 64-bit hash, so two pictures of one hash were answered alike).

use super::bpe::{self, Bpe};
use super::graph::{self, Model, side_of};
use super::resize::{self, PilFilter, f32_of, f64_of, narrow, usize_of};
use crate::gguf_read::GgufFile;
use crate::part_f1::image_core::{self, View, ViewMut};
use crate::sha256::Sha256;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use stz_zmath::{ZigMath, ZigMath32};

/// The pixels of a picture as the caller gives them: w x h pixels of c bytes, rows top-down (a pixel of 1 or 2 bytes is
/// gray, its first byte; one of 3 or more is RGB, its first three bytes).
pub struct Picture<'a> {
    pub px: &'a [u8],
    pub w: usize,
    pub h: usize,
    pub c: usize,
}

impl Picture<'_> {
    /// Refuses, with its sentence, a picture whose sizes and bytes do not agree.
    pub fn check(&self) -> Result<(), String> {
        if self.w == 0 || self.h == 0 {
            return Err(format!("vision: a picture of {} x {} pixels has none", self.w, self.h));
        }
        if self.c == 0 {
            return Err(String::from("vision: a pixel of 0 bytes holds no color"));
        }
        let want = self.w.checked_mul(self.h).and_then(|n| n.checked_mul(self.c));
        if want.is_none_or(|n| self.px.len() < n) {
            return Err(format!(
                "vision: the pixels are {} bytes, fewer than {} x {} x {}",
                self.px.len(),
                self.w,
                self.h,
                self.c
            ));
        }
        Ok(())
    }

    fn rgb(&self) -> Vec<u8> {
        resize::to_rgb(self.px, self.w, self.h, self.c)
    }
}

/// i64 of a size, for a tensor's dimensions.
fn dim(v: usize) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// image_core's bilinear resize (part F1's) of an RGB buffer; its sentence when the memory cannot be had.
fn resize_rgb(src: &[u8], w: usize, h: usize, dw: usize, dh: usize, dst: &mut [u8]) -> Result<(), String> {
    image_core::resize_bilinear(View { w, h, c: 3, px: src }, ViewMut { w: dw, h: dh, c: 3, px: dst })
        .ok_or_else(|| String::from("vision: OutOfMemory"))
}

const IMAGENET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const IMAGENET_STD: [f32; 3] = [0.229, 0.224, 0.225];

/// A byte as f32.
fn fb(v: u8) -> f32 {
    f32::from(v)
}

// ---- classify --------------------------------------------------------------------------------------------------------------

pub struct Class {
    pub index: usize,
    pub score: f32,
}

pub struct Classified {
    pub best: Vec<Class>,
    pub labels: Vec<Vec<u8>>,
    pub ms: f64,
}

pub fn classify(model_path: &[u8], p: &Picture, k: usize, n_threads: i32) -> Result<Classified, String> {
    p.check()?;
    let m = graph::model_for(model_path)?;
    let side = side_of(&m, 224);
    let rgb = p.rgb();
    // shorter side to 256/224 of the crop (timm's crop_pct 0.875 at 224 gives 256)
    let short = (side * 256 + 112) / 224;
    let s = f64_of(short) / f64_of(p.w.min(p.h));
    let rw = usize_of((f64_of(p.w) * s).round());
    let rh = usize_of((f64_of(p.h) * s).round());
    if rw < side || rh < side {
        return Err(format!("vision: the picture resized to {rw} x {rh} is smaller than the model's {side}"));
    }
    let mut rs = vec![0u8; rw * rh * 3];
    resize_rgb(&rgb, p.w, p.h, rw, rh, &mut rs)?;
    let y0 = (rh - side) / 2;
    let x0 = (rw - side) / 2;
    let plane = side * side;
    let mut t = vec![0.0f32; plane * 3];
    for y in 0..side {
        for x in 0..side {
            let q = ((y0 + y) * rw + x0 + x) * 3;
            for ch in 0..3 {
                t[ch * plane + y * side + x] = (fb(rs[q + ch]) / 255.0 - IMAGENET_MEAN[ch]) / IMAGENET_STD[ch];
            }
        }
    }
    let o = graph::run(&m, &t, [1, 3, dim(side), dim(side)], n_threads)?;
    // softmax over the logits, then the k best
    let mx = o.data.iter().fold(f32::NEG_INFINITY, |a, &v| a.max(v));
    let sum: f64 = o.data.iter().map(|&v| f64::from(v - mx).zexp()).sum();
    let kk = k.min(o.data.len());
    let mut taken = vec![false; o.data.len()];
    let mut best = Vec::with_capacity(kk);
    for _ in 0..kk {
        let mut bi = 0;
        let mut bv = f32::NEG_INFINITY;
        for (i, &v) in o.data.iter().enumerate() {
            if !taken[i] && v > bv {
                bv = v;
                bi = i;
            }
        }
        taken[bi] = true;
        best.push(Class { index: bi, score: narrow(f64::from(bv - mx).zexp() / sum) });
    }
    Ok(Classified { best, labels: m.labels.clone(), ms: o.ms })
}

// ---- detections -----------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Det {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
    pub class: usize,
    /// five landmarks (faces)
    pub lm: [f32; 10],
}

pub struct Detected {
    pub dets: Vec<Det>,
    pub labels: Vec<Vec<u8>>,
    pub ms: f64,
}

/// Letterbox into a side x side BGR float tensor (NCHW, raw 0..255): the picture scaled by r to fit, placed top-left,
/// the rest `pad`. Returns r.
fn letterbox(rgb: &[u8], w: usize, h: usize, side: usize, pad: f32, t: &mut [f32]) -> Result<f64, String> {
    let r = (f64_of(side) / f64_of(h)).min(f64_of(side) / f64_of(w));
    let nw = usize_of((f64_of(w) * r).round()).max(1);
    let nh = usize_of((f64_of(h) * r).round()).max(1);
    let mut rs = vec![0u8; nw * nh * 3];
    resize_rgb(rgb, w, h, nw, nh, &mut rs)?;
    let plane = side * side;
    t.fill(pad);
    for y in 0..nh.min(side) {
        for x in 0..nw.min(side) {
            let q = (y * nw + x) * 3;
            let i = y * side + x;
            t[i] = fb(rs[q + 2]); // B
            t[plane + i] = fb(rs[q + 1]); // G
            t[2 * plane + i] = fb(rs[q]); // R
        }
    }
    Ok(r)
}

fn iou(a: &Det, b: &Det) -> f32 {
    let x1 = a.x.max(b.x);
    let y1 = a.y.max(b.y);
    let x2 = (a.x + a.w).min(b.x + b.w);
    let y2 = (a.y + a.h).min(b.y + b.h);
    let inter = 0.0f32.max(x2 - x1) * 0.0f32.max(y2 - y1);
    let u = a.w * a.h + b.w * b.h - inter;
    if u > 0.0 { inter / u } else { 0.0 }
}

/// Greedy non-maximum suppression, best first (a stable sort, as Zig's std.mem.sort); `per_class` keeps boxes of
/// different classes apart.
pub fn nms(mut cands: Vec<Det>, thr: f32, per_class: bool) -> Vec<Det> {
    cands.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    let mut keep: Vec<Det> = Vec::new();
    for d in cands {
        let ok = keep.iter().all(|k| (per_class && k.class != d.class) || iou(&d, k) <= thr);
        if ok {
            keep.push(d);
        }
    }
    keep
}

pub fn faces(model_path: &[u8], p: &Picture, thr: f32, nms_thr: f32, n_threads: i32) -> Result<Detected, String> {
    p.check()?;
    let m = graph::model_for(model_path)?;
    let side = side_of(&m, 640);
    let rgb = p.rgb();
    let mut t = vec![0.0f32; side * side * 3];
    let r = letterbox(&rgb, p.w, p.h, side, 0.0, &mut t)?;
    let o = graph::run(&m, &t, [1, 3, dim(side), dim(side)], n_threads)?;
    let anchors: usize = [8usize, 16, 32].iter().map(|st| (side / st) * (side / st)).sum();
    if o.data.len() < anchors * 16 {
        return Err(format!("vision: the face model gave {} numbers, {} were expected", o.data.len(), anchors * 16));
    }
    let mut cands: Vec<Det> = Vec::new();
    let mut base = 0;
    let rf = narrow(r);
    for st in [8usize, 16, 32] {
        let cols = side / st;
        let n = cols * cols;
        let sf = f32_of(st);
        for idx in 0..n {
            let v = &o.data[(base + idx) * 16..(base + idx) * 16 + 16];
            let cls = v[0].clamp(0.0, 1.0);
            let obj = v[1].clamp(0.0, 1.0);
            let score = (cls * obj).sqrt();
            if score < thr {
                continue;
            }
            let col = f32_of(idx % cols);
            let row = f32_of(idx / cols);
            let cx = (col + v[2]) * sf;
            let cy = (row + v[3]) * sf;
            let bw = v[4].zexp() * sf;
            let bh = v[5].zexp() * sf;
            let mut d = Det { x: (cx - bw / 2.0) / rf, y: (cy - bh / 2.0) / rf, w: bw / rf, h: bh / rf, score, class: 0, lm: [0.0; 10] };
            for q in 0..5 {
                d.lm[q * 2] = (v[6 + q * 2] + col) * sf / rf;
                d.lm[q * 2 + 1] = (v[7 + q * 2] + row) * sf / rf;
            }
            cands.push(d);
        }
        base += n;
    }
    Ok(Detected { dets: nms(cands, nms_thr, false), labels: Vec::new(), ms: o.ms })
}

/// Candidate boxes (before NMS) of one YOLOX run on an RGB buffer, offset by (ox, oy).
#[allow(clippy::too_many_arguments)]
fn object_cands(m: &Model, rgb: &[u8], w: usize, h: usize, thr: f32, ox: f32, oy: f32, cands: &mut Vec<Det>, n_threads: i32) -> Result<f64, String> {
    let side = side_of(m, 416);
    let mut t = vec![0.0f32; side * side * 3];
    let r = letterbox(rgb, w, h, side, 114.0, &mut t)?;
    let o = graph::run(m, &t, [1, 3, dim(side), dim(side)], n_threads)?;
    let nc = usize::try_from(o.ne[0]).unwrap_or(0); // 85 = 4 box + obj + 80 classes
    let rows: usize = [8usize, 16, 32].iter().map(|st| (side / st) * (side / st)).sum();
    if nc < 5 || o.data.len() < rows * nc {
        return Err(format!("vision: the object model gave {} numbers in rows of {nc}, {rows} rows of 5 or more were expected", o.data.len()));
    }
    let mut row_i = 0;
    let rf = narrow(r);
    for st in [8usize, 16, 32] {
        let g = side / st;
        let sf = f32_of(st);
        for gy in 0..g {
            for gx in 0..g {
                let v = &o.data[row_i * nc..row_i * nc + nc];
                row_i += 1;
                let mut bc = 0;
                let mut bs = 0.0f32;
                for (k, &vk) in v.iter().enumerate().skip(5) {
                    if vk > bs {
                        bs = vk;
                        bc = k - 5;
                    }
                }
                let score = v[4] * bs;
                if score < thr {
                    continue;
                }
                let cx = (v[0] + f32_of(gx)) * sf;
                let cy = (v[1] + f32_of(gy)) * sf;
                let bw = v[2].zexp() * sf;
                let bh = v[3].zexp() * sf;
                cands.push(Det {
                    x: (cx - bw / 2.0) / rf + ox,
                    y: (cy - bh / 2.0) / rf + oy,
                    w: bw / rf,
                    h: bh / rf,
                    score,
                    class: bc,
                    lm: [0.0; 10],
                });
            }
        }
    }
    Ok(o.ms)
}

/// Objects in the whole picture; with `tiles` = 2, also in four overlapping tiles (each 55% of the width and height),
/// all merged by one per-class NMS.
pub fn objects(model_path: &[u8], p: &Picture, thr: f32, nms_thr: f32, tiles: usize, n_threads: i32) -> Result<Detected, String> {
    p.check()?;
    let m = graph::model_for(model_path)?;
    let rgb = p.rgb();
    let mut cands: Vec<Det> = Vec::new();
    let mut ms = object_cands(&m, &rgb, p.w, p.h, thr, 0.0, 0.0, &mut cands, n_threads)?;
    if tiles == 2 && p.w >= 64 && p.h >= 64 {
        let tw = (p.w * 55) / 100;
        let th = (p.h * 55) / 100;
        for ty in [0usize, 1] {
            for tx in [0usize, 1] {
                let x0 = if tx == 0 { 0 } else { p.w - tw };
                let y0 = if ty == 0 { 0 } else { p.h - th };
                let mut cut = vec![0u8; tw * th * 3];
                let src = View { w: p.w, h: p.h, c: 3, px: &rgb };
                if !image_core::crop_replicate(src, dim(x0), dim(y0), ViewMut { w: tw, h: th, c: 3, px: &mut cut }) {
                    return Err(String::from("vision: a tile could not be cut"));
                }
                ms += object_cands(&m, &cut, tw, th, thr, f32_of(x0), f32_of(y0), &mut cands, n_threads)?;
            }
        }
    }
    Ok(Detected { dets: nms(cands, nms_thr, true), labels: m.labels.clone(), ms })
}

// ---- embeddings (IM5) -----------------------------------------------------------------------------------------------------

pub struct Embedded {
    pub v: Vec<f32>,
    pub ms: f64,
}

fn normalized(mut data: Vec<f32>, ms: f64) -> Embedded {
    let s: f64 = data.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    let n = narrow(s.sqrt());
    if n > 0.0 {
        for x in &mut data {
            *x /= n;
        }
    }
    Embedded { v: data, ms }
}

/// The model's input tensor for a picture: resized to the side (PIL bilinear), RGB, (x/255 - 0.5) / 0.5, NCHW.
fn siglip_pixels(p: &Picture, side: usize) -> Vec<f32> {
    let rgb = p.rgb();
    let mut rs = vec![0u8; side * side * 3];
    resize::resize_pil(PilFilter::Bilinear, 3, &rgb, p.w, p.h, side, side, &mut rs);
    let plane = side * side;
    let mut t = vec![0.0f32; plane * 3];
    for i in 0..plane {
        for ch in 0..3 {
            t[ch * plane + i] = (fb(rs[i * 3 + ch]) / 255.0 - 0.5) / 0.5;
        }
    }
    t
}

pub fn embed_image(model_path: &[u8], p: &Picture, n_threads: i32) -> Result<Embedded, String> {
    p.check()?;
    let m = graph::model_for(model_path)?;
    let side = side_of(&m, 224);
    let t = siglip_pixels(p, side);
    let o = graph::run(&m, &t, [1, 3, dim(side), dim(side)], n_threads)?;
    Ok(normalized(o.data, o.ms))
}

/// A model's tokenizer and its text length, read once per path.
struct Tokenizer {
    bpe: Bpe,
    seq: usize,
}

static TOKENIZERS: Mutex<Vec<(Vec<u8>, Arc<Tokenizer>)>> = Mutex::new(Vec::new());

fn tokenizer_for(path: &[u8]) -> Result<Arc<Tokenizer>, String> {
    let mut list = TOKENIZERS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, t)) = list.iter().find(|(p, _)| p == path) {
        return Ok(Arc::clone(t));
    }
    let cpath = graph::c_path(path).ok_or_else(|| format!("the file could not be read: {}", String::from_utf8_lossy(path)))?;
    let f = GgufFile::open(&cpath).ok_or_else(|| format!("the file could not be read as GGUF: {}", String::from_utf8_lossy(path)))?;
    let b = bpe::from_gguf(&f)?
        .ok_or_else(|| format!("the model carries no tokenizer: {}", String::from_utf8_lossy(path)))?;
    // a text length: positive and bounded, or the default
    let n = f.int_as::<u32>(c"stz.graph.seq", 64);
    let seq = if (1..=1 << 16).contains(&n) { usize::try_from(n).unwrap_or(64) } else { 64 };
    let t = Arc::new(Tokenizer { bpe: b, seq });
    list.push((path.to_vec(), Arc::clone(&t)));
    Ok(t)
}

/// The token ids a text model reads for a text (padded to its fixed length).
pub fn tokens(model_path: &[u8], text: &[u8]) -> Result<Vec<i32>, String> {
    let _m = graph::model_for(model_path)?;
    let t = tokenizer_for(model_path)?;
    bpe::encode(&t.bpe, text, t.seq)
}

pub fn embed_text(model_path: &[u8], text: &[u8], n_threads: i32) -> Result<Embedded, String> {
    let m = graph::model_for(model_path)?;
    let t = tokenizer_for(model_path)?;
    let ids = bpe::encode(&t.bpe, text, t.seq)?;
    let o = graph::run_ids(&m, &ids, n_threads)?;
    Ok(normalized(o.data, o.ms))
}

// ---- saliency (IM6) -------------------------------------------------------------------------------------------------------

pub struct Mask {
    pub px: Vec<u8>,
    pub ms: f64,
}

pub fn saliency(model_path: &[u8], p: &Picture, n_threads: i32) -> Result<Mask, String> {
    p.check()?;
    let m = graph::model_for(model_path)?;
    let side = side_of(&m, 320);
    let rgb = p.rgb();
    let mut rs = vec![0u8; side * side * 3];
    resize::resize_pil(PilFilter::Lanczos, 3, &rgb, p.w, p.h, side, side, &mut rs);
    let mx = rs.iter().copied().fold(1u8, u8::max);
    let plane = side * side;
    let mut t = vec![0.0f32; plane * 3];
    let fmx = fb(mx);
    for i in 0..plane {
        for ch in 0..3 {
            t[ch * plane + i] = (fb(rs[i * 3 + ch]) / fmx - IMAGENET_MEAN[ch]) / IMAGENET_STD[ch];
        }
    }
    let o = graph::run(&m, &t, [1, 3, dim(side), dim(side)], n_threads)?;
    if o.data.len() < plane {
        return Err(format!("vision: the saliency model gave {} numbers, {plane} were expected", o.data.len()));
    }
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for &v in &o.data[..plane] {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let span = if hi > lo { hi - lo } else { 1.0 };
    // PIL's "F" -> "L" conversion truncates toward zero after clipping
    let small: Vec<u8> = o.data[..plane]
        .iter()
        .map(|&v| u8::try_from(usize_of(f64::from(255.0f32.min(0.0f32.max((v - lo) / span * 255.0))).trunc())).unwrap_or(0))
        .collect();
    let mut out = vec![0u8; p.w * p.h];
    resize::resize_pil(PilFilter::Lanczos, 1, &small, side, side, p.w, p.h, &mut out);
    Ok(Mask { px: out, ms: o.ms })
}

// ---- depth (IM6) ----------------------------------------------------------------------------------------------------------

pub struct Depth {
    pub v: Vec<f32>,
    pub ms: f64,
}

pub fn depth(model_path: &[u8], p: &Picture, n_threads: i32) -> Result<Depth, String> {
    p.check()?;
    let m = graph::model_for(model_path)?;
    let side = side_of(&m, 518);
    let rgb = p.rgb();
    let mut rs = vec![0u8; side * side * 3];
    resize::resize_pil(PilFilter::Bicubic, 3, &rgb, p.w, p.h, side, side, &mut rs);
    let plane = side * side;
    let mut t = vec![0.0f32; plane * 3];
    for i in 0..plane {
        for ch in 0..3 {
            t[ch * plane + i] = (fb(rs[i * 3 + ch]) / 255.0 - IMAGENET_MEAN[ch]) / IMAGENET_STD[ch];
        }
    }
    let o = graph::run(&m, &t, [1, 3, dim(side), dim(side)], n_threads)?;
    if o.data.len() < plane {
        return Err(format!("vision: the depth model gave {} numbers, {plane} were expected", o.data.len()));
    }
    let mut out = vec![0.0f32; p.w * p.h];
    resize::resize_cubic_f(&o.data[..plane], side, side, p.w, p.h, &mut out);
    Ok(Depth { v: out, ms: o.ms })
}

// ---- promptable masks (IM6: MobileSAM) -------------------------------------------------------------------------------------

struct SamEmbedding {
    id: u32,
    v: Vec<f32>,
    w: usize,
    h: usize,
    rw: usize,
    rh: usize,
    key: [u8; 32],
}

struct Sam {
    list: Vec<SamEmbedding>,
    next: u32,
}

/// The embeddings kept at once (4 MB each); the oldest goes first.
pub const SAM_KEEP: usize = 8;
const SAM_MEAN: [f32; 3] = [123.675, 116.28, 103.53];

static SAM: Mutex<Sam> = Mutex::new(Sam { list: Vec::new(), next: 1 });

fn sam() -> MutexGuard<'static, Sam> {
    SAM.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct SamEmbedded {
    pub id: u32,
    pub ms: f64,
    pub cached: bool,
}

/// The key of a picture's embedding: the SHA-256 of the encoder's path, the sizes and the pixels.
fn sam_key(model_path: &[u8], p: &Picture) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(&u64::try_from(model_path.len()).unwrap_or(0).to_le_bytes());
    h.update(model_path);
    for v in [p.w, p.h, p.c] {
        h.update(&u64::try_from(v).unwrap_or(0).to_le_bytes());
    }
    h.update(p.px);
    h.finish()
}

pub fn sam_embed(model_path: &[u8], p: &Picture, n_threads: i32) -> Result<SamEmbedded, String> {
    p.check()?;
    // the same pixels (and the same encoder) come back as the same embedding: a picture is encoded once
    let key = sam_key(model_path, p);
    {
        let mut s = sam();
        if let Some(k) = s.list.iter().position(|e| e.key == key) {
            let keep = s.list.remove(k);
            let id = keep.id;
            s.list.push(keep);
            return Ok(SamEmbedded { id, ms: 0.0, cached: true });
        }
    }
    let m = graph::model_for(model_path)?;
    let side = 1024usize;
    let scale = f64_of(side) / f64_of(p.w.max(p.h));
    let rw = usize_of((f64_of(p.w) * scale + 0.5).trunc()).max(1);
    let rh = usize_of((f64_of(p.h) * scale + 0.5).trunc()).max(1);
    let rgb = p.rgb();
    let mut rs = vec![0u8; rw * rh * 3];
    resize::resize_pil(PilFilter::Bilinear, 3, &rgb, p.w, p.h, rw, rh, &mut rs);
    let mut t = vec![0.0f32; side * side * 3];
    for y in 0..side {
        for x in 0..side {
            let o = (y * side + x) * 3;
            for ch in 0..3 {
                t[o + ch] = if x < rw && y < rh { fb(rs[(y * rw + x) * 3 + ch]) } else { SAM_MEAN[ch] };
            }
        }
    }
    let out = graph::run_inputs(&m, &[&t], n_threads)?;
    let mut s = sam();
    if s.list.len() >= SAM_KEEP {
        s.list.remove(0);
    }
    let id = s.next;
    s.next = s.next.wrapping_add(1).max(1);
    s.list.push(SamEmbedding { id, v: out.data, w: p.w, h: p.h, rw, rh, key });
    Ok(SamEmbedded { id, ms: out.ms, cached: false })
}

pub fn sam_free(id: u32) {
    let mut s = sam();
    if let Some(k) = s.list.iter().position(|e| e.id == id) {
        s.list.remove(k);
    }
}

pub struct SamMask {
    pub px: Vec<u8>,
    pub iou: f32,
    pub which: usize,
    pub ms: f64,
}

/// The mask for a prompt of exactly two points in the PICTURE's pixels: a point and SAM's padding point (labels 1 or 0,
/// then -1), or a box's two corners (labels 2, 3).
pub fn sam_mask(model_path: &[u8], id: u32, pts: [f32; 4], labels: [f32; 2], n_threads: i32) -> Result<SamMask, String> {
    let m = graph::model_for(model_path)?;
    let (v, w, h, rw, rh) = {
        let s = sam();
        let e = s.list.iter().find(|e| e.id == id).ok_or_else(|| {
            format!("no picture embedding {id} (an embedding is kept until {SAM_KEEP} newer ones exist)")
        })?;
        (e.v.clone(), e.w, e.h, e.rw, e.rh)
    };
    let kx = f32_of(rw) / f32_of(w);
    let ky = f32_of(rh) / f32_of(h);
    let mut coords = [pts[0] * kx, pts[1] * ky, pts[2] * kx, pts[3] * ky];
    if labels[1] == -1.0 {
        coords[2] = 0.0;
        coords[3] = 0.0;
    }
    let o = graph::run_inputs(&m, &[&v, &coords, &labels], n_threads)?;
    let lp = 256 * 256;
    if o.data.len() != 4 * lp + 4 {
        return Err(format!("the decoder gave {} values, not 4 masks and 4 scores", o.data.len()));
    }
    let ious = &o.data[4 * lp..];
    let mut best = 0;
    let mut bs = f32::NEG_INFINITY;
    for (k, &iou) in ious.iter().enumerate().take(4) {
        let s = iou + if k == 0 { (2.0 - 2.5) * 1000.0 } else { 0.0 };
        if s > bs {
            bs = s;
            best = k;
        }
    }
    let mut big = vec![0.0f32; 1024 * 1024];
    resize::resize_linear_f(&o.data[best * lp..(best + 1) * lp], 256, 256, 256, 1024, 1024, &mut big);
    let mut fin = vec![0.0f32; w * h];
    resize::resize_linear_f(&big, rw.min(1024), rh.min(1024), 1024, w, h, &mut fin);
    let px = fin.iter().map(|&v| if v > 0.0 { 255 } else { 0 }).collect();
    Ok(SamMask { px, iou: ious[best], which: best, ms: o.ms })
}
