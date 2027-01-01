//! The OCR pipeline's images (NEURAL-SPLIT-01 part F2), ported from the head of engine/src/ocr_pipeline.zig at stzlib
//! 9f08c4dec: an 8-bit RGB image, decoded from a PNG, JPEG or BMP file by the vendored stb_image (built by build_f2.rs
//! as build.zig's addStb builds it), resized, cropped and turned by part F1's image_core (the engine's one
//! implementation of each), and written as a 24-bit BMP.
//!
//! Files are named by their bytes, as Zig names them: on Windows the bytes are WTF-8, turned into the UTF-16 the system
//! takes (`os_path`), so a name Zig opens is opened here; a failure is named as Zig names it (`io_name`).
//!
//! Differences from the Zig column, each by rule (no stop of the host): a size past usize (w*h*3) is OutOfMemory, where
//! the Zig's ReleaseSafe multiplication stops the host.

use super::Fail;
use super::num::zclamp;
use crate::part_f1::image_core::{self as core, View, ViewMut};
use crate::part_f1::ocr_graph::{set_error, txt};
use std::ffi::{c_int, c_void};
use std::io::{Read, Write};
use std::path::PathBuf;

unsafe extern "C" {
    // stb_image.h (vendor/stb, built by build_f2.rs): STBIDEF stbi_uc *stbi_load_from_memory(stbi_uc const *buffer,
    // int len, int *x, int *y, int *channels_in_file, int desired_channels); STBIDEF void stbi_image_free(void *)
    fn stbi_load_from_memory(buffer: *const u8, len: c_int, x: *mut c_int, y: *mut c_int, comp: *mut c_int, req: c_int) -> *mut u8;
    fn stbi_image_free(p: *mut c_void);
    // STBIDEF int stbi_info_from_memory(stbi_uc const *buffer, int len, int *x, int *y, int *comp);
    fn stbi_info_from_memory(buffer: *const u8, len: c_int, x: *mut c_int, y: *mut c_int, comp: *mut c_int) -> c_int;
    // void stz_stb_allow(size_t bytes): what stb_image may still ask on this thread (written by stz_cbuild)
    fn stz_stb_allow(bytes: usize);
}

/// The most bytes an image file may have (the Zig's readToEndAlloc limit, 512 MiB).
const FILE_LIMIT: usize = 512 << 20;

/// The most dots a picture may declare, stz_image's own limit: past it the file is refused from its header.
const MOST_DOTS: u64 = 200_000_000;

/// While it lives, the memory stb_image may still ask on this thread; stb_budget.c counts it. A picture's data may open
/// into more than its header declares, so the header alone bounds nothing.
struct Budget;

impl Budget {
    fn of(bytes: u64) -> Budget {
        // SAFETY: a store in a variable of this thread
        unsafe { stz_stb_allow(usize::try_from(bytes).unwrap_or(usize::MAX)) };
        Budget
    }
}

impl Drop for Budget {
    fn drop(&mut self) {
        // SAFETY: as above; the largest number is no limit
        unsafe { stz_stb_allow(usize::MAX) };
    }
}

/// An 8-bit RGB image, rows top to bottom, 3 bytes per pixel.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Image {
    /// The 3 bytes of the pixel at (x, y).
    pub fn at(&self, x: usize, y: usize) -> &[u8] {
        let i = (y * self.w + x) * 3;
        &self.px[i..i + 3]
    }

    pub fn view(&self) -> View<'_> {
        View { w: self.w, h: self.h, c: 3, px: &self.px }
    }

    pub fn view_mut(&mut self) -> ViewMut<'_> {
        ViewMut { w: self.w, h: self.h, c: 3, px: &mut self.px }
    }
}

/// w*h*3, OutOfMemory past usize.
fn bytes_of(w: usize, h: usize) -> Result<usize, Fail> {
    w.checked_mul(h).and_then(|n| n.checked_mul(3)).ok_or(Fail::Err("OutOfMemory"))
}

/// A vector of n zero bytes, or OutOfMemory.
pub fn zeros<T: Clone + Default>(n: usize) -> Result<Vec<T>, Fail> {
    core::try_vec(n, T::default()).ok_or(Fail::Err("OutOfMemory"))
}

