//! SPM-style BPE (tokenizer.ggml.model = "gemma4", GEMMA4-01): neural_gen.zig's `spmWord`, `spmSegment` and
//! `spmDecodeInto` at stzlib 9f08c4dec -- llama.cpp's llm_tokenizer_bpe with LLAMA_VOCAB_PRE_TYPE_GEMMA4 (b12283).
//! Spaces become U+2581, no space is prepended, the text splits only into runs of newlines and runs of everything
//! else, and each run merges its characters pair by pair, lowest merge rank first (leftmost on a tie), on a priority
//! queue with stale pairs skipped. A piece the vocabulary does not hold is written as its bytes, each the token
//! "<0xXX>".
//!
//! The vocabulary is the caller's (the tokenizer maps part D builds): `token` answers a piece's id, `merge_rank` the
//! rank of the merge "left right" (the two pieces joined by one space).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Clone, Copy)]
struct Sym {
    start: usize,
    n: usize,
    prev: isize,
    next: isize,
}

/// spmUtf8Len: the length a lead byte announces (a byte that announces none is one).
fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >> 5 == 0b110 {
        2
    } else if b >> 4 == 0b1110 {
        3
    } else if b >> 3 == 0b11110 {
        4
    } else {
        1
    }
}

fn idx(i: usize) -> isize {
    isize::try_from(i).expect("a symbol index")
}

/// A queued pair, ordered as the Zig's queue pops it: rank, then the left index.
type Pair = Reverse<(i32, usize, usize, usize)>;

fn push(q: &mut BinaryHeap<Pair>, word: &[u8], s: &[Sym], l: isize, r: isize, merge_rank: &dyn Fn(&[u8]) -> Option<i32>) {
    let (Ok(li), Ok(ri)) = (usize::try_from(l), usize::try_from(r)) else { return };
    let mut key = Vec::with_capacity(s[li].n + 1 + s[ri].n);
    key.extend_from_slice(&word[s[li].start..s[li].start + s[li].n]);
    key.push(b' ');
    key.extend_from_slice(&word[s[ri].start..s[ri].start + s[ri].n]);
    if let Some(rank) = merge_rank(&key) {
        q.push(Reverse((rank, li, ri, s[li].n + s[ri].n)));
    }
}

/// One run's ids, appended to `out`.
pub fn spm_word(word: &[u8], merge_rank: &dyn Fn(&[u8]) -> Option<i32>, token: &dyn Fn(&[u8]) -> Option<i32>, out: &mut Vec<i32>) {
    if word.is_empty() {
        return;
    }
    let mut s: Vec<Sym> = Vec::new();
    let mut off = 0;
    while off < word.len() {
        let n = (word.len() - off).min(utf8_len(word[off]));
        let i = idx(s.len());
        s.push(Sym { start: off, n, prev: i - 1, next: if off + n == word.len() { -1 } else { i + 1 } });
        off += n;
    }
    let mut q: BinaryHeap<Pair> = BinaryHeap::new();
    for i in 1..s.len() {
        push(&mut q, word, &s, idx(i - 1), idx(i), merge_rank);
    }
    while let Some(Reverse((_, left, right, len))) = q.pop() {
        // stale: either side was merged away, or grew, since this pair was queued
        if s[left].n == 0 || s[right].n == 0 {
            continue;
        }
        if s[left].next != idx(right) || s[left].n + s[right].n != len {
            continue;
        }
        s[left].n += s[right].n;
        s[right].n = 0;
        s[left].next = s[right].next;
        if let Ok(nx) = usize::try_from(s[right].next) {
            s[nx].prev = idx(left);
        }
        let (lp, ln) = (s[left].prev, s[left].next);
        push(&mut q, word, &s, lp, idx(left), merge_rank);
        push(&mut q, word, &s, idx(left), ln, merge_rank);
    }
    // the pieces, in order; a piece the vocabulary lacks becomes its bytes as <0xXX>
    let mut at: isize = 0;
    while let Ok(a) = usize::try_from(at) {
        let sym = s[a];
        at = sym.next;
        if sym.n == 0 {
            continue;
        }
        let piece = &word[sym.start..sym.start + sym.n];
        if let Some(id) = token(piece) {
            out.push(id);
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            for &ch in piece {
                let bt = [b'<', b'0', b'x', HEX[usize::from(ch >> 4)], HEX[usize::from(ch & 15)], b'>'];
                if let Some(id) = token(&bt) {
                    out.push(id);
                }
            }
        }
    }
}

