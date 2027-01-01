//! The image plane's core, ported from engine/src/image.zig (stzlib 9f08c4dec): ONE image type (1, 3 or 4 channels of
//! u8, rows top-down), generation-keyed handles, the codecs (stb_image, libwebp, the engine's TIFF reader in, the engine's PNG
//! encoder, stb_image_write's JPEG and a 24-bit BMP out), EXIF orientation, drawing, channels, geometry, the Gaussian
//! blur, Otsu, thresholds, text luminance and grids. OpenCV's conventions, as the Zig takes them.
//!
//! Handles are (generation << 32) | (slot + 1), numbers, as the Zig's own tables make them: a freed handle is refused, not
//! reused silently. A refused call answers 0 (or the neutral answer its bridge names) and `last_error` says why.
//!
//! Where the Zig stops the host -- a size whose product passes 64 bits, a coordinate past i64 handed to @intFromFloat,
//! an error text past its 256-byte buffer -- this answers as the Zig's own path for the case meant: "out of memory" for
//! a size no allocation can hold, the drawing clipped to the image, the error text whole.

use crate::ffi;
use crate::imcore;
use crate::png;
use crate::tiff;
use crate::zmath;
use std::ffi::{CStr, c_int, c_void};
use std::sync::{Mutex, PoisonError};

/// A buffer of `n` copies of `v`, or None when the memory cannot be had (never an abort).
pub fn try_vec<T: Clone>(n: usize, v: T) -> Option<Vec<T>> {
    let mut x: Vec<T> = Vec::new();
    x.try_reserve_exact(n).ok()?;
    x.resize(n, v);
    Some(x)
}

pub struct Image {
    pub w: u32,
    pub h: u32,
    pub c: u8,
    pub px: Vec<u8>,
    /// the EXIF orientation (1..8) the file carried, 1 when none
    pub stored: u8,
    /// true when decode turned the pixels upright by `stored`
    pub applied: bool,
}

impl Image {
    pub fn wu(&self) -> usize {
        usize::try_from(self.w).unwrap_or(0)
    }
    pub fn hu(&self) -> usize {
        usize::try_from(self.h).unwrap_or(0)
    }
    pub fn cu(&self) -> usize {
        usize::from(self.c)
    }
    pub fn at(&self, x: usize, y: usize, ch: usize) -> u8 {
        self.px[(y * self.wu() + x) * self.cu() + ch]
    }
}

pub struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<f64>,
}

struct Slot<T> {
    v: Option<T>,
    generation: u32,
}

/// A table of generation-keyed handles, as image.zig's Table.
pub struct Table<T> {
    items: Vec<Slot<T>>,
}

impl<T> Table<T> {
    const fn new() -> Self {
        Self { items: Vec::new() }
    }

    fn put(&mut self, v: T) -> i64 {
        if let Some(i) = self.items.iter().position(|s| s.v.is_none()) {
            let s = &mut self.items[i];
            s.v = Some(v);
            return (i64::from(s.generation) << 32) | i64::try_from(i + 1).unwrap_or(0);
        }
        if self.items.try_reserve(1).is_err() {
            return 0;
        }
        self.items.push(Slot { v: Some(v), generation: 1 });
        (1i64 << 32) | i64::try_from(self.items.len()).unwrap_or(0)
    }

    fn index(&self, id: i64) -> Option<usize> {
        let idx = id & 0xffff_ffff;
        if idx <= 0 || idx > i64::try_from(self.items.len()).unwrap_or(i64::MAX) {
            return None;
        }
        let i = usize::try_from(idx - 1).ok()?;
        let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
        let s = &self.items[i];
        if s.v.is_none() || s.generation != generation {
            return None;
        }
        Some(i)
    }

    pub fn get(&self, id: i64) -> Option<&T> {
        let i = self.index(id)?;
        self.items[i].v.as_ref()
    }

    pub fn get_mut(&mut self, id: i64) -> Option<&mut T> {
        let i = self.index(id)?;
        self.items[i].v.as_mut()
    }

    fn release(&mut self, id: i64) -> Option<T> {
        let i = self.index(id)?;
        let s = &mut self.items[i];
        let v = s.v.take();
        s.generation = s.generation.wrapping_add(1);
        if s.generation == 0 {
            s.generation = 1;
        }
        v
    }

    fn live(&self) -> usize {
        self.items.iter().filter(|s| s.v.is_some()).count()
    }
}

/// The plane's process-wide state: the image.zig `var`s, and image_ops.zig's last tolerance.
pub struct State {
    pub images: Table<Image>,
    pub grids: Table<Grid>,
    err: Vec<u8>,
    pub last_tolerance: i32,
}

static STATE: Mutex<State> =
    Mutex::new(State { images: Table::new(), grids: Table::new(), err: Vec::new(), last_tolerance: 0 });

/// Runs `f` on the plane's state (taken back when a panic poisoned its lock).
pub fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    f(&mut g)
}

/// A new image's size, channels and pixels, or the refusal's text.
pub type Made = Result<(u32, u32, u8, Vec<u8>), String>;

pub const NO_IMAGE: &str = "image: no such image";
pub const OUT_OF_MEMORY: &str = "image: out of memory";

/// A fresh buffer of w*h*c bytes; None when the size passes the machine (the Zig stops the host when it passes 64 bits).
pub fn new_blank(w: u32, h: u32, c: u8) -> Option<Vec<u8>> {
    let n = usize::try_from(w).ok()?.checked_mul(usize::try_from(h).ok()?)?.checked_mul(usize::from(c))?;
    try_vec(n, 0u8)
}

/// Formats an f64 as Zig's {d} does: the shortest digits that read back, in decimal notation; inf and nan by name,
/// each with its sign -- a NaN whose sign bit is set is "-nan" (the NaN Haro makes from inf - inf is one).
pub fn zig_d(v: f64) -> String {
    if v.is_nan() {
        return String::from(if v.is_sign_negative() { "-nan" } else { "nan" });
    }
    format!("{v}")
}

impl State {
    pub fn fail(&mut self, msg: impl Into<Vec<u8>>) -> i64 {
        self.err = msg.into();
        0
    }

    pub fn adopt(&mut self, w: u32, h: u32, c: u8, px: Vec<u8>) -> i64 {
        let id = self.images.put(Image { w, h, c, px, stored: 1, applied: false });
        if id == 0 {
            return self.fail("image: out of handles");
        }
        id
    }

    /// The new image of a Made, or its refusal.
    pub fn made(&mut self, r: Made) -> i64 {
        match r {
            Ok((w, h, c, px)) => self.adopt(w, h, c, px),
            Err(m) => self.fail(m),
        }
    }

    pub fn free_image(&mut self, id: i64) -> i64 {
        if self.images.release(id).is_some() { 1 } else { 0 }
    }

    pub fn adopt_grid(&mut self, rows: usize, cols: usize, data: Vec<f64>) -> i64 {
        let id = self.grids.put(Grid { rows, cols, data });
        if id == 0 {
            return self.fail("image: out of grid handles");
        }
        id
    }

    /// The image `id` names, made into another by `f`: "no such image" first, as every Zig verb checks it first.
    pub fn op(&mut self, id: i64, f: impl FnOnce(&Image) -> Made) -> i64 {
        let r = match self.images.get(id) {
            Some(im) => f(im),
            None => Err(String::from(NO_IMAGE)),
        };
        self.made(r)
    }

    /// The grid of a verb that answers one, or its refusal.
    pub fn grid_op(&mut self, id: i64, f: impl FnOnce(&Image) -> Result<(usize, usize, Vec<f64>), String>) -> i64 {
        let r = match self.images.get(id) {
            Some(im) => f(im),
            None => Err(String::from(NO_IMAGE)),
        };
        match r {
            Ok((rows, cols, data)) => self.adopt_grid(rows, cols, data),
            Err(m) => self.fail(m),
        }
    }

    pub fn resize_image(&mut self, id: i64, w: u32, h: u32, mode: u32) -> i64 {
        self.op(id, |im| resize_px(im, w, h, mode))
    }
}

// ------------------------------------------------------------------ lifetime

pub fn last_error() -> Vec<u8> {
    with(|s| s.err.clone())
}

fn channels_arg(c: u32) -> u8 {
    if c > 255 { 0 } else { u8::try_from(c).unwrap_or(0) }
}

fn byte_arg(v: u32) -> u8 {
    u8::try_from(v.min(255)).unwrap_or(u8::MAX)
}

fn channels_ok(c: u8) -> Result<(), String> {
    if c != 1 && c != 3 && c != 4 {
        return Err(format!("image: {c} channels -- an image has 1, 3 or 4"));
    }
    Ok(())
}

