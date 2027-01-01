# SOFTANZA GPU PLAN — analysis and phased plan (G0–G6)

Status: PLAN OF RECORD, written 2026-08-07, before any code. To be executed
in a dedicated session. This document is the analysis the user asked for:
which engine to vendor, why, what the two product levels look like, and the
phase gates — with kill criteria, because half of this plan's job is to say
where GPU does NOT pay.

The product vision (user's words, two levels):

1. **A declarative programming API** — GPU compute made approachable the way
   stzRegexMaker made regex approachable: the user describes the computation,
   Softanza generates and runs the kernel.
2. **A backend acceleration service** — demanding operations inside the
   library silently dispatch to the GPU when it wins, without the user
   noticing anything but speed.

And one procurement rule: a wise choice of ONE lightweight,
industrial-strength library to vendor, used everywhere GPU is needed.

---

## 0. The two facts that shape everything

**FACT 1 — the dev machine (measured, not assumed):**

    NVIDIA GeForce RTX 3050 6GB Laptop   driver 32.0.15.6100
    Intel(R) Graphics (iGPU)             driver 32.0.101.7076

Real hardware for G0's measurements, covering both the discrete-NVIDIA and
integrated-Intel cases — the two populations end users actually have.

**FACT 2 — the engine's numeric tier is f64, and consumer GPUs are not.**

WGSL (WebGPU's kernel language) has NO f64 type in core. Consumer NVIDIA
silicon runs f64 at 1/32–1/64 of f32 rate (the 3050 is 1/64). Meanwhile our
CPU matmul already does 15.6 GFLOP/s f64 after the i-k-j + slice work, and
the whole linalg oracle tier (determinant/solve/inverse/QR/Cholesky, with
κ(A)·eps tolerance arguments) is built on f64 bit-stability — we refused to
re-associate additions in cholesky() for exactly this reason.

**Consequence, stated up front so nobody relearns it later: the GPU scope is
the f32-TOLERANT domains — embeddings, similarity/knn/ann distances, neural
(ggml is f32/f16 anyway), FFT-at-scale, raster/image, tolerance-banded
stats — and NOT the f64 solver tier.** The solver tier stays on CPU SIMD,
where it is already fast and bit-stable. A GPU f64 path on consumer silicon
would be transfer-bound, 1/64-rate, and would re-open every oracle tolerance
for a marginal win. This is a scoping decision, not a limitation to fix.

---

## 1. The vendor decision

Candidates actually evaluated against this codebase's constraints (Zig build,
no cmake, vendored deps compiled by Zig where possible, flat C ABI per-domain
DLLs, Windows-first, WASM edge plane in the delivery story):

| | wgpu-native (WebGPU) | OpenCL (ICD loader) | Vulkan direct | ggml-Vulkan | CUDA |
|---|---|---|---|---|---|
| Industrial strength | Firefox's WebGPU core; Chrome's sibling (Dawn) | 15-year workhorse | maximal | llama.cpp lineage | maximal |
| Vendor weight | prebuilt C-ABI binary (~20 MB, official releases) | ICD loader, tiny pure C, **Zig-compilable** | headers + loader, but... | backend sources + SPIR-V toolchain — heavy | SDK — out |
| Kernel language | **WGSL, compiled at RUNTIME from strings** | OpenCL C, runtime from strings | SPIR-V — needs offline shader toolchain | fixed tensor ops, no custom kernels | CUDA C |
| f64 | **NO** (core WGSL) | yes (cl_khr_fp64, 1/64 rate here) | yes (shaderFloat64) | no (f32/f16) | yes |
| Portability | DX12 + Vulkan + Metal + **browser WASM** | Windows/Linux fine; macOS deprecated (stuck 1.2) | all native, no browser | wherever ggml builds it | NVIDIA only |
| Fit for declarative DSL | perfect — generate WGSL text | perfect — generate CL text | poor — SPIR-V is not writable text | none | n/a |
| Fit for WASM edge plane | **1:1 — same WGSL runs in-browser** | none | none | none | none |

**DECISION: vendor `wgpu-native`.** Three reasons, in order:

1. **Runtime kernel compilation from text** is what makes level-1 (the
   declarative API) cheap and natural: stzKernelMaker generates WGSL strings
   the same way stzRegexMaker generates patterns and the W paradigm generates
   conditional code. Vulkan's SPIR-V requirement kills this; only WebGPU and
   OpenCL have it, and of those two:
2. **WebGPU is the only candidate that reaches the WASM edge plane.** The
   delivery plane already ships WASM; WebGPU is the browser's compute API,
   and the SAME WGSL kernels run there. No other option converges the native
   and edge stories.
3. **One API over DX12/Vulkan/Metal** covers the census machine's NVIDIA and
   Intel adapters today and macOS later, with the maintenance weight of one
   binding, not three.

The cost accepted: wgpu-native is Rust, so it is vendored as an official
prebuilt binary (pinned version + checksum) rather than Zig-compiled source —
a first for this repo, and acknowledged as such. The C header (webgpu.h) is
the ABI; Zig binds it like any C library.

**Runner-up, documented for the day the trade changes:** the OpenCL ICD
loader — the genuinely lightest vendoring (small pure C, Zig-compiled, zero
binaries; the runtime comes from GPU drivers, and both adapters here ship
it) and the only lightweight route to f64-on-GPU. Switch criteria: if
prebuilt-binary vendoring is rejected on principle, or a real f64 GPU
requirement emerges. **ggml-Vulkan** is NOT a competitor to this decision —
it is a possible later flag strictly for the neural tier (its Vulkan backend
sources are currently NOT vendored; only the header is), and gets its own
go/no-go in G6.

---

## 2. Architecture — the house laws, applied to a GPU

- **One new DLL: `stz_gpu.dll`.** Devices, queues, buffers, compiled
  pipelines are HANDLES in this DLL's table. Handle tables are per-DLL (the
  ggml-bridge lesson): no other DLL ever receives a GPU handle. Code may be
  shared via @import; handle IDs may not cross.
- **Residency is the entire game.** The string-drain work measured 92% of a
  find's cost in marshalling OUT at FFI speed; over PCIe it is worse. Every
  op takes and returns DEVICE-BUFFER handles so chains run without readback:
  upload once → N kernels → read back once. The Ring face mirrors
  stzNumBuffer: `new stzGpuBuffer(aData)` holds a device handle the way
  stzString holds @pEngine — and the finder-copy lesson applies: no per-call
  wrapper objects around it.
- **Ring has no destructors** (the stzList leak lesson, 33s→50s). Buffer
  lifetime = explicit Free() PLUS a bounded, generation-keyed device-memory
  cache with FIFO eviction, exactly like the list residency keystone. VRAM
  is 4–6 GB here; the bound is not optional.
- **Dispatch is threshold-gated, and the threshold is MEASURED.** First use
  calibrates crossover N per op on the actual machine and caches it. Below
  N: CPU path, always. The perf plans named the wrong line 4/6 times —
  nobody guesses where the GPU starts winning.
- **Failure is fallback, and fallback is COUNTED.** No adapter, driver
  reset, TDR, out-of-VRAM → the CPU path answers correctly and
  `gpu.fallback.count` increments (a bounded record must COUNT what it
  drops). Instruments use house names: `gpu.dispatch.ms`,
  `gpu.transfer.bytes`, `gpu.fallback.count`; a device watcher exposes
  `Name_()` + `Cycle()` so any stzAgentHost can tick it.
- **Windows TDR:** the default 2-second watchdog kills long kernels. Kernels
  are tiled/split by design; this goes in G1's lifecycle layer, not
  discovered in production.

**Level-1 surface (sketch, Softanza-style):**

    oG = new stzGpu()
    ? oG.IsAvailable() + " on " + oG.DeviceName()

    k = new stzKernelMaker()
    k.TakesVector(:A) ; k.TakesVector(:B) ; k.ReturnsVector(:C)
    k.ForEachElement('{ @C = 2.0 * @A + @B }')     # W-string → WGSL
    aC = oG.Run(k, [ :A = a1, :B = a2 ])

    # chained, resident:
    b1 = oG.UploadQ(aBig)
    b2 = b1.ApplyQ(k1).ApplyQ(k2).ApplyQ(k3)       # no readback between
    # (corrected 2026-10-28: this sketch predates G4 and named an Apply that
    # never shipped; the chain lives on the buffer and takes the Q, and
    # ApplyOnQ on stzGpu serves a kernel of several inputs. Run under rnxc:
    # [ 1, 2, 3, 4 ] through x*2, x+1, x*x gives [ 9, 25, 49, 81 ])
    aOut = b2.Download()

**Level-2 seams (silent):** embedding/knn/ann distance scans at corpus
scale, umap/tsne neighbour phases, batched f32 matmul for the ML floor,
FFT-at-scale — each admitted ONLY after G0's decomposition table shows
compute dominating transfer for that op. The f64 oracle tier is explicitly
out.

---

## 3. Phases

**G0 — Crossover spike (the go/no-go).** Vendor the pinned wgpu-native
binary, minimal Zig binding, TWO kernels only (saxpy, f32 matmul). Produce
the decomposition table {upload, dispatch, readback} × {sizes} × {3050,
iGPU} against the existing CPU SIMD paths. Deliverable: measured crossover
points and a kept/killed list of candidate ops. KILL CRITERIA, written
before measuring: any op whose transfer share exceeds compute at realistic
sizes is out; if even resident-chain matmul cannot beat CPU under ~1024²,
the silent-service scope shrinks to batch workloads and the plan says so.

**G1 — `stz_gpu.dll` lifecycle.** Device/queue/buffer/pipeline handles,
WGSL compile-cache (pipelines are expensive; compile once per kernel text),
bounded VRAM cache, calibration store, TDR-safe tiling, instruments,
fallback discipline. Guard: create/free churn, eviction under pressure,
fallback counters — the negative siblings included.

**G2 — Op library.** matmulF32, elementwise family, reductions (sum/dot),
pairwise-distance (the embedding kernel), softmax. Each op ships with a
parity guard against the CPU reference within a per-op tolerance band SET
FROM MEASUREMENT, and exact witnesses captured before any later change.

**G3 — Silent seams.** Wire the G0-approved ops behind existing faces
(knn/ann/embeddings first). Threshold dispatch + residency chains. The user
notices nothing but speed; the guards assert BOTH sides of the threshold
(GPU wins above N, CPU keeps below N — assert the mechanism, not the vibe).

**G4 — Declarative surface.** stzGpu / stzGpuBuffer / stzKernelMaker; the
W-string → WGSL transpiler (the WXT/W lessons apply: LITERAL predicates,
document the transpile); narrated suites that run for real on this machine.

**G5 — Edge convergence.** The same WGSL kernels through the WASM/WebGPU
delivery plane; capability probing joins the deployment gates (a deployment
declares gpu-required / gpu-optional; Deploy() refuses or degrades
accordingly — the service-virtualization precedent).

**G6 — Neural tier option (separate decision).** Evaluate vendoring ggml's
Vulkan backend for the existing ggml path specifically. Own measurement, own
kill criteria; not part of the wgpu commitment.

---

## 4. Risks, named now

- **Prebuilt-binary vendoring** is new here. Mitigation: pinned release,
  recorded checksum, the OpenCL fallback documented above.
- **Laptop thermals** make sustained-throughput numbers lie. G0 measures
  warm AND sustained, and calibration stores the conservative number.
- **f32 parity vs f64 CPU references**: tolerance bands per op, from
  measurement — never "close enough" by eyeball, and never a band copied
  from a comment.
- **Two adapters** (NVIDIA + Intel): adapter selection is explicit,
  calibration is per-adapter, and the iGPU is a legitimate target (shared
  memory = cheaper transfer), not a nuisance.
- **CI has no GPU**: every guard must pass on the fallback path too; GPU
  assertions gate on IsAvailable() and the fallback guard asserts
  correctness-without-device explicitly.

---

## G0 RESULTS — measured 2026-08-07. VERDICT: GO, with the scope the numbers dictate

Environment: wgpu-native v29.0.1.1 (pinned prebuilt, SHA-256 recorded in
`engine/vendor/wgpu/VERSION`), Zig 0.15.2, ReleaseSafe (the shipped mode).
Spike: `engine/tools/gpu_spike.zig` (build line in its header). Both adapters
ran on the SAME backend (Vulkan) to remove the backend confound. Machine was
shared with other sessions — recorded as-is, variance noted where it moved.

Methodology: monotonic clock; per op 3 warmups + 5 timed reps (min AND
median), then 3 s continuous with the first 1 s discarded ("sustained");
CPU samples inner-loop scaled to ≥1 ms; every GPU op timed as
submit+wait-idle (the price a real call pays, submission overhead included);
chain10 = 10 dispatches in ONE compute pass, amortized /10 = the
resident-chain number. Every GPU result verified against the CPU f32
reference: max rel err 6.9e-8 (saxpy), 3.3e-7 (matmul 2048²) — f32
accumulation-order noise, nothing else.

### CPU baselines (this machine, this session — remeasured, not quoted)

| op | n | f32 | f64 (the shipped tier) |
|---|---|---|---|
| saxpy | 4096 | 0.0003 ms | 0.0006 ms |
| saxpy | 4.2M | 1.25 ms (40 GB/s) | 2.65 ms (38 GB/s) |
| matmul | 128 | 0.145 ms (28.9 GF/s) | 0.269 ms (15.6 GF/s) |
| matmul | 512 | 13.9 ms (19.3 GF/s) | 22.8 ms (11.8 GF/s) |
| matmul | 1024 | 101.5 ms (21.2 GF/s) | 329 ms (6.5 GF/s) |
| matmul | 2048 | 1742 ms (9.9 GF/s) | 3563 ms (4.8 GF/s) |

The engine's recorded 15.6 GFLOP/s f64 reproduces at n=128; at 512 today it
read 11.8 (shared machine). Above 1024 the i-k-j loop falls off the cache
cliff — the CPU number the GPU must beat at scale is 5–7 GF/s f64, ~10-21 f32.

### Decomposition — RTX 3050 Laptop (Vulkan), warm-min / sustained, ms

| matmul n | upload | dispatch | chain10/op | readback | GPU GF/s (chain) |
|---|---|---|---|---|---|
| 64 | 0.056 | 0.059 / 0.070 | 0.012 | 0.049 | 41 |
| 128 | 0.073 | 0.095 / 0.083 | 0.025 | 0.056 | 155 |
| 256 | 0.14 | 0.25 / 0.18 | 0.12 | 0.087 | 250 |
| 512 | 0.32 | 1.82 / 1.11 | 0.96 | 0.22 | 280 |
| 1024 | 1.11 | 18.9 / 8.4 | 7.3 | 0.85 | 294 |
| 2048 | 5.0 (5→19 across runs) | 64.6 / 62.1 | 58.5 | 3.06 | 293 |

| saxpy n | upload (2 bufs) | dispatch | chain10/op | readback |
|---|---|---|---|---|
| 4096 | 0.061 | 0.060 | 0.009 | 0.051 |
| 262144 | 0.33 | 0.082 | 0.026 | 0.19 |
| 1.05M | 1.10 | 0.174 | 0.111 | 0.67 |
| 4.2M | 4.35 | 0.53 | 0.43 | 2.79 |

Transfers: upload ≈7.6 GB/s, readback ≈5–6 GB/s. Submission floor ≈55–70 µs
per submit+wait; INSIDE one pass a dispatch costs ~9 µs — pass-batching
amortizes ~7x of the submission overhead (G1 design input).

### Decomposition — Intel iGPU (Vulkan), warm-min / sustained, ms

| matmul n | upload | dispatch | chain10/op | readback | GPU GF/s (chain) |
|---|---|---|---|---|---|
| 64 | 0.34 | 0.24 / 0.33 | 0.089 | 0.26 | 4.8 |
| 128 | 0.20 | 0.62 / 0.78 | 0.11–0.26 | 0.13 | 37 |
| 256 | 0.23 | 2.83 / 0.85 | 0.57 | 0.16 | 57 |
| 512 | 0.45 | 4.4 / 4.4 (first-ever run 19.4: cold clocks) | 4.2 | 0.23 | 64 |
| 1024 | 1.33 | 32.9 / 33.8 | 33.6 | 0.53 | 64 |
| 2048 | 5.0 | 272.7 / 274.6 | 274 | 2.10 | 62 |

saxpy 4.2M: upload 5–7, dispatch 1.6–1.8, chain10/op 0.79–0.87, readback
2.0–3.4. Submission floor ≈220–420 µs. Note: the iGPU's shared memory did
NOT make transfer cheap through wgpu — staging copies still happen (upload
~5 GB/s). The "iGPU = free transfer" hope is dead until/unless G1 measures
mapped-at-creation buffers.

### Kill criteria, applied

**KILLED — standalone elementwise (saxpy and its whole family).** Transfer
share is 92% of one-shot cost at 4M elements on the 3050 (7.2 of 7.7 ms) —
the same 92% the string-drain measured at FFI speed, now over PCIe. One-shot
GPU saxpy LOSES to CPU f32 at every size tested (6.2x worse at 4M, 570x at
4K). Even fully resident, the chain win peaks at 2.9x (4M) and only crosses
CPU at ~256K elements. Elementwise ops are admitted ONLY as links inside
resident chains between compute-dense ops, never as a dispatch of their own.

**KILLED — anything below the dispatch floor.** One submit+wait costs
~60 µs (3050) / ~250 µs (iGPU) before any math. matmul n=64 and n=128
one-shot stay CPU on both adapters. The calibrated threshold gate is not
optional politeness; it is where most of the op catalog actually lives.

**KEPT — f32 matmul and the compute-dense family** (ops doing O(n) work per
element moved: matmul, pairwise-distance, attention-shaped blocks).
Resident-chain matmul at 1024² runs 294 GFLOP/s on the 3050 — 45x the CPU
f64 tier, 14x CPU f32 — and 64 GF/s on the bare iGPU (9x / 2.9x). The kill
criterion ("resident chain must beat CPU under ~1024²") passes on BOTH
adapters with room: the chain crosses CPU at n≈128 (3050) / n≈256 (iGPU).
And this is the FLOOR — a plain 16×16 tile, ~5% of the 3050's peak; G2
tuning has headroom, the decision doesn't depend on it. *(GK3,
2026-10-24: the peak was then a guess. Measured, the card's burst peak
is 7.45 TFLOP/s and 294 GFLOP/s is 3.9% of it; the plan's fractions
read against the measured number from GK3 on.)*

**CONDITIONAL — FFT-at-scale, reductions, softmax.** Between the two poles
measured here (O(1) and O(n) work per element); each gets this same
decomposition in G2 before admission. No op enters the silent tier on vibes.

### Calibrated crossover points (this machine; G3 recalibrates per install)

| | RTX 3050 | Intel iGPU |
|---|---|---|
| matmul one-shot (upload+dispatch+readback) | n ≈ 192–256 | n ≈ 384–512 |
| matmul resident-chain | n ≈ 128 | n ≈ 256 |
| elementwise one-shot | NEVER | NEVER |
| elementwise inside resident chain | ~256K elems | ~1M elems |

### Findings G1 must inherit

1. **Pipeline compile is 5–34 ms cold, 0.4 ms warm** (driver shader cache).
   The WGSL compile-cache is justified by measurement, not principle.
2. **The clock inversion.** On this laptop the GPU idles at low clocks:
   warm-min dispatch at 1024² is 2.3x SLOWER than sustained (18.9 vs
   8.4 ms). A sporadic one-shot call pays the slow number — calibration must
   store the WARM-MIN (conservative), and "sustained" flatters any op that
   ships as occasional calls. (Opposite direction from CPU thermal lying.)
3. **Pass-batching is the cheap residency win**: 10 dispatches in one pass
   amortize submission ~7x (3050). Chains should coalesce into one pass
   whenever dependencies allow.
4. **Transfer variance is real**: the 2048² upload moved 5→19 ms across
   otherwise-identical runs. Calibration should treat transfer cost as a
   band, not a point.
5. f32 GPU vs f64 CPU parity: rel err ≤3.3e-7 vs the f32 reference; vs the
   f64 tier the difference is f32 representation itself — the tolerance-band
   work in G2 starts from these measured figures.

Scope confirmed as planned: f32-tolerant domains only; the f64 solver tier
stays CPU. The silent-service scope does NOT shrink to batch-only — the
resident-chain criterion passed on both adapters.

---

## G1 STATUS — shipped 2026-08-07: stz_gpu.dll, the lifecycle layer

Delivered (guard: `base/test/gpu/gpu_lifecycle_narrated.haro`, 62 asserts
green on this machine + a 9-assert no-GPU probe of the same surface):

- **`stz_gpu.dll`** (engine domain `stz_gpu`; `src/gpu.zig` +
  `ring_bridge_gpu.zig`, loader `engine/stz_gpu.ring`, registered in
  stzRingLibs). wgpu_native.dll is loaded at **Init() time via LoadLibrary,
  never linked** — the DLL loads everywhere, and a machine without the
  runtime or an adapter degrades to counted fallback. CI-safe by
  construction; the guard is deliberately STANDALONE (loads only the engine
  bridge) so an unrelated face breakage cannot mask a GPU regression.
- **Generation-keyed handles**: buffer ids are (gen<<32)|slot; free AND
  evict bump the generation, so stale ids answer STALE — never a silently
  reused pointer (the handle-cliff lesson applied to VRAM). 200-cycle
  churn guard: live-count and byte accounting return exactly to baseline,
  200/200 freed ids detected stale.
- **Bounded VRAM cache, FIFO eviction**, budget settable; eviction is
  COUNTED and the guard names the victim (oldest live) and its negative
  sibling (big budget ⇒ zero evictions).
- **WGSL compile-cache** keyed by kernel text hash: 1 compile + N hits,
  counted separately; malformed WGSL refuses AND counts a device error.
- **TDR-safe tiling**: every kernel binds a layer-owned tile uniform at
  @binding(0) (xoff in workgroups; user buffers start at @binding(1));
  dispatches over the tile limit split along x — one shared uniform serves
  all tiles because writeBuffer/submit are queue-ordered. Guard: wx=16 at
  limit 4 ⇒ EXACTLY 4 submits and a bit-exact result.
- **Calibration store** (op name → crossover threshold): ShouldDispatch
  answers CPU when the device is absent, the op is uncalibrated, or n is
  below the line; GPU only above a measured line. Warm-min basis per G0's
  clock inversion.
- **Instruments** (house names): gpu.dispatch.count/ms, gpu.transfer.bytes,
  gpu.fallback.count, compiles/hits, submits, evictions, live buffers,
  device errors. Counter reset preserves structural gauges (live count).
- **Dispatch is asynchronous** (returns after submit; Sync() or a read
  completes) — residency chains run upload-once → N dispatches → read-once,
  which is the entire G0 case for the GPU paying at all.

Next: **G2** — the op library (matmulF32, pairwise-distance, reductions,
softmax) with per-op parity bands from measurement, on this layer.

---

## G2 STATUS — shipped 2026-08-07: the op library

Seven ops in `engine/src/gpu_ops.zig`, all operating on G1 buffer ids
(upload once → chain → read back once; every op is submit-only except the
reductions, whose scalar answer lives on the CPU by definition):
**matmulF32** (16×16 tiled), **pairdist** (squared L2 rows×rows — the
embedding kernel; no sqrt, knn ranks on squared distance), **axpby / mul /
scale-inplace** (the chain links G0 admitted only inside resident chains),
**softmax** (max-shifted, 3 dispatches: max-reduce, fused exp+partials,
scale), **sum / dot** (per-workgroup shared-mem partials, f64 fold on CPU
in fixed ascending order — deterministic, and EXACT for integer data).

Mechanics worth recording:
- WGSL lives as comptime constants compiled through the G1 compile-cache
  per call — a text-hash lookup against a 60 µs dispatch floor. Ops are
  self-healing across device re-init (Shutdown/SelectAdapter clears
  pipelines; the next call recompiles). No epoch bookkeeping.
- Ops bind params at @binding(1) via `stz_gpu_dispatch_params` (a second
  shared uniform, same queue-ordering argument as the tile uniform);
  data buffers at @binding(2..). Tile uniform stays at @binding(0), so
  every op inherits G1's TDR tiling unchanged.
- Availability gates FIRST, then buffer checks: a dead device answers
  FALLBACK (counted at the refusing layer), not STALE-because-ids-died.
- OUT must be distinct from inputs (WebGPU usage-scope validation).

Parity guard (`base/test/gpu/gpu_ops_narrated.haro`, 37 asserts green):
- **Exact witnesses per op**: integer / dyadic data where every f32
  intermediate is exactly representable ⇒ bit-equality against Ring
  references, including RAGGED shapes (20×48×36 matmul, d=10 pairdist)
  that exercise the tile tails. A later change that breaks one changed
  the math, full stop.
- **Tolerance bands SET FROM MEASUREMENT** on non-dyadic (/251) data:
  matmul k=64 measured 4.05e-7 → band 1e-5 (25x); sum 100k measured
  1.28e-8 → band 5e-7 (39x); softmax measured 8.06e-7 → band 2e-5 (25x).
  The first draft used /256 dyadics and measured a literal ZERO — the
  "tolerance" scene was testing nothing; the measurement pass caught the
  scene design, which is what measurement passes are for.
- **Cross-adapter check**: the iGPU (Vulkan) produced BIT-IDENTICAL
  errors to the 3050 (4.04718e-7 / 8.05825e-7) — the kernels fix the
  accumulation order, so parity is driver-stable, not driver-lucky.
- Negatives: too-small buffers → BAD_ARG, freed → STALE, shut-down
  device → [FALLBACK, 0], zero fallbacks across the whole happy path.
- Chain scene: axpby → mul → scale → sum with no syncs between links,
  exact final scalar — queue ordering carries resident chains through
  the ops layer.

Next: **G3** — silent seams: wire these ops behind knn/ann/embeddings
faces with threshold dispatch (calibration store) + residency chains;
guards assert BOTH sides of the threshold.

---

## G3 STATUS — shipped 2026-08-07: the first silent seam

**`stzVectorIndex.SearchExact()` now runs its full scan on the GPU when
the corpus earns residency.** Measured on this machine: 2.2 ms/query
GPU-routed vs 39.4 ms CPU on a 50k×128 corpus — **17.9x**, same method,
same contract, nothing visible but speed.

Why THIS seam and not the obvious ones — the shape argument from G0,
applied honestly:
- A single-query scan over host data is O(1) flop per byte moved — the
  KILLED shape. What changes the class is **residency**: the corpus
  uploads ONCE at build; each query then moves d floats in and k pairs
  out while doing n·d flops — d flops per byte, compute-dense at real
  embedding widths. Residency is not an optimization of the seam, it IS
  the seam.
- The missing piece was **top-k engine-side** (`stz_gpu_op_topk`,
  read-back + bounded insertion, ties to the LOWER index like the CPU
  scan): a Ring-side pass over 100k distances would have eaten the win.
- stzKnn.Classify stays CPU for now: no batch surface exists, and f32
  distance ties could flip a CLASSIFICATION — a visible behavior change,
  which "silent" forbids. Noted for the calibration era.

The seam's discipline (in `stzVectorIndex._EnsureGpu/_QueryGpu`):
- **The threshold is consulted BEFORE the device**: CalibGet works
  without a device, so a small corpus never pays the ~300 ms Init. The
  gate is build-time (residency is a build-time investment); seed
  threshold n·d = 4M (conservative, ~8x above G0's computed crossover)
  until a calibration pass refines it.
- **:Cosine keeps the CPU** — the CPU index normalizes rows internally;
  raw rows on the GPU would compute WRONG distances. Guarded as a
  negative sibling, not just documented.
- **Any refusal falls through to the CPU path** (eviction → STALE, lost
  device, failed upload): same answer, later. After a runtime refusal
  the index stays CPU (no thrash); a config change re-opens the question.
- f32 distances vs the CPU's f64: same squared-Euclidean contract;
  indices agree exactly on separated data (both sides tie-break on the
  lower index), distance band measured at 1.47e-7 → asserted < 1e-5.

Guard: `base/test/gpu/gpu_seams_narrated.haro` (17 asserts, green; loads
the FULL stzBase because the seam lives in a library face). Both sides
of the threshold asserted by MECHANISM: below the line zero dispatches
and zero residency; above it 3 live buffers, the dispatch counter moves
1:1 with queries, and the answers match the forced-CPU twin. Plus: the
approximate path never touches the GPU, and a mid-life Shutdown()
answers identically through the CPU. The existing
`numeric_vector_index_narrated.ring` suite stays 28/28 green.

Next: **G4** — the declarative surface (stzGpu / stzGpuBuffer /
stzKernelMaker, W-string → WGSL); further seams (batch knn surfaces,
umap/tsne neighbour phases) ride on calibration work in G5.

---

## G4 STATUS — shipped 2026-08-07: the declarative surface

The level-1 vision from §0, working as sketched (suite:
`base/test/gpu/gpu_declarative_narrated.haro`, 20 asserts green; all four
GPU guards green together — 136 asserts):

    k = StzKernelMakerQ()
    k.TakesVector(:A)  k.TakesVector(:B)  k.TakesScalar(:alpha)
    k.ReturnsVector(:C)
    k.ForEachElement('{ @C = alpha * @A + @B }')
    aC = oG.Run(k, [ :A = a1, :B = a2, :alpha = 2.5 ])

    b2 = oG.UploadQ(aBig).ApplyQ(kDouble).ApplyWithQ(kShift, [:d = 100])
    aOut = b2.Download()

- **The transpiler is ENGINE substance** (`gpu_wgsl.zig`): a line-based
  spec (what the maker's declarations collapse into) → validated WGSL on
  the house binding contract (tile@0, params@1 with n + scalars packed in
  declaration order, inputs read at @2.., output read_write last). Any
  binding gets the declarative surface; Ring's stzKernelMaker is one face.
- **The W lessons enforced**: the body is LITERAL — one assignment, the
  declared names, arithmetic, and a 16-function whitelist. Refusals name
  the offender (undeclared vector, unknown identifier, reading the output,
  uncalled function, foreign character, wrong LHS — each guarded). The
  transpile is documented BY ITS OUTPUT: ToWGSL() returns the kernel
  verbatim.
- **Authoring needs no device**: transpile is pure text, so kernels can be
  written and inspected on GPU-less machines (CI included); only the data
  paths require a device, and they raise a clear message without one.
- **Residency proven by the transfer counter, not claimed**: the suite's
  3-op chain (upload → x2 → +100 → download) moves EXACTLY up + down
  bytes across the bus — zero transfer between links.
- **The faces keep the house laws**: stzGpuBuffer's state is two numbers
  (gen-keyed engine id + count), so copy-on-assign is harmless and stale
  ids answer by name; a missing scalar binding RAISES (a missing Ring
  hashlist key silently reads 0 — scanned explicitly); one-shot Run() is
  documented as the doorway, not the fast path (G0's 92% transfer share,
  stated in the class header).
- Ring lesson collected: a `func` after a `class` in the same file becomes
  a METHOD of that class — shared helpers must precede the class.

Remaining phases: **G5** (WASM/WebGPU edge convergence + deployment
gates + real calibration passes) and **G6** (the separate ggml-Vulkan
decision for the neural tier).

---

## G5 STATUS — shipped 2026-08-07: the edge converges, the thresholds are measured

**Edge convergence, PROVEN in a browser, not asserted.** The transpiler
went zero-allocation (fixed stack cursors, no libc) and now compiles into
stz.wasm as the `gpu` group (31.5 KB total; capability key `GpuKernels`
in the builder's map; exports `stz_gpu_wgsl_elementwise` / `_error`).
The proof harness (`base/test/gpu/edge_proof/`, run 2026-08-07, 5/5):

1. stz.wasm transpiled the same spec to **byte-identical WGSL** to the
   native engine's;
2. the browser's WebGPU ran that kernel text and its results were
   **exactly equal** to the native wgpu-native run's (256 f32-exact
   values).

Same spec → same kernel → same numbers, native and edge. The plan's
"the SAME WGSL runs in-browser" claim is now a measured fact.

**Calibration is measured, persisted, and consumed.**
`stzGpu.Calibrate()` walks a corpus-size ladder through the REAL G3
seam, both routes, warm-min per rung (the G0 clock inversion), stores
the first rung the GPU wins by ≥30%, and persists it under
`engine/data/` — `gpu_calib_default.txt` (loadable BEFORE any device;
the seam's cheap precheck reads it) + `gpu_calib_<adapter>.txt`
(per-adapter truth, loaded after Init). Measured here: the GPU wins
from n·d = 64k — the conservative 4M seed was **62x too cautious**;
the calibration pass genuinely changes routing. Authority order in the
faces: explicit CalibSet > persisted file > seed — the loaders are
FILL-ONLY, because a persisted value overriding an in-process explicit
one broke the seam guard the moment both existed (caught by the guard
sweep; the fix is semantic, not a patch).

**The deployment gate is an ADMISSION check.** stzResourceSpec carries
GPU on both roles (a requirement's SetGpuRequired/SetGpuOptional, a
capacity's SetGpuPresent; Meets/Plus/IsEmpty/Text extended). The gate
fires in Run() before a part's FIRST step — NOT inside the provision
op, which only exists for scriptable sites; the first draft put it
there and the gate never ran, while the refuse-scene passed by
COINCIDENCE on an unrelated store failure. The log-by-name assertion
is what caught it, and the guard now asserts "the gpu admission gate
refused" verbatim. Semantics: required + gpu-less site → the step
FAILS and the deploy refuses; optional + gpu-less → proceeds with the
degrade LOGGED (runtime falls back and counts, G1's law); a LOCAL site
answers by probing the real device; a remote site's GPU is its declared
capacity, absent otherwise.

Guards: `gpu_calibration_narrated.haro` (10) +
`gpu_deploy_gate_narrated.haro` (16); the six GPU guards together =
**162 asserts green**; the pre-existing deployment suite stays green.

Remaining: **G6** — the separate ggml-Vulkan go/no-go for the neural
tier, with its own measurement and kill criteria.

---

## G6 — the ggml-Vulkan decision

### Kill criteria, written 2026-08-07 BEFORE the measurement

The question: vendor ggml's Vulkan backend so the neural tier (BERT-family
embeddings, the generative decoder) runs its ggml graphs on the GPU.

- **K1 — workload eligibility by proxy.** The tier's compute is matmul at
  BERT-class shapes (hidden 384–1536, seq ≤ 512) plus token-by-token
  matvec for decoding. The already-shipped wgpu path is a fair PROXY
  CEILING for ggml-Vulkan on this silicon (same GPU, same f32). If the
  proxy cannot beat the tier's ACTUAL ggml CPU route by ≥2x on the
  forward-pass census, a second GPU stack cannot pay: NO-GO.
- **K2 — the vendoring invariant.** This repo builds with `zig build`,
  no cmake, no external SDK. ggml-Vulkan requires its GLSL shader set
  compiled to SPIR-V at build time (Vulkan SDK's glslc + ggml's
  vulkan-shaders-gen tool). Unless pinned pre-generated artifacts make
  the SDK unnecessary for BUILDING and for UPDATING the vendored ggml:
  NO-GO on principle, whatever the speed.
- **K3 — decisive margin for a second stack.** ggml-Vulkan would be a
  SECOND GPU surface — its own device/VRAM/TDR story OUTSIDE
  stz_gpu.dll's counted-fallback discipline. That duplication must buy
  ≥2x END-TO-END on the tier's real jobs (bulk embedding), not merely
  per-op wins: below that, NO-GO.
- **K4 — CI.** CPU must remain the load-time default with the backend
  behind runtime opt-in; a backend that cannot be isolated: NO-GO.

### The measurement (2026-08-07, `base/test/gpu/g6_census_bench.haro`)

The tier's shipped ggml route (`StzEngineMatrixMulGgml`, bridge overhead
included — that IS today's per-call price) against the shipped wgpu op on
resident buffers, warm-min of 5, RTX 3050:

| shape m×k×n | census role | ggml-cpu ms | wgpu ms | ratio |
|---|---|---|---|---|
| 128×384×384 | attn qkv/proj, seq 128 | 1.81 | 0.40 | 4.6x |
| 128×384×1536 | ffn up, seq 128 | 5.20 | 1.07 | 4.8x |
| 128×1536×384 | ffn down, seq 128 | 5.19 | 1.10 | 4.7x |
| 512×384×1536 | ffn up, seq 512 | 8.80 | 3.23 | 2.7x |
| 4096×384×1536 | batch embed | 45.9 | 24.2 | 1.9x |
| 1×384×1536 | decode matvec | 2.85 | 0.28 | (10.3x)* |
| 1×1536×384 | decode matvec down | 2.87 | 0.37 | (7.8x)* |

\* the matvec rows measure the BRIDGE, not ggml: MulGgml re-converts and
re-transposes B on every call (~0.02 ms of actual compute inside 2.85 ms).
Honest read of decode: a matvec is 1 flop per weight byte — G0's killed
shape — and at MiniLM scale (590 KB of weights per matmul) the CPU serves
it from cache faster than any dispatch floor. Decode stays CPU at small-
model scale, full stop. (The bridge-overhead finding is real and now has
its own task: resident tensor handles for MulGgml.)

Forward-pass and batch shapes: 1.9–4.8x for the GPU as shipped, and the
2.7–4.8x band survives even granting the CPU implausibly generous pure-
compute numbers — K1 PASSES for the embedding workload.

### DECISION: NO-GO on vendoring ggml-Vulkan — the wgpu plane is the route

Killed by **K2** and **K3**, despite K1 passing:

- **K2 kills it on the invariant.** ggml-Vulkan's build compiles a GLSL
  shader set to SPIR-V via the Vulkan SDK's glslc plus ggml's own
  generator tool (our vendored ggml has the backend pruned entirely).
  Pinning pre-generated SPIR-V would vendor a build product this repo
  cannot regenerate without installing the SDK — every ggml update would
  re-require it. That is cmake-by-another-name; the invariant holds.
- **K3 cannot even be measured yet** — and that is itself the decision:
  the BERT forward pass ggml-Vulkan would accelerate is NOT IMPLEMENTED
  (neural_embed.zig is at the model-loading milestone; the forward pass
  is its next). Vendoring a second GPU stack for a workload that does
  not exist is premature by definition.

  **CORRECTION (2026-08-07, same day, next session): the K3 premise was
  WRONG.** The forward pass HAS been implemented for some time — full
  BERT-family encoder, NER head, reranker, and a generative decoder —
  and this record repeated neural_embed.zig's STALE HEADER ("the forward
  pass is the next milestone") without reading the file's 900 lines.
  The derive-from-the-label lesson, again. What survives unchanged: the
  NO-GO stands on **K2 alone** (the SDK invariant is independent and
  sufficient), and K1's measured 1.9–4.8x makes the constructive route
  (matmul share through the shipped stz_gpu plane) MORE actionable, not
  less — the workload it would serve exists and now has numeric parity
  coverage (`base/test/neural/bert_parity_narrated.ring`: a committed
  83 KB synthetic BERT + an independent numpy forward; tokenizer ids
  exact, embeddings within a measured 1.6e-7).
- **The constructive route the numbers DO support:** when the forward
  pass lands, its matmul-shaped ~85% can run through the ALREADY-SHIPPED
  stz_gpu plane (the lawful @import pattern gives stz_neural.dll its own
  device context; one GPU discipline, counted fallback, no second
  stack) — the measured 2.7–4.8x is exactly the win ggml-Vulkan was
  supposed to buy, without the SDK, without the second surface.

**Revisit triggers**, recorded so nobody relearns this: (a) a real
large-model generative workload arrives (weights ≫ CPU cache; decode
becomes bandwidth-bound at GB scale, where the 3050's 168 GB/s vs
~40 GB/s CPU is a genuine 4x ceiling), or (b) upstream ggml ships
prebuilt SPIR-V artifacts that make the SDK unnecessary for building
AND updating.

---

## POST-G6: THE CONSTRUCTIVE ROUTE, BUILT — AND MEASURED HONEST (2026-08-07)

The G6 correction said the forward pass exists and its matmul share could
route through the shipped plane. Built: `engine/src/neural_gpu.zig` in
stz_neural.dll (own device — the per-DLL law), fed by ggml's OWN
extra-compute hook (vendored traits.cpp patch, NOTICE'd; stz_matrix links
a return-0 stub). Weights dequantize (F32/F16/Q8_0) + transpose ONCE and
stay resident keyed by (data ptr, model generation); activations stream
through two reused buffers; the verdict is shape-deterministic so ggml's
worker threads agree (thread 0 computes, the per-node barrier holds the
rest); a mid-node device death is kept-promise'd by a scalar fallback and
latches the state to CPU-forever. Guard:
`base/test/neural/neural_gpu_routing_narrated.ring` (17 asserts): the
tiny parity fixture never even WAKES the device; on a real MiniLM the
hook claims 36 nodes above an explicit line and zero below it; the two
routes agree at cos 0.99992 (NOT bit-parity — Q8_0 CPU kernels quantize
activations, the GPU computes full f32, different rounding by design);
the routed path is deterministic.

**And the end-to-end verdict is a LOSS at MiniLM scale: 0.45–0.67x.**
The census's 2.7–4.8x was measured on RESIDENT chains; per-NODE
interception pays an activation upload, a staged readback and a sync on
every matmul while ggml's CPU ops interleave — a graph that hops
CPU↔GPU per node is not a resident chain. G0's transfer law, resurfacing
at graph level, caught by the guard's own timing. So the SHIPPED default
threshold is set where a node can actually pay (~1.5 GFLOP of work —
bert-large at long sequences), MiniLM-class forwards stay entirely on
CPU BY MEASUREMENT, and the guard asserts exactly that as the shipped
behavior. The real small-model win is the RESIDENT BACKBONE — every op
on-device, one upload, one readback — recorded here as the follow-up
that earns the 2.7–4.8x, when a workload justifies building LN/GELU/
attention kernels on the plane.

## THE RESIDENT BACKBONE — criteria written 2026-08-07, BEFORE measuring

The per-node route's follow-up: run the WHOLE encoder on-device (embeddings
gathered, every LN / matmul / softmax / GELU / residual a dispatch, mean-pool
on-device) so a forward pays ONE upload and ONE readback — the shape the
census's 2.7–4.8x was actually measured on.

Cost is real: LayerNorm, row-softmax attention, GELU, bias-add and pooling
kernels, plus a chain executor. So the gate is decided first, by spike:

- **R1 — the floor must clear a REAL bar.** The matmul spine alone (6
  layers of MiniLM's matmuls, resident, ONE sync) must beat the CPU's FULL
  forward (36.6 ms measured) by **≥2x**. The backbone can only be SLOWER
  than its own spine — the other kernels add dispatches. Below 2x there is
  no headroom for them, and the answer is NO-GO.
- **R2 — the plane's contract holds.** New kernels must fit the shipped
  binding contract (tile@0, params@1, ≤8 buffers, 64-byte params). Needing
  lifecycle surgery makes this a different phase, not this one.
- **R3 — parity ≥ 0.999 cosine** vs the CPU forward, the same standard the
  per-node route met.
- **R4 — counted degradation** to the per-node route / CPU on any refusal.

### R1 SPIKE RESULT (2026-08-07) — FAILED, then PASSED once the real
### prerequisite was built. GREEN LIGHT, with the design settled.

`base/test/gpu/backbone_spine_spike.haro` times MiniLM's 6-layer matmul
spine resident, one sync — the backbone's FLOOR (its other kernels can
only add).

| | spine, warm-min | vs CPU full forward (36.6 ms) |
|---|---|---|
| one submit per op (as shipped) | 23.7 ms | 1.55x — **R1 FAILS** |
| batched into one pass | **17.2 ms** | **2.12x — R1 PASSES** |

The diagnostic that turned it: the spine's 180 dispatches split 36 big
projection/FFN matmuls (12.3 ms — real compute) against 144 tiny per-head
attention matmuls (**11.3 ms unbatched for a sliver of the FLOPs**). That
is submission cost, not work — G0's own 60 µs-per-submit vs 9 µs-in-pass
number, at graph scale. Judging the backbone by that would have repeated
the census-vs-bridge error: an implementation artifact mistaken for a
design verdict. So the prerequisite got built (below), and the same spine
re-measured at 17.2 ms — attention's share collapsing 11.3 → 4.7 ms.
Ceiling if attention were free: 2.9x.

**BUILT NOW — batched passes in the lifecycle layer** (`stz_gpu_batch_begin`
/ `_end` / `_active`; guard `gpu_batch_narrated.haro`, 13 asserts). One
pass, one submit, bind groups held until it lands. The correctness catch
that shaped it: tile/params uniforms are written with queue.writeBuffer,
which orders against SUBMITS, not against dispatches inside a pass — a
batch sharing one params buffer would hand EVERY dispatch the last value
written, silently. Each batched dispatch therefore takes its own uniform
slot from a pool, and the guard proves it by running 8 ops with 8
DIFFERENT alphas and asserting element-by-element equality with the
unbatched run (plus the collapse-onto-the-last-alpha failure named as its
negative sibling). A multi-tile dispatch can't share one slot, so it
falls through to the immediate path — correct, just not amortized.
This is independently valuable: every G4 `ApplyQ` chain gets it (60 small
matmuls measured 2.35x faster batched).

**Remaining backbone design, settled by the spike** (the build, next
increment): keep Q/K/V whole and write ONE FUSED multi-head attention
kernel — a workgroup per (head, query row) doing scores → softmax →
context — which removes the per-head slicing that would otherwise have
demanded buffer offsets in the op API (R2's "different phase" trap).
Plus LayerNorm, bias-add, GELU, and a fused mean-pool + L2 kernel; the
embedding gather stays a CPU-side gather + one upload. R3 (≥0.999
cosine) and R4 (counted degradation) then guard it exactly as the
per-node route was guarded.

### BUILT AND SHIPPED (2026-08-07): the backbone runs, at 1.5x

`engine/src/neural_backbone.zig` — the five kernels above and an
executor; guard `base/test/neural/neural_backbone_narrated.ring`
(14 asserts). The design held: keeping Q/K/V whole meant no buffer
offsets were ever needed.

**Correctness judged against GROUND TRUTH, not the sibling path.** The
tiny synthetic BERT's numpy reference is the judge, so a bug shared by
both engine paths would still fail here: **cosine 0.999999986**, worst
element 8.3e-5. On MiniLM, cosine 0.99992 vs the CPU forward (R3 met).
Out-of-scope architectures are REFUSED, not mishandled — jina-bert-v2
(ALiBi + GEGLU) is detected and declined, and the caller keeps its CPU
path (R4, asserted both ways).

**It IS a resident chain, and the counter proves it**: a 9-token
forward moves 1152 bytes up + 128 bytes down, with ONE batched submit
for the whole encoder. No per-layer round trips — the thing the
per-node router could never be.

**Speed: 1.50–1.58x** on MiniLM (24.1–24.8 ms vs 36–39 ms CPU) over
three runs. The spine spike predicted 2.12x; the delivered number is
lower because that spike measured MATMULS ONLY, while the real encoder
adds LayerNorms, GELU, attention and pooling — dispatches the floor
never counted. R1 was a floor on cost, not a promise of speed, and
saying so is the difference between a measurement and a sales figure.
Its purpose still held: it said there was headroom, and there was.

**The bug worth remembering** (it cost this phase's debugging):
`layout: "auto"` builds a bind-group layout ONLY from bindings the
shader statically READS. The pool kernel DECLARED the tile uniform at
@binding(0) and never referenced it, so its layout had no binding 0 —
every bind group built for it was invalid, and the failure surfaced far
away as `wgpuQueueSubmit: BindGroup is invalid`, naming no kernel. **A
kernel must READ the tile uniform, not merely declare it.** Found by
binary-searching the dispatch chain (the five kernels all COMPILED
fine, which is what made it confusing); fixed with a real reference
plus the rule written into that kernel's own comment.

### WIRED IN (2026-08-07): the seam is silent, and the gate is measured

`neural_embed_routed` is now THE embedding entry point — every call in
the library (EmbeddingOf, the semantic index, stzText) comes through it,
and the ENGINE picks the route. Guard:
`base/test/neural/neural_embed_seam_narrated.ring` (16 asserts).

**The gate is a measured crossover in TOKENS**, not a flag — because at
this scale the GPU genuinely loses on short input:

| tokens | 11 | 20 | 29 | 47 | 74 | 119 | 182 | 254 |
|---|---|---|---|---|---|---|---|---|
| routed vs CPU | 0.76x | 1.02x | 1.34x | 1.59x | 1.67x | 1.57x | **1.94x** |

Break-even sits near 20 tokens; the shipped default is **32** — past it
with a real margin, never at it. Below the line the CPU keeps the work,
and the guard asserts that side by the route counters, not by vibe.

Measured at the face: 98 tokens, 24.3 ms CPU → 16.8 ms routed (1.45x),
with cosine 0.99990 between the two routes — callers cannot tell which
one served them, which is the definition of a silent seam.

**One correctness obligation the wiring created and pays**: the backbone
produces ONLY the pooled vector, so the routed path INVALIDATES the
per-token hidden states (`neural_token_dim()` reads 0 afterwards).
Leaving them populated would let a later token-level read return the
PREVIOUS text's states — a silent wrong answer no caller could see
coming. Zero is the honest answer, and the guard asserts it.

**And a guard had to learn to isolate its subject**: with two GPU paths
now live, `neural_gpu_routing_narrated` (the per-node router) saw ZERO
claimed nodes, because the backbone took the work before ggml ever built
a graph. It now pushes the backbone's gate out of reach for its own
scenes — a guard must exercise the path it is about.

Remaining, unforced: batch the embedding gather, and widen scope to
GEGLU/ALiBi if a workload asks for it.

One day, one plan of record, every phase gated by measurement: the
go/no-go spike (GO, with elementwise killed honestly), the lifecycle
DLL, the op library with exact witnesses, the 17.9x silent seam, the
declarative surface with the engine-resident transpiler, the browser-
proven edge convergence with measured calibration and the deployment
admission gate, and a NO-GO where the numbers and the invariants said
no. 162 guard asserts stand behind it. The f64 solver tier never moved
off the CPU — by decision, start to finish.

---

## GK — THE KERNEL FOUNDRY. What Proteus teaches this plane, and what it does not (2026-09-09)

Source studied: Databricks, *Achieving Extreme Efficiency through
Specialized GPU Kernel Generation* (Li, Khudia, Jin, 2026-09-04) — the
Proteus harness: agents propose kernels, a controlled checker verifies
them against a reference, only verified candidates are timed, winners
seed the next round; kernels specialized per runtime SHAPE reached
1.8–5.2x over vLLM's best on Qwen 3.5 122B / B200.

Read against what this plane already is (G0–G6 + the resident backbone,
~460 guard asserts), the paper's four findings sort into three bins:
**things this plane already does and the paper independently confirms**,
**one thing the paper shows this plane has NOT done**, and **one thing the
paper does that this plane should refuse.** The ids below use two
capitals (GK) so the plan checker can see them — it cannot see G0–G6,
whose one-capital ids fall outside the item grammar (`CONCLUSIONS.md`
2026-09-08 03:05, found on the GUI plan; TRUE OF THIS PLAN TOO, and left
for its own item).

### GK.1 — the four findings, mapped

**Finding 1 — "the checker, not the prompt, is where the design time
goes."** Proteus's list of measurement bugs is this plane's own paid
history under other names:

| Proteus found | this plane's name for it | where it was paid |
|---|---|---|
| a candidate reused compiled code left from an earlier attempt and looked cheaper | the WARM/COLD split — the compile cache is a feature (7–13 ms/pipeline) and a confound | G0's "clock inversion": warm-min AND sustained, never mixed |
| the two sides were not doing the same work (graph replay vs per-launch) | "a control that moves means confounded" | the house rule since G0; the backbone R1 spike |
| strong on the visible sizes, weak on the unseen | a pin on an OUTCOME, not a promise | the stale gg_image_primitive pin; the dyadic /256 fixture that measured ZERO error |
| impossible speedups (>100x) flagged against physical limits | — **ABSENT** — | nothing here refuses a number that beats the bus |
| time the winners AGAIN before seeding the next round | "5 runs minimum; a re-run is the most expensive wait" | PX law |

So the culture is confirmed rather than imported. What is NOT here is
the fourth row, and it is cheap: G0 measured this machine's ceilings
(matmul ≈293 GFLOP/s on the 3050, readback 5–6 GB/s, upload ≈7.6 GB/s,
submit floor 55–70 µs). A candidate whose measured time implies MORE
than that is a measurement defect by construction, and the checker
should say so by name instead of recording it as a win.

**Finding 2 — "the agent must not time its own work."** Proteus keeps
timing and correctness in the loop, outside the proposer, because a
proposer that measures itself optimizes the measurement. This plane's
current arrangement: the seam's calibration ladder times in RING
(`stzGpu.CalibrateWith`, wall clock via `StzEngineWatchTimestampNs`),
and the store it writes is consumed by the engine's `should_dispatch`.
That is the proposer's side of the line holding the stopwatch. The
engine-is-the-product law says the same thing Proteus does from the
other direction: **verification and timing belong in `stz_gpu.dll` as
one primitive, and the Ring face only READS its verdict.** One timer is
also one fewer than the paper uses to cross-check; wgpu exposes
timestamp query sets where the adapter supports them, which gives a
second, GPU-side clock for the same dispatch — two clocks that disagree
are the tell that the wall clock caught something other than the kernel.

**Finding 3 — "specialize to the shape; a generic kernel for every
shape is suboptimal."** Here the paper reaches something this plane has
NOT done, and the code says so plainly:

- every op in `gpu_ops.zig` is ONE kernel: matmul is a fixed 16x16 tile
  (`TILE = 16`), every elementwise kernel is `@workgroup_size(256)`, the
  transpiler hard-codes 256; no variant exists for any op;
- the calibration store is `op name → one threshold` (a wyhash of the
  name → `f64`), so `should_dispatch("pairdist", n)` knows the problem's
  SIZE and nothing about its SHAPE — `n·d` = 64k routes the same whether
  it is 64k×1 or 256×256;
- the backbone's gate is one dimension (32 tokens) over a shape that is
  really (n_tok dynamic × n_embd static × n_head static) — the paper's
  exact "static model parameter × dynamic request factor" case.

The paper's Batch-1 vs Batch-4 result is the argument: the same
operation wanted DIFFERENT kernels at two shapes, and the win at one
shape was "not a universal replacement." This plane's law is already
"gated by MEASURED thresholds"; the paper says the threshold has one
dimension too few. The honest caveat is scale: Proteus searched
thousands of Triton/CUDA variants per shape on a B200 fleet where 1.6x
on one kernel is paid for by the fleet's power bill. Here the op set is
nine kernels and the knob set is tile edge, workgroup width and
vectorized loads. Whether specialization PAYS at this scale is exactly
the kind of claim this plane does not believe until measured, and GK2
below is that measurement with its kill line written first.

**Finding 4 — "the knowledge layer must be tiny, situation → action,
and scoped; anything else becomes the cost."** Proteus's Figure 2/3 —
most tokens spent fetching and routing memory, none of it making the
next kernel better — is the strongest external confirmation this plane
has received for a decision it made without knowing it: **the
calibration file IS a knowledge layer, and it stores exactly one
sentence per situation** ("on adapter X, op Y, from n=64k, dispatch").
No prose, no lesson, no advice. The paper's rule — *"if a takeaway
cannot name the situation and the action, it is not worth putting in
the prompt"* — is the store's format already. Two refinements follow:
the situation key gains the shape (finding 3), and the store keeps the
LADDER that produced the threshold, not just the threshold. A stored
number with no trace is a pin on an outcome; the paper's Figure 4 says
the trace — rejected, correct-but-slower, winner-attached-to-shape — is
the artefact, and this house learned the same thing from a green guard
that was pinning an encoder's old answer.

### GK.2 — what this plane REFUSES from the paper, and why

**No LLM kernel proposer is built.** Proteus's own conclusion is that
"generation is the cheap step." The search space here is small enough
to ENUMERATE — nine ops × a handful of knobs × a shape-class ladder —
so the proposer is a for-loop in Zig, which is Rung 1 of the Model
Foundry (no neurons) applied to kernels. That is not a lesser version of
Proteus; it is the same architecture with the proposer replaced by the
cheapest thing that fills the role. An agent proposer becomes worth
building only when a workload asks for a kernel the enumeration cannot
reach (a fused kernel, a new op) — G6's law, applied to our own
ambition. When that day comes, the checker built in GK0 is UNCHANGED:
the proposer's side of the line is the only side that changes, which is
the paper's closing argument ("give the agent autonomy over how a
kernel is written; keep the loop as the channel for memory and
evaluation").

And when it comes, the governance already exists: a proposed kernel is
work REHEARSED in a workbench, the checker is the COMMITTING ACTOR (the
safe-world binding, unchanged), a store entry is COMPENSABLE (revert to
the previous variant — the reversibility contract), and a proposer that
scores its own candidates is refused at REGISTRATION, not caught at
commit (the registration gate). None of that is designed here; it is
simply not designed against.

**No CUDA/Triton.** WGSL through wgpu is the single GPU surface (the
counted-fallback discipline, G0's decision); the paper's Triton backend
is not a vendor question this plane reopens.

### GK.3 — the phases, kill criteria written before code

**GK0 — the checker as an engine primitive.** `stz_gpu_verify(ref,
cand, shape, band)` in `stz_gpu.dll`: runs reference and candidate
kernels on the SAME device buffers with the SAME inputs, equalizes cache
state (both warm, or both cold — never one each), compares within a
band, times both with the wall clock AND the wgpu timestamp query set
where the adapter has it, warm-min over N reps, and REFUSES by name any
result faster than the measured roofline (G0's numbers, per adapter,
re-measured at Init rather than quoted). GUARDS, the negative siblings
first: a candidate that skips the rows the visible fixture does not read
is CAUGHT by the hidden-shape check; a candidate that writes the right
answer but reports an impossible time is REFUSED by the roofline; two
identical kernels verify equal and time within the measured jitter band
(the control that must not move). Ring's Calibrate() becomes a READER
of this primitive. KILL: if the timestamp-query feature is absent on
both adapters here, the checker ships with ONE clock and says so — not a
kill, a recorded limit.

**GK1 — the shape-keyed store.** Calibration key becomes
`(adapter, op, shape-class)` where a shape class is the bucketed
(rows, cols, inner) — powers-of-two buckets, so the class count stays
small and the store stays a table, not a database. The LADDER persists
beside the threshold. `should_dispatch` takes the shape. The seam
(stzVectorIndex) and the backbone gate (`g_min_tokens`) consult the
shaped key. Verification at OFF-LADDER shapes is the hidden set — a
threshold is trusted only if a shape it was not calibrated on agrees
with it. KILL: if shaped thresholds differ from the flat one by <20% on
every class measured on both adapters, the shape dimension is NOT
worth its complexity here, and the store stays flat — recorded.

**GK2 — op variants, by enumeration.** Not started. For matmul and pairdist (the
two tiled ops): tile edge {8, 16, 32} × workgroup width {64, 128, 256}
× vectorized loads {off, vec4}. For the elementwise family: workgroup
{64, 128, 256}. A Zig for-loop proposes, GK0 verifies and times, GK1
records the winner per shape class. KILL, written now: **if no variant
beats the generic kernel the op library carries by ≥1.3x on ANY shape
class on BOTH adapters, the variant table is refused**, the paper's specialization
thesis is recorded as "does not pay at this op count on this hardware,"
and the generic kernels stay — with GK0 and GK1 kept, because a checker
and a shaped store are worth having even when they only ever confirm
the default.

**GK3 — the proposer seam (a DOOR, not built).** Not started. stzKernelMaker is
already the proposer's write surface — it refuses malformed kernels by
name before any device sees them (Proteus's "static checks" stage). GK3
is the CONTRACT that lets anything else stand on the proposer's side of
the line: a candidate is a spec + a shape class; the checker's verdict is
the only score; the store is the only memory. Built when a workload
asks for a kernel enumeration cannot reach. Not before.

### GK.4 — the sentence to carry

*Generation is the cheap step. The checker and the memory are the
product — and this plane had already built them, one dimension short.*

---

## GK0 STATUS — shipped 2026-09-09: the checker as an engine primitive

Guard: `base/test/gpu/gpu_verify_narrated.haro` — **26 asserts green,
2.6 s**, first run. Gate on the guards the change reaches (device
creation and the immediate dispatch path): lifecycle 62, ops 37,
declarative 20, batch 13, calibration 10, seams 17, render lifecycle
74, deploy gate 16, neural backbone 10 — **259 green**. Two Zig unit
tests on the pure judge and the comparator.

**What shipped.** `engine/src/gpu_verify.zig`, one primitive:
`stz_gpu_verify(ref, cand, shape A, shape B, reps, band)` runs both
kernels on the SAME device buffers at a visible shape and a HIDDEN one,
compares every output element, times both the same way (warm on both
sides — the correctness pass is the warm-up, alternating A B A B,
warm-min), on TWO clocks where the adapter has them (wall around
dispatch+sync; wgpu timestamp queries inside the pass, requested at
device creation and re-requested without if refused), and refuses by
name any time under floors it MEASURED on this device. The verdict and
every measurement are result slots; `stzGpu.Verify()` only reads them.
The Ring face owns the hidden set — an odd, tile-uneven size over the
reversed tail of each input (a permutation, so every value stays in the
kernel's domain) — and accepts a maker or raw WGSL as the candidate,
which is how a hand-written variant, or a cheat, gets checked.

**The negative siblings, all caught:** a candidate that answers the
visible fixture without reading its input (`out[i] = 2i` when
`a[i] = i`) is EXACT at the visible shape and wrong by 8190 at the
hidden one — `mismatch-hidden`, first element named. A constant offset
is `mismatch` by exactly 0.5 from element 1, and a mismatch is never
timed. The judge refuses 1 GB in 0.01 ms and any time under half the
smallest dispatch, and accepts the reference's own time. The control —
a kernel against itself — sits at speedup 1.01 inside a 0.23 ms jitter.

**Measured on the 3050, this run:**

| floor | value |
|---|---|
| copy bandwidth (16 MB, warm-min) | 89.0 GB/s |
| smallest dispatch + sync | 0.087 ms |
| 4096-element kernel, wall clock | 0.088 ms |
| the same kernel, GPU timestamps | **0.0057 ms** |

**THE FINDING, and it changes GK1/GK2:** below roughly 100 µs of
work, the wall clock measures the SUBMIT, not the kernel — the
4096-element dispatch reads as 88 µs on the wall and 5.7 µs on the
device, a 15x gap that is pure submission floor. Every speedup this
plane has ever reported for a small kernel was a ratio of two submit
floors. So: **GK2's variant comparisons must use the GPU clock** (the
kernel's own cost is what a tile size changes), while **GK1's routing
decision keeps the wall clock** (a caller pays the submit whether or
not the kernel is fast). Two clocks were not a refinement; at this
plane's sizes they measure different things. One clock stays a
recorded limit for adapters without timestamp queries.

**Paid for on the way:** the roofline needs an allowance — a working
set that fits in cache legitimately beats DRAM bandwidth, so the bus
floor carries 8x headroom and the submit floor a 0.5x one, both
written beside the numbers; a floor that refuses a legitimate result
is worse than one that lets a marginal one through. And `zig test` on a
single engine file needs only the wgpu include path — the DLL's
functions are resolved at runtime, so nothing links.

**Not this plane's, found by building in a fresh worktree:** `stz_http`
does not build from a clean checkout — `nghttp2ver.h` is gitignored
(generated from its `.in`) and nothing in `build.zig` generates it.
Recorded for the HTTP desk.

Next: **GK1**, the shape-keyed store — with the clock split above as
its first design input.

---

## GK1 STATUS — shipped 2026-09-09: the shape-keyed store, and what measuring it found

Guard: `base/test/gpu/gpu_calibration_shaped_narrated.haro` — **39
asserts green**. Gate on the guards the change reaches: calibration 10,
seams 17, verify 26, lifecycle 62, ops 37, declarative 20, batch 13,
deploy gate 16, render lifecycle 74, neural backbone 10 — **285 green**.
Zig unit tests on the class function and the route's precedence.

**What shipped.** The engine store gains a shape: `(op, n-class,
d-class) → measured cpu/gpu ratio`, classes being powers-of-two
ceilings, ratio 0 = unmeasured. One margin (1.3x) lives in the gate.
The route: a measured class decides by its ratio; an unmeasured class
falls back to the flat line on n·d; and G5's authority order — explicit
> persisted > seed — is carried to shapes with an `explicit` flag, so a
guard forcing a route through the flat knob keeps working after a file
has filled the classes. The seam (stzVectorIndex) consults the shaped
decision device-free before Init and again after. Persistence carries
three kinds of line — the flat crossover, `shape` rows per class, and
`ladder` rows with the cpu/gpu milliseconds that produced them (the
trace, finding 4). `stzGpu.CalibrateShaped()` walks a dimension ×
corpus grid through the real seam, sets the flat line to the most
conservative crossover (or "beyond the ladder"), **re-measures its
first cell at the end as a control and refuses to persist a grid whose
control moved**, and checks itself at two shapes the grid never held —
one inside a measured class, one outside — reporting each as decisive
or marginal.

**THE KILL LINE, applied honestly: the shape dimension does NOT pay for
pairdist on this hardware.** The grid, both adapters, device awake:

| n·d | ratio at d=64 | d=256 | d=1024 | adapter |
|---|---|---|---|---|
| 256k | 0.28 | 0.29 | — | iGPU |
| 1M | 0.72 | 0.60 | 0.88 | iGPU |
| 4M | — | 1.94 | 2.16 | iGPU |
| 256k | 2.08 | 2.29 | — | 3050 |
| 1M | 0.84 (outlier; 3.05 in a second run) | 4.27 | 4.86 | 3050 |
| 4M | — | 2.50 | 2.29 | 3050 |

At equal n·d the ratios agree across dimensions within the run-to-run
noise; the crossover is ~256k on the 3050 and ~4M on the iGPU for every
dimension the ladder reached. The 4x "spread" the first probe reported
on the iGPU was a slow-state artefact (below). **So the shaped classes
reproduce the flat line's decisions and add no routing information for
this op.** The store stays — built, guarded, and the place GK2's
per-class variants will live — but the plan records that its first
tenant did not need it. The flat number on disk was RIGHT for the 3050
awake (256k) and wrong for the iGPU (which wants 4M); per-adapter files
carry that.

**THE FINDING THAT COST THE DAY, and it applies to every GPU number
this plane has ever recorded on this machine: the RTX 3050 (laptop,
power-gated) enters a slow state after ~10 s idle, in which EVERY
submit pays a fixed ~2 ms and a 32 MB copy takes 9 ms instead of 0.4
(13 GB/s instead of 85).** Hundreds of tiny queries do not lift it;
~250 ms of sustained heavy work does. Ring building a large corpus
between cells is exactly a 10 s idle, so a calibration grid measured
half its cells in each state and the "flat rule wrong on 6 of 11"
verdict was a verdict on the state. Found by a control that moved (the
same cell at 0.55 and 3.97 ms in one process), isolated by elimination
— not VRAM (0 evictions), not harness memory (24M live Ring numbers
changed nothing), not an adapter switch (opened right after the iGPU,
0.68 ms), not 3 s of idle — and confirmed by 10 and 20 s of idle and by
the two clocks: in the slow state the GPU clock grew 2.5x and the wall
4x for the same kernel. **`stz_gpu_wake(cap_ms)` is the answer**:
adaptive copies until one runs at full speed, then settle, then stop —
an asleep 3050 costs ~250 ms, an awake one ~10 ms. Every rung wakes
before its GPU timing; GK0's floors wake before measuring (a floor
measured asleep reads 6.5x low, which would make the roofline refuse
honest results). The idle penalty itself is real for sporadic callers
and is NOT modelled by the routing margin: recorded as **GK1b — idle-
aware routing** (the engine knows the time since its last submit),
not built.

**Two more things paid for.** The rung forced the flat line and never
restored it, so the second hidden check read a line of 1 — and AGREED
BY COINCIDENCE in the first run (measured 1.63x) before disagreeing in
the second (1.09x). A hidden check near the line is marginal, and now
says so. And the rung leaked three device buffers per cell; it frees
them.

Next: **GK2**, op variants by enumeration — on the GPU clock, with the
device awake, per shape class; the kill line (no variant ≥1.3x over the
generic anywhere on both adapters) stands.

---

## GS — THE SILENT SEAMS SURVEY: where the GPU should work under the scene (2026-09-09)

The author's question: across the whole library, where should the GPU
mechanism run beneath an operation so that the caller notices nothing
but the speed? This section is the answer, library-wide, with every
candidate scored against laws this plane MEASURED rather than assumed,
and every refusal named so it is not re-proposed.

### GS.1 — the scoring laws (all measured, all already in this file)

A silent seam pays only when ALL of these hold:

1. **Residency exists or is cheap to build.** G0: a one-shot transfer is
   92% of the cost; G3: "residency is not an optimization of the seam,
   it IS the seam." A candidate that takes a bare slice per call must
   first hold its data in an engine handle across calls.
2. **f32 is tolerable, with the band written per site** (FACT 2, the
   compute model's class-2 rule). The f64 solver tier is out by
   decision, and stays out.
3. **Compute-dense, not streaming.** The memory wall killed standalone
   elementwise on BOTH accelerators (G0 and the multicore spike agree).
   Only chains and O(n²)-class work qualify.
4. **Work per call clears the awake floors** — 0.087 ms per submit, a
   seam query ~0.15–0.6 ms with its readback — and the caller's usage
   pattern is known: a sporadic caller on this laptop also pays the
   ~2 ms idle penalty GK1 measured (GK1b). Batch and offline work is
   the natural home; interactive per-call work must clear the floor by
   the margin every time.
5. **Correctness is stated:** bit-identical by construction (class 1),
   or a written band and a tie rule (class 2). "Deterministic by law"
   is a class-2 obligation the GPU must meet in writing.

And two GK laws for whoever builds one: **wake the device before any
timing** (GK1), and **compare kernels on the GPU clock, route on the
wall clock** (GK0).

### GS.2 — the seams worth building, in order

| id | where | what | residency | f32 | mode | evidence | owner |
|---|---|---|---|---|---|---|---|
| **GS1** | `sound.zig`/`fft.zig` offline render, `convolveReal` | FFT convolution of a sound with an impulse response | sound `Buf` handles exist | 1.75e-6 measured, inside audio's noise floor | batch | **SN0 kill criterion #3 PASSED and was SIGNED: 19.0–22.7x on the 3050, 12.9x iGPU, 60 s render 62 ms vs 1,400 ms. No GPU code exists in the sound engine.** Approved and unwired. Prerequisite recorded there: twiddles from an uploaded table on the iGPU (per-butterfly `cos/sin` reads −91 dB). | sound desk (the GPU plane provides `stz_gpu` FFT ops) |
| **GS2** | `soundanalysis.zig` `spectrogram` (feeds `onsets`, `tempo`) | thousands of independent Hann-windowed FFT rows | resident `buffer_id` | class 2: the guard pins 1-thread = 4-thread bit-identical; a GPU path needs a written band (the same 1e-6 class as GS1) | batch | already threaded ad hoc (`threads=4`, ungated); rows are embarrassingly parallel — one batched pass, one readback | sound desk |
| **GS3** | `graph_layout.zig` `force` ← `stzGraphCanvas._LayoutForce()` | Fruchterman-Reingold: O(n²) repulsion × 160 iterations | slice per call; positions are `f32` ALREADY | native f32 | interactive per picture | **the WGSL kernel exists and is guarded** (`graph_layout_determinism.ring`: index-order repulsion, no atomics, 10k nodes in 121–155 ms for 60 iterations, bit-identical across 4 processes); the shipped face runs the CPU loop. GG1's own kill line (10k nodes < 2 s) is met by the guard's kernel. | graph desk (GG's item) |
| **GS4** | `cluster.zig` `topKResident` on `cluster.Dataset` (stats bridge) | k-nearest scan on a RESIDENT n×d matrix — the same pairdist+top-k the stzVectorIndex seam already runs on the GPU | **handle exists** (the bridge says marshalling was 34 of 34.3 ms) | f64 in; the seam's measured 1e-7 band applies | interactive per query | the ideal shape (upload once, query many) with the kernel already shipped (G2 pairdist + G3 top-k); the only new work is the route inside the resident face, gated by the SAME calibration store as the index seam. Tie rule "smaller distance, then smaller index" must be reproduced on the GPU path — the index seam's guard proves the pattern. | GPU plane |
| **GS5** | `base/stats/stzDataSet.haro` `CorrelationWith`/`CovarianceWith` | a p-column correlation MATRIX computed as p² Ring-level crossings into `stats.zig` | none (per-column `StzStats` handles) | class 2 (tolerance-banded stats) | batch | **first a crossing defect, then a GPU shape**: the matrix form does not exist engine-side; once it does (one crossing), it is `XᵀX` on centered columns — a resident matmul at f32 for large n·p. The engine step pays on its own; the GPU step is gated by measurement. | numeric desk |
| **GS6** | `tsne.zig` (`conditionalP`, `klGradient`), `umap.zig` (`buildGraph`, `knnExact`), `density.zig` (dense targets and gradients) | O(n²) kernels per epoch, dozens to hundreds of epochs | bare slices per call; `ptsne`/`pumap` hold a net + P matrix across epochs = the ML tier's clearest resident chain | tolerance-based objectives (KL, correlation) | batch | the same shape as the resident BERT backbone: build residency once, run the epoch chain on-device, read positions back once. Needs a GK0-checked spike per kernel BEFORE any seam; memory wall bites first on the n×n allocations. | GPU plane, after GS4 |
| **GS7** | `cluster.zig` `kmeansRun` | assignment n·k·d + centroid update × iterations | points per run | "deterministic by law" ties (first-k-distinct start, comparison-order ties) ⇒ class 2 with a written index-order tie rule | batch | assignment is the pairdist kernel again; centroid update is a segmented reduction — the same batched-pass shape as the backbone's pool. | GPU plane, after GS6's spike |
| **GS8** | `sound.zig` `resampleSinc` | windowed-sinc polyphase, out_frames × channels × taps | resident `Buf` | f32 samples | batch (never the callback — FACT 5) | SN0 finding 4 named it the first thing worth a resident buffer; 1.17 ms per second of audio is ~20x the mix cost. Multicore first (the sound plan's own order), GPU only if the batch tier still asks. | sound desk |

**What "silent" requires of every one of them, from the seams that
already work:** the threshold consulted BEFORE the device (a small input
never pays Init's ~300 ms); a counted refusal and a CPU path that stays
the truth; the dispatch and transfer counters as the guard's witness
(the mechanism, not the vibe); per-adapter calibration through
`CalibrateShaped`'s control; and the GPU path's answer compared against
the CPU path on a fixture built to expose the tie rule.

### GS.3 — refused, with the law that refuses each

- **The f64 solver tier** — `matrix.zig` f64 paths, `linalg.zig` (LU,
  QR, Cholesky, SVD), `eigen_general.zig`, `poly.zig`, `optim.zig`:
  out by FACT 2 and by the compute model. Their speed path is the
  multicore tier, already shipped and gated.
- **`matFn` and the ~40 elementwise transcendental wrappers**: f64 AND
  standalone elementwise — fails two laws at once. Listed so it is not
  re-proposed; the resident-chain form is GS-numbuf below.
- **`stzNumBuffer` chains**: the residency keystone and exactly the
  ApplyQ chain shape G4 proved — but the buffer is the f64 numeric
  tier, its `sum` routes to the compensated-summation authority, and
  the tier's promises are bit-exactness. A GPU f32 shadow would break a
  promise the tier makes in writing. **Door, not seam**: an explicit
  `stzNumBuffer32` (an f32 buffer that declares its band) could own
  GPU chains without touching the f64 tier. Not built until asked.
- **`stats.zig` reductions** (compensated sum, centered SS, variance):
  the 1e16+1000×1.0 pathological case must come out EXACT; a GPU
  reduction cannot promise that. Multicore already gives 2–4x under a
  written justification.
- **PageRank / betweenness / closeness** (`graph.zig`): refused by the
  graph plane's own rule — only what a PICTURE needs gets a GPU path;
  a general graph-compute library is G6's error. Revisit only if a
  picture asks for a metric above the 20k-node ceiling.
- **`autodiff.zig` tape**: sequential by data dependence; a scalar tape
  has no width. Only a BATCHED evaluation over many inputs would — and
  nothing asks for one.
- **`apriori.zig`**: hash-map insertion order is part of the asserted
  answer — hostile to any parallel path.
- **`crypto_pbkdf2_sha256`**: serial by DESIGN; parallelising a key
  derivation function defeats it.
- **Plot renderers** (`plot.zig`): the cost is string emission, not
  arithmetic. **PNG encode**: deflate is a serial dependency; GR0
  already took the honest fix (level 1). Only per-row filter choice and
  CRC are parallel — not worth a kernel.
- **`list.zig` map/filter/reduce over boxed values**: heterogeneous
  `StzValue`s are not GPU data.
- **Hypothesis tests**: inputs too small to clear the submit floor.
- **`str_edit_cluster`** (all-pairs edit distance): a real O(m²·L²)
  shape, but an integer DP with data-dependent branching — a poor
  kernel. Named as a later possibility, not a candidate.

### GS.4 — the picture in one paragraph

Three seams are already paid for and idle: the sound plane's offline
convolution (measured 19–23x, signed, unwired), the graph plane's force
layout (kernel written and guarded, face on the CPU), and the resident
k-NN dataset (handle built, kernel shipped, route missing). They cost a
route each, not a plane. Behind them the ML tier's per-epoch O(n²)
kernels are the one genuinely new chain, and they earn a GK0-checked
spike before anything else. Everything numeric that promises exactness
stays on the CPU by the doctrine that made it trustworthy, and its speed
path remains the multicore tier. The silent seam's discipline does not
change with the op: threshold before device, counted refusal, CPU truth,
counters as witness, calibration with a control, and the device woken
before anyone believes a number.

### GS.5 — the items, as the plan tooling reads them

Each seam above is an item with an owner and a status. A table row is
not a definition to the plan checker; these lines are.

- **GS1** — offline FFT convolution in the sound engine over the signed SN0 verdict; twiddles from a table on the iGPU. Sound desk; the GPU plane provides the FFT op. Not started.
- **GS2** — spectrogram rows as one batched FFT pass with a written band. Sound desk. Not started.
- **GS3** — the force-layout face routed to the guarded WGSL kernel above a measured node count. Graph desk. Not started.
- **GS4** — the resident k-NN dataset routed through pairdist and top-k, gated by the shared calibration store, tie rule reproduced. GPU plane. Not started.
- **GS5** — correlation and covariance matrices engine-side in one crossing, then f32 transposed-product above a measured size. Numeric desk. Not started.
- **GS6** — the ML tier's per-epoch quadratic kernels as a resident chain, each kernel checked by GK0 before any seam. GPU plane. Not started.
- **GS7** — k-means assignment on the pairdist kernel with an index-order tie rule and a segmented centroid reduction. GPU plane. Not started.
- **GS8** — sinc resampling in batch mode, multicore first, GPU only if the batch tier still asks. Sound desk. Not started.

---

## GS4 STATUS — shipped 2026-09-09: the semantic index routes to the GPU under its own line

Guard: `base/test/neural/neural_semantic_gpu_seam_narrated.ring` — **33
asserts green**, its mechanism scenes running WITHOUT a model. Gate on
the eight guards the change reaches (semantic search 14, semantic
pipeline 9, embed seam 16, calibration shaped 40, calibration 10, seams
17, declarative 20, verify 26): **152 green**. Owned and NOT run: the
d6 cluster guard over the same face, because `stz_reactor.dll` does not
build from a clean checkout (the nghttp2 defect already filed).

**What shipped.** `stzSemanticIndex` routes its resident corpus through
the GPU pairdist + top-k kernels the vector index seam already runs: the
threshold consulted before any device exists (shaped class, then flat
line), per-adapter truth after Init, the canonical gate, the upload; a
refusal anywhere means the CPU resident dataset answers, and it stays
built as the truth. Two doors the face lacked and real callers need:
`AddEmbedded` (index a precomputed embedding) and `SearchByVectorXT`
(search with one); `SearchXT` embeds and delegates, so ONE path decides
the route. `stzGpu.CalibrateKnnResident()` measures the seam's line the
house way: both routes through the real face on synthetic unit vectors,
the query embedding excluded, warm-min, the device woken before every
GPU timing, the first rung re-measured last as the control, shaped
classes and the flat line persisted unless the control moved.

**THE FINDING: "already paid for" was true of the kernels and false of
the line.** The survey scored this seam on the vector index's measured
crossover (~256k on the 3050). Built, it lost at 800 × 384 by 3.4x. The
CPU alternative here is not the vector index's scan but the multicore
tier's SIMD top-k (`cluster.topK`, M4), several times faster — and a
threshold is a COMPARISON against a specific CPU path, so the key must
name the seam, not the GPU op. The seam's key is `knn_resident`, with no
seed: an uncalibrated key routes CPU by the engine's own rule.

**Measured on the RTX 3050 at 384 dims, device awake, through the
calibration (control: cpu ×1.59, gpu ×0.97 — not confounded)** -- the two
right-hand columns are GK3's, 2026-10-24: the seam's time is a whole
seam (upload of the query, the distance kernel, the top-k, the
readback), so against the 7.45 TFLOP/s and 77 GB/s this card measures
it reaches a tenth of a percent of the ALU and 5-13% of the bandwidth;
a single-query pairwise distance is a bandwidth-and-submit kernel and
the plan should never have let a "2x the CPU" stand for it alone:

| corpus | n·d | CPU top-k | GPU seam | cpu/gpu | GPU seam, of peak | GPU seam, of bandwidth |
|---|---|---|---|---|---|---|
| 1,000 | 384k | 0.124 ms | 0.331 ms | 0.37x  3.5 GFLOP/s, 0.05% | 4.6 GB/s, 6% |
| 4,000 | 1.5M | 0.643 ms | 0.634 ms | 1.01x  7.3 GFLOP/s, 0.10% | 9.7 GB/s, 13% |
| **16,000** | **6.1M** | **5.325 ms** | **2.573 ms** | **2.07x**  7.2 GFLOP/s, 0.10% | 9.6 GB/s, 12% |
| 32,000 | 12.3M | 6.523 ms | 6.347 ms | 1.03x  5.8 GFLOP/s, 0.08% | 7.7 GB/s, 10% |

One class wins. The store is shaped for exactly this: class (16k, 384)
carries its 2x, the flat line sits beyond the ladder, and a corpus of
any other measured size stays on the CPU. The window is narrow for a
measured reason: the pairdist kernel is a 16×16 tile written for m × n,
and a single query (m = 1) drives one of its sixteen rows — at 16,000 ×
384 the kernel reads 24 MB in ~2.5 ms where the bus allows ~0.3. **A
single-query pairdist variant is GK2's first target**, and it would
widen this seam's window and the vector index's alike.

**Paid for on the way.** `StzNeuralEmbeddingOf` stood after the class,
so Ring made it a METHOD, reachable only from inside the index though
its comment called it a free function — the guard found it; it stands
above the class now. The synthetic tiny BERT maps every text to one
vector, so a scene on it proves the tie rule and not the seam — hence
the bring-your-own-embedding doors carry the mechanism scenes. And the
score is now pinned as a cosine on BOTH routes against an independent
dot product, which no earlier guard did.

Next: **GK2**, beginning with the m = 1 pairdist variant.

---

## GK2 STATUS — shipped 2026-09-09: op variants by enumeration, and the kill line did not fire

Guard: `base/test/gpu/gpu_foundry_narrated.haro` — **27 asserts green**.
Gate on the eleven guards the change reaches (every pairdist dispatcher
and the calibration/verify family): **286 green**. Zig unit tests on the
variant table's classing and degradation, and on the foundry's margin.

**What shipped.** The op library carries three VARIANTS of pairdist
beside its generic 16×16 tile — `row` (one thread per corpus row, a
straight loop over d), `row4` (the same over vec4), `row4s` (row4 with
the query rows staged in workgroup memory) — and a test-only `broken`
one that only the foundry's mask can reach. A variant TABLE keyed by
`(op, m-class, n-class, d-class)` is consulted at dispatch, degrading
to the nearest eligible variant when the actual shape does not fit the
class's pick (d % 4, the shared-memory bound), and never holding the
test variant. `stz_gpu_foundry_pairdist` is Proteus's loop with a
for-loop as the proposer: each variant verified by GK0's checker
against the generic on the same device buffers at the visible shape
AND a hidden one (different size, different data), timed on the GPU
clock with the device woken, the winner recorded for the class only
if it clears 1.3x. The table persists as `variant` rows beside the
calibration. `stzGpu.FoundryPairdist(m, n, d)` and
`FoundryPairdistGrid` are the faces; `gpu.variant.count` is the
counter a guard watches. Scope: m ≤ 16, the single-query family the
seams dispatch — matmul and the elementwise workgroup widths are
**GK2b**, named and not built.

**The negative sibling that makes the table trustworthy:** the broken
variant, right in shape and wrong in answer, is REFUSED by the checker
and cannot win, whatever it timed. And the dispatch witness: with a
class pointing at a variant the counter moves and the distances equal
the generic's exactly on quarter-grid data; cleared, the counter stays
still.

**THE KILL LINE, applied on both adapters — it did not fire.** Single
query, GPU clock, ratio generic/winner:

| shape | RTX 3050 | Intel iGPU |
|---|---|---|
| 1 × 1024 × 128 | 2.67x row4s | 4.42x row4s |
| 1 × 1024 × 384 | 2.68x row4 | 4.93x row4s |
| 1 × 4096 × 128 | 5.54x row4 | 7.99x row4 |
| 1 × 4096 × 384 | 3.36x row4s | 7.70x row4 |
| 1 × 16000 × 384 | 1.88x row4 | 7.17x row4 |
| 1 × 32000 × 384 | 1.14x — generic kept | (not measured) |

**The payoff, where GS4 pointed.** With the table populated at 384
dims, the semantic index's own ladder (its CPU alternative unchanged):

| corpus | before GK2 | after GK2 |
|---|---|---|
| 1,000 | 0.37x | 0.65x |
| 4,000 | 1.01x | **1.90x** |
| 16,000 | 2.07x | **2.46x** |
| 32,000 | 1.03x | 0.94x (generic) |

The seam's window went from one class to two, and every number above
came from the same checker, the same clocks, and the same woken device
as GK0 and GK1.

**Two things the enumeration taught.** The winner is not one variant:
`row4s` takes small corpora where the staged query pays, `row4` takes
the large ones where the workgroup load is overhead — which is exactly
why the table is per class and not per op. And at 32,000 rows the
generic tile draws level again on the 3050, so the variant's advantage
is a property of the shape, not of the kernel — the reason the table
falls back to the generic rather than assuming the variant.

Next: **GK2b** (matmul tiles, elementwise workgroup widths) when a
workload asks; **GK3** stays a door.

---

## GS1 STATUS — engine half shipped 2026-09-09: FFT convolution is an op of the GPU plane; the sound desk owes one route

Guard: `base/test/gpu/gpu_convolve_narrated.haro` — **19 asserts green**,
on BOTH adapters. Gate on the guards that share the dispatch path
(batch, lifecycle, ops, verify, foundry, seams): **182 green**. Zig unit
test on the transform sizes.

**What shipped.** `engine/src/gpu_fft.zig`: `stz_gpu_op_convolve_real
(a, na, b, nb, out)` over G1 buffer ids — the linear convolution of two
real f32 signals as ONE batched pass: pack both operands to complex,
Stockham radix-2 forward chains (no bit-reversal traffic, ping-pong
buffers, one dispatch per stage), a pointwise product, the inverse
chain phase-shifted so the result lands in the same buffer for either
stage parity (the spike's lesson, kept), the scaled real part. Exactly
4 + 3·log2(N) dispatches and one submit; the caller's readback or Sync
establishes completion. Twiddles come from an UPLOADED TABLE computed
in f64 and cached per transform size (replaced on a size change, never
accumulated, forgotten with the device) — not from `cos`/`sin` per
butterfly. `stzGpu.ConvolveReal(aA, aB)` is the one-shot doorway;
`StzEngineGpuConvolveSize` tells a caller the transform size; a
test-facing `BufferFillLcg` stages millions of samples without a Ring
list.

**Measured, this run (SN0's numbers beside):**

| | this op | SN0's spike |
|---|---|---|
| max rel. error vs fft.zig f64, RTX 3050 | **2.2e-6** | 1.47e-6 (cos/sin per butterfly) |
| max rel. error vs fft.zig f64, Intel iGPU | **2.2e-6** | 2.75e-5 (cos/sin per butterfly) |
| 1 s vs 1 s IR, N = 131072, resident chain + sync | **1.6 ms** | 1.74 ms with transfer |
| 60 s vs 1 s IR, N = 4,194,304, chain + sync | **54 ms** | 62 ms with transfer; fft.zig 1,390–1,464 ms |

**The iGPU prerequisite SN0 named is discharged by construction**: with
the table, the iGPU's error equals the 3050's, 12x under its own
per-butterfly reading and inside a 16-bit noise floor by a wide margin.

**The honest number about the doorway.** Through Ring lists on both
sides, the GPU beats fft.zig by 1.1x at 1 s — because list marshalling
dominates BOTH routes (37 ms and 33 ms around a 1.6 ms chain). The
seam's value exists only for signals that are ALREADY on the device,
which is precisely the sound desk's situation: its buffers live in
`stz_sound.dll`, and the route it owes is a transfer from its resident
sample buffer to a G1 buffer WITHOUT a Ring list in between — an
engine-to-engine pointer transfer (`stz_gpu_buffer_write` already
takes a pointer; a bridge that accepts a Ring C-pointer + length from
the sound DLL's buffer is the one piece missing, and it is not built
here because nothing yet hands one over to test it against).
Recorded as **GS1b — the pointer transfer and the sound face's route**,
the sound desk's.

**Paid for on the way:** a guard that measures "one buffer more" after
an earlier scene had already built the thing it measures is asserting
a coincidence; the cache's law is "never grows", and that is what the
guard says now.

Next for this plane: nothing owed on GS1. GS3 is the graph desk's;
GS5–GS8 wait for their workloads.

---

## GS6 SPIKE RESULTS — measured 2026-09-10. VERDICT: GO, on both adapters, by a wide margin

Spike: `engine/src/gs6_spike.zig` (in `src/` because it drives the REAL
`gpu.zig` and `tsne.zig`, and Zig refuses `../` imports from `tools/`;
build line in its header). Measurement only; no product code.

**Kill criteria, written before the numbers:** GO only if at n = 4000
the GPU epoch beats `tsne.zig`'s f64 `klGradient` by ≥ 3x AND the
gradient agrees within 1e-4 of the f64 one relative to its peak.

**The chain measured** — the resident shape the survey asked for: P
uploaded ONCE as f32, y uploaded per epoch (n × 2 floats), three
dispatches in one batched pass (a per-row q-sum with a shared-memory
reduction, a one-workgroup total, a per-row gradient pass that reads
each P entry once and recomputes q from y), dy and the KL partials read
back per epoch. Device woken first. Clustered data (8 blobs in 16
dims), perplexity 30, exaggeration 12.

| n | CPU epoch (f64) | GPU epoch, RTX 3050 | ratio | GPU epoch, Intel iGPU | ratio | gradient err / peak | KL rel. |
|---|---|---|---|---|---|---|---|
| 1,000 | 5.15 ms | 0.415 ms | **12.4x** | — | — | 1.2e-7 | 2.4e-8 |
| 2,000 | 18.0 ms | 0.480 ms | **37.6x** | 2.76 ms | **6.6x** | 8.6e-8 | 3.8e-8 |
| 4,000 | 82.2 ms | 1.15 ms | **71.4x** | 4.29 ms | **19.7x** | 1.1e-7 | 2.7e-8 |

A 1,000-epoch fit at 4,000 points: **82 s on the CPU, 1.15 s on the
3050, 4.3 s on the iGPU.** The gradient agrees with f64 to 1e-7 of its
peak — three orders inside the criterion — because the f32 work is a
per-row sum of n terms of similar magnitude, not a long accumulation.

**Why the ratio GROWS with n**: the CPU pass is memory-bound over two
n × n f64 matrices (P and the q numerators, 256 MB at n = 4000); the
GPU chain never materialises q — it recomputes 1/(1+|yᵢ−yⱼ|²) from the
n × 2 positions in both passes, so its only n² traffic is one read of P
as f32. The memory wall that limits the CPU is the thing the chain
removes.

**The memory wall, measured beside:** P as f32 on the device is 4n²
bytes — 61 MB at n = 4000, 244 MB at 8,000, ~1 GB at 16,000, which is
the VRAM budget. The seam's honest range on this machine is n ≤ ~12,000
dense; beyond it the sparse-P path (UMAP's k-NN graph, GS6's other
half) is the shape, not a bigger buffer.

**What the seam will then be limited by:** the P build itself
(`jointP`, a per-row perplexity search of up to 50 entropy evaluations
over n) — 1.4 s at n = 4000 on the CPU, larger than the whole
1,000-epoch GPU fit. It is the same n² shape with a per-row binary
search and belongs in the same chain; the seam must move it too or the
fit stays CPU-bound at the start.

**So GS6 is a seam to build**, not a survey row: `stz_gpu_op_tsne_epoch`
over resident buffers (P once, y per epoch), the CPU `run` loop keeping
momentum, gains and the exaggeration schedule, `stzTSNE.Fit()` routing
silently by a calibrated n with the CPU path as the truth — and the P
build as its second kernel. Correctness class 2, with the band written
from this measurement (1e-6 on the gradient's peak, a hundred times the
observed error).

Next: **GS6a** — the epoch op and the seam; **GS6b** — the P build on
the device; then UMAP's sparse form.

---

## GS6a STATUS — shipped 2026-09-10: the t-SNE epoch on the GPU, a silent seam inside `tsne.run`

Guard: `base/test/number/numeric_tsne_gpu_narrated.ring` — **16 asserts
green**. Gate: `numeric_embedding_narrated` (the face's own guard, t-SNE
and UMAP) **240 green** and `numeric_summation` 16 — the stats DLL
loads and answers as before. Zig unit test on the gate's refusals.

**What shipped.** `engine/src/tsne_gpu.zig`, compiled into
`stz_stats.dll`, which now owns its own wgpu device (the per-DLL handle
law; the neural tier's precedent; `build.zig` gives it `needs_wgpu`
and the Ring loader hands over the runtime's path, as `stz_neural.ring`
does). `tsne.run` asks it once per fit (`prepare`: eligibility, the
device, P resident as f32, the buffers, one wake) and once per epoch
(`epoch`: the positions up, three dispatches in one batched pass, the
gradient and KL back); the optimiser — momentum, adaptive gains, the
exaggeration schedule, recentering, the density term — is untouched
and runs on the gradient the device returns. Any refusal at any epoch
drops to the CPU block for the rest of the fit and is COUNTED. The
gate is `n ≥ 500` (measured GO at 1,000; set by
`StzEngineTsneGpuSetMinN`); `dims ≠ 2` stays CPU without a refusal
(the kernels cover the picture, not the general case). `stzTSNE.Fit()`
did not change by a character.

**Measured, this run, 1,000 points × 150 epochs, four blobs in 8 dims:**

| | CPU fit | GPU fit |
|---|---|---|
| epochs served by the device | 0 | **150 of 150** |
| first-epoch KL (same P, same y₀) | 71.878826 | 71.878824 |
| final KL | 50.012 | 50.058 |
| 5-NN blob purity of the embedding | 1.00 | 1.00 |
| wall, P build included | 1,339 ms | **257 ms (5.2x)** |

The first epoch's KL agrees to 3e-8 relative — the same P, the same
initial positions, before f32 and f64 trajectories diverge — and after
150 epochs the two embeddings keep every blob together; a stochastic
method is compared on what it promises, not on bits.

**Where the fit's time now sits.** At 1,000 points the P build
(`jointP`, 100 ms) is ~40% of the GPU fit; at 4,000 it is 1.4 s
against a 1.15 s thousand-epoch chain. **GS6b — the P build on the
device** — is the next kernel, and it is the same shape (a per-row
perplexity search over n distances). The spike's chain is the epoch;
the fit will be bound by its start until GS6b lands.

**Paid for on the way:** an epoch counter that equals the iteration
count is the only witness that the seam served the WHOLE fit — a guard
on "it was faster" would have passed a route that served the first ten
epochs and fell back. And a `defer` on an optional session that the
loop may set to null releases exactly what is still held.

Next: **GS6b**, the P build on the device; then UMAP's sparse form.

---

## GS6b STATUS — shipped 2026-09-10: the P build on the device; the fit is now GPU from its first byte to its last epoch

Guard: `base/test/number/numeric_tsne_gpu_narrated.ring` — **22 asserts
green** (was 16). Gate: `numeric_embedding_narrated` **240 green**.

**What shipped.** Two kernels in `engine/src/tsne_gpu.zig` and one
function, `buildP`. The first kernel is one workgroup per row: the
row's squared distances (the point staged in workgroup memory, `d ≤
1024`), then the CPU's bandwidth search reproduced exactly — up to 50
tries, lo/hi bisection with doubling while unbounded, the same 1e-5
tolerance on the entropy, the row written at the LAST evaluated beta,
an underflowed row made uniform — with the search's control flow made
workgroup-uniform through `workgroupUniformLoad` so every lane takes
the same branch. The second symmetrises: each unordered pair belongs
to the row with the smaller index, so no element is written twice.
The matrix is left RESIDENT and `prepare()` adopts it instead of
re-uploading; it is also downloaded once as f64 because the CPU parts
of the fit and the fallback read it. `tsne.run` asks `buildP` first
and falls to `conditionalP` + symmetrisation exactly as before when
it refuses (counted). Eligibility is the epoch seam's: `n ≥ 500`,
`dims = 2`. `stzTSNE.Fit()` unchanged.

**Measured, this run, 1,000 points × 150 epochs, four blobs in 8 dims:**

| | GS6a (epochs only) | GS6b (P build too) |
|---|---|---|
| P built on the device | no | **yes, counted once** |
| epochs served | 150 of 150 | 150 of 150 |
| first-epoch KL vs CPU | 3e-8 | 1e-8 |
| 5-NN blob purity | 1.00 | 1.00 |
| whole fit vs CPU | 5.2x | **7.9x** (1,519 → 193 ms) |

The device's P against the CPU's, entry by entry at 300 points:
max |Δ| below 1e-6 on entries up to 2.1e-4, both sum to 1, zero
diagonal, symmetric. The build alone through Ring lists both ways at
1,000 points is 2.1x — the lists carry a million doubles each way; the
in-engine seam pays none of that, which is where the fit's 5.2x → 7.9x
comes from.

**Paid for on the way.** `target` is a reserved word in WGSL. The
driver reports it only through the uncaptured-error callback, whose
message the pipeline's own "shader module is invalid" then
overwrites — the stored last error names the symptom and never the
cause. The engine keeps the last error only; a probe that prints every
uncaptured error as it arrives is the way to read a shader's
rejection, and it took three rebuilds to learn that. Worth a
`stz_gpu_first_error` slot on a later pass.

Next, on the author's word: **UMAP's sparse form** (GS6's dense range
ends near 12k points); GK2b/GK3 remain named, not built.

---

## GS6c STATUS — shipped 2026-09-10: UMAP's sparse form, on the CPU and on the device

Guard: `base/test/number/numeric_umap_gpu_narrated.ring` — **23 asserts
green**. Gates: `numeric_embedding_narrated` **240 green**,
`numeric_tsne_gpu_narrated` 22, `numeric_summation` 16. Zig: `umap.zig`
78 tests (one new: the sparse union against the dense one, bit for bit),
`umap_gpu.zig` 7.

**Where a UMAP fit's time sat, and why "sparse form" was two things.**
Measured on the CPU before this work (d = 8, 200 epochs):

| n | graph build | 200 epochs |
|---|---|---|
| 4,000 | 175 ms | 837 ms |
| 8,192 | 1,642 ms | 400 ms* |
| 16,384 | 5,278 ms | 790 ms* |

*50 epochs, scaled. Above 8,192 the build WAS the fit, and half of it was
a **dense n×n f64 matrix the fuzzy union walked** — 2 GB at 16k points,
almost all of it zero — the memory wall GS6 named for t-SNE, standing in
UMAP too. So three things shipped:

1. **The fuzzy union is sparse** (`umap.zig`, `fuzzyUnionSparse`): the
   n×k table merged with its transpose as an in-edge list, every pair
   once, **bit-identical edges in the identical order** — the dense form
   is kept as `fuzzyUnionDense` for the test that holds them equal, and
   the whole CPU fit is unchanged to the bit. Build at 16k: 5.3 s → 2.1 s.
2. **The exact k-NN on the device** (`umap_gpu.knn`): one thread per row,
   the point staged in registers, a sorted k-array in registers with the
   CPU's tie rule. No n×n matrix is materialised, ever. Above the
   forest's 8,192 threshold this replaces an APPROXIMATE answer with an
   exact one, faster. At 1,000 points every one of 1,000 rows is
   identical to the CPU's exact scan, order included.
3. **The epoch chain on the device** (`umap_gpu.prepare/epochs`), in
   gather form: one thread per point sums its sampled edges' attraction
   and its negative samples' repulsion; the sampling schedule is
   stateless (edge e is sampled at epoch t when ⌊(t+1)/ε⌋ > ⌊t/ε⌋, which
   is what the CPU's running counter computes), the negatives come from a
   hash of (seed, epoch, edge, sample), so an epoch is one dispatch and a
   fit's 200 epochs are a few submits. **Deterministic under its seed**,
   like the CPU. The density term stays on the CPU and interleaves: on
   the epochs it is on, the positions come down, it applies, they go up.
   Any refusal restarts the fit on the CPU from its seed and is counted.
   Gates: epochs from 1,000 points, k-NN from 1,024; `dims ≤ 4`.

**Measured, this run, four blobs in 8 dims, 200 epochs:**

| n | CPU fit | device fit | | 5-NN purity CPU / device |
|---|---|---|---|---|
| 1,000 | 223 ms | 80 ms | 2.8x | 0.992 / 0.998 |
| 4,000 | 897 ms | 91 ms | **9.8x** | 0.993 / 0.985 |
| 8,192 | 2,465 ms | 172 ms | **14.3x** | |
| 16,384 | 5,320 ms | 323 ms | **16.5x** | |

At 16k the device fit is a third of a second where the CPU took ten
before the union went sparse — and its neighbour table is exact.

**The finding that cost an hour, and the experiment that settled it.**
The first device route scored 0.944 purity at 4k against the CPU's
0.993. Not f32, not the sampler: **a synchronous update**. On the CPU
each sampled edge moves its endpoints and the next edge sees the move;
in gather form every pull a point receives is computed from positions
that have not moved yet, so a well-connected point overshoots its
cluster and the layout rings. `src/gs6c_probe.zig` runs the CPU's own
loop three ways on the same graph and seed:

| n | sequential (shipped CPU) | synchronous | synchronous, attraction halved |
|---|---|---|---|
| 1,000 | 0.997 | 0.979 | 1.000 |
| 4,000 | 0.982 | 0.951 | 0.972 |

The synchronous column reproduces the device's gap exactly, which is
what names the cause. The kernel ships the third column: the attraction
halved per endpoint, so a pair closes by the transform path's one-sided
step. Device purity went 0.944 → 0.985 at 4k. The tool stays in `src/`
as the evidence (the GS6 spike's precedent).

**Also paid for.** A `func` placed mid-file in a Ring guard swallows
every line after it into its body, silently: the guard printed nothing
at all. And a centroid-separation ratio was the wrong witness for
blobs that are curves — UMAP unrolls them, so the centroids sit inside
each other's spread while every point's neighbours are still its own;
5-NN purity is the witness, as the t-SNE guard already knew.

**GS6 is closed**: t-SNE dense (epochs, P build) and UMAP sparse
(graph, k-NN, epochs), each a silent seam behind a measured gate, each
counted, each with the CPU as truth. Named, not built: a first-error
slot in gpu.zig; GK2b/GK3; GS7 (k-means on pairdist) is the GPU
plane's next item on the author's word.

---

## GS7 STATUS — shipped 2026-09-10: k-means assignment on the device, the CPU's bits kept

Guard: `base/test/learning/learning_kmeans_gpu_narrated.ring` — **21
asserts green**. Gates: `mlfloor_narrated` (the face's own) **36 green**;
Zig `cluster.zig` 27 tests, `kmeans_gpu.zig` 7.

**What the plan line asked, and what was found on the way.** "k-means
assignment on the pairdist kernel with an index-order tie rule and a
segmented centroid reduction." The first cut did exactly that — a fused
argmin per point, one workgroup per cluster for the means, eight
iterations per submit — and it was fast and **wrong on the law**: at
100k × 64 into 16 with the deterministic seed (the first 16 distinct
points, all in one blob) it sent whole blobs to a different seed than
the CPU did. Measured, the runner-up seed sat **1e-6 to 1e-4 relative**
from the winner — inside f32's rounding over 64 accumulated terms — and
the CPU itself did not move under a 1e-9 perturbation of the data. Not
a bug: a near-tie f64 resolves and f32 cannot. And k-means here is
**deterministic by law**: two runs on the same data agree. A device
that answered differently the moment a corpus crossed the gate, or a
machine had a GPU, would break that law on the answer itself.

**What shipped** (`engine/src/kmeans_gpu.zig`, on the stats DLL's
device):

- **The device assigns and certifies.** One thread per point, the
  points transposed on upload so a warp reads consecutive words, four
  centroids per pass through the row, the argmin fused (no n×k matrix
  is written). The kernel keeps the runner-up and **flags** every
  point whose two best centroids are within f32's error bound
  (`d · 2.4e-7 · (best + second)`), an exact tie included, into a
  compact list by an atomic counter.
- **The CPU decides and updates in f64.** Every flagged point is
  re-decided by `cluster.nearestCentroid` — the CPU's own strict `<`
  in index order — and the update runs through
  `cluster.updateCentroids`, the CPU loop's own code, refactored out so
  there is ONE definition. The device only ever sees f32 copies of f64
  centroids. Labels, iteration count and centroids are therefore the
  CPU's **bits**, which the guard asserts (max |Δ| = 0 on the
  centroids).
- The iteration is one submit and one readback; the CPU is in the
  loop, so iterations cannot batch, and the gate is on the WORK of one
  iteration: `n·k·d ≥ 64 M` (`StzEngineKMeansGpuSetMinWork`). Counters:
  iterations, fallbacks, runs, and **points resolved by the CPU** — a
  guard can read how much f32 could not certify. `stzKMeans.Run()`
  unchanged.

**Measured, this run, blobs in contiguous blocks (every seed in blob 0,
near-ties everywhere in the first iteration), per iteration by the
difference of a one-iteration call and the full call:**

| n × d into k | terms/iter | CPU ms/it | device ms/it | per iteration | whole call |
|---|---|---|---|---|---|
| 50,000 × 16 into 8 | 6.4 M | 2.5 | 1.3 | 2.0x | 1.1x |
| 200,000 × 16 into 8 | 25.6 M | 9.3 | 5.0 | 1.9x | 1.3x |
| 100,000 × 32 into 32 | 102 M | 18.5 | 4.5 | 4.1x | 1.8x |
| 50,000 × 128 into 32 | 205 M | 24.6 | 5.8 | 4.3x | 1.7x |
| 20,000 × 256 into 64 | 328 M | 48.9 | 8.0 | **6.1x** | **3.1x** |

Labels differed from the CPU's in **0** cases at every size. The whole
call carries a fixed cost the CPU does not — the transposed f32 upload,
and on this seed the first iteration's f64 resolution of most points
(20,550 of 20,000 × 14 iterations were resolved, nearly all in the
first) — which is why the gate sits at 64 M terms and the seam pays
from ~100 M: large k·d, the codebook shape. Through `stzKMeans.Run()`
the 5-million-append Ring flattening dilutes it to 1.3x; that
flattening is the face's tax, the GS survey's "batch" class, not this
seam's.

**Where the win is bounded.** The device removes the assignment, k·d
per point; the CPU keeps the update, d per point, in f64 for the bits.
So the per-iteration ceiling is about k, and small k stays near the
CPU whatever the device does. A route that moved the update too would
be faster and would not be this library's k-means.

**Paid for.** The first kernel's row reads were strided by d across
neighbouring threads (uncoalesced): at d = 128 the device was slower
than the CPU. Transposing on upload fixed it. And a Ring guard that
prints nothing at all has a `func` above its main code — the third
time this session; it is in the memory now.

GS7 closes the GPU plane's GS list that belongs to this desk (GS1 engine
half, GS4, GS6a/b/c, GS7); GS1b, GS2, GS3, GS5, GS8 belong to the sound,
graph and numeric desks. Named, not built: a first-error slot in
gpu.zig; GK2b; GK3.

---

## THE FLATTENING TAX — shipped 2026-09-10: the seams had become faster than their doorways

Gates: `numeric_embedding_narrated` **240 green**, `mlfloor_narrated` 36,
`numeric_knn_selection_narrated` 24, `learning_multilingual_stress` 37,
`learning_kmeans_gpu_narrated` 22, `numeric_umap_gpu_narrated` 23,
`numeric_tsne_gpu_narrated` 22; Zig `cluster.zig` 27.

**What was found.** After GS7 the k-means engine call at 20,000 × 256
into 64 took 195 ms and `stzKMeans.Run()` took 1,535 ms. The face spent
the difference appending 5,120,000 numbers one at a time into a flat
Ring list before the engine saw them, then crossing the bridge 20,000
more times to compute the inertia, one `StzEngineSimEuclidean` per
point. The GS survey had named this class ("batch": marshalling is the
cost) and GS7's own comment named it again; the fit had simply moved
enough that the doorway was now the fit.

**What shipped.**

- **The bridge walks rows.** `listToF64` in `ring_bridge_stats.zig`
  accepts a list of equal-length rows and flattens it engine-side, one
  pointer per row, a ragged row refused; flat lists behave exactly as
  before. Every stats entry that takes a matrix gets this for free.
- **The faces stop flattening.** `stzKMeans.Run()` passes its vectors
  as they are; `StzEmbeddingPrepare` (t-SNE and UMAP) returns the rows,
  and the two inverse-decoder paths pass the prepared rows instead of
  re-flattening them.
- **The copies go too.** Ring copies a list on every assignment —
  measured: one copy of 16,384 × 8 rows is 20–200 ms, of 20,000 × 256
  rows 700 ms — and there were three between `Fit()` and the engine
  call (the wrap, the unwrap, the member). `ref()` makes each free; a
  reference made inside a function survives its return, its wrap, and
  a member, verified before use.
- **The inertia comes back with the run** (`cluster.kmeansInertia`,
  the same distance squared and summed; slot 3 of the engine's answer),
  and `Clusters()` is one pass over the assignments instead of one per
  cluster (k scans of n were 1.28 M steps, 256 ms, at 20,000 into 64).

**Measured, the face against its own engine call:**

| | before | after | engine call |
|---|---|---|---|
| `stzKMeans.Run()` 20,000 × 256 into 64 | 1,535 ms | **339 ms** (4.5x) | 245 ms |
| `stzUMAP.Fit()` 16,384 × 8 | 363 ms | 319–363 ms | 229 ms |
| `stzTSNE.Fit()` 4,000 × 8 | 323 ms | 302–311 ms | 284 ms |

The UMAP and t-SNE faces were never far from their engine calls at
these shapes; their remaining gap is Ring's copy of the answer into
`Embedding()` and moves run to run. The k-means face's remaining
94 ms is the bridge's own row walk (69 ms for 5 M numbers) and the
answer's unpacking.

**What is left of the class, for whoever owns those faces.** The same
`_aFlat_ +` loop stands in `stzPCA` (3), `stzKnn` (2),
`stzVectorIndex` (2), `stzSemanticIndex` (1), `stzNeuralNetwork` (1),
and the stats plots; the bridge reader that cures it is the stats
DLL's, and each of those needs the same one-line change at its call
plus a look at what reads the flat copy afterwards.

---

## THE FIRST-ERROR SLOT — shipped 2026-09-10: a refused kernel names its cause, not its symptom

Guard: `base/test/gpu/gpu_errors_narrated.haro` — **14 asserts green**.
Gates: `gpu_verify_narrated` 26, `gpu_lifecycle_narrated` 62,
`learning_kmeans_gpu_narrated` 22, `mlfloor_narrated` 36; Zig `gpu.zig` 3.

**What was wrong.** A shader that fails validation raises two errors
in a row: the parser's — "name `target` is a reserved keyword",
with the line — and then the pipeline's — "ShaderModule with
'stz_kernel' label is invalid". `gpu.zig` kept one slot, so the second
overwrote the first: every refusal read as "invalid" and the cause was
gone. GS6b paid three rebuilds and a patched error callback to see one
parser line.

**What shipped.** Two slots in `gpu.zig`, sized for a naga message
(2 KB): `setLastError` fills the last as before and the FIRST only
while it is empty; `clearErrors()` empties both, and a kernel compile
clears both before it starts, so after a refusal the first slot is the
parser's line and after a good compile both are empty — a stale cause
never survives. Readers: `StzEngineGpuFirstError()` /
`StzEngineGpuErrorClear()` beside the existing `LastError`, and
`stzGpu.FirstError() / LastError() / ClearErrors()` on the face,
whose compile refusals now quote the first slot. The stats DLL has its
own device and therefore its own slots (its own `gpu.zig`):
`StzEngineStatsGpuFirstError()` / `LastError()` read those, which the
t-SNE, UMAP and k-means kernels write — `StzEngineGpuFirstError`
reads `stz_gpu.dll`'s and would say nothing about a stats kernel. The
guard holds the two devices apart.

**Paid for on the way, in the guard itself:** `oK` is Ring's `ok`
(case folded) — a syntax error on the line that declared it; and
`StzFind(needle, hay) > 0` raised on type in this guard, so it
searches the driver's ASCII with a byte search.

Named, not built, on the GPU plane: GK2b, GK3.

---

## GS6d STATUS — shipped 2026-09-10: the UMAP graph outlives the fit

Guard: `base/test/number/numeric_umap_resident_narrated.ring` — **18
asserts green**. Gates: `numeric_embedding_narrated` **240 green**,
`numeric_umap_gpu_narrated` 23, `learning_multilingual_stress` 37; Zig
`umap.zig` 78.

**The lesson taken from cuML** (Nolet et al., *Bringing UMAP Closer to
the Speed of Light with GPU Acceleration*, 2021): of 9.5 minutes at 3M
points, everything that was not the k-NN graph took 9.3 seconds, so
they let a caller keep the graph and tune the layout in seconds. Their
kernels were modest; their speed came from refusing to move or rebuild
what they already had. The flattening tax was the first half of that
sentence on this plane; this is the second.

**What shipped.**
- `umap.zig`: `runSupervised` is now `buildGraph` + `runOnGraph`, and
  `runOnGraph` takes ANY graph — the one a plain fit builds and throws
  away, or one a `ResidentGraph` keeps (the data copied in, the graph
  built once, `residentCreate / runResident / residentFree`). The
  curve (a, b) is fitted from THIS run's min_dist and spread, never
  read from the graph, so one graph serves every setting of them; the
  plain path computes the same values it always did, unchanged to the
  bit (the fresh-object scene holds a plain fit against a resident one
  bit for bit). `g_graph_builds` counts every build, the witness that a
  refit built none.
- The bridge: `StzEngineUmapGraphBuild(rows, n, d, k, labels, w)` → a
  handle; `StzEngineUmapRunOnGraph(h, dims, minDist, spread, epochs,
  seed, λ, frac)` → the same answer as `StzEngineUmap`;
  `GraphFree / GraphInfo / GraphBuilds`.
- The face: `stzUMAP` keeps the handle from its first `Fit()`; every
  later `Fit()` is the layout. The six setters that reshape the graph
  — neighbours, PCA width (both forms), labels (learn and ignore), the
  target weight — drop it; `ReleaseGraph()` drops it by hand;
  `HasGraph()` and `GraphInfo()` say what is held. The device seams
  (GS6c) ride unchanged inside `runOnGraph`.

**Measured, four blobs in 8 dims, 200 epochs, device route on:**

| 16,384 points | first `Fit()` (graph + layout) | refit with a new min_dist | |
|---|---|---|---|
| wall | 412 ms | **112 ms** | 3.7x |

The refit is the epoch chain plus the answer's crossing. And a refit
with the first settings answers the first embedding bit for bit; the
density term composes (its target is built from the resident graph, no
rebuild); the seed alone never rebuilds.

**Not taken from the paper, and why:** per-edge atomics for the
layout (WGSL has no f32 atomicAdd, and their reproducible mode is our
gather form already); spectral initialisation (a quality item the CPU
lacks too); a fit straight from another DLL's resident dataset (the
per-DLL device law forbids the pointer; the doorway would be GS1b's
pointer transfer, the sound desk's route). Next on the paper's list
for this plane: the k-NN kernel through GK2's foundry under GK0's
checker (it is the ceiling at scale — 98% of their 3M-point run), and
trustworthiness as the guard's witness, computed with that kernel.

---

## GS6e STATUS — shipped 2026-09-10: the UMAP k-NN kernel through the foundry, under the checker

Guard: `base/test/gpu/gpu_umap_knn_foundry_narrated.haro` — **21 asserts
green**. Gates: `numeric_umap_gpu_narrated` 23, `numeric_umap_resident`
18, `numeric_embedding` 240, `gpu_foundry_narrated` 27; Zig
`umap_gpu.zig` 8.

**Why this kernel.** cuML's paper puts the k-NN at 98% of a 3M-point
UMAP run: it is the ceiling at scale, and ours was the naive scan. So
it went through GK2's foundry exactly as pairdist did — a for-loop
proposes, GK0's checker decides — but on the stats DLL's own device,
where the kernel lives.

**What shipped.** Four kernels answer one contract (one thread per
row, the k nearest by squared distance, ties to the lower index, ONE
f32 output buffer `[d2 | index as f32]`): **generic** (every thread
walks every row from global memory, its own point in registers),
**tile** (a workgroup stages candidate rows in workgroup memory with
coalesced loads), **tile4** (tile with four candidates in flight),
**chunk** (32 candidates × 64 dimensions per tile, distances
accumulated across dimension chunks — any d ≤ 1024, the only variant
that can stage a wide row). The insertion is one shared function so
the tie rule cannot drift. A **broken** sibling (tile with one index
off) exists for the checker to refuse and the table to reject. The
single output buffer is what lets the checker judge a whole answer in
one band: an index that differs by one differs by 1.0.

`stz_umap_knn_foundry(n, d, k, reps, mask)` runs the enumeration:
each variant against the generic on the same buffers at the asked
shape and at a hidden one (a different, odd n; different data), both
on the GPU clock, the device awake; the winner — if it clears 1.3x —
lands in the stats DLL's variant table (n-class, d-class, k-class) and
is persisted under the op name `umap_knn` beside pairdist's rows. The
stats DLL, having its own device and table, reads the persisted rows
back once at its first fit (`StzUmapKnnVariantsSync`). Face:
`stzGpu.FoundryUmapKnn(n, d, k)`. Counter: `umap.knn.variant`
dispatches (slot 4).

**The kill line, measured on the RTX 3050, k = 15, ratios on the GPU
clock against the generic — every cell VERIFIED at its visible and
hidden shape** (the two right-hand columns are GK3's, 2026-10-24, for
the kernel the verdict kept, FLOPs as 3 · n² · d for every pair's
squared distance, against the 7.45 TFLOP/s and 77 GB/s this card
measures: the k-NN kernel reaches 0.7-2% of the ALU, so its cost is
the selection and the strided reads, not the arithmetic):

| shape | generic | tile | tile4 | chunk | verdict | kept kernel, of peak | kept kernel, of bandwidth |
|---|---|---|---|---|---|---|---|
| 4,096 × 8 | 3.6 ms | 0.59x | 0.82x | 0.65x | generic stays  112 GFLOP/s, 1.5% | 0.17 GB/s, 0.2% |
| 16,384 × 8 | 29.7 ms | 0.82x | 1.22x | 0.37x | generic stays  217 GFLOP/s, 2.9% | 0.08 GB/s, 0.1% |
| 8,192 × 32 | 30.5 ms | 0.53x | 1.23x | 0.55x | generic stays  211 GFLOP/s, 2.8% | 0.07 GB/s, 0.1% |
| 8,192 × 64 | 85.3 ms | 0.52x | **1.52x** | 0.83x | **tile4**  230 GFLOP/s, 3.1% | 0.05 GB/s, 0.1% |
| 4,096 × 256 | 234 ms | — | — | **2.26x** | **chunk**  124 GFLOP/s, 1.7% | 0.05 GB/s, 0.1% |
| 4,096 × 128 | — | — | — | **1.61x** | **chunk** | — (no generic time recorded) | — |

The line is the row's WIDTH, not the count: below 64 features the
generic's warp-broadcast reads out of L1 already beat a staged tile
and its barriers, and the foundry says so; from 64 up a variant earns
its place, and past the register-staging limit only chunk can answer
at all, at 2.3x by 256 features. That is the paper's regime ("a few
hundred features") and the one the seams that feed UMAP produce
(embeddings, PCA scores).

**Held by the guard:** every eligible variant verified in every grid
cell; the broken sibling refused through the mask and rejected by the
table; a set variant dispatches (counter) and answers the generic's
rows exactly for all three; cleared, the counter stays still; a
persisted `umap_knn` row reaches the stats DLL through the sync, for
its class only; the calibration files restored byte for byte.

**Paid for:** the table refusing a row a variant cannot honour (a tile
row at d = 128 degrades to the generic, never dispatches an ineligible
kernel); and the checker's band is a distance band, so the index half
of the answer is what makes a wrong neighbour visible.

Next on this plane from the paper: trustworthiness as the guard's
witness, computed with this kernel. Named, not built: GK2b (matmul
tiles), GK3.

---

## GK2b STATUS — matmul leg shipped 2026-09-10: the backbone's spine at 3x, by a variant the checker chose

Guard: `base/test/gpu/gpu_foundry_matmul_narrated.haro` — **21 asserts
green**. Gates: `gpu_ops_narrated` 37, `gpu_foundry_narrated` 27,
`neural_backbone_narrated` 14, `neural_gpu_routing_narrated` 17,
`numeric_umap_resident` 18, `numeric_umap_gpu` 23; Zig `gpu_ops.zig` 6.

**Why now, and only this half.** GK2b named two legs: matmul tiles and
the elementwise workgroup widths. The elementwise half has no caller
that dispatches from a face, so a winner there would sit unused; it
stays named. The matmul half has one: the neural backbone's 6-layer
spine runs the op library's 16×16 tile kernel resident at a measured
1.5x over the CPU, and the semantic tier's per-layer route dispatches
the same op. That is a workload asking.

**What shipped.** Four kernels on one contract in `gpu_ops.zig` —
C(m×n) = A(m×k)·B(k×n), every one on a LINEAR workgroup grid so GK0's
checker, which dispatches (wx, 1), can judge them all at any shape:
**tile16** (the G0 spike kernel, the generic), **tile8**, **reg2**
(16×16 threads each computing a 2×2 block: a 32×32 tile), **reg4**
(4×4 per thread: a 64×64 tile, sixteen accumulators). A **broken**
sibling (reg2 with one element wrong) exists for the checker to refuse.
`mmSource(v, bias)` generates each kernel's text with or without a
fused bias, so the backbone compiles the SAME winner the table names
for its shape in its own (bias) form. `stz_gpu_foundry_matmul(m, k, n,
reps, mask)` runs the enumeration; the winner per (m, n, k) class lands
in the variant table under `matmul`, is persisted beside pairdist's
rows, and reaches the neural DLL's own table (its own device, its own
gpu_ops copy) through `StzNeuralVariantsSync()` before the first
embedding. Face: `stzGpu.FoundryMatmul(m, k, n)`.

**The kill line, measured on the RTX 3050 on the backbone's shapes,
GPU clock, every cell VERIFIED at its visible and hidden shape:**

| m × k × n | generic | tile8 | reg2 | reg4 | verdict | winner, of peak | winner, of bandwidth |
|---|---|---|---|---|---|---|---|
| 64 × 384 × 384 | 0.11 ms | 0.82x | **1.47x** | 1.21x | reg2  0.25 TFLOP/s, **3.4%** | 10.5 GB/s, 14% |
| 256 × 384 × 384 | 0.39 ms | 0.87x | 2.28x | **2.59x** | reg4  0.50 TFLOP/s, **6.7%** | 9.1 GB/s, 12% |
| 256 × 384 × 1536 | 1.53 ms | 0.79x | 2.37x | **4.28x** | reg4  0.84 TFLOP/s, **11.3%** | 12.1 GB/s, 16% |
| 256 × 1536 × 384 | 1.60 ms | 0.86x | 2.43x | **2.52x** | reg4  0.48 TFLOP/s, **6.4%** | 6.8 GB/s, 9% |
| 512 × 384 × 1536 | 1.89 ms | 0.82x | 2.25x | **4.35x** | reg4  1.39 TFLOP/s, **18.7%** | 14.5 GB/s, 19% |

**The time column is the GENERIC tile's time on the GPU clock** (the
checker's `refgpums`, warm-min of 7); a variant's time is that divided
by its ratio, so at 512 × 384 × 1536 reg4 ran in 1.89 / 4.35 = 0.43 ms
-- 2 · 512 · 384 · 1536 = 604 MFLOP in 0.43 ms = **1.39 TFLOP/s, 18.7%
of the 7.45 TFLOP/s burst peak GK3 measured on this card on
2026-10-24** (and 24% of its 77 GB/s copy bandwidth). The two
right-hand columns were added by GK3 with that reading, against that
peak; the times are the 2026-09-10 ones. Re-measured 2026-10-24 in the
guard: generic 1.85 ms, reg4 4.18x, 0.443 ms, 1.36 TFLOP/s, 18.3%. The
compass read "about a quarter of the 3050's peak" from this row against
a guessed 5.9 TFLOP/s; measured, the fraction is smaller.

Smaller tiles never pay; register blocking pays everywhere, more the
wider the output. **And through the real backbone** (MiniLM, 130
tokens, the winners synced, bias fused): the forward went **23.9 ms →
8.0 ms, 3.0x** in the measuring probe and 14.3 → 7.5 ms (1.9x) in the
guard's own run — the "before" moves with the device's power state,
the "after" sits at 7.5–8 ms either way — the embedding unchanged
within f32. Against a CPU full forward of 36.6 ms, the spine that was
1.5x is now 4.6x.

**The finding that cost an hour.** The first register-blocked kernels
measured 0.18x and 0.04x — slower than the generic by 5x and 25x — and
were VERIFIED correct. The cause was not the arithmetic: their
accumulators were private arrays indexed by loop variables, which the
compiler places in local memory, not registers. Fully unrolled at
comptime (every accumulator, staged value and store a named scalar) the
same kernels measure 2.3x and 4.3x. The checker is what made this
visible as a number rather than a hunch; without it the first draft
would have read as "register blocking does not pay on this GPU".

**Also paid for:** a Zig `@max` of two comptime constants narrows to a
three-bit type and overflows when multiplied; kernel-text generators
that concatenate must be called under `comptime`; and a Zig multiline
literal written through a shell heredoc loses one backslash of every
`\\` — write kernel edits through a file, never a heredoc.

GK2b's elementwise half and GK3 stay named, not built.

---

## GS6f STATUS — shipped 2026-09-10: trustworthiness, the field's witness, exact on the CPU and the same number on the device

Guard: `base/test/number/numeric_trustworthiness_narrated.ring` —
**18 asserts green**. The two device guards now carry it beside purity:
`numeric_umap_gpu` 26, `numeric_tsne_gpu` 24. Gates: `numeric_embedding`
240, `numeric_umap_resident` 18; Zig `trustworthiness.zig` 3.

**What it is.** Venna & Kaski's trustworthiness, as scikit-learn computes
it and as cuML's paper reports it beside every timing:

    T(k) = 1 − 2 / (n k (2n − 3k − 1)) · Σ_i Σ_{j ∈ U_i^k} (r(i, j) − k)

U_i^k is the set of points among i's k nearest in the EMBEDDING that are
not among its k nearest in the INPUT; r(i, j) is j's rank in i's input
ordering. A neighbour the layout invented is charged by how far down the
input ordering it really sat; 1.0 means nothing was invented. It needs
only the data the fit saw and the embedding — no labels, no blob
generator — and it is the number the field compares on, so this
library's tables can sit beside the paper's.

**What shipped.** `engine/src/trustworthiness.zig`: the exact CPU form
(O(n²(d + dims)), the k-NN kernel's tie rule — equal distance, the lower
index is nearer — on both sides, so the two routes
differ only where f32 makes a tie that f64 does not), with a hand-computed case pinned by a test: five points
on a line, the last folded back beside the first, T(1) = 0.4 exactly.
`umap_gpu.trustworthiness`: the device route — two passes of the k-NN
kernel (the input, the embedding) and one RANK pass, one thread per
(point, embedding-neighbour slot), the n·k penalties summed in f64 —
from a gate of 1,024 points, where the CPU and the device cost the
same. `StzEngineEmbeddingTrustworthiness(x, n, d, y, dims, k, mode)`
is the door (rows or flat lists; mode 0 the engine decides, 1 the CPU,
2 the device); `stzUMAP.Trustworthiness()` and
`stzTSNE.Trustworthiness()` (k = 5; `TrustworthinessAt(k)`) answer it
on the data the fit saw.

**Measured, four blobs in 8 dims, T(5):**

| fit | CPU route | device route |
|---|---|---|
| UMAP 1,000 | 0.9951 | 0.9982 |
| UMAP 4,000 | 0.9926 | 0.9891 |
| t-SNE 1,000 | 0.9952 | 0.9959 |

The device witness agrees with the CPU's within ONE RANK UNIT —
2/(n·k·(2n−3k−1)), 5e-8 at 2,000 points — on every fit measured (gaps
of 0 to 5e-8): where f64 separates two input distances that f32
cannot, the tie rule decides them differently, and that is the whole
of the gap. The guard bounds it at four units. At 4,000 points the
device witness is 5–8x faster (22–26 ms against 122–224). The device
UMAP route's 0.004 gap at 4k is the same synchronous-update cost GS6c
measured by purity, now in the field's units.

**Held by the guard:** the hand case exactly 0.4 on both routes; an
embedding that keeps every neighbour exactly 1; shapes outside the
definition answer 0; both routes within four rank units at k = 5 and
k = 15 on 2,000 real points, and the witness moves with k; the gate on both sides with the
counter; the faces on a fitted UMAP and t-SNE; the device faster at 4k.

The paper's list for this plane is now complete on this desk: the data
resident, the graph resident, the k-NN through the foundry, the matmul
through the foundry, the witness. Named, not built: GK2b's elementwise
half, GK3.

---

## THE FLATTENING TAX, THE REMAINDER — shipped 2026-09-10: every matrix face sends rows

Gates, all green: `numeric_pca` 69, `numeric_vector_index` 28,
`numeric_logistic` 38, `numeric_hypothesis` 69, `numeric_knn_selection`
24, `numeric_embedding` 240, `numeric_backprop` 30, `numeric_autodiff` 48,
`knn_approximate` 27, `mlfloor` 36, `learning_multilingual_stress` 37,
`semantic_search` 14, `neural_semantic_gpu_seam` 33, `gpu_ops` 37.

**What shipped.** The class the first tax pass named is closed. Two
more doorways walk rows engine-side — the GPU bridge's buffer upload
(`StzEngineGpuBufferUploadList`) and the neural bridge's GGUF tensor
export — beside the stats bridge that already did; a flat list behaves
exactly as before and a ragged row is refused. Then every face that
appended a matrix one number at a time sends its rows as they are:
stzPCA (fit, transform, inverse — the loadings too, cut to width only
when the caller supplied fewer components), stzKnn (the resident model,
the agreement queries), stzVectorIndex (the index build, the device
upload, the recall queries), stzSemanticIndex (the resident dataset
and the device upload), stzLogisticRegression (train, predict),
stzTrainer (inputs and targets), stzNeuralNetwork (the weight tensors
on export), the chi-square table, and the four sites left in
stzEmbedding (both `LocalRadiiOf` paths, both inverse decoders). ANOVA's
groups are ragged by nature and stay flat; the bar plot pads its series
and stays flat.

**Measured, the face timed at its doorway, old face against new face
on the same new bridges:**

| face | before | after |
|---|---|---|
| stzVectorIndex build, 20,000 × 128 | 1,644 ms | **260 ms** (6.3x) |
| stzSemanticIndex first search, 5,000 × 384 | 967 ms | **38 ms** (26x) |
| chi-square, 300 × 300 | 23 ms | 3 ms |
| stzLogisticRegression train, 20,000 × 64 | 887 ms | 738 ms |
| stzKnn resident + agreement, 20,000 × 64 | 1,210 ms | 1,149 ms |
| stzPCA fit, 5,000 × 64 | 1,797 ms | 1,668 ms |

Where the engine's own work is small the doorway was most of the call
and the win is an order of magnitude; where the engine works (a
logistic epoch, an exact agreement, a PCA fit) the doorway was a tenth
and the win is a tenth.

**A finding for the numeric desk, not fixed here:** `stzPCA.Fit()`
took 1.7 s at 5,000 × 64 and 268–435 s at 20,000 × 256 in two runs.
That is the engine's decomposition, not the face, and it is far off the
cost of the arithmetic (a 256 × 256 covariance and its eigenvectors
are milliseconds). Routed in CONCLUSIONS; `base/number/` is not touched
unnotified.

**Paid for, again:** a `func` placed at the TOP of a probe swallows the
whole probe — the first two measurements printed nothing; put helper
functions at the end of a script.

---

## GK2c STATUS — shipped 2026-09-10: the backbone's attention through the foundry; the kernel 1.5x, the forward 7%

Guard: `base/test/gpu/gpu_foundry_attention_narrated.haro` — **12 asserts
green**. Gates: `neural_backbone` 14, `neural_gpu_routing` 17,
`neural_semantic_gpu_seam` 33, `semantic_search` 14,
`gpu_foundry_matmul` 21.

**Why this kernel.** After GK2b the forward was 7.5 ms and the fused
attention was the largest kernel left in it that had never been
measured against an alternative. The generic — one workgroup of 64 per
(head, query row) — had EVERY thread scan max and sum over the tokens
serially (64 threads doing the same n_tok exponentials) and used
head_dim threads of the 64 for the context.

**What shipped.** In `neural_backbone.zig`: the attention family on a
LINEAR grid (head = id mod n_head, row = id div n_head) so the checker
judges every kernel at every shape — **scan64** (the generic),
**red64 / red128 / red256** (max and sum reduced through workgroup
memory; the context's token range split W / head_dim ways across the
threads a head does not need) and a **broken** sibling (one output
nudged) for the checker to refuse. `neural_attention_foundry(n_tok,
n_embd, n_head, reps, mask)` runs the enumeration on the neural DLL's
device at the asked token count and a hidden odd one; the winner past
1.3x lands in the neural DLL's variant table under `attention`
(tokens, width, head_dim), is persisted beside the matmul rows through
the face `stzGpu.FoundryAttention`, and reaches the DLL through the
same sync before the first embedding. The forward dispatches the
table's variant and **reports which** (`StzEngineNeuralAttentionVariantUsed`),
which is the guard's witness.

**Measured, RTX 3050, 384 wide, 12 heads, every cell VERIFIED** (the
two right-hand columns are GK3's, 2026-10-24, against the 7.45 TFLOP/s
and 77 GB/s this card measures; FLOPs counted as 4 · n² · 384 for the
two products, bytes as Q, K, V in and the context out; what they say is
that attention at these token counts is **neither compute- nor
bandwidth-bound -- it is submit-bound**, 0.19-1.39 ms against a 0.13 ms
smallest dispatch, which is why a 1.5x tile wins and no tile wins 10x):

| tokens | generic | red64 | red128 | red256 | verdict | winner, of peak | winner, of bandwidth |
|---|---|---|---|---|---|---|---|
| 64 | 0.19 ms | 1.35x | **1.37x** | 1.27x | red128  45 GFLOP/s, 0.6% | 2.8 GB/s, 3.7% |
| 130 | 0.73 ms | 1.49x | **1.51x** | 1.47x | red64 / red128 (a coin toss between runs)  54 GFLOP/s, 0.7% | 1.7 GB/s, 2.1% |
| 256 | 1.39 ms | 1.29x | 1.25x | 1.24x | generic stays (under the margin)  72 GFLOP/s, 1.0% | 1.1 GB/s, 1.5% |

**And through the real forward** (MiniLM, 130 tokens, warm-min of 7):
all generic **14.43 ms**; the matmul winners **7.46 ms**; the matmul
and attention winners **6.94 ms** — the attention's own 1.5x is worth
7% of the forward, because after GK2b the attention is a smaller share
than the spike's per-head decomposition had suggested. The embedding
is unchanged within f32. The whole foundry series on the backbone:
14.4 → 6.9 ms, **2.08x**, against a CPU full forward of 36.6 ms —
**5.3x**.

**The honest reading.** The kill line held on one cell (256 tokens),
and the win at the forward is modest: the reductions were the right
fix for the generic's redundant scan, and there is no larger one in
this kernel's shape — the remaining time is the matmuls at their
register-blocked speed, the layer norms and the GELU, each a fraction.
The backbone is at the point where the next factor is not a kernel.

GK2b's elementwise half and GK3 stay named, not built.

---

## GX — MORE THAN ONE ADAPTER (named 2026-09-11, on the author's question)

The author asked whether the parallel programming system covers more
than one GPU. It does not, by design, and this section records what
the plane has, what it lacks, and the one item that would close the
gap, with its kill line written before any code.

### GX.1 — what the plane does with several adapters today

- **Enumeration and a name for each** (`gpu.zig` at init, first
  discrete by default, adapter 0 otherwise; `stzGpu.AdapterCount()`,
  `DeviceName()`).
- **Explicit selection of ONE** (`StzEngineGpuSelectAdapter`): the
  current device is closed first and every buffer and kernel handle
  goes stale on purpose. One device per DLL at any time. The GK1 and
  GS1 guards measure the RTX 3050 and the Intel iGPU one after the
  other, never together.
- **Calibration per adapter**: thresholds, shaped classes and foundry
  variant tables persist under the adapter's name, so a machine that
  switches adapters gets the right verdicts.

That is selection, not parallelism.

### GX.2 — what it lacks

- **Two devices at once.** The device, queue, buffer table, kernel
  table, batch state and counters are module globals; every op, seam
  and foundry keys off them. Two devices in one DLL means that state
  becomes a context instance — a refactor of the plane, not a feature
  on it.
- **A partition and a merge.** Nothing splits rows across devices or
  gathers results; wgpu has no device-to-device transfer, so a split
  always round-trips through the host.
- **A substrate.** The concurrent plan settles on three substrates —
  engine threads, reactor processes, cluster workers — "one router, no
  fourth", and names the GPU once, as a witness of the boundary law.
  The per-DLL device law means the neural, stats and gpu DLLs could
  land on different adapters by accident, never by a face's choice.

### GX.3 — the physics on this machine

The second adapter here is the iGPU: 3–4x slower per kernel than the
3050 (GS6's spike: 71x against 19.7x on the same chain) and sharing
system memory. A workload split across both gains at most about a
quarter while doubling the doorway crossings, and every seam this
plane shipped in September turned out to be doorway-bound (the
flattening tax, twice). Multi-GPU pays only with two or more DISCRETE
adapters and a row-partitionable, resident workload.

### GX.4 — the item

- **GX0** — the adapter pool: the device state as a context instance
  in `gpu.zig`; a pool that opens one context per adapter; row
  partition on the host with each shard routed by its adapter's own
  calibration; a host merge; the counters per context. Workloads that
  partition by rows and stay resident per shard: batch embeddings
  (the backbone per shard), k-NN over a large corpus (GS6e's kernel
  per shard, the merge a k-way top-k), an epoch chain per shard where
  the objective allows it (k-means yes, t-SNE and UMAP no — their
  epochs read every row). Not started.

**Gate to build, written now:** a machine with at least two discrete
adapters AND one of those workloads asking. Neither exists on this
desk; the item waits for both.

**Kill line, written now:** on the first such machine, a two-adapter
pool must beat the faster single adapter by ≥1.5x on the workload's
own guard at its real size, both adapters awake, the doorway included
in both timings. Below that, the pool is refused and the plan records
that partition cost ate the second adapter — the boundary law's fifth
witness — and the plane stays one device per DLL.

---

## GRAPHICS ON THE GPU — audited 2026-09-11: it draws where the plan said; two defects and one drift found and fixed

The author asked whether the graphics engine uses the GPU as it should.
Audited from the code and then at run time with the engine's own
counters (draws, submits, fallbacks, pipeline compiles, live textures,
transfer bytes), on the RTX 3050.

**What the plan says and the code does.** Every 2D `ToPNG` in the
library — the plot family, `stzDiagram`, `stzMathDiagram`,
`stzOrgChart`, `stzGraphCanvas`, `stzPanel`, `stzSoundGrid` — funnels
into `stzCanvas.ToPNG`, which asks for the device once per process and
renders through `gpu_scene.zig`: tessellate, one render pass into an
offscreen target, one readback, pure-Zig PNG. Measured: one draw and
two submits per picture, zero fallbacks, 1.8 ms for an 800×600 render
and readback, 7–8 ms with the encode, 15 ms for a chart, 43–53 ms for
a 1080p canvas of 5,000 circles. The render pipelines compile once
(three) and are cached. SVG never touches the device. That is the tier
ladder as written.

**Defect 1 — a texture per picture, never freed.** Every face's
`ToPNG`/`ToSVG` built a transient canvas (`ToCanvasQ(...).ToPNG(path)`)
and dropped it; Ring has no destructor, so the engine scene — its
offscreen target on the device, its vertex buffers, its command list —
stayed live. The live-texture counter climbed by one per picture
(0 → 1 → 2 → 3); twenty charts, twenty targets; a 1080p target is 8 MB
of VRAM. Fixed at every site (24 across ten faces): the canvas is
kept, the answer taken, `Free()` called, the answer returned. Twenty
chart PNGs now leave the counter where it was. A canvas the caller
made explicitly is the caller's to free, as before.

**Defect 2 — the first picture paid 0.65–2.5 s for a device init the
plan quoted at ~300 ms.** Instrumented step by step: the instance over
ALL backends enumerated D3D12 and GL as well as Vulkan, and that
enumeration cost 450 ms warm and 2.3 s cold — while every adapter the
engine ever picked came from Vulkan (both the 3050 and the iGPU). The
instance now asks Vulkan first (3 ms to enumerate) and falls back to
all backends only when Vulkan lists nothing, so a machine without a
Vulkan driver keeps exactly the old behaviour. Init: **224–299 ms** in
three fresh processes; the first picture in a cold process (init, the
three pipeline compiles, the font, the draw, the encode): **814 ms**
where it was 2,200. Every DLL with a device (gpu, stats, neural) gets this, since
they share `gpu.zig`.

**Drift — two guards red for a month, same class.** `gpu_scene_narrated`
asserted six scene-stats slots; DN3b had widened the contract to ten
(text dropped, glyphs dropped, shape and text draws refused — what a
build could NOT draw, as numbers). `gpu_text_narrated` asserted seven
layout slots; DN12 had appended two (ink top, ink bottom — the cap
height a label centres on). Both contracts were APPENDED, never
reordered, so every face kept working while the guards stayed red. The
scene guard now asserts ten and that a healthy scene's four refusal
slots are zero (**70 green**); the text guard asserts nine and that the
ink band lies inside the em box (**42 green**). The lesson is the
knob-gate's: a doorway that grows its answer owes its guard a line in
the same commit.

**A fixture that is an output, recorded not fixed.** Running
`gg3_hierarchy` rewrites `gg3_system.png` and git shows it modified.
Two reruns give the SAME bytes — the render is deterministic — but the
committed file (2026-08-09) is RGBA, 41 KB, and today's encoder writes
an opaque canvas as RGB, 30 KB, with 727 of 620,000 pixels moved
(0.12%, at glyph edges: DN12 recentred labels). The gate reads the
fresh render, never the committed bytes, so the file is a by-product
checked in as if it were an expectation. Left as committed; a PNG
regenerated by a gate must not ride along in an unrelated commit
(the A/B sweep's rule), and whether the graph desk wants the fixture
refreshed or dropped is that desk's call.

**One plan-versus-code divergence, recorded not fixed.** The tier
ladder names "a CPU rasterizer as the counted fallback" for PNG. There
is none: without a device `ToPNG` answers an empty string, counted,
and the face's SVG tier is the floor — which is what GR2b shipped and
what CI relies on. The sentence in §2 overstates the code; the PlutoVG
line it points at was never built. Left as written here so the next
reader knows which of the two documents to trust: the code.

Gates, all green: `gpu_lifecycle` 62, `gpu_ops` 37, `gpu_verify` 26,
`gpu_scene` 70, `gpu_text` 42, `gpu_errors` 14, `gpu_render_lifecycle`
74, `gpu_convolve` 19, `gpu_calibration_shaped` 40, `numeric_tsne_gpu`
24, `neural_backbone` 14, `plot_backends` 29, `gg2_graphcanvas` and
`gg3_hierarchy` pass. Owned and not run: none on this desk's list.

---

## GK3 STATUS — shipped 2026-10-24: the peak in the roofline, measured, and what measuring it found

Guard: `base/test/gpu/gpu_verify_narrated.haro` — **36 asserts green**
(26 before), run on Ring 1.27, interim. Zig: `gpu_verify.zig` 4 tests
(2 new: the pure compute judge; the peak kernel's text and FLOP count).
Gates run on the device the same afternoon, every one green:
`gpu_foundry_matmul` 18 (fraction rows printed per cell), `gpu_foundry`
27 (pairdist, fraction row), `gpu_calibration` 10,
`gpu_calibration_shaped` 40 (its Wake scene failed once on the way and
is the reason for the second half of finding 3), `gpu_lifecycle` 62,
`gpu_ops` 37, `gpu_declarative` 20, `gpu_batch` 13, `gpu_seams` 17,
`gpu_deploy_gate` 16. Not run:
the backbone scene of the matmul guard (no MiniLM in this worktree; it
says so and skips) and the neural and stats guards (their DLLs carry
their own copy of `gpu_verify.zig`; both DLLs were rebuilt and compile).

**Why.** Every kernel this plane had timed was recorded as "Nx the CPU"
or "Nx the generic tile", never as a fraction of what the hardware can
do, and GK0's roofline refused a time that beat the BUS and had no
ceiling for ARITHMETIC: a candidate claiming more FLOP/s than the device
owns was not refused. The Modular reading (compass, 2026-10-24) named
both; this rung measures the peak and makes the ceiling.

**What shipped.** In `gpu_verify.zig`: a register-only fused-multiply-add
kernel built at comptime (`fmaSource(chains, unroll)`; 16 chains, body
unrolled ×16, 256 fma per loop round, m and b from the params uniform
so nothing folds), measured once per device inside `ensureFloors`
beside the copy floor and the submit floor, warm-min of 5 on the GPU
clock after a compute warm-up; `minPossibleMs` and `judgeWith` take the
candidate's FLOPs and refuse a time implying more than the peak ×
`PEAK_ALLOW` (1.15); `stz_gpu_verify_judge_flops(bytes, flops, ms)`,
`stz_gpu_verify_declare_flops(visible, hidden)` for the next verify,
`stz_gpu_verify_peak_gflops`, `_peak_measured_gflops`, `_peak_set` (a
pin); result slots 17-20 (peak, declared FLOPs, compute floor, warm
dispatches). The foundry declares its ops' FLOPs (2mkn; 3mnd) and
records FLOPs, bytes and the peak in slots 7-9 (F_BASE moved 8 → 10;
the face's two gpu readers moved with it, the neural and stats readers
keep 8). Face: `VerifyJudgeFlops`, `PeakGFlops`, `PinPeakGFlops`,
`RecordFloors`, `VerifyFloors()[:peakgflops]`, and every foundry report
carries `:fractions` — for the generic and each verified variant, the
fraction of the measured peak and of the measured copy bandwidth; the
two foundry guards print them per cell. The record: `VerifyFloors`
writes `peak_gflops` and `copy_gbs` into the adapter's calibration file
(`engine/data/gpu_calib_<adapter>.txt`) beside the ops' thresholds.
The standalone instrument: `engine/src/gpu_peak_probe.zig` (not built by
the default build), every adapter, six body densities, three work sizes,
A B A B against the copy kernel, both clocks, the spread of 7 beside
every number, and `--ramp` for the clock's behaviour under sustained
work. And `zig build -Ddomains=stz_gpu -j2` builds one DLL instead of
92 (4 minutes cold, 20 seconds warm): a desk changing one domain owes a
rebuild of that one.

**Measured, 2026-10-24, wgpu-native as vendored, Vulkan, GPU timestamps
inside the pass, warm-min; the record is the adapter file, the spread is
the probe's:**

| adapter | burst peak | sustained | copy, 16 MB in + out | smallest dispatch | warm-up to the peak |
|---|---|---|---|---|---|
| RTX 3050 6GB Laptop GPU (2048 lanes, max SM clock 2100 MHz, 65 W) | **7.45 TFLOP/s** in the Ring process (7.38-7.85 across six guard runs; the probe 7.5-8.4 at 4 ms, spread 0.5-1.9 ms) | 7.1-7.25 TFLOP/s at 75-150 ms per dispatch, spread 0.6-1.7 ms | 77 GB/s (54-79 across runs) | 0.13 ms | 50-60 dispatches, ~300 ms |
| Intel(R) Graphics (Core 5 210H iGPU) | **955 GFLOP/s** cool (957-972 across runs; **331-617 after eleven seconds of its own full load**) | 955 (no burst/sustained step) | 22 GB/s alone, 35-53 right after compute | 0.21 ms | 20 dispatches, ~700 ms |

The 3050's burst is 97% of 2048 × 2 × 2.1 GHz at its best (8.36, run 3
of the probe) and 1.73-1.82 GHz-equivalent in the Ring process; the
published 7.1 TFLOP/s is its SUSTAINED figure, not its ceiling. The
discrete card is 7.8x the integrated one in arithmetic and 1.5x (3.5x
alone) in bandwidth.

**Found, and each one changed the design above:**

1. **The loop was the first measurement.** 8 fma per loop round read
   2.70 TFLOP/s on the 3050 and 0.43 on the iGPU; 256 per round read
   8.36 and 0.97 from the same hardware. The counter, compare and branch
   share issue slots with the fma. A peak kernel is a DENSE one or it
   measures its own bookkeeping — GK2b's lesson (accumulators in a
   private array, 0.04x) met one level up. A ceiling set by the loop
   kernel would have refused every kernel above a third of the ALU.
2. **The clock is a governor, and it was sampled.** `nvidia-smi` at
   250 ms while the guard ran: the 3050 sits at **990 MHz (P3, throttle
   reasons 0x24: software power cap and thermal slowdown)** and rises to
   1477-1740 only after about a quarter second of SUSTAINED arithmetic;
   copies do not raise it. The engine's first peak, read right after the
   copy floors, was 4.78 TFLOP/s in every run, in the probe's process as
   in Ring's — not a process effect, an ORDER effect. The peak is now
   measured after at least 300 ms of its own dispatches and windows of
   five until three in a row stop improving by 3%; it reads 7.4-7.8.
3. **Wake(400)'s awake test was a 3050 constant, and the first repair
   regressed it.** One 32 MB copy under 2 ms is the 3050 ASLEEP and the
   iGPU awake at once (its copies take 1.5 ms whatever one does), so the
   iGPU's floors were measured at 19-23 GB/s. The first replacement —
   settle when the copy stops improving by 10% — settled on the asleep
   3050 (its 9 ms copies are a plateau too) and read a **5.9 GB/s**
   floor. Wake now runs at least 300 ms of sustained copies before
   looking for a plateau the FIRST time it meets a device, remembers the
   best copy it saw, and from then on a copy within 3x of that best
   says awake (21 copies, ~10 ms; an asleep card is 20x slower, so 3x
   cannot confuse the two) — the shaped-calibration guard's "second
   burst stops at the settle count" failed two versions on the way: one
   that knew awake only once the floors existed, and one with a 1.3x
   bound that the best copy's own jitter (0.39 against 0.43-0.48 ms)
   put most normal copies outside of.
   The `--ramp` run that found the iGPU flat at 22 GB/s for 400 copies
   and 955 GFLOP/s for 300 dispatches also says: the iGPU does not ramp,
   it THROTTLES — see 5.
4. **A process-wide store keyed by name mis-scopes across adapters.**
   The first design filled `peak_gflops` and `copy_gbs` into the flat
   calibration store and read them back as the authority (explicit >
   persisted > measured, the order the thresholds keep). The probe,
   which switches adapters in one process, then read the iGPU's 957
   GFLOP/s and 20 GB/s as the 3050's and would have refused everything
   above 1.1 TFLOP/s. The authority is now **a pin set in this process,
   else this device's own measurement**; the file is a RECORD the engine
   never reads back. Reported because the order "explicit > persisted >
   seed" is right for a threshold a tuner sets and wrong for a hardware
   fact a device measures.
5. **The iGPU's peak halves when the package is hot** (955 → 470 →
   331 across an afternoon of runs; the CPU shares its power budget), so
   a ceiling measured hot would refuse a kernel timed cool for running
   as fast as the device can. A refusal BY COMPUTE is therefore
   confirmed: the peak is re-measured in the same second (it can only
   rise), and the time is judged again; a pinned peak is not re-measured.
   `R_PEAK_WARM` says how many dispatches the warm-up took.
6. **The second clock agrees with the wall by the submit** (0.3-0.5 ms)
   on both adapters, and both have timestamp queries. One latent defect
   fixed on the way: the checker's query set was released on device
   close only if the floors had been measured first (only `ensureFloors`
   registered the close hook); `ensureTs` registers it itself now, found
   when the probe asked for timestamps before any floor and wgpu refused
   a query set of the old device on the new one.
7. **The compute ceiling rarely speaks on the 3050 for the backbone's
   kernels** — reg4's 604 MFLOP at the peak is 0.08 ms, under the 0.13
   ms submit floor, so the bus refuses first; the guard's fixture claims
   a hundred such dispatches (60 GFLOP, 8 ms at the peak) so the ceiling
   alone decides. The ceiling matters for the kernels GK6 and the
   puzzles will bring: a user kernel declared with its FLOPs, judged
   without a Zig twin.

**The 1.89 ms question** (GPU_PLAN.md GK2b table): the time column is
the generic's GPU-clock time and the variant's time is that divided by
its ratio, so reg4 at 512 × 384 × 1536 is 0.43 ms, 1.39 TFLOP/s, **18.7%
of the measured burst peak** — written into the table above, with the
same two columns on the attention, k-NN and semantic-seam tables. What
those columns say, read together: the matmul variants reach 3-19% of
the ALU and 14-35% of the bandwidth; attention and the single-query
seam reach under 1% of the ALU — they are submit-bound; the k-NN kernel
reaches 0.7-2% — it is a selection, not an arithmetic kernel. The plan
had one kind of number for all of them.

**Decided:** `PEAK_ALLOW` 1.15 (the burst moved 8% between runs and sits
15% over sustained; a low ceiling refuses legitimate kernels, the worse
failure). The ceiling is the BURST peak, because a foundry candidate
runs for milliseconds and sees the burst. Pin > measured, record not
authority (4). Refusal by compute confirmed against a fresh peak (5).

Next: **GK6**, the user kernel's own reference — the KernelMaker spec
interpreted on the CPU as the checker's reference, NaN guard margins, a
shape assert — which is where a declared-FLOPs candidate without a Zig
twin first meets this ceiling.

**Addendum, the same evening, under Ring++ and on battery.** The counts
above were taken on Ring 1.27 (interim). Told to work against Ring++, the
desk ran the same guards under `rnxc` from a verification vehicle — the
migrated lineage `ringpp/migrate-rule-a` plus this plane's files plus
engine DLLs built for `rpp_init` from this tree by ringpp's
`engine_copy.py` — and ten of the eleven GPU gates answered the SAME
counts (verify 36, foundry 27, matmul 18, calibration 10, lifecycle 62,
ops 37, declarative 20, batch 13, seams 17, deploy 16); the shaped guard
answers 38 of 40 there because its Scene 3 drives `stzVectorIndex`'s
seam, which learned to consult the shape with GK1 (September) and the
lineage split in August. Two Ring++ facts for every GPU guard: counters a
function touches are `$nPass` / `$nFail` at every site, and an
engine-only guard loads `stdlibcore.ring`, not `stdlib.ring`. Three
findings came with the second runtime, none of them about Ring++:

- **The floors are the MINIMUM over three rounds separated by compute.**
  From a cold card (two minutes idle) copies ran at 6 GB/s for 250 ms and
  then 49-67; once, after a full second of dense compute, the smallest
  dispatch read 0.82 ms and the copy 16 GB/s where the awake device does
  0.13 and 77 — and GK0's own CONTROL then read *impossible*: a floor
  measured in a slow state refuses awake work. A floor is the fastest the
  device does; the minimum across states, with 100 ms of dense dispatches
  between rounds to move the governor, is that.
- **The peak's warm-up is a full second.** Three hundred milliseconds
  plateaued at 990 MHz on a cold card (4.8 TFLOP/s), and the confirmation
  re-measurement read 8.4; the governor's jump is discrete and late. The
  guard's fixture claims a QUARTER of the peak's time, beyond the 1.76x
  the clock can swing (990 to 1740 MHz) between two readings.
- **The machine was on battery** (72%, `sw_power_cap` active, 58-60 °C)
  for the evening's runs, and that is the local fact behind the swing in
  every number after the GK3 record: Wake's awake copy itself moved
  between 16 and 77 GB/s across an hour, so a later Wake now measures
  itself against the PREVIOUS Wake's best copy, not an all-time best. The
  GK3 record's power source was not recorded; **a measurement in this
  plane names its power source from now on**, and the record is to be
  re-taken on mains.

---

## GK6 STATUS — shipped 2026-10-24: the user kernel's own reference

Guard: `base/test/gpu/gpu_spec_reference_narrated.haro` — **34 asserts
green under Ring++ (`rnxc`)**, from the verification vehicle described in
GK3's addendum; Scene 0 and the refusal need no device. Zig:
`gpu_wgsl.zig` 4 of 5 (the three GK6 tests pass; the fragment-stage test
fails on the committed file too — a drift of GR4b's, recorded for the
graphics desk, not touched here), `gpu_verify.zig` 4. Gates re-run under
`rnxc` after the change: `gpu_verify` 36, `gpu_declarative` 20,
`gpu_foundry` 27, `gpu_foundry_matmul` 18, `gpu_calibration_shaped` 40.

**Why.** GK0 compares a candidate with a REFERENCE KERNEL on the device.
A kernel a user writes through `stzKernelMaker` had no reference of its
own, so the checker could not check it without a Zig twin — and the
puzzles (KP1) need exactly that: a learner's kernel graded against what
the description says, with the learner's mistakes named.

**What shipped, and where it lives.** In `gpu_wgsl.zig`, beside the
transpiler and sharing its directive parser (`parseDecl`, extracted; a
Zig test holds the emitted WGSL byte-identical to the edge proof's) and
its whitelist: an INTERPRETER. `stz_gpu_spec_compile` turns the same
spec into a postfix program over fixed buffers — zero allocation, Zig
builtins and `std.math` only, so the wasm group carries it and a browser
can grade without a device — and `stz_gpu_spec_eval` runs it element by
element in f32 with WGSL's meanings: `%` is the truncated remainder,
`round` goes to even, and the vector-only names the whitelist carries
for the fragment stage (`dot`, `cross`, `normalize`, `reflect`, `vecN`)
are refused by name as not elementwise, where the transpiler would have
let WGSL fail later. The program counts its operations per element,
which is the FLOP count GK3's compute ceiling reads: **a user kernel
declares its own work by what it says.** Decided here: the interpreter
is Zig native in the same module as the transpiler (one grammar, two
readers held to agree by a test over a refusal corpus), and the wasm
group gets it for free; a JavaScript twin would have been a third reader.

In `gpu_verify.zig`: `stz_gpu_verify_spec` reads the candidate's inputs
back from the device, evaluates the spec on the host (timed; reported as
the reference's time, and `speedup` is cpu over candidate), fills the
candidate's output buffer with NaN **including a margin of 256 floats
after the region**, dispatches, and scans the margin before comparing
the region; a non-NaN there is `write-outside` with the index named.
What the margin catches and what it cannot, stated: a store to index n
or beyond — the missing or wrong bounds guard, the learner's mistake,
up to a whole workgroup past n; NOT a store below 0 (u32 cannot say it,
and WGSL's robust access drops the wrapped index outside the binding),
NOT a store inside the region at the wrong index (a value mismatch, the
compare's). A front margin is unreachable for the same reason — the
binding is the kernel's whole world — so there is one margin, at the
end, inside the binding. A **shape assert** before any dispatch: every
input must hold n floats and the output n plus the margin, or the call
refuses with both numbers (`stz_gpu_verify_error`). Face: `stzGpu.VerifySpec`
/ `VerifySpecWith`, `stzKernelMaker.EvaluateOn` (the CPU reference as a
list, no device) and `OperationsPerElement`.

**The learner's kernel found a crash on the way, and it is a refusal
now.** A kernel that never reads the params uniform — the unguarded
kernel is one — gets an auto layout WITHOUT binding 1; the layer's bind
group then carries an entry the layout lacks, `wgpuDeviceCreateBindGroup`
returns a non-null INVALID object, and the submit **panicked the
process**. `dispatchInternal` now flushes after creating the bind group
and refuses with wgpu's own message ("Number of bindings in bind group
descriptor (4) does not match ... (3)"), status 5; Scene 6b asserts the
process lives. The guard's unguarded fixture keeps `p` alive with a zero
term so it tests the missing guard alone. For KP0: a kernel the grammar
emits must always reference `p`, whatever the learner writes.

**Measured, RTX 3050, Ring++, on battery:** the description `@c = @a * 2`
over 4,096 elements verifies itself in 0.45-1.24 ms on the device against
0.12-0.15 ms of interpreter on the CPU — at this size the GPU is 3-10x
SLOWER than the reference, which is the submit floor speaking and the
first thing a puzzle should teach. The wrong operator is named at
element 2 by 4,095; the cheat is exact at the visible shape and off by
8,190 at the hidden one; `sqrt` of a negative is a mismatch at element 1
on both sides (NaN agrees with nothing); the unguarded kernel at n = 4,000
is `write-outside` at 4,001; the guarded sibling verifies.

Next: **KP0**, the grammar grows one admission at a time (an index in
the body, the learner's own bounds guard, the stencil, the reduction),
each with its probe, its refusal message and its edge-proof case; the
interpreter here is the reference every admission is checked against.

---

## KP0 STATUS — shipped 2026-10-24: the grammar grows, one admission at a time

Guard: `base/test/gpu/gpu_grammar_narrated.haro` — **43 asserts green
under Ring++ (`rnxc`)**; Scene 0 (the four admissions on the CPU and the
seven refusals) needs no device. Zig: `gpu_wgsl.zig` 6 of 7 (two KP0
tests added; the fragment-stage failure is GR4b's, recorded at GK6),
`gpu_verify.zig` 5 (the masked compare added). Gates re-run under `rnxc`
after the change: `gpu_spec_reference` 34, `gpu_declarative` 20,
`gpu_verify` 36. **The edge proof: 17 of 17 in the browser pane**,
five cases where there was one — and the native results came from the
RTX 3050 under `rnxc` while the browser ran the byte-identical WGSL on
the **Intel iGPU** (`intel gen-12lp`): two GPUs, two runtimes, the same
numbers to the bit. That is KP1's premise, shown before KP1.

**Why.** The elementwise grammar covered map, zip and a scalar
(Modular's puzzles 1-3). KP2's eight puzzles need, in order, an element
index the body can read, a bounds guard the learner writes — or omits,
and sees the margin catch — a stencil over neighbours, and a two-pass
reduction. Each is a grammar decision with a kernel-shape consequence,
made here one at a time, each refused or admitted with a probe.

**The four admissions, in both readers from one parser:**

| admission | the spec | the WGSL | the interpreter | what it refuses |
|---|---|---|---|---|
| the index | `@i` in a body | `f32(i)` | the element number | a vector or scalar named `i` ("the element index; it cannot be declared") |
| the guard | `guard { @i < n - 1 }`, or `guard none` | `if (f32(i) < f32(p.n) - 1) {`; or no `if` at all; and in both cases **`_ = p.n;`** so the params uniform stays bound (GK6's crash) | an element the guard refuses is left UNWRITTEN, and the checker's compare wants it untouched in the candidate (the written mask) | `=` alone ("use '==' to compare"), a comparison or `and`/`or` in a body ("belongs to the guard line"), two guard lines |
| the stencil | `@a[@i - 1]` | a reader per input, `rd_a(k : i32)`, **0.0 outside the input's own range** (`arrayLength`), so an unguarded edge is a wrong value the compare names, not undefined behaviour | the same rule, bounded by each input's own length (inputs may be longer than n now, never shorter) | `[` after anything but a vector name; a missing `]` |
| the sum | `sum(k, 0, 16, @a[@i * 16 + k])` | a prelude: `var acc0 : f32 = 0.0; for (var k_k : i32 = ...) { acc0 = acc0 + (...); }` and the body reads `acc0` | a loop frame; the operations EXECUTED are counted, loops included (`stz_gpu_spec_eval_flops`), and that is the FLOP count the compute ceiling reads for a spec | a sum inside a sum ("one level; shared memory is KP3's"), three arguments, a variable that is already a name |

`n` is the element count, a bare name in a body or a guard; `i` and `n`
are reserved. The default form — no guard line — emits the kernel every
spec had before KP0, byte for byte (the GK6 test holds it). A kernel
with a guard line always references `p`, whatever the learner writes;
that is the rule GK6 set and KP0 keeps.

**Face:** `stzKernelMaker.Guard('{ ... }')`, `WithoutGuard()`,
`GuardText()`, `EvaluateOnWith(bindings, [:n = ...])` (ragged inputs,
the output count chosen), `OperationsExecuted()`; `stzGpu.VerifySpecWith(...,
[:n = ...])` (the hidden input is each input's reversed tail scaled by
the hidden shape's ratio), `RunWith` / `RunQWith` with `:n`. An input
shorter than n is refused by name in `Run` and `VerifySpec`; longer is
admitted.

**The two-pass reduction without workgroup memory**, measured on the
device under Ring++: 1,024 partials of 16 over 16,384 inputs verify
themselves at the visible and the hidden shape; a partial one term short
is a mismatch; the fold of the partials into one element agrees with the
CPU's sum within f32 and verifies itself at n = 1. The grammar stops at
the reduction in this charge, as the launch prompt's default said;
workgroup memory and a barrier are KP3's admission, and the sum's
refusal message says so.

**What the admissions taught, for KP2's texts:** a guard too TIGHT is a
mismatch at the first element the task writes and the learner does not;
a guard DROPPED is `write-outside` at n + 1 when n is not a multiple of
256 — the two mistakes are told apart by the checker, and the puzzle
can say which; an unguarded stencil edge is a mismatch at element 1,
the edge the task leaves; and at 4,096 elements the GPU is slower than
the interpreter, which is the first lesson of all.

**Edge proof, run 2026-10-24 in the desktop app's browser pane** on the
Intel iGPU (the native half on the RTX 3050 under `rnxc`): axpby,
index, guard, stencil, partials — each byte-identical WGSL and exactly
equal results (17 checks). `gen_fixture.haro` emits the five cases
(inputs of their own lengths, the ordered scalars, n, the native
results); `edge_proof.html` loops over them; an element both sides leave
unwritten reads 0 on both (WebGPU zero-fills a new buffer). `stz.wasm`
and `fixture.js` are generated and untracked, as before.

Next: **KP1**, the puzzle form and its two runners from one spec — the
desktop runner through the Ring face, the browser runner as a page in
this proof's shape with the interpreter's verdict as the grader.

---

## KP1 STATUS — shipped 2026-10-24: the puzzle form, and two runners from one description

Guard: `base/test/gpu/gpu_puzzle_narrated.haro` — **30 asserts green under
Ring++ (`rnxc`)**, from the vehicle with main's Learning System laid over
the lineage (its eleven files carry no Rule A site of their own). Scenes 0
and 1 need no device. Gates re-run under `rnxc`: `gpu_grammar` 43,
`gpu_spec_reference` 34, `gpu_declarative` 20, `gpu_verify` 36. Zig
`gpu_wgsl.zig` 7 of 8 (one KP1 test added; the eighth is GR4b's fragment
test). **The browser runner, driven in the desktop app's browser pane on
the Intel iGPU:** the starter answers *waiting for your implementation*,
the right answer *verified* (2.9 ms on the device), the wrong operator
*mismatch at element 2*, the unknown function *refused: unknown name
'foo'* — the desktop face's words, letter for letter.

**The form.** A puzzle is an exercise of the Learning System in the
System's own shape — `exercise.zknw`, `task.<lang>.md` in en, fr, ar and
ha (fr, ar and ha marked as provisional translations awaiting a native
reader), `promise.ring`, `right/`, `wrong/` — plus two texts the grammar
reads, `reference.txt` (the description the kernel must match) and
`starter.txt` (where the learner begins; no body, so the puzzle starts
red), and data facts both runners build the same vectors from:
`kp-01 | elements | 4000`, `kp-01 | input-a | ramp`, with the recipes
ramp, half, mod13, ones and tenths, `scalar-<name> | value` and
`input-length-<name> | m` for an input longer than n. **The promise is
one word**, the checker's verdict; the learner's program builds a maker
and prints what `StzKernelPuzzleQ("kp-01").Grade(k)` says of it. The
course `kernel-puzzles` is declared in `program.zknw` and opens through
the program; its first puzzle **proves itself through the System's own
checker**, every wrong answer refused and every right one accepted, by
running them under `rnxc` (the checker spawns the executable it runs in).

**The desktop runner** is `stzKernelPuzzle` in `base/gpu/`, a face over
the checker: `Grade` takes a maker or the description text
(`StzKernelMakerFromSpec` turns a text into a maker, and `Spec()` turns
it back), refuses the starter and an empty body with *waiting for your
implementation*, a description the grammar refuses with *refused: ...*,
inputs or scalars not the task's — or not in the task's order, since one
params block serves the kernel and the interpreter alike — by naming
yours and the task's, and otherwise runs `VerifySpecWith` at n with the
NaN margin: *verified*, *mismatch at element K*, *mismatch-hidden at
element K*, *write-outside at element K*, *impossible*. `GradeOnCpu` is
the interpreter alone at both shapes, in the same words — the browser's
path when WebGPU is missing — and the guard holds the two paths to the
same verdicts; the one thing it cannot see is a store past the region.

**The browser runner** is `courses/kernel-puzzles/runner/puzzle.html`
(MOVED 2026-11-06 to `base/gpu/puzzle_runner/puzzle.html`: the program folder
holds only text a teacher can open, and the education demo proves it to a
decision maker; the page reads the course in place and is served from `base/`)
beside `stz.wasm`, in the edge proof's shape: it fetches the puzzle's
facts, reference, starter and task, builds the data from the same
recipes, transpiles the learner's text with the wasm transpiler, computes
the reference with the wasm INTERPRETER (the native checker's, compiled;
`stz_gpu_spec_compile`, `_eval_masked`, `_eval_flops` joined the gpu
group), runs the kernel on the browser's WebGPU into a NaN-filled buffer
with the 256-float margin, at the visible shape and the hidden one built
by the face's rule (odd, five sevenths, the reversed tail scaled), and
judges with the written mask in the face's words. No server grades
anything, nothing is stored, and the page ran on the laptop's integrated
GPU with no NVIDIA driver in the picture. Open it with `?p=<id>&lang=<l>`.

**Found on the way, and fixed in the grammar:** the cheat kernel
`@c = @i * 2` reads none of its inputs, so wgpu's auto layout dropped the
input binding and the layer's bind group was refused (GK6's finding, on
an INPUT this time; the device path said *refused* where the CPU path
said *mismatch-hidden*). The transpiler now keeps every declared input
bound with a phony `_ = arrayLength(&v_a);` when the body never reads it;
a kernel that reads all its inputs is emitted exactly as before. And the
knowledge graph keeps one edge per node pair, so a course manifest names
an exercise once: `has-exercise`, not also `has-puzzle-N`.

Not done, and said: the puzzle is one (the map); KP2 writes the eight.
The browser runner ran under the desk's hand, not yet a person's — the
named person is KP2's PERCEPTGATE. The System's reader does not embed the
page (cells in the browser are ZD1, another desk's); the page stands alone,
as the launch prompt allowed.

Next: **KP2**, the eight puzzles from the map to the reduction, each with
its text in the course's languages, its right and wrong siblings and the
sentence on what the GPU did differently from a loop; then a named person
works two of them in the browser, one failing first.

---

## KP2 STATUS — DONE 2026-10-27: the eight puzzles, from the map to the reduction; perceived by the author, twice

Guard: `base/test/gpu/gpu_puzzle_narrated.haro` — **95 asserts green under
Ring++ (`rnxc`)**, nine minutes on battery (most of it the checker spawning 35 learner programs): for every puzzle the starter waits, the
reference verifies itself on the CPU, the task reads in four languages and
ends with what the GPU did differently from a loop; every right and wrong
description in the table below gets its words on the device; `GradeOnCpu`
says the same words as `Grade` for all 27 value cases; and every exercise
PROVES ITSELF through the System's own checker, three wrong refused and
two right accepted, by running its programs under `rnxc`.

**The eight**, in the order the launch prompt gave, each a folder in the
exercise shape with its facts, reference, starter, promise (`verified`),
two right and three wrong programs, and a task in en, fr, ar and ha (fr,
ar, ha marked provisional):

| puzzle | the kernel | data | the wrong answers the checker names |
|---|---|---|---|
| kp-01 map | `@c = @a * 2` | ramp, n 4,000 | starter waits; `* 3` mismatch at 2; `@i * 2` (the cheat) mismatch-hidden at 1 |
| kp-02 zip | `@c = @a + @b` | ramp, half | `-` mismatch at 2; `@a + @a` (ignores b) mismatch at 2 |
| kp-03 scalar | `@c = alpha * @a` | ramp, alpha 2.5 | `@a * 2` (hard-coded) mismatch at 2; `alpha + @a` mismatch at 1 |
| kp-04 index | `@c = @a + @i` | half | `+ 1` (off by one) mismatch at 1; `@i` alone mismatch at 2 |
| kp-05 the guard | `guard { @i < n }`, `@c = @a * 2` | ramp, n 4,000 (16 groups, 96 idle threads) | `guard none` **write-outside at 4001**; `guard { @i < n - 1 }` mismatch at 4000; the engine's own guard is a right answer too |
| kp-06 stencil | `guard { @i > 0 and @i < n - 1 }`, `(@a[@i-1] + @a + @a[@i+1]) / 3` | mod13 | no edge guard: mismatch at 1 (the edge the task leaves); forgets itself: mismatch at 2 |
| kp-07 reduction, pass 1 | `sum(k, 0, 16, @a[@i * 16 + k])` | tenths, 16,384 in, 1,024 out | one short: mismatch at 1; windows sliding by 1: mismatch at 2 |
| kp-08 reduction, the fold | `sum(k, 0, m, @c[k])` | tenths, 1,024 in (as long as `m` says), 1 out | `m - 1`: mismatch at 1; `@c` (copies the first): mismatch at 1 |

kp-05 carries `needs | device`: its margin mistake is the one thing the
CPU path cannot see, and a machine without a GPU will not prove that
exercise. The runner lists the eight from the course manifest and links
the four languages.

**Found on the way.** The knowledge graph keeps one edge per node pair,
and a puzzle whose input length and scalar are both 1,024 cannot say so
twice: an `input-length-<name>` fact may now NAME a scalar ("as long as
`m` says"), resolved by both runners. And Ring++ raises on `0 + "m"`
where Ring answered 0, so a numeric test looks at the first character.

**Spot-checked in the desktop app's browser pane on the Intel iGPU** before
the page was handed over: kp-05 answers *write-outside at element 4001*,
*mismatch at element 4000* and *verified* for the three guards; kp-08
answers *verified* for the fold (10.8 ms, 2,048 operations in the
reference) and *mismatch at element 1* for the copy, in French too.

**PERCEPTGATE — met on 2026-10-27, and the verdict was NO.** The author,
Mansour Ayouni, opened the page, pressed *Run the kernel* on the untouched
starter and reported, in their words: *"When i click 'Run the kernel' i get
nothing"*, then, with the run now stamped on the page and the verdict
unchanged: *"i don't understand what happens!"*. The grader was right
both times (the starter has no body line, so the verdict was *waiting for
your implementation* before and after the click) and the page was wrong
both times: nothing on it said what the person's move was. The task
explained the kernel; nothing explained the page. Every counter above was
green while the first reader could not start.

**What the page does now, 2026-10-27.** Every click prints *run N at
HH:MM:SS* before the verdict and the button is disabled while the device
works, so the same verdict twice is still seen to be new. A *Your move*
block sits directly above the box (en, fr, ar; ha falls back to en): the
box holds the description, the lines there name the inputs and output,
add the body line and, where asked, the guard line, press Run, the verdict
names the first element that differs. Under it, one button per named
mistake of the exercise (`has-mistake` facts, added to each
`exercise.zknw`; the page reads the `wrong/` sibling's Ring back into the
description's lines and keeps its head comment as the note) fills the box
and runs at once, so the learner sees a verdict in one click before
writing a line; and *I give up -- show the answer* puts the reference in
the box. The task's small markdown renders instead of showing raw. Found
on the way: a checkout turns the task files into CRLF and a JavaScript
`.` does not match the carriage return, so a line-anchored regex over
fetched text fails silently on Windows; the renderer strips `
` first.

Run end to end on the author's behalf, by real keystrokes and clicks in
the desktop app's browser pane on the Intel iGPU, 2026-10-27 22:11-22:16:
kp-05 *write-outside at element 4001* (guard none), *mismatch at element
4000* (`@i < n - 1`), *verified* (`@i < n`, 3.2 ms); kp-08 *mismatch at
element 1* (the copy), *verified* (the fold, 8.0 ms, 2,048 operations in
the reference); the two mistake buttons of kp-05 give their two verdicts
with their notes; the answer link verifies. The desktop face on rnxc with
the new facts: starter waits, reference verifies on the CPU, a mistake
named, for kp-01/05/08 (12/12). The page is served from the course folder
(`python -m http.server 8780`, from `courses/kernel-puzzles`) at
`runner/puzzle.html?p=kp-05`.

**PERCEPTGATE — met a second time, 2026-10-27 22:25, and the verdict was YES.**
Mansour Ayouni reloaded the repaired page and said, in their words: *"I
reloaded the page, the Your-move block and the mistake buttons told me
what to do."* That sentence closes the rung: the eight puzzles are built,
gated (95/95 on rnxc), and a named person has used the page and said what
it did. Both verdicts stay in this record, the NO and the YES, because the
first is what the counters could not see.

Next: the author's two puzzles and their verdict, written here with their
name; then **KP3** (gated: workgroup memory and a barrier for the tiled
matmul, softmax and the bandwidth puzzle that reads GK3's roofline) or
**GK5** (f16 weights on the device), whichever the author names.

## KP3 STATUS — built 2026-10-27: the group's memory, puzzles 9 to 12, the roofline in the page; the person is owed

**What the grammar admits now.** KP0 stopped at the reduction one thread
can do. KP3 admits what a tiled matrix product needs, each in the
transpiler and the interpreter through one parser, refused in the same
words by both:

| line | what it is | the kernel's side |
|---|---|---|
| `shared t 256` | an array of floats in the group's memory, 1 to 1,024, 16 KB in all | `var<workgroup>`, zeroed by the kernel itself at entry |
| `stage { @t[@l] = @a }` | one write per thread, then a barrier | the write under a bounds test, `workgroupBarrier()` after |
| `reduce t sum` (`max`, `min`) | the halving tree into slot 0, a barrier per step | a uniform loop over `s_ = size / 2 ...` |
| `tiles t { k / 16 }` | the stages and the accumulate after it repeat; the count over scalars, `n` and numbers only, so every thread reaches every barrier | a `for` over `t_t` |
| `accumulate { @acc = ... }` | a thread's running value across turns, read by the body | `var acc`, a barrier after |
| `width w` | the output a matrix in 16 x 16 tiles; `@row`, `@col`, `@lx`, `@ly` | the group's tile from `wid.x`, the cell from `l` |

`@l` and `@g` (the thread's place in its group, the group's number) are
readable anywhere. In a stage or an accumulate, `@a` alone is a bounded
read, because those lines run for every thread of the group, the ones
past the input included. The six refusals: a stage that reads the array
it writes ("the threads would race"); a tiles count that reads anything
per thread; `@row` without a width line; a shared array read without a
slot; a reduce over a size that is not a power of two up to 256; an
accumulate outside a tiles loop. The interpreter runs a **group at a time**:
every item of the schedule over all 256 threads before the next starts,
which is what a barrier promises. A spec with none of these lines emits the
same WGSL as before, byte for byte (the GK6 test holds it).

**Measured, RTX 3050 through wgpu-native under rnxc, 2026-10-27:**

| kernel | verdict | note |
|---|---|---|
| each group of 4,096 reversed through a stage | verified at the visible shape and the derived hidden one (2,925, last group partial) | 0.0041 ms on the GPU clock |
| a kernel reading shared memory no stage wrote | mismatch at element 1 | **passed the visible shape before the kernel zeroed its own memory** |
| a reduce, the sum of each group | verified | |
| softmax of 16 rows of 256 | verified; the device's `exp` within **0.47 billionths** of the CPU's at band 0 | without the max: 0.93 billionths, verified at the default band |
| tiled product, 32 x 64 times 64 x 48, hidden 16 x 80 times 80 x 32 | verified | 0.0110 ms on the GPU clock |
| the plain loop, same product | verified | 0.0174 ms |
| one tile only | mismatch at element 1 | |

**Three defects found on the way, one of them older than this rung.**

- **wgpu-native did not zero workgroup memory.** WGSL promises it. A
  kernel with no stage read the previous kernel's values on the 3050 and
  passed the visible shape; only the hidden shape caught it. The kernel now
  zeroes its shared arrays itself before the schedule, so every runtime means
  what the interpreter means. The guard assertion runs the filling kernel
  first, then the one that reads without a stage.
- **The browser runner wrote at address 0 since KP1.** The wasm's
  marshalling heap was a static 8 KiB buffer that answered 0 when full, and
  the page never checked. A puzzle with more than 8 KiB of data put its
  inputs and its output at address 0, one over the other. One-input puzzles
  passed by luck; puzzle 2, with two inputs, read `b` where `a` was owed and
  would have refused its own reference in a browser. KP2's spot checks
  (puzzles 5 and 8) never touched it.
  The heap is now a 64 KiB arena after the module's image plus pages it grows
  itself (never pages a page claimed: `stz-music.js` grows a region above the
  module and relies on that), and the page refuses a failed allocation. All
  twelve puzzles were then run in the pane: every reference verified, every
  mistake named as on the desktop.
- **"impossible" under contention.** The System's checker runs four learner
  programs side by side, each measuring its floors while the others had the
  device. A floor read in that slow state made puzzle 12's SAXPY "impossible"
  in 2 of 8 self-proofs. GK3 already re-measured the compute peak before a
  refusal by compute; the checker now folds a fresh round of the bus floors
  in (twice at most, the faster reading kept) before any refusal from a real
  dispatch. 0 of 8 after. The judge on fabricated numbers is unchanged.

**The puzzles**, chapter five ("the group's memory") and chapter six ("the
roofline") of the course, each with facts, reference, starter, promise
`verified`, two right and three wrong programs, and tasks in en, fr, ar, ha
(the last three marked provisional) ending with what the GPU did differently
from a loop:

| puzzle | reference | the mistakes, as both runners name them |
|---|---|---|
| kp-09 each group reversed | `stage { @t[@l] = @a }`, `@c = @t[255 - @l]` | no stage: mismatch at 1; the whole vector reversed: mismatch at 1 |
| kp-10 tiled product | two stages per turn, `accumulate`, `@c = @acc` | one tile: mismatch at 1; b's tile along the wrong axis: mismatch at 1; the plain loop is the second right answer |
| kp-11 softmax per row | `reduce m max`, `reduce s sum`, divide | forgets to divide: mismatch at 1; divides by `@s[@l]`: mismatch at 2; without the max is right here |
| kp-12 SAXPY under the roofs | `@c = alpha * @a + @b` | forgets alpha: mismatch at 2; alpha on both: mismatch at 2 |

A puzzle may now declare its hidden shape whole (`hidden-elements`,
`hidden-scalar-NAME`, `hidden-input-length-NAME`; the hidden inputs are the
same recipes at those lengths, reversed): a matrix's hidden shape is another
matrix, not a reversed tail. `VerifySpecWith` takes `:hidden`, and the
bridge a twelfth argument for the hidden shape's own scalars. A `band` fact
sets the compare's allowance, and a `mod7` recipe joins the five.

**The roofline (puzzle 12).** GK3's copy and peak kernels moved to
`gpu_wgsl.zig`, so `stz.wasm` carries them (`stz_gpu_roof_wgsl`,
`stz_gpu_roof_number`) and a browser measures its own adapter's roofs with
the same texts. The desktop face's `Roofline()` times the learner's kernel on
4,194,304 elements filled on the device (no list crosses) with the floor's
own instrument, the best dispatch and sync on the wall clock; the page times
batches of ten dispatches per submission, divided by ten, for the roofs and
the kernel alike. One dispatch timed with its wait read SAXPY at 174% of the
copy roof in the browser; the wait resolves late by a millisecond or more.
Bytes and operations are the essential ones, each input read once and the
output written once, so a kernel that rereads memory shows a smaller share.

| runner, adapter | SAXPY | SAXPY with 64 extra reads | SAXPY again |
|---|---|---|---|
| desktop face, RTX 3050 | 0.53 ms, 1.04 of the copy roof | 0.97 ms, 0.57 | 0.53 ms, 1.05 |
| browser page, Intel iGPU | 0.93 ms, 97% of 55.9 GB/s | 2.75 ms, 28% of 64.5 GB/s | 1.03 ms, 99% of 49.3 GB/s |

Both read "the bandwidth roof is the lower one" (0.17 operations per byte).
SAXPY at or a little over the copy roof is within the floor's own noise:
the copy floor is itself a best-of on the same wall clock.

**Edge proof: 26/26** in the desktop app's browser pane on the Intel iGPU,
eight cases, three new (`shared-reverse`, `reduce`, `tiled-matmul`): the wasm
emits byte-identical WGSL and the browser's results equal the 3050's exactly.

**Guard:** `base/test/gpu/gpu_shared_narrated.haro`, 58 assertions, run
under `rnxc` from the vehicle, two minutes, most of it the System's checker
proving four exercises by running 20 programs. The power source read AC
(Windows battery status 2) at 23:41.

**PERCEPTGATE — delegated, not met.** Asked to work puzzle 10, the author,
Mansour Ayouni, answered *"do it by yourself and continue"* (2026-10-28). So
the agent worked it in the desktop app's browser pane on the Intel iGPU, by
real clicks and keystrokes, as a learner would, at 00:52:

| step | what was typed or pressed | verdict |
|---|---|---|
| 1 | Run, on the untouched starter | waiting for your implementation, with the body-line hint |
| 2 | the "one tile only" mistake button | mismatch at element 1, with its note |
| 3 | a first attempt reading `b`'s tile across, `@tb[@lx * 16 + j]` | mismatch at element 1 (2.0 ms) |
| 4 | the fix, `@tb[j * 16 + @lx]`, the whole description retyped | **verified** (7.8 ms, 878,598 operations in the reference) |

That is an instrument's reading by the author's choice, not a person's
perception, and the perception rule refuses DONE on instrumental evidence
alone. **KP3 is BUILT, worked end to end by the agent, unperceived by a
person.** It becomes DONE when a person works a puzzle of 9 to 12 and says
what the page did.

## GK5 STATUS — shipped 2026-10-28: f16 weights on the device, measured; kept beside f32, off by default

**What the device asks for now.** `gpu.zig` requests `shader-f16` when the
adapter offers it, beside the timestamps; a device that refuses is asked
again without f16, then without the second clock. Subgroups are noted,
never requested. Measured under `rnxc` through wgpu-native 29.0.1.1:

| adapter | shader-f16 | subgroups | timestamps |
|---|---|---|---|
| NVIDIA GeForce RTX 3050 6GB Laptop GPU | offered, granted | not offered | granted |
| Intel(R) Graphics (gen-12lp) | offered, granted | not offered | granted |

Both grant it, so there is no routing fact for the calibration store.

**The template.** `gpu_ops.mmSourceW(v, bias, wf16)`: with `wf16` the
module opens with `enable f16;`, B (the weights) is `array<f16>` and each
read is widened, `f32(b[...])`; the accumulation stays f32. `mmSource` is
`mmSourceW(..., false)` and its text is byte-identical to before (a Zig
test holds every variant to that). The neural DLL builds its own device
from the same `gpu.zig`, so the request reaches the backbone too.

**The kernels, A B A B** (`StzEngineGpuFoundryMatmulF16`: the same A and
the same values of B, f32 and f16 alternated four times, best of 7 per
turn, on both clocks; both results against an f64 product):

| shape (130 tokens) | variant | f32 GPU ms | f16 GPU ms | f32 / f16 | error f32 | error f16 |
|---|---|---|---|---|---|---|
| 130 x 384 x 384 | generic | 0.203 | 0.202 | 1.004 | 1.3e-6 | 3.3e-4 |
| 130 x 384 x 1536 | generic | 0.486 | 0.477 | 1.020 | 1.4e-6 | 3.5e-4 |
| 130 x 1536 x 384 | generic | 0.507 | 0.495 | 1.023 | 5.3e-6 | 6.8e-4 |
| 130 x 384 x 384 | reg4 | 0.0563 | 0.0529 | 1.064 | 1.3e-6 | 3.3e-4 |
| 130 x 384 x 1536 | reg4 | 0.163 | 0.159 | 1.026 | 1.4e-6 | 3.5e-4 |
| 130 x 1536 x 384 | reg4 | 0.213 | 0.208 | 1.025 | 5.3e-6 | 6.8e-4 |

Errors are absolute, against outputs up to 1.8-3.6 in size. On the Intel
iGPU, reg4 at 130 x 384 x 1536: 1.87 ms against 1.84, 1.02 on the GPU
clock and 0.98 on the wall.

**The backbone** (MiniLM, `neural_backbone_set_weights_f16`, residency
keyed by the weight AND its type so both copies live side by side):

- the weight matrices bound per forward: **42,467,328 bytes in f32,
  21,233,664 in f16**, exactly half;
- agreement, against the CPU forward with the backbone's gate pushed out of
  reach: at 158 tokens one minus the cosine is 8.49e-5 (f32) and 8.48e-5
  (f16); at 68 tokens 1.73e-4 and 1.74e-4. f16 is as close to the CPU as f32
  is; the two GPU paths differ by **2.3e-7** and **1.5e-7**, and by at most
  1.1e-4 in any coordinate of the unit vector;
- the forward, reg4 winners, six turns with the order alternated
  (f32 / f16): 1.007, 1.008, 1.077, 1.045, 1.000, 1.030. **About 2% for
  f16, never slower.** The control, the CPU forward timed before and after
  each turn, drifted from 79 to 44 ms over the same minutes, so only the
  paired ratio means anything; on the generic kernels the ratios scatter
  0.90-1.35 with the same drift.

**The reading.** At 130 tokens the weights are reused by every row tile
of A and the matmuls are not waiting on the bytes, so halving them buys
2-6% per kernel and about 2% per forward. What f16 buys is VRAM: half the
resident weights, which is what decides whether a larger encoder fits on a
6 GB card. **f16 accumulation did not earn its question** and is not
built. The f16 path stays beside the f32 one, **off by default**; nothing
that ships changes unless asked.

**Found on the way.** `StzEngineNeuralEmbed` is routed to the resident
backbone above the gate's token count, so a "CPU reference" taken through
it at 130 tokens is the GPU's own output: the first measurement read
`1 - cos(cpu, f32) = 0` and the control "CPU forward" sped up with the reg4
table. The guard and the probe push the gate out of reach for the CPU half.
The vehicle had no model: the MiniLM file was copied in and its digest,
recorded by another desk in `_wti_pub`'s `SHA256SUMS`, was checked against
the copy (`sha256sum -c`: OK) before being written beside it.

**Guard:** `base/test/gpu/gpu_f16_narrated.haro`, **22/22 under `rnxc`**,
1.5 s, bands about ten times the measured differences. **Not run:**
`base/test/neural/neural_backbone_narrated.ring` reads `nPass` bare in its
`chk()`, which Rule A refuses; its migration is the neural desk's. The f16
guard's backbone scene covers the default f32 path's agreement with the CPU.

## GK4 STATUS — closed 2026-10-28: the fusible epilogue, counted, timed, and REMOVED; tanh and the dispatch count stay

**What was built and measured** (commit `92831a80c`, kept in history so the
number can be re-earned): `stz_gpu_wgsl_epilogue` turned a one-value
KernelMaker spec into a matmul store's epilogue, `gpu_ops` applied it after
the bias in every variant's store (f32 or f16 weights), and the resident
backbone could apply GELU in the up-projection's store instead of a GELU
pass. The spec says what the backbone's GELU kernel says, which needed
`tanh` in the grammar:

    in x
    out y
    body { @y = 0.5 * @x * (1 + tanh(0.7978845608 * @x * (1 + 0.044715 * @x * @x))) }

**Measured on MiniLM, RTX 3050, reg4 winners, under `rnxc`, 2026-10-28:**

| measure | GELU as its own pass | GELU in the store |
|---|---|---|
| dispatches per forward (a count) | **62** | **56** |
| embedding, 1 - cos between the two | — | 0 to nine places, at 158 and 68 tokens |
| forward, twelve turns, order alternated | | fused faster in 7 of 12; unfused / fused from 0.969 to 1.079, median about 1.01 |

The control, the CPU forward timed before and after each turn, moved by up
to 60% inside a turn. The count confirms one dispatch fewer per layer; the
clock does not confirm a gain: 7 of 12 is what chance gives, and six GELU
passes over 130 x 1,536 elements are about a hundred microseconds of an
8 ms forward. **By the charge's rule the fused form is removed** and the
number recorded here. It is not kept because it is elegant.

**The other two targets, refused by structure, not by measurement:**

- **add_ln** is LayerNorm over a whole row of 384, while a matmul tile
  holds 16 columns (64 in reg4): no store of one tile sees the row's mean
  and variance. Only its residual add could ride the store, and the add is
  already inside the LayerNorm kernel, so the count would not move.
- **softmax's third dispatch** scales by the reciprocal of a total that
  depends on every workgroup's partial sum; there is no matmul before it
  to carry an epilogue, and it cannot fold into its own exponential pass
  without a second pass over the whole input. It stays three dispatches.

**What stays.** `tanh` in the grammar's functions, in the transpiler and
the interpreter (`std.math.tanh`; a Zig test holds the two to WGSL's
meaning), and `neural_backbone_dispatches()` with its Ring binding
`StzEngineNeuralBackboneDispatches`, a count of the last forward's
dispatches that is immune to ambient load. The f16 guard asserts it: 62.

**The reading, for whoever proposes the next fusion here.** The backbone
is at the point GK2c named: after the register-blocked matmuls, no single
pass is a large share of the forward, so a fusion that removes one pass per
layer moves the forward by about the clock's noise on this machine. A
fusion worth keeping would have to remove a pass that is a large share,
and on MiniLM at 130 tokens none is.

## GK1 FOLLOW-UP — 2026-10-28: an unmeasured class between measured ones is interpolated, not sent to the flat line

**What was wrong.** `gpu_calibration_shaped_narrated` failed under `rnxc` on
every run in KP3's gate: its off-class hidden shape, 64 wide by 2,000 rows,
measured **1.7-1.9x faster on the GPU** and was routed to the CPU. The flat
line is one number on n*d; when the 16-wide column of the grid never
crossed, it went beyond the whole ladder and every unmeasured class went to
the CPU, though the shape sits between a 16-wide column losing at 0.3-0.8
and a 256-wide one winning at 3.4-9.3. GK1 had already measured that the
crossover moves 4x with the width; the fallback was still one-dimensional.

**What the route does now** (`gpu.zig`, `bracketedLog2`): a measured class
decides as before; an UNMEASURED class first looks for a bracket -- its own
width column interpolated to its corpus size, else the nearest measured
widths below and above it, each read at its corpus size -- and decides by
the log-log interpolated ratio against the 1.3 margin. It never
extrapolates: without a bracket the flat line decides, as before. The
authority order holds: with the flat line set explicitly, only explicit
classes take part. For the grid in question the estimate is about 1.6;
measured, 1.7-1.9.

**Measured under `rnxc`, RTX 3050:** `gpu_calibration_shaped_narrated`
**40/40 three runs in a row** (the off-class shape predicted GPU, measured
GPU at 2.40 and 1.94, marginal at 1.15 once, which the guard allows);
`gpu_seams` 17, `gpu_calibration` 10, `gpu_lifecycle` 62, `gpu_ops` 37,
`gpu_f16` 23. A Zig test holds the route to the interpolation, the losing
column, and both sides of the flat line beyond the ladder.

## GT0 STATUS — shipped 2026-10-28: the random-kernel fuzz, and the four defects its first run found

**What it is.** `engine/src/gpu_fuzz.zig` generates descriptions from the
grammar in six kinds (a map; a map under a guard; neighbour reads over
longer inputs; a bounded sum; shared arrays with stages and reductions; the
tiles loop, 2-D and 1-D), runs each through BOTH readers' admission, on the
device, and through the interpreter, and counts. Case `index` of run `seed`
is the same description on every machine (`StzEngineGpuFuzzCase`), so a
defect is reproduced from two numbers. Guard: `gpu_fuzz_narrated.haro`, 23
assertions.

**The exactness discipline**, which is what makes a disagreement mean a
defect: inputs, scalars and literals are eighths of small magnitude, so
`+ - *`, floor, round, fract, sign, step, min, max, clamp, abs, mix with a
dyadic weight and `%` or `/` by a power of two round NOWHERE; a description
built only of those must agree bit for bit. An inexact operation (sin, exp,
log, pow, a general division ...) takes exact arguments and never feeds a
discontinuous function, a guard or an index. Stage indices are permutations
of the thread index, so no two threads write one slot.

**The four defects of the first run** (all in `gpu_wgsl.zig`, every other
guard green before it):

| defect | how it showed | fixed by |
|---|---|---|
| `inverseSqrt` | names are folded to lower case and the whitelist held WGSL's camel case: the transpiler refused every `inversesqrt` the interpreter admitted, and a match would have emitted a name WGSL lacks | the lookup ignores case and emits the whitelist's spelling (the material language shares the fix) |
| a guard's parenthesis | `@i < n and (A or B)` reached WGSL; the interpreter refused it, "missing ')'" | in a guard a parenthesis holds a condition |
| untyped literals | a call made only of literals, `ceil(0.5)`, is abstract outside a constant expression and the device refused the kernel; and `3 / 4` was **integer division on the device, 0 where the grammar means 0.75**: a silent wrong answer, -0.475 where the interpreter said -0.042 | every literal is written `f32`: `0.5f`, `4f` |
| `and` beside `or` | naga accepts `a && b \|\| c`; Chrome 152 refuses it, "mixing '&&' and '\|\|' requires parenthesis": one guard ran on the desktop and failed in a browser | both readers refuse it, naming the parentheses, as WGSL does |

And one stale test found on the way: `fragment transpile` had expected the
sRGB-space form since C4 (`f96f03093`, 2026-08-12) moved shading to linear
light. The code was right; the assertion now reads the linear form.

**Measured on the RTX 3050, mains power, under `rnxc`:**

| measure | value |
|---|---|
| seeds 1 to 7 and 11, 120 + 1,800 + 300 kernels | every one admitted by both readers, compiled, and agreeing after the fixes |
| the guard's seed, 300 kernels | 222 exact (bit for bit), 78 inexact; 281,557 elements compared, 15,357 left unwritten by a guard and checked so |
| the inexact band | 1e-5 of the value; the worst difference 0.10 of it |
| the control: one ' + ' made ' - ' in each kernel's store | seed 11: 144 of 158 caught; the guard's seed: 156 of 171. Each of the 14 escapes on seed 11 was read: a guard that writes nothing, a single element whose flipped term is 0, or a term that is zero everywhere (the fractional part of an integer). None could change an answer |
| time | the guard 3.2 s when the driver has seen its kernels, 57 s the first time on a machine (300 kernels compiled once into the driver's cache) |

**The other gates after the literal change**, under `rnxc`: grammar 43
(one pinned line updated to the typed form), shared 58, spec reference 34,
verify 36, declarative 20, puzzle 95, material maker 35 (the Ring++
worktree's copy); Zig 18 of 18; the edge proof 26 of 26 in Chrome on the
Intel adapter, the fixture regenerated.

**Not run, and why:** `gg5_material_language.ring` and main's copy of
`material_maker_narrated.ring` stop at load under `rnxc` (a top-level name
read bare, Rule A); they are the graphics desk's. The material language's
literals are still copied untyped, so `ceil(0.5)` in a material is the same
abstract expression; the fuzz does not generate materials, so this is
named for the graphics desk, not measured.

**What the fuzz does not cover yet:** the material language; a general
division feeding a discontinuous function (excluded by design); a race (the
generator never writes one; GZ0's sanitizer is the instrument for it).

## GZ0 STATUS — shipped 2026-10-28: the interpreter as a sanitizer; a race is a verdict

**What the grammar already makes unwritable**, so the sanitizer does not
look for it: a barrier some threads skip (every barrier stands outside any
branch, and the tiles count is refused unless it is the same for every
thread), and a stage reading the array it writes (refused, "the threads
would race"). The guard holds both by their refusals and checks that no
barrier of the tiled product's kernel sits inside the guard's branch.

**What remains, and what the sanitizer names** with the description's line,
the threads, the group and the slot (`gpu_wgsl.zig`, `stz_gpu_spec_sanitize`,
the same interpreter, watching):

| defect | the device does | measured on the RTX 3050 under `rnxc` |
|---|---|---|
| race: two threads of one stage write one slot | keeps any one of the writes | 900 races injected by the fuzz: the sanitizer named **900**; comparing values showed **383** -- 517 came back verified |
| dropped: a stage writes past its array | drops the write | the checker says verified; the sanitizer names it |
| past: a read past a shared array | reads 0 | the checker says verified; the sanitizer names it |
| unwritten: a read of a slot no stage wrote | reads the zero the kernel filled | the checker says verified; the sanitizer names it. A `max` or `min` reduce over such a slot counts its zero and is named; a `sum` adds nothing and is not |

And the other way: 900 generated kernels without a race, sanitized as the
fuzz runs them, gave **no false race**; 72 of them carried a quieter defect
that the device ran without a word.

**Where it shows.** `stzKernelMaker.SanitizeOn(bindings)` returns one
sentence per defect kind. A puzzle's `Grade` and `GradeOnCpu` name a race
BEFORE anything runs: `race at line L`, because the device may keep either
write and no comparison of values can stand for it. `Sanitize(kernel)` gives
the sentences, and the browser runner shows them under the verdict, in the
same words, through `stz.wasm`. Puzzle 9 gained two mistakes, a race and an
array too short; its no-stage mistake already showed the unwritten read.

**Gates, under `rnxc`:** sanitizer 25 (new), fuzz 23, grammar 43, spec
reference 34, declarative 20, verify 36, shared 60 (two new cases), puzzle
95; Zig 22. The puzzle page in Chrome: the race mistake reads "race at line
4", the short array and the no-stage mistakes keep their mismatch verdicts
with the sanitizer's sentences under them, and the reference is verified
with nothing said.

## GC0 STATUS — measured 2026-10-28: the distance to cuBLAS is about 2.4x in f32, and the tensor cores are a second, larger distance

**The instrument.** `base/test/gpu/gc0/gc0_cublas.py` times NVIDIA's cuBLAS
through ctypes on CUDA events (the GPU's clock), warm, best of 7, in three
modes: strict f32 on the CUDA cores (`cublasSgemm`, the fair comparison),
TF32 tensor-core math, and f16 inputs with f32 accumulation on the tensor
cores (`cublasGemmEx`, the hardware's ceiling). Sixteen sampled entries of
every product are checked against an f64 sum. It runs from a separate venv
(`D:\GitHub\_bench_cublas`, the author's ruling of 2026-10-28: a benchmark
tool, never a dependency; `nvidia-cublas-cu12` 12.6.4.1 and
`nvidia-cuda-runtime-cu12` 12.6.77, 435 MB). Our side is
`gc0/gc0_ours.haro` (under `rnxc` at the time): the foundry runs tile16, tile8, reg2 and
reg4 under the checker, on the GPU clock, best of 7.

**Measured on the RTX 3050 Laptop GPU, driver 561.00, mains power,
alternated cuBLAS, ours, cuBLAS, ours; each cell the better of the two
turns:**

| shape m x k x n | ours (reg4) ms | GFLOP/s | cuBLAS f32 ms | GFLOP/s | ours / f32 | cuBLAS TF32 ms | cuBLAS f16 ms | ours / f16 |
|---|---|---|---|---|---|---|---|---|
| 130 x 384 x 384 | 0.0604 | 635 | 0.0399 | 960 | 1.51 | 0.0399 | 0.0174 | 3.5 |
| 130 x 384 x 1536 | 0.1645 | 932 | 0.0655 | 2340 | 2.51 | 0.0492 | 0.0379 | 4.3 |
| 130 x 1536 x 384 | 0.2138 | 717 | 0.0901 | 1702 | 2.37 | 0.0612 | 0.0266 | 8.0 |
| 256 x 256 x 256 | 0.0402 | 835 | 0.0244 | 1378 | 1.65 | 0.0113 | 0.0092 | 4.4 |
| 512 x 512 x 512 | 0.2115 | 1269 | 0.0840 | 3197 | 2.52 | 0.0737 | 0.0625 | 3.4 |
| 1024 x 1024 x 1024 | 1.4328 | 1499 | 0.5742 | 3740 | 2.50 | 0.3377 | 0.1905 | 7.5 |
| 2048 x 2048 x 2048 | 12.6161 | 1362 | 5.4272 | 3166 | 2.32 | 3.5973 | 1.6394 | 7.7 |
| 4096 x 4096 x 4096 | 95.5687 | 1438 | 32.1055 | 4281 | 2.98 | 16.2714 | 9.4198 | 10.1 |

Our side moved by at most 4% between turns. **cuBLAS moved by up to 45% on
the small shapes** (8% to 45% up to 1024, 0% and 3% at 2048 and 4096), so its small
rows are its better turn and the ratios there are the honest LOWER bound of
the distance. Every cuBLAS product matched the f64 samples (f32 within
7e-7, TF32 and f16 within 6e-5).

**What the table says:**

1. **In f32, on the same CUDA cores, we are 1.5x to 3.0x slower, about
   2.4x in the middle.** That distance is the kernel, not WebGPU: cuBLAS
   reaches 51% of the measured f32 peak at 4096, reg4 reaches 17%. Larger
   register tiles, vectorized loads and double-buffered shared tiles are
   what separate them, and all of them are expressible in WGSL. This is
   the closable part, and it belongs to a foundry rung (GK2d below).
2. **The tensor cores are a second distance**: TF32 is a further 1.0x to
   2.2x over cuBLAS f32, f16 a further 1.3x to 3.4x. WebGPU has no way to
   ask for them. Only GV0 (Vulkan with cooperative matrices) can.
3. **GV0's kill line is not met**: the route is not within 2x of cuBLAS on
   Softanza's shapes (1.5x, 2.5x and 2.4x on MiniLM's three). So GV0 stays
   open, for the Principal to decide, and the order is GK2d first: it
   closes the part of the distance that needs no second backend.

**A measurement defect found on the way, fixed** (`gpu.zig`): a dispatch
over the TDR limit of 32,768 workgroups per submit is split into chunks,
and every chunk wrote its timestamps into the same two slots, so the GPU
clock read the LAST chunk alone. tile8 at 4096^3 (eight chunks) read 75 ms
where the wall clock said 600, and won the foundry's race at that shape.
The first chunk now writes the start and the last the end. Held by a scene
of `gpu_verify_narrated.haro` (39): the 1024^3 tile16 product forced into
eight chunks reads 7.5 ms against 6.4 ms in one submit, where the old
clock would have read about 0.8.

## GK2d STATUS — shipped 2026-10-28: three new matmul variants; at 1024 and above the distance to cuBLAS is less than half what GC0 measured

**What reg4 did that cost it**, read after GC0's table: each thread owned
four ADJACENT columns, so its B loads were strided across the warp and its
shared-memory reads collided in the banks. The new generator
(`mmStridedSourceP` in `gpu_ops.zig`) gives a thread rows `lid.y + 16 i`
and columns `lid.x + 16 j`, stores the A tile transposed with one float of
padding, stages by the linear thread index, and unrolls the K loop with
named scalars. Three variants, each under the foundry's checker:

| variant | per thread | tile | K step | workgroup memory |
|---|---|---|---|---|
| reg4s | 4 x 4, strided | 64 x 64 | 16 | 8.1 KB |
| reg8 | 8 x 8, strided | 128 x 128 | 8 | 8.0 KB |
| reg8p | reg8, the next K tile prefetched into registers while the current one is multiplied | 128 x 128 | 8 | 8.0 KB |

The broken sibling keeps its index 4, because guards select it by its bit.
The new variants sit after it, and `mmIsReal` replaces every "below
MM_REAL" test: the table, the foundry's default mask, its winner, and the
f16 path. `stzGpu.FoundryMatmulWith` now walks the variants by name.

**Measured on the RTX 3050 under `rnxc`, alternated cuBLAS, ours, cuBLAS,
ours; each cell the better turn:**

| shape | reg4 | reg4s | reg8 | reg8p | best | cuBLAS f32 | best / cuBLAS | GC0's reg4 / cuBLAS |
|---|---|---|---|---|---|---|---|---|
| 130 x 384 x 384 | 0.0622 | 0.0477 | 0.1011 | 0.0986 | reg4s | 0.0459 | 1.04 | 1.51 |
| 130 x 384 x 1536 | 0.1640 | 0.1515 | 0.1826 | 0.1749 | reg4s | 0.0686 | 2.21 | 2.51 |
| 130 x 1536 x 384 | 0.2128 | 0.2073 | 0.4212 | 0.4007 | reg4s | 0.0685 | 3.03 | 2.37 |
| 256 x 256 x 256 | 0.0401 | 0.0334 | 0.0701 | 0.0685 | reg4s | 0.0245 | 1.36 | 1.65 |
| 512 x 512 x 512 | 0.2123 | 0.1942 | 0.1556 | 0.1501 | reg8p | 0.0818 | 1.84 | 2.52 |
| 1024 x 1024 x 1024 | 1.3957 | 1.1994 | 1.0046 | 0.9634 | reg8p | 0.5938 | 1.62 | 2.50 |
| 2048 x 2048 x 2048 | 10.2933 | 11.4203 | 7.1495 | 5.6038 | reg8p | 5.3760 | 1.04 | 2.32 |
| 4096 x 4096 x 4096 | 94.0087 | 87.7663 | 55.7064 | 53.7447 | reg8p | 34.5610 | 1.56 | 2.98 |

(milliseconds on the GPU clock.) **The done-when is met**: at 1024, 2048
and 4096 the excess over cuBLAS fell from 1.50, 1.32 and 1.98 to 0.62, 0.04
and 0.56. reg8p beat reg8 in all 16 pairs (eight shapes, two turns), by 2%
to 5% where neither moved and by more at 2048, so it stays. On the third
MiniLM shape our time improved 3% while cuBLAS's best turn ran 24% faster
than in GC0; that ratio is cuBLAS's variance, not a loss. On MiniLM's
130-row shapes reg4s wins by 3% to 23%; reg8's 128-row tiles leave too few
workgroups there (two row tiles for 130 rows). The 130 x 1536 x 384 shape
has only 18 workgroups of 64 x 64 for a k of 1,536: the gap that remains
there is SPLIT-K's to close, which needs a second pass (WGSL has no float
atomics) and is named GK2e.

**The backbone, held by witnesses, not by agreement alone.** Each new
variant forced into the neural DLL's table compiled one kernel and
dispatched 36 matrix products per forward, with the bias fused, in f32 and
with f16 weights. The embeddings were identical to nine digits across
reg4, reg4s, reg8 and reg8p: every variant sums k in the same order, so
each rounds the same. 1 - cos to the CPU forward stayed 1.73e-4 (f32) and
1.74e-4 (f16) at 68 tokens. On this machine the foundry stored reg4s for
130 x 384 x 384 and 130 x 384 x 1536, and reg4 for 130 x 1536 x 384,
where the two are within 3%.

**A dead assertion found and fixed**: `gpu_foundry_matmul_narrated.haro`
read the broken variant's verdict at slot 28 since GK3 moved `F_BASE` to
10. Slot 28 belongs to a masked variant and was always 0, so "the checker
REFUSED it" held whatever the checker said. It reads slot 30 now, which
also reads 0, for the right reason.

**Gates, under `rnxc`:** ops 37, foundry 27, verify 39, f16 23, lifecycle
62, seams 17, calibration shaped 40. The matmul foundry guard passes every
assertion through scene 4, with six variants verified in five cells and
six dispatched through the op, each equal to the generic. Its scene 5
stops at `StzNeuralVariantsSync`, as before: the Ring++ worktree lacks it,
and main's `stzNeuralModel` is not Rule-A clean. Zig: ops 8, foundry 1,
gpu 4, fuzz 22.

## GK2e STATUS — measured 2026-10-28: split-K is right and pays only where k is deep; kept as a capability, NOT wired into the backbone

**What was built.** Split-K's two passes (`gpu_ops.zig`): the first is
reg4s's generator in a split mode (`mmStridedSourceX`): workgroup g takes
tile g % tiles and slice g / tiles of k, and stores its partial product in
a workspace. With the switch off, the text of reg4s, reg8 and reg8p stays
byte for byte the same; their twelve forms were hashed before and after.
The second pass sums the S partials IN SLICE ORDER and adds the bias once,
so the result does not depend on which workgroup finished first. The
checker judges one kernel, so the foundry runs the pair itself
(`stz_gpu_foundry_matmul_splitk`). The generic kernel is the reference at
a visible and a hidden shape, within the foundry's band. The pair and a
single-pass rival are timed alternately on both clocks, the pair as ONE
span (`verify.timedPair`: the first pass writes the start, the second the
end). The checker's judge rules on the pair's time.

**Measured on the RTX 3050 under `rnxc`, S = 4 unless named, against
reg4s (GPU clock):**

| shape | reg4s ms | split-K ms | rival / split |
|---|---|---|---|
| 130 x 1536 x 384 (MiniLM's down-projection) | 0.209 to 0.275 | 0.173 to 0.237 | 1.16 to 1.21 (S = 2: 1.13; S = 6: 1.21; S = 8: 1.19) |
| 256 x 1536 x 384 | 0.320 | 0.215 | 1.48 to 1.49 |
| 130 x 3072 x 768 (a BERT-base-sized down-projection) | 0.63 | 0.59 to 0.65 | 0.97 to 1.07 |
| 130 x 384 x 1536 | 0.151 to 0.152 | 0.177 to 0.214 | 0.70 to 0.86 |
| 130 x 384 x 384 | 0.052 to 0.061 | 0.064 to 0.071 | 0.80 to 0.94 |

Every pair agreed with the generic at both shapes (largest difference
0.0011 against a band of 0.03 at k = 1,536), and the judge accepted every
time.

**Why it is not in the backbone.** At 130 tokens it saves about 0.036 ms
on one of the three products, six times per forward: about 0.2 ms of a
forward near 8 ms, roughly 2.5%. GK4 measured that this machine's forward
clock cannot confirm a change of that size: a control moved 60% inside a
turn. Wiring it in would need a workspace in the residency, a split form
of the f16 weights, and a two-pass dispatch in `mmBias`. That is code the
clock cannot vouch for, so by GK4's rule it is not added. The capability
and its instrument stay, because the table is clear about where split-K
pays: deep k with few output tiles, 1.48x at 256 tokens.

**What would change the decision**: a consumer whose deep products have
few output tiles (long sequences on a narrow model, which 256 x 1536 x 384
stands for), or a forward clock that can see 2%. The latter is the
per-pass GPU timing the backbone does not keep yet.

**Where the remaining distance to cuBLAS is, on MiniLM's shapes**: 130 rows
in 64-row tiles compute 192 rows, 32% of them padding, and reg4s's 64 x 64
tile tops out near 1 TFLOP/s (it does 1.0 at 256^3). cuBLAS's 2.2 TFLOP/s
there needs a tile that wastes fewer rows, and more work per thread. That
is a variant, named here and not opened: 32-row tiles with 8 columns per
thread.

**Gates, under `rnxc`:** the matmul foundry guard's new scene 3b (4)
passes, and all earlier scenes pass. Its scene 5 stops on
`StzNeuralVariantsSync` as before. ops 37, foundry 27, verify 39, f16 23,
lifecycle 62. Zig: ops 8, foundry 1, verify 25, gpu 4, fuzz 22.

## GK2f STATUS — measured and REFUSED 2026-10-28: narrow tiles do not close MiniLM's gap; padding was not the cause

**The hypothesis GK2e named**: 130 rows in 64-row tiles compute 192 rows, a
third of them padding, so narrower tiles would close the gap to cuBLAS on
MiniLM's shapes. Three variants from GK2d's strided generator tested it,
each under the foundry's checker, all three verified at every shape:

| variant | per thread | tile | rows computed for 130 |
|---|---|---|---|
| r2x8 (the one named) | 2 x 8 | 32 x 128 | 160 |
| r2x4 | 2 x 4 | 32 x 64 | 160 |
| r1x8 | 1 x 8 | 16 x 128 | 144 |

**Measured on the RTX 3050 under `rnxc`, GPU clock, ms:**

| shape | reg4s (incumbent) | r2x8 | r2x4 | r1x8 |
|---|---|---|---|---|
| 130 x 384 x 384 | 0.0475 | 0.0558 | 0.0597 | 0.0862 |
| 130 x 384 x 1536 | 0.1515 | 0.1479 | 0.1631 | 0.2403 |
| 130 x 1536 x 384 | 0.2076 | 0.2454 | 0.2349 | 0.3570 |
| 256 x 256 x 256 | 0.0334 | 0.0394 | 0.0416 | 0.0589 |

Alternated duels, four turns each: r2x8 beat reg4s at 130 x 384 x 1536 in
4 of 4, by about 2% (0.148 against 0.151), and lost at 130 x 384 x 384 in
4 of 4, by about 17%. r2x4 and r1x8 won nowhere.

**Verdict**: the foundry crowns a variant at a margin of 1.3, and the
narrow family's best result is 1.02 over the incumbent. **All three are
removed**; the code is the GK2e commit's. Fewer padded rows also mean each
staged column of B serves fewer rows, and on this GPU the lost reuse costs
more than the padding saved. **What remains between reg4s and cuBLAS on
MiniLM's shapes is the kernel's own rate** (reg4s tops out near 1 TFLOP/s;
cuBLAS reaches 2.2 on the down-projection), not its tiling of 130 rows.

**The same duels re-checked GK2d's reg8p** after one run showed plain reg8
ahead at 1024 and 2048: reg8p won 3 of 4 at 1024, and 4 of 4 at 2048 and
4096. The reversal was that run's noise, and reg8p stays.

**Gates after the revert, under `rnxc`:** the matmul foundry guard has no
failure before its scene 5 (six variants); ops 37. Every existing kernel
text was hashed before and after the variants were added: 33 forms,
byte-identical.

## GL0 STATUS — first admission landed 2026-10-28: the conditional value, `when(condition, a, b)`

GL0 grows the language one admission at a time. Each admission comes with
a puzzle, a list of refusals and the two readers agreeing, under the fuzz
and the sanitizer from the day it lands. **The first is the choice between
two values**, chosen first because the later admissions (bounded loops,
integer types, atomics) all need a condition that can stand inside an
expression.

**What it is.** `when(c, t, f)` stands wherever a value may, nested if
need be. The transpiler writes WGSL's `select((f), (t), (c))`, whose FALSE
value comes first. The order is written once, in the rewriter. The
interpreter compiles two jumps around the values, so it computes only the
value it keeps. Neither value has a side effect, so the answer is the
device's. The sanitizer watches only the reads the answer depends on: a
read the device makes and throws away is not a defect.

**The shape of a condition, read once.** Both readers run one routine
over a condition's source text before either compiles it (`condShape`
in `gpu_wgsl.zig`). A condition is comparisons between two values, joined
by and / or and grouped by parentheses. A comparison is not a number, and
a number is not a condition. That closed four holes the guard line had had
since KP0. `guard { @a }`, `guard { @i < n and @a }`, `max(@a < 0, 1) > 0`
and `(@i < n) * 2 > 0` were admitted by both readers and failed on the
device in naga's words (WGSL types a comparison as bool). A comparison
inside a body's brackets is now named as one by the interpreter too, where
it used to say "missing ')'".

**The fuzz writes it.** `when` is one of the exact forms. Its condition is
built from exact values only, so a last-ulp difference can never pick the
other value. A new control, **SWAP** (mask bit 8), exchanges the two
values of the first `select` in each kernel's store, which is the mistake
WGSL's order invites.

**Measured on the RTX 3050 under `rnxc`**, seed 20261028, 300 kernels:

| run | result |
|---|---|
| plain | 45 of 300 hold a `when`; 300 agree (219 exactly); no split, no compile failure |
| SWAP | 32 kernels swapped, 28 caught; the 4 escapes were read and none can change an answer: a guard that writes nothing, a `when` multiplied by tanh(0), and two whose values are one text |

**The puzzle**: kp-13, *two prices*, in a new chapter, *the branch*. The
first `t` units cost 1 and each unit past `t` costs 2. It has three right
answers: the `when`, a form with no branch (`@a + max(@a - t, 0)`), and
the boundary on the other side. It has four named mistakes: the two prices
swapped, the base forgotten, a number as the condition, and a comparison
used as 0 or 1. The task is in en, fr, ar and ha; the fr, ar and ha texts
are provisional translations, like the others. The browser runner on the
Intel iGPU's WebGPU gave the same seven verdicts as the desktop. **No
person has worked it yet.**

**Gates, under `rnxc` on the RTX 3050:** when 34, grammar 43, fuzz 23,
sanitizer 25, shared 60, puzzles 95 (with seven chapters now), spec
reference 34, verify 39, ops 37; Zig 24 (two GL0 tests). **One flake,
named and not fixed**: on the first gate run, kp-06's ProveItself refused
its right answer `01-the-blur.ring` once. Graded in one process, the same
text was verified every time. Five later ProveItself runs were clean, and
the failing run's output was not captured. ProveItself runs up to four
graders side by side on one device, which is the likely cause:
KP-PROVE-FLAKE, open then; closed 2026-11-15 (see KP-PROVE-FLAKE STATUS).

**What is left of GL0**, in order: integer and vector types (and with
them, a type a comparison can have, which replaces the shape check with a
typed one), a general bounded loop, atomics (they need integers), 3-D
grids. One admission per commit.

## GL0 STATUS — second admission landed 2026-10-28: whole numbers, and a typed pair of readers

**What it is.** A value is an f32, an i32 or a truth value. A declaration
names the type (`in a int`, `scalar k int`, `out c int`). A whole number
without a decimal point, and the counting names (`@i`, `n`, `@l`, `@g`, a
sum's variable ...), take the type of the value they meet. Meeting none,
they are f32, which keeps every earlier description's meaning. An int and
a float meet only through `int(...)` or `float(...)`. Buffers stay f32, so
an int crosses exactly up to 2^24 and is exact over its whole range inside.

**How.** Both readers were rebuilt as typed recursive descents, one
construct for each of the other's. The interpreter retypes the ops an
untyped number wrote once its partner is known. The rewriter writes
placeholder bytes and settles them, and keeps the source's spacing so WGSL
reads the precedence again by itself. Its stack is 32-bit slots read as each
op's type. **Byte-identity check**: the transpiler's WGSL, the interpreter's
admissions and its static operation counts were dumped for 18,000 generated
kernels before the change and after it, and they are identical.

**Two device defects found, both closed in the transpiler:**

| found | what the device did | what the transpiler does now |
|---|---|---|
| probing the edges | the RTX 3050 (wgpu-native 29) took an i32 `%` as UNSIGNED: `-7 % 4` was 1, `(2 * 2147483647) % 100000` was 67294; `/`, wrapping and comparisons were WGSL's | never writes WGSL's `%` for an int: `stz_rem(a, b)`, `a - (a / b) * b`, 0 for a zero divisor |
| the int fuzz, first run | a `sum` in a GUARD had its loop written inside the guard's `if`, after the guard read it: every such kernel was refused since KP0 (16 of 300) | the guard's sums go in a prelude of their own, before its `if` |

**And one meaning measured, not assumed**: `int()` past the range is
2,147,483,520 (the largest f32 below 2^31), and of NaN -2,147,483,648, on
the device. The interpreter follows. WGSL leaves NaN to the device, so
another adapter may differ, and the checker would then name it.

**The fuzz's int kind** (kind 6, mask bit 9, so a mask written before GL0
asks for the six kinds it always meant). It covers wrapping products,
division and remainder by any value (zero included), conversions from float
inputs, int neighbours, int sums and int `when`s. **Measured on the RTX 3050,
seed 20261028**: 300 int kernels, every one compiled, all 300 agree bit for
bit. The control caught 100 of 124 mutants; of ten escapes read, nine cannot
change an answer and one was a condition the data never reached. The six
float kinds, rewritten by the new readers: 300 agree, 219 exactly, as
before.

**The puzzle**: kp-14, *roll the dice*, in a new chapter, *whole numbers*.
One step of a classic generator, `(seed x 1664525 + 1013904223) % 1000`. In
floats it is wrong from element 1, because 1,013,904,223 becomes
1,013,904,192. There are three right answers (one keeps only the last
digits, `(@a * 525 + 223) % 1000`) and four named mistakes. The browser
runner on the Intel iGPU's WebGPU gave the desktop's seven verdicts, and
puzzles 6, 10, 11 and 13 still verify there. **No person has worked it.**

**Changed on the way**: a vector-only name (`dot`) is refused by the
transpiler too (it used to pass it to WGSL to fail there). The face reads a
description through the interpreter before looking up bindings, so a
refused one is refused in the interpreter's words. The fuzz logs naga's
first error with each compile failure.

**Gates, under `rnxc` on the RTX 3050:** int 37, when 34, grammar 43,
fuzz 23, sanitizer 25, shared 60, puzzles 95 (eight chapters), spec
reference 34, verify 39, ops 37, foundry 27, f16 23, lifecycle 62; Zig 26.

**What is left of GL0**, in order: vector types, a general bounded loop,
atomics (they need ints in a real i32 buffer, which this rung does not
add), and 3-D grids.

## GL0 STATUS — third admission landed 2026-10-28: vectors, as values inside a kernel

**What it is.** `vec2`, `vec3`, `vec4` of f32, built from numbers (or a
vector and numbers, or one number spread), read by component (`.x`, any
order of `x y z w`), combined component by component with a number spread
across them, given to every float function component by component, and
reduced by `dot`, `length`, `distance`; `normalize`, `cross`, `reflect` and
`when` give vectors back. **Inputs and outputs stay numbers.** A vector input
or output needs interleaved buffers, which changes buffer sizes in the
checker, the fuzz, the face and the browser runner; that plumbing belongs
with the real i32 buffers atomics need, so it is the next rung's.

**How.** One shared decision, `planCall`, says what a call means once its
arguments' types are known. Both readers consult it after parsing, so they
refuse in the same words; each parses, writes and computes on its own. The
interpreter keeps a vecN in N consecutive slots. Arithmetic and float
functions become one `vmap` op carrying the f32 op, the width and which
operands are spread. Every component goes through `applyF`, the one
definition the scalar ops now use too. **Byte-identity check repeated**: the
18,000-kernel corpus is identical after vectors as well.

**Measured on the RTX 3050 under `rnxc`, seed 20261028:**

| run | result |
|---|---|
| the fuzz's vector kind (kind 7, mask bit 10) | 300 generated, none refused by both readers, no split, no compile failure; 300 agree, 199 exactly, the worst inexact at 0.024 of the band |
| its control | 157 of 173 mutants caught |
| five hand-written kernels (length, swizzles, cross/reflect/mix/when/floor, normalize/distance, max/clamp/smoothstep) | all verified, the exact ones at maxdiff 0 |

The generator had one defect of its own, caught by the refused-by-both count
before any device ran: asked for a vec4, it sometimes wrote a swizzled vec3.

**Not a vector difference, found on the way**: `dot(sin(v), w)` misses the
checker's default band (0.000001) by 0.000002, and so does its scalar twin
`sin(x) * w.x + ...`, with no vector in it. It is the device's `sin`, as before
GL0.

**The puzzle**: kp-15, *light on a surface*, in a new chapter, *the vector*.
Lambert's law, `max(dot(normalize(n), normalize(sun)), 0)`, with the normal
as three inputs and the sun as three scalars. (They were `lx ly lz` until
the guard said those are the tile's names.) Three right answers and four
named mistakes; the verdicts (elements 8 and 1) were worked out by hand from
the data recipes before the first run. The band is 0.00001, for the square
roots. The browser runner on the Intel iGPU gave the same eight verdicts.
**No person has worked it.**

**Gates, under `rnxc` on the RTX 3050:** vec 36, int 37, when 34, grammar 43,
fuzz 23, sanitizer 25, shared 60, puzzles 95 (nine chapters), spec reference
34, verify 39, ops 37, foundry 27, f16 23, lifecycle 62; Zig 28.

**What is left of GL0**, in order: typed buffers (vector inputs and outputs,
real i32 buffers), then atomics on them, a general bounded loop, and 3-D
grids.

## GL0 STATUS — fourth admission landed 2026-10-28: buffers of vectors, in and out

**What it is.** `in p vec3` and `out q vec2`: a buffer of N floats per
element, packed. `@p` is the element's vector and `@p[k]` a neighbour's (a
zero vector outside), and a vecN output's body gives a vecN. The rung as
named had a second half, real i32 buffers. It was **re-scoped on the way, and
here is why**: values reach the engine from Ring as numbers, so an i32 input
buffer would only move the f32-to-i32 conversion from the kernel to the
upload, and add a converting copy wherever a float buffer met an int kernel.
The buffer that does need to be i32 is atomics' output, `atomic<i32>`, which
the engine creates itself. So it lands with atomics.

**The width is the engine's to read.** `stz_gpu_spec_in_width(k)` and
`stz_gpu_spec_out_width()` (and `SpecInWidth`/`SpecOutWidth` in Ring,
`InputWidth`/`OutputWidth` on the maker) give every host the engine's own
reading of the declarations. Each host then sizes the output n·W floats with
its NaN margin and keeps one mask byte per element: the checker
(`gpu_verify.zig`, whose masked comparison names elements), the fuzz, the
face (`VerifySpecWith`, `RunQWith`, `ApplyOnQ`, `ApplyQ` chains, `UploadQ` of
rows, `EvaluateOn`), the puzzle grader and the browser runner. The browser
runner also refuses a learner whose declared widths differ from the task's,
since one layout of the data serves both sides.

**Byte-identity check**: the 18,000-kernel corpus is identical after the
change (the store and the neighbour helper are now written by one function
each, which give the old text for one float per element).

**Measured on the RTX 3050 under `rnxc`, seed 20261028:**

| run | result |
|---|---|
| the fuzz's typed-buffer kind (kind 8, mask bit 11: a number input, one or two vector inputs of widths 2 to 4, longer for neighbours; a vector or number output; a guard now and then) | 300 generated, 300 agree (267 exactly); 22,687 elements a guard left unwritten checked so; nothing stored past the region |
| its control | 170 of 211 caught; of eight escapes read, seven cannot change an answer (guards that are always false, a mutated index feeding a component the swizzle drops, a `+` in the `when` branch never chosen) |
| the six float kinds and the vector kind | unchanged: 219 and 199 exactly, as before |

**Found on the way, both fixed:**
- the puzzle's data builder appended each row as `_a_ + [ _r_ ]`, which in
  Ring nests the row one level too deep; the interpreter then read pairs past
  a buffer half as long and **crashed the process**. The rows are fixed, the
  interpreter's own-element read is now bounded by the input's length (a
  short input reads 0, never past its end), and the face refuses an input
  that is not a whole number of elements, in words;
- the generator's first guard for this kind wrote `@i < n and A or B`, which
  both readers rightly refuse; it is parenthesised.

**The puzzle**: kp-16, *turn the points*, in the vector chapter: a buffer of
`vec2`s in and out, turned by the angle whose cosine is 0.6. There are three
right answers (the formula, two dots, the point plus its quarter turn) and
four named mistakes. The browser runner on the Intel iGPU gave the same
eight verdicts, loaded a mistake from its Ring file, and still verified
puzzles 6, 10 and 15 and named element 4001 for kp-05's missing guard. **No
person has worked it.**

**A regression of the ints rung, found by this rung's wider gate**: since
a9dbb6ddf the typed readers answered a stray character (`@a * 2 ; 1`) with
"unexpected ';' after the expression", where the transpiler used to say
"character ';' is not part of the elementwise language". The ints rung did not
run `gpu_declarative_narrated`, which asserts the old words. Both readers now
name a foreign character again.

**Gates, under `rnxc` on the RTX 3050:** buffers 33, vec 36, int 37, when 34,
grammar 43, fuzz 23, sanitizer 25, shared 60, puzzles 95, spec reference 34,
verify 39, ops 37, foundry 27, f16 23, lifecycle 62, seams 17, batch 13,
declarative 20; Zig 30 plus 33 in the checker.

**What is left of GL0**, in order: atomics (with the engine-made
`atomic<i32>` output buffer), a general bounded loop, 3-D grids.

## GL0 STATUS — fifth admission landed 2026-10-28: atomics, counters many threads write

**What it is.** `out h atomic SIZE` (a literal, 1 to 65,536) is SIZE i32
counters in an engine-made `array<atomic<i32>>`, the real i32 buffer the
typed-buffer rung deferred to here. The body is `@h[index] += value`, `max=`
or `min=`, the value an int. An index outside the counters is dropped, and the
counters start at their operation's identity, which every host fills (the
checker, the fuzz, `RunQWith`, `ApplyOnQ`, `ApplyQ`, the browser runner). Add,
max and min on ints give one answer in any order, so the interpreter's count
is the device's however the threads arrive. In Ring, `ReturnsAtomic(:h, 13)`.
A buffer of counters downloads as ints and refuses to be the next kernel's
float input.

**Found by this rung's fuzz, and decided:**

| found | what happened | now |
|---|---|---|
| 99 of 300 refused by the device, first run | the `stz_rem` helper was emitted only for the value and the guard, not for the index text | the index text is scanned too |
| 6 exact disagreements | an untyped index was f32, as every index before it. `@h[@i % 55]`: the device's float `%` (x - y·trunc(x/y), division approximate) gave 55 for some multiples of 55 and the thread was dropped; and products past 2^24 rounded under fused multiply-add | **an untyped counter index is an int** (ordinary indices keep their f32 default); an int index keeps its own bits in the interpreter |
| 1 refused by the device | `1i / 0i` between literals is a constant expression WGSL folds and refuses | **an int `/` is written `stz_div(a, b)`**, as `%` is `stz_rem`: the dividend for a zero divisor, WGSL's answer, everywhere |

**The control was weak and was replaced.** Flipping a `+` in an atomic
store mostly hit the index and moved a contribution to a dropped bin: 29 of
68 caught. The atomic control now rotates the operation (`atomicAdd` to
`atomicMax` to `atomicMin` to `atomicAdd`, all one length) and catches 257
of 300. Of seven escapes read, none can change an answer: every index was
dropped, or each counter had one contribution, where add and max agree.

**Measured on the RTX 3050 under `rnxc`, seed 20261028:** the atomic kind
(kind 9, mask bit 12; int and float inputs, 1 to 64 counters, indices
in range, wrapped or anywhere, a guard now and then): **300 of 300 agree
bit for bit**. The int kind, its `/` now through `stz_div`: 300 of 300, as
before.

**Found on the way, fixed:** the fuzz's own Zig test sized its reference
`n` floats since the typed-buffer rung, so a vecN case wrote past it
without a failure; it is sized for every output now. And one crash at
process exit inside `wgpu_native`, after a refused `ApplyQ` chain, did not
reproduce in two reruns (named, open: GPU-EXIT-FLAKE).

**The puzzle**: kp-17, *count the votes*, in a new chapter, *the counter*.
4,000 votes for 13 candidates; three right answers and four named mistakes,
the verdicts worked out from the data recipe before the first run (candidates
0, 7, 1, 8, 2, 9, 3, 10 and 4 get 308 votes, the rest 307; one candidate off
first differs at element 5). The browser runner on the Intel iGPU gave the
same verdicts and loaded a mistake from its Ring file. **No person has worked
it.**

**Gates, under `rnxc` on the RTX 3050:** atomic 36, buffers 33, vec 36, int
37, when 34, grammar 43, fuzz 23, sanitizer 25, shared 60, puzzles 95 (ten
chapters), spec reference 34, verify 39, ops 37, foundry 27, f16 23,
lifecycle 62, seams 17, batch 13, declarative 20; Zig 32 (fuzz) and 35
(checker). The 18,000-kernel corpus is byte-identical.

**What is left of GL0**, in order: a general bounded loop, 3-D grids; and
the privatized histogram the task names (shared-memory atomics) when a
puzzle needs it.

## GH0 STATUS — the host contract, landed 2026-11-03 (on the author's word, decisions taken for them)

**Why.** Haro is now cut from Ring and Ring++ and lives in its own
repository. The GPU plane's engine and kernel language were already
independent of both, but its *hosts* were not: the Ring face and the browser
page each derived, for themselves, the numbers a verdict rests on. A host
written in Haro would have copied them a fifth time, and a copy that drifts
is a verdict that differs between hosts.

**What.** `engine/src/gpu_host.zig` is the one definition of the numbers: the
NaN margin (256), the group (256) and the workgroup count, the default band
and repetitions, the params uniform's size, the hidden shape's count (five
sevenths, at least 1, odd above 1) and its data (the tail of each input,
reversed, element by element). Two more answers depend on the compiled
description and are in `gpu_wgsl.zig`: the floats an input must hold and the
floats the output's region holds. All of it is exported to the Ring bridge
and the wasm, `gpu_verify.zig` and `gpu_fuzz.zig` take their margin from it,
and the document for a host's author is `SOFTANZA_GPU_HOST_CONTRACT.md`.

**Duplication found and removed.** The hidden-count rule was written four
times (the face's `Verify`, its `VerifySpecWith`, the puzzle grader, the
page), the margin and the group count in five places, the default band in
four, and the reversed-tail loop in three. The face and grader now ask the
engine for every number and keep one list helper for the tail; the page asks
the wasm for all of it. A source scan in the guard fails if one comes back.

**Proved, not asserted.** `gpu_host_narrated.haro` holds a reference host of
about a hundred and fifty lines, written from the document and calling only
the engine's entry points, none of `stzGpu`, `stzKernelMaker` or
`stzKernelPuzzle`. It reaches **the same verdict word as the face on all 17
cases** from puzzles 5, 6, 10, 13, 14, 15, 16 and 17: the margin
(`write-outside at element 4001`), a stencil, a declared hidden shape, ints,
vectors, vector buffers and atomic counters. The engine's hidden count
equals the old rule for every n from 1 to 6000. The 18,000-kernel WGSL
corpus is untouched (no transpiler change). In the browser on the Intel
iGPU, puzzles 5, 6, 10, 16 and 17 give their verdicts with the page taking
every number from the wasm.

**Decisions taken for the author**, each reversible, recorded in the
contract's section 9: numbers in the engine and buffers in the host (not
dispatch in the engine, which is the platform's); the hidden rule unchanged,
only moved; the face keeps its own list loop, tied to the engine's by the
guard; a version number so a host can refuse an engine that means something
else; the reference host lives in a guard, not in the library.

**Not done, named.** The reference host does not run the sanitizer or time
the kernel, and cannot tell a body's NaN from an unwritten element (the
checker keeps a mask). A Haro host will say whether it wants the mask
exported, and the sanitizer step wrapped; until it asks, they are not.

## GL0 STATUS — sixth admission landed 2026-11-03: the general bounded loop, `iterate`

**What it is.** `iterate(k, from, to, s, init, step[, stop])`: a state that
starts at `init`, becomes `step` on every pass, and is the value when the
loop ends or the stop (read after a pass) holds. A float, an int or a
vector state. `sum` is the special case. **At most 4096 passes**, so every
kernel ends: the trip count is `to - from` wrapping as an i32, clamped to
0 .. 4096; a literal span past it is refused by name. One level, no loop in
a loop. The vocabulary the plan named for GL0 is now complete but for 3-D
grids (a branch at the statement level was never needed: `when` is the
branch of a value, and a loop with a stop is the branch of a repetition).

**Decisions taken** (each reversible): the name `iterate` (not `loop`, a Ring
keyword, nor `fold`, which has no early exit); the state's type is `init`'s,
and an `init` that meets no type is a float (write `int(0)`), the one rule
every untyped number already follows; an untyped bound is an int, as WGSL's
own loop counts, where `sum`'s stay floats (kept, so no existing kernel
moved); the cap is 4096, a measured-later number the document names; a
stop is read after a pass, which is what an escape-time loop wants.

**How.** Shared code (`iterCheck`, `iterStepCheck`) runs the checks on the
text before either reader reads it: the argument count, the two names, a
literal span past the cap, the stop's shape. Then the rewriter writes a
prelude (`var it0`, a clamped trip count, a `for`, an `if (stop) { break; }`)
and the interpreter runs five ops over a frame (the counter, the passes
left, up to four state words) that the `sum` frames share the pool of.
**The 18,000-kernel WGSL corpus is identical** after the change.

**Measured on the RTX 3050 under `rnxc`, seed 20261028:** the fuzz's loop
kind (kind 10, mask bit 13: float, int and vec2 states, literal,
data-dependent, empty and negative bounds, with and without a stop,
wrapping int recurrences) **300 of 300 agree bit for bit**, on the first
run. Its control flips the step's first operator and catches 254 of 300; of
the 46 escapes, twelve were read: seven are loops that run no pass (`to` is
0 or `from > to`), four read a component the flip never reaches, one is a
fibonacci whose alternating signs give the same answer at six passes. A
loop with a data-dependent `break` just before a workgroup barrier (a stage
that stops early, then a reduce) compiles and verifies on the device, which
was the one place the device's compiler could have refused it.

**The puzzle**: kp-18, *round up to a power of two*, in a new chapter, *the
loop*. Three right answers (a stop; thirteen passes with no stop; an int
state) and four named mistakes. The verdicts of the wrong ones were worked
out from the data before the first run (`s > a` is wrong at element 2, a
start at 1 at element 1, eight passes at element 130) and held. **The
checker found my own second right answer wrong**: written check-before, it
must start at 1, not at the half the stop form starts at, and a = 0 gave
0.5. Fixed, and the task and the document now say why the two differ. The
browser on the Intel iGPU gave the desktop's verdicts and loaded a mistake
button. **No person has worked it.**

**Gates, under `rnxc` on the RTX 3050:** loop 42, host 33, atomic 36, buffers
33, vec 36, int 37, when 34, grammar 43, fuzz 23, sanitizer 25, shared 60,
puzzles 95 (eleven chapters), spec reference 34, verify 39, ops 37, foundry
27, f16 23, lifecycle 62, seams 17, batch 13, declarative 20; Zig 36 (fuzz,
which runs the grammar's 34). Wall times ran about 1.7 times the previous
gate run's on guards the loop does not touch: the machine was busier, and
they are not a measurement.

**What is left of GL0**: 3-D grids (landed, the seventh admission, below).

## GL0 STATUS — seventh admission landed 2026-11-03: the 3-D grid, `depth` and `@slice`

**GL0's vocabulary is complete.** `width w` followed by `depth d` makes the
output a stack of `d` slices, each a `width` grid worked in 16 x 16 tiles; a
thread reads `@slice`, and `@row` and `@col` inside its slice; `@i` is its
place in the volume.

**Decisions taken** (each reversible): a **group is a 16 x 16 tile of one
slice**, not an 8 x 8 x 4 block, so `@lx`, `@ly`, the shared arrays and the
tiled product keep their meaning and the host contract does not move (a
dispatch is still `ceil(n / 256)` groups in x, the groups running slice by
slice, so a volume is no new shape for a host); the line is `depth`, the name
`@slice` (`z` and `layer` were refused: a name says what the place IS); the
element count stays `n` and **no height line exists**: a slice holds
`n / depth` elements, and `n` must be whole slices of whole tiles, refused by
name otherwise; depth is a number or a declared scalar, as width is; a depth
of one is the 2-D grid it always was (the corpus is byte-identical, 18,000
kernels, and the tiled product's 2-D path is untouched).

**How.** The transpiler writes `per = p.n / depth`, `tps = per / 256`,
`slc = g / tps`, `gs = g % tps`, then row and col from `gs`, and
`i = slc * per + row * width + col`. The interpreter keeps the slice in the
thread (one global, the depth, read by `threadAt`).

**Measured on the RTX 3050 under `rnxc`, seed 20261028:** the fuzz's grid kind
(kind 11, mask bit 14: literal and scalar width and depth, one to four slices,
eight bodies reading the place, the slice before and after, and a sum over the
depth) **300 of 300 agree bit for bit**, on the first run. Its control reads
the slice stride as the tiles per slice and catches 256 of 300; **the 44
escapes are exactly the 44 volumes of one slice**, where a stride has nothing
to separate (counted, not sampled).

**A device finding, and why it is not a mistake of the puzzle.** The first
version of puzzle 19 told the learner `n / d` is the slice size, and its three
right answers failed the hidden shape on the RTX 3050 while the interpreter
verified them: the device compiles a float division to a multiplication by a
reciprocal, and fused with `@i - n / d` it lands a hair under the element
(1,536 / 3, index 0.99999, which truncates to 0). The checker found it, as it
should. The fix was to give the size as a scalar `p`. A sixth mistake that
showed it was **removed again**: the Intel iGPU in the browser divides
exactly and verified it, and a wrong answer that is wrong on one vendor only
is not a mistake a puzzle can teach. The fact is in KERNELS.md (3.1g and the
choices table) and the guard records the device's verdict without asserting
it.

**The puzzle**: kp-19, *what changed since the slice before*, in a new chapter,
*the volume*: a volume of 4 slices of 32 x 32, a hidden one of 3 slices of
16 x 32, the same cell one slice back. Three right answers and four
mistakes (the row above, a stride of one shape, from the third slice, no depth
line). The verdicts were worked out from the data (`a[0]` is 0, so the first
cells coincide) before the first run, and held on the desktop and on the
Intel iGPU in the browser. **No person has worked it.**

**What is left of GL0**: nothing in the vocabulary. The plan's next rung is
after the charge (below); open items are LOOP-CAP (4096, unmeasured) and
PERCEPTGATE-KP3.

## GB0 STATUS — the scan landed 2026-11-03 (the first op of the library layer)

**What it is.** `StzEngineGpuOpScan(hIn, hOut, n, mode)`: the running total of n
f32s, inclusive or exclusive, entirely on the device (`engine/src/gpu_scan.zig`).
Every group of 256 scans its block in workgroup memory (Hillis-Steele, eight
steps), the block totals are scanned one level up until one group holds them,
and the scanned totals are added back down: `2 * levels - 1` dispatches in ONE
submit, the data never read back. Face: `Scan`, `ScanExclusive`, and the routed
`ScanRouted`, `ScanExclusiveRouted`; `CalibrateScan` stores the line.

**Decisions taken** (each reversible): the exclusive form is the inclusive one
shifted inside the group, so it never subtracts; in and out are distinct
buffers (WebGPU aliasing validation, as every op here); upper levels are always
inclusive; the face is a one-shot over a list, and the RESIDENT use (buffers
already on the device) is what the op is for.

**Criteria, one by one.**
- *A CPU reference*: the sequential scan in the guard, in f64 for the band.
- *A hidden shape*: the exact witnesses run at 1, 255, 256, 257, 65,536, 65,537
  and 1,000,003 elements, which cross every level boundary; whole numbers below
  2^24 make every partial exact, so the device equals the sequential scan **to
  the bit**, inclusive and exclusive. Where partials round the measured error
  is 2.0e-7 (inclusive and exclusive alike, 100,000 elements; the band is 1e-5),
  and the shift is exact at every position inside a block.
- *A roof fraction*: 16,000,000 floats scan in **2.6 ms**, ten to a sync. A
  scale pass over the same 128 MB (read plus write, the minimum) takes 1.2 ms
  (107 GB/s), so the scan reaches 0.46 of it on the minimum bytes, **0.92 on the
  bytes it really moves**: the offsets pass reads and writes every element
  again, so the scan moves twice the minimum. It sits at the bandwidth roof
  for its design.
- *A route*: through the face (upload, one submit, download) the loop wins
  below about 10,000 elements (0.35 against 0.33 ms) and the device wins by 1.3
  from 50,000 on: ratios 0.21 at 1,000, 0.67 at 5,000, 1.13 at 20,000, 1.49 at
  50,000, 1.62 at 200,000, 2.02 at 1,000,000. The face is bound by marshalling
  (a million floats: 5 ms up, 1 ms scanning, 11 ms down). `CalibrateScan` stores
  the line per adapter with the control rung every route here keeps.

**Open, named and not built (GB0-SCAN-V2).** A reduce-then-scan variant moves
three vectors of n instead of four: reduce the blocks, scan the totals, then one
pass that reads, scans and adds the offset in one go. About a quarter fewer
bytes, so about 2.0 ms where this one takes 2.6. It is a foundry variant, to be
kept only if it wins by the clock; the kill line is the usual one.

**The puzzle**: kp-20, *the running total of a group*, in a new chapter, *the
scan*: the slow answer (every thread adds its prefix) and the doubling answer
(eight steps, `pow(2, s)`, a second array). Four mistakes (leaves out itself, does
not start over, seven steps, reads what it writes); the verdicts were worked out
from the data before the first run and held on the desktop and on the Intel
iGPU in the browser. **No person has worked it.**

**What this opens**: sort (radix passes are scans), selection by threshold,
stream compaction and segmented reductions all stand on this op. Each is a rung
of its own.

## GB0 STATUS — stream compaction landed 2026-11-03 (the second op of the library layer)

**What it is.** `StzEngineGpuOpCompact(hIn, hMask, hOut, n)` keeps `in[i]` where
`mask[i]` is not 0; `StzEngineGpuOpCompactWhere(hIn, hOut, n, cmp, threshold)`
keeps it where `in[i] cmp threshold` holds (gt ge lt le eq ne). The kept
elements land packed at the front of `out`, in order, and the kept count comes
back (`engine/src/gpu_compact.zig`). Three steps in ONE batch: flags, an
exclusive scan of the flags (the op above: each kept element's scan value is
its place), and a scatter that also writes the count. `2 + (2 * levels - 1)`
dispatches; the count's read is the second queue submit.

**Decisions taken** (each reversible): the scan is reused as it stands, split
into plan, record and free so that compaction scans INSIDE its own batch
(the plan's buffers are freed after the batch, not before: the lesson the fft
op already paid for); the output is written only up to the count (a sentinel
past it survives, guarded); the mask is a device buffer so a kernel can make
it; **n is limited to 16,777,216 and refused by name above it (TOO_LARGE):
the scan and the counts are f32, exact only below 2^24**; a NaN mask entry is
not 0 and keeps its element, a NaN value passes only `ne`; the face is a
one-shot over lists, and the RESIDENT use is what the op is for.

**Criteria, one by one.**
- *A CPU reference*: the plain loop, in the guard, list against list to the bit.
- *A hidden shape*: exact at 1, 255, 256, 257, 65,537 and 1,000,003 elements
  (every scan level), both extremes (everything kept, nothing kept), all six
  comparisons over 100,000 whole numbers with ties, and the mask form with a
  mask made apart from the values.
- *A roof fraction*: 16,000,000 floats resident take **6.3 ms**, 5.2 scale
  passes over the same vector. **The first version took 20.4 ms** (17 scale
  passes): it made the two 64 MB vectors, and zeroed them, on every call. The
  suspicion was the allocation, the scratch is now kept between calls
  (`CompactRelease` gives it back), and the clock agreed: 3.2 times faster, no
  other change. What remains is the bandwidth: the flags, the scan, a scatter
  that reads three vectors, and the count's read.
- *A route*: through the face the loop wins below about 10,000 elements and the
  device by 1.3 from 20,000 on (ratios 0.19, 0.61, 1.35, 2.41, 3.42, 4.50 at 1k,
  5k, 20k, 50k, 200k, 1M): a selection is a compare and an append per element
  in the loop, so the device's margin is wider than the scan's. `CalibrateCompact`
  stores the line per adapter; `CompactWhereRouted` follows it.

**One thing found in my own guard.** The scene that checks "one queue submit"
said 2, not 1: the batch, and the count's read, which is its own submit. The
assertion was wrong and the op was right; it now says what is true.

**The puzzle**: kp-21, *pack the large ones*, in the scan chapter: stream
compaction inside a group, by RANK (the scan of puzzle 20 of 1s and 0s), with a
kernel's one limitation made the lesson: it writes only its own place, so the
slot LOOKS FOR its element rather than the element pushing itself. Two right
answers (an inclusive rank read as `l + 1`, an exclusive rank read as `l`), four
mistakes (masks and leaves holes, a rank one too high, at least 5, reads what
it writes). The verdicts were worked out from the data first; **my first guess
for one of them was wrong because I had the data wrong** (`mod13` is
`(i * 7) % 13`, not `i % 13`), and the checker's answer, element 6, was
right: the 5 joins the kept values after 7 8 9 10 11. I corrected the data
description in this guard and in the kp-19 and kp-20 guards. Desktop and the
Intel iGPU in the browser agree on all six answers. **No person has worked it.**

**What this opens**: radix sort is a scan of bit flags per pass; segmented
reductions are a scan with a reset. Each is a rung of its own.

## GB0 STATUS — the radix sort landed 2026-11-03 (the third op of the library layer)

**What it is.** `StzEngineGpuOpSort(hIn, hOut, n, desc)`, `OpSortPairs(hKeys,
hVals, hOutKeys, hOutVals, n, desc)` and `OpArgSort(hKeys, hOutIdx, n, desc)`
(`engine/src/gpu_sort.zig`): a STABLE least-significant-digit radix sort of f32
keys, four bits a digit, eight passes, all in ONE submit and nothing read back.
The key first becomes an unsigned integer that orders like the float (every bit
flipped for a negative, the sign bit for a positive; descending flips them all
once more) and is turned back at the end. A pass: every group of 256 sorts its
keys by the digit in shared memory (four stable one-bit splits, each a scan)
and counts the digits; a scan of the 16 x blocks table, digit-major, says where
each group's run of each digit lands in the whole output; a scatter puts every
key there. `2 + 8 * (2 + (2 * levels - 1))` dispatches for a table of
16 * blocks entries. Face: `Sort`, `SortDescending`, `SortPairs`, `ArgSort`
(1-based places), `SortRouted`, `CalibrateSort`.

**Decisions taken** (each reversible): four bits a pass, not eight (a group can
sort 256 keys by four one-bit splits in shared memory with the scan it already
has; an eight-bit digit would need a stable 256-bin rank no WebGPU primitive
gives); the sort is keys, key-value or arg through ONE set of kernels (a mode in
the uniform, two 4-byte stand-ins bound where the values would go, never
touched); the scan, the table and the ping-pong vectors are the scan's and the
scratch's (kept between calls, `SortRelease` gives the seven back); n is limited
to 16,777,216 and refused by name above it (TOO_LARGE): the table counts are
f32; the order is that of the transformed bits, so **-0 sorts before +0, a
positive NaN after +inf, a negative NaN before -inf**, and the guard does not
claim otherwise.

**Criteria, one by one.**
- *A reference*: none was needed, which is the point. The guard proves a sort by
  what a sort IS: the keys come out in order, the values come out as a
  permutation of 0 .. n - 1 (each exactly once), each value sits beside ITS OWN
  key, and equal keys keep their values in increasing order. Those four together
  say the output is a stable sort of the input, whatever the tree. It holds at 1,
  2, 255, 256, 257, 4,096, 4,352, 65,537 and 1,000,003 elements, ascending and
  descending, and the argsort likewise; 100,000 floats from 1e-8 to 1e10 with
  negatives also equal Ring's own sort of the same f32 values, element for
  element, and 1,000,000 floats resident do too.
- *A roof fraction*: 1,000,000 floats sort in **4 to 6 ms** resident (two runs,
  4.1 and 6.0: other desks were using the machine), 170 to 240 million keys a
  second, against 246 to 272 ms for Ring's own sort of the same list. The first
  version was correct on every property on its first run and was not tuned.
- *A route*: through the face the device wins by 1.3 from 20,000 on (ratios 0.08,
  0.58, 2.0, 3.3, 5.1, 6.3 at 1k, 5k, 20k, 50k, 200k, 1M). The face is bound by
  moving the list. `CalibrateSort` stores the line per adapter; `SortRouted`
  follows it.

**One trap, avoided on purpose.** The face's route calls Ring's own `sort`, and
inside the class a bare `sort(...)` would resolve to the class's new `Sort`
method (Ring is case-insensitive), sending the CPU side of the measurement to the
GPU. It calls `ring_sort`, the escape the house keeps for exactly this.

**One thing found in my own guard.** The first resident check compared the
device's f32-rounded output to a sort of the unrounded doubles and failed; the
op was right. It now sorts the downloaded f32 values, as the fractional scene
already did.

**The puzzle**: kp-22, *sort a group*, in the scan chapter: sorting by RANK, the
count of numbers that go before mine, with a tie-break, the sequel of puzzle 21.
Two right answers (ties in the order they sit, ties the other way), four
mistakes (ties share a rank, ranks by the larger, counts itself, reads what it
writes). The verdicts were worked out from the data first: the first group holds
twenty 0s, so two of the mistakes coincide with the answer through slot 19 and
differ first at element 21. Desktop and the Intel iGPU agree on all six. The task
says why the library's `Sort` does not do this: 65,536 comparisons a group grow
with the square, and eight passes of counting grow with the size. **No person
has worked it.**

**What this opens**: segmented reductions (a scan with a reset), top-k by
selection, and a sorted index for the semantic and vector search. Each is a rung
of its own.

## GB0 STATUS — segmented scan and segmented reduction landed 2026-11-03 (the fourth op of the library layer)

**What it is.** A flags buffer cuts a vector into SEGMENTS: a nonzero flag at `i`
starts a segment there, and element 0 always starts one (a leading orphan
segment would have nothing to be). `StzEngineGpuOpSegScan(hIn, hFlags, hOut, n,
op)` gives every element the operator (0 sum, 1 max, 2 min) over its segment up
to itself; `OpSegReduce(...)` gives one number per segment, packed, and the
count (`engine/src/gpu_segscan.zig`). Face: `SegmentedScan`, `SegmentedReduce`,
`SegmentedReduceRouted`, `CalibrateSegmentedReduce`.

**How.** The scan of gpu_scan.zig carries PAIRS: `(f1, v1) + (f2, v2) = (f1 or
f2, if f2 then v2 else v1 op v2)`, which is associative, so the three phases
apply in the same shape and the same `2 * levels - 1` dispatches in ONE submit.
A block writes each element's value and its CARRIED flag (is there a start at or
before it in this block?); an element with no start before it takes the scanned
total of the blocks before it, one that has a start already holds its whole
segment. The reduction is the scan plus the compaction of gpu_compact.zig: the
last element of each segment (the one before a flag, and element n - 1) holds its
total, so a mask of segment ends keeps exactly those. It is two submits and the
count's read.

**Decisions taken** (each reversible): one scan with an operator in the uniform,
not three kernels; the flags are a buffer of numbers (nonzero starts a segment),
not offsets, so the same flags a kernel or a comparison made are the input; the
reduction's output buffer holds n numbers (the worst case is a segment each) and
only the first `nseg` are written; the carried flags, the scan and the ends mask
are SCRATCH kept between calls (`SegScanRelease`), as compaction's is, because
that was the whole cost there; the reduction is limited to 16,777,216 elements
(the compaction's counts are f32), the scan alone is not; a sum adds in the fixed
tree, so it is exact on whole numbers below 2^24 and within f32 rounding
otherwise, while a max and a min are exact always.

**Criteria, one by one.**
- *A CPU reference*: the plain loop, in the guard, element for element and
  segment for segment, for all three operators at 1, 2, 255, 256, 257, 4,096,
  65,537 and 1,000,003 elements (the reduction at 1, 255, 257, 65,537 and
  1,000,003, up to 30,928 segments), with no flag at all (the plain scan's own
  answer, to the bit), with a flag on every element (the input comes back), and
  with a flag on element 0 left off.
- *A band where partials round*: 1.7e-7 (100,000 fractional elements).
- *A roof fraction*: 16,000,000 floats in **4.2 ms**, 1.5 times the plain scan's
  2.75 ms: it moves two vectors more (the flags in, the carried flags out).
- *A route*: through the face the loop wins below about 15,000 elements and the
  device from 20,000 on by 1.3 (ratios 0.10, 0.41, 1.31, 2.27, 2.74, 3.03 at 1k,
  5k, 20k, 50k, 200k, 1M, with segments of 64). `CalibrateSegmentedReduce` stores
  the line per adapter and `SegmentedReduceRouted` follows it.

**One thing found in my own op.** A reduction asked for more than 2^24 elements
answered BAD_ARG, not TOO_LARGE, because the buffer-size checks ran before the
limit: the guard's own refusal scene caught it. The limit is now a parameter of
the shared check and runs first, as it does in the compaction and the sort.

**The puzzle**: kp-23, *a running total that starts over*, in the scan chapter:
every element learns a SEGMENT NUMBER (the count of starts up to itself, the
scan of puzzle 20 on 1s and 0s) and totals the elements at or before it that
share it. Two right answers (the count up to and including itself; the count
strictly before, with the element's own start added back in the comparison),
four mistakes (forgets the resets, compares the marks and not the segment
numbers, a start joins the segment before, reads what it writes). The verdicts
were worked out from the data first: `a[0]` is 0, so the first reset's mistakes
all differ first at element 6 or 7. Desktop and the Intel iGPU in the browser
agree on all six. **No person has worked it.**

**What this opens**: a CSR sparse-dense product is a segmented reduction of the
row-wise products (the segments are the rows, the flags are the row starts),
which is the next op the graph and neural desks want; top-k by selection per
row is a segmented sort. Each is a rung of its own.

## GB0 STATUS — the CSR sparse-dense product landed 2026-11-05 (the fifth and last op of the library layer)

**What it is.** `StzEngineGpuOpSpmv(hRowPtr, hCols, hVals, hX, hY, nRows, nNnz,
variant)`: y = A x with A in CSR form (`engine/src/gpu_spmv.zig`); `OpSpmm(...,
k)` is Y = A X for a dense matrix of k columns. The offsets and columns are f32
whole numbers like every buffer of the plane, so nnz is limited to 16,777,216
and refused by name above it. Face: `Spmv`, `SpmvWith`, `Spmm`, `SpmvRouted`,
`CalibrateSpmv`.

**Two kernels, because the shape decides.** SCALAR: one thread per output
element walking its row (no waste on a short row; the dense-matrix form, its k
threads of a row being neighbours). VECTOR: one workgroup per row, its 256
threads striding the row and a tree adding the partials (right for a long row).
The variant is the caller's, or chosen by the mean row length against
`AUTO_VECTOR_MIN`, **48**. Measured at 1,000,000 entries on the RTX 3050: the
scalar kernel wins at 2 to 16 entries a row, the two tie or trade places at 32
(0.75 against 0.74 ms in one run, 1.3 against 2.5 in a loaded one) and the vector
kernel wins by about 2x from 64, so the threshold sits between the last tie and
the first clear win. **A first guess of 32 was right to the measurement and
wrong to the assertion**: my "within 1.5x of the faster kernel at every row
length" failed at 32, exactly where the kernels trade places, so the guard now
asserts only away from the crossover and prints the zone as not asserted.

**Decisions taken** (each reversible): the CSR is NOT validated (reading the
offsets back would cost more than the product); the face checks the one thing it
sees cheaply, that the offsets start at 0 and end at the number of entries; the
dense-matrix form shares the scalar kernel, k = 1 being the vector product; x is
not size-checked (its length is not an argument); no scratch is needed, so there
is none, and the product is ONE dispatch in ONE submit.

**Criteria, one by one.**
- *A CPU reference*: the plain loop, in the guard, to the bit, for both kernels
  and auto, on rows of 1, 2, 5, 16, 31, 32, 100 and 300 entries (500 rows each),
  600 rows with every fifth empty, a few huge rows among tiny ones, a single row
  of 5,000, a single entry and 257 rows of 1; the dense-matrix form at k = 1, 2, 3
  and 8; where the sums round, 2.9e-7 (scalar) and 1.3e-7 (vector).
- *A hidden shape*: every matrix above is a different shape; the CSR's row
  lengths are the shape.
- *A roof fraction*: 1,000,000 entries in 0.15 to 0.27 ms for the vector kernel
  on long rows, which is about 12 MB of values, columns and gathered x in 0.2 ms.
  **The scalar kernel is 0.16 to 0.26 ms at rows of 2 to 4 entries and 0.7 to 1.7
  ms at 8 to 64**: its reads are strided by the row length, a thread's neighbour
  starting a whole row away, so each read is a cache line to itself. That is the
  open item below.
- *A route*: through the list face (upload the matrix, one dispatch, download)
  the loop wins for tiny matrices and the device from about 500 to 2,000 rows of
  16 entries, 3 to 4.5 times from 20,000 (two runs; the line is stored at 2,000).

**One thing the machine taught.** A route measured on a loaded machine is
refused by the control rung (the first rung, measured again at the end, moved by
more than 2x) and stores nothing: that is the control working. A guard that FAILS
whenever another desk holds the GPU is a flaky guard, so this guard counts a
confounded measurement as a named SKIP ("the machine was too loaded for a stable
measurement; run again on a quiet machine"), prints the skipped count in its
total, and does not call it a pass. The earlier route scenes (scan, compaction,
sort, segmented reduction) failed in that case (the scan's did, once, in a loaded
full gate, and compaction's did in a later one) and were brought to the same
convention on 2026-11-06: each guard's total now ends "N skipped", the skip path
was proved by forcing it in a throwaway copy (44 passed, 0 failed, 1 skipped), and
the four guards pass with the counts they had before (49, 57, 58, 80) and 0 skipped.

**The puzzle**: kp-24, *a sparse matrix times a vector*, in the scan chapter: the
fixed-width (ELL) form, 8 entries a row, the value times the x its COLUMN names,
which is the gather that costs sparse work its bandwidth. Two right answers (a
loop over the 8, a loop over the entry numbers) and four mistakes (the values and
columns swapped, a row stride of 7, a ninth entry that is the next row's first,
no gather). Two corrections to my own first version: the device checker refuses an
input shorter than n ("an input may be longer than n, never shorter") and my x had
8 entries for 512 rows; and with x a ramp, x[c] = c, so swapping the values and the
columns changed nothing on the visible shape. The data are now a ramp for the
values, `mod7` for the columns and `mod13` for x: all different, so the gather is
real. A third trap came from the knowledge graph (one edge per node pair: two
inputs on the same recipe is two edges to one node). Desktop and the Intel iGPU in
the browser agree on all six. **No person has worked it.**

**Open, named and BUILT 2026-11-23 (GB0-SPMV-V2, the first half; see its status
section below).** Rows of 8 to 64 entries are the worst zone for both kernels. A variant with several threads per row (2, 4, 8, 16
neighbours sharing a row, their partials added by a short tree) would make the
reads of a row one run; and a power-law matrix (a few huge rows among many tiny
ones) wants a balanced form, the segmented scan of the previous op over the
products being the obvious one. Each is a foundry variant, kept only if the
clock agrees.

**GB0's five ops are in**: the scan, stream compaction, the radix sort, the
segmented scan and reduction, and the sparse-dense product, each with a CPU
reference, shapes, a measured roof fraction and a stored route.

## GT3 STATUS — the long run, shortened: a soak guard, a lost device reported and recovered, and two defects found (2026-11-06)

**What ran, and what did not.** The row asks for an hour of a backbone forward and the checker. What was run is
`gpu_soak_narrated.ring`: a loop over six compute modules (convolution, scan, compaction, sort, segmented
reduction, sparse product) and the checker that closes and reopens the device every tenth round, for `SOAK_SECONDS`
seconds (default 60; one 10-minute run, 2,650 rounds and 265 closings, was made by hand), then an engine-alone
phase with no Ring lists in the loop, then three simulated device losses. **No backbone forward was in the loop, and
no run lasted an hour.** The row is therefore met in its two conditions at minutes scale, not at the scale it names.

**Flat, measured.** Live buffers, compiled kernels and process memory held across the runs: the live-buffer count
after the first round (1 of 1, the FFT twiddle table kept on purpose) was the count after every later round and
after every reopening; the compile count did not move; the engine-alone phase grew the resident set by 5 MB over
40 s against a 32 MB bound. The whole-process resident set DOES step up while Ring lists are built and dropped (the
Ring heap, not the engine), which is why the bound is on the engine-alone phase and the loop's own is a loose
quarter-mean bound.

**Defect 1, found by reading: the close-hook registry dropped silently when full.** Sixteen slots, and a seventeenth
registering layer was ignored, so its scratch would survive a device closing. Now 32 slots with a compile-time
assert that the cap is at least 16, a counter of the dropped (`StzEngineGpuCloseHooks(1)`), and a Zig test with a
negative control (the cap plus three registered gives three dropped). The guard asserts zero dropped.

**Defect 2, found by simulating the loss: a submit to a lost device aborts the process.** wgpu-native answers a queue
submit to a lost device with a panic that cannot unwind (`Error in wgpuQueueSubmit: Parent device is lost`), and the
engine only learned of a loss from the device-lost callback, which is delivered only while events are processed.
Worse, an explicit `wgpuDeviceDestroy` never delivers that callback in this build, in any callback mode. Fixed in
two parts: the uncaptured-error callback treats a message naming "is lost" as the loss, and the ten entry points
that count a fallback now ask `deviceAlive()` first, which polls, processes events and creates a 4-byte buffer as a
canary (creating a buffer on a lost device raises an error object and that callback, and does not abort).
`StzEngineGpuSimulateDeviceLoss()` destroys the device under the engine and returns 1 when the engine noticed.
The guard's scene 4 runs three losses: each is noticed, reported (the error count rises, the last error names the
loss), answers FALLBACK for three ops while down, comes back on `Init`, and gives the first round's answers.

**What is NOT shown.**
- **A real driver reset.** The loss is a destroy, not a TDR; the lost callback a real reset would deliver was never
  seen here, and the canary's behaviour on a real loss is the same call made on the same wgpu state, not a proven one.
- **That `Init`'s cleanup is needed.** `Init` now closes a dead device before opening the next. It was not shown
  necessary by removing it and re-running the loss scene; it is kept as a defensive step and said so in the source.
- **The checker's `impossible` speed verdict.** The checker said `impossible` instead of `verified` for its tiny
  correct kernel in 4 of 2,940 rounds across two runs. The first three fell within 3 rounds of a reopening and the
  fourth did not, so no claim is made about reopening. It is a speed verdict (a time below the measured floors),
  never a wrong answer; the guard keeps it apart from the answers and bounds its plain rate at 2%.

## GT3b STATUS — the outside witness, and the leak it found on its first run (2026-11-13)

**Why.** GT3's "flat" was the engine counting its own buffers, and an identity is not a self-check. gputaskman
(shanselman/gputaskman, MIT), a GPU task manager read for this desk on 2026-11-13, shows per-process GPU memory from
the counters Windows' graphics kernel keeps for every process. The same counters, read for our own process, are a
second measurement the engine does not make.

**What landed.**
- `StzEngineGpuProcessMemory(n)`: this process's GPU memory as Windows counts it, through PDH, summed over every
  adapter (n 0 dedicated, 1 shared, 2 committed; bytes; -1 when the reading is unavailable, never 0 for unknown).
  About 0.1 s a reading: a checkpoint instrument, not a hot path. A Zig test pins the -1 contract.
- `Sync` now sends staged uploads before it waits (the defect below), with a `writes_pending` flag that every
  counted submit clears; the empty submit is counted.
- `gpu_soak_narrated.haro` replaces `gpu_soak_narrated.ring` and runs on haro.exe. Every flat check of GT3 is now
  asserted a second time by the witness, and scene 5 tests the witness itself.

**Measured on the RTX 3050 Laptop, haro.exe, an engine built for Haro at e89ea8f07.**
- Opening the device puts 196 to 198 MB on the card with 0 engine buffers: the driver's and wgpu's own, which no
  engine counter names.
- The witness reads 198.3 MB after round 1, after every one of five reopenings, at every reopening of the loop, through
  the engine-alone loop and after three simulated losses; about 3 MB while the device is closed.
- The allocator suballocates: one 64 MB upload can fit in room already reserved and move nothing (it moved +64 MB on
  a fresh device). Four 64 MB buffers held at once raised the count by 320 MB, so the negative sibling holds four.

**The defect.** An upload written and freed with no submit between kept its buffer and wgpu's staging copy on the
card: `wgpuQueueWriteBuffer` stages a write that reaches the device only with the next submit, and `Sync` only
polled. Six cycles of a 64 MB upload, Sync and BufferFree climbed 324 -> 580 -> 708 -> 708 -> 1,092 -> 1,092 MB while
the engine counted 0 live buffers (and its VRAM budget agreed). With one dispatch per cycle the same loop held 262 MB.
After the fix the cycles hold flat at 260 to 263 MB. Negative control: the guard against the engine from before the
fix (14d02df50) fails exactly that check, 966 -> 1,607 MB, and passes every engine-counted one.

**The GPU gate on haro.exe, the same day.** The soak moved to Haro, so the whole folder was run on haro.exe against
the fixed engine, with `STZ_ENGINE_DIR` pointing at an engine built for Haro. 41 guards are owned (40 `.ring`, run by
haro.exe as they are, and the soak). Two defects of the move to `.haro` stood between them and green, both of the same
kind, a number joined to text without `String()` (Haro refuses it by name, NO_COERCION):
- `engine/stz_gpu.haro`, the calibration save: four lines (the timings, and the shape, ladder and variant rows). Every
  guard that saves a calibration stopped there: calibration, calibration_shaped, compact, foundry, scan, segscan,
  sort, spmv.
- `base/common/stzLog.haro`: the text and JSON forms of a log entry joined the timestamp, the OTLP severity number and
  the field values as `"" + x`, the Ring way to turn a value into text. deploy_gate stopped there; every
  `"" + x` in the file is now `String(x)`.
The submit counts the scan, compact, sort, segscan and spmv guards assert are unchanged by the new `Sync`: each reads
the counter after a dispatch has already sent the staged writes.
With both fixed, all 41 guards pass on haro.exe: the soak 36/36, the puzzle guard 95/95 (999 s), and every other guard at
its full count. The puzzle guard (kp-05) and the when guard each refused a right answer once in an earlier run and passed
on the next: that is KP-PROVE-FLAKE, not a defect of this change (closed 2026-11-15, see KP-PROVE-FLAKE STATUS). The heaviest guards are long on haro.exe:
spmv 1,094 s, puzzle 999 s, when 796 s, segscan 653 s, sort 609 s, scan 601 s, run one at a time.

**What the witness does not cover.** Windows only (Linux and macOS answer -1 and the checks are skipped by name); one
process's own memory, not other processes on the card; allocator blocks, not single buffers, so a leak smaller than
the allocator's spare room shows only once it outgrows it.

## RADAR-GPU-OWNER-01 (a) STATUS — one owner of the GPU at a time (2026-11-14)

**Why.** On 2026-11-03 a second process computing on the RTX 3050 beside a neural job ended in "Parent device is
lost" and a segfault under nvoglv64.dll. Several sessions run on this machine at once, so two GPU jobs meeting is
a matter of time. Radar proposed a machine-wide lease (stzradar 0ff26be, after OpenInfer's "The GPU Needs an
Operating System"); this desk took part (a).

**What landed.** Before it opens a device, the engine takes a lock on `stz_gpu_lease_<vendor>_<device>.lock` in the
temp folder, one per adapter, and holds it until the device closes. The OS drops it when the process ends, however
it ends. A second process waits up to `STZ_GPU_LEASE_WAIT_MS` (default 30,000), then runs with no device, as on a
machine without a GPU, and its last error names the holder's process id. `StzEngineGpuLease(n)` reads the outcome
(taken, taken after a wait, refused, off, unavailable), the wait, and the other holder. `STZ_GPU_LEASE=off` opens
without one. Every device in the engine is opened in `gpu.zig`, so the neural, render and compute layers are all
under it. Zig's own `File.tryLock` does not compile on Windows in 0.15 (its `.none` branch returns nothing from a
function returning a bool); the engine calls the OS lock directly.

**Measured, haro.exe, two real processes.** A holder opened the 3050; a second process with a 2 s wait was refused
after 2,000 ms naming the holder; a third with a 30 s wait took the lease 12.4 s later, when the holder closed.
`gpu_lease_narrated.haro`: 17/17 in 27 s. Two Zig tests drive the lock through two handles of one process, which the
OS treats as two holders.

**What it does not do.** It orders whole openings, not dispatches: a process that holds a device for an hour keeps
every other process off that adapter for an hour (they wait, then run without it). Part (b), one decode step read
against the measured peak and bandwidth, goes with GQ0, which measures the same forward.

## GQ0 STATUS — recorded submission, measured and closed by its kill line (2026-11-15)

**What a recording could remove.** The backbone already sends its whole encoder as ONE submit (one batched pass,
62 dispatches for MiniLM's six layers). So a recording, which WebGPU offers for compute only as reused bind groups and
uniforms, never as a replayable command buffer, could remove only the ENCODING: every weight looked up by name,
every uniform written and bind group made, up to that submit. The forward now reports its phases
(`StzEngineNeuralBackbonePhaseMs(n)`: gather and upload, encoding, the device's wait, the readback, the whole).

**Measured, RTX 3050, haro.exe, MiniLM, warm, least of 7, two runs** (`base/test/gpu/gq0_submit_cost.haro`):

| tokens | encoding | device wait | whole | encoding share |
|---|---|---|---|---|
| 14 | 0.56-0.63 ms | 3.8 ms | 4.6 ms | 12-13% |
| 38 | 0.59-0.62 ms | 6.7-7.0 ms | 7.5-8.0 ms | 7% |
| 158 | 0.51-0.65 ms | 18.9-21.2 ms | 19.9-22.0 ms | 2-3% |
| 242 | 1.08 ms | 29.7 ms | 32.0 ms | 3% |

**Corrected the same day.** The first table carried a row for 482 tokens. The backbone takes at most 256 (`MAX_SEQ`);
a longer input is refused before the forward's timers were reset, so that row was the previous 158-token forward read
again. The timers now reset first, a refused forward reads as zeros, and the 242-token row above was measured in its
place (the rows at 14, 38 and 158 tokens are from the first two runs, the 242 row from a third).

**The verdict.** The backbone runs only from 32 tokens (`g_min_tokens`); shorter inputs take the CPU forward. On every
shape it takes, encoding is 7% of the forward or less, under the 10% kill line: GQ0 is recorded and closed, and no
recording is built. At 14 tokens the share is 12-13%, on a shape the gate already sends elsewhere.

**What the table points at instead (for GQ1).** At 14 tokens the device waits 3.8 ms for 62 small dispatches, about
60 us each, for work a single pass would finish far sooner. That per-dispatch cost on the device is what merging
passes attacks and what a recording cannot touch.

**RADAR-GPU-OWNER-01 (b), read the same day.** A decode step never reaches the GPU: over 33 generated tokens the router
claimed 0 graph nodes, for both models measured. On the CPU, qwen2.5-coder-0.5b (644 MB of Q8 weights) takes 24.8-25.4
ms a token, reading its weights at about 27 GB/s; smollm2-135m (138 MB) takes 15.1 ms, 9.6 GB/s, so its step is
dominated by work other than reading weights. Arithmetic on measured numbers, not a measurement: a Q8 decode step does
about 2 operations per byte of weights; at this card's 76 GB/s copy that is about 0.15 TFLOP/s, 1.8% of its 8.36 TFLOP/s
burst peak, and a floor of about 8.9 ms a token for qwen2.5-coder-0.5b (676 MB at 76 GB/s). Decode on this card is a bandwidth question.

## KP-PROVE-FLAKE STATUS — a right answer refused as "impossible": the submit floor was read too early (2026-11-15)

**The sightings.** Since KP3, a puzzle's ProveItself refused one of its right answers now and then: kp-06 at a gate,
kp-19, kp-05 in the puzzle guard and kp-13 in the when guard, each passing on the next run, and no failing run's
output was ever kept. ProveItself grades each right and wrong answer in its own process, four at a time.

**Caught in the act** (`base/test/gpu/kp_prove_stress.haro`, haro.exe, RTX 3050: ten rounds of ProveItself on the
four exercises that showed it, 40 proofs, 260 graded programs, every check that goes the wrong way printed whole).
One check went the wrong way, in round 1: kp-19's right answer `01-the-slice-before.ring` printed `impossible`.
That is the checker's timing verdict -- the candidate's best time beat the least time the device allows -- and not
a wrong value.

**Why.** For a small kernel the least time is half the submit floor: the shortest dispatch-and-sync round trip the
device was seen to make. That floor was read once, when the device opened, between bursts of compute; later in the
process a kernel's own round trip ran almost twice as fast. Measured in one process (`kp_floor_margin.haro`, 200
checks of kp-19's right answer): the best time came within **1.08x** of the floor -- an ordinary fast round trip away
from crossing it. The re-measurement before a refusal stands (`confirmBusRefusal`) reads seven more round trips, and
when those are slow the refusal stands.

**The fix, in the engine** (`gpu_verify.zig`, `LiveSubmit`). Verify and VerifySpec time the tiny submit kernel in
every timed repetition, beside the candidate, and the floor takes the faster reading: a floor is the fastest the
device does, and a candidate is now judged against round trips of its own moment. Seven extra round trips a check,
about a millisecond. The same 200 checks: the worst margin is **2.11x**. The verify guard (39) and the spec
reference guard (34) still refuse every impossible time they hand the judge.

**And the stress run on the fixed engine:** ten rounds again, the same four exercises, 40 proofs and 260 graded programs in 54 minutes: **0 checks went the wrong way**. The lease guard (22, with scene 1c below) passes; the puzzle guard (95) and the when guard (34) pass on haro.exe with the two guards changed as below (their wall times, 1,523 s and 1,706 s, were taken beside another desk's builds and are not measurements).

**Two more guards against the cause named first.** Four graders sharing one card were the first suspect; since the
GPU lease (2026-11-14) they no longer share it, they wait. A grader that waited past its limit fell to the
interpreter, which cannot see a store past the region, and accepted kp-05's missing guard: two of three wrong answers
refused with another process holding the card. `stzKernelPuzzle._DeviceUp` now waits up to ten lease periods and
then answers "waiting for the device: process N holds it", never the interpreter's verdict; the lease guard's scene
1c holds the card and shows it.

**And the gates found what the stress run could not.** The stress tool's own process never opens the device; the
puzzle and when guards open it for their earlier scenes and still held it when they called ProveItself. Since the
lease, the graders ProveItself starts cannot take the card from their own parent: with the waiting grader, kp-13's
three right answers each answered "waiting for the device" (752 s), and the puzzle guard ran past its 40 minutes;
before it, each grader waited 30 s and graded on the interpreter, quietly. The two guards now close the device
before proving (the next Grade opens it again). Any caller that holds the device and proves an exercise meets the
same wait, and the verdict names the holder: routed to the education desk as EDU-PROVE-LEASE-20, since ProveItself
and its runner are theirs.

## GQ1 STATUS — one merge kept by the clock: Q, K and V as one product (2026-11-15)

**What a merge can save, measured first** (`base/test/gpu/gq1_dispatch_cost.haro`). A dispatch of a kernel that does
almost nothing costs about 9 us: 6 us of encoding on the CPU and 3 to 4 us on the device, the same whether the
dispatches depend on each other or not. Removing dispatches alone therefore buys about 9 us each: 0.16 ms for every
merge the backbone allows together (GELU's 6, Q K V's 12), about 2% of a 38-token forward. That is why GK4's GELU
merge was lost in the noise, and the device's 3.8 ms wait at 14 tokens is the kernels' own work, not dispatch cost.

**What a merge can save beyond the count** (`gq1_merge_qkv.haro`). Three small products leave the card idle where
one wide one fills it. Six layers of Q, K and V in one batch, three products of tokens x 384 x 384 against one of
tokens x 384 x 1152, the same multiply-adds, alternated, least of nine:

| tokens | three products (18 dispatches) | one product (6) | three / one |
|---|---|---|---|
| 14 | 1.28 ms | 0.80 ms | 1.60 |
| 38 | 2.01 ms | 1.56 ms | 1.29 |
| 158 | 3.96 ms | 3.54 ms | 1.11 |
| 482 | 10.67 ms | 10.30 ms | 1.03 |

**What landed.** `gpu_ops.mmSourceTri`: every bias variant's text with three outputs, column c going to output c / w
at (r, c mod w), w carried in the high bits of the bias flag. It is built at run time, once a variant; built at compile
time, the same replace held 7.5 GB after fifteen minutes and was stopped before the machine ran out of memory. The
backbone keeps each layer's [Wq | Wk | Wv] resident (f16 when the forward is) and sends one product a layer, written
straight into the three buffers attention already read, so attention is unchanged. 62 dispatches become 50.
`StzEngineNeuralBackboneSetMergeQkv(0/1)` is the A/B arm; on by default.

**The whole forward, GK4's rule** (`gq1_backbone_ab.haro`, MiniLM, RTX 3050, haro.exe, the two arms alternated
eleven turns, three runs; embeddings agree to a cosine of 1 within 1e-7 at every length):

| tokens | merged faster | median gain, by run |
|---|---|---|
| 38 | 25 of 33 turns | 2.4%, 4.6%, 3.3% |
| 74 | 24 of 33 | 2.8%, -0.8%, 2.4% |
| 158 | 17 of 33 | 0.4%, 1.9%, -0.9% |
| 242 | 12 of 22 | 2.2%, 1.3% |

At 38 and 74 tokens the merged forward wins three turns in four, far beyond chance, and every run's median at 38
tokens points the same way: about 0.2 to 0.4 ms of a 5 to 8 ms forward. From 158 tokens it is within the noise and
never costs. **By GK4's rule the merge is kept**: short inputs, the sentences an embedding most often carries, are
where the card is idle and where it pays. The control (the gather phase, which the merge does not touch) moved by a
few microseconds both ways.

**No general planner was built.** The planner's other candidates were measured or refused before: GELU into the
up-projection (GK4, within the noise; the count alone buys 9 us a dispatch), add-LayerNorm and softmax's third pass
(refused by structure, GK4). A planner with one candidate is a merge; it is recorded here as one.

**Found on the way, and fixed.** (1) The GPU lease of 2026-11-14 ordered engine LIBRARIES, not processes: stz_gpu and
stz_neural each carry gpu.zig, so the backbone in one process waited 30 s on its own process's lock and ran without a
device (`gpu_f16_narrated` failed on every engine built since 2e4c4c45c). A lock held by this process id is now
shared at once (`StzEngineGpuLease(0)` = 6); the lease guard's scene 1b holds it. (2) GQ0's 482-token row, above.

## RADAR-GPU-YIELD-01 STATUS — a background job beside a foreground step: the rule is to submit in slices (2026-11-16)

**The question** (stzradar, 2026-11-15, from the GPUOS prototype): inside the one process that holds the card, what
does a background job cost a foreground step, and what does yielding cost the job? GPUOS, one RTX 5090, its own
figures: +23.68% at the foreground's p99 when the background never yields, +0.62% when it yields every 4 tiles. Its
kill line, which this desk took as its own: if never yielding already costs the foreground little here, nothing is built.

**The measurement** (`base/test/gpu/gpu_yield_cost.haro`, RTX 3050, haro.exe, three runs on a quiet machine). The
foreground step is six products of 38 x 384 x 1152, a short forward's projections. The background job is 120 products
of 482 x 384 x 1152. The foreground arrives at 21 moments spread over the job and is timed from arrival to its result.
The job's wall time is read in the same run with one foreground step inside it. Ranges are over the three runs:

| case | foreground median | p95 | worst | job wall time | job rate vs no yield |
|---|---|---|---|---|---|
| alone | 1.34–1.69 ms | 1.47–5.31 ms | 1.54–6.09 ms | – | – |
| no yield (the whole job queued at once) | 91.6–112.8 ms | 196–205 ms | 208–214 ms | 216–222 ms | 100% |
| slices of 1 product, each waited for | 2.02–2.92 ms | 2.90–3.71 ms | 3.60–5.50 ms | 249–253 ms | about 87% |
| slices of 4 | 4.48–4.80 ms | 8.27–8.60 ms | 8.45–9.15 ms | 228–230 ms | about 96% |
| slices of 16 | 13.9–16.1 ms | 26.1–31.1 ms | 26.4–31.2 ms | 223–226 ms | about 98% |

**The kill line is not met.** The card's queue runs in order and nothing preempts it, so a foreground step that arrives
behind a queued job waits for the rest of that job: half of it on average, about 100 ms against a 1.5 ms step. Yielding
bounds the wait to one slice. Four products (about 7 ms of work) keep the foreground's p95 under 9 ms and keep about 96%
of the job's rate. One product brings the foreground to 2-3 ms and costs the job about 13%.

**The rule, from these figures.** A background job in a process that may also serve a foreground submits its work in
slices of about 5 to 10 ms and waits for each one (`StzEngineGpuBatchBegin` ... `BatchEnd`, then `StzEngineGpuSync`).
A foreground step runs between slices, and its wait is about one slice. The slice size is set in milliseconds, not in
operations, because one product here is 1.8 ms and another job's unit is another size. Part (b), the fixed cost of one
dispatch, is GQ1's figure: about 9 us, 6 us on the CPU and 3 to 4 us on the device. That is not what a slice costs.
A slice costs the gap between the end of one slice and the start of the next, when the card is idle while the CPU
learns the slice is done and submits the next one. At one product a slice that gap is about 13% of the job; at four
products it is a few percent.

**What is built: the rule and its probe, no scheduler.** No process in the estate runs a GPU foreground beside a GPU
background job today: decode is on the CPU (RADAR-GPU-OWNER-01 (b)) and the embedding backbone is the only GPU user. A
scheduler with no second job would be GQ1's "planner with one candidate". The first consumer, which is likely the
fabric embedding a corpus while it answers a query, takes the rule above and the probe as its check: run the probe with
its own step and job, and choose the slice from the table it prints.

## SUBSTRATE-COMPTIME-01 STATUS — the matmul kernel texts are built at run time, and a rebuild is three times faster (2026-11-16)

**The finding** (the substrate-poc desk, routed by Central 2026-10-30): `gpu_ops.zig` generated its 35 matmul kernel
texts (every variant, with and without a bias, f32 and f16 weights, the split-K pass and its reduce) by compile-time
string concatenation. The desk measured 118 s cold and 84 s after a one-line edit of an unrelated file; a Rust twin made
the same texts in 1.25 ms. GQ1 met the same cost from the other side: one compile-time replace held 7.5 GB.

**What landed.** The generators write into a buffer at run time, the first time a text is asked for, and keep it per
(variant, bias, f16), as `mmSourceTri` already did. The format strings are the old ones; the only change of shape is
that a placeholder replaced after the fact (`BREAD`, split-K's `gk < klim` and its store) is now written in place.
Callers are unchanged: `gpu_foundry.zig`, `neural_backbone.zig` and `neural_vit.zig` compile as they were.

**The texts are the same, byte for byte.** A harness made from the matmul section of the file, once before and once
after, dumps all 51 texts (the 35, and GQ1's 16 three-output variants): 750,091 bytes, `diff -r` empty, one hash over
both trees. The same harness compiled in 127.3 s with the old generators and 12.6 s with the new.

**The build, timed** (haro's `build_engine.py`, `zig build -j2`, stz_gpu only, a model run of another desk on the machine
for both arms; the rebuilds alternated old, new, old, new):

| | old (44bb15bb2) | new (391f2c5a0 on main; built as 2e2c6277f, the same tree before its rebase) |
|---|---|---|
| a rebuild after a one-line edit of gpu_foundry.zig | 61.8 s, 54.7 s | 19.9 s, 19.2 s |
| from an empty folder (old first, so the shared cache favours new) | 121 s | 83 s |

The inner-loop figure is the rebuild: about 38 s saved on every edit of any file stz_gpu compiles. stz_neural, which
compiles `gpu_ops.zig` too, builds clean from the new commit (51 s from an empty folder).

**Guards on the new engine** (haro.exe, RTX 3050): gpu_ops 37, gpu_foundry_matmul 31 (every variant and split-K),
gpu_batch 13, gpu_verify 39, gpu_f16 23 with the new stz_neural -- 143 assertions, all pass.

## GB0-SPMV-V2 STATUS — the lanes kernel: several threads a row, and auto routes rows of 4 to 1,023 entries to it (2026-11-23)

**What was asked.** Rows of 8 to 64 entries were the worst zone of both sparse-product kernels: the scalar thread's
neighbour starts a whole row away, so each of its reads is a cache line to itself, and the vector workgroup of 256
is mostly idle on a row of 16. The open item named two forms: several threads a row, and a balanced form for a
power-law matrix. **The first is built and routed; the second stays open as GB0-SPMV-V2b.**

**What was built.** A third kernel in `engine/src/gpu_spmv.zig`, `lanes`: T neighbouring threads a row (T = 2, 4,
8, 16 or 32), 256 / T rows a workgroup. The lanes stride the row by T, so one step of theirs reads one run of the
row, and a tree of log2 T steps in workgroup memory adds their partials; the sum order is fixed for a given T.
`StzEngineGpuOpSpmv(..., 3)` is the lanes kernel with T taken from the mean row length (the power of two at or
below it, 2 to 32); `StzEngineGpuOpSpmvLanes(..., nLanes)` takes T itself, which is how the probe measures each.

**The answer.** `base/test/gpu/gpu_spmv_lanes.haro`, on whole numbers, against the plain loop to the bit: every T
and variant 3 on 15 shapes (rows of 1 to 300 entries, every fifth row empty, a few huge rows among tiny ones, one
row of 5,000, one entry, 257 rows of 1). 19 of 19, on haro.exe v0.77.

**The clock.** 1,000,000 entries in rows of L on the RTX 3050, ms per product, best of 5, three products to a sync;
two runs (07:32 and 07:38), the second on a quiet machine, agreeing to a few hundredths:

| L | scalar | vector | best lanes (T) | old auto | new auto |
|---|---|---|---|---|---|
| 1 | 0.22 | 20.7 | 0.24 (2) | scalar | scalar |
| 2 | 0.18 | 10.4 | 0.18 (2) | scalar | scalar |
| 4 | 0.19 | 5.4 | 0.16 (2-4) | scalar | lanes |
| 8 | 0.68 | 2.8 | 0.14 (8) | scalar | lanes, **4.9x** |
| 16 | 0.73 | 1.4 | 0.14 (4-16) | scalar | lanes, **5.2x** |
| 32 | 0.76 | 0.70 | 0.13 (8-16) | scalar | lanes, **5.8x** |
| 64 | 0.82 | 0.37 | 0.12 (16-32) | vector | lanes, **3.1x** |
| 128 | 0.42 | 0.23 | 0.13 (16-32) | vector | lanes, 1.8x |
| 256 | 0.24 | 0.15 | 0.12 (32) | vector | lanes |
| 512 | 0.33 | 0.13 | 0.13 (32) | vector | lanes (a tie) |
| 1024 | 0.65 | 0.12 | 0.14 (32) | vector | vector |
| 2048 | 1.23 | 0.13 | 0.13 (32) | vector | vector |

So auto (`stz_gpu_spmv_variant_for`) is now: scalar below a mean of 4 (`AUTO_LANES_MIN`), lanes from 4, vector from
1,024 (`AUTO_VECTOR_MIN`, which was 48). At 512 to 2,048 the vector kernel and 32 lanes tie within 0.02 ms; the
vector kernel keeps the longest rows because a whole workgroup is the form a single long row needs. The middle
zone the item named, 8 to 64 entries, went from 0.37-0.76 ms to 0.12-0.14 ms (auto's old choice against the new): the whole million-entry product now
costs less there than the scalar kernel paid at its best, rows of 2.

**The guard.** `gpu_spmv_narrated.haro` now asserts the new route (scene 1) and times the three kernels (scene 7),
holding auto within 1.5x of the fastest away from the two crossovers (rows of 2 and 4, rows of 512): 49 of 49 on
haro.exe v0.77 with the new engine. Scene 8 (the route through the face, measured and stored) ended SKIPPED in
three runs of four, and the shared engine without this change does the same: the face at 100 rows, the control
rung, moved from 0.15 ms to 1.9 ms between its two readings on both engines. That is the skip convention working;
it is an instability of the tiny rung, not of the kernels, and it is written here for whoever next touches the
route ladder. When the control held, the line was stored at 500 rows (it was 2,000 before; it has always moved
between 500 and 2,000).

**And one older defect, found by the same run.** Scene 9 (kp-24 proves itself) refused both right answers. Two
causes, both older than this work: the exercise runner finds `stzBase.ring` beside the engine folder, so an engine
outside a stzlib tree (C:/haro-engine, or a build folder) makes every child fail to load it; and this guard kept
the GPU while its graders ran, which since the lease (2026-11-14) makes each grader wait and answer "waiting for
the device". The second is fixed here, as `gpu_puzzle_narrated.haro` already did it: the guard lets go of the card
before ProveItself. The first is the way the runner is built; the guard runs green with the engine reached through
a tree whose `base`, `core` and `engine` sit side by side.

**Open, named and not built (GB0-SPMV-V2b).** A power-law matrix (a few huge rows among many tiny ones) is routed
by its MEAN row length, which describes none of its rows. A balanced form, the segmented scan over the products,
is the candidate; a foundry variant, kept only if the clock agrees.

## GPU-ROUTE-CONTROL-01 STATUS — the route ladder measured a sleeping card; it wakes it before every device block now (2026-11-23)

**What was seen.** The route scenes of the GB0 guards (scan, compaction, sort, segmented reduction, sparse product)
end SKIPPED whenever the ladder's control rung (its first rung, measured again at the end) moves by more than 2x. On
2026-11-23 the sparse product's did so in three runs of four, on the shared engine without the day's lanes kernel too:
the face at 100 rows read 0.15 ms and then 1.9 ms.

**What it was, measured in one process.** Not a leak and not a version: live buffers 0, evictions 0, the kernel cache
hitting, and the step a LEVEL change (100-row products at 160-300 us before a calibration, 1,600-1,800 us after it,
and staying there), where a leak gives a slope. Split by part, the whole step was the readback: downloading 100
numbers went from 98 to 1,530 us, an upload from 8 to 46 us, a buffer's creation not at all. And it was the card:

| moment | download of 100 numbers |
|---|---|
| a fresh process | 206 us |
| after a route calibration | 1,346 us |
| right after `StzEngineGpuWake(400)` | 86 us, and 85 us for 200 more |
| after 3 s with no GPU work | 2,237 us |
| after a second wake | 100 us |

The RTX 3050 drops, after a short idle (a quarter second is enough), into the state GK1 measured in 2026-09: every
submit pays a fixed 1.3 to 2.2 ms, and thousands of tiny calls do not lift it, while a burst of heavy copies does.
The ladder woke the card ONCE a rung and then alternated a block of the loop (the card idle for up to a quarter
second) with a block of thousands of tiny device calls. Whenever the card fell asleep during a loop block, every
later device block of that rung was measured asleep: the control rung's two readings could be one awake and one
asleep.

**The fix.** `_RouteRung` in `stzGpu.ring` wakes the card before EVERY device block, which is what the single wake
already meant. Measured in one process, four spmv calibrations and two scan calibrations, the old ladder against the
new on the same build:

| | control ratios (0.5-2 allowed) | confounded | one spmv calibration |
|---|---|---|---|
| woken once a rung | 0.97-2.24 | 1 of 6 | 49.5 to 90.3 s, growing |
| woken before each device block | 0.81-1.20 | 0 of 6 | 27.9 to 30.9 s |

Faster, not slower: a wake of an awake card is a few milliseconds, and a device block measured asleep paid ~1.8 ms on
each of its thousands of calls. The four guards with a route scene, on haro.exe v0.78: every control rung held and
every line was stored (spmv 53/53 with 0 skipped).

**What the route still does not say.** The ladder measures an AWAKE card, as it always meant to. A caller that calls a
routed op once now and then meets the card asleep and pays the 1.3-2.2 ms the ladder no longer sees; a route for
sporadic calls would be a second ladder, measured asleep. Named, not built (GPU-ROUTE-SPORADIC-01; measured and closed 2026-12-01, see its section).

**And one older defect, three more times.** The scan, compaction and sort guards had the defect the spmv guard had
this morning: they kept the GPU while their exercise proved itself, so since the lease (2026-11-14) each grader waited
30 s and was refused (709 s a guard). Each lets go of the card first now, as `gpu_puzzle_narrated.haro` does.

## NORING-GPU-01 — the GPU module moves to .haro: the plan, measured, and its first file moved (2026-11-27)

**What is asked.** The Principal's ruling of 2026-11-09 (`PRINCIPAL-NORING-01`, `CENTRAL-NORING-SCOPE-01` part
(2)): code still in the older syntax moves to `.haro` desk by desk, each desk proposing its plan, and no file is
deleted before haro.exe runs what replaces it. This is the GPU desk's plan for its own folder. The library-wide
move (`base/doc/design/HAROPORT_PLAN.md`) goes bottom up in stzBase's load order and has landed `core/`,
`base/common` and `base/data`; `base/gpu` sits far above them and depends only on modules that load before it, so
this desk moves it itself, with that plan's recipe, and the Haroport desk's order is not changed.

**What there is.** Read at stzlib `249ebaa43`.

| | files | lines |
|---|---|---|
| the module (`base/gpu/*.ring`) | 4 | 4,000 (stzGpu 2,497, stzKernelPuzzle 683, stzKernelMaker 622, stzGpuBuffer 198) |
| its guards and probes in the older syntax (`base/test/gpu/*.ring`) | 43 | |
| already `.haro` (`base/test/gpu/*.haro`) | 11 | |

Outside the folder, five files call it: `graphics/stzMaterialMaker`, `neural/stzNeuralModel`,
`neural/stzSemanticIndex`, `number/stzEmbedding` and `number/stzVectorIndex`. They call global functions
(`StzGpuLoadCalibrationDefault`, `StzGpuVariants`, `StzGpuLoadCalibrationForAdapter`) and read
`$tStzGpuRuntime`; the move renames none of these, and no class outside the folder inherits from one inside it
(`stzMaterialMaker` is its own class, from `stzObject`). **The move is contained in the folder.**

**What the tool does, measured.** Haro's `port/haroport.py` on a copy of the four files:

| file | rewrites | refused by the tool | `haro check` refusals after it | attributes renamed |
|---|---|---|---|---|
| stzGpuBuffer | 118 | 0 | 3 | none |
| stzKernelMaker | 503 | 0 | 8 | 13 (`@cWgsl` -> `@tWgsl`, `@aIns` -> `@vIns`, ...), read only inside the class |
| stzKernelPuzzle | 790 | 4 (`_oK_` -> `oK`: `ok` is a keyword) | 24 | 4 |
| stzGpu | 2,873 | 0 | 82 | 2 |
| **all** | **4,284** | **4** | **117** | |

Of the 117, 99 are the retired `a` letter (`aOut`, `aIds`, ...), lettered `v` or `x` by what the name holds, and
18 are names with no type letter (`pLearner` 5, `pCand` 4, the tool's refused `_oK_` 3, and `pW`, `pD`, `di`,
`acW`, `acLines`, `acL`). Beside them, `stzKernelPuzzle` reads `cCatchError` in four handlers: a note today, where
`.haro` binds the error instead (`catch e`), and taken in the same step.

**What `haro check` cannot see, found by reading the first file.** Four kinds, each a refusal at RUN time:

1. **a text joined with a number** (`"... takes " + Len(x) + " vectors"`): `.haro` joins texts only -> `String()`;
2. **a quotient with no exact decimal** (`Floor(nCount / nWidth)` with a width of 3): -> whole-number division,
   `(n - n % w) / w`;
3. **an integer 1 or 0 stored in a `b` name or used as a condition** -- measured on an integer held in a `.haro`
   list element: `TYPE_LETTER`, `BOOLEAN_EXPECTED`, and `1 = true` is `TYPE_MISMATCH`. A flag that arrives inside a
   list, or from the engine, is read in both forms (`if IsNumber(x) b = (x != 0) else b = x end`). A flag passed as
   a parameter from older code arrives as true or false (the Haro desk, v0.78), so a parameter needs no guard;
4. **the local `nL`**, which in the older syntax overwrote the newline constant: renamed `nLen`.

**The order, one file a commit, each gated before its older file is deleted.**

| step | file | gate on haro.exe | why this order |
|---|---|---|---|
| 1 | stzGpuBuffer | the 5 guards that build buffers (atomic, buffers, declarative, host, int) | the smallest, no attribute renamed: the pilot |
| 2 | stzKernelMaker | the 20 guards that describe kernels or grade puzzles (a puzzle builds a maker) | 13 attributes, all inside the class |
| 3 | stzKernelPuzzle | the 16 guards that prove puzzles (each runs graders in child processes) | the error handlers change form |
| 4 | stzGpu | all 43 | the largest; every other file and every guard reaches it |
| 5 | the guards | each converted guard must report the same assertion count as the file it replaces | after the module, so each guard tests the moved code |

**The rules for each step.** A `.haro` file's comments no longer name the older language. Each step is measured
on old and new alternately, guard by guard, and reports guards OWNED and RUN as two figures. A guard that needs the
graders runs with an engine whose folder sits beside the library tree (`EDU-RUNNER-ENGINE-PATH-01`).

**Step 1, done: `stzGpuBuffer` is `.haro` (2026-11-27).** `base/gpu/stzGpuBuffer.haro` replaces the older file,
which is deleted; stzBase loads the new one. The tool's 118 rewrites, then by hand: the four `a` names lettered
`v`, `nL` renamed `nLen`, two error messages joined with `String()`, the element count by whole-number division,
and the integer flag read in both forms. `haro check`: 0 refusals. Gated on haro.exe v0.78, engine at stzlib
`734ca49a3` sources, old file and new alternately, guard by guard:

| guard | old | new |
|---|---|---|
| gpu_buffers | 33 of 33, 833 s | 33 of 33, 845 s |
| gpu_atomic | 36 of 36, 853 s | 36 of 36, 779 s |
| gpu_int | 37 of 37, 748 s | 37 of 37, 736 s |
| gpu_declarative | 20 of 20, 253 s | 20 of 20, 225 s |
| gpu_host | 33 of 33, 229 s | 33 of 33, 225 s |

Guards owned for this step 5, run 5, each on both arms; 159 assertions an arm, 0 failures on either. Three of the
five (buffers, atomic, int) kept the card while their self-proof's graders ran, so the graders waited on the
lease and the guards ran past a 600 s limit on BOTH arms; each now lets go of the card first, as the scan,
compact, sort and sparse-product guards already did. Most of each of those three guards' time is the self-proof.

**Step 2, done: `stzKernelMaker` is `.haro` (2026-11-27).** `base/gpu/stzKernelMaker.haro` replaces the older file,
which is deleted. By hand after the tool: six `a` names lettered `v`; `pW` and `pD` became `xW` and `xD`, a name
or a number; four texts joined with numbers (the shared line, the atomic size, an error message, a width or depth
given as a number) through `String()`; one whole-number division; the sanitize flag a boolean, read in both forms;
seven `nL` renamed. The 13 attributes renamed by the tool are read nowhere outside the class.

**What the gate found that reading did not.** `Shared(name, size)` lettered its size `n`, and the puzzle reader in
the older syntax passes the size as the text it read: `TYPE_LETTER` at the first guard that grades a puzzle with
shared memory. `Shared` now takes `xSize`, a number or a text. A parameter lettered `n` or `t` is a contract with
every caller still in the older syntax, and only a run checks it; every other call into the maker was read
against its parameter's letter.

**The gate: the 20 guards that describe kernels or grade puzzles**, on haro.exe v0.78 (its stamp the same at start
and end), engine at stzlib `734ca49a3` sources. Guards owned 20, run 20 on each arm. Old file: 901 assertions,
900 pass, 1 fail -- `gpu_shared`'s roofline ratio (a right answer that rereads memory must be over 1.3x slower than
SAXPY), a timing of the device, which the old file failed in the same run. New file: 901 assertions, 901 pass. The same count on every guard.

Two things made the gate shorter and are kept for steps 3 and 4:

- **each arm is one block, after `haro prefix` on both paths the library loads from** (the guard's own, and the
  grader's, through the engine's tree): a grader child then starts in seconds instead of compiling the library.
  A guard with a self-proof went from 630-850 s to 54-205 s. A prefix is dropped when any library file changes, so
  the arms are blocks, not alternated -- right for a gate that compares counts, and seconds from it are not
  compared;
- **every guard with a self-proof lets go of the card first.** Five more were found holding it (grid3, loop,
  segscan, shared, vec): each failed its self-proof, or ran past 1,800 s, on the OLD file; each passes now.


**Step 3, done: `stzKernelPuzzle` is `.haro` (2026-11-27).** `base/gpu/stzKernelPuzzle.haro` replaces the older
file, which is deleted. By hand after the tool: the refused `_oK_` named `oKer`, `pLearner` lettered `xLearner`, the
`a` and `ac` names lettered `v`; the four error handlers bind the error (`catch e`); ten facts read as text and added
to 0 now read through `Number()`; the lease, first-bad-element, write-outside and sanitize messages joined through
`String()`; the element number and the element count by whole-number division; `nL` renamed `nCount`.

**What the gate found that reading did not: the comparison of the reference with the learner's output.** The engine
gives a whole value as an integer and any other as a float, and `.haro` refuses `=` on floats (`FLOAT_EQUALITY`) and
an integer beside a float (`NUMBER_MIX`). So a NaN is told by its text (`nan` or `-nan`), both outputs are compared
as floats against the band read as a float, and the distance is taken in the file: the library's `Abs()`
(`core/common/stkNumberCommons.haro`) compares its argument with an integer 0, which a float refuses. The first run of
the new arm stopped at that `Abs()` in 15 guards; the second ran them clean.

**The gate: all 43 guards and probes of `base/test/gpu`**, on haro.exe v0.78 (its stamp the same at start and end),
engine at stzlib `734ca49a3` sources, each arm one block after `haro prefix` on both library paths. Guards owned 43,
run 43 on each arm; the 15 that stopped at `Abs()`, and `gpu_convolve`, ran again on the corrected file.

| | guards with a total | assertions | pass | fail |
|---|---|---|---|---|
| old file | 40 | 1,582 | 1,578 | 4 |
| new file | 40 | 1,582 | 1,582 | 0 |

The same count on every guard. The old file's four failures are timings of the device (`gpu_calibration_shaped`
2, `gpu_foundry_matmul` 1, `gpu_shared` 1), as was one of `gpu_convolve`'s on the new file's first run, which passed
on the second. The three probes with no total (`backbone_spine_spike`, `g6_census_bench`, `gk1_shape_probe`) end at
the same line on both arms.

**Step 4, done: `stzGpu` is `.haro` (2026-11-27), and `base/gpu` holds no file in the older syntax.**
`base/gpu/stzGpu.haro` replaces the older file, which is deleted. By hand after the tool's 2,873 rewrites: the 82
names `haro check` refused (the `a` lists lettered `v`, `pCand` as `pxCand`), `nL` renamed, 26 error messages joining
a number through `String()`, six comments that named the older language reworded, and the twelve buffer ids the tool
lettered `h` lettered `n` (`nHA`, `nHO`, ...): the engine gives a buffer id as an integer, and a name lettered `h` refuses
it.

**What the gate found that reading did not, in three runs of the new arm:**

1. **a fraction from older code crosses into a `.haro` parameter as an exact decimal, and that decimal's conversion to a
   float misses by one unit in the last place** -- 166 of 2,000 measured values, where reading the decimal's own text
   gives the caller's float every time. `gpu_verify` compares a pinned peak exactly and failed; `PinPeakGFlops` hands
   the engine its value through its text. Routed to the Haro desk;
2. **inside the library, `Divide(a, b, places)` is stzListOfNumbers' `Divide(list)`, and `Floor(a / b)` refuses a
   division of names with no exact decimal** (a probe with constants folded it and passed). Counts take whole-number
   division, `(n - n % w) / w`;
3. **a timing and a ratio are stored and written to the calibration file**, so they stay exact decimals: a timing is
   whole nanoseconds over a million, and `_StzGpuRatio` takes a ratio of two to six places in integers. A float there
   was refused by the store's own comparisons, and its text keeps two places.

The CPU paths (scan, segmented reduction, the sparse product, compaction) add, multiply and compare through
`_StzGpuSum`, `_StzGpuProduct` and `_StzGpuOrder`: exact when both numbers are exact, as floats when either is one, since
a caller's list keeps a fraction as a float and a float mixes with no other number. The route ladder's segment flags are
the numbers 1 and 0 again, as the engine and the CPU path read them.

**The gate: all 43 guards and probes of `base/test/gpu`** on haro.exe v0.78 (its stamp the same at start and end),
engine at stzlib `734ca49a3` sources, after `haro prefix` on both library paths. The old arm is step 3's new arm: the same
haro.exe, the same engine, and exactly the files on main before this step. Guards owned 43, run 43 on the final file.

| | guards with a total | assertions | pass | fail |
|---|---|---|---|---|
| old (`stzGpu.ring`, step 3's new arm) | 40 | 1,582 | 1,582 | 0 |
| new (`stzGpu.haro`, final file) | 40 | 1,582 | 1,582 | 0 |

The same count on every guard. The three probes with no total end at the same line on both arms. On the first run,
`gpu_calibration_shaped` re-measured its control cell 2.44x slower and refused the grid as confounded, which is its
design: 34 assertions on that branch, 40 on the final run, where the control held.

**Step 5 remains: the 43 guards themselves**, each converted guard reporting the same assertion count as the file it
replaces.

**Step 5, done: the 43 guards of `base/test/gpu` are `.haro` (2026-11-28), and `base/test/gpu` holds no guard in the
older syntax.** Each `.haro` guard replaces the file of the same name, which is deleted. Haro's own tool converted them;
a second pass did what the tool cannot know, mechanically and then by hand where a run refused:

- **numbers in narration**: the library's one-argument `Text()` and `Round()` take the built-ins' names, and a `.haro`
  file has no global places setting. Each guard formats through its own `_T()`: a whole number plainly, any other to the
  places the guard set before (`$nStzPlaces`), rounded half away from zero, in integers for a decimal and through the
  float for a float, with fewer places when the scaled number would pass 64 bits;
- **arithmetic and comparison as the older code did them**: there every number was one kind, here an engine value is an
  integer when whole and a float otherwise, and a float mixes with nothing. `_C(a, "op", b)` and `_A(a, "op", b)` do the
  operation itself when both sides are of one kind and through floats otherwise (equal when neither is below the other,
  a NaN equal to nothing); `_Q(a, b)` is the exact quotient when one exists and a float otherwise. A rewriter put them
  where the operands are not text, not a list being appended to, not an index and not integers only, with precedence
  kept;
- **names the tool lettered by a value it could not see**: buffer ids lettered `h` (119, to `nH`), status constants the
  older source gave 0 or 1 lettered as booleans (`S_OK = 0` had become `bS_OK = false`, compared with the engine's
  integer), a loop over `[1, 2, 3]` lettered as text, the `vec3` hits lettered as numbers;
- **two defects of my own converter**, each found by a run: a rename of `k` also renamed the symbol `:k` (two guards),
  and two statements on one line, or a continuation after `n++`, read as a comparison (five lines and one).

**What the runs found that reading did not:**

1. **a symbol keeps its case in a `.haro` file and loses it in the older syntax**: `:Cosine` is "Cosine" in the guard
   and "cosine" in `stzVectorIndex.ring`, which refused it (`gpu_seams`). The guard passes `:cosine`; routed to the Haro
   desk;
2. **`Floor()` of a decimal answers a float**, and `Floor()` of a float past 2^53 is not exact: `_T()` rounds a decimal
   by its remainder instead;
3. **a `.haro` comparison is a boolean, where the older code kept 1 or 0**: a list of flags built from comparisons is
   refused by `_SegReduceCpu`'s `!= 0`. `gpu_segscan` builds its flags as 1 and 0, as before;
4. **`Exp(0)` answers the integer 1**, which a name lettered `f` refuses.

**The gate**: all 43 on haro.exe v0.78 (its stamp the same at the start and end of every run), engine at stzlib
`734ca49a3` sources, after one `haro prefix` of the worktree library. Guards owned 43, run 43 on the final files.

| | guards with a total | assertions | pass | fail |
|---|---|---|---|---|
| old (the `.ring` guards, step 4's new arm) | 40 | 1,582 | 1,582 | 0 |
| new (the `.haro` guards, final files) | 40 | 1,582 | 1,581 | 1 |

The same count on every guard. The one failure is `gpu_shared`'s timing check (a SAXPY rerun must be 1.3x faster than
a rereading kernel), and the older guard fails it too in the same hour: run alternately, old, new, old, new, each gave
59 of 60, the first SAXPY at 1.66 to 1.85 ms against 1.24 ms on the day of step 4. It is a measurement of the device,
which the conversion does not touch. The three probes with no total match line for line (`g6`, `gk1`, whose
columns differ only by timing width), and `backbone_spine_spike` now runs to its end, where the older file stopped at a
Rule A refusal.

**A correction to steps 2, 3 and 5** (2026-11-28): they named "battery power" as the cause of their timing failures,
from Windows' power reading. The author says that reading is unreliable on this machine (damage to its AC side) and that
the machine is on mains. No cause of those timings is measured; what stands is that the older file failed the same
checks in the same hour, so the conversion does not cause them.

**A correction to step 4**: its third finding says a float's text keeps two places. That came from a probe evaluated
outside the `.haro` rules; in a `.haro` file `String()` of a float writes it in full. The finding's decision stands for
its other reason, measured: the calibration store's own comparisons refused a float.

**Step 6, done: the two tools beside the guards are `.haro` (2026-11-28).** `edge_proof/gen_fixture.haro` writes the
browser proof's `fixture.js` and `gc0/gc0_ours.haro` times the foundry's matrix product on `gc0_cublas.py`'s shapes. Each
was converted with Haro's `haroport.py apply`, then fixed where a run refused it, against a reference taken the same
hour by running the older file on the same haro.exe (v0.78, stamp unchanged), engine and library prefix:

- **the fixture is byte-identical**: 31,514 bytes, the same as the file of 2026-10-28, apart from its first line, which
  now names `gen_fixture.haro`. Its numbers are written as before, a whole value bare and any other to two places
  (`0.50`, `127.50`), through the file's own `_JsNum()`; its symbols are written lower case (`:a`, `:c`, `:k`), because
  the older syntax folded them and the fixture records them folded; and its console report matches line for line;
- **the benchmark's table is the same table**: eight shapes, all seven variants measured on every shape, none refused,
  each of its 120 figures to four places. Run old, new, old, new, both arms named the same best variant on all eight
  shapes in the second pair; in the first, the new arm gave 1024 cubed to `reg8` over `reg8p`, 1.1433 against
  1.1492 ms, a near tie the second pair gave to `reg8p` on both arms.

What a run found that `haro check` did not: a one-letter name with no type letter (`k`, `c`, `m`, `n`) and text joined to
an integer without `String()` are refused when the file runs, not when it is checked. With step 6 no file in
`base/test/gpu` is in the older syntax.

## GPU-GUARDZONE-01 STATUS — a margin after every output of the engine's operations (2026-12-01)

Asked by Radar (RADAR-ASMEVO-01 (a), from AMD's AsmEvo: guard regions of known values around every buffer, so a
kernel that writes outside its output is caught). Adapted to this API: a WGSL kernel reaches only the buffer it is
bound to, so a zone BEFORE a buffer cannot be reached, and the useful zone is the one AFTER the output, inside the
same buffer. The engine binds the whole buffer (`gpu.zig`, the bind group entry's size is the buffer's size), so a
store past n lands there. The kernel checker already kept such a margin for a candidate kernel (GK6/KP0);
the engine's own operations had it only in compaction's sentinel.

Guard: `base/test/gpu/gpu_guardzone_narrated.haro` -- **65 assertions green, 2 s**. Each operation gets an output
256 elements longer than the call needs, filled with -7777; after the call every element past the written part (or
past the returned count) must still read -7777. Covered: scan (both modes), segmented scan and reduce (three
operators), sort, sort of pairs, argsort (both orders), compaction, and the sparse product in variants 1, 2, 3 and
lanes 2 to 32, at sizes 1, 255, 257 and 65,537 and on four matrix shapes. Scene 1 is the control: a scan over 301
elements into a 300-element region writes element 301, and the check sees it. No operation wrote past its output.

The other half of the proposal, (b) -- a changed kernel accepted only after it matches the previous one, before its
speed is compared -- is GK0's checker since 2026-09-09: mismatch at the visible or the hidden shape returns before
the timing step.

## GB0-SPMV-V2b STATUS — the binned sparse product: power-law rows 8 to 14 times faster (2026-12-01)

**The question.** The sparse product chooses one kernel for the whole matrix by its mean row length. A matrix whose
row lengths follow a power law has a small mean, so auto gives it the lanes kernel, and its rows of tens of
thousands of entries then run on a few threads each while the rest of the device waits.

**The probe, before any build** (scratch, haro v0.79, RTX 3050, ms per product, best of 5 of three products to a
sync, the table run twice with the methods in opposite orders; the two passes agree within 4%):

| matrix, about 1,000,000 entries | auto | best single kernel | split: long rows on vector, the rest on auto | segmented reduce alone |
|---|---|---|---|---|
| Zipf, 100,000 rows of 80000 / r, shuffled | 5.11 | 1.46 (T=32) | 0.54 | 0.82 |
| five huge rows among rows of 1 to 15 | 6.36 | 1.77 (T=32) | 0.39 | 0.96 |
| flat rows of 10 (control) | 0.15 | 0.14 (T=8) | 0.15 | 0.96 |

The split won by 2.7 to 4.6 times over the best single kernel and changed nothing on the control. The segmented plan
(products, then a segmented reduce, then a scatter) was dropped: its reduce alone costs more than the whole split.

**What was built** (engine `gpu_spmv.zig`, stzlib fb57ee654). `stz_gpu_spmv_plan` reads the offsets back once per
matrix, refuses offsets that do not start at 0, end at nnz and never decrease, lists the rows of 1,024 entries or
more (AUTO_VECTOR_MIN) and answers the lanes for the other rows (lanesFor of their mean). `stz_gpu_op_spmv_binned`
runs the lanes kernel over every row, told to skip the long ones (the lanes kernel's fourth parameter, 0 for every
older caller), and a new kernel, the vector kernel over a LIST of rows, a workgroup each. Both write y directly, so
there is no scatter. Faces `StzEngineGpuSpmvPlan` and `StzEngineGpuOpSpmvBinned`; the library's `stzGpu.SpmvBinned`
uploads, plans, runs and downloads.

Guard: `base/test/gpu/gpu_spmv_binned.haro` -- **26 assertions green**. Its clock, same machine:

| matrix | auto | T=32 | binned | the plan, once | auto / binned |
|---|---|---|---|---|---|
| Zipf | 7.33 | 2.14 | 0.86 | 1.27 | 8.45x |
| five huge rows | 6.38 | 1.78 | 0.45 | 0.88 | 14.12x |
| flat rows of 10 | 0.13 | 0.28 | 0.14 | 0.51 | 0.94x |

The plan costs about one product of auto, once per matrix. The lanes kernel's own table (gpu_spmv_lanes) is
unchanged by its added comparison; gpu_spmv_narrated 53, gpu_spmv_lanes 19 and gpu_guardzone_narrated 65 (which now
covers the binned product) are green on the new library. Auto itself still chooses by the mean: a caller who knows
its rows are skewed calls the binned form, and auto's own choice is left as measured on even rows.

## GPU-ROUTE-SPORADIC-01 CLOSED — measured, not built: a sleeping card costs a rare caller at most about 1.4 ms (2026-12-01)

**The question** (named under GPU-ROUTE-CONTROL-01). A routed operation chooses the device or the loop from a ladder
measured on an AWAKE card. A caller that calls now and then meets the card asleep and pays its wake-up, which the
ladder does not see. Would a second ladder, measured asleep, change the choice enough to be worth having?

**The measurement** (scratch probe, haro v0.79, RTX 3050, the library's one-shot `stzGpu.Spmv` -- upload, run,
download -- on rows of 10 entries; median of 5 rounds, alternating; the stored route sends 500 rows and more to the
device):

| rows | loop | device, right after a wake | device, after 2 s with no GPU work |
|---|---|---|---|
| 500 | 1.00 ms | 0.75 | 0.99 |
| 1,000 | 1.59 | 0.62 | 2.95 |
| 2,000 | 3.57 | 0.53 | 3.86 (one round 13.46) |
| 5,000 | 8.07 | 1.24 | 1.55 |
| 20,000 | 30.77 | 3.25 | 6.39 |

**The decision.** The choice is wrong for a rare caller in a band of about 500 to 2,500 rows, and the most it costs
there is about 1.4 ms a call (1,000 rows). The wake-up is not a stable number to route by: its median moved from
0.24 to 3.3 ms between sizes, and single rounds reached 13 ms. A second ladder would buy at most that 1.4 ms, on calls
that are rare by definition, with a crossover that would itself be a guess. Not built. A caller that knows it calls
rarely and wants the loop's steadiness below a few thousand rows calls the loop form directly.

## GPU-TILEDBATCH-01 FIXED — every batched operation was wrong past 8,388,608 elements (2026-12-01)

**How it was found.** The GB0-SCAN-V2 probe compared its scans with the exact answer computed on the device, at
1, 4 and 16 million elements. At 16 million the engine's own scan was wrong, and so was a copy of its kernels run
from Haro; the new scan with fewer, larger workgroups was right. The scan guard went up to 1,000,003 elements, so
it never met the size.

**What it was** (`gpu.zig`, `dispatchInternal`). Windows stops a submit that runs about two seconds, so a dispatch
of more than 32,768 workgroups (the tile limit) runs as several submits, each telling its kernel where it starts
(xoff). A dispatch that needed tiles INSIDE a batch fell through to the immediate path while the batch was still
open, with a comment that said it was "correct either way, just not amortized". It was not, twice over:
1. the immediate path submits at once, so the tiled dispatch ran BEFORE the dispatches recorded ahead of it in the
   batch, which are submitted only at the batch's end;
2. its bind group had already taken the batch slot's tile buffer, while the immediate path wrote each tile's xoff to
   the shared tile buffer, so every tile read xoff 0 and recomputed the first tile's elements.
Scan, compaction, sort and segmented scan and reduce record their dispatches in a batch and accept up to 16,777,216
elements, so all of them answered wrongly from 8,388,609 (32,768 groups of 256) to their ceiling. The last element
of a scan of 16,000,000 ones-in-three read 0 where 5,333,334 is right.

**The fix.** A dispatch that cannot ride the open batch (it needs tiles, or the batch is full) now submits the batch
recorded so far FIRST, runs unbatched with the shared tile buffer it writes, and a new batch opens after it, so the
caller's BatchEnd still closes one. Each tile stays its own submit, which is why tiles exist.

Guard: `base/test/gpu/gpu_tiled_batch_narrated.haro` -- **10 assertions green**. It lowers the tile limit to 16
groups, so every batched operation is tiled at 100,003 elements, and checks each answer against the same operation
untiled; then a scan of 16,000,000 elements against the exact answer. **On the library before the fix it fails 9
of 10** (the shared engine's stz_gpu of 2026-11-23), so the guard sees the defect.

## GB0-SCAN-V2 BUILT — reduce-then-scan is 4 to 28% faster; decided BUILD and built (2026-12-01, decided and built 2026-12-02)

**The probe** (scratch, kernels composed from Haro through KernelCompile and DispatchParams, haro v0.79, RTX 3050,
inclusive f32 scan of ones-in-three, ms per scan, best of 5 of three scans to a sync, two passes in opposite orders,
every arm checked against the exact answer on the device). Reduce-then-scan: a reduce pass writes each block's
total, one workgroup scans the totals, and a final pass scans each block from its offset -- three reads and writes of
the data where the three-phase scan makes four. E is the number of 256-element chunks a workgroup takes.

| elements | OpScan | three-phase, buffers made once | reduce-then-scan E=1 | E=4 | E=8 |
|---|---|---|---|---|---|
| 1,000,000 | 0.347 / 0.290 | 0.323 / 0.278 | 0.436 / 0.323 | 0.263 / 0.252 | 0.260 / 0.250 |
| 4,000,000 | 0.964 / 0.776 | 0.969 / 0.788 | 1.376 / 0.901 | 0.931 / 0.627 | 0.915 / 0.638 |
| 16,000,000 | 3.104 / 2.944 | 3.050 / 2.905 | 3.880 / 3.699 | 2.259 / 2.348 | 2.299 / 2.120 |

E=4 and E=8 are 4 to 28% faster than OpScan; E=1 is slower (its one-workgroup scan of the totals is long). Making
the work buffers once instead of per call is worth at most 7%. At 16 million elements part of the gain is that
E=4 needs 15,625 workgroups and no tiles. ~~**The decision:** ... No consumer needs scans of millions of elements
faster today. The event the build waits for: a desk that asks for faster scans ...~~ **WITHDRAWN 2026-12-02 under
PRINCIPAL-ASSESSNOTDEFER-01 (below)**: waiting for a consumer to ask is not a reason. Decided on opportunity and cost:

- **opportunity:** 4 to 28% off the scan from 1 to 16 million elements, and the scan is the floor of compaction and
  the sort, so both gain (corrected at the build: the segmented scan and reduce have their own kernels in
  `gpu_segscan.zig` and do not call this scan); at 16 million the scan also stops
  needing tiles (15,625 workgroups), one submit where there were several;
- **cost:** three kernels and a new plan in `gpu_scan.zig` behind the same `scan.Plan` / `scan.record` faces its
  four callers already use, so no caller changes; the safety net exists -- the scan, compaction, sort, segmented
  scan, guard-zone and tiled-batch guards check every answer against the exact one;
- **DECIDED: BUILD**, E=8, after GB0-SORT-V2's probe (the sort's passes call the scan, so the two are measured on
  one footing).

The three kernels are the ones described above, one 256-thread workgroup each, Hillis-Steele inside a chunk as
OpScan does.

**Built** (engine b39534058). A group of 256 threads takes a block of 2048 (E=8): REDUCE sums it; the block totals
are scanned one level up, EXCLUSIVE, so each entry is its block's offset; DOWN scans the block chunk by chunk from
that offset, carrying the running total. `2 * levels - 1` dispatches with levels counted in 2048s (1 up to 2,048, 3
up to 4,194,304, 5 past it), behind the same `scan.Plan` / `scan.record` faces, so compaction and the sort changed
nowhere. Because the carry runs through the whole block, the exclusive scan equals the inclusive one shifted, to the
bit, across a block of 2048, where it was 256; the scan guard now checks every such position.

**Measured after the build**, the guards' own timing scenes, 16 million floats, against the morning's gate on the
same machine: scan 2.6 ms -> 1.9 ms (27% faster; 49 -> 67 GB/s), compaction 6.3 and 6.5 ms -> 5.5 ms; the control, a
scale pass over the same vector, 1.1 to 1.2 ms both times. Guards on the new engine: scan 55 of 55, compaction 57 of
57, sort 58 of 58, segmented scan 80 of 80, tiled batch 10 of 10 (its 16 million scan is now three levels, against
the exact answer), guard zone 65 of 65, soak 36 of 36. The dispatch counts the guards hold changed with the levels:
a scan of 100,000 is 3 dispatches (was 5), a compaction of 100,000 is 5 (was 7), a sort of 16,777,216 is 42 (was 58).

## GB0-SORT-V2 BUILT — the radix sort's local phase ranks keys by bit masks: the sort is 2.1 times faster (2026-12-02)

**Where the sort's time went.** A pass of the radix sort (`gpu_sort.zig`) is three phases: LOCAL, where a group of
256 sorts its keys by the 4-bit digit in shared memory; a scan of the 16 x blocks table; and SCATTER. The probe
composed the sort from Haro (KernelCompile and DispatchParams, haro v0.79, RTX 3050), checked every answer against
OpSort's element for element, and timed each phase alone (ms summed over the passes, best of 5, two passes in
opposite orders, on a quiet machine; stage 1, taken under another desk's load, pointed the same way). At 16 million
keys LOCAL was 44 ms of 57: four one-bit splits, each a 256-wide Hillis-Steele scan, 81 barriers a pass.

**The new LOCAL.** The 256 threads form eight rows of 32. Each thread sets its bit in its row's mask for its digit
(a workgroup atomic OR); its rank among its row's keys of that digit is the number of lower bits set. Sixteen
threads turn each digit's eight row masks into each row's offset inside the digit, and one thread lays the sixteen
digits end to end. A key's place is its digit's start plus its row's offset plus its rank: lower threads first, so
the sort stays stable. 6 barriers a pass. It needs no subgroup operations, so it runs wherever the old one ran.

| keys | OpSort before | four splits, 4-bit x8 | splits, 8-bit x4 | **masks, 4-bit x8** | masks, 8-bit x4 |
|---|---|---|---|---|---|
| 1,000,000 | 5.995 / 3.774 | 3.890 / 3.863 | 4.495 / 4.507 | **2.067 / 2.053** | 2.764 / 2.750 |
| 4,000,000 | 14.497 / 14.563 | 14.243 / 14.355 | 17.387 / 17.596 | **6.686 / 6.717** | 10.416 / 10.492 |
| 16,000,000 | 57.705 / 57.913 | 56.366 / 56.792 | 74.477 / 75.275 | **27.888 / 27.599** | 49.216 / 49.021 |

Phases at 16 million, ms: four splits LOCAL 44.0, scan 1.5, SCATTER 8.8; masks 4-bit LOCAL 12.5, scan 1.5, SCATTER
8.8; masks 8-bit LOCAL 21.0, scan 10.6, SCATTER 5.5. Eight-bit digits halve the passes but make the table sixteen
times larger, and its scan and the wider local rank cost more than the four passes save.

**Decided on opportunity and cost (PRINCIPAL-ASSESSNOTDEFER-01):** opportunity, the sort 2.1 times faster from 4 to
16 million keys and 1.8 times at 1 million, and the sort is what argsort, sort-pairs and every GPU ordering stand
on; cost, one kernel replaced inside `gpu_sort.zig`, same bindings, same table, same scan and scatter, no caller
changes. **BUILD**, the 4-bit mask form. Built in engine 8008c352c.

**Measured after the build** (the engine's own OpSort, the probe rerun; the probe's split arms are its own copies
and serve as the control, unchanged): 1 million 2.317 / 1.792 ms, 4 million 6.824 / 6.590, 16 million 27.408 /
26.854, against 57.7 before. Guards on the new engine: sort 58 of 58, tiled batch 10 of 10, guard zone 65 of 65,
soak 36 of 36.

**What it means for SCAN-V2.** The sort's table scan is now 1.5 ms of 27.9 at 16 million keys, so SCAN-V2 buys the
sort little; its case stands on the scan itself and on compaction.

## PRINCIPAL-ASSESSNOTDEFER-01 — an improvement is decided on its opportunity and cost, never deferred until a consumer asks (2026-12-02)

The Principal, in the GPU desk's session, 2026-12-02, answering "A faster design is not built until someone needs
it. SCAN-V2 is faster but not needed today, so it waits.":

> "You have a tendency to not implement a thing until it is requested by a real case... This is an established
> practice in the agile mindset, whihc I don't totally adhere to. We are makers of a computational foundation not a
> business application with tight milestones. Our foundation must be as best as it is possible to do under the
> guidelines and logic Softanza set for itself, and no better, even the market itself, set for it. ... you should
> assess the oppootunity and the cost and decide wether Softanza needs to include it, don't pospone it for the sake
> of idelogistic opninions. Generalise this by sending it as Prinicapl (and Central) ruling that all workers should
> respect."

What it means for this desk, and for every desk the relay reaches:

1. **"No consumer asks for it yet" is not a reason** to leave a measured improvement unbuilt. Softanza is a
   foundation: its standard is the best it can be under its own guidelines, not the least a present caller needs.
2. **Decide on opportunity and cost, and write both down**: what the improvement buys, measured; what it costs to
   build and to keep; and the verdict, BUILD or NOT BUILT, with the reason in those terms.
3. **NOT BUILT stays a legitimate verdict** when the measured gain is noise, the cost outweighs it, or it breaks a
   rule Softanza set for itself -- and it says which.
4. **A deferral to an event** is reserved for what truly cannot be done yet (a missing runtime, a device, a
   decision that belongs to someone else), never for the absence of a requester.

## GPU-CALIBSHAPED-FLAKE-01 FIXED — a hidden shape counts against the store only where the store's estimate is decisive too (2026-12-02)

**The flake.** `gpu_calibration_shaped_narrated` measures a 2 x 2 grid (widths 16 and 256, corpora 1,000 and 4,000)
and then checks the store on a shape the grid never held, 64 wide by 2,000. That shape lies between a column the GPU
loses and a column it wins, so the store interpolates its ratio from four cells that each move from run to run. In
three gates it was estimated 2.28, 1.67 and 1.27 and measured 1.48, 1.26 and 1.92. The one failure (2026-12-01) was
the run whose estimate, 1.27, fell inside the margin band, against a decisive measurement of 1.92.

**The fix.** The rule already excused a measurement inside the band [1, 1.69]; it now excuses an estimate there too,
since the store cannot route with confidence on a guess at its own line. The engine reports the ratio the shaped
route decides by, `StzEngineGpuCalibEstimateShaped(op, n, d)`: measured for a measured class, interpolated for a
bracketed one, 0 where the flat line decides. The route and the estimate share one helper (`shapedLog2`), so they
cannot disagree. The hidden-check row gains a tenth field, the estimate.

**A second defect, found on the way.** When the machine had no default calibration file before the guard ran, the
guard left its own four-cell file there, and the next run kept that file as "the machine's". It now removes what it
wrote, and its last check reads both cases.

**Measured** (haro v0.79, engine b080d03b5 and the library fix after it): the guard device-free replays the failing
gate's four cells and reads 1.273 and the CPU route. Nine device runs with the new hidden check: in the eight that
reached it, the off-class check passed every time, and three had both sides decisive (measured 2.012, 2.668 and
3.465 against estimates of 1.831, 1.914 and 1.865), all three agreeing; once the grid's control moved and the guard
took its confounded path (37 of 37). The four runs on the final guard were 44 of 44 each: started with no
calibration file, nothing is left after the run; started with one, both files come back byte-identical. Nine
guards that route or calibrate (425 assertions) give the same totals as the 2026-12-01 gate.

## RADAR-CUGEO-01 (a) DECIDED — the map work's cost is in crossing into the engine, not in the math: the GPU move is EXCLUDED, one-call batch entry points are the gain (2026-12-20)

**What Radar asked** (mailbox, 2026-12-03, from NVIDIA's cuGeo library): measure the processor time of the engine's
projections and of placing points in the Niger admin-1 regions at 1 and 10 million points, and if it is large, move
it to this plane in cuGeo's pattern (planned on the host, checked cases on the GPU, the processor as fallback, a
status per point).

**Measured** on the shared engine (C:/haro-engine, stzlib aa2898dda) and haro.exe v0.86, 20,000 points over Niger's
box, 2,000 for the region test. A 1.5 GB `haro` job of another desk was running, so the per-point figures carry that
load; the ratios between rows are what the decision reads. Probe: `base/test/graphics/geo_cost_probe.haro`; the same
math with no runtime crossing: `engine/tools/geo_cost_spike.zig` (Zig, ReleaseFast, two runs).

| work, per point | through haro.exe | the engine's math alone | crossing share |
|---|---|---|---|
| project (Mercator), `stzGeoProjection.Project` | 0.64 us | 0.042 us | 93% |
| the engine call alone, parameters built once | 0.21 us | 0.042 us | 80% |
| containment, one ring of 697 vertices | 6.19 us | 1.76 to 1.95 us | about 70% |
| which of Niger's 8 regions holds a place (`IndexAt`, 9 rings, 4,198 vertices) | 13.5 us | not separable | |

At the scales Radar named: projecting 10 million points costs 6.4 s through the library and **0.42 s of math**;
placing 1 million points in Niger's regions costs 13.5 s. Both are large. **Neither is large because of the
arithmetic**: every point is one call into the engine, and a containment call copies the whole ring (697 vertices,
about 4 us) every time it is asked about one place.

**Decision, under PRINCIPAL-ASSESSNOTDEFER-01:**

- **The GPU move: EXCLUDED, on two facts.** (1) After the crossing is removed, 10 million projections are 0.42 s of
  single-thread math; the GPU would save part of that and leave the 6 s untouched. (2) The engine's geo tier is f64,
  and this plane is f32 by FACT 2 above (WGSL has no f64). An f32 projection is fine for drawing a map and wrong for
  a coordinate transform, which is cuGeo's main case (CRS transforms planned by PROJ). Re-opening that scope for a
  sub-second gain fails on cost.
- **BUILD: one-call batch entry points, on the processor.** The gain is the crossing, so the fix is a call that takes
  every point at once: a projection and its inverse over a flat list of places, with a status per point (cuGeo's one
  good idea that applies here: a point with no image is flagged, never dropped); and a locate call that takes the
  regions once, builds an index of their edges by band, and answers a region number per place. The measured
  ceilings are 0.042 us a point for projection (about 15 times the current method) and, with the edge index, a few
  edges per place in place of all 4,198.
- **Who builds it.** This desk, in the engine's geo module (`geo_projection.zig`, `ring_bridge_geo.zig`) and
  `stzGeoProjection` / `stzGeoFeatures`, with a guard that checks every point against today's one-point answer.
- **Part (b), EPSG, datum and UTM transforms,** was routed to the compass, not to this desk, and is not decided here.

**BUILT, 2026-12-20, the same day** (engine 78c115901, built and measured as 895104350 before it was rebased onto main; library and guard in the commit after it). The engine's
`geo_locate.zig` sorts each ring's edges into longitude bands and answers a containment test from the edges of the
place's band; the per-edge test moved out of `ringContains` into `ringEdgeFlips`, the same arithmetic, so the two
paths flip on the same edges. A ring wider than 179 degrees, or with an edge of 180 or more, is not banded and keeps
the plain test. Three calls reach it: `StzGeoProjectMany`, `StzGeoInvertMany` (pairs plus a flag a point, a point with
no image kept in its slot as 0, 0 and flagged 0) and `StzGeoIndexesAt` (IndexAt's answer for every place, the regions
read once), in `base/geo/stzGeoMany.haro`.

Guard `base/test/graphics/geo_many_narrated.haro`, **13 of 13** on haro.exe v0.86 with this desk's engine
(D:/stz_spmv2 at 895104350): every answer equal to the one-point answer, bit for bit, on 5,988 places over Niger
(points just north and south of every 7th vertex among them), 19,481 over the two-country fixture (a shared border,
Arda's lake, Berea's two parts), and 2,555 places projected and inverted in Mercator and in a rotated orthographic
where 1,288 have no image. Zig tests: the banded test agrees with the plain one on 40,697 places around a 697-vertex
ring. The engine's geo tests pass 12 of 12, and the map-defects guard 41 of 41.

| 29,940 places over Niger, best of two alternated turns | one call a place | one call | gain |
|---|---|---|---|
| which region holds a place | 14.1 us | 0.21 us | **69x** |
| project (Mercator) | 1.11 us | 0.18 us | **6.2x** |

A million places located: 14 s became 0.2 s. Ten million projections: 11 s became 1.8 s, of which the math is
0.42 s and the rest reading and writing the lists. Not run: `geo_features_narrated.ring`, `geo_sphere_narrated.ring`
and `geo_map_narrated.ring` stop before their first check, on a statement Haro refuses in their own `chk` helper
(Rule A, a bare global), with no engine call made.

## RADAR-AGENTKERNEL-01 DECIDED — NOT BUILT: this plane already has the post's discipline, and its one fixed network is already a single specialized chain whose remaining gap a generator does not reach (2026-12-20)

**What Radar asked** (mailbox, 2026-12-15, from Ostroukhov's post of 2026-12-12): study an agent writing the code for
one fixed small network, checked against frozen reference outputs on a wide test set, and compare its speed and
size with the hand-written path. The post's agent replaced MLIR's generic lowering of one game network and ran
6.8 times faster in 1/60 of the machine code; 2 of 13 broken versions of its own checker passed until it fixed them.

**Read against this plane's own record** (every figure below is measured, and cited by section):

- **The discipline is here already.** The kernel foundry (GK, GK2b-GK2f) judges every kernel variant against a
  reference at the asked shape AND a hidden odd shape, and plants a broken sibling the checker must refuse (GK2c's
  attention family); GT0 fuzzes random kernels against the interpreter and found four defects on its first run. The
  backbone's ground truth is a frozen numpy forward of a synthetic BERT (cosine 0.999999986), independent of both
  engine paths. The post's check of the checker is routed to Testoor separately by Radar.
- **The fixed network is MiniLM's resident backbone, and it is already specialized.** One upload, one batched submit,
  one readback; 50 dispatches a forward since GQ1. A dispatch costs about 9 us (GQ1's measurement), so all of them
  together are about 0.45 ms of a 5 to 8 ms forward. Fusing GELU into its matmul was built, measured as noise, and
  removed (GK4); add-LayerNorm and softmax cannot fuse by structure (GK4); narrower tiles were refused (GK2f).
- **What remains is the matmul kernel's own rate**: reg4s near 1 TFLOP/s against cuBLAS's 2.2 on the down-projection
  (GK2f). A whole-network generator emits the same matmuls; it does not change how fast one runs.
- **The post's 6.8x was measured against a generic compiler lowering**, the thing this plane never had: its kernels
  were written for their shapes from the start. That baseline does not exist here, so the gain does not transfer.

**Verdict: NOT BUILT, because the gain is bounded by measurement.** At most about 0.45 ms of dispatch overhead is
left to a generator, under 9% of the forward, and GK4 showed that removing six dispatches is not distinguishable
from noise on this machine. The effort that would move this network is the matmul rate (the GK2 line), not a
generator around it.

## GS3 DECIDED BUILD — the force layout on the GPU: 100 times faster at 10,000 nodes, routed above a measured size (2026-12-20)

**What was measured** (`base/test/graphics/force_gpu_probe.haro`, haro.exe v0.86, RTX 3050, this desk's engine;
nothing heavy running). The same graph (three formula-built links a node), the same golden-angle seed and the 160
rounds `stzGraphCanvas._LayoutForce` asks for, through the engine's `graph_layout.force` (the processor, what the face
calls today) and through `graph_layout_determinism.ring`'s kernel taking its parameters as the plane's kernels do,
all 160 rounds in one batch, one upload and one read-back (the second of two runs, device already awake):

| nodes | processor | GPU | gain | mean edge length, processor / GPU (ideal k) |
|---|---|---|---|---|
| 200 | 11.7 ms | 9.0 ms | 1.3x | 244.1 / 245.1 (70.7) |
| 1,000 | 224 ms | 29 ms | 7.6x | 182.9 / 181.7 (31.6) |
| 2,000 | 897 ms | 56 ms | 16x | 160.4 / 160.2 (22.4) |
| 5,000 | 6.40 s | 0.111 s | 58x | 142.1 / 141.7 (14.1) |
| 10,000 | 24.2 s | 0.238 s | **102x** | 122.9 / 122.8 (10.0) |

**What the numbers say.** The processor's cost grows with the square of the node count, as the algorithm does; the
GPU's grows far slower. Below a few hundred nodes the two are even; from 2,000 the GPU wins even when it must first
start the device (224 to 299 ms cold, measured in this plan's device-init section). The two layouts are equally good
by the measure the algorithm optimises (mean edge length within 0.8% at every size) but are NOT the same picture:
the GPU's division and square root round differently from the processor's, and 160 rounds of a force simulation
carry that difference to a different arrangement (a node's two places up to 95 to 190 units apart). On one card
the GPU layout is the same bytes in every run (`graph_layout_determinism.ring`, four processes).

**Decision, under PRINCIPAL-ASSESSNOTDEFER-01: BUILD.** The opportunity is large and measured (a 10,000-node graph
from 24 s to a quarter of a second; 5,000 from 6.4 s to 0.11 s), and the cost is small: the kernel exists and is
guarded, and the plane's seam rules (threshold before the device, counted refusal, the processor kept as the
reference) are already written. How it is built:

- in the engine, beside `graph_layout.force`, as a silent seam: the GPU only at or above a node count measured per
  adapter with the cold start counted (about 1,500 on this machine), the processor below it and on any refusal;
- the processor stays the reference, so a graph below the line draws exactly as today: every picture in the
  graphics desk's guards is far below it;
- a face option that forces the processor (`:Device = :CPU`) for a caller who needs the same bytes on every
  machine, since a large graph laid out on the GPU is a different, equally good arrangement;
- a guard: layout quality within a band of the processor's at every size, the same bytes in two runs on the GPU,
  the route taken and refused counted, and the line honoured.

**Owner.** The plan names GS3 the graphics desk's (`graph_layout.zig`, `stzGraphCanvas`); this desk proposes to build
it and has told that desk before touching its files.

**BUILT, 2026-12-20, the same day, on the Principal's "Build it now"** (GPU-GS3-FORCE-01 was sent to the graphics
desk first and had no answer yet). `engine/src/graph_layout_gpu.zig` runs `graph_layout.force`'s round as one GPU
thread a node, all rounds in one batch, the cooling schedule computed by the processor's own expression; the graph
library opens its own wgpu device lazily (the stats precedent) and the loader names the runtime. The route sits in
the bridge, so `graph_layout.zig` is unchanged. Lines: **1,500 nodes while the device is closed, 300 once it is
open**, settable (`StzEngineGraphForceGpuSetMinNodes`). `StzEngineGraphLayoutForceOn(..., nMode)`: 0 the line decides,
1 the processor always, 2 the device whenever it can. `stzGraphCanvas` takes `:Device = :CPU`.

**Older engines keep working**: the loader asks for the runtime call inside a try, and the canvas falls back to
`StzEngineGraphLayoutForce` when `ForceOn` is missing, so a program on an engine built before GS3 loads and lays out
on the processor as before. Found by running the graphics guards on the shared engine before committing: the first
loader stopped every program there at load.

Guard `base/test/graphics/graph_force_gpu_narrated.haro`, **14 of 14** (haro.exe v0.86, this desk's engine built from
d408c8266): 200 nodes stay on the processor with its bytes and the device unopened; 2,000 nodes run on the GPU, the
same bytes twice, mean edge length 160.11 against the processor's 160.38 (within 2%), every coordinate finite; 700
nodes take the warm line; an unreachable line gives the processor's bytes; a 1,600-node canvas lays out on the GPU
and `:Device = :CPU` keeps it on the processor; 5,000 nodes 4.46 s against 0.17 s through the bridge (26x).
`gg2_graphcanvas.ring` passes and writes byte-identical pictures on the shared engine and on this one (every picture
in it is under the line). Not run: `gg_layout_binding.ring` and `graph_plane_narrated.ring` stop before their first
check on Haro's Rule A refusal in their own `chk` helper, on either engine.

## RADAR-SLOPEKERNEL-01 (b) BUILT — the checker's band follows the output's scale (2027-01-01)

**The defect** (Radar, 2027-01-01): the band was an absolute difference alone (`d <= band`), so a right kernel whose
values reach the thousands was refused with the default band of 0.000001 for one f32 rounding step (at 4,694 a step
is 0.000488).

**The rule now**: an element passes when its gap is within `band + 4 * 2^-23 * max |reference|`, the band plus four
rounding steps of the output's SCALE, its largest reference value at that shape. **Not the element's own value**: the
first build used the element's, and Radar's right kernel was still refused, at element 78 instead of 2 -- an element
near 50 made by large terms that cancel carries those terms' rounding. Result slot 22, and `:steps` in the face's
report, give the largest gap in rounding steps of that scale: a right kernel reads about one, a wrong one thousands.

Built in the Rust checker (`rust/gpu/ops/src/verify.rs`, compiled into stz_gpu, stz_stats and stz_neural) and, the
same lines, in the Zig one kept for the S5 comparison (`src/gpu_verify.zig`), each with a unit test of the cases:
one step at 4,694 passes, ten steps is refused, 1 against 1.00001 is refused in an output of small values, a small
element beside large ones passes within their rounding, 1 against 1.01 there is refused. The host contract states
the rule (sections 3 and 5).

**Checked** on stz_gpu built from Rust (this desk's engine, D:/stz_spmv2) and haro.exe v0.103: Radar's probe --
the right kernel on large values now `verified` at the default band, the wrong kernel against the right one still
`mismatch` at element 1; and the checker's guards, **240 of 240**: verify 39, puzzles 95, foundry 27, foundry
matmul 31, fuzz 23, sanitizer 25. The broken siblings are wrong by 1.0 (matmul) and by 0.1% of the value
(attention), far outside four steps. **Not run**: gpu_foundry_attention_narrated.haro and
gpu_umap_knn_foundry_narrated.haro, which load the neural and stats libraries -- not rebuilt here, because D: had
10.3 GB free against the builder's 11 GB floor; they run when the shared engine takes the change.

## NEXT — after the charge (written 2026-10-28): from a checked teaching tool to a production GPU layer

**Where the plane stands.** The charge GK3 to KP3 is through. A kernel can
be described, transpiled, interpreted, checked at a hidden shape, placed
under measured roofs and taught as a puzzle, in the desktop engine and in
a browser. The reader's account is `SOFTANZA_GPU_KERNELS.md`. What is
missing is documentation outside this folder, testing a production team
could rely on, and the capabilities that separate this layer from CUDA.

**The ceiling, named before the plan.** WebGPU cannot reach tensor cores,
asynchronous copies or several GPUs, and reaches warp-level operations
only where an adapter offers subgroups. Matching CUDA's peak through
WebGPU alone is not a goal this plan can reach. The goal is **portable
kernels that are checked, measured, and within a KNOWN distance of the
vendor libraries on the shapes Softanza uses**. The distance is measured
first (GC0), and the second backend (GV0) is gated on it.

**The rungs, in order.** Each has a kill line written now, before it is
measured. A rung that crosses its kill line is recorded and closed, as
GK4 was.

| rung | what | done when | kill line | owner, and what it waits on |
|---|---|---|---|---|
| **GD0** | documentation: this folder's design document; the site's GPU guide and atlas; a book chapter | the design document exists (done, 2026-10-28); the site and book desks have the request | none | the site and book desks, through Central |
| **GT0** | a random-kernel fuzz: descriptions generated from the grammar, transpiled and interpreted, compared on the device; seeded, counted, a fixed budget per run | a guard runs N generated kernels of every line kind and prints how many agreed, how many were refused, and each disagreement with its seed | none: a disagreement is a bug, not a reason to stop | this desk |
| **GT1** | the guards on main's library under Ring++, not on the vehicle's overlay | every GPU guard runs from a checkout of main under `rnxc` | none | waits on the Principal's ruling on the library's Rule A migration |
| **GT2** | a platform matrix: AMD, Apple, Linux; Chrome, Edge, Firefox, Safari | the guards and the edge proof pass, or each failure is named, on each machine | none | waits on machines only the author can provide |
| **GT3** | a long run: a backbone forward and the checker repeated for an hour | memory and handle counts are flat; a lost device is reported and recovered, not crashed | none | this desk. SHORTENED 2026-11-06 (see GT3 STATUS): minutes, no backbone forward, a destroy-based loss; both conditions met at that scale |
| **GZ0** | the interpreter as a sanitizer: a shared-memory race, a read past a shared array and a barrier not every thread reaches are reported with the line that caused them | each defect class has a negative puzzle that the sanitizer names and the device does not | if a race the device shows is missed, the sanitizer is wrong and is fixed before it ships | this desk |
| **GC0** | MEASURED 2026-10-28 (see GC0 STATUS): the distance to cuBLAS: the foundry's matmul against the vendor's, same laptop, same shapes, both clocks | a table of ratios on MiniLM's shapes and on square shapes from 256 to 4,096 | none: the number is the deliverable | needs a benchmark-only tool on the machine (PyTorch or a cuBLAS sample); the no-new-dependency rule makes that the author's call |
| **GL0** | the language grows: integer and vector types, atomics, 2-D and 3-D grids, a general bounded loop, branches | each admission has a puzzle, a refusal list, and agreement between both readers | an admission that the interpreter cannot mirror exactly is refused | this desk; after GT0, so the fuzz covers each admission as it lands |
| **GL1** | subgroup operations where an adapter offers them, with the interpreter's own reading of them | a reduction measured faster with subgroups than with shared memory, on an adapter that offers them | no gain on the clock: recorded and removed, as GK4 | waits on an adapter that offers subgroups; neither on this machine does |
| **GB0** | the library layer: convolution, scan, sort, top-k, segmented reductions, sparse-dense product, each through the foundry and the checker | each op has a CPU reference, a hidden shape, a roof fraction and a route | an op whose GPU route never wins on any measured shape is not routed | this desk; each op is a rung of its own |
| **GQ0** | CLOSED 2026-11-15 BY ITS KILL LINE (see GQ0 STATUS): recorded submission: a forward's dispatches recorded once and replayed, the role CUDA graphs play | the backbone forward's submit cost measured before and after | under 10% of the forward: recorded and closed | this desk |
| **GQ1** | DONE 2026-11-15 (see GQ1 STATUS): Q, K and V merged, kept by measurement at short inputs; no general planner: a fusion planner that merges passes only where the dispatch count AND the clock agree | a merged pair kept by measurement, or the planner closed with its numbers | GK4's rule: within the clock's noise, removed | this desk; after GQ0 |
| **GV0** | a second backend for the hardware ceiling: Vulkan with cooperative matrices, reaching tensor cores on NVIDIA, AMD and Intel, under the same description and checker | a matmul measured through it against the WebGPU route and against cuBLAS | GC0 shows the WebGPU route within 2x of cuBLAS on Softanza's shapes; or the build needs an external SDK (G6's K2 invariant: SPIR-V must come from this repository's own code, the way WGSL does) | the Principal decides whether to open it, after GC0 |

**Owed before any of these, and not this desk's alone:**

- **PERCEPTGATE-KP3**: one of puzzles 9 to 12 worked by a person, with a sentence -> the author.
- **DOOR-GUARD-RPP**: the agent door guard is not Rule-A clean and still names `ring` -> the render desk, routed 2026-10-28.
- **NEURAL-GUARD-RPP**: the backbone guard reads `nPass` bare -> the neural desk, routed 2026-10-28.
- **DOC-GATE-RUN**: the documentation gate loads main's library and cannot run under `rnxc`. The KP and GK public methods were read against its rules by hand on 2026-10-28: three briefs over 140 characters, one stray block and one undocumented parameter were fixed. A machine run is owed when GT1 lands.

**GK2d, added by GC0's table**: the foundry gains larger register tiles (8 x 8 per thread), vec4 loads and double-buffered shared tiles, each a variant under the checker; done when reg4's successor halves the f32 distance at 1024 and above; killed if no variant beats reg4 by the foundry's margin.

**GK2e, added by GK2d's table**: split-K for the narrow, deep products (130 x 1536 x 384 has 18 workgroups of 64 x 64), as two passes under the checker; killed if the two passes cost more than they save at MiniLM's shapes.

**This desk's order**: GT0, GZ0, GC0, GK2d and GK2e (done 2026-10-28, see their STATUS sections above; GK2e measured and kept out of the backbone; GK2f's narrow tiles measured and refused), then GL0, which started
2026-10-28 (its first five admissions, `when`, ints, vectors, buffers of vectors and atomics, are in the GL0 STATUS sections above). GT0 comes first because every later rung adds
grammar, and a fuzz that already exists covers each addition the day it
lands.
