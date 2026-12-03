//! What a scanned page shows besides its letters (O4), ported from engine/src/ocr_pipeline.zig at stzlib 9f08c4dec
//! (`marksOf` and its helpers, `darkBands`): the RULES (thin strokes: table borders, separators), the DOTS (small filled
//! shapes: list bullets), the FILLS and PANELS (shaded rectangles), the width of each OCR line's strokes (the cue for
//! bold), and the dark bands that hold light text, written out for the PP-OCR model. Thresholds are the Zig's, in
//! pixels at the page's own resolution: `ppt` pixels per point. The arithmetic is the Zig's, in its types and order.
//!
//! Differences from the Zig column, each by rule: a `ppt` whose thresholds have no size (an infinity, or a size past
//! usize: 2.5 * ppt, 28 * ppt, 19 * ppt or 2 * ppt as a size) is refused, where the Zig's @intFromFloat stops the host;
//! a band's pixel count times 995 past usize, and a 2-pt cell whose grey sum passes the u32 the Zig counts it in (a
//! cell of more than 16 million pixels: a pixels-per-point in the thousands), are refused, where the Zig's arithmetic
//! stops it.

use super::Fail;
use super::image::{Image, load_image, new_image, resize, write_bmp, zeros};
use super::num::{cut_usize32, fu32, zclamp32};
use crate::part_f1::image_core::{self as core, Comp, Select};

/// A mark: kind b'r' rule, b'd' dot, b'f' fill, b'p' panel; its box in the image's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub kind: u8,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

pub struct Marks {
    pub marks: Vec<Mark>,
    /// per box given: the width of its strokes, in pixels (0 when none)
    pub strokes: Vec<f32>,
}

/// The levels set from the PAPER, the page's commonest light grey: shading 6 below it, a rule's ink 30 below, a dot's
/// ink 80 below, a letter's stroke at 128 or 100 below the paper, whichever is darker.
#[derive(Clone, Copy)]
pub struct Levels {
    pub tint: u8,
    pub line: u8,
    pub ink: u8,
    pub stroke: u8,
}

pub fn levels_of(gray: &[u8]) -> Levels {
    let hist = core::histogram(gray);
    let mut paper: usize = 255;
    let mut best: usize = 0;
    for (v, &n) in hist.iter().enumerate().skip(128) {
        if n > best {
            best = n;
            paper = v;
        }
    }
    let lv = |d: usize| u8::try_from(paper.saturating_sub(d)).unwrap_or(u8::MAX);
    Levels { tint: lv(6), line: lv(30), ink: lv(80), stroke: lv(100).min(128) }
}

fn in_rects(rects: &[Mark], x: f32, y: f32) -> bool {
    rects.iter().any(|r| x >= r.x0 && x <= r.x1 && y >= r.y0 && y <= r.y1)
}

fn in_box(boxes: &[[f32; 4]], x: f32, y: f32, pad: f32) -> bool {
    boxes.iter().any(|b| x >= b[0] - pad && x <= b[2] + pad && y >= b[1] - pad && y <= b[3] + pad)
}

#[derive(Clone, Copy)]
struct Seg {
    s: usize,
    e: usize,
    first: usize,
    last: usize,
}

const TAKEN: usize = usize::MAX;

fn abs_diff(x: usize, y: usize) -> usize {
    x.abs_diff(y)
}

/// The pixel at (k along, li across) of a scan.
fn px_of(gray: &[u8], w: usize, horizontal: bool, li: usize, k: usize) -> u8 {
    if horizontal { gray[li * w + k] } else { gray[k * w + li] }
}

