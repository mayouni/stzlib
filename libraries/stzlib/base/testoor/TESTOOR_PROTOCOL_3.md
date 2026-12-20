# Testoor protocol, version 3 -- DRAFT

*Draft d1, 2026-11-08. Phase P9 of `SOFTANZA_TESTOOR_ROADMAP.md`, on the author's ruling TESTOOR-LADDER-01 (the evidence
ladder is the direction of protocol 3; the six grade names stand; Testoor records certificates and never checks proofs). The
reasons and the grades are in `TESTOOR_EVIDENCE_LADDER.md`; this file holds only the records, as they are built. It adds to
`TESTOOR_PROTOCOL_2.md` and replaces nothing in it.*

## 0. Rule 0 still holds

**A version 3 key appears only when it was asked for.** A run that does not ask writes the bytes protocol 2 wrote (or protocol
1, when it carries no version 2 key either), so every golden under `golden/judge`, `golden/logbook` and `golden/protocol2`
stays the acceptance test, unchanged.

The logbook's `"protocol"` is the highest version of any key the run carries: `3` when it carries a version 3 key, else `2`
when it carries a version 2 key, else absent.

## 1. What version 3 adds

| addition | grade | step | state |
|---|---|---|---|
| the **ladder record**: each node's highest grade and the tours that gave it | 0, 1, 2 | V1 | **built 2026-11-08** (section 2) |
| the **property record**: a property held over generated inputs from a declared domain, shrunk on failure | 3 | V2 | **built 2026-11-08** (section 4) |
| the same record when every input of a finite domain was tried | 4 | V2 | **built 2026-11-08** (section 4.2): it falls out of the generator |
| every SCHEDULE of the declared weather up to a depth | 4 | V3 | sketched, 6(b) |
| `min_grade` and `over` in the evidence floor, and the impact record's widened `reach` and `capped` | -- | V4 | **built 2026-11-08** (section 5) |
| a node's checker `facts`, and the **certificate record** | 5 | V5, V6 | sketched, 6(a) and 6(c); waits on HARO-PROOF-01 |

## 2. The ladder record (V1)

**How it is asked for**: `"ladder": true` in the run of a request to the Ring seam (`StzEngineTestoorRunJson`, `...RunProse`,
`...RunExit`), `:ladder = TRUE` in `TestoorManifestJson` for the native runner, or `--ladder` on its command line
(`testoor run MANIFEST --ladder`).

```json
"ladder":{"owned":6,"named":1,"observed":3,"exemplified":2,
          "nodes":[{"id":"stzTax.Total","grade":"exemplified","tours":["fixtures/taxtour.py"]},
                   {"id":"stzTax.Round","grade":"observed","tours":["fixtures/counts.py"]}]}
```

| field | rule |
|---|---|
| `owned` | the size of the graph the run was given; **absent when the run has no graph** |
| `named` | grade 0: owned nodes no tour reached, counted as `owned` minus the listed rows and never below zero; absent with no graph |
| `observed`, `exemplified` | how many listed rows stand on grade 1 and on grade 2 |
| `nodes` | one row per node a tour REACHED, never one per owned node: grade 0 is a count, not a list |
| `grade` | `observed` or `exemplified`; the highest any tour gave the node |
| `tours` | the files of the tours that gave the node **that** grade, in run order, each once |

**The rules, each pinned by a golden (section 4):**

- **A node is observed** by a tour that printed `[testoor node ID]` for it with hits above zero (protocol 2 section 3).
- **A tour exemplifies** when it kept at least one claim and did not fail: no claim diverged or was unreached, it is not
  flaky, and it finished (`finished` or `finished-timed`). This is the same failure the tour line prints a seed for. Unjudged
  claims neither raise a tour nor stop it.
- **A node is exemplified** when a tour that exemplifies observed it. A node reached by a kept tour AND by a failing one is
  exemplified, and its `tours` names only the kept one: a failing tour's reach is not listed beside an exemplifying tour.
- **A tour's mention raises no grade.** A mention (the tour's source names the node; `mentioned` in this logbook, section 3) is
  a proxy: it stays in the tour's `nodes` record and counts for nothing here.
- **Rows** follow the order in which the run first OBSERVED each node: tours in run order, each tour's nodes in its own order,
  which is the graph's when it had one.
- **Ids** are compared exactly. With a graph they are already the graph's spelling (protocol 2 folds them when it reads the
  node lines); with no graph there is no fold to apply.
- **Place**: in the run, after `graph` and before `evidence`.
- **Prose**: one line after the graph lines, `ladder: 2 exemplified, 3 observed, 1 named, of 6 owned`, or with no graph
  `ladder: 3 exemplified, 0 observed; no graph, so named nodes are not counted`. A node list is the JSON's, never the prose's: a
  real library has thousands.
- **The ladder changes no exit code.** It is a report until a floor reads it (V4).
- **An incomplete graph lowers no grade of V1.** An `open` node caps only the grades above 2, from V4 on, where proof and
  exhaustion are claimed.

## 3. One word, one meaning: a mention is `mentioned`

Protocol 2 uses `named` for a **tour's** evidence: the tour's source mentions the node. The ladder, as ruled, uses `named` for
**grade 0**: the graph holds the node. **Ruled by the author, 2026-11-08 (TESTOOR-NAMED-01, option b): in a protocol 3 logbook
a mention is written `mentioned`.** So a run that asks for the ladder writes:

- a tour's node row `{"id":..,"evidence":"mentioned","hits":0}` where protocol 2 writes `"evidence":"named"`;
- the run's graph figures `"graph":{..,"mentioned":0,"reached":5}` where protocol 2 writes `"named"` and `"observed"`;
- the prose `graph: 6 owned, 0 mentioned, 5 reached (three figures, never summed)`.

`named` then means one thing in that logbook: the ladder's grade 0.

**And a count is `reached` (TESTOOR-OBSERVED-01, decided for the author under his delegation, 2026-12-02).** The prose
printed `5 observed` on the line `graph` and `3 observed` on the line `ladder`, one under the other: a count of the nodes
the tours ran, then grade 1. Every reader of the Testoor book's Part IV, eight newcomers in two rounds, stopped there. So in
a protocol 3 logbook the run's count is written `reached`, in its `graph` figures and its prose line; `observed` means the
ladder's grade 1 there. A tour's node row keeps `"evidence":"observed"`, since grade 1 is named after that evidence, and
nothing reads the run's count back. Goldens L9, L11, L13 and L14 follow. **A run that does not ask for the ladder, and the
single-tour verdict of the Ring seam (`StzEngineTestoorVerdict`), keep `named` byte for byte**, so nothing that reads protocol 2
changes. The core holds one evidence and writes its word by the logbook's version.

## 4. The property record (V2)

A **property** is one claim checked over many inputs drawn from a declared **domain**. It is walked in ONE child: the core
generates the inputs and shrinks a failure, the tour evaluates the claim on each input and prints one line. On Haro a walk pays
the library's compile, 15 to 25 s, so a property that started a child per input would cost minutes; one that loops costs one
walk.

### 4.1 The domain

A domain is a text: dimensions separated by `;`, each `NAME KIND ...`, a name of letters, digits and `_` that does not start
with a digit, each name once.

| kind | written | its values, in order | its origin (where a shrink goes) |
|---|---|---|---|
| `int` | `n int 0..100` | the integers from A to B, ascending | the value nearest 0 |
| `dec` | `rate dec 0..0.25 step 0.01` | A, A+S, A+2S ... up to B, exact, written with the step's decimals as text (`"0.07"`) | the value nearest 0 |
| `one` | `algo one quick\|merge\|heap` | the options, in the order written | the first option |
| `text` | `s text 0..12 of mixed` | texts of A to B letters (code points) over an alphabet, by length then letter by letter | A copies of the alphabet's first letter |
| `list` | `xs list 0..10 of int -5..5`, `ls list 0..4 of list 0..3 of int 0..9` | lists of A to B elements of any kind above, a list included, by length then element by element, the last fastest | A copies of the element's origin |
| `either` | `x either int 0..9 or text 0..3 of ascii`; `xs list 0..6 of either int -3..3 or text 0..2 of "ab"`, a list of mixed items | each alternative's values in turn, in the order written; alternatives are split at ` or `, and none is itself an `either` | the first alternative's origin |

**Alphabets** are ordered lists of code points, so "simpler" means "earlier": `ascii` (a to z, A to Z, 0 to 9, the space, then
the other printable ASCII signs in code order), `latin` (U+00E0 to U+00FF without U+00F7), `greek` (U+03B1 to U+03C9), `hebrew`
(U+05D0 to U+05EA), `arabic` (U+0621 to U+064A), `cjk` (U+4E00 to U+4E9F), `emoji` (U+1F600 to U+1F64F), and `mixed`, which is
all of them in that order. `of "..."` gives the letters themselves, in order, with no `"` and no `;` among them.

A domain's **size** is the product of its dimensions' sizes; a text dimension of B letters over k letters has k^A + ... + k^B
values. A size above 2^53 is **unbounded**.

### 4.2 The inputs

Asked of the core with the domain, a seed and a number of tries (the Ring face: `StzEngineTestoorProperty`, op `inputs`).

- **When the size is at most the tries, every value is tried**, in order, the last dimension changing fastest. The answer says
  `"exhaustive":true` and `"of"` is the size.
- **Otherwise the first input is the origin** (every dimension at its origin) **and the rest are draws**: splitmix64 over the
  seed, the draw's number and the dimension's number; a text draws its length, then each letter. `"exhaustive":false`; `"of"`
  is the size, absent when unbounded. Draws may repeat; `tried` counts evaluations, never distinct values.
- An input is a JSON object, one key per dimension: an `int` is a number, a `list` an array of its elements, every other kind
  is text. A Ring check receives a list as a Ring list.

### 4.3 The shrink

Asked with the domain and a failing input (op `shrink`): **candidates, simplest first**, each inside the domain and none equal to
the input. Dimensions are shrunk in the order written, the others held.

- **`int`, `dec`** (on the value's position counted from A for `dec`): with d the distance to the origin, the candidates are
  `v - d`, `v - d/2`, `v - d/4` ... `v - 1` toward the origin, halving toward zero, each once. From 100 toward 0:
  0, 50, 75, 88, 94, 97, 99.
- **`one`**: the options written before the current one, first option first.
- **`text`**: shorter first -- the first A letters, the first A + (n-A)/2 letters, then the text without its letter at each
  position in turn (none shorter than A); then simpler letters -- each position's letter shrunk like an `int` over its place in
  the alphabet, toward the first letter. A letter outside the alphabet has no candidates.
- **`list`**: as a text -- the first A elements, the first A + (n-A)/2, then the list without each element in turn -- and then
  each element, in place, by its own kind's candidates, nested lists included.

- **`either`**: the origin of each alternative written before the value's, first alternative first, then the value's own
  simpler ones within its alternative. A value read back is the first alternative's that takes it; a text must come back
  as a JSON string.
- **Two list dimensions together**, after every candidate above: an element out of each, the same position out of both
  first, then every other pair, at most 400 candidates. A failure that holds only while two lists keep one length shrinks
  on through these, where one dimension at a time stops at a local minimum: measured on stzList's `IsEqualTo` before its
  fix, the shrink stopped at `[2,2,0,3]` against `[2,0,3,0]`, because removing an element from one list alone made their
  lengths differ. **Measured 2026-11-29** on a planted equality of the same shape (`base/test/list/
  stzList_properties_mixed_narrated.haro`, seed 7): the first failure `[2,3,3,0,2]` against `[3,3,0,2,0]` shrinks to
  `[0,0,2]` against `[2,2,0]`, three items, the least that can fail, in 5 shrinks; one dimension at a time stopped at five
  items, `[0,0,3,0,2]` against `[2,3,0,2,0]`.

**What a shrink cannot do.** A value is never changed in two dimensions at once: from `[2,2,0]` against `[2,0,0]`, the pair
`[1,1,0]` against `[1,0,0]` is simpler and still fails, and no candidate reaches it, since 2 must become 1 in both lists
together. The counterexample is still a true one, and of the least length.

**The tour's loop**: try the candidates in order; the first that still fails becomes the input, and the candidates are asked
again; stop when none fails. `shrinks` counts the inputs taken. The loop is the face's (the Ring face: `TestoorProperty`, 1,000
evaluations at most); the order is the core's, so every language shrinks a failure to the same answer.

### 4.4 The line a tour prints

```
[testoor property {"id":"TAX-RATE-01","nodes":["stzTax.Total"],"domain":"rate dec 0..0.25 step 0.01","seed":42,"tried":26,"of":26,"exhaustive":true,"held":true}]
```

| field | rule |
|---|---|
| `id` | the property's name, no whitespace; required |
| `nodes` | optional: the graph nodes the property is about |
| `domain`, `seed` | what replays it |
| `tried`, `of`, `exhaustive` | the generated inputs checked (a failure stops them; the shrink's checks are not counted); the domain's size, absent when unbounded; true only when every value was tried and the property held |
| `held` | required |
| `counterexample`, `shrinks` | only when `held` is false: the input after shrinking, and how many shrinks it took |

A line that is not a JSON object, or lacks `id`, `held` or `tried`, is ignored and stays ordinary output, as a malformed node
line is. The face writes the line through the core (op `line`), so key order and spelling are the core's.

### 4.5 What the judge does with it

- **Every tour** keeps its property lines, in the order printed, as its `properties` record: in the tour's JSON after `nodes`,
  written in the table's order with the counterexample as the tour gave it. It is a version 3 key: a run that carries one writes
  `"protocol":3` (and, by section 3, `mentioned`).
- **In a self-describing tour** each property line is also a CLAIM in the stop it appears in: kind `property`, text
  `property ID`, kept when it held and diverged when it did not. A tour with no static claims that prints a property line is
  self-describing. **In a tour judged from its record** the line is recorded and is not a claim: wrap it in one
  (`Then("...", TestoorProperty(...)[:held], TRUE)`).
- **The prose** adds, under a tour, one line per property that did not hold:
  `    counterexample  ID  {"n":8}  (seed 42, 5 shrinks)`.
- **Exit codes do not change**: a failed property in a self-describing tour is a diverged claim, which already exits 1.

### 4.6 The ladder's grades 3 and 4

- A property that HELD, in a tour that did not fail (no claim diverged or unreached, not flaky, finished), raises its nodes to
  **`exhausted`** when it was exhaustive and to **`generalised`** otherwise.
- Its nodes are the line's `nodes`, each only if the same tour observed it; with no `nodes`, every node the tour observed. A
  property cannot raise a node no tour reached.
- A row of grade 3 or 4 adds `"properties"`: the ids that gave it, in run order, each once. The ladder's counts gain
  `"generalised"` and `"exhausted"`, after `"exemplified"`, when any tour of the run carries a property; so does the prose,
  highest grade first: `ladder: 1 exhausted, 1 generalised, 0 exemplified, 1 observed, 1 named, of 4 owned`.

### 4.7 A property walked one run per input: `testoor property` (2026-12-02)

    testoor property TOUR.haro --domain "NAME KIND ..." [--tries N] [--seed S] [--id ID] [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]

The property tour of 4.2 to 4.5 runs its loop inside ONE walk, through the library's face (`TestoorProperty`), which only a
program that loads the library has. A test written in Haro that loads nothing gets the same inputs and the same shrink from
the core this way: Testoor walks the tour **once for each input**, the input in the variable **`TESTOOR_INPUT`**, a JSON
object written as 4.2 writes an input (`engine/src/testoor_property.zig`, `walkInputs`). The tour reads it with
`TestoorInput(NAME)`, from `base/testoor/testoor_input.haro`, a file of Haro that loads nothing, and makes its claims as
any tour does. A run is judged as a walk judges it; **the claim held on an input when the run is `kept`**, so a run that
breaks, or whose claim is different, did not hold.

- **The inputs** are the core's, in its order (4.2): every value when the domain is no larger than `--tries` (100 by
  default), else the origin and draws from `--seed` (5 by default).
