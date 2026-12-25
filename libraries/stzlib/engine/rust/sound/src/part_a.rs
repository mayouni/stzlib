//! SOUND-SPLIT-01 part (a): buffers, files, conversion and the recorder -- ported from engine/src/sound.zig at
//! stzlib 9f08c4dec (every function of it but the synthesis faces, which are part (b)'s), with the bridge's faces
//! from ring_bridge_sound.zig. 29 names.
//!
//! Decode (WAV, FLAC, MP3, by miniaudio's decoder), encode (WAV, by miniaudio's encoder, and to memory by hand),
//! resample (linear, and a windowed sinc of this house's own), channel conversion, the accessors, the offline mix,
//! and the recorder that drains a capture ring into a buffer. Nothing here needs audio hardware.
//!
//! THE BRIDGE'S 1-BASED SEAM: frames and channels are 1-based on the Ring side and 0-based here; a 1-based number
//! below 1 becomes "out of range" (a counted refusal), never frame 0 -- except the frame of `mix_into`, where the Zig
//! reads anything below 1 as frame 0.
//!
//! THE UNICODE TRAP: every path goes to miniaudio's `_w` functions as UTF-16, so a UTF-8 Arabic file name opens. A
//! path that is not UTF-8 is not opened (as the Zig); one that holds a NUL byte is not opened either, where the Zig
//! would open the path cut at the NUL.

use crate::buffers::{
    BAD_ARG, CTR_BUFFERS_LIVE, CTR_COUNT, CTR_DECODE_BYTES, CTR_DECODE_ERRORS, CTR_ENCODE_ERRORS, CTR_ENCODE_FRAMES,
    CTR_FRAMES_DECODED, CTR_RESAMPLE_FRAMES, CTR_STALE_HITS, IO_ERROR, OK, STALE, Sound, UNSUPPORTED, make_id,
    next_generation, sound, split_id, zeros,
};
use crate::ffi;
use crate::num::{f32_of, f64_of_u64, f64_of_usize, i16_trunc, usize_trunc};
use crate::ring::{OwnedRing, round_up_pow2};
use std::ffi::{CString, c_void};
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use stz_zmath::ZigMath;

/// A Ring face's 1-based index as the engine's 0-based one; below 1, an index no buffer has.
fn idx0(v: i64) -> usize {
    if v < 1 { usize::MAX } else { usize::try_from(v - 1).unwrap_or(usize::MAX) }
}

/// A 1-based channel as the engine's 0-based u32: past u32, a channel no buffer has.
fn ch0(v: i64) -> u32 {
    u32::try_from(idx0(v)).unwrap_or(u32::MAX)
}

/// A UTF-8 path as the UTF-16 miniaudio's `_w` functions take, with its terminating 0; None when it is not UTF-8 or
/// holds a NUL.
fn wide(path: &[u8]) -> Option<Vec<u16>> {
    let s = std::str::from_utf8(path).ok()?;
    if s.contains('\0') {
        return None;
    }
    let mut w: Vec<u16> = s.encode_utf16().collect();
    w.push(0);
    Some(w)
}

/// isavailable() -> 1: the portable half needs no hardware
pub fn is_available() -> i32 {
    1
}

/// lasterror() -> the last refusal's words
pub fn last_error() -> Vec<u8> {
    sound().last_error.clone()
}

// ---------------------------------------------------------------- decode

/// What a decode reads: a file, through a buffer of 64 KB, or bytes in memory (sound.zig's Source; the seek that
/// refuses to pass the end is in csrc/ma_shim.c).
enum Input<'a> {
    File { f: std::fs::File, base: u64, held: Vec<u8> },
    Bytes(&'a [u8]),
}

impl Input<'_> {
    /// Up to dst.len() bytes from `pos`; fewer at the end, or when the file cannot be read further.
    fn read_at(&mut self, pos: u64, dst: &mut [u8]) -> usize {
        match self {
            Input::Bytes(b) => {
                let from = usize::try_from(pos).ok().and_then(|p| b.get(p..)).unwrap_or(&[]);
                let k = from.len().min(dst.len());
                dst[..k].copy_from_slice(&from[..k]);
                k
            }
            Input::File { f, base, held } => {
                let mut done = 0;
                while done < dst.len() {
                    let at = pos + u64::try_from(done).unwrap_or(0);
                    let skip = at.checked_sub(*base).and_then(|d| usize::try_from(d).ok()).filter(|d| *d < held.len());
                    let from = if let Some(d) = skip {
                        &held[d..]
                    } else {
                        held.clear();
                        *base = at;
                        let ok = f.seek(SeekFrom::Start(at)).is_ok() && f.by_ref().take(64 * 1024).read_to_end(held).is_ok();
                        if !ok || held.is_empty() {
                            break;
                        }
                        &held[..]
                    };
                    let k = from.len().min(dst.len() - done);
                    dst[done..done + k].copy_from_slice(&from[..k]);
                    done += k;
                }
                done
            }
        }
    }
}

