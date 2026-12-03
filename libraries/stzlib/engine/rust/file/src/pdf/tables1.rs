//! Ruled and ladder tables, ported from pdf.zig lines 3790-4861 at stzlib 9f08c4dec (`clusterVals`, `findTables`,
//! `findLadderTables`, `mergeFillRows`, `mergeWrappedHeader`, `fillLabelColumns`, `groupHeaders`, `proseWords`,
//! `wordCount`). `TableOut` is in model.rs.
//!
//! Differences from the Zig, in the group's report:
//! * a table's cells own their bytes: where the Zig's rows share one cell's slice (a merged cell's text, a label
//!   repeated down its group), these hold equal copies;
//! * findTables' `gtext` holds the index of the piece whose text a merged cell takes, not the slice itself;
//! * findLadderTables cuts its rule positions to the run it keeps with a copy (`ys[rs..=re]`), where the Zig points
//!   its list's items at the sub-slice and appends to it after (the same values);
//! * the Zig's local sort structs (`BySeg`, `ByX0`, `ByBaseDesc`, `ByX`, `ByYX`) and `Find`/`hasH`/`hasV` are closures
//!   and private functions here; every sort goes through `num::sort_lt`.

use super::model::{Frag, Rule, TableOut};
use super::num;
use super::script;

/// A u32 index of a usize position (the Zig's @intCast to u32).
fn u32_ix(k: usize) -> u32 {
    u32::try_from(k).expect("pdf: an index past u32")
}

/// A usize position of a u32 index.
fn ix(k: u32) -> usize {
    usize::try_from(k).expect("pdf: an index past usize")
}

/// A table's index as a fragment's `table` field holds it (the Zig's @intCast to i32).
fn i32_ix(k: usize) -> i32 {
    i32::try_from(k).expect("pdf: a table index past i32")
}

/// findTables' `Find.f`: the root of `x` in a union-find array.
fn uf_find(gp: &[u32], x: u32) -> u32 {
    let mut r = x;
    while gp[ix(r)] != r {
        r = gp[ix(r)];
    }
    r
}

/// findTables' `hasH`: a horizontal ruling of group `rt` runs at height `y` across `x`.
fn has_h(rs: &[Rule], rt: u32, gp: &[u32], y: f32, x: f32) -> bool {
    for (j, r) in rs.iter().enumerate() {
        if uf_find(gp, u32_ix(j)) != rt {
            continue;
        }
        if r.y1 - r.y0 > 2.5 {
            continue;
        }
        if ((r.y0 + r.y1) / 2.0 - y).abs() <= 3.0 && r.x0 - 1.0 <= x && r.x1 + 1.0 >= x {
            return true;
        }
    }
    false
}

/// findTables' `hasV`: a vertical ruling of group `rt` runs at `x` across height `y`.
fn has_v(rs: &[Rule], rt: u32, gp: &[u32], x: f32, y: f32) -> bool {
    for (j, r) in rs.iter().enumerate() {
        if uf_find(gp, u32_ix(j)) != rt {
            continue;
        }
        if r.x1 - r.x0 > 2.5 {
            continue;
        }
        if ((r.x0 + r.x1) / 2.0 - x).abs() <= 3.0 && r.y0 - 1.0 <= y && r.y1 + 1.0 >= y {
            return true;
        }
    }
    false
}

/// The sorted values, a new one kept wherever it lies further than `tol` from the last one kept. Sorts `vals`.
pub fn cluster_vals(vals: &mut [f32], tol: f32) -> Vec<f32> {
    num::sort_lt(vals, |a, b| a < b);
    let mut out: Vec<f32> = Vec::new();
    for &v in vals.iter() {
        if out.is_empty() || v - out[out.len() - 1] > tol {
            out.push(v);
        }
    }
    out
}

