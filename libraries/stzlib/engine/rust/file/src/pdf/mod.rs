//! Softanza's native PDF reader -- the TEXT LAYER of a born-digital PDF -- ported from `engine/src/pdf.zig` and
//! `pdf_std14.zig` at stzlib 9f08c4dec, part for part (RULING FILE-PDF-01: the reader is part of the file group).
//!
//! Pipeline, as the Zig's: scan every "N G obj" (so a broken or missing xref table does not matter), expand object
//! streams, find the catalog, walk the page tree, decode each page's content (Flate/ASCIIHex/ASCII85/LZW/RunLength),
//! interpret the text operators with the fonts' ToUnicode maps and widths, then LAY OUT the glyphs: rows, fragments,
//! right-to-left lines put back in logical order, tables found from ruling lines, a column-aware reading order (an XY
//! cut that keeps spanning titles apart), and blocks classified as heading, paragraph, list item, code, table or page
//! furniture.
//!
//! The parts, and the Zig lines each ports:
//!   model    the shared structs                          num      conversions, the sort, UTF-8 helpers
//!   syntax   objects and the parser (16-339)             filters  the stream filters (340-522)
//!   doc      the document (523-764)                      std14    pdf_std14.zig (the standard fonts' widths)
//!   font     fonts and encodings (765-1148)              interp   content streams (1149-1703)
//!   ocr      OCR lines on scanned pages (1704-2264)      script   scripts: Arabic, Greek, digits (2265-3270)
//!   layout   pages to fragments (3271-3789)              tables1  ruled and ladder tables (3790-4861)
//!   tables2  aligned tables, growing, stacking (4862-5991)  order  reading order, lists, furniture (5992-6729)
//!   images   page images (6730-6980)                     read     the whole reading (6981-8090)

pub mod doc;
pub mod filters;
pub mod font;
pub mod images;
pub mod interp;
pub mod layout;
pub mod model;
pub mod num;
pub mod ocr;
pub mod order;
pub mod read;
pub mod script;
pub mod std14;
pub mod syntax;
pub mod tables1;
pub mod tables2;
#[cfg(test)]
mod tests;

pub use model::{kind_name, Block, ImageKind, ImageOut, Kind, OcrLine, OcrMark, PdfError, PdfResult};
pub use read::{read, read_ocr};