/// The C source's read: `user` is the Input the decoder was opened with.
unsafe extern "C" fn read_input(user: *mut c_void, pos: u64, dst: *mut c_void, n: usize) -> usize {
    // SAFETY: `user` is the Input that `decode` lends for the decoder's whole life, reached by no one else meanwhile;
    // `dst` has room for `n` bytes, as the C glue passes miniaudio's own buffer and length.
    let (input, out) = unsafe { (&mut *user.cast::<Input>(), std::slice::from_raw_parts_mut(dst.cast::<u8>(), n)) };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| input.read_at(pos, out))).unwrap_or(0)
}

/// The opened decoder, closed when dropped.
struct Decoder(*mut c_void);

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: self.0 is a decoder stz_ma_decoder_open answered, closed once, here.
        unsafe { ffi::stz_ma_decoder_close(self.0) };
    }
}

/// readAllFrames: every frame, the length taken as a hint and the buffer grown until the decoder says it is done.
fn read_all_frames(st: &mut Sound, dec: &Decoder, channels: u32) -> Option<(Vec<f32>, usize)> {
    // SAFETY: dec.0 is a live decoder.
    let total = unsafe { ffi::stz_ma_decoder_length(dec.0) };
    let ch = usize::try_from(channels).unwrap_or(0);
    // The length is the FILE's word: a FLAC of 1.6 KB may declare 2^36 samples. What it declares is reserved up to
    // 64 MB; past that the buffer grows with the frames that really arrive.
    let believed = (64 << 20) / size_of::<f32>() / ch.max(1);
    let mut cap: usize = if total > 0 { usize::try_from(total).unwrap_or(usize::MAX).min(believed).max(1) } else { 48000 };
    let Some(mut data) = cap.checked_mul(ch).and_then(zeros) else {
        st.set_err("out of memory allocating the decoded buffer");
        return None;
    };
    let mut frames: usize = 0;
    loop {
        if frames == cap {
            cap = cap.saturating_mul(2);
            let grown = cap.checked_mul(ch).filter(|n| data.try_reserve_exact(n - data.len()).is_ok());
            let Some(n) = grown else {
                st.set_err("out of memory growing the decoded buffer");
                return None;
            };
            data.resize(n, 0.0);
        }
        let mut got: u64 = 0;
        let room = u64::try_from(cap - frames).unwrap_or(0);
        // SAFETY: data holds cap * ch samples, so frames * ch + room * ch fits; dec.0 is live.
        let ok = unsafe { ffi::stz_ma_decoder_read(dec.0, data.as_mut_ptr().add(frames * ch), room, &mut got) };
        frames += usize::try_from(got).unwrap_or(0).min(cap - frames);
        if ok == 0 || got == 0 {
            break;
        }
    }
    data.truncate(frames * ch);
    data.shrink_to_fit();
    Some((data, frames))
}

fn finish_decode(st: &mut Sound, dec: &Decoder) -> i64 {
    let (mut ch, mut rate) = (0u32, 0u32);
    // SAFETY: dec.0 is live; the two outputs are locals.
    unsafe { ffi::stz_ma_decoder_format(dec.0, &mut ch, &mut rate) };
    if ch == 0 || rate == 0 {
        st.bump(CTR_DECODE_ERRORS, 1.0);
        st.set_err("decoder reported no channels or no sample rate");
        return 0;
    }
    let Some((data, frames)) = read_all_frames(st, dec, ch) else {
        st.bump(CTR_DECODE_ERRORS, 1.0);
        return 0;
    };
    st.bump(CTR_FRAMES_DECODED, f64_of_usize(frames));
    st.adopt(data, frames, ch, rate)
}

/// `name` only tells the decoder which format to try first, by its extension.
fn decode(st: &mut Sound, mut input: Input, size: u64, name: &CString, refusal: &str) -> i64 {
    // SAFETY: name ends in 0; `input` outlives the decoder, which is closed before this function returns.
    let dec = unsafe { ffi::stz_ma_decoder_open(name.as_ptr(), size, read_input, (&raw mut input).cast()) };
    if dec.is_null() {
        st.bump(CTR_DECODE_ERRORS, 1.0);
        st.set_err(refusal);
        return 0;
    }
    let dec = Decoder(dec);
    finish_decode(st, &dec)
}

