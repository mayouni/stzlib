//! The one native of the group written by hand: `stzenginehttpparallelget` takes one to five arguments -- the URLs,
//! then the client's headers, its options, its connect and request timeouts (ring_bridge_http.zig reads paracount, so
//! a caller that passes only the URLs still runs). It reads its arguments through stz_seam like a generated one.

use crate::http;
use std::ffi::c_int;
use stz_seam::{IntoAnswer, RppVal, call};

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn parallel_get(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginehttpparallelget", args, argc, out, |a| {
            let n = a.count();
            if !(1..=5).contains(&n) {
                return Err(a.refuse(format!("takes 1 to 5 arguments, and {n} were given")));
            }
            let urls = a.bytes(1)?;
            let headers: &[u8] = if n >= 2 { a.bytes(2)? } else { b"" };
            let opts: &[u8] = if n >= 3 { a.bytes(3)? } else { b"" };
            let connect_ms = if n >= 4 { a.u32(4)? } else { 0 };
            let request_ms = if n >= 5 { a.u32(5)? } else { 0 };
            http::parallel_get_ex(urls, headers, opts, connect_ms, request_ms).into_answer(a)
        })
    }
}
