//! stz_gpu -- the GPU plane's lifecycle layer (phase G1 of SOFTANZA_GPU_PLAN.md).
//!
//! What lives here, and why (each traced to a G0 measurement or a house law):
//!
//!   - DYNAMIC wgpu loading. wgpu_native.dll is resolved at Init() time via
//!     LoadLibrary, never at link time, so stz_gpu.dll ALWAYS loads. A machine
//!     without the runtime (or without any adapter) degrades to counted
//!     fallback -- CI has no GPU and every guard must pass there.
//!   - HANDLE TABLES, generation-keyed. Ring never sees a pointer: buffers and
//!     kernels are integer ids of the form (generation << 32) | (slot + 1). An
//!     evicted or freed buffer bumps its slot's generation, so a stale id is
//!     DETECTED (status STALE), never silently reused -- the ring_api handle
//!     cliff lesson, applied to VRAM.
//!   - BOUNDED VRAM CACHE, FIFO eviction. Ring has no destructors; explicit
//!     Free plus a budget is the only honest lifetime story (the stzList
//!     residency keystone). Creation that would exceed the budget evicts the
//!     OLDEST live buffer first, and every eviction is COUNTED (a bounded
//!     record must count what it drops).
//!   - WGSL COMPILE-CACHE keyed by kernel text hash. G0 measured pipeline
//!     compile at 5-34 ms cold vs 0.4 ms driver-warm; the cache turns repeat
//!     compiles into hits, and hits are counted separately from compiles so a
//!     guard can assert the MECHANISM (1 compile + N-1 hits), not the vibe.
//!   - TDR-SAFE TILING. Windows kills kernels at ~2 s. Every kernel compiled
//!     through this layer binds a layer-owned tile uniform at @binding(0)
//!     (struct StzTile { xoff: u32 } -- xoff counts WORKGROUPS along x); user
//!     buffers start at @binding(1). A dispatch whose total workgroup count
//!     exceeds the tile limit is split into multiple submits along x, with
//!     xoff advanced per tile. queue.writeBuffer/submit interleaving is
//!     queue-ordered, so ONE shared uniform buffer serves every tile.
//!   - CALIBRATION STORE. Thresholds are per-op-name, SET from measurement
//!     (G0's crossovers seed them; G3 recalibrates per install). ShouldDispatch
//!     answers the routing question and answers CPU whenever the GPU is absent
//!     or the op unknown -- conservative by construction. G0's clock-inversion
//!     finding stands: store WARM-MIN numbers, not sustained.
//!   - INSTRUMENTS with house names: gpu.dispatch.ms, gpu.transfer.bytes,
//!     gpu.fallback.count (counter indices below). Fallback increments ONLY
//!     when an op that was asked for could not run on the device.
//!
//! Threading: single-threaded by contract, like every other bridge -- the Ring
//! VM is the only caller.

const std = @import("std");
const builtin = @import("builtin");
// pub: gpu_render.zig (GR1) must share THIS @cImport -- a second @cImport of
// the same headers is a distinct type universe and nothing would assign.
pub const c = @cImport({
    @cInclude("webgpu/webgpu.h");
    @cInclude("webgpu/wgpu.h");
});

const alloc = std.heap.c_allocator;

// ---------------------------------------------------------------- status codes
// Kept as plain ints; the Ring face documents them.
pub const OK: i32 = 0;
pub const FALLBACK: i32 = 1; // no device (not initialized / lost / no runtime)
pub const STALE: i32 = 2; // generation mismatch: buffer was evicted or freed
pub const BAD_ARG: i32 = 3;
pub const TOO_LARGE: i32 = 4; // exceeds device limits or the whole VRAM budget
pub const GPU_ERROR: i32 = 5; // device-side validation/internal error captured

// ---------------------------------------------------------------- counters
pub const CTR_DISPATCH_COUNT = 0; // gpu.dispatch.count
pub const CTR_DISPATCH_MS = 1; // gpu.dispatch.ms (submit-side wall time, total)
pub const CTR_TRANSFER_BYTES = 2; // gpu.transfer.bytes (upload + readback)
pub const CTR_FALLBACK_COUNT = 3; // gpu.fallback.count
pub const CTR_COMPILE_COUNT = 4; // real WGSL->pipeline compiles
pub const CTR_COMPILE_HITS = 5; // compile-cache hits
pub const CTR_SUBMIT_COUNT = 6; // queue submits (tiling multiplies these)
pub const CTR_EVICT_COUNT = 7; // buffers evicted by the VRAM bound
pub const CTR_BUFFER_LIVE = 8; // live device buffers right now
pub const CTR_GPU_ERRORS = 9; // uncaptured device errors
// GR1 render lifecycle (indices are a public contract -- append, never renumber)
pub const CTR_RPIPE_COMPILE = 10; // real WGSL->render-pipeline compiles
pub const CTR_RPIPE_HITS = 11; // render-pipeline cache hits
pub const CTR_DRAW_COUNT = 12; // draw calls encoded
pub const CTR_TEXTURE_LIVE = 13; // live textures/targets right now
pub const CTR_VARIANT_DISPATCH = 14; // gpu.variant.count -- dispatches served by a non-generic op VARIANT (GK2)
const N_COUNTERS = 15;

/// A write staged by wgpuQueueWriteBuffer reaches the device only with the next submit. Until then the buffer it
/// names AND wgpu's staging copy stay alive, even after BufferFree drops the engine's reference. Set by every
/// upload, cleared by every counted submit; Sync sends an empty submit while it is set.
var writes_pending: bool = false;

var counters: [N_COUNTERS]f64 = @splat(0);

// ---------------------------------------------------------------- wgpu, loaded at runtime
// Only the functions the lifecycle needs. Field name == exported symbol name;
// loadWgpu resolves every field or fails as a unit (no half-loaded state).
pub const Fns = struct {
    wgpuCreateInstance: *const @TypeOf(c.wgpuCreateInstance),
    wgpuInstanceRelease: *const @TypeOf(c.wgpuInstanceRelease),
    wgpuInstanceProcessEvents: *const @TypeOf(c.wgpuInstanceProcessEvents),
    wgpuInstanceEnumerateAdapters: *const @TypeOf(c.wgpuInstanceEnumerateAdapters),
    wgpuAdapterGetInfo: *const @TypeOf(c.wgpuAdapterGetInfo),
    wgpuAdapterInfoFreeMembers: *const @TypeOf(c.wgpuAdapterInfoFreeMembers),
    wgpuAdapterRequestDevice: *const @TypeOf(c.wgpuAdapterRequestDevice),
    wgpuDeviceGetQueue: *const @TypeOf(c.wgpuDeviceGetQueue),
    wgpuDeviceCreateBuffer: *const @TypeOf(c.wgpuDeviceCreateBuffer),
    wgpuDeviceCreateShaderModule: *const @TypeOf(c.wgpuDeviceCreateShaderModule),
    wgpuDeviceCreateComputePipeline: *const @TypeOf(c.wgpuDeviceCreateComputePipeline),
    wgpuDeviceCreateCommandEncoder: *const @TypeOf(c.wgpuDeviceCreateCommandEncoder),
    wgpuDeviceCreateBindGroup: *const @TypeOf(c.wgpuDeviceCreateBindGroup),
    wgpuDevicePoll: *const @TypeOf(c.wgpuDevicePoll),
    wgpuDeviceRelease: *const @TypeOf(c.wgpuDeviceRelease),
    wgpuDeviceDestroy: *const @TypeOf(c.wgpuDeviceDestroy),
    wgpuQueueSubmit: *const @TypeOf(c.wgpuQueueSubmit),
    wgpuQueueWriteBuffer: *const @TypeOf(c.wgpuQueueWriteBuffer),
    wgpuQueueRelease: *const @TypeOf(c.wgpuQueueRelease),
    wgpuBufferMapAsync: *const @TypeOf(c.wgpuBufferMapAsync),
    wgpuBufferGetConstMappedRange: *const @TypeOf(c.wgpuBufferGetConstMappedRange),
    wgpuBufferUnmap: *const @TypeOf(c.wgpuBufferUnmap),
    wgpuBufferRelease: *const @TypeOf(c.wgpuBufferRelease),
    wgpuShaderModuleRelease: *const @TypeOf(c.wgpuShaderModuleRelease),
    wgpuComputePipelineGetBindGroupLayout: *const @TypeOf(c.wgpuComputePipelineGetBindGroupLayout),
    wgpuComputePipelineRelease: *const @TypeOf(c.wgpuComputePipelineRelease),
    wgpuBindGroupLayoutRelease: *const @TypeOf(c.wgpuBindGroupLayoutRelease),
    wgpuBindGroupRelease: *const @TypeOf(c.wgpuBindGroupRelease),
    wgpuCommandEncoderBeginComputePass: *const @TypeOf(c.wgpuCommandEncoderBeginComputePass),
    wgpuCommandEncoderCopyBufferToBuffer: *const @TypeOf(c.wgpuCommandEncoderCopyBufferToBuffer),
    wgpuCommandEncoderFinish: *const @TypeOf(c.wgpuCommandEncoderFinish),
    wgpuCommandEncoderRelease: *const @TypeOf(c.wgpuCommandEncoderRelease),
    wgpuComputePassEncoderSetPipeline: *const @TypeOf(c.wgpuComputePassEncoderSetPipeline),
    wgpuComputePassEncoderSetBindGroup: *const @TypeOf(c.wgpuComputePassEncoderSetBindGroup),
    wgpuComputePassEncoderDispatchWorkgroups: *const @TypeOf(c.wgpuComputePassEncoderDispatchWorkgroups),
    wgpuComputePassEncoderEnd: *const @TypeOf(c.wgpuComputePassEncoderEnd),
    wgpuComputePassEncoderRelease: *const @TypeOf(c.wgpuComputePassEncoderRelease),
    wgpuCommandBufferRelease: *const @TypeOf(c.wgpuCommandBufferRelease),
    // GK0 the checker: GPU-side timestamps as the SECOND clock (feature-gated
    // at device creation; absent = one clock, recorded, never a failure)
    wgpuAdapterHasFeature: *const @TypeOf(c.wgpuAdapterHasFeature),
    wgpuDeviceCreateQuerySet: *const @TypeOf(c.wgpuDeviceCreateQuerySet),
    wgpuQuerySetRelease: *const @TypeOf(c.wgpuQuerySetRelease),
    wgpuCommandEncoderResolveQuerySet: *const @TypeOf(c.wgpuCommandEncoderResolveQuerySet),
    wgpuQueueGetTimestampPeriod: *const @TypeOf(c.wgpuQueueGetTimestampPeriod),
    // GR1 render surface (same DLL exports them all; resolved as a unit)
    wgpuDeviceCreateTexture: *const @TypeOf(c.wgpuDeviceCreateTexture),
    wgpuTextureCreateView: *const @TypeOf(c.wgpuTextureCreateView),
    wgpuTextureViewRelease: *const @TypeOf(c.wgpuTextureViewRelease),
    wgpuTextureRelease: *const @TypeOf(c.wgpuTextureRelease),
    wgpuDeviceCreateSampler: *const @TypeOf(c.wgpuDeviceCreateSampler),
    wgpuSamplerRelease: *const @TypeOf(c.wgpuSamplerRelease),
    wgpuDeviceCreateRenderPipeline: *const @TypeOf(c.wgpuDeviceCreateRenderPipeline),
    wgpuRenderPipelineGetBindGroupLayout: *const @TypeOf(c.wgpuRenderPipelineGetBindGroupLayout),
    wgpuRenderPipelineRelease: *const @TypeOf(c.wgpuRenderPipelineRelease),
    wgpuCommandEncoderBeginRenderPass: *const @TypeOf(c.wgpuCommandEncoderBeginRenderPass),
    wgpuCommandEncoderCopyTextureToBuffer: *const @TypeOf(c.wgpuCommandEncoderCopyTextureToBuffer),
    wgpuRenderPassEncoderSetPipeline: *const @TypeOf(c.wgpuRenderPassEncoderSetPipeline),
    wgpuRenderPassEncoderSetBindGroup: *const @TypeOf(c.wgpuRenderPassEncoderSetBindGroup),
    wgpuRenderPassEncoderSetVertexBuffer: *const @TypeOf(c.wgpuRenderPassEncoderSetVertexBuffer),
    wgpuRenderPassEncoderSetIndexBuffer: *const @TypeOf(c.wgpuRenderPassEncoderSetIndexBuffer),
    wgpuRenderPassEncoderDraw: *const @TypeOf(c.wgpuRenderPassEncoderDraw),
    wgpuRenderPassEncoderDrawIndexed: *const @TypeOf(c.wgpuRenderPassEncoderDrawIndexed),
    wgpuRenderPassEncoderEnd: *const @TypeOf(c.wgpuRenderPassEncoderEnd),
    wgpuRenderPassEncoderRelease: *const @TypeOf(c.wgpuRenderPassEncoderRelease),
    wgpuQueueWriteTexture: *const @TypeOf(c.wgpuQueueWriteTexture),
    // GR5 presentation. Resolved with the rest: a wgpu_native that can
    // render can also present, so a partial table is not a state worth
    // modelling.
    wgpuInstanceCreateSurface: *const @TypeOf(c.wgpuInstanceCreateSurface),
    wgpuSurfaceGetCapabilities: *const @TypeOf(c.wgpuSurfaceGetCapabilities),
    wgpuSurfaceCapabilitiesFreeMembers: *const @TypeOf(c.wgpuSurfaceCapabilitiesFreeMembers),
    wgpuSurfaceConfigure: *const @TypeOf(c.wgpuSurfaceConfigure),
    wgpuSurfaceUnconfigure: *const @TypeOf(c.wgpuSurfaceUnconfigure),
    wgpuSurfaceGetCurrentTexture: *const @TypeOf(c.wgpuSurfaceGetCurrentTexture),
    wgpuSurfacePresent: *const @TypeOf(c.wgpuSurfacePresent),
    wgpuSurfaceRelease: *const @TypeOf(c.wgpuSurfaceRelease),
};

var fns: Fns = undefined;
var wgpu_lib: ?std.DynLib = null;

fn loadWgpu(path: []const u8) bool {
    if (wgpu_lib != null) return true;
    var dl = std.DynLib.open(path) catch return false;
    inline for (@typeInfo(Fns).@"struct".fields) |f| {
        @field(fns, f.name) = dl.lookup(f.type, f.name) orelse {
            dl.close();
            return false;
        };
    }
    wgpu_lib = dl;
    return true;
}

