//! NEURAL-SPLIT-01 part G: vision -- classification, faces, objects, the picture and text embeddings, saliency, depth,
//! MobileSAM, CLIP's query tokenizer and embedding, and OWL-ViT -- ported from vision.zig, bpe.zig, clip_text.zig,
//! owl.zig and their bridges in ring_bridge_neural.zig at stzlib 9f08c4dec. The faculties are in part_g/; this file
//! holds the bridges the 19 names of seam.decl call.
//!
//! The pixels cross as the raw bytes of a picture with its width, height and bytes a pixel; boxes come back in
//! those pixels, 0-based. A faculty that runs a model writes its model.run record first (ledger::ran, which also asks
//! the shut list); a shut model, and any failure, answer the name's failure value ([], "" or 0) and leave the sentence
//! in StzEngineNeuralOcrGraphError (ocr_error). stzengineneuralvisionms answers the compute time of the last vision
//! call, stzengineneuralvisionsamlast the last mask's [predicted IoU, which of the four masks, 1 when the last embed
//! found its picture already encoded].
//!
//! Differences from the Zig column, by rule:
//! * the arguments are typed: a size, a count or an id that is negative or a fraction, a threshold or a point that is
//!   not finite, and a text where a number is wanted are refused naming the argument (the Zig turns each into a
//!   number, and a negative size or count stops the host);
//! * the sentence a failure leaves is that failure's own, whole (the Zig keeps an older one when the failing path sets
//!   none, and cuts it at 256 bytes);
//! * stzengineneuralowlheads runs the OWL vision model, so it writes the model.run record and asks the shut list as
//!   stzengineneuralowlfind does (the Zig's runs it with neither, so a shut model still ran there);
//! * the faculties' own differences are in part_g/vision.rs, owl.rs, clip_text.rs and graph.rs.

pub mod bpe;
pub mod clip_text;
pub mod graph;
pub mod owl;
pub mod resize;
pub mod unicode;
pub mod vision;

use crate::ledger;
use crate::ocr_error;
use std::sync::{Mutex, PoisonError};
use stz_seam::Item;
use vision::Picture;

/// The compute time of the last vision call (ms), and the last mask's [IoU, which, cached].
struct Last {
    ms: f64,
    sam: [f64; 3],
}

static LAST: Mutex<Last> = Mutex::new(Last { ms: 0.0, sam: [0.0; 3] });

pub(crate) fn set_ms(ms: f64) {
    LAST.lock().unwrap_or_else(PoisonError::into_inner).ms = ms;
}

/// The thread count a bridge passes on: 4 for one below 1.
fn threads(n: i32) -> i32 {
    if n < 1 { 4 } else { n }
}

/// A failure's answer: its sentence kept for StzEngineNeuralOcrGraphError, and the name's failure value.
fn failed<T: Default>(e: &str) -> T {
    ocr_error::set(e.as_bytes());
    T::default()
}

fn num(v: f32) -> Item {
    Item::Num(f64::from(v))
}

fn count(v: usize) -> Item {
    Item::Int(i64::try_from(v).unwrap_or(i64::MAX))
}

fn numbers(v: &[f32]) -> Vec<Item> {
    v.iter().map(|&x| num(x)).collect()
}

fn ids(v: &[i32]) -> Vec<Item> {
    v.iter().map(|&x| Item::Int(i64::from(x))).collect()
}

fn label(labels: &[Vec<u8>], i: usize) -> Item {
    Item::Text(labels.get(i).cloned().unwrap_or_else(|| b"?".to_vec()))
}

