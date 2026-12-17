//! An image file in, its text lines out (O3b), ported from engine/src/ocr_pipeline.zig at stzlib 9f08c4dec (`read`
//! and the models, detection, direction and reading steps): the three PP-OCR graphs part F1 runs on ggml -- the
//! detector, the angle classifier, the recogniser -- with RapidOCR's steps and constants (the module header of the Zig
//! file lists them, and what this code does differently from RapidOCR).
//!
//! The graphs stay loaded for the process (the Zig's file-level `cached`, one static Mutex here, held for the whole of
//! a read): the detector and the classifier are shared, a recogniser is loaded the first time a page asks for it (at
//! most eight), and a new folder replaces them all.
//!
//! Differences from the Zig column, each by rule:
//! * STZ_OCR_CROP_PAD is read whole: the Zig reads it into a 16-byte buffer, and a longer value reads as 0. A value
//!   the crop's margin has no size for (negative, NaN, past usize once multiplied by a line's height) is refused, where
//!   the Zig's @intFromFloat stops the host;
//! * a detector map or a recogniser output shorter than its shape says, an output dimension below 0, and a map of
//!   2^32 cells or more are refused, where the Zig reads past its slice or its @intCast stops the host;
//! * the run's clock is the monotonic one (the Zig reads the wall clock's nanoseconds): the same milliseconds, immune
//!   to a clock that is set while a page is read.

use super::Fail;
use super::image::{Image, crop, join_path, load_image, new_image, resize, rot90, rot180, zeros};
use super::num::{cut_i64, cut_usize, fu, zclamp};
use crate::part_f1::ocr_graph::{self as graph, Model, set_error, txt};
use std::ffi::{CStr, c_int};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;
use stz_ggml::ffi as g;

// RapidOCR's constants (config.yaml, Global / Det / Cls / Rec)
const MAX_SIDE: f64 = 2000.0;
const MIN_SIDE: f64 = 30.0;
const MIN_HEIGHT: f64 = 30.0;
const WIDTH_HEIGHT_RATIO: f64 = 8.0;
const DET_LIMIT: f64 = 736.0;
const DET_THRESH: f32 = 0.3;
const BOX_THRESH: f64 = 0.5;
const UNCLIP: f64 = 1.6;
const MIN_SIZE: f64 = 3.0;
const MAX_CANDIDATES: usize = 1000;
const LINE_DY: f64 = 10.0;
const CLS_H: usize = 48;
const CLS_W: usize = 192;
const CLS_THRESH: f32 = 0.9;
const REC_H: usize = 48;
const REC_W: usize = 320;
const TEXT_SCORE: f64 = 0.5;

/// The network's input: [1, 3, H, W] in channels B, G, R, each (x/255 - 0.5)/0.5; columns beyond the image's width stay
/// 0.
fn tensor_of(im: &Image, w_total: usize) -> Result<Vec<f32>, Fail> {
    let plane = im.h * w_total;
    let mut t: Vec<f32> = zeros(plane * 3)?;
    for y in 0..im.h {
        for x in 0..im.w {
            let s = im.at(x, y);
            let i = y * w_total + x;
            t[i] = (f32::from(s[2]) / 255.0 - 0.5) / 0.5;
            t[plane + i] = (f32::from(s[1]) / 255.0 - 0.5) / 0.5;
            t[2 * plane + i] = (f32::from(s[0]) / 255.0 - 0.5) / 0.5;
        }
    }
    Ok(t)
}

fn round32(v: f64) -> Result<usize, Fail> {
    let r = (v / 32.0).round() * 32.0;
    if r < 32.0 { Ok(32) } else { cut_usize(r, "a side rounded to 32") }
}

// ---- the models -----------------------------------------------------------------------------------------------------------

/// A recogniser and its dictionary (the CTC classes in output order, carried in its GGUF by the converter).
struct Rec {
    name: Vec<u8>,
    model: Model,
    chars: Vec<Vec<u8>>,
    rtl: bool,
    use_cls: bool,
}

