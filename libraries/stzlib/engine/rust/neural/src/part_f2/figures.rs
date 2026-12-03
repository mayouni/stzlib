//! Stamps, logos and drawn shapes (O4), ported from engine/src/ocr_pipeline.zig at stzlib 9f08c4dec (`figuresOf`,
//! `wipeDrawn`, `writeRegion` and the colour map they share): a STAMP is a coloured ring, a LOGO a coloured emblem beside
//! letters, a DRAWN shape a coloured pen stroke or ring mostly outside the lines; each is told by its coloured ink. The
//! arithmetic is the Zig's, in its types and order.
//!
//! Differences from the Zig column, each by rule: a `ppt` whose cell size 1.4 * ppt has no size (an infinity, past
//! usize) is refused, where the Zig's @intFromFloat stops the host; a page of more than 2^32 - 1 colour blobs is
//! refused, where the Zig's @intCast stops it.

use super::Fail;
use super::image::{Image, crop, load_image, resize, write_bmp, zeros};
use super::num::{cut_usize32, fu32, zclamp32};

/// Per box: kind 0 (text), b's' (a stamp's: the ring's box) or b'l' (shaped like a logo: the line's box with its
/// emblem's, ex0..ex1 the emblem).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Figure {
    pub kind: u8,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub ex0: f32,
    pub ex1: f32,
}

/// Saturated, and dark enough in one channel to be ink rather than a pale tint.
fn coloured(p: &[u8]) -> bool {
    let mx = p[0].max(p[1].max(p[2]));
    let mn = p[0].min(p[1].min(p[2]));
    mx - mn > 60 && mn < 190
}

#[derive(Clone, Copy)]
struct Blob {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    n: usize,
}

/// The page's coloured ink as cells of about 1.4 pt, joined across gaps of two cells into blobs; `label` gives each
/// cell its blob's index plus one (0: no coloured ink).
struct ColourMap {
    cs: usize,
    gw: usize,
    gh: usize,
    label: Vec<u32>,
    blobs: Vec<Blob>,
}

fn colour_map(im: &Image, ppt: f32) -> Result<ColourMap, Fail> {
    let cs = cut_usize32((1.4 * ppt).round(), "1.4 * the pixels per point")?.max(2);
    let gw = im.w.div_ceil(cs);
    let gh = im.h.div_ceil(cs);
    let mut cell: Vec<bool> = zeros(gw * gh)?;
    for y in 0..im.h {
        for x in 0..im.w {
            if coloured(im.at(x, y)) {
                cell[(y / cs) * gw + x / cs] = true;
            }
        }
    }
    let mut label: Vec<u32> = zeros(gw * gh)?;
    let mut blobs: Vec<Blob> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..gw * gh {
        if !cell[start] || label[start] != 0 {
            continue;
        }
        let id = u32::try_from(blobs.len() + 1)
            .map_err(|_| Fail::Stop("a page of more than 2^32 - 1 colour blobs (the Zig's @intCast stops the host)".into()))?;
        let mut cm = Blob { x0: gw, y0: gh, x1: 0, y1: 0, n: 0 };
        stack.clear();
        stack.push(start);
        label[start] = id;
        while let Some(i) = stack.pop() {
            let x = i % gw;
            let y = i / gw;
            cm.n += 1;
            cm.x0 = cm.x0.min(x);
            cm.x1 = cm.x1.max(x);
            cm.y0 = cm.y0.min(y);
            cm.y1 = cm.y1.max(y);
            for yy in y.saturating_sub(2)..=(y + 2).min(gh - 1) {
                for xx in x.saturating_sub(2)..=(x + 2).min(gw - 1) {
                    let j = yy * gw + xx;
                    if cell[j] && label[j] == 0 {
                        label[j] = id;
                        stack.push(j);
                    }
                }
            }
        }
        blobs.push(cm);
    }
    Ok(ColourMap { cs, gw, gh, label, blobs })
}

/// The median line height of the boxes that have one (std.mem.sort ascending, the middle one); None when none has.
fn median_height(boxes: &[[f32; 4]]) -> Option<f32> {
    let mut hs: Vec<f32> = boxes.iter().filter(|b| b[3] > b[1]).map(|b| b[3] - b[1]).collect();
    if hs.is_empty() {
        return None;
    }
    // no NaN reaches here (b[3] > b[1] is false for one): the order is total
    hs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(hs[hs.len() / 2])
}

/// The share of a box's ink (pixels with a channel below 150) that is coloured, as two counts.
fn ink_counts(im: &Image, bx0: usize, bx1: usize, by0: usize, by1: usize) -> (usize, usize) {
    let mut n_ink = 0usize;
    let mut n_col = 0usize;
    for y in by0..by1 {
        for x in bx0..bx1 {
            let p = im.at(x, y);
            if p[0].min(p[1].min(p[2])) >= 150 {
                continue;
            }
            n_ink += 1;
            n_col += usize::from(coloured(p));
        }
    }
    (n_ink, n_col)
}

