//! engine/src/gpu_scene.zig at stzlib 9f08c4dec, part J of GPU-SPLIT-01: the 2D display list (GR2b) and its TWO
//! renderers. A scene is a painter-ordered list of shape and text commands in PIXEL space (y down, as SVG and a screen
//! are). From that one list `to_svg` writes vector text with no device, and `to_pixels` / `to_png` tessellate it to
//! triangles, draw them through part I's render pass machine in ONE pass, and read back. Neither backend owns the
//! geometry, so they cannot disagree about where anything sits; text goes through part C's pipeline on both sides
//! (one layout, then the glyph outlines for SVG and the glyph atlas for the GPU).
//!
//! The Zig's choices, kept: a circle's segment count comes from an error bound (the chord sagitta never passes
//! MAX_SAGITTA, 0.15 px); a polygon fills by ear clipping, forcing the most convex corner when no ear is left; strokes
//! are round-joined and round-capped on both backends (a disc at every vertex); the vertex buffers are RETAINED and
//! rebuilt only when the list changes (`build_count`, `vertex_uploads` let a guard prove it); draw segments keep
//! painter order across shapes, text and images.
//!
//! The Zig's file-level state (the scene list, its hook flag, the three pipeline pairs) is one static Mutex here, and
//! the count of forced ears an atomic. A function of this file holds the lock while it calls part I's render pass
//! machine, part C's text pipeline and atlas, part B's PNG encoder and the core, none of which calls back into this
//! file; the device-close hook takes only this lock (and then the atlas's).
//!
//! Differences from the Zig column:
//! * a number of the SVG is written whole: the Zig writes each through a 32-byte buffer, and a number whose text
//!   passes 32 bytes (29 digits before the point) fails the whole document, which its bridge answers as the empty
//!   text. Every number is otherwise written as the Zig writes it (`zig_decimal`: the shortest digits, rounded half
//!   up to three places, then the trailing zeros and point dropped);
//! * a scene made in a freed scene's slot keeps nothing of it: the Zig keeps the freed scene's pick tag, view,
//!   vertex-upload count and the gauges of what its last build and render could not draw;
//! * a closing device forgets the image pipelines and the images' textures with the other device objects: the Zig
//!   forgets the shape and text pipelines only and keeps each image's texture id, so once a device is opened again
//!   every image draw is refused. A scene holding an image texture is rebuilt at its next render for that;
//! * where the Zig stops the host -- a scene or view size, a mesh colour channel or index that @intFromFloat cannot
//!   convert, an image whose byte count overflows, a target size that overflows, a text the text pipeline refuses
//!   (gpu_text.rs, gpu_atlas.rs) -- the call is refused, and nothing is kept: a size is converted before a slot is
//!   taken or a field is written, and an SVG's text drops are counted only once the document is whole;
//! * `pointInTri`, which no code of the Zig calls, is not carried.

use crate::gpu::*;
use crate::gpu_atlas::{self as atlas, AtlasError};
use crate::gpu_render as render;
use crate::gpu_text::{self as gtext, TextError};
use crate::png_encode;
use std::f32::consts::TAU as TAU_F32;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_u32, f32_of, f64_of_u64, f64_of_usize};
use stz_zmath::{ZigMath, ZigMath32};

/// Max chord sagitta for curve tessellation, in pixels: the parity band for circles between the SVG (<circle>, exact)
/// and GPU (polygon) backends.
pub const MAX_SAGITTA: f64 = 0.15;

// ---------------------------------------------------------------- WGSL

const WGSL_SHAPE: &str = concat!(
    "struct VSOut { @builtin(position) pos: vec4<f32>, @location(0) col: vec4<f32> }\n",
    "@vertex\n",
    "fn vmain(@location(0) pos: vec2<f32>, @location(1) col: vec4<f32>) -> VSOut {\n",
    "  var o: VSOut;\n",
    "  o.pos = vec4<f32>(pos, 0.0, 1.0);\n",
    "  o.col = col;\n",
    "  return o;\n",
    "}\n",
    "@fragment\n",
    "fn fmain(in: VSOut) -> @location(0) vec4<f32> { return in.col; }",
);

/// Glyph quads: the atlas holds coverage in ALPHA with white rgb, so one atlas serves every text colour.
const WGSL_TEXT: &str = concat!(
    "struct VSOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) col: vec4<f32> }\n",
    "@vertex\n",
    "fn vmain(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) col: vec4<f32>) -> VSOut {\n",
    "  var o: VSOut;\n",
    "  o.pos = vec4<f32>(pos, 0.0, 1.0);\n",
    "  o.uv = uv;\n",
    "  o.col = col;\n",
    "  return o;\n",
    "}\n",
    "@group(0) @binding(0) var tex: texture_2d<f32>;\n",
    "@group(0) @binding(1) var smp: sampler;\n",
    "@fragment\n",
    "fn fmain(in: VSOut) -> @location(0) vec4<f32> {\n",
    "  let cov = textureSample(tex, smp, in.uv).a;\n",
    "  return vec4<f32>(in.col.rgb, in.col.a * cov);\n",
    "}",
);

/// An IMAGE quad: the text vertex format, but the sample IS the colour and the vertex colour a tint.
const WGSL_IMAGE: &str = concat!(
    "struct VSOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) col: vec4<f32> }\n",
    "@vertex\n",
    "fn vmain(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) col: vec4<f32>) -> VSOut {\n",
    "  var o: VSOut;\n",
    "  o.pos = vec4<f32>(pos, 0.0, 1.0);\n",
    "  o.uv = uv;\n",
    "  o.col = col;\n",
    "  return o;\n",
    "}\n",
    "@group(0) @binding(0) var tex: texture_2d<f32>;\n",
    "@group(0) @binding(1) var smp: sampler;\n",
    "@fragment\n",
    "fn fmain(in: VSOut) -> @location(0) vec4<f32> {\n",
    "  return textureSample(tex, smp, in.uv) * in.col;\n",
    "}",
);

// ---------------------------------------------------------------- number conversions

/// A u32 as f32, rounded to nearest: @floatFromInt (the u32 is exact in f64, so the one rounding is f32_of's).
fn f32_of_u32(v: u32) -> f32 {
    f32_of(f64::from(v))
}

fn f32_of_i32(v: i32) -> f32 {
    f32_of(f64::from(v))
}

fn f32_of_usize(v: usize) -> f32 {
    f32_of(f64_of_usize(v))
}

/// A u32 as a size (every u32 is one here).
fn us(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// A count as the u32 the Zig @intCasts it to; past u32 the Zig stops the host, and the call is refused.
fn count_u32(n: usize, what: &str) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| format!("{what} is {n}, past a 32-bit count (the Zig's @intCast stops the host there)"))
}

// ---------------------------------------------------------------- commands

#[derive(Clone, Copy)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Rgba {
    /// 0xRRGGBBAA to four channels 0 to 1, each its byte over 255 in f32.
    fn unpack(v: u32) -> Rgba {
        let ch = |shift: u32| f32::from(u8::try_from((v >> shift) & 0xff).unwrap_or(0)) / 255.0;
        Rgba { r: ch(24), g: ch(16), b: ch(8), a: ch(0) }
    }
}

enum Cmd {
    Rect { x: f32, y: f32, w: f32, h: f32, c0: u32, c1: u32, gradient: bool, vertical: bool },
    Circle { cx: f32, cy: f32, r: f32, col: u32 },
    /// a line is a 2-point stroke
    Stroke { pts: Vec<f32>, width: f32, col: u32 },
    Polygon { pts: Vec<f32>, col: u32 },
    /// `vertical` is the writing mode; `justify_to` the width the line fills, 0 for its natural width
    Text { font: i64, text: Vec<u8>, x: f32, y: f32, size: f32, col: u32, vertical: bool, justify_to: f32 },
    /// a grid of samples, its texture made at build time and retained on the command
    Image { x: f32, y: f32, w: f32, h: f32, iw: u32, ih: u32, rgba: Vec<u8>, tex: i64, col: u32 },
    /// already-tessellated triangles: x, y, r, g, b, a per vertex (pixel space, 0..255 channels), then indices
    Mesh { verts: Vec<f32>, idx: Vec<u32> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SegKind {
    Shape,
    Text,
    Image,
}

impl Cmd {
    fn seg_kind(&self) -> SegKind {
        match self {
            Cmd::Text { .. } => SegKind::Text,
            Cmd::Image { .. } => SegKind::Image,
            _ => SegKind::Shape,
        }
    }
}

/// `tex` is 0 for shape and text segments; an image segment names its own texture.
#[derive(Clone, Copy)]
struct Seg {
    kind: SegKind,
    first: u32,
    count: u32,
    tex: i64,
}

/// What a consumer of the document binds to: an element's name and its space-separated classes.
struct Ident {
    name: Vec<u8>,
    cls: Vec<u8>,
}

struct SceneSlot {
    w: u32,
    h: u32,
    clear: u32,
    cmds: Vec<Cmd>,
    /// one pick tag per command, inherited from cur_tag as commands are appended
    tags: Vec<i64>,
    cur_tag: i64,
    idents: Vec<Ident>,
    /// one 1-based index into `idents` per command; 0 is no identity
    names: Vec<u32>,
    cur_name: u32,
    /// the view: the rectangle of the scene a render covers; a zero width is the whole scene
    vx: f32,
    vy: f32,
    vw: u32,
    vh: u32,
    dirty: bool,
    shape_verts: Vec<f32>,
    text_verts: Vec<f32>,
    text_dropped: u32,
    glyphs_dropped: u32,
    draws_refused_shape: u32,
    draws_refused_text: u32,
    segs: Vec<Seg>,
    build_count: u64,
    vbuf_shape: i64,
    vbuf_text: i64,
    target: i64,
    /// a target somebody else owns (a swapchain frame), for the length of one draw
    ext_target: i64,
    ext_tfmt: i32,
    /// an overlay pass keeps what the target holds
    ext_over: bool,
    /// the build generation sitting in the vertex buffers
    uploaded_build: u64,
    vertex_uploads: u64,
    generation: u32,
    live: bool,
}

impl SceneSlot {
    fn fresh(generation: u32) -> SceneSlot {
        SceneSlot {
            w: 0,
            h: 0,
            clear: 0,
            cmds: Vec::new(),
            tags: Vec::new(),
            cur_tag: 0,
            idents: Vec::new(),
            names: Vec::new(),
            cur_name: 0,
            vx: 0.0,
            vy: 0.0,
            vw: 0,
            vh: 0,
            dirty: true,
            shape_verts: Vec::new(),
            text_verts: Vec::new(),
            text_dropped: 0,
            glyphs_dropped: 0,
            draws_refused_shape: 0,
            draws_refused_text: 0,
            segs: Vec::new(),
            build_count: 0,
            vbuf_shape: 0,
            vbuf_text: 0,
            target: 0,
            ext_target: 0,
            ext_tfmt: 0,
            ext_over: false,
            uploaded_build: 0,
            vertex_uploads: 0,
            generation,
            live: false,
        }
    }
}

/// One pipeline per target format (0 RGBA8 offscreen, 1 BGRA8 swapchain), per kind.
struct Pipes {
    shape: [i64; 2],
    text: [i64; 2],
    image: [i64; 2],
}

struct Scenes {
    slots: Vec<SceneSlot>,
    hooked: bool,
    pipes: Pipes,
}

static SCENES: Mutex<Scenes> =
    Mutex::new(Scenes { slots: Vec::new(), hooked: false, pipes: Pipes { shape: [0; 2], text: [0; 2], image: [0; 2] } });

/// How many corners the last triangulation had to force: 0 for every ordinary polygon.
static FORCED_EARS: AtomicU32 = AtomicU32::new(0);

fn scenes() -> MutexGuard<'static, Scenes> {
    SCENES.lock().unwrap_or_else(|p| p.into_inner())
}

fn make_id(slot: usize, generation: u32) -> i64 {
    (i64::from(generation) << 32) | i64::try_from(slot + 1).expect("fewer than 2^32 scenes")
}

fn slot_of(g: &Scenes, id: i64) -> Option<usize> {
    let idx = id & 0xffff_ffff;
    let slot = usize::try_from(idx).ok()?.checked_sub(1)?;
    if slot >= g.slots.len() {
        return None;
    }
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    let s = &g.slots[slot];
    if !s.live || s.generation != generation { None } else { Some(slot) }
}

fn free_cmd_payloads(s: &mut SceneSlot) {
    for cmd in &s.cmds {
        if let Cmd::Image { tex, .. } = cmd
            && *tex != 0
        {
            let _ = stz_gpu_texture_free(*tex);
        }
    }
    s.cmds.clear();
    s.tags.clear();
    s.idents.clear();
    s.names.clear();
    // the identity is per-command state, so it goes when the commands do
    s.cur_name = 0;
}

/// The device is going away: its objects are gone with it, so forget their ids (the next render makes new ones).
fn forget_device_objects() {
    {
        let mut g = scenes();
        g.pipes = Pipes { shape: [0; 2], text: [0; 2], image: [0; 2] };
        for s in g.slots.iter_mut().filter(|s| s.live) {
            s.vbuf_shape = 0;
            s.vbuf_text = 0;
            s.target = 0;
            s.ext_target = 0;
            let mut had_texture = false;
            for cmd in &mut s.cmds {
                if let Cmd::Image { tex, .. } = cmd
                    && *tex != 0
                {
                    *tex = 0;
                    had_texture = true;
                }
            }
            if had_texture {
                s.dirty = true;
            }
        }
    }
    atlas::forget_texture();
}

/// stzenginegpuscenenew(nW, nH): a scene of w x h pixels (1 to 16384 each, a fraction cut toward zero); 0 for a size
/// outside.
pub fn scene_new(w: f64, h: f64) -> Result<i64, String> {
    let mut g = scenes();
    if !g.hooked {
        register_device_close_hook(forget_device_objects);
        g.hooked = true;
    }
    if w < 1.0 || h < 1.0 || w > 16384.0 || h > 16384.0 {
        return Ok(0);
    }
    let wu = cut_u32(w, "the width")?;
    let hu = cut_u32(h, "the height")?;
    let slot = match g.slots.iter().position(|s| !s.live) {
        Some(i) => i,
        None => {
            g.slots.push(SceneSlot::fresh(1));
            g.slots.len() - 1
        }
    };
    let generation = g.slots[slot].generation;
    let mut s = SceneSlot::fresh(generation);
    s.w = wu;
    s.h = hu;
    s.live = true;
    g.slots[slot] = s;
    Ok(make_id(slot, generation))
}

/// stzenginegpuscenefree(nId): release the scene, its commands and its device objects; STALE for an id not live.
pub fn scene_free(id: i64) -> i32 {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    let s = &mut g.slots[slot];
    free_cmd_payloads(s);
    for b in [s.vbuf_shape, s.vbuf_text] {
        if b != 0 {
            let _ = stz_gpu_buffer_free(b);
        }
    }
    if s.target != 0 {
        let _ = stz_gpu_texture_free(s.target);
    }
    let generation = s.generation.wrapping_add(1);
    *s = SceneSlot::fresh(generation);
    OK
}

fn push(id: i64, cmd: Cmd) -> i32 {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    let s = &mut g.slots[slot];
    s.cmds.push(cmd);
    s.tags.push(s.cur_tag);
    s.names.push(s.cur_name);
    s.dirty = true;
    OK
}

/// stzenginegpuscenesetpicktag(nId, nTag): everything drawn from now on belongs to the tag; 0 is no identity.
pub fn set_pick_tag(id: i64, tag: i64) -> i32 {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    g.slots[slot].cur_tag = tag;
    OK
}

fn ident_char_ok(c: u8, allow_space: bool) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.' || (allow_space && c == b' ')
}

