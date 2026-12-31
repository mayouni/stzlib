//! Baseline TIFF into 8-bit pixels, ported from engine/src/tiff_decode.zig (stzlib 9f08c4dec): the first image, striped,
//! one plane, 8 bits per sample; compression none, PackBits, LZW and Deflate; the horizontal predictor; WhiteIsZero,
//! BlackIsZero, RGB and palette; 1 to 4 samples; both byte orders. Tiles, other depths, separate planes, CMYK, YCbCr,
//! floating samples and the other codecs are refused by name.
//!
//! Where the Zig stops the host on a hostile file, this answers the refusal its own check meant: a width times height
//! times samples past 2^64 is "too large" (the Zig multiplies past 64 bits and stops), and a colour map whose entries
//! do not fit 16 bits is refused (the Zig narrows a 32-bit entry to a byte and stops).

use crate::ffi;
use crate::image::try_vec;
use std::ffi::c_ulong;

/// A decoded picture: w x h pixels of c (1, 3 or 4) bytes.
pub struct Decoded {
    pub w: u32,
    pub h: u32,
    pub c: u8,
    pub px: Vec<u8>,
}

pub fn is_tiff(b: &[u8]) -> bool {
    b.len() >= 8 && ((b[0] == b'I' && b[1] == b'I' && b[2] == 42 && b[3] == 0) || (b[0] == b'M' && b[1] == b'M' && b[2] == 0 && b[3] == 42))
}

pub fn rd16(t: &[u8], o: usize, le: bool) -> u16 {
    let b = [t[o], t[o + 1]];
    if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }
}

pub fn rd32(t: &[u8], o: usize, le: bool) -> u32 {
    let b = [t[o], t[o + 1], t[o + 2], t[o + 3]];
    if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }
}

/// One directory entry's values: where they start, how many, of what type.
#[derive(Clone, Copy)]
struct Entry {
    typ: u16,
    count: u32,
    vo: usize,
}

fn entry_at(t: &[u8], e: usize, le: bool) -> Option<Entry> {
    let typ = rd16(t, e + 2, le);
    let count = rd32(t, e + 4, le);
    let sz: usize = match typ {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        _ => return None,
    };
    let total = usize::try_from(count).ok()?.checked_mul(sz)?;
    let vo: usize = if total <= 4 { e + 8 } else { usize::try_from(rd32(t, e + 8, le)).ok()? };
    if vo.checked_add(total)? > t.len() {
        return None;
    }
    Some(Entry { typ, count, vo })
}

fn val(t: &[u8], en: Entry, i: usize, le: bool) -> u32 {
    match en.typ {
        3 => u32::from(rd16(t, en.vo + 2 * i, le)),
        4 => rd32(t, en.vo + 4 * i, le),
        _ => u32::from(t[en.vo + i]),
    }
}

fn pack_bits(src: &[u8], dst: &mut [u8]) -> bool {
    let mut i: usize = 0;
    let mut o: usize = 0;
    while o < dst.len() {
        if i >= src.len() {
            return false;
        }
        let n = src[i].cast_signed();
        i += 1;
        if n >= 0 {
            let run = usize::from(n.unsigned_abs()) + 1;
            if i + run > src.len() || o + run > dst.len() {
                return false;
            }
            dst[o..o + run].copy_from_slice(&src[i..i + run]);
            i += run;
            o += run;
        } else if n != -128 {
            if i >= src.len() {
                return false;
            }
            let run = usize::from((1 - i16::from(n)).unsigned_abs());
            if o + run > dst.len() {
                return false;
            }
            dst[o..o + run].fill(src[i]);
            i += 1;
            o += run;
        }
    }
    true
}

/// The string of a code, last character first.
fn expand(code: usize, prefix: &[u16; 4096], suffix: &[u8; 4096], out: &mut [u8]) -> usize {
    let mut c = code;
    let mut n: usize = 0;
    while c >= 258 {
        out[n] = suffix[c];
        n += 1;
        c = usize::from(prefix[c]);
    }
    out[n] = u8::try_from(c).unwrap_or(0);
    n + 1
}

