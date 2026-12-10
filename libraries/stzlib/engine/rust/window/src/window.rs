//! Windows and input (GR5), ported from `engine/src/window.zig` and `ring_bridge_window.zig` at stzlib 9f08c4dec,
//! function for function, over the GLFW 3.4 build.rs compiles.
//!
//! A window is a number, as in the Zig: its slot (from 1) in the low 32 bits and its generation in the high ones, so a
//! freed window's number is refused (STALE) rather than reaching whatever window took its slot. The native handle (an
//! HWND) is an OS handle, not an engine one, and is answered as a number. Poll samples the keys (0..511), the eight
//! mouse buttons, the cursor, the framebuffer size and the clock into the slot, so a frame reads one instant.
//!
//! Differences from the Zig, each in the report:
//! * a slot taken again keeps its generation: the Zig resets it to 1 when a new window takes a freed slot, so the
//!   number of the window freed there names the new window -- the stale-handle check this table exists for;
//! * the last error is answered whole: the Zig keeps 256 bytes of it.
//!
//! GLFW is called on the thread that calls these functions, as the Zig calls it (Haro's).

use crate::ffi;
use std::ffi::{CStr, c_char, c_int};
use std::sync::{Mutex, MutexGuard};

pub const OK: i32 = 0;
pub const FALLBACK: i32 = 1;
pub const STALE: i32 = 2;
pub const BAD_ARG: i32 = 3;

const KEY_SLOTS: usize = 512;

struct WinSlot {
    /// the GLFWwindow, by its address (0 for none)
    handle: usize,
    generation: u32,
    live: bool,
    keys: [bool; KEY_SLOTS],
    keys_pressed: [bool; KEY_SLOTS],
    mouse_x: f64,
    mouse_y: f64,
    mouse_down: [bool; 8],
    mouse_clicked: [bool; 8],
    width: i32,
    height: i32,
    resized: bool,
    last_time: f64,
    delta: f64,
    frames: u64,
}

impl WinSlot {
    fn fresh(generation: u32) -> WinSlot {
        WinSlot {
            handle: 0,
            generation,
            live: false,
            keys: [false; KEY_SLOTS],
            keys_pressed: [false; KEY_SLOTS],
            mouse_x: 0.0,
            mouse_y: 0.0,
            mouse_down: [false; 8],
            mouse_clicked: [false; 8],
            width: 0,
            height: 0,
            resized: false,
            last_time: 0.0,
            delta: 0.0,
            frames: 0,
        }
    }

    fn ptr(&self) -> *mut ffi::GlfwWindow {
        std::ptr::with_exposed_provenance_mut(self.handle)
    }
}

struct State {
    glfw_ready: bool,
    glfw_failed: bool,
    windows: Vec<WinSlot>,
}

static STATE: Mutex<State> = Mutex::new(State { glfw_ready: false, glfw_failed: false, windows: Vec::new() });
/// the last error, apart from the table: GLFW's error callback writes it from inside calls the table's lock covers
static LAST_ERROR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn errors() -> MutexGuard<'static, Vec<u8>> {
    LAST_ERROR.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn set_err(msg: &[u8]) {
    let mut e = errors();
    e.clear();
    e.extend_from_slice(msg);
}

/// setErr only when no error is recorded yet (the Zig's `if (last_error_len == 0)`).
fn set_err_if_none(msg: &[u8]) {
    let mut e = errors();
    if e.is_empty() {
        e.extend_from_slice(msg);
    }
}

unsafe extern "C" fn on_glfw_error(_code: c_int, desc: *const c_char) {
    if desc.is_null() {
        return;
    }
    // SAFETY: GLFW passes a NUL-terminated description, valid for the duration of the callback.
    let text = unsafe { CStr::from_ptr(desc) }.to_bytes().to_vec();
    set_err(&text);
}

/// ensureGlfw: GLFW initialised once; a machine with no display fails here, and every entry point then answers its
/// FALLBACK.
fn ensure_glfw(st: &mut State) -> bool {
    if st.glfw_ready {
        return true;
    }
    if st.glfw_failed {
        return false;
    }
    // SAFETY: on_glfw_error has GLFWerrorfun's signature and lives as long as the library.
    unsafe { ffi::glfwSetErrorCallback(Some(on_glfw_error)) };
    // SAFETY: glfwInit takes no arguments; it is called on the thread every GLFW call here is made on.
    if unsafe { ffi::glfwInit() } == 0 {
        st.glfw_failed = true;
        set_err_if_none(b"glfwInit failed (no display?)");
        return false;
    }
    st.glfw_ready = true;
    true
}

