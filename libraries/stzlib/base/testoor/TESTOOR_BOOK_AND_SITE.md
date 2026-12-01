# Testoor: the book and the site, a design

*Version 0.3, 2026-12-01, desk stzlib-testoor. For the Principal to read before a page is written. This document is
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
| 3 | **The product and the platform are two things.** | AICHA-D25: "I still don't see a clear separation between what Aicha is and what Softanza is" | a new chapter 4 and a rewritten Part VII | chapter 9, "What Testoor does for any program", says what Testoor does for any program and what it does for a program written in Haro |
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

## 2. What Testoor is (the Principal's three parts, 2026-12-01)

The Principal ruled the identity on 2026-12-01 (testoor-book `RULINGS.md`, TESTOOR-D04): "We need a more declarative
title : that conveys a claer identity to testoor as a testing framework, but also as agraph and tour based approach to
testing for agentic software". Three parts, which the title block, the introduction and the site's first screen each
say: **a testing framework**; **an approach based on graphs and on tours**; **for agentic software**.

> **Testoor is a testing framework for agentic software, which is software that AI agents help to write and to run.
> It draws a program as a graph of functions and calls, runs each test as a tour through that graph, and records what
> each tour showed: which claims were true, which paths were taken, how strong the evidence is, and what only a person
> can still check.**

The sentence this replaces said only what Testoor does with the tests a team already has. That stays true, and it is
now the second thing the book says, not the first.

What follows from it, for the book and the site:

- **What Testoor is:** one program (the `testoor` command, written in Zig, with no runtime of its own), a format of
  ordinary text lines in which a test prints its claims, and a record of every run that people and programs both read.
- **What it does that a usual testing tool does not:** it reads tests in the ways a team already writes them and changes
  none of them; it gives every claim one of five verdicts and counts each separately; it names the paths through the
  program that the tests took, before any percentage of lines; it grades evidence on six steps, up to proved; it lets a
  test decide the time, the random choices and the interruptions of its run, so a failure happens again when asked for;
  it keeps a claim that only a person can settle waiting for that person, and records who they were and what they said.
- **What Softanza adds** (chapter 9): the Haro language, whose programs Testoor reads whole and draws as a graph of
  calls; the Softanza library, the first and largest body of tests Testoor read; the AI agents that propose tests for
  Testoor to check.
- **For whom:** the programmer, the person who reviews code written by an AI agent, the manager who decides whether a
  new version goes to its users, the teacher of programming, and the AI agent that reads the book as data.

