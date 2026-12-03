//! STZM, the message-plane wire format, ported from engine/src/stzm.zig at stzlib 9f08c4dec. One frame carries one
//! value (a number, a text, or a list of them, nested):
//!
//!   off  0: magic "STZM"          (4)
//!   off  4: u8 version 1          (1)
//!   off  5: u8 flags              (1)      bit 16 set: the payload is msgpack, clear: STZB
//!   off  6: u32 LE payload_len    (4)
//!   off 10: u64 LE correlation_id (8)
//!   off 18: hmac                  (32, all zero when unsigned)
//!   off 50: payload               (payload_len bytes)
//!
//! It reads bytes a peer sends, so every read is bounds-checked and a hostile length reads as "not complete" or
//! "malformed", never past the buffer. The pack and unpack of the bridge (ring_bridge_reactor.zig) are here too, with
//! the Haro side in native.rs; their last status, correlation id and flags are process-wide, as the bridge's are.
//!
//! Differences from the Zig column: a frame is built whole -- the Zig bridge packs into a 4 MiB buffer and answers an
//! empty text past it -- up to what the header's u32 length can say; a nested list is walked with a stack of its own,
//! not by recursion, so no depth stops the host.

use crate::calib;
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};

pub const MAGIC: &[u8; 4] = b"STZM";
pub const VERSION: u8 = 1;
pub const HEADER_LEN: usize = 50;
pub const FLAG_MSGPACK: u8 = 16;

const STZB_NUM: u8 = 0x01;
const STZB_STR: u8 = 0x02;
const STZB_LIST: u8 = 0x03;

/// The payload encoding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Enc {
    Stzb,
    Msgpack,
}

pub struct Header {
    pub flags: u8,
    pub payload_len: u32,
    pub corr_id: u64,
}

/// True unless the bytes already PROVE they are no STZM stream (a magic or version that differs); a short prefix of a
/// good header stays true.
pub fn magic_ok(bytes: &[u8]) -> bool {
    let n = bytes.len().min(MAGIC.len());
    if bytes[..n] != MAGIC[..n] {
        return false;
    }
    !(bytes.len() > 4 && bytes[4] != VERSION)
}

pub fn parse_header(bytes: &[u8]) -> Option<Header> {
    if bytes.len() < HEADER_LEN || !magic_ok(bytes) {
        return None;
    }
    let mut l = [0u8; 4];
    l.copy_from_slice(&bytes[6..10]);
    let mut c = [0u8; 8];
    c.copy_from_slice(&bytes[10..18]);
    Some(Header { flags: bytes[5], payload_len: u32::from_le_bytes(l), corr_id: u64::from_le_bytes(c) })
}

/// Total length of the first complete frame in `bytes`, or None while it is incomplete (or not yet provably a frame).
pub fn frame_len(bytes: &[u8]) -> Option<usize> {
    let h = parse_header(bytes)?;
    let need = u64::try_from(HEADER_LEN).ok()? + u64::from(h.payload_len);
    let have = u64::try_from(bytes.len()).ok()?;
    if have >= need { usize::try_from(need).ok() } else { None }
}

/// stzenginestzmframelen: the frame's length, 0 when there is none.
pub fn frame_len_or_zero(bytes: &[u8]) -> usize {
    frame_len(bytes).unwrap_or(0)
}

fn write_header(out: &mut Vec<u8>, flags: u8, payload_len: u32, corr_id: u64) {
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(flags);
    out.extend_from_slice(&payload_len.to_le_bytes());
    out.extend_from_slice(&corr_id.to_le_bytes());
    out.extend_from_slice(&[0u8; 32]);
}

// ---- the last pack or unpack, process-wide as the bridge's globals -------------------------------------------------------

static LAST_STATUS: AtomicI32 = AtomicI32::new(0);
static LAST_CORR: AtomicU64 = AtomicU64::new(0);
static LAST_FLAGS: AtomicU32 = AtomicU32::new(0);

/// 0, or -1 when the last pack or unpack failed.
pub fn last_status() -> i32 {
    LAST_STATUS.load(Ordering::Relaxed)
}

pub fn last_corr() -> u64 {
    LAST_CORR.load(Ordering::Relaxed)
}

pub fn last_flags() -> u32 {
    LAST_FLAGS.load(Ordering::Relaxed)
}

