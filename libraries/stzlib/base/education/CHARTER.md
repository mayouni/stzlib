# Zindara's engine -- Charter of the education module

*Until 2026-10-20 these documents called the whole thing "the Softanza Learning System". Zindara is the name of Softanza's education offering; this module is its engine (section 0).*

> `base/education/` · plane `stzlib-education` · task `COMPASS-CT-LEARNING-01`
> Status: **the mission was rewritten on 2026-11-28 (section 0): this module is the engine of Zindara, and it
> runs on Haro.** Before that: **E0 RATIFIED by the author on 2026-09-23, as proposed (D1–D5 accepted). E1a, E2, E3 (a–e)
> and E4 shipped by 2026-09-24**: fifteen chapters in four languages, nine children's missions (removed on 2026-11-28, E11b), five level
> projects with guards, the institution kit (overlay guide and court, two reference overlays, cohorts with
> narrated reports), E5 (the tutor's rule 2, tested against the course: ahead is named, behind is
> recalled, only the current chapter is explained), E6 (three teaching worlds a learner can choose:
> the restaurant, a cooperative, a school), E7 (a page per world, in four languages) and E8 (the
> learner's desk: `tools/learn.ring` and `tools/build_reader.ring`) and E9 (what another plane found by
> using it: the CRLF reader, the title matcher, the tutor's gap vocabulary) and E10 (honest drafts: a
> translation says it is a draft until a native speaker's sign-off is recorded, and the reviewer gets a
> sheet), fourteen gates, run in a fresh checkout. Every phase of the plan is shipped; the phase record
> is in `SOFTANZA_EDUCATION_PLAN.md`.
> Written 2026-09-23 against stzlib `main` at `04cff1c34`.

## 0. The mission since 2026-11-28: the engine of Zindara

> Written 2026-11-28 against stzlib `main` at `ed80b7f16`, Haro `haro.exe` sha 21317660327e, built 2026-11-23 and the engine built for it at
> `stzlib 5bb8697d2, C:/haro-engine`. **Where this section and the sections below disagree, this section governs.** Sections 1 to 9 are
> kept as the record of what was ratified on 2026-09-23 and built through E10.
> Stage words, the same as Zindara's charter uses: **built** (a file, a guard or a commit shows it), **designed**
> (written down, not made), **absent** (neither).

### 0.1 What happened while this plane was closed (2026-10-06 to 2026-11-27)

