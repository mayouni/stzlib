# Softanza GPU kernels: the design

*Written 2026-10-28 by the GPU desk, after the charge GK3 to KP3. This is
the reader's document. The dated record of how each piece was built, and
what measuring it found, stays in `SOFTANZA_GPU_PLAN.md`. Where the two
disagree, the code is right and this file owes a correction.*

## 1. What this is for

Softanza lets a person **describe** a GPU kernel in a few lines and have
the engine do everything else: write the shader, check it against a
reference it did not write, refuse it by name when it is wrong, and say
how close it runs to what the machine allows.

The same description serves three readers:

| reader | what it does with the description |
|---|---|
| the transpiler | writes a WebGPU (WGSL) compute kernel from it |
| the interpreter | runs it on the CPU, a workgroup at a time, as the reference |
| the learner | works it as a puzzle in a browser, graded by the same checker |

The goal is not to be a second CUDA. It is to make a GPU kernel something
a person can **read, trust and measure**, on any GPU WebGPU reaches,
including the one in a browser.

## 2. The pieces, and where they live

```
  a description (text, or a stzKernelMaker)
      |
      +-- gpu_wgsl.zig: one parser
      |       +-- the transpiler: WGSL, run by stz_gpu (wgpu-native) or the browser's WebGPU
      |       +-- the interpreter: the CPU reference, and the path when no GPU exists
      |
      +-- gpu_verify.zig: the checker (visible shape, hidden shape, NaN margin, floors, roofs)
      |
      +-- stzKernelPuzzle.haro and courses/kernel-puzzles: twelve puzzles, two runners
```

| file | holds |
|---|---|
| `engine/src/gpu_wgsl.zig` | the grammar's one parser, the transpiler, the interpreter, the roof kernels |
| `engine/src/gpu_verify.zig` | the checker and its result slots |
| `engine/src/gpu.zig` | the device, its features, calibration, GPU-or-CPU routing |
| `engine/src/gpu_ops.zig`, `gpu_foundry.zig` | the op library, the matmul variants, the foundry that times them |
| `engine/src/gpu_scan.zig` | GB0's prefix scan: blocks, scanned totals, offsets, in one submit |
| `engine/src/gpu_compact.zig` | GB0's stream compaction: flags, an exclusive scan of them, a scatter, the count |
| `engine/src/gpu_sort.zig` | GB0's stable radix sort: keys, key-value pairs and the argsort, four bits a pass |
| `engine/src/gpu_spmv.zig` | GB0's CSR sparse-dense product: a thread a row for short rows, a workgroup a row for long ones, and the dense-matrix form |
| `engine/src/gpu_segscan.zig` | GB0's segmented scan and segmented reduction: the scan over (flag, value) pairs, then the compaction of each segment's last element |
| `engine/src/neural_backbone.zig` | the resident MiniLM forward on the GPU, with f32 or f16 weights |
| `engine/src/stz_wasm_entry.zig` | the same grammar compiled for the browser |
| `base/gpu/stzKernelMaker.haro` | the library's face over the grammar |
| `base/gpu/stzKernelPuzzle.haro` | a puzzle: its facts, its data, its grading |
| `base/gpu/stzGpu.haro` | the device face, with `VerifySpec` and `VerifySpecWith` |
| `base/education/program/courses/kernel-puzzles/` | the course, twelve exercises, the browser runner |
| `base/test/gpu/` | the guards |

The grammar lives in the engine and is written without an allocator, so
the browser build gets **the same code**, not a port of it.

## 3. The kernel language

A description is a set of lines. A value is a 32-bit float, a 32-bit
int (GL0), a vector of two to four floats (GL0) or, in a condition, a truth
value. Names fold to lower case, as
Ring does.

### 3.1 The elementwise kernel

```
in a
in b
scalar alpha
out c
body { @c = alpha * @a + @b }
```

| line | meaning | limit |
|---|---|---|
| `in NAME` | an input vector, read as `@NAME` | 5 inputs |
| `scalar NAME` | a parameter, read by its bare name | 14 scalars |
| `out NAME` | the one output vector | exactly 1 |
| `body { @out = expression }` | what each thread computes | one assignment |
| `guard { condition }` | when a thread may write; `guard none` removes the default | 1 guard |

One thread runs per output element. Without a guard line, the engine's
default guard keeps every thread inside the output.

**Inside an expression** a description may use:

- **declared names**: `@a` for the input at this element, `alpha` for a scalar;
- **the position**: `@i` is the element index, `n` the element count;
- **a neighbour**: `@a[expression]` reads another element, and reads 0
  outside the vector;
- **a bounded sum**: `sum(k, from, to, expression)` adds the expression
  for `k` from `from` up to, but not including, `to`; a sum cannot sit
  inside another sum (the general loop, with a state and an early stop, is
  `iterate`, 3.1f);
- **arithmetic**: `+ - * / %`, parentheses, numbers; every number is an
  f32 in the kernel (`3 / 4` is 0.75, written `3f / 4f`);
- **functions**: `abs min max sqrt exp log sin cos tan tanh floor ceil
  pow clamp sign fract round mix smoothstep step atan2 asin acos
  inversesqrt length distance`;
- **a choice** (GL0): `when(condition, a, b)` is `a` where the condition
  holds and `b` where it does not, anywhere a value may stand, nested if
  need be: `@c = when(@a > 0, @a, 0)`;
- **in a condition only** (the guard line, and a `when`'s first
  argument): `< <= > >= == !=`, `and`, `or`, and parentheses around a
  condition. `and` beside `or` needs parentheses, as WGSL requires:
  `(A and B) or C`.

