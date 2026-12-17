//! Part F2's page functions on synthetic pages whose answers are worked out by hand from ocr_pipeline.zig (the same
//! pages, and the same answers, as the part's guard scenes F2.2 to F2.6, neural_guard_f2.haro), and, when the models
//! and pages are given (STZ_NEURAL_OCR_MODELS, STZ_NEURAL_OCR_PAGES), a read of real pages: printed, for a reader.

use super::figures::{figures_of, wipe_drawn, write_region};
use super::marks::{dark_bands, marks_of};
use super::skew::{deskew, prepare};

type Rect = (usize, usize, usize, usize, [u8; 3]);

const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];

/// A 24-bit BMP of a white w x h page with the rectangles painted in order (x1 and y1 past the last pixel); w*3 is a
/// multiple of 4 on every page here, so no row is padded.
fn bmp(w: usize, h: usize, rects: &[Rect]) -> Vec<u8> {
    let mut px = vec![255u8; w * h * 3];
    for &(x0, y0, x1, y1, c) in rects {
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * w + x) * 3;
                px[i..i + 3].copy_from_slice(&c);
            }
        }
    }
    let row = w * 3;
    let size = 54 + row * h;
    let mut out = vec![0u8; 54];
    out[0] = b'B';
    out[1] = b'M';
    out[2..6].copy_from_slice(&u32::try_from(size).unwrap().to_le_bytes());
    out[10..14].copy_from_slice(&54u32.to_le_bytes());
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&i32::try_from(w).unwrap().to_le_bytes());
    out[22..26].copy_from_slice(&i32::try_from(h).unwrap().to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    out[34..38].copy_from_slice(&u32::try_from(row * h).unwrap().to_le_bytes());
    for y in (0..h).rev() {
        for x in 0..w {
            let i = (y * w + x) * 3;
            out.extend_from_slice(&[px[i + 2], px[i + 1], px[i]]);
        }
    }
    out
}

struct Work(std::path::PathBuf);

