//! The natives of the group written by hand: three answer a LIST (run_xt and run_argv: [ stdout, exit code, stderr
//! ]; env_list: the "KEY=VALUE" texts), and read_stdout_available answers a text OR a number. stz_seam answers one
//! kind per native, so these read their arguments through `stz_seam::call` like a generated native -- the count
//! checked, a refusal naming the native -- and a list is built after, through the host's own list callbacks (haro
//! vm/src/native.zig, HostApi), as the sequence group does. When the seam gains list answers, three of these become
//! declarations in seam.decl.

use crate::system;
use std::ffi::c_int;
use stz_seam::{Answer, RppVal, TAG_LIST, call, host};

/// One item of a list answer.
enum Item {
    Text(Vec<u8>),
    Num(f64),
}

/// An exit code as the double a list item holds: exact for every code a system gives (32 bits).
fn num(c: i64) -> f64 {
    if let Ok(x) = i32::try_from(c) {
        f64::from(x)
    } else if let Ok(x) = u32::try_from(c) {
        f64::from(x)
    } else {
        f64::NAN
    }
}

/// Writes a list of these items into `out`, which holds a finished answer; leaves it as it is when the host cannot
/// make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, items: &[Item]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for it in items {
        match it {
            Item::Text(t) => {
                let Ok(n) = u32::try_from(t.len()) else { continue };
                // SAFETY: list_push_str is Haro's, given the list it just made and n bytes it copies.
                unsafe { (h.list_push_str)(list, t.as_ptr(), n) };
            }
            // SAFETY: list_push_num is Haro's, given the list it just made.
            Item::Num(x) => unsafe { (h.list_push_num)(list, *x) },
        }
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn list_native(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&stz_seam::Args) -> Result<Vec<Item>, stz_seam::Refusal>,
) -> c_int {
    let mut items: Vec<Item> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = body(a)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_list(out, &items) };
    }
    rc
}

fn triple(r: system::Run) -> Vec<Item> {
    vec![Item::Text(r.out), Item::Num(num(r.code)), Item::Text(r.err)]
}

/// stzenginesystemrunxt(cCommand): [ stdout, exit code, stderr ] of one run through the shell.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn run_xt(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginesystemrunxt", args, argc, out, |a| {
            a.expect(1)?;
            Ok(triple(system::run_xt(a.bytes(1)?)))
        })
    }
}

/// stzenginesystemrunargv(cPacked): [ stdout, exit code, stderr ] of one run from an argument list, no shell.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn run_argv(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginesystemrunargv", args, argc, out, |a| {
            a.expect(1)?;
            Ok(triple(system::run_argv(a.bytes(1)?)))
        })
    }
}

/// stzenginesystemenvlist(): the whole environment, "KEY=VALUE" each.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn env_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginesystemenvlist", args, argc, out, |a| {
            a.expect(0)?;
            Ok(system::env_list().into_iter().map(Item::Text).collect())
        })
    }
}

/// stzengineprocessreadstdoutavailable(hProcess): the bytes waiting, or a NUMBER -- 0 nothing yet, -2 the stream
/// ended, -1 an error or the null handle.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn read_stdout_available(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzengineprocessreadstdoutavailable", args, argc, out, |a| {
            a.expect(1)?;
            Ok(match system::read_stdout_available(a.nullable::<system::Process>(1)?) {
                system::Avail::Bytes(b) => Answer::Text(b),
                system::Avail::Code(n) => Answer::Int(n),
            })
        })
    }
}
