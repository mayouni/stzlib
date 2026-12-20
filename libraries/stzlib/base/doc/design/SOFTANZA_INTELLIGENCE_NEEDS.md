# Softanza's intelligence -- what it is for, and in what order

*Design note, 2026-11-15. The author stated the needs in three directives; this note turns them into needs that can be
checked, and an order of work. Results are in `base/test/codebench/README.md`.*

## The three directives, in their order

1. **Writing Softanza solutions in Softanza code and style** is the first need. The library carries a large corpus of
   code samples and documents, already used in practical projects. The intelligence core leads to a developer
   experience that puts that knowledge to work.
2. **Softanza is a computational-thinking platform in many domains**, its areas. The intelligence core is capable in
   each of them.
3. **Softanza is made in Africa and the Arab world** (Tunisia, Niger) and used in France. Its intelligence is fluent in
   the social, technical, cultural and linguistic contexts it lives in, and multimodal.

## Directive 1 -- writing Softanza code

**The corpus is the asset.** Every narrated assertion -- `Then(description, actual, expected)` -- is an example that
checks itself when it runs. The labels exist by the thousand, and haro.exe is the judge.

| need | what "good" means | how it is checked |
|---|---|---|
| 1.1 find the right way | the answer names what the library's own narrations use | the agent door's `find`, scored on the code benchmark |
| 1.2 write code that runs | the code prints the expected value | the code benchmark: haro.exe runs every answer |
| 1.3 write it in Softanza style | Haro's forms and Softanza's idioms (Q-chains, verb-first names, the engine helpers) | `haro check`, the code rules |
| 1.4 review and repair | each finding explained, with a fix that keeps the output | the rules re-run, the output compared |
| 1.5 move code to Haro | the moved file runs the same | `haroport` for the mechanical part, a model for the rest |
| 1.6 explain and narrate | a narration in the house style | read by the author |
| 1.7 the developer surface | the knowledge is where the developer works | the agent door first |

**Built:**
- **The Softanza code benchmark** (`base/test/codebench`): 279 tasks from the narrated suites, each tagged with its
  area, judged on haro.exe.
- **The agent door** (`libraries/stzlib/door`): `find`, `methods` and `run`, on the command line and as an MCP server,
  with an `AGENTS.md` for coding agents.

**Measured** (judged strictly, on the 150 value tasks every arm answered): a remote agent passes 102 from what it
knows, 140 reading the library's source, 136 to 141 through the door's `find` with no file read, and 147 with `find`
and `run`. Small local models pass 1 to 7 of 38 with or without the door: they have not learned the vocabulary.

**Three ways to serve it**, in this order:
- **(i) retrieval and a check loop around a model** -- the door. It needs no training, and with no model at all its
  deterministic floor (`find`, the rules, `run`) still serves a developer.
- **(ii) a small local model trained on the Haro copy of the corpus.** The local scores above are what it starts from;
  the benchmark judges it.
- **(iii) a large remote model through the door**, as an optional layer: the benchmark's ceiling and a fallback, never
  a requirement.

### Training a local model on Softanza -- the plan

**The goal it is judged by:** qwen2.5-coder 1.5B, the local coder with the best score through the door (5 of the 38
value tasks the local arms share), at least doubles that score on the benchmark's held-out tasks after training.
Below that, the training stops and the remote layer stays the ceiling.

**The material, all verified by haro.exe before it is used:**
- the code benchmark's gold -- 970 narrated checks whose two expressions run in Haro -- with every narrated file a
  benchmark task comes from held out;
- the door's index -- 45,572 definitions with their signatures and comments -- as the vocabulary;
- the narrated corpus moved to Haro by `haroport`, once two of its rewrites cover what the narrations need: names at
  a file's top level take their type letter, and a text joined to a number is converted explicitly (a sample of 19
  moved files: one runs as its original; the others stop on these two forms first);
- AGENTS.md's rules.

