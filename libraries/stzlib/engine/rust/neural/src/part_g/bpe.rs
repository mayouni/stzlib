//! A byte-fallback BPE tokenizer read from a model's own GGUF (IM5), ported from bpe.zig at stzlib 9f08c4dec.
//!
//! SigLIP2's text tower reads Gemma's vocabulary (256,000 tokens, 580,604 merges), which onnx_to_gguf.py --tokenizer
//! writes beside the weights: stz.tok.vocab (the tokens by id), stz.tok.merge_a / merge_b (the merges as two parallel
//! arrays in rank order), stz.tok.space (what a space becomes), stz.tok.eos, stz.tok.pad. HF tokenizers' BPE as this
//! model's tokenizer.json configures it:
//!   1. every " " becomes the space mark; the whole text is one word;
//!   2. the word starts as its characters; a character outside the vocabulary becomes its UTF-8 bytes as <0xXX>;
//!   3. the adjacent pair of lowest merge rank (leftmost on a tie) is merged, again and again;
//!   4. ids, truncated to seq - 1, then <eos>, then <pad> up to seq (seq 0: no truncation, no padding).
//! Every value is read through gguf_read (SECURITY-MODELDATA-01b): arrays of texts, the two halves of the merges the
//! same length, eos and pad i32s (a negative one is 0).

use crate::gguf_read::{GgufFile, T_STR};
use std::collections::HashMap;

pub struct Bpe {
    vocab: HashMap<Vec<u8>, u32>,
    /// "a" ++ 0xFF ++ "b" -> rank (0xFF never occurs in UTF-8)
    ranks: HashMap<Vec<u8>, u32>,
    space: Vec<u8>,
    eos: u32,
    pad: u32,
}

const BAD: &str = "the tokenizer the model carries is not one this reader takes";

/// Item i of an array of texts, as bytes.
fn arr_bytes(f: &GgufFile, id: i64, i: usize) -> Result<Vec<u8>, String> {
    f.arr_str(id, i).map(|s| s.to_bytes().to_vec()).ok_or_else(|| String::from(BAD))
}

/// The tokenizer a GGUF carries, or None when it carries none.
pub fn from_gguf(f: &GgufFile) -> Result<Option<Bpe>, String> {
    let vid = f.find(c"stz.tok.vocab");
    if vid < 0 {
        return Ok(None);
    }
    let aid = f.find(c"stz.tok.merge_a");
    let bid = f.find(c"stz.tok.merge_b");
    if aid < 0 || bid < 0 {
        return Err(String::from("the model's tokenizer has no merges"));
    }
    let nv = f.arr_n(vid, T_STR).ok_or_else(|| String::from(BAD))?;
    let na = f.arr_n(aid, T_STR).ok_or_else(|| String::from(BAD))?;
    let max = usize::try_from(i32::MAX).unwrap_or(usize::MAX);
    if f.arr_n(bid, T_STR) != Some(na) || nv > max || na > max {
        return Err(String::from(BAD));
    }
    if !crate::memory::room_for_words(nv.saturating_add(na)) {
        return Err(String::from("no memory for the vocabulary"));
    }
    let mut vocab: HashMap<Vec<u8>, u32> = HashMap::new();
    vocab.try_reserve(nv).map_err(|_| String::from("no memory for the vocabulary"))?;
    for i in 0..nv {
        // a later token of the same text takes its id, as the Zig's put
        vocab.insert(arr_bytes(f, vid, i)?, u32::try_from(i).map_err(|_| String::from(BAD))?);
    }
    let mut ranks: HashMap<Vec<u8>, u32> = HashMap::new();
    ranks.try_reserve(na).map_err(|_| String::from("no memory for the merges"))?;
    for i in 0..na {
        let mut k = arr_bytes(f, aid, i)?;
        k.push(0xFF);
        k.extend_from_slice(&arr_bytes(f, bid, i)?);
        // the first rank of a pair is kept, as the Zig's getOrPut
        ranks.entry(k).or_insert(u32::try_from(i).map_err(|_| String::from(BAD))?);
    }
    let space = f.str(c"stz.tok.space").map(|s| s.to_bytes().to_vec()).unwrap_or_default();
    let eos = u32::try_from(f.int_as::<i32>(c"stz.tok.eos", 1).max(0)).unwrap_or(0);
    let pad = u32::try_from(f.int_as::<i32>(c"stz.tok.pad", 0).max(0)).unwrap_or(0);
    Ok(Some(Bpe { vocab, ranks, space, eos, pad }))
}

/// One symbol: a slice of the normalized text; `bytes` when the character is outside the vocabulary.
#[derive(Clone, Copy)]
struct Sym {
    s: usize,
    e: usize,
    bytes: bool,
}

