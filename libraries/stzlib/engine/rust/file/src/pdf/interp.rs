//! Content streams, ported from the "Content streams" part of pdf.zig at stzlib 9f08c4dec (lines 1149-1703): the
//! matrix helpers and the interpreter that turns a page's operators into glyphs, rulings, bullet dots, filled bands
//! and image placements. Glyph, Rule, ImageRef, GState and MarkSpan are in model.rs.
//!
//! The interpreter holds the page's output lists by `&mut`, as the Zig holds them by pointer; a font it loads is
//! kept in the caller's cache, keyed by the address of the font's dictionary (the Zig's @intFromPtr).
//!
//! Differences from the Zig, in the group's report: none in behaviour. A Form XObject is followed nine levels deep,
//! as the Zig's depth bound has it.

use std::collections::HashMap;
use std::rc::Rc;

use super::doc::{eq, num_of, Doc};
use super::font::{face_base, latin1_to_utf8, load_font, utf16be_to_utf8};
use super::model::{Font, GState, Glyph, ImageRef, MarkSpan, PdfError, Rule, IDENT, M};
use super::num;
use super::num::f32_of;
use super::script::{first_cp, is_mark_cp};
use super::syntax::{is_ws, Bytes, Dict, Obj, Parser};

/// m1 then m2: the product m1 x m2 of two PDF matrices.
pub fn mul(m1: M, m2: M) -> M {
    [
        m1[0] * m2[0] + m1[1] * m2[2],
        m1[0] * m2[1] + m1[1] * m2[3],
        m1[2] * m2[0] + m1[3] * m2[2],
        m1[2] * m2[1] + m1[3] * m2[3],
        m1[4] * m2[0] + m1[5] * m2[2] + m2[4],
        m1[4] * m2[1] + m1[5] * m2[3] + m2[5],
    ]
}

/// The point (x, y) under the matrix m.
pub fn apply(m: M, x: f64, y: f64) -> [f64; 2] {
    [x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5]]
}

/// The empty bounding box of a pending path.
const NO_BOX: [f64; 4] = [1e18, 1e18, -1e18, -1e18];

/// The interpreter of one page's content (pdf.zig `Interp`).
pub struct Interp<'a> {
    pub d: &'a mut Doc,
    pub glyphs: &'a mut Vec<Glyph>,
    pub rules: &'a mut Vec<Rule>,
    pub dots: &'a mut Vec<Rule>,
    pub fills: &'a mut Vec<Rule>,
    pub images: &'a mut Vec<ImageRef>,
    pub text: &'a mut Vec<u8>,
    pub fonts: &'a mut HashMap<usize, Rc<Font>>,
    pub page_top: f64,
    pub page_left: f64,
    gs: GState,
    stack: Vec<GState>,
    tm: M,
    tlm: M,
    /// pending rectangles and segments, user space
    path: Vec<[f64; 4]>,
    /// the bounding box of the whole pending path, curves included
    pb: [f64; 4],
    /// the pending path has a curve (a disc or a circle, not a ruling)
    curved: bool,
    /// the pending rectangles of a few points, square: check boxes if stroked
    squares: Vec<[f64; 4]>,
    cur: [f64; 2],
    /// (the start of the current subpath: set by `m`, as the Zig sets it; no operator reads it)
    #[allow(dead_code)]
    start: [f64; 2],
    depth: u32,
    /// open marked-content spans: the ActualText of each (None when it has none) and the glyph count at its start
    marked: Vec<MarkSpan>,
}

/// The operand as a number; 0 for anything else.
pub fn nv(o: &Obj) -> f64 {
    match o {
        Obj::Num(v) => *v,
        _ => 0.0,
    }
}

/// The last six operands as a matrix (the caller has checked there are six).
pub fn nums6(n: &[Obj]) -> M {
    let b = n.len() - 6;
    [nv(&n[b]), nv(&n[b + 1]), nv(&n[b + 2]), nv(&n[b + 3]), nv(&n[b + 4]), nv(&n[b + 5])]
}