// ---------------------------------------------------------------- device state
var instance: c.WGPUInstance = null;
var adapters: []c.WGPUAdapter = &.{};
var device: c.WGPUDevice = null;
var queue: c.WGPUQueue = null;
var tile_uniform: c.WGPUBuffer = null; // the ONE shared StzTile uniform
pub const PARAMS_BYTES: usize = 64;
var params_uniform: c.WGPUBuffer = null; // shared op-params uniform (see dispatch_params)
var available = false;
var selected_adapter: i32 = -1;

// GK0: timestamp queries. Requested when the adapter advertises them; a
// device that refuses the request is re-requested WITHOUT (one clock).
const ts_feats = [_]c.WGPUFeatureName{c.WGPUFeatureName_TimestampQuery};
var g_timestamps = false;
// GK5: shader-f16, requested when the adapter offers it (a device that refuses
// it is re-requested without it, then without timestamps); subgroups NOTED,
// never requested -- nothing here uses them yet.
var g_feats: [2]c.WGPUFeatureName = undefined;
var g_f16 = false;
var g_f16_offered = false;
var g_subgroups_offered = false;
/// The device on this adapter was granted shader-f16: `enable f16;` compiles.
pub fn hasF16() bool {
    return available and g_f16;
}
/// GK5: the adapter's features as this device met them. which: 0 shader-f16
/// offered, 1 shader-f16 granted, 2 subgroups offered, 3 timestamps granted.
pub fn stz_gpu_feature(which: i32) callconv(.c) i32 {
    return switch (which) {
        0 => @intFromBool(g_f16_offered),
        1 => @intFromBool(available and g_f16),
        2 => @intFromBool(g_subgroups_offered),
        3 => @intFromBool(available and g_timestamps),
        else => 0,
    };
}
/// Set by the checker around ONE immediate dispatch: the compute pass then
/// writes begin/end timestamps into this query set. Null = plain pass.
pub var g_pass_ts: ?*const c.WGPUPassTimestampWrites = null;
pub fn hasTimestamps() bool {
    return available and g_timestamps;
}

// TWO ERROR SLOTS, NOT ONE (2026-09-10). A shader that fails validation
// raises TWO uncaptured errors in a row: the parser's ("name `target` is a
// reserved keyword", with the line) and then the pipeline's ("ShaderModule
// with 'stz_kernel' label is invalid"). One slot kept the second -- the
// symptom -- and hid the first -- the cause -- and GS6b lost three rebuilds
// reading it. The FIRST error since the last clear is kept beside the last;
// a kernel compile clears both before it starts, so after a refusal the
// first slot names the line. The buffers are sized for a naga message.
var last_error_buf: [2048]u8 = @splat(0);
var last_error_len: usize = 0;
var first_error_buf: [2048]u8 = @splat(0);
var first_error_len: usize = 0;

fn setLastError(msg: []const u8) void {
    const n = @min(msg.len, last_error_buf.len);
    @memcpy(last_error_buf[0..n], msg[0..n]);
    last_error_len = n;
    if (first_error_len == 0 and n > 0) {
        @memcpy(first_error_buf[0..n], msg[0..n]);
        first_error_len = n;
    }
}

/// Forget both slots -- the start of anything whose first error is the
/// one worth reading.
pub fn clearErrors() void {
    last_error_len = 0;
    first_error_len = 0;
}

pub fn lastError() []const u8 {
    return last_error_buf[0..last_error_len];
}

/// The first error since the last clear: the CAUSE where lastError() is
/// the symptom that followed it.
pub fn firstError() []const u8 {
    return first_error_buf[0..first_error_len];
}

pub fn stz_gpu_error_clear() callconv(.c) void {
    clearErrors();
}

fn sv(s: []const u8) c.WGPUStringView {
    return .{ .data = s.ptr, .length = s.len };
}

fn svSlice(v: c.WGPUStringView) []const u8 {
    if (v.data == null) return "";
    if (v.length == std.math.maxInt(usize)) return std.mem.span(@as([*:0]const u8, @ptrCast(v.data)));
    return v.data[0..v.length];
}

var g_device_ready = false;
var g_requested_device: c.WGPUDevice = null;

fn onDevice(status: c.WGPURequestDeviceStatus, dev: c.WGPUDevice, message: c.WGPUStringView, _: ?*anyopaque, _: ?*anyopaque) callconv(.c) void {
    if (status == c.WGPURequestDeviceStatus_Success) {
        g_requested_device = dev;
    } else {
        setLastError(svSlice(message));
    }
    g_device_ready = true;
}

fn onUncapturedError(_: [*c]const c.WGPUDevice, _: c.WGPUErrorType, message: c.WGPUStringView, _: ?*anyopaque, _: ?*anyopaque) callconv(.c) void {
    counters[CTR_GPU_ERRORS] += 1;
    const m = svSlice(message);
    setLastError(m);
    // A lost device reports itself HERE (every object it is asked to make is an error that names it) even when
    // the device-lost callback is never delivered, which is what a device destroyed under us does (probed
    // 2026-11-06, in every callback mode). The next submit would abort the process, so the flag goes down now.
    if (std.mem.indexOf(u8, m, "is lost") != null) available = false;
}

fn onDeviceLost(_: [*c]const c.WGPUDevice, _: c.WGPUDeviceLostReason, message: c.WGPUStringView, _: ?*anyopaque, _: ?*anyopaque) callconv(.c) void {
    // TDR / driver reset / teardown: from here on every op is a counted
    // fallback until a fresh Init. (During Shutdown this fires too -- benign,
    // available is already false by then.)
    if (available) {
        counters[CTR_GPU_ERRORS] += 1;
        setLastError(svSlice(message));
        available = false;
    }
}

var g_map_done = false;
var g_map_ok = false;

fn onMap(status: c.WGPUMapAsyncStatus, message: c.WGPUStringView, _: ?*anyopaque, _: ?*anyopaque) callconv(.c) void {
    g_map_ok = status == c.WGPUMapAsyncStatus_Success;
    if (!g_map_ok) setLastError(svSlice(message));
    g_map_done = true;
}

// ---------------------------------------------------------------- buffer table
// Slot ids: (generation << 32) | (slot_index + 1). Generation bumps on free
// AND on eviction, so both produce STALE, and 0 is never a valid id.
const BufferSlot = struct {
    buf: c.WGPUBuffer = null,
    size: usize = 0,
    gen: u32 = 1,
    live: bool = false,
    birth: u64 = 0, // creation order for FIFO eviction
};

var buffers: std.ArrayList(BufferSlot) = .{};
var birth_counter: u64 = 0;
var vram_budget: usize = 1 << 30; // 1 GB default; the face calibrates this
var vram_in_use: usize = 0;

fn makeId(slot: usize, gen: u32) i64 {
    return (@as(i64, gen) << 32) | @as(i64, @intCast(slot + 1));
}

fn slotOf(id: i64) ?usize {
    const idx = id & 0xffff_ffff;
    if (idx <= 0 or idx > @as(i64, @intCast(buffers.items.len))) return null;
    const slot: usize = @intCast(idx - 1);
    const gen: u32 = @intCast((id >> 32) & 0xffff_ffff);
    if (!buffers.items[slot].live or buffers.items[slot].gen != gen) return null;
    return slot;
}

fn destroySlot(slot: usize) void {
    const s = &buffers.items[slot];
    if (s.buf) |b| fns.wgpuBufferRelease(b);
    s.buf = null;
    s.live = false;
    s.gen +%= 1;
    vram_in_use -= s.size;
    s.size = 0;
    counters[CTR_BUFFER_LIVE] -= 1;
}

// ---------------------------------------------------------------- texture table
// GR1: textures and render targets join the SAME discipline -- gen-keyed ids
// (their own table, so a texture id and a buffer id are separate namespaces,
// like kernels), the SAME vram budget, and FIFO eviction ACROSS both kinds.
pub const TEX_TARGET: i32 = 0; // offscreen render target (RenderAttachment|CopySrc)
pub const TEX_NEAREST: i32 = 1; // sampled texture, nearest filtering
pub const TEX_LINEAR: i32 = 2; // sampled texture, linear filtering
pub const TEX_SRGB: i32 = 4; // sampled, linear filtering, and the texels
// are sRGB-ENCODED so the sampler decodes them to linear on read.
//
// THIS EXISTS BECAUSE THE GUI PLANE'S FIRST IN-SCENE PANEL LOOKED WRONG.
// gpu_wgsl deliberately does NOT linearise a sample() -- it recorded that
// "texture colour space is a FORMAT decision (an sRGB texture view lets
// the sampler do it) and is its own measurement, not this one." That
// measurement came due the moment a panel's pixels became a texture: the
// canvas hands over sRGB-encoded bytes, the shader treated them as
// linear, and the fragment tail encoded them to sRGB a SECOND time. A
// near-black #0d1219 background rendered as mid slate. Every colour in
// the interface was wrong, and no assertion could have said so -- it took
// looking at the picture.
//
// TEX_LINEAR stays as it was, because a texture holding DATA (a height
// field, a mask, a lookup) must not be gamma-decoded. The distinction is
// what the texels MEAN, which is why it is a kind and not a flag.
pub const TEX_DEPTH: i32 = 3; // depth buffer, Depth32Float (GR3; never sampled,
// never read back -- it exists so the GPU can decide what is in front)

/// EVERY render pass is multisampled, at this count, and that uniformity
/// is the design decision rather than an implementation detail. A pass and
/// the pipelines drawn in it must agree on their sample count; letting
/// some targets be multisampled and others not means two variants of every
/// pipeline and a mismatch that surfaces as a validation error in whichever
/// consumer was tested least. One count everywhere cannot disagree with
/// itself. WebGPU guarantees 4 is supported.
///
/// Measured before building it: a diagonal line rendered with 2 distinct
/// grey levels -- no anti-aliasing at all, on every line of every diagram,
/// chart and 3D scene this engine has ever drawn. Text was always fine
/// (184 levels) because glyphs come from a rasteriser, not from geometry.
pub const MSAA_SAMPLES: u32 = 4;

const TextureSlot = struct {
    tex: c.WGPUTexture = null,
    view: c.WGPUTextureView = null,
    // The multisampled companion a target is actually drawn into, created
    // on first use and resolved into `view` when the pass ends. Lazy
    // because a texture that is only ever SAMPLED never needs one, and
    // eager allocation would quadruple the memory of every atlas.
    ms_tex: c.WGPUTexture = null,
    ms_view: c.WGPUTextureView = null,
    w: u32 = 0,
    h: u32 = 0,
    kind: i32 = 0,
    bytes: usize = 0,
    gen: u32 = 1,
    live: bool = false,
    birth: u64 = 0,
    // GR5: a swapchain frame adopted for one frame. It is NOT ours to
    // budget (the surface allocated it) and it must NEVER be evicted --
    // eviction mid-frame would free the thing being drawn into.
    pinned: bool = false,
};

var textures: std.ArrayList(TextureSlot) = .{};

fn texSlotOf(id: i64) ?usize {
    const idx = id & 0xffff_ffff;
    if (idx <= 0 or idx > @as(i64, @intCast(textures.items.len))) return null;
    const slot: usize = @intCast(idx - 1);
    const gen: u32 = @intCast((id >> 32) & 0xffff_ffff);
    if (!textures.items[slot].live or textures.items[slot].gen != gen) return null;
    return slot;
}

fn destroyTextureSlot(slot: usize) void {
    const s = &textures.items[slot];
    if (s.view) |v| fns.wgpuTextureViewRelease(v);
    if (s.tex) |t| fns.wgpuTextureRelease(t);
    // the multisampled companion dies with its target -- it is four times
    // the size, so leaking it leaks four times as fast
    if (s.ms_view) |v| fns.wgpuTextureViewRelease(v);
    if (s.ms_tex) |x| fns.wgpuTextureRelease(x);
    s.ms_view = null;
    s.ms_tex = null;
    s.view = null;
    s.tex = null;
    s.live = false;
    s.pinned = false;
    s.gen +%= 1;
    vram_in_use -= s.bytes;
    s.bytes = 0;
    counters[CTR_TEXTURE_LIVE] -= 1;
}

/// FIFO across live buffers AND textures: evict the oldest until `need` fits
/// the budget. Returns false if even an empty cache cannot fit it.
fn evictUntilFits(need: usize) bool {
    if (need > vram_budget) return false;
    while (vram_in_use + need > vram_budget) {
        var oldest_buf: ?usize = null;
        var oldest_tex: ?usize = null;
        var oldest_birth: u64 = std.math.maxInt(u64);
        for (buffers.items, 0..) |s, i| {
            if (s.live and s.birth < oldest_birth) {
                oldest_birth = s.birth;
                oldest_buf = i;
            }
        }
        for (textures.items, 0..) |s, i| {
            if (s.live and !s.pinned and s.birth < oldest_birth) {
                oldest_birth = s.birth;
                oldest_tex = i;
                oldest_buf = null;
            }
        }
        if (oldest_tex) |t| {
            destroyTextureSlot(t);
        } else if (oldest_buf) |bslot| {
            destroySlot(bslot);
        } else return false;
        counters[CTR_EVICT_COUNT] += 1;
    }
    return true;
}

// ---------------------------------------------------------------- kernel cache
const KernelSlot = struct {
    pipeline: c.WGPUComputePipeline = null,
    layout: c.WGPUBindGroupLayout = null,
    hash: u64 = 0,
    len: usize = 0,
};

var kernels: std.ArrayList(KernelSlot) = .{};

// ---------------------------------------------------------------- calibration store
// Op name -> crossover threshold (problem size n at which the GPU starts
// winning, warm-min basis). In-memory; the Ring face persists across runs.
// `explicit`: set in THIS process (a face, a guard, a tuner) rather than
// filled from a persisted file. The authority order G5 wrote -- explicit >
// persisted > seed -- needs the flag once shapes exist (GK1 below).
const CalibEntry = struct { hash: u64, threshold: f64, explicit: bool };
var calib: std.ArrayList(CalibEntry) = .{};

// ---------------------------------------------------------------- shaped calibration store (GK1)
// (op, n-class, d-class) -> the MEASURED cpu/gpu ratio for that shape class.
// Classes are powers-of-two ceilings, so the store stays a small table and a
// shape off the ladder still lands in a class. The ratio is data; the ONE
// margin lives in the gate. ratio 0 = unmeasured (setting 0 clears).
const ShapedEntry = struct { hash: u64, cn: u8, cd: u8, ratio: f64, explicit: bool };
var calib_shaped: std.ArrayList(ShapedEntry) = .{};
pub const CALIB_MARGIN: f64 = 1.3; // the GPU must win by this much to be routed to

