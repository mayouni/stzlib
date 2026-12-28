//! Part A of STRING-SPLIT-01: the core of the string group -- the string handle type, the result-handle types, the
//! error state, the lifecycle, and the helpers every other module of the group uses.
//!
//! Ported from `engine/src/string/core.zig` and the lifecycle and result-handle bridges of `ring_bridge_string.zig`
//! at stzlib 9f08c4dec, function for function. The Zig file-level `var last_error` is one atomic here.
//!
//! # For the helpers of parts B to H
//!
//! * A string is a [`StzString`]: its bytes behind a `RefCell` (a handle is lent as `&StzString`, and a mutation goes
//!   through [`StzString::edit`] or [`StzString::set`], which drop the caches as Zig's `invalidateCache` does). Read
//!   the bytes with [`StzString::slice`]; do not hold that borrow across an edit of the same string -- a function given
//!   two handles may be given the same one twice, so copy one side first where Zig mutates one while reading the other.
//! * A Zig function answering a new string returns `Option<StzString>`: `Some` for a string (Zig's handle), `None` for
//!   Zig's null. Build it with [`StzString::from_vec`], or with [`str_from`] where Zig calls `str_from` (it validates
//!   UTF-8 and sets the error state). Zig's `str_free` of a temporary is a drop.
//! * Positions cross 1-based ([`INDEX_BASE`], [`to_internal`], [`to_external`]); say in each guard whether a position
//!   counts bytes or codepoints, as the Zig function does.
//! * [`not_ported`] is what a skeleton body calls.
//!
//! Differences from the Zig column, in part A's report: `format_usize` answers any number whole (Zig's 12-byte buffer
//! stops the host past 12 digits); the codepoint walks are written without SIMD but count as the x86-64-v2 build
//! does (16-byte blocks for the cached walk).

use crate::{ascii, unicode};
use std::cell::{Cell, Ref, RefCell};
use std::sync::atomic::{AtomicI32, Ordering};

/// What a skeleton body answers until its part ports it: a panic, which stz_seam refuses naming the native.
pub fn not_ported() -> ! {
    panic!("not ported yet")
}

// ---- error reporting ---------------------------------------------------------------------------------------------------

/// core.zig's StrError, by its numbers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StrError {
    None = 0,
    OutOfMemory = 1,
    InvalidUtf8 = 2,
    IndexOutOfBounds = 3,
    NullHandle = 4,
    InvalidArgument = 5,
}

static LAST_ERROR: AtomicI32 = AtomicI32::new(0);

pub fn set_error(err: StrError) {
    // a fieldless enum's discriminant, which is what Zig's @intFromEnum answers
    LAST_ERROR.store(err as i32, Ordering::Relaxed);
}

pub fn str_last_error() -> i32 {
    LAST_ERROR.load(Ordering::Relaxed)
}

pub fn str_clear_error() {
    LAST_ERROR.store(0, Ordering::Relaxed);
}

// ---- indexing ----------------------------------------------------------------------------------------------------------

/// The host counts from 1: positions cross the seam 1-based and are 0-based inside.
pub const INDEX_BASE: i64 = 1;

/// A host position (1-based) as a 0-based index; 0 for anything below the base.
pub fn to_internal(pos: i64) -> usize {
    let adjusted = pos - INDEX_BASE;
    if adjusted < 0 { 0 } else { usize::try_from(adjusted).expect("a non-negative i64 is a usize here") }
}

/// A 0-based index as the host's position (1-based).
pub fn to_external(pos: usize) -> i64 {
    i64::try_from(pos).expect("an index past the largest i64") + INDEX_BASE
}

// ---- the string --------------------------------------------------------------------------------------------------------

/// core.zig's StzString: the bytes (UTF-8 when made by `str_from`; a byte-level insert can split a codepoint, as in
/// Zig) and the caches Zig keeps on the handle.
pub struct StzString {
    data: RefCell<Vec<u8>>,
    cached_cp_count: Cell<Option<usize>>,
    cached_is_ascii: Cell<Option<bool>>,
    cached_cp_pos: Cell<usize>,
    cached_byte_pos: Cell<usize>,
}

impl Default for StzString {
    fn default() -> Self {
        StzString::new()
    }
}

