# Testoor: the book and the site, a design

*Version 0.2, 2026-12-01, desk stzlib-testoor. For the Principal to read before a page is written. This document is
committed on this machine and not pushed: stzlib is a public repository, and where the plan of a book that has no
title yet should live is his to say (section 7, row (e)). Nothing is published until he says so, page by page, as for
the Aicha book.*

This document plans two things a person outside the project will read: a book on Testoor, and a site for it. It starts
from what the Aicha book taught, because that book was written, published and then rewritten end to end in three days
(2026-11-29 to 2026-12-01), and most of what it learned can be done here from the first page.

Beside this document: `TESTOOR_BOOK_CONTENTS.md`, the book's full contents with a sentence under every part and every
chapter, and `TESTOOR_BOOK_PLAN.html`, the same contents and the site's first screen drawn as a page.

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
| 3 | **The product and the platform are two things.** | AICHA-D25: "I still don't see a clear separation between what Aicha is and what Softanza is" | a new chapter 4 and a rewritten Part VII | chapter 8, "What Testoor does alone, and what Haro adds", says which parts of the book hold for any program and which need a program written in Haro |
| 4 | **The contents read as the book.** An introduction that sets the scene; a part's title names what it gives; one sentence under every part and chapter; never open on what is wrong. | AICHA-D27: "Reading the book table of content alone should give a first quick cohesive reading" | the whole plan redone; the framework's C13 written for every book | the contents were read three times by fresh readers before this document was shown (section 8) |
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
- **What Softanza adds** (chapter 8): the Haro language, whose programs Testoor reads whole and draws as a graph of
  calls; the Softanza library, the first and largest body of tests Testoor read; the AI agents that propose tests for
  Testoor to check.
- **For whom:** the programmer, the person who reviews code written by an AI agent, the manager who decides whether a
  new version goes to its users, the teacher of programming, and the AI agent that reads the book as data.

