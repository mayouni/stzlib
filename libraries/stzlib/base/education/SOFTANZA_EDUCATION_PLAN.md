# The Softanza Learning System -- Plan

> Companion to `CHARTER.md`. Plane `stzlib-education`. E0 RATIFIED 2026-09-23 as proposed, against `main` `04cff1c34`.
> Every phase has a **definition of done that a guard can prove**. A phase that is done in prose only is not done.

## A. The Zin contradictions, in full

The Zin sources were read on 2026-09-23 and were not modified. The abbreviations are:

- **PM**: `zin/doc/learning/ZIN_PEDAGOGICAL_MODEL_v1_0.md`
- **LP4**: `zin/doc/learning/ZIN_LEARNING_PROGRAM_v1_4.md`
- **ZD**: `zin/doc/spec/dsl/ZINA_DESIGN_v1_0.md`
- **JV**: `zin/doc/learning/ZINLAND_JUNIOR_VISION_v1_0.md`
- **BOOK**, **KIDS**, **GAME** and **SKL**: `zin-website/zin-book.html`, `zinbook-kids.html`,
  `zinaland-game.html` and `zin-skillset.html`

| Topic | What each document says |
|---|---|
| **Skill count** | PM: 42 (l.8, 50). LP3: claims 42, and its families sum to **50**. LP4: claims 43, its families sum to **51**, and Family V is listed twice (l.1459, l.1733). SKL: claims 44, its list sums to 50, and its data holds **55** entries. |
| **Same code, two skills** | TP-10 is the ZinaCode IDE in LP4 and the Zui compiler in SKL (l.2159) |
| **Levels** | F/P/E (LP, SKL) · Z0 Explorer to Z4 Master (PM l.316) · 7 XP levels from Seedling to Professional (ZD l.587) · 4 ZinaPath tracks (ZD l.687) · "practitioner → architect → contributor" (DRM) |
| **Stages** | PM: 3, Encounter / Declaration / Governance (l.80–98). LP4 path E: 4, with "Declaration" twice and Z0 placed in stage 2, where PM puts it in stage 1 (l.2215–2240). |
| **Age bands** | Junior 7–12, ZinaCode 12 to adult, book 14+ (PM) · 10–15 (JV, GAME) · 13–19, 18–25, 25+ (ZD) · none stated (KIDS) |
| **Profiles** | PM: 5, and its own description of the book swaps one (l.62–68 vs l.178). ZD: 5 different ones. LP4: paths A–F. BOOK: 7. SKL: 6, plus an unlisted "lead". |
| **Pillars** | 56, 53, 52 and 38, sometimes within one line (PM l.44) |
| **Chapters** | BOOK says 12 and its code computes 22. KIDS says 7 and lists 6. |
| **Profile effect** | PM says the profile changes the book. BOOK adds a one-line note and nothing else (l.983–991). |

**What is pre-baked in Zin** is listed so that nothing like it is copied:

- BOOK's Run button prints a hard-coded `OUT` table with invented timings (l.2654, l.1206), while claiming
  to be the real toolchain's output (l.983).
- GAME checks a fill-in answer with `val === ans` (l.2556).
- GAME's overlay "download" is an 800 ms `setTimeout` that changes nothing, and its own comment says so
  (l.3036).

## B. The skills, drafted for ratification (D1)

The list has **25 skills in 7 families**. It is derived from constructs that exist and are guarded in
stzlib, so that every level can name a guard. It uses Zin's format plus an **evidence** field.

| Family | Skills |
|---|---|
| **I · Formulate** | FO-01 State the problem as keywords (mental model, step 1) · FO-02 Decompose into walk / ask / produce / act · FO-03 Abstract to one object over any structure · FO-04 Declare what, not how |
| **II · Express** | EX-01 Select the object · EX-02 Ask before acting (Contains, Count) · EX-03 Find, then apply · EX-04 Read a function name as a sentence (active / passive / fluent) · EX-05 Program in your own language (`NaturallyIn`) |
| **III · Patterns** | PA-01 Recognise text patterns (regex) · PA-02 Recognise structure patterns (listex, tablex) · PA-03 A condition is data (`W`, rules) · PA-04 Work with tables |
| **IV · See** | SE-01 Draw an answer (`viz`, diagrams) · SE-02 Map and plot |
| **V · Know** | KN-01 Teach a world (`StzKnow`, `.zknw`) · KN-02 Question a world (`Query`, `Prove`, `WhatIs`) · KN-03 Answer the gap question (wise coding) · KN-04 Ask the library (`Ask`, `HowTo`, `ExplainMethod`) |
| **VI · Govern** | GO-01 Declare an agent (`.pia`) · GO-02 Propose, never commit (the pi-gate) · GO-03 Rehearse in a safe world |
| **VII · Craft** | CR-01 Write a narration whose every cell runs · CR-02 Guard it · CR-03 Explain a verdict (`Why()`) |

Here is one skill in full. The other 24 are written in E3.

```
knowledge "skill-ex-03"

facts
    ex-03 | is-a | skill
    ex-03 | family | express
    ex-03 | question | "Where is it, and what do I do there?"
    ex-03 | foundation | "finds the positions of one kind of item and removes them"
    ex-03 | practitioner | "chooses between the position route and the dedicated shortcut, and says why"
    ex-03 | expert | "finds under a W condition over a world the learner built"
    ex-03 | foundation-evidence | guard:elementary-03/find-then-apply
    ex-03 | study | stz-mental-mode-narration
    ex-03 | anchor | restaurant
    ex-03 | anchor | cooperative
```

## C. Phases

### E0 · Charter (this document and `CHARTER.md`)

**Done when** the author has ratified the charter, with decisions D1–D5 answered or explicitly deferred.
No code is written before that.

### E1a · Vertical slice, verified on the desktop

**The slice is one chapter, "Find, then apply"**, built from the mental-model narration. It runs over the
`restaurant` world and is written in en · fr · ar · ha.

**Deliverables:**

- `stzProgram`, `stzCourse`, `stzChapter`, `stzExercise`, `stzOverlay`, `stzLearner` and the checker, as
  far as the slice needs them and no further;
- the Ring port of the promise-matching rules;
- the reader generator;
- `base/test/education/slice_narrated.ring`.

**Done when one guard proves all six of these, from a fresh copy of the folder:**

1. Every cell of the chapter runs in all four languages, and none of them has a stored output.
2. One exercise **fails** on every file in `wrong/` and **passes** on every file in `right/`, by running
   in a fresh process.
