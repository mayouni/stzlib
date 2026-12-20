//! Part E (GPU-SPLIT-01): the op library, ported from engine/src/gpu_ops.zig at stzlib 9f08c4dec function for
//! function. Ops take buffer ids of the lifecycle layer, never host arrays; each is submit-only but the reductions,
//! which read back their per-workgroup partials and fold them in f64 in ascending order on the CPU.
//!
//! Every kernel text is the Zig's byte for byte: the fixed ones as constants, the matmul family built at run time once
//! per (variant, bias, f16) and kept for the process (SUBSTRATE-COMPTIME-01), from the same pieces in the same order.
//! Binding contract (the ops family): @binding(0) the tile uniform, @binding(1) the op's params (16 bytes here),
//! @binding(2..) the data buffers in call order. The ops family's dispatch, buffers and size checks are this crate's
//! `helpers`, which stz_gpu's part F reads too, as gpu_ops.zig's are the same helpers in the Zig.
//!
//! One source for stz_gpu (which re-exports this module as `gpu_ops`) and stz_neural (GPUOPS-SHARED-01): each library
//! keeps its own variant table, as each Zig DLL compiles its own gpu_ops.zig.
//!
//! The variant table (op, m-class, n-class, d-class) -> variant is a static Mutex (the Zig's file-level list). The Zig
//! keys an op by the Wyhash of its name; the name's bytes are kept here, which answers the same for every pair of
//! names whose hashes differ.
//!
//! Numbers: a count the Zig cuts with @intFromFloat after the device gate is cut here toward zero by stz_gpucore's
//! num, and REFUSED where the Zig stops the host (NaN, an infinity, past the type), at the same point; a product of
//! counts that would overflow (the Zig's ReleaseSafe stops there) is refused too.

use crate::helpers::{check_bytes, compile, dispatch_p, free_buffer, new_buffer, no_device};
use stz_gpucore::gpu;
use std::sync::{Mutex, MutexGuard, OnceLock};
use stz_gpucore::num::{cut_usize, f32_of, f64_of_usize};

/// elementwise/reduction workgroup width
const WG: usize = 256;
/// matmul/pairdist tile edge
const TILE: usize = 16;

type Res<T> = Result<T, String>;

// ---------------------------------------------------------------- helpers

/// Every op's first gate: no device means FALLBACK, counted here.
fn gate_available() -> i32 {
    if no_device() { gpu::FALLBACK } else { gpu::OK }
}

fn past(what: &str) -> String {
    format!("{what} passes the machine's sizes (the Zig's ReleaseSafe arithmetic stops the host there)")
}

/// a * b, refused where the Zig's ReleaseSafe multiplication stops the host
pub fn mul(a: usize, b: usize, what: &str) -> Res<usize> {
    a.checked_mul(b).ok_or_else(|| past(what))
}

/// Validate a buffer id can hold `n` f32 elements: OK / STALE / BAD_ARG.
fn check_buf(id: i64, n: usize) -> Res<i32> {
    Ok(check_bytes(id, Some(mul(n, 4, "the element count times 4")?)))
}

fn ceil_div(a: usize, b: usize) -> usize {
    a.div_ceil(b)
}

/// A count as the u32 field of a params blob (the Zig's @intCast, which stops the host past u32).
pub fn u32_field(n: usize, what: &str) -> Res<u32> {
    u32::try_from(n).map_err(|_| format!("{what} is {n}, past a u32 (the Zig's @intCast stops the host there)"))
}

/// The 16 bytes of one of the Zig's `extern struct`s of four 32-bit fields, little-endian.
pub fn params4(w: [u32; 4]) -> [u8; 16] {
    let mut b = [0u8; 16];
    for (o, x) in b.chunks_exact_mut(4).zip(w) {
        o.copy_from_slice(&x.to_le_bytes());
    }
    b
}

/// The kernel's failure status: FALLBACK when the device went, GPU_ERROR otherwise.
fn no_kernel() -> i32 {
    if gpu::stz_gpu_is_available() == 0 { gpu::FALLBACK } else { gpu::GPU_ERROR }
}

// the shared preamble every ops kernel starts with
macro_rules! ops_prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }
@group(0) @binding(0) var<uniform> tile : StzTile;
"
    };
}

// ---------------------------------------------------------------- elementwise

const WGSL_AXPBY: &str = concat!(
    ops_prelude!(),
    "struct P { n : u32, pad : u32, alpha : f32, beta : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a : array<f32>;
@group(0) @binding(3) var<storage, read> b : array<f32>;
@group(0) @binding(4) var<storage, read_write> outv : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i < p.n) { outv[i] = p.alpha * a[i] + p.beta * b[i]; }
}"
);

const WGSL_MUL: &str = concat!(
    ops_prelude!(),
    "struct P { n : u32, pad : u32, alpha : f32, beta : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a : array<f32>;
@group(0) @binding(3) var<storage, read> b : array<f32>;
@group(0) @binding(4) var<storage, read_write> outv : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i < p.n) { outv[i] = a[i] * b[i]; }
}"
);

const WGSL_SCALE_INPLACE: &str = concat!(
    ops_prelude!(),
    "struct P { n : u32, pad : u32, alpha : f32, beta : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read_write> v : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i < p.n) { v[i] = v[i] * p.alpha; }
}"
);

/// EwParams { n: u32, pad: u32, alpha: f32, beta: f32 }
fn ew_params(n: u32, alpha: f64, beta: f64) -> [u8; 16] {
    params4([n, 0, f32_of(alpha).to_bits(), f32_of(beta).to_bits()])
}

/// out = alpha*a + beta*b, elementwise over n f32s. out must be distinct.
pub fn stz_gpu_op_axpby(alpha: f64, a: i64, beta: f64, b: i64, out: i64, nf: f64) -> Res<i32> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok(gate);
    }
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok(gpu::BAD_ARG);
    }
    for id in [a, b, out] {
        let st = check_buf(id, n)?;
        if st != gpu::OK {
            return Ok(st);
        }
    }
    let kern = compile(WGSL_AXPBY);
    if kern == 0 {
        return Ok(no_kernel());
    }
    let p = ew_params(u32_field(n, "the count")?, alpha, beta);
    Ok(dispatch_p(kern, &p, &[a, b, out], ceil_div(n, WG)))
}

/// out = a .* b (Hadamard), elementwise over n f32s. out must be distinct.
pub fn stz_gpu_op_mul(a: i64, b: i64, out: i64, nf: f64) -> Res<i32> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok(gate);
    }
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok(gpu::BAD_ARG);
    }
    for id in [a, b, out] {
        let st = check_buf(id, n)?;
        if st != gpu::OK {
            return Ok(st);
        }
    }
    let kern = compile(WGSL_MUL);
    if kern == 0 {
        return Ok(no_kernel());
    }
    let p = ew_params(u32_field(n, "the count")?, 0.0, 0.0);
    Ok(dispatch_p(kern, &p, &[a, b, out], ceil_div(n, WG)))
}

