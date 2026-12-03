//! The stream filters, ported from the "Filters" part of pdf.zig at stzlib 9f08c4dec: Flate, ASCIIHex, ASCII85, LZW,
//! RunLength, and the PNG predictors.
//!
//! FLATE. The Zig inflates through its own standard library (std.compress.flate). This port inflates with its own
//! decoder below -- standard library only, no zlib -- written after RFC 1950/1951 and zlib's reference decoder,
//! `puff`: stored, fixed and dynamic blocks, back-references into the output. It keeps the Zig's two rules: a zlib
//! stream first, a raw one when the zlib reading gives nothing; and a damaged tail keeps what decoded before it.
//!
//! A HOSTILE STREAM is refused, where the Zig follows it until its memory runs out: no filter builds more than
//! MAX_DECODED bytes (256 MiB), an LZW table stops at the 4,096 codes its 12 bits can name (an entry past them can
//! never be read, so the answer is unchanged), and the predictors' row length is checked for overflow.

use super::model::PdfError;
use super::syntax::{hex_val, is_ws};

/// The most bytes one filter builds; past it the stream is refused (PdfError::TooLarge).
pub const MAX_DECODED: usize = 256 << 20;

// ---- inflate (RFC 1951), after zlib's puff.c ------------------------------------------------------------------------

struct Bits<'a> {
    s: &'a [u8],
    i: usize,
    buf: u64,
    cnt: u32,
}

impl Bits<'_> {
    /// `need` bits, least significant first; None at the end of the input.
    fn bits(&mut self, need: u32) -> Option<u32> {
        while self.cnt < need {
            let b = *self.s.get(self.i)?;
            self.i += 1;
            self.buf |= u64::from(b) << self.cnt;
            self.cnt += 8;
        }
        let v = self.buf & ((1u64 << need) - 1);
        self.buf >>= need;
        self.cnt -= need;
        u32::try_from(v).ok()
    }
}

/// A canonical Huffman code: the count of codes of each length, and the symbols in code order.
struct Huff {
    count: [u16; 16],
    symbol: Vec<u16>,
}

impl Huff {
    /// Builds the code from code lengths; None for an over-subscribed set (incomplete sets are allowed, as puff
    /// allows them where only one length-1 code is used).
    fn new(lengths: &[u8]) -> Option<Huff> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        if usize::from(count[0]) == lengths.len() {
            return Some(Huff { count, symbol: Vec::new() });
        }
        let mut left: i32 = 1;
        for len in 1..16 {
            left <<= 1;
            left -= i32::from(count[len]);
            if left < 0 {
                return None;
            }
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + count[len];
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                let o = &mut offs[usize::from(l)];
                symbol[usize::from(*o)] = u16::try_from(sym).ok()?;
                *o += 1;
            }
        }
        Some(Huff { count, symbol })
    }

    fn decode(&self, b: &mut Bits) -> Option<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= i32::try_from(b.bits(1)?).ok()?;
            let count = i32::from(self.count[len]);
            if code - count < first {
                return self.symbol.get(usize::try_from(index + (code - first)).ok()?).copied();
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }
}

const LBASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// How a decoding ended.
enum End {
    /// the last block ended
    Done,
    /// the data is damaged or ends early: what decoded is kept
    Broken,
    /// the output passed MAX_DECODED
    TooLarge,
}

fn codes(b: &mut Bits, out: &mut Vec<u8>, lit: &Huff, dist: &Huff) -> Result<(), End> {
    loop {
        let sym = lit.decode(b).ok_or(End::Broken)?;
        if sym < 256 {
            if out.len() >= MAX_DECODED {
                return Err(End::TooLarge);
            }
            out.push(u8::try_from(sym).map_err(|_| End::Broken)?);
        } else if sym == 256 {
            return Ok(());
        } else {
            let s = usize::from(sym - 257);
            if s >= 29 {
                return Err(End::Broken);
            }
            let len = usize::from(LBASE[s]) + usize::try_from(b.bits(u32::from(LEXT[s])).ok_or(End::Broken)?).map_err(|_| End::Broken)?;
            let ds = usize::from(dist.decode(b).ok_or(End::Broken)?);
            if ds >= 30 {
                return Err(End::Broken);
            }
            let d = usize::from(DBASE[ds]) + usize::try_from(b.bits(u32::from(DEXT[ds])).ok_or(End::Broken)?).map_err(|_| End::Broken)?;
            if d > out.len() {
                return Err(End::Broken);
            }
            if out.len() + len > MAX_DECODED {
                return Err(End::TooLarge);
            }
            let from = out.len() - d;
            for k in 0..len {
                let c = out[from + k];
                out.push(c);
            }
        }
    }
}

