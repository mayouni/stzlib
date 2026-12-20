//! The colour name that takes a LIST, written by hand as part J's are, with native_a's list readers. It follows
//! ring_ColorNearest in ring_bridge_gpu.zig at stzlib d4868a85a:
//!
//! * stzenginecolornearest(nColour, aTable, nTolerance, nMargin): the nearest entry of the caller's table, answered
//!   [ answer, first, second, d1, d2 ]: answer 0 none, 1 name, 2 ambiguous; first and second 1-based places in the
//!   table, 0 when there is none; d1 and d2 in Oklab units, -1 when there is none.
//!
//! An argument 2 that is no list is the empty table, as the bridge reads it. A table item below 0 or above 0xFFFFFF
//! is black (0), as the bridge makes it; any other is cut toward zero. An item that is no number is REFUSED, as
//! parts A, B, I and J refuse it (the bridge's `ring_item_getnumber` makes 0 of it), and so is a NaN item, which the
//! bridge's @intFromFloat stops the host on. The colour itself is read as every u32 of the seam is.

use crate::color::nearest_colour;
use crate::native_a::{list_arg, numbers_call, raw};
use std::ffi::c_int;
use stz_gpucore::num::cut_u32;
use stz_seam::RppVal;

/// stzenginecolornearest(nColour, aTable, nTolerance, nMargin).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn color_nearest(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        numbers_call("stzenginecolornearest", args, argc, out, |a| {
            a.expect(4)?;
            let c = a.u32(1)?;
            let tol = a.f64(3)?;
            let margin = a.f64(4)?;
            let mut table: Vec<u32> = Vec::new();
            if let Some(l) = list_arg(a, vals, 2)? {
                let n = l.len();
                table.reserve(n as usize);
                let place = |i: u32| format!("argument 2, item {i},");
                for i in 1..=n {
                    let v = l.number(a, i, &place)?;
                    table.push(if v < 0.0 || v > 16_777_215.0 { 0 } else { cut_u32(v, &place(i)).map_err(|e| a.refuse(e))? });
                }
            }
            let len = table.len();
            let r = nearest_colour(c, &table, tol, margin);
            let place1 = |i: usize| if len >= 1 { (i + 1) as f64 } else { 0.0 };
            Ok(vec![
                f64::from(r.answer as u8),
                place1(r.first),
                if len >= 2 { (r.second + 1) as f64 } else { 0.0 },
                if len >= 1 { r.d1 } else { -1.0 },
                if len >= 2 { r.d2 } else { -1.0 },
            ])
        })
    }
}
