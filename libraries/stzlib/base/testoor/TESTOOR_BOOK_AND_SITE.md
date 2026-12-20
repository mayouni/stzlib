# Testoor: the book and the site, a design

*Version 0.9, 2026-12-02, desk stzlib-testoor. For the Principal to read before a page is written. This document
reaches GitHub's main with his push (TESTOOR-D18, TESTOOR-D19); the book itself lives in testoor-book, on this machine,
and where it is published is his to say (section 7, row (e)). Nothing is published until he says so, page by page, as
for the Aicha book.*

This document plans two things a person outside the project will read: a book on Testoor, and a site for it. It starts
from what the Aicha book taught, because that book was written, published and then rewritten end to end in three days
(2026-11-29 to 2026-12-01), and most of what it learned can be done here from the first page.

Beside this document: `TESTOOR_BOOK_CONTENTS.md`, the book's full contents with a sentence under every part and every
chapter, and `TESTOOR_BOOK_PLAN.html`, the same contents and the site's first screen drawn as a page. The cover, its
back and the Principal's rulings are in the book's own folder, `testoor-book`, on this machine.

**Version 0.7 re-plans the contents with Haro at the centre.** The Principal asked on 2026-12-01: "I don't see Haro as a
central focus either in the boo, site, and may be in the frameowrk design? Did we really take the specifity of Haro, as a
languge and a languge of languages, in the thinking behind Testoor ?" The measured answer was no
(`TESTOOR_ON_HARO.md`); he ruled "Yes, re-ground Testoor on Haro, start rungs 1 and 2" and then "Agreed, start rung 4",
on this desk's recommendation that the book wait for rung 4 and a new plan. Rungs 1, 2 and 4 are built (stzlib
`d3575b85c`, `503237263`), and the contents' version 10 is that new plan: section 2.4 says what changed, and why.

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
| 3 | **The product and the platform are two things.** | AICHA-D25: "I still don't see a clear separation between what Aicha is and what Softanza is" | a new chapter 4 and a rewritten Part VII | Part I says what Softanza's paradigm is, what Haro is, and why its gate needs Testoor; chapter 49, "What Testoor does for any program, and what Haro adds", says what Testoor does alone |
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

### 2.4 Haro at the centre: what version 10 of the contents changes

