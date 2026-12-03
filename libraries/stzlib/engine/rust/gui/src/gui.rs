//! The 33 names of the gui group: engine/src/gui.zig (the C ABI of stz_rmlui.cpp, declared and wrapped) and
//! engine/src/ring_bridge_gui.zig (what each name reads and answers), stzlib 9f08c4dec, in one file.
//!
//! RmlUi and the house's C ABI over it (cpp/stz_rmlui.cpp) are C++ and stay C++: this crate compiles the same files
//! the Zig build compiles, so every layout, every vertex and every event comes from the same code in both libraries.
//! What is Rust is what the Zig was: the declarations, the thin wrappers, and the bridge's reading of arguments and
//! building of answers.
//!
//! The library never opens a window and never paints: it lays a document out and hands back a DISPLAY LIST
//! (triangles with straight-alpha colours, and text commands), which the graphics plane draws.
//!
//! Statuses, from stz_rmlui.cpp: 0 OK, 1 RmlUi did not initialise, 2 STALE (a dead context, or no document), 3
//! BAD_ARG (or an exception caught at the C ABI), 4 not found (no such element, or a document that did not parse), 5
//! refused by RmlUi (a property it does not take, an element that cannot take focus), 6 focus did not move.
//!
//! Divergences from the Zig, each where the Zig stops the host or answers part of what it was given:
//! * a text or byte count past a C int (`@intCast` in gui.zig stops the host) is refused, naming the native;
//! * a name with a zero byte inside it (an element id, a property, a value, a family, a text to set) is refused: the
//!   Zig's `dupeZ` hands C++ the bytes before the zero only, so it looks up or sets something other than what it was
//!   given, and says nothing;
//! * the C++ library's state is reached one caller at a time, through one lock (the Zig has none: its callers were
//!   one thread, which the lock keeps true).

use std::ffi::{CStr, CString, c_char, c_int, c_uint};
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::f32_of;
use stz_seam::Item;

pub const OK: i32 = 0;
pub const STALE: i32 = 2;
pub const BAD_ARG: i32 = 3;

// SAFETY (every call below): these are the C ABI of cpp/stz_rmlui.cpp, compiled into this library by build.rs, with
// the signatures that file defines (STZ_API = extern "C"); each catches its own exceptions, so none unwinds into Rust.
unsafe extern "C" {
    fn stz_gui_init() -> c_int;
    fn stz_gui_shutdown();
    fn stz_gui_context_new(w: c_int, h: c_int) -> i64;
    fn stz_gui_context_free(id: i64) -> c_int;
    fn stz_gui_context_resize(id: i64, w: c_int, h: c_int) -> c_int;
    fn stz_gui_load_rml(id: i64, rml: *const c_char, len: c_int) -> c_int;
    fn stz_gui_update(id: i64) -> c_int;
    fn stz_gui_render(id: i64) -> c_int;
    fn stz_gui_verts(out_len: *mut c_int) -> *const f32;
    fn stz_gui_indices(out_len: *mut c_int) -> *const c_uint;
    fn stz_gui_counters(out12: *mut c_int);
    fn stz_gui_font_register(family: *const c_char, bytes: *const u8, len: c_int) -> i64;
    fn stz_gui_font_count() -> c_int;
    fn stz_gui_text_count() -> c_int;
    fn stz_gui_text_at(
        i: c_int,
        font: *mut i64,
        size: *mut f32,
        x: *mut f32,
        y: *mut f32,
        colour: *mut c_uint,
        bytes: *mut *const c_char,
        len: *mut c_int,
    ) -> c_int;
    fn stz_gui_element_box(id: i64, elem: *const c_char, out4: *mut f32) -> c_int;
    fn stz_gui_set_text(id: i64, elem: *const c_char, text: *const c_char) -> c_int;
    fn stz_gui_set_style(id: i64, elem: *const c_char, prop: *const c_char, value: *const c_char) -> c_int;
    fn stz_gui_last_error() -> *const c_char;
    fn stz_gui_set_time(seconds: f64);
    fn stz_gui_set_input_source(source: c_int);
    fn stz_gui_pointer_move(id: i64, x: f32, y: f32, mods: c_int) -> c_int;
    fn stz_gui_pointer_button(id: i64, button: c_int, down: c_int, mods: c_int) -> c_int;
    fn stz_gui_pointer_leave(id: i64) -> c_int;
    fn stz_gui_key(id: i64, key: c_int, down: c_int, mods: c_int) -> c_int;
    fn stz_gui_text_input(id: i64, utf8: *const c_char, len: c_int) -> c_int;
    fn stz_gui_focus(id: i64, elem: *const c_char) -> c_int;
    fn stz_gui_focused(id: i64) -> *const c_char;
    fn stz_gui_focus_move(id: i64, dir: c_int) -> c_int;
    fn stz_gui_element_at(id: i64, x: f32, y: f32) -> *const c_char;
    fn stz_gui_event_count() -> c_int;
    fn stz_gui_events_dropped() -> c_int;
    fn stz_gui_events_clear();
    fn stz_gui_event_at(
        i: c_int,
        kind: *mut c_int,
        source: *mut c_int,
        x: *mut f32,
        y: *mut f32,
        button: *mut c_int,
        key: *mut c_int,
        mods: *mut c_int,
        target: *mut *const c_char,
        target_len: *mut c_int,
    ) -> c_int;
}