impl StzString {
    /// An empty string (Zig's `StzString.init()`).
    pub fn new() -> StzString {
        StzString::from_vec(Vec::new())
    }

    /// A string holding these bytes, unchecked (Zig's `str_new()` then `data.appendSlice`).
    pub fn from_vec(v: Vec<u8>) -> StzString {
        StzString {
            data: RefCell::new(v),
            cached_cp_count: Cell::new(None),
            cached_is_ascii: Cell::new(None),
            cached_cp_pos: Cell::new(0),
            cached_byte_pos: Cell::new(0),
        }
    }

    /// The bytes (Zig's `slice()`), borrowed until the guard is dropped.
    pub fn slice(&self) -> Ref<'_, Vec<u8>> {
        self.data.borrow()
    }

    /// A copy of the bytes.
    pub fn to_vec(&self) -> Vec<u8> {
        copied(&self.data.borrow())
    }

    /// The length in bytes.
    pub fn size(&self) -> usize {
        self.data.borrow().len()
    }

    /// Changes the bytes in place, then drops the caches (Zig mutates `data` then calls `invalidateCache`).
    pub fn edit<R>(&self, f: impl FnOnce(&mut Vec<u8>) -> R) -> R {
        let r = f(&mut self.data.borrow_mut());
        self.invalidate_cache();
        r
    }

    /// Replaces the bytes, then drops the caches.
    pub fn set(&self, v: Vec<u8>) {
        *self.data.borrow_mut() = v;
        self.invalidate_cache();
    }

    pub fn invalidate_cache(&self) {
        self.cached_cp_count.set(None);
        self.cached_is_ascii.set(None);
        self.cached_cp_pos.set(0);
        self.cached_byte_pos.set(0);
    }

    pub fn is_ascii(&self) -> bool {
        if let Some(v) = self.cached_is_ascii.get() {
            return v;
        }
        let v = is_all_ascii(&self.data.borrow());
        self.cached_is_ascii.set(Some(v));
        v
    }

    /// The number of codepoints, cached.
    pub fn cp_count(&self) -> usize {
        if let Some(c) = self.cached_cp_count.get() {
            return c;
        }
        let c = utf8_codepoint_count(&self.data.borrow());
        self.cached_cp_count.set(Some(c));
        c
    }

    /// A 0-based codepoint index as a byte offset (the offset just past the last codepoint for the count itself);
    /// None past the end. Walks from the last answer when asked forward, as Zig's `cpToByteCached` does: whole
    /// 16-byte blocks by their lead bytes (x86-64-v2's vector width), then codepoint by codepoint.
    pub fn cp_to_byte_cached(&self, cp_index: usize) -> Option<usize> {
        if self.is_ascii() {
            let len = self.size();
            return if cp_index <= len { Some(cp_index) } else { None };
        }
        let src = self.data.borrow();
        if src.is_empty() {
            return if cp_index == 0 { Some(0) } else { None };
        }
        let mut pos: usize = 0;
        let mut cp: usize = 0;
        if cp_index >= self.cached_cp_pos.get() {
            pos = self.cached_byte_pos.get();
            cp = self.cached_cp_pos.get();
        }
        const W: usize = 16;
        while pos + W <= src.len() {
            let leads = src[pos..pos + W].iter().filter(|&&b| b & 0xC0 != 0x80).count();
            if cp + leads > cp_index {
                break;
            }
            cp += leads;
            pos += W;
        }
        while pos < src.len() && src[pos] & 0xC0 == 0x80 {
            pos += 1;
        }
        while pos < src.len() && cp < cp_index {
            pos += utf8_seq_len(src[pos]).unwrap_or(1);
            cp += 1;
        }
        if cp == cp_index {
            self.cached_cp_pos.set(cp);
            self.cached_byte_pos.set(pos);
            return Some(pos);
        }
        None
    }
}

// ---- the result handles ------------------------------------------------------------------------------------------------

/// core.zig's StzFindResult: positions, as the function that made it counts them.
#[derive(Default)]
pub struct StzFindResult {
    pub positions: Vec<i64>,
}

impl StzFindResult {
    pub fn new() -> StzFindResult {
        StzFindResult::default()
    }
}

