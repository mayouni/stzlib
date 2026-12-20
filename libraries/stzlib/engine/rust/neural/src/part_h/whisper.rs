//! Hearing: Whisper's speech recognition on ggml (CLUSTERBENCH-02), ported from whisper.zig at stzlib 9f08c4dec.
//!
//! The model is whisper.cpp's own file: hyperparameters, the mel filters, the vocabulary's bytes, then every tensor by
//! name. The graph is built here by hand on the vendored ggml, as OpenAI's whisper/model.py defines the model:
//!   - the log-mel as whisper/audio.py makes it: 30 s of samples (zeros after the recording), a 400-sample periodic Hann
//!     window every 160 samples on the start-reflected signal, the power spectrum through the file's mel filters,
//!     log10 clamped at 1e-10, floored 8 below its maximum, then (x + 4) / 4
//!   - the encoder: two convolutions (the second of stride 2) with exact GELU, the file's positions, pre-LayerNorm
//!     blocks (eps 1e-5), the key projection without a bias, a last LayerNorm
//!   - the decoder: token and learned positions, causal self-attention, cross-attention over the encoder's 1500 rows,
//!     an MLP, a last LayerNorm, the token embedding as the output projection
//! The cross-attention's keys and values are computed ONCE per recording, in the encoder's graph, and kept; each
//! decoding step recomputes the decoder over its few tokens. The model loads only with its recorded SHA-256 and only
//! when every tensor the graphs read is there and shaped to the file's own sizes; every size read is bounded first.
//!
//! The Zig's file-level variables (the model, the last recording, the language, the counts) are one static Mutex.
//!
//! Differences from the Zig column, by rule: the error text is kept whole (the Zig keeps 300 bytes); a WAV whose last
//! chunk's padding byte runs past the end is refused as unread (the Zig's unsigned subtraction stops the host); the
//! model's file is read, and its weights' and the kept keys' contexts allocated, fallibly (OutOfMemory where ggml_init
//! asserts); a null from ggml is an error where the Zig's `.?` stops the host.

use super::cat;
use super::ffi as hx;
use super::mem::{MetaCtx, data_pool, meta_bytes, zeros};
use crate::ggml_mem::Pool;
use crate::model_digest;
use crate::part_g::graph::path_of;
use crate::part_g::resize::{f32_of, f64_of, narrow};
use std::collections::HashMap;
use std::ffi::{CString, c_int};
use std::io::Read;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;
use stz_ggml::ffi as g;
use stz_zmath::ZigMath;

pub type R<T> = Result<T, &'static str>;

pub const EOT: i32 = 50257;
pub const SOT: i32 = 50258;
pub const TRANSCRIBE: i32 = 50359;
pub const NO_TIMESTAMPS: i32 = 50363;
/// <|startofprev|>: the text after it is context the model reads, not words it says
pub const SOT_PREV: i32 = 50361;
const N_SAMPLES: usize = 480_000;
const N_FFT: usize = 400;
const HOP: usize = 160;
const N_FRAMES: usize = 3000;
const N_BINS: usize = N_FFT / 2 + 1;

/// the languages in the order of their tokens, the first at SOT + 1
pub const LANGUAGES: [&str; 99] = [
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it", "id", "hi", "fi", "vi", "he",
    "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur", "hr", "bg", "lt", "la", "mi", "ml", "cy", "sk", "te", "fa",
    "lv", "bn", "sr", "az", "sl", "kn", "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs", "kk", "sq", "sw", "gl", "mr", "pa",
    "si", "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo", "ht", "ps", "tk", "nn",
    "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln", "ha", "ba", "jw", "su",
];

#[derive(Clone, Copy, Default)]
pub struct HParams {
    pub n_vocab: usize,
    pub n_audio_ctx: usize,
    pub n_audio_state: usize,
    pub n_audio_head: usize,
    pub n_audio_layer: usize,
    pub n_text_ctx: usize,
    pub n_text_state: usize,
    pub n_text_head: usize,
    pub n_text_layer: usize,
    pub n_mels: usize,
}

pub struct Model {
    path: Vec<u8>,
    weights: Pool,
    pub hp: HParams,
    /// n_mels rows of N_BINS
    filters: Vec<f32>,
    /// the vocabulary's bytes, one after another; word i is words[starts[i]..starts[i + 1]]
    words: Vec<u8>,
    starts: Vec<u32>,
}

impl Model {
    fn tensor(&self, name: &str) -> *mut g::GgmlTensor {
        let Ok(c) = CString::new(name) else { return std::ptr::null_mut() };
        // SAFETY: the model's live weights context and a C string.
        unsafe { g::ggml_get_tensor(self.weights.ctx(), c.as_ptr()) }
    }

    fn need(&self, name: &str) -> R<*mut g::GgmlTensor> {
        let t = self.tensor(name);
        if t.is_null() { Err("MissingTensor") } else { Ok(t) }
    }

    fn word(&self, w: usize) -> &[u8] {
        let (a, b) = (self.starts[w] as usize, self.starts[w + 1] as usize);
        &self.words[a..b]
    }
}

/// The kept cross-attention keys and values, one per decoder layer, in a context of their own (by address).
struct Cross {
    _pool: Pool,
    kc: Vec<usize>,
    vc: Vec<usize>,
}

pub struct Whisper {
    model: Option<Model>,
    err: Vec<u8>,
    // the last recording: its log-mel, the encoder's rows, the logits of the transcription's first step, the keys and values
    mel: Vec<f32>,
    enc: Vec<f32>,
    logits0: Vec<f32>,
    cross: Option<Cross>,
    lang: Vec<u8>,
    /// ms of the log-mel, of the encoder, of the decoding; tokens made
    stats: [f64; 4],
}

static W: Mutex<Whisper> =
    Mutex::new(Whisper { model: None, err: Vec::new(), mel: Vec::new(), enc: Vec::new(), logits0: Vec::new(), cross: None, lang: Vec::new(), stats: [0.0; 4] });