/// The text's ids: spaces as U+2581, cut into runs of newlines and runs of the rest; a run of newlines the vocabulary
/// holds whole is that token.
pub fn spm_segment(text: &[u8], merge_rank: &dyn Fn(&[u8]) -> Option<i32>, token: &dyn Fn(&[u8]) -> Option<i32>, out: &mut Vec<i32>) {
    let mut t: Vec<u8> = Vec::with_capacity(text.len());
    for &b in text {
        if b == b' ' {
            t.extend_from_slice("\u{2581}".as_bytes());
        } else {
            t.push(b);
        }
    }
    let mut i = 0;
    while i < t.len() {
        let start = i;
        let nl = t[i] == b'\n';
        while i < t.len() && (t[i] == b'\n') == nl {
            i += 1;
        }
        let run = &t[start..i];
        if nl {
            if let Some(id) = token(run) {
                out.push(id);
                continue;
            }
        }
        spm_word(run, merge_rank, token, out);
    }
}

/// One SPM token's text: "<0xXX>" is that byte (a malformed one is kept as written), U+2581 is a space.
pub fn spm_decode_into(s: &[u8], out: &mut Vec<u8>) {
    if s.len() == 6 && s[0] == b'<' && s[1] == b'0' && s[2] == b'x' && s[5] == b'>' {
        match std::str::from_utf8(&s[3..5]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(v) => out.push(v),
            None => out.extend_from_slice(s),
        }
        return;
    }
    let mut k = 0;
    while k < s.len() {
        if k + 3 <= s.len() && s[k] == 0xE2 && s[k + 1] == 0x96 && s[k + 2] == 0x81 {
            out.push(b' ');
            k += 3;
        } else {
            out.push(s[k]);
            k += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Vocab {
        tok: HashMap<Vec<u8>, i32>,
        merges: HashMap<Vec<u8>, i32>,
    }

    impl Vocab {
        fn new(toks: &[&str], merges: &[&str]) -> Vocab {
            let tok = toks.iter().enumerate().map(|(i, t)| (t.as_bytes().to_vec(), i32::try_from(i).unwrap())).collect();
            let merges = merges.iter().enumerate().map(|(i, m)| (m.as_bytes().to_vec(), i32::try_from(i).unwrap())).collect();
            Vocab { tok, merges }
        }
        fn ids(&self, text: &str) -> Vec<i32> {
            let mut out = Vec::new();
            spm_segment(text.as_bytes(), &|k| self.merges.get(k).copied(), &|k| self.tok.get(k).copied(), &mut out);
            out
        }
    }

    #[test]
    fn merges_lowest_rank_first_and_leftmost_on_a_tie() {
        // tokens: 0 a, 1 b, 2 ab, 3 bb, 4 abb, 5 \u{2581}, 6 \u{2581}a, 7 \n\n, 8 <0x7A>
        let v = Vocab::new(
            &["a", "b", "ab", "bb", "abb", "\u{2581}", "\u{2581}a", "\n\n", "<0x7A>"],
            &["a b", "ab b", "b b", "\u{2581} a"],
        );
        // abb: "a b" (rank 0) first, then "ab b" (rank 1)
        assert_eq!(v.ids("abb"), vec![4]);
        // bbb: two "b b" pairs of one rank: the left one merges, the third b stays
        assert_eq!(v.ids("bbb"), vec![3, 1]);
        // a space is U+2581 and merges with the a after it
        assert_eq!(v.ids("b a"), vec![1, 6]);
        // a run of newlines the vocabulary holds is one token; a byte it lacks goes as <0xXX>, or nothing
        assert_eq!(v.ids("a\n\nz"), vec![0, 7, 8]);
        assert_eq!(v.ids("q"), Vec::<i32>::new());
    }

    #[test]
    fn decoding_a_token() {
        let mut o = Vec::new();
        spm_decode_into(b"<0x41>", &mut o);
        spm_decode_into("\u{2581}hi\u{2581}".as_bytes(), &mut o);
        spm_decode_into(b"<0xZZ>", &mut o);
        assert_eq!(o, b"A hi <0xZZ>");
    }
}
