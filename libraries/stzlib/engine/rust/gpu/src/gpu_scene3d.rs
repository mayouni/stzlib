//! engine/src/gpu_scene3d.zig at stzlib 9f08c4dec, part I of GPU-SPLIT-01: the 3D scene (GR3). A camera, a directional
//! light and a list of INSTANCES -- each a mesh, a colour and a transform -- rendered by one forward-lit pipeline
//! (directional plus ambient) into a depth-tested pass, every instance of one mesh drawn in ONE instanced call.
//!
//! Transform state is separate from render state: moving an instance rewrites the instance buffer and touches no mesh,
//! vertex buffer, material or pipeline, which `geometry_uploads` lets a guard prove. The vertex format comes from the
//! mesh's own attributes, so a mesh with an extra attribute gets its own pipeline variant.
//!
//! Binding contract of the 3D pipeline (group 0): @binding(0) storage Frame { viewProj, lightDir, lightColor, ambient
//! }, @binding(1) storage Instances { array<Instance { model, normalMat, color }> }, and with a scene material
//! @binding(2) its declared values and its textures from @binding(3).
//!
//! The Zig's file-level scene list is one static Mutex here. A function of this file holds it while it calls the
//! render pass machine (gpu_render), the meshes (gpu_mesh) and the core, none of which calls back into this file; the
//! device-close hook takes only this lock.
//!
//! Differences from the Zig column:
//! * a scene made in a slot a freed scene left keeps NOTHING of it: the Zig resets the camera, light, instances and
//!   witnesses but keeps the old scene's material, textures, GPU-driven flag, hierarchy depth and refused-cycle count;
//! * freeing a scene frees its material buffer too (the Zig leaves it allocated), and a closing device forgets it with
//!   the other device objects (the Zig keeps its id, which a later device could have given to another buffer);
//! * the material buffer's padding past the declared values (its size is rounded up to 16 bytes) is zeros, where the
//!   Zig copies whatever follows in its array -- for 37 or 38 values, 8 bytes past the array's end; a shader never
//!   reads that padding;
//! * a size the Zig converts with @intFromFloat where that stops the host (scene3dnew's NaN) is refused.

use crate::gpu::*;
use crate::gpu_math::{Camera, Mat4, Transform, Vec3};
use crate::{gpu_mesh, gpu_render, png_encode};
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_u32, f32_of, f64_of_u64, f64_of_usize};

/// The floats of the frame block: viewProj, lightDir, lightColor, ambient.
const FRAME_FLOATS: usize = 16 + 4 + 4 + 4;
/// The transpiler's colour and scalar limits: the most values a material declares.
pub const MAX_MAT_FLOATS: usize = 6 * 4 + 14;
/// The floats of one instance: model, normalMat, color.
const INSTANCE_FLOATS: usize = 16 + 16 + 4;
/// The longest material shader a scene keeps, in bytes.
const MAX_MAT_WGSL: usize = 8192;
/// The most textures a material binds.
const MAX_MAT_TEX: usize = 4;

/// The forward-lit shading: directional light plus ambient, the instance colour.
const WGSL_FORWARD: &str = concat!(
    "struct Frame {\n",
    "  viewProj: mat4x4<f32>,\n",
    "  lightDir: vec4<f32>,\n",
    "  lightColor: vec4<f32>,\n",
    "  ambient: vec4<f32>,\n",
    "}\n",
    "struct Instance {\n",
    "  model: mat4x4<f32>,\n",
    "  normalMat: mat4x4<f32>,\n",
    "  color: vec4<f32>,\n",
    "}\n",
    "@group(0) @binding(0) var<storage, read> frame: Frame;\n",
    "@group(0) @binding(1) var<storage, read> instances: array<Instance>;\n",
    "\n",
    "struct VSOut {\n",
    "  @builtin(position) pos: vec4<f32>,\n",
    "  @location(0) normal: vec3<f32>,\n",
    "  @location(1) color: vec4<f32>,\n",
    "}\n",
    "\n",
    "@vertex\n",
    "fn vmain(@location(0) position: vec3<f32>,\n",
    "         @location(1) normal: vec3<f32>,\n",
    "         @location(2) uv: vec2<f32>,\n",
    "         @builtin(instance_index) ii: u32) -> VSOut {\n",
    "  let inst = instances[ii];\n",
    "  var o: VSOut;\n",
    "  o.pos = frame.viewProj * inst.model * vec4<f32>(position, 1.0);\n",
    "  o.normal = normalize((inst.normalMat * vec4<f32>(normal, 0.0)).xyz);\n",
    "  o.color = inst.color;\n",
    "  return o;\n",
    "}\n",
    "\n",
    "@fragment\n",
    "fn fmain(in: VSOut) -> @location(0) vec4<f32> {\n",
    "  let n = normalize(in.normal);\n",
    "  let lambert = max(dot(n, -normalize(frame.lightDir.xyz)), 0.0);\n",
    "  let lit = frame.ambient.rgb + frame.lightColor.rgb * lambert;\n",
    "  return vec4<f32>(in.color.rgb * lit, in.color.a);\n",
    "}",
);

