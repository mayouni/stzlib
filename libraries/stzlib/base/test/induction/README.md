# Rung S4a: a pattern learned from examples

The Softanzuter's rung S4 (`base/doc/design/SOFTANZA_SOFTANZUTER.md`, sections 3, 12 and 13) learns by
*propose and verify*: proposers offer patterns, and one verifier keeps those that accept every string a person marked
yes and refuse every string marked no, simplest first. S4a is the first proposer: the one that generalises the
examples themselves, with no model. A model as a proposer, and a model's decision turned into a rule
(RADAR-DECIDEDREUSE-01), are later parts of S4, each with its own rule written before its run.

This file was written, and pushed, before the learner existed (2026-12-17 19:12).

## The tasks

The StackOverflow tasks of the Regel project: `utopia-group/regel`, commit `d66797ebd212997e005c47a2c54d4d92a49852bd`,
folder `exp/so/benchmark`, MIT licence (`LICENSE-regel.md`). Fetched as the repository's tarball, 13,901,894 bytes,
SHA-256 `d72ae4157b6605f9717c30f357a5a5c9eea949a7fde4b28ba2ee1bdecc557c35`. Each task is a few strings marked `+` or
`-` and the pattern the Regel authors wrote for it, in Regel's own pattern language. That pattern is the "pattern a
person would write" of the design note. The tasks' English sentences are in `induction_so_text.tsv`, for S4b's
model: the learner never reads them.

- `_rig/regel_oracle.py` reads Regel's pattern language and decides exactly whether a string belongs to a pattern.
- **16 of the 122 tasks are set aside** because the authors' pattern disagrees with the task's own examples under the
  language's meaning (`induction_so_excluded.txt`, each with the strings it disagrees on). Task 13, for one, marks
  `12345` yes while its pattern allows at most four digits.
- **106 tasks are kept** (`induction_so.tsv`): 54 to build on, the odd numbers and the four tasks this desk read
  before the split (1, 2, 3, 10), and **52 to judge on**, the even numbers. Of the 52, 38 are *shape* tasks, whose
  pattern uses no `not`, `and`, `contain` or `notcc`, and 14 are *logic* tasks, which use them.
- **The judging strings** (`induction_so_judging.tsv`) are made from each task's examples by fixed, seeded
  changes: a character replaced by one of its kind or of another kind, removed, doubled or inserted; the case swapped;
  a character added at either end; two yes-strings joined. A string equal to one of the task's examples is dropped,
  and each task keeps up to 60. **Each is labelled by the authors' pattern, never by this desk.** On the 52 judged
  tasks there are 2,501 judging strings: 798 yes and 1,703 no. Two judged tasks (70, 96) have no yes-string among
  them.

## What the learner gets, and what is counted

The learner gets a task's yes-strings and no-strings, and returns its patterns, best first. It never sees the
authors' pattern or the judging strings. Its patterns run on the engine's regular expressions (PCRE2), each
anchored at both ends.

On the judged tasks, over the judging strings only:

- a **wrong accept** is a string the first pattern accepts and the authors' pattern refuses: a wrong fact;
- a **wrong refusal** is a string the first pattern refuses and the authors' pattern accepts: an "I do not know";
- the **cost** is 3 x wrong accepts + wrong refusals, the weight of AICHA-WRONGFACTCOST-01 (three "I do not know"
  answers are worth one wrong fact);
- a task is **exact** when the first pattern agrees with the authors' on every judging string, and **exact within
  three** when one of the first three patterns does.

**The floor** is the pattern made of the yes-strings themselves, written literally and joined by `|`. It accepts no
new string, so it makes no wrong accept, and its cost is the 798 yes judging strings.

## The rule, stated before the learner was built

1. **The verifier.** No pattern the learner returns may refuse one of its task's yes-strings or accept one of its
   no-strings, on any of the 106 tasks. One such pattern is a defect, and nothing else is judged until it is fixed.
2. **The learner is kept as a proposer shown to a person** if, on the 52 judged tasks, the summed cost of its first
   patterns is **lower than the floor's 798**. Otherwise it is not used, and S4 goes on with the model as proposer.
3. **A learned pattern runs alone**, with no person reading it first, **only if its first patterns make no wrong
   accept on any judged task**. Otherwise every learned pattern is shown to a person, with the strings it would
   accept that no example covered, before it runs alone.
