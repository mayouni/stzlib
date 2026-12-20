//! NEURAL-SPLIT-01 part H: the vision-language model and speech -- a picture or a page described in words by the loaded
//! decoder, and a recording heard by Whisper -- ported from vlm.zig, whisper.zig, neural_gen.zig lines 1564-1704 and
//! their bridges in ring_bridge_neural.zig at stzlib 9f08c4dec. The faculties are in part_h/; this file holds the
//! bridges the 16 names of seam.decl call.
//!
//! The projector (the vision tower and its connector) and the Whisper model each live in one process-wide slot, kept
//! while the same path is asked for; the decoder is part D's generator over part C's model. A faculty that runs a
//! model writes its model.run record first (ledger::ran, which also asks the shut list); a shut model, and any
//! failure, answer the name's failure value ("", [] or 0) and leave the sentence in StzEngineNeuralOcrGraphError
//! (ocr_error). The locks are taken in one order: the projector's (part_h::vlm), then part D's, then part C's; the
//! projector's, then part I's tower.
//!
//! Differences from the Zig column, by rule:
//! * the arguments are typed: a size, a count or a thread count that is a fraction, a size that is negative, and a
//!   text where a number is wanted are refused naming the argument (the Zig turns each into a number, and a negative
//!   size stops the host);
//! * stzengineneuralvlmtop answers as many rows as asked, up to the vocabulary (the Zig keeps 64: a fixed array), in
//!   one order -- logit descending, the lower id first between equal logits, a NaN last -- where the Zig's scan never
//!   takes a logit at or below -3.4e38 and answers id 0 with that floor in its place;
//! * a size whose products pass usize (w x h x c, a page's tiles and views) is a refusal where the Zig's overflow stops
//!   the host: "" with the pixels' sentence, and for a page whose views pass usize, "vlm: SizeMismatch"; vlmgrid
//!   answers [] for such a page;
//! * the sentences are kept whole, the paths in them byte for byte (the Zig cuts them at 256 or 300 bytes);
//! * the faculties' own differences are in part_h/vlm.rs, whisper.rs and entry.rs.

pub mod entry;
pub mod ffi;
pub mod mem;
pub mod vlm;
pub mod whisper;

use crate::ledger;
use crate::ocr_error;
use crate::part_d::{session, state};
use crate::part_g;
use mem::zeros;
use std::ffi::c_int;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;
use stz_seam::Item;

/// The parts of a sentence, one after another (a path crosses byte for byte).
pub(crate) fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// The last picture's ms, and [the picture's ms, the words' ms, tokens made] of the last description.
struct Stats {
    ms: f64,
    picture: f64,
    words: f64,
    made: usize,
}

static STATS: Mutex<Stats> = Mutex::new(Stats { ms: 0.0, picture: 0.0, words: 0.0, made: 0 });

fn stats() -> MutexGuard<'static, Stats> {
    STATS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ms_between(a: Instant, b: Instant) -> f64 {
    b.duration_since(a).as_secs_f64() * 1000.0
}

/// The thread count a bridge passes on: 4 for one below 1.
fn threads(n: i32) -> c_int {
    if n < 1 { 4 } else { n }
}

fn count(v: usize) -> Item {
    Item::Int(i64::try_from(v).unwrap_or(i64::MAX))
}

/// A failure's answer: its sentence kept for StzEngineNeuralOcrGraphError, and the name's failure value.
fn failed<T: Default>(e: &[u8]) -> T {
    ocr_error::set(e);
    T::default()
}

