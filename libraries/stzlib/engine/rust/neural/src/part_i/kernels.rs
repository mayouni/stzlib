//! The WGSL texts of the resident backbone (neural_backbone.zig) and the vision tower (neural_vit.zig) at stzlib
//! 9f08c4dec, byte for byte: GENERATED from the Zig sources' multiline literals by genk.py (the desk's scratchpad, part
//! I), each Zig line one Rust literal here. The attention's RED family is assembled at run time, once per (W, broken),
//! from the same pieces in the Zig's order (its `attRedSource`, comptime in the Zig); the unit tests below compare every
//! text's length and FNV-1a 64 with the same assembly done by the generator over the Zig text.

macro_rules! prelude {
    () => {
        concat!(
            "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n",
            "@group(0) @binding(0) var<uniform> tile : StzTile;\n",
        )
    };
}

macro_rules! att_head {
    () => {
        concat!(
            "struct P { n_tok : u32, n_embd : u32, n_head : u32, head_dim : u32, scale : f32, pad0 : u32, pad1 : u32, pad2 : u32 }\n",
            "@group(0) @binding(1) var<uniform> p : P;\n",
            "@group(0) @binding(2) var<storage, read> q : array<f32>;\n",
            "@group(0) @binding(3) var<storage, read> k : array<f32>;\n",
            "@group(0) @binding(4) var<storage, read> v : array<f32>;\n",
            "@group(0) @binding(5) var<storage, read_write> outv : array<f32>;\n",
            "var<workgroup> sc : array<f32, 256>;\n",
        )
    };
}

/// `PRELUDE`: the tile uniform every kernel of the family reads
pub const PRELUDE: &str = prelude!();

/// `WGSL_ATTENTION`: the fused multi-head attention, one workgroup per (head, query row), scores in workgroup memory
pub const WGSL_ATTENTION: &str = concat!(
    prelude!(),
    att_head!(),
    "@compute @workgroup_size(64)\n",
    "fn main(@builtin(workgroup_id) wid : vec3<u32>,\n",
    "        @builtin(local_invocation_id) lid : vec3<u32>) {\n",
    "  let id = wid.x + tile.xoff;\n",
    "  let head = id % p.n_head;\n",
    "  let row  = min(id / p.n_head, p.n_tok - 1u);\n",
    "  let base = head * p.head_dim;\n",
    "  let qoff = row * p.n_embd + base;\n",
    "  // 1. scores for this (head,row), split across the workgroup\n",
    "  var j = lid.x;\n",
    "  loop {\n",
    "    if (j >= p.n_tok) { break; }\n",
    "    var dot = 0.0;\n",
    "    let koff = j * p.n_embd + base;\n",
    "    for (var d = 0u; d < p.head_dim; d = d + 1u) {\n",
    "      dot = dot + q[qoff + d] * k[koff + d];\n",
    "    }\n",
    "    sc[j] = dot * p.scale;\n",
    "    j = j + 64u;\n",
    "  }\n",
    "  workgroupBarrier();\n",
    "  // 2. every thread scans for max and sum (n_tok <= 256; no extra sync)\n",
    "  var mx = -3.4028235e38;\n",
    "  for (var t = 0u; t < p.n_tok; t = t + 1u) { mx = max(mx, sc[t]); }\n",
    "  var sum = 0.0;\n",
    "  for (var t = 0u; t < p.n_tok; t = t + 1u) { sum = sum + exp(sc[t] - mx); }\n",
    "  workgroupBarrier();\n",
    "  // 3. normalize this thread's slice in place\n",
    "  var j2 = lid.x;\n",
    "  loop {\n",
    "    if (j2 >= p.n_tok) { break; }\n",
    "    sc[j2] = exp(sc[j2] - mx) / sum;\n",
    "    j2 = j2 + 64u;\n",
    "  }\n",
    "  workgroupBarrier();\n",
    "  // 4. context: one output dim per thread\n",
    "  var d2 = lid.x;\n",
    "  loop {\n",
    "    if (d2 >= p.head_dim) { break; }\n",
    "    var acc = 0.0;\n",
    "    for (var t = 0u; t < p.n_tok; t = t + 1u) {\n",
    "      acc = acc + sc[t] * v[t * p.n_embd + base + d2];\n",
    "    }\n",
    "    outv[row * p.n_embd + base + d2] = acc;\n",
    "    d2 = d2 + 64u;\n",
    "  }\n",
    "}",
);