- **The first input that does not hold is shrunk** as 4.3 says, one run per candidate: the first candidate that still
  fails becomes the input and the candidates are asked again, until none fails. Inputs and shrinks together take at most
  **1,000 runs**, the library face's bound.
- **The record** (`"testoor":"property"`): `tour`, `property` (the record of 4.4, in its key order: `id`, the file's base
  name unless `--id` names one, `domain`, `seed`, `tried`, `of`, `exhaustive`, `held`, `counterexample`, `shrinks`),
  then, when it did not hold, **`found`**, the input as the walk met it before the shrink (since 2026-12-03, when
  the Testoor book's chapter 28 needed to show where its shrink began), then `grade` (`exhausted` when it held on every value of the domain, `generalised` when it held on every input tried of a
  larger one, null when it did not hold) and `runs`. A line for a person goes to the standard error, and names how the
  counterexample's last run ended (`diverged`, `broke` ...), so a run that never started is not read as a claim refuted.
  **Exit 1** when it did not hold, 0 otherwise; **exit 2**, refused, when the tour's file is not there. Measured on three
  seeds of the book's example: first failures at the 11th, 2nd and 13th list, all shrunk to the same `{"xs":[-1]}`;
  seed 5 found `{"xs":[-14]}` and seed 42 `{"xs":[-5,-4,-1,-18]}`, each shrunk in 4 steps.
- **One run per input costs a process each**: measured 2026-12-02 on haro.exe, a tour of the Testoor book's examples,
  200 lists in 3.7 s; a refutation found at the eleventh list and shrunk in 4 steps, 20 runs in 0.4 s.