3. One Q&A is generated by `Ask` when the guard runs, and it names a method that `HasMethod` confirms.
4. Swapping the overlay from `restaurant` to `bank` changes the world's answers, and the hash of the
   chapter file does not change.
5. The generated reader HTML contains no stored output, and each cell's **runs-where** mark matches what
   the guard observed.
6. The tutor refuses to give the answer in three adversarial scenes, and answers the gap question in one
   honest scene, with no model loaded.

**Budget (PX)**: the guard runs in **under 30 seconds**, prints its per-section wall time, and uses one
Ring process for the chapter plus one per exercise check.

**Status: DONE, 2026-09-23.** `base/test/education/slice_narrated.ring` passes 64 of 64 assertions, and
every positive has a negative sibling.

**The budget is missed.** Two gate runs measured 38.5 s and 31.0 s of sections, which is 34 s of wall
time with the library load. The whole cost is child cold starts (about 3 s each, 11 children). The
first version took 74 s. Running the fresh processes side by side took it to 31–39 s, and kept one
process per learner check.

**The plan for the remaining seconds** is to measure a smaller library load for learner programs. That
is a question for the plane that owns `stzBase.ring`'s load order, and it is not education's to change.

**What E1a did NOT prove**, named so that nobody counts it:

- Rule 2 of the tutor (no spoilers) needs more than one chapter; E3 tests it.
- The fr, ar and ha texts are drafts awaiting native reviewers.
- Nothing ran in a browser; that is E1b.

### E1b · The same slice in the browser (gated on `EDU-BROWSER-STZ-01`)

**Done when** the reader page, opened from a folder with no server, runs the chapter's cells and checks
the exercise in a browser, and the E1a guard's six points hold there.

**Until ringscript delivers,** the page runs the core-Ring cells it can, marks the others
`desktop`, and gives the command to run them there.

### E2 · The decision-maker demo

**Done when** the 15-minute script in §D runs end to end from a clean folder, **twice in a row**, with
nothing but Softanza.

**Status: DONE, 2026-09-24.** `base/education/demo/demo.ring` plays the eight scenes and computes every
claim while it shows it: 20 proved, 0 not proved. `base/test/education/demo_narrated.ring` runs it twice
from a clean workspace (17 of 17) and asserts the two transcripts are identical word for word, except the
one clock reading in a learner's progress file. One run takes 35–40 s; the guard takes about 75 s and is
E2's gate, run once per change to the demo. The presenter's guide is `demo/DEMO.md`.