// ---------------------------------------------------------------- tiling
var tile_limit: u32 = 32768; // max workgroups per submit. From G0: 16384 wg of
// 2048^2-matmul weight = 65 ms (3050) / 275 ms (iGPU); 2x that stays far under
// the 2 s TDR watchdog on both populations. Configurable; G2 refines per op.

// ---------------------------------------------------------------- public API

/// An instance restricted to `backends` (a WGPUInstanceBackend mask; All = 0).
fn createInstance(backends: c.WGPUInstanceBackend) c.WGPUInstance {
    var extras = std.mem.zeroes(c.WGPUInstanceExtras);
    extras.chain.sType = c.WGPUSType_InstanceExtras;
    extras.backends = backends;
    var idesc = std.mem.zeroes(c.WGPUInstanceDescriptor);
    idesc.nextInChain = @ptrCast(&extras.chain);
    return fns.wgpuCreateInstance(&idesc);
}

pub fn stz_gpu_init(path: [*:0]const u8) callconv(.c) i32 {
    if (available) return 1;
    // A device LOST under us (a TDR, a driver reset): `available` is already false, but the dead device's
    // buffer table, kernels, uniform pools and the layers' device objects are all still here. Clean the dead
    // one up before opening the next, as Shutdown and a change of adapter already do, so no id of the dead
    // device can name a resource on the new one. DEFENSIVE: the 2026-11-06 abort that was reproduced came from
    // a submit to a device nobody had noticed was gone (deviceAlive fixes that), and this cleanup was NOT
    // shown necessary by removing it and re-running the loss scene.
    if (device != null) closeDevice();
    clearErrors();
    if (!loadWgpu(std.mem.span(path))) {
        setLastError("wgpu runtime not loadable");
        return 0;
    }
    // THE INSTANCE ASKS VULKAN FIRST (2026-09-11). An instance over ALL backends
    // enumerates D3D12 and GL as well, and on this machine that enumeration
    // cost 450 ms warm and 2.3 s cold while every adapter it ever picked came
    // from Vulkan (both the RTX 3050 and the Intel iGPU). A Vulkan-only
    // instance enumerates in 3 ms and Init lands at ~240 ms instead of 0.65-2.5 s
    // -- the first picture, the first seam, the first Wake all paid it. A
    // machine whose Vulkan lists nothing (a driver without it) falls back to
    // the all-backends instance, exactly the behaviour this replaced.
    if (instance == null) {
        instance = createInstance(c.WGPUInstanceBackend_Vulkan);
        if (instance == null) {
            setLastError("wgpuCreateInstance failed");
            return 0;
        }
    }
    if (adapters.len == 0) {
        var count = fns.wgpuInstanceEnumerateAdapters(instance, null, null);
        if (count == 0) {
            fns.wgpuInstanceRelease(instance);
            instance = createInstance(c.WGPUInstanceBackend_All);
            if (instance == null) {
                setLastError("wgpuCreateInstance failed");
                return 0;
            }
            count = fns.wgpuInstanceEnumerateAdapters(instance, null, null);
        }
        if (count == 0) {
            setLastError("no adapters");
            return 0;
        }
        adapters = alloc.alloc(c.WGPUAdapter, count) catch return 0;
        _ = fns.wgpuInstanceEnumerateAdapters(instance, null, adapters.ptr);
    }
    // Default adapter: first discrete, else adapter 0. (Vulkan and D3D12 both
    // enumerate; first-discrete lands on the 3050-class card when present.)
    var pick: usize = 0;
    for (adapters, 0..) |a, i| {
        var info = std.mem.zeroes(c.WGPUAdapterInfo);
        _ = fns.wgpuAdapterGetInfo(a, &info);
        const discrete = info.adapterType == c.WGPUAdapterType_DiscreteGPU;
        fns.wgpuAdapterInfoFreeMembers(info);
        if (discrete) {
            pick = i;
            break;
        }
    }
    return openDeviceOn(pick);
}

/// Opens the device on adapter `idx` under the GPU LEASE (RADAR-GPU-OWNER-01): one process at a time owns an
/// adapter, so a second process waits for it, then runs without a device, as on a machine without a GPU,
/// and says so in its last error. Two processes computing on the RTX 3050 at once crashed the driver on
/// 2026-11-03 (a segfault under nvoglv64.dll, "Parent device is lost"); the lease makes that a wait.
fn openDeviceOn(idx: usize) i32 {
    if (idx >= adapters.len) return 0;
    if (!acquireLease(idx)) return 0;
    const r = openDeviceOnLeased(idx);
    if (r == 0) releaseLease();
    return r;
}

fn openDeviceOnLeased(idx: usize) i32 {
    var desc = std.mem.zeroes(c.WGPUDeviceDescriptor);
    desc.label = sv("stz_gpu");
    desc.uncapturedErrorCallbackInfo = .{ .nextInChain = null, .callback = onUncapturedError, .userdata1 = null, .userdata2 = null };
    // SPONTANEOUS, not AllowProcessEvents: the loss must be known the moment it happens. In process-events mode
    // the callback was never delivered after a destroyed device (probed 2026-11-06), so `available` stayed true
    // and the next queue submit named a dead device and aborted the process. The callback only clears a flag and
    // counts, so running it on whatever thread wgpu loses the device on is safe.
    desc.deviceLostCallbackInfo = .{ .nextInChain = null, .mode = c.WGPUCallbackMode_AllowSpontaneous, .callback = onDeviceLost, .userdata1 = null, .userdata2 = null };
    const cbinfo = c.WGPURequestDeviceCallbackInfo{
        .nextInChain = null,
        .mode = c.WGPUCallbackMode_AllowProcessEvents,
        .callback = onDevice,
        .userdata1 = null,
        .userdata2 = null,
    };
    g_timestamps = fns.wgpuAdapterHasFeature(adapters[idx], c.WGPUFeatureName_TimestampQuery) != 0;
    g_f16_offered = fns.wgpuAdapterHasFeature(adapters[idx], c.WGPUFeatureName_ShaderF16) != 0;
    g_subgroups_offered = fns.wgpuAdapterHasFeature(adapters[idx], c.WGPUFeatureName_Subgroups) != 0;
    g_f16 = g_f16_offered;
    while (true) {
        var nf: usize = 0;
        if (g_timestamps) {
            g_feats[nf] = c.WGPUFeatureName_TimestampQuery;
            nf += 1;
        }
        if (g_f16) {
            g_feats[nf] = c.WGPUFeatureName_ShaderF16;
            nf += 1;
        }
        desc.requiredFeatureCount = nf;
        desc.requiredFeatures = if (nf > 0) &g_feats else null;
        g_device_ready = false;
        g_requested_device = null;
        _ = fns.wgpuAdapterRequestDevice(adapters[idx], &desc, cbinfo);
        while (!g_device_ready) fns.wgpuInstanceProcessEvents(instance);
        if (g_requested_device != null) break;
        // advertised, then refused: drop shader-f16 first, then the second clock
        if (g_f16) {
            g_f16 = false;
            continue;
        }
        if (g_timestamps) {
            g_timestamps = false;
            continue;
        }
        break;
    }
    device = g_requested_device orelse return 0;
    queue = fns.wgpuDeviceGetQueue(device);
    if (queue == null) return 0;

    var tdesc = std.mem.zeroes(c.WGPUBufferDescriptor);
    tdesc.label = sv("stz_tile");
    tdesc.usage = c.WGPUBufferUsage_Uniform | c.WGPUBufferUsage_CopyDst;
    tdesc.size = 16;
    tile_uniform = fns.wgpuDeviceCreateBuffer(device, &tdesc);
    if (tile_uniform == null) return 0;

    var pdesc2 = std.mem.zeroes(c.WGPUBufferDescriptor);
    pdesc2.label = sv("stz_params");
    pdesc2.usage = c.WGPUBufferUsage_Uniform | c.WGPUBufferUsage_CopyDst;
    pdesc2.size = PARAMS_BYTES;
    params_uniform = fns.wgpuDeviceCreateBuffer(device, &pdesc2);
    if (params_uniform == null) return 0;

    selected_adapter = @intCast(idx);
    available = true;
    return 1;
}

/// Tear down device-scoped state (buffers, kernels, tile uniform, device).
/// Keeps the instance + adapter list so SelectAdapter/Init can rebuild.
fn closeDevice() void {
    writes_pending = false; // the writes die with the queue that held them
    if (!available and device == null) {
        releaseLease();
        return;
    }
    available = false;
    runCloseHooks(); // render/scene layers: abort pass, drop device objects
    for (buffers.items, 0..) |s, i| {
        if (s.live) destroySlot(i);
    }
    for (textures.items, 0..) |s, i| {
        if (s.live) destroyTextureSlot(i);
    }
    for (kernels.items) |*k| {
        if (k.layout) |l| fns.wgpuBindGroupLayoutRelease(l);
        if (k.pipeline) |p| fns.wgpuComputePipelineRelease(p);
        k.pipeline = null;
        k.layout = null;
    }
    kernels.clearRetainingCapacity();
    if (g_batching) {
        // a device going away mid-batch: drop the encoding, keep no dangling
        // references (nothing was submitted, so nothing is owed)
        g_batching = false;
        if (g_batch_pass) |p| fns.wgpuComputePassEncoderRelease(p);
        if (g_batch_enc) |e| fns.wgpuCommandEncoderRelease(e);
        g_batch_pass = null;
        g_batch_enc = null;
        for (0..g_batch_n) |i| {
            if (g_batch_bgs[i]) |bg| fns.wgpuBindGroupRelease(bg);
            g_batch_bgs[i] = null;
        }
        g_batch_n = 0;
    }
    releasePool();
    if (tile_uniform) |t| fns.wgpuBufferRelease(t);
    tile_uniform = null;
    if (params_uniform) |t| fns.wgpuBufferRelease(t);
    params_uniform = null;
    if (queue) |q| fns.wgpuQueueRelease(q);
    queue = null;
    if (device) |d| fns.wgpuDeviceRelease(d);
    device = null;
    selected_adapter = -1;
    releaseLease(); // after the device is gone, so the next owner never meets this one's objects
}

pub fn stz_gpu_shutdown() callconv(.c) void {
    closeDevice();
    // instance + adapters stay resident: re-Init is cheap and adapter ids
    // stay stable for the process lifetime. The DLL stays loaded.
}

/// Is the device still there? `available` is cleared by the device-lost callback, and that callback is only
/// DELIVERED when events are processed: with nothing processing them, a device lost between two calls (a TDR,
/// a driver reset) leaves `available` true, and the next queue submit names a dead device, which wgpu-native
/// answers with a panic that aborts the whole process (reproduced 2026-11-06: "Error in wgpuQueueSubmit:
/// Parent device is lost"). So every entry point that is about to touch the queue asks here first: one
/// non-blocking poll and one pass over the pending events, a few microseconds against a submit's tens.
fn deviceAlive() bool {
    if (!available) return false;
    _ = fns.wgpuDevicePoll(device, 0, null);
    fns.wgpuInstanceProcessEvents(instance);
    if (!available) return false;
    // The CANARY: making a 4-byte buffer on a lost device does not abort (wgpu makes an error object and tells
    // the uncaptured-error callback, which now treats "is lost" as the loss), where the submit that follows would.
    var d = std.mem.zeroes(c.WGPUBufferDescriptor);
    d.size = 4;
    d.usage = c.WGPUBufferUsage_CopyDst;
    if (fns.wgpuDeviceCreateBuffer(device, &d)) |b| fns.wgpuBufferRelease(b);
    return available;
}

/// GT3: destroy the device under the engine's feet, the way a driver reset or a TDR does. The lost
/// callback fires (the engine marks itself unavailable, counts an error and keeps the message) and NOTHING
/// else is cleaned up by us: the buffer table, the kernels and the hooks are exactly as a real loss leaves
/// them. For tests only. 1 when the engine noticed (it is unavailable now), 0 when it did not or there was
/// no device to lose.
pub fn stz_gpu_simulate_device_loss() callconv(.c) i32 {
    if (!available) return 0;
    fns.wgpuDeviceDestroy(device);
    var spins: usize = 0;
    while (spins < 50) : (spins += 1) {
        if (!deviceAlive()) return 1;
        std.Thread.sleep(1_000_000);
    }
    return 0;
}

pub fn stz_gpu_is_available() callconv(.c) i32 {
    return if (available) 1 else 0;
}

pub fn stz_gpu_adapter_count() callconv(.c) i32 {
    return @intCast(adapters.len);
}

pub fn stz_gpu_adapter_name(idx: i32, out: [*]u8, cap: i32) callconv(.c) i32 {
    if (idx < 0 or idx >= adapters.len or cap <= 0) return 0;
    var info = std.mem.zeroes(c.WGPUAdapterInfo);
    _ = fns.wgpuAdapterGetInfo(adapters[@intCast(idx)], &info);
    defer fns.wgpuAdapterInfoFreeMembers(info);
    const name = svSlice(info.device);
    const n = @min(name.len, @as(usize, @intCast(cap)));
    @memcpy(out[0..n], name[0..n]);
    return @intCast(n);
}

pub fn stz_gpu_selected_adapter() callconv(.c) i32 {
    return selected_adapter;
}

/// Switch adapters. Device-scoped handles (buffers, kernels) are invalidated
/// -- their ids go STALE, they do not silently migrate.
pub fn stz_gpu_select_adapter(idx: i32) callconv(.c) i32 {
    if (idx < 0 or idx >= adapters.len) return 0;
    if (selected_adapter == idx and available) return 1;
    closeDevice();
    return openDeviceOn(@intCast(idx));
}

pub fn stz_gpu_set_vram_budget(bytes: f64) callconv(.c) void {
    if (bytes > 0) vram_budget = @intFromFloat(bytes);
}

pub fn stz_gpu_vram_budget() callconv(.c) f64 {
    return @floatFromInt(vram_budget);
}

pub fn stz_gpu_vram_in_use() callconv(.c) f64 {
    return @floatFromInt(vram_in_use);
}

pub fn stz_gpu_set_tile_limit(wg: f64) callconv(.c) void {
    if (wg >= 1) tile_limit = @intFromFloat(wg);
}

pub fn stz_gpu_tile_limit() callconv(.c) f64 {
    return @floatFromInt(tile_limit);
}

pub fn stz_gpu_counter(which: i32) callconv(.c) f64 {
    if (which < 0 or which >= N_COUNTERS) return -1;
    return counters[@intCast(which)];
}

/// For higher layers (the op library) refusing an op because the device is
/// absent: the refusal must be COUNTED at the layer that refuses.
pub fn countFallback() void {
    counters[CTR_FALLBACK_COUNT] += 1;
}