/// A table: a region boxed by ruling lines that holds several fragments on several rows. Cells come from the
/// rulings.
pub fn find_tables(frags: &mut [Frag], rules: &mut [Rule], tables: &mut Vec<TableOut>) {
    if rules.len() < 4 {
        return;
    }
    // connected groups of rulings (touching within 3 pt)
    let n = rules.len();
    let mut grp: Vec<u32> = (0..n).map(u32_ix).collect();
    for i in 0..n {
        for j in (i + 1)..n {
            let r1 = rules[i];
            let r2 = rules[j];
            if r1.x0 - 3.0 <= r2.x1 && r2.x0 - 3.0 <= r1.x1 && r1.y0 - 3.0 <= r2.y1 && r2.y0 - 3.0 <= r1.y1 {
                let ri = uf_find(&grp, u32_ix(i));
                let rj = uf_find(&grp, u32_ix(j));
                if ri != rj {
                    grp[ix(ri)] = rj;
                }
            }
        }
    }
    let mut done = vec![false; n];
    for i in 0..n {
        let root = uf_find(&grp, u32_ix(i));
        if done[ix(root)] {
            continue;
        }
        done[ix(root)] = true;
        let mut xs: Vec<f32> = Vec::new();
        let mut ys: Vec<f32> = Vec::new();
        let mut bx0: f32 = 1e9;
        let mut by0: f32 = 1e9;
        let mut bx1: f32 = -1e9;
        let mut by1: f32 = -1e9;
        for j in 0..n {
            if uf_find(&grp, u32_ix(j)) != root {
                continue;
            }
            let r = rules[j];
            bx0 = bx0.min(r.x0);
            by0 = by0.min(r.y0);
            bx1 = bx1.max(r.x1);
            by1 = by1.max(r.y1);
            if r.x1 - r.x0 <= 2.5 {
                xs.push((r.x0 + r.x1) / 2.0);
            } else {
                ys.push((r.y0 + r.y1) / 2.0);
            }
        }
        let mut cx = cluster_vals(&mut xs, 3.0);
        let cy = cluster_vals(&mut ys, 3.0);
        if cx.len() < 3 || cy.len() < 3 {
            continue; // at least 2 x 2 cells
        }
        // a grid with no outer verticals (a statement ruled between its columns only, its rows' bottom borders running
        // the table's full width): the first and last columns lie outside the outermost verticals, bounded by the
        // horizontal rules' ends
        {
            let mut lo = false;
            let mut hi = false;
            for f in frags.iter() {
                let mx = (f.x0 + f.x1) / 2.0;
                let my = (f.y0 + f.y1) / 2.0;
                if f.text.is_empty() || my <= by0 || my >= by1 {
                    continue;
                }
                if mx > bx0 && mx < cx[0] - 3.0 && cx[0] - bx0 > 8.0 {
                    lo = true;
                }
                if mx < bx1 && mx > cx[cx.len() - 1] + 3.0 && bx1 - cx[cx.len() - 1] > 8.0 {
                    hi = true;
                }
            }
            if lo || hi {
                let mut ext: Vec<f32> = Vec::with_capacity(cx.len() + 2);
                if lo {
                    ext.push(bx0);
                }
                ext.extend_from_slice(&cx);
                if hi {
                    ext.push(bx1);
                }
                cx = ext;
            }
        }
        // the fragments inside
        let mut inside: usize = 0;
        for f in frags.iter() {
            let mx = (f.x0 + f.x1) / 2.0;
            let my = (f.y0 + f.y1) / 2.0;
            if mx > bx0 && mx < bx1 && my > by0 && my < by1 {
                inside += 1;
            }
        }
        if inside < 3 {
            continue;
        }
        let nr = cy.len() - 1;
        let nc = cx.len() - 1;
        let mut rows: Vec<Vec<Vec<u8>>> = vec![Vec::new(); nr];
        let mut cells: Vec<Vec<u8>> = vec![Vec::new(); nr * nc];
        let mut size: f32 = 0.0;
        for f in frags.iter_mut() {
            let mx = (f.x0 + f.x1) / 2.0;
            let my = (f.y0 + f.y1) / 2.0;
            if !(mx > bx0 && mx < bx1 && my > by0 && my < by1) {
                continue;
            }
            let mut ri: usize = 0;
            while ri + 1 < cy.len() && my > cy[ri + 1] {
                ri += 1;
            }
            let mut ci: usize = 0;
            while ci + 1 < cx.len() && mx > cx[ci + 1] {
                ci += 1;
            }
            if ri >= nr || ci >= nc {
                continue;
            }
            let c = &mut cells[ri * nc + ci];
            if !c.is_empty() {
                c.push(b' ');
            }
            c.extend_from_slice(&f.text);
            f.table = i32_ix(tables.len());
            size = size.max(f.size);
        }
        // which internal boundaries carry a ruling (hasH, hasV)
        let mut cg: Vec<u32> = (0..nr * nc).map(u32_ix).collect();
        for ri in 0..nr {
            for ci in 0..nc {
                let mx = (cx[ci] + cx[ci + 1]) / 2.0;
                let my = (cy[ri] + cy[ri + 1]) / 2.0;
                if ri + 1 < nr && !has_h(rules, root, &grp, cy[ri + 1], mx) {
                    let r1 = uf_find(&cg, u32_ix(ri * nc + ci));
                    let r2 = uf_find(&cg, u32_ix((ri + 1) * nc + ci));
                    if r1 != r2 {
                        cg[ix(r1)] = r2;
                    }
                }
                if ci + 1 < nc && !has_v(rules, root, &grp, cx[ci + 1], my) {
                    let r1 = uf_find(&cg, u32_ix(ri * nc + ci));
                    let r2 = uf_find(&cg, u32_ix(ri * nc + ci + 1));
                    if r1 != r2 {
                        cg[ix(r1)] = r2;
                    }
                }
            }
        }
        // a merged cell's text is the text of whichever of its pieces holds some (here: that piece's index)
        let mut gtext: Vec<Option<usize>> = vec![None; nr * nc];
        for k in 0..nr * nc {
            let r = ix(uf_find(&cg, u32_ix(k)));
            if gtext[r].is_none() && !cells[k].is_empty() {
                gtext[r] = Some(k);
            }
        }
        for ri in 0..nr {
            let mut row: Vec<Vec<u8>> = Vec::with_capacity(nc);
            for ci in 0..nc {
                let k = ri * nc + ci;
                if !cells[k].is_empty() {
                    row.push(cells[k].clone());
                } else {
                    match gtext[ix(uf_find(&cg, u32_ix(k)))] {
                        Some(g) => row.push(cells[g].clone()),
                        None => row.push(Vec::new()),
                    }
                }
            }
            rows[ri] = row;
        }
        // a grid ruled between its columns but not between its body rows holds several rows in one grid row: when
        // three baselines or more run across it and most carry cells in two columns or more, each is a row
        // (a quotation's items, "1 2 3 4 5" stacked in one cell before)
        {
            let tix = i32_ix(tables.len());
            let mut out_rows: Vec<Vec<Vec<u8>>> = Vec::new();
            for ri in 0..nr {
                let mut bases: Vec<f32> = Vec::new();
                for f in frags.iter() {
                    if f.table != tix || f.text.is_empty() {
                        continue;
                    }
                    let my = (f.y0 + f.y1) / 2.0;
                    if my <= cy[ri] || my >= cy[ri + 1] {
                        continue;
                    }
                    let mut seen = false;
                    for &bb in bases.iter() {
                        if (bb - f.base).abs() <= 0.3 * f.size {
                            seen = true;
                        }
                    }
                    if !seen {
                        bases.push(f.base);
                    }
                }
                let mut split = false;
                if bases.len() >= 3 {
                    let mut wide: usize = 0;
                    for &bb in bases.iter() {
                        let mut cols_on = vec![false; nc];
                        for f in frags.iter() {
                            if f.table != tix || f.text.is_empty() || (f.base - bb).abs() > 0.3 * f.size {
                                continue;
                            }
                            let my = (f.y0 + f.y1) / 2.0;
                            if my <= cy[ri] || my >= cy[ri + 1] {
                                continue;
                            }
                            let mx = (f.x0 + f.x1) / 2.0;
                            let mut ci: usize = 0;
                            while ci + 1 < cx.len() && mx > cx[ci + 1] {
                                ci += 1;
                            }
                            if ci < nc {
                                cols_on[ci] = true;
                            }
                        }
                        let mut nn: usize = 0;
                        for &o in cols_on.iter() {
                            if o {
                                nn += 1;
                            }
                        }
                        // (a row fills most columns; a wrapped cell's second line fills one or two)
                        if nn >= 2 && nn * 10 >= nc * 6 {
                            wide += 1;
                        }
                    }
                    // (and only for a grid row far taller than the grid's others -- the body of a grid ruled between
                    //  its columns but not its rows; in a grid ruled under every row, the rows are of a height)
                    let mut hts: Vec<f32> = (0..nr).map(|q| cy[q + 1] - cy[q]).collect();
                    num::sort_lt(&mut hts, |a, b| a < b);
                    let med_h = hts[nr / 2];
                    split = wide + 1 >= bases.len() && cy[ri + 1] - cy[ri] >= 2.5 * med_h;
                }
                if !split {
                    out_rows.push(std::mem::take(&mut rows[ri]));
                    continue;
                }
                num::sort_lt(&mut bases, |a, b| a < b);
                for &bb in bases.iter() {
                    let mut sub: Vec<Vec<u8>> = vec![Vec::new(); nc];
                    for f in frags.iter() {
                        if f.table != tix || f.text.is_empty() || (f.base - bb).abs() > 0.3 * f.size {
                            continue;
                        }
                        let my = (f.y0 + f.y1) / 2.0;
                        if my <= cy[ri] || my >= cy[ri + 1] {
                            continue;
                        }
                        let mx = (f.x0 + f.x1) / 2.0;
                        let mut ci: usize = 0;
                        while ci + 1 < cx.len() && mx > cx[ci + 1] {
                            ci += 1;
                        }
                        if ci >= nc {
                            continue;
                        }
                        if !sub[ci].is_empty() {
                            sub[ci].push(b' ');
                        }
                        sub[ci].extend_from_slice(&f.text);
                    }
                    out_rows.push(sub);
                }
            }
            rows = out_rows;
        }
        let bands: Vec<[f32; 2]> = (0..nc).map(|ci| [cx[ci], cx[ci + 1]]).collect();
        // the table ends at its last horizontal rule: column rules running on below it frame rows the grid
        // does not hold (a timetable ruled only in its header), which another table may take
        let tbot = by1.min(cy[cy.len() - 1] + 1.0);
        tables.push(TableOut { x0: bx0, y0: by0, x1: bx1, y1: tbot, rows, size, cols: bands, ruled: true });
    }
}

