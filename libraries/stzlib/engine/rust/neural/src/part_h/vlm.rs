//! The vision half of a vision-language model (IM7), ported from vlm.zig at stzlib 9f08c4dec: a SigLIP tower read from
//! the model's projector GGUF (llama.cpp's "mmproj", clip.projector_type = idefics3), then idefics3's connector -- a
//! pixel shuffle folding each scale x scale block of patches into one token, and one linear layer into the decoder's
//! width. A 512 x 512 picture becomes 32 x 32 patches, then 64 rows the decoder (part D) reads in place of 64 tokens.
//!
//! The projector is its own slot, kept while the same path is asked for; it loads only with its recorded SHA-256
//! (model_digest) and only when every weight the tower reads is there and shaped to its sizes (SECURITY-MODELDATA-01c:
//! ggml asserts on a shape it is handed, which ends the process). The tower runs on the GPU when part I's tower is
//! switched on and takes the picture (part_i::vit), else on the CPU graph below.
//!
//! The pixels are prepared as SmolVLMImageProcessor prepares them without tiling: RGB, two PIL Lanczos resizes (the
//! long side to the tower's size, then the square; part G's resize_pil), then (v / 255 - mean) / std per channel. A
//! PAGE is cut as Idefics3ImageProcessor cuts it: `grid_for`, then `page_views`.
//!
//! Differences from the Zig column, by rule: a size whose products pass the integers the Zig computes them in (the
//! contract's s * s * D, a page's tiles, views x 3 x S x S) is a refusal here where the Zig's overflow stops the host;
//! the error text is kept whole (the Zig keeps 256 bytes); the graph's metadata and input contexts are allocated
//! fallibly (OutOfMemory, where ggml_init asserts); a null from ggml is an error, where the Zig's `.?` stops the host.

use super::cat;
use super::mem::{MetaCtx, data_pool, meta_bytes, zeros};
use crate::gguf_read::GgufFile;
use crate::model_digest;
use crate::part_g::resize::{PilFilter, f64_of, resize_pil, usize_of};
use crate::part_i::vit;
use std::ffi::{CString, c_int};
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_ggml::ffi as g;

/// A failure, by the name the Zig gives its error.
pub type R<T> = Result<T, &'static str>;

/// A loaded projector: the GGUF and its weights (by address), and the sizes read at load.
pub struct Projector {
    gg: usize,
    ctx: usize,
    path: Vec<u8>,
    pub n_layer: usize,
    pub hidden: usize,
    pub heads: usize,
    pub image: usize,
    pub patch: usize,
    pub scale: usize,
    pub eps: f32,
    pub mean: [f32; 3],
    pub sd: [f32; 3],
    pub n_out: usize,
}

impl Projector {
    /// Tokens one picture becomes: (image / patch / scale)^2.
    pub fn tokens(&self) -> usize {
        let g = self.image / self.patch / self.scale;
        g * g
    }

    fn ctx_ptr(&self) -> *mut g::GgmlContext {
        std::ptr::with_exposed_provenance_mut(self.ctx)
    }

    /// The weight of that name, or null.
    fn tensor(&self, name: &str) -> *mut g::GgmlTensor {
        let Ok(c) = CString::new(name) else { return std::ptr::null_mut() };
        // SAFETY: the projector's live weights context and a C string.
        unsafe { g::ggml_get_tensor(self.ctx_ptr(), c.as_ptr()) }
    }

    fn need(&self, name: &str) -> R<*mut g::GgmlTensor> {
        let t = self.tensor(name);
        if t.is_null() { Err("MissingTensor") } else { Ok(t) }
    }
}

impl Drop for Projector {
    fn drop(&mut self) {
        // SAFETY: the two contexts gguf_init_from_file made at load, each freed once.
        unsafe {
            g::ggml_free(self.ctx_ptr());
            g::gguf_free(std::ptr::with_exposed_provenance_mut(self.gg));
        }
    }
}

struct Vlm {
    proj: Option<Projector>,
    err: Vec<u8>,
}

static VLM: Mutex<Vlm> = Mutex::new(Vlm { proj: None, err: Vec::new() });

fn vlm() -> MutexGuard<'static, Vlm> {
    VLM.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The sentence of the last projector that was refused.
pub fn last_error() -> Vec<u8> {
    vlm().err.clone()
}

