//! permessage-deflate (RFC 7692), ported from `engine/src/ws_deflate.zig` at stzlib 9f08c4dec: raw DEFLATE over the
//! vendored zlib, each message flushed with Z_SYNC_FLUSH and sent without the four bytes 00 00 ff ff that flush leaves
//! at its end (the receiver puts them back); the window carried from one message to the next unless a
//! no_context_takeover parameter says otherwise; inflation bounded on its OUTPUT, so a decompression bomb costs at
//! most the limit and one chunk.

use crate::ffi;
use std::ffi::{c_int, c_uint};

const CHUNK: usize = 64 * 1024;

/// The four bytes a Z_SYNC_FLUSH ends with; sent never, restored on receipt.
pub const TAIL: [u8; 4] = [0x00, 0x00, 0xff, 0xff];

fn stream_size() -> c_int {
    c_int::try_from(std::mem::size_of::<ffi::ZStream>()).unwrap_or(c_int::MAX)
}

/// A raw deflater. The stream is boxed: zlib keeps a pointer back to it, so it must not move once started.
pub struct Deflater {
    z: Option<Box<ffi::ZStream>>,
}

// SAFETY: the z_stream and the state zlib allocated for it belong to this value alone; zlib keeps no thread-local
// state, and every use goes through the owning client's lock, so moving it to another thread is sound.
unsafe impl Send for Deflater {}

impl Default for Deflater {
    fn default() -> Self {
        Deflater { z: None }
    }
}

impl Deflater {
    pub fn ready(&self) -> bool {
        self.z.is_some()
    }

    /// Starts (or restarts with a new window) a raw deflater; window_bits is 9..15.
    pub fn init(&mut self, window_bits: u8) -> bool {
        self.end();
        let mut z = Box::new(ffi::ZStream::zeroed());
        // SAFETY: z is a zeroed z_stream at a stable address; zlibVersion answers zlib's static text.
        let rc = unsafe {
            ffi::deflateInit2_(
                &mut *z,
                ffi::Z_DEFAULT_COMPRESSION,
                ffi::Z_DEFLATED,
                -c_int::from(window_bits),
                8,
                ffi::Z_DEFAULT_STRATEGY,
                ffi::zlibVersion(),
                stream_size(),
            )
        };
        if rc != ffi::Z_OK {
            return false;
        }
        self.z = Some(z);
        true
    }

    fn end(&mut self) {
        if let Some(mut z) = self.z.take() {
            // SAFETY: z was started by deflateInit2_ and is ended once.
            unsafe { ffi::deflateEnd(&mut *z) };
        }
    }

    /// Forgets the window: the next message references nothing before it.
    pub fn reset(&mut self) {
        if let Some(z) = self.z.as_mut() {
            // SAFETY: z is a started deflate stream.
            unsafe { ffi::deflateReset(&mut **z) };
        }
    }

    /// Compresses `input` as one message into `out` (cleared first), without the tail.
    pub fn compress(&mut self, input: &[u8], out: &mut Vec<u8>) -> bool {
        let Some(z) = self.z.as_mut() else { return false };
        let Ok(avail) = c_uint::try_from(input.len()) else { return false };
        out.clear();
        z.next_in = input.as_ptr();
        z.avail_in = avail;
        let mut chunk = vec![0u8; CHUNK];
        loop {
            z.next_out = chunk.as_mut_ptr();
            z.avail_out = c_uint::try_from(CHUNK).unwrap_or(c_uint::MAX);
            let before = z.avail_out;
            // SAFETY: next_in names `input` (alive for the call) and next_out names `chunk`, with their lengths.
            let rc = unsafe { ffi::deflate(&mut **z, ffi::Z_SYNC_FLUSH) };
            if rc != ffi::Z_OK && rc != ffi::Z_BUF_ERROR {
                return false;
            }
            let produced = usize::try_from(before - z.avail_out).unwrap_or(0);
            out.extend_from_slice(&chunk[..produced]);
            // zlib asks to be called again, with the same flush, until it leaves room unused
            if z.avail_out != 0 {
                break;
            }
        }
        z.next_in = std::ptr::null();
        z.next_out = std::ptr::null_mut();
        if out.len() >= 4 && out[out.len() - 4..] == TAIL {
            out.truncate(out.len() - 4);
        }
        true
    }
}