/// core.zig's StzStrListResult: a list of strings computed once and read by index.
#[derive(Default)]
pub struct StzStrListResult {
    pub items: Vec<Vec<u8>>,
}

impl StzStrListResult {
    pub fn new() -> StzStrListResult {
        StzStrListResult::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.items.push(bytes.to_vec());
    }
}

/// textstats.zig's StzWordFreqResult: words (each the first spelling seen) and their counts, in the same order.
#[derive(Default)]
pub struct StzWordFreqResult {
    pub words: Vec<Vec<u8>>,
    pub counts: Vec<i64>,
}

impl StzWordFreqResult {
    pub fn new() -> StzWordFreqResult {
        StzWordFreqResult::default()
    }
}

// ---- lifecycle and mutation (Zig's str_*) ------------------------------------------------------------------------------

pub fn str_new() -> Option<StzString> {
    Some(StzString::new())
}

/// An empty text with room for `bytes` bytes. When there is no memory for them the call is refused (the seam turns this
/// panic into Haro's error), where a plain allocation would end the program (SECURITY-HUGEASK-01). The Zig answers null
/// there, which a program reads as the empty text.
pub fn room(bytes: Option<usize>) -> Vec<u8> {
    stz_seam::room(bytes).unwrap_or_else(|why| panic!("{why}"))
}

/// Makes room for `more` bytes at the end of `out`, or refuses the call as `room` does.
pub fn grow(out: &mut Vec<u8>, more: usize) {
    if out.try_reserve(more).is_err() {
        panic!("the answer would be more than {} bytes, and there is no memory for it", out.len());
    }
}

/// `unit` written `times` times at the end of `out`, which has the room.
pub fn write_repeated(out: &mut Vec<u8>, unit: &[u8], times: usize) {
    let start = out.len();
    let total = unit.len() * times;
    if total == 0 {
        return;
    }
    out.extend_from_slice(unit);
    // what is written is copied again, doubling, so that a short unit costs no more than a long one
    while out.len() - start < total {
        let done = out.len() - start;
        out.extend_from_within(start..start + done.min(total - done));
    }
}

/// `before` units, the text, `after` units.
pub fn padded(unit: &[u8], before: usize, text: &[u8], after: usize) -> Vec<u8> {
    let bytes = before.checked_add(after).and_then(|n| n.checked_mul(unit.len())).and_then(|n| n.checked_add(text.len()));
    let mut out = room(bytes);
    write_repeated(&mut out, unit, before);
    out.extend_from_slice(text);
    write_repeated(&mut out, unit, after);
    out
}

/// A copy of these bytes, refused when there is no memory for it.
pub fn copied(bytes: &[u8]) -> Vec<u8> {
    let mut out = room(Some(bytes.len()));
    out.extend_from_slice(bytes);
    out
}

/// A string of these bytes; None, with the error invalid_utf8, when they are not UTF-8.
pub fn str_from(utf8: &[u8]) -> Option<StzString> {
    set_error(StrError::None);
    if std::str::from_utf8(utf8).is_err() {
        set_error(StrError::InvalidUtf8);
        return None;
    }
    Some(StzString::from_vec(copied(utf8)))
}

/// The bytes; the empty text for no string (the bridge answers "" for a null or empty one).
pub fn str_data(h: Option<&StzString>) -> Vec<u8> {
    match h {
        Some(s) => s.to_vec(),
        None => Vec::new(),
    }
}

pub fn str_size(h: Option<&StzString>) -> usize {
    h.map_or(0, StzString::size)
}

pub fn str_count(h: Option<&StzString>) -> usize {
    h.map_or(0, StzString::cp_count)
}

pub fn str_append(h: Option<&StzString>, utf8: &[u8]) {
    set_error(StrError::None);
    match h {
        Some(s) => {
            if !utf8.is_empty() {
                s.edit(|d| d.extend_from_slice(utf8));
            }
        }
        None => set_error(StrError::NullHandle),
    }
}

/// Inserts at a BYTE offset counted from 0, cut to the end of the string.
pub fn str_insert(h: Option<&StzString>, byte_pos: usize, utf8: &[u8]) {
    set_error(StrError::None);
    match h {
        Some(s) => {
            if utf8.is_empty() {
                return;
            }
            s.edit(|d| {
                let pos = byte_pos.min(d.len());
                d.splice(pos..pos, utf8.iter().copied());
            });
        }
        None => set_error(StrError::NullHandle),
    }
}

