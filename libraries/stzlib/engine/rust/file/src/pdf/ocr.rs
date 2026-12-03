//! OCR lines on scanned pages: a page with NO text layer read through the lines an OCR engine hands the reader, and
//! the marks (rules, dots, fills, panels) recovered from its pixels -- ported from pdf.zig lines 1704-2264 at stzlib
//! 9f08c4dec (OCR_BOLD_RATIO .. ocrListNumbers), function for function. Kind, Block, Frag, OcrLine and OcrMark,
//! declared in that range of the Zig, are in model.rs.

// the comparisons are kept as the Zig writes them, bound by bound
#![allow(clippy::manual_range_contains)]

use super::layout::trim_space;
use super::model::{Frag, ImageRef, OcrLine, OcrMark, Page, Rule};
use super::num;
use super::order::starts_list_marker;

// a line is bold when its strokes are this much wider than the page's median line's (the stroke width measured to
// a fraction of a pixel; measured on z09 and y11: bold lines 1.39-5.3 x the median, regular ones under 1.14 at their
// 80th percentile)
pub const OCR_BOLD_RATIO: f32 = 1.3;

/// The image an OCR page was read from: its largest one, as stzPdf.PageImageFile saves it.
pub fn ocr_image(pg: &Page) -> Option<&ImageRef> {
    if pg.images.is_empty() {
        return None;
    }
    let mut best = &pg.images[0];
    for im in &pg.images {
        if u64::from(im.w) * u64::from(im.h) > u64::from(best.w) * u64::from(best.h) {
            best = im;
        }
    }
    if best.w == 0 || best.h == 0 {
        return None;
    }
    Some(best)
}

/// A scanned page in PRINTED points. Every rule of the reader is written in points of the printed sheet, but a scan
/// app sizes its page to its image (one point a pixel), so a 9-pt cell reads as 19 units and a 1.4-pt rule as 3 --
/// past the reader's own sizes for a heading and a rule. A page 400-900 wide is a sheet already; otherwise the
/// paper is told by its proportions, A4 (1.414) or Letter (1.294), the rule `stzPdf.ImagePixelsPerPoint` uses.
pub fn ocr_printed(pg: &Page) -> Page {
    let w = pg.width;
    let h = pg.height;
    if w <= 0.0 || h <= 0.0 || (w >= 400.0 && w <= 900.0) {
        return pg.clone();
    }
    let r = w.max(h) / w.min(h);
    let k: f32 = if (r - 1.414).abs() <= 0.04 {
        595.3 / w.min(h)
    } else if (r - 1.294).abs() <= 0.04 {
        612.0 / w.min(h)
    } else {
        return pg.clone();
    };
    fn scaled(rs: &[Rule], f: f32) -> Vec<Rule> {
        rs.iter().map(|q| Rule { x0: q.x0 * f, y0: q.y0 * f, x1: q.x1 * f, y1: q.y1 * f }).collect()
    }
    let mut ims: Vec<ImageRef> = Vec::with_capacity(pg.images.len());
    for q in &pg.images {
        let mut d = q.clone();
        d.x0 = q.x0 * k;
        d.y0 = q.y0 * k;
        d.x1 = q.x1 * k;
        d.y1 = q.y1 * k;
        ims.push(d);
    }
    Page {
        glyphs: pg.glyphs.clone(),
        rules: scaled(&pg.rules, k),
        dots: scaled(&pg.dots, k),
        fills: scaled(&pg.fills, k),
        images: ims,
        width: w * k,
        height: h * k,
        panels: scaled(&pg.panels, k),
    }
}