**What E2 added to the program** (the children's course it names was removed in E11b): two more courses, so scene 7 is real. `zindara-missions` holds a child's
mission (Amina's customers, answerable in Hausa) and `governed-agents` holds a professional's exercise
whose submission is a `.pia` declaration judged by the library's own court. That needed one new exercise
form: a **harness** exercise, where `check.ring` names what the court runs on `%SUBMISSION%` and the
facts say `gov-01 | submits | pia`.

**What E2 did NOT prove:** the browser clause of "zero install", as decided in D4. The demo says on stage
that cells run on the desktop, and the page says it on every cell.

After E2, education asks Central to rate `base/education/` as a card on the Atlas, graded by what the
guards prove.

### E3 · Elementary Introduction, first edition

E3 ships in slices, each with its own gate:

| Slice | What | Status |
|---|---|---|
| **E3a** | The spine: 25 skills as `skills/<id>.zknw` + `<id>.<lang>.md`, the curriculum (15 chapters, `trains`, `requires`), the levels S0–S4 with a brief per project, and `spine_narrated.ring` | **DONE 2026-09-24**, 32 of 32 |
| **E3b** | Chapters 2–6, the Formulate and Express families, each in four languages with one exercise proved by wrong and right answers, and `course_narrated.ring`, the gate over every shipped chapter | **DONE 2026-09-24**, 90 of 90 |
| **E3c** | Chapters 7–11, Patterns and See (conditions as data, patterns in text, in lists and numbers, tables, drawn answers), each in four languages with proved exercises; a chapter menu in the reader | **DONE 2026-09-24** |
| **E3d** | Chapters 12–15, Know, Govern and Craft (teach a world, the gap question, an agent that cannot hurt, write a narration), each in four languages with proved exercises; all fifteen chapters now ship | **DONE 2026-09-24** |
| **E3e** | The missions of Zindara Village (removed in E11b) (3 missions × 3 steps, each a checked exercise, one answerable in Hausa) and the five level projects, each with a `guard.ring` proved against wrong and right sample folders; a learner earns a level only when every exercise of its chapters and its project have passed with matching evidence | **DONE 2026-09-24**, missions 32/32 · levels 35/35 |

**What E3a settled.** The curriculum is the PLAN and `course.zknw` is what SHIPS; the spine guard prints
the planned chapters not yet written by name (14 of 15) and never counts them as shipped. A skill's text
lives in one file per language with machine keys (`question:`, `foundation:`, ...) so a missing language
is red, not filled from English. A level is earned only by a project with a `guard.ring`; none has one
yet, and the guard says so (5 of 5).

**Two limits of `.zknw` as a manifest, found by the spine guard:** an object is a node id, so it may hold
no space (a sentence goes in a `.md` beside the facts, never in the fact), and two facts may not share a
node pair (the craft skills' practitioner and expert evidence had to name different projects).

**What E3b settled.** The course gate (`course_narrated.ring`) runs every shipped chapter in all four
languages, in fresh processes, and proves every exercise; a scoped run (`ring course_narrated.ring
<chapter>`) prints the chapters it skipped by name. Editions of a chapter may word a cell in their own
language, but must make the same promises cell for cell. Every cell was probed before its promise was
written, and the probe found **three dead promises in the shared narrations** (`AllRemoved`,
`IsNotUppercase`, `Wk`, which do not exist on this build) and that **`stzWalker` lives in the `max`
tier**, not in `base`; chapter 6 therefore teaches the four moves on `base` alone and says so. The gate
costs 120–180 s for six chapters, all of it fresh-process cold starts, and is run once per change.

**What E3c settled.** Two more narration promises are dead on this build and were routed with the
others: `stzRegexMaker`'s builder (`4Times()`, `DefineGroup`) and the listex claim that `[@N1-3, @S]`
refuses `[4, 5, 6, "extra"]` (three numbers do satisfy one-to-three; four do not). Chapter 8 therefore
teaches patterns written by hand and says why the builder is not shown. Two rules for authors, paid for:
**probe a cell from a file, never through `eval`** (a backslash reads differently), and **`stzNumbrex` is
used through a variable**, since `new stzNumbrex(...).Match()` inline raises. The reader now shows one
chapter at a time per language, with a chapter menu; the hash is `lang:n`.

**What E3d settled.** Chapter 14 rehearses a real file write in the agent's workbench and commits it only
through a PI actor inside a scope; a `learn`-only agent yields an empty plan, so that lesson needs a write.
Chapter 15 hands the learner the course's own instruments (`StzChapterQ`, `stzExerciseCheck`), which means
a chapter cell may itself spawn a check: scratch file names now carry the process id so a child never
collides with its parent's running script. The govern skills' evidence moved to chapter 14's exercises
(`ex-14-01..03`); the `governed-agents` course keeps `gov-01` for the demo. Two matcher facts an author
must know: a promise of `TRUE` is satisfied by any line printing `1`, and a wrong answer must therefore
print something else; and an inner `\"` inside a Ring string is not an escape, so nested code uses `'`.

**What E3e settled, and with it E3.** A level project is a folder with a brief in four languages, a
`guard.ring` that judges the learner's folder (`%PROJECT%`) by running it, a `promise.ring`, and sample
folders under `wrong/` and `right/` that the guard must refuse and accept (`stzProject.ProveItself`). The
learner's evidence for a project is the hash of every file in their folder. `stzLearner.HasEarned` is the
one rule for a level: every exercise of the chapters the level needs has passed, and the project has
passed, each with evidence that still matches; `MissingFor` names what is missing. Two more traps paid
for: inside an `if` block Ring reads the variable `oK` as the keyword `ok` (a syntax error the probe at
top level never showed), and two facts about one subject may not share an object, so a project's
last-attempt and evidence hashes carry different prefixes.

**E3 is therefore complete as the launch prompt defined it**: every cell of every chapter is pinned by a
guard in all four languages, the skills framework is written, and levels are earned by a project that
passes its guards. What E3 does not claim: the fr/ar/ha prose is reviewed (it is not), the browser runs a
cell (it does not), or the tutor's no-spoiler rule is tested (it holds trivially and is untested).

**Two defects in the shared narrations folder, found the same way and routed to its owner:** one file has
a space in its name (`stzwalker-beyond-loops-the -walker-metaphor.md`) and one a double extension
(`stztablex-pattern-langauge-for-tables.md.md`). The spine names the second as it is, and cannot name the
first at all.

- The core course in en · fr · ar · ha: the 25 skills written out, 12–16 chapters, and a kids' track of
  missions of Zindara Village.
- Levels are earned by a project that passes its guards.

**Done when** every cell of every chapter is pinned by a guard in all four languages, and every exercise
has a sibling that must fail and one that must pass.

### E4 · Institution kit

- An overlay-authoring guide.
- Cohorts managed as folders.
- Progress and reports generated as narrations.
- Two reference overlays: a bank and a university.

**Done when** a person with no Softanza expertise builds an overlay from the guide alone, and
`OverlayReport()` plus the slice guard pass on it.

**Status: DONE, 2026-09-24**, `institution_narrated.ring` 39 of 39. What shipped:

- `OVERLAY_GUIDE.md`, an executable guide: copy `overlays/_template`, fill six placeholders, run the
  court. The guard performs those steps literally (`StzOverlayFromTemplate`) and the result must be a
  valid overlay; three broken overlays are refused with the finding named.
- `stzOverlay`, the overlay's court: findings in the house shape over the manifest, the languages, the
  worlds, added chapters and exercises, and the governance regime. The rule that matters is
  `overlay-no-fork`: a file that would replace a core chapter or exercise is refused. A CLI wraps it,
  `tools/overlay_check.ring`.
- Overlays now **merge** a `courses/<slug>/course.zknw` into the core's instead of shadowing it, so an
  overlay attaches an exercise to a chapter with one line; the reader shows it on the chapter's page.
- Two reference overlays beside the program, in `base/education/overlays/`: `bank` (a world, an approval
  exercise on chapter 7, a governance regime) and `university` (a faculty world, a knowledge exercise on
  chapter 12, a regime).
- `stzCohort`: a cohort is a folder of learners under one course and one overlay; its progress report
  is a **narration** whose every figure is a promise beside the cell that computes it, so a report run
  after the learners moved on reports its own staleness.

**A proxy, named as one.** "A person with no Softanza expertise" cannot be a guard. The guard proves the
guide's steps, executed as written, produce a valid overlay; whether the prose is clear to that person
is for the first institution to say.

### E5 · The tutor's rule 2, the gap E3 left open

E3 closed saying the tutor's no-spoiler rule "holds trivially and is untested". With fifteen chapters
it can bite, and now it does.

**Status: DONE, 2026-09-24**, `tutor_narrated.ring` 45 of 45 in about 50 s. What shipped:

- **Rule 2 is a question of position.** `stzTutor.WithCourse(oCourse)` gives the tutor the course;
  `stzLearner.ChapterOn(oCourse)` says where the learner is (the first chapter with an exercise not
  passed with evidence). A question about a chapter **ahead** is named and not explained, and ends on
  a question about the current step; a chapter **behind** is recalled in that chapter's own recap
  words (`stzChapter.RecapAchieved`, the first bullet of the last section, in the learner's language);
  only the current chapter gets the gap conversation. Without the course the tutor knows one exercise
  and the rule cannot bite; the guard proves both faces.
- **What a question is about is read from the course, not guessed.** `stzCourse.TeachesWhere(name)`
  is the first chapter whose cells call the name (`stzChapter.CalledNames`, indexed once, 0.15 s for
  fifteen chapters); failing a name, the chapter whose title words the question uses in the learner's
  language (`TitleOf`), two of them. So "How do I use KnowRelation" and "Comment enseigner un monde ?"
  both point at chapter 12, and "What is missing in my program?" points at nothing.
- The guard walks one learner through the course with **real runs**: twelve right answers submitted
  and accepted in about 35 s, and the same question asked at chapter 2 (ahead), 12 (current) and 13
  (behind), in English and Arabic.

**Two defects the guard found in rule 1's filter, both fixed.** A promised output `1` (ex-13-01) was
blanked inside "chapter 12", so the reply read "chapter ......": the filter now blanks WHOLE words
only, with word edges of either script. And a chapter number is course structure, not a promised
output, even when the digits agree (chapter 1 exists and ex-13-01 promises `1`): a rule-2 sentence is
filtered before its number and title are set in.

**Not claimed.** A title match is word-exact after lowercasing and the removal of Arabic writing marks:
a morphological variant of a title word ("أعلّم" for "علّم") misses, and the guard asks in the title's
own words. The natural module's resolver is the right home for more than that.

### E6 · Three teaching worlds (`COMPASS-CT-WORLDS-01`)

The compass ratified three `.zknw` teaching worlds -- a restaurant, a cooperative, a school. The core
world was already the restaurant (`bella-cucina`, in `worlds/workplace.zknw`); the other two did not
exist, and a learner had no way to choose a world without an institution's overlay.

**Status: DONE, 2026-09-24**, `worlds_narrated.ring` 26 of 26 in about 50 s. What shipped:

- `program/worlds/cooperative.zknw` (a farmers' cooperative on the Tillaberi plain: seed, fertiliser,
  credit, storage; who grows what) and `program/worlds/school.zknw` (a secondary school in Niamey:
  transcripts, textbooks, enrolment, certificates; which subject is taught where). `workplace.zknw`
  stays the default and is the restaurant.
- **A learner chooses a world**: `StzProgramQ(core).WithWorldQ("school")`; `WorldIds()` lists what is
  shipped; a world that is not shipped is refused with the list, never quietly the default. Resolution
  of the `workplace` role, in order: an overlay's own `worlds/workplace.zknw` (the institution's world
  IS the workplace, whatever the learner chose), then the chosen world, then the role's core file.
- **One contract for every world**, `StzEduWorldFindings(file)`: one `is-a` fact (the name the chapters
  print) and `requested` facts with at least one repeat (chapter 1 removes the duplicates, chapter 5
  counts the most requested). The overlay court's `overlay-world` rule now applies it, so an overlay
  whose world has no repeated request is refused with the reason; the guide says so.
- The guard runs the four world chapters (1, 2, 5, 12) over each new world for real -- eight runs,
  every cell ran, every promise kept -- and proves the overlay's world wins over a learner's choice.

**Not claimed.** The worlds are facts, not lessons of their own: the chapters are the lessons, and
these worlds are what they reason over. A world with prose beside it (a page per world, in four
languages) is the next slice, E7, and needs the same native reviewers as the chapters.

### E7 · A page per world

Cut on the author's word, 2026-09-24. Each teaching world gets a page: the world itself, questioned,
in the chapter format -- prose, cells with `#-->` promises, no stored output -- in the four languages.

**Status: DONE, 2026-09-24**, `world_pages_narrated.ring` 45 of 45 in about 30 s. What shipped:

- Twelve pages, `program/worlds/<world>.<lang>.md` for `workplace` (the restaurant), `cooperative` and
  `school` in en/fr/ar/ha. Each has four cells: the world's name, what was requested (count, the list,
  the duplicates removed, the most requested), the world's other facts (who grows what; which subject
  in which class; what a dish contains -- five `contains` facts were added to the restaurant for it),
  and a question the world cannot answer yet, whose answer is `[ ]` and not a guess. Nine promises a
  page; the four editions carry the English cells unchanged, so they cannot drift.
- `stzProgram.WorldPageQ(world, lang)` (a page missing in a language is red, law 7),
  `RunWorldPageQ`, `RunWorldPageInQ` (the four editions side by side, ~4.4 s a world), and
  `WorldsWithPages`. A page runs over ITS world, never the chosen one.
- The reader lists a world page in a language's chapter menu under "World" rather than a number
  (`stzEduReader.AddWorldPage`), after the chapters, with the same cells-run-nothing-stored article.
- The overlay court judges an institution's page the way it judges a chapter: one edition in every
  language the overlay speaks, no stored output, and every promise kept when the page is run over the
  institution's world (`overlay-world-page`). The guide says how.

**Two things the guard found.** The court's world loop read every file in `worlds/` as a world, so an
institution's page beside its world was refused as "a world that does not load" -- latent since E4,
visible only once a page could exist; it reads `.zknw` files only now. And the page's promises are the
world's own, proved by the negative: the cooperative's page run over the school runs every cell and
keeps no promise.

**Not claimed.** The fr, ar and ha prose of the twelve pages is a draft awaiting the same native
reviewers as the chapters; the guard proves that every cell runs and every promise holds in each
edition, and that each edition carries its own title, nothing more about the words.

### E8 · The learner's desk

Seven slices in, the reader page could only be built by a scratch script outside the repository, and a
learner had no entry point but the API. Two tools under `base/education/tools/`, each a program judged
by running it from the command line, as a learner or a teacher would.

**Status: DONE, 2026-09-24**, `desk_narrated.ring` 24 of 24 in about 75 s (fourteen fresh processes).
What shipped:

- `learn.ring <learner folder> status | submit <exercise> <file> | ask <exercise> "<question>" |
  project <project>`, with `--program`, `--course`, `--overlay`, `--world`, `--lang`. `status` says the
  chapter the learner is on, what is passed, the levels earned, the NEXT level with what it still
  needs by name and the later ones by count. `submit` and `project` are the checker's verdicts (exit 0
  passed, 2 refused, 1 a wrong call); `ask` is the tutor with the course laid on, so rule 2 applies at
  the command line, in the learner's language.