/// Runs darker than `line` at least `min_len` long along one axis, merged across neighbouring lines into segments; a
/// segment at most `max_thick` lines thick is a rule. `horizontal` scans rows, otherwise columns.
#[allow(clippy::too_many_arguments)]
fn rules_along(
    gray: &[u8],
    w: usize,
    h: usize,
    horizontal: bool,
    min_len: usize,
    max_thick: usize,
    out: &mut Vec<Mark>,
    boxes: &[[f32; 4]],
    line: u8,
    fills: &[Mark],
) {
    let n_lines = if horizontal { h } else { w };
    let n_along = if horizontal { w } else { h };
    let mut open: Vec<Seg> = Vec::new();
    let mut next: Vec<Seg> = Vec::new();
    for li in 0..=n_lines {
        next.clear();
        if li < n_lines {
            let mut k = 0usize;
            while k < n_along {
                if px_of(gray, w, horizontal, li, k) >= line {
                    k += 1;
                    continue;
                }
                let s = k;
                while k < n_along && px_of(gray, w, horizontal, li, k) < line {
                    k += 1;
                }
                if k - s < min_len {
                    continue;
                }
                // continue an open segment of the line before when the spans agree within 3 px
                let mut joined = false;
                for o in &mut open {
                    if o.last == TAKEN {
                        continue;
                    }
                    if o.last + 1 == li && abs_diff(o.s, s) <= 3 && abs_diff(o.e, k) <= 3 {
                        next.push(Seg { s: o.s.min(s), e: o.e.max(k), first: o.first, last: li });
                        o.last = TAKEN;
                        joined = true;
                        break;
                    }
                }
                if !joined {
                    next.push(Seg { s, e: k, first: li, last: li });
                }
            }
        }
        // the segments not continued are finished
        for o in &open {
            if o.last == TAKEN {
                continue;
            }
            let thick = o.last - o.first + 1;
            if thick > max_thick {
                continue;
            }
            let m = if horizontal {
                Mark { kind: b'r', x0: fu32(o.s), x1: fu32(o.e), y0: fu32(o.first), y1: fu32(o.last + 1) }
            } else {
                Mark { kind: b'r', x0: fu32(o.first), x1: fu32(o.last + 1), y0: fu32(o.s), y1: fu32(o.e) }
            };
            // a stroke inside a line of text is a letter's, and one inside a shading is the edge of its letters
            if in_box(boxes, (m.x0 + m.x1) / 2.0, (m.y0 + m.y1) / 2.0, 0.0) {
                continue;
            }
            if in_rects(fills, (m.x0 + m.x1) / 2.0, (m.y0 + m.y1) / 2.0) {
                continue;
            }
            // a rule is a dark line with PAPER on both sides: 3 px beyond it, on each side, at least 80% light
            if !flanked_by_paper(gray, w, h, horizontal, *o, line) {
                continue;
            }
            out.push(m);
        }
        open.clear();
        open.extend_from_slice(&next);
    }
}

fn flanked_by_paper(gray: &[u8], w: usize, h: usize, horizontal: bool, o: Seg, line: u8) -> bool {
    let n_lines = if horizontal { h } else { w };
    if o.first < 3 || o.last + 3 >= n_lines {
        return false;
    }
    let before = o.first - 3;
    let after = o.last + 3;
    let len = o.e - o.s;
    let step = (len / 40).max(1);
    let mut n = 0usize;
    let mut ok = 0usize;
    let mut k = o.s;
    while k < o.e {
        let pb = px_of(gray, w, horizontal, before, k);
        let pa = px_of(gray, w, horizontal, after, k);
        n += 1;
        if pb >= line && pa >= line {
            ok += 1;
        }
        k += step;
    }
    n > 0 && ok * 10 >= n * 8
}

/// The 8-connected components of the pixels below `below` (image_core's).
fn components(gray: &[u8], w: usize, h: usize, below: u8) -> Result<Vec<Comp>, Fail> {
    core::components(gray, w, h, Select::Below(below), true, None).ok_or(Fail::Err("OutOfMemory"))
}

/// The gray of an image (image_core's).
pub fn gray_of(im: &Image) -> Result<Vec<u8>, Fail> {
    let mut g: Vec<u8> = zeros(im.w * im.h)?;
    core::to_gray(im.view(), &mut g);
    Ok(g)
}

