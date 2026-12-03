//! Tables without rules: text aligned in columns, tables grown by their header and totals rows, and tables stacked one
//! on another, ported from pdf.zig lines 4862-5991 at stzlib 9f08c4dec (findAlignedTables, tallTriple,
//! findAlignedTablesIn, isProseLine, startsLower, inNarrowParagraph, isLongProse, colOf, rowNear, bandAbove,
//! growTables, stackTables).
//!
//! Differences of form from the Zig, in the group's report:
//! * a fragment index is a u32, as the Zig keeps it; a row of fragments is an owned `Vec<u32>` where the Zig holds a
//!   slice of its sorted index list (the index list is never changed after, so the rows read the same);
//! * a helper that only reads a slice the Zig passes as `[]T` takes `&[T]` (findAlignedTablesIn's rules, colOf's
//!   columns, the prose tests' fragments), and a struct the Zig passes by value is borrowed;
//! * stackTables reads the two tables it merges through shared borrows and writes the upper one afterwards; the Zig
//!   writes them only right before it leaves both loops, so the order of effects is the same;
//! * two loops of findAlignedTables that never end on a fragment of negative size or set upside down (an OCR line
//!   whose box the caller gave upside down) refuse the call once a pass repeats an earlier one, where the Zig runs on;
//!   on every input where the Zig's loops end, the port reads the same.

use std::collections::HashSet;

use super::doc::eq;
use super::model::{Frag, Rule, TableOut};
use super::num;
use super::order::starts_list_marker;
use super::script::{first_cp, is_no_space_cp, is_section_row};
use super::tables1::{prose_words, word_count};

/// A fragment's `table` while it waits beside a separating rule (the Zig's maxInt(i32) - 1).
const HELD: i32 = i32::MAX - 1;
/// A fragment's `table` while one side of a rule is read (maxInt(i32) - 2).
const OUT_HELD: i32 = i32::MAX - 2;
/// A fragment's `table` while a table cut in two by a gutter is read again (maxInt(i32) - 3).
const OUT_HELD2: i32 = i32::MAX - 3;

/// A fragment index, as the Zig keeps it (u32), to a slice index.
fn ix(k: u32) -> usize {
    usize::try_from(k).expect("pdf: fragment index")
}

/// A slice index to the Zig's u32 fragment index (its @intCast).
fn ix32(k: usize) -> u32 {
    u32::try_from(k).expect("pdf: fragment index")
}

/// A table's index as the i32 a fragment's `table` holds (the Zig's @intCast).
fn tix(k: usize) -> i32 {
    i32::try_from(k).expect("pdf: table index")
}

/// findAlignedTables' inBand: the first separator whose rows hold the fragment's middle.
fn in_band(ss: &[Rule], g: &Frag) -> Option<usize> {
    let cy = (g.y0 + g.y1) / 2.0;
    for (k, r) in ss.iter().enumerate() {
        if cy >= r.y0 && cy <= r.y1 {
            return Some(k);
        }
    }
    None
}

