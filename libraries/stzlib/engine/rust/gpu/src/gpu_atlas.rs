//! Part C (GPU-SPLIT-01): the texture atlas, ported from engine/src/gpu_atlas.zig at stzlib 9f08c4dec function for
//! function. A TEXTURE atlas whose first tenant is glyphs: SHELF packing with 1 px of padding around every entry, the
//! CPU buffer (RGBA8, white rgb, coverage in alpha) the truth and the GPU texture a projection of it re-uploaded when
//! dirty, entries cached by (font id, glyph id, quarter-pixel size). Growth by doubling, between builds only, up to
//! 8192 px a side; past it `dropped` keeps counting. CPU-side: a texture appears only when part J's scene asks.
//!
//! The Zig's file-level vars are one static Mutex here. Where the Zig stops the host -- a size whose quarter-pixel key
//! is no u32 (`@intFromFloat`) -- the call answers `AtlasError::Refused`.

use crate::gpu;
use crate::gpu_text::{self, TextError};
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_u32, f64_of_u64, f64_of_usize};

pub const DEFAULT_W: u32 = 1024;
pub const DEFAULT_H: u32 = 1024;
const PAD: u32 = 1;
/// WebGPU's common maxTextureDimension2D
pub const MAX_DIM: u32 = 8192;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub x: u32,
    pub y: u32,
    /// ink size, padding excluded
    pub w: u32,
    pub h: u32,
    /// ink left relative to the pen
    pub xoff: i32,
    /// ink top relative to the baseline (negative = above)
    pub yoff: i32,
}

/// Why an entry was not made.
#[derive(Debug, Clone, PartialEq)]
pub enum AtlasError {
    Text(TextError),
    Full,
    OutOfMemory,
    Refused(String),
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    font: i64,
    gid: u32,
    size_q: u32,
}

struct Shelf {
    y: u32,
    h: u32,
    cursor: u32,
}

struct Atlas {
    width: u32,
    height: u32,
    /// RGBA8, (255, 255, 255, coverage); empty until the first entry
    pixels: Vec<u8>,
    shelves: Vec<Shelf>,
    items: Vec<(Key, Entry)>,
    dirty: bool,
    tex_id: i64,
    upload_count: u64,
    /// entries that did not fit -- COUNTED, never silent
    dropped: u64,
    want_grow: bool,
}

static ATLAS: Mutex<Atlas> = Mutex::new(Atlas {
    width: DEFAULT_W,
    height: DEFAULT_H,
    pixels: Vec::new(),
    shelves: Vec::new(),
    items: Vec::new(),
    dirty: false,
    tex_id: 0,
    upload_count: 0,
    dropped: 0,
    want_grow: false,
});

fn atlas() -> MutexGuard<'static, Atlas> {
    ATLAS.lock().unwrap_or_else(|p| p.into_inner())
}

/// [width, height, entries, uploads, dropped]
pub fn stats() -> [f64; 5] {
    let a = atlas();
    [f64::from(a.width), f64::from(a.height), f64_of_usize(a.items.len()), f64_of_u64(a.upload_count), f64_of_u64(a.dropped)]
}

/// Make room by DOUBLING, between builds only: a failed pack only requests it, and the next build performs it. At the
/// ceiling growth stops and `dropped` keeps counting.
pub fn grow_if_wanted() {
    let mut a = atlas();
    if !a.want_grow {
        return;
    }
    a.want_grow = false;
    if a.width >= MAX_DIM && a.height >= MAX_DIM {
        return; // at the ceiling: keep counting
    }
    a.width = MAX_DIM.min(a.width * 2);
    a.height = MAX_DIM.min(a.height * 2);
    a.pixels = Vec::new();
    a.shelves.clear();
    a.items.clear(); // every entry re-rasters on demand
    if a.tex_id != 0 {
        let _ = gpu::stz_gpu_texture_free(a.tex_id);
    }
    a.tex_id = 0;
    a.dirty = false;
}

pub fn dropped_count() -> u64 {
    atlas().dropped
}

/// `dropped` is a GAUGE: after a build it means "glyphs missing from the picture you just got".
pub fn clear_dropped() {
    atlas().dropped = 0;
}

fn ensure_buffer(a: &mut Atlas) -> Result<(), AtlasError> {
    if !a.pixels.is_empty() {
        return Ok(());
    }
    let n = usize::try_from(u64::from(a.width) * u64::from(a.height) * 4).map_err(|_| AtlasError::OutOfMemory)?;
    let mut p: Vec<u8> = Vec::new();
    p.try_reserve_exact(n).map_err(|_| AtlasError::OutOfMemory)?;
    p.resize(n, 0);
    a.pixels = p;
    Ok(())
}

/// Drop everything: CPU buffer, shelves, cache and the GPU projection, back to 1024 x 1024.
pub fn reset() {
    let mut a = atlas();
    a.pixels = Vec::new();
    a.shelves.clear();
    a.items.clear();
    if a.tex_id != 0 {
        let _ = gpu::stz_gpu_texture_free(a.tex_id);
    }
    a.tex_id = 0;
    a.dirty = false;
    a.width = DEFAULT_W;
    a.height = DEFAULT_H;
    a.dropped = 0;
    a.want_grow = false;
}

/// The device went away: the texture handle is gone with it, but the CPU truth survives.
pub fn forget_texture() {
    let mut a = atlas();
    a.tex_id = 0;
    a.dirty = !a.pixels.is_empty();
}

