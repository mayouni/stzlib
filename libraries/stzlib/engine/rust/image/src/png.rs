//! The engine's one PNG encoder, ported from engine/src/png_encode.zig (stzlib 9f08c4dec): RGBA8 rows in, PNG bytes
//! out, over the vendored zlib. It counts the colours first: 256 or fewer go INDEXED (exactly, with a tRNS chunk when
//! any alpha is below 255), more go RGB when every alpha is 255, RGBA otherwise. Indexed rows choose their filter by
//! PNG's minimum-sum-of-absolute-differences rule; RGB and RGBA rows take Paeth. One IDAT.

use crate::ffi;
use crate::image::try_vec;
use std::ffi::{c_uint, c_ulong};

fn be32(buf: &mut [u8], v: u32) {
    buf[..4].copy_from_slice(&v.to_be_bytes());
}

/// One chunk at `pos` of `out`: length, type, data, CRC of type and data; the position after it.
fn chunk(out: &mut [u8], pos: usize, typ: &[u8; 4], data: &[u8]) -> Option<usize> {
    be32(&mut out[pos..], u32::try_from(data.len()).ok()?);
    out[pos + 4..pos + 8].copy_from_slice(typ);
    out[pos + 8..pos + 8 + data.len()].copy_from_slice(data);
    let n = c_uint::try_from(4 + data.len()).ok()?;
    // SAFETY: crc32 reads `n` bytes from the pointer, which are the 4 type bytes and the data just written into `out`;
    // crc32(0, NULL, 0) is zlib's documented initial value.
    let crc = unsafe {
        let c0 = ffi::crc32(0, std::ptr::null(), 0);
        ffi::crc32(c0, out[pos + 4..].as_ptr(), n)
    };
    be32(&mut out[pos + 8 + data.len()..], u32::try_from(crc).ok()?);
    Some(pos + 12 + data.len())
}

/// One filtered byte: the cost pass and the write pass share it.
fn filter_byte(ft: u8, cur: u8, a: u8, b: u8, ul: u8) -> u8 {
    match ft {
        0 => cur,
        1 => cur.wrapping_sub(a),
        2 => cur.wrapping_sub(b),
        3 => cur.wrapping_sub(u8::try_from((u16::from(a) + u16::from(b)) / 2).unwrap_or(0)),
        _ => {
            let p: i16 = i16::from(a) + i16::from(b) - i16::from(ul);
            let pa = (p - i16::from(a)).abs();
            let pb = (p - i16::from(b)).abs();
            let pc = (p - i16::from(ul)).abs();
            let pr = if pa <= pb && pa <= pc {
                a
            } else if pb <= pc {
                b
            } else {
                ul
            };
            cur.wrapping_sub(pr)
        }
    }
}

/// Sum of absolute signed differences of a row filtered by `ft`.
fn filter_cost(ft: u8, src: &[u8], prev: &[u8], bpp: usize) -> u64 {
    let mut s: u64 = 0;
    for (i, &cur) in src.iter().enumerate() {
        let a = if i >= bpp { src[i - bpp] } else { 0 };
        let b = prev[i];
        let ul = if i >= bpp { prev[i - bpp] } else { 0 };
        let v = i16::from(filter_byte(ft, cur, a, b, ul).cast_signed());
        s += u64::from(v.unsigned_abs());
    }
    s
}

fn apply_filter(ft: u8, src: &[u8], prev: &[u8], bpp: usize, dst: &mut [u8]) {
    for (i, &cur) in src.iter().enumerate() {
        let a = if i >= bpp { src[i - bpp] } else { 0 };
        let b = prev[i];
        let ul = if i >= bpp { prev[i - bpp] } else { 0 };
        dst[i] = filter_byte(ft, cur, a, b, ul);
    }
}

/// Filters every row of `src` (h rows of row_bytes) into `raw`: the filter byte, then the filtered row.
fn filter_rows(src: &[u8], h: usize, row_bytes: usize, bpp: usize, raw: &mut [u8]) -> Option<()> {
    let zero = try_vec(row_bytes, 0u8)?;
    for y in 0..h {
        let cur = &src[y * row_bytes..(y + 1) * row_bytes];
        let prev = if y == 0 { &zero[..] } else { &src[(y - 1) * row_bytes..y * row_bytes] };
        let mut best_ft: u8 = 4;
        if bpp == 1 {
            let mut best_cost = u64::MAX;
            for ft in 0..5u8 {
                let cost = filter_cost(ft, cur, prev, bpp);
                if cost < best_cost {
                    best_cost = cost;
                    best_ft = ft;
                }
            }
        }
        let at = y * (row_bytes + 1);
        raw[at] = best_ft;
        apply_filter(best_ft, cur, prev, bpp, &mut raw[at + 1..at + 1 + row_bytes]);
    }
    Some(())
}

