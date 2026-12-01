# Testoor: the book and the site, a design

*Version 0.6, 2026-12-01, desk stzlib-testoor. For the Principal to read before a page is written. This document is
committed on this machine and not pushed: stzlib is a public repository, and where the plan of a book that has no
title yet should live is his to say (section 7, row (e)). Nothing is published until he says so, page by page, as for
the Aicha book.*

This document plans two things a person outside the project will read: a book on Testoor, and a site for it. It starts
from what the Aicha book taught, because that book was written, published and then rewritten end to end in three days
(2026-11-29 to 2026-12-01), and most of what it learned can be done here from the first page.

Beside this document: `TESTOOR_BOOK_CONTENTS.md`, the book's full contents with a sentence under every part and every
chapter, and `TESTOOR_BOOK_PLAN.html`, the same contents and the site's first screen drawn as a page. The cover, its
back and the Principal's rulings are in the book's own folder, `testoor-book`, on this machine.

---

## 1. What the Aicha book taught

Read on 2026-12-01 at aicha `8a051a9` (`doc/RULINGS.md`, AICHA-D01 to AICHA-D57; `doc/PUBLISH-BOOK.md`), at the AYOUNI
Writing Framework 0.8 (`ayouni/writing-framework/FRAMEWORK.md`, commitments C1 to C14), and at the book's own plan
(`ayouni/books/aicha-book/src/structure.yaml`, `CLAUDE.md`). Each lesson names the rulings it comes from, what it cost
there, and what this design does about it from the start.

| # | The lesson | Where it was learned | What it cost the Aicha book | What Testoor does from day one |
|---|---|---|---|---|
| 1 | **The positioning comes before the pages.** A book written on the wrong idea of what the product is gets withdrawn whole. | AICHA-D07: "The second title you choosed does not reflect the depth and reach of Aicha" | the first book, withdrawn and rebuilt from the ground up | section 2 states what Testoor is and does, in one sentence, for the Principal to rule before chapter 1 |
| 2 | **The page speaks to a reader outside the project.** Never from the side of whoever wrote it: no account of what was tried, no question to the author on the page. | AICHA-D25: "you take your own perspective as an AI agent who wrote the book ... NEVER DO THIS" | Part VII rewritten, then every part | every chapter speaks to its reader only (C6, AWF-17); questions to the author live in one file of the book's repository |
| 3 | **The product and the platform are two things.** | AICHA-D25: "I still don't see a clear separation between what Aicha is and what Softanza is" | a new chapter 4 and a rewritten Part VII | Part I says what Softanza's paradigm is and why its gate needs Testoor; chapter 41, "What Testoor does for any program", says what Testoor does alone |
| 4 | **The contents read as the book.** An introduction that sets the scene; a part's title names what it gives; one sentence under every part and chapter; never open on what is wrong. | AICHA-D27: "Reading the book table of content alone should give a first quick cohesive reading" | the whole plan redone; the framework's C13 written for every book | the contents were read five times by fresh readers, each version before it was shown (section 8) |
| 5 | **No figure where a plain word exists.** | AICHA-D28: "avoid these kinds of unproductive metahpors!" ("a house" for an organisation, 353 places) | 353 replacements, a new check in the framework (AWF-18) | **the largest risk for this book**: Testoor's own words are figures (section 3) |
| 6 | **Every term explained, every general word named.** Never "the field". A section's title says what it holds. | AICHA-D31: "you are raising a mental confusion from the start!" | "the field" replaced 261 times; the framework's C14 | each chapter passes a newcomer reading before it is shown (section 6) |
| 7 | **No word alone on the last line**, in titles and paragraphs, on the site and in the book's reader. | AICHA-D20, AICHA-D30: "the same ugly error of a word alon in a line while we have space!" | 36 titles, 168 paragraphs and 43 cells corrected | the book uses the press's reader with balance on; `balance_measure.mjs` is a gate of every build, site and book |
| 8 | **The reader's size buttons act on every text**, and nothing is indented without a meaning. | AICHA-D32, AICHA-D34 | two layout repairs | inherited from the press's corrected reader; checked at build |
| 9 | **A claim the program does not bear out is removed.** Twice, a published sentence said more than the program did. | AICHA-D41, AICHA-D43 | two corrections after publication | a fresh verifier reads every claim against the code before a chapter is shown (C3; brief `fresh-verifier.md`); section 4.4 lists what this plan already owes |
| 10 | **Part by part, with readings between.** Each part: a newcomer on each chapter, the rewrite, a voice reader on the part, a second newcomer, then "Yes, publish". Then the whole book read as one: 13 of 293 cross-references did not hold. | AICHA-D36 to AICHA-D55 | nine rounds of nine readings, then eleven readers on the whole | the same loop from the first draft, not after publication (section 6) |
| 11 | **The site follows the book.** The site's pages were rewritten after the book. | AICHA-D56 | two pages rewritten | the site is written from the book's sentences, after Part I is read |
| 12 | **The site's first screen shows one plain example** in three parts the reader names in his own words ("You wrote / You ask / Aicha's answer"), built from a real run at build time. | AICHA-D10, D11, D13 | three redesigns of the first screen | section 5: "You wrote / Testoor ran it / Testoor's verdict", from a real test |
| 13 | **Two menu bars, five parts at most.** Pictures enlarge on a press. Real projects, with names only the Principal releases. A page of research, each idea dated by its first public code. A page that sets the usual parts beside Aicha's own answers. | AICHA-D12, D15, D18, D21 | three rounds of the site | section 5 |
| 14 | **Every publication waits for the Principal's word, and every word is written down** with his words quoted, and relayed to Central in the same commit. | AICHA-D06 to D57 ("Yes, publish", 17 times) | nothing: this worked | the same: a rulings file in the book's repository, relayed as each ruling is given |

