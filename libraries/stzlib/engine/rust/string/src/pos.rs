//! Part H of STRING-SPLIT-01: part-of-speech tagging, ported from `engine/src/string/pos.zig` and its bridge in
//! `ring_bridge_string.zig` (ring_StringPosTagsList) at stzlib 9f08c4dec.
//!
//! Penn-Treebank tags (NN, VB, DT, JJ, ...) by Honnibal's averaged perceptron -- the model NLTK ships
//! (averaged_perceptron_tagger, Apache-2.0), compiled in as pos.zig embeds it: the 45 classes (pos_classes.txt, in
//! ascending order), the word -> tag fast-path dictionary (pos_tagdict.txt) and the 75,436 feature weight lines
//! (pos_weights.txt). The tables are built on first use, once for the process (Zig's file-level `g_*` vars), in a
//! `OnceLock`. The words are the UAX #29 words of word_break.zig. A word in the dictionary (looked up AS WRITTEN) takes
//! its tag; any other is predicted from the same fourteen feature templates in the same order, each weight an f32
//! added into an f64 score, and the argmax taken over the classes in order with a tie going to the later class.
//! `tag_tokens` is shared with the NER layer (ner.rs), as Zig's `tagTokens` is.
//!
//! Differences from the Zig, in part H's report: a word is normalized (ASCII-lowercased) at any length, where Zig
//! lowers into a 64-byte buffer and keeps a longer word AS WRITTEN; a word of more than 64 bytes with an upper-case
//! ASCII letter then gives its neighbours an "i-1 suffix" / "i+1 suffix" feature of its lowered last three bytes,
//! where Zig's is the upper-case one (NLTK lowers every word: the Rust answers NLTK's features). A feature is looked up
//! at any length, where Zig builds it in 256 bytes and skips a longer one: no answer differs, the longest feature of
//! the weights being 41 bytes.

use crate::ascii;
use crate::core::StzString;
use crate::word_break::WordIter;
use std::collections::HashMap;
use std::sync::OnceLock;

const CLASSES_DATA: &[u8] = include_bytes!("../../../src/string/data/pos_classes.txt");
const TAGDICT_DATA: &[u8] = include_bytes!("../../../src/string/data/pos_tagdict.txt");
const WEIGHTS_DATA: &[u8] = include_bytes!("../../../src/string/data/pos_weights.txt");

/// The model: the classes in file order, the fast-path dictionary, and per feature its (class index, weight) pairs.
struct Tables {
    classes: Vec<&'static [u8]>,
    tagdict: HashMap<&'static [u8], &'static [u8]>,
    weights: HashMap<&'static [u8], Vec<(u8, f32)>>,
}

static TABLES: OnceLock<Tables> = OnceLock::new();

/// std.mem.trimRight(u8, raw, "\r").
fn trim_cr(raw: &[u8]) -> &[u8] {
    let mut end = raw.len();
    while end > 0 && raw[end - 1] == b'\r' {
        end -= 1;
    }
    &raw[..end]
}

fn lines(data: &'static [u8]) -> impl Iterator<Item = &'static [u8]> {
    data.split(|&b| b == b'\n').map(trim_cr)
}

/// A line's text before and after its first tab; None for a line with no tab.
fn split_tab(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let tab = line.iter().position(|&b| b == b'\t')?;
    Some((&line[..tab], &line[tab + 1..]))
}

/// One "tag:weight" pair, as Zig's parseInt(u8) and parseFloat(f32) read it; None when either does not parse (every
/// pair of the data is plain digits, a colon and a signed decimal, so the two parsers read the same values).
fn parse_pair(p: &[u8]) -> Option<(u8, f32)> {
    let colon = p.iter().position(|&b| b == b':')?;
    let tag = std::str::from_utf8(&p[..colon]).ok()?.parse::<u8>().ok()?;
    let w = std::str::from_utf8(&p[colon + 1..]).ok()?.parse::<f32>().ok()?;
    Some((tag, w))
}

/// pos.zig's buildTables: a later line of the same key replaces the earlier one, as Zig's `put` does.
fn build_tables() -> Tables {
    let classes: Vec<&'static [u8]> = lines(CLASSES_DATA).filter(|t| !t.is_empty()).collect();
    let mut tagdict = HashMap::new();
    for line in lines(TAGDICT_DATA) {
        if let Some((word, tag)) = split_tab(line) {
            tagdict.insert(word, tag);
        }
    }
    let mut weights = HashMap::new();
    for line in lines(WEIGHTS_DATA) {
        let Some((feat, rest)) = split_tab(line) else { continue };
        let pairs = || rest.split(|&b| b == b' ').filter(|p| !p.is_empty());
        if pairs().next().is_none() {
            continue;
        }
        let arr: Vec<(u8, f32)> = pairs().filter_map(parse_pair).collect();
        weights.insert(feat, arr);
    }
    Tables { classes, tagdict, weights }
}

fn tables() -> &'static Tables {
    TABLES.get_or_init(build_tables)
}

