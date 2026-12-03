//! The engine's one case fold, for the hash map's keys with case ignored: Unicode FULL case folding (CaseFolding.txt,
//! statuses C and F, through utf8proc), one codepoint at a time.
//!
//! The part of `engine/src/casefold.zig` (stzlib 9f08c4dec) hashmap.zig reaches -- `FoldIter`, `compare`, `eql` --
//! ported function for function. An ASCII byte folds by `ascii.lower` (A-Z to a-z) with no call into utf8proc; a byte
//! that does not start valid UTF-8 folds to BAD_BYTE + the byte, above every codepoint, so it equals no codepoint.

use crate::ffi;

/// What a byte that does not start valid UTF-8 folds to, plus the byte.
pub const BAD_BYTE: i32 = 0x11_0000;

/// ascii.zig's `lower`.
fn lower(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b | 0x20 } else { b }
}

/// The folded codepoints of a text, one at a time.
struct FoldIter<'a> {
    s: &'a [u8],
    pos: usize,
    /// a full fold is at most 3 codepoints
    buf: [i32; 4],
    n: usize,
    k: usize,
}

impl<'a> FoldIter<'a> {
    fn new(s: &'a [u8]) -> FoldIter<'a> {
        FoldIter { s, pos: 0, buf: [0; 4], n: 0, k: 0 }
    }

    fn next_cp(&mut self) -> Option<i32> {
        if self.k < self.n {
            let cp = self.buf[self.k];
            self.k += 1;
            return Some(cp);
        }
        let b = *self.s.get(self.pos)?;
        if b < 0x80 {
            self.pos += 1;
            return Some(i32::from(lower(b)));
        }
        let rest = &self.s[self.pos..];
        let len = isize::try_from(rest.len()).expect("a text is shorter than isize::MAX bytes");
        let mut cp: i32 = 0;
        // SAFETY: rest is `len` readable bytes; cp is a live i32 utf8proc writes one codepoint to.
        let used = unsafe { ffi::utf8proc_iterate(rest.as_ptr(), len, &mut cp) };
        if used < 1 {
            self.pos += 1;
            return Some(BAD_BYTE + i32::from(b));
        }
        self.pos += usize::try_from(used).expect("utf8proc read a positive count of bytes");
        let cap = isize::try_from(self.buf.len()).expect("4 fits an isize");
        // SAFETY: buf is `cap` writable i32s; the options carry no CHARBOUND, so a null last_boundclass is not read.
        let m = unsafe {
            ffi::utf8proc_decompose_char(cp, self.buf.as_mut_ptr(), cap, ffi::CASEFOLD, std::ptr::null_mut())
        };
        if m < 1 || m > cap {
            return Some(cp);
        }
        self.n = usize::try_from(m).expect("m is from 1 to 4 here");
        self.k = 1;
        Some(self.buf[0])
    }
}

/// Folded order of two texts: codepoint by codepoint, then the shorter first. An ASCII prefix is compared with no
/// call into utf8proc.
pub fn compare(a: &[u8], b: &[u8]) -> i32 {
    let mut i: usize = 0;
    while i < a.len() && i < b.len() && a[i] < 0x80 && b[i] < 0x80 {
        let la = lower(a[i]);
        let lb = lower(b[i]);
        if la < lb {
            return -1;
        }
        if la > lb {
            return 1;
        }
        i += 1;
    }
    // a full fold never yields nothing, so a side with bytes left is longer
    if i == a.len() {
        return if i == b.len() { 0 } else { -1 };
    }
    if i == b.len() {
        return 1;
    }
    let mut ia = FoldIter::new(&a[i..]);
    let mut ib = FoldIter::new(&b[i..]);
    loop {
        match (ia.next_cp(), ib.next_cp()) {
            (None, None) => return 0,
            (None, Some(_)) => return -1,
            (Some(_), None) => return 1,
            (Some(x), Some(y)) => {
                if x < y {
                    return -1;
                }
                if x > y {
                    return 1;
                }
            }
        }
    }
}

/// True when the two texts are equal with case ignored.
pub fn eql(a: &[u8], b: &[u8]) -> bool {
    compare(a, b) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    // casefold.zig's test block, by hand from CaseFolding.txt
    #[test]
    fn equal_across_scripts_and_byte_lengths() {
        assert!(eql("αβγ".as_bytes(), "ΑΒΓ".as_bytes()));
        assert!(eql("straße".as_bytes(), b"STRASSE"));
        assert!(eql("\u{212A}".as_bytes(), b"k"));
        assert!(eql("ς".as_bytes(), "Σ".as_bytes()));
        assert!(!eql("é".as_bytes(), "e\u{0301}".as_bytes()));
        assert!(!eql("\u{0131}".as_bytes(), b"i"));
        assert!(eql(&[0xFF], &[0xFF]));
        assert!(!eql(&[0xFF], &[0xFE]));
    }
}
