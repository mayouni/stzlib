//! The whole reading, ported from pdf.zig at stzlib 9f08c4dec, lines 6978-8065 (`read`, `readOcr`): the page tree
//! walked, each page interpreted, its fragments, tables and reading order, the fragments merged into blocks, the
//! blocks classified (headings, furniture, lists, code, captions, tables), and the final text. `readFile`,
//! `readFileOcr` are not ported (the caller reads the file) and `kindName` is model::kind_name.
//!
//! Differences from the Zig, in the group's report:
//! * the page-tree walk keeps the Zig's bounds (64 levels, 100000 pages) and also stops after MAX_TREE_VISITS
//!   nodes: a /Kids array that names its own node twice makes the Zig's walk 2^64 calls long;
//! * a Zig struct copy shares its row arrays, so an in-place change to one copy's rows (the label fill, the
//!   right-to-left reversal) shows in every copy; here a block owns its rows. No two blocks of the final order share
//!   a row in the Zig, so the result is the same.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::doc::{eq, Doc};
use super::images;
use super::interp::{self, Interp};
use super::layout;
use super::model::{Block, Font, Frag, Glyph, ImageRef, Kind, OcrLine, OcrMark, Page, PdfError, PdfResult, Rule, TableOut};
use super::num;
use super::ocr;
use super::order;
use super::script;
use super::syntax::{Dict, Obj};
use super::tables1;
use super::tables2;

/// The most page-tree nodes one walk visits (this port's bound, beside the Zig's depth 64 and 100000 pages).
pub const MAX_TREE_VISITS: usize = 1_000_000;

/// Reads a PDF held in `bytes`.
pub fn read(bytes: &[u8]) -> Result<PdfResult, PdfError> {
    read_ocr(bytes, &[], &[])
}

/// A leaf of the page tree: its dictionary, its resources (its own or inherited), its box (crop box, else media box).
struct PageLeaf {
    dict: Rc<Dict>,
    res: Option<Rc<Dict>>,
    bx: [f64; 4],
}

/// The pages, in page-tree order (the Zig's Walk.go).
fn walk(
    dd: &mut Doc,
    node: &Rc<Dict>,
    res_in: Option<Rc<Dict>>,
    box_in: [f64; 4],
    list: &mut Vec<PageLeaf>,
    depth: u32,
    visits: &mut usize,
) {
    if depth > 64 || list.len() > 100000 {
        return;
    }
    // (this port's bound: a tree whose /Kids name a node over again is walked no further than this)
    if *visits >= MAX_TREE_VISITS {
        return;
    }
    *visits += 1;
    let mut resd = res_in;
    let ro = node.get(b"Resources").unwrap_or(Obj::Nul);
    if let Some(r) = dd.dict_of(&ro) {
        resd = Some(r);
    }
    let mut bx = box_in;
    let mb = dd.get(node, b"CropBox");
    let mb2 = if matches!(mb, Obj::Arr(_)) { mb } else { dd.get(node, b"MediaBox") };
    if let Obj::Arr(arr) = &mb2 {
        if arr.len() >= 4 {
            let b0 = interp::nv(&dd.resolve(&arr[0]));
            let b1 = interp::nv(&dd.resolve(&arr[1]));
            let b2 = interp::nv(&dd.resolve(&arr[2]));
            let b3 = interp::nv(&dd.resolve(&arr[3]));
            bx = [b0, b1, b2, b3];
        }
    }
    let kids = dd.get(node, b"Kids");
    if let Obj::Arr(karr) = &kids {
        for kd in karr.iter() {
            if let Some(kdd) = dd.dict_of(kd) {
                walk(dd, &kdd, resd.clone(), bx, list, depth + 1, visits);
            }
        }
        return;
    }
    list.push(PageLeaf { dict: node.clone(), res: resd, bx });
}

/// A u32 as a usize.
fn us(n: u32) -> usize {
    usize::try_from(n).expect("pdf: a u32 fits a usize")
}

/// The index of page `page` (1-based) in the page list.
fn pidx(page: u32) -> usize {
    us(page.checked_sub(1).expect("pdf: page 0"))
}

/// The page was read through OCR (`b.page >= 1 and b.page <= ocr_read.len and ocr_read[b.page - 1]`).
fn page_by_ocr(ocr_read: &[bool], page: u32) -> bool {
    match usize::try_from(page) {
        Ok(p) => p >= 1 && p <= ocr_read.len() && ocr_read[p - 1],
        Err(_) => false,
    }
}

/// A text's last byte (as the Zig's `t[t.len - 1]`, it stops on an empty text).
fn last_byte(t: &[u8]) -> u8 {
    t[t.len() - 1]
}

fn cat2(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(a.len() + b.len());
    v.extend_from_slice(a);
    v.extend_from_slice(b);
    v
}

fn cat3(a: &[u8], b: &[u8], c: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(a.len() + b.len() + c.len());
    v.extend_from_slice(a);
    v.extend_from_slice(b);
    v.extend_from_slice(c);
    v
}

/// std.mem.trimRight(u8, t, " ").
fn trim_right_space(t: &[u8]) -> &[u8] {
    let mut e = t.len();
    while e > 0 && t[e - 1] == b' ' {
        e -= 1;
    }
    &t[..e]
}

/// A copy of block `t` with other rows (the Zig's `var tb2 = t; tb2.rows = rows;`).
fn like(t: &Block, rows: Vec<Vec<Vec<u8>>>) -> Block {
    Block {
        page: t.page,
        kind: t.kind,
        level: t.level,
        x0: t.x0,
        y0: t.y0,
        x1: t.x1,
        y1: t.y1,
        size: t.size,
        bold: t.bold,
        mono: t.mono,
        text: t.text.clone(),
        italic: t.italic,
        rows,
        lines: t.lines,
        runin: t.runin,
    }
}

/// The block being merged ends: it takes the text gathered so far.
fn flush(m: &mut Vec<Block>, c: &mut Option<Block>, t: &mut Vec<u8>) {
    if let Some(mut b) = c.take() {
        b.text = t.clone();
        m.push(b);
    }
    *c = None;
    t.clear();
}

