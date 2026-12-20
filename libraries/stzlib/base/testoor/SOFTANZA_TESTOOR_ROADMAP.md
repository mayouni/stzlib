# Testoor roadmap -- graph-first, refinement-aware, Zig at the core

*Written 2026-11-03 after the first charge (TR0 to TR4) and the protocol were done, and after
the author's rulings and three questions: the core is written in Zig; what if the program under
test hands Testoor its own code graph; how does refinement-oriented programming gain from
Testoor; how does the intelligence layer help agents and people. Phase P1 was run the same day
and its numbers are in section 7. The earlier ladder is in `SOFTANZA_TESTOOR_PLAN.md`; its TR5 to
TR8 are re-based here as phase P5. The contracts are in `TESTOOR_PROTOCOL.md`.*

## 1. The rulings, old and new

The fourteen rulings of the launch prompt stand. Five are added.

| # | ruling | source |
|---|---|---|
| 15 | **The core is written in Zig, not Ring.** Ring is the first face and Haro the next. The Ring files are the reference implementation, and the Ring guards become the conformance suite the Zig core must pass unchanged. | the author, 2026-11-03 |
| 16 | **The graph is the denominator and the runs are the numerator.** A selection is only as small as the graph is complete: a program the graph cannot read in full selects every tour. The graph raises or widens, it never guesses. | measured in P1a |
| 17 | **Intelligence proposes and a run decides.** A binding, a drafted tour or an explanation is data with provenance. A verdict comes only from a run, and a person or a committing actor commits. | the doctrine: structure kills malformedness, never falsehood |
| 18 | **Spend evidence where it is cheapest to be right.** Cheaper stages come first (a bound is checked before any tour is walked), and the impact set chooses which tours to walk at all. | measured in P1b |
| 19 | **A tour takes its subject from the runner.** The file under test is an argument, so one tour can be walked against the program, a refined copy, or a mutant. | protocol 1.1 |

## 2. The picture

Four contracts cross the boundary between a language and the core, and none of them names a language:
the **tour record** (what a face reads), the **child's output** (plain lines a tour prints), the
**logbook** (JSON and prose from one run) and, from protocol 2, the **graph record** (nodes, edges, which
plan item a node implements, which tours walked it).

| owned by | what |
|---|---|
| the **Zig core** (engine) | the judge and the five states, the logbook writer, exit codes, seeds, the stepped clock and the scheduler hook, the route join, the graph store, node counters |
| a **face** (per language) | reading source into a tour record, launching a tour, what its errors look like |
| the **library** (Ring today, Haro later) | the code graph readers, the court, refinement, diagrams, the intelligence layer |

## 2b. Consumers outside Testoor

**The Atelier (commit 74757d462, plane A1)** already runs whole test files as tours on a resident Ring++
host and judges them with Testoor's own judge: it calls `Tour(path)` for the record and
`_TravJudge(record, lines, ending, exit, wall)` for the verdict, the same five arguments the runner uses, and
reports 15,186 of 20,278 `Then` lines judged. Two consequences for this roadmap.

- **The judge's interface is now a public contract**, not an internal detail. Phase P3 replaces its body with Zig
  but keeps `Tour()` and the five-argument judge call answering what they answer today, so the Atelier needs no change.
  The earlier signature change of `_TravEndingOf` (a fifth argument, protocol commit) is safe because nothing
  outside Testoor calls it; that is why the judge is the part to freeze.
- **A resident host is the fastest runner we have.** It removes the 4 to 5 s child start without a new engine
  build. Phase P2a (the Ring++ engine copy) therefore matters for running Testoor's *own* guards under `rnxc`, and
  matters less for speed; the runner should learn to use a resident host as one more way to walk a tour.

## 3. The phases

Each rung is a guard that fails before and passes after, a commit pushed to both remotes, and one
CONCLUSIONS line. A rung does not open until the one it depends on has recorded its exit.