pub fn find_aligned_tables(frags: &mut [Frag], rules: &mut [Rule], tables: &mut Vec<TableOut>) {
    // a vertical rule between two columns of text -- tall, with text close on both sides -- separates them: the
    // text beside it is read for tables one side at a time, so two columns' wrapped lines never pair into rows
    let mut seps: Vec<Rule> = Vec::new();
    for r in rules.iter() {
        if r.x1 - r.x0 > 2.5 || r.y1 - r.y0 < 100.0 {
            continue;
        }
        let x = (r.x0 + r.x1) / 2.0;
        let mut left = false;
        let mut right = false;
        for f in frags.iter() {
            if f.text.is_empty() || f.y1 < r.y0 || f.y0 > r.y1 {
                continue;
            }
            if f.x1 <= x && x - f.x1 < 3.0 * f.size {
                left = true;
            }
            if f.x0 >= x && f.x0 - x < 3.0 * f.size {
                right = true;
            }
        }
        if left && right {
            seps.push(*r);
        }
    }
    // a numbered list of phrases set beside a table with no rule between them (a recipe's steps beside its ingredients):
    // the list's left edge is the boundary, over the rows the list and the table share
    {
        let mut used_y: Vec<f32> = Vec::new();
        for g in frags.iter() {
            if g.table >= 0 || g.text.is_empty() || starts_list_marker(&g.text) == 0 || prose_words(&g.text) < 5 {
                continue;
            }
            // (the run of lines at this edge, one under another: its start, its end, and the steps in it)
            let mut start_y = g.y0;
            let mut moved = true;
            while moved {
                moved = false;
                for h in frags.iter() {
                    if h.table >= 0 || h.text.is_empty() || h.x0 < g.x0 - 2.0 || h.x0 > g.x0 + 3.5 * g.size {
                        continue;
                    }
                    if h.y0 < start_y - 0.1 && start_y - h.y1 <= 1.5 * g.size {
                        start_y = h.y0;
                        moved = true;
                    }
                }
            }
            let mut seen = false;
            for &uy in used_y.iter() {
                if (uy - start_y).abs() < 1.0 {
                    seen = true;
                }
            }
            if seen {
                continue;
            }
            let mut n: usize = 0;
            let y0: f32 = start_y;
            let mut y1: f32 = start_y + 0.5 * g.size; // (inside the first line, whose end the loop then finds)
            // (this port's guard, not the Zig's: a pass depends on y1 alone, so a pass that moves and ends on a y1 an
            //  earlier moving pass ended on repeats forever -- a fragment set upside down, y1 above y0, does it; the
            //  Zig runs on, the port refuses the call. Every input on which the Zig ends reads the same.)
            let mut ends: HashSet<u32> = HashSet::new();
            moved = true;
            while moved {
                moved = false;
                for h in frags.iter() {
                    if h.table >= 0 || h.text.is_empty() || h.x0 < g.x0 - 2.0 || h.x0 > g.x0 + 3.5 * g.size {
                        continue;
                    }
                    if h.y0 > y1 + 0.1 && h.y0 - y1 <= 1.5 * g.size {
                        y1 = h.y1;
                        moved = true;
                    }
                }
                if moved && !ends.insert(y1.to_bits()) {
                    panic!("pdf: the end of a numbered list that never settles");
                }
            }
            y1 = y1.max(g.y1);
            for h in frags.iter() {
                if h.table >= 0
                    || h.text.is_empty()
                    || starts_list_marker(&h.text) == 0
                    || prose_words(&h.text) < 5
                    || (h.x0 - g.x0).abs() > 2.0
                {
                    continue;
                }
                if h.y0 >= y0 - 1.0 && h.y1 <= y1 + 1.0 {
                    n += 1;
                }
            }
            if n < 3 {
                continue;
            }
            used_y.push(start_y);
            let x = g.x0 - 0.8 * g.size;
            // the text of the table beside it: left of the boundary, within the list's rows, and the rows that go on
            let mut lefts: usize = 0;
            let mut grew = true;
            let mut ya = y0;
            let mut yb = y1 + 2.5 * g.size;
            // (this port's guard, as above: a pass depends on ya and yb alone, so a growing pass that ends where an
            //  earlier one ended repeats forever -- a fragment of negative size sets yb below its own foot and does
            //  it; the Zig runs on, the port refuses the call)
            let mut grown: HashSet<(u32, u32)> = HashSet::new();
            while grew {
                grew = false;
                for h in frags.iter() {
                    if h.table >= 0 || h.text.is_empty() || (h.x0 + h.x1) / 2.0 >= x || x - h.x1 > 8.0 * h.size {
                        continue;
                    }
                    if h.y1 > ya - 0.3 * h.size && h.y0 < yb + 0.3 * h.size {
                        if h.y0 < ya - 0.1 {
                            ya = h.y0;
                            grew = true;
                        }
                        if h.y1 > yb {
                            yb = h.y1 + 1.6 * h.size;
                            grew = true;
                        }
                    }
                }
                if grew && !grown.insert((ya.to_bits(), yb.to_bits())) {
                    panic!("pdf: the rows beside a numbered list that never settle");
                }
            }
            // (the table beside the list: three rows or more of two cells or more -- a column of plain text is not one)
            let mut multi: usize = 0;
            for (hk, h) in frags.iter().enumerate() {
                if h.table >= 0 || h.text.is_empty() || (h.x0 + h.x1) / 2.0 >= x || h.y0 < ya - 1.0 || h.y1 > yb {
                    continue;
                }
                lefts += 1;
                // (counted once per row: at its leftmost cell)
                let mut first = true;
                let mut other = false;
                for (ok_, o) in frags.iter().enumerate() {
                    if ok_ == hk
                        || o.table >= 0
                        || o.text.is_empty()
                        || (o.x0 + o.x1) / 2.0 >= x
                        || (o.base - h.base).abs() > 0.3 * h.size
                    {
                        continue;
                    }
                    other = true;
                    if o.x0 < h.x0 {
                        first = false;
                    }
                }
                if first && other {
                    multi += 1;
                }
            }
            // (a clean boundary: no line of the region crosses it)
            // (and the right side holds nothing but the list: every line there starts at the list's own edge)
            let mut crossing = false;
            for h in frags.iter() {
                if h.table >= 0 || h.text.is_empty() || h.y0 < ya - 1.0 || h.y1 > yb {
                    continue;
                }
                if h.x0 < x && h.x1 > x {
                    crossing = true;
                }
                if h.x0 >= x && (h.x0 < g.x0 - 2.0 || h.x0 > g.x0 + 3.5 * g.size) {
                    crossing = true;
                }
            }
            if lefts >= 4 && multi >= 3 && !crossing && yb - ya <= (y1 - y0) + 6.0 * g.size {
                seps.push(Rule { x0: x, x1: x, y0: ya, y1: yb });
            }
        }
    }
    let gutter_start = seps.len();
    // a page set in two text columns: the gutter between them bounds the tables in each (a journal's Table 1 in the left
    // column and Table 2 in the right), over the rows from the nearest line that crosses it above to the nearest below
    {
        #[derive(Clone, Copy)]
        struct Cl {
            x0: f32,
            n: usize,
            maxx1: f32,
            miny: f32,
            maxy: f32,
        }
        let mut cls: Vec<Cl> = Vec::new();
        let mut pw: f32 = 0.0;
        let mut ph: f32 = 0.0;
        for f in frags.iter() {
            pw = pw.max(f.x1);
            ph = ph.max(f.y1);
        }
        for f in frags.iter() {
            if f.table >= 0 || f.text.is_empty() {
                continue;
            }
            if f.x1 - f.x0 < 0.18 * pw || word_count(&f.text) < 5 {
                continue;
            }
            // (not the running header or footer: it spans the gutter)
            if f.y0 < 0.08 * ph || f.y1 > 0.93 * ph {
                continue;
            }
            let mut hit = false;
            for c in cls.iter_mut() {
                if (c.x0 - f.x0).abs() <= 2.0 {
                    c.n += 1;
                    c.maxx1 = c.maxx1.max(f.x1);
                    c.miny = c.miny.min(f.y0);
                    c.maxy = c.maxy.max(f.y1);
                    hit = true;
                }
            }
            if !hit {
                cls.push(Cl { x0: f.x0, n: 1, maxx1: f.x1, miny: f.y0, maxy: f.y1 });
            }
        }
        let mut ai: Option<usize> = None;
        for (k, c) in cls.iter().enumerate() {
            if c.n >= 8 {
                let better = match ai {
                    None => true,
                    Some(a) => c.x0 < cls[a].x0,
                };
                if better {
                    ai = Some(k);
                }
            }
        }
        if let Some(ak) = ai {
            let ca = cls[ak];
            for cb in cls.iter() {
                if cb.n < 8 || cb.x0 < ca.maxx1 + 6.0 || cb.x0 - ca.x0 < 0.25 * pw {
                    continue;
                }
                let gx = (ca.maxx1 + cb.x0) / 2.0;
                let top = ca.miny.min(cb.miny);
                let bot = ca.maxy.max(cb.maxy);
                // (the two columns run side by side down the page: their lines overlap over most of their length --
                //  a short column of news beside a long one with a table under it is not a two-column page)
                if (ca.maxy.min(cb.maxy) - ca.miny.max(cb.miny)) < 0.45 * (bot - top) {
                    continue;
                }
                let mut ya: f32 = 0.0;
                let mut yb: f32 = 1e9;
                let mut inside = false;
                for f in frags.iter() {
                    // (the gutter band itself is empty: a cell standing in it belongs to a table across both columns)
                    if f.table >= 0 || f.text.is_empty() || !(f.x1 > ca.maxx1 + 1.0 && f.x0 < cb.x0 - 1.0) {
                        continue;
                    }
                    if f.y1 <= top + 0.5 {
                        ya = ya.max(f.y1);
                    } else if f.y0 >= bot - 0.5 {
                        yb = yb.min(f.y0);
                    } else {
                        inside = true;
                    }
                }
                if !inside {
                    seps.push(Rule { x0: gx, x1: gx, y0: ya, y1: yb });
                    break;
                }
            }
        }
    }
    if seps.is_empty() {
        find_aligned_tables_in(frags, rules, -1e9, 1e9, tables);
        return;
    }
    for f in frags.iter_mut() {
        if f.table < 0 && in_band(&seps, f).is_some() {
            f.table = HELD;
        }
    }
    find_aligned_tables_in(frags, rules, -1e9, 1e9, tables);
    for (si, sr) in seps.iter().enumerate() {
        let x = (sr.x0 + sr.x1) / 2.0;
        let n0 = tables.len();
        for left_side in [true, false] {
            // (only that side's text beside the rule: everything else free is held out of this reading)
            for f in frags.iter_mut() {
                if f.table < 0 {
                    f.table = OUT_HELD;
                }
            }
            for f in frags.iter_mut() {
                if f.table != HELD {
                    continue;
                }
                let cx = (f.x0 + f.x1) / 2.0;
                if in_band(&seps, f).unwrap_or(99999) == si && (cx < x) == left_side {
                    f.table = -1;
                }
            }
            find_aligned_tables_in(frags, rules, -1e9, 1e9, tables);
            for f in frags.iter_mut() {
                if f.table < 0 && in_band(&seps, f).is_some() {
                    f.table = HELD;
                }
                if f.table < 0 || f.table == OUT_HELD {
                    f.table = -1;
                }
            }
        }
        // a gutter that cut ONE table in two: the halves are the same rows (same top, same foot, as many rows), so the
        // gutter fell between two of its columns -- the text of both is read again as one
        if si >= gutter_start && tables.len() == n0 + 2 {
            let cut = {
                let t1 = &tables[n0];
                let t2 = &tables[n0 + 1];
                ((t1.y0 - t2.y0).abs() < 2.0 && (t1.y1 - t2.y1).abs() < 2.0 && t1.rows.len() == t2.rows.len())
                    || ((t1.y1 - t2.y1).abs() < 2.5 && (t1.y0 - t2.y0).abs() < 30.0)
            };
            if cut {
                let mut rel: Vec<u32> = Vec::new();
                let a0 = tix(n0);
                let a1 = tix(n0 + 1);
                for (fk, f) in frags.iter_mut().enumerate() {
                    if f.table == a0 || f.table == a1 {
                        f.table = -1;
                        rel.push(ix32(fk));
                    }
                }
                tables[n0].rows = Vec::new();
                tables[n0 + 1].rows = Vec::new();
                // (the whole band is read again, the lines of a two-level header with the rest -- as one pass would have)
                for (fk, f) in frags.iter_mut().enumerate() {
                    if f.table < 0 && !rel.contains(&ix32(fk)) && in_band(&seps, f).unwrap_or(99999) != si {
                        f.table = OUT_HELD2;
                    }
                }
                find_aligned_tables_in(frags, rules, -1e9, 1e9, tables);
                for f in frags.iter_mut() {
                    if f.table == OUT_HELD2 {
                        f.table = -1;
                    }
                }
            }
        }
    }
    for f in frags.iter_mut() {
        if f.table == HELD {
            f.table = -1;
        }
    }
}