/// stzenginegpuscenesetsvgident(nId, cName, cClasses): everything drawn from now on is ONE document element. Both empty
/// clears it. REFUSED rather than escaped (BAD_ARG): a name begins with a letter or an underscore and holds letters,
/// digits, `_`, `-` and `.`; the classes the same and spaces.
pub fn set_svg_ident(id: i64, name: &[u8], cls: &[u8]) -> i32 {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    let s = &mut g.slots[slot];
    if name.is_empty() && cls.is_empty() {
        s.cur_name = 0;
        return OK;
    }
    if let Some(&c0) = name.first() {
        if !c0.is_ascii_alphabetic() && c0 != b'_' {
            return BAD_ARG;
        }
        if !name.iter().all(|&c| ident_char_ok(c, false)) {
            return BAD_ARG;
        }
    }
    if !cls.iter().all(|&c| ident_char_ok(c, true)) {
        return BAD_ARG;
    }
    s.idents.push(Ident { name: name.to_vec(), cls: cls.to_vec() });
    s.cur_name = u32::try_from(s.idents.len()).unwrap_or(u32::MAX);
    OK
}

/// stzenginegpuscenepick(nId, nX, nY, nTol): the tag of the TOPMOST command covering the point, 0 for bare paper (and
/// for an id not live). Commands of tag 0 are never picked; `tol` widens thin geometry.
pub fn pick(id: i64, x: f64, y: f64, tol: f64) -> i64 {
    let g = scenes();
    let Some(slot) = slot_of(&g, id) else { return 0 };
    let s = &g.slots[slot];
    let px = f32_of(x);
    let py = f32_of(y);
    let pt = f32_of(if tol > 0.0 { tol } else { 0.0 });
    for i in (0..s.cmds.len()).rev() {
        if i >= s.tags.len() {
            continue;
        }
        let tag = s.tags[i];
        if tag == 0 {
            continue;
        }
        if hits(&s.cmds[i], px, py, pt) {
            return tag;
        }
    }
    0
}

fn hits(cmd: &Cmd, px: f32, py: f32, tol: f32) -> bool {
    match cmd {
        Cmd::Rect { x, y, w, h, .. } | Cmd::Image { x, y, w, h, .. } => {
            px >= *x - tol && px <= *x + *w + tol && py >= *y - tol && py <= *y + *h + tol
        }
        Cmd::Circle { cx, cy, r, .. } => {
            let dx = px - *cx;
            let dy = py - *cy;
            let rr = *r + tol;
            dx * dx + dy * dy <= rr * rr
        }
        Cmd::Stroke { pts, width, .. } => {
            // within half the stroke's own width of any segment, plus the tolerance
            let half = *width * 0.5 + tol;
            let mut k = 0;
            while k + 3 < pts.len() {
                if dist_to_seg(px, py, pts[k], pts[k + 1], pts[k + 2], pts[k + 3]) <= half {
                    return true;
                }
                k += 2;
            }
            false
        }
        Cmd::Polygon { pts, .. } => in_poly(pts, px, py) || near_outline(pts, px, py, tol),
        Cmd::Text { text, x, y, size, .. } => {
            // the baseline box, approximated by the size
            let w = f32_of_usize(text.len()) * *size * 0.6;
            px >= *x - tol && px <= *x + w + tol && py >= *y - *size - tol && py <= *y + *size * 0.3 + tol
        }
        Cmd::Mesh { verts, .. } => {
            let mut k = 0;
            while k + 1 < verts.len() {
                let dx = px - verts[k];
                let dy = py - verts[k + 1];
                if dx * dx + dy * dy <= (tol + 2.0) * (tol + 2.0) {
                    return true;
                }
                k += 6;
            }
            false
        }
    }
}

fn dist_to_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len2 = vx * vx + vy * vy;
    let mut tt: f32 = 0.0;
    if len2 > 0.000_001 {
        tt = (wx * vx + wy * vy) / len2;
        if tt < 0.0 {
            tt = 0.0;
        }
        if tt > 1.0 {
            tt = 1.0;
        }
    }
    let cx = ax + vx * tt;
    let cy = ay + vy * tt;
    let dx = px - cx;
    let dy = py - cy;
    (dx * dx + dy * dy).sqrt()
}

