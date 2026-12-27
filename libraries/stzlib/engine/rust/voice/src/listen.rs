//! Platform speech recognition, CLOSED GRAMMAR ONLY (VC3), ported from `engine/src/listen.zig` and
//! `ring_bridge_listen.zig` at stzlib 9f08c4dec, function for function, over SAPI 5.4 through COM (com.rs).
//!
//! The IN-PROCESS recognizer (SpInprocRecognizer: local, no network), one context, one grammar of the phrases the
//! caller declares (one per line). Recognition from a whole WAV in memory -- its chunks walked, not trusted at offset 36
//! -- or from the default input, a microphone; every result carries its confidence. A listener is a number: its slot
//! (from 1) in the low 32 bits, its generation in the high ones; a stale number is refused and counted (counter 4).
//!
//! Differences from the Zig, each in the report:
//! * a number whose slot bits are 0 names no listener: the Zig's cast of -1 to a slot stops the host;
//! * a recognizer index past 2^32 is no recognizer: the Zig's cast stops the host;
//! * a timeout past 2^32 - 1 milliseconds waits that long at most per wait: the Zig's cast stops the host;
//! * the recognised text, a recognizer's name and its language, and the last error are answered whole: the Zig keeps
//!   512, 256, 64 and 512 bytes, and answers nothing (or a fallback refusal text) past them.

use crate::com::{self, Hresult};
use std::ffi::{c_int, c_void};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const OK: i32 = 0;
pub const STALE: i32 = 1;
pub const BAD_ARG: i32 = 2;
pub const UNSUPPORTED: i32 = 3;
pub const NO_MATCH: i32 = 4;

pub const CTR_LISTENERS_LIVE: usize = 0;
pub const CTR_RECOGNITIONS: usize = 1;
pub const CTR_NO_MATCH: usize = 2;
pub const CTR_REFUSALS: usize = 3;
pub const CTR_STALE_HITS: usize = 4;
const CTR_COUNT: usize = 5;

const SPCAT_RECOGNIZERS: &str = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech\\Recognizers";
/// The listener's own speech profile, in Softanza's part of the registry -- see own_profile.
const PROFILE_ID: &str = "HKEY_CURRENT_USER\\Software\\Softanza\\Speech\\RecoProfiles\\Tokens\\listener";
const SPRAF_TOP_LEVEL: u32 = 0x01;
const SPRAF_ACTIVE: u32 = 0x02;
const SPRS_ACTIVE: c_int = 1;
const SPWT_LEXICAL: c_int = 1;
const SPEI_RECOGNITION: u16 = 38;
const SPEI_FALSE_RECOGNITION: u16 = 43;
const SP_GETWHOLEPHRASE: u32 = 0xFFFF_FFFF;
const GRAMMAR_ID: u64 = 1;
const RULE_NAME: &str = "stzcommands";

struct Listener {
    live: bool,
    generation: u32,
    recognizer: usize,
    context: usize,
    grammar: usize,
    n_phrases: u32,
    text: Vec<u8>,
    confidence: f64,
}

struct State {
    listeners: Vec<Listener>,
    com_ready: bool,
    counters: [f64; CTR_COUNT],
    last_error: Vec<u8>,
}

static STATE: Mutex<State> =
    Mutex::new(State { listeners: Vec::new(), com_ready: false, counters: [0.0; CTR_COUNT], last_error: Vec::new() });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn refuse(st: &mut State, msg: String) {
    st.counters[CTR_REFUSALS] += 1.0;
    st.last_error = msg.into_bytes();
}

/// stzenginelistencounter: counter i (0 listeners live, 1 recognitions, 2 no match, 3 refusals, 4 stale hits).
pub fn counter(i: usize) -> f64 {
    state().counters.get(i).copied().unwrap_or(0.0)
}

/// stzenginelistencountersreset
pub fn counters_reset() {
    state().counters = [0.0; CTR_COUNT];
}

/// stzenginelistenlasterror
pub fn last_error() -> Vec<u8> {
    state().last_error.clone()
}

fn ensure_com(st: &mut State) {
    if st.com_ready {
        return;
    }
    // SAFETY: CoInitializeEx with no reserved pointer, on the calling thread.
    let hr = unsafe { com::CoInitializeEx(std::ptr::null_mut(), com::COINIT_APARTMENTTHREADED) };
    st.com_ready = hr >= 0;
}

