# U2 -- the bridge generator: one source for a group's names, its seam written from it

The third unit of the stzlib-rust desk (COMPASS-RUSTMOVE-01 (b)). In the Zig engine, each group's bridge is a file of
functions in the retired host's call shape, and one comptime trampoline table adapts all of them to Haro's call shape
(`ring_api.zig` and Haro's `engine/ring_api_haro.zig`). That table was the one design of the Zig engine with no Rust
twin (substrate-poc `UNMAPPED.md`, item 1). U2 replaces it: a group declares its names in one file, and the Rust seam
code is generated from it.

Read at stzlib **9f08c4dec**; runtime haro.exe from haro main 6152918; rustc 1.99.1.

## What it is

| part | what it does |
|---|---|
| `numtheory/seam.decl` | the one source: one line per registered name -- the name, the Rust function that answers it, its argument types and its answer's type, in the order of the Zig Reg table |
| `bridgegen/` (`stz_bridgegen`) | reads a seam.decl and writes `$OUT_DIR/bridge.rs`: one native per line, each reading its arguments through stz_seam's input rule and returning through `IntoAnswer`, and the table `NATIVES` that `rpp_init` registers. A line it cannot read stops the build, naming the line |
| `numtheory/build.rs` | three lines: `stz_bridgegen::generate("seam.decl")` |
| `seam/` (`stz_seam`) | gained the readers the declarations use -- `u32`, `u64`, `usize`, `f64`, `text` (refused when not UTF-8), `bytes` -- and the answers: every integer width (a u64 or usize past i64's range is refused, since Haro's integers are signed 64-bit), doubles, texts and nothing |

A line of seam.decl:

```
stzengine_numtheory_gcd      numtheory::gcd(i64, i64)        -> i64
stzengine_x_parse            x::parse(text)                  -> i64?     the function returns Result; an Err is refused
stzengine_x_concat           x::concat_native!                           a native written by hand, registered as it is
```

Every registered name is a line, a hand-written native included, so seam.decl is the one source of a library's names
and their order, and the seam gate compares it with the Zig Reg table.

## Proved on numtheory

| measure | U1 (bridge written by hand) | U2 (bridge generated) |
|---|---|---|
| the group's seam source | `bridge.rs`, 44 code lines and a macro | `seam.decl`, 16 lines, and `build.rs`, 3 |
| the frozen guard on haro.exe | 172 of 172 | **172 of 172** (`guard/results/rust-u2-generated.txt`) |
| the seam gate against the Zig library | 16 names, identical, same order | **16 names, identical, same order** |
| library bytes | 295,936 | 296,960 |
| cold build, two jobs | 3.8 s to 9.2 s, three builds | 4.8 s, one build, the generator and its build script included |
| generated code | -- | 197 lines for 16 natives |

**The generator at the engine's size.** A unit test parses and renders 3,300 declarations, the standing count of
PORT-MAP.md: **13.6 ms**, 1.8 MB of Rust. The generator is 170 code lines (`bridgegen/src/lib.rs`); its one unsafe
site, by `unsafe_count.haro`, is the text of the `unsafe` block it writes into each native, not code it runs.

## How much of the engine it covers: `tools/bridgescan.haro`

The generator writes a native mechanically when the Zig bridge reads numbers and texts at fixed places and answers
one number, one text or nothing. `bridgescan.haro` reads every one of the 3,300 registered names' Zig bridges at
9f08c4dec -- through each file's own short names for the host functions and through one level of the file's own
helpers -- and sorts them. It runs in under a second; its table, one line a name, is `bridge-kinds.tsv`.

| kind | names | share | written by the generator |
|---|---:|---:|---|
| plain numbers and texts, read directly | **1,247** | 37.8 % | **today** (1,234, and 13 that can refuse the call) |
| a place read through a helper of the file (`getH`, `id`, `getStr`, `getLC`, ... about 60 helpers) | 639 | 19.4 % | once each helper's meaning is a type of seam.decl; most are a handle passed by its number |
| an engine object passed by handle, in or out | 997 | 30.2 % | with a handle type, the next step |
| a list in or out | 374 | 11.3 % | with list types |
| the bridge counts or tests its arguments | 43 | 1.3 % | never: written by hand, registered through seam.decl (`path!`) |

**37 domains are made entirely of the first kind**, so their seam is generated whole today. They are **all 22** of
the groups no library code calls (PORT-MAP.md), and 15 that the library calls: stz_unicode, stz_unidata, stz_audiodev,
stz_time, stz_uuid, stz_gridnav, stz_statemachine, stz_timeline, stz_testsrv, stz_validator, stz_polyglot,
stz_tracectx, stz_reactive, stz_watch and stz_relations. Registration is covered for all 3,300 names already, since a hand-written native is a line of
seam.decl too.

**What this decides for the next units.** stz_regex (U3) reads 14 of its 17 names' places through helpers and passes
2 handles; every input-output candidate for U4 passes handles (stz_fswatch 3 of 4 names, stz_tcp 6 of 8, stz_system
10 of 28). So the handle type -- an argument or an answer that is an engine object, kept in Haro's one handle table
(ABI 3: `handle_store`, `handle_resolve`, `handle_release`) -- comes first, as U2b. With it, the generator's reach
rises from 1,247 names to as many as 2,883 (87.4 per cent), the helpers' meanings read once per file.

## What the classifier does not see

- It follows one level of a file's own helpers; a helper that calls a helper is read as far as its first call.
- A "plain" number may be any integer width or a double: the Rust type is chosen when the group's function is ported,
  from the Zig function it replaces, and the declaration says it.
- It was checked by hand on seven natives (`stzenginestringmid`, `stzenginegeoproject`, `stzenginegeoprocessthin`,
  `stzenginecsvgetcell`, `stzenginetimelineeventcount`, `stzengine_numtheory_gcd`, `stzenginematrixmultiplyscalar`); three of
  those checks changed its rules before the counts above.

## How to run it again

```
STZ_SRC=<folder holding libraries/stzlib/engine/src at the ref> STZ_OUT=bridge-kinds.tsv haro tools/bridgescan.haro
STZ_RUST_TARGET=<folder> haro tools/build.haro stz_numtheory
cargo test -p stz_bridgegen -- --nocapture      (with the pinned toolchain; prints the 3,300-declaration timing)
```