fn in_poly(pts: &[f32], px: f32, py: f32) -> bool {
    let n = pts.len() / 2;
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = pts[i * 2];
        let yi = pts[i * 2 + 1];
        let xj = pts[j * 2];
        let yj = pts[j * 2 + 1];
        if (yi > py) != (yj > py) {
            let xint = (xj - xi) * (py - yi) / (yj - yi) + xi;
            if px < xint {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn near_outline(pts: &[f32], px: f32, py: f32, tol: f32) -> bool {
    if tol <= 0.0 {
        return false;
    }
    let n = pts.len() / 2;
    if n < 2 {
        return false;
    }
    for i in 0..n {
        let j = (i + 1) % n;
        if dist_to_seg(px, py, pts[i * 2], pts[i * 2 + 1], pts[j * 2], pts[j * 2 + 1]) <= tol {
            return true;
        }
    }
    false
}

/// stzenginegpusceneclear(nId, nRGBA): the background colour, packed 0xRRGGBBAA.
pub fn scene_clear(id: i64, col: u32) -> i32 {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    g.slots[slot].clear = col;
    g.slots[slot].dirty = true;
    OK
}

fn resize_slot(s: &mut SceneSlot, w: u32, h: u32) -> i32 {
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return BAD_ARG;
    }
    if s.w == w && s.h == h {
        return OK;
    }
    s.w = w;
    s.h = h;
    s.dirty = true; // extents changed: clipping and the clear quad follow
    OK
}

/// stzenginegpusceneresize(nId, nW, nH): the scene's extents, 1 to 16384 each (BAD_ARG outside); the same size costs
/// nothing.
pub fn scene_resize(id: i64, w: u32, h: u32) -> i32 {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    resize_slot(&mut g.slots[slot], w, h)
}

/// stzenginegpuscenereset(nId): empty the display list (what each command owns freed), keeping the background colour
/// and the GPU buffers.
pub fn scene_reset(id: i64) -> i32 {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    let s = &mut g.slots[slot];
    free_cmd_payloads(s);
    s.dirty = true;
    OK
}

pub fn scene_rect(id: i64, x: f64, y: f64, w: f64, h: f64, col: u32) -> i32 {
    if w <= 0.0 || h <= 0.0 {
        return BAD_ARG;
    }
    push(
        id,
        Cmd::Rect { x: f32_of(x), y: f32_of(y), w: f32_of(w), h: f32_of(h), c0: col, c1: col, gradient: false, vertical: false },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn scene_rect_gradient(id: i64, x: f64, y: f64, w: f64, h: f64, c0: u32, c1: u32, vertical: bool) -> i32 {
    if w <= 0.0 || h <= 0.0 {
        return BAD_ARG;
    }
    push(id, Cmd::Rect { x: f32_of(x), y: f32_of(y), w: f32_of(w), h: f32_of(h), c0, c1, gradient: true, vertical })
}

pub fn scene_circle(id: i64, cx: f64, cy: f64, r: f64, col: u32) -> i32 {
    if r <= 0.0 {
        return BAD_ARG;
    }
    push(id, Cmd::Circle { cx: f32_of(cx), cy: f32_of(cy), r: f32_of(r), col })
}

/// A circle's OUTLINE, on the same circle_segments bound as the fill, CLOSED by repeating the first vertex.
pub fn scene_circle_stroke(id: i64, cx: f64, cy: f64, r: f64, width: f64, col: u32) -> i32 {
    if r <= 0.0 || width <= 0.0 {
        return BAD_ARG;
    }
    let segs = circle_segments(r);
    if segs < 3 {
        return BAD_ARG;
    }
    let n = us(segs);
    let mut pts = vec![0.0_f32; (n + 1) * 2];
    let fr = f32_of(r);
    let fx = f32_of(cx);
    let fy = f32_of(cy);
    for i in 0..=n {
        let t = TAU_F32 * f32_of_usize(i % n) / f32_of_u32(segs);
        pts[i * 2] = fx + fr * t.zcos();
        pts[i * 2 + 1] = fy + fr * t.zsin();
    }
    push(id, Cmd::Stroke { pts, width: f32_of(width), col })
}

/// An ELLIPSE, filled: a polygon of circle_segments(max(rx, ry)) points, so the two tiers agree by construction.
pub fn scene_ellipse(id: i64, cx: f64, cy: f64, rx: f64, ry: f64, col: u32) -> i32 {
    if rx <= 0.0 || ry <= 0.0 {
        return BAD_ARG;
    }
    let segs = circle_segments(rx.max(ry));
    if segs < 3 {
        return BAD_ARG;
    }
    let n = us(segs);
    let mut pts = vec![0.0_f64; n * 2];
    for i in 0..n {
        let t = TAU * f64_of_usize(i) / f64::from(segs);
        pts[i * 2] = cx + rx * t.zcos();
        pts[i * 2 + 1] = cy + ry * t.zsin();
    }
    scene_polygon(id, &pts, col)
}

/// The 36 points of a ROUNDED rectangle, clockwise from the top-left corner: 9 per corner (8 segments), the radius
/// clamped to half the shorter side.
fn round_rect_points(x: f64, y: f64, w: f64, h: f64, r: f64) -> [f64; 72] {
    let rr = r.min(w.min(h) / 2.0);
    let per: usize = 8;
    let mut out = [0.0_f64; 72];
    let mut n = 0;
    let cx = [x + rr, x + w - rr, x + w - rr, x + rr];
    let cy = [y + rr, y + rr, y + h - rr, y + h - rr];
    let a0 = [PI, -PI / 2.0, 0.0, PI / 2.0];
    for c in 0..4 {
        for i in 0..=per {
            let t = a0[c] + FRAC_PI_2 * f64_of_usize(i) / f64_of_usize(per);
            out[n] = cx[c] + rr * t.zcos();
            out[n + 1] = cy[c] + rr * t.zsin();
            n += 2;
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn scene_round_rect(id: i64, x: f64, y: f64, w: f64, h: f64, r: f64, col: u32) -> i32 {
    if w <= 0.0 || h <= 0.0 || r < 0.0 {
        return BAD_ARG;
    }
    let pts = round_rect_points(x, y, w, h, r);
    scene_polygon(id, &pts, col)
}

#[allow(clippy::too_many_arguments)]
pub fn scene_round_rect_stroke(id: i64, x: f64, y: f64, w: f64, h: f64, r: f64, width: f64, col: u32) -> i32 {
    if w <= 0.0 || h <= 0.0 || r < 0.0 || width <= 0.0 {
        return BAD_ARG;
    }
    let pts = round_rect_points(x, y, w, h, r);
    let mut out: Vec<f32> = pts.iter().map(|&v| f32_of(v)).collect();
    // close the ring so the seam joins
    out.push(f32_of(pts[0]));
    out.push(f32_of(pts[1]));
    push(id, Cmd::Stroke { pts: out, width: f32_of(width), col })
}

/// An ellipse's OUTLINE, on the same tessellation as the fill, closed.
#[allow(clippy::too_many_arguments)]
pub fn scene_ellipse_stroke(id: i64, cx: f64, cy: f64, rx: f64, ry: f64, width: f64, col: u32) -> i32 {
    if rx <= 0.0 || ry <= 0.0 || width <= 0.0 {
        return BAD_ARG;
    }
    let segs = circle_segments(rx.max(ry));
    if segs < 3 {
        return BAD_ARG;
    }
    let n = us(segs);
    let mut pts = vec![0.0_f32; (n + 1) * 2];
    for i in 0..=n {
        let t = TAU * f64_of_usize(i % n) / f64::from(segs);
        pts[i * 2] = f32_of(cx + rx * t.zcos());
        pts[i * 2 + 1] = f32_of(cy + ry * t.zsin());
    }
    push(id, Cmd::Stroke { pts, width: f32_of(width), col })
}

/// pts: flat [x0, y0, x1, y1, ...], at least 2 points. A 2-point stroke IS a line.
pub fn scene_stroke(id: i64, pts: &[f64], width: f64, col: u32) -> i32 {
    if pts.len() < 4 || pts.len() % 2 != 0 || width <= 0.0 {
        return BAD_ARG;
    }
    let copy: Vec<f32> = pts.iter().map(|&v| f32_of(v)).collect();
    push(id, Cmd::Stroke { pts: copy, width: f32_of(width), col })
}

/// pts: flat, at least 3 points.
pub fn scene_polygon(id: i64, pts: &[f64], col: u32) -> i32 {
    if pts.len() < 6 || pts.len() % 2 != 0 {
        return BAD_ARG;
    }
    let copy: Vec<f32> = pts.iter().map(|&v| f32_of(v)).collect();
    push(id, Cmd::Polygon { pts: copy, col })
}

/// Already-tessellated triangles, validated at the door: at least one triangle, whole vertices and triangles, every
/// index inside the vertices.
pub fn scene_mesh(id: i64, verts: &[f32], idx: &[u32]) -> Result<i32, String> {
    if verts.len() < 18 || verts.len() % 6 != 0 {
        return Ok(BAD_ARG);
    }
    if idx.len() < 3 || idx.len() % 3 != 0 {
        return Ok(BAD_ARG);
    }
    let nverts = count_u32(verts.len() / 6, "the vertex count")?;
    if idx.iter().any(|&i| i >= nverts) {
        return Ok(BAD_ARG);
    }
    Ok(push(id, Cmd::Mesh { verts: verts.to_vec(), idx: idx.to_vec() }))
}

/// A line of text: at least one byte, a size above 0. The font is read when the scene is drawn.
#[allow(clippy::too_many_arguments)]
pub fn scene_text_just(id: i64, font: i64, text: &[u8], x: f64, y: f64, size: f64, col: u32, vertical: bool, justify_to: f64) -> i32 {
    if text.is_empty() || size <= 0.0 {
        return BAD_ARG;
    }
    push(
        id,
        Cmd::Text {
            font,
            text: text.to_vec(),
            x: f32_of(x),
            y: f32_of(y),
            size: f32_of(size),
            col,
            vertical,
            justify_to: f32_of(justify_to),
        },
    )
}

/// stzenginegpuscenecommandcount(nId): the commands of the display list; -1 for an id not live.
pub fn command_count(id: i64) -> f64 {
    let g = scenes();
    slot_of(&g, id).map_or(-1.0, |slot| f64_of_usize(g.slots[slot].cmds.len()))
}

// ---------------------------------------------------------------- geometry

/// stzenginegpucirclesegments(nRadius): the segment count from the ERROR BOUND: the chord sagitta r (1 - cos(pi / n))
/// stays under MAX_SAGITTA, n from 12 to 512.
pub fn circle_segments(r: f64) -> u32 {
    if r <= MAX_SAGITTA {
        return 12;
    }
    let cosv = 1.0 - MAX_SAGITTA / r;
    // f64::max and min answer the number for a NaN operand, as Zig's @max and @min do
    let theta = 1.0_f64.min((-1.0_f64).max(cosv)).zacos();
    if theta <= 0.0 {
        return 512;
    }
    let n = (PI / theta).ceil();
    cut_u32(512.0_f64.min(12.0_f64.max(n)), "the segment count").unwrap_or(512)
}

fn cross3(ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

/// STRICTLY inside, boundary excluded: a ring with a hole bridged into it touches itself on purpose.
#[allow(clippy::too_many_arguments)]
fn strictly_in_tri(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> bool {
    let d1 = cross3(ax, ay, bx, by, px, py);
    let d2 = cross3(bx, by, cx, cy, px, py);
    let d3 = cross3(cx, cy, ax, ay, px, py);
    (d1 > 0.0 && d2 > 0.0 && d3 > 0.0) || (d1 < 0.0 && d2 < 0.0 && d3 < 0.0)
}

/// How many corners the last triangulation had to force.
pub fn forced_ears() -> u32 {
    FORCED_EARS.load(Ordering::SeqCst)
}

fn remove_at(idx: &mut [u32], at: usize, m: usize) {
    let mut k = at;
    while k + 1 < m {
        idx[k] = idx[k + 1];
        k += 1;
    }
}

/// Ear clipping: n - 2 triangles for any outline (a collinear or duplicate vertex is dropped; with no ear left the
/// most convex corner is taken anyway, and counted).
fn ear_clip(pts: &[f32], out: &mut Vec<u32>) {
    let n = pts.len() / 2;
    FORCED_EARS.store(0, Ordering::SeqCst);
    if n < 3 {
        return;
    }
    let p = |i: u32, k: usize| pts[us(i) * 2 + k];
    let mut area: f64 = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        area += f64::from(pts[i * 2]) * f64::from(pts[j * 2 + 1]) - f64::from(pts[j * 2]) * f64::from(pts[i * 2 + 1]);
    }
    let mut idx: Vec<u32> = (0..n)
        .map(|i| {
            let k = if area < 0.0 { n - 1 - i } else { i };
            u32::try_from(k).expect("a polygon of fewer than 2^32 points")
        })
        .collect();
    let mut m = n;
    while m > 3 {
        let mut clipped = false;
        let mut i = 0;
        while i < m {
            let ia = idx[(i + m - 1) % m];
            let ib = idx[i];
            let ic = idx[(i + 1) % m];
            let (ax, ay, bx, by, cx, cy) = (p(ia, 0), p(ia, 1), p(ib, 0), p(ib, 1), p(ic, 0), p(ic, 1));
            let cr = cross3(ax, ay, bx, by, cx, cy);
            // a collinear or duplicate vertex is not a corner: dropped, which changes nothing about the polygon
            if cr.abs() < 1e-9 {
                remove_at(&mut idx, i, m);
                m -= 1;
                clipped = true;
                break;
            }
            if cr < 0.0 {
                i += 1;
                continue; // reflex
            }
            let mut is_ear = true;
            for &ip in &idx[..m] {
                if ip == ia || ip == ib || ip == ic {
                    continue;
                }
                if strictly_in_tri(p(ip, 0), p(ip, 1), ax, ay, bx, by, cx, cy) {
                    is_ear = false;
                    break;
                }
            }
            if !is_ear {
                i += 1;
                continue;
            }
            out.extend_from_slice(&[ia, ib, ic]);
            remove_at(&mut idx, i, m);
            m -= 1;
            clipped = true;
            break;
        }
        if !clipped {
            // no ear anywhere: the most convex corner is taken anyway, so the polygon is always covered
            let mut best: usize = 0;
            let mut best_cr = f32::NEG_INFINITY;
            for k in 0..m {
                let ia = idx[(k + m - 1) % m];
                let ib = idx[k];
                let ic = idx[(k + 1) % m];
                let cr = cross3(p(ia, 0), p(ia, 1), p(ib, 0), p(ib, 1), p(ic, 0), p(ic, 1));
                if cr > best_cr {
                    best_cr = cr;
                    best = k;
                }
            }
            let ia = idx[(best + m - 1) % m];
            let ib = idx[best];
            let ic = idx[(best + 1) % m];
            out.extend_from_slice(&[ia, ib, ic]);
            remove_at(&mut idx, best, m);
            m -= 1;
            FORCED_EARS.fetch_add(1, Ordering::SeqCst);
        }
    }
    if m == 3 {
        out.extend_from_slice(&[idx[0], idx[1], idx[2]]);
    }
}

// ---------------------------------------------------------------- tessellation

/// The projection IS the viewport: scene coordinates offset by the view's origin and scaled by its size.
struct Builder<'a> {
    shape: &'a mut Vec<f32>,
    text: &'a mut Vec<f32>,
    fw: f32,
    fh: f32,
    ox: f32,
    oy: f32,
}

impl Builder<'_> {
    fn ndc_x(&self, x: f32) -> f32 {
        (x - self.ox) / self.fw * 2.0 - 1.0
    }

    fn ndc_y(&self, y: f32) -> f32 {
        1.0 - (y - self.oy) / self.fh * 2.0
    }

    fn shape_vert(&mut self, x: f32, y: f32, c: Rgba) {
        let (nx, ny) = (self.ndc_x(x), self.ndc_y(y));
        self.shape.extend_from_slice(&[nx, ny, c.r, c.g, c.b, c.a]);
    }

    #[allow(clippy::too_many_arguments)]
    fn tri(&mut self, x0: f32, y0: f32, c0: Rgba, x1: f32, y1: f32, c1: Rgba, x2: f32, y2: f32, c2: Rgba) {
        self.shape_vert(x0, y0, c0);
        self.shape_vert(x1, y1, c1);
        self.shape_vert(x2, y2, c2);
    }

    #[allow(clippy::too_many_arguments)]
    fn quad(&mut self, x0: f32, y0: f32, c0: Rgba, x1: f32, y1: f32, c1: Rgba, x2: f32, y2: f32, c2: Rgba, x3: f32, y3: f32, c3: Rgba) {
        self.tri(x0, y0, c0, x1, y1, c1, x2, y2, c2);
        self.tri(x0, y0, c0, x2, y2, c2, x3, y3, c3);
    }

    fn disc(&mut self, cx: f32, cy: f32, r: f32, c: Rgba) {
        let n = circle_segments(f64::from(r));
        for i in 0..n {
            let a0 = f32_of_u32(i) / f32_of_u32(n) * TAU_F32;
            let a1 = f32_of_u32(i + 1) / f32_of_u32(n) * TAU_F32;
            self.tri(cx, cy, c, cx + r * a0.zcos(), cy + r * a0.zsin(), c, cx + r * a1.zcos(), cy + r * a1.zsin(), c);
        }
    }

    fn text_vert(&mut self, x: f32, y: f32, u: f32, v: f32, c: Rgba) {
        let (nx, ny) = (self.ndc_x(x), self.ndc_y(y));
        self.text.extend_from_slice(&[nx, ny, u, v, c.r, c.g, c.b, c.a]);
    }

    /// The vertices so far of the buffer a segment kind draws from.
    fn len_of(&self, kind: SegKind) -> Result<u32, String> {
        if kind == SegKind::Shape {
            count_u32(self.shape.len() / 6, "the shape vertex count")
        } else {
            count_u32(self.text.len() / 8, "the text vertex count")
        }
    }
}

/// A refusal of the text pipeline is where the Zig stops the host.
fn text_refusal(e: &TextError) -> Option<String> {
    if let TextError::Refused(m) = e { Some(m.clone()) } else { None }
}

fn atlas_refusal(e: &AtlasError) -> Option<String> {
    match e {
        AtlasError::Refused(m) => Some(m.clone()),
        AtlasError::Text(t) => text_refusal(t),
        _ => None,
    }
}

/// Tessellate, and if the glyph atlas ran out of room, GROW IT AND DO IT AGAIN (at most 4 attempts, and never past the
/// atlas's ceiling, where the glyphs still left out are counted).
fn build(s: &mut SceneSlot) -> Result<(), String> {
    if !s.dirty {
        return Ok(());
    }
    for _attempt in 0..4 {
        atlas::clear_dropped(); // the gauge describes THIS attempt's result
        build_once(s)?;
        if atlas::dropped_count() == 0 {
            return Ok(());
        }
        let w_before = atlas::atlas_width();
        atlas::grow_if_wanted();
        if atlas::atlas_width() == w_before {
            return Ok(()); // at the ceiling; drops counted
        }
        s.dirty = true; // the larger atlas needs a fresh tessellation
    }
    Ok(())
}

fn build_once(s: &mut SceneSlot) -> Result<(), String> {
    // GAUGES, not running totals: they describe THIS build
    s.text_dropped = 0;
    s.glyphs_dropped = 0;
    s.shape_verts.clear();
    s.text_verts.clear();
    s.segs.clear();

    let bvw = if s.vw > 0 { s.vw } else { s.w };
    let bvh = if s.vh > 0 { s.vh } else { s.h };
    let SceneSlot { cmds, shape_verts, text_verts, segs, text_dropped, glyphs_dropped, vx, vy, .. } = &mut *s;
    let mut b = Builder { shape: shape_verts, text: text_verts, fw: f32_of_u32(bvw), fh: f32_of_u32(bvh), ox: *vx, oy: *vy };
    let mut cur_kind: Option<SegKind> = None;
    let mut seg_first: u32 = 0;

    for cmd in cmds.iter_mut() {
        // an IMAGE shares the TEXT vertex format and buffer, never its segment
        let kind = cmd.seg_kind();
        let cur_len = b.len_of(kind)?;
        if cur_kind != Some(kind) {
            if let Some(ck) = cur_kind {
                let prev_len = b.len_of(ck)?;
                if prev_len > seg_first {
                    segs.push(Seg { kind: ck, first: seg_first, count: prev_len - seg_first, tex: 0 });
                }
            }
            cur_kind = Some(kind);
            seg_first = cur_len;
        }

        match cmd {
            Cmd::Rect { x, y, w, h, c0, c1, gradient, vertical } => {
                let a = Rgba::unpack(*c0);
                let c2 = Rgba::unpack(*c1);
                // gradient corners: c0 -> c1 along x (or y when vertical)
                let tl = a;
                let tr = if *gradient && !*vertical { c2 } else { a };
                let br = if *gradient { c2 } else { a };
                let bl = if *gradient && *vertical { c2 } else { a };
                let (x, y, w, h) = (*x, *y, *w, *h);
                b.quad(x, y, tl, x + w, y, tr, x + w, y + h, br, x, y + h, bl);
            }
            Cmd::Circle { cx, cy, r, col } => b.disc(*cx, *cy, *r, Rgba::unpack(*col)),
            Cmd::Stroke { pts, width, col } => {
                let col = Rgba::unpack(*col);
                let hw = *width * 0.5;
                let np = pts.len() / 2;
                for i in 0..np.saturating_sub(1) {
                    let x0 = pts[i * 2];
                    let y0 = pts[i * 2 + 1];
                    let x1 = pts[(i + 1) * 2];
                    let y1 = pts[(i + 1) * 2 + 1];
                    let dx = x1 - x0;
                    let dy = y1 - y0;
                    let len = (dx * dx + dy * dy).sqrt();
                    if len <= 0.0 {
                        continue;
                    }
                    let nx = -dy / len * hw;
                    let ny = dx / len * hw;
                    b.quad(x0 + nx, y0 + ny, col, x1 + nx, y1 + ny, col, x1 - nx, y1 - ny, col, x0 - nx, y0 - ny, col);
                }
                // round joins AND round caps: a disc at every vertex
                for i in 0..np {
                    b.disc(pts[i * 2], pts[i * 2 + 1], hw, col);
                }
            }
            Cmd::Mesh { verts, idx } => {
                // no tessellation to do: the index buffer is expanded, the shape pipeline drawing non-indexed
                let mut i = 0;
                while i + 2 < idx.len() {
                    for &vi in &idx[i..i + 3] {
                        let v = &verts[us(vi) * 6..];
                        let c = Rgba { r: v[2] / 255.0, g: v[3] / 255.0, b: v[4] / 255.0, a: v[5] / 255.0 };
                        b.shape_vert(v[0], v[1], c);
                    }
                    i += 3;
                }
            }
            Cmd::Polygon { pts, col } => {
                let col = Rgba::unpack(*col);
                let mut idx: Vec<u32> = Vec::new();
                ear_clip(pts, &mut idx);
                let p = |i: u32, k: usize| pts[us(i) * 2 + k];
                let mut i = 0;
                while i + 3 <= idx.len() {
                    let (a, c, d) = (idx[i], idx[i + 1], idx[i + 2]);
                    b.tri(p(a, 0), p(a, 1), col, p(c, 0), p(c, 1), col, p(d, 0), p(d, 1), col);
                    i += 3;
                }
            }
            Cmd::Image { x, y, w, h, iw, ih, rgba, tex, col } => {
                // the texture is made ONCE and kept on the command
                if *tex == 0 {
                    *tex = stz_gpu_texture_new(f64::from(*iw), f64::from(*ih), f64::from(TEX_LINEAR)).unwrap_or(0);
                    if *tex != 0 {
                        let _ = stz_gpu_texture_write(*tex, rgba);
                    }
                }
                let col = Rgba::unpack(*col);
                let (x0, y0, x1, y1) = (*x, *y, *x + *w, *y + *h);
                b.text_vert(x0, y0, 0.0, 0.0, col);
                b.text_vert(x1, y0, 1.0, 0.0, col);
                b.text_vert(x1, y1, 1.0, 1.0, col);
                b.text_vert(x0, y0, 0.0, 0.0, col);
                b.text_vert(x1, y1, 1.0, 1.0, col);
                b.text_vert(x0, y1, 0.0, 1.0, col);
                let now = b.len_of(SegKind::Image)?;
                segs.push(Seg { kind: SegKind::Image, first: seg_first, count: now - seg_first, tex: *tex });
                cur_kind = None; // nothing may merge with an image
                seg_first = now;
            }
            Cmd::Text { font, text, x, y, size, col, vertical, justify_to } => {
                let col = Rgba::unpack(*col);
                // COUNTED, not swallowed: a string the layout refuses is a number a guard can fail on
                let layout = if *justify_to > 0.0 {
                    gtext::text_layout_justified(*font, text, f64::from(*size), f64::from(*justify_to))
                } else {
                    gtext::text_layout_xt(*font, text, f64::from(*size), *vertical)
                };
                let layout = match layout {
                    Ok(l) => l,
                    Err(e) => {
                        if let Some(m) = text_refusal(&e) {
                            return Err(m);
                        }
                        *text_dropped += 1;
                        continue;
                    }
                };
                let aw = f32_of(atlas::atlas_width());
                let ah = f32_of(atlas::atlas_height());
                for gl in &layout.glyphs {
                    // gl.font, never the text's font: a fallback glyph rasterizes from the face that shaped it
                    let e = match atlas::glyph_entry(gl.font, gl.gid, f64::from(*size)) {
                        Ok(e) => e,
                        Err(err) => {
                            if let Some(m) = atlas_refusal(&err) {
                                return Err(m);
                            }
                            *glyphs_dropped += 1;
                            continue;
                        }
                    };
                    if e.w == 0 || e.h == 0 {
                        continue; // ink-free (space)
                    }
                    let px = *x + f32_of(gl.x);
                    let py = *y - f32_of(gl.y); // scene y is DOWN
                    let x0 = px + f32_of_i32(e.xoff);
                    let y0 = py + f32_of_i32(e.yoff);
                    let x1 = x0 + f32_of_u32(e.w);
                    let y1 = y0 + f32_of_u32(e.h);
                    let ua = f32_of_u32(e.x) / aw;
                    let va = f32_of_u32(e.y) / ah;
                    let ub = f32_of_u32(e.x + e.w) / aw;
                    let vb = f32_of_u32(e.y + e.h) / ah;
                    b.text_vert(x0, y0, ua, va, col);
                    b.text_vert(x1, y0, ub, va, col);
                    b.text_vert(x1, y1, ub, vb, col);
                    b.text_vert(x0, y0, ua, va, col);
                    b.text_vert(x1, y1, ub, vb, col);
                    b.text_vert(x0, y1, ua, vb, col);
                }
            }
        }
    }
    if let Some(ck) = cur_kind {
        let prev_len = b.len_of(ck)?;
        if prev_len > seg_first {
            segs.push(Seg { kind: ck, first: seg_first, count: prev_len - seg_first, tex: 0 });
        }
    }
    s.dirty = false;
    s.build_count += 1;
    Ok(())
}

/// stzenginegpuscenestats(nId), tessellating first when the list changed: [commands, shape verts, text verts, draw
/// segments, builds, uploads, strings dropped, glyphs dropped, shape draws refused, text draws refused]; None for an
/// id not live.
pub fn stats(id: i64) -> Result<Option<[f64; 10]>, String> {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return Ok(None) };
    let s = &mut g.slots[slot];
    build(s)?;
    Ok(Some([
        f64_of_usize(s.cmds.len()),
        f64_of_usize(s.shape_verts.len() / 6),
        f64_of_usize(s.text_verts.len() / 8),
        f64_of_usize(s.segs.len()),
        f64_of_u64(s.build_count),
        f64_of_u64(s.vertex_uploads),
        f64::from(s.text_dropped),
        f64::from(s.glyphs_dropped),
        f64::from(s.draws_refused_shape),
        f64::from(s.draws_refused_text),
    ]))
}

// ---------------------------------------------------------------- SVG

fn is_power_of_10(n: u64) -> bool {
    let mut n = n;
    while n != 0 {
        if n % 10 != 0 {
            return false;
        }
        n /= 10;
    }
    true
}

fn decimal_length(v: u64) -> usize {
    let mut n = 1;
    let mut x = v;
    while x >= 10 {
        x /= 10;
        n += 1;
    }
    n
}

/// The shortest decimal digits that read back as `v` (finite, not negative), as Zig's Ryu answers them: the digits
/// as an integer and the power of ten of the last one; (0, 0) for zero.
fn shortest_digits(v: f64) -> (u64, i32) {
    if v == 0.0 {
        return (0, 0);
    }
    // Rust's `{:e}` without a precision is the shortest round-trip representation, d.ddde<exp>
    let s = format!("{v:e}");
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let digits: String = mant.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let e: i32 = exp.parse().unwrap_or(0);
    let len = i32::try_from(digits.len()).unwrap_or(0);
    (digits.parse().unwrap_or(0), e - (len - 1))
}

/// Zig 0.15's `{d:.N}` of an f64 (std.fmt.float, decimal mode with a precision), with no buffer limit: the shortest
/// digits, rounded HALF UP at the N-th decimal (Zig's `round`, which rounds the shortest digits, not the exact value),
/// then written with exactly N decimals; "nan" and "inf" with their sign.
pub fn zig_decimal(v: f64, prec: usize) -> String {
    let sign = v.is_sign_negative();
    let mut buf: Vec<u8> = Vec::new();
    if sign {
        buf.push(b'-');
    }
    if v.is_nan() || v.is_infinite() {
        buf.extend_from_slice(if v.is_nan() { b"nan" } else { b"inf" });
        return String::from_utf8(buf).unwrap_or_default();
    }
    let (mut mant, mut exp) = shortest_digits(v.abs());

    // round(.decimal, prec)
    let olength = decimal_length(mant);
    let mut round_digit: usize = 0;
    if exp > 0 {
        round_digit = (olength - 1) + prec + usize::try_from(exp).unwrap_or(0);
    } else {
        let min_exp_required = usize::try_from(-exp).unwrap_or(0);
        if prec + olength > min_exp_required {
            round_digit = prec + olength - min_exp_required;
        }
    }
    if round_digit < olength {
        for _ in round_digit + 1..olength {
            mant /= 10;
            exp += 1;
        }
        if mant % 10 >= 5 {
            mant /= 10;
            mant += 1;
            exp += 1;
            // e.g. 9999 -> 10000
            if is_power_of_10(mant) {
                mant /= 10;
                exp += 1;
            }
        }
    }

    // formatDecimal
    let digits = mant.to_string().into_bytes();
    let olength = digits.len();
    let dp_offset = i64::from(exp) + i64::try_from(olength).unwrap_or(0);
    let cut = |buf: &mut Vec<u8>, dp_index: usize| {
        let written = buf.len() - dp_index;
        if prec > written {
            buf.resize(dp_index + prec, b'0');
        }
        buf.truncate(dp_index + prec - usize::from(prec == 0));
    };
    if dp_offset <= 0 {
        // 0.000001234
        buf.extend_from_slice(b"0.");
        let dp_index = buf.len();
        let zeros = usize::try_from(-dp_offset).unwrap_or(0);
        buf.resize(buf.len() + zeros, b'0');
        buf.extend_from_slice(&digits);
        cut(&mut buf, dp_index);
    } else {
        let dp = usize::try_from(dp_offset).unwrap_or(0);
        if dp >= olength {
            // 123456000
            buf.extend_from_slice(&digits);
            buf.resize(buf.len() + (dp - olength), b'0');
            if prec != 0 {
                buf.push(b'.');
                buf.resize(buf.len() + prec, b'0');
            }
        } else {
            // 12345.6789
            buf.extend_from_slice(&digits[..dp]);
            buf.push(b'.');
            let dp_index = buf.len();
            buf.extend_from_slice(&digits[dp..]);
            cut(&mut buf, dp_index);
        }
    }
    String::from_utf8(buf).unwrap_or_default()
}

/// `svgNum`: three decimals, then the trailing zeros and point dropped.
fn svg_num(out: &mut Vec<u8>, v: f64) {
    let s = zig_decimal(v, 3);
    let mut t: &str = &s;
    if t.contains('.') {
        t = t.trim_end_matches('0');
        t = t.strip_suffix('.').unwrap_or(t);
    }
    out.extend_from_slice(t.as_bytes());
}

/// ` attr="rgb(r,g,b)"`, and ` attr-opacity="a"` (three decimals) unless the alpha is 255.
fn svg_fill(out: &mut Vec<u8>, attr: &str, col: u32) {
    out.extend_from_slice(format!(" {attr}=\"rgb({},{},{})\"", (col >> 24) & 0xff, (col >> 16) & 0xff, (col >> 8) & 0xff).as_bytes());
    let a = col & 0xff;
    if a != 255 {
        out.extend_from_slice(format!(" {attr}-opacity=\"{}\"", zig_decimal(f64::from(a) / 255.0, 3)).as_bytes());
    }
}

fn svg_attr(out: &mut Vec<u8>, name: &str, v: f64) {
    out.push(b' ');
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b"=\"");
    svg_num(out, v);
    out.push(b'"');
}

fn svg_points(out: &mut Vec<u8>, pts: &[f32]) {
    let mut i = 0;
    while i + 1 < pts.len() {
        if i > 0 {
            out.push(b' ');
        }
        svg_num(out, f64::from(pts[i]));
        out.push(b',');
        svg_num(out, f64::from(pts[i + 1]));
        i += 2;
    }
}

/// Standard base64, padded: Zig's std.base64.standard.Encoder.
pub fn base64(data: &[u8]) -> Vec<u8> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        let at = |shift: u32| ALPHABET[us((n >> shift) & 63)];
        out.push(at(18));
        out.push(at(12));
        out.push(if chunk.len() > 1 { at(6) } else { b'=' });
        out.push(if chunk.len() > 2 { at(0) } else { b'=' });
    }
    out
}

/// A mesh vertex's colour channel as the u32 the Zig's @intFromFloat makes of it (cut toward zero; refused where it
/// stops the host).
fn channel_u32(v: f32) -> Result<u32, String> {
    cut_u32(f64::from(v), "a mesh vertex's colour channel")
}

/// stzenginegpuscenetosvg(nId): the SVG tier, vector text with no device; None for an id not live. A text whose
/// layout fails draws nothing and is counted in the scene's strings dropped.
pub fn to_svg(id: i64) -> Result<Option<Vec<u8>>, String> {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return Ok(None) };
    let s = &mut g.slots[slot];

    let mut defs: Vec<u8> = Vec::new();
    let mut body: Vec<u8> = Vec::new();
    let mut ngrad: u32 = 0;
    let mut dropped: u32 = 0;

    if (s.clear & 0xff) != 0 {
        body.extend_from_slice(b"<rect x=\"0\" y=\"0\"");
        svg_attr(&mut body, "width", f64::from(s.w));
        svg_attr(&mut body, "height", f64::from(s.h));
        svg_fill(&mut body, "fill", s.clear);
        body.extend_from_slice(b"/>\n");
    }

    // ONE <g> PER IDENTITY, never an id per element
    let mut cur_grp: u32 = 0;
    for (ci, cmd) in s.cmds.iter().enumerate() {
        let nm = if ci < s.names.len() { s.names[ci] } else { 0 };
        if nm != cur_grp {
            if cur_grp != 0 {
                body.extend_from_slice(b"</g>\n");
            }
            cur_grp = nm;
            if cur_grp != 0 {
                let it = &s.idents[us(cur_grp) - 1];
                body.extend_from_slice(b"<g");
                if !it.name.is_empty() {
                    body.extend_from_slice(b" id=\"");
                    body.extend_from_slice(&it.name);
                    body.push(b'"');
                }
                if !it.cls.is_empty() {
                    body.extend_from_slice(b" class=\"");
                    body.extend_from_slice(&it.cls);
                    body.push(b'"');
                }
                body.extend_from_slice(b">\n");
            }
        }
        match cmd {
            // the image as a base64 PNG, so the picture is still ONE self-contained file
            Cmd::Image { x, y, w, h, iw, ih, rgba, .. } => {
                let Ok(png) = png_encode::png_encode(*iw, *ih, rgba, 1) else { continue };
                let b64 = base64(&png);
                body.extend_from_slice(b"<image");
                svg_attr(&mut body, "x", f64::from(*x));
                svg_attr(&mut body, "y", f64::from(*y));
                svg_attr(&mut body, "width", f64::from(*w));
                svg_attr(&mut body, "height", f64::from(*h));
                body.extend_from_slice(b" preserveAspectRatio=\"none\" href=\"data:image/png;base64,");
                body.extend_from_slice(&b64);
                body.extend_from_slice(b"\"/>\n");
            }
            Cmd::Rect { x, y, w, h, c0, c1, gradient, vertical } => {
                body.extend_from_slice(b"<rect");
                svg_attr(&mut body, "x", f64::from(*x));
                svg_attr(&mut body, "y", f64::from(*y));
                svg_attr(&mut body, "width", f64::from(*w));
                svg_attr(&mut body, "height", f64::from(*h));
                if *gradient {
                    let gid = ngrad;
                    ngrad += 1;
                    let rgb = |c: u32| format!("rgb({},{},{})", (c >> 24) & 0xff, (c >> 16) & 0xff, (c >> 8) & 0xff);
                    defs.extend_from_slice(
                        format!(
                            "<linearGradient id=\"g{gid}\" x1=\"0\" y1=\"0\" x2=\"{}\" y2=\"{}\"><stop offset=\"0\" stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient>\n",
                            u32::from(!*vertical),
                            u32::from(*vertical),
                            rgb(*c0),
                            rgb(*c1),
                        )
                        .as_bytes(),
                    );
                    body.extend_from_slice(format!(" fill=\"url(#g{gid})\"").as_bytes());
                } else {
                    svg_fill(&mut body, "fill", *c0);
                }
                body.extend_from_slice(b"/>\n");
            }
            Cmd::Circle { cx, cy, r, col } => {
                body.extend_from_slice(b"<circle");
                svg_attr(&mut body, "cx", f64::from(*cx));
                svg_attr(&mut body, "cy", f64::from(*cy));
                svg_attr(&mut body, "r", f64::from(*r));
                svg_fill(&mut body, "fill", *col);
                body.extend_from_slice(b"/>\n");
            }
            Cmd::Stroke { pts, width, col } => {
                body.extend_from_slice(b"<polyline points=\"");
                svg_points(&mut body, pts);
                body.extend_from_slice(b"\" fill=\"none\"");
                svg_fill(&mut body, "stroke", *col);
                svg_attr(&mut body, "stroke-width", f64::from(*width));
                // round joins and caps: the tessellator puts a disc at every vertex
                body.extend_from_slice(b" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>\n");
            }
            Cmd::Mesh { verts, idx } => {
                // ONE <polygon> per triangle, filled with the FIRST vertex's colour
                let mut i = 0;
                while i + 2 < idx.len() {
                    let c0 = us(idx[i]) * 6;
                    body.extend_from_slice(b"<polygon points=\"");
                    for (j, &vi) in idx[i..i + 3].iter().enumerate() {
                        if j > 0 {
                            body.push(b' ');
                        }
                        svg_num(&mut body, f64::from(verts[us(vi) * 6]));
                        body.push(b',');
                        svg_num(&mut body, f64::from(verts[us(vi) * 6 + 1]));
                    }
                    let packed = (channel_u32(verts[c0 + 2])? << 24)
                        | (channel_u32(verts[c0 + 3])? << 16)
                        | (channel_u32(verts[c0 + 4])? << 8)
                        | channel_u32(verts[c0 + 5])?;
                    body.push(b'"');
                    svg_fill(&mut body, "fill", packed);
                    body.extend_from_slice(b"/>\n");
                    i += 3;
                }
            }
            Cmd::Polygon { pts, col } => {
                body.extend_from_slice(b"<polygon points=\"");
                svg_points(&mut body, pts);
                body.push(b'"');
                svg_fill(&mut body, "fill", *col);
                body.extend_from_slice(b"/>\n");
            }
            Cmd::Text { font, text, x, y, size, col, vertical, justify_to } => {
                // glyph OUTLINES from the same layout the GPU path uses
                let layout = if *justify_to > 0.0 {
                    gtext::text_layout_justified(*font, text, f64::from(*size), f64::from(*justify_to))
                } else {
                    gtext::text_layout_xt(*font, text, f64::from(*size), *vertical)
                };
                let layout = match layout {
                    Ok(l) => l,
                    Err(e) => {
                        if let Some(m) = text_refusal(&e) {
                            return Err(m);
                        }
                        dropped += 1;
                        continue;
                    }
                };
                let mut path: Vec<u8> = Vec::new();
                for gl in &layout.glyphs {
                    // the face that shaped it, so the two tiers agree
                    let r = gtext::glyph_outline_svg(gl.font, gl.gid, f64::from(*size), f64::from(*x) + gl.x, f64::from(*y) - gl.y, &mut path);
                    if let Err(e) = r
                        && let Some(m) = text_refusal(&e)
                    {
                        return Err(m);
                    }
                }
                if path.is_empty() {
                    continue;
                }
                body.extend_from_slice(b"<path d=\"");
                body.extend_from_slice(&path);
                body.push(b'"');
                svg_fill(&mut body, "fill", *col);
                body.extend_from_slice(b"/>\n");
            }
        }
    }
    // the last identity closes here: a group left open would not be well-formed
    if cur_grp != 0 {
        body.extend_from_slice(b"</g>\n");
    }

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n", s.w, s.h, s.w, s.h)
            .as_bytes(),
    );
    if !defs.is_empty() {
        out.extend_from_slice(b"<defs>\n");
        out.extend_from_slice(&defs);
        out.extend_from_slice(b"</defs>\n");
    }
    out.extend_from_slice(&body);
    out.extend_from_slice(b"</svg>\n");
    s.text_dropped += dropped;
    Ok(Some(out))
}