- **The next step**: its grade written into a walk's ladder for the tour's nodes, as a
  property line printed in a walk does (4.6). Its grade is the record's own. `testoor exhaust`'s grade (6.17) takes the
  same step, for the nodes its tour reaches (decided 2026-12-03, when the Testoor book's chapters 27 and 29 named both).

Tests of the core: "a property walked one run per input: every list of up to three items of 0 or 1, fifteen of them, is
grade 4"; "a property that fails on one list is refuted by it, and no simpler list fails"; "a property over a domain
larger than the tries is grade 3, and a failure shrinks to the smallest input" (191 of 191); "a refuted property
keeps the input as it was found, before the shrink, beside the counterexample" (192 of 192, 2026-12-03). The input file's own test,
`base/test/testoor/testoor_input_narrated.haro`, reads numbers, texts, nested lists and escapes: 14 of 14.

**The clock file follows `testoor exhaust`** (6.17) the same day: in `base/testoor/testoor_clock.haro`, a weather declared
without a tick takes the next of the ticks `TESTOOR_SCHEDULE` names, then 1 + Random(5) from the seed; so `testoor exhaust`
walks every schedule of a Haro tour that loads nothing. Measured on the book's worker example, two kills at picked ticks,
6 steps: 30 of 36 schedules kept, `[1, 1]` the first counterexample, in 0.8 s.

## 5. The floor asks for a grade (V4)

A gate can now ask for more than kept claims: that every node a change reaches stand on a grade of the ladder. This is the
point of the ladder -- an `:llm` change to a critical point is refused unless what it touches was exhausted, or proved.

### 5.1 The set: the impact record in protocol 3

The impact record (protocol 2 section 5) answers a request that says `"protocol":3` with three more keys, after `skipped`:

| key | rule |
|---|---|
| `reach` | the changed nodes and their callers' closure, as **ids** in the graph's spelling, in the order protocol 2's reach finds them; then every **open** node not yet in it, in the graph's order, each followed by its own callers' closure |
| `widened` | the open nodes that joined the reach that way |
| `capped` | `{"id","by"}` for every node of the reach whose callees, followed breadth first in the edges' order, include an open node -- `by` is the first one found, and an open node caps itself |

**Why the reach is widened.** An open node dispatches by a name built at run time, so it may call the changed node through an
edge no reader saw. Its callers would then be missing from the reach, and a floor judged over a reach with a hole could be met
by never looking. So every open node joins the reach with its callers: the graph widens, it never guesses (ruling 16). The
record's `complete` and `selected` keep protocol 2's meaning: a selection from an incomplete graph still takes every tour.

A request without `"protocol":3` writes protocol 2's record, byte for byte.

### 5.2 The floor

```json
"floor":{"min_kept":3,"min_grade":"exhausted","over":"impact"}
```

- **`min_grade`**: `named`, `observed`, `exemplified`, `generalised`, `exhausted` or `proved`. **`over`**: the set it is judged over;
  `impact` is the only one, and the default. A floor that asks for a grade makes the logbook protocol 3.
- **The run carries the set** as `impact`: the protocol 3 impact record, as the core gave it (the Ring seam: `run.impact`; the
  native runner: `:impact_json` in `TestoorManifestJson`). Only `reach` and `capped` are read. **From the command line**
  (2026-12-20): `testoor run MANIFEST.json --impact IMPACT.json`, and the same option on `testoor walk`, give the run the
  record that `testoor impact` wrote, as a file; it stands in place of the manifest's `impact`. A file with no `reach` is
  refused. A team's server then needs no program of its own between `testoor impact --diff` and the run.
- **Each node of the reach** stands on its ladder grade (sections 2 and 4.6, computed whether or not the ladder is asked for);
  a node no tour reached is `named`. **A capped node can stand on no grade above `exemplified`**: under a floor above it, it fails
  whatever its tours did, because no proof and no exhaustion can be claimed through a name built at run time.
- **The checks run in this order**, and the reason is the first that fails: the five counts' checks of protocol 2 section 6, then
  the grade -- the first node of the reach, in its order, that falls short:
  `stzReport.Monthly is generalised, below the floor's min_grade exhausted`;
  `stzInvoice.Render can reach no grade above exemplified: it calls stzTemplate.Fill, which is open`;
  `stzTemplate.Fill dispatches by a name built at run time: it can reach no grade above exemplified`.
- **Refused, never guessed**: a floor that asks for a grade and a run that carries no impact record is not met ("the floor asks
  for a grade over the impact set, and the run carries no impact record"); nor is a `min_grade` that is not a grade.
- **The record** echoes `min_grade` and `over` after `min_routes`, and gains `"reach"` (the set's size) and `"below"` (how many fall
  short) after `routes_walked`. **The prose** adds `, 3 of 6 nodes in the impact set below exhausted` before the posture.
- **An empty reach meets any grade**, `proved` included: nothing the change touches is called by anything.

## 6. The Haro face: `.haro` tours read and walked by the core (P3.6)

Since 2026-11-09 no new code is written in the retired language (PRINCIPAL-NORING-01), and the estate's new tests are
`.haro` files. Reading a tour's source was the Ring face's work, in Ring; the face for `.haro` tours is in the core
(`engine/src/testoor_reader.zig`), so the native runner walks them with no other language involved.

### 6.1 `testoor walk`

    testoor walk FOLDER [--suffix S] [--haro PATH] [--json | --prose] [--seed N] [--repeat N] [--timeout MS] [--start MS] [--ladder] [--graph GRAPH.json]

- **The tours** are the files under FOLDER, in any folder below it, whose name ends with `_narrated.haro` (or `--suffix`),
  sorted by path. A file or a folder whose name begins with `_` or `.` is never walked: measurement scripts, planted
  fixtures and data live there.
- **Each tour** is read by the Haro face (6.2) and launched as `<haro> <file>` from its own folder, where a guard's
  `load "../../stzBase.ring"` resolves. `<haro>` is `--haro`, else the `HARO_EXE` variable, else `haro` on the path. Nothing
  is added to the tour's arguments: a guard that reads `SysArgv` reads only what it would read run by hand.
- **The logbook** is the one `testoor run` writes; the run's `root` is FOLDER.

### 6.2 What the Haro face reads

A `.haro` guard is narrated: `Scenario("...")` opens a stop, `Then("...", got, wanted)` is a claim of the stop in progress,
and it prints `SCENARIO: <title>`, `  THEN  <claim>  [PASS]` or `[FAIL]` and a closing `TOTAL:` line.

- **A stop** is a line beginning with `Scenario(` whose first argument is ONE text literal (`"..."` or `'...'`, then `,`
  or `)`); **a claim**, a line beginning with `Then(` likewise, of kind `sees`. A claim before any stop opens `(the tour)`.
- **A claim whose text is built at run time** (`Then("a" + tX, ...)`) is counted in `asserts` and not recorded: the judge
  adds it when its verdict line is printed. The text is never guessed from the line.
- **Read at the top level and inside the file's own functions; never inside a HELPER's body** -- a function named Then,
  Scenario, Summary, Chk, ChkEq or Sec, or one whose body prints `[PASS]`, `[FAIL]` or `[OK]`. A class body is not read. A
  line beginning with `#` is a comment.
- **An expected result written in the code is a claim** (2026-12-02, for the book's chapter 11, on the Principal's
  "Yes to all six, go for Part II"): a line `#--> 20` promises that the code above it prints 20, and `? Total(v) #--> 20`
  says both on one line. Its kind is `promise`, its claim the code (a leading `?` or `print` left out), its `want` the
  text after `#-->`; the promises of a file are one stop, `(the file)`, judged in order against what the tour printed by
  the rules of the reference reader (`testoor_promises.zig`). Before this day a `.haro` file of promises was read as
  `unknown` and its promises were not judged: such a file was `UNJUDGED`.
- **The dialect** is `narrated` when the file calls `Scenario(` or `Then(`; else `promises` when it holds a promise; else
  `unknown`. A self-describing tour (one that prints `[testoor ...]` lines) is judged from what it prints, as in
  protocol 1.1, and so is a file whose own helper prints `[OK]` and `[FAIL]` lines.
- **A verdict, in a narrated tour, is only a line that begins (spaces aside) with `THEN `.** A program under test prints
  reports of its own (`  FAIL     :triage_extract=... -- ...`), and a report that says FAIL is output, not a failed claim.
  The face carries the rule as data (`verdicts` beside `ignore` and `endings`); a face that leaves it empty reads a verdict
  from any line of a verdict's shape, as in protocol 2. **The same holds for a picture:** a face that names its verdicts has no
  picture claims, and a line saying a picture `DOES NOT MATCH` is output (2026-11-14, golden H4; found when `testoor walk`
  judged `testoor_promises_narrated.haro`, whose GIVEN line names the phrase).

### 6.3 How a Haro tour ends

Tried in order over the tour's output, a verdict line (`THEN  ...`) never read for it, since a claim's text may hold any
of these:

| the output holds | the tour |
|---|---|
| `Haro refused this statement` | **broke**: Haro runs a file up to a statement it refused and stops there |
| `Error (R` | **broke**: a runtime error |
| `TOTAL: ` | **finished**, whatever the exit code: a guard exits with its failure count, and those failures are diverged claims, not a break |

Otherwise a non-zero exit is `broke`, a zero exit `finished`, and a tour past its deadline `hung`, as for every face.

### 6.4 A claim is judged once (every face)

A verdict line lands on the first claim of its text that is **not judged yet**. When every claim of that text is already
judged, the line is a **second check** and joins the stop in progress as its own claim, as a verdict the reader had no
claim for always did. Until 2026-11-14 it landed on the first claim again and replaced its state, so a tour printing
`FAIL  x` and then `ok  x` read as kept: a failure the logbook did not show. Found on a Foundry guard,
which checks "it signs and installs" twice; the walk counted 19 claims where the guard counted 20. No golden of protocols
1 to 3 changed. The Ring reference (`TESTOOR_CORE=ring`) keeps the old landing: it is the retired language's, and the
core is the judge.

### 6.5 Two deadlines (every tour the core walks)

A tour walked by the core (`testoor run`, `testoor walk`) is held to **two deadlines**:

- **the start deadline**, from the child's start to its first output (the first bytes on its standard output) --
  `--start MS`, the manifest's `run.start_ms`; 0 is the tour's deadline;
- **the tour's deadline**, from that first output to the child's exit -- `--timeout MS`, `run.timeout_ms`.

The time before a tour prints anything is its runtime's, not the tour's. haro.exe compiles a program's image of the
library before the program prints its first line: 20 s to 182 s on 2026-11-13, 5 to 11 minutes on 2026-11-12. One
deadline counted from the start killed that compile, the image was never written, and the same tour read `hung` on every
later run. `testoor walk` gives a tour 20 minutes to start and 10 to run; `testoor run` keeps 0 (the tour's deadline) unless
its manifest names one.

A child past either deadline is `hung`, killed with everything it started. The logbook writes, beside `timeout_ms`, the
`start_ms` the run applied when it applied one, and in each tour **`first_output_ms`**, when the first output arrived,
whenever the walk measured one; the tour's line names it when it is 10 s or more (`(121.73 s, first output at 121.39 s)`),
so a slow start reads as slow. Both are absent from a logbook that applied or measured neither, whose bytes are those of
protocol 2. The Ring runner (`stzTraveller`, retired) keeps one deadline from the start.

**Testoor's own guards walk their children with that runner**, so its one deadline still meets the compile there. Haro
v0.78 (2026-11-23) made every kept image again, and on 2026-11-27 a child's whole compile of the library measured 259 s,
against 60 s deadlines in the promises, property and runner guards and five minutes in the clock guard's: four guards
read diverged or unreached on two walks, the children as cold on the second as on the first, their images never written. The cure
is one step before the walk: **keep the library**, `haro prefix stzBase.ring` in `base/`, once per change of the library
(237 to 259 s). A child whose first statement loads it then compiles on top of it, 3.5 s for the plot tour that took
259 s alone (`HARO_PATH=1` prints `path: kept library`). Measured on the gate, every image cold after a library change:
14 guards, 736 claims kept of 736, 303 s of walk after the library was kept -- 762 s on 2026-11-23 without it.

### 6.6 A Haro unit's graph: `testoor graph`

    testoor graph FILE.haro [--haro PATH] [--out FILE.json]
    testoor graph --lines LINES.txt [--root DIR] [--out FILE.json]

writes the graph record (protocol 2 section 2) of the unit `FILE.haro` loads, from what `haro graph FILE.haro` prints
(`engine/src/testoor_harograph.zig`): the compiler's resolution of the unit, not a text scan of it. The record's `subject` is
the unit's first file, its `language` is `haro`, and its `fold` is `ascii`, since a unit's `.ring` files fold case.

| haro graph prints | the record holds |
|---|---|
| `FUNC|name|line` | a node `name`, kind `function` |
| `METHOD|class|name|line` | a node `class.name`, kind `method`, named `name` |
| `CALL|from|to|static` | an edge, kind `call`, each end written in its node's spelling |
| `CALL|from|name|dynamic|n` | an edge, kind `dispatch`, to **every** method of the unit named `name`: the set of possible callees, exact, so the graph stays complete. A name no method carries leaves the caller **open** |
| `UNFINISHED|function` | the node is **open**: its calls are missing |
| `CALL|caller|*|late|n` | haro v0.77 on (HARO-GRAPH-LATECALL-01): the caller holds n calls by a name built at run time -- the node is **open**, and no edge is drawn |
| a file's own statements (`<top>`) | a node `<top>:FILE`, kind `top`, made when it first calls something |
| `FILE|path` and `CLASS|name|parent|line`, kept | the record's `files` (the unit's files, as its nodes spell them) and `classes` (`name`, `parent`, `file`, `line`): where a change to a file's lines lands (6.7). Since 2026-11-27 |

**A call by a name built at run time** (`call tName()`, `eval(...)`): a `call` prints its late line (haro v0.77 on) and an
`eval` prints none, so the face also reads each file of the unit, from the folder haro graph ran in, and the function holding
one is **open** ("dispatches by a name built at run time"). A string, read over as many lines as it runs, a comment, a
method named `call` and a definition's own name (`def Eval(pnX)`) are not one. A file it cannot read, a file whose reading
ends inside a string, or lines given without `--root`, leave the record **not complete**, `why` saying so: the record never
certifies what was not read.

Measured on the same unit (2026-11-27, stzlib 249ebaa43, haro.exe v0.78): the late lines open 117 functions and the files
159. The 117 are among the 159, and each of the other 42 calls `eval`, so for `call` the two readings agree exactly. Until
that day the files opened 161: a Python program held in a string of a .ring file, and a method declared `Eval`, read as calls.

Measured on a Foundry guard's unit (2026-11-15): `testoor graph` writes it in 50 s, 25.6 MB -- 48,939 nodes
(11,103 functions, 37,828 methods, 8 files' own statements) and 196,894 edges (66,951 `call`; 8,769 calls dispatched by name over
2,342 names, which make 129,943 `dispatch`). 358 nodes are open: 12 functions the compiler could not finish, 185 calling a
method by a name no method of the unit carries, and 161 calling by a name built at run time (`call f()` in
`StzCallMethodOrFunction`, `call _fWork_()` in `stzWorkerPool.Drain`). So the record is not complete, and says why.

### 6.7 The impact of a change over a Haro unit: `testoor impact`

    testoor impact GRAPH.json (--changed ID ... | --diff FILE [--root DIR] [--repo DIR]) [--tours FOLDER [--suffix S]] [--protocol 2]

writes the impact record (section 5.1) of a change to the nodes named, over a graph record `testoor graph` wrote. A tour
under FOLDER is selected when its source CALLS a name of the reach: the Haro face reads each tour's names
(`testoor_reader.zig`, `namesOf`) -- every identifier followed by `(` in code, a function or a method after a dot, never in a
string or a comment. A graph that is not complete still selects every tour (protocol 2's rule). **A file's own statements**
run when the file is loaded, so a reach that holds one (`<top>:FILE`, kind `top`) selects every tour too: a tour of the unit
loads the unit, whatever it names. In golden `haro/impact/I1` a change to `Vat` reaches `Gross`, which `inv.haro`'s own
statements call, so `t_label`, which names neither, is selected; until 2026-11-27 it was skipped, though loading the file ran
`Vat` in it. A tour that loads part of a unit only is selected as well: a selection by the files each tour loads needs the
record to carry the unit's loads. One line of figures goes to the
standard error, and it keeps two figures apart: **the reach the compiler bound**, and the reach once the open nodes and their
callers widen it.

**Measured on a Foundry guard's unit** (2026-11-15, the guard's graph): a change to one of the Foundry's own functions reaches 22 nodes by
calls the compiler bound -- the Foundry functions calling it and the guard's own statements -- and 23,244 of 48,939 once
222 open nodes of the library and their callers widen it; all 23,244 are capped; the graph is not complete, so the 9 guards are
selected. About 30 s a change, most of it reading the 25.6 MB record. The open nodes are the library's: the reach a codebase's
own change has by its own calls is the first figure, and fewer calls by a name built at run time in stzlib is what narrows the
second.

**A change read from a diff** (`--diff FILE`, or `-` for the standard input; `engine/src/testoor_diff.zig`, roadmap P4,
2026-11-27). An agent hands Testoor its patch as `git diff` prints it and asks what the patch reached, with no id to name. The
graph is the code AFTER the change, the code the tours will run, so the diff is read on its new side, hunk by hunk by its
counts (a removed line that reads `--- x` is a line, not a header):

| a changed line | names |
|---|---|
| a line that holds no code: a comment, a blank, a line inside a `/*` comment | nothing; it is counted `quiet`. Read from the file's text after the change, which the runner takes from the diff's tree, with the face's rule for strings and comments: a `#` line inside a string is the string's text, so it is code. A removed line is quiet when its own text reads as a comment and the place it left is in no string, or when that place is inside a `/*` comment. A file the runner cannot read has every changed line taken as code |
| an added line in a function or a method | that node: a definition runs from its own line to the next definition of its file, the rule the face reads the files by |
| a removed line | the node the line before it stands in |
| a line of a class's own body (its attributes) | every method of the class and of the classes derived from it, as far as `parent` goes |
| a line before any definition | the file's own statements, `<top>:FILE`, when the graph holds that node |
| a line no node holds | nothing, and the record is **not complete**: `why` names the file and the line, so every tour is selected |
| a removed `def`, `func` or `class` line, the name not defined again in the file | every node of that name: a caller that called it by name now reaches what else answers it, and a caller left with nothing to call is one the compiler could not finish, open already (`Gone(2)` and `This.Missing()` each leave their function unfinished, haro.exe v0.78) |
| a tour's own file | the tour, selected for itself |
| a file that is neither the unit's nor a tour | nothing; it is listed |

The diff names a file from the top of its repository and the graph from the folder haro graph ran in, and the two need not be
one tree: a Foundry guard's unit loads the library from `../.stzlib`, whose own diff names `libraries/...`. So `--root` names the
graph's folder (default: the current folder) and `--repo` the diff's (default: the nearest folder at or above the root holding
`.git`); each path is joined to its folder and the two compared, `.` and `..` taken back, without regard to ASCII case. The record
gains `diff`: `files`, `hunks`, `lines`, `quiet`, `touched` (the tours selected for their own change), `outside` and `removed`;
the line of figures gains the same counts. Goldens `haro/impact/I3`, `I4`, `I5`.

**Measured on a Foundry guard's unit** (2026-11-27, a copy whose library is stzlib 249ebaa43, haro.exe v0.78): the diff of
249ebaa43 alone -- 5 files, 63 lines, 8 of them holding no code -- names 1 node, which reaches 8 by calls the compiler bound, and
4 of its files are outside the unit. The diff of the 82 commits before it -- 272 files, 31,969 lines, 769 holding no code --
names 80 nodes and 4 removed definitions, 257 files outside the unit; 3 files change their own statements, global values and
`load` lines, which no node holds, so the record is not complete and says which. The mapping costs nothing the clock shows:
one id named with `--changed` took 157 s over the same graph and the two diffs 179 s and 149 s, the time being the record's
25 MB and its widened reach, with another desk's four haro.exe running.

**The core's walks are indexed** (`testoor_graph.zig`, `Index`, 2026-11-15): each id's edges in and out, in the edges' order, so
a reach follows the same edges in the same order as the scan it replaces, and every golden of protocols 2 and 3 is unchanged.
Before it, a reach over that unit was a scan of every edge per reached node, billions of comparisons.

### 6.8 Which functions a tour reached: `testoor probe`, and the side file

    testoor probe FOLDER [--into COPY] [--suffix S ...] [--haro PATH] [--out FILE.json]
    testoor walk FOLDER ... --graph FILE.json --ladder

The ladder's grade 1, **observed**, needs to know which functions a tour ran (section 2), and haro.exe counts no calls
(HARO-CALLCOUNT-01). `testoor probe` gives a COPY of a codebase that says so itself (`engine/src/testoor_probe.zig`):

- **A call before the first statement of each body**, on that statement's line: `\tTestoorProbeHit(4) nSec = Floor(nMs / 1000)`,
  each function and method numbered. haro graph names the definitions and their lines; the probe finds where each signature
  closes and the first line after it that is not blank or a comment. No line moves, so a claim, an error and a graph name the
  lines they named. The file gains the load of the probe file, `load "<path>/_testoor_probe.haro"`: a `.haro` file on a new
  last line, since every `.haro` block closes with `end`; a file of any other extension at the start of its first line,
  before what that line holds (after a byte-order mark). In the older syntax haro.exe still reads, a region runs on to the
  next definition, and haro.exe read a load on the last line in 392 of stzlib's 557 such files and not in 165 (2026-11-27):
  read alone, those called no probe. At the start of line 1 it was read before every form a first line holds.
- **`_testoor_probe.haro`**, at the folder's root, holds `TestoorProbeHit`: on the first call of each function in a process, one
  line `[testoor node ID]` appended to the file the variable `TESTOOR_NODES` names; with no such variable, nothing. It sets
  itself up on its first call, so a file's own statements may run a function before a load of it is reached.
- **Not probed, and named**: a function whose body begins on the line of its signature, one whose signature does not close,
  one whose body begins where another definition does. On haro.exe of 2026-11-14 a statement after a signature, on its line,
  made some functions a function of one line and their bodies the file's own statements; so the call never goes there.
- **The check**: haro graph is run again on each probed file; it must name the same definitions on the same lines, finish
  what it finished, and read a call to `TestoorProbeHit` in each probed definition. Else probe exits 2 and names the file.
- **A copy, never a repository**: a folder in a git work tree is refused, and so is one probed already.
  **`--into COPY`** makes the copy first and probes it (2026-12-02, `testoor_probe.zig`, `copyInto`): every file of
  FOLDER but a `.git`, at any depth, into COPY, which must be new or empty and lie outside FOLDER. Testoor made every
  file it then rewrites, so COPY may stand in a git work tree: a reader whose working folder is a clone probes in one
  command, and a tour's `load "../x"` still resolves when COPY is FOLDER's sibling. A FOLDER probed already is refused
  before anything is copied. One line goes to the standard error, `testoor probe: shop copied into shop-probed, 4
  file(s)`, before the probe's own. Found by the book (testoor-book, Part IV): chapter 19 runs in Haro's `spike`
  folder, a clone, where the probe refused every folder. One test of the core holds it.
- **Which files**: the `.haro` files under FOLDER, or those ending in each `--suffix` given (`--suffix .haro --suffix .X`
  for a library whose files are not all `.haro` yet). A path with a part that begins with `_` or `.` is not probed, as a walk does not walk it.
- **The record** (`--out`): the graph record of what was probed, subject the folder, for `--graph`. Its nodes are the files'
  functions and methods, each with the file and line its own file gave, and each file's own statements that call something,
  `<top>:FILE` of kind `top`: the probe observes no such node, since it holds no function, and every tour that loads the
  file runs it (6.7). Until 2026-11-27 the record held none, so a call by a built name in a file's own statements left it
  complete (golden `haro/probe/P1`, `? call tName()`, now open). Its EDGES come from one reading of a unit that loads every file of the folder, made before
  any file changes: haro graph on one file alone prints no line for a call into another file (a call of one module's
  function in another, measured 2026-11-15), so a record of files read one by one missed every call between them, and read 19
  Foundry functions as open. An edge is kept when both its ends are the codebase's; `complete` and `why` are the unit's.

**The side file.** Every walk the core makes names a file of its own to the tour, by `TESTOOR_NODES`, and a child the tour
starts inherits it. A `[testoor node ID]` line written there is the tour's, as if printed (protocol 2 section 3); nothing else
in it is read, so no claim reaches the judge that way, and nothing of a probed codebase passes through the output a tour is
judged by. A walk that writes nothing leaves no file.

**`--graph FILE.json`** on `run` and `walk`: the run is judged against that graph record -- a node line names one of its nodes,
a node a tour calls by name (the Haro face's names) and never reached is `mentioned`, and the ladder's `owned` is the graph's
node count, `named` the nodes no tour reached.

**The probe's names are its own.** Its first name was `TestoorNodeHit`, which stzlib defines (its node counter,
`base/testoor/stzNodes.ring`): a guard loads the library first, haro.exe keeps a name's first definition, and the probed calls
went to the library's counter -- the Foundry's guards observed nothing in their own process. `TestoorProbeHit` and its
globals are named nowhere in stzlib; a codebase that defined one would shadow the probe the same way.

**Measured on the Foundry** (2026-11-15, a copy of the Foundry; haro.exe of 2026-11-14):

- **the probe**: 8 files, 117 functions, every one probed and the check passed, in 57 s (81 s with other desks' builds
  running): haro graph reads the module that loads the library in 21.6 s and each other module in under 0.3 s, and the
  check reads them again.
- **the claims do not move**: the 9 guards walked on the probed copy and on the plain one give the same verdict on every
  claim, 243 kept and 1 diverged (one guard runs a tool these copies lack: the same in both). 433 s probed and
  445 s plain, every image cold.
- **the ladder**, `--graph` the probe's record: 117 owned -- **114 exemplified, 2 observed, 1 named**. Each guard reached
  51 to 103 of them, its child programs included. Two functions stand on grade 1, reached only by
  the guard that diverged. One stands on grade 0: it is called only to write a
  control character other than a tab, a line feed or a carriage return into a JSON text, and no guard writes one.

### 6.9 The evidence report: `testoor report`

    testoor report LOGBOOK.json --graph GRAPH.json [--impact IMPACT.json ...] [--title T] [--stamp LINE ...] [--out FILE.md]

writes the evidence report (`engine/src/testoor_report.zig`) as one Markdown page a person reads, from a logbook that
`walk --ladder --graph` wrote, the graph it was judged against, and the impact records of the changes named. Its sections
are the parts of business lead offer 1 that are data (stz-business, `board/offers/testoor-evidence-report.md` section 5):

| section | what it holds |
|---|---|
| the stamp | the `--stamp` lines: the commit, the runtime, the judge -- the caller states them, the report holds for them |
| 1. the ladder | every function's grade, counted in all and file by file; a grade the ladder does not carry is not shown, `named` always |
| 2. what no tour ran | the functions at grade 0: how many are **owed** a tour and how many are **capped**, in all and file by file, then each with the functions that call it and which it is |
| 3. run only by a tour that did not keep its claims | the functions at grade 1, each with the tours that ran it and their state |
| 4. the tours | each tour's state, its claims by state, and how many functions it ran |
| 5. what a change reaches | each impact record: the reach the compiler bound, the reach the open functions widen, the tours to walk again, and why every tour is walked again when the graph is not complete |
| 6. where the evidence is thinnest | the functions below exemplified, the most called first, five of them: where a check buys most |
| 7. what the report does not claim | seven lines, the same in every report |

**Owed or capped** (roadmap P4, node-level route coverage, 2026-11-28). A function no tour ran is OWED a tour when the
graph holds every call it makes, as far as they go: a tour can prove it as high as the ladder reaches. It is CAPPED when
it is open, or calls an open function at some depth -- one that dispatches by a name built at run time, or that the
compiler could not finish -- and its row names the open function that caps it: a tour can run it, and no floor above
exemplified holds through it (section 3). One walk finds them all, back from the open functions along the edges into them
(`G.cappedBy`); a test checks it names a function capped exactly when `openCause` does, function by function. The owner of
each is its file, so the counts are given file by file. A file's own statements are no function here, nor in the
ladder's `owned` nor in the recall's: every tour that loads the file runs them, and no probe observes them. Goldens
`haro/report/E1` (two owed) and `E2` (one owed, four capped by one open function, a file's own statements left out).

**Measured on stzlib's library** (2026-11-28: the walk of 6.10 again, with `--ladder`, against the unit's record; the
report in 6 seconds, 48,715 lines): no tour ran 47,070 of the 48,998 functions and methods, the 47 tours walking three
topics; 24,814 are owed a tour and 22,256 capped -- 342 open, 21,914 calling one of 185 open functions at some depth. Two
open methods cap 14,399 of them, `stkPointer.ValidatePointer` 9,535 and `stkPointer.Write` 4,864: each calls a method of
`stkMemory` that no file of the library defines (`GetBufferInfo`, `GetBufferById`). A call by a method name reaches every
method of that name, which is how one open method caps so many.

The report adds no figure the logbook, the graph and the impact records do not hold, except counts of what they list.
Callers are DIRECT callers: a count of every function that depends on one at any depth is a walk of the graph per function,
and on a library-sized graph (48,939 nodes) that is not a report's cost. The reading for a person -- one page on what is
proven and what is not -- is the business desk's to shape (offer section 8); section 6 is the list it is read from.

**Measured on the Foundry** (2026-11-15, the same copy and runtime as 6.8): probe 101 s, the walk 351 s, two impact
records, and the report in 62 to 71 ms -- 79 lines. Its figures: 117 functions, 114 exemplified, 2 observed, 1
named, the one no tour ran called only by the JSON writer; a change to one Foundry function reaches 39 functions by calls
the compiler bound, and every guard is walked again because the unit's graph is not complete, which the report says with
its reason (the library's: 12 functions haro.exe could not finish, 185 functions calling a method by a name no method carries, 160
dispatching by a name built at run time). The same change read from one guard's unit reached 22, and from the files read one by one, 4:
the record's edges come from the whole folder's unit for that reason (6.8).

### 6.10 The graph's recall, measured by a walk: `testoor recall`

    testoor recall LOGBOOK.json --graph GRAPH.json [--out FILE.json]

`impact` (6.7) selects the tours a change obliges you to walk again from the graph alone. The **bound selection** is the tours
a name of which names a node the change reaches through its callers; a graph that is not complete selects every tour on top
of it. Whether the bound selection alone would be safe is a question about the graph's edges, and one walk of a probed copy
(6.8) answers it for every function at once: a tour that RAN a function is a tour a change to that function can affect, so a
change to it must select the tour. `testoor recall` reads the logbook of that walk (`walk --graph`, its tours' `observed`
nodes) and the graph it was judged against, reads each tour's names from its file where the logbook names it (from the
current folder), and writes the recall record (`engine/src/testoor_recall.zig`):

| key | holds |
|---|---|
| `complete`, `why` | the graph's own: when it is not complete, `impact` selects every tour whatever this record says |
| `pairs` | `ran`: (tour, function) pairs the walk ran, over functions the graph owns; `bound`: those whose function the tour's names reach; `missed`: the rest |
| `functions` | `owned`: the graph's nodes; `ran`: functions some tour ran; `missed`: functions some tour ran beyond its names' reach |
| `unowned` | ids the logbook names that the graph does not hold: left out of every count |
| `entries` | every **entry** -- a missed function none of whose callers in the graph the tour ran, so the run went into it by a call the graph does not hold -- with `callers` (how many functions the graph says call it: 0 is a constructor, an operator, a name built at run time) and `tours` (of how many tours it is an entry), the most shared first |
| `tours` | each tour: `file`, `ran`, `bound`, `open_ran` (the open functions it ran: each calls by a name the graph cannot see, so may have made the call), `entries` and `missed` (ids, in the logbook's order) |

**Reach, function by function.** A tour's names reach every node one of its names names (a node's `name`; an id an edge
names and no node holds, by itself), and every file's own statements, which a tour runs by loading the unit (6.7); then
every node those call, and so on. A change to a node selects the tour exactly when the node is among them, since `impact`
closes a change over its callers and selects a tour one of whose names names one of them, or every tour when one of them is
a file's own statements: the module's test checks the two agree, node by node, over a graph with a cycle, a name two
classes share, an edge to an id that is no node, a fold, and a file's own statements calling a function that calls another.

A missed function that is no entry has a missed caller the tour ran, so a change to it is missed through the entry above it.
The record does not say which call reached an entry: the probe writes each function's first hit in a process, not its caller.

**Measured on stzlib's library, 2026-11-27** (main 2de2bf0e4; the 733 files `stzBase.ring` loads, probed as one copy:
48,927 functions and methods, 72 named and not probed; 47 narrated tours of the string, list and table topics; haro v0.78).
The probe changed no result: the probed and the unprobed walks agree tour by tour, 2,872 claims kept, 38 diverged and 307
unreached on both. The tours ran 1,928 functions in 9,664 (tour, function) pairs; their names reach 6,170 of the pairs and
3,494 lie beyond them, entered at 380 functions. Of those 3,494:

| beyond the names because | pairs |
|---|---|
| the function is below the library's own statements, which every tour runs by loading the library; the probe's record holds no node for a file's own statements (6.8) | 2,120 |
| it is a constructor or an operator: haro graph prints no call for `new Box(3)` or `oBox + 2` | 325 |
| it is below a constructor or an operator the tour ran | 214 |
| it runs through a call the graph does not hold (a name built at run time, a call by a method name no edge carries) | 835 |

Three mutants, each walked over a fresh copy of the library and set beside the unprobed walk: every tour whose result moved
had run the mutated function, 38 of 38, and `impact`, whose graph declares itself not complete, selects all of them. The
names alone select 7 of the 38:

| mutant | tours that ran it | tours whose result moved | of them, within their names' reach |
|---|---|---|---|
| `stzString.init` stores its content with a `~` added | 23 | 20 | 0 |
| `stzString.NumberOfChars` answers one more | 11 | 7 | 7 |
| `FormatString`, which a shown list's strings go through, adds a `!` | 18 | 11 | 0 |

So on this library the graph's own statement is the one that holds: it is not complete, and a change selects every tour.
The record names what the bound selection lacks, edge by edge: a node for each file's own statements, reached by every tour
that loads the file, binds 61 percent of the pairs beyond the names; a call for each `new` and each operator binds 15
percent more. The probe took 137 minutes on this machine (haro graph reads each file before and after it is probed), the
walk 10, the recall 23 seconds.

**With each file's own statements in the record** (6.7, 6.8, the same day), the same walk was judged again against the
record of a unit loading the same 733 files (`testoor graph`, 415 seconds): its 48,998 functions and methods are the
probe's record's, none differing in file, line or openness, and it holds 6 files' own statements besides, with 46 calls.
The names and the files' own statements reach 8,285 of the 9,664 pairs; of the 1,379 beyond, 325 are a constructor or an
operator, 215 are below one, and 839 run through a call the graph does not hold. The third mutant's 11 tours are within the
reach now, so the bound selection holds 18 of the 38 tours the mutants moved; the first mutant's 20 wait on a call for each
`new`. The price is the reach of a file's own statements: 6,292 of the 48,998 functions are below one, and a change to any
of them selects every tour.

### 6.11 Does a tour notice a wrong answer: `testoor mutants` and `testoor mutate` (roadmap P5, TR7)

    testoor mutants LOGBOOK.json --graph GRAPH.json [--root DIR] [--top N] [--max-tours K] [--sites S] [--target ID ...] [--into COPY] [--out PLAN.json]
    testoor mutate PLAN.json [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]

A kept tour that ran a function lifts it to `exemplified` (section 2). The grade says the function ran under a kept tour; it
does not say that any claim depends on what the function answered. Mutation asks that: a chosen `return` is made to answer
another value of the same kind, the tours that ran the function are walked again, and a tour whose verdict changes **kills**
the mutant. A mutant no tour kills, though the run reached it and its value changed, **survives**: the tours run that line and
claim nothing its answer decides. Each survivor is a finding in the court's rule shape (`engine/src/testoor_mutant.zig`).

**One compile for every mutant.** A mutant is a call wrapped around the expression a `return` answers, on its own line:

    return TestoorMutant("7", nCount + 1)

`TestoorMutant`, in `_testoor_mutant.haro` at the copy's root, answers the value unchanged unless the variable
`TESTOOR_MUTANT` names its number. Every mutant of a plan stands in the copy at once, so haro.exe compiles the library's image
once (`haro prefix`), and a mutant costs only the walks of the tours that ran its function. Each file that holds a mutant loads
the mutants' file where the probe's load goes (6.8): a .haro file on a new last line, a file of the older syntax at the start of
its first line. No line moves.

**The other value**, by its kind (`Type()`, measured on haro.exe v0.78):

| the value | the mutant answers |
|---|---|
| a boolean | its negation |
| a number | `1 - x`, of the same kind: an integer or a decimal takes 1, a float takes 1.0f (haro.exe refuses float + integer), tried in that order |
| a text | `""`, or `"~"` when it was `""` |
| a list | `[]`, or `[0]` when it was `[]` |
| anything else (an object, a pointer) | itself: the mutant is **inert** |

The first call of the mutant in a process appends one line, `[testoor mutant K changed KIND]` or `[testoor mutant K inert KIND]`,
to the file `TESTOOR_MUTANT_LOG` names.

**Which returns.** One whose expression is whole on its line: its brackets close there, no text runs past it, no operator or
comma ends it, no keyword follows it, no `;` joins a second statement to it, and the next line of code does not begin with an
operator, a bracket, a comma, a point, `and` or `or`. The older syntax lets an expression run on over lines, so a wrap around
any other return could change what the code means; it is **passed**, and the plan names it with its reason. A line inside a
text or a comment block that runs over lines is no return. A return on the line of its signature is not looked at.

**Which functions.** The graph's functions the walk's tours ran, under at most `--max-tours` tours each (3): weakly walked.
They are taken in the order of most callers in the graph first, then fewest tours, then the id, and at most `--sites` returns
of each (4), until `--top` functions have a mutant (20). A function many others call and few tours run is where a wrong answer
would travel furthest with the least to notice it. **One function a name**: a call by a method's name reaches every method of
that name (haro graph), so every method of a name is counted every caller of the name; the first of them stands for the rest.
On stzlib's library the first twenty were, before this rule, twenty classes' `Content`, with 494 to 547 callers each.
**`--target ID`**, repeated, names the functions to mutate instead: each is taken whatever its number of tours and its name,
`--top` does not apply, and a name no tour ran is listed in the plan's `missing` (the plan writes `only` and `missing` only
then, so a plan of before is written as it was).

**The plan** (`mutants`, to `--out` or the standard output) holds the rule, the count of `candidates`, how many were `looked` at,
left for a name taken (`same_name`), held no return a call can wrap (`no_return`) or could not be read (`unread`); the `targets`
with their callers, tours, returns and mutants; the `mutants`, each with its number `k`, its function, file, line, the expression
it wraps (`text`) and the tours that ran its function; the `passed` returns; and the `tours` a mutant names, with their verdict in
the logbook (the runner's one-line signature: the state, the ending, the first three letters of each claim's state) and their wall
time. With `--into COPY` the calls are written into a copy, which is refused when it is in a git work tree or holds mutants already.
**A copy `testoor probe --into` made is taken in a work tree** (2026-12-03): it holds the probe's file `_testoor_probe.haro` at
its root, and probe refuses to rewrite a folder of a work tree where it stands, so every file of such a copy was written by
Testoor. The usual flow is then one folder from end to end: `testoor probe SRC --into COPY`, a walk of COPY with `--graph`,
`testoor mutants RUN.json --graph GRAPH.json --root COPY --into COPY`, and `testoor mutate PLAN.json` from where the walk ran --
a reader's working folder that is itself a clone, as the Testoor book's is, works as it stands.

**The walk** (`mutate`, run from the folder the logbook named the tours from, inside the copy). Each tour of the plan is walked
once with no mutant on, its **baseline**: a tour whose verdict is not the logbook's is **unsteady**, and judges no mutant. Then
each mutant is walked by the steady tours that ran its function, fastest in the logbook first and then by name, until one
tour's verdict changes. The order is the plan's, never the present run's clock, so two runs of one plan name the same tour
for each kill: ordered by the baselines, 10 of stzlib's 39 kills named another first tour from one run to the next. Each walk
is held to three times its tour's baseline and half a minute, both until its first output and after it (6.5), since the image
was compiled before the baselines and its load is in each of them: a mutant of
`StzLeft`, held only after the first output, ran one tour 144 s before it printed, against a baseline of 0.9 s. A mutant's
state:

| state | when |
|---|---|
| `killed` | a steady tour's verdict changed: a claim's state, the tour's own state, or its ending (broke, hung); the record names the tour and both verdicts |
| `survived` | the run reached it and changed its value, and no steady tour's verdict changed |
| `inert` | the run reached it, and its value was of no kind it changes |
| `unreached` | no walk reached the line, though each tour ran the function |
| `unjudged` | no tour that ran its function is steady, or haro.exe named `TestoorMutant` in an error: the failure is the mutant's own, not the code's |

**The record** (`"testoor":"mutation"`) holds the baseline of each tour (`steady`, `was`, `now`, `wall_ms`), the `counts` by
state, each mutant with its state, and the `findings`: one for each survivor,
`{"rule":"testoor-mutant-survived","subject":FUNCTION,"where":"FILE:LINE","severity":"warning","message":...}`, the shape
`stzRuleReport.Ingest()` reads. Golden `haro/mutate/M1_five_returns` is a planted codebase walked on haro.exe v0.78: the plan, the
rewritten source, the mutants' file and the record of its five mutants, one in each state but `unjudged`.