fn id_of(slot: usize, generation: u32) -> i64 {
    (i64::from(generation) << 32) | i64::try_from(slot + 1).unwrap_or(i64::MAX)
}

fn slot_of(st: &mut State, id: i64) -> Option<usize> {
    if id <= 0 {
        return None;
    }
    let slot = usize::try_from((id & 0xFFFF_FFFF) - 1).ok()?;
    let generation = u32::try_from(id >> 32).ok()?;
    if slot >= st.listeners.len() {
        return None;
    }
    let l = &st.listeners[slot];
    if !l.live || l.generation != generation {
        st.counters[CTR_STALE_HITS] += 1.0;
        return None;
    }
    Some(slot)
}

/// stzenginelistenisavailable: 1 when a recognizer is installed.
pub fn is_available() -> i32 {
    let mut st = state();
    ensure_com(&mut st);
    if !st.com_ready {
        return 0;
    }
    i32::from(count_installed(&mut st) > 0)
}

fn count_installed(st: &mut State) -> i64 {
    ensure_com(st);
    if !st.com_ready {
        return 0;
    }
    let Ok(e) = com::enum_tokens(SPCAT_RECOGNIZERS) else { return 0 };
    let n = com::token_count(e);
    com::release(e);
    n.map_or(0, i64::from)
}

/// stzenginelisteninstalledcount: the installed recognizers.
pub fn installed_count() -> i64 {
    count_installed(&mut state())
}

/// stzenginelisteninstalledname: the name of recognizer `index` (from 1 at the face); empty for none.
pub fn installed_name(face_index: i64) -> Vec<u8> {
    let index = face_index.saturating_sub(1);
    let mut st = state();
    if index < 0 {
        return Vec::new();
    }
    ensure_com(&mut st);
    let Ok(e) = com::enum_tokens(SPCAT_RECOGNIZERS) else { return Vec::new() };
    let token = u32::try_from(index).ok().and_then(|i| com::token_item(e, i));
    com::release(e);
    let Some(token) = token else {
        refuse(&mut st, format!("listen: there is no recognizer {index}"));
        return Vec::new();
    };
    let desc = com::string_value(token, None);
    com::release(token);
    desc.flatten().map_or_else(Vec::new, String::into_bytes)
}

/// The LCID of a recognizer token's `Attributes\Language`, or None.
fn token_lcid(token: *mut c_void) -> Option<u32> {
    let attrs = com::open_key(token, "Attributes")?;
    let val = com::string_value(attrs, Some("Language"));
    com::release(attrs);
    let raw = val?.unwrap_or_default();
    com::parse_hex_u32(&com::lcid_text(&raw))
}

/// stzenginelisteninstalledlanguage: the BCP-47 tag of recognizer `index` (from 1); empty for none.
pub fn installed_language(face_index: i64) -> Vec<u8> {
    let index = face_index.saturating_sub(1);
    let mut st = state();
    if index < 0 {
        return Vec::new();
    }
    ensure_com(&mut st);
    let Ok(e) = com::enum_tokens(SPCAT_RECOGNIZERS) else { return Vec::new() };
    let token = u32::try_from(index).ok().and_then(|i| com::token_item(e, i));
    com::release(e);
    let Some(token) = token else { return Vec::new() };
    let lcid = token_lcid(token);
    com::release(token);
    let Some(lcid) = lcid else { return Vec::new() };
    com::locale_name(lcid).flatten().map_or_else(Vec::new, String::into_bytes)
}

/// primaryLangId: the LCID of the first installed recognizer, the language a grammar is reset to; 0 for none.
fn primary_lang_id() -> u32 {
    let Ok(e) = com::enum_tokens(SPCAT_RECOGNIZERS) else { return 0 };
    let token = com::token_item(e, 0);
    com::release(e);
    let Some(token) = token else { return 0 };
    let lcid = token_lcid(token);
    com::release(token);
    lcid.unwrap_or(0)
}

// ---- lifecycle -----------------------------------------------------------------------------------------------------------

