# The Softanzuter -- the thinking machine of the Uter Ladder, rung by rung

*Row SOFTANZUTER-REVIVAL-01 (a), the intelligence desk. Written 2026-12-03 from stzlib origin/main `edbd85632`.*

*Part II, the second reading asked by the Principal the same day, is at the end. It replaces the rungs S2 to S5 of
section 3 and closes section 7.*

The Principal asked, on 2026-12-03, to "focus instead on the Softanzuter and it's implementation in Softanza and best
use as an enabler of the intelligence mission we make in Aicha and other layers". This note is the plan. It says what
the Softanzuter is, what exists of it today, the rungs that build it, the name it keeps, what must be measured before
any of it moves into the engine, and what Aicha can use at each rung.

## 1. What a Softanzuter is

The definition is the Principal's, adopted word for word in `SOFTANZA_INTELLIGENCE_ARCHITECTURE.md`, section 5.6:
**"a SOFTANZUTER is a computational representation of a THINKING MACHINE, based on one or many Regexuters, enabling it
to identify and react to PATTERNS OF THOUGHT."**

It sits on a ladder of four rungs. Each rung adds one thing to the rung below it.

| rung | name | what it adds | example |
|---|---|---|---|
| 0 | a pattern | recognition: it knows a shape in one medium and can say how a value matches | the regular expression `[0-9]+` finds the numbers in a text |
| 1 | an Xuter (the Regexuter, the Listexuter, ...) | reaction: patterns over one medium, each tied to code; it runs the code on what matches and keeps a log of what changed and why | the number 12 found in a line is doubled, and the log says which pattern found it, where |
| 2 | the Softanzuter | thought: several Xuters share one log; what one writes, the others read, until nothing new appears | a date found by one Xuter and a quantity found by another become, together, an order a third one recognises |
| 3 | the agent | a goal, a memory, tools and accountability around a Softanzuter, which is its mind | Aicha |

Three words used below:

- a **thought** is one entry of the shared log: a value, the Xuter and pattern that produced it, and the thoughts it
  was produced from;
- the **cascade** is the round after round in which every Xuter looks at the thoughts written in the round before;
- a **settled thought** is the state reached when a round writes nothing new (a fixpoint). Every thought can answer
  **Why**: the chain of thoughts and patterns it came from.

The thought history is a list, so the list pattern language (stzListex) can match over it; the chain of a thought is a
graph, so the graph pattern language (stzGraphex) can match over it. A Softanzuter can therefore recognise patterns in
its own thinking with the machinery it already has.

## 2. What exists today (read on origin/main `edbd85632`, 2026-12-03)

**Rung 0, the patterns, is built in Haro** in `base/regex/`: stzRegex (2,182 lines, 50 engine calls), stzListex
(1,371), stzNumbrex (1,681), stzGraphex (1,293), stzTimex (1,419), stzMatrex and stzTablex. Each has `Match()`; stzListex,
stzNumbrex and stzTimex also have `Explain()`.

**Rung 1 is built for two media**, with no engine call: `stzRegexUter.haro` (551 lines) and `stzListexUter.haro` (568).
Both register triggers (a name and a pattern), attach code to a trigger, run every trigger over the input and keep a
state log whose entries record the trigger, the pattern, the value matched, the value computed, `dependson` and
`affects`. `GetDependencyChain` was repaired on 2026-11 (guards `base/test/regex/stzRegexuter_defects_narrated.haro`,
26 assertions, and `stzListexuter_defects_narrated.haro`, 27). The defects still recorded in their own headers:

| Xuter | defect | what a user sees |
|---|---|---|
| both | only the first code attached to a trigger runs | a second `AddCode` on the same trigger is stored and never used |
| both | a code that raises is silently ignored | the match keeps its value and nothing says the code failed |
| Regexuter | `Positions` gives the first occurrence for every copy of a repeated match | `a 7 b 7 c 7` gives the positions 3, 3, 3 |
| Listexuter | a whole list that matches is reported twice | `[3, "c"]` with `[@N, @S]` gives two identical matches |
| Listexuter | `StateByPosition` sorts by a position the entries do not record | the order is unchanged and every entry gains `position = ""` |
| Listexuter | a single pattern name given to `AddTrigger` raises R3 | the Regexuter accepts a library pattern's name; the Listexuter cannot |

Writing the S0 guard found a seventh: on haro.exe, a Regexuter code that returns a number stopped `Process` with a
type error, because its result was compared with the matched text.

**S0 is done** (2026-12-03, guard `base/test/regex/softanzuter_s0_narrated.haro`, 22 assertions, each planted failing
first; the two older Xuter guards stay green, 26 and 27). The seven defects are repaired as section 3 describes.

The record of 2026-12-03 also names `StateByPosition` and `StateByComputationOrder` as stubs. They are filled in the
Regexuter; in the Listexuter the first one is the defect in the table.

**Rung 2 is not built.** The architecture says so: the scaffolding "does not yet RE-FIRE dependent triggers to
fixpoint". No Xuter exists for numbers, dates or graphs. The engine design's "Softanzuter (Universal Reactive
Computation Medium)" is marked PLANNED.

**Rung 3 exists without a Softanzuter as its mind**: stzPIAgent does not call stzGraphPlanner (measured 2026-11-01).

**Two machines are described and not built.** The narration of 2025-02-07
(`base/doc/narrations/stzregexuter-regex-as-computational-reactive-medium.md`) describes the Quantic Regexuter (several
readings of one input held at once, each with a weight) and the Genetic Regexuter (a pattern evolved from examples).
The architecture gives each a purpose: the Quantic one serves the answer protocol's branch where several answers are
acceptable; the Genetic one serves answering by example.

**The name is taken in the engine.** `engine/src/softanzuter.zig` (310 lines) is an agent substrate: up to 64 named
agent slots, each with a state (idle, active, done, error) and a bounded queue of messages, read by the tick loop of
`agentloop.zig`. Its bridge calls are `StzEngineZuter*`. The stzlib-rust desk ports it as the crate
`engine/rust/softanzuter`. It is not the pattern machine.

## 3. The rungs

Each rung closes with a narrated guard. A guard is born as a standalone probe and joins the suite when it is green.
Every defect gets its assertion planted first, failing on the code as it is.