/// Part H's hearing state, locked.
pub fn lock() -> MutexGuard<'static, Whisper> {
    W.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Whisper {
    pub fn last_error(&self) -> &[u8] {
        &self.err
    }
    pub fn language(&self) -> &[u8] {
        &self.lang
    }
    pub fn stats(&self) -> [f64; 4] {
        self.stats
    }
    /// "mel", "encoder" or "logits": the last recording's float32 buffer, for a parity check
    pub fn dump(&self, which: &[u8]) -> &[f32] {
        match which {
            b"mel" => &self.mel,
            b"encoder" => &self.enc,
            b"logits" => &self.logits0,
            _ => &[],
        }
    }
    fn free_recording(&mut self) {
        self.cross = None;
        self.mel = Vec::new();
        self.enc = Vec::new();
        self.logits0 = Vec::new();
    }
    fn free(&mut self) {
        self.free_recording();
        self.model = None;
    }
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

// ---------------------------------------------------------------- the file

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn int(&mut self) -> R<i32> {
        let s = self.b.get(self.at..self.at + 4).ok_or("Truncated")?;
        self.at += 4;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn size(&mut self, max: usize) -> R<usize> {
        let v = self.int()?;
        let u = usize::try_from(v).map_err(|_| "BadSize")?;
        if u > max {
            return Err("BadSize");
        }
        Ok(u)
    }
    fn bytes(&mut self, n: usize) -> R<&[u8]> {
        if self.b.len() - self.at < n {
            return Err("Truncated");
        }
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }
}

struct Header {
    n_dims: usize,
    ne: [i64; 4],
    ty: g::ggml_type,
    name: Vec<u8>,
    nbytes: usize,
}

fn tensor_header(r: &mut Reader) -> R<Header> {
    let n_dims = r.size(4)?;
    let n_name = r.size(63)?;
    let ty = r.int()?;
    if n_dims == 0 {
        return Err("BadTensor");
    }
    let mut ne = [1i64; 4];
    let mut n: usize = 1;
    for slot in ne.iter_mut().take(n_dims) {
        let d = r.size(1 << 20)?;
        if d == 0 {
            return Err("BadTensor");
        }
        *slot = i64::try_from(d).map_err(|_| "BadTensor")?;
        n = n.checked_mul(d).ok_or("BadTensor")?;
    }
    let name = r.bytes(n_name)?.to_vec();
    let (ty, nbytes) = match ty {
        0 => (g::GGML_TYPE_F32, n.checked_mul(4).ok_or("BadTensor")?),
        1 => (g::GGML_TYPE_F16, n.checked_mul(2).ok_or("BadTensor")?),
        _ => return Err("UnreadType"),
    };
    Ok(Header { n_dims, ne, ty, name, nbytes })
}

fn parse(data: &[u8]) -> R<Model> {
    let mut r = Reader { b: data, at: 0 };
    if r.int()? != 0x6767_6D6C {
        return Err("NotWhisper");
    }
    let big = 1 << 20;
    let hp = HParams {
        n_vocab: r.size(big)?,
        n_audio_ctx: r.size(big)?,
        n_audio_state: r.size(1 << 14)?,
        n_audio_head: r.size(1024)?,
        n_audio_layer: r.size(64)?,
        n_text_ctx: r.size(big)?,
        n_text_state: r.size(1 << 14)?,
        n_text_head: r.size(1024)?,
        n_text_layer: r.size(64)?,
        n_mels: r.size(512)?,
    };
    let _ = r.int()?; // ftype: each tensor says its own type
    let no_ts = usize::try_from(NO_TIMESTAMPS).unwrap_or(0);
    if hp.n_audio_ctx * 2 != N_FRAMES
        || hp.n_vocab <= no_ts
        || hp.n_audio_head == 0
        || hp.n_text_head == 0
        || hp.n_audio_state % hp.n_audio_head != 0
        || hp.n_text_state % hp.n_text_head != 0
        || hp.n_text_state != hp.n_audio_state
        || hp.n_text_ctx < 8
    {
        return Err("BadSizes");
    }
    let n_mel = r.size(512)?;
    let n_fft = r.size(4096)?;
    if n_mel != hp.n_mels || n_fft != N_BINS {
        return Err("BadFilters");
    }
    let fb = r.bytes(n_mel * n_fft * 4)?;
    let filters: Vec<f32> = fb.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let n_words = r.size(hp.n_vocab)?;
    let mut starts: Vec<u32> = Vec::with_capacity(n_words + 1);
    let mut words: Vec<u8> = Vec::new();
    for _ in 0..n_words {
        starts.push(u32::try_from(words.len()).map_err(|_| "BadSize")?);
        let n = r.size(1024)?;
        words.extend_from_slice(r.bytes(n)?);
    }
    starts.push(u32::try_from(words.len()).map_err(|_| "BadSize")?);

    // the tensors: a first pass sizes the context, a second fills it
    let first = r.at;
    let mut count = 0usize;
    let mut total = 0usize;
    while r.at < data.len() {
        let t = tensor_header(&mut r)?;
        total = total.checked_add(t.nbytes).ok_or("BadTensor")?;
        r.bytes(t.nbytes)?;
        count += 1;
        if count > 4096 {
            return Err("TooManyTensors");
        }
    }
    // SAFETY: reads a constant.
    let over = unsafe { g::ggml_tensor_overhead() };
    let weights = Pool::new(total + count * (over + 64) + (1 << 20)).ok_or("OutOfMemory")?;
    r.at = first;
    while r.at < data.len() {
        let h = tensor_header(&mut r)?;
        let nd = c_int::try_from(h.n_dims).map_err(|_| "BadTensor")?;
        // SAFETY: the pool's live context, sized for every tensor of the file (the first pass); ne holds n_dims sizes.
        let t = unsafe { hx::ggml_new_tensor(weights.ctx(), h.ty, nd, h.ne.as_ptr()) };
        if t.is_null() {
            return Err("OutOfMemory");
        }
        // SAFETY: a tensor of the live context.
        if unsafe { g::ggml_nbytes(t) } != h.nbytes {
            return Err("BadTensor");
        }
        // the name as ggml_set_name reads the Zig's zero-padded copy: up to its first zero byte
        let end = h.name.iter().position(|&b| b == 0).unwrap_or(h.name.len());
        let name = CString::new(&h.name[..end]).map_err(|_| "BadTensor")?;
        let body = r.bytes(h.nbytes)?;
        // SAFETY: t is a tensor of nbytes contiguous bytes in the pool; the name is at most 63 bytes.
        unsafe {
            g::ggml_set_name(t, name.as_ptr());
            std::slice::from_raw_parts_mut((*t).data.cast::<u8>(), h.nbytes).copy_from_slice(body);
        }
    }
    Ok(Model { path: Vec::new(), weights, hp, filters, words, starts })
}

fn ne_type(t: *mut g::GgmlTensor) -> ([i64; 4], g::ggml_type) {
    // SAFETY: a tensor of the model's live context.
    unsafe { ((*t).ne, (*t).type_) }
}

fn shaped(m: &Model, name: &str, ne: [i64; 4]) -> bool {
    let t = m.tensor(name);
    !t.is_null() && ne_type(t).0 == ne
}

fn vec_of(m: &Model, name: &str, n: i64) -> bool {
    let t = m.tensor(name);
    if t.is_null() {
        return false;
    }
    let (ne, ty) = ne_type(t);
    ty == g::GGML_TYPE_F32 && ne == [n, 1, 1, 1]
}

fn is_f32(m: &Model, name: &str) -> bool {
    let t = m.tensor(name);
    !t.is_null() && ne_type(t).1 == g::GGML_TYPE_F32
}

fn i(v: usize) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// one block's attention (query, key without bias, value, out) and its norm; with `mlp` (or always in the encoder),
/// the MLP pair and its norm too
fn block(m: &Model, side: &str, l: usize, att: &str, d: i64, f: i64, mlp: bool) -> bool {
    let p = format!("{side}.blocks.{l}.");
    for w in ["query", "value", "out"] {
        if !shaped(m, &format!("{p}{att}.{w}.weight"), [d, d, 1, 1]) || !vec_of(m, &format!("{p}{att}.{w}.bias"), d) {
            return false;
        }
    }
    if !shaped(m, &format!("{p}{att}.key.weight"), [d, d, 1, 1]) {
        return false;
    }
    if !vec_of(m, &format!("{p}{att}_ln.weight"), d) || !vec_of(m, &format!("{p}{att}_ln.bias"), d) {
        return false;
    }
    if mlp || side == "encoder" {
        if !shaped(m, &format!("{p}mlp.0.weight"), [d, f, 1, 1]) || !vec_of(m, &format!("{p}mlp.0.bias"), f) {
            return false;
        }
        if !shaped(m, &format!("{p}mlp.2.weight"), [f, d, 1, 1]) || !vec_of(m, &format!("{p}mlp.2.bias"), d) {
            return false;
        }
        if !vec_of(m, &format!("{p}mlp_ln.weight"), d) || !vec_of(m, &format!("{p}mlp_ln.bias"), d) {
            return false;
        }
    }
    true
}

/// THE MODEL'S CONTRACT: every weight the graphs read is there and shaped to the file's sizes.
fn contract(m: &Model) -> bool {
    let hp = m.hp;
    let (d, mm) = (i(hp.n_audio_state), i(hp.n_mels));
    let f = 4 * d;
    if hp.n_audio_layer > 64 || hp.n_text_layer > 64 {
        return false;
    }
    if !shaped(m, "encoder.conv1.weight", [3, mm, d, 1]) || !shaped(m, "encoder.conv1.bias", [1, d, 1, 1]) {
        return false;
    }
    if !shaped(m, "encoder.conv2.weight", [3, d, d, 1]) || !shaped(m, "encoder.conv2.bias", [1, d, 1, 1]) {
        return false;
    }
    if !shaped(m, "encoder.positional_embedding", [d, i(hp.n_audio_ctx), 1, 1]) {
        return false;
    }
    if !is_f32(m, "encoder.conv1.bias") || !is_f32(m, "encoder.conv2.bias") || !is_f32(m, "encoder.positional_embedding") {
        return false;
    }
    for l in 0..hp.n_audio_layer {
        if !block(m, "encoder", l, "attn", d, f, false) {
            return false;
        }
    }
    if !vec_of(m, "encoder.ln_post.weight", d) || !vec_of(m, "encoder.ln_post.bias", d) {
        return false;
    }
    if !shaped(m, "decoder.token_embedding.weight", [d, i(hp.n_vocab), 1, 1]) {
        return false;
    }
    if !shaped(m, "decoder.positional_embedding", [d, i(hp.n_text_ctx), 1, 1]) || !is_f32(m, "decoder.positional_embedding") {
        return false;
    }
    for l in 0..hp.n_text_layer {
        if !block(m, "decoder", l, "attn", d, f, true) || !block(m, "decoder", l, "cross_attn", d, f, false) {
            return false;
        }
    }
    vec_of(m, "decoder.ln.weight", d) && vec_of(m, "decoder.ln.bias", d)
}

/// A file read whole, fallibly, when it is at most `max` bytes.
fn read_max(path: &[u8], max: u64) -> Option<Vec<u8>> {
    let p = path_of(path)?;
    let mut f = std::fs::File::open(p).ok()?;
    let n = f.metadata().ok()?.len();
    if n > max {
        return None;
    }
    let mut v: Vec<u8> = Vec::new();
    v.try_reserve_exact(usize::try_from(n).ok()?).ok()?;
    f.read_to_end(&mut v).ok()?;
    Some(v)
}

/// The recording file's bytes (at most 64 MB, as the Zig bridge reads it).
pub fn read_recording(path: &[u8]) -> Option<Vec<u8>> {
    read_max(path, 64 << 20)
}

/// The model at `path` into the state, loaded once and kept while the same path is asked for; Err with the sentence
/// (also kept for last_error) otherwise.
pub fn load(w: &mut Whisper, path: &[u8]) -> Result<(), Vec<u8>> {
    if w.model.as_ref().is_some_and(|m| m.path == path) {
        return Ok(());
    }
    w.free();
    let fail = |w: &mut Whisper, e: Vec<u8>| {
        w.err.clone_from(&e);
        Err(e)
    };
    let vd = model_digest::verify(path);
    if vd != model_digest::OK {
        let why: &[u8] = if vd == model_digest::ERR_MISMATCH {
            b"its sha256 is not the recorded one"
        } else if vd == model_digest::ERR_UNKNOWN {
            b"no recorded sha256: no SHA256SUMS line beside it"
        } else {
            b"unreadable"
        };
        return fail(w, cat(&[b"whisper: the model ", path, b" was refused before parsing (", why, b")"]));
    }
    let Some(data) = read_max(path, 1 << 32) else {
        return fail(w, cat(&[b"whisper: cannot read the model ", path]));
    };
    let mut m = match parse(&data) {
        Ok(m) => m,
        Err(e) => {
            return fail(w, cat(&[b"whisper: the model ", path, b" is not a whisper.cpp file this engine reads (", e.as_bytes(), b")"]));
        }
    };
    drop(data);
    m.path = path.to_vec();
    if !contract(&m) {
        return fail(w, cat(&[b"whisper: the model ", path, b" has a weight missing or shaped against its own sizes"]));
    }
    w.model = Some(m);
    Ok(())
}

// ---------------------------------------------------------------- the recording

/// 16 kHz mono samples of a WAV file's bytes -- 16-bit PCM or 32-bit IEEE float, plain or extensible -- as floats in
/// [-1, 1); "UnreadWav" or "NotSixteenKhzMono" for any other form.
pub fn wav_samples(bytes: &[u8]) -> R<Vec<f32>> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("UnreadWav");
    }
    let mut at = 12usize;
    let mut fmt_ok = false;
    let mut float32 = false;
    while bytes.len().saturating_sub(at) >= 8 && at <= bytes.len() {
        let id = &bytes[at..at + 4];
        let n = usize::try_from(u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])).map_err(|_| "UnreadWav")?;
        at += 8;
        if n > bytes.len() - at {
            return Err("UnreadWav");
        }
        let body = &bytes[at..at + n];
        let u16_at = |k: usize| u16::from_le_bytes([body[k], body[k + 1]]);
        if id == b"fmt " {
            if n < 16 {
                return Err("UnreadWav");
            }
            let mut format = u16_at(0);
            // WAVE_FORMAT_EXTENSIBLE: the format is the first two bytes of its sub-format's GUID
            if format == 0xFFFE && n >= 26 {
                format = u16_at(24);
            }
            let channels = u16_at(2);
            let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            let bits = u16_at(14);
            float32 = format == 3 && bits == 32;
            fmt_ok = channels == 1 && rate == 16000 && ((format == 1 && bits == 16) || float32);
            if !fmt_ok {
                return Err("NotSixteenKhzMono");
            }
        } else if id == b"data" {
            if !fmt_ok {
                return Err("UnreadWav");
            }
            let mut out: Vec<f32> = Vec::new();
            if float32 {
                out.try_reserve_exact(n / 4).map_err(|_| "OutOfMemory")?;
                out.extend(body.chunks_exact(4).map(|c| f32::from_bits(u32::from_le_bytes([c[0], c[1], c[2], c[3]]))));
            } else {
                out.try_reserve_exact(n / 2).map_err(|_| "OutOfMemory")?;
                out.extend(body.chunks_exact(2).map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0));
            }
            return Ok(out);
        }
        at += n + (n & 1);
    }
    Err("UnreadWav")
}

