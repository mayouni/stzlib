# The area-cluster benchmark

Softanza's intelligence is capable in each of its areas in two ways (`base/doc/design/SOFTANZA_INTELLIGENCE_NEEDS.md`,
directive 2): it writes the area's code -- the code benchmark in `../codebench` scores that, area by area -- and it
brings the area's own faculty. This benchmark scores the faculty: ten checkable tasks for each of the six clusters of
areas, and ten more for hearing in the local languages.

| cluster | areas | the faculty its ten tasks ask for |
|---|---|---|
| text | string, regex, nlp, i18n, documentation | a lemma, sentences counted, a language and a script named, a summary chosen, a pattern chosen, a word translated from Arabic and from Hausa, a Darija word read, code points counted |
| data | collections, numeric, tables, stats, binary | a table read, a statistic chosen, a sum, a conversion, a binary number read, a percentage, a sort, a chart chosen |
| agents | agents, neural, meta, governance, testing | a tool chosen, UNKNOWN answered where the text is silent, the evidence line cited, steps ordered, a rule applied, a claim checked against a log |
| seeing | graphics, diagramming, gui, geo | a colour, a count, a position, a shape, a written number and word, a trend, read from ten pictures stzCanvas draws |
| systems | system, concurrency, web, security, performance, files, extensibility, gpu | a failing component found in a log, a cause chosen for an error, a bounded fix chosen, a stack trace read |
| hearing | sound | eight sentences transcribed, five in French and three in English, with their key words (a time, a price, a city, a date, a library term); the language of two recordings named |
| hearing-local | sound | five recordings in Arabic and five in Hausa, read by native speakers: the language of six named, the key words of four heard |

The `hearing` recordings are spoken by the Windows voices (`_rig/speak.ps1`, 16 kHz mono), the French ones by the
French voice. The `hearing-local` recordings are the first five of the test split of FLEURS (Conneau et al., 2022,
Google, CC BY 4.0) for Arabic (`ar_eg`, Modern Standard Arabic read in Egypt) and for Hausa (`ha_ng`), with FLEURS' own
transcriptions as the question column; `python -I _rig/fleurs_fetch.py` fetches them into `recordings/fleurs/`, reading
a few MB of Google's archives as a stream. Their key words were fixed before any model heard them.

## Run it

From this folder, with `STZ_ENGINE_DIR` set as for any run of the library:

    HARO_NOCACHE=1 haro pictures.haro                         draws the ten pictures into pictures/
    HARO_NOCACHE=1 haro run.haro <label> <model file>         a text model answers the forty tasks without a picture
    HARO_NOCACHE=1 haro run.haro <label> smolvlm256           the house's vision model answers the ten with one
    HARO_NOCACHE=1 haro run.haro <label> <ggml-small.bin>     Whisper hears the ten recordings
    HARO_NOCACHE=1 haro run.haro <label> <ggml-small.bin> setting_words.txt
                                                              the same, Whisper first reading the setting's words
    HARO_NOCACHE=1 haro run.haro score <answers file> <label> scores replies written by any other means
    HARO_NOCACHE=1 haro measure.haro                          measures the two hearing faculties (STZ_MODELS_DIR set)

A reply is read by its task's kind: `choice`, the first capital A to D standing alone; `number`, the first number;
`word`, an accepted word among the first eight words, where a reply that offers a choice ("yes or no: no") before
it fails; `heard`, every group of expected words inside the transcript; `language`, the code of the language Whisper
hears, told nothing. `results/<label>.txt` holds each verdict and the score by cluster; `answers/<label>.tsv` holds the replies.

## Results

Run on 2026-11-16, each model once, greedy, on the engine's decoder (CPU). Claude answered as a separate agent, from
the questions alone, opening the pictures itself.

| model | text | data | agents | systems | the forty | seeing | hearing | hearing-local | seconds for the run |
|---|---|---|---|---|---|---|---|---|---|
| Nemotron 3.5 Bolt E4B, Q4_K_M | 9 | 10 | 10 | 10 | **39** | -- | -- | -- | 133 * |
| Granite 4.2 3B, Q4_K_M | 7 | 9 | 8 | 9 | **33** | -- | -- | -- | 80 |
| Qwen3 0.6B, Q8 | 3 | 6 | 5 | 8 | 22 | -- | -- | -- | 21 |
| LFM3 1.7B, Q8 | 4 | 6 | 5 | 6 | 21 | -- | -- | -- | 52 |
| SmolVLM 256M | -- | -- | -- | -- | -- | 7 | -- | -- | 10 |
| SmolVLM 500M | -- | -- | -- | -- | -- | 7 | -- | -- | 14 |
| Whisper small, f16, on `engine/src/whisper.zig` | -- | -- | -- | -- | -- | -- | **7** | **5** | 49 for hearing; 263 for both clusters |
| the same, reading `setting_words.txt` first | -- | -- | -- | -- | -- | -- | **9** | -- | 58, the library's compile included |
| *Claude Opus 5.5, for scale* | *10* | *10* | *10* | *10* | *40* | *10* | -- | -- | |

\* taken while another desk built its runtime on this machine; the scores do not depend on the clock.

- **Bolt E4B brings four clusters on the machine itself**: 39 of 40, about 3 seconds a task. Its one miss is the
  Tunisian greeting `3aslema`, written in Latin letters -- the language matrix's weakest cell again.
- **Granite 4.2 3B is the small model that serves**: 33 of 40 at a third of Bolt's size. It needs its own chat form
  (ChatML with an empty thinking block); with Granite 4.0's role markers it echoed the question and scored 20.
