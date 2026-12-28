//! Part G of STRING-SPLIT-01: the regex functions of the string group, ported from `engine/src/string/regex.zig` and
//! their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, together with what they call in `engine/src/regex.zig`
//! (stz_regex_new, stz_regex_match, stz_regex_match_all, the capture accessors and stz_regex_replace), ported here over
//! the pcre2 10.47 that build_c.rs compiles into this library. A function named str_* is one a list native of
//! native.rs calls: it answers what the Zig function of that name answers.
//!
//! Every call compiles its pattern (UTF and UCP always on), runs it and frees it, as the Zig does. Offsets inside are
//! bytes; `string_regex_find_first` and `string_regex_find_all` answer CODEPOINT positions counted from 1. A pattern
//! is at most 8,192 bytes and a subject at most 64 MiB (67,108,864 bytes); past either nothing matches. Flags: 1
//! caseless, 2 dot matches all, 4 multiline, 8 extended, 16 ungreedy; other bits are ignored.
//!
//! Kept as the Zig computes them, each in part G's report: after an EMPTY match the next search starts one character
//! after where the last search STARTED (not where the match was), so an empty match found ahead of the search point
//! is found and counted again from each start before it; the k-th match's whole capture is read at k times
//! (captures / matches), which is the k-th match only when every match sets the same number of groups; and
//! `string_regex_replace_all` answers the original text when every match is replaced by nothing (an empty result is
//! read as "no result").
//!
//! Differences from the Zig, each in part G's report:
//! * `string_regex_split_get` reads every match: the Zig keeps the first 512 in fixed arrays and stops the host for a
//!   part past the 512th separator;
//! * a group number in a replacement too large for a usize names no group and adds nothing: the Zig's digit
//!   arithmetic overflows and stops the host.

use crate::core::{self, StrError, StzFindResult, StzStrListResult, StzString, byte_offset_to_codepoint_index, str_from, to_external};
use std::ffi::c_int;
use std::ptr::null_mut;

/// The part of pcre2's C interface these functions use, declared by hand from the vendored `pcre2.h` (10.47) with
/// PCRE2_CODE_UNIT_WIDTH 8 (the `_8` names the static library defines); the reference is engine/rust/regex/src/ffi.rs.
mod pcre2 {
    use std::ffi::{c_int, c_void};

    #[repr(C)]
    pub struct Code {
        _opaque: [u8; 0],
    }
    #[repr(C)]
    pub struct MatchData {
        _opaque: [u8; 0],
    }
    #[repr(C)]
    pub struct MatchContext {
        _opaque: [u8; 0],
    }

    // compile options (pcre2.h lines 119-135)
    pub const CASELESS: u32 = 0x0000_0008;
    pub const DOTALL: u32 = 0x0000_0020;
    pub const EXTENDED: u32 = 0x0000_0080;
    pub const MULTILINE: u32 = 0x0000_0400;
    pub const UCP: u32 = 0x0002_0000;
    pub const UNGREEDY: u32 = 0x0004_0000;
    pub const UTF: u32 = 0x0008_0000;
    // match option (pcre2.h line 104)
    pub const NO_UTF_CHECK: u32 = 0x4000_0000;
    // an ovector entry of a group that did not take part (pcre2.h: PCRE2_UNSET, ~(PCRE2_SIZE)0)
    pub const UNSET: usize = usize::MAX;

    unsafe extern "C" {
        pub fn pcre2_compile_8(
            pattern: *const u8,
            length: usize,
            options: u32,
            errorcode: *mut c_int,
            erroroffset: *mut usize,
            ccontext: *mut c_void,
        ) -> *mut Code;
        pub fn pcre2_code_free_8(code: *mut Code);
        pub fn pcre2_match_data_create_from_pattern_8(code: *const Code, gcontext: *mut c_void) -> *mut MatchData;
        pub fn pcre2_match_data_free_8(md: *mut MatchData);
        pub fn pcre2_match_8(
            code: *const Code,
            subject: *const u8,
            length: usize,
            startoffset: usize,
            options: u32,
            md: *mut MatchData,
            mcontext: *mut MatchContext,
        ) -> c_int;
        pub fn pcre2_get_ovector_pointer_8(md: *mut MatchData) -> *mut usize;
    }
}

