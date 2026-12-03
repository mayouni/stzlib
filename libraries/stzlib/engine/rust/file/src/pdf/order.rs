//! The reading order and the line tests the blocks are built with, ported from pdf.zig lines 5992-6729 at stzlib
//! 9f08c4dec: the recursive XY cut (`xycut`, `bridgeSplit`, `gutterAt`, `hasGutter`, `spanY`, `medSize`,
//! `gutterSplit`), broken words (`dehyphen`, `compoundBreak`), `hasLower`, `startsQuote`, `dropLineNumbers`,
//! `isMonoProse`, the list markers (`startsListMarker`, `otherListMarker`) and page furniture (`normFurniture`,
//! `isPageNumber`, `pageNumberAnyLanguage`).
//!
//! xycut and the functions it calls recurse with the Zig's bound: a region deeper than 60 cuts is read as it is.

use super::model::Frag;
use super::num;
use super::script::{is_ltr_cp, is_mark_cp, is_no_space_cp, is_rtl_cp, is_script_digit};
use super::syntax::is_int;

/// A unit index (the Zig indexes its slices with a u32 widened to usize).
fn ix(k: u32) -> usize {
    usize::try_from(k).expect("pdf: a unit index")
}

/// A character as the u32 code point the script helpers compare.
fn ch(c: char) -> u32 {
    u32::from(c)
}

// Reading order: a recursive XY cut. A vertical gutter splits columns (left first); without one, units wider
// than most of the region (a title over two columns) become their own strips so they do not interleave the
// columns; otherwise the region is read strip by strip from the top.
pub fn xycut(units: &mut [Frag], ids: &mut [u32], out: &mut Vec<u32>, aside: &mut Vec<u32>, depth: u32) {
    if ids.len() <= 1 || depth > 60 {
        out.extend_from_slice(ids);
        return;
    }
    let mut rx0: f32 = 1e9;
    let mut rx1: f32 = -1e9;
    let mut med: f32 = 0.0;
    for &k in ids.iter() {
        rx0 = rx0.min(units[ix(k)].x0);
        rx1 = rx1.max(units[ix(k)].x1);
        med += units[ix(k)].size;
    }
    med /= num::f32_of_usize(ids.len());
    // vertical gutter
    if gutter_split(units, ids, med, out, aside, depth) {
        return;
    }
    // spanning units
    let rw = rx1 - rx0;
    let mut wide: usize = 0;
    for &k in ids.iter() {
        if units[ix(k)].x1 - units[ix(k)].x0 > 0.6 * rw {
            wide += 1;
        }
    }
    if wide > 0 && wide < ids.len() {
        let mut narrow: Vec<u32> = Vec::new();
        for &k in ids.iter() {
            if units[ix(k)].x1 - units[ix(k)].x0 <= 0.6 * rw {
                narrow.push(k);
            }
        }
        if let Some(ng) = gutter_at(units, &narrow, med) {
            let mut sorted: Vec<u32> = ids.to_vec();
            num::sort_lt(&mut sorted, |l, r| units[ix(*l)].y0 < units[ix(*r)].y0);
            let mut seg: Vec<u32> = Vec::new();
            for &k in &sorted {
                // (a wide unit spans only when it crosses the narrow units' gutter: a wide line of the right-hand
                //  box beside a narrow one is part of that box)
                let spans = {
                    let u = &units[ix(k)];
                    u.x1 - u.x0 > 0.6 * rw && u.x0 < ng && u.x1 > ng
                };
                if spans {
                    xycut(units, &mut seg, out, aside, depth + 1);
                    seg = Vec::new();
                    out.push(k);
                } else {
                    seg.push(k);
                }
            }
            xycut(units, &mut seg, out, aside, depth + 1);
            return;
        }
    }
    // a gutter that a few lines cross (a title, a date line, a heading, a footer): the stretches between those
    // lines are read on their own, each with its own gutter, and each bridging line where it falls
    if bridge_split(units, ids, med, rx0, rx1, out, aside, depth) {
        return;
    }
    // strips from the top
    let mut sorted: Vec<u32> = ids.to_vec();
    num::sort_lt(&mut sorted, |l, r| {
        if (units[ix(*l)].y0 - units[ix(*r)].y0).abs() > 0.5 {
            return units[ix(*l)].y0 < units[ix(*r)].y0;
        }
        units[ix(*l)].x0 < units[ix(*r)].x0
    });
    // the widest horizontal gap between strips cuts first: a band of boxes side by side between two full-width
    // tables then becomes a region of its own and finds its gutter (peeling one strip from the top read such
    // boxes line by line across both)
    {
        let mut bot: f32 = units[ix(sorted[0])].y1;
        let mut best_gap: f32 = 0.0;
        let mut best_at: usize = 0;
        let mut nstrips: usize = 1;
        for q in 1..sorted.len() {
            let u = &units[ix(sorted[q])];
            if u.y0 > bot + 0.05 * med {
                nstrips += 1;
                let gap = u.y0 - bot;
                if gap > best_gap {
                    best_gap = gap;
                    best_at = q;
                }
            }
            bot = bot.max(u.y1);
        }
        if nstrips >= 3 && best_at > 0 && best_gap >= 0.8 * med {
            xycut(units, &mut sorted[0..best_at], out, aside, depth + 1);
            xycut(units, &mut sorted[best_at..], out, aside, depth + 1);
            return;
        }
    }
    let mut bottom: f32 = units[ix(sorted[0])].y1;
    let mut k: usize = 1;
    while k < sorted.len() {
        if units[ix(sorted[k])].y0 > bottom + 0.05 * med {
            break;
        }
        bottom = bottom.max(units[ix(sorted[k])].y1);
        k += 1;
    }
    if k == sorted.len() {
        // one strip: left to right
        num::sort_lt(&mut sorted, |l, r| units[ix(*l)].x0 < units[ix(*r)].x0);
        out.extend_from_slice(&sorted);
        return;
    }
    xycut(units, &mut sorted[0..k], out, aside, depth + 1);
    xycut(units, &mut sorted[k..], out, aside, depth + 1);
}