/// RGBA8 tight rows -> PNG bytes at zlib level `level` (1..9; anything else is 1). None for a size of 0, a buffer of the
/// wrong length, or memory that runs out.
pub fn encode(w: u32, h: u32, rgba: &[u8], level: i32) -> Option<Vec<u8>> {
    if w == 0 || h == 0 {
        return None;
    }
    let wu = usize::try_from(w).ok()?;
    let hu = usize::try_from(h).ok()?;
    let row_bytes = wu.checked_mul(4)?;
    if rgba.len() != row_bytes.checked_mul(hu)? {
        return None;
    }
    let lvl = if !(1..=9).contains(&level) { 1 } else { level };

    // the colours, up to 257
    let mut pal = [0u32; 256];
    let mut npal: usize = 0;
    let mut over = false;
    for px in rgba.chunks_exact(4) {
        let key = u32::from_be_bytes([px[0], px[1], px[2], px[3]]);
        if pal[..npal].contains(&key) {
            continue;
        }
        if npal == 256 {
            over = true;
            break;
        }
        pal[npal] = key;
        npal += 1;
    }
    // whether the alpha carries anything, when the colours went past 256
    let mut opaque_all = true;
    if over {
        opaque_all = rgba.chunks_exact(4).all(|p| p[3] == 255);
    }

    let mut ihdr = [0u8; 13];
    be32(&mut ihdr[0..4], w);
    be32(&mut ihdr[4..8], h);
    ihdr[8] = 8;
    let mut plte = [0u8; 768];
    let mut trns = [0u8; 256];
    let mut plte_len: usize = 0;
    let mut trns_len: usize = 0;

    let raw: Vec<u8> = if !over {
        ihdr[9] = 3;
        let idx_row = wu;
        let mut flat = try_vec(idx_row.checked_mul(hu)?, 0u8)?;
        for (i, px) in rgba.chunks_exact(4).enumerate() {
            let key = u32::from_be_bytes([px[0], px[1], px[2], px[3]]);
            let k = pal[..npal].iter().position(|&q| q == key).unwrap_or(npal);
            flat[i] = u8::try_from(k).ok()?;
        }
        let mut any_alpha = false;
        for k in 0..npal {
            let b = pal[k].to_be_bytes();
            plte[k * 3] = b[0];
            plte[k * 3 + 1] = b[1];
            plte[k * 3 + 2] = b[2];
            trns[k] = b[3];
            if trns[k] != 255 {
                any_alpha = true;
            }
        }
        plte_len = npal * 3;
        trns_len = if any_alpha { npal } else { 0 };
        let mut raw = try_vec((idx_row + 1).checked_mul(hu)?, 0u8)?;
        filter_rows(&flat, hu, idx_row, 1, &mut raw)?;
        raw
    } else if opaque_all {
        ihdr[9] = 2;
        let rgb_row = wu.checked_mul(3)?;
        let mut flat = try_vec(rgb_row.checked_mul(hu)?, 0u8)?;
        for (i, px) in rgba.chunks_exact(4).enumerate() {
            flat[i * 3] = px[0];
            flat[i * 3 + 1] = px[1];
            flat[i * 3 + 2] = px[2];
        }
        let mut raw = try_vec((rgb_row + 1).checked_mul(hu)?, 0u8)?;
        filter_rows(&flat, hu, rgb_row, 3, &mut raw)?;
        raw
    } else {
        ihdr[9] = 6;
        let mut raw = try_vec((row_bytes + 1).checked_mul(hu)?, 0u8)?;
        filter_rows(rgba, hu, row_bytes, 4, &mut raw)?;
        raw
    };

    let raw_len = c_ulong::try_from(raw.len()).ok()?;
    // SAFETY: compressBound only computes from its argument.
    let bound = unsafe { ffi::compressBound(raw_len) };
    let mut comp = try_vec(usize::try_from(bound).ok()?, 0u8)?;
    let mut clen: c_ulong = bound;
    // SAFETY: `comp` holds `bound` bytes, which `clen` says; `raw` holds `raw_len` bytes; zlib writes at most clen
    // bytes and sets clen to the count written.
    let rc = unsafe { ffi::compress2(comp.as_mut_ptr(), &raw mut clen, raw.as_ptr(), raw_len, lvl) };
    if rc != ffi::Z_OK {
        return None;
    }
    let clen = usize::try_from(clen).ok()?;
    comp.truncate(clen);

    let mut total: usize = 8 + (12 + 13) + (12 + clen) + 12;
    if plte_len > 0 {
        total += 12 + plte_len;
    }
    if trns_len > 0 {
        total += 12 + trns_len;
    }
    let mut out = try_vec(total, 0u8)?;
    out[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']);
    let mut pos = 8;
    pos = chunk(&mut out, pos, b"IHDR", &ihdr)?;
    if plte_len > 0 {
        pos = chunk(&mut out, pos, b"PLTE", &plte[..plte_len])?;
    }
    if trns_len > 0 {
        pos = chunk(&mut out, pos, b"tRNS", &trns[..trns_len])?;
    }
    pos = chunk(&mut out, pos, b"IDAT", &comp)?;
    pos = chunk(&mut out, pos, b"IEND", &[])?;
    if pos != total {
        return None;
    }
    Some(out)
}
