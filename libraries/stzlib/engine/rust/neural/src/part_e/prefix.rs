//! The read prompt kept on disk (RADAR-SNAPSHOT-PREFIXKV-01): neural_gen.zig's `neural_gen_prefix_save` and
//! `neural_gen_prefix_load`, lines 2414-2517 at stzlib 9f08c4dec. The file's format and the checks a load makes are in
//! prefix_file.rs; this writes the cache of the model in place into one, and puts one back.
//!
//! THE ANSWER IS THE SAME, BIT FOR BIT: a position's K and V depend only on the tokens before it (causal attention), and
//! a token's numbers do not depend on how many tokens were read with it (part D's pad_kv), so the logits after a
//! restored prefix are the logits a full read gives. An LFM3 model keeps a convolution's state the format does not
//! hold: its prefix is kept in memory only.
//!
//! Differences from the Zig: a path is taken whole (the Zig's C string ends at a zero byte) and must be UTF-8 to name a
//! file (as the Zig's on Windows); a file is read with its memory allocated fallibly.

use super::arch;
use super::prefix_file::{self, PX_GPU_ROWS, PX_NOTHING, PX_OK, PX_OTHER_SHAPE, PX_UNREADABLE};
use super::slots::path_of;
use super::state::EState;
use crate::part_c;
use crate::part_d::state::Gen;
use crate::part_d::{bpe, decoder, session};
use std::io::{Read, Write};
use stz_ggml::ffi as g;

/// A layer's cache tensor's data, by address.
fn data(addr: usize) -> *mut f32 {
    let t: *mut g::GgmlTensor = std::ptr::with_exposed_provenance_mut(addr);
    // SAFETY: a live f32 tensor of the cache's pool (part D's lock is held by the caller).
    unsafe { (*t).data.cast::<f32>() }
}

/// The bytes of `n` floats at `at` of a cache tensor.
///
/// # Safety
/// `p + at .. p + at + n` is inside the tensor.
unsafe fn floats<'a>(p: *mut f32, at: usize, n: usize) -> &'a [u8] {
    // SAFETY: as this function's contract says; f32 has no invalid bit pattern and u8 no alignment.
    unsafe { std::slice::from_raw_parts(p.add(at).cast::<u8>(), n * 4) }
}

/// neural_gen_prefix_save: write the first n tokens the cache holds (n <= 0: all of them), keyed by the model's SHA-256
/// and shapes. 1 written; 0 with the status saying why.
pub fn save(e: &mut EState, g: &mut Gen, path: &[u8], n_c: i32) -> i32 {
    e.prefix_status = PX_NOTHING;
    let Some(hex) = part_c::model_hex() else {
        return 0;
    };
    let st = &g.st;
    if st.kvctx.is_none() || st.n_past == 0 || st.kv_ids.len() < st.n_past {
        return 0;
    }
    if !st.cv.is_empty() {
        return 0; // a convolution's state is not in the file format (LFM3): in-memory reuse only
    }
    if st.kv_gpu {
        e.prefix_status = PX_GPU_ROWS;
        return 0;
    }
    let n = match usize::try_from(n_c) {
        Ok(k) if k > 0 => k.min(st.n_past),
        _ => st.n_past,
    };
    if st.kv_ids[..n].iter().any(|&t| t < 0) {
        return 0; // picture rows have no token to key them by
    }
    let layers = st.kt.len();
    let [kv, hd] = st.kv_shape;
    let cap = st.cap;
    e.prefix_status = PX_UNREADABLE;
    let head = [layers, kv, hd, n].map(|v| u32::try_from(v).ok());
    let [Some(l32), Some(kv32), Some(hd32), Some(n32)] = head else {
        return 0;
    };
    let Some(p) = path_of(path) else {
        return 0;
    };
    let Ok(f) = std::fs::File::create(p) else {
        return 0;
    };
    let mut w = std::io::BufWriter::with_capacity(65536, f);
    let mut ok = w.write_all(&prefix_file::header(&hex, l32, kv32, hd32, n32)).is_ok();
    for &t in &st.kv_ids[..n] {
        ok = ok && w.write_all(&t.to_le_bytes()).is_ok();
    }
    for l in 0..layers {
        let (k, v) = (data(st.kt[l]), data(st.vt[l]));
        for gi in 0..kv {
            // SAFETY: K is [hd, cap, kv]: kv head gi's first n positions are hd * n floats from hd * cap * gi.
            ok = ok && w.write_all(unsafe { floats(k, prefix_file::k_rows_at(hd, cap, gi), hd * n) }).is_ok();
        }
        for gi in 0..kv {
            for d in 0..hd {
                // SAFETY: V is [cap, hd, kv]: head dimension d of kv head gi holds cap floats from cap * (d + hd * gi).
                ok = ok && w.write_all(unsafe { floats(v, prefix_file::v_row_at(hd, cap, gi, d), n) }).is_ok();
            }
        }
    }
    if !ok || w.flush().is_err() {
        return 0;
    }
    e.prefix_status = PX_OK;
    1
}

