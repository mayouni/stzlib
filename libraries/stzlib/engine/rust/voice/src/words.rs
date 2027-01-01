//! Where each word of a synthesis falls (RADAR-HEARDWORDS-01). SAPI queues an event at each word it begins, also when
//! the voice speaks into memory: the word's place in the text it was given, in UTF-16 units, and its first byte in the
//! output. Asking for the events changes no byte of the sound (measured 2026-12-31: softanza,
//! dashboard/word-events-2026-12-31.py). The Zig engine has no such call.
//!
//! A row answers in the units a Haro program has: frames counted from 1, and bytes of the text counted from 1.

use crate::com;
use std::ffi::c_void;

const SPEI_WORD_BOUNDARY: u16 = 5;
/// SPFEI(SPEI_WORD_BOUNDARY): the event's own bit, and the two bits SAPI requires in every interest (sapi54.h).
const INTEREST: u64 = (1 << SPEI_WORD_BOUNDARY) | (1 << 30) | (1 << 33);
/// The events taken from the queue in one call.
const BATCH: u32 = 64;
/// 5 ms of 22,050 Hz sound: the step in which the end of a word is looked for.
const HOP: usize = 110;

/// One word event: the frame it begins at, and its place and length in the text, in UTF-16 units.
#[derive(Clone, Copy)]
pub struct Boundary {
    frame: usize,
    place: usize,
    length: usize,
}

/// Asks a voice to queue its word events, before it speaks. A voice that refuses speaks all the same, without them.
pub fn ask(iv: *mut c_void) {
    // SAFETY: iv is a live ISpVoice; SetInterest(This, ULONGLONG, ULONGLONG) is ISpEventSource's, at the slot
    // ISpRecoContext has it (both extend ISpNotifySource, then ISpEventSource).
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u64, u64) -> com::Hresult = com::method(iv, com::isprecocontext::SET_INTEREST);
        f(iv, INTEREST, INTEREST);
    }
}

/// Takes every queued event of a voice, and keeps the words.
pub fn take(iv: *mut c_void) -> Vec<Boundary> {
    let mut out = Vec::new();
    loop {
        let mut batch = [com::SpEvent::default(); BATCH as usize];
        let mut fetched: u32 = 0;
        // SAFETY: iv is a live ISpVoice; GetEvents(This, ULONG, SPEVENT*, ULONG*) writes at most BATCH events. A word
        // event carries no object to free: its lParam is a number.
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, u32, *mut com::SpEvent, *mut u32) -> com::Hresult =
                com::method(iv, com::isprecocontext::GET_EVENTS);
            f(iv, BATCH, batch.as_mut_ptr(), &mut fetched)
        };
        let n = usize::try_from(fetched).unwrap_or(0).min(batch.len());
        if hr < 0 || n == 0 {
            return out;
        }
        out.extend(batch[..n].iter().filter(|e| e.event_id == SPEI_WORD_BOUNDARY).filter_map(|e| {
            Some(Boundary {
                frame: usize::try_from(e.audio_stream_offset / 2).ok()?,
                place: usize::try_from(e.l_param).ok()?,
                length: e.w_param,
            })
        }));
    }
}

/// A word as it is written: the frame it begins at, and its bytes in the text.
struct Written {
    frame: usize,
    from: usize,
    to: usize,
}

/// The rows of a synthesis, [ first frame, last frame, place, length ] for each word as it is written.
/// `pcm` is the sound, 16-bit and one channel.
pub fn rows(events: &[Boundary], text: &str, pcm: &[u8]) -> Vec<[i64; 4]> {
    let samples: Vec<i32> = pcm.chunks_exact(2).map(|b| i32::from(i16::from_le_bytes([b[0], b[1]])).abs()).collect();
    // audible: over one fiftieth of the loudest sample
    let limit = samples.iter().copied().max().unwrap_or(0) / 50;
    let bytes = byte_places(text);
    let mut words: Vec<Written> = Vec::with_capacity(events.len());
    for e in events.iter().filter(|e| e.frame < samples.len()) {
        let (Some(&from), Some(&to)) = (bytes.get(e.place), bytes.get(e.place.saturating_add(e.length))) else { continue };
        match words.last_mut() {
            Some(w) if one_word(text, w, from) => w.to = w.to.max(to),
            _ => words.push(Written { frame: e.frame, from, to }),
        }
    }
    let mut out = Vec::with_capacity(words.len());
    for (i, w) in words.iter().enumerate() {
        let next = words.get(i + 1).map_or(samples.len(), |n| n.frame).clamp(w.frame + 1, samples.len());
        out.push([number(w.frame + 1), number(last_audible(&samples, w.frame, next, limit)), number(w.from + 1), number(w.to - w.from)]);
    }
    out
}