/// The page marks of an image file, and the stroke width of each box in `boxes` (the OCR lines, image pixels).
pub fn marks_of(image_path: &[u8], ppt: f32, boxes: &[[f32; 4]]) -> Result<Marks, Fail> {
    let im = load_image(image_path)?;
    let (w, h) = (im.w, im.h);
    let gray = gray_of(&im)?;
    let mut out: Vec<Mark> = Vec::new();
    let lv = levels_of(&gray);
    // fills: a shaded rectangle at least 20 pt wide and 5 to 600 pt tall, at least 80% of it shaded
    for cc in components(&gray, w, h, lv.tint)? {
        let fw = fu32(cc.x1 - cc.x0 + 1);
        let fh = fu32(cc.y1 - cc.y0 + 1);
        if fw < 20.0 * ppt || fh < 5.0 * ppt || fh > 600.0 * ppt {
            continue;
        }
        if fu32(cc.n) < 0.8 * fw * fh {
            continue;
        }
        // a shading taller than 80 pt is a PANEL (a code block's box, a sidebar), not a table row's band
        let kind = if fh > 80.0 * ppt { b'p' } else { b'f' };
        out.push(Mark { kind, x0: fu32(cc.x0), y0: fu32(cc.y0), x1: fu32(cc.x1 + 1), y1: fu32(cc.y1 + 1) });
    }
    let fills = out.clone();
    // rules: a horizontal one at least 28 pt long, a vertical one at least 19 pt, each at most 2.5 pt thick
    let thick = cut_usize32((2.5 * ppt).ceil(), "2.5 * the pixels per point")?.max(2);
    let min_h = cut_usize32(28.0 * ppt, "28 * the pixels per point")?;
    rules_along(&gray, w, h, true, min_h, thick, &mut out, boxes, lv.line, &fills);
    let min_v = cut_usize32(19.0 * ppt, "19 * the pixels per point")?;
    rules_along(&gray, w, h, false, min_v, thick, &mut out, boxes, lv.line, &fills);
    // dots: a filled shape 2.5 to 9 pt on each side, near square, at least 60% filled, nothing inked just left of it
    for cc in components(&gray, w, h, lv.ink)? {
        let cw = cc.x1 - cc.x0 + 1;
        let chh = cc.y1 - cc.y0 + 1;
        let fw = fu32(cw);
        let fh = fu32(chh);
        if fw < 2.5 * ppt || fh < 2.5 * ppt || fw > 9.0 * ppt || fh > 9.0 * ppt {
            continue;
        }
        if fw > 1.6 * fh || fh > 1.6 * fw {
            continue;
        }
        if fu32(cc.n) < 0.6 * fw * fh {
            continue;
        }
        let mut clear = true;
        let lx0 = if cc.x0 > 2 * cw { cc.x0 - 2 * cw } else { 0 };
        let mut yy = cc.y0;
        while yy <= cc.y1 && clear {
            let mut xx = lx0;
            while xx + 1 < cc.x0 {
                if gray[yy * w + xx] < lv.ink {
                    clear = false;
                    break;
                }
                xx += 1;
            }
            yy += 1;
        }
        if !clear {
            continue;
        }
        if in_rects(&fills, fu32((cc.x0 + cc.x1) / 2), fu32((cc.y0 + cc.y1) / 2)) {
            continue;
        }
        out.push(Mark { kind: b'd', x0: fu32(cc.x0), y0: fu32(cc.y0), x1: fu32(cc.x1 + 1), y1: fu32(cc.y1 + 1) });
    }
    let strokes = strokes_of(&gray, w, h, lv, boxes)?;
    Ok(Marks { marks: out, strokes })
}

/// In each line's box, the width of its strokes to a fraction of a pixel: the darkness of its ink (grey edges counted
/// in part) over the length of its strokes' middle line (the ridge of a chamfer distance transform).
fn strokes_of(gray: &[u8], w: usize, h: usize, lv: Levels, boxes: &[[f32; 4]]) -> Result<Vec<f32>, Fail> {
    let mut strokes: Vec<f32> = zeros(boxes.len())?;
    let paper_f = f32::from(u16::from(lv.tint) + 6);
    let fw1 = fu32(w - 1);
    let fwf = fu32(w);
    let fh1 = fu32(h - 1);
    let fhf = fu32(h);
    for (bi, b) in boxes.iter().enumerate() {
        let bx0 = cut_usize32(zclamp32(b[0], 0.0, fw1), "a box's x0")?;
        let bx1 = cut_usize32(zclamp32(b[2], 0.0, fwf), "a box's x1")?;
        let by0 = cut_usize32(zclamp32(b[1], 0.0, fh1), "a box's y0")?;
        let by1 = cut_usize32(zclamp32(b[3], 0.0, fhf), "a box's y1")?;
        if bx1 <= bx0 + 2 || by1 <= by0 + 2 {
            strokes[bi] = 0.0;
            continue;
        }
        let bw = bx1 - bx0;
        let bh = by1 - by0;
        let mut d: Vec<u16> = zeros(bw * bh)?;
        let mut dark: f32 = 0.0;
        for y in 0..bh {
            for x in 0..bw {
                let g = gray[(by0 + y) * w + bx0 + x];
                d[y * bw + x] = if g < lv.stroke { 60000 } else { 0 };
                let v = (paper_f - f32::from(g)) / paper_f;
                if v > 0.0 {
                    dark += v;
                }
            }
        }
        // chamfer 3-4 distance to the nearest paper pixel: a pass down and right, a pass up and left
        for y in 0..bh {
            for x in 0..bw {
                let i = y * bw + x;
                if d[i] == 0 {
                    continue;
                }
                let mut m = d[i];
                if x > 0 {
                    m = m.min(d[i - 1].saturating_add(3));
                }
                if y > 0 {
                    m = m.min(d[i - bw].saturating_add(3));
                    if x > 0 {
                        m = m.min(d[i - bw - 1].saturating_add(4));
                    }
                    if x + 1 < bw {
                        m = m.min(d[i - bw + 1].saturating_add(4));
                    }
                }
                d[i] = m;
            }
        }
        for yy in (0..bh).rev() {
            for xx in (0..bw).rev() {
                let i = yy * bw + xx;
                if d[i] == 0 {
                    continue;
                }
                let mut m = d[i];
                if xx + 1 < bw {
                    m = m.min(d[i + 1].saturating_add(3));
                }
                if yy + 1 < bh {
                    m = m.min(d[i + bw].saturating_add(3));
                    if xx + 1 < bw {
                        m = m.min(d[i + bw + 1].saturating_add(4));
                    }
                    if xx > 0 {
                        m = m.min(d[i + bw - 1].saturating_add(4));
                    }
                }
                d[i] = m;
            }
        }
        // the ridge: ink pixels no nearer the paper than any neighbour
        let mut ridge: usize = 0;
        for y in 0..bh {
            for x in 0..bw {
                let v = d[y * bw + x];
                if v == 0 {
                    continue;
                }
                let mut top = true;
                for ny in y.saturating_sub(1)..=(y + 1).min(bh - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(bw - 1) {
                        if d[ny * bw + nx] > v {
                            top = false;
                        }
                    }
                }
                if top {
                    ridge += 1;
                }
            }
        }
        strokes[bi] = if ridge == 0 { 0.0 } else { dark / fu32(ridge) };
    }
    Ok(strokes)
}

