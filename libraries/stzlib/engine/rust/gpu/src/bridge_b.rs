//! Part B's bridge functions that do more than call a module (GPU-SPLIT-01): each is ring_bridge_gpu.zig's own at
//! stzlib 9f08c4dec (its doc line names the registered name). The rest of part B's names call color.rs and gpu_host.rs
//! directly (seam.decl); the four that take a list are natives in native_b.rs.
//!
//! Arguments arrive as the seam reads them: one the bridge cuts with @intFromFloat is an integer type in seam.decl,
//! refused when it is no whole number in range (where the Zig cuts a fraction and stops the host past the type); one
//! it narrows with @floatCast to f32 arrives as a double and is rounded here as the cast rounds (`f32_of`).

use crate::{gpu_math, gpu_mesh, png_encode, render_cpu};
use stz_gpucore::num::f32_of;
use stz_seam::Item;

// ---- the PNG codec and the image helpers (gpu_render.zig's CPU names)

/// stzenginegpupngencode(w, h, cRGBA, nLevel): the PNG bytes, or the empty text when the encoder refuses (w or h 0,
/// a buffer that is not w * h * 4 bytes).
pub fn png_encode(w: u32, h: u32, rgba: &[u8], level: i32) -> Vec<u8> {
    png_encode::png_encode(w, h, rgba, level).unwrap_or_default()
}

/// The answer of a decoded or composed image: [w, h, its RGBA bytes].
fn image_items(img: render_cpu::DecodedImage) -> Vec<Item> {
    vec![Item::Int(i64::from(img.w)), Item::Int(i64::from(img.h)), Item::Text(img.rgba)]
}

/// stzenginegpuimagedecode(cBytes): [w, h, cRGBA], or the empty list when stb_image cannot read the bytes.
pub fn image_decode(bytes: &[u8]) -> Result<Vec<Item>, String> {
    Ok(render_cpu::image_decode(bytes)?.map(image_items).unwrap_or_default())
}

/// A background channel: @intFromFloat into a u8.
fn channel(x: i64, k: usize) -> Result<u8, String> {
    u8::try_from(x).map_err(|_| format!("argument {k} is {x}, which has no value of a byte (the Zig stops the host there)"))
}

/// stzenginegpuimagegrid(cTiles, tw, th, count, cols, gutter, r, g, b): [w, h, cRGBA] of the sheet, or the empty list
/// when the grid refuses. The background's three channels are read before anything else, as the bridge reads them.
#[allow(clippy::too_many_arguments)]
pub fn image_grid(tiles: &[u8], tw: u32, th: u32, count: u32, cols: u32, gutter: u32, r: i64, g: i64, b: i64) -> Result<Vec<Item>, String> {
    let bg = [channel(r, 7)?, channel(g, 8)?, channel(b, 9)?, 255];
    Ok(render_cpu::image_grid(tiles, tw, th, count, cols, gutter, bg).map(image_items).unwrap_or_default())
}

/// stzenginepnglaststat(): [colours, colour type, bytes, rows of filter 0, 1, 2, 3, 4] of the last encode.
pub fn png_last_stat() -> Vec<i64> {
    let st = png_encode::png_last_stat();
    let mut out = vec![i64::from(st.colors), i64::from(st.color_type), i64::from(st.bytes)];
    out.extend(st.filters.iter().map(|&f| i64::from(f)));
    out
}

// ---- meshes

/// stzenginegpumeshcube(nSize): a mesh id, 0 when none was made.
pub fn mesh_cube(size: f64) -> i64 {
    gpu_mesh::build_cube(f32_of(size))
}

/// stzenginegpumeshsphere(nRadius, nSegs, nRings)
pub fn mesh_sphere(radius: f64, segs: u32, rings: u32) -> i64 {
    gpu_mesh::build_sphere(f32_of(radius), segs, rings)
}

/// stzenginegpumeshtorus(nRingRadius, nTubeRadius, nSegs, nSides)
pub fn mesh_torus(ring_r: f64, tube_r: f64, segs: u32, sides: u32) -> i64 {
    gpu_mesh::build_torus(f32_of(ring_r), f32_of(tube_r), segs, sides)
}

/// stzenginegpumeshplane(nSize)
pub fn mesh_plane(size: f64) -> i64 {
    gpu_mesh::build_plane(f32_of(size))
}

/// stzenginegpumeshstats(id): [vertices, indices, attributes, floats per vertex, "the format"], or the empty list for
/// an id that names no mesh.
pub fn mesh_stats(id: i64) -> Vec<Item> {
    let nv = gpu_mesh::vertex_count(id);
    if nv < 0.0 {
        return Vec::new();
    }
    let mut out = vec![
        Item::Num(nv),
        Item::Num(gpu_mesh::index_count(id)),
        Item::Num(gpu_mesh::attr_count(id)),
        Item::Num(gpu_mesh::stride_floats(id)),
    ];
    if let Some(f) = gpu_mesh::format_string(id) {
        out.push(Item::Text(f.into_bytes()));
    }
    out
}

// ---- 3D math

fn mat_items(m: gpu_math::Mat4) -> Vec<f64> {
    m.m.iter().map(|&v| f64::from(v)).collect()
}

fn vec3(x: f64, y: f64, z: f64) -> gpu_math::Vec3 {
    gpu_math::Vec3 { x: f32_of(x), y: f32_of(y), z: f32_of(z) }
}

/// stzenginegpumat4lookat(eye x, y, z, target x, y, z, up x, y, z): the view matrix, 16 numbers, column-major.
#[allow(clippy::too_many_arguments)]
pub fn mat4_look_at(ex: f64, ey: f64, ez: f64, tx: f64, ty: f64, tz: f64, ux: f64, uy: f64, uz: f64) -> Vec<f64> {
    mat_items(gpu_math::Mat4::look_at(vec3(ex, ey, ez), vec3(tx, ty, tz), vec3(ux, uy, uz)))
}

/// stzenginegpumat4perspective(nFovDegrees, nAspect, nNear, nFar): the projection matrix, 16 numbers, column-major.
/// The field of view becomes radians in doubles (degrees * pi / 180), then an f32.
pub fn mat4_perspective(fov_deg: f64, aspect: f64, near: f64, far: f64) -> Vec<f64> {
    let fov = f32_of(fov_deg * std::f64::consts::PI / 180.0);
    mat_items(gpu_math::Mat4::perspective(fov, f32_of(aspect), f32_of(near), f32_of(far)))
}
