//! The kept-prefix file (RADAR-SNAPSHOT-PREFIXKV-01): the format neural_gen.zig's `neural_gen_prefix_save` writes and
//! the checks `neural_gen_prefix_load` makes before it puts anything back, at stzlib 9f08c4dec, in their order.
//!
//! A file is "STZKV001", the model file's SHA-256 as 64 hex characters, four u32 (little-endian: layers with a cache,
//! kv heads, head width, tokens n), the n token ids as i32, then per layer the K rows (per kv head, hd * n floats) and
//! the V rows (per kv head and per head dimension, n floats), every float an f32. A file is model data: it is refused,
//! with a status, unless it was written for THIS model, with this cache shape, is exactly the size its header says,
//! and holds token ids of the vocabulary and finite numbers only.

/// The statuses neural_gen_prefix_status answers.
pub const PX_OK: i32 = 0;
pub const PX_UNREADABLE: i32 = 1;
pub const PX_NOT_PREFIX: i32 = 2;
pub const PX_OTHER_MODEL: i32 = 3;
pub const PX_OTHER_SHAPE: i32 = 4;
pub const PX_SIZE: i32 = 5;
pub const PX_VALUES: i32 = 6;
pub const PX_NOTHING: i32 = 7;
/// the GPU hook computed rows of it: a file would carry another arithmetic's numbers
pub const PX_GPU_ROWS: i32 = 8;

pub const MAGIC: &[u8; 8] = b"STZKV001";
/// The header's length: the magic, the 64 hex characters, the four u32.
pub const HEAD: usize = 8 + 64 + 16;

/// The header of a file of `n` tokens for a model whose SHA-256 is `hex`.
pub fn header(hex: &[u8], layers: u32, kv: u32, hd: u32, n: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(HEAD);
    h.extend_from_slice(MAGIC);
    h.extend_from_slice(hex);
    for v in [layers, kv, hd, n] {
        h.extend_from_slice(&v.to_le_bytes());
    }
    h
}

/// A file that passed every check: its token ids, and where its floats begin.
#[derive(Debug, PartialEq)]
pub struct Checked {
    pub ids: Vec<i32>,
    pub data_at: usize,
    pub n: usize,
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The load's checks, in the Zig's order: the magic and a whole header (NOT_PREFIX), this model's SHA-256
/// (OTHER_MODEL), this model's cache shape [layers, kv heads, head width] (OTHER_SHAPE), 0 < n < the context window
/// and the exact size (SIZE), then token ids within the vocabulary and finite floats (VALUES).
pub fn check(bytes: &[u8], hex: &[u8], shape: [usize; 3], n_vocab: usize, context_window: usize) -> Result<Checked, i32> {
    if bytes.len() < HEAD || &bytes[..8] != MAGIC {
        return Err(PX_NOT_PREFIX);
    }
    if &bytes[8..72] != hex {
        return Err(PX_OTHER_MODEL);
    }
    let dims = [u32_at(bytes, 72), u32_at(bytes, 76), u32_at(bytes, 80)];
    let n = usize::try_from(u32_at(bytes, 84)).map_err(|_| PX_SIZE)?;
    for (d, s) in dims.iter().zip(shape) {
        if usize::try_from(*d).ok() != Some(s) {
            return Err(PX_OTHER_SHAPE);
        }
    }
    if n == 0 || n >= context_window {
        return Err(PX_SIZE);
    }
    let [layers, kv, hd] = shape;
    let want = kv
        .checked_mul(hd)
        .and_then(|x| x.checked_mul(n))
        .and_then(|x| x.checked_mul(8))
        .and_then(|per_layer| per_layer.checked_mul(layers))
        .and_then(|rows| rows.checked_add(HEAD + 4 * n));
    if want != Some(bytes.len()) {
        return Err(PX_SIZE);
    }
    let mut ids = Vec::with_capacity(n);
    for i in 0..n {
        let at = HEAD + 4 * i;
        let t = i32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        if t < 0 || usize::try_from(t).map_or(true, |u| u >= n_vocab) {
            return Err(PX_VALUES);
        }
        ids.push(t);
    }
    let data_at = HEAD + 4 * n;
    if bytes[data_at..].chunks_exact(4).any(|c| !f32::from_le_bytes([c[0], c[1], c[2], c[3]]).is_finite()) {
        return Err(PX_VALUES);
    }
    Ok(Checked { ids, data_at, n })
}

/// Where kv head g's K rows begin in a layer's K tensor of `cap` positions (floats): hd * cap * g.
pub fn k_rows_at(hd: usize, cap: usize, g: usize) -> usize {
    hd * cap * g
}

/// Where head dimension d of kv head g begins in a layer's V tensor (floats): cap * (d + hd * g).
pub fn v_row_at(hd: usize, cap: usize, g: usize, d: usize) -> usize {
    cap * (d + hd * g)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &[u8; 64] = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn file(n: u32, ids: &[i32], floats: usize, bad: Option<f32>) -> Vec<u8> {
        let mut f = header(HEX, 2, 1, 2, n);
        for t in ids {
            f.extend_from_slice(&t.to_le_bytes());
        }
        for i in 0..floats {
            let x = if i == floats - 1 { bad.unwrap_or(0.5) } else { 0.5 };
            f.extend_from_slice(&x.to_le_bytes());
        }
        f
    }

    #[test]
    fn the_checks_in_order() {
        // 2 layers, 1 kv head, width 2, 3 tokens: 2 * 1 * 2 * 3 * 2 = 24 floats
        let good = file(3, &[1, 2, 3], 24, None);
        assert_eq!(check(&good, HEX, [2, 1, 2], 10, 100), Ok(Checked { ids: vec![1, 2, 3], data_at: HEAD + 12, n: 3 }));
        assert_eq!(check(&good[..HEAD - 1], HEX, [2, 1, 2], 10, 100), Err(PX_NOT_PREFIX));
        let mut other = good.clone();
        other[0] = b'X';
        assert_eq!(check(&other, HEX, [2, 1, 2], 10, 100), Err(PX_NOT_PREFIX));
        let mut hex2 = *HEX;
        hex2[0] = b'f';
        assert_eq!(check(&good, &hex2, [2, 1, 2], 10, 100), Err(PX_OTHER_MODEL));
        assert_eq!(check(&good, HEX, [2, 2, 2], 10, 100), Err(PX_OTHER_SHAPE));
        assert_eq!(check(&good, HEX, [2, 1, 2], 10, 3), Err(PX_SIZE));
        assert_eq!(check(&good[..good.len() - 1], HEX, [2, 1, 2], 10, 100), Err(PX_SIZE));
        assert_eq!(check(&file(0, &[], 0, None), HEX, [2, 1, 2], 10, 100), Err(PX_SIZE));
        assert_eq!(check(&good, HEX, [2, 1, 2], 3, 100), Err(PX_VALUES));
        assert_eq!(check(&file(3, &[1, -1, 3], 24, None), HEX, [2, 1, 2], 10, 100), Err(PX_VALUES));
        assert_eq!(check(&file(3, &[1, 2, 3], 24, Some(f32::NAN)), HEX, [2, 1, 2], 10, 100), Err(PX_VALUES));
        assert_eq!(check(&file(3, &[1, 2, 3], 24, Some(f32::INFINITY)), HEX, [2, 1, 2], 10, 100), Err(PX_VALUES));
        assert_eq!((k_rows_at(64, 512, 2), v_row_at(64, 512, 1, 3)), (65536, 512 * 67));
    }
}