// Two boxes side by side with lines crossing between them: the x where the ink crossing is lowest, over a run at
// least 1.2 sizes wide, carrying at most a fifth of the region's ink height. Both sides must hold lines of a third
// of the region's width or more -- a column of labels beside its values is a table, not two boxes.
#[allow(clippy::too_many_arguments)]
pub fn bridge_split(
    units: &mut [Frag],
    ids: &[u32],
    med: f32,
    rx0: f32,
    rx1: f32,
    out: &mut Vec<u32>,
    aside: &mut Vec<u32>,
    depth: u32,
) -> bool {
    if ids.len() < 6 {
        return false;
    }
    let rw = rx1 - rx0;
    if rw < 10.0 * med {
        return false;
    }
    let mut ink: f32 = 0.0;
    for &k in ids {
        ink += units[ix(k)].y1 - units[ix(k)].y0;
    }
    if ink <= 0.0 {
        return false;
    }
    let n: usize = num::usize_of(f64::from(rw.ceil()));
    // (the Zig's allocation fails with OutOfMemory on a region too wide to hold; this refuses the call the same way,
    //  where Rust's own allocation would end the process)
    let mut cov: Vec<f32> = Vec::new();
    if cov.try_reserve_exact(n + 1).is_err() {
        panic!("pdf: no memory for the crossing ink of a region {n} points wide");
    }
    cov.resize(n + 1, 0.0);
    for &k in ids {
        let u = &units[ix(k)];
        let h = u.y1 - u.y0;
        let mut i: usize = num::usize_of(f64::from(0.0f32.max((u.x0 - rx0).floor())));
        let j: usize = n.min(num::usize_of(f64::from(0.0f32.max((u.x1 - rx0).ceil()))));
        while i < j {
            cov[i] += h;
            i += 1;
        }
    }
    // the widest run of low crossing ink, away from both edges
    let limit = 0.2 * ink;
    let mut best_lo: usize = 0;
    let mut best_hi: usize = 0;
    let mut i: usize = 0;
    while i <= n {
        if cov[i] > limit {
            i += 1;
            continue;
        }
        // (a crossing or a limit that is no number is neither above the limit nor at or below it: the Zig loops
        //  here forever; this port refuses the call instead)
        if cov[i].is_nan() || limit.is_nan() {
            panic!("pdf: the ink crossing a region is not a number");
        }
        let lo = i;
        while i <= n && cov[i] <= limit {
            i += 1;
        }
        if lo == 0 || i > n {
            continue; // a margin, not a gutter
        }
        if i - lo > best_hi - best_lo {
            best_lo = lo;
            best_hi = i;
        }
    }
    if num::f32_of_usize(best_hi - best_lo) < 1.2 * med {
        return false;
    }
    // the gutter: the lowest point of the run
    let mut g = best_lo;
    for x in best_lo..best_hi {
        if cov[x] < cov[g] {
            g = x;
        }
    }
    let gx = rx0 + num::f32_of_usize(g) + 0.5;
    let mut nb: usize = 0;
    let mut lw: f32 = 0.0;
    let mut rwid: f32 = 0.0;
    let mut ly: [f32; 2] = [1e9, -1e9];
    let mut ry: [f32; 2] = [1e9, -1e9];
    for &k in ids {
        let u = &units[ix(k)];
        if u.x0 < gx && u.x1 > gx {
            nb += 1;
        } else if u.x1 <= gx {
            lw = lw.max(u.x1 - u.x0);
            ly = [ly[0].min(u.y0), ly[1].max(u.y1)];
        } else {
            rwid = rwid.max(u.x1 - u.x0);
            ry = [ry[0].min(u.y0), ry[1].max(u.y1)];
        }
    }
    // nothing crosses the gutter, though a few lines run into the gap so the plain gutter test missed it: the
    // left side, then the right
    if nb == 0 {
        if lw < rw / 3.0 || rwid < rw / 3.0 {
            return false;
        }
        if ly[1].min(ry[1]) - ly[0].max(ry[0]) <= 0.0 {
            return false;
        }
        let mut ls: Vec<u32> = Vec::new();
        let mut rs: Vec<u32> = Vec::new();
        for &k in ids {
            if units[ix(k)].x1 <= gx {
                ls.push(k);
            } else {
                rs.push(k);
            }
        }
        if ls.is_empty() || rs.is_empty() {
            return false;
        }
        xycut(units, &mut ls, out, aside, depth + 1);
        xycut(units, &mut rs, out, aside, depth + 1);
        return true;
    }
    // a narrow side is a box only when it holds a gutter of its own (a small key/value box); a single column of
    // labels beside its values is a table, not two boxes
    if lw < rw / 3.0 || rwid < rw / 3.0 {
        let mut ls: Vec<u32> = Vec::new();
        let mut rs: Vec<u32> = Vec::new();
        for &k in ids {
            let u = &units[ix(k)];
            if u.x1 <= gx {
                ls.push(k);
            } else if u.x0 >= gx {
                rs.push(k);
            }
        }
        if lw < rw / 3.0 && !has_gutter(units, &ls, med) {
            return false;
        }
        if rwid < rw / 3.0 && !has_gutter(units, &rs, med) {
            return false;
        }
    }
    if ly[1].min(ry[1]) - ly[0].max(ry[0]) <= 0.0 {
        return false;
    }
    let mut sorted: Vec<u32> = ids.to_vec();
    num::sort_lt(&mut sorted, |l, r| units[ix(*l)].y0 < units[ix(*r)].y0);
    let mut seg: Vec<u32> = Vec::new();
    for &k in &sorted {
        let crosses = {
            let u = &units[ix(k)];
            u.x0 < gx && u.x1 > gx
        };
        if crosses {
            xycut(units, &mut seg, out, aside, depth + 1);
            seg = Vec::new();
            out.push(k);
        } else {
            seg.push(k);
        }
    }
    xycut(units, &mut seg, out, aside, depth + 1);
    true
}

