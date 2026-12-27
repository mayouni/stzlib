# Wave 3 of the switch

Prepared 2026-12-20 by the stzlib-rust desk. Step S3 of `SWITCH-PLAN.md`, third wave: the groups every program
loads. It runs after waves 1 and 2 (`WAVE-1.md`, `WAVE-2.md`), on the shared engine's build with Rust groups (S2,
`S2-BUILD-SPEC.md`, the Haro desk's).

## The groups (7), in two parts

    stz_list stz_yielder stz_string stk_string stz_number stz_stats stz_matrix

All seven build for `x86_64-pc-windows-gnu` except stz_matrix (C++-backed, `x86_64-pc-windows-gnullvm`).
stz_yielder reads stz_list's objects and switches with it (`WAVE-2.md`); stk_string is stz_string's twin and the two
switch together.

Four of the seven have a row open in `SWITCH-READY.md`, and S4 says a group whose row is not settled does not
switch. So the wave goes in two parts:

| Part | Groups | When |
|---|---|---|
| 3a | stz_stats, stz_matrix | Ready now |
| 3b | stz_list with stz_yielder, stz_string with stk_string, stz_number | Ready since 2026-12-27: the three rows below are settled |

The three rows, all settled:

- **stz_string, stk_string: STZLIB-REFUSEDARGS-01 (a). Settled 2026-12-27 in the library.** A helper such as
  stzStringLines, given a stzString, held a copy of the object that shared its engine string, and the helper's first
  edit freed that string: the caller's text then read as "" on the Zig, and was refused on the Rust. It was not
  RemoveEmptyLines alone: 21 helpers had it. Now the helper's first edit leaves the caller's string alone and takes
  one of its own (`stzString._BorrowEngine`). `base/test/string/string_helpers_borrow_narrated.haro` holds it.
- **stz_number: STZLIB-REFUSEDARGS-01 (b). Settled by stzlib-math at a942a1df0:** the library answers IsEven of a
  fraction itself, and the engine is not asked.
- **stz_list: excursions/triples. Settled 2026-12-27: no test pins the Zig's empty answer.** The program compares two
  forms of one call with each other, and every one of its 1,493 assertions has the same verdict on both engines. Only
  the values it prints differ, and the Rust's are the correct ones.

The rehearsal below, of 2026-12-20, showed the three rows were the only things that stand: the sweep finds them in four programs
(`reflect/string_defects`, `string/stzStringInserter_defects`, `excursions/invariants`, `excursions/triples`) and
nothing else against any of the seven groups.

## The build, for the Haro desk

Part 3a:

    python engine/build_engine.py --staging --build --rust=<the 30 of wave 1>,<the 41 of wave 2>,stz_stats,stz_matrix

Part 3b: the same line with `stz_list,stz_yielder,stz_string,stk_string,stz_number`
added. The earlier waves' groups stay in the list: a build without them would put their Zig back.

**stk_string did not build from 2026-12-17 21:08 to 2026-12-20** (stzlib d42d5f4d8 to 2e2a559ca). It compiles
string's sources by path, and when string moved onto `stz_zmath` and `stz_sha256` its manifest was not given them.
Found building this wave; fixed by adding the two dependencies. Six other crates compile another crate's sources
(audiodev, gui, natlang, pool, reactor, wasm). natlang and pool built in wave 2; reactor, wasm and audiodev were
built on 2026-12-20 and build; gui (wave 5, C++) is checked at its wave.

## The checks after the build (this desk)

1. `BUILT.txt` reads `built rust <sha256>` for the wave's groups, and each SHA-256 equals this desk's own build of
   the same commit.
2. **The guards**, each on its library in the shared folder:

   | Guard | Library | Also needs |
   |---|---|---|
   | list_guard | stz_list | |
   | yielder_guard | stz_yielder | `STZ_LIST_DLL`, naming the Rust stz_list in the same folder |
   | string_guard (eight parts) | stz_string, then stk_string through the same `STZ_STRING_DLL` | |
   | number_guard | stz_number | |
   | stats_guard (five parts) | stz_stats | `STZ_WGPU_DLL`, the folder's `wgpu_native.dll`, for scene e11 (25 assertions); without it they print NOT RUN and the guard exits non-zero |
   | matrix_guard | stz_matrix | |

3. **The library sweep**, as in `WAVE-1.md` check 3, against the wave-2 run and the Zig run. The part passes when
   every difference is one already explained in `SWITCH-READY.md`, `WAVE-1.md`, `WAVE-2.md`, or a live
   measurement.

A failure in 2 or 3 that is not already explained sends the part back: one build without its groups.

