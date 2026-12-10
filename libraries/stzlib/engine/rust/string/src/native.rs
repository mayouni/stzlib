//! Part A of STRING-SPLIT-01: the 19 names of the string group that answer a LIST, written by hand, since stz_seam
//! answers numbers, texts and handles only. Each reads its arguments through `stz_seam::call` like a generated
//! native -- the count is checked, a refusal names the native -- calls the module function that the Zig bridge calls,
//! and only then builds the list through the host's own list callbacks (haro vm/src/native.zig, HostApi: list_new,
//! list_push_str, list_push_num; the list placed in `out` passes its reference to the VM). Shaped as
//! engine/rust/sequence/src/native.rs, and self-contained, so it can be lifted into stz_seam as it stands.
//!
//! What each emits is what ring_bridge_string.zig emits: a NUL-joined answer split by `emit_nul_list` (a last empty
//! segment is dropped, empty segments between two NULs kept); a string-list result's items; a find result's positions
//! as numbers; and, for the chars list, one text per codepoint of the string.

use crate::core::{StzFindResult, StzStrListResult, StzString};
use crate::{extract, find, lemma, locale, ner, pos, regex, sentiment, split, stem, textrank, textutil, wordnet};
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal, TAG_LIST, call, host};

/// The items of a list answer.
pub enum Items {
    Texts(Vec<Vec<u8>>),
    Numbers(Vec<f64>),
}

/// Writes these items as a list into `out`, which holds a finished answer; leaves it as it is when the host cannot
/// make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, items: &Items) {
    let Some(h) = host() else { return };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    match items {
        Items::Texts(texts) => {
            for t in texts {
                let len = u32::try_from(t.len()).unwrap_or(u32::MAX);
                // SAFETY: list_push_str is Haro's, given the list it made and `len` bytes of t, which it copies.
                unsafe { (h.list_push_str)(list, t.as_ptr(), len) };
            }
        }
        Items::Numbers(nums) => {
            for &x in nums {
                // SAFETY: list_push_num is Haro's, given the list it made.
                unsafe { (h.list_push_num)(list, x) };
            }
        }
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else { return };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// One list native: `body` reads the arguments and computes the items inside `call`; the list is made after.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn list_native(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args) -> Result<Items, Refusal>,
) -> c_int {
    let mut items: Option<Items> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = Some(body(a)?);
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        if let Some(it) = &items {
            // SAFETY: `out` is this call's answer slot.
            unsafe { answer_list(out, it) };
        }
    }
    rc
}

/// ring_bridge_string.zig's emitNulList: the segments between NUL bytes; a last empty one is not emitted.
fn emit_nul_list(res: Option<StzString>) -> Items {
    let Some(s) = res else { return Items::Texts(Vec::new()) };
    let buf = s.slice();
    let mut out = Vec::new();
    let mut start = 0;
    for (i, &b) in buf.iter().enumerate() {
        if b == 0 {
            out.push(buf[start..i].to_vec());
            start = i + 1;
        }
    }
    if buf.len() > start {
        out.push(buf[start..].to_vec());
    }
    Items::Texts(out)
}

fn strlist_items(res: Option<StzStrListResult>) -> Items {
    Items::Texts(res.map(|r| r.items).unwrap_or_default())
}

fn find_positions(res: Option<StzFindResult>) -> Items {
    // a position is a 1-based index of a text Haro holds, far below 2^53, so the double is exact
    Items::Numbers(res.map(|r| r.positions.iter().map(|&p| p as f64).collect()).unwrap_or_default())
}

/// The string's codepoints, one text each, cut by each lead byte's announced length (a bad byte is one of its own).
fn chars_of(h: Option<&StzString>) -> Items {
    let Some(s) = h else { return Items::Texts(Vec::new()) };
    let buf = s.slice();
    let mut out = Vec::new();
    let mut off = 0;
    while off < buf.len() {
        let cp_len = crate::core::utf8_seq_len(buf[off]).unwrap_or(1);
        let end = (off + cp_len).min(buf.len());
        out.push(buf[off..end].to_vec());
        off = end;
    }
    Items::Texts(out)
}