fn make_id(slot: usize, generation: u32) -> i64 {
    let s = i64::try_from(slot + 1).unwrap_or(i64::MAX);
    (i64::from(generation) << 32) | s
}

/// slotOf: the live slot this number names, or None.
fn slot_of(st: &State, id: i64) -> Option<usize> {
    let idx = id & 0xffff_ffff;
    if idx <= 0 || idx > i64::try_from(st.windows.len()).unwrap_or(i64::MAX) {
        return None;
    }
    let s = usize::try_from(idx - 1).ok()?;
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    let w = &st.windows[s];
    if !w.live || w.generation != generation {
        return None;
    }
    Some(s)
}

/// stzenginewindowisavailable: 1 when GLFW initialises, else 0.
pub fn is_available() -> i32 {
    i32::from(ensure_glfw(&mut state()))
}

/// stzenginewindowlasterror: the last GLFW error, or this module's own.
pub fn last_error() -> Vec<u8> {
    errors().clone()
}

/// The bytes as a C string: up to their first NUL, as GLFW reads the Zig's copy.
fn c_string(bytes: &[u8]) -> Vec<u8> {
    let mut z = bytes.to_vec();
    z.push(0);
    z
}

/// stzenginewindownew: a window of w x h with this title, shown, with no graphics API; its number, or 0.
pub fn window_new(w: i32, h: i32, title: &[u8]) -> i64 {
    let mut st = state();
    if !ensure_glfw(&mut st) {
        return 0;
    }
    if w < 1 || h < 1 {
        return 0;
    }
    let z = c_string(title);
    // SAFETY: GLFW is initialised; the hints are valid hint/value pairs of glfw3.h.
    unsafe {
        ffi::glfwWindowHint(ffi::GLFW_CLIENT_API, ffi::GLFW_NO_API);
        ffi::glfwWindowHint(ffi::GLFW_VISIBLE, ffi::GLFW_TRUE);
    }
    // SAFETY: z is NUL-terminated and alive for the call; no monitor, no shared context.
    let handle = unsafe { ffi::glfwCreateWindow(w, h, z.as_ptr().cast(), std::ptr::null_mut(), std::ptr::null_mut()) };
    if handle.is_null() {
        set_err_if_none(b"glfwCreateWindow failed");
        return 0;
    }
    let slot = st.windows.iter().position(|s| !s.live).unwrap_or(st.windows.len());
    if slot == st.windows.len() {
        st.windows.push(WinSlot::fresh(1));
    }
    // SAFETY: GLFW is initialised; glfwGetTime takes no arguments.
    let now = unsafe { ffi::glfwGetTime() };
    let s = &mut st.windows[slot];
    let generation = s.generation;
    *s = WinSlot::fresh(generation);
    s.handle = handle.expose_provenance();
    s.live = true;
    s.width = w;
    s.height = h;
    s.last_time = now;
    make_id(slot, generation)
}

fn free_slot(st: &mut State, slot: usize) {
    let s = &mut st.windows[slot];
    if s.handle != 0 {
        // SAFETY: the handle is a live window GLFW made, destroyed once: the slot forgets it here.
        unsafe { ffi::glfwDestroyWindow(s.ptr()) };
    }
    s.handle = 0;
    s.live = false;
    s.generation = s.generation.wrapping_add(1);
}

/// stzenginewindowfree: OK, or STALE.
pub fn window_free(id: i64) -> i32 {
    let mut st = state();
    let Some(slot) = slot_of(&st, id) else { return STALE };
    free_slot(&mut st, slot);
    OK
}

/// stzenginewindownativehandle: the HWND, as a number; 0 for no window.
pub fn native_handle(id: i64) -> i64 {
    let st = state();
    let Some(slot) = slot_of(&st, id) else { return 0 };
    let s = &st.windows[slot];
    if s.handle == 0 {
        return 0;
    }
    // SAFETY: the handle is a live GLFW window.
    let hwnd = unsafe { ffi::glfwGetWin32Window(s.ptr()) };
    i64::try_from(hwnd.expose_provenance()).unwrap_or(0)
}