/// stzengineneuralvisionclassify(cModel, cPixels, nW, nH, nC, nK, nThreads) -> [ [ cLabel, nScore, nIndex ], ... ] best
/// first
#[allow(clippy::too_many_arguments)]
pub fn classify(model: &[u8], px: &[u8], w: usize, h: usize, c: usize, k: usize, th: i32) -> Vec<Item> {
    if !ledger::ran("classify", model, px.len()) {
        return Vec::new();
    }
    match vision::classify(model, &Picture { px, w, h, c }, k, threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            r.best.iter().map(|cl| Item::List(vec![label(&r.labels, cl.index), num(cl.score), count(cl.index)])).collect()
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionfaces(cModel, cPixels, nW, nH, nC, nScore, nNms, nThreads) -> [ [ x, y, w, h, score, l1x,
/// l1y, ... l5y ], ... ]
#[allow(clippy::too_many_arguments)]
pub fn faces(model: &[u8], px: &[u8], w: usize, h: usize, c: usize, score: f64, nms: f64, th: i32) -> Vec<Item> {
    if !ledger::ran("faces", model, px.len()) {
        return Vec::new();
    }
    match vision::faces(model, &Picture { px, w, h, c }, resize::narrow(score), resize::narrow(nms), threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            r.dets
                .iter()
                .map(|d| {
                    let mut row = vec![num(d.x), num(d.y), num(d.w), num(d.h), num(d.score)];
                    row.extend(d.lm.iter().map(|&v| num(v)));
                    Item::List(row)
                })
                .collect()
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionobjects(cModel, cPixels, nW, nH, nC, nScore, nNms, nThreads, nTiles 0|2) -> [ [ cLabel, score,
/// x, y, w, h, nClass ], ... ]
#[allow(clippy::too_many_arguments)]
pub fn objects(model: &[u8], px: &[u8], w: usize, h: usize, c: usize, score: f64, nms: f64, th: i32, tiles: usize) -> Vec<Item> {
    if !ledger::ran("objects", model, px.len()) {
        return Vec::new();
    }
    match vision::objects(model, &Picture { px, w, h, c }, resize::narrow(score), resize::narrow(nms), tiles, threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            r.dets
                .iter()
                .map(|d| Item::List(vec![label(&r.labels, d.class), num(d.score), num(d.x), num(d.y), num(d.w), num(d.h), count(d.class)]))
                .collect()
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionms() -> the compute time of the last vision call, ms
pub fn ms() -> f64 {
    LAST.lock().unwrap_or_else(PoisonError::into_inner).ms
}

/// stzengineneuralclipids(cVocab, cMerges, cText) -> the 16 token ids CLIP reads for a query
pub fn clip_ids(vocab: &[u8], merges: &[u8], text: &[u8]) -> Vec<Item> {
    match clip_text::load(vocab, merges).and_then(|t| clip_text::encode(&t, text)) {
        Ok(v) => ids(&v),
        Err(e) => failed(&e),
    }
}

/// stzengineneuralclipembed(cTextModel, cVocab, cMerges, cText, nThreads) -> the query's embedding, 512 numbers,
/// L2-normalised
pub fn clip_embed(model: &[u8], vocab: &[u8], merges: &[u8], text: &[u8], th: i32) -> Vec<Item> {
    if !ledger::ran("find-by-words", model, text.len()) {
        return Vec::new();
    }
    match clip_text::embed(model, vocab, merges, text, threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            numbers(&r.v)
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralowlfind(cVision, cText, cVocab, cMerges, cQueries (newline-separated), cPixels, nW, nH, nC, nScore,
/// nNms, nThreads) -> [ [ x, y, w, h, score, nQuery (1-based) ], ... ] in the picture's pixels
#[allow(clippy::too_many_arguments)]
pub fn owl_find(vision_m: &[u8], text_m: &[u8], vocab: &[u8], merges: &[u8], queries: &[u8], px: &[u8], w: usize, h: usize, c: usize, score: f64, nms: f64, th: i32) -> Vec<Item> {
    if !ledger::ran("find-by-words", vision_m, px.len()) {
        return Vec::new();
    }
    let p = Picture { px, w, h, c };
    match owl::find(vision_m, text_m, vocab, merges, queries, &p, resize::narrow(score), resize::narrow(nms), threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            r.dets
                .iter()
                .map(|d| Item::List(vec![num(d.x), num(d.y), num(d.w), num(d.h), num(d.score), count(d.class + 1)]))
                .collect()
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralowlscores(cVision, cText, cVocab, cMerges, cQueries, cPixels, nW, nH, nC, nThreads) -> the logit of
/// every patch for every query, patch by patch
#[allow(clippy::too_many_arguments)]
pub fn owl_scores(vision_m: &[u8], text_m: &[u8], vocab: &[u8], merges: &[u8], queries: &[u8], px: &[u8], w: usize, h: usize, c: usize, th: i32) -> Vec<Item> {
    if !ledger::ran("find-by-words", vision_m, px.len()) {
        return Vec::new();
    }
    match owl::scores(vision_m, text_m, vocab, merges, queries, &Picture { px, w, h, c }, threads(th)) {
        Ok(v) => numbers(&v),
        Err(e) => failed(&e),
    }
}

/// stzengineneuralowlpixels(cPixels, nW, nH, nC) -> the tensor OWL-ViT's graph is fed, 768 x 768 x 3 little-endian
/// f32 (NCHW); "" on failure
pub fn owl_pixels(px: &[u8], w: usize, h: usize, c: usize) -> Vec<u8> {
    match owl::pixels(&Picture { px, w, h, c }) {
        Ok(t) => t.iter().flat_map(|v| v.to_le_bytes()).collect(),
        Err(e) => failed(&e),
    }
}

/// stzengineneuralowlheads(cVision, cPixels, nW, nH, nC, nThreads) -> 576 x [ shift, scale ] interleaved: the two
/// per-patch heads of OWL-ViT for a picture
pub fn owl_heads(vision_m: &[u8], px: &[u8], w: usize, h: usize, c: usize, th: i32) -> Vec<Item> {
    if !ledger::ran("find-by-words", vision_m, px.len()) {
        return Vec::new();
    }
    match owl::heads(vision_m, &Picture { px, w, h, c }, threads(th)) {
        Ok(v) => numbers(&v),
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionembedimage(cModel, cPixels, nW, nH, nC, nThreads) -> the picture's embedding, L2-normalised
pub fn embed_image(model: &[u8], px: &[u8], w: usize, h: usize, c: usize, th: i32) -> Vec<Item> {
    if !ledger::ran("embed-image", model, px.len()) {
        return Vec::new();
    }
    match vision::embed_image(model, &Picture { px, w, h, c }, threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            numbers(&r.v)
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionembedtext(cModel, cText, nThreads) -> the text's embedding, L2-normalised, in the pictures'
/// space
pub fn embed_text(model: &[u8], text: &[u8], th: i32) -> Vec<Item> {
    if !ledger::ran("embed-text", model, text.len()) {
        return Vec::new();
    }
    match vision::embed_text(model, text, threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            numbers(&r.v)
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisiontokens(cModel, cText) -> the token ids the text model reads (padded to its fixed length)
pub fn tokens(model: &[u8], text: &[u8]) -> Vec<Item> {
    match vision::tokens(model, text) {
        Ok(v) => ids(&v),
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionsaliency(cModel, cPixels, nW, nH, nC, nThreads) -> the salient-object mask, W x H bytes 0..255
/// ("" on failure)
pub fn saliency(model: &[u8], px: &[u8], w: usize, h: usize, c: usize, th: i32) -> Vec<u8> {
    if !ledger::ran("foreground", model, px.len()) {
        return Vec::new();
    }
    match vision::saliency(model, &Picture { px, w, h, c }, threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            r.px
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisiondepth(cModel, cPixels, nW, nH, nC, nThreads) -> relative inverse depth, W x H float32
/// little-endian bytes ("" on failure)
pub fn depth(model: &[u8], px: &[u8], w: usize, h: usize, c: usize, th: i32) -> Vec<u8> {
    if !ledger::ran("depth", model, px.len()) {
        return Vec::new();
    }
    match vision::depth(model, &Picture { px, w, h, c }, threads(th)) {
        Ok(r) => {
            set_ms(r.ms);
            r.v.iter().flat_map(|v| v.to_le_bytes()).collect()
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionsamembed(cEncoder, cPixels, nW, nH, nC, nThreads) -> the id of the picture's embedding, kept
/// for the prompts that follow (0 on failure)
pub fn sam_embed(model: &[u8], px: &[u8], w: usize, h: usize, c: usize, th: i32) -> u32 {
    if !ledger::ran("object-at", model, px.len()) {
        return 0;
    }
    match vision::sam_embed(model, &Picture { px, w, h, c }, threads(th)) {
        Ok(r) => {
            let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
            last.ms = r.ms;
            last.sam[2] = if r.cached { 1.0 } else { 0.0 };
            r.id
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionsammask(cDecoder, nId, x0, y0, x1, y1, nLabel0, nLabel1, nThreads) -> the mask, W x H bytes 0
/// or 255 ("" on failure). A point is (x0, y0) with label 1 (on the object) or 0 (off it) and label1 = -1; a box is its
/// two corners with labels 2 and 3.
#[allow(clippy::too_many_arguments)]
pub fn sam_mask(model: &[u8], id: u32, x0: f64, y0: f64, x1: f64, y1: f64, l0: f64, l1: f64, th: i32) -> Vec<u8> {
    if !ledger::ran("object-at", model, 0) {
        return Vec::new();
    }
    let pts = [resize::narrow(x0), resize::narrow(y0), resize::narrow(x1), resize::narrow(y1)];
    let labels = [resize::narrow(l0), resize::narrow(l1)];
    match vision::sam_mask(model, id, pts, labels, threads(th)) {
        Ok(r) => {
            let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
            last.ms = r.ms;
            last.sam[0] = f64::from(r.iou);
            last.sam[1] = f64::from(u32::try_from(r.which).unwrap_or(0));
            r.px
        }
        Err(e) => failed(&e),
    }
}

/// stzengineneuralvisionsamlast() -> [ predicted IoU, which of the four masks, 1 when the last embed found its picture
/// already encoded ]
pub fn sam_last() -> Vec<f64> {
    LAST.lock().unwrap_or_else(PoisonError::into_inner).sam.to_vec()
}

/// stzengineneuralvisionsamfree(nId) -> 1: the embedding forgotten (an id that is not kept is no error)
pub fn sam_free(id: u32) -> i32 {
    vision::sam_free(id);
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// channel ch of the pixel at (x, y) is (x*7 + y*13 + ch*29 + seed) % 256: the guard's GPic
    fn gpic(w: usize, h: usize, c: usize, seed: usize) -> Vec<u8> {
        let mut b = Vec::with_capacity(w * h * c);
        for y in 0..h {
            for x in 0..w {
                for ch in 0..c {
                    b.push(u8::try_from((x * 7 + y * 13 + ch * 29 + seed) % 256).unwrap());
                }
            }
        }
        b
    }

    fn rows(v: &[Item]) -> Vec<&Vec<Item>> {
        v.iter()
            .map(|r| match r {
                Item::List(x) => x,
                _ => panic!("a row that is no list"),
            })
            .collect()
    }

    fn f(i: &Item) -> f64 {
        match i {
            Item::Num(x) => *x,
            Item::Int(x) => f64::from(i32::try_from(*x).unwrap()),
            _ => panic!("no number"),
        }
    }

    /// The faculties on the models of the folder STZ_VISION_MODELS names, through part F1's runner: the counts and
    /// invariants neural_guard_g.haro derives from the Zig source. Run when the variable is set.
    #[test]
    fn the_faculties_on_the_models() {
        let _serial = crate::ocr_error::serial();
        let Ok(dir) = std::env::var("STZ_VISION_MODELS") else { return };
        let m = |n: &str| format!("{dir}/{n}").into_bytes();
        let p = gpic(64, 48, 3, 3);
        // classify
        let all = classify(&m("mobilenetv3_large.gguf"), &p, 64, 48, 3, 1000, 4);
        assert_eq!(all.len(), 1000, "classify: {}", String::from_utf8_lossy(&ocr_error::get()));
        let r = rows(&all);
        let sum: f64 = r.iter().map(|x| f(&x[1])).sum();
        assert!((sum - 1.0).abs() < 1e-4, "sum {sum}");
        assert!(r.windows(2).all(|w| f(&w[0][1]) >= f(&w[1][1])));
        let label_of = |i: i64| r.iter().find(|x| x[2] == Item::Int(i)).map(|x| x[0].clone());
        assert_eq!(label_of(0), Some(Item::Text(b"tench, Tinca tinca".to_vec())));
        assert_eq!(classify(&m("mobilenetv3_large.gguf"), &p, 64, 48, 3, 0, 4).len(), 0);
        assert!(ms() > 0.0);
        // faces and objects: every anchor
        let fc = faces(&m("yunet_2023mar.gguf"), &p, 64, 48, 3, 0.0, 2.0, 4);
        assert_eq!(fc.len(), 8400, "faces: {}", String::from_utf8_lossy(&ocr_error::get()));
        assert!(rows(&fc).iter().all(|x| x.len() == 15 && (0.0..=1.0).contains(&f(&x[4]))));
        assert_eq!(faces(&m("yunet_2023mar.gguf"), &p, 64, 48, 3, 1.01, 0.3, 4).len(), 0);
        let ob = objects(&m("yolox_nano.gguf"), &p, 64, 48, 3, 0.0, 2.0, 4, 0);
        assert_eq!(ob.len(), 3549, "objects: {}", String::from_utf8_lossy(&ocr_error::get()));
        assert!(rows(&ob).iter().all(|x| x.len() == 7 && (0.0..=1.0).contains(&f(&x[1]))));
        let q = gpic(64, 64, 3, 3);
        assert_eq!(objects(&m("yolox_nano.gguf"), &q, 64, 64, 3, 0.0, 2.0, 4, 2).len(), 17745);
        assert_eq!(objects(&m("yolox_nano.gguf"), &q, 64, 64, 3, 1.01, 0.45, 4, 0).len(), 0);
        // the CLIP query embedding: Hugging Face's first values
        let (v, mg, t) = (m("owlvit_vocab.json"), m("owlvit_merges.txt"), m("owlvit_text.gguf"));
        let e = clip_embed(&t, &v, &mg, b"a photo of a cat", 4);
        assert_eq!(e.len(), 512, "clip: {}", String::from_utf8_lossy(&ocr_error::get()));
        let golden = [0.011856, 0.052401, -0.081953, -0.039785, -0.023153, 0.064175, -0.067015, 0.062469];
        for (k, g) in golden.iter().enumerate() {
            assert!((f(&e[k]) - g).abs() < 3e-6, "value {k}: {} against {g}", f(&e[k]));
        }
        // OWL: no box above 1, the features kept, the heads
        let vis = m("owlvit_vision.gguf");
        let sc = owl_scores(&vis, &t, &v, &mg, b"cat\ndog", &p, 64, 48, 3, 4);
        assert_eq!(sc.len(), 1152, "owl: {}", String::from_utf8_lossy(&ocr_error::get()));
        assert_eq!(owl_find(&vis, &t, &v, &mg, b"cat\ndog", &p, 64, 48, 3, 1.01, 0.3, 4).len(), 0);
        let found = owl_find(&vis, &t, &v, &mg, b"cat\ndog", &p, 64, 48, 3, 0.0, 2.0, 4);
        assert!(!found.is_empty());
        assert!(ms() == 0.0);
        assert_eq!(owl_heads(&vis, &p, 64, 48, 3, 4).len(), 1152);
        // the picture embedding
        let ei = embed_image(&m("siglip2_vision.gguf"), &p, 64, 48, 3, 4);
        assert_eq!(ei.len(), 768);
        let n: f64 = ei.iter().map(|x| f(x) * f(x)).sum::<f64>().sqrt();
        assert!((n - 1.0).abs() < 1e-5);
        // saliency of a 320 x 320 picture: 0 and 255 both; depth's size
        let big = gpic(320, 320, 3, 4);
        let sal = saliency(&m("u2netp.gguf"), &big, 320, 320, 3, 4);
        assert_eq!(sal.len(), 102_400);
        assert_eq!((sal.iter().min(), sal.iter().max()), (Some(&0), Some(&255)));
        assert_eq!(depth(&m("depth_anything_v2_small.gguf"), &p, 64, 48, 3, 4).len(), 12_288);
        // MobileSAM: kept, cached, masks of 0 and 255, never the first mask
        let s = gpic(64, 48, 3, 7);
        let id = sam_embed(&m("mobile_sam_encoder.gguf"), &s, 64, 48, 3, 4);
        assert!(id >= 1, "sam: {}", String::from_utf8_lossy(&ocr_error::get()));
        assert_eq!(sam_embed(&m("mobile_sam_encoder.gguf"), &s, 64, 48, 3, 4), id);
        assert_eq!(sam_last()[2], 1.0);
        let mask = sam_mask(&m("mobile_sam_decoder.gguf"), id, 20.0, 15.0, 0.0, 0.0, 1.0, -1.0, 4);
        assert_eq!(mask.len(), 3072, "sam mask: {}", String::from_utf8_lossy(&ocr_error::get()));
        assert!(mask.iter().all(|&b| b == 0 || b == 255));
        assert!((1.0..=3.0).contains(&sam_last()[1]));
        assert!(sam_mask(&m("mobile_sam_decoder.gguf"), 99_999, 20.0, 15.0, 0.0, 0.0, 1.0, -1.0, 4).is_empty());
        assert_eq!(ocr_error::get(), b"no picture embedding 99999 (an embedding is kept until 8 newer ones exist)");
    }
}