/// A scanned page with the rules, dots and fills recovered from its pixels added, in page space.
pub fn with_ocr_marks(pg: &Page, page_no: u32, marks: &[OcrMark]) -> Page {
    let Some(im) = ocr_image(pg) else { return pg.clone() };
    let sx = (im.x1 - im.x0) / num::f32_of_u32(im.w);
    let sy = (im.y1 - im.y0) / num::f32_of_u32(im.h);
    let mut rules: Vec<Rule> = Vec::new();
    let mut dots: Vec<Rule> = Vec::new();
    let mut fills: Vec<Rule> = Vec::new();
    // (the panels start empty: the Zig does not carry the page's own, which only this function makes)
    let mut panels: Vec<Rule> = Vec::new();
    rules.extend_from_slice(&pg.rules);
    dots.extend_from_slice(&pg.dots);
    fills.extend_from_slice(&pg.fills);
    for m in marks {
        if m.page != page_no {
            continue;
        }
        let r = Rule { x0: im.x0 + m.x0 * sx, x1: im.x0 + m.x1 * sx, y0: im.y0 + m.y0 * sy, y1: im.y0 + m.y1 * sy };
        match m.kind {
            // (a rule is a line: its centre line, since a page sized in pixels makes a 1.4-pt rule 3 units thick and
            //  the readers' rules are at most 2.5)
            b'r' => rules.push(if r.x1 - r.x0 >= r.y1 - r.y0 {
                Rule { x0: r.x0, x1: r.x1, y0: (r.y0 + r.y1) / 2.0, y1: (r.y0 + r.y1) / 2.0 }
            } else {
                Rule { x0: (r.x0 + r.x1) / 2.0, x1: (r.x0 + r.x1) / 2.0, y0: r.y0, y1: r.y1 }
            }),
            b'd' => dots.push(r),
            b'p' => panels.push(r),
            _ => fills.push(r),
        }
    }
    Page {
        glyphs: pg.glyphs.clone(),
        rules,
        dots,
        fills,
        images: pg.images.clone(),
        width: pg.width,
        height: pg.height,
        panels,
    }
}

// An OCR box is not a glyph run: it carries no font size, and the detector grows it by area x 1.6 / perimeter on
// every side, so a short table cell comes out relatively TALLER than a long line of smaller text. Two estimates,
// fitted on golden_v36/z09 page 1 (the scan fixture against its born-digital twin, 25 lines of 8.5-20 pt):
//   - the box height x 0.78                                  (right for long lines, high for short cells)
//   - 2.0 x the width per character of the box with the detector's margin taken off (right for cells, a little
//     low for long lines)
// The smaller of the two keeps cells near the body size and titles the largest -- what the reader's rules compare.
pub const OCR_SIZE_PER_HEIGHT: f32 = 0.78;
pub const OCR_SIZE_PER_CORE_CHAR: f32 = 2.0;
pub const OCR_UNCLIP: f32 = 1.6;
// A word-tight box (the platform's word rectangles) runs from the tops of the letters to the bottom of the lowest
// one: down to the descenders when the line has one, only to the baseline when it has none. Calibrated on the same
// twin (24 lines): size = 1.04 x height with a descender, 1.28 x height without (ratios 1.02-1.04 and 1.23-1.34).
pub const OCR_SIZE_PER_TIGHT_DESC: f32 = 1.04;
pub const OCR_SIZE_PER_TIGHT_NODESC: f32 = 1.28;
// An ARABIC line's word-tight box grows with its length: it runs from the highest mark above any word to the deepest
// tail below any other, and the more words, the surer both extremes (golden_v35/y11: 11.5-pt text read 13.4-14.0 on a
// 17-20 word line, 10.9 on a 7-word one), while "any Arabic letter descends" sizes a word with no tail 20% small. The
// span from the median of its words' tops to the median of their bottoms does not grow with length: 1.17 x that span
// read the same page's 11.5-pt lines 11.0-12.2 at every length (spread 0.060 of the size against the box's 0.088).
pub const OCR_SIZE_PER_MEDIAN_ARABIC: f32 = 1.17;

