//! engine/src/gpu_surface.zig at stzlib 9f08c4dec, part I of GPU-SPLIT-01: presentation (GR5). A swapchain frame is
//! ADOPTED into the layer's texture table as an ordinary render target (gpu::adopt_target), so every draw path -- the
//! pass machine, the 2D and 3D scenes -- draws to a window with no second implementation, and the picture never
//! crosses the bus.
//!
//! What crosses the library boundary is an OS window handle as a number (an HWND, an X11 Window), from stz_window:
//! an OS handle, not an engine id. The surface takes RGBA8Unorm when offered, else BGRA8Unorm, else its first format;
//! the pipeline cache is keyed by the target format, so both render.
//!
//! The Zig's file-level slot list is one static Mutex here; its device-close hook takes that lock and then the core's,
//! the order every function of this file takes them in.
//!
//! Differences from the Zig column:
//! * a handle, display, width or height the Zig converts with @intFromFloat where that stops the host (a negative or
//!   fractional-overflowing number, NaN, past the integer's range) is refused (surface_new, surface_resize,
//!   surface_set_present_mode, surface_stat);
//! * macOS: the Zig's Objective-C bridge to a CAMetalLayer, which its own comment calls unverified, is not carried:
//!   on macOS a surface is refused (0), as on every system that is neither Windows nor Linux.

use crate::gpu::*;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_i32, cut_u32, f64_of_u64};
use stz_gpucore::wgpu::*;

/// Present modes, as the library's face names them: vsync (always supported), no vsync (may tear), no tear and no
/// wait (triple buffering).
pub const PRESENT_FIFO: i32 = 0;
pub const PRESENT_IMMEDIATE: i32 = 1;
pub const PRESENT_MAILBOX: i32 = 2;

#[derive(Clone, Copy)]
struct SurfSlot {
    surface: WGPUSurface,
    generation: u32,
    live: bool,
    w: u32,
    h: u32,
    format: WGPUTextureFormat,
    present_mode: WGPUPresentMode,
    configured: bool,
    /// the frame in flight: an adopted target id, 0 between frames
    frame_target: i64,
    frames_presented: u64,
    reconfigures: u64,
    /// the raw WGPUSurfaceGetCurrentTextureStatus of the last acquire
    last_status: i32,
}

impl SurfSlot {
    const fn empty() -> SurfSlot {
        SurfSlot {
            surface: null_mut(),
            generation: 1,
            live: false,
            w: 0,
            h: 0,
            format: 0,
            present_mode: WGPUPresentMode_Fifo,
            configured: false,
            frame_target: 0,
            frames_presented: 0,
            reconfigures: 0,
            last_status: 0,
        }
    }
}

struct Surfaces {
    slots: Vec<SurfSlot>,
    registered: bool,
}

// SAFETY: the slots hold raw wgpu-native surface handles, which wgpu-native lets any thread use; they are only ever
// reached under the SURFACES mutex.
unsafe impl Send for Surfaces {}

static SURFACES: Mutex<Surfaces> = Mutex::new(Surfaces { slots: Vec::new(), registered: false });

fn surfaces() -> MutexGuard<'static, Surfaces> {
    SURFACES.lock().unwrap_or_else(|p| p.into_inner())
}

/// The device is going away: a configured surface holds device-scoped swapchain textures; drop them all rather than
/// presenting into a dead device later.
fn on_device_close() {
    let mut g = surfaces();
    let f = wfns();
    for s in g.slots.iter_mut().filter(|s| s.live) {
        if s.frame_target != 0 {
            release_adopted(s.frame_target);
            s.frame_target = 0;
        }
        if s.configured {
            if let Some(f) = f {
                // SAFETY: a live surface this file made
                unsafe { (f.wgpuSurfaceUnconfigure)(s.surface) };
            }
            s.configured = false;
        }
    }
}

fn slot_of(g: &Surfaces, id: i64) -> Option<usize> {
    let idx = id & 0xffff_ffff;
    let s = usize::try_from(idx).ok()?.checked_sub(1)?;
    if s >= g.slots.len() {
        return None;
    }
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    let slot = &g.slots[s];
    if !slot.live || slot.generation != generation { None } else { Some(s) }
}

