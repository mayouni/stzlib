//! Approximate matching (part H of STRING-SPLIT-01): Levenshtein, Hamming, Jaro, Jaro-Winkler and Jaccard, and a greedy
//! edit-distance clustering for fuzzy deduplication. Codepoint by codepoint, except Jaccard (sets of bytes).
//!
//! Ported from `engine/src/string/fuzzy.zig` (stzlib 9f08c4dec), with the bridges ring_StringLevenshtein,
//! ring_StringHammingDistance, ring_StringJaro, ring_StringJaroWinkler, ring_StringJaccardSimilarity and
//! ring_StringEditCluster, which hand the handles through. Jaro and Jaro-Winkler answer the similarity times 1000,
//! truncated; Jaccard a percentage, truncated.
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * Levenshtein reads every codepoint: the Zig decodes at most 4096 of each text into fixed buffers and answers the
//!   distance of those prefixes;
//! * Jaro (and Jaro-Winkler through it) reads every codepoint: the Zig decodes at most 1024 of each text, while its
//!   match window still comes from the whole counts, and answers a figure of those prefixes;
//! * a text that is not UTF-8 (which no StzString holds) is decoded as the Zig decodes it, except that Jaro pads the
//!   codepoints its count expects and its walk did not find with a value no codepoint has, where the Zig reads
//!   undefined memory.

use crate::core::{StzFindResult, StzString, casefold_alloc, decode_codepoint, split_nul, utf8_codepoint_count, utf8_seq_len};

/// Every codepoint of the bytes, decoded as the Zig decodes them (a byte that leads nothing counts as one).
fn codepoints(b: &[u8]) -> Vec<i32> {
    let mut out = Vec::new();
    let mut i: usize = 0;
    while i < b.len() {
        let cl = utf8_seq_len(b[i]).unwrap_or(1);
        out.push(decode_codepoint(b, i, cl));
        i += cl;
    }
    out
}

fn as_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// Zig's @floatFromInt of a count.
fn f64_of(n: usize) -> f64 {
    let x = u32::try_from(n).unwrap_or(u32::MAX);
    f64::from(x)
}

/// Zig's @intFromFloat of a similarity in 0 .. 1000: its whole part.
fn whole(x: f64) -> i32 {
    stz_seam::exact_i64(x.trunc()).and_then(|v| i32::try_from(v).ok()).unwrap_or(0)
}