// a letter that goes below the baseline: Latin g j p q y, the cedilla, the comma and semicolon, brackets; Cyrillic
// р у ф д ц щ; most Arabic letters (an Arabic line always has one)
// a line most of whose letters are Arabic
pub fn is_arabic_text(t: &[u8]) -> bool {
    let Some(it) = num::cps(t) else { return false };
    let mut ar: usize = 0;
    let mut other: usize = 0;
    for cp in it {
        if (cp >= 0x0620 && cp <= 0x064A) || (cp >= 0x066E && cp <= 0x06D3) || (cp >= 0xFB50 && cp <= 0xFEFC) {
            ar += 1;
        } else if (cp >= u32::from(b'A') && cp <= u32::from(b'Z'))
            || (cp >= u32::from(b'a') && cp <= u32::from(b'z'))
            || (cp >= u32::from(b'0') && cp <= u32::from(b'9'))
            || (cp >= 0x00C0 && cp <= 0x04FF)
        {
            other += 1;
        }
    }
    ar > other
}

pub fn has_descender(t: &[u8]) -> bool {
    let Some(it) = num::cps(t) else { return true };
    for cp in it {
        match char::from_u32(cp) {
            Some(
                'g' | 'j' | 'p' | 'q' | 'y' | 'Q' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '@' | '\u{E7}'
                | '\u{440}' | '\u{443}' | '\u{444}' | '\u{434}' | '\u{446}' | '\u{449}',
            ) => return true,
            _ => {
                if cp >= 0x0600 && cp <= 0x06FF {
                    return true;
                }
            }
        }
    }
    false
}

pub fn ocr_size(w: f32, h: f32, nchars: usize) -> f32 {
    let by_h = OCR_SIZE_PER_HEIGHT * h;
    if nchars == 0 || w <= 0.0 || h <= 0.0 {
        return by_h;
    }
    // the core box: W = w0 + 2d, H = h0 + 2d, d = unclip * w0 * h0 / (2 (w0 + h0)), solved for h0 by bisection
    let mut lo: f32 = 0.01;
    let mut hi: f32 = h;
    for _ in 0..60 {
        let h0 = (lo + hi) / 2.0;
        let d = (h - h0) / 2.0;
        let w0 = w - 2.0 * d;
        if OCR_UNCLIP * w0 * h0 / (2.0 * (w0 + h0)) - d > 0.0 {
            hi = h0;
        } else {
            lo = h0;
        }
    }
    let w0 = w - (h - lo);
    let by_w = OCR_SIZE_PER_CORE_CHAR * w0 / num::f32_of_usize(nchars);
    if by_w <= 0.0 {
        return by_h;
    }
    by_h.min(by_w)
}

/// A list marker an OCR engine glued to its word ("2)Подключите", "a)шлюз", "1.Назначение") given back its space,
/// so the reader's marker rules (a marker, then a space) see it: one or two digits, or one lower-case letter, then
/// ")" -- or digits then "." -- directly followed by a letter.
pub fn ocr_marker_space(t: &[u8]) -> Vec<u8> {
    let Some(it) = num::cp_indices(t) else { return t.to_vec() };
    let mut nd: usize = 0;
    let mut nl: usize = 0;
    let mut cut: usize = 0;
    // (each code point decoded from a text the view validated: the Zig's utf8Decode never fails here)
    for (i, cp) in it {
        if cp >= u32::from(b'0') && cp <= u32::from(b'9') && nl == 0 {
            nd += 1;
            if nd > 2 {
                return t.to_vec();
            }
            continue;
        }
        if nd == 0 && nl == 0 && is_lower_letter(cp) {
            nl = 1;
            continue;
        }
        if (cp == u32::from(b')') && (nd > 0 || nl > 0)) || (cp == u32::from(b'.') && nd > 0 && nl == 0) {
            // the byte after the sign (one byte long): the Zig's iterator position
            cut = i + 1;
            break;
        }
        return t.to_vec();
    }
    if cut == 0 || cut >= t.len() {
        return t.to_vec();
    }
    let Some(nxt_len) = num::seq_len(t[cut]) else { return t.to_vec() };
    if cut + nxt_len > t.len() {
        return t.to_vec();
    }
    let Some(nxt) = num::decode1(&t[cut..cut + nxt_len]) else { return t.to_vec() };
    if !(is_lower_letter(nxt) || is_upper_letter(nxt)) {
        return t.to_vec();
    }
    [&t[0..cut], &b" "[..], &t[cut..]].concat()
}

