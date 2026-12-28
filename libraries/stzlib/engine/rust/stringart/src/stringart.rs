//! The stringart group: padding, centring, repeating, boxing, indenting and cutting a text -- ported from
//! `engine/src/stringart.zig` at stzlib 9f08c4dec, function by function. Every width and length is in BYTES, as
//! stringart.zig measures them: e-acute takes two places, a cut can fall inside it, and `visible_len` answers bytes.
//! A pad, border, corner or line character is one byte, passed as its code.
//!
//! Differences from the Zig column, each in the group's report:
//! * every answer is whole. The Zig bridge gives each function a 4,096-byte buffer on its stack; `repeat_str` cuts
//!   its answer there (MAX_LINE), and the seven others write PAST it, with no check, when the answer is longer;
//! * a character code past 255 or below 0 is refused (the seam reads it as a u16, this file checks the byte); the
//!   bridge's `@intFromFloat` into a u8 stops the host there;
//! * an answer there is no memory for is refused (`stz_seam::room`), where a plain allocation would end the program;
//! * an answer longer than the longest text Haro's seam carries (4,294,967,295 bytes) is refused, never cut; only a
//!   repeat or an indent of a text near that size can ask for one;
//! * stringart.zig's file-level `out_buf` and `out_len` are written and read by nothing: not ported.

/// The longest text Haro's seam carries: its length crosses as a u32.
fn fits(len: usize) -> Result<(), String> {
    if u32::try_from(len).is_ok() {
        Ok(())
    } else {
        Err(format!("the answer would be {len} bytes, past the longest text Haro holds (4,294,967,295 bytes)"))
    }
}

/// An empty text with this many bytes of room, or the refusal.
fn room(bytes: usize) -> Result<Vec<u8>, String> {
    stz_seam::room(Some(bytes))
}

/// A character code as the byte the bridge's `@intFromFloat(..) : u8` reads.
fn byte(code: u16, what: &str) -> Result<u8, String> {
    u8::try_from(code).map_err(|_| format!("the {what} code {code} is no byte (0 to 255)"))
}

/// A positive i32 as a size (the callers test it first).
fn size(n: i32) -> usize {
    usize::try_from(n).unwrap_or(0)
}

pub fn pad_left(src: &[u8], total_width: i32, pad_char: u16) -> Result<Vec<u8>, String> {
    let pad = byte(pad_char, "pad")?;
    if total_width <= 0 {
        return Ok(Vec::new());
    }
    let tw = size(total_width);
    if src.len() >= tw {
        return Ok(src.to_vec());
    }
    let mut out = room(tw)?;
    out.resize(tw - src.len(), pad);
    out.extend_from_slice(src);
    Ok(out)
}

pub fn pad_right(src: &[u8], total_width: i32, pad_char: u16) -> Result<Vec<u8>, String> {
    let pad = byte(pad_char, "pad")?;
    if total_width <= 0 {
        return Ok(Vec::new());
    }
    let tw = size(total_width);
    if src.len() >= tw {
        return Ok(src.to_vec());
    }
    let mut out = room(tw)?;
    out.extend_from_slice(src);
    out.resize(tw, pad);
    Ok(out)
}

/// The odd place, when there is one, goes to the right.
pub fn center(src: &[u8], total_width: i32, pad_char: u16) -> Result<Vec<u8>, String> {
    let pad = byte(pad_char, "pad")?;
    if total_width <= 0 {
        return Ok(Vec::new());
    }
    let tw = size(total_width);
    if src.len() >= tw {
        return Ok(src.to_vec());
    }
    let pad_total = tw - src.len();
    let left_pad = pad_total / 2;
    let right_pad = pad_total - left_pad;
    let mut out = room(tw)?;
    out.resize(left_pad, pad);
    out.extend_from_slice(src);
    out.resize(left_pad + src.len() + right_pad, pad);
    Ok(out)
}

/// `count` copies of the text, whole (stringart.zig stops at 4,096 bytes).
pub fn repeat(src: &[u8], count: i32) -> Result<Vec<u8>, String> {
    if count <= 0 || src.is_empty() {
        return Ok(Vec::new());
    }
    let n = size(count);
    // stringart.zig: src_len * n, checked as ReleaseSafe checks it (it cannot overflow 64 bits: n < 2^31)
    let total = src.len() * n;
    fits(total)?;
    let mut out = room(total)?;
    out.extend_from_slice(src);
    // what is written is copied again, doubling, so that a short text costs no more than a long one
    while out.len() < total {
        out.extend_from_within(..out.len().min(total - out.len()));
    }
    Ok(out)
}

/// The border, the text cut or padded with spaces to `width - 2` bytes, the border.
pub fn box_line(src: &[u8], width: i32, border: u16) -> Result<Vec<u8>, String> {
    let b = byte(border, "border")?;
    if width <= 2 {
        return Ok(Vec::new());
    }
    let w = size(width);
    let inner = w - 2;
    let mut out = room(w)?;
    out.push(b);
    if src.len() >= inner {
        out.extend_from_slice(&src[..inner]);
    } else {
        out.extend_from_slice(src);
        out.resize(1 + inner, b' ');
    }
    out.push(b);
    Ok(out)
}

/// A corner, `width - 2` line characters, a corner.
pub fn box_top(width: i32, corner: u16, horiz: u16) -> Result<Vec<u8>, String> {
    let c = byte(corner, "corner")?;
    let h = byte(horiz, "line")?;
    if width <= 2 {
        return Ok(Vec::new());
    }
    let w = size(width);
    let mut out = room(w)?;
    out.resize(w, h);
    out[0] = c;
    out[w - 1] = c;
    Ok(out)
}

/// `spaces` spaces before the text; the text as it is for 0 or less.
pub fn indent(src: &[u8], spaces: i32) -> Result<Vec<u8>, String> {
    if spaces <= 0 {
        return Ok(src.to_vec());
    }
    let sp = size(spaces);
    fits(sp + src.len())?;
    let mut out = room(sp + src.len())?;
    out.resize(sp, b' ');
    out.extend_from_slice(src);
    Ok(out)
}

/// The text cut to `max_width` bytes, its last three "..."; points only when the width is 3 or less.
pub fn truncate(src: &[u8], max_width: i32) -> Vec<u8> {
    if max_width <= 0 {
        return Vec::new();
    }
    let mw = size(max_width);
    if src.len() <= mw {
        return src.to_vec();
    }
    if mw <= 3 {
        return vec![b'.'; mw];
    }
    let mut out = src[..mw - 3].to_vec();
    out.extend_from_slice(b"...");
    out
}

/// The text's length in BYTES, as stringart.zig answers it.
pub fn visible_len(src: &[u8]) -> usize {
    src.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zig_files_tests() {
        assert_eq!(pad_left(b"hi", 6, 32).unwrap(), b"    hi");
        assert_eq!(pad_right(b"hi", 6, 46).unwrap(), b"hi....");
        assert_eq!(center(b"hi", 8, 32).unwrap(), b"   hi   ");
        assert_eq!(repeat(b"ab", 3).unwrap(), b"ababab");
        assert_eq!(box_top(10, 43, 45).unwrap(), b"+--------+");
        assert_eq!(box_line(b"hi", 10, 124).unwrap(), b"|hi      |");
        assert_eq!(indent(b"hello", 4).unwrap(), b"    hello");
        assert_eq!(truncate(b"hello world", 8), b"hello...");
        assert_eq!(truncate(b"hi", 8), b"hi");
        assert!(pad_left(b"a", 3, 256).is_err());
    }
}