/// TIFF LZW: most significant bit first, codes of 9 to 12 bits, 256 clears, 257 ends, the width growing one code early.
fn lzw(src: &[u8], dst: &mut [u8]) -> bool {
    let mut prefix = [0u16; 4096];
    let mut suffix = [0u8; 4096];
    let mut stack = [0u8; 4100];
    let mut next: usize = 258;
    let mut bits: u32 = 9;
    let mut acc: u32 = 0;
    let mut nacc: u32 = 0;
    let mut si: usize = 0;
    let mut o: usize = 0;
    let mut prev: i32 = -1;
    loop {
        while nacc < bits {
            if si >= src.len() {
                return o == dst.len();
            }
            acc = ((acc << 8) | u32::from(src[si])) & 0xff_ffff;
            si += 1;
            nacc += 8;
        }
        let code = usize::try_from((acc >> (nacc - bits)) & ((1u32 << bits) - 1)).unwrap_or(0);
        nacc -= bits;
        if code == 257 {
            break;
        }
        if code == 256 {
            next = 258;
            bits = 9;
            prev = -1;
            continue;
        }
        let sp: usize;
        if code < next && !(code >= 258 && prev < 0) {
            sp = expand(code, &prefix, &suffix, &mut stack);
        } else if code == next && prev >= 0 {
            let p = usize::try_from(prev).unwrap_or(0);
            let m = expand(p, &prefix, &suffix, &mut stack[1..]);
            stack[0] = stack[m];
            sp = m + 1;
        } else {
            return false;
        }
        if o + sp > dst.len() {
            return false;
        }
        let mut q = sp;
        while q > 0 {
            q -= 1;
            dst[o] = stack[q];
            o += 1;
        }
        if prev >= 0 && next < 4096 {
            prefix[next] = u16::try_from(prev).unwrap_or(0);
            suffix[next] = stack[sp - 1];
            next += 1;
            if next == 511 {
                bits = 10;
            } else if next == 1023 {
                bits = 11;
            } else if next == 2047 {
                bits = 12;
            }
        }
        prev = i32::try_from(code).unwrap_or(-1);
        if o == dst.len() {
            return true;
        }
    }
    o == dst.len()
}

fn deflate(src: &[u8], dst: &mut [u8]) -> bool {
    let (Ok(mut dlen), Ok(slen)) = (c_ulong::try_from(dst.len()), c_ulong::try_from(src.len())) else {
        return false;
    };
    let want = dlen;
    // SAFETY: `dst` holds dlen bytes and `src` slen bytes; zlib writes at most dlen bytes and sets dlen to the count.
    let r = unsafe { ffi::uncompress(dst.as_mut_ptr(), &raw mut dlen, src.as_ptr(), slen) };
    r == ffi::Z_OK && dlen == want
}