pub fn is_lower_letter(cp: u32) -> bool {
    (cp >= u32::from(b'a') && cp <= u32::from(b'z')) || (cp >= 0x0430 && cp <= 0x045F) || (cp >= 0x03B1 && cp <= 0x03C9)
}

pub fn is_upper_letter(cp: u32) -> bool {
    (cp >= u32::from(b'A') && cp <= u32::from(b'Z'))
        || (cp >= 0x0400 && cp <= 0x042F)
        || (cp >= 0x0391 && cp <= 0x03A9)
        || (cp >= 0xC0 && cp <= 0xDE)
}

// A character's advance in a proportional face, in em (Helvetica's metrics; other letters 0.55): the yardstick a
// line's width is held against to tell a proportional face from a monospaced one.
pub fn prop_advance(cp: u32) -> f32 {
    // (a code point that is no character -- a surrogate, past U+10FFFF -- is none of the listed ones: 0.55)
    match char::from_u32(cp) {
        Some(
            ' ' | '.' | ',' | ':' | ';' | '!' | '\'' | '|' | 'i' | 'j' | 'l' | 'I' | '[' | ']' | '(' | ')' | '/' | 'f'
            | 't',
        ) => 0.28,
        Some('r' | '-') => 0.33,
        Some('m' | 'M' | 'W') => 0.83,
        Some('w') => 0.72,
        Some('=' | '+' | '<' | '>' | '~') => 0.58,
        Some('0'..='9' | '#' | '$' | '_' | '?') => 0.56,
        Some('A'..='H' | 'J'..='L' | 'N'..='V' | 'X'..='Z') => 0.67,
        _ => 0.55,
    }
}