/// The same shading for a mesh carrying a fourth attribute, a vertex colour multiplied into the instance's.
const WGSL_FORWARD_VCOLOR: &str = concat!(
    "struct Frame {\n",
    "  viewProj: mat4x4<f32>,\n",
    "  lightDir: vec4<f32>,\n",
    "  lightColor: vec4<f32>,\n",
    "  ambient: vec4<f32>,\n",
    "}\n",
    "struct Instance {\n",
    "  model: mat4x4<f32>,\n",
    "  normalMat: mat4x4<f32>,\n",
    "  color: vec4<f32>,\n",
    "}\n",
    "@group(0) @binding(0) var<storage, read> frame: Frame;\n",
    "@group(0) @binding(1) var<storage, read> instances: array<Instance>;\n",
    "\n",
    "struct VSOut {\n",
    "  @builtin(position) pos: vec4<f32>,\n",
    "  @location(0) normal: vec3<f32>,\n",
    "  @location(1) color: vec4<f32>,\n",
    "}\n",
    "\n",
    "@vertex\n",
    "fn vmain(@location(0) position: vec3<f32>,\n",
    "         @location(1) normal: vec3<f32>,\n",
    "         @location(2) uv: vec2<f32>,\n",
    "         @location(3) vcolor: vec4<f32>,\n",
    "         @builtin(instance_index) ii: u32) -> VSOut {\n",
    "  let inst = instances[ii];\n",
    "  var o: VSOut;\n",
    "  o.pos = frame.viewProj * inst.model * vec4<f32>(position, 1.0);\n",
    "  o.normal = normalize((inst.normalMat * vec4<f32>(normal, 0.0)).xyz);\n",
    "  o.color = inst.color * vcolor;\n",
    "  return o;\n",
    "}\n",
    "\n",
    "@fragment\n",
    "fn fmain(in: VSOut) -> @location(0) vec4<f32> {\n",
    "  let n = normalize(in.normal);\n",
    "  let lambert = max(dot(n, -normalize(frame.lightDir.xyz)), 0.0);\n",
    "  let lit = frame.ambient.rgb + frame.lightColor.rgb * lambert;\n",
    "  return vec4<f32>(in.color.rgb * lit, in.color.a);\n",
    "}",
);

#[derive(Clone, Copy)]
struct Instance {
    mesh_id: i64,
    /// LOCAL, relative to the parent
    transform: Transform,
    /// render state, written by materials
    color: [f32; 4],
    /// the parent's 0-based index; -1 is no parent (local IS world)
    parent: i32,
}

/// A mesh's residency: uploaded once, reused every frame.
#[derive(Clone, Copy)]
struct MeshRes {
    mesh_id: i64,
    vbuf: i64,
    ibuf: i64,
    nindices: u32,
    /// one pipeline per target format (0 RGBA8 offscreen, 1 BGRA8 swapchain)
    pipe: [i64; 2],
    uploaded: bool,
}

struct Scene3d {
    w: u32,
    h: u32,
    clear: [f32; 4],
    camera: Camera,
    light_dir: Vec3,
    light_color: [f32; 3],
    ambient: [f32; 3],
    instances: Vec<Instance>,
    /// resolved each frame
    world: Vec<Mat4>,
    /// 0 flat, more for a real chain
    hierarchy_depth: u32,
    /// a parent loop is counted, never hung on
    cycles_refused: u32,
    res: Vec<MeshRes>,
    target: i64,
    depth: i64,
    /// a swapchain frame drawn into instead of `target`, for the length of one draw
    ext_target: i64,
    ext_tfmt: i32,
    frame_buf: i64,
    inst_buf: i64,
    /// transforms come from a compute kernel, not from the CPU's state
    gpu_driven: bool,
    mat_wgsl: Vec<u8>,
    mat_params: [f32; MAX_MAT_FLOATS],
    mat_param_count: usize,
    mat_buf: i64,
    /// the textures the material declared, in declaration order
    mat_tex: [i64; MAX_MAT_TEX],
    mat_tex_count: usize,
    /// increments only when mesh data is uploaded
    geometry_uploads: u64,
    /// increments every frame the CPU writes the instances
    transform_uploads: u64,
    last_draw_calls: u32,
    generation: u32,
    live: bool,
}

impl Scene3d {
    fn fresh(generation: u32) -> Scene3d {
        Scene3d {
            w: 0,
            h: 0,
            clear: [0.05, 0.06, 0.08, 1.0],
            camera: Camera::default(),
            light_dir: Vec3 { x: -0.4, y: -1.0, z: -0.5 },
            light_color: [1.0, 1.0, 1.0],
            ambient: [0.15, 0.15, 0.18],
            instances: Vec::new(),
            world: Vec::new(),
            hierarchy_depth: 0,
            cycles_refused: 0,
            res: Vec::new(),
            target: 0,
            depth: 0,
            ext_target: 0,
            ext_tfmt: 0,
            frame_buf: 0,
            inst_buf: 0,
            gpu_driven: false,
            mat_wgsl: Vec::new(),
            mat_params: [0.0; MAX_MAT_FLOATS],
            mat_param_count: 0,
            mat_buf: 0,
            mat_tex: [0; MAX_MAT_TEX],
            mat_tex_count: 0,
            geometry_uploads: 0,
            transform_uploads: 0,
            last_draw_calls: 0,
            generation,
            live: false,
        }
    }
}