/// RmlUi's state, its display list and the text the C ABI answers through a pointer (valid until the next call) are
/// the C++ library's globals: one caller at a time, and every answer copied before the lock is let go.
static GUI: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    GUI.lock().unwrap_or_else(|p| p.into_inner())
}

/// A count of bytes as the C int the C ABI takes; refused past it, where gui.zig's `@intCast` stops the host.
fn c_len(n: usize, what: &str) -> Result<c_int, String> {
    c_int::try_from(n).map_err(|_| format!("the {what} is {n} bytes, past the {} a C int counts", c_int::MAX))
}

/// A name for a C string; refused when it holds a zero byte, which would end it early.
fn c_name(b: &[u8], what: &str) -> Result<CString, String> {
    CString::new(b).map_err(|e| {
        format!(
            "the {what} holds a zero byte at byte {}, where a C string would end it",
            e.nul_position() + 1
        )
    })
}

/// The bytes of a C string the library answered, copied; nothing for a null pointer.
///
/// # Safety
/// `p` is null or a zero-ended string the C ABI answered, read under the lock before any other call.
unsafe fn copied(p: *const c_char) -> Vec<u8> {
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: a zero-ended string, as this function's contract says.
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

/// `n` items at `p` copied, as gui.zig's `p[0..n]`; nothing for a null pointer or a count of 0 or less.
///
/// # Safety
/// `p` is null or points at `n` items the C ABI answered, read under the lock before any other call.
unsafe fn copied_items<T: Copy>(p: *const T, n: c_int) -> Vec<T> {
    let Ok(len) = usize::try_from(n) else { return Vec::new() };
    if p.is_null() || len == 0 {
        return Vec::new();
    }
    // SAFETY: `len` items at `p`, as this function's contract says.
    unsafe { std::slice::from_raw_parts(p, len) }.to_vec()
}

// ---- lifecycle ------------------------------------------------------------------------------------------------------

/// stzengineguiinit: RmlUi's start, once (0 OK, also when already started; 1 when RmlUi refuses; 2 on an exception).
pub fn init() -> i32 {
    let _g = lock();
    // SAFETY: the C ABI (see the block above).
    unsafe { stz_gui_init() }
}

/// stzengineguiisavailable: 1 when the library is here and RmlUi starts (it starts it), else 0.
pub fn is_available() -> i32 {
    if init() == OK { 1 } else { 0 }
}

/// stzengineguishutdown: every context closed and RmlUi stopped; answers 0.
pub fn shutdown() {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_shutdown() }
}

/// stzengineguicontextnew(nW, nH): a context of that size in pixels (1 to 16384 each), RmlUi started first; its
/// number, (generation << 32) | (slot + 1), or 0 when refused.
pub fn context_new(w: i32, h: i32) -> i64 {
    if init() != OK {
        return 0;
    }
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_context_new(w, h) }
}

pub fn context_free(id: i64) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_context_free(id) }
}

pub fn context_resize(id: i64, w: i32, h: i32) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_context_resize(id, w, h) }
}

/// stzengineguiloadrml(hCtx, cRml): the document parsed and shown (0), or 2 STALE, 3 BAD_ARG (an empty text), 4 when
/// RmlUi does not parse it (lasterror says why).
pub fn load_rml(id: i64, rml: &[u8]) -> Result<i32, String> {
    if rml.is_empty() {
        return Ok(BAD_ARG);
    }
    let len = c_len(rml.len(), "document")?;
    let _g = lock();
    // SAFETY: the C ABI; `rml` is `len` bytes, read during the call only.
    Ok(unsafe { stz_gui_load_rml(id, rml.as_ptr().cast::<c_char>(), len) })
}