/// `WGSL_ADD_LN`: out = LayerNorm(x + residual) * w + b, one workgroup per token row (use_res = 0 skips the residual)
pub const WGSL_ADD_LN: &str = concat!(
    prelude!(),
    "struct P { n_tok : u32, n_embd : u32, use_res : u32, pad : u32, eps : f32, pad1 : f32, pad2 : f32, pad3 : f32 }\n",
    "@group(0) @binding(1) var<uniform> p : P;\n",
    "@group(0) @binding(2) var<storage, read> x : array<f32>;\n",
    "@group(0) @binding(3) var<storage, read> res : array<f32>;\n",
    "@group(0) @binding(4) var<storage, read> w : array<f32>;\n",
    "@group(0) @binding(5) var<storage, read> b : array<f32>;\n",
    "@group(0) @binding(6) var<storage, read_write> outv : array<f32>;\n",
    "var<workgroup> part : array<f32, 256>;\n",
    "@compute @workgroup_size(256)\n",
    "fn main(@builtin(workgroup_id) wid : vec3<u32>,\n",
    "        @builtin(local_invocation_id) lid : vec3<u32>) {\n",
    "  let row = wid.x + tile.xoff;\n",
    "  if (row >= p.n_tok) { return; }\n",
    "  let off = row * p.n_embd;\n",
    "  // mean\n",
    "  var s = 0.0;\n",
    "  var i = lid.x;\n",
    "  loop {\n",
    "    if (i >= p.n_embd) { break; }\n",
    "    var val = x[off + i];\n",
    "    if (p.use_res == 1u) { val = val + res[off + i]; }\n",
    "    s = s + val;\n",
    "    i = i + 256u;\n",
    "  }\n",
    "  part[lid.x] = s;\n",
    "  workgroupBarrier();\n",
    "  for (var st = 128u; st > 0u; st = st >> 1u) {\n",
    "    if (lid.x < st) { part[lid.x] = part[lid.x] + part[lid.x + st]; }\n",
    "    workgroupBarrier();\n",
    "  }\n",
    "  let mean = part[0] / f32(p.n_embd);\n",
    "  workgroupBarrier();\n",
    "  // variance\n",
    "  var sv = 0.0;\n",
    "  var i2 = lid.x;\n",
    "  loop {\n",
    "    if (i2 >= p.n_embd) { break; }\n",
    "    var val = x[off + i2];\n",
    "    if (p.use_res == 1u) { val = val + res[off + i2]; }\n",
    "    let d = val - mean;\n",
    "    sv = sv + d * d;\n",
    "    i2 = i2 + 256u;\n",
    "  }\n",
    "  part[lid.x] = sv;\n",
    "  workgroupBarrier();\n",
    "  for (var st = 128u; st > 0u; st = st >> 1u) {\n",
    "    if (lid.x < st) { part[lid.x] = part[lid.x] + part[lid.x + st]; }\n",
    "    workgroupBarrier();\n",
    "  }\n",
    "  let inv = 1.0 / sqrt(part[0] / f32(p.n_embd) + p.eps);\n",
    "  workgroupBarrier();\n",
    "  var i3 = lid.x;\n",
    "  loop {\n",
    "    if (i3 >= p.n_embd) { break; }\n",
    "    var val = x[off + i3];\n",
    "    if (p.use_res == 1u) { val = val + res[off + i3]; }\n",
    "    outv[off + i3] = (val - mean) * inv * w[i3] + b[i3];\n",
    "    i3 = i3 + 256u;\n",
    "  }\n",
    "}",
);

/// `WGSL_GELU`: GELU in place, the tanh form in f32
pub const WGSL_GELU: &str = concat!(
    prelude!(),
    "struct P { n : u32, p0 : u32, p1 : u32, p2 : u32 }\n",
    "@group(0) @binding(1) var<uniform> p : P;\n",
    "@group(0) @binding(2) var<storage, read_write> v : array<f32>;\n",
    "@compute @workgroup_size(256)\n",
    "fn main(@builtin(global_invocation_id) gid : vec3<u32>) {\n",
    "  let i = gid.x + tile.xoff * 256u;\n",
    "  if (i < p.n) {\n",
    "    let x = v[i];\n",
    "    v[i] = 0.5 * x * (1.0 + tanh(0.7978845608 * x * (1.0 + 0.044715 * x * x)));\n",
    "  }\n",
    "}",
);