/// stzenginewindownativedisplay: the X11 display on Linux; 0 everywhere else, this build's only platform being Windows.
pub fn native_display(id: i64) -> i64 {
    let st = state();
    let _ = slot_of(&st, id);
    0
}

/// stzenginewindowisopen: 1 while the window has not been asked to close.
pub fn is_open(id: i64) -> i32 {
    let st = state();
    let Some(slot) = slot_of(&st, id) else { return 0 };
    let s = &st.windows[slot];
    if s.handle == 0 {
        return 0;
    }
    // SAFETY: the handle is a live GLFW window.
    i32::from(unsafe { ffi::glfwWindowShouldClose(s.ptr()) } == 0)
}

/// stzenginewindowrequestclose: OK, or STALE.
pub fn request_close(id: i64) -> i32 {
    let st = state();
    let Some(slot) = slot_of(&st, id) else { return STALE };
    let s = &st.windows[slot];
    if s.handle == 0 {
        return STALE;
    }
    // SAFETY: the handle is a live GLFW window.
    unsafe { ffi::glfwSetWindowShouldClose(s.ptr(), ffi::GLFW_TRUE) };
    OK
}

/// stzenginewindowpoll: events pumped, and the input sampled into the slot; OK, or STALE.
pub fn poll(id: i64) -> i32 {
    let mut st = state();
    let Some(slot) = slot_of(&st, id) else { return STALE };
    if st.windows[slot].handle == 0 {
        return STALE;
    }
    let hnd = st.windows[slot].ptr();
    // SAFETY: GLFW is initialised (a live window exists); glfwPollEvents takes no arguments.
    unsafe { ffi::glfwPollEvents() };
    let s = &mut st.windows[slot];
    let prev_keys = s.keys;
    let prev_mouse = s.mouse_down;
    for k in 0..KEY_SLOTS {
        let key = c_int::try_from(k).unwrap_or(c_int::MAX);
        // SAFETY: hnd is a live GLFW window; a key GLFW does not know is answered as released, with an error.
        let down = unsafe { ffi::glfwGetKey(hnd, key) } == ffi::GLFW_PRESS;
        s.keys[k] = down;
        s.keys_pressed[k] = down && !prev_keys[k];
    }
    for b in 0..8 {
        let button = c_int::try_from(b).unwrap_or(c_int::MAX);
        // SAFETY: hnd is a live GLFW window and the button is 0..7.
        let down = unsafe { ffi::glfwGetMouseButton(hnd, button) } == ffi::GLFW_PRESS;
        s.mouse_down[b] = down;
        s.mouse_clicked[b] = down && !prev_mouse[b];
    }
    // SAFETY: hnd is a live GLFW window; the two outputs are this slot's fields.
    unsafe { ffi::glfwGetCursorPos(hnd, &mut s.mouse_x, &mut s.mouse_y) };
    let mut w: c_int = 0;
    let mut h: c_int = 0;
    // SAFETY: hnd is a live GLFW window; w and h are locals.
    unsafe { ffi::glfwGetFramebufferSize(hnd, &mut w, &mut h) };
    s.resized = w != s.width || h != s.height;
    s.width = w;
    s.height = h;
    // SAFETY: GLFW is initialised.
    let now = unsafe { ffi::glfwGetTime() };
    s.delta = now - s.last_time;
    s.last_time = now;
    s.frames += 1;
    OK
}

/// stzenginewindowwidth: the framebuffer width at the last poll (the size asked for before the first); -1 for no window.
pub fn width(id: i64) -> f64 {
    let st = state();
    slot_of(&st, id).map_or(-1.0, |s| f64::from(st.windows[s].width))
}

/// stzenginewindowheight: the framebuffer height at the last poll; -1 for no window.
pub fn height(id: i64) -> f64 {
    let st = state();
    slot_of(&st, id).map_or(-1.0, |s| f64::from(st.windows[s].height))
}

/// stzenginewindowwasresized: 1 when the last poll found another size.
pub fn was_resized(id: i64) -> i32 {
    let st = state();
    slot_of(&st, id).map_or(0, |s| i32::from(st.windows[s].resized))
}

