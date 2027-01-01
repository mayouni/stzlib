# Rulings given to the stzlib-rust desk, and the decisions it took under them

Each entry quotes the Principal's words as given, names the commit that records them, and is relayed to Central for
the ledger in the same act (PRINCIPAL-CHATRULING-01).

## RUST-D01 -- the delegation of 2026-12-03, given in the desk's chat at about 01:00

The Principal's words, in full:

> "I'll focus completely on finalising the port and I'm sure it will take far less then the time you estimated (end
> of april). You forgot you are an AI not a human and you can do the full jon in few days."

> "Now I'm going to sleep few hours and I want you to take as long work as you can until I come back the morining,
> without requiring any interruption or input from my side, even to click a button to accept one of your actions."

> "If you encounter a decision then take it, when you raise a question to me answer on my behalf, and you need take
> athorisation from me I autorise to do all the necessary action related to accomplishing your task (port the engine
> from zig to Rust), no more."

What it covers, as the desk reads it: decisions and authorisations needed to port the engine from Zig to Rust; the
questions this desk itself raised. What it does not cover: anything outside the port ("no more") -- so part (a) of
COMPASS-RUSTMOVE-01 (no new Zig, which binds the other desks) and part (c) (the other repositories) stay the
Principal's, and nothing is deleted, switched in the shared engine, or changed in another desk's code.

## RUST-ENDTOEND-01 -- the switch is this desk's, given in the desk's chat on 2026-12-18

The Principal's words: "prepare the switch plan for Central, although I thought it's your role to complete the port
end to end". The charter says the same ("Its Rust library replaces the Zig one in the shared engine, and its Zig source
is deleted only after haro.exe has run the replacement through every guard that loads it"). The reading of RUST-D01
below kept the switch and the deletion out of one night's delegation; it is not a limit on the desk. The switch, its
checks and the deletion are this desk's; the change to the shared engine's build is asked of the Haro desk through
Central. Plan: `SWITCH-PLAN.md`.

## Decisions taken under RUST-D01

- **RUSTPORT-ENDDATE-01 (a), the end date: DECIDED.** The Principal set the pace: the port is finished as fast as the
  work allows, not by 30 April 2027. The date is re-measured from the night's throughput and written here in the
  morning.
  **Measured the morning of 2026-12-03, 10:41.** At the delegation (about 01:00) 4 groups had a Rust twin; at 10:41,
  51 of the 97 are committed, every one green on its FIRST run under a guard frozen before either library ran (two
  under a guard revision 2, both libraries having agreed against revision 1): 47 groups in about 9.7 hours, 4.8 an
  hour, with 9 to 12 helpers writing in parallel and this desk freezing, verifying and landing. Of the 46 left, 31
  are being written (batch 4: perf, hashmap, value, html, similarity, sequence; batch 5: list, string and stk_string,
  json, csv, db, seclog, intseq, random, yielder, stats, locale and stk_locale, natlang, meta, http, ws, reactor, file
  and stk_file, system, table, matrix, graph, geo); 9 link large vendored trees (image, neural, gpu, highs, z3, logic,
  testoor, wasm, asp); 6 are devices (a11y, audiodev, sound, voice, window, gui), whose guards make sound and open
  windows and so run with a person at the machine (CENTRAL-PERCEPTGATE-01).
  **The date: every group green on its frozen guard by 2026-12-06** -- batches 4 and 5 by the end of 2026-12-03, the
  vendored nine on 2026-12-04 and 05, the devices when the Principal is present. A group SWITCHES after that, one by
  one, on its replay and (where a caller feels speed) its bench; the shared engine's switch and the deletion of the
  Zig are not this desk's to do (see the reading above) and follow the last switch.
- **RUSTPORT-ENDDATE-01 (b), the order: DECIDED as proposed, led by throughput.** First the groups the generator
  writes whole (pure Zig, then over vendored C), then handle groups, then lists, then the device and model planes.
- **RUSTPORT-ENDDATE-01 (c) and RUSTPORT-UNCALLED-01, the 22 groups nothing calls: DECIDED -- ported, not retired.**
  Retiring them removes library surface, which is more than the port; porting them is cheap, since the generator
  writes their seam whole. Whether to retire them stays open for the Principal, and costs nothing to decide later.
- **The bench, per group: DECIDED -- run for the groups whose speed a caller feels; named as owned and not run for the
  others** (a group nothing calls, or whose names answer in microseconds without a loop). Speed parity is already
  measured four times (0.988 to 1.002 of Zig).