/// Honnibal's normalization: !HYPHEN, !YEAR, !DIGITS, else the word ASCII-lowercased (whole; Zig keeps a word of
/// more than 64 bytes as written).
fn normalize(word: &[u8]) -> Vec<u8> {
    if word.is_empty() {
        return Vec::new();
    }
    if word[0] != b'-' && word.contains(&b'-') {
        return b"!HYPHEN".to_vec();
    }
    if word.iter().all(u8::is_ascii_digit) {
        return if word.len() == 4 { b"!YEAR".to_vec() } else { b"!DIGITS".to_vec() };
    }
    if word[0].is_ascii_digit() {
        return b"!DIGITS".to_vec();
    }
    word.iter().map(|&c| ascii::lower(c)).collect()
}

/// The last three bytes (the whole text when it has three or fewer).
fn suffix3(s: &[u8]) -> &[u8] {
    if s.len() <= 3 { s } else { &s[s.len() - 3..] }
}

const START1: &[u8] = b"-START-";
const START2: &[u8] = b"-START2-";
const END1: &[u8] = b"-END-";
const END2: &[u8] = b"-END2-";

/// The scores of the 64 slots Zig keeps (45 are classes), and the buffer each feature is built in.
struct Scorer<'t> {
    t: &'t Tables,
    scores: [f64; 64],
    buf: Vec<u8>,
}

impl Scorer<'_> {
    /// Adds the weights of one feature, pair by pair in file order.
    fn add_feature(&mut self, feat: &[u8]) {
        if let Some(arr) = self.t.weights.get(feat) {
            for &(tag, w) in arr {
                self.scores[usize::from(tag)] += f64::from(w);
            }
        }
    }

    fn add_built(&mut self) {
        let feat = std::mem::take(&mut self.buf);
        self.add_feature(&feat);
        self.buf = feat;
    }

    /// "prefix a"
    fn feat1(&mut self, prefix: &[u8], a: &[u8]) {
        self.buf.clear();
        self.buf.extend_from_slice(prefix);
        self.buf.push(b' ');
        self.buf.extend_from_slice(a);
        self.add_built();
    }

    /// "prefix a b"
    fn feat2(&mut self, prefix: &[u8], a: &[u8], b: &[u8]) {
        self.buf.clear();
        self.buf.extend_from_slice(prefix);
        self.buf.push(b' ');
        self.buf.extend_from_slice(a);
        self.buf.push(b' ');
        self.buf.extend_from_slice(b);
        self.add_built();
    }
}

/// The class index predicted for token `ti` (0-based); `context` holds the normalized words between two START and two
/// END pads, so context[ti + 2] is the current word; `word` is the token as written.
fn predict(t: &Tables, ti: usize, word: &[u8], context: &[Vec<u8>], prev: &[u8], prev2: &[u8]) -> usize {
    let mut sc = Scorer { t, scores: [0.0; 64], buf: Vec::with_capacity(64) };
    let ci = ti + 2;

    sc.add_feature(b"bias");
    sc.feat1(b"i suffix", suffix3(word));
    // a word is at least one byte: WordIter answers no empty span
    sc.feat1(b"i pref1", &word[..1]);
    sc.feat1(b"i-1 tag", prev);
    sc.feat1(b"i-2 tag", prev2);
    sc.feat2(b"i tag+i-2 tag", prev, prev2);
    sc.feat1(b"i word", &context[ci]);
    sc.feat2(b"i-1 tag+i word", prev, &context[ci]);
    sc.feat1(b"i-1 word", &context[ci - 1]);
    sc.feat1(b"i-1 suffix", suffix3(&context[ci - 1]));
    sc.feat1(b"i-2 word", &context[ci - 2]);
    sc.feat1(b"i+1 word", &context[ci + 1]);
    sc.feat1(b"i+1 suffix", suffix3(&context[ci + 1]));
    sc.feat1(b"i+2 word", &context[ci + 2]);

    // argmax over the classes; a tie goes to the later class (the classes are in ascending order)
    let mut best = f64::NEG_INFINITY;
    let mut besti: usize = 0;
    for (k, &score) in sc.scores.iter().enumerate().take(t.classes.len()) {
        if score > best {
            best = score;
            besti = k;
        } else if score == best && k > besti {
            besti = k;
        }
    }
    besti
}

/// The tag of each word token, in order (pos.zig's tagTokens, shared with ner.rs).
pub(crate) fn tag_tokens(toks: &[&[u8]]) -> Vec<&'static [u8]> {
    let t = tables();
    let n = toks.len();
    let mut tags: Vec<&'static [u8]> = Vec::with_capacity(n);
    if n == 0 {
        return tags;
    }
    let mut context: Vec<Vec<u8>> = Vec::with_capacity(n + 4);
    context.push(START1.to_vec());
    context.push(START2.to_vec());
    for tok in toks {
        context.push(normalize(tok));
    }
    context.push(END1.to_vec());
    context.push(END2.to_vec());

    let mut prev: &'static [u8] = START1;
    let mut prev2: &'static [u8] = START2;
    for (idx, &tok) in toks.iter().enumerate() {
        let tag: &'static [u8] = match t.tagdict.get(tok) {
            Some(&td) => td,
            None => t.classes[predict(t, idx, tok, &context, prev, prev2)],
        };
        tags.push(tag);
        prev2 = prev;
        prev = tag;
    }
    tags
}

