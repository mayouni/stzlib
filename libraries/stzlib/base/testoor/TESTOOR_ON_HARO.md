# Testoor on Haro: what the framework took from the language, and what it did not

*Version 0.1, 2026-12-01, desk stzlib-testoor. A reading and a proposal: nothing here is built.*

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

Seven rungs, proposed in the order of what each costs. Each names what it needs from the Haro desk, and each would be
asked through Central.

1. **Read the neighbours' tests.** Testoor's first principle is to read the tests that exist. Haro's fixtures and
   Aicha's guards exist, and Testoor reads neither. A reader for each is the first principle applied at home.
   *Needs:* the form of a fixtures file.
2. **A fixture is a test, and a refusal's name is its expected result.** For a declared language, a test is a
   sentence with the verdict its court must give: admitted, or refused under a name. Testoor's five verdicts stay as
   they are.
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

## 5. What waits on the Principal

    waiting:
      - TESTOOR-HARO-01: Testoor on Haro, (a) and (b) -> the Principal
                 [routed: asked in this desk's chat on 2026-12-01]
                 class: judgement
        (a) whether Testoor is re-grounded on Haro as a language of languages: the seven rungs of section 3, studied
            with the Haro desk before any is built
        (b) whether the book waits for rungs 1 to 4, so that Haro stands at its centre, or is written on what holds
            today and gains the part afterwards