pub fn stz_gpu_counters_reset() callconv(.c) void {
    // Structural gauges survive a reset -- they describe state, not history.
    const live = counters[CTR_BUFFER_LIVE];
    const tex_live = counters[CTR_TEXTURE_LIVE];
    counters = @splat(0);
    counters[CTR_BUFFER_LIVE] = live;
    counters[CTR_TEXTURE_LIVE] = tex_live;
}

// ---------------- buffers

pub fn stz_gpu_buffer_new(nbytes: f64) callconv(.c) i64 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return 0;
    }
    if (nbytes < 4) return 0;
    const size: usize = @intFromFloat(nbytes);
    if (!evictUntilFits(size)) {
        counters[CTR_FALLBACK_COUNT] += 1; // asked for GPU memory, could not have it
        return 0;
    }
    var desc = std.mem.zeroes(c.WGPUBufferDescriptor);
    desc.label = sv("stz_buf");
    // Vertex|Index joined in GR1: ANY lifecycle buffer can feed a draw, and a
    // compute kernel can write vertices a render pass consumes (the GR0
    // composition witness as a property of the layer, not a special kind).
    desc.usage = c.WGPUBufferUsage_Storage | c.WGPUBufferUsage_CopyDst | c.WGPUBufferUsage_CopySrc |
        c.WGPUBufferUsage_Vertex | c.WGPUBufferUsage_Index;
    desc.size = size;
    const buf = fns.wgpuDeviceCreateBuffer(device, &desc);
    if (buf == null) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return 0;
    }
    // reuse a dead slot or grow
    var slot: usize = buffers.items.len;
    for (buffers.items, 0..) |s, i| {
        if (!s.live) {
            slot = i;
            break;
        }
    }
    if (slot == buffers.items.len) {
        buffers.append(alloc, .{}) catch {
            fns.wgpuBufferRelease(buf);
            return 0;
        };
    }
    const s = &buffers.items[slot];
    s.buf = buf;
    s.size = size;
    s.live = true;
    birth_counter += 1;
    s.birth = birth_counter;
    vram_in_use += size;
    counters[CTR_BUFFER_LIVE] += 1;
    return makeId(slot, s.gen);
}

pub fn stz_gpu_buffer_free(id: i64) callconv(.c) i32 {
    const slot = slotOf(id) orelse return STALE;
    destroySlot(slot);
    return OK;
}

pub fn stz_gpu_buffer_size(id: i64) callconv(.c) f64 {
    const slot = slotOf(id) orelse return -1;
    return @floatFromInt(buffers.items[slot].size);
}

/// Upload raw bytes. Staged by wgpu; flushed by the next submit (a dispatch or
/// a read) -- no extra submit here, residency chains stay one-submit-per-op.
pub fn stz_gpu_buffer_write(id: i64, data: [*]const u8, nbytes: f64) callconv(.c) i32 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return FALLBACK;
    }
    const slot = slotOf(id) orelse return STALE;
    const n: usize = @intFromFloat(nbytes);
    if (n > buffers.items[slot].size) return BAD_ARG;
    fns.wgpuQueueWriteBuffer(queue, buffers.items[slot].buf, 0, data, n);
    writes_pending = true;
    counters[CTR_TRANSFER_BYTES] += nbytes;
    return OK;
}

/// Read back `nbytes` from the buffer into `out`. Synchronous: encodes a copy
/// to a transient staging buffer, submits, maps, copies out.
pub fn stz_gpu_buffer_read(id: i64, out: [*]u8, nbytes: f64) callconv(.c) i32 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return FALLBACK;
    }
    const slot = slotOf(id) orelse return STALE;
    const n: usize = @intFromFloat(nbytes);
    if (n > buffers.items[slot].size) return BAD_ARG;

    var sdesc = std.mem.zeroes(c.WGPUBufferDescriptor);
    sdesc.label = sv("stz_staging");
    sdesc.usage = c.WGPUBufferUsage_MapRead | c.WGPUBufferUsage_CopyDst;
    sdesc.size = n;
    const staging = fns.wgpuDeviceCreateBuffer(device, &sdesc);
    if (staging == null) return GPU_ERROR;
    defer fns.wgpuBufferRelease(staging);

    const enc = fns.wgpuDeviceCreateCommandEncoder(device, null);
    fns.wgpuCommandEncoderCopyBufferToBuffer(enc, buffers.items[slot].buf, 0, staging, 0, n);
    const cmd = fns.wgpuCommandEncoderFinish(enc, null);
    fns.wgpuCommandEncoderRelease(enc);
    fns.wgpuQueueSubmit(queue, 1, &cmd);
    fns.wgpuCommandBufferRelease(cmd);
    counters[CTR_SUBMIT_COUNT] += 1;
    writes_pending = false;

    g_map_done = false;
    g_map_ok = false;
    const cbinfo = c.WGPUBufferMapCallbackInfo{
        .nextInChain = null,
        .mode = c.WGPUCallbackMode_AllowProcessEvents,
        .callback = onMap,
        .userdata1 = null,
        .userdata2 = null,
    };
    _ = fns.wgpuBufferMapAsync(staging, c.WGPUMapMode_Read, 0, n, cbinfo);
    while (!g_map_done) {
        _ = fns.wgpuDevicePoll(device, 1, null);
        fns.wgpuInstanceProcessEvents(instance);
    }
    if (!g_map_ok) return GPU_ERROR;
    const p = fns.wgpuBufferGetConstMappedRange(staging, 0, n);
    if (p == null) return GPU_ERROR;
    @memcpy(out[0..n], @as([*]const u8, @ptrCast(p.?))[0..n]);
    fns.wgpuBufferUnmap(staging);
    counters[CTR_TRANSFER_BYTES] += nbytes;
    return OK;
}

// ---------------- textures (GR1)

/// kind: TEX_TARGET (0) offscreen render target, TEX_NEAREST (1) / TEX_LINEAR
/// (2) sampled texture. RGBA8Unorm always -- ONE format, the GR0 contract.
pub fn stz_gpu_texture_new(wf2: f64, hf: f64, kind: f64) callconv(.c) i64 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return 0;
    }
    const k: i32 = @intFromFloat(kind);
    if (wf2 < 1 or hf < 1 or k < 0 or k > 4) return 0;
    const w: u32 = @intFromFloat(wf2);
    const h: u32 = @intFromFloat(hf);
    if (w > 16384 or h > 16384) return 0; // WebGPU default maxTextureDimension2D
    const bytes = @as(usize, w) * h * 4; // Depth32Float is 4 bytes too
    if (!evictUntilFits(bytes)) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return 0;
    }
    var desc = std.mem.zeroes(c.WGPUTextureDescriptor);
    desc.label = sv("stz_tex");
    desc.usage = switch (k) {
        // GG4 needs a pass to READ what an earlier pass wrote -- that is
        // what a frame graph's resource edges mean. TextureBinding makes
        // every target samplable, which retires the "which target kind do
        // I need" question rather than answering it with a second kind.
        TEX_TARGET => c.WGPUTextureUsage_RenderAttachment | c.WGPUTextureUsage_CopySrc | c.WGPUTextureUsage_TextureBinding,
        TEX_DEPTH => c.WGPUTextureUsage_RenderAttachment,
        else => c.WGPUTextureUsage_TextureBinding | c.WGPUTextureUsage_CopyDst,
    };
    desc.dimension = c.WGPUTextureDimension_2D;
    desc.size = .{ .width = w, .height = h, .depthOrArrayLayers = 1 };
    desc.format = switch (k) {
        TEX_DEPTH => c.WGPUTextureFormat_Depth32Float,
        TEX_SRGB => c.WGPUTextureFormat_RGBA8UnormSrgb,
        else => c.WGPUTextureFormat_RGBA8Unorm,
    };
    desc.mipLevelCount = 1;
    // A depth attachment must carry the SAME sample count as the colour
    // attachment it is paired with, and every colour attachment is now
    // multisampled. Depth is never sampled or read back, so it needs no
    // resolve -- it exists only for the pass.
    desc.sampleCount = if (k == TEX_DEPTH) MSAA_SAMPLES else 1;
    const tex = fns.wgpuDeviceCreateTexture(device, &desc);
    if (tex == null) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return 0;
    }
    const view = fns.wgpuTextureCreateView(tex, null);
    if (view == null) {
        fns.wgpuTextureRelease(tex);
        return 0;
    }
    var slot: usize = textures.items.len;
    for (textures.items, 0..) |s, i| {
        if (!s.live) {
            slot = i;
            break;
        }
    }
    if (slot == textures.items.len) {
        textures.append(alloc, .{}) catch {
            fns.wgpuTextureViewRelease(view);
            fns.wgpuTextureRelease(tex);
            return 0;
        };
    }
    const s = &textures.items[slot];
    s.tex = tex;
    s.view = view;
    s.w = w;
    s.h = h;
    s.kind = k;
    s.bytes = bytes;
    s.live = true;
    birth_counter += 1;
    s.birth = birth_counter;
    vram_in_use += bytes;
    counters[CTR_TEXTURE_LIVE] += 1;
    return makeId(slot, s.gen);
}

/// GR5: adopt a texture the SURFACE owns as a render target for one frame,
/// so that every draw path already shipped -- scenes, 3D, the pass machine
/// -- works against a window with no new code. The slot costs 0 VRAM budget
/// (we did not allocate it) and is PINNED against eviction (freeing the
/// frame being drawn into would be a spectacular way to lose a picture).
/// The caller releases it with releaseAdopted() after present.
pub fn adoptTarget(tex: c.WGPUTexture, view: c.WGPUTextureView, w: u32, h: u32) i64 {
    var slot: usize = textures.items.len;
    for (textures.items, 0..) |s, i| {
        if (!s.live) {
            slot = i;
            break;
        }
    }
    if (slot == textures.items.len) {
        textures.append(alloc, .{}) catch return 0;
    }
    const s = &textures.items[slot];
    s.tex = tex;
    s.view = view;
    s.w = w;
    s.h = h;
    s.kind = TEX_TARGET;
    s.bytes = 0;
    s.live = true;
    s.pinned = true;
    birth_counter += 1;
    s.birth = birth_counter;
    counters[CTR_TEXTURE_LIVE] += 1;
    return makeId(slot, s.gen);
}

pub fn releaseAdopted(id: i64) void {
    const slot = texSlotOf(id) orelse return;
    textures.items[slot].pinned = false;
    destroyTextureSlot(slot);
}

pub fn stz_gpu_texture_free(id: i64) callconv(.c) i32 {
    const slot = texSlotOf(id) orelse return STALE;
    destroyTextureSlot(slot);
    return OK;
}

pub fn stz_gpu_texture_width(id: i64) callconv(.c) f64 {
    const slot = texSlotOf(id) orelse return -1;
    return @floatFromInt(textures.items[slot].w);
}

pub fn stz_gpu_texture_height(id: i64) callconv(.c) f64 {
    const slot = texSlotOf(id) orelse return -1;
    return @floatFromInt(textures.items[slot].h);
}

/// Full-texture RGBA8 upload (sampled kinds only; a render target's pixels
/// come from rendering). nbytes must be exactly w*h*4.
pub fn stz_gpu_texture_write(id: i64, data: [*]const u8, nbytes: f64) callconv(.c) i32 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return FALLBACK;
    }
    const slot = texSlotOf(id) orelse return STALE;
    const s = &textures.items[slot];
    if (s.kind == TEX_TARGET or s.kind == TEX_DEPTH) return BAD_ARG;
    const n: usize = @intFromFloat(nbytes);
    if (n != s.bytes) return BAD_ARG;
    var dst = std.mem.zeroes(c.WGPUTexelCopyTextureInfo);
    dst.texture = s.tex;
    var layout = std.mem.zeroes(c.WGPUTexelCopyBufferLayout);
    layout.bytesPerRow = s.w * 4; // writeTexture has no 256-byte row rule
    layout.rowsPerImage = s.h;
    const ext = c.WGPUExtent3D{ .width = s.w, .height = s.h, .depthOrArrayLayers = 1 };
    fns.wgpuQueueWriteTexture(queue, &dst, data, n, &layout, &ext);
    counters[CTR_TRANSFER_BYTES] += nbytes;
    return OK;
}

// ---------------- accessors for the render module (gpu_render.zig)
// The render pass machinery lives in its own file but is the SAME layer:
// same device, same fns table, same counters. These are engine-internal.

// Device-close hooks. Layers built ON this one (render, scene) hold
// device-scoped objects of their own; when the device goes they must drop
// them. A REGISTRY rather than a single slot, because there is more than
// one such layer now and a second one silently overwriting the first would
// leak exactly the objects this exists to release.
//
// The registry held FOUR slots and silently ignored a fifth; nine modules register one today (the
// render, scene, scene3d and surface layers, the checker, the fft op and the scan-family ops), so
// which of them were forgotten depended on which a process touched first. It holds 32 now, and a
// registration that finds it full is COUNTED (`stz_gpu_close_hooks(1)`), not lost: a layer whose
// hook never runs leaks exactly the objects the hook exists to release.
const MAX_CLOSE_HOOKS = 32;
comptime {
    std.debug.assert(MAX_CLOSE_HOOKS >= 16); // at least twice what registers today
}
var close_hooks: [MAX_CLOSE_HOOKS]?*const fn () void = @splat(null);
var close_hooks_dropped: usize = 0;

pub fn registerDeviceCloseHook(f: *const fn () void) void {
    for (&close_hooks) |*slot| {
        if (slot.*) |existing| {
            if (existing == f) return; // idempotent
            continue;
        }
        slot.* = f;
        return;
    }
    close_hooks_dropped += 1; // full: the hook will not run, and that is now a number a guard can read
}

/// 0: how many close hooks are registered right now; 1: how many registrations found the registry
/// full and were dropped (always 0 unless a layer was added without enlarging the registry).
pub fn stz_gpu_close_hooks(which: i32) callconv(.c) f64 {
    if (which == 1) return @floatFromInt(close_hooks_dropped);
    if (which != 0) return -1;
    var n: usize = 0;
    for (close_hooks) |h| {
        if (h != null) n += 1;
    }
    return @floatFromInt(n);
}

