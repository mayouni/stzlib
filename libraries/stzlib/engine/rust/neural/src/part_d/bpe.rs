//! The tokenizer of the generator: GPT-2 byte-level BPE read from the GGUF (tokenizer.ggml.tokens and .merges), with
//! CONTROL and USER-DEFINED tokens matched literally before BPE, so ChatML prompts tokenize as the model was trained
//! (neural_gen.zig lines 170-450, and its probe, lines 3496-3517).
//!
//! Bytes map to printable codepoints (the GPT-2 trick), so every byte sequence is representable; the vocabulary and the
//! merges are stored in that mapped form. A word is merged greedily, the pair of lowest rank first, until no merge
//! applies; a symbol the vocabulary lacks falls back to its codepoints. The text is cut GPT-2's way, approximately (a
//! leading space glued to the following letter, digit or symbol run; whitespace runs kept); the model's own cut is
//! taken instead when it states one part D does not write: SPM-style BPE (tokenizer.ggml.model = "gemma4", part E's
//! spm.rs) and the LLAMA3 pattern (tokenizer.ggml.pre = "lfm2", part E's, through hooks.rs).

use super::hooks;
use super::meta;
use super::state::{Gen, GenState, Special};
use crate::gguf_read::{T_STR, GgufFile};
use crate::part_e::spm;
use std::sync::OnceLock;

/// GPT-2's byte <-> codepoint maps: byte -> codepoint, and codepoint (below 512) -> byte or -1.
struct ByteMaps {
    b2u: [u32; 256],
    u2b: [i16; 512],
}

fn maps() -> &'static ByteMaps {
    static MAPS: OnceLock<ByteMaps> = OnceLock::new();
    MAPS.get_or_init(|| {
        let mut m = ByteMaps { b2u: [0; 256], u2b: [-1; 512] };
        let mut n: u32 = 0;
        for b in 0..=255u8 {
            let bu = u32::from(b);
            let printable = (b'!'..=b'~').contains(&b) || (0xA1..=0xAC).contains(&b) || b >= 0xAE;
            m.b2u[usize::from(b)] = if printable {
                bu
            } else {
                n += 1;
                256 + n - 1
            };
            let cp = usize::try_from(m.b2u[usize::from(b)]).expect("a codepoint below 512");
            m.u2b[cp] = i16::from(b);
        }
        m
    })
}

/// The codepoint a byte is written as in the vocabulary (g_b2u).
pub fn byte_unicode(b: u8) -> u32 {
    maps().b2u[usize::from(b)]
}

/// Appends a codepoint's UTF-8 (std.unicode.utf8Encode; every codepoint the maps hold is a valid one).
fn push_cp(cp: u32, out: &mut Vec<u8>) {
    if let Some(c) = char::from_u32(cp) {
        let mut b = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
    }
}

/// freeBpe: forget the tokenizer, and the decoded pieces keyed to it.
pub fn free_bpe(g: &mut Gen) {
    if g.st.bpe_built {
        g.st.tok_map.clear();
        g.st.merge_map.clear();
        g.st.tokens.clear();
        g.st.specials.clear();
        g.st.eog.clear();
        g.st.bpe_built = false;
        // the decoded-piece cache is keyed to THIS vocabulary; a new model means new pieces, and a stale one would
        // mask the wrong tokens
        g.pieces_ready = false;
    }
}

/// The vocabulary's token i, or empty (vocabToken).
pub fn vocab_token(st: &GenState, i: usize) -> &[u8] {
    st.tokens.get(i).map_or(&[], Vec::as_slice)
}

/// buildBpe: the tokenizer of the model in place, built once per model generation. A new model also starts a new
/// cache. False when no model is in place, or its vocabulary is empty or past i32's ids.
pub fn build_bpe(g: &mut Gen) -> bool {
    let generation = meta::generation();
    if g.st.bpe_built && g.st.bpe_gen == generation {
        return true;
    }
    free_bpe(g);
    super::decoder::reset_kv(&mut g.st);
    let st = &mut g.st;
    let read = meta::with(|f| read_vocab(st, f));
    if read != Some(true) {
        return false;
    }
    st.bpe_gen = generation;
    st.bpe_built = true;
    true
}