/// v *= alpha, in place over n f32s.
pub fn stz_gpu_op_scale_inplace(v: i64, alpha: f64, nf: f64) -> Res<i32> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok(gate);
    }
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let st = check_buf(v, n)?;
    if st != gpu::OK {
        return Ok(st);
    }
    let kern = compile(WGSL_SCALE_INPLACE);
    if kern == 0 {
        return Ok(no_kernel());
    }
    let p = ew_params(u32_field(n, "the count")?, alpha, 0.0);
    Ok(dispatch_p(kern, &p, &[v], ceil_div(n, WG)))
}

// ---------------------------------------------------------------- matmul

/// MmParams { m, k, n, pad } (pad is has_bias, the split count of split-K's first pass, or 0)
pub fn mm_params(m: usize, k: usize, n: usize, pad: usize) -> Res<[u8; 16]> {
    Ok(params4([u32_field(m, "m")?, u32_field(k, "k")?, u32_field(n, "n")?, u32_field(pad, "the fourth field")?]))
}

pub const MM_GENERIC: usize = 0;
pub const MM_TILE8: usize = 1;
pub const MM_REG2: usize = 2;
pub const MM_REG4: usize = 3;
/// test only -- kept at 4: guards select it by its bit (16)
pub const MM_BROKEN: usize = 4;
/// the first test-only index; real variants also sit ABOVE it since GK2d (mm_is_real)
pub const MM_REAL: usize = 4;
pub const MM_REG4S: usize = 5;
pub const MM_REG8: usize = 6;
pub const MM_REG8P: usize = 7;
pub const MM_VARIANTS: usize = 8;
pub const MM_VARIANT_NAMES: [&str; MM_VARIANTS] = ["tile16", "tile8", "reg2", "reg4", "broken", "reg4s", "reg8", "reg8p"];

/// A variant the table may hold and the foundry may crown: every one but the checker's negative sibling.
pub fn mm_is_real(v: usize) -> bool {
    v < MM_VARIANTS && v != MM_BROKEN
}

/// A text under construction: the Zig's `Text`, whose `s` appends and whose `f` prints.
#[derive(Default)]
struct Text {
    b: String,
}

impl Text {
    fn s(&mut self, x: &str) {
        self.b.push_str(x);
    }
    fn add(&mut self, other: &Text) {
        self.b.push_str(&other.b);
    }
}

/// GK5: `wf16` stores B as f16 in VRAM and widens each read to f32.
fn mm_head(t: &mut Text, bias: bool, wf16: bool) {
    if wf16 {
        t.s("enable f16;\n");
    }
    t.s(concat!(
        ops_prelude!(),
        "struct P { m : u32, k : u32, n : u32, has_bias : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a : array<f32>;
"
    ));
    t.s(if wf16 {
        "@group(0) @binding(3) var<storage, read> b : array<f16>;\n"
    } else {
        "@group(0) @binding(3) var<storage, read> b : array<f32>;\n"
    });
    t.s(if bias {
        "@group(0) @binding(4) var<storage, read> bias : array<f32>;
@group(0) @binding(5) var<storage, read_write> cc : array<f32>;
"
    } else {
        "@group(0) @binding(4) var<storage, read_write> cc : array<f32>;
"
    });
}

/// the store of one output: (r, c, v) already in scope
fn mm_store(bias: bool) -> &'static str {
    if bias {
        "      if (p.has_bias == 1u) { v = v + bias[c]; }
      cc[r * p.n + c] = v;
"
    } else {
        "      cc[r * p.n + c] = v;
"
    }
}

