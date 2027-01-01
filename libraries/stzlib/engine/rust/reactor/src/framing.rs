//! HTTP/1.1 message framing over a byte buffer, ported from engine/src/http_framing.zig at stzlib 9f08c4dec: where the
//! first complete message ends (its head through the blank line, then a Content-Length body). It reads bytes a peer
//! sends, so it never indexes past the buffer and a hostile Content-Length reads as "not complete yet", never as a
//! wrapped sum.

/// Total length of the first complete HTTP message in `bytes`, or None while it is incomplete.
pub fn http_request_len(bytes: &[u8]) -> Option<usize> {
    let he = find(bytes, b"\r\n\r\n")?;
    let header_end = he + 4;
    let clen = content_length(&bytes[..header_end]);
    // a declared length past usize: that many bytes can never be held
    let need = header_end.checked_add(clen)?;
    if bytes.len() >= need { Some(need) } else { None }
}

/// The most bytes of head a request may have; a head past it is refused before its end is waited for.
const MOST_HEAD: usize = 64 * 1024;

/// What the bytes at the front of a connection are.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// not a whole message yet
    More,
    /// a whole message of this many bytes
    Whole(usize),
    /// a message this server does not take: the connection is closed
    Refused,
}

/// The first message of `bytes`, for a server that holds at most `most` of one (RADAR-READBOUND-01). A length it could
/// never hold is refused as soon as it is declared. So is a request whose length is unsure -- given twice, not a plain
/// number, or in chunks, which this server does not read: whoever stands in front of it may count otherwise, and what one
/// takes for a body the other takes for the next request. `seen` is where the search for the end of the head goes on;
/// the caller keeps it between reads and sets it to 0 after a whole message.
pub fn next(bytes: &[u8], seen: &mut usize, most: usize) -> Next {
    let from = (*seen).min(bytes.len());
    let Some(i) = find(&bytes[from..], b"\r\n\r\n") else {
        *seen = bytes.len().saturating_sub(3);
        return if bytes.len() > MOST_HEAD { Next::Refused } else { Next::More };
    };
    *seen = from + i;
    let head_end = from + i + 4;
    if head_end > MOST_HEAD {
        return Next::Refused;
    }
    let head = &bytes[..head_end];
    let clen = if head.starts_with(b"HTTP/") {
        // an answer, on a client channel: read as it always was
        content_length(head)
    } else {
        match request_length(head) {
            Some(n) => n,
            None => return Next::Refused,
        }
    };
    match head_end.checked_add(clen) {
        Some(need) if need <= most => {
            if bytes.len() >= need { Next::Whole(need) } else { Next::More }
        }
        _ => Next::Refused,
    }
}

/// The length of a request's body, 0 when it declares none; None when it is unsure.
fn request_length(head: &[u8]) -> Option<usize> {
    // a line feed alone ends a line for some readers and not for this one
    if head.iter().enumerate().any(|(i, &c)| c == b'\n' && (i == 0 || head[i - 1] != b'\r')) {
        return None;
    }
    let mut found: Option<usize> = None;
    let mut lines = SplitCrlf { rest: Some(head) };
    let _ = lines.next();
    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else { continue };
        let name = &line[..colon];
        if trim(name).eq_ignore_ascii_case(b"transfer-encoding") {
            return None;
        }
        if trim(name).eq_ignore_ascii_case(b"content-length") {
            let v = trim(&line[colon + 1..]);
            if name.len() != b"content-length".len() || v.is_empty() || !v.iter().all(u8::is_ascii_digit) {
                return None;
            }
            // a number past usize cannot be held either
            let n = std::str::from_utf8(v).ok()?.parse::<usize>().ok()?;
            if found.is_some_and(|f| f != n) {
                return None;
            }
            found = Some(n);
        }
    }
    Some(found.unwrap_or(0))
}

/// The Content-Length of a header block: the first header of that name (any case, blanks and tabs around the name
/// and the value trimmed), read as std.fmt.parseInt(usize) reads it; 0 when absent or not a number.
pub fn content_length(headers: &[u8]) -> usize {
    // std.mem.splitSequence on "\r\n": the request or status line first, then one header a line, to the first empty
    let mut lines = SplitCrlf { rest: Some(headers) };
    let _ = lines.next();
    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else { continue };
        if trim(&line[..colon]).eq_ignore_ascii_case(b"content-length") {
            let v = trim(&line[colon + 1..]);
            let max = u64::try_from(usize::MAX).unwrap_or(u64::MAX);
            return parse_uint(v, max).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        }
    }
    0
}

