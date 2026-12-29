# Switch readiness, group by group

State on 2026-12-18. "Switch" means: the shared engine loads the Rust library of a group in place of the Zig one.
The switch and the deletion of the Zig are this desk's, by the charter; how they are done is in `SWITCH-PLAN.md`.
This file says what this desk's evidence shows.

## The evidence

1. **Guard.** Each of the 97 groups has a guard, frozen before either library ran, green on both libraries
   (`tools/portstatus.haro`, `guard/results/`).
2. **Seam gate.** Each Rust library registers exactly the Zig's names (`tools/seam_gate.haro`).
3. **Switch sweep.** 784 of the library's own test programs, each run on a Zig engine folder and on a Rust one:
   674 the same on the first run (`guard/results/switch-sweep-evidence.txt`); the 19 model programs compared
   against a Zig built at the same CPU level (`guard/results/switch-sweep-models-evidence.txt`).

A group is listed **ready** when all three hold and no program of the sweep stands against it. The sweep is evidence
at the level of programs: it does not say which group each program loads, so "ready" means "nothing found against".

## Groups with something to settle before their switch (11; stz_softanzuter settled 2026-12-20)

| Group | What stands | Whose move |
|---|---|---|
| stz_neural | It was built at x86-64-v2, where the shared Zig is built for the machine it runs on: the model programs took 2091 s against 1195 s. Since 2026-12-28 it holds ggml's arithmetic at two levels and chooses at run time (SUBSTRATE-CPU-SPEED-01, `WAVE-4.md`): the same speed as the Zig, the same answers, and it still loads on a processor without AVX2. | SETTLED 2026-12-28 by this desk; to be built and staged, then the Principal's word |
| stz_string, stk_string | `reflect/string_defects` and `string/stzStringInserter_defects` read a string handle that `stzStringLines.RemoveEmptyLines()` destroyed. The Zig answers ""; the Rust refuses (RUST-SWITCHREFUSAL-01). | SETTLED 2026-12-27: the library no longer frees the caller's string (`WAVE-3.md`) |
| stz_number | `excursions/invariants` gives IsEven 2.5. The Rust refuses. | SETTLED by stzlib-math at a942a1df0 |
| stz_timeline | `common/stzEngineTimeline_defects` gives AddEvent 2.5. The Rust refuses. | SETTLED 2026-12-30: AddEvent takes the whole part itself (`WAVE-5.md`) |
| stz_locale, stz_resilience | Both engines refuse; two tests look for the Zig's words ("must be a text", "circuit breaker was destroyed"). The Rust's refusal names the function and the argument. | SETTLED 2026-12-30: the two tests take either engine's words (`WAVE-5.md`) |
| stz_reactor | The version text differs ("stz_reactor 1 (Rust standard library...)" against libuv's "1.52.1"), pinned by `55_reactor` and `57_reactor_async_tcp`. A kill before the child starts answers -4, as reactor.zig documents; the Zig answers -4083 because it hands libuv a process record that was never started (a Zig defect, not copied). | SETTLED by this desk, 2026-12-27: the two tests take either library's version text (`WAVE-4.md`) |
| stz_http | By design: written on the standard library, where the Zig is libcurl. It had HTTP/1.1 only (`71_http2`); a body past 4 MiB is read where the Zig answers -2 (`73_http_loopback`). A gzip body is returned as it came with status 200, where the Zig's libcurl (built without zlib) fails with -1 (`72_http_features`): neither engine kept the library's promise of a decoded body. Corrected 2026-12-25: the -1 was a build fault of curl 8.24's zlib switch, repaired in stzlib 39e662415; the Zig now decodes, and since the same day the Rust does too (`guard/results/http-gzip.txt`). The size limit is one since 2026-12-27: 4 MiB and -2 on both (HTTP-BODYLIMIT-01). HTTP/2 is ported since 2026-12-27 (RUST-HTTP2-01): `71_http2` passes on both. | SETTLED 2026-12-27; to be built and staged, then the Principal's word |
| stz_softanzuter | Renamed stz_agentslots, 2026-12-20 (SOFTANZUTER-NAME-01): the StzEngineAgentSlot* names after the Zig's 31, which stay as aliases for one release; the loader takes either library. | SETTLED by this desk (`WAVE-4.md`, part 4c) |
| stz_list | `excursions/triples`: the Zig's classifier answers nothing for a list of numbers; the Rust classifies them. The Rust is the correct one. | SETTLED 2026-12-27: no test pins the Zig's answer (`WAVE-3.md`) |

stz_matrix was measured on 2026-12-16 (`guard/results/matrix-bench.txt`): its native product ran on one thread where the Zig spreads rows over up to twelve; the Rust now follows the same rule and is level with the shared Zig (23 to 28 ms against 20 to 21 ms at 768 x 768; a Zig at x86-64-v2 reads 29 to 40 ms). Its LU had the same gap and has the Zig's eight workers now (493 to 557 ms before, 165 to 252 ms now, against 150 to 235 ms, at n = 1536). stz_stats computed its large sums chunk after chunk where the Zig uses one thread per chunk; it uses threads now (not benched; the crate's test of a 4,194,304-value sum and the guard, 1262 of 1262, are green). Every other place where the Zig starts threads for a computation (top-k, UMAP's neighbour search, the spectrogram) already had them in the Rust.

Numeric passes over a list, settled on 2026-12-18 (RUST-LISTDENSE-01). `number/numeric_variance_authority` times ten
sample variances over a million integers against 0.10 s; the Zig takes 0.01 s and the Rust took 0.69 s. A list of
numbers now keeps its numbers as one array, computed on the first numeric pass and dropped at the first change, so the
Rust takes 0.01 s and the program answers the same on both engines. The list and yielder guards (462 and 132) are green,
and 105 list, number, stats and table programs differ only in live timings.

Taking a list of numbers in, settled on 2026-12-27 (RUST-LISTMARSHAL-SPEED-01). The same program failed its 0.10 s again,
4 runs of 4: taking the million numbers into the engine cost the Rust 45 to 55 ms more than the Zig, since it made one
value node per number at once. Like the Zig, it now holds the numbers alone and makes the nodes when something first needs
them. The first ten variances, which include taking the list in, take 44 and 45 ms against the Zig's 68 and 95 in the
same alternated runs (81 and 103 before).

Speed, ranked on 2026-12-17: of the 304 swept programs that ran 2 s or more, 38 were 1.3 times slower or more on the
Rust. Outside the model programs they came from SHA-256: PBKDF2 for passwords and the digest of every model file ran
on portable code in five groups. One shared crate with the processor's SHA instructions (SHA256-SHARED-01,
`guard/results/sha256-bench.txt`) brought them level; four of those programs rerun now take the same time on both.

