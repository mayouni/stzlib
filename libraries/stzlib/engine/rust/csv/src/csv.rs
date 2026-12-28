//! The csv group, ported from `engine/src/csv.zig` and `ring_bridge_csv.zig` at stzlib 9f08c4dec, function for
//! function: the same line splitting, the same field reading, the same answers.
//!
//! THE READING, as csv.zig writes it. A text is cut into lines at LF, CR or CR LF; an empty line is skipped. A line is
//! cut into fields at the separator, one byte. A field that starts with a quote runs to the next quote not doubled,
//! "" inside it is one quote, and the byte after its closing quote is skipped when it is the separator; a field with no
//! closing quote runs to the end of its line. Cells are bytes, as they were (no UTF-8 is required or checked). Rows and
//! columns are counted from 0. The empty separator is ';'.
//!
//! One reading is this port's own since 2026-12-28 (RADAR-LOSSLIST-01), after RFC 4180: a quoted field runs over line
//! breaks when its closing quote is followed by the separator, a line break or the end of the text. When it is not, or
//! there is none, the field stops at the end of its line, as in csv.zig.
//!
//! Differences from the Zig column, each in the batch report:
//! * get_cell answers the cell whole; the Zig bridge copies it through an 8,192-byte buffer and cuts it there;
//! * to_string answers the document whole; the Zig bridge writes it into a 65,536-byte buffer and cuts it there;
//! * a separator of more than one byte is refused: the Zig reads its first byte alone, so a two-byte separator (the
//!   Arabic comma, U+060C) splits on a byte that starts other characters;
//! * the C exports of `stz_csv_entry.zig` are not carried: no engine library and no library file calls them
//!   (engine.zig exports the same names from its own copy of csv.zig).

/// A parsed text: its rows of cells, and the separator it was read with.
pub struct Csv {
    rows: Vec<Vec<Vec<u8>>>,
    separator: u8,
}

impl Csv {
    pub fn rows(&self) -> &[Vec<Vec<u8>>] {
        &self.rows
    }
}

/// The separator byte a separator text names: ';' for the empty text, the byte for a text of one byte; a longer text
/// is refused.
pub fn separator(sep: &[u8]) -> Result<u8, String> {
    match sep {
        [] => Ok(b';'),
        [b] => Ok(*b),
        _ => Err(format!("the separator is {} bytes; a separator is one byte, or empty for ;", sep.len())),
    }
}

/// csv.zig's parseField: the field starting at `start` of a text that ends with its line, and where the next one starts.
fn parse_field(line: &[u8], start: usize, sep: u8) -> (Vec<u8>, usize) {
    if line.get(start) == Some(&b'"') {
        let end_quote = closing_quote(line, start).unwrap_or(line.len());
        let mut bytes = Vec::with_capacity(end_quote - start - 1);
        let mut rpos = start + 1;
        while rpos < end_quote {
            bytes.push(line[rpos]);
            rpos += if line[rpos] == b'"' && rpos + 1 < end_quote && line[rpos + 1] == b'"' { 2 } else { 1 };
        }
        return (bytes, end_quote + 1 + usize::from(line.get(end_quote + 1) == Some(&sep)));
    }
    let end = line[start..].iter().position(|b| *b == sep).map_or(line.len(), |i| start + i);
    (line[start..end].to_vec(), end + usize::from(end < line.len()))
}

/// The quote that closes the one at `open`: the first after it that is not doubled.
fn closing_quote(data: &[u8], open: usize) -> Option<usize> {
    let mut i = open + 1;
    while i < data.len() {
        if data[i] != b'"' {
            i += 1;
        } else if data.get(i + 1) == Some(&b'"') {
            i += 2;
        } else {
            return Some(i);
        }
    }
    None
}

/// Where the line holding `from` ends: at its LF or CR, or at the end of the text.
fn line_end(data: &[u8], from: usize) -> usize {
    data[from..].iter().position(|b| matches!(b, b'\n' | b'\r')).map_or(data.len(), |i| from + i)
}

/// The end of the row's text once the field at `pos` is counted: past `end` when the field is quoted and closes on a
/// later line, its closing quote followed by the separator, a line break or the end of the text.
fn row_end(data: &[u8], pos: usize, end: usize, sep: u8) -> usize {
    if data.get(pos) != Some(&b'"') {
        return end;
    }
    match closing_quote(data, pos) {
        Some(q) if q > end && data.get(q + 1).is_none_or(|b| *b == sep || matches!(b, b'\n' | b'\r')) => {
            line_end(data, q + 1)
        }
        _ => end,
    }
}