impl Work {
    fn new(name: &str) -> Work {
        let d = std::env::temp_dir().join(format!("stz_f2_scene_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Work(d)
    }
    fn path(&self, f: &str) -> Vec<u8> {
        self.0.join(f).to_str().unwrap().as_bytes().to_vec()
    }
    fn write(&self, f: &str, bytes: &[u8]) -> Vec<u8> {
        std::fs::write(self.0.join(f), bytes).unwrap();
        self.path(f)
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn page_a() -> Vec<u8> {
    bmp(
        300,
        200,
        &[
            (40, 50, 240, 52, BLACK),
            (270, 100, 272, 160, BLACK),
            (20, 120, 26, 126, BLACK),
            (100, 120, 180, 140, [200, 200, 200]),
            (200, 160, 203, 170, BLACK),
        ],
    )
}

fn page_e() -> Vec<u8> {
    let mut r: Vec<Rect> = Vec::new();
    for i in 0..8usize {
        let y = 60 + 40 * i;
        let mut x = 40usize;
        while x <= 554 {
            // x * tan(1 degree), rounded: tan(1 degree) = 0.01745506
            let dy = (x * 1_745_506 + 50_000_000) / 100_000_000;
            r.push((x, y + dy, x + 6, y + dy + 2, BLACK));
            x += 12;
        }
    }
    bmp(600, 400, &r)
}

fn page_f() -> Vec<u8> {
    let g = [128, 128, 128];
    bmp(400, 200, &[(99, 20, 100, 180, g), (100, 20, 110, 180, BLACK), (110, 20, 111, 180, g)])
}

#[test]
fn scene_marks_on_page_a() {
    let _serial = crate::ocr_error::serial();
    let w = Work::new("a");
    let a = w.write("a.bmp", &page_a());
    let r = marks_of(&a, 1.0, &[[195.0, 155.0, 208.0, 175.0], [0.0, 0.0, 2.0, 2.0], [10.0, 10.0, 40.0, 30.0]]).unwrap();
    let got: Vec<(u8, [f32; 4])> = r.marks.iter().map(|m| (m.kind, [m.x0, m.y0, m.x1, m.y1])).collect();
    assert_eq!(
        got,
        vec![
            (b'f', [100.0, 120.0, 180.0, 140.0]),
            (b'r', [40.0, 50.0, 240.0, 52.0]),
            (b'r', [270.0, 100.0, 272.0, 160.0]),
            (b'd', [20.0, 120.0, 26.0, 126.0]),
        ]
    );
    assert_eq!(r.strokes, vec![3.75, 0.0, 0.0]);
    // the default pixels per point (150/72) finds the same marks
    let r0 = marks_of(&a, 150.0 / 72.0, &[]).unwrap();
    assert_eq!(r0.marks, r.marks);
    // a line's box over the horizontal rule: the rule is then the line's letters, not a rule; its stroke width is the
    // ink inside the box (160 black pixels, 160) over the ridge (every pixel of a 2-px line is on it: 160)
    let r1 = marks_of(&a, 1.0, &[[100.0, 40.0, 180.0, 60.0]]).unwrap();
    let got1: Vec<u8> = r1.marks.iter().map(|m| m.kind).collect();
    assert_eq!(got1, vec![b'f', b'r', b'd']);
    assert_eq!(r1.marks[1].x0, 270.0);
    assert_eq!(r1.strokes, vec![1.0]);
    // the region of the fill, as it stands and enlarged 8 times (a NaN scale is the upper bound)
    let out = w.path("r.bmp");
    write_region(&a, &out, 100.0, 120.0, 180.0, 140.0, 1.0).unwrap();
    let b = std::fs::read(w.0.join("r.bmp")).unwrap();
    assert_eq!(b.len(), 4854);
    assert_eq!(b[4614], 200);
    write_region(&a, &out, 100.0, 120.0, 180.0, 140.0, f32::NAN).unwrap();
    assert_eq!(std::fs::read(w.0.join("r.bmp")).unwrap().len(), 307_254);
    write_region(&a, &out, 50.0, 50.0, 10.0, 10.0, 1.0).unwrap();
    let b = std::fs::read(w.0.join("r.bmp")).unwrap();
    assert_eq!((b.len(), b[54], b[55], b[56]), (58, 0, 0, 0));
    write_region(&a, &out, 100.0, 120.0, 180.0, 140.0, 0.5).unwrap();
    assert_eq!(std::fs::read(w.0.join("r.bmp")).unwrap().len(), 4854);
    // a page with no colour: no figure, nothing wiped, nothing written
    let f = figures_of(&a, 1.0, &[[195.0, 155.0, 208.0, 175.0]]).unwrap();
    assert_eq!(f[0].kind, 0);
    let t = wipe_drawn(&a, &w.path("none.bmp"), 1.0, &[[195.0, 155.0, 208.0, 175.0]]).unwrap();
    assert_eq!(t, vec![false]);
    assert!(!w.0.join("none.bmp").exists());
}

#[test]
fn scene_dark_band_on_page_b() {
    let _serial = crate::ocr_error::serial();
    let w = Work::new("b");
    let b = w.write("b.bmp", &bmp(400, 200, &[(0, 20, 400, 80, [30, 30, 30]), (50, 40, 150, 56, WHITE)]));
    let prefix = w.path("band");
    let r = dark_bands(&b, 1.0, &prefix).unwrap();
    assert_eq!(r.bands.len(), 1);
    assert_eq!((r.bands[0].x0, r.bands[0].y0, r.bands[0].x1, r.bands[0].y1), (0, 20, 400, 80));
    let f = std::fs::read(w.0.join("band_1.bmp")).unwrap();
    assert_eq!(f.len(), 288_054);
    assert_eq!(&f[151_854..151_857], &[0, 0, 0]);
    assert_eq!(&f[285_654..285_657], &[255, 255, 255]);
    // at the default 150/72 pixels per point (cells of 4 px) the same band
    let prefix2 = w.path("band2");
    let r2 = dark_bands(&b, 150.0 / 72.0, &prefix2).unwrap();
    assert_eq!(r2.bands, r.bands);
    // a band with nothing written on it is left
    let b2 = w.write("b2.bmp", &bmp(400, 200, &[(0, 20, 400, 80, [30, 30, 30])]));
    assert!(dark_bands(&b2, 1.0, &w.path("band3")).unwrap().bands.is_empty());
}

#[test]
fn scene_figures_on_page_c() {
    let _serial = crate::ocr_error::serial();
    let w = Work::new("c");
    let blue = [0, 0, 255];
    let c = w.write(
        "c.bmp",
        &bmp(
            300,
            300,
            &[
                (100, 100, 200, 104, blue),
                (100, 196, 200, 200, blue),
                (100, 104, 104, 196, blue),
                (196, 104, 200, 196, blue),
                (130, 145, 170, 155, blue),
                (20, 250, 80, 260, BLACK),
                (22, 22, 42, 58, [255, 0, 0]),
                (45, 25, 89, 55, BLACK),
            ],
        ),
    );
    let f = figures_of(&c, 1.0, &[[128.0, 143.0, 172.0, 157.0], [18.0, 248.0, 82.0, 262.0], [20.0, 20.0, 90.0, 60.0]]).unwrap();
    let got: Vec<(u8, [f32; 6])> = f.iter().map(|x| (x.kind, [x.x0, x.y0, x.x1, x.y1, x.ex0, x.ex1])).collect();
    assert_eq!(
        got,
        vec![(b's', [100.0, 100.0, 200.0, 200.0, 0.0, 0.0]), (0, [0.0; 6]), (b'l', [20.0, 20.0, 90.0, 60.0, 22.0, 42.0])]
    );
}

#[test]
fn scene_wipe_on_page_d() {
    let _serial = crate::ocr_error::serial();
    let w = Work::new("d");
    let d = w.write("d.bmp", &bmp(300, 200, &[(50, 100, 250, 114, BLACK), (20, 120, 280, 122, [255, 0, 0])]));
    let out = w.path("wiped.bmp");
    let t = wipe_drawn(&d, &out, 1.0, &[[48.0, 98.0, 252.0, 116.0], [48.0, 20.0, 252.0, 34.0], [0.0; 4]]).unwrap();
    assert_eq!(t, vec![true, false, false]);
    let f = std::fs::read(w.0.join("wiped.bmp")).unwrap();
    assert_eq!(f.len(), 180_054);
    assert_eq!(&f[71_454..71_457], &[255, 255, 255]);
    assert_eq!(&f[84_954..84_957], &[0, 0, 0]);
}

#[test]
fn scene_skew_on_pages_e_and_f() {
    let _serial = crate::ocr_error::serial();
    let w = Work::new("e");
    let e = w.write("e.bmp", &page_e());
    let out = w.path("level.bmp");
    let deg = deskew(&e, &out, 0.3).unwrap();
    eprintln!("[f2 scene] page E's skew: {deg}");
    assert!((deg - 1.0).abs() < 0.1, "{deg}");
    assert_eq!(std::fs::read(w.0.join("level.bmp")).unwrap().len(), 720_054);
    assert_eq!(deskew(&e, &w.path("level5.bmp"), 5.0).unwrap(), 0.0);
    assert!(!w.0.join("level5.bmp").exists());
    let blank = w.write("blank.bmp", &bmp(200, 200, &[]));
    assert_eq!(deskew(&blank, &w.path("level_b.bmp"), 0.1).unwrap(), 0.0);
    assert!(!w.0.join("level_b.bmp").exists());
    let p = prepare(&e, &w.path("prep_e.bmp"), 0.5, true).unwrap();
    eprintln!("[f2 scene] prepare(E): {p:?}");
    assert!((p.skew - deg).abs() < 1e-6 && p.sharpness == 1.0 && !p.sharpened && p.written);
    let f = w.write("f.bmp", &page_f());
    let p = prepare(&f, &w.path("prep_f.bmp"), 0.5, true).unwrap();
    eprintln!("[f2 scene] prepare(F): {p:?}");
    assert!(p.skew == 0.0 && (f64::from(p.sharpness) - 128.0 / 255.0).abs() < 1e-6 && p.sharpened && p.written);
    let pf = std::fs::read(w.0.join("prep_f.bmp")).unwrap();
    assert_eq!(pf.len(), 240_054);
    assert_eq!((pf[119_169], pf[119_754]), (0, 255));
    let p = prepare(&f, &w.path("prep_f2.bmp"), 0.5, false).unwrap();
    assert!(!p.sharpened && !p.written);
    assert!(!w.0.join("prep_f2.bmp").exists());
}

/// A read of real pages, when the models and the pages are given: printed for a reader (not judged here).
#[test]
fn scene_read_real_pages_when_given() {
    let _serial = crate::ocr_error::serial();
    let (Some(models), Some(pages)) = (std::env::var_os("STZ_NEURAL_OCR_MODELS"), std::env::var_os("STZ_NEURAL_OCR_PAGES")) else {
        eprintln!("[f2 scene] NOT RUN: STZ_NEURAL_OCR_MODELS and STZ_NEURAL_OCR_PAGES are not both set");
        return;
    };
    let models = models.to_str().unwrap().as_bytes().to_vec();
    let pages = std::path::PathBuf::from(pages);
    let w = Work::new("read");
    let cases: [(&str, [f32; 4], &[u8]); 4] = [
        ("z09_p1_150dpi.png", [180.0, 185.0, 1110.0, 255.0], b""),
        ("z09_p1_150dpi.png", [70.0, 295.0, 1140.0, 352.0], b""),
        ("u06_p1_150dpi.png", [110.0, 285.0, 600.0, 330.0], b"ppocr_rec_cyrillic.gguf"),
        ("y11_p1_150dpi.png", [115.0, 1225.0, 330.0, 1262.0], b"ppocr_rec_arabic.gguf"),
    ];
    for (i, (page, r, rec)) in cases.iter().enumerate() {
        let src = pages.join(page).to_str().unwrap().as_bytes().to_vec();
        let out = w.path(&format!("region{i}.bmp"));
        write_region(&src, &out, r[0], r[1], r[2], r[3], 1.0).unwrap();
        let t0 = std::time::Instant::now();
        let res = super::read::read(&models, rec, &out, 4);
        match res {
            Ok(res) => {
                eprintln!("[f2 scene] {page} {r:?}: {} boxes, {} ms", res.boxes, t0.elapsed().as_millis());
                for l in &res.lines {
                    eprintln!(
                        "   {:.3} [{} {} {} {}] {} {}",
                        l.score,
                        l.x0,
                        l.y0,
                        l.x1,
                        l.y1,
                        l.flipped,
                        String::from_utf8_lossy(&l.text)
                    );
                }
            }
            Err(e) => eprintln!("[f2 scene] {page}: {e:?}, {}", String::from_utf8_lossy(&crate::ocr_error::get())),
        }
        if cfg!(windows) && i < 2 {
            match super::winrt::read(&out, b"fr-FR", 40.0) {
                Ok(p) => {
                    eprintln!("[f2 scene] platform: {}", String::from_utf8_lossy(&p.summary));
                    for l in &p.lines {
                        eprintln!("   {:?} {:?} {}", l.bbox, l.mid, String::from_utf8_lossy(&l.text));
                    }
                }
                Err(e) => eprintln!("[f2 scene] platform: {e:?}"),
            }
        }
    }
}

/// The failures F2.0 and F2.1 read, through the natives (their sentences are the process's one error text: this test
/// reads it right after each call).
#[test]
fn scene_failures_and_their_sentences() {
    let _serial = crate::ocr_error::serial();
    use crate::ocr_error;
    use stz_seam::Item;
    let w = Work::new("fail");
    let dir = w.0.to_str().unwrap().as_bytes().to_vec();
    let absent = w.path("absent.png");
    let text = |v: &[Item]| v.len();
    // a folder is no file
    assert_eq!(text(&super::ocr_marks(&dir, 1.0, b"").unwrap()), 0);
    let mut want = b"the image could not be opened: ".to_vec();
    want.extend_from_slice(&dir);
    want.extend_from_slice(b" (IsDir)");
    assert_eq!(ocr_error::get(), want);
    // a failure with no sentence of its own keeps the one there
    let b = w.write("b.bmp", &bmp(400, 200, &[(0, 20, 400, 80, [30, 30, 30]), (50, 40, 150, 56, WHITE)]));
    assert_eq!(text(&super::ocr_dark_bands(&b, 1.0, &w.path("no_folder/band")).unwrap()), 0);
    assert_eq!(ocr_error::get(), want);
    // figures and wipe answer before the image when no box has a height
    assert_eq!(super::ocr_figures(&absent, 1.0, b"").unwrap().len(), 1);
    assert_eq!(super::ocr_wipe_drawn(&absent, &w.path("x.bmp"), 1.0, b"").unwrap().len(), 1);
    assert_eq!(super::ocr_deskew(&absent, &w.path("x.bmp"), 0.3), Ok(-999.0));
    assert_eq!(super::ocr_region(&absent, &w.path("x.bmp"), 0.0, 0.0, 1.0, 1.0, 1.0), Ok(0));
    // a read of a folder with no graph
    let mut d = dir.clone();
    d.push(b'/');
    assert_eq!(super::ocr_read(&d, &absent, 1).unwrap().len(), 0);
    let mut want_det = b"the file could not be read: ".to_vec();
    want_det.extend_from_slice(&d);
    want_det.extend_from_slice(b"ppocr_det.gguf");
    assert_eq!(ocr_error::get(), want_det);
    if cfg!(windows) {
        let r = super::ocr_platform_read(&absent, b"zz-ZZ", 40.0).unwrap();
        assert!(matches!(&r[0], Item::Text(t) if t == b"NO ENGINE for zz-ZZ"), "{r:?}");
        assert!(super::ocr_platform_read(&absent, &[255], 40.0).unwrap().is_empty());
        assert_eq!(ocr_error::get(), b"InvalidUtf8".to_vec());
        let r = super::ocr_platform_read(&absent, b"fr-FR", 40.0).unwrap();
        eprintln!("[f2 scene] platform, no file, fr-FR: {r:?}");
    }
}