- **The cells to train, read across the models**: four tasks are missed by all three smaller models -- Hausa named as
  a language (Swahili, Japanese, `kina`), a claim checked against the time in a log line, the verb-first method name
  (Softanza's own convention), and the command line that names its secret rather than typing it. The last two are
  Softanza's house rules: the training material of the code benchmark carries them.
- **Seeing is 7 of 10 at both sizes of SmolVLM**: colour, shape, a written number and a written word, a count of
  three, read right; which bar is tallest and which way a line goes are the misses of both, so a chart is read by
  the library's own data before a model looks at its picture.
- **Hearing is 7 of 10 with Whisper small, run by the engine itself**: both languages named, every number, date and
  ordinary word heard. The three misses are the words of Softanza's own contexts: `semoule` heard as "ce moule", `Sfax`
  as "SFACS", `Softanza` as "soft-onsa".
- **With the setting's words read first, hearing is 9 of 10.** `setting_words.txt` is one glossary for every recording
  -- the library's names, Tunisian cities, the market's goods and its currency, as a deployment carries its own
  vocabulary -- read by the decoder behind `<|startofprev|>` (`StzEngineNeuralWhisperTranscribePrompted`). `semoule`
  and `Sfax` are now spelled right; `Softanza` comes out "Softansa", one letter off, as the English voice says it. The
  seven recordings that passed still pass and both languages are still named: the language is heard before the
  prompt is read, so a glossary never changes it. The numpy reference, given the same words (`--prompt`), spells fr03
  as the engine does.
- **Arabic is heard: 5 of 5.** Whisper small names the language of the three Arabic recordings and hears the key
  words of the other two (`عاصفة` and `الأطلسي`, a storm over the Atlantic; `النباتات`, plants), told nothing of the
  language, on recordings of 8 to 16 seconds read by Egyptian speakers. The engine reads FLEURS' 32-bit float WAV as it
  is.
- **Hausa is the hearing cell to train: 0 of 5.** Told nothing, Whisper small names the Hausa recordings Swahili,
  Amharic and Yoruba, and writes what it hears as sound-alike syllables. Told the language (`ha`), it writes
  recognisable Hausa -- "kasa, ruwa, iska" for FLEURS' "ƙasa ruwa iska" (earth, water, air) -- with most other words
  misspelled. Hausa hearing takes a model trained on Hausa speech; that is the next rung of this cluster.
- **A Whisper trained on Hausa hears Hausa: 37.8% of words wrong where Whisper small, told the language, gets 85.6%**
  (on the five FLEURS Hausa recordings, 111 words; 42.3% and 86.5% counting Hausa's hooked letters as FLEURS writes
  them). The model is EqualyzAI's `african_voices_hausa_small` (Apache-2.0, Whisper small fine-tuned on the African
  Voices Hausa recordings), converted into the engine's own Whisper form by `_rig/hf_whisper_to_ggml.py` -- the base's
  filters and vocabulary kept, its 479 tensors replaced, each within cosine 0.995 of its base -- and run by the same
  `whisper.zig`. It writes "sun kasance ƙasa ruwa iska da wuta" where FLEURS' reader says "sun kasance ƙasa ruwa iska
  da wuta". `_rig/hear_list.haro` transcribes, `_rig/wer.py` scores; transcripts in `results/hausa/`.
- **Hearing is two faculties of the library** (`base/sound/stzHearing.haro`): `:transcribe` (audio -> text, call
  parameters `:language` and `:words`) and `:spoken-language` (audio -> label), declared in every process, Whisper small
  their implementation beside a floor. `measure.haro` runs both on their golden sets and files the evidence in
  `base/sound/hearing.zmdl.txt` and `hearing.court.txt`: `:transcribe` on `hearing-v1` (the twelve key-word tasks of the
  two hearing clusters) 0.58 against 0 for the floor, 7 items gained and none lost; `:spoken-language` on
  `spoken-language-v1` (the first five FLEURS test recordings in French, English, Arabic and Hausa) 0.75 against 0.25
  for the floor that always answers French, 10 gained and none lost. The court upholds Whisper small on both, so the
  registry chooses it; about 9 seconds a recording.
- **Hausa is heard, and the registry routes it: a Hausa call goes to the model trained on Hausa, every other
  language to Whisper small.** `:transcribe`'s golden set `hearing-v3` (committed and pushed, ba0839218, before any
  model heard it) holds the twelve key-word tasks and ten fresh FLEURS recordings in each of French, English, Arabic
  and Hausa, an item agreeing when its transcript's word error rate is at most 50%; the faculty is measured per
  language. Whisper small: French 0.87, English 0.92, Arabic 0.83, Hausa 0. The Hausa model: Hausa **0.75** (9 of 12),
  the others 0 to 0.08. The court, per language: Whisper small upheld for French (13-0), English (11-0) and Arabic
  (10-0); the Hausa model upheld for Hausa over Whisper small and over the floor (9-0 each). `StzFacultyQ("transcribe")
  .Run(recording, [ [:language, "ha"] ])` runs the Hausa model; with any other language, or none, Whisper small.
- **On hearing-v2, the rule before it, the court did not rule on the Hausa model.** `:transcribe`'s golden set
  `hearing-v2` adds ten fresh Hausa recordings (FLEURS test 6 to 15, `hausa_fresh.tsv`), each judged on the three
  longest words of its transcription, all three required. The Hausa model passes 2 of the 12 Hausa items, Whisper small
  none: two items gained is within chance (p 0.25), so the registry keeps Whisper small for every language (7 items
  gained on the floor over the whole set, none lost). The model is in the catalogue as a converted file (its conversion
  replayed byte for byte) and stays measured beside Whisper small. Its word error rate says where it stands; the court
  needs more Hausa items, judged item by item on that rate, to rule on it.
- **The engine's Whisper agrees with its reference**: on the first recording, the numpy implementation that reads the
  same file (`_rig/whisper_reference.py`) and the engine give the same 15 tokens, and cosine 1.000000 on the log-mel,
  on the encoder's 1,152,000 values (largest difference 0.37 of 32.7: ggml's convolution runs in f16) and on the first
  step's 51,865 logits (largest difference 0.004). The engine takes 5.7 s for the encoder on four threads and 0.7 s
  for the 15 tokens; `_rig/whisper_probe.haro` repeats the check.
- LFM3 answers four of its arithmetic tasks with the working shown (`17 + 25 = 42, then 42 + 8 = 50`), against the instruction:
  the first number is read, as for every model.
- These tasks were written by the same family of model that answers the Claude arm; for that arm they measure the
  ceiling, and for the local models what each one brings.

## The court as a router (RADAR-ROUTERFIGURES-01, 2026-11-27)

`haro _measure_router.haro` replays the verdicts above; no model runs. Each cluster's ten tasks are split by parity:
the court decides on one half with the registry's own rule (rank by score on the golden half, then by size; keep the
first model upheld against the floor by the exact sign test at 0.05), the model it chooses answers the other half,
and the halves change places. Written to `results/router.txt`.