/// loadfile(path) -> a buffer of the file's samples at its own channels and rate, or 0 (lasterror says why)
pub fn load_file(path: &[u8]) -> i64 {
    const REFUSAL: &str = "could not open or decode the file (unknown format, or missing)";
    let mut st = sound();
    let opened = std::str::from_utf8(path).ok().and_then(|p| Some((std::fs::File::open(p).ok()?, CString::new(p).ok()?)));
    let Some((f, name)) = opened else {
        st.bump(CTR_DECODE_ERRORS, 1.0);
        st.set_err(REFUSAL);
        return 0;
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    decode(&mut st, Input::File { f, base: 0, held: Vec::new() }, size, &name, REFUSAL)
}

/// loadmemory(bytes) -> a buffer of the bytes' samples, or 0; the bytes are not kept
pub fn load_memory(bytes: &[u8]) -> i64 {
    let mut st = sound();
    let size = u64::try_from(bytes.len()).unwrap_or(0);
    let id = decode(&mut st, Input::Bytes(bytes), size, &CString::from(c"memory"), "could not decode the memory block (unknown format)");
    if id != 0 {
        st.bump(CTR_DECODE_BYTES, f64_of_usize(bytes.len()));
    }
    id
}

/// newsilent(frames, channels, rate) -> a buffer of silence, or 0 (refused: every one positive, channels 1..64)
pub fn new_silent(frames: usize, channels: u32, rate: u32) -> i64 {
    let mut st = sound();
    if frames == 0 || channels == 0 || channels > 64 || rate == 0 {
        st.refuse("newSilent: frames, channels (1..64) and rate must all be positive");
        return 0;
    }
    let Some(data) = frames.checked_mul(usize::try_from(channels).unwrap_or(0)).and_then(zeros) else {
        st.set_err("out of memory allocating a silent buffer");
        return 0;
    };
    st.adopt(data, frames, channels, rate)
}

// ---------------------------------------------------------------- accessors

/// free(buffer) -> 0, or 2 (stale)
pub fn free(id: i64) -> i32 {
    sound().free(id)
}

/// frames(buffer) -> its frames; -1 stale
pub fn frames(id: i64) -> f64 {
    let mut st = sound();
    st.slot_of(id).map_or(-1.0, |s| f64_of_usize(st.bufs[s].frames))
}

/// channels(buffer) -> its channels; -1 stale
pub fn channels(id: i64) -> f64 {
    let mut st = sound();
    st.slot_of(id).map_or(-1.0, |s| f64::from(st.bufs[s].channels))
}

/// rate(buffer) -> its sample rate; -1 stale
pub fn rate(id: i64) -> f64 {
    let mut st = sound();
    st.slot_of(id).map_or(-1.0, |s| f64::from(st.bufs[s].rate))
}

/// duration(buffer) -> frames / rate, in seconds; -1 stale
pub fn duration(id: i64) -> f64 {
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return -1.0;
    };
    let b = &st.bufs[s];
    if b.rate == 0 {
        return 0.0;
    }
    f64_of_usize(b.frames) / f64::from(b.rate)
}

/// peak(buffer) -> the largest magnitude of a sample; -1 stale
pub fn peak(id: i64) -> f64 {
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return -1.0;
    };
    let mut mx: f32 = 0.0;
    for v in st.bufs[s].data.iter() {
        mx = mx.max(v.abs());
    }
    f64::from(mx)
}

/// rms(buffer) -> the root of the mean square of every sample; -1 stale
pub fn rms(id: i64) -> f64 {
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return -1.0;
    };
    let d = &st.bufs[s].data;
    if d.is_empty() {
        return 0.0;
    }
    let mut sum: f64 = 0.0;
    for v in d.iter() {
        sum += f64::from(*v) * f64::from(*v);
    }
    (sum / f64_of_usize(d.len())).sqrt()
}

/// get(buffer, frame from 1, channel from 1) -> the sample; 0 stale or out of range (counted)
pub fn get(id: i64, frame1: i64, ch1: i64) -> f64 {
    let (frame, ch) = (idx0(frame1), ch0(ch1));
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return 0.0;
    };
    let (frames, channels) = (st.bufs[s].frames, st.bufs[s].channels);
    if frame >= frames || ch >= channels {
        st.bump(crate::buffers::CTR_REFUSALS, 1.0);
        return 0.0;
    }
    let nch = usize::try_from(channels).unwrap_or(0);
    let chu = usize::try_from(ch).unwrap_or(0);
    f64::from(st.bufs[s].data[frame * nch + chu])
}