pub fn update(id: i64) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_update(id) }
}

pub fn render(id: i64) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_render(id) }
}

// ---- the display list -----------------------------------------------------------------------------------------------

/// stzengineguiverts: the last render's vertices, one flat list, six numbers each -- x, y in pixels, then red, green,
/// blue, alpha 0..255, straight (not premultiplied) alpha: the shape stzCanvas.AddMesh takes.
pub fn verts() -> Vec<f64> {
    let _g = lock();
    let mut n: c_int = 0;
    // SAFETY: the C ABI; the pointer it answers holds `n` floats until the next render, copied here under the lock.
    let v = unsafe { copied_items(stz_gui_verts(&raw mut n), n) };
    v.into_iter().map(f64::from).collect()
}

/// stzengineguiindices: the last render's triangles, three 0-based vertex indices each, one flat list.
pub fn indices() -> Vec<u32> {
    let _g = lock();
    let mut n: c_int = 0;
    // SAFETY: as verts.
    unsafe { copied_items(stz_gui_indices(&raw mut n), n) }
}

/// stzengineguicounters: the twelve counts of stz_rmlui.cpp -- draws, dropped textured draws, ignored scissors,
/// width calls, generate calls, keyboard activations, width-cache hits, shape calls, marker compiles, text renders,
/// emit drops, releases.
pub fn counters() -> Vec<i32> {
    let _g = lock();
    let mut out: [c_int; 12] = [0; 12];
    // SAFETY: the C ABI writes twelve ints, the length of `out`.
    unsafe { stz_gui_counters(out.as_mut_ptr()) };
    out.to_vec()
}

/// stzengineguitexts: the text commands of the last render, each [font, size, x, y, colour, text] -- font this
/// library's font number, size pixels, (x, y) the baseline's origin in pixels, colour 0xRRGGBBAA straight alpha.
pub fn texts() -> Vec<Item> {
    let _g = lock();
    let mut out = Vec::new();
    // SAFETY: the C ABI.
    let n = unsafe { stz_gui_text_count() };
    let mut i: c_int = 0;
    while i < n {
        let (mut font, mut size, mut x, mut y): (i64, f32, f32, f32) = (0, 0.0, 0.0, 0.0);
        let (mut colour, mut len): (c_uint, c_int) = (0, 0);
        let mut bytes: *const c_char = std::ptr::null();
        // SAFETY: the C ABI writes each out-pointer, all valid locals.
        let st = unsafe {
            stz_gui_text_at(i, &raw mut font, &raw mut size, &raw mut x, &raw mut y, &raw mut colour, &raw mut bytes, &raw mut len)
        };
        if st == 0 && len >= 0 {
            // SAFETY: the command's `len` bytes, valid until the next render, copied under the lock.
            let text = unsafe { copied_items(bytes.cast::<u8>(), len) };
            out.push(Item::List(vec![
                Item::Int(font),
                Item::Num(f64::from(size)),
                Item::Num(f64::from(x)),
                Item::Num(f64::from(y)),
                Item::Int(i64::from(colour)),
                Item::Text(text),
            ]));
        }
        i += 1;
    }
    out
}

// ---- elements -------------------------------------------------------------------------------------------------------

/// stzengineguielementbox(hCtx, cId): the element's border box [x, y, w, h] in context pixels, or [] when there is
/// no such element, context or document.
pub fn element_box(id: i64, name: &[u8]) -> Result<Vec<f64>, String> {
    let z = c_name(name, "element id")?;
    let _g = lock();
    let mut b = [0f32; 4];
    // SAFETY: the C ABI; `z` is zero-ended and `b` holds the four floats it writes.
    let st = unsafe { stz_gui_element_box(id, z.as_ptr(), b.as_mut_ptr()) };
    if st == OK { Ok(b.iter().map(|&v| f64::from(v)).collect()) } else { Ok(Vec::new()) }
}

