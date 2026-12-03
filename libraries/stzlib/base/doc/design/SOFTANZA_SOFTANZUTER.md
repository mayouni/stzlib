# The Softanzuter -- the thinking machine of the Uter Ladder, rung by rung

*Row SOFTANZUTER-REVIVAL-01 (a), the intelligence desk. Written 2026-12-03 from stzlib origin/main `edbd85632`.*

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
