//! Find what WORDS name in a picture: OWL-ViT (google/owlvit-base-patch32) on ggml (IM9f), ported from owl.zig at stzlib
//! 9f08c4dec.
//!
//! The vision graph (a CLIP ViT-B/32 at 768 x 768, 576 patches) gives, per patch, a class embedding (512), a logit
//! shift, a raw logit scale and a box (cx, cy, w, h in 0..1); the query side is clip_text.rs. What this file does is
//! what the reference does around the graph:
//!   preprocess   the picture SQUASHED to 768 x 768 (PIL bicubic), normalised with CLIP's mean and std
//!   per patch    e = the class embedding, L2-normalised; scale = elu(raw) + 1; logit(q) = (e . query_q + shift) *
//!                scale; score = sigmoid(logit)
//!   per query    the patches at or above the threshold, boxes in the picture's own pixels, NMS within the query
//! The LAST picture's graph output is kept, so a second set of words about the same picture pays only for the words,
//! and a query's embedding is kept for the process.
//!
//! Differences from the Zig column, by rule: the kept graph output is keyed by the SHA-256 of the model's path, the
//! sizes and the pixels (the Zig's key is a 64-bit FNV, so two pictures of one hash were answered alike); a kept query
//! embedding is keyed by the text model, the vocabulary, the merges AND the words (the Zig's leaves out the vocabulary
//! and the merges); a graph output of another size than 576 x 518 is a failure with its sentence in both.

use super::clip_text;
use super::graph;
use super::resize::{self, PilFilter, f32_of};
use super::vision::{self, Det, Picture};
use crate::sha256::Sha256;
use std::sync::{Mutex, PoisonError};
use stz_zmath::ZigMath32;

const SIDE: usize = 768;
pub const PATCHES: usize = 576;
const DIM: usize = 512;
/// DIM + shift + scale + 4 box numbers
const WIDTH: usize = 518;
const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
const STD: [f32; 3] = [0.268_629_54, 0.261_302_58, 0.275_777_11];

struct Features {
    key: [u8; 32],
    f: Vec<f32>,
}

static LAST: Mutex<Option<Features>> = Mutex::new(None);
static QUERIES: Mutex<Vec<(Vec<u8>, Vec<f32>)>> = Mutex::new(Vec::new());

/// The pixel tensor the graph reads: NCHW, 768 x 768, CLIP-normalised.
pub fn pixels(p: &Picture) -> Result<Vec<f32>, String> {
    p.check()?;
    let rgb = resize::to_rgb(p.px, p.w, p.h, p.c);
    let mut rs = vec![0u8; SIDE * SIDE * 3];
    resize::resize_pil(PilFilter::Bicubic, 3, &rgb, p.w, p.h, SIDE, SIDE, &mut rs);
    let plane = SIDE * SIDE;
    let mut t = vec![0.0f32; plane * 3];
    for i in 0..plane {
        for ch in 0..3 {
            t[ch * plane + i] = (f32::from(rs[i * 3 + ch]) / 255.0 - MEAN[ch]) / STD[ch];
        }
    }
    Ok(t)
}

fn features_key(vision_path: &[u8], p: &Picture) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(&u64::try_from(vision_path.len()).unwrap_or(0).to_le_bytes());
    h.update(vision_path);
    for v in [p.w, p.h, p.c] {
        h.update(&u64::try_from(v).unwrap_or(0).to_le_bytes());
    }
    h.update(p.px);
    h.finish()
}

/// The graph output for a picture (kept), its compute time (0 when kept) and whether it was kept.
fn features(vision_path: &[u8], p: &Picture, n_threads: i32) -> Result<(Vec<f32>, f64, bool), String> {
    p.check()?;
    let key = features_key(vision_path, p);
    if let Some(last) = LAST.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
        && last.key == key
    {
        return Ok((last.f.clone(), 0.0, true));
    }
    let m = graph::model_for(vision_path)?;
    let t = pixels(p)?;
    let o = graph::run(&m, &t, [1, 3, 768, 768], n_threads)?;
    if o.data.len() != PATCHES * WIDTH {
        return Err(format!("owl: the graph gave {} numbers, {} were expected", o.data.len(), PATCHES * WIDTH));
    }
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(Features { key, f: o.data.clone() });
    Ok((o.data, o.ms, false))
}

fn query_vec(text_path: &[u8], vocab: &[u8], merges: &[u8], q: &[u8], n_threads: i32) -> Result<Vec<f32>, String> {
    let mut kb: Vec<u8> = Vec::new();
    for part in [text_path, vocab, merges] {
        kb.extend_from_slice(&u64::try_from(part.len()).unwrap_or(0).to_le_bytes());
        kb.extend_from_slice(part);
    }
    kb.extend_from_slice(q);
    if let Some((_, v)) = QUERIES.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(k, _)| *k == kb) {
        return Ok(v.clone());
    }
    let e = clip_text::embed(text_path, vocab, merges, q, n_threads)?;
    QUERIES.lock().unwrap_or_else(PoisonError::into_inner).push((kb, e.v.clone()));
    Ok(e.v)
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).zexp())
}

