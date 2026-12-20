# Wave 1 of the switch

Prepared 2026-12-19 by the stzlib-rust desk. Step S3 of `SWITCH-PLAN.md`, first wave. It runs once the shared engine's
build takes Rust groups (S2, `S2-BUILD-SPEC.md`, the Haro desk's).

## The groups (30)

**22 groups that no library file calls** (`PORT-MAP.md`; RUSTPORT-UNCALLED-01 ruled them ported, not retired):

    stz_text stz_codec stz_bits stz_solver stz_cache stz_stream stz_arith stz_profiler stz_embed stz_smallfn
    stz_numtheory stz_splitter stz_pattern stz_stringart stz_display stz_constraint stz_ccode stz_namedvars
    stz_adverb stz_sectmerge stz_deepops stz_reaxis

**8 small groups with no vendored C and no handle at their seam:**

    stz_uuid stz_time stz_similarity stz_sequence stz_validator stz_relations stz_statemachine stz_gridnav

Every one is in the "ready" list of `SWITCH-READY.md`, and none has an open item there. All 30 build for
`x86_64-pc-windows-gnu`; none is C++-backed. stz_url and stz_intseq were candidates, and go to wave 2: their seam
passes handles.

## The build, for the Haro desk

    python engine/build_engine.py --staging --build --rust=stz_text,stz_codec,stz_bits,stz_solver,stz_cache,stz_stream,stz_arith,stz_profiler,stz_embed,stz_smallfn,stz_numtheory,stz_splitter,stz_pattern,stz_stringart,stz_display,stz_constraint,stz_ccode,stz_namedvars,stz_adverb,stz_sectmerge,stz_deepops,stz_reaxis,stz_uuid,stz_time,stz_similarity,stz_sequence,stz_validator,stz_relations,stz_statemachine,stz_gridnav

from the stzlib commit this desk names when it asks, then promoted to the shared folder the Haro desk's usual way.

## The checks after the build (this desk)

1. `BUILT.txt` reads `built rust <sha256>` for the 30, and each SHA-256 equals this desk's own build of the same
   commit.
2. **The 30 guards**, each on its library in the shared folder (`engine/rust/guard/<name>_guard.haro`, its refusal
   cases included): every one green.
3. **The library sweep**: the 784 programs of the switch sweep on the shared folder, compared with a run on the Zig
   engine made **with the same haro.exe**. Before either run, the library prefix (`haro prefix base/stzBase.ring`) is
   rebuilt for that haro.exe, and one program is probed: it must answer in about a second and print its output. A
   rebuilt haro.exe drops the old prefix in silence, and every program then compiles the whole library: about 40 s
   each instead of 0.3 s, and the programs that start child processes fail their own deadlines (found in the
   rehearsal below). Wave 1 passes when every difference is one already explained in `SWITCH-READY.md` or a live
   measurement (a time, a rate, a count of iterations fitted to a clock).

A failure in 2 or 3 that is not already explained sends the wave back: one build without `--rust`.

## Who is told

The owning desks named in `PORT-MAP.md`: stzlib-security (stz_time), stzlib-math (stz_similarity, stz_sequence) and
stzlib-graphics (stz_gridnav). The 22 have no owning desk. Central relays.

## The rehearsal

Run by this desk on 2026-12-18 and 2026-12-19, in a folder of its own: a copy of a Zig engine with the 30 Rust
libraries, built from this desk's branch at main, put in place of the 30 Zig ones (the Zig ones moved to
`zig-out/zig-replaced`, as `S2-BUILD-SPEC.md` does). One haro.exe ran both sides: the one built 2026-12-17 21:28.

**Check 2, the 30 guards: all green, 2,863 assertions.** Every guard on its Rust library in that folder, its
refusal cases included.

**Check 3, the sweep: 784 programs, 716 the same, 64 different, 4 with nothing to compare** (two index files and two
programs that print nothing). 30,810 s for both sides, one program at a time. Every one of the 64 is explained:

- **59 differ only in what changes from run to run, on either engine.** Times and ratios of times (the GPU, perf,
  number and learning programs), choices made from a time (the winning kernel or wire format, the class a
  measured ladder is stored under), ports chosen by the system, wall-clock readings, random seeds, salts and
  trace ids, the testoor `_weather/race` program (a race on purpose: it failed on the Zig and passed on the
  Rust), a board drawn at random (`grid/stzGrid_defects`: run twice on the same engine, it draws two different boards), and
  the engine folder's own path printed in the output.
- **2 change their exit code on a timed threshold and flip back on a rerun.** `perf/governed_loop` (a measured
  load of 0.02 against 0) gave 0, 2, 0, 0 over four reruns: one of the two failures was on the Zig.
  `gpu/gpu_calibration_shaped` failed on the Zig and passed on the Rust, on a count of copies fitted to a clock.
  The GPU is not in wave 1.
- **1 crashes at start-up on either engine.** `reactive/stzReactor_defects` gave 0xC0000374 on the Rust in the
  sweep. Over six reruns it gave a clean 60 of 60 once on each engine, and 0xC0000409 with no output four times,
  two on each. stz_reactor is not in wave 1, and the crash comes before the program's first line. It goes to the
  Haro desk as a start-up crash.
- **1 is RUST-SWITCHREFUSAL-01, already ruled by the Principal** ("Keep refusing as recommebded").
  `perf/metrics_monitor` passes 42 of 42 on the Zig and stops at its scene 6 on the Rust, on every rerun:
  `stzPerfMonitor.RunFor` passes 49.53 ms to `StzEngineTimeSleepMs`, which takes a whole number. The Zig cuts the
  fraction; the Rust refuses it. This is the fifth library call site found, after the four in `SWITCH-READY.md`; the
  library's desk fixes it (a rounding before the call), and this desk does not edit it.
- **1 is a program that times out on a cold child.** `atelier/atelier_edition` failed 3 of its first assertions on
  the Zig (the child Atelier was still compiling the library when the program asked) and 1 on the Rust (it checks
  a commit against git history, and the copied library has none). Rerun on the Zig with the cache warm, it gives the same 37 of 38, failing the same assertion.

**What the rehearsal found about the check itself.** The first sweep ran with a library prefix built before
haro.exe was rebuilt. Each program then compiled the whole library first, about 40 s instead of 0.3 s, and three
programs that start child processes failed their own deadlines: atelier_lessons and two appserver programs. That
was the runtime, not the 30 libraries, and the sweep was stopped and run again. Check 3 now begins by rebuilding the
prefix and probing one program.

The whole comparison is `guard/results/wave1-rehearsal-evidence.txt`.

## The staging build: passed (2026-12-20)

Built by the Haro desk with `build_engine.py --rust` (haro 7ce91b5) from stzlib 56edd11f5, and checked by this desk
with the haro.exe of 2026-12-17 21:28:

- **Check 1:** BUILT.txt equals the staged libraries, 30 of 30, and each equals this desk's own build once the link
  time, checksum and export time are masked. A build now writes no link time (RUST-REPRO-TIMESTAMP-01, 0c9de8fc4),
  so from wave 2 the comparison is byte for byte.
- **Check 2:** the 30 guards, 30 green, 2,863 assertions.
- **Check 3:** 784 programs against a copy of staging with its own 30 Zig libraries put back: 710 the same, 72
  different, 2 with nothing to compare. Four exit codes change: one is RUST-SWITCHREFUSAL-01, one is a live fetch that
  passes on rerun on both sides, and two fail only on the copy. The other 68 differ in live values.

The whole record is `guard/results/wave1-staging-evidence.txt`.