struct Scenes {
    slots: Vec<Scene3d>,
    hooked: bool,
}

static SCENES: Mutex<Scenes> = Mutex::new(Scenes { slots: Vec::new(), hooked: false });

fn scenes() -> MutexGuard<'static, Scenes> {
    SCENES.lock().unwrap_or_else(|p| p.into_inner())
}

fn make_id(slot: usize, generation: u32) -> i64 {
    (i64::from(generation) << 32) | i64::try_from(slot + 1).expect("fewer than 2^32 scenes")
}

fn slot_of(g: &Scenes, id: i64) -> Option<usize> {
    let idx = id & 0xffff_ffff;
    let slot = usize::try_from(idx).ok()?.checked_sub(1)?;
    if slot >= g.slots.len() {
        return None;
    }
    let generation = u32::try_from((id >> 32) & 0xffff_ffff).ok()?;
    let s = &g.slots[slot];
    if !s.live || s.generation != generation { None } else { Some(slot) }
}

/// The scene with this id, when it is live.
fn scene_mut(g: &mut Scenes, id: i64) -> Option<&mut Scene3d> {
    let slot = slot_of(g, id)?;
    Some(&mut g.slots[slot])
}

/// The device is going away: its objects are gone with it, so forget their ids (the next render makes new ones).
fn forget_device_objects() {
    let mut g = scenes();
    for s in g.slots.iter_mut().filter(|s| s.live) {
        s.target = 0;
        s.depth = 0;
        s.ext_target = 0;
        s.frame_buf = 0;
        s.inst_buf = 0;
        s.mat_buf = 0;
        for r in &mut s.res {
            r.vbuf = 0;
            r.ibuf = 0;
            r.pipe = [0, 0];
            r.uploaded = false;
        }
    }
}

/// stzenginegpuscene3dnew(nW, nH): a scene of w x h pixels (1 to 16384 each); 0 for a size outside.
pub fn scene_new(w: f64, h: f64) -> Result<i64, String> {
    let mut g = scenes();
    if !g.hooked {
        register_device_close_hook(forget_device_objects);
        g.hooked = true;
    }
    if w < 1.0 || h < 1.0 || w > 16384.0 || h > 16384.0 {
        return Ok(0);
    }
    let wu = cut_u32(w, "the width")?;
    let hu = cut_u32(h, "the height")?;
    let slot = match g.slots.iter().position(|s| !s.live) {
        Some(i) => i,
        None => {
            g.slots.push(Scene3d::fresh(1));
            g.slots.len() - 1
        }
    };
    let generation = g.slots[slot].generation;
    let mut s = Scene3d::fresh(generation);
    s.w = wu;
    s.h = hu;
    s.live = true;
    g.slots[slot] = s;
    Ok(make_id(slot, generation))
}

/// stzenginegpuscene3dfree(nId): release the scene and its device objects; STALE for an id not live.
pub fn scene_free(id: i64) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    for r in &s.res {
        if r.vbuf != 0 {
            let _ = stz_gpu_buffer_free(r.vbuf);
        }
        if r.ibuf != 0 {
            let _ = stz_gpu_buffer_free(r.ibuf);
        }
    }
    for b in [s.frame_buf, s.inst_buf, s.mat_buf] {
        if b != 0 {
            let _ = stz_gpu_buffer_free(b);
        }
    }
    for t in [s.target, s.depth] {
        if t != 0 {
            let _ = stz_gpu_texture_free(t);
        }
    }
    let generation = s.generation.wrapping_add(1);
    *s = Scene3d::fresh(generation);
    OK
}

pub fn set_clear(id: i64, rgba: [f32; 4]) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    s.clear = rgba;
    OK
}

/// The camera; BAD_ARG unless 0 < near < far and 0 < fovy < 180 degrees.
pub fn set_camera(id: i64, eye: Vec3, target: Vec3, fovy_deg: f32, near: f32, far: f32) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    if near <= 0.0 || far <= near || fovy_deg <= 0.0 || fovy_deg >= 180.0 {
        return BAD_ARG;
    }
    s.camera.eye = eye;
    s.camera.target = target;
    s.camera.fovy_rad = fovy_deg * std::f32::consts::PI / 180.0;
    s.camera.near = near;
    s.camera.far = far;
    OK
}

pub fn set_light(id: i64, dir: Vec3, color: [f32; 3], ambient: [f32; 3]) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    s.light_dir = dir;
    s.light_color = color;
    s.ambient = ambient;
    OK
}

/// Add an instance; its 1-based index, or 0 for a scene not live or a mesh with no vertices.
pub fn add_instance(id: i64, mesh_id: i64, tr: Transform, color: [f32; 4]) -> f64 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return 0.0 };
    if gpu_mesh::vertex_count(mesh_id) <= 0.0 {
        return 0.0;
    }
    s.instances.push(Instance { mesh_id, transform: tr, color, parent: -1 });
    f64_of_usize(s.instances.len())
}

/// Write ONE instance's transform (1-based index): transform state and nothing else.
pub fn set_transform(id: i64, index: usize, tr: Transform) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    if index == 0 || index > s.instances.len() {
        return BAD_ARG;
    }
    s.instances[index - 1].transform = tr;
    OK
}