### P1 -- Prove the two premises. DONE 2026-11-03.
- **P1a, impact recall.** `stzImpact.ring`; guard `testoor_impact_narrated.haro`. Graph-first selection
  is safe on a planted subject, and its one blind spot is detected and handled.
- **P1b, refinement verified.** `stzSubject.ring`, `Subject()` on the traveller, protocol 1.1; guard
  `testoor_refine_narrated.haro`. The tours plug into the refinement gate's existing derivation seam.

### P2 -- Make the gates honest and the core specifiable.
- **P2a, the Ring++ engine copy. DONE 2026-11-04** (section 7b): all eight guards run under `rnxc`, and a
  tour that loads the library costs 0.07 s warm instead of 4 to 5 s.
- **P2b, golden logbooks. DONE 2026-11-04** (`golden/`, 14 judge cases and 5 logbooks, 43 expected files; guard
  `testoor_golden_narrated.haro`, 75 assertions on Ring 1.27 and on Ring++). The Zig core must reproduce them.
- **P2c, protocol 2. DRAFTED 2026-11-04** (`TESTOOR_PROTOCOL_2.md`, draft d1, four questions for the author). Adds the
  graph record, the `[testoor node ID]` line, the nodes record, the evidence floor and `refinements`; a version 2 key
  appears only when it has content, so the goldens stay the acceptance test.
- **P2d, the Zig core design note. DRAFTED 2026-11-04** (`TESTOOR_ZIG_CORE.md`, draft d1, four decisions for the author).
  One domain `stz_testoor`; JSON in, JSON out; the bytes that must agree; the Ring files kept as the reference behind a switch.
- *Exit:* all guards green under rnxc; goldens committed; protocol 2 and the design note read and
  accepted by the author.

### P3 -- The Zig core, in this order.
*Opened 2026-11-05 on the author's word, with the recommended answers to protocol 2 section 11 and the Zig note section 10.*
1. **Logbook writer, judge, five states, exit codes**, passing the goldens. **DONE 2026-11-05** (`TESTOOR_ZIG_CORE.md` section 9;
   `zig build test-testoor`, 26 tests; all ten guards on rnxc through the core). Still open inside this step: the runner's own
   logbook calls, and the difference corpus.
2. **Seeds, stepped clock, weather, the scheduler hook** (the clock moves out of Ring). **DONE 2026-11-05** (`TESTOOR_ZIG_CORE.md` section 9; `testoor_clock.zig`, `StzEngineTestoorWorld`, `stzClock.ring`;
   `zig build test-testoor` 38 tests; `testoor_clock_narrated.ring` 56 on rnxc through the core AND with `TESTOOR_CORE=ring`;
   the core guard 39). The runner's own logbook calls and the difference corpus are still open.
3. **Route join and graph store.** **DONE 2026-11-06** (`TESTOOR_ZIG_CORE.md` section 9; `testoor_graph.zig`, `testoor_routes.zig`,
   goldens `15`, `16`, `L6`, `impact/01..03` under `golden/protocol2/`; `zig build test-testoor` 53 tests; routes 44 and impact 51
   unchanged through the core and with `TESTOOR_CORE=ring`; the core guard 56). Evidence floor `L7`/`L8` not built.