/// Give the recognizer a speech profile of this library's own, so that the person's Windows profile is neither read nor
/// changed (listen.zig holds the measure). When it cannot be made, the Windows profile is used, and still not changed.
fn own_profile(rec: *mut c_void) {
    let mut tok: *mut c_void = std::ptr::null_mut();
    // SAFETY: the ids are SAPI's; tok receives an ISpObjectToken.
    let hr = unsafe {
        com::CoCreateInstance(&com::CLSID_SP_OBJECT_TOKEN, std::ptr::null_mut(), com::CLSCTX_ALL, &com::IID_ISP_OBJECT_TOKEN, &mut tok)
    };
    if hr < 0 || tok.is_null() {
        return;
    }
    let id = com::wide(PROFILE_ID);
    // SAFETY: tok is a live ISpObjectToken; SetId(This, LPCWSTR category, LPCWSTR token, WINBOOL create); id outlives the
    // call. rec is a live ISpRecognizer; SetRecoProfile(This, ISpObjectToken*) takes its own reference.
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const u16, *const u16, c_int) -> Hresult = com::method(tok, com::isptoken::SET_ID);
        if f(tok, std::ptr::null(), id.as_ptr(), 1) >= 0 {
            let g: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult = com::method(rec, com::isprecognizer::SET_RECO_PROFILE);
            g(rec, tok);
        }
    }
    com::release(tok);
}

/// stzenginelistenopen: a listener (recognizer, context, grammar); its number, or 0 with a counted refusal.
pub fn open() -> i64 {
    let mut st = state();
    ensure_com(&mut st);
    if !st.com_ready {
        return 0;
    }
    let mut rec: *mut c_void = std::ptr::null_mut();
    // SAFETY: the ids are SAPI's; rec receives an ISpRecognizer.
    let hr = unsafe {
        com::CoCreateInstance(&com::CLSID_SP_INPROC_RECOGNIZER, std::ptr::null_mut(), com::CLSCTX_ALL, &com::IID_ISP_RECOGNIZER, &mut rec)
    };
    if hr < 0 || rec.is_null() {
        refuse(&mut st, format!("listen: no in-process recognizer -> 0x{}", com::hex(hr)));
        return 0;
    }
    own_profile(rec);
    // what it hears, it does not keep: without this the recognizer adapts to the speech it hears and writes what it
    // learned into the Windows speech profile, which outlives the program (listen.zig holds the measure)
    for name in ["AdaptationOn", "PersistedBackgroundAdaptation", "PersistedLanguageModelAdaptation"] {
        let w = com::wide(name);
        // SAFETY: rec is a live ISpRecognizer; SetPropertyNum(This, LPCWSTR, LONG); w outlives the call. An answer
        // other than S_OK is a recognizer without that property, which then has nothing to turn off.
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> Hresult = com::method(rec, com::isprecognizer::SET_PROPERTY_NUM);
            f(rec, w.as_ptr(), 0);
        }
    }
    let mut ctx: *mut c_void = std::ptr::null_mut();
    // SAFETY: rec is a live ISpRecognizer; CreateRecoContext(This, ISpRecoContext**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult = com::method(rec, com::isprecognizer::CREATE_RECO_CONTEXT);
        f(rec, &mut ctx)
    };
    if hr < 0 || ctx.is_null() {
        refuse(&mut st, format!("listen: CreateRecoContext -> 0x{}", com::hex(hr)));
        com::release(rec);
        return 0;
    }
    // recognitions AND false recognitions: a rejection is information
    let interest: u64 = (1u64 << SPEI_RECOGNITION) | (1u64 << SPEI_FALSE_RECOGNITION);
    // SAFETY: ctx is a live ISpRecoContext; SetInterest(This, ULONGLONG, ULONGLONG).
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u64, u64) -> Hresult = com::method(ctx, com::isprecocontext::SET_INTEREST);
        f(ctx, interest, interest);
    }
    let mut gram: *mut c_void = std::ptr::null_mut();
    // SAFETY: ctx is a live ISpRecoContext; CreateGrammar(This, ULONGLONG, ISpRecoGrammar**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u64, *mut *mut c_void) -> Hresult = com::method(ctx, com::isprecocontext::CREATE_GRAMMAR);
        f(ctx, GRAMMAR_ID, &mut gram)
    };
    if hr < 0 || gram.is_null() {
        refuse(&mut st, format!("listen: CreateGrammar -> 0x{}", com::hex(hr)));
        com::release(ctx);
        com::release(rec);
        return 0;
    }
    let fresh = |generation: u32| Listener {
        live: true,
        generation,
        recognizer: com::addr(rec),
        context: com::addr(ctx),
        grammar: com::addr(gram),
        n_phrases: 0,
        text: Vec::new(),
        confidence: 0.0,
    };
    if let Some(i) = st.listeners.iter().position(|l| !l.live) {
        let generation = st.listeners[i].generation;
        st.listeners[i] = fresh(generation);
        st.counters[CTR_LISTENERS_LIVE] += 1.0;
        return id_of(i, generation);
    }
    st.listeners.push(fresh(1));
    st.counters[CTR_LISTENERS_LIVE] += 1.0;
    id_of(st.listeners.len() - 1, 1)
}