/// A black w x h image.
pub fn new_image(w: usize, h: usize) -> Result<Image, Fail> {
    Ok(Image { w, h, px: zeros(bytes_of(w, h)?)? })
}

/// A file's bytes as the system's path: WTF-8 on Windows, as Zig's std.fs reads a path (InvalidWtf8 otherwise).
pub fn os_path(p: &[u8]) -> Result<PathBuf, Fail> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let w = wtf8_to_wide(p).ok_or(Fail::Err("InvalidWtf8"))?;
        Ok(PathBuf::from(std::ffi::OsString::from_wide(&w)))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(p)))
    }
}

/// WTF-8 to UTF-16 (std.unicode.wtf8ToWtf16Le): UTF-8 in which a surrogate code point may stand alone, but never a
/// high surrogate followed by a low one (that pair is written as one 4-byte sequence). None when the bytes are not
/// WTF-8.
pub fn wtf8_to_wide(b: &[u8]) -> Option<Vec<u16>> {
    let mut out: Vec<u16> = Vec::new();
    let mut i = 0usize;
    let mut last_high = false;
    while i < b.len() {
        let c0 = u32::from(b[i]);
        let (cp, n) = if c0 < 0x80 {
            (c0, 1)
        } else if (0xC2..=0xDF).contains(&c0) {
            let c1 = u32::from(*b.get(i + 1)?);
            if c1 & 0xC0 != 0x80 {
                return None;
            }
            (((c0 & 0x1F) << 6) | (c1 & 0x3F), 2)
        } else if (0xE0..=0xEF).contains(&c0) {
            let (c1, c2) = (u32::from(*b.get(i + 1)?), u32::from(*b.get(i + 2)?));
            if c1 & 0xC0 != 0x80 || c2 & 0xC0 != 0x80 {
                return None;
            }
            let cp = ((c0 & 0x0F) << 12) | ((c1 & 0x3F) << 6) | (c2 & 0x3F);
            if cp < 0x800 {
                return None;
            }
            (cp, 3)
        } else if (0xF0..=0xF4).contains(&c0) {
            let (c1, c2, c3) = (u32::from(*b.get(i + 1)?), u32::from(*b.get(i + 2)?), u32::from(*b.get(i + 3)?));
            if c1 & 0xC0 != 0x80 || c2 & 0xC0 != 0x80 || c3 & 0xC0 != 0x80 {
                return None;
            }
            let cp = ((c0 & 0x07) << 18) | ((c1 & 0x3F) << 12) | ((c2 & 0x3F) << 6) | (c3 & 0x3F);
            if !(0x10000..=0x10FFFF).contains(&cp) {
                return None;
            }
            (cp, 4)
        } else {
            return None;
        };
        let high = (0xD800..=0xDBFF).contains(&cp);
        let low = (0xDC00..=0xDFFF).contains(&cp);
        if low && last_high {
            // an encoded surrogate PAIR is not WTF-8
            return None;
        }
        last_high = high;
        if cp >= 0x10000 {
            let v = cp - 0x10000;
            out.push(u16::try_from(0xD800 + (v >> 10)).ok()?);
            out.push(u16::try_from(0xDC00 + (v & 0x3FF)).ok()?);
        } else {
            out.push(u16::try_from(cp).ok()?);
        }
        i += n;
    }
    Some(out)
}

/// Zig's name for a file system failure; a directory opened as a file is IsDir, as the Zig's OpenFile says.
pub fn io_name(e: &std::io::Error, path: &std::path::Path) -> &'static str {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NotFound => "FileNotFound",
        K::PermissionDenied | K::IsADirectory if path.is_dir() => "IsDir",
        K::PermissionDenied => "AccessDenied",
        K::IsADirectory => "IsDir",
        K::NotADirectory => "NotDir",
        K::InvalidInput | K::InvalidFilename => "BadPathName",
        K::AlreadyExists => "PathAlreadyExists",
        K::OutOfMemory => "OutOfMemory",
        K::StorageFull => "NoSpaceLeft",
        K::FileTooLarge => "FileTooBig",
        _ => match e.raw_os_error() {
            Some(206) => "NameTooLong",
            Some(123 | 161) => "BadPathName",
            Some(32 | 33) => "AccessDenied",
            _ => "Unexpected",
        },
    }
}