macro_rules! natives {
    ($( $(#[$doc:meta])* $fn_name:ident = $reg:literal ($n:literal) |$a:ident| $body:expr; )*) => {
        $(
            $(#[$doc])*
            ///
            /// # Safety
            /// `args`, `argc` and `out` are as Haro passes them to every native.
            pub unsafe extern "C" fn $fn_name(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
                // SAFETY: as this function's contract says.
                unsafe {
                    list_native($reg, args, argc, out, |$a| {
                        $a.expect($n)?;
                        Ok($body)
                    })
                }
            }
        )*
    };
}

natives! {
    /// regex_extract_all_list(h, pattern, flags): the texts of every match (part G).
    string_regex_extract_all_list = "stzenginestringregexextractalllist" (3) |a|
        strlist_items(regex::str_regex_extract_all(a.nullable::<StzString>(1)?, a.bytes(2)?, a.u32(3)?));
    /// script_names_list(h) (part F).
    string_script_names_list = "stzenginestringscriptnameslist" (1) |a|
        emit_nul_list(locale::str_script_names(a.nullable::<StzString>(1)?));
    /// search_tokens_list(h) (part D).
    string_search_tokens_list = "stzenginestringsearchtokenslist" (1) |a|
        emit_nul_list(split::str_search_tokens(a.nullable::<StzString>(1)?));
    /// words_split_list(h) (part D).
    string_words_split_list = "stzenginestringwordssplitlist" (1) |a|
        emit_nul_list(split::str_words_split(a.nullable::<StzString>(1)?));
    /// bounded_by_list(h, open, close, case) (part D).
    string_bounded_by_list = "stzenginestringboundedbylist" (4) |a|
        emit_nul_list(extract::str_bounded_by_cs(a.nullable::<StzString>(1)?, a.bytes(2)?, a.bytes(3)?, a.i32(4)?));
    /// stem_words_list(h, language) (part H).
    string_stem_words_list = "stzenginestringstemwordslist" (2) |a|
        emit_nul_list(stem::str_stem_words(a.nullable::<StzString>(1)?, a.bytes(2)?));
    /// pos_tags_list(h) (part H).
    string_pos_tags_list = "stzenginestringpostagslist" (1) |a|
        emit_nul_list(pos::str_pos_tags(a.nullable::<StzString>(1)?));
    /// named_entities_list(h) (part H).
    string_named_entities_list = "stzenginestringnamedentitieslist" (1) |a|
        emit_nul_list(ner::str_named_entities(a.nullable::<StzString>(1)?));
    /// content_words_list(h) (part H).
    string_content_words_list = "stzenginestringcontentwordslist" (1) |a|
        emit_nul_list(textutil::str_content_words(a.nullable::<StzString>(1)?));
    /// sentences_list(h) (part D).
    string_sentences_list = "stzenginestringsentenceslist" (1) |a|
        emit_nul_list(split::str_sentences(a.nullable::<StzString>(1)?));
    /// key_phrases_list(h, n) (part H).
    string_key_phrases_list = "stzenginestringkeyphraseslist" (2) |a|
        emit_nul_list(textutil::str_key_phrases(a.nullable::<StzString>(1)?, a.i32(2)?));
    /// textrank_keywords_list(h, n) (part H).
    string_text_rank_keywords_list = "stzenginestringtextrankkeywordslist" (2) |a|
        emit_nul_list(textrank::str_textrank_keywords(a.nullable::<StzString>(1)?, a.i32(2)?));
    /// summarize_list(h, n) (part H).
    string_summarize_list = "stzenginestringsummarizelist" (2) |a|
        emit_nul_list(textrank::str_summarize(a.nullable::<StzString>(1)?, a.i32(2)?));
    /// synonyms_list(h) (part H).
    string_synonyms_list = "stzenginestringsynonymslist" (1) |a|
        emit_nul_list(wordnet::str_synonyms(a.nullable::<StzString>(1)?));
    /// hypernyms_list(h) (part H).
    string_hypernyms_list = "stzenginestringhypernymslist" (1) |a|
        emit_nul_list(wordnet::str_hypernyms(a.nullable::<StzString>(1)?));
    /// sentiment_explained_list(h) (part H).
    string_sentiment_explained_list = "stzenginestringsentimentexplainedlist" (1) |a|
        emit_nul_list(sentiment::str_sentiment_explained(a.nullable::<StzString>(1)?));
    /// lemmatize_words_list(h, language) (part H).
    string_lemmatize_words_list = "stzenginestringlemmatizewordslist" (2) |a|
        emit_nul_list(lemma::str_lemmatize_words(a.nullable::<StzString>(1)?, a.bytes(2)?));
    /// chars_list(h): the string's codepoints, one text each (part A).
    string_chars_list = "stzenginestringcharslist" (1) |a|
        chars_of(a.nullable::<StzString>(1)?);
    /// find_positions_cs(h, needle, case): every position find_cs answers, as numbers (part B).
    string_find_positions_cs = "stzenginestringfindpositionscs" (3) |a|
        find_positions(find::str_find_cs(a.nullable::<StzString>(1)?, a.bytes(2)?, a.i32(3)?));
}