/// set(buffer, frame from 1, channel from 1, value) -> 0, 2 (stale) or 3 (out of range, counted); the value is
/// stored as the nearest f32
pub fn set(id: i64, frame1: i64, ch1: i64, v: f64) -> i32 {
    let (frame, ch) = (idx0(frame1), ch0(ch1));
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return STALE;
    };
    let (frames, channels) = (st.bufs[s].frames, st.bufs[s].channels);
    if frame >= frames || ch >= channels {
        st.bump(crate::buffers::CTR_REFUSALS, 1.0);
        return BAD_ARG;
    }
    let nch = usize::try_from(channels).unwrap_or(0);
    let i = frame * nch + usize::try_from(ch).unwrap_or(0);
    st.samples_mut(s)[i] = f32_of(v);
    OK
}

/// mixinto(destination, source, frame from 1, gain) -> the frames mixed (0 past the end), or -1 refused: the source
/// ADDED into the destination from that frame, scaled by gain; rates must match; channels match, or a mono source is
/// added to every channel; frames past the destination's end are not written
pub fn mix_into(dst: i64, src: i64, at1: i64, gain: f64) -> f64 {
    let at = if at1 < 1 { 0 } else { usize::try_from(at1 - 1).unwrap_or(usize::MAX) };
    let mut st = sound();
    let Some(sd) = st.slot_of(dst) else {
        return -1.0;
    };
    let Some(ss) = st.slot_of(src) else {
        return -1.0;
    };
    let (d_rate, d_ch, d_frames) = (st.bufs[sd].rate, st.bufs[sd].channels, st.bufs[sd].frames);
    let (s_rate, s_ch, s_frames) = (st.bufs[ss].rate, st.bufs[ss].channels, st.bufs[ss].frames);
    if d_rate != s_rate {
        st.refuse("mixInto: the two sounds have different sample rates -- resample first");
        return -1.0;
    }
    if s_ch != d_ch && s_ch != 1 {
        st.refuse("mixInto: channel counts differ and the source is not mono");
        return -1.0;
    }
    if at >= d_frames {
        return 0.0;
    }
    let n = s_frames.min(d_frames - at);
    let g = f32_of(gain);
    let dch = usize::try_from(d_ch).unwrap_or(0);
    let sch = usize::try_from(s_ch).unwrap_or(0);
    if sd == ss {
        // a sound mixed into itself reads what it has just written, as the Zig's one slice does
        let d = st.samples_mut(sd);
        for f in 0..n {
            for ch in 0..dch {
                let sv = if sch == 1 { d[f] } else { d[f * sch + ch] };
                d[(at + f) * dch + ch] += g * sv;
            }
        }
    } else {
        let s_data = Arc::clone(&st.bufs[ss].data);
        let d = st.samples_mut(sd);
        for f in 0..n {
            for ch in 0..dch {
                let sv = if sch == 1 { s_data[f] } else { s_data[f * sch + ch] };
                d[(at + f) * dch + ch] += g * sv;
            }
        }
    }
    f64_of_usize(n)
}

/// livecount() -> the buffers alive, read from the table
pub fn live_count() -> f64 {
    f64_of_usize(sound().live_count())
}

/// counter(i) -> counter i (0 live, 1 created, 2 frames decoded, 3 bytes decoded, 4 decode errors, 5 frames encoded,
/// 6 encode errors, 7 frames resampled, 8 stale hits, 9 refusals); 0 past them
pub fn counter(i: usize) -> f64 {
    sound().counters.get(i).copied().unwrap_or(0.0)
}

/// countersreset() -> 1: every tally to 0, and the live GAUGE restored from the table rather than zeroed
pub fn counters_reset() -> i32 {
    let mut st = sound();
    st.counters = [0.0; CTR_COUNT];
    let live = f64_of_usize(st.live_count());
    st.counters[CTR_BUFFERS_LIVE] = live;
    1
}

// ---------------------------------------------------------------- encode

/// The quantisation of saveWavToMemory: clamped to [-1, 1], scaled by 32767, truncated.
fn s16_trunc(v: f32) -> i16 {
    let c = (-1.0f32).max(1.0f32.min(v));
    i16_trunc(c * 32767.0)
}

