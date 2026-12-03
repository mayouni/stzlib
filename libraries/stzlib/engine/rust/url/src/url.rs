//! A URL read into its parts -- scheme, user, password, host, port, path, query, fragment -- and written back from them.
//! Ported from `engine/src/url.zig` at stzlib 9f08c4dec, function for function, with the conversions
//! ring_bridge_url.zig makes (a null URL answering 0, -1 or an empty text).
//!
//! The reading is url.zig's, in its order: the fragment after the first `#`, then the query after the first `?`, then
//! the scheme before the first `://`, then a user and a password before the first `@` (split at its first `:`), then a
//! path from the first `/`; what is left is the host, with a port after its last `:`, read as Zig's
//! `std.fmt.parseInt(i32, _, 10)` reads a number, and -1 when there is none or it does not read. A part is bytes, as
//! given.
//!
//! Differences from the Zig column, recorded in batch 2's report:
//! * a part, and a URL written back, longer than 4,096 bytes is answered whole: the Zig bridge copies them through a
//!   4,096-byte buffer and answers an empty text when they do not fit;
//! * a handle that is no longer live is refused (the seam's rule), where the Zig bridge reads it as no URL;
//! * the C exports of `stz_url_entry.zig` (stz_url_parse, ...) are not carried: no host loads them, Haro reaches the
//!   group through the registered names.

/// One URL, its parts copied out of the text it was read from.
pub struct Url {
    scheme: Vec<u8>,
    user: Vec<u8>,
    password: Vec<u8>,
    host: Vec<u8>,
    port: i32,
    path: Vec<u8>,
    query: Vec<u8>,
    fragment: Vec<u8>,
}

/// The URL `raw` holds; None for an empty text, which the seam answers as the null handle 0.
pub fn parse(raw: &[u8]) -> Option<Url> {
    if raw.is_empty() {
        return None;
    }
    let mut u = Url {
        scheme: Vec::new(),
        user: Vec::new(),
        password: Vec::new(),
        host: Vec::new(),
        port: -1,
        path: Vec::new(),
        query: Vec::new(),
        fragment: Vec::new(),
    };
    let mut rest = raw;
    if let Some(i) = index_of(rest, b'#') {
        u.fragment = rest[i + 1..].to_vec();
        rest = &rest[..i];
    }
    if let Some(i) = index_of(rest, b'?') {
        u.query = rest[i + 1..].to_vec();
        rest = &rest[..i];
    }
    if let Some(i) = rest.windows(3).position(|w| w == b"://") {
        u.scheme = rest[..i].to_vec();
        rest = &rest[i + 3..];
    }
    if let Some(i) = index_of(rest, b'@') {
        let userinfo = &rest[..i];
        rest = &rest[i + 1..];
        match index_of(userinfo, b':') {
            Some(c) => {
                u.user = userinfo[..c].to_vec();
                u.password = userinfo[c + 1..].to_vec();
            }
            None => u.user = userinfo.to_vec(),
        }
    }
    match index_of(rest, b'/') {
        Some(i) => {
            host_port(&mut u, &rest[..i]);
            u.path = rest[i..].to_vec();
        }
        None => host_port(&mut u, rest),
    }
    Some(u)
}

/// The URL is released when the object is dropped; the null handle frees nothing.
pub fn free(u: Option<Url>) {
    drop(u);
}

/// 1 when the URL has a scheme and a host, 0 otherwise and for no URL.
pub fn is_valid(u: Option<&Url>) -> i32 {
    u.map_or(0, |u| i32::from(!u.scheme.is_empty() && !u.host.is_empty()))
}

pub fn scheme(u: Option<&Url>) -> Vec<u8> {
    u.map_or_else(Vec::new, |u| u.scheme.clone())
}

pub fn host(u: Option<&Url>) -> Vec<u8> {
    u.map_or_else(Vec::new, |u| u.host.clone())
}

/// The port, -1 when the URL gave none that reads, and for no URL.
pub fn port(u: Option<&Url>) -> i32 {
    u.map_or(-1, |u| u.port)
}

pub fn path(u: Option<&Url>) -> Vec<u8> {
    u.map_or_else(Vec::new, |u| u.path.clone())
}

pub fn query(u: Option<&Url>) -> Vec<u8> {
    u.map_or_else(Vec::new, |u| u.query.clone())
}

pub fn fragment(u: Option<&Url>) -> Vec<u8> {
    u.map_or_else(Vec::new, |u| u.fragment.clone())
}

pub fn user(u: Option<&Url>) -> Vec<u8> {
    u.map_or_else(Vec::new, |u| u.user.clone())
}