/// Three baseline rows that are one table row: the lines of one or more two-line cells above and below, and one-line
/// cells centred between them in other columns
pub fn tall_triple(frags: &[Frag], rows: &[Vec<u32>], q: usize) -> bool {
    if !(q + 2 < rows.len()
        && !rows[q].is_empty()
        && rows[q].len() == rows[q + 2].len()
        && rows[q].len() <= 3
        && !rows[q + 1].is_empty())
    {
        return false;
    }
    let mid = &rows[q + 1];
    // (the two rows are as long: checked above, as the Zig's two-object loop requires)
    for (&uk, &dk) in rows[q].iter().zip(rows[q + 2].iter()) {
        let up = &frags[ix(uk)];
        let dn = &frags[ix(dk)];
        // (a body cell: a two-line HEADER cell is gathered by the header band, and merged here it joined the
        //  table above)
        if !((up.x0 - dn.x0).abs() <= 1.0
            && dn.base - up.base <= 1.6 * up.size
            && (up.size - dn.size).abs() <= 0.05 * up.size
            && !up.bold
            && !dn.bold)
        {
            return false;
        }
        for &mk in mid.iter() {
            let g = &frags[ix(mk)];
            if !(g.base > up.base + 0.2 * up.size && g.base < dn.base - 0.2 * up.size) {
                return false;
            }
            if g.x1 > up.x0.min(dn.x0) - 1.0 && g.x0 < up.x1.max(dn.x1) + 1.0 {
                return false; // not in a tall cell's column
            }
        }
    }
    true
}

