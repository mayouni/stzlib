//! Part B's four names that take a LIST (GPU-SPLIT-01), written by hand as part A's are (native_a.rs, whose list
//! readers `raw`, `list_arg` and `Lent` they use): each follows its bridge function in ring_bridge_gpu.zig at stzlib
//! 9f08c4dec, answer for answer.
//!
//! * An argument that should be a list and is not, an empty list where the bridge wants items, or a matrix that is not
//!   16 numbers, gets the bridge's neutral answer: the empty list (hiddeninput, mat4project), 0 (meshcustom), or
//!   nothing (mat4mul, whose bridge returns without an answer).
//! * An item the bridge reads with `ring_item_getnumber`, which makes 0 of a text or a list, is REFUSED when it is no
//!   number, as part A refuses it. An item it narrows with @floatCast is rounded as the cast rounds (`f32_of`); one it
//!   cuts with @intFromFloat is cut toward zero, and refused where the cut stops the host (NaN, an infinity, past the
//!   type).

use crate::native_a::{list_arg, raw};
use crate::{gpu_host, gpu_math, gpu_mesh};
use std::ffi::c_int;
use stz_gpucore::num::{cut_u32, cut_usize, f32_of};
use stz_seam::{Answer, Args, Item, Refusal, RppVal, call};

fn numbers(items: Vec<f64>) -> Answer {
    Answer::List(items.into_iter().map(Item::Num).collect())
}

/// A matrix argument as the bridge's `matFrom` reads it: a list of exactly 16 numbers, each to the nearest f32; None
/// for anything else.
fn mat_from(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<gpu_math::Mat4>, Refusal> {
    let Some(l) = list_arg(a, vals, k)? else {
        return Ok(None);
    };
    if l.len() != 16 {
        return Ok(None);
    }
    let place = |i: u32| format!("argument {k}, item {i},");
    let mut m = gpu_math::Mat4::zero();
    for i in 1..=16u32 {
        let at = usize::try_from(i - 1).unwrap_or(0);
        m.m[at] = f32_of(l.number(a, i, &place)?);
    }
    Ok(Some(m))
}

/// stzenginegpuhosthiddeninput(aFloats, w, n, nb): the hidden shape's input -- the tail of the visible floats,
/// reversed element by element (an element is w floats) -- as numbers. The empty list for an argument that is no list,
/// an empty list or w below 1. n and nb are read as at least 1, as gpu_host.zig's C function reads them; the bridge
/// sizes its buffer with them read as at least 0, and where the two differ (n or nb below 1) the Zig writes past that
/// buffer and stops the host, where this answers the hidden input.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn host_hidden_input(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpuhosthiddeninput", args, argc, out, |a| {
            a.expect(4)?;
            let Some(l) = list_arg(a, vals, 1)? else {
                return Ok(Answer::List(Vec::new()));
            };
            let (w, n, nb) = (a.f64(2)?, a.f64(3)?, a.f64(4)?);
            let len = l.len();
            if len == 0 || w < 1.0 {
                return Ok(Answer::List(Vec::new()));
            }
            let place = |i: u32| format!("argument 1, item {i},");
            let mut src = Vec::new();
            for i in 1..=len {
                src.push(f32_of(l.number(a, i, &place)?));
            }
            let wi = cut_usize(w, "argument 2").map_err(|e| a.refuse(e))?;
            let nn = gpu_host::count_of(n, 1.0, "argument 3").map_err(|e| a.refuse(e))?;
            let nbb = gpu_host::count_of(nb, 1.0, "argument 4").map_err(|e| a.refuse(e))?;
            let dst = gpu_host::hidden_input(&src, wi, nn, nbb).map_err(|e| a.refuse(e))?;
            Ok(numbers(dst.into_iter().map(f64::from).collect()))
        })
    }
}

