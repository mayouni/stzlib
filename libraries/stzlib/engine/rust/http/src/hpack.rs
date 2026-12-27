//! HPACK, the header coding of HTTP/2 (RFC 7541), as a client needs it (RUST-HTTP2-01): a decoder with its table, its
//! limits and the Huffman code, and an encoder that keeps nothing in the peer's table.
//!
//! What a server sends is untrusted: a number, an index, a text or a table size out of bounds is `Bad::Coding`, and a
//! head that decodes to more than libcurl takes is `Bad::Size`, found before the memory is spent -- 12 KB of indexes
//! can stand for 48 MB of headers.

use std::collections::VecDeque;

/// The table this side offers (the protocol's default): a server may not ask for a larger one.
const TABLE: usize = 4096;
/// libcurl's MAX_HTTP_RESP_HEADER_SIZE and MAX_HTTP_RESP_HEADER_COUNT.
const MOST_BYTES: usize = 300 * 1024;
const MOST_FIELDS: usize = 5000;

pub type Field = (Vec<u8>, Vec<u8>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// not HPACK: the connection cannot go on, since the two tables no longer agree
    Coding,
    /// more headers than are taken
    Size,
}

/// RFC 7541, appendix A.
const STATIC: [(&str, &str); 61] = [
    (":authority", ""),
    (":method", "GET"),
    (":method", "POST"),
    (":path", "/"),
    (":path", "/index.html"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "200"),
    (":status", "204"),
    (":status", "206"),
    (":status", "304"),
    (":status", "400"),
    (":status", "404"),
    (":status", "500"),
    ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"),
    ("accept-language", ""),
    ("accept-ranges", ""),
    ("accept", ""),
    ("access-control-allow-origin", ""),
    ("age", ""),
    ("allow", ""),
    ("authorization", ""),
    ("cache-control", ""),
    ("content-disposition", ""),
    ("content-encoding", ""),
    ("content-language", ""),
    ("content-length", ""),
    ("content-location", ""),
    ("content-range", ""),
    ("content-type", ""),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("expect", ""),
    ("expires", ""),
    ("from", ""),
    ("host", ""),
    ("if-match", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("if-range", ""),
    ("if-unmodified-since", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("max-forwards", ""),
    ("proxy-authenticate", ""),
    ("proxy-authorization", ""),
    ("range", ""),
    ("referer", ""),
    ("refresh", ""),
    ("retry-after", ""),
    ("server", ""),
    ("set-cookie", ""),
    ("strict-transport-security", ""),
    ("transfer-encoding", ""),
    ("user-agent", ""),
    ("vary", ""),
    ("via", ""),
    ("www-authenticate", ""),
];

/// The Huffman code of RFC 7541, appendix B, as the length of each symbol's code: the code is canonical, so the lengths
/// say it all. The 257th is the end mark, which never appears in a text.
const LENGTHS: [u8; 257] = [
    13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 30, 28,
    28, 28, 28, 28, 28, 28, 28, 28, 6, 10, 10, 12, 13, 6, 8, 11, 10, 10, 8, 11, 8, 6, 6, 6,
    5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 7, 8, 15, 6, 12, 10, 13, 6, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 7, 8, 13, 19, 13, 14, 6,
    15, 5, 6, 5, 6, 5, 6, 6, 6, 5, 7, 7, 6, 6, 6, 5, 6, 7, 6, 5, 5, 6, 7, 7,
    7, 7, 7, 15, 11, 14, 13, 28, 20, 22, 20, 20, 22, 22, 22, 23, 22, 23, 23, 23, 23, 23, 24, 23,
    24, 24, 22, 23, 24, 23, 23, 23, 23, 21, 22, 23, 22, 23, 23, 24, 22, 21, 20, 22, 22, 23, 23, 21,
    23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21, 23, 22, 23, 23, 20, 22, 22, 22, 23, 22, 22, 23,
    26, 26, 20, 19, 22, 23, 22, 25, 26, 26, 26, 27, 27, 26, 24, 25, 19, 21, 26, 27, 27, 26, 27, 24,
    21, 21, 26, 26, 28, 27, 27, 27, 20, 24, 20, 21, 22, 21, 21, 23, 22, 22, 25, 25, 24, 24, 26, 23,
    26, 27, 26, 26, 27, 27, 27, 27, 27, 28, 27, 27, 27, 27, 27, 26, 30,
];
/// The longest code.
const LONGEST: usize = 30;

/// For each length: the first code of it, how many there are, and where their symbols begin in `symbols`.
struct Codes {
    first: [u32; LONGEST + 1],
    count: [u32; LONGEST + 1],
    at: [usize; LONGEST + 1],
    symbols: Vec<u16>,
}

fn codes() -> &'static Codes {
    static C: std::sync::OnceLock<Codes> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let mut c = Codes { first: [0; LONGEST + 1], count: [0; LONGEST + 1], at: [0; LONGEST + 1], symbols: Vec::with_capacity(257) };
        let mut code = 0u32;
        for len in 1..=LONGEST {
            code <<= 1;
            c.first[len] = code;
            c.at[len] = c.symbols.len();
            for (sym, l) in (0u16..).zip(LENGTHS.iter()) {
                if usize::from(*l) == len {
                    c.symbols.push(sym);
                    c.count[len] += 1;
                }
            }
            code += c.count[len];
        }
        c
    })
}