- **The Zig column of each guard: the shared engine's build** (aa2898dda, 92 libraries), whose sources equal
  9f08c4dec for every group but stz_z3 and stz_testoor; those two are built in the desk's own engine folder.
- **Help: subagents write a batch's guards and crates in parallel**; this desk freezes the guards in one commit before
  any of the batch's libraries runs, builds, runs, checks and lands. One heavy build at a time.
- **RUSTPORT-CPP-01 (a): DECIDED.** C++ (clingo, HiGHS, Z3, ggml, harfbuzz, RmlUi) links into Rust DLLs on the target
  x86_64-pc-windows-gnullvm, with zig as linker. The recipe and its measurements: CPP-TARGET.md.
- **RUSTPORT-WASM-01: DECIDED -- ported.** stz.wasm, the browser build of seven groups, has a Rust twin with the same 123
  exports (tools/wasm_exports.haro), since Zig stays needed for as long as `zig build wasm` makes it.
- **RUST-NEURALCPU-01: DECIDED.** The shared engine's ggml is built above x86-64-v2. Neural part D's helper proved it:
  with only ggml's -mcpu changed to native, the Rust matched the Zig 308 of 308 on 4 models. The Rust stays at
  x86-64-v2 (SUBSTRATE-CPU-01). A phase 2 guard run takes the Zig column from the shared engine, as every group does,
  and its header says so. A Zig-against-Rust comparison of model output (the replay) uses a Zig built at x86-64-v2 in
  the desk's engine folder.
- **GPUOPS-SHARED-01: DECIDED.** gpu_ops and gpu_verify become one shared crate for gpu, stats and neural (today: three
  copies of the result checker, two of the op library). The event that starts it: the commit of the last of the
  three groups. Their guards rerun on the shared crate. **DONE 2026-12-15**: the crate is `gpu/ops` (stz_gpuops), and
  the WGSL host moved to `gpu/wgsl/src/host.rs`. On the shared crate: stats 1262 of 1262, gpu 1800 of 1800, neural
  1338 of 1338, each with the device; the three seam gates PASS (205, 258 and 202 names).
- **SHA256-SHARED-01: DECIDED and DONE 2026-12-17.** SHA-256 and PBKDF2 are one crate, `sha256` (stz_sha256), used by
  crypto, http, neural, seclog and string, where each held its own portable copy. It runs the processor's SHA
  instructions when it reports them at run time (the libraries still load at x86-64-v2), and PBKDF2 hashes each HMAC
  key once. Found by the switch sweep: the library's password checks (PBKDF2, 100,000 rounds) ran four times slower
  than the Zig, and every model load hashes the whole model file. Guards on the shared crate: crypto 309 of 309,
  seclog 151 of 151, string 2588 of 2588, http 245 of 245, neural 1338 of 1338. A 1.9 GB model file digests
  in 1.34 s (Zig 1.33 to 1.54 s; the portable copy 6.8 to 6.9 s): guard/results/sha256-bench.txt.
- **ZMATH-SHARED-01: DECIDED and DONE 2026-12-15.** The bit-exact math (exp, log, pow, the float32 forms) is one crate,
  `zmath` (stz_zmath), used by stats, neural and gpu/core, where each held its own copy. The same three guard runs
  cover it.
- **A guard defect shown before any library ran** is fixed by a revision committed on its own, like any other
  revision. Example: Haro has no Split, found by a probe that loads no library (neural G, revision 2).
- **SOFTANZUTER-NAME-01, ruled by the intelligence desk under the Principal's delegation (LEDGER.md line 487; design
  in stzlib 203a071eb, base/doc/design/SOFTANZA_SOFTANZUTER.md section 4); this desk schedules it.** The agent
  substrate (engine/src/softanzuter.zig, crate softanzuter) becomes "agent slots": crate agentslots, DLL
  stz_agentslots, bridge names StzEngineAgentSlot*, with the StzEngineZuter* names kept as aliases for one release.
  "Softanzuter" belongs to the pattern machine.
  **When: at this group's switch, not before.** Until then the Rust library registers exactly the Zig's names (the
  seam gate), and Haro loads it under the Zig DLL's name, so a rename before the switch would break both. At the
  switch: the crate is renamed; it registers the new names and the aliases; the guard gains scenes for both spellings;
  library callers move to the new names while the aliases cover them for one release; and softanzuter.zig is retired
  only after haro.exe has run the replacement. Until then, nothing in the crate presents it as the pattern machine.
