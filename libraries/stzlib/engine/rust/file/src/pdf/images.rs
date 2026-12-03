//! The page images: the samples of an image XObject as 8-bit channels, its colour space, and a 24-bit BMP of it,
//! ported from pdf.zig at stzlib 9f08c4dec, lines 6747-6976 (`imageBmp`, `colorInfo`, `imageSamples`,
//! `collectImages`; Result, ImageKind, ImageOut and ColorInfo are model.rs's PdfResult, ImageKind, ImageOut and
//! ColorInfo).
//!
//! Differences from the Zig, in the group's report:
//! * every size built from the file's numbers (a row's bits, the samples, the BMP) is computed with checked
//!   arithmetic, and a size past MAX_IMAGE_BYTES (256 MiB) is refused: image_samples answers TooLarge, which
//!   collect_images reads as an image it cannot decode (kind Unsupported, as the Zig leaves one), and image_bmp
//!   answers TooLarge. The Zig multiplies unchecked (an overflow stops the host) and allocates what the file says;
//! * a /BitsPerComponent of 32 or more is an image image_samples cannot decode (UnsupportedDepth); the Zig's
//!   shift `1 << bpc` stops the host on it.

use super::doc::{eq, num_of, Doc};
use super::model::{ColorInfo, ImageKind, ImageOut, ImageRef, Page, PdfError};
use super::syntax::Obj;

/// The largest buffer this module builds from an image's numbers: one byte past it is refused.
pub const MAX_IMAGE_BYTES: usize = 256 * 1024 * 1024;

/// The image as a 24-bit BMP file (BGR, rows padded to four bytes, bottom-up), for a decoder that reads files.
pub fn image_bmp(img: &ImageOut) -> Result<Vec<u8>, PdfError> {
    if img.kind != ImageKind::Samples {
        return Err(PdfError::Other("NotSamples"));
    }
    let w = usize::try_from(img.w).map_err(|_| PdfError::TooLarge)?;
    let h = usize::try_from(img.h).map_err(|_| PdfError::TooLarge)?;
    let rowlen = w.checked_mul(3).and_then(|v| v.checked_add(3)).ok_or(PdfError::TooLarge)? & !3usize;
    let pixels = rowlen.checked_mul(h).ok_or(PdfError::TooLarge)?;
    let size = pixels.checked_add(54).ok_or(PdfError::TooLarge)?;
    // (this port's refusal: a BMP past 256 MiB is not built)
    if size > MAX_IMAGE_BYTES {
        return Err(PdfError::TooLarge);
    }
    let mut out: Vec<u8> = vec![0u8; size];
    out[0] = b'B';
    out[1] = b'M';
    out[2..6].copy_from_slice(&u32::try_from(size).expect("pdf: bmp size").to_le_bytes());
    out[10..14].copy_from_slice(&54u32.to_le_bytes());
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&i32::try_from(w).expect("pdf: bmp width").to_le_bytes());
    out[22..26].copy_from_slice(&i32::try_from(h).expect("pdf: bmp height").to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    out[34..38].copy_from_slice(&u32::try_from(pixels).expect("pdf: bmp pixels").to_le_bytes());
    out[38..42].copy_from_slice(&2835u32.to_le_bytes());
    out[42..46].copy_from_slice(&2835u32.to_le_bytes());
    let nc = usize::try_from(img.ncomp).expect("pdf: image channels");
    let mut y: usize = 0;
    while y < h {
        let dst = 54 + (h - 1 - y) * rowlen;
        let src_at = y.checked_mul(w).and_then(|v| v.checked_mul(nc)).expect("pdf: image row");
        let src = &img.data[src_at..];
        let mut x: usize = 0;
        while x < w {
            let mut r: u8 = 0;
            let mut g: u8 = 0;
            let mut b: u8 = 0;
            match nc {
                1 => {
                    r = src[x];
                    g = r;
                    b = r;
                }
                3 => {
                    r = src[x * 3];
                    g = src[x * 3 + 1];
                    b = src[x * 3 + 2];
                }
                4 => {
                    let c: u32 = u32::from(src[x * 4]);
                    let m: u32 = u32::from(src[x * 4 + 1]);
                    let yy: u32 = u32::from(src[x * 4 + 2]);
                    let k: u32 = u32::from(src[x * 4 + 3]);
                    r = u8::try_from((255 - c) * (255 - k) / 255).expect("pdf: cmyk red");
                    g = u8::try_from((255 - m) * (255 - k) / 255).expect("pdf: cmyk green");
                    b = u8::try_from((255 - yy) * (255 - k) / 255).expect("pdf: cmyk blue");
                }
                _ => {}
            }
            out[dst + x * 3] = b;
            out[dst + x * 3 + 1] = g;
            out[dst + x * 3 + 2] = r;
            x += 1;
        }
        y += 1;
    }
    Ok(out)
}