The one lesson under all of them: **the Principal read the Aicha book as a reader, and every correction he made was a
reader's correction**, not a programmer's. A book on a testing tool is read by people who may never have written a
test. Section 6 puts that reader at the first gate, and section 8 shows what that reader already changed in this plan.

---

## 2. What Testoor is made for (the Principal's words, 2026-12-01)

The Principal read the contents written on the subtitle and ruled the strategy (testoor-book `RULINGS.md`,
TESTOOR-D06):

> "You need to allign the book strategically on what Testoor is made for!" [...] "the fact that Testoor was born from
> the requirements of the Softanza Project and to test it's large codebase should not be neglected !" "In my mind,
> Testoor is a general purpose testing framework taht has been made, like any thing else in Softanza, by rethinging
> testing from the first priniples, and questioning the established dogma" "And it's usable for any king of software,
> but is brillantly useful for agentic, refinement-orineted prohramming, the apporach Softanza thinks is the future of
> programming in AI age..." "I don't see this depth in the book and the site, unless you correct me"

He is right on each point, read against the contents he was shown: they defined Testoor by agentic software alone;
they listed what Testoor has (a record, a graph, grades) and never the principle behind each or the habit it questions;
they gave Testoor's origin one chapter out of thirty-six; and they never named refinement-oriented programming. The
book and the site are now built on four statements, in this order:

1. **Testoor is a general-purpose testing framework**, usable for any kind of software.
2. **It was made by thinking testing again from first principles**, as each part of Softanza is made, and each
   principle questions an established habit of testing.
3. **It was born from the Softanza project**: its library had thousands of tests and no way to say what they proved.
4. **It counts most for agentic, refinement-oriented programming**, the way of programming that Softanza holds to be
   the future in the age of AI.

> **Testoor is a general-purpose testing framework, made by thinking testing again from first principles. It was born
> in Softanza's own codebase, it serves any software, and it counts most where AI agents write the code and every
> change must pass a gate: refinement-oriented programming.**

**The weight of the four statements (TESTOOR-D07).** He read this plan and answered: "Good. Although general
application for any software is a proof of the good design, and this should be talked about, what should be focused on
is Softanza and it's Refinement-Oriented Programming paradigm, whihc is in fact the one that we think is what agnetic
era needs. These ideas should be clear in the subtitle." So the plan stands, and its weight is set: **the focus is
Softanza and its paradigm, Refinement-Oriented Programming, which Softanza holds to be what the agentic era needs**
(statements 3 and 4); the first principles are how Testoor was made for it (statement 2); and that Testoor serves any
software is told as **the proof of the good design** (statement 1), in Part X, and is not the focus. The introduction,
Part IX, Part X and the conclusion of the contents say it in that weight, and the subtitle must say it first.

### 2.1 His question: was Testoor designed to test agents while they run?

**No, and the record is plain.** Testoor's founding design (`SOFTANZA_TESTOOR_PLAN.md`, 2026-10-05) is titled "the
testing framework that fits the tests Softanza already has". In its documents an AI agent has three places, and none of
them is the thing under test:

| The agent's place | Where the design says it | Built |
|---|---|---|
| it starts Testoor and reads its record, as a person does | "one runner a shell and an agent can both believe" (the plan, section 1) | yes: the record as a data file, the number given at the end |
| it writes or changes code, and the change needs evidence | the evidence ladder, section 7, "Why this becomes a requirement in the agentic age"; the floor by who proposes | yes: `StzRefineVerified`, the floor by posture and tier, the comparison of two records |
| it drafts a test for a person to finish | the roadmap, phase P7: "a tour-drafting agent" | the draft is built; an agent that writes the claim is the agent desks' work |

**Is it needed in practice?** For software built the way Softanza builds agents, little is missing. An agent of
Softanza is a program and a folder of knowledge: exact methods compute the answer, a small model is asked last with a
question that has fixed answers, and nothing is written before a person says yes (the Aicha book, Parts IV and V). The
program is tested by ordinary tours. The model is admitted by a test of its own, which the Aicha program calls a
court, and that court lives in the Aicha desk's program, not in Testoor: no guard of Aicha names Testoor today. The
rules that hold an agent while it runs are gates, not tests. For agents built around a large model that does the work
itself, testing them while they run is a large need, which that industry calls evaluation, and it is another product:
this book does not claim it.

