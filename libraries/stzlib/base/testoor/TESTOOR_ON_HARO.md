# Testoor on Haro: what the framework took from the language, and what it did not

*Version 0.3, 2026-12-02, desk stzlib-testoor. Ruled by the Principal: "Yes, re-ground Testoor on Haro, start rungs 1 and
2", then "Agreed, start rung 4". Rungs 1, 2 and 4 are built (section 6); the other four are not.*

**Why this note.** The Principal asked, in this desk's chat on 2026-12-01: "I don't see Haro as a central focus either
in the boo, site, and may be in the frameowrk design? Did we really take the specifity of Haro, as a languge and a
languge of languages, in the thinking behind Testoor ?"

**What was read.** Haro at `1eebfd9` (v0.80), read only: `README.md`, `doc/CHARTER.md` (its opening and D61, D62),
`doc/PRINCIPLES.md` (principles 9 to 13), `doc/PROOF.md` (sections 0 and 5). Testoor's eight design documents in this
folder at stzlib `cc4452160`.

---

## 1. The answer

**As a programming language, in part. As a language of languages, no.**

- **What Testoor takes from Haro today:** it reads tests written in Haro and runs them; it draws the graph of a Haro
  program from the language's own command (`haro graph`); it can put mistakes on purpose into Haro code and note which
  functions a run entered; and the top grade of its evidence ladder is designed to record what Haro's checker proves
  for each function (`haro check --facts`).
- **What it does not take:** Haro's own definition of itself. Haro's README opens: "Haro is a language of languages: a
  world is declared in it, every sentence is judged by a court generated from that declaration, and every refusal is
  named". Measured in Testoor's eight design documents: **0 lines** hold "language of languages", "declared language"
  or "correctness class"; "door" is in 5 lines, all of them in the evidence ladder; "altitude" in 2.
- **Why, by the dates.** Haro was ruled the language of languages on 2026-10-01. Testoor was founded four days later,
  on 2026-10-05, from the 5,267 test files of the library, which were written in the language since retired. On
  2026-11-03 it was made independent of any language, at the author's own question "whether Testoor is tied to a
  language". Its reader for Haro came on 2026-11-13. **Haro entered Testoor as one more language to support, and never
  as the ground of the design.** The seven principles of the book's plan come from the library's tests; none comes
  from Haro.
