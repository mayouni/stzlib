//! The GPU plane's lifecycle layer, ported from `engine/src/gpu.zig` at stzlib 9f08c4dec function by function: wgpu
//! loaded at run time, the instance, adapters and device, the GPU lease, the generation-keyed id tables of buffers,
//! textures and kernels, the bounded VRAM cache with FIFO eviction, the WGSL compile cache, dispatch with TDR tiling,
//! batches and frames, the calibration stores, the counters and the two error slots. Shared by stz_gpu and, later,
//! stz_neural and stz_stats, which carry the same code in the Zig engine; each library that links this crate has its
//! own copy of the state, as each Zig DLL has its own.
//!
//! The contract kept (rulings of the stzlib-rust desk on GPU-SPLIT-01):
//! * an object is an integer id `(generation << 32) | (slot + 1)` of this layer's own tables, never a Haro handle: a
//!   freed or evicted id answers STALE (2), as the library expects;
//! * wgpu-native is loaded at Init from the path the library passes, with LoadLibraryExW, and its 71 functions are
//!   resolved as one unit or not at all (`wgpu::Fns::resolve`);
//! * the lease is the same file and the same byte as the Zig's, so a Zig stz_neural and this library exclude each
//!   other.
//!
//! The state, and why it is split: wgpu's callbacks (device ready, uncaptured error, device lost, map done) run
//! INSIDE this layer's own calls to wgpu (process-events, poll, request-device), and the device-lost one may run on a
//! wgpu thread. So what they touch is never under the main lock: availability and the ready and map flags are
//! atomics, the counters and the error slots have their own small locks, and the main state (`CORE`) is held across
//! wgpu calls by the functions of this file only. The hooks of the layers above (close, frame end) run with the main
//! lock released, so a hook may call back into this layer.
//!
//! Differences from the Zig column, each in part A's report:
//! * the error slots hold a message whole (gpu.zig keeps 2,048 bytes of it) and an adapter's name whole (the bridge
//!   keeps 256 bytes);
//! * a number that becomes an integer (a budget, a tile limit, a size, a texture's side and kind, a dispatch's
//!   workgroups) is cut toward zero as @intFromFloat cuts it, and refused when it cannot fit (NaN, an infinity, past
//!   the type), where @intFromFloat stops the host;
//! * the compile cache and the calibration stores key by the whole text and name, where the Zig keys by their Wyhash
//!   (the same answers, without a collision);
//! * the path given to Init has its `/` turned into `\` before LoadLibraryExW, as Zig's std.DynLib does it.

use crate::wgpu::*;
use crate::num::*;
use crate::win;
use std::ffi::c_void;
use std::fs::File;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

// ---- status codes ---------------------------------------------------------------------------------------------------

pub const OK: i32 = 0;
/// no device (not initialized, lost, no runtime)
pub const FALLBACK: i32 = 1;
/// generation mismatch: the object was evicted or freed
pub const STALE: i32 = 2;
pub const BAD_ARG: i32 = 3;
/// exceeds device limits or the whole VRAM budget
pub const TOO_LARGE: i32 = 4;
/// a device-side validation or internal error was captured
pub const GPU_ERROR: i32 = 5;

// ---- counters (indices are a public contract: append, never renumber) -----------------------------------------------

pub const CTR_DISPATCH_COUNT: usize = 0;
pub const CTR_DISPATCH_MS: usize = 1;
pub const CTR_TRANSFER_BYTES: usize = 2;
pub const CTR_FALLBACK_COUNT: usize = 3;
pub const CTR_COMPILE_COUNT: usize = 4;
pub const CTR_COMPILE_HITS: usize = 5;
pub const CTR_SUBMIT_COUNT: usize = 6;
pub const CTR_EVICT_COUNT: usize = 7;
pub const CTR_BUFFER_LIVE: usize = 8;
pub const CTR_GPU_ERRORS: usize = 9;
pub const CTR_RPIPE_COMPILE: usize = 10;
pub const CTR_RPIPE_HITS: usize = 11;
pub const CTR_DRAW_COUNT: usize = 12;
pub const CTR_TEXTURE_LIVE: usize = 13;
pub const CTR_VARIANT_DISPATCH: usize = 14;
const N_COUNTERS: usize = 15;

/// The shared op-params uniform's size.
pub const PARAMS_BYTES: usize = 64;

pub const TEX_TARGET: i32 = 0;
pub const TEX_NEAREST: i32 = 1;
pub const TEX_LINEAR: i32 = 2;
pub const TEX_DEPTH: i32 = 3;
pub const TEX_SRGB: i32 = 4;
/// Every render pass is multisampled at this count (gpu.zig: one count everywhere cannot disagree with itself).
pub const MSAA_SAMPLES: u32 = 4;

pub const LEASE_NONE: i32 = 0;
pub const LEASE_TAKEN: i32 = 1;
pub const LEASE_TAKEN_AFTER_WAIT: i32 = 2;
pub const LEASE_REFUSED: i32 = 3;
pub const LEASE_OFF: i32 = 4;
pub const LEASE_UNAVAILABLE: i32 = 5;
pub const LEASE_SHARED: i32 = 6;

/// The GPU must win by this much to be routed to.
pub const CALIB_MARGIN: f64 = 1.3;

const MAX_CLOSE_HOOKS: usize = 32;
const MAX_FRAME_END_HOOKS: usize = 4;
const BATCH_MAX: usize = 512;
/// default WebGPU maxStorageBuffersPerShaderStage
const MAX_BIND_BUFFERS: usize = 8;

// ---- what wgpu's callbacks touch: never under CORE ------------------------------------------------------------------

static AVAILABLE: AtomicBool = AtomicBool::new(false);
static DEVICE_READY: AtomicBool = AtomicBool::new(false);
static REQUESTED_DEVICE: AtomicPtr<WGPUDeviceImpl> = AtomicPtr::new(null_mut());
static MAP_DONE: AtomicBool = AtomicBool::new(false);
static MAP_OK: AtomicBool = AtomicBool::new(false);
static COUNTERS: Mutex<[f64; N_COUNTERS]> = Mutex::new([0.0; N_COUNTERS]);

/// The two error slots: the last error, and the FIRST since the last clear (gpu.zig: a shader that fails validation
/// raises the parser's error, then the pipeline's; the first names the line).
struct Errors {
    last: Vec<u8>,
    first: Vec<u8>,
}
static ERRORS: Mutex<Errors> = Mutex::new(Errors { last: Vec::new(), first: Vec::new() });

fn counters() -> MutexGuard<'static, [f64; N_COUNTERS]> {
    COUNTERS.lock().unwrap_or_else(|p| p.into_inner())
}

fn errors() -> MutexGuard<'static, Errors> {
    ERRORS.lock().unwrap_or_else(|p| p.into_inner())
}

/// Adds `v` to counter `idx` (an index past the counters is ignored).
pub fn bump_counter(idx: usize, v: f64) {
    if let Some(c) = counters().get_mut(idx) {
        *c += v;
    }
}

fn counter_value(idx: usize) -> f64 {
    counters().get(idx).copied().unwrap_or(0.0)
}

/// An op refused because the device is absent: the refusal is counted at the layer that refuses.
pub fn count_fallback() {
    bump_counter(CTR_FALLBACK_COUNT, 1.0);
}

pub fn set_last_error(msg: &[u8]) {
    let mut e = errors();
    e.last = msg.to_vec();
    if e.first.is_empty() && !msg.is_empty() {
        e.first = msg.to_vec();
    }
}

/// Forget both slots: the start of anything whose first error is the one worth reading.
pub fn clear_errors() {
    let mut e = errors();
    e.last.clear();
    e.first.clear();
}

pub fn last_error() -> Vec<u8> {
    errors().last.clone()
}

/// The first error since the last clear: the cause, where last_error is the symptom that followed it.
pub fn first_error() -> Vec<u8> {
    errors().first.clone()
}

pub fn stz_gpu_error_clear() {
    clear_errors();
}

/// A text as wgpu's string view (it lives as long as `s`).
pub fn sv(s: &[u8]) -> WGPUStringView {
    WGPUStringView { data: s.as_ptr().cast(), length: s.len() }
}

/// The bytes of a string view wgpu handed over: empty for a null one, up to the NUL for a WGPU_STRLEN one.
///
/// # Safety
/// `v` is a view wgpu-native handed this layer, valid for the call that handed it.
pub unsafe fn sv_bytes(v: WGPUStringView) -> Vec<u8> {
    if v.data.is_null() {
        return Vec::new();
    }
    if v.length == WGPU_STRLEN {
        // SAFETY: a WGPU_STRLEN view is a NUL-terminated text, as this function's contract says
        return unsafe { std::ffi::CStr::from_ptr(v.data) }.to_bytes().to_vec();
    }
    // SAFETY: data points at `length` bytes, as this function's contract says
    unsafe { std::slice::from_raw_parts(v.data.cast::<u8>(), v.length) }.to_vec()
}

unsafe extern "C" fn on_device(
    status: WGPURequestDeviceStatus,
    dev: WGPUDevice,
    message: WGPUStringView,
    _u1: *mut c_void,
    _u2: *mut c_void,
) {
    if status == WGPURequestDeviceStatus_Success {
        REQUESTED_DEVICE.store(dev, Ordering::SeqCst);
    } else {
        // SAFETY: the view wgpu hands this callback, valid for it
        set_last_error(&unsafe { sv_bytes(message) });
    }
    DEVICE_READY.store(true, Ordering::SeqCst);
}

unsafe extern "C" fn on_uncaptured_error(
    _device: *const WGPUDevice,
    _ty: WGPUErrorType,
    message: WGPUStringView,
    _u1: *mut c_void,
    _u2: *mut c_void,
) {
    bump_counter(CTR_GPU_ERRORS, 1.0);
    // SAFETY: as above
    let m = unsafe { sv_bytes(message) };
    set_last_error(&m);
    // a lost device reports itself HERE even when the device-lost callback is never delivered (gpu.zig, 2026-11-06)
    if m.windows(7).any(|w| w == b"is lost") {
        AVAILABLE.store(false, Ordering::SeqCst);
    }
}

unsafe extern "C" fn on_device_lost(
    _device: *const WGPUDevice,
    _reason: WGPUDeviceLostReason,
    message: WGPUStringView,
    _u1: *mut c_void,
    _u2: *mut c_void,
) {
    if AVAILABLE.load(Ordering::SeqCst) {
        bump_counter(CTR_GPU_ERRORS, 1.0);
        // SAFETY: as above
        set_last_error(&unsafe { sv_bytes(message) });
        AVAILABLE.store(false, Ordering::SeqCst);
    }
}

unsafe extern "C" fn on_map(status: WGPUMapAsyncStatus, message: WGPUStringView, _u1: *mut c_void, _u2: *mut c_void) {
    let ok = status == WGPUMapAsyncStatus_Success;
    MAP_OK.store(ok, Ordering::SeqCst);
    if !ok {
        // SAFETY: as above
        set_last_error(&unsafe { sv_bytes(message) });
    }
    MAP_DONE.store(true, Ordering::SeqCst);
}

// ---- the main state -------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct BufferSlot {
    buf: WGPUBuffer,
    size: usize,
    generation: u32,
    live: bool,
    /// creation order, for FIFO eviction
    birth: u64,
}

#[derive(Clone, Copy)]
struct TextureSlot {
    tex: WGPUTexture,
    view: WGPUTextureView,
    /// the multisampled companion a target is drawn into, made on first use
    ms_tex: WGPUTexture,
    ms_view: WGPUTextureView,
    w: u32,
    h: u32,
    kind: i32,
    bytes: usize,
    generation: u32,
    live: bool,
    birth: u64,
    /// a swapchain frame adopted for one frame: not budgeted, never evicted
    pinned: bool,
}

impl TextureSlot {
    fn empty() -> TextureSlot {
        TextureSlot {
            tex: null_mut(),
            view: null_mut(),
            ms_tex: null_mut(),
            ms_view: null_mut(),
            w: 0,
            h: 0,
            kind: 0,
            bytes: 0,
            generation: 1,
            live: false,
            birth: 0,
            pinned: false,
        }
    }
}