struct Models {
    dir: Vec<u8>,
    det: Model,
    cls: Model,
    recs: Vec<Rec>,
}

const MAX_RECS: usize = 8;

static CACHED: Mutex<Option<Models>> = Mutex::new(None);

fn models<'a>(cached: &'a mut Option<Models>, dir: &[u8]) -> Result<&'a mut Models, Fail> {
    if cached.as_ref().is_some_and(|m| m.dir != dir) {
        // a new folder replaces them: freed in the Zig's order (det, cls, the recognisers)
        if let Some(m) = cached.take() {
            let Models { det, cls, recs, .. } = m;
            drop(det);
            drop(cls);
            drop(recs);
        }
    }
    if cached.is_none() {
        let det = graph::load(&join_path(dir, b"ppocr_det.gguf")).map_err(|e| Fail::Err(e.0))?;
        let cls = graph::load(&join_path(dir, b"ppocr_cls.gguf")).map_err(|e| Fail::Err(e.0))?;
        *cached = Some(Models { dir: dir.to_vec(), det, cls, recs: Vec::new() });
    }
    cached.as_mut().ok_or(Fail::Err("OutOfMemory"))
}

/// The key's id in a model's GGUF, -1 when absent (gguf_find_key).
fn find_key(m: &Model, key: &CStr) -> i64 {
    // SAFETY: the model's live GGUF context and a C string.
    unsafe { g::gguf_find_key(m.gguf_ptr(), key.as_ptr()) }
}

/// The value's type of a key id (any array: GGUF_TYPE_ARRAY), -1 for an id that is not a key.
fn kind_of(m: &Model, id: i64) -> c_int {
    // SAFETY: the model's live GGUF context.
    let n = unsafe { g::gguf_get_n_kv(m.gguf_ptr()) };
    if id < 0 || id >= n {
        return -1;
    }
    // SAFETY: as above, and a valid id.
    unsafe { g::gguf_get_kv_type(m.gguf_ptr(), id) }
}

/// An array of strings by key id (gguf_read.zig's arrN with T_STR, then arrStr per item), None when it is not one.
fn strings(m: &Model, id: i64) -> Result<Option<Vec<Vec<u8>>>, Fail> {
    if kind_of(m, id) != g::GGUF_TYPE_ARRAY {
        return Ok(None);
    }
    // SAFETY: the model's live GGUF context and a valid id of an array.
    if unsafe { g::gguf_get_arr_type(m.gguf_ptr(), id) } != g::GGUF_TYPE_STRING {
        return Ok(None);
    }
    // SAFETY: as above.
    let n = unsafe { g::gguf_get_arr_n(m.gguf_ptr(), id) };
    let mut out: Vec<Vec<u8>> = Vec::new();
    out.try_reserve_exact(n).map_err(|_| Fail::Err("OutOfMemory"))?;
    for i in 0..n {
        // SAFETY: an array of strings with n items, i below n.
        let p = unsafe { g::gguf_get_arr_str(m.gguf_ptr(), id, i) };
        if p.is_null() {
            // the Zig's `.?` stops the host on a null item; ggml answers none for an array of strings
            return Err(Fail::Stop("a recogniser's dictionary holds a null item (the Zig's .? stops the host)".into()));
        }
        // SAFETY: a C string owned by the live context.
        out.push(unsafe { CStr::from_ptr(p) }.to_bytes().to_vec());
    }
    Ok(Some(out))
}

