//! The device half of engine/src/gpu_render.zig at stzlib 9f08c4dec, part I of GPU-SPLIT-01, function for function: the
//! render pipeline cache, the render pass machine (one pass at a time; draws encode into it; End submits once, or leaves
//! the submit to the open frame), and the target readback that takes WebGPU's 256-byte row alignment off. Its CPU half
//! (the PNG encoder, the image grid and decoder) is part B's: png_encode.rs and render_cpu.rs.
//!
//! WGSL contract of a render pipeline: entry points `vmain` and `fmain`; vertex buffer 0 carries f32 attributes in the
//! declared format ("2,4" = vec2 at location 0, vec4 at location 1, at most 8 of 1 to 4 components); a textured
//! pipeline binds @group(0) @binding(0) a texture and @binding(1) a sampler, and its draws pass a sampled texture's id.
//! Every pass is multisampled at the layer's one count and resolved into the target.
//!
//! The state the Zig keeps in file-level vars is one static Mutex here. Its device-close hook and its frame-end hook run
//! only from the layer's init, shutdown, adapter switch and frame end, none of which a function of this file calls, so
//! no function here holds the lock when a hook takes it.
//!
//! Differences from the Zig column:
//! * the pipeline cache keys by the whole (WGSL, format, blend, depth, cull, target format), where the Zig keys by their
//!   Wyhash -- the same answers, without a collision;
//! * a pass whose encoder could not begin releases the encoder only when it made it: the Zig also releases the open
//!   frame's encoder it borrowed, which the frame then submits after it is gone;
//! * a count the Zig cuts with @intFromFloat where it stops the host past u32 (a draw's vertex, index or instance
//!   numbers) is refused (render_draw, render_draw_indexed) or answers BAD_ARG (the instanced draw the 3D scene makes).

use crate::gpu;
use crate::gpu::*;
use stz_gpucore::wgpu::*;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_i32, cut_u32, f64_of_usize};

/// Target formats a pipeline is compiled for: every offscreen target is RGBA8; most Windows swapchains are BGRA8.
pub const TFMT_RGBA8: i32 = 0;
pub const TFMT_BGRA8: i32 = 1;

const MAX_ATTRS: usize = 8;

struct RenderPipeSlot {
    pipeline: WGPURenderPipeline,
    /// group(0), for the bind groups of textured and instanced draws
    layout: WGPUBindGroupLayout,
    /// (WGSL, format, blend, depth, cull, target format), whole
    key: Vec<u8>,
}

struct State {
    registered: bool,
    frame_hooked: bool,
    sampler_nearest: WGPUSampler,
    sampler_linear: WGPUSampler,
    rpipes: Vec<RenderPipeSlot>,
    pass_open: bool,
    pass_enc: WGPUCommandEncoder,
    /// whether pass_enc is the open frame's, borrowed rather than made
    pass_enc_borrowed: bool,
    pass: WGPURenderPassEncoder,
    /// the pass's bind groups, released after the submit (the pool grows; it never refuses a draw)
    pass_bgs: Vec<WGPUBindGroup>,
    pass_bg_refused: u64,
    pass_bg_peak: usize,
    /// the target the open pass draws INTO: sampling it while writing it is refused
    pass_target: i64,
}

// SAFETY: State holds raw handles of wgpu-native objects, which wgpu-native lets any thread use; it is only ever
// reached under the STATE mutex.
unsafe impl Send for State {}