fn make_id(slot: usize, generation: u32) -> i64 {
    (i64::from(generation) << 32) | i64::try_from(slot + 1).expect("fewer than 2^32 surfaces")
}

// ---- creation -----------------------------------------------------------------------------------------------------------

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}

/// A surface from a native window handle: an HWND on Windows, an X11 Window on Linux (with its Display*).
#[cfg(windows)]
fn create_native(f: &Fns, handle: usize, _display: usize) -> WGPUSurface {
    let mut desc = WGPUSurfaceDescriptor::default();
    desc.label = sv(b"stz_surface");
    let mut src = WGPUSurfaceSourceWindowsHWND::default();
    src.chain.sType = WGPUSType_SurfaceSourceWindowsHWND;
    // SAFETY: a null name asks for the module handle of the running process, which is always valid
    src.hinstance = unsafe { GetModuleHandleW(null()) };
    src.hwnd = std::ptr::with_exposed_provenance_mut::<c_void>(handle);
    desc.nextInChain = &mut src.chain;
    // SAFETY: the instance is live; desc and the source it chains live for the call
    unsafe { (f.wgpuInstanceCreateSurface)(instance_handle(), &desc) }
}

#[cfg(target_os = "linux")]
fn create_native(f: &Fns, handle: usize, display: usize) -> WGPUSurface {
    let mut desc = WGPUSurfaceDescriptor::default();
    desc.label = sv(b"stz_surface");
    let mut src = WGPUSurfaceSourceXlibWindow::default();
    src.chain.sType = WGPUSType_SurfaceSourceXlibWindow;
    src.display = std::ptr::with_exposed_provenance_mut::<c_void>(display);
    src.window = u64::try_from(handle).expect("a usize fits a u64");
    desc.nextInChain = &mut src.chain;
    // SAFETY: the instance is live; desc and the source it chains live for the call
    unsafe { (f.wgpuInstanceCreateSurface)(instance_handle(), &desc) }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn create_native(_f: &Fns, _handle: usize, _display: usize) -> WGPUSurface {
    null_mut()
}

/// Take RGBA8Unorm when the surface offers it -- what every offscreen target here already is, so a scene renders the
/// same to a window and to a file; otherwise BGRA8Unorm; otherwise its first format.
fn pick_format(f: &Fns, surface: WGPUSurface) -> WGPUTextureFormat {
    let mut caps = WGPUSurfaceCapabilities::default();
    // SAFETY: the surface and adapter are live; caps is written by the call
    let st = unsafe { (f.wgpuSurfaceGetCapabilities)(surface, adapter_handle(), &mut caps) };
    if st != WGPUStatus_Success || caps.formatCount == 0 {
        return WGPUTextureFormat_Undefined;
    }
    // SAFETY: the capabilities name formatCount formats, valid until FreeMembers below
    let formats = unsafe { std::slice::from_raw_parts(caps.formats, caps.formatCount) };
    let mut pick = WGPUTextureFormat_Undefined;
    for &fm in formats {
        if fm == WGPUTextureFormat_RGBA8Unorm {
            pick = fm;
            break;
        }
        if fm == WGPUTextureFormat_BGRA8Unorm {
            pick = fm;
        }
    }
    if pick == WGPUTextureFormat_Undefined {
        pick = formats[0];
    }
    // SAFETY: the members the call above allocated, freed once
    unsafe { (f.wgpuSurfaceCapabilitiesFreeMembers)(caps) };
    pick
}

fn supports_present_mode(f: &Fns, surface: WGPUSurface, mode: WGPUPresentMode) -> bool {
    if mode == WGPUPresentMode_Fifo {
        return true; // guaranteed by the specification
    }
    let mut caps = WGPUSurfaceCapabilities::default();
    // SAFETY: the surface and adapter are live; caps is written by the call
    let st = unsafe { (f.wgpuSurfaceGetCapabilities)(surface, adapter_handle(), &mut caps) };
    if st != WGPUStatus_Success {
        return false;
    }
    let found = if caps.presentModeCount == 0 {
        false
    } else {
        // SAFETY: the capabilities name presentModeCount modes, valid until FreeMembers below
        unsafe { std::slice::from_raw_parts(caps.presentModes, caps.presentModeCount) }.contains(&mode)
    };
    // SAFETY: the members the call above allocated, freed once
    unsafe { (f.wgpuSurfaceCapabilitiesFreeMembers)(caps) };
    found
}

fn configure(f: &Fns, s: &mut SurfSlot) {
    let mut cfg = WGPUSurfaceConfiguration::default();
    cfg.device = device_handle();
    cfg.format = s.format;
    cfg.usage = WGPUTextureUsage_RenderAttachment | WGPUTextureUsage_CopySrc;
    cfg.width = s.w;
    cfg.height = s.h;
    cfg.alphaMode = WGPUCompositeAlphaMode_Auto;
    cfg.presentMode = s.present_mode;
    // SAFETY: the surface and device are live; cfg lives for the call
    unsafe { (f.wgpuSurfaceConfigure)(s.surface, &cfg) };
    s.configured = true;
}

/// stzenginegpusurfacenew(nHandle, nDisplay, nW, nH): a surface on a native window, configured at w x h; 0 with no
/// device, a zero handle, a side under 1, or a window the device cannot present to.
pub fn stz_gpu_surface_new(handle: f64, display: f64, wf: f64, hf: f64) -> Result<i64, String> {
    if !is_avail() {
        count_fallback();
        return Ok(0);
    }
    if handle == 0.0 || wf < 1.0 || hf < 1.0 {
        return Ok(0);
    }
    let mut g = surfaces();
    if !g.registered {
        register_device_close_hook(on_device_close);
        g.registered = true;
    }
    let hd = stz_gpucore::num::cut_usize(handle, "the window handle")?;
    let dp = stz_gpucore::num::cut_usize(display, "the display")?;
    let w = cut_u32(wf, "the width")?;
    let h = cut_u32(hf, "the height")?;
    let Some(f) = wfns() else { return Ok(0) };
    let surface = create_native(&f, hd, dp);
    if surface.is_null() {
        return Ok(0);
    }
    let slot = match g.slots.iter().position(|s| !s.live) {
        Some(i) => i,
        None => {
            g.slots.push(SurfSlot::empty());
            g.slots.len() - 1
        }
    };
    let s = &mut g.slots[slot];
    let keep = s.generation;
    *s = SurfSlot::empty();
    s.generation = keep;
    s.surface = surface;
    s.live = true;
    s.w = w;
    s.h = h;
    s.format = pick_format(&f, surface);
    if s.format == WGPUTextureFormat_Undefined {
        // SAFETY: the surface this function made, released once
        unsafe { (f.wgpuSurfaceRelease)(surface) };
        s.surface = null_mut();
        s.live = false;
        s.generation = s.generation.wrapping_add(1);
        return Ok(0);
    }
    configure(&f, s);
    Ok(make_id(slot, s.generation))
}

/// stzenginegpusurfacefree(nId): release the surface (and its frame in flight); STALE for an id not live.
pub fn stz_gpu_surface_free(id: i64) -> i32 {
    let mut g = surfaces();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    let f = wfns();
    let s = &mut g.slots[slot];
    if s.frame_target != 0 {
        release_adopted(s.frame_target);
        s.frame_target = 0;
    }
    if let Some(f) = f {
        // SAFETY (both): the surface this file made, unconfigured and released once
        if s.configured {
            unsafe { (f.wgpuSurfaceUnconfigure)(s.surface) };
        }
        if !s.surface.is_null() {
            unsafe { (f.wgpuSurfaceRelease)(s.surface) };
        }
    }
    s.surface = null_mut();
    s.live = false;
    s.configured = false;
    s.generation = s.generation.wrapping_add(1);
    OK
}

/// stzenginegpusurfaceresize(nId, nW, nH): reconfigure at the new size (each side at least 1); the same size is OK
/// and costs nothing.
pub fn stz_gpu_surface_resize(id: i64, wf: f64, hf: f64) -> Result<i32, String> {
    let mut g = surfaces();
    let Some(slot) = slot_of(&g, id) else { return Ok(STALE) };
    // f64::max answers the number for a NaN operand, as Zig's @max does
    let w = cut_u32(wf.max(1.0), "the width")?;
    let h = cut_u32(hf.max(1.0), "the height")?;
    let s = &mut g.slots[slot];
    if w == s.w && h == s.h {
        return Ok(OK); // reconfiguring costs a swapchain
    }
    if s.frame_target != 0 {
        release_adopted(s.frame_target);
        s.frame_target = 0;
    }
    s.w = w;
    s.h = h;
    s.reconfigures += 1;
    if let Some(f) = wfns() {
        configure(&f, s);
    }
    Ok(OK)
}

/// stzenginegpusurfacesetpresentmode(nId, nMode): 0 vsync, 1 immediate, 2 mailbox (anything else is vsync). A mode
/// the surface does not support is BAD_ARG, never a silent downgrade.
pub fn stz_gpu_surface_set_present_mode(id: i64, mode: f64) -> Result<i32, String> {
    let mut g = surfaces();
    let Some(slot) = slot_of(&g, id) else { return Ok(STALE) };
    let m = match cut_i32(mode, "the present mode")? {
        PRESENT_IMMEDIATE => WGPUPresentMode_Immediate,
        PRESENT_MAILBOX => WGPUPresentMode_Mailbox,
        _ => WGPUPresentMode_Fifo,
    };
    let Some(f) = wfns() else { return Ok(BAD_ARG) };
    let s = &mut g.slots[slot];
    if !supports_present_mode(&f, s.surface, m) {
        return Ok(BAD_ARG);
    }
    if m == s.present_mode {
        return Ok(OK);
    }
    s.present_mode = m;
    s.reconfigures += 1;
    configure(&f, s);
    Ok(OK)
}

/// stzenginegpusurfaceacquire(nId): this frame's texture as an ordinary render target id; 0 on refusal. Outdated or
/// Lost reconfigure and refuse ONE frame (a window dragged between monitors looks like this from here).
pub fn stz_gpu_surface_acquire(id: i64) -> i64 {
    let mut g = surfaces();
    let Some(slot) = slot_of(&g, id) else { return 0 };
    if !is_avail() {
        count_fallback();
        return 0;
    }
    let Some(f) = wfns() else { return 0 };
    let s = &mut g.slots[slot];
    if s.frame_target != 0 {
        return s.frame_target; // already holding this frame
    }
    let mut st = WGPUSurfaceTexture::default();
    // SAFETY: the surface is live and configured; st is written by the call
    unsafe { (f.wgpuSurfaceGetCurrentTexture)(s.surface, &mut st) };
    s.last_status = i32::try_from(st.status).unwrap_or(i32::MAX);
    let good = st.status == WGPUSurfaceGetCurrentTextureStatus_SuccessOptimal
        || st.status == WGPUSurfaceGetCurrentTextureStatus_SuccessSuboptimal;
    if !good {
        if !st.texture.is_null() {
            // SAFETY: the texture the call above handed out, released once
            unsafe { (f.wgpuTextureRelease)(st.texture) };
        }
        // Outdated or Lost: reconfigure, and refuse this one frame
        if st.status == WGPUSurfaceGetCurrentTextureStatus_Outdated || st.status == WGPUSurfaceGetCurrentTextureStatus_Lost {
            s.reconfigures += 1;
            configure(&f, s);
        }
        count_fallback();
        return 0;
    }
    let tex = st.texture;
    if tex.is_null() {
        return 0;
    }
    // SAFETY: tex is the surface's live texture
    let view = unsafe { (f.wgpuTextureCreateView)(tex, null()) };
    if view.is_null() {
        // SAFETY: the texture handed out above, released once
        unsafe { (f.wgpuTextureRelease)(tex) };
        return 0;
    }
    let tid = adopt_target(tex, view, s.w, s.h);
    if tid == 0 {
        // SAFETY (both): the view and texture above, released once
        unsafe {
            (f.wgpuTextureViewRelease)(view);
            (f.wgpuTextureRelease)(tex);
        }
        return 0;
    }
    s.frame_target = tid;
    tid
}

/// stzenginegpusurfacepresent(nId): show the frame. Present FIRST, then release the adopted target -- dropping the
/// reference before presenting leaves the swapchain unable to retire the image. BAD_ARG with no frame acquired.
pub fn stz_gpu_surface_present(id: i64) -> i32 {
    let mut g = surfaces();
    let Some(slot) = slot_of(&g, id) else { return STALE };
    let s = &mut g.slots[slot];
    if s.frame_target == 0 {
        return BAD_ARG; // nothing acquired: presenting nothing
    }
    let f = wfns();
    if let Some(f) = f {
        // SAFETY: the surface is live and holds the frame
        let _ = unsafe { (f.wgpuSurfacePresent)(s.surface) };
    }
    release_adopted(s.frame_target);
    s.frame_target = 0;
    s.frames_presented += 1;
    // presentation reads nothing back, so this is what runs the device's callbacks inside a frame loop
    if let Some(f) = f {
        // SAFETY (both): the instance and device are live
        unsafe { (f.wgpuInstanceProcessEvents)(instance_handle()) };
        let _ = unsafe { (f.wgpuDevicePoll)(device_handle(), 0, null()) };
    }
    OK
}

/// The format as the render stack names it -- "rgba8" or "bgra8", what a pipeline must be compiled for; the empty
/// text for an id not live.
pub fn stz_gpu_surface_format_name(id: i64) -> &'static str {
    let g = surfaces();
    let Some(slot) = slot_of(&g, id) else { return "" };
    let names = [
        (WGPUTextureFormat_RGBA8Unorm, "rgba8"),
        (WGPUTextureFormat_BGRA8Unorm, "bgra8"),
        (WGPUTextureFormat_RGBA8UnormSrgb, "rgba8srgb"),
        (WGPUTextureFormat_BGRA8UnormSrgb, "bgra8srgb"),
    ];
    let fm = g.slots[slot].format;
    names.iter().find(|(f, _)| *f == fm).map_or("other", |(_, n)| n)
}

