//! The CLIP text side of OWL-ViT: a byte-level BPE tokenizer and the query embedding (IM9f), ported from clip_text.zig
//! at stzlib 9f08c4dec.
//!
//! OWL-ViT compares each patch's embedding with the embedding of the QUERY WORDS, so the words are tokenized exactly as
//! CLIP tokenizes them (HF's CLIPTokenizer):
//!   1. the text in NFC, every run of whitespace one space, every codepoint lower-cased (utf8proc's simple mapping);
//!   2. cut into pieces: 's 't 're 've 'm 'll 'd | letters | ONE number character | a run of anything else;
//!   3. a piece's UTF-8 bytes as printable characters (GPT-2's byte-to-unicode table), the last with "</w>";
//!   4. the lowest-ranked merge of two adjacent symbols, applied to every occurrence, again and again; each symbol then
//!      looked up in vocab.json;
//!   5. ids: 49406 (start), the words, 49407 (end), 0 up to 16; a longer text is cut, keeping the end token.
//! Two facts of the reference: every "!" is a token of its own, id 0 (OWL-ViT's pad token, an added token, cut out
//! before anything else), and "<|startoftext|>" and "<|endoftext|>" written in the text are their ids.
//!
//! The Unicode classes are part E's (`crate::part_e::pretok`: `cp_at`, `is_letter`, `is_number`, `is_space`), asked
//! through utf8proc (`super::unicode`).
//!
//! Differences from the Zig column, by rule: a vocab.json the Zig reads past its end, or whose escapes or ids overflow
//! (a stop of the host there), is refused here as a bad vocabulary; the tokenizers kept for the process are keyed by
//! the vocabulary AND the merges (the Zig keys them by the vocabulary alone, so a second merges file with the same
//! vocabulary was answered with the first one's merges).

use super::graph;
use super::unicode::{self, Utf8proc};
use crate::part_e::pretok::{cp_at, is_letter, is_number, is_space};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

pub const SEQ_LEN: usize = 16;
pub const START_ID: i32 = 49406;
pub const END_ID: i32 = 49407;

/// A vocabulary and its merges, read once per process.
pub struct Clip {
    vocab: HashMap<Vec<u8>, u32>,
    /// "a" ++ 0xFF ++ "b" -> rank
    ranks: HashMap<Vec<u8>, u32>,
    /// the printable UTF-8 stand-in of every byte
    byte_char: Vec<Vec<u8>>,
}

type Cache = Vec<((Vec<u8>, Vec<u8>), Arc<Clip>)>;
static CACHE: Mutex<Cache> = Mutex::new(Vec::new());

/// readFileAlloc's limit: a file past 64 MB is not read.
const READ_MAX: u64 = 64 * 1024 * 1024;

fn read_all(path: &[u8]) -> Option<Vec<u8>> {
    let p = graph::path_of(path)?;
    if std::fs::metadata(p).ok()?.len() > READ_MAX {
        return None;
    }
    std::fs::read(p).ok()
}

fn push_utf8(out: &mut Vec<u8>, cp: u32) -> Result<(), String> {
    let ch = char::from_u32(cp).ok_or_else(|| format!("clip: U+{cp:X} is no character"))?;
    let mut b = [0u8; 4];
    out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
    Ok(())
}

const BAD_VOCAB: &str = "clip: the vocabulary is not the flat JSON object of tokens and ids vocab.json is";

fn hex_val(ch: u8) -> Result<u32, String> {
    match ch {
        b'0'..=b'9' => Ok(u32::from(ch - b'0')),
        b'a'..=b'f' => Ok(u32::from(ch - b'a') + 10),
        b'A'..=b'F' => Ok(u32::from(ch - b'A') + 10),
        _ => Err(String::from(BAD_VOCAB)),
    }
}