fn utf8_len(b: u8) -> usize {
    match b {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

fn id_of(v: u32) -> Result<i32, String> {
    i32::try_from(v).map_err(|_| String::from(BAD))
}

/// The ids of a text, exactly seq of them (seq 0: unpadded, no truncation).
pub fn encode(t: &Bpe, text: &[u8], seq: usize) -> Result<Vec<i32>, String> {
    // 1. the normalizer: " " -> the space mark
    let mut s: Vec<u8> = Vec::with_capacity(text.len());
    for &ch in text {
        if ch == b' ' && !t.space.is_empty() {
            s.extend_from_slice(&t.space);
        } else {
            s.push(ch);
        }
    }
    // 2. the characters
    let mut syms: Vec<Sym> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let mut n = utf8_len(s[i]);
        if i + n > s.len() {
            n = 1;
        }
        syms.push(Sym { s: i, e: i + n, bytes: !t.vocab.contains_key(&s[i..i + n]) });
        i += n;
    }
    // 3. the merges, lowest rank first, leftmost on a tie
    let mut key: Vec<u8> = Vec::new();
    while syms.len() > 1 {
        let mut best = u32::MAX;
        let mut found = false;
        let mut at = 0;
        for j in 0..syms.len() - 1 {
            let (x, y) = (syms[j], syms[j + 1]);
            if x.bytes || y.bytes {
                continue;
            }
            key.clear();
            key.extend_from_slice(&s[x.s..x.e]);
            key.push(0xFF);
            key.extend_from_slice(&s[y.s..y.e]);
            if let Some(&r) = t.ranks.get(&key)
                && (!found || r < best)
            {
                best = r;
                at = j;
                found = true;
            }
        }
        if !found {
            break;
        }
        syms[at].e = syms[at + 1].e;
        syms.remove(at + 1);
    }
    // 4. the ids
    let mut ids: Vec<i32> = Vec::new();
    for y in &syms {
        if !y.bytes {
            let id = t.vocab.get(&s[y.s..y.e]).ok_or_else(|| String::from("a token is not in the vocabulary"))?;
            ids.push(id_of(*id)?);
            continue;
        }
        for &byte in &s[y.s..y.e] {
            let name = format!("<0x{byte:02X}>");
            let id = t.vocab.get(name.as_bytes()).ok_or_else(|| String::from("a byte's token is missing from the vocabulary"))?;
            ids.push(id_of(*id)?);
        }
    }
    if seq > 0 {
        ids.truncate(seq - 1);
        ids.push(id_of(t.eos)?);
        while ids.len() < seq {
            ids.push(id_of(t.pad)?);
        }
    } else {
        ids.push(id_of(t.eos)?);
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ids a reader of the GGUF format and a BPE written apart from this crate (in Python) give for the SigLIP2
    /// text model's own tokenizer; run when STZ_G_SIGLIP_TEXT names siglip2_text.gguf.
    #[test]
    fn the_siglip2_tokenizer_of_the_model_file() {
        let Ok(path) = std::env::var("STZ_G_SIGLIP_TEXT") else { return };
        let c = std::ffi::CString::new(path).unwrap();
        let f = GgufFile::open(&c).expect("the GGUF");
        let t = from_gguf(&f).unwrap().expect("a tokenizer");
        let cases: [(&[u8], &[i32]); 7] = [
            (b"a photo of a dog", &[235_250, 2686, 576, 476, 5929, 1]),
            (b"a cat", &[235_250, 4401, 1]),
            (b"", &[1]),
            (b"Hello, World!", &[4521, 235_269, 3855, 235_341, 1]),
            (b"caf\xc3\xa9 \xe6\x97\xa5\xe6\x9c\xac", &[81_453, 26_867, 1]),
            (b"xqzvjk", &[235_297, 125_188, 235_272, 19_076, 1]),
            (b"  two  spaces ", &[139, 9721, 139, 46_633, 235_248, 1]),
        ];
        for (text, want) in cases {
            let ids = encode(&t, text, 64).unwrap();
            assert_eq!(ids.len(), 64);
            assert_eq!(&ids[..want.len()], want, "{:?}", String::from_utf8_lossy(text));
            assert!(ids[want.len()..].iter().all(|&x| x == 0));
        }
    }

    #[test]
    fn merges_byte_fallback_and_padding() {
        let mut vocab = HashMap::new();
        for (k, v) in [("<pad>", 0u32), ("<eos>", 1), ("a", 5), ("b", 6), ("ab", 7), ("\u{2581}", 8), ("\u{2581}ab", 9), ("<0xC3>", 10), ("<0xA9>", 11)] {
            vocab.insert(k.as_bytes().to_vec(), v);
        }
        let mut ranks = HashMap::new();
        for (r, (x, y)) in [("a", "b"), ("\u{2581}", "ab")].iter().enumerate() {
            let mut k = x.as_bytes().to_vec();
            k.push(0xFF);
            k.extend_from_slice(y.as_bytes());
            ranks.insert(k, u32::try_from(r).unwrap());
        }
        let t = Bpe { vocab, ranks, space: "\u{2581}".as_bytes().to_vec(), eos: 1, pad: 0 };
        assert_eq!(encode(&t, b"ab ab", 6).unwrap(), [7, 9, 1, 0, 0, 0]);
        assert_eq!(encode(&t, "a\u{e9}".as_bytes(), 0).unwrap(), [5, 10, 11, 1]);
        assert_eq!(encode(&t, b"ab ab ab", 3).unwrap(), [7, 9, 1]);
    }
}