**The training stack, in two steps:**
1. Measure first with a LoRA adapter from llama.cpp's fine-tuning tool, built from source, on the GGUF the engine
   already loads.
2. If the adapter earns its goal, train inside the engine with the optimizer of the ggml it carries -- the engine is
   the product -- as a plane of its own.



"Capable in an area" means two things:
- **(A) writing that area's code** -- directive 1, scored per area by the benchmark's tags;
- **(B) the area's own faculty** -- reading text, reading a picture, hearing, reasoning over a table, finding a cause.

The faculties group the areas into six clusters:

| cluster | areas | what the model brings |
|---|---|---|
| text and language | string, regex, nlp, i18n, documentation | multilingual reading, morphology, segmentation, summarising |
| data and numbers | collections, numeric, tables, stats, binary | explaining and choosing; **the engine computes** |
| knowledge and agents | agents, neural, meta, governance, testing | tool use, planning, refusing over guessing, citing evidence |
| seeing | graphics, diagramming, gui, geo | reading and judging pictures, layouts and maps |
| hearing | sound | speech recognition and synthesis, local languages first |
| systems | system, concurrency, web, security, performance, files, extensibility, gpu | reading logs and errors, diagnosing, a bounded fix |

The deterministic core of each area stays the answer; the model explains, chooses and drafts. Each cluster's (B)
benchmark is therefore small: ten checkable tasks a cluster to start.