struct KernelSlot {
    pipeline: WGPUComputePipeline,
    layout: WGPUBindGroupLayout,
    text: Vec<u8>,
}

struct CalibEntry {
    name: Vec<u8>,
    threshold: f64,
    explicit: bool,
}

struct ShapedEntry {
    name: Vec<u8>,
    cn: u8,
    cd: u8,
    ratio: f64,
    explicit: bool,
}

struct Lease {
    file: Option<File>,
    outcome: i32,
    waited_ms: f64,
    other_pid: f64,
}

struct Core {
    lib: win::Hmodule,
    fns: Option<Fns>,
    instance: WGPUInstance,
    adapters: Vec<WGPUAdapter>,
    device: WGPUDevice,
    queue: WGPUQueue,
    /// the ONE shared StzTile uniform
    tile_uniform: WGPUBuffer,
    /// the shared op-params uniform
    params_uniform: WGPUBuffer,
    selected_adapter: i32,
    timestamps: bool,
    f16: bool,
    f16_offered: bool,
    subgroups_offered: bool,
    buffers: Vec<BufferSlot>,
    textures: Vec<TextureSlot>,
    kernels: Vec<KernelSlot>,
    birth_counter: u64,
    vram_budget: usize,
    vram_in_use: usize,
    /// max workgroups per submit (TDR tiling)
    tile_limit: u32,
    calib: Vec<CalibEntry>,
    calib_shaped: Vec<ShapedEntry>,
    /// a write staged by wgpuQueueWriteBuffer reaches the device only with the next submit
    writes_pending: bool,
    batching: bool,
    batch_enc: WGPUCommandEncoder,
    batch_pass: WGPUComputePassEncoder,
    batch_n: usize,
    batch_bgs: Vec<WGPUBindGroup>,
    pool_tile: Vec<WGPUBuffer>,
    pool_params: Vec<WGPUBuffer>,
    frame_enc: WGPUCommandEncoder,
    frame_open: bool,
    /// set by the checker around ONE immediate dispatch: the compute pass then writes timestamps here
    pass_ts: Option<WGPUPassTimestampWrites>,
    lease: Lease,
}

// SAFETY: Core holds raw handles of wgpu-native objects (which wgpu-native lets any thread use) and of a loaded
// library; it is only ever reached under the CORE mutex.
unsafe impl Send for Core {}

impl Core {
    fn new() -> Core {
        Core {
            lib: null_mut(),
            fns: None,
            instance: null_mut(),
            adapters: Vec::new(),
            device: null_mut(),
            queue: null_mut(),
            tile_uniform: null_mut(),
            params_uniform: null_mut(),
            selected_adapter: -1,
            timestamps: false,
            f16: false,
            f16_offered: false,
            subgroups_offered: false,
            buffers: Vec::new(),
            textures: Vec::new(),
            kernels: Vec::new(),
            birth_counter: 0,
            vram_budget: 1 << 30,
            vram_in_use: 0,
            tile_limit: 32768,
            calib: Vec::new(),
            calib_shaped: Vec::new(),
            writes_pending: false,
            batching: false,
            batch_enc: null_mut(),
            batch_pass: null_mut(),
            batch_n: 0,
            batch_bgs: vec![null_mut(); BATCH_MAX],
            pool_tile: vec![null_mut(); BATCH_MAX],
            pool_params: vec![null_mut(); BATCH_MAX],
            frame_enc: null_mut(),
            frame_open: false,
            pass_ts: None,
            lease: Lease { file: None, outcome: LEASE_NONE, waited_ms: 0.0, other_pid: 0.0 },
        }
    }
}

static CORE: Mutex<Option<Core>> = Mutex::new(None);

/// The main state, made at first use. A panic while it was held (a refused conversion) leaves it as far as it got.
fn lock() -> MutexGuard<'static, Option<Core>> {
    CORE.lock().unwrap_or_else(|p| p.into_inner())
}

fn with_core<R>(f: impl FnOnce(&mut Core) -> R) -> R {
    let mut g = lock();
    f(g.get_or_insert_with(Core::new))
}

// ---- hooks of the layers above --------------------------------------------------------------------------------------

struct Hooks {
    close: [Option<fn()>; MAX_CLOSE_HOOKS],
    dropped: usize,
    frame_end: [Option<fn()>; MAX_FRAME_END_HOOKS],
}
static HOOKS: Mutex<Hooks> =
    Mutex::new(Hooks { close: [None; MAX_CLOSE_HOOKS], dropped: 0, frame_end: [None; MAX_FRAME_END_HOOKS] });

fn hooks() -> MutexGuard<'static, Hooks> {
    HOOKS.lock().unwrap_or_else(|p| p.into_inner())
}

/// A layer built on this one (render, scene, ...) drops its device-scoped objects in this hook when the device goes.
/// Registering the same hook twice is one hook; a full registry COUNTS the registration it drops.
pub fn register_device_close_hook(f: fn()) {
    let mut h = hooks();
    for slot in h.close.iter_mut() {
        match slot {
            Some(existing) if std::ptr::fn_addr_eq(*existing, f) => return,
            Some(_) => continue,
            None => {
                *slot = Some(f);
                return;
            }
        }
    }
    h.dropped += 1;
}

/// 0: how many close hooks are registered; 1: how many registrations found the registry full; -1 otherwise.
pub fn stz_gpu_close_hooks(which: i32) -> f64 {
    let h = hooks();
    match which {
        // counts far below 2^53: exact as doubles
        1 => f64_of_usize(h.dropped),
        0 => f64_of_usize(h.close.iter().filter(|x| x.is_some()).count()),
        _ => -1.0,
    }
}

fn run_close_hooks() {
    let list: Vec<fn()> = hooks().close.iter().flatten().copied().collect();
    for f in list {
        f();
    }
}

/// gpu_render registers here so its bind groups are released AFTER the frame submits.
pub fn register_frame_end_hook(f: fn()) {
    let mut h = hooks();
    if let Some(slot) = h.frame_end.iter_mut().find(|s| s.is_none()) {
        *slot = Some(f);
    }
}

// ---- wgpu, loaded at run time ---------------------------------------------------------------------------------------

fn load_wgpu(c: &mut Core, path: &[u8]) -> bool {
    if c.fns.is_some() {
        return true;
    }
    let Ok(p) = std::str::from_utf8(path) else {
        return false;
    };
    let p = p.replace('/', "\\");
    let lib = win::load_library(&p);
    if lib.is_null() {
        return false;
    }
    // SAFETY: lib stays loaded for the life of the process (it is never freed once the table is kept), and the library
    // the caller names is wgpu-native v29.0.1.1, whose exports have the types of wgpu.rs.
    let fns = unsafe { Fns::resolve(&|name| win::symbol(lib, name)) };
    match fns {
        Some(f) => {
            c.lib = lib;
            c.fns = Some(f);
            true
        }
        None => {
            win::free_library(lib);
            false
        }
    }
}

/// The loaded table, once Init has loaded it: for the layers above, which call wgpu themselves.
pub fn wfns() -> Option<Fns> {
    with_core(|c| c.fns)
}

/// An instance restricted to `backends` (a WGPUInstanceBackend mask; All = 0).
fn create_instance(f: &Fns, backends: WGPUInstanceBackend) -> WGPUInstance {
    let mut extras = WGPUInstanceExtras::default();
    extras.chain.sType = WGPUSType_InstanceExtras;
    extras.backends = backends;
    let mut idesc = WGPUInstanceDescriptor::default();
    idesc.nextInChain = &mut extras.chain;
    // SAFETY: idesc and the extras it chains live for the call
    unsafe { (f.wgpuCreateInstance)(&idesc) }
}

fn adapter_info(f: &Fns, a: WGPUAdapter) -> (WGPUAdapterType, Vec<u8>, u32, u32) {
    let mut info = WGPUAdapterInfo::default();
    // SAFETY: a is an adapter of this instance; info is filled by the call and its members freed below
    let _ = unsafe { (f.wgpuAdapterGetInfo)(a, &mut info) };
    // SAFETY: the views of info are valid until its members are freed
    let name = unsafe { sv_bytes(info.device) };
    let r = (info.adapterType, name, info.vendorID, info.deviceID);
    // SAFETY: info was filled by wgpuAdapterGetInfo above
    unsafe { (f.wgpuAdapterInfoFreeMembers)(info) };
    r
}

/// Init(path): load the runtime, make the instance (Vulkan first, every backend when Vulkan lists nothing), list the
/// adapters, and open the device on the first discrete one (else the first). 1 when a device is open, 0 otherwise.
pub fn stz_gpu_init(path: &[u8]) -> i32 {
    if AVAILABLE.load(Ordering::SeqCst) {
        return 1;
    }
    // a device LOST under us: clean the dead one up before opening the next
    if with_core(|c| !c.device.is_null()) {
        close_device();
    }
    clear_errors();
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !load_wgpu(c, path) {
        set_last_error(b"wgpu runtime not loadable");
        return 0;
    }
    let Some(f) = c.fns else { return 0 };
    if c.instance.is_null() {
        c.instance = create_instance(&f, WGPUInstanceBackend_Vulkan);
        if c.instance.is_null() {
            set_last_error(b"wgpuCreateInstance failed");
            return 0;
        }
    }
    if c.adapters.is_empty() {
        // SAFETY: the instance is live; no options, and a null list asks for the count only
        let mut count = unsafe { (f.wgpuInstanceEnumerateAdapters)(c.instance, null(), null_mut()) };
        if count == 0 {
            // SAFETY: the instance is live and released once
            unsafe { (f.wgpuInstanceRelease)(c.instance) };
            c.instance = create_instance(&f, WGPUInstanceBackend_All);
            if c.instance.is_null() {
                set_last_error(b"wgpuCreateInstance failed");
                return 0;
            }
            // SAFETY: as above
            count = unsafe { (f.wgpuInstanceEnumerateAdapters)(c.instance, null(), null_mut()) };
        }
        if count == 0 {
            set_last_error(b"no adapters");
            return 0;
        }
        let mut list: Vec<WGPUAdapter> = vec![null_mut(); count];
        // SAFETY: list has room for the `count` adapters the call writes
        let _ = unsafe { (f.wgpuInstanceEnumerateAdapters)(c.instance, null(), list.as_mut_ptr()) };
        c.adapters = list;
    }
    // first discrete, else adapter 0
    let mut pick = 0;
    for (i, &a) in c.adapters.iter().enumerate() {
        if adapter_info(&f, a).0 == WGPUAdapterType_DiscreteGPU {
            pick = i;
            break;
        }
    }
    open_device_on(c, pick)
}

/// Opens the device on adapter `idx` under the GPU lease: one process at a time owns an adapter.
fn open_device_on(c: &mut Core, idx: usize) -> i32 {
    if idx >= c.adapters.len() {
        return 0;
    }
    if !acquire_lease(c, idx) {
        return 0;
    }
    let r = open_device_on_leased(c, idx);
    if r == 0 {
        release_lease(c);
    }
    r
}

fn uniform(f: &Fns, device: WGPUDevice, label: &'static [u8], size: u64) -> WGPUBuffer {
    let mut d = WGPUBufferDescriptor::default();
    d.label = sv(label);
    d.usage = WGPUBufferUsage_Uniform | WGPUBufferUsage_CopyDst;
    d.size = size;
    // SAFETY: device is live; d lives for the call
    unsafe { (f.wgpuDeviceCreateBuffer)(device, &d) }
}

