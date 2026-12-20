# PORT-MAP -- the engine's 97 domain entries, read for the move from Zig to Rust

This file maps what the move of Softanza's engine from Zig to Rust has to carry. It is the first unit, U0, of the
stzlib-rust desk, which moves the engine group by group by the method of the October 2026 proof of concept
(COMPASS-RUSTMOVE-01 (b), ruled 2026-12-02).

A **domain** (or group) is one engine library: one row of `core_domains` or `base_domains` in `engine/build.zig`,
built into one DLL, plus the wasm slice that `zig build wasm` makes. A **registered name** is a name the library
publishes to Haro when Haro loads it: Haro calls the library's `rpp_init`, and the library registers each name of its
Reg tables with the function that answers it. The **bridge generator** (unit U2) will produce, from one source, the
Rust side of every one of these names.

Read at stzlib **9f08c4dec** (origin/main, 2026-12-02 20:59 +0100). The table below is generated; the prose around it
is the desk's.

## How to read it again

```
git -C <stzlib> archive 9f08c4dec libraries/stzlib/engine/src libraries/stzlib/engine/build.zig | tar -x -C <folder>
STZ_REPO=<stzlib> STZ_REF=9f08c4dec STZ_SRC=<folder> STZ_OUT=PORT-MAP.md haro tools/portmap.haro
```

The tool reads the sources and git, and nothing else; it took 34 seconds. Its definitions are at its head. Two of them
decide what the numbers mean:

- a domain's **closure** is the set of Zig files reached from its entry file by `@import("<path>.zig")`. A file two
  domains reach is counted in both rows and once in the engine total; **own lines** are the lines of the files only that
  domain reaches;
- **production lines** are a file's lines before its first `test "` block, the proof of concept's rule.

## The standing count of registered names: 3,300

**3,300 distinct names** are registered by the engine at 9f08c4dec. This is the number the bridge generator has to
cover, since a name two libraries register (the string table is in both `stk_string` and `stz_string`) is written once.
Counted per library and summed, the same names make **3,938**.

**The instrument is checked against the libraries themselves.** `tools/names_truth.haro` loads each built library
into haro.exe and reads the names it registered (`RingVMCFunctionsList()` before and after each `LoadLib`). On the
estate's shared engine (built at aa2898dda, 92 libraries) the loaded names and the static count agree for
**every one of the 92 libraries: 3,871 names, 0 differences.** The first run found two differences, both from a name
Zig joins at compile time (`"stzengine" ++ "sparsefree"`, 87 names in `ring_bridge_matrix.zig` and one in
`ring_bridge_number.zig`); the parser now follows the join.

**The two earlier counts, reconciled (COMPASS-SUBSTRATE-08).** Both were taken at 1719303b8. Re-read there with this
tool:

| count | what it counted | this tool at 1719303b8 |
|---|---|---|
| 2,761 (the proof of concept's survey, `tools/survey.py`) | distinct `stzengine*` names in the entry and `ring_bridge_*` files of each `stz_` domain, summed over those domains; the `stk_` domains left out; a joined name read as `"stzengine"` alone (83 rows at that ref) | its rule reproduced exactly: **2,761** |
| 3,482 (the compass's measure of 2026-10-29) | each library's distinct names, summed over all libraries, so a name two libraries register counts twice | **3,483**, one apart |
| -- | the distinct names, what a generator covers | **2,856** |

So neither count was wrong: they answer two questions, and the survey's read 83 joined names as one. The estate
should quote **3,300 distinct names** (3,938 counted per library) at 9f08c4dec, and re-read it with the tool when it
matters.

## What the table says

**Size.** 500 Zig files, 252,198 lines, 202,281 production lines; 197,314 of them are reached by a domain. Summed,
the own lines are 133,815: about 63,500 production lines sit in files two or more domains share, and are ported once.

**Vendored C and C++.** 32 domains link at least one of the 25 vendored trees; two more (`stz_process`, `stz_voice`)
call only the operating system. `wgpu` and `accesskit` are loaded at run time and never linked: `wgpu_native.dll` is
itself a Rust library already behind this seam.

**Host guards.** 36 domains with registered names have no test file that calls one of their names directly; their
names number 416. `stz_numtheory` and `stz_bits` are the two SUBSTRATE-GUARD-01 named in October, and they still have
none in stzlib. 1,697 names are called directly by some test. A test that reaches a name through a library class is
not counted here; a group's frozen guard, written before its port, closes that gap for that group.

**Groups the library loads and never calls.** 22 domains have registered names that no library file calls, outside
the engine's own loaders: `stz_text`, `stz_codec`, `stz_bits`, `stz_solver`, `stz_cache`, `stz_stream`, `stz_arith`,
`stz_profiler`, `stz_embed`, `stz_smallfn`, `stz_numtheory`, `stz_splitter`, `stz_pattern`, `stz_stringart`,
`stz_display`, `stz_constraint`, `stz_ccode`, `stz_namedvars`, `stz_adverb`, `stz_sectmerge`, `stz_deepops`,
`stz_reaxis`. Together: 215 names, 4,905 own production lines. Each is loaded at every start of the library (its
`engine/stz_*.haro` file calls `LoadLib`), so each is surface a process carries for nothing. Checked by hand on
`stz_smallfn`: its 19 names appear nowhere in the library but in its own loader's comment. Whether such a group is
ported or retired is not this desk's to decide alone; the desk proposes that question with the end date. The map reads
stzlib only: a sibling repository may call one of them.

**Owners.** The owning desk is read from who calls a domain: the library folder whose files call its names most, and
the desk `protocol/SCOPES.md` names for that folder (marked S), or the plane's desk where SCOPES names none (marked P).
For 13 folders no desk is named (`base/common`, `base/file`, `base/network`, `base/system`, `base/reactive`,
`base/datetime`, `base/data`, `base/i18n`, `base/table`, `base/perf`, `base/linguistic`, `base/geo`, `base/cluster`), so
35 domains have no owning desk to tell before their port. The desk asks Central who owns them.

**Zig still being written.** In the 7 days before 9f08c4dec, 41 commits changed engine sources: **+16,823 and -331
Zig lines.** Most of it is two planes: `stz_testoor` (+6,881) and `stz_logic` (+5,231, with `stz_asp`, `stz_highs` and
`stz_z3` beside it). Part (a) of COMPASS-RUSTMOVE-01, no new Zig from the ruling, is not ruled; until it is, this figure
is reported every week, and it is the rate the port has to beat.

## The first units, as the map places them

- **U1 -- `stz_numtheory`**: 687 lines, 16 names, no vendored C, no guard in stzlib, no caller. The proof of concept's
  first group, unchanged in Zig since its pin (1719303b8); it proves the seam on today's haro.exe.
- **U3 -- `stz_regex`**: 1,234 lines, 17 names, pcre2 and utf8proc; 10 of its names called by a test today.
- **U4 -- one input-output group**, chosen at U4 from `stz_fswatch` (602 lines, 4 names), `stz_tcp` (830, 8),
  `stz_system` (1,273, 28) and `stz_process` (1,713, 37, the operating system's boundary).

## What this instrument does not read

- An `@import` of a module named in build.zig (`@import("gph")`), as opposed to a path, is not followed; such modules
  are named in the closure of the domains that import them by path.
- The C ABI exports (`@export`), the seam of the wasm slice and of a host other than Haro, are not counted as
  registered names. `stz_wasm` registers none.
- Registered names are checked against loaded libraries at aa2898dda, not at 9f08c4dec: between the two refs the
  engine changed in 13 files (`build.zig`, `z3`'s bridge, entry and `z3_build/` sources, four `testoor_*.zig` files),
  and the shared engine lacks `stz_logic`, `stz_asp` and `stz_highs`, whose names are counted statically only.

<!-- portmap:begin -- generated by engine/rust/tools/portmap.haro at 9f08c4dec; edit the tool, not these lines -->

```
domains 97; .zig files 500; raw lines 252198; production lines 202281, of which reached by a domain 197314; own lines summed 133815
names: Reg-table rows 3301; distinct in all files 3300; distinct reached by a domain 3300; summed per DLL 3938 (Reg rows summed per DLL 3940); POC survey rule 3287
guards: domains with names and no test calling one 36; names a test calls directly 1697
week before 9f08c4dec: 41 commits to engine sources, .zig +16823 -331
```

| domain | files | production lines (closure) | own lines | registered names | vendored C or C++ | host guard (names a test calls directly) | owning desk -- calling folder | Zig churn, 7 days |
|---|---:|---:|---:|---:|---|---|---|---:|
| stk_string | 34 | 23922 | 40 | 535 | utf8proc, pcre2, snowball | yes: 342 of 535 names, 27 files | stzlib-general (S) -- base/string/ | +0 -0 |
| stk_datetime | 4 | 1248 | 46 | 50 | - | yes: 2 of 50 names, 2 files | no desk named -- base/datetime/ | +0 -0 |
| stk_file | 6 | 9876 | 23 | 38 | - | yes: 15 of 38 names, 52 files | no desk named -- base/file/ | +539 -6 |
| stk_locale | 5 | 872 | 19 | 15 | - | yes: 15 of 15 names, 4 files | no desk named -- base/i18n/ | +0 -0 |
| stz_string | 34 | 23981 | 99 | 535 | utf8proc, pcre2, snowball | yes: 342 of 535 names, 27 files | stzlib-general (S) -- base/string/ | +0 -0 |
| stz_datetime | 4 | 1273 | 71 | 50 | - | yes: 2 of 50 names, 2 files | no desk named -- base/datetime/ | +0 -0 |
| stz_file | 6 | 9889 | 36 | 38 | - | yes: 15 of 38 names, 52 files | no desk named -- base/file/ | +539 -6 |
| stz_locale | 5 | 879 | 26 | 15 | - | yes: 15 of 15 names, 4 files | no desk named -- base/i18n/ | +0 -0 |
| stz_regex | 4 | 1234 | 193 | 17 | utf8proc, pcre2 | yes: 10 of 17 names, 1 files | stzlib-general (S) -- base/regex/ | +0 -0 |
| stz_bytes | 5 | 890 | 484 | 25 | - | yes: 20 of 25 names, 2 files | stzlib-math (S) -- base/number/ | +0 -0 |
| stz_json | 4 | 1047 | 722 | 19 | - | yes: 17 of 19 names, 3 files | no desk named -- base/file/ | +0 -0 |
| stz_url | 4 | 613 | 288 | 12 | - | yes: 12 of 12 names, 1 files | no desk named -- base/network/ | +0 -0 |
| stz_system | 4 | 1273 | 948 | 28 | - | yes: 10 of 28 names, 12 files | no desk named -- base/system/ | +0 -0 |
| stz_unicode | 4 | 1229 | 247 | 40 | utf8proc | yes: 6 of 40 names, 3 files | stzlib-general (S) -- base/string/ | +0 -0 |
| stz_meta | 7 | 1962 | 1637 | 13 | - | yes: 12 of 13 names, 1 files | none found -- called only by engine/stzMeta.haro | +0 -0 |
| stz_value | 6 | 1424 | 236 | 29 | utf8proc | none | stzlib-general (S) -- base/list/ | +0 -0 |
| stz_number | 4 | 1450 | 1125 | 48 | - | yes: 18 of 48 names, 3 files | stzlib-math (S) -- base/number/ | +0 -0 |
| stz_list | 12 | 9873 | 1532 | 154 | utf8proc | yes: 7 of 154 names, 4 files | stzlib-general (S) -- base/list/ | +0 -0 |
| stz_hashmap | 7 | 1720 | 532 | 23 | utf8proc | none | stzlib-graphics (S) -- base/graph/ | +0 -0 |
| stz_unidata | 6 | 1429 | 1104 | 34 | sqlite | yes: 19 of 34 names, 2 files | no desk named -- base/data/ | +0 -0 |
| stz_table | 10 | 4089 | 2013 | 44 | utf8proc | yes: 23 of 44 names, 3 files | no desk named -- base/table/ | +0 -0 |
| stz_matrix | 10 | 5251 | 2280 | 88 | ggml | yes: 19 of 88 names, 5 files | stzlib-math (S) -- base/number/ | +420 -0 |
| stz_random | 4 | 923 | 598 | 14 | - | yes: 1 of 14 names, 1 files | stzlib-math (S) -- base/number/ | +423 -0 |
| stz_csv | 4 | 666 | 341 | 8 | - | none | no desk named -- base/file/ | +0 -0 |
| stz_stats | 47 | 31018 | 17321 | 205 | utf8proc, wgpu (loaded at run time) | yes: 59 of 205 names, 16 files | stzlib-math (S) -- base/number/ | +727 -7 |
| stz_graph | 5 | 5013 | 2554 | 61 | - | yes: 8 of 61 names, 8 files | stzlib-graphics (S) -- base/graph/ | +0 -0 |
| stz_text | 5 | 839 | 433 | 11 | - | none | none found | +0 -0 |
| stz_yielder | 13 | 9398 | 1057 | 15 | - | yes: 6 of 15 names, 1 files | stzlib-general (S) -- base/list/ | +0 -0 |
| stz_uuid | 4 | 488 | 163 | 6 | - | none | no desk named -- base/system/ | +0 -0 |
| stz_codec | 4 | 560 | 235 | 7 | - | none | none found | +0 -0 |
| stz_bits | 4 | 621 | 296 | 20 | - | none | none found | +0 -0 |
| stz_html | 6 | 1524 | 1118 | 20 | - | yes: 11 of 20 names, 2 files | no desk named -- base/file/ | +0 -0 |
| stz_http | 11 | 3239 | 1370 | 36 | curl, nghttp2 | yes: 22 of 36 names, 10 files | stzlib-security (S) -- base/security/ | +0 -0 |
| stz_tcp | 5 | 830 | 375 | 8 | - | yes: 8 of 8 names, 4 files | no desk named -- base/network/ | +0 -0 |
| stz_ws | 9 | 3624 | 3169 | 62 | mbedtls, zlib | yes: 21 of 62 names, 4 files | no desk named -- base/network/ | +0 -0 |
| stz_image | 14 | 5816 | 4405 | 79 | zlib, stb, libwebp, quirc | yes: 2 of 79 names, 2 files | stzlib-intelligence (P) -- base/image/ | +0 -0 |
| stz_fswatch | 4 | 602 | 277 | 4 | - | yes: 4 of 4 names, 1 files | no desk named -- base/file/ | +0 -0 |
| stz_time | 4 | 446 | 121 | 6 | - | yes: 4 of 6 names, 47 files | stzlib-security (S) -- base/security/ | +0 -0 |
| stz_pool | 5 | 1006 | 681 | 16 | - | yes: 12 of 16 names, 6 files | no desk named -- base/common/ | +0 -0 |
| stz_resilience | 4 | 819 | 141 | 13 | - | yes: 11 of 13 names, 3 files | no desk named -- base/common/ | +0 -0 |
| stz_histogram | 4 | 528 | 84 | 7 | - | none | no desk named -- base/common/ | +0 -0 |
| stz_reactor | 8 | 5003 | 3938 | 47 | libuv, curl, nghttp2, mbedtls | yes: 11 of 47 names, 10 files | no desk named -- base/reactive/ | +0 -0 |
| stz_tracectx | 4 | 509 | 184 | 6 | - | yes: 3 of 6 names, 5 files | no desk named -- base/common/ | +0 -0 |
| stz_testsrv | 5 | 753 | 313 | 4 | - | yes: 4 of 4 names, 6 files | no desk named -- base/network/ | +0 -0 |
| stz_geo | 12 | 8766 | 8441 | 105 | - | yes: 8 of 105 names, 9 files | no desk named -- base/geo/ | +0 -0 |
| stz_compress | 5 | 1137 | 812 | 12 | zlib | yes: 3 of 12 names, 2 files | no desk named -- base/file/ | +0 -0 |
| stz_solver | 4 | 536 | 64 | 8 | - | none | none found | +0 -0 |
| stz_db | 4 | 844 | 519 | 12 | sqlite | none | no desk named -- base/data/ | +0 -0 |
| stz_polyglot | 4 | 768 | 443 | 2 | tree-sitter | none | stzlib-general (S) -- base/meta/ | +0 -0 |
| stz_watch | 4 | 527 | 202 | 11 | - | yes: 2 of 11 names, 76 files | no desk named -- base/cluster/ | +0 -0 |
| stz_perf | 5 | 2040 | 1596 | 56 | - | yes: 5 of 56 names, 9 files | no desk named -- base/perf/ | +0 -0 |
| stz_testoor | 36 | 12940 | 12615 | 14 | - | yes: 7 of 14 names, 3 files | stzlib-testoor (S) -- base/testoor/ | +6881 -137 |
| stz_seclog | 7 | 2009 | 1180 | 33 | sqlite | yes: 11 of 33 names, 7 files | stzlib-security (S) -- base/security/ | +0 -0 |
| stz_cache | 4 | 536 | 211 | 9 | - | none | none found | +0 -0 |
| stz_stream | 4 | 514 | 189 | 10 | - | none | none found | +0 -0 |
| stz_process | 5 | 1713 | 1388 | 37 | (OS: userenv, advapi32) | yes: 34 of 37 names, 10 files | stzlib-security (S) -- base/security/ | +98 -2 |
| stz_arith | 4 | 509 | 184 | 2 | - | none | none found | +0 -0 |
| stz_profiler | 4 | 548 | 223 | 9 | - | none | none found | +0 -0 |
| stz_crypto | 9 | 4224 | 3163 | 58 | mbedtls | yes: 16 of 58 names, 26 files | stzlib-security (S) -- base/security/ | +0 -0 |
| stz_embed | 4 | 519 | 194 | 10 | - | none | none found | +0 -0 |
| stz_smallfn | 4 | 501 | 176 | 19 | - | none | none found | +0 -0 |
| stz_numtheory | 4 | 687 | 122 | 16 | - | none | none found | +0 -0 |
| stz_splitter | 4 | 626 | 301 | 9 | - | none | none found | +0 -0 |
| stz_pattern | 4 | 579 | 99 | 9 | - | none | none found | +0 -0 |
| stz_stringart | 4 | 577 | 252 | 9 | - | none | none found | +0 -0 |
| stz_display | 4 | 604 | 279 | 8 | - | none | none found | +0 -0 |
| stz_constraint | 4 | 611 | 286 | 12 | - | none | none found | +0 -0 |
| stz_natlang | 7 | 1778 | 715 | 26 | utf8proc | yes: 2 of 26 names, 1 files | no desk named -- base/linguistic/ | +0 -0 |
| stz_ccode | 4 | 679 | 354 | 8 | - | none | none found | +0 -0 |
| stz_reactive | 4 | 631 | 306 | 11 | - | none | no desk named -- base/reactive/ | +0 -0 |
| stz_namedvars | 4 | 593 | 268 | 12 | - | none | none found | +0 -0 |
| stz_adverb | 4 | 503 | 178 | 7 | - | none | none found | +0 -0 |
| stz_timeline | 4 | 538 | 213 | 9 | - | yes: 8 of 9 names, 2 files | no desk named -- base/common/ | +0 -0 |
| stz_gridnav | 4 | 505 | 180 | 9 | - | yes: 8 of 9 names, 1 files | stzlib-graphics (S) -- base/graph/ | +0 -0 |
| stz_sectmerge | 4 | 521 | 196 | 7 | - | none | none found | +0 -0 |
| stz_deepops | 4 | 516 | 191 | 7 | - | none | none found | +0 -0 |
| stz_reaxis | 4 | 499 | 174 | 6 | - | none | none found | +0 -0 |
| stz_agentslots (stz_softanzuter until 2026-12-20) | 6 | 1320 | 995 | 31 | - | yes: 17 of 31 names, 1 files | stzlib-intelligence (P) -- base/agentic/ | +0 -0 |
| stz_similarity | 6 | 1559 | 138 | 9 | - | yes: 5 of 9 names, 2 files | stzlib-math (S) -- base/number/ | +0 -0 |
| stz_validator | 4 | 547 | 222 | 10 | - | yes: 4 of 10 names, 1 files | no desk named -- base/common/ | +0 -0 |
| stz_sequence | 4 | 629 | 304 | 10 | - | yes: 8 of 10 names, 1 files | stzlib-math (S) -- base/number/ | +0 -0 |
| stz_intseq | 4 | 653 | 328 | 11 | - | none | no desk named -- base/common/ | +0 -0 |
| stz_relations | 4 | 537 | 212 | 8 | - | yes: 8 of 8 names, 1 files | no desk named -- base/common/ | +0 -0 |
| stz_statemachine | 4 | 610 | 285 | 10 | - | yes: 9 of 10 names, 1 files | no desk named -- base/common/ | +0 -0 |
| stz_logic | 7 | 5210 | 4885 | 55 | kissat | none | stzlib-math (P) -- base/logic/ | +5231 -7 |
| stz_asp | 4 | 682 | 357 | 9 | clingo | none | stzlib-math (P) -- base/logic/ | +371 -0 |
| stz_highs | 4 | 638 | 313 | 3 | highs | none | stzlib-math (P) -- base/logic/ | +313 -0 |
| stz_z3 | 4 | 533 | 208 | 2 | z3 | none | stzlib-math (P) -- base/logic/ | +208 -0 |
| stz_neural | 31 | 25675 | 16037 | 202 | ggml, wgpu (loaded at run time), stb, utf8proc | yes: 132 of 202 names, 79 files | stzlib-intelligence (P) -- base/neural/ | +56 -7 |
| stz_gpu | 26 | 23405 | 12584 | 258 | wgpu (loaded at run time), zlib, stb, harfbuzz, sheenbidi | yes: 192 of 258 names, 82 files | stzlib-gpu (P) -- base/gpu/ | +404 -144 |
| stz_window | 4 | 842 | 517 | 23 | glfw | none | stzlib-graphics (S) -- base/graphics/ | +0 -0 |
| stz_gui | 6 | 2234 | 673 | 33 | rmlui, harfbuzz, sheenbidi, stb | yes: 7 of 33 names, 4 files | stzlib-gui (S) -- base/gui/ | +0 -0 |
| stz_a11y | 4 | 978 | 653 | 8 | accesskit (loaded at run time) | yes: 1 of 8 names, 1 files | stzlib-gui (S) -- base/gui/ | +0 -0 |
| stz_sound | 13 | 7784 | 4095 | 117 | miniaudio | yes: 68 of 117 names, 21 files | stzlib-sound (S) -- base/sound/ | +0 -0 |
| stz_audiodev | 5 | 987 | 190 | 25 | miniaudio | yes: 16 of 25 names, 18 files | stzlib-sound (S) -- base/sound/ | +0 -0 |
| stz_voice | 6 | 2011 | 1686 | 37 | (OS: SAPI) | yes: 18 of 37 names, 1 files | stzlib-sound (S) -- base/sound/ | +0 -0 |
| stz_wasm (slice) | 10 | 10337 | 544 | 0 | - | (no names) | none found | +0 -0 |

<!-- portmap:end -->
