# U3 -- a group that links vendored C: stz_regex over pcre2, and how a Rust group builds its C

The fourth unit of the stzlib-rust desk (COMPASS-RUSTMOVE-01 (b)). The question it answers with numbers: **how is
the engine's vendored C built for a Rust group, and what does each way cost?** The group is stz_regex: 716 production
lines of Zig over pcre2 10.47, 17 registered names, a compiled pattern passed by handle.

Read at stzlib **9f08c4dec**; runtime haro.exe from haro main 6152918; Zig 0.15.2; rustc 1.99.1.

## The C compilers this machine has

| compiler | present | note |
|---|---|---|
| **Zig's own, `zig cc`** (clang 20.1.2) | **yes** | the compiler the engine already builds all its C with |
| the gcc inside Rust's windows-gnu toolchain | a linker only | it says so (GCC-WARNING.txt), and compiling fails without `cc1` |
| MinGW-w64 gcc, emsdk clang | no | named on the PATH, folders absent |
| a separate clang or MSVC | no | a download over the 10 MB band and an install, which are the Principal's; not needed for this unit |

So the ways measured are the two that need nothing installed: Zig as a C compiler only, driven by the Rust build, and
Zig building the C as a static library. Both live in `cbuild/` (stz_cbuild), chosen by `STZ_CBUILD`, both compiling
as build.zig does in ReleaseSafe (`-O2`, undefined-behaviour checks that trap) for x86-64-v2.

## The two ways, measured on pcre2's 31 files

| measure | `zigcc`: `zig cc -c` per file, two at a time, then `zig ar` | `zigbuildlib`: one `zig build-lib -static` |
|---|---|---|
| cold build of the C, empty Zig caches, alternated A B A B | 22.8 s, 17.1 s | 14.2 s, 13.6 s |
| warm (objects cached) | 0.7 s, 0.8 s | the cache sits in cargo's output folder: cold again after a clean |
| static library | 1,341,250 to 1,347,870 bytes | 1,353,216 to 1,353,236 bytes |
| stz_regex.dll | 709,120 bytes | 709,120 bytes |
| the frozen guard | 111 of 111 | 111 of 111 |
| what it adds to the Rust build | a build-dependency of 103 code lines, standard library only | the same crate, one command instead of 32 |

For scale, the Zig column builds the whole stz_regex library -- Zig's standard library, its C runtime, pcre2 and
utf8proc -- in **64.9 s cold** (99 MB of cache), and the Rust column in 17 to 23 s whole (cargo's wall time over four builds with the C cold: about 4 s of Rust, the rest C).

**The recommendation: `zigcc`, Zig kept as a C compiler only.** It costs nothing to install, it reuses compiled
objects across clean builds, and its command line is clang's -- `zig cc` is clang -- so if the Principal ever
installs a standalone clang, the engine leaves Zig for good by changing one program name, with the same flags. The
price is that Zig 0.15.2 stays on the machine as a pinned toolchain, writing no Zig code. `zigbuildlib` is faster cold
by about 5 seconds and is kept as the second way.

Not measured: the engine's four C++ trees (clingo, HiGHS, Z3, RmlUi), which need a C++ runtime linked into a Rust
library; that is a later unit's question.

## The group in both columns

A frozen guard first: `guard/regex_guard.haro`, 111 assertions from `regex.zig`, its bridge and pcre2's behaviour,
committed (c31cf06ce) before either library ran.

| measure | Zig | Rust |
|---|---|---|
| source | `regex.zig` 716 production lines; its bridge 165 lines | `regex.rs` 480 code lines; `ffi.rs` 59 (pcre2's interface, written by hand from pcre2.h); `seam.decl` 17 lines |
| the frozen guard on haro.exe | **100 of 111** | **111 of 111, on the first run** |
| registered names | 17 | 17, identical and in the same order (seam gate PASS) |
| library bytes | 1,590,784 (ReleaseSafe, as shipped); 1,576,960 (x86-64-v2) | 709,120 (x86-64-v2, stripped) |
| libraries it imports | KERNEL32, ntdll, five `api-ms-win-crt-*` | KERNEL32, ntdll, msvcrt, `api-ms-win-core-synch-l1-2-0` |
| bench, both x86-64-v2, 5 rounds alternated | sections S1-S7 summed: 1,421 ms | **1,413 ms, 0.994 of Zig**; sections 0.644 (escape) to 1.206 (a two-pass match on a 5-byte subject); control 1.009; every check equal |
| unsafe code in the group | -- | 16 sites in 553 code lines (2.9 per cent), every one a call into pcre2 or the seam's two exports; none in the replacement, escape or capture logic |

The Zig library passes every assertion about matching, flags, groups, names, match_all, replace, the match types,
partial matches, escape, limits and UTF-8. It fails 11: seven inputs it reads silently (a freed regex's handle and the
number 12345 read as no regex; a text, NaN, the fraction 1.5 and fractional flags read as numbers; a missing argument
read as 0), two it stops the host on (a negative position, a depth past 65,535), and two long captures.

**One new seam type pair came from this group.** stzRegex.haro calls the natives with the null handle 0 after a
pattern fails to compile and tests what StzEngineRegexNew answers with StzIsNullValue. So a regex argument is
`nullable<regex::Regex>` -- 0 and Haro's empty value are "no regex", answered as Zig answers them -- and `new`
answers `optional<regex::Regex>`, 0 when the pattern does not compile. A freed regex's handle and a number that is no
handle are still refused.

## Findings about the Zig column

- **REGEX-CAPTUREBUF-01**: a capture, or a capture by name, longer than 4,096 bytes answers an empty text, and a
  group name longer than 256 bytes too: the bridge copies them through fixed buffers. Scene 12 measures it (Zig 0,
  Rust 5000). The class of SUBSTRATE-HTMLBUF-01. Fixed in the Rust column, which answers them whole.
- **REGEX-EMPTYMATCH-01**: after a zero-length match found further on than the search position, `match_all` and
  `replace` step on from the search position, so the same match is found again: `\b` on "ab cd" counts 6 boundaries
  where there are 4, and replacing them with `|` gives `|ab|b| |cd|d|` where `|ab| |cd|` is right. Measured on both
  libraries, which agree: the Rust port carries it, because a fix in Rust alone would be a silent divergence. It is
  one line in each column, to be made in both by the owner of `base/regex`.
- **REGEX-UTF8PROC-01**: build.zig links utf8proc into stz_regex, and regex.zig calls none of it. The Rust library
  does not build it.
- **A position or a depth out of range stops the host** (SUBSTRATE-INPUT-01): a negative start, or a depth past
  65,535, ends the process with code 3.

## How to run it again

```
STZ_RUST_TARGET=<folder> [STZ_CBUILD=zigbuildlib] haro tools/build.haro stz_regex
python <haro>/engine/build_engine.py --dst=<folder> --ref=9f08c4dec --build stz_regex
cd guard;  STZ_REGEX_DLL=<library> haro regex_guard.haro
cd tools;  STZ_ZIG_DLL=<zig library> STZ_RUST_DLL=<rust library> haro seam_gate.haro
cd bench;  STZ_BENCH=regex_bench.haro STZ_DLL_A=<zig> STZ_DLL_B=<rust> STZ_ROUNDS=5 haro run_bench.haro
```

A cold C build needs both Zig caches pointed at empty folders (`ZIG_GLOBAL_CACHE_DIR`, `ZIG_LOCAL_CACHE_DIR`): `zig
cc` otherwise finds the engine's `build.zig` above the crate and uses `engine/.zig-cache`, which is how a first "cold"
measurement here read 0.7 s.