// ---- helpers -----------------------------------------------------------------------------------------------------------

/// std.unicode.utf8ByteSequenceLength: the length a lead byte announces; None for a byte that leads nothing.
pub fn utf8_seq_len(b: u8) -> Option<usize> {
    match b {
        0x00..=0x7F => Some(1),
        0xC0..=0xDF => Some(2),
        0xE0..=0xEF => Some(3),
        0xF0..=0xF7 => Some(4),
        _ => None,
    }
}

/// std.unicode.utf8Decode of exactly these bytes: the codepoint, or None when they are not one valid sequence.
pub fn utf8_decode(bytes: &[u8]) -> Option<u32> {
    let s = std::str::from_utf8(bytes).ok()?;
    let mut it = s.chars();
    let c = it.next()?;
    if it.next().is_some() { None } else { Some(u32::from(c)) }
}

/// Splits a NUL-packed buffer into its segments, the last one included even when empty.
pub fn split_nul(buf: &[u8]) -> Vec<&[u8]> {
    buf.split(|&b| b == 0).collect()
}

/// The Unicode case fold of the bytes (utf8proc, NFC); None for an empty input, a text utf8proc refuses, or an empty
/// fold.
pub fn casefold_alloc(input: &[u8]) -> Option<Vec<u8>> {
    if input.is_empty() {
        return None;
    }
    let f = unicode::casefold(input)?;
    if f.is_empty() { None } else { Some(f) }
}

/// Equal once case-folded; compared as bytes when either side cannot be folded.
pub fn ci_eql_unicode(a: &[u8], b: &[u8]) -> bool {
    let Some(fa) = casefold_alloc(a) else { return a == b };
    let Some(fb) = casefold_alloc(b) else { return a == b };
    fa == fb
}

pub fn ci_match(a: &[u8], b: &[u8]) -> bool {
    ci_eql_unicode(a, b)
}

/// The codepoint of the `cp_len` bytes at `pos`, unchecked as Zig decodes it; 0 when they run past the end.
pub fn decode_codepoint(bytes: &[u8], pos: usize, cp_len: usize) -> i32 {
    if cp_len == 1 {
        return i32::from(bytes[pos]);
    }
    if cp_len == 2 && pos + 1 < bytes.len() {
        return (i32::from(bytes[pos] & 0x1F) << 6) | i32::from(bytes[pos + 1] & 0x3F);
    }
    if cp_len == 3 && pos + 2 < bytes.len() {
        return (i32::from(bytes[pos] & 0x0F) << 12) | (i32::from(bytes[pos + 1] & 0x3F) << 6) | i32::from(bytes[pos + 2] & 0x3F);
    }
    if cp_len == 4 && pos + 3 < bytes.len() {
        return (i32::from(bytes[pos] & 0x07) << 18)
            | (i32::from(bytes[pos + 1] & 0x3F) << 12)
            | (i32::from(bytes[pos + 2] & 0x3F) << 6)
            | i32::from(bytes[pos + 3] & 0x3F);
    }
    0
}

/// The number of codepoints: the bytes that are not continuation bytes (Zig's vector count; equal to the walk on
/// UTF-8).
pub fn utf8_codepoint_count(bytes: &[u8]) -> usize {
    if is_all_ascii(bytes) {
        return bytes.len();
    }
    bytes.iter().filter(|&&b| b & 0xC0 != 0x80).count()
}

/// The sequential walk Zig keeps as the reference: a lead byte's announced length, 1 for a byte that leads nothing.
pub fn utf8_codepoint_count_scalar(bytes: &[u8]) -> usize {
    let mut count = 0;
    let mut i = 0;
    while i < bytes.len() {
        i += utf8_seq_len(bytes[i]).unwrap_or(1);
        count += 1;
    }
    count
}

/// A 0-based codepoint index as a byte offset, cut to the end.
pub fn codepoint_index_to_byte_offset(bytes: &[u8], cp_index: usize) -> usize {
    if is_all_ascii(bytes) {
        return cp_index.min(bytes.len());
    }
    let mut cp_count = 0;
    let mut i = 0;
    while i < bytes.len() && cp_count < cp_index {
        i += utf8_seq_len(bytes[i]).unwrap_or(1);
        cp_count += 1;
    }
    i
}