/// Decodes a PNG, JPEG or BMP file into RGB.
pub fn load_image(path: &[u8]) -> Result<Image, Fail> {
    let opened = os_path(path).and_then(|p| std::fs::File::open(&p).map_err(|e| Fail::Err(io_name(&e, &p))));
    let mut f = match opened {
        Ok(f) => f,
        Err(Fail::Err(name)) => {
            set_error(&txt!("the image could not be opened: ", path, " (", name, ")"));
            return Err(Fail::Err(name));
        }
        Err(stop) => return Err(stop),
    };
    // readToEndAlloc(gpa, 512 << 20): FileTooBig past the limit
    let mut bytes: Vec<u8> = Vec::new();
    let p = os_path(path)?;
    let n = Read::by_ref(&mut f)
        .take(u64::try_from(FILE_LIMIT).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Fail::Err(io_name(&e, &p)))?;
    if n > FILE_LIMIT {
        return Err(Fail::Err("FileTooBig"));
    }
    let len = c_int::try_from(bytes.len()).map_err(|_| Fail::Err("FileTooBig"))?;
    let (mut w, mut h, mut comp): (c_int, c_int, c_int) = (0, 0, 0);
    // SAFETY: a buffer of `len` bytes and three places for the sizes; a file it cannot read leaves them zero or as read
    let known = unsafe { stbi_info_from_memory(bytes.as_ptr(), len, &raw mut w, &raw mut h, &raw mut comp) } != 0;
    let dots = u64::try_from(w).unwrap_or(0).saturating_mul(u64::try_from(h).unwrap_or(0));
    if known && dots > MOST_DOTS {
        set_error(&txt!("the image is too large, more than 200 million dots: ", path));
        return Err(Fail::Err("BadImage"));
    }
    let dots = if known { dots } else { 0 };
    // what a decoder asks at most, all its steps together: a 16-bit interlaced PNG asks nine times its pixels' bytes
    let _budget = Budget::of((64 << 20) + dots * 4 * 12 + 2 * u64::try_from(len).unwrap_or(0));
    // SAFETY: a buffer of `len` bytes and three places for the sizes; stb_image answers null or w*h*3 bytes it owns.
    let px = unsafe { stbi_load_from_memory(bytes.as_ptr(), len, &raw mut w, &raw mut h, &raw mut comp, 3) };
    if px.is_null() {
        set_error(&txt!("the image could not be decoded (PNG, JPEG or BMP): ", path));
        return Err(Fail::Err("BadImage"));
    }
    let wu = usize::try_from(w).unwrap_or(0);
    let hu = usize::try_from(h).unwrap_or(0);
    let copied = bytes_of(wu, hu).and_then(|n| {
        let mut v: Vec<u8> = Vec::new();
        v.try_reserve_exact(n).map_err(|_| Fail::Err("OutOfMemory"))?;
        // SAFETY: stb_image's buffer holds w*h*3 bytes (3 channels were asked for), alive until it is freed below.
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(px, n) });
        Ok(v)
    });
    // SAFETY: the buffer stb_image answered, freed once.
    unsafe { stbi_image_free(px.cast::<c_void>()) };
    Ok(Image { w: wu, h: hu, px: copied? })
}

/// Bilinear resize with half-pixel centres (image_core's, the pipeline's arithmetic exactly).
pub fn resize(src: &Image, dw: usize, dh: usize) -> Result<Image, Fail> {
    let mut dst = new_image(dw, dh)?;
    core::resize_bilinear(src.view(), dst.view_mut()).ok_or(Fail::Err("OutOfMemory"))?;
    Ok(dst)
}

/// A rectangle of the image, rows and columns clamped at the border (OpenCV's BORDER_REPLICATE).
pub fn crop(src: &Image, x0: i64, y0: i64, w: usize, h: usize) -> Result<Image, Fail> {
    let mut dst = new_image(w, h)?;
    // the source is a decoded image (at least one pixel) and dst has its 3 channels: the crop cannot refuse
    core::crop_replicate(src.view(), x0, y0, dst.view_mut());
    Ok(dst)
}

/// A quarter turn counter-clockwise (numpy's rot90): three clockwise turns in image_core.
pub fn rot90(src: &Image) -> Result<Image, Fail> {
    let mut dst = new_image(src.h, src.w)?;
    core::quarter_turn(src.view(), 3, dst.view_mut());
    Ok(dst)
}