## Who is told

The owning desks named in `PORT-MAP.md`: stzlib-math (stz_number, stz_stats, stz_matrix) and stzlib-general
(stz_list, stz_yielder, stz_string, stk_string). Central relays.

## The rehearsal

Run by this desk on 2026-12-20, in a folder of its own: the wave-2 folder (`WAVE-2.md`) with the seven Rust
libraries, built from stzlib 69652d6d5 plus the stk_string fix (2e2a559ca), put in place of the Zig ones. All seven
groups were rehearsed together, so the sweep shows what part 3b would bring as well as part 3a. One cargo invocation
per group under a memory cap of 5,000 MB: peak committed 917 MB. One haro.exe for every side, the same as waves 1
and 2.

**Check 2, the guards: 7 of 7 green, 7,844 assertions.** list 462, yielder 132 (with the Rust stz_list), string 2,588
and stk_string 2,588, number 341, stats 1,262 (with `STZ_WGPU_DLL`; the first run without it left scene e11's 25
not run), matrix 471.

**Check 3, the sweep.** The 784 programs on the wave-3 folder, compared with the wave-2 run of the evening before
(the closer reference: it differs from wave 3 by these seven groups alone) and with the Zig run: **705 the same as
wave 2, 77 different, 2 with nothing to compare** (691 the same as Zig). 66 of the 77 are programs already explained
in `WAVE-1.md` and `WAVE-2.md`. The other 11:

| programs | what differs | why |
|---|---|---|
| reflect/string_defects, string/stzStringInserter_defects | the destroyed string handle is refused: "argument 1 is no live handle" | the open row STZLIB-REFUSEDARGS-01 (a); part 3b |
| excursions/invariants | IsEven of a fraction raises | the open row STZLIB-REFUSEDARGS-01 (b); part 3b |
| excursions/triples | the classifier answers `[ [ "1", [ 1 ] ], ... ]` where the Zig answered `[ ]` | the open row on stz_list; the Rust is the correct one |
| 4 (stzapp body, find needle first, neural embed seam, unicode semantics) | "Executed in" against "Executed in almost" | the timer's wording, run to run |
| security/secret_memory | the early-exit sibling's count, 10,900 against 9,800 | a timing measurement |
| system/security_sentinel | the host ticked the sentinel 5 times against 6 | a timing measurement |
| datetime/stzDate_defects | every live offset one day early (3 failures) | the run crossed local midnight: the test's expected date is the local one, the engine's today is UTC on both the Zig and the Rust (`datetime.zig` and `datetime.rs` alike). Rerun at 01:25 local: green on Zig, wave 2 and wave 3. Not a wave-3 matter; routed to the library desk |

Programs whose exit code differs between the wave-2 and wave-3 runs: the datetime one above; string_defects above;
perf/profile (6 CPU assertions failed once: a CPU reading under one 15.6 ms tick reads 0; rerun twice on wave 3 and
once each on wave 2 and Zig, all green); perf/engine_senses and perf/governed_loop, which flip from run to run
(`WAVE-1.md`); and reactive/stzReactor_defects, the start-up crash on either engine (HARO-STARTUP-CRASH-01).

**Part 3a (stz_stats, stz_matrix) is ready to switch: no program stands against it. Part 3b is ready on the guards
and waits only on its three rows.**

Evidence: `guard/results/wave3-rehearsal-evidence.txt`.

## Part 3a on staging: the answers pass, stz_stats to be built once more (2026-12-22)

Built by the Haro desk from stzlib 5c7b290f2, 73 Rust groups, and checked by this desk with haro v0.88:

- **Check 1:** 73 of 73 staged libraries equal this desk's own build byte for byte, nothing masked.
- **Check 2:** stats_guard 1262 of 1262, matrix_guard 471 of 471.
- **Check 3:** 784 programs, 701 the same, 76 different, 7 with nothing to compare; the 19 with a timeout or a changed
  exit code run again on both engines. No difference in an answer comes from stz_stats or stz_matrix.
- **The times found one thing:** k-means took 2.5 times as long on the Rust stz_stats, whose loops ran without the AVX
  the shared Zig uses. Fixed in the source (RUST-STATSWIDE-01), level with the Zig now.

**stz_matrix passes. stz_stats passes on its answers and is built again from the fix before it is shared**; the check
of that build is its bytes, its guard and the k-means times. The records are `guard/results/wave3a-staging-evidence.txt`
and `guard/results/stats-wide-bench.txt`.

### The reading of number lists, once more before the build (RUST-LISTREAD-01, 2026-12-22)

