//! Part J's three names that take a LIST (GPU-SPLIT-01), written by hand as part A's and part I's are, with
//! native_a's list readers: the bridge answers BAD_ARG (3) for an argument that is no list and for an empty list (its
//! `flatPoints` answers null for both), which a typed list argument of the seam would refuse. Each follows its bridge
//! function in ring_bridge_gpu.zig at stzlib 9f08c4dec:
//!
//! * stzenginegpuscenepolyline(nId, aPoints, nWidth, nRGBA): the flat points [x0, y0, x1, y1, ...] stroked;
//! * stzenginegpuscenepolygon(nId, aPoints, nRGBA): the flat points filled;
//! * stzenginegpuscenemesh(nId, aVerts, aIndices): x, y, r, g, b, a per vertex (pixel space, 0..255 channels), each
//!   through @floatCast (`f32_of`), and 0-based triangle indices: a negative index is read as 2^32 - 1, which the
//!   scene's range check refuses (BAD_ARG), any other cut toward zero. Both lists are looked at before either's
//!   items are read, as the bridge looks.
//!
//! An item the bridge reads with `ring_item_getnumber`, which makes 0 of a text or a list, is REFUSED when it is no
//! number, as parts A, B and I refuse it; an index the bridge cuts with @intFromFloat where that stops the host (NaN,
//! an infinity, 2^32 or more) is refused, and so is a colour `packedColor` cannot convert (NaN).

use crate::bridge_j::packed_color;
use crate::gpu;
use crate::gpu_scene as scene;
use crate::native_a::{Lent, list_arg, raw, status};
use std::ffi::c_int;
use stz_gpucore::num::{cut_u32, f32_of};
use stz_seam::{Args, Refusal, RppVal, call};

/// Argument k as a non-empty list, or None (the bridge's BAD_ARG).
fn points_list(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<Lent>, Refusal> {
    Ok(list_arg(a, vals, k)?.filter(|l| l.len() > 0))
}

/// Every item of a list, each a number.
fn numbers(a: &Args, l: Lent, k: usize) -> Result<Vec<f64>, Refusal> {
    let place = |i: u32| format!("argument {k}, item {i},");
    (1..=l.len()).map(|i| l.number(a, i, &place)).collect()
}

/// stzenginegpuscenepolyline(nId, aPoints, nWidth, nRGBA): a status.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn polyline(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuscenepolyline", args, argc, out, |a| {
            a.expect(4)?;
            let id = a.i64(1)?;
            let Some(l) = points_list(a, vals, 2)? else {
                return Ok(status(gpu::BAD_ARG));
            };
            let pts = numbers(a, l, 2)?;
            let width = a.f64(3)?;
            let col = packed_color(a.f64(4)?, "argument 4").map_err(|e| a.refuse(e))?;
            Ok(status(scene::scene_stroke(id, &pts, width, col)))
        })
    }
}

/// stzenginegpuscenepolygon(nId, aPoints, nRGBA): a status.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn polygon(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuscenepolygon", args, argc, out, |a| {
            a.expect(3)?;
            let id = a.i64(1)?;
            let Some(l) = points_list(a, vals, 2)? else {
                return Ok(status(gpu::BAD_ARG));
            };
            let pts = numbers(a, l, 2)?;
            let col = packed_color(a.f64(3)?, "argument 3").map_err(|e| a.refuse(e))?;
            Ok(status(scene::scene_polygon(id, &pts, col)))
        })
    }
}

/// stzenginegpuscenemesh(nId, aVerts, aIndices): a status.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn mesh(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuscenemesh", args, argc, out, |a| {
            a.expect(3)?;
            let id = a.i64(1)?;
            let Some(lv) = points_list(a, vals, 2)? else {
                return Ok(status(gpu::BAD_ARG));
            };
            let Some(li) = points_list(a, vals, 3)? else {
                return Ok(status(gpu::BAD_ARG));
            };
            let verts: Vec<f32> = numbers(a, lv, 2)?.into_iter().map(f32_of).collect();
            let mut idx: Vec<u32> = Vec::new();
            for (j, v) in numbers(a, li, 3)?.into_iter().enumerate() {
                // a negative index is clamped to something the range check refuses, rather than wrapped
                let i = if v < 0.0 {
                    u32::MAX
                } else {
                    cut_u32(v, &format!("argument 3, item {},", j + 1)).map_err(|e| a.refuse(e))?
                };
                idx.push(i);
            }
            Ok(status(scene::scene_mesh(id, &verts, &idx).map_err(|e| a.refuse(e))?))
        })
    }
}
