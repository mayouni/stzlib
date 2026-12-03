//! The one native of the group written by hand: `stzenginesecretislocked`. The Zig bridge reads its argument with
//! `cellOrNull`, so a released secret's id answers 0 ("not locked") rather than raising -- the one question about a
//! secret that has an honest answer once the secret is gone. The generated `nullable<...>` reader refuses a stale id,
//! so this native reads the argument itself, through stz_seam like a generated one.

use crate::secret;
use std::ffi::c_int;
use stz_seam::{Answer, RppVal, call};

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn secret_is_locked(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginesecretislocked", args, argc, out, |a| {
            a.expect(1)?;
            let r = match a.nullable::<secret::Cell>(1) {
                Ok(Some(c)) => secret::os_says_locked(c),
                Ok(None) => 0,
                // a whole number that names no live cell (a released secret) is not locked; anything else is refused
                Err(e) => {
                    if a.i64(1).is_ok() {
                        0
                    } else {
                        return Err(e);
                    }
                }
            };
            Ok(Answer::Int(i64::from(r)))
        })
    }
}