/// The OUTSIDE WITNESS (GT3b): this process's GPU memory as WINDOWS counts it, from the kernel's own per-process
/// counters (the "GPU Process Memory" set, read with PDH), summed over every adapter the process touches. It does
/// not ask the engine anything, so it can disagree with the engine's own count: an engine that says its buffers
/// are flat while Windows says the process is growing has a leak the engine cannot see (wgpu's own allocations,
/// a pool, a pipeline cache). which: 0 dedicated (memory on the card), 1 shared (system memory the GPU maps),
/// 2 total committed. Bytes; 0 when Windows records no GPU memory for this process; -1 when the reading itself is
/// unavailable (not Windows, PDH missing, the counter set absent) -- never a 0 for "unknown". About a millisecond
/// or two: a test instrument, not a hot path. Learned from gputaskman (shanselman/gputaskman, MIT), which reads the
/// same counters from outside every process.
pub fn stz_gpu_process_memory(which: i32) callconv(.c) f64 {
    if (which < 0 or which > 2) return -1;
    if (builtin.os.tag == .windows) return pdhProcessMemory(which) else return -1;
}

const PdhItem = extern struct { name: ?[*:0]const u16, status: u32, value: extern union { long: i32, double: f64, large: i64 } };
const PdhOpenQueryW_t = *const fn (?[*:0]const u16, usize, *?*anyopaque) callconv(.winapi) i32;
const PdhAddEnglishCounterW_t = *const fn (?*anyopaque, [*:0]const u16, usize, *?*anyopaque) callconv(.winapi) i32;
const PdhCollectQueryData_t = *const fn (?*anyopaque) callconv(.winapi) i32;
const PdhGetFormattedCounterArrayW_t = *const fn (?*anyopaque, u32, *u32, *u32, ?[*]PdhItem) callconv(.winapi) i32;
const PdhCloseQuery_t = *const fn (?*anyopaque) callconv(.winapi) i32;
const PDH_MORE_DATA: i32 = @bitCast(@as(u32, 0x800007D2));
const PDH_FMT_LARGE: u32 = 0x00000400;

fn pdhProcessMemory(which: i32) f64 {
    var lib = std.DynLib.open("pdh.dll") catch return -1;
    defer lib.close();
    const open = lib.lookup(PdhOpenQueryW_t, "PdhOpenQueryW") orelse return -1;
    const add = lib.lookup(PdhAddEnglishCounterW_t, "PdhAddEnglishCounterW") orelse return -1;
    const collect = lib.lookup(PdhCollectQueryData_t, "PdhCollectQueryData") orelse return -1;
    const items = lib.lookup(PdhGetFormattedCounterArrayW_t, "PdhGetFormattedCounterArrayW") orelse return -1;
    const close = lib.lookup(PdhCloseQuery_t, "PdhCloseQuery") orelse return -1;

    var q: ?*anyopaque = null;
    if (open(null, 0, &q) != 0) return -1;
    defer _ = close(q);
    const path = switch (which) {
        0 => std.unicode.utf8ToUtf16LeStringLiteral("\\GPU Process Memory(*)\\Dedicated Usage"),
        1 => std.unicode.utf8ToUtf16LeStringLiteral("\\GPU Process Memory(*)\\Shared Usage"),
        else => std.unicode.utf8ToUtf16LeStringLiteral("\\GPU Process Memory(*)\\Total Committed"),
    };
    var h: ?*anyopaque = null;
    if (add(q, path, 0, &h) != 0) return -1;
    if (collect(q) != 0) return -1;

    var size: u32 = 0;
    var count: u32 = 0;
    const first = items(h, PDH_FMT_LARGE, &size, &count, null);
    if (first != PDH_MORE_DATA) return if (first == 0) 0 else -1; // 0 instances: nobody holds GPU memory
    const buf = alloc.alignedAlloc(u8, .of(PdhItem), size) catch return -1;
    defer alloc.free(buf);
    const arr: [*]PdhItem = @ptrCast(buf.ptr);
    if (items(h, PDH_FMT_LARGE, &size, &count, arr) != 0) return -1;

    // instances are named pid_<pid>_luid_<hi>_<lo>_phys_<n>: one per adapter the process touches
    var prefix_buf: [32]u8 = undefined;
    const prefix = std.fmt.bufPrint(&prefix_buf, "pid_{d}_", .{std.os.windows.GetCurrentProcessId()}) catch return -1;
    var total: f64 = 0;
    for (arr[0..count]) |it| {
        const name = it.name orelse continue;
        if (it.status != 0) continue;
        var k: usize = 0;
        while (k < prefix.len and name[k] != 0 and name[k] == prefix[k]) : (k += 1) {}
        if (k == prefix.len) total += @floatFromInt(it.value.large);
    }
    return total;
}

// ---------------------------------------------------------------- the GPU lease (RADAR-GPU-OWNER-01)
// A lock on a file in the temp folder, one per adapter (vendor and device id), held from the device's opening
// to its closing. The OS drops the lock when the process ends, however it ends, so a crashed owner never
// strands the card. Byte 0 is the lock; the owner's process id is written from byte 8, where a waiting
// process can still read it. STZ_GPU_LEASE=off opens with no lease; STZ_GPU_LEASE_WAIT_MS sets the wait
// (default 30000; 0 = try once).
pub const LEASE_NONE: i32 = 0; // no device opened yet
pub const LEASE_TAKEN: i32 = 1; // the lease was free
pub const LEASE_TAKEN_AFTER_WAIT: i32 = 2; // another process held it, then let it go
pub const LEASE_REFUSED: i32 = 3; // another process held it for the whole wait: no device, as on a machine without a GPU
pub const LEASE_OFF: i32 = 4; // STZ_GPU_LEASE=off
pub const LEASE_UNAVAILABLE: i32 = 5; // no temp folder or no file lock here: opened without a lease
// another engine library of THIS process holds it: stz_gpu and stz_neural each carry a copy of this file, so one
// process can open two devices, which it always could. The lease orders processes, not libraries: the second
// opens at once and holds nothing; the first keeps the lock until its own device closes (2026-11-15: the f16
// guard's backbone waited 30 s on its own process and ran without a device)
pub const LEASE_SHARED: i32 = 6;

var lease_file: ?std.fs.File = null;
var lease_outcome: i32 = LEASE_NONE;
var lease_waited_ms: f64 = 0;
var lease_other_pid: f64 = 0;

fn envOwned(name: []const u8) ?[]u8 {
    return std.process.getEnvVarOwned(alloc, name) catch null;
}

fn leaseWaitMs() u64 {
    const v = envOwned("STZ_GPU_LEASE_WAIT_MS") orelse return 30000;
    defer alloc.free(v);
    return std.fmt.parseInt(u64, std.mem.trim(u8, v, " "), 10) catch 30000;
}

fn myPid() u64 {
    if (builtin.os.tag == .windows) return std.os.windows.GetCurrentProcessId();
    return @intCast(std.c.getpid());
}

/// The process id the current holder wrote, or 0 when it cannot be read.
fn leaseHolderPid(f: std.fs.File) u64 {
    var buf: [24]u8 = undefined;
    const n = f.preadAll(&buf, 8) catch return 0;
    const t = std.mem.trim(u8, buf[0..n], " \r\n\x00");
    return std.fmt.parseInt(u64, t, 10) catch 0;
}

fn acquireLease(idx: usize) bool {
    if (lease_file != null) return true; // already ours (a reopen on the same adapter goes through closeDevice)
    lease_waited_ms = 0;
    lease_other_pid = 0;
    if (envOwned("STZ_GPU_LEASE")) |v| {
        defer alloc.free(v);
        if (std.ascii.eqlIgnoreCase(std.mem.trim(u8, v, " "), "off")) {
            lease_outcome = LEASE_OFF;
            return true;
        }
    }
    var info = std.mem.zeroes(c.WGPUAdapterInfo);
    _ = fns.wgpuAdapterGetInfo(adapters[idx], &info);
    const vendor = info.vendorID;
    const dev = info.deviceID;
    fns.wgpuAdapterInfoFreeMembers(info);
    const tmp = envOwned("TEMP") orelse envOwned("TMP") orelse envOwned("TMPDIR") orelse (alloc.dupe(u8, "/tmp") catch {
        lease_outcome = LEASE_UNAVAILABLE;
        return true;
    });
    defer alloc.free(tmp);
    var pbuf: [1024]u8 = undefined;
    const path = std.fmt.bufPrint(&pbuf, "{s}/stz_gpu_lease_{x}_{x}.lock", .{ tmp, vendor, dev }) catch {
        lease_outcome = LEASE_UNAVAILABLE;
        return true;
    };
    const r = takeLeaseAt(path, leaseWaitMs());
    lease_outcome = r.outcome;
    lease_waited_ms = r.waited_ms;
    lease_other_pid = r.other_pid;
    lease_file = r.file;
    if (r.outcome == LEASE_REFUSED) {
        var ebuf: [160]u8 = undefined;
        const msg = std.fmt.bufPrint(&ebuf, "the GPU is leased by process {d}: no device here, this process runs as on a machine without a GPU (waited {d} ms)", .{ @as(u64, @intFromFloat(r.other_pid)), @as(u64, @intFromFloat(r.waited_ms)) }) catch "the GPU is leased by another process";
        setLastError(msg);
        return false;
    }
    return true;
}

/// An exclusive, non-blocking lock on byte 0 -- what std.fs.File.tryLock does, which Zig 0.15 cannot compile on
/// Windows (its `.none` branch returns nothing from a function that returns a bool).
fn tryLockFile(f: std.fs.File) !bool {
    if (builtin.os.tag == .windows) {
        const w = std.os.windows;
        var iosb: w.IO_STATUS_BLOCK = undefined;
        const off: w.LARGE_INTEGER = 0;
        const len: w.LARGE_INTEGER = 1;
        w.LockFile(f.handle, null, null, null, &iosb, &off, &len, null, w.TRUE, w.TRUE) catch |err| switch (err) {
            error.WouldBlock => return false,
            else => |e| return e,
        };
        return true;
    }
    std.posix.flock(f.handle, std.posix.LOCK.EX | std.posix.LOCK.NB) catch |err| switch (err) {
        error.WouldBlock => return false,
        else => |e| return e,
    };
    return true;
}

const LeaseTry = struct { outcome: i32, waited_ms: f64 = 0, other_pid: f64 = 0, file: ?std.fs.File = null };

/// Takes the lock on `path`, waiting up to `wait_ms` for another holder to let it go. Pure file work, so a test
/// can hold the lock through one handle and meet it through another, as a second process would.
fn takeLeaseAt(path: []const u8, wait_ms: u64) LeaseTry {
    const f = std.fs.cwd().createFile(path, .{ .read = true, .truncate = false }) catch return .{ .outcome = LEASE_UNAVAILABLE };
    var timer = std.time.Timer.start() catch null;
    var waited = false;
    var other: f64 = 0;
    while (true) {
        const got = tryLockFile(f) catch {
            f.close();
            return .{ .outcome = LEASE_UNAVAILABLE };
        };
        if (got) break;
        const holder = leaseHolderPid(f);
        if (holder == myPid()) {
            f.close();
            return .{ .outcome = LEASE_SHARED, .other_pid = @floatFromInt(holder) };
        }
        waited = true;
        other = @floatFromInt(holder);
        const el: u64 = if (timer) |*t| t.read() / std.time.ns_per_ms else wait_ms;
        if (el >= wait_ms) {
            f.close();
            return .{ .outcome = LEASE_REFUSED, .waited_ms = @floatFromInt(el), .other_pid = other };
        }
        std.Thread.sleep(50 * std.time.ns_per_ms);
    }
    const el: f64 = if (timer) |*t| @floatFromInt(t.read() / std.time.ns_per_ms) else 0;
    var nbuf: [24]u8 = undefined;
    const pid_txt = std.fmt.bufPrint(&nbuf, "{d:<20}", .{myPid()}) catch "";
    f.pwriteAll(pid_txt, 8) catch {};
    return .{ .outcome = if (waited) LEASE_TAKEN_AFTER_WAIT else LEASE_TAKEN, .waited_ms = el, .other_pid = other, .file = f };
}


fn releaseLease() void {
    if (lease_file) |f| {
        f.unlock();
        f.close();
        lease_file = null;
    }
}

/// The lease's state for the last opening: 0 its outcome (LEASE_*), 1 the milliseconds waited for it, 2 the
/// process id of the other holder when one was met (0 if none), 3 whether this process holds a lease now (1/0).
pub fn stz_gpu_lease(which: i32) callconv(.c) f64 {
    return switch (which) {
        0 => @floatFromInt(lease_outcome),
        1 => lease_waited_ms,
        2 => lease_other_pid,
        3 => if (lease_file != null) 1 else 0,
        else => -1,
    };
}

fn runCloseHooks() void {
    for (close_hooks) |h| {
        if (h) |f| f();
    }
}

pub fn isAvail() bool {
    return available;
}

pub fn wfns() *const Fns {
    return &fns;
}

pub fn deviceHandle() c.WGPUDevice {
    return device;
}

pub fn queueHandle() c.WGPUQueue {
    return queue;
}

/// The adapter the device was made from -- surface CAPABILITIES are a
/// property of the (surface, adapter) pair, not of the device.
pub fn adapterHandle() c.WGPUAdapter {
    if (selected_adapter < 0 or selected_adapter >= @as(i32, @intCast(adapters.len))) return null;
    return adapters[@intCast(selected_adapter)];
}

pub fn instanceHandle() c.WGPUInstance {
    return instance;
}

pub fn rawBuffer(id: i64) ?c.WGPUBuffer {
    const slot = slotOf(id) orelse return null;
    return buffers.items[slot].buf;
}

pub fn rawBufferSize(id: i64) usize {
    const slot = slotOf(id) orelse return 0;
    return buffers.items[slot].size;
}

/// The multisampled view a pass draws into for this target, created on
/// demand. Returns null when it cannot be made, and the caller then draws
/// unresolved rather than not at all -- a jagged picture beats no picture.
pub fn msaaViewFor(id: i64) ?c.WGPUTextureView {
    const slot = texSlotOf(id) orelse return null;
    const s = &textures.items[slot];
    if (s.ms_view) |v| return v;
    if (device == null) return null;

    var desc = std.mem.zeroes(c.WGPUTextureDescriptor);
    desc.usage = c.WGPUTextureUsage_RenderAttachment;
    desc.dimension = c.WGPUTextureDimension_2D;
    desc.size = .{ .width = s.w, .height = s.h, .depthOrArrayLayers = 1 };
    // the SAME format as the thing it resolves into, or the resolve is
    // invalid -- an sRGB target needs an sRGB multisample buffer
    desc.format = switch (s.kind) {
        TEX_SRGB => c.WGPUTextureFormat_RGBA8UnormSrgb,
        else => c.WGPUTextureFormat_RGBA8Unorm,
    };
    desc.mipLevelCount = 1;
    desc.sampleCount = MSAA_SAMPLES;
    const tx = fns.wgpuDeviceCreateTexture(device, &desc) orelse return null;
    const vw = fns.wgpuTextureCreateView(tx, null) orelse {
        fns.wgpuTextureRelease(tx);
        return null;
    };
    s.ms_tex = tx;
    s.ms_view = vw;
    return vw;
}