/// One-output-per-thread tile of edge E (16 = the generic, 8 = TILE8).
fn mm_tile_source(t: &mut Text, edge: u32, bias: bool, wf16: bool) {
    let bread = if wf16 { "f32(b[brow * p.n + col])" } else { "b[brow * p.n + col]" };
    mm_head(t, bias, wf16);
    t.s(&format!("var<workgroup> ta : array<f32, {}>;\n", edge * edge));
    t.s(&format!("var<workgroup> tb : array<f32, {}>;\n", edge * edge));
    t.s(&format!("@compute @workgroup_size({edge}, {edge})\n"));
    t.s("fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let E =");
    t.s(&format!("{edge}u;\n"));
    t.s("  let id = wid.x + tile.xoff;
  let tiles_x = (p.n + E - 1u) / E;
  let row = (id / tiles_x) * E + lid.y;
  let col = (id % tiles_x) * E + lid.x;
  var acc = 0.0;
  let steps = (p.k + E - 1u) / E;
  for (var t = 0u; t < steps; t = t + 1u) {
    let k0 = t * E;
    let acol = k0 + lid.x;
    let brow = k0 + lid.y;
    ta[lid.y * E + lid.x] = select(0.0, a[row * p.k + acol], row < p.m && acol < p.k);
");
    t.s(&format!("    tb[lid.y * E + lid.x] = select(0.0, {bread}, brow < p.k && col < p.n);\n"));
    t.s("    workgroupBarrier();
    for (var kk = 0u; kk < E; kk = kk + 1u) {
      acc = acc + ta[lid.y * E + kk] * tb[kk * E + lid.x];
    }
    workgroupBarrier();
  }
  if (row < p.m && col < p.n) {
    let r = row; let c = col; var v = acc;
");
    t.s(mm_store(bias));
    t.s("  }
}");
}

/// Register-blocked: 16x16 threads, each an RxR block of outputs (R = 2 or 4), a (16R)x(16R) tile, 16-wide K steps,
/// FULLY UNROLLED in the text: every accumulator, staged value and store a named scalar.
fn mm_reg_source(t: &mut Text, r: u32, bias: bool, broken: bool, wf16: bool) {
    let bread = if wf16 { "f32(b[br * p.n + bc])" } else { "b[br * p.n + bc]" };
    let mut decl = Text::default();
    let mut stage = Text::default();
    let mut loads = Text::default();
    let mut fma = Text::default();
    let mut store = Text::default();
    for i in 0..r {
        for j in 0..r {
            decl.s(&format!("  var acc{i}{j} = 0.0;\n"));
            fma.s(&format!("      acc{i}{j} = acc{i}{j} + av{i} * bv{j};\n"));
            store.s(&format!(
                "  {{
    let r = row0 + lid.y * {r}u + {i}u;
    let c = col0 + lid.x * {r}u + {j}u;
    var v = acc{i}{j};
"
            ));
            if broken && i == 1 && j == 1 {
                store.s("    if (r == 1u && c == 1u) { v = v + 1.0; }
");
            }
            store.s("    if (r < p.m && c < p.n) {\n");
            store.s(mm_store(bias));
            store.s("    }\n  }\n");
        }
        let tr = 16 * r;
        stage.s(&format!(
            "    {{
      let ar = row0 + lid.y * {r}u + {i}u;
      let ac = k0 + lid.x;
      ta[(lid.y * {r}u + {i}u) * 16u + lid.x] = select(0.0, a[ar * p.k + ac], ar < p.m && ac < p.k);
      let br = k0 + lid.y;
      let bc = col0 + lid.x * {r}u + {i}u;
      tb[lid.y * {tr}u + lid.x * {r}u + {i}u] = select(0.0, {bread}, br < p.k && bc < p.n);
    }}
"
        ));
        loads.s(&format!(
            "      let av{i} = ta[(lid.y * {r}u + {i}u) * 16u + kk];\n      let bv{i} = tb[kk * {tr}u + lid.x * {r}u + {i}u];\n"
        ));
    }
    mm_head(t, bias, wf16);
    t.s(&format!("var<workgroup> ta : array<f32, {}>;\n", 16 * r * 16));
    t.s(&format!("var<workgroup> tb : array<f32, {}>;\n", 16 * r * 16));
    t.s("@compute @workgroup_size(16, 16)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let T =");
    t.s(&format!("{}u;\n", 16 * r));
    t.s("  let id = wid.x + tile.xoff;
  let tiles_x = (p.n + T - 1u) / T;
  let row0 = (id / tiles_x) * T;
  let col0 = (id % tiles_x) * T;
");
    t.add(&decl);
    t.s("  let steps = (p.k + 15u) / 16u;
  for (var t = 0u; t < steps; t = t + 1u) {
    let k0 = t * 16u;
");
    t.add(&stage);
    t.s("    workgroupBarrier();
    for (var kk = 0u; kk < 16u; kk = kk + 1u) {
");
    t.add(&loads);
    t.add(&fma);
    t.s("    }
    workgroupBarrier();
  }
");
    t.add(&store);
    t.s("}");
}

/// GK2d: register-blocked with STRIDED ownership (16x16 threads, each an RM x RN block, a (16 RM) x (16 RN) tile,
/// KS-wide K steps, the A tile transposed and padded). `prefetch` reads the next K tile into registers before the
/// multiply-adds of the current one; `split` makes the kernel split-K's FIRST pass (no prefetch, no bias).
#[allow(clippy::too_many_arguments)]
fn mm_strided_source(t: &mut Text, rm: u32, rn: u32, ks: u32, prefetch: bool, split: bool, bias: bool, wf16: bool) {
    debug_assert!(!(split && (prefetch || bias)));
    let tm = 16 * rm;
    let tn = 16 * rn;
    let padm = tm + 1;
    let a_per = tm * ks / 256;
    let b_per = ks * tn / 256;
    let bread = if wf16 { "f32(b[gk * p.n + gc])" } else { "b[gk * p.n + gc]" };
    let kcond = if split { "gk < klim" } else { "gk < p.k" };
    let store_one = if split { "      cc[slice * p.m * p.n + r * p.n + c] = v;\n" } else { mm_store(bias) };
    let mut decl = Text::default();
    let mut stage = Text::default();
    let mut inner = Text::default();
    let mut store = Text::default();
    let mut fetch = Text::default();
    let mut put = Text::default();
    for i in 0..rm {
        for j in 0..rn {
            decl.s(&format!("  var acc{i}_{j} = 0.0;\n"));
            store.s(&format!(
                "  {{
    let r = row0 + lid.y + {}u;
    let c = col0 + lid.x + {}u;
    var v = acc{i}_{j};
",
                16 * i,
                16 * j
            ));
            store.s("    if (r < p.m && c < p.n) {\n");
            store.s(store_one);
            store.s("    }\n  }\n");
        }
    }
    for q in 0..a_per {
        stage.s(&format!(
            "    {{
      let e = tid + {}u;
      let r = e / {ks}u;
      let kc = e % {ks}u;
      let gr = row0 + r;
      let gk = k0 + kc;
      ta[kc * {padm}u + r] = select(0.0, a[gr * p.k + gk], gr < p.m && {kcond});
    }}
",
            256 * q
        ));
    }
    for q in 0..b_per {
        stage.s(&format!(
            "    {{
      let e = tid + {}u;
      let kr = e / {tn}u;
      let c = e % {tn}u;
      let gk = k0 + kr;
      let gc = col0 + c;
      tb[kr * {tn}u + c] = select(0.0, {bread}, {kcond} && gc < p.n);
    }}
",
            256 * q
        ));
    }
    // prefetch: the same reads at k1 = k0 + KS into registers, then the same stores from them
    if prefetch {
        for q in 0..a_per {
            fetch.s(&format!(
                "    var pa{q} = 0.0;
    {{
      let e = tid + {}u;
      let gr = row0 + e / {ks}u;
      let gk = k1 + e % {ks}u;
      pa{q} = select(0.0, a[gr * p.k + gk], gr < p.m && gk < p.k);
    }}
",
                256 * q
            ));
            put.s(&format!("    {{ let e = tid + {}u; ta[(e % {ks}u) * {padm}u + e / {ks}u] = pa{q}; }}\n", 256 * q));
        }
        for q in 0..b_per {
            fetch.s(&format!(
                "    var pb{q} = 0.0;
    {{
      let e = tid + {}u;
      let gk = k1 + e / {tn}u;
      let gc = col0 + e % {tn}u;
      pb{q} = select(0.0, {bread}, gk < p.k && gc < p.n);
    }}
",
                256 * q
            ));
            put.s(&format!("    {{ let e = tid + {}u; tb[(e / {tn}u) * {tn}u + e % {tn}u] = pb{q}; }}\n", 256 * q));
        }
    }
    for kk in 0..ks {
        inner.s("    {\n");
        for i in 0..rm {
            inner.s(&format!("      let a{i} = ta[{}u + lid.y];\n", kk * padm + 16 * i));
        }
        for j in 0..rn {
            inner.s(&format!("      let b{j} = tb[{}u + lid.x];\n", kk * tn + 16 * j));
        }
        for i in 0..rm {
            for j in 0..rn {
                inner.s(&format!("      acc{i}_{j} = acc{i}_{j} + a{i} * b{j};\n"));
            }
        }
        inner.s("    }\n");
    }
    mm_head(t, bias, wf16);
    t.s(&format!("var<workgroup> ta : array<f32, {}>;\nvar<workgroup> tb : array<f32, {}>;\n", padm * ks, ks * tn));
    t.s("@compute @workgroup_size(16, 16)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>, @builtin(local_invocation_index) tid : u32) {
");
    if split {
        t.s(&format!(
            "  let tiles_x = (p.n + {}u) / {tn}u;
  let tiles = tiles_x * ((p.m + {}u) / {tm}u);
  let idall = wid.x + tile.xoff;
  let slice = idall / tiles;
  let id = idall % tiles;
  let row0 = (id / tiles_x) * {tm}u;
  let col0 = (id % tiles_x) * {tn}u;
",
            tn - 1,
            tm - 1
        ));
        t.add(&decl);
        t.s(&format!(
            "  let nsplit = max(p.has_bias, 1u);
  let kslice = ((p.k + nsplit - 1u) / nsplit + {}u) / {ks}u * {ks}u;
  let kb = slice * kslice;
  let klim = min(p.k, kb + kslice);
  let steps = select(0u, (klim - kb + {}u) / {ks}u, klim > kb);
  for (var t = 0u; t < steps; t = t + 1u) {{
    let k0 = kb + t * {ks}u;
",
            ks - 1,
            ks - 1
        ));
        t.add(&stage);
        t.s("    workgroupBarrier();\n");
        t.add(&inner);
        t.s("    workgroupBarrier();\n  }\n");
        t.add(&store);
        t.s("}\n");
        return;
    }
    t.s("  let id = wid.x + tile.xoff;\n");
    t.s(&format!(
        "  let tiles_x = (p.n + {}u) / {tn}u;\n  let row0 = (id / tiles_x) * {tm}u;\n  let col0 = (id % tiles_x) * {tn}u;\n",
        tn - 1
    ));
    t.add(&decl);
    t.s(&format!("  let steps = (p.k + {}u) / {ks}u;\n", ks - 1));
    if prefetch {
        // the first tile staged before the loop; each turn fetches the next into registers, computes the current,
        // then stores what it fetched
        t.s("  {\n    let k0 = 0u;\n");
        t.add(&stage);
        t.s("  }\n  workgroupBarrier();\n");
        t.s("  for (var t = 0u; t < steps; t = t + 1u) {\n");
        t.s(&format!("    let k1 = (t + 1u) * {ks}u;\n"));
        t.add(&fetch);
        t.add(&inner);
        t.s("    workgroupBarrier();\n");
        t.add(&put);
        t.s("    workgroupBarrier();\n  }\n");
    } else {
        t.s("  for (var t = 0u; t < steps; t = t + 1u) {\n");
        t.s(&format!("    let k0 = t * {ks}u;\n"));
        t.add(&stage);
        t.s("    workgroupBarrier();\n");
        t.add(&inner);
        t.s("    workgroupBarrier();\n  }\n");
    }
    t.add(&store);
    t.s("}");
}

/// GK2e: split-K's second pass. P is { m, k := S, n, has_bias }; the S partials of every output are summed IN SLICE
/// ORDER, and the bias added once.
fn mm_reduce_source(t: &mut Text, bias: bool) {
    t.s(concat!(
        ops_prelude!(),
        "struct P { m : u32, k : u32, n : u32, has_bias : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> part : array<f32>;
"
    ));
    t.s(if bias {
        "@group(0) @binding(3) var<storage, read> bias : array<f32>;
@group(0) @binding(4) var<storage, read_write> cc : array<f32>;
"
    } else {
        "@group(0) @binding(3) var<storage, read_write> cc : array<f32>;
"
    });
    t.s("@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  let total = p.m * p.n;
  if (i >= total) { return; }
  var v = 0.0;
  for (var s = 0u; s < p.k; s = s + 1u) { v = v + part[s * total + i]; }
");
    if bias {
        t.s("  if (p.has_bias == 1u) { v = v + bias[i % p.n]; }\n");
    }
    t.s("  cc[i] = v;
}");
}

// The kept texts: one slot per (variant, bias, f16), the split pass, the reduce pass with and without a bias, and the
// three-output forms.
static MM_SRC: [OnceLock<String>; MM_VARIANTS * 4] = [const { OnceLock::new() }; MM_VARIANTS * 4];
static SPLIT_SRC: OnceLock<String> = OnceLock::new();
static REDUCE_SRC: [OnceLock<String>; 2] = [const { OnceLock::new() }; 2];
static TRI_SRC: [OnceLock<String>; MM_VARIANTS * 2] = [const { OnceLock::new() }; MM_VARIANTS * 2];

/// GK2e: the first pass (reg4s's tile, 4 x 4 per thread over 64 x 64, k in S slices) and the second (the ordered
/// sum), compiled.
pub fn mm_split_kernel() -> i64 {
    compile(mm_split_source_text())
}

pub fn mm_reduce_kernel(bias: bool) -> i64 {
    compile(mm_reduce_source_text(bias))
}

pub fn mm_split_source_text() -> &'static str {
    SPLIT_SRC.get_or_init(|| {
        let mut t = Text::default();
        mm_strided_source(&mut t, 4, 4, 16, false, true, false, false);
        t.b
    })
}

pub fn mm_reduce_source_text(bias: bool) -> &'static str {
    REDUCE_SRC[usize::from(bias)].get_or_init(|| {
        let mut t = Text::default();
        mm_reduce_source(&mut t, bias);
        t.b
    })
}

/// Workgroups on a linear grid: wy is always 1 for the matmul family.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub wx: usize,
    pub wy: usize,
}

/// The first pass's grid: every 64 x 64 tile, S times.
pub fn mm_split_geometry(m: usize, n: usize, splits: usize) -> Res<Geometry> {
    let tiles = mul(ceil_div(n, 64), ceil_div(m, 64), "the tile count")?;
    Ok(Geometry { wx: mul(tiles, splits, "the workgroup count")?, wy: 1 })
}

/// The kernel text of variant v, with or without a fused bias.
pub fn mm_source(v: usize, bias: bool) -> &'static str {
    mm_source_w(v, bias, false)
}

/// GK5: the same variants with the weights (B) stored as f16 when `wf16`.
pub fn mm_source_w(v: usize, bias: bool, wf16: bool) -> &'static str {
    let vi = if v < MM_VARIANTS { v } else { MM_GENERIC };
    let idx = vi * 4 + usize::from(bias) * 2 + usize::from(wf16);
    MM_SRC[idx].get_or_init(|| {
        let mut t = Text::default();
        match vi {
            MM_TILE8 => mm_tile_source(&mut t, 8, bias, wf16),
            MM_REG2 => mm_reg_source(&mut t, 2, bias, false, wf16),
            MM_REG4 => mm_reg_source(&mut t, 4, bias, false, wf16),
            MM_BROKEN => mm_reg_source(&mut t, 2, bias, true, wf16),
            MM_REG4S => mm_strided_source(&mut t, 4, 4, 16, false, false, bias, wf16),
            MM_REG8 => mm_strided_source(&mut t, 8, 8, 8, false, false, bias, wf16),
            MM_REG8P => mm_strided_source(&mut t, 8, 8, 8, true, false, bias, wf16),
            _ => mm_tile_source(&mut t, 16, bias, wf16),
        }
        t.b
    })
}

const TRI_ONE_OUT: &str = "@group(0) @binding(5) var<storage, read_write> cc : array<f32>;";
const TRI_THREE_OUT: &str = "@group(0) @binding(5) var<storage, read_write> cc0 : array<f32>;\n\
@group(0) @binding(6) var<storage, read_write> cc1 : array<f32>;\n\
@group(0) @binding(7) var<storage, read_write> cc2 : array<f32>;";
const TRI_BIAS_ONE: &str = "      if (p.has_bias == 1u) { v = v + bias[c]; }";
const TRI_BIAS_BIT: &str = "      if ((p.has_bias & 1u) == 1u) { v = v + bias[c]; }";
const TRI_STORE_ONE: &str = "      cc[r * p.n + c] = v;";
const TRI_STORE_THREE: &str = "      { let stz_w = p.has_bias >> 1u; let stz_o = r * stz_w + (c % stz_w); let stz_blk = c / stz_w; \
if (stz_blk == 0u) { cc0[stz_o] = v; } else if (stz_blk == 1u) { cc1[stz_o] = v; } else { cc2[stz_o] = v; } }";

/// GQ1: the bias variant v writing THREE outputs (column c to output c / w at (r, c % w), w = p.has_bias >> 1).
pub fn mm_source_tri(v: usize, wf16: bool) -> &'static str {
    let vi = if v < MM_VARIANTS { v } else { MM_GENERIC };
    let idx = vi * 2 + usize::from(wf16);
    TRI_SRC[idx].get_or_init(|| {
        let base = mm_source_w(vi, true, wf16);
        base.replace(TRI_ONE_OUT, TRI_THREE_OUT).replace(TRI_BIAS_ONE, TRI_BIAS_BIT).replace(TRI_STORE_ONE, TRI_STORE_THREE)
    })
}

/// Every variant bounds-checks: any shape.
pub fn mm_variant_eligible(v: usize, _m: usize, _k: usize, _n: usize) -> bool {
    v < MM_VARIANTS
}

pub fn mm_kernel_for(v: usize) -> i64 {
    compile(mm_source(v, false))
}

/// Tiles on the linear grid every matmul variant reads.
pub fn mm_geometry(v: usize, m: usize, n: usize) -> Res<Geometry> {
    let edge: usize = match v {
        MM_TILE8 => 8,
        MM_REG2 | MM_BROKEN => 32,
        MM_REG4 | MM_REG4S => 64,
        MM_REG8 | MM_REG8P => 128,
        _ => 16,
    };
    Ok(Geometry { wx: mul(ceil_div(n, edge), ceil_div(m, edge), "the workgroup count")?, wy: 1 })
}

/// The table's choice for (m, n, k), degraded to an eligible variant.
pub fn mm_variant_for(m: usize, k: usize, n: usize) -> Res<usize> {
    let want = cut_usize(variant_get_named(b"matmul", f64_of_usize(m), f64_of_usize(n), f64_of_usize(k)), "the table's variant")?;
    let mut v = if mm_is_real(want) { want } else { MM_GENERIC };
    if !mm_variant_eligible(v, m, k, n) {
        v = MM_GENERIC;
    }
    Ok(v)
}

/// The name of matmul variant v (the empty text past the last); v below 0 or NaN is 0.
pub fn stz_gpu_mm_variant_name(v: f64) -> Res<Vec<u8>> {
    let i = cut_usize(v.max(0.0), "the variant")?;
    Ok(MM_VARIANT_NAMES.get(i).map(|s| s.as_bytes().to_vec()).unwrap_or_default())
}

/// C(m x n) = A(m x k) * B(k x n), all row-major f32 -- by the variant the table names for the shape class.
pub fn stz_gpu_op_matmul(a: i64, b: i64, cbuf: i64, mf: f64, kf: f64, nf: f64) -> Res<i32> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok(gate);
    }
    let m = cut_usize(mf, "m")?;
    let k = cut_usize(kf, "k")?;
    let n = cut_usize(nf, "n")?;
    if m == 0 || k == 0 || n == 0 {
        return Ok(gpu::BAD_ARG);
    }
    for (id, cnt) in [(a, mul(m, k, "m * k")?), (b, mul(k, n, "k * n")?), (cbuf, mul(m, n, "m * n")?)] {
        let st = check_buf(id, cnt)?;
        if st != gpu::OK {
            return Ok(st);
        }
    }
    let v = mm_variant_for(m, k, n)?;
    let kern = mm_kernel_for(v);
    if kern == 0 {
        return Ok(no_kernel());
    }
    if v != MM_GENERIC {
        gpu::bump_counter(gpu::CTR_VARIANT_DISPATCH, 1.0);
    }
    let p = mm_params(m, k, n, 0)?;
    let g = mm_geometry(v, m, n)?;
    Ok(dispatch_p(kern, &p, &[a, b, cbuf], g.wx))
}