/// the log-mel of up to 30 s of samples: n_mels rows of N_FRAMES, row-major (the encoder's input as ggml reads it)
fn log_mel(m: &Model, pcm: &[f32], out: &mut [f32]) {
    let n_mels = m.hp.n_mels;
    let mut cos_t = vec![0.0f64; N_BINS * N_FFT];
    let mut sin_t = vec![0.0f64; N_BINS * N_FFT];
    for k in 0..N_BINS {
        for n in 0..N_FFT {
            let a = 2.0 * std::f64::consts::PI * f64_of((k * n) % N_FFT) / f64_of(N_FFT);
            cos_t[k * N_FFT + n] = a.zcos();
            sin_t[k * N_FFT + n] = a.zsin();
        }
    }
    let mut win = [0.0f64; N_FFT];
    for (n, wv) in win.iter_mut().enumerate() {
        *wv = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * f64_of(n) / f64_of(N_FFT)).zcos();
    }
    let used = pcm.len().min(N_SAMPLES);
    // sample i of the start-reflected signal: the first N_FFT/2 mirror samples 1..200, then the recording, then zeros
    let at = |i: usize| -> f64 {
        let j = if i < N_FFT / 2 { N_FFT / 2 - i } else { i - N_FFT / 2 };
        if j < used { f64::from(pcm[j]) } else { 0.0 }
    };
    let mut frame = [0.0f64; N_FFT];
    let mut power = [0.0f64; N_BINS];
    let mut top = -1e30f64;
    let mut tmp = vec![0.0f64; n_mels * N_FRAMES];
    for t in 0..N_FRAMES {
        let mut silent = true;
        for n in 0..N_FFT {
            frame[n] = at(t * HOP + n) * win[n];
            if frame[n] != 0.0 {
                silent = false;
            }
        }
        if silent {
            power.fill(0.0);
        } else {
            for k in 0..N_BINS {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                let cs = &cos_t[k * N_FFT..(k + 1) * N_FFT];
                let sn = &sin_t[k * N_FFT..(k + 1) * N_FFT];
                for n in 0..N_FFT {
                    re += frame[n] * cs[n];
                    im -= frame[n] * sn[n];
                }
                power[k] = re * re + im * im;
            }
        }
        for b in 0..n_mels {
            let f = &m.filters[b * N_BINS..(b + 1) * N_BINS];
            let mut s = 0.0f64;
            for k in 0..N_BINS {
                s += f64::from(f[k]) * power[k];
            }
            let lg = s.max(1e-10).zlog10();
            tmp[b * N_FRAMES + t] = lg;
            top = top.max(lg);
        }
    }
    for (o, &v) in out.iter_mut().zip(tmp.iter()) {
        *o = narrow((v.max(top - 8.0) + 4.0) / 4.0);
    }
}