The Rust asked the host two questions for each item of a list of numbers, its kind and its value, where the Zig asked
one. The host answers 0 for an item that is no number, so the value alone settles every item that is not 0, and the
kind is asked for only on a 0. Answers and refusals are unchanged; two lists of 1,536 numbers take 1.11 times the Zig's
time where they took 1.57. It changes six libraries: stz_similarity, stz_stats, stz_matrix, stz_geo, stz_graph and
stz_gpu. The record is `guard/results/list-read.txt`.

### The verdict on the build from bcc349911: part 3a passes, and stz_file is owed (2026-12-23)

- **stz_stats and stz_matrix pass.** 73 of 73 staged libraries equal this desk's build byte for byte; stats_guard 1262
  of 1262, matrix_guard 471 of 471; k-means takes 1.0 to 1.2 times the Zig's time where it took 2.5.
- **stz_file, switched in wave 1, was behind the Zig** (RUST-FILEDRIFT-01). The Zig gained three names on 2026-12-22
  (stzlib 90999da77: the real path of a file, junctions, links) and the Rust had none of them. Bringing them over showed
  an older difference: the Rust did not list a junction among a folder's folders. Both are in the source now, and
  `guard/file_realpath_guard.haro` holds them, 33 of 33 on the Zig and on both Rust twins.
- **The build to share is the next one**, from the commit that carries this or a later one.
- **A check to run before every verdict:** `tools/names_check.haro` reads both sources and names what the Zig offers and
  the Rust does not. It takes under a second. It reports the three names on the source of this build, and none now.

The record is `guard/results/wave3a-verdict.txt`.

### The verdict on the build from e3d77d24a: the 73 groups pass, one library line is owed first (2026-12-23)

The build that would be shared, checked with a fixed copy of haro v0.90. Evidence: `guard/results/wave3a-share-check.txt`.

- **Names:** 3,184 names in the Zig bridges, 0 the Rust does not have.
- **Bytes:** 73 of 73 libraries equal this desk's own build from a clean copy of the commit.
- **Guards:** the libraries changed since the last check are green, 2,898 assertions in 8 guards.
- **Sweep:** 784 programs on the Zig and on the Rust; 706 the same, 76 differ, 2 print nothing. Of the 76, 73 differ in
  measured times, ports, random values, folder names or last digits. The other three:
  - `perf/metrics_monitor` stops on the Rust on every run. `stzPerfMonitor.RunFor` passes a fraction of a millisecond
    to `StzEngineTimeSleepMs`, and the Rust refuses a fraction (RUST-SWITCHREFUSAL-01, ruled). **The library's line has
    to round the wait before the build is shared**, or RunFor stops for every user (RUST-RUNFOR-01).
  - `reactive/stzReactor_defects` crashes on some runs on either engine. stz_reactor is Zig on both sides.
  - `math/tutor_math` failed once and passed three reruns on each engine. Its first wrong answer throws 500 unseeded
    coins and is right by luck when 255 fall heads, 3.2% of runs (EDU-UNSEEDEDWRONG-01).
- **Time:** k-means takes about 1.25 times the Zig's, median of five alternated rounds.

## stz_process changed after the staged build: what an uninstall can miss behind a link (2026-12-23)

`rules_left` counts the entries of a folder's tree that still name a container, and an uninstall is called clean when it
answers 0 (RUST-RULESLEFT-JUNCTION-01). Run on junctions made for it, each engine called a folder clean that was not:

| The tree holds a leftover rule and | Zig | Rust, staged | Rust, now |
|---|---|---|---|
| a junction to the folder that has the rule | found | **missed** | found |
| a junction back to its own folder | **missed**, 4,672 entries walked | found | found |
| a junction to a folder that is gone | **missed** | found | found |

The Rust now follows a link, enters each real folder once, and passes over what it cannot open.
`guard/process_links.haro` holds it: 21 of 21, where the staged Rust has 3 lines wrong and the Zig 10. The frozen
`process_guard.haro` stays 230 of 230, and a tree of 16,448 entries with no link gives the same count in the same time.
The library's three boundary tests pass on the Rust now, on the Rust shared, and on the Zig: 30 of 30, 36 of 36 and
36 of 36. (Commit 8e2c22d89 said this of the Zig before it was true: the folder taken for the Zig held the shared Rust.
The Zig was run after, and alone. These tests use fixed names under TEMP, so two desks cannot run them at one time.)

**The rebuild.** Staging's stz_process, built alone from 8e2c22d89, passes for sharing (2026-12-23): the bytes of this
desk's clean build, sha256 5bbd788b2e393b5a, the one library of 98 that differs from the shared engine; process_links 21
of 21 and process_guard 230 of 230 on it.