fn fixed() -> (Huff, Huff) {
    let mut l = [0u8; 288];
    for (k, v) in l.iter_mut().enumerate() {
        *v = if k < 144 {
            8
        } else if k < 256 {
            9
        } else if k < 280 {
            7
        } else {
            8
        };
    }
    let lit = Huff::new(&l).unwrap_or(Huff { count: [0; 16], symbol: Vec::new() });
    let dist = Huff::new(&[5u8; 30]).unwrap_or(Huff { count: [0; 16], symbol: Vec::new() });
    (lit, dist)
}

fn dynamic(b: &mut Bits) -> Option<(Huff, Huff)> {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let nlen = usize::try_from(b.bits(5)?).ok()? + 257;
    let ndist = usize::try_from(b.bits(5)?).ok()? + 1;
    let ncode = usize::try_from(b.bits(4)?).ok()? + 4;
    if nlen > 286 || ndist > 30 {
        return None;
    }
    let mut lengths = [0u8; 320];
    for &o in ORDER.iter().take(ncode) {
        lengths[o] = u8::try_from(b.bits(3)?).ok()?;
    }
    let lencode = Huff::new(&lengths[..19])?;
    let mut index = 0;
    while index < nlen + ndist {
        let sym = lencode.decode(b)?;
        if sym < 16 {
            lengths[index] = u8::try_from(sym).ok()?;
            index += 1;
        } else {
            let (val, rep) = match sym {
                16 => {
                    if index == 0 {
                        return None;
                    }
                    (lengths[index - 1], 3 + b.bits(2)?)
                }
                17 => (0, 3 + b.bits(3)?),
                _ => (0, 11 + b.bits(7)?),
            };
            let rep = usize::try_from(rep).ok()?;
            if index + rep > nlen + ndist {
                return None;
            }
            for _ in 0..rep {
                lengths[index] = val;
                index += 1;
            }
        }
    }
    if lengths[256] == 0 {
        return None;
    }
    let lit = Huff::new(&lengths[..nlen])?;
    let dist = Huff::new(&lengths[nlen..nlen + ndist])?;
    Some((lit, dist))
}

