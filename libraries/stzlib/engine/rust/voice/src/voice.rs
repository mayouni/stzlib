//! Platform speech synthesis into a buffer (VC1), ported from `engine/src/voice.zig` and `ring_bridge_voice.zig` at
//! stzlib 9f08c4dec, function for function, over SAPI 5.4 through COM (com.rs).
//!
//! A voice speaks into an IStream in memory (CreateStreamOnHGlobal), never into a file and never to a device: the
//! answer is a complete WAV -- the canonical 44-byte header (`fmt ` at 16 bytes), then 16-bit mono PCM at 22,050 Hz --
//! kept on the voice until its next synthesis and read with lastbytes. A voice is a number: its slot (from 1) in the
//! low 32 bits, its generation in the high ones; a stale number is refused and COUNTED (counter 4). The face counts
//! installed voices from 1; this file from 0, the bridge subtracting one, as the Zig does.
//!
//! Differences from the Zig, each in the report:
//! * a number whose slot bits are 0 names no voice: the Zig's cast of -1 to a slot stops the host;
//! * selectvoice with an index below 1 or past 2^32 refuses (BAD_ARG, counted): the Zig's cast to the token index
//!   stops the host;
//! * the last error, a voice's name and its language are answered whole: the Zig keeps 512, 256 and 64 bytes, and
//!   answers a fallback refusal text, or nothing, past them.

use crate::com::{self, Hresult};
use crate::words;
use std::ffi::{c_int, c_void};
use std::sync::{Mutex, MutexGuard};

pub const OK: i32 = 0;
pub const STALE: i32 = 1;
pub const BAD_ARG: i32 = 2;
pub const UNSUPPORTED: i32 = 3;
pub const NO_SUCH_LANGUAGE: i32 = 4;
pub const SYNTH_FAILED: i32 = 5;

pub const CTR_VOICES_LIVE: usize = 0;
pub const CTR_SYNTHESES: usize = 1;
pub const CTR_FRAMES: usize = 2;
pub const CTR_REFUSALS: usize = 3;
pub const CTR_STALE_HITS: usize = 4;
const CTR_COUNT: usize = 5;

const SPF_DEFAULT: u32 = 0;
const SPF_IS_XML: u32 = 8;
const SPCAT_VOICES: &str = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech\\Voices";

const VOICE_RATE: u32 = 22050;
const VOICE_CHANNELS: u16 = 1;
const VOICE_BITS: u16 = 16;

struct Voice {
    live: bool,
    generation: u32,
    /// the ISpVoice, by its address
    handle: usize,
    /// the last synthesis, a whole WAV
    pcm: Vec<u8>,
    /// where its words fall (words.rs)
    words: Vec<[i64; 4]>,
}

struct State {
    voices: Vec<Voice>,
    com_ready: bool,
    counters: [f64; CTR_COUNT],
    last_error: Vec<u8>,
}

static STATE: Mutex<State> =
    Mutex::new(State { voices: Vec::new(), com_ready: false, counters: [0.0; CTR_COUNT], last_error: Vec::new() });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// refuse: the message kept, and the refusal counted.
fn refuse(st: &mut State, msg: String) {
    st.counters[CTR_REFUSALS] += 1.0;
    st.last_error = msg.into_bytes();
}

/// stzenginevoicecounter: counter i (0 voices live, 1 syntheses, 2 frames, 3 refusals, 4 stale hits); 0 past them.
pub fn counter(i: usize) -> f64 {
    state().counters.get(i).copied().unwrap_or(0.0)
}

/// stzenginevoicecountersreset
pub fn counters_reset() {
    state().counters = [0.0; CTR_COUNT];
}

/// stzenginevoicelasterror
pub fn last_error() -> Vec<u8> {
    state().last_error.clone()
}

fn id_of(slot: usize, generation: u32) -> i64 {
    (i64::from(generation) << 32) | i64::try_from(slot + 1).unwrap_or(i64::MAX)
}

/// slotOf: the live voice this number names; a dead or reused slot is counted as a stale hit.
fn slot_of(st: &mut State, id: i64) -> Option<usize> {
    if id <= 0 {
        return None;
    }
    let slot = usize::try_from((id & 0xFFFF_FFFF) - 1).ok()?;
    let generation = u32::try_from(id >> 32).ok()?;
    if slot >= st.voices.len() {
        return None;
    }
    let v = &st.voices[slot];
    if !v.live || v.generation != generation {
        st.counters[CTR_STALE_HITS] += 1.0;
        return None;
    }
    Some(slot)
}

