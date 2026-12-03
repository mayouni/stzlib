//! The engine's PNG encoder: engine/src/png_encode.zig at stzlib 9f08c4dec (RGBA8 in, PNG bytes out, over the vendored
//! zlib), as stz_gpu carries it -- with the statistic `pngLastStat` reads -- part B of GPU-SPLIT-01.
//!
//! Lossless, and exact: the colours are counted first, stopping at 257. 256 or fewer go INDEXED (colour type 3, every
//! pixel keeping its own colour, a tRNS chunk when any alpha is below 255); more go RGB (type 2) when every alpha is
//! 255, RGBA (type 6) otherwise. Indexed rows choose their filter by PNG's minimum sum of absolute differences; RGB and
//! RGBA rows take Paeth. One IDAT, zlib level 1 unless 1 to 9 is asked.
//!
//! The Zig's file-level `last_stat` is a static Mutex here, written on every encode that succeeds. Where the Zig stops
//! the host -- w * 4 * h past a size, more than 4 GiB of rows for zlib's 32-bit lengths -- this answers BadArg or
//! TooLarge, which the bridge answers as the empty text the Zig gives every other failure.

use crate::ffi_b;
use std::ffi::{c_int, c_uint, c_ulong};
use std::sync::Mutex;

/// What the encoder saw and what it decided.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PngStat {
    /// distinct RGBA values, or 257 meaning "more than 256"
    pub colors: u32,
    /// 3 indexed, 2 RGB, 6 RGBA
    pub color_type: u8,
    pub bytes: u32,
    /// how many rows chose each filter, 0..4
    pub filters: [u32; 5],
}

static LAST_STAT: Mutex<PngStat> = Mutex::new(PngStat { colors: 0, color_type: 6, bytes: 0, filters: [0; 5] });

/// The statistic of the last encode that succeeded (colours 0, type 6, 0 bytes before the first).
pub fn png_last_stat() -> PngStat {
    *LAST_STAT.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, PartialEq)]
pub enum PngError {
    BadArg,
    OutOfMemory,
    DeflateFailed,
    TooLarge,
}

fn buffer(n: usize) -> Result<Vec<u8>, PngError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| PngError::OutOfMemory)?;
    v.resize(n, 0);
    Ok(v)
}

fn be32(buf: &mut [u8], v: u32) {
    buf[..4].copy_from_slice(&v.to_be_bytes());
}

/// One chunk at `pos`: length, type, data, then the CRC of type and data; the position after it.
fn png_chunk(out: &mut [u8], pos: usize, typ: &[u8; 4], data: &[u8]) -> Result<usize, PngError> {
    be32(&mut out[pos..], u32::try_from(data.len()).map_err(|_| PngError::TooLarge)?);
    out[pos + 4..pos + 8].copy_from_slice(typ);
    out[pos + 8..pos + 8 + data.len()].copy_from_slice(data);
    let n = c_uint::try_from(4 + data.len()).map_err(|_| PngError::TooLarge)?;
    // SAFETY: crc32(0, NULL, 0) is zlib's documented initial value; then it reads n bytes at the pointer, the 4 type
    // bytes and the data just written into `out`.
    let crc = unsafe {
        let c0 = ffi_b::crc32(0, std::ptr::null(), 0);
        ffi_b::crc32(c0, out[pos + 4..].as_ptr(), n)
    };
    be32(&mut out[pos + 8 + data.len()..], u32::try_from(crc).map_err(|_| PngError::TooLarge)?);
    Ok(pos + 12 + data.len())
}

/// One filtered byte: the cost pass and the write pass share this one definition.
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

/// Sum of absolute signed differences, PNG's own filter heuristic, without materialising the candidate row.
fn filter_cost_of(ft: u8, src: &[u8], prev: &[u8], bpp: usize) -> u64 {
    let mut s: u64 = 0;
    for (i, &cur) in src.iter().enumerate() {
        let a = if i >= bpp { src[i - bpp] } else { 0 };
        let b = prev[i];
        let ul = if i >= bpp { prev[i - bpp] } else { 0 };
        let v = i16::from(i8::from_ne_bytes([filter_byte(ft, cur, a, b, ul)]));
        s += u64::from(v.unsigned_abs());
    }
    s
}