/// A byte offset as a 0-based codepoint index, cut to the end.
pub fn byte_offset_to_codepoint_index(bytes: &[u8], byte_offset: usize) -> usize {
    if is_all_ascii(bytes) {
        return byte_offset.min(bytes.len());
    }
    let mut cp_count = 0;
    let mut i = 0;
    while i < bytes.len() && i < byte_offset {
        i += utf8_seq_len(bytes[i]).unwrap_or(1);
        cp_count += 1;
    }
    cp_count
}

pub fn is_all_ascii(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b < 128)
}

pub fn ascii_case_into(src: &[u8], dst: &mut [u8], to_upper: bool) {
    ascii::case_into(src, dst, to_upper);
}

pub fn ascii_lower(b: u8) -> u8 {
    ascii::lower(b)
}

pub fn ci_eql_ascii(a: &[u8], b_lower: &[u8]) -> bool {
    ascii::eql_ignore_case(a, b_lower)
}

/// The first byte offset at or after `start` where `needle` occurs; None for an empty needle or none.
pub fn bmh_search(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    let n = needle.len();
    let h = haystack.len();
    if n == 0 || n > h || start + n > h {
        return None;
    }
    (start..=h - n).find(|&p| &haystack[p..p + n] == needle)
}

/// As bmh_search, ASCII letters compared without case; `needle_lower` is already lower case.
pub fn bmh_search_ci_ascii(haystack: &[u8], needle_lower: &[u8], start: usize) -> Option<usize> {
    let n = needle_lower.len();
    let h = haystack.len();
    if n == 0 || n > h || start + n > h {
        return None;
    }
    (start..=h - n).find(|&p| ci_eql_ascii(&haystack[p..p + n], needle_lower))
}

/// Boyer-Moore-Horspool, Zig's scalar reference: the same first match as bmh_search.
pub fn bmh_search_scalar(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    let n = needle.len();
    let h = haystack.len();
    if n == 0 || n > h || start + n > h {
        return None;
    }
    let mut shift = [n; 256];
    for (i, &byte) in needle[..n - 1].iter().enumerate() {
        shift[usize::from(byte)] = n - 1 - i;
    }
    let mut pos = start;
    while pos + n <= h {
        if &haystack[pos..pos + n] == needle {
            return Some(pos);
        }
        pos += shift[usize::from(haystack[pos + n - 1])];
    }
    None
}

/// A number in decimal digits, whole (Zig writes into 12 bytes and stops the host past them).
pub fn format_usize(val: usize) -> Vec<u8> {
    val.to_string().into_bytes()
}

pub fn is_vowel_ascii(c: u8) -> bool {
    matches!(c, b'a' | b'e' | b'i' | b'o' | b'u' | b'A' | b'E' | b'I' | b'O' | b'U')
}

// ---- the bridges of part A (seam.decl's core:: names) ------------------------------------------------------------------

pub fn string_last_error() -> i32 {
    str_last_error()
}

pub fn string_clear_error() {
    str_clear_error();
}

pub fn string_new() -> Option<StzString> {
    str_new()
}

pub fn string_from(s: &[u8]) -> Option<StzString> {
    str_from(s)
}

/// The string is freed when the released object is dropped; a stale or null handle releases nothing.
pub fn string_free(h: Option<StzString>) {
    drop(h);
}

pub fn string_data(h: Option<&StzString>) -> Vec<u8> {
    str_data(h)
}

pub fn string_size(h: Option<&StzString>) -> usize {
    str_size(h)
}

pub fn string_count(h: Option<&StzString>) -> usize {
    str_count(h)
}

pub fn string_append(h: Option<&StzString>, s: &[u8]) {
    str_append(h, s);
}

pub fn string_insert(h: Option<&StzString>, pos: usize, s: &[u8]) {
    str_insert(h, pos, s);
}

fn count_of(n: usize) -> i32 {
    i32::try_from(n).expect("a result of more than 2^31 items")
}

