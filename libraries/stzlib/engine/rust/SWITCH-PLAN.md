# The switch plan: from a ported engine to a Rust engine

Written 2026-12-18 by the stzlib-rust desk, for Central. "Switch" means the shared engine loads a group's Rust
library in place of its Zig one. `SWITCH-READY.md` holds the evidence group by group; this file says how the switch
is done, in what order, and who makes each move.

## Who owns it

The launch charter (Central's memo of 2026-12-02) gives the whole move to this desk: "A group switches only when it is
green. Its Rust library replaces the Zig one in the shared engine, and its Zig source is deleted only after haro.exe
has run the replacement through every guard that loads it." The Principal confirmed it on 2026-12-18: "I thought
it's your role to complete the port end to end". So the switch, the checks after it and the deletion of the Zig are
this desk's. One step belongs to the Haro desk: the shared engine (the folder built by Haro's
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

**S1. Bring the Rust level with today's Zig: DONE 2026-12-18.** Each Zig commit since the shared engine's ref, read
against what the Rust registers (`guard/results/s1-zig-changes-evidence.txt`):

- stz_logic, stzlib 72e83d71b: tier 2's parser answered LOGIC-SYNTAX over a term past the arity limit; it keeps the
  code LOGIC-ARITY-LIMIT now. The Rust had the same defect and has the fix. `guard/logic_arity_guard.haro` (revision 2;
  revision 1 named a local Haro refuses) was frozen before either library ran it: 9 of 9 on the Rust and on a Zig built
  from main; the Zig at 9f08c4dec fails its 4 code assertions. In the frozen logic guard, one assertion pinned the old
  answer; the Rust and today's Zig both differ on it alone, and agree on all 406.
- stz_gpu, stzlib f9da2a22f: the Oklab colour distance (three plain functions, no name registered). Ported with the
  Zig's three tests; 64 distances printed by both are the same bits.
- stz_reactor, stzlib 7f762619e: the fuzz harness of the STZM frame parser. Ported as a test over the Zig's 22 hostile
  frames and a million mutated ones (20,000 in each test run, the million on request): no panic.
  `security/prelogin_headers_narrated.haro`, added by the same commit, is 23 of 23 on both engines.
- stz_testoor: 13 commits since 9f08c4dec touch none of the functions its 14 registered names reach; they are the
  `testoor` command's (gate, golden, probe, excursions, mutate) and two new functions `testoor property` calls.
- stz_neural (5811a4434, 542e81acc): in the Rust since 2026-12-15 (RUST-NEURAL-CALLERKEY-01). stz_z3 (457c31115):
  before 9f08c4dec, ported with it.

**S1 again, 2026-12-20: level with stzlib main.** Five Zig changes made after that level, by other desks, are ported
(`guard/results/s1-again-2026-12-20.txt`): stz_gpu's nearest colour and colour distance (d4868a85a, 260 names);
stz_geo's batch project, invert and locate (78c115901, 108 names); stz_graph's force layout on the GPU (52f8f9a00, 69
names, over the graph library's own copy of stz_gpucore); xml_count's indexed parent in stz_crypto (9b860286e); and
testoor's diff names under the graph's fold (cf63db163). Each seam gate passes, each touched group's frozen guards are
green, and a probe of each change gives the same output on both libraries. A wave's staging build takes its groups from
a commit at or after this one.

**S2. Teach the shared engine's build to take Rust groups (Haro desk, on this desk's specification).**
`build_engine.py` gains one option, `--rust=<group,group,...>`. For each named group it builds the crate from
`engine/rust` (the pinned toolchain, `--offline`, two jobs, under `jobcap.py`; the C and C++ groups for the
`x86_64-pc-windows-gnullvm` target with zig cc as linker) and puts the DLL in `zig-out\bin` under the group's own name,
where Haro already looks. `BUILT.txt` says, for each group, which language built it. Nothing in Haro's VM changes:
the seam is the same. This desk writes the specification with the exact commands, which are the ones this desk's
switch folder has used since 2026-12-16, and checks the first build. Specification: `S2-BUILD-SPEC.md` (2026-12-19), with
`GROUPS.tsv`, the list of the 96 groups and their targets.

**S3. Switch in five waves (this desk, with the Haro desk running each build).** After each wave: every guard that
loads a switched group runs on haro.exe against the shared engine, and the library's programs are swept against the
last Zig run. A wave that shows a difference not already explained goes back to Zig by rebuilding without its groups.
Nothing is deleted, so going back costs one build.

A group that reads another group's objects switches in the same wave as that group: the Rust seam refuses a
handle to an object another library made.

| Wave | Groups | Why this order |
|---|---|---|
| 1 | The 22 groups nothing calls, and the pure ones (numtheory, bits, arith, uuid, url, unicode, and the like) | Smallest risk; proves the build path |
| 2 | Groups that pass handles (hashmap, value, json, csv, regex, table, datetime, db, file, the solvers) | Most of the library's calls |
| 3 | stz_list, stz_string and stk_string, stz_number, stz_stats, stz_matrix, stz_yielder | Every program loads them; settle their open items first. stz_yielder reads stz_list's objects, and the Rust seam refuses an object another library made, so it switches with stz_list (`WAVE-2.md`). In two parts: 3a stz_stats and stz_matrix, ready; 3b the other five, when their rows in `SWITCH-READY.md` are settled (`WAVE-3.md`) |
| 4 | Groups over large vendored trees: gpu, image, neural, testoor, wasm, http, reactor, ws, crypto | Longest runs, model programs. In three parts (`WAVE-4.md`): 4a gpu, image, testoor, ws, crypto, ready; 4b neural, http, reactor, each when its row in `SWITCH-READY.md` is settled; 4c softanzuter, with its rename to agent slots. wasm has no library in the shared engine |
| 5 | The devices: sound, audiodev, voice, window, gui, a11y | A person listens and looks (CENTRAL-PERCEPTGATE-01). Prepared in `WAVE-5.md`: five of the six perceived on 2026-12-04 and their outputs the same bytes today; stz_sound's listening file is the same bytes from Zig and Rust |

**S4. Settle the 11 before their wave.** Each row of `SWITCH-READY.md` has its owner: the library desk changes the
tests that read the Zig's answers or words (STZLIB-REFUSEDARGS-01, RUST-SWITCHWORDS-01, stz_reactor's version text,
excursions/triples); the substrate compass rules stz_neural's CPU level (SUBSTRATE-CPU-SPEED-01); HTTP-GZIP-01 is
open with the Haro desk; stz_softanzuter is renamed to agent slots by this desk at its switch (SOFTANZUTER-NAME-01): done 2026-12-20, the Rust
group is stz_agentslots (`WAVE-4.md`, part 4c).
A group whose row is not settled does not switch; its wave goes without it.