/// `src` filtered by `ft` into `dst`, given the previous raw row.
fn apply_filter(ft: u8, src: &[u8], prev: &[u8], bpp: usize, dst: &mut [u8]) {
    for (i, &cur) in src.iter().enumerate() {
        let a = if i >= bpp { src[i - bpp] } else { 0 };
        let b = prev[i];
        let ul = if i >= bpp { prev[i - bpp] } else { 0 };
        dst[i] = filter_byte(ft, cur, a, b, ul);
    }
}

/// Every row of `src` (h rows of row_bytes) filtered into `raw` (filter byte, then the row): indexed rows (bpp 1) try
/// the five filters and keep the cheapest, the first of equals; RGB and RGBA rows take Paeth.
fn filter_rows(src: &[u8], h: usize, row_bytes: usize, bpp: usize, raw: &mut [u8], counts: &mut [u32; 5]) -> Result<(), PngError> {
    let zero = buffer(row_bytes)?;
    for y in 0..h {
        let cur = &src[y * row_bytes..(y + 1) * row_bytes];
        let prev = if y == 0 { &zero[..] } else { &src[(y - 1) * row_bytes..y * row_bytes] };
        let mut best_ft: u8 = 4;
        if bpp == 1 {
            let mut best_cost = u64::MAX;
            for ft in 0..5u8 {
                let cost = filter_cost_of(ft, cur, prev, bpp);
                if cost < best_cost {
                    best_cost = cost;
                    best_ft = ft;
                }
            }
        }
        let at = y * (row_bytes + 1);
        raw[at] = best_ft;
        apply_filter(best_ft, cur, prev, bpp, &mut raw[at + 1..at + 1 + row_bytes]);
        counts[usize::from(best_ft)] += 1;
    }
    Ok(())
}

fn key_at(rgba: &[u8], px: usize) -> u32 {
    (u32::from(rgba[px]) << 24) | (u32::from(rgba[px + 1]) << 16) | (u32::from(rgba[px + 2]) << 8) | u32::from(rgba[px + 3])
}

