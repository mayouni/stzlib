//! The decoder's embedding entry (IM7: a picture in the prompt), ported from neural_gen.zig lines 1564-1704 at stzlib
//! 9f08c4dec, over part D's generator state.
//!
//! A vision-language model's prompt is text, then a picture's rows, then text: the picture arrives as n_rows embeddings
//! of the decoder's width (vlm.rs makes them), read in place of n_rows tokens at the positions they would hold.
//! Everything after is ordinary generation: part D's gen_next, as for any prompt.
//!
//! Every function takes part D's state locked by its caller (D's lock first; the model's metadata, part C's, is read
//! under it). The Zig's prefillIds and resetTermination are part D's (decoder::prefill_ids,
//! session::reset_termination).
//!
//! Differences from the Zig column, by rule: a row count whose product with the width passes usize, and a width the
//! model states as negative, are a refusal (GEN_FORWARD_FAILED) where the Zig's overflow or cast stops the host.

use crate::part_d::session::{self, GEN_FORWARD_FAILED, GEN_NO_GENERATOR, GEN_OK, GEN_PROMPT_TOO_LONG};
use crate::part_d::state::{Gen, Prng};
use crate::part_d::{bpe, decoder, meta};

/// The model's embedding length as it states it (0 without a model, or when it does not state one).
fn arch_embd() -> i64 {
    meta::with(|f| meta::arch_int(f, ".embedding_length", 0)).unwrap_or(0)
}

/// embdWidth: the width of the loaded decoder's rows (0 when none is loaded): what a picture's rows must have.
pub fn embd_width() -> usize {
    usize::try_from(arch_embd().max(0)).unwrap_or(0)
}

/// What every start clears, then whether a generator is there and its tokenizer built.
fn begin(g: &mut Gen) -> bool {
    g.stream_active = false;
    g.last_error = GEN_OK;
    g.truncated = false;
    g.last_prompt_tokens = 0;
    session::reset_termination(g);
    if session::has_generator() == 0 || !bpe::build_bpe(g) {
        g.last_error = GEN_NO_GENERATOR;
        return false;
    }
    true
}

/// The stream ready for greedy generation: at most max_new tokens (64 for one below 1).
fn ready(g: &mut Gen, max_new: i32) {
    g.stream_max = usize::try_from(max_new).ok().filter(|&x| x > 0).unwrap_or(64);
    g.stream_n = 0;
    g.stream_temp = 0.0;
    g.stream_topp = 1.0;
    g.stream_topk = 0;
    g.prng = Prng::new(0);
}

/// `n` zero ids, the places the rows are read at; None when that memory cannot be had (the Zig's `catch return 0`).
fn zero_ids(n: usize) -> Option<Vec<i32>> {
    let mut v: Vec<i32> = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0);
    Some(v)
}

/// startWithRows: a fresh sequence of `before`, the picture's n_rows rows, then `after`; 1 when the stream is ready,
/// 0 with last_error set otherwise.
pub fn start_with_rows(g: &mut Gen, before: &[u8], rows: &[f32], n_rows: usize, after: &[u8], max_new: i32) -> i32 {
    if !begin(g) {
        return 0;
    }
    let Ok(n_embd) = usize::try_from(arch_embd()) else {
        g.last_error = GEN_FORWARD_FAILED;
        return 0;
    };
    if n_rows == 0 || n_rows.checked_mul(n_embd) != Some(rows.len()) {
        g.last_error = GEN_FORWARD_FAILED;
        return 0;
    }
    decoder::reset_kv(&mut g.st);
    let mut a: Vec<i32> = Vec::new();
    let mut b: Vec<i32> = Vec::new();
    bpe::encode(&g.st, before, &mut a);
    bpe::encode(&g.st, after, &mut b);
    // the text after the picture continues the sequence: no second BOS
    let skip = usize::from(g.st.add_bos && b.first() == Some(&g.st.bos));
    let tail = &b[skip..];
    g.last_prompt_tokens = a.len() + n_rows + tail.len();
    if g.last_prompt_tokens >= session::context_window(g) {
        g.last_error = GEN_PROMPT_TOO_LONG;
        return 0;
    }
    let Some(zeros) = zero_ids(n_rows) else { return 0 };
    if !decoder::prefill_ids(g, &a) || !decoder::forward_decode_x(g, &zeros, Some(rows)) || !decoder::prefill_ids(g, tail) {
        g.last_error = GEN_FORWARD_FAILED;
        return 0;
    }
    ready(g, max_new);
    g.stream_active = true;
    1
}