/// The OCR lines of one page as reader fragments, placed in page space through the page's largest image. A
/// fragment keeps the born-digital geometry: its baseline is 0.8 of its size below its top and 0.25 above its
/// bottom, centred on the OCR box.
pub fn ocr_fragments(pg: &Page, page_no: u32, ocr: &[OcrLine], out: &mut Vec<Frag>) {
    let Some(best) = ocr_image(pg) else { return };
    let sx = (best.x1 - best.x0) / num::f32_of_u32(best.w);
    let sy = (best.y1 - best.y0) / num::f32_of_u32(best.h);
    // the page's median stroke: the bar a bold line clears
    let mut ratios: Vec<f32> = Vec::new();
    for l in ocr {
        if l.page != page_no || l.stroke <= 0.0 {
            continue;
        }
        ratios.push(l.stroke);
    }
    let mut med: f32 = 0.0;
    if !ratios.is_empty() {
        num::sort_lt(&mut ratios, |a, b| a < b);
        med = ratios[ratios.len() / 2];
    }
    let first = out.len();
    let mut tights: Vec<bool> = Vec::new();
    let mut widths: Vec<[f32; 3]> = Vec::new(); // per fragment: core width, characters, proportional ems
    for l in ocr {
        if l.page != page_no {
            continue;
        }
        let t = ocr_marker_space(trim_space(&l.text));
        if t.is_empty() {
            continue;
        }
        let x0 = best.x0 + l.x0 * sx;
        let x1 = best.x0 + l.x1 * sx;
        let by0 = best.y0 + l.y0 * sy;
        let by1 = best.y0 + l.y1 * sy;
        let n = num::cp_count(&t).unwrap_or(t.len());
        // a lone letter standing on a dot the pixels show is that bullet, read as a letter ("e", "o" -- an enlarged
        // read makes a bullet big enough to be one): the dot already gives the reader its marker
        if n == 1 {
            let mut on_dot = false;
            for dt in &pg.dots {
                let cx = (dt.x0 + dt.x1) / 2.0;
                let cy = (dt.y0 + dt.y1) / 2.0;
                if cx >= x0 - 1.0 && cx <= x1 + 1.0 && cy >= by0 - 1.0 && cy <= by1 + 1.0 {
                    on_dot = true;
                    break;
                }
            }
            if on_dot {
                continue;
            }
        }
        let size = if l.tight && l.mid1 > l.mid0 && is_arabic_text(&t) {
            OCR_SIZE_PER_MEDIAN_ARABIC * (l.mid1 - l.mid0) * sy
        } else if l.tight {
            (if has_descender(&t) { OCR_SIZE_PER_TIGHT_DESC } else { OCR_SIZE_PER_TIGHT_NODESC }) * (by1 - by0)
        } else {
            ocr_size(x1 - x0, by1 - by0, n)
        };
        let base = (by0 + by1) / 2.0 + 0.275 * size;
        out.push(Frag::new(
            page_no,
            x0,
            x1,
            base,
            base - 0.8 * size,
            base + 0.25 * size,
            size,
            med > 0.0 && l.stroke > OCR_BOLD_RATIO * med,
            false,
            t.clone(),
        ));
        tights.push(l.tight);
        // the width of the line's letters: a detector's box with its growth taken off
        let mut cw = x1 - x0;
        if !l.tight {
            let hh = by1 - by0;
            let mut lo: f32 = 0.01;
            let mut hi: f32 = hh;
            for _ in 0..60 {
                let h0 = (lo + hi) / 2.0;
                let d = (hh - h0) / 2.0;
                let w0 = cw - 2.0 * d;
                if OCR_UNCLIP * w0 * h0 / (2.0 * (w0 + h0)) - d > 0.0 {
                    hi = h0;
                } else {
                    lo = h0;
                }
            }
            cw -= hh - lo;
        }
        let mut ems: f32 = 0.0;
        // (the Zig's `catch unreachable`: a line whose text is not UTF-8 reaches it, and stops the call here)
        let it = num::cps(&t).expect("pdf: an OCR line's text is not UTF-8");
        for cp in it {
            ems += prop_advance(cp);
        }
        widths.push([cw, num::f32_of_usize(n), ems]);
    }
    // MONOSPACE: OCR does not say a face is monospaced, but a block of lines shows it -- in a monospaced face a line's
    // width follows its number of characters, in a proportional one the sum of their advances. The lines that sit in
    // one shading (a code block's) are held against both: monospaced when width per character varies less across
    // them than width per proportional em -- clearly less, under 0.6 of it (the size cancels between lines of one
    // block). A block is three lines or more on two baselines or more; a lone line is never called monospaced (its
    // size is too loose an estimate to tell 0.6 em a character from its advances).
    let shadings: Vec<Rule> = [&pg.fills[..], &pg.panels[..]].concat();
    for fl in &shadings {
        let mut ids: Vec<usize> = Vec::new();
        for (fi, f) in out[first..].iter().enumerate() {
            let cx = (f.x0 + f.x1) / 2.0;
            let cy = (f.y0 + f.y1) / 2.0;
            if cx >= fl.x0 && cx <= fl.x1 && cy >= fl.y0 && cy <= fl.y1 && widths[fi][1] >= 4.0 {
                ids.push(fi);
            }
        }
        if ids.len() < 3 {
            continue;
        }
        // a block of code has lines on more than one baseline: a title band, a table's header row or its cells sit
        // on one (measured: golden_v36/z09's title band read as code until this)
        let mut lines_n: usize = 1;
        {
            let b0 = out[first + ids[0]].base;
            for &fi in &ids[1..] {
                if (out[first + fi].base - b0).abs() > 0.5 * out[first + fi].size {
                    lines_n = 2;
                    break;
                }
            }
        }
        if lines_n < 2 {
            continue;
        }
        let mono = {
            let mut m1: f32 = 0.0;
            let mut m2: f32 = 0.0;
            for &fi in &ids {
                m1 += widths[fi][0] / widths[fi][1];
                m2 += widths[fi][0] / widths[fi][2];
            }
            let k: f32 = num::f32_of_usize(ids.len());
            m1 /= k;
            m2 /= k;
            let mut v1: f32 = 0.0;
            let mut v2: f32 = 0.0;
            for &fi in &ids {
                let d1 = widths[fi][0] / widths[fi][1] / m1 - 1.0;
                let d2 = widths[fi][0] / widths[fi][2] / m2 - 1.0;
                v1 += d1 * d1;
                v2 += d2 * d2;
            }
            v1 < 0.6 * v2
        };
        if mono {
            for &fi in &ids {
                out[first + fi].mono = true;
            }
        }
    }
    // a monospaced line read in pieces (a statement and its comment, set apart by spaces) is one line of code: the
    // pieces on one baseline are joined, the gap given back as the spaces one character wide each that make it
    {
        let n_out = out.len();
        for i in first..n_out {
            if !out[i].mono || out[i].text.is_empty() {
                continue;
            }
            for j in first..n_out {
                if j == i {
                    continue;
                }
                if !out[j].mono || out[j].text.is_empty() || out[j].x0 <= out[i].x1 {
                    continue;
                }
                if (out[j].base - out[i].base).abs() > 0.3 * out[i].size {
                    continue;
                }
                let nl = num::cp_count(&out[i].text).unwrap_or(out[i].text.len());
                let cw = (out[i].x1 - out[i].x0) / num::f32_of_usize(nl.max(1));
                let gap: usize = num::usize_of(f64::from(1.0f32.max(((out[j].x0 - out[i].x1) / cw.max(0.1)).round())));
                let sp = vec![b' '; gap.min(60)];
                let r_text = std::mem::take(&mut out[j].text);
                let r_x1 = out[j].x1;
                let l = &mut out[i];
                l.text.extend_from_slice(&sp);
                l.text.extend_from_slice(&r_text);
                l.x1 = r_x1;
            }
        }
        let mut k: usize = first;
        while k < out.len() {
            if out[k].text.is_empty() {
                let _ = out.remove(k);
                let _ = tights.remove(k - first);
                let _ = widths.remove(k - first);
            } else {
                k += 1;
            }
        }
    }
    // STZ_PDF_OCR_TRACE=1 prints each OCR fragment: size, stroke ratio against the page's median, bold, mono, text
    if std::env::var_os("STZ_PDF_OCR_TRACE").is_some_and(|v| !v.is_empty()) {
        for (fi, f) in out[first..].iter().enumerate() {
            // adv: the line's letters' width over its size times the sum of its characters' proportional advances
            // (about 1 in a proportional face, about 1.3 in a monospaced one)
            let adv = if fi < widths.len() && widths[fi][2] > 0.0 { widths[fi][0] / (f.size * widths[fi][2]) } else { 0.0 };
            eprintln!(
                "[ocr frag] size {:.1} bold {} mono {} width {:.0} adv {:.2} | {}",
                f.size,
                f.bold,
                f.mono,
                f.x1 - f.x0,
                adv,
                String::from_utf8_lossy(&f.text)
            );
        }
        eprintln!("[ocr frag] page median stroke {:.3}", med);
    }
    // a detector's box can swallow the bullet that opens its line: the line then starts after the dot, so the
    // reader's own bullet rule (a dot just left of a line, on its middle) sees it. A word-tight box starts at its
    // first letter, so never: on a blurred page that letter is itself a dot-like blob, and the rule made headings
    // into list items ("Ligne 12 ...", "Direction ..." on golden_v36/z09 blurred)
    for (fi, f) in out[first..].iter_mut().enumerate() {
        if tights[fi] {
            continue;
        }
        for dt in &pg.dots {
            let cy = (dt.y0 + dt.y1) / 2.0;
            if cy < f.y0 || cy > f.y1 {
                continue;
            }
            if dt.x0 >= f.x0 - 1.0 && dt.x1 <= f.x0 + 2.5 * f.size {
                f.x0 = dt.x1 + 0.3 * f.size;
                break;
            }
        }
    }
    ocr_list_numbers(&mut out[first..]);
}

