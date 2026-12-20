# Rung S4d: a small model ranks the readings of a word

The Softanzuter's rung S4 (`base/doc/design/SOFTANZA_SOFTANZUTER.md`, sections 12, 13 and 20) has four parts. S4d is
the model's place *around* the machine: a faculty supposes several readings of a word (rung S2d, section 16), and a
small model *ranks* them, which is a choice among readings the faculty wrote, never free writing. The question is
whether the model's order is worth more than the faculty's own rank, and whether the machine should answer the first
reading at all or ask.

## The set

GAP, the gendered ambiguous pronoun set of Google Research (`google-research-datasets/gap-coreference`, commit
`83135f26025cdd705c04f77e940d0c9201116b80`, Apache 2.0, `GAP-LICENSE.txt`), its two files copied byte for byte:

| file | rows | A | B | neither | bytes | SHA-256 |
|---|---|---|---|---|---|---|
| `gap-validation.tsv` | 454 | 187 | 205 | 62 | 245,089 | `2d784f66b390404f554704b9aef6dcde8845e79dda9886b8391cf7e9a24fdb98` |
| `gap-test.tsv` | 2,000 | 918 | 855 | 227 | 1,075,889 | `1c35e36d5b14f6313ec3f6cd67b275de282595dd59e59390e00cfff9897a6819` |

Each row is a passage of Wikipedia (430 characters on average), a pronoun in it (he, she, her, his, him, hers), and
two names of the same gender, A met before B, with whether the pronoun stands for A, for B, or for neither. GAP was
gathered to be ambiguous: both names fit the pronoun's gender, so gender decides nothing. **Choices are made on
`gap-validation.tsv`, which GAP gives for tuning; `gap-test.tsv` is judged once.** The development file of GAP is not
used.

## How a row goes through the machine

`_run_s4d.haro` builds one Softanzuter for each row. A faculty supposes the two names as two readings of the pronoun
(`Suppose`), ranked by a rule over positions alone; after `Think`, the first world is in place, and its reading is
**the rules' own choice**. Then `stzReadingRanker` (`base/regex/stzReadingRanker.haro`) shows the loaded model the
passage with the pronoun marked, and the two readings and "none of these" as the lettered choices A, B and C, in the
faculty's order. The model's probability of each letter as its answer's first token is read in one pass
(`StzOptionProbabilities`), and a reading's share is its part of the three letters' probability.

Every way of answering is counted in the same run. A line is either answered (right, or wrong: a wrong fact) or
asked (the machine offers the readings and the person chooses):

| way | what the machine does |
|---|---|
| ask | always asks: the floor |
| rule | answers the faculty's first reading |
| model@N | answers the model's first reading when its share is at least N percent and it is not "none of these"; else asks |
| agree | answers the faculty's first reading when the model's first is the same; else asks |

**Cost = 3 x wrong + 1 x asked**, the weight of AICHA-WRONGFACTCOST-01 (three "I do not know" answers are worth one
wrong fact). Asking always costs one a line; a way that answers must be right on more than two lines of three it
answers to cost less than asking.

**The plain position rules, on the two files** (counted by this desk before any model ran):