/// (w, h, c 1/3/4, fill) -> a new image
pub fn new(w: u32, h: u32, c: u32, fill: u32) -> i64 {
    let c = channels_arg(c);
    let fill = byte_arg(fill);
    with(|s| {
        let r: Made = (|| {
            if w == 0 || h == 0 {
                return Err(format!("image: a size of {w} x {h} has no pixel"));
            }
            channels_ok(c)?;
            let mut px = new_blank(w, h, c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            px.fill(fill);
            Ok((w, h, c, px))
        })();
        s.made(r)
    })
}

/// (w, h, c, bytes) -> an image holding a copy of the bytes
pub fn from_raw(w: u32, h: u32, c: u32, bytes: &[u8]) -> i64 {
    let c = channels_arg(c);
    with(|s| {
        let r: Made = (|| {
            channels_ok(c)?;
            let need = u128::from(w) * u128::from(h) * u128::from(c);
            let len = bytes.len();
            let fits = u128::try_from(len).map(|l| l == need).unwrap_or(false);
            if w == 0 || h == 0 || !fits {
                return Err(format!("image: {len} bytes given, {w} x {h} x {c} needs {need}"));
            }
            let mut px: Vec<u8> = Vec::new();
            px.try_reserve_exact(len).map_err(|_| String::from(OUT_OF_MEMORY))?;
            px.extend_from_slice(bytes);
            Ok((w, h, c, px))
        })();
        s.made(r)
    })
}

pub fn free(id: i64) -> i64 {
    with(|s| s.free_image(id))
}

/// Moves the pixels of `src` into the handle `dst` and retires `src`.
pub fn take(dst: i64, src: i64) -> i64 {
    with(|s| {
        if dst == src {
            return s.fail("image: an image cannot take itself");
        }
        if s.images.get(dst).is_none() {
            return s.fail("image: no such image (the target)");
        }
        let Some(v) = s.images.release(src) else {
            return s.fail("image: no such image (the source)");
        };
        if let Some(d) = s.images.get_mut(dst) {
            *d = v;
        }
        1
    })
}

pub fn live() -> usize {
    with(|s| s.images.live())
}

// ------------------------------------------------------------------ EXIF orientation

fn tiff_orientation(t: &[u8]) -> u8 {
    if t.len() < 8 {
        return 1;
    }
    let le = t[0] == b'I' && t[1] == b'I';
    if !le && !(t[0] == b'M' && t[1] == b'M') {
        return 1;
    }
    if tiff::rd16(t, 2, le) != 42 {
        return 1;
    }
    let Ok(ifd) = usize::try_from(tiff::rd32(t, 4, le)) else { return 1 };
    if ifd + 2 > t.len() {
        return 1;
    }
    let n = usize::from(tiff::rd16(t, ifd, le));
    for k in 0..n {
        let e = ifd + 2 + 12 * k;
        if e + 12 > t.len() {
            return 1;
        }
        if tiff::rd16(t, e, le) == 0x0112 {
            let v = tiff::rd16(t, e + 8, le);
            return if (1..=8).contains(&v) { u8::try_from(v).unwrap_or(1) } else { 1 };
        }
    }
    1
}

fn jpeg_orientation(b: &[u8]) -> u8 {
    let mut i: usize = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return 1;
        }
        let m = b[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        if m == 0xD9 || m == 0xDA {
            return 1;
        }
        if m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        if len < 2 || i + 2 + len > b.len() {
            return 1;
        }
        if m == 0xE1 && len >= 8 && &b[i + 4..i + 10] == b"Exif\x00\x00" {
            return tiff_orientation(&b[i + 10..i + 2 + len]);
        }
        i += 2 + len;
    }
    1
}

fn png_orientation(b: &[u8]) -> u8 {
    let mut i: usize = 8;
    while i + 12 <= b.len() {
        let Ok(len) = usize::try_from(u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])) else { return 1 };
        if i + 12 + len > b.len() {
            return 1;
        }
        let typ = &b[i + 4..i + 8];
        if typ == b"eXIf" {
            return tiff_orientation(&b[i + 8..i + 8 + len]);
        }
        if typ == b"IEND" {
            return 1;
        }
        i += 12 + len;
    }
    1
}

fn is_webp(b: &[u8]) -> bool {
    b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP"
}

fn webp_orientation(b: &[u8]) -> u8 {
    let mut i: usize = 12;
    while i + 8 <= b.len() {
        let Ok(sz) = usize::try_from(u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]])) else { return 1 };
        let end = i + 8 + sz;
        if end > b.len() {
            return 1;
        }
        if &b[i..i + 4] == b"EXIF" {
            let mut d = &b[i + 8..end];
            if d.len() >= 6 && &d[0..6] == b"Exif\x00\x00" {
                d = &d[6..];
            }
            return tiff_orientation(d);
        }
        i = end + (sz & 1);
    }
    1
}

/// The EXIF orientation (1..8) a file's bytes carry; 1 when none.
pub fn exif_orientation(b: &[u8]) -> u8 {
    if is_webp(b) {
        return webp_orientation(b);
    }
    if b.len() >= 4 && b[0] == 0xFF && b[1] == 0xD8 {
        return jpeg_orientation(b);
    }
    if b.len() >= 8 && &b[0..8] == b"\x89PNG\r\n\x1a\n" {
        return png_orientation(b);
    }
    if b.len() >= 8 && ((b[0] == b'I' && b[1] == b'I' && b[2] == 42 && b[3] == 0) || (b[0] == b'M' && b[1] == b'M' && b[2] == 0 && b[3] == 42)) {
        return tiff_orientation(b);
    }
    1
}

