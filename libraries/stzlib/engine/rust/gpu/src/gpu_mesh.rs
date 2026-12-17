//! Meshes: engine/src/gpu_mesh.zig at stzlib 9f08c4dec (GR3), part B of GPU-SPLIT-01. CPU-side only: a mesh exists,
//! and can be inspected, with no device present.
//!
//! A mesh is interleaved f32 vertex data, a u32 index list and an ATTRIBUTE DESCRIPTOR, from which the pipeline's
//! vertex-format string is derived ("3,3,2" for position, normal, uv). Front faces wind counter-clockwise.
//!
//! The Zig's file-level table `meshes` is a static Mutex here; ids are the Zig's own integers, (generation << 32) |
//! (slot + 1), and a freed id answers STALE. Every builder keeps the Zig's f32 arithmetic and order.
//!
//! Where this answers otherwise than the Zig, by the desk's rule (answer whole, or refuse, never stop):
//! * a builder that cannot finish (a size whose vertices or indices cannot be held) answers 0 and gives its slot back;
//!   the Zig answers 0 and leaves the slot marked live, holding what it had pushed, for the life of the process, and
//!   stops the host when `segs + 1`, `rings + 1` or `sides + 1` passes u32 or an index passes u32;
//! * an OBJ face keeps every one of its corners; the Zig keeps the first 64 and reads no token after them.

use crate::zparse::{parse_f32, parse_i64};
use std::sync::{Mutex, MutexGuard};
use stz_zmath::ZigMath32;

pub const OK: i32 = 0;
pub const STALE: i32 = 2;
pub const BAD_ARG: i32 = 3;

pub const MAX_ATTRS: usize = 8;

/// One vertex attribute: a name (for diagnostics) and its float count.
#[derive(Clone, Copy, Debug)]
pub struct Attr {
    pub name: &'static str,
    pub comps: u8,
}

/// The standard 3D vertex: position, normal, uv.
pub const STD_ATTRS: [Attr; 3] =
    [Attr { name: "position", comps: 3 }, Attr { name: "normal", comps: 3 }, Attr { name: "uv", comps: 2 }];

struct MeshSlot {
    verts: Vec<f32>,
    indices: Vec<u32>,
    attrs: Vec<Attr>,
    stride: usize, // floats per vertex
    generation: u32,
    live: bool,
}

static MESHES: Mutex<Vec<MeshSlot>> = Mutex::new(Vec::new());

fn meshes() -> MutexGuard<'static, Vec<MeshSlot>> {
    MESHES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn make_id(slot: usize, generation: u32) -> i64 {
    let s = i64::try_from(slot + 1).unwrap_or(0);
    (i64::from(generation) << 32) | s
}

fn slot_of(t: &[MeshSlot], id: i64) -> Option<usize> {
    let idx = id & 0xffff_ffff;
    let n = i64::try_from(t.len()).unwrap_or(i64::MAX);
    if idx <= 0 || idx > n {
        return None;
    }
    let slot = usize::try_from(idx - 1).ok()?;
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    if !t[slot].live || t[slot].generation != generation {
        return None;
    }
    Some(slot)
}

fn alloc_slot(t: &mut Vec<MeshSlot>, attrs: &[Attr]) -> Option<usize> {
    if attrs.is_empty() || attrs.len() > MAX_ATTRS {
        return None;
    }
    let slot = match t.iter().position(|s| !s.live) {
        Some(i) => i,
        None => {
            t.try_reserve(1).ok()?;
            t.push(MeshSlot { verts: Vec::new(), indices: Vec::new(), attrs: Vec::new(), stride: 0, generation: 1, live: false });
            t.len() - 1
        }
    };
    let s = &mut t[slot];
    s.verts.clear();
    s.indices.clear();
    s.attrs = attrs.to_vec();
    s.stride = attrs.iter().map(|a| usize::from(a.comps)).sum();
    s.live = true;
    Some(slot)
}

/// A builder that could not finish: its slot goes back, as a freed one does, and the call answers 0.
fn give_back(t: &mut [MeshSlot], slot: usize) -> i64 {
    let s = &mut t[slot];
    s.verts = Vec::new();
    s.indices = Vec::new();
    s.live = false;
    s.generation = s.generation.wrapping_add(1);
    0
}

