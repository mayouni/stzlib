//! NEURAL-SPLIT-01 part F2: OCR -- the page pipeline on the three PP-OCR graphs and what a scanned page shows besides
//! its letters (engine/src/ocr_pipeline.zig), and the platform's engine called in process (engine/src/ocr_winrt.zig),
//! ported with the bridge functions of ring_bridge_neural.zig that call them, at stzlib 9f08c4dec.
//!
//! The modules: `image` (the page decoded by the vendored stb_image, resized, cropped and turned by part F1's
//! image_core, written as BMP), `read` (the models, detection, the classifier's vote, recognition, the right-to-left
//! order), `marks` (rules, dots, fills, stroke widths, dark bands), `figures` (stamps, logos, drawn shapes, a region),
//! `skew` (the skew, the level copy, the sharpness, the sharpening), `winrt` (Windows.Media.Ocr through combase.dll)
//! and `num` (the conversions, and compiler_rt's tanf, sinf, cosf, expf). The graphs are part F1's (`ocr_graph`: load,
//! run, the error text StzEngineNeuralOcrGraphError answers).
//!
//! The eleven names, typed in seam.decl (a list answer through SEAM-LIST-01):
//! * ocrread(cModelsDir, cImage, nThreads), ocrreadwith(cModelsDir, cRecogniserFile, cImage, nThreads) -> [ [ cText,
//!   nScore, nX0, nY0, nX1, nY1, bFlipped ], ... ] in reading order, the box in the file's pixels; [] on failure
//!   (ocrgrapherror says why). A run of a model: its model.run record is written first, and a model an advisory has
//!   shut answers []. nThreads below 1 is 4;
//! * ocrstats() -> [ nBoxes, nMsDetect, nMsClassify, nMsRecognise, nMsTotal, nVotes180 ] of the last read;
//! * ocrmarks(cImage, nPixelsPerPoint, cBoxes) -> [ aMarks, aStrokes ]: each mark [ cKind ("rule", "dot", "fill",
//!   "panel"), nX0, nY0, nX1, nY1 ], and per box of cBoxes ("x0 y0 x1 y1;...") the width of its strokes;
//! * ocrdeskew(cImage, cOut, nMinDegrees) -> the skew in degrees (the level copy written to cOut when it is at least
//!   nMinDegrees), 0 when level, -999 on failure;
//! * ocrprepare(cImage, cOut, nMinDegrees, bMaySharpen) -> [ nSkew, nSharpness, bSharpened, bWritten ];
//! * ocrdarkbands(cImage, nPixelsPerPoint, cOutPrefix) -> [ [ nX0, nY0, nX1, nY1, cFile ], ... ];
//! * ocrfigures(cImage, nPixelsPerPoint, cBoxes) -> [ [ cKind ("stamp", "logo", ""), nX0, nY0, nX1, nY1, nEx0, nEx1 ],
//!   ... ] one per box;
//! * ocrwipedrawn(cImage, cOut, nPixelsPerPoint, cBoxes) -> [ 1|0, ... ] one per box;
//! * ocrregion(cImage, cOut, nX0, nY0, nX1, nY1, nScale) -> 1, or 0 on failure;
//! * ocrplatformread(cImage, cLang, nTarget) -> [ cSummary, [ [ cText, nX0, nY0, nX1, nY1, nMidTop, nMidBottom ], ...
//!   ] ], [] when WinRT cannot be reached (ocrgrapherror names why). Its record is written first (the model named
//!   "windows.media.ocr").
//! nPixelsPerPoint at 0 or below (or NaN) is 150/72; nTarget at 0 or below (or NaN) is 40.
//!
//! Differences from the Zig column, each by rule:
//! * nThreads is an integer of the seam (SUBSTRATE-INPUT-01): a fraction is refused, where the Zig cuts it, and a value
//!   past an i32 is refused, where the Zig's @intFromFloat stops the host; the arguments are read before the run's
//!   record is written, where the Zig writes it first;
//! * where the Zig's @intFromFloat or an arithmetic stops the host on a value the caller gave -- a pixels-per-point
//!   whose thresholds have no size, a negative or NaN STZ_OCR_CROP_PAD -- the call is refused, naming the native;
//! * every text is answered whole (the Zig's error text is 256 bytes, cut).