**S5. Run on Rust alone (one week after the last wave).** Every desk's work runs on the Rust engine. The Zig stays
built in a folder of its own for comparison. A desk that finds a difference reports it to this desk through Central.

**S5 started on 2026-12-30 at 19:11**, when the last six libraries of wave 5 reached the shared engine: 93 of its 94
libraries are built from Rust, and the 94th is the old stz_softanzuter, kept for one release. The week ends on 2027-01-06
at 19:11 if no difference is open against the Rust then.

**S6. Delete the Zig (this desk, group by group).** A group's Zig is deleted once haro.exe has run its Rust library
through every guard that loads it, and the week of S5 has passed with no difference open against it. What goes: the
group's `.zig` sources, its entry in `build.zig`, and its bridge. The 25 vendored C and C++ trees stay: the Rust links
them. Last, `build.zig` itself and the Zig path in `build_engine.py` (the Haro desk's).

The list, what still uses the Zig, and an order: `S6-LIST.md` (2027-01-01). It corrects two lines above: three vendored
trees are linked by the Zig alone, and one deletion is proposed in place of one for each group.

## What waits on the Principal

- **RULED: COMPASS-RUSTMOVE-01 (a), no new Zig in the engine**, by the Principal in the compass chat on 2026-12-28, as the
  compass relayed it: "yes to no new Zig, share wave 4". What S6 still waits for: the last 12 groups running in Rust in the
  shared engine, then the week of S5 with no difference open. Nothing is deleted before. A group still on Zig there can be
  rebuilt from the Zig already on main, as stz_voice is; a change to an engine group is written in Rust from this day.
  What was said of it before the ruling:
- COMPASS-RUSTMOVE-01 (a). Until it is ruled, other desks may add Zig, and each addition
  has to be ported before S6 can delete its group: 2,200 lines came into testoor alone since aa2898dda. Deletion
  needs (a) ruled. Class: judgement.

## How it is reported

Each wave and each deletion is one commit, one memo to Central, and one line in `SWITCH-READY.md`. The guards and the
sweep give the evidence; the device wave also names who listened and looked, and what they said.