/// The tensor's dimensions and type.
fn ne_of(t: *mut g::GgmlTensor) -> ([i64; 4], g::ggml_type) {
    // SAFETY: a tensor of the projector's live context.
    unsafe { ((*t).ne, (*t).type_) }
}

fn p_mat(p: &Projector, name: &str, ne: [i64; 4]) -> bool {
    let t = p.tensor(name);
    !t.is_null() && ne_of(t).0 == ne
}

fn p_vec(p: &Projector, name: &str, n: i64) -> bool {
    let t = p.tensor(name);
    if t.is_null() {
        return false;
    }
    let (ne, ty) = ne_of(t);
    ty == g::GGML_TYPE_F32 && ne == [n, 1, 1, 1]
}

fn i(v: usize) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// THE PROJECTOR'S CONTRACT: every weight the tower reads is there and shaped to its sizes.
fn contract(p: &Projector) -> bool {
    if p.hidden > 1 << 16 || p.image > 4096 || p.patch > p.image || p.n_layer > 1024 || p.hidden % p.heads != 0 {
        return false;
    }
    let (d, pp, gg, s) = (i(p.hidden), i(p.patch), i(p.image / p.patch), i(p.scale));
    if !p_mat(p, "v.patch_embd.weight", [pp, pp, 3, d]) || !p_vec(p, "v.patch_embd.bias", d) {
        return false;
    }
    if !p_mat(p, "v.position_embd.weight", [d, gg * gg, 1, 1]) {
        return false;
    }
    for l in 0..p.n_layer {
        for w in ["attn_q", "attn_k", "attn_v", "attn_out"] {
            if !p_mat(p, &format!("v.blk.{l}.{w}.weight"), [d, d, 1, 1]) || !p_vec(p, &format!("v.blk.{l}.{w}.bias"), d) {
                return false;
            }
        }
        for w in ["ln1", "ln2"] {
            if !p_vec(p, &format!("v.blk.{l}.{w}.weight"), d) || !p_vec(p, &format!("v.blk.{l}.{w}.bias"), d) {
                return false;
            }
        }
        // the MLP pair under either name: the one that reads D first, F wide, then back to D
        let up = p.tensor(&format!("v.blk.{l}.ffn_up.weight"));
        if up.is_null() {
            return false;
        }
        let up_reads_d = ne_of(up).0[0] == d;
        let (first, second) = if up_reads_d { ("ffn_up", "ffn_down") } else { ("ffn_down", "ffn_up") };
        let w1 = p.tensor(&format!("v.blk.{l}.{first}.weight"));
        if w1.is_null() {
            return false;
        }
        let f = ne_of(w1).0[1];
        if f < 1 || !p_mat(p, &format!("v.blk.{l}.{first}.weight"), [d, f, 1, 1]) || !p_vec(p, &format!("v.blk.{l}.{first}.bias"), f) {
            return false;
        }
        if !p_mat(p, &format!("v.blk.{l}.{second}.weight"), [f, d, 1, 1]) || !p_vec(p, &format!("v.blk.{l}.{second}.bias"), d) {
            return false;
        }
    }
    if !p_vec(p, "v.post_ln.weight", d) || !p_vec(p, "v.post_ln.bias", d) {
        return false;
    }
    let fc = p.tensor("mm.model.fc.weight");
    if fc.is_null() {
        return false;
    }
    let ne = ne_of(fc).0;
    let Some(want) = s.checked_mul(s).and_then(|x| x.checked_mul(d)) else { return false };
    ne[0] == want && ne[1] >= 1 && ne[2] == 1 && ne[3] == 1
}

/// a size: non-negative and bounded by i32; anything else is absent
fn kv_int(f: &GgufFile, key: &std::ffi::CStr) -> Option<usize> {
    let v = f.int_at(f.find(key))?;
    if v < 0 || v > i128::from(i32::MAX) {
        return None;
    }
    usize::try_from(v).ok()
}

/// three f32s, or the default
fn kv_f32x3(f: &GgufFile, key: &std::ffi::CStr, dflt: [f32; 3]) -> [f32; 3] {
    match f.arr_of::<f32>(f.find(key)) {
        Some(p) if p.len() == 3 => [p[0], p[1], p[2]],
        _ => dflt,
    }
}