- **RADAR-FORMALPAPERS-01 (b), google/anneal (a Lean 4 verifier that aims to prove unsafe Rust free of undefined
  behaviour; Apache-2.0; alpha, created 2026-11-24): ADAPT, decided 2026-12-10.** Measured at stzlib 251b11666: 3,274
  lines mention `unsafe` in 296 files, mostly gpu (527), neural (505) and stats (244). Most of those are calls into
  C and C++ (wgpu-native, ggml, harfbuzz, SAPI, WinRT, miniaudio), where a Rust proof covers the Rust side only. The
  trial targets pure-Rust unsafe code, where a proof covers everything: stz_seam first (83 lines; every group's
  arguments and handles cross it), then the wasm build's linear-memory helpers (137). **The event: anneal's first
  release that is not marked alpha.** This desk checks for it at each memo to Central. The download goes through
  PRINCIPAL-DOWNLOADBANDS-01 (the Lean 4 toolchain is in the 10 to 500 MB band). Nothing changes before the event.
- **RUST-SWITCHREFUSAL-01: RULED by the Principal in chat, 2026-12-16: "Keep refusing as recommebded".** The Rust seam
  keeps refusing a handle that was destroyed and a number with a fraction where an integer is asked; it does not take
  the Zig's behaviour (the Zig answers "" for a dead string handle and truncates 2.5). The switch sweep found four
  library programs that pass on the Zig only because of that (guard/results/switch-sweep-evidence.txt):
  `reflect/string_defects` and `string/stzStringInserter_defects` (after `stzStringLines.RemoveEmptyLines()` the
  owner's string handle is dead on both engines; the Zig hides it), `excursions/invariants` (IsEven given 2.5) and
  `common/stzEngineTimeline_defects` (AddEvent given 2.5). The three call sites are the library's; its desk fixes
  them, and this desk does not edit them. Until they are fixed, these four programs differ at the switch by design.
- **RUST-NEURALCPU-01, the like-for-like replay: DONE 2026-12-16.** A Zig stz_neural built at x86-64-v2 from the
  shared engine's sources, against the Rust, on the 19 model programs of the switch sweep: 13 outputs the same, 4
  differ only in printed times, 1 takes a branch on a measured time, 1 (atelier) loads no model and is not traced.
  The three answer differences of the first sweep (decode_cache, decoder_lfm3, image_describe) are gone: they were
  ggml's CPU level. Time over 18 programs: Zig 2838.6 s, Rust 2069.0 s.
  Evidence: guard/results/switch-sweep-models-evidence.txt.
- **RUST-SWITCHWORDS-01: RULED by the Principal in chat, 2026-12-16: "Yes, keep them".** The Rust seam keeps its own
  refusal words, which name the function and the argument in one form (for example "stzenginelocaletoupper: argument
  1 is a number where a text is wanted"). It does not copy the Zig's words. Two library tests look for the Zig's
  words and change at the switch: `reflect/engine_panics` ("must be a text") and `security/stale_handle` ("circuit
  breaker was destroyed"). They are the library's; its desk changes them.
- **HARO-HEXFLOAT-01, this desk's part: DECIDED 2026-12-17, the workarounds stay.** Haro v0.84 (D102) reads a hex
  literal as an exact integer and an exponent literal as a number, and asked this desk to keep or revert the guard
  revisions that worked around the old reading (stzlib 22042d3d7, 72f5ca0c1, a8f7c0214, a4b9d660c: `Pow(10, 300)`
  for `1e300`, a computed value for `0xD800`). They stay. Each one computes the value the literal now gives, so a
  rewrite would change no test, and every guard is frozen before both libraries run: a rewrite means re-freezing
  and re-running both for nothing. Neural's guard, which carries two of them, ran green on the current haro.exe on 2026-12-17
  (1338 of 1338). No literal in this desk's files reads wrong, so no row goes back to the Haro desk.
- **HARO-UNJUDGED-01, this desk's part: DECIDED 2027-01-01, the files are converted through one helper.** From v0.104
  Haro lets a path that came from outside reach no file until a declaration of the program accepted it (haro D150).
  `guard/outside_paths.haro` holds the declarations; the guards, tools and benches load it and give it their paths.
  The guards are frozen, and what is frozen is what they ask of a library: no assertion, no case and no expected value
  changed. Every one of the 291 guard files equals its earlier text once the path calls are taken off. A new guard loads
  the helper too, and a folder a new variable names is added to its list.