/// towavbytes(buffer) -> the buffer as a complete 16-bit PCM WAV (canonical: `fmt ` of 16, `data` at 36); "" stale
pub fn to_wav_bytes(id: i64) -> Vec<u8> {
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return Vec::new();
    };
    let (frames, channels, rate) = (st.bufs[s].frames, st.bufs[s].channels, st.bufs[s].rate);
    let nch = usize::try_from(channels).unwrap_or(0);
    let n_samples = frames * nch;
    // the header's sizes are u32; a buffer past them is refused, where the Zig's @intCast stops the host
    let sizes = n_samples.checked_mul(2).and_then(|body| {
        let riff = u32::try_from(body.checked_add(36)?).ok()?;
        let byte_rate = rate.checked_mul(channels)?.checked_mul(2)?;
        let align = u16::try_from(channels.checked_mul(2)?).ok()?;
        let nch16 = u16::try_from(channels).ok()?;
        Some((body, riff, byte_rate, align, nch16, u32::try_from(body).ok()?))
    });
    let Some((body, riff, byte_rate, align, nch16, body32)) = sizes else {
        st.refuse("saveWavToMemory: the buffer is too large for a WAV");
        return Vec::new();
    };
    let mut w: Vec<u8> = Vec::new();
    if w.try_reserve_exact(44 + body).is_err() {
        st.refuse("saveWavToMemory: out of memory");
        return Vec::new();
    }
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&riff.to_le_bytes());
    w.extend_from_slice(b"WAVE");
    w.extend_from_slice(b"fmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&nch16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&byte_rate.to_le_bytes());
    w.extend_from_slice(&align.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&body32.to_le_bytes());
    for v in st.bufs[s].data.iter().take(n_samples) {
        w.extend_from_slice(&s16_trunc(*v).to_le_bytes());
    }
    st.bump(CTR_ENCODE_FRAMES, f64_of_usize(frames));
    w
}

/// The opened encoder, closed when dropped.
struct Encoder(*mut c_void);

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: self.0 is an encoder stz_ma_encoder_open_file_w answered, closed once, here.
        unsafe { ffi::stz_ma_encoder_close(self.0) };
    }
}

/// savewav(buffer, path, bits 16 or 32) -> 0, 2 (stale), 3 (another bit depth, counted) or 5 (the file could not be
/// written)
pub fn save_wav(id: i64, path: &[u8], bits: u32) -> i32 {
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return STALE;
    };
    let f32_out = match bits {
        16 => false,
        32 => true,
        _ => {
            st.refuse("saveWav: bit depth must be 16 or 32");
            return BAD_ARG;
        }
    };
    let (frames, channels, rate) = (st.bufs[s].frames, st.bufs[s].channels, st.bufs[s].rate);
    let enc = match wide(path) {
        // SAFETY: w is a UTF-16 path ending in 0.
        Some(w) => unsafe { ffi::stz_ma_encoder_open_file_w(w.as_ptr(), i32::from(f32_out), channels, rate) },
        None => {
            st.set_err("path is not valid UTF-8");
            std::ptr::null_mut()
        }
    };
    if enc.is_null() {
        st.bump(CTR_ENCODE_ERRORS, 1.0);
        st.set_err("could not open the output file for writing");
        return IO_ERROR;
    }
    let enc = Encoder(enc);
    let data = Arc::clone(&st.bufs[s].data);
    let nch = usize::try_from(channels).unwrap_or(0);
    if f32_out {
        let count = u64::try_from(frames).unwrap_or(0);
        // SAFETY: data holds frames * channels f32, the frames written; enc.0 is live.
        let written = unsafe { ffi::stz_ma_encoder_write(enc.0, data.as_ptr().cast(), count) };
        st.bump(CTR_ENCODE_FRAMES, f64_of_u64(written));
        return if written == count { OK } else { IO_ERROR };
    }
    // s16, in blocks; clamped, not wrapped -- a sample over 1.0 becomes full scale, never a sign flip
    const BLOCK: usize = 4096;
    let mut tmp: Vec<i16> = vec![0; BLOCK * nch];
    let mut done: usize = 0;
    while done < frames {
        let n = BLOCK.min(frames - done);
        for (o, v) in tmp[..n * nch].iter_mut().zip(&data[done * nch..(done + n) * nch]) {
            let x = (-1.0f32).max(1.0f32.min(*v));
            *o = i16_trunc((x * 32767.0).round());
        }
        // SAFETY: tmp holds n * channels i16, the frames written; enc.0 is live.
        let written = unsafe { ffi::stz_ma_encoder_write(enc.0, tmp.as_ptr().cast(), u64::try_from(n).unwrap_or(0)) };
        if written == 0 {
            st.bump(CTR_ENCODE_ERRORS, 1.0);
            return IO_ERROR;
        }
        done += usize::try_from(written).unwrap_or(n).min(n);
    }
    st.bump(CTR_ENCODE_FRAMES, f64_of_usize(done));
    OK
}

/// saveflac(buffer, path) -> 6, always, counted: miniaudio encodes WAV only, and a WAV with a .flac name is refused
pub fn save_flac(_id: i64, _path: &[u8]) -> i32 {
    sound().refuse(
        "FLAC encoding is not supported: miniaudio encodes WAV only (it DECODES flac/mp3). See the SN1 status in SOFTANZA_SOUND_PLAN.md.",
    );
    UNSUPPORTED
}

// ---------------------------------------------------------------- resampling

pub const QUALITY_LINEAR: u32 = 0;
pub const QUALITY_SINC: u32 = 1;