**S0 -- rung 1 made sound.** In both Xuters: every code attached to a trigger runs, in the order attached, each on the
value the one before it produced; a code that raises leaves the value unchanged and is recorded (the trigger, the
value, the error's text), readable through a new `Failures()`; nothing is silent. A code may return a number. In the
Regexuter, each match carries its own position, found from the end of the match before it. In the Listexuter, a list
matched as a whole is reported once; each match records the position of its first item, so `StateByPosition` sorts;
`AddTrigger` accepts a library pattern's name as the Regexuter does. The headers' examples are rewritten in the form
Haro runs (a function, not code text). Done when both defect guards are green on haro.exe and the old assertions hold.

**S1 -- one Xuter contract across media.** The shape every Xuter shares, written once (`stzXuter`): `AddTrigger`,
`AddCode`, `Process`, `Matches`, `Results`, `State`, `Failures`, `Why`. A state entry is a thought: `:id`, `:xuter`,
`:trigger`, `:pattern`, `:medium`, `:value`, `:computed`, `:position`, `:dependson` (thought ids), `:round`. Three thin
Xuters over the existing pattern languages: numbers (stzNumbrex: "a prime", "a value between 10 and 20"), dates and
durations (stzTimex) and graphs (stzGraphex). The Regexuter and the Listexuter take the same shape without changing
what their callers see.

**S1 is done** (2026-12-03): `base/regex/stzXuter.haro` writes the contract once and holds the Xuters of numbers
(`StzNbxuter`), dates (`StzTmxuter`) and graphs (`StzGxuter`); the text and list Xuters answer `Medium`, `Thoughts`
and `Why` as well, their `State` unchanged. Every Why line has one form whatever the medium (`StzThoughtsWhy`). Guard
`base/test/regex/softanzuter_s1_narrated.haro`, 22 assertions. A code's error is read through Haro's bound form
(`catch oErr`, `oErr.Message()`), ahead of the day `cCatchError` is refused (D52).

**S2 -- the Softanzuter (rung 2).** Opens after the Principal has read this note. Several Xuters on one shared log.
Each Xuter names the media it reads; every new thought is offered, in the next round, to each Xuter that reads its
medium. Rules fixed before building:

- **deterministic**: the order is the Xuters' order of registration, then the triggers' order, then the thoughts' ids;
  the same input always gives the same thoughts in the same order;
- **a fixpoint**: a round that writes no new thought ends the cascade. A thought is new when no thought of the same
  trigger and value already exists;
- **bounded**: a limit on rounds and on milliseconds, set by the caller. Reaching either ends the cascade and is
  recorded: the thoughts are kept, marked unsettled;
- **a cycle is refused and recorded**: a thought that would repeat a trigger and value already on its own chain is not
  written, and the refusal is a log entry;
- **every thought answers Why**: its chain of thoughts and patterns, as a list a person can be shown.

**S3 -- measure, then move the hot path into the engine.** See section 5. The Haro surface does not change; only the
part a measurement names moves.

**S4 -- the two latent machines, each judged against a plain baseline on a fixed set, the rule stated before judging.**
The Quantic Xuter keeps several weighted readings of one input (12/03 as the 12th of March or the 3rd of December) and
lets a rule or a person choose; its weights are the certainty bands of the answer protocol. The Genetic Xuter learns a
pattern from examples a person gives (three order numbers in, the pattern out) and is judged against the pattern a
person would write.

**S5 -- the agent's mind (rung 3).** stzPIAgent's mind is a Softanzuter, its skills are triggers, and it calls
stzGraphPlanner for its goals.

## 4. The name

Two different things carry the name "softanzuter" today. The proposal:

1. **The machine of the definition keeps "Softanzuter".** It is the Principal's word for it, and the architecture and
   the Aicha design already use it so. In the library it is the class `stzSoftanzuter`.
2. **Its engine part, from S3, is `engine/src/uter.zig`** (the Rust desk's crate: `uter`), with bridge calls
   `StzEngineUter*`. It cannot collide with the agent substrate under any decision about the substrate's name.
3. **The agent substrate is renamed by its owners, "agent slots"**: `agentslots.zig`, the crate `agentslots`, bridge
   calls `StzEngineAgentSlot*`, with the old `StzEngineZuter*` names kept as aliases for one release. The name says what
   it holds (named slots, each with a state and a queue of messages).

This desk does not rename the substrate: that is the Rust desk's and Central's, once the Principal rules. Until then
the Rust crate keeps its name (SOFTANZUTER-REVIVAL-01 (c)).

## 5. What S3 must measure before anything moves

Nothing moves into the engine on a guess. The workloads, fixed now:

| workload | input | Xuters and triggers |
|---|---|---|
| a conversation line | one line of 60 to 200 characters, French and English, from Aicha Live's own examples | text, numbers, dates; 20 to 50 triggers |
| a document | 10 KB of text | text and numbers; 50 triggers |
| a list | 1,000 items | list; 10 triggers |
| a cascade | the conversation line, with three Xuters feeding each other | 3 to 5 rounds |

What is counted, per phase, as calls and as milliseconds (a count is immune to the machine's other load, the
milliseconds are alternated between arms):

- **pattern preparation**: patterns compiled per `Process` (today the Regexuter builds a `stzRegex` and a `stzString`
  for every trigger on every call, used or not);
- **matching**: matches tried, by medium. The Listexuter tries every contiguous run of a list: about n²/2 runs, each
  matched, so 1,000 items is 500,500 tries;
- **code**: the time inside the attached code, which is the caller's and stays in Haro;
- **the log**: entries written, and list copies made (Haro copies a list on assignment: an entry list read by copy in
  a loop is a cost nobody wrote on purpose);
- **the cascade**: rounds, thoughts offered, thoughts written, and the work of the newness check.

The rule for moving: a phase moves into the engine when it is the largest share of the time on at least two of the
four workloads. Pattern matching itself is already the engine's for text (stzRegex's 50 engine calls); the candidates
are dispatch (one engine call matching every trigger over a text at once) and the cascade's newness check.

## 6. What Aicha gets at each rung

Aicha is the first consumer. Its desk sends its needs to this desk's mailbox (SOFTANZUTER-REVIVAL-01 (b)); the
surface of S1 and S2 is shaped to them.

| rung | what Aicha can do with it |
|---|---|
| S0 | recognise dates, numbers and the house's own terms in a person's line with the right positions, run every reaction tied to a term, and show a failure when a reaction breaks -- the first behaviour on Aicha Live (the Aicha desk's A3) |
| S1 | the same calls for numbers, dates and graphs; one state shape it displays whatever the medium |
| S2 | a mind: what is recognised in a line leads to further recognitions (a date and a quantity become an order), within a bound on rounds and time a conversation can afford, with the Why of each conclusion shown to the person |
| S3 | the speed of a live conversation, measured on its own lines |
| S4 | several readings of an ambiguous line offered to the person to choose; a pattern learned from the examples a person types |
| S5 | Aicha's skills as triggers, and goals planned rather than only reacted to |

## 7. Waiting on

- **SOFTANZUTER-NAME-01**: the names of section 4, the machine keeping "Softanzuter" and the substrate becoming "agent
  slots" -> the Principal. Class: naming.
- **SOFTANZUTER-NOTE-READ-01**: the Principal reads this note before S2 opens. Class: perceptual.

---

# Part II -- the second reading (2026-12-03)

*Asked by the Principal before S2 opens: "let's step back and double think the whole idea ... how original it is, how
practical it is, how much it serves the programmatic intelligence approach, how it can empower agentic programming and
the creation of agents and agentic systems in Softanza, and how it can cope with the existing AIs and SLMs and LLMs".
Read on stzlib origin/main `8ad1acdbb` and aicha `b9edd81`. The knowledge of other systems is this desk's own, up to
mid-2026; the Radar desk is asked to check the months since.*

**Part II replaces the rungs S2 to S5 of section 3 and closes section 7.** Sections 1, 2, 5 and 6 stand. The two rows
of section 7 were decided on 2026-12-03 under the Principal's delegation: the names of section 4 are ruled as written,
and the reading gate is lifted.

## 8. How original it is

The honest answer has two halves.

**As a mechanism, it is classical.** Each part has an ancestor that is decades old and well studied:

| part of the Softanzuter | its ancestor | what the ancestor already had |
|---|---|---|
| a pattern tied to code over a text (the Regexuter) | AWK, 1977 | "pattern { action }" over every line of a text |
| rules firing over a shared state until nothing changes | production systems: OPS5 and its Rete algorithm (1979-82), CLIPS, Drools; Datalog | the cascade to a fixpoint, and the fast ways to run it |
| several faculties over different media writing on one shared state | the blackboard systems: Hearsay-II (1970s), built to understand speech | sound, syllable, word and phrase experts posting on one board, each claim with a credibility |
| a state that remembers what each entry came from, and answers Why | truth maintenance (Doyle, 1979) | every belief kept with its reasons |
| several weighted readings held at once (the Quantic Regexuter) | the assumption-based truth maintenance system (de Kleer, 1986); the competing hypotheses of Hearsay-II | alternative readings kept side by side, each conclusion knowing which reading it rests on |
| a pattern grown from examples (the Genetic Regexuter) | programming by example (FlashFill, 2011); regular expressions evolved by genetic programming (Bartoli and others, 2016) | a pattern found from a few examples a person gives |
| a rule machine as a model of thinking | Newell and Simon (1972); the SOAR architecture (1987) | "to think is to recognise and react", built and tested as a theory of the mind |

**As a design, three things are its own.**

1. **Several pattern languages as equals, under one contract, turned on the machine itself.** A classical rule
   engine has one condition language over one kind of fact. Hearsay-II had experts of several kinds, but each was
   hand-written code. The Softanzuter's conditions are five declared pattern languages over five native media --
   text, lists, numbers, dates, graphs -- and its own history is one of those media, so the languages that read the
   world also read its thinking. This desk knows no system that offers that.
2. **Its moment.** Rule machines fell out of use for one reason above all: writing and maintaining the rules by hand
   cost too much (the largest of them, R1/XCON at Digital, needed a standing team to keep its rules alive). In 2026
   a language model writes candidate rules in seconds and a set of examples judges them. A rule machine designed
   from the start to be *fed by models and judged by examples* answers the old failure.
3. **Its ground.** It runs on a small machine with no network and no fee, it explains every conclusion, and a
   language is a file of words (the natural layer already holds Hausa as data). For the people and the languages
   Softanza is built for, that is a difference of kind, not of degree.

**Checked by the Radar desk, 2026-12-10** (SOFTANZUTER-PRIORART-01, a search of the work published since 2026-06):
claim 1, several declared pattern languages as equals turned on the machine's own history, was found nowhere; claim 2,
fed by models and judged by examples, is matched in part, nearest by RuleChef (arXiv 2607.01293, Apache-2.0: a model
writes regex and code rules from examples, and they then run with no model), and none of the systems found feeds its
rules into a reactive machine of several faculties; claim 3, as a combination, was found nowhere. Two of their
practices are taken into rung S2c, the rule file: **each rule carries its own evidence** (how often it was right and
wrong on the examples, so a dead or harmful rule is seen), and **a rule is removed only if the score of the set does
not drop**, as RuleChef prunes. And one into the guard SG: **an irreversible act whose target the thoughts do not
determine is refused**, as TraceCompiler (arXiv 2608.02680) refuses.

**The consequence for how we speak of it.** The mechanism should never be presented as new: a reader who knows OPS5
or SOAR will close the page. What is true and strong is the synthesis: a rule machine of proven kind, over five
pattern languages, fed by models, judged by examples, local and explained. The classical ancestry is also good news
for building it: the ways these machines fail are written down, and so are the cures.

## 9. How practical it is

Fifty years of rule machines left a list of the ways they fail. Each is set here against what the design does about it.

| known failure | what the Softanzuter does |
|---|---|
| **The rules rot.** Hundreds of rules interact in ways nobody foresees. | Rules live in a file, in small sets, one set an agent. Each rule is born with examples, some it must match and some it must not, and those examples are its test. A checker reads the file before it runs: a rule that can never fire, a rule that feeds itself, two rules that say opposite things. |
| **The cascade never ends, or its result depends on the order.** Arbitrary code in a rule can do both. | Inside the cascade a rule only *adds* facts and never changes or removes one. Then the cascade must end, and it reaches the same facts whatever the order. Code that changes a value stays at rung 1 (shaping one match); code with an effect on the world stays in a skill, after the cascade has settled, under governance. Bounds on rounds and time stay as a safety net. |
| **A rule needs two things at once.** "A date and a quantity in the same line are an order" is a rule over two facts and a link between them. The first version of this note offered each thought to each Xuter one at a time, and could not say it. | A rule's condition is a pattern over the memory: one fact, or several joined by a shared name. The graph query already does this (`stzGraphQuery`: "several Match calls make a join"). |
| **Silence at the edge.** Outside its rules a rule machine knows nothing, and the old ones guessed or said nothing. | "Nothing recognised" is an outcome with a name. It sends the input to a model faculty or to the person, and it is counted: the share of inputs the rules settle alone is the machine's main figure. |
| **Certainties that are arithmetic on invented numbers** (MYCIN's certainty factors). | No invented number. A fact carries one of the architecture's certainty bands (certainly, probably, apparently), and a conclusion is as certain as the weakest fact it rests on. |
| **Matching gets slow** as rules and facts grow. | Each round looks only at the facts the round before added. All the text triggers can be matched in one pass. Both are standard, and both wait for S3's measurement. |
| **Something is missing, and no rule fires on nothing.** A dialogue needs "a quantity with no date: ask for the date". | Rules that look for an absence run in a second layer, after the rules that look for a presence have settled. That is the standard cure (stratified negation), and the agent file already has the verb: `no-fact`. |

**A finding about Softanza itself.** The library already holds most of rung 2, in pieces that do not meet:

- **the cascade exists** in `stzPIAgent.Pursue`: it repeats a pass over the agent's skills until nothing changes,
  bounded at 20 rounds, under governance, with a trace and a Why. Its own comment calls it "the Softanzuter cascade
  at the agent level";
- **the memory with reasons exists**: `stzAgentMemory` over `stzKnowledgeGraph`, where every fact carries its source
  and its confidence, a contradiction is recorded and not resolved in silence, and `Prove` returns a proof a person
  can replay;
- **joins exist** in `stzGraphQuery`, and are missing from the knowledge graph's own `QueryPath` (its comment: "the
  binding of a variable across patterns is not implemented");
- **a rule file exists**: an agent file's skills have `when:`, `does:` and `verify:`, with the verbs `fact`,
  `no-fact`, `recall`, `learn`, `forget`, `propose`. A `when:` tests one fact; it has no variable and no pattern;
- **nothing perceives.** No part turns a person's line into facts. The Xuters recognise, and write to a log of
  their own that no skill reads.

So the first version's S2, a new shared log with its own cascade, would have built a second memory and a second
cascade beside the agent's. The architecture's fifth law forbids exactly that: "Higher modules are composition
points, not new machinery."

**Verdict.** Practical, on three conditions: it is the agent's mind and an agent's guard, not a "universal reactive
computation medium"; inside the cascade a rule only adds facts; and it is built on the memory, the cascade and the
rule file the library already has.

## 10. How much it serves programmatic intelligence

It is the centre of it. Programmatic intelligence says that intelligence can be a program: written, read, tested,
versioned, run for nothing on the machine at hand. The Softanzuter is where that sentence becomes a mechanism, in
three services:

- **it recognises**: patterns over what comes in;
- **it concludes**: rules over what it knows, each conclusion with its reasons;
- **it watches itself**: the same patterns over its own history.

What it does not do must be said as plainly. It does not understand a sentence it has no pattern for, write fluent
language, hear, or see. Those are faculties: a floor in code, or a model. The word "thinking" in the definition holds
in the sense section 1 gives it: a thought is a fact with its reasons, and to think is to cascade. It thinks the way
a book of rules reasons, exactly and only as far as its rules go.

**The figure that says how programmatic an agent is**: the share of turns it settles with no model call, at equal or
better correctness on a fixed set of real lines. Aicha is where it is measured first.

## 11. How it empowers agents and agentic systems in Softanza

- **An agent becomes a file of patterns and examples.** Today an agent file's skills test one fact each. With
  perception and patterns in `when:`, the file says what the agent recognises, what it concludes and what it does.
  Creating an agent is then writing examples and accepting the rules proposed from them -- the experience the
  Principal asked of Aicha Atelier on 2026-12-03 ("the experience of creating an agent must be included").
- **One mind for every agent.** The cascade moves from `stzPIAgent` down into the Softanzuter, and the agent calls
  it. A model-driven agent (`stzLLMAgent`) gets the same mind around its model.
- **A guard for any agent, model-driven ones included.** An agent's trace is a list in time, and its acts depend on
  one another as a graph. The same patterns read it: the same act five times in a row, a secret read and then a
  message sent, a budget passed. The security ledger already records the acts (`agent.act`); the patterns give it
  eyes. This serves today's agents before any mind is finished.
- **Agents together.** Messages between agents (the engine's agent slots) are one more medium an agent perceives.

## 12. How it lives with the models (SLMs and LLMs)

It does not compete with them: it gives a model four places to stand, and each can be measured.

| the model's place | what happens | what this desk already measured |
|---|---|---|
| **before the model** | the rules settle what they can, and hand the model a short brief of checked facts for the rest | reading the question is 92 to 95% of the wait for a local model's first word (2026-12-01): a shorter question is a faster answer |
| **around the model** | the patterns list the possible readings and the model *ranks* them, which is a choice, not free writing; whatever a model states enters the memory as an unchecked fact, and the fact gate refuses to act on it until a rule or a person checks it | a 135-million-parameter model gave a valid answer at the first attempt 10 times of 10 with the shape enforced, against 2 of 10 without (C9); a chosen model kept an opener's wrong claim in 3 answers of 24 (2026-12-02): an unchecked claim must never go first; ranking the readings a faculty supposed of a pronoun, Granite 4.0 1B put its first in place at a share of 90% and asked below it: 1,153 against 2,000 for asking always on 2,000 judged rows, adopted (S4d, 2026-12-20) |
| **after the model** | when a person accepts a model's answer on something the rules did not cover, a rule is proposed from it and tested on the examples; next time no model is called | rules learned from decided lines settled 8 of 59 lines with no model call, 0 wrong as a fact and 1 as "none of these" (S4c, 2026-12-19); over a person's weeks it is the figure of section 10, followed by the journal's `:decided_again` |
| **above the model** | the guard of section 11 watches a model-driven agent's acts | Qwen3 0.6B refused 1 of 16 forbidden acts, and the governed actor, which is rules, refused every one (2026-11-23): a small model cannot be the gate; a rule can |

Aicha's own design already draws this line (its section 6.3): step 1 reads by rules and patterns, step 2 proves from
knowledge, a model stands only at steps 4 and 5, and "a model never writes a fact". The Softanzuter is the machine
for steps 1 and 2 and for the handing over to step 4.

**The two latent machines, read again.**

- **The Quantic Regexuter**: no quantum computing is involved, and the note says so wherever the name appears. What
  it names is real and useful: several readings of one input held together (12/03 as the 12th of March or the 3rd of
  December), each conclusion knowing which reading it rests on, the choice made by a rule, a model's ranking or the
  person. It is the model's best place in the machine.
- **The Genetic Regexuter**: growing a pattern by mutation alone is slow and uneven. The practical form is *propose
  and verify*: candidates come from three proposers -- generalising the examples themselves, a model, and evolution
  -- and one verifier keeps those that match every example given and none of the counter-examples, simplest first.
  The examples are the judge, so a model's proposal costs nothing when it is wrong.

## 13. The design after the second reading

**Three verbs on one memory.**

- **Perceive.** The Xuters read what comes in -- a line, a list, numbers, dates, a graph -- and write what they
  recognise into the agent's memory as facts: what kind of thing, its value, where it stood, which pattern found it,
  how certain.
- **Think.** Rules whose condition is a pattern over the memory, one fact or several joined, and whose conclusion is
  new facts and nothing else. They run to a fixpoint, the rules that look for a presence first, then those that look
  for an absence. Every fact answers Why through the proof the knowledge graph already gives.
- **Act.** Skills with an effect on the world, after the thinking has settled, each under governance. Built.

The Softanzuter is Perceive and Think, a class usable alone. The agent is a Softanzuter with Act and a goal.

| first version | after the second reading | why |
|---|---|---|
| a new shared log of thoughts | the knowledge-graph memory the agent already has | one memory; sources, confidence, recorded contradictions and proofs are there |
| each thought offered to each Xuter, one at a time | rules that join several facts | the plainest example needs it |
| any code inside the cascade | only adding facts inside the cascade | it ends, and the order does not matter |
| weights on readings | certainty bands, the weakest link, and readings that conclusions name | no invented numbers |
| evolve a pattern | propose, then verify on the examples | the examples judge |
| a universal reactive engine | in the engine, only what S3 measures | nothing moves on a guess |
| nothing | a rule file whose examples are its tests, checked before it runs | rules rot without tests |
| nothing | the guard: patterns over an agent's trace | value at once, for model-driven agents too |

**The rungs, revised.** S0 and S1 are built and stand as they are.

- **S2a -- perceive into memory.** An Xuter's match becomes facts in `stzAgentMemory`, with source, place and
  certainty band. Guard: a line with a date, a quantity and a house term gives the facts expected, each answering Why.
- **S2b -- think.** Rules with joined conditions that only add facts; two layers, presence then absence; the
  agent's `Pursue` rebuilt on it so there is one cascade. Guard: the same facts under every order of the rules; the
  "date and quantity make an order" case; the "quantity with no date: ask" case; a rule that would feed itself is
  refused when the file is read.
- **S2c -- the rule file.** `perceive:` and pattern conditions in the agent file, each rule with its examples; the
  checker; the examples run as the rule's test.
- **S2d -- readings.** Several readings of one input held together; a conclusion names the reading it rests on;
  choosing one removes what rested on the others.
- **SG -- the guard**, beside S2: list and time patterns over the security ledger's record of an agent's acts.
- **S3 -- measure, then the engine**, as section 5 says.
- **S4 -- induction and ranking.** Propose and verify, against a pattern a person would write; a small model
  ranking readings, against the rule-only choice. Rule stated before judging, as before.
- **S5 -- goals.** The agent's mind calls the planner.

**The test that decides whether the approach holds**, stated before building: after S2b, 100 real lines of
conversation, lines a person would say to Aicha, gathered by the Aicha desk, and a rule set written for them by
this desk and the Aicha desk. The approach holds there if the rules settle at least 60 lines of 100 with no
model, with at most 50 rules, and **not one settled answer wrong** -- a wrong answer given with certainty costs
more than "I do not know". Below that, the domain is the models' and the Softanzuter keeps its three other places
around them.

## 14. S2a and S2b built (2026-12-03), and one point of section 13 changed by the first user's needs

The Aicha desk's needs reached this desk as the building began (softanza `mailbox/stzlib-intelligence.md`, 2026-12-03
22:14; aicha `doc/AICHA-DESIGN.md` section 9.13). Two facts in them changed where the shared state lives:

- **Aicha's page runs in a visitor's browser with no library and no engine.** A Softanzuter "written in Haro alone,
  with no engine call on its path, would run there as it is". The knowledge-graph class is not that.
- **Aicha's knowledge is its own graph** (each fact keeps its file and its line), and it needs faculties it writes
  itself, as code, reading and writing the same state.

So the state of section 13 is held by the machine itself, as plain data, behind a small set of calls; the agent's
knowledge-graph memory joins it on a computer in the next rung (S2b-2 below). What section 13 decided otherwise
stands and is built.

**`base/regex/stzSoftanzuter.haro`, one file, Haro alone** (`StzSoftanzuterQ()`):

- **what is known**: `Seed`, `SeedXT` (a fact with its file and line). Seeds stay from one call to the next;
- **readers**: `AddReader` (any Xuter: each match becomes the fact [ line, trigger's name, value ]) and `AddReaderF`
  (a plain function of the line);
- **thinking**: `AddRule` (patterns joined by their variables give facts; `[ :no, s, p, o ]` looks for an absence),
  `AddRuleF` (the conclusion computed by a function of what was found) and `AddFaculty` (code that is handed the
  mind each round, reads it with `Ask` and writes with `Conclude`);
- **one call for one line**: `Think`, then `Thoughts`, `Facts`, `Has`, `Values`, `Ask`, `Settled`, `Rounds`,
  `Failures`, `Refusals`, `Covered` (the stretches of the line that were read);
- **Why as plain data**: `WhyXT` gives a thought with everything it rests on; each step has its kind, faculty, rule,
  the words read with their first and last character, the fact written, the steps it rests on, its round, its source.

The rules of the cascade are those of section 13, and each is held by an assertion: a rule only adds facts; the
writes of a round wait until every rule of the round has looked, so two rules that disagree give the same result in
either order; rules that look for an absence wait for the others; a fact against an absence relied on is refused and
recorded; the bound on rounds (8 unless set) is recorded when reached and the thoughts so far are kept; no clock
enters a thought. A time limit is not enforced: it would cut the same line differently on a slower machine, and
Aicha replays its lines.

**Guards.** `base/test/regex/softanzuter_s2_alone_narrated.haro` loads the one file and nothing else: 40 assertions
on the Aicha desk's chains 1, 2 and 5 and on the rules above. Five faults planted in a copy of the file: four are
caught, and the fifth changed nothing because the writes of a round already wait.
`softanzuter_s2_narrated.haro` holds the library's Xuters as readers, on a French line with accents: 16 assertions.
With S0, S1 and the two older guards: 153 assertions, all green on haro.exe.

**Asked by the Aicha desk and added to the Xuters**: `AddTriggers` (a list in one call), `Lasts` (the last character
of each match), `WhyXT` (Why as plain data), and a function value as code beside a function's name.

**The time of one line** (`base/test/regex/_softanzuter_time.haro`, median of 20 calls, this machine, haro.exe):

| what | time a line |
|---|---|
| the cascade alone: 100 facts, 20 rules, three readers that are functions, 5 rounds | about 1 ms |
| the text Xuter alone: 500 triggers (8 ms to add them) | 26 ms |
| both | 28 ms |

Aicha's bound is 300 ms. The reading is nine tenths of the time and the thinking is not where the cost is: the text
Xuter prepares each of its 500 patterns again on every line. That is S3's first finding, before S3 opens.

**What remains of S2.**

- **S2c, S2d, SG** as section 13 wrote them.

## 15. S2b-2 built (2026-12-04): the agent thinks before it acts

**What changed from the plan's words.** Section 14 wrote "`stzPIAgent.Pursue` on this cascade". Reading the agent
again, its loop is a loop of *acts*: each skill passes governance, the workbench and the target admission before it
runs. The cascade is thinking, and section 13 keeps effects out of it. So the two are not merged: the agent keeps its
loop of acts, and **thinks before each pass over its skills**. There is one cascade for thinking, the Softanzuter's.

- **`stzPIAgent`** gains `GiveMind(oSoftanzuter)`, `Perceive(input)`, `MindQ()`, `HasMind()` and `Thinking()` (the
  report of the last thinking step). `Cycle` thinks first when the agent has a mind; its trace keeps the step as a row
  named `(mind)`, which is not counted among the governed decisions. An agent with no mind behaves as before.
- **`base/agentic/stzAgentMind.haro`** joins the mind to the memory (`StzMindSettleIntoMemory`): the memory's own
  facts are the mind's seeds; the mind thinks what the agent perceived; what it read and concluded is written into
  the memory.

**A conclusion is never worth more than its ground.** The gates of governance read a fact's source and its time, so
a mind that wrote its conclusions with a new source and a new time would let through what the gates refuse. Three
rules, which no caller can turn off:

| rule | what it prevents |
|---|---|
| **the weakest source**: a conclusion that rests on a claim taken over and not checked carries that claim's source; one that rests on a model's field carries the model's source; any other is `derived:<rule>`; what a reader took from an input is `perceived:<faculty>` | an unchecked claim, or a model's word, coming back as the agent's own fact. The fact gate refuses the conclusion as it refuses the claim. None of the four may be the target of an effect: a target is declared or read, never concluded |
| **the oldest time**: a conclusion is as old as the oldest fact it rests on | a stale measure coming back fresh through a rule |
| **no ground, no fact**: at each step the mind's earlier conclusions are set aside and thought again from the memory's own facts; one no longer reached is forgotten | a conclusion outliving the fact it was drawn from |

`perceived` and `derived` are two new shapes of a fact's source (`base/agentic/stzFactSource.haro`, now seven).

**Guards.** `base/test/agentic/agent_mind_narrated.haro`, 44 assertions. Four faults planted in the adapter: three
caught (the source always derived, the time always now, nothing taken out); the fourth changed nothing, because a
fact the memory holds as its own is a seed and the mind never writes it again. The 20 agent and security guards that
ran before the change (609 assertions) read exactly the same after it.

**A limit to know.** The memory holds texts: a number is written in figures, and a value with a blank cannot be held
(a fact's object is a node of the graph). Such a conclusion stays in the mind and is named in the report's `:notkept`.

## 16. S2d built (2026-12-13): several readings of one line

The Aicha desk's first use of the machine ran in its page's own worker, in a browser, on haro.wasm, 26 ms for a total
(aicha 539c230); it asked next for this rung, for "it" and for a count that may be of two things.

**What a reading is.** A faculty that finds the line can mean two things calls `Suppose(faculty, group, option, rank,
band, facts, from)` once for each reading: the group names what is left open ("it"), the option one reading
("market"), the rank which is answered first, the band how sure the faculty is in the answer protocol's words
(certainly, probably, apparently), the facts what the reading adds, and `from` the thoughts it rests on. No number is
invented: the rank orders, the band says.

**How the readings are thought through.** When the common thinking has settled, each combination of readings is
thought through on its own, from that settled state: a world. Each world is a plain cascade, with every rule of
section 14 holding inside it, so nothing new had to be proved about the cascade itself. Every thought carries in
`:reading` the readings it rests on, taken from the thoughts it was made from, so a conclusion that does not depend
on a reading carries none. Worlds come in a fixed order (the readings of a group by rank, then by name; the groups in
the order first supposed), and past 16 combinations the rest are not thought through and a refusal says so.

**What a caller reads.** After the call the first world is in place, so `Values`, `Has`, `Thoughts` and `WhyXT`
answer for the first readings: the first is answered. `Alternatives(subject, predicate)` gives what every world
concludes, each with its readings; `Readings()` gives the readings as plain data (rank, band, the faculty, what they
rest on); `PutReading` and `PutWorld` put another in place. `Choose(group, option)` keeps a person's choice for the
calls that follow: the chosen reading is then written as plain facts and no other reading of the group is supposed,
until `ClearChoices`. That is the protocol of the Aicha desk's design: the first answered, the others offered, the
person's choice given back with the next line and replayed from it.

**Why worlds, and not one state with labels.** A single state where each fact carries its readings (the
assumption-based truth maintenance of de Kleer) is lighter when readings are many. It is also where the absence rules
become hard: "no fact says the market is closed" can hold in one world and not in another. One cascade per world keeps
every rule exact at the price of one cascade a combination, and a line rarely leaves more than one or two things open:
the cascade is about a millisecond (section 14).

**Guard.** `base/test/regex/softanzuter_s2d_alone_narrated.haro`, on Haro alone: 27 assertions on the Aicha desk's
chain 4 ("Is it open on Friday?" after a turn that named the market and the bakery), two things left open at once,
the bound, and a line that leaves nothing open. Six faults planted in copies of the machine: all six caught (no
worlds; no reading carried; worlds leaking into each other; a choice ignored; the rank ignored; no bound).

## 17. S2c built (2026-12-15): rules with their examples

Section 13 asked for a rule file whose examples are its tests, checked before it runs; section 8 took two practices
from RuleChef (each rule carries its evidence; a rule is removed only if the score of the set does not drop); and the
Aicha desk asked on 2026-12-13 for a rule that can say "this word stands after that word", which a faculty written as
code did for it until now. All three are in `base/regex/stzSoftanzuter.haro`, still Haro alone, so they run in
Aicha's page as the rest of the machine does.

**One reading after another.** A condition `[ "?b", "stands", "after", "?a" ]` holds when the fact that found `?b`
was read after the fact that found `?a`; `before` is the other way, and `within 6` after it bounds the characters
between them. The places are those the readers already record (`:first`, `:last`), so nothing new is read. A seed or
a derived fact has no place in the line, and an order on its variable never holds. An order on a variable no pattern
finds is refused when the rule is added. In a rule file: `?x stands after ?r within 6`.

**The rule file.** `ReadRules(text)` reads a file that begins with `softanzuter: 1` and has four sections: `seeds`
(facts), `perceive` (readers, each a function the program allowed with `AllowCode`), `rules` (each with `when`, then
`then` or `compute`, and `examples`), and `examples` (examples of the set as a whole). A fact or a condition is words
parted by blanks: a word in double quotes keeps its blanks and stays a text, a word of figures is a number, a word that
starts with `?` is a variable, `no subject predicate object` looks for an absence. An example is `- input:` with
`expect:` (patterns that must hold after the line is thought) and `never:` (patterns that must not). The file is
added whole or not at all: each problem is returned with its line, and one problem adds nothing. A file cannot run
code the program did not offer: a function it names, as a reader or as a computed conclusion, must have been allowed.

**The examples as tests, and each rule's evidence.** `CheckExamples()` thinks every example through, from the seeds,
with a person's choices set aside, and reports how many pass, the expected patterns missing, the facts a forbidden
pattern found, and the rules no example was written for. Each rule gets its evidence: in how many examples it wrote a
fact, in how many an expected fact rests on what it wrote, and in how many a forbidden fact does. "Rests on" is the
chain Why already gives, so a rule two steps behind an answer is credited with it.

**Pruning that keeps the score.** `PruneRules()` tries each rule, the one the fewest examples rest on first, sets it
aside, and runs every example again. The rule stays when, without it, fewer examples pass, more expected patterns go
missing, or more forbidden facts are thought; otherwise it stays aside (still held: `EnableRule` brings it back). The
three conditions are separate on purpose: in an example that fails anyway, losing an expected fact or letting a
forbidden one through does not change how many pass.

**Guard.** `base/test/regex/softanzuter_s2c_alone_narrated.haro`, on Haro alone: 51 assertions on a clinic's file of
eleven rules (an order, an order within six characters, a before, two absences, a chain of two rules, a dead rule, a
copy, a harmful one) and nine examples, two of which fail on a count no rule gives. Fourteen faults planted in copies
of the machine: all fourteen caught (an order reversed, `within` ignored, orders skipped, before read as after, a
file added in part, pruning that needs a gain, pruning that ignores missing facts, pruning that ignores wrong facts,
credit to every rule that wrote, credit to the last step only, a rule set aside that still runs, quotes ignored, no
version line checked, code allowed without `AllowCode`). The guards of S2 (40) and S2d (27) are unchanged and pass.

**S2c-2: an agent file names its mind.** An agent file (`.zpia`) may say `mind: kitchen.mind.txt`, a rule file beside
it or in a folder below it (no absolute path, no drive, no `..`). The rule file is read when the agent file is judged
(`stzAgentDeclaration`), seeded with the agent's declared memory, and its examples run then: a problem in the file,
an example that fails, a rule with no example of its own, or seeds of the file's own (an agent's facts are its
memory, which seeds the mind at every cycle) is a finding, and the agent is refused before its first tick. The agent
file allows the rule file no code, so its rules only add facts and every act stays a governed skill. `ToAgent` gives
the agent the mind; `MindFile` names it. A declaration read from a text has no folder and cannot name one; an llm
agent is given no mind. Guard `base/test/agentic/agent_mind_file_narrated.haro`: 16 assertions (the kitchen concludes
an order is needed and acts on it in the same cycle, then the conclusion goes with its ground; a mind whose tests do
not pass; a mind outside the folder; a mind that names code; a text; an llm agent). Ten guards that read agent files
(agentfile 89, roster 31, safeworld 76, agent_mind 44, and six of the security desk's) are unchanged and pass.

**What S2c leaves to the next rungs.** A model that proposes rules and the examples that judge them is S4;
HarnessMinusMinus's "a decided action reused on its conditions" (Radar, 2026-12-15) enters there, as a model's
decision that becomes a rule only once its examples pass.

**The journal of model calls, built 2026-12-16 before S4** (RADAR-PROCEDURE-01 (b), `base/neural/stzModelJournal.haro`).
A program opens a journal on a file, and every decoding call to the loaded model is looked up in it first: a call
asked before by the same caller, of the same model, with the same prompt and settings, is answered from the file and
the model does not run; any other call runs the model and is written to the file before its answer returns. A run
that restarts reads the answers it already paid for. The lines are chained, so a journal changed by hand is refused
at the line that breaks, and a line cut by a crash is set aside. For S4 it is the measure: its report counts, for
each caller, the calls whose decision repeats one the caller already had, with their tokens -- the most a decided
action reused as a rule could save, read from real runs before a rule is proposed.

## 18. SG, the guard of an agent's acts (designed and built 2026-12-16)

**Section 11 read against the library.** It named four things a guard reads in an agent's acts. Three of them
exist, each in its own place, and SG builds none of them again:

- **the same act five times in a row**: `stzAgentHost.SetActionBudget` quarantines an agent that takes more than n
  acts in a window -- after the act that passes the budget;
- **a secret read and then a message sent**: the sequence shape of `stzDetection` finds it in the security ledger --
  after the fact, as a finding or the sentinel's alert;
- **where an effect goes**: the target clause (SPILLWAY part B) already asks the memory for exactly one value and
  admits it only when no text a model proposed carries it.

What none of them does is **refuse the act that would complete a pattern, before it runs**. And nothing asks an
irreversible act to say where it goes. Those two are SG.

**What SG adds** (`base/agentic/stzAgentGuard.haro`, called by `stzPIAgent.Cycle`):

1. **A guard is a detection over the agent's own acts.** `oAgent.Guard(oDetection)` takes a `stzDetection` of the
   burst, sequence or any shape whose kinds are the agent's actions: the house shapes, the same words a security
   finding uses. Before a governed skill acts, and after governance and the target gate have answered, the agent
   judges its own acts inside the detection's window together with the act it is about to take. If the detection
   fires, that act is refused: named in the trace (`guard 'name': ` and the detection's message) and in the security
   ledger as a refused `agent.act`, and the skill does not run. No decision is recorded for it. The acts before it
   stand: the act that completes the pattern is the one refused. A detection of the unusual shape is refused as a
   guard, because a guard refuses on a pattern a person wrote down, not on a rate it learned.
2. **The TraceCompiler rule** (Radar, 2026-12-10). A governed skill whose action is declared irreversible in
   governance -- or, when the action has no class of its own, whose agent is, as an agent file declares it -- and
   which names no target, is refused: an irreversible act whose target the agent's thoughts do not determine. With
   a target clause it goes to the target gate, which asks the memory and the admission rule as before.
3. **The agent keeps its acts.** `Acts()` gives each act that ran: its action, the agent, its wall time, the skill
   and the target. The last thousand are kept. `RememberAct(action, wall ms)` gives back a history, for an agent
   restored from its saved state. The guard reads this record and not the ledger, so it holds with no ledger open,
   and the ledger keeps its volume: only the refusals are written to it.

**The tests, stated before building** (`base/test/agentic/agent_guard_narrated.haro`):

- a burst of three sends in a minute: three run, the fourth is refused and the trace names the guard; an act of
  another action is not touched;
- a secret read, then a message sent within the window: the message is refused; a message with no read before it
  runs; a read remembered from before the window does not refuse;
- the any shape: one action refused whatever came before;
- an unusual detection given as a guard is refused when it is added;
- an irreversible action with no target is refused; with a target clause it runs, the target admitted; an agent
  file that declares the agent irreversible makes every governed skill without a target refused; reversible,
  compensable and undeclared actions are as before;
- with a ledger open, each refusal is one refused `agent.act` whose reason names the guard; with none open, the
  guard refuses all the same;
- the agent guards that ran before the change pass unchanged after it.

**Built 2026-12-16.** As designed above. The guard `agent_guard_narrated.haro` holds 54 assertions and runs in 0.3
seconds on a warm library image. The 25 agent and security guards that read agents or detections give the same
707 assertions before and after the change. Ten faults planted one at a time in the guard's file and in the agent's
gate are each caught; two were caught only after the guard gained the case each one showed missing: **a burst
completed before the window must not refuse a new act** (a detection reports one finding per actor, so without the
window an old pattern answers for a new one), and **a skill refused from inside** -- its function no longer allowed --
**is not an act**. Two words of Haro cost a run each: a variable named `oN` or `oK` reads as the keyword `on` or `ok`,
and the program stops at that line.

**The agent file's guards, built 2026-12-16.** An agent written as a file carries the patterns it must never
complete, in a `guards:` block of the `.zpia` file read by the court with the rest of the file. Each guard is a name and
a pattern in one of three forms:

    guards:
      no-wire: wire-money
      mail-burst: send-mail 4 times within 60 seconds
      read-then-send: read-secret then send-mail within 5 minutes

The court builds one `stzDetection` for each (any, burst, sequence) and `ToAgent` gives them to the agent, in the
file's order. Six things are findings, and a file with any of them is not an agent: a pattern in none of the three
forms; a window whose number is not a whole number above zero or whose unit is not ms, seconds, minutes or hours (a
window is never a bare number, which one reader takes for seconds and another for milliseconds); a burst of fewer
than two acts; an action that no skill's effect names (a guard on an act the agent never takes watches nothing, and is
most often a misspelt name); two guards of one name; and guards in an llm agent's file, since an llm agent proposes and
takes no act. The SG guard gained scene 8 (25 assertions; 79 in all). Thirteen faults planted one at a time in the
court are each caught, nine by a failed assertion and four by the run stopping. The 24 other agent and security guards
that read agent files or agents, and print a total, give the same results before and after.

One trap was paid on the way: `StzFind` returns the list of every position, so `StzFind(c, "0123456789") = 0` is
never true; the court's test of a whole number read every word as one until a line held "5x". The court writes
`len(StzFind(...)) = 0`.

### The rules of a folder of agents (RADAR-FOLDERRULES-01, ADAPTED and built 2026-12-25)

An agent file names its own authority, risks, guards and budget. A file `folder.rulz`, beside the agent files, says
what holds for all of them: the most authority, the lowest tier of an action, refused actions, guards, and the largest
budget of an agent that proposes (`agentic/stzAgentFolderRules.haro`). The extension has four letters, as all of ours do
(the Principal, 2026-12-25); the file was `folder.zrules` for a day, and that name is refused with the one to give it.

- **An agent file may ask for less and never for more.** A file that asks for more is refused at load, and the refusal
  quotes the two lines.
- **The folder's guards are added, not compared.** Two patterns cannot in general be ordered from loose to strict, so
  no rule asks which is tighter: every agent gets the folder's guards beside its own, and the act they refuse is
  refused in the name of `folder.rulz`. A refused action is a guard too, so a grant given after the load does not
  bring it back.
- **The rules never give.** An action whose agent declares no risk is refused by governance; a tier written in the
  rules does not become that agent's tier.
- **Rules that are not understood load no agent**, and so does a rules file under another name.
- **`approvals` is EXCLUDED as a key.** An agent's act has no approval step; the tier and the authority ceiling already
  say which acts an agent does not take alone.
- **Its bound:** it holds the files of the folder. The program that loads the folder is above it.

## 19. S3 measured (2026-12-17): the reading was the cost, and nothing had to move into the engine

Section 5 fixed four workloads and said that nothing moves into the engine on a guess. S3 measured them with a count
of each phase's work and a time read by the engine's monotonic clock, as the median of five rounds whose arms run
in alternating order. The counts are new: `Counts()` and `ResetCounts()` on the Softanzuter and on every Xuter (text,
list, number, time, graph), one addition where each piece of work is done, so that a count is never moved by what
else the machine runs. The program is `base/test/regex/_measure_softanzuter_s3.haro`; its lines are the 89 of the
three name-the-line sets, written on the Aicha program's folders (a clinic, a market, a depot).

**What the measure found, before any change.**

- **The thinking is cheap.** The cascade over 100 facts and 20 rules costs 0.75 ms a line; with rules that feed
  each other for up to six rounds, 0.93 ms. Each fact written takes about sixteen facts tried. Nothing in the
  cascade asks for the engine at this size, and a round that looks only at the facts the round before added waits
  for a workload that needs it.
- **The reading is the cost, and its cost is not where section 5 placed it.** The text Xuter took about 0.1 ms per
  trigger per line: 4.3 ms a line with 40 triggers, 47.2 ms with 500. Building each pattern object once instead of
  on every line saved only a tenth to a fifth of that. The rest was the regex class's own layer: building it
  compiled the pattern, its `Match` compiled it again with another flag, and `MatchesZ` a third time, each through
  several methods. The same patterns as engine handles, each matched over the whole line in one engine call
  (`StzEngineRegexMatchAll`), took 0.02 ms a line with 40 triggers and 0.18 ms with 500, and found the same 179
  matches.
- **The text Xuter leaked.** Every trigger on every line left an engine handle that nothing freed, about 7.5 KB: 27
  MB for 89 lines with 40 triggers, about 330 MB with 500. The measuring program ended at 3.5 GB.
- **The text Xuter's log read itself whole for every entry it wrote**: 893 entries read for a round of 89 lines,
  2,337 by the fifth round, so a conversation cost the square of its length in the log alone.
- **The list Xuter tried every contiguous run of a list and built each run again from its first item**: 1.7 million
  items copied for a list of 100, in 8.9 seconds.

**What changed, in Haro, on calls the engine already had.**

- The text Xuter prepares each trigger's pattern once, as an engine handle, when the trigger is added, and finds a
  trigger's matches in one engine call per line (`MatchesOf`). The walk still stops at a match of no length, as
  `MatchesZ` does, and a position is still counted in characters. A new scene of its guard checks 42 pairs of a
  pattern and a text (Hebrew and emoji among them, a pattern that matches nothing, one with groups): the matches and
  their places are those `stzRegex` finds.
- What a trigger affects is read from an index kept as the log is written, each trigger once, in the order the log
  met it; `ResetState` empties it with the log.
- The list Xuter grows each run by one item from the one before.

**After** (the same machine, the same program): a line with 40 triggers, 0.06 ms (4.3 before); with 500, 0.42 ms
(47.2); a line through reader and cascade, 0.83 ms (5.5); the document of 12 KB, 9.7 ms to read (61); the log reads
19 entries a round, every round; a round of 89 lines adds 0 to 24 KB of memory (27 MB). The list of 100 items copies
50,500 items instead of 1.7 million and takes 8.2 seconds: what remains is the list pattern's own matching, 0.16 ms
a run.

**What this decides.** `uter.zig` (the Rust desk's crate `uter`) is not built: the engine already holds the
matching, and one engine call for all of a Xuter's triggers would save at most the 0.14 ms that 500 calls take now.
The Aicha desk's bound is 300 ms a line; the text Xuter with 500 triggers and the cascade now take under 1.5 ms.

**Checked.** The ten guards of the Softanzuter, the Xuters and the agent's mind give the same results before and
after, with two that grew: the regex Xuter's 26 assertions are 35 (the 42 pairs, the pattern prepared once, a
trigger named after a library pattern, the index), and the cascade's 40 are 50 (its counts, against figures worked
out by hand from the algorithm). Thirteen faults planted one at a time are each caught, twelve by a failed assertion
and one by the run stopping.

**What S3 leaves, named.** The list Xuter still tries every run of a list: a pattern of a fixed length needs only
the runs of that length, which asks `stzListex` to say the lengths a pattern can match. The number, time and graph
Xuters build their pattern object on every call, as the text Xuter did; no workload of section 5 reads with them, so
they were not measured.

## 20. S4a built and judged (2026-12-17): a pattern learned from examples is a proposal a person accepts

S4 is *propose and verify* (sections 12 and 13). It has four parts, each judged against a plain baseline on a fixed
set by a rule written before its run: **S4a**, a proposer that generalises the examples themselves, with no model;
**S4b**, a model as a second proposer under the same verifier; **S4c**, a model's decision turned into a rule that
runs alone only once its examples pass (RADAR-DECIDEDREUSE-01), its gain bounded by the journal's `decided_again`;
**S4d**, a small model ranking the readings of section 16 against the rules' own choice. S4a is built and judged.

**The set and the rule, pushed before the learner existed** (`base/test/induction/README.md`, stzlib `500250f01`).
The StackOverflow tasks of the Regel project (utopia-group/regel, MIT): each is a few strings marked yes or no and
the pattern its authors wrote for it, which stands for "the pattern a person would write". A checker reads Regel's
pattern language exactly (`_rig/regel_oracle.py`); 16 of 122 tasks are set aside because the authors' pattern
contradicts its own examples. Of the 106 kept, 54 are for building and 52 are judged once. Each task carries up to 60
judging strings made by changing its examples one character at a time, labelled by the authors' pattern. A wrong
accept is a wrong fact and costs 3, a wrong refusal costs 1 (AICHA-WRONGFACTCOST-01); the floor is the yes-strings
written literally, which accepts nothing new.

**The learner**, `base/regex/stzPatternLearner.haro`, in the library because its verifier is the engine's PCRE2:

- **proposers**, reading a string as runs of one kind of character: *shape* (the same runs in the same order),
  *aligned* (runs some strings lack become optional), *list* (items separated by one same text), *set* (any string of
  the characters seen); at three ASCII widths, and two more reading letters and digits of every script (`\p{L}`,
  `\p{Nd}`) when a yes-string holds one, so French and Arabic words are read as words;
- **one verifier**: a pattern is kept only when it accepts every yes-string and refuses every no-string;
- **a part refused**: a pattern that keeps its lengths and accepts a no-string is offered again with a part of that
  string forbidden, only a part holding a mark (two spaces, two dots), never a part of letters or digits alone;
- **the rank**: how lengths are kept (every length seen, equal lengths only, any length), then the width, then the
  proposer -- the most specific pattern that passes first;
- **holding out**: each kept pattern is learnt again without each example in turn; one that would accept the
  no-string it did not see is dropped, and the others are ordered by their misses, weighted 3 and 1 as above;
- **what a person is shown**: `AcceptedBeyond(pattern)`, the strings a pattern accepts that no example covered, made
  by changing the yes-strings one character at a time, the most telling change first.

**What the build tasks taught, in order** (cost of the first patterns on the 54, floor 950): proposers by order of
offering, 747; a part of letters or digits never forbidden (it is most often a no-string's own value, not its
fault), 607; ordering by holding out, 597; dropping a pattern that accepts a held-out no-string, 570. Choosing the
cheapest kept pattern on every task, which no learner can do, would have cost 384.

**The judged run, once** (stzlib `8a8dbf0b4`, 2026-12-17 20:22, `results/s4a_judge.txt`):

| | first patterns | floor |
|---|---|---|
| cost, 3 x wrong accepts + wrong refusals | 526 | 798 |
| wrong accepts | 54, on 9 of 52 tasks | 0 |
| exact on every judging string, first pattern | 6 of 38 shape tasks, 0 of 14 logic tasks | -- |
| exact within the first three | 12 of 38, 0 of 14 | -- |

No pattern it returned fails its own examples (rule 1). Its first patterns cost a third less than the floor (rule 2):
**the learner is kept, as a proposer shown to a person.** They wrongly accept strings on 9 tasks (rule 3): **a
learned pattern never runs alone**; it is shown with `AcceptedBeyond` and runs once a person accepts it. Learning
takes 6 ms a task on haro.exe.

**What this decides for the machine.** The Softanzuter's core stays library-free (section 14); the learner is the
library's, and the flow is the consumer's: the person types examples, the program asks `stzPatternLearner` for its
patterns, shows each with what it accepts beyond the examples, and the accepted one becomes a trigger
(`AddTrigger`) or a reader. Creating a reader is then writing examples and accepting a proposal, as section 11 said.

**What S4a leaves.** The 14 logic tasks were never exact: their authors' patterns say what a string must *not*
contain or must contain somewhere, and the only absence the learner proposes is a forbidden part of one no-string.
A proposer of absences and requirements is the place a model proposer (S4b) is measured first, on the same set and
the same verifier.

## 21. S4b judged (2026-12-18): a small model proposes first, the learner after, and a person accepts

**The rule, pushed before the judged run** (`base/test/induction/README.md`, rung S4b, stzlib `6733a8ac9`). A small
model reads a task's sentence, as its author wrote it, and its examples, after three finished examples from build
tasks; it answers five times (greedy, then four seeded samples), and an answer is a candidate only when it passes
every example: the learner's verifier, unchanged. The model's fitting answers come first and the learner's patterns
after. The bar is the learner alone, 526, and on the logic tasks its 145.

**Chosen on the 54 build tasks** (learner alone 570): Qwen2.5-Coder 1.5B with five answers, 409; one answer, 464; ten,
410; the 0.5B coder with one, 537; Granite 4.2 3B with five, 402, but worse on logic tasks and three times as long.
Told which example its pattern got wrong, the 1.5B model gave the same pattern again on all 28 tasks where none of its
answers fit: a repair round buys nothing from a model this size.

**The judged run, once** (stzlib `6733a8ac9`, 2026-12-18 00:06, `results/s4b_judge.txt`, every answer in
`results/s4b_judge_journal.txt`):

| | the model, then the learner | the learner alone |
|---|---|---|
| cost | **327** | 526 |
| logic tasks (14): cost | **78** | 145 |
| exact first pattern, shape and logic | 16 of 38, 6 of 14 | 6 of 38, 0 of 14 |
| wrong accepts | 24, on 5 tasks | 54, on 9 tasks |

**The model is kept as a second proposer**, and it helps most where the learner is weakest: the logic tasks' cost
nearly halves and six are exact. **No pattern runs alone**: the first patterns still accept wrong strings on 5 tasks,
3 of them the model's (one writes a dot that matches any character where a decimal point was meant). The model alone,
without the learner after it, costs 492: the two proposers together beat each alone, because the model answers
nothing that fits on 22 tasks and the learner fills them.

**What this decides for the machine.** A person's pattern starts from what they say and what they show: the sentence
goes to the model, the examples go to both proposers, one verifier keeps what fits, and the person accepts one
pattern, shown with what it accepts beyond the examples. The model is consulted once per new pattern, never per line
read, so its seconds are paid at writing time and the cascade's milliseconds are unchanged.

**The limit.** The tasks are public StackOverflow questions; task 120 is one of the site's best-known, and the model's
answer has the shape of its accepted answer. The model's figures are an upper bound for a person's new task; the
learner's carry no such doubt. S4c (a model's decision becomes a rule, bounded by the journal's `decided_again`) and
S4d (a small model ranks readings) remain.

## 22. S4c judged (2026-12-19): a rule learned from a model's decision is a proposal too

**The place it stands in.** Section 12 named four places for a model; the third, *after the model*, was the one not
measured: when a person accepts a model's answer, a rule is proposed from it and tested on the examples, and next
time no model is called. RADAR-DECIDEDREUSE-01 (adapted 2026-12-15) asked for the same path, and the journal of model
calls counts its bound (`:decided_again`).

**The rules** (`base/regex/stzDecisionRules.haro`, in stzBase). A decided line teaches its words. A word is a rule
for a decision while every learnt line holding it was given that decision and two lines hold it; a line is settled
only when the rules its words wake agree on one decision among the line's options; a word two options share decides
nothing; a settled line is not learnt. One line per rule was measured first and refused: on the build stream it
settled 22 lines and 20 were wrong, the place's own name deciding everything.

**The judged run, once** (stzlib `eecc0c24e`, `base/test/induction/results/s4c_judge.txt`), on the market and depot
streams of the name-the-line bench, 59 lines whose decisions repeat 29 times:

| settled with no model call | wrong as a fact | wrong as "none of these" |
|---|---|---|
| 8 | 0 | 1 |

All 8 were "none of these", decided by `how`, `you` and `and`: questions about the agent itself and short follow-ups.
The wrong line, "and on Sunday", asks when the depot closes; its meaning stands in the line before it, which a rule
over one line's words cannot read. So **a rule learned from a decision never runs alone**: it is shown to a person
with its word, its decision and the lines that taught it, as a learned pattern is (S4a, S4b). The decision call
(`StzOptionProbabilities`) does not consult these rules.

**What S4 has measured, in one line.** Three proposers judged the same way -- the learner from examples (S4a), a
small model from the sentence (S4b), and rules from decisions (S4c) -- and each is a proposal a person accepts; the
model and the learner together are the strongest (327 against the learner's 526 on the Regel tasks). Over a person's
weeks of use, decisions repeat far more than on these short streams, and the bound the journal reports is where that
figure is followed. S4d (a small model ranks the readings of section 16) remains.

## 23. S4d judged (2026-12-20): a small model ranks the readings a faculty supposed

**The place it stands in.** Section 12's second place for a model, *around* the machine, is a choice among what the
machine already holds: a faculty supposes several readings of one word (section 16), and a model *ranks* them, writing
no fact. Section 16 answers the faculty's first reading, the rules' own choice. S4d measures whether a small model's
order is worth more than that rank, and whether the machine should answer at all or ask.

**The ranker** (`base/regex/stzReadingRanker.haro`, in stzBase). The readings of one group are shown to the loaded
model after the text, as lettered choices in the faculty's order, with "none of these" last. One pass of
`StzOptionProbabilities`, which the journal of model calls records, gives the probability of each letter as the first
token of the answer; a reading's share is its letter's part of what all the letters hold. `PutChoice` puts the
model's first reading in place with `PutReading` when its share reaches the level set (`SetAtLeast`, in percent);
below the level, or when "none of these" comes first, the machine asks and the world in place is left as it was.
`Why` names the share and the rank the faculty gave. Guard: `base/test/regex/reading_ranker_narrated.haro`, 43
assertions; 16 faults planted in copies of the class, each caught.

**The set and the rule** (`base/test/readings`). GAP, the gendered ambiguous pronoun set of Google Research (Apache
2.0), byte for byte: Wikipedia passages, a pronoun, and two names of its gender, with whether the pronoun stands for
the first, the second or neither. For each row a faculty supposes the two names as readings of the pronoun, ranked by
position (the name that opens the pronoun's sentence or the one before; else the nearest before). Answering costs
3 for a wrong fact and 1 for a question asked (AICHA-WRONGFACTCOST-01). Four models ran over the 454 tuning rows;
Granite 4.0 1B at level 90 cost 260, against 454 for asking always and 678 for the rule, and Granite 4.2 3B 274 at
half the speed. The rule, pushed before the judged run (stzlib 941482663): Granite 4.0 1B at level 90, ADOPTED if it
costs less than asking always on the 2,000 judged rows, EXCLUDED otherwise.

**The judged run, once** (run on stzlib `941482663`, the rule's own commit; `base/test/readings/results/s4d_test.txt`,
with the journal of its 2,000 model calls beside it), 2,000 rows: 918 where the pronoun stands for the first name,
855 for the second, 227 for neither.

| way | right | wrong | asked | cost |
|---|---|---|---|---|
| ask always | 0 | 0 | 2,000 | 2,000 |
| the faculty's rank (the rule) | 1,011 | 989 | 0 | 2,967 |
| the model at 90% | 1,209 | 181 | 610 | **1,153** |
| through the machine, `PutChoice` at 90% | 1,209 | 181 | 610 | 1,153 |

**ADOPTED.** The model at 90% costs 1,153, under the 2,000 of asking always and the 2,967 of the faculty's rank, and
the machine held what it chose: on every row it answers, the one reading in place after `PutChoice` is the model's
choice, and on every row it asks, nothing is put. It answers 1,390 rows and is right on 1,209 of them; the faculty's
rank, which answers every row, is right on about half. Of the 181 wrong, 133 put the other name and 48 put a name where
the pronoun stands for neither; of the 227 rows of that kind, 179 were asked. The model's first letter is the right
one on 1,518 rows of 2,000, and the level is what turns the 476 wrong answers of level 0 into 181, for 573 more
questions. Level 90 is also the cheapest level on the judged rows (85 costs 1,176 and 95 costs 1,174), and its cost a
row, 0.58, is the tuning rows' 0.57: the level chosen on 454 rows held on 2,000.

So when a faculty supposes several readings of one word, `stzReadingRanker` at level 90 puts the model's first reading
in place and asks below the level; `Why` names the share and the rank the faculty gave, and the journal holds the call.
What a person finds in place is a choice among readings the rules supposed, never a reading the model wrote.

**What the verdict covers.** GAP is about people in English Wikipedia prose, read through he and she; Aicha reads "it"
over the things kept from the turn before, and its own lines are its own measurement. GAP has been public since 2018,
and a model trained on web text may have read its passages. The verdict adopts a way of choosing; where Aicha uses it
is the Aicha desk's decision.

**What S4 has measured, in one line.** Four ways were judged the same way, each rule pushed before its run: the learner
from examples (S4a), a small model from the sentence (S4b) and rules from decisions (S4c) each propose, and a person
accepts; a small model ranking the readings the rules supposed (S4d) puts its choice in place unasked at level 90,
because it chooses only among readings the rules made and the level is the measured price of a wrong one. Rung S4 is
closed; S5, the agent's mind calling the planner (section 13), is next.
