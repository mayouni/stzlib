//! The one native of the group written by hand: `stzenginetcpaccept` takes a server, or a server and a timeout in
//! milliseconds (ring_bridge_tcp.zig reads `paracount`). It reads its arguments through stz_seam like a generated one.

use crate::tcp;
use std::ffi::c_int;
use stz_seam::{RppVal, call, store_optional};

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn accept(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginetcpaccept", args, argc, out, |a| {
            let r = match a.count() {
                1 => tcp::accept(a.nullable::<tcp::TcpServer>(1)?),
                2 => tcp::accept_timeout(a.nullable::<tcp::TcpServer>(1)?, a.u32(2)?),
                n => return Err(a.refuse(format!("takes 1 or 2 arguments, and {n} were given"))),
            };
            store_optional(r, a)
        })
    }
}