impl<'a> Interp<'a> {
    /// An interpreter for one page, its state as the Zig's defaults have it.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        d: &'a mut Doc,
        glyphs: &'a mut Vec<Glyph>,
        rules: &'a mut Vec<Rule>,
        dots: &'a mut Vec<Rule>,
        fills: &'a mut Vec<Rule>,
        images: &'a mut Vec<ImageRef>,
        text: &'a mut Vec<u8>,
        fonts: &'a mut HashMap<usize, Rc<Font>>,
        page_top: f64,
        page_left: f64,
    ) -> Interp<'a> {
        Interp {
            d,
            glyphs,
            rules,
            dots,
            fills,
            images,
            text,
            fonts,
            page_top,
            page_left,
            gs: GState::default(),
            stack: Vec::new(),
            tm: IDENT,
            tlm: IDENT,
            path: Vec::new(),
            pb: NO_BOX,
            curved: false,
            squares: Vec::new(),
            cur: [0.0, 0.0],
            start: [0.0, 0.0],
            depth: 0,
            marked: Vec::new(),
        }
    }

    /// The font a resource name selects, loaded once per font dictionary.
    fn font_for(&mut self, res: Option<&Rc<Dict>>, name: &[u8]) -> Option<Rc<Font>> {
        let r = res?;
        let fdict = self.d.dict_of(&r.get(b"Font").unwrap_or(Obj::Nul))?;
        let fo = fdict.get(name)?;
        let fd = self.d.dict_of(&fo)?;
        let key = Rc::as_ptr(&fd).addr();
        if let Some(f) = self.fonts.get(&key) {
            return Some(f.clone());
        }
        let mut f = load_font(&mut *self.d, &fd).ok()?;
        // a synthetic bold: the Type3 face has a twin on the page drawn from the real font file (k03's headings in
        // FranklinGothic-Book emboldened beside its body in FranklinGothic-Book) -- a variable font drawn entirely
        // as Type3 (Bahnschrift) has no such twin and keeps the weight its name says
        if !f.t3_face.is_empty() && !f.bold {
            for ov in fdict.vals.iter() {
                let Some(od) = self.d.dict_of(ov) else { continue };
                if Rc::ptr_eq(&od, &fd) {
                    continue;
                }
                let sub = self.d.resolve(&od.get(b"Subtype").unwrap_or(Obj::Nul));
                if sub.is_name(b"Type3") {
                    continue;
                }
                let mut desc_d: Option<Rc<Dict>> = self.d.dict_of(&od.get(b"FontDescriptor").unwrap_or(Obj::Nul));
                if desc_d.is_none() {
                    let dfs = self.d.resolve(&od.get(b"DescendantFonts").unwrap_or(Obj::Nul));
                    if let Obj::Arr(dfa) = &dfs {
                        if !dfa.is_empty() {
                            if let Some(df0) = self.d.dict_of(&dfa[0]) {
                                desc_d = self.d.dict_of(&df0.get(b"FontDescriptor").unwrap_or(Obj::Nul));
                            }
                        }
                    }
                }
                let Some(dd) = desc_d else { continue };
                let nm = self.d.resolve(&dd.get(b"FontName").unwrap_or(Obj::Nul));
                if let Obj::Name(nmv) = &nm {
                    if eq(face_base(nmv), &f.t3_face) {
                        f.bold = true;
                        break;
                    }
                }
            }
        }
        let rc = Rc::new(f);
        self.fonts.insert(key, rc.clone());
        Some(rc)
    }

    /// A string shown: each code a glyph, the pen moved by its advance.
    fn show(&mut self, s: &[u8]) {
        let Some(f) = self.gs.font.clone() else { return };
        let mut i: usize = 0;
        while i < s.len() {
            let mut code: u32 = u32::from(s[i]);
            let mut single = true;
            if f.two_byte && i + 1 < s.len() {
                code = (u32::from(s[i]) << 8) | u32::from(s[i + 1]);
                i += 2;
                single = false;
            } else {
                i += 1;
            }
            let w0: f64 = f64::from(f.width(code) * f.wscale);
            let fs = self.gs.fs;
            let th = self.gs.th;
            let trm = mul([fs * th, 0.0, 0.0, fs, 0.0, self.gs.rise], mul(self.tm, self.gs.ctm));
            let mut tx = w0 * fs + self.gs.tc;
            if single && code == 32 {
                tx += self.gs.tw;
            }
            tx *= th;
            let m = mul(self.tm, self.gs.ctm);
            let adv = (tx * m[0]).abs();
            // the glyph's own extent: positive character spacing (Tc) moves the pen past the ink and is a gap after
            // the glyph -- a producer that letter-spaces one heading and never resets Tc leaves every later cell 0.9 pt
            // wider, and two columns 8 pt apart touched (golden_v35/y13). Only the column cut reads it (fragments): the
            // word spaces keep the advance, or a letter-spaced word reads as spaced letters (golden_v36/z10)
            let ink: f64 = if self.gs.tc > 0.0 { ((tx - self.gs.tc * th) * m[0]).abs() } else { adv };
            let size = (trm[2] * trm[2] + trm[3] * trm[3]).sqrt();
            let upright = m[0] > 0.0 && m[1].abs() < 0.2 * m[0].abs();
            let mut t: &[u8] = f.text(code);
            if t.len() == 3 && t[0] == 0xEF && t[1] == 0xAC && t[2] <= 0x86 {
                t = match t[2] {
                    0x80 => &b"ff"[..],
                    0x81 => &b"fi"[..],
                    0x82 => &b"fl"[..],
                    0x83 => &b"ffi"[..],
                    0x84 => &b"ffl"[..],
                    _ => &b"st"[..],
                };
            }
            // a producer may map its space glyph to a TAB (or a line end), and an accent piece to U+0000
            if t.len() == 1 && (t[0] == 9 || t[0] == 10 || t[0] == 13) {
                t = &b" "[..];
            }
            if t.len() == 1 && t[0] == 0 {
                t = &b""[..];
            }
            // a spacing form of a diacritic -- MuPDF maps its shadda glyph to U+0020 U+0651 -- is the mark alone
            if t.len() > 2 && t[0] == b' ' && is_mark_cp(first_cp(&t[1..])) {
                t = &t[1..];
            }
            if upright && size > 0.5 {
                if let Some(ms) = self.marked.last_mut() {
                    // (inside a marked span every glyph counts for its extent: a conjunct or a vowel sign whose
                    //  ToUnicode is empty still occupies its place, and the span's ActualText names it)
                    let gx: f32 = f32_of(trm[4] - self.page_left);
                    ms.x0 = ms.x0.min(gx);
                    ms.x1 = ms.x1.max(gx + f32_of(adv));
                    if ms.tpl.is_none() {
                        ms.tpl = Some(Glyph {
                            x: gx,
                            y: f32_of(self.page_top - trm[5]),
                            w: f32_of(adv),
                            size: f32_of(size),
                            bold: f.bold || self.gs.tr == 2,
                            mono: f.mono,
                            italic: f.italic,
                            t0: 0,
                            tn: 0,
                            actual: false,
                            ink: -1.0,
                        });
                    }
                }
            }
            if upright && !t.is_empty() && size > 0.5 {
                let t0: u32 = u32::try_from(self.text.len()).expect("pdf: the text past 4 GB");
                self.text.extend_from_slice(t);
                self.glyphs.push(Glyph {
                    x: f32_of(trm[4] - self.page_left),
                    y: f32_of(self.page_top - trm[5]),
                    w: f32_of(adv),
                    size: f32_of(size),
                    bold: f.bold || self.gs.tr == 2,
                    mono: f.mono,
                    italic: f.italic,
                    t0,
                    tn: u16::try_from(t.len().min(65535)).expect("pdf: a glyph's text length"),
                    actual: false,
                    ink: if self.gs.tc > 0.0 { f32_of(ink) } else { -1.0 },
                });
            }
            self.tm = mul([1.0, 0.0, 0.0, 1.0, tx, 0.0], self.tm);
        }
    }

    fn touch(&mut self, q: [f64; 2]) {
        self.pb = [self.pb[0].min(q[0]), self.pb[1].min(q[1]), self.pb[2].max(q[0]), self.pb[3].max(q[1])];
    }

    /// The pending path painted (keep) or dropped: its rulings, bullet dots and filled bands recorded.
    fn flush_path(&mut self, keep: bool, fill: bool) {
        // a small filled shape is a candidate list bullet (browsers draw list discs as paths, not glyphs)
        // (a stroked square of a few points -- a check box drawn before an item -- is a bullet too, one by one: a form
        //  draws all its boxes with one stroke)
        if keep && !fill {
            for q in &self.squares {
                self.dots.push(Rule {
                    x0: f32_of(q[0] - self.page_left),
                    x1: f32_of(q[2] - self.page_left),
                    y0: f32_of(self.page_top - q[3]),
                    y1: f32_of(self.page_top - q[1]),
                });
            }
        }
        self.squares.clear();
        // (a box stroked as three or four straight lines -- GDI draws a check box so -- and a lone short stroke, a dash
        //  bullet, are bullets too)
        if keep && !fill && self.pb[0] < 1e17 {
            let bw = self.pb[2] - self.pb[0];
            let bh = self.pb[3] - self.pb[1];
            let mut straight = !self.path.is_empty() && self.path.len() <= 4;
            for q in &self.path {
                if (q[2] - q[0]).abs() > 0.5 && (q[3] - q[1]).abs() > 0.5 {
                    straight = false;
                }
            }
            let boxed = straight
                && self.path.len() >= 3
                && bw >= 4.0
                && bh >= 4.0
                && bw <= 10.0
                && bh <= 10.0
                && (bw - bh).abs() <= 1.5;
            let dash = straight && self.path.len() == 1 && bw >= 3.5 && bw <= 9.0 && bh <= 0.6;
            if boxed || dash {
                let cyb = (self.pb[1] + self.pb[3]) / 2.0;
                let hh: f64 = if dash { 1.5 } else { bh / 2.0 };
                self.dots.push(Rule {
                    x0: f32_of(self.pb[0] - self.page_left),
                    x1: f32_of(self.pb[2] - self.page_left),
                    y0: f32_of(self.page_top - (cyb + hh)),
                    y1: f32_of(self.page_top - (cyb - hh)),
                });
            }
        }
        if (fill || self.curved) && self.pb[0] < 1e17 {
            let w = self.pb[2] - self.pb[0];
            let h = self.pb[3] - self.pb[1];
            if w >= 1.0 && h >= 1.0 && w <= 9.0 && h <= 9.0 && w <= 2.2 * h && h <= 2.2 * w {
                self.dots.push(Rule {
                    x0: f32_of(self.pb[0] - self.page_left),
                    x1: f32_of(self.pb[2] - self.page_left),
                    y0: f32_of(self.page_top - self.pb[3]),
                    y1: f32_of(self.page_top - self.pb[1]),
                });
            }
        }
        self.pb = NO_BOX;
        self.curved = false;
        if keep && fill && !self.gs.fill_white {
            for r in &self.path {
                let w = (r[2] - r[0]).abs();
                let h = (r[3] - r[1]).abs();
                if w >= 20.0 && h >= 5.0 && h <= 80.0 {
                    self.fills.push(Rule {
                        x0: f32_of(r[0].min(r[2]) - self.page_left),
                        x1: f32_of(r[0].max(r[2]) - self.page_left),
                        y0: f32_of(self.page_top - r[1].max(r[3])),
                        y1: f32_of(self.page_top - r[1].min(r[3])),
                    });
                }
            }
        }
        if keep {
            for r in &self.path {
                let x0 = r[0].min(r[2]);
                let x1 = r[0].max(r[2]);
                let y0 = r[1].min(r[3]);
                let y1 = r[1].max(r[3]);
                let w = x1 - x0;
                let h = y1 - y0;
                if (h <= 2.5 && w > 4.0) || (w <= 2.5 && h > 4.0) {
                    self.rules.push(Rule {
                        x0: f32_of(x0 - self.page_left),
                        x1: f32_of(x1 - self.page_left),
                        y0: f32_of(self.page_top - y1),
                        y1: f32_of(self.page_top - y0),
                    });
                }
            }
        }
        self.path.clear();
    }

    /// A content stream run with its resources. A Form XObject runs inside it, at most nine levels deep.
    pub fn run(&mut self, data: &[u8], res: Option<Rc<Dict>>) -> Result<(), PdfError> {
        if self.depth > 8 {
            return Ok(());
        }
        self.depth += 1;
        let r = self.run_ops(data, res.as_ref());
        self.depth -= 1;
        r
    }

    /// The body of `run`, between its depth count's step up and step down (the Zig's `defer`).
    fn run_ops(&mut self, data: &[u8], res: Option<&Rc<Dict>>) -> Result<(), PdfError> {
        let mut p = Parser::new(Rc::from(data), 0, None);
        let mut ops: Vec<Obj> = Vec::new();
        loop {
            let o = match p.parse() {
                Ok(o) => o,
                Err(PdfError::Eof) => break,
                Err(_) => continue,
            };
            let op: Bytes = match o {
                Obj::Op(t) => t,
                other => {
                    ops.push(other);
                    continue;
                }
            };
            let op: &[u8] = &op;
            // (the operands taken, which leaves the list empty for the next operator: the Zig's deferred clear)
            let n_owned = std::mem::take(&mut ops);
            let n: &[Obj] = &n_owned;
            if eq(op, b"BI") {
                // inline image: skip to EI
                let Some(idp) = num::index_of_pos(data, p.i, b"ID") else { break };
                let mut k = idp + 2;
                while k + 2 < data.len() {
                    if data[k] == b'E'
                        && data[k + 1] == b'I'
                        && is_ws(data[k - 1])
                        && (k + 2 >= data.len() || is_ws(data[k + 2]))
                    {
                        break;
                    }
                    k += 1;
                }
                p.i = k + 2;
                continue;
            }
            if eq(op, b"BDC") || eq(op, b"BMC") {
                // marked content: a span with an /ActualText says what its glyphs READ as (Chrome writes one round
                // a letter drawn as a base glyph plus an accent glyph its ToUnicode cannot name)
                let mut actual: Option<Vec<u8>> = None;
                if eq(op, b"BDC") && n.len() >= 2 {
                    if let Obj::Dict(pd) = &n[1] {
                        if let Some(Obj::Str(sv)) = pd.get(b"ActualText") {
                            // (UTF-16 with its byte-order mark, or PDFDocEncoding -- Latin-1 above 0x9F: a no-break
                            //  space arrives as the byte A0, which copied raw is not UTF-8)
                            let dec = if sv.len() >= 2 && sv[0] == 0xFE && sv[1] == 0xFF {
                                utf16be_to_utf8(&sv[2..])
                            } else {
                                latin1_to_utf8(&sv)
                            };
                            // (a soft hyphen marks where a word MAY break: invisible, and a hyphen drawn at a line end is
                            //  a glyph of its own)
                            actual = Some(num::replace_all(&dec, "\u{00AD}".as_bytes(), b""));
                        }
                    }
                }
                self.marked.push(MarkSpan::new(actual, self.glyphs.len()));
                continue;
            }
            if eq(op, b"EMC") {
                if let Some(MarkSpan { actual: Some(act), start, x0: mx0, x1: mx1, tpl }) = self.marked.pop() {
                    let gl_len = self.glyphs.len();
                    if gl_len > start || tpl.is_some() {
                        // the span's glyphs become ONE glyph over their width, reading as the ActualText
                        let mut x0: f32 = mx0;
                        let mut x1: f32 = mx1;
                        for g in &self.glyphs[start..] {
                            x0 = x0.min(g.x);
                            x1 = x1.max(g.x + g.w);
                        }
                        // (one of the two exists: the test above)
                        let first0 = if gl_len > start { Some(self.glyphs[start]) } else { tpl };
                        if let Some(mut first) = first0 {
                            first.x = x0;
                            first.w = x1 - x0;
                            first.t0 = u32::try_from(self.text.len()).expect("pdf: the text past 4 GB");
                            first.tn = u16::try_from(act.len()).expect("pdf: an ActualText past 65535 bytes");
                            first.actual = true;
                            self.text.extend_from_slice(&act);
                            self.glyphs.truncate(start);
                            if !act.is_empty() {
                                self.glyphs.push(first);
                            }
                        }
                    }
                }
                continue;
            }
            if eq(op, b"q") {
                self.stack.push(self.gs.clone());
            } else if eq(op, b"Q") {
                if let Some(g) = self.stack.pop() {
                    self.gs = g;
                }
            } else if eq(op, b"cm") {
                if n.len() >= 6 {
                    self.gs.ctm = mul(nums6(n), self.gs.ctm);
                }
            } else if eq(op, b"BT") {
                self.tm = IDENT;
                self.tlm = IDENT;
            } else if eq(op, b"Tf") {
                if n.len() >= 2 {
                    if let Obj::Name(nm) = &n[0] {
                        self.gs.font = self.font_for(res, nm);
                    }
                    if let Obj::Num(v) = &n[1] {
                        self.gs.fs = *v;
                    }
                }
            } else if eq(op, b"Td") {
                if n.len() >= 2 {
                    self.td(nv(&n[0]), nv(&n[1]));
                }
            } else if eq(op, b"TD") {
                if n.len() >= 2 {
                    self.gs.tl = -nv(&n[1]);
                    self.td(nv(&n[0]), nv(&n[1]));
                }
            } else if eq(op, b"Tm") {
                if n.len() >= 6 {
                    self.tm = nums6(n);
                    self.tlm = self.tm;
                }
            } else if eq(op, b"T*") {
                self.td(0.0, -self.gs.tl);
            } else if eq(op, b"Tc") {
                if !n.is_empty() {
                    self.gs.tc = nv(&n[0]);
                }
            } else if eq(op, b"Tw") {
                if !n.is_empty() {
                    self.gs.tw = nv(&n[0]);
                }
            } else if eq(op, b"Tz") {
                if !n.is_empty() {
                    self.gs.th = nv(&n[0]) / 100.0;
                }
            } else if eq(op, b"TL") {
                if !n.is_empty() {
                    self.gs.tl = nv(&n[0]);
                }
            } else if eq(op, b"Tr") {
                if !n.is_empty() {
                    self.gs.tr = num::u8_of(f64::max(0.0, f64::min(7.0, nv(&n[0]))));
                }
            } else if eq(op, b"Ts") {
                if !n.is_empty() {
                    self.gs.rise = nv(&n[0]);
                }
            } else if eq(op, b"Tj") {
                if !n.is_empty() {
                    if let Obj::Str(s) = &n[0] {
                        self.show(s);
                    }
                }
            } else if eq(op, b"'") {
                self.td(0.0, -self.gs.tl);
                if !n.is_empty() {
                    if let Obj::Str(s) = &n[0] {
                        self.show(s);
                    }
                }
            } else if eq(op, b"\"") {
                if n.len() >= 3 {
                    self.gs.tw = nv(&n[0]);
                    self.gs.tc = nv(&n[1]);
                    self.td(0.0, -self.gs.tl);
                    if let Obj::Str(s) = &n[2] {
                        self.show(s);
                    }
                }
            } else if eq(op, b"TJ") {
                if !n.is_empty() {
                    if let Obj::Arr(arr) = &n[0] {
                        for x in arr.iter() {
                            match x {
                                Obj::Str(s) => self.show(s),
                                Obj::Num(v) => {
                                    self.tm = mul([1.0, 0.0, 0.0, 1.0, -*v / 1000.0 * self.gs.fs * self.gs.th, 0.0], self.tm);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            } else if eq(op, b"rg") || eq(op, b"g") || eq(op, b"k") || eq(op, b"sc") || eq(op, b"scn") {
                let mut white = !n.is_empty();
                let mut nn: usize = 0;
                for v in n {
                    if !matches!(v, Obj::Num(_)) {
                        continue;
                    }
                    nn += 1;
                    let c = nv(v);
                    if eq(op, b"k") {
                        if c > 0.02 {
                            white = false;
                        }
                    } else if c < 0.98 {
                        white = false;
                    }
                }
                self.gs.fill_white = white && nn > 0;
            } else if eq(op, b"re") {
                if n.len() >= 4 {
                    let x = nv(&n[0]);
                    let y = nv(&n[1]);
                    let p0 = apply(self.gs.ctm, x, y);
                    let p1 = apply(self.gs.ctm, x + nv(&n[2]), y + nv(&n[3]));
                    self.touch(p0);
                    self.touch(p1);
                    // (a rectangle turned by the matrix -- a diamond bullet -- has its other corners elsewhere)
                    self.touch(apply(self.gs.ctm, x + nv(&n[2]), y));
                    self.touch(apply(self.gs.ctm, x, y + nv(&n[3])));
                    {
                        let sw = (p1[0] - p0[0]).abs();
                        let sh = (p1[1] - p0[1]).abs();
                        if sw >= 4.0 && sh >= 4.0 && sw <= 10.0 && sh <= 10.0 && (sw - sh).abs() <= 1.5 {
                            self.squares.push([p0[0].min(p1[0]), p0[1].min(p1[1]), p0[0].max(p1[0]), p0[1].max(p1[1])]);
                        }
                    }
                    self.path.push([p0[0], p0[1], p1[0], p1[1]]);
                }
            } else if eq(op, b"m") {
                if n.len() >= 2 {
                    self.cur = apply(self.gs.ctm, nv(&n[0]), nv(&n[1]));
                    self.start = self.cur;
                    self.touch(self.cur);
                }
            } else if eq(op, b"l") {
                if n.len() >= 2 {
                    let q = apply(self.gs.ctm, nv(&n[0]), nv(&n[1]));
                    self.path.push([self.cur[0], self.cur[1], q[0], q[1]]);
                    self.cur = q;
                    self.touch(q);
                }
            } else if eq(op, b"c") || eq(op, b"v") || eq(op, b"y") {
                self.curved = true;
                let mut k: usize = 0;
                while k + 1 < n.len() {
                    let q = apply(self.gs.ctm, nv(&n[k]), nv(&n[k + 1]));
                    self.touch(q);
                    self.cur = q;
                    k += 2;
                }
            } else if eq(op, b"f")
                || eq(op, b"F")
                || eq(op, b"f*")
                || eq(op, b"B")
                || eq(op, b"B*")
                || eq(op, b"b")
                || eq(op, b"b*")
            {
                self.flush_path(true, true);
            } else if eq(op, b"S") || eq(op, b"s") {
                self.flush_path(true, false);
            } else if eq(op, b"n") {
                self.flush_path(false, false);
            } else if eq(op, b"Do") {
                if !n.is_empty() {
                    if let Obj::Name(nm) = &n[0] {
                        self.do_xobject(res, nm)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn td(&mut self, tx: f64, ty: f64) {
        self.tlm = mul([1.0, 0.0, 0.0, 1.0, tx, ty], self.tlm);
        self.tm = self.tlm;
    }

    /// An XObject drawn: an image's placement recorded, a form's content run under its matrix.
    fn do_xobject(&mut self, res: Option<&Rc<Dict>>, name: &[u8]) -> Result<(), PdfError> {
        let Some(r) = res else { return Ok(()) };
        let Some(xd) = self.d.dict_of(&r.get(b"XObject").unwrap_or(Obj::Nul)) else { return Ok(()) };
        let Some(xv) = xd.get(name) else { return Ok(()) };
        let xo = self.d.resolve(&xv);
        let Obj::Stream(st) = xo else { return Ok(()) };
        let sub = self.d.get(&st.dict, b"Subtype");
        if sub.is_name(b"Image") {
            // (the unit square under the current matrix is where the image lands)
            let c0 = apply(self.gs.ctm, 0.0, 0.0);
            let c1 = apply(self.gs.ctm, 1.0, 0.0);
            let c2 = apply(self.gs.ctm, 0.0, 1.0);
            let c3 = apply(self.gs.ctm, 1.0, 1.0);
            let xmin = f64::min(f64::min(c0[0], c1[0]), f64::min(c2[0], c3[0]));
            let xmax = f64::max(f64::max(c0[0], c1[0]), f64::max(c2[0], c3[0]));
            let ymin = f64::min(f64::min(c0[1], c1[1]), f64::min(c2[1], c3[1]));
            let ymax = f64::max(f64::max(c0[1], c1[1]), f64::max(c2[1], c3[1]));
            let wv = num_of(&self.d.get(&st.dict, b"Width")).unwrap_or(0.0);
            let hv = num_of(&self.d.get(&st.dict, b"Height")).unwrap_or(0.0);
            let bv = num_of(&self.d.get(&st.dict, b"BitsPerComponent")).unwrap_or(8.0);
            if wv >= 1.0 && hv >= 1.0 {
                self.images.push(ImageRef {
                    x0: f32_of(xmin - self.page_left),
                    y0: f32_of(self.page_top - ymax),
                    x1: f32_of(xmax - self.page_left),
                    y1: f32_of(self.page_top - ymin),
                    st: st.clone(),
                    w: num::u32_of(wv),
                    h: num::u32_of(hv),
                    bpc: num::u32_of(bv),
                });
            }
            return Ok(());
        }
        if !sub.is_name(b"Form") {
            return Ok(());
        }
        let data = match self.d.decode(&st) {
            Ok(x) => x,
            Err(_) => return Ok(()),
        };
        let saved = self.gs.clone();
        let saved_tm = self.tm;
        let saved_tlm = self.tlm;
        let mt = self.d.get(&st.dict, b"Matrix");
        if let Obj::Arr(ma) = &mt {
            if ma.len() >= 6 {
                self.gs.ctm = mul(nums6(ma), self.gs.ctm);
            }
        }
        let fres = self.d.dict_of(&st.dict.get(b"Resources").unwrap_or(Obj::Nul)).or_else(|| Some(r.clone()));
        self.run(&data, fres)?;
        self.gs = saved;
        self.tm = saved_tm;
        self.tlm = saved_tlm;
        Ok(())
    }
}