- **The other direction is stronger.** Haro's design of proof is built on Testoor's ladder: "proof is a grade of
  evidence a checker gives for exact source bytes, Testoor records it"; a clause that is refuted comes "with the inputs
  that break the clause, written as a fixture Testoor can keep as a tour"; "A function may stand at any level; a floor
  (Testoor's) asks for one" (`doc/PROOF.md`, sections 0, 5.2 and 5.3). Haro took Testoor into its thinking; Testoor did
  not return it.
- **A fact for the map.** Haro's own guard (`spike/haro_forge.py`, 85 stages) does not use Testoor, and no guard of
  the Aicha desk names it. Testoor is today the library's testing framework, and its two nearest neighbours test
  themselves without it.

---

## 2. Idea by idea

| What Haro has that other languages do not | What Testoor takes from it today | What it leaves unused |
|---|---|---|
| **A declared world, and a court generated from the declaration; every refusal is named** (the README; principle 9) | nothing | a declared language's fixtures, its sentences with the verdict each must get, are not read as tests; the name of a refusal is not a claim's expected result |
| **A grammar forged from the declaration** (principle 9, rule 3) | nothing | Testoor makes inputs from domains that a person writes by hand ("a list of up to ten numbers"); the declaration already says which sentences exist |
| **No effect without a door**: a function names the doors it uses, and the checker holds it to them (principle 12) | nothing: two interruptions written by hand, a second program stopped and a clock that jumps | the full list of what can vary from one run to the next is known to the checker, for each function |
| **Total by default, and facts for each function**: closed, contained, bounded, refusal-free, contracted (principle 11; `PROOF.md` 5.3) | the ladder's grade five is designed to record them; it waits on the Haro desk (HARO-FACTS-CALLS-01) | the levels are five, and Testoor's ladder has one grade for all of them |
| **Every claim is judged, and says its class**: five classes of sameness, from exact to equivalent in effect (principle 13) | the neighbouring rules: a claim never run says so; what was counted and what it was divided by | a claim in a Testoor test has no class: "equal" is not qualified |
| **Every named thing is a refinement point, by the language; one gate over all altitudes** (principle 10) | the evidence stage of the gate is built on the library's older gate, tags written in comments, which Haro's principle calls "the lift for foreign code only" | the language's own points and its own gate |
| **Three altitudes**: computing, declaring, declared (the charter, section 6) | the computing one: functions and calls | a graph for a declaration, and for a program written in a declared language |
| **A check that cannot fail is no check**: every protection is switched off in turn, and two builds must print the same bytes (the README) | the same idea, arrived at separately: a mistake put in on purpose; verdicts stored and compared | one mechanism for the two |

---

## 3. What it would change in Testoor

Seven rungs, proposed in the order of what each costs, and an eighth added on 2026-12-02. Each names what it needs from the Haro desk, and each would be
asked through Central.

1. **Read the neighbours' tests.** Testoor's first principle is to read the tests that exist. Haro's fixtures and
   Aicha's guards exist, and Testoor reads neither. A reader for each is the first principle applied at home.
   *Needs:* the form of a fixtures file.
2. **A fixture is a test, and a refusal's name is its expected result.** For a declared language, a test is a
   sentence with the verdict its court must give: admitted, or refused under a name. Testoor's five verdicts stay as
   they are. *Next (decided 2026-12-03, when the Testoor book's chapter 39 named it):* each case's expected refusal
   checked, before any run, against the codes that the language's declaration names (`CODE` on a kind, a constraint, a
   menu or a refusal), so a case that expects a name the language cannot give is named as such, not run and failed.
3. **The declaration is the domain.** Sentences made from the forged grammar, and near-misses made from them by one
   change each, judged by the court; inside a bound on length this is grade four of the ladder for a whole language.
   Haro's own design proposes exactly this and names the grade (`PROOF.md` 5.5). *Needs:* the grammar as data.
4. **The doors are the list of what varies.** Testoor's fourth principle says: write down what changes between two
   runs. In Haro the checker knows, for each function, every door it can open. So the principle stops being a habit of
   the test's author and becomes a consequence: a function that opens no door cannot vary, and a test must say what
   stands behind each door that its subject opens, or Testoor names the door. *Needs:* the doors in the facts.
5. **A claim says its class.** One word beside a claim: exact, exact except a named loss, near with its tolerance,
   over-approximation, equivalent in effect. A change to Testoor's record.
6. **The gate of the language.** The evidence stage moves from the library's tags in comments to Haro's own
   refinement points, when the language's gate takes it.
7. **A graph for each altitude.** The graph record of Testoor holds dots and lines of any kind; a declaration and a
   declared program can each give one.
8. **A model's answer is one more thing that varies** (2026-12-02, TESTOOR-BOOKPLAN-01 (g), decided under the
   Principal's delegation, "take whatever decision owed to me on my behalf and continue", TESTOOR-D20). A program that
   asks an AI model gets an answer that can differ at the next run, as a clock and a seed do. So a test writes the
   answer down, before the run, as it writes the clock and the seed, and Testoor reads it as what the tour controls:
   - **the face**: `Answer(tAsked, tAnswer)` in the clock face (`testoor_clock.haro`) records the answer that a model
     must give to a question, and prints `[testoor answer N]`, N the count recorded so far; a program asks its model
     through `ModelAnswer(tAsked)`, which gives the recorded answer when there is one, and asks the model otherwise;
   - **the record**: the tour's `controls` gains `answers` (the count), as it holds `clock` and `seed`;
   - **varies**: a fifth source, **a model**, for a function that calls a model's native (Haro's `ask`, the library's
     model calls), controlled when the tour recorded an answer, named `NOT CONTROLLED: a model (it recorded no answer)`
     otherwise;
   - **the claim**: a recorded answer makes the run the same; it proves nothing of the model. A test of the model itself
     is a test of its answers over many questions, which is grade 3 of the ladder, not this rung.
   *Needs:* from the Haro desk, the natives that call a model named in the checker's facts as their own kind (today a
   model call reads as a file or as code loaded while running, Aicha's `LoadEngine` among them). Assessed for the book's
   Part V: designed there, built when the facts name a model call, since a source the checker cannot name is a source
   `varies` cannot list.

