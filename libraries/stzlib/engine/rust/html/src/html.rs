//! The five text transforms of the html group: encode, decode, strip tags, encode an attribute value, and neutralize
//! the bidirectional embeddings and overrides. Ported from `engine/src/html.zig` at stzlib 9f08c4dec, function for
//! function, with the bridge's conversion (ring_bridge_html.zig, htmlXform): an empty text answers an empty text.
//!
//! The Zig functions write into a buffer the bridge sizes to the worst case of each transform (six times the input
//! for the two encoders, three times for the bidi markers, once for decode and strip), so none of them ever runs out
//! of room; here each answer is built whole, which answers the same.

/// What `html_encode` writes for one byte: & < > " ' become entities.
fn entity(ch: u8) -> Option<&'static [u8]> {
    match ch {
        b'&' => Some(b"&amp;"),
        b'<' => Some(b"&lt;"),
        b'>' => Some(b"&gt;"),
        b'"' => Some(b"&quot;"),
        b'\'' => Some(b"&#39;"),
        _ => None,
    }
}

/// `html_encode`: & < > " ' become &amp; &lt; &gt; &quot; &#39;.
pub fn encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for &ch in data {
        match entity(ch) {
            Some(rep) => out.extend_from_slice(rep),
            None => out.push(ch),
        }
    }
    out
}

/// `html_encode_attribute`: the same five characters, for an attribute value (Zig lists them in another order and
/// writes the same entity for each).
pub fn encode_attribute(data: &[u8]) -> Vec<u8> {
    encode(data)
}

/// `html_decode`: seven named entities (&amp; &lt; &gt; &quot; &#39; &apos; &nbsp;, this last as a plain space), and
/// numeric ones, decimal or hexadecimal, as UTF-8; a surrogate code point becomes `?`; anything else stays as written.
pub fn decode(data: &[u8]) -> Vec<u8> {
    const NAMED: [(&[u8], u8); 7] = [
        (b"&amp;", b'&'),
        (b"&lt;", b'<'),
        (b"&gt;", b'>'),
        (b"&quot;", b'"'),
        (b"&#39;", b'\''),
        (b"&apos;", b'\''),
        (b"&nbsp;", b' '),
    ];
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0usize;
    while i < data.len() {
        if data[i] != b'&' {
            out.push(data[i]);
            i += 1;
            continue;
        }
        let rest = &data[i..];
        if let Some((name, c)) = NAMED.iter().find(|(name, _)| rest.starts_with(name)) {
            out.push(*c);
            i += name.len();
        } else if let Some((cp, len)) = numeric_entity(rest) {
            match char::from_u32(cp) {
                Some(c) => {
                    let mut b = [0u8; 4];
                    out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
                }
                // Zig's utf8Encode refuses a surrogate half, and html_decode writes '?' for it
                None => out.push(b'?'),
            }
            i += len;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// `matchNumericEntity`: `&#` then decimal digits, or `x`/`X` then hexadecimal digits, then `;`, at most U+10FFFF
/// (checked after each digit). Answers the code point and the entity's length in bytes.
fn numeric_entity(data: &[u8]) -> Option<(u32, usize)> {
    if data.len() < 4 || data[0] != b'&' || data[1] != b'#' {
        return None;
    }
    let mut i = 2usize;
    let is_hex = data[i] == b'x' || data[i] == b'X';
    if is_hex {
        i += 1;
    }
    let start = i;
    let mut val: u32 = 0;
    while i < data.len() && data[i] != b';' {
        let d = if is_hex { hex_digit(data[i])? } else { dec_digit(data[i])? };
        val = val.wrapping_mul(if is_hex { 16 } else { 10 }).wrapping_add(d);
        if val > 0x10FFFF {
            return None;
        }
        i += 1;
    }
    if i >= data.len() || data[i] != b';' || i == start {
        return None;
    }
    Some((val, i + 1))
}

fn dec_digit(ch: u8) -> Option<u32> {
    if ch.is_ascii_digit() { Some(u32::from(ch - b'0')) } else { None }
}

fn hex_digit(ch: u8) -> Option<u32> {
    match ch {
        b'0'..=b'9' => Some(u32::from(ch - b'0')),
        b'a'..=b'f' => Some(u32::from(ch - b'a' + 10)),
        b'A'..=b'F' => Some(u32::from(ch - b'A' + 10)),
        _ => None,
    }
}

/// `html_strip_tags`: everything from a `<` to the next `>` is dropped, the two marks with it; a `>` outside a tag
/// is dropped too.
pub fn strip_tags(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut in_tag = false;
    for &ch in data {
        if ch == b'<' {
            in_tag = true;
        } else if ch == b'>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
    }
    out
}

/// `html_neutralize_bidi`: U+202A to U+202E (the bytes E2 80 AA to E2 80 AE) become the visible ASCII markers
/// [U+202A] to [U+202E]; the isolates and the marks are left as they are.
pub fn neutralize_bidi(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0usize;
    while i < data.len() {
        if i + 2 < data.len() && data[i] == 0xE2 && data[i + 1] == 0x80 && (0xAA..=0xAE).contains(&data[i + 2]) {
            out.extend_from_slice(b"[U+202");
            out.push(b"ABCDE"[usize::from(data[i + 2] - 0xAA)]);
            out.push(b']');
            i += 3;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_blocks_of_html_zig() {
        assert_eq!(
            encode(b"<div class=\"main\">&hello</div>"),
            b"&lt;div class=&quot;main&quot;&gt;&amp;hello&lt;/div&gt;".to_vec()
        );
        let text = b"Hello <World> & \"Friends\"";
        assert_eq!(decode(&encode(text)), text.to_vec());
        assert_eq!(decode(b"&#65;&#x42;&#x43;"), b"ABC".to_vec());
        assert_eq!(decode(b"&#x263A;"), "\u{263A}".as_bytes().to_vec());
        assert_eq!(strip_tags(b"<p>Hello <b>World</b></p>"), b"Hello World".to_vec());
        assert_eq!(decode(b"&#xD800;"), b"?".to_vec());
        assert_eq!(decode(b"&#1114112;"), b"&#1114112;".to_vec());
        assert_eq!(decode(b"&#65"), b"&#65".to_vec());
        assert_eq!(neutralize_bidi("x\u{202E}".as_bytes()), b"x[U+202E]".to_vec());
    }
}