| rule | validation right | test right |
|---|---|---|
| first: the name met first (the rank of Aicha's own faculty, "the first kept weighing most") | 187 of 454 | 918 of 2,000 |
| nearest: the nearest name before the pronoun | 211 | 843 |
| opens: the name that opens the pronoun's sentence, or the sentence before it; else the nearest before | 228 | 1,011 |

Each answers wrong on about half the lines, so answering by rule alone costs about 1.5 a line, more than asking.

## The rule, written before the judged run (2026-12-20)

**What the tuning rows chose.** Four local models ran over the 454 rows of `gap-validation.tsv`, one after another,
each with its own journal of model calls and the rule `opens`. Every way above is counted in the same run; the best
way of each model:

| model | file | best way | right | wrong | asked | cost | model seconds a row |
|---|---|---|---|---|---|---|---|
| Granite 4.0 1B | `granite-4.0-1b-Q8_0.gguf` | model@90 | 268 | 37 | 149 | **260** | 2.5 |
| Granite 4.2 3B | `granite-4.2-3b-Q4_K_M.gguf` | model@98 | 274 | 47 | 133 | 274 | 5.1 |
| Qwen3 0.6B | `Qwen3-0.6B-Q8_0.gguf` | model@90 | 153 | 27 | 274 | 355 | 1.0 |
| LFM3 1.7B | `LFM3-1.7B-Q8_0.gguf` | agree | 94 | 16 | 344 | 392 | 2.5 |

On the same rows, asking always costs 454 and the rule costs 678 (228 right, 226 wrong). The model's first letter is
the right one, "none of these" included, on 340 of 454 rows for Granite 4.0 1B, 343 for Granite 4.2 3B, 302 for Qwen3
0.6B and 257 for LFM3 1.7B. Granite 4.0 1B is chosen over Granite 4.2 3B for its lower cost at its own best level and
half the time a row. Each model's table and its journal are in `results/validation_<model>.txt` and
`results/validation_<model>.journal`; a run made again with the same journal replays the model's answers.

**The rule.** Granite 4.0 1B (`granite-4.0-1b-Q8_0.gguf`), level 90, rule `opens`, chosen on the tuning rows alone.
`gap-test.tsv` is judged once, all 2,000 rows, with `S4D_ATLEAST=90`, so that every row also goes through
`PutChoice` and the machine's reading in place is read back, and with the journal of model calls on. The table and
the journal are committed in `results/`.

1. **The machine holds what it chose.** On every row the model answers, the one reading in place after `PutChoice` is
   the model's choice; on every row it asks, `PutChoice` puts nothing. One row that differs makes the run no verdict:
   the class is mended and the run is made again.
2. **ADOPTED** if model@90 costs less than asking always (2,000) on the judged rows. The rule costs more than asking on
   these rows by its own count (1,011 right, 989 wrong: 2,967), so a way that beats asking beats it too. Adopted
   means: when a faculty supposes several readings of one word, the ranker at level 90 puts the model's first in
   place, and below the level the machine asks.
3. **EXCLUDED** if model@90 costs 2,000 or more. A word with several readings is then asked, and the faculty's rank
   only orders the readings the person is shown.

The other levels, the agree way and the other models are printed for reading; they decide nothing.

**What the verdict covers.** GAP is about people in English Wikipedia text, read through he and she; Aicha reads "it"
over the things kept from the turn before. A verdict here measures a small model ranking the readings of a pronoun in
written prose; Aicha's own lines are their own measurement. GAP has been public since 2018, and a model trained on web
text may have read its passages. The position-rule counts on `gap-test.tsv` were made before this rule (the table
above), so `opens` was chosen knowing it is the best of the three on both files; the model and its level were chosen
on the tuning rows alone, and no model has run on `gap-test.tsv`.

## The judged run (2026-12-20)

`gap-test.tsv`, all 2,000 rows, judged once with the rule above on stzlib `941482663` (the rule's own commit), on
haro v0.85 with the GPU: `results/s4d_test.txt`, and `results/s4d_test.journal` with one line for each of the 2,000
model calls. Granite 4.0 1B, 95 minutes of model time.

| way | right | wrong | asked | cost |
|---|---|---|---|---|
| ask always | 0 | 0 | 2,000 | 2,000 |
| rule `opens` | 1,011 | 989 | 0 | 2,967 |
| model@90 | 1,209 | 181 | 610 | **1,153** |
| through the machine at 90% | 1,209 | 181 | 610 | 1,153 |

1. **The machine holds what it chose**: the reading in place after `PutChoice` differs from the model's choice 0 times
   in 2,000. The run is a verdict.
2. **ADOPTED**: model@90 costs 1,153, under the 2,000 of asking always.

Of the 181 wrong answers, 133 name the other person and 48 name a person where the pronoun stands for neither; of the
227 rows of that kind, 179 are asked. Level 90 is the cheapest level on these rows too (85: 1,176; 95: 1,174), and
its cost a row, 0.58, matches the tuning rows' 0.57. The model's first letter is the right one on 1,518 rows.