pub fn find_aligned_tables_in(frags: &mut [Frag], rules: &[Rule], lane0: f32, lane1: f32, tables: &mut Vec<TableOut>) {
    // rows: fragments outside any table, grouped by baseline
    let mut idx: Vec<u32> = Vec::new();
    for (k, f) in frags.iter().enumerate() {
        let cxm = (f.x0 + f.x1) / 2.0;
        // (a line with a bullet drawn before it is a list item, never a table cell: a list beside a table joined it)
        if f.table < 0 && !f.text.is_empty() && cxm >= lane0 && cxm < lane1 && !f.bullet && !is_prose_line(frags, f) {
            idx.push(ix32(k));
        }
    }
    if idx.len() < 6 {
        return;
    }
    // (ByBase)
    num::sort_lt(&mut idx, |l, r| {
        let (fl, fr) = (&frags[ix(*l)], &frags[ix(*r)]);
        if (fl.base - fr.base).abs() > 0.5 {
            return fl.base < fr.base;
        }
        fl.x0 < fr.x0
    });
    let mut rows: Vec<Vec<u32>> = Vec::new();
    {
        let mut st: usize = 0;
        let mut k: usize = 1;
        while k <= idx.len() {
            if k == idx.len()
                || (frags[ix(idx[k])].base - frags[ix(idx[st])].base).abs() > 0.3 * frags[ix(idx[st])].size
            {
                rows.push(idx[st..k].to_vec());
                st = k;
            }
            k += 1;
        }
    }
    // a cell spanning two rows, centred between them ("101동" over its two lifts): a one-cell line on a baseline
    // midway between two fuller rows, in a column both leave empty, belongs to both rows and repeats in each
    {
        let mut spanned: Vec<Vec<u32>> = Vec::new();
        let mut q: usize = 0;
        while q < rows.len() {
            let lone = &rows[q];
            if lone.len() == 1
                && q > 0
                && q + 1 < rows.len()
                && rows[q - 1].len() >= 2
                && rows[q + 1].len() >= 2
                && !spanned.is_empty()
            {
                let g = &frags[ix(lone[0])];
                let up = &rows[q - 1];
                let dn = &rows[q + 1];
                let ub = frags[ix(up[0])].base;
                let db = frags[ix(dn[0])].base;
                // (a short label in the first column, left of every cell of both rows, and the two rows cells of one
                //  table: as many, column by column)
                let mut ok = (g.base - (ub + db) / 2.0).abs() <= 0.3 * g.size
                    && db - ub <= 3.2 * g.size
                    && prose_words(&g.text) <= 4
                    && up.len() == dn.len();
                for &k in up.iter() {
                    if frags[ix(k)].x0 < g.x1 + 1.0 {
                        ok = false;
                    }
                }
                for &k in dn.iter() {
                    if frags[ix(k)].x0 < g.x1 + 1.0 {
                        ok = false;
                    }
                }
                if ok {
                    for (&uk, &dk) in up.iter().zip(dn.iter()) {
                        let (fu, fd) = (&frags[ix(uk)], &frags[ix(dk)]);
                        if (fu.x0 - fd.x0).abs() > 2.0
                            && (fu.x1 - fd.x1).abs() > 2.0
                            && ((fu.x0 + fu.x1) - (fd.x0 + fd.x1)).abs() > 4.0
                        {
                            ok = false;
                        }
                    }
                }
                if ok {
                    let last = spanned.len() - 1;
                    // (last in the row: a row's first cell stands for its baseline)
                    spanned[last].push(lone[0]);
                    let mut r2 = dn.clone();
                    r2.push(lone[0]);
                    spanned.push(r2);
                    q += 2;
                    continue;
                }
            }
            spanned.push(lone.clone());
            q += 1;
        }
        rows = spanned;
    }
    // a cell of two lines beside cells of one, centred in their row (the default): the one-line cells sit on a
    // baseline BETWEEN the two lines of the tall cell -- three baseline rows that are one table row
    {
        let mut merged_rows: Vec<Vec<u32>> = Vec::new();
        let mut q: usize = 0;
        while q < rows.len() {
            // (several tall cells too -- "Removal of the old deck / Dépose de l'ancien tablier" beside "Closed /
            //  Fermée" -- their lines paired column by column)
            //  (with several tall cells, only where the shape repeats in the next or previous three lines, as a
            //  table's rows do -- a single coincidence across two page columns merged a letterhead into a table)
            if tall_triple(frags, &rows, q) {
                let mid = &rows[q + 1];
                let ok = rows[q].len() == 1
                    || (q + 5 < rows.len() && tall_triple(frags, &rows, q + 3))
                    || (q >= 3 && tall_triple(frags, &rows, q - 3));
                if ok {
                    let nu = rows[q].len();
                    let mut row: Vec<u32> = Vec::with_capacity(mid.len() + 2 * nu);
                    row.extend_from_slice(&rows[q]);
                    row.extend_from_slice(mid);
                    row.extend_from_slice(&rows[q + 2]);
                    // cells in their column order; the tall cell's two lines stay top to bottom
                    // (ByX2)
                    num::sort_lt(&mut row, |l, rr| {
                        let (fl, fr) = (&frags[ix(*l)], &frags[ix(*rr)]);
                        if (fl.x0 - fr.x0).abs() > 1.0 {
                            return fl.x0 < fr.x0;
                        }
                        fl.base < fr.base
                    });
                    merged_rows.push(row);
                    q += 3;
                    continue;
                }
            }
            merged_rows.push(rows[q].clone());
            q += 1;
        }
        rows = merged_rows;
    }
    let mut r: usize = 0;
    while r < rows.len() {
        if rows[r].len() < 2 {
            r += 1;
            continue;
        }
        // grow a run of multi-cell rows close below one another
        let mut e = r + 1;
        while e < rows.len() {
            let pf = &frags[ix(rows[e - 1][0])];
            let cf = &frags[ix(rows[e][0])];
            if cf.base - pf.base > 3.2 * pf.size {
                break;
            }
            if (cf.size - pf.size).abs() > 0.05 * pf.size {
                break;
            }
            // a key/value panel of two cells a row, then a row of four or more set further off: the next table's header
            if e >= r + 3
                && rows[e].len() >= 4
                && rows[e - 1].len() == 2
                && rows[e - 2].len() == 2
                && rows[e - 3].len() == 2
                && pf.base - frags[ix(rows[e - 2][0])].base >= 1.2 * pf.size
                && cf.base - pf.base > 1.3 * (pf.base - frags[ix(rows[e - 2][0])].base)
            {
                break;
            }
            if rows[e].len() >= 2 {
                e += 1;
                continue;
            }
            // (a wrapped one-cell line in general was tried as part of the run: it pulled prose into tables -- off;
            //  but the second line of a top-aligned cell is in: one line under its row, at the left edge of one of
            //  that row's cells, the next row holding cells again -- an invoice's item under its title)
            {
                let mut last_multi: usize = e - 1;
                while last_multi > r && rows[last_multi].len() < 2 {
                    last_multi -= 1;
                }
                let g = &frags[ix(rows[e][0])];
                let pr = &frags[ix(rows[e - 1][0])];
                let mut at_cell = false;
                let mut at_last = true; // (the cell it continues is the row's last, a description: those wrap at looser leading)
                for &k in rows[last_multi].iter() {
                    if (frags[ix(k)].x0 - g.x0).abs() <= 2.0 {
                        at_cell = true;
                    }
                    if frags[ix(k)].x0 > g.x0 + 2.0 {
                        at_last = false;
                    }
                }
                // (and no ladder of rules down the rows: a ruled table's wrapped cells are the ladder's to read -- the
                //  header's single rule is no ladder)
                {
                    let mut ys3: [f32; 2] = [0.0; 2];
                    let mut ny: usize = 0;
                    let top = frags[ix(rows[r][0])].y0 - 3.0;
                    for rr in rules.iter() {
                        if rr.y1 - rr.y0 > 2.5
                            || rr.x1 - rr.x0 <= 20.0
                            || rr.y0 < top
                            || rr.y0 > top + 20.0 * g.size
                            || rr.x0 > g.x1
                            || rr.x1 < g.x0
                        {
                            continue;
                        }
                        let mut seen = false;
                        for &yy in ys3[0..ny].iter() {
                            if (yy - rr.y0).abs() < 3.0 {
                                seen = true;
                            }
                        }
                        if !seen && ny < 2 {
                            ys3[ny] = rr.y0;
                            ny += 1;
                        }
                    }
                    if ny >= 2 {
                        at_last = false;
                    }
                }
                let next_cells = e + 1 < rows.len() && rows[e + 1].len() >= 2;
                if at_cell
                    && g.base - pr.base <= (if at_last { 1.5_f32 } else { 1.35_f32 }) * g.size
                    && (next_cells || e + 1 == rows.len() || rows[e + 1].len() < 2)
                    && e - last_multi <= 2
                    && !is_prose_line(frags, g)
                {
                    if next_cells {
                        e += 1;
                        continue;
                    }
                }
            }
            break;
        }
        let run: &[Vec<u32>] = &rows[r..e];
        if run.len() < 3 {
            r = e;
            continue;
        }
        // the cells must be short
        let mut nf: usize = 0;
        let mut short: usize = 0;
        let short_words: usize = 3;
        for row in run.iter() {
            if row.len() < 2 {
                continue;
            }
            for &k in row.iter() {
                nf += 1;
                if word_count(&frags[ix(k)].text) <= short_words {
                    short += 1; // (five words was tried: it let short prose in)
                }
            }
        }
        // a key/value table: every row exactly a short label (four words or fewer) and its value (fifteen or
        // fewer), the labels in one column -- the values may be phrases
        // (likewise a table of short cells whose LAST column holds descriptions: every row as wide, the other cells
        //  four words or fewer)
        let mut keyval = run.len() >= 3;
        {
            let mut lx: f32 = -1e9;
            let w0 = run[0].len();
            for row_in in run.iter() {
                if row_in.len() == 1 {
                    continue; // (a value's wrapped second line, joined to its cell later)
                }
                if row_in.len() != w0 || w0 < 2 || w0 > 4 {
                    keyval = false;
                    break;
                }
                // (the row's cells left to right: a label in another face sits a point off its value's baseline,
                //  and the row lists it second)
                let mut row = row_in.clone();
                // (ByX0)
                num::sort_lt(&mut row, |l2, r2| frags[ix(*l2)].x0 < frags[ix(*r2)].x0);
                let l = &frags[ix(row[0])];
                let v = &frags[ix(row[w0 - 1])];
                // (a list set in two columns is not one: its items carry bullets)
                if word_count(&v.text) > 15 || l.bullet || v.bullet {
                    keyval = false;
                }
                for (ci, &kc) in row[0..w0 - 1].iter().enumerate() {
                    if word_count(&frags[ix(kc)].text) > 4 {
                        keyval = false;
                    }
                    if frags[ix(row[ci + 1])].x0 <= frags[ix(kc)].x1 {
                        keyval = false;
                    }
                }
                if lx > -1e8 && (l.x0 - lx).abs() > 1.0 * l.size {
                    keyval = false;
                }
                lx = l.x0;
            }
        }
        if short * 10 < nf * 7 && !keyval {
            r = e;
            continue;
        }
        // (a first column of list markers -- "1-", "(a)", "※" set apart by a hanging indent -- is a list)
        {
            // (only the list's own shape: two columns, the second running text of four words or more on
            //  average -- a table whose first column numbers its rows ("1.1", "2.") is still a table)
            let mut nm: usize = 0;
            let mut n0: usize = 0;
            let mut words2: usize = 0;
            let mut two_col = true;
            for row in run.iter() {
                if row.len() < 2 {
                    continue;
                }
                if row.len() != 2 {
                    two_col = false;
                }
                // (a script written without spaces: a word is about three characters)
                let lt = &frags[ix(row[row.len() - 1])].text;
                let mut pwn = prose_words(lt);
                if is_no_space_cp(first_cp(lt)) {
                    pwn = pwn.max(num::cp_count(lt).unwrap_or(0) / 3);
                }
                words2 += pwn;
            }
            for row in run.iter() {
                if row.len() < 2 || !two_col {
                    continue;
                }
                n0 += 1;
                let mt = &frags[ix(row[0])].text;
                if mt.len() <= 12 {
                    let mut probe: Vec<u8> = mt.clone();
                    probe.extend_from_slice(b" x");
                    if starts_list_marker(&probe) == mt.len() + 1 {
                        nm += 1;
                    }
                }
            }
            if n0 >= 2 && nm * 10 >= n0 * 8 && words2 >= 4 * n0 {
                r = e;
                continue;
            }
        }
        // columns: the x bands covered by the run's fragments -- except a cell that SPANS columns (a "Subtotal"
        // label over two of them): one that two cells of ONE other row both overlap
        let mut spans: Vec<[f32; 2]> = Vec::new();
        for (ri, row) in run.iter().enumerate() {
            for &k in row.iter() {
                let f = &frags[ix(k)];
                let mut spanning = false;
                for (rj, row2) in run.iter().enumerate() {
                    if rj == ri {
                        continue;
                    }
                    let mut under: usize = 0;
                    for &k2 in row2.iter() {
                        let g = &frags[ix(k2)];
                        if g.x1 > f.x0 + 1.0 && g.x0 < f.x1 - 1.0 {
                            under += 1;
                        }
                    }
                    if under >= 2 {
                        spanning = true;
                        break;
                    }
                }
                if spanning {
                    continue;
                }
                spans.push([f.x0, f.x1]);
            }
        }
        // (BySpan)
        num::sort_lt(&mut spans, |l, rr| l[0] < rr[0]);
        let mut cols: Vec<[f32; 2]> = Vec::new();
        for sp in spans.iter() {
            if !cols.is_empty() && sp[0] < cols[cols.len() - 1][1] {
                let last = cols.len() - 1;
                cols[last][1] = cols[last][1].max(sp[1]);
            } else {
                cols.push(*sp);
            }
        }
        // a band that only ONE row of a longer run fills is not a column: a header cell centred over
        // right-aligned figures overlaps none of them; its cells go to the nearest band
        if run.len() >= 4 && cols.len() > 2 {
            let mut kept_cols: Vec<[f32; 2]> = Vec::new();
            let fsz = frags[ix(run[0][0])].size;
            // which bands hold data (a row below the header)
            let mut has_data: Vec<bool> = vec![false; cols.len()];
            for (ci, c) in cols.iter().enumerate() {
                has_data[ci] = false;
                for row in run[1..].iter() {
                    for &k in row.iter() {
                        let mx = (frags[ix(k)].x0 + frags[ix(k)].x1) / 2.0;
                        if mx >= c[0] && mx <= c[1] {
                            has_data[ci] = true;
                        }
                    }
                }
            }
            for (ci, c) in cols.iter().enumerate() {
                // a header-only band right beside a band of figures is that column's header, set off-centre;
                // over an empty column (no figures on this page) it is a column of its own
                let mut beside = false;
                for (cj, c2) in cols.iter().enumerate() {
                    if cj == ci || !has_data[cj] {
                        continue;
                    }
                    let gap = (c2[0] - c[1]).max(c[0] - c2[1]);
                    if gap < 1.5 * fsz {
                        beside = true;
                    }
                }
                if !beside {
                    kept_cols.push(*c);
                    continue;
                }
                let mut nrows: usize = 0;
                let mut data_rows: usize = 0;
                for (ri, row) in run.iter().enumerate() {
                    for &k in row.iter() {
                        let mx = (frags[ix(k)].x0 + frags[ix(k)].x1) / 2.0;
                        if mx >= c[0] && mx <= c[1] {
                            nrows += 1;
                            if ri > 0 {
                                data_rows += 1;
                            }
                            break;
                        }
                    }
                }
                // (only the HEADER row's lonely bands: a sparse column of figures filled once is a real column)
                if nrows >= 2 || data_rows > 0 {
                    kept_cols.push(*c);
                }
            }
            if kept_cols.len() >= 2 {
                cols = kept_cols;
            }
        }
        if cols.len() < 2 {
            r = e;
            continue;
        }
        // every row must use at least two of the columns
        let mut ok = true;
        for row in run.iter() {
            if row.len() < 2 {
                continue;
            }
            // (cells placed as they will be: a spanning cell's centre may fall between two bands)
            let c0 = col_of(&cols, (frags[ix(row[0])].x0 + frags[ix(row[0])].x1) / 2.0);
            let mut two = false;
            for &k in row[1..].iter() {
                if col_of(&cols, (frags[ix(k)].x0 + frags[ix(k)].x1) / 2.0) != c0 {
                    two = true;
                }
            }
            if !two {
                ok = false;
            }
        }
        if !ok {
            r = e;
            continue;
        }
        let nc = cols.len();
        let mut grid: Vec<Vec<Vec<u8>>> = Vec::with_capacity(run.len());
        let mut bx0: f32 = 1e9;
        let mut by0: f32 = 1e9;
        let mut bx1: f32 = -1e9;
        let mut by1: f32 = -1e9;
        let mut size: f32 = 0.0;
        for row in run.iter() {
            let mut cells: Vec<Vec<u8>> = vec![Vec::new(); nc];
            for &k in row.iter() {
                let f = &mut frags[ix(k)];
                let mx = (f.x0 + f.x1) / 2.0;
                let ci: usize = col_of(&cols, mx);
                if !cells[ci].is_empty() {
                    cells[ci].push(b' ');
                }
                cells[ci].extend_from_slice(&f.text);
                f.table = tix(tables.len());
                bx0 = bx0.min(f.x0);
                by0 = by0.min(f.y0);
                bx1 = bx1.max(f.x1);
                by1 = by1.max(f.y1);
                size = size.max(f.size);
            }
            grid.push(cells);
        }
        // a wrapped line joins the cell above it, in its column -- a one-cell line, and also a line of several
        // cells set at LINE pitch under its row where the run's rows are set further apart (top-aligned cells of
        // two lines: their second lines are not a row of their own)
        let mut med_pitch: f32 = 0.0;
        {
            let mut pitches: Vec<f32> = Vec::new();
            for (ri, row) in run.iter().enumerate().skip(1) {
                if row.len() < 2 || run[ri - 1].len() < 2 {
                    continue;
                }
                pitches.push(frags[ix(row[0])].base - frags[ix(run[ri - 1][0])].base);
            }
            if pitches.len() >= 2 {
                num::sort_lt(&mut pitches, |l, rr| l < rr);
                med_pitch = pitches[pitches.len() / 2];
            }
        }
        let mut kept: Vec<Vec<Vec<u8>>> = Vec::new();
        for (ri, row) in run.iter().enumerate() {
            let mut wrapped = row.len() < 2;
            if !wrapped && ri > 0 && med_pitch > 0.0 {
                let pitch = frags[ix(row[0])].base - frags[ix(run[ri - 1][0])].base;
                let sz = frags[ix(row[0])].size;
                // (and its first column empty: the row's label fits one line while its values wrap)
                // (not under a cell spanning two columns: that is a two-level header, "Priority" over its parts)
                let mut spans_above = false;
                for &kk in run[ri - 1].iter() {
                    let mut ncol: usize = 0;
                    for c in cols.iter() {
                        if frags[ix(kk)].x0 < c[1] - 1.0 && frags[ix(kk)].x1 > c[0] + 1.0 {
                            ncol += 1;
                        }
                    }
                    if ncol >= 2 {
                        spans_above = true;
                    }
                }
                // (nor into the run's FIRST row: a header's second row is a two-level header as often as a wrap)
                if pitch < 0.8 * med_pitch && pitch <= 1.35 * sz && grid[ri][0].is_empty() && !spans_above && ri >= 2 {
                    wrapped = true;
                }
            }
            if !wrapped || kept.is_empty() {
                // (the grid's row is read no more: the Zig shares it with `kept`)
                kept.push(std::mem::take(&mut grid[ri]));
                continue;
            }
            let last = kept.len() - 1;
            for j in 0..nc {
                if grid[ri][j].is_empty() {
                    continue;
                }
                if kept[last][j].is_empty() {
                    kept[last][j] = grid[ri][j].clone();
                } else {
                    kept[last][j].push(b' ');
                    kept[last][j].extend_from_slice(&grid[ri][j]);
                }
            }
        }
        tables.push(TableOut { x0: bx0, y0: by0, x1: bx1, y1: by1, rows: kept, size, cols, ruled: false });
        r = e;
    }
}