**Proposed title block** (each line the author's call, as for Aicha):

- Title: **Testoor**
- Subtitle, three candidates drawn on the cover for him to choose from (testoor-book
  `assets/cover/subtitle-candidates.png`):
  - (a) **A testing framework based on graphs and tours, for agentic software**: this desk's recommendation; one
    plain phrase that holds his three parts in his order
  - (b) **Graph-based and tour-based testing for agentic software**: the shape of the Aicha book's subtitle, the
    approach named and then whom it serves; it does not say "framework"
  - (c) **A testing framework for agentic software: every program a graph, every test a tour**: it says at once what
    the two words mean here
- Tagline, proposed with (a): **A program is a graph. A test is a tour. The record says what each tour showed.**
- Series line: the press's (the Softanza book is the first, the Zayn book the third, the Aicha book the fourth).
- The cover: the white front, on his word of 2026-12-01, "Cover white." (TESTOOR-D03; testoor-book
  `assets/cover/cover.png`).

The first subtitle, "Evidence that a program works, from the tests it already has", is withdrawn (TESTOOR-D04).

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
  written in advance, the record of a run, a person's verdict. The contents beside this document were written before
  TESTOOR-D04 and hold none of the ten names: they are revised for "tour" once the subtitle is chosen (section 7).
- **One word for one thing**, fixed for the whole book after the readers caught "answer" doing four jobs and "fault"
  doing three:

  | The thing | The book's word | Never |
  |---|---|---|
  | what a program gives back | a **result** | an answer |
  | what a test says the result must be | a **claim**, with its expected result | an assertion, a check |
  | what Testoor says of a claim | a **verdict**, one of five | an answer, a state |
  | the five verdicts | the claim was **true**; the result was **different**; the run **did not reach** it; it **could not be judged**; it **waits for a person** | held, kept, diverged |
  | an event a test writes down before its run | an **interruption** | a fault, weather |
  | a change Testoor makes to a copy of the program | an **error put in on purpose** | a fault, a mutant |
  | a real mistake in a program | a **defect** | a fault, a bug |

- **The record's own words** (`kept`, `diverged`, `unreached`, `unjudged`, `unperceived`) are given once, in chapter 10,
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

An introduction and ten parts, 34 chapters, four appendices. A part's title names what the part gives, and its first
chapter is that thing.

| Part | Title | Its chapters |
|---|---|---|
| | Introduction: What your tests can tell you | what a program and a test are, why a program is tested, what Testoor is, for whom the book is, the name, the map of the book |
| I | A test, step by step | 1 A test is steps and claims · 2 Your first test, from start to finish · 3 When a claim is false · 4 What a passing test tells you |
| II | The tests that Testoor reads | 5 One program for every way of writing tests · 6 Expected results written in the code · 7 Thousands of tests, read as they were written · 8 What Testoor does alone, and what Haro adds |
| III | The record of a run | 9 A record of every run · 10 Five verdicts on one claim · 11 What ran, and what did not |
| IV | The program drawn as functions and calls | 12 Functions as points, calls as lines · 13 The paths that the tests ran · 14 Checking the graph against a run · 15 The tests that one change concerns |
| V | Runs that repeat exactly | 16 A clock that the test sets · 17 A seed for every random choice · 18 Interruptions of a run, written in advance |
| VI | How strong the evidence is | 19 Six grades, from known to proved · 20 Grade three: true on many inputs · 21 Three forms of one operation · 22 Grade four: every possible order · 23 Grade five: proved by a checker · 24 Would the tests catch a mistake? |
| VII | What a person must check | 25 A person's verdict, recorded · 26 Four defects found by listening |
| VIII | Tests for platforms and for AI agents | 27 A platform's tests, run on what is built on it · 28 An agent's change, accepted on its tests · 29 An AI agent proposes, Testoor checks |
| IX | Adopting Testoor | 30 Testoor in your team · 31 Beside the tools a team keeps · 32 A report for those who decide |
| X | How Testoor itself is tested | 33 Testoor's own tests · 34 This book, run by Testoor |

**Which parts need Haro.** A reader of the contents asked which chapters hold for any program and which need Softanza.
Chapter 8 answers in the book: Parts I to III and Part VII hold for any program whose tests write their claims as lines
of ordinary text (the `testoor run` command takes a list of tests, each with the command that starts it; the registry of
a person's verdicts is a data file). Parts IV, V, VI and VIII need a program written in Haro today: the graph is read
from Haro code, the clock and the interruptions are given to a Haro program, and errors are put on purpose into Haro code.

Appendices: A, the ways of writing a test that Testoor reads; B, the commands; C, the records that Testoor writes; D, the
glossary.

**What the plan leaves to the site.** The Aicha book has a chapter "The research, dated". Two readers of this plan's
contents could not tell what such a chapter holds, so the dated research is a page of the site (section 5), where each
date links to the public code.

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

### 4.4 What is owed before some chapters can be written

These stay in this document, not in the book (PRINCIPAL-AFFIRM-01, clause 4). Each was found by reading the contents'
sentences against Testoor's code and documents on 2026-12-01 (stzlib `a9b579322`):

- **Chapter 18** first said "a slow reply or a lost connection". Testoor's interruptions today are two: a second
  program stopped at a chosen moment, and the clock jumping forward (`testoor_clock.zig`, `Kind = { child_killed, skew
  }`). The contents now say those two.
- **Chapter 33** says that Testoor's verdicts are checked against stored verdicts on cases decided by hand: that holds
  today (the `golden/` folder, and 174 tests of the core). A run that puts errors on purpose into Testoor's own core, as
  chapter 24 does for a library, has not been made; it is made before chapter 33 is drafted, and the chapter then says both.
- **Chapter 23** says that grade five is the place of a checker's proofs in Testoor's record. The Haro checker
  proves that a function always finishes; Testoor reading those facts per function waits on the Haro desk
  (HARO-FACTS-CALLS-01). The chapter tells it by its stage.
- **Chapter 7** says "thousands of test files". The count is read at build from the library at the pinned commit, never
  from this document (the 5,267 of 2026-10-05 was counted on the files of the retired language).
- **Chapter 26** tells four defects found by the author's ear; how they are told is his to confirm.
- **Chapter 30** says that a team makes Testoor run at each change to the program. Testoor gives, when it finishes, a
  number that other tools read (0, 1 or 2); a worked example with one such tool is written and run before the chapter is
  drafted.
- **Chapter 8** says that Testoor runs the tests of any program and writes its record. That is how the `testoor run`
  command works (a list of tests, each with the command that starts it); the chapter's first run shows it on a program
  that is not written in Haro, or the sentence is narrowed to what was run.
- **Chapter 31** says that it shows Testoor working beside a tool that a team keeps, and names JUnit and pytest. One
  such run, with one of the two, is made before the chapter is drafted; naming another project's tool in the contents is
  the author's call.
- **Chapter 22** says every possible combination of moments for two interruptions, up to a stated number of steps. That
  is the `testoor exhaust` command (at most six steps and 4,096 combinations); the chapter says those bounds.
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

The order of work: the subtitle is chosen; the contents are revised for the identity of TESTOOR-D04 (a tour named and
explained in chapter 1, the graph and agentic software named in the introduction, the part on AI agents moved up if
the contents readers ask for it) and read again by a contents reader and a newcomer; the back cover is composed on the
white ground; then the introduction and Part I; then the site's first screen and its Why part, written from Part I's
sentences; then one part at a time.

---

## 7. What waits on the Principal

    state:
      TESTOOR-COVER-01: DECIDED -- the white front, on the Principal's "Cover white." (2026-12-01, TESTOOR-D03)

    waiting:
      - TESTOOR-BOOK-01: the book and the site, (a) to (f) -> the Principal
                 [routed: asked in this desk's chat on 2026-12-01]
                 class: naming
        (a) the positioning sentence of section 2: its three parts are ruled (TESTOOR-D04); its wording is his to read
        (b) the title block: which of the three subtitles of section 2, and the tagline
        (c) the words: "tour" stays, by his own sentence; for the other travel words, plain words in titles and
            sentences, one word for one thing, the program's names given once (section 3)
        (d) the name's story: may the introduction open on the clock of Testour?
        (e) where they live: a repository testoor-book on the press, a site testoor-site on GitHub Pages;
            and until then, whether this plan may be pushed with stzlib, which is public
        (f) the go: write the introduction and Part I in the loop of section 6

---

## 8. The readings this plan has had

The contents were read by fresh readers before this document was shown: readers who were given the contents and the
framework's brief, and nothing else of the project. Each round was one contents reader (`contents-reader.md`, C13) and
one newcomer (`newcomer-reader.md`, C14), and the contents were rewritten after each.

| Round | What was read | The contents reader | The newcomer | What changed after it |
|---|---|---|---|---|
| 1 | version 1: ten parts, 31 chapters | no count asked. The part titles read alone said "Idea, Record, Paths, Person, Evidence": each named a kind of content, not what the part gives. "Fault" had three meanings. The introduction had no sentence. Twelve figures listed, "tour", "stop", "walks" and "the floor" among them | no count asked. First stop at the chapter on Softanza: four new things in one sentence. Seventeen words used and never explained. The one change asked for: say first why a program is tested and what Testoor is | every part retitled; a sentence under the introduction; three words for the three meanings of "fault"; a chapter that writes and runs a first test; the travel words removed from the contents |
| 2 | version 2: ten parts, 32 chapters | **2 serious**: the part on grades did not follow its own six grades; "answer" meant four things | **5 stops**: "platform" used in chapter 6 and explained in Part VII; "call", "input", "release" and "build" never explained | the grades each get a chapter, in order; result, claim and verdict fixed as three words; the comparison with other tools folded into the part on adoption; the dated research moved to the site |
| 3 | version 3: ten parts, 33 chapters | **2 serious**: the contents never said which parts work without Softanza; "from zero to five" beside "the sixth grade" | **3 stops**: "prints its claims" (claims had belonged to the test); "a second program that the first one started"; "two events can happen in either order" | version 4, beside this document: chapter 8 says which parts need Haro; the grade is in each title; the seed has its own chapter; each fact that a sentence needs is said in a clause before it |

**Version 4 has not been read by a fresh reader.** It applies round 3. The next contents reading is run when the
Principal has ruled the titles, since a title is his call and a reading of titles that will change measures little.

**What the readers asked for and this plan leaves to the author:**

- **The name.** Every contents reader said that "Testoor" is never explained. The introduction is where it is said, if
  the author opens on the clock of Testour (row (d) of section 7).
- **A closing chapter.** One reader expected one. The Aicha book has none: it ends on its evidence, as this plan does on
  "This book, run by Testoor".
- **Other tools by name.** The newcomer could identify no "usual testing tool" until one was named; chapter 31 now names
  JUnit and pytest. Whether the book names them is his.
- **How long a run takes.** One reader expected it. It belongs in chapter 30, with figures read from a run.

**What three rounds of contents readings cost and gave**, as a measure for the parts to come: six readings, between
93,000 and 106,000 tokens and between 70 and 175 seconds each. The newcomer's stops fell from 5 to 3 between rounds 2
and 3. The contents reader counted 2 serious points in round 2 and 2 in round 3, and they were not the same two: each
reader was new, and each found what the one before had not. One fault the readers found was of substance and not of
wording: the missing line between what Testoor does on any program and what it does on a program written in Haro. A
second fault of substance was found by this desk, reading the sentences against the code: the first contents named two
interruptions that Testoor does not have (section 4.4, chapter 18). A reader who knows nothing of the project cannot
find that kind of fault, which is why the loop of section 6 has a verifier before its first newcomer.
