//! The natives of the group written by hand: the ones ring_bridge_ws.zig reads with paracount (serverlisten takes 2 to
//! 4 arguments, pattern 1 or 2, echostart 1 to 4) and the one that reads a list (bytesfromlist). Each reads its
//! arguments through stz_seam like a generated one.

use crate::{echo, server, ws};
use std::ffi::c_int;
use stz_seam::{IntoAnswer, RppVal, call, store_optional};

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn server_listen(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginewsserverlisten", args, argc, out, |a| {
            let n = a.count();
            if !(2..=4).contains(&n) {
                return Err(a.refuse(format!("takes 2 to 4 arguments, and {n} were given")));
            }
            let host = a.bytes(1)?;
            let port = a.u16(2)?;
            let cert: &[u8] = if n >= 3 { a.bytes(3)? } else { b"" };
            let key: &[u8] = if n >= 4 { a.bytes(4)? } else { b"" };
            store_optional(server::listen(host, port, cert, key), a)
        })
    }
}

/// The largest pattern the bridge makes: 256 MiB.
const PATTERN_CAP: u64 = 256 * 1024 * 1024;

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pattern(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginewspattern", args, argc, out, |a| {
            let n = a.count();
            if !(1..=2).contains(&n) {
                return Err(a.refuse(format!("takes 1 or 2 arguments, and {n} were given")));
            }
            let len = usize::try_from(a.u64(1)?.min(PATTERN_CAP)).unwrap_or(0);
            let seed = if n >= 2 { a.u32(2)? } else { 1 };
            ws::pattern(len, seed).into_answer(a)
        })
    }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn echo_start(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginewsechostart", args, argc, out, |a| {
            let n = a.count();
            if !(1..=4).contains(&n) {
                return Err(a.refuse(format!("takes 1 to 4 arguments, and {n} were given")));
            }
            let port = a.u16(1)?;
            let use_tls = if n >= 2 { a.i32(2)? } else { 0 };
            let cert: &[u8] = if n >= 3 { a.bytes(3)? } else { b"" };
            let key: &[u8] = if n >= 4 { a.bytes(4)? } else { b"" };
            echo::start(port, use_tls, cert, key).into_answer(a)
        })
    }
}

fn kind(tag: u32) -> &'static str {
    match tag {
        stz_seam::TAG_NIL => "nothing",
        stz_seam::TAG_INT | stz_seam::TAG_NUM => "a number",
        stz_seam::TAG_STR => "a text",
        stz_seam::TAG_HANDLE => "a handle",
        stz_seam::TAG_OBJ => "an object",
        _ => "a value of an unknown kind",
    }
}

/// A list of numbers 0..255 as a byte string, in one call. An item that is not a whole number from 0 to 255 is
/// refused (ring_bridge_ws.zig reads it as 0, and truncates a fraction).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn bytes_from_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: Haro passes argc values at args; the first is read only when there is one.
    let first: Option<RppVal> = if argc >= 1 && !args.is_null() { Some(unsafe { *args }) } else { None };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginewsbytesfromlist", args, argc, out, |a| {
            a.expect(1)?;
            let Some(v) = first else { return Err(a.refuse(String::from("argument 1 is missing"))) };
            if v.tag != stz_seam::TAG_LIST {
                return Err(a.refuse(format!("argument 1 is {} where a list is wanted", kind(v.tag))));
            }
            let h = stz_seam::host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
            let addr = usize::try_from(v.bits).map_err(|_| a.refuse(String::from("argument 1 is no list")))?;
            let list: stz_seam::RppList = std::ptr::with_exposed_provenance_mut(addr);
            // SAFETY: list is the list Haro lent for the call; its length and items are read through Haro's own functions.
            let len = (h.list_len)(list);
            let mut bytes = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
            for i in 1..=len {
                // SAFETY: as above; i is 1-based and within the list
                let tag = (h.list_tag)(list, i);
                if tag != stz_seam::TAG_INT && tag != stz_seam::TAG_NUM {
                    return Err(a.refuse(format!("item {i} of the list is {} where a byte is wanted", kind(tag))));
                }
                // SAFETY: as above
                let f = (h.list_num)(list, i);
                if !(f.is_finite() && f.fract() == 0.0 && (0.0..=255.0).contains(&f)) {
                    return Err(a.refuse(format!("item {i} of the list is {f}, which is no byte (a whole number from 0 to 255)")));
                }
                // exact: f is whole and inside 0..=255, checked above
                bytes.push(f as u8);
            }
            bytes.into_answer(a)
        })
    }
}
