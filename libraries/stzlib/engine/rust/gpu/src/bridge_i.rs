//! Part I's bridge functions (GPU-SPLIT-01): the names of ring_bridge_gpu.zig at stzlib 9f08c4dec whose bridge does
//! more than pass its numbers through -- a packed colour unpacked, a vector or a transform read from consecutive
//! arguments, an answer made a list or bytes. Each follows its bridge, answer for answer.
//!
//! A number the bridge narrows with @floatCast is rounded as the cast rounds (`f32_of`). A packed colour outside 0 to
//! 2^32 - 1 is 0, as the bridge's `packedColor` makes it; one it cannot convert (NaN) is refused, where the Zig stops
//! the host.

use crate::gpu_math::{Quat, Transform, Vec3};
use crate::{gpu_scene3d, gpu_surface};
use stz_gpucore::num::{cut_u32, f32_of};

/// `packedColor`: 0xRRGGBBAA as a number; 0 outside the u32 range.
fn packed_color(v: f64, what: &str) -> Result<u32, String> {
    if v < 0.0 || v > 4_294_967_295.0 {
        return Ok(0);
    }
    cut_u32(v, what)
}

/// One channel of a packed colour, 0 to 1: (col >> shift) & 0xff over 255, in f32.
fn channel(col: u32, shift: u32) -> f32 {
    f32::from(u8::try_from((col >> shift) & 0xff).expect("a byte")) / 255.0
}

fn rgba(col: u32) -> [f32; 4] {
    [channel(col, 24), channel(col, 16), channel(col, 8), channel(col, 0)]
}

fn rgb(col: u32) -> [f32; 3] {
    [channel(col, 24), channel(col, 16), channel(col, 8)]
}

/// `vec3At`: three arguments, each through @floatCast.
fn vec3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3 { x: f32_of(x), y: f32_of(y), z: f32_of(z) }
}

/// `transformFrom`: position, rotation axis, angle in degrees (a rotation only when the axis has a length and the
/// angle is not 0), scale (a 0 component is 1).
#[allow(clippy::too_many_arguments)]
fn transform(px: f64, py: f64, pz: f64, ax: f64, ay: f64, az: f64, deg: f64, sx: f64, sy: f64, sz: f64) -> Transform {
    let mut tr = Transform { position: vec3(px, py, pz), ..Transform::default() };
    let axis = vec3(ax, ay, az);
    let angle = f32_of(deg);
    if axis.length() > 0.0 && angle != 0.0 {
        tr.rotation = Quat::from_axis_angle(axis, angle * std::f32::consts::PI / 180.0);
    }
    let one = |v: f32| if v == 0.0 { 1.0 } else { v };
    tr.scale = Vec3 { x: one(f32_of(sx)), y: one(f32_of(sy)), z: one(f32_of(sz)) };
    tr
}

/// stzenginegpusurfaceformatname(nId): "rgba8", "bgra8", "rgba8srgb", "bgra8srgb" or "other"; the empty text for an id
/// not live.
pub fn surface_format_name(id: i64) -> Vec<u8> {
    gpu_surface::stz_gpu_surface_format_name(id).as_bytes().to_vec()
}

/// stzenginegpuscene3dworldposition(nId, nIndex): [x, y, z] of the instance's resolved world position; the empty list
/// for a scene not live or an index outside its instances.
pub fn world_position(id: i64, index: i32) -> Vec<f64> {
    gpu_scene3d::world_position(id, index).map_or_else(|_| Vec::new(), |p| p.iter().map(|&v| f64::from(v)).collect())
}

/// stzenginegpuscene3ddrawtotarget(nId, nTarget, nFormat, nW, nH): 1 drawn, 0 not.
pub fn draw_to_target(id: i64, target: i64, tfmt: i32, w: u32, h: u32) -> i32 {
    i32::from(gpu_scene3d::draw_to_target(id, target, tfmt, w, h))
}

/// stzenginegpuscene3dclear(nId, nRGBA): the clear colour, packed 0xRRGGBBAA.
pub fn clear(id: i64, col: f64) -> Result<i32, String> {
    let c = packed_color(col, "argument 2")?;
    Ok(gpu_scene3d::set_clear(id, rgba(c)))
}

/// stzenginegpuscene3dcamera(nId, eye x y z, target x y z, nFovyDeg, nNear, nFar).
#[allow(clippy::too_many_arguments)]
pub fn camera(id: i64, ex: f64, ey: f64, ez: f64, tx: f64, ty: f64, tz: f64, fovy: f64, near: f64, far: f64) -> i32 {
    gpu_scene3d::set_camera(id, vec3(ex, ey, ez), vec3(tx, ty, tz), f32_of(fovy), f32_of(near), f32_of(far))
}