/// zero crossings per side at unity ratio
const SINC_HALF: usize = 16;
/// table entries per unit of filter time
const SINC_DENSITY: usize = 128;
const SINC_TABLE_LEN: usize = SINC_HALF * SINC_DENSITY + 2;

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        return 1.0;
    }
    let px = std::f64::consts::PI * x;
    px.zsin() / px
}

/// The windowed sinc, h(t) = sinc(t) * blackman(t / HALF), tabulated once.
fn sinc_table() -> &'static [f32; SINC_TABLE_LEN] {
    static TABLE: OnceLock<[f32; SINC_TABLE_LEN]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0f32; SINC_TABLE_LEN];
        for (i, h) in t.iter_mut().enumerate() {
            let tt = f64_of_usize(i) / f64_of_usize(SINC_DENSITY);
            let u = tt / f64_of_usize(SINC_HALF);
            let w = if u >= 1.0 {
                0.0
            } else {
                0.42 + 0.5 * (std::f64::consts::PI * u).zcos() + 0.08 * (2.0 * std::f64::consts::PI * u).zcos()
            };
            *h = f32_of(sinc(tt) * w);
        }
        t
    })
}

/// The kernel at filter time ft >= 0, interpolated in the table.
fn tap_weight(table: &[f32; SINC_TABLE_LEN], ft: f64) -> f64 {
    let pos = ft * f64_of_usize(SINC_DENSITY);
    let Some(i) = usize_trunc(pos) else {
        return 0.0;
    };
    if i + 1 >= SINC_TABLE_LEN {
        return 0.0;
    }
    let f = pos - f64_of_usize(i);
    let a = f64::from(table[i]);
    let b = f64::from(table[i + 1]);
    a + f * (b - a)
}

/// resample(buffer, rate 1..768000, quality 0 linear or else sinc) -> a NEW buffer at that rate, or 0 (refused,
/// counted); the source is untouched. At its own rate, a copy the caller owns.
pub fn resample(id: i64, new_rate: u32, quality: u32) -> i64 {
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return 0;
    };
    if new_rate == 0 || new_rate > 768_000 {
        st.refuse("resample: target rate must be in 1..768000");
        return 0;
    }
    let (data, frames, ch, rate) = (Arc::clone(&st.bufs[s].data), st.bufs[s].frames, st.bufs[s].channels, st.bufs[s].rate);
    if new_rate == rate {
        let mut copy: Vec<f32> = Vec::new();
        if copy.try_reserve_exact(data.len()).is_err() {
            st.set_err("out of memory copying a buffer");
            return 0;
        }
        copy.extend_from_slice(&data);
        return st.adopt(copy, frames, ch, rate);
    }
    let ratio = f64::from(new_rate) / f64::from(rate);
    let out_frames = usize_trunc((f64_of_usize(frames) * ratio).floor()).unwrap_or(0);
    if out_frames == 0 {
        st.refuse("resample: the result would be empty");
        return 0;
    }
    let nch = usize::try_from(ch).unwrap_or(0);
    let Some(mut out) = out_frames.checked_mul(nch).and_then(zeros) else {
        st.set_err("out of memory allocating the resampled buffer");
        return 0;
    };
    if quality == QUALITY_LINEAR {
        resample_linear(&data, frames, nch, &mut out, out_frames, ratio);
    } else {
        resample_sinc(&data, frames, nch, &mut out, out_frames, ratio);
    }
    st.bump(CTR_RESAMPLE_FRAMES, f64_of_usize(out_frames));
    st.adopt(out, out_frames, ch, new_rate)
}

fn resample_linear(data: &[f32], frames: usize, ch: usize, out: &mut [f32], out_frames: usize, ratio: f64) {
    let inv = 1.0 / ratio;
    for i in 0..out_frames {
        let pos = f64_of_usize(i) * inv;
        let k = usize_trunc(pos).unwrap_or(0);
        let f = f32_of(pos - f64_of_usize(k));
        let k1 = (k + 1).min(frames - 1);
        for cc in 0..ch {
            let a = data[k * ch + cc];
            let d = data[k1 * ch + cc];
            out[i * ch + cc] = a + f * (d - a);
        }
    }
}