/// A line of running prose: ten words or more over at least 35 per cent of the text width. It is never a cell
/// of a borderless table, even when it shares a baseline with one in the next column.
pub fn is_prose_line(frags: &[Frag], f: &Frag) -> bool {
    if is_long_prose(frags, f) {
        return true;
    }
    if in_narrow_paragraph(frags, f) {
        return true;
    }
    // the last line of a paragraph: right under a long prose line that starts where it starts
    for o in frags.iter() {
        if o.text.is_empty() {
            continue;
        }
        if (o.x0 - f.x0).abs() < 2.0
            && o.y1 <= f.y0 + 1.0
            && f.y0 - o.y1 < 0.8 * f.size
            && (is_long_prose(frags, o) || in_narrow_paragraph(frags, o))
        {
            return true;
        }
    }
    false
}

pub fn starts_lower(t: &[u8]) -> bool {
    let mut it = match num::cps(t) {
        Some(it) => it,
        None => return false,
    };
    let c = match it.next() {
        Some(c) => c,
        None => return false,
    };
    if c < 0x80 {
        return u8::try_from(c).expect("pdf: an ASCII code point").is_ascii_lowercase();
    }
    // (a lower-case letter of Latin, Greek or Cyrillic: its upper-case form differs)
    (c >= 0xDF && c <= 0xFF && c != 0xF7) || (c >= 0x3B1 && c <= 0x3C9) || (c >= 0x430 && c <= 0x45F)
}