Rungs 1 and 2 are a reader's work. Rungs 3 and 4 are the two that change what Testoor is: with them its domain and its
list of what varies come from the language, where today a person writes both.

---

## 4. What it changes in the book and the site

- The ruled subtitle names Softanza's paradigm. Haro is the language in which that paradigm is a rule: "Every change
  is a refinement" is its tenth principle. The book's plan names Haro in three sentences of 44 chapters, each time as
  "the programming language of Softanza", and never says what makes it another kind of language.
- With rungs 1 to 4 taken, the plan gains a part of its own, on testing a declared language: its fixtures, its court,
  every sentence inside a bound, its doors. That part is what no general-purpose testing tool can have, since their
  subjects declare nothing.
- Until then the book says what holds, at its true size: Testoor reads Haro programs, draws their graph from the
  language's own command, and records what the language's checker proves.

---

## 5. Measured, 2026-12-02: what Haro already gives the first four rungs

A study, run before any rung is built: four probes, read only on Haro (`1eebfd9`, v0.80, its haro.exe), each a short
program that prints Testoor's own protocol lines, run through `testoor run` (testoor 3.5 at stzlib `c23daf02e` and after
the fix below). The probes are in `study/haro/`, with the manifests that run them.

| Rung | What was run | What it gave |
|---|---|---|
| **1 and 2: Haro's own tests, read unchanged** | the 10 case files of Haro's forge guard (`spike/v23` to `v40/court_cases.json`, the languages ledger, bank, clinic, z, notice, grants, medium, panel, door), each case a stop and each expected result a claim: the first line, "refused", a fragment the court must say, a count, a diagnostic's code | **104 of the 134 cases run, 254 claims, all true, in 4.1 s.** A refusal's text is the claim's expected result, as proposed. One expected text changed on purpose in a copy ("is required" to "is optional") gives one claim different: the probe can fail. The other 30 cases use verbs the probe does not run yet (meta 10, sequence 6, refine 5, walk 3, world 3, narrate-ask 2, ask 1); each is a stop with no claim, which Testoor counts as not judged and names. |
| **3: the declaration is the domain** | three forged grammars (`bank.gbnf`, `clinic.gbnf`, `ledger.gbnf`), 100 sentences made from each with a seed and a near-miss of each by one change, judged by the forged court; the claim is Haro's own: every sentence is judged, "ok" or refused with the line it names | **600 of 600 judged**, none by an error of the court, 20.6 s. **But a grammar alone makes sentences the court refuses**: of 200 per language, the bank's court admitted 6, the clinic's 6, the ledger's none. The grammar holds the shape and the court holds the rules (a seat that is required, a name that must refer to a declared kind). Generating sentences that are admitted needs the declaration itself, as data: its kinds, their seats, which seats are required, which refer to which kind. The forge emits the grammar and the court, and not that. |
| **4: the doors are the list of what varies** | `haro check --facts` on four functions (`study/haro/facts_sample.haro`): `Stamped` calls `Clock()`, `Rolled` calls `Random()`, `Twice` calls `Rolled` twice | **Each function that calls the clock, chance, a file, the system or input in its own lines carries `impure`, with the call and the line** ("calls Clock()", line 6). "Direct only: calls are not followed", the facts say, and `Twice` is not marked, though each of its runs draws twice at random. Testoor's graph follows the calls: Haro's direct facts and Testoor's graph together give, for each function, everything that can make two runs differ, without a person writing it. The doors that a function declares with `uses` are not in the facts. |