fn open_device_on_leased(c: &mut Core, idx: usize) -> i32 {
    let Some(f) = c.fns else { return 0 };
    let adapter = c.adapters[idx];
    let mut desc = WGPUDeviceDescriptor::default();
    desc.label = sv(b"stz_gpu");
    desc.uncapturedErrorCallbackInfo = WGPUUncapturedErrorCallbackInfo {
        nextInChain: null_mut(),
        callback: Some(on_uncaptured_error),
        userdata1: null_mut(),
        userdata2: null_mut(),
    };
    // SPONTANEOUS: the loss must be known the moment it happens (gpu.zig, probed 2026-11-06)
    desc.deviceLostCallbackInfo = WGPUDeviceLostCallbackInfo {
        nextInChain: null_mut(),
        mode: WGPUCallbackMode_AllowSpontaneous,
        callback: Some(on_device_lost),
        userdata1: null_mut(),
        userdata2: null_mut(),
    };
    let cbinfo = WGPURequestDeviceCallbackInfo {
        nextInChain: null_mut(),
        mode: WGPUCallbackMode_AllowProcessEvents,
        callback: Some(on_device),
        userdata1: null_mut(),
        userdata2: null_mut(),
    };
    // SAFETY (the three below): adapter is one of this instance's
    c.timestamps = unsafe { (f.wgpuAdapterHasFeature)(adapter, WGPUFeatureName_TimestampQuery) } != 0;
    c.f16_offered = unsafe { (f.wgpuAdapterHasFeature)(adapter, WGPUFeatureName_ShaderF16) } != 0;
    c.subgroups_offered = unsafe { (f.wgpuAdapterHasFeature)(adapter, WGPUFeatureName_Subgroups) } != 0;
    c.f16 = c.f16_offered;
    let mut feats: [WGPUFeatureName; 2] = [0; 2];
    loop {
        let mut nf = 0;
        if c.timestamps {
            feats[nf] = WGPUFeatureName_TimestampQuery;
            nf += 1;
        }
        if c.f16 {
            feats[nf] = WGPUFeatureName_ShaderF16;
            nf += 1;
        }
        desc.requiredFeatureCount = nf;
        desc.requiredFeatures = if nf > 0 { feats.as_ptr() } else { null() };
        DEVICE_READY.store(false, Ordering::SeqCst);
        REQUESTED_DEVICE.store(null_mut(), Ordering::SeqCst);
        // SAFETY: desc and feats live through the wait below, in which wgpu calls on_device
        let _ = unsafe { (f.wgpuAdapterRequestDevice)(adapter, &desc, cbinfo) };
        while !DEVICE_READY.load(Ordering::SeqCst) {
            // SAFETY: the instance is live
            unsafe { (f.wgpuInstanceProcessEvents)(c.instance) };
        }
        if !REQUESTED_DEVICE.load(Ordering::SeqCst).is_null() {
            break;
        }
        // advertised, then refused: drop shader-f16 first, then the second clock
        if c.f16 {
            c.f16 = false;
            continue;
        }
        if c.timestamps {
            c.timestamps = false;
            continue;
        }
        break;
    }
    let dev = REQUESTED_DEVICE.load(Ordering::SeqCst);
    if dev.is_null() {
        return 0;
    }
    c.device = dev;
    // SAFETY: the device is live
    c.queue = unsafe { (f.wgpuDeviceGetQueue)(c.device) };
    if c.queue.is_null() {
        return 0;
    }
    c.tile_uniform = uniform(&f, c.device, b"stz_tile", 16);
    if c.tile_uniform.is_null() {
        return 0;
    }
    c.params_uniform = uniform(&f, c.device, b"stz_params", 64);
    if c.params_uniform.is_null() {
        return 0;
    }
    c.selected_adapter = i32::try_from(idx).unwrap_or(-1);
    AVAILABLE.store(true, Ordering::SeqCst);
    1
}

/// Tear down device-scoped state (buffers, textures, kernels, batch, uniforms, device); keep the instance and the
/// adapter list. The layers' close hooks run first, with the main state unlocked.
fn close_device() {
    {
        let mut g = lock();
        let c = g.get_or_insert_with(Core::new);
        c.writes_pending = false;
        if !AVAILABLE.load(Ordering::SeqCst) && c.device.is_null() {
            release_lease(c);
            return;
        }
        AVAILABLE.store(false, Ordering::SeqCst);
    }
    run_close_hooks();
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    for i in 0..c.buffers.len() {
        if c.buffers[i].live {
            destroy_slot(c, i);
        }
    }
    for i in 0..c.textures.len() {
        if c.textures[i].live {
            destroy_texture_slot(c, i);
        }
    }
    if let Some(f) = c.fns {
        for k in &c.kernels {
            // SAFETY (both): objects this layer made and releases once
            if !k.layout.is_null() {
                unsafe { (f.wgpuBindGroupLayoutRelease)(k.layout) };
            }
            if !k.pipeline.is_null() {
                unsafe { (f.wgpuComputePipelineRelease)(k.pipeline) };
            }
        }
        c.kernels.clear();
        if c.batching {
            // a device going away mid-batch: drop the encoding, nothing was submitted
            c.batching = false;
            // SAFETY (all below): objects this layer made and releases once
            if !c.batch_pass.is_null() {
                unsafe { (f.wgpuComputePassEncoderRelease)(c.batch_pass) };
            }
            if !c.batch_enc.is_null() {
                unsafe { (f.wgpuCommandEncoderRelease)(c.batch_enc) };
            }
            c.batch_pass = null_mut();
            c.batch_enc = null_mut();
            for i in 0..c.batch_n {
                if !c.batch_bgs[i].is_null() {
                    unsafe { (f.wgpuBindGroupRelease)(c.batch_bgs[i]) };
                }
                c.batch_bgs[i] = null_mut();
            }
            c.batch_n = 0;
        }
        release_pool(c);
        if !c.tile_uniform.is_null() {
            unsafe { (f.wgpuBufferRelease)(c.tile_uniform) };
        }
        if !c.params_uniform.is_null() {
            unsafe { (f.wgpuBufferRelease)(c.params_uniform) };
        }
        if !c.queue.is_null() {
            unsafe { (f.wgpuQueueRelease)(c.queue) };
        }
        if !c.device.is_null() {
            unsafe { (f.wgpuDeviceRelease)(c.device) };
        }
    }
    c.kernels.clear();
    c.tile_uniform = null_mut();
    c.params_uniform = null_mut();
    c.queue = null_mut();
    c.device = null_mut();
    c.selected_adapter = -1;
    release_lease(c);
}

/// Shutdown: the device goes; the instance, the adapters and the loaded library stay (re-Init is cheap).
pub fn stz_gpu_shutdown() {
    close_device();
}

/// Is the device still there? One non-blocking poll, one pass over the events, and a 4-byte canary buffer: a lost
/// device then reports itself, where the next submit would abort the process (gpu.zig, 2026-11-06).
fn device_alive(c: &mut Core) -> bool {
    if !AVAILABLE.load(Ordering::SeqCst) {
        return false;
    }
    let Some(f) = c.fns else { return false };
    // SAFETY (both): the device and the instance are live
    let _ = unsafe { (f.wgpuDevicePoll)(c.device, 0, null()) };
    unsafe { (f.wgpuInstanceProcessEvents)(c.instance) };
    if !AVAILABLE.load(Ordering::SeqCst) {
        return false;
    }
    let mut d = WGPUBufferDescriptor::default();
    d.size = 4;
    d.usage = WGPUBufferUsage_CopyDst;
    // SAFETY: the device is live; d lives for the call; the canary is released at once
    let b = unsafe { (f.wgpuDeviceCreateBuffer)(c.device, &d) };
    if !b.is_null() {
        // SAFETY: as above
        unsafe { (f.wgpuBufferRelease)(b) };
    }
    AVAILABLE.load(Ordering::SeqCst)
}