/// Which boxes of `boxes` (the OCR lines, image pixels) are a stamp's or shaped like a logo.
pub fn figures_of(image_path: &[u8], ppt: f32, boxes: &[[f32; 4]]) -> Result<Vec<Figure>, Fail> {
    let mut of: Vec<Figure> = zeros(boxes.len())?;
    let Some(med) = median_height(boxes) else { return Ok(of) };
    let im = load_image(image_path)?;
    let (w, h) = (im.w, im.h);
    let cmap = colour_map(&im, ppt)?;
    if cmap.blobs.is_empty() {
        return Ok(of);
    }
    let cs = cmap.cs;
    let (fw, fh) = (fu32(w), fu32(h));
    for (bi, b) in boxes.iter().enumerate() {
        let bx0 = cut_usize32(zclamp32(b[0], 0.0, fw), "a box's x0")?;
        let bx1 = cut_usize32(zclamp32(b[2], 0.0, fw), "a box's x1")?;
        let by0 = cut_usize32(zclamp32(b[1], 0.0, fh), "a box's y0")?;
        let by1 = cut_usize32(zclamp32(b[3], 0.0, fh), "a box's y1")?;
        if bx1 <= bx0 || by1 <= by0 {
            continue;
        }
        let (n_ink, n_col) = ink_counts(&im, bx0, bx1, by0, by1);
        if n_ink == 0 || n_col == 0 {
            continue;
        }
        let share = fu32(n_col) / fu32(n_ink);
        let lh = b[3] - b[1];
        let mx = (b[0] + b[2]) / 2.0;
        let my = (b[1] + b[3]) / 2.0;
        for cm in &cmap.blobs {
            let px0 = fu32(cm.x0 * cs);
            let py0 = fu32(cm.y0 * cs);
            let px1 = fu32(w.min((cm.x1 + 1) * cs));
            let py1 = fu32(h.min((cm.y1 + 1) * cs));
            let cw = px1 - px0;
            let ch = py1 - py0;
            let fill = fu32(cm.n) / fu32((cm.x1 - cm.x0 + 1) * (cm.y1 - cm.y0 + 1));
            if share >= 0.6
                && cw >= 4.0 * med
                && ch >= 4.0 * med
                && cw <= 2.0 * ch
                && ch <= 2.0 * cw
                && fill <= 0.5
                && mx >= px0
                && mx <= px1
                && my >= py0
                && my <= py1
            {
                of[bi] = Figure { kind: b's', x0: px0, y0: py0, x1: px1, y1: py1, ex0: 0.0, ex1: 0.0 };
                break;
            }
            if lh >= 2.5 * med
                && share >= 0.05
                && share <= 0.6
                && ch >= 0.8 * lh
                && px0 < b[2]
                && px1 > b[0]
                && py0 < b[3]
                && py1 > b[1]
            {
                of[bi] = Figure {
                    kind: b'l',
                    x0: b[0].min(px0),
                    y0: b[1].min(py0),
                    x1: b[2].max(px1),
                    y1: b[3].max(py1),
                    ex0: px0,
                    ex1: px1,
                };
                break;
            }
        }
    }
    Ok(of)
}