// ---- dark bands ------------------------------------------------------------------------------------------------------------

/// A band, in the image's pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

pub struct Bands {
    pub bands: Vec<Band>,
    pub paths: Vec<Vec<u8>>,
}

fn cell_past_u32() -> Fail {
    Fail::Stop("a 2-pt cell's grey sum passes the u32 it is counted in (the Zig's addition stops the host there)".into())
}

/// The share of the pixels of a rectangle darker than dark_at.
fn dark_share(gray: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize, dark_at: u32) -> f32 {
    let mut n: usize = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            n += usize::from(u32::from(gray[y * w + x]) < dark_at);
        }
    }
    fu32(n) / fu32(((x1 - x0) * (y1 - y0)).max(1))
}

/// The dark bands of a page that hold light text, each written prepared for the model to <out_prefix>_<n>.bmp: a
/// region at least 40 pt wide and 6 pt tall, three fifths of its 2-pt cells darker than half the paper, with light
/// text on it.
pub fn dark_bands(image_path: &[u8], ppt: f32, out_prefix: &[u8]) -> Result<Bands, Fail> {
    let im = load_image(image_path)?;
    let (w, h) = (im.w, im.h);
    let gray = gray_of(&im)?;
    let lv = levels_of(&gray);
    let paper: u32 = u32::from(lv.tint) + 6;
    let dark_at: u32 = paper / 2;
    let cs = cut_usize32((2.0 * ppt).round(), "2 * the pixels per point")?.max(2);
    let gw = w.div_ceil(cs);
    let gh = h.div_ceil(cs);
    let mut cell: Vec<u8> = zeros(gw * gh)?;
    for gy in 0..gh {
        for gx in 0..gw {
            // (u32, as the Zig counts: a cell past 16 million pixels passes it, where the Zig's addition stops the host)
            let mut sum: u32 = 0;
            let mut n: u32 = 0;
            for y in gy * cs..h.min((gy + 1) * cs) {
                for x in gx * cs..w.min((gx + 1) * cs) {
                    sum = sum.checked_add(u32::from(gray[y * w + x])).ok_or_else(cell_past_u32)?;
                    n += 1;
                }
            }
            let at = dark_at.checked_mul(n).ok_or_else(cell_past_u32)?;
            cell[gy * gw + gx] = u8::from(n > 0 && sum < at);
        }
    }
    // the dark cells' 4-connected regions
    let mut seen: Vec<bool> = zeros(gw * gh)?;
    let mut stack: Vec<usize> = Vec::new();
    let mut res = Bands { bands: Vec::new(), paths: Vec::new() };
    for start in 0..gw * gh {
        if cell[start] == 0 || seen[start] {
            continue;
        }
        let (mut cx0, mut cy0, mut cx1, mut cy1) = (gw, gh, 0usize, 0usize);
        let mut n: usize = 0;
        stack.clear();
        stack.push(start);
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let x = i % gw;
            let y = i / gw;
            n += 1;
            cx0 = cx0.min(x);
            cx1 = cx1.max(x);
            cy0 = cy0.min(y);
            cy1 = cy1.max(y);
            let nb = [
                if x > 0 { Some(i - 1) } else { None },
                if x + 1 < gw { Some(i + 1) } else { None },
                if y > 0 { Some(i - gw) } else { None },
                if y + 1 < gh { Some(i + gw) } else { None },
            ];
            for j in nb.into_iter().flatten() {
                if cell[j] == 1 && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        let bw_c = cx1 - cx0 + 1;
        let bh_c = cy1 - cy0 + 1;
        if fu32(bw_c * cs) < 40.0 * ppt || fu32(bh_c * cs) < 6.0 * ppt {
            continue;
        }
        if n * 5 < bw_c * bh_c * 3 {
            continue;
        }
        let mut x0 = cx0 * cs;
        let mut y0 = cy0 * cs;
        let mut x1 = w.min((cx1 + 1) * cs);
        let mut y1 = h.min((cy1 + 1) * cs);
        // trimmed to the rows and columns that are mostly dark
        while y1 > y0 + 1 && dark_share(&gray, w, x0, x1, y0, y0 + 1, dark_at) < 0.5 {
            y0 += 1;
        }
        while y1 > y0 + 1 && dark_share(&gray, w, x0, x1, y1 - 1, y1, dark_at) < 0.5 {
            y1 -= 1;
        }
        while x1 > x0 + 1 && dark_share(&gray, w, x0, x0 + 1, y0, y1, dark_at) < 0.5 {
            x0 += 1;
        }
        while x1 > x0 + 1 && dark_share(&gray, w, x1 - 1, x1, y0, y1, dark_at) < 0.5 {
            x1 -= 1;
        }
        if fu32(x1 - x0) < 40.0 * ppt || fu32(y1 - y0) < 6.0 * ppt {
            continue;
        }
        // the brightest channel, stretched from the band's median (its background) to its 99.5th percentile (its
        // lightest text), inverted
        let bw = x1 - x0;
        let bh = y1 - y0;
        let mut mx: Vec<u8> = zeros(bw * bh)?;
        let mut hist = [0usize; 256];
        for y in 0..bh {
            for x in 0..bw {
                let p = im.at(x0 + x, y0 + y);
                let v = p[0].max(p[1].max(p[2]));
                mx[y * bw + x] = v;
                hist[usize::from(v)] += 1;
            }
        }
        let total = bw * bh;
        let total995 = total.checked_mul(995).ok_or_else(|| {
            Fail::Stop("a band's pixel count times 995 passes usize (the Zig's multiplication stops the host)".into())
        })?;
        let mut lo: usize = 0;
        let mut hi: usize = 255;
        let mut acc: usize = 0;
        for (v, &c) in hist.iter().enumerate() {
            acc += c;
            if acc * 2 >= total {
                lo = v;
                break;
            }
        }
        acc = 0;
        for (v, &c) in hist.iter().enumerate() {
            acc += c;
            if acc * 1000 >= total995 {
                hi = v;
                break;
            }
        }
        // text is there when the band spans at least 60 levels and a hundredth of it stands above the middle
        if hi < lo + 60 {
            continue;
        }
        let mid = (lo + hi) / 2;
        let light = mx.iter().filter(|&&v| usize::from(v) > mid).count();
        if light * 100 < total {
            continue;
        }
        let mut flat = new_image(bw, bh)?;
        let span = fu32(hi - lo);
        let lo_f = fu32(lo);
        for i in 0..total {
            let t = zclamp32((f32::from(mx[i]) - lo_f) / span, 0.0, 1.0);
            let g = super::image::byte_of(f64::from(255.0 * (1.0 - t)));
            flat.px[i * 3] = g;
            flat.px[i * 3 + 1] = g;
            flat.px[i * 3 + 2] = g;
        }
        let big = resize(&flat, bw * 2, bh * 2)?;
        let mut path = out_prefix.to_vec();
        path.extend_from_slice(format!("_{}.bmp", res.bands.len() + 1).as_bytes());
        write_bmp(&path, &big)?;
        res.bands.push(Band { x0, y0, x1, y1 });
        res.paths.push(path);
    }
    Ok(res)
}