pub fn gutter_at(units: &[Frag], ids: &[u32], med: f32) -> Option<f32> {
    if ids.len() < 2 {
        return None;
    }
    let mut sorted: Vec<u32> = ids.to_vec();
    num::sort_lt(&mut sorted, |l, r| units[ix(*l)].x0 < units[ix(*r)].x0);
    let mut right: f32 = units[ix(sorted[0])].x1;
    let mut best: f32 = 0.0;
    let mut at: Option<f32> = None;
    for &k in &sorted[1..] {
        let gap = units[ix(k)].x0 - right;
        if gap > best {
            best = gap;
            at = Some((units[ix(k)].x0 + right) / 2.0);
        }
        right = right.max(units[ix(k)].x1);
    }
    if best >= 1.2 * med {
        return at;
    }
    None
}

pub fn has_gutter(units: &[Frag], ids: &[u32], med: f32) -> bool {
    gutter_at(units, ids, med).is_some()
}

pub fn span_y(units: &[Frag], ids: &[u32]) -> [f32; 2] {
    let mut y0: f32 = 1e9;
    let mut y1: f32 = -1e9;
    for &k in ids {
        y0 = y0.min(units[ix(k)].y0);
        y1 = y1.max(units[ix(k)].y1);
    }
    [y0, y1]
}

pub fn med_size(units: &[Frag], ids: &[u32]) -> f32 {
    if ids.is_empty() {
        return 0.0;
    }
    // (the Zig's buffer holds 512 sizes: the median of the first 512 units)
    let n = ids.len().min(512);
    let mut buf: Vec<f32> = Vec::with_capacity(n);
    for &k in &ids[0..n] {
        buf.push(units[ix(k)].size);
    }
    num::sort_lt(&mut buf, |l, r| l < r);
    buf[n / 2]
}

pub fn gutter_split(
    units: &mut [Frag],
    ids: &[u32],
    med: f32,
    out: &mut Vec<u32>,
    aside: &mut Vec<u32>,
    depth: u32,
) -> bool {
    let at = match gutter_at(units, ids, med) {
        Some(v) => v,
        None => return false,
    };
    let mut l: Vec<u32> = Vec::new();
    let mut r: Vec<u32> = Vec::new();
    for &k in ids {
        if units[ix(k)].x1 <= at {
            l.push(k);
        } else {
            r.push(k);
        }
    }
    if l.is_empty() || r.is_empty() {
        return false;
    }
    let ly = span_y(units, &l);
    let ry = span_y(units, &r);
    // two columns stand SIDE BY SIDE: units on different rows (a centred byline above a heading) are not columns
    if ly[1].min(ry[1]) - ly[0].max(ry[0]) <= 0.0 {
        return false;
    }
    // the left column runs on below everything on the right and, somewhere below the right column's end, a gap
    // sets the rest apart: the columns end at that gap, and what follows (a heading, a caption, a table's title)
    // is read after BOTH columns
    {
        let mut below: Vec<u32> = l.clone();
        num::sort_lt(&mut below, |x, y| units[ix(*x)].y0 < units[ix(*y)].y0);
        let mut right_beyond = false;
        for &k in &r {
            if units[ix(k)].x1 > at {
                right_beyond = true;
            }
        }
        let mut cut_y: Option<f32> = None;
        let mut prev_y1: f32 = -1e9;
        for &k in &below {
            let u = &units[ix(k)];
            if u.y0 > ry[1] + 0.2 * med && prev_y1 > -1e8 && u.y0 - prev_y1 >= 1.0 * med {
                cut_y = Some(u.y0 - 0.1);
                break;
            }
            prev_y1 = prev_y1.max(u.y1);
        }
        if right_beyond {
            if let Some(cy) = cut_y {
                let mut top: Vec<u32> = Vec::new();
                let mut tail: Vec<u32> = Vec::new();
                for &k in ids {
                    if units[ix(k)].y0 >= cy {
                        tail.push(k);
                    } else {
                        top.push(k);
                    }
                }
                let mut tail_left = true;
                for &k in &tail {
                    if units[ix(k)].x1 > at {
                        tail_left = false;
                    }
                }
                if tail_left && !top.is_empty() && !tail.is_empty() {
                    xycut(units, &mut top, out, aside, depth + 1);
                    xycut(units, &mut tail, out, aside, depth + 1);
                    return true;
                }
            }
        }
    }
    // a narrower right column in smaller type, shorter than the left one, is an aside: it is read after the flow
    let lm = med_size(units, &l);
    let rm = med_size(units, &r);
    if rm < 0.95 * lm && ry[1] - ry[0] < ly[1] - ly[0] && r.len() < l.len() {
        xycut(units, &mut l, out, aside, depth + 1);
        aside.extend_from_slice(&r);
        return true;
    }
    xycut(units, &mut l, out, aside, depth + 1);
    xycut(units, &mut r, out, aside, depth + 1);
    true
}