/// Four hex digits at src[i..i + 4].
fn hex4(src: &[u8], i: usize) -> Result<u32, String> {
    let digits = src.get(i..i + 4).ok_or_else(|| String::from(BAD_VOCAB))?;
    let mut v = 0u32;
    for &h in digits {
        v = v * 16 + hex_val(h)?;
    }
    Ok(v)
}

/// vocab.json is one flat object {"token": id, ...}; tokens carry \uXXXX, \\ and \" escapes.
fn parse_vocab(src: &[u8], map: &mut HashMap<Vec<u8>, u32>) -> Result<(), String> {
    let bad = || String::from(BAD_VOCAB);
    let at = |i: usize| src.get(i).copied();
    let mut i = 0;
    while i < src.len() && src[i] != b'{' {
        i += 1;
    }
    i += 1;
    let mut key: Vec<u8> = Vec::new();
    loop {
        while matches!(at(i), Some(b' ' | b',' | b'\n' | b'\r' | b'\t')) {
            i += 1;
        }
        match at(i) {
            None | Some(b'}') => break,
            Some(b'"') => {}
            Some(_) => return Err(bad()),
        }
        i += 1;
        key.clear();
        while let Some(ch) = at(i) {
            if ch == b'"' {
                break;
            }
            if ch == b'\\' {
                i += 1;
                match at(i).ok_or_else(bad)? {
                    b'"' => key.push(b'"'),
                    b'\\' => key.push(b'\\'),
                    b'/' => key.push(b'/'),
                    b'n' => key.push(b'\n'),
                    b't' => key.push(b'\t'),
                    b'r' => key.push(b'\r'),
                    b'u' => {
                        let mut cp = hex4(src, i + 1)?;
                        i += 4;
                        if (0xD800..0xDC00).contains(&cp) && i + 6 < src.len() && src[i + 1] == b'\\' && src[i + 2] == b'u' {
                            let lo = hex4(src, i + 3)?;
                            let low = lo.checked_sub(0xDC00).ok_or_else(bad)?;
                            cp = 0x10000 + ((cp - 0xD800) << 10) + low;
                            i += 6;
                        }
                        push_utf8(&mut key, cp).map_err(|_| bad())?;
                    }
                    _ => return Err(bad()),
                }
                i += 1;
            } else {
                key.push(ch);
                i += 1;
            }
        }
        i += 1; // the closing quote
        while matches!(at(i), Some(b' ' | b':')) {
            i += 1;
        }
        let mut id: u32 = 0;
        while let Some(d @ b'0'..=b'9') = at(i) {
            id = id.checked_mul(10).and_then(|x| x.checked_add(u32::from(d - b'0'))).ok_or_else(bad)?;
            i += 1;
        }
        map.insert(key.clone(), id);
    }
    Ok(())
}

/// GPT-2's byte-to-unicode table: the bytes that print stand for themselves, the others take 256, 257, ... in order.
fn byte_chars() -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(256);
    let mut n: u32 = 0;
    for b in 0u32..256 {
        let printable = (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b);
        let cp = if printable {
            b
        } else {
            n += 1;
            255 + n
        };
        let mut s = Vec::new();
        // every cp here is below 0x200: a character
        let _ = push_utf8(&mut s, cp);
        out.push(s);
    }
    out
}