**A condition's shape.** A condition is comparisons between values,
joined by `and` and `or` and grouped by parentheses. A comparison is not
a number and a number is not a condition: `(@a > 0) * 2`, `max(@a < 0,
1)` and `guard { @a }` are refused. WGSL types a comparison as a truth
value, and until GL0 those three reached the device and failed there in
the compiler's words. Both readers now read the shape from the source
with one routine, before either compiles it, so they cannot disagree on
it.

### 3.1b Whole numbers (GL0)

```
in a int
out c int
body { @c = (@a * 1664525 + 1013904223) % 1000 }
```

A declaration ends with its type: `in a int`, `scalar k int`, `out c int`;
nothing, or `float`, is a float. Every operation on ints is an int's: `/`
drops the remainder, `%` keeps the dividend's sign, and a product past
2,147,483,647 wraps around, as on every CPU. Divided by zero, an int gives
the dividend and its remainder 0, as WGSL says.

**A number without a decimal point takes the type of the value it meets**,
and so do the counting names `@i`, `n`, `@l`, `@g`, `@lx`, `@ly`, `@row`,
`@col`, a sum's variable and the tiles variable. In `@k + 1`, the `1` is an
int; in `@a + 1` it is a float. Meeting nothing, it is a float, which is
what every description before GL0 meant: `3 / 4` is still 0.75. A number
with a decimal point is a float.

**An int and a float never meet without saying so**: `@k + 0.5` is
refused; write `float(@k) + 0.5` or `@k + int(0.5)`. `int(x)` goes toward
zero and saturates at 2,147,483,520 (the largest float below 2^31) and at
-2,147,483,648; a NaN gives -2,147,483,648, as the device does. `abs min
max clamp sign` and `when` take either type; every other function takes
floats. A shared array and `@acc` hold floats.

**The buffers stay floats.** An int input is read through `i32(...)` and an
int output written through `f32(...)`, so a value crosses exactly up to
16,777,216. An int's arithmetic inside the kernel is exact over its whole
range.

### 3.1c Vectors (GL0)

```
in nx
in ny
in nz
scalar sx
scalar sy
scalar sz
out c
body { @c = max(dot(normalize(vec3(@nx, @ny, @nz)), normalize(vec3(sx, sy, sz))), 0) }
```

`vec2`, `vec3` and `vec4` hold two to four floats. Inside a kernel they
are values; an input or the output may hold them too (3.1d).

| written | means |
|---|---|
| `vec3(@x, @y, @z)` | a vector from numbers; `vec4(v2, 1, 0)` from a vector and numbers; `vec3(1)` one number spread |
| `v.x`, `v.zyx` | one component, or several in any order (`x y z w`) |
| `v + w`, `v * 2` | component by component; a number meeting a vector is spread across it |
| `sin(v)`, `max(v, w)`, `mix(v, w, 0.5)` | every float function, component by component; its arguments have one type, except mix's weight |
| `dot(v, w)`, `length(v)`, `distance(v, w)` | a number |
| `normalize(v)`, `cross(v, w)`, `reflect(v, n)` | a vector (cross: two vec3s) |
| `when(c, v, w)` | one vector or the other |