/// GT3: destroy the device under the engine's feet, as a TDR does; nothing else is cleaned up. For tests only.
pub fn stz_gpu_simulate_device_loss() -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !AVAILABLE.load(Ordering::SeqCst) {
        return 0;
    }
    let Some(f) = c.fns else { return 0 };
    // SAFETY: the device is live; destroying it is this test's purpose
    unsafe { (f.wgpuDeviceDestroy)(c.device) };
    for _ in 0..50 {
        if !device_alive(c) {
            return 1;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    0
}

pub fn stz_gpu_is_available() -> i32 {
    i32::from(AVAILABLE.load(Ordering::SeqCst))
}

/// For the layers above: is a device open.
pub fn is_avail() -> bool {
    AVAILABLE.load(Ordering::SeqCst)
}

pub fn stz_gpu_adapter_count() -> i32 {
    with_core(|c| i32::try_from(c.adapters.len()).unwrap_or(i32::MAX))
}

/// The adapter's device name, whole; "" for an index outside the list.
pub fn stz_gpu_adapter_name(idx: i32) -> Vec<u8> {
    with_core(|c| {
        let Some(f) = c.fns else { return Vec::new() };
        match usize::try_from(idx).ok().and_then(|i| c.adapters.get(i).copied()) {
            Some(a) => adapter_info(&f, a).1,
            None => Vec::new(),
        }
    })
}

pub fn stz_gpu_selected_adapter() -> i32 {
    with_core(|c| c.selected_adapter)
}

/// Switch adapters. Device-scoped ids go STALE; they do not migrate.
pub fn stz_gpu_select_adapter(idx: i32) -> i32 {
    let Ok(i) = usize::try_from(idx) else { return 0 };
    let (in_range, same) = with_core(|c| (i < c.adapters.len(), c.selected_adapter == idx));
    if !in_range {
        return 0;
    }
    if same && AVAILABLE.load(Ordering::SeqCst) {
        return 1;
    }
    close_device();
    with_core(|c| open_device_on(c, i))
}

pub fn stz_gpu_set_vram_budget(bytes: f64) -> Result<(), String> {
    if bytes > 0.0 {
        let b = cut_usize(bytes, "the VRAM budget")?;
        with_core(|c| c.vram_budget = b);
    }
    Ok(())
}

pub fn stz_gpu_vram_budget() -> f64 {
    with_core(|c| f64_of_usize(c.vram_budget))
}

pub fn stz_gpu_vram_in_use() -> f64 {
    with_core(|c| f64_of_usize(c.vram_in_use))
}

pub fn stz_gpu_set_tile_limit(wg: f64) -> Result<(), String> {
    if wg >= 1.0 {
        let t = cut_u32(wg, "the tile limit")?;
        with_core(|c| c.tile_limit = t);
    }
    Ok(())
}

pub fn stz_gpu_tile_limit() -> f64 {
    with_core(|c| f64::from(c.tile_limit))
}

pub fn stz_gpu_counter(which: i32) -> f64 {
    match usize::try_from(which) {
        Ok(i) if i < N_COUNTERS => counter_value(i),
        _ => -1.0,
    }
}

/// Every counter back to 0 but the two structural gauges (live buffers, live textures), which describe state.
pub fn stz_gpu_counters_reset() {
    let mut c = counters();
    let live = c[CTR_BUFFER_LIVE];
    let tex_live = c[CTR_TEXTURE_LIVE];
    *c = [0.0; N_COUNTERS];
    c[CTR_BUFFER_LIVE] = live;
    c[CTR_TEXTURE_LIVE] = tex_live;
}

/// GK5: 0 shader-f16 offered, 1 shader-f16 granted, 2 subgroups offered, 3 timestamps granted.
pub fn stz_gpu_feature(which: i32) -> i32 {
    let avail = AVAILABLE.load(Ordering::SeqCst);
    with_core(|c| match which {
        0 => i32::from(c.f16_offered),
        1 => i32::from(avail && c.f16),
        2 => i32::from(c.subgroups_offered),
        3 => i32::from(avail && c.timestamps),
        _ => 0,
    })
}

/// The device on this adapter was granted shader-f16.
pub fn has_f16() -> bool {
    AVAILABLE.load(Ordering::SeqCst) && with_core(|c| c.f16)
}

pub fn has_timestamps() -> bool {
    AVAILABLE.load(Ordering::SeqCst) && with_core(|c| c.timestamps)
}

/// The checker arms timestamp writes around ONE immediate dispatch (None = a plain pass).
pub fn set_pass_ts(ts: Option<WGPUPassTimestampWrites>) {
    with_core(|c| c.pass_ts = ts);
}

pub fn device_handle() -> WGPUDevice {
    with_core(|c| c.device)
}

pub fn queue_handle() -> WGPUQueue {
    with_core(|c| c.queue)
}

/// The adapter the device was made from.
pub fn adapter_handle() -> WGPUAdapter {
    with_core(|c| usize::try_from(c.selected_adapter).ok().and_then(|i| c.adapters.get(i).copied()).unwrap_or(null_mut()))
}

pub fn instance_handle() -> WGPUInstance {
    with_core(|c| c.instance)
}

// ---- the id tables --------------------------------------------------------------------------------------------------

fn make_id(slot: usize, generation: u32) -> i64 {
    // slot + 1 is at most a table's length, far below 2^32
    (i64::from(generation) << 32) | i64::try_from(slot + 1).unwrap_or(0)
}

fn slot_and_gen(id: i64, len: usize) -> Option<(usize, u32)> {
    let idx = id & 0xffff_ffff;
    let n = i64::try_from(len).unwrap_or(i64::MAX);
    if idx <= 0 || idx > n {
        return None;
    }
    let slot = usize::try_from(idx - 1).ok()?;
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    Some((slot, generation))
}

fn slot_of(c: &Core, id: i64) -> Option<usize> {
    let (slot, generation) = slot_and_gen(id, c.buffers.len())?;
    let s = &c.buffers[slot];
    if s.live && s.generation == generation { Some(slot) } else { None }
}

fn tex_slot_of(c: &Core, id: i64) -> Option<usize> {
    let (slot, generation) = slot_and_gen(id, c.textures.len())?;
    let s = &c.textures[slot];
    if s.live && s.generation == generation { Some(slot) } else { None }
}

fn destroy_slot(c: &mut Core, slot: usize) {
    let s = c.buffers[slot];
    if let (Some(f), false) = (c.fns, s.buf.is_null()) {
        // SAFETY: a buffer this layer made, released once
        unsafe { (f.wgpuBufferRelease)(s.buf) };
    }
    let s = &mut c.buffers[slot];
    s.buf = null_mut();
    s.live = false;
    s.generation = s.generation.wrapping_add(1);
    c.vram_in_use -= s.size;
    s.size = 0;
    bump_counter(CTR_BUFFER_LIVE, -1.0);
}

fn destroy_texture_slot(c: &mut Core, slot: usize) {
    let s = c.textures[slot];
    if let Some(f) = c.fns {
        // SAFETY (all four): objects this layer made (or adopted), released once
        if !s.view.is_null() {
            unsafe { (f.wgpuTextureViewRelease)(s.view) };
        }
        if !s.tex.is_null() {
            unsafe { (f.wgpuTextureRelease)(s.tex) };
        }
        if !s.ms_view.is_null() {
            unsafe { (f.wgpuTextureViewRelease)(s.ms_view) };
        }
        if !s.ms_tex.is_null() {
            unsafe { (f.wgpuTextureRelease)(s.ms_tex) };
        }
    }
    let s = &mut c.textures[slot];
    s.ms_view = null_mut();
    s.ms_tex = null_mut();
    s.view = null_mut();
    s.tex = null_mut();
    s.live = false;
    s.pinned = false;
    s.generation = s.generation.wrapping_add(1);
    c.vram_in_use -= s.bytes;
    s.bytes = 0;
    bump_counter(CTR_TEXTURE_LIVE, -1.0);
}

/// FIFO across live buffers AND textures: evict the oldest until `need` fits the budget; false when even an empty
/// cache cannot hold it.
fn evict_until_fits(c: &mut Core, need: usize) -> bool {
    if need > c.vram_budget {
        return false;
    }
    while c.vram_in_use + need > c.vram_budget {
        let mut oldest_buf: Option<usize> = None;
        let mut oldest_tex: Option<usize> = None;
        let mut oldest_birth = u64::MAX;
        for (i, s) in c.buffers.iter().enumerate() {
            if s.live && s.birth < oldest_birth {
                oldest_birth = s.birth;
                oldest_buf = Some(i);
            }
        }
        for (i, s) in c.textures.iter().enumerate() {
            if s.live && !s.pinned && s.birth < oldest_birth {
                oldest_birth = s.birth;
                oldest_tex = Some(i);
                oldest_buf = None;
            }
        }
        if let Some(t) = oldest_tex {
            destroy_texture_slot(c, t);
        } else if let Some(b) = oldest_buf {
            destroy_slot(c, b);
        } else {
            return false;
        }
        bump_counter(CTR_EVICT_COUNT, 1.0);
    }
    true
}

// ---- buffers --------------------------------------------------------------------------------------------------------

/// A storage buffer of `nbytes` (usable as vertex and index data too); its id, or 0 (no device, under 4 bytes, past
/// the budget, refused by the device).
pub fn stz_gpu_buffer_new(nbytes: f64) -> Result<i64, String> {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return Ok(0);
    }
    if nbytes < 4.0 {
        return Ok(0);
    }
    let size = cut_usize(nbytes, "the size")?;
    if !evict_until_fits(c, size) {
        count_fallback();
        return Ok(0);
    }
    let Some(f) = c.fns else { return Ok(0) };
    let mut desc = WGPUBufferDescriptor::default();
    desc.label = sv(b"stz_buf");
    desc.usage = WGPUBufferUsage_Storage
        | WGPUBufferUsage_CopyDst
        | WGPUBufferUsage_CopySrc
        | WGPUBufferUsage_Vertex
        | WGPUBufferUsage_Index;
    desc.size = u64::try_from(size).unwrap_or(u64::MAX);
    // SAFETY: the device is live; desc lives for the call
    let buf = unsafe { (f.wgpuDeviceCreateBuffer)(c.device, &desc) };
    if buf.is_null() {
        count_fallback();
        return Ok(0);
    }
    let slot = match c.buffers.iter().position(|s| !s.live) {
        Some(i) => i,
        None => {
            c.buffers.push(BufferSlot { buf: null_mut(), size: 0, generation: 1, live: false, birth: 0 });
            c.buffers.len() - 1
        }
    };
    c.birth_counter += 1;
    let birth = c.birth_counter;
    let s = &mut c.buffers[slot];
    s.buf = buf;
    s.size = size;
    s.live = true;
    s.birth = birth;
    let generation = s.generation;
    c.vram_in_use += size;
    bump_counter(CTR_BUFFER_LIVE, 1.0);
    Ok(make_id(slot, generation))
}

pub fn stz_gpu_buffer_free(id: i64) -> i32 {
    with_core(|c| match slot_of(c, id) {
        Some(slot) => {
            destroy_slot(c, slot);
            OK
        }
        None => STALE,
    })
}

/// The buffer's size in bytes; -1 for an id that is not live.
pub fn stz_gpu_buffer_size(id: i64) -> f64 {
    with_core(|c| match slot_of(c, id) {
        Some(slot) => f64_of_usize(c.buffers[slot].size),
        None => -1.0,
    })
}

/// Upload raw bytes, staged by wgpu and flushed by the next submit.
pub fn stz_gpu_buffer_write(id: i64, data: &[u8]) -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return FALLBACK;
    }
    let Some(slot) = slot_of(c, id) else { return STALE };
    let n = data.len();
    if n > c.buffers[slot].size {
        return BAD_ARG;
    }
    let Some(f) = c.fns else { return FALLBACK };
    // SAFETY: the queue and the buffer are live; data holds n bytes for the call (wgpu copies them)
    unsafe { (f.wgpuQueueWriteBuffer)(c.queue, c.buffers[slot].buf, 0, data.as_ptr().cast(), n) };
    c.writes_pending = true;
    bump_counter(CTR_TRANSFER_BYTES, f64_of_usize(n));
    OK
}

/// Upload `n` bytes that `make` builds, once the device, the id and the size are checked (the Zig's
/// buffer_write order): a fill of a count the caller names allocates only what the buffer can hold.
pub fn stz_gpu_buffer_write_with(id: i64, n: usize, make: impl FnOnce() -> Vec<u8>) -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return FALLBACK;
    }
    let Some(slot) = slot_of(c, id) else { return STALE };
    if n > c.buffers[slot].size {
        return BAD_ARG;
    }
    let data = make();
    let Some(f) = c.fns else { return FALLBACK };
    let n = n.min(data.len());
    // SAFETY: the queue and the buffer are live; data holds n bytes for the call (wgpu copies them)
    unsafe { (f.wgpuQueueWriteBuffer)(c.queue, c.buffers[slot].buf, 0, data.as_ptr().cast(), n) };
    c.writes_pending = true;
    bump_counter(CTR_TRANSFER_BYTES, f64_of_usize(n));
    OK
}

/// Read back `n` bytes: a copy to a transient staging buffer, a submit, a map, a copy out. The status, and the bytes
/// when it is OK (the room for them is made only once the device, the id and the size are checked).
pub fn stz_gpu_buffer_read(id: i64, n: usize) -> (i32, Vec<u8>) {
    let mut out = Vec::new();
    let st = buffer_read_into(id, n, &mut out);
    (st, out)
}

fn buffer_read_into(id: i64, n: usize, out: &mut Vec<u8>) -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return FALLBACK;
    }
    let Some(slot) = slot_of(c, id) else { return STALE };
    if n > c.buffers[slot].size {
        return BAD_ARG;
    }
    let Some(f) = c.fns else { return FALLBACK };
    out.resize(n, 0);
    let n64 = u64::try_from(n).unwrap_or(u64::MAX);
    let mut sdesc = WGPUBufferDescriptor::default();
    sdesc.label = sv(b"stz_staging");
    sdesc.usage = WGPUBufferUsage_MapRead | WGPUBufferUsage_CopyDst;
    sdesc.size = n64;
    // SAFETY: the device is live; sdesc lives for the call
    let staging = unsafe { (f.wgpuDeviceCreateBuffer)(c.device, &sdesc) };
    if staging.is_null() {
        return GPU_ERROR;
    }
    let r = read_through(c, &f, slot, staging, out, n64);
    // SAFETY: the staging buffer this function made, released once
    unsafe { (f.wgpuBufferRelease)(staging) };
    r
}

fn read_through(c: &mut Core, f: &Fns, slot: usize, staging: WGPUBuffer, out: &mut [u8], n64: u64) -> i32 {
    let n = out.len();
    // SAFETY (the block): the device, queue and both buffers are live; each object made here is released once
    unsafe {
        let enc = (f.wgpuDeviceCreateCommandEncoder)(c.device, null());
        (f.wgpuCommandEncoderCopyBufferToBuffer)(enc, c.buffers[slot].buf, 0, staging, 0, n64);
        let cmd = (f.wgpuCommandEncoderFinish)(enc, null());
        (f.wgpuCommandEncoderRelease)(enc);
        (f.wgpuQueueSubmit)(c.queue, 1, &cmd);
        (f.wgpuCommandBufferRelease)(cmd);
    }
    bump_counter(CTR_SUBMIT_COUNT, 1.0);
    c.writes_pending = false;
    MAP_DONE.store(false, Ordering::SeqCst);
    MAP_OK.store(false, Ordering::SeqCst);
    // SAFETY: staging is live; the map completes in the wait below, which calls on_map
    let _ = unsafe { (f.wgpuBufferMapAsync)(staging, WGPUMapMode_Read, 0, n, map_callback()) };
    while !MAP_DONE.load(Ordering::SeqCst) {
        // SAFETY: the device and instance are live
        let _ = unsafe { (f.wgpuDevicePoll)(c.device, 1, null()) };
        unsafe { (f.wgpuInstanceProcessEvents)(c.instance) };
    }
    if !MAP_OK.load(Ordering::SeqCst) {
        return GPU_ERROR;
    }
    // SAFETY: the buffer is mapped for reading over [0, n)
    let p = unsafe { (f.wgpuBufferGetConstMappedRange)(staging, 0, n) };
    if p.is_null() {
        return GPU_ERROR;
    }
    // SAFETY: p points at the n mapped bytes, valid until the unmap below
    out.copy_from_slice(unsafe { std::slice::from_raw_parts(p.cast::<u8>(), n) });
    // SAFETY: staging is mapped
    unsafe { (f.wgpuBufferUnmap)(staging) };
    bump_counter(CTR_TRANSFER_BYTES, f64_of_usize(n));
    OK
}

/// For the layers above that map their own buffers: the map flags and the callback this layer's map waits use.
pub fn set_map_flags(done: bool, ok: bool) {
    MAP_DONE.store(done, Ordering::SeqCst);
    MAP_OK.store(ok, Ordering::SeqCst);
}

pub fn map_done() -> bool {
    MAP_DONE.load(Ordering::SeqCst)
}

pub fn map_ok() -> bool {
    MAP_OK.load(Ordering::SeqCst)
}

pub fn map_callback() -> WGPUBufferMapCallbackInfo {
    WGPUBufferMapCallbackInfo {
        nextInChain: null_mut(),
        mode: WGPUCallbackMode_AllowProcessEvents,
        callback: Some(on_map),
        userdata1: null_mut(),
        userdata2: null_mut(),
    }
}

