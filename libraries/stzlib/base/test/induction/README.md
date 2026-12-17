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
person would write" of the design note. The tasks' English descriptions are not copied here: the learner never reads
them.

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