impl Drop for Deflater {
    fn drop(&mut self) {
        self.end();
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum InflateResult {
    Ok,
    TooLarge,
    Bad,
    Oom,
}

/// A raw inflater, boxed for the same reason as the deflater.
pub struct Inflater {
    z: Option<Box<ffi::ZStream>>,
}

// SAFETY: as for Deflater
unsafe impl Send for Inflater {}

impl Default for Inflater {
    fn default() -> Self {
        Inflater { z: None }
    }
}

impl Inflater {
    fn init(&mut self) -> bool {
        self.end();
        let mut z = Box::new(ffi::ZStream::zeroed());
        // SAFETY: z is a zeroed z_stream at a stable address.
        let rc = unsafe { ffi::inflateInit2_(&mut *z, -15, ffi::zlibVersion(), stream_size()) };
        if rc != ffi::Z_OK {
            return false;
        }
        self.z = Some(z);
        true
    }

    fn end(&mut self) {
        if let Some(mut z) = self.z.take() {
            // SAFETY: z was started by inflateInit2_ and is ended once.
            unsafe { ffi::inflateEnd(&mut *z) };
        }
    }

    /// Inflates `input` (one message without its tail) into `out` (cleared first), bounded by `limit` bytes.
    pub fn run(&mut self, input: &[u8], out: &mut Vec<u8>, limit: u64) -> InflateResult {
        out.clear();
        if self.z.is_none() && !self.init() {
            return InflateResult::Oom;
        }
        if c_uint::try_from(input.len()).is_err() {
            return InflateResult::TooLarge;
        }
        let r1 = self.feed(input, out, limit);
        if r1 != InflateResult::Ok {
            return r1;
        }
        self.feed(&TAIL, out, limit)
    }

    fn feed(&mut self, input: &[u8], out: &mut Vec<u8>, limit: u64) -> InflateResult {
        let Some(z) = self.z.as_mut() else { return InflateResult::Oom };
        z.next_in = input.as_ptr();
        z.avail_in = c_uint::try_from(input.len()).unwrap_or(c_uint::MAX);
        let mut chunk = vec![0u8; CHUNK];
        let result = loop {
            // one chunk per call: the limit is checked between calls, so it is what bounds a bomb
            z.next_out = chunk.as_mut_ptr();
            z.avail_out = c_uint::try_from(CHUNK).unwrap_or(c_uint::MAX);
            let before = z.avail_out;
            // SAFETY: next_in names `input` and next_out names `chunk`, both alive for the call, with their lengths.
            let rc = unsafe { ffi::inflate(&mut **z, ffi::Z_SYNC_FLUSH) };
            let produced = usize::try_from(before - z.avail_out).unwrap_or(0);
            out.extend_from_slice(&chunk[..produced]);
            if u64::try_from(out.len()).unwrap_or(u64::MAX) > limit {
                break InflateResult::TooLarge;
            }
            match rc {
                ffi::Z_OK => {
                    // all input taken and room left over: this feed is done
                    if z.avail_in == 0 && z.avail_out != 0 {
                        break InflateResult::Ok;
                    }
                }
                ffi::Z_STREAM_END => {
                    // a final block ended the stream; the next message starts on a fresh one
                    // SAFETY: z is a started inflate stream.
                    unsafe { ffi::inflateReset(&mut **z) };
                    break InflateResult::Ok;
                }
                ffi::Z_BUF_ERROR => {
                    // no progress possible: with input exhausted that is simply the end
                    break if z.avail_in == 0 { InflateResult::Ok } else { InflateResult::Bad };
                }
                ffi::Z_MEM_ERROR => break InflateResult::Oom,
                _ => break InflateResult::Bad,
            }
        };
        z.next_in = std::ptr::null();
        z.next_out = std::ptr::null_mut();
        result
    }
}

impl Drop for Inflater {
    fn drop(&mut self) {
        self.end();
    }
}

// ---- the extension's parameters (RFC 7692 section 7.1) ---------------------------------------------------------------------

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Params {
    pub server_nct: bool,
    pub client_nct: bool,
    /// 0: not present
    pub server_bits: u8,
    pub client_bits_present: bool,
    pub client_bits: u8,
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t')
}

fn window_bits(v: &str) -> Option<u8> {
    let n = crate::util::parse_u8(v.trim_matches(|c| c == ' ' || c == '\t' || c == '"').as_bytes())?;
    if !(8..=15).contains(&n) {
        return None;
    }
    Some(n)
}

/// Parses ONE extension offer or answer: `permessage-deflate; param; param=v`. None when it names another extension,
/// repeats a parameter, carries one this engine does not know, or gives a window outside 8..15.
pub fn parse_offer(text: &str) -> Option<Params> {
    let mut it = text.split(';');
    let name = trim(it.next()?);
    if !name.eq_ignore_ascii_case("permessage-deflate") {
        return None;
    }
    let mut p = Params::default();
    let (mut snct, mut cnct, mut sbits, mut cbits) = (false, false, false, false);
    for raw in it {
        let param = trim(raw);
        if param.is_empty() {
            return None;
        }
        let mut kv = param.split('=');
        let k = trim(kv.next().unwrap_or(""));
        let v = kv.next();
        if k.eq_ignore_ascii_case("server_no_context_takeover") {
            if snct || v.is_some() {
                return None;
            }
            snct = true;
            p.server_nct = true;
        } else if k.eq_ignore_ascii_case("client_no_context_takeover") {
            if cnct || v.is_some() {
                return None;
            }
            cnct = true;
            p.client_nct = true;
        } else if k.eq_ignore_ascii_case("server_max_window_bits") {
            if sbits {
                return None;
            }
            sbits = true;
            p.server_bits = window_bits(v?)?;
        } else if k.eq_ignore_ascii_case("client_max_window_bits") {
            if cbits {
                return None;
            }
            cbits = true;
            p.client_bits_present = true;
            if let Some(vv) = v {
                p.client_bits = window_bits(vv)?;
            }
        } else {
            return None;
        }
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::{Deflater, InflateResult, Inflater, parse_offer};

    #[test]
    fn rfc_7692_hello() {
        let mut d = Deflater::default();
        assert!(d.init(15));
        let mut out = Vec::new();
        assert!(d.compress(b"Hello", &mut out));
        assert_eq!(out, [0xf2, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00]);
        assert!(d.compress(b"Hello", &mut out));
        assert_eq!(out, [0xf2, 0x00, 0x11, 0x00, 0x00]);
        let mut i = Inflater::default();
        let mut back = Vec::new();
        assert_eq!(i.run(&[0xf2, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00], &mut back, 100), InflateResult::Ok);
        assert_eq!(back, b"Hello");
        assert_eq!(i.run(&[0xf2, 0x00, 0x11, 0x00, 0x00], &mut back, 100), InflateResult::Ok);
        assert_eq!(back, b"Hello");
        assert_eq!(i.run(&[0xf2, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00], &mut back, 3), InflateResult::TooLarge);
    }

    #[test]
    fn offers() {
        assert!(parse_offer("permessage-deflate").is_some());
        assert!(parse_offer("permessage-deflate; bogus").is_none());
        assert!(parse_offer("x-other").is_none());
        assert!(parse_offer("permessage-deflate; server_max_window_bits=7").is_none());
        let p = parse_offer("permessage-deflate; client_max_window_bits").unwrap();
        assert!(p.client_bits_present);
    }
}