fn nn(t: *mut g::GgmlTensor) -> R<*mut g::GgmlTensor> {
    if t.is_null() { Err("OutOfMemory") } else { Ok(t) }
}

/// The graph's ops, over a live metadata context.
struct Ops {
    ctx: *mut g::GgmlContext,
}

impl Ops {
    // SAFETY (every method): tensors of live contexts, `ctx` the graph's metadata context.
    fn add(&self, a: *mut g::GgmlTensor, b: *mut g::GgmlTensor) -> R<*mut g::GgmlTensor> {
        nn(unsafe { g::ggml_add(self.ctx, a, b) })
    }
    fn mul_mat(&self, a: *mut g::GgmlTensor, b: *mut g::GgmlTensor) -> R<*mut g::GgmlTensor> {
        nn(unsafe { g::ggml_mul_mat(self.ctx, a, b) })
    }
    fn layer_norm(&self, x: *mut g::GgmlTensor, w: *mut g::GgmlTensor, b: *mut g::GgmlTensor) -> R<*mut g::GgmlTensor> {
        let n = nn(unsafe { g::ggml_norm(self.ctx, x, 1e-5) })?;
        let m = nn(unsafe { g::ggml_mul(self.ctx, n, w) })?;
        self.add(m, b)
    }
    fn split_keys(&self, k: *mut g::GgmlTensor, d: usize, h: usize, n: usize) -> R<*mut g::GgmlTensor> {
        let r = nn(unsafe { g::ggml_reshape_3d(self.ctx, k, i(d / h), i(h), i(n)) })?;
        let p = nn(unsafe { g::ggml_permute(self.ctx, r, 0, 2, 1, 3) })?;
        nn(unsafe { g::ggml_cont(self.ctx, p) })
    }
    fn split_values(&self, v: *mut g::GgmlTensor, d: usize, h: usize, n: usize) -> R<*mut g::GgmlTensor> {
        let r = nn(unsafe { g::ggml_reshape_3d(self.ctx, v, i(d / h), i(h), i(n)) })?;
        let p = nn(unsafe { g::ggml_permute(self.ctx, r, 1, 2, 0, 3) })?;
        nn(unsafe { g::ggml_cont(self.ctx, p) })
    }
    /// attention of `n_q` query rows over keys [hd, n_k, H] and values [n_k, hd, H] already split by head
    fn attend(&self, q: *mut g::GgmlTensor, kk: *mut g::GgmlTensor, vt: *mut g::GgmlTensor, d: usize, h: usize, n_q: usize, causal: bool) -> R<*mut g::GgmlTensor> {
        let hd = d / h;
        let qr = nn(unsafe { g::ggml_reshape_3d(self.ctx, q, i(hd), i(h), i(n_q)) })?;
        let qp = nn(unsafe { g::ggml_cont(self.ctx, nn(g::ggml_permute(self.ctx, qr, 0, 2, 1, 3))?) })?;
        let mut kq = self.mul_mat(kk, qp)?; // [n_k, n_q, H]
        if causal {
            kq = nn(unsafe { hx::ggml_diag_mask_inf(self.ctx, kq, 0) })?;
        }
        kq = nn(unsafe { g::ggml_soft_max_ext(self.ctx, kq, std::ptr::null_mut(), 1.0 / f32_of(hd).sqrt(), 0.0) })?;
        let mut kqv = self.mul_mat(vt, kq)?; // [hd, n_q, H]
        kqv = nn(unsafe { g::ggml_cont(self.ctx, nn(g::ggml_permute(self.ctx, kqv, 0, 2, 1, 3))?) })?;
        nn(unsafe { g::ggml_reshape_2d(self.ctx, kqv, i(d), i(n_q)) })
    }
    fn mlp(&self, m: &Model, side: &str, l: usize, x: *mut g::GgmlTensor) -> R<*mut g::GgmlTensor> {
        let p = format!("{side}.blocks.{l}.");
        let h = self.layer_norm(x, m.need(&format!("{p}mlp_ln.weight"))?, m.need(&format!("{p}mlp_ln.bias"))?)?;
        let a = self.add(self.mul_mat(m.need(&format!("{p}mlp.0.weight"))?, h)?, m.need(&format!("{p}mlp.0.bias"))?)?;
        let u = nn(unsafe { g::ggml_gelu_erf(self.ctx, a) })?;
        self.add(self.mul_mat(m.need(&format!("{p}mlp.2.weight"))?, u)?, m.need(&format!("{p}mlp.2.bias"))?)
    }
}