/// A colour space of `n` components, no palette.
fn of_n(n: u32) -> ColorInfo {
    ColorInfo { n, ..Default::default() }
}

/// The number of components of a colour space, and the palette of an indexed one (base components, hival, lookup).
pub fn color_info(d: &mut Doc, cs: &Obj, depth: u32) -> ColorInfo {
    if depth > 4 {
        return ColorInfo::default();
    }
    let csr = d.resolve(cs);
    match &csr {
        Obj::Name(nm) => {
            let nm: &[u8] = nm;
            if eq(nm, b"DeviceGray") || eq(nm, b"G") || eq(nm, b"CalGray") {
                return of_n(1);
            }
            if eq(nm, b"DeviceRGB") || eq(nm, b"RGB") || eq(nm, b"CalRGB") {
                return of_n(3);
            }
            if eq(nm, b"DeviceCMYK") || eq(nm, b"CMYK") {
                return of_n(4);
            }
            ColorInfo::default()
        }
        Obj::Arr(arr) => {
            if arr.is_empty() {
                return ColorInfo::default();
            }
            let fam = d.resolve(&arr[0]);
            let Obj::Name(fname) = &fam else { return ColorInfo::default() };
            let fname: &[u8] = fname;
            if eq(fname, b"ICCBased") {
                if arr.len() < 2 {
                    return of_n(3);
                }
                let stv = d.resolve(&arr[1]);
                if let Obj::Stream(st) = &stv {
                    if let Some(ncomp) = num_of(&d.get(&st.dict, b"N")) {
                        return of_n(super::num::u32_of(ncomp));
                    }
                }
                return of_n(3);
            }
            if eq(fname, b"CalRGB") || eq(fname, b"Lab") {
                return of_n(3);
            }
            if eq(fname, b"CalGray") {
                return of_n(1);
            }
            if eq(fname, b"DeviceGray") || eq(fname, b"DeviceRGB") || eq(fname, b"DeviceCMYK") {
                return color_info(d, &arr[0], depth + 1);
            }
            if eq(fname, b"Indexed") || eq(fname, b"I") {
                if arr.len() < 4 {
                    return ColorInfo::default();
                }
                let base = color_info(d, &arr[1], depth + 1);
                if base.n == 0 || base.index_base != 0 {
                    return ColorInfo::default();
                }
                let Some(hival) = num_of(&d.resolve(&arr[2])) else { return ColorInfo::default() };
                let lk = d.resolve(&arr[3]);
                let lookup: Vec<u8> = match &lk {
                    Obj::Str(s) => s.to_vec(),
                    Obj::Stream(st) => match d.decode(st) {
                        Ok(v) => v,
                        Err(_) => return ColorInfo::default(),
                    },
                    _ => return ColorInfo::default(),
                };
                return ColorInfo {
                    n: base.n,
                    index_base: base.n,
                    index_hival: super::num::u32_of(hival),
                    index_lookup: lookup,
                };
            }
            ColorInfo::default()
        }
        _ => ColorInfo::default(),
    }
}