/// stzenginestringlevenshteindistance (ring_StringLevenshtein)
pub fn string_levenshtein(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    let (Some(s1), Some(s2)) = (h1, h2) else { return 0 };
    let cp1 = codepoints(&s1.to_vec());
    let cp2 = codepoints(&s2.to_vec());
    let (len1, len2) = (cp1.len(), cp2.len());
    if len1 == 0 {
        return as_i32(len2);
    }
    if len2 == 0 {
        return as_i32(len1);
    }
    // two rows
    let mut prev: Vec<usize> = (0..=len2).collect();
    let mut curr: Vec<usize> = vec![0; len2 + 1];
    for r in 0..len1 {
        curr[0] = r + 1;
        for c in 0..len2 {
            let cost = usize::from(cp1[r] != cp2[c]);
            let del = prev[c + 1] + 1;
            let ins = curr[c] + 1;
            let sub = prev[c] + cost;
            curr[c + 1] = del.min(ins.min(sub));
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    as_i32(prev[len2])
}

/// stzenginestringhammingdistance (ring_StringHammingDistance)
pub fn string_hamming_distance(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    let (Some(s1), Some(s2)) = (h1, h2) else { return -1 };
    let src1 = s1.to_vec();
    let src2 = s2.to_vec();
    let mut off1: usize = 0;
    let mut off2: usize = 0;
    let mut dist: i32 = 0;
    while off1 < src1.len() && off2 < src2.len() {
        let (Some(len1), Some(len2)) = (utf8_seq_len(src1[off1]), utf8_seq_len(src2[off2])) else { break };
        if off1 + len1 > src1.len() || off2 + len2 > src2.len() {
            break;
        }
        if len1 != len2 || src1[off1..off1 + len1] != src2[off2..off2 + len2] {
            dist += 1;
        }
        off1 += len1;
        off2 += len2;
    }
    // remaining codepoints on one side: the lengths differ
    if off1 < src1.len() || off2 < src2.len() {
        return -1;
    }
    dist
}

/// The codepoints Jaro reads: as many as the count says, padded with a value no codepoint has.
fn jaro_codepoints(b: &[u8], count: usize) -> Vec<i32> {
    let mut cps = codepoints(b);
    cps.resize(count, i32::MIN);
    cps
}

/// stzenginestringjaro (ring_StringJaro)
pub fn string_jaro(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    let (Some(s1), Some(s2)) = (h1, h2) else { return 0 };
    let a = s1.to_vec();
    let b = s2.to_vec();
    if a.is_empty() && b.is_empty() {
        return 1000; // identical empty texts
    }
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let len_a = utf8_codepoint_count(&a);
    let len_b = utf8_codepoint_count(&b);
    if len_a == 0 || len_b == 0 {
        return 0;
    }
    // the match window
    let max_len = len_a.max(len_b);
    let match_dist = if max_len > 1 { max_len / 2 - 1 } else { 0 };
    let cps_a = jaro_codepoints(&a, len_a);
    let cps_b = jaro_codepoints(&b, len_b);
    let (ca, cb) = (len_a, len_b);
    let mut matched_a = vec![false; ca];
    let mut matched_b = vec![false; cb];
    let mut matches: usize = 0;
    for i in 0..ca {
        let lo = i.saturating_sub(match_dist);
        let hi = (i + match_dist + 1).min(cb);
        for j in lo..hi {
            if !matched_b[j] && cps_a[i] == cps_b[j] {
                matched_a[i] = true;
                matched_b[j] = true;
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0;
    }
    // transpositions
    let mut transpositions: usize = 0;
    let mut k: usize = 0;
    for i in 0..ca {
        if matched_a[i] {
            while k < cb && !matched_b[k] {
                k += 1;
            }
            if k < cb && cps_a[i] != cps_b[k] {
                transpositions += 1;
            }
            k += 1;
        }
    }
    // Jaro = (m/|a| + m/|b| + (m - t/2)/m) / 3, with t/2 an integer division as the Zig divides
    let m_f = f64_of(matches);
    let la_f = f64_of(ca);
    let lb_f = f64_of(cb);
    let t_f = f64_of(transpositions / 2);
    let jaro_val = (m_f / la_f + m_f / lb_f + (m_f - t_f) / m_f) / 3.0;
    whole(jaro_val * 1000.0)
}

/// stzenginestringjarowinkler (ring_StringJaroWinkler)
pub fn string_jaro_winkler(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    let jaro = string_jaro(h1, h2);
    if jaro == 0 {
        return 0;
    }
    let jaro_f = f64::from(jaro) / 1000.0;
    let (Some(s1), Some(s2)) = (h1, h2) else { return jaro };
    let a = s1.to_vec();
    let b = s2.to_vec();
    // the common prefix, up to 4 codepoints
    let mut prefix: u32 = 0;
    let mut pa: usize = 0;
    let mut pb: usize = 0;
    while prefix < 4 && pa < a.len() && pb < b.len() {
        let (Some(la), Some(lb)) = (utf8_seq_len(a[pa]), utf8_seq_len(b[pb])) else { break };
        if la != lb {
            break;
        }
        if pa + la > a.len() || pb + lb > b.len() || a[pa..pa + la] != b[pb..pb + lb] {
            break;
        }
        pa += la;
        pb += lb;
        prefix += 1;
    }
    let p_f = f64::from(prefix);
    let jw = jaro_f + p_f * 0.1 * (1.0 - jaro_f);
    whole(jw * 1000.0)
}

/// stzenginestringjaccardsimilarity (ring_StringJaccardSimilarity)
pub fn string_jaccard_similarity(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    let (Some(s1), Some(s2)) = (h1, h2) else { return 0 };
    // the sets of bytes
    let mut set1 = [false; 256];
    let mut set2 = [false; 256];
    for c in s1.to_vec() {
        set1[usize::from(c)] = true;
    }
    for c in s2.to_vec() {
        set2[usize::from(c)] = true;
    }
    let mut intersection: u32 = 0;
    let mut union_count: u32 = 0;
    for i in 0..256 {
        if set1[i] || set2[i] {
            union_count += 1;
        }
        if set1[i] && set2[i] {
            intersection += 1;
        }
    }
    if union_count == 0 {
        return 100; // both empty: identical
    }
    i32::try_from((intersection * 100) / union_count).unwrap_or(0)
}

/// Codepoint Levenshtein of two byte texts, two rows; answers the length gap at once when it already passes `cap`.
fn edit_dist_cp_capped(a: &[u8], b: &[u8], cap: usize) -> usize {
    let ca = codepoints(a);
    let cb = codepoints(b);
    let (n, m) = (ca.len(), cb.len());
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let gap = n.abs_diff(m);
    if gap > cap {
        return gap; // cannot be within cap
    }
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut curr: Vec<usize> = vec![0; m + 1];
    for i in 1..=n {
        curr[0] = i;
        for j in 1..=m {
            let cost = usize::from(ca[i - 1] != cb[j - 1]);
            let del = prev[j] + 1;
            let ins = curr[j - 1] + 1;
            let sub = prev[j - 1] + cost;
            curr[j] = del.min(ins).min(sub);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[m]
}

/// stzenginestringeditcluster (ring_StringEditCluster)
pub fn string_edit_cluster(h: Option<&StzString>, thr: i32, cs: i32) -> Option<StzFindResult> {
    let mut r = StzFindResult::new();
    let Some(s) = h else { return Some(r) };
    let src = s.to_vec();
    let cap = usize::try_from(thr).unwrap_or(0);
    // each item is compared with the representative of every cluster so far, in order; the first within the threshold
    // takes it, else it starts a cluster of its own
    let mut reps: Vec<Vec<u8>> = Vec::new();
    for item in split_nul(&src) {
        let cmp: Vec<u8> = if cs == 0 { casefold_alloc(item).unwrap_or_else(|| item.to_vec()) } else { item.to_vec() };
        let mut assigned: Option<usize> = None;
        for (k, rep) in reps.iter().enumerate() {
            if edit_dist_cp_capped(&cmp, rep, cap) <= cap {
                assigned = Some(k + 1);
                break;
            }
        }
        let cluster = match assigned {
            Some(k) => k,
            None => {
                reps.push(cmp);
                reps.len()
            }
        };
        r.positions.push(i64::try_from(cluster).unwrap_or(i64::MAX));
    }
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    #[test]
    fn levenshtein() {
        assert_eq!(string_levenshtein(Some(&s("kitten")), Some(&s("sitting"))), 3);
        assert_eq!(string_levenshtein(Some(&s("hello")), Some(&s("hello"))), 0);
        assert_eq!(string_levenshtein(None, Some(&s("a"))), 0);
    }

    #[test]
    fn hamming() {
        assert_eq!(string_hamming_distance(Some(&s("karolin")), Some(&s("kathrin"))), 3);
        assert_eq!(string_hamming_distance(Some(&s("abc")), Some(&s("abcd"))), -1);
    }

    #[test]
    fn jaro_and_winkler() {
        assert_eq!(string_jaro(Some(&s("hello")), Some(&s("hello"))), 1000);
        let j = string_jaro(Some(&s("martha")), Some(&s("marhta")));
        let jw = string_jaro_winkler(Some(&s("martha")), Some(&s("marhta")));
        assert!(jw >= j);
        // m = 6, t = 2 (t/2 = 1): (1 + 1 + 5/6) / 3 = 0.9444..., 944; with prefix 3: 0.944 + 0.3 * 0.056 = 0.9608, 960
        assert_eq!(j, 944);
        assert_eq!(jw, 960);
    }

    #[test]
    fn jaccard() {
        assert_eq!(string_jaccard_similarity(Some(&s("abc")), Some(&s("abc"))), 100);
        assert_eq!(string_jaccard_similarity(Some(&s("")), Some(&s(""))), 100);
    }

    #[test]
    fn edit_cluster() {
        let src = s("apple\0appel\0banana\0Apple");
        let r = string_edit_cluster(Some(&src), 2, 1).unwrap();
        assert_eq!(r.positions, vec![1, 1, 2, 1]);
    }
}
