//! A URL read as Zig's `std.Uri.parse` reads it -- what http.zig's `hostOf` (the host outlier ejection is keyed by)
//! and cred_broker.zig's `parseUrl` take from a URL: the scheme, the host, and whether user information is present.
//! The request itself reads its URL as libcurl does (client.rs).
//!
//! A scheme is the run of letters, digits, `+`, `-` and `.` before the first `:`; without the `:` the text is no URI.
//! An authority follows `//`, up to `/`, `?` or `#`: user information before its `@`, then the host -- an IPv6 literal
//! kept with its brackets -- and a port after the last `:`, which must be a decimal number of 16 bits.

pub struct Uri<'a> {
    pub scheme: &'a [u8],
    pub host: Option<&'a [u8]>,
    pub has_user: bool,
}

fn is_scheme_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'+' || c == b'-' || c == b'.'
}

/// A u16 as Zig's std.fmt.parseInt(u16, s, 10) reads it: an optional sign, digits, `_` between digits.
fn parse_u16(s: &[u8]) -> Option<u16> {
    let (neg, digits) = match s.first() {
        None => return None,
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        Some(_) => (false, s),
    };
    let (Some(&first), Some(&last)) = (digits.first(), digits.last()) else { return None };
    if first == b'_' || last == b'_' {
        return None;
    }
    let mut acc: u16 = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = u16::from(c - b'0');
        if acc != 0 {
            acc = acc.checked_mul(10)?;
        } else if neg {
            if d != 0 {
                return None;
            }
            continue;
        }
        acc = acc.checked_add(d)?;
    }
    Some(acc)
}

pub fn parse(text: &[u8]) -> Option<Uri<'_>> {
    let end = text.iter().position(|&c| !is_scheme_char(c)).unwrap_or(text.len());
    if end >= text.len() || text[end] != b':' {
        return None;
    }
    let scheme = &text[..end];
    let rest = &text[end + 1..];
    let Some(after) = rest.strip_prefix(b"//") else {
        return Some(Uri { scheme, host: None, has_user: false });
    };
    let alen = after.iter().position(|&c| c == b'/' || c == b'?' || c == b'#').unwrap_or(after.len());
    let authority = &after[..alen];
    let mut start = 0;
    let mut has_user = false;
    if let Some(at) = authority.iter().rposition(|&c| c == b'@') {
        start = at + 1;
        has_user = true;
    }
    if start >= authority.len() {
        return None;
    }
    let mut end_host = authority.len();
    if authority[start] == b']' {
        return None;
    }
    if authority[start] == b'[' {
        let close = authority.iter().rposition(|&c| c == b']')?;
        end_host = close + 1;
        if let Some(colon) = authority.iter().rposition(|&c| c == b':') {
            if colon >= end_host {
                end_host = end_host.min(colon);
                parse_u16(&authority[colon + 1..])?;
            }
        }
    } else if let Some(colon) = authority.iter().rposition(|&c| c == b':') {
        if colon >= start {
            end_host = end_host.min(colon);
            parse_u16(&authority[colon + 1..])?;
        }
    }
    if start >= end_host {
        return None;
    }
    Some(Uri { scheme, host: Some(&authority[start..end_host]), has_user })
}

/// http.zig's hostOf: the URL's host, or None when it does not parse or has none.
pub fn host_of(url: &[u8]) -> Option<&[u8]> {
    parse(url)?.host
}

#[cfg(test)]
mod tests {
    use super::{host_of, parse};

    #[test]
    fn hosts_as_std_uri_reads_them() {
        assert_eq!(host_of(b"https://example.com/a?b=1"), Some(&b"example.com"[..]));
        assert_eq!(host_of(b"http://localhost:8080/"), Some(&b"localhost"[..]));
        assert_eq!(host_of(b"http://[::1]:80/x"), Some(&b"[::1]"[..]));
        assert_eq!(host_of(b"not a url"), None);
        assert_eq!(host_of(b"127.0.0.1:8080/x"), None);
        assert!(parse(b"http://u:p@h/").is_some_and(|u| u.has_user));
        assert!(parse(b"http://h:99999/").is_none());
    }
}