4. **Node counters**, the numerator of graph coverage, cheap where the Ring trace hook costs 11.5 us an event. **DONE 2026-11-06**
   (`TESTOOR_ZIG_CORE.md` section 9; `testoor_counters.zig`, `stzNodes.ring`, `testoor_counters_narrated.ring` 29; measured first:
   a hit by slot is 0.19 us through Ring++ against the hook's 11.5 us, and the hook does not exist on Ring++). The measurement also
   found a 10.8 us allocation on every bridge call that returns text, now 0.23 us.
5. **The `stz guard` child**, so the stz desk calls the Zig runner. **DONE 2026-11-06** (`TESTOOR_ZIG_CORE.md` section 9; `testoor_walk.zig`,
   `testoor_runner.zig`, the `testoor` program, `stzManifest.ring`, `testoor_native_narrated.ring` 23; `zig build test-testoor` 72). The stz
   guard it was to run through does not exist yet, so the acceptance was a parity of the native runner and the Ring runner on five
   planted tours. TESTOOR-POLL-07 was measured first: the Ring runner's wait costs about 0 CPU per second waited; the Atelier's
   CPU went elsewhere. A grandchild keeping the pipe open once kept the runner alive 29 s; a job object kills the tree now.
- *Exit:* the Ring guards pass against the Zig core unchanged; a Zig test per module.

### P4 -- Graph-first coverage on the real library.
- **Impact recall on real classes**, with real mutants and the tree-sitter call graph, because P1a measured a
  planted subject and not the library with its dynamic dispatch, inheritance and Q-chains. **MEASURED 2026-11-27** as
  `testoor recall LOGBOOK.json --graph GRAPH.json` (`TESTOOR_PROTOCOL_3.md` 6.10, `testoor_recall.zig`, golden
  `haro/recall/R1`) over one probed walk of 47 tours on the 733 files of the library: every tour three mutants moved had run
  the mutated function, 38 of 38, and `impact` selected all of them, its graph declaring itself not complete. The tours'
  names alone reach 6,170 of the 9,664 (tour, function) pairs the tours ran, and select 7 of the 38. What they lack: a node
  for each file's own statements (61 percent of the pairs beyond the names) and a call for each `new` and operator (15).
  The first is in the record since the same day: a change that reaches a file's own statements selects every tour, since a
  tour loads the unit, and the names with the files' own statements reach 8,285 of the pairs and select 18 of the 38.
- **Selection from a change**: `--impacted-by` fed from `git diff`, method by method, so an agent asks
  "what did my patch reach". **DONE 2026-11-27** as `testoor impact GRAPH.json --diff FILE` (`TESTOOR_PROTOCOL_3.md` 6.7,
  `testoor_diff.zig`, goldens `haro/impact/I3` to `I5`): each changed line names the node it stands in, a line holding no
  code changes nothing, a line no node holds leaves the record not complete. Measured on 82 commits of stzlib over a
  Foundry guard's unit: 80 nodes and 4 removed definitions named, 3 files left unplaced, each a change of its own statements.
- **Node-level route coverage**, reported as two counts, with the unwalked closed routes owed by their owners.
  **DONE 2026-11-28** in the evidence report's section 2 (`TESTOOR_PROTOCOL_3.md` 6.9, goldens `haro/report/E1`, `E2`):
  each function no tour ran is owed a tour, or capped by the open function it calls, counted by its file. On the library,
  of 47,070 functions no tour ran 24,814 are owed and 22,256 capped; two open methods of `stkPointer` cap 14,399.
- *Exit:* recall stays 100 percent on the real library or the graph is declared incomplete for the cases
  where it is not.
  **MET 2026-11-28, P4 CLOSED**: `impact` selected every tour the three mutants moved, 38 of 38, because the library's
  graph declares itself not complete, and the record names why (12 functions the compiler could not finish, 185 calling
  a method by a name no method carries, 159 dispatching by a name built at run time).

### P5 -- Excursions, mutation, perception, inherited tours (the old TR5 to TR8, on the graph).
- **TR5 excursions.** The graph finds the `Verb`/`Verbed`/`VerbQ` triples; each gives a metamorphic relation.
  The options of an `<R:ALGO>` knob are alternative implementations of one specification, so a differential
  tour across them is a ready-made excursion.
  **DONE 2026-11-29** as `testoor excursions` (`TESTOOR_PROTOCOL_3.md` 6.12, `testoor_excursion.zig`, golden
  `haro/excursions/X1_planted_triples`): three relations a triple's three ways must keep, written as a tour. On the library:
  139 triples in 40 classes, 77 walked, 1,515 claims in 2.4 s; 65 hold everywhere, 2 refuse by design, 10 are findings
  (`base/test/excursions/FINDINGS.md`). The knob differential has no subject in the library's code: it is P6's.
- **TR6 perception.** Generalise `StzSoundSingingVerdict()` into a registry with `Perceived(:by, :said)`;
  the court raises a finding for a verdict still unperceived past a date.
  **DONE 2026-11-29** (`TESTOOR_PROTOCOL_3.md` 6.13, `testoor_perception.zig`, goldens `haro/judge/H5`, `H6`, `haro/reader/R3`):
  `ThenPerceived` in a tour, the registry `base/perceptions.json` judging it with `--perceptions`, `testoor perceive` to
  record a person's words and `testoor perceptions` for the court. The sound plane's three verdicts read 2 kept and 1
  unperceived.
- **TR7 mutation.** Targets come from the graph (weakly walked nodes with many callers); a surviving mutant
  is a court finding.
  **DONE 2026-11-29** as `testoor mutants` and `testoor mutate` (`TESTOOR_PROTOCOL_3.md` 6.11, `testoor_mutant.zig`,
  golden `haro/mutate/M1_five_returns`): a chosen return answers another value of its kind when its number is on, every
  mutant of a plan stands in one copy, and one compile serves them all. On the library: 49 mutants in the 40 most-called
  of 1,638 weakly walked functions, 30 of 30 tours steady, 39 killed, 2 survived, 1 inert, 7 unreached, in a 41 to 50 s
  compile and 78 to 82 s of walks. The survivors, `StzRight` (151 callers, one tour) and `stzStringText.Chars` (34, one
  tour), are the record's two findings. **Both killed the same day**: a tour of the slices and of `Chars`
  (`base/test/string/stzPrimitives_slices_narrated.haro`), and `--target` to aim the mutation, which killed 5 of 6; writing
  it found the four slices refusing a number they were written to widen, repaired.
- **TR8 inherited tours.** `stz guard --inherited` walks the library's conformance tours against a
  platform's own bindings.
  **DONE 2026-11-29** as `testoor inherit` and `testoor inherited` (`TESTOOR_PROTOCOL_3.md` 6.14, `testoor_inherit.zig`, golden
  `haro/inherit/N1_a_platform_pinned_back`): the string tours inherited by the library at 2de2bf0e4 hold 90 of their 231
  claims; the 141 broken are each a fix made since.

### P6 -- Refinement embraced.
- **Package the verification** as `StzRefineVerified(refinable, tour, subjectPath)`, the P1b predicate made a
  reusable factory.
- **Evidence floor by trust posture and risk tier**: an `:llm` edit to a critical knob needs kept tours; a
  trusted human may pass with unjudged ones. The policy knobs are themselves refinement points.
- **Knob-space excursions**: the bounds give boundary and beyond-bound cases, and the gate must refuse the latter.
- **The timeline carries the evidence**: each step of the refinement timeline holds a logbook id and seed.
- **Cascade-selected tours**: the cascade chooses what the gate walks (needs P4).
- **DONE 2026-11-29, all five** as `stzVerifiedRefinement` (`base/refine/stzVerifiedRefinement.haro`,
  `TESTOOR_PROTOCOL_3.md` 6.15, guard `testoor_refine_p6_narrated.haro`, 35 assertions): `StzRefineVerified` packages the
  P1b predicate as a sixth stage, evidence; the floor by posture and tier, its two knobs themselves refinement points
  behind a trust floor of `:trusted`; each step's tours, claims, seed and logbook on the timeline; `Excursion(point)` over
  the bounds and beyond, and over an ALGO knob's options side by side (the TR5 differential); the tours a change walks
  chosen by the points they are declared for and the cascade.

### P7 -- The intelligence layer. Proposes only.
- **Explain a red stop**: callers, the recent change, the doc-comment promise and the seed to replay.
- **Incident memory**: logbooks kept as incident records; flaky history; fragile routes; runs ordered by risk.
- **Sentences to nodes**: a designer writes a promise in words, the semantic resolver proposes graph nodes, a
  human confirms, the court records the binding.
- **A tour-drafting agent**: a declared agent drafts a six-line protocol tour for an unwalked route, judged
  at load, rehearsed in the workbench, committed by a person.
- **Constraint-derived claims**: an invariant declared on a kind of node produces claims across all of them.
- **The coverage map**: the graph drawn with routes coloured by the five states.
- *Guard for every item:* nothing in this phase can change a verdict without a run.
- **DONE 2026-11-29, all six** (`TESTOOR_PROTOCOL_3.md` 6.16): `testoor explain` (a red stop's replay line and suspects with
  their promise and last change), `testoor incidents` (a store of runs, read back as unsteady claims, fragile stops and
  the order of risk), `testoor map` (the files as an SVG by state), `testoor invariants` (a rule on a kind of method,
  claimed of all of them), `testoor bind` (nodes proposed for a promise in words, a binding recorded only with a name)
  and `testoor draft` (six lines a person finishes). None writes a logbook. A tour-drafting agent that writes the
  claim itself is a model's work, for the agent desks; the draft is what such an agent would fill.

### P8 -- Faces.
- **Haro, in the core: DONE 2026-11-13 as P3.6** (`TESTOOR_PROTOCOL_3.md` section 6). `testoor walk FOLDER` finds the
  `*_narrated.haro` tours, reads each with `testoor_reader.zig` and judges it on haro.exe -- no manifest and no other language.
  Chosen after PRINCIPAL-NORING-01 (2026-11-09) made `.haro` the language of every new test. The reader matches source
  lines; a reader that takes the parsed program once Haro offers one stays the better design.
- **Zin SIMULATION_TEST** read into the logbook, once the Zin desk confirms what a tick means.
- **Python, JS and others** registered by their owners; the conformance guard is already their test.

### P9 -- Proof as evidence (RULED 2026-11-08, TESTOOR-LADDER-01: yes to all four; V1 first).
- **The evidence ladder** (`TESTOOR_EVIDENCE_LADDER.md`): six grades per node and property (named, observed,
  exemplified, generalised, exhausted, proved), and a floor that asks for a grade over the impact set of a change.
- **V1 to V4 need nothing from Haro**: grade 2 per node, property tours over declared domains with shrinking, enumeration
  of finite domains and of the declared weather up to a depth, and `min_grade` in the floor.
- **V1 DONE 2026-11-08**: the ladder record (`TESTOOR_PROTOCOL_3.md` section 2), asked for with `ladder`; goldens L9 and L10;
  run on haro.exe.
- **V2 DONE 2026-11-08**: property tours (`TESTOOR_PROTOCOL_3.md` section 4): domains of ints, decimals, choices and texts in
  any alphabet, seeded inputs and shrinking in the core, `TestoorProperty` in Ring; grade 4 for finite domains tried whole.
- **V4 DONE 2026-11-08**: the floor's `min_grade` over the change's impact set (`TESTOOR_PROTOCOL_3.md` section 5): the reach
  widened by every open node, a capped node held at exemplified. P9's exit holds for grades 0 to 4; grade 5 waits on V5.
  Next in P9: list domains, then V3 (the weather's schedules).
- **List domains DONE 2026-11-08**: `list` of any kind, nested; stzList's Reverse, Sort and Flatten laws hold over generated
  lists; a defect found in `IsEqualTo` (multiplicity ignored), routed. Next in P9: V3, or mixed lists and joint shrinking.
- **V3 DONE 2026-11-29** (`TESTOOR_PROTOCOL_3.md` 6.17): `testoor exhaust` walks every schedule of a tour's picked weather
  up to a depth, the world taking its picks from `TESTOOR_SCHEDULE`; grade 4 when every one is kept. A planted race: 30
  of 36 schedules kept, the six where two kills meet refuted, where seeds 5 and 42 passed; its fix, 36 of 36.
- **Mixed lists and joint shrinking DONE 2026-11-29** (`TESTOOR_PROTOCOL_3.md` 4.1 and 4.3): the `either` kind, so a list
  of mixed items, and two list dimensions shrunk together. A failure that needs two lists of one length shrinks to three
  items where it stopped at five; `IsEqualTo` holds as a multiset over 300 pairs, and sorting a mixed list over 300 lists.
- **V5 and V6, read again 2026-11-29 on haro.exe v0.78** (checker commit 9e01ea48). `haro check --facts` (D61) gives each
  function its direct impurity and its static, dynamic and late calls; a purity drawn from the closure of those calls is
  NOT sound, because three calls are recorded nowhere: a call through a function value (`call tF(1)`), a `new` (its
  `init` runs), and an operator a class defines (`oX + 1`). Planted: `Make` builds an object whose `init` prints, `Plus`
  adds to one whose `operator` prints, `Late` calls a value; each reads as calling nothing. So V5 waits on `uses` (D56 (f)),
  whose closure the compiler checks, and V6 on contracts (D62), which v0.78 does not run yet (`requires` reads as an
  undeclared variable). Routed as HARO-FACTS-CALLS-01.
- **Testoor re-grounded on Haro, rungs 1 and 2 DONE 2026-12-02** (`TESTOOR_ON_HARO.md`; `TESTOOR_PROTOCOL_3.md` 6.18), on
  the Principal's "Yes, re-ground Testoor on Haro, start rungs 1 and 2": a declared language's case files read as tours,
  a refusal expected by its name; Haro's 10 case files, 134 cases, 483 claims kept on both runtimes. Next: rung 4 (Haro's
  direct facts followed on Testoor's graph), then rung 3 with the Haro desk (the declaration as data).
- **Rung 4 DONE 2026-12-02** (`TESTOOR_PROTOCOL_3.md` 6.19), on the Principal's "Agreed, start rung 4":
  `testoor varies` names every function that can make two runs differ, by what, through which chain; with `--logbook`
  what each tour reached, what it controls, and every kind it reached and does not control. Aicha: 52 of 189 functions
  vary. From the Haro desk, every reason of a function (HARO-FACTS-ALLREASONS-01) turns 51 doubts into answers; a line
  for a file, an input, a program or loaded code is a later step of the protocol.
- **V5 and V6 wait on the Haro desk** (HARO-PROOF-01): the checker's facts per node (`total`, `uses`, profile) as the
  first certificates, then contracts and a discharge path. Testoor records certificates and never checks a proof.
- *Exit:* a change to a critical refinement point, proposed by an `:llm` posture, is refused unless every node in its
  impact set reaches the grade its floor names.

## 4. Order, and what runs at the same time

P2 comes before P3, because the goldens and the protocol are what the Zig core is built against. P4 needs the
graph store of P3 for node counters, but its recall measurement can start earlier in Ring. P5 needs P4's graph.
P6 can start with its first two items right now, since they need only P1b. P7 needs P4 and the court. P8 waits on
Haro.

One heavy job at a time: an engine build, a corpus walk and a mutation batch never overlap, and every build
uses `-j2`.

## 5. What we measure

| measure | target | where it is read |
|---|---|---|
| impact recall | 100 percent, always | the impact guard, then the real library in P4 |
| reduction | tours skipped as a fraction of walks | the same |
| route coverage | owned and walked as two counts | `--routes` |
| flaky tours | zero | `--repeat 2` |
| time to a verdict for an agent loop | falling | tour starts per verdict |
| conformance | goldens reproduced byte for byte | P2b onward |

## 6. Risks and unknowns, said plainly

- **A graph is a proxy.** It misses edges under dynamic dispatch. The answer is the completeness flag and the
  fallback to every tour, and the real measurement is P4.
- **The Zig port is a large piece of work.** The goldens exist so that it can be done in steps and checked at each one.
- **Haro is not built and nothing here has been tried on it.** The protocol is the bet that the contracts survive.
- **Intelligence can sound right and be wrong.** Hence ruling 17.
- **This machine freezes under memory pressure.** Builds and corpus walks are capped and run one at a time.
- **Running tours inside a gate is slow** until the engine copy and the impact set make it cheap.

## 7. P1, measured

**P1a, impact recall** (planted subject: three classes, seven public methods, eight tours, so 56 real walks):

| | result |
|---|---|
| walks | 7 mutants times 8 tours = 56 |
| tours the graph selected | 18 |
| tours that failed | 18 |
| failing tours outside the selection | 0 |
| selected without need | 0 |
| walks skipped | 38 of 56 |

The blind spot, measured the same way: a subject whose method reaches another through `eval` has an edge the graph
cannot see. The naive selection missed 1 of the 2 failing tours. The graph reads such a subject as incomplete,
selects every tour, and misses none. This proves the method and not the real library, which is P4.

**P1b, refinement verified** (a pricing program with one knob, bounds 0 to 0.9, three tours):

- **Control:** the bounds alone admit 0.50, and the tours, walked against that very state, diverge on the promise
  that the vat never exceeds a quarter of the net.
- **With the tours as a derivation rule:** 0.22 is admitted with the tours kept and the seed on record; 0.50 is
  refused at the derivation stage and rolled back; 0.95 is refused at the constraint stage and **the tours are not
  walked at all**; `Revert()` restores the old value; the real source file is never rewritten.

Guards at the end of P1: reader 74, runner 80, promises 52 (3 by design), routes 44, clock 66, protocol 55,
impact 51, refine 33.

## 7b. P2a, measured (2026-11-04)

**What was built.** A Ring++ copy of the engine from this worktree's sources, with the repository's own rule for
a desk that changed engine Zig: the Ring++ repository's `bench/engine_copy.py` makes the copy and
`ONLY=<domains> zig build -j2` builds it. Two choices were forced by the machine and are stated here so they are
not re-decided. **The cache was not seeded**: the other copies carry caches of 8 to 11 GB and the data drive had 11 GB
free. **Eight giant domains were left out** (neural, gpu, window, gui, accessibility, sound, audio device, voice)
because Testoor never loads them; 81 core domains were built. The cache went to the system drive, and a watchdog
stopped the build if either drive fell below a floor or free memory below 3 GB; it never tripped.

| | |
|---|---|
| build time | about 12 minutes cold, at `-j2` |
| result | 82 libraries, 81 Ring++ builds plus one vendored runtime, 352 MB |
| disk used | about 1 GB of cache on the system drive and 0.7 GB on the data drive |
| the three Testoor process seams | present |

**How the guards find it.** The library discovers its engine by searching upward from the working directory, so a run
uses the libraries of the nearest engine directory above it. `rnxc_tree.ps1` makes a tree whose `base` and `core` are
junctions to the worktree and whose `engine` is the Ring++ copy. It must be run from PowerShell: Git Bash follows a
junction when it changes directory and would find the Ring-built engine again.

**The guards, under `rnxc` and on Ring 1.27:**

| guard | rnxc | Ring 1.27 |
|---|---|---|
| reader | 74 | 74 |
| protocol | 55 | 55 |
| refine | 34 | 34 |
| impact | 51 | 51 |
| routes | 44 | 44 |
| promises | **52 of 52** | 49 of 52 |
| clock | 56, supervisor section skipped by name | 66 |
| runner | 80 | 80 |

The three promises assertions that fail on Ring by design pass on Ring++, which confirms they record Ring++'s real
behaviour. The first reader count under `rnxc` equals the Ring count (74), as the rule asks before trusting a new VM.

**The speed.** The uuid topic, nine tours that each load the library: **43 s on Ring 1.27, 1.2 s on `rnxc` with the image
cache warm** (0.07 s a tour, the slowest 0.12 s). The first walk after a change pays the compile once, 15 s a tour.

**What the second VM taught the code** (all four fixed on this side, and the first two reported to their owners):

1. `rnxc` has no `binarysearch()` (R3). And comparing two strings with `<` raises on Ring 1.27 (R41) while `rnxc`
   accepts it. The join now uses a plain index lookup, the one operation both VMs agree on.
2. `rnxc`'s `eval` refuses to create a new global (E1), and a function defined at run time cannot be called by the
   already-compiled program (R3). A subject can therefore not be loaded from a path a tour was given. The runner now
   *installs* the subject under a fixed name beside the tour (`SubjectAs`), which the tour `load`s statically, and a
   subject keeps its refinement points inside functions. Protocol 1.1 says so.
3. `stzNodeSupervisor` picks its worker's program by looking for `ring.exe` in the arguments and falls back to `ring`,
   so under `rnxc` its worker starts on the wrong VM. That is the cluster plane's file, not Testoor's: the weather
   section of the clock guard is skipped under `rnxc` and says so by name, and the finding is routed.
4. A tour that fails under one VM and passes under the other is the cheapest conformance check there is.

## 8. Decisions the author owes

1. **P2a**, the Ring++ engine copy: done and measured (section 7b); nothing owed.
2. **P2c and P2d**, read the two drafts: `TESTOOR_PROTOCOL_2.md` section 11 (four questions) and
   `TESTOOR_ZIG_CORE.md` section 9 (four decisions). Each carries a recommended answer.
3. **P3**, the Zig core: approve the order in section 3 and the goldens as the acceptance test. The second VM
   is now a free conformance check for it.
4. **P6**, the first two items can start now. Say whether they come before P2.
5. **P7**, which intelligence feature to build first. The recommendation is *explain a red stop*, because it only
   reads and can never change a verdict.

## Decided 2026-12-20, from the Radar desk's proposals

Each is a decision of this desk, under its delegation, on a proposal routed to it (softanza `mailbox/stzlib-testoor.md`).

- **Two readings of the judging code** (RADAR-AUDITSKILL-02, adopted as a habit): each unit of Testoor's judging code
  is read once following the code and once asking which check is absent; a finding is confirmed at the source by a
  second reader. The Testoor book's Part X found by the second kind of reading that `refused` held of an accepted
  refinement (protocol 3 section 6.18).
- **The check of the checker, for the gate** (RADAR-CHECKTHECHECKER-01, adopted): broken versions of the gate's judging
  functions (`engine/src/testoor_gate.zig`) planted one at a time, and those that pass its tests counted, as section
  6.21 did for the judge. Next after the book's Part XI.
- **A task done on cited records** (RADAR-NOCA-01 (d), adapted): a record at the gate for an agent's task. Each
  requirement of the task cites a record written during the run, a claim of a logbook, a gate record or a file's
  SHA-256. Testoor checks that each citation exists and that the record holds what is cited, reports a requirement
  with no such citation as open, and leaves the relevance of a citation to a person. Designed; built with the first
  agent desk that hands Testoor a task.
- **The rule for a solver's `proved`** (RADAR-BOUND-01 (a), adapted): a solver's verdict counts as grade 5 when the
  property was written from the document, the model was bound to recorded runs of the real code and replayed through
  it, a mutation of the code and a mutation of the property each changed the verdict, and the counterexample was
  replayed on the unchanged code. First subject: the gate's `decide`, through `stz_z3`.
- **Evidence from the subject itself** (RADAR-HAWK-01, adapted): evidence that rests only on what the subject reports
  about itself stands at `named`, and the record says so, beside evidence recorded outside the subject. The record of
  model calls that an agent cannot write is the inference channel's (routed to stzlib-intelligence).

