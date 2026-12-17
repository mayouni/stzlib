//! Sampling, grammar-constrained decoding and the termination aids (neural_gen.zig lines 986-1253 and 1285-1435).
//!
//! SAMPLING. Temperature <= 0 is greedy (deterministic). Otherwise: logits / temperature -> top-k (at most 200) ->
//! softmax -> top-p nucleus -> a draw from the SEEDED generator (state.rs's Prng, Zig's DefaultPrng), so a given
//! prompt, options and seed are reproducible -- and draw the same tokens in both libraries: the candidates are sorted
//! by a stable sort, as Zig's std.mem.sort (a block sort) sorts them, and every sum runs in the Zig's order and type.
//!
//! GRAMMAR-CONSTRAINED DECODING. A token that would violate the grammar is never among the candidates: the machine of
//! part B (grammar.rs) is asked, for each candidate, whether its WHOLE piece can be emitted from where it stands (a
//! one-byte prefilter first), and end-of-generation is a candidate exactly when the grammar is satisfied. It
//! constrains SHAPE ONLY. The decoded piece of every token is kept once per model generation.
//!
//! THE TERMINATION AIDS, each off by default and each deterministic: a repeat penalty over what THIS generation wrote
//! (llama.cpp's rule), a stop once the same non-blank line -- or the same block of up to 16 lines -- has been written N
//! times running, and an end bias raising the end-of-generation logits while the grammar is satisfied. A line's hash is
//! Zig's Wyhash (part E's wyhash.rs), as the Zig keeps it.

use super::bpe;
use super::meta;
use super::state::{Gen, GenState, Prng};
use crate::grammar;
use crate::part_e::wyhash::Wyhash;
use std::cmp::Ordering;
use stz_zmath::ZigMath32;

/// One candidate token: its id and its logit (then its weight).
#[derive(Clone, Copy)]
pub struct Cand {
    pub id: i32,
    pub v: f32,
}

/// The rule's block length: a stop sees a block of up to this many lines repeated.
const STOP_PERIOD: usize = 16;

/// argmaxLogits: the first id of the largest logit (0 when none passes -3.4e38).
pub fn argmax_logits(st: &GenState) -> i32 {
    let mut best = 0usize;
    let mut bestv: f32 = -3.4e38;
    for (i, &v) in st.logits.iter().enumerate() {
        if v > bestv {
            bestv = v;
            best = i;
        }
    }
    i32::try_from(best).expect("a token id fits an i32")
}

/// isEog: an end-of-generation id.
pub fn is_eog(st: &GenState, id: i32) -> bool {
    st.eog.contains(&id)
}