/// startWithSegments: a PAGE in the prompt (Granite-Docling): texts[0], block 0's rows, texts[1], ..., texts[n], every
/// block `per` rows of the decoder's width. The texts are encoded one by one. 1 when the stream is ready.
pub fn start_with_segments(g: &mut Gen, texts: &[&[u8]], rows: &[f32], per: usize, max_new: i32) -> i32 {
    if !begin(g) {
        return 0;
    }
    let n_embd = usize::try_from(arch_embd()).unwrap_or(0);
    let block = per.checked_mul(n_embd).unwrap_or(0);
    if per == 0 || n_embd == 0 || block == 0 || rows.len() % block != 0 || texts.len() != rows.len() / block + 1 {
        g.last_error = GEN_FORWARD_FAILED;
        return 0;
    }
    let n_blocks = texts.len() - 1;
    decoder::reset_kv(&mut g.st);
    let mut ids: Vec<Vec<i32>> = Vec::with_capacity(texts.len());
    let mut total = n_blocks * per;
    for (k, t) in texts.iter().enumerate() {
        let mut one: Vec<i32> = Vec::new();
        bpe::encode(&g.st, t, &mut one);
        // the text after a picture continues the sequence: no second BOS
        if k > 0 && g.st.add_bos && one.first() == Some(&g.st.bos) {
            one.remove(0);
        }
        total += one.len();
        ids.push(one);
    }
    g.last_prompt_tokens = total;
    if total >= session::context_window(g) {
        g.last_error = GEN_PROMPT_TOO_LONG;
        return 0;
    }
    let Some(zeros) = zero_ids(per) else { return 0 };
    for (k, one) in ids.iter().enumerate() {
        if !decoder::prefill_ids(g, one) {
            g.last_error = GEN_FORWARD_FAILED;
            return 0;
        }
        if k < n_blocks && !decoder::forward_decode_x(g, &zeros, Some(&rows[k * block..(k + 1) * block])) {
            g.last_error = GEN_FORWARD_FAILED;
            return 0;
        }
    }
    ready(g, max_new);
    g.show_controls = true;
    g.stream_active = true;
    1
}

/// feedToken: one given token read into the sequence (a guard's teacher forcing).
pub fn feed_token(g: &mut Gen, id: i32) -> bool {
    decoder::forward_decode(g, &[id])
}

/// lastLogits: the last position's logits after the latest forward.
pub fn last_logits(g: &Gen) -> &[f32] {
    &g.st.logits
}

/// The `n` most likely next tokens after the latest forward, best first: [id, logit] by logit descending, the lower
/// id first between equal logits, a NaN after every number.
pub fn top(g: &Gen, n: usize) -> Vec<(usize, f32)> {
    let lg = last_logits(g);
    let n = n.min(lg.len());
    let mut order: Vec<usize> = (0..lg.len()).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (lg[a], lg[b]);
        x.is_nan().cmp(&y.is_nan()).then_with(|| y.partial_cmp(&x).unwrap_or(std::cmp::Ordering::Equal)).then(a.cmp(&b))
    });
    order.truncate(n);
    order.into_iter().map(|i| (i, lg[i])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The order vlmtop answers in: logit descending, the lower id first between equal logits, a NaN last.
    #[test]
    fn the_top_order() {
        let mut g = crate::part_d::state::lock();
        let kept = std::mem::take(&mut g.st.logits);
        g.st.logits = vec![0.5, 2.0, f32::NAN, 2.0, f32::NEG_INFINITY, -1.0];
        let got = top(&g, 10);
        let ids: Vec<usize> = got.iter().map(|r| r.0).collect();
        assert_eq!(ids, [1, 3, 0, 5, 4, 2]);
        assert_eq!(top(&g, 2).len(), 2);
        assert!(top(&g, 0).is_empty());
        g.st.logits = kept;
    }
}