/// The graph allocated and computed; its allocator is answered (the outputs' data live in its buffer until it is freed).
///
/// # Safety
/// A graph of a live metadata context.
unsafe fn compute(graph: *mut g::GgmlCgraph, n_threads: c_int) -> R<g::ggml_gallocr_t> {
    // SAFETY: as this function's contract says; the work buffer lives until compute returns.
    unsafe {
        let galloc = g::ggml_gallocr_new(g::ggml_backend_cpu_buffer_type());
        if galloc.is_null() {
            return Err("OutOfMemory");
        }
        if !g::ggml_gallocr_alloc_graph(galloc, graph) {
            g::ggml_gallocr_free(galloc);
            return Err("OutOfMemory");
        }
        let mut plan = g::ggml_graph_plan(graph, n_threads, std::ptr::null_mut());
        let mut work: Vec<u8> = Vec::new();
        if plan.work_size > 0 {
            if work.try_reserve_exact(plan.work_size).is_err() {
                g::ggml_gallocr_free(galloc);
                return Err("OutOfMemory");
            }
            work.resize(plan.work_size, 0);
            plan.work_data = work.as_mut_ptr();
        }
        if g::ggml_graph_compute(graph, &raw mut plan) != g::GGML_STATUS_SUCCESS {
            g::ggml_gallocr_free(galloc);
            return Err("ComputeFailed");
        }
        Ok(galloc)
    }
}

