//! C code generation: the names and sizes of 18 C types, whether a word is a C keyword, and the text of an
//! `#include`, a `#define`, a `typedef`, a struct field and an escaped string literal.
//!
//! Ported from `engine/src/ccode.zig` at stzlib 9f08c4dec, function for function. A type id outside 0..=17 is read
//! as 0, `void`, as in Zig. A text answer is whole, whatever its length. The Zig functions write into the bridge's
//! fixed buffer and are bounded by their own limit of 4,096 bytes: past that limit `define`, `typedef` and
//! `struct_field` answer an empty text and `escape_string` stops; between the bridge's buffer (512 bytes for
//! `include` and `define`, 256 for `typedef` and `struct_field`) and that limit they write past the buffer; and
//! `include` has no limit at all. None of that is reproduced: each is a divergence, recorded in the group's report.
//!
//! The Zig file also has `ccode_func_decl`, over a C array of parameter types. No registered name reaches it (it is a
//! C export only), so it is not part of this library.

/// The C type of each id, 0 to 17.
const TYPE_NAMES: [&str; 18] = [
    "void", "int", "float", "double", "char", "char*", "int*", "void*", "int8_t", "int16_t", "int32_t", "int64_t",
    "uint8_t", "uint16_t", "uint32_t", "uint64_t", "bool", "size_t",
];

/// The size in bytes of each id's type, as the Zig table writes it (pointers of 8 bytes).
const SIZES: [i32; 18] = [0, 4, 4, 8, 1, 8, 8, 8, 1, 2, 4, 8, 1, 2, 4, 8, 1, 8];

/// The keywords of C99, as the Zig list writes them.
const KEYWORDS: [&str; 37] = [
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float",
    "for", "goto", "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof",
    "static", "struct", "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "_Bool", "_Complex",
    "_Imaginary",
];

/// The id's index in the tables: 0 for an id below 0 or above 17.
fn type_index(type_id: i32) -> usize {
    match usize::try_from(type_id) {
        Ok(t) if t <= 17 => t,
        _ => 0,
    }
}

pub fn type_name(type_id: i32) -> String {
    String::from(TYPE_NAMES[type_index(type_id)])
}

pub fn sizeof(type_id: i32) -> i32 {
    SIZES[type_index(type_id)]
}

pub fn is_keyword(word: &[u8]) -> i32 {
    if word.is_empty() || word.len() > 16 {
        return 0;
    }
    if KEYWORDS.iter().any(|kw| kw.as_bytes() == word) { 1 } else { 0 }
}

pub fn include(header: &[u8], is_system: i32) -> Vec<u8> {
    if header.is_empty() {
        return Vec::new();
    }
    let (open, close) = if is_system != 0 { (b'<', b'>') } else { (b'"', b'"') };
    let mut out = Vec::with_capacity(11 + header.len());
    out.extend_from_slice(b"#include ");
    out.push(open);
    out.extend_from_slice(header);
    out.push(close);
    out
}

pub fn define(name: &[u8], value: &[u8]) -> Vec<u8> {
    if name.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(9 + name.len() + value.len());
    out.extend_from_slice(b"#define ");
    out.extend_from_slice(name);
    if !value.is_empty() {
        out.push(b' ');
        out.extend_from_slice(value);
    }
    out
}

pub fn typedef(old_type: i32, new_name: &[u8]) -> Vec<u8> {
    if new_name.is_empty() {
        return Vec::new();
    }
    let tn = TYPE_NAMES[type_index(old_type)].as_bytes();
    let mut out = Vec::with_capacity(10 + tn.len() + new_name.len());
    out.extend_from_slice(b"typedef ");
    out.extend_from_slice(tn);
    out.push(b' ');
    out.extend_from_slice(new_name);
    out.push(b';');
    out
}

pub fn struct_field(type_id: i32, field_name: &[u8]) -> Vec<u8> {
    if field_name.is_empty() {
        return Vec::new();
    }
    let tn = TYPE_NAMES[type_index(type_id)].as_bytes();
    let mut out = Vec::with_capacity(6 + tn.len() + field_name.len());
    out.extend_from_slice(b"    ");
    out.extend_from_slice(tn);
    out.push(b' ');
    out.extend_from_slice(field_name);
    out.push(b';');
    out
}

/// The text as the body of a C string literal: a backslash, a double quote, a newline, a tab, a carriage return and
/// a zero byte are escaped; every other byte is kept.
pub fn escape_string(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    for &ch in input {
        match ch {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'"' => out.extend_from_slice(b"\\\""),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\r' => out.extend_from_slice(b"\\r"),
            0 => out.extend_from_slice(b"\\0"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // the Zig file's test blocks for the registered functions
    #[test]
    fn the_zig_test_blocks() {
        assert_eq!(type_name(1), "int");
        assert_eq!(type_name(5), "char*");
        assert_eq!((sizeof(1), sizeof(3), sizeof(4)), (4, 8, 1));
        assert_eq!(struct_field(1, b"count"), b"    int count;");
        assert_eq!(include(b"stdio.h", 1), b"#include <stdio.h>");
        assert_eq!(include(b"mylib.h", 0), b"#include \"mylib.h\"");
        assert_eq!(define(b"MAX_SIZE", b"1024"), b"#define MAX_SIZE 1024");
        assert_eq!(typedef(11, b"i64"), b"typedef int64_t i64;");
        assert_eq!((is_keyword(b"int"), is_keyword(b"return"), is_keyword(b"myvar")), (1, 1, 0));
        assert_eq!(escape_string(b"hello\n\"world\""), b"hello\\n\\\"world\\\"");
    }
}