/// The query vectors of the newline-separated words, in order.
fn query_vecs(text_path: &[u8], vocab: &[u8], merges: &[u8], queries: &[u8], n_threads: i32) -> Result<Vec<Vec<f32>>, String> {
    queries.split(|&c| c == b'\n').map(|q| query_vec(text_path, vocab, merges, q, n_threads)).collect()
}

/// A patch's class embedding, L2-normalised (+1e-6), and its logit scale (elu + 1).
fn patch(row: &[f32]) -> ([f32; DIM], f32) {
    let ss: f64 = row[..DIM].iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    let inv = resize::narrow(1.0 / (ss.sqrt() + 1e-6));
    let mut e = [0.0f32; DIM];
    for (o, &x) in e.iter_mut().zip(&row[..DIM]) {
        *o = x * inv;
    }
    let raw = row[DIM + 1];
    let scale = if raw > 0.0 { raw + 1.0 } else { raw.zexp() };
    (e, scale)
}

fn dot(e: &[f32; DIM], q: &[f32]) -> f32 {
    let mut d = 0.0f32;
    for i in 0..DIM.min(q.len()) {
        d += e[i] * q[i];
    }
    d
}

pub struct Found {
    /// x, y, w, h in the picture's pixels; class = the index of the query (0-based)
    pub dets: Vec<Det>,
    /// the graph's compute time for THIS call (0 when the picture's features were kept)
    pub ms: f64,
    pub cached: bool,
}

/// Every patch's score for every query; those at or above thr become boxes, suppressed within each query.
#[allow(clippy::too_many_arguments)]
pub fn find(vision_path: &[u8], text_path: &[u8], vocab: &[u8], merges: &[u8], queries: &[u8], p: &Picture, thr: f32, nms_thr: f32, n_threads: i32) -> Result<Found, String> {
    p.check()?;
    let qv = query_vecs(text_path, vocab, merges, queries, n_threads)?;
    let (f, ms, cached) = features(vision_path, p, n_threads)?;
    let fw = f32_of(p.w);
    let fh = f32_of(p.h);
    let mut cands: Vec<Det> = Vec::new();
    for pi in 0..PATCHES {
        let row = &f[pi * WIDTH..(pi + 1) * WIDTH];
        let (e, scale) = patch(row);
        let shift = row[DIM];
        for (qi, q) in qv.iter().enumerate() {
            let score = sigmoid((dot(&e, q) + shift) * scale);
            if score < thr {
                continue;
            }
            let (cx, cy, bw, bh) = (row[DIM + 2], row[DIM + 3], row[DIM + 4], row[DIM + 5]);
            let x0 = 0.0f32.max((cx - bw / 2.0) * fw);
            let y0 = 0.0f32.max((cy - bh / 2.0) * fh);
            let x1 = fw.min((cx + bw / 2.0) * fw);
            let y1 = fh.min((cy + bh / 2.0) * fh);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            cands.push(Det { x: x0, y: y0, w: x1 - x0, h: y1 - y0, score, class: qi, lm: [0.0; 10] });
        }
    }
    Ok(Found { dets: vision::nms(cands, nms_thr, true), ms, cached })
}

/// The two per-patch HEADS of a picture: for each of the 576 patches its logit shift and its logit scale (elu + 1),
/// interleaved.
pub fn heads(vision_path: &[u8], p: &Picture, n_threads: i32) -> Result<Vec<f32>, String> {
    let (f, _, _) = features(vision_path, p, n_threads)?;
    let mut out = Vec::with_capacity(PATCHES * 2);
    for pi in 0..PATCHES {
        let row = &f[pi * WIDTH..(pi + 1) * WIDTH];
        let raw = row[DIM + 1];
        out.push(row[DIM]);
        out.push(if raw > 0.0 { raw + 1.0 } else { raw.zexp() });
    }
    Ok(out)
}

/// The LOGIT of every patch for every query, patch by patch, without threshold or suppression.
#[allow(clippy::too_many_arguments)]
pub fn scores(vision_path: &[u8], text_path: &[u8], vocab: &[u8], merges: &[u8], queries: &[u8], p: &Picture, n_threads: i32) -> Result<Vec<f32>, String> {
    p.check()?;
    let qv = query_vecs(text_path, vocab, merges, queries, n_threads)?;
    let (f, _, _) = features(vision_path, p, n_threads)?;
    let mut out = vec![0.0f32; PATCHES * qv.len()];
    for pi in 0..PATCHES {
        let row = &f[pi * WIDTH..(pi + 1) * WIDTH];
        let (e, scale) = patch(row);
        for (qi, q) in qv.iter().enumerate() {
            out[pi * qv.len() + qi] = (dot(&e, q) + row[DIM]) * scale;
        }
    }
    Ok(out)
}