/// A swapchain frame is adopted for ONE frame and its slot is recycled, so
/// its multisample companion must go with it -- keeping it would resolve
/// next frame's image into last frame's buffer.
pub fn dropMsaaFor(id: i64) void {
    const slot = texSlotOf(id) orelse return;
    const s = &textures.items[slot];
    if (s.ms_view) |v| fns.wgpuTextureViewRelease(v);
    if (s.ms_tex) |x| fns.wgpuTextureRelease(x);
    s.ms_view = null;
    s.ms_tex = null;
}

pub const RawTexture = struct { view: c.WGPUTextureView, tex: c.WGPUTexture, w: u32, h: u32, kind: i32 };

pub fn rawTexture(id: i64) ?RawTexture {
    const slot = texSlotOf(id) orelse return null;
    const s = &textures.items[slot];
    return .{ .view = s.view, .tex = s.tex, .w = s.w, .h = s.h, .kind = s.kind };
}

pub fn bumpCounter(idx: usize, v: f64) void {
    counters[idx] += v;
}

pub fn setMapFlags(done: bool, ok_: bool) void {
    g_map_done = done;
    g_map_ok = ok_;
}

pub fn mapDone() bool {
    return g_map_done;
}

pub fn mapOk() bool {
    return g_map_ok;
}

pub fn mapCallback() c.WGPUBufferMapCallbackInfo {
    return .{
        .nextInChain = null,
        .mode = c.WGPUCallbackMode_AllowProcessEvents,
        .callback = onMap,
        .userdata1 = null,
        .userdata2 = null,
    };
}

// ---------------- kernels

/// Compile WGSL to a pipeline, or return the cached one for identical text.
/// The kernel MUST follow the layer's binding contract:
///   @binding(0) = uniform StzTile { xoff: u32, ... } (owned by this layer)
///   @binding(1..) = the caller's storage buffers, in dispatch order.
pub fn stz_gpu_kernel_compile(text: [*]const u8, len: f64) callconv(.c) i64 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return 0;
    }
    const n: usize = @intFromFloat(len);
    const wgsl = text[0..n];
    const h = std.hash.Wyhash.hash(0, wgsl);
    for (kernels.items, 0..) |k, i| {
        if (k.hash == h and k.len == n and k.pipeline != null) {
            counters[CTR_COMPILE_HITS] += 1;
            return @intCast(i + 1);
        }
    }
    const errs_before = counters[CTR_GPU_ERRORS];
    // a fresh compile owns both slots: its first error is the parser's line
    clearErrors();

    var src = std.mem.zeroes(c.WGPUShaderSourceWGSL);
    src.chain.sType = c.WGPUSType_ShaderSourceWGSL;
    src.code = sv(wgsl);
    var mdesc = std.mem.zeroes(c.WGPUShaderModuleDescriptor);
    mdesc.nextInChain = @ptrCast(&src.chain);
    mdesc.label = sv("stz_kernel");
    const module = fns.wgpuDeviceCreateShaderModule(device, &mdesc);
    if (module == null) return 0;
    defer fns.wgpuShaderModuleRelease(module);

    var pdesc = std.mem.zeroes(c.WGPUComputePipelineDescriptor);
    pdesc.label = sv("stz_kernel");
    pdesc.compute.module = module;
    pdesc.compute.entryPoint = sv("main");
    const pipeline = fns.wgpuDeviceCreateComputePipeline(device, &pdesc);
    if (pipeline == null) return 0;
    // A malformed WGSL surfaces as an uncaptured VALIDATION error while the
    // create call still returns a non-null (invalid) object. Flush events and
    // refuse to cache a pipeline whose compile errored.
    fns.wgpuInstanceProcessEvents(instance);
    _ = fns.wgpuDevicePoll(device, 0, null);
    if (counters[CTR_GPU_ERRORS] > errs_before) {
        fns.wgpuComputePipelineRelease(pipeline);
        return 0;
    }
    const layout = fns.wgpuComputePipelineGetBindGroupLayout(pipeline, 0);

    kernels.append(alloc, .{ .pipeline = pipeline, .layout = layout, .hash = h, .len = n }) catch {
        if (layout) |l| fns.wgpuBindGroupLayoutRelease(l);
        fns.wgpuComputePipelineRelease(pipeline);
        return 0;
    };
    counters[CTR_COMPILE_COUNT] += 1;
    return @intCast(kernels.items.len);
}

const MAX_BIND_BUFFERS = 8; // default WebGPU maxStorageBuffersPerShaderStage

/// Dispatch `kernel` over the given buffers (bound at 1..n in order), with
/// (wx, wy) workgroups. Asynchronous: returns after submit; chain dispatches
/// freely, then Sync() or a read establishes completion.
///
/// TDR tiling: if wx*wy exceeds the tile limit, the dispatch is split along x
/// into ceil-sized chunks; before each chunk the shared tile uniform gets the
/// chunk's x-offset IN WORKGROUPS (queue-ordered, so one buffer serves all).
pub fn stz_gpu_dispatch(kernel: i64, buf_ids: [*]const i64, nbufs: i32, wx: f64, wy: f64) callconv(.c) i32 {
    return dispatchInternal(kernel, null, buf_ids, nbufs, wx, wy);
}

// ---------------- batched passes
//
// G0 measured ~60 us per submit+wait against ~9 us for a dispatch INSIDE a
// pass: a chain of many small ops pays 7x more in submission than in work.
// Batch mode encodes every dispatch into ONE pass and submits once at End.
//
// The correctness catch, and why this needs its own uniform slots: the tile
// and params uniforms are written with queue.writeBuffer, which is ordered
// against SUBMITS, not against dispatches within a pass. Sharing one buffer
// across a batch would give every dispatch the LAST value written. So each
// batched dispatch takes its OWN small uniform pair from a pool; the pool
// and the bind groups stay alive until the submit completes.

const BATCH_MAX = 512;
var g_batching = false;
var g_batch_enc: c.WGPUCommandEncoder = null;
var g_batch_pass: c.WGPUComputePassEncoder = null;
var g_batch_n: usize = 0;
var g_batch_bgs: [BATCH_MAX]c.WGPUBindGroup = @splat(null);
var g_pool_tile: [BATCH_MAX]c.WGPUBuffer = @splat(null);
var g_pool_params: [BATCH_MAX]c.WGPUBuffer = @splat(null);

fn poolSlot(i: usize) bool {
    if (g_pool_tile[i] != null) return true;
    var td = std.mem.zeroes(c.WGPUBufferDescriptor);
    td.usage = c.WGPUBufferUsage_Uniform | c.WGPUBufferUsage_CopyDst;
    td.size = 16;
    g_pool_tile[i] = fns.wgpuDeviceCreateBuffer(device, &td);
    var pd = std.mem.zeroes(c.WGPUBufferDescriptor);
    pd.usage = c.WGPUBufferUsage_Uniform | c.WGPUBufferUsage_CopyDst;
    pd.size = PARAMS_BYTES;
    g_pool_params[i] = fns.wgpuDeviceCreateBuffer(device, &pd);
    return g_pool_tile[i] != null and g_pool_params[i] != null;
}

fn releasePool() void {
    for (0..BATCH_MAX) |i| {
        if (g_pool_tile[i]) |b| fns.wgpuBufferRelease(b);
        if (g_pool_params[i]) |b| fns.wgpuBufferRelease(b);
        g_pool_tile[i] = null;
        g_pool_params[i] = null;
    }
}

// ---------------------------------------------------------------- the frame
//
// GG4 gap 3. A batch already merges many DISPATCHES into one submit, but a
// frame that computes and then draws still paid two -- the compute path and
// the render path each opened their own encoder and submitted it. GR0's
// spike proved compute->render in ONE submit works; the product path never
// adopted it.
//
// A FRAME is one command encoder that both paths encode into. Compute
// passes and render passes take turns on it, and the whole thing is
// finished and submitted ONCE at the end. That is also exactly what a frame
// graph needs to execute a schedule.

var g_frame_enc: c.WGPUCommandEncoder = null;
var g_frame_open = false;
var frame_end_hooks: [4]?*const fn () void = @splat(null);

/// gpu_render registers here so its accumulated bind groups are released
/// AFTER the frame submits, not after each pass -- a bind group referenced
/// by an unsubmitted encoder must outlive the pass that made it.
pub fn registerFrameEndHook(f: *const fn () void) void {
    for (&frame_end_hooks) |*slot| {
        if (slot.* == null) {
            slot.* = f;
            return;
        }
    }
}

pub fn frameOpen() bool {
    return g_frame_open;
}

pub fn frameEncoder() c.WGPUCommandEncoder {
    return g_frame_enc;
}

/// Open a frame. Every dispatch and every render pass until FrameEnd
/// encodes into ONE encoder and costs ONE submit between them.
pub fn stz_gpu_frame_begin() callconv(.c) i32 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return FALLBACK;
    }
    if (g_frame_open) return OK; // idempotent, like batch_begin
    g_frame_enc = fns.wgpuDeviceCreateCommandEncoder(device, null);
    if (g_frame_enc == null) return GPU_ERROR;
    g_frame_open = true;
    return OK;
}

/// Finish the frame: ONE submit for everything encoded since FrameBegin.
pub fn stz_gpu_frame_end() callconv(.c) i32 {
    if (!g_frame_open) return BAD_ARG;
    g_frame_open = false;
    const cmd = fns.wgpuCommandEncoderFinish(g_frame_enc, null);
    fns.wgpuCommandEncoderRelease(g_frame_enc);
    g_frame_enc = null;
    fns.wgpuQueueSubmit(queue, 1, &cmd);
    fns.wgpuCommandBufferRelease(cmd);
    counters[CTR_SUBMIT_COUNT] += 1;
    writes_pending = false;
    for (frame_end_hooks) |h| {
        if (h) |f| f();
    }
    return OK;
}

pub fn stz_gpu_frame_active() callconv(.c) i32 {
    return if (g_frame_open) 1 else 0;
}

/// Open a batch. Dispatches accumulate into one pass until End.
pub fn stz_gpu_batch_begin() callconv(.c) i32 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return FALLBACK;
    }
    if (g_batching) return OK; // already open: idempotent
    g_batch_enc = fns.wgpuDeviceCreateCommandEncoder(device, null);
    if (g_batch_enc == null) return GPU_ERROR;
    g_batch_pass = fns.wgpuCommandEncoderBeginComputePass(g_batch_enc, null);
    if (g_batch_pass == null) return GPU_ERROR;
    g_batch_n = 0;
    g_batching = true;
    return OK;
}

/// Close the batch: end the pass, submit ONCE, release the slots.
pub fn stz_gpu_batch_end() callconv(.c) i32 {
    if (!g_batching) return BAD_ARG;
    g_batching = false;
    fns.wgpuComputePassEncoderEnd(g_batch_pass);
    fns.wgpuComputePassEncoderRelease(g_batch_pass);
    g_batch_pass = null;
    const cmd = fns.wgpuCommandEncoderFinish(g_batch_enc, null);
    fns.wgpuCommandEncoderRelease(g_batch_enc);
    g_batch_enc = null;
    fns.wgpuQueueSubmit(queue, 1, &cmd);
    fns.wgpuCommandBufferRelease(cmd);
    counters[CTR_SUBMIT_COUNT] += 1;
    writes_pending = false;
    // the pass is submitted; its bind groups may go
    for (0..g_batch_n) |i| {
        if (g_batch_bgs[i]) |bg| fns.wgpuBindGroupRelease(bg);
        g_batch_bgs[i] = null;
    }
    g_batch_n = 0;
    return OK;
}

pub fn stz_gpu_batch_active() callconv(.c) i32 {
    return if (g_batching) 1 else 0;
}

/// The ops-family variant: a params blob (<= PARAMS_BYTES) lands in the
/// shared params uniform, bound at @binding(1); user buffers start at
/// @binding(2). Same queue-ordering argument as the tile uniform: write
/// params, then submit -- one shared buffer serves every op in a chain.
pub fn stz_gpu_dispatch_params(kernel: i64, params: [*]const u8, params_len: f64, buf_ids: [*]const i64, nbufs: i32, wx: f64, wy: f64) callconv(.c) i32 {
    const n: usize = @intFromFloat(params_len);
    if (n == 0 or n > PARAMS_BYTES) return BAD_ARG;
    return dispatchInternal(kernel, params[0..n], buf_ids, nbufs, wx, wy);
}

