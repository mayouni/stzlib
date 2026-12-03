//! The tracectx group: W3C Trace Context `traceparent` headers -- fresh ones, children of an incoming one, and their
//! parts. Ported from engine/src/tracectx.zig (stzlib 9f08c4dec) function for function, with the bridge's answers of
//! ring_bridge_tracectx.zig.
//!
//! ```text
//!   00-<32 hex trace-id>-<16 hex span-id>-<2 hex flags>
//!   version  trace-id (16 B)  span-id (8 B)  flags (01 = sampled)
//! ```
//!
//! A header is read as Zig reads it: exactly four fields split on '-', of 2, 32, 16 and 2 characters; a version of
//! anything but the two bytes "ff" (the version is not read as hex); hex digits in either case; ids not all zeros.
//! Headers are written in lower case, version 00.
//!
//! The random bytes come from the operating system's cryptographic generator (`osrandom.rs`), as Zig's
//! `std.crypto.random` is seeded from it. Should the system fail to answer, new and child are refused; Zig's
//! generator has no failure to report.

use crate::osrandom;

struct Parsed {
    tid: [u8; 16],
    sid: [u8; 8],
    flags: u8,
}

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut out = [0u8; N];
    osrandom::fill(&mut out)?;
    Ok(out)
}

// ---- reading and writing a header -----------------------------------------------------------------------------------

/// Zig's `std.fmt.charToDigit(c, 16)`: 0-9, then a letter in either case, refused at 16 and above.
fn hex_digit(c: u8) -> Option<u8> {
    let v = match c {
        b'0'..=b'9' => c - b'0',
        b'A'..=b'Z' => c - b'A' + 10,
        b'a'..=b'z' => c - b'a' + 10,
        _ => return None,
    };
    if v >= 16 { None } else { Some(v) }
}

/// Zig's `std.fmt.hexToBytes` into N bytes, from exactly 2N digits.
fn hex_to_bytes<const N: usize>(input: &[u8]) -> Option<[u8; N]> {
    if input.len() != 2 * N {
        return None;
    }
    let mut out = [0u8; N];
    for (i, pair) in input.chunks_exact(2).enumerate() {
        out[i] = (hex_digit(pair[0])? << 4) | hex_digit(pair[1])?;
    }
    Some(out)
}

/// Zig's `std.fmt.bytesToHex(.., .lower)`.
fn push_hex(out: &mut Vec<u8>, bytes: &[u8]) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for &b in bytes {
        out.push(DIGITS[usize::from(b >> 4)]);
        out.push(DIGITS[usize::from(b & 15)]);
    }
}

fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}

fn parse_tp(tp: &[u8]) -> Option<Parsed> {
    let mut it = tp.split(|&b| b == b'-');
    let ver = it.next()?;
    let tidh = it.next()?;
    let sidh = it.next()?;
    let flagh = it.next()?;
    if it.next().is_some() {
        return None; // must be exactly 4 fields
    }
    if ver.len() != 2 || tidh.len() != 32 || sidh.len() != 16 || flagh.len() != 2 {
        return None;
    }
    if ver == b"ff" {
        return None; // 'ff' is forbidden
    }
    let tid = hex_to_bytes::<16>(tidh)?;
    let sid = hex_to_bytes::<8>(sidh)?;
    let [flags] = hex_to_bytes::<1>(flagh)?;
    if all_zero(&tid) || all_zero(&sid) {
        return None; // all-zero ids are invalid
    }
    Some(Parsed { tid, sid, flags })
}

/// Zig's `formatTp`: "00-" + trace id + "-" + span id + "-" + flags, 55 bytes, in lower case.
fn format_tp(tid: &[u8; 16], sid: &[u8; 8], flags: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(55);
    out.extend_from_slice(b"00-");
    push_hex(&mut out, tid);
    out.push(b'-');
    push_hex(&mut out, sid);
    out.push(b'-');
    push_hex(&mut out, &[flags]);
    out
}

// ---- the six answers ------------------------------------------------------------------------------------------------

/// A fresh sampled traceparent: a random trace id and span id.
pub fn new() -> Result<Vec<u8>, String> {
    let tid = random_bytes::<16>()?;
    let sid = random_bytes::<8>()?;
    Ok(format_tp(&tid, &sid, 0x01))
}

/// A child of an incoming traceparent: the same trace id and flags, a new span id; empty for a text that is no header.
pub fn child(parent: &[u8]) -> Result<Vec<u8>, String> {
    let Some(p) = parse_tp(parent) else { return Ok(Vec::new()) };
    let sid = random_bytes::<8>()?;
    Ok(format_tp(&p.tid, &sid, p.flags))
}

pub fn is_valid(tp: &[u8]) -> i32 {
    i32::from(parse_tp(tp).is_some())
}

/// The trace id, 32 hex digits in lower case; empty for a text that is no header.
pub fn trace_id(tp: &[u8]) -> Vec<u8> {
    let Some(p) = parse_tp(tp) else { return Vec::new() };
    let mut out = Vec::with_capacity(32);
    push_hex(&mut out, &p.tid);
    out
}

/// The span id, 16 hex digits in lower case; empty for a text that is no header.
pub fn span_id(tp: &[u8]) -> Vec<u8> {
    let Some(p) = parse_tp(tp) else { return Vec::new() };
    let mut out = Vec::with_capacity(16);
    push_hex(&mut out, &p.sid);
    out
}

/// 1 when the sampled flag (bit 0) is set, 0 when not, -1 for a text that is no header.
pub fn sampled(tp: &[u8]) -> i32 {
    match parse_tp(tp) {
        Some(p) => i32::from(p.flags & 0x01 != 0),
        None => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOWN: &[u8] = b"00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";

    #[test]
    fn new_is_valid_well_formed_and_sampled() {
        let t = new().unwrap();
        assert_eq!(t.len(), 55);
        assert_eq!(is_valid(&t), 1);
        assert_eq!(sampled(&t), 1);
        assert!(t.starts_with(b"00-"));
        assert_ne!(new().unwrap(), t);
    }

    #[test]
    fn child_keeps_the_trace_id_and_changes_the_span_id() {
        let parent = new().unwrap();
        let c = child(&parent).unwrap();
        assert_eq!(c.len(), 55);
        assert_eq!(trace_id(&parent), trace_id(&c));
        assert_ne!(span_id(&parent), span_id(&c));
    }

    #[test]
    fn malformed_headers_are_rejected() {
        let bad: [&[u8]; 5] = [
            b"garbage",
            b"00-xyz-1111111111111111-01",
            b"00-00000000000000000000000000000000-1111111111111111-01",
            b"00-abcdef-1111111111111111-01",
            b"ff-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
        ];
        for b in bad {
            assert_eq!(is_valid(b), 0);
        }
    }

    #[test]
    fn a_known_good_w3c_example_parses() {
        assert_eq!(is_valid(KNOWN), 1);
        assert_eq!(sampled(KNOWN), 1);
        assert_eq!(trace_id(KNOWN), b"0af7651916cd43dd8448eb211c80319c");
        assert_eq!(span_id(b"00-0AF7651916CD43DD8448EB211C80319C-B7AD6B7169203331-01"), b"b7ad6b7169203331");
    }
}