/// Writes to `out_path` a copy of the image without its drawn coloured shapes, when one touches a line of `boxes`;
/// answers, per box, whether a drawn shape touches it.
pub fn wipe_drawn(image_path: &[u8], out_path: &[u8], ppt: f32, boxes: &[[f32; 4]]) -> Result<Vec<bool>, Fail> {
    let mut touched: Vec<bool> = zeros(boxes.len())?;
    let Some(med) = median_height(boxes) else { return Ok(touched) };
    let mut im = load_image(image_path)?;
    let cmap = colour_map(&im, ppt)?;
    if cmap.blobs.is_empty() {
        return Ok(touched);
    }
    let (cs, gw, gh) = (cmap.cs, cmap.gw, cmap.gh);
    let fw = fu32(im.w);
    let fh = fu32(im.h);
    // the cells inside a line, and each blob's share of them
    let mut inl: Vec<bool> = zeros(gw * gh)?;
    for b in boxes {
        if b[3] <= b[1] || b[2] <= b[0] {
            continue;
        }
        let cx0 = cut_usize32(zclamp32(b[0], 0.0, fw - 1.0), "a box's x0")? / cs;
        let cx1 = cut_usize32(zclamp32(b[2], 0.0, fw - 1.0), "a box's x1")? / cs;
        let cy0 = cut_usize32(zclamp32(b[1], 0.0, fh - 1.0), "a box's y0")? / cs;
        let cy1 = cut_usize32(zclamp32(b[3], 0.0, fh - 1.0), "a box's y1")? / cs;
        for y in cy0..=cy1 {
            inl[y * gw + cx0..=y * gw + cx1].fill(true);
        }
    }
    let mut nin: Vec<usize> = zeros(cmap.blobs.len())?;
    for (i, &l) in cmap.label.iter().enumerate() {
        if l != 0 && inl[i] {
            nin[usize::try_from(l - 1).unwrap_or(0)] += 1;
        }
    }
    let mut drawn: Vec<bool> = zeros(cmap.blobs.len())?;
    let mut any_drawn = false;
    for (i, bl) in cmap.blobs.iter().enumerate() {
        let bw = bl.x1 - bl.x0 + 1;
        let bh = bl.y1 - bl.y0 + 1;
        let fill = fu32(bl.n) / fu32(bw * bh);
        drawn[i] = nin[i] * 2 < bl.n && (fill <= 0.5 || bw.min(bh) <= 3) && fu32(bw.max(bh) * cs) >= med;
        any_drawn = any_drawn || drawn[i];
    }
    if !any_drawn {
        return Ok(touched);
    }
    let is_drawn = |l: u32| l != 0 && drawn[usize::try_from(l - 1).unwrap_or(0)];
    let mut any = false;
    for (bi, b) in boxes.iter().enumerate() {
        if b[3] <= b[1] || b[2] <= b[0] {
            continue;
        }
        let lh = b[3] - b[1];
        let bx0 = cut_usize32(zclamp32(b[0], 0.0, fw - 1.0), "a box's x0")?;
        let bx1 = cut_usize32(zclamp32(b[2], 0.0, fw - 1.0), "a box's x1")?;
        let by0 = cut_usize32(zclamp32(b[1], 0.0, fh - 1.0), "a box's y0")?;
        let by1 = cut_usize32(zclamp32(b[3], 0.0, fh - 1.0), "a box's y1")?;
        // the line's own ink, mostly coloured: not touched
        let (n_ink, n_col) = ink_counts(&im, bx0, bx1, by0, by1);
        if n_ink > 0 && fu32(n_col) >= 0.6 * fu32(n_ink) {
            continue;
        }
        let cy0 = cut_usize32(zclamp32(b[1] - 0.3 * lh, 0.0, fh - 1.0), "a box's reach above")? / cs;
        let cy1 = cut_usize32(zclamp32(b[3] + 0.3 * lh, 0.0, fh - 1.0), "a box's reach below")? / cs;
        'search: for y in cy0..=cy1 {
            for x in bx0 / cs..=bx1 / cs {
                if is_drawn(cmap.label[y * gw + x]) {
                    touched[bi] = true;
                    any = true;
                    break 'search;
                }
            }
        }
    }
    if !any {
        return Ok(touched);
    }
    // the drawn shapes' cells and the two around them, where any tinted pixel is the pen's
    let mut near: Vec<bool> = zeros(gw * gh)?;
    for (i, &l) in cmap.label.iter().enumerate() {
        if !is_drawn(l) {
            continue;
        }
        let x = i % gw;
        let y = i / gw;
        for yy in y.saturating_sub(2)..(y + 3).min(gh) {
            near[yy * gw + x.saturating_sub(2)..yy * gw + (x + 3).min(gw)].fill(true);
        }
    }
    let w = im.w;
    for y in 0..im.h {
        for x in 0..w {
            if !near[(y / cs) * gw + x / cs] {
                continue;
            }
            let i = (y * w + x) * 3;
            let p = &mut im.px[i..i + 3];
            let mx = p[0].max(p[1].max(p[2]));
            let mn = p[0].min(p[1].min(p[2]));
            if mx - mn > 25 && mn < 220 {
                p.fill(255);
            }
        }
    }
    write_bmp(out_path, &im)?;
    Ok(touched)
}

/// Writes to `out_path` the rectangle x0,y0 - x1,y1 of the image (pixels), enlarged `scale` times (1 to 8).
pub fn write_region(image_path: &[u8], out_path: &[u8], x0: f32, y0: f32, x1: f32, y1: f32, scale: f32) -> Result<(), Fail> {
    let im = load_image(image_path)?;
    let fw = fu32(im.w);
    let fh = fu32(im.h);
    let cx0 = zclamp32(x0.floor(), 0.0, fw - 1.0);
    let cy0 = zclamp32(y0.floor(), 0.0, fh - 1.0);
    let cx1 = zclamp32(x1.ceil(), cx0 + 1.0, fw);
    let cy1 = zclamp32(y1.ceil(), cy0 + 1.0, fh);
    let cut = crop(
        &im,
        super::num::cut_i64(f64::from(cx0), "x0")?,
        super::num::cut_i64(f64::from(cy0), "y0")?,
        cut_usize32(cx1 - cx0, "the width")?,
        cut_usize32(cy1 - cy0, "the height")?,
    )?;
    let s = zclamp32(scale, 1.0, 8.0);
    let r = resize(&cut, cut_usize32(((cx1 - cx0) * s).round(), "the width")?, cut_usize32(((cy1 - cy0) * s).round(), "the height")?)?;
    write_bmp(out_path, &r)
}