// "2.1 " or "3.4.2 " opening a line: a section's number of two levels or more
pub fn section_number(t: &[u8]) -> bool {
    let mut i: usize = 0;
    let mut levels: usize = 0;
    loop {
        let d0 = i;
        while i < t.len() && t[i] >= b'0' && t[i] <= b'9' && i - d0 < 3 {
            i += 1;
        }
        if i == d0 {
            return false;
        }
        levels += 1;
        if i < t.len() && t[i] == b'.' && i + 1 < t.len() && t[i + 1] >= b'0' && t[i + 1] <= b'9' {
            i += 1;
            continue;
        }
        break;
    }
    if i < t.len() && t[i] == b'.' {
        i += 1;
    }
    levels >= 2 && i < t.len() && t[i] == b' '
}

/// What number_marker reads: the number, its sign (`)` or `.`), and the marker's length in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberMarker {
    pub n: u32,
    pub sign: u8,
    pub len: usize,
}

/// std.fmt.parseInt(u32, t, 10) of the runs of ASCII digits its callers hand it: None when empty, not digits, or
/// too large.
fn parse_u32(t: &[u8]) -> Option<u32> {
    if t.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in t {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add(u32::from(c - b'0'))?;
    }
    Some(v)
}

// "2)" or "12." opening a line, then a space: its number and its sign
pub fn number_marker(t: &[u8]) -> Option<NumberMarker> {
    let mut i: usize = 0;
    while i < t.len() && i < 3 && t[i] >= b'0' && t[i] <= b'9' {
        i += 1;
    }
    if i == 0 || i + 1 >= t.len() || (t[i] != b')' && t[i] != b'.') || t[i + 1] != b' ' {
        return None;
    }
    Some(NumberMarker { n: parse_u32(&t[0..i])?, sign: t[i], len: i + 1 })
}