// ---------------------------------------------------------------- pairwise distance

/// PdParams { m, n, d, pad }
pub fn pd_params(m: usize, n: usize, d: usize) -> Res<[u8; 16]> {
    Ok(params4([u32_field(m, "m")?, u32_field(n, "n")?, u32_field(d, "d")?, 0]))
}

// Squared L2 between every row of A (m x d) and every row of B (n x d).
const WGSL_PAIRDIST: &str = concat!(
    ops_prelude!(),
    "struct P { m : u32, n : u32, d : u32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a : array<f32>;
@group(0) @binding(3) var<storage, read> b : array<f32>;
@group(0) @binding(4) var<storage, read_write> dist : array<f32>;
var<workgroup> ta : array<f32, 256>;
var<workgroup> tb : array<f32, 256>;
@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) gid : vec3<u32>,
        @builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let row = gid.y;
  let col = gid.x + tile.xoff * 16u;
  let rowBase = wid.y * 16u;
  let colBase = (wid.x + tile.xoff) * 16u;
  var acc = 0.0;
  let tiles = (p.d + 15u) / 16u;
  for (var t = 0u; t < tiles; t = t + 1u) {
    let k0 = t * 16u;
    let ar = rowBase + lid.y;
    let br = colBase + lid.y;
    let kc = k0 + lid.x;
    ta[lid.y * 16u + lid.x] = select(0.0, a[ar * p.d + kc], ar < p.m && kc < p.d);
    tb[lid.y * 16u + lid.x] = select(0.0, b[br * p.d + kc], br < p.n && kc < p.d);
    workgroupBarrier();
    let kmax = min(16u, p.d - k0);
    for (var kk = 0u; kk < kmax; kk = kk + 1u) {
      let diff = ta[lid.y * 16u + kk] - tb[lid.x * 16u + kk];
      acc = acc + diff * diff;
    }
    workgroupBarrier();
  }
  if (row < p.m && col < p.n) { dist[row * p.n + col] = acc; }
}"
);

