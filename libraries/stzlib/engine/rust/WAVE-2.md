# Wave 2 of the switch

Prepared 2026-12-19 by the stzlib-rust desk. Step S3 of `SWITCH-PLAN.md`, second wave. It runs after wave 1
(`WAVE-1.md`), on the shared engine's build with Rust groups (S2, `S2-BUILD-SPEC.md`, the Haro desk's).

## The groups (41)

Every group of the "ready" list of `SWITCH-READY.md` that is not in wave 1 and not kept for waves 3 to 5:

    stk_datetime stk_file stk_locale stz_asp stz_bytes stz_compress stz_csv stz_datetime stz_db stz_file
    stz_fswatch stz_geo stz_graph stz_hashmap stz_highs stz_histogram stz_html stz_intseq stz_json stz_logic
    stz_meta stz_natlang stz_perf stz_polyglot stz_pool stz_process stz_random stz_reactive stz_regex stz_seclog
    stz_system stz_table stz_tcp stz_testsrv stz_tracectx stz_unicode stz_unidata stz_url stz_value stz_watch
    stz_z3

38 build for `x86_64-pc-windows-gnu`; stz_asp, stz_highs and stz_z3 are C++-backed and build for
`x86_64-pc-windows-gnullvm`. The count: 85 ready = 30 in wave 1 + 41 here + stz_yielder + 13 kept for waves 3 to 5
(stz_stats, stz_matrix; stz_gpu, stz_image, stz_testoor, stz_ws, stz_crypto; the six device groups).

**stz_yielder goes to wave 3, with stz_list.** Its guard's scene 11 gives it list handles made by stz_list, and the
Rust seam refuses an object another library made: with a Zig stz_list, the Rust yielder answers "argument 1 is a
handle to an object another library made" (scene 11 stops, 15 assertions not run). With a Rust stz_list it is
132 of 132. stz_yielder is the one wave-2 crate that depends on a later group's crate (`stz_listcore`, the list types
it shares with stz_list). A group that reads another group's objects switches in the same wave as that group.

**stz_locale, stz_timeline and stz_resilience stay Zig.** Their rows in `SWITCH-READY.md` are open; S4 says a wave
goes without a group whose row is not settled. stk_locale, stz_locale's twin, is ready and switches here.

## The build, for the Haro desk

    python engine/build_engine.py --staging --build --rust=<the 30 of wave 1>,stk_datetime,stk_file,stk_locale,stz_asp,stz_bytes,stz_compress,stz_csv,stz_datetime,stz_db,stz_file,stz_fswatch,stz_geo,stz_graph,stz_hashmap,stz_highs,stz_histogram,stz_html,stz_intseq,stz_json,stz_logic,stz_meta,stz_natlang,stz_perf,stz_polyglot,stz_pool,stz_process,stz_random,stz_reactive,stz_regex,stz_seclog,stz_system,stz_table,stz_tcp,stz_testsrv,stz_tracectx,stz_unicode,stz_unidata,stz_url,stz_value,stz_watch,stz_z3

The wave-1 groups stay in the list: a build without them would put their Zig back.

## The checks after the build (this desk)

1. `BUILT.txt` reads `built rust <sha256>` for the 41, and each SHA-256 equals this desk's own build of the same
   commit.
