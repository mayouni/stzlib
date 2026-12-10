//! Part I's two names that take a LIST (GPU-SPLIT-01), written by hand as part A's are, with native_a's list readers:
//! the bridge treats an argument that is no list as an empty one, which a typed list argument of the seam would refuse.
//! Each follows its bridge function in ring_bridge_gpu.zig at stzlib 9f08c4dec:
//!
//! * stzenginegpuscene3dsetmaterial(nId, cWGSL, aValues): more than 38 values is BAD_ARG; each value through
//!   @floatCast (`f32_of`);
//! * stzenginegpuscene3dsetmaterialtextures(nId, aTextureIds): more than 4 ids is BAD_ARG; each id cut toward zero.
//!
//! An item the bridge reads with `ring_item_getnumber`, which makes 0 of a text or a list, is REFUSED when it is no
//! number, as parts A and B refuse it; an id it cuts with @intFromFloat where that stops the host (NaN, an infinity) is
//! refused.

use crate::gpu;
use crate::gpu_scene3d;
use crate::native_a::{list_arg, raw, status};
use std::ffi::c_int;
use stz_gpucore::num::{cut_i64, f32_of};
use stz_seam::{RppVal, call};

/// stzenginegpuscene3dsetmaterial(nId, cWGSL, aValues): a status.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn set_material(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuscene3dsetmaterial", args, argc, out, |a| {
            a.expect(3)?;
            let id = a.i64(1)?;
            let shader = a.bytes(2)?;
            let mut params: Vec<f32> = Vec::new();
            if let Some(l) = list_arg(a, vals, 3)? {
                let cnt = l.len();
                if usize::try_from(cnt).map_or(true, |n| n > gpu_scene3d::MAX_MAT_FLOATS) {
                    return Ok(status(gpu::BAD_ARG));
                }
                let place = |i: u32| format!("argument 3, item {i},");
                for i in 1..=cnt {
                    params.push(f32_of(l.number(a, i, &place)?));
                }
            }
            Ok(status(gpu_scene3d::set_material(id, shader, &params)))
        })
    }
}

/// stzenginegpuscene3dsetmaterialtextures(nId, aTextureIds): a status.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn set_material_textures(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuscene3dsetmaterialtextures", args, argc, out, |a| {
            a.expect(2)?;
            let id = a.i64(1)?;
            let mut ids: Vec<i64> = Vec::new();
            if let Some(l) = list_arg(a, vals, 2)? {
                let cnt = l.len();
                if cnt > 4 {
                    return Ok(status(gpu::BAD_ARG));
                }
                let place = |i: u32| format!("argument 2, item {i},");
                for i in 1..=cnt {
                    let x = l.number(a, i, &place)?;
                    ids.push(cut_i64(x, &place(i)).map_err(|e| a.refuse(e))?);
                }
            }
            Ok(status(gpu_scene3d::set_material_textures(id, &ids)))
        })
    }
}