const WGSL_PAIRDIST_ROW: &str = concat!(
    ops_prelude!(),
    "struct P { m : u32, n : u32, d : u32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a : array<f32>;
@group(0) @binding(3) var<storage, read> b : array<f32>;
@group(0) @binding(4) var<storage, read_write> dist : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let j = gid.x + tile.xoff * 256u;
  if (j >= p.n) { return; }
  let bo = j * p.d;
  for (var i = 0u; i < p.m; i = i + 1u) {
    let ao = i * p.d;
    var acc = 0.0;
    for (var k = 0u; k < p.d; k = k + 1u) {
      let diff = a[ao + k] - b[bo + k];
      acc = acc + diff * diff;
    }
    dist[i * p.n + j] = acc;
  }
}"
);

const WGSL_PAIRDIST_ROW4: &str = concat!(
    ops_prelude!(),
    "struct P { m : u32, n : u32, d : u32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a4 : array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> b4 : array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> dist : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let j = gid.x + tile.xoff * 256u;
  if (j >= p.n) { return; }
  let d4 = p.d / 4u;
  let bo = j * d4;
  for (var i = 0u; i < p.m; i = i + 1u) {
    let ao = i * d4;
    var acc = 0.0;
    for (var k = 0u; k < d4; k = k + 1u) {
      let dv = a4[ao + k] - b4[bo + k];
      acc = acc + dot(dv, dv);
    }
    dist[i * p.n + j] = acc;
  }
}"
);