pub fn in_narrow_paragraph(frags: &[Frag], f: &Frag) -> bool {
    // a line of a narrow paragraph -- a column beside a floated table: three lines or more of five words or more,
    // one under the other from the same left edge, set at the leading of a paragraph (a table's rows carry
    // padding) and running on from line to line (a line starting in lower case continues a sentence; a table's
    // next row starts an item of its own)
    if prose_words(&f.text) >= 5 {
        let mut above: Option<&Frag> = Some(f);
        let mut below: Option<&Frag> = Some(f);
        let mut n: usize = 1;
        let mut runs_on: usize = 0;
        let mut step: usize = 0;
        while step < 2 {
            let mut na: Option<&Frag> = None;
            let mut nbl: Option<&Frag> = None;
            for o in frags.iter() {
                if o.text.is_empty() || prose_words(&o.text) < 5 {
                    continue;
                }
                // (the same left edge -- or a first line indented, up to two and a half ems, over the lines below)
                if let Some(u) = above {
                    if o.y1 <= u.y0 + 1.0
                        && u.y0 - o.y1 < 0.45 * f.size
                        && ((o.x0 - u.x0).abs() < 2.0 || (o.x0 > u.x0 && o.x0 - u.x0 <= 2.5 * f.size))
                    {
                        na = Some(o);
                    }
                }
                if let Some(d) = below {
                    if o.y0 >= d.y1 - 1.0
                        && o.y0 - d.y1 < 0.45 * f.size
                        && ((o.x0 - d.x0).abs() < 2.0 || (d.x0 > o.x0 && d.x0 - o.x0 <= 2.5 * f.size))
                    {
                        nbl = Some(o);
                    }
                }
            }
            if na.is_some() {
                n += 1;
                if let Some(u) = above {
                    if starts_lower(&u.text) {
                        runs_on += 1;
                    }
                }
            }
            if let Some(d) = nbl {
                n += 1;
                if starts_lower(&d.text) {
                    runs_on += 1;
                }
            }
            above = na;
            below = nbl;
            step += 1;
        }
        if n >= 3 && runs_on >= 1 {
            return true;
        }
    }
    false
}

pub fn is_long_prose(frags: &[Frag], f: &Frag) -> bool {
    if word_count(&f.text) < 10 {
        return false;
    }
    let mut minx: f32 = 1e9;
    let mut maxx: f32 = -1e9;
    for o in frags.iter() {
        if o.text.is_empty() {
            continue;
        }
        minx = minx.min(o.x0);
        maxx = maxx.max(o.x1);
    }
    f.x1 - f.x0 >= 0.35 * (maxx - minx)
}

pub fn col_of(cols: &[[f32; 2]], x: f32) -> usize {
    let mut best: usize = 0;
    let mut bd: f32 = 1e9;
    for (j, c) in cols.iter().enumerate() {
        if x >= c[0] && x <= c[1] {
            return j;
        }
        let dd = (x - c[0]).abs().min((x - c[1]).abs());
        if dd < bd {
            bd = dd;
            best = j;
        }
    }
    best
}

/// The free fragments of one row (one baseline) inside a table's x range, nearest to y going up (dir -1) or down.
pub fn row_near(frags: &[Frag], t: &TableOut, dir: i32) -> Vec<u32> {
    let mut bestb: f32 = if dir < 0 { -1e9 } else { 1e9 };
    for f in frags.iter() {
        if f.table >= 0 || f.text.is_empty() {
            continue;
        }
        let cm = (f.x0 + f.x1) / 2.0;
        if cm < t.x0 - 5.0 || cm > t.x1 + 5.0 {
            continue;
        }
        if dir < 0 && f.y1 <= t.y0 + 1.0 && f.base > bestb {
            bestb = f.base;
        }
        if dir > 0 && f.y0 >= t.y1 - 1.0 && f.base < bestb {
            bestb = f.base;
        }
    }
    let mut out: Vec<u32> = Vec::new();
    if bestb.abs() > 1e8 {
        return out;
    }
    for (k, f) in frags.iter().enumerate() {
        if f.table >= 0 || f.text.is_empty() {
            continue;
        }
        let cm = (f.x0 + f.x1) / 2.0;
        if cm < t.x0 - 5.0 || cm > t.x1 + 5.0 {
            continue;
        }
        if (f.base - bestb).abs() < 0.3 * f.size {
            out.push(ix32(k));
        }
    }
    // (ByX)
    num::sort_lt(&mut out, |l, r| frags[ix(*l)].x0 < frags[ix(*r)].x0);
    out
}

/// The free fragments just above `edge` inside a table's x range: the nearest line, and the lines stacked right
/// above it (a header cell wrapped onto several lines), up to three lines.
pub fn band_above(frags: &[Frag], t: &TableOut, edge: f32) -> Vec<u32> {
    // the nearest free fragment above the edge, then every free fragment whose height overlaps the band so far
    // (cells of one header row are centred differently when one of them wraps), up to three and a half lines tall
    let mut nearest: Option<u32> = None;
    let mut nb: f32 = -1e9;
    for (k, f) in frags.iter().enumerate() {
        if f.table >= 0 || f.text.is_empty() {
            continue;
        }
        let cm = (f.x0 + f.x1) / 2.0;
        if cm < t.x0 - 5.0 || cm > t.x1 + 5.0 {
            continue;
        }
        if f.y1 <= edge + 1.0 && f.y1 > nb {
            nb = f.y1;
            nearest = Some(ix32(k));
        }
    }
    let mut out: Vec<u32> = Vec::new();
    let n0 = match nearest {
        Some(n0) => ix(n0),
        None => return out,
    };
    let mut top = frags[n0].y0;
    let bottom = frags[n0].y1;
    let mut in_band: Vec<bool> = vec![false; frags.len()];
    in_band[n0] = true;
    let mut grew = true;
    while grew {
        grew = false;
        for (k, f) in frags.iter().enumerate() {
            if in_band[k] || f.table >= 0 || f.text.is_empty() {
                continue;
            }
            let cm = (f.x0 + f.x1) / 2.0;
            if cm < t.x0 - 5.0 || cm > t.x1 + 5.0 {
                continue;
            }
            if f.y1 > edge + 1.0 {
                continue;
            }
            if f.y1 >= top - 0.3 * f.size && bottom - top.min(f.y0) <= 3.5 * f.size {
                in_band[k] = true;
                top = top.min(f.y0);
                grew = true;
            }
        }
    }
    for (k, &v) in in_band.iter().enumerate() {
        if v {
            out.push(ix32(k));
        }
    }
    out
}

