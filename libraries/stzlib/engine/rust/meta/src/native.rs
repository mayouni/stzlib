//! The one native of the group written by hand: `stz_meta_format_error` takes an error code, then any number of key and
//! value pairs (ring_bridge_meta.zig reads `paracount`). It reads its arguments through `stz_seam::call` like a
//! generated native -- a refusal names the native -- and every pair is read, where the bridge stops at 16 pairs.
//!
//! A call with no argument, with a key and no value after it, or with a number where a text is wanted is refused; the
//! bridge answers "Error: missing error code" for the first, ignores the unpaired key, and stops reading the pairs at
//! the first that is not two texts.

use crate::meta;
use std::ffi::c_int;
use stz_seam::{Answer, RppVal, call};

/// format_error(code, key1, value1, key2, value2, ...): the template of the code with the pairs applied.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn format_error(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stz_meta_format_error", args, argc, out, |a| {
            let n = a.count();
            if n == 0 {
                return Err(a.refuse(String::from("takes an error code, then key and value pairs, and 0 arguments were given")));
            }
            if n % 2 == 0 {
                return Err(a.refuse(format!(
                    "takes an error code, then key and value pairs: of the {n} arguments given, the last key has no value"
                )));
            }
            let code = a.bytes(1)?;
            let mut pairs: Vec<(&[u8], &[u8])> = Vec::with_capacity((n - 1) / 2);
            let mut k = 2;
            while k < n {
                pairs.push((a.bytes(k)?, a.bytes(k + 1)?));
                k += 2;
            }
            Ok(Answer::Text(meta::format_error(code, &pairs)))
        })
    }
}