pub fn raw_buffer(id: i64) -> WGPUBuffer {
    with_core(|c| slot_of(c, id).map_or(null_mut(), |s| c.buffers[s].buf))
}

pub fn raw_buffer_size(id: i64) -> usize {
    with_core(|c| slot_of(c, id).map_or(0, |s| c.buffers[s].size))
}

// ---- textures -------------------------------------------------------------------------------------------------------

/// kind: TEX_TARGET 0, TEX_NEAREST 1, TEX_LINEAR 2, TEX_DEPTH 3, TEX_SRGB 4. RGBA8 always (Depth32Float for depth).
pub fn stz_gpu_texture_new(wf: f64, hf: f64, kind: f64) -> Result<i64, String> {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return Ok(0);
    }
    let k = cut_i32(kind, "the texture kind")?;
    if wf < 1.0 || hf < 1.0 || !(0..=4).contains(&k) {
        return Ok(0);
    }
    let w = cut_u32(wf, "the width")?;
    let h = cut_u32(hf, "the height")?;
    if w > 16384 || h > 16384 {
        return Ok(0);
    }
    // w and h are at most 16384: their product times 4 fits any size
    let bytes = usize::try_from(u64::from(w) * u64::from(h) * 4).unwrap_or(usize::MAX);
    if !evict_until_fits(c, bytes) {
        count_fallback();
        return Ok(0);
    }
    let Some(f) = c.fns else { return Ok(0) };
    let mut desc = WGPUTextureDescriptor::default();
    desc.label = sv(b"stz_tex");
    desc.usage = match k {
        TEX_TARGET => WGPUTextureUsage_RenderAttachment | WGPUTextureUsage_CopySrc | WGPUTextureUsage_TextureBinding,
        TEX_DEPTH => WGPUTextureUsage_RenderAttachment,
        _ => WGPUTextureUsage_TextureBinding | WGPUTextureUsage_CopyDst,
    };
    desc.dimension = WGPUTextureDimension_2D;
    desc.size = WGPUExtent3D { width: w, height: h, depthOrArrayLayers: 1 };
    desc.format = match k {
        TEX_DEPTH => WGPUTextureFormat_Depth32Float,
        TEX_SRGB => WGPUTextureFormat_RGBA8UnormSrgb,
        _ => WGPUTextureFormat_RGBA8Unorm,
    };
    desc.mipLevelCount = 1;
    desc.sampleCount = if k == TEX_DEPTH { MSAA_SAMPLES } else { 1 };
    // SAFETY: the device is live; desc lives for the call
    let tex = unsafe { (f.wgpuDeviceCreateTexture)(c.device, &desc) };
    if tex.is_null() {
        count_fallback();
        return Ok(0);
    }
    // SAFETY: tex is live; a null descriptor asks for the default view
    let view = unsafe { (f.wgpuTextureCreateView)(tex, null()) };
    if view.is_null() {
        // SAFETY: tex is this function's, released once
        unsafe { (f.wgpuTextureRelease)(tex) };
        return Ok(0);
    }
    let slot = match c.textures.iter().position(|s| !s.live) {
        Some(i) => i,
        None => {
            c.textures.push(TextureSlot::empty());
            c.textures.len() - 1
        }
    };
    c.birth_counter += 1;
    let birth = c.birth_counter;
    let s = &mut c.textures[slot];
    s.tex = tex;
    s.view = view;
    s.w = w;
    s.h = h;
    s.kind = k;
    s.bytes = bytes;
    s.live = true;
    s.birth = birth;
    let generation = s.generation;
    c.vram_in_use += bytes;
    bump_counter(CTR_TEXTURE_LIVE, 1.0);
    Ok(make_id(slot, generation))
}

/// GR5: adopt a texture the SURFACE owns as a render target for one frame: 0 budget, pinned against eviction.
pub fn adopt_target(tex: WGPUTexture, view: WGPUTextureView, w: u32, h: u32) -> i64 {
    with_core(|c| {
        let slot = match c.textures.iter().position(|s| !s.live) {
            Some(i) => i,
            None => {
                c.textures.push(TextureSlot::empty());
                c.textures.len() - 1
            }
        };
        c.birth_counter += 1;
        let birth = c.birth_counter;
        let s = &mut c.textures[slot];
        s.tex = tex;
        s.view = view;
        s.w = w;
        s.h = h;
        s.kind = TEX_TARGET;
        s.bytes = 0;
        s.live = true;
        s.pinned = true;
        s.birth = birth;
        let generation = s.generation;
        bump_counter(CTR_TEXTURE_LIVE, 1.0);
        make_id(slot, generation)
    })
}

pub fn release_adopted(id: i64) {
    with_core(|c| {
        if let Some(slot) = tex_slot_of(c, id) {
            c.textures[slot].pinned = false;
            destroy_texture_slot(c, slot);
        }
    });
}

pub fn stz_gpu_texture_free(id: i64) -> i32 {
    with_core(|c| match tex_slot_of(c, id) {
        Some(slot) => {
            destroy_texture_slot(c, slot);
            OK
        }
        None => STALE,
    })
}

pub fn stz_gpu_texture_width(id: i64) -> f64 {
    with_core(|c| tex_slot_of(c, id).map_or(-1.0, |s| f64::from(c.textures[s].w)))
}

pub fn stz_gpu_texture_height(id: i64) -> f64 {
    with_core(|c| tex_slot_of(c, id).map_or(-1.0, |s| f64::from(c.textures[s].h)))
}

/// A full-texture RGBA8 upload (sampled kinds only); the bytes must be exactly w * h * 4.
pub fn stz_gpu_texture_write(id: i64, data: &[u8]) -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return FALLBACK;
    }
    let Some(slot) = tex_slot_of(c, id) else { return STALE };
    let s = c.textures[slot];
    if s.kind == TEX_TARGET || s.kind == TEX_DEPTH {
        return BAD_ARG;
    }
    let n = data.len();
    if n != s.bytes {
        return BAD_ARG;
    }
    let Some(f) = c.fns else { return FALLBACK };
    let mut dst = WGPUTexelCopyTextureInfo::default();
    dst.texture = s.tex;
    let mut layout = WGPUTexelCopyBufferLayout::default();
    layout.bytesPerRow = s.w * 4;
    layout.rowsPerImage = s.h;
    let ext = WGPUExtent3D { width: s.w, height: s.h, depthOrArrayLayers: 1 };
    // SAFETY: the queue and the texture are live; data holds n bytes, copied by wgpu
    unsafe { (f.wgpuQueueWriteTexture)(c.queue, &dst, data.as_ptr().cast(), n, &layout, &ext) };
    bump_counter(CTR_TRANSFER_BYTES, f64_of_usize(n));
    OK
}

/// The multisampled view a pass draws into for this target, made on demand; null when it cannot be made.
pub fn msaa_view_for(id: i64) -> WGPUTextureView {
    with_core(|c| {
        let Some(slot) = tex_slot_of(c, id) else { return null_mut() };
        let s = c.textures[slot];
        if !s.ms_view.is_null() {
            return s.ms_view;
        }
        let Some(f) = c.fns else { return null_mut() };
        if c.device.is_null() {
            return null_mut();
        }
        let mut desc = WGPUTextureDescriptor::default();
        desc.usage = WGPUTextureUsage_RenderAttachment;
        desc.dimension = WGPUTextureDimension_2D;
        desc.size = WGPUExtent3D { width: s.w, height: s.h, depthOrArrayLayers: 1 };
        desc.format = if s.kind == TEX_SRGB { WGPUTextureFormat_RGBA8UnormSrgb } else { WGPUTextureFormat_RGBA8Unorm };
        desc.mipLevelCount = 1;
        desc.sampleCount = MSAA_SAMPLES;
        // SAFETY: the device is live; desc lives for the call
        let tx = unsafe { (f.wgpuDeviceCreateTexture)(c.device, &desc) };
        if tx.is_null() {
            return null_mut();
        }
        // SAFETY: tx is live
        let vw = unsafe { (f.wgpuTextureCreateView)(tx, null()) };
        if vw.is_null() {
            // SAFETY: tx is this function's, released once
            unsafe { (f.wgpuTextureRelease)(tx) };
            return null_mut();
        }
        c.textures[slot].ms_tex = tx;
        c.textures[slot].ms_view = vw;
        vw
    })
}

/// A swapchain frame's multisample companion goes with its slot.
pub fn drop_msaa_for(id: i64) {
    with_core(|c| {
        let Some(slot) = tex_slot_of(c, id) else { return };
        let s = c.textures[slot];
        if let Some(f) = c.fns {
            // SAFETY (both): objects this layer made, released once
            if !s.ms_view.is_null() {
                unsafe { (f.wgpuTextureViewRelease)(s.ms_view) };
            }
            if !s.ms_tex.is_null() {
                unsafe { (f.wgpuTextureRelease)(s.ms_tex) };
            }
        }
        c.textures[slot].ms_view = null_mut();
        c.textures[slot].ms_tex = null_mut();
    });
}

#[derive(Clone, Copy)]
pub struct RawTexture {
    pub view: WGPUTextureView,
    pub tex: WGPUTexture,
    pub w: u32,
    pub h: u32,
    pub kind: i32,
}

pub fn raw_texture(id: i64) -> Option<RawTexture> {
    with_core(|c| {
        let s = c.textures[tex_slot_of(c, id)?];
        Some(RawTexture { view: s.view, tex: s.tex, w: s.w, h: s.h, kind: s.kind })
    })
}

// ---- kernels --------------------------------------------------------------------------------------------------------

/// Compile WGSL to a compute pipeline, or answer the cached one for identical text. The kernel follows the layer's
/// binding contract: @binding(0) the tile uniform, @binding(1..) the caller's buffers (or the params uniform at 1 and
/// the buffers from 2, for dispatch_params). Its id counts from 1; 0 when it does not compile.
pub fn stz_gpu_kernel_compile(text: &[u8]) -> i64 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return 0;
    }
    for (i, k) in c.kernels.iter().enumerate() {
        if k.text == text && !k.pipeline.is_null() {
            bump_counter(CTR_COMPILE_HITS, 1.0);
            return i64::try_from(i + 1).unwrap_or(0);
        }
    }
    let Some(f) = c.fns else { return 0 };
    let errs_before = counter_value(CTR_GPU_ERRORS);
    // a fresh compile owns both slots: its first error is the parser's line
    clear_errors();
    let mut src = WGPUShaderSourceWGSL::default();
    src.chain.sType = WGPUSType_ShaderSourceWGSL;
    src.code = sv(text);
    let mut mdesc = WGPUShaderModuleDescriptor::default();
    mdesc.nextInChain = &mut src.chain;
    mdesc.label = sv(b"stz_kernel");
    // SAFETY: the device is live; mdesc and the source it chains live for the call
    let module = unsafe { (f.wgpuDeviceCreateShaderModule)(c.device, &mdesc) };
    if module.is_null() {
        return 0;
    }
    let id = compile_pipeline(c, &f, module, text, errs_before);
    // SAFETY: the module this function made, released once (the pipeline keeps what it needs)
    unsafe { (f.wgpuShaderModuleRelease)(module) };
    id
}

fn compile_pipeline(c: &mut Core, f: &Fns, module: WGPUShaderModule, text: &[u8], errs_before: f64) -> i64 {
    let mut pdesc = WGPUComputePipelineDescriptor::default();
    pdesc.label = sv(b"stz_kernel");
    pdesc.compute.module = module;
    pdesc.compute.entryPoint = sv(b"main");
    // SAFETY: the device and module are live; pdesc lives for the call
    let pipeline = unsafe { (f.wgpuDeviceCreateComputePipeline)(c.device, &pdesc) };
    if pipeline.is_null() {
        return 0;
    }
    // a malformed WGSL surfaces as an uncaptured error while the call still answers an (invalid) object
    // SAFETY (both): the instance and device are live
    unsafe { (f.wgpuInstanceProcessEvents)(c.instance) };
    let _ = unsafe { (f.wgpuDevicePoll)(c.device, 0, null()) };
    if counter_value(CTR_GPU_ERRORS) > errs_before {
        // SAFETY: the pipeline this function made, released once
        unsafe { (f.wgpuComputePipelineRelease)(pipeline) };
        return 0;
    }
    // SAFETY: the pipeline is live
    let layout = unsafe { (f.wgpuComputePipelineGetBindGroupLayout)(pipeline, 0) };
    c.kernels.push(KernelSlot { pipeline, layout, text: text.to_vec() });
    bump_counter(CTR_COMPILE_COUNT, 1.0);
    i64::try_from(c.kernels.len()).unwrap_or(0)
}