/// A table grows by its header row (free fragments right above it, one per column) and by its totals rows (right
/// below it, the amount in the last column; the label fills the cells it spans, as a merged cell does).
pub fn grow_tables(frags: &mut [Frag], tables: &mut Vec<TableOut>) {
    for ti in 0..tables.len() {
        let t = &mut tables[ti];
        let n = t.cols.len();
        if n < 2 || t.rows.is_empty() {
            continue;
        }
        // header rows above, possibly several (a two-level header), possibly past one section row; a header cell
        // may wrap onto two or three lines, so the header is gathered as a BAND of lines, joined per column
        let mut hguard: usize = 0;
        let mut edge: f32 = t.y0;
        let mut pending_section: Option<u32> = None;
        let mut headers: usize = 0;
        // (the Zig computes it and never reads it)
        let mut _header_bold = false;
        // (a table drawn as a full grid whose first row is already a header, all bold, takes no header rows from
        //  above: the key/value panel and the address over an invoice's items grid are not its header)
        if t.ruled {
            let mut any = false;
            let mut top_bold = true;
            for f in frags.iter() {
                if f.table != tix(ti) || f.text.is_empty() || f.y0 > t.y0 + 1.5 * t.size {
                    continue;
                }
                any = true;
                if !f.bold {
                    top_bold = false;
                }
            }
            // (a first row that is a section row -- one label in every cell -- is no header: the header lies above it)
            if any && top_bold && !(!t.rows.is_empty() && is_section_row(&t.rows[0])) {
                hguard = 6;
            }
        }
        while hguard < 6 {
            let mut band = band_above(frags, t, edge);
            if band.is_empty() {
                break;
            }
            let b0_x0 = frags[ix(band[0])].x0;
            let b0_y0 = frags[ix(band[0])].y0;
            let mut bottom: f32 = -1e9;
            for &k in band.iter() {
                bottom = bottom.max(frags[ix(k)].y1);
            }
            if edge - bottom > 1.8 * t.size {
                break;
            }
            let mut same_size = true;
            for &k in band.iter() {
                if frags[ix(k)].size > 1.05 * t.size {
                    same_size = false;
                }
            }
            if !same_size {
                break;
            }
            // header cells are short: no sentence, nothing wider than most of the table
            let mut short_cells = true;
            for &k in band.iter() {
                if word_count(&frags[ix(k)].text) > 6 || frags[ix(k)].x1 - frags[ix(k)].x0 > 0.6 * (t.x1 - t.x0) {
                    short_cells = false;
                }
            }
            if !short_cells {
                break;
            }
            if headers > 0 && edge - bottom > 1.5 * t.size {
                break; // a further header row sits close above the first
            }
            if band.len() == 1 {
                // one cell starting at the first column: a section row, kept only if a header sits above it
                if pending_section.is_some() || (b0_x0 - t.cols[0][0]).abs() > 1.5 * t.size {
                    break;
                }
                pending_section = Some(band[0]);
                edge = b0_y0;
                hguard += 1;
                continue;
            }
            // a band whose every line holds several cells is a header of several ROWS (a two-level header):
            // only its lowest line is taken now, the loop takes the others; a band with one-cell lines is a
            // single row whose cells wrap, joined below
            {
                let mut lines_n: usize = 0;
                let mut multi = true;
                let mut low_base: f32 = -1e9;
                let mut seen: Vec<bool> = vec![false; band.len()];
                for (q, &k) in band.iter().enumerate() {
                    if seen[q] {
                        continue;
                    }
                    let mut cnt: usize = 0;
                    for (q2, &k2) in band.iter().enumerate() {
                        if (frags[ix(k2)].base - frags[ix(k)].base).abs() < 0.3 * frags[ix(k)].size {
                            seen[q2] = true;
                            cnt += 1;
                        }
                    }
                    lines_n += 1;
                    if cnt < 2 {
                        multi = false;
                    }
                    low_base = low_base.max(frags[ix(k)].base);
                }
                if lines_n > 1 && multi {
                    let mut low: Vec<u32> = Vec::new();
                    for &k in band.iter() {
                        if (frags[ix(k)].base - low_base).abs() < 0.3 * frags[ix(k)].size {
                            low.push(k);
                        }
                    }
                    band = low;
                }
            }
            let mut cells: Vec<Vec<u8>> = vec![Vec::new(); n];
            let mut col_x0: Vec<f32> = vec![1e9; n];
            let mut conflict = false;
            // top to bottom, so a wrapped cell reads in order
            let mut sorted = band.clone();
            // (ByY)
            num::sort_lt(&mut sorted, |l, r| {
                let (fl, fr) = (&frags[ix(*l)], &frags[ix(*r)]);
                if (fl.base - fr.base).abs() > 0.5 {
                    return fl.base < fr.base;
                }
                fl.x0 < fr.x0
            });
            for &k in sorted.iter() {
                let fk = &frags[ix(k)];
                let mut placed = false;
                for (jj, c) in t.cols.iter().enumerate() {
                    let m = (c[0] + c[1]) / 2.0;
                    if m >= fk.x0 - 2.0 && m <= fk.x1 + 2.0 {
                        if !cells[jj].is_empty() {
                            // a second line in the same column must start where the first did (a wrapped cell)
                            if (fk.x0 - col_x0[jj]).abs() > 1.5 * t.size && (fk.x1 - col_x0[jj]).abs() > 1e8 {
                                conflict = true;
                            }
                            cells[jj].push(b' ');
                        }
                        cells[jj].extend_from_slice(&fk.text);
                        col_x0[jj] = col_x0[jj].min(fk.x0);
                        placed = true;
                    }
                }
                if !placed {
                    let jj = col_of(&t.cols, (fk.x0 + fk.x1) / 2.0);
                    if !cells[jj].is_empty() {
                        cells[jj].push(b' ');
                    }
                    cells[jj].extend_from_slice(&fk.text);
                }
            }
            let mut used: usize = 0;
            for c in cells.iter() {
                if !c.is_empty() {
                    used += 1;
                }
            }
            if conflict || used < 2 {
                break;
            }
            let extra: usize = if pending_section.is_some() { 2 } else { 1 };
            let mut rows: Vec<Vec<Vec<u8>>> = Vec::with_capacity(t.rows.len() + extra);
            rows.push(cells);
            if let Some(sk) = pending_section {
                let sc: Vec<Vec<u8>> = vec![frags[ix(sk)].text.clone(); n];
                rows.push(sc);
                frags[ix(sk)].table = tix(ti);
            }
            rows.append(&mut t.rows);
            t.rows = rows;
            for &k in band.iter() {
                frags[ix(k)].table = tix(ti);
                t.y0 = t.y0.min(frags[ix(k)].y0);
            }
            pending_section = None;
            edge = t.y0;
            if headers == 0 {
                let mut nbold: usize = 0;
                for &k in band.iter() {
                    if frags[ix(k)].bold {
                        nbold += 1;
                    }
                }
                _header_bold = nbold * 2 >= band.len();
            }
            headers += 1;
            hguard += 1;
        }
        // totals rows below
        let mut guard: usize = 0;
        while guard < 40 {
            let row = row_near(frags, t, 1);
            if row.len() < 2 || frags[ix(row[0])].y0 - t.y1 > 1.8 * frags[ix(row[0])].size {
                break;
            }
            let last = ix(row[row.len() - 1]);
            if col_of(&t.cols, (frags[last].x0 + frags[last].x1) / 2.0) != n - 1 {
                break;
            }
            let mut cells: Vec<Vec<u8>> = vec![Vec::new(); n];
            if row.len() == 2 {
                for c in cells[0..n - 1].iter_mut() {
                    *c = frags[ix(row[0])].text.clone();
                }
                cells[n - 1] = frags[last].text.clone();
            } else {
                let mut distinct = true;
                for &k in row.iter() {
                    let j = col_of(&t.cols, (frags[ix(k)].x0 + frags[ix(k)].x1) / 2.0);
                    if !cells[j].is_empty() {
                        distinct = false;
                    }
                    cells[j] = frags[ix(k)].text.clone();
                }
                if !distinct {
                    break;
                }
            }
            t.rows.push(cells);
            for &k in row.iter() {
                frags[ix(k)].table = tix(ti);
                t.y1 = t.y1.max(frags[ix(k)].y1);
                t.x0 = t.x0.min(frags[ix(k)].x0);
            }
            guard += 1;
        }
    }
}