/// `WGSL_POOL_L2`: the mean over the tokens, then L2-normalised, in ONE workgroup
pub const WGSL_POOL_L2: &str = concat!(
    prelude!(),
    "struct P { n_tok : u32, n_embd : u32, p0 : u32, p1 : u32 }\n",
    "@group(0) @binding(1) var<uniform> p : P;\n",
    "@group(0) @binding(2) var<storage, read> x : array<f32>;\n",
    "@group(0) @binding(3) var<storage, read_write> outv : array<f32>;\n",
    "var<workgroup> part : array<f32, 256>;\n",
    "@compute @workgroup_size(256)\n",
    "fn main(@builtin(local_invocation_id) lid : vec3<u32>) {\n",
    "  // tile.xoff is ALWAYS 0 here (pool runs as ONE workgroup -- its\n",
    "  // cross-dimension reduction has no meaning split across workgroups),\n",
    "  // but the reference must be REAL: a kernel that merely DECLARES the\n",
    "  // tile uniform without reading it gets an auto-layout WITHOUT binding\n",
    "  // 0, and then every bind group the layer builds for it is invalid.\n",
    "  let base = tile.xoff * 256u;\n",
    "  var ss = 0.0;\n",
    "  var i = lid.x + base;\n",
    "  loop {\n",
    "    if (i >= p.n_embd) { break; }\n",
    "    var s = 0.0;\n",
    "    for (var t = 0u; t < p.n_tok; t = t + 1u) { s = s + x[t * p.n_embd + i]; }\n",
    "    let m = s / f32(p.n_tok);\n",
    "    outv[i] = m;\n",
    "    ss = ss + m * m;\n",
    "    i = i + 256u;\n",
    "  }\n",
    "  part[lid.x] = ss;\n",
    "  workgroupBarrier();\n",
    "  for (var st = 128u; st > 0u; st = st >> 1u) {\n",
    "    if (lid.x < st) { part[lid.x] = part[lid.x] + part[lid.x + st]; }\n",
    "    workgroupBarrier();\n",
    "  }\n",
    "  var nrm = sqrt(part[0]);\n",
    "  if (nrm == 0.0) { nrm = 1.0; }\n",
    "  workgroupBarrier();\n",
    "  var i2 = lid.x + base;\n",
    "  loop {\n",
    "    if (i2 >= p.n_embd) { break; }\n",
    "    outv[i2] = outv[i2] / nrm;\n",
    "    i2 = i2 + 256u;\n",
    "  }\n",
    "}",
);

/// neural_vit.zig's `WGSL_ADD`: a += b, elementwise
pub const WGSL_ADD: &str = concat!(
    prelude!(),
    "struct P { n : u32, p0 : u32, p1 : u32, p2 : u32 }\n",
    "@group(0) @binding(1) var<uniform> p : P;\n",
    "@group(0) @binding(2) var<storage, read_write> a : array<f32>;\n",
    "@group(0) @binding(3) var<storage, read> b : array<f32>;\n",
    "@compute @workgroup_size(256)\n",
    "fn main(@builtin(global_invocation_id) gid : vec3<u32>) {\n",
    "  let i = gid.x + tile.xoff * 256u;\n",
    "  if (i < p.n) { a[i] = a[i] + b[i]; }\n",
    "}",
);