/// Whether an event at byte `from` continues the word `w`. A number is said as several words and written as one: a
/// voice gives its events one place, or a place inside the word (the year of "31/12/2026", the groups of
/// "1,234,567.89"), or gives them pieces that touch ("$25", ".", "50"). An event that begins before the word has ended is
/// always a part of it, so no row begins inside another. Two touching pieces are one word when a digit or a sign stands
/// at the join; two letters there are two words, as in Chinese, written without spaces.
fn one_word(text: &str, w: &Written, from: usize) -> bool {
    if from == w.from || from < w.to {
        return true;
    }
    from == w.to
        && !(text[..from].chars().next_back().is_some_and(char::is_alphabetic)
            && text[from..].chars().next().is_some_and(char::is_alphabetic))
}

/// The last frame, counted from 1, of the last audible step of samples[first..next]; `next` when none is.
fn last_audible(samples: &[i32], first: usize, next: usize, limit: i32) -> usize {
    let mut end = next;
    while end > first {
        let start = end.saturating_sub(HOP).max(first);
        if samples[start..end].iter().any(|&s| s > limit) {
            return end;
        }
        end = start;
    }
    next
}

/// For each UTF-16 unit of the text, and for its end, the byte its character begins at.
fn byte_places(text: &str) -> Vec<usize> {
    let mut out = Vec::with_capacity(text.len() + 1);
    for (at, c) in text.char_indices() {
        out.extend(std::iter::repeat_n(at, c.len_utf16()));
    }
    out.push(text.len());
    out
}

fn number(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::{Boundary, HOP, byte_places, rows};

    fn b(frame: usize, place: usize, length: usize) -> Boundary {
        Boundary { frame, place, length }
    }

    /// `loud` steps of sound and silence, HOP frames each
    fn sound(loud: &[bool]) -> Vec<u8> {
        loud.iter().flat_map(|&l| std::iter::repeat_n(if l { 1000i16 } else { 0 }, HOP)).flat_map(i16::to_le_bytes).collect()
    }

    #[test]
    fn a_word_ends_at_its_last_sound() {
        let pcm = sound(&[true, true, false, false, true, false]);
        let got = rows(&[b(0, 0, 2), b(4 * HOP, 4, 2)], "un, on", &pcm);
        assert_eq!(got, vec![[1, 220, 1, 2], [441, 550, 5, 2]]);
    }

    #[test]
    fn a_silent_word_lasts_until_the_next() {
        let pcm = sound(&[false, false]);
        assert_eq!(rows(&[b(0, 0, 1), b(HOP, 2, 1)], "a b", &pcm), vec![[1, 110, 1, 1], [111, 220, 3, 1]]);
    }

    #[test]
    fn events_of_one_place_are_one_word() {
        let pcm = sound(&[true, true, true]);
        assert_eq!(rows(&[b(0, 0, 2), b(HOP, 0, 2), b(2 * HOP, 3, 1)], "25 a", &pcm), vec![[1, 220, 1, 2], [221, 330, 4, 1]]);
    }

    #[test]
    fn touching_pieces_of_a_number_are_one_word_and_touching_letters_are_two() {
        let pcm = sound(&[true, true, true]);
        assert_eq!(rows(&[b(0, 0, 3), b(HOP, 3, 1), b(2 * HOP, 4, 2)], "$25.50", &pcm), vec![[1, 330, 1, 6]]);
        assert_eq!(rows(&[b(0, 0, 1), b(HOP, 1, 1)], "\u{4eca}\u{5929}", &pcm), vec![[1, 110, 1, 3], [111, 330, 4, 3]]);
    }

    #[test]
    fn a_part_said_again_inside_a_word_belongs_to_it() {
        let pcm = sound(&[true, true, true, true]);
        // the year of a date, and a word after it
        assert_eq!(rows(&[b(0, 0, 10), b(HOP, 6, 4), b(2 * HOP, 11, 2)], "31/12/2026 at", &pcm), vec![[1, 220, 1, 10], [221, 440, 12, 2]]);
        // groups of a number, each reaching past the one before
        assert_eq!(rows(&[b(0, 0, 5), b(HOP, 2, 7), b(2 * HOP, 6, 6)], "1,234,567.89", &pcm), vec![[1, 440, 1, 12]]);
        // a report that goes back in the text makes no row of its own
        assert_eq!(rows(&[b(0, 3, 2), b(HOP, 0, 2)], "ab cd", &pcm), vec![[1, 440, 4, 2]]);
    }

    #[test]
    fn an_event_outside_the_sound_or_the_text_gives_no_row() {
        let pcm = sound(&[true]);
        assert_eq!(rows(&[b(0, 0, 1), b(500, 1, 1)], "ab", &pcm), vec![[1, 110, 1, 1]]);
        assert!(rows(&[b(0, 1, 9)], "ab", &pcm).is_empty());
        assert!(rows(&[b(0, usize::MAX - 1, 1)], "ab", &pcm).is_empty());
        assert!(rows(&[b(0, 0, 1)], "ab", &[]).is_empty());
    }

    #[test]
    fn a_unit_of_utf16_finds_its_byte() {
        assert_eq!(byte_places("é😀a"), vec![0, 2, 2, 6, 7]);
    }
}
