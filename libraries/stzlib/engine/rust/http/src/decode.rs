//! A compressed answer read back to its own bytes (HTTP-GZIP-01), as the vendored libcurl 8.24 does it
//! (lib/content_encoding.c): the encodings of the answer's Content-Encoding, undone in the reverse of the order they are
//! listed in; gzip (and x-gzip), deflate, identity (and none); at most five; a name it does not know refused when a body
//! byte arrives, not before. It happens only when the request named the `acceptencoding` option: otherwise the body is
//! given as it came.
//!
//! What libcurl accepts and refuses is kept: a gzip stream may be a zlib one; a deflate stream without its zlib header is
//! read as a raw one, with up to four bytes after its end; a second gzip member, other bytes after the end, and a stream
//! cut before its end are refused.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::time::Instant;

/// What `acceptencoding=` with no value asks for: every encoding read here, in libcurl's order.
pub const ALL: &[u8] = b"deflate, gzip";
/// libcurl's MAX_ENCODE_STACK.
const MAX_STACK: usize = 5;
const CHUNK: usize = 16 * 1024;
/// How many output chunks between two looks at the clock.
const CLOCK_EVERY: u32 = 64;

/// Why a body could not be decoded, in the words of curl_easy_strerror where libcurl has them.
#[derive(Debug, PartialEq)]
pub enum Bad {
    /// CURLE_BAD_CONTENT_ENCODING
    Encoding,
    /// CURLE_WRITE_ERROR: bytes after the end of the stream
    After,
    /// the request's time ran out while decoding
    Timeout,
    /// the receiver refused a piece
    Sink,
}

/// z_stream (zlib.h line 86), field for field; on Windows `uLong` is 32 bits, which `c_ulong` is.
#[repr(C)]
struct ZStream {
    next_in: *const u8,
    avail_in: c_uint,
    total_in: c_ulong,
    next_out: *mut u8,
    avail_out: c_uint,
    total_out: c_ulong,
    msg: *const c_char,
    state: *mut c_void,
    /// alloc_func and free_func: null, so zlib uses its own allocator
    zalloc: *mut c_void,
    zfree: *mut c_void,
    opaque: *mut c_void,
    data_type: c_int,
    adler: c_ulong,
    reserved: c_ulong,
}

// zlib.h lines 170 to 184
const Z_BLOCK: c_int = 5;
const Z_OK: c_int = 0;
const Z_STREAM_END: c_int = 1;
const Z_DATA_ERROR: c_int = -3;
const Z_BUF_ERROR: c_int = -5;
/// zconf.h's MAX_WBITS, and with 32 added: read gzip or zlib, whichever the stream's head says.
const ZLIB: c_int = 15;
const GZIP_OR_ZLIB: c_int = 15 + 32;

unsafe extern "C" {
    fn zlibVersion() -> *const c_char;
    fn inflateInit2_(strm: *mut ZStream, window_bits: c_int, version: *const c_char, stream_size: c_int) -> c_int;
    fn inflate(strm: *mut ZStream, flush: c_int) -> c_int;
    fn inflateReset2(strm: *mut ZStream, window_bits: c_int) -> c_int;
    fn inflateEnd(strm: *mut ZStream) -> c_int;
}

#[derive(Clone, Copy, PartialEq)]
enum At {
    /// nothing decoded yet: a deflate stream may still be started again as a raw one
    Fresh,
    Inflating,
    /// a raw stream has ended; so many bytes after it are still let pass
    Trailer(usize),
    Ended,
}

struct Inflate {
    // boxed: zlib keeps a pointer back to the stream, so it must not move once started
    z: Box<ZStream>,
    gzip: bool,
    raw: bool,
    at: At,
    /// a byte has been given to it
    touched: bool,
}

impl Inflate {
    fn new(gzip: bool) -> Result<Inflate, Bad> {
        let mut z = Box::new(ZStream {
            next_in: std::ptr::null(),
            avail_in: 0,
            total_in: 0,
            next_out: std::ptr::null_mut(),
            avail_out: 0,
            total_out: 0,
            msg: std::ptr::null(),
            state: std::ptr::null_mut(),
            zalloc: std::ptr::null_mut(),
            zfree: std::ptr::null_mut(),
            opaque: std::ptr::null_mut(),
            data_type: 0,
            adler: 0,
            reserved: 0,
        });
        let size = c_int::try_from(size_of::<ZStream>()).map_err(|_| Bad::Encoding)?;
        let bits = if gzip { GZIP_OR_ZLIB } else { ZLIB };
        // SAFETY: z is a zeroed z_stream at a stable address; zlibVersion answers zlib's static text.
        if unsafe { inflateInit2_(&mut *z, bits, zlibVersion(), size) } != Z_OK {
            return Err(Bad::Encoding);
        }
        Ok(Inflate { z, gzip, raw: false, at: At::Fresh, touched: false })
    }