**The title block** (the subtitle and the cover are ruled; each other line is the author's call, as for Aicha):

- Title: **Testoor**
- Subtitle: **A testing framework for agentic software: every program a graph, every test a tour**. Ruled on
  2026-12-01: the Principal chose "(c)" among three drawn on the cover (testoor-book `RULINGS.md`, TESTOOR-D05). The
  first subtitle, "Evidence that a program works, from the tests it already has", is withdrawn (TESTOOR-D04).
- Tagline, proposed: **An agent writes the code. A tour tests it. A person reads the record.** The tagline first
  proposed with the subtitle repeated it once he chose (c), so it names the three who act in the book: the agent, the
  tour, the person.
- Series line, proposed: Fifth of the AYOUNI books (the Softanza book is the first, the Zayn book the third, the Aicha
  book the fourth); the press's to confirm.
- The cover: the white front, on his word of 2026-12-01, "Cover white." (TESTOOR-D03). The back is composed on the
  same ground (testoor-book `assets/cover/cover.png`, `back.png`, `front-and-back.png`), every line of it a proposal.

**What "agentic software" means in the book.** The contents say: software that AI agents write and change. A reader of
the contents pointed out that an earlier draft also said "or in which agents do part of the work", and that no chapter
tested such software: the sentence was narrowed to what the book delivers. The last contents reader called software in
which AI agents act "the common meaning" of the words. If the Principal means both, a part is owed on tours for a
program in which an agent acts while it runs (section 7, row (g)).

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

An introduction, ten parts, 36 chapters, a conclusion and four appendices. The order follows the subtitle: a test is a
tour (Part I), a program is a graph (Part II). A part's title names what the part gives, and its first chapter is that
thing.

| Part | Title | Its chapters |
|---|---|---|
| | Introduction: When programs write programs | what a program, a test and an AI agent are; what agentic software is; what Testoor is: a testing framework, a tour, a graph; for whom the book is |
| I | A test is a tour | 1 A test, read as a tour · 2 Your first test, from start to finish · 3 When a claim is false · 4 What a passing tour tells you |
| II | A program is a graph | 5 Functions as points, calls as lines · 6 The paths that a tour takes · 7 Checking the graph against a run · 8 Which tours to run after a change · 9 What Testoor does for any program |
| III | The record of a run | 10 A record of every run · 11 Five verdicts on one claim · 12 What ran, and what did not |
| IV | The tests a team already has | 13 More than one way of writing a test · 14 Expected results written in the code · 15 The first tests that Testoor read · 16 The platform's tests, run on your program |
| V | Runs that repeat exactly | 17 A clock that the test sets · 18 A seed for every random choice · 19 Interruptions written in advance |
| VI | How strong the evidence is | 20 Six grades of evidence · 21 True for many inputs · 22 Three ways to order a list · 23 True for every input inside a limit · 24 Proved by a checker · 25 Would the tests find a mistake? |
| VII | What a person must check | 26 A person's verdict, recorded · 27 Four mistakes found by listening |
| VIII | When an AI agent changes the code | 28 Stronger evidence for an agent's change · 29 An agent's change, accepted if its tours pass · 30 A claim that an agent removed or rewrote · 31 Proposals that wait for a person |
| IX | Starting to use Testoor | 32 Testoor in your team · 33 Testoor beside other testing tools · 34 A report for those who decide |
| X | How Testoor itself is tested | 35 How Testoor's verdicts are checked · 36 This book, run by Testoor |
| | Conclusion: An agent writes, a tour tests, a person reads and decides | the three roles the book has followed |

Appendices: A, the ways of writing a test that Testoor reads; B, the commands; C, the records that Testoor writes; D, the
glossary.

**A test and a tour.** A test is what a programmer or an agent writes; a tour is that test as Testoor reads it and
runs it, a list of steps with a claim at each step. So a person *writes a test*, and Testoor *runs a tour*: the two
verbs keep the two words apart, after two readers found them mixed in five places.

**Which parts need Haro.** Part II's sentence and chapter 9 say it where the graph is first drawn: Testoor runs the
tours of any program and judges their claims (the `testoor run` command takes a list of tests, each with the command
that starts it); it draws the graph itself for a program written in Haro, and takes it from another tool, as a list of
functions and calls, for a program in another language (`testoor graph --lines`). Giving a program its clock and
putting mistakes into it on purpose are done today for code written in Haro.

**The agent in every part.** A reader of the contents found that the announced subject, agentic software, waited for
Part VIII. Each part's sentence now says where an AI agent stands in it: who writes a test, who changes a function, who
reads the record, who needs a run to repeat. Part VIII answers the three questions that the last reader asked of a
framework for agentic software: how strong the evidence must be for an agent's change, whether its tours still pass,
and what stops an agent from changing a claim so that its tour passes.

**What the plan leaves to the site.** The Aicha book has a chapter "The research, dated". Two readers of this plan's
contents could not tell what such a chapter holds, so the dated research is a page of the site (section 5), where each
date links to the public code.

**Two words where the first draft had one.** The first draft said "fault" for three different things, and a reader
caught it; a later draft said defect, error, failure and mistake, and a newcomer could not tell whether they were one
thing. The book says an **interruption** for an event a test writes down in advance (a second program that stops, the
clock jumping forward) and a **mistake** for what is wrong in a program, whether a programmer or an agent left it there
or Testoor put it into a copy on purpose.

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
each block is read from the build's record, never typed (C1, C11). Chapter 36 prints that record. No other AYOUNI book can
do this with its own subject, and it answers, on the page, the question a reader of a book on testing asks first: were
these examples run?

### 4.4 What is owed before some chapters can be written

These stay in this document, not in the book (PRINCIPAL-AFFIRM-01, clause 4). Each was found by reading the contents'
sentences against Testoor's code and documents on 2026-12-01 (stzlib `a9b579322`):

- **Chapter 19** first said "a slow reply or a lost connection". Testoor's interruptions today are two: a second
  program stopped at a chosen moment, and the clock jumping forward (`testoor_clock.zig`, `Kind = { child_killed, skew
  }`). The contents now say those two.
- **Chapter 31** first said that an AI agent explains a failure and drafts new tours. In Testoor those are its own
  commands, and none uses an AI model: `explain` names the functions to suspect, `draft` writes six lines that hold no
  claim until a person writes one, `bind --confirm` records a person's name (`TESTOOR_PROTOCOL_3.md` 6.16: "Every
  command here proposes, and none changes a verdict without a run"). The contents now say that.
- **Chapter 28** says that a team can ask for a higher grade for a change that it declares as made by an AI agent. The
  record's floor asks for a grade over the functions a change concerns (`TESTOOR_PROTOCOL_3.md` 5.2, golden
  `L13_floor_grade_refused`, an `:llm` floor of `exhausted`); the chapter's first run shows two floors, a person's and
  an agent's, on one change.