const WGSL_PAIRDIST_ROW4S: &str = concat!(
    ops_prelude!(),
    "struct P { m : u32, n : u32, d : u32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a4 : array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> b4 : array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> dist : array<f32>;
var<workgroup> qa : array<vec4<f32>, 1024>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>,
        @builtin(local_invocation_id) lid : vec3<u32>) {
  let d4 = p.d / 4u;
  let total = p.m * d4;
  for (var t = lid.x; t < total; t = t + 256u) { qa[t] = a4[t]; }
  workgroupBarrier();
  let j = gid.x + tile.xoff * 256u;
  if (j < p.n) {
    let bo = j * d4;
    for (var i = 0u; i < p.m; i = i + 1u) {
      let ao = i * d4;
      var acc = 0.0;
      for (var k = 0u; k < d4; k = k + 1u) {
        let dv = qa[ao + k] - b4[bo + k];
        acc = acc + dot(dv, dv);
      }
      dist[i * p.n + j] = acc;
    }
  }
}"
);

const WGSL_PAIRDIST_BROKEN: &str = concat!(
    ops_prelude!(),
    "struct P { m : u32, n : u32, d : u32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a : array<f32>;
@group(0) @binding(3) var<storage, read> b : array<f32>;
@group(0) @binding(4) var<storage, read_write> dist : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let j = gid.x + tile.xoff * 256u;
  if (j >= p.n) { return; }
  let bo = j * p.d;
  for (var i = 0u; i < p.m; i = i + 1u) {
    let ao = i * p.d;
    var acc = 0.0;
    for (var k = 0u; k < p.d; k = k + 1u) {
      let diff = a[ao + k] - b[bo + k];
      acc = acc + diff * diff;
    }
    dist[i * p.n + j] = acc * 0.5 + 1.0;
  }
}"
);

pub const PD_GENERIC: usize = 0;
pub const PD_ROW: usize = 1;
pub const PD_ROW4: usize = 2;
pub const PD_ROW4S: usize = 3;
/// test only
pub const PD_BROKEN: usize = 4;
/// variants a table may hold: 0..PD_REAL-1
pub const PD_REAL: usize = 4;
pub const PD_VARIANTS: usize = 5;
pub const PD_VARIANT_NAMES: [&str; PD_VARIANTS] = ["tile16", "row", "row4", "row4s", "broken"];

pub fn pd_variant_eligible(v: usize, m: usize, _n: usize, d: usize) -> bool {
    match v {
        PD_GENERIC => true,
        PD_ROW | PD_BROKEN => m <= 64,
        PD_ROW4 => m <= 64 && d % 4 == 0,
        PD_ROW4S => d % 4 == 0 && m.saturating_mul(d / 4) <= 1024,
        _ => false,
    }
}

pub fn pd_kernel_for(v: usize) -> i64 {
    match v {
        PD_GENERIC => compile(WGSL_PAIRDIST),
        PD_ROW => compile(WGSL_PAIRDIST_ROW),
        PD_ROW4 => compile(WGSL_PAIRDIST_ROW4),
        PD_ROW4S => compile(WGSL_PAIRDIST_ROW4S),
        PD_BROKEN => compile(WGSL_PAIRDIST_BROKEN),
        _ => 0,
    }
}

pub fn pd_geometry(v: usize, m: usize, n: usize) -> Geometry {
    if v == PD_GENERIC { Geometry { wx: ceil_div(n, TILE), wy: ceil_div(m, TILE) } } else { Geometry { wx: ceil_div(n, WG), wy: 1 } }
}

// ---- the variant table: (op, m-class, n-class, d-class) -> variant; never the test-only variant

struct VarEntry {
    name: Vec<u8>,
    cm: u8,
    cn: u8,
    cd: u8,
    variant: u8,
}

static VARIANTS: Mutex<Vec<VarEntry>> = Mutex::new(Vec::new());

fn variants() -> MutexGuard<'static, Vec<VarEntry>> {
    VARIANTS.lock().unwrap_or_else(|p| p.into_inner())
}

fn find_variant<'a>(t: &'a mut [VarEntry], name: &[u8], cm: u8, cn: u8, cd: u8) -> Option<&'a mut VarEntry> {
    t.iter_mut().find(|e| e.name == name && e.cm == cm && e.cn == cn && e.cd == cd)
}

/// Record variant `vf` (below 0 or NaN: 0) for the op's shape class: OK; BAD_ARG for a test variant, or one past the
/// op's list (matmul: mm_is_real; any other op: below PD_REAL); GPU_ERROR when the table cannot grow.
pub fn stz_gpu_variant_set(name: &[u8], m: f64, n: f64, d: f64, vf: f64) -> Res<i32> {
    let v = cut_usize(vf.max(0.0), "the variant")?;
    if name == b"matmul" {
        if !mm_is_real(v) {
            return Ok(gpu::BAD_ARG);
        }
    } else if v >= PD_REAL {
        return Ok(gpu::BAD_ARG);
    }
    let variant = u8::try_from(v).map_err(|_| format!("the variant {v} passes a u8"))?;
    let (cm, cn, cd) = (gpu::shape_class(m), gpu::shape_class(n), gpu::shape_class(d));
    let mut t = variants();
    if let Some(e) = find_variant(&mut t, name, cm, cn, cd) {
        e.variant = variant;
        return Ok(gpu::OK);
    }
    if t.try_reserve(1).is_err() {
        return Ok(gpu::GPU_ERROR);
    }
    t.push(VarEntry { name: name.to_vec(), cm, cn, cd, variant });
    Ok(gpu::OK)
}

fn variant_get_named(name: &[u8], m: f64, n: f64, d: f64) -> f64 {
    let mut t = variants();
    find_variant(&mut t, name, gpu::shape_class(m), gpu::shape_class(n), gpu::shape_class(d)).map_or(0.0, |e| f64::from(e.variant))
}

/// The variant recorded for the op's shape class; 0 when none is.
pub fn stz_gpu_variant_get(name: &[u8], m: f64, n: f64, d: f64) -> f64 {
    variant_get_named(name, m, n, d)
}

pub fn stz_gpu_variant_clear() {
    variants().clear();
}

/// The name of pairdist variant v (the empty text past the last); v below 0 or NaN is 0.
pub fn stz_gpu_variant_name(v: f64) -> Res<Vec<u8>> {
    let i = cut_usize(v.max(0.0), "the variant")?;
    Ok(PD_VARIANT_NAMES.get(i).map(|s| s.as_bytes().to_vec()).unwrap_or_default())
}

/// The variant this dispatch will use: the table's choice for the class, degraded to the nearest eligible one.
fn pd_variant_for(m: usize, n: usize, d: usize) -> Res<usize> {
    let want = cut_usize(variant_get_named(b"pairdist", f64_of_usize(m), f64_of_usize(n), f64_of_usize(d)), "the table's variant")?;
    let mut v = want;
    while v > PD_GENERIC && !pd_variant_eligible(v, m, n, d) {
        v -= 1;
    }
    Ok(v)
}

