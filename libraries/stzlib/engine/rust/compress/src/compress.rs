//! Checksums and two small byte codecs, ported from `engine/src/compressor.zig` at stzlib 9f08c4dec, function for
//! function, with the same arithmetic in the same order.
//!
//! * crc32: CRC-32 as std.hash.Crc32 computes it (ISO-HDLC, the zlib one); 0 for no bytes.
//! * adler32: 1 for no bytes.
//! * RLE: pairs (count 1..255, byte).
//! * simple: a literal is 0x00 then the byte; a back-reference of 3 to 255 bytes, 1 to 255 bytes back, is
//!   (offset, length, 0xFF).
//!
//! A malformed input to a decoder answers an empty text, as the Zig's negative lengths answer through the bridge.
//!
//! Difference from the Zig, in the group's report: every answer is whole. The Zig bridge writes an encoding into a
//! buffer of 65,536 bytes and a decoding into one of 262,144, and answers an empty text when the result is longer.

/// The CRC-32 table of the reflected polynomial 0xEDB88320.
const CRC_TABLE: [u32; 256] = crc_table();

const fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut idx: usize = 0;
    let mut n: u32 = 0;
    while idx < 256 {
        let mut c = n;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[idx] = c;
        idx += 1;
        n += 1;
    }
    t
}

pub fn crc32(data: &[u8]) -> u32 {
    if data.is_empty() {
        return 0;
    }
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        let low = crc.to_le_bytes()[0];
        crc = CRC_TABLE[usize::from(low ^ b)] ^ (crc >> 8);
    }
    !crc
}

pub fn adler32(data: &[u8]) -> u32 {
    if data.is_empty() {
        return 1;
    }
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

pub fn rle_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i: usize = 0;
    while i < data.len() {
        let ch = data[i];
        let mut count: u8 = 1;
        while i + usize::from(count) < data.len() && data[i + usize::from(count)] == ch && count < 255 {
            count += 1;
        }
        out.push(count);
        out.push(ch);
        i += usize::from(count);
    }
    out
}

pub fn rle_decode(data: &[u8]) -> Vec<u8> {
    if data.len() % 2 != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for pair in data.chunks_exact(2) {
        out.resize(out.len() + usize::from(pair[0]), pair[1]);
    }
    out
}

pub fn simple(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i: usize = 0;
    while i < data.len() {
        let mut best_offset: usize = 0;
        let mut best_len: usize = 0;
        let search_start = if i > 255 { i - 255 } else { 0 };
        for s in search_start..i {
            let mut ml: usize = 0;
            while i + ml < data.len() && ml < 255 && data[s + ml] == data[i + ml] {
                ml += 1;
            }
            if ml >= 3 && ml > best_len {
                best_offset = i - s;
                best_len = ml;
            }
        }
        if best_len >= 3 {
            // both are at most 255: the search reaches 255 bytes back, a match stops at 255
            out.push(u8::try_from(best_offset).unwrap_or(u8::MAX));
            out.push(u8::try_from(best_len).unwrap_or(u8::MAX));
            out.push(0xFF);
            i += best_len;
        } else {
            out.push(0x00);
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

pub fn simple_decompress(data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut i: usize = 0;
    while i < data.len() {
        if i + 1 >= data.len() {
            return Vec::new();
        }
        if data[i] == 0x00 {
            out.push(data[i + 1]);
            i += 2;
        } else {
            if i + 2 >= data.len() || data[i + 2] != 0xFF {
                return Vec::new();
            }
            let offset = usize::from(data[i]);
            let length = usize::from(data[i + 1]);
            if offset > out.len() {
                return Vec::new();
            }
            let src_start = out.len() - offset;
            for j in 0..length {
                // src_start + j is below out.len(): the offset is at least 1, and out grows by one each step
                let b = out[src_start + j];
                out.push(b);
            }
            i += 3;
        }
    }
    out
}