- **Chapter 30** says that Testoor compares the record after a change with the record before it and names each claim
  that is no longer there. The comparison of two records is the `testoor inherited` command (6.14, the kind
  `missing`); it has been run on a library and an older version of it, never yet on an agent's change. That run is made
  before the chapter is drafted.
- **Chapter 35** says that Testoor's verdicts are checked against stored verdicts on cases a person decided: that holds
  today (the `golden/` folder, and 174 tests of the core). A run that puts mistakes on purpose into Testoor's own core,
  as chapter 25 does for a library, has not been made; it is made before chapter 35 is drafted, and the chapter then
  says both.
- **Chapter 24** says that grade five is the name Testoor's record gives to a checker's proof. The Haro checker proves
  that a function always ends; Testoor reading those facts for each function waits on the Haro desk
  (HARO-FACTS-CALLS-01). The chapter tells it by its stage.
- **Chapter 23** says fifteen lists, and every pair of steps at which two interruptions can happen. The second is the
  `testoor exhaust` command (at most six steps and 4,096 combinations); the first is a claim over a domain small enough
  to be tried whole. The chapter's runs give both, with their bounds.
- **Chapter 13** says three ways of writing a test. Testoor's reader knew six forms in the library of the retired
  language; the chapter names the ones that its runs show, counted on the library at the pinned commit.
- **Chapter 15** says "thousands of test files". The count is read at build from the library at the pinned commit, never
  from this document (the 5,267 of 2026-10-05 was counted on the files of the retired language).
- **Chapter 27** tells four mistakes found by the author's ear; how they are told is his to confirm.
- **Chapter 32** says that a team makes Testoor run at each change to the program. Testoor gives, when it finishes, a
  number that other tools read (0, 1 or 2); a worked example with one such tool is written and run before the chapter is
  drafted.
- **Chapter 9** says that Testoor runs the tours of any program, and takes the graph of a program in another language
  from a tool of that language. Both are shown by a run on a program that is not written in Haro, or the sentences are
  narrowed to what was run.
- **Chapter 33** names JUnit and pytest and says that it shows Testoor working beside a tool that a team keeps. One such
  run, with one of the two, is made before the chapter is drafted; naming another project's tool is the author's call.
- **Chapter 2** says that a reader copies the Testoor program to a computer. A download of the program, with its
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
| **Why** | What a test can tell you · Part by part · The research | what a passing test shows; each part of a usual testing tool, explained, beside what Testoor does in its place; each idea of Testoor with the date of its first public code |
| **How** | How it works · Six grades · Runs that repeat | read, run, judge, record; the grades with one example each; the clock, the interruptions written in advance, every order of two events |
| **Use** | In your team · With AI agents · For platforms | the first day with Testoor; an agent proposes and Testoor checks; a platform's tests run on what is built on it |
| **Adoption** | Softanza's library · Checked by a person | thousands of tests read as they were written; the four defects found by listening; any other project only by the Principal's release |
| **Start** | Download · The book | the program and a folder of two tests, with its SHA-256; the book's contents and a link to the press |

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
      TESTOOR-BOOK-01 (b), the subtitle: DECIDED -- "(c)" (2026-12-01, TESTOOR-D05)

    waiting:
      - TESTOOR-BOOK-01: the book and the site, (a) to (h) -> the Principal
                 [routed: asked in this desk's chat on 2026-12-01]
                 class: naming
        (a) the positioning sentence of section 2: its three parts are ruled (TESTOOR-D04); its wording is his to read
        (b) the tagline, the series line and the back cover's lines; the subtitle is ruled
        (c) the words: "tour" stays, by his own sentence; for the other travel words, plain words in titles and
            sentences, one word for one thing, the program's names given once (section 3)
        (d) the name's story: may the introduction open on the clock of Testour?
        (e) where they live: a repository testoor-book on the press (it exists on this machine, with no remote), a
            site testoor-site on GitHub Pages; and until then, whether this plan may be pushed with stzlib, which is
            public
        (f) the go: write the introduction and Part I in the loop of section 6
        (g) agentic software: software that AI agents write and change, as the contents say, or also software in
            which an agent acts while it runs? The second needs a part that Testoor does not have yet
        (h) the contents' titles, each his call: the plan of section 4.1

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

**Version 7 has not been read by a fresh reader.** It applies round 5. The next reading is run when the Principal has
read the titles, since a title is his call and a reading of titles that will change measures little.

**What the readers asked for and this plan leaves to the author:**

- **The name.** Every contents reader said that "Testoor" is never explained. The introduction is where it is said, if
  the author opens on the clock of Testour (row (d) of section 7).
- **What "agentic software" means.** The last contents reader wrote that software in which AI agents act is "the common
  meaning" of the words, and the contents test only software that agents write and change (row (g) of section 7).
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
