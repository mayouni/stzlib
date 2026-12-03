//! The consumer half of the engine door (SECURITY-R18b, R18c), ported from `engine/src/seclog_door.zig` at stzlib
//! 9f08c4dec (this file is stz_http's port of it, taken whole, NEURAL-SPLIT-01 part A0): every run of a model writes its
//! `model.run` fact, and every run and every load first asks the shut list (ledger.rs).
//!
//! The process ledger and the shut list live in stz_seclog -- a library with its own state, reachable only through its
//! exported C functions `stz_seclog_door_fact` and `stz_seclog_door_shut_query`. They are looked for once: in the
//! stz_seclog already loaded in the process, or else in the stz_seclog.dll of the folder this library was loaded from.
//! Nothing here can turn the door off. Where the door is not wired (every system but Windows, as in Zig) a fact is
//! counted as missed, and a shut-list question as unknown, so each gap is a number, not a silence.
//!
//! Difference from the Zig column, recorded in the batch report: the module and its folder are found through the
//! system's wide-character calls, whatever the path's length (seclog_door.zig reads the path through the ANSI calls
//! into a buffer of 992 bytes, and finds no stz_seclog beside a library whose path is longer).

use std::sync::{Mutex, MutexGuard};

/// stz_seclog's exported door: kind, actor, subject, origin and what, each as a pointer and a length; 1 when the
/// record was written (ring_bridge_seclog.zig, stz_seclog_door_fact).
type DoorFn =
    unsafe extern "C" fn(*const u8, usize, *const u8, usize, *const u8, usize, *const u8, usize, *const u8, usize) -> i32;

/// stz_seclog's shut-list query: kind and name, then a buffer and its room; the advisory's length, or -1 when the door
/// is open (ring_bridge_seclog.zig, stz_seclog_door_shut_query).
type ShutFn = unsafe extern "C" fn(*const u8, usize, *const u8, usize, *mut u8, usize) -> i32;

/// seclog_door.zig's file-level `door`, `shut_fn`, `looked`, `shut_unknown`, `missed` and `written`.
struct Door {
    door: Option<DoorFn>,
    shut: Option<ShutFn>,
    looked: bool,
    shut_unknown: u64,
    missed: u64,
    written: u64,
}

static DOOR: Mutex<Door> =
    Mutex::new(Door { door: None, shut: None, looked: false, shut_unknown: 0, missed: 0, written: 0 });

fn state() -> MutexGuard<'static, Door> {
    DOOR.lock().unwrap_or_else(|p| p.into_inner())
}

/// Looks for the two functions on the first call only.
fn find(d: &mut Door) {
    if d.looked {
        return;
    }
    d.looked = true;
    let (door, shut) = lookup();
    d.door = door;
    d.shut = shut;
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    pub type Hmodule = *mut c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetModuleHandleW(name: *const u16) -> Hmodule;
        pub fn GetModuleHandleExW(flags: u32, address: *const c_void, module: *mut Hmodule) -> i32;
        pub fn GetModuleFileNameW(module: Hmodule, filename: *mut u16, size: u32) -> u32;
        pub fn LoadLibraryW(name: *const u16) -> Hmodule;
        pub fn GetProcAddress(module: Hmodule, name: *const u8) -> *const c_void;
    }

    pub const FROM_ADDRESS: u32 = 0x4;
    pub const UNCHANGED_REFCOUNT: u32 = 0x2;
}