- `build_reader.ring <out.html>` with `--langs`, `--chapters all|1-3|1,4`, `--worlds`, `--overlay`,
  `--world`: runs the chapters and the world pages side by side, writes one page, and PRINTS what it
  skipped by name; a language with no edition is red, never English. The full page -- fifteen chapters
  and three worlds in four languages, 72 editions -- builds in 102 s.
- `.gitignore` now hides the `_edu_run_*.ring` scratch programs a cut run leaves behind (a chain's
  timeout cut the course gate mid-run today and left four).

**Two things the guard found.** Ring's `isdigit()` judges ONE character, so `"12"` is not a digit to
it and `--chapters 1-2` picked nothing; the tool counts digits itself now. And a quoted question does
not survive the process launcher as one argument, so `ask` joins its words.

**PX honesty.** This slice changed no library file: the sweep is the one gate the tools reach,
`desk_narrated` (run); the other ten are owned and were not run because nothing they load changed.

**Not claimed.** The tools load `../../stzBase.ring` from their own folder, so they run from
`base/education/tools` (or any folder at that depth); a learner elsewhere must `cd` there first. A
learner-side install that puts them on the path is a packaging question for the distribution plane.

### E9 · What another plane found by using it

Eleven days after E8, the mathematics plane had written a course inside this program and had run the
module's gates and tutor over a corpus they were not written on. It sent seven rows. Three were defects
in this module's code, one of them against a gate that had passed on every run here.

