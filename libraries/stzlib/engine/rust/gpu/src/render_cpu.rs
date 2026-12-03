//! The CPU names of engine/src/gpu_render.zig at stzlib 9f08c4dec, part B of GPU-SPLIT-01: the image grid (a contact
//! sheet of equal tiles) and the image decoder (stb_image, from memory, always RGBA8 out). The PNG encoder they sit
//! beside is png_encode.rs; the render passes of gpu_render.zig are part I's.
//!
//! Where the Zig stops the host -- a u32 sum or product of the grid's sizes that overflows, tile bytes past a size, a
//! buffer of 2 GiB or more for stb's int length -- this answers BadArg (the grid) or refuses (the decoder's length).

use crate::ffi_b;
use std::ffi::{c_int, c_void};

/// An image in RGBA8, w * h * 4 bytes, row-major.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedImage {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum GridError {
    BadArg,
    OutOfMemory,
}

/// Lays `count` equal tiles (tw x th, RGBA8, concatenated) out in `cols` columns, with `gutter` pixels between and
/// around them, on the background `bg`. A buffer shorter than count tiles is BadArg, never a torn sheet.
pub fn image_grid(tiles: &[u8], tw: u32, th: u32, count: u32, cols: u32, gutter: u32, bg: [u8; 4]) -> Result<DecodedImage, GridError> {
    if tw == 0 || th == 0 || count == 0 || cols == 0 {
        return Err(GridError::BadArg);
    }
    let bad = GridError::BadArg;
    let tile_bytes = usize::try_from(tw)
        .ok()
        .and_then(|a| a.checked_mul(usize::try_from(th).ok()?))
        .and_then(|a| a.checked_mul(4))
        .ok_or(GridError::BadArg)?;
    let need = tile_bytes.checked_mul(usize::try_from(count).map_err(|_| GridError::BadArg)?).ok_or(GridError::BadArg)?;
    if tiles.len() < need {
        return Err(bad);
    }

    // the sheet's sizes, in u32 as the Zig computes them
    let rows = count.checked_add(cols - 1).ok_or(GridError::BadArg)? / cols;
    let out_w = cols
        .checked_mul(tw)
        .and_then(|a| a.checked_add(cols.checked_add(1)?.checked_mul(gutter)?))
        .ok_or(GridError::BadArg)?;
    let out_h = rows
        .checked_mul(th)
        .and_then(|a| a.checked_add(rows.checked_add(1)?.checked_mul(gutter)?))
        .ok_or(GridError::BadArg)?;
    let out_row = usize::try_from(out_w).map_err(|_| GridError::BadArg)?.checked_mul(4).ok_or(GridError::BadArg)?;
    let total = out_row.checked_mul(usize::try_from(out_h).map_err(|_| GridError::BadArg)?).ok_or(GridError::BadArg)?;
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| GridError::OutOfMemory)?;

    // the whole sheet painted with the background, then the tiles blitted
    for _ in 0..total / 4 {
        out.extend_from_slice(&bg);
    }
    let src_row = usize::try_from(tw).map_err(|_| GridError::BadArg)? * 4;
    let th_n = usize::try_from(th).map_err(|_| GridError::BadArg)?;
    for k in 0..count {
        let cx = k % cols;
        let cy = k / cols;
        // inside the sheet's sizes, which were checked
        let x0 = usize::try_from(gutter + cx * (tw + gutter)).map_err(|_| GridError::BadArg)?;
        let y0 = usize::try_from(gutter + cy * (th + gutter)).map_err(|_| GridError::BadArg)?;
        let ks = usize::try_from(k).map_err(|_| GridError::BadArg)?;
        let src = &tiles[tile_bytes * ks..tile_bytes * (ks + 1)];
        for y in 0..th_n {
            let d = (y0 + y) * out_row + x0 * 4;
            out[d..d + src_row].copy_from_slice(&src[y * src_row..(y + 1) * src_row]);
        }
    }
    Ok(DecodedImage { w: out_w, h: out_h, rgba: out })
}