/// csv.zig's stz_csv_parse over a non-empty text, with the one reading the head of this file names.
fn parse_rows(data: &[u8], sep: u8) -> Vec<Vec<Vec<u8>>> {
    let mut rows = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let mut end = line_end(data, at);
        if end > at {
            let mut row: Vec<Vec<u8>> = Vec::new();
            let mut pos = at;
            while pos < end {
                end = row_end(data, pos, end, sep);
                let (field, next) = parse_field(&data[..end], pos, sep);
                row.push(field);
                pos = next;
            }
            rows.push(row);
        }
        at = end;
        if data.get(at) == Some(&b'\r') {
            at += 1;
        }
        if data.get(at) == Some(&b'\n') {
            at += 1;
        }
    }
    rows
}

/// The empty text answers no object (the null handle 0); any other text a parsed document.
pub fn parse(data: &[u8], sep: &[u8]) -> Result<Option<Csv>, String> {
    let separator = separator(sep)?;
    if data.is_empty() {
        return Ok(None);
    }
    Ok(Some(Csv { rows: parse_rows(data, separator), separator }))
}

/// The rows of a text, for dump: none for the empty text.
pub fn rows_of(data: &[u8], sep: &[u8]) -> Result<Vec<Vec<Vec<u8>>>, String> {
    Ok(parse(data, sep)?.map(|c| c.rows).unwrap_or_default())
}

pub fn free(c: Option<Csv>) {
    drop(c);
}

pub fn row_count(c: Option<&Csv>) -> usize {
    c.map_or(0, |c| c.rows.len())
}

pub fn col_count(c: Option<&Csv>, row: usize) -> usize {
    c.and_then(|c| c.rows.get(row)).map_or(0, Vec::len)
}

pub fn get_cell(c: Option<&Csv>, row: usize, col: usize) -> Vec<u8> {
    c.and_then(|c| c.rows.get(row)).and_then(|r| r.get(col)).cloned().unwrap_or_default()
}

/// 1 when the text has two rows or more, its first row has a cell, and every row has as many cells as the first.
pub fn is_valid(data: &[u8], sep: &[u8]) -> Result<i32, String> {
    let separator = separator(sep)?;
    if data.is_empty() {
        return Ok(0);
    }
    let rows = parse_rows(data, separator);
    if rows.len() < 2 {
        return Ok(0);
    }
    let expected = rows[0].len();
    if expected == 0 {
        return Ok(0);
    }
    Ok(i32::from(rows[1..].iter().all(|r| r.len() == expected)))
}

/// The cells joined by the separator, the rows by LF, as they are (no field is quoted again).
pub fn to_string(c: Option<&Csv>) -> Vec<u8> {
    let Some(c) = c else { return Vec::new() };
    let mut out = Vec::new();
    for (ri, row) in c.rows.iter().enumerate() {
        if ri > 0 {
            out.push(b'\n');
        }
        for (ci, cell) in row.iter().enumerate() {
            if ci > 0 {
                out.push(c.separator);
            }
            out.extend_from_slice(cell);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{is_valid, parse_rows};

    fn grid(text: &str) -> Vec<Vec<String>> {
        let cell = |c: &Vec<u8>| String::from_utf8_lossy(c).into_owned();
        parse_rows(text.as_bytes(), b';').iter().map(|r| r.iter().map(cell).collect()).collect()
    }

    #[test]
    fn a_quoted_cell_runs_over_line_breaks() {
        assert_eq!(grid("n;m\n\"a\nb\";1\n2;3"), [["n", "m"], ["a\nb", "1"], ["2", "3"]]);
        assert_eq!(grid("n;m\r\n1;\"a\r\n\r\nb\"\r\n2;3"), [["n", "m"], ["1", "a\r\n\r\nb"], ["2", "3"]]);
        assert_eq!(grid("\"a\nb\";\"c\nd\""), [["a\nb", "c\nd"]]);
        assert_eq!(grid("\"a;\n\"\"b\";1"), [["a;\n\"b", "1"]]);
    }

    #[test]
    fn a_quote_with_no_proper_end_stops_at_its_line() {
        assert_eq!(grid("\"abc\nx;y"), [vec!["abc"], vec!["x", "y"]]);
        assert_eq!(grid("\"abc;d\n\"x\"y;1"), [vec!["abc;d"], vec!["x", "y", "1"]]);
    }

    #[test]
    fn a_separator_at_the_end_adds_no_cell() {
        assert_eq!(grid("n;m\n1;\n\"a\nb\";"), [vec!["n", "m"], vec!["1"], vec!["a\nb"]]);
        assert_eq!(is_valid(b"n;m\n\"a\nb\";1", b";"), Ok(1));
        assert_eq!(is_valid(b"n;m\n\"a\nb;1", b";"), Ok(0));
    }

    #[test]
    fn many_open_quotes_take_no_time() {
        let text = "\"open;1\n".repeat(200_000);
        let started = std::time::Instant::now();
        assert_eq!(grid(&text).len(), 200_000);
        assert!(started.elapsed().as_secs() < 5);
    }
}