/// The net.* calibration gates, OVERRIDE > FILE > DEFAULT through calib.rs, seeded by the D0 spike.
pub fn net_defaults() -> [f64; 3] {
    [
        calib::value("net.stzm.rtt_loopback_us", 2000.0),
        calib::value("net.stzm.msgs_per_sec_loopback", 12000.0),
        calib::value("net.stzm.ser_ns_per_kb", 13000.0),
    ]
}

// ---- emitting a payload ---------------------------------------------------------------------------------------------------

/// The payload grammar of both encodings, appending to a growing buffer. An Err is a text or a list longer than the
/// format's u32 lengths say.
#[derive(Default)]
pub struct Emit {
    pub buf: Vec<u8>,
}

pub struct Overflow;

impl Emit {
    pub fn num(&mut self, enc: Enc, v: f64) {
        match enc {
            Enc::Stzb => {
                self.buf.push(STZB_NUM);
                self.buf.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            Enc::Msgpack => {
                // an integral value inside i32's range packs as an integer (stzm.zig); exact_i64 is its @intFromFloat
                let whole = if v.is_finite() && v.floor() == v && (-2147483648.0..=2147483647.0).contains(&v) {
                    stz_seam::exact_i64(v)
                } else {
                    None
                };
                match whole {
                    Some(i) if (0..=127).contains(&i) => self.buf.push(low_byte(i)),
                    Some(i) if (-32..0).contains(&i) => self.buf.push(low_byte(i)),
                    Some(i) if (0..=255).contains(&i) => {
                        self.buf.push(0xcc);
                        self.buf.push(low_byte(i));
                    }
                    Some(i) if (-128..0).contains(&i) => {
                        self.buf.push(0xd0);
                        self.buf.push(low_byte(i));
                    }
                    Some(i) if (-32768..=32767).contains(&i) => {
                        self.buf.push(0xd1);
                        self.buf.extend_from_slice(&i16::try_from(i).unwrap_or(0).to_be_bytes());
                    }
                    Some(i) => {
                        self.buf.push(0xd2);
                        self.buf.extend_from_slice(&i32::try_from(i).unwrap_or(0).to_be_bytes());
                    }
                    None => {
                        self.buf.push(0xcb);
                        self.buf.extend_from_slice(&v.to_bits().to_be_bytes());
                    }
                }
            }
        }
    }

    pub fn str(&mut self, enc: Enc, s: &[u8]) -> Result<(), Overflow> {
        let n = u32::try_from(s.len()).map_err(|_| Overflow)?;
        match enc {
            Enc::Stzb => {
                self.buf.push(STZB_STR);
                self.buf.extend_from_slice(&n.to_le_bytes());
            }
            Enc::Msgpack => {
                if let Ok(b) = u8::try_from(n) {
                    if b <= 31 {
                        self.buf.push(0xa0 | b);
                    } else {
                        self.buf.push(0xd9);
                        self.buf.push(b);
                    }
                } else if let Ok(w) = u16::try_from(n) {
                    self.buf.push(0xda);
                    self.buf.extend_from_slice(&w.to_be_bytes());
                } else {
                    self.buf.push(0xdb);
                    self.buf.extend_from_slice(&n.to_be_bytes());
                }
            }
        }
        self.buf.extend_from_slice(s);
        Ok(())
    }

    pub fn list_begin(&mut self, enc: Enc, count: u32) {
        match enc {
            Enc::Stzb => {
                self.buf.push(STZB_LIST);
                self.buf.extend_from_slice(&count.to_le_bytes());
            }
            Enc::Msgpack => {
                if count <= 15 {
                    self.buf.push(0x90 | u8::try_from(count).unwrap_or(0));
                } else if let Ok(w) = u16::try_from(count) {
                    self.buf.push(0xdc);
                    self.buf.extend_from_slice(&w.to_be_bytes());
                } else {
                    self.buf.push(0xdd);
                    self.buf.extend_from_slice(&count.to_be_bytes());
                }
            }
        }
    }
}

/// The low byte of a small integer, two's complement: what @bitCast(@as(i8, ...)) and @intCast(u8) write.
fn low_byte(i: i64) -> u8 {
    i.to_le_bytes()[0]
}

/// The bridge's pack after the value is emitted: the encoding bit set or cleared in the flags, the header written
/// before the payload. None when the payload is past a u32 length (the last status is then -1).
pub fn finish_pack(e: Emit, enc: Enc, corr: u64, flags: u8) -> Option<Vec<u8>> {
    let flags = if enc == Enc::Msgpack { flags | FLAG_MSGPACK } else { flags & !FLAG_MSGPACK };
    let Ok(n) = u32::try_from(e.buf.len()) else {
        fail();
        return None;
    };
    let mut out = Vec::with_capacity(HEADER_LEN + e.buf.len());
    write_header(&mut out, flags, n, corr);
    out.extend_from_slice(&e.buf);
    Some(out)
}

pub fn begin() {
    LAST_STATUS.store(0, Ordering::Relaxed);
}

pub fn fail() {
    LAST_STATUS.store(-1, Ordering::Relaxed);
}

// ---- parsing a payload ----------------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Token<'a> {
    Num(f64),
    Str(&'a [u8]),
    List(u32),
}

pub struct Malformed;

pub struct Cursor<'a> {
    pub bytes: &'a [u8],
    pub pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Malformed> {
        let end = self.pos.checked_add(n).ok_or(Malformed)?;
        if end > self.bytes.len() {
            return Err(Malformed);
        }
        let s = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn take_n<const N: usize>(&mut self) -> Result<[u8; N], Malformed> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }

    fn take_len(&mut self, n: u64) -> Result<&'a [u8], Malformed> {
        self.take(usize::try_from(n).map_err(|_| Malformed)?)
    }

    pub fn next(&mut self, enc: Enc) -> Result<Token<'a>, Malformed> {
        match enc {
            Enc::Stzb => self.next_stzb(),
            Enc::Msgpack => self.next_msgpack(),
        }
    }

    fn next_stzb(&mut self) -> Result<Token<'a>, Malformed> {
        let [tag] = self.take_n::<1>()?;
        match tag {
            STZB_NUM => Ok(Token::Num(f64::from_bits(u64::from_le_bytes(self.take_n::<8>()?)))),
            STZB_STR => {
                let n = u32::from_le_bytes(self.take_n::<4>()?);
                Ok(Token::Str(self.take_len(u64::from(n))?))
            }
            STZB_LIST => Ok(Token::List(u32::from_le_bytes(self.take_n::<4>()?))),
            _ => Err(Malformed),
        }
    }

    fn next_msgpack(&mut self) -> Result<Token<'a>, Malformed> {
        let [tag] = self.take_n::<1>()?;
        if tag <= 0x7f {
            return Ok(Token::Num(f64::from(tag)));
        }
        if tag >= 0xe0 {
            return Ok(Token::Num(f64::from(i8::from_le_bytes([tag]))));
        }
        if (0xa0..=0xbf).contains(&tag) {
            return Ok(Token::Str(self.take_len(u64::from(tag & 0x1f))?));
        }
        if (0x90..=0x9f).contains(&tag) {
            return Ok(Token::List(u32::from(tag & 0x0f)));
        }
        Ok(match tag {
            0xcc => Token::Num(f64::from(self.take_n::<1>()?[0])),
            0xcd => Token::Num(f64::from(u16::from_be_bytes(self.take_n::<2>()?))),
            0xce => Token::Num(f64::from(u32::from_be_bytes(self.take_n::<4>()?))),
            // @floatFromInt of a u64: the nearest double, as Zig rounds it
            0xcf => Token::Num(u64::from_be_bytes(self.take_n::<8>()?) as f64),
            0xd0 => Token::Num(f64::from(i8::from_be_bytes(self.take_n::<1>()?))),
            0xd1 => Token::Num(f64::from(i16::from_be_bytes(self.take_n::<2>()?))),
            0xd2 => Token::Num(f64::from(i32::from_be_bytes(self.take_n::<4>()?))),
            // @floatFromInt of an i64: the nearest double
            0xd3 => Token::Num(i64::from_be_bytes(self.take_n::<8>()?) as f64),
            0xca => Token::Num(f64::from(f32::from_bits(u32::from_be_bytes(self.take_n::<4>()?)))),
            0xcb => Token::Num(f64::from_bits(u64::from_be_bytes(self.take_n::<8>()?))),
            0xd9 => {
                let n = self.take_n::<1>()?[0];
                Token::Str(self.take_len(u64::from(n))?)
            }
            0xda => {
                let n = u16::from_be_bytes(self.take_n::<2>()?);
                Token::Str(self.take_len(u64::from(n))?)
            }
            0xdb => {
                let n = u32::from_be_bytes(self.take_n::<4>()?);
                Token::Str(self.take_len(u64::from(n))?)
            }
            0xdc => Token::List(u32::from(u16::from_be_bytes(self.take_n::<2>()?))),
            0xdd => Token::List(u32::from_be_bytes(self.take_n::<4>()?)),
            // nil, bool, map, bin, ext: outside the subset
            _ => return Err(Malformed),
        })
    }
}