/// neural_vit.zig's `WGSL_FLASH`: the flash attention, 32 query rows of one head a workgroup, 16-key tiles
pub const WGSL_FLASH: &str = concat!(
    prelude!(),
    "struct P { n_tok : u32, n_embd : u32, n_head : u32, head_dim : u32, scale : f32, pad0 : u32, pad1 : u32, pad2 : u32 }\n",
    "@group(0) @binding(1) var<uniform> p : P;\n",
    "@group(0) @binding(2) var<storage, read> q : array<f32>;\n",
    "@group(0) @binding(3) var<storage, read> k : array<f32>;\n",
    "@group(0) @binding(4) var<storage, read> v : array<f32>;\n",
    "@group(0) @binding(5) var<storage, read_write> outv : array<f32>;\n",
    "var<workgroup> ks : array<vec4<f32>, 256>;\n",
    "var<workgroup> vs : array<vec4<f32>, 256>;\n",
    "@compute @workgroup_size(32)\n",
    "fn main(@builtin(workgroup_id) wid : vec3<u32>,\n",
    "        @builtin(local_invocation_id) lid : vec3<u32>) {\n",
    "  let id = wid.x + tile.xoff;\n",
    "  let nblk = (p.n_tok + 31u) / 32u;\n",
    "  let head = id / nblk;\n",
    "  let blk = id % nblk;\n",
    "  let raw = blk * 32u + lid.x;\n",
    "  let row = min(raw, p.n_tok - 1u);\n",
    "  let base = head * 64u;\n",
    "  var qv : array<vec4<f32>, 16>;\n",
    "  var av : array<vec4<f32>, 16>;\n",
    "  for (var i = 0u; i < 16u; i = i + 1u) {\n",
    "    let o = row * p.n_embd + base + i * 4u;\n",
    "    qv[i] = vec4<f32>(q[o], q[o + 1u], q[o + 2u], q[o + 3u]) * p.scale;\n",
    "    av[i] = vec4<f32>(0.0);\n",
    "  }\n",
    "  var m = -3.4028235e38;\n",
    "  var l = 0.0;\n",
    "  for (var j0 = 0u; j0 < p.n_tok; j0 = j0 + 16u) {\n",
    "    for (var i = lid.x; i < 256u; i = i + 32u) {\n",
    "      let jj = i / 16u;\n",
    "      let dd = i % 16u;\n",
    "      let j = min(j0 + jj, p.n_tok - 1u);\n",
    "      let o = j * p.n_embd + base + dd * 4u;\n",
    "      ks[i] = vec4<f32>(k[o], k[o + 1u], k[o + 2u], k[o + 3u]);\n",
    "      vs[i] = vec4<f32>(v[o], v[o + 1u], v[o + 2u], v[o + 3u]);\n",
    "    }\n",
    "    workgroupBarrier();\n",
    "    var sc : array<f32, 16>;\n",
    "    var mt = -3.4028235e38;\n",
    "    for (var jj = 0u; jj < 16u; jj = jj + 1u) {\n",
    "      var s = 0.0;\n",
    "      for (var i = 0u; i < 16u; i = i + 1u) { s = s + dot(qv[i], ks[jj * 16u + i]); }\n",
    "      if (j0 + jj >= p.n_tok) { s = -3.4028235e38; }\n",
    "      sc[jj] = s;\n",
    "      mt = max(mt, s);\n",
    "    }\n",
    "    let mn = max(m, mt);\n",
    "    let alpha = exp(m - mn);\n",
    "    l = l * alpha;\n",
    "    for (var i = 0u; i < 16u; i = i + 1u) { av[i] = av[i] * alpha; }\n",
    "    for (var jj = 0u; jj < 16u; jj = jj + 1u) {\n",
    "      let pw = exp(sc[jj] - mn);\n",
    "      l = l + pw;\n",
    "      for (var i = 0u; i < 16u; i = i + 1u) { av[i] = av[i] + pw * vs[jj * 16u + i]; }\n",
    "    }\n",
    "    m = mn;\n",
    "    workgroupBarrier();\n",
    "  }\n",
    "  if (raw < p.n_tok) {\n",
    "    for (var i = 0u; i < 16u; i = i + 1u) {\n",
    "      let o = row * p.n_embd + base + i * 4u;\n",
    "      let r = av[i] / l;\n",
    "      outv[o] = r.x;\n",
    "      outv[o + 1u] = r.y;\n",
    "      outv[o + 2u] = r.z;\n",
    "      outv[o + 3u] = r.w;\n",
    "    }\n",
    "  }\n",
    "}",
);

const RED_MAIN: &str = concat!(
    "fn main(@builtin(workgroup_id) wid : vec3<u32>,\n",
    "        @builtin(local_invocation_id) lid : vec3<u32>) {\n",
    "  let W =",
);