const MAX_PATTERN_LEN: usize = 8192;
const MAX_INPUT_LEN: usize = 67_108_864;
const FLAG_CASE_I: u32 = 1;
const FLAG_DOT_ALL: u32 = 2;
const FLAG_MULTILINE: u32 = 4;
const FLAG_EXTENDED: u32 = 8;
const FLAG_UNGREEDY: u32 = 16;

/// One recorded capture: byte offsets from 0, -1 for a group that did not take part.
#[derive(Clone, Copy)]
struct Cap {
    start: i64,
    end: i64,
}

/// regex.zig's Regex, as far as these functions use it: the compiled pattern, its match data, and the captures of
/// the last match (or of every match, after `match_all`).
struct Rx {
    code: *mut pcre2::Code,
    md: *mut pcre2::MatchData,
    captures: Vec<Cap>,
}

impl Drop for Rx {
    fn drop(&mut self) {
        // SAFETY: code and md were made for this Rx by pcre2 and are freed once, here.
        unsafe {
            pcre2::pcre2_match_data_free_8(self.md);
            pcre2::pcre2_code_free_8(self.code);
        }
    }
}

/// The one byte an empty subject points at. An empty Vec's pointer is a dangling placeholder (the address 1 for bytes);
/// pcre2 steps back from the subject pointer, the address wraps, and the C build's pointer-overflow trap stops the
/// host -- so every subject pcre2 is handed is a real buffer, its length unchanged (0).
static EMPTY_SUBJECT: [u8; 1] = [0];

/// The pointer pcre2 is given for a subject: the subject's own, or EMPTY_SUBJECT's when it is empty.
fn subject_ptr(inp: &[u8]) -> *const u8 {
    if inp.is_empty() { EMPTY_SUBJECT.as_ptr() } else { inp.as_ptr() }
}

fn options(flags: u32) -> u32 {
    let mut o = pcre2::UTF | pcre2::UCP;
    if flags & FLAG_CASE_I != 0 {
        o |= pcre2::CASELESS;
    }
    if flags & FLAG_DOT_ALL != 0 {
        o |= pcre2::DOTALL;
    }
    if flags & FLAG_MULTILINE != 0 {
        o |= pcre2::MULTILINE;
    }
    if flags & FLAG_EXTENDED != 0 {
        o |= pcre2::EXTENDED;
    }
    if flags & FLAG_UNGREEDY != 0 {
        o |= pcre2::UNGREEDY;
    }
    o
}

/// nextCharPos: the byte after the character that starts at pos (its lead byte's announced length, or one byte).
fn next_char_pos(inp: &[u8], pos: usize) -> usize {
    let Some(&b) = inp.get(pos) else { return pos + 1 };
    pos + core::utf8_seq_len(b).unwrap_or(1)
}

impl Rx {
    /// stz_regex_new: None for an empty pattern, one past 8,192 bytes, or one pcre2 does not compile.
    fn new(pat: &[u8], flags: u32) -> Option<Rx> {
        if pat.is_empty() || pat.len() > MAX_PATTERN_LEN {
            return None;
        }
        let mut err: c_int = 0;
        let mut off: usize = 0;
        // SAFETY: pcre2 reads pat.len() bytes of pat and writes the two error outputs, both alive for the call.
        let code = unsafe { pcre2::pcre2_compile_8(pat.as_ptr(), pat.len(), options(flags), &mut err, &mut off, null_mut()) };
        if code.is_null() {
            return None;
        }
        // SAFETY: code is the pattern compiled just above.
        let md = unsafe { pcre2::pcre2_match_data_create_from_pattern_8(code, null_mut()) };
        if md.is_null() {
            // SAFETY: code is ours and is not used again.
            unsafe { pcre2::pcre2_code_free_8(code) };
            return None;
        }
        Some(Rx { code, md, captures: Vec::new() })
    }

    fn run(&self, inp: &[u8], start: usize, opts: u32) -> c_int {
        let subject = subject_ptr(inp);
        // SAFETY: code and md are this Rx's; subject points at inp.len() readable bytes (a real buffer even for an
        // empty subject), lent for the call.
        unsafe { pcre2::pcre2_match_8(self.code, subject, inp.len(), start, opts, self.md, null_mut()) }
    }