pub fn set_instance_color(id: i64, index: usize, color: [f32; 4]) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    if index == 0 || index > s.instances.len() {
        return BAD_ARG;
    }
    s.instances[index - 1].color = color;
    OK
}

/// A transpiled material for the whole scene: its WGSL (empty clears it back to the built-in shading) and the values
/// of its declared colours (4 floats each, in declaration order) then scalars. Drops the bound textures (the old
/// shader's) and the residency (the next render builds against the new shader).
pub fn set_material(id: i64, wgsl: &[u8], params: &[f32]) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    if wgsl.len() > MAX_MAT_WGSL || params.len() > MAX_MAT_FLOATS {
        return BAD_ARG;
    }
    s.mat_wgsl = wgsl.to_vec();
    s.mat_params[..params.len()].copy_from_slice(params);
    s.mat_param_count = params.len();
    s.mat_tex_count = 0;
    for r in &mut s.res {
        r.uploaded = false;
    }
    OK
}

/// The textures the material declared, in declaration order; STALE for a texture not live (the ones before it are
/// written, the count is not).
pub fn set_material_textures(id: i64, ids: &[i64]) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    if ids.len() > MAX_MAT_TEX {
        return BAD_ARG;
    }
    for (i, &t) in ids.iter().enumerate() {
        if raw_texture(t).is_none() {
            return STALE;
        }
        s.mat_tex[i] = t;
    }
    s.mat_tex_count = ids.len();
    OK
}

pub fn material_texture_count(id: i64) -> i32 {
    let g = scenes();
    slot_of(&g, id).map_or(-1, |slot| i32::try_from(g.slots[slot].mat_tex_count).expect("at most 4 textures"))
}

pub fn has_material(id: i64) -> i32 {
    let g = scenes();
    slot_of(&g, id).map_or(-1, |slot| i32::from(!g.slots[slot].mat_wgsl.is_empty()))
}

/// The instance buffer's id, for a compute kernel to write transforms into; 0 until the scene has rendered once.
pub fn instance_buffer(id: i64) -> i64 {
    let g = scenes();
    slot_of(&g, id).map_or(0, |slot| g.slots[slot].inst_buf)
}

/// One instance's stride in floats (model 16, normalMat 16, color 4).
pub fn instance_stride_floats() -> f64 {
    f64_of_usize(INSTANCE_FLOATS)
}

/// GPU-driven: the scene stops rewriting the instance buffer from its CPU transforms (the first render still seeds
/// it).
pub fn set_gpu_driven(id: i64, on: bool) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    s.gpu_driven = on;
    OK
}

pub fn is_gpu_driven(id: i64) -> i32 {
    let g = scenes();
    slot_of(&g, id).map_or(-1, |slot| i32::from(g.slots[slot].gpu_driven))
}

/// [instances, meshes resident, draw calls of the last render, geometry uploads, transform uploads].
pub fn stats(id: i64) -> Option<[f64; 5]> {
    let g = scenes();
    let s = &g.slots[slot_of(&g, id)?];
    Some([
        f64_of_usize(s.instances.len()),
        f64_of_usize(s.res.len()),
        f64::from(s.last_draw_calls),
        f64_of_u64(s.geometry_uploads),
        f64_of_u64(s.transform_uploads),
    ])
}

// ---- the hierarchy ------------------------------------------------------------------------------------------------------

/// Each instance's WORLD transform from its local one and its parent's world: an explicit stack walks each parent
/// chain and composes on the way back down, O(n) whatever the order instances were added in. A parent cycle cannot
/// resolve: its instance falls back to its local transform and the refusal is counted, never hung on.
fn resolve_world(s: &mut Scene3d) {
    let n = s.instances.len();
    s.world.clear();
    s.world.resize(n, Mat4::identity());
    let mut level = vec![-1_i32; n]; // -1 not resolved yet, -2 on the path being climbed
    let mut stack: Vec<usize> = Vec::with_capacity(n);
    for start in 0..n {
        if level[start] >= 0 {
            continue;
        }
        stack.clear();
        let mut cur = start;
        // climb to an ancestor already resolved, or a root
        loop {
            let p = s.instances[cur].parent;
            let Ok(pi) = usize::try_from(p) else {
                s.world[cur] = s.instances[cur].transform.to_mat4();
                level[cur] = 0;
                break;
            };
            if pi >= n || pi == cur {
                s.world[cur] = s.instances[cur].transform.to_mat4();
                level[cur] = 0;
                s.cycles_refused += 1;
                break;
            }
            if level[pi] >= 0 {
                // the parent is known; cur must still be composed
                stack.push(cur);
                break;
            }
            // a cycle: this instance is already on the path being climbed
            if level[cur] == -2 {
                s.world[cur] = s.instances[cur].transform.to_mat4();
                level[cur] = 0;
                s.cycles_refused += 1;
                break;
            }
            level[cur] = -2;
            stack.push(cur);
            cur = pi;
        }
        // walk back down, composing parent_world * local
        while let Some(i) = stack.pop() {
            let p = s.instances[i].parent;
            match usize::try_from(p) {
                Ok(pi) if pi < n && level[pi] >= 0 => {
                    s.world[i] = s.world[pi].mul(s.instances[i].transform.to_mat4());
                    level[i] = level[pi] + 1;
                }
                _ => {
                    s.world[i] = s.instances[i].transform.to_mat4();
                    level[i] = 0;
                }
            }
        }
    }
    let maxlvl = level.iter().copied().max().unwrap_or(0).max(0);
    s.hierarchy_depth = u32::try_from(maxlvl).expect("a non-negative level");
}

