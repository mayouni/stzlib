//! The three natives of the group written by hand: `stzengine_ngram_vocab`, `stzengine_ngram_most_frequent` and
//! `stzengine_ngram_top_terms` answer a LIST, and stz_seam answers numbers, texts and handles only. Each reads its
//! arguments through `stz_seam::call` like a generated native -- the count is checked, the handle is read as
//! `nullable` (0 is no model), a refusal names the native -- and the list is built after, through the host's own list
//! callbacks, the only way Haro lets an engine make one (haro vm/src/native.zig, HostApi; a list pushed into another
//! passes its reference to it, and the list placed in `out` passes its reference to the VM).
//!
//! The null handle 0 answers nothing, as the bridge answers it (`modelOf(p) orelse return`); a document that does not
//! exist answers an empty list.
//!
//! When the seam gains list answers, these natives become declarations in seam.decl and this file goes.

use crate::natlang::{self, NgramModel};
use std::ffi::c_int;
use stz_seam::{Answer, HostApi, RppList, RppVal, TAG_LIST, call, host};

/// One item of an answer: a word, or a [ word, number ] pair.
enum Item {
    Word(Vec<u8>),
    Pair(Vec<u8>, f64),
}

/// Pushes a word onto a list the host made.
///
/// # Safety
/// `list` is a live list of the host's, made during this call.
unsafe fn push_word(h: &HostApi, list: RppList, w: &[u8]) {
    // a word is a part of a text Haro passed, so it is shorter than 4 GB
    let n = u32::try_from(w.len()).unwrap_or(u32::MAX);
    // SAFETY: list_push_str is Haro's; it copies `n` bytes of `w`, which holds them.
    unsafe { (h.list_push_str)(list, w.as_ptr(), n) };
}

/// Writes a list of these items into `out`, which holds a finished answer; leaves it as it is when the host cannot
/// make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, items: &[Item]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for item in items {
        match item {
            // SAFETY: list is the live list made above.
            Item::Word(w) => unsafe { push_word(h, list, w) },
            Item::Pair(w, x) => {
                // SAFETY: as above; a sub-list the host cannot make is left out, as the bridge leaves it out.
                let sub = unsafe { (h.list_new)() };
                if sub.is_null() {
                    continue;
                }
                // SAFETY: sub is the live list just made; list_push_list passes its reference to `list`.
                unsafe {
                    push_word(h, sub, w);
                    (h.list_push_num)(sub, *x);
                    (h.list_push_list)(list, sub);
                }
            }
        }
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// The call, then the list when the call answered one.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn listing(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&stz_seam::Args) -> Result<Option<Vec<Item>>, stz_seam::Refusal>,
) -> c_int {
    let mut items: Option<Vec<Item>> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = body(a)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        if let Some(items) = &items {
            // SAFETY: `out` is this call's answer slot, as this function's contract says.
            unsafe { answer_list(out, items) };
        }
    }
    rc
}

/// vocab(model): every distinct word, as a list of texts.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn vocab(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengine_ngram_vocab", args, argc, out, |a| {
            a.expect(1)?;
            let m = a.nullable::<NgramModel>(1)?;
            Ok(natlang::vocab(m).map(|ws| ws.into_iter().map(Item::Word).collect()))
        })
    }
}

/// most_frequent(model, n): the n commonest words as [ word, count ] pairs, the highest first.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn most_frequent(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengine_ngram_most_frequent", args, argc, out, |a| {
            a.expect(2)?;
            let m = a.nullable::<NgramModel>(1)?;
            let n = a.usize(2)?;
            Ok(natlang::most_frequent(m, n).map(|es| es.into_iter().map(|(w, c)| Item::Pair(w, f64::from(c))).collect()))
        })
    }
}

/// top_terms(model, doc, n): the n words of document doc (from 1) with the highest TF-IDF, as [ word, weight ] pairs.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn top_terms(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengine_ngram_top_terms", args, argc, out, |a| {
            a.expect(3)?;
            let m = a.nullable::<NgramModel>(1)?;
            let doc = a.usize(2)?;
            let n = a.usize(3)?;
            Ok(natlang::top_terms(m, doc, n).map(|es| es.into_iter().map(|(w, s)| Item::Pair(w, s)).collect()))
        })
    }
}