pub mod figures;
pub mod image;
pub mod marks;
pub mod num;
pub mod read;
pub mod skew;
pub mod winrt;

#[cfg(test)]
mod scene_tests;

use crate::ledger;
use crate::part_f1::ocr_graph as graph;
use crate::part_f1::zigparse::parse_f32;
use num::{f32_of, fu};
use std::sync::{Mutex, PoisonError};
use stz_seam::Item;

/// A failure: an error the Zig returns, by its name (the call answers its failure value, and the error text says why),
/// or a stop of the host in the Zig, which is refused here with its sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    Err(&'static str),
    Stop(String),
}

/// The last read's numbers (the Zig's file-level `ocr_stats`).
static STATS: Mutex<[f64; 6]> = Mutex::new([0.0; 6]);

type Answer = Result<Vec<Item>, String>;

/// A failure answered as the bridge answers it: the error's name kept as the sentence when none was set, then the
/// failure value (`dflt`); a stop of the host refused.
fn failed<T>(e: Fail, dflt: T) -> Result<T, String> {
    match e {
        Fail::Err(name) => {
            if graph::last_error().is_empty() {
                graph::set_error(name.as_bytes());
            }
            Ok(dflt)
        }
        Fail::Stop(why) => Err(why),
    }
}

fn n(v: f64) -> Item {
    Item::Num(v)
}

fn n32(v: f32) -> Item {
    Item::Num(f64::from(v))
}

fn flag(b: bool) -> Item {
    Item::Num(if b { 1.0 } else { 0.0 })
}

/// The pixels per point: the caller's when above 0, else 150 dpi's 150/72.
fn ppt_of(v: f64) -> f32 {
    let p = f32_of(v);
    if p > 0.0 { p } else { 150.0f32 / 72.0 }
}

/// The tokens of an item of cBoxes: separated by spaces (std.mem.tokenizeScalar), each read with parseFloat(f32), 0
/// when it is not a number.
fn box_numbers(item: &[u8]) -> impl Iterator<Item = f32> + '_ {
    item.split(|&c| c == b' ').filter(|t| !t.is_empty()).map(|t| parse_f32(t).unwrap_or(0.0))
}

/// cBoxes as ocrmarks reads it: one box per item of at least four numbers (a shorter item is dropped).
fn marks_boxes(arg: &[u8]) -> Vec<[f32; 4]> {
    let mut boxes = Vec::new();
    for item in arg.split(|&c| c == b';') {
        let mut b = [0.0f32; 4];
        let mut k = 0usize;
        for v in box_numbers(item) {
            if k >= 4 {
                break;
            }
            b[k] = v;
            k += 1;
        }
        if k == 4 {
            boxes.push(b);
        }
    }
    boxes
}

/// cBoxes as ocrfigures and ocrwipedrawn read it (the bridge's ocrBoxes): one box per item, a short item read as
/// zeros.
fn all_boxes(arg: &[u8]) -> Vec<[f32; 4]> {
    let mut boxes = Vec::new();
    for item in arg.split(|&c| c == b';') {
        let mut b = [0.0f32; 4];
        for (k, v) in box_numbers(item).take(4).enumerate() {
            b[k] = v;
        }
        boxes.push(b);
    }
    boxes
}

/// The rows of a read, and its numbers kept for ocrstats.
fn read_rows(models_dir: &[u8], rec_file: &[u8], image: &[u8], threads: i32) -> Answer {
    let r = match read::read(models_dir, rec_file, image, if threads < 1 { 4 } else { threads }) {
        Ok(r) => r,
        Err(e) => return failed(e, Vec::new()),
    };
    let rows = r
        .lines
        .iter()
        .map(|l| Item::List(vec![Item::Text(l.text.clone()), n(l.score), n(l.x0), n(l.y0), n(l.x1), n(l.y1), flag(l.flipped)]))
        .collect();
    *STATS.lock().unwrap_or_else(PoisonError::into_inner) = [fu(r.boxes), r.ms_det, r.ms_cls, r.ms_rec, r.ms_total, fu(r.votes_180)];
    Ok(rows)
}