static STATE: Mutex<State> = Mutex::new(State {
    registered: false,
    frame_hooked: false,
    sampler_nearest: null_mut(),
    sampler_linear: null_mut(),
    rpipes: Vec::new(),
    pass_open: false,
    pass_enc: null_mut(),
    pass_enc_borrowed: false,
    pass: null_mut(),
    pass_bgs: Vec::new(),
    pass_bg_refused: 0,
    pass_bg_peak: 0,
    pass_target: 0,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

/// The layer's GPU-error counter: a pipeline whose WGSL fails validation raises it.
fn gpu_errors() -> f64 {
    stz_gpu_counter(i32::try_from(CTR_GPU_ERRORS).expect("a counter index"))
}

fn ensure_registered(s: &mut State) {
    if !s.registered {
        register_device_close_hook(on_device_close);
        s.registered = true;
    }
}

fn ensure_frame_hook(s: &mut State) {
    if !s.frame_hooked {
        register_frame_end_hook(on_frame_end);
        s.frame_hooked = true;
    }
}

fn release_pass_bind_groups(s: &mut State) {
    if let Some(f) = wfns() {
        for &bg in &s.pass_bgs {
            if !bg.is_null() {
                // SAFETY: a bind group this file made, released once
                unsafe { (f.wgpuBindGroupRelease)(bg) };
            }
        }
    }
    s.pass_bgs.clear();
}

/// The frame-end hook: a frame's passes keep their bind groups until the frame has submitted.
fn on_frame_end() {
    release_pass_bind_groups(&mut state());
}

/// The device is going away: abort an open pass, drop every device-scoped object this file holds.
fn on_device_close() {
    let mut s = state();
    let f = wfns();
    if s.pass_open {
        // nothing was submitted; release the encoding and owe nothing
        s.pass_open = false;
        s.pass_target = 0;
        if let Some(f) = f {
            // SAFETY (both): objects of this file's pass, released once
            if !s.pass.is_null() {
                unsafe { (f.wgpuRenderPassEncoderRelease)(s.pass) };
            }
            if !s.pass_enc.is_null() && !s.pass_enc_borrowed {
                unsafe { (f.wgpuCommandEncoderRelease)(s.pass_enc) };
            }
        }
        s.pass = null_mut();
        s.pass_enc = null_mut();
        release_pass_bind_groups(&mut s);
    }
    if let Some(f) = f {
        for rp in &s.rpipes {
            // SAFETY (both): the cache's own objects, released once
            if !rp.layout.is_null() {
                unsafe { (f.wgpuBindGroupLayoutRelease)(rp.layout) };
            }
            if !rp.pipeline.is_null() {
                unsafe { (f.wgpuRenderPipelineRelease)(rp.pipeline) };
            }
        }
        for smp in [s.sampler_nearest, s.sampler_linear] {
            if !smp.is_null() {
                // SAFETY: a sampler this file made, released once
                unsafe { (f.wgpuSamplerRelease)(smp) };
            }
        }
    }
    s.rpipes.clear();
    s.sampler_nearest = null_mut();
    s.sampler_linear = null_mut();
}

// ---- samplers -----------------------------------------------------------------------------------------------------------

fn sampler_for(s: &mut State, f: &Fns, kind: i32) -> WGPUSampler {
    // a TARGET read by a later pass is being resampled, so linear
    if kind == TEX_LINEAR || kind == TEX_TARGET || kind == TEX_SRGB {
        if s.sampler_linear.is_null() {
            let mut d = WGPUSamplerDescriptor::default();
            d.label = sv(b"stz_linear");
            d.magFilter = WGPUFilterMode_Linear;
            d.minFilter = WGPUFilterMode_Linear;
            d.lodMaxClamp = 32.0;
            d.maxAnisotropy = 1;
            // SAFETY: the device is live; d lives for the call
            s.sampler_linear = unsafe { (f.wgpuDeviceCreateSampler)(device_handle(), &d) };
        }
        return s.sampler_linear;
    }
    if s.sampler_nearest.is_null() {
        let mut d = WGPUSamplerDescriptor::default();
        d.label = sv(b"stz_nearest");
        d.lodMaxClamp = 32.0;
        d.maxAnisotropy = 1;
        // SAFETY: the device is live; d lives for the call
        s.sampler_nearest = unsafe { (f.wgpuDeviceCreateSampler)(device_handle(), &d) };
    }
    s.sampler_nearest
}

// ---- the pipeline cache -------------------------------------------------------------------------------------------------

/// "2,4": the f32 component counts of the attributes in location order (commas between, empty pieces skipped); the
/// attributes and the stride, or None for a format that is not 1 to 8 counts of 1 to 4.
fn parse_vertex_format(fmt: &[u8]) -> Option<(Vec<WGPUVertexAttribute>, u64)> {
    let mut attrs = Vec::new();
    let mut offset: u64 = 0;
    for tok in fmt.split(|&b| b == b',').filter(|t| !t.is_empty()) {
        if attrs.len() == MAX_ATTRS || tok.len() != 1 || !(b'1'..=b'4').contains(&tok[0]) {
            return None;
        }
        let comps = u64::from(tok[0] - b'0');
        let mut a = WGPUVertexAttribute::default();
        a.format = match comps {
            1 => WGPUVertexFormat_Float32,
            2 => WGPUVertexFormat_Float32x2,
            3 => WGPUVertexFormat_Float32x3,
            _ => WGPUVertexFormat_Float32x4,
        };
        a.offset = offset;
        a.shaderLocation = u32::try_from(attrs.len()).expect("at most 8 attributes");
        attrs.push(a);
        offset += comps * 4;
    }
    if attrs.is_empty() { None } else { Some((attrs, offset)) }
}

fn target_format_of(t: i32) -> WGPUTextureFormat {
    if t == TFMT_BGRA8 { WGPUTextureFormat_BGRA8Unorm } else { WGPUTextureFormat_RGBA8Unorm }
}

/// stzenginegpurenderpipeline(cWGSL, cFormat, nBlend): compile (or fetch from the cache) a 2D render pipeline; blend 0
/// opaque, 1 alpha over. Its id counts from 1; 0 on refusal (no device, a blend outside 0 and 1, a malformed format,
/// WGSL that fails validation -- counted, and readable through lasterror).
pub fn stz_gpu_render_pipeline(text: &[u8], fmt: &[u8], blend: f64) -> Result<i64, String> {
    pipeline_internal(text, fmt, blend, false, false, TFMT_RGBA8)
}

/// The same with depth testing, back-face culling and a target format (0 RGBA8, 1 BGRA8): the 3D scene's.
pub fn stz_gpu_render_pipeline_fmt(text: &[u8], fmt: &[u8], blend: f64, depth: f64, cull: f64, tfmt: f64) -> Result<i64, String> {
    pipeline_internal(text, fmt, blend, depth != 0.0, cull != 0.0, cut_i32(tfmt, "the target format")?)
}

/// The same with depth testing on an RGBA8 target.
pub fn stz_gpu_render_pipeline3d(text: &[u8], fmt: &[u8], blend: f64, cull: f64) -> Result<i64, String> {
    pipeline_internal(text, fmt, blend, true, cull != 0.0, TFMT_RGBA8)
}

fn pipeline_internal(text: &[u8], fmt: &[u8], blend: f64, depth: bool, cull: bool, tfmt: i32) -> Result<i64, String> {
    let mut s = state();
    ensure_registered(&mut s);
    if !is_avail() {
        count_fallback();
        return Ok(0);
    }
    let bl = cut_i32(blend, "the blend")?;
    if !(0..=1).contains(&bl) {
        return Ok(0);
    }
    let mut key = text.to_vec();
    key.push(b'|');
    key.extend_from_slice(fmt);
    key.extend_from_slice(if bl == 1 { b"|b1" } else { b"|b0" });
    key.extend_from_slice(if depth { b"|d1" } else { b"|d0" });
    key.extend_from_slice(if cull { b"|c1" } else { b"|c0" });
    key.extend_from_slice(if tfmt == TFMT_BGRA8 { b"|t1" } else { b"|t0" });
    if let Some(i) = s.rpipes.iter().position(|rp| rp.key == key && !rp.pipeline.is_null()) {
        bump_counter(CTR_RPIPE_HITS, 1.0);
        return Ok(i64::try_from(i + 1).expect("a cache of fewer than 2^63 pipelines"));
    }
    let Some((attrs, stride)) = parse_vertex_format(fmt) else { return Ok(0) };
    let errs_before = gpu_errors();
    let Some(f) = wfns() else { return Ok(0) };

    let mut src = WGPUShaderSourceWGSL::default();
    src.chain.sType = WGPUSType_ShaderSourceWGSL;
    src.code = sv(text);
    let mut mdesc = WGPUShaderModuleDescriptor::default();
    mdesc.nextInChain = &mut src.chain;
    mdesc.label = sv(b"stz_rpipe");
    // SAFETY: the device is live; mdesc and the source it chains live for the call
    let module = unsafe { (f.wgpuDeviceCreateShaderModule)(device_handle(), &mdesc) };
    if module.is_null() {
        return Ok(0);
    }

    let mut vbl = WGPUVertexBufferLayout::default();
    vbl.stepMode = WGPUVertexStepMode_Vertex;
    vbl.arrayStride = stride;
    vbl.attributeCount = attrs.len();
    vbl.attributes = attrs.as_ptr();

    // the zeroed-struct sentinels, set explicitly: writeMask, multisample
    let mut blend_state = WGPUBlendState::default();
    blend_state.color = WGPUBlendComponent {
        operation: WGPUBlendOperation_Add,
        srcFactor: WGPUBlendFactor_SrcAlpha,
        dstFactor: WGPUBlendFactor_OneMinusSrcAlpha,
    };
    blend_state.alpha =
        WGPUBlendComponent { operation: WGPUBlendOperation_Add, srcFactor: WGPUBlendFactor_One, dstFactor: WGPUBlendFactor_OneMinusSrcAlpha };
    let mut target = WGPUColorTargetState::default();
    target.format = target_format_of(tfmt);
    target.blend = if bl == 1 { &blend_state } else { null() };
    target.writeMask = WGPUColorWriteMask_All;

    let mut frag = WGPUFragmentState::default();
    frag.module = module;
    frag.entryPoint = sv(b"fmain");
    frag.targetCount = 1;
    frag.targets = &target;

    // depth writes set explicitly: WGPUOptionalBool_False is 0, so a zeroed struct would never write the depth
    let mut ds = WGPUDepthStencilState::default();
    ds.format = WGPUTextureFormat_Depth32Float;
    ds.depthWriteEnabled = WGPUOptionalBool_True;
    ds.depthCompare = WGPUCompareFunction_Less;
    ds.stencilFront.compare = WGPUCompareFunction_Always;
    ds.stencilBack.compare = WGPUCompareFunction_Always;
    ds.stencilReadMask = 0xFFFF_FFFF;
    ds.stencilWriteMask = 0xFFFF_FFFF;

    let mut desc = WGPURenderPipelineDescriptor::default();
    desc.label = sv(b"stz_rpipe");
    desc.vertex.module = module;
    desc.vertex.entryPoint = sv(b"vmain");
    desc.vertex.bufferCount = 1;
    desc.vertex.buffers = &vbl;
    desc.primitive.topology = WGPUPrimitiveTopology_TriangleList;
    desc.primitive.cullMode = if cull { WGPUCullMode_Back } else { WGPUCullMode_None };
    desc.primitive.frontFace = WGPUFrontFace_CCW;
    // one sample count everywhere: a pipeline must agree with the pass it is drawn in
    desc.multisample.count = MSAA_SAMPLES;
    desc.multisample.mask = 0xFFFF_FFFF;
    desc.fragment = &frag;
    if depth {
        desc.depthStencil = &ds;
    }
    // SAFETY: the device is live; desc and everything it points at live for the call
    let pipeline = unsafe { (f.wgpuDeviceCreateRenderPipeline)(device_handle(), &desc) };
    // SAFETY: the module this function made, released once (the pipeline keeps what it needs)
    unsafe { (f.wgpuShaderModuleRelease)(module) };
    if pipeline.is_null() {
        return Ok(0);
    }
    // malformed WGSL surfaces as an uncaptured validation error on a non-null object: flush, and refuse to cache it
    // SAFETY (both): the instance and device are live
    unsafe { (f.wgpuInstanceProcessEvents)(instance_handle()) };
    let _ = unsafe { (f.wgpuDevicePoll)(device_handle(), 0, null()) };
    if gpu_errors() > errs_before {
        // SAFETY: the pipeline this function made, released once
        unsafe { (f.wgpuRenderPipelineRelease)(pipeline) };
        return Ok(0);
    }
    // SAFETY: the pipeline is live
    let layout = unsafe { (f.wgpuRenderPipelineGetBindGroupLayout)(pipeline, 0) };
    s.rpipes.push(RenderPipeSlot { pipeline, layout, key });
    bump_counter(CTR_RPIPE_COMPILE, 1.0);
    Ok(i64::try_from(s.rpipes.len()).expect("a cache of fewer than 2^63 pipelines"))
}

// ---- the pass machine ---------------------------------------------------------------------------------------------------

/// [bind groups in flight, peak ever, refusals] -- a pass approaching pathology, seen before a screenshot shows it.
pub fn pass_bind_group_stats() -> [f64; 3] {
    let s = state();
    [f64_of_usize(s.pass_bgs.len()), f64_of_usize(s.pass_bg_peak), stz_gpucore::num::f64_of_u64(s.pass_bg_refused)]
}

fn push_pass_bind_group(s: &mut State, bg: WGPUBindGroup) {
    s.pass_bgs.push(bg);
    if s.pass_bgs.len() > s.pass_bg_peak {
        s.pass_bg_peak = s.pass_bgs.len();
    }
}

/// stzenginegpurenderbegin(nTarget, r, g, b, a): open a pass on a render target, cleared to the colour (0 to 1 each).
/// One pass at a time; draws follow; renderend submits once.
pub fn stz_gpu_render_begin(target_id: i64, r: f64, g: f64, b: f64, a: f64) -> i32 {
    begin_internal(target_id, 0, r, g, b, a, true)
}

/// A pass that keeps what the target already holds (an overlay drawn over a finished frame).
pub fn stz_gpu_render_begin_over(target_id: i64) -> i32 {
    begin_internal(target_id, 0, 0.0, 0.0, 0.0, 0.0, false)
}

/// The pass with a depth buffer (a depth texture of the target's size), cleared to 1.0, the far plane.
pub fn stz_gpu_render_begin3d(target_id: i64, depth_id: i64, r: f64, g: f64, b: f64, a: f64) -> i32 {
    begin_internal(target_id, depth_id, r, g, b, a, true)
}

fn begin_internal(target_id: i64, depth_id: i64, r: f64, g: f64, b: f64, a: f64, clear: bool) -> i32 {
    let mut s = state();
    ensure_registered(&mut s);
    ensure_frame_hook(&mut s);
    if !is_avail() {
        count_fallback();
        return FALLBACK;
    }
    if s.pass_open {
        return BAD_ARG;
    }
    let Some(t) = raw_texture(target_id) else { return STALE };
    if t.kind != TEX_TARGET {
        return BAD_ARG;
    }
    s.pass_target = target_id;
    let mut depth_view: WGPUTextureView = null_mut();
    if depth_id != 0 {
        let Some(d) = raw_texture(depth_id) else { return STALE };
        if d.kind != TEX_DEPTH || d.w != t.w || d.h != t.h {
            return BAD_ARG;
        }
        depth_view = d.view;
    }
    let Some(f) = wfns() else { return FALLBACK };
    // borrow the frame's encoder when a frame is open; otherwise own one
    let borrowed = frame_open();
    let enc = if borrowed {
        frame_encoder()
    } else {
        // SAFETY: the device is live
        unsafe { (f.wgpuDeviceCreateCommandEncoder)(device_handle(), null()) }
    };
    if enc.is_null() {
        return GPU_ERROR;
    }
    let mut att = WGPURenderPassColorAttachment::default();
    // draw into the multisample companion and resolve into the target; with no companion, straight into the target
    let msv = msaa_view_for(target_id);
    if msv.is_null() {
        att.view = t.view;
    } else {
        att.view = msv;
        att.resolveTarget = t.view;
    }
    att.depthSlice = u32::MAX; // WGPU_DEPTH_SLICE_UNDEFINED
    att.loadOp = if clear { WGPULoadOp_Clear } else { WGPULoadOp_Load };
    att.storeOp = WGPUStoreOp_Store;
    att.clearValue = WGPUColor { r, g, b, a };
    let mut rp = WGPURenderPassDescriptor::default();
    rp.colorAttachmentCount = 1;
    rp.colorAttachments = &att;
    let mut dsa = WGPURenderPassDepthStencilAttachment::default();
    if !depth_view.is_null() {
        dsa.view = depth_view;
        dsa.depthLoadOp = WGPULoadOp_Clear;
        dsa.depthStoreOp = WGPUStoreOp_Store;
        dsa.depthClearValue = 1.0;
        rp.depthStencilAttachment = &dsa;
    }
    // SAFETY: the encoder is live; rp and what it points at live for the call
    let pass = unsafe { (f.wgpuCommandEncoderBeginRenderPass)(enc, &rp) };
    if pass.is_null() {
        if !borrowed {
            // SAFETY: the encoder this function made, released once
            unsafe { (f.wgpuCommandEncoderRelease)(enc) };
        }
        return GPU_ERROR;
    }
    s.pass_enc = enc;
    s.pass_enc_borrowed = borrowed;
    s.pass = pass;
    s.pass_open = true;
    OK
}

/// GR3's instanced indexed draw, with storage buffers at group(0) bindings 0.. in order and the material's textures
/// at 3 + 2k (each with its sampler at 4 + 2k); `first_instance` shifts the instance index onto a group's slice.
#[allow(clippy::too_many_arguments)]
pub fn stz_gpu_render_draw_bound_tex(
    pipe: i64,
    vbuf: i64,
    ibuf: i64,
    nindices: f64,
    ninstances: f64,
    first_instance: f64,
    bufs: &[i64],
    texs: &[i64],
) -> i32 {
    let mut s = state();
    if !is_avail() {
        count_fallback();
        return FALLBACK;
    }
    if !s.pass_open {
        return BAD_ARG;
    }
    if nindices < 1.0 || ninstances < 1.0 || first_instance < 0.0 {
        return BAD_ARG;
    }
    if bufs.is_empty() || bufs.len() > 6 || texs.len() > 4 {
        return BAD_ARG;
    }
    let Some(slot) = pipe_slot(&s, pipe) else { return BAD_ARG };
    let vb = raw_buffer(vbuf);
    if vb.is_null() {
        return STALE;
    }
    let ib = raw_buffer(ibuf);
    if ib.is_null() {
        return STALE;
    }
    let Some(f) = wfns() else { return FALLBACK };
    let mut entries: Vec<WGPUBindGroupEntry> = Vec::with_capacity(14);
    for (i, &id) in bufs.iter().enumerate() {
        let b = raw_buffer(id);
        if b.is_null() {
            return STALE;
        }
        let mut e = WGPUBindGroupEntry::default();
        e.binding = u32::try_from(i).expect("at most 6 buffers");
        e.buffer = b;
        e.size = u64::try_from(raw_buffer_size(id)).unwrap_or(u64::MAX);
        entries.push(e);
    }
    for (t, &id) in texs.iter().enumerate() {
        let Some(tx) = raw_texture(id) else { return STALE };
        // a pass cannot sample the target it is writing
        if id == s.pass_target {
            return BAD_ARG;
        }
        let k = u32::try_from(t).expect("at most 4 textures");
        let mut e = WGPUBindGroupEntry::default();
        e.binding = 3 + 2 * k;
        e.textureView = tx.view;
        entries.push(e);
        let mut e2 = WGPUBindGroupEntry::default();
        e2.binding = 4 + 2 * k;
        e2.sampler = sampler_for(&mut s, &f, tx.kind);
        entries.push(e2);
    }
    let (Ok(ni), Ok(ninst), Ok(first)) =
        (cut_u32(nindices, "the index count"), cut_u32(ninstances, "the instance count"), cut_u32(first_instance, "the first instance"))
    else {
        return BAD_ARG;
    };
    let mut bgd = WGPUBindGroupDescriptor::default();
    bgd.layout = s.rpipes[slot].layout;
    bgd.entryCount = entries.len();
    bgd.entries = entries.as_ptr();
    // SAFETY: the device is live; bgd and its entries live for the call
    let bg = unsafe { (f.wgpuDeviceCreateBindGroup)(device_handle(), &bgd) };
    if bg.is_null() {
        return GPU_ERROR;
    }
    let pass = s.pass;
    // SAFETY (the block): the pass is open; every object bound is live
    unsafe {
        (f.wgpuRenderPassEncoderSetPipeline)(pass, s.rpipes[slot].pipeline);
        (f.wgpuRenderPassEncoderSetBindGroup)(pass, 0, bg, 0, null());
        (f.wgpuRenderPassEncoderSetVertexBuffer)(pass, 0, vb, 0, u64::try_from(raw_buffer_size(vbuf)).unwrap_or(u64::MAX));
        (f.wgpuRenderPassEncoderSetIndexBuffer)(pass, ib, WGPUIndexFormat_Uint32, 0, u64::try_from(raw_buffer_size(ibuf)).unwrap_or(u64::MAX));
        (f.wgpuRenderPassEncoderDrawIndexed)(pass, ni, ninst, 0, 0, first);
    }
    push_pass_bind_group(&mut s, bg);
    bump_counter(CTR_DRAW_COUNT, 1.0);
    OK
}

/// The same draw with no texture.
#[allow(clippy::too_many_arguments)]
pub fn stz_gpu_render_draw_bound(pipe: i64, vbuf: i64, ibuf: i64, nindices: f64, ninstances: f64, first_instance: f64, bufs: &[i64]) -> i32 {
    stz_gpu_render_draw_bound_tex(pipe, vbuf, ibuf, nindices, ninstances, first_instance, bufs, &[])
}

fn pipe_slot(s: &State, pipe: i64) -> Option<usize> {
    let i = usize::try_from(pipe).ok()?;
    if i == 0 || i > s.rpipes.len() { None } else { Some(i - 1) }
}

/// The pipeline, the vertex buffer and (for a textured pipeline) the texture's bind group, set on the open pass.
fn bind_draw_state(s: &mut State, f: &Fns, pipe: i64, vbuf: i64, tex_id: i64) -> i32 {
    let Some(slot) = pipe_slot(s, pipe) else { return BAD_ARG };
    let vb = raw_buffer(vbuf);
    if vb.is_null() {
        return STALE;
    }
    // SAFETY: the pass is open; the pipeline is the cache's
    unsafe { (f.wgpuRenderPassEncoderSetPipeline)(s.pass, s.rpipes[slot].pipeline) };
    if tex_id != 0 {
        let Some(t) = raw_texture(tex_id) else { return STALE };
        // refuse ONLY the target being written right now: a second pass reads the first's output
        if tex_id == s.pass_target {
            return BAD_ARG;
        }
        let mut entries = [WGPUBindGroupEntry::default(), WGPUBindGroupEntry::default()];
        entries[0].binding = 0;
        entries[0].textureView = t.view;
        entries[1].binding = 1;
        entries[1].sampler = sampler_for(s, f, t.kind);
        let mut bgd = WGPUBindGroupDescriptor::default();
        bgd.layout = s.rpipes[slot].layout;
        bgd.entryCount = 2;
        bgd.entries = entries.as_ptr();
        // SAFETY: the device is live; bgd and its entries live for the call
        let bg = unsafe { (f.wgpuDeviceCreateBindGroup)(device_handle(), &bgd) };
        if bg.is_null() {
            return GPU_ERROR;
        }
        // SAFETY: the pass is open; bg is live (released after the submit)
        unsafe { (f.wgpuRenderPassEncoderSetBindGroup)(s.pass, 0, bg, 0, null()) };
        push_pass_bind_group(s, bg);
    }
    // SAFETY: the pass is open; vb is a live buffer
    unsafe { (f.wgpuRenderPassEncoderSetVertexBuffer)(s.pass, 0, vb, 0, u64::try_from(raw_buffer_size(vbuf)).unwrap_or(u64::MAX)) };
    OK
}

/// stzenginegpurenderdraw(nPipe, nVBuf, nFirst, nVerts, nTex): nVerts vertices of the buffer from nFirst; nTex a
/// sampled texture for a textured pipeline, 0 otherwise.
pub fn stz_gpu_render_draw(pipe: i64, vbuf: i64, first: f64, nverts: f64, tex_id: i64) -> Result<i32, String> {
    let mut s = state();
    if !is_avail() {
        count_fallback();
        return Ok(FALLBACK);
    }
    if !s.pass_open {
        return Ok(BAD_ARG);
    }
    if nverts < 1.0 {
        return Ok(BAD_ARG);
    }
    let Some(f) = wfns() else { return Ok(FALLBACK) };
    let st = bind_draw_state(&mut s, &f, pipe, vbuf, tex_id);
    if st != OK {
        return Ok(st);
    }
    let n = cut_u32(nverts, "the vertex count")?;
    let fv = cut_u32(first, "the first vertex")?;
    // SAFETY: the pass is open, its pipeline and vertex buffer set above
    unsafe { (f.wgpuRenderPassEncoderDraw)(s.pass, n, 1, fv, 0) };
    bump_counter(CTR_DRAW_COUNT, 1.0);
    Ok(OK)
}

/// stzenginegpurenderdrawindexed(nPipe, nVBuf, nIBuf, nIndices, nTex): nIndices u32 indices of the index buffer.
pub fn stz_gpu_render_draw_indexed(pipe: i64, vbuf: i64, ibuf: i64, nindices: f64, tex_id: i64) -> Result<i32, String> {
    let mut s = state();
    if !is_avail() {
        count_fallback();
        return Ok(FALLBACK);
    }
    if !s.pass_open {
        return Ok(BAD_ARG);
    }
    if nindices < 1.0 {
        return Ok(BAD_ARG);
    }
    let ib = raw_buffer(ibuf);
    if ib.is_null() {
        return Ok(STALE);
    }
    let Some(f) = wfns() else { return Ok(FALLBACK) };
    let st = bind_draw_state(&mut s, &f, pipe, vbuf, tex_id);
    if st != OK {
        return Ok(st);
    }
    let n = cut_u32(nindices, "the index count")?;
    // SAFETY (both): the pass is open, its pipeline and vertex buffer set above; ib is live
    unsafe {
        (f.wgpuRenderPassEncoderSetIndexBuffer)(s.pass, ib, WGPUIndexFormat_Uint32, 0, u64::try_from(raw_buffer_size(ibuf)).unwrap_or(u64::MAX));
        (f.wgpuRenderPassEncoderDrawIndexed)(s.pass, n, 1, 0, 0, 0);
    }
    bump_counter(CTR_DRAW_COUNT, 1.0);
    Ok(OK)
}

/// stzenginegpurenderend(): end the pass and submit once (inside a frame, the frame submits). BAD_ARG with no pass.
pub fn stz_gpu_render_end() -> i32 {
    let mut s = state();
    if !s.pass_open {
        return BAD_ARG;
    }
    s.pass_open = false;
    s.pass_target = 0;
    let Some(f) = wfns() else { return FALLBACK };
    // SAFETY (both): the pass this file opened, ended and released once
    unsafe {
        (f.wgpuRenderPassEncoderEnd)(s.pass);
        (f.wgpuRenderPassEncoderRelease)(s.pass);
    }
    s.pass = null_mut();
    // inside a frame the encoder is the frame's to finish, and the bind groups must outlive its submit
    if frame_open() {
        s.pass_enc = null_mut();
        s.pass_enc_borrowed = false;
        return OK;
    }
    let enc = s.pass_enc;
    // SAFETY (the block): the encoder this file made, finished, released and submitted once
    unsafe {
        let cmd = (f.wgpuCommandEncoderFinish)(enc, null());
        (f.wgpuCommandEncoderRelease)(enc);
        (f.wgpuQueueSubmit)(queue_handle(), 1, &cmd);
        (f.wgpuCommandBufferRelease)(cmd);
    }
    s.pass_enc = null_mut();
    s.pass_enc_borrowed = false;
    bump_counter(CTR_SUBMIT_COUNT, 1.0);
    release_pass_bind_groups(&mut s);
    OK
}

/// stzenginegpurenderactive(): 1 while a pass is open.
pub fn stz_gpu_render_active() -> i32 {
    i32::from(state().pass_open)
}

// ---- readback -----------------------------------------------------------------------------------------------------------

/// A render target's pixels as tight RGBA8 rows (w * h * 4 bytes, at most `cap`): a padded staging buffer for the
/// 256-byte row alignment, de-padded here. The status, and the bytes when it is OK.
pub fn stz_gpu_target_read(target_id: i64, cap: usize) -> (i32, Vec<u8>) {
    let mut s = state();
    ensure_registered(&mut s);
    if !is_avail() {
        count_fallback();
        return (FALLBACK, Vec::new());
    }
    if s.pass_open {
        return (BAD_ARG, Vec::new());
    }
    drop(s);
    let Some(t) = raw_texture(target_id) else { return (STALE, Vec::new()) };
    if t.kind != TEX_TARGET {
        return (BAD_ARG, Vec::new());
    }
    let w = usize::try_from(t.w).expect("a texture side");
    let h = usize::try_from(t.h).expect("a texture side");
    let row_bytes = w * 4;
    let tight = row_bytes * h;
    if cap < tight {
        return (BAD_ARG, Vec::new());
    }
    let bpr = row_bytes.div_ceil(256) * 256;
    let total = bpr * h;
    let Some(f) = wfns() else { return (FALLBACK, Vec::new()) };
    let mut sdesc = WGPUBufferDescriptor::default();
    sdesc.label = sv(b"stz_rb");
    sdesc.usage = WGPUBufferUsage_MapRead | WGPUBufferUsage_CopyDst;
    sdesc.size = u64::try_from(total).unwrap_or(u64::MAX);
    // SAFETY: the device is live; sdesc lives for the call
    let staging = unsafe { (f.wgpuDeviceCreateBuffer)(device_handle(), &sdesc) };
    if staging.is_null() {
        return (GPU_ERROR, Vec::new());
    }
    let r = read_staged(&f, &t, staging, w, h, bpr);
    // SAFETY: the staging buffer this function made, released once
    unsafe { (f.wgpuBufferRelease)(staging) };
    if r.0 == OK {
        bump_counter(CTR_TRANSFER_BYTES, f64_of_usize(tight));
    }
    r
}

fn read_staged(f: &Fns, t: &RawTexture, staging: WGPUBuffer, w: usize, h: usize, bpr: usize) -> (i32, Vec<u8>) {
    let total = bpr * h;
    let mut src = WGPUTexelCopyTextureInfo::default();
    src.texture = t.tex;
    let mut dst = WGPUTexelCopyBufferInfo::default();
    dst.layout.bytesPerRow = u32::try_from(bpr).expect("a row of a texture of at most 16,384 pixels");
    dst.layout.rowsPerImage = t.h;
    dst.buffer = staging;
    let ext = WGPUExtent3D { width: t.w, height: t.h, depthOrArrayLayers: 1 };
    // SAFETY (the block): the device, queue, texture and staging buffer are live; each object made here is released
    // once
    unsafe {
        let enc = (f.wgpuDeviceCreateCommandEncoder)(device_handle(), null());
        (f.wgpuCommandEncoderCopyTextureToBuffer)(enc, &src, &dst, &ext);
        let cmd = (f.wgpuCommandEncoderFinish)(enc, null());
        (f.wgpuCommandEncoderRelease)(enc);
        (f.wgpuQueueSubmit)(queue_handle(), 1, &cmd);
        (f.wgpuCommandBufferRelease)(cmd);
    }
    bump_counter(CTR_SUBMIT_COUNT, 1.0);
    set_map_flags(false, false);
    // SAFETY: staging is live; the map completes in the wait below
    let _ = unsafe { (f.wgpuBufferMapAsync)(staging, WGPUMapMode_Read, 0, total, map_callback()) };
    while !map_done() {
        // SAFETY (both): the device and instance are live
        let _ = unsafe { (f.wgpuDevicePoll)(device_handle(), 1, null()) };
        unsafe { (f.wgpuInstanceProcessEvents)(instance_handle()) };
    }
    if !map_ok() {
        return (GPU_ERROR, Vec::new());
    }
    // SAFETY: the buffer is mapped for reading over [0, total)
    let p = unsafe { (f.wgpuBufferGetConstMappedRange)(staging, 0, total) };
    if p.is_null() {
        return (GPU_ERROR, Vec::new());
    }
    // SAFETY: p points at the total mapped bytes, valid until the unmap below
    let bytes = unsafe { std::slice::from_raw_parts(p.cast::<u8>(), total) };
    let row_bytes = w * 4;
    let mut out = Vec::with_capacity(row_bytes * h);
    for y in 0..h {
        out.extend_from_slice(&bytes[y * bpr..y * bpr + row_bytes]);
    }
    // SAFETY: staging is mapped
    unsafe { (f.wgpuBufferUnmap)(staging) };
    (OK, out)
}

/// stzenginegputargetread(nTarget): the target's pixels, tight RGBA8 rows; the empty text on any failure (no device,
/// a stale id, a texture that is no target, an open pass).
pub fn target_read(id: i64) -> Vec<u8> {
    let w = gpu::stz_gpu_texture_width(id);
    let h = gpu::stz_gpu_texture_height(id);
    if w < 1.0 || h < 1.0 {
        return Vec::new();
    }
    let (Ok(wu), Ok(hu)) = (stz_gpucore::num::cut_usize(w, "the width"), stz_gpucore::num::cut_usize(h, "the height")) else {
        return Vec::new();
    };
    let (st, bytes) = stz_gpu_target_read(id, wu * hu * 4);
    if st != OK { Vec::new() } else { bytes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_formats() {
        let (a, stride) = parse_vertex_format(b"2,4").unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(stride, 24);
        assert_eq!(a[1].offset, 8);
        assert_eq!(a[1].shaderLocation, 1);
        assert_eq!(parse_vertex_format(b"3,,3,2").map(|x| x.1), Some(32));
        assert!(parse_vertex_format(b"").is_none());
        assert!(parse_vertex_format(b"5").is_none());
        assert!(parse_vertex_format(b"2,12").is_none());
        assert!(parse_vertex_format(b"1,1,1,1,1,1,1,1").is_some());
        assert!(parse_vertex_format(b"1,1,1,1,1,1,1,1,1").is_none());
    }

    #[test]
    fn with_no_device() {
        assert_eq!(stz_gpu_render_pipeline(b"x", b"2", 0.0), Ok(0));
        assert_eq!(stz_gpu_render_begin(1, 0.0, 0.0, 0.0, 1.0), FALLBACK);
        assert_eq!(stz_gpu_render_draw(1, 2, 0.0, 3.0, 0), Ok(FALLBACK));
        assert_eq!(stz_gpu_render_end(), BAD_ARG);
        assert_eq!(stz_gpu_render_active(), 0);
        assert!(target_read(5).is_empty());
    }
}
