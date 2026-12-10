//! Part H of STRING-SPLIT-01: WordNet synonyms and hypernyms, ported from `engine/src/string/wordnet.zig` and its
//! bridges in `ring_bridge_string.zig` (ring_StringSynonymsList, ring_StringHypernymsList, ring_StringAreSynonyms) at
//! stzlib 9f08c4dec.
//!
//! Princeton WordNet 3.1 (WordNet License -- engine/src/string/data/NOTICE), compiled in as wordnet.zig embeds it, in
//! its compact form: one line "word TAB syn,syn,... TAB hyp,hyp,..." per word (140,394 lines, the parts of speech
//! merged; a multiword lemma keeps its spaces). The two maps are built on first use, once for the process (Zig's
//! file-level `g_syn`, `g_hyp`), in a `OnceLock`; a word whose list is empty is not in that map. The word asked for is
//! ASCII-lowercased and looked up whole; its synonyms (the union of its synset-mates) or its hypernyms (the words of
//! its "is-a" parents) are answered in the line's order, an empty item skipped. `string_are_synonyms` answers 1 when
//! the other text, ASCII-lowercased, is one of the word's synonyms, else 0.
//!
//! Differences from the Zig, in part H's report: the word and the other text are lowered at any length, where Zig
//! lowers into 256 bytes and compares a longer one as written. No answer differs: the longest word of the data is 71
//! bytes, so a text past the buffer is found in neither map, and no synonym is that long either.

use crate::ascii;
use crate::core::StzString;
use std::collections::HashMap;
use std::sync::OnceLock;

const WN_DATA: &[u8] = include_bytes!("../../../src/string/data/wordnet.txt");

struct Wordnet {
    syn: HashMap<&'static [u8], &'static [u8]>,
    hyp: HashMap<&'static [u8], &'static [u8]>,
}

static WORDNET: OnceLock<Wordnet> = OnceLock::new();

/// wordnet.zig's build: per line (CRs trimmed, empty lines skipped) the word, its synonyms and its hypernyms, the
/// fields split at each tab; a later line of the same word replaces a non-empty list, as Zig's `put` does.
fn build() -> Wordnet {
    let mut syn = HashMap::new();
    let mut hyp = HashMap::new();
    for raw in WN_DATA.split(|&b| b == b'\n') {
        let mut end = raw.len();
        while end > 0 && raw[end - 1] == b'\r' {
            end -= 1;
        }
        let line = &raw[..end];
        if line.is_empty() {
            continue;
        }
        let mut f = line.split(|&b| b == b'\t');
        let word = f.next().unwrap_or(b"");
        let syns = f.next().unwrap_or(b"");
        let hyps = f.next().unwrap_or(b"");
        if word.is_empty() {
            continue;
        }
        if !syns.is_empty() {
            syn.insert(word, syns);
        }
        if !hyps.is_empty() {
            hyp.insert(word, hyps);
        }
    }
    Wordnet { syn, hyp }
}

fn wordnet() -> &'static Wordnet {
    WORDNET.get_or_init(build)
}

/// ASCII-lowercased, whole (Zig keeps a text of more than 256 bytes as written).
fn lower_ascii(w: &[u8]) -> Vec<u8> {
    w.iter().map(|&c| ascii::lower(c)).collect()
}

/// The comma-separated items, empty ones skipped, joined by NUL bytes.
fn emit_csv(out: &mut Vec<u8>, csv: &[u8]) {
    let mut first = true;
    for item in csv.split(|&b| b == b',') {
        if item.is_empty() {
            continue;
        }
        if !first {
            out.push(0);
        }
        out.extend_from_slice(item);
        first = false;
    }
}

/// The list of one map for the handle's word; an empty string for the null handle or a word the map does not hold.
fn lookup(h: Option<&StzString>, synonyms: bool) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let wn = wordnet();
    let map = if synonyms { &wn.syn } else { &wn.hyp };
    let key = lower_ascii(&s.slice());
    let mut out = Vec::new();
    if let Some(csv) = map.get(key.as_slice()) {
        emit_csv(&mut out, csv);
    }
    Some(StzString::from_vec(out))
}

/// `str_synonyms`, which the list native stzenginestringsynonymslist calls (its items joined by NUL bytes, as the Zig answers them)
pub fn str_synonyms(h: Option<&StzString>) -> Option<StzString> {
    lookup(h, true)
}

