//! TextRank (part H of STRING-SPLIT-01; Mihalcea and Tarau 2004): PageRank over a text, model-free and deterministic.
//! Keywords: the nodes are content words, an edge joins two words within a window of 4; extractive summary: the nodes
//! are sentences, an edge weighs their shared words. The stopwords are textutil's.
//!
//! Ported from `engine/src/string/textrank.zig` (stzlib 9f08c4dec), with the list natives of the keywords and the
//! summary (native.rs). PageRank sums each node's incoming weights in the order of the nodes they come from, as the
//! Zig does; the `@log` of the summary's weights is Zig's compiler_rt `log` (a port of musl's), written out here, so
//! the weights are the Zig's to the last bit.
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * a word is lowercased whatever its length (textutil.rs says why); the Zig keeps a word of more than 256 bytes as
//!   written, so two spellings of such a word are two nodes there.

use crate::core::StzString;
use crate::textutil::{is_stopword_lower, lower_ascii, zig_fixed};
use crate::word_break::{SentenceIter, WordIter};
use std::collections::{BTreeMap, HashMap, HashSet};

const DAMPING: f64 = 0.85;
const ITERATIONS: usize = 40;
/// the co-occurrence window of the keywords
const WINDOW: usize = 4;

/// compiler_rt's `log` (lib/compiler_rt/log.zig, a port of musl's), which Zig's `@log` of an f64 calls.
fn zlog(x_: f64) -> f64 {
    const LN2_HI: f64 = 6.931_471_803_691_238_164_90e-01;
    const LN2_LO: f64 = 1.908_214_929_270_587_700_02e-10;
    const LG1: f64 = 6.666_666_666_666_735_130e-01;
    const LG2: f64 = 3.999_999_999_940_941_908e-01;
    const LG3: f64 = 2.857_142_874_366_239_149e-01;
    const LG4: f64 = 2.222_219_843_214_978_396e-01;
    const LG5: f64 = 1.818_357_216_161_805_012e-01;
    const LG6: f64 = 1.531_383_769_920_937_332e-01;
    const LG7: f64 = 1.479_819_860_511_658_591e-01;
    let hi32 = |bits: u64| u32::try_from(bits >> 32).unwrap_or(0);
    let mut x = x_;
    let mut ix: u64 = x.to_bits();
    let mut hx: u32 = hi32(ix);
    let mut k: i32 = 0;
    if hx < 0x0010_0000 || hx >> 31 != 0 {
        if ix << 1 == 0 {
            return f64::NEG_INFINITY;
        }
        if hx >> 31 != 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= 18_014_398_509_481_984.0; // 0x1p54
        hx = hi32(x.to_bits());
    } else if hx >= 0x7FF0_0000 {
        return x;
    } else if hx == 0x3FF0_0000 && ix << 32 == 0 {
        return 0.0;
    }
    hx = hx.wrapping_add(0x3FF0_0000 - 0x3FE6_A09E);
    k += i32::try_from(hx >> 20).unwrap_or(0) - 0x3FF;
    hx = (hx & 0x000F_FFFF) + 0x3FE6_A09E;
    ix = (u64::from(hx) << 32) | (ix & 0xFFFF_FFFF);
    x = f64::from_bits(ix);
    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    let dk = f64::from(k);
    s * (hfsq + r) + dk * LN2_LO - hfsq + f + dk * LN2_HI
}

/// Zig's @floatFromInt of a count.
fn f64_of(n: usize) -> f64 {
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// Weighted PageRank: adj[j] holds j's neighbours and weights, wsum[j] their total. Each node's incoming
/// contributions are added in the order of j, whatever the order of a neighbour list.
fn page_rank(adj: &[Vec<(usize, f64)>], wsum: &[f64]) -> Vec<f64> {
    let n = adj.len();
    let base = 1.0 - DAMPING;
    let mut score = vec![1.0f64; n];
    let mut next = vec![0.0f64; n];
    for _ in 0..ITERATIONS {
        next.iter_mut().for_each(|v| *v = base);
        for j in 0..n {
            if wsum[j] == 0.0 {
                continue;
            }
            let contrib = DAMPING * score[j] / wsum[j];
            for &(k, w) in &adj[j] {
                next[k] += contrib * w;
            }
        }
        std::mem::swap(&mut score, &mut next);
    }
    score
}

/// The node ids, the best score first; stable, so ties keep their first appearance.
fn ranked(score: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..score.len()).collect();
    order.sort_by(|&a, &b| score[b].partial_cmp(&score[a]).unwrap_or(std::cmp::Ordering::Equal));
    order
}

fn limit_of(n_top: i32, n: usize) -> usize {
    if n_top <= 0 { n } else { usize::try_from(n_top).unwrap_or(0).min(n) }
}