/// stzenginegpusurfacestat(nId, nWhich): 0 width, 1 height, 2 frames presented, 3 reconfigures, 4 holding a frame
/// (1/0), 5 the present mode (WebGPU's number), 6 the last acquire's status; -1 for another index or an id not live.
pub fn stz_gpu_surface_stat(id: i64, which: f64) -> Result<f64, String> {
    let g = surfaces();
    let Some(slot) = slot_of(&g, id) else { return Ok(-1.0) };
    let s = &g.slots[slot];
    Ok(match cut_i32(which, "the statistic")? {
        0 => f64::from(s.w),
        1 => f64::from(s.h),
        2 => f64_of_u64(s.frames_presented),
        3 => f64_of_u64(s.reconfigures),
        4 => {
            if s.frame_target != 0 {
                1.0
            } else {
                0.0
            }
        }
        5 => f64::from(s.present_mode),
        6 => f64::from(s.last_status),
        _ => -1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_device() {
        assert_eq!(stz_gpu_surface_new(1234.0, 0.0, 64.0, 64.0), Ok(0));
        assert_eq!(stz_gpu_surface_free(1), STALE);
        assert_eq!(stz_gpu_surface_resize(1, 10.0, 10.0), Ok(STALE));
        assert_eq!(stz_gpu_surface_set_present_mode(1, 1.0), Ok(STALE));
        assert_eq!(stz_gpu_surface_acquire(1), 0);
        assert_eq!(stz_gpu_surface_present(1), STALE);
        assert_eq!(stz_gpu_surface_format_name(1), "");
        assert_eq!(stz_gpu_surface_stat(1, 0.0), Ok(-1.0));
        assert_eq!(make_id(0, 1), (1_i64 << 32) | 1);
    }
}