/// The position of the first `needle` in `hay`.
pub fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Blanks and tabs off both ends, as std.mem.trim(u8, s, " \t").
fn trim(s: &[u8]) -> &[u8] {
    let is_blank = |b: &u8| *b == b' ' || *b == b'\t';
    let start = s.iter().position(|b| !is_blank(b)).unwrap_or(s.len());
    let end = s.iter().rposition(|b| !is_blank(b)).map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}

/// std.mem.splitSequence(u8, s, "\r\n"): every piece between separators, the last after the final one included.
struct SplitCrlf<'a> {
    rest: Option<&'a [u8]>,
}

impl<'a> Iterator for SplitCrlf<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<&'a [u8]> {
        let s = self.rest?;
        match find(s, b"\r\n") {
            Some(i) => {
                self.rest = Some(&s[i + 2..]);
                Some(&s[..i])
            }
            None => {
                self.rest = None;
                Some(s)
            }
        }
    }
}

/// An unsigned integer as Zig's std.fmt.parseInt(T, s, 10) reads it: an optional sign, decimal digits, `_` between
/// digits taken and skipped (never first or last); a minus only before a value of 0; None for anything else or a
/// value past `max`.
pub fn parse_uint(s: &[u8], max: u64) -> Option<u64> {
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
    let mut acc: u64 = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = u64::from(c - b'0');
        if neg && d != 0 {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add(d)?;
        if acc > max {
            return None;
        }
    }
    Some(acc)
}

#[cfg(test)]
mod tests {
    use super::{content_length, http_request_len};

    #[test]
    fn frames_pipelined_requests_one_at_a_time() {
        let a = b"GET /a HTTP/1.1\r\nHost: x\r\n\r\n";
        let b = b"POST /b HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc";
        let mut both = a.to_vec();
        both.extend_from_slice(b);
        assert_eq!(http_request_len(&both), Some(a.len()));
        assert_eq!(http_request_len(b), Some(b.len()));
        assert_eq!(http_request_len(&b[..b.len() - 1]), None);
        assert_eq!(http_request_len(b"GET / HTTP/1.1\r\n"), None);
    }

    #[test]
    fn next_waits_answers_or_refuses() {
        use super::Next::{More, Refused, Whole};
        let n = |b: &[u8]| super::next(b, &mut 0, 1000);
        assert_eq!(n(b"GET / HTTP/1.1\r\nHost: h\r\n\r\nnext"), Whole(27));
        assert_eq!(n(b"POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nabc"), More);
        assert_eq!(n(b"POST / HTTP/1.1\r\nContent-Length: 4\r\ncontent-length:4\r\n\r\nabcd"), Whole(60));
        assert_eq!(n(b"POST / HTTP/1.1\r\nContent-Length: 1000\r\n\r\n"), Refused);
        assert_eq!(n(b"POST / HTTP/1.1\r\nContent-Length : 4\r\n\r\nabcd"), Refused);
        assert_eq!(n(b"POST / HTTP/1.1\r\nX: y\nContent-Length: 4\r\n\r\nabcd"), Refused);
        assert_eq!(n(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"), Whole(47));
        // a head that comes in pieces, its end cut in two
        let whole = b"GET / HTTP/1.1\r\nHost: h\r\n\r\n";
        let mut seen = 0;
        for k in 1..whole.len() {
            assert_eq!(super::next(&whole[..k], &mut seen, 1000), More);
        }
        assert_eq!(super::next(whole, &mut seen, 1000), Whole(whole.len()));
    }

    #[test]
    fn reads_content_length_as_zig_parse_int() {
        assert_eq!(content_length(b"X\r\ncontent-LENGTH :\t1_0 \r\n\r\n"), 10);
        assert_eq!(content_length(b"X\r\nContent-Length: -0\r\n\r\n"), 0);
        assert_eq!(content_length(b"X\r\nContent-Length: +7\r\n\r\n"), 7);
        assert_eq!(content_length(b"X\r\nContent-Length: _7\r\n\r\n"), 0);
        assert_eq!(content_length(b"X\r\nContent-Length: 99999999999999999999999\r\n\r\n"), 0);
        // a hostile length near usize::MAX never wraps: the message is just not complete
        assert_eq!(http_request_len(b"X\r\nContent-Length: 18446744073709551615\r\n\r\n"), None);
    }
}