/// The picture, or the refusal's text (without the "image: " the caller adds).
pub fn decode(t: &[u8]) -> Result<Decoded, String> {
    if !is_tiff(t) {
        return Err(String::from("tiff: not a TIFF"));
    }
    let le = t[0] == b'I';
    let ifd = usize::try_from(rd32(t, 4, le)).map_err(|_| String::from("tiff: the directory is outside the file"))?;
    if ifd + 2 > t.len() {
        return Err(String::from("tiff: the directory is outside the file"));
    }
    let n = usize::from(rd16(t, ifd, le));

    let mut w: u32 = 0;
    let mut h: u32 = 0;
    let mut spp: u32 = 1;
    let mut bps: u32 = 1;
    let mut comp: u32 = 1;
    let mut photo: u32 = 255;
    let mut planar: u32 = 1;
    let mut predictor: u32 = 1;
    let mut rps: u32 = 0;
    let mut offsets: Option<Entry> = None;
    let mut counts: Option<Entry> = None;
    let mut cmap: Option<Entry> = None;
    let mut tiled = false;
    let mut sample_fmt: u32 = 1;
    for k in 0..n {
        let e = ifd + 2 + 12 * k;
        if e + 12 > t.len() {
            return Err(String::from("tiff: the directory is cut short"));
        }
        let tag = rd16(t, e, le);
        let Some(en) = entry_at(t, e, le) else { continue };
        match tag {
            256 => w = val(t, en, 0, le),
            257 => h = val(t, en, 0, le),
            258 => {
                bps = val(t, en, 0, le);
                for j in 1..usize::try_from(en.count).unwrap_or(0) {
                    if val(t, en, j, le) != bps {
                        return Err(String::from("tiff: samples of different sizes are not read"));
                    }
                }
            }
            259 => comp = val(t, en, 0, le),
            262 => photo = val(t, en, 0, le),
            273 => offsets = Some(en),
            277 => spp = val(t, en, 0, le),
            278 => rps = val(t, en, 0, le),
            279 => counts = Some(en),
            284 => planar = val(t, en, 0, le),
            317 => predictor = val(t, en, 0, le),
            320 => cmap = Some(en),
            322..=325 => tiled = true,
            339 => sample_fmt = val(t, en, 0, le),
            _ => {}
        }
    }

    if w == 0 || h == 0 {
        return Err(String::from("tiff: the picture has no size"));
    }
    if tiled {
        return Err(String::from("tiff: tiles are not read (this file is tiled); convert it to strips"));
    }
    if planar != 1 {
        return Err(String::from("tiff: separate colour planes are not read"));
    }
    if sample_fmt != 1 {
        return Err(String::from("tiff: floating-point and signed samples are not read"));
    }
    if bps != 8 {
        return Err(format!("tiff: {bps} bits per sample is not read (8 is)"));
    }
    if photo == 5 {
        return Err(String::from("tiff: CMYK is not read"));
    }
    if photo == 6 {
        return Err(String::from("tiff: YCbCr is not read"));
    }
    if photo != 0 && photo != 1 && photo != 2 && photo != 3 {
        return Err(format!("tiff: photometric interpretation {photo} is not read"));
    }
    if comp != 1 && comp != 5 && comp != 8 && comp != 32946 && comp != 32773 {
        return Err(format!("tiff: compression {comp} is not read (none, PackBits, LZW and Deflate are)"));
    }
    if photo == 3 && (spp != 1 || cmap.is_none()) {
        return Err(String::from("tiff: a palette picture needs one sample and a colour map"));
    }
    if (photo == 0 || photo == 1) && spp != 1 && spp != 2 {
        return Err(format!("tiff: a gray picture with {spp} samples is not read"));
    }
    if photo == 2 && spp != 3 && spp != 4 {
        return Err(format!("tiff: an RGB picture with {spp} samples is not read"));
    }
    // the Zig multiplies in 64 bits and stops the host when the product passes them; past them is too large too
    let too_large = match u64::from(w).checked_mul(u64::from(h)).and_then(|x| x.checked_mul(u64::from(spp))) {
        Some(x) => x > (1u64 << 31) || x / u64::from(spp).max(1) > crate::image::MOST_DOTS,
        None => true,
    };
    if too_large {
        return Err(String::from("tiff: the picture is too large"));
    }
    let Some(off_e) = offsets else {
        return Err(String::from("tiff: no strip offsets"));
    };
    if rps == 0 || rps > h {
        rps = h;
    }
    let hu = usize::try_from(h).unwrap_or(0);
    let wu = usize::try_from(w).unwrap_or(0);
    let rpsu = usize::try_from(rps).unwrap_or(1);
    let sppu = usize::try_from(spp).unwrap_or(1);
    let nstrips: usize = (hu + rpsu - 1) / rpsu;
    if usize::try_from(off_e.count).unwrap_or(0) < nstrips {
        return Err(format!("tiff: {nstrips} strips declared, {} offsets given", off_e.count));
    }
    if counts.is_none() && nstrips > 1 {
        return Err(String::from("tiff: no strip byte counts"));
    }

    let rowbytes = wu * sppu;
    let mut raw = try_vec(rowbytes * hu, 0u8).ok_or_else(|| String::from("tiff: out of memory"))?;
    for s in 0..nstrips {
        let first = s * rpsu;
        let rows = rpsu.min(hu - first);
        let want = rows * rowbytes;
        let off = usize::try_from(val(t, off_e, s, le)).unwrap_or(usize::MAX);
        let mut cnt: usize = match counts {
            Some(c) => usize::try_from(val(t, c, s, le)).unwrap_or(usize::MAX),
            None => t.len() - off.min(t.len()),
        };
        if off > t.len() {
            return Err(format!("tiff: strip {s} starts outside the file"));
        }
        if off.saturating_add(cnt) > t.len() {
            cnt = t.len() - off;
        }
        let src = &t[off..off + cnt];
        let dst = &mut raw[first * rowbytes..first * rowbytes + want];
        let ok = match comp {
            1 => {
                if cnt < want {
                    false
                } else {
                    dst.copy_from_slice(&src[..want]);
                    true
                }
            }
            32773 => pack_bits(src, dst),
            5 => lzw(src, dst),
            _ => deflate(src, dst),
        };
        if !ok {
            return Err(format!("tiff: strip {s} could not be decompressed (compression {comp})"));
        }
        if predictor == 2 && comp != 1 {
            for r in 0..rows {
                let row = &mut dst[r * rowbytes..(r + 1) * rowbytes];
                for i in sppu..rowbytes {
                    row[i] = row[i].wrapping_add(row[i - sppu]);
                }
            }
        } else if predictor != 1 && predictor != 2 {
            return Err(format!("tiff: predictor {predictor} is not read"));
        }
    }

    let count = wu * hu;
    if photo == 3 {
        let Some(cm) = cmap else {
            return Err(String::from("tiff: a palette picture needs one sample and a colour map"));
        };
        if cm.count < 768 {
            return Err(String::from("tiff: the colour map is short"));
        }
        let mut rgb = try_vec(count * 3, 0u8).ok_or_else(|| String::from("tiff: out of memory"))?;
        for pi in 0..count {
            let idx = usize::from(raw[pi]);
            // a colour map entry is 16 bits; the Zig narrows a wider one's top byte and stops the host
            let mut c3 = [0u8; 3];
            for (k, slot) in c3.iter_mut().enumerate() {
                let v = val(t, cm, 256 * k + idx, le) >> 8;
                *slot = u8::try_from(v).map_err(|_| String::from("tiff: a colour map entry is wider than 16 bits"))?;
            }
            rgb[pi * 3..pi * 3 + 3].copy_from_slice(&c3);
        }
        return Ok(Decoded { w, h, c: 3, px: rgb });
    }
    let mut c = u8::try_from(spp).unwrap_or(1);
    let mut out = raw;
    if spp == 2 {
        let mut wide = try_vec(count * 4, 0u8).ok_or_else(|| String::from("tiff: out of memory"))?;
        for i in 0..count {
            let g = out[i * 2];
            wide[i * 4] = g;
            wide[i * 4 + 1] = g;
            wide[i * 4 + 2] = g;
            wide[i * 4 + 3] = out[i * 2 + 1];
        }
        out = wide;
        c = 4;
    }
    if photo == 0 {
        let stride = usize::from(c);
        for i in 0..count {
            let base = i * stride;
            if c == 4 {
                out[base] = 255 - out[base];
                out[base + 1] = 255 - out[base + 1];
                out[base + 2] = 255 - out[base + 2];
            } else {
                out[base] = 255 - out[base];
            }
        }
    }
    Ok(Decoded { w, h, c, px: out })
}