fn ensure_com(st: &mut State) {
    if st.com_ready {
        return;
    }
    // SAFETY: CoInitializeEx with no reserved pointer, on the calling thread.
    let hr = unsafe { com::CoInitializeEx(std::ptr::null_mut(), com::COINIT_APARTMENTTHREADED) };
    // S_FALSE (already initialised) is success; so is RPC_E_CHANGED_MODE: COM is initialised here, multithreaded, and
    // SpVoice lives in either apartment (STZLIB-VOICE-COMODE-01)
    st.com_ready = hr >= 0 || hr == com::RPC_E_CHANGED_MODE;
    if !st.com_ready {
        refuse(st, format!("CoInitializeEx failed: 0x{}", com::hex(hr)));
    }
}

/// stzenginevoiceisavailable: 1 when COM starts here (the platform voice tier exists).
pub fn is_available() -> i32 {
    let mut st = state();
    ensure_com(&mut st);
    i32::from(st.com_ready)
}

// ---- open / free ---------------------------------------------------------------------------------------------------------

/// stzenginevoiceopen: a voice (SpVoice), its number; 0 with a counted refusal.
pub fn open() -> i64 {
    let mut st = state();
    ensure_com(&mut st);
    if !st.com_ready {
        return 0;
    }
    let mut v: *mut c_void = std::ptr::null_mut();
    // SAFETY: the ids are SAPI's; v receives an ISpVoice.
    let hr = unsafe { com::CoCreateInstance(&com::CLSID_SP_VOICE, std::ptr::null_mut(), com::CLSCTX_ALL, &com::IID_ISP_VOICE, &mut v) };
    if hr < 0 || v.is_null() {
        refuse(&mut st, format!("voice: CoCreateInstance(SpVoice) -> 0x{}", com::hex(hr)));
        return 0;
    }
    // a dead slot is reused before the table grows
    if let Some(i) = st.voices.iter().position(|s| !s.live) {
        let slot = &mut st.voices[i];
        slot.live = true;
        slot.handle = com::addr(v);
        slot.pcm = Vec::new();
        slot.words = Vec::new();
        let generation = slot.generation;
        st.counters[CTR_VOICES_LIVE] += 1.0;
        return id_of(i, generation);
    }
    st.voices.push(Voice { live: true, generation: 1, handle: com::addr(v), pcm: Vec::new(), words: Vec::new() });
    st.counters[CTR_VOICES_LIVE] += 1.0;
    id_of(st.voices.len() - 1, 1)
}

/// stzenginevoicefree: OK, or STALE (counted).
pub fn free(id: i64) -> i32 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return STALE };
    let v = &mut st.voices[s];
    com::release(com::ptr(v.handle));
    v.pcm = Vec::new();
    v.words = Vec::new();
    v.handle = 0;
    v.live = false;
    // the generation moves on, so the number that just worked never works again
    v.generation = v.generation.wrapping_add(1);
    if v.generation == 0 {
        v.generation = 1;
    }
    st.counters[CTR_VOICES_LIVE] -= 1.0;
    OK
}

/// stzenginevoicelivecount
pub fn live_count() -> i64 {
    i64::try_from(state().voices.iter().filter(|v| v.live).count()).unwrap_or(i64::MAX)
}

// ---- speaking ------------------------------------------------------------------------------------------------------------

/// looksWellFormed: a minimal check of the SSML -- a <speak> root, tags balanced and matched, at most 32 deep;
/// declarations, comments and self-closing tags carry no nesting. Not an XML parser, on purpose: it errs toward
/// accepting what it cannot be sure about.
fn looks_well_formed(text: &[u8]) -> Result<(), &'static str> {
    if !text.windows(6).any(|w| w == b"<speak") {
        return Err("no <speak> root");
    }
    let mut stack: Vec<&[u8]> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if text[i] != b'<' {
            i += 1;
            continue;
        }
        let Some(close) = text[i..].iter().position(|&c| c == b'>').map(|p| p + i) else {
            return Err("a '<' with no matching '>'");
        };
        let inner = &text[i + 1..close];
        i = close + 1;
        if inner.is_empty() {
            continue;
        }
        if inner[0] == b'!' || inner[0] == b'?' {
            continue;
        }
        if inner[0] == b'/' {
            let name = tag_name(&inner[1..]);
            let Some(open) = stack.pop() else { return Err("a closing tag with nothing open") };
            if open != name {
                return Err("a closing tag that does not match the tag it closes");
            }
            continue;
        }
        if inner[inner.len() - 1] == b'/' {
            continue;
        }
        if stack.len() >= 32 {
            return Err("nested deeper than 32 tags");
        }
        stack.push(tag_name(inner));
    }
    if !stack.is_empty() {
        return Err("a tag was left unclosed");
    }
    Ok(())
}