/// The tokenizer of a vocabulary and its merges, read once per process (clip_text.zig's `load`).
pub fn load(vocab_path: &[u8], merges_path: &[u8]) -> Result<Arc<Clip>, String> {
    let key = (vocab_path.to_vec(), merges_path.to_vec());
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, c)) = cache.iter().find(|(k, _)| *k == key) {
        return Ok(Arc::clone(c));
    }
    let vsrc = read_all(vocab_path).ok_or_else(|| format!("clip: cannot read {}", String::from_utf8_lossy(vocab_path)))?;
    let mut vocab = HashMap::new();
    parse_vocab(&vsrc, &mut vocab)?;
    let msrc = read_all(merges_path).ok_or_else(|| format!("clip: cannot read {}", String::from_utf8_lossy(merges_path)))?;
    let mut ranks = HashMap::new();
    let mut rank: u32 = 0;
    for (k, raw) in msrc.split(|&c| c == b'\n').enumerate() {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if k == 0 && line.starts_with(b"#version") {
            continue;
        }
        let Some(sp) = line.iter().position(|&c| c == b' ') else { continue };
        let mut joined = line.to_vec();
        joined[sp] = 0xFF;
        ranks.insert(joined, rank);
        rank += 1;
    }
    let clip = Arc::new(Clip { vocab, ranks, byte_char: byte_chars() });
    cache.push((key, Arc::clone(&clip)));
    Ok(clip)
}

/// The BPE pieces of one pre-split piece, as vocab ids, appended to out.
fn encode_piece(t: &Clip, piece: &[u8], out: &mut Vec<i32>) -> Result<(), String> {
    let mut syms: Vec<Vec<u8>> = Vec::with_capacity(piece.len());
    for (i, &b) in piece.iter().enumerate() {
        let mut s = t.byte_char[usize::from(b)].clone();
        if i + 1 == piece.len() {
            s.extend_from_slice(b"</w>");
        }
        syms.push(s);
    }
    let mut key: Vec<u8> = Vec::new();
    while syms.len() > 1 {
        let mut best = u32::MAX;
        let mut at = 0;
        for i in 0..syms.len() - 1 {
            key.clear();
            key.extend_from_slice(&syms[i]);
            key.push(0xFF);
            key.extend_from_slice(&syms[i + 1]);
            if let Some(&r) = t.ranks.get(&key)
                && r < best
            {
                best = r;
                at = i;
            }
        }
        if best == u32::MAX {
            break;
        }
        // merge EVERY occurrence of that pair, left to right, as the reference does
        let (x, y) = (syms[at].clone(), syms[at + 1].clone());
        let mut next: Vec<Vec<u8>> = Vec::with_capacity(syms.len());
        let mut i = 0;
        while i < syms.len() {
            if i + 1 < syms.len() && syms[i] == x && syms[i + 1] == y {
                let mut m = x.clone();
                m.extend_from_slice(&y);
                next.push(m);
                i += 2;
            } else {
                next.push(std::mem::take(&mut syms[i]));
                i += 1;
            }
        }
        syms = next;
    }
    for s in &syms {
        let id = t.vocab.get(s).ok_or_else(|| String::from("clip: a piece of the text is not in the vocabulary"))?;
        out.push(i32::try_from(*id).map_err(|_| String::from("clip: an id past 32 bits"))?);
    }
    Ok(())
}

fn contraction(s: &[u8]) -> usize {
    if s.len() < 2 || s[0] != b'\'' {
        return 0;
    }
    for c in [&b"'s"[..], b"'t", b"'re", b"'ve", b"'m", b"'ll", b"'d"] {
        if s.starts_with(c) {
            return c.len();
        }
    }
    0
}

/// The text as the reference's normalizer leaves it: NFC, every run of whitespace one space, every codepoint
/// lower-cased.
fn normalize(text: &[u8]) -> Result<Vec<u8>, String> {
    let composed = unicode::nfc(text);
    let src: &[u8] = composed.as_deref().unwrap_or(text);
    let mut out: Vec<u8> = Vec::with_capacity(src.len() + 1);
    let mut space = false;
    let mut i = 0;
    while i < src.len() {
        let (cp, len) = cp_at(src, i);
        i += len;
        if is_space(cp) {
            space = true;
            continue;
        }
        if space {
            out.push(b' ');
        }
        space = false;
        let low = if cp < 128 { u32::from(u8::try_from(cp).unwrap_or(0).to_ascii_lowercase()) } else { unicode::to_lower(cp) };
        push_utf8(&mut out, low)?;
    }
    if space {
        out.push(b' ');
    }
    Ok(out)
}