pub fn password(u: Option<&Url>) -> Vec<u8> {
    u.map_or_else(Vec::new, |u| u.password.clone())
}

/// The URL written back from its parts, as stz_url_reconstruct writes it: the port left out when it is not above 0 or
/// is 80 or 443; a password only after a user.
pub fn reconstruct(u: Option<&Url>) -> Vec<u8> {
    let Some(u) = u else {
        return Vec::new();
    };
    let mut out: Vec<u8> = Vec::new();
    if !u.scheme.is_empty() {
        out.extend_from_slice(&u.scheme);
        out.extend_from_slice(b"://");
    }
    if !u.user.is_empty() {
        out.extend_from_slice(&u.user);
        if !u.password.is_empty() {
            out.push(b':');
            out.extend_from_slice(&u.password);
        }
        out.push(b'@');
    }
    if !u.host.is_empty() {
        out.extend_from_slice(&u.host);
    }
    if u.port > 0 && u.port != 80 && u.port != 443 {
        out.push(b':');
        out.extend_from_slice(u.port.to_string().as_bytes());
    }
    if !u.path.is_empty() {
        if u.path[0] != b'/' && !u.host.is_empty() {
            out.push(b'/');
        }
        out.extend_from_slice(&u.path);
    }
    if !u.query.is_empty() {
        out.push(b'?');
        out.extend_from_slice(&u.query);
    }
    if !u.fragment.is_empty() {
        out.push(b'#');
        out.extend_from_slice(&u.fragment);
    }
    out
}

fn index_of(s: &[u8], b: u8) -> Option<usize> {
    s.iter().position(|&c| c == b)
}

/// The host, and a port after the host's last `:`.
fn host_port(u: &mut Url, hp: &[u8]) {
    match hp.iter().rposition(|&c| c == b':') {
        Some(i) => {
            u.host = hp[..i].to_vec();
            u.port = parse_i32(&hp[i + 1..]).unwrap_or(-1);
        }
        None => u.host = hp.to_vec(),
    }
}

/// Zig 0.15.2's `std.fmt.parseInt(i32, text, 10)`: an optional `+` or `-`, then decimal digits with `_` anywhere
/// between them (not first, not last); None for anything else and for a number outside i32. The accumulation is Zig's:
/// a negative number is built by subtraction, so -2147483648 reads.
fn parse_i32(text: &[u8]) -> Option<i32> {
    let (negative, digits) = match text.split_first() {
        None => return None,
        Some((b'+', rest)) => (false, rest),
        Some((b'-', rest)) => (true, rest),
        Some(_) => (false, text),
    };
    if digits.first().is_none_or(|&c| c == b'_') || digits.last() == Some(&b'_') {
        return None;
    }
    let mut acc: i32 = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = i32::from(c - b'0');
        if acc != 0 {
            acc = acc.checked_mul(10)?;
        } else if negative {
            // the first digit of a negative number, as Zig takes it
            acc = -d;
            continue;
        }
        acc = if negative { acc.checked_sub(d)? } else { acc.checked_add(d)? };
    }
    Some(acc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_port_as_zig_parse_int_reads_it() {
        assert_eq!(parse_i32(b"8080"), Some(8080));
        assert_eq!(parse_i32(b"+81"), Some(81));
        assert_eq!(parse_i32(b"-5"), Some(-5));
        assert_eq!(parse_i32(b"8_080"), Some(8080));
        assert_eq!(parse_i32(b"-2147483648"), Some(i32::MIN));
        assert_eq!(parse_i32(b"2147483647"), Some(i32::MAX));
        assert_eq!(parse_i32(b"2147483648"), None);
        assert_eq!(parse_i32(b"_80"), None);
        assert_eq!(parse_i32(b"80_"), None);
        assert_eq!(parse_i32(b""), None);
        assert_eq!(parse_i32(b"-"), None);
        assert_eq!(parse_i32(b"abc"), None);
        assert_eq!(parse_i32(b"-05"), Some(-5));
    }

    #[test]
    fn reads_and_writes_back_a_full_url() {
        let t = concat!("https://user:pass", "@", "example.com:8080/path?q=1#frag").as_bytes();
        let u = parse(t).unwrap();
        assert_eq!(scheme(Some(&u)), b"https");
        assert_eq!(port(Some(&u)), 8080);
        assert_eq!(reconstruct(Some(&u)), t.to_vec());
        assert_eq!(reconstruct(parse(b"mailto:someone@example.com").as_ref()), b"mailto:someone@example.com");
        assert_eq!(reconstruct(parse(b"http://:pw@host.com/x").as_ref()), b"http://host.com/x");
        assert!(parse(b"").is_none());
    }
}