/// A byte inside this library's image: the address the system is asked which module holds.
#[cfg(windows)]
static ANCHOR: u8 = 0;

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// stz_seclog.dll from the folder this library was loaded from, or null.
#[cfg(windows)]
fn load_beside() -> win::Hmodule {
    let null = std::ptr::null_mut();
    let mut me: win::Hmodule = null;
    // SAFETY: the address is ANCHOR's, inside this library; `me` is written by the call, and the library's count of
    // references is left as it is.
    let ok = unsafe {
        win::GetModuleHandleExW(win::FROM_ADDRESS | win::UNCHANGED_REFCOUNT, std::ptr::addr_of!(ANCHOR).cast(), &mut me)
    };
    if ok == 0 || me.is_null() {
        return null;
    }
    let mut buf: Vec<u16> = vec![0; 260];
    let len = loop {
        let Ok(cap) = u32::try_from(buf.len()) else { return null };
        // SAFETY: buf has `cap` units of room, owned for the call.
        let n = unsafe { win::GetModuleFileNameW(me, buf.as_mut_ptr(), cap) };
        let Ok(n) = usize::try_from(n) else { return null };
        if n == 0 {
            return null;
        }
        if n < buf.len() {
            break n;
        }
        // the path filled the buffer, so it may be cut: ask again with twice the room (a path is at most 32,767 units)
        if buf.len() >= 65_536 {
            return null;
        }
        let twice = buf.len() * 2;
        buf.resize(twice, 0);
    };
    buf.truncate(len);
    let Some(cut) = buf.iter().rposition(|&c| c == u16::from(b'\\') || c == u16::from(b'/')) else { return null };
    buf.truncate(cut + 1);
    buf.extend("stz_seclog.dll".encode_utf16());
    buf.push(0);
    // SAFETY: buf is a NUL-terminated wide path.
    unsafe { win::LoadLibraryW(buf.as_ptr()) }
}

#[cfg(windows)]
fn lookup() -> (Option<DoorFn>, Option<ShutFn>) {
    let name = wide("stz_seclog.dll");
    // SAFETY: name is a NUL-terminated wide text that lives for the call.
    let mut m = unsafe { win::GetModuleHandleW(name.as_ptr()) };
    if m.is_null() {
        m = load_beside();
    }
    if m.is_null() {
        return (None, None);
    }
    // SAFETY: m is a loaded module; the names are NUL-terminated.
    let q = unsafe { win::GetProcAddress(m, c"stz_seclog_door_shut_query".as_ptr().cast()) };
    // SAFETY: as above
    let f = unsafe { win::GetProcAddress(m, c"stz_seclog_door_fact".as_ptr().cast()) };
    // SAFETY: stz_seclog exports both with exactly these signatures and the C calling convention
    // (ring_bridge_seclog.zig); a function's address and a function pointer have the same size.
    let shut = if q.is_null() { None } else { Some(unsafe { std::mem::transmute::<*const std::ffi::c_void, ShutFn>(q) }) };
    // SAFETY: as above
    let door = if f.is_null() { None } else { Some(unsafe { std::mem::transmute::<*const std::ffi::c_void, DoorFn>(f) }) };
    (door, shut)
}

#[cfg(not(windows))]
fn lookup() -> (Option<DoorFn>, Option<ShutFn>) {
    (None, None)
}

/// The advisory that shut the door of this kind to this name, or None when it is open. When the shut list cannot be
/// reached the answer is None and the miss is counted (shut_unknown_count).
pub fn is_shut(kind: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    let mut d = state();
    find(&mut d);
    let Some(q) = d.shut else {
        d.shut_unknown += 1;
        return None;
    };
    let mut out = vec![0u8; 256];
    // SAFETY: q is stz_seclog_door_shut_query; kind and name are lent for the call, out has out.len() bytes of room.
    let n = unsafe { q(kind.as_ptr(), kind.len(), name.as_ptr(), name.len(), out.as_mut_ptr(), out.len()) };
    let n = usize::try_from(n).ok()?;
    out.truncate(n.min(out.len()));
    Some(out)
}

/// Shut-list questions that could not reach the list -- 0 is the only right answer.
pub fn shut_unknown_count() -> u64 {
    state().shut_unknown
}

/// Writes one observed fact to the process ledger, which stz_seclog opens if none is open. True when written.
pub fn record_fact(kind: &[u8], actor: &[u8], subject: &[u8], origin: &[u8], what: &[u8]) -> bool {
    let mut d = state();
    find(&mut d);
    let Some(f) = d.door else {
        d.missed += 1;
        return false;
    };
    // SAFETY: f is stz_seclog_door_fact; each text is a pointer and its length, lent for the call and read only.
    let r = unsafe {
        f(
            kind.as_ptr(),
            kind.len(),
            actor.as_ptr(),
            actor.len(),
            subject.as_ptr(),
            subject.len(),
            origin.as_ptr(),
            origin.len(),
            what.as_ptr(),
            what.len(),
        )
    };
    if r != 1 {
        d.missed += 1;
        return false;
    }
    d.written += 1;
    true
}

/// Facts that could not be written -- 0 is the only right answer.
pub fn missed_count() -> u64 {
    state().missed
}

/// Facts written.
pub fn written_count() -> u64 {
    state().written
}
