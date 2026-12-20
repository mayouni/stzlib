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
}

/// The most bytes an image file may have (the Zig's readToEndAlloc limit, 512 MiB).
const FILE_LIMIT: usize = 512 << 20;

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
}
