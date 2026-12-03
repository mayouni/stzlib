# The end date of the engine's move to Rust, from the rates of U1 to U4

COMPASS-RUSTMOVE-01 (b) asked the stzlib-rust desk to measure the unpriced parts first and to propose an end date
from their rates. This is that proposal, put to the Principal as one row, RUSTPORT-ENDDATE-01. Read at stzlib
9f08c4dec (the map) and on the desk's commits of 2026-12-02 and 2026-12-03.

## What was measured

| unit | group | Zig lines (group, bridge, entry) | names | desk time, commit to commit | its frozen guard: Zig / Rust (first run) |
|---|---|---:|---:|---:|---|
| U1 | stz_numtheory | 362 | 16 | 29 min, with the seam and the toolchain | 156 / 172 of 172 |
| U2b | stz_histogram | 203 | 7 | about 26 min, with the handle type | 38 / 48 of 50 (the other 2: a shared object, below) |
| U3 | stz_regex over pcre2 | 909 | 17 | about 27 min, with the C build and its measurements | 100 / 111 of 111 |
| U4 | stz_tcp | 375 | 8 | about 12 min | 38 / 48 of 48 |
| -- | **all four** | **1,849** | **48** | **130 min from U1's start to U4's landing, the generator (U2), reports and landings included** | |

So the measured rate, all in, is **about 850 Zig lines, or 22 registered names, an hour of desk time**. It fell from
29 to 12 minutes a group as the seam, the generator and the C build were built once.

In every group the Rust library passed its whole guard on its first run, matched the Zig library's speed (0.988,
0.994, 1.002 of Zig at one named CPU) and was less than half its size. In every group the Zig library failed the input
rule, and in three it stopped the host process.

## What remains

- **195,465 production lines of Zig in 92 groups and the wasm slice** (197,314 reached by a domain at 9f08c4dec, less
  the four ported), and 3,252 registered names.
- At the measured rate that is **230 desk-hours**. The four groups were small and of the common kinds; the large ones
  are harder in ways not yet measured (lists: 374 names; the GPU and neural planes; the four C++ trees, clingo, HiGHS,
  Z3 and RmlUi). Taking 60 per cent of the remaining lines to sit in such groups, at twice the cost -- both of them
  assumptions, to be replaced by measurements -- gives **about 370 desk-hours**.
- **Zig is still being written**: +16,823 lines in the week to 9f08c4dec, about 20 desk-hours of new port each week at
  the measured rate, while part (a) of COMPASS-RUSTMOVE-01, no new Zig, is not ruled.

| desk-hours a week | with (a) ruled: no new Zig | without (a), at last week's rate of new Zig |
|---:|---|---|
| 15 | about 25 weeks: late May 2027 | the port never catches up |
| 25 | about 15 weeks: mid-March 2027 | about 74 weeks: mid-2028 |
| 40 | about 9 weeks: early February 2027 | about 19 weeks: April 2027 |

## The proposal, RUSTPORT-ENDDATE-01

- **(a) The end date: 30 April 2027**, at 25 desk-hours a week, with six weeks of margin for the kinds not yet
  measured -- **on condition that part (a) of COMPASS-RUSTMOVE-01, no new Zig in the engine, is ruled yes.** Without it
  no date holds: the engine grows about as fast as one desk ports. The date is re-proposed after the first list-heavy
  group and the first C++ group are measured.
- **(b) The order of the remaining groups**, each group's frozen guard first, as in U1 to U4:
  1. **stz_list**, early, to measure lists, the commonest kind not yet measured (154 names, 374 list names engine-wide);
  2. the **15 called groups the generator writes whole today** (stz_unicode, stz_unidata, stz_audiodev, stz_time,
     stz_uuid, stz_gridnav, stz_statemachine, stz_timeline, stz_testsrv, stz_validator, stz_polyglot, stz_tracectx,
     stz_reactive, stz_watch, stz_relations);
  3. handle groups, with **groups that share objects moved together** (stz_histogram with stz_perf, measured;
     stz_value with stz_list and stz_sound with stz_audiodev, to measure);
  4. the input-output groups: stz_file and stk_file, stz_system, stz_process, stz_fswatch, stz_http (curl, nghttp2),
     stz_ws (mbedtls, zlib), stz_reactor (libuv), stz_db, stz_seclog (sqlite);
  5. the text core: stz_string and stk_string (pcre2, utf8proc, snowball), stz_value, stz_hashmap, stz_table,
     stz_natlang;
  6. the numeric planes: stz_number, stz_matrix (ggml), stz_stats, stz_random, stz_geo, stz_graph;
  7. last, the device and model planes: stz_image, stz_neural (ggml), stz_gpu (wgpu), stz_window, stz_gui (RmlUi, C++),
     stz_a11y, stz_sound, stz_voice, and the logic family (kissat; clingo, HiGHS and Z3 are C++).
- **(c) The 22 groups no code calls** (PORT-MAP.md; RUSTPORT-UNCALLED-01): **retire them rather than port them.** No
  library file in stzlib calls them, and no sibling repository does either (searched read-only at each repository's
  HEAD on 2026-12-03: `stz` carries a copy of their bridge files, which define the names and call none). Each is
  loaded at every start of the library and is surface a process carries for nothing. The generator would write their
  seam whole, so porting them is cheap; retiring them is cheaper, and smaller.

## What the first switch needs, outside this desk

- **The Haro desk** makes `engine/build_engine.py` build or collect a Rust library into the shared engine's
  `zig-out/bin` (RUSTPORT-ENGINEDIR-01; the script empties its folder at each refresh, so Rust output cannot sit there).
- **A recording of real calls** for the replay the switch rule asks: haro.exe prints every native call when
  `HARO_TRACE_NATIVE` is set (`NCALL name(args)`), so a run of one application records the calls a group receives,
  and a replay tool sends them through both libraries and compares the answers. The tool is this desk's next piece of
  work.
- **`stz`**, the distribution, carries its own copy of the engine's Zig sources; moving it is part (c) of
  COMPASS-RUSTMOVE-01, not ruled.