/// The floats of a computed tensor.
///
/// # Safety
/// `t` is a computed f32 tensor of at least n floats whose allocator is not freed yet.
unsafe fn floats(t: *mut g::GgmlTensor, n: usize) -> Vec<f32> {
    // SAFETY: as this function's contract says.
    unsafe { std::slice::from_raw_parts((*t).data.cast::<f32>().cast_const(), n).to_vec() }
}

/// The recording through the encoder: keeps its log-mel, the encoder's rows and each decoder layer's cross-attention
/// keys and values, for the decoding steps that follow.
fn encode(w: &mut Whisper, pcm: &[f32], n_threads: c_int) -> R<()> {
    w.free_recording();
    let m = w.model.as_ref().ok_or("NoModel")?;
    let hp = m.hp;
    let (d, t_ctx) = (hp.n_audio_state, hp.n_audio_ctx);
    let t0 = Instant::now();
    // kept from here, as the Zig keeps g_mel even when a later step fails
    w.mel = zeros::<f32>(hp.n_mels * N_FRAMES)?;
    log_mel(m, pcm, &mut w.mel);
    w.stats[0] = ms_since(t0);
    let t1 = Instant::now();
    const MAX_NODES: usize = 8192;
    let meta = MetaCtx::new(meta_bytes(MAX_NODES)).ok_or("OutOfMemory")?;
    let dpool = data_pool(w.mel.len(), 4).ok_or("OutOfMemory")?;
    let o = Ops { ctx: meta.ctx() };
    // SAFETY: the input tensor of the data pool, filled with mel.len() floats.
    let mel_t = unsafe {
        let t = nn(g::ggml_new_tensor_2d(dpool.ctx(), g::GGML_TYPE_F32, i(N_FRAMES), i(hp.n_mels)))?;
        std::slice::from_raw_parts_mut((*t).data.cast::<f32>(), w.mel.len()).copy_from_slice(&w.mel);
        t
    };
    // SAFETY (the graph's construction): tensors of the live metadata, data and weights contexts; every weight's shape
    // was checked at load (the contract).
    let mut x = nn(unsafe { hx::ggml_conv_1d(o.ctx, m.need("encoder.conv1.weight")?, mel_t, 1, 1, 1) })?; // [3000, D]
    x = nn(unsafe { g::ggml_gelu_erf(o.ctx, o.add(x, m.need("encoder.conv1.bias")?)?) })?;
    x = nn(unsafe { hx::ggml_conv_1d(o.ctx, m.need("encoder.conv2.weight")?, x, 2, 1, 1) })?; // [1500, D]
    x = nn(unsafe { g::ggml_gelu_erf(o.ctx, o.add(x, m.need("encoder.conv2.bias")?)?) })?;
    x = nn(unsafe { g::ggml_cont(o.ctx, nn(g::ggml_transpose(o.ctx, x))?) })?; // [D, 1500]
    x = o.add(x, m.need("encoder.positional_embedding")?)?;
    let h = hp.n_audio_head;
    for l in 0..hp.n_audio_layer {
        let res = x;
        let p = format!("encoder.blocks.{l}.");
        let hn = o.layer_norm(x, m.need(&format!("{p}attn_ln.weight"))?, m.need(&format!("{p}attn_ln.bias"))?)?;
        let q = o.add(o.mul_mat(m.need(&format!("{p}attn.query.weight"))?, hn)?, m.need(&format!("{p}attn.query.bias"))?)?;
        let k = o.mul_mat(m.need(&format!("{p}attn.key.weight"))?, hn)?;
        let v = o.add(o.mul_mat(m.need(&format!("{p}attn.value.weight"))?, hn)?, m.need(&format!("{p}attn.value.bias"))?)?;
        let a = o.attend(q, o.split_keys(k, d, h, t_ctx)?, o.split_values(v, d, h, t_ctx)?, d, h, t_ctx, false)?;
        x = o.add(o.add(o.mul_mat(m.need(&format!("{p}attn.out.weight"))?, a)?, m.need(&format!("{p}attn.out.bias"))?)?, res)?;
        x = o.add(o.mlp(m, "encoder", l, x)?, x)?;
    }
    x = o.layer_norm(x, m.need("encoder.ln_post.weight")?, m.need("encoder.ln_post.bias")?)?;
    // SAFETY: x is a tensor of the metadata context.
    unsafe { hx::ggml_set_output(x) };
    // SAFETY: the metadata context, sized for MAX_NODES.
    let graph = unsafe { g::ggml_new_graph_custom(o.ctx, MAX_NODES, false) };
    if graph.is_null() {
        return Err("OutOfMemory");
    }
    // SAFETY: the graph and a tensor of its context.
    unsafe { g::ggml_build_forward_expand(graph, x) };
    let ht = hp.n_text_head;
    let mut kc: Vec<*mut g::GgmlTensor> = Vec::new();
    let mut vc: Vec<*mut g::GgmlTensor> = Vec::new();
    for l in 0..hp.n_text_layer {
        let p = format!("decoder.blocks.{l}.");
        let k = o.mul_mat(m.need(&format!("{p}cross_attn.key.weight"))?, x)?;
        let v = o.add(o.mul_mat(m.need(&format!("{p}cross_attn.value.weight"))?, x)?, m.need(&format!("{p}cross_attn.value.bias"))?)?;
        let (kl, vl) = (o.split_keys(k, d, ht, t_ctx)?, o.split_values(v, d, ht, t_ctx)?);
        // SAFETY: tensors of the graph's context.
        unsafe {
            hx::ggml_set_output(kl);
            hx::ggml_set_output(vl);
            g::ggml_build_forward_expand(graph, kl);
            g::ggml_build_forward_expand(graph, vl);
        }
        kc.push(kl);
        vc.push(vl);
    }
    // SAFETY: the graph built above.
    let galloc = unsafe { compute(graph, n_threads)? };
    // SAFETY: x and the keys and values are computed tensors whose allocator is freed only at the end of this block.
    let (enc, cross) = unsafe {
        let enc = floats(x, d * t_ctx);
        // the keys and values kept, in a context of their own
        let per = d * t_ctx * 4;
        let over = g::ggml_tensor_overhead();
        let cross = Pool::new(2 * hp.n_text_layer * (per + over + 64) + 4096).and_then(|pool| {
            let mut ks = Vec::new();
            let mut vs = Vec::new();
            for (&kl, &vl) in kc.iter().zip(&vc) {
                let (dk, dv) = (hx::ggml_dup_tensor(pool.ctx(), kl), hx::ggml_dup_tensor(pool.ctx(), vl));
                if dk.is_null() || dv.is_null() {
                    return None;
                }
                std::ptr::copy_nonoverlapping((*kl).data.cast::<u8>().cast_const(), (*dk).data.cast::<u8>(), per);
                std::ptr::copy_nonoverlapping((*vl).data.cast::<u8>().cast_const(), (*dv).data.cast::<u8>(), per);
                ks.push(dk.expose_provenance());
                vs.push(dv.expose_provenance());
            }
            Some(Cross { _pool: pool, kc: ks, vc: vs })
        });
        g::ggml_gallocr_free(galloc);
        (enc, cross)
    };
    // the encoder's rows are kept before the keys and values, as the Zig keeps g_enc
    w.enc = enc;
    w.cross = Some(cross.ok_or("OutOfMemory")?);
    w.stats[1] = ms_since(t1);
    Ok(())
}