/// What an unpack finds in a frame: its value's first token over the payload, with the cursor left after it, and the
/// encoding; the last correlation id and flags are set from the header, the last status left for the caller.
pub fn open_frame(bytes: &[u8]) -> Option<(Cursor<'_>, Enc)> {
    let Some(flen) = frame_len(bytes) else {
        fail();
        return None;
    };
    let h = parse_header(bytes)?;
    LAST_CORR.store(h.corr_id, Ordering::Relaxed);
    LAST_FLAGS.store(u32::from(h.flags), Ordering::Relaxed);
    let enc = if h.flags & FLAG_MSGPACK != 0 { Enc::Msgpack } else { Enc::Stzb };
    Some((Cursor { bytes: &bytes[HEADER_LEN..flen], pos: 0 }, enc))
}

/// Walks the `count` values of a list whose header the cursor has just read, nested lists included, without building
/// anything: Ok when every value is whole. A stack of remaining counts stands for the recursion of the Zig bridge.
pub fn check_list(cur: &mut Cursor, enc: Enc, count: u32) -> Result<(), Malformed> {
    let mut stack: Vec<u32> = vec![count];
    while let Some(top) = stack.last_mut() {
        if *top == 0 {
            stack.pop();
            continue;
        }
        *top -= 1;
        if let Token::List(n) = cur.next(enc)? {
            stack.push(n);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(e: Emit, enc: Enc, corr: u64, flags: u8) -> Vec<u8> {
        finish_pack(e, enc, corr, flags).unwrap_or_default()
    }

    #[test]
    fn packs_as_the_guard_works_out_by_hand() {
        let mut e = Emit::default();
        e.num(Enc::Stzb, 1.0);
        let f = frame(e, Enc::Stzb, 0, 0);
        assert_eq!(f.len(), 59);
        assert_eq!(&f[50..], &[1, 0, 0, 0, 0, 0, 0, 0xf0, 0x3f]);
        let mut e = Emit::default();
        e.num(Enc::Msgpack, 100000.0);
        let f = frame(e, Enc::Msgpack, 0, 3);
        assert_eq!(f[5], 19);
        assert_eq!(&f[50..], &[0xd2, 0, 1, 0x86, 0xa0]);
        let mut e = Emit::default();
        e.num(Enc::Msgpack, -1.0);
        assert_eq!(e.buf, vec![0xff]);
        let mut e = Emit::default();
        e.list_begin(Enc::Stzb, 3);
        e.num(Enc::Stzb, 1.0);
        assert!(e.str(Enc::Stzb, b"a").is_ok());
        e.list_begin(Enc::Stzb, 1);
        e.num(Enc::Stzb, 2.0);
        let f = frame(e, Enc::Stzb, 0, 0);
        assert_eq!(f.len(), 84);
        assert_eq!(frame_len(&f), Some(84));
        assert_eq!(frame_len(&f[..83]), None);
        let (mut cur, enc) = open_frame(&f).map(|(c, e)| (c, e)).unwrap_or((Cursor { bytes: &[], pos: 0 }, Enc::Stzb));
        assert_eq!(cur.next(enc).ok(), Some(Token::List(3)));
        assert!(check_list(&mut cur, enc, 3).is_ok());
    }

    #[test]
    fn refuses_what_is_no_frame() {
        assert!(!magic_ok(b"XXXX"));
        assert!(magic_ok(b""));
        assert!(magic_ok(b"STZ"));
        assert!(!magic_ok(b"STZM\x02"));
        let mut cur = Cursor { bytes: &[0x03, 0xff, 0xff, 0xff, 0xff], pos: 0 };
        assert_eq!(cur.next(Enc::Stzb).ok(), Some(Token::List(u32::MAX)));
        assert!(check_list(&mut cur, Enc::Stzb, u32::MAX).is_err());
    }
}