/// A file's bytes, of at most 4 GiB (the Zig's readFileAlloc limit), with its memory allocated fallibly.
fn read_file(path: &[u8]) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(path_of(path)?).ok()?;
    let len = f.metadata().ok()?.len();
    if len > 1 << 32 {
        return None;
    }
    let mut bytes: Vec<u8> = Vec::new();
    bytes.try_reserve_exact(usize::try_from(len).ok()?).ok()?;
    f.read_to_end(&mut bytes).ok()?;
    if bytes.len() > 1 << 32 {
        return None;
    }
    Some(bytes)
}

/// neural_gen_prefix_load: put a saved prefix back into the cache -- refused, with a status, unless it was written for
/// THIS model file (its SHA-256), with this model's cache shape, is exactly the size its header says, and holds token
/// ids of the vocabulary and finite numbers only. The tokens restored, 0 on a refusal.
pub fn load(e: &mut EState, g: &mut Gen, path: &[u8]) -> i32 {
    e.prefix_status = PX_UNREADABLE;
    if session::has_generator() == 0 || !bpe::build_bpe(g) {
        return 0;
    }
    let Some(hex) = part_c::model_hex() else {
        return 0;
    };
    e.prefix_status = PX_OTHER_SHAPE;
    if arch::is_lfm3() {
        return 0; // its convolution state is not in the file format
    }
    e.prefix_status = PX_UNREADABLE;
    let Some(shape) = arch::model_kv_shape() else {
        return 0;
    };
    let Some(bytes) = read_file(path) else {
        return 0;
    };
    let checked = match prefix_file::check(&bytes, &hex, shape, g.st.n_vocab, session::context_window(g)) {
        Ok(c) => c,
        Err(status) => {
            e.prefix_status = status;
            return 0;
        }
    };
    let [layers, kv, hd] = shape;
    let n = checked.n;
    decoder::reset_kv(&mut g.st);
    e.prefix_status = PX_UNREADABLE;
    if !decoder::ensure_kv(&mut g.st, layers, kv, hd, decoder::pad_kv(n)) {
        return 0;
    }
    let cap = g.st.cap;
    let mut src = bytes[checked.data_at..].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
    let mut take = |p: *mut f32, at: usize, len: usize| {
        // SAFETY: a row of a cache tensor ensure_kv sized for cap >= n positions (the K and V offsets of save).
        let dst = unsafe { std::slice::from_raw_parts_mut(p.add(at), len) };
        for x in dst {
            *x = src.next().unwrap_or(0.0);
        }
    };
    for l in 0..layers {
        let (k, v) = (data(g.st.kt[l]), data(g.st.vt[l]));
        for gi in 0..kv {
            take(k, prefix_file::k_rows_at(hd, cap, gi), hd * n);
        }
        for gi in 0..kv {
            for d in 0..hd {
                take(v, prefix_file::v_row_at(hd, cap, gi, d), n);
            }
        }
    }
    g.st.n_past = n;
    g.st.kv_ids = checked.ids;
    e.prefix_status = PX_OK;
    i32::try_from(n).expect("n is below the context window, an i32")
}

#[cfg(test)]
mod tests {
    use super::prefix_file::{self, HEAD, MAGIC};

    #[test]
    fn the_header_is_what_a_load_checks() {
        let hex = [b'a'; 64];
        let h = prefix_file::header(&hex, 2, 1, 4, 3);
        assert_eq!(h.len(), HEAD);
        assert_eq!(&h[..8], MAGIC);
        assert_eq!(&h[84..88], &3u32.to_le_bytes());
    }
}