/// Raw deflate blocks from `b` into `out`.
fn deflate_blocks(b: &mut Bits, out: &mut Vec<u8>) -> End {
    loop {
        let Some(last) = b.bits(1) else { return End::Broken };
        let Some(kind) = b.bits(2) else { return End::Broken };
        let r = match kind {
            0 => {
                // stored: to a byte boundary, then LEN and its complement
                b.buf = 0;
                b.cnt = 0;
                let s = b.s;
                if b.i + 4 > s.len() {
                    return End::Broken;
                }
                let len = usize::from(s[b.i]) | (usize::from(s[b.i + 1]) << 8);
                let nlen = usize::from(s[b.i + 2]) | (usize::from(s[b.i + 3]) << 8);
                b.i += 4;
                if len != (!nlen & 0xffff) {
                    return End::Broken;
                }
                if out.len() + len > MAX_DECODED {
                    return End::TooLarge;
                }
                let avail = s.len() - b.i;
                if len > avail {
                    out.extend_from_slice(&s[b.i..]);
                    b.i = s.len();
                    return End::Broken;
                }
                out.extend_from_slice(&s[b.i..b.i + len]);
                b.i += len;
                Ok(())
            }
            1 => {
                let (lit, dist) = fixed();
                codes(b, out, &lit, &dist)
            }
            2 => match dynamic(b) {
                Some((lit, dist)) => codes(b, out, &lit, &dist),
                None => Err(End::Broken),
            },
            _ => Err(End::Broken),
        };
        match r {
            Ok(()) => {}
            Err(e) => return e,
        }
        if last == 1 {
            return End::Done;
        }
    }
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &c in data {
        a = (a + u32::from(c)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// One inflation: the bytes decoded, and whether the stream was whole (for zlib, its checksum too).
fn inflate(data: &[u8], zlib: bool) -> Result<(Vec<u8>, bool), PdfError> {
    let mut out = Vec::new();
    let mut b = Bits { s: data, i: 0, buf: 0, cnt: 0 };
    if zlib {
        if data.len() < 2 {
            return Ok((out, false));
        }
        let (cmf, flg) = (data[0], data[1]);
        if cmf & 0x0f != 8 || (cmf >> 4) > 7 || (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 || flg & 0x20 != 0 {
            return Ok((out, false));
        }
        b.i = 2;
    }
    match deflate_blocks(&mut b, &mut out) {
        End::TooLarge => Err(PdfError::TooLarge),
        End::Broken => Ok((out, false)),
        End::Done => {
            if !zlib {
                return Ok((out, true));
            }
            // the Adler-32 of the output, big-endian, from the next byte boundary
            let i = b.i;
            if i + 4 > data.len() {
                return Ok((out, false));
            }
            let want = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
            let whole = want == adler32(&out);
            Ok((out, whole))
        }
    }
}

/// FlateDecode: a zlib stream, else a raw one; a damaged tail keeps what decoded (the Zig's rule).
pub fn flate(data: &[u8]) -> Result<Vec<u8>, PdfError> {
    let (out, whole) = inflate(data, true)?;
    if whole || !out.is_empty() {
        return Ok(out);
    }
    let (out, whole) = inflate(data, false)?;
    if whole || !out.is_empty() {
        return Ok(out);
    }
    Err(PdfError::BadData)
}

// ---- the other filters ------------------------------------------------------------------------------------------------

pub fn ascii_hex(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut hi: Option<u8> = None;
    for &c in data {
        if c == b'>' {
            break;
        }
        let Some(v) = hex_val(c) else { continue };
        match hi {
            Some(h) => {
                out.push(h * 16 + v);
                hi = None;
            }
            None => hi = Some(v),
        }
    }
    if let Some(h) = hi {
        out.push(h * 16);
    }
    out
}

fn tuple_bytes(t: u32) -> [u8; 4] {
    t.to_be_bytes()
}

pub fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut tuple: u32 = 0;
    let mut n: usize = 0;
    let mut i: usize = 0;
    if data.len() >= 2 && data[0] == b'<' && data[1] == b'~' {
        i = 2;
    }
    while i < data.len() {
        let c = data[i];
        i += 1;
        if c == b'~' {
            break;
        }
        if is_ws(c) {
            continue;
        }
        if c == b'z' && n == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        if !(b'!'..=b'u').contains(&c) {
            continue;
        }
        tuple = tuple.wrapping_mul(85).wrapping_add(u32::from(c - b'!'));
        n += 1;
        if n == 5 {
            out.extend_from_slice(&tuple_bytes(tuple));
            tuple = 0;
            n = 0;
        }
    }
    if n > 1 {
        for _ in n..5 {
            tuple = tuple.wrapping_mul(85).wrapping_add(84);
        }
        out.extend_from_slice(&tuple_bytes(tuple)[..n - 1]);
    }
    out
}

/// LZWDecode, 9 to 12 bits, `early` the EarlyChange parameter.
pub fn lzw(data: &[u8], early: bool) -> Result<Vec<u8>, PdfError> {
    fn reset(t: &mut Vec<Vec<u8>>) {
        t.clear();
        for k in 0..=255u8 {
            t.push(vec![k]);
        }
        t.push(Vec::new());
        t.push(Vec::new());
    }
    let mut out: Vec<u8> = Vec::new();
    let mut table: Vec<Vec<u8>> = Vec::new();
    reset(&mut table);
    let mut bits: u32 = 9;
    let mut buf: u32 = 0;
    let mut nbuf: u32 = 0;
    let mut prev: Option<Vec<u8>> = None;
    let mut i: usize = 0;
    loop {
        while nbuf < bits && i < data.len() {
            buf = (buf << 8) | u32::from(data[i]);
            nbuf += 8;
            i += 1;
        }
        if nbuf < bits {
            break;
        }
        let code = (buf >> (nbuf - bits)) & ((1u32 << bits) - 1);
        nbuf -= bits;
        if code == 256 {
            reset(&mut table);
            bits = 9;
            prev = None;
            continue;
        }
        if code == 257 {
            break;
        }
        let ci = usize::try_from(code).map_err(|_| PdfError::BadData)?;
        let entry: Vec<u8> = if ci < table.len() {
            table[ci].clone()
        } else if let Some(pv) = &prev {
            let mut e = pv.clone();
            e.push(pv[0]);
            e
        } else {
            break;
        };
        if out.len() + entry.len() > MAX_DECODED {
            return Err(PdfError::TooLarge);
        }
        out.extend_from_slice(&entry);
        if let Some(pv) = &prev {
            // a code past 4,095 can never be read with 12 bits: such an entry is not kept (the answer is the same)
            if table.len() < 4096 {
                let mut e = pv.clone();
                e.push(entry[0]);
                table.push(e);
            }
        }
        prev = Some(entry);
        let lim: usize = if early { 1 } else { 0 };
        if table.len() + lim >= (1usize << bits) && bits < 12 {
            bits += 1;
        }
    }
    Ok(out)
}

pub fn run_length(data: &[u8]) -> Result<Vec<u8>, PdfError> {
    let mut out = Vec::new();
    let mut i: usize = 0;
    while i < data.len() {
        let l = data[i];
        i += 1;
        if l == 128 {
            break;
        }
        if l < 128 {
            let n = (usize::from(l) + 1).min(data.len() - i);
            out.extend_from_slice(&data[i..i + n]);
            i += n;
        } else {
            if i >= data.len() {
                break;
            }
            let n = 257 - usize::from(l);
            out.resize(out.len() + n, data[i]);
            i += 1;
        }
        if out.len() > MAX_DECODED {
            return Err(PdfError::TooLarge);
        }
    }
    Ok(out)
}

/// The PNG predictors (PDF Predictor 10 to 15): each row starts with its filter type.
pub fn png_predict(data: &[u8], colors: usize, bpc: usize, columns: usize) -> Result<Vec<u8>, PdfError> {
    let bits = columns.checked_mul(colors).and_then(|x| x.checked_mul(bpc)).ok_or(PdfError::TooLarge)?;
    let bpp = (colors.checked_mul(bpc).ok_or(PdfError::TooLarge)? / 8).max(1);
    let rowlen = bits.checked_add(7).ok_or(PdfError::TooLarge)? / 8;
    let mut out = Vec::new();
    // no whole row: nothing (the Zig's loop does not run)
    if rowlen.checked_add(1).is_none_or(|r| r > data.len()) {
        return Ok(out);
    }
    let mut prevrow = vec![0u8; rowlen];
    let mut row = vec![0u8; rowlen];
    let mut i: usize = 0;
    while i + 1 + rowlen <= data.len() {
        let ft = data[i];
        row.copy_from_slice(&data[i + 1..i + 1 + rowlen]);
        for k in 0..rowlen {
            let left: u8 = if k >= bpp { row[k - bpp] } else { 0 };
            let up: u8 = prevrow[k];
            let ul: u8 = if k >= bpp { prevrow[k - bpp] } else { 0 };
            row[k] = match ft {
                1 => row[k].wrapping_add(left),
                2 => row[k].wrapping_add(up),
                3 => row[k].wrapping_add(u8::try_from((u16::from(left) + u16::from(up)) / 2).unwrap_or(0)),
                4 => row[k].wrapping_add(paeth(left, up, ul)),
                _ => row[k],
            };
        }
        out.extend_from_slice(&row);
        prevrow.copy_from_slice(&row);
        i += 1 + rowlen;
    }
    Ok(out)
}

fn paeth(l: u8, u: u8, ul: u8) -> u8 {
    let p: i32 = i32::from(l) + i32::from(u) - i32::from(ul);
    let pa = (p - i32::from(l)).abs();
    let pb = (p - i32::from(u)).abs();
    let pc = (p - i32::from(ul)).abs();
    if pa <= pb && pa <= pc {
        return l;
    }
    if pb <= pc {
        return u;
    }
    ul
}