/// The item at a 1-based index, when there is one.
fn nth<T>(items: &[T], index: i32) -> Option<&T> {
    if index < 1 {
        return None;
    }
    usize::try_from(index - 1).ok().and_then(|i| items.get(i))
}

pub fn word_freq_count(h: Option<&StzWordFreqResult>) -> i32 {
    h.map_or(0, |r| count_of(r.words.len()))
}

/// The word at a 1-based index, as a new string; an empty string past the ends.
pub fn word_freq_word(h: Option<&StzWordFreqResult>, idx: i32) -> Option<StzString> {
    match h.and_then(|r| nth(&r.words, idx)) {
        Some(w) => str_from(w),
        None => str_new(),
    }
}

/// The count at a 1-based index; 0 past the ends.
pub fn word_freq_num(h: Option<&StzWordFreqResult>, idx: i32) -> i64 {
    h.and_then(|r| nth(&r.counts, idx)).copied().unwrap_or(0)
}

pub fn word_freq_free(h: Option<StzWordFreqResult>) {
    drop(h);
}

pub fn str_list_count(h: Option<&StzStrListResult>) -> i32 {
    h.map_or(0, |r| count_of(r.items.len()))
}

/// The item at a 1-based index, as a new string; an empty string past the ends.
pub fn str_list_get(h: Option<&StzStrListResult>, idx: i32) -> Option<StzString> {
    match h.and_then(|r| nth(&r.items, idx)) {
        Some(it) => str_from(it),
        None => str_new(),
    }
}

pub fn str_list_free(h: Option<StzStrListResult>) {
    drop(h);
}

pub fn find_result_count(h: Option<&StzFindResult>) -> i32 {
    h.map_or(0, |r| count_of(r.positions.len()))
}

/// The position at a 1-based index; -1 past the ends.
pub fn find_result_get(h: Option<&StzFindResult>, idx: i32) -> i64 {
    h.and_then(|r| nth(&r.positions, idx)).copied().unwrap_or(-1)
}

pub fn find_result_free(h: Option<StzFindResult>) {
    drop(h);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_walk_answers_the_plain_walk_forward_and_back() {
        let text = "é".repeat(20) + "abc" + &"ö".repeat(9);
        let s = StzString::from_vec(text.clone().into_bytes());
        let b = text.as_bytes();
        for &i in &[0usize, 1, 7, 17, 20, 23, 31, 32, 5, 0, 32, 3] {
            assert_eq!(s.cp_to_byte_cached(i), Some(codepoint_index_to_byte_offset(b, i)), "index {i}");
        }
        assert_eq!(s.cp_to_byte_cached(33), None);
        assert_eq!(s.cp_count(), 32);
        assert_eq!(utf8_codepoint_count(b), utf8_codepoint_count_scalar(b));
        assert_eq!(byte_offset_to_codepoint_index(b, 40), 20);
    }

    #[test]
    fn lifecycle_and_errors() {
        assert!(str_from(&[0xFF]).is_none());
        assert_eq!(str_last_error(), 2);
        let s = str_from("héllo".as_bytes()).unwrap();
        assert_eq!(str_last_error(), 0);
        str_insert(Some(&s), 1000, b"<");
        str_insert(Some(&s), 0, b">");
        assert_eq!(s.to_vec(), ">héllo<".as_bytes());
        assert_eq!(str_count(Some(&s)), 7);
        str_append(None, b"x");
        assert_eq!(str_last_error(), 4);
    }

    #[test]
    fn searches_find_the_first_match_from_start() {
        assert_eq!(bmh_search(b"banana", b"ana", 0), Some(1));
        assert_eq!(bmh_search(b"banana", b"ana", 2), Some(3));
        assert_eq!(bmh_search_scalar(b"banana", b"ana", 2), Some(3));
        assert_eq!(bmh_search(b"banana", b"", 0), None);
        assert_eq!(bmh_search_ci_ascii(b"BaNaNa", b"nan", 0), Some(2));
        assert_eq!(split_nul(b"a\0\0b\0"), vec![&b"a"[..], b"", b"b", b""]);
        assert!(ci_eql_unicode("STRASSE".as_bytes(), "straße".as_bytes()));
        assert_eq!(format_usize(1_234_567_890_123), b"1234567890123");
    }
}