4. **Reported, and not judged:** exact and exact within three, for shape and logic tasks apart; wrong accepts and
   wrong refusals apart; the number of tasks where the learner returned no pattern (counted at the floor's cost for
   that task); the time a task takes on haro.exe.

The learner is built looking at the 54 build tasks only. The 52 judged tasks are run once, by the program as
committed, and the commit that ran them is named with the result. A learner changed after that run is a new learner,
and it is judged on a fresh set.

## The result (run once, 2026-12-17 20:22, stzlib `8a8dbf0b4`, haro.exe v0.85)

The learner is `base/regex/stzPatternLearner.haro` as committed in `8a8dbf0b4`; the program that ran the 52 judged
tasks is `_run_s4a.haro` at the same commit, and its whole output is `results/s4a_judge.txt`.

| | the learner's first patterns | the floor |
|---|---|---|
| cost, 3 x wrong accepts + wrong refusals | **526** | 798 |
| wrong accepts | 54, on 9 tasks | 0 |
| wrong refusals | 364 | 798 |
| shape tasks (38): cost | 381 | 492 |
| logic tasks (14): cost | 145 | 306 |
| the 37 tasks where it answered a pattern: cost | 327 | 599 |

- **Rule 1 holds**: no pattern it returned refuses a yes-string or accepts a no-string of its task.
- **Rule 2 holds: the learner is kept as a proposer shown to a person.** Its first patterns cost 526, a third less
  than the floor's 798.
- **Rule 3 does not hold: a learned pattern never runs alone.** Its first patterns accept strings the authors'
  pattern refuses on 9 of the 52 tasks (12, 40, 76, 88, 96, 108, 110, 114, 122): 54 wrong facts. Every learned
  pattern is shown to a person, with the strings it would accept that no example covered, before it runs alone.
- **Reported:** the first pattern is exact on 6 of the 38 shape tasks and on none of the 14 logic tasks; one of the
  first three is exact on 12 shape tasks and no logic task. It answered no pattern on 15 tasks, counted at the
  floor's cost. Learning took 305 ms for the 52 tasks, 6 ms a task, on haro.exe.

On the 54 build tasks, for comparison, the same learner's first patterns cost 570 against the floor's 950; those
tasks shaped it and are not evidence.

**After the judged run.** Rule 3 asked that a learned pattern be shown with the strings it would accept that no example
covered: that is `stzPatternLearner.AcceptedBeyond(pattern)`, added after the run and outside the learning (it changes
no pattern the learner returns). The learner is now loaded by `stzBase.ring`, so `_run_s4a.haro` no longer loads it
itself; its 54 build-task rows are unchanged by both.


# Rung S4b: a small model as a second proposer

S4a's learner reads a task's examples only. S4b adds a second proposer: a small model that reads the task's sentence,
as its author wrote it, and its examples, and answers patterns. Each answer goes through the same verifier as the
learner's patterns: it is kept only when it compiles and passes every example of its task. S4b asks whether the
model's patterns, put before the learner's, cost less than the learner's alone, and above all on the logic tasks,
where the learner found no exact pattern.

This section was written, and pushed, before the 52 judged tasks were run with a model (2026-12-18 00:05).

## What the model gets

- **The task's sentence** (`induction_so_text.tsv`: the "natural language" part of each Regel task, written by
  `_rig/regel_oracle.py` beside the other files, which it leaves byte for byte as they were) and its yes-strings and
  no-strings. Never the authors' pattern, never the judging strings.
- **Three finished examples first**, from build tasks 1, 2 and 3, each answered with a pattern this desk wrote:
  `[A-Za-z]+`, `(?!.*  ).+` and `[0-9&|.() ]+`. A small model needs to see a finished answer before it writes one
  (PRINCIPAL-GRAMMARSHAPE-01, second half).
- **Five answers a task**: the first greedy, the four others sampled at temperature 0.7 with seeds 1 to 4, so the run
  gives the same answers every time.
- An answer's pattern is its first line that is not blank and not a code fence, without surrounding backticks, quotes
  or slashes. Nothing else is repaired.