A vector is not compared whole (compare `v.x`, or a `dot`), does not stand
where a number is needed (a number output, an index, a sum's body), and
holds floats (`vec2(@k, 1)` with an int `k` is refused).

### 3.1d Buffers of vectors (GL0)

```
in p vec2
scalar c
scalar s
out q vec2
body { @q = vec2(c * @p.x - s * @p.y, s * @p.x + c * @p.y) }
```

A declaration may end with `vec2`, `vec3` or `vec4`. Such a buffer holds N
floats per element, side by side and packed: element i is floats N·i to
N·i + N - 1. `@p` is the element's vector, and `@p[k]` another element's,
with a zero vector outside the buffer. The body of a `vecN` output must give
a `vecN`. A scalar is always one number.

**The engine reads the widths, once.** Every host sizes its buffers from
`stz_gpu_spec_in_width` and `stz_gpu_spec_out_width`, never from its own parse
of a declaration. That includes the checker, the fuzz, the Ring face
(`InputWidth`, `OutputWidth`) and the browser runner. Each sizes the output
n·W floats with the NaN margin after it, keeps one mask byte per element,
and names a mismatch by element.

In Ring, `TakesVectorOf(:p, :vec2)` and `ReturnsVectorOf(:q, :vec2)` declare
them. An input of vectors is bound as a list of rows, `[ [ x, y ], ... ]`,
and the output comes back flat, W numbers per element, as a device download
does. `UploadQ` takes rows too, and `ApplyQ` chains count elements by each
kernel's widths.

**Ints are not in this.** An `int` buffer still crosses as f32, exact to
16,777,216, because the values reach the engine from Ring as numbers; a real
`i32` buffer would only move the conversion. Atomic outputs (3.1e) are the
one i32 buffer, because `atomic<i32>` needs it.

### 3.1e Counters many threads write (GL0)

```
in a
out h atomic 13
body { @h[@a] += 1 }
```

`out h atomic 13` is 13 i32 counters, and the body adds to one of them:
`@h[index] += value`, or `max=` to keep the larger, `min=` the smaller. The
transpiler writes WGSL's `atomicAdd`, `atomicMax` or `atomicMin` into an
engine-made `array<atomic<i32>>`. An index outside the counters is dropped.
`+=` counters start at 0, `max=` at -2,147,483,648, `min=` at 2,147,483,647,
and every host fills them so. The value is an int; **an index that meets no
type is an int too**, unlike an ordinary index: as an f32, `@h[@i % 55]` lost
threads, because the device's float `%` gave 55 for some multiples of 55.

Add, max and min on ints give one answer in any order, so the interpreter's
counters are the device's, bit for bit, however the threads arrive. The
output is the counters, SIZE of them, whatever n is. In Ring,
`ReturnsAtomic(:h, 13)` declares it; a buffer of counters downloads as ints
and is refused as the input of a next kernel.

An int `/` is written `stz_div(a, b)`, as `%` is `stz_rem(a, b)`. Between two
literals WGSL folds `1i / 0i` when the kernel is made and refuses it, where
the language's answer is the dividend.

### 3.1f The general bounded loop (GL0)

```
in a
out c
body { @c = iterate(k, 0, 40, s, 0.5, s * 2, s >= @a) }
```

`iterate(k, from, to, s, init, step)` runs a **state** `s`. It starts at
`init`; on every pass `k` counts up from `from` and `s` becomes `step`; the
value is the state when the loop ends. With a seventh argument, `stop`, a
condition read **after** each pass, the loop ends early with that pass's
state. `sum(k, a, b, e)` is the special case `iterate(k, a, b, s, 0, s + e)`.

- **The state is a float, an int or a vector** (`vec2` to `vec4`), the type
  of `init`. An `init` that meets no type is a float, as every untyped number
  is; write `int(0)` to start an int state. The step's value must have the
  state's type (an untyped number adopts it), and the variable `k` takes it
  when they meet, as `@i` does: in an int loop `k / 2` truncates.
- **The bounds** are ints; an untyped one is, and a float one is cut toward
  zero as `i32()` does. The trip count is `to - from`, wrapping as an i32,
  clamped to 0 .. 4096: **a loop runs at most 4096 times**, so every kernel
  ends. A literal span past the cap is refused by name; a data-dependent one
  is clamped, and a negative or empty one runs no pass and leaves `init`.
- **`k` and `s` are bound in `step` and `stop` only**: after the loop they
  are unknown names. Neither may be a declared name, `@i` and its kind, or
  the other; and **a loop inside a loop is not admitted** (one level, as
  `sum` always was).
- **A check-before form starts differently from a stop**: a stop is read
  after a pass, so the first state is never checked; a loop that looks first
  starts at its own first value (puzzle 18's second answer starts at 1 where
  the stop form starts at a half).

On the device it is a `var`, a `for` that runs the clamped trip count, and
an `if (stop) { break; }`, all in the prelude before the expression; in a
group kernel it may sit in a stage, before the barrier (the device's compiler
accepts a data-dependent `break` there, verified). The interpreter keeps the
counter, the passes left and up to four state words in a frame. Every
thread runs its own copy: a group is held up by its slowest thread.

### 3.1g The 3-D grid (GL0)

```
in a
scalar w
scalar d
scalar p
out c
width w
depth d
body { @c = when(@slice > 0, @a - @a[@i - p], @a) }
```

A `depth` line after `width` (3.2) makes the output a **stack of slices**,
each a `width` grid: a volume. A thread finds its place by three names:
`@slice`, which grid it is in, and `@row` and `@col`, its row and column
**inside that slice**. `@i` is still its place in the whole volume, and a slice
holds `n / depth` elements, so the same cell one slice back is `@i - p` when
`p` is that size.

- **`depth` is a number of one or more, or a declared scalar** that holds a
  whole number above 0, as `width` is. A depth of one is the 2-D grid it
  always was.
- **A group is a 16 x 16 tile of one slice**, never a tile straddling two.
  The groups run slice by slice, so the dispatch is the same
  `ceil(n / 256)` groups in x and **the host contract does not move**: the
  numbers `gpu_host.zig` owns are untouched. The cost is one rule on shape:
  `n` must be a whole number of slices of whole tiles, `n = width * rows *
  depth` with `rows` a multiple of 16, and a run that is not is refused by
  name (`'1536 elements are not 2 whole slices of 16-row tiles of width 32'`).
- **`@slice` needs a `depth` line, and a `depth` line needs a `width` line**;
  `slice` is a reserved name, as `row` and `col` are.
- **The groups' own memory keeps its meaning**: `@lx`, `@ly`, shared arrays,
  stages, reduces and tiles work in a volume as they do in a grid, one slice
  at a time (the tiled product of 3.2 is a volume of depth one).
- **A read outside an input is 0, as everywhere**, so `@a[@i - p]` in the
  first slice reads nothing and `@a - @a[@i - p]` needs no branch.

**Give an index its size exactly.** On the RTX 3050 a float division is a
multiplication by a reciprocal, and fused with a subtraction it keeps the
reciprocal's error: for 1,536 elements in 3 slices, `@a[@i - n / d]` reads
`@a[0]` where `@a[1]` was meant (the index is 0.99999, and an index
truncates). The Intel iGPU divides exactly, and the interpreter always does,
so the interpreter cannot see it and the checker, which runs the device
against it, can. Pass the size as a scalar, as puzzle 19 does, or divide ints
(`int(n) / int(d)` is `stz_div`, exact).

On the device the prologue is `per = p.n / depth`, `tps = per / 256`,
`slc = g / tps`, then the tile's row and column inside the slice, and
`i = slc * per + row * width + col`. The interpreter keeps the slice in the
thread. The fuzz's grid kind (kind 11, mask bit 14) writes volumes of one to
four slices and its control reads the slice stride as the tiles per slice.

### 3.2 The group's own memory

A GPU runs threads in **groups** of 256 that share a small fast memory.
These lines describe it. They are what a tiled matrix product needs.

| line | meaning |
|---|---|
| `shared NAME SIZE` | an array of SIZE floats the whole group shares: at most 4 arrays, 1,024 floats each, 16 KB in all |
| `stage { @t[index] = value }` | every thread writes one slot, then the group waits for all of them |
| `reduce NAME sum` (or `max`, `min`) | folds the array into its first slot; the size must be a power of two up to 256 |
| `tiles VAR { count }` | the group lines after it repeat `count` times, with `VAR` counting from 0 |
| `accumulate { @acc = expression }` | a running value per thread, carried across the tiles |
| `width w` | the output is a 2-D grid `w` wide, and each group is a 16 x 16 tile of it |
| `depth d` | the output is `d` such grids, a volume; each group is a tile of one slice (3.1g) |

At most 12 group lines in one description. The names they add:

| name | is |
|---|---|
| `@l` | the thread's place in its group, 0 to 255 |
| `@g` | the group's number |
| `@lx`, `@ly` | `@l` as a column and a row inside a 16 x 16 tile |
| `@row`, `@col` | the output element's row and column (inside its slice, in a volume); needs a `width` line |
| `@slice` | the slice of a volume the element is in; needs a `depth` line |
| `@acc` | the accumulator; readable once an accumulate line exists |
| `@t[index]` | one slot of a shared array |

The tiled matrix product of puzzle 10, whole:

```
in a
in b
scalar k
scalar w
out c
width w
shared ta 256
shared tb 256
tiles t { k / 16 }
stage { @ta[@ly * 16 + @lx] = @a[@row * k + t * 16 + @lx] }
stage { @tb[@ly * 16 + @lx] = @b[(t * 16 + @ly) * w + @col] }
accumulate { @acc = @acc + sum(j, 0, 16, @ta[@ly * 16 + j] * @tb[j * 16 + @lx]) }
body { @c = @acc }
```

### 3.3 What the language refuses, and why

A refusal names its cause in words a learner can act on. The transpiler
and the interpreter refuse the same descriptions with the same words,
because they share one parser.

| refused | why |
|---|---|
| an unknown name or function | the whitelist is the grammar |
| a stage that reads the array it writes | the threads would race; stage into a second array |
| a tiles count that could differ between threads | every thread must reach every barrier: scalars, `n` and numbers only |
| `@row` or `@col` without a `width` line | they have no meaning in a 1-D kernel |
| `@slice` without a `depth` line | there is one slice, and none is named |
| a `depth` line without a `width` line | the slices are width grids |
| `depth 0`, or a depth that is not a declared scalar or a number | a volume holds at least one slice |
| elements that are not whole slices of whole tiles | `n = width * rows * depth`, `rows` a multiple of 16 |
| a shared array read without an index | a slot is the unit, as in `@t[@l]` |
| a reserved name used as a user name | `i n l g lx ly row col slice acc` belong to the language |
| `and` beside `or` without parentheses | WGSL refuses it in a browser; write `(A and B) or C` |
| an int and a float meeting, `@k + 0.5` | WGSL has no silent conversion; write `float(@k)` or `int(0.5)` |
| a float function on an int, `sqrt(@k)` | write `sqrt(float(@k))` |
| a float into an int output, or an int into a float one | write `int(...)` or `float(...)` |
| a whole number past 2,147,483,647 meeting an int | it is not an int |
| a type word other than `int` or `float` | a declaration ends with its type, or with its name |
| a vector where a number is needed, `@c = vec3(...)` | reduce it: `.x`, `dot(...)`, `length(...)` |
| a vector compared whole, `v > 0` | compare a component or a dot |
| two widths meeting, `vec2(...) + vec3(...)` | a vector meets one of its own width, or a number |
| a number given to a function beside a vector, `min(v, 0)` | WGSL has one type per call: `min(v, vec2(0))` |
| a component past the width, `vec2(...).z` | a vec2's letters are `x y` |
| a vecN output given another value, `@q = 1` | the output holds vecNs |
| a scalar declared a vector, `scalar s vec2` | a scalar is one number |
| a float added to a counter, `@h[k] += 0.5` | an atomic output holds ints |
| a counter assigned or stored, `@h = 1`, `@h[k] = 1` | it is written `@h[k] += value`, `max=` or `min=` |
| an index into a plain output, `@c[@i] += 1` | declare it `out c atomic SIZE` |
| `iterate` with other than 6 or 7 arguments | `iterate(k, from, to, s, init, step[, stop])` |
| a variable or state that is a declared name, or both the same | two fresh names |
| a literal span past 4096, `iterate(k, 0, 5000, ...)` | a loop runs at most 4096 times |
| a loop inside a loop, or a `sum` inside `iterate` | one level only |
| a step whose type is not the state's | convert it: the state is a float, an int or a vecN |
| a stop that is a number, or a vector bound | the stop is a condition; a bound is a number |
| a comparison used as a number, `(@a > 0) * 2` | on the device a comparison is a truth value; write `when(@a > 0, 2, 0)` |
| a number used as a condition, `when(@a, 1, 0)` or `guard { @a }` | a condition compares: `@a != 0` |
| a chain, `0 < @a < 2` | write `0 < @a and @a < 2` |
| a `when` without exactly three arguments | the condition, the value if true, the value if false |
| too many lines, arrays or floats | the limits above |

The emitted kernel **zeroes its own shared arrays** before the first
stage. wgpu-native did not do it, and a kernel that relies on it reads
garbage on one adapter and zeros on another.

### 3.4 The Ring face

```ring
k = new stzKernelMaker
k.TakesVector(:a)
k.TakesVector(:b)
k.TakesScalar(:alpha)
k.ReturnsVector(:c)
k.ForEachElement('{ @c = alpha * @a + @b }')
? k.ToWGSL()                                  # the generated kernel, verbatim
? k.EvaluateOn([ :a = aA, :b = aB, :alpha = 2.5 ])   # the CPU interpreter
```

`Shared`, `Stage`, `Reduce`, `Tiles`, `Accumulate`, `Width` and `Guard`
add the lines above. `Spec()` returns the description as text, and
`StzKernelMakerFromSpec(text)` builds a maker from one. `ToWGSL()` needs
no GPU, so a kernel can be written and read on a machine without one.

**A host that is not the Ring face** -- the browser page is one, and a
language written later (Haro's, in its own repository) will be another --
runs a kernel by the host contract, `SOFTANZA_GPU_HOST_CONTRACT.md`. The
engine answers every number a host would otherwise derive (the NaN margin,
the workgroup count, the hidden shape, a buffer's floats per element); the
host owns buffers and dispatch.

## 4. The two readers, and why there are two

The transpiler turns a description into WGSL. The interpreter runs the
same description on the CPU. It simulates one group at a time, every
thread through each item of the schedule before the next item starts, so
a barrier means what it means on the device. Its arithmetic is f32 with
WGSL's meanings: `%` truncates and `round` goes to even.
A `when` is WGSL's `select`, which computes both values and keeps one; the
interpreter jumps over the value it does not keep. Neither value can have
a side effect, so the answer is the same, and the sanitizer watches only
the reads the answer depends on.

Since GL0 both readers are typed recursive descents, one construct for
each of the other's, so they refuse in the same order with the same words.
The transpiler keeps the source's own spacing and parentheses, so WGSL
reads the precedence a second time by itself. When it was rebuilt, it wrote
the same WGSL, byte for byte, for 18,000 generated kernels, and did again
when vectors were added. What a call means once its arguments' types are
known is decided once, for both (`planCall`); each still parses, writes and
computes it its own way. The interpreter keeps a vector in consecutive stack
slots and computes each component through the one function that computes a
number (`applyF`), so the two meanings cannot drift apart.

Two readers of one parsed description give a reference that **was not
produced by the thing being tested**. If the transpiler emits a wrong
kernel, the device and the interpreter disagree. A checker that compared
the device against itself could not see that.

The interpreter is also the **no-GPU path**: a puzzle is graded on a
machine with no device, in the same verdict words.

And it is a **sanitizer**. Run with it watching (`SanitizeOn`), it names
four defects the device runs without a word, each with the line, the
threads and the slot: two threads of one stage writing one slot (a race),
a stage writing past its array, a read past a shared array, and a read of a
slot no stage wrote. Comparing values cannot stand in for it: of 900 races
the fuzz injected, values showed 383; the sanitizer named all 900.

## 5. The checker

`stzGpu.VerifySpec(reference, candidate, bindings)` and its options form
`VerifySpecWith(..., [ :reps, :band, :n, :hidden ])` judge a candidate
kernel against a reference on the same device, with the same inputs.

| step | what it catches |
|---|---|
| a **visible** shape, the one the learner sees | a wrong kernel |
| a **hidden** shape, with a different size and different data | a kernel that hardcodes the size or a value |
| a **NaN margin** after the output region | a kernel that writes past its output |
| both kernels timed **the same way**: warm, alternated A B A B, on two clocks where the adapter has timestamps | a candidate that wins because it was timed differently |
| **floors measured on this device**: the smallest dispatch, the copy bandwidth, the compute peak | a time that could not have happened |

The verdicts:

| verdict | means |
|---|---|
| race at line L | two threads of one stage write one slot; named before anything runs |
| verified | right at both shapes, in a possible time |
| mismatch at element K | wrong where it was shown |
| mismatch-hidden at element K | right where it was shown, wrong where it was not |
| write-outside at element K | stored past the output region |
| impossible | faster than this device can move or compute the data: a measurement defect, not a win |
| refused: why | the description does not parse |

Before it calls a time impossible, the checker **measures the bus floors
again** and judges against the fresh ones. Under four parallel processes
a stale floor read "impossible" in 2 of 8 runs of the checker's own
self-proof; with the fresh round, in 0 of 8.

## 6. The speed verdict: where a kernel stands under the roofs

A correct kernel is the first question. The second is how fast it runs
**compared with what the machine allows**. The engine measures two roofs
on the device in use:

- **the copy roof**: how many bytes per second a plain copy kernel moves;
- **the compute roof**: how many floating-point operations per second a
  dense multiply-add kernel reaches. On the development machine's RTX
  3050 laptop part that is about 8.4 TFLOP/s in a short burst. A loop of
  only 8 multiply-adds per round measured 2.7, because it timed the loop
  and not the arithmetic.

`stzKernelPuzzle.Roofline(kernel)` runs a kernel over a large vector and
reports its bandwidth and its operations as fractions of those roofs, and
whether it is bound by memory or by compute. Bytes and operations are the
**essential** ones: each input read once, the output written once, the
reference's operations per element. A kernel that does more than it must
shows a smaller fraction.

The browser page times batches of ten dispatches. One dispatch at a time
reported 174% of the copy roof, which is a clock artefact, not speed.

## 7. The puzzles

Twenty-four puzzles in thirteen chapters teach the GPU from the map to the tiled
product, then the branch, the whole number, the vector, the counter, the
loop, the volume and the running total:

| chapter | puzzles |
|---|---|
| the elementwise kernel | 1 double it · 2 two vectors, one sum · 3 one number for everyone · 4 where am I |
| the bounds guard | 5 the threads that have no element |
| the stencil | 6 look at your neighbours |
| the reduction | 7 many hands, first pass · 8 many hands, the fold |
| the group's memory | 9 the group's own memory · 10 a matrix product in tiles · 11 softmax, one row per group |
| the roofline | 12 how fast can it be |
| the branch | 13 two prices (GL0: `when`, and the same answer without it) |
| whole numbers | 14 roll the dice (GL0: an int keeps the digits a float loses) |
| the vector | 15 light on a surface (GL0: `vec3`, `dot`, `normalize`) · 16 turn the points (a buffer of `vec2`s in and out) |
| the counter | 17 count the votes (GL0: an atomic output, many threads, one counter) |
| the loop | 18 round up to a power of two (GL0: `iterate`, a state and a stop) |
| the volume | 19 what changed since the slice before (GL0: `depth` and `@slice`) |
| the scan | 20 the running total of a group (GB0: the block step of `Scan`, slow and in doubling steps) · 21 pack the large ones (GB0: stream compaction by rank) · 22 sort a group (GB0: the rank of a number, ties broken) · 23 a running total that starts over (GB0: the segment number of an element) · 24 a sparse matrix times a vector (GB0: the gather) |

An exercise is a folder in the Learning System's shape: `exercise.zknw`,
`task.<lang>.md` in English, French, Arabic and Hausa, `promise.ring`, a
`reference.txt` the learner's kernel must match and a `starter.txt` that
fails with "waiting for your implementation". Facts in `exercise.zknw`
build the data, so the Ring runner and the browser runner grade one spec
to one verdict:

| fact | gives |
|---|---|
| `elements` | the output count |
| `input-NAME`, `scalar-NAME` | an input's recipe, a scalar's value |
| `input-length-NAME` | an input longer than the output, for a stencil or a sum |
| `hidden-elements`, `hidden-scalar-NAME`, `hidden-input-length-NAME` | the hidden shape |
| `band` | the allowed difference, where a puzzle needs more than the default |
| `roofline-elements` | the size the speed verdict runs at |
| `has-mistake` | a wrong kernel the page offers as a button, so a learner sees each verdict happen |

Recipes: `ramp`, `half`, `mod13`, `mod7`, `ones`, `tenths`.

**The browser runner** (`base/gpu/puzzle_runner/puzzle.html`, beside the `stz.wasm` it loads, which is tracked: built in `engine/` by `zig build wasm -Doptimize=ReleaseSmall -Dwasm-groups=gpu`, and rebuilt with the description grammar; serve `base/` over http and open `gpu/puzzle_runner/puzzle.html?p=kp-05`) loads the engine compiled to
WebAssembly, transpiles in the page, runs on the browser's WebGPU, and
falls back to the interpreter when WebGPU is missing. A separate edge
proof page, `base/test/gpu/edge_proof/`, shows the browser and the
desktop produce identical results on every case it holds.

The author worked puzzles 1 to 8. After the page gained a "Your move"
block and buttons that load a known mistake, the author said those told
them what to do. Puzzles 9 to 24 are built and checked by instruments;
**no person has worked one yet**.

## 8. Choices measured into the library

| question | answer | why |
|---|---|---|
| store the neural model's weights at half precision | kept, **off by default** | it halves the weight memory on the device and moves the forward by about 2%; the embedding stays as close to the CPU as f32 does |
| merge GELU into the matrix product's store | **removed** | 62 to 56 dispatches per forward, and the clock moved within its own noise |
| route a list sparse product | **stored per adapter**: the loop below about 1,000 rows of 16 entries on the RTX 3050, the device from there | ratios 0.3 at 100 rows, 0.9 to 1.2 at 500, 2.9 at 2,000, 3.0 at 5,000, 3.3 to 3.4 at 20,000 and 3.7 to 4.5 at 60,000 (two runs); a run on a loaded machine is refused by the control rung and stores nothing |
| the sparse product's kernel | **by the mean row length**: one thread a row below 48 entries, one workgroup a row from 48 | the scalar kernel wins at 2 to 16 entries a row, the two tie or trade places at 32, the vector kernel wins by about 2x from 64 (1,000,000 entries; two runs, the second on a loaded machine) |
| route a list segmented reduction | **stored per adapter**: the loop below about 15,000 elements on the RTX 3050, the device from 20,000 | ratios 0.10 at 1,000, 0.41 at 5,000, 1.3 at 20,000, 2.3 at 50,000, 2.7 at 200,000 and 3.0 at a million (segments of 64): the loop is a compare and an add per element, so the margin is the scan's, not the sort's |
| route a list sort | **stored per adapter**: Ring's own sort below about 10,000 numbers on the RTX 3050, the device from there | ratios 0.08 at 1,000, 0.58 at 5,000, 2.0 at 20,000, 3.3 at 50,000, 5.1 at 200,000 and 6.3 at a million: Ring's sort costs 0.24 s a million and the device 4 to 6 ms of it, so the face is bound by moving the list |
| route a list compaction | **stored per adapter**: the loop below about 20,000 elements on the RTX 3050, the device from there | ratios 0.19 at 1,000, 0.61 at 5,000, 1.35 at 20,000, 2.4 at 50,000, 3.4 at 200,000 and 4.5 at a million: the loop pays a compare and an append per element, so the device's margin is wider than the scan's |
| the flags and the places of a compaction | **kept between calls**, grown when a larger input comes, freed by `StzEngineGpuCompactRelease` or when the device closes | making two 64 MB vectors on every call cost 20.4 ms at 16,000,000 floats; kept, it is 6.3 ms (5.2 scale passes). Measured, not guessed: the suspicion was the allocation and the clock agreed |
| route a list scan | **stored per adapter**: the loop below about 50,000 elements on the RTX 3050, the device from there | the face costs about 0.15 ms of buffers and a submit before it scans, and is bound by marshalling the list both ways (1 ms of 23 at a million); the ratio runs 0.2 at 1,000, 1.1 at 20,000, 1.5 at 50,000 and 2.0 at a million |
| route a shape nobody measured | **interpolate** between measured shapes, log-log, never beyond them | a flat line sent a search the GPU runs 1.7 to 1.9 times faster to the CPU |
| double precision on the GPU | **refused** at the start | WebGPU has no f64 |
| WGSL's `%` on an int | **never written**: the transpiler writes `stz_rem(a, b)`, `a - (a / b) * b` | on the RTX 3050 (wgpu-native 29) the compiler took an i32 `%` as unsigned: `-7 % 4` was 1, where WGSL says -3; its `/`, its wrapping and its comparisons were WGSL's |
| a float quotient that feeds an index | **give the size exactly**: a scalar, or an int division | on the RTX 3050 a float division is a multiplication by a reciprocal, and fused with the subtraction the index `@i - n / d` for 1,536 / 3 lands a hair under the element and reads the one before; the Intel iGPU divides exactly, and the interpreter always does (so only the checker, which runs the device, sees it) |
| `int()` past the range, and of NaN | **the device's answer**: 2,147,483,520 at the top, -2,147,483,648 for NaN | measured on the RTX 3050; WGSL leaves NaN to the device, so another one may differ |

Half precision is requested whenever the adapter offers it; both adapters
on the development machine grant it. Subgroups are noted, never
requested; neither adapter offers them.

## 9. How this differs from the usual GPU stack

| | the usual way | here |
|---|---|---|
| hardware | one vendor, mostly NVIDIA through CUDA | any GPU WebGPU reaches, and the browser's |
| the reference | a NumPy or Python answer beside the kernel | an independent interpreter of the same description |
| a wrong kernel | an output that differs | a verdict that names the element, and whether it was the hidden shape |
| speed | a time in milliseconds | a fraction of the roofs measured on this device; "impossible" refused by name |
| teaching and production | separate code | the puzzle's tiled product is the template the neural forward uses |
| negative results | rarely published | kept, with the number, in the plan |

## 10. What it does not do

*Since 2026-10-28 the grammar is also checked by kernels nobody wrote: the
random-kernel fuzz (`gpu_fuzz.zig`, section GT0 STATUS of the plan). Its
first run found four defects every hand-written guard had passed, among
them a silent wrong answer: an untyped `3 / 4` was integer division on the
device.*

- **Reach CUDA's peak.** WebGPU cannot reach tensor cores, asynchronous
  copies or more than one GPU, and warp-level operations only where an
  adapter offers subgroups. Measured against cuBLAS on the same laptop
  (2026-10-28, after GK2d's variants): our best f32 product is 1.04x to
  1.84x cuBLAS's f32 time on square shapes, 1.04x to 3.0x on MiniLM's
  narrow ones. The tensor cores add a further 1.3x to 3.4x that only a
  second backend could reach. The plan's GC0 and GK2d STATUS sections
  hold the tables.
- **Integer types, atomics, 3-D grids, general loops and branches.** The
  bounded sum and the tiles loop are the only loops. Every value is f32.
- **Run beyond one machine.** Everything was measured on one Windows
  laptop with an NVIDIA RTX 3050 and an Intel integrated GPU, partly on
  battery. Nothing ran on AMD, Apple, Linux or a phone.

The order in which these are closed is in `SOFTANZA_GPU_PLAN.md`, the
section headed NEXT.

## 11. The gates

Run with Ring++ from `base/test/gpu/`: `rnxc <guard>.ring`.

| guard | covers |
|---|---|
| `gpu_grammar_narrated.haro` | the elementwise grammar, its refusals, transpiler and interpreter agreeing |
| `gpu_shared_narrated.haro` | the group lines: shared, stage, reduce, tiles, accumulate, width |
| `gpu_spec_reference_narrated.haro` | the interpreter as the reference |
| `gpu_verify_narrated.haro` | the checker, its verdicts and its floors |
| `kp_prove_stress.haro` | a tool, not a guard: N rounds of ProveItself on kp-05, kp-06, kp-13 and kp-19, every check going the wrong way printed whole (KP_ROUNDS, KP_LOG) |
| `kp_floor_margin.haro` | a tool: kp-19's right answer checked N times in one process, the worst ratio of its time to the floor it is judged against (KP_RUNS) |
| `gpu_spmv_lanes.haro` | the lanes kernel of the CSR product: every T (2 to 32) and variant 3 against the loop to the bit on 15 shapes, then the clock table of scalar, vector and each T at 1,000,000 entries, rows of 1 to 2,048 (GB0-SPMV-V2) |
| `gpu_spmv_binned.haro` | the binned sparse product for power-law rows: the plan's long-row list and lanes as counted, the product against the loop to the bit on seven shapes (none long, all long, first, last, 1,023 and 1,024, empty rows, Zipf), a margin after y, the refusals, the face `SpmvBinned`, then the clock at 1,000,000 entries: at least twice auto's speed on two power-law matrices (GB0-SPMV-V2b) |
| `gpu_tiled_batch_narrated.haro` | every batched operation right when a dispatch is split into tiles: scan (both modes), segmented scan and reduce, compaction, sort, sort of pairs and argsort at a tile limit of 16 groups equal their untiled answers; a scan of 16,000,000 elements equals the exact answer. On the library before GPU-TILEDBATCH-01 it fails 9 of 10 |
| `gpu_guardzone_narrated.haro` | nothing an operation writes lands past its output: scan, segmented scan and reduce, sort, sort of pairs, argsort, compaction and the sparse product (every variant and lane count) each get 256 elements of -7777 after the output, read back intact; a control scan one element too long is seen (GPU-GUARDZONE-01) |
| `gpu_yield_cost.haro` | a tool: a foreground step beside a background job on one card, alone, never yielding, and in slices of 1, 4 and 16; foreground median, p95 and worst, and the job's wall time (RADAR-GPU-YIELD-01) |
| `gpu_puzzle_narrated.haro` | the twelve puzzles, both runners, the chapters |
| `gpu_f16_narrated.haro` | half-precision weights and the forward's dispatch count |
| `gpu_calibration_shaped_narrated.haro` | routing by shape, interpolation between measured classes |
| `gpu_sanitizer_narrated.haro` | the four defects named, the unwritable ones refused, races as puzzle verdicts, 300 injected races all named |
| `gpu_fuzz_narrated.haro` | generated kernels of six kinds through both readers and the device; the control that each wrong operator is caught |
| `gpu_when_narrated.haro` | GL0's `when`: both readers, the condition's shape and its refusals, the device, the fuzz's SWAP control, puzzle 13 |
| `gpu_int_narrated.haro` | GL0's ints: declarations, typing, refusals in both readers' words, the device at every edge, the fuzz's int kind, puzzle 14 |
| `gpu_vec_narrated.haro` | GL0's vectors: construction, swizzles, spreading, the vector functions, refusals, the device, the fuzz's vector kind, puzzle 15 |
| `gpu_buffers_narrated.haro` | GL0's buffers of vectors: declarations, both readers, every host path that makes a buffer, the fuzz's typed-buffer kind, puzzle 16 |
| `gpu_spmv_narrated.haro` | GB0's sparse-dense product: both kernels and auto exact against the loop on every shape of matrix, the dense-matrix form, the band where sums round, one dispatch, what it refuses (the CSR itself is not validated), the face, the crossover of the two kernels measured, the route, puzzle 24 |
| `gpu_soak_narrated.haro` | GT3, the long run at minutes scale, on haro.exe: six compute modules and the checker looped while the device is closed and reopened every tenth round (answers identical, live buffers and compile count flat, a fallback while down, no dropped close hooks), an engine-alone phase for memory, three devices destroyed under the engine and recovered. GT3b: every flat check asserted again by the OUTSIDE WITNESS, the GPU memory Windows counts for this process (`StzEngineGpuProcessMemory`), with its negative sibling (four 64 MB buffers must show) and the regression check for uploads freed before any submit. `SOAK_SECONDS` sets the length (default 60) |
| `gpu_lease_narrated.haro` | RADAR-GPU-OWNER-01 (a), on haro.exe: one process at a time owns an adapter. The guard holds the device and starts a second process against it, which waits the second it was given, gets no device and names the holder; the next process takes the lease at once after a closing, and after a process that ended without closing its device; `STZ_GPU_LEASE=off` opens with none; a second engine library of the same process shares the lease at once; a puzzle grader that finds the card busy waits and never grades on the interpreter (22) |
| `gpu_segscan_narrated.haro` | GB0's segmented scan and reduction: exact against the loop for sum, max and min at every level, no flag and a flag everywhere, the implicit start at element 0, the band where partials round, one submit, what it refuses, the face, the speed against the plain scan, the route, puzzle 23 |
| `gpu_sort_narrated.haro` | GB0's radix sort: a sort proved by what a sort is (ordered, a permutation, each value beside its key, stable) at every level and both directions, fractions against Ring's sort, the argsort, one submit, the scratch kept and given back, what it refuses, the face, the speed, the route, puzzle 22 |
| `gpu_compact_narrated.haro` | GB0's stream compaction: exact witnesses across every level, both extremes, the six comparisons, the mask form, a sentinel that must survive, what it refuses (2^24 included), the scratch kept and given back, the face, the speed, the route, puzzle 21 |
| `gpu_scan_narrated.haro` | GB0's scan: exact witnesses across every level, the shift, the measured band, one submit, what it refuses, the face, the speed against a scale pass, the route, puzzle 20 |
| `gpu_grid3_narrated.haro` | GL0's 3-D grid: depth and @slice in both readers, its refusals in their shared words, volumes on the device, the fuzz's grid kind and its stride control, puzzle 19 |
| `gpu_loop_narrated.haro` | GL0's loop: a state, a stop, sum as a special case, the cap, refusals in both readers' words, the device (including a stage before a barrier), the fuzz's loop kind and its step-flip control, puzzle 18 |
| `gpu_host_narrated.haro` | the host contract: the engine's numbers pinned, no host file spells one, and a host written from the document alone reaches the face's verdicts on 17 puzzle cases |
| `gpu_atomic_narrated.haro` | GL0's atomics: add, max, min, identities, dropped indices, the device on every path, the fuzz's atomic kind and its rotated-operation control, puzzle 17 |
| `edge_proof/edge_proof.html` | the browser and the desktop agree, case by case |