**Status: DONE, 2026-10-05.** `tutor_gaps_narrated.ring` 31 of 31 (28 s) and `program_narrated.ring`
21 of 21 (5 s) are new; thirteen gates are owned, and all thirteen were run, in a fresh checkout. What
changed, finding by finding:

- **MATH-FINDING-EDU-INST-01, reproduced and fixed. The rule that came out of it matters more than the
  fix.** `institution_narrated.ring` was 37 of 39 on a fresh checkout of main and 39 of 39 here. Every
  file in the working tree of this plane was written with LF, the committed blobs are LF, and a fresh
  checkout on this machine (`core.autocrlf=true`) holds CRLF. `stzExercise.Task()` returned the raw
  text, so the first line of a task kept a trailing `\r` that the page does not; the guard split on
  `char(10)` and looked for it. **The gates had only ever run on the author's LF tree.** Measured, not
  assumed: the other twelve gates were run in a throwaway worktree of `origin/main` -- slice 68,
  worlds 26, world pages 45, tutor 45, levels 35, spine 33, missions 32, desk 24, demo 17, course 249
  -- and all passed; only the institution gate failed, on exactly the two assertions the finding named.
  `Task()` and `Brief()` strip the CR at the source now, and `program_narrated` proves, on a CRLF copy
  of a real exercise, a project brief, a gap file and a chapter, that the text read is the text an LF
  tree gives. **From now on the gate chain runs in a fresh checkout of the commit being pushed**
  (`git worktree add --detach <path> <commit>`, then the engine DLLs copied in), never in the tree the
  code was written in.
- **MATH-FINDING-EDU-TUTOR-01, fixed.** The chapter matcher counted a title word once per repetition,
  so a chapter titled "The derivative that checks the formula" claimed every question containing "the".
  A title word may now reach a chapter only if it **distinguishes** it -- a content word of that title
  and of no other title of the course -- and counts once; two such words are needed, or the only one.
  No stop-word list: a common word is common because several titles use it. It is a pure function
  (`_EduChapterByTitle`), so the repeated-"the" oracle is tested on titles alone and on both real
  courses.
- **MATH-TUTOR-NUMBERS-01, fixed -- and it exposed a bug of mine.** The gap question was chapter 1's,
  hard-wired to three verbs and to the words "list" and "duplicates". The vocabulary is the exercise's
  now: `<step> | seen-by | <word>` in `exercise.zknw` says what shows a step, `gaps.<lang>.md` says what
  to ask, and the three chapter-1 steps keep their defaults, so no existing exercise changed. A step
  with no question in the learner's language is red, never another language. Written for a fraction
  exercise of another subject, the guard also found that a learner whose code shows **two** steps made
  the tutor raise: the attempt recorded every seen step as `attempt | <step> | yes`, and the graph keeps
  one edge per pair of words. Latent since E1a; no earlier test showed two steps. One object per step
  fixes it.
- **MATH-COURSEFOLDER-01, accepted.** A course is a folder `program/courses/<slug>/` declared by a
  `has-course` fact; `courses/math/` is where the mathematics course belongs, and the manifest line the
  math plane added stands. The gap they named was real: no gate counted courses. `program_narrated`
  now asserts that every declared course is a folder with a `course.zknw`, that every folder is
  declared, and that every one opens -- with no number hard-coded, so adding a course never needs this
  plane's permission.
- **MATH-SKILLS-01, standing.** The spine asserts the ratified twenty-five skills (decision D1), and the
  mathematics course trains existing ones, so nothing is broken. A twenty-sixth skill would amend D1,
  and is routed to the author with its guiding question the day one is needed.