/// Loads the projector at `path` into the slot (or finds it there); the refusal's sentence otherwise.
fn load(v: &mut Vlm, path: &[u8]) -> Result<(), Vec<u8>> {
    if v.proj.as_ref().is_some_and(|p| p.path == path) {
        return Ok(());
    }
    vit::invalidate();
    v.proj = None;
    let vd = model_digest::verify(path);
    if vd != model_digest::OK {
        let why: &[u8] = if vd == model_digest::ERR_MISMATCH {
            b"its sha256 is not the recorded one"
        } else if vd == model_digest::ERR_UNKNOWN {
            b"no recorded sha256: no SHA256SUMS line beside it"
        } else {
            b"unreadable"
        };
        return Err(cat(&[b"vlm: the projector ", path, b" was refused before parsing (", why, b")"]));
    }
    let cannot = || cat(&[b"vlm: cannot read the projector ", path]);
    let cpath = CString::new(path).map_err(|_| cannot())?;
    let mut ctx: *mut g::GgmlContext = std::ptr::null_mut();
    let params = g::GgufInitParams { no_alloc: false, ctx: &raw mut ctx };
    // SAFETY: a C string; ggml reads the file and writes the weights' context into `ctx`.
    let gg = unsafe { g::gguf_init_from_file(cpath.as_ptr(), params) };
    if gg.is_null() || ctx.is_null() {
        if !gg.is_null() {
            // SAFETY: the context just made, freed once.
            unsafe { g::gguf_free(gg) };
        }
        return Err(cannot());
    }
    let mut p = Projector {
        gg: gg.expose_provenance(),
        ctx: ctx.expose_provenance(),
        path: path.to_vec(),
        n_layer: 0,
        hidden: 0,
        heads: 0,
        image: 0,
        patch: 0,
        scale: 0,
        eps: 1e-6,
        mean: [0.5; 3],
        sd: [0.5; 3],
        n_out: 0,
    };
    // the metadata through gguf_read, which checks each value's type before ggml's getters assert on it
    let Some(f) = GgufFile::open(&cpath) else { return Err(cannot()) };
    let kind = f.str_or(c"clip.projector_type", b"").to_vec();
    if kind != b"idefics3" {
        return Err(cat(&[b"vlm: the projector type is '", &kind, b"', and only idefics3 (SmolVLM, Granite-Docling) is built"]));
    }
    p.n_layer = kv_int(&f, c"clip.vision.block_count").unwrap_or(0);
    p.hidden = kv_int(&f, c"clip.vision.embedding_length").unwrap_or(0);
    p.heads = kv_int(&f, c"clip.vision.attention.head_count").unwrap_or(0);
    p.image = kv_int(&f, c"clip.vision.image_size").unwrap_or(0);
    p.patch = kv_int(&f, c"clip.vision.patch_size").unwrap_or(0);
    p.scale = kv_int(&f, c"clip.vision.projector.scale_factor").unwrap_or(0);
    p.eps = f.float(c"clip.vision.attention.layer_norm_epsilon", 1e-6);
    p.mean = kv_f32x3(&f, c"clip.vision.image_mean", [0.5, 0.5, 0.5]);
    p.sd = kv_f32x3(&f, c"clip.vision.image_std", [0.5, 0.5, 0.5]);
    drop(f);
    let fc = p.tensor("mm.model.fc.weight");
    let block = p.patch.checked_mul(p.scale).unwrap_or(0);
    if p.n_layer == 0 || p.hidden == 0 || p.heads == 0 || p.patch == 0 || p.scale == 0 || fc.is_null() || block == 0 || p.image % block != 0 {
        return Err(cat(&[b"vlm: the projector ", path, b" lacks a size or the connector's weight"]));
    }
    p.n_out = usize::try_from(ne_of(fc).0[1]).unwrap_or(0);
    if !contract(&p) {
        return Err(cat(&[b"vlm: the projector ", path, b" has a weight whose shape disagrees with its sizes"]));
    }
    v.proj = Some(p);
    Ok(())
}

/// Runs `f` with the projector at `path`, loaded once and kept while the same path is asked for; Err with the
/// refusal's sentence (also kept for last_error) when it cannot be loaded.
pub fn with_projector<T>(path: &[u8], f: impl FnOnce(&Projector) -> T) -> Result<T, Vec<u8>> {
    let mut v = vlm();
    if let Err(e) = load(&mut v, path) {
        v.err.clone_from(&e);
        return Err(e);
    }
    match v.proj.as_ref() {
        Some(p) => Ok(f(p)),
        None => Err(b"vlm: no projector".to_vec()),
    }
}