pub fn mesh_free(id: i64) -> i32 {
    let mut t = meshes();
    let Some(slot) = slot_of(&t, id) else {
        return STALE;
    };
    let s = &mut t[slot];
    s.verts = Vec::new();
    s.indices = Vec::new();
    s.live = false;
    s.generation = s.generation.wrapping_add(1);
    OK
}

/// Vertices of the mesh, or -1 for an id that names none.
pub fn vertex_count(id: i64) -> f64 {
    let t = meshes();
    let Some(slot) = slot_of(&t, id) else {
        return -1.0;
    };
    let s = &t[slot];
    if s.stride == 0 {
        return 0.0;
    }
    stz_gpucore::num::f64_of_usize(s.verts.len() / s.stride)
}

pub fn index_count(id: i64) -> f64 {
    let t = meshes();
    slot_of(&t, id).map_or(-1.0, |slot| stz_gpucore::num::f64_of_usize(t[slot].indices.len()))
}

pub fn attr_count(id: i64) -> f64 {
    let t = meshes();
    slot_of(&t, id).map_or(-1.0, |slot| stz_gpucore::num::f64_of_usize(t[slot].attrs.len()))
}

pub fn stride_floats(id: i64) -> f64 {
    let t = meshes();
    slot_of(&t, id).map_or(-1.0, |slot| stz_gpucore::num::f64_of_usize(t[slot].stride))
}

/// The pipeline's vertex-format string, derived from the attributes ("3,3,2"); None for an id that names no mesh. (The
/// Zig writes it into the caller's buffer of 32 bytes, which the longest, eight attributes, fills to 15.)
pub fn format_string(id: i64) -> Option<String> {
    let t = meshes();
    let slot = slot_of(&t, id)?;
    let parts: Vec<String> = t[slot].attrs.iter().map(|a| a.comps.to_string()).collect();
    Some(parts.join(","))
}

/// A copy of the mesh's interleaved vertex floats.
pub fn vertex_data(id: i64) -> Option<Vec<f32>> {
    let t = meshes();
    slot_of(&t, id).map(|slot| t[slot].verts.clone())
}

/// A copy of the mesh's indices.
pub fn index_data(id: i64) -> Option<Vec<u32>> {
    let t = meshes();
    slot_of(&t, id).map(|slot| t[slot].indices.clone())
}

// ---------------------------------------------------------------- builders

/// Room for `floats` more vertex floats and `idx` more indices, or None when they cannot be held.
fn reserve(s: &mut MeshSlot, floats: usize, idx: usize) -> Option<()> {
    s.verts.try_reserve(floats).ok()?;
    s.indices.try_reserve(idx).ok()?;
    Some(())
}

fn push_tri(s: &mut MeshSlot, a: u32, b: u32, c: u32) {
    s.indices.extend_from_slice(&[a, b, c]);
}

/// An axis-aligned cube of side `size`, centred at the origin: six separate faces (24 vertices), so each corner can
/// carry its face's normal.
pub fn build_cube(size: f32) -> i64 {
    let mut t = meshes();
    let Some(slot) = alloc_slot(&mut t, &STD_ATTRS) else {
        return 0;
    };
    let s = &mut t[slot];
    if reserve(s, 24 * 8, 36).is_none() {
        return give_back(&mut t, slot);
    }
    let h = size * 0.5;
    let faces: [[f32; 3]; 6] =
        [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0]];
    let corners: [[[f32; 3]; 4]; 6] = [
        [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]],     // +Z
        [[1.0, -1.0, -1.0], [-1.0, -1.0, -1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, -1.0]], // -Z
        [[1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0]],     // +X
        [[-1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [-1.0, 1.0, -1.0]], // -X
        [[-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]],     // +Y
        [[-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0]], // -Y
    ];
    let uvs: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for (fi, nrm) in faces.iter().enumerate() {
        let base = u32::try_from(s.verts.len() / s.stride).unwrap_or(0);
        for (ci, cn) in corners[fi].iter().enumerate() {
            s.verts.extend_from_slice(&[
                cn[0] * h,
                cn[1] * h,
                cn[2] * h,
                nrm[0],
                nrm[1],
                nrm[2],
                uvs[ci][0],
                uvs[ci][1],
            ]);
        }
        push_tri(s, base, base + 1, base + 2);
        push_tri(s, base, base + 2, base + 3);
    }
    make_id(slot, s.generation)
}