2. **The 41 guards**, each on its library in the shared folder. Nine of them load a second library or read the
   engine folder, and each variable names the one in the same shared folder:

   | Guard | Also needs |
   |---|---|
   | hashmap, table | `STZ_VALUE_DLL` |
   | histogram, perf | `STZ_HISTOGRAM_DLL` and `STZ_PERF_DLL`, both |
   | pool | `STZ_REACTOR_INSTRUMENT_DLL` (stz_reactor, still Zig in this wave; it only serves) |
   | seclog | `STZ_TESTSRV_ZIG_DLL` (the Zig one, from `zig-out/zig-replaced`) and `STZ_TESTSRV_RUST_DLL` |
   | testsrv | `STZ_TCP_DLL` and `STZ_SECLOG_DLL` |
   | unidata | `STZ_ENGINE_DIR` (it reads the folder's `data/`) |

   A guard run without them stops at the scene that needs them and reports it, which reads as a failure.
   `logic_guard.haro` gives 405 of 406 on the Rust: its assertion on a 33-argument term pinned the old LOGIC-SYNTAX
   answer, which both engines now give as LOGIC-ARITY-LIMIT (S1). `logic_arity_guard.haro` must give 9 of 9.
3. **The library sweep**, as in `WAVE-1.md` check 3: the library prefix rebuilt for the haro.exe in use, one program
   probed, then the 784 programs on the shared folder against the Zig run. Wave 2 passes when every difference is
   one already explained in `SWITCH-READY.md`, in `WAVE-1.md`, or a live measurement.

A failure in 2 or 3 that is not already explained sends the wave back: one build with wave 1's groups only.

## Who is told

The owning desks named in `PORT-MAP.md`: stzlib-math (stz_asp, stz_highs, stz_logic, stz_z3, stz_bytes, stz_random),
stzlib-graphics (stz_graph, stz_hashmap), stzlib-security (stz_process, stz_seclog) and stzlib-general (stz_polyglot,
stz_regex, stz_unicode, stz_value). The other 27 have no owning desk named. Central relays.

## The rehearsal

Run by this desk on 2026-12-19, in a folder of its own: the wave-1 folder (`WAVE-1.md`), with the 41 Rust libraries,
built from stzlib f75f99936, put in place of the Zig ones. One cargo invocation per group, as `S2-BUILD-SPEC.md` says,
under a memory cap of 5,000 MB: 366 s for the 42 built (stz_yielder included), peak committed 1,567 MB. One haro.exe
for both sides, the same as wave 1's.

**Check 2, the guards: 40 of 41 green, 6,358 assertions; stz_logic 405 of 406, the explained assertion; its arity
guard 9 of 9.** The first run set only each guard's own variable, and nine guards stopped at a scene needing a second
library. Run again with the table above, eight were green; the ninth was stz_yielder, which is why it moved to
wave 3.

The sweep ran the 784 programs of wave 1's list on the wave-2 engine and compared each with the Zig engine's
output: **699 the same, 83 different, 2 with nothing to compare.** 65 of the 83 are the programs already
explained in `WAVE-1.md` (run-to-run values, timed thresholds, the reactor's start-up crash, the 49.53 sleep
refusal). The other 18 were read one by one:

| programs | what differs | why |
|---|---|---|
| 5 (app purpose, corpus stats, n-gram, crypto round trip, secret store) | "Executed in" against "Executed in almost" | the timer's wording, run to run |
| 3 atelier, math/motion, 6 network (pool, timeouts, DNS cache, histogram, HTTP/2, features) | Zig failed, Rust passed | the Zig run was under load; rerun on both engines, all ten give the same output |
| number/numeric_knn_selection | a timing ratio, 1.82 against 1.62 | run to run |
| logic/logic_tier1 | a reported memory peak, 2,978,523 against 3,625,295 bytes | a printed figure, not an assertion; the allocators differ |
| logic/logic_highs | HiGHS's objective in its last two digits, ...427 against ...424 | the C++ is compiled by another toolchain; the assertion (within 1e-6) passes on both |

Every program whose exit code differed (21) was rerun on both engines, one after the other, in a quiet
machine: 12 now give the same output. The 9 left differ only in timings; of these, 3 still differ in exit
code and none of the three is a wave-2 defect: gpu/gpu_shared fails its timed 1.3x threshold on either
engine from run to run, perf/governed_loop flips as in wave 1, and perf/metrics_monitor is
RUST-SWITCHREFUSAL-01. numeric_tsne_gpu fails its timed 3x threshold on both.

**No difference comes from an object passed between a Rust wave-2 library and a Zig one**: the one such
case, stz_yielder, is the reason it moved to wave 3. Wave 2 is ready to switch.

Evidence: `guard/results/wave2-rehearsal-evidence.txt`.

## The staging build: passed (2026-12-21)

Built by the Haro desk with `build_engine.py --rust` from stzlib 37387a6a0, 71 Rust groups, and checked by this desk
with the haro.exe of 2026-12-17 21:28 (v0.86):

- **Check 1:** BUILT.txt equals the staged libraries, 71 of 71. Byte for byte, nothing masked, 68 of 71 equal this
  desk's own build. stz_logic, stz_pool and stz_z3 differ only in the paths their vendored C writes into itself;
  RUST-REPRO-PATH-01 makes those paths the same in every folder.
- **Check 2:** the 41 guards, 40 green and the arity guard 9 of 9, 6,772 assertions; stz_logic 405 of 406, the
  assertion explained above.
- **Check 3:** 784 programs against a copy of staging with its own 71 Zig libraries put back, in one run on one
  haro.exe: 701 the same, 79 different, 4 with nothing to compare. Two exit codes change: RUST-SWITCHREFUSAL-01, and
  the reactor guard's start-up crash, which comes from stz_reactor.dll, still the same Zig file on both sides, and
  crashes on both (RUST-REACTORFLAKE-01, for wave 3). The other 77 differ in live values, seeds, ports and random
  content.

The guards were revised for haro v0.87, whose `Pow` of two integers is an exact integer (b24b2fbd9); they give 71 of
72 on both v0.86 and v0.87. The whole record is `guard/results/wave2-staging-evidence.txt`.
