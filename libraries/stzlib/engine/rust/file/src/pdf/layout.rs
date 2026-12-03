//! Pages to fragments, ported from pdf.zig lines 3271-3789 at stzlib 9f08c4dec: the rows of glyphs on one baseline,
//! cut into fragments wherever the gap is wider than a word gap, a right-to-left line put back in its logical order,
//! and the text of each fragment (`trimSpace`, `inkOf`, `isBlankGlyph`, `space_item`, `itemText`, `glyphText`,
//! `fragments`, `makeFrag`). The Zig's `Page` declared at the head of that range is model.rs's `Page`.

use super::model::{Frag, Glyph, Page};
use super::num;
use super::order::starts_list_marker;
use super::script::{
    arabic_logical, first_cp, is_digit_cp, is_ltr_cp, is_mark_cp, is_no_space_cp, is_rtl_cp, is_script_digit, last_cp,
};

/// A glyph index (the Zig indexes its slices with a u32 widened to usize).
fn ix(k: u32) -> usize {
    usize::try_from(k).expect("pdf: a glyph index")
}

/// A character as the u32 code point the script helpers compare.
fn ch(c: char) -> u32 {
    u32::from(c)
}

/// A text without its spaces, tabs and no-break spaces at both ends.
pub fn trim_space(t: &[u8]) -> &[u8] {
    let mut s0: usize = 0;
    let mut e: usize = t.len();
    loop {
        if s0 < e && (t[s0] == b' ' || t[s0] == b'\t') {
            s0 += 1;
        } else if s0 + 1 < e && t[s0] == 0xC2 && t[s0 + 1] == 0xA0 {
            s0 += 2;
        } else {
            break;
        }
    }
    loop {
        if e > s0 && (t[e - 1] == b' ' || t[e - 1] == b'\t') {
            e -= 1;
        } else if e >= s0 + 2 && t[e - 2] == 0xC2 && t[e - 1] == 0xA0 {
            e -= 2;
        } else {
            break;
        }
    }
    &t[s0..e]
}

/// a glyph's own width: its advance, less positive character spacing where the producer set it
pub fn ink_of(g: &Glyph) -> f32 {
    if g.ink >= 0.0 {
        g.ink
    } else {
        g.w
    }
}

pub fn is_blank_glyph(t: &[u8]) -> bool {
    trim_space(t).is_empty()
}

/// a space found between two glyphs of a right-to-left line, carried through its reordering
pub const SPACE_ITEM: u32 = u32::MAX;

pub fn item_text<'a>(text: &'a [u8], gl: &[Glyph], k: u32) -> &'a [u8] {
    if k == SPACE_ITEM {
        return b" ";
    }
    glyph_text(text, &gl[ix(k)])
}

pub fn glyph_text<'a>(text: &'a [u8], g: &Glyph) -> &'a [u8] {
    let s = ix(g.t0);
    &text[s..s + usize::from(g.tn)]
}