/// Vertex and index counts of a (a + 1) x (b + 1) grid of vertices with a * b quads, when its indices fit u32 and its
/// floats fit memory's sizes.
fn grid_sizes(a: u32, b: u32) -> Option<(usize, usize)> {
    let rows = u64::from(a).checked_add(1)?;
    let cols = u64::from(b).checked_add(1)?;
    let nverts = rows.checked_mul(cols)?;
    // the largest index is nverts - 1, which must be a u32
    if nverts > u64::from(u32::MAX) + 1 {
        return None;
    }
    let floats = usize::try_from(nverts.checked_mul(8)?).ok()?;
    let idx = usize::try_from(u64::from(a).checked_mul(u64::from(b))?.checked_mul(6)?).ok()?;
    Some((floats, idx))
}

fn ratio(i: usize, n: u32) -> f32 {
    // @floatFromInt of each, then the f32 quotient
    let fi = stz_gpucore::num::f32_of(stz_gpucore::num::f64_of_usize(i));
    let fn_ = stz_gpucore::num::f32_of(f64::from(n));
    fi / fn_
}

/// A UV sphere: `segs` around, `rings` top to bottom; 0 when segs < 3 or rings < 2.
pub fn build_sphere(radius: f32, segs: u32, rings: u32) -> i64 {
    if segs < 3 || rings < 2 {
        return 0;
    }
    let mut t = meshes();
    let Some(slot) = alloc_slot(&mut t, &STD_ATTRS) else {
        return 0;
    };
    let Some((floats, idx)) = grid_sizes(rings, segs) else {
        return give_back(&mut t, slot);
    };
    let s = &mut t[slot];
    if reserve(s, floats, idx).is_none() {
        return give_back(&mut t, slot);
    }
    let rings_n = usize::try_from(rings).unwrap_or(0);
    let segs_n = usize::try_from(segs).unwrap_or(0);
    for ri in 0..=rings_n {
        let v = ratio(ri, rings);
        let phi = v * std::f32::consts::PI;
        for si in 0..=segs_n {
            let u = ratio(si, segs);
            let theta = u * std::f32::consts::TAU;
            // the poles are set exactly: @sin(pi) in f32 is -8.7e-8, not 0
            let sp: f32 = if ri == 0 || ri == rings_n { 0.0 } else { phi.zsin() };
            let cp: f32 = if ri == 0 {
                1.0
            } else if ri == rings_n {
                -1.0
            } else {
                phi.zcos()
            };
            let nx = sp * theta.zcos();
            let ny = cp;
            let nz = sp * theta.zsin();
            s.verts.extend_from_slice(&[nx * radius, ny * radius, nz * radius, nx, ny, nz, u, v]);
        }
    }
    let row = segs + 1; // fits: grid_sizes checked it
    for ri in 0..rings {
        for si in 0..segs {
            let a = ri * row + si;
            let b = a + row;
            // counter-clockwise seen from outside
            push_tri(s, a, a + 1, b);
            push_tri(s, a + 1, b + 1, b);
        }
    }
    make_id(slot, s.generation)
}

/// A torus: ring radius R, tube radius r, `segs` around the ring and `sides` around the tube; the normal is exact,
/// from the tube's centre circle to the surface. 0 when segs or sides < 3 or a radius is not above 0.
pub fn build_torus(ring_r: f32, tube_r: f32, segs: u32, sides: u32) -> i64 {
    if segs < 3 || sides < 3 || ring_r <= 0.0 || tube_r <= 0.0 {
        return 0;
    }
    let mut t = meshes();
    let Some(slot) = alloc_slot(&mut t, &STD_ATTRS) else {
        return 0;
    };
    let Some((floats, idx)) = grid_sizes(segs, sides) else {
        return give_back(&mut t, slot);
    };
    let s = &mut t[slot];
    if reserve(s, floats, idx).is_none() {
        return give_back(&mut t, slot);
    }
    let segs_n = usize::try_from(segs).unwrap_or(0);
    let sides_n = usize::try_from(sides).unwrap_or(0);
    for si in 0..=segs_n {
        let u = ratio(si, segs);
        let theta = u * std::f32::consts::TAU; // around the ring
        let ct = theta.zcos();
        let st = theta.zsin();
        for vi in 0..=sides_n {
            let v = ratio(vi, sides);
            let phi = v * std::f32::consts::TAU; // around the tube
            let cp = phi.zcos();
            let sp = phi.zsin();
            let cx = ring_r * ct;
            let cz = ring_r * st;
            let px = (ring_r + tube_r * cp) * ct;
            let py = tube_r * sp;
            let pz = (ring_r + tube_r * cp) * st;
            let mut nx = px - cx;
            let ny = py;
            let mut nz = pz - cz;
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            if len > 0.0 {
                nx /= len;
                nz /= len;
            }
            s.verts.extend_from_slice(&[px, py, pz, nx, ny / len.max(1e-6), nz, u, v]);
        }
    }
    let row = sides + 1;
    for si in 0..segs {
        for vi in 0..sides {
            let a = si * row + vi;
            let b = a + row;
            push_tri(s, a, a + 1, b);
            push_tri(s, a + 1, b + 1, b);
        }
    }
    make_id(slot, s.generation)
}