/// `str_pos_tags`, which the list native stzenginestringpostagslist calls (its items joined by NUL bytes, as the Zig answers them)
///
/// The tag of every word, in the order of the words, joined by NUL bytes; an empty string for the null handle or a
/// text with no word.
pub fn str_pos_tags(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let src = s.slice();
    let toks: Vec<&[u8]> = WordIter::new(&src).map(|sp| &src[sp.start..sp.end]).collect();
    if toks.is_empty() {
        return Some(StzString::new());
    }
    let tags = tag_tokens(&toks);
    let mut out = Vec::new();
    for (i, tag) in tags.iter().enumerate() {
        if i > 0 {
            out.push(0);
        }
        out.extend_from_slice(tag);
    }
    Some(StzString::from_vec(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags_of(text: &str) -> Vec<Vec<u8>> {
        let s = StzString::from_vec(text.as_bytes().to_vec());
        let r = str_pos_tags(Some(&s)).expect("a string");
        let v = r.to_vec();
        if v.is_empty() { Vec::new() } else { v.split(|&b| b == 0).map(<[u8]>::to_vec).collect() }
    }

    fn tags(list: &[&str]) -> Vec<Vec<u8>> {
        list.iter().map(|t| t.as_bytes().to_vec()).collect()
    }

    // pos.zig: test "pos tags a simple sentence"
    #[test]
    fn pos_tags_a_simple_sentence() {
        let s = StzString::from_vec(b"The quick brown fox jumps".to_vec());
        let r = str_pos_tags(Some(&s)).expect("a string");
        assert!(r.to_vec().starts_with(b"DT"));
    }

    #[test]
    fn the_model_is_read_whole() {
        let t = tables();
        assert_eq!(t.classes.len(), 45);
        assert_eq!(t.classes[0], b"#");
        assert_eq!(t.classes[20], b"NNP");
        assert_eq!(t.classes[44], b"``");
        assert_eq!(t.tagdict.len(), 1549);
        assert_eq!(t.weights.len(), 75436);
        assert_eq!(t.tagdict.get(&b"France"[..]), Some(&&b"NNP"[..]));
        // pos_weights.txt line 3: "i-1 word tottering\t30:-1.2160 27:1.2160"
        assert_eq!(t.weights.get(&b"i-1 word tottering"[..]), Some(&vec![(30, -1.216_f32), (27, 1.216_f32)]));
    }

    // the hand sums of the guard's scene H32 (pos_weights.txt lines named there)
    #[test]
    fn predicted_tags_match_the_hand_sums() {
        assert_eq!(tags_of("The quick brown fox jumps"), tags(&["DT", "JJ", "NN", "NN", "NNS"]));
        assert_eq!(tags_of("in 1999"), tags(&["IN", "CD"]));
        assert_eq!(tags_of("Barack Obama visited Google in France"), tags(&["NNP", "NNP", "VBD", "NNP", "IN", "NNP"]));
        let long = "A".repeat(297) + "ING fox";
        assert_eq!(tags_of(&long), tags(&["NN", "NN"]));
    }

    #[test]
    fn dictionary_words_take_their_tag() {
        assert_eq!(tags_of("He said it was the President"), tags(&["PRP", "VBD", "PRP", "VBD", "DT", "NNP"]));
        assert_eq!(tags_of("He said: it was"), tags(&["PRP", "VBD", "PRP", "VBD"]));
        assert_eq!(tags_of("of in to"), tags(&["IN", "IN", "TO"]));
        assert!(tags_of("").is_empty());
        assert!(tags_of("  ,;  ").is_empty());
        assert_eq!(str_pos_tags(None).expect("a string").size(), 0);
    }

    #[test]
    fn normalize_follows_honnibal() {
        assert_eq!(normalize(b"1999"), b"!YEAR");
        assert_eq!(normalize(b"123"), b"!DIGITS");
        assert_eq!(normalize(b"3rd"), b"!DIGITS");
        assert_eq!(normalize(b"well-known"), b"!HYPHEN");
        assert_eq!(normalize(b"-x"), b"-x");
        assert_eq!(normalize(b"MiXeD"), b"mixed");
        assert_eq!(normalize("A".repeat(65).as_bytes()), "a".repeat(65).as_bytes());
        assert_eq!(suffix3(b"ab"), b"ab");
        assert_eq!(suffix3(b"abcd"), b"bcd");
    }
}