/// Rows of glyphs on one baseline, split into fragments wherever the horizontal gap is wider than a word gap.
pub fn fragments(pg: &Page, page_no: u32, text: &[u8], out: &mut Vec<Frag>) {
    let gl: &[Glyph] = &pg.glyphs;
    if gl.is_empty() {
        return;
    }
    let mut page_spaces = false;
    for g in gl {
        if is_blank_glyph(glyph_text(text, g)) {
            page_spaces = true;
            break;
        }
    }
    let mut idx: Vec<u32> = Vec::with_capacity(gl.len());
    for k in 0..gl.len() {
        idx.push(u32::try_from(k).expect("pdf: a glyph index"));
    }
    num::sort_lt(&mut idx, |l, r| {
        let a_ = &gl[ix(*l)];
        let b_ = &gl[ix(*r)];
        if (a_.y - b_.y).abs() > 0.01 {
            return a_.y < b_.y;
        }
        a_.x < b_.x
    });
    let mut rows: Vec<Vec<u32>> = Vec::new();
    let mut row_y: f32 = -1e9;
    let mut row_size: f32 = 0.0;
    for &k in &idx {
        let g = &gl[ix(k)];
        if rows.is_empty() || (g.y - row_y).abs() > 0.45 * row_size.max(g.size) {
            rows.push(Vec::new());
            row_y = g.y;
            row_size = g.size;
        }
        if let Some(row) = rows.last_mut() {
            row.push(k);
        }
        row_size = row_size.max(g.size);
    }
    for row in rows.iter_mut() {
        num::sort_lt(row.as_mut_slice(), |l, r| gl[ix(*l)].x < gl[ix(*r)].x);
        let row: &[u32] = row.as_slice();
        let row_spaces = page_spaces;
        // a justified line: four or more word gaps wider than a column cut, all alike, between pieces of real words --
        // the spaces were stretched, there is no column
        let justified;
        {
            let mut gmin: f32 = 1e9;
            let mut gmax: f32 = 0.0;
            let mut ng: usize = 0;
            let g0 = &gl[ix(row[0])];
            let mut rt: f32 = g0.x + g0.w;
            for q in 1..row.len() {
                let gk = row[q];
                let gap = gl[ix(gk)].x - rt;
                rt = rt.max(gl[ix(gk)].x + gl[ix(gk)].w);
                let em = gl[ix(row[q - 1])].size.max(gl[ix(gk)].size);
                if gap > 1.1 * em {
                    ng += 1;
                    gmin = gmin.min(gap / em);
                    gmax = gmax.max(gap / em);
                }
            }
            justified = ng >= 4
                && gmax <= 1.5 * gmin
                && gmax < 3.0
                && row.len() >= 4 * (ng + 1)
                && rt - g0.x >= 0.7 * pg.width;
        }
        let mut st: usize = 0;
        let g0 = &gl[ix(row[0])];
        let mut right: f32 = g0.x + g0.w;
        let mut right_ink: f32 = g0.x + ink_of(g0);
        for k in 1..=row.len() {
            let mut cut = k == row.len();
            if !cut {
                let prev = &gl[ix(row[k - 1])];
                let g = &gl[ix(row[k])];
                // (from the furthest right edge so far: a mark drawn inside its letter leaves no gap after it)
                let gap = g.x - right;
                right = right.max(g.x + g.w);
                // the same gap from the glyphs' ink, character spacing left out (Glyph.ink)
                let gap_ink = g.x - right_ink;
                right_ink = right_ink.max(g.x + ink_of(g));
                if gap > 1.1 * prev.size.max(g.size) && !justified {
                    cut = true;
                }
                // a producer that writes its spaces leaves no wide gap between two visible glyphs of one phrase
                // (but a CJK title letter-spaced by half an em is one phrase: "采 购 订 单")
                let cjk_pair = is_no_space_cp(first_cp(glyph_text(text, prev)))
                    && is_no_space_cp(first_cp(glyph_text(text, g)));
                // (in a fixed-width face glyphs abut exactly and are never kerned: a visible gap between two of them is
                //  where the producer placed a second string, "Line" and "Container" 0.27 em apart -- golden_v35/y22)
                //  (a fixed-width face setting Japanese or Chinese is not on a character grid: MS Gothic, golden_v36/z18)
                let mono_pair = prev.mono
                    && g.mono
                    && !is_no_space_cp(first_cp(glyph_text(text, prev)))
                    && !is_no_space_cp(first_cp(glyph_text(text, g)));
                let lim: f32 = if cjk_pair {
                    0.8
                } else if mono_pair {
                    0.2
                } else {
                    0.5
                };
                // a right-to-left item's marker, set apart at the row's right end (digits and a stop or brackets, three
                // glyphs or fewer): it belongs to the line, whose text it hangs from
                let mut marker_tail = false;
                if gap > 0.5 * prev.size.max(g.size)
                    && gap <= 3.5 * prev.size.max(g.size)
                    && row.len() - k <= 3
                    && row.len() - k >= 2
                {
                    let mut digit = false;
                    let mut punct = false;
                    let mut only = true;
                    for &mk in &row[k..] {
                        let t0 = glyph_text(text, &gl[ix(mk)]);
                        let c0 = first_cp(t0);
                        if is_script_digit(c0) || (c0 >= ch('0') && c0 <= ch('9')) {
                            digit = true;
                        } else if c0 == ch('.') || c0 == ch(')') || c0 == ch('(') || c0 == ch('[') || c0 == ch(']') {
                            punct = true;
                        } else {
                            only = false;
                        }
                    }
                    if digit && punct && only && is_rtl_cp(first_cp(glyph_text(text, &gl[ix(row[k - 1])]))) {
                        marker_tail = true;
                    }
                }
                if row_spaces
                    && gap.max(gap_ink) > lim * prev.size.max(g.size)
                    && !is_blank_glyph(glyph_text(text, prev))
                    && !is_blank_glyph(glyph_text(text, g))
                {
                    cut = true;
                }
                if marker_tail {
                    cut = false;
                }
                // a marker in the full-width conventions ("（一）", "1．", "①") set apart from its text by a hanging indent: the
                // text it heads is the rest of the line
                if cut && gap <= 4.0 * prev.size.max(g.size) && k - st <= 4 {
                    let mut mb = [0u8; 32];
                    let mut ml: usize = 0;
                    let mut wide = false;
                    let mut okm = true;
                    for &mk in &row[st..k] {
                        let t0 = glyph_text(text, &gl[ix(mk)]);
                        if t0.is_empty() || ml + t0.len() + 2 > mb.len() {
                            okm = false;
                            break;
                        }
                        mb[ml..ml + t0.len()].copy_from_slice(t0);
                        ml += t0.len();
                        if first_cp(t0) >= 0x2460 || first_cp(t0) == 0xB0 || first_cp(t0) == 0xBA {
                            wide = true;
                        }
                    }
                    if okm && wide && ml > 0 {
                        mb[ml] = b' ';
                        mb[ml + 1] = b'x';
                        if starts_list_marker(&mb[0..ml + 2]) == ml + 1 {
                            cut = false;
                        }
                    }
                }
            }
            if !cut {
                continue;
            }
            out.push(make_frag(gl, &row[st..k], text, page_no));
            st = k;
            if k < row.len() {
                right = gl[ix(row[k])].x + gl[ix(row[k])].w;
                right_ink = gl[ix(row[k])].x + ink_of(&gl[ix(row[k])]);
            }
        }
    }
}