// A numbered list whose markers the recogniser read in part: golden_v33/u06's "1) Закрепите ..." came back without
// its "1)" and "3) Подключите ..." as "3 Подключите ..." while "2) Подключите ..." read whole. The numbering says what
// is missing: under item n, within six lines (an item wraps), the first line at the item's left edge that opens with
// the number n + 1 and no sign is item n + 1, given item n's sign; between item n and item n + 2, the one line at
// their edge with no marker is item n + 1 (the JPEG twin lost the "3" whole); and right above item 2, a line at its
// edge, of its size, regular like it and with no marker of its own, is item 1. The marker is given back to the text,
// and the reader's list rules do the rest.
pub fn ocr_list_numbers(frags: &mut [Frag]) {
    let mut changed = true;
    let mut rounds: usize = 0;
    while changed && rounds < 50 {
        changed = false;
        for fi in 0..frags.len() {
            // (the Zig's loop takes each fragment by value: a copy as it stood when its turn came)
            let f = frags[fi].clone();
            let Some(mk) = number_marker(&f.text) else { continue };
            if f.bold {
                continue;
            }
            // the next line down at the item's edge that opens with a digit
            let mut below: Option<usize> = None;
            let mut above: Option<usize> = None;
            for (gi, g) in frags.iter().enumerate() {
                if (g.x0 - f.x0).abs() > 0.5 * f.size || g.page != f.page {
                    continue;
                }
                if g.base > f.base + 0.5 * f.size
                    && g.base - f.base <= 6.0 * f.size
                    && !g.text.is_empty()
                    && g.text[0] >= b'0'
                    && g.text[0] <= b'9'
                {
                    let nearer = match below {
                        None => true,
                        Some(b) => g.base < frags[b].base,
                    };
                    if nearer {
                        below = Some(gi);
                    }
                }
                if g.base < f.base - 0.5 * f.size && f.base - g.base <= 1.8 * f.size {
                    let nearer = match above {
                        None => true,
                        Some(a) => g.base > frags[a].base,
                    };
                    if nearer {
                        above = Some(gi);
                    }
                }
            }
            if let Some(bi) = below {
                let g = &mut frags[bi];
                let mut d: usize = 0;
                while d < g.text.len() && d < 3 && g.text[d] >= b'0' && g.text[d] <= b'9' {
                    d += 1;
                }
                if d > 0
                    && d < g.text.len()
                    && g.text[d] == b' '
                    && number_marker(&g.text).is_none()
                    && parse_u32(&g.text[0..d]).unwrap_or(0) == mk.n + 1
                {
                    let nt = [&g.text[0..d], &[mk.sign][..], &g.text[d..]].concat();
                    g.text = nt;
                    changed = true;
                }
            }
            // item n + 2 further down, with one unmarked line at the edge between
            for hi in 0..frags.len() {
                let Some(hm) = number_marker(&frags[hi].text) else { continue };
                let (h_page, h_x0, h_base) = (frags[hi].page, frags[hi].x0, frags[hi].base);
                if hm.n != mk.n + 2 || hm.sign != mk.sign || h_page != f.page || (h_x0 - f.x0).abs() > 0.5 * f.size {
                    continue;
                }
                if h_base <= f.base || h_base - f.base > 8.0 * f.size {
                    continue;
                }
                let mut only: Option<usize> = None;
                let mut n_between: usize = 0;
                for (gi, g) in frags.iter().enumerate() {
                    if g.page != f.page || (g.x0 - f.x0).abs() > 0.5 * f.size {
                        continue;
                    }
                    if g.base > f.base + 0.5 * f.size && g.base < h_base - 0.5 * f.size {
                        n_between += 1;
                        only = Some(gi);
                    }
                }
                if n_between == 1 {
                    if let Some(oi) = only {
                        let g = &mut frags[oi];
                        if !g.bold
                            && (g.size - f.size).abs() <= 0.1 * f.size
                            && starts_list_marker(&g.text) == 0
                            && number_marker(&g.text).is_none()
                        {
                            let mut nt = (mk.n + 1).to_string().into_bytes();
                            nt.push(mk.sign);
                            nt.push(b' ');
                            nt.extend_from_slice(&g.text);
                            g.text = nt;
                            changed = true;
                        }
                    }
                }
                break;
            }
            if mk.n == 2 {
                if let Some(ai) = above {
                    let g = &mut frags[ai];
                    if !g.bold
                        && (g.size - f.size).abs() <= 0.1 * f.size
                        && starts_list_marker(&g.text) == 0
                        && number_marker(&g.text).is_none()
                    {
                        let mut nt = vec![b'1', mk.sign, b' '];
                        nt.extend_from_slice(&g.text);
                        g.text = nt;
                        changed = true;
                    }
                }
            }
        }
        rounds += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glued_marker_gets_its_space() {
        assert_eq!(ocr_marker_space("2)Подключите".as_bytes()), "2) Подключите".as_bytes());
        assert_eq!(ocr_marker_space(b"1.Name"), b"1. Name");
        assert_eq!(ocr_marker_space(b"a)b"), b"a) b");
        assert_eq!(ocr_marker_space(b"123.Name"), b"123.Name");
        assert_eq!(ocr_marker_space(b"2) x"), b"2) x");
    }

    #[test]
    fn section_and_list_numbers() {
        assert!(section_number(b"2.1 Scope"));
        assert!(section_number(b"3.4.2. Scope"));
        assert!(!section_number(b"2 Scope"));
        assert_eq!(number_marker(b"12. x"), Some(NumberMarker { n: 12, sign: b'.', len: 3 }));
        assert_eq!(number_marker(b"2)x"), None);
    }
}