**Cost basis: CPU seconds on this machine**, each model's run wall time over its forty tasks (2026-11-16). No price
enters: these models run on the device. Bolt's run overlapped another desk's build.

| policy | right | wrong | refused | seconds | seconds per right answer | model calls per decision |
|---|---|---|---|---|---|---|
| always Qwen3 0.6B | 22 | 18 | 0 | 21 | 0.9 | 0 |
| always LFM3 1.7B | 21 | 19 | 0 | 52 | 2.4 | 0 |
| always Granite 4.2 3B | 33 | 7 | 0 | 80 | 2.4 | 0 |
| always Bolt E4B | 39 | 1 | 0 | 133 | 3.4 | 0 |
| the court, per cluster (golden 5) | 32 | 3 | 5 | 103 | 3.2 | 0, a lookup |
| the court, pooled (golden 20) | 39 | 1 | 0 | 133 | 3.4 | 0, a lookup |
| the oracle, which knows each answer | 40 | 0 | 0 | 53 | 1.3 | -- |

- **Pooled, the court is Bolt**: it chooses Bolt E4B on both halves, and Bolt is the best model on both served halves.
- **Per cluster, five golden items are the court's floor**: a model is upheld only at 5 of 5 (P = 1/32); at 4 of 5
  (P = 1/16) it is refused, so one served half had no model and was refused rather than answered. Where Granite
  4.2 and Bolt both scored 5 of 5 the court took the smaller, Granite, and twice it then missed one served task.
  Per right answer that is 3.2 s against Bolt's 3.4 s, for 7 fewer right answers (5 refused, 2 more wrong). It chose a model holding the served
  half's best score in 5 of 8 decisions.
- **The gap is per request**: the oracle answers all forty in 53 s, Qwen3 0.6B where it is right and a larger model
  where it is not. The court routes by faculty and has no reading of which request a small model gets right, so it
  cannot take that gap. A router that does reads every request: Microsoft's Decision 1.1 runs on Gemma 4 26B A4B, about
  4B parameters active a call, the size of the Bolt E4B answering here, so on this machine its decision would cost
  about what Bolt costs to answer.
- **The court's decision costs no model call at serve time**: it is a line of the court's file, paid for once by
  running every candidate on the golden set.

## A domain's terms, heard plain and with its word list (RADAR-DOMAINHEARING-01, 2026-11-27)

`_measure_terms.haro` hears two sets with Whisper small on the engine, the language named, PLAIN and PROMPTED with
the domain's word list read first (`domain_words_sales.txt`, behind `<|startofprev|>`). `_score_terms.haro` scores
the transcripts it saved (`results/terms/`), so a change of scoring never runs the model again.

- **DOMAIN** (`domain_sales.tsv`): twenty sentences of a sales representative's day in Tunisia -- towns, trade words,
  products, 83 term groups -- spoken by the Windows French voice (`_rig/speak_domain.ps1`, 16 kHz mono).
- **GUARD**: FLEURS' own speakers, the first 10 French and 5 English test recordings, scored against FLEURS'
  transcription: what a domain's list costs speech that is not the domain's. A product that reads the list reads it
  for every recording, so the guard is heard with the list too.

| mode | term groups missed | domain words wrong | FLEURS fr words wrong | FLEURS en words wrong |
|---|---|---|---|---|
| plain | 32 of 83 (38.6%) | 64 of 229 (27.9%) | 48 of 272 (17.6%) | 7 of 107 (6.5%) |
| prompted | 12 of 83 (14.5%) | 32 of 229 (14.0%) | 50 of 272 (18.4%) | 7 of 107 (6.5%) |

- **The word list takes term errors from 38.6% to 14.5%** and halves the domain's word error rate. Sousse, Msaken,
  Kalâa Kebira, Djerba Houmt Souk, Enfidha, Teboulba, Kairouan, harissa and levure go from misheard to right. The
  twelve still missed are names a letter or two off (Ksaar Hellal, Souss, Jemma l', Zarzi, Médiuni, Lanta), trade words heard as their
  sound (borderau, colisige, réistourne, échui) and two homophones the list cannot decide (thon / ton, pâtes / pattes).
- **The guard moves by two words of 272 in French and none in English.** One French recording takes a word from the
  list: "Caroline du Nord" is heard "Kalâa Hellal de Nord".
- **The list costs 3.1 times the hearing time.** `_rig/time_prompt.haro` heard four recordings plain, prompted,
  plain, prompted, so the machine's drift falls on both arms: 391 s plain against 1,210 s prompted in all, every
  recording 2.7 to 3.7 times (`results/terms_timing.txt`). The measurement run's own seconds (1,634 and 5,819 for 35
  recordings) were taken one mode after the other.
- **Cost basis: wall seconds on this machine**, Whisper small on the CPU, four threads, the engine built ReleaseSafe
  from stzlib c2b930b71. Tonight plain hearing took 43 to 61 s a recording, where the WHISPER-02 run of 2026-11-16 heard
  ten recordings with the list in 58 s on an engine built from 1212cb88c; `whisper.zig`'s compute did not change
  between the two. The absolute seconds are tonight's machine; the ratio is the measurement.
- **The list's cost grows with its length.** `_rig/time_words.haro` heard the bench's eight hearing recordings plain,
  with the setting's list of 82 bytes and with the domain's of 515 bytes, the order turning with each recording:
  381 s, 538 s and 1,117 s, the short list 1.41 times plain and the long one 2.93 times (`results/words_timing.txt`).
  Plain hearing took 48 s a recording on that run too, so the slowdown against 2026-11-16 holds with either list and
  without one.
- Numbers spoken as words ("douze") are written as digits ("12") in both modes; the term groups accept either, the
  word error rate counts them, equally in both modes.

### The slowdown is the machine's, not the engine's (2026-11-27, afternoon)

