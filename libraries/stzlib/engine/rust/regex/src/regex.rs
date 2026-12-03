//! Regular expressions over pcre2 (UTF and UCP always on), ported from `engine/src/regex.zig` at stzlib 9f08c4dec,
//! function for function, together with the small conversions ring_bridge_regex.zig makes (a 1-based start position
//! made 0-based, a null regex answering a neutral value).
//!
//! Two differences from the Zig column, each recorded in U3's report:
//! * a capture, a capture by name and a group name are answered whole; the Zig bridge copies them through fixed
//!   buffers of 4,096 and 256 bytes and answers an empty text past them;
//! * the C exports of `stz_regex_entry.zig` (stz_regex_new, ...) are not carried: no host loads them, Haro reaches the
//!   group through the registered names.
//!
//! Offsets are bytes. Capture k+1 is group k; capture 1 is the whole match.

use crate::ffi;
use std::ffi::c_int;
use std::ptr::null_mut;
use std::sync::{Mutex, MutexGuard};

const MAX_PATTERN_LEN: usize = 8192;
const FLAG_CASE_I: u32 = 1;
const FLAG_DOT_ALL: u32 = 2;
const FLAG_MULTILINE: u32 = 4;
const FLAG_EXTENDED: u32 = 8;
const FLAG_UNGREEDY: u32 = 16;
const MT_ENTIRE: u32 = 0;
const MT_ENTIRE_PARTIAL: u32 = 1;
const MT_FIRST_PARTIAL: u32 = 2;
const MT_NONE: u32 = 3;
/// The characters `escape` puts a backslash before: the set the library's EscapedForRegex() always used.
const REGEX_META: &[u8] = b".*+?^${}[]()|\\";

#[derive(Clone, Copy)]
struct Cap {
    start: i64,
    end: i64,
}

struct State {
    code: *mut ffi::Code,
    md: *mut ffi::MatchData,
    mctx: *mut ffi::MatchContext,
    matched: bool,
    /// the subject of the last match, owned (regex.zig: a borrowed subject was read after the caller freed it)
    input: Vec<u8>,
    captures: Vec<Cap>,
    max_input_len: u32,
}

// SAFETY: the three pcre2 objects belong to this State alone and are used only through the Regex's Mutex.
unsafe impl Send for State {}

impl Drop for State {
    fn drop(&mut self) {
        // SAFETY: each pointer is pcre2's, made for this State and freed once, here.
        unsafe {
            if !self.mctx.is_null() {
                ffi::pcre2_match_context_free_8(self.mctx);
            }
            ffi::pcre2_match_data_free_8(self.md);
            ffi::pcre2_code_free_8(self.code);
        }
    }
}

pub struct Regex {
    state: Mutex<State>,
}

impl Regex {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl State {
    fn too_long(&self, inp: &[u8]) -> bool {
        inp.len() > usize::try_from(self.max_input_len).unwrap_or(usize::MAX)
    }

    fn set_input(&mut self, inp: &[u8]) {
        self.input.clear();
        self.input.extend_from_slice(inp);
    }

    fn run(&mut self, inp: &[u8], start: usize, opts: u32) -> c_int {
        let subject = subject_ptr(inp);
        // SAFETY: code and md are this State's; subject points at inp.len() readable bytes (a real buffer even for an
        // empty subject), lent for the call.
        unsafe { ffi::pcre2_match_8(self.code, subject, inp.len(), start, opts, self.md, self.mctx) }
    }

    /// pair i of the last match's ovector
    fn pair(&self, i: usize) -> (usize, usize) {
        // SAFETY: the ovector belongs to md, sized from the pattern, and i is below the pair count pcre2 answered.
        unsafe {
            let ov = ffi::pcre2_get_ovector_pointer_8(self.md);
            (*ov.add(2 * i), *ov.add(2 * i + 1))
        }
    }

    fn push(&mut self, s: usize, e: usize) {
        if s == ffi::UNSET {
            self.captures.push(Cap { start: -1, end: -1 });
        } else {
            // offsets are below the subject's length, itself below max_input_len (u32), so they fit an i64
            self.captures.push(Cap { start: i64::try_from(s).unwrap_or(-1), end: i64::try_from(e).unwrap_or(-1) });
        }
    }