    /// Pair i of the last match's ovector.
    fn pair(&self, i: usize) -> (usize, usize) {
        // SAFETY: the ovector belongs to md, sized from the pattern, and every caller asks for a pair below the count
        // pcre2_match answered.
        unsafe {
            let ov = pcre2::pcre2_get_ovector_pointer_8(self.md);
            (*ov.add(2 * i), *ov.add(2 * i + 1))
        }
    }

    /// The rc pairs of the last match, appended to the captures.
    fn record(&mut self, rc: c_int) {
        let pairs = usize::try_from(rc).unwrap_or(0);
        for i in 0..pairs {
            let (s, e) = self.pair(i);
            let cap = if s == pcre2::UNSET {
                Cap { start: -1, end: -1 }
            } else {
                Cap { start: i64::try_from(s).unwrap_or(-1), end: i64::try_from(e).unwrap_or(-1) }
            };
            self.captures.push(cap);
        }
    }

    /// stz_regex_match: one match from byte `start`; its captures recorded.
    fn match_at(&mut self, inp: &[u8], start: usize) -> bool {
        if inp.len() > MAX_INPUT_LEN {
            return false;
        }
        self.captures.clear();
        let rc = self.run(inp, start, 0);
        if rc < 0 {
            return false;
        }
        self.record(rc);
        true
    }

    /// stz_regex_match_all: every match, each one's captures recorded in turn; the number of matches.
    fn match_all(&mut self, inp: &[u8]) -> usize {
        if inp.len() > MAX_INPUT_LEN {
            return 0;
        }
        self.captures.clear();
        let mut pos: usize = 0;
        let mut n: usize = 0;
        // the subject is checked as UTF-8 on the first search only
        let mut opts: u32 = 0;
        while pos <= inp.len() {
            let rc = self.run(inp, pos, opts);
            if rc < 0 {
                break;
            }
            self.record(rc);
            n += 1;
            let (ms, me) = self.pair(0);
            if me == ms {
                // an empty match: one character on from where this search started
                if pos >= inp.len() {
                    break;
                }
                pos = next_char_pos(inp, pos);
            } else {
                pos = me;
            }
            opts = pcre2::NO_UTF_CHECK;
        }
        n
    }

    /// stz_regex_capture_start: capture idx (from 1) as a byte offset counted from 1; -1 when there is none.
    fn capture_start(&self, idx: usize) -> i64 {
        match idx.checked_sub(1).and_then(|i| self.captures.get(i)) {
            Some(c) if c.start >= 0 => c.start + 1,
            Some(c) => c.start,
            None => -1,
        }
    }

    /// stz_regex_capture_end: one past the capture's last byte, counted from 1; -1 when there is none.
    fn capture_end(&self, idx: usize) -> i64 {
        match idx.checked_sub(1).and_then(|i| self.captures.get(i)) {
            Some(c) if c.end >= 0 => c.end + 1,
            Some(c) => c.end,
            None => -1,
        }
    }

    /// The captures recorded per match, as the Zig reckons it: all of them over the number of matches.
    fn groups_per_match(&self, n: usize) -> usize {
        let cap_count = self.captures.len();
        if n > 0 && cap_count > 0 { cap_count / n } else { 1 }
    }

    /// stz_regex_replace: every match replaced (with $n, ${n}, \n for a digit 1-9, and $$); None for an empty or
    /// over-long subject.
    fn replace(&mut self, inp: &[u8], repl: &[u8]) -> Option<Vec<u8>> {
        if inp.is_empty() || inp.len() > MAX_INPUT_LEN {
            return None;
        }
        let mut res: Vec<u8> = Vec::new();
        let mut pos: usize = 0;
        let mut opts: u32 = 0;
        while pos <= inp.len() {
            let rc = self.run(inp, pos, opts);
            opts = pcre2::NO_UTF_CHECK;
            if rc < 0 {
                core::grow(&mut res, inp.len() - pos);
                res.extend_from_slice(&inp[pos..]);
                break;
            }
            let (ms, me) = self.pair(0);
            core::grow(&mut res, ms.saturating_sub(pos));
            res.extend_from_slice(&inp[pos..ms]);
            self.expand(&mut res, repl, inp, usize::try_from(rc).unwrap_or(0));
            if me == ms {
                if pos >= inp.len() {
                    break;
                }
                let next = next_char_pos(inp, pos);
                core::grow(&mut res, next.min(inp.len()) - pos);
                res.extend_from_slice(&inp[pos..next.min(inp.len())]);
                pos = next;
            } else {
                pos = me;
            }
        }
        Some(res)
    }