Floating-point functions, settled on 2026-12-18. Rust's `sin`, `cos`, `ln`, `exp`, `pow` and the rest of its
floating-point functions call the platform's C library. The Zig compiles its own (compiler_rt and std.math). The two
differed in the last bits, and the platform's are wrong for large arguments: cos(1e22) gives 0.4859 where the true
value is 0.5232. `stz_zmath` is the Zig 0.15.2 functions in Rust, checked bit for bit against values printed by Zig
(asin, acos, log10 and cbrt among them, and the f32 family). Every Rust library calls it now, and outside tests no call
into the platform's floating-point functions remains. `graphics/geo_ellipsoid`, which differed in the last digits,
now prints the same on both engines, and so do all 17 geo programs. A sweep of 222 number, gpu, graphics, string,
natural, math, linguistic, neural, image and ocr programs found no new difference
(`guard/results/zmath-sweep-evidence.txt`).

## The solver groups and the device programs (swept after the first sweep)

`guard/results/switch-sweep-solvers-devices-evidence.txt`.

- **stz_asp, stz_highs, stz_logic, stz_z3**: the library's 8 logic programs exit 0 on both engines; 6 outputs are the
  same. `logic_highs` differs in the last digits of HiGHS's objective, inside the program's own tolerance.
  `logic_tier1` gives the same answers. It measured the Rust slower, and the bench confirmed it (13 ms against 7 ms
  on a chain of 300): every map was keyed by a boxed copy of the tuple. Keyed by a hash as in the Zig, the Rust now
  takes 3.3 ms against the Zig's 6.7 ms (`guard/results/logic-bench.txt`; guard 406 of 406).
- **51 device programs** (38 sound, 11 gui, 1 graphics, 1 neural): 45 outputs the same; the 6 that differ are the
  same text with numbers masked, each number a live measurement. No assertion fails. Five gui and window programs
  stop on both engines at a statement Haro refuses in the test file, so they judge nothing yet. Printed output only:
  nobody listened or watched this run.

## Ready on this evidence (85)

accesskit and wgpu_native are vendored libraries, not groups. Every other group library in the engine folder:

stk_datetime stk_file stk_locale stz_a11y stz_adverb stz_arith stz_asp stz_audiodev stz_bits stz_bytes stz_cache stz_ccode
stz_codec stz_compress stz_constraint stz_crypto stz_csv stz_datetime stz_db stz_deepops stz_display stz_embed
stz_file stz_fswatch stz_geo stz_gpu stz_graph stz_gridnav stz_gui stz_hashmap stz_highs stz_histogram stz_html stz_image
stz_intseq stz_json stz_logic stz_matrix stz_meta stz_namedvars stz_natlang stz_numtheory stz_pattern stz_perf stz_polyglot stz_pool
stz_process stz_profiler stz_random stz_reactive stz_reaxis stz_regex stz_relations stz_seclog stz_sectmerge
stz_sequence stz_similarity stz_smallfn stz_solver stz_sound stz_splitter stz_statemachine stz_stats stz_stream
stz_stringart stz_system stz_table stz_tcp stz_testoor stz_testsrv stz_text stz_time stz_tracectx stz_unicode
stz_unidata stz_url stz_uuid stz_validator stz_value stz_voice stz_watch stz_window stz_ws stz_yielder stz_z3

## Programs that differ and are not the engine

- `atelier/atelier_narrated`: 5 failures on a quiet run and 14 under load, on either engine. It waits for the library
  to be admitted in the background and reads "compiling" when the machine is busy.
- `image_dense`, `image_describe`, `image_find`, `image_promptable` and others end with exit 1 on both engines
  (for example "Bad parameter type" in `stzVisionDeclare`). The library's, not the engine's.