/// stzenginegpumeshcustom(aComps, aVerts, aIndices): a mesh of a custom attribute layout -- aComps the float count of
/// each attribute (1 to 8 of them, each cut toward zero into a byte), aVerts the interleaved floats, aIndices the
/// triangle list (each cut toward zero into a u32) -- or 0: an argument that is no list, an empty list, more than 8
/// attributes, or what build_custom refuses (an attribute not of 1 to 4 floats, floats that are not whole vertices,
/// an index past the last vertex).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn mesh_custom(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpumeshcustom", args, argc, out, |a| {
            a.expect(3)?;
            let zero = Ok(Answer::Int(0));
            let Some(cl) = list_arg(a, vals, 1)? else {
                return zero;
            };
            let nc = cl.len();
            if nc == 0 || usize::try_from(nc).map_or(true, |n| n > gpu_mesh::MAX_ATTRS) {
                return zero;
            }
            let place1 = |i: u32| format!("argument 1, item {i},");
            let mut comps = Vec::new();
            for i in 1..=nc {
                let x = cl.number(a, i, &place1)?;
                let c = cut_u32(x, &place1(i)).ok().and_then(|c| u8::try_from(c).ok()).ok_or_else(|| {
                    a.refuse(format!("argument 1, item {i}, is {x}, which has no value of a byte (the Zig stops the host there)"))
                })?;
                comps.push(c);
            }
            let Some(vl) = list_arg(a, vals, 2)? else {
                return zero;
            };
            if vl.len() == 0 {
                return zero;
            }
            let place2 = |i: u32| format!("argument 2, item {i},");
            let mut verts = Vec::new();
            for i in 1..=vl.len() {
                verts.push(vl.number(a, i, &place2)?);
            }
            let Some(il) = list_arg(a, vals, 3)? else {
                return zero;
            };
            if il.len() == 0 {
                return zero;
            }
            let place3 = |i: u32| format!("argument 3, item {i},");
            let mut raw_idx = Vec::new();
            for i in 1..=il.len() {
                raw_idx.push(il.number(a, i, &place3)?);
            }
            let vf: Vec<f32> = verts.into_iter().map(f32_of).collect();
            let mut iu = Vec::with_capacity(raw_idx.len());
            for (j, x) in raw_idx.into_iter().enumerate() {
                let i = u32::try_from(j + 1).unwrap_or(u32::MAX);
                iu.push(cut_u32(x, &place3(i)).map_err(|e| a.refuse(e))?);
            }
            Ok(Answer::Int(gpu_mesh::build_custom(&comps, &vf, &iu)))
        })
    }
}

/// stzenginegpumat4mul(aA, aB): A * B (B applied first), 16 numbers, column-major, in f32; NOTHING when either is not
/// a list of 16 numbers (the bridge returns without an answer, and B is not read when A is not one).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn mat4_mul(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpumat4mul", args, argc, out, |a| {
            a.expect(2)?;
            let Some(ma) = mat_from(a, vals, 1)? else {
                return Ok(Answer::Nil);
            };
            let Some(mb) = mat_from(a, vals, 2)? else {
                return Ok(Answer::Nil);
            };
            Ok(numbers(ma.mul(mb).m.iter().map(|&v| f64::from(v)).collect()))
        })
    }
}

/// stzenginegpumat4project(aM, x, y, z, w, h): the point (x, y, z) through the matrix to a screen of w x h pixels --
/// [screen x, screen y (down), depth, 1] -- or [0, 0, 0, 0] when the point is behind the eye (clip w <= 0). The
/// empty list when aM is not a list of 16 numbers (and then no other argument is read). The clip coordinates and the
/// divide are f32; the screen position is the f32 fraction widened and multiplied by w and h in doubles.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn mat4_project(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpumat4project", args, argc, out, |a| {
            a.expect(6)?;
            let Some(m) = mat_from(a, vals, 1)? else {
                return Ok(Answer::List(Vec::new()));
            };
            let v = gpu_math::Vec3 { x: f32_of(a.f64(2)?), y: f32_of(a.f64(3)?), z: f32_of(a.f64(4)?) };
            let w = a.f64(5)?;
            let h = a.f64(6)?;
            let c4 = m.mul_point4(v);
            if c4[3] <= 0.0 {
                return Ok(numbers(vec![0.0, 0.0, 0.0, 0.0])); // not visible
            }
            let nx = c4[0] / c4[3];
            let ny = c4[1] / c4[3];
            let nz = c4[2] / c4[3];
            Ok(numbers(vec![
                f64::from(nx * 0.5 + 0.5) * w,
                f64::from(1.0 - (ny * 0.5 + 0.5)) * h,
                f64::from(nz),
                1.0,
            ]))
        })
    }
}