/// Two tables one right above the other, sharing their x range, are one table: a section row between them (one
/// cell across the table) becomes a row of its own, its text in every cell; the lower table's cells go to the
/// upper table's columns; a repeated header row is dropped. A merged-away table keeps no rows.
pub fn stack_tables(frags: &mut [Frag], tables: &mut Vec<TableOut>) {
    let mut changed = true;
    let mut rounds: usize = 0;
    while changed && rounds < 20 {
        changed = false;
        for i in 0..tables.len() {
            if tables[i].rows.is_empty() || tables[i].cols.len() < 2 {
                continue;
            }
            for j in 0..tables.len() {
                if i == j || tables[j].rows.is_empty() {
                    continue;
                }
                let t1 = &tables[i];
                let t2 = &tables[j];
                if t2.y0 < t1.y1 - 1.0 {
                    continue;
                }
                let ov = t1.x1.min(t2.x1) - t1.x0.max(t2.x0);
                if ov < 0.6 * (t1.x1 - t1.x0).min(t2.x1 - t2.x0) {
                    continue;
                }
                // the section rows between them, and nothing else
                let mut between: Vec<u32> = Vec::new();
                let mut foreign = false;
                for (k, f) in frags.iter().enumerate() {
                    if f.text.is_empty() || f.table >= 0 {
                        continue;
                    }
                    if f.y0 >= t1.y1 - 1.0
                        && f.y1 <= t2.y0 + 1.0
                        && (f.x0 + f.x1) / 2.0 > t1.x0 - 5.0
                        && (f.x0 + f.x1) / 2.0 < t1.x1 + 5.0
                    {
                        if word_count(&f.text) > 8 {
                            foreign = true;
                        }
                        // (a heading set larger than the cells, between two tables, is a heading: "18 ноября, среда")
                        if f.size >= 1.15 * t1.size.max(t2.size) {
                            foreign = true;
                        }
                        between.push(ix32(k));
                    }
                }
                let gap = t2.y0 - t1.y1;
                if foreign || gap > 3.5 * t1.size + num::f32_of_usize(between.len()) * 2.0 * t1.size {
                    continue;
                }
                // the lower table's columns must fall on the upper table's: as many and in place, or a totals
                // block (two columns, its amounts in the upper table's last column)
                if t2.cols.len() > t1.cols.len() || t2.cols.is_empty() {
                    continue;
                }
                let mut totals = false;
                if t2.cols.len() == t1.cols.len() {
                    let mut used: Vec<bool> = vec![false; t1.cols.len()];
                    let mut inj = true;
                    for c2 in t2.cols.iter() {
                        let jj = col_of(&t1.cols, (c2[0] + c2[1]) / 2.0);
                        if used[jj] {
                            inj = false;
                        }
                        used[jj] = true;
                    }
                    if !inj {
                        continue;
                    }
                } else if t2.cols.len() == 2 && col_of(&t1.cols, (t2.cols[1][0] + t2.cols[1][1]) / 2.0) == t1.cols.len() - 1 {
                    totals = true;
                } else {
                    continue;
                }
                // no other table sits between them
                let mut other = false;
                for (q, t3) in tables.iter().enumerate() {
                    if q == i || q == j || t3.rows.is_empty() {
                        continue;
                    }
                    if t3.y0 >= t1.y1 - 1.0 && t3.y1 <= t2.y0 + 1.0 {
                        other = true;
                    }
                }
                if other {
                    continue;
                }
                let n = t1.cols.len();
                let mut rows: Vec<Vec<Vec<u8>>> = t1.rows.clone();
                for &k in between.iter() {
                    let cells: Vec<Vec<u8>> = vec![frags[ix(k)].text.clone(); n];
                    rows.push(cells);
                    frags[ix(k)].table = tix(i);
                }
                for (ri, r2) in t2.rows.iter().enumerate() {
                    let mut cells: Vec<Vec<u8>> = vec![Vec::new(); n];
                    if t2.cols.len() == n {
                        for (ci, c) in r2.iter().enumerate() {
                            cells[ci] = c.clone();
                        }
                    } else if totals && r2.len() == 2 {
                        for c in cells[0..n - 1].iter_mut() {
                            *c = r2[0].clone();
                        }
                        cells[n - 1] = r2[1].clone();
                    } else if !t2.cols.is_empty() {
                        for (ci, c) in r2.iter().enumerate() {
                            if ci >= t2.cols.len() {
                                break;
                            }
                            let jj = col_of(&t1.cols, (t2.cols[ci][0] + t2.cols[ci][1]) / 2.0);
                            if cells[jj].is_empty() {
                                cells[jj] = c.clone();
                            }
                        }
                    }
                    // the upper table's header repeated at the top of the lower one is dropped
                    if ri == 0 && !t1.rows.is_empty() {
                        // (the Zig walks the two rows in one two-object loop, whose safety check stops the host when
                        //  their lengths differ)
                        assert!(cells.len() == t1.rows[0].len(), "pdf: a stacked table's header row of another width");
                        let mut same = true;
                        for (c1, c2) in cells.iter().zip(t1.rows[0].iter()) {
                            if !eq(c1, c2) {
                                same = false;
                            }
                        }
                        if same {
                            continue;
                        }
                    }
                    rows.push(cells);
                }
                let y1 = t2.y1;
                let x0 = t1.x0.min(t2.x0);
                let x1 = t1.x1.max(t2.x1);
                let t1 = &mut tables[i];
                t1.rows = rows;
                t1.y1 = y1;
                t1.x0 = x0;
                t1.x1 = x1;
                let (into, from) = (tix(i), tix(j));
                for f in frags.iter_mut() {
                    if f.table == from {
                        f.table = into;
                    }
                }
                tables[j].rows = Vec::new();
                changed = true;
                break;
            }
            if changed {
                break;
            }
        }
        rounds += 1;
    }
}