const RED_BODY: &str = concat!(
    "  let id = wid.x + tile.xoff;\n",
    "  let head = id % p.n_head;\n",
    "  let row  = min(id / p.n_head, p.n_tok - 1u);\n",
    "  let base = head * p.head_dim;\n",
    "  let qoff = row * p.n_embd + base;\n",
    "  // 1. scores, and this thread's running max\n",
    "  var lmax = -3.4028235e38;\n",
    "  var j = lid.x;\n",
    "  loop {\n",
    "    if (j >= p.n_tok) { break; }\n",
    "    var dot = 0.0;\n",
    "    let koff = j * p.n_embd + base;\n",
    "    for (var d = 0u; d < p.head_dim; d = d + 1u) { dot = dot + q[qoff + d] * k[koff + d]; }\n",
    "    let sv = dot * p.scale;\n",
    "    sc[j] = sv;\n",
    "    lmax = max(lmax, sv);\n",
    "    j = j + W;\n",
    "  }\n",
    "  red[lid.x] = lmax;\n",
    "  workgroupBarrier();\n",
    "  for (var s = W / 2u; s > 0u; s = s >> 1u) {\n",
    "    if (lid.x < s) { red[lid.x] = max(red[lid.x], red[lid.x + s]); }\n",
    "    workgroupBarrier();\n",
    "  }\n",
    "  let mx = red[0];\n",
    "  workgroupBarrier();\n",
    "  // 2. exponentiate in place, and this thread's running sum\n",
    "  var lsum = 0.0;\n",
    "  j = lid.x;\n",
    "  loop {\n",
    "    if (j >= p.n_tok) { break; }\n",
    "    let e = exp(sc[j] - mx);\n",
    "    sc[j] = e;\n",
    "    lsum = lsum + e;\n",
    "    j = j + W;\n",
    "  }\n",
    "  red[lid.x] = lsum;\n",
    "  workgroupBarrier();\n",
    "  for (var s = W / 2u; s > 0u; s = s >> 1u) {\n",
    "    if (lid.x < s) { red[lid.x] = red[lid.x] + red[lid.x + s]; }\n",
    "    workgroupBarrier();\n",
    "  }\n",
    "  let sum = red[0];\n",
    "  workgroupBarrier();\n",
    "  // 3. context: the token range split parts ways per output dim\n",
    "  let parts = W / p.head_dim;\n",
    "  let dim = lid.x % p.head_dim;\n",
    "  let part = lid.x / p.head_dim;\n",
    "  var acc = 0.0;\n",
    "  if (part < parts) {\n",
    "    for (var t = part; t < p.n_tok; t = t + parts) { acc = acc + sc[t] * v[t * p.n_embd + base + dim]; }\n",
    "  }\n",
    "  pc[lid.x] = acc;\n",
    "  workgroupBarrier();\n",
    "  if (part == 0u) {\n",
    "    var tot = 0.0;\n",
    "    for (var qq = 0u; qq < parts; qq = qq + 1u) { tot = tot + pc[qq * p.head_dim + dim]; }\n",
);

const RED_BROKEN: &str = concat!(
    "    if (row == 1u && dim == 1u) { tot = tot + 0.001 * sum; }\n",
);

const RED_TAIL: &str = concat!(
    "    outv[row * p.n_embd + base + dim] = tot / sum;\n",
    "  }\n",
    "}",
);

/// `attRedSource(W, broken)`: the RED family at workgroup width W -- tree reductions for max and sum, the context's
/// token range split W / head_dim ways; `broken` nudges one output (the checker's negative sibling).
pub fn att_red_source(w: u32, broken: bool) -> String {
    let mut s = String::new();
    s.push_str(PRELUDE);
    s.push_str(att_head!());
    s.push_str(&format!("var<workgroup> red : array<f32, {w}>;\n"));
    s.push_str(&format!("var<workgroup> pc : array<f32, {w}>;\n"));
    s.push_str(&format!("@compute @workgroup_size({w})\n"));
    s.push_str(RED_MAIN);
    s.push_str(&format!("{w}u;\n"));
    s.push_str(RED_BODY);
    if broken {
        s.push_str(RED_BROKEN);
    }
    s.push_str(RED_TAIL);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fnv(s: &str) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in s.bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    #[test]
    fn every_text_is_the_zigs() {
        assert_eq!((PRELUDE.len(), fnv(PRELUDE)), (111, 0xf0a3b3daccfeda86));
        assert_eq!((WGSL_ATTENTION.len(), fnv(WGSL_ATTENTION)), (1978, 0xf6933b4be7b3ecce));
        assert_eq!((WGSL_ADD_LN.len(), fnv(WGSL_ADD_LN)), (2018, 0xd26fcdf099d9e5cf));
        assert_eq!((WGSL_GELU.len(), fnv(WGSL_GELU)), (511, 0xc1fc9ab7964933c8));
        assert_eq!((WGSL_POOL_L2.len(), fnv(WGSL_POOL_L2)), (1509, 0x16f94dd725182bc8));
        assert_eq!((WGSL_ADD.len(), fnv(WGSL_ADD)), (488, 0x086b40c31c49bf2c));
        assert_eq!((WGSL_FLASH.len(), fnv(WGSL_FLASH)), (2554, 0xb3d0523d9d71d3e3));
        let r = att_red_source(64, false);
        assert_eq!((r.len(), fnv(&r)), (2512, 0x5d1be169d9b1a8e2));
        let r = att_red_source(128, false);
        assert_eq!((r.len(), fnv(&r)), (2516, 0x9ab716867bacd120));
        let r = att_red_source(256, false);
        assert_eq!((r.len(), fnv(&r)), (2516, 0xd4bc4ca9f6676e88));
        let r = att_red_source(64, true);
        assert_eq!((r.len(), fnv(&r)), (2573, 0x00cfc5684ad2140b));
    }
}