/// Half a turn in place.
pub fn rot180(im: &mut Image) {
    let n = im.w * im.h;
    for i in 0..n / 2 {
        let a = i * 3;
        let b = (n - 1 - i) * 3;
        for k in 0..3 {
            im.px.swap(a + k, b + k);
        }
    }
}

/// The image written to `path` as a 24-bit BMP (image_core's).
pub fn write_bmp(path: &[u8], im: &Image) -> Result<(), Fail> {
    let buf = core::bmp24(im.view()).ok_or(Fail::Err("OutOfMemory"))?;
    let p = os_path(path)?;
    let mut f = std::fs::File::create(&p).map_err(|e| Fail::Err(io_name(&e, &p)))?;
    f.write_all(&buf).map_err(|e| Fail::Err(io_name(&e, &p)))
}

/// std.fs.path.join of two parts, as Zig joins on this system: the separator is '\\' on Windows ('/' elsewhere), both
/// '/' and '\\' count as one there; none is added when either side already has one, and one of two is dropped; an
/// empty part is skipped.
pub fn join_path(dir: &[u8], name: &[u8]) -> Vec<u8> {
    let (sep, is_sep): (u8, fn(u8) -> bool) =
        if cfg!(windows) { (b'\\', |c| c == b'/' || c == b'\\') } else { (b'/', |c| c == b'/') };
    if dir.is_empty() {
        return name.to_vec();
    }
    if name.is_empty() {
        return dir.to_vec();
    }
    let mut out = dir.to_vec();
    let prev_sep = is_sep(dir[dir.len() - 1]);
    let this_sep = is_sep(name[0]);
    if !prev_sep && !this_sep {
        out.push(sep);
    }
    if prev_sep && this_sep {
        out.extend_from_slice(&name[1..]);
    } else {
        out.extend_from_slice(name);
    }
    out
}

/// Bilinear sample of one channel at (sx, sy), the deskew's turn (kept here beside the other pixel reads).
pub fn bilinear_at(im: &Image, sx: f32, sy: f32, k: usize, x0: usize, y0: usize) -> f32 {
    let x1 = (x0 + 1).min(im.w - 1);
    let y1 = (y0 + 1).min(im.h - 1);
    let fx = sx - super::num::fu32(x0);
    let fy = sy - super::num::fu32(y0);
    let v00 = f32::from(im.at(x0, y0)[k]);
    let v10 = f32::from(im.at(x1, y0)[k]);
    let v01 = f32::from(im.at(x0, y1)[k]);
    let v11 = f32::from(im.at(x1, y1)[k]);
    (v00 * (1.0 - fx) + v10 * fx) * (1.0 - fy) + (v01 * (1.0 - fx) + v11 * fx) * fy
}