/// A flat plane in XZ, facing +Y, centred at the origin.
pub fn build_plane(size: f32) -> i64 {
    let mut t = meshes();
    let Some(slot) = alloc_slot(&mut t, &STD_ATTRS) else {
        return 0;
    };
    let s = &mut t[slot];
    if reserve(s, 32, 6).is_none() {
        return give_back(&mut t, slot);
    }
    let h = size * 0.5;
    let pts: [[f32; 3]; 4] = [[-h, 0.0, h], [h, 0.0, h], [h, 0.0, -h], [-h, 0.0, -h]];
    let uvs: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for (i, pt) in pts.iter().enumerate() {
        s.verts.extend_from_slice(&[pt[0], pt[1], pt[2], 0.0, 1.0, 0.0, uvs[i][0], uvs[i][1]]);
    }
    push_tri(s, 0, 1, 2);
    push_tri(s, 0, 2, 3);
    make_id(slot, s.generation)
}

/// A mesh with a CUSTOM attribute layout from raw interleaved data: 1 to 8 attributes of 1 to 4 floats each, the
/// floats a whole number of vertices, every index below the vertex count; 0 otherwise.
pub fn build_custom(comps: &[u8], verts: &[f32], indices: &[u32]) -> i64 {
    if comps.is_empty() || comps.len() > MAX_ATTRS {
        return 0;
    }
    let mut attrs = Vec::with_capacity(comps.len());
    let mut stride: usize = 0;
    for &cc in comps {
        if !(1..=4).contains(&cc) {
            return 0;
        }
        attrs.push(Attr { name: "attr", comps: cc });
        stride += usize::from(cc);
    }
    if stride == 0 || verts.len() % stride != 0 {
        return 0;
    }
    let nverts = verts.len() / stride;
    for &ix in indices {
        if usize::try_from(ix).map_or(true, |i| i >= nverts) {
            return 0; // an index past the end is a refusal, not a crash
        }
    }
    let mut t = meshes();
    let Some(slot) = alloc_slot(&mut t, &attrs) else {
        return 0;
    };
    let s = &mut t[slot];
    if reserve(s, verts.len(), indices.len()).is_none() {
        return give_back(&mut t, slot);
    }
    s.verts.extend_from_slice(verts);
    s.indices.extend_from_slice(indices);
    make_id(slot, s.generation)
}

// ---------------------------------------------------------------- OBJ

#[derive(Clone, Copy, PartialEq)]
struct Key3 {
    v: u32,
    t: u32,
    n: u32,
}

/// OBJ indices are 1-based, and a NEGATIVE one counts back from the end; 0 and one past the end are refused.
fn parse_obj_index(s: &[u8], count: usize) -> Option<u32> {
    let i = parse_i64(s)?;
    let c = i64::try_from(count).ok()?;
    if i > 0 {
        if i > c {
            return None;
        }
        return u32::try_from(i).ok();
    }
    if i < 0 {
        let back = c + i + 1;
        if back < 1 {
            return None;
        }
        return u32::try_from(back).ok();
    }
    None
}

/// `v`, `v/t`, `v//n` or `v/t/n` (a part after the third is not read).
fn parse_index_triple(tok: &[u8], nv: usize, nt: usize, nn: usize) -> Option<Key3> {
    let mut it = tok.split(|&c| c == b'/');
    let vs = it.next()?;
    let ts = it.next();
    let ns = it.next();
    let v = parse_obj_index(vs, nv)?;
    let t = match ts {
        Some(x) if !x.is_empty() => parse_obj_index(x, nt)?,
        _ => 0,
    };
    let n = match ns {
        Some(x) if !x.is_empty() => parse_obj_index(x, nn)?,
        _ => 0,
    };
    Some(Key3 { v, t, n })
}