/// stzenginewindowdeltatime: the seconds between the last two polls.
pub fn delta_time(id: i64) -> f64 {
    let st = state();
    slot_of(&st, id).map_or(0.0, |s| st.windows[s].delta)
}

/// stzenginewindowframecount: the polls so far.
pub fn frame_count(id: i64) -> i64 {
    let st = state();
    slot_of(&st, id).map_or(0, |s| i64::try_from(st.windows[s].frames).unwrap_or(i64::MAX))
}

fn key_index(key: i32, n: usize) -> Option<usize> {
    usize::try_from(key).ok().filter(|&k| k < n)
}

/// stzenginewindowkeydown: 1 when key (a GLFW key code, 0..511) was down at the last poll.
pub fn key_down(id: i64, key: i32) -> i32 {
    let st = state();
    let Some(s) = slot_of(&st, id) else { return 0 };
    key_index(key, KEY_SLOTS).map_or(0, |k| i32::from(st.windows[s].keys[k]))
}

/// stzenginewindowkeypressed: 1 when key went down between the last two polls.
pub fn key_pressed(id: i64, key: i32) -> i32 {
    let st = state();
    let Some(s) = slot_of(&st, id) else { return 0 };
    key_index(key, KEY_SLOTS).map_or(0, |k| i32::from(st.windows[s].keys_pressed[k]))
}

/// stzenginewindowmousex: the cursor's x at the last poll, in screen coordinates of the content area.
pub fn mouse_x(id: i64) -> f64 {
    let st = state();
    slot_of(&st, id).map_or(0.0, |s| st.windows[s].mouse_x)
}

/// stzenginewindowmousey: the cursor's y at the last poll.
pub fn mouse_y(id: i64) -> f64 {
    let st = state();
    slot_of(&st, id).map_or(0.0, |s| st.windows[s].mouse_y)
}

/// stzenginewindowmousedown: 1 when button (0..7) was down at the last poll.
pub fn mouse_down(id: i64, btn: i32) -> i32 {
    let st = state();
    let Some(s) = slot_of(&st, id) else { return 0 };
    key_index(btn, 8).map_or(0, |b| i32::from(st.windows[s].mouse_down[b]))
}

/// stzenginewindowmouseclicked: 1 when button went down between the last two polls.
pub fn mouse_clicked(id: i64, btn: i32) -> i32 {
    let st = state();
    let Some(s) = slot_of(&st, id) else { return 0 };
    key_index(btn, 8).map_or(0, |b| i32::from(st.windows[s].mouse_clicked[b]))
}

/// stzenginewindowsetsize: the window resized from code, seen at the next poll; OK, STALE or BAD_ARG.
pub fn set_size(id: i64, w: i32, h: i32) -> i32 {
    let st = state();
    let Some(slot) = slot_of(&st, id) else { return STALE };
    if w < 1 || h < 1 {
        return BAD_ARG;
    }
    let s = &st.windows[slot];
    if s.handle == 0 {
        return STALE;
    }
    // SAFETY: the handle is a live GLFW window.
    unsafe { ffi::glfwSetWindowSize(s.ptr(), w, h) };
    OK
}

/// stzenginewindowsettitle: OK, or STALE.
pub fn set_title(id: i64, title: &[u8]) -> i32 {
    let st = state();
    let Some(slot) = slot_of(&st, id) else { return STALE };
    let s = &st.windows[slot];
    if s.handle == 0 {
        return STALE;
    }
    let z = c_string(title);
    // SAFETY: the handle is a live GLFW window; z is NUL-terminated and alive for the call.
    unsafe { ffi::glfwSetWindowTitle(s.ptr(), z.as_ptr().cast()) };
    OK
}

/// stzenginewindowshutdown: every window freed and GLFW terminated; answers 1.
pub fn shutdown() -> i32 {
    let mut st = state();
    for slot in 0..st.windows.len() {
        if st.windows[slot].live {
            free_slot(&mut st, slot);
        }
    }
    if st.glfw_ready {
        // SAFETY: GLFW is initialised and every window it made is destroyed above.
        unsafe { ffi::glfwTerminate() };
        st.glfw_ready = false;
    }
    1
}