**Measured on stzlib's library**, 2026-11-29, haro.exe v0.78, over the walk of the 47 tours of 6.10 with `--top 40`. Of 1,638
functions the tours ran under at most three tours, 53 were looked at: 37 left for a name taken before them, 13 with no return
a call can wrap, none passed. That made 49 mutants in 40 functions, walked by 30 tours, all 30 steady: **39 killed, 2
survived**, 1 inert (`StzCharQ`, an object), 7 unreached, 0 unjudged. Of the 39 kills, 29 changed a claim's state and 10
made the tour break or hang. A run costs a copy of the library (3 s), one compile of its image (41 to 50 s) and 78 to 82 s
of walks; two runs wrote the same record but for the baselines' wall times. The two findings: `StzRight`
(`base/common/stzPrimitives.haro`, 151 callers in the graph, run by one tour) answered another text, and
`stzStringText.Chars` (34 callers, one tour) another list, and no claim of either tour changed.
Both were killed the same day: `base/test/string/stzPrimitives_slices_narrated.haro` holds what the four slices and `Chars`
answer, and a plan aimed with `--target` at the five functions killed 5 of their 6 mutants (the sixth a return no input
takes). Writing it found the slices refusing a number they were written to widen: their parameter was lettered a text,
and `"" + x` is refused; it is lettered x and widened with `String()` now.