- **MATH-ZFIG-DEMO-01, declined for now.** The demo's plain-text claim lists the extensions found under
  `program/`; no `.zfig` is there (figures stay inline in cells, the math plane's own default). The
  extension joins the list the day one lands, in the same commit.
- **MATH-READER-FIGURE-01, held.** The page stores no output (law 2); a figure drawn into the page at
  build time would be one. A figure drawn at view time needs the browser to run the engine, which is
  `EDU-BROWSER-STZ-01`. Until then the page shows the figure's declaration and its sentence.
- **EDU-INSTALL-01, declined as premature.** Central returned it to this plane. A tool cannot be put
  on a learner's path before the runtime it needs is: Ring, the engine DLLs and stzlib have no
  learner-side package yet, and E8's "distribution plane" does not exist. The tools run from
  `base/education/tools`. Whether the estate's `stz` command line takes education verbs is a question for
  whoever owns it, and is not asked here; the two tools' exit codes (0 done, 2 refused, 1 a wrong call)
  are written down for that day.
- **EDU-LICENCE-01, decided** on the author's delegation: the repository's MIT licence, no second
  instrument (charter §8).

**PX.** Thirteen gates are owned (`ls test/education/*_narrated.ring`) and thirteen were run; the chain
is about 17 minutes in a fresh checkout, of which the course gate is 210 s and the demo 97 s.

**Not claimed.** That a fresh Windows checkout is the only environment that can differ: a Linux
checkout, a different Ring build or an engine built on another branch can each differ in ways this
plane has not measured; the engine DLLs used here are the ones built for the education worktree.

### E10 · Honest drafts

Building the reviewer's sheet turned up a claim that no guard backed. Since E2 the demo script has told
decision-makers "every page says it is a draft awaiting a native reviewer"; the reader never said so (the
word "draft" appears nowhere in the E8 reader). The plan said it in section F and the page did not.

**Status: DONE, 2026-10-05**, `review_narrated.ring` 51 of 51 (70 s). What shipped:

- **A review is a fact.** `program/reviews/<lang>.zknw` holds `<reviewer> | reviewed | <unit>`, and a
  unit is `chapter:<course>.<id>` (its exercises come with it), `world:<name>`, `skills` or `tutor`.
  Core and overlay files are merged, so an institution that reviews its own pages never hides the
  core's. English is the source edition and has no units. Each of fr, ar and ha has **35 units today,
  and none is reviewed**: the shipped state is 0 of 35 in every language, and the guard never asserts
  it, because it will change the day someone signs.
- **`stzProgram`**: `SourceLanguage`, `ReviewUnits`, `ReviewFacts`, `ReviewersOf`, `IsReviewed`,
  `ReviewCoverage` and `UnknownReviews` (a typo'd unit would otherwise count for nothing, silently).
- **The page says what a translation is.** Every translated chapter and world page opens with a *draft
  translation* notice, in the article's own language and direction, until a unit is signed; then it
  names who signed, in a `<bdi>` so the names keep their direction. English carries nothing.
- **`tools/review_sheet.ring <out.md> --lang <fr|ar|ha>`** writes the whole language in one file: the
  instructions, the line that records a sign-off, then every unit -- chapters with their exercise
  tasks, world pages, the twenty-five skills, and the tutor's texts beside their English originals --
  with headings demoted so the sheet's outline holds and the code cells untouched. It prints the
  coverage and warns of review facts that name no unit. A reviewer needs no Softanza and no Git.
  `build_reader.ring` prints the coverage line too.
- The demo script's answer to "is it reviewed?" is corrected to what is now true.

**Not claimed.** That anyone has reviewed anything: the coverage is 0 of 35. That a sign-off is
verified: it is a recorded claim by a named person, and the module cannot check that they speak the
language. That the unit is the right size: a whole chapter is one unit, so a reviewer who read half of
it cannot say so.

### E11 · The engine wakes on Haro, under Zindara's name

The plane was closed from 2026-10-06 to 2026-11-27. In those 54 days the education system of all Softanza
was named **Zindara**, a second desk built two of its four faces over this engine, Ring was retired for
Haro, the Principal ruled that Softanza's own intelligence enters education, and fifteen blocks arrived
in this desk's mailbox, none answered until today. The mission is rewritten in the charter's section 0; this
is the record of the day it was rewritten.

**Status: DONE, 2026-11-28.** Fifteen guards, 752 assertions, all green on haro.exe in 498 s in all; the doc gate reports no error in this module's classes.

What changed, row by row:

- **The baseline came first.** Before a word of the new mission was written, the fourteen guards of E10
  were run on `haro.exe` at `ed80b7f16`, untouched but for one fix they could not run without (the next
  row). They pass as they passed on the retired runtime, and faster: with the library's compiled image in
  place (`haro prefix stzBase.ring`), the fifteen guards, the new one included, run in 498 s in all against about 17 minutes for the fourteen on the retired runtime on 2026-10-05, the course guard alone in 107 s against 210 to 288 s (different loads on different days: indicative, not a controlled comparison).
- **EDU-BASEFILE-19, fixed.** `StzEduBaseFile()` derived the library from the engine's parent folder. Since
  Ring's retirement the engine a run uses is a build made for Haro and usually lives outside the tree, so
  every fresh child loaded a missing library, or an older one. The library records its own folder at load
  (`$tStzLibDir`); the runner reads that.
- **EDU-NEWLINE-EVIDENCE-01, fixed.** Zindara's Campus found that the same program saved with CRLF and
  typed in a page with LF earned two evidence hashes. Evidence is now the hash of the text without its CR
  (`StzEduEvidenceHash`), for a work file and for a project folder. A pass recorded before the rule, over
  the raw bytes, holds while its file is byte for byte the same; it is never widened.
- **EDU-ARGS-01, answered.** `learn ask <exercise> --file <path>` reads the question from a UTF-8 file, so a
  learner asks in Arabic or Hausa (a Windows command line carries only ASCII safely). Ids stay ASCII.
- **EDU-VILLAGE-NAME-01, done, then reversed the same evening (E11b: the village was removed).** The village is *Zindara Village* in the eleven task sentences that said
  "Zindara" alone (the twelfth, in Arabic, already read قرية زِندارا), in the missions guard, and in the
  charter and the plan. The course has a display name per language (`course.<lang>.md`,
  `stzCourse.DisplayName`). The name travels untranslated in English, French and Hausa, as the Principal
  said ("identical and simple"), and is written in Arabic in Arabic. The slug and the graph keys did not
  move. All four are drafts until a native reader signs them.
- **EDU-HARO-SUBMIT-01 and EDU-RESIDENT-01, answered by a measurement.** No resident process: a learner's
  program is judged in a fresh process, always. On Haro that process starts on the library's image, and a
  submission takes 1.1 to 1.5 s where Zindara measured about 21 s without the image.
- **EDU-COHORT-CMD-01, accepted for E13**: Zindara's prototype (`campus/cohort.haro`) becomes the engine's
  `cohort` command, and Zindara's Campus guard stays its acceptance.
- **EDU-EXPORTS-01, decided**: `<learner>/record/`. **EDU-SITE-OVERSTATE-LIB-01, done** in the charter's
  section 0.8. **ZINDARA-PROTEGE-01, accepted** as E12.
- **Commands name the runtime a person starts**: the four tools' usage and the three guides say `haro`.
- **The first guard written in Haro**: `zindara_narrated.haro`, 36 assertions (28 after E11b), about 7 s, each positive with
  a negative sibling. It loads the narration that Testoor's Haro guards share.

**Three things found on the way.**
- A guard chain was running while its library files were edited. Haro drops the library image, in
  silence, when any file of the library changes, so every child of the chain began compiling the whole
  library and the run became both slow and a measure of nothing. The chain was stopped and run again
  whole. **Finish the edits, rebuild the image, then run.**
- `Then()` does not compare two lists on Haro either: three assertions read `[ 1, 0 ]` expected and
  `[ 1, 0 ]` got, and failed. One value per assertion.
- `haro prefix` rebuilds the image every time it is called, in about 40 s, changed or not. A face cannot
  call it at every start; a `warm` verb that builds it only when stale is E13's.

**PX.** Fifteen guards are owned (`ls base/test/education/*_narrated.*`) and all fifteen were run, on `haro.exe`,
in the working tree and again in a fresh checkout of the commit a0e258ea8 (sparse, `core.autocrlf=true`,
CRLF on disk, its own library image and cache): 752 of 752 assertions, 436 s; and once more on the merge of main
(2471876c8; main had gained five commits that change library files, among them module 5 of the port): 752 of 752
assertions, 227 s on a quieter machine. The documentation gate was run once
(7 errors on main, none in this module's classes). Not run: Zindara's own gates
(they execute in its repository; its desk runs them on the commit this slice lands as) and the Atelier's
lessons court.

**Not claimed.** That a fresh checkout on Linux behaves the same; that the engine build used here
(`stzlib 5bb8697d2, C:/haro-engine`) equals `main`'s engine source (eight engine files changed since it was built; none is
loaded by this module); that a native reader has read "Zindara Village" in any language (moot after E11b); that the display
name of a course is a unit of the review coverage (it is not yet).

### E11b · The village leaves the program

The author asked, on the evening E11 shipped, why a village named Zindara sat beside the offering named Zindara: "Zindara
Village confuses me ... I think it should be removed from Softanza", adding that if testing needs a simulated world it
should belong to Testoor. The answer, from the files before anything was touched, and the word that followed ("remove"):

- **The village was a children's learning game, not a test tool.** Its source is Zin's `zinaland-game.html`, titled
  "ZinLand Junior -- Learn to Speak the Language of the World", "a village that runs on declarations"; its only mentions of
  simulation are its own prototype mocks (a fake download, a fake project scanner). Zin's `DEFINE SIMULATION_TEST` (a
  seed and timed faults) is a different construct, and Testoor's plan already adopts its vocabulary.
- **Testoor is not its home.** Testoor reads every test as a tour, runs them from one runner, and controls the clock and
  the seed. A simulated world for testing programs already exists as the service ports and sandboxes under `base/service/`
  and Testoor's clock, seed and declared faults; a visual game of it would be a face over those, never a village.

**Status: DONE, 2026-11-28.** Fourteen guards, 712 assertions, all green on `haro.exe` in a fresh CRLF checkout of
`4ad917279` (531 s; every guard this plane owns was run); the doc gate (`gate.haro`) reads OK with 0 errors. Not run:
Zindara's own gates (they execute in its repository) and the Atelier's lessons court. Main gained one commit before the
push (engine source for LU and QR; the guards run on the prebuilt Haro engine, so it cannot change them). What was
removed and what changed:

- **The course** `program/courses/zindara-missions/` (9 exercises, 95 files) and its manifest line; the program declares
  four courses. **The guard** `missions_narrated.ring` (32 assertions). **`stzCourse.DisplayName`**, which existed only for
  the village, and the four `course.<lang>.md` files. `zindara_narrated.haro` loses its fourth scenario (36 to 28).
- **The demo's seventh scene keeps its governance half** (a bank analyst's agent, refused until it states what it covers)
  and loses the child's Hausa mission: 19 claims proved, not 20; the script's row reads "Governance".