/// A Huffman-coded text. Refused: the end mark, and an ending that is not the first bits of the end mark or is a whole
/// byte of them.
fn unhuffman(coded: &[u8]) -> Result<Vec<u8>, Bad> {
    let c = codes();
    let mut out = Vec::with_capacity(coded.len() * 8 / 5 + 1);
    let (mut code, mut len) = (0u32, 0usize);
    for byte in coded {
        for bit in (0..8).rev() {
            code = (code << 1) | u32::from((byte >> bit) & 1);
            len += 1;
            if let Some(nth) = code.checked_sub(c.first[len]).filter(|n| *n < c.count[len]) {
                let sym = c.symbols[c.at[len] + usize::try_from(nth).map_err(|_| Bad::Coding)?];
                out.push(u8::try_from(sym).map_err(|_| Bad::Coding)?);
                (code, len) = (0, 0);
            } else if len == LONGEST {
                return Err(Bad::Coding);
            }
        }
    }
    if len > 7 || code != (1u32 << len) - 1 {
        return Err(Bad::Coding);
    }
    Ok(out)
}

/// What a decoder keeps from one head to the next.
pub struct Decoder {
    /// the newest first
    table: VecDeque<Field>,
    used: usize,
    max: usize,
}

/// A read place in a head's bytes.
struct Input<'a> {
    b: &'a [u8],
}

impl<'a> Input<'a> {
    fn byte(&mut self) -> Result<u8, Bad> {
        let (first, rest) = self.b.split_first().ok_or(Bad::Coding)?;
        self.b = rest;
        Ok(*first)
    }

    /// An integer whose first `bits` bits are the low ones of `first` (5.1). No size here is past 2^28.
    fn int(&mut self, first: u8, bits: u32) -> Result<usize, Bad> {
        let top = (1u32 << bits) - 1;
        let mut n = u32::from(first) & top;
        if n == top {
            let mut shift = 0;
            loop {
                let b = self.byte()?;
                if shift > 21 {
                    return Err(Bad::Coding);
                }
                n += u32::from(b & 127) << shift;
                shift += 7;
                if b & 128 == 0 {
                    break;
                }
            }
        }
        usize::try_from(n).map_err(|_| Bad::Coding)
    }

    fn text(&mut self) -> Result<Vec<u8>, Bad> {
        let first = self.byte()?;
        let len = self.int(first, 7)?;
        if len > self.b.len() {
            return Err(Bad::Coding);
        }
        let (text, rest) = self.b.split_at(len);
        self.b = rest;
        if first & 128 != 0 { unhuffman(text) } else { Ok(text.to_vec()) }
    }
}

/// An entry's size in the table and in a head (4.1).
fn weight(f: &Field) -> usize {
    f.0.len() + f.1.len() + 32
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder { table: VecDeque::new(), used: 0, max: TABLE }
    }

    fn at(&self, index: usize) -> Result<Field, Bad> {
        let i = index.checked_sub(1).ok_or(Bad::Coding)?;
        match STATIC.get(i) {
            Some((n, v)) => Ok((n.as_bytes().to_vec(), v.as_bytes().to_vec())),
            None => self.table.get(i - STATIC.len()).cloned().ok_or(Bad::Coding),
        }
    }

    fn shrink(&mut self, to: usize) {
        while self.used > to {
            let Some(old) = self.table.pop_back() else { break };
            self.used -= weight(&old);
        }
    }

    fn keep(&mut self, f: &Field) {
        let w = weight(f);
        self.shrink(self.max.saturating_sub(w));
        if w <= self.max {
            self.table.push_front(f.clone());
            self.used += w;
        }
    }

    /// One whole head.
    pub fn head(&mut self, block: &[u8]) -> Result<Vec<Field>, Bad> {
        let mut i = Input { b: block };
        let mut out: Vec<Field> = Vec::new();
        let mut size = 0usize;
        while !i.b.is_empty() {
            let first = i.byte()?;
            if first & 0xe0 == 0x20 {
                // a new size of the table: before the first field only
                let n = i.int(first, 5)?;
                if !out.is_empty() || n > TABLE {
                    return Err(Bad::Coding);
                }
                self.max = n;
                self.shrink(n);
                continue;
            }
            let field = if first & 0x80 != 0 {
                let n = i.int(first, 7)?;
                self.at(n)?
            } else {
                let kept = first & 0x40 != 0;
                let n = i.int(first, if kept { 6 } else { 4 })?;
                let name = if n == 0 { i.text()? } else { self.at(n)?.0 };
                let f = (name, i.text()?);
                if kept {
                    self.keep(&f);
                }
                f
            };
            size += weight(&field);
            if size > MOST_BYTES || out.len() >= MOST_FIELDS {
                return Err(Bad::Size);
            }
            out.push(field);
        }
        Ok(out)
    }
}