/// D(m x n) = squared L2 distances between rows of A(m x d) and B(n x d).
pub fn stz_gpu_op_pairdist(a: i64, b: i64, dbuf: i64, mf: f64, nf: f64, df: f64) -> Res<i32> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok(gate);
    }
    let m = cut_usize(mf, "m")?;
    let n = cut_usize(nf, "n")?;
    let d = cut_usize(df, "d")?;
    if m == 0 || n == 0 || d == 0 {
        return Ok(gpu::BAD_ARG);
    }
    for (id, cnt) in [(a, mul(m, d, "m * d")?), (b, mul(n, d, "n * d")?), (dbuf, mul(m, n, "m * n")?)] {
        let st = check_buf(id, cnt)?;
        if st != gpu::OK {
            return Ok(st);
        }
    }
    let v = pd_variant_for(m, n, d)?;
    let kern = pd_kernel_for(v);
    if kern == 0 {
        return Ok(no_kernel());
    }
    if v != PD_GENERIC {
        gpu::bump_counter(gpu::CTR_VARIANT_DISPATCH, 1.0);
    }
    let p = pd_params(m, n, d)?;
    let g = pd_geometry(v, m, n);
    Ok(gpu::stz_gpu_dispatch_params(kern, &p, &[a, b, dbuf], f64_of_usize(g.wx), f64_of_usize(g.wy)).unwrap_or(gpu::BAD_ARG))
}

// ---------------------------------------------------------------- reductions

const WGSL_SUM_PARTIALS: &str = concat!(
    ops_prelude!(),
    "struct P { n : u32, pad0 : u32, pad1 : u32, pad2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> v : array<f32>;
@group(0) @binding(3) var<storage, read_write> parts : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>,
        @builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  sh[lid.x] = select(0.0, v[i], i < p.n);
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (lid.x < s) { sh[lid.x] = sh[lid.x] + sh[lid.x + s]; }
    workgroupBarrier();
  }
  if (lid.x == 0u) { parts[wid.x + tile.xoff] = sh[0]; }
}"
);

const WGSL_DOT_PARTIALS: &str = concat!(
    ops_prelude!(),
    "struct P { n : u32, pad0 : u32, pad1 : u32, pad2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> a : array<f32>;
@group(0) @binding(3) var<storage, read> b : array<f32>;
@group(0) @binding(4) var<storage, read_write> parts : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>,
        @builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  sh[lid.x] = select(0.0, a[i] * b[i], i < p.n);
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (lid.x < s) { sh[lid.x] = sh[lid.x] + sh[lid.x + s]; }
    workgroupBarrier();
  }
  if (lid.x == 0u) { parts[wid.x + tile.xoff] = sh[0]; }
}"
);

const WGSL_MAX_PARTIALS: &str = concat!(
    ops_prelude!(),
    "struct P { n : u32, pad0 : u32, pad1 : u32, pad2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> v : array<f32>;
@group(0) @binding(3) var<storage, read_write> parts : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>,
        @builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  sh[lid.x] = select(-3.4028235e38, v[i], i < p.n);
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (lid.x < s) { sh[lid.x] = max(sh[lid.x], sh[lid.x + s]); }
    workgroupBarrier();
  }
  if (lid.x == 0u) { parts[wid.x + tile.xoff] = sh[0]; }
}"
);

#[derive(Clone, Copy, PartialEq)]
enum ReduceKind {
    Sum,
    Dot,
    Max,
}

/// `n` f32 read back from a device buffer: the status, and the values when it is OK.
pub fn read_f32s(id: i64, n: usize) -> Res<(i32, Vec<f32>)> {
    let (st, bytes) = gpu::stz_gpu_buffer_read(id, mul(n, 4, "the bytes read")?);
    if st != gpu::OK {
        return Ok((st, Vec::new()));
    }
    Ok((st, bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()))
}

/// A scratch buffer of the call, freed when it ends.
struct Scratch(i64);

impl Drop for Scratch {
    fn drop(&mut self) {
        free_buffer(self.0);
    }
}

/// Shared reduction driver: dispatch partials, read them back, fold in f64 (ascending order -- deterministic, and
/// exact for integer-valued data).
fn reduce_drive(kind: ReduceKind, a: i64, b: i64, n: usize) -> Res<(i32, f64)> {
    let nparts = ceil_div(n, WG);
    let scratch = Scratch(new_buffer(mul(nparts, 4, "the partials' bytes")?));
    if scratch.0 == 0 {
        return Ok((if gpu::stz_gpu_is_available() == 0 { gpu::FALLBACK } else { gpu::TOO_LARGE }, 0.0));
    }
    let kern = match kind {
        ReduceKind::Sum => compile(WGSL_SUM_PARTIALS),
        ReduceKind::Dot => compile(WGSL_DOT_PARTIALS),
        ReduceKind::Max => compile(WGSL_MAX_PARTIALS),
    };
    if kern == 0 {
        return Ok((gpu::GPU_ERROR, 0.0));
    }
    let p = params4([u32_field(n, "the count")?, 0, 0, 0]);
    let st = match kind {
        ReduceKind::Dot => dispatch_p(kern, &p, &[a, b, scratch.0], nparts),
        _ => dispatch_p(kern, &p, &[a, scratch.0], nparts),
    };
    if st != gpu::OK {
        return Ok((st, 0.0));
    }
    let (rst, parts) = read_f32s(scratch.0, nparts)?;
    if rst != gpu::OK {
        return Ok((rst, 0.0));
    }
    let mut acc: f64 = if kind == ReduceKind::Max { f64::NEG_INFINITY } else { 0.0 };
    for v in parts {
        match kind {
            ReduceKind::Max => acc = acc.max(f64::from(v)),
            _ => acc += f64::from(v),
        }
    }
    Ok((gpu::OK, acc))
}

/// Sum of n f32s: the status, and the value (0 unless OK).
pub fn stz_gpu_op_sum(a: i64, nf: f64) -> Res<(i32, f64)> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok((gate, 0.0));
    }
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok((gpu::BAD_ARG, 0.0));
    }
    let st = check_buf(a, n)?;
    if st != gpu::OK {
        return Ok((st, 0.0));
    }
    reduce_drive(ReduceKind::Sum, a, 0, n)
}

/// Dot product of two n-f32 vectors: the status, and the value.
pub fn stz_gpu_op_dot(a: i64, b: i64, nf: f64) -> Res<(i32, f64)> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok((gate, 0.0));
    }
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok((gpu::BAD_ARG, 0.0));
    }
    for id in [a, b] {
        let st = check_buf(id, n)?;
        if st != gpu::OK {
            return Ok((st, 0.0));
        }
    }
    reduce_drive(ReduceKind::Dot, a, b, n)
}

// ---------------------------------------------------------------- softmax

// exp pass: out[i] = exp(in[i] - max), AND per-workgroup partial sums of the exps
const WGSL_EXP_PARTIALS: &str = concat!(
    ops_prelude!(),
    "struct P { n : u32, pad0 : u32, maxv : f32, pad1 : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> v : array<f32>;
@group(0) @binding(3) var<storage, read_write> outv : array<f32>;
@group(0) @binding(4) var<storage, read_write> parts : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>,
        @builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  var e = 0.0;
  if (i < p.n) {
    e = exp(v[i] - p.maxv);
    outv[i] = e;
  }
  sh[lid.x] = e;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (lid.x < s) { sh[lid.x] = sh[lid.x] + sh[lid.x + s]; }
    workgroupBarrier();
  }
  if (lid.x == 0u) { parts[wid.x + tile.xoff] = sh[0]; }
}"
);