/// stzengineneuralocrread(cModelsDir, cImage, nThreads)
pub fn ocr_read(models_dir: &[u8], image: &[u8], threads: i32) -> Answer {
    if !ledger::ran("ocr", b"ppocr_rec.gguf", image.len()) {
        return Ok(Vec::new());
    }
    read_rows(models_dir, b"", image, threads)
}

/// stzengineneuralocrreadwith(cModelsDir, cRecogniserFile, cImage, nThreads)
pub fn ocr_read_with(models_dir: &[u8], rec_file: &[u8], image: &[u8], threads: i32) -> Answer {
    let subject: &[u8] = if rec_file.is_empty() { b"ppocr_rec.gguf" } else { rec_file };
    if !ledger::ran("ocr", subject, image.len()) {
        return Ok(Vec::new());
    }
    read_rows(models_dir, rec_file, image, threads)
}

/// stzengineneuralocrstats()
pub fn ocr_stats() -> Vec<Item> {
    STATS.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|&v| n(v)).collect()
}

/// stzengineneuralocrmarks(cImage, nPixelsPerPoint, cBoxes)
pub fn ocr_marks(image: &[u8], ppt: f64, boxes: &[u8]) -> Answer {
    let r = match marks::marks_of(image, ppt_of(ppt), &marks_boxes(boxes)) {
        Ok(r) => r,
        Err(e) => return failed(e, Vec::new()),
    };
    let ml: Vec<Item> = r
        .marks
        .iter()
        .map(|m| {
            let kind: &[u8] = match m.kind {
                b'r' => b"rule",
                b'd' => b"dot",
                b'p' => b"panel",
                _ => b"fill",
            };
            Item::List(vec![Item::Text(kind.to_vec()), n32(m.x0), n32(m.y0), n32(m.x1), n32(m.y1)])
        })
        .collect();
    let sl: Vec<Item> = r.strokes.iter().map(|&v| n32(v)).collect();
    Ok(vec![Item::List(ml), Item::List(sl)])
}

/// stzengineneuralocrdeskew(cImage, cOut, nMinDegrees)
pub fn ocr_deskew(image: &[u8], out: &[u8], min_deg: f64) -> Result<f64, String> {
    match skew::deskew(image, out, f32_of(min_deg)) {
        Ok(d) => Ok(f64::from(d)),
        Err(e) => failed(e, -999.0),
    }
}

/// stzengineneuralocrprepare(cImage, cOut, nMinDegrees, bMaySharpen)
pub fn ocr_prepare(image: &[u8], out: &[u8], min_deg: f64, may_sharpen: f64) -> Answer {
    // (the Zig's `getnumber(p, 4) != 0`: a NaN is not 0)
    match skew::prepare(image, out, f32_of(min_deg), may_sharpen != 0.0) {
        Ok(r) => Ok(vec![n32(r.skew), n32(r.sharpness), flag(r.sharpened), flag(r.written)]),
        Err(e) => failed(e, Vec::new()),
    }
}

/// stzengineneuralocrdarkbands(cImage, nPixelsPerPoint, cOutPrefix)
pub fn ocr_dark_bands(image: &[u8], ppt: f64, prefix: &[u8]) -> Answer {
    let r = match marks::dark_bands(image, ppt_of(ppt), prefix) {
        Ok(r) => r,
        Err(e) => return failed(e, Vec::new()),
    };
    Ok(r.bands
        .iter()
        .zip(&r.paths)
        .map(|(b, p)| Item::List(vec![n(fu(b.x0)), n(fu(b.y0)), n(fu(b.x1)), n(fu(b.y1)), Item::Text(p.clone())]))
        .collect())
}