/// stzenginegpuscene3dsetparent(nId, nIndex, nParent): instance index follows instance parent (both 1-based); -1 clears
/// the parent. BAD_ARG for an index outside the instances or an instance made its own parent.
pub fn set_parent(id: i64, index: i32, parent: i32) -> i32 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return STALE };
    let n = s.instances.len();
    let i = usize::try_from((index - 1).max(0)).expect("a non-negative index");
    if index < 1 || i >= n {
        return BAD_ARG;
    }
    if parent != -1 {
        let p = usize::try_from((parent - 1).max(0)).expect("a non-negative index");
        if parent < 1 || p >= n {
            return BAD_ARG;
        }
        if p == i {
            return BAD_ARG; // its own parent is never meaningful
        }
        s.instances[i].parent = parent - 1;
    } else {
        s.instances[i].parent = -1;
    }
    OK
}

/// stzenginegpuscene3dhierarchydepth(nId): the depth of the deepest chain, resolved now; -1 for a scene not live.
pub fn hierarchy_depth(id: i64) -> f64 {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return -1.0 };
    resolve_world(s);
    f64::from(s.hierarchy_depth)
}

/// stzenginegpuscene3dcyclesrefused(nId): parent cycles refused so far, counted on every resolve; -1 for a scene not
/// live.
pub fn cycles_refused(id: i64) -> f64 {
    let g = scenes();
    slot_of(&g, id).map_or(-1.0, |slot| f64::from(g.slots[slot].cycles_refused))
}

/// An instance's resolved world position (1-based index): STALE or BAD_ARG as the status, or the position.
pub fn world_position(id: i64, index: i32) -> Result<[f32; 3], i32> {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return Err(STALE) };
    let i = usize::try_from((index - 1).max(0)).expect("a non-negative index");
    if index < 1 || i >= s.instances.len() {
        return Err(BAD_ARG);
    }
    resolve_world(s);
    let m = s.world[i].m;
    Ok([m[12], m[13], m[14]])
}

// ---- render -------------------------------------------------------------------------------------------------------------