/// A value clamped to 0..=255 and rounded, as a byte (the caller's value is finite).
pub fn byte_of(v: f64) -> u8 {
    let r = zclamp(v.round(), 0.0, 255.0);
    u8::try_from(stz_seam::exact_u64(r).unwrap_or(0)).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_is_zigs() {
        let _serial = crate::ocr_error::serial();
        let s = if cfg!(windows) { "\\" } else { "/" };
        assert_eq!(join_path(b"a", b"b"), format!("a{s}b").into_bytes());
        assert_eq!(join_path(b"a/", b"b"), b"a/b".to_vec());
        assert_eq!(join_path(b"a/", b"/b"), b"a/b".to_vec());
        assert_eq!(join_path(b"", b"b"), b"b".to_vec());
    }

    #[test]
    fn wtf8_takes_a_lone_surrogate_and_refuses_a_pair() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(wtf8_to_wide(b"ab").unwrap(), vec![97, 98]);
        assert_eq!(wtf8_to_wide(&[0xED, 0xA0, 0x80]).unwrap(), vec![0xD800]);
        assert!(wtf8_to_wide(&[0xED, 0xA0, 0x80, 0xED, 0xB0, 0x80]).is_none());
        assert!(wtf8_to_wide(&[0xFF]).is_none());
        assert_eq!(wtf8_to_wide("é😀".as_bytes()).unwrap(), "é😀".encode_utf16().collect::<Vec<u16>>());
    }

    #[test]
    fn half_a_turn_reverses_the_pixels() {
        let _serial = crate::ocr_error::serial();
        let mut im = Image { w: 3, h: 1, px: vec![1, 1, 1, 2, 2, 2, 3, 3, 3] };
        rot180(&mut im);
        assert_eq!(im.px, vec![3, 3, 3, 2, 2, 2, 1, 1, 1]);
    }

    // ---- a small file that opens into a very large picture: stz_image's own tests, through a file ----

    /// The tests that call this hold ocr_error's lock, so one name is enough.
    fn decode(bytes: &[u8]) -> Option<Image> {
        let p = std::env::temp_dir().join(format!("stz_ocr_limit_{}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        let made = load_image(p.to_str().unwrap().as_bytes()).ok();
        std::fs::remove_file(&p).unwrap();
        made
    }

    /// `n` zero bytes in the zlib format, 160 times smaller: one literal, then repeats of 258 from distance 1.
    fn packed_zeros(n: usize) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let (mut acc, mut bits) = (0u32, 0u32);
        let mut put = |v: u32, len: u32, out: &mut Vec<u8>| {
            for i in 0..len {
                acc |= ((v >> i) & 1) << bits;
                bits += 1;
                if bits == 8 {
                    out.push(u8::try_from(acc).unwrap());
                    acc = 0;
                    bits = 0;
                }
            }
        };
        put(0b011, 3, &mut out);
        put(0b0000_1100, 8, &mut out);
        let times = (n - 1) / 258;
        for _ in 0..times {
            put(0b1010_0011, 8, &mut out);
            put(0, 5, &mut out);
        }
        put(0, 7, &mut out);
        put(0, 7, &mut out);
        let made = u32::try_from((times * 258 + 1) % 65521).unwrap();
        out.extend_from_slice(&((made << 16) | 1).to_be_bytes());
        out
    }

    /// A PNG of w x h, 8-bit gray, whose data is `packed` (stb_image does not check the CRC).
    fn png(w: u32, h: u32, packed: &[u8]) -> Vec<u8> {
        let mut f = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |t: &[u8], d: &[u8]| {
            f.extend_from_slice(&u32::try_from(d.len()).unwrap().to_be_bytes());
            f.extend_from_slice(t);
            f.extend_from_slice(d);
            f.extend_from_slice(&[0; 4]);
        };
        let mut head = Vec::new();
        head.extend_from_slice(&w.to_be_bytes());
        head.extend_from_slice(&h.to_be_bytes());
        head.extend_from_slice(&[8, 0, 0, 0, 0]);
        chunk(b"IHDR", &head);
        chunk(b"IDAT", packed);
        chunk(b"IEND", &[]);
        f
    }

    #[test]
    fn a_picture_of_one_dot_does_not_open_into_400_mb() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(decode(&png(1, 1, &packed_zeros(600))).map(|p| p.px.len()), Some(3));
        let small = png(1, 1, &packed_zeros(400 << 20));
        assert!(small.len() < 4 << 20);
        assert!(decode(&small).is_none());
    }

    #[test]
    fn a_header_that_declares_too_many_dots_is_refused_at_once() {
        let _serial = crate::ocr_error::serial();
        // a BMP of 54 bytes: stb_image fills what is missing with zeros
        let bmp = |w: i32, h: i32| {
            let mut f = b"BM".to_vec();
            for v in [54, 0, 54, 40, w, h, (24 << 16) | 1, 0, 0, 0, 0, 0, 0] {
                f.extend_from_slice(&i32::to_le_bytes(v));
            }
            f
        };
        assert_eq!(decode(&bmp(4, 4)).map(|p| p.px.len()), Some(48));
        let t = std::time::Instant::now();
        assert!(decode(&bmp(15000, 14000)).is_none());
        assert!(decode(&png(20000, 20000, &packed_zeros(600))).is_none());
        assert!(t.elapsed().as_millis() < 200, "{:?}", t.elapsed());
    }

    #[test]
    fn an_ordinary_picture_that_packs_well_is_read() {
        let _serial = crate::ocr_error::serial();
        // 5000 x 4000 white: 1 + 5000 bytes a row
        assert_eq!(decode(&png(5000, 4000, &packed_zeros(5001 * 4000 + 300))).map(|p| p.px.len()), Some(60_000_000));
    }
}