fn special_at(s: &[u8]) -> Option<(i32, usize)> {
    if s.starts_with(b"<|startoftext|>") {
        return Some((START_ID, b"<|startoftext|>".len()));
    }
    if s.starts_with(b"<|endoftext|>") {
        return Some((END_ID, b"<|endoftext|>".len()));
    }
    None
}

/// The 16 ids of a query.
pub fn encode(t: &Clip, text: &[u8]) -> Result<Vec<i32>, String> {
    let u = Utf8proc;
    let s = normalize(text)?;
    let mut ids: Vec<i32> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] == b' ' {
            i += 1;
            continue;
        }
        if s[i] == b'!' {
            // the pad token, an added token: a piece of its own, id 0
            ids.push(0);
            i += 1;
            continue;
        }
        if let Some((id, len)) = special_at(&s[i..]) {
            ids.push(id);
            i += len;
            continue;
        }
        let cl = contraction(&s[i..]);
        let mut j = i;
        if cl > 0 {
            j = i + cl;
        } else {
            let (first, flen) = cp_at(&s, i);
            if is_letter(&u, first) {
                while j < s.len() {
                    let (c, len) = cp_at(&s, j);
                    if !is_letter(&u, c) {
                        break;
                    }
                    j += len;
                }
            } else if is_number(&u, first) {
                j = i + flen; // one number character per piece
            } else {
                // a run of anything that is not space, letter or number (and not an added token, which is cut out
                // first); a contraction is only tried at the START of a piece
                while j < s.len() {
                    let (c, len) = cp_at(&s, j);
                    if is_space(c) || is_letter(&u, c) || is_number(&u, c) || s[j] == b'!' || special_at(&s[j..]).is_some() {
                        break;
                    }
                    j += len;
                }
            }
        }
        encode_piece(t, &s[i..j], &mut ids)?;
        i = j;
    }
    let mut out = vec![0i32; SEQ_LEN];
    out[0] = START_ID;
    let take = ids.len().min(SEQ_LEN - 2);
    out[1..=take].copy_from_slice(&ids[..take]);
    out[1 + take] = END_ID;
    Ok(out)
}

/// A query's embedding and the compute time.
pub struct Embedded {
    pub v: Vec<f32>,
    pub ms: f64,
}

/// f64 to f32, nearest, as Zig's @floatCast.
#[allow(clippy::cast_possible_truncation)]
fn narrow(v: f64) -> f32 {
    v as f32
}