// The bytes to drop when a text ends with a word broken by a hyphen ("versorgungs-" or "versorgungs -"): 0 when
// it does not. Only a letter before the hyphen counts, so a dash after a number or a space-separated dash stays.
pub fn dehyphen(t: &[u8]) -> usize {
    if t.len() < 3 {
        return 0;
    }
    let mut n: usize;
    let mut e = t.len();
    if t[e - 1] == b'-' {
        n = 1;
        e -= 1;
    } else if e >= 3 && t[e - 2] == 0xC2 && t[e - 1] == 0xAD {
        n = 2;
        e -= 2;
    } else if e >= 4 && t[e - 3] == 0xE2 && t[e - 2] == 0x80 && t[e - 1] == 0x90 {
        // (U+2010, the hyphen an ActualText gives for a hyphen drawn at a line end)
        n = 3;
        e -= 3;
    } else {
        return 0;
    }
    if e > 0 && t[e - 1] == b' ' {
        n += 1;
        e -= 1;
    }
    if e == 0 {
        return 0;
    }
    let c = t[e - 1];
    if !(c.is_ascii_alphabetic() || c >= 0x80) {
        return 0;
    }
    if e >= 2 && t[e - 2] == b' ' {
        return 0; // a one-letter word before a dash is not a broken word
    }
    if compound_break(t) {
        return 0;
    }
    n
}

// TRUE when a text ends with a compound broken after one of its own hyphens ("two-hundred-"): the hyphen is
// part of the word and stays when the line is joined.
pub fn compound_break(t: &[u8]) -> bool {
    let mut e = t.len();
    while e > 0 && t[e - 1] == b' ' {
        e -= 1;
    }
    if e < 3 || t[e - 1] != b'-' {
        return false;
    }
    let mut k = e - 1;
    while k > 0 && t[k - 1] != b' ' && t[k - 1] != b'\n' {
        k -= 1;
    }
    let word = &t[k..e - 1];
    !word.is_empty() && word[word.len() - 1].is_ascii_alphabetic() && word.contains(&b'-')
}

pub fn has_lower(t: &[u8]) -> bool {
    let it = match num::cps(t) {
        Some(it) => it,
        None => return true,
    };
    for cp in it {
        if cp < 128 && u8::try_from(cp).is_ok_and(|b| b.is_ascii_lowercase()) {
            return true;
        }
        if (0xDF..=0xFF).contains(&cp) && cp != 0xF7 {
            return true;
        }
    }
    false
}

pub fn starts_quote(t: &[u8]) -> bool {
    let qs: [&str; 6] = ["\"", "'", "\u{201C}", "\u{2018}", "\u{00AB}", "\u{201E}"];
    for q in qs {
        if t.starts_with(q.as_bytes()) {
            return true;
        }
    }
    false
}

/// std.fmt.parseInt(u32, t, 10) of a text of digits; None where the Zig errs.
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