fn dispatchInternal(kernel: i64, params: ?[]const u8, buf_ids: [*]const i64, nbufs: i32, wx: f64, wy: f64) i32 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return FALLBACK;
    }
    if (kernel <= 0 or kernel > kernels.items.len) return BAD_ARG;
    if (nbufs < 1 or nbufs > MAX_BIND_BUFFERS) return BAD_ARG;
    if (wx < 1 or wy < 1) return BAD_ARG;
    const k = kernels.items[@intCast(kernel - 1)];

    var timer = std.time.Timer.start() catch unreachable;

    // GPU-TILEDBATCH-01 (2026-12-01): a dispatch that cannot ride the open
    // batch -- it needs more than one tile, or the batch is full -- runs on the
    // immediate path, which SUBMITS. Until this date it did so while the batch
    // was still open, so it ran BEFORE the dispatches encoded ahead of it, and
    // its bind group had already taken the batch slot's tile buffer while the
    // immediate path wrote each tile's xoff to tile_uniform, so every tile read
    // xoff 0. Measured: a scan of 16,000,000 elements was wrong from element
    // 8,388,609 (32,768 groups of 256, the tile limit), and so was every op
    // that scans in a batch. Now the batch encoded so far is submitted FIRST,
    // the dispatch runs unbatched (its tiles stay separate submits, the TDR
    // reason tiles exist), and a new batch opens after it, so the caller's
    // BatchEnd still has a batch to close.
    const need_x: u64 = @intFromFloat(wx);
    const need_y: u32 = @intFromFloat(wy);
    var reopen = false;
    if (g_batching and (need_x > @max(1, tile_limit / @max(need_y, 1)) or g_batch_n >= BATCH_MAX)) {
        const st_flush = stz_gpu_batch_end();
        if (st_flush != OK) return st_flush;
        reopen = true;
    }
    defer if (reopen) {
        _ = stz_gpu_batch_begin();
    };

    // In a batch, this dispatch gets its OWN uniform slots (see the note on
    // stz_gpu_batch_begin): queue writes are ordered against the submit, not
    // against dispatches inside the pass.
    const batched = g_batching and g_batch_n < BATCH_MAX;
    var tile_buf = tile_uniform;
    var params_buf = params_uniform;
    if (batched) {
        if (!poolSlot(g_batch_n)) return GPU_ERROR;
        tile_buf = g_pool_tile[g_batch_n];
        params_buf = g_pool_params[g_batch_n];
    }

    var entries: [MAX_BIND_BUFFERS + 2]c.WGPUBindGroupEntry = undefined;
    entries[0] = std.mem.zeroes(c.WGPUBindGroupEntry);
    entries[0].binding = 0;
    entries[0].buffer = tile_buf;
    entries[0].size = 16;
    var base: usize = 1;
    if (params) |p| {
        fns.wgpuQueueWriteBuffer(queue, params_buf, 0, p.ptr, p.len);
        entries[1] = std.mem.zeroes(c.WGPUBindGroupEntry);
        entries[1].binding = 1;
        entries[1].buffer = params_buf;
        entries[1].size = PARAMS_BYTES;
        base = 2;
    }
    const nb: usize = @intCast(nbufs);
    for (0..nb) |i| {
        const slot = slotOf(buf_ids[i]) orelse return STALE;
        entries[i + base] = std.mem.zeroes(c.WGPUBindGroupEntry);
        entries[i + base].binding = @intCast(i + base);
        entries[i + base].buffer = buffers.items[slot].buf;
        entries[i + base].size = buffers.items[slot].size;
    }
    var bgdesc = std.mem.zeroes(c.WGPUBindGroupDescriptor);
    bgdesc.layout = k.layout;
    bgdesc.entryCount = nb + base;
    bgdesc.entries = &entries;
    // GK6 (2026-10-24): a kernel that never reads the params uniform (a
    // learner's kernel without its bounds guard) gets an auto layout WITHOUT
    // binding 1, this layer's bind group then carries an entry the layout
    // lacks, CreateBindGroup returns a non-null INVALID object, and the
    // submit PANICKED the process. The validation error is raised through
    // the uncaptured callback right here, so: flush, and refuse by name.
    const errs_before = counters[CTR_GPU_ERRORS];
    clearErrors();
    const bg = fns.wgpuDeviceCreateBindGroup(device, &bgdesc);
    if (bg == null) return GPU_ERROR;
    fns.wgpuInstanceProcessEvents(instance);
    _ = fns.wgpuDevicePoll(device, 0, null);
    if (counters[CTR_GPU_ERRORS] > errs_before) {
        fns.wgpuBindGroupRelease(bg);
        return GPU_ERROR;
    }

    const total_x: u64 = @intFromFloat(wx);
    const y: u32 = @intFromFloat(wy);
    // bound the PER-SUBMIT workgroup count: chunk_x * y <= tile_limit
    const allowed_x: u64 = @max(1, tile_limit / @max(y, 1));

    // BATCHED: one dispatch encoded into the open pass, no submit here.
    // A dispatch needing MORE than one tile can't batch (its tiles want
    // different xoff values from one uniform slot): the batch was submitted
    // and closed above (GPU-TILEDBATCH-01), so it never reaches here batched.
    if (batched and total_x <= allowed_x) {
        const tile = [4]u32{ 0, 0, 0, 0 };
        fns.wgpuQueueWriteBuffer(queue, tile_buf, 0, &tile, 16);
        fns.wgpuComputePassEncoderSetPipeline(g_batch_pass, k.pipeline);
        fns.wgpuComputePassEncoderSetBindGroup(g_batch_pass, 0, bg, 0, null);
        fns.wgpuComputePassEncoderDispatchWorkgroups(g_batch_pass, @intCast(total_x), y, 1);
        g_batch_bgs[g_batch_n] = bg; // released after the batch submits
        g_batch_n += 1;
        counters[CTR_DISPATCH_COUNT] += 1;
        counters[CTR_DISPATCH_MS] += @as(f64, @floatFromInt(timer.read())) / 1e6;
        return OK;
    }
    defer fns.wgpuBindGroupRelease(bg);

    var off: u64 = 0;
    while (off < total_x) {
        const chunk: u32 = @intCast(@min(allowed_x, total_x - off));
        const tile = [4]u32{ @intCast(off), 0, 0, 0 };
        fns.wgpuQueueWriteBuffer(queue, tile_uniform, 0, &tile, 16);

        // Inside a FRAME, encode onto the frame's encoder and submit
        // nothing -- FrameEnd owns the one submit. Outside one, behave
        // exactly as before: own encoder, own submit.
        const enc = if (g_frame_open) g_frame_enc else fns.wgpuDeviceCreateCommandEncoder(device, null);
        // GK0: the checker's timestamp writes ride THIS pass when armed.
        // GC0 (2026-10-28): a dispatch split into chunks writes its START in
        // the first chunk's pass and its END in the last one's, so the GPU
        // clock spans every chunk (and the gaps between their submits, which
        // the split costs). Until then every chunk wrote both into the same
        // two slots and the clock read the LAST chunk alone: tile8 at 4096 x
        // 4096 x 4096 (eight chunks) read 75 ms where the wall clock said 600,
        // and won the foundry's race at that shape.
        var pdesc = std.mem.zeroes(c.WGPUComputePassDescriptor);
        var ts_chunk: c.WGPUPassTimestampWrites = undefined;
        if (g_pass_ts) |ts| {
            ts_chunk = ts.*;
            if (off != 0) ts_chunk.beginningOfPassWriteIndex = c.WGPU_QUERY_SET_INDEX_UNDEFINED;
            if (off + chunk < total_x) ts_chunk.endOfPassWriteIndex = c.WGPU_QUERY_SET_INDEX_UNDEFINED;
            const first = off == 0;
            const last = off + chunk >= total_x;
            pdesc.timestampWrites = if (first or last) &ts_chunk else null;
        }
        const pass = fns.wgpuCommandEncoderBeginComputePass(enc, if (pdesc.timestampWrites != null) &pdesc else null);
        fns.wgpuComputePassEncoderSetPipeline(pass, k.pipeline);
        fns.wgpuComputePassEncoderSetBindGroup(pass, 0, bg, 0, null);
        fns.wgpuComputePassEncoderDispatchWorkgroups(pass, chunk, y, 1);
        fns.wgpuComputePassEncoderEnd(pass);
        fns.wgpuComputePassEncoderRelease(pass);
        if (!g_frame_open) {
            const cmd = fns.wgpuCommandEncoderFinish(enc, null);
            fns.wgpuCommandEncoderRelease(enc);
            fns.wgpuQueueSubmit(queue, 1, &cmd);
            fns.wgpuCommandBufferRelease(cmd);
            counters[CTR_SUBMIT_COUNT] += 1;
            writes_pending = false;
        }
        off += chunk;
    }

    counters[CTR_DISPATCH_COUNT] += 1;
    counters[CTR_DISPATCH_MS] += @as(f64, @floatFromInt(timer.read())) / 1e6;
    return OK;
}

/// Block until all submitted work completes.
pub fn stz_gpu_sync() callconv(.c) i32 {
    if (!deviceAlive()) {
        counters[CTR_FALLBACK_COUNT] += 1;
        return FALLBACK;
    }
    // Sync means everything asked is done, uploads included: a staged write is sent first. Found by the outside
    // witness (GT3b, 2026-11-13): six cycles of upload, Sync and BufferFree of 64 MB, with no op between, held
    // 1,092 MB of the card that the engine counted as 0 live buffers; with a submit the same cycles stay flat.
    if (writes_pending) {
        fns.wgpuQueueSubmit(queue, 0, null);
        counters[CTR_SUBMIT_COUNT] += 1;
        writes_pending = false;
    }
    while (fns.wgpuDevicePoll(device, 1, null) == 0) {}
    return OK;
}

// ---------------- calibration

fn nameHash(name: [*]const u8, name_len: f64) u64 {
    const n: usize = @intFromFloat(name_len);
    return std.hash.Wyhash.hash(0, name[0..n]);
}

fn findFlat(h: u64) ?*CalibEntry {
    for (calib.items) |*e| {
        if (e.hash == h) return e;
    }
    return null;
}

fn setFlat(h: u64, threshold: f64, explicit: bool) void {
    if (findFlat(h)) |e| {
        e.threshold = threshold;
        e.explicit = explicit;
        return;
    }
    calib.append(alloc, .{ .hash = h, .threshold = threshold, .explicit = explicit }) catch {};
}

/// Set an op's crossover EXPLICITLY (this process outranks any file).
pub fn stz_gpu_calib_set(name: [*]const u8, name_len: f64, threshold: f64) callconv(.c) void {
    setFlat(nameHash(name, name_len), threshold, true);
}

/// FILL an op's crossover from a persisted file: only where nothing is set,
/// and never outranking an explicit value. The loaders' entry point.
pub fn stz_gpu_calib_fill(name: [*]const u8, name_len: f64, threshold: f64) callconv(.c) void {
    const h = nameHash(name, name_len);
    if (findFlat(h)) |e| {
        if (e.threshold > 0) return;
        e.threshold = threshold;
        e.explicit = false;
        return;
    }
    setFlat(h, threshold, false);
}

pub fn stz_gpu_calib_get(name: [*]const u8, name_len: f64) callconv(.c) f64 {
    if (findFlat(nameHash(name, name_len))) |e| return e.threshold;
    return 0; // no calibration recorded
}

/// The routing gate. CPU (0) whenever: GPU absent, op uncalibrated, or the
/// problem is below its crossover. GPU (1) only above a measured line.
pub fn stz_gpu_should_dispatch(name: [*]const u8, name_len: f64, problem_n: f64) callconv(.c) i32 {
    if (!available) return 0;
    const t = stz_gpu_calib_get(name, name_len);
    if (t <= 0) return 0;
    return if (problem_n >= t) 1 else 0;
}

// ---------------- shaped calibration (GK1)

/// ceil(log2(x)) -- the class a size falls in; 0 for x <= 1.
pub fn shapeClass(x: f64) u8 {
    if (x <= 1) return 0;
    var cls: u8 = 0;
    var v: f64 = 1;
    while (v < x and cls < 63) : (cls += 1) v *= 2;
    return cls;
}

pub fn stz_gpu_shape_class(x: f64) callconv(.c) f64 {
    return @floatFromInt(shapeClass(x));
}

fn findShaped(h: u64, cn: u8, cd: u8) ?*ShapedEntry {
    for (calib_shaped.items) |*e| {
        if (e.hash == h and e.cn == cn and e.cd == cd) return e;
    }
    return null;
}

fn setShaped(h: u64, cn: u8, cd: u8, ratio: f64, explicit: bool) void {
    if (findShaped(h, cn, cd)) |e| {
        e.ratio = ratio;
        e.explicit = explicit;
        return;
    }
    calib_shaped.append(alloc, .{ .hash = h, .cn = cn, .cd = cd, .ratio = ratio, .explicit = explicit }) catch {};
}

/// Record the measured cpu/gpu ratio for the class of shape (n, d), EXPLICITLY.
pub fn stz_gpu_calib_set_shaped(name: [*]const u8, name_len: f64, n: f64, d: f64, ratio: f64) callconv(.c) void {
    setShaped(nameHash(name, name_len), shapeClass(n), shapeClass(d), ratio, true);
}

/// The same from a persisted file: only where the class is unmeasured.
pub fn stz_gpu_calib_fill_shaped(name: [*]const u8, name_len: f64, n: f64, d: f64, ratio: f64) callconv(.c) void {
    const h = nameHash(name, name_len);
    const cn = shapeClass(n);
    const cd = shapeClass(d);
    if (findShaped(h, cn, cd)) |e| {
        if (e.ratio > 0) return;
        e.ratio = ratio;
        e.explicit = false;
        return;
    }
    setShaped(h, cn, cd, ratio, false);
}

/// The measured ratio for the class of (n, d); 0 = that class was never measured.
pub fn stz_gpu_calib_get_shaped(name: [*]const u8, name_len: f64, n: f64, d: f64) callconv(.c) f64 {
    if (findShaped(nameHash(name, name_len), shapeClass(n), shapeClass(d))) |e| return e.ratio;
    return 0;
}

/// A column's log2 ratio at corpus class `cn`: the class itself when it was
/// measured, else interpolated between the measured classes on either side
/// of it in that column -- never extrapolated. Only entries that would decide
/// on their own count (`explicit_only` when the flat line was set explicitly).
fn columnLog2(h: u64, cd: u8, cn: u8, explicit_only: bool) ?f64 {
    var lo_n: i32 = -1;
    var lo_r: f64 = 0;
    var hi_n: i32 = 1000;
    var hi_r: f64 = 0;
    for (calib_shaped.items) |e| {
        if (e.hash != h or e.cd != cd or e.ratio <= 0) continue;
        if (explicit_only and !e.explicit) continue;
        const en: i32 = e.cn;
        if (en == cn) return std.math.log2(e.ratio);
        if (en < cn and en > lo_n) {
            lo_n = en;
            lo_r = e.ratio;
        }
        if (en > cn and en < hi_n) {
            hi_n = en;
            hi_r = e.ratio;
        }
    }
    if (lo_n < 0 or hi_n == 1000) return null;
    const t = (@as(f64, @floatFromInt(cn)) - @as(f64, @floatFromInt(lo_n))) / @as(f64, @floatFromInt(hi_n - lo_n));
    return std.math.log2(lo_r) + t * (std.math.log2(hi_r) - std.math.log2(lo_r));
}

/// An UNMEASURED class between measured ones, estimated: interpolate in the
/// class's own width column if it has one around this corpus size, else
/// between the nearest measured widths below and above it, each read at this
/// corpus size. Classes are log2 sizes, so this is log-log interpolation of
/// the measured cpu/gpu ratio. Null when nothing brackets the class.
/// Added 2026-10-28 (KP3's gate, under rnxc): a 16-wide column that never
/// crossed sent the flat line beyond the whole ladder, so a 64 x 2,000
/// search -- measured 1.7-1.9x faster on the GPU, between a 16-wide column
/// at 0.3-0.8 and a 256-wide one at 3.4-9.3 -- was routed to the CPU.
fn bracketedLog2(h: u64, cn: u8, cd: u8, explicit_only: bool) ?f64 {
    if (columnLog2(h, cd, cn, explicit_only)) |v| return v;
    var lo_d: i32 = -1;
    var hi_d: i32 = 1000;
    for (calib_shaped.items) |e| {
        if (e.hash != h or e.ratio <= 0) continue;
        if (explicit_only and !e.explicit) continue;
        const ed: i32 = e.cd;
        if (ed < cd and ed > lo_d) lo_d = ed;
        if (ed > cd and ed < hi_d) hi_d = ed;
    }
    if (lo_d < 0 or hi_d == 1000) return null;
    const a = columnLog2(h, @intCast(lo_d), cn, explicit_only) orelse return null;
    const b = columnLog2(h, @intCast(hi_d), cn, explicit_only) orelse return null;
    const t = (@as(f64, @floatFromInt(cd)) - @as(f64, @floatFromInt(lo_d))) / @as(f64, @floatFromInt(hi_d - lo_d));
    return a + t * (b - a);
}