/// tagName: up to the first white space (std.ascii.isWhitespace) or '/'.
fn tag_name(inner: &[u8]) -> &[u8] {
    let n = inner.iter().position(|&c| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C | b'/')).unwrap_or(inner.len());
    &inner[..n]
}

/// buildWav: the canonical 44-byte RIFF/WAVE header (fmt at SIXTEEN bytes), then the samples.
fn build_wav(pcm: &[u8]) -> Vec<u8> {
    let byte_rate = VOICE_RATE * u32::from(VOICE_CHANNELS) * u32::from(VOICE_BITS / 8);
    let block_align: u16 = VOICE_CHANNELS * (VOICE_BITS / 8);
    let len32 = u32::try_from(pcm.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&len32.saturating_add(36).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&VOICE_CHANNELS.to_le_bytes());
    out.extend_from_slice(&VOICE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&VOICE_BITS.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&len32.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

type SetOutputFn = unsafe extern "system" fn(*mut c_void, *mut c_void, c_int) -> Hresult;

/// speak: `text` synthesised into an in-memory WAV kept on the voice; its byte length, or 0 with a counted refusal.
/// The empty text is LEGITIMATE (silence: a 44-byte WAV); `is_ssml` speaks with SPF_IS_XML after the markup check.
fn speak_as(id: i64, text: &[u8], is_ssml: bool) -> i64 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return 0 };
    let iv = com::ptr(st.voices[s].handle);
    if iv.is_null() {
        return 0;
    }
    if text.is_empty() {
        st.voices[s].pcm = build_wav(&[]);
        st.voices[s].words = Vec::new();
        return 44;
    }
    let mut base: *mut c_void = std::ptr::null_mut();
    // SAFETY: a new stream over a new HGLOBAL, freed with the stream; base receives the IStream.
    let hr = unsafe { com::CreateStreamOnHGlobal(std::ptr::null_mut(), 1, &mut base) };
    if hr < 0 || base.is_null() {
        refuse(&mut st, format!("voice: CreateStreamOnHGlobal -> 0x{}", com::hex(hr)));
        return 0;
    }
    let result = speak_into(&mut st, s, iv, base, text, is_ssml);
    com::release(base);
    result
}

fn speak_into(st: &mut State, s: usize, iv: *mut c_void, base: *mut c_void, text: &[u8], is_ssml: bool) -> i64 {
    let mut stream: *mut c_void = std::ptr::null_mut();
    // SAFETY: the ids are SAPI's; stream receives an ISpStream.
    let hr = unsafe {
        com::CoCreateInstance(&com::CLSID_SP_STREAM, std::ptr::null_mut(), com::CLSCTX_ALL, &com::IID_ISP_STREAM, &mut stream)
    };
    if hr < 0 || stream.is_null() {
        refuse(st, format!("voice: CoCreateInstance(SpStream) -> 0x{}", com::hex(hr)));
        return 0;
    }
    let result = speak_through(st, s, iv, base, stream, text, is_ssml);
    com::release(stream);
    result
}