/// stzenginelistenfree: OK, or STALE (counted).
pub fn free(id: i64) -> i32 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return STALE };
    let l = &mut st.listeners[s];
    com::release(com::ptr(l.grammar));
    com::release(com::ptr(l.context));
    com::release(com::ptr(l.recognizer));
    l.grammar = 0;
    l.context = 0;
    l.recognizer = 0;
    l.live = false;
    l.generation = l.generation.wrapping_add(1);
    if l.generation == 0 {
        l.generation = 1;
    }
    st.counters[CTR_LISTENERS_LIVE] -= 1.0;
    OK
}

/// stzenginelistenlivecount
pub fn live_count() -> i64 {
    i64::try_from(state().listeners.iter().filter(|l| l.live).count()).unwrap_or(i64::MAX)
}

// ---- the grammar ---------------------------------------------------------------------------------------------------------

/// stzenginelistensetphrases: the phrases (one per line, trimmed of space, tab and CR; empty lines and lines that are
/// not UTF-8 skipped) made the listener's whole grammar; OK, STALE or BAD_ARG (counted).
pub fn set_phrases(id: i64, phrases: &[u8]) -> i32 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return STALE };
    let gram = com::ptr(st.listeners[s].grammar);
    if gram.is_null() {
        return BAD_ARG;
    }
    // the grammar needs a language before it takes a word (else every word is E_INVALIDARG)
    let langid = u16::try_from(primary_lang_id() & 0xFFFF).unwrap_or(0);
    // SAFETY: gram is a live ISpRecoGrammar; ResetGrammar(This, WORD).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u16) -> Hresult = com::method(gram, com::isprecogrammar::RESET_GRAMMAR);
        f(gram, langid)
    };
    if hr < 0 {
        refuse(&mut st, format!("listen: ResetGrammar(0x{langid:x}) failed -- no lexicon for that language"));
        return BAD_ARG;
    }
    let rule = com::wide(RULE_NAME);
    let mut hstate: *mut c_void = std::ptr::null_mut();
    // SAFETY: gram is a live ISpRecoGrammar; GetRule(This, LPCWSTR, DWORD, DWORD, WINBOOL, SPSTATEHANDLE*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const u16, u32, u32, c_int, *mut *mut c_void) -> Hresult =
            com::method(gram, com::isprecogrammar::GET_RULE);
        f(gram, rule.as_ptr(), 0, SPRAF_TOP_LEVEL | SPRAF_ACTIVE, 1, &mut hstate)
    };
    if hr < 0 {
        refuse(&mut st, format!("listen: GetRule -> 0x{}", com::hex(hr)));
        return BAD_ARG;
    }
    // SAFETY: gram is a live ISpRecoGrammar; ClearRule(This, SPSTATEHANDLE) on the state GetRule made.
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult = com::method(gram, com::isprecogrammar::CLEAR_RULE);
        f(gram, hstate);
    }
    let separator = com::wide(" ");
    let mut n: u32 = 0;
    for raw in phrases.split(|&b| b == b'\n') {
        let phrase = trim(raw);
        if phrase.is_empty() {
            continue;
        }
        let Ok(text) = std::str::from_utf8(phrase) else { continue };
        let w = com::wide(text);
        // SAFETY: gram is a live ISpRecoGrammar; AddWordTransition(This, SPSTATEHANDLE, SPSTATEHANDLE, LPCWSTR,
        // LPCWSTR, SPGRAMMARWORDTYPE, float, const SPPROPERTYINFO*); a null destination ends the rule.
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *const u16, *const u16, c_int, f32, *const c_void) -> Hresult =
                com::method(gram, com::isprecogrammar::ADD_WORD_TRANSITION);
            f(gram, hstate, std::ptr::null_mut(), w.as_ptr(), separator.as_ptr(), SPWT_LEXICAL, 1.0, std::ptr::null())
        };
        if hr < 0 {
            refuse(&mut st, format!("listen: AddWordTransition('{text}') -> 0x{}", com::hex(hr)));
            return BAD_ARG;
        }
        n += 1;
    }
    if n == 0 {
        refuse(&mut st, String::from("listen: no usable phrases in the grammar"));
        return BAD_ARG;
    }
    // SAFETY: gram is a live ISpRecoGrammar; Commit(This, DWORD).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u32) -> Hresult = com::method(gram, com::isprecogrammar::COMMIT);
        f(gram, 0)
    };
    if hr < 0 {
        refuse(&mut st, format!("listen: Commit -> 0x{}", com::hex(hr)));
        return BAD_ARG;
    }
    // SAFETY: gram is a live ISpRecoGrammar; SetRuleState(This, LPCWSTR, void*, SPRULESTATE).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const u16, *mut c_void, c_int) -> Hresult =
            com::method(gram, com::isprecogrammar::SET_RULE_STATE);
        f(gram, rule.as_ptr(), std::ptr::null_mut(), SPRS_ACTIVE)
    };
    if hr < 0 {
        refuse(&mut st, format!("listen: SetRuleState -> 0x{}", com::hex(hr)));
        return BAD_ARG;
    }
    st.listeners[s].n_phrases = n;
    OK
}