**The model** is Qwen2.5-Coder-1.5B-Instruct, the file `qwen2.5-coder-1.5b-instruct-q8_0.gguf` (1,894,532,160 bytes,
SHA-256 `507de59046601282ba768a9789900e6ccf60ed93ddf346730b7c68eb0715bc47`; Qwen's own GGUF release, Apache 2.0), on
the engine's own decoder.

Every answer is kept in a journal of model calls (`base/neural/stzModelJournal.haro`), committed beside the result, so
the run replays with no model and S4c can count which decisions came back.

## Chosen on the 54 build tasks

The cost of the first patterns when the model's fitting answers come first and the learner's after (the learner alone:
570; the floor: 950):

| model, answers a task | cost | logic tasks | model time |
|---|---|---|---|
| Qwen2.5-Coder 0.5B, 1 | 537 | 258 | 69 s |
| Qwen2.5-Coder 1.5B, 1 | 464 | 196 | |
| **Qwen2.5-Coder 1.5B, 5** | **409** | **179** | 374 s |
| Qwen2.5-Coder 1.5B, 10 | 410 | 179 | |
| Qwen2.5-Coder 1.5B, 5, then told what its answer got wrong, twice | 409 | 179 | |
| Granite 4.2 3B, 5 | 402 | 215 | 1,084 s |

Ten answers add nothing over five. Told which example its pattern got wrong, the 1.5B model answers the same pattern
again on every one of the 28 tasks where none of its five answers fit, so the program's repair rounds (`S4B_FIX`) stay
off. Granite 4.2 3B costs about the same, less on shape tasks and more on logic tasks, and takes three times as long.
Among six orders of the same patterns, the model first and the learner after costs least; putting the model's most
often given answer first changes no first pattern.

## The rule

1. **The verifier.** No pattern in any order may refuse a yes-string or accept a no-string of its task, on any of the
   106 tasks. One such pattern is a defect, and nothing else is judged until it is fixed.
2. **The learner alone must read 526** on the 52 judged tasks in this run, as in S4a. Another figure means this run
   differs from S4a's, and nothing else is judged until the difference is found.
3. **The model is kept as a second proposer** if, on the 52 judged tasks, the first patterns of *the model then the
   learner* cost **less than the learner alone's 526**. Otherwise the model is not used as a proposer, and S4 goes on
   without it.
4. **The model helps where the learner is weakest** if, on the 14 judged logic tasks, the first patterns of the model
   then the learner cost **less than the learner's 145**. This is judged apart from rule 3: either can hold without
   the other.
5. **A pattern runs alone**, with no person reading it first, **only if the first patterns of the model then the
   learner make no wrong accept on any judged task**. Otherwise every pattern is shown to a person first, with the
   strings it would accept that no example covered (`stzPatternLearner.AcceptedBeyond`).
6. **Reported, and not judged:** for each of the six orders, exact and exact within three for shape and logic tasks
   apart, wrong accepts and wrong refusals apart, and the tasks with no pattern; the answers that fit their examples;
   the model's time.

**A limit of the evidence, written before the run.** The Regel tasks are StackOverflow questions, public since before
2019, and so are their answers. A model trained on the web may have read them. A model's pattern that matches the
authors' may be one it remembers, so the model's figures here are an upper bound on what it does on a person's own new
task. The learner, which has read nothing, has no such bound.

The 52 judged tasks are run once, by the program as committed (`_run_s4b.haro` with `S4B_SPLIT=judge`, `S4B_K=5`,
`S4B_TEMP=70`, the model above and a new journal), and the commit that ran them is named with the result. A model,
prompt or order changed after that run is a new proposer, and it is judged on a fresh set.

## The result (run once, 2026-12-18 00:06, stzlib `6733a8ac9`, haro.exe v0.85)

The program that ran the 52 judged tasks is `_run_s4b.haro` at `6733a8ac9`, with the settings the rule names. Its
whole output is `results/s4b_judge.txt`, and every answer the model gave is in `results/s4b_judge_journal.txt`
(261 lines: 260 calls and the journal's header), so the run replays with no model.

| | the model, then the learner | the learner alone | the floor |
|---|---|---|---|
| cost, 3 x wrong accepts + wrong refusals | **327** | 526 | 798 |
| wrong accepts | 24, on 5 tasks | 54, on 9 tasks | 0 |
| wrong refusals | 255 | 364 | 798 |
| shape tasks (38): cost | 249 | 381 | 492 |
| logic tasks (14): cost | **78** | 145 | 306 |
| exact, first pattern: shape, logic | 16, **6** | 6, 0 | |
| exact within three: shape, logic | 21, 6 | 12, 0 | |
| tasks with no pattern | 9 | 15 | |

- **Rule 1 holds**: no pattern in any of the six orders refuses a yes-string or accepts a no-string of its task (and
  none did on the 54 build tasks, in every build run of this program).
- **Rule 2 holds**: the learner alone reads 526, as in S4a.
- **Rule 3 holds: the model is kept as a second proposer.** Its fitting answers, then the learner's patterns, cost 327:
  38 per cent less than the learner alone, 59 per cent less than the floor.
- **Rule 4 holds: the model helps where the learner is weakest.** On the 14 logic tasks the cost falls from 145 to 78,
  and the first pattern is exact on 6 of them (58, 74, 80, 108, 120, 124), where the learner was exact on none.
- **Rule 5 does not hold: a pattern never runs alone.** The first patterns accept strings the authors' pattern refuses
  on 5 of the 52 tasks: 3 where the model's pattern came first (32: 1, 40: 1, 62: 7) and 2 where the model gave no
  fitting answer and the learner's came first (76: 4, 96: 11). Task 40's pattern, `^\d{1,2}(.\d{1,2})?`, writes a dot
  that matches any character where a decimal point was meant. Every pattern is shown to a person first, with what it
  would accept beyond its examples.
- **Reported:** the model alone costs 492, with 9 wrong accepts, and answers no fitting pattern on 22 tasks; 87 of its
  260 answers fit their examples, on 30 of the 52 tasks. Putting its most often given answer first changes no first
  pattern; the learner first and the model after costs 461. The model took 340 s for the 260 answers, 6.5 s a task, on
  the engine's CPU decoder, while another desk's 1.3 GB haro.exe process ran beside it.

**The limit written before the run, seen in the result.** Task 120 is, word for word, one of StackOverflow's
best-known questions (lines that do not contain the word `hede`), and the model's answer, `^((?!.*hede).)*$`, has the
shape of its accepted answer; task 124's password rule is another often-copied form. The model's exact logic
patterns are where memory and skill cannot be told apart; the learner's figures carry no such doubt.

# Rung S4c: rules learned from decisions

S4a and S4b propose a pattern from examples a person gives. S4c asks the same of the decisions a model makes. When a
model has chosen what a line means and a person has accepted it, the line's words can decide the next line that
holds them, with no model call (RADAR-DECIDEDREUSE-01, as adapted 2026-12-15). S4c measures how many model calls
such rules save on a stream of lines, and whether any line they settle is wrong.

This section was written, and pushed, before the two judged streams were run (2026-12-19 23:38).

## The rules

`base/regex/stzDecisionRules.haro`. A rule is one word and one decision:

- a word is a run of letters and digits of any script, lowercased, holding a letter, of three characters or more;
- a word's rule holds while every learnt line that has the word was given the same decision, and it runs once two
  learnt lines have it;
- a line is settled only when the rules its words wake agree on one decision, and that decision is one of the line's
  options; a word that two of the options hold decides nothing, since it names what they share;
- a line the rules settle is not learnt: only an asked line, with the decision a person accepted, teaches.

## The streams

The name-the-line sets of `base/test/clusterbench`: each row is a person's line, the options the program offers for
it, and the right option. Each set is read in its file's order, as one caller would meet it:

- **clinic** (`name_the_line.tsv`, 30 lines, the same 9 options on every line): **the build stream**;
- **market** (`name_the_line_fresh.tsv`, 30 lines, 5 options) and **depot** (`name_the_line_third.tsv`, 29 lines,
  each line with its own options): **the judged streams**.

The decision an asked line teaches is its right option. It stands for the model's answer once a person has accepted
or corrected it, so no model runs in this measure: a model call is counted, not made.

## What is counted

- **settled**: a line the rules decide, with no model call;
- **settled wrong as a fact**: a settled line given a meaning other than its right option (costs 3, a wrong fact);
- **settled wrong as none**: a settled line given "none of these" when it had a meaning (costs 1, an "I do not
  know");
- **decided again**: the lines whose right option came earlier in the same stream. It is the most any reuse could
  save, and the figure the journal of model calls gives for one caller (`:decided_again`).

## Chosen on the build stream

Clinic, 30 lines, decided again 10:

| words of | lines per rule | a rule may decide "none of these" | a word two options share | settled | settled wrong |
|---|---|---|---|---|---|
| 3 or more | 1 | yes | still decides | 22 | 20 |
| 3 or more | 1 | yes | decides nothing | 6 | 4 |
| 3 or more | 1 | no | decides nothing | 5 | 5 |
| **3 or more** | **2** | **yes** | **decides nothing** | **2** | **0** |
| 3 or more | 2 | no | decides nothing | 0 | 0 |
| 4 or more | 2 | yes | decides nothing | 0 | 0 |
| 3 or more | 3 | yes | decides nothing | 1 | 0 |

A rule read from one line settles lines wrongly, on the place's name before the shared-word rule, and on common words
("can", "have", "for", "quelle") after it. Two lines per rule settle no line wrongly on this stream. Chosen: two lines
per rule, words of three characters or more, a rule may decide "none of these", and a word two options share decides
nothing.

## The rule

1. **The verifier.** A rule runs only while every learnt line that has its word was given its decision, and at least
   two lines have it. The guard `base/test/regex/decision_rules_narrated.haro` checks it, after a stream as well.
2. **Settled alone.** Rules learned from decisions settle a line with no person reading the rule first **only if, on
   the two judged streams, no settled line is wrong**. Otherwise each rule is shown to a person (its word, its
   decision and the lines that taught it) before it runs.
3. **Wired into the decision call.** The library's decision call (`StzOptionProbabilities`) asks a caller's learnt
   rules before the model **only if rule 2 holds and the rules settle at least a quarter of the judged streams'
   decided-again bound** (the bound is 29, so at least 8 lines). Otherwise `stzDecisionRules` stays a class a program
   calls itself.
4. **Reported, and not judged:** for each stream, the lines settled and asked, the settled lines by kind (a meaning or
   "none of these"), the wrong ones, the bound, and the rules running at the end.

**A limit of the evidence, written before the run.** These streams were written to vary: a person's question is
phrased many ways and the three places differ. Of the 39 decisions repeated across the three streams, 32 are "none
of these", so few meanings come back. A person who uses one program for weeks repeats far more; this measure says
what such rules save and cost on short, varied streams, and the figure over time is followed where the program runs.

The judged streams are run once, by `_run_s4c.haro` as committed (`S4C_SETS=market,depot`, the settings above), and
the commit that ran them is named with the result.

## The result (run once, 2026-12-19 23:41, stzlib `eecc0c24e`, haro.exe v0.85)

The program that ran the two judged streams is `_run_s4c.haro` at `eecc0c24e`, with the settings the rule names. Its
whole output is `results/s4c_judge.txt`.

| | market | depot | both |
|---|---|---|---|
| lines | 30 | 29 | 59 |
| settled, no model call | 1 | 7 | **8** |
| settled wrong as a fact | 0 | 0 | **0** |
| settled wrong as none | 0 | 1 | **1** |
| decided again, the bound | 10 | 19 | 29 |
| rules running at the end | 1 | 4 | |

- **Rule 1 holds**: the guard checks every rule against the lines that taught it, after a stream as well (38 of 38).
- **Rule 2 does not hold: a rule learned from decisions is shown to a person before it runs.** One settled line is
  wrong: depot's d26, "and on Sunday", was settled "none of these" by the word `and`, which two earlier lines decided
  that way, while it asks when the depot closes. No settled line was given a wrong meaning; the wrong one is an "I
  do not know" where a fact existed.
- **Rule 3 does not hold: the decision call does not consult these rules.** They settled 8 lines, a quarter of the
  bound exactly, but rule 2 failed. `stzDecisionRules` stays a class a program calls itself.
- **Reported:** every one of the 8 settled lines was decided "none of these", by the words `how` (market) and `you`
  and `and` (depot): questions about the agent itself ("are you a real person", "who made you") and short follow-ups.
  No meaning came back often enough, in words two lines shared, to be settled; the 29 repeats of the bound are 25
  "none of these" and 4 meanings.

**What the result says.** On short, varied streams, what a model decides again is mostly "none of these", and the
words that carry it are words about the agent and words that join a line to the one before it. The wrong line was a
follow-up whose meaning stood in the line before it, which a rule over one line's words cannot read. A rule learned
from decisions is a proposal, as a learned pattern is (S4a, S4b): it is shown with its word, its decision and the
lines that taught it, and a person lets it run.