/// The part of buildBpe that reads the file: false when the vocabulary is empty or past i32's ids.
fn read_vocab(st: &mut GenState, f: &GgufFile) -> bool {
    let tid = f.find(c"tokenizer.ggml.tokens");
    let Some(n) = f.arr_n(tid, T_STR) else {
        return false;
    };
    if n == 0 || n > usize::try_from(i32::MAX).expect("i32's largest fits a usize") {
        return false;
    }
    // each token is kept twice (the list, and the map), each merge once
    let merges = f.arr_n(f.find(c"tokenizer.ggml.merges"), T_STR).unwrap_or(0);
    if !crate::memory::room_for_words(n.saturating_mul(2).saturating_add(merges)) {
        return false;
    }
    st.n_vocab = n;
    st.tok_map.clear();
    st.merge_map.clear();
    st.tokens.clear();
    st.tokens.reserve(n);

    // token types (3 = CONTROL, 4 = USER-DEFINED), used only when the array covers the vocabulary
    let types: Option<&[i32]> = f.arr_of::<i32>(f.find(c"tokenizer.ggml.token_type")).filter(|t| t.len() >= n);
    for i in 0..n {
        // i < n, checked above
        let s = f.arr_str(tid, i).map(|c| c.to_bytes().to_vec()).unwrap_or_default();
        let id = i32::try_from(i).expect("i < n <= i32's largest");
        st.tok_map.insert(s.clone(), id);
        if let Some(ty) = types
            && (ty[i] == 3 || ty[i] == 4)
            && !s.is_empty()
        {
            st.specials.push(Special { s: s.clone(), id, hidden: ty[i] == 3 });
        }
        st.tokens.push(s);
    }
    let mid = f.find(c"tokenizer.ggml.merges");
    if let Some(nm) = f.arr_n(mid, T_STR) {
        for i in 0..nm {
            let s = f.arr_str(mid, i).map(|c| c.to_bytes().to_vec()).unwrap_or_default();
            // a merge rank is an i32 in the Zig (@intCast): past it, the host stops there and this refuses
            st.merge_map.insert(s, i32::try_from(i).expect("a merge rank fits an i32"));
        }
    }
    st.spm = f.str(c"tokenizer.ggml.model").is_some_and(|m| m.to_bytes() == b"gemma4");
    st.bos = f.int_as::<i32>(c"tokenizer.ggml.bos_token_id", -1);
    st.eos = f.int_as::<i32>(c"tokenizer.ggml.eos_token_id", -1);
    st.add_bos = f.bool_or(c"tokenizer.ggml.add_bos_token", false);
    // llama.cpp b12283 cuts an "lfm2" tokenizer's text by the LLAMA3 pattern
    st.pre_llama3 = f.str(c"tokenizer.ggml.pre").is_some_and(|p| p.to_bytes() == b"lfm2");
    st.eog.clear();
    if st.eos >= 0 {
        st.eog.push(st.eos);
    }
    // the ChatML end marker, <|endoftext|> and Gemma 4's <turn|> end a generation too
    for marker in [&b"<|im_end|>"[..], b"<|endoftext|>", b"<turn|>"] {
        if let Some(&id) = st.tok_map.get(marker)
            && id != st.eos
        {
            st.eog.push(id);
        }
    }
    true
}

fn is_ascii_letter(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_uppercase() || b >= 0x80
}

fn is_ascii_digit(b: u8) -> bool {
    b.is_ascii_digit()
}