/// std.mem.trim(u8, raw, " \t\r")
fn trim(raw: &[u8]) -> &[u8] {
    let is_t = |b: &u8| *b == b' ' || *b == b'\t' || *b == b'\r';
    let start = raw.iter().position(|b| !is_t(b)).unwrap_or(raw.len());
    let end = raw.iter().rposition(|b| !is_t(b)).map_or(start, |p| p + 1);
    &raw[start..end.max(start)]
}

/// stzenginelistenphrasecount
pub fn phrase_count(id: i64) -> i64 {
    let mut st = state();
    slot_of(&mut st, id).map_or(0, |s| i64::from(st.listeners[s].n_phrases))
}

// ---- listening -----------------------------------------------------------------------------------------------------------

/// parseWav: the format and the samples of a WAV, its chunks WALKED (SAPI's own files put `data` at 46, not 36).
fn parse_wav(wav: &[u8]) -> Option<(com::WaveFormatEx, &[u8])> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let u16_at = |p: usize| u16::from_le_bytes([wav[p], wav[p + 1]]);
    let u32_at = |p: usize| u32::from_le_bytes([wav[p], wav[p + 1], wav[p + 2], wav[p + 3]]);
    let mut fmt: Option<com::WaveFormatEx> = None;
    let mut p: usize = 12;
    while p + 8 <= wav.len() {
        let id = &wav[p..p + 4];
        let sz = usize::try_from(u32_at(p + 4)).unwrap_or(usize::MAX);
        let body = p + 8;
        if id == b"fmt " && body + 16 <= wav.len() {
            fmt = Some(com::WaveFormatEx {
                format_tag: u16_at(body),
                channels: u16_at(body + 2),
                samples_per_sec: u32_at(body + 4),
                avg_bytes_per_sec: u32_at(body + 8),
                block_align: u16_at(body + 12),
                bits_per_sample: u16_at(body + 14),
                cb_size: 0,
            });
        } else if id == b"data" {
            let f = fmt?;
            let end = wav.len().min(body.saturating_add(sz));
            return Some((f, &wav[body..end]));
        }
        p = body.saturating_add(sz).saturating_add(sz % 2);
    }
    None
}