/// Zig's candDesc as an ordering: a before b when a's value is larger; equal values keep their order (stable sort).
fn desc(a: &Cand, b: &Cand) -> Ordering {
    if a.v > b.v {
        Ordering::Less
    } else if b.v > a.v {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// sampleFrom: the draw over WHATEVER candidates it is handed (the grammar's survivors, or the whole vocabulary).
pub fn sample_from(prng: &mut Prng, cands: &mut [Cand], temp: f32, top_p: f32, top_k: i32) -> i32 {
    let n = cands.len();
    if n == 0 {
        return -1;
    }
    if temp <= 0.0 {
        let mut best = cands[0];
        for cd in &cands[1..] {
            if cd.v > best.v {
                best = *cd;
            }
        }
        return best.id;
    }
    cands.sort_by(desc);
    let mut k: usize = if top_k > 0 { usize::try_from(top_k).expect("a positive top_k").min(n) } else { n };
    if k > 200 {
        k = 200; // hard cap: the tail is numerically irrelevant
    }
    // softmax over the kept candidates, the temperature applied
    let maxv = cands[0].v;
    let mut sum: f32 = 0.0;
    for c in cands.iter_mut().take(k) {
        let e = ((c.v - maxv) / temp).zexp();
        c.v = e;
        sum += e;
    }
    if sum <= 0.0 {
        return cands[0].id;
    }
    // top-p nucleus: the smallest prefix whose mass reaches top_p
    let mut kept = k;
    if top_p > 0.0 && top_p < 1.0 {
        let mut acc: f32 = 0.0;
        for (i, c) in cands.iter().enumerate().take(k) {
            acc += c.v / sum;
            if acc >= top_p {
                kept = i + 1;
                break;
            }
        }
    }
    let mut ksum: f32 = 0.0;
    for c in cands.iter().take(kept) {
        ksum += c.v;
    }
    let r = prng.float_f32() * ksum;
    let mut acc2: f32 = 0.0;
    for c in cands.iter().take(kept) {
        acc2 += c.v;
        if r <= acc2 {
            return c.id;
        }
    }
    cands[kept - 1].id
}

/// sampleId: the next token from the logits in place.
pub fn sample_id(g: &mut Gen, temp: f32, top_p: f32, top_k: i32) -> i32 {
    if temp <= 0.0 {
        return argmax_logits(&g.st);
    }
    let n = g.st.logits.len();
    if n == 0 {
        return -1;
    }
    let mut cands: Vec<Cand> = Vec::new();
    if cands.try_reserve_exact(n).is_err() {
        return argmax_logits(&g.st);
    }
    for (i, &v) in g.st.logits.iter().enumerate() {
        cands.push(Cand { id: i32::try_from(i).expect("a token id fits an i32"), v });
    }
    sample_from(&mut g.prng, &mut cands, temp, top_p, top_k)
}

// ---- grammar-constrained decoding --------------------------------------------------------------------------------------

/// buildPieces: every token's decoded bytes, once per model generation. False when there is no tokenizer.
pub fn build_pieces(g: &mut Gen) -> bool {
    if !bpe::build_bpe(g) {
        return false;
    }
    let generation = meta::generation();
    if g.pieces_ready && g.pieces_gen == generation {
        return true;
    }
    let mut buf: Vec<u8> = Vec::new();
    let mut off: Vec<u32> = Vec::with_capacity(g.st.n_vocab + 1);
    let mut one: Vec<u8> = Vec::new();
    for i in 0..g.st.n_vocab {
        off.push(u32::try_from(buf.len()).expect("the pieces fit a u32 offset (the Zig's @intCast)"));
        one.clear();
        bpe::decode_into(g, &[i32::try_from(i).expect("a token id fits an i32")], &mut one);
        buf.extend_from_slice(&one);
    }
    off.push(u32::try_from(buf.len()).expect("the pieces fit a u32 offset (the Zig's @intCast)"));
    g.piece_buf = buf;
    g.piece_off = off;
    g.pieces_gen = generation;
    g.pieces_ready = true;
    true
}

/// tokenPiece: a token's decoded bytes (empty for a control token, or when the pieces are not built).
pub fn token_piece(g: &Gen, id: usize) -> &[u8] {
    if !g.pieces_ready || id + 1 >= g.piece_off.len() {
        return &[];
    }
    let a = usize::try_from(g.piece_off[id]).expect("a u32 fits a usize");
    let b = usize::try_from(g.piece_off[id + 1]).expect("a u32 fits a usize");
    &g.piece_buf[a..b]
}

/// sampleIdConstrained: the draw over the tokens the grammar admits, end-of-generation among them exactly when the
/// grammar is satisfied. -1 when it admits none (and the grammar is marked stalled).
pub fn sample_id_constrained(g: &mut Gen, temp: f32, top_p: f32, top_k: i32) -> i32 {
    let n = g.st.logits.len().min(g.st.n_vocab);
    if n == 0 {
        return -1;
    }
    let mut cands: Vec<Cand> = Vec::new();
    if cands.try_reserve_exact(n + 8).is_err() {
        return -1;
    }
    let limit = n + 8;
    let mut seen = 0usize;
    let kept;
    {
        let mut m = grammar::machine();
        let mask = m.first_byte_mask();
        let can_end = m.can_end() != 0;
        for i in 0..n {
            let pc = token_piece(g, i);
            if pc.is_empty() {
                continue; // a control token: never text, judged below
            }
            seen += 1;
            let b = pc[0];
            if mask[usize::from(b >> 3)] & (1u8 << (b & 7)) == 0 {
                continue;
            }
            if !m.can_accept_bytes(pc) {
                continue;
            }
            cands.push(Cand { id: i32::try_from(i).expect("a token id fits an i32"), v: g.st.logits[i] });
        }
        kept = cands.len();
        // End-of-generation is legal exactly when the grammar is SATISFIED: the model may not stop mid-structure
        if can_end {
            for &e in &g.st.eog {
                let ei = usize::try_from(e).expect("an end-of-generation id is not negative (the Zig's @intCast)");
                if ei >= g.st.logits.len() {
                    continue;
                }
                if cands.len() >= limit {
                    break;
                }
                cands.push(Cand { id: e, v: g.st.logits[ei] + g.end_bias });
            }
        }
    }
    g.gram_seen += seen;
    g.gram_masked += seen - kept;
    if cands.is_empty() {
        // not a silent truncation: the grammar admitted nothing here, and grammarstalled says so
        g.gram_stalled = true;
        return -1;
    }
    sample_from(&mut g.prng, &mut cands, temp, top_p, top_k)
}

// ---- the termination aids ----------------------------------------------------------------------------------------------

/// applyRepeatPenalty: each distinct token of the last rep_last_n this generation produced has its logit divided by
/// the penalty (multiplied, when negative).
pub fn apply_repeat_penalty(g: &mut Gen) {
    let n_vocab = g.st.logits.len();
    if n_vocab == 0 || g.hist.is_empty() {
        return;
    }
    if g.seen.len() != n_vocab {
        g.seen.clear();
        g.seen.resize(n_vocab, 0);
    }
    let from = g.hist.len().saturating_sub(g.rep_last_n);
    for k in from..g.hist.len() {
        let Ok(i) = usize::try_from(g.hist[k]) else {
            continue;
        };
        if i >= n_vocab || g.seen[i] != 0 {
            continue;
        }
        g.seen[i] = 1;
        let v = g.st.logits[i];
        g.st.logits[i] = if v > 0.0 { v / g.rep_penalty } else { v * g.rep_penalty };
    }
    for k in from..g.hist.len() {
        if let Ok(i) = usize::try_from(g.hist[k])
            && i < n_vocab
        {
            g.seen[i] = 0;
        }
    }
}

/// trimmedLine: a line without its blanks, tabs and carriage returns at either end.
fn trimmed_line(line: &[u8]) -> &[u8] {
    let blank = |b: &u8| *b == b' ' || *b == b'\t' || *b == b'\r';
    let start = line.iter().position(|b| !blank(b)).unwrap_or(line.len());
    let end = line.iter().rposition(|b| !blank(b)).map_or(start, |i| i + 1);
    &line[start..end.max(start)]
}

/// noteLineForCycle: a finished line's hash kept; the stop fires when the last k*N lines are N copies of the last k,
/// for any block of k <= 16 lines.
fn note_line_for_cycle(g: &mut Gen, line: &[u8]) {
    let keep = STOP_PERIOD * g.stop_repeat;
    if g.line_hashes.len() >= keep && keep > 0 {
        g.line_hashes.remove(0);
    }
    g.line_hashes.push(Wyhash::hash(0x5107, line));
    let h = &g.line_hashes;
    for k in 1..=STOP_PERIOD {
        let need = k * g.stop_repeat;
        if h.len() < need {
            break;
        }
        let tail = &h[h.len() - need..];
        if (k..need).all(|i| tail[i] == tail[i - k]) {
            g.stopped_on_repeat = true;
            return;
        }
    }
}

/// trackLines: the text of one emitted token fed to the repeated-line detector.
pub fn track_lines(g: &mut Gen, piece: &[u8]) {
    for &b in piece {
        if b != b'\n' {
            g.line_cur.push(b);
            continue;
        }
        let cur = trimmed_line(&g.line_cur).to_vec();
        if !cur.is_empty() {
            if cur.as_slice() == trimmed_line(&g.line_prev) {
                g.line_run += 1;
            } else {
                g.line_prev.clear();
                g.line_prev.extend_from_slice(&cur);
                g.line_run = 1;
            }
            if g.stop_repeat > 0 && g.line_run >= g.stop_repeat {
                g.stopped_on_repeat = true;
            }
            if g.stop_repeat > 0 {
                note_line_for_cycle(g, &cur);
            }
        }
        g.line_cur.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Greedy picks the first largest; a draw with top_k 1 is greedy whatever the seed.
    #[test]
    fn greedy_and_top_k_one() {
        let mut p = Prng::new(7);
        let mut c = vec![Cand { id: 0, v: 1.0 }, Cand { id: 1, v: 3.0 }, Cand { id: 2, v: 3.0 }];
        assert_eq!(sample_from(&mut p, &mut c.clone(), 0.0, 1.0, 0), 1);
        assert_eq!(sample_from(&mut p, &mut c, 0.8, 1.0, 1), 1);
    }

    #[test]
    fn a_line_is_trimmed_of_blanks_tabs_and_returns() {
        assert_eq!(trimmed_line(b" \tab c\r "), b"ab c");
        assert_eq!(trimmed_line(b"  "), b"");
        assert_eq!(trimmed_line(b""), b"");
    }
}