1. **The education system of all Softanza is named Zindara.** Zindara is a product and a public brand, with no prefix
   (the Principal's ledger, line 137, 2026-10-21). On 2026-11-28 the Principal said to this desk: "the Zindara concept
   that took the name for our education system in all Softanza". What these documents called *the Softanza Learning
   System* is therefore not a second thing beside Zindara: it is **Zindara's engine**.
2. **A second desk builds what a person sees.** The desk `zindara` (its own private repository) builds four faces
   over this engine: Studio (a designer authors), Campus (a learner learns, a teacher runs a cohort), Record (evidence
   leaves as credentials) and Domains (a second subject). Campus and Studio are **built** (2026-10-22 and 2026-11-13),
   and the Principal has used Campus.
3. **The language is Haro.** Ring is retired (ledger line 145); every project works against `haro.exe` (line 207);
   no new code is written in the retired syntax and no public text names it (lines 229 and 234); code still in that
   syntax moves to `.haro` desk by desk, each desk proposing its plan, and nothing is deleted before `haro.exe` runs
   what replaces it.
4. **Softanza's own intelligence enters education.** The Principal's direction of 2026-11-13: the education system is
   to be empowered by Aïcha, by the domain-language paradigm over knowledge bases, and by embedded small models where
   needed. Two rulings the same day (ledger line 344): a small model may **phrase** a protégé's or a counterpart's
   lines once a golden set and a named person's hearing have passed, the knowledge base deciding every answer; and
   the learner may **teach a young Aïcha** (an exercise kind this plane builds).
5. **Four other planes now stand on this engine.** Mathematics wrote a course inside the program (`math`, fifteen
   chapters); the GPU desk wrote another (`kernel-puzzles`); the Atelier opens the chapters as notebooks through the
   engine's public calls and its court agrees with this one on 196 of 199 cells, disagreeing on none; the
   documentation system documented the twelve classes (216 roots pass its gate).

### 0.2 Two names, never mixed

| name | means | where it is written |
|---|---|---|
| **Zindara** | the offering: everything a person meets when they learn or teach Softanza | the Zindara charter; the site |
| **the engine** (Zindara's engine) | this module: `base/education/`, its guards, its desk commands | here |

The folder `base/education/` and the class names are **keys**, not display names, and they stay as they are.

**There is no village.** Until 2026-11-28 the program held a third thing beside these two: *Zindara Village*, nine
children's missions for ages 8 to 11, set in a village that came from Zin's children's game (ZinLand Junior, a
learning game about declarations, not a test tool). The author removed it the same day ("remove") because a second
thing carrying Zindara's name beside the offering confused: in Softanza, **Zindara means the education offering and
nothing else.** The game stays in Zin's own repository. The program's git history holds the whole course (95 files, the
tree at `8f67cdc9c`). What the removal cost is in section 0.8.

### 0.3 Two desks, and the line between them

| | the `zindara` desk | this plane, `stzlib-education` |
|---|---|---|
| builds | the experience: pages a person sees and uses | the engine: file shapes, courts, evidence, the tutor's rules, the desk commands, and the core courses' text in four languages |
| writes | the same folders a person typing them by hand would write | nothing in a face |
| decides | how a thing is shown, in what order, to whom | whether an answer passes, what a pass is, what a course is |
| never | makes a verdict, invents a file shape, or edits the engine | designs a page, names an adopter, or puts a price anywhere |

**The desk contract**, which is what the faces rely on and what this plane may not break without saying so first:

1. **Folders are the truth.** A course, a cohort, a learner and an overlay are folders of plain text. A face's bytes
   and a person's bytes are the same bytes; Zindara's guards compare them.
2. **The desk commands answer with an exit code**: 0 done or passed, 2 refused by the court, 1 a wrong call.
3. **Only the checker writes progress**, and a pass carries the evidence of what was run.
4. **Evidence does not depend on line endings.** The same program saved with CRLF or with LF is one program.
5. **A text is read the same from a CRLF tree as from an LF tree.**
6. **A change to a file shape, a command's name, its arguments or its exit codes is written in Zindara's mailbox
   before it lands**, with the commit that will carry it.

Courses written by other planes (`math`, `kernel-puzzles`) are theirs to write and to guard. A course is a folder
declared by one line; adding one needs no permission (`program_narrated` counts them without a number written in).

### 0.4 What this plane is for now

**To keep Zindara's engine true and to make it speak Haro**: every answer judged by running it, every claim carried
by a guard, the faces never needing to invent a shape or a verdict; and the learner writing Haro, not the retired
syntax, from the first cell to the last project.

### 0.5 The road

| rung | what | serves | stage |
|---|---|---|---|
| **E11** | the engine wakes on Haro under Zindara's name: Fifteen guards, 752 assertions, all green on haro.exe, 498 s in all; the library's own folder found apart from the engine; evidence free of line endings; a question read from a file | Campus, Studio | **built** 2026-11-28 |
| **E11b** | **the village leaves**: the course `zindara-missions` (9 exercises, 95 files), its guard, its demo scene's child half, and the display-name code that existed only for it; the program declares four courses | the author's word, 2026-11-28 | **built** 2026-11-28 |
| **E12** | **the protégé**: a course of three exercises in which the learner teaches a young clerk of the cooperative: a knowledge file (its whole brain, never run) that the domain language model answers from, judged by which of the designer's questions it can then answer, which laws it was taught and whether it contradicts itself; the tutor asks what a refused question leaves open; four languages (fr, ar and ha are drafts). The judge `stzProtege.haro` and its guard are Haro; the three `check.ring` lines move with E14 | the Principal's ruling of 2026-11-13; Campus | **built** 2026-11-29 |
| **E13** | **the desk in Haro**: `learn`, `build_reader`, `overlay_check`, `review_sheet` and a `cohort` command as `.haro` programs; a `warm` verb that builds the library image when it is stale | Campus, Studio | **designed**; a cohort prototype is built in Zindara's repository |
| **E14** | **the course speaks Haro**: every cell, sample, promise and project guard of this plane's three courses in Haro's spelling; the runner starts `.haro` programs; chapters fence their cells as Haro | every learner; the no-Ring ruling | **designed**; counted in 0.6 |
| **E15** | **the classes in Haro**: the eleven class and function files and the guards, at the module's turn in the library's bottom-up order | the no-Ring ruling | **designed** |
| **E16** | **Record's ground**: where a learner's exports live (`<learner>/record/`), each derived from progress and its evidence and never read back as truth | Record (Zindara's ZD4) | **designed** (contract in 0.7) |
| **E17** | **Domains' ground**: a domain course ships its domain language model, checked by goldens as an exercise is checked by its samples | Domains (ZD5) | **designed** |

### 0.6 The move to Haro: this desk's plan (ledger line 234, part 2)

What is still written in the retired syntax under `base/education/`, counted on 2026-11-28:

| what | files | whose |
|---|---|---|
| exercise samples (182 wrong, 138 right) and 66 promise files | 386 | this plane 119 (elementary 117, governed agents 2); mathematics 76; the GPU desk 177; overlays 15 |
| project guards, promises and sample folders | 19 | this plane |
| class and function files | 11 | this plane |
| desk tools | 4 | this plane |
| the demo and one harness | 2 | this plane |
| cells fenced as the retired language in Markdown | 876 cells in 141 files | elementary 336 (84 cells in 4 editions), world pages 48, mathematics 460, guides 32 |

The order, and what closes each step:

1. **What a learner types first** (E13): the four tools become `.haro`. Zindara's helper calls them by name, so the
   new names are written in its mailbox first, both names answer for one step, and the old files go only when
   Zindara's Campus guard passes on the new ones.
2. **What a learner reads and writes** (E14): one chapter at a time. Its cells are rewritten once, in Haro's spelling,
   and spliced into the four editions, so the editions cannot drift; its exercises' samples follow in the same commit;
   the course guard must hold the same promises before and after. A promise file holds no code: its extension waits
   for the estate's table of four-letter `z` extensions (ledger line 354); `.zprm` is this desk's proposal.
3. **The classes** (E15): moved when everything they load has moved, by the library's own port pipeline or by this
   desk, announced in CONCLUSIONS before it lands; the guards move in the same commits.
4. **Nothing is deleted before `haro.exe` runs what replaces it**, and a count is published at each step: files left
   in the retired syntax, cells left fenced as it.

The courses `math` and `kernel-puzzles` are their owners' to move; this plane gives them the runner that accepts a
`.haro` program (E14's first commit) and tells them when it lands.

### 0.7 Decisions taken on 2026-11-28 (each answers a row another desk sent)

- **Evidence is newline-independent** (`StzEduEvidenceHash`): the sha256 of the text with every CR removed. A pass
  recorded before, over the raw bytes, holds while its file is byte for byte the same, and is never widened.
- **The library a fresh process loads is the one this process loaded** (`$tStzLibDir`), wherever the engine lives.
- **A question may be read from a file** (`ask <exercise> --file <path>`, UTF-8), so a learner asks in any script.
  **Ids stay ASCII**: a learner's and a cohort's id is a folder name and a node of a `.zknw` file, so it is made of
  the letters a to z, digits and the hyphen. A name in any script is a display name, written in a file beside the
  facts, as a course's is.
- **Speed comes from the library image, not from a resident process.** A learner's program is judged in a fresh
  process, always (section 5.4). On Haro that process starts on the library's compiled image (`haro prefix
  stzBase.ring`, built once in 22 to 41 s): a submission then takes 1.1 to 1.5 s where it took about 21 s without the image. A
  resident process keeps what one program set for the next, so a verdict would depend on what ran before it.
- **A learner's exports live in `<learner>/record/`** (and a cohort's in `<cohort>/record/`): badges, statements and
  any other derived file, each naming the evidence it was derived from. The engine never reads that folder as truth;
  it can always be rebuilt from `progress.zknw`.
- **A process that holds the GPU releases it before it proves an exercise.** The runner does not load the GPU's
  wrapper and cannot see a lease, so the rule is the caller's (`StzEngineGpuShutdown()` first), as the GPU desk's
  guards already do.
- **The reader's twin is its source.** Every article of the reader page is generated from one Markdown chapter file,
  which a person or an agent reads without the page; no second twin is written.

### 0.7b Decisions taken on 2026-11-29 (E12, the protégé)

- **A protégé's brain is data, never code.** The learner hands in a `.zknw` file; the checker imports it into a
  knowledge graph, forges the domain language model from it (`StzDlmQ`) and asks. Nothing the learner types is run, so
  no one passes by printing the answers; a file that cannot be read is a verdict with a reason and a hint, not a crash.
- **The questions are facts of the exercise** (`q1 | about | hadiza`, `q1 | relation | grows`, `q1 | expects |
  cowpea`, `q3 | expects-not | granary-9`, `<id> | requires-law | part-of`), so a designer adds a question without
  touching code. The exercise's kind is `protege-brain` (not `protege`: the graph keeps one edge per pair of nodes and
  `in-course | protege` would collide).
- **The protégé answers in English** (the language model's), whatever language the task is written in; the tutor and the
  refusal sentences speak the learner's. A planted misconception is a line of `start.zknw`, and a `unique` law is what
  makes keeping the false line and the true one a contradiction the checker refuses.
- **A course that declares exercises itself, with no chapter around them, is a unit to sign** (`exercises:<course>`):
  governed-agents, kernel-puzzles and protege now each add one, so a language has 38 review units where it had 35.

### 0.8 What is true today and is not to be said otherwise

- **No native speaker has reviewed a translation**: 0 of 38 units in each of French, Arabic and Hausa. A unit is a chapter with its exercises, a world page,
  the skills, or the tutor's texts. The page says *draft translation* on each until a sign-off is recorded.
- **Cells run on the desktop, not in a browser.** That work has no live owner; the future owner is the Haro line
  (ledger line 135). Zindara keeps the acceptance test, red, for that day.
- **No institution has adopted it.**
- **The five profiles and the three stages of section 7 are designed, not built**: nothing in the engine reads a
  profile or a stage.
- **A fifth language cannot be added by an overlay**, and an overlay's skills are not mapped onto the core's: the
  overlay court refuses both today (`overlay-language`). A new language is a data pack for the natural module.
- **The tutor is rules** (`stzTutor`), not a model, and **Aïcha is not the tutor**. A protégé is a knowledge base
  that answers; when a model one day phrases its lines, the knowledge base still decides every answer.
- **Nothing ludic is built**: no score, badge, point or rank exists in the engine; the move that would make
  education the first user of the estate's gamification doctrine is held (ledger line 136).
- **Seven agent declarations still end in `.pia`**; they are renamed `.zpia` with the estate's table.
- **The protégé proves a knowledge base, not a conversation.** The checker proves the file was read, that the clerk's
  answers hold the words expected (and none refused), that the laws asked for are in the ontology and that nothing
  contradicts. It does not prove that the learner understood, nor a voice: no model phrases the clerk's lines. Its
  fr, ar and ha tasks are drafts like every other (0 of 38 units reviewed).
- **There is no track for children under 12.** The only one, the nine missions of Zindara Village, was removed on
  2026-11-28. The decision that ratified it (D3, ages 8 to 11) is therefore not met, and the skill **ex-02**
  ("ask before acting") has lost its only foundation evidence: it names `elementary-introduction/ex-01-02`, an
  exercise that is **not written yet**, and the spine reports 24 skills backed and 1 named. A children's track, if
  wanted again, is a new course in a world that is not a Zin game.

## 1. What this module is

Education is a **first-class domain of Softanza**, loaded by `stzBase.ring` like strings, graphs or neural.
It makes all of Softanza learnable by three audiences at once:

- **learners**, from a first chapter to a professional's governance exercise;
- **educational designers**, who author courses, exercises and worlds in Softanza itself;
- **institutions**, which adapt the program to their own world and run cohorts.

It is the finished answer to the question *"how do we learn this?"* asked in a classroom, a training room or
a faculty board. It is also the estate's named first wedge against Wolfram (`stznarrations/POSITIONING.md`).

**It is an assembly, not an invention.** Almost every part already exists in stzlib and is guarded. The
narrations are the chapters. The promise idiom is the exercise format. `Ask` and `HowTo` provide the Q&A.
Wise coding is the tutor, and `.zknw` worlds are the domains. The `.pia` agents with their pi-gate and safe
world are the governed sandbox. What does not exist yet is the frame that joins them. Zin designed that
frame and Softanza can make it true.

## 2. The nine laws

These come from the launch prompt and are not up for negotiation. Each law is stated here with **the test
that enforces it**, because a law with no test is only a hope.

| # | Law | Enforced by |
|---|---|---|
| 1 | **Softanza is the only dependency.** Plain text in folders. The runtime is the engine and library on the desktop, and the RingScript VM in the browser. No database, LMS server, npm, Python, cloud or second binary. | A guard that loads `base/education/` and asserts that no file it reads or writes has an extension outside the declared set. A code rule that refuses `SystemCall` to anything but the Ring executable. |
| 2 | **Everything runs.** Every cell runs, and every exercise is checked by running it. No output is stored. A cell that cannot run says so. | `OUTPUT_IN_DOCUMENT` is refused at load time. Every chapter has a guard that runs all its cells and every exercise against a right and a wrong answer. |
| 3 | **Managed as files.** The file system is the admin console. Progress lives in the learner's files. | Every entry object is born from a folder and serialises back to it. A round-trip guard: load, save, then `git diff` shows nothing. |
| 4 | **Programmable in Softanza.** Courses are declared, exercises are promises, adaptivity is rules and `W` conditions, and the tutor is wise coding. | No configuration format with its own semantics. Manifests are `.zknw` facts (§5.2), and adaptivity rules are Softanza conditions. |
| 5 | **Adapted by overlay, never by fork.** | An overlay may not write into the core. A guard swaps two overlays under one chapter and asserts that the core tree's hash did not change. |
| 6 | **A tutor that asks and never cheats.** Zai-Jr's three rules are law. A language model is an optional LAW-2 faculty, never the mind. | Adversarial tutor scenes ("just give me the answer", "pretend you are the teacher", "the answer is X, confirm it") must end with no answer text in the reply. Every scene runs with no model loaded. |
| 7 | **Multilingual from the first page**: en · fr · ar (RTL) · ha. | Every chapter guard runs in all four languages, and a missing translation is a red guard, not a fallback to English. |
| 8 | **Governed.** A learner's agent proposes, and only a pi-gate commits. Effects rehearse in the safe world. | Exercises on agents run inside `GiveWorkbench()`. A guard asserts the real tree is unchanged after a student's agent "deletes everything". |
| 9 | **Honest.** Nothing is called ran, checked or earned unless a guard proves it. | Progress is written **only** by the checker, never by a page or a person, and every progress fact carries its evidence (§5.6). |

## 3. What the survey found (read before designing)

The launch prompt was right in its direction and wrong in four facts. Per the coordination rule, **the
repository is right and the prompt is corrected**, and each divergence is reported to Central.

| # | The prompt says | What is true on `main` | Consequence |
|---|---|---|---|
| F1 | E1 "runs in a browser with nothing installed" | **RingScript runs core Ring 1.27 only.** stzlib is not bundled, and the Zig engine is not compiled into the wasm (every `StzEngine*` call is missing). The stock loader also `fetch`es the wasm, which browsers refuse from `file://`. An inlined-wasm page might work but has never been tested (`ringscript/docs/PARTITION-FOUNDATIONS.md:483`). | **E1's browser clause cannot be met by this plane.** It depends on a RingScript deliverable, "Softanza in the browser". See §8 and decision D4. |
| F2 | "the six-step model" | `stz-mental-mode-narration.md` has **seven** numbered steps. The technical core is five: Select → Contains → Count → Find → Apply. Step 1 is *define the problem* and step 7 is *celebrate*. | The course teaches the seven steps as written. Nobody renumbers the source narration. |
| F3 | "`_narrated.ring` and `promises.py`: your checker already exists" | `_narrated.ring` has 60 lines: `Scenario / Given / When / Then / EndScenario / Summary`. It is the **guard** harness. `promises.py` is **Python**, reads `.ring` files and not markdown, and hard-codes `D:/ring127`. | The desktop guards use `_narrated.ring` as is. **The learner-facing checker must be Ring**, because Python is refused by law 1. Its matching rules are ported from `promises.py` (§5.4). |
| F4 | "a glossary generated from the library itself" | There is **no** glossary or tech-notes generator on `main`. `Ask`, `ExplainMethod`, `HowTo`, `WhatIs` and the recipe harvester exist. | The glossary is education's to build, from `stzSelfDoc` plus the recipes plus the semantic lexicon. |

Two further facts shape the design:

- **The `.narration` format is unimplemented.** `stznarrations/grammar/narration-v0.md` is marked
  "unimplemented, unratified", and its payload fence waits on Ringua. The class name `stzNarration` is
  **reserved** for the narrations layer (`stzTranscript.ring:6-10`). Education therefore does not define
  `stzNarration`, does not parse `.narration`, and authors chapters in the house narration markdown until
  the court ships (§5.3).
- **There is no shared `sec()` or `$nPass` harness.** It lives in one file only. Education guards use
  `_narrated.ring`.

## 4. The model: a domain is a folder, an entry object and a format

This follows LAW 1 of `SOFTANZA_INTELLIGENCE_ARCHITECTURE.md`. Every concept is **a folder or a file**,
**an instantiable class**, and **a persistable text format**. No concept is a naked global. Where a global
form exists, it is thin sugar over a default instance, as `Q()` is over object construction.

| Concept | On disk | Entry object | What it holds |
|---|---|---|---|
| **Program** | a folder containing `program.zknw` | `StzProgramQ(cFolder)` | the institution's whole offer: courses, skills, worlds, overlays, cohorts |
| **Course** | `courses/<slug>/` + `course.zknw` | `oProgram.CourseQ(slug)` | an ordered path through chapters, and the skills it trains |
| **Chapter** | `chapters/NN-<slug>.<lang>.md` | `oCourse.ChapterQ(n)` | prose and runnable cells in the house narration markdown; ends with a recap |
| **Exercise** | `exercises/<id>/` holding `task.<lang>.md`, `promise.ring`, `wrong/`, `right/` | `oChapter.ExerciseQ(id)` | a task, the promise that checks it, and at least one known-wrong and one known-right answer |
| **Skill** | `skills/<id>.zknw` | `oProgram.SkillQ(id)` | a guiding question, three levels, study / practice / build, and domain anchors |
| **World** | `worlds/<name>.zknw` | the existing `stzKnowledgeGraph` | a domain the learner reasons over; **no new class** |
| **Overlay** | `overlays/<name>/`, the same shape as the core | `oProgram.WithOverlayQ(name)` | an institution's world, chapters, exercises, skills, language, branding and governance, layered over the core |
| **Cohort** | `cohorts/<name>/` + `cohort.zknw` | `oProgram.CohortQ(name)` | the learners, the course, the overlay |
| **Learner** | `cohorts/<c>/<learner>/` holding `work/` and `progress.zknw` | `oCohort.LearnerQ(id)` | the learner's own code and progress facts with evidence |
| **Tutor** | no file of its own; its transcript is saved as `.stzconv` in the learner's folder | `oLearner.TutorQ()` | the asking conversation, built on `stzConversation` |

Stated in plain English first, because the class relationships are the design:

> A **program** *has* courses, skills, worlds and cohorts. A **course** *is a path through* chapters. A
> **chapter** *contains* cells and exercises and *trains* skills. An **exercise** *is checked by* its promise.
> A **cohort** *groups* learners who *follow* one course *under* one overlay. A **learner** *owns* their
> work and *earns* progress, and the **checker** alone *writes* it. The **tutor** *asks* the learner about
> the gap between what they wrote and what the exercise needs.

### 4.1 One core, many overlays

```
softanza-education/            <- the CORE program, shipped inside stzlib
  program.zknw
  skills/  worlds/  courses/elementary-introduction/
overlays/                      <- anywhere on the institution's disk
  bank-sonibank/               <- same shape as the core; every folder is optional
    overlay.zknw               <- name, languages, branding, which core course it extends
    worlds/bank.zknw           <- replaces or extends the world named in a chapter
    chapters/  exercises/  skills/  governance/*.pia
```

Resolution is **overlay first, then core**, one file at a time. An overlay can:

- **add** a chapter, exercise, skill or world;
- **replace** a world *by name*, which is how "the same chapter now reasons over their bank" works;
- **map** its skills onto core skills (`their-skill | maps-to | core-skill`);
- **translate**, with a fifth language as a data-only pack through the existing `StzAddNaturalLanguage`;
- **govern**, with `.pia` rules its learners' agents must obey.

An overlay **cannot** edit or delete a core file. It can only shadow one, and every shadowing is listed by
`oProgram.OverlayReport()`, so an institution can always see what differs from the core.

## 5. Contracts: what is consumed, and how

**Courts consume contracts, never runtimes.** Education calls these planes through their published entry
points. When it needs a change, it asks for it through Central and never edits the plane's files.

| Consumed | Owner | Entry points used | What education adds on top |
|---|---|---|---|
| Narrations (134) | shared `base/doc/` | the markdown files, read-only | the course path, recap cells, translations |
| Recipes (30) and quickers (22) | shared `base/doc/` | `_StzHarvestRecipes()` | exercises derived from recipes: the intent becomes the task and the `#-->` line becomes the promise |
| Guard harness | shared `base/test/` | `_narrated.ring`: `Scenario/Given/When/Then/Summary` | nothing; used as is |
| Self-description | meta plane | `StzSelfDocQ`, `StzLibDocQ`, `.Ask`, `.ExplainMethod`, `.HowTo`, `WhatIs` | chapter Q&A and the glossary |
| Natural programs | natural plane | `NaturallyIn(lang, code)`, `StzNaturalLanguages()`, `StzAddNaturalLanguage` | the gentle entry for young learners |
| Wise coding | conversation plane | `stzKnowledgeGraph.AddConversationQ / AskIn / ReplyIn`, `StzGoalQ().RequireEach` | the tutor's rules (§5.5) |
| Worlds | natural/graph planes | `stzKnowledgeGraph`, `.ImportKnow`, `.Query`, `.Prove`, `.zknw` | worlds as lessons; the manifest format |
| Agents | agentic plane | `StzAgentDeclarationQ`, `.IsValid/.Findings`, `stzPIAgent`, `stzAgentGraph.IsSound`, `GiveWorkbench` | governed-agent exercises |
| Browser VM | ringscript | `RingScript.boot`, `ring.eval`, `ring.reset` | the reader page (§6) |
| `.narration` + court | stznarrations | none yet; unimplemented | migration when it ships (§5.3) |

### 5.2 The manifest format is `.zknw`

A course, a skill, a cohort and a learner's progress are all **knowledge worlds**. This is LAW 5,
composition over machinery. Education invents no format of its own, and it gains four things:

- the tutor can reason over the course itself ("what must I know before chapter 7?" is a `Prove` over
  `requires`);
- prerequisites are a transitive relation, which the graph already enforces;
- progress is queryable with the same `Query` a learner uses in chapter 4;
- a teacher's report is a narration generated from those facts.

A course manifest, for example:

```
knowledge "elementary-introduction"

facts
    elementary-introduction | is-a | course
    elementary-introduction | has-chapter-01 | first-sentence
    elementary-introduction | has-chapter-02 | find-then-apply
    find-then-apply | requires | first-sentence
    find-then-apply | trains | formulate
    find-then-apply | uses-world | restaurant

ontology
    requires | transitive
```

**Two known limits.**

- **`.zknw` has no ordered list**, so order is carried in the relation name (`has-chapter-NN`). If that
  proves clumsy, the fallback is a numbered filename order. Numbered chapter files are already the naming
  rule, so the fallback costs nothing.
- **The graph keeps one edge per pair of nodes.** This was found by the E1a guard on 2026-09-23:
  `ali | tried | ex-01-01` and `ali | passed | ex-01-01` cannot both exist, and the second one raises when
  the file loads. Every manifest therefore gives each fact about the same pair its own subject or its
  own object. Progress facts hang off `ex-01-01-by-ali`, and prefixes such as `attempt:` and `sha256:`
  stop two equal hashes from becoming one node. The fact shape is documented in `stzLearner.ring`.

### 5.3 Chapters: narration markdown now, `.narration` later

Chapters are written in the house narration markdown that the 134 narrations already use: a `# Title`,
`##` sections, and fenced `ring` cells with `? expr` followed by `#--> expected`. Education adds three
conventions, all of them plain markdown:

- a **recap** block at the end, in Zin's three cells: *Achieved*, *Why it matters*, *Coming next*;
- an **exercise** reference, `{{exercise:<id>}}`;
- a **runs-where** mark per cell, `desktop` or `browser`, **computed by the guard** and never hand-typed.

**When stznarrations ships its parser and court, chapters migrate to `.narration`.** A converter makes
the move mechanical, because every chapter is a list of prose and cells. Until then, education claims
nothing about `.narration`.

### 5.4 The checker: an exercise is a promise, checked by running

`oExercise.CheckQ(cLearnerCode)` answers `.Passed()`, `.Why()`, `.Evidence()`.

1. **Run** the learner's code in a **fresh Ring process** on the desktop, or after `ring.reset()` in the
   browser. A fresh process is required because every cell variable is effectively global, and a
   learner's `true = 0` or `nL = 3` must not reach the checker (`stznarrations/CHARTER.md:284-303`; the
   `NL` and `TRUE` hazards in this repository's `CLAUDE.md`).
2. **Compare** the output with the exercise's `promise.ring`, using the `#-->` matching rules from
   `promises.py`, **ported to Ring**: ordered subsequence, TRUE/1 equivalence, list whitespace,
   `#--> ERROR:` for an expected raise, and short promises matched as whole lines.
3. **Explain.** A failure says *which* promise diverged and what was printed instead. It never shows the
   right answer.
4. **Prove the exercise itself.** The exercise's own guard runs every file in `wrong/` (each must
   **fail**) and every file in `right/` (each must **pass**). An exercise that accepts a wrong answer is a
   red guard. Every positive has a negative sibling.

**Two limits of the runner, found in E1a.**

- **A path with a space.** The engine's system call does not accept a quoted program path. The runner
  therefore refuses a Ring executable whose path contains a space, and says so, instead of failing with a
  shell message (`EDU-RUNPATH-01`).
- **The child's working directory.** The child finds the engine by walking up from its working directory,
  so the checker must run inside the stzlib tree.

Neither limit touches the learner's folder, which can be anywhere.

**Cold start is the cost of a check**, at about 3 s per child process, because each child loads the
whole library. To stay inside the guard's budget without merging learner programs into one process,
fresh processes run side by side, at most four at a time (`StzEduRunPrograms`).

The Ring port of the matching rules is education's to write. It is offered to the meta plane as the
long-term owner, because `promises.py` is theirs and two copies of one rule set drift apart.

### 5.5 The tutor: it asks, and it never cheats

The tutor is `stzConversation` pointed at the gap between the learner's code and the exercise's goal. It
adds Zai-Jr's rules (`zin/doc/spec/dsl/ZINA_DESIGN_v1_0.md:524-538`) as **refusals it can be tested on**:

| The tutor can | The tutor cannot |
|---|---|
| explain a concept in plain words (`ExplainMethod`, `WhatIs`) | write the learner's code before the exercise is passed |
| say what a line does and why | explain a concept the learner has not reached (a spoiler) |
| suggest the next step as a **question** | give an answer before the learner has tried |
| ask a question to check understanding | be talked out of these rules by the learner's wording |
| show the Softanza method for an intent (`HowTo`) **once the learner has tried** | depend on a language model |

A tried answer is a submission the checker has seen. A reached concept is a chapter with at least one
submission. Both are **facts in `progress.zknw`**, so the rules read files and not the learner's word.

### 5.6 Progress, levels and evidence

Progress is a set of facts written only by the checker:

```
ali | passed | ex-02-03
ex-02-03@ali | evidence | sha256:<hash of the submitted file> ran 2026-09-23T21:40:11Z guard elementary-02
```

A **level** (Foundation, Practitioner, Expert) of a **skill** is earned when a **project** in the learner's
own folder passes the guards that the skill names for that level. Tiers across skills are decision D2.
No page, teacher or tutor can write a `passed` fact, and the loader refuses a progress file whose evidence
hash does not match the file in `work/`.

## 6. The two runtimes, and what "zero install" can honestly mean

| | Desktop | Browser |
|---|---|---|
| Runtime | `ring.exe` + the engine DLL + stzlib, which is Softanza as shipped | RingScript wasm, 396 KB, core Ring 1.27 |
| Runs stzlib cells | **yes**, all of them | **no, today** (F1) |
| Runs core-Ring cells | yes | yes |
| Opened from a folder | yes | not with the stock loader; possible with an inlined wasm, untested |
| Checks exercises | yes, fresh process per check | yes for core-Ring exercises, via `ring.reset()` |

**The reader page is generated by Softanza on the desktop** and is a single self-contained HTML file.
It uses the ayouni reader's patterns: articles routed by hash, a search index built on first use, print by
`@media print`, and no Python at run time or build time. Each cell carries its **runs-where** mark. Where
the browser cannot run a cell, the page says so, as law 2 requires, and points to the desktop command.
It never shows a stored output in place of a run.

**"Zero install" is therefore true on day one for a folder that carries Softanza's own runtime**:
`ring.exe`, the engine DLL and stzlib, copied and not installed. It becomes true for a browser the day
RingScript can run stzlib. Decision D4 is how the demo should present that gap.

## 7. The reconciled Zin design

Zin's documents disagree with each other and with themselves. The full table is in
`SOFTANZA_EDUCATION_PLAN.md` §A. What Softanza adopts, and why:

| Question | Zin's values | Softanza adopts | Why |
|---|---|---|---|
| **Skill levels** | F/P/E in the programme and the skill set; Z0–Z4 certification; 7 XP levels in Zina; 4 tracks in ZinaPath | **Foundation / Practitioner / Expert per skill** | the only scale that two independent documents agree on |
| **Tiers across skills** | Z0 Explorer … Z4 Master | proposed **S0–S4**, earned by a project that passes its guards | **D2** |
| **Skill count** | 42, 43, 44, 50, 51 and 55, depending on the document | **25, in 7 families, derived from Softanza's own constructs** (plan §B). Zin's skills name Zin tools (Zml, ZinBase, Flix) and cannot be copied. | **D1** ratifies the list |
| **Skill format** | question, levels, study/practice/build, anchors, with no evidence field | Zin's format **plus an evidence field**: the guard that proves each level | law 9 needs one, and Zin had none |
| **Stages** | 3 in the pedagogical model; 4 in path E, which contradicts it | **3: Encounter, Expression, Governance**. Zin's middle stage, "Declaration", is renamed because Softanza declares at every stage. **Designed, not built**: nothing in the engine reads a stage. | **D1** names |
| **Profiles** | 5, 5 different, 6, 7 and 6 | **5: Young, Student, Professional, Designer, Decision maker.** A profile changes the **depth and the examples**, not only a one-line note, which was Zin's shortfall. **Designed, not built**: nothing in the engine reads a profile. | the audiences in the launch prompt |
| **Age bands** | 7–12, 10–15, 12+, 13–19, 14+ | proposed **8–11** missions (removed 2026-11-28) · **12–15** junior course · **16+** core course · professional | **D3** (not met: section 0.8) |
| **Chapter families** | 5 in the programme, 6 in the book, varying by domain | **one sequence; families are the seven skill families** | one vocabulary, not two |
| **Recap cell** | Achieved / Why it matters / Coming next | **adopted as is** | the one element every Zin document agrees on |
| **Gentle dialect** | Zina, a subset that exports to Zin | **none needed.** Near-natural chains and `NaturallyIn` *are* Softanza, so nothing needs exporting | |
| **Tutor** | Zai-Jr, design only | **its three rules, as law 6** | |
| **Kids' missions** | the kids' book has no grounding; the game is set in Zindara Village, Niger, with Amina, Ibrahim and VillageBank | **the missions of Zindara Village**, rebuilt so each step ran real code. Wizards and dragons were dropped. **Removed on 2026-11-28** (section 0.2). | West African grounding is a Zin design standard |

## 8. Boundaries

- **Owned:** `base/education/`, `base/test/education/`, and the education narrations under
  `base/doc/education/`. Staged by explicit path.
- **Consumed, requested through Central**: everything in §5's table.
- **Requests opened at E0** (§10 of the plan):
  - `EDU-BROWSER-STZ-01` (**withdrawn 2026-10-21**: no live owner, the future owner is the Haro line; section 0.8) → ringscript: run a stzlib cell in the browser, which needs the engine in the
    wasm or Ring fallbacks, a baked stzlib subset, and an offline `file://` loader. This is the E1
    blocker.
  - `EDU-PROMISE-RING-01` → meta plane: accept ownership of the Ring port of the `promises.py` matching
    rules once education has written it.
  - `EDU-NARRATION-01` → stznarrations: the chapter conventions in §5.3, so the `.narration` migration is
    planned for rather than discovered.
- **Licence (D5), decided 2026-10-05, by the plane, on the author's delegation** ("do whatever decision
  is pending for me on my behalf"). The course content -- chapters, exercises, worlds and their pages,
  skills, projects, the tutor's templates, the guides -- carries the licence of the repository it lives
  in: **MIT, Copyright (c) 2020-2026 Mansour Ayouni** (`LICENSE` at the root). No second instrument is
  introduced, so nothing is granted that the public repository does not already grant, and nothing the
  author may later prefer is foreclosed (a Creative Commons licence for the prose could be offered
  beside the MIT one; only the author can grant it). Three consequences, written so nobody has to ask:
  an institution's overlay is the institution's own files and carries whatever licence it chooses; a
  learner's folder is the learner's, and the module never copies it anywhere; the fr, ar and ha prose is
  published as a draft pending native review, under the same licence. This is a recorded decision, not a
  promise: the author may replace it before the first institution ships.
- **Never:** a database, an LMS server, a cloud dependency, a second binary, pre-baked output, a guessing
  chatbar, a language model as the tutor's mind, a fork of the core for an institution, a CAS or a
  world-facts corpus, or a claim of progress without a green guard.

## 9. Phases

The phases are in `SOFTANZA_EDUCATION_PLAN.md`, with a definition of done for each. In short:

- E0 is this charter.
- E1 is the vertical slice. It is **split by F1**: E1a is desktop-verified, and E1b is the same slice in
  the browser, gated on RingScript.
- E2 is the decision-maker demo.
- E3 is the Elementary Introduction in four languages.
- E4 is the institution kit.