/// A cell of a ladder band: fragments that overlap across x, merged (findLadderTables' local `Span`).
#[derive(Clone, Copy)]
struct Span {
    x0: f32,
    x1: f32,
}

/// A table ruled only between its rows: a ladder of four or more horizontal rules of one width, each gap a row
/// (so a cell of two lines, or a cell centred across two columns, stays in its row). The columns are read off the
/// rows that hold the most cells; a cell that crosses a column boundary spans the columns it covers and repeats
/// its text in each. A row above the first rule whose cells fall in two columns or more is the header.
///
/// Answers the fragments an earlier table gave up (their `table` set back to -1), to be read again.
pub fn find_ladder_tables(frags: &mut [Frag], rules: &mut [Rule], tables: &mut Vec<TableOut>) -> Vec<u32> {
    let mut released: Vec<u32> = Vec::new();
    let mut segs: Vec<Rule> = Vec::new();
    for r in rules.iter() {
        if r.y1 - r.y0 <= 2.5 && r.x1 - r.x0 > 2.5 {
            segs.push(*r);
        }
    }
    if segs.len() < 4 {
        return Vec::new();
    }
    // (BySeg)
    num::sort_lt(&mut segs, |l, r| {
        if (l.y0 - r.y0).abs() > 1.0 {
            return l.y0 < r.y0;
        }
        l.x0 < r.x0
    });
    // (a row's rule drawn as one segment per cell, end to end, is one rule)
    let mut hs: Vec<Rule> = Vec::new();
    for r in segs.iter() {
        if let Some(l) = hs.last_mut() {
            if (l.y0 - r.y0).abs() <= 1.0 && r.x0 <= l.x1 + 2.0 && r.x0 >= l.x0 {
                l.x1 = l.x1.max(r.x1);
                l.y1 = l.y1.max(r.y1);
                continue;
            }
        }
        hs.push(*r);
    }
    {
        let mut k: usize = 0;
        while k < hs.len() {
            if hs[k].x1 - hs[k].x0 < 60.0 {
                hs.remove(k);
            } else {
                k += 1;
            }
        }
    }
    if hs.len() < 3 {
        return Vec::new();
    }
    let mut used = vec![false; hs.len()];
    for h0 in 0..hs.len() {
        let r0 = hs[h0];
        if used[h0] {
            continue;
        }
        let mut ys: Vec<f32> = Vec::new();
        let mut yi: Vec<usize> = Vec::new();
        ys.push((r0.y0 + r0.y1) / 2.0);
        yi.push(h0);
        used[h0] = true;
        for j in (h0 + 1)..hs.len() {
            let r = hs[j];
            if used[j] {
                continue;
            }
            if (r.x0 - r0.x0).abs() > 3.0 || (r.x1 - r0.x1).abs() > 3.0 {
                continue;
            }
            let y = (r.y0 + r.y1) / 2.0;
            let dy = y - ys[ys.len() - 1];
            if dy < 3.0 {
                // (a double rule)
                used[j] = true;
                continue;
            }
            if dy > 60.0 {
                break;
            }
            ys.push(y);
            yi.push(j);
            used[j] = true;
        }
        if ys.len() < 3 {
            continue;
        }
        let lx0 = r0.x0;
        let lx1 = r0.x1;
        // (three rules make two rows: a table only under a bold header just above the first -- three or more cells)
        if ys.len() == 3 {
            let mut nbold: usize = 0;
            for g in frags.iter() {
                let cx = (g.x0 + g.x1) / 2.0;
                if g.text.is_empty()
                    || !g.bold
                    || cx < lx0
                    || cx > lx1
                    || g.y1 > ys[0] + 1.0
                    || g.y1 < ys[0] - 3.0 * g.size
                {
                    continue;
                }
                nbold += 1;
            }
            if nbold < 3 {
                continue;
            }
        }
        // (the Zig's `var msz: f32 = 0`: every path that reads it sets it first, below)
        let msz: f32;
        // a section row drawn with no rule under it shares its band with the row below: a lone bold label over a
        // line of cells is split from it at the gap between them ("Eritrograma" over "Hemácias 4,21 ...")
        {
            let mut bk: usize = 0;
            while bk + 1 < ys.len() {
                let y0 = ys[bk];
                let y1 = ys[bk + 1];
                let mut top_base: f32 = 1e9;
                for g in frags.iter() {
                    let cx = (g.x0 + g.x1) / 2.0;
                    let cy = (g.y0 + g.y1) / 2.0;
                    if g.text.is_empty() || cx < lx0 || cx > lx1 || cy < y0 || cy > y1 {
                        continue;
                    }
                    top_base = top_base.min(g.base);
                }
                if top_base > 1e8 {
                    bk += 1; // (the Zig's continue expression)
                    continue;
                }
                let mut n_top: usize = 0;
                let mut top_bold = true;
                let mut top_y1: f32 = -1e9;
                let mut n_low: usize = 0;
                let mut low_y0: f32 = 1e9;
                for g in frags.iter() {
                    let cx = (g.x0 + g.x1) / 2.0;
                    let cy = (g.y0 + g.y1) / 2.0;
                    if g.text.is_empty() || cx < lx0 || cx > lx1 || cy < y0 || cy > y1 {
                        continue;
                    }
                    if (g.base - top_base).abs() <= 0.3 * g.size {
                        n_top += 1;
                        if !g.bold {
                            top_bold = false;
                        }
                        top_y1 = top_y1.max(g.y1);
                    } else {
                        n_low += 1;
                        low_y0 = low_y0.min(g.y0);
                    }
                }
                if n_top == 1 && top_bold && n_low >= 2 && low_y0 > top_y1 {
                    ys.insert(bk + 1, (top_y1 + low_y0) / 2.0);
                    yi.insert(bk + 1, usize::MAX); // (no rule of the page)
                    bk += 1;
                }
                bk += 1; // (the Zig's continue expression)
            }
        }
        // a heading's underline is not a row rule, nor is the next table's top rule: a band holding one cell, all
        // bold or set larger than the cells (or set further apart than the rows), is a heading -- the ladder is the
        // first run of three bands or more without one, and the rules after it go back for the next table
        {
            let nb0 = ys.len() - 1;
            let mut gaps: Vec<f32> = (0..nb0).map(|k| ys[k + 1] - ys[k]).collect();
            num::sort_lt(&mut gaps, |a, b| a < b);
            let med = gaps[gaps.len() / 2];
            let mut sizes: Vec<f32> = Vec::new();
            for g in frags.iter() {
                let cx = (g.x0 + g.x1) / 2.0;
                let cy = (g.y0 + g.y1) / 2.0;
                if !g.text.is_empty() && cx >= lx0 && cx <= lx1 && cy > ys[0] && cy < ys[nb0] {
                    sizes.push(g.size);
                }
            }
            if sizes.is_empty() {
                continue;
            }
            num::sort_lt(&mut sizes, |a, b| a < b);
            msz = sizes[sizes.len() / 2];
            let mut head = vec![false; nb0];
            for bk in 0..nb0 {
                let mut n: usize = 0;
                let mut spans: usize = 0;
                let mut sx0: f32 = 1e9;
                let mut sx1: f32 = -1e9;
                let mut all_bold = true;
                let mut big = true;
                for g in frags.iter() {
                    let cx = (g.x0 + g.x1) / 2.0;
                    let cy = (g.y0 + g.y1) / 2.0;
                    if g.text.is_empty() || cx < lx0 || cx > lx1 || cy < ys[bk] || cy > ys[bk + 1] {
                        continue;
                    }
                    n += 1;
                    if g.x0 > sx1 + 0.3 * g.size || g.x1 < sx0 - 0.3 * g.size {
                        spans += 1;
                    }
                    sx0 = sx0.min(g.x0);
                    sx1 = sx1.max(g.x1);
                    if !g.bold {
                        all_bold = false;
                    }
                    if g.size < 1.1 * msz {
                        big = false;
                    }
                }
                // (a bold section row of the cells' size, at the rows' own spacing, is a row: "ATIVO")
                let hgt = ys[bk + 1] - ys[bk];
                head[bk] = n > 0 && spans <= 1 && ((all_bold && hgt > 1.1 * med) || big || hgt > 1.3 * med);
                // (a tall band whose top line is a lone bold line at the table's left edge holds the NEXT table's
                //  heading over its header row: the ladder breaks there)
                if !head[bk] && n > 1 && ys[bk + 1] - ys[bk] > 1.5 * med {
                    let mut top_base: f32 = 1e9;
                    for g in frags.iter() {
                        let cx = (g.x0 + g.x1) / 2.0;
                        let cy = (g.y0 + g.y1) / 2.0;
                        if g.text.is_empty() || cx < lx0 || cx > lx1 || cy < ys[bk] || cy > ys[bk + 1] {
                            continue;
                        }
                        top_base = top_base.min(g.base);
                    }
                    let mut tn: usize = 0;
                    let mut t_ok = true;
                    let mut lower = false;
                    for g in frags.iter() {
                        let cx = (g.x0 + g.x1) / 2.0;
                        let cy = (g.y0 + g.y1) / 2.0;
                        if g.text.is_empty() || cx < lx0 || cx > lx1 || cy < ys[bk] || cy > ys[bk + 1] {
                            continue;
                        }
                        if (g.base - top_base).abs() <= 0.3 * g.size {
                            tn += 1;
                            if !(g.bold || g.size >= 1.1 * msz) || g.x0 > lx0 + 1.5 * g.size {
                                t_ok = false;
                            }
                        } else {
                            lower = true;
                        }
                    }
                    if tn == 1 && t_ok && lower {
                        head[bk] = true;
                    }
                }
                if n == 0 && (bk == 0 || bk + 1 == nb0) {
                    head[bk] = true;
                }
            }
            // (the Zig's rs, re and found)
            let mut run: Option<(usize, usize)> = None;
            let mut bk: usize = 0;
            while bk < nb0 {
                if head[bk] {
                    bk += 1;
                    continue;
                }
                let mut be = bk;
                while be < nb0 && !head[be] {
                    be += 1;
                }
                if be - bk >= (if nb0 == 2 { 2 } else { 3 }) {
                    run = Some((bk, be));
                    break;
                }
                bk = be;
            }
            let (rs, re) = match run {
                Some(x) => x,
                None => continue,
            };
            // (the rules below the run are free for a ladder of their own)
            for &ri in yi[re + 1..].iter() {
                if ri < used.len() {
                    used[ri] = false;
                }
            }
            ys = ys[rs..re + 1].to_vec();
            // a zebra table's last row, unshaded, has no edge below it: the line just under the last edge, its
            // cells in two columns or more and no further than a row, is a row of the table
            {
                let ylast = ys[ys.len() - 1];
                // (`lo` is kept as the Zig keeps it; nothing reads it)
                let mut lo: f32 = 1e9;
                let mut hi: f32 = -1e9;
                let mut pieces: Vec<[f32; 2]> = Vec::new();
                for g in frags.iter() {
                    let cx = (g.x0 + g.x1) / 2.0;
                    if g.text.is_empty() || g.table >= 0 || cx < lx0 || cx > lx1 {
                        continue;
                    }
                    if g.y0 < ylast || g.y0 > ylast + 0.6 * med {
                        continue;
                    }
                    lo = lo.min(g.y0);
                    hi = hi.max(g.y1);
                    pieces.push([g.x0, g.x1]);
                }
                let _ = lo;
                if pieces.len() >= 2 && hi - ylast <= 1.2 * med {
                    // (ByX0)
                    num::sort_lt(&mut pieces, |l, r| l[0] < r[0]);
                    let mut n_sp: usize = 1;
                    let mut end = pieces[0][1];
                    for pc in pieces[1..].iter() {
                        if pc[0] > end + 2.0 {
                            n_sp += 1;
                        }
                        end = end.max(pc[1]);
                    }
                    // (and nothing runs on right under it: a row, not the first line of a paragraph)
                    let mut follows = false;
                    for g in frags.iter() {
                        let cx = (g.x0 + g.x1) / 2.0;
                        if g.text.is_empty() || cx < lx0 || cx > lx1 {
                            continue;
                        }
                        if g.y0 > hi && g.y0 < hi + 0.3 * med {
                            follows = true;
                        }
                    }
                    if n_sp >= 2 && !follows {
                        ys.push(hi + 2.0);
                    }
                }
            }
        }
        let nb = ys.len() - 1;
        // the fragments of each row band; none may belong to a table already
        let mut bands: Vec<Vec<u32>> = vec![Vec::new(); nb + 1]; // band 0: a header above the first rule
        // (a table found earlier without lines that runs across the ladder's edge mixes its rows with text beside it
        //  -- a timetable and the sidebar next to it: it gives way, and its text outside is read again)
        {
            let mut hit: Vec<usize> = Vec::new();
            for f in frags.iter() {
                if f.text.is_empty() || f.table < 0 {
                    continue;
                }
                let cx = (f.x0 + f.x1) / 2.0;
                let cy = (f.y0 + f.y1) / 2.0;
                if cx < lx0 || cx > lx1 || cy < ys[0] || cy > ys[nb] {
                    continue;
                }
                let ti = usize::try_from(f.table).expect("pdf: a table index");
                if !hit.contains(&ti) {
                    hit.push(ti);
                }
            }
            // (and a table read line by line inside a ladder whose rows are nearly all of several lines -- cells of two
            //  lines beside cells centred between them -- gives way: the rules say where each row ends)
            let tall_rows: bool;
            let mut clean = true; // (no band could be two rows merged by a missing rule)
            let mut nb_ne: usize = 0;
            {
                let mut nb_multi: usize = 0;
                // (the height of a row of one line: the lines of a taller band set closer than that are the wrapped
                //  lines of its cells, not rows a missing rule has merged)
                let mut one_h: Vec<f32> = Vec::new();
                for bk in 0..nb {
                    let mut b0: f32 = 1e9;
                    let mut b1: f32 = -1e9;
                    for g in frags.iter() {
                        let cx = (g.x0 + g.x1) / 2.0;
                        let cy = (g.y0 + g.y1) / 2.0;
                        if g.text.is_empty() || cx < lx0 || cx > lx1 || cy < ys[bk] || cy > ys[bk + 1] {
                            continue;
                        }
                        b0 = b0.min(g.base);
                        b1 = b1.max(g.base);
                    }
                    if b1 >= b0 && b1 - b0 < 1.0 {
                        one_h.push(ys[bk + 1] - ys[bk]);
                    }
                }
                let mut med_one: f32 = 0.0;
                if one_h.len() >= 3 {
                    num::sort_lt(&mut one_h, |a, b| a < b);
                    med_one = one_h[one_h.len() / 2];
                }
                for bk in 0..nb {
                    let mut bases: Vec<f32> = Vec::new();
                    for g in frags.iter() {
                        let cx = (g.x0 + g.x1) / 2.0;
                        let cy = (g.y0 + g.y1) / 2.0;
                        if g.text.is_empty() || cx < lx0 || cx > lx1 || cy < ys[bk] || cy > ys[bk + 1] {
                            continue;
                        }
                        let mut seen = false;
                        for &bb in bases.iter() {
                            if (bb - g.base).abs() <= 0.3 * g.size {
                                seen = true;
                            }
                        }
                        if !seen {
                            bases.push(g.base);
                        }
                    }
                    if bases.is_empty() {
                        continue;
                    }
                    nb_ne += 1;
                    // (a row of TALL cells beside SHORT ones: the lines of each cell, its fragments overlapping in x
                    //  -- two rows merged by a missing rule have two lines in every cell)
                    let mut minl: usize = 99;
                    let mut maxl: usize = 0;
                    for g in frags.iter() {
                        let cx = (g.x0 + g.x1) / 2.0;
                        let cy = (g.y0 + g.y1) / 2.0;
                        if g.text.is_empty() || cx < lx0 || cx > lx1 || cy < ys[bk] || cy > ys[bk + 1] {
                            continue;
                        }
                        let mut nl: usize = 0;
                        for h2 in frags.iter() {
                            let hx = (h2.x0 + h2.x1) / 2.0;
                            let hy = (h2.y0 + h2.y1) / 2.0;
                            if h2.text.is_empty() || hx < lx0 || hx > lx1 || hy < ys[bk] || hy > ys[bk + 1] {
                                continue;
                            }
                            if h2.x0 < g.x1 && h2.x1 > g.x0 {
                                nl += 1;
                            }
                        }
                        minl = minl.min(nl);
                        maxl = maxl.max(nl);
                    }
                    if bases.len() >= 2 && minl == 1 && maxl >= 2 {
                        nb_multi += 1;
                    }
                    if bases.len() >= 2 && !(minl == 1 && maxl >= 2) {
                        let mut lo: f32 = 1e9;
                        let mut hi: f32 = -1e9;
                        for &bb in bases.iter() {
                            lo = lo.min(bb);
                            hi = hi.max(bb);
                        }
                        let pitch = (hi - lo) / num::f32_of_usize(bases.len() - 1);
                        // (and padding stands round the band ONCE: rows merged by a missing rule each carry their own, inside the pitch)
                        let slack = (ys[bk + 1] - ys[bk]) - pitch * num::f32_of_usize(bases.len());
                        if !(med_one > 0.0 && pitch < 0.85 * med_one && slack >= 0.15 * pitch) {
                            clean = false;
                        }
                    }
                }
                tall_rows = nb_ne >= 3 && nb_multi * 4 >= nb_ne * 3;
            }
            // (all or nothing: a table that keeps its place makes the ladder give way, and then none is dissolved)
            let mut gives = vec![false; hit.len()];
            let mut all_give = true;
            for (hk, &ti) in hit.iter().enumerate() {
                let t = &tables[ti];
                let inside = t.x0 >= lx0 - 5.0 && t.x1 <= lx1 + 5.0 && t.y0 >= ys[0] - 3.0 * msz && t.y1 <= ys[nb] + 3.0;
                gives[hk] = true;
                // (or a clean ladder holding more rows than the table read inside it: its header and first
                //  section rows were left out)
                if t.ruled
                    || !(t.x0 < lx0 - 2.0 * msz
                        || t.x1 > lx1 + 2.0 * msz
                        || (tall_rows && inside && t.rows.len() > nb)
                        || (clean && inside && t.rows.len() + 1 < nb_ne))
                {
                    gives[hk] = false;
                }
                // (a table that holds the ladder whole and adds ONE column to its left, mostly empty: the labels of row groups
                //  -- "Mlimani" centred beside its three stations -- which the ladder's own edge would cut off)
                if gives[hk]
                    && !t.ruled
                    && t.cols.len() >= 3
                    && t.cols[0][1] <= lx0 + 2.0
                    && t.cols[1][0] >= lx0 - 3.0
                    && t.y0 <= ys[0] + 3.0
                    && t.y1 >= ys[nb] - 3.0
                    && t.rows.len() > nb
                {
                    let mut filled: usize = 0;
                    for row in t.rows[1..].iter() {
                        if !row.is_empty() && !row[0].is_empty() {
                            filled += 1;
                        }
                    }
                    // (and the label column is walled off from the ladder by a rule down its whole height)
                    let mut wall: f32 = 0.0;
                    for vr in rules.iter() {
                        if vr.x1 - vr.x0 <= 2.5 && ((vr.x0 + vr.x1) / 2.0 - lx0).abs() <= 3.0 {
                            wall += vr.y1.min(ys[nb]) - vr.y0.max(ys[0]);
                        }
                    }
                    if filled * 2 <= t.rows.len() - 1 && wall >= 0.8 * (ys[nb] - ys[0]) {
                        gives[hk] = false;
                    }
                }
                // (two tables side by side, read as one: its header is the same header twice, and it is split later)
                if !t.rows.is_empty() && t.rows[0].len() >= 4 && t.rows[0].len() % 2 == 0 {
                    let h = t.rows[0].len() / 2;
                    let mut twice = true;
                    for q in 0..h {
                        if t.rows[0][q] != t.rows[0][q + h] {
                            twice = false;
                        }
                    }
                    if twice {
                        gives[hk] = false;
                    }
                }
                if !gives[hk] {
                    all_give = false;
                }
            }
            for &ti in hit.iter() {
                if !all_give {
                    break;
                }
                tables[ti].rows = Vec::new();
                for (fk, f) in frags.iter_mut().enumerate() {
                    if f.table == i32_ix(ti) {
                        f.table = -1;
                        released.push(u32_ix(fk));
                    }
                }
            }
        }
        let mut clash = false;
        let mut above: Vec<u32> = Vec::new();
        for (k, f) in frags.iter().enumerate() {
            if f.text.is_empty() {
                continue;
            }
            let cx = (f.x0 + f.x1) / 2.0;
            let cy = (f.y0 + f.y1) / 2.0;
            if cx < lx0 || cx > lx1 {
                continue;
            }
            if cy > ys[0] && cy < ys[nb] {
                if f.table >= 0 {
                    clash = true;
                }
                let mut bi: usize = 0;
                while bi + 1 < nb && cy > ys[bi + 1] {
                    bi += 1;
                }
                bands[bi + 1].push(u32_ix(k));
            } else if cy < ys[0]
                && f.y1 <= ys[0] + 1.0
                && f.base > ys[0] - 4.5 * f.size
                && f.table < 0
                && f.size <= 1.1 * msz
            {
                above.push(u32_ix(k));
            }
        }
        if clash {
            continue;
        }
        // (the header's line nearest the rule, then the narrow lines just above it -- a group label over some
        //  columns, never a caption or prose running across the table)
        {
            // (ByBaseDesc)
            num::sort_lt(&mut above, |l, r| frags[ix(*l)].base > frags[ix(*r)].base);
            let mut low_base: f32 = 1e9;
            let mut lines: usize = 0;
            for &k in above.iter() {
                let f = &frags[ix(k)];
                if f.base > ys[0] - 2.2 * f.size {
                    // (a table's title over it starts at its edge and runs across columns: not a header cell)
                    if f.x0 < lx0 + f.size && f.x1 - f.x0 > 0.4 * (lx1 - lx0) {
                        continue;
                    }
                    if low_base > 1e8 || f.base < low_base - 0.3 * f.size {
                        lines += 1;
                    }
                    low_base = low_base.min(f.base);
                    bands[0].push(k);
                    continue;
                }
                if low_base > 1e8 {
                    break;
                }
                if f.x0 < lx0 + f.size {
                    break; // (a line at the table's left edge above its header is a title)
                }
                let new_line = f.base < low_base - 0.3 * f.size;
                if new_line && (f.base < low_base - 1.6 * f.size || lines >= 3) {
                    break;
                }
                if f.x1 - f.x0 > 0.4 * (lx1 - lx0) {
                    break;
                }
                if new_line {
                    lines += 1;
                }
                low_base = low_base.min(f.base);
                bands[0].push(k);
            }
        }
        // the cells of a band: fragments that overlap across x merge into one cell
        let mut spans: Vec<Vec<Span>> = vec![Vec::new(); nb + 1];
        let mut maxc: usize = 0;
        let mut nonempty: usize = 0;
        for bi in 0..bands.len() {
            let mut sp: Vec<Span> = Vec::new();
            // (ByX)
            num::sort_lt(&mut bands[bi], |l, r| frags[ix(*l)].x0 < frags[ix(*r)].x0);
            for &k in bands[bi].iter() {
                let f = &frags[ix(k)];
                let ns = sp.len();
                if ns > 0 && f.x0 <= sp[ns - 1].x1 + 0.3 * f.size {
                    sp[ns - 1].x1 = sp[ns - 1].x1.max(f.x1);
                } else {
                    sp.push(Span { x0: f.x0, x1: f.x1 });
                }
            }
            if bi > 0 {
                if !sp.is_empty() {
                    nonempty += 1;
                }
                maxc = maxc.max(sp.len());
            }
            spans[bi] = sp;
        }
        if maxc < 2 || nonempty * 4 < nb * 3 {
            continue;
        }
        // the columns: from the body rows holding the most cells
        let mut full: usize = 0;
        let mut cols: Vec<Span> = vec![Span { x0: 1e9, x1: -1e9 }; maxc];
        for sp in spans[1..].iter() {
            if sp.len() != maxc {
                continue;
            }
            full += 1;
            for (ci, c) in sp.iter().enumerate() {
                cols[ci].x0 = cols[ci].x0.min(c.x0);
                cols[ci].x1 = cols[ci].x1.max(c.x1);
            }
        }
        // (no body row fills every column -- a statement's debit and credit are never both in one row: the header
        //  row holding the most cells gives the columns, when nearly every body cell falls in one of them)
        if full < 2 || full * 5 < nonempty * 2 {
            let mut wi: Option<usize> = None;
            for (bi, sp) in spans.iter().enumerate() {
                if sp.len() >= 3
                    && (match wi {
                        None => true,
                        Some(w) => sp.len() > spans[w].len(),
                    })
                {
                    wi = Some(bi);
                }
            }
            let w = match wi {
                Some(w) => w,
                None => continue,
            };
            if w > 1 {
                continue; // (the header: above the first rule or in the first band)
            }
            let ws = &spans[w];
            let mut hb: Vec<f32> = vec![0.0; ws.len() + 1];
            hb[0] = lx0;
            hb[ws.len()] = lx1;
            for ci in 1..ws.len() {
                hb[ci] = (ws[ci - 1].x1 + ws[ci].x0) / 2.0;
            }
            let mut fit: usize = 0;
            let mut all: usize = 0;
            for (bi, sp) in spans.iter().enumerate() {
                if bi == w || sp.len() < 2 {
                    continue;
                }
                for c in sp.iter() {
                    all += 1;
                    let mut crosses: usize = 0;
                    for ci in 1..ws.len() {
                        if c.x0 < hb[ci] && c.x1 > hb[ci] {
                            crosses += 1;
                        }
                    }
                    if crosses == 0 {
                        fit += 1;
                    }
                }
            }
            if all < 6 || fit * 10 < all * 9 {
                continue;
            }
            maxc = ws.len();
            cols = ws.clone();
            // (each column widened to the body cells centred in it: a long concept runs past its short header)
            for (bi, sp) in spans.iter().enumerate() {
                if bi == w || sp.len() < 2 {
                    continue;
                }
                for c in sp.iter() {
                    let cx = (c.x0 + c.x1) / 2.0;
                    for ci in 0..maxc {
                        if cx >= hb[ci] && cx < hb[ci + 1] {
                            cols[ci].x0 = cols[ci].x0.min(c.x0);
                            cols[ci].x1 = cols[ci].x1.max(c.x1);
                        }
                    }
                }
            }
        }
        let mut ok = true;
        for ci in 1..cols.len() {
            if cols[ci].x0 <= cols[ci - 1].x1 {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        let mut bounds: Vec<f32> = vec![0.0; maxc + 1];
        bounds[0] = lx0;
        bounds[maxc] = lx1;
        for ci in 1..maxc {
            bounds[ci] = (cols[ci - 1].x1 + cols[ci].x0) / 2.0;
        }
        // a header above the first rule only when its cells fall in two columns or more
        let take_head = spans[0].len() >= 2 && spans[0].len() <= maxc;
        let mut rows: Vec<Vec<Vec<u8>>> = Vec::new();
        let mut size: f32 = 0.0;
        let mut ty0 = ys[0];
        let tix = i32_ix(tables.len());
        let mut first_row = true;
        for bi in 0..bands.len() {
            if bands[bi].is_empty() || (bi == 0 && !take_head) {
                continue;
            }
            let is_first = first_row;
            first_row = false;
            let mut cells: Vec<Vec<u8>> = vec![Vec::new(); maxc];
            // top to bottom, then left to right (ByYX)
            num::sort_lt(&mut bands[bi], |l, r| {
                let fl = &frags[ix(*l)];
                let fr = &frags[ix(*r)];
                if (fl.base - fr.base).abs() > 0.3 * fl.size {
                    return fl.base < fr.base;
                }
                fl.x0 < fr.x0
            });
            let b = &bands[bi];
            if is_first {
                let mut grouped = false;
                for &k in b.iter() {
                    let f = &frags[ix(k)];
                    let mut ncov: usize = 0;
                    for ci in 0..maxc {
                        if !(f.x1 <= bounds[ci] || f.x0 >= bounds[ci + 1]) {
                            ncov += 1;
                        }
                    }
                    if ncov < 2 || ncov >= maxc {
                        continue;
                    }
                    for &k2 in b.iter() {
                        let g = &frags[ix(k2)];
                        if k2 != k && g.base > f.base + 0.5 * f.size && g.x0 < f.x1 && g.x1 > f.x0 {
                            grouped = true;
                        }
                    }
                }
                if grouped {
                    let mut grp: Vec<Vec<u8>> = vec![Vec::new(); maxc];
                    let mut own: Vec<Vec<u8>> = vec![Vec::new(); maxc];
                    for &k in b.iter() {
                        let f = &mut frags[ix(k)];
                        let mut ncov: usize = 0;
                        for ci in 0..maxc {
                            if !(f.x1 <= bounds[ci] || f.x0 >= bounds[ci + 1]) {
                                ncov += 1;
                            }
                        }
                        for ci in 0..maxc {
                            if f.x1 <= bounds[ci] || f.x0 >= bounds[ci + 1] {
                                continue;
                            }
                            let c = if ncov >= 2 { &mut grp[ci] } else { &mut own[ci] };
                            if !c.is_empty() {
                                c.push(b' ');
                            }
                            c.extend_from_slice(&f.text);
                        }
                        f.table = tix;
                        size = size.max(f.size);
                        ty0 = ty0.min(f.y0);
                    }
                    let mut row1: Vec<Vec<u8>> = Vec::with_capacity(maxc);
                    let mut row2: Vec<Vec<u8>> = Vec::with_capacity(maxc);
                    for ci in 0..maxc {
                        row1.push(if !grp[ci].is_empty() { grp[ci].clone() } else { own[ci].clone() });
                        row2.push(own[ci].clone());
                    }
                    rows.push(row1);
                    rows.push(row2);
                    continue;
                }
            }
            // (a section row is a label: a lone figure, "(22,500)", is a cell of its column)
            let lettered = {
                let mut l = false;
                for &k in b.iter() {
                    if script::has_letter(&frags[ix(k)].text) {
                        l = true;
                        break;
                    }
                }
                l
            };
            let section = spans[bi].len() == 1 && lettered && {
                let sp = spans[bi][0];
                let mut ncov: usize = 0;
                for ci in 0..maxc {
                    if !(sp.x1 <= bounds[ci] || sp.x0 >= bounds[ci + 1]) {
                        ncov += 1;
                    }
                }
                // (or a lone bold label, every other cell of the row empty: "Hemogram")
                let mut all_bold = true;
                for &k in b.iter() {
                    if !frags[ix(k)].bold {
                        all_bold = false;
                    }
                }
                ncov >= 2 || (all_bold && maxc >= 2)
            };
            for &k in b.iter() {
                let f = &mut frags[ix(k)];
                for ci in 0..maxc {
                    if !section && (f.x1 <= bounds[ci] || f.x0 >= bounds[ci + 1]) {
                        continue;
                    }
                    let c = &mut cells[ci];
                    if !c.is_empty() {
                        c.push(b' ');
                    }
                    c.extend_from_slice(&f.text);
                }
                f.table = tix;
                size = size.max(f.size);
                if bi == 0 {
                    ty0 = ty0.min(f.y0);
                }
            }
            rows.push(cells);
        }
        let cb: Vec<[f32; 2]> = (0..maxc).map(|ci| [bounds[ci], bounds[ci + 1]]).collect();
        tables.push(TableOut { x0: lx0, y0: ty0, x1: lx1, y1: ys[nb], rows, size, cols: cb, ruled: false });
    }
    released
}

/// The filled rectangles of a page joined row by row: a row's background painted one cell at a time, end to end at
/// the same height, is one band.
pub fn merge_fill_rows(fills: &mut [Rule]) -> Vec<Rule> {
    let mut xs: Vec<Rule> = fills.to_vec();
    // (ByYX)
    num::sort_lt(&mut xs, |l, r| {
        if (l.y0 - r.y0).abs() > 1.0 {
            return l.y0 < r.y0;
        }
        l.x0 < r.x0
    });
    let mut out: Vec<Rule> = Vec::new();
    for r in xs.iter() {
        if let Some(l) = out.last_mut() {
            if (l.y0 - r.y0).abs() <= 1.0 && (l.y1 - r.y1).abs() <= 1.0 && r.x0 <= l.x1 + 2.0 && r.x0 >= l.x0 {
                l.x1 = l.x1.max(r.x1);
                continue;
            }
        }
        out.push(*r);
    }
    out
}

/// A header whose cells wrap: the table's first two rows are the two lines of the same header row -- the first holds
/// the upper line of only some cells (the others, set on one line, sit low), the second has every cell and continues
/// each of those with a bracket ("SGK işçi payı" over "(%14)"). They are one row.
pub fn merge_wrapped_header(tables: &mut [TableOut]) {
    for t in tables.iter_mut() {
        if t.rows.len() < 3 {
            continue;
        }
        if t.rows[0].len() != t.rows[1].len() || t.rows[0].len() < 3 {
            continue;
        }
        let mut up: usize = 0;
        let mut ok = true;
        for (c0, c1) in t.rows[0].iter().zip(t.rows[1].iter()) {
            if c1.is_empty() {
                ok = false;
            }
            if c0.is_empty() {
                continue;
            }
            up += 1;
            if !(!c1.is_empty() && c1[0] == b'(') {
                ok = false;
            }
        }
        if !ok || up == 0 || up * 2 > t.rows[0].len() {
            continue;
        }
        for ci in 0..t.rows[0].len() {
            if !t.rows[0][ci].is_empty() {
                let joined = [&t.rows[0][ci][..], &b" "[..], &t.rows[1][ci][..]].concat();
                t.rows[1][ci] = joined;
            }
        }
        t.rows.remove(0);
    }
}

/// A first column of row-group labels: each label is set centred beside the rows it spans, so it stands on the middle
/// row of its group (odd groups of three or more); the group is the rows around it, and the label repeats in each. The
/// groups tile the body from its first row, so each one's size follows from where its label stands. A last row that
/// holds a label and a figure with empty cells between is a total, its label spanning them.
pub fn fill_label_columns(tables: &mut [TableOut]) {
    for t in tables.iter_mut() {
        let n = t.rows.len();
        if n < 5 || t.cols.len() < 3 {
            continue;
        }
        let mut ok = true;
        for row in t.rows.iter() {
            if row.len() != t.cols.len() {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        let nc = t.cols.len();
        // (the body: rows 1.. with a middle column filled in every row but a total)
        let mut last = n; // one past the group rows
        if !t.rows[n - 1][0].is_empty() && t.rows[n - 1][1].is_empty() && !t.rows[n - 1][nc - 1].is_empty() {
            last = n - 1;
        }
        let mut s: usize = 1;
        let mut nlab: usize = 0;
        let mut q: usize = 1;
        while q < last {
            if t.rows[q][0].is_empty() {
                q += 1; // (the Zig's continue expression)
                continue;
            }
            nlab += 1;
            if q < s {
                ok = false;
                break;
            }
            let g = 2 * (q - s) + 1;
            if g < 3 || s + g > last {
                ok = false;
                break;
            }
            // (every row of the group has its other cells, and none of them a label of its own)
            for r in s..s + g {
                if r != q && !t.rows[r][0].is_empty() {
                    ok = false;
                }
                if t.rows[r][1].is_empty() {
                    ok = false;
                }
            }
            if !ok {
                break;
            }
            s += g;
            q += 1; // (the Zig's continue expression)
        }
        if !ok || nlab < 2 || s != last {
            continue;
        }
        // (fill: each group takes its label)
        let mut gs: usize = 1;
        let mut qq: usize = 1;
        while qq < last {
            if t.rows[qq][0].is_empty() {
                qq += 1; // (the Zig's continue expression)
                continue;
            }
            let g = 2 * (qq - gs) + 1;
            let lab = t.rows[qq][0].clone();
            for r in gs..gs + g {
                t.rows[r][0] = lab.clone();
            }
            gs += g;
            qq = gs - 1;
            qq += 1; // (the Zig's continue expression)
        }
        if last < n {
            let row = &mut t.rows[n - 1];
            for c in 1..nc - 1 {
                row[c] = row[0].clone();
            }
        }
    }
}

/// A group label over some of a table's columns, set just above its header ("Wymagania" centred over "min." and
/// "maks."): the header becomes two rows -- the label over the columns it covers, the header cell itself elsewhere --
/// with the old header row under it.
pub fn group_headers(frags: &mut [Frag], tables: &mut Vec<TableOut>) {
    for (ti, t) in tables.iter_mut().enumerate() {
        if t.rows.len() < 2 || t.cols.len() < 3 || t.rows[0].len() != t.cols.len() {
            continue;
        }
        let n = t.cols.len();
        let mut lab: Vec<Vec<u8>> = vec![Vec::new(); n];
        let mut found: Vec<usize> = Vec::new();
        for (k, f) in frags.iter().enumerate() {
            if f.text.is_empty() || f.table >= 0 {
                continue;
            }
            if f.y1 > t.y0 + 1.0 || f.y1 < t.y0 - 1.8 * f.size {
                continue;
            }
            if f.size > 1.1 * t.size || f.x1 - f.x0 > 0.6 * (t.x1 - t.x0) {
                continue;
            }
            // (a label of a few words inside the table's width, never a caption starting at its edge)
            if prose_words(&f.text) > 4 || f.x0 < t.x0 + f.size || f.x1 > t.x1 - f.size {
                continue;
            }
            // (a caption is centred on the whole table; a group label on its own columns)
            if ((f.x0 + f.x1) / 2.0 - (t.x0 + t.x1) / 2.0).abs() < 0.1 * (t.x1 - t.x0) {
                continue;
            }
            let mut c0: usize = n;
            let mut c1: usize = 0;
            for (ci, c) in t.cols.iter().enumerate() {
                if f.x1 > c[0] && f.x0 < c[1] {
                    c0 = c0.min(ci);
                    c1 = ci;
                }
            }
            if c0 >= n || c1 == c0 || c1 - c0 + 1 >= n {
                continue;
            }
            // (centred over the columns it covers, as a group label is; a caption starts at the table's edge)
            let mid = (t.cols[c0][0] + t.cols[c1][1]) / 2.0;
            let w = t.cols[c1][1] - t.cols[c0][0];
            if ((f.x0 + f.x1) / 2.0 - mid).abs() > 0.15 * w {
                continue;
            }
            for ci in c0..c1 + 1 {
                lab[ci] = f.text.clone();
            }
            found.push(k);
        }
        if found.is_empty() {
            continue;
        }
        let mut top: Vec<Vec<u8>> = Vec::with_capacity(n);
        for ci in 0..n {
            top.push(if !lab[ci].is_empty() { lab[ci].clone() } else { t.rows[0][ci].clone() });
        }
        t.rows.insert(0, top);
        for &k in found.iter() {
            frags[k].table = i32_ix(ti);
            t.y0 = t.y0.min(frags[k].y0);
        }
    }
}

// A table drawn WITHOUT lines: at least three consecutive rows, each holding two or more fragments, whose
// fragments fall into the same columns (the empty vertical bands they leave), and whose cells are short --
// mostly three words or fewer, which is what tells a table from two or three columns of prose.
// (In the Zig this comment heads findAlignedTables, which tables2.rs ports.)

/// Words of running text, counting two characters as a word in scripts written without spaces.
pub fn prose_words(t: &[u8]) -> usize {
    let mut n = word_count(t);
    let it = match num::cps(t) {
        Some(it) => it,
        None => return n,
    };
    let mut ns: usize = 0;
    for cp in it {
        if script::is_no_space_cp(cp) {
            ns += 1;
        }
    }
    n += ns / 2;
    n
}

/// The words of a text: runs of bytes between spaces.
pub fn word_count(t: &[u8]) -> usize {
    let mut n: usize = 0;
    let mut in_word = false;
    for &c in t.iter() {
        if c == b' ' {
            in_word = false;
        } else if !in_word {
            in_word = true;
            n += 1;
        }
    }
    n
}