/// An image file in memory (any format stb_image reads: PNG, JPEG, BMP, GIF, TGA, PSD) decoded to RGBA8; None when stb
/// cannot read it. Err for a buffer of 2 GiB or more, whose length stb's int cannot carry (the Zig stops the host).
pub fn image_decode(bytes: &[u8]) -> Result<Option<DecodedImage>, String> {
    let len = c_int::try_from(bytes.len())
        .map_err(|_| format!("a buffer of {} bytes is past the 2 GiB stb_image reads (the Zig stops the host)", bytes.len()))?;
    let mut w: c_int = 0;
    let mut h: c_int = 0;
    let mut comp: c_int = 0;
    // SAFETY: stb reads len bytes at the pointer (none when len is 0) and writes the three ints; it answers a buffer
    // of w * h * 4 bytes it allocated, or null.
    let p = unsafe { ffi_b::stbi_load_from_memory(bytes.as_ptr(), len, &raw mut w, &raw mut h, &raw mut comp, 4) };
    if p.is_null() {
        return Ok(None);
    }
    let out = (|| {
        if w <= 0 || h <= 0 {
            return None;
        }
        let n = usize::try_from(w).ok()?.checked_mul(usize::try_from(h).ok()?)?.checked_mul(4)?;
        let mut v = Vec::new();
        v.try_reserve_exact(n).ok()?;
        // SAFETY: p holds w * h * 4 bytes (req_comp 4), valid until stbi_image_free.
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
        Some(DecodedImage { w: u32::try_from(w).ok()?, h: u32::try_from(h).ok()?, rgba: v })
    })();
    // SAFETY: p came from stbi_load_from_memory and is freed once.
    unsafe { ffi_b::stbi_image_free(p.cast::<c_void>()) };
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png_encode::{png_encode, png_last_stat};

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).filter_map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
    }

    #[test]
    fn encode_then_decode_round_trips() {
        // gpu_render.zig's own test: a 4x4 image of (i * 37) % 251
        let px: Vec<u8> = (0..64u32).map(|i| u8::try_from((i * 37) % 251).unwrap_or(0)).collect();
        let png = png_encode(4, 4, &px, 1).unwrap_or_default();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']);
        let dec = image_decode(&png).ok().flatten().expect("decoded");
        assert_eq!((dec.w, dec.h), (4, 4));
        assert_eq!(dec.rgba, px);
    }

    #[test]
    fn an_indexed_file_byte_for_byte() {
        let img = unhex("ff0000ff00ff00ff0000ffffff0000ff");
        let png = png_encode(2, 2, &img, 1).unwrap_or_default();
        assert_eq!(
            hex(&png),
            "89504e470d0a1a0a0000000d49484452000000020000000208030000004568fd1600000009504c5445ff000000ff000000ff2d4acd8a\
             0000000e4944415478016360606460620000000e000495c99f4b0000000049454e44ae426082"
        );
        let st = png_last_stat();
        assert_eq!((st.colors, st.color_type, st.bytes, st.filters), (3, 3, 92, [2, 0, 0, 0, 0]));
    }

    #[test]
    fn a_grid_paints_the_background_first() {
        let g = image_grid(&unhex("0102030405060708090a0b0c"), 1, 1, 3, 2, 0, [9, 9, 9, 255]).expect("a grid");
        assert_eq!((g.w, g.h, hex(&g.rgba)), (2, 2, String::from("0102030405060708090a0b0c090909ff")));
        assert_eq!(image_grid(&[0; 4], 1, 1, 2, 2, 1, [0; 4]), Err(GridError::BadArg));
        assert_eq!(image_grid(&[], u32::MAX, u32::MAX, 1, 1, 0, [0; 4]), Err(GridError::BadArg));
    }
}