fn is_ws(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

/// bpeWord: one pre-token (raw bytes) through the byte map and the merges, its ids appended to `out`.
pub fn bpe_word(st: &GenState, word: &[u8], out: &mut Vec<i32>) {
    if word.is_empty() {
        return;
    }
    // each byte -> one codepoint, UTF-8; one symbol per BYTE to begin with
    let mut mapped: Vec<u8> = Vec::with_capacity(word.len() * 2);
    let mut bounds: Vec<usize> = Vec::with_capacity(word.len() + 1);
    for &b in word {
        bounds.push(mapped.len());
        push_cp(byte_unicode(b), &mut mapped);
    }
    bounds.push(mapped.len());

    // greedy lowest-rank merge until no merge applies; a pair longer than the Zig's 640-byte key is never merged
    let mut key: Vec<u8> = Vec::with_capacity(640);
    while bounds.len() > 2 {
        let mut best_rank = i32::MAX;
        let mut best_i = 0;
        let mut i = 0;
        while i + 2 < bounds.len() {
            let a = &mapped[bounds[i]..bounds[i + 1]];
            let b2 = &mapped[bounds[i + 1]..bounds[i + 2]];
            if a.len() + 1 + b2.len() <= 640 {
                key.clear();
                key.extend_from_slice(a);
                key.push(b' ');
                key.extend_from_slice(b2);
                if let Some(&r) = st.merge_map.get(&key)
                    && r < best_rank
                {
                    best_rank = r;
                    best_i = i;
                }
            }
            i += 1;
        }
        if best_rank == i32::MAX {
            break;
        }
        bounds.remove(best_i + 1); // fuse the pair
    }

    // symbols -> ids (fallback: one lookup per codepoint)
    let mut si = 0;
    while si + 1 < bounds.len() {
        let sym = &mapped[bounds[si]..bounds[si + 1]];
        if let Some(&id) = st.tok_map.get(sym) {
            out.push(id);
        } else if let Ok(text) = std::str::from_utf8(sym) {
            let mut buf = [0u8; 4];
            for c in text.chars() {
                if let Some(&id2) = st.tok_map.get(c.encode_utf8(&mut buf).as_bytes()) {
                    out.push(id2);
                }
            }
        }
        si += 1;
    }
}

/// bpeSegment: GPT-2-style pre-tokenization (an approximation): an optional leading space glued to the following
/// letter, digit or symbol run; whitespace runs kept.
fn bpe_segment(st: &GenState, text: &[u8], out: &mut Vec<i32>) {
    let mut i = 0;
    while i < text.len() {
        let mut start = i;
        // a single leading space attaches to the next word (the Ġ convention)
        if text[i] == b' ' && i + 1 < text.len() && !is_ws(text[i + 1]) {
            i += 1;
        }
        if i < text.len() && is_ascii_letter(text[i]) {
            while i < text.len() && is_ascii_letter(text[i]) {
                i += 1;
            }
            bpe_word(st, &text[start..i], out);
            continue;
        }
        if i < text.len() && is_ascii_digit(text[i]) {
            while i < text.len() && is_ascii_digit(text[i]) {
                i += 1;
            }
            bpe_word(st, &text[start..i], out);
            continue;
        }
        if i < text.len() && !is_ws(text[i]) {
            // a punctuation or symbol run
            while i < text.len() && !is_ws(text[i]) && !is_ascii_letter(text[i]) && !is_ascii_digit(text[i]) {
                i += 1;
            }
            bpe_word(st, &text[start..i], out);
            continue;
        }
        // a pure whitespace run (the glued-space case was consumed above)
        start = i;
        while i < text.len() && is_ws(text[i]) {
            i += 1;
        }
        if i > start {
            bpe_word(st, &text[start..i], out);
        }
    }
}

/// segment: the model's own cut of a text between special tokens.
fn segment(st: &GenState, text: &[u8], out: &mut Vec<i32>) {
    if st.spm {
        let merge_rank = |k: &[u8]| st.merge_map.get(k).copied();
        let token = |k: &[u8]| st.tok_map.get(k).copied();
        spm::spm_segment(text, &merge_rank, &token, out);
    } else if st.pre_llama3 {
        hooks::llama3_segment(st, text, out);
    } else {
        bpe_segment(st, text, out);
    }
}

/// encode: BOS when the model adds one, then special tokens matched literally (the LONGEST that starts at a place, so a
/// short one never shadows a longer one) and the model's cut between them.
pub fn encode(st: &GenState, text: &[u8], out: &mut Vec<i32>) {
    if st.add_bos && st.bos >= 0 {
        out.push(st.bos);
    }
    let mut i = 0;
    let mut seg_start = 0;
    while i < text.len() {
        let mut matched: Option<&Special> = None;
        for sp in &st.specials {
            if !sp.s.is_empty()
                && i + sp.s.len() <= text.len()
                && text[i..i + sp.s.len()] == sp.s[..]
                && matched.is_none_or(|m| sp.s.len() > m.s.len())
            {
                matched = Some(sp);
            }
        }
        if let Some(sp) = matched {
            if i > seg_start {
                segment(st, &text[seg_start..i], out);
            }
            out.push(sp.id);
            i += sp.s.len();
            seg_start = i;
        } else {
            i += 1;
        }
    }
    if text.len() > seg_start {
        segment(st, &text[seg_start..], out);
    }
}

/// decodeInto: ids -> bytes through the reverse byte map. An id outside the vocabulary is skipped, and so is a hidden
/// control token (shown only to a document model's stream, and never the end of sequence); a token whose string is no
/// valid UTF-8 is skipped whole, as the Zig's Utf8View refuses it.
pub fn decode_into(g: &Gen, ids: &[i32], out: &mut Vec<u8>) {
    let st = &g.st;
    let u2b = &maps().u2b;
    for &id in ids {
        let Ok(idx) = usize::try_from(id) else {
            continue;
        };
        if idx >= st.n_vocab {
            continue;
        }
        let hidden = st.specials.iter().any(|sp| sp.id == id && sp.hidden && !(g.show_controls && id != st.eos));
        if hidden {
            continue;
        }
        let s = vocab_token(st, idx);
        if st.spm {
            spm::spm_decode_into(s, out);
            continue;
        }
        let Ok(text) = std::str::from_utf8(s) else {
            continue;
        };
        for c in text.chars() {
            let cp = u32::from(c);
            let byte = usize::try_from(cp).ok().filter(|&u| u < 512).map_or(-1, |u| u2b[u]);
            match u8::try_from(byte) {
                Ok(b) => out.push(b),
                Err(_) => push_cp(cp, out),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The byte maps: printable bytes map to themselves, the 68 others to 256 upwards in byte order, and the reverse
    /// map undoes each.
    #[test]
    fn the_byte_maps_are_gpt2s() {
        assert_eq!(byte_unicode(b'A'), 65);
        assert_eq!(byte_unicode(0), 256);
        assert_eq!(byte_unicode(b' '), 256 + 32); // bytes 0..=32 are the first 33 non-printables: 'Ġ' is U+0120
        assert_eq!(byte_unicode(0xAD), 256 + 67); // the last non-printable
        for b in 0..=255u8 {
            let cp = usize::try_from(byte_unicode(b)).unwrap();
            assert_eq!(maps().u2b[cp], i16::from(b));
        }
    }

    /// A three-token vocabulary with one merge: "ab" merges, "c" does not, a space is 'Ġ'.
    #[test]
    fn a_word_merges_by_rank() {
        let mut st = GenState::new();
        for (i, t) in ["a", "b", "ab", "c", "\u{120}a"].iter().enumerate() {
            st.tok_map.insert(t.as_bytes().to_vec(), i32::try_from(i).unwrap());
        }
        st.merge_map.insert(b"a b".to_vec(), 0);
        st.merge_map.insert("\u{120} a".as_bytes().to_vec(), 1);
        let mut out = Vec::new();
        bpe_segment(&st, b"abc a", &mut out);
        assert_eq!(out, vec![2, 3, 4]);
    }
}
