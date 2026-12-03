//! The reader's shared types, ported from the struct declarations of pdf.zig at stzlib 9f08c4dec, field for field.
//!
//! Where the Zig points into its arena, these own their bytes (`Vec<u8>`), and an object the Zig shares by pointer
//! (a dictionary, a stream, a font) is shared here by `Rc`. Zig's u21 code points are u32 here.

use std::collections::HashMap;
use std::rc::Rc;

use super::syntax::Stream;

/// Why the reader stops. NotPdf, Encrypted and NoPages are pdf.zig's ReadError; the rest are the reasons a part of
/// it gives up on a piece of a document (the Zig's error names), and TooDeep and TooLarge are this port's refusals
/// of a hostile file (a nesting or a size the Zig follows until its stack or its memory runs out).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfError {
    NotPdf,
    Encrypted,
    NoPages,
    FileNotFound,
    /// the end of the bytes, where the parser wanted more (error.Eof)
    Eof,
    /// a byte no object starts with (error.Unexpected)
    Unexpected,
    UnsupportedFilter,
    /// a filter's bytes that do not decode (error.BadFlate and the like)
    BadData,
    /// a nesting deeper than this port follows (arrays, dictionaries, forms, the page tree)
    TooDeep,
    /// a decoded stream or an image larger than this port builds
    TooLarge,
    /// any other reason, named
    Other(&'static str),
}

/// A 2-D affine matrix [a b c d e f], as PDF writes it.
pub type M = [f64; 6];
pub const IDENT: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// A font, as loadFont reads it (pdf.zig `Font`). The methods are in font.rs.
#[derive(Clone)]
pub struct Font {
    pub two_byte: bool,
    /// the ToUnicode map: a code to its text (UTF-8)
    pub cmap: HashMap<u32, Vec<u8>>,
    /// a simple font's 256 codes to their text (UTF-8); None where the encoding says nothing
    pub enc: Vec<Option<Vec<u8>>>,
    pub widths: HashMap<u32, f32>,
    pub dw: f32,
    /// widths to text space: 1/1000, or a Type3 font's own FontMatrix
    pub wscale: f32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    /// a Type3 font's descriptor face name, without its subset tag
    pub t3_face: Vec<u8>,
    /// a standard font named without a /Widths array: its published widths, by code point
    pub std14w: Option<&'static [super::std14::Entry]>,
}

impl Default for Font {
    fn default() -> Font {
        Font {
            two_byte: false,
            cmap: HashMap::new(),
            enc: vec![None; 256],
            widths: HashMap::new(),
            dw: 500.0,
            wscale: 0.001,
            bold: false,
            italic: false,
            mono: false,
            t3_face: Vec::new(),
            std14w: None,
        }
    }
}

/// One glyph shown on a page (pdf.zig `Glyph`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    /// origin, page space with y DOWN from the page top
    pub x: f32,
    pub y: f32,
    /// advance
    pub w: f32,
    pub size: f32,
    pub bold: bool,
    pub mono: bool,
    pub italic: bool,
    /// its text: bytes t0 .. t0 + tn of the document's text bytes
    pub t0: u32,
    pub tn: u16,
    /// its text is a marked span's ActualText: logical, never mirrored
    pub actual: bool,
    /// its own width when character spacing (Tc) moves the pen further; -1 when that is the advance
    pub ink: f32,
}

impl Default for Glyph {
    fn default() -> Glyph {
        Glyph { x: 0.0, y: 0.0, w: 0.0, size: 0.0, bold: false, mono: false, italic: false, t0: 0, tn: 0, actual: false, ink: -1.0 }
    }
}

/// A thin rectangle or a stroked line: a table ruling (pdf.zig `Rule`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rule {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// An image XObject drawn on a page: where it lands (page coordinates, y down) and the stream it comes from.
#[derive(Clone)]
pub struct ImageRef {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub st: Rc<Stream>,
    pub w: u32,
    pub h: u32,
    pub bpc: u32,
}

/// The graphics state the interpreter keeps (pdf.zig `GState`).
#[derive(Clone)]
pub struct GState {
    pub ctm: M,
    pub font: Option<Rc<Font>>,
    pub fs: f64,
    pub tc: f64,
    pub tw: f64,
    pub th: f64,
    pub tl: f64,
    pub rise: f64,
    /// text render mode; 2 = fill and stroke, how a browser draws a bold it has no face for
    pub tr: u8,
    /// the non-stroking colour is white (a white band behind a row is no band)
    pub fill_white: bool,
}

impl Default for GState {
    fn default() -> GState {
        GState { ctm: IDENT, font: None, fs: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0, tr: 0, fill_white: false }
    }
}

/// An open marked-content span (pdf.zig `MarkSpan`).
#[derive(Clone)]
pub struct MarkSpan {
    pub actual: Option<Vec<u8>>,
    pub start: usize,
    pub x0: f32,
    pub x1: f32,
    pub tpl: Option<Glyph>,
}

impl MarkSpan {
    pub fn new(actual: Option<Vec<u8>>, start: usize) -> MarkSpan {
        MarkSpan { actual, start, x0: 1e9, x1: -1e9, tpl: None }
    }
}

/// A block's kind (pdf.zig `Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    Heading,
    ListItem,
    Code,
    Table,
    Caption,
    PageHeader,
    PageFooter,
}