    /// Group `num` of the last match, appended when it took part.
    fn group_into(&self, res: &mut Vec<u8>, text: &[u8], num: usize, pairs: usize) {
        if num < pairs {
            let (s, e) = self.pair(num);
            if s != pcre2::UNSET && e != pcre2::UNSET && s <= e && e <= text.len() {
                core::grow(res, e - s);
                res.extend_from_slice(&text[s..e]);
            }
        }
    }

    /// expandReplacement: the replacement with its group references filled in.
    fn expand(&self, res: &mut Vec<u8>, repl: &[u8], text: &[u8], pairs: usize) {
        // the replacement's own bytes; a group makes its own room, and may use some of this, so each byte asks again
        let mut i: usize = 0;
        while i < repl.len() {
            if res.len() == res.capacity() {
                core::grow(res, repl.len() - i);
            }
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
                        num = num.saturating_mul(10).saturating_add(usize::from(repl[j] - b'0'));
                        j += 1;
                    }
                    self.group_into(res, text, num, pairs);
                    i = j;
                    continue;
                }
                if repl[i + 1] == b'{' {
                    if let Some(close) = repl[i + 2..].iter().position(|&c| c == b'}') {
                        let name = &repl[i + 2..i + 2 + close];
                        if !name.is_empty() && name.iter().all(u8::is_ascii_digit) {
                            let num = name.iter().fold(0usize, |acc, &c| acc.saturating_mul(10).saturating_add(usize::from(c - b'0')));
                            self.group_into(res, text, num, pairs);
                        }
                        i = i + 2 + close + 1;
                        continue;
                    }
                }
            }
            if repl[i] == b'\\' && i + 1 < repl.len() && (b'1'..=b'9').contains(&repl[i + 1]) {
                self.group_into(res, text, usize::from(repl[i + 1] - b'0'), pairs);
                i += 2;
                continue;
            }
            res.push(repl[i]);
            i += 1;
        }
    }
}

/// A count of the Zig's c_int, from a usize.
fn count_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The 1-based codepoint position of a capture that starts at 1-based byte `byte_start` of `text`.
fn cp_position(text: &[u8], byte_start: i64) -> Option<i64> {
    let off = usize::try_from(byte_start.checked_sub(1)?).ok()?;
    Some(to_external(byte_offset_to_codepoint_index(text, off)))
}

/// `cp_position` for many captures of one text, each asked after the one before it: the count goes on from where it
/// stopped. Counted from the start each time, the search of a text with many matches took a time that grew with the square
/// of the text (SECURITY-TEXTCOST-01).
struct CpCursor<'t> {
    text: &'t [u8],
    byte: usize,
    count: usize,
}