**Shared.** The build e3d77d24a was shared on 2026-12-23 at 16:43 with the older stz_process (the column "staged"); the
corrected library replaced it, alone, at 23:12 the same day (RUST-RULESLEFT-SHARE-01). A folder
that cannot be opened is still not reported: its own entry is counted, what is inside is not.

## Part 3b is ready to build (2026-12-27)

The three rows are settled (above). The five libraries, built by this desk from stzlib ee329da3b, were put in a copy of
the shared engine and compared with the shared engine itself, whose five are the Zig. haro 0.97 on both sides.

- **The guards, on the Rust:** list 462, yielder 132, string 2,588 on stz_string and 2,588 on stk_string, number 341.
  6,111 assertions, all green.
- **The 126 narrated guards** of string, reflect, list, excursions and number: every verdict the same on both engines.
  What differs is live timings and sizes, and the values `excursions/triples` prints.
- **The other 1,677 programs** of string, list and number, no timeout: 1,665 the same, 12 different. Six print Haro's
  note of a first compile on the side that ran first; five print random draws; `list/387_classify` prints the classes
  the Zig leaves empty.
- **One defect found and fixed:** `number/numeric_variance_authority` missed its 0.10 s on the Rust (RUST-LISTMARSHAL-SPEED-01,
  `SWITCH-READY.md`). So part 3b is built from ee329da3b or later.
- **Speed that stays behind:** `string/stzStringText_defects` reads 100,005 characters one at a time, 0.26 to 0.37 s on
  the Rust against 0.14 to 0.22 s on the Zig, a microsecond or so more per character. Its limit is 6 s.

- **The library's own change** (the helpers, 08732af40) was compared too, on the Zig: the 991 other string programs
  give the same output before and after it, but for the line numbers in error messages, which moved by 14.

stz_list and stz_yielder come from one commit, always: they read one list type.

## The staged build of 2026-12-27, checked: eight libraries may be shared

Staging holds stzlib 729d85b9a. Eight of its files are checked for sharing, on haro 0.97 (e1b0f54e). Each equals a
build made apart from it: the five of part 3b and stz_crypto this desk's, stz_stats and stz_matrix the math desk's.

| library | staged sha256 | now shared | its guard, on the staged file |
|---|---|---|---|
| stz_crypto | 2da8fbb1f104b2fc | Rust, with the fault of SECURITY-XMLCOST-01 | 309 of 309, es384 51 of 51, xml_cost 14 of 14 |
| stz_list | d751c862861d869f | Zig | 462 of 462 |
| stz_yielder | b6670646bf7650e0 | Zig | 132 of 132 |
| stz_string | c82f5e0b659e6366 | Zig | 2,588 of 2,588 |
| stk_string | f38f08b76c54e711 | Zig | 2,588 of 2,588 |
| stz_number | c70c3b082ed41e25 | Zig | 341 of 341 |
| stz_stats | 9d37c601b860c58c | Rust, without the ODE solver | 1,262 of 1,262 |
| stz_matrix | 24a58cceb1ec5416 | Rust, without the smoothing and the estimator | 471 of 471 |

- **Programs, all eight in place of the shared ones:** 92 that use mathematics, statistics, matrices, numbers or neural
  networks. None is worse. Seven fail alike on both. Five fail on the shared engine and pass here: ode, ode_limits,
  smoothlsq, estimator, estimator_limits, whose calls the shared libraries do not have.
- **The comparison of 1,677 programs above still holds for the five of part 3b.** The files tested then differ from the
  staged ones in five or six bytes: the checksum, and three source line numbers in error texts, each 32 higher because
  a function was added above them in the seam crate.
- **What it costs:** reading a text one character at a time from a program is about 1.7 times slower than on the Zig.
- **What stays:** the Zig files of the five are kept beside the shared engine, so that going back is a copy.

**RUST-D04, the Principal's ruling on RUST-SHARE8-01, 2026-12-27 17:10.** Asked by this desk "Share all eight checked
libraries in the shared engine?", the answer in chat was: **"Yes, share all eight"**. It covers the eight files named by
hash in the table above. The Haro desk copies them together and keeps the old ones beside them; this desk then checks
the shared files.

**Shared 2026-12-27 17:09, and checked.** The Haro desk copied the eight. This desk found each shared file equal, byte for
byte, to the one it had checked, and no other library changed. On the shared folder every guard above gives the same
counts, and the 92 programs end as they did on staging. The files of before stand beside them, named by their commit:
`stz_crypto.dll.c857ca2e3`, and `.e3d77d24a` for the seven others. With this, wave 3 is complete.