**So the first design stands, and one rung could be added to it.** Testoor's fourth principle is that whatever varies
between two runs is written in the test. A model's answer is one more thing that varies: written in the test as a
recorded answer, beside the time and the interruptions, it would let the run of an agent repeat exactly, and a claim on
a model's behaviour would stop at the grade "true for many inputs", which is its true size. That rung is not built and
not planned; it is named here so that the Principal can ask for it (section 7, row (g)).

### 2.2 The seven principles, each with the habit it questions

Read in Testoor's rulings and refusals (`SOFTANZA_TESTOOR_PLAN.md`, sections 2 and 4; the evidence ladder; protocol 3).
The names of the principles are the author's to give (the writing framework's C8); these are the desk's proposal.

| | The principle | The habit of testing it questions | What Testoor has from it |
|---|---|---|---|
| 1 | **Read the tests, do not rewrite them.** A test is a text to be read before it is code to be run | to adopt a testing tool, a team rewrites its tests in the tool's own language | every test read as a tour; no line of a test changed; a platform's tests run on what is built on it |
| 2 | **Say exactly what happened.** | a test passed or it failed, and a run is green or red | five verdicts on a claim; the tests that ran counted apart from the tests that exist; one record for a person and an agent; one small program that judges |
| 3 | **See the program as a graph.** Name the paths before counting | one percentage of the lines of code that ran | the graph of functions and calls; named paths; the tours that a change concerns; the graph checked against a run |
| 4 | **Write down what changes between two runs.** | a test that fails now and then is run again until it passes | the clock, the seed and the interruptions written in the test; the same run on demand |
| 5 | **Grade the evidence.** | code is tested or it is not | six grades, from a function that is listed to a claim that is proved |
| 6 | **Test the tests.** | a test is trusted because it passes | a mistake put in on purpose; three ways of one operation that must agree; Testoor's own verdicts stored and compared |
| 7 | **Keep a person's verdict.** | what a machine checked is verified | a claim that waits for a person; the person's name and words in the record |

Each chapter of the book already has the two sections that carry this (section 4.2): "What is usually done" tells the
habit, fairly, and "Where the usual way is better" prints its loss beside its win.

### 2.3 What follows for the book and the site

- **What Testoor is:** one program (the `testoor` command, written in Zig, with no runtime of its own), a format of
  ordinary text lines in which a test prints its claims, and a record of every run that people and programs both read.
- **Where it comes from** (Part I): measured on 2026-10-05, Softanza's library held 5,267 test files in 153 folders,
  2,874 of them with expected results written beside the code, and five programs to run them; none wrote a record that
  another program could read, and nothing measured which code the tests ran.
- **What it gives agentic, refinement-oriented programming** (Part IX): the evidence at the gate. A refinement's
  cascade names the tours to run; the gate keeps the refinement on their evidence and refuses it otherwise; an agent's
  refinement needs stronger evidence, and an agent cannot lower the rule it is held to.
- **For whom:** the programmer, the person who reviews code written by an AI agent, the manager who decides whether a
  new version goes to its users, the teacher of programming, and the AI agent that reads the book as data.