/// the decoder over `tokens`: the logits of the token after the last one, n_vocab floats into `out`
fn decode_logits(w: &Whisper, tokens: &[i32], n_threads: c_int, out: &mut [f32]) -> R<()> {
    let cross = w.cross.as_ref().ok_or("NotEncoded")?;
    let m = w.model.as_ref().ok_or("NotEncoded")?;
    let hp = m.hp;
    let (d, h) = (hp.n_text_state, hp.n_text_head);
    let n = tokens.len();
    if n == 0 || n > hp.n_text_ctx || out.len() != hp.n_vocab {
        return Err("SizeMismatch");
    }
    const MAX_NODES: usize = 4096;
    let meta = MetaCtx::new(meta_bytes(MAX_NODES)).ok_or("OutOfMemory")?;
    let dpool = data_pool(n, 4).ok_or("OutOfMemory")?;
    let o = Ops { ctx: meta.ctx() };
    // SAFETY: the ids tensor of the data pool, n i32.
    let tok = unsafe {
        let t = nn(g::ggml_new_tensor_1d(dpool.ctx(), g::GGML_TYPE_I32, i(n)))?;
        std::slice::from_raw_parts_mut((*t).data.cast::<i32>(), n).copy_from_slice(tokens);
        t
    };
    let emb = m.need("decoder.token_embedding.weight")?;
    let pos = m.need("decoder.positional_embedding")?;
    // SAFETY (the graph's construction): tensors of the live contexts; the kept keys and values are the encoder's of
    // this model; n is at most n_text_ctx, the positions' count.
    let rows = nn(unsafe { g::ggml_get_rows(o.ctx, emb, tok) })?;
    let pv = nn(unsafe { g::ggml_view_2d(o.ctx, pos, i(d), i(n), (*pos).nb[1], 0) })?;
    let mut x = o.add(rows, pv)?;
    for l in 0..hp.n_text_layer {
        let p = format!("decoder.blocks.{l}.");
        let mut res = x;
        let mut hn = o.layer_norm(x, m.need(&format!("{p}attn_ln.weight"))?, m.need(&format!("{p}attn_ln.bias"))?)?;
        let mut q = o.add(o.mul_mat(m.need(&format!("{p}attn.query.weight"))?, hn)?, m.need(&format!("{p}attn.query.bias"))?)?;
        let k = o.mul_mat(m.need(&format!("{p}attn.key.weight"))?, hn)?;
        let v = o.add(o.mul_mat(m.need(&format!("{p}attn.value.weight"))?, hn)?, m.need(&format!("{p}attn.value.bias"))?)?;
        let mut a = o.attend(q, o.split_keys(k, d, h, n)?, o.split_values(v, d, h, n)?, d, h, n, true)?;
        x = o.add(o.add(o.mul_mat(m.need(&format!("{p}attn.out.weight"))?, a)?, m.need(&format!("{p}attn.out.bias"))?)?, res)?;
        res = x;
        hn = o.layer_norm(x, m.need(&format!("{p}cross_attn_ln.weight"))?, m.need(&format!("{p}cross_attn_ln.bias"))?)?;
        q = o.add(o.mul_mat(m.need(&format!("{p}cross_attn.query.weight"))?, hn)?, m.need(&format!("{p}cross_attn.query.bias"))?)?;
        let (kk, vv) = (std::ptr::with_exposed_provenance_mut(cross.kc[l]), std::ptr::with_exposed_provenance_mut(cross.vc[l]));
        a = o.attend(q, kk, vv, d, h, n, false)?;
        x = o.add(o.add(o.mul_mat(m.need(&format!("{p}cross_attn.out.weight"))?, a)?, m.need(&format!("{p}cross_attn.out.bias"))?)?, res)?;
        x = o.add(o.mlp(m, "decoder", l, x)?, x)?;
    }
    x = o.layer_norm(x, m.need("decoder.ln.weight")?, m.need("decoder.ln.bias")?)?;
    // SAFETY: x is [D, n] of the graph's context; the view is its last row.
    let last = nn(unsafe { g::ggml_view_2d(o.ctx, x, i(d), 1, (*x).nb[1], (n - 1) * (*x).nb[1]) })?;
    let logits = o.mul_mat(emb, last)?; // [n_vocab, 1]
    // SAFETY: the metadata context, sized for MAX_NODES.
    let graph = unsafe { g::ggml_new_graph_custom(o.ctx, MAX_NODES, false) };
    if graph.is_null() {
        return Err("OutOfMemory");
    }
    // SAFETY: the graph and a tensor of its context; logits is computed before its allocator is freed.
    unsafe {
        g::ggml_build_forward_expand(graph, logits);
        let galloc = compute(graph, n_threads)?;
        out.copy_from_slice(std::slice::from_raw_parts((*logits).data.cast::<f32>().cast_const(), out.len()));
        g::ggml_gallocr_free(galloc);
    }
    Ok(())
}