/// Reads a PDF, and a page that has no text layer reads its OCR lines instead (O4): they enter the layout as
/// fragments, so tables, lists, headings, furniture and reading order come from the reader's own rules.
pub fn read_ocr(bytes: &[u8], ocr_lines: &[OcrLine], marks: &[OcrMark]) -> Result<PdfResult, PdfError> {
    let mut res = PdfResult::default();
    if bytes.len() < 8 || num::index_of(&bytes[..bytes.len().min(1024)], b"%PDF").is_none() {
        return Err(PdfError::NotPdf);
    }
    let mut d = Doc::new(Rc::from(bytes));
    res.version = d.version.clone();
    if d.encrypted {
        res.encrypted = true;
        return Err(PdfError::Encrypted);
    }

    // the pages, in page-tree order
    let mut pages: Vec<PageLeaf> = Vec::new();
    if let Some(cat) = d.catalog() {
        let po = cat.get(b"Pages").unwrap_or(Obj::Nul);
        if let Some(root) = d.dict_of(&po) {
            let mut visits: usize = 0;
            walk(&mut d, &root, None, [0.0, 0.0, 612.0, 792.0], &mut pages, 0, &mut visits);
        }
        if cat.get(b"StructTreeRoot").is_some() {
            d.tagged = true;
        }
    }
    res.tagged = d.tagged;
    if pages.is_empty() {
        return Err(PdfError::NoPages);
    }
    res.pages = u32::try_from(pages.len()).expect("pdf: page count");

    let mut text_bytes: Vec<u8> = Vec::new();
    let mut fonts: HashMap<usize, Rc<Font>> = HashMap::new();
    let mut page_list: Vec<Page> = Vec::new();
    for pg in pages.iter() {
        let mut glyphs: Vec<Glyph> = Vec::new();
        let mut rules: Vec<Rule> = Vec::new();
        let mut dots: Vec<Rule> = Vec::new();
        let mut fills: Vec<Rule> = Vec::new();
        let mut imgs: Vec<ImageRef> = Vec::new();
        let co = pg.dict.get(b"Contents").unwrap_or(Obj::Nul);
        let contents = d.resolve(&co);
        let mut data: Vec<u8> = Vec::new();
        match &contents {
            Obj::Stream(st) => {
                if let Ok(x) = d.decode(st) {
                    data.extend_from_slice(&x);
                }
            }
            Obj::Arr(arr) => {
                for c in arr.iter() {
                    let cr = d.resolve(c);
                    if let Obj::Stream(st) = &cr {
                        if let Ok(x) = d.decode(st) {
                            data.extend_from_slice(&x);
                            data.push(b'\n');
                        }
                    }
                }
            }
            _ => {}
        }
        {
            let mut it = Interp::new(
                &mut d,
                &mut glyphs,
                &mut rules,
                &mut dots,
                &mut fills,
                &mut imgs,
                &mut text_bytes,
                &mut fonts,
                pg.bx[3],
                pg.bx[0],
            );
            let _ = it.run(&data, pg.res.clone());
        }
        res.glyphs += glyphs.len();
        page_list.push(Page {
            glyphs,
            rules,
            dots,
            fills,
            images: imgs,
            width: num::f32_of(pg.bx[2] - pg.bx[0]),
            height: num::f32_of(pg.bx[3] - pg.bx[1]),
            panels: Vec::new(),
        });
    }
    res.images = images::collect_images(&mut d, &page_list);
    // (a scanned page read through OCR is read in printed points: its blocks' places and sizes too)
    if !ocr_lines.is_empty() {
        for pg in page_list.iter_mut() {
            if pg.glyphs.is_empty() {
                let np = ocr::ocr_printed(pg);
                *pg = np;
            }
        }
    }
    res.page_heights = page_list.iter().map(|pg| pg.height).collect();

    // fragments, tables and reading order, page by page
    let mut blocks: Vec<Block> = Vec::new();
    let mut all_frags: Vec<Frag> = Vec::new();
    // (kept as the Zig keeps it: where each page's fragments start; nothing reads it)
    let mut frag_page_start: Vec<usize> = Vec::new();
    let mut ocr_read: Vec<bool> = Vec::new(); // per page: its text was read through OCR
    for pi in 0..page_list.len() {
        let page_no = u32::try_from(pi + 1).expect("pdf: page number");
        // a scanned page (no glyph) read through OCR also takes the rules, dots and fills found in its pixels
        let mut marked: Page;
        let pg: &mut Page = if page_list[pi].glyphs.is_empty() && !marks.is_empty() {
            marked = ocr::with_ocr_marks(&page_list[pi], page_no, marks);
            &mut marked
        } else {
            &mut page_list[pi]
        };
        frag_page_start.push(all_frags.len());
        let mut frags: Vec<Frag> = Vec::new();
        layout::fragments(pg, page_no, &text_bytes, &mut frags);
        let by_ocr = frags.is_empty() && !ocr_lines.is_empty();
        if by_ocr {
            ocr::ocr_fragments(pg, page_no, ocr_lines, &mut frags);
        }
        ocr_read.push(by_ocr && !frags.is_empty());
        for f in frags.iter_mut() {
            let rtl = script::is_rtl_cp(script::first_cp(&f.text));
            for dt in pg.dots.iter() {
                let cy = (dt.y0 + dt.y1) / 2.0;
                if cy < f.y0 - 0.1 * f.size || cy > f.y1 + 0.1 * f.size {
                    continue;
                }
                let left = dt.x1 <= f.x0 + 1.0 && f.x0 - dt.x1 < 2.5 * f.size;
                let right = dt.x0 >= f.x1 - 1.0 && dt.x0 - f.x1 < 2.5 * f.size;
                if (!rtl && left) || (rtl && right) {
                    f.bullet = true;
                    break;
                }
            }
        }
        order::drop_line_numbers(&mut frags);
        for mki in 0..frags.len() {
            let mk_len = frags[mki].text.len();
            if mk_len == 0 || mk_len > 12 {
                continue;
            }
            let t2 = cat2(&frags[mki].text, b" x");
            if order::starts_list_marker(&t2) != mk_len + 1 {
                continue;
            }
            for iti in 0..frags.len() {
                if iti == mki || frags[iti].text.is_empty() {
                    continue;
                }
                let mk = &frags[mki];
                let it = &frags[iti];
                let after_ltr = it.x0 > mk.x1 && it.x0 - mk.x1 < 3.0 * mk.size && !script::is_rtl_cp(script::first_cp(&it.text));
                let after_rtl = it.x1 < mk.x0 && mk.x0 - it.x1 < 3.0 * mk.size && script::is_rtl_cp(script::first_cp(&it.text));
                // (the item's text starts with a letter or a quote, never a figure: "850.00 | 850.00" is a table row)
                let ic = script::first_cp(&it.text);
                let starts_word = !(0x30..=0x39).contains(&ic) && !script::is_arabic_digit(ic);
                if (it.base - mk.base).abs() < 0.3 * mk.size && (after_ltr || after_rtl) && starts_word {
                    // a marker set apart by a hanging indent is TEXT the producer wrote, so it stays at the head of its
                    // item (Chrome draws CSS bullets as shapes, and over golden_v1..v14 a CSS-numbered list never left
                    // its number standing apart: keeping numbers moved no earlier set and raised v14 .50 -> .73)
                    let text = cat3(&mk.text, b" ", &it.text);
                    let (mk_x0, mk_x1) = (mk.x0, mk.x1);
                    let it = &mut frags[iti];
                    it.bullet = true;
                    it.text = text;
                    if after_ltr {
                        it.x0 = mk_x0;
                    } else {
                        it.x1 = mk_x1;
                    }
                    frags[mki].text = Vec::new();
                    break;
                }
            }
        }
        let mut tables: Vec<TableOut> = Vec::new();
        tables1::find_tables(&mut frags, &mut pg.rules, &mut tables);
        tables2::grow_tables(&mut frags, &mut tables);
        tables2::find_aligned_tables(&mut frags, &mut pg.rules, &mut tables);
        tables2::grow_tables(&mut frags, &mut tables);
        {
            // (a zebra table has no rules: the edges of its shaded rows bound every row, shaded or not)
            let mut lad: Vec<Rule> = pg.rules.clone();
            // (only bands in a run: two or more of one width, each gap between them no taller than a band -- a code
            //  block's grey box, a callout or a shaded heading bar alone is no zebra)
            let bands = tables1::merge_fill_rows(&mut pg.fills);
            // (and a band holds a row's cells: text in two columns or more, none of it code)
            let mut rowlike: Vec<bool> = vec![false; bands.len()];
            let mut codeband: Vec<bool> = vec![false; bands.len()];
            for (bi, f) in bands.iter().enumerate() {
                let mut pieces: Vec<[f32; 2]> = Vec::new();
                let mut code = false;
                for g in frags.iter() {
                    let cy = (g.y0 + g.y1) / 2.0;
                    if g.text.is_empty() || cy < f.y0 || cy > f.y1 || g.x1 < f.x0 || g.x0 > f.x1 {
                        continue;
                    }
                    if g.mono {
                        code = true;
                    }
                    pieces.push([g.x0, g.x1]);
                }
                num::sort_lt(&mut pieces, |l, r| l[0] < r[0]);
                let mut n_sp: usize = 0;
                let mut end: f32 = -1e9;
                for pc in pieces.iter() {
                    if pc[0] > end + 2.0 {
                        n_sp += 1;
                    }
                    end = f32::max(end, pc[1]);
                }
                rowlike[bi] = n_sp >= 2 && !code;
                if code {
                    rowlike[bi] = false;
                }
                codeband[bi] = code;
            }
            // (a shaded section row holds one cell: it counts beside a row band of the same width close by)
            let mut nearrow: Vec<bool> = vec![false; bands.len()];
            for (bi, f) in bands.iter().enumerate() {
                nearrow[bi] = rowlike[bi];
                if rowlike[bi] || codeband[bi] {
                    continue;
                }
                for (bj, g) in bands.iter().enumerate() {
                    if bi == bj || !rowlike[bj] || (g.x0 - f.x0).abs() > 3.0 || (g.x1 - f.x1).abs() > 3.0 {
                        continue;
                    }
                    let gap: f32 = if g.y0 >= f.y1 {
                        g.y0 - f.y1
                    } else if f.y0 >= g.y1 {
                        f.y0 - g.y1
                    } else {
                        0.0
                    };
                    if gap <= 3.0 * f32::max(f.y1 - f.y0, g.y1 - g.y0) {
                        nearrow[bi] = true;
                    }
                }
            }
            for (bi, f) in bands.iter().enumerate() {
                if !nearrow[bi] {
                    continue;
                }
                let mut run = false;
                for (bj, g) in bands.iter().enumerate() {
                    if bi == bj || !nearrow[bj] || (g.x0 - f.x0).abs() > 3.0 || (g.x1 - f.x1).abs() > 3.0 {
                        continue;
                    }
                    let gap: f32 = if g.y0 >= f.y1 {
                        g.y0 - f.y1
                    } else if f.y0 >= g.y1 {
                        f.y0 - g.y1
                    } else {
                        0.0
                    };
                    // (an unshaded row between two bands may hold two lines: the gap is then nearly two bands tall)
                    if gap <= 2.6 * f32::max(f.y1 - f.y0, g.y1 - g.y0) {
                        run = true;
                    }
                }
                if !run {
                    continue;
                }
                lad.push(Rule { x0: f.x0, y0: f.y0, x1: f.x1, y1: f.y0 });
                lad.push(Rule { x0: f.x0, y0: f.y1, x1: f.x1, y1: f.y1 });
            }
            // (a lone shaded row of cells over a ladder of its own width is the ladder's header row: a scan finds no
            //  rule along the band's edge -- ink on one side only -- so the header was left above the first rule)
            for (bi, f) in bands.iter().enumerate() {
                if !rowlike[bi] {
                    continue;
                }
                // (the band's edge and the rules' ends agree within a fifth of the band's height -- a photographed
                //  band bleeds a few pixels -- and the band's edges are drawn along the rule it meets)
                let fh = f.y1 - f.y0;
                let tol = f32::max(3.0, 0.2 * fh);
                let mut meet: Option<Rule> = None;
                for r in pg.rules.iter() {
                    if r.y1 - r.y0 > 2.5 || (r.x0 - f.x0).abs() > tol || (r.x1 - f.x1).abs() > tol {
                        continue;
                    }
                    if r.y0 >= f.y1 - 1.0 && r.y0 - f.y1 <= 1.5 * fh {
                        meet = Some(*r);
                    }
                }
                let Some(m) = meet else { continue };
                lad.push(Rule { x0: m.x0, y0: f.y0, x1: m.x1, y1: f.y0 });
                lad.push(Rule { x0: m.x0, y0: f.y1, x1: m.x1, y1: f.y1 });
            }
            // (the text a dissolved table leaves outside the ladder is read again for tables of its own)
            let rel = tables1::find_ladder_tables(&mut frags, &mut lad, &mut tables);
            if !rel.is_empty() {
                // (only the released text: every other free fragment is held out of this second reading)
                let held = i32::MAX;
                for (fk, f) in frags.iter_mut().enumerate() {
                    if f.table < 0 && !rel.contains(&u32::try_from(fk).expect("pdf: fragment index")) {
                        f.table = held;
                    }
                }
                tables2::find_aligned_tables(&mut frags, &mut pg.rules, &mut tables);
                for f in frags.iter_mut() {
                    if f.table == held {
                        f.table = -1;
                    }
                }
            }
        }
        tables2::stack_tables(&mut frags, &mut tables);
        tables1::fill_label_columns(&mut tables);
        tables1::merge_wrapped_header(&mut tables);
        tables1::group_headers(&mut frags, &mut tables);
        // units: the fragments outside tables, plus one unit per table
        let mut units: Vec<Frag> = Vec::new();
        for f in frags.iter() {
            if f.table < 0 && !f.text.is_empty() {
                units.push(f.clone());
            }
        }
        for (ti, t) in tables.iter().enumerate() {
            if t.rows.is_empty() {
                continue; // merged into another table
            }
            let mut u = Frag::new(page_no, t.x0, t.x1, t.y1, t.y0, t.y1, t.size, false, false, Vec::new());
            u.table = i32::try_from(ti).expect("pdf: table index");
            units.push(u);
        }
        let mut ids: Vec<u32> = (0..units.len()).map(|k| u32::try_from(k).expect("pdf: unit index")).collect();
        let mut seq: Vec<u32> = Vec::new();
        let mut aside: Vec<u32> = Vec::new();
        order::xycut(&mut units, &mut ids, &mut seq, &mut aside, 0);
        // an aside (a sidebar in smaller type beside the main text) is read after the page's main flow
        seq.extend_from_slice(&aside);
        for &k in seq.iter() {
            let u = &units[us(k)];
            if u.table >= 0 {
                let t = &tables[usize::try_from(u.table).expect("pdf: table index")];
                let mut flat: Vec<u8> = Vec::new();
                for row in t.rows.iter() {
                    for (ci, c) in row.iter().enumerate() {
                        if ci > 0 {
                            flat.push(b' ');
                        }
                        flat.extend_from_slice(c);
                    }
                    flat.push(b' ');
                }
                let mut tb = Block::new(u.page, Kind::Table, t.x0, t.y0, t.x1, t.y1, t.size, false, false, num::trim_set(&flat, b" ").to_vec());
                tb.rows = t.rows.clone();
                blocks.push(tb);
                continue;
            }
            all_frags.push(u.clone());
        }
        // paragraphs: merge the ordered fragments of this page
    }
    let _ = &frag_page_start;

    // merge consecutive fragments into blocks (per page, already in reading order)
    let mut merged: Vec<Block> = Vec::new();
    {
        let mut cur: Option<Block> = None;
        let mut cur_text: Vec<u8> = Vec::new();
        // (the fragment before this one: the Zig's `last`, set at the end of every turn)
        let mut last_k: usize = 0;
        let mut list_x: f32 = 0.0;
        let mut list_rtl = false;
        for (fk, f) in all_frags.iter().enumerate() {
            let mk = order::starts_list_marker(&f.text);
            let item = mk > 0 || f.bullet;
            let mut join = false;
            let mut mixed_bold = false;
            if let Some(b) = &cur {
                let last = &all_frags[last_k];
                let mut same_style = (f.size - b.size).abs() <= 0.15 * b.size && f.bold == b.bold && f.mono == b.mono && f.italic == b.italic;
                // (a short line set larger than the one under it is a heading over it, however little larger: 13 pt over 11.5;
                //  on a page read through OCR, whose sizes hold some 5% either way, 12.5 over 11.5 measured 1.056)
                let ocr_pg = page_by_ocr(&ocr_read, b.page);
                // (on a page read through OCR a line that goes on in lower case continues the one above it, however much
                //  smaller it reads: a detector's box loses the capitals' height, and golden_v33/u06's 20-pt title's
                //  second line, "по настройке", read 15)
                let goes_on = ocr_pg
                    && tables2::starts_lower(&f.text)
                    && f.bold == b.bold
                    && (f.size - b.size).abs() <= 0.35 * b.size
                    && !cur_text.is_empty()
                    && !b".;!?".contains(&cur_text[cur_text.len() - 1]);
                if goes_on {
                    same_style = true;
                }
                // (on a page read through OCR a paragraph's line with a few words set bold reads bold or not as its share
                //  of them goes: two full lines of one size, about as wide as each other and each longer than a heading,
                //  are one paragraph whatever their strokes say -- a scanned letter's first line, two names in it set bold,
                //  read 1.5 times the page's median stroke)
                let fw = f.x1 - f.x0;
                let lw = last.x1 - last.x0;
                mixed_bold = ocr_pg
                    && f.bold != b.bold
                    && f.mono == b.mono
                    && f.italic == b.italic
                    && (f.size - b.size).abs() <= 0.15 * b.size
                    && tables1::word_count(&f.text) > 6
                    && tables1::word_count(&last.text) > 6
                    && f32::min(fw, lw) >= 0.85 * f32::max(fw, lw);
                if mixed_bold {
                    same_style = true;
                }
                let over: f32 = if ocr_pg { 1.04 } else { 1.08 };
                if !goes_on
                    && same_style
                    && b.lines == 1
                    && b.kind == Kind::Paragraph
                    && b.size > over * f.size
                    && tables1::word_count(&cur_text) <= 6
                    && !cur_text.is_empty()
                    && !b".,;:".contains(&cur_text[cur_text.len() - 1])
                {
                    same_style = false;
                }
                let maxgap: f32 = if b.mono && f.mono { 3.5 * f.size } else { 0.9 * f.size };
                let below = f.page == b.page && f.y0 >= last.y0 + 0.3 * f.size && f.y0 - last.y1 <= maxgap;
                // (an indented line of code under a short one -- "{" -- does not overlap it and still continues it)
                let overlap = (f.x0 < b.x1 + 1.0 && f.x1 > b.x0 - 1.0) || (b.mono && f.mono && f.x0 >= b.x0 - 0.5 * f.size);
                if same_style && below && overlap && !item {
                    if b.kind == Kind::ListItem {
                        join = if list_rtl { f.x1 <= list_x + 0.5 * f.size } else { f.x0 >= list_x - 0.5 * f.size };
                        // (a line wrapped flush with the marker -- an item set "inside" -- when the item has not ended
                        //  and the line goes on in lower case)
                        if !join
                            && !list_rtl
                            && f.x0 >= b.x0 - 1.5 * f.size
                            && f.x0 <= b.x0 + 1.0 * f.size
                            && tables2::starts_lower(&f.text)
                            && !cur_text.is_empty()
                            && !b".;:!?".contains(&cur_text[cur_text.len() - 1])
                        {
                            join = true;
                        }
                    } else {
                        join = true;
                    }
                }
            }
            if join {
                let last = &all_frags[last_k];
                let b = cur.as_mut().expect("pdf: a block to join");
                // (a paragraph with some words bold is not a bold paragraph)
                if mixed_bold {
                    b.bold = false;
                }
                if b.mono {
                    cur_text.push(b'\n');
                    // a blank line of code leaves a gap of whole lines
                    let blank = num::usize_of(f64::from(f32::max(0.0, ((f.y0 - last.y1) / (1.15 * f.size)).round())));
                    cur_text.extend(std::iter::repeat(b'\n').take(blank.min(4)));
                    let indent = num::usize_of(f64::from(f32::max(0.0, ((f.x0 - b.x0) / (0.6 * f.size)).round())));
                    cur_text.extend(std::iter::repeat(b' ').take(indent.min(40)));
                } else if order::compound_break(&cur_text) && !f.text.is_empty() && f.text[0].is_ascii_lowercase() {
                    while !cur_text.is_empty() && cur_text[cur_text.len() - 1] == b' ' {
                        cur_text.pop();
                    }
                } else if order::dehyphen(&cur_text) > 0 && !f.text.is_empty() && f.text[0].is_ascii_lowercase() {
                    let keep = cur_text.len().checked_sub(order::dehyphen(&cur_text)).expect("pdf: dehyphen cut");
                    cur_text.truncate(keep);
                } else if script::is_no_space_cp(script::last_cp(&cur_text)) && script::is_no_space_cp(script::first_cp(&f.text)) {
                    // (Japanese, Chinese, Thai: a line wrapped inside a sentence joins with no space)
                } else {
                    cur_text.push(b' ');
                }
                cur_text.extend_from_slice(&f.text);
                b.lines += 1;
                b.x0 = f32::min(b.x0, f.x0);
                b.x1 = f32::max(b.x1, f.x1);
                b.y1 = f32::max(b.y1, f.y1);
            } else {
                flush(&mut merged, &mut cur, &mut cur_text);
                let mut kind = Kind::Paragraph;
                if item {
                    kind = Kind::ListItem;
                    // a typed marker: the next line of the item is indented past it; a drawn bullet: the item's text
                    // starts where its next line does
                    list_rtl = script::is_rtl_cp(script::first_cp(&f.text[mk..]));
                    list_x = if list_rtl {
                        if mk > 0 {
                            f.x1 - 1.0 * f.size
                        } else {
                            f.x1 - 0.4 * f.size
                        }
                    } else if mk > 0 {
                        f.x0 + 1.0 * f.size
                    } else {
                        f.x0 + 0.4 * f.size // (0.4: a line starting exactly where the item does)
                    };
                } else if f.mono {
                    kind = Kind::Code;
                }
                let mut nb = Block::new(f.page, kind, f.x0, f.y0, f.x1, f.y1, f.size, f.bold, f.mono, Vec::new());
                nb.italic = f.italic;
                cur = Some(nb);
                let lb = f.lead_bold;
                let lead: &[u8] = if lb > 0 && lb < f.text.len() { layout::trim_space(&f.text[0..lb]) } else { &[] };
                if kind == Kind::Paragraph && !lead.is_empty() && lead.len() <= 60 && tables1::word_count(lead) <= 8 {
                    // the bold lead-in is a heading block of its own; the rest of the line opens the paragraph
                    let mut rb = Block::new(f.page, Kind::Paragraph, f.x0, f.y0, f.x1, f.y1, f.size, true, false, lead.to_vec());
                    rb.runin = true;
                    merged.push(rb);
                    cur_text.extend_from_slice(layout::trim_space(&f.text[lb..]));
                } else {
                    cur_text.extend_from_slice(&f.text);
                }
            }
            last_k = fk;
        }
        flush(&mut merged, &mut cur, &mut cur_text);
    }

    // classify: headings by size (and bold short lines), furniture by repetition in the page margins
    let mut body: f32 = 0.0;
    {
        let mut hist: HashMap<u32, usize> = HashMap::new();
        let mut best: usize = 0;
        for b in merged.iter() {
            let key: u32 = num::u32_of(f64::from((b.size * 2.0).round()));
            let e = hist.entry(key).or_insert(0);
            *e += b.text.len();
            if *e > best {
                best = *e;
                body = num::f32_of_u32(key) / 2.0;
            }
        }
    }
    let mut marg: HashMap<Vec<u8>, HashSet<u32>> = HashMap::new();
    for b in merged.iter() {
        let h = page_list[pidx(b.page)].height;
        if !(b.y1 < 0.12 * h || b.y0 > 0.88 * h) {
            continue;
        }
        let key = order::norm_furniture(&b.text);
        marg.entry(key).or_default().insert(b.page);
    }
    let mut hsizes: Vec<f32> = Vec::new();
    for bi in 0..merged.len() {
        let h = page_list[pidx(merged[bi].page)].height;
        let top = merged[bi].y1 < 0.12 * h;
        let bottom = merged[bi].y0 > 0.88 * h;
        if top || bottom {
            let b = &merged[bi];
            let key = order::norm_furniture(&b.text);
            let pagesn = marg.get(&key).map_or(0, |m| m.len());
            // (a page number is never set larger than the body: "AquaSense 300" at the top of a page is a title)
            // (a title repeated as a small running header: the same words at a much smaller size elsewhere make the
            //  large one the title, not furniture)
            let mut title_copy = false;
            if pagesn >= 2 && b.bold && b.size >= 1.8 * body {
                for o in merged.iter() {
                    if o.size < 0.75 * b.size && o.page != b.page && eq(&order::norm_furniture(&o.text), &key) {
                        title_copy = true;
                    }
                }
                // (centred on the page: a masthead or a letterhead stands at a side)
                if title_copy {
                    let pw = page_list[pidx(b.page)].width;
                    if ((b.x0 + b.x1) / 2.0 - pw / 2.0).abs() > 0.06 * pw {
                        title_copy = false;
                    }
                }
            }
            if (pagesn >= 2 && !title_copy) || (order::is_page_number(&b.text) && (body <= 0.0 || b.size <= 1.05 * body)) {
                merged[bi].kind = if top { Kind::PageHeader } else { Kind::PageFooter };
                continue;
            }
            let b = &merged[bi];
            if b.kind == Kind::Paragraph
                && body > 0.0
                && ((b.lines == 1 && b.size <= 0.92 * body && tables1::word_count(&b.text) <= 12)
                    || (b.lines <= 3 && b.size <= 0.85 * body)
                    || (b.lines <= 3 && b.size <= 0.92 * body && tables1::word_count(&b.text) <= 6 * us(b.lines)))
            {
                merged[bi].kind = if top { Kind::PageHeader } else { Kind::PageFooter };
                continue;
            }
            // (one small line at the very foot of the page is its footer however long: "Forum 2026 · Centre · Programme
            //  subject to change")
            let b = &merged[bi];
            if bottom
                && b.kind == Kind::Paragraph
                && body > 0.0
                && b.lines == 1
                && b.size <= 0.92 * body
                && b.y0 > 0.92 * h
                && !b.text.is_empty()
                && last_byte(&b.text) != b'.'
            {
                merged[bi].kind = Kind::PageFooter;
                continue;
            }
        }
        let b = &merged[bi];
        let list_head = b.kind == Kind::ListItem
            && order::starts_list_marker(&b.text) > 0
            && body > 0.0
            && b.lines == 1
            && b.text.len() <= 120
            && (b.size >= 1.08 * body
                || (b.bold && last_byte(&b.text) != b'.')
                // (an italic numbered line, like an italic paragraph line, is a heading: "2.1 Decision ...")
                || (b.italic && b.text.len() <= 80 && last_byte(&b.text) != b'.' && b.size >= 0.95 * body)
                // (on a page read through OCR, where bold is not always seen -- golden_v33/u06's photo lost it on "2.1
                //  Комплектность" -- a short line under a number of two levels or more, ending in no sign, is a section's
                //  title: a list numbers its items "2)" or "2.", a document its sections "2.1")
                || (page_by_ocr(&ocr_read, b.page)
                    && ocr::section_number(&b.text)
                    && tables1::word_count(&b.text) <= 6
                    && !b".,;:".contains(&last_byte(&b.text))));
        if list_head {
            merged[bi].kind = Kind::Heading;
            hsizes.push(merged[bi].size);
            continue;
        }
        if merged[bi].kind == Kind::Code && order::is_mono_prose(&merged[bi].text) {
            merged[bi].kind = Kind::Paragraph;
        }
        let b = &merged[bi];
        // one line of monospaced type, larger than the body or bold, is a heading set in a typewriter face
        if b.kind == Kind::Code && b.lines == 1 && body > 0.0 && b.text.len() <= 80 && (b.size >= 1.15 * body || b.bold) {
            merged[bi].kind = Kind::Heading;
            hsizes.push(merged[bi].size);
            continue;
        }
        let b = &merged[bi];
        if b.kind == Kind::Paragraph && b.runin {
            merged[bi].kind = Kind::Heading;
            hsizes.push(merged[bi].size);
            continue;
        }
        let b = &merged[bi];
        if b.kind != Kind::Paragraph {
            continue;
        }
        let short = b.text.len() <= 160;
        let ends = !b.text.is_empty() && (last_byte(&b.text) == b'.' || last_byte(&b.text) == b':' || last_byte(&b.text) == b',');
        let plain_head =
            b.lines == 1 && !ends && body > 0.0 && b.size >= 1.1 * body && tables1::word_count(&b.text) <= 6 && b.y1 > 0.0;
        // a size read from a scan's box holds about 3% either way, so a ratio of two of them about 5%: a bold line of
        // the body's size (a 10-pt sub-heading over 10.5-pt text, 0.952) reads anywhere from 0.90 to 1.0 of it
        let bold_floor: f32 = if page_by_ocr(&ocr_read, b.page) { 0.90 } else { 0.95 };
        let head = if body > 0.0 && (b.size >= 1.15 * body || plain_head) && short {
            true
        } else if b.bold
            && short
            && !ends
            && (b.size >= bold_floor * body
                || (script::first_cp(&b.text) >= 0x0600 && script::first_cp(&b.text) <= 0x06FF && b.size >= 0.85 * body))
            && b.lines == 1
        {
            // (an Arabic heading's face may look larger at a smaller size than the body's: 14 pt bold over 16 pt)
            true
        } else if b.bold && short && !ends && body > 0.0 && b.size >= 1.08 * body && b.lines == 2 && b.text.len() <= 90 {
            // (a title of two lines, set bold and larger than the body: "АКТ № 47 сдачи-приёмки выполненных работ")
            true
        } else {
            b.italic && short && !ends && b.size >= 0.95 * body && b.lines == 1 && b.text.len() <= 80 && !order::starts_quote(&b.text)
        };
        if head {
            merged[bi].kind = Kind::Heading;
            hsizes.push(merged[bi].size);
        }
    }
    // a heading is never a label ending in a colon or a full stop ("Note:", "Decision:"), nor a figure with no
    // letter (a price, a total): measured over golden_v1..v11, 78 such headings were false and one true. A run-in
    // lead so refused goes back into the paragraph it opens.
    {
        let mut k: usize = 0;
        while k < merged.len() {
            if merged[k].kind != Kind::Heading || merged[k].text.is_empty() {
                k += 1;
                continue;
            }
            let b = merged[k].clone();
            let last = last_byte(&b.text);
            let label = last == b':' || last == b'.' || b.text.ends_with("\u{FF1A}".as_bytes());
            // a heading that shares its baseline with two or more other short blocks is a cell of a row
            let mut mates: usize = 0;
            if b.lines == 1 {
                for (q, o) in merged.iter().enumerate() {
                    if q == k || o.page != b.page || o.lines != 1 || tables1::word_count(&o.text) > 4 {
                        continue;
                    }
                    if (o.y1 - b.y1).abs() <= 0.3 * b.size && (o.x1 <= b.x0 || o.x0 >= b.x1) {
                        mates += 1;
                    }
                }
            }
            // (column headings of a poster share a baseline too, but prose follows each of them)
            let prose_next = k + 1 < merged.len() && merged[k + 1].kind == Kind::Paragraph && merged[k + 1].lines >= 2;
            if !label && script::has_letter(&b.text) && (mates < 2 || prose_next) {
                k += 1;
                continue;
            }
            merged[k].kind = Kind::Paragraph;
            merged[k].level = 0;
            if b.runin && k + 1 < merged.len() && merged[k + 1].kind == Kind::Paragraph && merged[k + 1].page == b.page {
                let nt = cat3(&b.text, b" ", &merged[k + 1].text);
                let nx = &mut merged[k + 1];
                nx.text = nt;
                nx.x0 = f32::min(nx.x0, b.x0);
                nx.y0 = f32::min(nx.y0, b.y0);
                merged.remove(k);
                continue;
            }
            k += 1;
        }
    }
    // the lowest line of a page, when one of its blocks is a page number, is the page's footer wherever it sits
    // (a footer set inside the page box, above the bottom band: "Σελίδα 1 από 1" beside a legal line)
    {
        let npages = u32::try_from(page_list.len()).expect("pdf: page count");
        for pgi in 1..=npages {
            let mut low: f32 = -1e9;
            for b in merged.iter() {
                if b.page == pgi && b.y1 > low {
                    low = b.y1;
                }
            }
            if low < -1e8 {
                continue;
            }
            let mut has_num = false;
            for b in merged.iter() {
                if b.page == pgi && b.lines == 1 && (b.y1 - low).abs() <= 0.3 * b.size && order::is_page_number(&b.text) {
                    has_num = true;
                }
            }
            if !has_num {
                continue;
            }
            for b in merged.iter_mut() {
                if b.page == pgi && b.lines <= 2 && (b.y1 - low).abs() <= 0.3 * b.size && b.kind == Kind::Paragraph {
                    b.kind = Kind::PageFooter;
                }
            }
        }
    }
    // a letterhead: on the first page, the blocks of the top band that end above the title (the largest heading
    // near the top) are furniture, not the document's own text
    {
        let mut title: Option<usize> = None;
        for (k, b) in merged.iter().enumerate() {
            if b.page != 1 || b.kind != Kind::Heading {
                continue;
            }
            let h = page_list[0].height;
            if b.y0 > 0.3 * h {
                continue;
            }
            if title.map_or(true, |t| b.size > merged[t].size) {
                title = Some(k);
            }
        }
        // (an organisation's name set larger than the title, at the very top, over short lines of figures -- an
        //  address, a telephone, a registration -- is a letterhead: the next heading down is the title)
        let mut letter: Option<usize> = None;
        if let Some(ti) = title {
            let h = page_list[0].height;
            let top_y1 = merged[ti].y1;
            let top_size = merged[ti].size;
            if top_y1 < 0.12 * h {
                let mut below: Option<usize> = None;
                for (k, b) in merged.iter().enumerate() {
                    if b.page != 1 || b.kind != Kind::Heading || b.y0 <= top_y1 || b.y0 > 0.3 * h || b.size < 0.75 * top_size {
                        continue;
                    }
                    if below.map_or(true, |bl| b.y0 < merged[bl].y0) {
                        below = Some(k);
                    }
                }
                if let Some(bk) = below {
                    let mut figures = false;
                    for b in merged.iter() {
                        if b.page != 1 || b.kind != Kind::Paragraph || b.y0 < top_y1 || b.y1 > merged[bk].y0 {
                            continue;
                        }
                        let mut run: usize = 0;
                        let mut best: usize = 0;
                        let Some(dit) = num::cps(&b.text) else { continue };
                        for c in dit {
                            if (0x30..=0x39).contains(&c) || script::is_script_digit(c) {
                                run += 1;
                            } else {
                                run = 0;
                            }
                            best = best.max(run);
                        }
                        // (a postcode, a telephone or a registration number -- five digits running -- never a date)
                        // (or an e-mail or web address: a telephone is often written in groups, "0510-2440 718")
                        let contact = b.text.contains(&b'@') || num::index_of(&b.text, b"www.").is_some();
                        if b.lines <= 3 && (best >= 5 || contact) && b.y1 < 0.18 * h {
                            figures = true;
                        }
                    }
                    if figures {
                        letter = Some(ti);
                        title = Some(bk);
                    }
                }
            }
        }
        if let Some(ti) = title {
            let (t_x0, t_y0, t_x1, t_y1, t_size) = (merged[ti].x0, merged[ti].y0, merged[ti].x1, merged[ti].y1, merged[ti].size);
            let h = page_list[0].height;
            // (the letterhead's size, which nothing in this pass changes)
            let letter_size: f32 = match letter {
                Some(l) => merged[l].size,
                None => 0.0,
            };
            for (k, b) in merged.iter_mut().enumerate() {
                if k == ti || b.page != 1 {
                    continue;
                }
                if letter == Some(k) {
                    b.kind = Kind::PageHeader;
                    continue;
                }
                // (above the title, or beside it in the top band: a company's block left, the title right)
                // (the company's address under its name, beside the title's subtitle, is beside it too)
                let reach: f32 = if b.kind == Kind::Paragraph { 2.0 * t_size } else { 0.0 };
                let beside = (b.x1 < t_x0 || b.x0 > t_x1) && b.y0 < t_y1 + reach && b.size < t_size;
                if !((b.y1 < t_y0 || beside) && b.y1 < 0.18 * h && b.size <= f32::max(t_size, letter_size)) {
                    continue;
                }
                // a letterhead holds a logo name (in capitals) and short lines (an address), never a sentence
                // (or a short bold name smaller than the title: "Sahel Learning Partnership" in a browser's bold)
                //  -- above the title only: a sidebar's heading beside it is a heading)
                let logo = b.kind == Kind::Heading
                    && (!order::has_lower(&b.text)
                        || (b.y1 < t_y0 && b.size < 0.9 * t_size && tables1::word_count(&b.text) <= 6 && b.lines <= 2));
                // (address lines read together as one block: up to eight words a line, and no sentence's full stop)
                let ends_stop = !b.text.is_empty() && last_byte(&b.text) == b'.';
                let short_line = b.kind == Kind::Paragraph
                    && ((b.lines <= 3 && tables1::word_count(&b.text) <= 12)
                        || (b.lines <= 4 && tables1::word_count(&b.text) <= 8 * us(b.lines) && !ends_stop)
                        || (b.lines == 1
                            && !ends_stop
                            && b.size < t_size
                            && (b.text.contains(&b'@') || num::index_of(&b.text, b"www.").is_some())));
                if logo || short_line {
                    b.kind = Kind::PageHeader;
                }
            }
        }
    }
    // heading levels: distinct sizes, largest first
    num::sort_lt(&mut hsizes, |a, b| a > b);
    let mut levels: Vec<f32> = Vec::new();
    for &s in hsizes.iter() {
        if levels.is_empty() || levels[levels.len() - 1] - s > 0.06 * s {
            levels.push(s);
        }
    }
    for b in merged.iter_mut() {
        if b.kind != Kind::Heading {
            continue;
        }
        let mut lv: u32 = 1;
        for (k, &s) in levels.iter().enumerate() {
            if (s - b.size).abs() <= 0.06 * s {
                lv = u32::try_from(k + 1).expect("pdf: heading level");
                break;
            }
        }
        b.level = lv;
    }
    // an italic heading that shares its size with a bold one sits one level below it
    for bi in 0..merged.len() {
        let b = &merged[bi];
        if b.kind != Kind::Heading || !b.italic || b.bold {
            continue;
        }
        let mut nl: Option<u32> = None;
        for o in merged.iter() {
            if o.kind == Kind::Heading && o.bold && (o.size - b.size).abs() <= 0.06 * b.size {
                nl = Some(o.level + 1);
                break;
            }
        }
        if let Some(l) = nl {
            merged[bi].level = l;
        }
    }
    // list levels: indentation within a run of list items
    {
        let mut k: usize = 0;
        while k < merged.len() {
            if merged[k].kind != Kind::ListItem {
                k += 1;
                continue;
            }
            let mut e = k;
            let mut minx: f32 = 1e9;
            while e < merged.len() && merged[e].kind == Kind::ListItem && merged[e].page == merged[k].page {
                minx = f32::min(minx, merged[e].x0);
                e += 1;
            }
            let _ = minx; // (computed, as the Zig computes it; nothing reads it)
            // a right-to-left list is indented from the right: its edge is the right one
            let mut nrtl: usize = 0;
            for b in merged[k..e].iter() {
                if script::is_rtl_cp(script::first_cp(&b.text[order::starts_list_marker(&b.text)..])) {
                    nrtl += 1;
                }
            }
            let mut rtl = 2 * nrtl > e - k;
            // (but a right-to-left list set flush LEFT -- MuPDF does not align it -- has its edge on the left: the edge the
            //  items agree on is the one that counts)
            if rtl {
                let mut xl: Vec<f32> = Vec::new();
                let mut xr: Vec<f32> = Vec::new();
                for b in merged[k..e].iter() {
                    xl.push(b.x0);
                    xr.push(-b.x1);
                }
                let sl = tables1::cluster_vals(&mut xl, 4.0);
                let sr = tables1::cluster_vals(&mut xr, 4.0);
                if sl.len() < sr.len() {
                    rtl = false;
                }
            }
            let mut xs: Vec<f32> = Vec::new();
            for b in merged[k..e].iter() {
                xs.push(if rtl { -b.x1 } else { b.x0 });
            }
            let steps = tables1::cluster_vals(&mut xs, 4.0);
            for b in merged[k..e].iter_mut() {
                let mut lv: u32 = 0;
                let edge = if rtl { -b.x1 } else { b.x0 };
                for (si, &sx) in steps.iter().enumerate() {
                    if (sx - edge).abs() <= 4.0 {
                        lv = u32::try_from(si).expect("pdf: list level");
                    }
                }
                b.level = lv;
            }
            k = e.max(k + 1);
        }
    }

    // tables and text blocks share one order: by page, then by the merged position
    let mut fin: Vec<Block> = Vec::new();
    for pi in 0..page_list.len() {
        let pno = u32::try_from(pi + 1).expect("pdf: page number");
        // place the page's tables among its blocks by vertical position
        let mut page_blocks: Vec<Block> = Vec::new();
        for b in merged.iter() {
            if b.page == pno {
                page_blocks.push(b.clone());
            }
        }
        for t in blocks.iter() {
            if t.page != pno {
                continue;
            }
            let mut at: usize = page_blocks.len();
            for (k, b) in page_blocks.iter().enumerate() {
                if b.y0 > t.y0 && b.x1 > t.x0 && b.x0 < t.x1 {
                    at = k;
                    break;
                }
            }
            page_blocks.insert(at, t.clone());
        }
        fin.extend(page_blocks);
    }
    // a paragraph that ends with a broken word continues in the next paragraph (the next column or page)
    {
        let mut k: usize = 0;
        while k + 1 < fin.len() {
            let b1 = &fin[k];
            let b2 = &fin[k + 1];
            let cut = order::dehyphen(&b1.text);
            let new_column = b2.page == b1.page + 1 || (b2.page == b1.page && b2.y0 < b1.y0);
            let runs_on = !b1.text.is_empty() && !b".!?:;".contains(&last_byte(&b1.text)) && cut == 0 && !order::compound_break(&b1.text);
            let b2_lower = !b2.text.is_empty() && b2.text[0].is_ascii_lowercase();
            let both = b1.kind == Kind::Paragraph && b2.kind == Kind::Paragraph;
            let joined: Option<Vec<u8>> = if both && runs_on && new_column && b2_lower {
                Some(cat3(&b1.text, b" ", &b2.text))
            } else if both && order::compound_break(&b1.text) && b2_lower && b2.page <= b1.page + 1 {
                Some(cat2(trim_right_space(&b1.text), &b2.text))
            } else if both && cut > 0 && b2_lower && b2.page <= b1.page + 1 {
                Some(cat2(&b1.text[0..b1.text.len() - cut], &b2.text))
            } else {
                None
            };
            if let Some(t) = joined {
                let l2 = fin[k + 1].lines;
                fin[k].text = t;
                fin[k].lines += l2;
                fin.remove(k + 1);
                continue;
            }
            k += 1;
        }
    }
    // a table that ends a page and one that starts the next, with as many columns, are one table
    {
        let mut k: usize = 0;
        // the page a table joined so far ENDS on (a table over three pages joins its third part to its second)
        let mut tail_k: usize = usize::MAX;
        let mut tail_page: u32 = 0;
        while k + 1 < fin.len() {
            if tail_k != k {
                tail_k = k;
                tail_page = fin[k].page;
            }
            let mut j2 = k + 1;
            while j2 < fin.len() && (fin[j2].kind == Kind::PageHeader || fin[j2].kind == Kind::PageFooter) {
                j2 += 1;
            }
            if j2 >= fin.len() {
                break;
            }
            let t1 = &fin[k];
            let t2 = &fin[j2];
            if t1.kind == Kind::Table
                && t2.kind == Kind::Table
                && t2.page == tail_page + 1
                && !t1.rows.is_empty()
                && !t2.rows.is_empty()
                && t1.rows[0].len() == t2.rows[0].len()
            {
                // (the header repeated at the top of the next page is dropped -- all of its rows, for a header of
                //  two or three)
                let mut from: usize = 0;
                while from < 3 && from < t1.rows.len() && from + 1 < t2.rows.len() && t1.rows[from].len() == t2.rows[from].len() {
                    let mut same = true;
                    for (c1, c2) in t1.rows[from].iter().zip(t2.rows[from].iter()) {
                        if !eq(c1, c2) {
                            same = false;
                        }
                    }
                    if !same {
                        break;
                    }
                    from += 1;
                }
                let mut rows: Vec<Vec<Vec<u8>>> = Vec::with_capacity(t1.rows.len() + t2.rows.len() - from);
                rows.extend_from_slice(&t1.rows);
                rows.extend_from_slice(&t2.rows[from..]);
                let text = cat3(&t1.text, b" ", &t2.text);
                let t2_page = t2.page;
                fin[k].rows = rows;
                fin[k].text = text;
                tail_page = t2_page;
                fin.remove(j2);
                continue;
            }
            k += 1;
        }
    }
    // a caption: a short block right above a table, or one right below it that names itself
    for k in 0..fin.len() {
        if fin[k].kind != Kind::Table {
            continue;
        }
        let (t_page, t_size, t_x0, t_x1, t_y0, t_y1) = (fin[k].page, fin[k].size, fin[k].x0, fin[k].x1, fin[k].y0, fin[k].y1);
        if k > 0 {
            let c = &fin[k - 1];
            // (a HEADING above a table is its caption only when it names itself with a number -- "Table 2",
            //  "Tableau 1"; 65 of the 84 captions in golden_v1..v16 hold a digit, and a bold section title does not)
            // (in any script's digits: "جدول ١")
            let numbered = c.text.iter().any(|ch| ch.is_ascii_digit())
                || match num::cps(&c.text) {
                    Some(mut it) => it.any(script::is_script_digit),
                    None => false,
                };
            if c.page == t_page
                && (c.kind == Kind::Paragraph || (c.kind == Kind::Heading && c.size <= 1.05 * t_size && numbered))
                && c.lines <= 2
                && t_y0 - c.y1 <= 2.0 * c.size
                && c.x1 > t_x0
                && c.x0 < t_x1
            {
                // (a heading in larger type than the table is a section heading, not the table's caption)
                let c = &mut fin[k - 1];
                c.kind = Kind::Caption;
                c.level = 0;
            }
        }
        if k + 1 < fin.len() {
            let c = &fin[k + 1];
            let names = c.text.starts_with(b"Table") || c.text.starts_with(b"Figure") || c.text.starts_with(b"Source");
            if c.page == t_page && c.kind == Kind::Paragraph && names && c.lines <= 2 && c.y0 - t_y1 <= 2.0 * c.size {
                fin[k + 1].kind = Kind::Caption;
            }
        }
    }
    for b in fin.iter_mut() {
        if b.kind != Kind::Table {
            continue;
        }
        // blank rows ABOVE the first row with text are a band (a double border, a header's background), not rows;
        // a blank row further down is kept: a form's empty row is part of the table
        let mut first: usize = 0;
        while first < b.rows.len() {
            let any = b.rows[first].iter().any(|c| !c.is_empty());
            if any {
                break;
            }
            first += 1;
        }
        if first < b.rows.len() {
            let rest = b.rows.split_off(first);
            b.rows = rest;
        }
    }
    for b in fin.iter_mut() {
        if b.kind != Kind::Table {
            continue;
        }
        for row in b.rows.iter_mut() {
            let n = row.len();
            if n < 3 || row[n - 1].is_empty() {
                continue;
            }
            let mut lab: Option<usize> = None;
            let mut others: usize = 0;
            for (j, c) in row[0..n - 1].iter().enumerate() {
                if !c.is_empty() {
                    others += 1;
                    if lab.is_none() {
                        lab = Some(j);
                    }
                }
            }
            if others != 1 {
                continue;
            }
            let l = lab.expect("pdf: the one label");
            if l == 0 {
                continue;
            }
            let v = row[l].clone();
            for cell in row[0..n - 1].iter_mut() {
                *cell = v.clone();
            }
        }
    }
    // two tables side by side read as one: its columns fall into a left and a right group that NO row fills both of
    // (each row belongs to one table or the other) -- one table per group, left then right; and a row repeating the
    // header row exactly starts a table of its own (two tables stacked, the second with its own header)
    {
        let mut k: usize = 0;
        while k < fin.len() {
            let replaced: Option<Vec<Block>> = 'one: {
                let t = &fin[k];
                if t.kind != Kind::Table || t.rows.len() < 4 {
                    break 'one None;
                }
                let n = t.rows[0].len();
                let mut split: Option<usize> = None;
                // (a header row that is the same header twice -- "Place Name Club Mark Place Name Club Mark" -- is two
                //  tables side by side even when every row fills both halves)
                if n >= 4 && n % 2 == 0 {
                    let hk = n / 2;
                    let mut twice = true;
                    for j in 0..hk {
                        if t.rows[0][j].is_empty() || !eq(&t.rows[0][j], &t.rows[0][j + hk]) {
                            twice = false;
                        }
                    }
                    if twice {
                        split = Some(hk);
                    }
                }
                if split.is_none() && n >= 4 {
                    let mut m: usize = 2;
                    while m + 2 <= n {
                        let mut both = false;
                        let mut nl: usize = 0;
                        let mut nr: usize = 0;
                        for row in t.rows.iter() {
                            if script::is_section_row(row) {
                                continue;
                            }
                            let l = row[0..m].iter().any(|c| !c.is_empty());
                            let r = row[m..].iter().any(|c| !c.is_empty());
                            if l && r {
                                both = true;
                            }
                            if l && !r {
                                nl += 1;
                            }
                            if r && !l {
                                nr += 1;
                            }
                        }
                        if !both && nl >= 2 && nr >= 2 {
                            split = Some(m);
                            break;
                        }
                        m += 1;
                    }
                }
                let mut parts: Vec<Block> = Vec::new();
                if let Some(m) = split {
                    let halves: [[usize; 2]; 2] = [[0, m], [m, n]];
                    for hv in halves.iter() {
                        let mut rows: Vec<Vec<Vec<u8>>> = Vec::new();
                        for (ri, row) in t.rows.iter().enumerate() {
                            if script::is_section_row(row) {
                                // (with the half of the next row that is not a section row)
                                let mut nx = ri + 1;
                                while nx < t.rows.len() && script::is_section_row(&t.rows[nx]) {
                                    nx += 1;
                                }
                                if nx < t.rows.len() {
                                    let mine = t.rows[nx][hv[0]..hv[1]].iter().any(|c| !c.is_empty());
                                    if mine {
                                        rows.push(row[hv[0]..hv[1]].to_vec());
                                    }
                                }
                                continue;
                            }
                            let any = row[hv[0]..hv[1]].iter().any(|c| !c.is_empty());
                            if any {
                                rows.push(row[hv[0]..hv[1]].to_vec());
                            }
                        }
                        let mut tb2 = like(t, rows);
                        let w = (t.x1 - t.x0) / num::f32_of_usize(n);
                        tb2.x0 = t.x0 + w * num::f32_of_usize(hv[0]);
                        tb2.x1 = t.x0 + w * num::f32_of_usize(hv[1]);
                        parts.push(tb2);
                    }
                } else {
                    parts.push(t.clone());
                }
                // a row repeating the header row starts a new table
                let mut out_parts: Vec<Block> = Vec::new();
                for pt in parts.iter() {
                    let mut st: usize = 0;
                    let mut ri: usize = 1;
                    while ri <= pt.rows.len() {
                        let mut cut = ri == pt.rows.len();
                        if !cut && ri - st >= 2 {
                            let mut same = pt.rows[ri].len() == pt.rows[st].len();
                            let mut filled: usize = 0;
                            if same {
                                for (c1, c2) in pt.rows[ri].iter().zip(pt.rows[st].iter()) {
                                    if !eq(c1, c2) {
                                        same = false;
                                    }
                                    if !c1.is_empty() {
                                        filled += 1;
                                    }
                                }
                            }
                            if same && filled >= 2 {
                                cut = true;
                            }
                        }
                        if cut {
                            out_parts.push(like(pt, pt.rows[st..ri].to_vec()));
                            st = ri;
                        }
                        ri += 1;
                    }
                }
                if out_parts.len() <= 1 {
                    break 'one None;
                }
                for pt in out_parts.iter_mut() {
                    let mut flat: Vec<u8> = Vec::new();
                    for row in pt.rows.iter() {
                        for c in row.iter() {
                            if c.is_empty() {
                                continue;
                            }
                            if !flat.is_empty() {
                                flat.push(b' ');
                            }
                            flat.extend_from_slice(c);
                        }
                    }
                    pt.text = flat;
                }
                Some(out_parts)
            };
            if let Some(out_parts) = replaced {
                let cnt = out_parts.len();
                drop(fin.splice(k..k + 1, out_parts));
                k += cnt - 1;
            }
            k += 1;
        }
    }
    // boxes side by side, each a small table under its own title, read as ONE table whose first row holds only
    // the titles ([title] [] [title] []): one table per box, its title a heading above it, box by box
    {
        let mut k: usize = 0;
        while k < fin.len() {
            let replaced: Option<Vec<Block>> = 'one: {
                let t = &fin[k];
                if t.kind != Kind::Table || t.rows.len() < 3 {
                    break 'one None;
                }
                let n = t.rows[0].len();
                if n < 4 {
                    break 'one None;
                }
                let mut starts: Vec<usize> = Vec::new();
                for (j, c) in t.rows[0].iter().enumerate() {
                    if !c.is_empty() {
                        starts.push(j);
                    }
                }
                if starts.len() < 2 || starts[0] != 0 {
                    break 'one None;
                }
                let mut groups_ok = true;
                for (gi, &st) in starts.iter().enumerate() {
                    let en = if gi + 1 < starts.len() { starts[gi + 1] } else { n };
                    if en - st < 2 {
                        groups_ok = false;
                    }
                }
                if !groups_ok {
                    break 'one None;
                }
                // the title row is not data: the next row has text in more cells than the titles
                let mut filled: usize = 0;
                for c in t.rows[1].iter() {
                    if !c.is_empty() {
                        filled += 1;
                    }
                }
                if filled <= starts.len() {
                    break 'one None;
                }
                let mut rtl_n: usize = 0;
                let mut ltr_n: usize = 0;
                for row in t.rows.iter() {
                    for c in row.iter() {
                        let cp = script::first_cp(c);
                        if script::is_rtl_cp(cp) {
                            rtl_n += 1;
                        }
                        if script::is_ltr_cp(cp) {
                            ltr_n += 1;
                        }
                    }
                }
                let mut level: u32 = 2;
                {
                    let mut q = k;
                    while q > 0 {
                        q -= 1;
                        if fin[q].kind == Kind::Heading {
                            level = fin[q].level + 1;
                            break;
                        }
                    }
                }
                let mut parts: Vec<Block> = Vec::new();
                let ng = starts.len();
                for gq in 0..ng {
                    let gi = if rtl_n > ltr_n { ng - 1 - gq } else { gq };
                    let st = starts[gi];
                    let en = if gi + 1 < ng { starts[gi + 1] } else { n };
                    let w = (t.x1 - t.x0) / num::f32_of_usize(n);
                    let gx0 = t.x0 + w * num::f32_of_usize(st);
                    let gx1 = t.x0 + w * num::f32_of_usize(en);
                    let mut rows: Vec<Vec<Vec<u8>>> = Vec::new();
                    let mut flat: Vec<u8> = Vec::new();
                    for row in t.rows[1..].iter() {
                        rows.push(row[st..en].to_vec());
                        for c in row[st..en].iter() {
                            if c.is_empty() {
                                continue;
                            }
                            if !flat.is_empty() {
                                flat.push(b' ');
                            }
                            flat.extend_from_slice(c);
                        }
                    }
                    let mut hb = like(t, Vec::new());
                    hb.kind = Kind::Heading;
                    hb.level = level;
                    hb.bold = true;
                    hb.text = t.rows[0][st].clone();
                    hb.x0 = gx0;
                    hb.x1 = gx1;
                    parts.push(hb);
                    let mut tb2 = like(t, rows);
                    tb2.text = flat;
                    tb2.x0 = gx0;
                    tb2.x1 = gx1;
                    parts.push(tb2);
                }
                Some(parts)
            };
            if let Some(parts) = replaced {
                let cnt = parts.len();
                drop(fin.splice(k..k + 1, parts));
                k += cnt - 1;
            }
            k += 1;
        }
    }
    for b in fin.iter_mut() {
        if b.kind != Kind::Table {
            continue;
        }
        let mut nr: usize = 0;
        let mut nl: usize = 0;
        for row in b.rows.iter() {
            for c in row.iter() {
                let Some(view) = num::cps(c) else { continue };
                for cp in view {
                    if script::is_rtl_cp(cp) {
                        nr += 1;
                        break;
                    }
                    if script::is_ltr_cp(cp) {
                        nl += 1;
                        break;
                    }
                }
            }
        }
        if nr <= nl {
            continue;
        }
        for row in b.rows.iter_mut() {
            row.reverse();
        }
    }
    script::arabic_doc_fix(&mut fin);
    // a font draws Greek mu and the micro sign with one glyph and its ToUnicode says micro: beside a Greek letter
    // it is mu (Programma read with U+00B5)
    for b in fin.iter_mut() {
        let t = script::greek_mu(&b.text);
        b.text = t;
        for row in b.rows.iter_mut() {
            for c in row.iter_mut() {
                let g = script::greek_mu(c);
                *c = g;
            }
        }
    }

    let mut all: Vec<u8> = Vec::new();
    for b in fin.iter() {
        if b.kind == Kind::PageHeader || b.kind == Kind::PageFooter {
            continue;
        }
        if !all.is_empty() {
            all.extend_from_slice(b"\n\n");
        }
        all.extend_from_slice(&b.text);
    }
    res.blocks = fin;
    res.text = all;
    Ok(res)
}