// Line numbers in a gutter: a column of monospaced integers counting up, each beside a monospaced line of code.
pub fn drop_line_numbers(frags: &mut [Frag]) {
    let mut n: usize = 0;
    let mut beside: usize = 0;
    for f in frags.iter() {
        if !f.mono || !is_int(&f.text) || f.text.len() > 5 {
            continue;
        }
        n += 1;
        for o in frags.iter() {
            if o.mono
                && !is_int(&o.text)
                && (o.base - f.base).abs() < 0.3 * f.size
                && o.x0 > f.x1
                && o.x0 - f.x1 < 12.0 * f.size
            {
                beside += 1;
                break;
            }
        }
    }
    if n < 3 || beside * 2 < n {
        return;
    }
    // the numbers, top to bottom, count up by one (a column of figures in code does not)
    // (the Zig's buffer holds 4096 of them: the rest are left out)
    const VALS_CAP: usize = 4096;
    let mut vals: Vec<[f32; 2]> = Vec::new();
    let mut m: usize = 0;
    for f in frags.iter() {
        if !f.mono || !is_int(&f.text) || f.text.len() > 5 || m >= VALS_CAP {
            continue;
        }
        vals.push([f.base, num::f32_of_u32(parse_u32(&f.text).unwrap_or(0))]);
        m += 1;
    }
    num::sort_lt(&mut vals, |l, r| l[0] < r[0]);
    let mut steps: usize = 0;
    for q in 1..m {
        if vals[q][1] - vals[q - 1][1] == 1.0 {
            steps += 1;
        }
    }
    if steps * 10 < (m - 1) * 8 {
        return;
    }
    for f in frags.iter_mut() {
        if f.mono && is_int(&f.text) && f.text.len() <= 5 {
            f.text = Vec::new();
        }
    }
}

// A block in a monospaced font that reads as prose: at least two sentence ends, and code punctuation in under
// one character in a hundred.
pub fn is_mono_prose(t: &[u8]) -> bool {
    let mut ends: usize = 0;
    let mut punct: usize = 0;
    for (i, &c) in t.iter().enumerate() {
        if (c == b'.' || c == b'?' || c == b'!') && (i + 1 == t.len() || t[i + 1] == b' ' || t[i + 1] == b'\n') {
            ends += 1;
        }
        match c {
            b'{' | b'}' | b'[' | b']' | b'(' | b')' | b';' | b'=' | b'<' | b'>' | b'#' | b'$' | b'_' | b'"' | b'*'
            | b'/' | b'\\' => punct += 1,
            _ => {}
        }
    }
    ends >= 2 && punct * 100 < t.len()
}

pub fn starts_list_marker(t: &[u8]) -> usize {
    // returns the byte length of the marker (with its trailing space), 0 when the text does not start a list item
    let bullets: &[&str] = &[
        "\u{2022}", "\u{25E6}", "\u{25AA}", "\u{25CF}", "\u{25CB}", "\u{25A0}", "\u{2023}", "\u{2043}", "\u{2013}",
        "\u{2192}", "\u{2713}", "\u{2714}", "-", "*", "\u{00B7}", "\u{203B}", "\u{25C6}", "\u{25C7}", "\u{25B6}",
        "\u{25BA}", "\u{27A2}", "\u{2014}", "\u{25A1}", "\u{2610}", "\u{2611}", "\u{2612}", "\u{30FB}",
    ];
    if let Some(n) = other_list_marker(t) {
        return n;
    }
    for b in bullets {
        let b = b.as_bytes();
        if t.starts_with(b) {
            let mut e = b.len();
            if e < t.len() && t[e] == b' ' {
                e += 1;
            } else if b.len() == 1 {
                return 0;
            }
            return e;
        }
    }
    // a check box typed in ASCII: "[x] ", "[X] " or "[ ] "
    if t.len() >= 5 && t[0] == b'[' && t[2] == b']' && t[3] == b' ' && (t[1] == b'x' || t[1] == b'X' || t[1] == b' ') {
        return 4;
    }
    // a bracketed marker: (a) (iv) (12) or [3], then a space
    if t.len() >= 4 && (t[0] == b'(' || t[0] == b'[') {
        let close: u8 = if t[0] == b'(' { b')' } else { b']' };
        let mut j: usize = 1;
        let mut digits = true;
        let mut letters = true;
        while j < t.len() && j <= 4 && t[j] != close {
            if !(t[j] >= b'0' && t[j] <= b'9') {
                digits = false;
            }
            if !t[j].is_ascii_lowercase() {
                letters = false;
            }
            j += 1;
        }
        let n = j - 1;
        // (std.mem.indexOfNone(t[1..j], "ivxlc") == null: every byte of it is a roman digit)
        let all_roman = t[1..j].iter().all(|c| b"ivxlc".contains(c));
        let ok_inner = n >= 1 && (digits || (letters && (n == 1 || all_roman)));
        // (a square bracket holds a number only: [a] is an editor's note, not a list)
        if ok_inner && !(close == b']' && !digits) && j + 1 < t.len() && t[j] == close && t[j + 1] == b' ' {
            return j + 2;
        }
    }
    // the decimal digits of another script (Arabic-Indic, Persian, Devanagari, Bengali, Thai, Khmer ...), then a full
    // stop, a bracket, a dash or the Urdu full stop, then a space
    {
        let mut j: usize = 0;
        let mut nd: usize = 0;
        while j + 1 < t.len() && nd < 3 {
            let sl = match num::seq_len(t[j]) {
                Some(sl) => sl,
                None => break,
            };
            if sl < 2 || j + sl > t.len() {
                break;
            }
            let cp = match num::decode1(&t[j..j + sl]) {
                Some(cp) => cp,
                None => break,
            };
            if !is_script_digit(cp) {
                break;
            }
            j += sl;
            nd += 1;
        }
        if nd > 0 && j < t.len() {
            let mut m: usize = 0;
            if t[j] == b'.' || t[j] == b')' || t[j] == b'-' {
                m = 1;
            } else if t[j..].starts_with("\u{06D4}".as_bytes()) {
                m = 2;
            }
            if m > 0 && j + m < t.len() && t[j + m] == b' ' {
                return j + m + 1;
            }
        }
    }
    let mut i: usize = 0;
    while i < t.len() && i < 3 && t[i] >= b'0' && t[i] <= b'9' {
        i += 1;
    }
    if i == 0 {
        // a roman numeral, all lower or all upper case: i. ii. iv) ... XII.
        let mut r: usize = 0;
        let lower = !t.is_empty() && t[0].is_ascii_lowercase();
        let set: &[u8] = if lower { b"ivxlc" } else { b"IVXLC" };
        while r < t.len() && r < 5 && set.contains(&t[r]) {
            r += 1;
        }
        if r >= 1
            && r + 1 < t.len()
            && (t[r] == b'.' || t[r] == b')')
            && t[r + 1] == b' '
            && !(r == 1 && !lower && t[r] == b'.')
        {
            return r + 2;
        }
    }
    if i == 0 && t.len() >= 2 && t[0].is_ascii_lowercase() {
        i = 1;
    }
    if i > 0 && i + 1 < t.len() && (t[i] == b'.' || t[i] == b')') && t[i + 1] == b' ' {
        return i + 2;
    }
    // digits and a full stop, then the text itself: Chinese sets "1.本报告" with no space after the number
    if i > 0 && i + 3 < t.len() && t[i] == b'.' && t[i + 1] >= 0xE4 && t[i + 1] <= 0xE9 {
        return i + 1;
    }
    0
}