/// A query's embedding: the text graph's row at the END token, L2-normalised.
pub fn embed(model_path: &[u8], vocab_path: &[u8], merges_path: &[u8], text: &[u8], n_threads: i32) -> Result<Embedded, String> {
    let t = load(vocab_path, merges_path)?;
    let m = graph::model_for(model_path)?;
    let ids = encode(&t, text)?;
    let o = graph::run_ids(&m, &ids, n_threads)?;
    let width = o.data.len() / SEQ_LEN;
    let eos = ids.iter().position(|&v| v == END_ID).unwrap_or(0);
    let mut v = o.data[eos * width..(eos + 1) * width].to_vec();
    let sum: f64 = v.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    let nrm = narrow(sum.sqrt() + 1e-6);
    for x in &mut v {
        *x /= nrm;
    }
    Ok(Embedded { v, ms: o.ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toy() -> Clip {
        let mut vocab = HashMap::new();
        for (k, v) in [("a</w>", 320u32), ("b</w>", 321), ("c", 66), ("at</w>", 755), ("c</w>", 322), ("cat</w>", 2368)] {
            vocab.insert(k.as_bytes().to_vec(), v);
        }
        let mut ranks = HashMap::new();
        for (r, (x, y)) in [("a", "t</w>"), ("c", "at</w>")].iter().enumerate() {
            let mut k = x.as_bytes().to_vec();
            k.push(0xFF);
            k.extend_from_slice(y.as_bytes());
            ranks.insert(k, u32::try_from(r).unwrap());
        }
        vocab.insert(b"t</w>".to_vec(), 83);
        Clip { vocab, ranks, byte_char: byte_chars() }
    }

    #[test]
    fn the_pieces_the_pad_token_and_the_ends() {
        let t = toy();
        assert_eq!(encode(&t, b"a!b").unwrap()[..5], [START_ID, 320, 0, 321, END_ID]);
        assert_eq!(encode(&t, b"  CAT ").unwrap()[..3], [START_ID, 2368, END_ID]);
        assert_eq!(encode(&t, b"").unwrap()[..3], [START_ID, END_ID, 0]);
        assert_eq!(encode(&t, b"<|endoftext|>a").unwrap()[..4], [START_ID, END_ID, 320, END_ID]);
        let long = encode(&t, b"a a a a a a a a a a a a a a a a a a").unwrap();
        assert_eq!(long.len(), SEQ_LEN);
        assert_eq!(long[15], END_ID);
    }

    /// A golden prompt has \n, \t and \\ written out.
    fn unescape(s: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut k = 0;
        while k < s.len() {
            if s[k] == b'\\' && k + 1 < s.len() {
                match s[k + 1] {
                    b'n' => out.push(b'\n'),
                    b't' => out.push(b'\t'),
                    b'\\' => out.push(b'\\'),
                    _ => {}
                }
                k += 2;
            } else {
                out.push(s[k]);
                k += 1;
            }
        }
        out
    }

    /// Hugging Face's own ids for the 98 prompts of base/test/image/_golden/owlvit_tokens.tsv, with the model's
    /// vocab.json and merges.txt; run when STZ_G_VOCAB, STZ_G_MERGES and STZ_G_TOKENS name the three files.
    #[test]
    fn the_golden_ids_of_hugging_face() {
        let (Ok(v), Ok(m), Ok(g)) = (std::env::var("STZ_G_VOCAB"), std::env::var("STZ_G_MERGES"), std::env::var("STZ_G_TOKENS")) else {
            return;
        };
        let t = load(v.as_bytes(), m.as_bytes()).expect("the vocabulary and the merges");
        let golden = std::fs::read(g).expect("the golden ids");
        let mut n = 0;
        for line in golden.split(|&c| c == b'\n').filter(|l| !l.is_empty()) {
            let tab = line.iter().position(|&c| c == b'\t').expect("a tab");
            let want: Vec<i32> = std::str::from_utf8(&line[..tab]).unwrap().split(' ').map(|x| x.parse().unwrap()).collect();
            let prompt = unescape(&line[tab + 1..]);
            assert_eq!(encode(&t, &prompt).unwrap(), want, "{:?}", String::from_utf8_lossy(&prompt));
            n += 1;
        }
        assert_eq!(n, 98);
    }

    #[test]
    fn the_byte_table_and_a_vocabulary() {
        let b = byte_chars();
        assert_eq!(b[usize::from(b'a')], b"a");
        assert_eq!(b[32], "\u{120}".as_bytes()); // the space: the 33rd byte that does not print
        assert_eq!(b[0], "\u{100}".as_bytes());
        let mut m = HashMap::new();
        parse_vocab(br#"{"a\u00e9": 7, "\ud83d\ude00</w>": 12, "q\"\\": 3}"#, &mut m).unwrap();
        assert_eq!(m.get("a\u{e9}".as_bytes()), Some(&7));
        assert_eq!(m.get("\u{1F600}</w>".as_bytes()), Some(&12));
        assert_eq!(m.get(&b"q\"\\"[..]), Some(&3));
        assert!(parse_vocab(br#"{"a\u00"#, &mut HashMap::new()).is_err());
        assert!(parse_vocab(br#"{"a": 99999999999}"#, &mut HashMap::new()).is_err());
    }
}