/// `str_textrank_keywords`, which the list native stzenginestringtextrankkeywordslist calls (its items joined by NUL bytes, as the Zig answers them)
///
/// Each item is "word\x01score", the word as it first appears, the score with 4 decimals, the best first.
pub fn str_textrank_keywords(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let src = s.to_vec();
    // the content words: a node per lowercased word, the sequence of nodes in reading order
    let mut vocab: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut reps: Vec<&[u8]> = Vec::new();
    let mut seq: Vec<usize> = Vec::new();
    for sp in WordIter::new(&src) {
        let w = &src[sp.start..sp.end];
        let key = lower_ascii(w);
        if is_stopword_lower(&key) || key.len() < 2 {
            continue;
        }
        let id = match vocab.get(&key) {
            Some(&id) => id,
            None => {
                let id = reps.len();
                vocab.insert(key, id);
                reps.push(w);
                id
            }
        };
        seq.push(id);
    }
    let nn = reps.len();
    if nn == 0 {
        return Some(StzString::new());
    }
    // the graph: an edge of weight 1 for each co-occurrence within the window, both ways
    let mut edges: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); nn];
    for (i, &a) in seq.iter().enumerate() {
        let end = (i + WINDOW).min(seq.len());
        for &b in &seq[i + 1..end] {
            if a == b {
                continue;
            }
            *edges[a].entry(b).or_insert(0.0) += 1.0;
            *edges[b].entry(a).or_insert(0.0) += 1.0;
        }
    }
    // every weight is a whole number, so each total is exact in any order
    let wsum: Vec<f64> = edges.iter().map(|e| e.values().sum()).collect();
    let adj: Vec<Vec<(usize, f64)>> = edges.into_iter().map(|e| e.into_iter().collect()).collect();
    let score = page_rank(&adj, &wsum);
    let order = ranked(&score);
    let mut out: Vec<u8> = Vec::new();
    for (i, &id) in order.iter().take(limit_of(n, nn)).enumerate() {
        if i > 0 {
            out.push(0);
        }
        out.extend_from_slice(reps[id]);
        out.push(1);
        out.extend_from_slice(zig_fixed(score[id], 4).as_bytes());
    }
    Some(StzString::from_vec(out))
}

fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'
}

/// `str_summarize`, which the list native stzenginestringsummarizelist calls (its items joined by NUL bytes, as the Zig answers them)
///
/// The n most central sentences (all when n <= 0), each trimmed of blanks, in reading order.
pub fn str_summarize(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let src = s.to_vec();
    // the sentences, trimmed, each with its set of content-word keys
    let mut sents: Vec<(usize, usize, HashSet<Vec<u8>>)> = Vec::new();
    for span in SentenceIter::new(&src) {
        let mut a = span.start;
        let mut b = span.end;
        while a < b && is_blank(src[a]) {
            a += 1;
        }
        while b > a && is_blank(src[b - 1]) {
            b -= 1;
        }
        if b <= a {
            continue;
        }
        let mut words: HashSet<Vec<u8>> = HashSet::new();
        for wp in WordIter::new(&src[a..b]) {
            let key = lower_ascii(&src[a + wp.start..a + wp.end]);
            if is_stopword_lower(&key) || key.len() < 2 {
                continue;
            }
            words.insert(key);
        }
        sents.push((a, b, words));
    }
    let nn = sents.len();
    if nn == 0 {
        return Some(StzString::new());
    }
    if nn == 1 {
        return Some(StzString::from_vec(src[sents[0].0..sents[0].1].to_vec()));
    }
    // the similarity graph: shared words / (log(|Si| + 1) + log(|Sj| + 1))
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nn];
    let mut wsum = vec![0.0f64; nn];
    for i in 0..nn {
        let li = sents[i].2.len();
        if li == 0 {
            continue;
        }
        for j in i + 1..nn {
            let lj = sents[j].2.len();
            if lj == 0 {
                continue;
            }
            let common = sents[i].2.iter().filter(|k| sents[j].2.contains(*k)).count();
            if common == 0 {
                continue;
            }
            let denom = zlog(f64_of(li) + 1.0) + zlog(f64_of(lj) + 1.0);
            if denom <= 0.0 {
                continue;
            }
            let w = f64_of(common) / denom;
            adj[i].push((j, w));
            adj[j].push((i, w));
            wsum[i] += w;
            wsum[j] += w;
        }
    }
    let score = page_rank(&adj, &wsum);
    let order = ranked(&score);
    let mut pick = vec![false; nn];
    for &i in order.iter().take(limit_of(n, nn)) {
        pick[i] = true;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut first = true;
    for (i, (a, b, _)) in sents.iter().enumerate() {
        if !pick[i] {
            continue;
        }
        if !first {
            out.push(0);
        }
        out.extend_from_slice(&src[*a..*b]);
        first = false;
    }
    Some(StzString::from_vec(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textrank_keywords_and_summary_run() {
        let txt = "Natural language processing enables computers to understand human language. Machine learning models power modern natural language processing. Language models learn patterns from large text corpora. These models improve many language tasks.";
        let s = StzString::from_vec(txt.as_bytes().to_vec());
        let kw = str_textrank_keywords(Some(&s), 3).unwrap();
        assert!(!kw.to_vec().is_empty());
        let sm = str_summarize(Some(&s), 2).unwrap();
        assert!(!sm.to_vec().is_empty());
    }

    #[test]
    fn zlog_is_the_natural_log() {
        assert_eq!(zlog(1.0), 0.0);
        assert!((zlog(2.0) - std::f64::consts::LN_2).abs() < 1e-15);
    }
}