/// The RGB copy of a picture of `ch` interleaved channels (a pixel of fewer than 3 is gray, its first byte).
fn rgb_of(px: &[u8], w: usize, h: usize, ch: usize) -> R<Vec<u8>> {
    let mut rgb = zeros::<u8>(w.checked_mul(h).and_then(|n| n.checked_mul(3)).ok_or("OutOfMemory")?)?;
    for i in 0..w * h {
        for k in 0..3 {
            rgb[i * 3 + k] = px[i * ch + if ch >= 3 { k } else { 0 }];
        }
    }
    Ok(rgb)
}

/// The first resize's size: the longest side to `side`, the other floor()ed and made even.
fn first_resize(w: usize, h: usize, side: usize) -> (usize, usize) {
    let (mut mw, mut mh) = (side, side);
    if w >= h {
        mh = usize_of((f64_of(side) / (f64_of(w) / f64_of(h))).floor());
        if mh % 2 != 0 {
            mh += 1;
        }
    } else {
        mw = usize_of((f64_of(side) * (f64_of(w) / f64_of(h))).floor());
        if mw % 2 != 0 {
            mw += 1;
        }
    }
    (mw.max(1), mh.max(1))
}

/// (v / 255 - mean) / std, channel-major, from interleaved RGB bytes of image x image.
fn normalize_into(p: &Projector, small: &[u8], out: &mut [f32]) {
    let n = p.image * p.image;
    for k in 0..3 {
        for i in 0..n {
            out[k * n + i] = (f32::from(small[i * 3 + k]) / 255.0 - p.mean[k]) / p.sd[k];
        }
    }
}

/// The tower's input from a picture (w x h pixels of ch bytes, the caller checked): two PIL Lanczos resizes, then
/// normalised, channel-major, into `out` (3 x image x image).
pub fn pixels_for(p: &Projector, px: &[u8], w: usize, h: usize, ch: usize, out: &mut [f32]) -> R<()> {
    let s = p.image;
    let rgb = rgb_of(px, w, h, ch)?;
    let (mw, mh) = first_resize(w, h, s);
    let mut mid = zeros::<u8>(mw * mh * 3)?;
    resize_pil(PilFilter::Lanczos, 3, &rgb, w, h, mw, mh, &mut mid);
    let mut small = zeros::<u8>(s * s * 3)?;
    resize_pil(PilFilter::Lanczos, 3, &mid, mw, mh, s, s, &mut small);
    normalize_into(p, &small, out);
    Ok(())
}

/// Idefics3's tiling of a page: rows x cols tiles of the canvas (0 and 0 when it is a single view).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub w: usize,
    pub h: usize,
    pub mid_w: usize,
    pub mid_h: usize,
}

impl Grid {
    /// views the page becomes: its tiles, then the whole page
    pub fn views(&self) -> usize {
        if self.rows == 0 { 1 } else { self.rows * self.cols + 1 }
    }
}

/// gridFor: the page's long side to `longest`, then each side rounded up to a multiple of the tile (the other side
/// recomputed from the new long one). The caller passes sizes from 1; None when a size passes usize (the Zig's
/// overflow, which stops its host).
pub fn grid_for(w: usize, h: usize, longest: usize, tile: usize) -> Option<Grid> {
    let (mw, mh) = first_resize(w, h, longest);
    let ar = f64_of(mw) / f64_of(mh);
    let (ow, oh);
    if mw >= mh {
        ow = mw.div_ceil(tile).checked_mul(tile)?;
        oh = usize_of((f64_of(ow) / ar).floor()).div_ceil(tile).checked_mul(tile)?;
    } else {
        oh = mh.div_ceil(tile).checked_mul(tile)?;
        ow = usize_of((f64_of(oh) * ar).floor()).div_ceil(tile).checked_mul(tile)?;
    }
    let split = oh > tile || ow > tile;
    let gr = Grid { rows: if split { oh / tile } else { 0 }, cols: if split { ow / tile } else { 0 }, w: ow, h: oh, mid_w: mw, mid_h: mh };
    // every count the page's buffers are sized by fits: the views, and the canvas's bytes
    gr.rows.checked_mul(gr.cols)?.checked_add(1)?;
    ow.checked_mul(oh)?.checked_mul(3)?;
    mw.checked_mul(mh)?.checked_mul(3)?;
    Some(gr)
}