**The next step** (decided 2026-12-03, when the Testoor book's chapter 31 named it): the mutation record read beside the
grades of a walk, in `testoor report`: a function whose mutant survived named beside its grade 2, `exemplified`, since that
grade says a kept tour ran it and the survivor says no claim of that tour told its answer from another.

### 6.12 Three ways of one operation must agree: `testoor excursions` (roadmap P5, TR5)

    testoor excursions GRAPH.json [--root DIR] [--class C ...] [--domain CLASS=NAME ...] [--load PATH ...] [--tour FILE.haro] [--out FILE.json]

A class offers one operation three ways: `Sort` changes the object in place, `Sorted` answers the changed value and leaves
the object as it was, and `SortQ` changes it and answers the object, so a call can be chained. The three must agree, and
their agreement needs no expected value written by hand: **the relation is the oracle**. An excursion is a tour of such
relations, written from the graph (`engine/src/testoor_excursion.zig`).

**Which triples.** A method `Verb` of a class that also defines `VerbQ` and a past form of it -- `Verb` + `ed`, + `d`, the last
consonant doubled + `ed` (`Trimmed`), or `y` turned to `ied` (`Copied`) -- all three in the same class, names compared without
case. A triple is **walked** when its three methods take no parameter, it is not **of chance** (a name holding `random` or
`shuffle`: its answer changes from call to call, so no two ways of it can agree) and its class has a **domain** of inputs. The
parameters are read at each method's definition line, from the source under `--root`, since the graph does not carry them.
Every triple not walked is in the record with its reason.

**The domains**, built in and chosen by the class's name: texts in several scripts for `stzString` and its family; lists for
`stzList` and the list tools; lists of lists, of pairs, of numbers and of texts for those classes; numbers for `stzNumber`.
`--domain CLASS=NAME` gives any class one of them by its name (`texts`, `lists`, `lists of lists`, `lists of pairs`, `lists
of numbers`, `lists of texts`, `numbers`).

**The tour** (`--tour`) holds a stop for each triple walked and, for each input of its domain, three claims:

| claim | holds when |
|---|---|
| `C.Verb in place holds what Verbed answers, on input K` | an object that ran `Verb` holds what `Verbed` answers for the same input |
| `C.Verbed leaves its object as it was, on input K` | after `Verbed`, its object holds what a fresh object of the same input holds -- so what a constructor does to its input is not counted against the method |
| `C.VerbQ answers the object Verb leaves, on input K` | `VerbQ`'s answer holds what `Verb` left |

Values are compared as the library writes them (`@@`), so a text and a list compare alike. Each input's three claims stand
in a `try`; a raise is a claim of its own, its text built at run time (6.2), so it is counted only when it happens. The tour
loads `--load` in order (by default `../../stzBase.ring` and `../_narrated.haro`, for a tour in a folder of `base/test`). Write
it again from the graph rather than by hand.

**One input at a time, for `testoor property`** (2026-12-03). `--input NAME` writes a tour that reads its one input with
`TestoorInput(NAME)` (the input file of 4.7) and walks every triple that takes no parameter and is not of chance on it,
whatever its class's domain: the record names the domain `the input NAME`, one input. The tour opens one scenario a
triple, holds the three claims without an input's number, closes no scenario and prints no summary, since `testoor
property TOUR --domain "NAME ..."` runs it once for each input and its record counts them. `--show FUNC` names the
function that writes a value as text for the claims to compare, in place of the library's `@@`: a program that loads
nothing of the library names `TestoorShown`, from the same input file, which writes a value as JSON. So a class that is
no part of the library has its three ways checked on hundreds of inputs that Testoor makes, and its failure shrunk as
4.3 shrinks one. Golden X1 is unchanged; the core's test of the form is "a tour walked once per input".

**The record** (`"testoor":"excursions"`): the classes holding a triple, how many were walked and their claims, the count of
those not walked by reason (`with_parameters`, `of_chance`, `no_domain`, `unread`), and each triple with its class, its three
names, file, lines, parameters, and either its domain and inputs or why it was not walked. Golden
`haro/excursions/X1_planted_triples` is a planted codebase: two triples walked, one with a parameter, one of chance and a
class no domain was given.

**Measured on stzlib's library**, 2026-11-29, haro.exe v0.78, from the graph of 6.10: **139 triples in 40 classes**; 77
walked, 1,515 claims, in 2.4 s; 40 take parameters, 5 are of chance, 17 are of classes with no domain. **65 of the 77 hold
every relation on every input.** 12 do not, and the tour names each, its input and both values (`base/test/excursions/`,
with `FINDINGS.md`): two are refusals by design -- `stzListOfLists.Flatten` and `Merge` refuse to work in place and name
`Flattened` and `Merged` -- and ten are the library's to settle: `Stringify`, two `Classify`, `Unzip`, `Index`, `Adjust` and
`Justify` leave their object as it was while their past form answers a changed value; `stzStringCharList.Uppercase` splits
`ß` into two items where `Uppercased` keeps `SS` in one; `stzList.Objectify` breaks a letter of haro.exe; and
`stzListOfLists.Pairify` raises on a variable never set. The first walk found two faults of its own and both are
repaired: `stzStringList` takes a list of texts, and the lists of lists, pairs and numbers hold no empty list, which their
constructors refuse; and the Haro face read a caught error's text, printed under a failed claim, as the tour's own break
(the face now leaves the helper's `expected:` and `got:` lines out of its endings; golden `haro/judge/H7`).

**The next step** (decided 2026-12-03, when the Testoor book's chapter 32 named it): the tour of the library's own triples
written with `--input` and run by `testoor property` on inputs the core makes, as the book runs the tour of its class
`PriceList` on 200 lists, where the library's tour runs today on the 3 to 8 inputs of each class's domain.

**The differential across a knob's options** the roadmap names with TR5 has no subject in the library's own code: an
`<R:ALGO>` tag stands only in documents and in the strings of the refinable code's tests. It is P6's knob-space excursion,
over a refinable code.

### 6.13 A claim a person settles: the registry of perceptions (roadmap P5, TR6)

    testoor walk FOLDER ... --perceptions REGISTRY.json          (and testoor run MANIFEST ... --perceptions REGISTRY.json)
    testoor perceptions REGISTRY.json [--today YYYY-MM-DD] [--out FILE.json]
    testoor perceive REGISTRY.json ID --verdict yes|no|unperceived [--by NAME --said WORDS] [--date D] [--sense S] [--artefact PATH] [--act A] [--due D]

A counter measures delivery, and a defect a person hears or sees is a delivery that succeeded and was wrong
(`CENTRAL-PERCEPTGATE-01`). Protocol 1 gave such a claim its state, `unperceived`, neither a pass nor a failure; this section
gives the state a source (`engine/src/testoor_perception.zig`).

**In a tour.** `ThenPerceived("the formant voice is singing", "sound.formant-voice-sings")` (the narration helper,
`base/test/_narrated.haro`) is a claim of kind `perceives`, read like a `Then` (6.2). It prints
`  THEN  <claim>  [testoor perceive ID]` and the run does not judge it: the registry does.

**The registry** is a JSON file, one entry a line (`{"testoor":"perceptions","protocol":3,"entries":[...]}`). An entry:
`id`; `sense` (hearing, sight, ...); `artefact`, the one thing to perceive, by a path a person can open; `act`, the one thing
asked of them; `due`, the date it is owed a perception by; `verdict`, `yes`, `no` or `unperceived`; and for a verdict, `by`
(who perceived it), `date` and `said`, their words. It generalises the declared verdict the sound plane kept for its voices
(`StzSoundSingingVerdict()`: `:verdict`, `:by`, `:date`, `:said`). The library's own is `base/perceptions.json`.

**The judge**, given `--perceptions`, reads a line marked `[testoor perceive ID]`:

| the registry's entry ID | the claim |
|---|---|
| `yes` | **kept**, and the logbook's claim carries `"perceive":{"id","by","date","said"}` |
| `no` | **diverged**, with the same record of who said so |
| `unperceived`, or no entry, or no registry given | **unperceived** -- a state, not a failure: the runner still exits 0 |

A tour's counts write `"unperceived":N` when N is more than 0, and the prose says `N unperceived`; a logbook with none is
written as it was. A tour whose worst claim is unperceived is `unperceived`.

**The court** (`testoor perceptions`, the date read from the clock unless `--today` names one) counts the entries by verdict
and writes a finding in the rule shape for each entry still `unperceived` after its `due` date
(`testoor-unperceived-past-due`) and for each `yes` or `no` that names no person or no words (`testoor-perception-unsigned`).

**Recording one** (`testoor perceive`): a person's verdict, written into the registry in their words. A `yes` or `no` without
`--by` and `--said` is refused; an id the registry does not hold is added only with its `--artefact`; the date is the clock's
unless `--date` names one. A registry not there yet is begun.

**Measured 2026-11-29**: the library's registry (`base/perceptions.json`) holds the sound plane's three verdicts --
SAPI's voice sounds human (yes), its retuned voice sings (yes), the formant voice sings (unperceived, due 2026-12-31) --
and `base/test/sound/sound_voices_perceived_narrated.haro`, walked with it, reads 2 kept, each naming the Principal and
their words, and 1 unperceived: the tour is `unperceived` and the runner exits 0. The court finds nothing until the due
date passes, and one finding after it.

Goldens: `haro/judge/H5_a_person_settles_a_claim` (one claim the run kept, and three the registry settles -- yes, no and not
yet), `haro/judge/H6_unperceived_is_no_failure` (a kept claim and an unperceived one: the tour is unperceived) and
`haro/reader/R3_perceived` (the reader takes a literal `ThenPerceived` as a claim and leaves a built one to the judge).

**The next step** (decided 2026-12-03, when the Testoor book's chapter 35 named it): a verdict kept with the SHA-256 of the
artefact the person perceived, written by `testoor perceive` when the artefact is a file, and the judge reading a `yes` or
a `no` whose file has changed since as `unperceived`: a person heard those bytes, not the new ones, as grade 5 keeps a proof
with the exact bytes it proves (TESTOOR_EVIDENCE_LADDER.md V5).

### 6.14 What a platform inherits: `testoor inherit` and `testoor inherited` (roadmap P5, TR8)

    testoor inherit FOLDER --subject ENTRY --into COPY [--suffix S] [--library NAME]
    testoor walk COPY ... --json > SUBJECT.json
    testoor inherited LIBRARY.json SUBJECT.json [--out FILE.json]

A platform built on the library -- a binding of its names in another runtime, a fork, a release pinned to an older commit
-- inherits the library's promises, and should keep the claims the library keeps (`engine/src/testoor_inherit.zig`).

**The copy** (`inherit`): every file under FOLDER copied into COPY, a fresh folder; in each tour (a file ending with
`--suffix`, `_narrated.haro` by default) every `load` of a file named `--library` (`stzBase.ring`), in any folder, made a load
of ENTRY by its path from the tour's place in the copy. Every other line is kept, line ends with it; a load in a comment is no
load. A tour with no load of the library is copied and named: nothing in it is the library's to inherit. A tour's helpers
that stand outside FOLDER are the caller's to place.

**The comparison** (`inherited`): the library's logbook and the subject's, each tour found by its path below its logbook's
`root`, each claim by its stop and its text (the n-th claim of one text matched with the n-th). A claim is

| kind | the library | the subject |
|---|---|---|
| `held` | kept | kept |
| `broken` | kept | not kept: a promise inherited and not kept, and a finding (`testoor-inherited-broken`) |
| `gained` | not kept | kept |
| `same` | not kept | not kept, in the same state |
| `moved` | not kept | not kept, in another state |
| `missing` | any | not in the subject's logbook |

The record (`"testoor":"inherited"`) holds the counts, the tours the subject's logbook does not hold, the tours whose ending
differs, every claim that is not held, and the findings. Golden `haro/inherit/N1_a_platform_pinned_back`: a rewritten tour,
and three tours compared, one kind of each but `same` and `moved`.

**Measured 2026-11-29** on haro.exe v0.78: the 7 `.haro` tours of `base/test/string` keep their 231 claims on today's
library; inherited by the library as it stood at 2de2bf0e4, **90 are held and 141 broken**, in three tours whose ending
changed and four that diverged. Each broken one is a fix made since: `IsCurrencySymbol` was a stub that answered 0 (16),
`StzRight` refused a number (4), and two tours' methods were not there yet (76).

### 6.15 A refinement kept on evidence: `StzRefineVerified` (roadmap P6)

    oV = StzRefineVerified(tSourceOrRefinableCode, vTours, tRehearsalPath)
    oV.WalkFor(tTour, [ "vat" ])   oV.Tier("vat", 3)   oV.As("llm").Refine("vat").To("0.21")
    oV.Timeline()   oV.Excursion("vat")   oV.RefinePolicy("trusted_unjudged", "refused", "trusted")

A refinable code (`base/refine/stzRefinableCode.ring`) admits a change through five stages -- the point exists, the
value keeps its bounds or options, governance, the origin's trust, the derivation rules. Admission is not proof: nothing
runs the program after the change. `stzVerifiedRefinement` (`base/refine/stzVerifiedRefinement.haro`) walks the tours
against the state the change would produce and keeps the change only on their evidence; otherwise it reverts it and
refuses it at a sixth stage, **evidence**, saying why.

**The walk.** The post-change code, its tags resolved, is written to the rehearsal path and installed beside each tour as
its subject (`SubjectAs`, `_subject.haro` by default; protocol 1.1), and the tours are walked by the traveller with a fixed
seed. A `.haro` tour that prints protocol lines is read through a face the file registers when none owns `.haro`.

**The cascade chooses the tours.** A tour declared with `WalkFor(tour, points)` walks only for a change that reaches one of
its points -- the point changed, or a point its cascade names (`Cascade(point)`'s `alsoTouches`); a tour given to the
constructor walks for every change.

**The evidence floor**, by the proposal's posture and the point's risk tier (`Tier(point, n)`):

| the evidence | refuses |
|---|---|
| a tour did not finish, or a claim diverged | every posture |
| no tour walks the point, or a claim is unjudged or unreached | a posture below `:trusted` (`:external`, `:sandboxed`, `:llm`) on a point whose tier reaches the policy's `llm_kept_from_tier` (2) |
| a claim is unjudged | `:trusted` too, when the policy's `trusted_unjudged` is `refused` (it is `allowed`) |

**The policy is itself refinable** (`Policy()`, `RefinePolicy(name, value, posture)`): its two knobs are refinement points
behind a trust floor of `:trusted`, so an `:llm` cannot lower the floor it is held to.

**The timeline carries the evidence.** Each admitted step keeps its point, value, posture and tier, the tours walked, the
claims by state, the seed and the file its logbook was written to (`<rehearsal>.evidence-<n>.json`), so the step can be
walked again (`Timeline()`, `LastEvidence()`); `Revert()` undoes the step and its evidence.

**The knob-space excursion** (`Excursion(point)`): a bounded parameter's two bounds and a value a tenth of its range beyond
each -- the gate must refuse both of the latter at its constraint stage (`beyond_refused`) -- and an ALGO point's options,
which are alternative implementations of one specification: the same tours walked on each must answer alike, and an
option whose claims differ from the first option's is named (`differs`). Every admitted proposal is undone, so the
excursion leaves the code as it found it. This is the differential across a knob's options the roadmap named with TR5.

**Measured 2026-11-29** by guard `base/test/testoor/testoor_refine_p6_narrated.haro`, 35 assertions on haro.exe v0.78: a
planted pricing program in `.haro` with `vat` (bounded 0 to 0.9, tier 3) and `sort` (three options, tier 1), and three
tours. A `:trusted` 0.22 is admitted on two tours of three, one claim unjudged; an `:llm` 0.21 is refused for that claim; a
diverging 0.50 is refused; 0.95 is refused at the constraint stage with no tour walked; an `:llm` cannot change the policy,
a `:trusted` one can, and then the same claim refuses `:trusted` too; the timeline holds one step with seed 5, 4 claims
kept and its logbook; the `vat` excursion refuses both values beyond a bound and the upper bound by evidence, and the `sort`
excursion names `reversed` as the option whose tours answer otherwise.

### 6.16 The intelligence layer proposes: explain, incidents, map, invariants, bind, draft (roadmap P7)

    testoor explain LOGBOOK.json --graph GRAPH.json [--root DIR] [--repo DIR] [--top N] [--out FILE.json]
    testoor incidents STORE.jsonl [--add LOGBOOK.json [--at STAMP]] [--out FILE.json]
    testoor map LOGBOOK.json --graph GRAPH.json [--title T] [--out FILE.svg]
    testoor invariants GRAPH.json --rules RULES.json [--root DIR] [--class C ...] [--domain CLASS=NAME ...] [--load PATH ...] [--tour FILE.haro] [--out FILE.json]
    testoor bind GRAPH.json "SENTENCE" [--top N] [--out FILE.json] | --confirm ID --by NAME --store FILE.jsonl
    testoor draft GRAPH.json --node ID [--root DIR] [--load ENTRY] [--domain CLASS=NAME] [--out FILE.haro]

**Every command here proposes, and none changes a verdict without a run**: none writes a logbook, each record says it
proposes, and only a walk judges (`engine/src/testoor_explain.zig`, `testoor_propose.zig`, `testoor_excursion.zig`).

- **explain** -- for each tour with a claim diverged or unreached: its red claims, the line that walks it again with its
  seed, and its suspects: the functions its source names and the walk ran, fewest callers first, each with the first
  paragraph of its doc comment (the promise) and the last commit to its file (`git log -1` from `--repo`).
- **incidents** -- `--add` keeps a run's claims as one line of a store, each tour by its path below its run's root; read
  back, each tour's runs, red runs, last red run, claims whose state changed between runs (unsteady) and stops red in two
  runs or more (fragile), in the order of risk (twice the red runs, plus the unsteady claims): the order to walk first.
- **map** -- the graph's files as cells of an SVG, coloured by the worst state of the tours that ran their functions and
  shaded by the share of them run; each cell's title names the file and its figures. A picture is for a person: it is an
  artefact to perceive, not a verdict.
- **invariants** -- a rule declared on a kind of method, a name's prefix at a word's boundary with no parameter (a name
  ending in `Q` answers an object by the library's convention and is left out), claimed of each method it reaches on each
  input of its class's domain (the domains of 6.12, with single characters for `stzStringChar` and `stzChar`), as a tour.
- **bind** -- the nodes whose names share the words of a promise written in words, the most shared first: a lexical
  proposal. `--confirm ID --by NAME --store FILE` records a person's binding; no binding is recorded without a name.
- **draft** -- six lines for a node: the load, a stop, the promise of its doc comment, a call, the answer printed, and the
  line where a person writes the claim. With `--load FILE.haro`, the six lines are plain Haro (`print`, and `String()` for the answer),
  for a program that loads nothing else (2026-12-10). Read by the reader and walked once, it is `unjudged`: it holds no claim until a
  person writes one, and it goes where `--out` says, never into a suite.

**Measured 2026-11-29** on stzlib, haro.exe v0.78, the graph of 6.10: today's string tours walked in the probed copy of the
library at 2de2bf0e4 are red in 6 tours, 137 claims; `explain` names 33 suspects, and for the currency tour its first is
`stzString.IsCurrencySymbol`, one caller, whose promise there reads "Answers FALSE today: the currency symbol check is a
stub", and whose last change is the commit that answered it. Six runs of the session kept as incidents give 62 tours, 20
red in some run, and 12 fragile stops -- the 12 triples of 6.12 red in both of its walks. The map of the 47 tours' walk
draws 635 files, 105 of them run by some tour. Two invariants (`base/test/excursions/invariants.json`: a predicate answers
yes or no; a count answers a whole number) reach 4,665 methods and walk 849: 6,039 claims kept and 138 diverged in 10 s, 12
methods breaking one and 23 raising, listed in `base/test/excursions/FINDINGS.md`. `bind` proposes 5 of 49,005 nodes for a
sentence in 274 ms, `stzString.IsCurrencySymbol` among them, and `draft` writes its six lines, walked once as `unjudged`.

### 6.17 Every schedule of the weather, to a depth: `testoor exhaust` (evidence ladder V3, grade 4)

    testoor exhaust TOUR.haro --picks N [--depth K] [--seed S] [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]

A weather declared without a tick (`Weather(:child_killed, [ "a" ])`) has its tick picked by the seed, 1 to 6
(`engine/src/testoor_clock.zig`). One walk tries the one schedule its seed picks, so a race between two kills is found only
by a seed that makes them meet. **The world takes its picks from `TESTOOR_SCHEDULE`** ("3,1") while that variable names
ticks, and the seed's after; a tick the tour names is the tour's. A tour knows nothing of it and prints the tick it was
given, `[testoor weather child_killed@3]`, as always.

`exhaust` walks the tour once for every schedule of `--picks` picks in `[1..K]^N` (`--depth`, 6 by default, at most 4,096
schedules; beyond is refused, never sampled), the first pick varying slowest, and writes the **exhaustion record** (it exits 1 when a schedule was not kept, 0 when every one was; since 2026-12-02, when
the Testoor book's Part VI found it exiting 0 on a refutation)
(`engine/src/testoor_exhaust.zig`): `of` (K^N), `tried`, `kept`, **`grade` 4 only when every schedule of the bound was walked
and kept**, else null; the `first_counterexample` in order, which is the smallest; and each schedule not kept with its state
and verdict. Grade 4 holds **inside the bound**: N picks, ticks up to K, the seed `--seed`.

**Measured 2026-11-29** on haro.exe v0.78 with Testoor's engine rebuilt from stzlib 69474e187: a planted supervisor that
restarts one child a tick, two kills at picked ticks (`base/test/testoor/_weather/race_narrated.haro`). Seeds 5 and 42 pass
and seed 7 fails. Exhausted to depth 6: **30 of 36 schedules kept**, the six where the kills meet refuted, `[1, 1]` the first,
in 18 s. The same tour with a supervisor that restarts every child it sees killed (`race_fixed_narrated.haro`): **36 of 36,
grade 4.** Finite domains were already tried whole by property tours (section 4.6).

### 6.18 The tests of a declared language: `testoor cases` (TESTOOR_ON_HARO.md, rungs 1 and 2)

    testoor cases FILE.json [--haro PATH] [--twin PATH] [--courts DIR] [--language L] [--timeout MS]
    testoor walk ROOT --cases [--haro PATH] [--twin PATH] [--json | --prose] [--seed N]

Ruled by the Principal on 2026-12-02: "Yes, re-ground Testoor on Haro, start rungs 1 and 2". A language declared in Haro is
tested by sentences, each with the verdict its court must give. Haro keeps them as **case files**, read here unchanged
(`engine/src/testoor_cases.zig`): each case is a **stop**, and each thing it states is a **claim**.

| what a case states | the claim, judged as Haro's own guard judges it (`spike/haro_forge.py`, ledger_stage) |
|---|---|
| `first` | the first line of the output holds the fragment |
| `refused` | the first line is not `ok` |
| `counts` | an accepted sentence's `count KIND N` line gives N; a refused sentence counts nothing |
| `contains`, `lacks` | the whole output holds, or does not hold, each fragment |
| `diagnose` | **the refusal by its name**: the first diagnostic of the court's machine form has the code, the cites in their order, and the severity when stated |
| `record` | a refused refinement's record, the second line: its code, every cite stated, and its six parts, the shape that Haro's contract names C2 (`code`, `severity`, `message`, `span` with a whole line, `cites`, `language`; no bare boolean or null). The claim's line says "in a record with its six parts" |
| `revert` | the inverse of an admitted refinement restores the sentence byte for byte |

**Rung 2, a refusal by its name.** A claim on a refusal reads `refused as NO_HOLDER, citing rule:NO_HOLDER, article:5`,
judged from the court's machine form, never from the words of its message: a court that changes its wording keeps its
claims, and one that changes the refusal fails them.

**Designed: one verdict across systems** (decided 2026-12-03, when the Testoor book's chapter 40 named it). The same case
files walked on Haro's builds for two operating systems, Windows and Linux, each with its checked build, and the two
records compared claim by claim: a case whose verdict differs from one system to the other is a finding, as a case whose
two builds print different bytes is one now.

**Under a claim that failed** (2026-12-03, for the Testoor book's chapter 39): `testoor cases` prints what was expected
and what the court gave, as the `expected:` and `got:` lines the judge keeps on the claim and `--values` shows (6.20): for a
refusal by its name, the code and cites of the court's first diagnostic, `got:      RATIONALE, citing article:1`, or `no
diagnostic`; for a first line, the line; for a count, the count given. A claim that holds prints nothing more.

**A case runs as Haro's guard runs it**: from the folder that holds the courts, with `HARO_NOCACHE=1`, standard output
only; `meta` is `haro haro.haro ARGS`; `refine` and `audit` work on a copy of the sentence in a fresh folder, removed when the case is judged, shared by the
steps of a `sequence`, its path written `<copy>` in the output; every other verb is `haro COURT VERB ARGS`. **Testoor
writes nothing in the language's folder.** With `--twin` (Haro's checked build) every case states one more claim: the
two runtimes print the same bytes.

**The language is read, never guessed**: `--language`; else the `DEFINE LANGUAGE name` of the declaration that the file's
`meta` case names; else the most common extension of its sentences that has a court beside it. A case's own `court`
wins. The courts stand by default in the folder above the case file's (Haro's layout, `spike/vNN/court_cases.json`). The
first stop names the language and claims its court is there.

`testoor cases` prints Testoor's protocol lines (section 3 of protocol 1): it is a self-describing tour, and
`testoor walk ROOT --cases` finds every `court_cases.json` under ROOT and runs each through this same program, so one
logbook judges all of a language family's tests.

**Measured 2026-12-02** on haro `31ffd05` (its tree read only, identical before and after the run), both runtimes: the 10
case files of Haro's forge guard (languages ledger, bank, clinic, z twice, notice, grants, medium, panel, door), **134
cases, 483 claims, all kept, 10 tours kept, in 53 s**, each case claiming besides that the two runtimes print the same
bytes. A refusal's name changed in a copy (`NO_HOLDER` to `NO_OWNER`) fails its claim; nothing else moves. Haro's case
files of other shapes (`a_cases.json`, `forms_cases.json`, `narration_cases.json`, `multi_cases.json`, and v0.81's
`cases/` folders judged by `court.py`) are not read yet.

**What `refused` asks (2026-12-10).** The claim "the sentence is refused" holds when the court's first line is no
acceptance: it begins neither with `ok` nor, for a refinement, with `admitted:`. Haro's guard asks only that the line
not begin with `ok` (`haro_forge.py`), which an accepted refinement satisfies too, so on a refinement its `refused` could
not fail on the one thing it is about. Testoor asks both; on Haro's ten files the 349 claims are unchanged. Found by a
reader of the Testoor book's chapter 41, who asked what the claim looks for; reported to the Haro desk
(TESTOOR-HARO-REFUSEDREFINE-01).

### 6.19 What can make two runs differ: `testoor varies` (TESTOOR_ON_HARO.md, rung 4)

    testoor varies FILE.haro [--haro PATH] [--logbook RUN.json] [--out FILE.json]
    testoor varies --graph GRAPH.json --facts FACTS.json [--logbook RUN.json] [--out FILE.json]

The Principal, 2026-12-02: "Agreed, start rung 4". Testoor's fourth principle is that whatever changes between two runs
is written down. In Haro the checker marks each function that touches the world in its own lines (`haro check --facts`,
`impure`, with the call and the line), and follows no call; Testoor's graph follows them
(`engine/src/testoor_varies.zig`). Together they name every function that can make two runs differ, by what, and through
the shortest chain of calls: `Twice -> Rolled`, `calls Random()`.

**A source and an effect.** A source is read from outside, so two runs can differ: **the clock** (Clock, Date, Time,
EpochTime), **chance** (Random), **a file** (Read, FRead, FOpen), **a person's input** (Input), **another program**
(System), **code loaded while running** (Eval, LoadLib, LoadLibFile). An effect is done to the outside: **prints**,
**writes a file** (Write, FWrite, Remove), **writes a global**. A wording the table does not know is kept as written and
counted as a source.

**Two bounds, each in the record (`bounds`):** the checker's facts give one reason a function, the first met, so a
function whose reason is an effect may read a source they do not list: it is `may_vary`, never "cannot vary". And a
caller of a call by a name built while running (an open node) may vary by a call the graph cannot follow: `open_reach`,
with the chain to the open node.

**The record** (`"testoor":"varies"`): `functions` (the graph's, its files' own statements left out), `vary` (how many
have a source), `by_kind`, and `listed`, each function with its `ways` (kind, source or effect, the checker's reason and
line, the chain), `may_vary` and `open_reach`; `unjoined` names an impure function of the facts with no node in the graph.
**With `--logbook`** (a run made with `--graph` on a probed copy, 6.8), `tours`: for each tour, the functions it ran
(evidence `observed`) that can vary, grouped by kind, beside its seed and its interruptions, then **the check**: what
the tour controls (`controls`) and every kind it reached and does not control (`uncontrolled`, each with its kind, why,
and the functions). The summary line of the tour ends `NOT CONTROLLED: chance (it set no seed); the clock (it set no
clock)`.

**What a tour controls is read from its own lines.** The clock face prints `[testoor clock MODE]` when a tour calls
`ClockTo(:frozen, ...)` or `ClockTo(:stepped, ...)`, and `[testoor seed N]` when it calls `Seed()`, with its own number or
with the runner's. The judge keeps both as the tour's `controls`: `clock` (the mode, or null) and `seed` (1 when the tour
seeded its generators). A seed the runner offers and no `Seed()` uses controls nothing, so the tour's `seed` field alone
does not count. **Chance** is controlled by a seed; **the clock** by a clock `frozen` or `stepped`; **a file, a person's
input, another program and code loaded while running** have no line in Testoor's protocol yet, so a tour that reaches one
is always named, with the reason `nothing in Testoor's protocol sets it yet`.

**Rule 0.** The run's record writes `controls` (`{"clock":"stepped","seed":1}`) only for a tour that reached functions of
a graph (6.8) and printed a control line. A run without `--graph`, or a tour that sets nothing, is written as before, and
the golden logbooks are unchanged byte for byte.

**Measured 2026-12-02** on haro `31ffd05`:
- the Aicha program (`aicha.haro`, aicha `91c45df`, read only, its tree identical before and after), in 0.5 s: **52 of 189
  functions can make two runs differ, 43 by a file, 19 by the clock, 22 by code loaded while running, none by chance**;
  the longest chain is eight calls, `Talk -> Turn -> Answer -> AnswerByModel -> ModelChoice -> ModelLetter -> LoadModel ->
  LoadEngine`, `calls LoadLib()`. **51 are `may_vary`**: their first reason is an effect (38 write a global, 10 print),
  among them `ReadKnowFile` and `ReadAgent`, which read files the facts do not list;
- a module of four functions and three tests, probed and run (`study/haro/varies/`): the test of two dice reached chance
  through `Rolled` and `Twice` and the clock through `Stamped`, and set neither, so both are named; the same dice under
  `Seed(7)` and a stepped clock reached the same functions and is named for nothing; the test of a total reached nothing
  that can vary.

### 6.20 The two results of a claim that diverged: `--values`

    testoor walk FOLDER ... --values          (and testoor run MANIFEST ... --values)

A test written in the library's way prints, under a claim that diverged, the result it expected and the result it got
(`expected: ...`, `got: ...`, the face's `detail` lines of 6.2). The judge keeps them on the claim, always; with
`--values` the record writes them as two keys of the claim, `"expected"` and `"got"`, and the prose prints them under the
claim's line. Without it, nothing changes: a record of before is written as it was, and the goldens that hold such lines
(`judge/02_diverged`, `haro/judge/H7`) are unchanged (Rule 0). A promise keeps its own `want` (6.2) and is not affected.
Built 2026-12-02 for the Testoor book's chapter 14, on the Principal's "push, then go for Part III"; 187 of 187 core tests.

### 6.21 The stored verdicts, judged again: `testoor golden`

    testoor golden DIR

The golden harness (`engine/src/testoor_golden_test.zig`) holds the core to every case under `base/testoor/golden/` each
time its tests run: the same inputs must give the same bytes. `testoor golden` does the same for the judge cases of any
folder, so a person can watch it (`engine/src/testoor_golden.zig`, which the harness now calls too: one judge of a case,
not two). A **case** is a folder that holds `record.json` (what a face read of the tour), `output.txt` (what it printed)
and `meta.json` (how it ended), with the verdict a person checked once, `expected.json` and `expected.txt`; a case of
protocol 2 or 3 may hold `graph.json`, `names.txt` and `perceptions.json`. DIR is one case, or a folder of them, walked in
the order of their names, those whose name begins with `.` or `_` left out.

One line for each case: `SAME     PATH`, or `DIFFERS  PATH  FILE, line N` and the two lines, `stored:` and `now:`, cut
around the first sign where they part when they are long; the paths written with `/` on every system. `expected.txt`, the
account a person reads, is compared first, then `expected.json`. A line for a person
to the standard error, `N case(s): K the same as their stored verdict, M different`. **Exit 1** when a case differs or
cannot be judged, **2** when DIR holds no case. Measured 2026-12-03: the 7 cases of `golden/haro/judge/` and the 14 of
`golden/judge/` the same. Written for the Testoor book's chapter 33, where a reader runs it on a copy of a case: H7, whose
`meta.json` without the face's `detail` rule (the rule that keeps `expected:` and `got:` lines out of the endings) is
judged `BROKE` where the stored verdict says `DIVERGED`, the defect the rule repaired on 2026-11-29 (6.12). A case
stores the face it was read with, and the harness judges it with that face, so a change to the reader's own rules would
pass it unseen: a test of the core holds `testoor_reader.zig`'s Haro face to H7's (2026-12-03), and the reader's face
with its `detail` rule removed fails that test and no other.

**Mistakes put into the judge on purpose, 2026-12-03**: eight, one line each of `engine/src/testoor_verdict.zig`, one at a
time, each walked by `zig build test-testoor` and the file restored after it. **All eight were caught.** Seven failed the
golden cases, from 2 to 74 expected files apart: a diverged claim ranked below a kept one (28 files), a tour killed at its
deadline read as finished (4), a line marked `[fail]` read as kept (18), a claim left after a break read as unjudged (8),
a tour that judged no claim read as kept (2), a verdict marker read in one case only (74), a line `[ok]` not read as kept
(50). The eighth, a program that exits 1 read as finished, failed one test of the core and no golden case: no stored
verdict turns on an exit code of 1 alone, and a case that pins it is owed.

### 6.22 A refinement kept on evidence, on a court made by Haro: `testoor gate` (TESTOOR_ON_HARO.md, rung 6, Testoor's side)

    testoor gate COURT.haro SENTENCE REFINEMENT.rfn --tours FOLDER --graph GRAPH.json --points POINTS.json
                 [--policy SENTENCE --policy-court COURT.haro] [--option VALUE ...] [--seed N] [--suffix S]
                 [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json] [--logbook FILE.json]
    testoor gate --again EVIDENCE.json [--haro PATH]

A court made by Haro admits a refinement through five stages, each a rule of the language's declaration (structural,
constraint, derivation, governance, trust). None of them runs the program that reads the sentence. `testoor gate` is the
sixth stage, **evidence**, played by Testoor on that court: 6.15 builds it on the library's refinable code; this section
builds it on a language declared in Haro, for a program that loads nothing (`engine/src/testoor_gate.zig`, and `gateCmd`
in `testoor_main.zig`).

**In this order.** Everything the gate reads is read before the court is asked, so a file that is missing stops the gate
before anything is written (exit 2).

1. **The rules.** `haro COURT refine SENTENCE REFINEMENT`, from the current folder, as Haro's guard runs a court. A
   first line `admitted: TARGET FROM -> TO [POSTURE] (STAGES passed); inverse in PATH` is an admission: the court has
   written `SENTENCE.refined` and its inverse. Any other first line is a refusal by the rules, named by the `code` of the
   record on the second line: no tour is walked, and the gate exits 1.
2. **The cascade.** The points file lists, for each value by its **seat** (what follows the target's last point, `CEILING`
   in `main.CEILING`, without regard to case), the functions that read it and its **tier**, what a mistake in it costs:
   `{"points":[{"seat":"CEILING","read_by":["Ceiling"],"tier":3}]}`. The cascade is those functions and their callers'
   closure in the program's graph: the `reach` of the impact record (5.1, 6.7) for `changed` = `read_by`. A target whose
   seat the file does not list stops the gate before the court is asked: it cannot tell which functions read the value.
3. **The tours.** Those whose source names a function of the cascade, the impact record's `selected`; a graph that is not
   complete selects every tour, as for any change (ruling 16).
4. **The walk.** Each selected tour is walked once, and is given the refined sentence's absolute path in the variable
   `TESTOOR_SUBJECT`, so that it reads the sentence as the refinement leaves it, and the run's seed in the variable
   `TESTOOR_SEED`. Every walk of the core gives a tour that variable since 2026-12-10, beside `{seed}` in a manifest
   tour's arguments: a Haro tour is started as `haro FILE`, and had no way to read the seed, so a seed kept in a record
   controlled nothing (6.19). A tour that makes random choices seeds itself with it,
   `Seed(Number(SysGet("TESTOOR_SEED")))`; a tour that makes none is the same run whatever the seed. The walk is made against
   the graph, so tours walked in a probed copy (6.8) say which functions they ran; `--logbook` writes the walk's own
   logbook, which `testoor explain` reads (6.16).
5. **The policy**, 6.15's floor on a court's postures (`trusted`, `external`, `sandboxed`, `llm`), the first that applies:

   | the evidence | refuses |
   |---|---|
   | a tour did not run to its end, or a claim diverged | every posture |
   | no tour concerns the value, or a claim is unreached or unjudged | a posture below `trusted`, on a value whose tier reaches the policy's `agent_from_tier` (2) |
   | a claim is unjudged | `trusted` too, when the policy's `trusted_unjudged` is `refused` (it is `allowed`) |

   A claim left to a person's sense (`unperceived`) refuses nothing: a person's verdict is no part of this gate.
6. **Kept or refused.** Kept: the gate writes the record of the refinement to `SENTENCE.evidence.json` (or `--out`) and
   exits 0. Refused at the stage of evidence: it removes what the court wrote and exits 1. **A refused refinement leaves
   the folder as it found it**: a `SENTENCE.refined` and its inverse that an earlier refinement left are set aside while
   the court writes there again, put back on a refusal, and let go when the new refinement is kept.

**The policy is a sentence.** `--policy SENTENCE --policy-court COURT` reads the two settings from what the policy's own
court prints for `check`: a first line `ok`, then `agent_from_tier N` and `trusted_unjudged allowed|refused` among the
lines of its first declaration's seats. A sentence the court does not accept, or one that lacks a seat, is no policy:
the gate refuses to run (exit 2), it never falls back on the default. So a change to the policy is itself a refinement,
judged by that court: a language that puts both points behind a floor of `trusted` refuses an agent that proposes to be
held from a higher tier, at its trust stage. The Testoor book declares such a language in 56 lines
(`examples/evidence_v1.haro`), and Haro's forge makes its court.

**The record** (`"testoor":"gate"`, protocol 3), written one part to a line and one claim to a line, so that a person
reads it too: `verdict` (`kept`, `refused`), `stage` (`rules`, `evidence` or empty),
`why`; `court`, `sentence`, `refinement`; what the refinement states, `target`, `from`, `to`, `author`, `posture`;
`rules` (`admitted`, `stages`, `code`, `words`); and, when the rules admitted, `point` (`seat`, `read_by`, `tier`),
`cascade`, `complete`, `tours` (`folder`, `walked`, `left_out`), `graph`, `points`, `policy` (the two settings, and the
sentence and the court they were read from), `seed`, `counts`, every claim walked with its tour, its stop and its state,
`refined` and `inverse`. It names everything the same walk needs to be made again: `testoor gate --again RECORD` runs
the rules, selects the tours again from the record's graph, points and folder, walks them with the record's seed,
compares each claim with the record's, and says `THE SAME` (exit 0)
or `DIFFERS`, with each claim that is in another state or that only one of the two holds (exit 1).

**Several options for one value** (`--option VALUE`, twice or more): each option takes the place of the refinement's
`TO`, passes the rules, and is walked on the same tours with one seed; what the court wrote is removed after each. The
first option that the rules admit is what the others are held to: an option whose claims are not in the same states is
named, with each claim that differs (`DIFFER`, exit 1); when all agree, `AGREE`, exit 0; when the rules refuse every
option, `REFUSED`, exit 1, and no tour is walked. Nothing is kept in any of the three. This
is 6.15's excursion across a knob's options, on a court.

**What it prints**, for a person, on the standard output: what was proposed and by whom; `rules`, `cascade`, `tours`,
`evidence` (the counts, the seed, the time, and each claim that is not kept), `policy`; then `KEPT`, `REFUSED`,
`AGREE`, `DIFFER`, `THE SAME` or `DIFFERS`, and `exit N`.

**Measured 2026-12-04 and 2026-12-10**, haro.exe v0.83 and v0.84, on the bank's ledger of Haro's `spike` at 854f02b
(`ledger_court.haro`) and the Testoor book's program `examples/gate/bank.haro`, 12 functions and two tours of two claims
each: a ceiling raised by an external actor is kept on 1 tour of 2, 2 claims kept, and walked again `THE SAME`; a ceiling
lowered to 500,000, admitted by all five stages, is refused for one claim, "the balance stays within the account's
ceiling", and the refined ledger kept before it is back in place; an agent's raise is refused by the rules as
`TRUST_FLOOR`, no tour walked; an agent's words for the limit's message, admitted by the rules, leave one claim unjudged
and are refused on a value of tier 2, and the same words from a trusted author are kept; of three ways of writing the
limit's rule, `amount < daily` is named as the one whose results differ. The policy's court refuses the agent's proposal
to be held from tier 3 as `TRUST_FLOOR`. Nine tests of the core, in `testoor_gate.zig`, hold the parts that run nothing (the court's first line,
the refinement's text and its options, the points, the policy read from its court's lines, the decision, two walks
compared, the record).

**Next, decided 2026-12-10** (each is named by a chapter of the Testoor book's Part X):

- **The stage that refused**, read from the court's own record of the refinement, so that the gate's record names the
  stage (trust, governance and so on) beside the refusal's code.
- **The claims of the evidence kept before**: at each refinement of a value, the gate compares the claims it walked with
  those of the last record kept for that value, and lists each claim that is no longer there (today a person runs
  `testoor inherited` on two records, 6.14).
- **A grade for a tier**: the policy asking, for a tier, a grade of the ladder over the cascade (5.2's `min_grade`),
  where it asks today that every claim be true.
- **The cascade first among the suspects**: for a refinement refused at the stage of evidence, `testoor explain` listing
  the functions of the cascade before the others.
- **The record of a comparison**: the options walked and each claim's state on each, written with `--out` as a kept
  refinement's record is; today the comparison is printed.

**Designed**, described here and built later:

- **Haro's court asking Testoor itself**, as a stage of its own `refine`, so that one command of the court gives the
  rules' verdict and the tours' (TESTOOR_ON_HARO.md, rung 6, Haro's side).
- **A refinement that states its cascade**: Haro's charter lets a refinement's text name its cascade, which then becomes
  a claim; the gate would hold the stated cascade to the graph's.
- **The record in the court's chain**: the gate's record named by the court's own history of refinements, beside each
  refinement's inverse.
- **A person's verdict at the gate**: a claim left to a person's sense holding a proposal below `trusted` until the
  registry of perceptions (6.13) holds a verdict for it, as a claim that could not be judged holds it today.
- **The options read from the declaration**: a value's options taken from its menu in the language's declaration given
  as data (HARO-DECLARATION-DATA-01), where the command lists them today.
- **A claim rewritten under the same words**: the record keeping, for each claim, a mark of the line that makes it, so
  that a claim whose words stay and whose check changes is listed with the claims that are no longer there.

### 6.23 A graph from another language's tool: `LANG` and `LOOKED` (2026-12-20)

`testoor graph --lines LINES.txt` reads lines in the form that `haro graph` prints (section 6.6). A tool written for
another language prints the same lines for a program in that language, and two lines more, before its first `FILE`:

| the line | what it says |
|---|---|
| `LANG|name` | the language of the unit. The record's `language` carries it, in small letters. Absent, the unit is Haro's |
| `LOOKED|late` | the tool looked for calls by a name built at run time in every file that it lists, and named each caller that holds one with a line `CALL|caller|*|late|n` |

**Why.** A graph record says `complete` when it holds every call. For a Haro unit Testoor checks one part of that itself:
it reads the unit's files for the forms by which Haro calls a name built at run time. That reading knows Haro's forms
only. Before this section, lines written for a Python file and a `--root` to read gave a record that said `complete`
after a reading that could not see `getattr(obj, name)()`: a choice of tours made from it could leave out a tour that
the change concerns. Found on 2026-12-20, while the book's Part XI was drafted, on its own example.

**The rule, in three cases.**

- **The lines name another language.** Testoor reads no file of the unit, with or without `--root`. With `LOOKED|late`
  the record is complete unless a line `CALL|caller|*|late|n` opens a node, as for Haro; `testoor graph` then prints
  `complete: the tool that wrote the lines says that it looked for calls by a name built at run time (LANGUAGE)`, so
  that the line says whose statement it is. Without `LOOKED|late` the record is not complete, and its `why` is
  `calls by a name built at run time not looked for: the tool that wrote the lines does not say that it looked`.
- **The lines name no language, and a file of the unit is not Haro's.** A file is Haro's when its name ends in `.haro`
  or in the extension that Haro's programs carried before, a stored example's `.txt` after it set aside. Any other file
  is read past, and the record is not complete: `calls by a name built at run time not looked for in N file(s) that are
  not Haro's; the first: FILE`.
- **A Haro unit.** Nothing changes.

`complete` for another language is the tool's statement, as the static calls of a Haro unit are `haro graph`'s. What
Testoor adds is `testoor recall` (section 6.10): a run whose node lines show a function entered by a call that the graph
does not hold contradicts the tool, for any language. The node lines are a tour's own: a tour in another language prints
`[testoor node ID]` (protocol 2, section 3), from a hook of its language.

**Four more places where Haro's rules were read on another language's text**, found the same day by the readers of the
book's Part XI, and closed:

| what | before | now, for a unit that names another language |
|---|---|---|
| how two names are compared | every record said `"fold":"ascii"`: Python's `Total` and `total` were one node | the record says `"fold":"none"`, and names are compared as they are spelled. `LANG` is read before every other line, wherever it stands |
| the names of a test (`testoor impact --tours`, `testoor recall`) | Haro's reading: an identifier before `(`, outside strings and comments, where `//` begins a comment. In Python `//` divides, and a name after it was missed: a test could be left out under a complete graph | every word of the test's text, strings and comments included (`testoor_reader.zig`, `wordsOf`). A word in a comment selects a test that the change does not concern; a selection may over-select, never under |
| which changed lines hold code (`testoor impact --diff`) | Haro's rule for strings and comments | the changed file's text is not read: every changed line is taken as code |
| a line `CALL|x|*|late|n` whose function no line lists | dropped, and the record stayed complete | the record is not complete: `N call(s) by a name built at run time in a function that the lines do not list; the first: x` (every language) |

| two changed names of one diff (`testoor impact --diff`) | compared without regard to capitals whatever the graph's fold: a diff that changed Python's `total` and `Total` kept one, and the other's callers left the reach | compared under the graph's own fold (`testoor_diff.zig`, `sameName`) |
| a word of a test's text | ASCII letters, digits and `_`: Python's `prix_été` was cut at `é`, and the test that calls it was left out | a byte above 127 is a letter, so a name written in UTF-8 is one word |

And `testoor graph --lines` given a file with no `FILE|` line stops with a message, where it wrote a graph of 0 nodes.

**What `LOOKED|late` is worth.** It is the tool's statement, and as good as the tool. The second round of the book's
readers gave the first tool of `examples/shop-python` three Python files for which it printed no late line and missed a
call: a name built at run time handed to `map`, a function of the file put under another name through `globals()`, a
name bound in an inner part of a function and used outside it. The tool now counts each. Python gives a program more
ways to reach a function than a short tool can list, so the book says what the tool reads, what it counts as a place
that it cannot follow, and what it refuses; and `testoor recall` (6.10) is the check that a run makes of the
statement. `testoor explain` still reads a test with Haro's rules, for any language: it selects nothing, and is listed
below.

**What a tour in another language can have, measured on a Python program** (the book's `examples/shop-python`,
2026-12-20, Python 3.13): the verdicts and the record; the graph from a tool's lines; the three grades from the node
lines (`[testoor node ID]`, protocol 2 section 3), and the grades `generalised` and `exhausted` from a property line
that the tour prints itself after trying the inputs (section 4: Testoor draws the inputs for a Haro tour only);
`recall`; `impact`, by ids and from a diff; the floor, with a grade over the impact set (`run --impact`, section 5.2);
the two results of a claim that diverged (`--values`, 6.20), from `expected:` and `got:` lines under a `fail` line; the
report and the map.

**Pinned by** four tests: in `testoor_harograph.zig`, the three answers of a tool (silent, looked and found none, looked
and found one), a Python file that calls by a built name, never read by Haro's forms, and names compared as spelled with
a late line for a function not listed; in `testoor_reader.zig`, the words of a test in another language, a name after
`//` and a name with a letter outside ASCII among them. The diff's fold was checked by a run (a diff that changes
`total` and `Total`: both changed, the callers of both in the reach); a stored case for it is owed. `zig build
test-testoor`: 210 of 210 on 2026-12-20, on the shared haro.exe v0.86.

**Designed, not built.**

- **`testoor explain` for a tour started from a manifest**: its replay command names `testoor walk`, which runs Haro
  tours; for a tour in another language it would name the manifest and the seed, and read the test's every word.
- **A reader for a language outside Softanza** (protocol 1, section 9): a tour's claims read before it runs, so that a
  claim not reached is named by its words. A manifest can carry such a record for each tour today (`record`); nothing
  writes it for Python.
- **The report's words for another language**: `calls the compiler bound` and `that the compiler could not finish` are
  said of Haro's compiler; for a unit in another language the report would say `calls that the tool named` and `that the
  tool could not finish`.
- **The lines of the book's chapter 51 for pytest and for JUnit**: each result of the tool printed as a claim from the
  place that the tool gives for it (pytest's `pytest_runtest_logreport`, JUnit's `TestExecutionListener`). The book
  runs them on unittest.

**Next.**

1. **`--out FILE` on `testoor run` and `testoor walk`**, as the other commands have it, so that a record need not pass
   through a shell's `>` (6.24 reads what the shell wrote; a letter outside ASCII can still be changed on the way).
2. **The judge's line written by the report itself**: Testoor's own version at the head of the page, beside the lines
   that the team gives for its commit and its runtime, since the report's seventh section says that the page holds for
   "the commit, the runtime and the judge named above".
3. **A claim that the tour leaves out, named**: a line by which a tour says that a planned claim was skipped by its own
   tool, so that the record names it, where it counts today a planned claim that it could not judge.
4. **The files of Part XI kept as Testoor's examples for Python** (the tool's lines, the watcher, the unittest file),
   run against the stored cases: the roadmap's P8, "Python, JS and others registered by their owners".

### 6.24 A file that a shell wrote: UTF-16, and UTF-8 with a mark (2026-12-20)

`>` in Windows PowerShell 5.1 writes UTF-16 with a mark at its start. Before this section `testoor graph --lines` read
such a file as lines that hold nothing, and a record in it was `not JSON`: a reader on Windows who typed a page's
command as printed, `testoor run ... --json > run.json`, could not give that file to the next command. The book's pages
send a record into a file that way from Part IV on, and its runner, which starts each command without a shell, never met
it. Found by a reader of Part XI.

Every file that a person names to the `testoor` program (a record, a graph, a manifest, a diff, a tool's lines, a
registry) is now read as the text it holds: UTF-16 with a mark, either end first, is turned into UTF-8, and the mark of
a UTF-8 file is dropped (`testoor_text.zig`, `asUtf8`; `testoor_main.zig`, `readText`). A file with no mark is read as
before. A program's source files are read as they are. One test, `testoor_text.zig`: both ends, a letter outside ASCII,
the UTF-8 mark, a file with none.

## 7. Conformance

Written by hand from section 2 before the code, and reproduced by the core on its first run (`zig build test-testoor`).

| case | what it pins down |
|---|---|
| `protocol2/judge/18_nodes_on_a_diverged_tour` | a tour that reached two nodes and diverged: both observed in its own record |
| `protocol2/judge/19_nodes_on_an_unjudged_tour` | a tour that reached a node and printed no verdict: the node observed, the planned claim unjudged |
| `protocol3/logbook/L9_ladder_graph` | cases 15, 16 (flaky), 18 and 19 against a complete graph of six: only the kept, finished, steady tour exemplifies; a node it shares with a flaky and a diverged tour lists it alone; a node only a mention reached (Rate, named by 15) takes its grade from the tour that observed it; one owned node stays named; `protocol` 3; exit 1 for the flaky and diverged tours, as without the ladder |
| `protocol3/logbook/L10_ladder_no_graph` | cases 15 and 16 with no graph: no `owned`, no `named`; a node two tours exemplified lists both, in run order; exit 0 |

| `protocol3/judge/20_property_exhausted` | a property held over all 26 values of a `dec` domain: a kept claim of kind `property`, the record with `"exhaustive":true` |
| `protocol3/judge/21_property_failed` | a property that failed: a diverged claim, the counterexample and the shrinks in the record, the counterexample line in the prose |
| `protocol3/judge/22_property_text_generalised` | a property held over an unbounded text domain (no `of`); a line that is not JSON and one with no `held` are ignored; the line names a node the tour never reached |
| `protocol3/logbook/L11_ladder_properties` | 20, 21 and 22 against a graph of four: one node exhausted, one generalised by the property that held, one observed where the property failed, one named; the counts of grades 3 and 4 written; exit 1 |
| `protocol3/logbook/L12_properties_no_ladder` | 20 and 22 with no ladder asked: the tours' `properties` alone make the log protocol 3; no `ladder` key; exit 0 |
| `protocol3/impact/04_reach_widened_capped` | the ladder page's graph: the reach as ids, the open template filler widened in, the renderer and the filler capped |
| `protocol3/judge/23`, `24`, `25` | three tours over that graph: two exhaust their nodes, one generalises one node and exemplifies two |
| `protocol3/logbook/L13_floor_grade_refused` | an `:llm` floor of `exhausted` over the impact set: 3 of 6 below, the first named in order; exit 1 though every tour is kept |
| `protocol3/logbook/L14_floor_grade_met` | the same walk under `exemplified`, the ladder not asked: met, because a cap does not bite at grade 2; exit 0 |

| `haro/reader/R1_narrated` | the Haro face's reader (6.2): a claim before any scenario opens `(the tour)`; a claim in a comment, a claim built at run time and the bodies of the helpers `Scenario` and `Then` are not recorded, the built claim counted in `asserts`; claims inside the file's own function and inside an `if` are; a single-quoted claim is a literal |
| `haro/reader/R2_self_describing` | a `.haro` file with no `Scenario(` and no `Then(`: dialect `unknown`, no stop, judged from what it prints |
| `haro/judge/H3_a_slow_start_is_named` | 6.5: a tour whose first output arrived at 121.39 s: `first_output_ms` written after `wall_ms`, and its line naming the start -- written by hand; the core printed `121.30` where the hand wrote `121.3`, and both now print it as the wall time is printed, `121.39` |
| `haro/graph/G1_functions_methods_dispatch` | 6.6: functions, methods, a static call written in its node's spelling, two calls dispatched by name each to both methods named `Run`, an unfinished function open, a file's statements as a `top` node, a path's `.` and `..` resolved; read from lines alone, so not complete for that reason too |
| `haro/recall/R1_a_tour_ran_beyond_what_its_names_reach` | 6.10: two tours over eight methods -- what the names reach and what they call is bound; a constructor no caller holds and a method reached by a built name are the entries, and the method a ran entry calls is missed but no entry; a name the source mentions and the tour never ran counts for the reach only; the open method the second tour ran is counted. Written by hand before the module ran |
| `haro/graph/G3_a_late_line_opens_its_caller` | 6.6: haro v0.77's `CALL|Go|*|late|2` opens `Go`, counted once, with no edge to `*`; its bound call to `Gross` stays an edge -- written by hand from the format in haro's spike/v77/GRAMMAR.md, before haro.exe prints it here |
| `haro/graph/G2_a_call_by_a_built_name_opens_its_function` | 6.6: the unit's file read: `call tName(nX)` opens `Dispatch`; the word in a string and a comment does not |
| `haro/impact/I1_names_select_a_tour` | 6.7: a complete graph, a change to `Vat`: the tour calling `Gross` is selected and the one calling `Label` skipped |
| `haro/impact/I2_an_open_node_selects_every_tour` | 6.7: the same change over G2's graph, `Dispatch` open: the reach widened by it, it caps itself, every tour selected |
| `haro/report/E1_a_small_codebase` | 6.9: five functions in two files, two tours, one change: every section of the report, the three functions below exemplified ranked by their callers -- written by hand before the module, and the module matched it on its first build |
| `haro/probe/P1_a_call_before_each_body` | 6.8: eight functions and methods each given a call before the first statement of its body, with no line moved, the probe file, nothing left unprobed, and the record of what was probed, which holds no node for the file's own statements -- written by hand; the module runs on haro.exe with the same output plain, probed, and probed with a side file, which then holds the eight |
| `haro/judge/H4_a_picture_report_is_not_a_verdict` | 6.2: a narrated Haro tour whose GIVEN line says a picture DOES NOT MATCH, its two THEN lines PASS: kept -- the picture rule had read the GIVEN line as a diverged claim |
| `haro/judge/H2_a_repeated_claim_is_a_second_check` | 6.4: an unknown-dialect tour printing `FAIL  x`, then `ok  x`, then another claim: three claims, the tour diverged -- protocol 2's landing read it as kept |
| `haro/judge/H1_a_report_line_is_not_a_verdict` | a narrated Haro tour whose program prints `  FAIL     :...` before its two `THEN` lines: 2 kept, finished, exit 0 -- under protocol 2's rule the report line was a diverged claim |

The same requests with the ladder NOT asked for write protocol 2 and no `ladder` key: the core guard and the native guard each
assert it. `testoor_property_narrated.haro` holds the Ring face to section 4: the domains through the seam, `TestoorProperty`
in-process (a failure shrunk to the same smallest input from two seeds), and two property tours walked as children.
`testoor_walk_narrated.haro` holds `testoor walk` to section 6 on haro.exe: five planted tours (kept, diverged, refused,
a runtime error, self-describing) judged from their folder, a `_` file and a non-matching name never walked.