pub fn make_frag(gl: &[Glyph], ids_in: &[u32], text: &[u8], page_no: u32) -> Frag {
    let mut kept: Vec<u32> = Vec::new();
    for &k in ids_in {
        let g = &gl[ix(k)];
        if is_blank_glyph(glyph_text(text, g)) && g.w > 0.0 {
            let mut covered = false;
            for &o in ids_in {
                if o == k {
                    continue;
                }
                let h = &gl[ix(o)];
                if is_blank_glyph(glyph_text(text, h)) {
                    continue;
                }
                let ov = (g.x + g.w).min(h.x + h.w) - g.x.max(h.x);
                if ov > 0.6 * g.w {
                    covered = true;
                    break;
                }
            }
            if covered {
                continue;
            }
        }
        kept.push(k);
    }
    let mut ids0: Vec<u32> = if !kept.is_empty() { kept } else { ids_in.to_vec() };
    let mut rtl: usize;
    {
        let mut r0: usize = 0;
        let mut l0: usize = 0;
        for &k in &ids0 {
            let cp = first_cp(glyph_text(text, &gl[ix(k)]));
            if is_rtl_cp(cp) && !is_mark_cp(cp) {
                r0 += 1;
            }
            if is_ltr_cp(cp) {
                l0 += 1;
            }
        }
        rtl = if r0 > l0 { 1 } else { 0 };
    }
    // a right-to-left line is set from the right: each glyph's RIGHT edge is where the pen put it, and a kerned
    // alef tucked into a ra's tail has its origin right of the ra's ("al-dirasiya" read "al-darisiya")
    if rtl == 1 {
        num::sort_lt(&mut ids0, |l, r| gl[ix(*l)].x + gl[ix(*l)].w < gl[ix(*r)].x + gl[ix(*r)].w);
    }
    // a combining mark sits over its letter: in the visual (left to right) order it goes right after that letter
    // on a left-to-right line and right before it on a right-to-left one, so the logical order is letter, mark
    let mut placed: Vec<u32> = Vec::new();
    {
        let mut marks: Vec<u32> = Vec::new();
        for &k in &ids0 {
            if is_mark_cp(first_cp(glyph_text(text, &gl[ix(k)]))) {
                marks.push(k);
            } else {
                placed.push(k);
            }
        }
        for &m in &marks {
            let mc = gl[ix(m)].x + gl[ix(m)].w / 2.0;
            let mut at: usize = placed.len();
            let mut bd: f32 = 1e9;
            for (j, &b) in placed.iter().enumerate() {
                // (a mark's base is a letter, never a space or a full stop a leaning mark overhangs)
                let bc = first_cp(glyph_text(text, &gl[ix(b)]));
                if is_mark_cp(bc) || !(is_rtl_cp(bc) || is_ltr_cp(bc)) {
                    continue;
                }
                let g = &gl[ix(b)];
                let d: f32 = if mc >= g.x && mc <= g.x + g.w {
                    0.0
                } else {
                    (mc - g.x).abs().min((mc - g.x - g.w).abs())
                };
                if d < bd {
                    bd = d;
                    at = j;
                }
            }
            if at == placed.len() {
                placed.push(m);
            } else if rtl == 1 {
                placed.insert(at, m);
            } else {
                placed.insert(at + 1, m);
            }
        }
    }
    let ids: &[u32] = &placed;
    rtl = 0;
    let mut ltr: usize = 0;
    let mut sizes: f32 = 0.0;
    let mut nb: usize = 0;
    let mut ni: usize = 0;
    let mut nm: usize = 0;
    let mut x0: f32 = 1e9;
    let mut x1: f32 = -1e9;
    let mut base: f32 = 0.0;
    let mut maxsize: f32 = 0.0;
    for &k in ids {
        let g = &gl[ix(k)];
        let cp = first_cp(glyph_text(text, g));
        if is_rtl_cp(cp) {
            rtl += 1;
        }
        if is_ltr_cp(cp) {
            ltr += 1;
        }
        sizes += g.size;
        if g.bold {
            nb += 1;
        }
        if g.italic {
            ni += 1;
        }
        if g.mono {
            nm += 1;
        }
        let gt = glyph_text(text, g);
        if !is_blank_glyph(gt) {
            x0 = x0.min(g.x);
            x1 = x1.max(g.x + g.w);
        }
        if g.size >= maxsize {
            maxsize = g.size;
            base = g.y;
        }
    }
    let size = sizes / num::f32_of_usize(ids.len());
    // the visual order, then the logical order for a right-to-left line
    let mut order: Vec<u32> = ids.to_vec();
    let mut in_ltr: Vec<bool> = Vec::new();
    if rtl > ltr {
        let mut vis: Vec<u32> = Vec::new();
        let mut right: f32 = -1e9;
        let mut pvk: Option<u32> = None;
        // a mark stands over the letter whose extent holds it, set against the letter's own edge: it goes just before
        // that letter in the left-to-right order, and so just after it once the line is turned to read from the right
        // (a damma over the right edge of a letter sorted between that letter and the next, and read on the wrong one)
        let mut ids_re: Vec<u32> = Vec::new();
        {
            let mut base_for: Vec<Option<usize>> = vec![None; ids.len()];
            for (q, &k) in ids.iter().enumerate() {
                base_for[q] = None;
                let g = &gl[ix(k)];
                if !is_mark_cp(first_cp(glyph_text(text, g))) {
                    continue;
                }
                // (the glyph whose left edge the mark stands on -- HarfBuzz anchors a mark at its base's origin)
                let mut best: f32 = 0.35 * g.size;
                for (bq, &bk) in ids.iter().enumerate() {
                    let bg = &gl[ix(bk)];
                    if is_mark_cp(first_cp(glyph_text(text, bg))) {
                        continue;
                    }
                    let dd = (g.x - bg.x).abs();
                    if dd < best {
                        best = dd;
                        base_for[q] = Some(bq);
                    }
                }
            }
            for (q, &k) in ids.iter().enumerate() {
                if is_mark_cp(first_cp(glyph_text(text, &gl[ix(k)]))) && base_for[q].is_some() {
                    continue;
                }
                for (mq, &mk) in ids.iter().enumerate() {
                    if let Some(bq) = base_for[mq] {
                        if bq == q {
                            ids_re.push(mk);
                        }
                    }
                }
                ids_re.push(k);
            }
        }
        for &k in &ids_re {
            let g = &gl[ix(k)];
            let is_mark = is_mark_cp(first_cp(glyph_text(text, g)));
            if let Some(pk) = pvk {
                let pv = &gl[ix(pk)];
                let gap = g.x - right;
                if !is_mark
                    && gap > 0.2 * pv.size.max(g.size)
                    && !is_blank_glyph(glyph_text(text, pv))
                    && !is_blank_glyph(glyph_text(text, g))
                {
                    // the space goes before the marks placed ahead of this letter: they belong to it
                    let mut at = vis.len();
                    while at > 0
                        && vis[at - 1] != SPACE_ITEM
                        && is_mark_cp(first_cp(glyph_text(text, &gl[ix(vis[at - 1])])))
                    {
                        at -= 1;
                    }
                    vis.insert(at, SPACE_ITEM);
                }
            }
            vis.push(k);
            if !is_mark {
                right = right.max(g.x + g.w);
                pvk = Some(k);
            }
        }
        order = vis;
        order.reverse();
        in_ltr = vec![false; order.len()];
        // runs of left-to-right letters and digits inside it read left to right again
        let mut k: usize = 0;
        while k < order.len() {
            let cp = first_cp(item_text(text, gl, order[k]));
            if is_ltr_cp(cp) || is_digit_cp(cp) {
                let mut e = k;
                while e + 1 < order.len() {
                    let c2 = first_cp(item_text(text, gl, order[e + 1]));
                    let strong = is_ltr_cp(c2) || is_digit_cp(c2);
                    let inner = c2 == ch('.') || c2 == ch(',') || c2 == ch('-') || c2 == ch(':') || c2 == ch('/');
                    let c3: u32 = if e + 2 < order.len() { first_cp(item_text(text, gl, order[e + 2])) } else { 0 };
                    if strong || (inner && (is_ltr_cp(c3) || is_digit_cp(c3))) {
                        e += 1;
                    } else if c2 == ch(' ')
                        && e + 2 < order.len()
                        && is_ltr_cp(first_cp(item_text(text, gl, order[e + 2])))
                    {
                        e += 1;
                    } else {
                        break;
                    }
                }
                order[k..e + 1].reverse();
                for flag in in_ltr[k..e + 1].iter_mut() {
                    *flag = true;
                }
                k = e + 1;
            } else {
                k += 1;
            }
        }
    }
    // (a fixed-width face is not code when it sets Japanese or Chinese: MS Gothic and SimSun are monospaced by design)
    let mut cjk_line = false;
    for &k in ids {
        if first_cp(glyph_text(text, &gl[ix(k)])) >= 0x3000 {
            cjk_line = true;
        }
    }
    let mono = nm * 2 > ids.len() && !cjk_line;
    let mut space_gap: f32 = 0.2 * size;
    {
        let mut has_space = false;
        let mut gaps: Vec<f32> = Vec::new();
        for (j, &k) in ids.iter().enumerate() {
            let t0 = glyph_text(text, &gl[ix(k)]);
            if is_blank_glyph(t0) {
                has_space = true;
            }
            if j == 0 {
                continue;
            }
            let pv = &gl[ix(ids[j - 1])];
            if is_blank_glyph(glyph_text(text, pv)) || is_blank_glyph(t0) {
                continue;
            }
            gaps.push(gl[ix(k)].x - (pv.x + pv.w));
        }
        if has_space && gaps.len() >= 3 {
            num::sort_lt(&mut gaps, |l, r| l < r);
            let lg = gaps[gaps.len() / 2];
            if lg > 0.05 * size {
                space_gap = space_gap.max(2.0 * lg + 0.1 * size);
            }
        }
    }
    let mut buf: Vec<u8> = Vec::new();
    let mut prev: Option<Glyph> = None;
    let mut lead_bold: usize = 0;
    let mut all_bold = true;
    for &k in &order {
        if k != SPACE_ITEM && rtl <= ltr {
            let gk = &gl[ix(k)];
            if !is_blank_glyph(glyph_text(text, gk)) {
                if all_bold && !gk.bold && buf.len() >= 3 {
                    // (std.mem.trimLeft of the spaces: the bytes it drops are the leading spaces)
                    let leading = buf.iter().take_while(|&&c| c == b' ').count();
                    lead_bold = trim_space(&buf).len() + leading;
                }
                if !gk.bold {
                    all_bold = false;
                }
            }
        }
        if k == SPACE_ITEM {
            if !buf.is_empty() && buf[buf.len() - 1] != b' ' {
                buf.push(b' ');
            }
            continue;
        }
        let g: Glyph = gl[ix(k)];
        let t = glyph_text(text, &g);
        if rtl > ltr {
            let qi_raw = order.iter().position(|&o| o == k).unwrap_or(0);
            // (a glyph whose text is an ActualText already reads logically: mirroring it would undo that)
            let qi = if g.actual { in_ltr.len() } else { qi_raw };
            let rtl_run = qi < in_ltr.len() && !in_ltr[qi];
            let mirrored: Option<&[u8]> = if rtl_run && t == "\u{00AB}".as_bytes() {
                Some("\u{00BB}".as_bytes())
            } else if rtl_run && t == "\u{00BB}".as_bytes() {
                Some("\u{00AB}".as_bytes())
            } else if rtl_run && t == "\u{2039}".as_bytes() {
                Some("\u{203A}".as_bytes())
            } else if rtl_run && t == "\u{203A}".as_bytes() {
                Some("\u{2039}".as_bytes())
            } else if rtl_run && t.len() == 1 {
                match t[0] {
                    b'(' => Some(")".as_bytes()),
                    b')' => Some("(".as_bytes()),
                    b'[' => Some("]".as_bytes()),
                    b']' => Some("[".as_bytes()),
                    b'{' => Some("}".as_bytes()),
                    b'}' => Some("{".as_bytes()),
                    b'<' => Some(">".as_bytes()),
                    b'>' => Some("<".as_bytes()),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(m) = mirrored {
                buf.extend_from_slice(m);
            } else if !(is_blank_glyph(t) && !buf.is_empty() && buf[buf.len() - 1] == b' ') {
                buf.extend_from_slice(t);
            }
            prev = Some(g);
            continue;
        }
        let g_mark = is_mark_cp(first_cp(t));
        if prev.is_some() && g_mark {
            // (a mark joins its letter: no space before it, and the next gap is measured from the letter)
            buf.extend_from_slice(t);
            continue;
        }
        if let Some(pv) = prev {
            let gap = if rtl > ltr { pv.x - (g.x + g.w) } else { g.x - (pv.x + pv.w) };
            let last_space = !buf.is_empty() && buf[buf.len() - 1] == b' ';
            if mono {
                // code: every missing column is a space (and a gap of less than a column, off the grid, is a second
                //  string placed apart: one space)
                let cw = 0.6 * g.size;
                if gap > 0.2 * g.size {
                    let cols = (gap / cw).round().min(40.0).max(1.0);
                    let n = num::usize_of(f64::from(cols));
                    buf.resize(buf.len() + n, b' ');
                }
            } else if gap > space_gap && !last_space && !(!t.is_empty() && t[0] == b' ') {
                // (between two glyphs of a no-space script a gap is a space only when it is wide: full-width
                //  punctuation and justification open gaps that are not word breaks)
                let cjk = is_no_space_cp(last_cp(&buf)) && is_no_space_cp(first_cp(t));
                // (but a list marker set apart from its text by a visible gap is followed by a space: "１． 価格",
                //  where "（1）網口" set close stays as it is)
                let marker_gap = cjk && gap > 0.2 * g.size && buf.len() <= 12 && {
                    let probe: Vec<u8> = [&buf[..], &b" x"[..]].concat();
                    starts_list_marker(&probe) == buf.len() + 1
                };
                if !cjk || gap > 0.6 * g.size || marker_gap {
                    buf.push(b' ');
                }
            }
        }
        if mono || !(t.len() == 1 && t[0] == b' ' && !buf.is_empty() && buf[buf.len() - 1] == b' ') {
            buf.extend_from_slice(t);
        }
        prev = Some(g);
    }
    let mut trimmed: Vec<u8> = trim_space(&buf).to_vec();
    // a CJK title letter-spaced wide ("御 見 積 書"): single characters of a script without spaces, three or more,
    // each set apart by one space, are one word
    {
        let mut ok = true;
        let mut n: usize = 0;
        let mut singles: usize = 0;
        for tok in trimmed.split(|&c| c == b' ') {
            n += 1;
            let cl = num::seq_len(if !tok.is_empty() { tok[0] } else { 0 }).unwrap_or(0);
            if !tok.is_empty() && cl == tok.len() {
                singles += 1;
            }
            // (a title in large type may keep a word whole among its spaced letters: the spacing is not even)
            if tok.is_empty()
                || !is_no_space_cp(first_cp(tok))
                || (cl != tok.len() && !(size >= 18.0 && trimmed.len() <= 30))
            {
                ok = false;
            }
        }
        if ok && n >= 3 || (ok && n == 2 && singles >= 1 && size >= 18.0 && trimmed.len() <= 30) {
            let mut joined: Vec<u8> = Vec::new();
            for &c in &trimmed {
                if c != b' ' {
                    joined.push(c);
                }
            }
            trimmed = joined;
        }
    }
    // a no-break space is a space here (MuPDF writes every space of an HTML text as one)
    if num::index_of(&trimmed, b"\xC2\xA0").is_some() {
        let mut nbs: Vec<u8> = Vec::new();
        let mut q: usize = 0;
        while q < trimmed.len() {
            if q + 1 < trimmed.len() && trimmed[q] == 0xC2 && trimmed[q + 1] == 0xA0 {
                nbs.push(b' ');
                q += 2;
            } else {
                nbs.push(trimmed[q]);
                q += 1;
            }
        }
        trimmed = nbs;
    }
    if rtl > 0 {
        trimmed = arabic_logical(&trimmed);
    }
    let lead = if lead_bold > 0 && lead_bold < trimmed.len() && nb * 2 <= ids.len() {
        lead_bold.min(trimmed.len())
    } else {
        0
    };
    let mut f = Frag::new(
        page_no,
        x0,
        x1,
        base,
        base - 0.8 * maxsize,
        base + 0.25 * maxsize,
        size,
        nb * 2 > ids.len(),
        mono,
        trimmed,
    );
    f.italic = ni * 2 > ids.len();
    f.lead_bold = lead;
    f
}