/// The pixels turned upright by an EXIF orientation, in place; false when memory runs out.
fn orient_in_place(im: &mut Image, o: u8) -> bool {
    if !(2..=8).contains(&o) {
        return true;
    }
    let w = im.wu();
    let h = im.hu();
    let c = im.cu();
    let swap = o >= 5;
    let dw = if swap { h } else { w };
    let dh = if swap { w } else { h };
    let Some(mut out) = try_vec(dw * dh * c, 0u8) else { return false };
    for y in 0..dh {
        for x in 0..dw {
            let (sx, sy) = match o {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let d = (y * dw + x) * c;
            let s = (sy * w + sx) * c;
            out[d..d + c].copy_from_slice(&im.px[s..s + c]);
        }
    }
    im.px = out;
    im.w = u32::try_from(dw).unwrap_or(0);
    im.h = u32::try_from(dh).unwrap_or(0);
    true
}

// ------------------------------------------------------------------ codecs in

fn stb_reason() -> String {
    // SAFETY: stbi_failure_reason answers a pointer to a static C string, or null when nothing failed yet.
    let p = unsafe { ffi::stbi_failure_reason() };
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a non-null answer is a NUL-terminated static string of stb_image's.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// The most dots a picture may declare: the largest a telephone takes. Past it the file is refused from its header; its
/// pixels alone would ask 800 MB and stb_image several times that (RADAR-READBOUND-01).
pub(crate) const MOST_DOTS: u64 = 200_000_000;

fn few_enough(w: u64, h: u64) -> Result<u64, String> {
    match w.checked_mul(h) {
        Some(n) if n <= MOST_DOTS => Ok(n),
        // stb_image's own words, which the frozen guard asks for
        _ => Err(String::from("image: decode failed (too large)")),
    }
}

/// While it lives, the memory stb_image may still ask on this thread; stb_budget.c counts it. A picture's data may open
/// into more than its header declares, so the header alone bounds nothing.
struct Budget;

impl Budget {
    fn of(bytes: u64) -> Budget {
        // SAFETY: a store in a variable of this thread
        unsafe { ffi::stz_stb_allow(usize::try_from(bytes).unwrap_or(usize::MAX)) };
        Budget
    }
}

impl Drop for Budget {
    fn drop(&mut self) {
        // SAFETY: as above; the largest number is no limit
        unsafe { ffi::stz_stb_allow(usize::MAX) };
    }
}

fn decode_webp(bytes: &[u8]) -> Made {
    let mut feat = ffi::WebPBitstreamFeatures { width: 0, height: 0, has_alpha: 0, has_animation: 0, format: 0, pad: [0; 5] };
    // SAFETY: the pointer and length are the slice's; `feat` is a valid WebPBitstreamFeatures the call fills; the
    // version is decode.h's, as its inline WebPGetFeatures passes it.
    let st = unsafe { ffi::WebPGetFeaturesInternal(bytes.as_ptr(), bytes.len(), &raw mut feat, ffi::WEBP_DECODER_ABI_VERSION) };
    if st != ffi::VP8_STATUS_OK {
        return Err(format!("image: webp: not readable (libwebp status {st})"));
    }
    if feat.has_animation != 0 {
        return Err(String::from(
            "image: webp: an animated WebP is not read (its frames need the demux library); convert one frame",
        ));
    }
    few_enough(u64::try_from(feat.width).unwrap_or(0), u64::try_from(feat.height).unwrap_or(0))?;
    let mut w: c_int = 0;
    let mut h: c_int = 0;
    let alpha = feat.has_alpha != 0;
    // SAFETY: the slice's pointer and length; w and h are written by the decoder; the answer is freed below.
    let p = unsafe {
        if alpha {
            ffi::WebPDecodeRGBA(bytes.as_ptr(), bytes.len(), &raw mut w, &raw mut h)
        } else {
            ffi::WebPDecodeRGB(bytes.as_ptr(), bytes.len(), &raw mut w, &raw mut h)
        }
    };
    if p.is_null() {
        return Err(String::from("image: webp: decode failed"));
    }
    let ch: u8 = if alpha { 4 } else { 3 };
    let dims = (u32::try_from(w), u32::try_from(h));
    let copy = match dims {
        (Ok(wu), Ok(hu)) => {
            let n = usize::try_from(wu).unwrap_or(0) * usize::try_from(hu).unwrap_or(0) * usize::from(ch);
            let mut px: Vec<u8> = Vec::new();
            if px.try_reserve_exact(n).is_ok() {
                // SAFETY: libwebp answers w*h*ch bytes at p for the RGB(A) decode, valid until WebPFree.
                px.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
                Ok((wu, hu, ch, px))
            } else {
                Err(String::from(OUT_OF_MEMORY))
            }
        }
        _ => Err(String::from("image: webp: decode failed")),
    };
    // SAFETY: p came from WebPDecodeRGB(A) and is freed once.
    unsafe { ffi::WebPFree(p.cast::<c_void>()) };
    copy
}

#[cfg(test)]
pub(crate) fn decode_for_tests(bytes: &[u8]) -> Result<(u32, u32, u8, Vec<u8>), String> {
    decode_raw(bytes)
}

/// PNG/JPEG/BMP/GIF/TGA/PSD/TIFF/WebP bytes -> pixels with the file's own channels (gray + alpha widens to RGBA).
fn decode_raw(bytes: &[u8]) -> Made {
    if bytes.is_empty() {
        return Err(String::from("image: nothing to decode"));
    }
    if tiff::is_tiff(bytes) {
        let d = tiff::decode(bytes).map_err(|e| format!("image: {e}"))?;
        return Ok((d.w, d.h, d.c, d.px));
    }
    if is_webp(bytes) {
        return decode_webp(bytes);
    }
    let Ok(len) = c_int::try_from(bytes.len()) else {
        return Err(String::from("image: not a format stb_image reads (too large)"));
    };
    let mut w: c_int = 0;
    let mut h: c_int = 0;
    let mut comp: c_int = 0;
    // SAFETY: the slice's pointer and its length (checked to fit an int); w, h and comp are written by stb.
    let info = unsafe { ffi::stbi_info_from_memory(bytes.as_ptr(), len, &raw mut w, &raw mut h, &raw mut comp) };
    if info == 0 {
        return Err(format!("image: not a format stb_image reads ({})", stb_reason()));
    }
    let want: c_int = if comp == 2 { 4 } else { comp };
    let dots = few_enough(u64::try_from(w).unwrap_or(0), u64::try_from(h).unwrap_or(0))?;
    // what a decoder asks at most, all its steps together: a 16-bit interlaced PNG asks nine times its pixels' bytes
    let _budget = Budget::of((64 << 20) + dots * 4 * 12 + 2 * u64::try_from(len).unwrap_or(0));
    // SAFETY: as above; stb answers w*h*want bytes or null, and the answer is freed below.
    let p = unsafe { ffi::stbi_load_from_memory(bytes.as_ptr(), len, &raw mut w, &raw mut h, &raw mut comp, want) };
    if p.is_null() {
        return Err(format!("image: decode failed ({})", stb_reason()));
    }
    let r = match (u32::try_from(w), u32::try_from(h), u8::try_from(want)) {
        (Ok(wu), Ok(hu), Ok(c)) => {
            let n = usize::try_from(wu).unwrap_or(0) * usize::try_from(hu).unwrap_or(0) * usize::from(c);
            let mut px: Vec<u8> = Vec::new();
            if px.try_reserve_exact(n).is_ok() {
                // SAFETY: stb answered w*h*want bytes at p, valid until stbi_image_free.
                px.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
                Ok((wu, hu, c, px))
            } else {
                Err(String::from(OUT_OF_MEMORY))
            }
        }
        _ => Err(String::from("image: decode failed")),
    };
    // SAFETY: p came from stbi_load_from_memory and is freed once.
    unsafe { ffi::stbi_image_free(p.cast::<c_void>()) };
    r
}

fn decode_keep_in(s: &mut State, bytes: &[u8]) -> i64 {
    let r = decode_raw(bytes);
    let id = s.made(r);
    if id == 0 {
        return 0;
    }
    if let Some(im) = s.images.get_mut(id) {
        im.stored = exif_orientation(bytes);
    }
    id
}

fn decode_in(s: &mut State, bytes: &[u8]) -> i64 {
    let id = decode_keep_in(s, bytes);
    if id == 0 {
        return 0;
    }
    let Some(im) = s.images.get_mut(id) else { return id };
    if im.stored > 1 {
        let o = im.stored;
        if !orient_in_place(im, o) {
            s.free_image(id);
            return s.fail(OUT_OF_MEMORY);
        }
        im.applied = true;
    }
    id
}

pub fn decode(bytes: &[u8]) -> i64 {
    with(|s| decode_in(s, bytes))
}

pub fn decode_keep(bytes: &[u8]) -> i64 {
    with(|s| decode_keep_in(s, bytes))
}

/// A path's bytes as a path of this system; None when they are not UTF-8.
fn path_of(path: &[u8]) -> Option<&std::path::Path> {
    std::str::from_utf8(path).ok().map(std::path::Path::new)
}

/// The file's bytes, as Zig's readFileAlloc with a limit of 1 GiB reads them.
fn read_file(path: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let p = path_of(path)?;
    let f = std::fs::File::open(p).ok()?;
    let mut out = Vec::new();
    f.take((1u64 << 30) + 1).read_to_end(&mut out).ok()?;
    if out.len() > (1usize << 30) {
        return None;
    }
    Some(out)
}

fn cannot(what: &str, path: &[u8]) -> Vec<u8> {
    let mut m = format!("image: cannot {what} '").into_bytes();
    m.extend_from_slice(path);
    m.push(b'\'');
    m
}

pub fn load(path: &[u8]) -> i64 {
    with(|s| match read_file(path) {
        Some(b) => decode_in(s, &b),
        None => s.fail(cannot("read", path)),
    })
}

pub fn load_keep(path: &[u8]) -> i64 {
    with(|s| match read_file(path) {
        Some(b) => decode_keep_in(s, &b),
        None => s.fail(cannot("read", path)),
    })
}

pub fn orientation(id: i64) -> i64 {
    with(|s| s.images.get(id).map_or(0, |im| i64::from(im.stored)))
}

pub fn orientation_applied(id: i64) -> i64 {
    with(|s| s.images.get(id).map_or(0, |im| i64::from(im.applied)))
}

// ------------------------------------------------------------------ codecs out

fn to_rgba(im: &Image) -> Option<Vec<u8>> {
    let n = im.wu().checked_mul(im.hu())?;
    let mut out = try_vec(n.checked_mul(4)?, 0u8)?;
    for i in 0..n {
        match im.c {
            1 => {
                let g = im.px[i];
                out[i * 4..i * 4 + 4].copy_from_slice(&[g, g, g, 255]);
            }
            3 => {
                out[i * 4..i * 4 + 3].copy_from_slice(&im.px[i * 3..i * 3 + 3]);
                out[i * 4 + 3] = 255;
            }
            _ => out[i * 4..i * 4 + 4].copy_from_slice(&im.px[i * 4..i * 4 + 4]),
        }
    }
    Some(out)
}

pub fn encode_png(im: &Image) -> Option<Vec<u8>> {
    let rgba = to_rgba(im)?;
    png::encode(im.w, im.h, &rgba, 6)
}

/// Where stb_image_write's JPEG bytes go.
struct Sink {
    buf: Vec<u8>,
    failed: bool,
}

unsafe extern "C" fn jpg_sink(ctx: *mut c_void, data: *mut c_void, size: c_int) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: ctx is the Sink encode_jpeg lends stbi_write_jpg_to_func for the length of that call.
    let sink = unsafe { &mut *ctx.cast::<Sink>() };
    let n = usize::try_from(size).unwrap_or(0);
    if data.is_null() || n == 0 {
        return;
    }
    if sink.buf.try_reserve(n).is_err() {
        sink.failed = true;
        return;
    }
    // SAFETY: stb hands `size` bytes at `data`, valid for this callback.
    sink.buf.extend_from_slice(unsafe { std::slice::from_raw_parts(data.cast::<u8>(), n) });
}

/// JPEG bytes through stb_image_write (baseline, 4:2:0 at quality 90 and below), quality clamped to 1..100.
pub fn encode_jpeg(im: &Image, quality: i64) -> Option<Vec<u8>> {
    let q = c_int::try_from(quality.clamp(1, 100)).ok()?;
    let w = c_int::try_from(im.w).ok()?;
    let h = c_int::try_from(im.h).ok()?;
    let mut sink = Sink { buf: Vec::new(), failed: false };
    // SAFETY: the callback is jpg_sink, its context the Sink above, alive for the call; the pixels are w*h*c bytes.
    let ok = unsafe {
        ffi::stbi_write_jpg_to_func(
            jpg_sink,
            (&raw mut sink).cast::<c_void>(),
            w,
            h,
            c_int::from(im.c),
            im.px.as_ptr().cast::<c_void>(),
            q,
        )
    };
    if ok == 0 || sink.buf.is_empty() || sink.failed {
        return None;
    }
    Some(sink.buf)
}

pub fn to_png(id: i64) -> Vec<u8> {
    with(|s| s.images.get(id).and_then(encode_png).unwrap_or_default())
}

pub fn to_jpeg(id: i64, quality: i64) -> Vec<u8> {
    with(|s| s.images.get(id).and_then(|im| encode_jpeg(im, quality)).unwrap_or_default())
}

fn write_out(s: &mut State, bytes: Option<Vec<u8>>, path: &[u8], none: &str) -> i64 {
    let Some(b) = bytes else { return s.fail(none) };
    match path_of(path).map(|p| std::fs::write(p, &b)) {
        Some(Ok(())) => 1,
        _ => s.fail(cannot("write", path)),
    }
}

pub fn save_png(id: i64, path: &[u8]) -> i64 {
    with(|s| {
        let b = s.images.get(id).and_then(encode_png);
        write_out(s, b, path, "image: no such image, or it could not be encoded")
    })
}

pub fn save_jpeg(id: i64, path: &[u8], quality: i64) -> i64 {
    with(|s| {
        let b = s.images.get(id).and_then(|im| encode_jpeg(im, quality));
        write_out(s, b, path, "image: no such image, or it could not be encoded")
    })
}

/// 24-bit BMP (alpha dropped).
pub fn save_bmp(id: i64, path: &[u8]) -> i64 {
    with(|s| {
        let Some(im) = s.images.get(id) else { return s.fail(NO_IMAGE) };
        let b = imcore::bmp24(im.wu(), im.hu(), im.cu(), &im.px);
        write_out(s, b, path, OUT_OF_MEMORY)
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(out: &mut Vec<u8>, raw: &[u8]) {
    for ch in raw.chunks(3) {
        let b0 = ch[0];
        let b1 = if ch.len() > 1 { ch[1] } else { 0 };
        let b2 = if ch.len() > 2 { ch[2] } else { 0 };
        out.push(B64[usize::from(b0 >> 2)]);
        out.push(B64[usize::from(((b0 & 3) << 4) | (b1 >> 4))]);
        out.push(if ch.len() > 1 { B64[usize::from(((b1 & 15) << 2) | (b2 >> 6))] } else { b'=' });
        out.push(if ch.len() > 2 { B64[usize::from(b2 & 63)] } else { b'=' });
    }
}

/// (image, quality 1..100, or 0 and below for PNG) -> "data:image/jpeg;base64,..." or "data:image/png;base64,...";
/// "" on failure.
pub fn to_data_uri(id: i64, quality: i64) -> Vec<u8> {
    with(|s| {
        let Some(im) = s.images.get(id) else { return Vec::new() };
        let raw = if quality > 0 { encode_jpeg(im, quality) } else { encode_png(im) };
        let Some(raw) = raw else { return Vec::new() };
        let head: &[u8] = if quality > 0 { b"data:image/jpeg;base64," } else { b"data:image/png;base64," };
        let mut out: Vec<u8> = Vec::new();
        if out.try_reserve_exact(head.len() + raw.len().div_ceil(3) * 4).is_err() {
            return Vec::new();
        }
        out.extend_from_slice(head);
        base64(&mut out, &raw);
        out
    })
}

// ------------------------------------------------------------------ the image's own facts

pub fn width(id: i64) -> u32 {
    with(|s| s.images.get(id).map_or(0, |im| im.w))
}

pub fn height(id: i64) -> u32 {
    with(|s| s.images.get(id).map_or(0, |im| im.h))
}

pub fn channels(id: i64) -> u32 {
    with(|s| s.images.get(id).map_or(0, |im| u32::from(im.c)))
}

/// (image, x, y, channel) 1-based -> 0..255; -1 when out of range or no image
pub fn at(id: i64, x: u32, y: u32, k: u32) -> i64 {
    with(|s| {
        let Some(im) = s.images.get(id) else { return -1 };
        if x < 1 || y < 1 || k < 1 || x > im.w || y > im.h || k > u32::from(im.c) {
            return -1;
        }
        let (xu, yu, ku) = (usize::try_from(x - 1).unwrap_or(0), usize::try_from(y - 1).unwrap_or(0), usize::try_from(k - 1).unwrap_or(0));
        i64::from(im.at(xu, yu, ku))
    })
}

pub fn raw(id: i64) -> Vec<u8> {
    with(|s| s.images.get(id).map(|im| im.px.clone()).unwrap_or_default())
}

// ------------------------------------------------------------------ drawing (IM3)

fn paint(im: &mut Image, x: i64, y: i64, rgb: [u8; 3]) {
    if x < 0 || y < 0 || x >= i64::from(im.w) || y >= i64::from(im.h) {
        return;
    }
    let (Ok(xu), Ok(yu)) = (usize::try_from(x), usize::try_from(y)) else { return };
    let o = (yu * im.wu() + xu) * im.cu();
    if im.c == 1 {
        im.px[o] = imcore::gray(rgb[0], rgb[1], rgb[2]);
        return;
    }
    im.px[o] = rgb[0];
    im.px[o + 1] = rgb[1];
    im.px[o + 2] = rgb[2];
    if im.c == 4 {
        im.px[o + 3] = 255;
    }
}

/// i128 to i64 for a value already clamped into the image (every caller clamps).
fn i64_of(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(0)
}

/// Paints the columns lo..=hi of row `row` and keeps inside the image; nothing when the row is outside it.
fn hline(im: &mut Image, row: i128, lo: i128, hi: i128, rgb: [u8; 3]) {
    if row < 0 || row >= i128::from(im.h) {
        return;
    }
    let a = lo.max(0);
    let b = hi.min(i128::from(im.w) - 1);
    let mut x = a;
    while x <= b {
        paint(im, i64_of(x), i64_of(row), rgb);
        x += 1;
    }
}

fn vline(im: &mut Image, col: i128, lo: i128, hi: i128, rgb: [u8; 3]) {
    if col < 0 || col >= i128::from(im.w) {
        return;
    }
    let a = lo.max(0);
    let b = hi.min(i128::from(im.h) - 1);
    let mut y = a;
    while y <= b {
        paint(im, i64_of(col), i64_of(y), rgb);
        y += 1;
    }
}

/// Draws a rectangle's outline IN PLACE: (x, y) its top-left, `t` pixels thick, inward; parts outside are clipped.
/// The Zig paints every ring of the thickness and every pixel of each line, inside the image or not; this paints the
/// same pixels, visiting only the rings and the stretches of line that reach the image (so a box of a billion pixels
/// costs no more than the image, and no sum passes i64, where the Zig stops the host).
#[allow(clippy::too_many_arguments)]
pub fn draw_box(id: i64, x: i64, y: i64, w: i64, h: i64, r: u32, g: u32, b: u32, t: i64) -> i64 {
    let rgb = [byte_arg(r), byte_arg(g), byte_arg(b)];
    with(|s| {
        let Some(im) = s.images.get_mut(id) else { return s.fail(NO_IMAGE) };
        if w <= 0 || h <= 0 {
            return 1;
        }
        let (x, y, w, h, t) = (i128::from(x), i128::from(y), i128::from(w), i128::from(h), i128::from(t));
        let th = t.min((w.min(h) + 1) / 2).max(1);
        let (iw, ih) = (i128::from(im.w), i128::from(im.h));
        // the rings k whose rows or columns reach the image: four ranges of k, each as long as the image at most
        let ranges = [(-y, ih - 1 - y), (y + h - ih, y + h - 1), (-x, iw - 1 - x), (x + w - iw, x + w - 1)];
        for (lo, hi) in ranges {
            let a = lo.max(0);
            let b = hi.min(th - 1);
            let mut k = a;
            while k <= b {
                hline(im, y + k, x, x + w - 1, rgb);
                hline(im, y + h - 1 - k, x, x + w - 1, rgb);
                vline(im, x + k, y, y + h - 1, rgb);
                vline(im, x + w - 1 - k, y, y + h - 1, rgb);
                k += 1;
            }
        }
        1
    })
}

/// Draws a filled disc IN PLACE, centre (x, y), radius r: the Zig's test on every pixel of the disc's box, the box
/// clipped to the image first.
pub fn dot(id: i64, x: f64, y: f64, r: f64, cr: u32, cg: u32, cb: u32) -> i64 {
    let rgb = [byte_arg(cr), byte_arg(cg), byte_arg(cb)];
    with(|s| {
        let Some(im) = s.images.get_mut(id) else { return s.fail(NO_IMAGE) };
        let (wf, hf) = (f64::from(im.w) - 1.0, f64::from(im.h) - 1.0);
        let x0 = (x - r).floor().max(0.0);
        let x1 = (x + r).ceil().min(wf);
        let y0 = (y - r).floor().max(0.0);
        let y1 = (y + r).ceil().min(hf);
        if !(x0 <= x1 && y0 <= y1) {
            return 1;
        }
        let (xa, xb, ya, yb) = (exact(x0), exact(x1), exact(y0), exact(y1));
        let mut yy = ya;
        while yy <= yb {
            let mut xx = xa;
            while xx <= xb {
                let dx = imcore::f64_of_i(xx) - x;
                let dy = imcore::f64_of_i(yy) - y;
                if dx * dx + dy * dy <= r * r {
                    paint(im, xx, yy, rgb);
                }
                xx += 1;
            }
            yy += 1;
        }
        1
    })
}

/// A whole f64 inside i64 as i64 (the callers clamp into the image first).
fn exact(v: f64) -> i64 {
    stz_seam::exact_i64(v).unwrap_or(0)
}

// ------------------------------------------------------------------ channels

pub fn gray601(r: u8, g: u8, b: u8) -> u8 {
    imcore::gray(r, g, b)
}

pub fn gray_of(im: &Image, i: usize) -> u8 {
    let c = im.cu();
    let s = &im.px[i * c..];
    if c == 1 { s[0] } else { gray601(s[0], s[1], s[2]) }
}

/// A copy with `c` channels: 1 (gray), 3 (RGB) or 4 (RGBA, alpha 255 when the source has none).
pub fn convert(id: i64, c: u32) -> i64 {
    let c = channels_arg(c);
    with(|s| {
        s.op(id, |im| {
            channels_ok(c)?;
            let n = im.wu() * im.hu();
            let mut out = new_blank(im.w, im.h, c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let ic = im.cu();
            let cu = usize::from(c);
            for i in 0..n {
                let sp = &im.px[i * ic..];
                let r = sp[0];
                let (mut g, mut b, mut a) = (sp[0], sp[0], 255u8);
                if ic >= 3 {
                    g = sp[1];
                    b = sp[2];
                }
                if ic == 4 {
                    a = sp[3];
                }
                let d = &mut out[i * cu..];
                match c {
                    1 => d[0] = if ic == 1 { r } else { gray601(r, g, b) },
                    3 => {
                        d[0] = r;
                        d[1] = g;
                        d[2] = b;
                    }
                    _ => {
                        d[0] = r;
                        d[1] = g;
                        d[2] = b;
                        d[3] = a;
                    }
                }
            }
            Ok((im.w, im.h, c, out))
        })
    })
}

/// A copy with the colour channels inverted; alpha is kept.
pub fn invert(id: i64) -> i64 {
    with(|s| {
        s.op(id, |im| {
            let mut out: Vec<u8> = Vec::new();
            out.try_reserve_exact(im.px.len()).map_err(|_| String::from(OUT_OF_MEMORY))?;
            out.extend_from_slice(&im.px);
            let n = im.wu() * im.hu();
            let c = im.cu();
            let colour = if c == 4 { 3 } else { c };
            for i in 0..n {
                for k in 0..colour {
                    out[i * c + k] = 255 - out[i * c + k];
                }
            }
            Ok((im.w, im.h, im.c, out))
        })
    })
}

/// An RGBA copy whose alpha is a mask's gray; the mask must have the image's size.
pub fn with_mask(id: i64, mask_id: i64) -> i64 {
    with(|s| {
        let r: Made = (|| {
            let im = s.images.get(id).ok_or_else(|| String::from(NO_IMAGE))?;
            let mk = s.images.get(mask_id).ok_or_else(|| String::from("image: no such mask"))?;
            if mk.w != im.w || mk.h != im.h {
                return Err(format!("image: the mask is {}x{}, the image {}x{}", mk.w, mk.h, im.w, im.h));
            }
            let n = im.wu() * im.hu();
            let mut out = try_vec(n * 4, 0u8).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let c = im.cu();
            for i in 0..n {
                let s0 = &im.px[i * c..];
                out[i * 4] = s0[0];
                out[i * 4 + 1] = if c >= 3 { s0[1] } else { s0[0] };
                out[i * 4 + 2] = if c >= 3 { s0[2] } else { s0[0] };
                out[i * 4 + 3] = gray_of(mk, i);
            }
            Ok((im.w, im.h, 4, out))
        })();
        s.made(r)
    })
}

/// (mask, x, y, level) 1-based -> the 8-connected part of the mask's pixels at `level` or above holding (x, y);
/// 0 for x or y below 1 (as the Zig bridge answers, its error text left as it was)
pub fn component_at(id: i64, x: u32, y: u32, level: u32) -> i64 {
    if x < 1 || y < 1 {
        return 0;
    }
    let level = byte_arg(level);
    let (x, y) = (x - 1, y - 1);
    with(|s| {
        s.op(id, |im| {
            if x >= im.w || y >= im.h {
                return Err(format!("image: the point {x},{y} is outside the {}x{} image", im.w, im.h));
            }
            let w = im.wu();
            let h = im.hu();
            let n = w * h;
            let mut out = try_vec(n, 0u8).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let start = usize::try_from(y).unwrap_or(0) * w + usize::try_from(x).unwrap_or(0);
            if gray_of(im, start) >= level {
                let mut stack: Vec<usize> = Vec::new();
                out[start] = 255;
                stack.try_reserve(1).map_err(|_| String::from(OUT_OF_MEMORY))?;
                stack.push(start);
                while let Some(i) = stack.pop() {
                    let cx = i % w;
                    let cy = i / w;
                    for dy in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let nx = i64::try_from(cx).unwrap_or(0) + dx;
                            let ny = i64::try_from(cy).unwrap_or(0) + dy;
                            if nx < 0 || ny < 0 || nx >= i64::from(im.w) || ny >= i64::from(im.h) {
                                continue;
                            }
                            let j = usize::try_from(ny).unwrap_or(0) * w + usize::try_from(nx).unwrap_or(0);
                            if out[j] == 0 && gray_of(im, j) >= level {
                                out[j] = 255;
                                stack.try_reserve(1).map_err(|_| String::from(OUT_OF_MEMORY))?;
                                stack.push(j);
                            }
                        }
                    }
                }
            }
            Ok((im.w, im.h, 1, out))
        })
    })
}

// ------------------------------------------------------------------ geometry

/// (image, x, y, w, h) 1-based -> a copy of the rectangle; 0 for x or y below 1 (as the Zig bridge answers)
pub fn crop(id: i64, x: u32, y: u32, w: u32, h: u32) -> i64 {
    if x < 1 || y < 1 {
        return 0;
    }
    let (x, y) = (x - 1, y - 1);
    with(|s| {
        s.op(id, |im| {
            if w == 0 || h == 0 || u64::from(x) + u64::from(w) > u64::from(im.w) || u64::from(y) + u64::from(h) > u64::from(im.h) {
                return Err(format!("image: the rectangle {x},{y} {w}x{h} leaves the {}x{} image", im.w, im.h));
            }
            let mut out = new_blank(w, h, im.c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let c = im.cu();
            let (xu, yu, wu, hu) = (usize::try_from(x).unwrap_or(0), usize::try_from(y).unwrap_or(0), usize::try_from(w).unwrap_or(0), usize::try_from(h).unwrap_or(0));
            let rb = wu * c;
            for r in 0..hu {
                let src = ((yu + r) * im.wu() + xu) * c;
                out[r * rb..(r + 1) * rb].copy_from_slice(&im.px[src..src + rb]);
            }
            Ok((w, h, im.c, out))
        })
    })
}

/// A mirrored copy: left-right when `horizontal` is not 0, else top-bottom.
pub fn flip(id: i64, horizontal: f64) -> i64 {
    let horizontal = horizontal != 0.0;
    with(|s| {
        s.op(id, |im| {
            let mut out = new_blank(im.w, im.h, im.c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let (w, h, c) = (im.wu(), im.hu(), im.cu());
            for y in 0..h {
                for x in 0..w {
                    let sx = if horizontal { w - 1 - x } else { x };
                    let sy = if horizontal { y } else { h - 1 - y };
                    let d = (y * w + x) * c;
                    let sp = (sy * w + sx) * c;
                    out[d..d + c].copy_from_slice(&im.px[sp..sp + c]);
                }
            }
            Ok((im.w, im.h, im.c, out))
        })
    })
}

/// A copy turned clockwise by `quarters` quarter turns (any integer).
pub fn rotate(id: i64, quarters: i64) -> i64 {
    with(|s| {
        s.op(id, |im| {
            let q = u8::try_from(quarters.rem_euclid(4)).unwrap_or(0);
            let nw = if q % 2 == 1 { im.h } else { im.w };
            let nh = if q % 2 == 1 { im.w } else { im.h };
            let mut out = new_blank(nw, nh, im.c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let (nwu, nhu) = (usize::try_from(nw).unwrap_or(0), usize::try_from(nh).unwrap_or(0));
            imcore::quarter_turn(im.wu(), im.hu(), im.cu(), &im.px, q, nwu, nhu, &mut out);
            Ok((nw, nh, im.c, out))
        })
    })
}

/// floor(v + 0.5) clamped to 0..255 (NaN reads 255, as Zig's @min and @max let it).
pub fn round8(v: f64) -> u8 {
    imcore::u8_of(0.0f64.max(255.0f64.min((v + 0.5).floor())))
}

/// A resampled copy: mode 0 nearest (floor(dst * scale)), 2 area (the exact average; bilinear when growing), any other
/// bilinear (half-pixel centres, edges clamped).
pub fn resize(id: i64, w: u32, h: u32, mode: u32) -> i64 {
    with(|s| s.resize_image(id, w, h, mode))
}

fn resize_px(im: &Image, w: u32, h: u32, mode: u32) -> Made {
    if w == 0 || h == 0 {
        return Err(format!("image: a size of {w} x {h} has no pixel"));
    }
    let mut out = new_blank(w, h, im.c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
    let sx = f64::from(im.w) / f64::from(w);
    let sy = f64::from(im.h) / f64::from(h);
    // 0 nearest, 2 area, anything else bilinear; area growing is bilinear
    let m = if mode == 2 && (w > im.w || h > im.h) { 1 } else if mode == 0 || mode == 2 { mode } else { 1 };
    let (wu, hu, c) = (usize::try_from(w).unwrap_or(0), usize::try_from(h).unwrap_or(0), im.cu());
    if m == 1 {
        imcore::resize_bilinear(im.wu(), im.hu(), c, &im.px, wu, hu, &mut out).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
        return Ok((w, h, im.c, out));
    }
    for y in 0..hu {
        for x in 0..wu {
            let d = (y * wu + x) * c;
            if m == 0 {
                let px = (im.wu() - 1).min(imcore::usize_of((imcore::f64_of(x) * sx).floor()));
                let py = (im.hu() - 1).min(imcore::usize_of((imcore::f64_of(y) * sy).floor()));
                let sp = (py * im.wu() + px) * c;
                out[d..d + c].copy_from_slice(&im.px[sp..sp + c]);
            } else {
                let x0 = imcore::f64_of(x) * sx;
                let x1 = x0 + sx;
                let y0 = imcore::f64_of(y) * sy;
                let y1 = y0 + sy;
                for k in 0..c {
                    let mut acc: f64 = 0.0;
                    let mut yy = imcore::usize_of(y0.floor());
                    while imcore::f64_of(yy) < y1 && yy < im.hu() {
                        let wy = y1.min(imcore::f64_of(yy + 1)) - y0.max(imcore::f64_of(yy));
                        let mut xx = imcore::usize_of(x0.floor());
                        while imcore::f64_of(xx) < x1 && xx < im.wu() {
                            let wx = x1.min(imcore::f64_of(xx + 1)) - x0.max(imcore::f64_of(xx));
                            acc += wx * wy * f64::from(im.at(xx, yy, k));
                            xx += 1;
                        }
                        yy += 1;
                    }
                    out[d + k] = round8(acc / (sx * sy));
                }
            }
        }
    }
    Ok((w, h, im.c, out))
}

// ------------------------------------------------------------------ filters

/// BORDER_REFLECT_101: ... 2 1 | 0 1 2 ... n-1 | n-2 ...
pub fn reflect101(i: i64, n: i64) -> usize {
    if n == 1 {
        return 0;
    }
    let mut v = i;
    while v < 0 || v >= n {
        if v < 0 {
            v = -v;
        }
        if v >= n {
            v = 2 * (n - 1) - v;
        }
    }
    usize::try_from(v).unwrap_or(0)
}

/// A Gaussian-blurred copy: separable, kernel size round(sigma*6+1)|1, weights exp(-x^2 / 2 sigma^2) normalised, border
/// REFLECT_101; alpha blurred like any channel.
pub fn blur(id: i64, sigma: f64) -> i64 {
    with(|s| {
        s.op(id, |im| {
            if !(sigma > 0.0) || sigma > 100.0 {
                return Err(format!("image: a blur needs 0 < sigma <= 100, not {}", zig_d(sigma)));
            }
            let mut ks = imcore::usize_of((sigma * 6.0 + 1.0 + 0.5).floor());
            ks |= 1;
            let r = i64::try_from(ks / 2).unwrap_or(0);
            let mut kern = try_vec(ks, 0.0f64).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let mut sum: f64 = 0.0;
            for (i, k) in kern.iter_mut().enumerate() {
                let t = imcore::f64_of_i(i64::try_from(i).unwrap_or(0) - r);
                *k = zmath::exp(-(t * t) / (2.0 * sigma * sigma));
                sum += *k;
            }
            for k in &mut kern {
                *k /= sum;
            }
            let (w, h, c) = (im.wu(), im.hu(), im.cu());
            let n = w * h * c;
            let mut tmp = try_vec(n, 0.0f64).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let wi = i64::from(im.w);
            let hi = i64::from(im.h);
            for y in 0..h {
                for x in 0..w {
                    let xi = i64::try_from(x).unwrap_or(0);
                    for k in 0..c {
                        let mut acc: f64 = 0.0;
                        for j in -r..=r {
                            let sx = reflect101(xi + j, wi);
                            acc += kern[usize::try_from(j + r).unwrap_or(0)] * f64::from(im.at(sx, y, k));
                        }
                        tmp[(y * w + x) * c + k] = acc;
                    }
                }
            }
            let mut out = new_blank(im.w, im.h, im.c).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            for y in 0..h {
                let yi = i64::try_from(y).unwrap_or(0);
                for x in 0..w {
                    for k in 0..c {
                        let mut acc: f64 = 0.0;
                        for j in -r..=r {
                            let sy = reflect101(yi + j, hi);
                            acc += kern[usize::try_from(j + r).unwrap_or(0)] * tmp[(sy * w + x) * c + k];
                        }
                        out[(y * w + x) * c + k] = round8(acc);
                    }
                }
            }
            Ok((im.w, im.h, im.c, out))
        })
    })
}

// ------------------------------------------------------------------ threshold

/// The 256-bin histogram of one channel (0-based), or of the gray when `channel` is negative.
fn histogram256(im: &Image, channel: i64) -> [u64; 256] {
    let mut hist = [0u64; 256];
    let n = im.wu() * im.hu();
    let ch = usize::try_from(channel).ok();
    for i in 0..n {
        let v = match ch {
            Some(k) => im.px[i * im.cu() + k],
            None => gray_of(im, i),
        };
        hist[usize::from(v)] += 1;
    }
    hist
}

/// Otsu's split of a histogram: the t maximising the between-class variance of {<= t} and {> t}, the first on a tie;
/// None when no t splits it (the histogram is flat), as `best` staying below 0 says in the Zig.
fn otsu_of(hist: &[u64; 256], total: f64) -> Option<usize> {
    let mut sum_all: f64 = 0.0;
    for (v, &c) in hist.iter().enumerate() {
        sum_all += imcore::f64_of(v) * c_f(c);
    }
    let mut w0: f64 = 0.0;
    let mut sum0: f64 = 0.0;
    let mut best: f64 = -1.0;
    let mut best_t: usize = 0;
    for (t, &c) in hist.iter().enumerate() {
        w0 += c_f(c);
        sum0 += imcore::f64_of(t) * c_f(c);
        let w1 = total - w0;
        if w0 == 0.0 || w1 == 0.0 {
            continue;
        }
        let m0 = sum0 / w0;
        let m1 = (sum_all - sum0) / w1;
        let between = w0 * w1 * (m0 - m1) * (m0 - m1);
        if between > best + 1e-9 {
            best = between;
            best_t = t;
        }
    }
    if best < 0.0 { None } else { Some(best_t) }
}

/// u64 to f64 as Zig's @floatFromInt.
#[allow(clippy::cast_precision_loss)]
fn c_f(c: u64) -> f64 {
    c as f64
}

/// Otsu's threshold of the image's gray levels; -1 for a missing image.
pub fn otsu(id: i64) -> i64 {
    with(|s| {
        let Some(im) = s.images.get(id) else { return -1 };
        let hist = histogram256(im, -1);
        let total = imcore::f64_of(im.wu() * im.hu());
        otsu_of(&hist, total).map_or(0, |t| i64::try_from(t).unwrap_or(0))
    })
}

/// A one-channel copy: 255 where the gray is > t, 0 elsewhere (THRESH_BINARY).
pub fn threshold(id: i64, t: i64) -> i64 {
    with(|s| {
        s.op(id, |im| {
            let n = im.wu() * im.hu();
            let mut out = new_blank(im.w, im.h, 1).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            for (i, o) in out.iter_mut().enumerate().take(n) {
                *o = if i64::from(gray_of(im, i)) > t { 255 } else { 0 };
            }
            Ok((im.w, im.h, 1, out))
        })
    })
}

// ------------------------------------------------------------------ text luminance

fn srgb_linear(v: u8) -> f64 {
    let x = f64::from(v) / 255.0;
    if x <= 0.04045 { x / 12.92 } else { zmath::pow((x + 0.055) / 1.055, 2.4) }
}

fn wcag_luminance(im: &Image, i: usize) -> f64 {
    let c = im.cu();
    let s = &im.px[i * c..];
    let r = srgb_linear(s[0]);
    if c == 1 {
        return r;
    }
    0.2126 * r + 0.7152 * srgb_linear(s[1]) + 0.0722 * srgb_linear(s[2])
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    let pos = q * imcore::f64_of(sorted.len() - 1);
    let lo = imcore::usize_of(pos.floor());
    let hi = (lo + 1).min(sorted.len() - 1);
    sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - pos.floor())
}

pub struct TextLuminance {
    pub fg: f64,
    pub bg: f64,
    pub spread: f64,
    pub n_ink: usize,
    pub n_bg: usize,
    pub t: usize,
}

/// The text and background luminance inside the box x0..x1, y0..y1 (0-based, both ends included, clamped to the image):
/// Otsu splits the box's gray, the side with fewer pixels is the ink, the text is the median luminance of the quarter of
/// the ink farthest from the split, the background the median of the other side's pixels at least 3 pixels from any ink,
/// its spread their 2nd to 98th percentile range. None when the box is flat. (The Zig orders the ink by distance with an
/// unstable sort; this orders it with a stable one, which agrees whenever the ties do not straddle the quarter.)
pub fn text_luminance(s: &State, id: i64, bx0: i64, by0: i64, bx1: i64, by1: i64) -> Option<TextLuminance> {
    let im = s.images.get(id)?;
    let wi = i64::from(im.w);
    let hi = i64::from(im.h);
    let x0 = usize::try_from(bx0.clamp(0, wi - 1)).ok()?;
    let y0 = usize::try_from(by0.clamp(0, hi - 1)).ok()?;
    let x1 = usize::try_from(bx1.clamp(0, wi - 1)).ok()?;
    let y1 = usize::try_from(by1.clamp(0, hi - 1)).ok()?;
    if x1 < x0 || y1 < y0 {
        return None;
    }
    let bw = x1 - x0 + 1;
    let bh = y1 - y0 + 1;
    let n = bw * bh;
    let w = im.wu();
    let mut hist = [0u64; 256];
    for yy in 0..bh {
        for xx in 0..bw {
            hist[usize::from(gray_of(im, (y0 + yy) * w + x0 + xx))] += 1;
        }
    }
    let t = otsu_of(&hist, imcore::f64_of(n))?;
    let n_dark: u64 = hist[..=t].iter().sum();
    let n_dark = usize::try_from(n_dark).ok()?;
    let ink_dark = n_dark <= n - n_dark;
    let mut ink = try_vec(n, 0u8)?;
    let mut n_ink: usize = 0;
    for yy in 0..bh {
        for xx in 0..bw {
            let g = usize::from(gray_of(im, (y0 + yy) * w + x0 + xx));
            let is_ink = if ink_dark { g <= t } else { g > t };
            ink[yy * bw + xx] = u8::from(is_ink);
            n_ink += usize::from(is_ink);
        }
    }
    // the ink pixels, farthest from the split first
    let mut inks: Vec<(usize, f64)> = Vec::new();
    inks.try_reserve_exact(n_ink).ok()?;
    for yy in 0..bh {
        for xx in 0..bw {
            if ink[yy * bw + xx] == 0 {
                continue;
            }
            let i = (y0 + yy) * w + x0 + xx;
            let g = usize::from(gray_of(im, i));
            inks.push((if g > t { g - t } else { t - g }, wcag_luminance(im, i)));
        }
    }
    inks.sort_by(|a, b| b.0.cmp(&a.0));
    let n_core = (n_ink / 4).max(1);
    let mut far = try_vec(n_core, 0.0f64)?;
    for j in 0..n_core {
        far[j] = inks.get(j).map_or(0.0, |x| x.1);
    }
    far.sort_by(f64::total_cmp);
    // the background far from any ink: a 7 x 7 dilation of the ink (two passes of a running max)
    let mut near = try_vec(n, 0u8)?;
    let rr: usize = 3;
    for yy in 0..bh {
        for xx in 0..bw {
            let xa = xx.saturating_sub(rr);
            let xb = (bw - 1).min(xx + rr);
            let mut v: u8 = 0;
            for q in xa..=xb {
                v |= ink[yy * bw + q];
            }
            near[yy * bw + xx] = v;
        }
    }
    let mut bgs: Vec<f64> = Vec::new();
    bgs.try_reserve_exact(n).ok()?;
    for yy in 0..bh {
        for xx in 0..bw {
            let ya = yy.saturating_sub(rr);
            let yb = (bh - 1).min(yy + rr);
            let mut v: u8 = 0;
            for q in ya..=yb {
                v |= near[q * bw + xx];
            }
            if v != 0 {
                continue;
            }
            bgs.push(wcag_luminance(im, (y0 + yy) * w + x0 + xx));
        }
    }
    bgs.sort_by(f64::total_cmp);
    let n_bg = bgs.len();
    Some(TextLuminance {
        fg: quantile(&far, 0.5),
        bg: if n_bg > 0 { quantile(&bgs, 0.5) } else { 0.0 },
        spread: if n_bg > 0 { quantile(&bgs, 0.98) - quantile(&bgs, 0.02) } else { 0.0 },
        n_ink,
        n_bg,
        t,
    })
}

// ------------------------------------------------------------------ grids

fn channel_ok(im: &Image, channel: i64) -> Result<(), String> {
    if channel >= i64::from(im.c) {
        return Err(format!("image: channel {} of a {}-channel image", channel.saturating_add(1), im.c));
    }
    Ok(())
}

/// (image, channel 1.., 0 for the gray) -> a 1 x 256 grid of pixel counts per level
pub fn histogram(id: i64, channel: i64) -> i64 {
    let ch = channel.saturating_sub(1);
    with(|s| {
        s.grid_op(id, |im| {
            channel_ok(im, ch)?;
            let hist = histogram256(im, ch);
            let mut data = try_vec(256, 0.0f64).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            for (d, &c) in data.iter_mut().zip(hist.iter()) {
                *d = c_f(c);
            }
            Ok((1, 256, data))
        })
    })
}

/// (image, channel 1.., 0 for the gray) -> the pixels of the channel as an h x w grid
pub fn to_grid(id: i64, channel: i64) -> i64 {
    let ch = channel.saturating_sub(1);
    with(|s| {
        s.grid_op(id, |im| {
            channel_ok(im, ch)?;
            let n = im.wu() * im.hu();
            let mut data = try_vec(n, 0.0f64).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            let k = usize::try_from(ch).ok();
            for (i, d) in data.iter_mut().enumerate() {
                *d = f64::from(match k {
                    Some(k) => im.px[i * im.cu() + k],
                    None => gray_of(im, i),
                });
            }
            Ok((im.hu(), im.wu(), data))
        })
    })
}

/// The size of the one-channel image a grid becomes; a grid with no cell has none (the Zig writes its cells past an
/// empty buffer and stops the host: the statistics grid of a picture with no component is 0 x 7).
pub fn grid_image_size(g: &Grid) -> Result<(u32, u32), String> {
    if g.rows == 0 || g.cols == 0 {
        return Err(format!("image: a size of {} x {} has no pixel", g.cols, g.rows));
    }
    let w = u32::try_from(g.cols).map_err(|_| String::from(OUT_OF_MEMORY))?;
    let h = u32::try_from(g.rows).map_err(|_| String::from(OUT_OF_MEMORY))?;
    Ok((w, h))
}

fn from_grid_with(gid: i64, scaled: bool) -> i64 {
    with(|s| {
        let r: Made = (|| {
            let g = s.grids.get(gid).ok_or_else(|| String::from("image: no such grid"))?;
            let (w, h) = grid_image_size(g)?;
            let mut out = new_blank(w, h, 1).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
            if scaled {
                let mut lo = f64::INFINITY;
                let mut hi = f64::NEG_INFINITY;
                for &v in &g.data {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                for (o, &v) in out.iter_mut().zip(g.data.iter()) {
                    *o = if hi > lo { round8((v - lo) * 255.0 / (hi - lo)) } else { 128 };
                }
            } else {
                for (o, &v) in out.iter_mut().zip(g.data.iter()) {
                    *o = round8(v);
                }
            }
            Ok((w, h, 1, out))
        })();
        s.made(r)
    })
}

/// A one-channel image from a grid: each value rounded and clamped to 0..255.
pub fn from_grid(gid: i64) -> i64 {
    from_grid_with(gid, false)
}

/// A one-channel image from a grid mapped linearly from min..max onto 0..255; a flat grid is mid-gray (128).
pub fn from_grid_scaled(gid: i64) -> i64 {
    from_grid_with(gid, true)
}

pub fn grid_rows(gid: i64) -> usize {
    with(|s| s.grids.get(gid).map_or(0, |g| g.rows))
}

pub fn grid_cols(gid: i64) -> usize {
    with(|s| s.grids.get(gid).map_or(0, |g| g.cols))
}

/// (grid, row, column) 1-based -> the value; 0 out of range
pub fn grid_at(gid: i64, r: u32, c: u32) -> f64 {
    with(|s| {
        let Some(g) = s.grids.get(gid) else { return 0.0 };
        let (Ok(ru), Ok(cu)) = (usize::try_from(r), usize::try_from(c)) else { return 0.0 };
        if ru < 1 || cu < 1 || ru > g.rows || cu > g.cols {
            return 0.0;
        }
        g.data[(ru - 1) * g.cols + (cu - 1)]
    })
}

pub fn grid_max(gid: i64) -> f64 {
    with(|s| s.grids.get(gid).map_or(0.0, |g| g.data.iter().fold(f64::NEG_INFINITY, |m, &v| m.max(v))))
}

pub fn grid_min(gid: i64) -> f64 {
    with(|s| s.grids.get(gid).map_or(0.0, |g| g.data.iter().fold(f64::INFINITY, |m, &v| m.min(v))))
}

pub fn grid_sum(gid: i64) -> f64 {
    with(|s| {
        s.grids.get(gid).map_or(0.0, |g| {
            let mut t: f64 = 0.0;
            for &v in &g.data {
                t += v;
            }
            t
        })
    })
}

pub fn grid_free(gid: i64) -> i64 {
    with(|s| if s.grids.release(gid).is_some() { 1 } else { 0 })
}

pub fn grid_live() -> usize {
    with(|s| s.grids.live())
}

/// (mask A, mask B, level) -> the IoU of two one-byte-per-pixel masks, a pixel IN when its byte is >= level (clamped to
/// 0..255); 1 when both are empty, -1 when the lengths differ
pub fn mask_iou(a: &[u8], b: &[u8], level: i64) -> f64 {
    let lv = u8::try_from(level.clamp(0, 255)).unwrap_or(0);
    if a.len() != b.len() {
        return -1.0;
    }
    let mut inter: u64 = 0;
    let mut uni: u64 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let ia = x >= lv;
        let ib = y >= lv;
        if ia && ib {
            inter += 1;
        }
        if ia || ib {
            uni += 1;
        }
    }
    if uni == 0 { 1.0 } else { c_f(inter) / c_f(uni) }
}

/// (rows, cols, float32 little-endian bytes) -> a grid; 0 when the length is not rows * cols * 4 or the size is 0 (a
/// product past 64 bits included, where the Zig stops the host)
pub fn grid_from_f32(rows: i64, cols: i64, bytes: &[u8]) -> i64 {
    let rows = usize::try_from(rows.max(0)).unwrap_or(0);
    let cols = usize::try_from(cols.max(0)).unwrap_or(0);
    let Some(n) = rows.checked_mul(cols) else { return 0 };
    if n.checked_mul(4) != Some(bytes.len()) || n == 0 {
        return 0;
    }
    let Some(mut data) = try_vec(n, 0.0f64) else { return 0 };
    for (d, q) in data.iter_mut().zip(bytes.chunks_exact(4)) {
        *d = f64::from(f32::from_le_bytes([q[0], q[1], q[2], q[3]]));
    }
    with(|s| s.adopt_grid(rows, cols, data))
}

/// (grid, mask, level) -> [mean inside, mean outside] of a grid over a mask of its size; None on a mismatch
pub fn grid_mean_by_mask(gid: i64, mid: i64, level: i64) -> Option<[f64; 2]> {
    with(|s| {
        let g = s.grids.get(gid)?;
        let mk = s.images.get(mid)?;
        if g.rows != mk.hu() || g.cols != mk.wu() {
            return None;
        }
        let lv = u8::try_from(level.clamp(0, 255)).unwrap_or(0);
        let (mut si, mut so, mut ni, mut no) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for (i, &v) in g.data.iter().enumerate() {
            if gray_of(mk, i) >= lv {
                si += v;
                ni += 1.0;
            } else {
                so += v;
                no += 1.0;
            }
        }
        Some([if ni > 0.0 { si / ni } else { 0.0 }, if no > 0.0 { so / no } else { 0.0 }])
    })
}

/// (prediction grid or 0, truth grid, mask) -> [AbsRel, delta1, valid pixels] of a relative depth prediction against a
/// measured depth (see the Zig bridge); None on a mismatch or no valid pixel
pub fn depth_score(pid: i64, tid: i64, mid: i64) -> Option<[f64; 3]> {
    with(|s| {
        let pg = if pid != 0 { Some(s.grids.get(pid)?) } else { None };
        let tg = s.grids.get(tid)?;
        let mk = s.images.get(mid)?;
        if tg.rows != mk.hu() || tg.cols != mk.wu() {
            return None;
        }
        if let Some(g) = pg {
            if g.rows != tg.rows || g.cols != tg.cols {
                return None;
            }
        }
        let xof = |i: usize| -> f64 {
            match pg {
                Some(g) => g.data[i],
                None => imcore::f64_of(i / tg.cols),
            }
        };
        let (mut n, mut sx, mut sy, mut sxx, mut sxy, mut dmax) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for (i, &d) in tg.data.iter().enumerate() {
            if d <= 0.0 || gray_of(mk, i) < 128 {
                continue;
            }
            let x = xof(i);
            let y = 1.0 / d;
            n += 1.0;
            sx += x;
            sy += y;
            sxx += x * x;
            sxy += x * y;
            dmax = dmax.max(d);
        }
        if n == 0.0 {
            return None;
        }
        let vx = sxx - sx * sx / n;
        let sc = if vx > 0.0 { (sxy - sx * sy / n) / vx } else { 0.0 };
        let sh = (sy - sc * sx) / n;
        let (mut rel, mut good) = (0.0f64, 0.0f64);
        for (i, &d) in tg.data.iter().enumerate() {
            if d <= 0.0 || gray_of(mk, i) < 128 {
                continue;
            }
            let x = xof(i);
            let inv = sc * x + sh;
            let e = if inv > 1.0 / dmax { 1.0 / inv } else { dmax };
            rel += (e - d).abs() / d;
            if (e / d).max(d / e) < 1.25 {
                good += 1.0;
            }
        }
        Some([rel / n, good / n, n])
    })
}