/// Create-or-reuse a device buffer of at least `bytes`. It grows only: a smaller request keeps the buffer. 0 when no
/// buffer could be made.
fn ensure_buffer(cur: i64, bytes: usize) -> i64 {
    let mut id = cur;
    if id != 0 {
        let sz = stz_gpu_buffer_size(id);
        if sz < 0.0 {
            id = 0;
        } else if sz < f64_of_usize(bytes) {
            let _ = stz_gpu_buffer_free(id);
            id = 0;
        }
    }
    if id == 0 {
        id = stz_gpu_buffer_new(f64_of_usize(bytes)).unwrap_or(0);
    }
    id
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

fn u32_bytes(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

/// The shader a mesh is drawn with: the scene's material, or the built-in forward shading (with vertex colour when the
/// mesh carries a fourth attribute).
fn shader_for(s: &Scene3d, mesh_id: i64) -> Vec<u8> {
    if !s.mat_wgsl.is_empty() {
        s.mat_wgsl.clone()
    } else if gpu_mesh::attr_count(mesh_id) >= 4.0 {
        WGSL_FORWARD_VCOLOR.as_bytes().to_vec()
    } else {
        WGSL_FORWARD.as_bytes().to_vec()
    }
}

/// The pipeline of a mesh for a target format: blend 0, depth and back-face culling on.
fn pipeline_for(s: &Scene3d, mesh_id: i64, fmt: &str, tfmt: i32) -> i64 {
    let wgsl = shader_for(s, mesh_id);
    gpu_render::stz_gpu_render_pipeline_fmt(&wgsl, fmt.as_bytes(), 0.0, 1.0, 1.0, f64::from(tfmt)).unwrap_or(0)
}

/// Upload a mesh ONCE and keep it: its INDEX in s.res, or None. Resident geometry asked for a new target format
/// compiles the one missing pipeline and is not uploaded again.
fn residency_for(s: &mut Scene3d, mesh_id: i64, tfmt: i32) -> Option<usize> {
    let ti = usize::from(tfmt == gpu_render::TFMT_BGRA8);
    for i in 0..s.res.len() {
        let r = s.res[i];
        if r.mesh_id != mesh_id || !r.uploaded {
            continue;
        }
        if r.pipe[ti] != 0 {
            return Some(i);
        }
        let f2 = gpu_mesh::format_string(mesh_id)?;
        let p2 = pipeline_for(s, mesh_id, &f2, tfmt);
        if p2 == 0 {
            return None;
        }
        s.res[i].pipe[ti] = p2;
        return Some(i);
    }
    let verts = gpu_mesh::vertex_data(mesh_id)?;
    let idx = gpu_mesh::index_data(mesh_id)?;
    if verts.is_empty() || idx.is_empty() {
        return None;
    }
    let fmt = gpu_mesh::format_string(mesh_id)?;
    let pipe = pipeline_for(s, mesh_id, &fmt, tfmt);
    if pipe == 0 {
        return None;
    }
    let ri = match s.res.iter().rposition(|r| r.mesh_id == mesh_id) {
        Some(i) => i,
        None => {
            s.res.push(MeshRes { mesh_id, vbuf: 0, ibuf: 0, nindices: 0, pipe: [0, 0], uploaded: false });
            s.res.len() - 1
        }
    };
    let r = &mut s.res[ri];
    r.vbuf = ensure_buffer(r.vbuf, verts.len() * 4);
    r.ibuf = ensure_buffer(r.ibuf, idx.len() * 4);
    if r.vbuf == 0 || r.ibuf == 0 {
        return None;
    }
    if stz_gpu_buffer_write(r.vbuf, &f32_bytes(&verts)) != OK {
        return None;
    }
    if stz_gpu_buffer_write(r.ibuf, &u32_bytes(&idx)) != OK {
        return None;
    }
    r.nindices = u32::try_from(idx.len()).ok()?;
    r.pipe[ti] = pipe;
    r.uploaded = true;
    s.geometry_uploads += 1;
    Some(ri)
}

/// A texture of the scene's size, or 0: the one held when its size still matches, else a new one.
fn sized_texture(cur: i64, w: u32, h: u32, kind: i32) -> i64 {
    let mut t = cur;
    if t != 0 && (stz_gpu_texture_width(t) != f64::from(w) || stz_gpu_texture_height(t) != f64::from(h)) {
        let _ = stz_gpu_texture_free(t);
        t = 0;
    }
    if t == 0 {
        t = stz_gpu_texture_new(f64::from(w), f64::from(h), f64::from(kind)).unwrap_or(0);
    }
    t
}

struct Group {
    res_index: usize,
    first: usize,
    count: usize,
}

fn render_to_target(s: &mut Scene3d) -> bool {
    if stz_gpu_is_available() == 0 {
        count_fallback();
        return false;
    }
    if s.instances.is_empty() {
        return false;
    }
    let tfmt = if s.ext_target != 0 { s.ext_tfmt } else { gpu_render::TFMT_RGBA8 };
    if s.ext_target == 0 {
        // a target that no longer matches the scene's size is as unusable as a stale one
        s.target = sized_texture(s.target, s.w, s.h, TEX_TARGET);
        if s.target == 0 {
            return false;
        }
    }
    let draw_target = if s.ext_target != 0 { s.ext_target } else { s.target };
    let ti = usize::from(tfmt == gpu_render::TFMT_BGRA8);
    // the depth buffer must match the colour target's size
    s.depth = sized_texture(s.depth, s.w, s.h, TEX_DEPTH);
    if s.depth == 0 {
        return false;
    }

    // the frame's constants
    let aspect = f32_of(f64::from(s.w)) / f32_of(f64::from(s.h));
    let vp = s.camera.view_projection(aspect);
    let mut frame = [0.0_f32; FRAME_FLOATS];
    frame[..16].copy_from_slice(&vp.m);
    let ld = s.light_dir.normalize();
    frame[16] = ld.x;
    frame[17] = ld.y;
    frame[18] = ld.z;
    frame[19] = 0.0;
    frame[20..23].copy_from_slice(&s.light_color);
    frame[23] = 1.0;
    frame[24..27].copy_from_slice(&s.ambient);
    frame[27] = 1.0;
    s.frame_buf = ensure_buffer(s.frame_buf, FRAME_FLOATS * 4);
    if s.frame_buf == 0 {
        return false;
    }
    if stz_gpu_buffer_write(s.frame_buf, &f32_bytes(&frame)) != OK {
        return false;
    }

    // instances ordered by mesh, so each mesh draws in ONE instanced call
    let mut seen: Vec<i64> = Vec::new();
    for inst in &s.instances {
        if !seen.contains(&inst.mesh_id) {
            seen.push(inst.mesh_id);
        }
    }
    let mut order: Vec<usize> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    for &mid in &seen {
        let Some(ri) = residency_for(s, mid, tfmt) else { continue };
        let first = order.len();
        for (i, inst) in s.instances.iter().enumerate() {
            if inst.mesh_id == mid {
                order.push(i);
            }
        }
        let count = order.len() - first;
        if count > 0 {
            groups.push(Group { res_index: ri, first, count });
        }
    }
    if order.is_empty() {
        return false;
    }

    resolve_world(s);
    let mut idata = vec![0.0_f32; order.len() * INSTANCE_FLOATS];
    for (dst_i, &src_i) in order.iter().enumerate() {
        let inst = s.instances[src_i];
        let model = s.world[src_i];
        let nrm = model.normal_matrix();
        let base = dst_i * INSTANCE_FLOATS;
        idata[base..base + 16].copy_from_slice(&model.m);
        idata[base + 16..base + 32].copy_from_slice(&nrm.m);
        idata[base + 32..base + 36].copy_from_slice(&inst.color);
    }
    let ibytes = idata.len() * 4;
    let had_buffer = s.inst_buf != 0;
    s.inst_buf = ensure_buffer(s.inst_buf, ibytes);
    if s.inst_buf == 0 {
        return false;
    }
    // a GPU-driven scene keeps what a kernel wrote; the first render, and a buffer made again, are seeded
    if !s.gpu_driven || !had_buffer {
        if stz_gpu_buffer_write(s.inst_buf, &f32_bytes(&idata)) != OK {
            return false;
        }
        s.transform_uploads += 1;
    }

    // a material's declared values ride a third storage buffer at @2, its size rounded to 16 (a struct of vec4s)
    let mut nbufs = 2;
    if !s.mat_wgsl.is_empty() {
        let raw = (s.mat_param_count * 4).max(4);
        let mbytes = raw.div_ceil(16) * 16;
        s.mat_buf = ensure_buffer(s.mat_buf, mbytes);
        if s.mat_buf == 0 {
            return false;
        }
        let mut vals = vec![0.0_f32; mbytes / 4];
        vals[..s.mat_param_count].copy_from_slice(&s.mat_params[..s.mat_param_count]);
        if stz_gpu_buffer_write(s.mat_buf, &f32_bytes(&vals)) != OK {
            return false;
        }
        nbufs = 3;
    }

    let c = s.clear;
    if gpu_render::stz_gpu_render_begin3d(draw_target, s.depth, f64::from(c[0]), f64::from(c[1]), f64::from(c[2]), f64::from(c[3])) != OK {
        return false;
    }
    let bufs = [s.frame_buf, s.inst_buf, s.mat_buf];
    let mut draws: u32 = 0;
    for gr in &groups {
        // one mesh's instances are contiguous in the buffer; firstInstance shifts the instance index onto its slice
        let r = s.res[gr.res_index];
        let st = gpu_render::stz_gpu_render_draw_bound_tex(
            r.pipe[ti],
            r.vbuf,
            r.ibuf,
            f64::from(r.nindices),
            f64_of_usize(gr.count),
            f64_of_usize(gr.first),
            &bufs[..nbufs],
            &s.mat_tex[..s.mat_tex_count],
        );
        if st == OK {
            draws += 1;
        }
    }
    if gpu_render::stz_gpu_render_end() != OK {
        return false;
    }
    s.last_draw_calls = draws;
    true
}

/// stzenginegpuscene3ddrawtotarget(nId, nTarget, nFormat, nW, nH): draw the scene straight into a target (a swapchain
/// frame) of format 0 RGBA8 or 1 BGRA8; a w and h both nonzero resize the scene first. 1 drawn, 0 not.
pub fn draw_to_target(id: i64, target_id: i64, tfmt: i32, w: u32, h: u32) -> bool {
    let mut g = scenes();
    let Some(s) = scene_mut(&mut g, id) else { return false };
    if w != 0 && h != 0 && (w != s.w || h != s.h) {
        s.w = w;
        s.h = h; // the camera's aspect ratio comes from these each frame
    }
    s.ext_target = target_id;
    s.ext_tfmt = tfmt;
    let drawn = render_to_target(s);
    s.ext_target = 0;
    s.ext_tfmt = 0;
    drawn
}

/// The scene rendered and read back: tight RGBA8 rows, or None.
pub fn to_pixels(id: i64) -> Option<Vec<u8>> {
    let mut g = scenes();
    let s = scene_mut(&mut g, id)?;
    pixels_of(s)
}

fn pixels_of(s: &mut Scene3d) -> Option<Vec<u8>> {
    if !render_to_target(s) {
        return None;
    }
    let w = usize::try_from(s.w).ok()?;
    let h = usize::try_from(s.h).ok()?;
    let (st, px) = gpu_render::stz_gpu_target_read(s.target, w * h * 4);
    if st != OK { None } else { Some(px) }
}

/// The scene rendered, read back and encoded as PNG (zlib level 1 unless 1 to 9 is asked), or None.
pub fn to_png(id: i64, level: i32) -> Option<Vec<u8>> {
    let mut g = scenes();
    let s = scene_mut(&mut g, id)?;
    let px = pixels_of(s)?;
    png_encode::png_encode(s.w, s.h, &px, level).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu_math::Quat;

    fn cube() -> i64 {
        let id = gpu_mesh::build_cube(1.0);
        assert!(id > 0);
        id
    }

    fn at(x: f32, y: f32, z: f32) -> Transform {
        Transform { position: Vec3::new(x, y, z), rotation: Quat::default(), ..Transform::default() }
    }

    #[test]
    fn hierarchy() {
        let m = cube();
        let s = scene_new(8.0, 8.0).unwrap();
        assert!(s != 0);
        assert_eq!(add_instance(s, m, at(1.0, 0.0, 0.0), [1.0; 4]), 1.0);
        assert_eq!(add_instance(s, m, at(0.0, 2.0, 0.0), [1.0; 4]), 2.0);
        assert_eq!(add_instance(s, m, at(0.0, 0.0, 3.0), [1.0; 4]), 3.0);
        assert_eq!(hierarchy_depth(s), 0.0);
        assert_eq!(set_parent(s, 2, 1), OK);
        assert_eq!(set_parent(s, 3, 2), OK);
        assert_eq!(set_parent(s, 3, 3), BAD_ARG);
        assert_eq!(set_parent(s, 4, 1), BAD_ARG);
        assert_eq!(hierarchy_depth(s), 2.0);
        assert_eq!(world_position(s, 3), Ok([1.0, 2.0, 3.0]));
        // a cycle: 1 -> 3 -> 2 -> 1
        assert_eq!(set_parent(s, 1, 3), OK);
        let _ = hierarchy_depth(s);
        assert_eq!(cycles_refused(s), 1.0);
        assert_eq!(set_parent(s, 1, -1), OK);
        assert_eq!(world_position(s, 0), Err(BAD_ARG));
        assert_eq!(scene_free(s), OK);
        assert_eq!(scene_free(s), STALE);
        assert_eq!(world_position(s, 1), Err(STALE));
    }

    #[test]
    fn state_without_a_device() {
        let m = cube();
        assert_eq!(scene_new(0.0, 8.0), Ok(0));
        assert_eq!(scene_new(16385.0, 8.0), Ok(0));
        assert!(scene_new(f64::NAN, 8.0).is_err());
        let s = scene_new(4.0, 4.0).unwrap();
        assert_eq!(set_camera(s, Vec3::new(0.0, 0.0, 5.0), Vec3::default(), 45.0, 0.0, 10.0), BAD_ARG);
        assert_eq!(set_camera(s, Vec3::new(0.0, 0.0, 5.0), Vec3::default(), 180.0, 0.1, 10.0), BAD_ARG);
        assert_eq!(set_camera(s, Vec3::new(0.0, 0.0, 5.0), Vec3::default(), 45.0, 0.1, 10.0), OK);
        assert_eq!(add_instance(s, 0, at(0.0, 0.0, 0.0), [1.0; 4]), 0.0);
        assert_eq!(add_instance(s, m, at(0.0, 0.0, 0.0), [1.0; 4]), 1.0);
        assert_eq!(set_transform(s, 2, at(0.0, 0.0, 0.0)), BAD_ARG);
        assert_eq!(set_instance_color(s, 1, [0.5; 4]), OK);
        assert_eq!(has_material(s), 0);
        assert_eq!(set_material(s, b"fn x() {}", &[1.0, 2.0]), OK);
        assert_eq!(has_material(s), 1);
        assert_eq!(set_material(s, &[b' '; 8193], &[]), BAD_ARG);
        assert_eq!(set_material_textures(s, &[1, 2, 3, 4, 5]), BAD_ARG);
        assert_eq!(set_material_textures(s, &[7]), STALE);
        assert_eq!(material_texture_count(s), 0);
        assert_eq!(set_gpu_driven(s, true), OK);
        assert_eq!(is_gpu_driven(s), 1);
        assert_eq!(stats(s), Some([1.0, 0.0, 0.0, 0.0, 0.0]));
        assert_eq!(to_pixels(s), None);
        assert!(!draw_to_target(s, 5, 0, 0, 0));
        assert_eq!(instance_buffer(s), 0);
        assert_eq!(scene_free(s), OK);
        // the slot again: nothing of the freed scene
        let s2 = scene_new(4.0, 4.0).unwrap();
        assert_eq!(has_material(s2), 0);
        assert_eq!(is_gpu_driven(s2), 0);
        assert_eq!(instance_stride_floats(), 36.0);
        assert_eq!(scene_free(s2), OK);
    }

    fn scaled(x: f32, y: f32, z: f32, k: f32) -> Transform {
        Transform { position: Vec3::new(x, y, z), scale: Vec3::new(k, k, k), ..Transform::default() }
    }

    /// The hand-worked values of the guard's scene I3, through the port's own functions.
    #[test]
    fn the_guards_hierarchy_by_hand() {
        let m = cube();
        let s = scene_new(8.0, 8.0).unwrap();
        for p in [(1.0, 0.0, 0.0), (0.0, 2.0, 0.0), (0.0, 0.0, 3.0)] {
            add_instance(s, m, at(p.0, p.1, p.2), [1.0; 4]);
        }
        assert_eq!((set_parent(s, 2, 1), set_parent(s, 3, 2)), (OK, OK));
        assert_eq!(add_instance(s, m, scaled(0.0, 0.0, 0.0, 2.0), [1.0; 4]), 4.0);
        assert_eq!(set_parent(s, 1, 4), OK);
        assert_eq!(hierarchy_depth(s), 3.0);
        assert_eq!(world_position(s, 3), Ok([2.0, 4.0, 6.0]));
        assert_eq!(set_parent(s, 1, -1), OK);
        assert_eq!(hierarchy_depth(s), 2.0);
        // A <-> B: A first (1, 0, 0), then B = (1, 2, 0), then A = (2, 2, 0) at level 2; one refusal per resolve
        assert_eq!(set_parent(s, 1, 2), OK);
        assert_eq!(hierarchy_depth(s), 2.0);
        assert_eq!(cycles_refused(s), 1.0);
        assert_eq!(world_position(s, 1), Ok([2.0, 2.0, 0.0]));
        assert_eq!(cycles_refused(s), 2.0);
        assert_eq!(world_position(s, 3), Ok([1.0, 2.0, 3.0]));
        assert_eq!(cycles_refused(s), 3.0);
        assert_eq!(scene_free(s), OK);
    }
}