/// stzenginegpuscene3dlight(nId, dir x y z, nLightRGBA, nAmbientRGBA): the colours' alpha is not read.
pub fn light(id: i64, dx: f64, dy: f64, dz: f64, lc: f64, am: f64) -> Result<i32, String> {
    let l = packed_color(lc, "argument 5")?;
    let a = packed_color(am, "argument 6")?;
    Ok(gpu_scene3d::set_light(id, vec3(dx, dy, dz), rgb(l), rgb(a)))
}

/// stzenginegpuscene3dadd(nId, hMesh, px py pz, ax ay az, nAngleDeg, sx sy sz, nRGBA): the instance's 1-based index,
/// 0 on refusal.
#[allow(clippy::too_many_arguments)]
pub fn add(
    id: i64,
    mesh: i64,
    px: f64,
    py: f64,
    pz: f64,
    ax: f64,
    ay: f64,
    az: f64,
    deg: f64,
    sx: f64,
    sy: f64,
    sz: f64,
    col: f64,
) -> Result<f64, String> {
    let c = packed_color(col, "argument 13")?;
    Ok(gpu_scene3d::add_instance(id, mesh, transform(px, py, pz, ax, ay, az, deg, sx, sy, sz), rgba(c)))
}

/// stzenginegpuscene3dsettransform(nId, nIndex, px py pz, ax ay az, nAngleDeg, sx sy sz).
#[allow(clippy::too_many_arguments)]
pub fn set_transform(id: i64, index: usize, px: f64, py: f64, pz: f64, ax: f64, ay: f64, az: f64, deg: f64, sx: f64, sy: f64, sz: f64) -> i32 {
    gpu_scene3d::set_transform(id, index, transform(px, py, pz, ax, ay, az, deg, sx, sy, sz))
}

/// stzenginegpuscene3dsetcolor(nId, nIndex, nRGBA).
pub fn set_color(id: i64, index: usize, col: f64) -> Result<i32, String> {
    let c = packed_color(col, "argument 3")?;
    Ok(gpu_scene3d::set_instance_color(id, index, rgba(c)))
}

/// stzenginegpuscene3dstats(nId): [instances, meshes resident, draw calls of the last render, geometry uploads,
/// transform uploads]; the empty list for a scene not live.
pub fn stats(id: i64) -> Vec<f64> {
    gpu_scene3d::stats(id).map_or_else(Vec::new, |s| s.to_vec())
}

/// stzenginegpuscene3dtopixels(nId): the rendered RGBA8 rows; the empty text on any failure.
pub fn to_pixels(id: i64) -> Vec<u8> {
    gpu_scene3d::to_pixels(id).unwrap_or_default()
}

/// stzenginegpuscene3dtopng(nId, nLevel): the rendered scene as PNG bytes; the empty text on any failure.
pub fn to_png(id: i64, level: i32) -> Vec<u8> {
    gpu_scene3d::to_png(id, level).unwrap_or_default()
}

/// stzenginegpuscene3dsetgpudriven(nId, nOn): any nonzero number is on.
pub fn set_gpu_driven(id: i64, on: f64) -> i32 {
    gpu_scene3d::set_gpu_driven(id, on != 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(packed_color(-1.0, "x"), Ok(0));
        assert_eq!(packed_color(4_294_967_296.0, "x"), Ok(0));
        assert!(packed_color(f64::NAN, "x").is_err());
        assert_eq!(packed_color(255.9, "x"), Ok(255));
        assert_eq!(rgba(0xff00_80ff), [1.0, 0.0, 128.0 / 255.0, 1.0]);
        assert_eq!(rgb(0x1122_33ff), [17.0 / 255.0, 34.0 / 255.0, 51.0 / 255.0]);
    }

    #[test]
    fn transforms() {
        let t = transform(1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 90.0, 0.0, 2.0, 0.0);
        assert_eq!(t.rotation, Quat::default());
        assert_eq!(t.scale, Vec3 { x: 1.0, y: 2.0, z: 1.0 });
        let r = transform(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 90.0, 1.0, 1.0, 1.0);
        assert_eq!(r.rotation, Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), 90.0_f32 * std::f32::consts::PI / 180.0));
        assert!(world_position(1, 1).is_empty());
        assert!(stats(1).is_empty());
        assert_eq!(draw_to_target(1, 0, 0, 0, 0), 0);
        assert!(surface_format_name(1).is_empty());
    }
}