/// std.unicode.Utf8Iterator over a text already found valid: its code points in turn, and `i()`, the byte just past
/// the last one read (the Zig's `it.i`).
struct CpIter<'a> {
    chars: std::str::Chars<'a>,
    len: usize,
}

impl<'a> CpIter<'a> {
    fn new(s: &'a str) -> CpIter<'a> {
        CpIter { chars: s.chars(), len: s.len() }
    }

    fn next_cp(&mut self) -> Option<u32> {
        self.chars.next().map(u32::from)
    }

    fn i(&self) -> usize {
        self.len - self.chars.as_str().len()
    }
}

/// The CJK numerals one to ten.
const CJK_NUMERALS: [u32; 10] = [0x4E00, 0x4E8C, 0x4E09, 0x56DB, 0x4E94, 0x516D, 0x4E03, 0x516B, 0x4E5D, 0x5341];

// List markers in the conventions documents in many languages use, each followed by a space (or, for a full-width
// CJK marker, by the text itself): "1.1" / "1.1." / "2.3.4", "1-", "1.ª" / "1.º", "（1）" / "（一）", a letter of any
// script in brackets "(क)" / "(א)", a single non-Latin letter then "." or ")" ("א.", "б)", "α)").
pub fn other_list_marker(t: &[u8]) -> Option<usize> {
    // multi-level decimal and dash forms
    {
        let mut i: usize = 0;
        let mut groups: usize = 0;
        let mut numberlike = false; // "850.00": a group of three digits, or a later group with a leading zero
        while i < t.len() {
            let mut d: usize = 0;
            let gstart = i;
            while i < t.len() && t[i] >= b'0' && t[i] <= b'9' && d < 3 {
                d += 1;
                i += 1;
            }
            if d == 0 {
                break;
            }
            if d > 2 || (groups > 0 && d > 1 && t[gstart] == b'0') {
                numberlike = true;
            }
            groups += 1;
            if i < t.len() && t[i] == b'.' && i + 1 < t.len() && t[i + 1] >= b'0' && t[i + 1] <= b'9' {
                i += 1;
                continue;
            }
            break;
        }
        if groups >= 2 && !numberlike {
            let mut e = i;
            if e < t.len() && t[e] == b'.' {
                e += 1;
            }
            if e < t.len() && t[e] == b' ' {
                return Some(e + 1);
            }
        }
        if groups == 1 && i + 1 < t.len() && t[i] == b'-' && t[i + 1] == b' ' {
            return Some(i + 2);
        }
        // "1°" / "2º": a number and the ordinal sign, then a space
        if groups == 1
            && i + 2 < t.len()
            && (t[i..].starts_with("\u{00B0} ".as_bytes()) || t[i..].starts_with("\u{00BA} ".as_bytes()))
        {
            return Some(i + 3);
        }
        if groups == 1
            && i + 3 < t.len()
            && t[i] == b'.'
            && (t[i + 1..].starts_with("\u{00AA} ".as_bytes()) || t[i + 1..].starts_with("\u{00BA} ".as_bytes()))
        {
            return Some(i + 4);
        }
    }
    // the Persian "alef" marker, three letters: "الف)"
    // (the Zig's literal is 8 bytes, its answer 9: kept as the Zig has it)
    if t.starts_with("\u{0627}\u{0644}\u{0641}) ".as_bytes()) {
        return Some(9);
    }
    let s = match std::str::from_utf8(t) {
        Ok(s) => s,
        Err(_) => return None,
    };
    let mut it = CpIter::new(s);
    let c0 = it.next_cp()?;
    // a circled or bracketed digit as one character: "①", "❶", "⑴", "⒈" -- then a space, or the text itself in a
    // script written without spaces
    if (0x2460..=0x249B).contains(&c0) || (0x2776..=0x2793).contains(&c0) {
        let e = it.i();
        if e < t.len() && t[e] == b' ' {
            return Some(e + 1);
        }
        if t[e..].starts_with("\u{3000}".as_bytes()) {
            return Some(e + 3);
        }
        let mut it2 = num::cps(&t[e..])?;
        if let Some(nx) = it2.next() {
            if is_no_space_cp(nx) {
                return Some(e);
            }
        }
        return None;
    }
    // full-width digits then a full-width full stop, an ideographic comma or a full-width bracket ("１．", "２、",
    // "３）"), and a CJK numeral or a katakana letter then the ideographic comma ("一、", "イ、")
    {
        let mut nd: usize = 0;
        let mut cp = c0;
        while ((0xFF10..=0xFF19).contains(&cp) || (ch('0')..=ch('9')).contains(&cp)) && nd < 2 {
            nd += 1;
            cp = it.next_cp()?;
        }
        let cjk_num = CJK_NUMERALS.contains(&c0);
        let kana = (0x30A1..=0x30FA).contains(&c0);
        let mut ok = false;
        if nd > 0 && (cp == 0xFF0E || cp == 0x3001 || cp == 0xFF09) {
            ok = true;
        }
        if nd == 0 && (cjk_num || kana) {
            let nx = it.next_cp()?;
            if nx == 0x3001 || nx == 0xFF0E {
                ok = true;
            }
        }
        if ok {
            let mut e = it.i();
            if e < t.len() && t[e] == b' ' {
                e += 1;
            } else if t[e..].starts_with("\u{3000}".as_bytes()) {
                e += 3;
            }
            if e < t.len() {
                return Some(e);
            }
            return None;
        }
        it = CpIter::new(s);
        let _ = it.next_cp();
    }
    // full-width brackets round digits or CJK numerals
    if c0 == 0xFF08 {
        let mut n: usize = 0;
        let mut ok = true;
        while let Some(cp) = it.next_cp() {
            if cp == 0xFF09 {
                break;
            }
            n += 1;
            let numeral = (ch('0')..=ch('9')).contains(&cp) || (0xFF10..=0xFF19).contains(&cp) || CJK_NUMERALS.contains(&cp);
            if !numeral || n > 3 {
                ok = false;
            }
        }
        if ok && n >= 1 && it.i() < t.len() {
            let mut e = it.i();
            if t[e] == b' ' {
                e += 1;
            }
            return Some(e);
        }
        return None;
    }
    // a reference number in square brackets, in the digits of another script: "[۱]"
    if c0 == ch('[') {
        let mut n: usize = 0;
        loop {
            match it.next_cp() {
                Some(cp) => {
                    if cp == ch(']') {
                        break;
                    }
                    n += 1;
                    if !is_script_digit(cp) || n > 3 {
                        return None;
                    }
                }
                // (the Zig's while-else: the text ends before its bracket closes)
                None => return None,
            }
        }
        if n >= 1 && it.i() < t.len() && t[it.i()] == b' ' {
            return Some(it.i() + 1);
        }
        return None;
    }
    // a letter of any non-Latin script in brackets
    if c0 == ch('(') {
        let l = it.next_cp()?;
        if l < 0x0370 || is_mark_cp(l) {
            return None;
        }
        let mut close = it.next_cp()?;
        while is_mark_cp(close) {
            close = it.next_cp()?; // a vowel sign on the letter
        }
        if close != ch(')') {
            return None;
        }
        if it.i() < t.len() && t[it.i()] == b' ' {
            return Some(it.i() + 1);
        }
        return None;
    }
    // a single non-Latin letter then "." or ")"
    // (Thai consonants, Hangul syllables and kana count too: "ก.", "가.", "ア)")
    let own_letter = (0x0904..=0x0939).contains(&c0)
        || (0x0E01..=0x0E2E).contains(&c0)
        || (0xAC00..=0xD7A3).contains(&c0)
        || (0x3041..=0x30FA).contains(&c0)
        || (0x1200..=0x135A).contains(&c0)
        || (0x10D0..=0x10FA).contains(&c0);
    if c0 >= 0x0370 && (is_ltr_cp(c0) || is_rtl_cp(c0) || own_letter) && !is_mark_cp(c0) {
        let p = it.next_cp()?;
        // (or a dash, the Arabic convention: "أ-", "ب-")
        if (p == ch('.') || p == ch(')') || p == ch('-')) && it.i() < t.len() && t[it.i()] == b' ' {
            return Some(it.i() + 1);
        }
        // a katakana letter alone, set apart before its text, is the iroha marker of Japanese documents ("ア")
        // (the markers of the a-i-u-e-o order and the i-ro-ha order only: a letter-spaced title starts with
        //  any letter -- "ダ イ ヤ")
        let iroha: [u32; 16] = [
            0x30A2, 0x30A4, 0x30A6, 0x30A8, 0x30AA, 0x30AB, 0x30AD, 0x30AF, 0x30B1, 0x30B3, 0x30ED, 0x30CF, 0x30CB,
            0x30DB, 0x30D8, 0x30C8,
        ];
        if iroha.contains(&c0) && p == ch(' ') && t.len() == it.i() + 1 {
            return Some(it.i());
        }
    }
    None
}

pub fn norm_furniture(t: &[u8]) -> Vec<u8> {
    let mut out = t.to_vec();
    for c in out.iter_mut() {
        if *c >= b'0' && *c <= b'9' {
            *c = b'#';
        }
    }
    out
}

pub fn is_page_number(t: &[u8]) -> bool {
    if page_number_any_language(t) {
        return true;
    }
    if t.len() > 40 {
        return false;
    }
    let l: Vec<u8> = t.to_ascii_lowercase();
    let mut s: &[u8] = &l;
    if s.starts_with(b"page ") {
        s = &s[5..];
    }
    let mut i: usize = 0;
    while i < s.len() && s[i] >= b'0' && s[i] <= b'9' {
        i += 1;
    }
    if i == 0 {
        return false;
    }
    if i == s.len() {
        return true;
    }
    let rest = num::trim_set(&s[i..], b" ");
    if rest.starts_with(b"of ") || rest.starts_with(b"/") {
        let tail = num::trim_set(&rest[if rest[0] == b'/' { 1 } else { 3 }..], b" ");
        if tail.is_empty() {
            return false;
        }
        for &c in tail {
            if c < b'0' || c > b'9' {
                return false;
            }
        }
        return true;
    }
    false
}

// A page number in any language: a short line holding one or two small numbers (the second, a page count, not
// below the first), at most three words and the usual separators -- "Seite 1 von 2", "1/1. oldal", "Strona 2 z 3",
// "- 3 -", and the same with Arabic-script digits. No word list: the words are whatever the language uses.
pub fn page_number_any_language(t: &[u8]) -> bool {
    let mut it = match num::cps(t) {
        Some(it) => it,
        None => return false,
    };
    let mut nums: [u32; 3] = [0; 3];
    let mut nn: usize = 0;
    let mut words: usize = 0;
    let mut cps: usize = 0;
    let mut cur: u32 = 0;
    let mut digits: usize = 0;
    let mut in_word = false;
    let mut word_len: usize = 0;
    let mut words_after_last_num: usize = 0;
    let mut between_ok = false; // a word or a slash stands between the two numbers ("1 von 2", "1/2"), not a full stop ("1.2")
    loop {
        let cpo = it.next();
        cps += 1;
        if cps > 32 {
            return false;
        }
        let cp: u32 = cpo.unwrap_or(ch(' '));
        let mut dv: Option<u32> = None;
        if cp >= ch('0') && cp <= ch('9') {
            dv = Some(cp - ch('0'));
        } else if (0x0660..=0x0669).contains(&cp) {
            dv = Some(cp - 0x0660);
        } else if (0x06F0..=0x06F9).contains(&cp) {
            dv = Some(cp - 0x06F0);
        }
        if let Some(d) = dv {
            if in_word {
                return false; // a digit inside a word: a code, not a page number
            }
            cur = cur * 10 + d;
            digits += 1;
            if digits > 3 {
                return false;
            }
            if cpo.is_none() {
                break;
            }
            continue;
        }
        if digits > 0 {
            if nn >= 2 {
                return false;
            }
            nums[nn] = cur;
            nn += 1;
            cur = 0;
            digits = 0;
            words_after_last_num = 0;
        }
        let letter = is_ltr_cp(cp)
            || is_rtl_cp(cp)
            || (0x0400..=0x04FF).contains(&cp)
            || (0x1200..=0x137F).contains(&cp)
            || (0x0900..=0x0E7F).contains(&cp);
        if letter {
            if !in_word {
                words += 1;
                word_len = 0;
                if words > 3 {
                    return false;
                }
                if nn > 0 {
                    words_after_last_num += 1;
                    if nn == 1 {
                        between_ok = true;
                    }
                }
            }
            in_word = true;
            word_len += 1;
            if word_len > 12 {
                return false;
            }
        } else {
            in_word = false;
            // separators a page number uses; anything else (a colon, a comma, an at sign) is a sentence or a contact line
            let sep = cp == ch(' ')
                || cp == ch('/')
                || cp == ch('.')
                || cp == ch('-')
                || cp == 0x2013
                || cp == 0x2014
                || cp == ch('|')
                || cp == 0x00B7
                || cp == ch('(')
                || cp == ch(')')
                || cp == 0x00A0
                || cp == 0x0640;
            if !sep {
                return false;
            }
            if nn == 1 && cp == ch('/') {
                between_ok = true;
            }
        }
        if cpo.is_none() {
            break;
        }
    }
    if nn == 0 {
        return false;
    }
    if nums[0] == 0 {
        return false;
    }
    // one number comes LAST (or alone): "Seite 3", "- 3 -"; a number first and words after is a numbered heading
    if nn == 1 {
        return words_after_last_num == 0;
    }
    // two numbers: a page and a count, apart by a word or a slash; "1.2 Background" is a numbered heading
    if !between_ok || nums[1] < nums[0] {
        return false;
    }
    words_after_last_num <= 1
}