`_rig/time_engines.ps1` built nothing and changed nothing: it heard four of the bench's recordings (fr01, fr02, fr03,
en01) on two engines, each recording once per engine in its own process, plain and then with the setting's list, the
engines' order turning with each recording. One engine was built from stzlib 1212cb88c, the commit of the WHISPER-02
run of 2026-11-16 (`haro engine/build_engine.py --ref=1212cb88c --build stz_neural`, 1,174 s at -j2); the other is the
shared engine, built from c2b930b71 (`results/engines_timing.txt`).

| engine | plain s | setting list s | both s |
|---|---|---|---|
| 1212cb88c (2026-11-16) | 388.5 | 645.6 | 1,034.2 |
| c2b930b71 (shared) | 562.7 | 428.5 | 991.2 |

- **The two engines take the same time and hear the same words.** The 2026-11-16 engine is 4% slower in all, inside
  the run's own spread: one recording took 50 s to 254 s plain depending on when it ran, and the only pair heard while
  the machine was quiet (en01, 15:05) agrees to a second. Every transcript is the same on both engines.
- **So the eight- to elevenfold slowdown against 2026-11-16 is the machine's.** The engine that heard ten recordings
  with the list in 58 s that day takes 52 s for one plain recording today. A Haro build at -j1 and a Foundry probe
  ran beside part of this run; this machine's Windows power reading is not a measurement, and names no cause. Hearing seconds from this machine compare within one alternated run; the
  machine's share of the slowdown is this plane's next measurement.

### The same timing on a quieter machine (2026-11-28, 20:53)

`_rig/time_words.haro`, unchanged, on the shared engine, the machine on AC (its author's word) with one other desk's
test series beside it (CPU load 19% at the start, 5% at the end; `results/words_timing_2026-11-28.txt`):

| arm | 2026-11-27 06:49 | 2026-11-28 20:53 | times faster |
|---|---|---|---|
| plain | 381.2 s | 92.9 s | 4.1 |
| setting list (82 bytes) | 537.8 s | 130.8 s | 4.1 |
| domain list (515 bytes) | 1,116.6 s | 271.6 s | 4.1 |

- **The ratios are the same on both nights**: the short list costs 1.41 times plain and the long one 2.92 times
  (2.93 on 11-27). Every ratio this plane measured inside one alternated run stands.
- **The absolute seconds of 2026-11-27 were the load beside them**, the same factor on all three arms: plain hearing
  is 10 to 13 s a recording here, against 41 to 63 s that night.
- The WHISPER-02 run of 2026-11-16 heard the same eight recordings (hear01 to hear08) and two language checks in 58 s
  through the bench, against 130.8 s here for the eight with the same list. The bench and this rig call the engine
  differently, so that figure is compared through the bench itself.

## The time to the first text of an answer (RADAR-FIRSTWORD-01, 2026-12-01)

`_rig/time_first_text.haro` answers the bench's forty tasks that have no picture and no recording (text, data, agents,
systems) through the engine's streaming generation, with the bench's own system line, instruction and chat template.
It loads no library and calls the engine's neural module directly. For each task it reads three times from the clock,
counted from the moment the question is handed over:

- **question read**: the model has read the question;
- **first text**: the first visible character has come back, which is what a person sees appear;
- **whole answer**: the answer has ended.

    RIG_LABEL=bolt RIG_MODEL=<model file> haro _rig/time_first_text.haro     (from this folder, STZ_ENGINE_DIR set)

Two passes on 2026-12-01, 17:18 to 17:23 and 17:24 to 17:29, one model after another in one process each, Haro v0.79,
the shared engine (its REF.txt names stzlib 5bb8697d2; neural module built 2026-11-23). Each cell gives pass 1 and
pass 2. Times are medians over the forty tasks, in milliseconds.

| model | reading speed (tokens/s) | question read | first text | whole answer | tasks whose first text comes after 1 s |
|---|---|---|---|---|---|
| Qwen3 0.6B, Q4_K_M | 155 / 171 | 339 / 320 | 366 / 347 | 392 / 353 | 0 / 0 |
| Granite 4.0 1B, Q8_0 | 59 / 59 | 862 / 774 | 930 / 838 | 930 / 887 | 14 / 14 |
| LFM3 1.7B, Q8_0 | 58 / 59 | 841 / 824 | 897 / 885 | 1,065 / 1,097 | 16 / 16 |
| Granite 4.2 3B, Q4_K_M | 29 / 34 | 1,710 / 1,521 | 1,794 / 1,594 | 1,883 / 1,594 | 33 / 34 |
| Nemotron 3.5 Bolt E4B, Q4_K_M | 24 / 27 | 2,158 / 1,794 | 2,278 / 1,913 | 2,279 / 1,917 | 38 / 34 |

What the table shows:

- **The wait for the first text is the reading of the question.** Reading takes 92 to 95% of the time to the first text
  on every model (median share over the tasks). The questions are 42 to 123 tokens long.
- **The engine reads the shared opening once.** From the second task on it finds the opening it shares with the task before already
  read (the system line and what follows it word for word, 21 to 46 tokens) and reads only the rest.
- **On a one-word answer the first text is the answer.** It comes at 80 to 99% of the time to the whole answer. The time
  to the first text separates from the time to the whole answer on answers of a sentence or more.
- **Reading speed orders the models.** The 0.6B model reads six times faster than Bolt, and its first text comes in
  about 350 ms where Bolt's comes in about 1.9 to 2.3 s.
- **The two largest models pass one second.** Bolt and Granite 4.2 show their first text after one second on 33 to 38 of
  the forty tasks on this machine. That is the condition RADAR-FIRSTWORD-01 (b) names for measuring a small model
  that opens the answer ahead of the chosen model.

The conditions of the two passes: in pass 1 another desk's guard compiled the library beside LFM3 and the start of
Granite 4.2 (17:19:31 to 17:21); pass 2 ran with no other heavy process. The per-task lines of pass 2 are
`results/first_text_<label>.txt`.

## A small model opens the answer, the chosen model continues it (RADAR-FIRSTWORD-01 (b), 2026-12-02)

The idea, from a published study: a very small model writes the first 4 to 8 words of an answer at once, and the
larger model chosen for the task continues the sentence from them, so a person sees words sooner. The question is how
much sooner, and how often the small model's words commit the answer to something the chosen model would not say.

`_rig/opener.haro` asks the 24 questions of `opener_questions.tsv` (12 in English, 12 in French, everyday questions
whose answer is a sentence or two). For each question it gives three answers, greedy, 64 new tokens at most:

- **alone**: the chosen model answers by itself;
- **4 words**: Qwen3 0.6B writes the first 4 words, the chosen model continues from them;
- **8 words**: the same with 8 words.

Both models stay loaded in the engine's slots. The chosen model answers alone first, so the engine already holds the
question when it continues the opener's words and reads only those words. That is how it would run with two workers:
the chosen model reads the question while the opener writes.

    RIG_LABEL=bolt RIG_MODEL=<chosen model> RIG_OPENER=<Qwen3-0.6B-Q4_K_M.gguf> haro _rig/opener.haro

Run on 2026-12-02, 13:53 to 14:10, Haro v0.79, the shared engine. Times are medians over the 24 questions, in
milliseconds from the moment the question is handed over:

| chosen model | its first words, alone | the opener's first words | the opener's 4th / 8th word | the chosen model's first words after 4 / 8 opener words |
|---|---|---|---|---|
| Granite 4.2 3B | 1,037 | 248 | 425 / 577 | 1,201 / 1,148 |
| Nemotron 3.5 Bolt E4B | 1,163 | 229 | 393 / 533 | 1,424 / 1,353 |

The last column assumes the two workers; with one worker, the chosen model starts after the opener ends and its words
come at 1,447 / 1,629 (Granite 4.2) and 1,577 / 1,727 (Bolt).

What the answers say, read one by one (`results/opener_verdicts.tsv`; the reader is this desk, the agent that ran
the rig, not a person):

| chosen model | opener | the opener's claim stays though the chosen model says otherwise | the chosen model bends it back | the chosen model's own words go wrong after right opener words | the opener's spelling mistake stays |
|---|---|---|---|---|---|
| Granite 4.2 3B | 4 words | 2 of 24 | 0 | 0 | 0 |
| Granite 4.2 3B | 8 words | 3 of 24 | 1 | 2 | 2 |
| Nemotron 3.5 Bolt E4B | 4 words | 1 of 24 | 1 | 0 | 0 |
| Nemotron 3.5 Bolt E4B | 8 words | 3 of 24 | 1 | 0 | 2 |

- **The first words come about 0.8 to 0.9 s sooner**, at a quarter of a second.
- **Then the answer stops.** The chosen model's words come 0.6 to 1.0 s after the opener's last word, and later than
  they would have come alone: by 0.1 to 0.3 s with two workers, by 0.4 to 0.6 s with one.
- **The opener decides more than the opening.** A first word such as "Yes", "No" or "Non, il n'est pas" sets the
  answer's verdict, and the chosen model mostly keeps it. At 8 words the opener wrote "Charging a laptop overnight is
  generally not safe." and both chosen models kept the sentence, though alone both say it is safe. In French it
  dropped a "pas", which turns the sentence into its opposite, and both kept it. Granite 4.2 also went wrong twice
  after opener words that were right.
- **4 words cost less than 8**: 1 or 2 answers of 24 keep a claim the chosen model would not make, against 3 of 24
  at 8 words, plus two spelling mistakes.

**Decision, under INTEL-DELEGATE-01: the opener is not put in front of the court's chosen models.** On this machine
the chosen models answer a sentence question in 1.0 to 1.2 s. The opener shows a first word 0.8 to 0.9 s sooner. In
exchange, the answer pauses mid-sentence, the chosen model's words come later than they would alone, and 1 to 3
answers in 24 keep a claim the chosen model itself would not make. The study saw 3.7% of openers repaired at 4 words,
with cloud models of 72 and 235 billion parameters continuing them. Here the chosen models have 3 to 4 billion
parameters, and they keep the opener's words. The rig and the verdicts stay here, so any other machine can repeat the measure.

## The hearing models that fit a phone (AICHA-PHONE-01, 2026-12-01)

Hearing and speech on a phone belong to this plane since 2026-12-01. The first rung measures the two smaller Whisper
models beside the one the bench uses, on the engine as it stands, on this machine's processor with four threads. The
engine reads all three files as they are published.

| model | file | time against small | sales terms missed, plain | with the word list | sales words wrong, plain / list | general French words wrong, plain / list | general English words wrong |
|---|---|---|---|---|---|---|---|
| Whisper small | 488 MB | 100% | 32 of 83 | 12 of 83 | 64 / 32 of 229 | 48 / 50 of 272 | 7 of 107 |
| Whisper base | 148 MB | 39% | 37 of 83 | 16 of 83 | 82 / 45 of 229 | 87 / 84 of 272 | 7 of 107 |
| Whisper tiny | 78 MB | 11% | 48 of 83 | 37 of 83 | 101 / 86 of 229 | 119 / 126 of 272 | 7 of 107 |

- **The sets** are those of RADAR-DOMAINHEARING-01: twenty sentences of a sales representative's day with 83 term
  groups, heard plain and with the domain's word list read first, and FLEURS' own speakers as the general set (French
  10 recordings, English 5). `HEAR_MODEL=ggml-base.bin HEAR_TAG=_base haro _measure_terms.haro` measures a model;
  small's line is the run of 2026-11-27.
- **The time** comes from `_rig/time_hearing_models.haro`: the bench's eight recordings heard by the three models, the
  order turning with each recording, so the ratio holds whatever else the machine is doing (`results/hearing_models.txt`).
- **Base with the word list is the phone's candidate.** It misses 16 of the 83 terms where small misses 12, in a file
  a third the size and 39% of the time. With the list it hears the domain better than small does plain (16 against 32).
- **The word list is what carries base.** On general French, where no list helps, base makes 87 word errors of 272 and
  small 48.
- **Tiny hears English read aloud as well as the others** (7 words of 107 for each model, on different words) and
  French much less well: 37 terms missed with the list, 119 words of 272 on the general set.
- **The list costs base more time than it costs small**: 3.4 times plain for base (309 s against 92 s for the 35
  recordings), 2.9 times for small.

The two files come from the transcriber's upstream repository at a pinned revision, their sizes and SHA-256 equal to
the publisher's listing (`models/MODELS.md`).

## Arabic heard by Voxtral, beside Whisper (RADAR-VOXTRALAR-01, 2026-12-02)