/// The tower's inputs for a page: views() x (3 x image x image), channel-major, the tiles row by row and the whole
/// page last. `out` holds views() * 3 * image * image floats.
pub fn page_views(p: &Projector, px: &[u8], w: usize, h: usize, ch: usize, longest: usize, out: &mut [f32]) -> R<Grid> {
    let s = p.image;
    let gr = grid_for(w, h, longest, s).ok_or("SizeMismatch")?;
    let view = 3 * s * s;
    if out.len() != gr.views().checked_mul(view).ok_or("SizeMismatch")? {
        return Err("SizeMismatch");
    }
    let rgb = rgb_of(px, w, h, ch)?;
    let mut mid = zeros::<u8>(gr.mid_w * gr.mid_h * 3)?;
    resize_pil(PilFilter::Lanczos, 3, &rgb, w, h, gr.mid_w, gr.mid_h, &mut mid);
    let mut canvas = zeros::<u8>(gr.w * gr.h * 3)?;
    resize_pil(PilFilter::Lanczos, 3, &mid, gr.mid_w, gr.mid_h, gr.w, gr.h, &mut canvas);
    let mut cut = zeros::<u8>(s * s * 3)?;
    if gr.rows == 0 {
        normalize_into(p, &canvas, &mut out[..view]);
        return Ok(gr);
    }
    for r in 0..gr.rows {
        for cc in 0..gr.cols {
            for y in 0..s {
                let src = ((r * s + y) * gr.w + cc * s) * 3;
                cut[y * s * 3..(y + 1) * s * 3].copy_from_slice(&canvas[src..src + s * 3]);
            }
            let at = (r * gr.cols + cc) * view;
            normalize_into(p, &cut, &mut out[at..at + view]);
        }
    }
    resize_pil(PilFilter::Lanczos, 3, &canvas, gr.w, gr.h, s, s, &mut cut);
    let at = gr.rows * gr.cols * view;
    normalize_into(p, &cut, &mut out[at..at + view]);
    Ok(gr)
}

fn nn(t: *mut g::GgmlTensor) -> R<*mut g::GgmlTensor> {
    if t.is_null() { Err("OutOfMemory") } else { Ok(t) }
}

fn ci(v: usize) -> R<c_int> {
    c_int::try_from(v).map_err(|_| "SizeMismatch")
}

/// x * w + b after a LayerNorm of eps.
///
/// # Safety
/// Tensors of live contexts, `ctx` a metadata context.
unsafe fn layer_norm(ctx: *mut g::GgmlContext, x: *mut g::GgmlTensor, w: *mut g::GgmlTensor, b: *mut g::GgmlTensor, eps: f32) -> R<*mut g::GgmlTensor> {
    // SAFETY: as this function's contract says.
    unsafe { nn(g::ggml_add(ctx, nn(g::ggml_mul(ctx, nn(g::ggml_norm(ctx, x, eps))?, w))?, b)) }
}

