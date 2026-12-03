//! The reader's own checks, run by `cargo test`: small documents written here, read through the whole pipeline. The
//! frozen file guard (guard/file_guard.haro, scene 9) is the reader's test of record; these only catch a port that
//! does not run at all.

use super::filters;
use super::read::read;

fn hello_pdf(content_dict: &str, content: &[u8]) -> Vec<u8> {
    let mut v: Vec<u8> = Vec::new();
    v.extend_from_slice(b"%PDF-1.4\n");
    v.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    v.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    v.extend_from_slice(b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n");
    v.extend_from_slice(b"4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
    v.extend_from_slice(format!("5 0 obj\n<< /Length {} {content_dict}>>\nstream\n", content.len()).as_bytes());
    v.extend_from_slice(content);
    v.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n");
    v
}

const ZLIB_HELLO: [u8; 44] = [
    120, 218, 115, 10, 81, 208, 119, 51, 84, 48, 52, 82, 8, 73, 83, 48, 55, 82, 48, 49, 48, 80, 8, 73, 81, 208, 240, 72, 205, 201,
    201, 215, 84, 8, 201, 82, 112, 13, 1, 0, 151, 6, 8, 203,
];
const RAW_HELLO_X20: [u8; 46] = [
    115, 10, 81, 208, 119, 51, 84, 48, 52, 82, 8, 73, 83, 48, 55, 82, 48, 49, 48, 80, 8, 73, 81, 208, 240, 72, 205, 201, 201, 215,
    84, 8, 201, 82, 112, 13, 113, 26, 85, 51, 170, 102, 136, 168, 1, 0,
];

#[test]
fn inflates_zlib_and_raw() {
    let want = b"BT /F1 12 Tf 72 400 Td (Hello) Tj ET";
    assert_eq!(filters::flate(&ZLIB_HELLO).as_deref(), Ok(&want[..]));
    assert_eq!(filters::flate(&RAW_HELLO_X20).map(|v| v.len()), Ok(want.len() * 20));
}

#[test]
fn reads_a_one_page_pdf() {
    let r = read(&hello_pdf("", b"BT /F1 12 Tf 72 400 Td (Hello) Tj ET")).expect("read");
    assert_eq!(r.pages, 1);
    assert_eq!(r.version, b"1.4");
    assert!(!r.encrypted && !r.tagged);
    assert_eq!(r.page_heights, vec![792.0]);
    assert!(super::num::index_of(&r.text, b"Hello").is_some(), "text: {:?}", String::from_utf8_lossy(&r.text));
}

#[test]
fn reads_a_flate_content_stream() {
    let r = read(&hello_pdf("/Filter /FlateDecode ", &ZLIB_HELLO)).expect("read");
    assert!(super::num::index_of(&r.text, b"Hello").is_some(), "text: {:?}", String::from_utf8_lossy(&r.text));
}

#[test]
fn refuses_what_the_zig_refuses() {
    use super::model::PdfError;
    assert_eq!(read(b"plain words, no header").err(), Some(PdfError::NotPdf));
    assert_eq!(read(b"%PDF-1.4\n%%EOF\n").err(), Some(PdfError::NoPages));
    let locked = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R /Encrypt 2 0 R >>\n%%EOF\n";
    assert_eq!(read(locked).err(), Some(PdfError::Encrypted));
}

#[test]
fn a_deep_nesting_is_refused_not_followed() {
    let mut v = b"%PDF-1.4\n1 0 obj\n".to_vec();
    v.extend(std::iter::repeat_n(b'[', 100_000));
    v.extend_from_slice(b"\nendobj\n%%EOF\n");
    // no page: the deep array is an object the parser gives up on, and the reading ends as for any file without pages
    assert!(read(&v).is_err());
}