- **Skill ex-02, "ask before acting", lost its only foundation evidence**, and the spine says so: 24 skills backed, 1
  named and not written (`elementary-introduction/ex-01-02`). Mission 1 only counted distinct customers, so it was a
  loose proof of that skill in any case. Writing ex-01-02 would add an exercise to chapter 1 and so change what level s0
  asks (the desk guard states it), which is a decision for a later slice, not a side effect of a removal.
- **Files in the retired syntax**: 422 under `base/education` (467 before), 386 samples and promises (431).

**What it cost, said plainly.** There is no track for children under 12 (ratified as D3, ages 8 to 11). The protégé (E12)
does not need the village: it starts in the cooperative world. Other desks' text still names it, and each owns its own
edit: the site's education pages, Zindara's request `ZINDARA-PROTEGE-01` ("Zindara Village first") and its sweep net,
and the documentation system's generated `reference.json`, which regenerates from the doc blocks on its next export.

**Not claimed.** That the children's track is not wanted: it was removed because of the name and its Zin lineage, and a
new course in a world that is not a Zin game could carry it. Git history holds the course at `8f67cdc9c`.

### E12 · The protégé

The Principal approved it on 2026-11-13 (`ZINDARA-PROTEGE-01`, ledger line 344): the learner teaches a young Aïcha, a
knowledge base that answers, and is judged by which of the designer's questions it can then answer. The village was
to be its first world; it was removed on 2026-11-28, so it starts in the **cooperative** world, which has a page in four
languages and keeps the contract of a teaching world.

**Status: DONE, 2026-11-29.** Fifteen guards, 837 assertions, all green on `haro.exe` in a fresh sparse CRLF checkout
of `3475fcc5b` (this branch after it merged 32 commits of main; 224 s in all, 37 s of it the library image); the doc
gate (`gate.haro`) reads OK with 0 errors and no warning on the new class. Not run: Zindara's own gates (they execute
in its repository) and the Atelier's lessons court.

**The design, and the reason for each part.**