/// `str_hypernyms`, which the list native stzenginestringhypernymslist calls (its items joined by NUL bytes, as the Zig answers them)
pub fn str_hypernyms(h: Option<&StzString>) -> Option<StzString> {
    lookup(h, false)
}

/// stzenginestringaresynonyms (ring_StringAreSynonyms)
///
/// 1 when `other`, ASCII-lowercased, is a synonym of the handle's word (ASCII-lowercased); 0 when not, for the null
/// handle, and for an empty `other`.
pub fn string_are_synonyms(h: Option<&StzString>, other: &[u8]) -> i32 {
    let Some(s) = h else { return 0 };
    if other.is_empty() {
        return 0;
    }
    let wn = wordnet();
    let key = lower_ascii(&s.slice());
    let ol = lower_ascii(other);
    let Some(csv) = wn.syn.get(key.as_slice()) else { return 0 };
    if csv.split(|&b| b == b',').any(|item| item == ol.as_slice()) { 1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(text: &str) -> StzString {
        StzString::from_vec(text.as_bytes().to_vec())
    }

    fn items(r: Option<StzString>) -> Vec<Vec<u8>> {
        let v = r.expect("a string").to_vec();
        if v.is_empty() { Vec::new() } else { v.split(|&b| b == 0).map(<[u8]>::to_vec).collect() }
    }

    // wordnet.zig: test "wordnet synonyms + hypernyms"
    #[test]
    fn wordnet_synonyms_and_hypernyms() {
        let s = st("car");
        let syn = str_synonyms(Some(&s)).expect("a string").to_vec();
        assert!(syn.windows(10).any(|w| w == b"automobile"));
        let hyp = str_hypernyms(Some(&s)).expect("a string").to_vec();
        assert!(hyp.windows(7).any(|w| w == b"vehicle"));
        assert_eq!(string_are_synonyms(Some(&s), b"auto"), 1);
        assert_eq!(string_are_synonyms(Some(&s), b"banana"), 0);
    }

    // the guard's scenes H37 and H38, from wordnet.txt line 19680 (car)
    #[test]
    fn car_by_its_line() {
        let syn = items(str_synonyms(Some(&st("CAR"))));
        assert_eq!(syn.len(), 10);
        assert_eq!(syn[0], b"auto");
        assert_eq!(syn[2], b"cable car");
        assert_eq!(syn[9], b"railway car");
        let hyp = items(str_hypernyms(Some(&st("Car"))));
        assert_eq!(hyp, vec![b"automotive vehicle".to_vec(), b"compartment".to_vec(), b"motor vehicle".to_vec(), b"wheeled vehicle".to_vec()]);
        assert_eq!(string_are_synonyms(Some(&st("car")), b"Cable Car"), 1);
        assert_eq!(string_are_synonyms(Some(&st("car")), b""), 0);
        assert_eq!(string_are_synonyms(Some(&st("car")), b"vehicle"), 0);
        assert_eq!(string_are_synonyms(None, b"auto"), 0);
        assert!(items(str_synonyms(None)).is_empty());
        assert!(items(str_synonyms(Some(&st("car ")))).is_empty());
        assert!(items(str_hypernyms(Some(&st(&"car".repeat(100))))).is_empty());
        assert!(wordnet().syn.len() + wordnet().hyp.len() > 140_000);
        let joined = |r: Option<StzString>| items(r).join(&b'|');
        assert_eq!(joined(str_synonyms(Some(&st("auto")))), b"automobile|car|machine|motorcar");
        assert_eq!(joined(str_synonyms(Some(&st("abaft")))), b"aft|astern");
        assert!(items(str_hypernyms(Some(&st("abaft")))).is_empty());
        assert!(items(str_synonyms(Some(&st("aalii")))).is_empty());
        assert_eq!(joined(str_hypernyms(Some(&st("aalii")))), b"tree");
        assert!(items(str_synonyms(Some(&st("zzzq")))).is_empty());
        assert_eq!(string_are_synonyms(Some(&st("car")), b"AUTO"), 1);
        assert_eq!(string_are_synonyms(Some(&st("CAR")), b"auto"), 1);
        assert_eq!(string_are_synonyms(Some(&st("car")), b"aut"), 0);
        assert_eq!(string_are_synonyms(Some(&st("car")), b"auto "), 0);
        assert_eq!(string_are_synonyms(Some(&st("")), b"auto"), 0);
        assert_eq!(string_are_synonyms(Some(&st("car")), "a".repeat(300).as_bytes()), 0);
    }
}