/// stzengineguisettext(hCtx, cId, cText): 0, 2 STALE or no document, 4 no such element.
pub fn set_text(id: i64, elem: &[u8], text: &[u8]) -> Result<i32, String> {
    let e = c_name(elem, "element id")?;
    let t = c_name(text, "text")?;
    let _g = lock();
    // SAFETY: the C ABI; both zero-ended.
    Ok(unsafe { stz_gui_set_text(id, e.as_ptr(), t.as_ptr()) })
}

/// stzengineguisetstyle(hCtx, cId, cProperty, cValue): 0, 2, 4, or 5 when RmlUi refuses the property; an empty value
/// removes the property.
pub fn set_style(id: i64, elem: &[u8], prop: &[u8], value: &[u8]) -> Result<i32, String> {
    let e = c_name(elem, "element id")?;
    let p = c_name(prop, "property")?;
    let v = c_name(value, "value")?;
    let _g = lock();
    // SAFETY: the C ABI; all three zero-ended.
    Ok(unsafe { stz_gui_set_style(id, e.as_ptr(), p.as_ptr(), v.as_ptr()) })
}

/// stzengineguilasterror: RmlUi's warnings and errors since the last document load, joined by "; ".
pub fn last_error() -> Vec<u8> {
    let _g = lock();
    // SAFETY: the C ABI answers its own string, copied under the lock.
    unsafe { copied(stz_gui_last_error()) }
}

// ---- fonts ----------------------------------------------------------------------------------------------------------

/// stzengineguifontregister(cFamily, cBytes): the family a document's font-family names, bound to TTF/OTF bytes;
/// this library's font number, or 0 when refused (no bytes, RmlUi not started, a file it does not read). A family
/// registered again keeps its first font.
pub fn font_register(family: &[u8], bytes: &[u8]) -> Result<i64, String> {
    let z = c_name(family, "family")?;
    if bytes.is_empty() {
        return Ok(0);
    }
    let len = c_len(bytes.len(), "font")?;
    let _g = lock();
    // SAFETY: the C ABI; `z` zero-ended, `bytes` `len` bytes (copied by the library before it returns).
    Ok(unsafe { stz_gui_font_register(z.as_ptr(), bytes.as_ptr(), len) })
}

pub fn font_count() -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_font_count() }
}

pub fn set_time(seconds: f64) {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_set_time(seconds) }
}

// ---- input ----------------------------------------------------------------------------------------------------------

/// stzengineguipointermove(hCtx, nX, nY, nMods): x and y in panel pixels (crossed as f32, then cut to whole pixels by
/// the C++), mods 1 ctrl, 2 shift, 4 alt.
pub fn pointer_move(id: i64, x: f64, y: f64, mods: i32) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_pointer_move(id, f32_of(x), f32_of(y), mods) }
}

/// stzengineguipointerbutton(hCtx, nButton, bDown, nMods): down is any number other than 0.
pub fn pointer_button(id: i64, button: i32, down: f64, mods: i32) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_pointer_button(id, button, if down != 0.0 { 1 } else { 0 }, mods) }
}

pub fn pointer_leave(id: i64) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_pointer_leave(id) }
}

/// stzengineguikey(hCtx, nKey, bDown, nMods): nKey an RmlUi key identifier; down is any number other than 0.
pub fn key(id: i64, k: i32, down: f64, mods: i32) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_key(id, k, if down != 0.0 { 1 } else { 0 }, mods) }
}

/// stzengineguitextinput(hCtx, cUtf8): typed text to the focused element; 3 BAD_ARG for an empty text.
pub fn text_input(id: i64, utf8: &[u8]) -> Result<i32, String> {
    if utf8.is_empty() {
        return Ok(BAD_ARG);
    }
    let len = c_len(utf8.len(), "text")?;
    let _g = lock();
    // SAFETY: the C ABI; `utf8` is `len` bytes, read during the call only.
    Ok(unsafe { stz_gui_text_input(id, utf8.as_ptr().cast::<c_char>(), len) })
}

/// stzengineguisetinputsource(nSource): the source the next events are stamped with (0 pointer, 1 keyboard, 2 gamepad,
/// 3 synthetic, 4 assistive); answers 0.
pub fn set_input_source(source: i32) {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_set_input_source(source) }
}

/// stzengineguifocus(hCtx, cId): 0, 2, 4, or 5 when the element cannot take focus; an empty id blurs.
pub fn focus(id: i64, elem: &[u8]) -> Result<i32, String> {
    let z = c_name(elem, "element id")?;
    let _g = lock();
    // SAFETY: the C ABI; `z` zero-ended.
    Ok(unsafe { stz_gui_focus(id, z.as_ptr()) })
}