// ---- dispatch, batches, frames --------------------------------------------------------------------------------------

/// Dispatch `kernel` over the buffers (bound at 1.. in order) with (wx, wy) workgroups, split into tiles of at most
/// the tile limit along x (TDR safety). Asynchronous: Sync or a read establishes completion.
pub fn stz_gpu_dispatch(kernel: i64, ids: &[i64], wx: f64, wy: f64) -> Result<i32, String> {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    dispatch_internal(c, kernel, None, ids, wx, wy)
}

/// The ops-family variant: a params blob of 1 to PARAMS_BYTES bytes in the shared params uniform at @binding(1),
/// the buffers from @binding(2).
pub fn stz_gpu_dispatch_params(kernel: i64, params: &[u8], ids: &[i64], wx: f64, wy: f64) -> Result<i32, String> {
    if params.is_empty() || params.len() > PARAMS_BYTES {
        return Ok(BAD_ARG);
    }
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    dispatch_internal(c, kernel, Some(params), ids, wx, wy)
}

fn dispatch_internal(c: &mut Core, kernel: i64, params: Option<&[u8]>, ids: &[i64], wx: f64, wy: f64) -> Result<i32, String> {
    if !device_alive(c) {
        count_fallback();
        return Ok(FALLBACK);
    }
    let Some(ki) = usize::try_from(kernel).ok().filter(|&k| k >= 1 && k <= c.kernels.len()) else {
        return Ok(BAD_ARG);
    };
    if ids.is_empty() || ids.len() > MAX_BIND_BUFFERS {
        return Ok(BAD_ARG);
    }
    if wx < 1.0 || wy < 1.0 {
        return Ok(BAD_ARG);
    }
    let timer = Instant::now();
    let need_x = cut_u64(wx, "the workgroups along x")?;
    let need_y = cut_u32(wy, "the workgroups along y")?;
    // a tile names its x offset as a u32: the Zig's @intCast of the offset stops the host once a dispatch passes 2^32
    // workgroups along x (after 2^32 / tile limit submits); refused here before any of them
    if need_x > (1u64 << 32) {
        return Err(format!("{need_x} workgroups along x pass the 2^32 a tile's x offset can name"));
    }
    // GPU-TILEDBATCH-01: a dispatch that cannot ride the open batch submits the batch first, runs unbatched, and a new
    // batch opens after it
    let mut reopen = false;
    if c.batching && (need_x > u64::from(1.max(c.tile_limit / need_y.max(1))) || c.batch_n >= BATCH_MAX) {
        let st = batch_end_locked(c);
        if st != OK {
            return Ok(st);
        }
        reopen = true;
    }
    let r = dispatch_body(c, ki - 1, params, ids, need_x, need_y, timer);
    if reopen {
        let _ = batch_begin_locked(c);
    }
    Ok(r)
}

fn dispatch_body(c: &mut Core, k: usize, params: Option<&[u8]>, ids: &[i64], total_x: u64, y: u32, timer: Instant) -> i32 {
    let Some(f) = c.fns else { return FALLBACK };
    let (pipeline, layout) = (c.kernels[k].pipeline, c.kernels[k].layout);
    // in a batch, this dispatch takes its OWN uniform slots: queue writes are ordered against submits, not against
    // dispatches inside the pass
    let batched = c.batching && c.batch_n < BATCH_MAX;
    let mut tile_buf = c.tile_uniform;
    let mut params_buf = c.params_uniform;
    if batched {
        if !pool_slot(c, &f, c.batch_n) {
            return GPU_ERROR;
        }
        tile_buf = c.pool_tile[c.batch_n];
        params_buf = c.pool_params[c.batch_n];
    }
    let mut entries = [WGPUBindGroupEntry::default(); MAX_BIND_BUFFERS + 2];
    entries[0].binding = 0;
    entries[0].buffer = tile_buf;
    entries[0].size = 16;
    let mut base = 1;
    if let Some(p) = params {
        // SAFETY: the queue and the params buffer are live; p holds its bytes for the call (wgpu copies them)
        unsafe { (f.wgpuQueueWriteBuffer)(c.queue, params_buf, 0, p.as_ptr().cast(), p.len()) };
        entries[1].binding = 1;
        entries[1].buffer = params_buf;
        entries[1].size = 64;
        base = 2;
    }
    for (i, &id) in ids.iter().enumerate() {
        let Some(slot) = slot_of(c, id) else { return STALE };
        let e = &mut entries[i + base];
        e.binding = u32::try_from(i + base).unwrap_or(0);
        e.buffer = c.buffers[slot].buf;
        e.size = u64::try_from(c.buffers[slot].size).unwrap_or(u64::MAX);
    }
    let mut bgdesc = WGPUBindGroupDescriptor::default();
    bgdesc.layout = layout;
    bgdesc.entryCount = ids.len() + base;
    bgdesc.entries = entries.as_ptr();
    // GK6: a layout without a binding this group carries is a validation error raised right here: flush, refuse
    let errs_before = counter_value(CTR_GPU_ERRORS);
    clear_errors();
    // SAFETY: the device is live; bgdesc and its entries live for the call
    let bg = unsafe { (f.wgpuDeviceCreateBindGroup)(c.device, &bgdesc) };
    if bg.is_null() {
        return GPU_ERROR;
    }
    // SAFETY (both): the instance and device are live
    unsafe { (f.wgpuInstanceProcessEvents)(c.instance) };
    let _ = unsafe { (f.wgpuDevicePoll)(c.device, 0, null()) };
    if counter_value(CTR_GPU_ERRORS) > errs_before {
        // SAFETY: the group this function made, released once
        unsafe { (f.wgpuBindGroupRelease)(bg) };
        return GPU_ERROR;
    }
    let allowed_x = u64::from(1.max(c.tile_limit / y.max(1)));
    if batched && total_x <= allowed_x {
        let tile = [0u32; 4];
        // total_x is at most allowed_x, itself at most the u32 tile limit
        let gx = u32::try_from(total_x).unwrap_or(u32::MAX);
        // SAFETY (the block): the queue, buffer, open pass, pipeline and group are live; tile lives for the write
        unsafe {
            (f.wgpuQueueWriteBuffer)(c.queue, tile_buf, 0, tile.as_ptr().cast(), 16);
            (f.wgpuComputePassEncoderSetPipeline)(c.batch_pass, pipeline);
            (f.wgpuComputePassEncoderSetBindGroup)(c.batch_pass, 0, bg, 0, null());
            (f.wgpuComputePassEncoderDispatchWorkgroups)(c.batch_pass, gx, y, 1);
        }
        // released after the batch submits
        c.batch_bgs[c.batch_n] = bg;
        c.batch_n += 1;
        bump_counter(CTR_DISPATCH_COUNT, 1.0);
        bump_counter(CTR_DISPATCH_MS, timer.elapsed().as_secs_f64() * 1000.0);
        return OK;
    }
    let mut off: u64 = 0;
    while off < total_x {
        let chunk_u64 = allowed_x.min(total_x - off);
        let chunk = u32::try_from(chunk_u64).unwrap_or(u32::MAX);
        let tile = [u32::try_from(off).unwrap_or(u32::MAX), 0, 0, 0];
        // inside a FRAME the passes ride the frame's encoder and FrameEnd submits; outside, each tile submits
        // SAFETY (the block): every handle is live; each object made here is released once; pdesc, ts and tile live
        // for the calls that read them
        unsafe {
            (f.wgpuQueueWriteBuffer)(c.queue, c.tile_uniform, 0, tile.as_ptr().cast(), 16);
            let enc = if c.frame_open { c.frame_enc } else { (f.wgpuDeviceCreateCommandEncoder)(c.device, null()) };
            // GC0: a tiled dispatch writes its START in the first tile's pass and its END in the last one's
            let mut pdesc = WGPUComputePassDescriptor::default();
            let mut ts_chunk: WGPUPassTimestampWrites;
            if let Some(ts) = c.pass_ts {
                ts_chunk = ts;
                if off != 0 {
                    ts_chunk.beginningOfPassWriteIndex = WGPU_QUERY_SET_INDEX_UNDEFINED;
                }
                if off + chunk_u64 < total_x {
                    ts_chunk.endOfPassWriteIndex = WGPU_QUERY_SET_INDEX_UNDEFINED;
                }
                let first = off == 0;
                let last = off + chunk_u64 >= total_x;
                pdesc.timestampWrites = if first || last { &ts_chunk } else { null() };
            }
            let pd = if pdesc.timestampWrites.is_null() { null() } else { &pdesc as *const WGPUComputePassDescriptor };
            let pass = (f.wgpuCommandEncoderBeginComputePass)(enc, pd);
            (f.wgpuComputePassEncoderSetPipeline)(pass, pipeline);
            (f.wgpuComputePassEncoderSetBindGroup)(pass, 0, bg, 0, null());
            (f.wgpuComputePassEncoderDispatchWorkgroups)(pass, chunk, y, 1);
            (f.wgpuComputePassEncoderEnd)(pass);
            (f.wgpuComputePassEncoderRelease)(pass);
            if !c.frame_open {
                let cmd = (f.wgpuCommandEncoderFinish)(enc, null());
                (f.wgpuCommandEncoderRelease)(enc);
                (f.wgpuQueueSubmit)(c.queue, 1, &cmd);
                (f.wgpuCommandBufferRelease)(cmd);
            }
        }
        if !c.frame_open {
            bump_counter(CTR_SUBMIT_COUNT, 1.0);
            c.writes_pending = false;
        }
        off += chunk_u64;
    }
    // SAFETY: the group this function made, released once (the submitted work keeps what it needs)
    unsafe { (f.wgpuBindGroupRelease)(bg) };
    bump_counter(CTR_DISPATCH_COUNT, 1.0);
    bump_counter(CTR_DISPATCH_MS, timer.elapsed().as_secs_f64() * 1000.0);
    OK
}

fn pool_slot(c: &mut Core, f: &Fns, i: usize) -> bool {
    if !c.pool_tile[i].is_null() {
        return true;
    }
    c.pool_tile[i] = uniform(f, c.device, b"", 16);
    c.pool_params[i] = uniform(f, c.device, b"", 64);
    !c.pool_tile[i].is_null() && !c.pool_params[i].is_null()
}

fn release_pool(c: &mut Core) {
    let Some(f) = c.fns else { return };
    for i in 0..BATCH_MAX {
        // SAFETY (both): buffers this layer made, released once
        if !c.pool_tile[i].is_null() {
            unsafe { (f.wgpuBufferRelease)(c.pool_tile[i]) };
        }
        if !c.pool_params[i].is_null() {
            unsafe { (f.wgpuBufferRelease)(c.pool_params[i]) };
        }
        c.pool_tile[i] = null_mut();
        c.pool_params[i] = null_mut();
    }
}

/// Open a batch: dispatches accumulate into one pass until BatchEnd, which submits once.
pub fn stz_gpu_batch_begin() -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    batch_begin_locked(c)
}

fn batch_begin_locked(c: &mut Core) -> i32 {
    if !device_alive(c) {
        count_fallback();
        return FALLBACK;
    }
    if c.batching {
        return OK;
    }
    let Some(f) = c.fns else { return FALLBACK };
    // SAFETY: the device is live
    c.batch_enc = unsafe { (f.wgpuDeviceCreateCommandEncoder)(c.device, null()) };
    if c.batch_enc.is_null() {
        return GPU_ERROR;
    }
    // SAFETY: the encoder is live
    c.batch_pass = unsafe { (f.wgpuCommandEncoderBeginComputePass)(c.batch_enc, null()) };
    if c.batch_pass.is_null() {
        return GPU_ERROR;
    }
    c.batch_n = 0;
    c.batching = true;
    OK
}