/// A block of the reading order (pdf.zig `Block`).
#[derive(Clone, Debug)]
pub struct Block {
    pub page: u32,
    pub kind: Kind,
    pub level: u32,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub size: f32,
    pub bold: bool,
    pub mono: bool,
    pub text: Vec<u8>,
    pub italic: bool,
    /// a table's cells, row by row
    pub rows: Vec<Vec<Vec<u8>>>,
    pub lines: u32,
    /// a run-in heading cut from the start of a paragraph
    pub runin: bool,
}

impl Block {
    /// A block with the Zig's defaults for the fields its literals leave out: level 0, not italic, no rows, one
    /// line, not run-in.
    #[allow(clippy::too_many_arguments)]
    pub fn new(page: u32, kind: Kind, x0: f32, y0: f32, x1: f32, y1: f32, size: f32, bold: bool, mono: bool, text: Vec<u8>) -> Block {
        Block { page, kind, level: 0, x0, y0, x1, y1, size, bold, mono, text, italic: false, rows: Vec::new(), lines: 1, runin: false }
    }
}

/// A fragment: a run of glyphs on one line (pdf.zig `Frag`).
#[derive(Clone, Debug, Default)]
pub struct Frag {
    pub page: u32,
    pub x0: f32,
    pub x1: f32,
    pub base: f32,
    pub y0: f32,
    pub y1: f32,
    pub size: f32,
    pub bold: bool,
    pub mono: bool,
    pub text: Vec<u8>,
    /// >= 0: this unit is a whole table (the Zig's default -1)
    pub table: i32,
    /// a vector bullet sits just left of it
    pub bullet: bool,
    pub italic: bool,
    /// bytes of a bold lead-in that opens a line of regular text (a run-in heading), 0 if none
    pub lead_bold: usize,
}

impl Frag {
    /// A fragment with the Zig's defaults: table -1, no bullet, not italic, no bold lead-in.
    #[allow(clippy::too_many_arguments)]
    pub fn new(page: u32, x0: f32, x1: f32, base: f32, y0: f32, y1: f32, size: f32, bold: bool, mono: bool, text: Vec<u8>) -> Frag {
        Frag { page, x0, x1, base, y0, y1, size, bold, mono, text, table: -1, bullet: false, italic: false, lead_bold: 0 }
    }
}

/// An OCR line handed to the reader for a page that has NO text layer (pdf.zig `OcrLine`): its box in the pixels of
/// the page's largest image (y down), its text in logical order; `tight` for word-tight boxes, `stroke` the median
/// width of its ink strokes (0 unknown), mid0/mid1 the median of its words' tops and bottoms (0 and 0 when not given).
#[derive(Clone, Debug)]
pub struct OcrLine {
    pub page: u32,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub text: Vec<u8>,
    pub tight: bool,
    pub stroke: f32,
    pub mid0: f32,
    pub mid1: f32,
}

/// A mark found in a scanned page's pixels (pdf.zig `OcrMark`): kind 'r' rule, 'd' dot, 'f' fill, 'p' panel.
#[derive(Clone, Copy, Debug)]
pub struct OcrMark {
    pub page: u32,
    pub kind: u8,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// A page as the layout reads it (pdf.zig `Page`).
#[derive(Clone, Default)]
pub struct Page {
    pub glyphs: Vec<Glyph>,
    pub rules: Vec<Rule>,
    pub dots: Vec<Rule>,
    pub fills: Vec<Rule>,
    pub images: Vec<ImageRef>,
    pub width: f32,
    pub height: f32,
    pub panels: Vec<Rule>,
}

/// A table found on a page (pdf.zig `TableOut`).
#[derive(Clone, Debug, Default)]
pub struct TableOut {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub rows: Vec<Vec<Vec<u8>>>,
    pub size: f32,
    pub cols: Vec<[f32; 2]>,
    pub ruled: bool,
}

/// How an image is handed out (pdf.zig `ImageKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageKind {
    Samples,
    Jpeg,
    Unsupported,
}

/// A page image as the reader hands it out (pdf.zig `ImageOut`).
#[derive(Clone, Debug)]
pub struct ImageOut {
    pub page: u32,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub w: u32,
    pub h: u32,
    pub bpc: u32,
    pub ncomp: u32,
    pub filter: Vec<u8>,
    pub kind: ImageKind,
    pub data: Vec<u8>,
}

/// An image's colour space as imageSamples reads it (pdf.zig `ColorInfo`).
#[derive(Clone, Debug, Default)]
pub struct ColorInfo {
    pub n: u32,
    pub index_base: u32,
    pub index_hival: u32,
    pub index_lookup: Vec<u8>,
}

/// A read document (pdf.zig `Result`).
#[derive(Clone, Debug, Default)]
pub struct PdfResult {
    pub pages: u32,
    pub glyphs: usize,
    pub version: Vec<u8>,
    pub encrypted: bool,
    pub tagged: bool,
    /// each page's height in points, from its crop box (or media box)
    pub page_heights: Vec<f32>,
    pub blocks: Vec<Block>,
    pub text: Vec<u8>,
    /// the page images, in page order
    pub images: Vec<ImageOut>,
}

/// pdf.zig's kindName.
pub fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Paragraph => "paragraph",
        Kind::Heading => "heading",
        Kind::ListItem => "list_item",
        Kind::Code => "code",
        Kind::Table => "table",
        Kind::Caption => "caption",
        Kind::PageHeader => "page_header",
        Kind::PageFooter => "page_footer",
    }
}