impl<'t> CpCursor<'t> {
    fn new(text: &'t [u8]) -> CpCursor<'t> {
        CpCursor { text, byte: 0, count: 0 }
    }

    fn position(&mut self, byte_start: i64) -> Option<i64> {
        let off = usize::try_from(byte_start.checked_sub(1)?).ok()?;
        // a match may begin before the one found first (\K in a lookbehind): counted from the start again
        if off < self.byte {
            (self.byte, self.count) = (0, 0);
        }
        while self.byte < self.text.len() && self.byte < off {
            self.byte += core::utf8_seq_len(self.text[self.byte]).unwrap_or(1);
            self.count += 1;
        }
        Some(to_external(self.count))
    }
}

/// The whole-match texts of every match (empty matches left out), each read at the Zig's capture stride.
fn extract_all(h: Option<&StzString>, pat: &[u8], flags: u32) -> Option<StzStrListResult> {
    let mut r = StzStrListResult::new();
    let Some(s) = h else { return Some(r) };
    let Some(mut rx) = Rx::new(pat, flags) else { return Some(r) };
    let text = s.slice();
    let n = rx.match_all(&text);
    if n == 0 {
        return Some(r);
    }
    let gpm = rx.groups_per_match(n);
    for i in 0..n {
        let cap_idx = i * gpm + 1;
        let bstart = rx.capture_start(cap_idx);
        let bend = rx.capture_end(cap_idx);
        if bstart >= 1 && bend > bstart {
            let (Ok(a), Ok(b)) = (usize::try_from(bstart - 1), usize::try_from(bend - 1)) else { continue };
            let b = b.min(text.len());
            if b > a {
                r.push(&text[a..b]);
            }
        }
    }
    Some(r)
}

/// stzenginestringregexextractall (ring_StringRegexExtractAll): the text of every non-empty match; an empty list for
/// no string or a pattern that does not compile.
pub fn string_regex_extract_all(h: Option<&StzString>, pat: &[u8], flags: u32) -> Option<StzStrListResult> {
    extract_all(h, pat, flags)
}

/// `str_regex_extract_all`, which the list native stzenginestringregexextractalllist calls.
pub fn str_regex_extract_all(h: Option<&StzString>, pat: &[u8], flags: u32) -> Option<StzStrListResult> {
    extract_all(h, pat, flags)
}

/// stzenginestringregexismatch (ring_StringRegexIsMatch): 1 when the pattern matches somewhere, else 0.
pub fn string_regex_is_match(h: Option<&StzString>, pat: &[u8], flags: u32) -> i32 {
    let Some(s) = h else { return 0 };
    let Some(mut rx) = Rx::new(pat, flags) else { return 0 };
    i32::from(rx.match_at(&s.slice(), 0))
}

/// stzenginestringregexcount (ring_StringRegexCount): the number of matches, one after another.
pub fn string_regex_count(h: Option<&StzString>, pat: &[u8], flags: u32) -> i32 {
    let Some(s) = h else { return 0 };
    let Some(mut rx) = Rx::new(pat, flags) else { return 0 };
    count_i32(rx.match_all(&s.slice()))
}

/// stzenginestringregexfindfirst (ring_StringRegexFindFirst): the codepoint position (from 1) where the first match
/// starts; 0 for none.
pub fn string_regex_find_first(h: Option<&StzString>, pat: &[u8], flags: u32) -> i64 {
    let Some(s) = h else { return 0 };
    let Some(mut rx) = Rx::new(pat, flags) else { return 0 };
    let text = s.slice();
    if !rx.match_at(&text, 0) {
        return 0;
    }
    let byte_start = rx.capture_start(1);
    if byte_start < 1 {
        return 0;
    }
    cp_position(&text, byte_start).unwrap_or(0)
}

/// stzenginestringregexfindall (ring_StringRegexFindAll): the codepoint position (from 1) where each match starts; an
/// empty result for no string or a pattern that does not compile.
pub fn string_regex_find_all(h: Option<&StzString>, pat: &[u8], flags: u32) -> Option<StzFindResult> {
    let mut r = StzFindResult::new();
    let Some(s) = h else { return Some(r) };
    let Some(mut rx) = Rx::new(pat, flags) else { return Some(r) };
    let text = s.slice();
    let n = rx.match_all(&text);
    if n == 0 {
        return Some(r);
    }
    let gpm = rx.groups_per_match(n);
    let mut at = CpCursor::new(&text);
    for i in 0..n {
        let byte_start = rx.capture_start(i * gpm + 1);
        if byte_start >= 1 {
            if let Some(p) = at.position(byte_start) {
                r.positions.push(p);
            }
        }
    }
    Some(r)
}

/// stzenginestringregexreplaceall (ring_StringRegexReplaceAll): a new string with every match replaced; the text as it
/// is when nothing is left or nothing could be made; the null handle for no string or a pattern that does not compile.
pub fn string_regex_replace_all(h: Option<&StzString>, pat: &[u8], repl: &[u8], flags: u32) -> Option<StzString> {
    let s = h?;
    let mut rx = Rx::new(pat, flags)?;
    let text = s.slice();
    match rx.replace(&text, repl) {
        Some(out) if !out.is_empty() => str_from(&out),
        _ => str_from(&text),
    }
}

/// stzenginestringregexsplitcount (ring_StringRegexSplitCount): the matches plus one; 1 for an empty text or a pattern
/// that does not compile; 0 for no string.
pub fn string_regex_split_count(h: Option<&StzString>, pat: &[u8], flags: u32) -> i32 {
    let Some(s) = h else { return 0 };
    let Some(mut rx) = Rx::new(pat, flags) else { return 1 };
    let text = s.slice();
    if text.is_empty() {
        return 1;
    }
    count_i32(rx.match_all(&text)).saturating_add(1)
}

/// The bytes of a string str_from makes of these, or the empty text when it makes none (the bridge's "").
fn text_of(bytes: &[u8]) -> Vec<u8> {
    str_from(bytes).map_or_else(Vec::new, |st| st.to_vec())
}

/// stzenginestringregexsplitget (ring_StringRegexSplitGet): part `idx` (from 1) of the text cut at every match, as
/// text; the empty text out of range (error 3 below 1 or past the last part) or for no string.
pub fn string_regex_split_get(h: Option<&StzString>, pat: &[u8], flags: u32, idx: i32) -> Vec<u8> {
    let Some(s) = h else { return Vec::new() };
    if idx < 1 {
        core::set_error(StrError::IndexOutOfBounds);
        return Vec::new();
    }
    let Ok(idx) = usize::try_from(idx - 1) else { return Vec::new() };
    let text = s.slice();
    let Some(mut rx) = Rx::new(pat, flags) else {
        return if idx == 0 { text_of(&text) } else { Vec::new() };
    };
    if text.is_empty() {
        return if idx == 0 { text_of(b"") } else { Vec::new() };
    }
    let n = rx.match_all(&text);
    if idx > n {
        core::set_error(StrError::IndexOutOfBounds);
        return Vec::new();
    }
    let gpm = rx.groups_per_match(n);
    // every match's start and end (the Zig keeps the first 512 only)
    let mut starts: Vec<usize> = Vec::with_capacity(n);
    let mut ends: Vec<usize> = Vec::with_capacity(n);
    for mi in 0..n {
        let cap_idx = mi * gpm + 1;
        let ms = rx.capture_start(cap_idx);
        let me = rx.capture_end(cap_idx);
        starts.push(if ms >= 1 { usize::try_from(ms - 1).unwrap_or(0) } else { 0 });
        ends.push(if me >= 1 { usize::try_from(me - 1).unwrap_or(0) } else { 0 });
    }
    let part_start = if idx == 0 { 0 } else { ends[idx - 1] };
    let part_end = if idx < n { starts[idx] } else { text.len() };
    if part_start > text.len() {
        return text_of(b"");
    }
    let actual_end = part_end.min(text.len());
    if part_start > actual_end {
        return text_of(b"");
    }
    text_of(&text[part_start..actual_end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_counted_on_is_the_position_counted_from_the_start() {
        // whole characters of one to four bytes, a byte that leads nothing, and one that announces more than is left
        let texts: [&[u8]; 4] = [b"abc, abc", "\u{e9}, \u{645}\u{631} a\u{1f600}b".as_bytes(), b"a\x80\xffb\xc3", b""];
        for text in texts {
            let last = i64::try_from(text.len()).unwrap() + 2;
            for a in 0..=last {
                for b in 0..=last {
                    let mut at = CpCursor::new(text);
                    // rising, equal and falling pairs, on one cursor
                    assert_eq!(at.position(a), cp_position(text, a), "{text:?} at {a}");
                    assert_eq!(at.position(b), cp_position(text, b), "{text:?} at {b} after {a}");
                }
            }
        }
    }

    // an empty subject is matched over a real buffer (the dangling pointer of an empty Vec stopped the host in pcre2)
    #[test]
    fn empty_subject() {
        let empty = StzString::new();
        let h = Some(&empty);
        assert_eq!(string_regex_is_match(h, b"^$", 0), 1);
        assert_eq!(string_regex_is_match(h, b"a*", 0), 1);
        assert_eq!(string_regex_count(h, b"a*", 0), 1);
        assert_eq!(string_regex_count(h, b"a", 0), 0);
        assert_eq!(string_regex_find_first(h, b"a*", 0), 1);
        assert_eq!(string_regex_find_all(h, b"a*", 0).map(|r| r.positions), Some(vec![1]));
        assert_eq!(string_regex_extract_all(h, b"a*", 0).map(|r| r.items.len()), Some(0));
        assert_eq!(string_regex_split_count(h, b"a*", 0), 1);
        assert_eq!(string_regex_replace_all(h, b"a*", b"x", 0).map(|s| s.to_vec()), Some(Vec::new()));
    }
}