/// RGBA8 tight rows to PNG bytes.
pub fn png_encode(w: u32, h: u32, rgba: &[u8], level: i32) -> Result<Vec<u8>, PngError> {
    if w == 0 || h == 0 {
        return Err(PngError::BadArg);
    }
    let wn = usize::try_from(w).map_err(|_| PngError::BadArg)?;
    let hn = usize::try_from(h).map_err(|_| PngError::BadArg)?;
    let row_bytes = wn.checked_mul(4).ok_or(PngError::BadArg)?;
    if Some(rgba.len()) != row_bytes.checked_mul(hn) {
        return Err(PngError::BadArg);
    }
    let lvl: c_int = if !(1..=9).contains(&level) { 1 } else { level };

    let mut counts = [0u32; 5];

    // the colours first, stopping at 257
    let mut pal: Vec<u32> = Vec::with_capacity(256);
    let mut over = false;
    let mut px = 0;
    while px < rgba.len() {
        let key = key_at(rgba, px);
        px += 4;
        if pal.contains(&key) {
            continue;
        }
        if pal.len() == 256 {
            over = true;
            break;
        }
        pal.push(key);
    }

    // and whether the alpha channel carries anything at all
    let mut opaque_all = true;
    if over {
        let mut ax = 3;
        while ax < rgba.len() {
            if rgba[ax] != 255 {
                opaque_all = false;
                break;
            }
            ax += 4;
        }
    }

    let mut ihdr = [0u8; 13];
    be32(&mut ihdr[0..4], w);
    be32(&mut ihdr[4..8], h);
    ihdr[8] = 8; // bit depth

    let mut plte: Vec<u8> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();

    let raw = if !over {
        // indexed, and exactly so
        ihdr[9] = 3;
        let idx_row = wn;
        let mut flat = buffer(idx_row * hn)?;
        let mut i = 0;
        let mut p = 0;
        while p < rgba.len() {
            let key = key_at(rgba, p);
            let k = pal.iter().position(|&q| q == key).unwrap_or(pal.len());
            flat[i] = u8::try_from(k).unwrap_or(0);
            i += 1;
            p += 4;
        }
        let mut any_alpha = false;
        for &q in &pal {
            plte.push(u8::try_from((q >> 24) & 0xff).unwrap_or(0));
            plte.push(u8::try_from((q >> 16) & 0xff).unwrap_or(0));
            plte.push(u8::try_from((q >> 8) & 0xff).unwrap_or(0));
            let a = u8::try_from(q & 0xff).unwrap_or(0);
            trns.push(a);
            if a != 255 {
                any_alpha = true;
            }
        }
        if !any_alpha {
            trns.clear();
        }
        let raw_len = (idx_row + 1).checked_mul(hn).ok_or(PngError::TooLarge)?;
        let mut raw = buffer(raw_len)?;
        filter_rows(&flat, hn, idx_row, 1, &mut raw, &mut counts)?;
        raw
    } else if opaque_all {
        // truecolour without the channel nothing used
        ihdr[9] = 2;
        let rgb_row = wn.checked_mul(3).ok_or(PngError::TooLarge)?;
        let mut flat = buffer(rgb_row.checked_mul(hn).ok_or(PngError::TooLarge)?)?;
        let mut di = 0;
        for chunk in rgba.chunks_exact(4) {
            flat[di..di + 3].copy_from_slice(&chunk[..3]);
            di += 3;
        }
        let raw_len = (rgb_row + 1).checked_mul(hn).ok_or(PngError::TooLarge)?;
        let mut raw = buffer(raw_len)?;
        filter_rows(&flat, hn, rgb_row, 3, &mut raw, &mut counts)?;
        raw
    } else {
        ihdr[9] = 6;
        let raw_len = (row_bytes + 1).checked_mul(hn).ok_or(PngError::TooLarge)?;
        let mut raw = buffer(raw_len)?;
        filter_rows(rgba, hn, row_bytes, 4, &mut raw, &mut counts)?;
        raw
    };

    let raw_len = c_ulong::try_from(raw.len()).map_err(|_| PngError::TooLarge)?;
    // SAFETY: compressBound only computes from its argument.
    let mut clen: c_ulong = unsafe { ffi_b::compressBound(raw_len) };
    let mut comp = buffer(usize::try_from(clen).map_err(|_| PngError::TooLarge)?)?;
    // SAFETY: comp holds clen bytes, which compress2 may write and then sets clen to what it wrote; raw holds raw_len
    // bytes, which it reads.
    let rc = unsafe { ffi_b::compress2(comp.as_mut_ptr(), &raw mut clen, raw.as_ptr(), raw_len, lvl) };
    if rc != ffi_b::Z_OK {
        return Err(PngError::DeflateFailed);
    }
    comp.truncate(usize::try_from(clen).map_err(|_| PngError::TooLarge)?);

    let mut total: usize = 8 + (12 + 13) + (12 + comp.len()) + 12;
    if !plte.is_empty() {
        total += 12 + plte.len();
    }
    if !trns.is_empty() {
        total += 12 + trns.len();
    }
    let bytes = u32::try_from(total).map_err(|_| PngError::TooLarge)?;

    let mut out = buffer(total)?;
    out[0..8].copy_from_slice(&[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']);
    let mut pos = 8;
    pos = png_chunk(&mut out, pos, b"IHDR", &ihdr)?;
    if !plte.is_empty() {
        pos = png_chunk(&mut out, pos, b"PLTE", &plte)?;
    }
    if !trns.is_empty() {
        pos = png_chunk(&mut out, pos, b"tRNS", &trns)?;
    }
    pos = png_chunk(&mut out, pos, b"IDAT", &comp)?;
    pos = png_chunk(&mut out, pos, b"IEND", &[])?;
    debug_assert_eq!(pos, total);

    *LAST_STAT.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = PngStat {
        colors: if over { 257 } else { u32::try_from(pal.len()).unwrap_or(0) },
        color_type: ihdr[9],
        bytes,
        filters: counts,
    };
    Ok(out)
}