/// float32s as their bytes, as the Zig's sliceAsBytes gives them (little-endian)
fn f32_bytes(v: &[f32]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    if out.try_reserve_exact(v.len() * 4).is_err() {
        return out;
    }
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

/// bytes as float32s (a whole number of them, checked by the caller); None when the memory cannot be had
fn f32s(b: &[u8]) -> Option<Vec<f32>> {
    let mut out: Vec<f32> = Vec::new();
    out.try_reserve_exact(b.len() / 4).ok()?;
    out.extend(b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
    Some(out)
}

/// The pixels are w x h x ch bytes, each from 1.
fn pixels_ok(px: &[u8], w: usize, h: usize, ch: usize) -> bool {
    w != 0 && h != 0 && ch != 0 && w.checked_mul(h).and_then(|n| n.checked_mul(ch)) == Some(px.len())
}

fn not_pixels(w: usize, h: usize, ch: usize) -> Vec<u8> {
    format!("vlm: the pixels are not {w} x {h} x {ch}").into_bytes()
}

fn not_width(p: &vlm::Projector, ew: usize) -> Vec<u8> {
    format!("vlm: the loaded decoder reads rows of {ew}, the projector makes {}", p.n_out).into_bytes()
}

fn vlm_failed(e: &str) -> Vec<u8> {
    cat(&[b"vlm: ", e.as_bytes()])
}

/// vlmRowsBytes: the tower's rows for `input` as float32 bytes, the time kept as the last picture's ms.
fn rows_bytes(p: &vlm::Projector, input: &[f32], th: i32) -> Vec<u8> {
    let Ok(mut rows) = zeros::<f32>(p.tokens() * p.n_out) else { return Vec::new() };
    let t0 = Instant::now();
    if let Err(e) = vlm::encode(p, input, threads(th), &mut rows) {
        return failed(&vlm_failed(e));
    }
    stats().ms = ms_between(t0, Instant::now());
    f32_bytes(&rows)
}

/// stzengineneuralvlmembed(cProjector, cPixels, nW, nH, nC, nThreads) -> the picture's rows for the decoder, float32
/// bytes (tokens x width), "" on failure
pub fn vlm_embed(proj: &[u8], px: &[u8], w: usize, h: usize, ch: usize, th: i32) -> Vec<u8> {
    if !ledger::ran("vlm-picture", proj, px.len()) {
        return Vec::new();
    }
    let r = vlm::with_projector(proj, |p| {
        if !pixels_ok(px, w, h, ch) {
            return failed(&not_pixels(w, h, ch));
        }
        let Ok(mut input) = zeros::<f32>(3 * p.image * p.image) else { return Vec::new() };
        if vlm::pixels_for(p, px, w, h, ch, &mut input).is_err() {
            return Vec::new();
        }
        rows_bytes(p, &input, th)
    });
    r.unwrap_or_else(|e| failed(&e))
}

/// stzengineneuralvlmembedinput(cProjector, cInputF32, nThreads) -> the rows for a tower input already prepared (3 x S
/// x S float32 bytes, channel-major)
pub fn vlm_embed_input(proj: &[u8], raw: &[u8], th: i32) -> Vec<u8> {
    if !ledger::ran("vlm-picture", proj, raw.len()) {
        return Vec::new();
    }
    let r = vlm::with_projector(proj, |p| {
        let s = p.image;
        if raw.len() != 3 * s * s * 4 {
            return failed(format!("vlm: the input is {} bytes, not 3 x {s} x {s} floats", raw.len()).as_bytes());
        }
        let Some(input) = f32s(raw) else { return Vec::new() };
        rows_bytes(p, &input, th)
    });
    r.unwrap_or_else(|e| failed(&e))
}

/// stzengineneuralvlmstart(cBefore, cRows, cAfter, nMaxNew) -> 1 when the decoder has read the text, the picture's
/// rows and the text after it, and generation can go on with StzEngineNeuralGenNext; 0 otherwise
pub fn vlm_start(before: &[u8], rows_b: &[u8], after: &[u8], max_new: i32) -> i32 {
    if !ledger::ran_slot("vlm-decode", before.len() + rows_b.len() + after.len()) {
        return 0;
    }
    let n_embd = entry::embd_width();
    let Some(row_bytes) = n_embd.checked_mul(4) else { return 0 };
    if n_embd == 0 || rows_b.len() % row_bytes != 0 {
        return 0;
    }
    let Some(rows) = f32s(rows_b) else { return 0 };
    let mut g = state::lock();
    entry::start_with_rows(&mut g, before, &rows, rows.len() / n_embd, after, max_new)
}

/// stzengineneuralvlmtop(nTop) -> [ [ id, logit ], ... ] the decoder's most likely next tokens after the latest
/// forward, best first
pub fn vlm_top(n: i64) -> Vec<Item> {
    let n = usize::try_from(n.max(0)).unwrap_or(usize::MAX);
    let g = state::lock();
    entry::top(&g, n).into_iter().map(|(id, v)| Item::List(vec![count(id), Item::Num(f64::from(v))])).collect()
}

/// stzengineneuralvlmlastms() -> the milliseconds the last picture took to become rows
pub fn vlm_last_ms() -> f64 {
    stats().ms
}

/// stzengineneuralvlmfeed(nId) -> 1 when the decoder has read the token after the current sequence, else 0
pub fn vlm_feed(id: i32) -> i32 {
    i32::from(entry::feed_token(&mut state::lock(), id))
}

/// The decoder's words after a start, greedy until its end or its count: the text and the tokens made.
fn generate(g: &mut state::Gen) -> (Vec<u8>, usize) {
    let mut text: Vec<u8> = Vec::new();
    let mut n = 0usize;
    while session::gen_next(g) == 1 {
        n += 1;
        text.extend_from_slice(session::gen_chunk(g));
    }
    (text, n)
}

/// The description's times and count kept (vlmstats, vlmlastms), and the vision time part G answers.
fn keep_stats(t0: Instant, t1: Instant, made: usize) {
    let picture = ms_between(t0, t1);
    let words = ms_between(t1, Instant::now());
    {
        let mut s = stats();
        s.ms = picture;
        s.picture = picture;
        s.words = words;
        s.made = made;
    }
    part_g::set_ms(picture + words);
}

fn refused_prompt(g: &state::Gen) -> Vec<u8> {
    format!("vlm: the decoder refused the prompt (error {})", g.last_error).into_bytes()
}

/// stzengineneuralvlmdescribe(cProjector, cPixels, nW, nH, nC, cBefore, cAfter, nMaxNew, nThreads) -> what the loaded
/// decoder says about the picture between the two texts, greedy, until its end token or nMaxNew tokens ("" on
/// failure, the error set)
#[allow(clippy::too_many_arguments)]
pub fn vlm_describe(proj: &[u8], px: &[u8], w: usize, h: usize, ch: usize, before: &[u8], after: &[u8], max_new: i32, th: i32) -> Vec<u8> {
    if !ledger::ran("describe", proj, px.len()) {
        return Vec::new();
    }
    // the picture's rows, under the projector's lock
    let r = vlm::with_projector(proj, |p| -> Option<(Vec<f32>, usize, Instant)> {
        if !pixels_ok(px, w, h, ch) {
            return failed(&not_pixels(w, h, ch));
        }
        let ew = entry::embd_width();
        if ew != p.n_out {
            return failed(&not_width(p, ew));
        }
        let mut input = zeros::<f32>(3 * p.image * p.image).ok()?;
        let mut rows = zeros::<f32>(p.tokens() * p.n_out).ok()?;
        let t0 = Instant::now();
        vlm::pixels_for(p, px, w, h, ch, &mut input).ok()?;
        if let Err(e) = vlm::encode(p, &input, threads(th), &mut rows) {
            return failed(&vlm_failed(e));
        }
        Some((rows, p.tokens(), t0))
    });
    let (rows, tokens, t0) = match r {
        Ok(Some(x)) => x,
        Ok(None) => return Vec::new(),
        Err(e) => return failed(&e),
    };
    let t1 = Instant::now();
    let mut g = state::lock();
    if entry::start_with_rows(&mut g, before, &rows, tokens, after, max_new) == 0 {
        return failed(&refused_prompt(&g));
    }
    let (text, made) = generate(&mut g);
    drop(g);
    keep_stats(t0, t1, made);
    text
}

/// stzengineneuralwhispertranscribe / ...prompted: the words of a 16 kHz mono recording (its first 30 s), greedy
fn transcribe(model: &[u8], wav_path: &[u8], lang: &[u8], prompt: &[u8], n0: i64, th: i32) -> Vec<u8> {
    let Some(wav) = whisper::read_recording(wav_path) else {
        return failed(&cat(&[b"whisper: cannot read the recording ", wav_path]));
    };
    if !ledger::ran("hear", model, wav.len()) {
        return Vec::new();
    }
    let mut w = whisper::lock();
    if let Err(e) = whisper::load(&mut w, model) {
        return failed(&e);
    }
    let pcm = match whisper::wav_samples(&wav) {
        Ok(p) => p,
        Err(e) => {
            return failed(&cat(&[
                b"whisper: the recording ",
                wav_path,
                b" is not one this reads (",
                e.as_bytes(),
                b": 16 kHz, mono, 16-bit PCM or 32-bit float)",
            ]));
        }
    };
    let n_max = if !(1..=440).contains(&n0) { 96 } else { usize::try_from(n0).unwrap_or(96) };
    match whisper::transcribe_prompted(&mut w, &pcm, lang, prompt, n_max, threads(th)) {
        Ok(text) => text,
        Err(e) => {
            if w.last_error().is_empty() {
                failed(&cat(&[b"whisper: ", e.as_bytes()]))
            } else {
                failed(w.last_error())
            }
        }
    }
}

/// stzengineneuralwhispertranscribe(cModel, cWavFile, cLanguage, nMaxTokens, nThreads) -> the words of a 16 kHz mono
/// recording (16-bit PCM or 32-bit float), greedy; cLanguage is a code or "auto". "" on failure, the error set
pub fn whisper_transcribe(model: &[u8], wav: &[u8], lang: &[u8], n0: i64, th: i32) -> Vec<u8> {
    transcribe(model, wav, lang, b"", n0, th)
}

/// stzengineneuralwhispertranscribeprompted(cModel, cWavFile, cLanguage, cPrompt, nMaxTokens, nThreads) -> as
/// whispertranscribe, the decoder reading cPrompt first
pub fn whisper_transcribe_prompted(model: &[u8], wav: &[u8], lang: &[u8], prompt: &[u8], n0: i64, th: i32) -> Vec<u8> {
    transcribe(model, wav, lang, prompt, n0, th)
}

/// stzengineneuralwhisperlanguage() -> the language code the last transcription used
pub fn whisper_language() -> Vec<u8> {
    whisper::lock().language().to_vec()
}

/// stzengineneuralwhisperstats() -> [ the log-mel's ms, the encoder's ms, the decoding's ms, tokens made ]
pub fn whisper_stats() -> Vec<Item> {
    let s = whisper::lock().stats();
    let made = stz_seam::exact_i64(s[3]).unwrap_or(0);
    vec![Item::Num(s[0]), Item::Num(s[1]), Item::Num(s[2]), Item::Int(made)]
}

/// stzengineneuralwhisperdump(cWhich) -> the last recording's "mel", "encoder" or "logits" as float32 bytes
pub fn whisper_dump(which: &[u8]) -> Vec<u8> {
    f32_bytes(whisper::lock().dump(which))
}

/// stzengineneuralvlmgrid(nW, nH, nLongest, nTile) -> [ rows, cols, canvas w, canvas h, views ] of the tiling Idefics3
/// makes of a page (rows and cols are 0 when the page is a single view)
pub fn vlm_grid(w: usize, h: usize, longest: usize, tile: usize) -> Vec<Item> {
    if w == 0 || h == 0 || longest == 0 || tile == 0 {
        return Vec::new();
    }
    match vlm::grid_for(w, h, longest, tile) {
        Some(gr) => [gr.rows, gr.cols, gr.w, gr.h, gr.views()].into_iter().map(count).collect(),
        None => Vec::new(),
    }
}

/// The page's tiles and views for the projector: (views, floats per view), or the sentence when they pass usize.
fn page_sizes(p: &vlm::Projector, w: usize, h: usize, longest: usize) -> Result<(usize, usize), Vec<u8>> {
    let view = 3 * p.image * p.image;
    let nv = vlm::grid_for(w, h, longest, p.image).map(|gr| gr.views()).ok_or_else(|| vlm_failed("SizeMismatch"))?;
    nv.checked_mul(view).ok_or_else(|| vlm_failed("SizeMismatch"))?;
    Ok((nv, view))
}

/// stzengineneuralvlmpageviews(cProjector, cPixels, nW, nH, nC, nLongest) -> the page's views for the tower, float32
/// bytes (views x 3 x S x S, channel-major, the tiles row by row and the whole page last), "" on failure
pub fn vlm_page_views(proj: &[u8], px: &[u8], w: usize, h: usize, ch: usize, longest: usize) -> Vec<u8> {
    let r = vlm::with_projector(proj, |p| {
        if longest == 0 || !pixels_ok(px, w, h, ch) {
            return failed(&not_pixels(w, h, ch));
        }
        let (nv, view) = match page_sizes(p, w, h, longest) {
            Ok(x) => x,
            Err(e) => return failed(&e),
        };
        let Ok(mut buf) = zeros::<f32>(nv * view) else { return Vec::new() };
        if let Err(e) = vlm::page_views(p, px, w, h, ch, longest, &mut buf) {
            return failed(&vlm_failed(e));
        }
        f32_bytes(&buf)
    });
    r.unwrap_or_else(|e| failed(&e))
}

/// stzengineneuralvlmpage(cProjector, cPixels, nW, nH, nC, nLongest, cTexts, nMaxNew, nThreads) -> what the loaded
/// decoder says about the page, greedy ("" on failure, the error set). cTexts is the prompt's texts joined by
/// char(31), one more than the views. nMaxNew -1 only reads the prompt ("1"), -2 returns the views' rows
#[allow(clippy::too_many_arguments)]
pub fn vlm_page(proj: &[u8], px: &[u8], w: usize, h: usize, ch: usize, longest: usize, texts_b: &[u8], max_new: i32, th: i32) -> Vec<u8> {
    if !ledger::ran("doc-vlm", proj, px.len()) {
        return Vec::new();
    }
    // the views' rows, under the projector's lock
    let r = vlm::with_projector(proj, |p| -> Option<(Vec<f32>, usize, usize, Instant)> {
        if longest == 0 || !pixels_ok(px, w, h, ch) {
            return failed(&not_pixels(w, h, ch));
        }
        let ew = entry::embd_width();
        if ew != p.n_out {
            return failed(&not_width(p, ew));
        }
        let (nv, view) = match page_sizes(p, w, h, longest) {
            Ok(x) => x,
            Err(e) => return failed(&e),
        };
        let per = p.tokens() * p.n_out;
        let mut inputs = zeros::<f32>(nv * view).ok()?;
        let mut rows = zeros::<f32>(nv.checked_mul(per)?).ok()?;
        let t0 = Instant::now();
        if let Err(e) = vlm::page_views(p, px, w, h, ch, longest, &mut inputs) {
            return failed(&vlm_failed(e));
        }
        for v in 0..nv {
            if let Err(e) = vlm::encode(p, &inputs[v * view..(v + 1) * view], threads(th), &mut rows[v * per..(v + 1) * per]) {
                return failed(&vlm_failed(e));
            }
        }
        Some((rows, nv, p.tokens(), t0))
    });
    let (rows, nv, tokens, t0) = match r {
        Ok(Some(x)) => x,
        Ok(None) => return Vec::new(),
        Err(e) => return failed(&e),
    };
    let t1 = Instant::now();
    // nMaxNew -2: no words, the views' rows themselves (views x tokens x width): a guard's parity
    if max_new == -2 {
        return f32_bytes(&rows);
    }
    let texts: Vec<&[u8]> = texts_b.split(|&b| b == 31).collect();
    if texts.len() != nv + 1 {
        return failed(format!("vlm: the page has {nv} views, so the prompt needs {} texts, not {}", nv + 1, texts.len()).as_bytes());
    }
    let mut g = state::lock();
    if entry::start_with_segments(&mut g, &texts, &rows, tokens, max_new) == 0 {
        return failed(&refused_prompt(&g));
    }
    // nMaxNew -1: the decoder has only read the prompt; vlmtop and vlmfeed go on from there
    if max_new == -1 {
        return b"1".to_vec();
    }
    let (text, made) = generate(&mut g);
    drop(g);
    keep_stats(t0, t1, made);
    text
}

/// stzengineneuralvlmstats() -> [ the picture's ms, the words' ms, tokens made ] of the last description
pub fn vlm_stats() -> Vec<Item> {
    let s = stats();
    vec![Item::Num(s.picture), Item::Num(s.words), count(s.made)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names that run no model and need none: their answers on no model, and their refusals.
    #[test]
    fn the_bridges_without_a_model() {
        let _serial = crate::ocr_error::serial();
        let ints = |v: Vec<Item>| -> Vec<i64> {
            v.into_iter()
                .map(|x| match x {
                    Item::Int(n) => n,
                    _ => -1,
                })
                .collect()
        };
        assert_eq!(ints(vlm_grid(1240, 1754, 2048, 512)), [4, 3, 1536, 2048, 13]);
        assert!(vlm_grid(0, 5, 512, 512).is_empty());
        assert!(vlm_grid(5, 5, 0, 512).is_empty());
        assert!(vlm_grid(5, 5, 512, 0).is_empty());
        assert!(vlm_grid(1, 1, usize::MAX / 2, 1).is_empty());
        assert_eq!(vlm_stats().len(), 3);
        assert_eq!(whisper_stats().len(), 4);
        assert!(whisper_dump(b"nothing").is_empty());
        assert!(vlm_top(-3).is_empty());
        assert!(pixels_ok(&[0; 12], 2, 2, 3));
        assert!(!pixels_ok(&[0; 12], 2, 2, 0));
        assert!(!pixels_ok(&[0; 12], usize::MAX, 2, 3));
        assert_eq!(not_pixels(2, 2, 3), b"vlm: the pixels are not 2 x 2 x 3");
        assert_eq!(f32s(&f32_bytes(&[0.5, -1.5])).unwrap(), [0.5, -1.5]);
        // a recording that cannot be read (a folder under the temp folder that is never made): its sentence, and no
        // run recorded
        let missing = std::env::temp_dir().join("stz-neural-h-absent").join("none.wav").to_string_lossy().into_owned().into_bytes();
        let before = ledger::run_records();
        assert!(whisper_transcribe(b"model.bin", &missing, b"en", 10, 1).is_empty());
        assert_eq!(ocr_error::get(), cat(&[b"whisper: cannot read the recording ", &missing]));
        assert_eq!(ledger::run_records(), before);
        // the models, in this one test: the sentences and the run records are process-wide
        hearing_on_the_model();
        the_picture_on_the_models();
    }

    fn err() -> String {
        String::from_utf8_lossy(&ocr_error::get()).into_owned()
    }

    fn runs() -> f64 {
        ledger::run_records()[0]
    }

    /// float k of float32 bytes
    fn float_at(b: &[u8], k: usize) -> f32 {
        f32::from_le_bytes([b[k * 4], b[k * 4 + 1], b[k * 4 + 2], b[k * 4 + 3]])
    }

    /// a silent 16-bit PCM WAV of `frames` frames
    fn wav16(rate: u32, channels: u16, frames: usize) -> Vec<u8> {
        let data = frames * usize::from(channels) * 2;
        let mut b = b"RIFF".to_vec();
        b.extend_from_slice(&u32::try_from(36 + data).unwrap().to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        b.extend_from_slice(&(channels * 2).to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&u32::try_from(data).unwrap().to_le_bytes());
        b.resize(b.len() + data, 0);
        b
    }

    /// Whisper tiny of the folder STZ_SPEECH_MODELS names on recordings written in a fresh folder under the temp
    /// folder: the counts neural_guard_h.haro's scene H.4 derives from the Zig source. Run when the variable is set.
    fn hearing_on_the_model() {
        let Ok(dir) = std::env::var("STZ_SPEECH_MODELS") else { return };
        let tiny = format!("{dir}/ggml-tiny.bin").into_bytes();
        let tmp = std::env::temp_dir().join(format!("stz-neural-h-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = |n: &str, b: &[u8]| {
            std::fs::write(tmp.join(n), b).unwrap();
            tmp.join(n).to_string_lossy().into_owned().into_bytes()
        };
        let w16 = file("silence16.wav", &wav16(16000, 1, 16000));
        let w44 = file("hz44.wav", &wav16(44100, 1, 4410));
        let junk = file("junk.wav", b"RIFF and nothing a WAV holds");
        let r0 = runs();
        let t = whisper_transcribe(&tiny, &w16, b"en", 2, 4);
        assert_eq!(runs() - r0, 1.0, "{}", err());
        assert_eq!(whisper_language(), b"en", "{}", err());
        let st = whisper_stats();
        assert!(matches!(st[3], Item::Int(n) if (0..=2).contains(&n)));
        let mel = whisper_dump(b"mel");
        assert_eq!(mel.len(), 960_000);
        assert!((0..240_000).all(|k| float_at(&mel, k) == -1.5));
        assert_eq!(whisper_dump(b"encoder").len(), 2_304_000);
        let logits = whisper_dump(b"logits");
        assert_eq!(logits.len(), 207_460);
        assert_eq!(whisper_transcribe_prompted(&tiny, &w16, b"en", b"", 2, 4), t);
        assert_eq!(whisper_dump(b"logits"), logits);
        let _ = whisper_transcribe_prompted(&tiny, &w16, b"en", b"Kano, Zaria and Sokoto", 2, 4);
        assert_eq!(whisper_dump(b"logits").len(), 207_460, "{}", err());
        let _ = whisper_transcribe(&tiny, &w16, b"auto", 1, 4);
        let heard = whisper_language();
        assert!(whisper::LANGUAGES.iter().any(|c| c.as_bytes() == heard));
        assert!(whisper_transcribe(&tiny, &w16, b"xx", 2, 4).is_empty());
        assert_eq!(err(), "whisper: 'xx' is not a language code Whisper knows");
        assert!(whisper_transcribe(&tiny, &junk, b"en", 2, 4).is_empty());
        let shown = |p: &[u8]| String::from_utf8_lossy(p).into_owned();
        assert_eq!(err(), format!("whisper: the recording {} is not one this reads (UnreadWav: 16 kHz, mono, 16-bit PCM or 32-bit float)", shown(&junk)));
        assert!(whisper_transcribe(&tiny, &w44, b"en", 2, 4).is_empty());
        assert_eq!(err(), format!("whisper: the recording {} is not one this reads (NotSixteenKhzMono: 16 kHz, mono, 16-bit PCM or 32-bit float)", shown(&w44)));
        let nosum = file("nosum.bin", b"not a model");
        assert!(whisper_transcribe(&nosum, &w16, b"en", 2, 4).is_empty());
        assert_eq!(err(), format!("whisper: the model {} was refused before parsing (no recorded sha256: no SHA256SUMS line beside it)", shown(&nosum)));
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// SmolVLM-256M of the folder STZ_VISION_MODELS names: the projector's views and rows, then the decoder reading
    /// them (scenes H.2 and H.3 of neural_guard_h.haro). Run when the variable is set.
    fn the_picture_on_the_models() {
        let Ok(dir) = std::env::var("STZ_VISION_MODELS") else { return };
        let m = |n: &str| format!("{dir}/{n}").into_bytes();
        let proj = m("smolvlm_256m_mmproj.gguf");
        let white = vec![255u8; 512 * 512 * 3];
        let page = vec![255u8; 1024 * 512 * 3];
        let pv = vlm_page_views(&proj, &page, 1024, 512, 3, 1024);
        assert_eq!(pv.len(), 9_437_184, "{}", err());
        assert!([0, 393_216, 786_431, 786_432, 1_572_863, 1_572_864, 2_359_295].iter().all(|&k| float_at(&pv, k) == 1.0));
        let r0 = runs();
        let rows = vlm_embed(&proj, &white, 512, 512, 3, 4);
        assert_eq!(rows.len(), 147_456, "{}", err());
        assert_eq!(runs() - r0, 1.0);
        assert!(vlm_last_ms() > 0.0);
        let one = vlm_page_views(&proj, &white, 512, 512, 3, 512);
        assert_eq!(vlm_embed_input(&proj, &one, 4), rows);
        assert!(vlm_embed_input(&proj, b"0123456789", 4).is_empty());
        assert_eq!(err(), "vlm: the input is 10 bytes, not 3 x 512 x 512 floats");
        assert!(vlm_embed(&proj, b"abc", 2, 2, 3, 4).is_empty());
        assert_eq!(err(), "vlm: the pixels are not 2 x 2 x 3");
        assert!(vlm_embed(&m("mobilenetv3_large.gguf"), &white, 512, 512, 3, 4).is_empty());
        assert_eq!(err(), "vlm: the projector type is '', and only idefics3 (SmolVLM, Granite-Docling) is built");
        // the decoder
        assert_eq!(crate::part_c::model_load(&m("smolvlm_256m.gguf")), 1);
        let (before, after) = (&b"<|im_start|>User:"[..], &b" What is in this picture?<end_of_utterance>\nAssistant:"[..]);
        let r0 = runs();
        assert_eq!(vlm_start(before, &rows, after, 4), 1);
        assert_eq!(runs() - r0, 1.0);
        let top5 = vlm_top(5);
        assert_eq!(top5.len(), 5);
        assert_eq!(vlm_top(100).len(), 100);
        let Item::List(best) = &top5[0] else { panic!("a row that is no list") };
        let Item::Int(id) = best[0] else { panic!("an id that is no integer") };
        assert_eq!(vlm_feed(i32::try_from(id).unwrap()), 1);
        assert_eq!(vlm_top(3).len(), 3);
        assert_eq!(vlm_start(before, b"0123456789", after, 4), 0);
        assert_eq!(vlm_start(before, b"", after, 4), 0);
        let r0 = runs();
        let _words = vlm_describe(&proj, &white, 512, 512, 3, before, after, 3, 4);
        assert_eq!(runs() - r0, 1.0, "{}", err());
        assert!(matches!(vlm_stats()[2], Item::Int(n) if (0..=3).contains(&n)));
        let texts = cat(&[before, &[31], b"\n", &[31], b"\n", &[31], after]);
        let pr = vlm_page(&proj, &page, 1024, 512, 3, 1024, &texts, -2, 4);
        assert_eq!(pr.len(), 442_368, "{}", err());
        assert_eq!(pr, cat(&[&rows, &rows, &rows]));
        assert_eq!(vlm_page(&proj, &page, 1024, 512, 3, 1024, &texts, -1, 4), b"1", "{}", err());
        assert!(vlm_page(&proj, &page, 1024, 512, 3, 1024, b"a\x1fb", 3, 4).is_empty());
        assert_eq!(err(), "vlm: the page has 3 views, so the prompt needs 4 texts, not 2");
        let _ = crate::part_c::model_free_name();
    }
}