pub fn stz_gpu_batch_end() -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    batch_end_locked(c)
}

/// Close the batch: end the pass, submit ONCE, release the groups.
fn batch_end_locked(c: &mut Core) -> i32 {
    if !c.batching {
        return BAD_ARG;
    }
    c.batching = false;
    let Some(f) = c.fns else { return FALLBACK };
    // SAFETY (the block): the open pass, encoder and queue are live; each is released once
    unsafe {
        (f.wgpuComputePassEncoderEnd)(c.batch_pass);
        (f.wgpuComputePassEncoderRelease)(c.batch_pass);
        let cmd = (f.wgpuCommandEncoderFinish)(c.batch_enc, null());
        (f.wgpuCommandEncoderRelease)(c.batch_enc);
        (f.wgpuQueueSubmit)(c.queue, 1, &cmd);
        (f.wgpuCommandBufferRelease)(cmd);
    }
    c.batch_pass = null_mut();
    c.batch_enc = null_mut();
    bump_counter(CTR_SUBMIT_COUNT, 1.0);
    c.writes_pending = false;
    for i in 0..c.batch_n {
        if !c.batch_bgs[i].is_null() {
            // SAFETY: a group of the submitted pass, released once
            unsafe { (f.wgpuBindGroupRelease)(c.batch_bgs[i]) };
        }
        c.batch_bgs[i] = null_mut();
    }
    c.batch_n = 0;
    OK
}

pub fn stz_gpu_batch_active() -> i32 {
    with_core(|c| i32::from(c.batching))
}

/// Open a frame: every dispatch and render pass until FrameEnd encodes into ONE encoder and costs ONE submit.
pub fn stz_gpu_frame_begin() -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return FALLBACK;
    }
    if c.frame_open {
        return OK;
    }
    let Some(f) = c.fns else { return FALLBACK };
    // SAFETY: the device is live
    c.frame_enc = unsafe { (f.wgpuDeviceCreateCommandEncoder)(c.device, null()) };
    if c.frame_enc.is_null() {
        return GPU_ERROR;
    }
    c.frame_open = true;
    OK
}

/// Finish the frame: ONE submit; then the layers' frame-end hooks, with the main state unlocked.
pub fn stz_gpu_frame_end() -> i32 {
    {
        let mut g = lock();
        let c = g.get_or_insert_with(Core::new);
        if !c.frame_open {
            return BAD_ARG;
        }
        c.frame_open = false;
        let Some(f) = c.fns else { return FALLBACK };
        // SAFETY (the block): the frame's encoder and the queue are live; each is released once
        unsafe {
            let cmd = (f.wgpuCommandEncoderFinish)(c.frame_enc, null());
            (f.wgpuCommandEncoderRelease)(c.frame_enc);
            (f.wgpuQueueSubmit)(c.queue, 1, &cmd);
            (f.wgpuCommandBufferRelease)(cmd);
        }
        c.frame_enc = null_mut();
        bump_counter(CTR_SUBMIT_COUNT, 1.0);
        c.writes_pending = false;
    }
    let list: Vec<fn()> = hooks().frame_end.iter().flatten().copied().collect();
    for h in list {
        h();
    }
    OK
}

pub fn stz_gpu_frame_active() -> i32 {
    with_core(|c| i32::from(c.frame_open))
}

pub fn frame_open() -> bool {
    with_core(|c| c.frame_open)
}

pub fn frame_encoder() -> WGPUCommandEncoder {
    with_core(|c| c.frame_enc)
}

/// Block until all submitted work completes; a staged upload is sent first.
pub fn stz_gpu_sync() -> i32 {
    let mut g = lock();
    let c = g.get_or_insert_with(Core::new);
    if !device_alive(c) {
        count_fallback();
        return FALLBACK;
    }
    let Some(f) = c.fns else { return FALLBACK };
    if c.writes_pending {
        // SAFETY: the queue is live; an empty submit flushes the staged writes
        unsafe { (f.wgpuQueueSubmit)(c.queue, 0, null()) };
        bump_counter(CTR_SUBMIT_COUNT, 1.0);
        c.writes_pending = false;
    }
    // SAFETY: the device is live
    while unsafe { (f.wgpuDevicePoll)(c.device, 1, null()) } == 0 {}
    OK
}

// ---- calibration ----------------------------------------------------------------------------------------------------

fn set_flat(c: &mut Core, name: &[u8], threshold: f64, explicit: bool) {
    if let Some(e) = c.calib.iter_mut().find(|e| e.name == name) {
        e.threshold = threshold;
        e.explicit = explicit;
        return;
    }
    c.calib.push(CalibEntry { name: name.to_vec(), threshold, explicit });
}

/// Set an op's crossover EXPLICITLY (this process outranks any file).
pub fn stz_gpu_calib_set(name: &[u8], threshold: f64) {
    with_core(|c| set_flat(c, name, threshold, true));
}

/// FILL an op's crossover from a persisted file: only where nothing is set, never outranking an explicit value.
pub fn stz_gpu_calib_fill(name: &[u8], threshold: f64) {
    with_core(|c| {
        if let Some(e) = c.calib.iter_mut().find(|e| e.name == name) {
            if e.threshold > 0.0 {
                return;
            }
            e.threshold = threshold;
            e.explicit = false;
            return;
        }
        set_flat(c, name, threshold, false);
    });
}

/// The op's crossover; 0 when none is recorded.
pub fn stz_gpu_calib_get(name: &[u8]) -> f64 {
    with_core(|c| c.calib.iter().find(|e| e.name == name).map_or(0.0, |e| e.threshold))
}

/// The routing gate: CPU (0) when the GPU is absent, the op uncalibrated, or the problem below its crossover.
pub fn stz_gpu_should_dispatch(name: &[u8], problem_n: f64) -> i32 {
    if !AVAILABLE.load(Ordering::SeqCst) {
        return 0;
    }
    let t = stz_gpu_calib_get(name);
    if t <= 0.0 {
        return 0;
    }
    i32::from(problem_n >= t)
}

/// ceil(log2(x)): the class a size falls in; 0 for x <= 1.
pub fn shape_class(x: f64) -> u8 {
    if x <= 1.0 {
        return 0;
    }
    let mut cls: u8 = 0;
    let mut v: f64 = 1.0;
    while v < x && cls < 63 {
        v *= 2.0;
        cls += 1;
    }
    cls
}

pub fn stz_gpu_shape_class(x: f64) -> f64 {
    f64::from(shape_class(x))
}

fn set_shaped(c: &mut Core, name: &[u8], cn: u8, cd: u8, ratio: f64, explicit: bool) {
    if let Some(e) = c.calib_shaped.iter_mut().find(|e| e.name == name && e.cn == cn && e.cd == cd) {
        e.ratio = ratio;
        e.explicit = explicit;
        return;
    }
    c.calib_shaped.push(ShapedEntry { name: name.to_vec(), cn, cd, ratio, explicit });
}

/// Record the measured cpu/gpu ratio for the class of shape (n, d), EXPLICITLY.
pub fn stz_gpu_calib_set_shaped(name: &[u8], n: f64, d: f64, ratio: f64) {
    with_core(|c| set_shaped(c, name, shape_class(n), shape_class(d), ratio, true));
}

/// The same from a persisted file: only where the class is unmeasured.
pub fn stz_gpu_calib_fill_shaped(name: &[u8], n: f64, d: f64, ratio: f64) {
    let (cn, cd) = (shape_class(n), shape_class(d));
    with_core(|c| {
        if let Some(e) = c.calib_shaped.iter_mut().find(|e| e.name == name && e.cn == cn && e.cd == cd) {
            if e.ratio > 0.0 {
                return;
            }
            e.ratio = ratio;
            e.explicit = false;
            return;
        }
        set_shaped(c, name, cn, cd, ratio, false);
    });
}

/// The measured ratio for the class of (n, d); 0 when that class was never measured.
pub fn stz_gpu_calib_get_shaped(name: &[u8], n: f64, d: f64) -> f64 {
    let (cn, cd) = (shape_class(n), shape_class(d));
    with_core(|c| c.calib_shaped.iter().find(|e| e.name == name && e.cn == cn && e.cd == cd).map_or(0.0, |e| e.ratio))
}

/// A column's log2 ratio at corpus class `cn`: measured, else interpolated between the measured classes on either
/// side -- never extrapolated.
fn column_log2(c: &Core, name: &[u8], cd: u8, cn: u8, explicit_only: bool) -> Option<f64> {
    let mut lo_n: i32 = -1;
    let mut lo_r: f64 = 0.0;
    let mut hi_n: i32 = 1000;
    let mut hi_r: f64 = 0.0;
    for e in &c.calib_shaped {
        if e.name != name || e.cd != cd || e.ratio <= 0.0 {
            continue;
        }
        if explicit_only && !e.explicit {
            continue;
        }
        let en = i32::from(e.cn);
        if en == i32::from(cn) {
            return Some(stz_zmath::log2(e.ratio));
        }
        if en < i32::from(cn) && en > lo_n {
            lo_n = en;
            lo_r = e.ratio;
        }
        if en > i32::from(cn) && en < hi_n {
            hi_n = en;
            hi_r = e.ratio;
        }
    }
    if lo_n < 0 || hi_n == 1000 {
        return None;
    }
    let t = (f64::from(cn) - f64::from(lo_n)) / f64::from(hi_n - lo_n);
    Some(stz_zmath::log2(lo_r) + t * (stz_zmath::log2(hi_r) - stz_zmath::log2(lo_r)))
}

/// An unmeasured class between measured ones: its own column if it brackets this corpus size, else between the
/// nearest measured widths below and above, each read at this corpus size.
fn bracketed_log2(c: &Core, name: &[u8], cn: u8, cd: u8, explicit_only: bool) -> Option<f64> {
    if let Some(v) = column_log2(c, name, cd, cn, explicit_only) {
        return Some(v);
    }
    let mut lo_d: i32 = -1;
    let mut hi_d: i32 = 1000;
    for e in &c.calib_shaped {
        if e.name != name || e.ratio <= 0.0 {
            continue;
        }
        if explicit_only && !e.explicit {
            continue;
        }
        let ed = i32::from(e.cd);
        if ed < i32::from(cd) && ed > lo_d {
            lo_d = ed;
        }
        if ed > i32::from(cd) && ed < hi_d {
            hi_d = ed;
        }
    }
    if lo_d < 0 || hi_d == 1000 {
        return None;
    }
    let a = column_log2(c, name, u8::try_from(lo_d).ok()?, cn, explicit_only)?;
    let b = column_log2(c, name, u8::try_from(hi_d).ok()?, cn, explicit_only)?;
    let t = (f64::from(cd) - f64::from(lo_d)) / f64::from(hi_d - lo_d);
    Some(a + t * (b - a))
}

/// The log2 ratio the shaped route decides by: the class's own measured ratio under the authority order, else the
/// interpolated one; None when the flat line decides.
fn shaped_log2(c: &Core, name: &[u8], n: f64, d: f64) -> Option<f64> {
    let flat = c.calib.iter().find(|e| e.name == name);
    let flat_explicit = flat.is_some_and(|f| f.explicit);
    let (cn, cd) = (shape_class(n), shape_class(d));
    if let Some(s) = c.calib_shaped.iter().find(|e| e.name == name && e.cn == cn && e.cd == cd) {
        if s.ratio > 0.0 {
            let flat_outranks = flat_explicit && !s.explicit;
            if !flat_outranks {
                return Some(stz_zmath::log2(s.ratio));
            }
        }
    }
    bracketed_log2(c, name, cn, cd, flat_explicit)
}

/// The routing DECISION for shape (n, d), device-free: the shaped ratio against the margin, else the flat line on n*d.
pub fn stz_gpu_calib_route_shaped(name: &[u8], n: f64, d: f64) -> i32 {
    with_core(|c| {
        if let Some(lr) = shaped_log2(c, name, n, d) {
            return i32::from(lr >= stz_zmath::log2(CALIB_MARGIN));
        }
        let t = c.calib.iter().find(|e| e.name == name).map_or(0.0, |e| e.threshold);
        if t <= 0.0 {
            return 0;
        }
        i32::from(n * d >= t)
    })
}