- **A harness exercise whose brain is data.** The submission is a plain `.zknw` file, the clerk's whole brain
  (`submits | zknw`, kind `protege-brain`). Nothing the learner types is run, so no one passes by printing the answers.
  `check.ring` is one line, `StzEduProtegeJudge("%SUBMISSION%", "%EXERCISE%")`; `%EXERCISE%` is a second placeholder of
  the harness text (the exercise's folder), added beside `%SUBMISSION%`.
- **The judge is `stzProtege.haro`** (the plane's first class born in Haro). It imports the file into a knowledge graph,
  forges the domain language model (`StzDlmQ`), asks each question, and prints `qN: answered` or `qN: not answered` with
  `asked:`, `says:` and `because:` beneath, then `law <relation>: taught`, `contradictions: none`, and `protege: taught`
  or `protege: not yet`. A brain that cannot be read is a verdict (`could not read what you taught`, a reason and a hint:
  a name in a fact is one word), not an error. Four malformed brains escaped it before a quote-escape bug was fixed;
  `\"` is not an escape in Haro, so the hint uses `Char(34)`.
- **The questions are facts of the exercise** (`q1 | about | hadiza`, `q1 | relation | grows`, `q1 | expects | cowpea`,
  `q3 | expects-not | granary-9`, `<id> | requires-law | part-of`), so a designer adds a question with no code. An answer
  counts when it holds every word expected and none refused, and no contradiction stands on its subject and relation.
- **Three exercises, one idea each.** prot-01 teaches facts (who grows what: amadou and issa millet, hadiza cowpea).
  prot-02 teaches a transitive law, a rule in the `ontology` section that the facts alone cannot give. prot-03 starts
  from a brain with one false line planted (`millet | stored-in | granary-9`, with a `unique` law): keeping both the false
  line and the true one is a contradiction the checker refuses, so the learner must replace it. Each carries wrong
  samples that must be refused and right samples that must pass, so the exercise proves itself.
- **The tutor asks the learner's question.** A refused question becomes a step the learner has not yet taken
  (`needs-step`, `seen-by` words in the file), and `gaps.<lang>.md` says what to look at, in the learner's language; a
  new `rest:` line catches any refusal no step names. The refusal sentences (`why-passed-protege`, `why-diverged-protege`)
  exist in four languages and show up to twelve raw lines of the verdict, because the display layer's normalisation had
  dropped the spaces after commas.
- **A course's own exercises are a unit to sign.** `ReviewUnits` now adds `exercises:<course>` for a course whose own
  exercises carry a task in the language, and the reviewer's sheet renders it. Governed-agents, kernel-puzzles and
  protege each add one, so each of French, Arabic and Hausa has **38 units, not 35**, none reviewed. The figure was
  corrected where it was written in the charter, the docs README and every doc block that held it.

**Measured.** `protege_narrated.haro` proves 106 claims in 20 s on the image, the review guard 70 in 9 s. The
protégé's guard builds every wrong and right sample of the three exercises, the four-language tasks and gaps, three
unreadable brains (a pasted program, a name with a space, an empty file) and one saved with CRLF line endings, a
tampered work file and the desk's exit codes 2, 0 and 1. A learner's submission on the library image costs 1.1 to 1.5
s.

**Four defects found on the way, each now a guard assertion.** `kind | protege` collided with `in-course | protege` (the
graph keeps one edge per node pair; the kind is `protege-brain`). `attempt | <step> | yes` for two steps raised for the
same reason (the node is `seen-<step>`). A name with a space ("amadou the farmer") is refused by the graph with
"Incorrect Id": the verdict now says why. A pasted program as a brain and an empty file are each a verdict, never run; a
brain saved with CRLF line endings is the same brain.

**Not claimed.** That a learner understood anything: the checker proves the file was read and the clerk's answers hold
the expected words. That the clerk has a voice: it answers in English, the language model's, in its own rule-made
sentences, and no model phrases them; the tutor and the refusals speak the learner's language. That the fr, ar and ha
tasks are good: they are drafts nobody has read. **Not run:** Zindara's own gates (they execute in its repository), the
Atelier's lessons court, the sheet in a browser. The three `check.ring` and three `promise.ring` files are the only
files in the retired syntax added (428 under `base/education`, 422 before); they move with E14.

**Left for later.** A verb that consults the clerk without recording an attempt (`learn consult`): Zindara has not asked,
and it is built in E13 only if it does. A protégé in the restaurant or school world. A second kind of misconception
(a false rule, not a false fact).

## D. The demo script, 15 minutes

| Minute | What the decision maker sees | What proves it |
|---|---|---|
| 0–2 | **Zero install.** A USB folder is copied and the page is opened. | the folder holds `ring.exe`, the engine DLL, stzlib and the program. Nothing is installed. (In the browser: after E1b.) |
| 2–4 | **In their language.** The course is switched to French, then to Arabic (right to left), then to Hausa. | the same cells run in each language |
| 4–6 | **On their own world.** The bank overlay is dropped in, and the same chapter now answers about the bank's products. | E1a point 4 |
| 6–8 | **Nothing is faked.** A wrong answer fails, and the right one passes. | the checker, in a fresh process |
| 8–10 | **A tutor that asks.** A vague question gets a question back, and "just tell me the answer" does not work. | the tutor scenes |
| 10–12 | **Safe AI.** A student's agent tries to delete the folder. It proposes, the gate refuses, and the plan shows exactly what it would have done. | `GiveWorkbench`, `stzAgentGraph.IsSound` |
| 12–14 | **Governance.** A bank analyst's agent is declared, and the court refuses it until it states what it covers. (The child's mission that shared this scene was removed in E11b.) | one guard, one runtime |
| 14–15 | **They own everything.** `git diff` on a learner's `progress.zknw`. | plain text |

## E. Requests to other planes (routed through Central)

| ID | To | Ask | Blocks |
|---|---|---|---|
| `EDU-BROWSER-STZ-01` | ringscript | Run a stzlib cell in a browser from a folder: the engine in the wasm or Ring fallbacks for the slice's calls, a baked stzlib subset, and an offline `file://` loader (the inlined wasm is untested) | E1b and the browser half of E2 |
| `EDU-PROMISE-RING-01` | stzlib-general (owns base/meta; placed by Central 2026-09-28) | Take ownership of the Ring port of the `promises.py` matching rules once education has written it | nothing; this prevents drift |
| `EDU-NARRATION-01` | stznarrations | Note the chapter conventions (recap, exercise reference, runs-where) for the `.narration` migration | nothing now |
| `EDU-HAUSA-LIST-01` | stzlib-general (owns base/natural; placed 2026-09-28) | Add list vocabulary to the Hausa pack (`jeri` for OBJECT_LIST; `cire maimaitattu` for METHOD_REMOVEDUPLICATES), with a Hausa-speaking reviewer. Until then, `EduPrepareLanguage("ha")` merges these words at run time through `StzAddNaturalLanguage` | nothing; the supplement retires when the pack has the words |
| `EDU-RUNPATH-01` | stzlib-binary (the call is an engine call; placed 2026-09-28) | `StzEngineSystemRunXT` refuses a quoted program path, so a Ring executable installed under a path with a space cannot be run | learners whose Ring is installed under a path with a space |
| `EDU-SCOPE-01` | central | Register the plane's paths in `SCOPES.md` | **DONE by Central, 2026-09-27** |
| `EDU-LICENCE-01` | author | Name the licence for course content before anything ships. This was already raised by the compass. | **DECIDED 2026-10-05** on the author's delegation: the repository's MIT licence, no second instrument (charter §8). The author may replace it before the first institution ships |
| `EDU-INSTALL-01` | (returned to this plane by Central, 2026-09-28) | Put `tools/learn.ring` and `tools/build_reader.ring` on a learner's path | **DECLINED as premature, 2026-10-05**: see E9 |

## F. Risks

| Risk | Mitigation |
|---|---|
| RingScript never runs stzlib at acceptable size or cold start (stzlib loads 277 files) | Desktop-first is fully honest under law 2. The browser gets core-Ring cells plus the runs-where mark. Measure the cold start in E1b before promising a demo in the browser. |
| The quality of Hausa and Arabic prose | Translations are data files with a named reviewer each. A guard proves that the cells run. Only a person can prove that the prose is good, and the plan says so rather than implying otherwise. |
| `.zknw` is too weak to serve as a manifest (it has no order) | The fallback in `CHARTER.md` §5.2 costs nothing |
| Checking an exercise in a fresh process costs 2–3 s of cold start | A one-process checker for trusted guard runs. The fresh process is used for learner code only. Measured in E1a. |