fn speak_through(st: &mut State, s: usize, iv: *mut c_void, base: *mut c_void, stream: *mut c_void, text: &[u8], is_ssml: bool) -> i64 {
    let wfx = com::WaveFormatEx {
        format_tag: 1,
        channels: VOICE_CHANNELS,
        samples_per_sec: VOICE_RATE,
        avg_bytes_per_sec: VOICE_RATE * u32::from(VOICE_CHANNELS * VOICE_BITS / 8),
        block_align: VOICE_CHANNELS * VOICE_BITS / 8,
        bits_per_sample: VOICE_BITS,
        cb_size: 0,
    };
    // SAFETY: stream is a live ISpStream; SetBaseStream(This, IStream*, REFGUID, const WAVEFORMATEX*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *const com::Guid, *const com::WaveFormatEx) -> Hresult =
            com::method(stream, com::ispstream::SET_BASE_STREAM);
        f(stream, base, &com::SPDFID_WAVE_FORMAT_EX, &wfx)
    };
    if hr < 0 {
        refuse(st, format!("voice: SetBaseStream -> 0x{}", com::hex(hr)));
        return 0;
    }
    // SAFETY: iv is a live ISpVoice; SetOutput(This, IUnknown*, WINBOOL) -- an ISpStream is an IUnknown.
    let hr = unsafe {
        let f: SetOutputFn = com::method(iv, com::ispvoice::SET_OUTPUT);
        f(iv, stream, 0)
    };
    if hr < 0 {
        refuse(st, format!("voice: SetOutput -> 0x{}", com::hex(hr)));
        return 0;
    }
    let Ok(utf8) = std::str::from_utf8(text) else {
        refuse(st, String::from("voice: the text is not valid UTF-8"));
        return 0;
    };
    let wtext = com::wide(utf8);
    // THE PLATFORM DOES NOT VALIDATE SSML (measured in the Zig): malformed markup is refused here, counted
    if is_ssml {
        if let Err(fault) = looks_well_formed(text) {
            refuse(st, format!("voice: the SSML is not well formed ({fault}) -- SAPI would have discarded it silently"));
            return 0;
        }
    }
    let flags = if is_ssml { SPF_IS_XML } else { SPF_DEFAULT };
    words::ask(iv);
    // SAFETY: iv is a live ISpVoice; Speak(This, LPCWSTR, DWORD, ULONG*); wtext is NUL-terminated.
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const u16, u32, *mut u32) -> Hresult = com::method(iv, com::ispvoice::SPEAK);
        f(iv, wtext.as_ptr(), flags, std::ptr::null_mut())
    };
    let events = words::take(iv);
    if hr < 0 {
        let hint = if is_ssml { " (SSML: check the markup is well-formed)" } else { "" };
        refuse(st, format!("voice: Speak -> 0x{}{hint}", com::hex(hr)));
        return 0;
    }
    // synchronous with SPF_DEFAULT: the stream is complete; the voice lets go of it before it is read
    // SAFETY: as for SetOutput, with no output object.
    unsafe {
        let f: SetOutputFn = com::method(iv, com::ispvoice::SET_OUTPUT);
        f(iv, std::ptr::null_mut(), 0);
    }
    let mut hg: *mut c_void = std::ptr::null_mut();
    // SAFETY: base is the live IStream made over an HGLOBAL; hg receives that HGLOBAL.
    let hr = unsafe { com::GetHGlobalFromStream(base, &mut hg) };
    if hr < 0 {
        refuse(st, format!("voice: GetHGlobalFromStream -> 0x{}", com::hex(hr)));
        return 0;
    }
    // SAFETY: hg is the stream's HGLOBAL.
    let pcm_len = unsafe { com::GlobalSize(hg) };
    // SAFETY: as above.
    let locked = unsafe { com::GlobalLock(hg) };
    if locked.is_null() {
        refuse(st, String::from("voice: GlobalLock returned null"));
        return 0;
    }
    // SAFETY: a locked HGLOBAL of pcm_len bytes, read before it is unlocked.
    let raw = unsafe { std::slice::from_raw_parts(locked.cast::<u8>(), pcm_len) }.to_vec();
    // SAFETY: hg was locked above.
    unsafe { com::GlobalUnlock(hg) };
    st.voices[s].pcm = build_wav(&raw);
    st.voices[s].words = words::rows(&events, utf8, &raw);
    st.counters[CTR_SYNTHESES] += 1.0;
    let frames = raw.len() / usize::from(VOICE_BITS / 8) / usize::from(VOICE_CHANNELS);
    st.counters[CTR_FRAMES] += com::count_f64(u64::try_from(frames).unwrap_or(u64::MAX));
    i64::try_from(st.voices[s].pcm.len()).unwrap_or(i64::MAX)
}

/// stzenginevoicespeak: plain text spoken into the voice's WAV; its length, or 0.
pub fn speak(id: i64, text: &[u8]) -> i64 {
    speak_as(id, text, false)
}

/// stzenginevoicespeakssml: SSML spoken into the voice's WAV; its length, or 0 (malformed markup is refused).
pub fn speak_ssml(id: i64, text: &[u8]) -> i64 {
    speak_as(id, text, true)
}