/// The routing DECISION for shape (n, d), device-free (the seam's cheap
/// precheck, run before any device exists):
///   - a measured class decides by its ratio against the margin ...
///   - ... unless the flat line was set EXPLICITLY in this process and the
///     class came from a file: a guard's or tuner's knob outranks the disk
///     (G5's authority order, carried to shapes);
///   - an unmeasured class BRACKETED by measured ones decides by their
///     interpolated ratio (bracketedLog2), under the same authority order;
///   - anything else falls back to the flat line on n*d.
pub fn stz_gpu_calib_route_shaped(name: [*]const u8, name_len: f64, n: f64, d: f64) callconv(.c) i32 {
    const h = nameHash(name, name_len);
    const flat = findFlat(h);
    if (shapedLog2(h, n, d)) |lr| return if (lr >= std.math.log2(CALIB_MARGIN)) 1 else 0;
    const t = if (flat) |f| f.threshold else 0;
    if (t <= 0) return 0;
    return if (n * d >= t) 1 else 0;
}

/// The log2 ratio the shaped route decides by for (n, d): the class's own
/// measured ratio, under the authority order, else the interpolated one;
/// null when neither applies and the flat line decides. One helper for the
/// route and for the estimate below, so the two cannot disagree.
fn shapedLog2(h: u64, n: f64, d: f64) ?f64 {
    const flat = findFlat(h);
    const flat_explicit = flat != null and flat.?.explicit;
    const cn = shapeClass(n);
    const cd = shapeClass(d);
    if (findShaped(h, cn, cd)) |s| {
        if (s.ratio > 0) {
            const flat_outranks = flat_explicit and !s.explicit;
            if (!flat_outranks) return std.math.log2(s.ratio);
        }
    }
    return bracketedLog2(h, cn, cd, flat_explicit);
}

/// The cpu/gpu ratio the shaped route decides by for (n, d): measured for a
/// measured class, interpolated for a bracketed one, 0 when the flat line
/// decides. Added 2026-12-02 (GPU-CALIBSHAPED-FLAKE-01): a store's estimate
/// near the margin is a guess the store itself cannot make with confidence,
/// so a check of the store counts a miss only where the estimate, like the
/// measurement, is outside the margin band.
pub fn stz_gpu_calib_estimate_shaped(name: [*]const u8, name_len: f64, n: f64, d: f64) callconv(.c) f64 {
    if (shapedLog2(nameHash(name, name_len), n, d)) |lr| return std.math.pow(f64, 2.0, lr);
    return 0;
}

/// The shaped gate: device present AND the shaped decision says GPU.
pub fn stz_gpu_should_dispatch_shaped(name: [*]const u8, name_len: f64, n: f64, d: f64) callconv(.c) i32 {
    if (!available) return 0;
    return stz_gpu_calib_route_shaped(name, name_len, n, d);
}

test "the shaped route: an unmeasured class between measured ones is interpolated, never extrapolated" {
    calib.clearRetainingCapacity();
    calib_shaped.clearRetainingCapacity();
    const op = "pairdist";
    // the grid KP3's gate measured on the RTX 3050 under rnxc: 16 wide loses, 256 wide wins
    stz_gpu_calib_set(op.ptr, op.len, 1024001); // the 16 column never crossed: beyond the ladder
    stz_gpu_calib_set_shaped(op.ptr, op.len, 1000, 16, 0.27);
    stz_gpu_calib_set_shaped(op.ptr, op.len, 4000, 16, 0.80);
    stz_gpu_calib_set_shaped(op.ptr, op.len, 1000, 256, 3.4);
    stz_gpu_calib_set_shaped(op.ptr, op.len, 4000, 256, 9.3);
    // 64 x 2000, between both columns and both sizes: estimated ~1.6, GPU (measured 1.7-1.9)
    try std.testing.expectEqual(@as(i32, 1), stz_gpu_calib_route_shaped(op.ptr, op.len, 2000, 64));
    // 16 x 2000, inside the losing column: CPU
    try std.testing.expectEqual(@as(i32, 0), stz_gpu_calib_route_shaped(op.ptr, op.len, 2000, 16));
    // 1024 wide, beyond the widest measured column: no bracket, so the flat line decides --
    // below it at 1024 x 500 (CPU), past it at 1024 x 2000 (GPU)
    try std.testing.expectEqual(@as(i32, 0), stz_gpu_calib_route_shaped(op.ptr, op.len, 500, 1024));
    try std.testing.expectEqual(@as(i32, 1), stz_gpu_calib_route_shaped(op.ptr, op.len, 2000, 1024));
    // 64 x 100000, beyond the largest measured corpus: no bracket, the flat line decides (GPU: n*d is past it)
    try std.testing.expectEqual(@as(i32, 1), stz_gpu_calib_route_shaped(op.ptr, op.len, 100000, 64));
    // the estimate the route decides by: measured where measured, interpolated where bracketed, 0 where the flat line decides
    try std.testing.expectApproxEqAbs(@as(f64, 3.4), stz_gpu_calib_estimate_shaped(op.ptr, op.len, 1000, 256), 1e-9);
    const e64 = stz_gpu_calib_estimate_shaped(op.ptr, op.len, 2000, 64);
    try std.testing.expect(e64 > 1.3 and e64 < 2.0);
    try std.testing.expectEqual(@as(f64, 0), stz_gpu_calib_estimate_shaped(op.ptr, op.len, 2000, 1024));
    calib.clearRetainingCapacity();
    calib_shaped.clearRetainingCapacity();
}

var test_hook_hits: usize = 0;
fn TestHook(comptime i: usize) *const fn () void {
    return &struct {
        fn f() void {
            _ = i;
            test_hook_hits += 1;
        }
    }.f;
}

test "the lease: a second holder is refused after its wait, names the holder, and takes it once it is let go" {
    var tmp = std.testing.tmpDir(.{});
    defer tmp.cleanup();
    const dir = try tmp.dir.realpathAlloc(std.testing.allocator, ".");
    defer std.testing.allocator.free(dir);
    const path = try std.fs.path.join(std.testing.allocator, &.{ dir, "stz_gpu_lease_test.lock" });
    defer std.testing.allocator.free(path);

    const a = takeLeaseAt(path, 0);
    try std.testing.expectEqual(LEASE_TAKEN, a.outcome);
    // two handles of one process are one owner (LEASE_SHARED, tested below); to stand for ANOTHER process, the
    // holder's record names a process id that is not this one
    try a.file.?.pwriteAll("999999999           ", 8);
    // a second handle meets the lock exactly as a second process would
    const b = takeLeaseAt(path, 120);
    try std.testing.expectEqual(LEASE_REFUSED, b.outcome);
    try std.testing.expect(b.waited_ms >= 120);
    try std.testing.expectEqual(@as(f64, 999999999), b.other_pid);
    try std.testing.expect(b.file == null);

    // the holder lets go while the second one waits: it takes the lease and says it waited
    const Release = struct {
        fn run(f: std.fs.File) void {
            std.Thread.sleep(150 * std.time.ns_per_ms);
            f.unlock();
            f.close();
        }
    };
    const th = try std.Thread.spawn(.{}, Release.run, .{a.file.?});
    const c2 = takeLeaseAt(path, 5000);
    th.join();
    try std.testing.expectEqual(LEASE_TAKEN_AFTER_WAIT, c2.outcome);
    try std.testing.expect(c2.waited_ms >= 100 and c2.waited_ms < 5000);
    c2.file.?.unlock();
    c2.file.?.close();
}

test "the lease: a second engine library of the SAME process shares it at once, holding nothing" {
    var tmp = std.testing.tmpDir(.{});
    defer tmp.cleanup();
    const dir = try tmp.dir.realpathAlloc(std.testing.allocator, ".");
    defer std.testing.allocator.free(dir);
    const path = try std.fs.path.join(std.testing.allocator, &.{ dir, "stz_gpu_lease_shared.lock" });
    defer std.testing.allocator.free(path);

    const a = takeLeaseAt(path, 0);
    try std.testing.expectEqual(LEASE_TAKEN, a.outcome);
    const b = takeLeaseAt(path, 5000);
    try std.testing.expectEqual(LEASE_SHARED, b.outcome);
    try std.testing.expect(b.waited_ms < 1000);
    try std.testing.expect(b.file == null);
    try std.testing.expectEqual(@as(f64, @floatFromInt(myPid())), b.other_pid);
    a.file.?.unlock();
    a.file.?.close();
}

test "the lease's state reading: an unknown kind is -1, and no lease is held before a device opens" {
    try std.testing.expectEqual(@as(f64, -1), stz_gpu_lease(9));
    try std.testing.expectEqual(@as(f64, 0), stz_gpu_lease(3));
}

test "the outside witness: a reading or -1, never a made-up zero; an unknown kind is -1" {
    try std.testing.expectEqual(@as(f64, -1), stz_gpu_process_memory(3));
    try std.testing.expectEqual(@as(f64, -1), stz_gpu_process_memory(-1));
    const d = stz_gpu_process_memory(0);
    if (builtin.os.tag == .windows) {
        // PDH is part of Windows: the reading exists, and a test process that made no device holds none
        try std.testing.expect(d >= 0);
    } else try std.testing.expectEqual(@as(f64, -1), d);
}

test "the close-hook registry holds every module that registers one, counts a full registry, and runs each hook once" {
    close_hooks = @splat(null);
    close_hooks_dropped = 0;
    test_hook_hits = 0;
    // nine register today: all of them fit, with room for as many again and more
    inline for (0..9) |i| registerDeviceCloseHook(TestHook(i));
    try std.testing.expectEqual(@as(f64, 9), stz_gpu_close_hooks(0));
    try std.testing.expectEqual(@as(f64, 0), stz_gpu_close_hooks(1));
    // registering the same hook again is not a second hook and not a drop
    registerDeviceCloseHook(TestHook(3));
    try std.testing.expectEqual(@as(f64, 9), stz_gpu_close_hooks(0));
    try std.testing.expectEqual(@as(f64, 0), stz_gpu_close_hooks(1));
    // fill it, then three more: three are dropped AND counted, none vanishes silently
    inline for (9..MAX_CLOSE_HOOKS + 3) |i| registerDeviceCloseHook(TestHook(i));
    try std.testing.expectEqual(@as(f64, MAX_CLOSE_HOOKS), stz_gpu_close_hooks(0));
    try std.testing.expectEqual(@as(f64, 3), stz_gpu_close_hooks(1));
    // closing runs every registered hook exactly once
    runCloseHooks();
    try std.testing.expectEqual(@as(usize, MAX_CLOSE_HOOKS), test_hook_hits);
    try std.testing.expectEqual(@as(f64, -1), stz_gpu_close_hooks(2));
    close_hooks = @splat(null);
    close_hooks_dropped = 0;
}

test "shape classes are powers-of-two ceilings" {
    try std.testing.expectEqual(@as(u8, 0), shapeClass(1));
    try std.testing.expectEqual(@as(u8, 4), shapeClass(16));
    try std.testing.expectEqual(@as(u8, 10), shapeClass(1000));
    try std.testing.expectEqual(@as(u8, 10), shapeClass(1024));
    try std.testing.expectEqual(@as(u8, 11), shapeClass(1025));
    try std.testing.expectEqual(@as(u8, 12), shapeClass(4000));
    try std.testing.expectEqual(@as(u8, 14), shapeClass(16000));
}

test "the shaped route: measured class decides, explicit flat outranks a filled class, unmeasured falls back" {
    calib.clearRetainingCapacity();
    calib_shaped.clearRetainingCapacity();
    const op = "testop";
    const L: f64 = @floatFromInt(op.len);
    // no calibration at all: CPU
    try std.testing.expectEqual(@as(i32, 0), stz_gpu_calib_route_shaped(op, L, 4000, 256));
    // a flat line filled from disk: n*d decides
    stz_gpu_calib_fill(op, L, 100000);
    try std.testing.expectEqual(@as(i32, 1), stz_gpu_calib_route_shaped(op, L, 4000, 256));
    try std.testing.expectEqual(@as(i32, 0), stz_gpu_calib_route_shaped(op, L, 100, 16));
    // a measured class that LOSES overrides the flat line for its class only
    stz_gpu_calib_fill_shaped(op, L, 4000, 256, 0.6);
    try std.testing.expectEqual(@as(i32, 0), stz_gpu_calib_route_shaped(op, L, 3000, 200)); // same class
    try std.testing.expectEqual(@as(i32, 1), stz_gpu_calib_route_shaped(op, L, 4000, 1024)); // other class: flat
    // a measured class that wins, but under the margin, stays CPU
    stz_gpu_calib_set_shaped(op, L, 1000, 16, 1.1);
    try std.testing.expectEqual(@as(i32, 0), stz_gpu_calib_route_shaped(op, L, 1000, 16));
    stz_gpu_calib_set_shaped(op, L, 1000, 16, 2.0);
    try std.testing.expectEqual(@as(i32, 1), stz_gpu_calib_route_shaped(op, L, 1000, 16));
    // an EXPLICIT flat line outranks the FILLED losing class (a guard forcing a route)
    stz_gpu_calib_set(op, L, 1);
    try std.testing.expectEqual(@as(i32, 1), stz_gpu_calib_route_shaped(op, L, 4000, 256));
    // ... but not an explicit shaped one (both in-process: the specific wins)
    stz_gpu_calib_set_shaped(op, L, 4000, 256, 0.6);
    try std.testing.expectEqual(@as(i32, 0), stz_gpu_calib_route_shaped(op, L, 4000, 256));
    // setting 0 clears the class: back to the flat line
    stz_gpu_calib_set_shaped(op, L, 4000, 256, 0);
    try std.testing.expectEqual(@as(i32, 1), stz_gpu_calib_route_shaped(op, L, 4000, 256));
    // fill never overrides a set value
    stz_gpu_calib_fill(op, L, 999);
    try std.testing.expectEqual(@as(f64, 1), stz_gpu_calib_get(op, L));
}

test {
    // exercised end-to-end by the Ring guard (base/test/gpu/); unit surface
    // here is just the id arithmetic
    const id = makeId(5, 3);
    try std.testing.expectEqual(@as(i64, (3 << 32) | 6), id);
}