**The title block** (the subtitle and the cover are ruled; each other line is the author's call, as for Aicha):

- Title: **Testoor**
- Subtitle, ruled: **Testing for Refinement-Oriented Programming, Softanza's paradigm for the agentic era: every program
  a graph, every test a tour.** The Principal chose "(c)" among four drawn on the cover, and added: "(c) but we should
  the word "testing" somewhere" (testoor-book `RULINGS.md`, TESTOOR-D08). (c) opens on the word "Testing"; in case he
  meant the two words "testing framework", that variant is drawn beside it (testoor-book
  `assets/cover/subtitle-candidates.png`), and the cover carries (c).
- Tagline, proposed: **Read the tests. Name the paths. Grade the evidence.** Three of the seven principles, in three
  sentences short enough to open the back cover.
- Series line, proposed: Fifth of the AYOUNI books (the Softanza book is the first, the Zayn book the third, the Aicha
  book the fourth); the press's to confirm.
- The cover: the white front, on his word of 2026-12-01, "Cover white." (TESTOOR-D03). The back is composed on the
  same ground (testoor-book `assets/cover/cover.png`, `back.png`), its description written on the four statements.

**The name.** Testoor is named after Testour, a town in the north of Tunisia, whose Great Mosque has a clock that runs
counter-clockwise, its numerals facing the centre (the design's sources: Arab Weekly, Carthage Magazine; restored 2014).
A test that brings a failure back, step by step, is a clock that runs backwards. This is a true particular of the record,
and the introduction may open on it **only if the author says so** (C4: the author's particulars are his). A reader of
the contents asked what the name means: the introduction is where it is said.

---

## 3. The words: Testoor's names are figures

Testoor's design gave its parts ten names drawn from travel: **tour** (a test), **stop** (a step with its claim),
**traveller** (who runs it: a person, an agent, a generator), **route** (a path through the program), **map** (the graph
of calls), **clock**, **weather** (interruptions written in advance), **logbook** (the record of a run), **souvenir**
(what a person perceived), **court** (the shared shape of a verdict). The commands carry them (`testoor walk`, `testoor
excursions`), the files carry them (`*_narrated.haro` tours, `logbook.json`), and the protocol documents use them on every
page.

Under C5 and AWF-18 these are a sustained metaphor, which is exactly what AICHA-D28 refused ("a house"). The framework
leaves the ruling metaphors to the author.

**"Tour" is the author's word, and it stays** (TESTOOR-D04: "a graph and tour based approach to testing"). It is the
name of Testoor's central idea, as "the court" is a name the Aicha book keeps. C5 then asks three things of it: it is
said in plain words where it is first used ("a tour is a test written as steps through a program, with a claim at each
step"); it is mapped once; and its name stays the same through the book. **"Graph" is a plain word of programming**, and
it is explained where it is first used, since a newcomer reads it as a chart.

For every other travel word, this design proposes, for him to rule:

- **Titles, part sentences and chapter sentences say the plain thing**: a step, a claim, a path, an interruption
  written in advance, the record of a run, a person's verdict. The contents beside this document say "tour"
  and "graph", and none of the other eight names.
- **One word for one thing**, fixed for the whole book after the readers caught "answer" doing four jobs and "fault"
  doing three:

  | The thing | The book's word | Never |
  |---|---|---|
  | what a program gives back | a **result** | an answer |
  | what a test says the result must be | a **claim**, with its expected result | an assertion, a check |
  | what a person or an agent writes | a **test** | a tour, for the file |
  | a test as Testoor reads it and runs it | a **tour** | a test, for the run |
  | what Testoor says of a claim | a **verdict**, one of five | an answer, a state |
  | the five verdicts | the claim was **true**; the result was **different**; the run **did not reach** it; it **could not be judged**; a person **has not yet judged** it | held, kept, diverged |
  | an event a test writes down before its run | an **interruption** | a fault, weather |
  | a change Testoor makes to a copy of the program | a **mistake put in on purpose** | a fault, a mutant, an error |
  | what is wrong in a program | a **mistake** | a fault, a bug, a defect, a failure |

- **The record's own words** (`kept`, `diverged`, `unreached`, `unjudged`, `unperceived`) are given once, in chapter 11,
  as what the reader will see in the file; Appendix D lists each term of the book with the name Testoor's files give it.
- **The program's names are given as names, once, where they are first used**, as the Aicha book does with "a test,
  which the program calls a court": "Testoor's files call such a test a *tour*, and each step a *stop*."
- **A chapter's body may use a program's name after the chapter has said it**, in every chapter that uses it (AWF-17: a
  reader opening the book at that chapter understands it).
- **"Weather", "souvenir" and "court" do not appear in the book's prose at all**; they stay in the commands and the
  files.
- **The verbs follow**: Testoor *runs* a test, where the command says `walk`; the tests *run* a path.

The same rule holds for the site.

---

## 4. The book

### 4.1 The plan

An introduction, ten parts, 44 chapters, a conclusion and four appendices. The plan follows the weight of TESTOOR-D07:
the paradigm and its gate open the book (Part I), with the need that Softanza had first for its own code; the seven
principles follow, one to a part, each part's sentence ending on what the principle gives the gate (Parts II to
VIII); Part IX returns to the gate with the principles; Part X tells the use for any software as the proof that the
principles are sound.

| Part | Title | Its chapters |
|---|---|---|
| | Introduction: Testing in the agentic era | the agentic era; Softanza's paradigm, a refinement and its gate; Testoor made for that gate, from first principles; a tour and a graph; any software as the proof; for whom the book is |
| I | Refinement-Oriented Programming, and the evidence it needs | 1 Why the agentic era needs another way of programming · 2 A refinement, and the gate it must pass · 3 Why a gate needs tests · 4 Softanza needed it first for its own code · 5 Six habits that Testoor sets aside |
| II | Read the tests, do not rewrite them | 6 A test, read as a tour · 7 Your first test, from start to finish · 8 Three ways of writing a test, all read · 9 Expected results written in the code · 10 The platform's tests, run on your program |
| III | Say exactly what happened | 11 Five verdicts on one claim · 12 When a claim is false · 13 What a passing tour tells you · 14 What ran, and what did not · 15 A record of every run · 16 One small program that judges |
| IV | See the program as a graph | 17 Functions as dots, calls as lines · 18 The paths that a tour takes · 19 Checking the graph against a run · 20 Which tours to run after a change |
| V | Write down what changes between two runs | 21 A clock that the test sets · 22 A seed for every random choice · 23 Interruptions written in advance |
| VI | Grade the evidence | 24 Six grades of evidence · 25 True for many inputs · 26 True for every input inside a limit · 27 Proved by a checker |
| VII | Test the tests | 28 Would the tours find a mistake? · 29 A check that needs no expected result · 30 How Testoor's verdicts are checked · 31 This book, run by Testoor |
| VIII | Keep a person's verdict | 32 A person's verdict, recorded · 33 Four mistakes found by listening |
| IX | Testoor at the gate | 34 The tours that a refinement concerns · 35 A refinement kept on its evidence · 36 Stronger evidence for an agent's refinement · 37 Several options, one result · 38 A claim that an agent removed or rewrote · 39 What Testoor proposes, and a person decides |
| X | Any software: the proof that the principles are sound | 40 A program in Python, tested by Testoor · 41 What Testoor does for any program · 42 Testoor in your team · 43 Testoor beside other testing tools · 44 A report for those who decide |
| | Conclusion: Seven principles for the agentic era | Refinement-Oriented Programming rests on them; that they serve any software is the proof that they are sound |

Appendices: A, the ways of writing a test that Testoor reads; B, the commands; C, the records that Testoor writes; D, the
glossary.

**A test and a tour.** A test is what a programmer or an agent writes; a tour is that test as Testoor reads it and
runs it. A principle, which is about testing in general, says "test"; a sentence on what Testoor does says "tour".
Three rounds of readers found the two words mixed, and the rule is now held in every sentence of the contents.

**Testoor brings no way of its own of writing a test.** An earlier version said "Testoor's own way" in one chapter and
set aside "a second language for writing claims" in another, and a reader caught the contradiction. The three ways
that Testoor reads are the library's, which existed before Testoor.

**Which parts need Haro.** Part IV's sentence and chapter 41 say it: Testoor runs the tours of any program and judges
their claims (the `testoor run` command takes a list of tests, each with the command that starts it); it draws the graph
itself for a program written in Haro, and takes it from a tool made for the language for any other program
(`testoor graph --lines`). Giving a program its clock and putting mistakes into it on purpose are done today for code
written in Haro.

**What the plan leaves to the site.** The Aicha book has a chapter "The research, dated". Two readers of this plan's
contents could not tell what such a chapter holds, so the dated research is a page of the site (section 5), where each
date links to the public code.

**One word for one thing.** The book says an **interruption** for an event a test writes down in advance (a second
program that stops, the clock jumping forward), a **mistake** for what is wrong in a program, whether a programmer or
an agent left it there or Testoor put it into a copy on purpose, a **dot** for a function drawn on the graph, and an
**open value** for what a refinement changes: a reader found "point" used for both of the last two.

### 4.2 The shape of a chapter

The Aicha book's ten elements (its SHAPE-02 and SHAPE-03), which the Principal has read and published nine times:

1. The opening, in the first person; its first sentence says what the chapter's subject is.
2. `## What is usually done`: how programmers, testing tools, or the software industry handle the subject today, named in
   each sentence.
3. `## The principle of this chapter`: one bold sentence, which the contents print.
4. Free sections, six words at most in a title: run, then read.
5. `## What I chose not to do`: each paragraph begins "I refused".
6. `## The tests behind this chapter`: the tests that hold what the chapter says of the program.
7. `## Where the usual way is better`: the loss printed beside the win.
8. `## What is built, what is designed`: affirmative, at the claim's true size (C3, PRINCIPAL-AFFIRM-01).
9. `## Try it yourself`: something real and unfinished, named as such.
10. A bridge to the next chapter, never a summary.

### 4.3 The book tests itself

**Every example printed in the book is a test, and the book's build runs them with Testoor.** The verdict printed under
each block is read from the build's record, never typed (C1, C11). Chapter 31 prints that record. No other AYOUNI book can
do this with its own subject, and it answers, on the page, the question a reader of a book on testing asks first: were
these examples run?

### 4.4 What is owed before some chapters can be written

These stay in this document, not in the book (PRINCIPAL-AFFIRM-01, clause 4). Each was found by reading the contents'
sentences against Testoor's code and documents on 2026-12-01 (stzlib `a9b579322`):

- **Chapters 1 to 3 and 34 to 37** tell Refinement-Oriented Programming as the library does it today: a gate of five
  stages on the values that a program marks as open (`base/refine/stzRefinableCode`), and a sixth stage, evidence, in
  `stzVerifiedRefinement` (`TESTOOR_PROTOCOL_3.md` 6.15), measured by one guard of 35 assertions on a planted program.
  The wider environment of the paradigm is at the stage that the Softanza site states for it. Each chapter says which
  of the two it shows, and its runs are the guard's. Chapter 1's "a thousand changes in an hour" is the sentence of the
  Softanza site on the paradigm, and the author's to keep.
- **Part IX shows six of the seven principles at the gate.** A person's verdict (Part VIII) is not part of the gate
  today, so the conclusion says that the paradigm rests on the principles, and an earlier version's "needs all seven at
  once" was removed after a reader counted.
- **Chapter 36** says that an agent cannot weaken the rule that applies to it: the policy's two settings are themselves
  behind a floor of trust (6.15). "Every claim true, a claim that could not be judged stops it" is the policy for an
  agent on a value whose tier reaches the policy's. The chapter prints that policy.
- **Chapter 37** is measured by the same guard: a planted `sort` with three options, of which `reversed` is named as
  the one whose tours answer otherwise.
- **Chapter 4** gives figures measured on 2026-10-05 at stzlib `044b9dcd2`, when the library was written in the
  language that Softanza has since retired. The chapter gives them with their date, names no language, and gives
  today's count beside them, read at build.
- **Chapter 16** says that the judge depends on no programming language: the core links no language's runtime. Reading
  a test file still needs a reader for its way of writing; the chapter says which readers exist.
- **Chapter 23** first said "a slow reply or a lost connection". Testoor's interruptions today are two: a second
  program stopped at a chosen moment, and the clock jumping forward (`testoor_clock.zig`, `Kind = { child_killed, skew
  }`). The contents now say those two.
- **Chapter 39** first said that an AI agent explains a failure and drafts new tours. In Testoor those are its own
  commands, and none uses an AI model: `explain` names the functions to suspect, `draft` writes six lines that hold no
  claim until a person writes one, `bind --confirm` records a person's name (6.16). The contents now say that.
- **Chapter 38** says that Testoor compares the record after a change with the record before it and names each claim
  that is no longer there. The comparison of two records is the `testoor inherited` command (6.14, the kind
  `missing`); it has been run on a library and an older version of it, never yet on an agent's change. That run is made
  before the chapter is drafted.
- **Chapter 30** says that Testoor's verdicts are checked against stored verdicts on tests a person decided: that holds
  today (the `golden/` folder, and 174 tests of the core). A run that puts mistakes on purpose into Testoor's own core,
  as chapter 28 does for a library, has not been made; it is made before chapter 30 is drafted, and the chapter then
  says both.
- **Chapter 27** says that grade five is the name Testoor's record gives to a checker's proof. The Haro checker proves
  that a function always ends; Testoor reading those facts for each function waits on the Haro desk
  (HARO-FACTS-CALLS-01). The chapter tells it by its stage.
- **Chapter 26** says fifteen lists (1, 2, 4 and 8), and every pair of steps at which two interruptions can happen. The
  second is the `testoor exhaust` command (at most six steps and 4,096 combinations); the first is a claim over a
  domain small enough to be tried whole. The chapter's runs give both, with their bounds.
- **Chapter 8** says three ways of writing a test, and that most tests of the library are written in the first.
  Testoor's first reader knew six forms; the chapter names the ones that its runs show, counted on the library at the
  pinned commit.
- **Chapter 33** tells four mistakes found by the author's ear; how they are told is his to confirm.
- **Chapter 42** says that a team makes Testoor run at each change to the program. Testoor gives, when it finishes, a
  number that other tools read (0, 1 or 2); a worked example with one such tool is written and run before the chapter is
  drafted.
- **Chapter 40** is run: on 2026-12-01 a program of two functions in Python went through the `testoor run` command,
  three claims true, one never reached, the number 1 at the end (testoor-book `examples/prices-python/`, with its
  record). Tests written in Python have gone through Testoor since 2026-11-03 (the guard
  `base/test/testoor/testoor_protocol_narrated.haro`, 55 assertions). **This document said until version 0.5 that no
  such run had been made: that was this desk's error.**
- **Chapter 41** says that the graph of a program in another language is taken from a tool made for the language. That
  half is not run: no graph has been taken from another tool's list for a program that is not written in Haro. The
  chapter says it at its true size until it is run.
- **Chapter 43** names JUnit and pytest and says that it shows Testoor working beside a tool that a team keeps. One such
  run, with one of the two, is made before the chapter is drafted; naming another project's tool is the author's call.
- **Chapter 7** says that a reader copies the Testoor program to a computer. A download of the program, with its
  SHA-256, exists once the site's Start page does.

### 4.5 Where the book lives

As the Aicha book: a repository of its own, `testoor-book`, on the press's reader, with its `CLAUDE.md` pinning the
framework at 0.8, its `src/structure.yaml`, its `DECISIONS.md` and its file of questions to the author. Private on this
machine until the Principal's word; then public, and pinned by the press at `ayouni/books/testoor-book`.

---

## 5. The site

### 5.1 Where it lives

A site of its own, as the Aicha, Zayn and Radar sites are, built by one script in the book's style: `testoor-site`,
served by GitHub Pages, linked from the Softanza site. Until the Principal says where, it is built and read on this
machine only.

### 5.2 The first screen

One plain example, in three parts, built at build time from a real test that Testoor runs (lesson 12):

| You wrote | Testoor ran it | Testoor's verdict |
|---|---|---|
| four lines: a list of three prices, its total, its largest price, and the total of an empty list | the run, line by line, each claim with its result | 3 claims true, 1 path of the program never run, and its name; the evidence at grade 2, true on one example |

Under it, the six grades of evidence drawn as six steps of rising height, the example's claims placed on the step each
one has reached.

### 5.3 The menu: five parts in two bars

| Part | Its pages | What each page holds |
|---|---|---|
| **Why** | The gate needs evidence · Seven principles · The research | Refinement-Oriented Programming, its gate, and why Softanza needed Testoor for its own code first; each principle beside the habit of testing that it questions; each idea of Testoor with the date of its first public code |
| **How** | How it works · Six grades · Runs that repeat | read, run, judge, record; the grades with one example each; the clock, the interruptions written in advance, every pair of steps |
| **At the gate** | A refinement kept on its evidence · An agent's refinement · What Testoor proposes | the tours a refinement concerns, and the record on which it is kept or refused; stronger evidence for an agent, and a claim that an agent removed; what Testoor drafts and a person finishes |
| **Any software** | A program in Python · In your team · Beside other tools | the run that shows Testoor outside Softanza, told as the proof that its principles are sound; the first day and the weeks after; Testoor beside a tool that a team keeps |
| **Start** | Download · The book | the program and a folder of two tests, with its SHA-256; the book's contents and a link to the press |

The first screen says the focus first: testing for Refinement-Oriented Programming, Softanza's paradigm for the
agentic era. Its plain example is the run of chapter 40, which exists: four claims on a small program, three true, one
never reached, and the number that Testoor gives.

### 5.4 Its checks, from the first build

The ones the Aicha site gained one ruling at a time, all from the first build: no word alone on a last line, measured at
six widths; every text on the size scale; pictures enlarge; a list of names withheld (no private repository's name, no
customer, no person) and a list released by the Principal; a page held until his word; the public-voice check that
refuses "not yet", "nobody has" and their kin (PRINCIPAL-AFFIRM-01, clause 5); a newcomer reading of every page.

---

## 6. The method: how each part is written

The loop the Aicha book ran after publication, run here before:

1. **Draft** one part, every chapter in the shape of 4.2, every example run by Testoor at build.
2. **Verify**: a fresh verifier reads every claim against the code at the pinned commit (`fresh-verifier.md`); a fixer
   makes the smallest fix.
3. **First newcomer reading** of each chapter (`newcomer-reader.md`), applied.
4. **Voice reading** of the part (`voice-reader.md`), applied.
5. **Second newcomer reading** of each chapter, applied.
6. **Layout gates**: balance at six widths, the size scale, the public-voice check, the build's count of `[AUTHOR` in the
   reader at zero.
7. **The Principal reads it**, and the part is published on his word; the ruling is written in the book's `RULINGS.md`
   with his words quoted, and relayed to Central in the same commit.
8. After the last part: **the whole book read as one** by fresh readers, cross-references first.

A contents reading (`contents-reader.md`) is run again whenever a title, a part or the order changes.

The order of work: the Principal reads the contents under the title he chose; then the introduction and Part I; then
the site's first screen and its Why part, written from Part I's sentences; then one part at a time.

---

## 7. What waits on the Principal

    state:
      TESTOOR-COVER-01: DECIDED -- the white front, on the Principal's "Cover white." (2026-12-01, TESTOOR-D03)
      TESTOOR-BOOK-01 (a), the positioning: DECIDED -- the four statements (TESTOOR-D06) and their weight: the focus
                        is Softanza and Refinement-Oriented Programming; any software is the proof of the design
                        (TESTOOR-D07, "Good.")
      TESTOOR-BOOK-01 (b), the subtitle: DECIDED -- "(c)" of the four (TESTOOR-D08)

    waiting:
      - TESTOOR-BOOK-01: the book and the site, (b) to (i) -> the Principal
                 [routed: asked in this desk's chat on 2026-12-01]
                 class: naming
        (b) "testing framework": the subtitle opens on "Testing"; does he want the two words "testing framework" in
            it (the variant is drawn beside it)? Then the tagline and the back cover's lines
        (c) the words: "tour" stays, by his own sentence; for the other travel words, plain words in titles and
            sentences, one word for one thing, the program's names given once (section 3)
        (d) the name's story: may the introduction open on the clock of Testour?
        (e) where they live: a repository testoor-book on the press (it exists on this machine, with no remote), a
            site testoor-site on GitHub Pages; and until then, whether this plan may be pushed with stzlib, which is
            public
        (f) the go: write the introduction and Part I in the loop of section 6
        (g) a rung for agents while they run: a model's answer written in the test as a recorded answer (section
            2.1); not built, not planned, his to ask for
        (h) the contents' titles, each his call: the plan of section 4.1
        (i) the seven principles: their names and their count are the author's (section 2.2)

---

## 8. The readings this plan has had

The contents were read by fresh readers before each version was shown: readers who were given the contents and the
framework's brief, and nothing else of the project. Each round was one contents reader (`contents-reader.md`, C13) and
one newcomer (`newcomer-reader.md`, C14), and the contents were rewritten after each. Rounds 1 to 3 read the first plan;
rounds 4 and 5 read the plan written after the Principal ruled the identity and chose the subtitle.

| Round | What was read | The contents reader | The newcomer | What changed after it |
|---|---|---|---|---|
| 1 | version 1: ten parts, 31 chapters | no count asked. The part titles read alone said "Idea, Record, Paths, Person, Evidence": each named a kind of content, not what the part gives. "Fault" had three meanings. The introduction had no sentence. Twelve figures listed, "tour", "stop", "walks" and "the floor" among them | no count asked. First stop at the chapter on Softanza: four new things in one sentence. Seventeen words used and never explained. The one change asked for: say first why a program is tested and what Testoor is | every part retitled; a sentence under the introduction; three words for the three meanings of "fault"; a chapter that writes and runs a first test; the travel words removed from the contents |
| 2 | version 2: ten parts, 32 chapters | **2 serious**: the part on grades did not follow its own six grades; "answer" meant four things | **5 stops**: "platform" used in chapter 6 and explained in Part VII; "call", "input", "release" and "build" never explained | the grades each get a chapter, in order; result, claim and verdict fixed as three words; the comparison with other tools folded into the part on adoption; the dated research moved to the site |
| 3 | version 3: ten parts, 33 chapters | **2 serious**: the contents never said which parts work without Softanza; "from zero to five" beside "the sixth grade" | **3 stops**: "prints its claims" (claims had belonged to the test); "a second program that the first one started"; "two events can happen in either order" | version 4, beside this document: chapter 8 says which parts need Haro; the grade is in each title; the seed has its own chapter; each fact that a sentence needs is said in a clause before it |

| 4 | version 5, written after the Principal ruled the identity and chose the subtitle: the tour first, the graph second, a part on an agent's change | **3 serious**: the introduction promised more than the chapters hold (software "in which agents do part of the work", "every program" drawn); the chapter that says what needs Haro came after the part that needs it; "test" and "tour" confused in five places | **3 stops**: "graph" used in the subtitle and explained only in Part II; the chapter on what needs Haro leaned on four parts not yet read; one sentence carried a second program, an interruption, a jump of time and the seed | version 6: the definition of agentic software narrowed to what the book delivers; a graph, an AI agent and software each explained in the introduction; what needs Haro said in Part II; the grades named, not numbered, in the titles; the agent named in each part's sentence; a conclusion |
| 5 | version 6: ten parts, 35 chapters, a conclusion | **3 serious**: the graph is drawn for one language while the subtitle says "every program"; three questions on agents had no answer (who writes the tests, what stops an agent from changing a claim so that its tour passes, how Testoor knows that an agent made a change); the contents did not say whether tests written for JUnit or pytest are read | **4 stops**: the sentence on interruptions; the list of grades with its verb left out; "three forms"; "the claims of a platform". The one change asked for: one concrete case in each of those chapters | version 7, beside this document: Part II says that Testoor draws the graph for Haro and takes it from another tool for another language; a chapter on a claim that an agent removed or rewrote; a team declares that an agent made a change; tests written for another tool keep running in that tool; a person writes a test and Testoor runs a tour; one concrete case in chapters 19, 22, 23 and 16; "mistake" for every word that meant one |

After round 5 the Principal ruled the strategy (TESTOOR-D06) and its weight (TESTOOR-D07), and the contents were built
again on them: the same chapters, placed under the seven principles, with ten new ones. That version was read once:

| Round | What was read | The contents reader | The newcomer | What changed after it |
|---|---|---|---|---|
| 6 | version 8: ten parts, 41 chapters, a conclusion, under the subtitle of TESTOOR-D08 | **4 serious**: Refinement-Oriented Programming stood in Part IX alone, six chapters of 41, and Parts I to VIII read as a general testing manual; the conclusion said that the paradigm needs all seven principles, and Part IX used four; test and tour still mixed in three places; the six habits promised a reason in a later part, and two had none | **5 stops**: the subtitle's words before any explanation; a list of refusals made of words explained only later; fifteen lists where the reader counted fourteen; three ways of one operation on one line; a value that a program declares open | version 9, beside this document: the paradigm, the refinement and its gate open the book; each principle's part ends on what it gives the gate; Part IX returns to the gate with the principles; a run on a program in Python opens Part X; Testoor brings no way of its own of writing a test; each word explained where it is first used. **Version 9 has not been read by a fresh reader.** |

**What the readers asked for and this plan leaves to the author:**

- **The name.** Every contents reader said that "Testoor" is never explained. The introduction is where it is said, if
  the author opens on the clock of Testour (row (d) of section 7).
- **What "agentic software" means.** The last contents reader wrote that software in which AI agents act is "the common
  meaning" of the words. The Principal asked the same question, and section 2.1 answers it from the record.
- **Other tools by name.** The newcomer could identify no "usual testing tool" until one was named; chapter 33 names
  JUnit and pytest. Whether the book names them is his.
- **How long a run takes.** One reader expected it. It belongs in chapter 32, with figures read from a run.
- **A conclusion.** Two readers expected one, in two rounds. The plan now has one, of one sentence, on the three roles of
  the tagline. The Aicha book has none: whether this one stays is his.

**What five rounds of contents readings cost and gave**, as a measure for the parts to come: ten readings, between
93,000 and 108,000 tokens and between 70 and 182 seconds each. Each reader was new, so each round found what the one
before had not, and a count that stays at 3 does not mean the same three points: the wording faults of round 1 are gone,
and what the last readers found are questions on the substance of the book. Four faults were of substance. The readers
found three: the missing line between what Testoor does on any program and what it does on a program written in Haro;
an introduction that promised tests of software in which agents act; and the question of what stops an agent from
changing a claim, which gave the book a chapter. This desk found the fourth kind, twice, by reading the sentences
against the code: interruptions that Testoor does not have, and an AI agent credited with what are Testoor's own
commands. A reader who knows nothing of the project cannot find that kind, which is why the loop of section 6 has a
verifier before its first newcomer.