/// out = softmax(in) over n f32s (max-shifted). in and out must be distinct buffers.
pub fn stz_gpu_op_softmax(input: i64, out: i64, nf: f64) -> Res<i32> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok(gate);
    }
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok(gpu::BAD_ARG);
    }
    for id in [input, out] {
        let st = check_buf(id, n)?;
        if st != gpu::OK {
            return Ok(st);
        }
    }

    // pass 1: global max (partials + CPU fold)
    let (st, maxv) = reduce_drive(ReduceKind::Max, input, 0, n)?;
    if st != gpu::OK {
        return Ok(st);
    }

    // pass 2: exp(in - max) into out, with partial sums
    let nparts = ceil_div(n, WG);
    let scratch = Scratch(new_buffer(mul(nparts, 4, "the partials' bytes")?));
    if scratch.0 == 0 {
        return Ok(if gpu::stz_gpu_is_available() == 0 { gpu::FALLBACK } else { gpu::TOO_LARGE });
    }
    let kern = compile(WGSL_EXP_PARTIALS);
    if kern == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let p = params4([u32_field(n, "the count")?, 0, f32_of(maxv).to_bits(), 0.0f32.to_bits()]);
    let st = dispatch_p(kern, &p, &[input, out, scratch.0], nparts);
    if st != gpu::OK {
        return Ok(st);
    }
    let (rst, parts) = read_f32s(scratch.0, nparts)?;
    if rst != gpu::OK {
        return Ok(rst);
    }
    let mut total: f64 = 0.0;
    for v in parts {
        total += f64::from(v);
    }
    if total <= 0.0 {
        return Ok(gpu::GPU_ERROR);
    }

    // pass 3: out *= 1/total (the scratch is freed after it, as the Zig's defer frees it)
    let done = stz_gpu_op_scale_inplace(out, 1.0 / total, nf);
    drop(scratch);
    done
}

// ---------------------------------------------------------------- top-k select

/// The k smallest values in a device buffer of n f32s, with their 0-based indices; ties break on the LOWER index.
/// The status, and (index, value) pairs, min(k, n) of them, when it is OK.
pub fn stz_gpu_op_topk(dbuf: i64, nf: f64, kf: f64) -> Res<(i32, Vec<(f64, f64)>)> {
    let gate = gate_available();
    if gate != gpu::OK {
        return Ok((gate, Vec::new()));
    }
    let n = cut_usize(nf, "the count")?;
    let k = cut_usize(kf, "k")?;
    if n == 0 || k == 0 {
        return Ok((gpu::BAD_ARG, Vec::new()));
    }
    let st = check_buf(dbuf, n)?;
    if st != gpu::OK {
        return Ok((st, Vec::new()));
    }
    let (rst, vals) = read_f32s(dbuf, n)?;
    if rst != gpu::OK {
        return Ok((rst, Vec::new()));
    }

    let want = k.min(n);
    let mut best_d: Vec<f32> = vec![0.0; want];
    let mut best_i: Vec<usize> = vec![0; want];
    let mut filled: usize = 0;
    for (i, &v) in vals.iter().enumerate() {
        if filled == want && v >= best_d[filled - 1] {
            continue;
        }
        // the insertion point: strictly-less keeps ties on the lower index
        let mut pos = filled;
        while pos > 0 && v < best_d[pos - 1] {
            pos -= 1;
        }
        if pos == want {
            continue;
        }
        let last = filled.min(want - 1);
        let mut j = last;
        while j > pos {
            best_d[j] = best_d[j - 1];
            best_i[j] = best_i[j - 1];
            j -= 1;
        }
        best_d[pos] = v;
        best_i[pos] = i;
        if filled < want {
            filled += 1;
        }
    }
    Ok((gpu::OK, (0..filled).map(|i| (f64_of_usize(best_i[i]), f64::from(best_d[i]))).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variant_table_classes_shapes_and_degrades() {
        stz_gpu_variant_clear();
        assert_eq!(stz_gpu_variant_set(b"pairdist", 1.0, 4096.0, 384.0, 3.0), Ok(gpu::OK));
        assert_eq!(pd_variant_for(1, 4096, 384), Ok(PD_ROW4S));
        assert_eq!(pd_variant_for(1, 3000, 300), Ok(PD_ROW4S)); // same classes
        assert_eq!(pd_variant_for(1, 3000, 301), Ok(PD_ROW)); // d % 4 != 0: degrades
        assert_eq!(pd_variant_for(1, 64, 384), Ok(PD_GENERIC)); // another class
        assert_eq!(stz_gpu_variant_set(b"pairdist", 1.0, 4096.0, 384.0, 4.0), Ok(gpu::BAD_ARG));
        assert_eq!(stz_gpu_variant_set(b"matmul", 256.0, 1536.0, 384.0, 3.0), Ok(gpu::OK));
        assert_eq!(mm_variant_for(256, 384, 1536), Ok(MM_REG4));
        assert_eq!(mm_variant_for(200, 300, 1100), Ok(MM_REG4));
        assert_eq!(mm_variant_for(256, 384, 384), Ok(MM_GENERIC));
        assert_eq!(stz_gpu_variant_set(b"matmul", 256.0, 1536.0, 384.0, 4.0), Ok(gpu::BAD_ARG));
        assert_eq!(mm_geometry(MM_REG4, 256, 1536), Ok(Geometry { wx: 24 * 4, wy: 1 }));
        stz_gpu_variant_clear();
        assert_eq!(pd_variant_for(1, 4096, 384), Ok(PD_GENERIC));
    }

    #[test]
    fn the_f16_templates_store_b_as_f16_and_widen() {
        for v in [MM_GENERIC, MM_TILE8, MM_REG2, MM_REG4, MM_REG4S, MM_REG8, MM_REG8P] {
            assert_eq!(mm_source(v, true), mm_source_w(v, true, false));
            let h = mm_source_w(v, true, true);
            assert!(h.starts_with("enable f16;\n"));
            assert!(h.contains("var<storage, read> b : array<f16>;"));
            assert!(h.contains("f32(b["));
            assert!(!mm_source_w(v, true, false).contains("f16"));
        }
    }

    #[test]
    fn the_three_output_product() {
        for v in [MM_GENERIC, MM_TILE8, MM_REG2, MM_REG4, MM_REG4S, MM_REG8, MM_REG8P] {
            for h in [false, true] {
                let t = mm_source_tri(v, h);
                assert!(t.contains("cc2 : array<f32>"));
                assert!(!t.contains("cc["));
                assert!(t.contains("(p.has_bias & 1u) == 1u"));
                assert!(t.contains("stz_blk"));
                assert!(std::ptr::eq(mm_source_tri(v, h), t)); // built once
            }
        }
    }

    #[test]
    fn the_generic_text_begins_and_ends_as_the_zigs() {
        let g = mm_source(MM_GENERIC, false);
        assert!(g.starts_with(ops_prelude!()));
        assert!(g.contains("  let E =16u;\n"));
        assert!(g.ends_with("      cc[r * p.n + c] = v;\n  }\n}"));
        assert!(mm_split_source_text().ends_with("  }\n}\n"));
        assert!(WGSL_AXPBY.ends_with("}") && !WGSL_AXPBY.ends_with("}\n"));
    }
}