/// The picture's rows for the decoder: tokens() rows of n_out floats into `out`, from the tower's input (3 x image x
/// image, channel-major).
pub fn encode(p: &Projector, input: &[f32], n_threads: c_int, out: &mut [f32]) -> R<()> {
    let (s, d, h) = (p.image, p.hidden, p.heads);
    let hd = d / h;
    let gp = s / p.patch;
    let n_pat = gp * gp;
    if input.len() != 3 * s * s || out.len() != p.tokens() * p.n_out {
        return Err("SizeMismatch");
    }
    // IM8a: the tower resident on the GPU when it is switched on; anything it declines runs below
    if vit::enabled() {
        let spec = vit::Spec {
            ctx: p.ctx,
            n_layer: p.n_layer,
            hidden: p.hidden,
            heads: p.heads,
            image: p.image,
            patch: p.patch,
            scale: p.scale,
            eps: p.eps,
            n_out: p.n_out,
        };
        if vit::forward(&spec, input, out) {
            return Ok(());
        }
    }
    const MAX_NODES: usize = 4096;
    let meta = MetaCtx::new(meta_bytes(MAX_NODES)).ok_or("OutOfMemory")?;
    let dpool = data_pool(input.len(), 4).ok_or("OutOfMemory")?;
    let ctx = meta.ctx();
    let (sz, hz, dz, hdz, nz) = (i(s), i(h), i(d), i(hd), i(n_pat));
    // SAFETY: every tensor below lives in `meta` (headers), `dpool` (the input) or the projector's context (weights),
    // all alive until the copy at the end; ggml checks nothing a shape here could break: the contract checked every
    // weight's shape at load, and the sizes come from it.
    unsafe {
        let xin = nn(g::ggml_new_tensor_4d(dpool.ctx(), g::GGML_TYPE_F32, sz, sz, 3, 1))?;
        std::slice::from_raw_parts_mut((*xin).data.cast::<f32>(), input.len()).copy_from_slice(input);
        let pz = ci(p.patch)?;
        // patches: a stride-patch convolution, then one row of D per patch, plus its position
        let mut x = nn(g::ggml_conv_2d(ctx, p.need("v.patch_embd.weight")?, xin, pz, pz, 0, 0, 1, 1))?;
        x = nn(g::ggml_reshape_2d(ctx, x, nz, dz))?;
        x = nn(g::ggml_cont(ctx, nn(g::ggml_transpose(ctx, x))?))?;
        x = nn(g::ggml_add(ctx, x, p.need("v.patch_embd.bias")?))?;
        x = nn(g::ggml_add(ctx, x, p.need("v.position_embd.weight")?))?;
        let kq_scale = 1.0 / crate::part_g::resize::f32_of(hd).sqrt();
        for l in 0..p.n_layer {
            let res = x;
            let mut hh = layer_norm(ctx, x, p.need(&format!("v.blk.{l}.ln1.weight"))?, p.need(&format!("v.blk.{l}.ln1.bias"))?, p.eps)?;
            let proj = |w: &str, inp: *mut g::GgmlTensor| -> R<*mut g::GgmlTensor> {
                let (wt, bt) = (p.need(&format!("v.blk.{l}.{w}.weight"))?, p.need(&format!("v.blk.{l}.{w}.bias"))?);
                // tensors of the live metadata and weights contexts (the enclosing block's SAFETY)
                nn(g::ggml_add(ctx, nn(g::ggml_mul_mat(ctx, wt, inp))?, bt))
            };
            let q = proj("attn_q", hh)?;
            let k = proj("attn_k", hh)?;
            let v = proj("attn_v", hh)?;
            // [hd, n_pat, H] per head
            let qh = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, nn(g::ggml_reshape_3d(ctx, q, hdz, hz, nz))?, 0, 2, 1, 3))?))?;
            let kh = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, nn(g::ggml_reshape_3d(ctx, k, hdz, hz, nz))?, 0, 2, 1, 3))?))?;
            // V as [n_pat, hd, H]
            let vt = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, nn(g::ggml_reshape_3d(ctx, v, hdz, hz, nz))?, 1, 2, 0, 3))?))?;
            let mut kq = nn(g::ggml_mul_mat(ctx, kh, qh))?; // [n_pat keys, n_pat queries, H]
            kq = nn(g::ggml_soft_max_ext(ctx, kq, std::ptr::null_mut(), kq_scale, 0.0))?;
            let mut kqv = nn(g::ggml_mul_mat(ctx, vt, kq))?; // [hd, n_pat, H]
            kqv = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, kqv, 0, 2, 1, 3))?))?; // [hd, H, n_pat]
            kqv = nn(g::ggml_reshape_2d(ctx, kqv, dz, nz))?;
            let o = proj("attn_out", kqv)?;
            x = nn(g::ggml_add(ctx, o, res))?;
            // the MLP: llama.cpp's converter has written its two layers under either name, so their SHAPES say which
            // comes first: the one that reads D
            let res2 = x;
            hh = layer_norm(ctx, x, p.need(&format!("v.blk.{l}.ln2.weight"))?, p.need(&format!("v.blk.{l}.ln2.bias"))?, p.eps)?;
            let mut w1 = p.need(&format!("v.blk.{l}.ffn_up.weight"))?;
            let mut b1 = p.need(&format!("v.blk.{l}.ffn_up.bias"))?;
            let mut w2 = p.need(&format!("v.blk.{l}.ffn_down.weight"))?;
            let mut b2 = p.need(&format!("v.blk.{l}.ffn_down.bias"))?;
            if (*w1).ne[0] != dz {
                std::mem::swap(&mut w1, &mut w2);
                std::mem::swap(&mut b1, &mut b2);
            }
            hh = nn(g::ggml_gelu(ctx, nn(g::ggml_add(ctx, nn(g::ggml_mul_mat(ctx, w1, hh))?, b1))?))?;
            let o2 = nn(g::ggml_add(ctx, nn(g::ggml_mul_mat(ctx, w2, hh))?, b2))?;
            x = nn(g::ggml_add(ctx, o2, res2))?;
        }
        x = layer_norm(ctx, x, p.need("v.post_ln.weight")?, p.need("v.post_ln.bias")?, p.eps)?;
        // idefics3's pixel shuffle: [s*D, g/s, s, g/s] with its middle two axes exchanged
        let sc = p.scale;
        x = nn(g::ggml_reshape_4d(ctx, x, i(sc * d), i(gp / sc), i(sc), i(gp / sc)))?;
        x = nn(g::ggml_cont(ctx, nn(g::ggml_permute(ctx, x, 0, 2, 1, 3))?))?;
        x = nn(g::ggml_reshape_2d(ctx, x, i(sc * sc * d), i(n_pat / (sc * sc))))?;
        x = nn(g::ggml_mul_mat(ctx, p.need("mm.model.fc.weight")?, x))?;

        let graph = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
        if graph.is_null() {
            return Err("OutOfMemory");
        }
        g::ggml_build_forward_expand(graph, x);
        let galloc = g::ggml_gallocr_new(g::ggml_backend_cpu_buffer_type());
        if galloc.is_null() {
            return Err("OutOfMemory");
        }
        let result = compute_into(graph, galloc, n_threads, x, out);
        g::ggml_gallocr_free(galloc);
        result
    }
}