// ---------------------------------------------------------------- GPU tier

fn ensure_pipelines(p: &mut Pipes, tfmt: i32) -> bool {
    let t = usize::from(tfmt == render::TFMT_BGRA8);
    let tf = f64::from(tfmt);
    if p.shape[t] == 0 || stz_gpu_is_available() == 0 {
        p.shape[t] = render::stz_gpu_render_pipeline_fmt(WGSL_SHAPE.as_bytes(), b"2,4", 1.0, 0.0, 0.0, tf).unwrap_or(0);
    }
    if p.text[t] == 0 {
        p.text[t] = render::stz_gpu_render_pipeline_fmt(WGSL_TEXT.as_bytes(), b"2,2,4", 1.0, 0.0, 0.0, tf).unwrap_or(0);
    }
    if p.image[t] == 0 {
        p.image[t] = render::stz_gpu_render_pipeline_fmt(WGSL_IMAGE.as_bytes(), b"2,2,4", 1.0, 0.0, 0.0, tf).unwrap_or(0);
    }
    p.shape[t] != 0 && p.text[t] != 0 && p.image[t] != 0
}

/// Create-or-reuse a device buffer big enough for `bytes`, replacing it if it went STALE.
fn ensure_buffer(cur: i64, bytes: usize) -> i64 {
    let mut id = cur;
    if id != 0 {
        let sz = stz_gpu_buffer_size(id);
        if sz < 0.0 {
            id = 0; // evicted or freed
        } else if sz < f64_of_usize(bytes) {
            let _ = stz_gpu_buffer_free(id);
            id = 0;
        }
    }
    if id == 0 {
        id = stz_gpu_buffer_new(f64_of_usize(bytes)).unwrap_or(0);
    }
    id
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

/// Tessellate (if dirty), upload what changed, draw the whole scene in ONE render pass, supersampled `ss` times each
/// way into the scene's own target (an external target is drawn at its own size). Nothing is read back here.
fn render_to_target_ss(s: &mut SceneSlot, pipes: &mut Pipes, ss: u32) -> Result<bool, String> {
    if stz_gpu_is_available() == 0 {
        count_fallback();
        return Ok(false);
    }
    build(s)?;
    let tfmt = if s.ext_target != 0 { s.ext_tfmt } else { render::TFMT_RGBA8 };
    if !ensure_pipelines(pipes, tfmt) {
        count_fallback();
        return Ok(false);
    }

    if s.ext_target == 0 {
        // sized to the VIEW; a target that is stale or no longer matches is dropped
        let overflow = || String::from("the view's size times the supersampling is past a 32-bit count (the Zig's multiplication stops the host there)");
        let tw = (if s.vw > 0 { s.vw } else { s.w }).checked_mul(ss).ok_or_else(overflow)?;
        let th = (if s.vh > 0 { s.vh } else { s.h }).checked_mul(ss).ok_or_else(overflow)?;
        if s.target != 0 && (stz_gpu_texture_width(s.target) != f64::from(tw) || stz_gpu_texture_height(s.target) != f64::from(th)) {
            let _ = stz_gpu_texture_free(s.target);
            s.target = 0;
        }
        if s.target == 0 {
            s.target = stz_gpu_texture_new(f64::from(tw), f64::from(th), f64::from(TEX_TARGET)).unwrap_or(0);
            if s.target == 0 {
                count_fallback();
                return Ok(false);
            }
        }
    }
    let draw_target = if s.ext_target != 0 { s.ext_target } else { s.target };
    let ti = usize::from(tfmt == render::TFMT_BGRA8);

    // re-upload only what CHANGED: same generation AND same buffer
    let shape_buf_before = s.vbuf_shape;
    let text_buf_before = s.vbuf_text;
    let mut needs_upload = s.uploaded_build != s.build_count;
    if !s.shape_verts.is_empty() {
        s.vbuf_shape = ensure_buffer(s.vbuf_shape, s.shape_verts.len() * 4);
        if s.vbuf_shape == 0 {
            return Ok(false);
        }
        if s.vbuf_shape != shape_buf_before {
            needs_upload = true;
        }
    }
    if !s.text_verts.is_empty() {
        s.vbuf_text = ensure_buffer(s.vbuf_text, s.text_verts.len() * 4);
        if s.vbuf_text == 0 {
            return Ok(false);
        }
        if s.vbuf_text != text_buf_before {
            needs_upload = true;
        }
    }
    if needs_upload {
        if !s.shape_verts.is_empty() && stz_gpu_buffer_write(s.vbuf_shape, &f32_bytes(&s.shape_verts)) != OK {
            return Ok(false);
        }
        if !s.text_verts.is_empty() && stz_gpu_buffer_write(s.vbuf_text, &f32_bytes(&s.text_verts)) != OK {
            return Ok(false);
        }
        s.uploaded_build = s.build_count;
        s.vertex_uploads += 1;
    }
    let atlas_tex = if s.text_verts.is_empty() { 0 } else { atlas::texture_id() };

    let cl = Rgba::unpack(s.clear);
    // an OVERLAY preserves the frame it annotates; anything else clears
    let begun = if s.ext_over {
        render::stz_gpu_render_begin_over(draw_target)
    } else {
        render::stz_gpu_render_begin(draw_target, f64::from(cl.r), f64::from(cl.g), f64::from(cl.b), f64::from(cl.a))
    };
    if begun != OK {
        return Ok(false);
    }
    // every refusal of a draw is COUNTED, per render, by kind
    s.draws_refused_shape = 0;
    s.draws_refused_text = 0;
    for seg in &s.segs {
        let (first, count) = (f64::from(seg.first), f64::from(seg.count));
        match seg.kind {
            SegKind::Shape => {
                if render::stz_gpu_render_draw(pipes.shape[ti], s.vbuf_shape, first, count, 0) != Ok(OK) {
                    s.draws_refused_shape += 1;
                }
            }
            SegKind::Image => {
                if seg.tex != 0 && render::stz_gpu_render_draw(pipes.image[ti], s.vbuf_text, first, count, seg.tex) != Ok(OK) {
                    s.draws_refused_text += 1;
                }
            }
            SegKind::Text => {
                if atlas_tex != 0 && render::stz_gpu_render_draw(pipes.text[ti], s.vbuf_text, first, count, atlas_tex) != Ok(OK) {
                    s.draws_refused_text += 1;
                }
            }
        }
    }
    if render::stz_gpu_render_end() != OK {
        return Ok(false);
    }
    Ok(true)
}

/// stzenginegpusceneimage(nId, x, y, w, h, nIW, nIH, cRGBA, nTint): a field of samples drawn in one call; the RGBA8
/// bytes (at least iw * ih * 4, the first that many copied) are stretched over the box, tinted by the colour.
#[allow(clippy::too_many_arguments)]
pub fn scene_image(id: i64, x: f64, y: f64, w: f64, h: f64, iw: u32, ih: u32, rgba: &[u8], col: u32) -> Result<i32, String> {
    if iw == 0 || ih == 0 || w <= 0.0 || h <= 0.0 {
        return Ok(BAD_ARG);
    }
    let n = us(iw)
        .checked_mul(us(ih))
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| format!("an image of {iw} x {ih} pixels has more bytes than a size counts (the Zig's multiplication stops the host there)"))?;
    if rgba.len() < n {
        return Ok(BAD_ARG);
    }
    Ok(push(
        id,
        Cmd::Image { x: f32_of(x), y: f32_of(y), w: f32_of(w), h: f32_of(h), iw, ih, rgba: rgba[..n].to_vec(), tex: 0, col },
    ))
}