fn resample_sinc(data: &[f32], frames: usize, ch: usize, out: &mut [f32], out_frames: usize, ratio: f64) {
    let table = sinc_table();
    let inv = 1.0 / ratio;
    // < 1 when downsampling: the cutoff moves down to the output's Nyquist
    let scale = 1.0f64.min(ratio);
    // the support, in input samples
    let half_in = f64_of_usize(SINC_HALF) / scale;
    let last = frames - 1;
    for i in 0..out_frames {
        let pos = f64_of_usize(i) * inv;
        let lo_f = (pos - half_in).ceil();
        let hi_f = (pos + half_in).floor();
        let lo = if lo_f < 0.0 { 0 } else { usize_trunc(lo_f).unwrap_or(usize::MAX) };
        let hi = if hi_f > f64_of_usize(last) { last } else { usize_trunc(hi_f).unwrap_or(last) };
        // normalised by the weights' own sum: DC gain stays exactly 1, even where the kernel is cut by an edge
        let mut wsum: f64 = 0.0;
        let mut accs = [0.0f64; 8];
        let nch = ch.min(8);
        let mut k = lo;
        while k <= hi {
            let ft = (pos - f64_of_usize(k)).abs() * scale;
            let w = tap_weight(table, ft);
            if w != 0.0 {
                wsum += w;
                for (cc, acc) in accs.iter_mut().enumerate().take(nch) {
                    *acc += w * f64::from(data[k * ch + cc]);
                }
            }
            k += 1;
        }
        let norm = if wsum != 0.0 { 1.0 / wsum } else { 0.0 };
        for cc in 0..nch {
            out[i * ch + cc] = f32_of(accs[cc] * norm);
        }
        // channels beyond 8: the nearest input sample, rather than dropped
        for cc in nch..ch {
            let k0 = usize_trunc(pos).unwrap_or(0).min(last);
            out[i * ch + cc] = data[k0 * ch + cc];
        }
    }
}

// ---------------------------------------------------------------- channels

/// tochannels(buffer, n 1..64) -> a NEW buffer of n channels, or 0 (refused, counted): the same count copies, to mono
/// AVERAGES every channel, from mono REPLICATES, otherwise channel i goes to channel i (missing ones are silence)
pub fn to_channels(id: i64, n: u32) -> i64 {
    let mut st = sound();
    let Some(s) = st.slot_of(id) else {
        return 0;
    };
    if n == 0 || n > 64 {
        st.refuse("toChannels: channel count must be 1..64");
        return 0;
    }
    let (data, frames, src_ch, rate) = (Arc::clone(&st.bufs[s].data), st.bufs[s].frames, st.bufs[s].channels, st.bufs[s].rate);
    let nn = usize::try_from(n).unwrap_or(0);
    let sc = usize::try_from(src_ch).unwrap_or(0);
    let Some(mut out) = frames.checked_mul(nn).and_then(zeros) else {
        st.set_err("out of memory allocating the converted buffer");
        return 0;
    };
    if n == src_ch {
        out.copy_from_slice(&data[..frames * nn]);
    } else if n == 1 {
        let inv: f32 = 1.0 / f32_of(f64::from(src_ch));
        for i in 0..frames {
            let mut sum: f32 = 0.0;
            for cc in 0..sc {
                sum += data[i * sc + cc];
            }
            out[i] = sum * inv;
        }
    } else if src_ch == 1 {
        for i in 0..frames {
            let v = data[i];
            for cc in 0..nn {
                out[i * nn + cc] = v;
            }
        }
    } else {
        let common = sc.min(nn);
        for i in 0..frames {
            for cc in 0..common {
                out[i * nn + cc] = data[i * sc + cc];
            }
            for cc in common..nn {
                out[i * nn + cc] = 0.0;
            }
        }
    }
    st.adopt(out, frames, n, rate)
}

// ---------------------------------------------------------------- the recorder (SN4)
//
// The portable end of capture: the device tier fills a ring, this drains it into a buffer, which is then an ordinary
// sound. A table of its own, as the Zig's `recs`; its lock is always taken before the sound state's.

struct Recorder {
    ring: Option<OwnedRing>,
    /// interleaved, capacity * channels
    dest: Vec<f32>,
    /// frames written into dest so far
    frames: usize,
    /// dest's capacity in frames
    capacity: usize,
    channels: u32,
    rate: u32,
    generation: u32,
    live: bool,
}

static RECS: Mutex<Vec<Recorder>> = Mutex::new(Vec::new());

fn recs() -> MutexGuard<'static, Vec<Recorder>> {
    RECS.lock().unwrap_or_else(|p| p.into_inner())
}

/// The live recorder an id names, or None; a stale or dead id is counted in the sound state's stale hits.
fn rec_slot_of(recs: &[Recorder], id: i64) -> Option<usize> {
    let (s, generation) = split_id(id)?;
    if s >= recs.len() {
        return None;
    }
    if !recs[s].live || recs[s].generation != generation {
        sound().bump(CTR_STALE_HITS, 1.0);
        return None;
    }
    Some(s)
}

/// recorderRelease: the ring poisoned then freed (a capture still holding its address reads an invalid ring), the
/// destination freed, the generation bumped.
fn release(rc: &mut Recorder) {
    rc.ring = None;
    rc.dest = Vec::new();
    rc.live = false;
    rc.generation = next_generation(rc.generation);
}