Voxtral Mini 4B Realtime Arabic is Mistral's open model (Apache 2.0) that writes Arabic text while it listens, trained
on Modern Standard Arabic and fourteen dialects. Its 4-bit copy (`Q4_K_M`, 2.15 GB, with its 1.06 GB audio part) was
run by llama.cpp built from its source (tag b12283) with Zig in a folder of its own, on the CPU, four threads. Whisper
base and small ran on the engine's own Whisper path. The set is the court's 15 FLEURS Arabic recordings (Modern
Standard Arabic read aloud, 179 seconds in all), scored by `_rig/arabic_cer.py` against FLEURS' transcriptions.

| model | size on disk | word errors | word errors, marks set aside | character errors | characters, marks set aside | seconds for 179 s of audio |
|---|---|---|---|---|---|---|
| Whisper base | 148 MB | 46.5% | 41.0% | 13.6% | 12.2% | 74 |
| Whisper small | 488 MB | 28.1% | 22.6% | 8.1% | 6.6% | 320 |
| Voxtral Arabic, 4-bit | 3.2 GB | **13.9%** | **6.1%** | **3.7%** | **1.7%** | 453 |

"Marks set aside" reads the hamza on alef, waw and ya, the madda, the final alef maqsura, the ta marbuta and the
short-vowel marks as the same letter on both sides: writers and models put them in or leave them out freely.

- **Voxtral makes half Whisper small's character errors and a quarter of base's.** With the marks set aside it gets
  94 words in 100 right, against 77 for small.
- **It costs time and memory**: 0.39 times real time on four threads here (453 seconds for 179 seconds of audio),
  1.4 times small's time, and 3.2 GB on disk against 148 MB for base.