/// A string value by key, `dflt` when absent or of another type (gguf_read.zig's strOr).
fn str_or(m: &Model, key: &CStr, dflt: &[u8]) -> Vec<u8> {
    let id = find_key(m, key);
    if kind_of(m, id) != g::GGUF_TYPE_STRING {
        return dflt.to_vec();
    }
    // SAFETY: the model's live GGUF context and a valid id of a string value.
    let p = unsafe { g::gguf_get_val_str(m.gguf_ptr(), id) };
    if p.is_null() {
        return dflt.to_vec();
    }
    // SAFETY: a C string owned by the live context.
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

/// The recogniser named `file` in the models folder ("" = ppocr_rec.gguf, the Latin/CJK one), loaded once.
fn recognizer<'a>(m: &'a mut Models, file: &[u8]) -> Result<&'a Rec, Fail> {
    let name: &[u8] = if file.is_empty() { b"ppocr_rec.gguf" } else { file };
    if let Some(i) = m.recs.iter().position(|r| r.name == name) {
        return Ok(&m.recs[i]);
    }
    if m.recs.len() == MAX_RECS {
        set_error(&txt!("more than ", MAX_RECS, " recognisers asked for in one process"));
        return Err(Fail::Err("TooManyRecognisers"));
    }
    let rec = graph::load(&join_path(&m.dir, name)).map_err(|e| Fail::Err(e.0))?;
    let kid = find_key(&rec, c"stz.ocr.character");
    if kid < 0 {
        set_error(&txt!(
            "the recogniser ",
            name,
            " carries no dictionary (stz.ocr.character): re-convert it with tools/onnx_to_gguf.py"
        ));
        return Err(Fail::Err("NoDictionary"));
    }
    let Some(chars) = strings(&rec, kid)? else {
        set_error(&txt!("the recogniser ", name, ": stz.ocr.character is not a list of strings"));
        return Err(Fail::Err("NoDictionary"));
    };
    let rtl = str_or(&rec, c"stz.ocr.direction", b"") == b"rtl";
    let use_cls = str_or(&rec, c"stz.ocr.classifier", b"") != b"off";
    m.recs.push(Rec { name: name.to_vec(), model: rec, chars, rtl, use_cls });
    Ok(&m.recs[m.recs.len() - 1])
}

// ---- detection ------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box4 {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub score: f64,
}

