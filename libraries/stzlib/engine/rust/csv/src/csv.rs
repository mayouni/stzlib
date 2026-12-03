//! The csv group, ported from `engine/src/csv.zig` and `ring_bridge_csv.zig` at stzlib 9f08c4dec, function for
//! function: the same line splitting, the same field reading, the same answers.
//!
//! THE READING, as csv.zig writes it. A text is cut into lines at LF, CR or CR LF; an empty line is skipped. A line is
//! cut into fields at the separator, one byte. A field that starts with a quote runs to the next quote not doubled,
//! "" inside it is one quote, and the byte after its closing quote is skipped when it is the separator; a field with no
//! closing quote runs to the end of its line. Cells are bytes, as they were (no UTF-8 is required or checked). Rows and
//! columns are counted from 0. The empty separator is ';'.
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

/// csv.zig's parseField: the field starting at `start`, and where the next one starts.
fn parse_field(line: &[u8], start: usize, sep: u8) -> (Vec<u8>, usize) {
    if start >= line.len() {
        return (Vec::new(), line.len());
    }
    if line[start] == b'"' {
        let mut i = start + 1;
        let mut end_quote = line.len();
        while i < line.len() {
            if line[i] == b'"' {
                if i + 1 < line.len() && line[i + 1] == b'"' {
                    i += 2;
                } else {
                    end_quote = i;
                    break;
                }
            } else {
                i += 1;
            }
        }
        let mut field = Vec::with_capacity(end_quote - start - 1);
        let mut rpos = start + 1;
        while rpos < end_quote {
            if line[rpos] == b'"' && rpos + 1 < end_quote && line[rpos + 1] == b'"' {
                field.push(b'"');
                rpos += 2;
            } else {
                field.push(line[rpos]);
                rpos += 1;
            }
        }
        let mut next = end_quote + 1;
        if next < line.len() && line[next] == sep {
            next += 1;
        }
        return (field, next);
    }
    let mut i = start;
    while i < line.len() && line[i] != sep {
        i += 1;
    }
    let next = if i < line.len() { i + 1 } else { i };
    (line[start..i].to_vec(), next)
}

/// csv.zig's stz_csv_parse over a non-empty text.
fn parse_rows(data: &[u8], sep: u8) -> Vec<Vec<Vec<u8>>> {
    let mut rows = Vec::new();
    let mut line_start = 0;
    while line_start < data.len() {
        let mut line_end = line_start;
        while line_end < data.len() && data[line_end] != b'\n' && data[line_end] != b'\r' {
            line_end += 1;
        }
        let line = &data[line_start..line_end];
        if !line.is_empty() {
            let mut row: Vec<Vec<u8>> = Vec::new();
            let mut pos = 0;
            while pos < line.len() {
                let (field, next) = parse_field(line, pos, sep);
                row.push(field);
                if next <= pos {
                    break;
                }
                pos = next;
                if pos > line.len() {
                    break;
                }
            }
            rows.push(row);
        }
        line_start = line_end;
        if line_start < data.len() && data[line_start] == b'\r' {
            line_start += 1;
        }
        if line_start < data.len() && data[line_start] == b'\n' {
            line_start += 1;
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