/// Draw the scene into a target somebody else owns (a swapchain frame), clearing it, or OVER what it holds; w and h
/// both nonzero resize the scene first. No readback, no encode.
fn draw_into(id: i64, target_id: i64, tfmt: i32, w: u32, h: u32, over: bool) -> Result<bool, String> {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return Ok(false) };
    let Scenes { slots, pipes, .. } = &mut *g;
    let s = &mut slots[slot];
    if w != 0 && h != 0 {
        let _ = resize_slot(s, w, h);
    }
    s.ext_target = target_id;
    s.ext_tfmt = tfmt;
    s.ext_over = over;
    let r = render_to_target_ss(s, pipes, 1);
    s.ext_target = 0;
    s.ext_tfmt = 0;
    s.ext_over = false;
    r
}

/// stzenginegpuscenedrawovertarget(nId, nTarget, nFormat, nW, nH): the scene drawn OVER what the target holds (a HUD
/// over a 3D frame); true drawn.
pub fn draw_over_target(id: i64, target_id: i64, tfmt: i32, w: u32, h: u32) -> Result<bool, String> {
    draw_into(id, target_id, tfmt, w, h, true)
}

/// stzenginegpuscenedrawtotarget(nId, nTarget, nFormat, nW, nH): the scene drawn into the target, cleared first.
pub fn draw_to_target(id: i64, target_id: i64, tfmt: i32, w: u32, h: u32) -> Result<bool, String> {
    draw_into(id, target_id, tfmt, w, h, false)
}