- **It writes while it listens**: the text of each word comes 480 ms after it is spoken (six steps of 80 ms, the delay written in the model's file), where Whisper
  waits for the end of the recording.

The times were taken while another desk's guards ran beside them, so they are read as ratios. The court's recordings
are read Modern Standard Arabic; the dialects Voxtral is trained for wait on recordings of them. Transcripts:
`results/arabic_voxtral.tsv`, `results/arabic_whisper_base.tsv`, `results/arabic_whisper_small.tsv`; Voxtral's time
per recording: `results/arabic_voxtral_times.tsv`.

## Arabic heard by Sirocco, beside Voxtral (RADAR-SIROCCO-01, 2026-12-19)

Sirocco-ASR-v1 is AI71's Arabic speech model (CC BY-NC 4.0, so research use only): Cohere's Arabic transcriber
(cohere-transcribe-arabic, Apache 2.0) trained further on Arabic dialects, with a CTC head that rescores the decoder's
candidates. Its weights (4.27 GB in bfloat16, revision c3abe7b) were downloaded on the Principal's approval and run
in float32 on the CPU, four threads, by `_rig/sirocco/run_sirocco.py`. The model's own Python file was read line by
line and imported from a folder of its own; nothing ran from the download folder. The set and the scorer are the
section above's: the 15 FLEURS Arabic recordings, 179 seconds, `_rig/arabic_cer.py`.

| model | size on disk | word errors | word errors, marks set aside | character errors | characters, marks set aside | seconds for 179 s of audio |
|---|---|---|---|---|---|---|
| Voxtral Arabic, 4-bit | 3.2 GB | 13.9% | 6.1% | 3.7% | 1.7% | 453 |
| Sirocco, numbers as words (its default) | 4.27 GB | 13.2% | 4.8% | 5.3% | 3.4% | 272 |
| Sirocco, numbers as digits | 4.27 GB | **13.2%** | **4.5%** | **3.4%** | **1.2%** | 236 |

- **With numbers written as digits, as FLEURS writes them, Sirocco leads on all four counts.** With the marks set
  aside it gets 95.5 words in 100 right, against 93.9 for Voxtral, and makes 1.2 character errors in 100 against 1.7.
- **Its default writes numbers as words**, which FLEURS does not: "ألف وتسعمائة تمانية وثمانين" for "1988". Those
  two recordings hold 49 of its 51 character errors (marks set aside); on the other 13 it makes 2 where Voxtral
  makes 16.
  Its switch for digits (`digits=True`) changes the decoder's prompt and changed the text of 8 recordings of 15.
- **Both mishear the same time of day**: the reference reads "06:30 و 07:30" and both write "36 و 37".
- **It costs memory**: 11.6 GB committed at its peak in float32, against Voxtral's 3.2 GB 4-bit file. In bfloat16
  it needs 5.4 GB, but this CPU computes bfloat16 slowly: 196 s for one 8 s recording, against 13.6 s in float32.
  It hears the whole recording before it writes, where Voxtral writes while it listens.

The times were taken while another desk's Haro jobs ran beside them, so they are read as ratios. The court's
recordings are read Modern Standard Arabic; the dialects both models are trained for wait on recordings of them.
Transcripts: `results/arabic_sirocco.tsv` (default) and `results/arabic_sirocco_digits.tsv`, with a `_times.tsv`
beside each.

## How an engine is compared with another (RADAR-ENGINEPROTOCOL-01, adopted 2026-12-10)

Whenever the engine is measured against llama.cpp or another engine: **the same model file** on both sides; the
two engines **alternated**, one session each in turn, and the **median of at least three sessions** reported for
each; the **greedy output hashed** on both sides, so "the same answer" is a fact and not an impression; the **KL
divergence** of the next-token probabilities over a fixed set of prompts, so "close" has a number; and **the gaps
named beside the gains** (the protocol is Underkeel's, MIT, which names llama.cpp leading prefill 1.7 to 2.1 times).
This desk's practice already alternated and took medians; the hash and the divergence are new.

## Naming what a person's line means, for a page in a browser (AICHA-ATELIER-SLM-01, 2026-12-04)

**The rule of the second set, written at 2026-12-04 01:04, before any of its lines was run.** On the first set this desk saw
that two small models that must agree did as well as one model six times their size. That was seen by looking at the
first set's own answers, so it proves nothing. The rule is therefore fixed here and judged on fresh lines
(`name_the_line_fresh.tsv`, 30 lines on another folder's knowledge, 9 of them with "none of these" as the right
choice): *the encoder all-MiniLM-L6-v2 and the reranker jina-reranker-v1-turbo each name a choice; when they name the
same one, that is the answer; otherwise the answer is "none of these".* **It holds if, on the fresh set, the pair
gives at least as many right answers as Qwen3 0.6B Q4_K_M alone, and no more wrong facts.**

**The task.** It is the Aicha program's own (`aicha.haro`, `ModelLetter`): a model is shown what a person says and the
lettered choices of what it may mean (the questions the program can answer from its facts, then "none of these"),
and names one. The program then answers from its facts. A model writes no answer. Three verdicts count: **right**;
**wrong fact**, where another fact is named and the program would answer with it; **wrongly none**, where "none of
these" is named although a fact was right, and the program says it does not know. A wrong fact costs more than a
wrongly none. `_rig/name_the_line.haro` runs a model on a set of lines (a generative model writes one letter with the
program's own prompt, an encoder names the nearest choice, a reranker the best scored); `_rig/name_the_line_agree.py`
counts the pair. The lines and their right choices were written by this desk, on the Aicha desk's two folders.

**First set** (`name_the_line.tsv`: 30 lines on the clinic of Aicha's measure U1, two in French; "none of these" is
right in 8), natively on this machine, four threads, Haro v0.83 and v0.84 (the rig is unchanged by v0.84):

| model | file | right | wrong fact | wrongly none | time a line (median) |
|---|---|---|---|---|---|
| SmolLM2 135M, writes a letter | 138 MB | 7 | 21 | 2 | 250 ms |
| Granite 4.0 350M, writes a letter | 361 MB | 11 | 6 | 13 | 412 ms |
| Qwen3 0.6B Q4_K_M, writes a letter | 378 MB | 16 | 4 | 10 | 663 ms |
| Qwen3 0.6B Q8_0, writes a letter | 610 MB | 14 | 5 | 11 | 817 ms |
| Granite 4.0 1B, writes a letter | 1,657 MB | 25 | 4 | 1 | 1,347 ms |
| all-MiniLM-L6-v2, encoder | 24 MB | 16 | 14 | 0 | 24 ms |
| paraphrase-multilingual-MiniLM-L12, encoder | 126 MB | 13 | 17 | 0 | 53 ms |
| jina-reranker-v1-turbo, reranker | 40 MB | 14 | 11 | 5 | 31 ms |
| the encoder and the reranker must agree | 64 MB | 16 | 3 | 11 | 55 ms |

**Second set, judged by the rule above** (`name_the_line_fresh.tsv`: 30 lines on the market folder, "none of these"
right in 9):

| model | right | wrong fact | wrongly none | time a line (median) |
|---|---|---|---|---|
| all-MiniLM-L6-v2, encoder | 19 | 11 | 0 | 32 ms |
| jina-reranker-v1-turbo, reranker | 17 | 11 | 2 | 35 ms |
| **the two must agree** | **21** | **2** | **7** | about 70 ms |
| Qwen3 0.6B Q4_K_M | 19 | 2 | 9 | 640 ms |
| Granite 4.0 1B | 24 | 4 | 2 | 1,573 ms |

**The rule holds**: the pair gives 21 right answers against 19 for Qwen3 0.6B, and 2 wrong facts against 2. Alone,
either small model names a wrong fact on 11 lines of 30, because it always names something; agreeing is how the pair
says "I am not sure". Granite 4.0 1B is the best reader of both sets, at 26 times the pair's size.

**The one-pass decision call against the written letter (RADAR-DECISIONCALL-01).** *The rule, written at
2026-12-15 22:47, before either set was run with it.* The prompt is the written letter's. Instead of generating, one
pass reads the probability that the answer's first token is each choice's letter (the letter alone and after a
blank, summed), as the library's `StzOptionProbabilities` reads options. The best letter's share of the letters is its
confidence, and a confidence below a threshold names "none of these". The threshold is chosen on the first set among
0, 0.5, 0.6, 0.7, 0.8 and 0.9: the fewest wrong facts, then the most right answers, then the lowest threshold. It is
judged on the second set. **The one-pass call holds for a model if, on the second set, with that threshold, it gives
no more wrong facts than the same model's written letter, and at least as many right answers.** Models: Qwen3 0.6B
Q4_K_M and Granite 4.0 1B, the generative readers of the tables above (`RIG_KIND=options` runs both readings in one
session, the one-pass reading first).

**What it gave, 2026-12-15** (C:/haro-engine, haro.exe v0.84, one session a model and a set, nothing heavy running).
The written letters are the tables' own, line for line, and the one-pass reading names the same letter as the written
one on 120 lines of 120: the one-pass reading adds a confidence and changes no choice. The threshold chosen on the
first set by the rule is 0.9 for Qwen3 (0 wrong facts there) and 0.8 for Granite (1 wrong fact, the most right
answers of the thresholds with one). On the second set:

| model | written letter: right / wrong fact / wrongly none | one-pass at its threshold | time a line, one-pass (median) |
|---|---|---|---|
| Qwen3 0.6B Q4_K_M | 19 / 2 / 9 | 16 / 0 / 14 (0.9) | 580 ms |
| Granite 4.0 1B | 24 / 4 / 2 | 23 / 1 / 6 (0.8) | 1,526 ms |

**The rule does not hold for either model**: both give fewer wrong facts (2 to 0, 4 to 1) and fewer right answers (19
to 16, 24 to 23). The confidence does separate the wrong facts, which sit mostly below the threshold: Granite keeps 23
of its 24 right answers and drops 3 of its 4 wrong facts. Whether that trade is worth it depends on how many "I do not
know" answers one wrong fact is worth to the program that answers, which this set cannot say; a rule that weighs the
two needs that number from the Aicha desk, and a third set of fresh lines, since the second is now seen. The one-pass
reading is not faster: the prompt's prefill is the time, and the four tokens of the written letter add little to it.
Rows: `results/name_the_line_qwen3-q4-options.txt`, `..._granite1b-options.txt`, and their `_fresh_` pair.

**The third set, and the rule that weighs a wrong fact against an "I do not know" (AICHA-WRONGFACTCOST-01).** *The
rule, written at 2026-12-16 21:25, before any model was run on the set.* The Aicha desk gave the number (aicha
5f8137b): its program accepts up to **three** answers "I do not know" to avoid one wrong fact, and never one more line
in the last column. The set is `name_the_line_third.tsv`: the 31 lines that a third writer wrote on Aicha's depot
folder for this rule (aicha 590bc54, `measure/lines/lines3.txt`). Two of them are left out because the program offers
them no choice and so asks no model. The other 29 carry the choices that the program itself shows a model for each
line (its `Options`, printed by a copy of `aicha.haro` at aicha 8323fb5 changed only to print them; the line is read
alone, and an act is offered when the line does not end with "?"). The right choice of each line follows the Aicha
desk's expected answer, written before its program was run; "none of these" is right where the meaning expected is
not among the choices (18 lines of 29: greetings, orders the agent refuses, questions on the agent, facts the folder
does not hold, and follow-ups that name nothing). The last column holds any choice named that is not the right one and
is not "none of these": a wrong fact, or an act started that was not asked.

For each model, the one-pass call at the threshold chosen on the first set (0.9 for Qwen3 0.6B Q4_K_M, 0.8 for
Granite 4.0 1B; not chosen again) is compared with the same model's written letter on the same lines. Let *A* be the
wrong facts that the one-pass call removes (the written letter's wrong facts less its own) and *B* the answers "I do
not know" that it adds (its wrongly none less the written letter's). **The one-pass call holds for a model if no line
is a wrong fact under it that is not one under the written letter, and B is at most three times A** (with A = 0, only
if B = 0). By this measure both models pass on the second set (Granite A = 3, B = 4; Qwen3 A = 2, B = 5); that set is
seen, so this one judges. The rule of 2026-12-04 for the encoder and the reranker that must agree is judged again on
this set as it is written above: at least as many right answers as Qwen3 0.6B's written letter, and no more wrong facts.

**What it gave, 2026-12-16** (C:/haro-engine, haro.exe v0.85, one session a model, nothing heavy running). For both
models the one-pass reading names the written letter on 29 lines of 29, so no line moves into the last column:

| model | written letter: right / wrong / wrongly none | one-pass at its threshold | A | B | the rule |
|---|---|---|---|---|---|
| Qwen3 0.6B Q4_K_M | 23 / 1 / 5 | 22 / 1 / 6 (0.9) | 0 | 1 | does not hold |
| Granite 4.0 1B | 25 / 4 / 0 | 23 / 3 / 3 (0.8) | 1 | 3 | **holds**, at its bound |
| the encoder and the reranker must agree | 25 / 2 / 2 (MiniLM-L6 alone 18 / 11 / 0, jina-turbo 23 / 6 / 0) | | | | does not hold: one more wrong fact than Qwen3 |

Granite 4.0 1B at 0.8 holds by the weight the Aicha desk gave: one wrong fact removed for three "I do not know". Qwen3
0.6B at 0.9 removes no wrong fact on this set and turns one right answer into "none". The pair, which held on the
second set, gives two more right answers than Qwen3 and one more wrong fact, so its rule does not hold here. A time a
line, one-pass: 303 ms (Qwen3), 817 ms (Granite); the encoder 17 ms, the reranker 22 ms.

**The side of each failure (RADAR-FAULTSIDE-01).** Where two readers or more named the same wrong choice, the right
letter was read first. *d08* ("who is the cement supplier pls"; three readers named "who or what holds cement?"): the
right letter stands, since the folder says where cement comes from and the bay that holds it is no supplier; the side
is the model's, drawn by the choice's "who or what" against the line's "who is". *d21* ("Salif here, just finished
counting the paint shelf"; three readers named "the paint shelf holds what?", Qwen3 "none") and *d22* (a count of the
cement bay; Qwen3 "none", the two encoders a fact): the right letter stands; the side is the program's, which shows
its act as "the person wants to: count the stock" where the line reports a count already made (sent to the Aicha
desk: the words of a choice are its program's own). *d09* and *d29* (Granite names the act on "in stock" and "how many
bags are left", at 802 and 994 in 1,000): the model's; its confidence does not separate these two.
Rows: `results/name_the_line_third_*.txt`. The choices were taken by `_rig/aicha_options.py`, which rebuilds them
from the Aicha commit alone (the same 29 choices, line for line).

**In a browser.** The engine's own encoder (`engine/src/neural_embed.zig` over its vendored ggml) is built for
WebAssembly by `_rig/browser/build_encoder_wasm.py`: Zig's own compiler, no install, 20 ggml sources, 55 seconds,
`encoder.wasm` 7,528,020 bytes. Four things differ from the build for a computer: one thread, no plug-in registry
(the target has no folders to search), plain kernels for quantized weights (the vendored tree has the x86 SIMD
kernels only, so the times are an upper bound), and stand-ins for C++ exceptions and threads. The model door is kept:
a model loads only with its SHA-256 written beside it.

`_rig/browser/index.html` is the page: it fetches the module, the two models and the two sets, and runs everything in
the page on one thread, with no server doing the work. The files in WASI form are given by browser_wasi_shim 0.4.1
(MIT or Apache-2.0; its eight `dist/*.js` and its licence fetched from cdn.jsdelivr.net, 42,322 bytes, read before use,
no network call, SHA-256 in `_rig/browser/SHIM.sha256`), placed in `shim/` beside the page. Run on 2026-12-10 in the
desktop app's browser pane (Chrome 156), this machine:

| | encoder | reranker |
|---|---|---|
| time a line, median, first set / second set | 96 / 102 ms | 195 / 187 ms |
| loading the model in the page | 0.8 s | 1.3 s |
| choices the same as the native run, line by line | 60 of 60 | 60 of 60 |

The same module under Node 22 (V8, `run.mjs`) gave the same 120 choices in 112 to 136 ms (encoder) and 203 to 268 ms
(reranker) a line. **What a page downloads once: 74 MB** (the module 7.5, the encoder 25.0, the reranker 41.7).

**What this does not say yet.** The lines were written by this desk, not gathered from people. The encoder is an
English model: of the two French lines of the first set, the pair named a wrong fact on one and "none of these" on
the other, and the multilingual encoder read the first set worse than the English one. No phone was measured. A
generative model in the page was not built: the generation path (`neural_gen.zig`) was not tried for this target.