fn pack_rect(a: &mut Atlas, w: u32, h: u32) -> Option<(u32, u32)> {
    let need_w = w + PAD * 2;
    let need_h = h + PAD * 2;
    if need_w > a.width || need_h > a.height {
        return None;
    }
    // an existing shelf, if the item is not wastefully shorter than it
    let width = a.width;
    for s in &mut a.shelves {
        if s.h >= need_h && s.h <= need_h * 2 && s.cursor + need_w <= width {
            let x = s.cursor;
            s.cursor += need_w;
            return Some((x + PAD, s.y + PAD));
        }
    }
    // a new shelf below the last
    let mut next_y: u32 = 0;
    for s in &a.shelves {
        next_y = next_y.max(s.y + s.h);
    }
    if next_y + need_h > a.height {
        return None; // full
    }
    if a.shelves.try_reserve(1).is_err() {
        return None;
    }
    a.shelves.push(Shelf { y: next_y, h: need_h, cursor: need_w });
    Some((PAD, next_y + PAD))
}

/// quarter-pixel quantization
fn size_key(size_px: f64) -> Result<u32, AtlasError> {
    cut_u32((size_px * 4.0).round(), "the size times 4").map_err(AtlasError::Refused)
}

/// Fetch (or raster and insert) the atlas entry for one glyph. The atlas stores coverage in alpha with white rgb, so a
/// tinted draw is `color.rgb, color.a * sampled.a`.
pub fn glyph_entry(font_id: i64, gid: u32, size_px: f64) -> Result<Entry, AtlasError> {
    let key = Key { font: font_id, gid, size_q: size_key(size_px)? };
    let mut a = atlas();
    for (k, e) in &a.items {
        if *k == key {
            return Ok(*e);
        }
    }
    ensure_buffer(&mut a)?;

    let bm = gpu_text::glyph_bitmap(font_id, gid, size_px).map_err(AtlasError::Text)?;
    if bm.w == 0 || bm.h == 0 {
        // an ink-free glyph (space): a real, cacheable, zero-area entry
        let e = Entry { x: 0, y: 0, w: 0, h: 0, xoff: 0, yoff: 0 };
        a.items.try_reserve(1).map_err(|_| AtlasError::OutOfMemory)?;
        a.items.push((key, e));
        return Ok(e);
    }
    let Some((sx, sy)) = pack_rect(&mut a, bm.w, bm.h) else {
        a.dropped += 1;
        a.want_grow = true; // the NEXT build gets more room
        return Err(AtlasError::Full);
    };
    let width = usize::try_from(a.width).unwrap_or(usize::MAX);
    let (sxu, syu) = (usize::try_from(sx).unwrap_or(0), usize::try_from(sy).unwrap_or(0));
    let (bw, bh) = (usize::try_from(bm.w).unwrap_or(0), usize::try_from(bm.h).unwrap_or(0));
    for row in 0..bh {
        let dst = ((syu + row) * width + sxu) * 4;
        for col in 0..bw {
            let cov = bm.gray[row * bw + col];
            a.pixels[dst + col * 4] = 255;
            a.pixels[dst + col * 4 + 1] = 255;
            a.pixels[dst + col * 4 + 2] = 255;
            a.pixels[dst + col * 4 + 3] = cov;
        }
    }
    a.dirty = true;
    let e = Entry { x: sx, y: sy, w: bm.w, h: bm.h, xoff: bm.xoff, yoff: bm.yoff };
    a.items.try_reserve(1).map_err(|_| AtlasError::OutOfMemory)?;
    a.items.push((key, e));
    Ok(e)
}

/// The GPU projection: a sampled (linear) texture holding the current CPU buffer; 0 when there is no device or
/// nothing has been packed.
pub fn texture_id() -> i64 {
    let mut a = atlas();
    if a.pixels.is_empty() {
        return 0;
    }
    if gpu::stz_gpu_is_available() == 0 {
        return 0;
    }
    if a.tex_id != 0 && gpu::stz_gpu_texture_width(a.tex_id) < 0.0 {
        // evicted by the VRAM budget (the gen-keyed id went stale): rebuild
        a.tex_id = 0;
        a.dirty = true;
    }
    if a.tex_id == 0 {
        a.tex_id = gpu::stz_gpu_texture_new(f64::from(a.width), f64::from(a.height), f64::from(gpu::TEX_LINEAR)).unwrap_or(0);
        if a.tex_id == 0 {
            return 0;
        }
        a.dirty = true;
    }
    if a.dirty {
        if gpu::stz_gpu_texture_write(a.tex_id, &a.pixels) != gpu::OK {
            return 0;
        }
        a.upload_count += 1;
        a.dirty = false;
    }
    a.tex_id
}

pub fn atlas_width() -> f64 {
    f64::from(atlas().width)
}

pub fn atlas_height() -> f64 {
    f64::from(atlas().height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_packing_places_entries_without_overlap_and_respects_padding() {
        let mut a = Atlas {
            width: DEFAULT_W,
            height: DEFAULT_H,
            pixels: Vec::new(),
            shelves: Vec::new(),
            items: Vec::new(),
            dirty: false,
            tex_id: 0,
            upload_count: 0,
            dropped: 0,
            want_grow: false,
        };
        ensure_buffer(&mut a).expect("a 1024 x 1024 buffer");
        let p = pack_rect(&mut a, 10, 10).expect("room");
        let q = pack_rect(&mut a, 10, 10).expect("room");
        assert!(p != q);
        assert!(q.0 >= p.0 + 10 + PAD || q.1 >= p.1 + 10 + PAD);
    }
}