/// the first index of the largest value
fn argmax(v: &[f32]) -> usize {
    let mut best = 0;
    for (i, &x) in v.iter().enumerate() {
        if x > v[best] {
            best = i;
        }
    }
    best
}

/// A prompt's tokens: at each place, the longest word of the vocabulary's text tokens that starts there (whisper.cpp's
/// greedy reading), a byte no word starts with skipped. At most `limit` tokens, the LAST ones kept.
pub fn prompt_tokens(m: &Model, text: &[u8], limit: usize) -> Vec<i32> {
    let mut index: HashMap<&[u8], i32> = HashMap::new();
    let mut longest = 1;
    let eot = usize::try_from(EOT).unwrap_or(0);
    let mut w = 0;
    while w < eot && w + 1 < m.starts.len() {
        let word = m.word(w);
        if !word.is_empty() {
            index.entry(word).or_insert(i32::try_from(w).unwrap_or(0));
            longest = longest.max(word.len());
        }
        w += 1;
    }
    let mut out: Vec<i32> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let mut n = longest.min(text.len() - at);
        while n > 0 {
            if let Some(&id) = index.get(&text[at..at + n]) {
                out.push(id);
                break;
            }
            n -= 1;
        }
        at += if n == 0 { 1 } else { n };
    }
    if out.len() > limit {
        out.drain(..out.len() - limit);
    }
    out
}

/// The recording's words, `prompt` read first behind <|startofprev|> ("" is no prompt): `lang` is a language code, or
/// "auto" for the one the model hears (without the prompt); greedy, at most `max_tokens` tokens. The state's
/// language() then gives the language used.
pub fn transcribe_prompted(w: &mut Whisper, pcm: &[f32], lang: &[u8], prompt: &[u8], max_tokens: usize, n_threads: c_int) -> R<Vec<u8>> {
    w.err.clear();
    encode(w, pcm, n_threads)?;
    let t0 = Instant::now();
    let hp = w.model.as_ref().ok_or("NoModel")?.hp;
    let mut logits = zeros::<f32>(hp.n_vocab)?;
    let sot1 = usize::try_from(SOT + 1).unwrap_or(0);
    let mut li = LANGUAGES.len();
    if lang == b"auto" {
        decode_logits(w, &[SOT], n_threads, &mut logits)?;
        li = argmax(&logits[sot1..sot1 + LANGUAGES.len()]);
    } else {
        if let Some(k) = LANGUAGES.iter().position(|c| c.as_bytes() == lang) {
            li = k;
        }
        if li == LANGUAGES.len() {
            w.err = cat(&[b"whisper: '", lang, b"' is not a language code Whisper knows"]);
            return Err("UnknownLanguage");
        }
    }
    w.lang = LANGUAGES[li].as_bytes().to_vec();
    let mut tokens: Vec<i32> = Vec::new();
    if !prompt.is_empty() {
        // Whisper's own bound: half the text context, less the <|startofprev|> token
        let m = w.model.as_ref().ok_or("NoModel")?;
        let pt = prompt_tokens(m, prompt, hp.n_text_ctx / 2 - 1);
        tokens.push(SOT_PREV);
        tokens.extend_from_slice(&pt);
    }
    let lang_tok = SOT + 1 + i32::try_from(li).unwrap_or(0);
    tokens.extend_from_slice(&[SOT, lang_tok, TRANSCRIBE, NO_TIMESTAMPS]);
    let mut text: Vec<u8> = Vec::new();
    let eot1 = usize::try_from(EOT + 1).unwrap_or(0);
    let mut made = 0usize;
    while made < max_tokens && tokens.len() < hp.n_text_ctx {
        decode_logits(w, &tokens, n_threads, &mut logits)?;
        if made == 0 {
            w.logits0.clone_from(&logits);
        }
        // text tokens and the end only: no special token is chosen
        let next = i32::try_from(argmax(&logits[..eot1])).unwrap_or(EOT);
        if next == EOT {
            break;
        }
        tokens.push(next);
        let wi = usize::try_from(next).unwrap_or(0);
        let m = w.model.as_ref().ok_or("NoModel")?;
        if wi + 1 < m.starts.len() {
            text.extend_from_slice(m.word(wi));
        }
        made += 1;
    }
    w.stats[2] = ms_since(t0);
    w.stats[3] = f64_of(made);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// whisper.zig's own test: a WAV that is not 16 kHz mono 16-bit or float is refused, one that is reads its samples.
    #[test]
    fn the_wav_reader() {
        let mut good: Vec<u8> = vec![
            b'R', b'I', b'F', b'F', 0, 0, 0, 0, b'W', b'A', b'V', b'E', b'f', b'm', b't', b' ', 16, 0, 0, 0, 1, 0, 1, 0, 0x80,
            0x3E, 0, 0, 0, 0x7D, 0, 0, 2, 0, 16, 0, b'd', b'a', b't', b'a', 4, 0, 0, 0, 0, 0x40, 0, 0xC0,
        ];
        assert_eq!(wav_samples(&good).unwrap(), [0.5, -0.5]);
        let flt: Vec<u8> = vec![
            b'R', b'I', b'F', b'F', 0, 0, 0, 0, b'W', b'A', b'V', b'E', b'f', b'm', b't', b' ', 16, 0, 0, 0, 3, 0, 1, 0, 0x80,
            0x3E, 0, 0, 0, 0xFA, 0, 0, 4, 0, 32, 0, b'd', b'a', b't', b'a', 8, 0, 0, 0, 0, 0, 0, 0x3F, 0, 0, 0, 0xBF,
        ];
        assert_eq!(wav_samples(&flt).unwrap(), [0.5, -0.5]);
        good[24] = 0x44; // 44100 Hz
        assert_eq!(wav_samples(&good), Err("NotSixteenKhzMono"));
        assert_eq!(wav_samples(b"RIFF"), Err("UnreadWav"));
        // a chunk of odd length whose padding byte would pass the end: refused, not read past
        let mut odd = b"RIFF\0\0\0\0WAVEjunk".to_vec();
        odd.extend_from_slice(&[1, 0, 0, 0, 7]);
        assert_eq!(wav_samples(&odd), Err("UnreadWav"));
    }
}