/// stzengineguifocused(hCtx): the focused element's id, "" when none.
pub fn focused(id: i64) -> Vec<u8> {
    let _g = lock();
    // SAFETY: the C ABI answers its own string, copied under the lock.
    unsafe { copied(stz_gui_focused(id)) }
}

/// stzengineguifocusmove(hCtx, nDir): 0 next, 1 previous, 2..5 up, down, left, right; 0 when focus moved, 6 when it
/// did not, 3 for another direction.
pub fn focus_move(id: i64, dir: i32) -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_focus_move(id, dir) }
}

/// stzengineguielementat(hCtx, nX, nY): the id of the element under the point, "" when it has none.
pub fn element_at(id: i64, x: f64, y: f64) -> Vec<u8> {
    let _g = lock();
    // SAFETY: the C ABI answers its own string, copied under the lock.
    unsafe { copied(stz_gui_element_at(id, f32_of(x), f32_of(y))) }
}

/// stzengineguievents: the events recorded since the last clear, each [kind, source, x, y, button, key, mods,
/// target] -- kind 1 click, 2 pointer down, 3 pointer up, 4 pointer enter, 5 pointer leave, 6 focus, 7 blur, 8 key
/// down, 9 text; target the element's id. Drained by the caller, never dispatched.
pub fn events() -> Vec<Item> {
    let _g = lock();
    let mut out = Vec::new();
    // SAFETY: the C ABI.
    let n = unsafe { stz_gui_event_count() };
    let mut i: c_int = 0;
    while i < n {
        let (mut kind, mut source, mut button, mut k, mut mods, mut tlen): (c_int, c_int, c_int, c_int, c_int, c_int) = (0, 0, 0, 0, 0, 0);
        let (mut x, mut y) = (0f32, 0f32);
        let mut target: *const c_char = std::ptr::null();
        // SAFETY: the C ABI writes each out-pointer, all valid locals.
        let st = unsafe {
            stz_gui_event_at(
                i,
                &raw mut kind,
                &raw mut source,
                &raw mut x,
                &raw mut y,
                &raw mut button,
                &raw mut k,
                &raw mut mods,
                &raw mut target,
                &raw mut tlen,
            )
        };
        if st == 0 && tlen >= 0 {
            // SAFETY: the event's `tlen` bytes, valid until the events are cleared, copied under the lock.
            let t = unsafe { copied_items(target.cast::<u8>(), tlen) };
            out.push(Item::List(vec![
                Item::Int(i64::from(kind)),
                Item::Int(i64::from(source)),
                Item::Num(f64::from(x)),
                Item::Num(f64::from(y)),
                Item::Int(i64::from(button)),
                Item::Int(i64::from(k)),
                Item::Int(i64::from(mods)),
                Item::Text(t),
            ]));
        }
        i += 1;
    }
    out
}

/// stzengineguieventsclear: the recorded events and the dropped count cleared; answers 0.
pub fn events_clear() {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_events_clear() }
}

/// stzengineguieventsdropped: the events not recorded since the last clear (the record holds 4096).
pub fn events_dropped() -> i32 {
    let _g = lock();
    // SAFETY: the C ABI.
    unsafe { stz_gui_events_dropped() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_a_zero_byte_is_refused() {
        assert!(c_name(b"box", "element id").is_ok());
        let e = c_name(b"bo\0x", "element id").unwrap_err();
        assert!(e.contains("zero byte at byte 3"), "{e}");
    }

    #[test]
    fn a_length_past_a_c_int_is_refused() {
        assert_eq!(c_len(5, "text"), Ok(5));
        assert!(c_len(usize::try_from(c_int::MAX).unwrap() + 1, "text").is_err());
    }

    #[test]
    fn copies_answer_nothing_for_null_or_no_count() {
        // SAFETY: null pointers, never read.
        unsafe {
            assert!(copied(std::ptr::null()).is_empty());
            assert!(copied_items::<f32>(std::ptr::null(), 4).is_empty());
            let v = [1.5f32, 2.0];
            assert!(copied_items(v.as_ptr(), 0).is_empty());
            assert!(copied_items(v.as_ptr(), -1).is_empty());
            assert_eq!(copied_items(v.as_ptr(), 2), vec![1.5, 2.0]);
        }
    }
}