/// `std.mem.trim(u8, raw, " \t\r")`.
fn trim(raw: &[u8]) -> &[u8] {
    let is_space = |c: &u8| *c == b' ' || *c == b'\t' || *c == b'\r';
    let start = raw.iter().position(|c| !is_space(c)).unwrap_or(raw.len());
    let end = raw.iter().rposition(|c| !is_space(c)).map_or(start, |e| e + 1);
    &raw[start..end]
}

/// `n` floats from the tokens, or None when one is missing or is no float.
fn floats<'a>(it: &mut impl Iterator<Item = &'a [u8]>, out: &mut [f32]) -> Option<()> {
    for v in out.iter_mut() {
        *v = parse_f32(it.next()?)?;
    }
    Some(())
}

/// A Wavefront OBJ read from memory: v / vt / vn / f, each face triangulated as a fan, vertices deduplicated by their
/// (v, vt, vn) TRIPLE; missing normals are generated from the faces. 0 for a text with a bad line, or with no face.
pub fn load_obj(src: &[u8]) -> i64 {
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut nrm: Vec<[f32; 3]> = Vec::new();
    let mut uv: Vec<[f32; 2]> = Vec::new();
    let mut keys: Vec<Key3> = Vec::new();
    let mut tris: Vec<u32> = Vec::new();

    for raw in src.split(|&c| c == b'\n') {
        let line = trim(raw);
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        let mut it = line.split(|&c| c == b' ' || c == b'\t').filter(|t| !t.is_empty());
        let Some(tag) = it.next() else {
            continue;
        };
        if tag == b"v" {
            let mut v = [0.0f32; 3];
            if floats(&mut it, &mut v).is_none() {
                return 0;
            }
            pos.push(v);
        } else if tag == b"vn" {
            let mut v = [0.0f32; 3];
            if floats(&mut it, &mut v).is_none() {
                return 0;
            }
            nrm.push(v);
        } else if tag == b"vt" {
            let mut v = [0.0f32; 2];
            if floats(&mut it, &mut v).is_none() {
                return 0;
            }
            uv.push(v);
        } else if tag == b"f" {
            let mut face: Vec<u32> = Vec::new();
            for tok in it {
                let Some(k) = parse_index_triple(tok, pos.len(), uv.len(), nrm.len()) else {
                    return 0;
                };
                let found = match keys.iter().position(|kk| *kk == k) {
                    Some(ki) => ki,
                    None => {
                        keys.push(k);
                        keys.len() - 1
                    }
                };
                let Ok(f) = u32::try_from(found) else {
                    return 0;
                };
                face.push(f);
            }
            if face.len() < 3 {
                continue;
            }
            for i in 1..face.len() - 1 {
                tris.extend_from_slice(&[face[0], face[i], face[i + 1]]);
            }
        }
    }
    if keys.is_empty() || tris.is_empty() {
        return 0;
    }

    let mut t = meshes();
    let Some(slot) = alloc_slot(&mut t, &STD_ATTRS) else {
        return 0;
    };
    let s = &mut t[slot];
    if reserve(s, keys.len().saturating_mul(8), tris.len()).is_none() {
        return give_back(&mut t, slot);
    }
    for k in &keys {
        let p = pos[usize::try_from(k.v - 1).unwrap_or(0)];
        let n = if k.n > 0 { nrm[usize::try_from(k.n - 1).unwrap_or(0)] } else { [0.0, 0.0, 0.0] };
        let tc = if k.t > 0 { uv[usize::try_from(k.t - 1).unwrap_or(0)] } else { [0.0, 0.0] };
        s.verts.extend_from_slice(&[p[0], p[1], p[2], n[0], n[1], n[2], tc[0], tc[1]]);
    }
    s.indices.extend_from_slice(&tris);

    // a file without vn leaves every normal at zero, which shades to black: they are generated from the faces
    if nrm.is_empty() {
        generate_normals(s);
    }
    make_id(slot, s.generation)
}

