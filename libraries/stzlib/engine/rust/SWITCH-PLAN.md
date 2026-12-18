# The switch plan: from a ported engine to a Rust engine

Written 2026-12-18 by the stzlib-rust desk, for Central. "Switch" means the shared engine loads a group's Rust
library in place of its Zig one. `SWITCH-READY.md` holds the evidence group by group; this file says how the switch
is done, in what order, and who makes each move.

## Who owns it

The launch charter (Central's memo of 2026-12-02) gives the whole move to this desk: "A group switches only when it is
green. Its Rust library replaces the Zig one in the shared engine, and its Zig source is deleted only after haro.exe
has run the replacement through every guard that loads it." The Principal confirmed it on 2026-12-18: "I thought
it's your role to complete the port end to end". So the switch, the checks after it and the deletion of the Zig are
this desk's. One step belongs to the Haro desk: the shared engine (`C:\haro-engine`, built by Haro's
`engine\build_engine.py`) is that desk's folder and that desk's script, and this desk asks for the change through
Central and never edits it.

## Where things stand

- 97 of 97 groups have a Rust library, green on the guard frozen before either library ran, with the Zig's names.
- 85 groups are ready on the evidence; 11 have one thing to settle each (`SWITCH-READY.md`).
- The shared engine is stzlib aa2898dda (seven groups at 53cc9c61a). Since aa2898dda, 23 commits have changed the Zig:
  testoor (the `gate` command and its parts, 2,200 lines), z3, neural (the per-caller cache, already in the Rust),
  query, and the fuzz harness.
- The replay tool (`tools/replay.haro`) has run for 10 groups. It cannot replay calls that pass lists, objects or
  handles, which is most groups; for those the switch sweep (784 library programs on both engines) is the evidence.

## The steps

**S1. Bring the Rust level with today's Zig (this desk, about a day).** For each group, read the Zig changed since the
commit its guard was frozen against; port each change and add guard scenes for it, frozen first. Known now: testoor
(the gate), z3, query. The seam gate must still show identical names.

**S2. Teach the shared engine's build to take Rust groups (Haro desk, on this desk's specification).**
`build_engine.py` gains one option, `--rust=<group,group,...>`. For each named group it builds the crate from
`engine/rust` (the pinned toolchain, `--offline`, two jobs, under `jobcap.py`; the C and C++ groups for the
`x86_64-pc-windows-gnullvm` target with zig cc as linker) and puts the DLL in `zig-out\bin` under the group's own name,
where Haro already looks. `BUILT.txt` says, for each group, which language built it. Nothing in Haro's VM changes:
the seam is the same. This desk writes the specification with the exact commands, which are the ones this desk's
switch folder has used since 2026-12-16, and checks the first build.

**S3. Switch in five waves (this desk, with the Haro desk running each build).** After each wave: every guard that
loads a switched group runs on haro.exe against the shared engine, and the library's programs are swept against the
last Zig run. A wave that shows a difference not already explained goes back to Zig by rebuilding without its groups.
Nothing is deleted, so going back costs one build.

| Wave | Groups | Why this order |
|---|---|---|
| 1 | The 22 groups nothing calls, and the pure ones (numtheory, bits, arith, uuid, url, unicode, and the like) | Smallest risk; proves the build path |
| 2 | Groups that pass handles (hashmap, value, json, csv, regex, table, datetime, db, file, the solvers) | Most of the library's calls |
| 3 | stz_list, stz_string and stk_string, stz_number, stz_stats, stz_matrix | Every program loads them; settle their open items first |
| 4 | Groups over large vendored trees: gpu, image, neural, testoor, wasm, http, reactor, ws, crypto | Longest runs, model programs; stz_neural waits on its CPU level |
| 5 | The devices: sound, audiodev, voice, window, gui, a11y | A person listens and looks (CENTRAL-PERCEPTGATE-01) |

**S4. Settle the 11 before their wave.** Each row of `SWITCH-READY.md` has its owner: the library desk changes the
tests that read the Zig's answers or words (STZLIB-REFUSEDARGS-01, RUST-SWITCHWORDS-01, stz_reactor's version text,
excursions/triples); the substrate compass rules stz_neural's CPU level (SUBSTRATE-CPU-SPEED-01); HTTP-GZIP-01 is
open with the Haro desk; stz_softanzuter is renamed to agent slots by this desk at its switch (SOFTANZUTER-NAME-01).
A group whose row is not settled does not switch; its wave goes without it.

**S5. Run on Rust alone (one week after the last wave).** Every desk's work runs on the Rust engine. The Zig stays
built in a folder of its own for comparison. A desk that finds a difference reports it to this desk through Central.

**S6. Delete the Zig (this desk, group by group).** A group's Zig is deleted once haro.exe has run its Rust library
through every guard that loads it, and the week of S5 has passed with no difference open against it. What goes: the
group's `.zig` sources, its entry in `build.zig`, and its bridge. The 25 vendored C and C++ trees stay: the Rust links
them. Last, `build.zig` itself and the Zig path in `build_engine.py` (the Haro desk's).

## What waits on the Principal

- **COMPASS-RUSTMOVE-01 (a), no new Zig in the engine.** Until it is ruled, other desks may add Zig, and each addition
  has to be ported before S6 can delete its group: 2,200 lines came into testoor alone since aa2898dda. Deletion
  needs (a) ruled. Class: judgement.

## How it is reported

Each wave and each deletion is one commit, one memo to Central, and one line in `SWITCH-READY.md`. The guards and the
sweep give the evidence; the device wave also names who listened and looked, and what they said.