**Built: the area-cluster benchmark** (`base/test/clusterbench`), ten tasks for each of text, data, agents, seeing,
systems and hearing, the seeing tasks on ten pictures stzCanvas draws, the hearing tasks on ten recordings. On the machine itself, Nemotron Bolt E4B answers 39 of
the 40 text, data, agents and systems tasks, about 3 seconds a task; Granite 4.2 3B answers 33; SmolVLM reads 7 of
the 10 pictures at both its sizes, colours, shapes and written words among them, with which bar is tallest and which
way a line goes left to the library's own data. Hausa named as a language and a claim checked against a log are the
cells the smaller models miss together. **The engine hears**: Whisper small runs on the engine's own graph
(`engine/src/whisper.zig`), in agreement with a numpy reference reading the same file, and passes 7 of the 10 hearing
tasks -- both languages named, every number and date heard; the misses are the context's own words (`Sfax`,
`semoule`, `Softanza`). With the setting's words read first (one glossary for every recording), it passes 9 of 10:
`Sfax` and `semoule` spelled right, `Softanza` one letter off ("Softansa"). On real speakers (FLEURS, CC BY 4.0) it
hears Arabic, 5 of 5; Hausa is 0 of 5 (named Swahili, Amharic, Yoruba). **Hausa is now heard**: a Whisper small
trained on Hausa (EqualyzAI's african_voices_hausa_small, Apache-2.0), converted into the engine's form, passes 9 of 12
fresh Hausa items judged by word error rate where Whisper small passes none, and the library's `:transcribe` faculty,
measured per language, routes Hausa to it and French, English and Arabic to Whisper small (hearing-v3).

The code benchmark covers most areas today. Regex, geo, gui, gpu, sound, performance and governance get their tasks
written for them, since their narrated checks read files, devices or the clock.

## Directive 3 -- fluent in Softanza's contexts

| | Tunisia | Niger | France | technical |
|---|---|---|---|---|
| languages | Tunisian Arabic (Darija), Modern Standard Arabic, French | French; Hausa, Zarma-Songhai, Fulfulde, Tamasheq, Kanuri; Arabic | French | English |
| scripts | Arabic, Latin | Latin, Arabic (Ajami), Tifinagh | Latin | Latin |
| registers | administration, business, spoken | institutional and development work, rural and field, largely oral | business, contracts, procurement | documentation, code, standards |
| conventions | Gregorian and Hijri dates, TND | XOF, local calendars | EUR, GDPR | ISO, Unicode |

Where many people speak rather than write, the interface is voice; where paper rules, the input is a scanned form;
where the connection is weak, the model runs locally. Local first is the rule that serves all three.

**The first cells:** text in French, Modern Standard Arabic, Tunisian Darija (in Arabic and in Latin letters) and
Hausa -- understand, answer, write -- run on the local models. Speech follows the text matrix: recognition first, in
French and Hausa.

## The order

1. The code benchmark -- built.
2. The agent door, measured on the benchmark -- built, v0.2.
3. The language matrix -- built: French and Arabic are served locally; Tunisian Darija in Latin letters and Hausa are
   the cells to train for.
4. The Haro copy of the corpus, then a small local model trained on it, judged by the benchmark.
5. Ten checkable tasks per area cluster, for directive 2(B) -- built for the six clusters, hearing on the engine's Whisper.
6. Hausa hearing -- built: the Hausa model holds `:transcribe` for Hausa (hearing-v3, 9-0 at the court).

## Rulings

- **INTEL-DELEGATE-01, 2026-11-16**, the Principal in chat: "You are authorised to download the necessary staff and
  take any pending decision on mybehalf and continue". Taken under it the same day: the Arabic and Hausa recordings
  come from FLEURS' test split (CC BY 4.0), five per language, read as a stream (a few MB of 243 and 602 MB archives);
  the engine reads 32-bit float WAV; the transcription faculty is registered from a `.haro` file; Hausa hearing is
  the next rung.
- **Taken 2026-11-27 under INTEL-DELEGATE-01**, on three proposals of the Radar desk:
  - RADAR-ROUTERFIGURES-01: (a) the court is measured as a router on the area-cluster bench
    (`base/test/clusterbench/README.md`, "The court as a router"). (b) **Every cost ratio this plane publishes states
    its price basis beside it**: CPU seconds on this machine for a local model; for a priced model, list or
    promotional price and the date it was read.
  - RADAR-MEMORYMODEL-01: (a) a memory model (Quek et al., "MeMo", arXiv 2605.15156: a model trained on a corpus's
    question-answer pairs and questioned in place of retrieval) is on record as the candidate for a FIXED corpus whose
    questions cross documents; its build is 240 to 420 H200 GPU-hours a corpus in the paper. (b) It is measured, a
    small memory model against retrieval with the same main model (accuracy, hours to build, hours to absorb a changed
    document), on the event of a client corpus of that kind arriving; this plane's owner checks for that event at every
    survey of the needs.
  - RADAR-DOMAINHEARING-01: (a) the transcriber is scored on a domain's terms apart from its word error rate, with a
    general set as the guard (`base/test/clusterbench/_measure_terms.haro`). Measured the same day on a sales representative's twenty sentences: the word list read first takes term errors from 38.6% to 14.5% and moves FLEURS French by two words of 272, for 3.1 times the hearing time (`base/test/clusterbench/README.md`, "A domain's terms"). (b) A small adapter trained on a domain's
    terms is compared with the glossary prompt on the event of human dictations of that domain arriving, about twenty
    a domain; the court routes the domain to the adapter only where it measures it better. (c) A voice or a speech set
    downloaded for it follows the download bands.
- **Taken 2026-11-28 under INTEL-DELEGATE-01**, on four proposals of the Radar desk:
  - RADAR-DISTILLLANG-01: ADAPTED. (b) is the language matrix's method from now on: a change to a language's model is
    measured on held-out sentences for the target language, for a guard language before and after, and for what the
    teacher cost. (a), distilling a large model's translations of public sentences into the local model where it trails
    (Hausa and Arabizi, 37 of 50 in the matrix), is tied to the event of the Principal resuming the small-model fabric
    line; a paid teacher and the account it needs are the Principal's.
  - RADAR-FIRSTWORD-01: ADOPTED (a): every local answer path reports the time to its first word beside the time to the
    whole answer, on the client's machine; the engine's streaming generation gives the first word. (b), a micro model of
    4 to 8 words opening ahead of the court's chosen model, is measured on the event of (a) showing that model's first
    word later than one second on a client's machine, with the repair rate counted.
  - RADAR-TABMODEL-01: ADOPTED (b): every quantization this plane offers is published with the share of first choices
    that match the full-precision model, beside its task scores. (a), a browser tier through a Zig engine built for
    wasm32, is measured on the event of a client's answer path having to run in a browser or on a phone; a client's field-sales app on
    phones is that event's first candidate, and the engine's wasm32 build is the engine's own work.
  - RADAR-OCRREFERENCE-01: ADAPTED. OCRia-1 is on record as an evaluation reference only: nothing Softanza ships calls
    it, its licence bars a competing parser, and the licence files themselves are read before any run. Its q8_0 weights
    are 5.8 GB, over 500 MB, and its runner is an install: both are the download bands' third band, so the run on the OCR
    faculty's golden pages is the Principal's to allow.
- **Taken 2026-12-01 under INTEL-DELEGATE-01**, on the rows that reached this plane between 2026-11-29 and 2026-12-01:
  - AICHA-PHONE-01: TAKEN. Hearing and speech on a phone belong to this plane, as the Principal's desk ruled on
    2026-12-01. This plane chooses the models, measures them and keeps the faculty's contract; the engine's native for
    a phone is built by the Haro desk where this plane names one as the gap. First rung: the hearing models that fit a
    phone's memory (Whisper tiny and base beside small) scored on the plane's recordings for words, for a domain's
    terms and for time on four threads.
  - RADAR-MODELBUDGET-01: ADOPTED. The comparison of the placement plane with a floor, lending, parking and
    deadline-ordered wakes is written when rung MP4 opens, with what the engine's slots and its one budget already do.
  - RADAR-DBDAMAGE-01 (b): ADOPTED. A guard runs a governed agent on a store, takes the store's own difference before
    and after, and counts the runs where the agent's final report and that difference agree.
  - RADAR-INTENTCONTRACT-01: ADAPTED. A goal, the user's words quoted exactly and a scope travel with every call one
    model hands to another; the count on the court is taken on the event of an answer path with a planner and a
    separate local actor existing in the estate. The Aicha desk owns that path and is told.
  - RADAR-TOOLDOOR-01 (b): ADOPTED. A guard calls a function an agent file forbids once through every route that
    reaches a function from a file, and each route refuses it.
  - RADAR-WSPFLOOR-01: ADOPTED as the weight-space court's method from its next run: a random search at equal budget
    is the floor, and an edit is judged by running its program again on a second trained network of the same shape.
  - RADAR-DOCLINGV2-01: ADOPTED (b), the mapping of DocLang 0.9 onto the PDF reader's blocks. (a), one run of the
    500M model on the OCR court's golden pages per language, is recommended: Apache 2.0, Arabic among its most
    improved languages, and Arabic is where the court's floor stands at 5 of 8. Its weights are over 500 MB, so the
    download is the Principal's to allow. (c) follows (a).
    **(a) RUN 2026-12-01**, on the Principal's word the same evening ("yes download Granite Docling V2 and continue").
    On the golden set v2 the 500M model finds French 9 of 9, Russian 7 of 9 and Arabic 1 of 8, at 46.9 seconds a page
    on this machine's processor; the platform's reader finds Arabic 5 of 8 and the engine's model Russian 8 of 9. The
    model writes Arabic without the hamza; with that mark set aside on both sides it finds 5 of 8. The floor keeps
    Arabic, so (c), counting what the engine lacks to run the model itself, stays closed. What the model adds is the
    page's structure: headings, tables with merged cells, lists and code, each with its box. Results and method:
    `base/test/ocr/results/docling_v2/README.md`. **(b) WRITTEN**: `SOFTANZA_DOCLANG_MAPPING.md`, against DocLang
    0.10, the version published on that day.
    **(b) IN THE LIBRARY the same evening**: `StzDocLangBlocks` (`base/file/stzDocLang.haro`) gives a model's page as the
    PDF reader's blocks. Scored by the document folder's own scorer on the three documents, the native reader leads on
    text, lists and code; the model leads on tables (0.72 against 0.69) and finds every heading of the French document
    (1.00 against 0.71). The two readers' boxes agree within two grid steps on the left, top and bottom edges of 47, 48
    and 47 of 48 shared blocks. The comparison also showed the native reader's right edge running past the text on one
    document (z09), which is this plane's next correction in the reader. `base/test/document/results/doclang_v2/README.md`.
  - RADAR-TEAMMATE-01: ADOPTED (b): an agent that takes over another's work runs its tests again and compares its
    claims with its files before building on it, with a guard whose inherited work holds one planted false claim.
    DECLINED (a): the court's local models answer one question or route one request, and none holds a teammate's seat;
    the column is taken on the event of a design giving a local model that seat.
    **(b) BUILT 2026-12-01** in `base/agentic/stzFactSource.haro`: a claim taken over from another agent's saved
    memory carries the source `inherited:<agent>` (`StzAgentInherit`); the fact gate refuses an act that rests on it
    until the heir's own checker has run (`StzCheckInheritedFact`); a claim that does not hold is forgotten and
    written to the ledger. Guard `base/test/security/inherited_work_narrated.haro`: four claims, one planted false,
    and the heir performs no act on it. The guard found two defects in the knowledge graph, both corrected: a fact
    removed kept its provenance, and a fact learned again by the same source kept the time of its first learning,
    so the age rule of the fact gate judged a fresh reading as old.
  - RADAR-KUMOREL-01: ADAPTED. Kumo Relational is the candidate for predicting a column from related tables; it is
    run beside a simple baseline on the event of a client's golden set of related tables arriving.
  - RADAR-SDAIADICT-01 (b): ADAPTED. The dictionary's terms are measured as a word list for Arabic hearing by topic,
    a few dozen terms at a time, since the transcriber reads a short list and a long one costs it time (2.9 times for
    the long list of 2026-11-27). It is an internal measurement, on the event of twenty recorded Arabic sentences
    that use those terms existing; no list derived from the dictionary is published before its terms of reuse are known.
  - RADAR-LOOPMODEL-01 and RADAR-NEMODECISION-01 wait on their events, which the Radar desk checks; this plane
    measures each on its event. An 8B model's weights are over 500 MB, so that download is the Principal's to allow.
- **Taken 2026-12-02 under INTEL-DELEGATE-01**:
  - RADAR-AGENTERGO-01 (a): ADAPTED. Of the four rules a program can check, two are checks of what an agent's run
    already leaves behind, and are built as code rules in the unified rule shape, so `stzRuleReport` reads them: an
    irreversible act with no approval recorded beside it in the security ledger (`agent.act`, `reversibility.refused`),
    and a claim the agent reports whose fact carries no `:source` in its memory. The other two, a plan announced before
    the first action and missing information named rather than invented, are about what an agent says to a person,
    and the override rate counts a person's corrections. All three are taken on the event "an answer path where an
    agent proposes to a person and the person corrects or accepts it exists"; the Aicha desk owns that path. Owner of
    the two rules and of the event: this desk.
    **Corrected the same day, before building**: both checkable rules already hold by construction, so no new check
    is built. An agent composed by a language model runs at the `sandboxed` posture, which performs reversible work
    only, and an `external` one no irreversible work: `StzPostureReversibilityRefusal` refuses the rest at the agent
    file (`stzAgentDeclaration`) and at the commit (`stzGovernance`), so an irreversible act needs in-process code a
    person wrote, and a model can only propose it. And every fact an agent learns carries its `:source` by default
    (`stzAgentMemory.LearnXT`), a model's field reads `model:<agent>` and an inherited claim `inherited:<agent>`, and
    the fact gate refuses an act resting on an unchecked one (`base/agentic/stzFactSource.haro`). What stays open is
    what an agent says to a person, on the event above.
  - RADAR-VOXTRALAR-01: ADOPTED and measured. The Principal approved the download (relayed by stzradar, 2026-12-02 10:20)
    and chose in this desk's chat how it runs: "option 2, build llama.cpp from source and continue". llama.cpp b12283 was
    built from its source with Zig in a folder of its own. On the court's 15 FLEURS Arabic recordings Voxtral's 4-bit
    copy makes 3.7% character errors (1.7% with the hamza and the short-vowel marks set aside), against 8.1% for Whisper
    small and 13.6% for Whisper base, at 1.4 times small's time on the CPU and 3.2 GB on disk
    (`base/test/clusterbench/README.md`, last section). It is the court's strongest Arabic hearer; the dialect sets wait
    on recordings of them, and an engine path for it is weighed against its size when a client needs Arabic hearing.
  - RADAR-SIROCCO-01: measured, for research. The Principal approved the 4.27 GB download in chat on 2026-12-19
    ("Yes, download", relayed by stzradar as RADAR-SIROCCO-02 (a)) and asked for the comparison ("Yes, run it").
    On the same 15 FLEURS Arabic recordings, Sirocco-ASR-v1 with numbers written as digits makes 3.4% character errors
    (1.2% with the marks set aside) and 13.2% word errors (4.5%), against Voxtral's 3.7% (1.7%) and 13.9% (6.1%); with
    its default, numbers as words, 5.3% characters (`base/test/clusterbench/README.md`, the Sirocco section). It
    needs 11.6 GB in float32 on the CPU. Its weights are CC BY-NC 4.0, so Voxtral (Apache 2.0) stays the hearer a
    product can ship; Sirocco is the court's measure of what a dialect-trained hearer reaches, and commercial use waits
    on AI71's permission (RADAR-SIROCCO-02 (b), the Principal's).
  - RADAR-FIRSTWORD-01 (b): measured and EXCLUDED from the answer path. Qwen3 0.6B wrote the first 4 or 8 words of
    24 everyday answers and Granite 4.2 or Bolt continued them (`base/test/clusterbench/README.md`, the section on the
    opener). The first words come 0.8 to 0.9 s sooner. The answer then pauses 0.6 to 1.0 s, the chosen model's
    words come later than alone, and 1 to 3 answers of 24 keep a claim the chosen model itself would not make
    (3 of 24 at 8 words, one of them "Charging a laptop overnight is generally not safe."). The chosen models are not
    put behind an opener.