    fn feed(&mut self, data: &[u8], next: &mut [Stage], end: Option<Instant>, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Bad> {
        match self.at {
            At::Ended => return Err(Bad::After),
            At::Trailer(left) => return self.trailer(left, data.len()),
            At::Fresh | At::Inflating => {}
        }
        self.touched = true;
        self.z.next_in = data.as_ptr();
        self.z.avail_in = c_uint::try_from(data.len()).map_err(|_| Bad::Encoding)?;
        let mut out = [0u8; CHUNK];
        let mut rounds = 0;
        loop {
            rounds += 1;
            if rounds > CLOCK_EVERY {
                rounds = 0;
                if end.is_some_and(|e| Instant::now() >= e) {
                    return Err(Bad::Timeout);
                }
            }
            self.z.next_out = out.as_mut_ptr();
            self.z.avail_out = c_uint::try_from(CHUNK).unwrap_or(0);
            // SAFETY: the stream was started by inflateInit2_; next_in is within `data`, avail_in the bytes left of it;
            // next_out and avail_out are `out`, whole.
            let rc = unsafe { inflate(&mut *self.z, Z_BLOCK) };
            let made = CHUNK - usize::try_from(self.z.avail_out).unwrap_or(CHUNK);
            if made > 0 && (rc == Z_OK || rc == Z_STREAM_END) {
                self.at = At::Inflating;
                feed(next, &out[..made], end, sink)?;
            }
            match rc {
                // there may be more held in zlib's own state
                Z_OK => {}
                Z_BUF_ERROR => break,
                Z_STREAM_END => {
                    let left = usize::try_from(self.z.avail_in).unwrap_or(usize::MAX);
                    return self.trailer(if self.raw { 4 } else { 0 }, left);
                }
                // some servers send a deflate stream without its zlib header
                Z_DATA_ERROR if self.at == At::Fresh && !self.gzip && !self.raw => {
                    // SAFETY: the stream was started by inflateInit2_.
                    if unsafe { inflateReset2(&mut *self.z, -ZLIB) } != Z_OK {
                        return Err(Bad::Encoding);
                    }
                    self.raw = true;
                    self.at = At::Inflating;
                    self.z.next_in = data.as_ptr();
                    self.z.avail_in = c_uint::try_from(data.len()).map_err(|_| Bad::Encoding)?;
                }
                _ => return Err(Bad::Encoding),
            }
        }
        if !data.is_empty() {
            self.at = At::Inflating;
        }
        Ok(())
    }

    /// `got` bytes after the end of the stream, of which `allowed` may pass.
    fn trailer(&mut self, allowed: usize, got: usize) -> Result<(), Bad> {
        self.at = if got < allowed { At::Trailer(allowed - got) } else { At::Ended };
        if got > allowed { Err(Bad::After) } else { Ok(()) }
    }
}

impl Drop for Inflate {
    fn drop(&mut self) {
        // SAFETY: the stream was started by inflateInit2_ and is ended once, here.
        unsafe { inflateEnd(&mut *self.z) };
    }
}

enum Stage {
    Identity,
    Inflate(Inflate),
    Unknown,
}

fn feed(stages: &mut [Stage], data: &[u8], end: Option<Instant>, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Bad> {
    if data.is_empty() {
        return Ok(());
    }
    let Some((first, next)) = stages.split_first_mut() else {
        return if sink(data) { Ok(()) } else { Err(Bad::Sink) };
    };
    match first {
        Stage::Identity => feed(next, data, end, sink),
        Stage::Inflate(i) => i.feed(data, next, end, sink),
        Stage::Unknown => Err(Bad::Encoding),
    }
}

/// What undoes an answer's encodings, piece by piece.
pub struct Decoder {
    /// the last encoding listed first: it was applied last
    stages: Vec<Stage>,
    end: Option<Instant>,
}

impl Decoder {
    /// From the values of the answer's Content-Encoding headers, in their order.
    pub fn new<'a>(values: impl Iterator<Item = &'a [u8]>, end: Option<Instant>) -> Result<Decoder, Bad> {
        let mut stages = Vec::new();
        for v in values {
            for name in v.split(|&c| c == b',') {
                let name = name.trim_ascii().to_ascii_lowercase();
                if name.is_empty() {
                    continue;
                }
                if stages.len() >= MAX_STACK {
                    return Err(Bad::Encoding);
                }
                stages.push(match name.as_slice() {
                    b"identity" | b"none" => Stage::Identity,
                    b"gzip" | b"x-gzip" => Stage::Inflate(Inflate::new(true)?),
                    b"deflate" => Stage::Inflate(Inflate::new(false)?),
                    _ => Stage::Unknown,
                });
            }
        }
        stages.reverse();
        Ok(Decoder { stages, end })
    }

    /// Whether the body can come out longer than it arrived.
    pub fn grows(&self) -> bool {
        self.stages.iter().any(|s| matches!(s, Stage::Inflate(_)))
    }

    pub fn feed(&mut self, data: &[u8], sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), Bad> {
        feed(&mut self.stages, data, self.end, sink)
    }

    /// The body has ended: a stream begun and not finished is refused.
    pub fn finish(&self) -> Result<(), Bad> {
        let cut = |s: &Stage| matches!(s, Stage::Inflate(i) if i.touched && matches!(i.at, At::Fresh | At::Inflating));
        if self.stages.iter().any(cut) { Err(Bad::Encoding) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::{Bad, Decoder};

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// Decoded in pieces of `step` bytes.
    fn run(enc: &str, data: &[u8], step: usize) -> Result<Vec<u8>, Bad> {
        let mut d = Decoder::new([enc.as_bytes()].into_iter(), None)?;
        let mut out = Vec::new();
        for p in data.chunks(step) {
            d.feed(p, &mut |b| {
                out.extend_from_slice(b);
                true
            })?;
        }
        d.finish()?;
        Ok(out)
    }

    // python -I: gzip.compress(b"hello gzip " * 20, mtime=0), zlib.compress(...), and the raw stream inside it
    const PLAIN: &[u8] = b"hello gzip ";
    const GZ: &str = "1f8b08000000000002ffcb48cdc9c95748afca2c50c8186e4c00d994fbacdc000000";
    const ZL: &str = "789ccb48cdc9c95748afca2c50c8186e4c001b995119";

    #[test]
    fn each_encoding_whole_and_in_pieces() {
        let want = PLAIN.repeat(20);
        let (gz, zl) = (hex(GZ), hex(ZL));
        let raw = &zl[2..zl.len() - 4];
        for step in [1, 2, 7, 4096] {
            assert_eq!(run("gzip", &gz, step).as_ref(), Ok(&want));
            assert_eq!(run("X-Gzip", &gz, step).as_ref(), Ok(&want));
            assert_eq!(run("deflate", &zl, step).as_ref(), Ok(&want));
            // the gzip reader reads a zlib stream too
            assert_eq!(run("gzip", &zl, step).as_ref(), Ok(&want));
            assert_eq!(run(" identity , ,none", &gz, step).as_ref(), Ok(&gz));
        }
        assert_eq!(run("deflate", raw, 4096).as_ref(), Ok(&want));
        // a raw stream lets four bytes pass after its end, together or apart, and no fifth
        assert_eq!(run("deflate", &zl[2..], 4096).as_ref(), Ok(&want));
        assert_eq!(run("deflate", &[raw, b"12345"].concat(), 4096), Err(Bad::After));
    }

    #[test]
    fn what_is_refused() {
        let gz = hex(GZ);
        assert_eq!(run("gzip", &gz[..gz.len() - 1], 4096), Err(Bad::Encoding));
        assert_eq!(run("gzip", b"not gzip", 4096), Err(Bad::Encoding));
        assert_eq!(run("deflate", b"not deflate", 4096), Err(Bad::Encoding));
        assert_eq!(run("gzip", &[gz.clone(), gz.clone()].concat(), 4096), Err(Bad::After));
        assert_eq!(run("br", b"x", 4096), Err(Bad::Encoding));
        // no byte, no refusal
        assert_eq!(run("br", b"", 4096), Ok(Vec::new()));
        assert_eq!(run("gzip", b"", 4096), Ok(Vec::new()));
        assert!(run("none,none,none,none,none", b"x", 1).is_ok());
        assert_eq!(run("none,none,none,none,none,none", b"", 1), Err(Bad::Encoding));
        let mut d = Decoder::new([&b"gzip"[..]].into_iter(), None).unwrap();
        assert_eq!(d.feed(&gz, &mut |_| false), Err(Bad::Sink));
        let mut wrong = gz.clone();
        let at = wrong.len() - 6;
        wrong[at] ^= 1; // its checksum
        assert_eq!(run("gzip", &wrong, 4096), Err(Bad::Encoding));
    }
}