/// stzenginegpuscenesetview(nId, x, y, w, h): the rectangle of the scene a render covers, and so the size of its
/// target; a width of 0 (or below) is the whole scene. Marks the tessellation dirty and moves the build count.
pub fn set_view(id: i64, x: f64, y: f64, w: f64, h: f64) -> Result<bool, String> {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return Ok(false) };
    // converted first: a size the Zig's @intFromFloat stops on changes nothing here
    let vw = if w > 0.0 { cut_u32(w, "the view's width")? } else { 0 };
    let vh = if h > 0.0 { cut_u32(h, "the view's height")? } else { 0 };
    let s = &mut g.slots[slot];
    s.vx = f32_of(x);
    s.vy = f32_of(y);
    s.vw = vw;
    s.vh = vh;
    s.dirty = true;
    s.build_count = s.build_count.wrapping_add(1);
    Ok(true)
}

/// The raw RGBA8 pixels of the GPU tier, supersampled ss times each way (1 to 4) and box-averaged down.
fn pixels_of(s: &mut SceneSlot, pipes: &mut Pipes, ss_in: u32) -> Result<Option<Vec<u8>>, String> {
    let mut ss = ss_in.clamp(1, 4);
    let rw = if s.vw > 0 { s.vw } else { s.w };
    let rh = if s.vh > 0 { s.vh } else { s.h };
    // an external target is drawn at its native size, never supersampled
    if s.ext_target != 0 {
        ss = 1;
    }
    if !render_to_target_ss(s, pipes, ss)? {
        return Ok(None);
    }
    let (w, h) = (us(rw), us(rh));
    if ss == 1 {
        let (st, px) = render::stz_gpu_target_read(s.target, w * h * 4);
        return Ok(if st != OK { None } else { Some(px) });
    }
    // read the big target, then BOX-AVERAGE ss x ss into the final image
    let k = us(ss);
    let bw = w * k;
    let (st, big) = render::stz_gpu_target_read(s.target, bw * h * k * 4);
    if st != OK {
        return Ok(None);
    }
    let mut out = vec![0_u8; w * h * 4];
    let n = ss * ss;
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0_u32; 4];
            for dy in 0..k {
                for dx in 0..k {
                    let bi = ((y * k + dy) * bw + (x * k + dx)) * 4;
                    for c in 0..4 {
                        acc[c] += u32::from(big[bi + c]);
                    }
                }
            }
            let oi = (y * w + x) * 4;
            for c in 0..4 {
                out[oi + c] = u8::try_from((acc[c] + n / 2) / n).expect("an average of bytes is a byte");
            }
        }
    }
    Ok(Some(out))
}

/// stzenginegpuscenetopixelsss(nId, nSS): the rendered RGBA8 rows; None with no device or on any failure.
pub fn to_pixels_ss(id: i64, ss: u32) -> Result<Option<Vec<u8>>, String> {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return Ok(None) };
    let Scenes { slots, pipes, .. } = &mut *g;
    pixels_of(&mut slots[slot], pipes, ss)
}

pub fn to_pixels(id: i64) -> Result<Option<Vec<u8>>, String> {
    to_pixels_ss(id, 1)
}