Read on haro `854f02b` (`README.md`, `doc/PRINCIPLES.md` principles 9 to 13, `doc/PROOF.md` sections 0 and 5.3 to 5.5,
the ledger's declaration `spike/ledger_v23.haro` and its cases `spike/v23/court_cases.json`), read only.

Haro's README opens: "Haro is a language of languages: a world is declared in it, every sentence is judged by a court
generated from that declaration, and every refusal is named". Version 9 of the contents named Haro in three sentences of
44 chapters, each time as "the programming language of Softanza". Version 10 makes Haro the ground the book stands on,
in four moves:

1. **Part I says what Haro is**, in two chapters of its own: the language in which every change is a refinement (a
   refinement is a text of the language, judged before it is kept: Haro's principle 10), and a language of languages (a
   declaration, and the court that Haro makes from it: principle 9).
2. **Each principle's part says its Haro ground**, in its sentence:

   | Principle | What Haro gives it, built | Where in the contents |
   |---|---|---|
   | 1 Read the tests | a language's case files, read as tours unchanged (rung 1) | Part IX, chapter 38 |
   | 2 Say exactly what happened | every claim judged and every refusal named (principles 4 and 13); a refusal expected by its name (rung 2) | Part III's sentence; chapter 39 |
   | 3 See the program as a graph | the graph from Haro's own reading of a program (`haro graph`) | Part IV's sentence; chapter 18 |
   | 4 Write down what changes | Haro's checker marks each function that touches the world; Testoor follows the calls and names the tour that does not set what it reaches (rung 4) | Part V's sentence; chapters 22 and 26 |
   | 5 Grade the evidence | Haro's design of proof is built on the grades: "proof is a grade of evidence a checker gives for exact source bytes, Testoor records it" (`PROOF.md` 0.1) | Part VI's sentence; chapter 30 |
   | 6 Test the tests | "a check that cannot fail is no check" (Haro's README); one verdict on two builds (`--twin`) | Part VII's sentence; chapter 40 |
   | 7 Keep a person's verdict | nothing of Haro's own: the principle is the estate's perception law | Part VIII, unchanged |

3. **Part V is rebuilt on rung 4.** The fourth principle stops being a habit that a person must remember: chapter 22
   names what can make two runs differ, from the code; chapter 26 names the tour that reaches it without setting it.
4. **A new Part IX tests a language made in Haro by its own cases**, and **Part X opens on Haro's own gate**: Aicha, an
   AI agent, proposes to raise an account's ceiling from 5,000,000 to 9,000,000 and is refused at the trust stage (case
   L7); the same change by an author the rule allows is admitted and undone byte for byte (L9). Both run through Testoor.

Unchanged: the seven principles and their order, the ruled subtitle, the tagline, Part VIII, and Part XI (any software)
as the proof that the principles are sound. The examples of the book are written in Haro, except in Part XI.

**What the book does not take from Haro, and why.** Rung 3 (every sentence of a language inside a limit, grade four for
a whole language) waits on the Haro desk (HARO-DECLARATION-DATA-01): its chapter is added to Part IX when it runs, and
the plan names it in section 4.4 only. Rungs 5 to 7 (a claim's class, the language's own gate, a graph per altitude) are
not built; the book tells the gate as it is today (section 4.4).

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
- **"Weather", "souvenir" and Testoor's "court" do not appear in the book's prose at all**; they stay in the commands
  and the files.
- **Haro's own words are Haro's, and the book uses them as Haro does** (version 10): a **declaration** (what a person
  writes to make a language), a **sentence** (a text written in that language), **admitted** and **refused**, a
  **refinement**, and the **court**, the program that Haro makes from a declaration to judge each sentence. "Court" is
  the language's own name, as "tour" is Testoor's: said in plain words where it is first used (chapter 4), mapped once,
  and never used for Testoor's shared shape of a verdict.
- **The verbs follow**: Testoor *runs* a test, where the command says `walk`; the tests *run* a path.

The same rule holds for the site.

---

## 4. The book

### 4.1 The plan

An introduction, eleven parts, 52 chapters, a conclusion and five appendices (contents version 13). The plan follows the
weight of TESTOOR-D07 and stands on Haro (section 2.4): the paradigm, its gate and Haro open the book (Part I), with the
need that Softanza had first for its own code; the seven principles follow, one to a part, each part's sentence saying
its Haro ground and what the principle gives the gate (Parts II to VIII); Part IX tests a language made in Haro by its
own cases; Part X returns to the gate, on Haro's own refinements; Part XI tells the use for any software as the proof
that the principles are sound.

| Part | Title | Its chapters |
|---|---|---|
| | Introduction: Testing in the agentic era | the agentic era; Softanza's paradigm, a refinement and its gate; Haro, where the paradigm is a rule, and a language of languages; Testoor made for that gate, from first principles; a tour and a graph; Testoor stands on Haro; any software as the proof; for whom the book is |
| I | Refinement-Oriented Programming, Haro, and the evidence a gate needs | 1 Why the agentic era needs another way of programming · 2 A refinement, and the gate it must pass · 3 Haro, the language in which every change is a refinement · 4 Haro, a language of languages · 5 Why a gate needs tests · 6 Softanza needed it first for its own code · 7 Six habits that Testoor does not follow |
| II | Read the tests, do not rewrite them | 8 A test, read as a tour · 9 Your first test, from start to finish · 10 Three ways of writing a test, all read by Testoor · 11 Expected results written in the code · 12 The library's tests, run on a version made from it |
| III | Say exactly what happened | 13 Five verdicts on one claim · 14 When a claim is false · 15 What a passing tour tells you · 16 A record of every run, and of what did not run · 17 The same verdicts for a person, a program and an agent |
| IV | See the program as a graph | 18 Functions as dots, calls as lines · 19 The paths that a tour takes · 20 Checking the graph against a run · 21 Which tours to run after a change |
| V | Write down what changes between two runs | 22 What can make two runs differ, found in the code · 23 A clock that the test sets · 24 A seed for every random choice · 25 Interruptions of a run, written in the test before it runs · 26 A tour that does not set what it depends on |
| VI | Grade the evidence | 27 Six grades of evidence · 28 True for many inputs · 29 True for every input inside a limit · 30 Proved by a checker |
| VII | Test the tests | 31 Would the tours find a mistake? · 32 A check that needs no expected result · 33 How Testoor's verdicts are checked · 34 This book, run by Testoor |
| VIII | Keep a person's verdict | 35 A person's verdict, recorded · 36 Four mistakes found by listening |
| IX | A language made in Haro, tested by its own cases | 37 A language declared in Haro, and its court · 38 A language's cases, read as tours · 39 A refusal expected by its name · 40 Two versions of Haro, one verdict |
| X | Testoor at the gate | 41 A refinement checked by Haro, run as a tour · 42 The tours that a refinement concerns · 43 A refinement kept on its evidence · 44 Stronger evidence for an agent's refinement · 45 Several options for one task, checked to agree · 46 A claim that an agent removed or rewrote · 47 What Testoor proposes, and a person decides |
| XI | Any software: Testoor outside Softanza | 48 A program in Python, tested by Testoor · 49 What Testoor does for any program, and what it does more with Haro · 50 Testoor in your team · 51 Testoor beside other testing tools · 52 A report for those who decide |
| | Conclusion: Seven principles for the agentic era | Refinement-Oriented Programming is built on them; Testoor applies them most fully to a program written in Haro; that they serve programs in other languages shows that they belong to testing itself |

Appendices: A, the ways of writing a test that Testoor reads; B, the commands; C, the records that Testoor writes; D, Haro
for the reader of this book, the words that its examples use; E, the glossary.

**"Proof" is a grade, so Part XI says "shows".** The Principal's words for the use on any software are "a proof of the
good design" (TESTOOR-D07). The book gives "proof" one meaning, grade five, what a checker establishes for all inputs, and
a contents reader of round 7 read "the proof that the principles are sound" as claiming that grade from one example. Part
XI's title and the conclusion now say that the use on programs in other languages **shows that the principles belong
to testing itself, and not to one project**: his idea, at its true size, in words that do not collide with the ladder. A
reader of round 8 refused the intermediate wording, "shows that they are correct", as more than one example can show.
"Sound" went too: in Part VIII it means what a person hears.

**Which depends on which, said once.** Testoor works on a program in any language; on a program written in Haro it does
more, because it uses what Haro knows (its graph, its checker's marks, its languages' cases). Haro's design of proof
names Testoor's ladder (`PROOF.md` 0.1), but the contents no longer say so: two readers in two rounds could not tell
which of the two depended on the other while both directions were on the page. The book says it where it belongs,
in chapter 30.

**A test and a tour.** A test is what a programmer or an agent writes; a tour is that test as Testoor reads it and
runs it. A principle, which is about testing in general, says "test"; a sentence on what Testoor does says "tour".
Three rounds of readers found the two words mixed, and the rule is now held in every sentence of the contents.

**Testoor brings no way of its own of writing a test.** An earlier version said "Testoor's own way" in one chapter and
set aside "a second language for writing claims" in another, and a reader caught the contradiction. The three ways
that Testoor reads are the library's, which existed before Testoor.

**Which parts need Haro.** The introduction says it once and chapter 49 lists it, in the same terms (version 13, after
a reader of round 9 found the two disagreeing): for a program in any language, Testoor runs the tours, judges their
claims and writes the record (`testoor run` takes a list of tests, each with the command that starts it), and takes the
graph from a tool written for that language (`testoor graph --lines`, not yet run on such a tool: section 4.4). For a
program written in Haro it does all that the other parts show: the graph checked against a run and the tours chosen
after a change (`probe`, `impact`), what can make two runs differ (`varies`), the clock, the seed and the interruptions,
many inputs and every input inside a limit (`exhaust`), the proofs of the checker (grade five, waiting on the Haro desk),
mistakes put in on purpose (`mutants`) and a language's cases (`cases`). So the examples are written in Haro, except in
Part XI.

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
each block is read from the build's record, never typed (C1, C11). Chapter 34 prints that record. No other AYOUNI book can
do this with its own subject, and it answers, on the page, the question a reader of a book on testing asks first: were
these examples run?

**Decided 2026-12-03, with Part VIII**: the book keeps a registry of perceptions of its own, `data/perceptions.json`, for
the claims its pages make that only a person can settle (chapter 36's two tones first), and its run walks with it, so the
record of chapter 34 counts them unperceived until a person has listened, by name, with their words.

### 4.4 What is owed before some chapters can be written

These stay in this document, not in the book (PRINCIPAL-AFFIRM-01, clause 4). Each was found by reading the contents'
sentences against Testoor's code and documents on 2026-12-01 (stzlib `a9b579322`):

- **Chapters 1, 2, 5 and 42 to 45** tell Refinement-Oriented Programming as the library does it today: a gate of five
  stages on the values that a program marks as open (`base/refine/stzRefinableCode`), and a sixth stage, evidence, in
  `stzVerifiedRefinement` (`TESTOOR_PROTOCOL_3.md` 6.15), measured by one guard of 35 assertions on a planted program.
  The wider environment of the paradigm is at the stage that the Softanza site states for it. Each chapter says which
  of the two it shows, and its runs are the guard's. Chapter 1's "a thousand changes in an hour" is the sentence of the
  Softanza site on the paradigm, and the author's to keep.
- **Part X shows six of the seven principles at the gate.** A person's verdict (Part VIII) is not part of the gate
  today, so the conclusion says that the paradigm rests on the principles, and an earlier version's "needs all seven at
  once" was removed after a reader counted.
- **Chapter 44** says that an agent cannot weaken the rule that applies to it: the policy's two settings are themselves
  behind a floor of trust (6.15). "Every claim true, a claim that could not be judged stops it" is the policy for an
  agent on a value whose tier reaches the policy's. The chapter prints that policy.
- **Chapter 45** is measured by the same guard: a planted `sort` with three options, of which `reversed` is named as
  the one whose tours answer otherwise.
- **Chapter 6** gives figures measured on 2026-10-05 at stzlib `044b9dcd2`, when the library was written in the
  language that Softanza has since retired. The chapter gives them with their date, names no language, and gives
  today's count beside them, read at build.
- **Chapter 17** says that the judge depends on no programming language: the core links no language's runtime. Reading
  a test file still needs a reader for its way of writing; the chapter says which readers exist.
- **Chapter 25** first said "a slow reply or a lost connection". Testoor's interruptions today are two: a second
  program stopped at a chosen moment, and the clock jumping forward (`testoor_clock.zig`, `Kind = { child_killed, skew
  }`). The contents now say those two.
- **Chapter 47** first said that an AI agent explains a failure and drafts new tours. In Testoor those are its own
  commands, and none uses an AI model: `explain` names the functions to suspect, `draft` writes six lines that hold no
  claim until a person writes one, `bind --confirm` records a person's name (6.16). The contents now say that.
- **Chapter 46** says that Testoor compares the record after a change with the record before it and names each claim
  that is no longer there. The comparison of two records is the `testoor inherited` command (6.14, the kind
  `missing`); it has been run on a library and an older version of it, never yet on an agent's change. That run is made
  before the chapter is drafted.
- **Chapter 33** says that Testoor's verdicts are checked against stored verdicts on tests a person decided: that holds
  today (the `golden/` folder, and 174 tests of the core). A run that puts mistakes on purpose into Testoor's own core,
  as chapter 31 does for a library, has not been made; it is made before chapter 33 is drafted, and the chapter then
  says both.
- **Chapter 30** says that grade five is the name Testoor's record gives to a checker's proof. The Haro checker proves
  that a function always ends; Testoor reading those facts for each function waits on the Haro desk
  (HARO-FACTS-CALLS-01). The chapter tells it by its stage.
- **Chapter 29** says fifteen lists (1, 2, 4 and 8), and every pair of steps at which two interruptions can happen. The
  second is the `testoor exhaust` command (at most six steps and 4,096 combinations); the first is a claim over a
  domain small enough to be tried whole. The chapter's runs give both, with their bounds.
- **Chapter 10** says three ways of writing a test, and that most tests of the library are written in the first.
  Testoor's first reader knew six forms; the chapter names the ones that its runs show, counted on the library at the
  pinned commit.
- **Chapter 36** tells four mistakes found by the author's ear; how they are told is his to confirm.
- **Chapter 50** says that a team makes Testoor run at each change to the program. Testoor gives, when it finishes, a
  number that other tools read (0, 1 or 2); a worked example with one such tool is written and run before the chapter is
  drafted.
- **Chapter 48** is run: on 2026-12-01 a program of two functions in Python went through the `testoor run` command,
  three claims true, one never reached, the number 1 at the end (testoor-book `examples/prices-python/`, with its
  record). Tests written in Python have gone through Testoor since 2026-11-03 (the guard
  `base/test/testoor/testoor_protocol_narrated.haro`, 55 assertions). **This document said until version 0.5 that no
  such run had been made: that was this desk's error.**
- **Chapter 49** says that the graph of a program in another language is taken from a tool made for the language. That
  half is not run: no graph has been taken from another tool's list for a program that is not written in Haro. The
  chapter says it at its true size until it is run.
- **Chapter 51** names JUnit and pytest and says that it shows Testoor working beside a tool that a team keeps. One such
  run, with one of the two, is made before the chapter is drafted; naming another project's tool is the author's call.
- **Chapter 9** says that a reader copies the Testoor program to a computer. A download of the program, with its
  SHA-256, exists once the site's Start page does.
- **Chapters 3, 4, 37, 39 and 41 are read on Haro's own files**, at haro `854f02b`: the ledger's declaration
  (`spike/ledger_v23.haro`, 88 lines) and the court made from it; case L6 (two limits on one account, refused as
  `ONE_LIMIT`), case L7 (Aicha's raise of a ceiling from 5,000,000 to 9,000,000, `AUTHOR aicha, POSTURE llm`, refused
  at the trust stage) and case L9 (the same raise by an external author, admitted, and undone byte for byte). Their runs
  are `testoor cases` on those files, made when the chapters are drafted. **Chapter 3 tells the paradigm at its true
  size**: in Haro today a refinement is judged for the values that a declared language opens to change (the cases of
  the verb `refine`); "every named thing is a refinement point, by the language" is Haro's principle 10, ruled, and
  the chapter says which of the two each example shows.
- **Chapter 22** gives Aicha's 52 functions of 189 that can make two runs differ, measured on aicha `91c45df` with haro
  `31ffd05`; the figure is read again at build. Haro's facts give one reason a function, the first met
  (HARO-FACTS-ALLREASONS-01), so 51 of Aicha's functions are doubts: the chapter gives the count with that bound, and
  names the sources it does not cover (a file, a person's input, another program and code loaded while running have no
  control line in Testoor's protocol: chapter 26 names a tour that reaches one, always).
- **Chapter 26** is the run of `study/haro/varies/` (stzlib `503237263`): the dice named twice, the same dice under a
  seed and a stepped clock named for nothing, the total reaching nothing.
- **Chapter 38** gives 134 cases and 483 claims, measured at haro `31ffd05` on both builds; the figures are read at
  build and move with Haro's case files (v0.81 began `cases/` folders of another shape, which Testoor does not read yet:
  the chapter gives what it read).
- **Chapter 40** is `testoor walk --cases --twin` with the fast build (`vm/zig-out`) and the checked build
  (`vm/zig-out-safe`); its claim is that the two printed the same bytes.
- **A chapter is owed to rung 3** and is not in the contents: every sentence of a language inside a limit, grade four
  for a whole language (Haro's `PROOF.md` 5.5). The study made 600 sentences from three forged grammars; all were
  judged, and the courts admitted 6, 6 and 0 of 200, because the grammar holds the shape and the court the rules. It
  waits on the declaration as data (HARO-DECLARATION-DATA-01) and joins Part IX when it runs.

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
| **Why** | The gate needs evidence · Haro and Testoor · Seven principles · The research | Refinement-Oriented Programming, its gate, and why Softanza needed Testoor for its own code first; Haro, the language in which every change is a refinement and a language of languages, and what it gives Testoor; each principle beside the habit of testing that it questions and its Haro ground; each idea of Testoor with the date of its first public code |
| **How** | How it works · Six grades · Runs that repeat · A language tested by its cases | read, run, judge, record; the grades with one example each; what can make two runs differ, found in Haro's code, and the clock, the seed and the interruptions that a test sets; a language made in Haro, its court and its cases run as tours |
| **At the gate** | A refinement checked by Haro · A refinement kept on its evidence · An agent's refinement · What Testoor proposes | Haro's own case of an AI agent's change refused, and of the same change admitted and undone; the tours a refinement concerns, and the record on which it is kept or refused; stronger evidence for an agent, and a claim that an agent removed; what Testoor drafts and a person finishes |
| **Any software** | A program in Python · In your team · Beside other tools | the run that shows Testoor outside Softanza, told as the proof that its principles are sound; the first day and the weeks after; Testoor beside a tool that a team keeps |
| **Start** | Download · The book | the program and a folder of two tests, with its SHA-256; the book's contents and a link to the press |

The first screen says the focus first: testing for Refinement-Oriented Programming, Softanza's paradigm for the
agentic era, on Haro, the language that makes the paradigm a rule. Its plain example is the run of chapter 48, which exists: four claims on a small program, three true, one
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
                        is Softanza and Refinement-Oriented Programming; any software shows that the design is
                        sound (TESTOOR-D07, "Good.")
      TESTOOR-BOOK-01 (b), the subtitle: DECIDED -- "(c)" of the four (TESTOOR-D08), in two levels (TESTOOR-D09);
                        closed in the ledger, line 452. The variant with the two words "testing framework" is
                        withdrawn: the ruled subtitle stands as it is
      TESTOOR-HARO-01 (a): DECIDED -- "Yes, re-ground Testoor on Haro, start rungs 1 and 2" (2026-12-02, TESTOOR-D13);
                        rungs 1 and 2 built (stzlib d3575b85c)
      TESTOOR-HARO-01 (b): DECIDED -- "Agreed, start rung 4" (2026-12-02), on this desk's recommendation that the
                        book wait for rung 4 and a new plan; rung 4 built (stzlib 503237263); the new plan is the
                        contents' version 11. The ledger's line 450, written before his words reached it, ruled (a)
                        a study with nothing built and (b) no wait; his own words supersede it, relayed to Central

      TESTOOR-SUBTITLESET-01: DECIDED -- "(a)" (the Principal, 2026-12-02, TESTOOR-D16): the setting (a), which the
                        cover carries; read so as the one question of two put as a choice among a, b and c
      TESTOOR-BOOKPLAN-01 (a): DECIDED in effect by the same words: the contents' version 13 is the plan written from
      TESTOOR-BOOKPLAN-01 (f): DECIDED -- "go for the introduction and Part I" (TESTOOR-D16); drafted, section 9
      TESTOOR-BOOKPLAN-01 (b), (c), (e), (g): DECIDED -- by this desk under the Principal's delegation, "take whatever
                        decision owed to me on my behalf and continue" (2026-12-02, TESTOOR-D20): (b) the subtitle
                        stays and Haro is named in the back cover's first line and in the introduction; (c) the words
                        as recommended; (e) the source in testoor-book, the published home the press's address and
                        testoor-site, each page published after his reading of it; (g) yes, a model's answer written
                        in the test as the clock and the seed are, designed in Part V's pass and built there if its
                        cost fits. Each stays his to change
      TESTOOR-BOOKPLAN-01 (d): DECIDED -- by TESTOOR-D17 (Q-NAME): the introduction opens on the name's story
      TESTOOR-PUSH-03: DECIDED -- under TESTOOR-D20; stzlib's main brought level with this desk's commits
      TESTOOR-OBSERVED-01: DECIDED -- under TESTOOR-D20; a protocol 3 run's count is `reached` (stzlib b707d1d8e)

    waiting:
      - TESTOOR-SUBTITLESET-01: which of the three settings of the two-level subtitle goes on the cover -> the
                 Principal (DECIDED above; kept here as raised, for the record of the stem)
                 [routed: raised again under a stem of its own, as the ledger's line 462 asks; it was
                 TESTOOR-COVER-02, whose stem it shared with a closed row]
                 class: perceptual
                 artefact: testoor-book assets/cover/subtitle-styles.png, at testoor-book f307273, on this machine
                 act: name a, b or c
      - TESTOOR-BOOKPLAN-01: the book and the site, after the re-plan on Haro -> the Principal
                 [routed: in this desk's chat, 2026-12-02; raised under a stem of its own, because the ledger's line
                 452 closed the stem TESTOOR-BOOK and with it the parts (c) to (i) of the earlier row]
        (a) the contents, version 13: DECIDED in effect (TESTOOR-D16); each title stays his call. class: naming
        (b) Haro on the cover: the ruled subtitle stays as it is; recommended, Haro is named in the back cover's first
            line and in the introduction's (section 2.4). class: naming
        (c) the words: "tour" stays, by his own sentence; plain words for the other travel words; Haro's own words used
            as Haro's, "court" among them (section 3). class: naming
        (d) the name's story: may the introduction open on the clock of Testour? class: naming
        (e) where they live: a repository testoor-book on the press (it exists on this machine, with no remote), a
            site testoor-site on GitHub Pages; and until then, whether this plan may be pushed with stzlib, which is
            public. class: outward
        (f) the go: DECIDED, TESTOOR-D16; the introduction and Part I are drafted (section 9) and wait for his
            reading, with five questions in testoor-book QUESTIONS-FOR-THE-AUTHOR.md. class: judgement
        (g) a rung for agents while they run: a model's answer written in the test as a recorded answer (section
            2.1); not built, not planned, his to ask for. class: judgement
        (h) the seven principles: their names and their count are the author's (section 2.2). class: naming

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

After rungs 1, 2 and 4 were built, the contents were planned again with Haro at the centre (section 2.4) and read
again:

| Round | What was read | The contents reader | The newcomer | What changed after it |
|---|---|---|---|---|
| 7 | version 10: eleven parts, 52 chapters, Haro in Part I, in each principle's part, in a new Part IX and at the gate | **3 serious**: "the proof" in Part XI's title claimed grade five from one example; "Testoor stands on Haro" beside "Haro's design of proof stands on these grades", so the reader could not tell which depends on which; the examples are written in Haro and nothing teaches the reader enough Haro, or how to install it. Wording: the six habits promised a reason in Parts II to VIII and three parts gave none; "three ways to sort" and the refused ceiling each told twice | **7 stops**: a refinement that was a change and then a text; a sentence of a bank's language; "there" in chapter 12; a judge that "depends on no programming language"; proof and checker used before they are said; stored verdicts compared with nothing named; Haro "built twice". The introduction gave about twenty new words in one paragraph | version 11: the introduction in short sentences, each with one new word, and a refinement shown as a text before Haro checks it; "uses what Haro knows" in place of "stands on", and Part VI says that Haro takes its design of proof from the grades; chapter 9 installs Haro and teaches the words a test needs, and an appendix gives the words the examples use; the checker said in Part V before chapter 30 uses it; Part XI titled "Testoor outside Softanza" and the conclusion "shows that they are correct"; each habit sends the reader to its part; two versions of Haro in place of two builds |

| 8 | version 11 | **3 serious**: both directions of dependence on the page, Testoor on Haro and Haro on Testoor, and chapter 49 crediting Haro with the clock and the mistakes that are Testoor's; "shows that they are correct" claims more than use elsewhere can show; chapter 16 said the number is zero when no claim is false, and chapter 48 gave 1 with no claim false | **4 stops**: "paradigm" never said; "saying verified of"; the platform's tests on "my program", with nothing to picture; "Haro takes its own design of proof from these grades", which went in a circle | version 12: one sentence of the introduction says that Testoor works on any program and does more with Haro; Part VI says that Haro's checker gives proofs and Testoor keeps them; chapter 49 says what Testoor does more with Haro, and that a team not writing in Haro installs Testoor alone; chapter 16 gives the three numbers as the code decides them (`testoor_logbook.zig`, `exitCode`); chapter 48 says the tour stopped before its end; chapter 12 tells what `testoor inherit` does; "names" became "lists" where a newcomer read it as giving a name |

| 9 | version 12 | **3 serious**: chapter 49 called the clock, the mistakes put in on purpose and the graph Haro's alone, while chapters 23, 31 and Part IV gave them with no limit; Part II said that a team's tests are evidence from the first day, and chapter 10 that a test written for another tool keeps running in that tool; Part II said that Testoor changes no line of a test, and chapter 12 changes one, in a copy | **2 stops**: chapter 4's list of four things in one sentence, with "domain" unsaid; "the same library offered in another programming language" | version 13: the introduction and chapter 49 say, in the same terms, what Testoor does for a program in any language and what it does for a program in Haro; Part II says that Testoor reads the tests written in a way it knows and that a test written for another tool keeps running there; chapter 12 says the one line it changes, in a copy, and tests a version made from the library; chapter 4 says the declaration's three things one at a time; "accepts" for Haro's "admits"; the checker has one meaning, Part V's. **Version 13 has not been read by a fresh reader**: the next round reads the version the Principal has seen |

**What the readers asked for and this plan leaves to the author:**

- **The name.** Every contents reader said that "Testoor" is never explained. The introduction is where it is said, if
  the author opens on the clock of Testour (row (d) of section 7).
- **What "agentic software" means.** The last contents reader wrote that software in which AI agents act is "the common
  meaning" of the words. The Principal asked the same question, and section 2.1 answers it from the record.
- **Other tools by name.** The newcomer could identify no "usual testing tool" until one was named; chapter 33 names
  JUnit and pytest. Whether the book names them is his.
- **How long a run takes.** One reader expected it. It belongs in chapter 32, with figures read from a run.
- **The subtitle in plain words.** The newcomer of round 8 asked for it, "How to test programs when AI agents write
  them". The subtitle is ruled (TESTOOR-D08, D09) and stays; the introduction says each of its words, "paradigm" since
  version 12.
- **Which languages besides Python get a graph, how long a run takes, how tests share their set-up.** Asked by the
  contents reader of round 8. The first is chapter 49's, the second chapter 16's, the third chapter 10's, each with a
  run behind it.
- **Programs that use a database or a network.** The contents reader of round 7 expected a chapter on testing code
  that talks to a database or another computer, once a false copy of a platform is set aside. Chapter 12 runs a
  platform's own tests on the program, and chapter 25 stops a second program at a chosen step; whether the book gives
  this its own chapter is the author's call, and it is drafted only with a run behind it.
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

---

## 9. The introduction and Part I, drafted (2026-12-02)

On the Principal's "(a), go for the introduction and Part I" (TESTOOR-D16), in the book's own repository, `testoor-book`
(local, no remote): its brief (`CLAUDE.md`, the framework 0.8), its decisions (`DECISIONS.md`), its questions for the
author (`QUESTIONS-FOR-THE-AUTHOR.md`), its plan (`src/structure.yaml`, the contents' version 13) and eight pages,
`src/en/00` to `07`.

**The book runs.** Every command a page prints is given to `haro` or `testoor` in one working folder: Haro's `spike`
folder at haro `854f02b`, with the book's examples laid over it, each page in a fresh copy (`tools/book_run.py`). A file
the reader saves and a file the page shows are blocks of their own; nothing printed is typed. **21 runs, all answer as
printed**, among them two that check what their page claims (a time under a second; a refusal's `why` and `todo` word
for word). `tools/build_reader.py` writes the pages as a reader reads them, `build/en/`, with every shown file filled
and every run's verdict, date and commit under it.

**What the pages show, all of it run:** the introduction's test of a two-function Haro program (3 claims true, 1 not
reached, exit 1) and the same record as data; chapter 1, an agent's fix judged by a run; chapter 2, the ledger's points
and floors and a refinement accepted, then undone to the same bytes; chapter 3, Aicha's raise refused at the trust stage
(`TRUST_FLOOR`) and its words accepted on a point floored `llm`; chapter 4, the ledger's declaration judged by the
meta-court and its court forged in place, a ledger accepted and one refused (`ONE_LIMIT`), and the ledger read back;
chapter 5, two refinements accepted by every stage, and a test of one day's postings that keeps its claim after the
first and not after the second; chapter 6, the library's figures of 5 October 2026 and a run repeated with one seed;
chapter 7, the six habits, and `testoor graph` naming the program's functions.

**The loop of section 6, run once through:** two fresh verifiers (introduction and chapters 1 to 3: wrong 11,
unsupported 4, overclaim 8; chapters 4 to 7: wrong 8, unsupported 4, overclaim 8), each item checked against the record
before its fix, the reports in `research/verify/`; one voice reading of the part; two newcomer readings of every page
(stops, first round to second: 11 to 6, 8 to 4, 6 to 4, 7 to 7, 8 to 7, 9 to 6, 7 to 4, 5 to 4). Among the verifiers'
findings, read in Haro's code at the pin: the gate's structural stage checks the ledger given and derivation the refined
one; the inverse is written in the same step; the charter's articles keep their numbers among six. **The readers found
what no reading of the code would: two sentences that contradicted each other, and a page that leaned on words only an
earlier page explained.**

**Owed before the part is published, by this desk:** the commits the pages cite are local (stzlib `503237263`, for the
185 tests) and reach main with the Principal's push; the book's examples and Testoor itself need a place a reader
downloads them from (Q-DOWNLOAD); the second newcomer readings still list words that a reader with no book on computing
meets for the first time, and a third reading follows the author's.

**His:** the five questions of `QUESTIONS-FOR-THE-AUTHOR.md` (the name's story, the voice of "What is usually done",
the order of size of chapter 1, where a reader gets Testoor, the working folder) and a sixth on naming other projects'
tools (Q-TOOLS); and the reading of the eight pages, `build/en/index.html`, after which a page moves from `draft` on his
word only.

**Part II, drafted the same day** (testoor-book `64ea146`), on the Principal's "Yes to all six, go for Part II"
(TESTOOR-D17), which also answered the part's six questions: the introduction now opens on Testour and its clock.
Chapters 8 to 12 run 12 commands of their own (33 in the book, all as printed): a test read as a tour with its steps
and claims by line; a first test written from nothing, with the six steps to Haro, Zig and Testoor; the library's three
ways of writing a test in one run; expected results written in the code (`#-->`); a library's test run on a team's copy
(`inherit`, `inherited`: 3 held, 1 broken). **Chapter 11 needed Testoor itself to change**: its Haro face skipped every
line beginning with `#`, and a Haro file of promises was UNJUDGED; the face now reads them (stzlib `0c169ad59`, 186 of
186 tests, goldens unchanged; protocol 3, section 6.2). The loop ran once through: two verifiers (8 to 10: wrong 5,
unsupported 3, overclaim 9; 11 and 12: wrong 4, unsupported 2, overclaim 5), one voice reading, two newcomer readings
(stops 37, then 27).

**Owed before the book is published, and the Principal's word decides each:** stzlib `503237263` and `0c169ad59` reach
GitHub's main with his push, since chapter 9 tells a reader to build Testoor from `0c169ad59` and chapter 10's third
test is judged only by that build; Testoor's own download (TESTOOR-DOWNLOAD-01) and the book's examples in a place a
reader takes them from. *(Both commits reached main with TESTOOR-D18's push; Part III moves chapter 9 to `336b660ce`,
below.)*

**Part III, drafted the same day** (testoor-book `231d4ab`), on the Principal's "push, then go for Part III"
(TESTOOR-D18). Chapters 13 to 17 run 16 commands of their own (49 in the book, all as printed): five verdicts in one
run (2 kept, 1 diverged, 1 unreached, 1 unjudged, 1 unperceived), and a promised error counted as a test that ran to
its end, which answers chapter 11's open question; a colleague's change to `Largest()` shown with `--values`
(expected -4, got 0) and the decision between the program and the test; one test KEPT on two programs that differ,
each with a mistake that only more inputs show; the record read line by line, a test HUNG at its deadline, a manifest
with a test owned and not run and one left out by name, and the exits 0, 1 and 2; the introduction's program in Haro
and in Python judged by one Testoor, and the same record when a manifest names an AI agent. **Chapter 14 needed
Testoor itself to change**: `--values` places under a claim that diverged the two results its test printed (stzlib
`336b660ce`, 187 of 187 tests, goldens unchanged; protocol 3, section 6.20). The book's `narrated.haro` prints them
and gained `ThenPerceived`; the Python example's manifest names its folder, so it runs from the working folder.

The loop: two fresh verifiers (13 and 14: wrong 2, unsupported 1, overclaim 4; 15 to 17: wrong 10, unsupported 1,
overclaim 11). Their main finding was a stage: the library's gate with its stage of evidence (protocol 3, 6.15) is
built, so the pages say so and keep "designed" for Haro's own gate (`TESTOOR_ON_HARO.md`, rung 6). Five newcomer
readings, one voice reading of the part, and a second newcomer round. **A newcomer found what neither verifier
did**: a `file` block is read after the chapter's runs, so chapter 14 showed the corrected program where the page
meant the colleague's (the book's FORM-02). The readers also asked each chapter to say Testoor's record words itself,
since a chapter is read alone; the voice reading asked that this be done as a line-by-line reading of the run, and
not as a pasted glossary.

**Owed for Part III, and the Principal's word decides each:** stzlib `336b660ce` reaches GitHub's main with his push,
since chapter 9 now tells a reader to build that commit and chapter 14's `--values` exists only there; Q-PYTHON17,
whether chapter 17 keeps its Python run, since the brief keeps other languages to Part XI. *(The push was made with
TESTOOR-D19, "push, then go for Part IV": main `fad56d86b`.)*

**Part IV, drafted the same day** (testoor-book, on TESTOOR-D19). Chapters 18 to 21 run 18 commands of their own (67
in the book, all as printed) on two new examples: `shop`, the introduction's two functions with `Average()` and
`Receipt()`, which call them, and `asked`, the same with `Ask()`, which calls by a name built while the program runs.
Chapter 18: `haro graph` lists four functions and three calls, and `testoor graph` writes the record, complete.
Chapter 19: a probe in each function of a copy, a walk against its graph (3 of 4 functions observed), and
`testoor report` names `Receipt()`, which no tour ran, owed a tour. Chapter 20: the record of `asked` is not complete,
and `testoor recall` names `Largest`, entered by the call that the graph did not show. Chapter 21: `testoor impact`
selects 2 of 3 tours for a change to `Largest()` and to `Total()`, and every tour of `asked`, its graph not complete.
**Part IV needed Testoor itself to change**: `testoor probe` refused every folder of the reader's working folder,
a clone of Haro, so `--into COPY` makes the copy and probes it (stzlib `c099870b9`, 188 of 188 tests of the core;
protocol 3, 6.8); chapter 9 now builds that commit. **And the book draws**: Testoor writes the graph as a record and
draws no picture of it, so the book's build draws each record as dots and lines, with the same facts in words under
it (testoor-book FORM-03). The Principal read one drawing in the session and asked that no text touch a line; the
lines leave from under each name since.

The loop: two fresh verifiers (18 and 19: wrong 1, unsupported 1, overclaim 6; 20 and 21: wrong 3, overclaim 7),
four newcomer readings, one voice reading of the part, and a second round of four newcomers. The verifiers found
that **chapter 2 stages the gate's evidence stage as next** while Parts III and IV called it designed: Haro's tenth
principle designs one gate in five stages, and the stage that reads Testoor's record is the sixth rung of
`TESTOOR_ON_HARO.md`, a proposal. Parts III and IV now agree with chapter 2. They also found three chapter
sentences larger than what Testoor does: it writes down the graph, the book draws it; it lists the functions that
the tours ran, not each path in order; `recall` names the function a hidden call reached beyond a tour's names, not
the call (testoor-book SAYS-01; the contents above carry the three sentences as the chapters print them). The voice
reading asked that each word be defined where the reader meets it, not as a setup copied from chapter to chapter.
**Both newcomer rounds stopped at one word of Testoor's own**: `observed` is a count on the line `graph` and a grade
on the line `ladder`, one under the other, the collision that TESTOOR-NAMED-01 settled for `named`.

**Owed for Part IV, and the Principal's word decides each:** stzlib `c099870b9` reaches GitHub's main with his push,
since chapter 9 now tells a reader to build it and chapter 19's `--into` exists only there; Q-SAYS4, the three
sentences at their true size or Testoor grown to the contents' version; Q-OBSERVED, whether Testoor renames one of
its two `observed`. *(All three decided the same evening under his delegation, "take whatever decision owed to me on
my behalf and continue" (TESTOOR-D20): the push made; the sentences kept at true size; the count renamed `reached` in
a protocol 3 run, stzlib `b707d1d8e`, which chapter 9 now builds. Q-PYTHON17 decided with them: chapter 17 keeps its
Python run.)*

**Part V, drafted the same evening** (testoor-book, on TESTOOR-D20's "continue"). Chapters 22 to 26 run 17 commands of
their own (84 in the book, all as printed) on three new examples: `dice`, two dice and a throw stamped with the time;
`worker`, a program that collects from a worker and starts it again; and `testoor/testoor_clock.haro`. **Part V needed
Testoor's clock in Haro**: the clock face that sets a test's seed, clock and interruptions lived only in the library's
file of the retired syntax, so a Haro test could set nothing, and the study of rung 4 printed the control lines without
setting anything. It is now `base/testoor/testoor_clock.haro` (stzlib 1ec52b451, comments corrected in cf49a1eca), a
file that loads nothing, with its test (6 stops, 25 claims, all kept on haro.exe); a program a test steers reads its
time from `ClockNow()`. Chapter 22: `haro check --facts` and `testoor varies` on the dice (6 of 16 functions can vary, 4
by chance, 3 by the clock), and Aicha's 52 of 189 quoted with Haro's commit. Chapter 23: a claim on the time different
at every run, true once the clock is frozen, then stepped. Chapter 24: seeds 7 and 8, the seed in the record, a run
with no seed. Chapter 25: an interruption at tick 3 and a jump of a minute, kept in the record as `weather`. Chapter 26:
two tests that pass, one listed twice by `varies --logbook` for chance and the clock, one listed for nothing.

**What the readers found**, in two fact-checks (22 and 23: wrong 5, unsupported 2, overclaim 9; 24 to 26: overclaim
10), five newcomers, a voice reading and five newcomers again. Three findings reach beyond the pages. **Haro's
`Clock()` is not the computer's clock**: it is the C runtime's `clock()`, the milliseconds since the program started on
Windows, the processor time used elsewhere; the clock file's comments said otherwise and are corrected. **The same seed
gives the same choices on the same system only**: Haro's `Random()` is the C runtime's, which differs between Windows
and Linux, so the clock file's choices are bound to an operating system where Testoor's core gives the library a
generator of its own; chapter 24's sentence says so (testoor-book SAYS-03). **Unseeded, Haro starts from the time in
whole seconds**: two runs a second apart throw differently, two within one second agree (MEASURE-01). And the library's
`WeatherKill`, which stops a real second program, is recorded green only on the runtime before Haro; the pages state it
as the library's code. Rung (g) of TESTOOR-D20 is designed as rung 8 of `TESTOOR_ON_HARO.md` (stzlib 7f4fce78a) and
waits on the Haro desk for a model call named as its own kind in the checker's facts.

**Owed for Part V, and the Principal's word decides each:** stzlib's main brought level with 1ec52b451, 7f4fce78a,
cf49a1eca and this entry, since the book's clock file is a copy of cf49a1eca; from the Haro desk, a model call as its
own kind in the facts (rung 8). *(Main brought level with all four and Part V's entry the same evening, 33ead71dc, under
TESTOOR-D20.)*

**Part VI, drafted 2026-12-02 and 2026-12-03** (testoor-book, on the Principal's "continue p=next part"). Chapters 27 to
30 run 17 commands of their own (101 in the book, all as printed, at Haro 854f02b). **Part VI needed a claim over many
inputs that a Haro test can make without loading the library**: `TestoorProperty` lives in the library's file of the
retired syntax, so a test of the book's programs could earn no grade above 2. Testoor grew `testoor property TOUR
--domain ...` (stzlib 7566bfd38, d1eafdf08, 04a4a575e, 60681ec3c; protocol 3 section 4.7): it runs the test once per
input, the input in the variable TESTOOR_INPUT as JSON, read by `base/testoor/testoor_input.haro` (a file that loads
nothing, with its test, 14 claims); it tries a domain whole when it is no larger than `--tries`, shrinks the first
failure one run per candidate, and keeps the input as found beside the counterexample. The clock file learned
`TestoorPick`, which reads TESTOOR_SCHEDULE, so `testoor exhaust` walks a Haro test's schedules. Chapter 27: a probed
copy of `shop`, grades 0 to 2 from `walk --ladder` and `report`, then grade 3 (100 of 2,047 lists) and grade 4 (15 of
15). Chapter 28: the colleague's `Largest()` refuted at the eleventh list, found as `[-14]` and shrunk in four steps to
`[-1]`, and again from the seed 42, found as `[-5,-4,-1,-18]`; the introduction's holds on 200 lists, grade 3. Chapter
29: the empty list found by trying a domain whole; the worker's race, 30 of 36 schedules, and its correction, 36 of 36.
Chapter 30: `haro check` names a text added to a number; `haro check --facts` and `testoor varies` on `shop`, 0 of 4.

**What the readers found**, in two fact-checks (27 and 28: wrong 4, unsupported 3, overclaim 9; 29 and 30: wrong 3,
overclaim 8), four newcomers, then a voice reading and four newcomers again, and a fact-check of the revision. Five
findings reach beyond the pages. **The checker's facts are a search, not a proof**: Haro's own source says so
(vm/src/types.zig, "It is NOT a proof"); it marks `see`, a write to a `$global` and sixteen named functions, and
`SysGet`, `FGets`, `Dir`, `FExists` and `Rename` are not among them, so `testoor varies` cannot list the book's own
`TestoorInputText()`, whose result changes at every run of `testoor property`. Chapter 30 says "proves" only of the text
+ number line, and its sentence changed (testoor-book SAYS-04). **Grade 2 is a tour that kept its claims, not a claim
about the function**: `Total()` stands at 2 from the test of `Average()` (SAYS-05). **A shrink ends where no candidate
fails, which is not always the smallest failing input** (protocol 3 section 4.3; SAYS-06). **The grades of `testoor
property` and `testoor exhaust` stay in their own record**, so a walk's floor counts grade 2 at most for a test of the
book's programs: taking them into a walk's ladder is protocol 3 section 4.7's next step, and chapter 27 says so. **A
page stated a list that no program printed**: chapter 28 told its shrink from the eleventh list, which Testoor's record
did not hold; the record now keeps `found` (60681ec3c) and the page quotes it. Two defects of Testoor were found by
running the pages and repaired before they were printed: `testoor property` read a missing tour file as a
counterexample (now exit 2, d1eafdf08), and `testoor exhaust` exited 0 on a refutation (now 1, 04a4a575e).

**Owed for Part VI, and the Principal's word decides each:** stzlib's main brought level with 7566bfd38, d1eafdf08,
04a4a575e, 60681ec3c and this entry, since chapter 9 builds Testoor from 60681ec3c; from the Haro desk, the built-ins
that read outside the program added to the checker's facts (TESTOOR-FACTS-SOURCES-01). Chapter 49's contents sentence
says that Testoor "keeps the proofs of Haro's checker"; it is said at its true size, "is designed to keep", when Part X
is written. *(Main brought level with Part VI's commits the same night, 5ed26a831, under TESTOOR-D20.)*

**Part VII, drafted 2026-12-03** (testoor-book, on the Principal's "continue"). Chapters 31 to 34 run 17 commands of
their own (118 in the book, all as printed, at Haro 854f02b), and the book is now run by Testoor itself: 35 tours, 226
of 226 claims kept. **Each chapter needed an addition to Testoor before it could run on the book's programs, which
load nothing.** Chapter 31, mistakes put in on purpose: `testoor mutants --into` takes a copy that `testoor probe
--into` made inside a git work tree, which a reader's clone of Haro is (3aaac8759); the survivor's finding said "no
claim depends on what this return answers", false when one example sits where the mutant agrees (`Average([0, 1])`,
1 - 0.5 = 0.5), and now says no claim told the two answers apart (64d28496d). Chapter 32, the check with no expected
result: `testoor excursions --input NAME --show FUNC` writes the three-ways test for `testoor property` to run once per
input, and `TestoorShown()` writes a value as JSON for the comparison (3aaac8759); a raise claim written as a literal
left every run unjudged and is joined at run time now (bbcc13e75); on 200 lists the book's class `PriceList` shows its
planted mistake at the second, shrunk to `[0, -1]`, and the corrected class holds, grade 3. Chapter 33, Testoor's
verdicts checked: `testoor golden DIR` judges stored cases again, the person's account compared first (61911b702,
150ce13f1); eight one-line mistakes put into `testoor_verdict.zig` were all caught, seven by the stored cases (2 to 74
files each), the eighth, an exit code of 1 read as finished, by another core test alone (protocol 3 section 6.21).
Chapter 34: `tools/book_tour.py` runs a chapter as a tour printing Testoor's protocol, `tools/book_testoor.py` gives
the book to `testoor run`, and a `record` block prints the record (testoor-book FORM-04).

**What the readers found**, in two fact-checks (31 to 34: wrong 11, unsupported 3, overclaim 18), four newcomers, then a
voice reading and four newcomers again. Three findings reach beyond the pages. **A stored case carries the reading
rules it was judged with, so a change to the reader's own rules passed every case unseen**: chapter 33 took the rule
`detail` out of H7's `meta.json` "as if the judge were changed", and nothing held `testoor_reader.zig`'s Haro face to
it; a test does now (fbff733f2, core 195 of 195), and the face without the rule fails it and no other test. **The book
does not judge itself through Testoor alone**: the book's program decides each block's claim and Testoor gives each
chapter its verdict, the record and the exit code; chapter 34's sentence says so (SAYS-09). **A stage line called built
work designed**: the knob-space excursion is `StzRefineVerified`'s `Excursion(point)` (6.15); chapter 32's designed
line is rung 5 of TESTOOR_ON_HARO.md, a claim that says how closely it compares. Chapter 9 says where Haro's `spike`
comes from and not where the book's own examples come from, which every part since Part IV uses: owed with the
download that TESTOOR-D17 placed on the site's Start page.

**Owed for Part VII, and the Principal's word decides each:** stzlib's main brought level with 3aaac8759, bbcc13e75,
64d28496d, 61911b702, fbff733f2, 150ce13f1 and this entry, since chapter 9 builds Testoor from fbff733f2; the book's
examples downloadable, for chapter 9; a stored case of a tour that ends with the exit code 1 and prints no ending text. *(Main brought level with Part VII's commits, c29b4e240, under TESTOOR-D20.)*

**Part VIII, drafted 2026-12-03** (testoor-book, on the Principal's "continue"). Chapters 35 and 36 run 9 commands of
their own (127 in the book, all as printed; the book run by Testoor, 37 tours kept). **No addition to Testoor was
needed**: the perception registry of protocol 3 section 6.13 is built, and both chapters run on it. Chapter 35 walks a
test of the sound plane's three voices with the library's own verdicts (`examples/voices/perceptions.json`, stzlib's
`base/perceptions.json` with its artefact fields restated so that no file of the former host language is named): 3
unperceived without the registry, 2 kept and 1 owed with it, the Principal's words beside each kept claim in the record;
a `yes` without a name is refused (exit 2); `testoor perceptions` finds the formant voice past due on 2027-01-02.
Chapter 36 tells the four reports of the morning of 14 August 2026 from the library's own sources (the voice plan, and
commits 7c105f3ea, 2103daf47 and 7f8a925a1), then writes the first again in a file of the book: `tone.haro` writes one
second of a 440 Hz tone at 22050 samples a second, once with its own rate in the WAV header and once with 44100; every
counted claim holds on both files, read back from disk, and the two heard claims stay unperceived for the reader's ears.

**What the readers found**, in a fact-check (35 and 36: wrong 4, unsupported 3, overclaim 3), two newcomers, then a voice
reading and two newcomers again. Two findings reach beyond the pages. **Haro's `Sin(0.0f)` gives the whole number 0**,
which then refuses to mix with a float, so `tone.haro` wraps each sine in `Float()` (routed to the Haro desk,
TESTOOR-HARO-SINZERO-01). **A verdict outlives the file it was given on**: the voices' two `yes` date from 27 September
2026, and nothing ties them to the bytes heard; protocol 3 section 6.13 names the next step, a verdict kept with the
SHA-256 of the artefact (c64e9d694), and chapters 35 and 36 say so. The words "ring" for a buffer of samples are written
"circular buffer" in the book, to stay clear of the retired host language's name.

**Owed for Part VIII, and the Principal's word decides each:** stzlib's main brought level with c64e9d694 and this entry;
from the Haro desk, `Sin()` of a float giving a float (TESTOOR-HARO-SINZERO-01); and his own listening, if he wishes it,
to the two tones the book writes (chapter 36's `sound/tone_right.wav` and `tone_wrong.wav`), which the book leaves to
its reader. *(Main brought level with Part VIII's commits, c27a9e26d, under TESTOOR-D20.)*

**Part IX, drafted 2026-12-03** (testoor-book, on the Principal's "go next"). Chapters 37 to 40 run 9 commands of
their own (136 in the book, all as printed; the book run by Testoor, 41 tours, exit 0), on Haro's own files at the pin
854f02b and on v0.82's two builds (testoor-book PIN-02). Chapter 37 reads the ledger's declaration, 88 lines, and runs
its court: `check` on a sentence accepted (the court's eight lines in full) and on one refused, `diagnose` for the
refusal's machine form, and the five things that a test of a language can state. Chapter 38 runs `testoor cases` on
the ledger's file of cases (26 claims) and `testoor walk --cases` on Haro's ten files named `court_cases.json`, nine
languages: 144 steps, 134 cases, 349 claims kept, 339 stated by the cases and 10 of Testoor's own; a file of another
shape, `v12/forms_cases.json`, is named as such, exit 2. Chapter 39 saves four cases, one expecting the wrong name
on purpose: `expected: ONE_LIMIT`, `got: RATIONALE, citing article:1`. Chapter 40 adds `--twin`: 36 claims on the
ledger, 483 on the ten files, every claim of the two builds kept.

**One addition to Testoor**, found by chapter 39's first reader, who could not tell which name the court had given:
under a claim that failed, `testoor cases` prints the result expected and the result the court gave (756f13669, core
195 of 195; chapter 9 builds it). Two decisions of the plan for Testoor on Haro were written for these pages
(ffd5abccf): rung 2's next part, each case's expected refusal checked against the declaration's codes, and protocol 3
section 6.18's designed part, one verdict across systems.

**What the readers found**, in two fact-checks (37: wrong 1, unsupported 2, overclaim 2; 38: 1, 0, 4; 39: 1, 1, 1; 40:
1, 3, 5), four newcomers, then a voice reading and four newcomers again. Three findings reach beyond the pages. **The
programs moved and the files did not**: the runs used v0.82's fast and checked builds while Haro's files stay at
854f02b, whose ten files of cases are byte-identical to 31ffd05's; PIN-02 records it, and the whole book ran again.
**Chapter 9's reader cannot get v0.82 from a release**: Haro's page of releases offers v0.51 as its latest, while the
book runs v0.82 built from Haro's main (6152918), so step 1 of chapter 9 gives a reader an older haro than the book's
(TESTOOR-BOOK-HARORELEASE-01, routed to the Haro desk through Central). **The plan's numbered parts are called phases
in the book**, so that "step" names only a step of a tour; the plan's own word, rung, stays in the plan and in the
pages' sources.

**Owed for Part IX, and the Principal's word decides each:** stzlib's main brought level with this entry; a Haro
release at v0.82 or later, for chapter 9 (TESTOOR-BOOK-HARORELEASE-01); the declaration as data, for rung 3
(HARO-DECLARATION-DATA-01, routed 2026-12-02); and, on this desk, Haro's files of cases of other shapes read by
`testoor cases` (protocol 3 section 6.18) and rung 2's check of expected codes against the declaration, the next
lines of chapters 38 and 39. *(Main brought level with Part IX's commits, e6aa9b171, under TESTOOR-D20.)*

**Part X, drafted 2026-12-04 to 2026-12-10** (testoor-book, on the Principal's "go"). Chapters 41 to 47 run 37 commands
of their own (173 in the book, all as printed; the book run by Testoor, 48 tours, exit 0), on Haro's files at the
pin 854f02b and on Haro v0.84 (testoor-book PIN-03). **The part needed the gate itself.** Chapters 2 and 5 promise that
Part X shows the gate asking Testoor on the bank's ledger; what was built, `StzRefineVerified` (protocol 6.15), runs on
programs that load the library, and the book's programs load nothing. So `testoor gate` was built: the stage of
evidence on a court made by Haro (protocol 3 section 6.22; stzlib 62c03fa08, a69cdfbb3, 0d2f46e9d; core 205 of 205). It
asks the court first; finds the cascade, the functions that a points file lists as reading the value and their callers
in the graph; walks the tours that name one of them, on the sentence as the refinement leaves it; decides by posture
and tier; writes a record that `--again` walks again; removes what the court wrote when it refuses, an earlier kept
refinement set aside and put back; and compares several options for one value.

Chapter 41 runs Haro's own refinement cases as a tour (L7 refused at the trust stage, L9 admitted and undone byte for
byte). Chapter 42 shows the cascade and the choice of the tours on the book's program, `examples/branch/bank.haro`,
twelve functions. Chapter 43 keeps a raised ceiling, walks its record again with its seed, refuses a lowered ceiling
for one claim, and undoes the kept one through the gate. Chapter 44 declares the gate's policy as a language in Haro,
56 lines, forged in the chapter: an agent's words for a message are refused for one claim unjudged, the same words from
a trusted author are kept, and the agent's refinement of the policy is refused by the policy's own court as
`TRUST_FLOOR`. Chapter 45 compares three ways of writing the limit's rule, and names `amount < daily`. Chapter 46
rewrites the claim that refused the lower ceiling, gets the change kept, and finds the claim with `testoor inherited`.
Chapter 47 lists the functions to suspect and drafts six lines for a function that no tour runs.

**What the readers found**, in two fact-checks (41 to 44: wrong 8, unsupported 3, overclaim 8; 45 to 47: wrong 3,
unsupported 4, overclaim 8), seven newcomers, then a voice reading and seven newcomers again. Five findings reach
beyond the pages. **A seed that reached no test**: a Haro tour is started as `haro FILE`, so the run's seed, kept in
every record, controlled nothing; every walk now gives a tour `TESTOOR_SEED` (0d2f46e9d). **A claim of refusal that an
acceptance satisfied**: `refused` asked only for a first line other than `ok`, and an accepted refinement prints
`admitted:`; Testoor now asks both, and Haro's guard keeps the weaker rule (TESTOOR-HARO-REFUSEDREFINE-01, routed).
**A policy guarded on one side only**: the policy's floor refuses an agent's refinement of the policy, and the gate
still reads any policy that its court accepts; chapter 44 says the two conditions on which an agent cannot weaken the
rule (it does not write its own posture; it reaches the policy only through refinements), and its sentence says only
what the court does. **A proof that proved the wrong thing**: chapter 41 showed the ledger unchanged after the tour,
which it would be without any copy, since the court never changes the ledger; what Testoor's copy protects is the
folder. **A word in Haro's runtime**: a court asked for a file that is not there prints a line that names the former
host language, "Ring runs nothing then either" (TESTOOR-HARO-RUNTIMEWORD-01, routed).

**Owed for Part X, and the Principal's word decides each:** stzlib's main brought level with this entry; from the Haro
desk, the guard's `refused` on a refinement and the runtime's line above; a Haro release at v0.82 or later, for chapter
9, still open (TESTOOR-BOOK-HARORELEASE-01); and, on this desk, the five next steps that protocol 3 section 6.22
names, each the next line of a chapter of this part. *(Main brought level with Part X's commits, d5fa518a9, under TESTOOR-D20.)*

**Part XI, drafted 2026-12-20** (testoor-book dd79948, on the Principal's "continue"). Chapters 48 to 52 run 30
commands of their own on programs written in Python, with the Testoor program alone (203 in the book, all as printed;
the book run by Testoor, 53 tours, exit 0), on Haro v0.86, the shared build since 17 December (testoor-book PIN-04; one
page moved, chapter 30, whose `haro check` gives back 1 on an error since v0.85). The book's runner accepts a `python`
command on a page (RUN-07). One program serves chapters 49 to 52: `examples/shop-python`, the shop of chapters 18 to 21
written again in Python, with the two files that a team writes, a tool of 90 lines that prints the program's functions
and calls and a watcher by which each test names the functions that it runs.

Chapter 48 reads chapter 17's Python test as a team's first: three claims true and one not reached, the program
corrected, a test that never ends ended at its deadline. Chapter 49 makes the graph from the tool's lines, shows a call
that the tool cannot follow and a tool that does not say that it looked, grades the four functions, checks the graph
against a run, chooses the tests after a change, and sets the two lists side by side: what a program in any language
gets, and what Haro adds. Chapter 50 follows a team: its old tests run unchanged on day one (two not judged, one
`BROKE`), then one line in a test, then claims; a floor in a manifest; a change read from `git diff`; a higher floor for
the code that handles money, not met until a person writes the claim. Chapter 51 keeps the team's unittest tests: a
file of 56 lines makes each of its results a claim, with what unittest found under a false one, in one record with the
tests written for Testoor. Chapter 52 writes the report for that program and reads it with the four questions of a
person who decides.

**What the readers found**, in two rounds: fifteen readers of the first draft (for each chapter, a fact-check against
the code, a fact-check of the examples and the references, and a newcomer), then nine of the chapters written again
(five newcomers, two for the voice, two for the facts that had changed). `research/verify/48-52.md` in the book holds
each finding. **Part XI's subject was where Testoor was weakest, and the readers found it.** Testoor changed in
these ways (701f982d1, bfb469ef6, 9656277c5, cf63db163; protocol 3 sections 5.2, 6.23 and 6.24; core 210 of 210):

- a graph from another language's tool was recorded as complete after a reading that knows Haro's forms only; the lines
  now name their language (`LANG`) and say whether the tool looked (`LOOKED|late`), and a file that is not Haro's is
  never read by Haro's rules;
- a test's names were read with Haro's rules, where `//` begins a comment: in Python it divides, and a test could be
  left out under a complete graph; a test in another language is read word by word, letters outside ASCII included;
- every graph said `"fold":"ascii"`, so Python's `Total` and `total` were one function; a unit in another language
  compares names as spelled, in the graph and in a diff;
- a late line for a function that no line lists was dropped; lines with no `FILE` gave a graph of 0 nodes; a changed
  Python file was read with Haro's rule for comments, and each of its changed lines is now taken as code;
- `>` in Windows PowerShell 5.1 writes UTF-16, which Testoor could not read: the record that a page told the reader to
  send into a file could not be given to the next command, in every chapter from Part IV on. Testoor reads every file
  that a person names as the text it holds. The book's runner starts commands without a shell and never met it;
- `testoor run --impact FILE` gives a run the record of what a change reaches, so that a team's server needs no
  program of its own between two of Testoor's commands.

On the pages, the most repeated correction is the grade `exemplified`: every chapter said "a test checked the function
and found it right", and the code asks that the tour that ran the function ran well, whatever its claims are about.
Chapters 51 and 52 now show the case: `largest` is `exemplified` while a claim about `largest` is false. The manager who
read chapter 52 a second time: "I trust the page more: it shows its own limit on a real case."

**Owed for Part XI.** On this desk: the four next steps and the four designed things of protocol 3 section 6.23, each
the last line of a chapter of this part; a stored case for a diff that changes two names that differ by a capital
letter; the conclusion, "Seven principles for the agentic era". **Chapter 9 names no place to copy the book's examples
from**: five readers looked for the step and found none. The place is the book's public repository
(TESTOOR-BOOK-ONLINE-01, below), and chapter 9 gets the step when it exists. From the Haro desk, still open: a release
at v0.86 or later for chapter 9 (TESTOOR-BOOK-HARORELEASE-01).

**The conclusion, drafted 2026-12-20** (testoor-book 98871f6, on the Principal's "continue"). "Seven principles for the
agentic era" is a page of its own, without the ten elements of a chapter (testoor-book FORM-05): the contents' sentence in
bold, word for word; the seven principles side by side, each with the habit it replaces and what the book shows of it;
what the gate gets from them; why Haro does more; that a person reads the record and decides; the reach beyond one project,
at its true size, one program in Python and five of the seven principles at work in it; the book's own run; and one
sentence of the cover for each of the three readers. It holds no run. A fact-check against every chapter it names found
fourteen statements larger than the chapters, and each changed the page: the gate of Part X asks every claim to be true,
and a grade for each tier is its next step; the functions that read a value come from the authors' list, not the graph; a
person's verdict enters a record only on a run given the people's verdicts (testoor-book `research/verify/53.md`).

**The book is ready for its public repository** (testoor-book PUBLISH-01): `LICENSE.md` in the house's shape, a public
`README.md` in the house's voice, the reader committed at `en/index.html` with the house's colophon line and a Draft
banner on every page, and chapter 9's step 2, which copies the book's examples from `github.com/mayouni/testoor-book`.
The house's gates on the book: `tree` passed; `history` passed with two warnings (the author's name and address on every
commit, as on the other books; one folder of this machine in an earlier commit of a research note). The reader carries 65
phrases that the house's voice rule lists, nearly all the book's own subject: the fifth verdict, "a person has not yet
judged it", and a test that "did not run". How the house reads them is the house's decision. Creating the repository and
pinning it in the house wait for the Principal's "go", which the house's rule asks at the moment of publishing.

**Published 2026-12-20** (TESTOOR-BOOK-ONLINE-01, closed), on the Principal's "I let you decide. The book must be
published as a publi github repo of course, like the other books, wintn a printable PDF version that I can print (with the
covers and everything)" (testoor-book RULINGS TESTOOR-D22). The book's repository is public, `github.com/mayouni/testoor-book`
(main ddc2a8a). Its press edition, `tools/print_book.py` on the Softanza book's setting, makes one PDF of 468 pages with both
covers full bleed, attached to the release `proof-copy-2026-12-20` (SHA-256 317a65a6..., from ca2114b). The AYOUNI house
lists it as its fifth book (ayouni HOUSE-49, 737447f; this desk edited the house for this one act, as the Aicha desk did):
the reader at `https://mayouni.github.io/ayouni/books/testoor/en/` and the PDF at `.../books/testoor/book.pdf`, pinned by
its SHA-256 and checked live. The house's site gate reads the reader with three entries of its voice allow list, each with
its reason (the fifth verdict's name, "a person has not yet judged it"; a test that "did not run"; "is not tested").

**The voice, corrected the same day** (testoor-book TESTOOR-D23, 136aa4a). The Principal, with a picture of chapter 49's
section "What I chose not to do": "I todl you before that you should not write the book in your name as an AI but in the
name of me, the human authoer!!". He had ruled it for every book on 2026-11-30 (AICHA-D25). The section, whose 124
paragraphs across the 52 chapters began "I refused", spoke as the one who built the thing, and for Parts X and XI that was
this desk. It is "The choices of the design" now, each choice said of Testoor, Haro, the gate or the page in the third
person, its reason kept; the book's `CLAUDE.md` says so. The repository was already public with the old text when the
words came; the corrected text replaced it within the hour, and the PDF and the site carry only the corrected text.

**The book's online repository, and the AYOUNI site (TESTOOR-BOOK-ONLINE-01).** The Principal, in chat, 2026-12-20:
"later, do not forget to make the book online repo on github and add it to the AYOUNI site". Decided by him: this
desk makes the book's public repository on GitHub and adds the book to the AYOUNI site once the remaining parts are
drafted, Part XI and the conclusion. Relayed to Central the same day (softanza `mailbox/stzlib-testoor.md`).