fn put_int(out: &mut Vec<u8>, first: u8, bits: u32, mut n: usize) {
    let top = (1usize << bits) - 1;
    let low = |n: usize| u8::try_from(n & 0xff).unwrap_or(0);
    if n < top {
        out.push(first | low(n));
        return;
    }
    out.push(first | low(top));
    n -= top;
    while n >= 128 {
        out.push(low(n & 127) | 128);
        n >>= 7;
    }
    out.push(low(n));
}

/// One field, plain, and never kept in the peer's table; a secret is marked so that no one on the way keeps it either.
pub fn put_field(out: &mut Vec<u8>, name: &[u8], value: &[u8]) {
    let secret = matches!(name, b"authorization" | b"proxy-authorization" | b"cookie");
    let first = if secret { 0x10 } else { 0 };
    match STATIC.iter().position(|(n, _)| n.as_bytes() == name) {
        Some(i) => put_int(out, first, 4, i + 1),
        None => {
            out.push(first);
            put_int(out, 0, 7, name.len());
            out.extend_from_slice(name);
        }
    }
    put_int(out, 0, 7, value.len());
    out.extend_from_slice(value);
}

/// "I keep nothing in your table", which a peer that made its table smaller must be told (4.2).
pub fn put_no_table(out: &mut Vec<u8>) {
    out.push(0x20);
}

#[cfg(test)]
mod tests {
    use super::{Bad, Decoder, put_field, put_int, unhuffman};

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }
    fn shown(f: &[super::Field]) -> String {
        f.iter().map(|(n, v)| format!("{}={}|", String::from_utf8_lossy(n), String::from_utf8_lossy(v))).collect()
    }

    /// RFC 7541, appendix C.5 and C.6: three answers on one connection, plain and Huffman-coded, read with a table of 256.
    #[test]
    fn the_answers_of_the_rfc() {
        let plain = [
            "4803333032580770726976617465611d4d6f6e2c203231204f637420323031332032303a31333a323120474d546e1768747470733a2f2f7777772e6578616d706c652e636f6d",
            "4803333037c1c0bf",
            "88c1611d4d6f6e2c203231204f637420323031332032303a31333a323220474d54c05a04677a69707738666f6f3d4153444a4b48514b425a584f5157454f50495541585157454f49553b206d61782d6167653d333630303b2076657273696f6e3d31",
        ];
        let coded = [
            "488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82ae43d3",
            "4883640effc1c0bf",
            "88c16196d07abe941054d444a8200595040b8166e084a62d1bffc05a839bd9ab77ad94e7821dd7f2e6c7b335dfdfcd5b3960d5af27087f3672c1ab270fb5291f9587316065c003ed4ee5b1063d5007",
        ];
        let date = |s: &str| format!("date=Mon, 21 Oct 2013 20:13:{s} GMT|");
        let loc = "location=https://www.example.com|";
        let want = [
            format!(":status=302|cache-control=private|{}{loc}", date("21")),
            format!(":status=307|cache-control=private|{}{loc}", date("21")),
            format!(":status=200|cache-control=private|{}{loc}content-encoding=gzip|set-cookie=foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1|", date("22")),
        ];
        for set in [plain, coded] {
            let mut d = Decoder::new();
            d.max = 256;
            for (h, w) in set.iter().zip(&want) {
                assert_eq!(&shown(&d.head(&hex(h)).unwrap()), w);
            }
            assert_eq!(d.used, 215);
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        let mut out = Vec::new();
        let long = "v".repeat(1000);
        put_field(&mut out, b":method", b"GET");
        put_field(&mut out, b"x-long", long.as_bytes());
        put_field(&mut out, b"cookie", b"a=1");
        assert_eq!(shown(&Decoder::new().head(&out).unwrap()), format!(":method=GET|x-long={long}|cookie=a=1|"));
        // RFC 7541, C.1.2
        let mut n = Vec::new();
        put_int(&mut n, 0, 5, 1337);
        assert_eq!(n, [31, 154, 10]);
    }

    #[test]
    fn what_is_refused() {
        let bad = |h: &str| Decoder::new().head(&hex(h)).unwrap_err();
        for h in ["80", "be", "ff", "ffffffffffffffffff7f", "3fe21f", "8820", "0001", "000561", "40", "00017884ffffffff"] {
            assert_eq!(bad(h), Bad::Coding, "{h}");
        }
        // padding: eight ones, and a zero among them
        assert_eq!(unhuffman(&[0x1f, 0xff]), Err(Bad::Coding));
        assert_eq!(unhuffman(&[0x1e]), Err(Bad::Coding));
        assert_eq!(unhuffman(&[0x1f]), Ok(b"a".to_vec()));
        // 12 KB that stand for 48 MB
        let mut b = Vec::new();
        b.extend_from_slice(&[0x40, 1, b'x']);
        put_int(&mut b, 0, 7, 4000);
        b.extend(std::iter::repeat_n(b'b', 4000));
        b.extend(std::iter::repeat_n(0xbe, 12000));
        assert_eq!(Decoder::new().head(&b).unwrap_err(), Bad::Size);
    }
}