/// stzenginegpuscenetopngss(nId, nLevel, nSS): render, read back ONCE, encode (zlib level 1 unless 1 to 9).
pub fn to_png_ss(id: i64, level: i32, ss: u32) -> Result<Option<Vec<u8>>, String> {
    let mut g = scenes();
    let Some(slot) = slot_of(&g, id) else { return Ok(None) };
    let Scenes { slots, pipes, .. } = &mut *g;
    let s = &mut slots[slot];
    let Some(px) = pixels_of(s, pipes, ss)? else { return Ok(None) };
    let ew = if s.vw > 0 { s.vw } else { s.w };
    let eh = if s.vh > 0 { s.vh } else { s.h };
    Ok(png_encode::png_encode(ew, eh, &px, level).ok())
}

pub fn to_png(id: i64, level: i32) -> Result<Option<Vec<u8>>, String> {
    to_png_ss(id, level, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gpu_scene.zig's first test.
    #[test]
    fn circle_segments_honour_the_sagitta_bound_at_every_radius() {
        for r in [1.0, 5.0, 20.0, 100.0, 500.0, 2000.0] {
            let n = circle_segments(r);
            let sag = r * (1.0 - (PI / f64::from(n)).cos());
            assert!(sag <= MAX_SAGITTA + 1e-9 || n == 512, "r {r}: n {n}, sagitta {sag}");
        }
    }

    /// gpu_scene.zig's second test.
    #[test]
    fn ear_clipping_fills_a_concave_polygon_with_n_minus_2_triangles() {
        // an L shape: 6 vertices, one reflex corner
        let pts = [0.0, 0.0, 10.0, 0.0, 10.0, 4.0, 4.0, 4.0, 4.0, 10.0, 0.0, 10.0];
        let mut idx = Vec::new();
        ear_clip(&pts, &mut idx);
        assert_eq!(idx.len(), 12); // (6 - 2) * 3
    }

    #[test]
    fn segment_counts_by_hand() {
        // the guard's values: ceil(pi / acos(1 - 0.15 / r)), between 12 and 512
        let want = [(0.1, 12), (1.0, 12), (5.0, 13), (20.0, 26), (100.0, 58), (500.0, 129), (2000.0, 257), (1e9, 512)];
        for (r, n) in want {
            assert_eq!(circle_segments(r), n, "r {r}");
        }
        assert_eq!(circle_segments(f64::NAN), 12);
        assert_eq!(circle_segments(-3.0), 12);
        assert_eq!(circle_segments(f64::INFINITY), 512);
    }

    #[test]
    fn numbers_print_as_zigs_three_decimals() {
        let cases: [(f64, &str); 14] = [
            (0.0, "0.000"),
            (-0.0, "-0.000"),
            (2.5, "2.500"),
            (0.0625, "0.063"),   // the SHORTEST digits rounded half up, where the exact value rounds to even
            (1.0005, "1.001"),   // 1.0005 is 1.000499999..., and its shortest digits are 10005
            (9.9996, "10.000"),
            (0.0006, "0.001"),
            (0.0004, "0.000"),
            (0.5019607843137255, "0.502"),
            (123.0, "123.000"),
            (79_228_162_514_264_337_593_543_950_336.0, "79228162514264340000000000000.000"),
            (f64::NAN, "nan"),
            (f64::NEG_INFINITY, "-inf"),
            (f64::from(f32_of(0.1)), "0.100"),
        ];
        for (v, s) in cases {
            assert_eq!(zig_decimal(v, 3), s, "{v}");
        }
        let mut out = Vec::new();
        svg_num(&mut out, -0.0001);
        out.push(b' ');
        svg_num(&mut out, 79_228_162_514_264_337_593_543_950_336.0);
        assert_eq!(out, b"-0 79228162514264340000000000000".to_vec());
    }

    #[test]
    fn base64_is_the_standard_alphabet_padded() {
        assert_eq!(base64(b"Man"), b"TWFu".to_vec());
        assert_eq!(base64(b"Ma"), b"TWE=".to_vec());
        assert_eq!(base64(b"M"), b"TQ==".to_vec());
        assert_eq!(base64(&[255, 254, 253]), b"//79".to_vec());
        assert!(base64(b"").is_empty());
    }

    fn svg(id: i64) -> String {
        String::from_utf8(to_svg(id).unwrap().unwrap()).unwrap()
    }

    #[test]
    fn shapes_to_svg() {
        let s = scene_new(8.0, 8.0).unwrap();
        assert!(s > 0);
        assert_eq!(svg(s), "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\" viewBox=\"0 0 8 8\">\n</svg>\n");
        assert_eq!(scene_clear(s, 0x1122_33ff), OK);
        assert_eq!(scene_rect(s, 1.0625, 2.0, 3.5, 4.0, 0xff00_0080), OK);
        assert_eq!(scene_rect_gradient(s, 0.0, 0.0, 8.0, 8.0, 0xff00_00ff, 0x0000_ffff, true), OK);
        assert_eq!(scene_circle(s, 4.0, 4.0, 2.0, 0x00ff_00ff), OK);
        assert_eq!(scene_stroke(s, &[0.0, 0.0, 8.0, 8.0], 1.5, 0x0000_00ff), OK);
        assert_eq!(scene_polygon(s, &[0.0, 0.0, 8.0, 0.0, 8.0, 8.0], 0x0000_0000), OK);
        assert_eq!(command_count(s), 5.0);
        let want = concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\" viewBox=\"0 0 8 8\">\n",
            "<defs>\n",
            "<linearGradient id=\"g0\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"rgb(255,0,0)\"/><stop offset=\"1\" stop-color=\"rgb(0,0,255)\"/></linearGradient>\n",
            "</defs>\n",
            "<rect x=\"0\" y=\"0\" width=\"8\" height=\"8\" fill=\"rgb(17,34,51)\"/>\n",
            "<rect x=\"1.063\" y=\"2\" width=\"3.5\" height=\"4\" fill=\"rgb(255,0,0)\" fill-opacity=\"0.502\"/>\n",
            "<rect x=\"0\" y=\"0\" width=\"8\" height=\"8\" fill=\"url(#g0)\"/>\n",
            "<circle cx=\"4\" cy=\"4\" r=\"2\" fill=\"rgb(0,255,0)\"/>\n",
            "<polyline points=\"0,0 8,8\" fill=\"none\" stroke=\"rgb(0,0,0)\" stroke-width=\"1.5\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>\n",
            "<polygon points=\"0,0 8,0 8,8\" fill=\"rgb(0,0,0)\" fill-opacity=\"0.000\"/>\n",
            "</svg>\n",
        );
        assert_eq!(svg(s), want);
        assert_eq!(scene_free(s), OK);
        assert_eq!(to_svg(s), Ok(None));
    }

    #[test]
    fn refusals_and_their_order() {
        assert_eq!(scene_new(0.0, 8.0), Ok(0));
        assert_eq!(scene_new(16385.0, 8.0), Ok(0));
        assert!(scene_new(f64::NAN, 8.0).is_err());
        assert_eq!(scene_rect(1, 0.0, 0.0, 0.0, 8.0, 255), BAD_ARG); // the size before the id
        assert_eq!(scene_rect(1, 0.0, 0.0, 8.0, 8.0, 255), STALE);
        let s = scene_new(8.0, 8.0).unwrap();
        assert_eq!(scene_resize(s, 0, 8), BAD_ARG);
        assert_eq!(scene_resize(s, 16385, 8), BAD_ARG);
        assert_eq!(scene_stroke(s, &[0.0, 0.0, 1.0], 1.0, 255), BAD_ARG);
        assert_eq!(scene_polygon(s, &[0.0, 0.0, 1.0, 1.0], 255), BAD_ARG);
        assert_eq!(scene_text_just(s, 0, b"", 0.0, 0.0, 10.0, 255, false, 0.0), BAD_ARG);
        let tri = [0.0_f32, 0.0, 255.0, 0.0, 0.0, 255.0, 8.0, 0.0, 255.0, 0.0, 0.0, 255.0, 0.0, 8.0, 255.0, 0.0, 0.0, 255.0];
        assert_eq!(scene_mesh(s, &tri, &[0, 1, 3]), Ok(BAD_ARG));
        assert_eq!(scene_mesh(s, &tri[..12], &[0, 1, 2]), Ok(BAD_ARG));
        assert_eq!(scene_mesh(s, &tri, &[0, 1, 2]), Ok(OK));
        assert_eq!(set_svg_ident(s, b"1a", b""), BAD_ARG);
        assert_eq!(set_svg_ident(s, b"a b", b""), BAD_ARG);
        assert_eq!(set_svg_ident(s, b"", b"x<"), BAD_ARG);
        assert_eq!(set_svg_ident(s, b"_n-1.x", b"a b"), OK);
        assert_eq!(scene_image(s, 0.0, 0.0, 8.0, 8.0, 1, 1, b"abc", 255), Ok(BAD_ARG));
        assert!(scene_image(s, 0.0, 0.0, 8.0, 8.0, u32::MAX, u32::MAX, b"abcd", 255).is_err());
        assert!(set_view(s, 0.0, 0.0, 5e9, 8.0).is_err());
        assert_eq!(scene_free(s), OK);
    }

    #[test]
    fn tessellation_counts_without_a_device() {
        let s = scene_new(8.0, 8.0).unwrap();
        assert_eq!(scene_rect(s, 0.0, 0.0, 4.0, 4.0, 255), OK);
        // a rect is 6 vertices, one shape segment, one build
        assert_eq!(stats(s), Ok(Some([1.0, 6.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0])));
        assert_eq!(stats(s), Ok(Some([1.0, 6.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0])));
        // a circle of radius 5: 13 segments, 39 vertices, still one shape segment
        assert_eq!(scene_circle(s, 4.0, 4.0, 5.0, 255), OK);
        // a text with no font: dropped and counted, and a segment of its own kind that holds nothing
        assert_eq!(scene_text_just(s, 0, b"a", 0.0, 10.0, 10.0, 255, false, 0.0), OK);
        assert_eq!(scene_rect(s, 0.0, 0.0, 4.0, 4.0, 255), OK);
        assert_eq!(stats(s), Ok(Some([4.0, 51.0, 0.0, 2.0, 2.0, 0.0, 1.0, 0.0, 0.0, 0.0])));
        // a line of 2 points, width 2: one quad and two discs of radius 1 (12 segments each): 6 + 72
        assert_eq!(scene_reset(s), OK);
        assert_eq!(scene_stroke(s, &[0.0, 0.0, 8.0, 0.0], 2.0, 255), OK);
        assert_eq!(stats(s), Ok(Some([1.0, 78.0, 0.0, 1.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0])));
        // an L of 6 points: 4 triangles
        assert_eq!(scene_reset(s), OK);
        assert_eq!(scene_polygon(s, &[0.0, 0.0, 10.0, 0.0, 10.0, 4.0, 4.0, 4.0, 4.0, 10.0, 0.0, 10.0], 255), OK);
        assert_eq!(stats(s).unwrap().unwrap()[1], 12.0);
        // a view moves the build count, and the next stats builds again
        assert_eq!(set_view(s, 0.0, 0.0, 4.0, 4.0), Ok(true));
        assert_eq!(stats(s).unwrap().unwrap()[4], 6.0);
        // with no device: no pixels, no png, no draw
        assert_eq!(to_pixels(s), Ok(None));
        assert_eq!(to_png_ss(s, 1, 2), Ok(None));
        assert_eq!(draw_to_target(s, 5, 0, 16, 9), Ok(false));
        assert!(svg(s).starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"9\""));
        assert_eq!(scene_free(s), OK);
    }

    #[test]
    fn picking() {
        let s = scene_new(100.0, 100.0).unwrap();
        assert_eq!(scene_rect(s, 0.0, 0.0, 100.0, 100.0, 255), OK); // tag 0: never picked
        assert_eq!(set_pick_tag(s, 7), OK);
        assert_eq!(scene_rect(s, 10.0, 10.0, 20.0, 20.0, 255), OK);
        assert_eq!(set_pick_tag(s, 8), OK);
        assert_eq!(scene_circle(s, 25.0, 25.0, 5.0, 255), OK);
        assert_eq!(set_pick_tag(s, 9), OK);
        assert_eq!(scene_stroke(s, &[50.0, 50.0, 90.0, 50.0], 2.0, 255), OK);
        assert_eq!(pick(s, 25.0, 25.0, 0.0), 8);
        assert_eq!(pick(s, 12.0, 12.0, 0.0), 7);
        assert_eq!(pick(s, 5.0, 5.0, 0.0), 0);
        assert_eq!(pick(s, 70.0, 51.0, 0.0), 9);
        assert_eq!(pick(s, 70.0, 53.0, 0.0), 0);
        assert_eq!(pick(s, 70.0, 53.0, 2.0), 9);
        assert_eq!(pick(1, 0.0, 0.0, 0.0), 0);
        assert_eq!(scene_free(s), OK);
    }

    fn line_of(svg: &str, n: usize) -> String {
        svg.split('\n').nth(n - 1).unwrap_or("").replace('"', "'")
    }

    /// The guard's scene J2, line by line (the guard writes ' for ").
    #[test]
    fn the_guards_shapes_by_hand() {
        let s = scene_new(100.0, 50.0).unwrap();
        let st = [
            scene_rect(s, 1.0625, 2.0, 3.5, 4.0, 4_278_190_208),
            scene_rect_gradient(s, 0.0, 0.0, 10.0, 20.0, 4_278_190_335, 65535, false),
            scene_rect_gradient(s, 0.0, 20.0, 10.0, 20.0, 65535, 4_278_190_335, true),
            scene_circle(s, 50.0, 25.0, 12.5, 16_711_935),
            scene_stroke(s, &[0.0, 0.0, 100.0, 50.0], 2.0, 255),
            scene_stroke(s, &[1.0, 2.0, 3.25, 4.0, 5.0, 6.5], 0.5, 65344),
            scene_polygon(s, &[10.0, 10.0, 20.0, 10.0, 15.0, 20.0], 2_155_905_024),
            scene_rect(s, 0.0625, 16_777_217.0, 1_234_567.5, 0.3, 255),
            scene_rect(s, -2.5, -0.0001, 2.0005, 12.5, 255),
        ];
        assert_eq!(st, [OK; 9]);
        let svg = svg(s);
        let want = [
            "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='50' viewBox='0 0 100 50'>",
            "<defs>",
            "<linearGradient id='g0' x1='0' y1='0' x2='1' y2='0'><stop offset='0' stop-color='rgb(255,0,0)'/><stop offset='1' stop-color='rgb(0,0,255)'/></linearGradient>",
            "<linearGradient id='g1' x1='0' y1='0' x2='0' y2='1'><stop offset='0' stop-color='rgb(0,0,255)'/><stop offset='1' stop-color='rgb(255,0,0)'/></linearGradient>",
            "</defs>",
            "<rect x='1.063' y='2' width='3.5' height='4' fill='rgb(255,0,0)' fill-opacity='0.502'/>",
            "<rect x='0' y='0' width='10' height='20' fill='url(#g0)'/>",
            "<rect x='0' y='20' width='10' height='20' fill='url(#g1)'/>",
            "<circle cx='50' cy='25' r='12.5' fill='rgb(0,255,0)'/>",
            "<polyline points='0,0 100,50' fill='none' stroke='rgb(0,0,0)' stroke-width='2' stroke-linejoin='round' stroke-linecap='round'/>",
            "<polyline points='1,2 3.25,4 5,6.5' fill='none' stroke='rgb(0,0,255)' stroke-opacity='0.251' stroke-width='0.5' stroke-linejoin='round' stroke-linecap='round'/>",
            "<polygon points='10,10 20,10 15,20' fill='rgb(128,128,128)' fill-opacity='0.000'/>",
            "<rect x='0.063' y='16777216' width='1234567.5' height='0.3' fill='rgb(0,0,0)'/>",
            "<rect x='-2.5' y='-0' width='2' height='12.5' fill='rgb(0,0,0)'/>",
            "</svg>",
        ];
        for (i, w) in want.iter().enumerate() {
            assert_eq!(line_of(&svg, i + 1), *w, "line {}", i + 1);
        }
        assert_eq!(svg.matches('\n').count(), 15);
        assert_eq!(scene_free(s), OK);
    }

    /// The guard's scenes J3 and J6: the outlines' points and the triangle counts, worked out by hand.
    #[test]
    fn the_guards_outlines_by_hand() {
        let ell = "70,25 69.419,27.393 67.709,29.647 64.97,31.631 61.361,33.23 57.092,34.35 52.411,34.927 47.589,34.927 42.908,34.35 38.639,33.23 35.03,31.631 32.291,29.647 30.581,27.393 30,25 30.581,22.607 32.291,20.353 35.03,18.369 38.639,16.77 42.908,15.65 47.589,15.073 52.411,15.073 57.092,15.65 61.361,16.77 64.97,18.369 67.709,20.353 69.419,22.607";
        let rr2 = "0,2 0.038,1.61 0.152,1.235 0.337,0.889 0.586,0.586 0.889,0.337 1.235,0.152 1.61,0.038 2,0 8,0 8.39,0.038 8.765,0.152 9.111,0.337 9.414,0.586 9.663,0.889 9.848,1.235 9.962,1.61 10,2 10,8 9.962,8.39 9.848,8.765 9.663,9.111 9.414,9.414 9.111,9.663 8.765,9.848 8.39,9.962 8,10 2,10 1.61,9.962 1.235,9.848 0.889,9.663 0.586,9.414 0.337,9.111 0.152,8.765 0.038,8.39 0,8";
        let clamp = "0,2 0.038,1.61 0.152,1.235 0.337,0.889 0.586,0.586 0.889,0.337 1.235,0.152 1.61,0.038 2,0 8,0 8.39,0.038 8.765,0.152 9.111,0.337 9.414,0.586 9.663,0.889 9.848,1.235 9.962,1.61 10,2 10,2 9.962,2.39 9.848,2.765 9.663,3.111 9.414,3.414 9.111,3.663 8.765,3.848 8.39,3.962 8,4 2,4 1.61,3.962 1.235,3.848 0.889,3.663 0.586,3.414 0.337,3.111 0.152,2.765 0.038,2.39 0,2";
        let s = scene_new(100.0, 50.0).unwrap();
        assert_eq!(scene_circle_stroke(s, 10.0, 10.0, 1.0, 0.5, 255), OK);
        assert_eq!(scene_circle_stroke(s, 4.0, 4.0, 2.0, 1.0, 4_278_190_335), OK);
        assert_eq!(scene_ellipse(s, 50.0, 25.0, 20.0, 10.0, 255), OK);
        assert_eq!(scene_ellipse_stroke(s, 50.0, 25.0, 20.0, 10.0, 1.0, 255), OK);
        assert_eq!(scene_round_rect(s, 0.0, 0.0, 10.0, 10.0, 0.0, 255), OK);
        assert_eq!(scene_round_rect(s, 0.0, 0.0, 10.0, 10.0, 2.0, 255), OK);
        assert_eq!(scene_round_rect(s, 0.0, 0.0, 10.0, 4.0, 9.0, 255), OK);
        assert_eq!(scene_round_rect_stroke(s, 0.0, 0.0, 10.0, 10.0, 2.0, 1.5, 255), OK);
        let svg = svg(s);
        let poly = |pts: &str| format!("<polygon points='{pts}' fill='rgb(0,0,0)'/>");
        let line = |pts: &str, col: &str, w: &str| {
            format!("<polyline points='{pts}' fill='none' stroke='rgb({col})' stroke-width='{w}' stroke-linejoin='round' stroke-linecap='round'/>")
        };
        let rr0 = ["0,0"; 9].join(" ") + " " + &["10,0"; 9].join(" ") + " " + &["10,10"; 9].join(" ") + " " + &["0,10"; 9].join(" ");
        assert_eq!(line_of(&svg, 2), line("11,10 10.866,10.5 10.5,10.866 10,11 9.5,10.866 9.134,10.5 9,10 9.134,9.5 9.5,9.134 10,9 10.5,9.134 10.866,9.5 11,10", "0,0,0", "0.5"));
        assert_eq!(line_of(&svg, 3), line("6,4 5.732,5 5,5.732 4,6 3,5.732 2.268,5 2,4 2.268,3 3,2.268 4,2 5,2.268 5.732,3 6,4", "255,0,0", "1"));
        assert_eq!(line_of(&svg, 4), poly(ell));
        assert_eq!(line_of(&svg, 5), line(&format!("{ell} 70,25"), "0,0,0", "1"));
        assert_eq!(line_of(&svg, 6), poly(&rr0));
        assert_eq!(line_of(&svg, 7), poly(rr2));
        assert_eq!(line_of(&svg, 8), poly(clamp));
        assert_eq!(line_of(&svg, 9), line(&format!("{rr2} 0,2"), "0,0,0", "1.5"));
        assert_eq!(scene_free(s), OK);

        let t = scene_new(8.0, 8.0).unwrap();
        assert_eq!(scene_round_rect(t, 0.0, 0.0, 10.0, 10.0, 0.0, 255), OK);
        assert_eq!(stats(t).unwrap().unwrap()[1], 9.0); // 3 triangles
        assert_eq!(scene_reset(t), OK);
        assert_eq!(scene_ellipse(t, 50.0, 25.0, 20.0, 10.0, 255), OK);
        assert_eq!(stats(t).unwrap().unwrap()[1], 72.0); // 24 triangles
        assert_eq!(scene_reset(t), OK);
        assert_eq!(scene_stroke(t, &[0.0, 0.0, 8.0, 0.0, 8.0, 8.0], 2.0, 255), OK);
        assert_eq!(stats(t).unwrap().unwrap()[1], 120.0);
        assert_eq!(scene_free(t), OK);
    }

    /// The guard's scene J5: one polygon per triangle, the first vertex's colour cut and packed.
    #[test]
    fn the_guards_mesh_by_hand() {
        let s = scene_new(20.0, 20.0).unwrap();
        let v = [0.0, 0.0, 255.0, 0.0, 0.0, 255.0, 10.0, 0.0, 0.0, 255.0, 0.0, 255.0, 10.0, 10.0, 0.0, 0.0, 255.0, 128.0, 0.0, 10.0, 1.9, 2.0, 3.0, 4.0]
            .map(f32_of);
        assert_eq!(scene_mesh(s, &v, &[0, 1, 2, 2, 3, 0, 3, 0, 1]), Ok(OK));
        let svg = svg(s);
        assert_eq!(line_of(&svg, 2), "<polygon points='0,0 10,0 10,10' fill='rgb(255,0,0)'/>");
        assert_eq!(line_of(&svg, 3), "<polygon points='10,10 0,10 0,0' fill='rgb(0,0,255)' fill-opacity='0.502'/>");
        assert_eq!(line_of(&svg, 4), "<polygon points='0,10 0,0 10,0' fill='rgb(1,2,3)' fill-opacity='0.016'/>");
        let w = [0.0, 0.0, 2.0, 256.0, 0.0, 255.0, 1.0, 0.0, 0.0, 0.0, 0.0, 255.0, 0.0, 1.0, 0.0, 0.0, 0.0, 255.0].map(f32_of);
        let t = scene_new(20.0, 20.0).unwrap();
        assert_eq!(scene_mesh(t, &w, &[0, 1, 2]), Ok(OK));
        assert_eq!(line_of(&svg_of(t), 2), "<polygon points='0,0 1,0 0,1' fill='rgb(3,0,0)'/>");
        let bad = [0.0, 0.0, -1.0, 0.0, 0.0, 255.0, 8.0, 0.0, 255.0, 0.0, 0.0, 255.0, 0.0, 8.0, 255.0, 0.0, 0.0, 255.0].map(f32_of);
        assert_eq!(scene_reset(t), OK);
        assert_eq!(scene_mesh(t, &bad, &[0, 1, 2]), Ok(OK));
        assert!(to_svg(t).is_err()); // a channel of -1 has no u32: refused, where the Zig stops the host
        assert_eq!((scene_free(s), scene_free(t)), (OK, OK));
    }

    fn svg_of(id: i64) -> String {
        svg(id)
    }

    #[test]
    fn round_rect_points_by_hand() {
        let p = round_rect_points(0.0, 0.0, 10.0, 10.0, 0.0);
        assert_eq!((p[0], p[1], p[18], p[19], p[36], p[37], p[54], p[55]), (0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0));
        // a radius past half the side is half the side: the first point is the left end of the top-left arc
        let q = round_rect_points(0.0, 0.0, 10.0, 4.0, 9.0);
        assert_eq!((q[0], f32_of(q[1])), (0.0, 2.0));
    }
}