fn generate_normals(s: &mut MeshSlot) {
    let stride = s.stride;
    let nverts = s.verts.len() / stride;
    for i in 0..nverts {
        s.verts[i * stride + 3] = 0.0;
        s.verts[i * stride + 4] = 0.0;
        s.verts[i * stride + 5] = 0.0;
    }
    let at = |x: u32| usize::try_from(x).unwrap_or(0) * stride;
    let mut i = 0;
    while i + 2 < s.indices.len() {
        let ia = at(s.indices[i]);
        let ib = at(s.indices[i + 1]);
        let ic = at(s.indices[i + 2]);
        let v = &s.verts;
        let ax = v[ia];
        let ay = v[ia + 1];
        let az = v[ia + 2];
        let ux = v[ib] - ax;
        let uy = v[ib + 1] - ay;
        let uz = v[ib + 2] - az;
        let vx = v[ic] - ax;
        let vy = v[ic + 1] - ay;
        let vz = v[ic + 2] - az;
        let nx = uy * vz - uz * vy;
        let ny = uz * vx - ux * vz;
        let nz = ux * vy - uy * vx;
        for ix in [ia, ib, ic] {
            s.verts[ix + 3] += nx;
            s.verts[ix + 4] += ny;
            s.verts[ix + 5] += nz;
        }
        i += 3;
    }
    for vi in 0..nverts {
        let nx = s.verts[vi * stride + 3];
        let ny = s.verts[vi * stride + 4];
        let nz = s.verts[vi * stride + 5];
        let l = (nx * nx + ny * ny + nz * nz).sqrt();
        if l > 0.0 {
            s.verts[vi * stride + 3] = nx / l;
            s.verts[vi * stride + 4] = ny / l;
            s.verts[vi * stride + 5] = nz / l;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cube_keeps_its_faces_apart() {
        let id = build_cube(2.0);
        assert_eq!(vertex_count(id), 24.0);
        assert_eq!(index_count(id), 36.0);
        assert_eq!(stride_floats(id), 8.0);
        assert_eq!(format_string(id).as_deref(), Some("3,3,2"));
        let v = vertex_data(id).unwrap_or_default();
        for p in v.chunks(8) {
            let m = p[0].abs().max(p[1].abs().max(p[2].abs()));
            assert!((m - 1.0).abs() < 1e-6);
        }
        assert_eq!(mesh_free(id), OK);
    }

    #[test]
    fn sphere_vertices_sit_at_the_radius() {
        let id = build_sphere(3.0, 12, 6);
        assert_eq!(vertex_count(id), 91.0);
        assert_eq!(index_count(id), 432.0);
        for p in vertex_data(id).unwrap_or_default().chunks(8) {
            let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            assert!((r - 3.0).abs() < 1e-4);
        }
        assert_eq!(mesh_free(id), OK);
        assert_eq!(build_sphere(1.0, u32::MAX, 2), 0);
    }

    #[test]
    fn the_descriptor_drives_the_format_string() {
        let verts = [0.0f32; 36];
        let id = build_custom(&[3, 3, 2, 4], &verts, &[0, 1, 2]);
        assert!(id != 0);
        assert_eq!(attr_count(id), 4.0);
        assert_eq!(stride_floats(id), 12.0);
        assert_eq!(format_string(id).as_deref(), Some("3,3,2,4"));
        assert_eq!(vertex_count(id), 3.0);
        assert_eq!(build_custom(&[3], &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], &[0, 1, 7]), 0);
        assert_eq!(mesh_free(id), OK);
    }

    #[test]
    fn obj_triples_dedupe_and_negative_indices_resolve() {
        let a = load_obj(b"# a quad\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 1\nf 1//1 2//1 3//1 4//1");
        assert_eq!(vertex_count(a), 4.0);
        assert_eq!(index_count(a), 6.0);
        let b = load_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 1\nf -4//-1 -3//-1 -2//-1 -1//-1");
        assert_eq!(vertex_data(a), vertex_data(b));
        let c = load_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3");
        for p in vertex_data(c).unwrap_or_default().chunks(8) {
            assert!((p[5] - 1.0).abs() < 1e-5);
        }
        for id in [a, b, c] {
            assert_eq!(mesh_free(id), OK);
            assert_eq!(mesh_free(id), STALE);
            assert_eq!(vertex_count(id), -1.0);
        }
    }
}