/// The graph allocated and computed, and `x`'s first out.len() floats copied into `out`.
///
/// # Safety
/// A graph of a live metadata context, its allocator, and its output tensor.
unsafe fn compute_into(graph: *mut g::GgmlCgraph, galloc: g::ggml_gallocr_t, n_threads: c_int, x: *mut g::GgmlTensor, out: &mut [f32]) -> R<()> {
    // SAFETY: as this function's contract says; the work buffer, when the plan asks for one, lives until compute returns.
    unsafe {
        if !g::ggml_gallocr_alloc_graph(galloc, graph) {
            return Err("OutOfMemory");
        }
        let mut plan = g::ggml_graph_plan(graph, n_threads, std::ptr::null_mut());
        let mut work: Vec<u8> = Vec::new();
        if plan.work_size > 0 {
            work.try_reserve_exact(plan.work_size).map_err(|_| "OutOfMemory")?;
            work.resize(plan.work_size, 0);
            plan.work_data = work.as_mut_ptr();
        }
        if g::ggml_graph_compute(graph, &raw mut plan) != g::GGML_STATUS_SUCCESS {
            return Err("ComputeFailed");
        }
        out.copy_from_slice(std::slice::from_raw_parts((*x).data.cast::<f32>().cast_const(), out.len()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gridFor in IEEE doubles, the cases neural_guard_h.haro asserts (worked out apart, in Python).
    #[test]
    fn the_page_grid() {
        let cases = [
            ((1240, 1754, 2048, 512), [4, 3, 1536, 2048, 13]),
            ((1754, 1240, 2048, 512), [3, 4, 2048, 1536, 13]),
            ((512, 512, 512, 512), [0, 0, 512, 512, 1]),
            ((300, 200, 512, 512), [0, 0, 512, 512, 1]),
            ((1000, 1000, 2048, 512), [4, 4, 2048, 2048, 17]),
            ((640, 480, 1024, 512), [2, 2, 1024, 1024, 5]),
            ((100, 1000, 2048, 512), [4, 1, 512, 2048, 5]),
            ((513, 512, 512, 512), [0, 0, 512, 512, 1]),
            ((1024, 512, 1024, 512), [1, 2, 1024, 512, 3]),
            ((2, 3, 4, 5), [0, 0, 5, 5, 1]),
            ((1, 1, 2048, 512), [4, 4, 2048, 2048, 17]),
            ((4000, 10, 2048, 512), [1, 4, 2048, 512, 5]),
        ];
        for ((w, h, l, t), want) in cases {
            let gr = grid_for(w, h, l, t).unwrap();
            assert_eq!([gr.rows, gr.cols, gr.w, gr.h, gr.views()], want, "{w} x {h}, {l}, {t}");
        }
        // a page whose tiles pass usize is no grid (the Zig's overflow stops its host)
        assert_eq!(grid_for(1, 1, usize::MAX / 2, 1), None);
    }
}