/// stzenginelistentowav: a whole WAV recognised against the grammar; OK, NO_MATCH, STALE or BAD_ARG. The text and
/// its confidence are read with lasttext and lastconfidence.
pub fn listen_to_wav(id: i64, wav: &[u8]) -> i32 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return STALE };
    st.listeners[s].text.clear();
    st.listeners[s].confidence = 0.0;
    if st.listeners[s].n_phrases == 0 {
        refuse(&mut st, String::from("listen: declare the phrases before listening"));
        return BAD_ARG;
    }
    let Some((fmt, pcm)) = parse_wav(wav) else {
        refuse(&mut st, String::from("listen: that is not a WAV this tier can read"));
        return BAD_ARG;
    };
    let mut base: *mut c_void = std::ptr::null_mut();
    // SAFETY: a new stream over a new HGLOBAL, freed with the stream.
    if unsafe { com::CreateStreamOnHGlobal(std::ptr::null_mut(), 1, &mut base) } < 0 || base.is_null() {
        return BAD_ARG;
    }
    let mut written: u32 = 0;
    let n = u32::try_from(pcm.len()).unwrap_or(u32::MAX);
    // SAFETY: base is a live IStream; Write(This, const void*, ULONG, ULONG*) of n bytes of pcm, then
    // Seek(This, LARGE_INTEGER, DWORD, ULARGE_INTEGER*) back to the start (STREAM_SEEK_SET).
    unsafe {
        let w: unsafe extern "system" fn(*mut c_void, *const c_void, u32, *mut u32) -> Hresult = com::method(base, com::istream::WRITE);
        w(base, pcm.as_ptr().cast(), n, &mut written);
        let sk: unsafe extern "system" fn(*mut c_void, i64, u32, *mut u64) -> Hresult = com::method(base, com::istream::SEEK);
        sk(base, 0, 0, std::ptr::null_mut());
    }
    let result = listen_through(&mut st, s, base, &fmt);
    com::release(base);
    result
}

fn listen_through(st: &mut State, s: usize, base: *mut c_void, fmt: &com::WaveFormatEx) -> i32 {
    let mut stream: *mut c_void = std::ptr::null_mut();
    // SAFETY: the ids are SAPI's; stream receives an ISpStream.
    let hr = unsafe {
        com::CoCreateInstance(&com::CLSID_SP_STREAM, std::ptr::null_mut(), com::CLSCTX_ALL, &com::IID_ISP_STREAM, &mut stream)
    };
    if hr < 0 || stream.is_null() {
        return BAD_ARG;
    }
    let result = listen_stream(st, s, base, stream, fmt);
    com::release(stream);
    result
}

fn listen_stream(st: &mut State, s: usize, base: *mut c_void, stream: *mut c_void, fmt: &com::WaveFormatEx) -> i32 {
    // SAFETY: stream is a live ISpStream; SetBaseStream(This, IStream*, REFGUID, const WAVEFORMATEX*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *const com::Guid, *const com::WaveFormatEx) -> Hresult =
            com::method(stream, com::ispstream::SET_BASE_STREAM);
        f(stream, base, &com::SPDFID_WAVE_FORMAT_EX, fmt)
    };
    if hr < 0 {
        refuse(st, String::from("listen: SetBaseStream failed -- the WAV format may be unsupported"));
        return BAD_ARG;
    }
    let rec = com::ptr(st.listeners[s].recognizer);
    if rec.is_null() {
        return BAD_ARG;
    }
    if set_input(rec, stream) < 0 {
        refuse(st, String::from("listen: SetInput failed"));
        return BAD_ARG;
    }
    pump(st, s, 4000)
}

fn set_input(rec: *mut c_void, input: *mut c_void) -> Hresult {
    // SAFETY: rec is a live ISpRecognizer; SetInput(This, IUnknown*, WINBOOL) -- an ISpStream is an IUnknown, and null
    // is the default input.
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, c_int) -> Hresult = com::method(rec, com::isprecognizer::SET_INPUT);
        f(rec, input, 1)
    }
}

/// stzenginelistentomicrophone: the default input (a microphone, local only) listened to until a phrase of the
/// grammar is heard or `timeout_ms` passes; OK, NO_MATCH, STALE or BAD_ARG.
pub fn listen_to_microphone(id: i64, timeout_ms: i64) -> i32 {
    let mut st = state();
    let Some(s) = slot_of(&mut st, id) else { return STALE };
    st.listeners[s].text.clear();
    st.listeners[s].confidence = 0.0;
    if st.listeners[s].n_phrases == 0 {
        refuse(&mut st, String::from("listen: declare the phrases before listening"));
        return BAD_ARG;
    }
    let rec = com::ptr(st.listeners[s].recognizer);
    if rec.is_null() {
        return BAD_ARG;
    }
    if set_input(rec, std::ptr::null_mut()) < 0 {
        refuse(&mut st, String::from("listen: no audio input available"));
        return BAD_ARG;
    }
    pump(&mut st, s, timeout_ms)
}