/// recordernew(channels 1..8, rate, seconds 0..3600) -> a recorder with room for that long, or 0 (refused, counted)
pub fn recorder_new(channels: u32, rate: u32, max_seconds: f64) -> i64 {
    let mut recs = recs();
    // a NaN is refused with the rest, where the Zig's @intFromFloat of it would stop the host
    if channels == 0 || channels > 8 || rate == 0 || !(max_seconds > 0.0) || max_seconds > 3600.0 {
        sound().refuse("recorderNew: channels 1..8, rate > 0, seconds 0..3600");
        return 0;
    }
    let cap_frames = usize_trunc(max_seconds * f64::from(rate)).unwrap_or(0);
    let ring_frames = round_up_pow2(usize::try_from((rate / 4).max(4096)).unwrap_or(4096));
    let Some(ring) = u32::try_from(ring_frames).ok().and_then(|cap| OwnedRing::new(channels, cap, rate)) else {
        sound().set_err("out of memory allocating the capture ring");
        return 0;
    };
    let Some(dest) = cap_frames.checked_mul(usize::try_from(channels).unwrap_or(0)).and_then(zeros) else {
        sound().set_err("out of memory allocating the recording buffer");
        return 0;
    };
    let slot = match recs.iter().position(|r| !r.live) {
        Some(i) => i,
        None => {
            recs.push(Recorder { ring: None, dest: Vec::new(), frames: 0, capacity: 0, channels: 0, rate: 0, generation: 1, live: false });
            recs.len() - 1
        }
    };
    let generation = recs[slot].generation;
    recs[slot] = Recorder { ring: Some(ring), dest, frames: 0, capacity: cap_frames, channels, rate, generation, live: true };
    make_id(slot, generation)
}

/// recorderringptr(recorder) -> the address of its ring, for captureopen in stz_audiodev; 0 stale
pub fn recorder_ring_ptr(id: i64) -> i64 {
    let recs = recs();
    let Some(s) = rec_slot_of(&recs, id) else {
        return 0;
    };
    recs[s].ring.as_ref().map_or(0, |r| i64::try_from(r.address()).unwrap_or(0))
}

/// recorderdrain(recorder) -> the frames moved from the ring into the recording this call; -1 stale
pub fn recorder_drain(id: i64) -> f64 {
    let mut recs = recs();
    let Some(s) = rec_slot_of(&recs, id) else {
        return -1.0;
    };
    let rc = &mut recs[s];
    let nch = usize::try_from(rc.channels).unwrap_or(0);
    let Some(ring) = rc.ring.as_ref() else {
        return 0.0;
    };
    let mut moved: usize = 0;
    while rc.frames < rc.capacity {
        let avail = usize::try_from(ring.header.readable()).unwrap_or(usize::MAX);
        if avail == 0 {
            break;
        }
        let room = rc.capacity - rc.frames;
        let n = avail.min(room);
        let got = ring.header.pop_interleaved(&mut rc.dest[rc.frames * nch..], n);
        if got == 0 {
            break;
        }
        rc.frames += got;
        moved += got;
    }
    f64_of_usize(moved)
}

/// recorderframes(recorder) -> the frames recorded so far; -1 stale
pub fn recorder_frames(id: i64) -> f64 {
    let recs = recs();
    rec_slot_of(&recs, id).map_or(-1.0, |s| f64_of_usize(recs[s].frames))
}

/// recorderfinish(recorder) -> what was recorded as an ordinary buffer, trimmed to the frames captured; 0 stale, or
/// when nothing was recorded (refused, counted). The recorder is spent either way.
pub fn recorder_finish(id: i64) -> i64 {
    let mut recs = recs();
    let Some(s) = rec_slot_of(&recs, id) else {
        return 0;
    };
    let rc = &mut recs[s];
    let n = rc.frames;
    if n == 0 {
        sound().refuse("recorderFinish: nothing was recorded");
        release(rc);
        return 0;
    }
    let nch = usize::try_from(rc.channels).unwrap_or(0);
    let mut data: Vec<f32> = Vec::new();
    if data.try_reserve_exact(n * nch).is_err() {
        sound().set_err("out of memory trimming the recording");
        release(rc);
        return 0;
    }
    data.extend_from_slice(&rc.dest[..n * nch]);
    let (ch, rate) = (rc.channels, rc.rate);
    release(rc);
    sound().adopt(data, n, ch, rate)
}

/// recorderfree(recorder) -> 0, or 2 (stale)
pub fn recorder_free(id: i64) -> i32 {
    let mut recs = recs();
    let Some(s) = rec_slot_of(&recs, id) else {
        return STALE;
    };
    release(&mut recs[s]);
    OK
}