/// The detector's probability map turned into boxes in the coordinates of an image dw x dh, in reading order.
pub fn boxes_of(pred: &[f32], mw: usize, mh: usize, dw: usize, dh: usize, rtl: bool) -> Result<Vec<Box4>, Fail> {
    let n = mw * mh;
    if pred.len() < n {
        return Err(Fail::Stop("the detector's map is shorter than its shape (the Zig reads past it)".into()));
    }
    if n > 0 && u32::try_from(n - 1).is_err() {
        return Err(Fail::Stop("a detector map of 2^32 cells or more (the Zig's @intCast stops the host)".into()));
    }
    let bit: Vec<u8> = pred[..n].iter().map(|&p| u8::from(p > DET_THRESH)).collect();
    // the 2x2 dilation (anchor at its centre: each pixel takes the max of itself, its left, its top, its top-left)
    let mut mask: Vec<u8> = zeros(n)?;
    for y in 0..mh {
        for x in 0..mw {
            let mut v = bit[y * mw + x];
            if x > 0 {
                v |= bit[y * mw + x - 1];
            }
            if y > 0 {
                v |= bit[(y - 1) * mw + x];
                if x > 0 {
                    v |= bit[(y - 1) * mw + x - 1];
                }
            }
            mask[y * mw + x] = v;
        }
    }
    // 8-connected regions, each with its bounding rectangle
    let mut seen: Vec<u8> = zeros(n)?;
    let mut stack: Vec<usize> = Vec::new();
    let mut out: Vec<Box4> = Vec::new();
    let fw = fu(mw);
    let fh = fu(mh);
    let fdw = fu(dw);
    let fdh = fu(dh);
    let mut regions: usize = 0;
    for start in 0..n {
        if mask[start] == 0 || seen[start] != 0 {
            continue;
        }
        if regions >= MAX_CANDIDATES {
            break;
        }
        regions += 1;
        let (mut x0, mut y0) = (start % mw, start / mw);
        let (mut x1, mut y1) = (x0, y0);
        seen[start] = 1;
        stack.push(start);
        while let Some(p) = stack.pop() {
            let px = p % mw;
            let py = p / mw;
            x0 = x0.min(px);
            x1 = x1.max(px);
            y0 = y0.min(py);
            y1 = y1.max(py);
            for yy in py.saturating_sub(1)..=(py + 1).min(mh - 1) {
                for xx in px.saturating_sub(1)..=(px + 1).min(mw - 1) {
                    let q = yy * mw + xx;
                    if mask[q] != 0 && seen[q] == 0 {
                        seen[q] = 1;
                        stack.push(q);
                    }
                }
            }
        }
        let w = fu(x1 - x0);
        let h = fu(y1 - y0);
        if w.min(h) < MIN_SIZE {
            continue;
        }
        // the mean probability over the rectangle (box_score_fast)
        let mut sum: f64 = 0.0;
        for yy in y0..=y1 {
            for xx in x0..=x1 {
                sum += f64::from(pred[yy * mw + xx]);
            }
        }
        let score = sum / fu((x1 - x0 + 1) * (y1 - y0 + 1));
        if score < BOX_THRESH {
            continue;
        }
        // the unclip: every side moves out by area * ratio / perimeter
        let d = w * h * UNCLIP / (2.0 * (w + h));
        if w.min(h) + 2.0 * d < MIN_SIZE + 2.0 {
            continue;
        }
        let mut b = Box4 {
            x0: zclamp(((fu(x0) - d) / fw * fdw).round(), 0.0, fdw),
            y0: zclamp(((fu(y0) - d) / fh * fdh).round(), 0.0, fdh),
            x1: zclamp(((fu(x1) + d) / fw * fdw).round(), 0.0, fdw),
            y1: zclamp(((fu(y1) + d) / fh * fdh).round(), 0.0, fdh),
            score,
        };
        // filter_det_res: clipped to the last pixel, and dropped when 3 px or less on a side
        b.x0 = b.x0.min(fdw - 1.0);
        b.x1 = b.x1.min(fdw - 1.0);
        b.y0 = b.y0.min(fdh - 1.0);
        b.y1 = b.y1.min(fdh - 1.0);
        if (b.x1 - b.x0).trunc() <= 3.0 || (b.y1 - b.y0).trunc() <= 3.0 {
            continue;
        }
        out.push(b);
    }
    // reading order: by top (stable), a new line where consecutive tops differ by 10 or more, then by left
    out.sort_by(|a, b| a.y0.partial_cmp(&b.y0).unwrap_or(std::cmp::Ordering::Equal));
    let mut keyed: Vec<(usize, Box4)> = Vec::new();
    let mut line: usize = 0;
    for (i, b) in out.iter().enumerate() {
        if i > 0 && b.y0 - out[i - 1].y0 >= LINE_DY {
            line += 1;
        }
        keyed.push((line, *b));
    }
    // within a line, left to right -- or right to left when the script is (the right edge leads)
    keyed.sort_by(|a, b| {
        a.0.cmp(&b.0).then_with(|| {
            let o = if rtl { b.1.x1.partial_cmp(&a.1.x1) } else { a.1.x0.partial_cmp(&b.1.x0) };
            o.unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    Ok(keyed.into_iter().map(|k| k.1).collect())
}

// ---- direction ------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    L,
    R,
    N,
}

/// The class of a codepoint for putting a visual right-to-left line back in logical order.
fn dir_of(cp: u32) -> Dir {
    let a = |c: char| u32::from(c);
    if (a('0')..=a('9')).contains(&cp) || (a('A')..=a('Z')).contains(&cp) || (a('a')..=a('z')).contains(&cp) {
        return Dir::L;
    }
    if (0x0660..=0x0669).contains(&cp) || (0x06F0..=0x06F9).contains(&cp) {
        return Dir::L;
    }
    if (0x00C0..=0x024F).contains(&cp) && cp != 0x00D7 && cp != 0x00F7 {
        return Dir::L;
    }
    if (0x0590..=0x08FF).contains(&cp) || (0xFB1D..=0xFDFF).contains(&cp) || (0xFE70..=0xFEFF).contains(&cp) {
        return Dir::R;
    }
    if (0x0370..=0x058F).contains(&cp) {
        return Dir::L;
    }
    Dir::N
}

/// A line the recogniser read in VISUAL order put back in LOGICAL order, the paragraph being right to left: the runs
/// are taken in reverse, a right-to-left run reversed codepoint by codepoint, a left-to-right run kept as it is; a
/// neutral between two left-to-right characters belongs to their run, any other neutral is right to left. Text that is
/// not UTF-8 is left as it is.
pub fn logical_order(text: &mut Vec<u8>) {
    let Ok(s) = std::str::from_utf8(text) else { return };
    let cps: Vec<char> = s.chars().collect();
    let n = cps.len();
    if n == 0 {
        return;
    }
    let mut dirs: Vec<Dir> = cps.iter().map(|&c| dir_of(u32::from(c))).collect();
    // resolve the neutrals: L only when the strong characters on both sides are L
    let mut i = 0usize;
    while i < n {
        if dirs[i] != Dir::N {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < n && dirs[j] == Dir::N {
            j += 1;
        }
        let before = if i > 0 { dirs[i - 1] } else { Dir::R };
        let after = if j < n { dirs[j] } else { Dir::R };
        let d = if before == Dir::L && after == Dir::L { Dir::L } else { Dir::R };
        for v in &mut dirs[i..j] {
            *v = d;
        }
        i = j;
    }
    // the runs, last first
    let mut out = String::new();
    let mut end = n;
    while end > 0 {
        let mut start = end - 1;
        while start > 0 && dirs[start - 1] == dirs[end - 1] {
            start -= 1;
        }
        if dirs[end - 1] == Dir::L {
            out.extend(&cps[start..end]);
        } else {
            out.extend(cps[start..end].iter().rev());
        }
        end = start;
    }
    *text = out.into_bytes();
}

// ---- reading --------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Line {
    pub text: Vec<u8>,
    pub score: f64,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub flipped: bool,
}

pub struct ReadResult {
    pub lines: Vec<Line>,
    /// regions the detector kept (lines dropped for low confidence included)
    pub boxes: usize,
    /// lines the angle classifier called upside down
    pub votes_180: usize,
    pub ms_det: f64,
    pub ms_cls: f64,
    pub ms_rec: f64,
    pub ms_total: f64,
}

fn ms(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1000.0
}

/// A margin added left and right of each line before it is recognised, as a fraction of the line's height:
/// STZ_OCR_CROP_PAD=<fraction>, read as Zig's parseFloat(f64) reads it; 0 when absent or not a number.
fn crop_pad() -> f64 {
    let Some(v) = std::env::var_os("STZ_OCR_CROP_PAD") else { return 0.0 };
    let Some(s) = v.to_str() else { return 0.0 };
    crate::part_f1::zigparse::parse_f64(s.as_bytes()).unwrap_or(0.0)
}

/// The output's first two ggml dimensions as sizes (a negative one is refused: the Zig's @intCast stops the host).
fn dims2(o: &graph::Output) -> Result<(usize, usize), Fail> {
    let a = usize::try_from(o.ne[0]).map_err(|_| Fail::Stop("a graph's output has a negative dimension".into()))?;
    let b = usize::try_from(o.ne[1]).map_err(|_| Fail::Stop("a graph's output has a negative dimension".into()))?;
    Ok((a, b))
}

fn i64_of(v: usize) -> Result<i64, Fail> {
    i64::try_from(v).map_err(|_| Fail::Err("OutOfMemory"))
}

/// Reads the text lines of one image file with the graphs in models_dir: ppocr_det.gguf, ppocr_cls.gguf and the
/// recogniser `rec_file` ("" = ppocr_rec.gguf).
pub fn read(models_dir: &[u8], rec_file: &[u8], image_path: &[u8], n_threads: c_int) -> Result<ReadResult, Fail> {
    let t_all = Instant::now();
    graph::clear_error();
    let mut guard = CACHED.lock().unwrap_or_else(PoisonError::into_inner);
    let m = models(&mut guard, models_dir)?;
    // the recogniser is loaded (or found) first, then the models it shares the cache with are borrowed beside it
    let rec_index = {
        let name: &[u8] = if rec_file.is_empty() { b"ppocr_rec.gguf" } else { rec_file };
        recognizer(m, rec_file)?;
        m.recs.iter().position(|r| r.name == name).ok_or(Fail::Err("OutOfMemory"))?
    };
    let m: &Models = m;
    let rc = &m.recs[rec_index];
    let mut res = ReadResult { lines: Vec::new(), boxes: 0, votes_180: 0, ms_det: 0.0, ms_cls: 0.0, ms_rec: 0.0, ms_total: 0.0 };

    let orig = load_image(image_path)?;

    // 1. within 2000 px (and at least 30) -- each a multiple of 32 only when a resize happens
    let mut ratio_w: f64 = 1.0;
    let mut ratio_h: f64 = 1.0;
    let mut page = {
        let mut cur = crop(&orig, 0, 0, orig.w, orig.h)?;
        let fw = fu(cur.w);
        let fh = fu(cur.h);
        if fw.max(fh) > MAX_SIDE {
            let r = MAX_SIDE / fw.max(fh);
            let nw = round32((fw * r).trunc())?;
            let nh = round32((fh * r).trunc())?;
            cur = resize(&cur, nw, nh)?;
            ratio_w = fw / fu(nw);
            ratio_h = fh / fu(nh);
        }
        let gw = fu(cur.w);
        let gh = fu(cur.h);
        if gw.min(gh) < MIN_SIDE {
            let r = MIN_SIDE / gw.min(gh);
            let nw = round32((gw * r).trunc())?;
            let nh = round32((gh * r).trunc())?;
            cur = resize(&cur, nw, nh)?;
            ratio_w = fu(orig.w) / fu(nw);
            ratio_h = fu(orig.h) / fu(nh);
        }
        cur
    };
    // the letterbox of a thin strip
    let mut pad_top: usize = 0;
    {
        let fw = fu(page.w);
        let fh = fu(page.h);
        if fh <= MIN_HEIGHT || fw / fh > WIDTH_HEIGHT_RATIO {
            let new_h = (fw / WIDTH_HEIGHT_RATIO).trunc().max(MIN_HEIGHT) * 2.0;
            pad_top = cut_usize(((new_h - fh).abs() / 2.0).trunc(), "the letterbox")?;
            let mut lb = new_image(page.w, page.h + 2 * pad_top)?;
            let at = pad_top * page.w * 3;
            lb.px[at..at + page.px.len()].copy_from_slice(&page.px);
            page = lb;
        }
    }

    // 2. the detector
    let t_det = Instant::now();
    let boxes = {
        let fw = fu(page.w);
        let fh = fu(page.h);
        let mut r: f64 = 1.0;
        if fw.min(fh) < DET_LIMIT {
            r = DET_LIMIT / fw.min(fh);
        }
        let dw = round32((fw * r).trunc())?;
        let dh = round32((fh * r).trunc())?;
        let din = resize(&page, dw, dh)?;
        let t = tensor_of(&din, dw)?;
        let o = graph::run(&m.det, &t, [1, 3, i64_of(dh)?, i64_of(dw)?], n_threads).map_err(|e| Fail::Err(e.0))?;
        // the map is [1, 1, H, W]: ggml ne = [W, H, 1, 1]
        let (mw, mh) = dims2(&o)?;
        boxes_of(&o.data, mw, mh, page.w, page.h, rc.rtl)?
    };
    res.ms_det = ms(t_det);
    res.boxes = boxes.len();

    // 5. the classifier VOTES, and the page is turned over only when most of its lines vote "180"
    let mut page_flip = false;
    if rc.use_cls && !boxes.is_empty() {
        let t_cls = Instant::now();
        let mut votes: usize = 0;
        let mut voters: usize = 0;
        for b in &boxes {
            let cw = cut_usize((b.x1 - b.x0).trunc(), "a box's width")?;
            let ch = cut_usize((b.y1 - b.y0).trunc(), "a box's height")?;
            if cw == 0 || ch == 0 {
                continue;
            }
            let mut im = crop(&page, cut_i64(b.x0, "a box's x0")?, cut_i64(b.y0, "a box's y0")?, cw, ch)?;
            if fu(im.h) / fu(im.w) >= 1.5 {
                im = rot90(&im)?;
            }
            let ratio = fu(im.w) / fu(im.h);
            let rw = CLS_W.min(cut_usize((fu(CLS_H) * ratio).ceil(), "a line's width at the classifier")?);
            let ci = resize(&im, rw.max(1), CLS_H)?;
            let t = tensor_of(&ci, CLS_W)?;
            let o = graph::run(&m.cls, &t, [1, 3, i64_of(CLS_H)?, i64_of(CLS_W)?], n_threads).map_err(|e| Fail::Err(e.0))?;
            voters += 1;
            if o.data.len() >= 2 && o.data[1] > o.data[0] && o.data[1] > CLS_THRESH {
                votes += 1;
            }
        }
        page_flip = votes * 2 > voters;
        res.votes_180 = votes;
        res.ms_cls = ms(t_cls);
    }

    let pt = fu(pad_top);
    let ow = fu(orig.w);
    let oh = fu(orig.h);
    let show_lines = std::env::var_os("STZ_OCR_LINES").is_some_and(|v| !v.is_empty());
    let mut text: Vec<u8> = Vec::new();
    for b in &boxes {
        // 6. the crop, the quarter turn of a tall one, the page's turn if it voted for one
        let cw = cut_usize((b.x1 - b.x0).trunc(), "a box's width")?;
        let ch = cut_usize((b.y1 - b.y0).trunc(), "a box's height")?;
        if cw == 0 || ch == 0 {
            continue;
        }
        let padx = cut_usize((crop_pad() * fu(ch)).round(), "STZ_OCR_CROP_PAD times a line's height")?;
        let padx_i = i64_of(padx)?;
        let wide = padx.checked_mul(2).and_then(|p| p.checked_add(cw)).ok_or(Fail::Err("OutOfMemory"))?;
        let mut im = crop(&page, cut_i64(b.x0, "a box's x0")? - padx_i, cut_i64(b.y0, "a box's y0")?, wide, ch)?;
        if fu(im.h) / fu(im.w) >= 1.5 {
            im = rot90(&im)?;
        }
        let ratio = fu(im.w) / fu(im.h);
        let mut flipped = false;
        if page_flip {
            rot180(&mut im);
            flipped = true;
        }
        // 7. the recogniser and the CTC decode
        let t_rec = Instant::now();
        let max_ratio = (fu(REC_W) / fu(REC_H)).max(ratio);
        let tw = cut_usize((fu(REC_H) * max_ratio).trunc(), "a line's width at the recogniser")?;
        let rw = tw.min(cut_usize((fu(REC_H) * ratio).ceil(), "a line's width at the recogniser")?);
        let ri = resize(&im, rw.max(1), REC_H)?;
        let t = tensor_of(&ri, tw)?;
        let o = graph::run(&rc.model, &t, [1, 3, i64_of(REC_H)?, i64_of(tw)?], n_threads).map_err(|e| Fail::Err(e.0))?;
        // [1, T, C]: ggml ne = [C, T, 1]
        let (nc, nt) = dims2(&o)?;
        if o.data.len() < nc.checked_mul(nt).unwrap_or(usize::MAX) {
            return Err(Fail::Stop("the recogniser's output is shorter than its shape (the Zig reads past it)".into()));
        }
        text.clear();
        let mut conf_sum: f64 = 0.0;
        let mut conf_n: usize = 0;
        let mut prev: usize = usize::MAX;
        for ti in 0..nt {
            let row = &o.data[ti * nc..ti * nc + nc];
            let mut best: usize = 0;
            for (k, &v) in row.iter().enumerate() {
                if v > row[best] {
                    best = k;
                }
            }
            if best != 0 && best != prev {
                if best < rc.chars.len() {
                    text.extend_from_slice(&rc.chars[best]);
                }
                conf_sum += f64::from(row[best]);
                conf_n += 1;
            }
            prev = best;
        }
        res.ms_rec += ms(t_rec);
        let score = if conf_n == 0 { 0.0 } else { conf_sum / fu(conf_n) };
        if rc.rtl {
            logical_order(&mut text);
        }
        // STZ_OCR_LINES=1 prints every box the detector kept, the dropped lines too (stderr): box, confidence, text
        if show_lines {
            use std::io::Write as _;
            let mut e = std::io::stderr().lock();
            let head = format!(
                "[ocr line] {:.0},{:.0},{:.0},{:.0} {:.2}{} ",
                b.x0,
                b.y0,
                b.x1,
                b.y1,
                score,
                if score < TEXT_SCORE { " DROPPED" } else { "" }
            );
            let _ = e.write_all(head.as_bytes());
            let _ = e.write_all(&text);
            let _ = e.write_all(b"\n");
        }
        if score < TEXT_SCORE {
            continue;
        }
        // back to the coordinates of the file: the letterbox removed, the resize undone
        res.lines.push(Line {
            text: text.clone(),
            score,
            x0: zclamp(b.x0 * ratio_w, 0.0, ow),
            y0: zclamp((b.y0 - pt) * ratio_h, 0.0, oh),
            x1: zclamp(b.x1 * ratio_w, 0.0, ow),
            y1: zclamp((b.y1 - pt) * ratio_h, 0.0, oh),
            flipped,
        });
    }
    res.ms_total = ms(t_all);
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_to_left_line_is_put_back_in_logical_order() {
        let _serial = crate::ocr_error::serial();
        // visual "CBA" of three Arabic letters reads back reversed; a number inside keeps its order
        let mut t = "\u{0628}\u{0627}".as_bytes().to_vec();
        logical_order(&mut t);
        assert_eq!(t, "\u{0627}\u{0628}".as_bytes().to_vec());
        let mut t2 = "2026 \u{0628}\u{0627}".as_bytes().to_vec();
        logical_order(&mut t2);
        // the runs last first: the Arabic run reversed, the space (between a digit and a letter: right to left), then
        // the number as it is
        assert_eq!(t2, "\u{0627}\u{0628} 2026".as_bytes().to_vec());
        let mut t3 = "20,000".as_bytes().to_vec();
        logical_order(&mut t3);
        assert_eq!(t3, b"20,000".to_vec());
    }

    #[test]
    fn two_regions_on_one_line_read_left_to_right() {
        let _serial = crate::ocr_error::serial();
        // a 40 x 20 map with two blocks on the same rows, the right one first in raster order of nothing: the left one
        let (mw, mh) = (40usize, 20usize);
        let mut pred = vec![0.0f32; mw * mh];
        for y in 5..15 {
            for x in 2..12 {
                pred[y * mw + x] = 0.9;
            }
            for x in 22..36 {
                pred[y * mw + x] = 0.9;
            }
        }
        let b = boxes_of(&pred, mw, mh, 40, 20, false).unwrap();
        assert_eq!(b.len(), 2);
        assert!(b[0].x0 < b[1].x0);
        let r = boxes_of(&pred, mw, mh, 40, 20, true).unwrap();
        assert!(r[0].x1 > r[1].x1);
    }
}