/// The cpu/gpu ratio the shaped route decides by; 0 when the flat line decides.
pub fn stz_gpu_calib_estimate_shaped(name: &[u8], n: f64, d: f64) -> f64 {
    with_core(|c| shaped_log2(c, name, n, d).map_or(0.0, |lr| stz_zmath::pow(2.0, lr)))
}

/// The shaped gate: a device AND the shaped decision says GPU.
pub fn stz_gpu_should_dispatch_shaped(name: &[u8], n: f64, d: f64) -> i32 {
    if !AVAILABLE.load(Ordering::SeqCst) {
        return 0;
    }
    stz_gpu_calib_route_shaped(name, n, d)
}

// ---- the outside witness: this process's GPU memory as Windows counts it (PDH) --------------------------------------

#[repr(C)]
struct PdhItem {
    name: *const u16,
    status: u32,
    /// the counter value's union, read as its 64-bit integer (PDH_FMT_LARGE)
    large: i64,
}

type PdhOpenQueryW = unsafe extern "system" fn(*const u16, usize, *mut *mut c_void) -> i32;
type PdhAddEnglishCounterW = unsafe extern "system" fn(*mut c_void, *const u16, usize, *mut *mut c_void) -> i32;
type PdhCollectQueryData = unsafe extern "system" fn(*mut c_void) -> i32;
type PdhGetFormattedCounterArrayW = unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut u32, *mut PdhItem) -> i32;
type PdhCloseQuery = unsafe extern "system" fn(*mut c_void) -> i32;
const PDH_FMT_LARGE: u32 = 0x0000_0400;

/// 0 dedicated, 1 shared, 2 total committed: bytes; 0 when Windows records none for this process; -1 when the
/// reading itself is unavailable (never a 0 for "unknown").
pub fn stz_gpu_process_memory(which: i32) -> f64 {
    if !(0..=2).contains(&which) {
        return -1.0;
    }
    let lib = win::load_library("pdh.dll");
    if lib.is_null() {
        return -1.0;
    }
    let r = pdh_reading(lib, which).unwrap_or(-1.0);
    win::free_library(lib);
    r
}

fn pdh_reading(lib: win::Hmodule, which: i32) -> Option<f64> {
    let sym = |n: &std::ffi::CStr| {
        let p = win::symbol(lib, n);
        if p.is_null() { None } else { Some(p) }
    };
    // SAFETY (the five): pdh.dll exports these functions with exactly these types (pdh.h), and stays loaded until the
    // caller frees it after this function returns
    let open = unsafe { std::mem::transmute::<*const c_void, PdhOpenQueryW>(sym(c"PdhOpenQueryW")?) };
    let add = unsafe { std::mem::transmute::<*const c_void, PdhAddEnglishCounterW>(sym(c"PdhAddEnglishCounterW")?) };
    let collect = unsafe { std::mem::transmute::<*const c_void, PdhCollectQueryData>(sym(c"PdhCollectQueryData")?) };
    let items = unsafe {
        std::mem::transmute::<*const c_void, PdhGetFormattedCounterArrayW>(sym(c"PdhGetFormattedCounterArrayW")?)
    };
    let close = unsafe { std::mem::transmute::<*const c_void, PdhCloseQuery>(sym(c"PdhCloseQuery")?) };
    let mut q: *mut c_void = null_mut();
    // SAFETY: q is written by the call
    if unsafe { open(null(), 0, &mut q) } != 0 {
        return None;
    }
    let r = pdh_query(q, which, add, collect, items);
    // SAFETY: q was opened above and is closed once
    let _ = unsafe { close(q) };
    r
}

fn pdh_query(
    q: *mut c_void,
    which: i32,
    add: PdhAddEnglishCounterW,
    collect: PdhCollectQueryData,
    items: PdhGetFormattedCounterArrayW,
) -> Option<f64> {
    let path = match which {
        0 => "\\GPU Process Memory(*)\\Dedicated Usage",
        1 => "\\GPU Process Memory(*)\\Shared Usage",
        _ => "\\GPU Process Memory(*)\\Total Committed",
    };
    let wpath = win::wide(path);
    let mut h: *mut c_void = null_mut();
    // SAFETY: q is an open query; wpath is NUL-terminated; h is written by the call
    if unsafe { add(q, wpath.as_ptr(), 0, &mut h) } != 0 {
        return None;
    }
    // SAFETY: q is an open query
    if unsafe { collect(q) } != 0 {
        return None;
    }
    let mut size: u32 = 0;
    let mut count: u32 = 0;
    // SAFETY: a null buffer asks for the size the array needs
    let first = unsafe { items(h, PDH_FMT_LARGE, &mut size, &mut count, null_mut()) };
    let more_data = 0x8000_07D2_u32.cast_signed();
    if first != more_data {
        // 0 instances: nobody holds GPU memory
        return if first == 0 { Some(0.0) } else { None };
    }
    let words = usize::try_from(size).ok()?.div_ceil(8);
    let mut buf: Vec<u64> = vec![0; words.max(1)];
    let arr = buf.as_mut_ptr().cast::<PdhItem>();
    // SAFETY: buf has `size` bytes, 8-aligned, for the call to fill
    if unsafe { items(h, PDH_FMT_LARGE, &mut size, &mut count, arr) } != 0 {
        return None;
    }
    let prefix: Vec<u16> = format!("pid_{}_", std::process::id()).encode_utf16().collect();
    let mut total: f64 = 0.0;
    for i in 0..usize::try_from(count).ok()? {
        // SAFETY: the call wrote `count` items into buf; each name is a NUL-terminated wide text inside it
        let it = unsafe { &*arr.add(i) };
        if it.name.is_null() || it.status != 0 {
            continue;
        }
        let mut k = 0;
        // SAFETY: the name is NUL-terminated, and the walk stops at the NUL or at the prefix's end
        while k < prefix.len() && unsafe { *it.name.add(k) } != 0 && unsafe { *it.name.add(k) } == prefix[k] {
            k += 1;
        }
        if k == prefix.len() {
            // bytes of GPU memory: exact as a double far past any card
            total += f64_of_i64(it.large);
        }
    }
    Some(total)
}

// ---- the GPU lease (RADAR-GPU-OWNER-01) -----------------------------------------------------------------------------

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn lease_wait_ms() -> u64 {
    env("STZ_GPU_LEASE_WAIT_MS").and_then(|v| v.trim_matches(' ').parse::<u64>().ok()).unwrap_or(30000)
}

#[cfg(windows)]
fn file_handle(f: &File) -> win::Handle {
    use std::os::windows::io::AsRawHandle;
    f.as_raw_handle()
}

#[cfg(not(windows))]
fn file_handle(_f: &File) -> win::Handle {
    null_mut()
}

#[cfg(windows)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> usize {
    use std::os::windows::fs::FileExt;
    f.seek_read(buf, off).unwrap_or(0)
}

#[cfg(not(windows))]
fn read_at(_f: &File, _buf: &mut [u8], _off: u64) -> usize {
    0
}

#[cfg(windows)]
fn write_all_at(f: &File, mut data: &[u8], mut off: u64) {
    use std::os::windows::fs::FileExt;
    while !data.is_empty() {
        match f.seek_write(data, off) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                data = &data[n..];
                off += u64::try_from(n).unwrap_or(0);
            }
        }
    }
}

#[cfg(not(windows))]
fn write_all_at(_f: &File, _data: &[u8], _off: u64) {}

/// The process id the current holder wrote at byte 8, or 0.
fn lease_holder_pid(f: &File) -> u64 {
    let mut buf = [0u8; 24];
    let n = read_at(f, &mut buf, 8);
    let t = std::str::from_utf8(&buf[..n]).unwrap_or("").trim_matches(|ch| ch == ' ' || ch == '\r' || ch == '\n' || ch == '\0');
    t.parse::<u64>().unwrap_or(0)
}

struct LeaseTry {
    outcome: i32,
    waited_ms: f64,
    other_pid: f64,
    file: Option<File>,
}

fn ms_since(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Takes the lock on `path`, waiting up to `wait_ms` for another holder to let it go.
fn take_lease_at(path: &str, wait_ms: u64) -> LeaseTry {
    let unavailable = LeaseTry { outcome: LEASE_UNAVAILABLE, waited_ms: 0.0, other_pid: 0.0, file: None };
    let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path) else {
        return unavailable;
    };
    let timer = Instant::now();
    let mut waited = false;
    let mut other: f64 = 0.0;
    let me = u64::from(std::process::id());
    loop {
        match win::try_lock_byte0(file_handle(&f)) {
            Err(_) => return unavailable,
            Ok(true) => break,
            Ok(false) => {}
        }
        let holder = lease_holder_pid(&f);
        if holder == me {
            // pids are 32-bit: exact as doubles
            return LeaseTry { outcome: LEASE_SHARED, waited_ms: 0.0, other_pid: f64_of_u64(holder), file: None };
        }
        waited = true;
        other = f64_of_u64(holder);
        let el = ms_since(timer);
        if el >= wait_ms {
            return LeaseTry { outcome: LEASE_REFUSED, waited_ms: f64_of_u64(el), other_pid: other, file: None };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let el = f64_of_u64(ms_since(timer));
    let pid_txt = format!("{me:<20}");
    write_all_at(&f, pid_txt.as_bytes(), 8);
    LeaseTry {
        outcome: if waited { LEASE_TAKEN_AFTER_WAIT } else { LEASE_TAKEN },
        waited_ms: el,
        other_pid: other,
        file: Some(f),
    }
}

fn acquire_lease(c: &mut Core, idx: usize) -> bool {
    if c.lease.file.is_some() {
        return true;
    }
    c.lease.waited_ms = 0.0;
    c.lease.other_pid = 0.0;
    if let Some(v) = env("STZ_GPU_LEASE") {
        if v.trim_matches(' ').eq_ignore_ascii_case("off") {
            c.lease.outcome = LEASE_OFF;
            return true;
        }
    }
    let Some(f) = c.fns else { return true };
    let (_, _, vendor, dev) = adapter_info(&f, c.adapters[idx]);
    let tmp = env("TEMP").or_else(|| env("TMP")).or_else(|| env("TMPDIR")).unwrap_or_else(|| String::from("/tmp"));
    let path = format!("{tmp}/stz_gpu_lease_{vendor:x}_{dev:x}.lock");
    let r = take_lease_at(&path, lease_wait_ms());
    c.lease.outcome = r.outcome;
    c.lease.waited_ms = r.waited_ms;
    c.lease.other_pid = r.other_pid;
    c.lease.file = r.file;
    if r.outcome == LEASE_REFUSED {
        set_last_error(
            format!(
                "the GPU is leased by process {}: no device here, this process runs as on a machine without a GPU (waited {} ms)",
                r.other_pid, r.waited_ms
            )
            .as_bytes(),
        );
        return false;
    }
    true
}

fn release_lease(c: &mut Core) {
    if let Some(f) = c.lease.file.take() {
        win::unlock_byte0(file_handle(&f));
        drop(f);
    }
}

/// The lease of the last opening: 0 its outcome, 1 the milliseconds waited, 2 the other holder's pid (0 if none), 3
/// whether this process holds a lease now; -1 otherwise.
pub fn stz_gpu_lease(which: i32) -> f64 {
    with_core(|c| match which {
        0 => f64::from(c.lease.outcome),
        1 => c.lease.waited_ms,
        2 => c.lease.other_pid,
        3 => {
            if c.lease.file.is_some() {
                1.0
            } else {
                0.0
            }
        }
        _ => -1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_classes_are_powers_of_two_ceilings() {
        assert_eq!(shape_class(1.0), 0);
        assert_eq!(shape_class(16.0), 4);
        assert_eq!(shape_class(1000.0), 10);
        assert_eq!(shape_class(1024.0), 10);
        assert_eq!(shape_class(1025.0), 11);
        assert_eq!(shape_class(4000.0), 12);
        assert_eq!(shape_class(16000.0), 14);
    }

    #[test]
    fn ids_keep_generation_and_slot() {
        assert_eq!(make_id(5, 3), (3 << 32) | 6);
        assert_eq!(slot_and_gen((3 << 32) | 6, 10), Some((5, 3)));
        assert_eq!(slot_and_gen(0, 10), None);
    }
}