/// stzenginevoicelastbytes: the last synthesis, a whole WAV, as bytes; empty for none. The number is looked up twice,
/// as ring_LastBytes asks for the address and then the length -- so a stale number counts two stale hits, as there.
pub fn last_bytes(id: i64) -> Vec<u8> {
    let mut st = state();
    let first = slot_of(&mut st, id);
    let second = slot_of(&mut st, id);
    match (first, second) {
        (Some(s), Some(_)) => st.voices[s].pcm.clone(),
        _ => Vec::new(),
    }
}

/// stzenginevoicelastbytesptr: the address of the last synthesis (a diagnostic); 0 for none.
pub fn last_bytes_ptr(id: i64) -> i64 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return 0 };
    let v = &st.voices[s];
    if v.pcm.is_empty() {
        return 0;
    }
    i64::try_from(v.pcm.as_ptr().expose_provenance()).unwrap_or(0)
}

/// stzenginevoicelastbyteslen
pub fn last_bytes_len(id: i64) -> i64 {
    let mut st = state();
    slot_of(&mut st, id).map_or(0, |s| i64::try_from(st.voices[s].pcm.len()).unwrap_or(i64::MAX))
}

/// stzenginevoicelastwords: where each word of the last synthesis falls, [ first frame, last frame, place, length ].
pub fn last_words(id: i64) -> Vec<Vec<i64>> {
    let mut st = state();
    slot_of(&mut st, id).map_or_else(Vec::new, |s| st.voices[s].words.iter().map(|w| w.to_vec()).collect())
}

// ---- the voices ----------------------------------------------------------------------------------------------------------

fn enum_voices(st: &mut State) -> Option<*mut c_void> {
    match com::enum_tokens(SPCAT_VOICES) {
        Ok(e) => Some(e),
        Err(com::EnumFail::Category(hr)) => {
            refuse(st, format!("voice: no voice token category -> 0x{}", com::hex(hr)));
            None
        }
        Err(com::EnumFail::SetId(hr)) => {
            refuse(st, format!("voice: SetId(SPCAT_VOICES) -> 0x{}", com::hex(hr)));
            None
        }
        Err(com::EnumFail::EnumTokens(hr)) => {
            refuse(st, format!("voice: EnumTokens -> 0x{}", com::hex(hr)));
            None
        }
    }
}

/// stzenginevoiceinstalledcount: the installed voices the platform reports.
pub fn installed_count() -> i64 {
    let mut st = state();
    ensure_com(&mut st);
    if !st.com_ready {
        return 0;
    }
    let Some(e) = enum_voices(&mut st) else { return 0 };
    let n = com::token_count(e);
    com::release(e);
    n.map_or(0, i64::from)
}

/// The token of installed voice `index` (from 0), refused and counted when there is none.
fn voice_token(st: &mut State, index: i64) -> Option<*mut c_void> {
    let e = enum_voices(st)?;
    let t = u32::try_from(index).ok().and_then(|i| com::token_item(e, i));
    com::release(e);
    if t.is_none() {
        refuse(st, format!("voice: there is no installed voice {index}"));
    }
    t
}

/// stzenginevoiceinstalledname: the display name of installed voice `index` (from 1 at the face); empty for none.
pub fn installed_name(face_index: i64) -> Vec<u8> {
    let index = face_index.saturating_sub(1);
    let mut st = state();
    if index < 0 {
        return Vec::new();
    }
    ensure_com(&mut st);
    if !st.com_ready {
        return Vec::new();
    }
    let Some(token) = voice_token(&mut st, index) else { return Vec::new() };
    let desc = com::string_value(token, None);
    com::release(token);
    match desc {
        None => {
            refuse(&mut st, format!("voice: voice {index} has no description"));
            Vec::new()
        }
        Some(text) => text.map_or_else(Vec::new, String::into_bytes),
    }
}