/// stzengineneuralocrfigures(cImage, nPixelsPerPoint, cBoxes)
pub fn ocr_figures(image: &[u8], ppt: f64, boxes: &[u8]) -> Answer {
    let of = match figures::figures_of(image, ppt_of(ppt), &all_boxes(boxes)) {
        Ok(r) => r,
        Err(e) => return failed(e, Vec::new()),
    };
    Ok(of
        .iter()
        .map(|f| {
            let kind: &[u8] = match f.kind {
                b's' => b"stamp",
                b'l' => b"logo",
                _ => b"",
            };
            Item::List(vec![Item::Text(kind.to_vec()), n32(f.x0), n32(f.y0), n32(f.x1), n32(f.y1), n32(f.ex0), n32(f.ex1)])
        })
        .collect())
}

/// stzengineneuralocrwipedrawn(cImage, cOut, nPixelsPerPoint, cBoxes)
pub fn ocr_wipe_drawn(image: &[u8], out: &[u8], ppt: f64, boxes: &[u8]) -> Answer {
    match figures::wipe_drawn(image, out, ppt_of(ppt), &all_boxes(boxes)) {
        Ok(t) => Ok(t.iter().map(|&b| flag(b)).collect()),
        Err(e) => failed(e, Vec::new()),
    }
}

/// stzengineneuralocrregion(cImage, cOut, nX0, nY0, nX1, nY1, nScale)
pub fn ocr_region(image: &[u8], out: &[u8], x0: f64, y0: f64, x1: f64, y1: f64, scale: f64) -> Result<i32, String> {
    match figures::write_region(image, out, f32_of(x0), f32_of(y0), f32_of(x1), f32_of(y1), f32_of(scale)) {
        Ok(()) => Ok(1),
        Err(e) => failed(e, 0),
    }
}

/// stzengineneuralocrplatformread(cImage, cLang, nTarget)
pub fn ocr_platform_read(image: &[u8], lang: &[u8], target: f64) -> Answer {
    if !ledger::ran_by_system("ocr", b"windows.media.ocr", image.len()) {
        return Ok(Vec::new());
    }
    let t = f32_of(target);
    let r = match winrt::read(image, lang, if t > 0.0 { t } else { 40.0 }) {
        Ok(r) => r,
        Err(Fail::Err(name)) => {
            // (this bridge sets the error's name whatever sentence was there)
            graph::set_error(name.as_bytes());
            return Ok(Vec::new());
        }
        Err(Fail::Stop(why)) => return Err(why),
    };
    let rows: Vec<Item> = r
        .lines
        .iter()
        .map(|l| {
            let mut row = vec![Item::Text(l.text.clone())];
            row.extend(l.bbox.iter().map(|&v| n32(v)));
            row.extend(l.mid.iter().map(|&v| n32(v)));
            Item::List(row)
        })
        .collect();
    Ok(vec![Item::Text(r.summary), Item::List(rows)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_are_read_as_the_two_bridges_read_them() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(marks_boxes(b"1 2 3 4;5 6 7;8  9 10 11 12"), vec![[1.0, 2.0, 3.0, 4.0], [8.0, 9.0, 10.0, 11.0]]);
        assert_eq!(all_boxes(b"1 2 3 4;5 6 7"), vec![[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 0.0]]);
        assert_eq!(all_boxes(b""), vec![[0.0; 4]]);
        assert_eq!(marks_boxes(b""), Vec::<[f32; 4]>::new());
        assert_eq!(all_boxes(b"x 2 y 4"), vec![[0.0, 2.0, 0.0, 4.0]]);
    }

    #[test]
    fn the_default_pixels_per_point_is_150_dpi() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(ppt_of(0.0), 150.0f32 / 72.0);
        assert_eq!(ppt_of(f64::NAN), 150.0f32 / 72.0);
        assert_eq!(ppt_of(-2.0), 150.0f32 / 72.0);
        assert_eq!(ppt_of(1.0), 1.0);
    }
}