**A defect in Testoor, found by the probes and fixed.** A claim whose text ended in a space (a court's refusal cut to
a width) was counted twice, once true and once not judged: 4 of the first grammar run's 604. The protocol reader now
trims a claim's text, a stop's title and a route's name as the judge trims them (`testoor_verdict.zig`,
`adoptProtocol`), and a test holds it (`testoor_runner.zig`, "a claim whose text ends in a space is one claim, kept
once"): it failed before the fix, and all 175 tests of the core pass after it. The grammar run gives 600 of 600 with
nothing double, and the Python example of the book (testoor-book `examples/prices-python`) gives the same record.

**What the study changes in the seven rungs.**

- Rungs 1 and 2 need nothing from the Haro desk: Haro's case files are data, and their expected results are already
  claims. What remains is to read them in Testoor's core, where the probe reads them in a script, and to run the 30
  cases of the other verbs.
- Rung 3 needs one thing from the Haro desk: **the declaration as data, beside the grammar** (its kinds, their seats,
  which are required, which refer to which kind), or a generator of admitted sentences that the forge emits with the
  grammar. With it, inputs come from the declaration and reach what the court admits; without it, generated sentences
  test the court's refusals almost only.
- Rung 4 needs nothing to begin: the direct facts exist, and Testoor's graph follows the calls. It asks the Haro desk,
  later, for the doors that `uses` declares, so that a door a function may open and does not open on a given run is
  also named.

## 6. Rungs 1 and 2, built

The Principal, 2026-12-02: "Yes, re-ground Testoor on Haro, start rungs 1 and 2". Built the same day in Testoor's core
(`engine/src/testoor_cases.zig`, `testoor cases`, `testoor walk ROOT --cases`; `TESTOOR_PROTOCOL_3.md` 6.18): a declared
language's case files are read as tours, unchanged, and a refusal is expected by its name, from the court's machine
form. Five tests of the core hold the reading and the judging; all 180 pass.

**Measured** on haro `31ffd05`, both runtimes: Haro's 10 case files, 134 cases, **483 claims, all kept, in 53 s**;
Haro's tree identical before and after. A refusal's name changed in a copy fails its claim. The study's probe covered
104 of the 134 cases; the core covers all 134, `meta` and the refinements on a copy included.

Not read yet: Haro's case files of other shapes, among them v0.81's `cases/` folders, which the Haro desk began the same
morning. Each is one more reader of the same kind.

**Rung 4, built 2026-12-02** (`engine/src/testoor_varies.zig`, `testoor varies`; protocol 3, 6.19), on the Principal's
"Agreed, start rung 4". The checker's direct facts followed on Testoor's graph name every function that can make two
runs differ, by what and through which chain; with a run's record, what each tour reached, what it controls, and every
kind it reached and does not control: a test of two dice that sets no seed and no clock is named for both, the same
test under `Seed(7)` and a stepped clock for neither. Five tests of the core; all 185 pass. On the Aicha program: **52 of 189 functions vary, 43 by a file, 19 by the clock, 22 by code loaded
while running**, the longest chain eight calls, from `Talk` to `LoadEngine`.

What the rung owes, and to whom:

- **To this desk, a line for the other sources**: a file, a person's input, another program and code loaded while
  running have no control line in the protocol, so a tour that reaches one is always named.
- **To the Haro desk, every reason of a function** (HARO-FACTS-ALLREASONS-01, routed through Central): the facts give the
  first reason met, and on Aicha 51 functions are only doubts for it, `ReadKnowFile` among them, whose first reason is
  that it writes a global.
- **To the Haro desk, the declaration as data**, for rung 3 (HARO-DECLARATION-DATA-01, routed through Central).

## 7. What waits on the Principal

    waiting:
    state:
      TESTOOR-HARO-01 (a): DECIDED -- "Yes, re-ground Testoor on Haro, start rungs 1 and 2" (the Principal, 2026-12-02)

    waiting:
      - TESTOOR-HARO-01 (b): whether the book waits -> the Principal
                 [routed: he asked this desk's opinion, 2026-12-02; its answer is in its reply of that day]
                 class: judgement
        recommended: the book waits for rung 4 and a new plan, not for rung 3