/// stzenginevoiceinstalledlanguage: the BCP-47 tag of installed voice `index` (from 1), from the hexadecimal LCID of its
/// `Attributes\Language` (the first of a ';' list) through LCIDToLocaleName; empty for none.
pub fn installed_language(face_index: i64) -> Vec<u8> {
    let index = face_index.saturating_sub(1);
    let mut st = state();
    if index < 0 {
        return Vec::new();
    }
    ensure_com(&mut st);
    if !st.com_ready {
        return Vec::new();
    }
    let Some(token) = voice_token(&mut st, index) else { return Vec::new() };
    let attrs = com::open_key(token, "Attributes");
    com::release(token);
    let Some(attrs) = attrs else {
        refuse(&mut st, format!("voice: voice {index} has no Attributes key"));
        return Vec::new();
    };
    let val = com::string_value(attrs, Some("Language"));
    com::release(attrs);
    let raw = match val {
        Some(Some(v)) => v,
        Some(None) => String::new(),
        None => {
            refuse(&mut st, format!("voice: voice {index} declares no Language"));
            return Vec::new();
        }
    };
    let hex = com::lcid_text(&raw);
    let Some(lcid) = com::parse_hex_u32(&hex) else {
        refuse(&mut st, format!("voice: voice {index} has an unreadable Language '{hex}'"));
        return Vec::new();
    };
    match com::locale_name(lcid) {
        None => {
            refuse(&mut st, format!("voice: LCID 0x{lcid:x} has no locale name"));
            Vec::new()
        }
        Some(tag) => tag.map_or_else(Vec::new, String::into_bytes),
    }
}

/// stzenginevoiceselectvoice: installed voice `index` (from 1) made this voice's; OK, STALE, BAD_ARG (no such voice,
/// counted) or NO_SUCH_LANGUAGE (no voice category).
pub fn select_voice(id: i64, face_index: i64) -> i32 {
    let index = face_index.saturating_sub(1);
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return STALE };
    let iv = com::ptr(st.voices[s].handle);
    if iv.is_null() {
        return BAD_ARG;
    }
    let Some(e) = enum_voices(&mut st) else { return NO_SUCH_LANGUAGE };
    let token = u32::try_from(index).ok().and_then(|i| com::token_item(e, i));
    com::release(e);
    let Some(token) = token else {
        refuse(&mut st, format!("voice: cannot select voice {index} -- there is no such voice"));
        return BAD_ARG;
    };
    // SAFETY: iv is a live ISpVoice; SetVoice(This, ISpObjectToken*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult = com::method(iv, com::ispvoice::SET_VOICE);
        f(iv, token)
    };
    com::release(token);
    if hr < 0 {
        refuse(&mut st, format!("voice: SetVoice -> 0x{}", com::hex(hr)));
        return BAD_ARG;
    }
    OK
}

// ---- prosody -------------------------------------------------------------------------------------------------------------

/// stzenginevoicesetrate: SAPI's rate, -10..10; out of range is CLAMPED and the clamp reported (counted).
pub fn set_rate(id: i64, rate: i64) -> i32 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return STALE };
    let iv = com::ptr(st.voices[s].handle);
    if iv.is_null() {
        return BAD_ARG;
    }
    let clamped = rate.clamp(-10, 10);
    if clamped != rate {
        refuse(&mut st, format!("voice: rate {rate} clamped to {clamped} (SAPI takes -10..10)"));
    }
    let c = i32::try_from(clamped).unwrap_or(0);
    // SAFETY: iv is a live ISpVoice; SetRate(This, LONG).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, i32) -> Hresult = com::method(iv, com::ispvoice::SET_RATE);
        f(iv, c)
    };
    if hr >= 0 { OK } else { BAD_ARG }
}

/// stzenginevoicesetvolume: SAPI's volume, 0..100; out of range is CLAMPED and the clamp reported (counted).
pub fn set_volume(id: i64, volume: i64) -> i32 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return STALE };
    let iv = com::ptr(st.voices[s].handle);
    if iv.is_null() {
        return BAD_ARG;
    }
    let clamped = volume.clamp(0, 100);
    if clamped != volume {
        refuse(&mut st, format!("voice: volume {volume} clamped to {clamped} (SAPI takes 0..100)"));
    }
    let c = u16::try_from(clamped).unwrap_or(0);
    // SAFETY: iv is a live ISpVoice; SetVolume(This, USHORT).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u16) -> Hresult = com::method(iv, com::ispvoice::SET_VOLUME);
        f(iv, c)
    };
    if hr >= 0 { OK } else { BAD_ARG }
}

/// stzenginevoicesamplerate: 22050
pub fn sample_rate() -> i64 {
    i64::from(VOICE_RATE)
}

/// stzenginevoicechannelcount: 1
pub fn channel_count() -> i64 {
    i64::from(VOICE_CHANNELS)
}

/// stzenginevoicebitspersample: 16
pub fn bits_per_sample() -> i64 {
    i64::from(VOICE_BITS)
}