- **Ruled by the Principal in chat, 2026-12-10**: RADAR-NUQTA-01's download -- "I approve Nuqta's sownload". The
  Arabic OCR model Nuqta 0.8B (Apache-2.0, read on its card and its LICENSE file at revision 65f1372a), 4-bit, with its
  image part: 765 MB, over the 500 MB band.
- **Taken 2026-12-10 under INTEL-DELEGATE-01, on five proposals of the Radar desk of the same morning**:
  - RADAR-NUQTA-01: ADOPTED. Its weights' licence is Apache-2.0. It runs on the llama.cpp built from source here, with
    the settings its card gives (2.4 megapixel pages, greedy, thinking off), on the OCR faculty's golden pages, its
    vowel marks scored apart. The download was the Principal's (above).
  - RADAR-QWEN4-01: DECLINED. The engine's decoder runs dense attention stacks and refuses, by design, a mixture of
    experts and layers of another kind (`neural_gen.zig`, the generator's detection). Qwen4-35B-A3B needs four pieces
    the engine has not: the routing of 256 experts, Gated DeltaNet layers (the vendored ggml has the operation, the
    decoder does not), sparse attention and an n-gram embedding. A 4-bit copy is about 20 GB, against a machine of
    31.6 GB. The engine's small-model line is paused by the Principal; a model of this size is not its next piece.
  - RADAR-MEDGEMMA2-01: ADOPTED as a row of the small-models survey (health), with its terms and its sandbox. Its
    weights are gated behind accepting Google's terms, a click-through, so its download is the Principal's at any size.
  - RADAR-ENGINEPROTOCOL-01: ADOPTED for every engine-to-engine measurement (`base/test/clusterbench/README.md`):
    the same file, alternated sessions and medians of three or more, the greedy output hashed, the KL divergence of
    the probabilities, the gaps beside the gains.
  - RADAR-PROCEDURE-01 (b): ADAPTED. A journal of the MODEL calls in the agent's loop: each call's prompt hashed and
    its answer kept, so a run that restarts reads the answer instead of asking again, and a run replays the same. Tool
    calls are not journaled: a skill is the agent's own code, its effects pass governance and are written in the
    security ledger already. It is the design the Aicha desk already runs (a model's letter is a line of the
    conversation). Owner: this desk. BUILT 2026-12-16: `base/neural/stzModelJournal.haro` (StzOpenModelJournal,
    StzOpenModelJournalKeyedBy, StzCloseModelJournal, StzModelJournalReport). It covers StzGenerate, StzGenerateXT,
    StzOptionProbabilities and a stzNeuralChat turn, so StzAskModel and stzLLMFunction too; the key is a SHA-256 over
    the kind of call, the ambient caller, the model (file name, size, architecture), the settings and the prompt; each
    line is chained to the one before (HMAC-SHA-256 under a key named by an environment variable, when keyed). The
    report counts the calls a caller decided again -- the ceiling of what RADAR-DECIDEDREUSE-01 can save. Guard
    `base/test/neural/model_journal_narrated.haro`, 57 assertions on smollm2-135m.
- **Taken 2026-12-10 under INTEL-DELEGATE-01**:
  - AICHA-ATELIER-SLM-01 and RADAR-TABMODEL-01 (a): MEASURED. The event of 2026-11-28 ("a client's answer path having
    to run in a browser") came with the Aicha desk's need of 2026-12-03. On the task of Aicha's program (name what a
    person's line means among lettered choices), two models that must agree -- the encoder all-MiniLM-L6-v2 and the
    reranker jina-reranker-v1-turbo, 64 MB -- give 21 right answers and 2 wrong facts on a fresh set of 30 lines,
    against 19 and 2 for Qwen3 0.6B (378 MB), under a rule written before the set was run. The engine's own encoder,
    built for WebAssembly (7.5 MB, one thread), runs both in a browser page: 96 to 195 ms a line in Chrome on this
    machine, every choice the same as the native run. English lines only; no phone measured
    (`base/test/clusterbench/README.md`, the section on naming a line). Granite 4.0 1B reads best (24 right) and is
    no page's model at 1.66 GB.

- **Ruled by the Principal in chat, 2026-12-02**, on the two questions this desk had left open:
  - RADAR-OCRREFERENCE-01: "OCRia-1: yes". The 5.8 GB download and one run on the OCR faculty's golden pages, as an
    evaluation reference only. Its licence (read before the download, from the published package) names evaluating and
    benchmarking the model, results published, among its research purposes, which every size of user may do. The
    package is two llama.cpp files, so it runs on the llama.cpp this desk built from source that morning and nothing is
    installed. The weights are deleted after the run.
    **Measured the same day** (`base/test/ocr/results/ocria1/README.md`): on the seven golden pages it finds French
    9 of 9, Arabic 6 of 8 (8 of 8 with the vowel marks set aside; no word misread) and Russian 9 of 9, the best of
    every reader measured, at 263 seconds a page, 5.6 times Granite Docling V2. It stays a reference: the faculty's
    readers are measured against it, and nothing Softanza ships calls it. Weights deleted after the run.
  - HAUSA-PUBLISH-01: "Add it" -- choice (a). The converted Hausa hearing model gets the catalogue's tenth repository
    row, `softanza/whisper-small-hausa-ggml`, beside the nine of MP3b, so it goes up with them when the upload runs
    (MP3B-UPLOAD-01, which waits on a signed-in Hugging Face account). The Principal tests it in a current project
    meanwhile, from the converted file on this machine.