    fn record(&mut self, rc: c_int) {
        let pairs = usize::try_from(rc).unwrap_or(0);
        for i in 0..pairs {
            let (s, e) = self.pair(i);
            self.push(s, e);
        }
    }

    fn slice_of(&self, c: Cap) -> Vec<u8> {
        if c.start < 0 || c.end < 0 {
            return Vec::new();
        }
        let (Ok(s), Ok(e)) = (usize::try_from(c.start), usize::try_from(c.end)) else { return Vec::new() };
        if s >= e || e > self.input.len() {
            return Vec::new();
        }
        self.input[s..e].to_vec()
    }
}

/// The one byte an empty subject points at. An empty slice's pointer is a dangling placeholder (the address 1 for a
/// byte slice); pcre2 steps back from the subject pointer, the address wraps, and the C build's pointer-overflow trap
/// stops the host -- so every subject pcre2 is handed is a real buffer, its length unchanged (0).
static EMPTY_SUBJECT: [u8; 1] = [0];

/// The pointer pcre2 is given for a subject: the subject's own, or EMPTY_SUBJECT's when it is empty.
fn subject_ptr(inp: &[u8]) -> *const u8 {
    if inp.is_empty() { EMPTY_SUBJECT.as_ptr() } else { inp.as_ptr() }
}

fn options(flags: u32) -> u32 {
    let mut o = ffi::UTF | ffi::UCP;
    if flags & FLAG_CASE_I != 0 {
        o |= ffi::CASELESS;
    }
    if flags & FLAG_DOT_ALL != 0 {
        o |= ffi::DOTALL;
    }
    if flags & FLAG_MULTILINE != 0 {
        o |= ffi::MULTILINE;
    }
    if flags & FLAG_EXTENDED != 0 {
        o |= ffi::EXTENDED;
    }
    if flags & FLAG_UNGREEDY != 0 {
        o |= ffi::UNGREEDY;
    }
    o
}

/// The byte after the character that starts at pos (Zig: std.unicode.utf8ByteSequenceLength, or one byte).
fn next_char_pos(inp: &[u8], pos: usize) -> usize {
    let Some(&b) = inp.get(pos) else { return pos + 1 };
    let n = match b {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    };
    pos + n
}

/// A 1-based position from Haro, 0-based (ring_bridge_regex.zig: `if (raw > 0) raw - 1 else 0`).
fn zero_based(raw: usize) -> usize {
    raw.saturating_sub(1)
}

pub fn new(pat: &[u8], flags: u32) -> Option<Regex> {
    if pat.is_empty() || pat.len() > MAX_PATTERN_LEN {
        return None;
    }
    let mut err: c_int = 0;
    let mut off: usize = 0;
    // SAFETY: pcre2 reads pat.len() bytes of pat, and writes the two error outputs.
    let code = unsafe { ffi::pcre2_compile_8(pat.as_ptr(), pat.len(), options(flags), &mut err, &mut off, null_mut()) };
    if code.is_null() {
        return None;
    }
    // SAFETY: code is the pattern compiled just above.
    let md = unsafe { ffi::pcre2_match_data_create_from_pattern_8(code, null_mut()) };
    if md.is_null() {
        // SAFETY: code is ours and not used again.
        unsafe { ffi::pcre2_code_free_8(code) };
        return None;
    }
    Some(Regex {
        state: Mutex::new(State {
            code,
            md,
            mctx: null_mut(),
            matched: false,
            input: Vec::new(),
            captures: Vec::new(),
            max_input_len: 67_108_864,
        }),
    })
}

pub fn free(r: Option<Regex>) {
    drop(r);
}

pub fn set_limits(r: Option<&Regex>, max_steps: u32, max_input_len: u32, max_depth: u16) {
    let Some(r) = r else { return };
    let mut s = r.lock();
    if max_input_len > 0 {
        s.max_input_len = max_input_len;
    }
    if max_steps > 0 || max_depth > 0 {
        if s.mctx.is_null() {
            // SAFETY: a new match context with the default memory functions
            s.mctx = unsafe { ffi::pcre2_match_context_create_8(null_mut()) };
        }
        if !s.mctx.is_null() {
            // SAFETY: mctx is this State's
            unsafe {
                if max_steps > 0 {
                    ffi::pcre2_set_match_limit_8(s.mctx, max_steps);
                }
                if max_depth > 0 {
                    ffi::pcre2_set_depth_limit_8(s.mctx, u32::from(max_depth));
                }
            }
        }
    }
}

pub fn match_at(r: Option<&Regex>, inp: &[u8], raw: usize) -> i64 {
    let Some(r) = r else { return 0 };
    let start = zero_based(raw);
    let mut s = r.lock();
    if s.too_long(inp) {
        s.matched = false;
        return 0;
    }
    s.set_input(inp);
    s.captures.clear();
    let rc = s.run(inp, start, 0);
    if rc < 0 {
        s.matched = false;
        return 0;
    }
    s.matched = true;
    s.record(rc);
    1
}

pub fn match_all(r: Option<&Regex>, inp: &[u8]) -> i64 {
    let Some(r) = r else { return 0 };
    let mut s = r.lock();
    if s.too_long(inp) {
        return 0;
    }
    s.set_input(inp);
    s.captures.clear();
    let mut pos = 0;
    let mut n: i64 = 0;
    // the subject is checked as UTF-8 once, on the first call (regex.zig: else O(matches * length))
    let mut opts = 0;
    while pos <= inp.len() {
        let rc = s.run(inp, pos, opts);
        if rc < 0 {
            break;
        }
        s.record(rc);
        n += 1;
        let (ms, me) = s.pair(0);
        if me == ms {
            // a zero-length match: one character on
            if pos >= inp.len() {
                break;
            }
            pos = next_char_pos(inp, pos);
        } else {
            pos = me;
        }
        opts = ffi::NO_UTF_CHECK;
    }
    s.matched = n > 0;
    n
}

pub fn has_match(r: Option<&Regex>) -> i64 {
    r.map_or(0, |r| i64::from(r.lock().matched))
}

pub fn capture_count(r: Option<&Regex>) -> i64 {
    r.map_or(0, |r| i64::try_from(r.lock().captures.len()).unwrap_or(i64::MAX))
}

fn capture(r: &Regex, idx: i32) -> Option<Cap> {
    let i = usize::try_from(idx.checked_sub(1)?).ok()?;
    r.lock().captures.get(i).copied()
}

pub fn capture_start(r: Option<&Regex>, idx: i32) -> i64 {
    match r.and_then(|r| capture(r, idx)) {
        Some(c) if c.start >= 0 => c.start + 1,
        Some(c) => c.start,
        None => -1,
    }
}

pub fn capture_end(r: Option<&Regex>, idx: i32) -> i64 {
    match r.and_then(|r| capture(r, idx)) {
        Some(c) if c.end >= 0 => c.end + 1,
        Some(c) => c.end,
        None => -1,
    }
}

pub fn capture_text(r: Option<&Regex>, idx: i32) -> Vec<u8> {
    let Some(r) = r else { return Vec::new() };
    let Some(c) = capture(r, idx) else { return Vec::new() };
    r.lock().slice_of(c)
}

pub fn capture_by_name(r: Option<&Regex>, name: &[u8]) -> Vec<u8> {
    let Some(r) = r else { return Vec::new() };
    if name.is_empty() {
        return Vec::new();
    }
    let s = r.lock();
    if !s.matched {
        return Vec::new();
    }
    // pcre2 reads the name up to a NUL, as the Zig bridge's NUL-terminated copy gives it
    let mut z = name.to_vec();
    z.push(0);
    // SAFETY: code is this State's; z is NUL-terminated.
    let group = unsafe { ffi::pcre2_substring_number_from_name_8(s.code, z.as_ptr()) };
    let Ok(idx) = usize::try_from(group) else { return Vec::new() };
    match s.captures.get(idx) {
        Some(&c) => s.slice_of(c),
        None => Vec::new(),
    }
}

fn info_u32(s: &State, what: u32) -> Option<u32> {
    let mut v: u32 = 0;
    // SAFETY: code is this State's; the item asked for is a uint32_t.
    let rc = unsafe { ffi::pcre2_pattern_info_8(s.code, what, (&raw mut v).cast()) };
    if rc == 0 { Some(v) } else { None }
}

pub fn named_group_count(r: Option<&Regex>) -> i64 {
    r.and_then(|r| info_u32(&r.lock(), ffi::INFO_NAMECOUNT)).map_or(0, i64::from)
}

pub fn named_group_name(r: Option<&Regex>, idx: i32) -> Vec<u8> {
    let Some(r) = r else { return Vec::new() };
    if idx < 1 {
        return Vec::new();
    }
    let s = r.lock();
    let Some(count) = info_u32(&s, ffi::INFO_NAMECOUNT) else { return Vec::new() };
    let Ok(k) = u32::try_from(idx) else { return Vec::new() };
    if k > count {
        return Vec::new();
    }
    let Some(entry_size) = info_u32(&s, ffi::INFO_NAMEENTRYSIZE) else { return Vec::new() };
    let mut table: *const u8 = std::ptr::null();
    // SAFETY: code is this State's; the item asked for is a PCRE2_SPTR.
    if unsafe { ffi::pcre2_pattern_info_8(s.code, ffi::INFO_NAMETABLE, (&raw mut table).cast()) } != 0 || table.is_null() {
        return Vec::new();
    }
    let size = usize::try_from(entry_size).unwrap_or(0);
    let max_len = size.saturating_sub(3);
    let at = usize::try_from(k - 1).unwrap_or(0) * size;
    // SAFETY: the table holds `count` entries of `size` bytes: two bytes of group number, the name, a NUL; k <= count.
    let entry = unsafe { std::slice::from_raw_parts(table.add(at), size) };
    let name = &entry[2..];
    let len = name.iter().take(max_len).take_while(|&&b| b != 0).count();
    name[..len].to_vec()
}

pub fn partial_match(r: Option<&Regex>, inp: &[u8], raw: usize) -> i64 {
    let Some(r) = r else { return 0 };
    let start = zero_based(raw);
    let mut s = r.lock();
    if s.too_long(inp) {
        return 0;
    }
    s.set_input(inp);
    s.captures.clear();
    let rc = s.run(inp, start, ffi::PARTIAL_SOFT);
    if rc == ffi::ERROR_PARTIAL {
        s.matched = false;
        let (a, b) = s.pair(0);
        s.push(a, b);
        return 2;
    }
    if rc < 0 {
        s.matched = false;
        return 0;
    }
    s.matched = true;
    s.record(rc);
    1
}

pub fn match_typed(r: Option<&Regex>, inp: &[u8], raw: usize, mt: u32) -> i64 {
    let Some(r) = r else { return 0 };
    // ring_bridge_regex.zig's MatchTyped converts its start once: `if (raw > 1) raw - 1 else 0`
    let start = zero_based(raw);
    let mut s = r.lock();
    if mt == MT_NONE {
        s.matched = false;
        s.captures.clear();
        if !s.too_long(inp) {
            s.set_input(inp);
        }
        return 0;
    }
    if s.too_long(inp) {
        s.matched = false;
        return 0;
    }
    if start > inp.len() {
        s.matched = false;
        s.captures.clear();
        return 0;
    }
    s.set_input(inp);
    s.captures.clear();
    let opts = match mt {
        MT_ENTIRE | MT_ENTIRE_PARTIAL => ffi::ANCHORED | ffi::ENDANCHORED,
        MT_FIRST_PARTIAL => ffi::PARTIAL_SOFT,
        _ => {
            s.matched = false;
            return 0;
        }
    };
    let mut rc = s.run(inp, start, opts);
    if rc < 0 && mt == MT_ENTIRE_PARTIAL {
        // pcre2 refuses PARTIAL with ENDANCHORED, so a second pass asks whether the subject is on its way
        rc = s.run(inp, start, ffi::ANCHORED | ffi::PARTIAL_HARD);
        if rc >= 0 {
            s.matched = false;
            return 0;
        }
    }
    if rc == ffi::ERROR_PARTIAL {
        s.matched = false;
        let (a, b) = s.pair(0);
        s.push(a, b);
        return 2;
    }
    if rc < 0 {
        s.matched = false;
        return 0;
    }
    s.matched = true;
    s.record(rc);
    1
}

/// Every match replaced, with $n, ${n}, \n (n a digit 1-9) and $$ in the replacement.
pub fn replace(r: Option<&Regex>, inp: &[u8], repl: &[u8]) -> Vec<u8> {
    let Some(r) = r else { return Vec::new() };
    if inp.is_empty() {
        return Vec::new();
    }
    let mut s = r.lock();
    if s.too_long(inp) {
        return Vec::new();
    }
    let mut res: Vec<u8> = Vec::new();
    let mut pos = 0;
    let mut opts = 0;
    while pos <= inp.len() {
        let rc = s.run(inp, pos, opts);
        opts = ffi::NO_UTF_CHECK;
        if rc < 0 {
            res.extend_from_slice(&inp[pos..]);
            break;
        }
        let (ms, me) = s.pair(0);
        res.extend_from_slice(&inp[pos..ms]);
        expand(&mut res, repl, inp, &s, usize::try_from(rc).unwrap_or(0));
        if me == ms {
            if pos >= inp.len() {
                break;
            }
            let next = next_char_pos(inp, pos);
            res.extend_from_slice(&inp[pos..next.min(inp.len())]);
            pos = next;
        } else {
            pos = me;
        }
    }
    res
}

fn group_into(res: &mut Vec<u8>, text: &[u8], s: &State, num: usize, pairs: usize) {
    if num < pairs {
        let (a, b) = s.pair(num);
        if a != ffi::UNSET && b != ffi::UNSET && a <= b && b <= text.len() {
            res.extend_from_slice(&text[a..b]);
        }
    }
}

fn expand(res: &mut Vec<u8>, repl: &[u8], text: &[u8], s: &State, pairs: usize) {
    let mut i = 0;
    while i < repl.len() {
        if repl[i] == b'$' && i + 1 < repl.len() {
            if repl[i + 1] == b'$' {
                res.push(b'$');
                i += 2;
                continue;
            }
            if repl[i + 1].is_ascii_digit() {
                let mut num: usize = 0;
                let mut j = i + 1;
                while j < repl.len() && repl[j].is_ascii_digit() {
                    num = num * 10 + usize::from(repl[j] - b'0');
                    j += 1;
                }
                group_into(res, text, s, num, pairs);
                i = j;
                continue;
            }
            if repl[i + 1] == b'{' {
                if let Some(close) = repl[i + 2..].iter().position(|&c| c == b'}') {
                    let name = &repl[i + 2..i + 2 + close];
                    if !name.is_empty() && name.iter().all(u8::is_ascii_digit) {
                        let mut num: usize = 0;
                        for &c in name {
                            num = num * 10 + usize::from(c - b'0');
                        }
                        group_into(res, text, s, num, pairs);
                    }
                    i = i + 2 + close + 1;
                    continue;
                }
            }
        }
        if repl[i] == b'\\' && i + 1 < repl.len() && (b'1'..=b'9').contains(&repl[i + 1]) {
            group_into(res, text, s, usize::from(repl[i + 1] - b'0'), pairs);
            i += 2;
            continue;
        }
        res.push(repl[i]);
        i += 1;
    }
}

pub fn escape(inp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(inp.len());
    for &c in inp {
        if REGEX_META.contains(&c) {
            out.push(b'\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // an empty subject is matched over a real buffer (stzlib-rust batch 7: the dangling pointer of an empty slice
    // stopped the host in pcre2)
    #[test]
    fn empty_subject() {
        let caret = new(b"^$", 0);
        assert_eq!(match_at(caret.as_ref(), b"", 1), 1);
        assert_eq!(has_match(caret.as_ref()), 1);
        assert_eq!(match_all(caret.as_ref(), b""), 1);
        let star = new(b"a*", 0);
        assert_eq!(match_at(star.as_ref(), b"", 1), 1);
        assert_eq!(capture_start(star.as_ref(), 1), 1);
        assert_eq!(capture_end(star.as_ref(), 1), 1);
        assert_eq!(capture_text(star.as_ref(), 1), Vec::<u8>::new());
        assert_eq!(match_all(star.as_ref(), b""), 1);
        assert_eq!(capture_count(star.as_ref()), 1);
        assert_eq!(match_typed(star.as_ref(), b"", 1, 0), 1);
        let a = new(b"a", 0);
        assert_eq!(match_all(a.as_ref(), b""), 0);
        assert_eq!(replace(star.as_ref(), b"", b"x"), Vec::<u8>::new());
    }
}