/// The image's samples as 8-bit channels, from its stream: one byte per component per pixel.
pub fn image_samples(d: &mut Doc, img: &ImageRef, ci: &ColorInfo, invert: bool) -> Result<Vec<u8>, PdfError> {
    let raw = d.decode(&img.st)?;
    let w = usize::try_from(img.w).map_err(|_| PdfError::TooLarge)?;
    let h = usize::try_from(img.h).map_err(|_| PdfError::TooLarge)?;
    let bpc = usize::try_from(img.bpc).map_err(|_| PdfError::TooLarge)?;
    let nin: usize = if ci.index_base != 0 { 1 } else { usize::try_from(ci.n).map_err(|_| PdfError::TooLarge)? };
    let nout = usize::try_from(ci.n).map_err(|_| PdfError::TooLarge)?;
    // (every size from the file's numbers is checked: one that overflows, or a buffer past 256 MiB, is refused)
    let wn = w.checked_mul(nin).ok_or(PdfError::TooLarge)?;
    let rowbits = wn.checked_mul(bpc).ok_or(PdfError::TooLarge)?;
    let rowbytes = rowbits.checked_add(7).ok_or(PdfError::TooLarge)? / 8;
    let need = rowbytes.checked_mul(h).ok_or(PdfError::TooLarge)?;
    if raw.len() < need {
        return Err(PdfError::Other("ShortImage"));
    }
    let total = w.checked_mul(h).and_then(|v| v.checked_mul(nout)).ok_or(PdfError::TooLarge)?;
    if total > MAX_IMAGE_BYTES {
        return Err(PdfError::TooLarge);
    }
    let mut out: Vec<u8> = vec![0u8; total];
    // (a depth of 32 bits or more has no maximum value in a u32: an image this port cannot decode)
    let Some(top) = 1u32.checked_shl(img.bpc) else { return Err(PdfError::Other("UnsupportedDepth")) };
    let maxv: u32 = top - 1;
    let mut y: usize = 0;
    while y < h {
        let row = &raw[y * rowbytes..];
        let mut x: usize = 0;
        while x < wn {
            let mut v: u32;
            match bpc {
                8 => v = u32::from(row[x]),
                16 => v = u32::from(row[x * 2]),
                1 | 2 | 4 => {
                    let bit = x * bpc;
                    let byte = row[bit / 8];
                    let shift = 8 - bpc - (bit % 8);
                    let mask = u8::try_from(maxv).expect("pdf: sample mask");
                    v = u32::from((byte >> shift) & mask);
                    v = v * 255 / maxv;
                }
                _ => return Err(PdfError::Other("UnsupportedDepth")),
            }
            if bpc == 1 && ci.index_base == 0 && invert {
                v = 255 - v;
            }
            if ci.index_base != 0 {
                // (the sample is an index into the palette; bpc 1-8 indices come scaled above, so undo that)
                let mut iv: u32 = v;
                if bpc < 8 {
                    iv = (v * maxv + 127) / 255;
                }
                let nb = usize::try_from(ci.index_base).expect("pdf: palette base");
                let pi = (y * w + x) * nout;
                let mut c: usize = 0;
                while c < nb {
                    let li = usize::try_from(iv).expect("pdf: palette index") * nb + c;
                    out[pi + c] = if li < ci.index_lookup.len() { ci.index_lookup[li] } else { 0 };
                    c += 1;
                }
            } else {
                out[y * w * nout + x] = u8::try_from(v).expect("pdf: sample");
            }
            x += 1;
        }
        y += 1;
    }
    Ok(out)
}

/// Every image drawn on the pages, materialised while the file's bytes are still alive.
pub fn collect_images(d: &mut Doc, page_list: &[Page]) -> Vec<ImageOut> {
    let mut out: Vec<ImageOut> = Vec::new();
    for (pi, pg) in page_list.iter().enumerate() {
        for img in pg.images.iter() {
            let mut filt: Vec<u8> = Vec::new();
            let mut dct = false;
            let mut nfilt: usize = 0;
            let f = d.get(&img.st.dict, b"Filter");
            match &f {
                Obj::Name(nm) => {
                    let nm: &[u8] = nm;
                    filt = nm.to_vec();
                    nfilt = 1;
                    dct = eq(nm, b"DCTDecode") || eq(nm, b"DCT");
                }
                Obj::Arr(arr) => {
                    nfilt = arr.len();
                    if !arr.is_empty() {
                        let last = d.resolve(&arr[arr.len() - 1]);
                        if let Obj::Name(ln) = &last {
                            let ln: &[u8] = ln;
                            filt = ln.to_vec();
                            dct = eq(ln, b"DCTDecode") || eq(ln, b"DCT");
                        }
                    }
                }
                _ => {}
            }
            let mut o = ImageOut {
                page: u32::try_from(pi + 1).expect("pdf: page number"),
                x0: img.x0,
                y0: img.y0,
                x1: img.x1,
                y1: img.y1,
                w: img.w,
                h: img.h,
                bpc: img.bpc,
                ncomp: 0,
                filter: filt,
                kind: ImageKind::Unsupported,
                data: Vec::new(),
            };
            let too_big = u64::from(img.w) * u64::from(img.h) > 80_000_000;
            if dct && nfilt == 1 && !too_big {
                o.kind = ImageKind::Jpeg;
                o.data = img.st.raw().to_vec();
                o.ncomp = 3;
            } else if !dct && !too_big {
                let mask = d.get(&img.st.dict, b"ImageMask");
                let cs = d.get(&img.st.dict, b"ColorSpace");
                let mut ci = color_info(d, &cs, 0);
                if let Obj::Boolean(true) = mask {
                    ci = of_n(1);
                }
                let mut invert = false;
                let dec = d.get(&img.st.dict, b"Decode");
                if let Obj::Arr(da) = &dec {
                    if da.len() >= 2 {
                        if let Some(d0) = num_of(&d.resolve(&da[0])) {
                            invert = d0 > 0.5;
                        }
                    }
                }
                if ci.n > 0 && ci.n <= 4 {
                    if let Ok(samples) = image_samples(d, img, &ci, invert) {
                        o.kind = ImageKind::Samples;
                        o.ncomp = ci.n;
                        o.data = samples;
                    }
                }
            }
            out.push(o);
        }
    }
    out
}