/// pump: the context's events read until a recognition (OK), a false recognition or the deadline (NO_MATCH, counted).
fn pump(st: &mut State, s: usize, timeout_ms: i64) -> i32 {
    let ctx = com::ptr(st.listeners[s].context);
    if ctx.is_null() {
        return BAD_ARG;
    }
    let start = Instant::now();
    let total = Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
    while start.elapsed() < total {
        let remain = total.saturating_sub(start.elapsed());
        let ms = u32::try_from(remain.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: ctx is a live ISpRecoContext; WaitForNotifyEvent(This, DWORD).
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, u32) -> Hresult = com::method(ctx, com::isprecocontext::WAIT_FOR_NOTIFY_EVENT);
            f(ctx, ms)
        };
        if hr < 0 {
            break;
        }
        loop {
            let mut ev = com::SpEvent::default();
            let mut fetched: u32 = 0;
            // SAFETY: ctx is a live ISpRecoContext; GetEvents(This, ULONG, SPEVENT*, ULONG*) writes at most one event.
            let hr = unsafe {
                let f: unsafe extern "system" fn(*mut c_void, u32, *mut com::SpEvent, *mut u32) -> Hresult =
                    com::method(ctx, com::isprecocontext::GET_EVENTS);
                f(ctx, 1, &mut ev, &mut fetched)
            };
            if hr < 0 || fetched != 1 {
                break;
            }
            if ev.event_id == SPEI_RECOGNITION {
                read_result(st, s, ev.l_param);
                st.counters[CTR_RECOGNITIONS] += 1.0;
                return OK;
            } else if ev.event_id == SPEI_FALSE_RECOGNITION {
                st.counters[CTR_NO_MATCH] += 1.0;
                return NO_MATCH;
            }
        }
    }
    st.counters[CTR_NO_MATCH] += 1.0;
    NO_MATCH
}

/// The text and the confidence of a recognition event's result (an ISpRecoResult in lParam), which is released.
fn read_result(st: &mut State, s: usize, l_param: isize) {
    let res = com::ptr(usize::try_from(l_param).unwrap_or(0));
    if res.is_null() {
        return;
    }
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: res is the ISpRecoResult SAPI passed; GetText(This, ULONG, ULONG, WINBOOL, LPWSTR*, BYTE*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u32, u32, c_int, *mut *mut u16, *mut u8) -> Hresult =
            com::method(res, com::isprecoresult::GET_TEXT);
        f(res, SP_GETWHOLEPHRASE, SP_GETWHOLEPHRASE, 1, &mut text, std::ptr::null_mut())
    };
    if hr >= 0 && !text.is_null() {
        // SAFETY: text is the CoTaskMem text GetText answered, owned here.
        st.listeners[s].text = unsafe { com::take_wide(text) }.map_or_else(Vec::new, String::into_bytes);
    }
    // CONFIDENCE TRAVELS WITH THE TEXT, always
    let mut phrase: *mut com::SpPhraseHead = std::ptr::null_mut();
    // SAFETY: res is the ISpRecoResult; GetPhrase(This, SPPHRASE**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut *mut com::SpPhraseHead) -> Hresult = com::method(res, com::isprecoresult::GET_PHRASE);
        f(res, &mut phrase)
    };
    if hr >= 0 && !phrase.is_null() {
        // SAFETY: phrase is the CoTaskMem SPPHRASE GetPhrase answered, whose head SpPhraseHead lays out; freed once.
        unsafe {
            st.listeners[s].confidence = f64::from((*phrase).rule.sr_engine_confidence);
            com::CoTaskMemFree(phrase.cast());
        }
    }
    com::release(res);
}

/// stzenginelistenlasttext: the last recognised text; empty for none.
pub fn last_text(id: i64) -> Vec<u8> {
    let mut st = state();
    slot_of(&mut st, id).map_or_else(Vec::new, |s| st.listeners[s].text.clone())
}

/// stzenginelistenlastconfidence: its confidence (SAPI's SREngineConfidence); 0 for none.
pub fn last_confidence(id: i64) -> f64 {
    let mut st = state();
    slot_of(&mut st, id).map_or(0.0, |s| st.listeners[s].confidence)
}
