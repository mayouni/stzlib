# The logic core

The logic core gives Softanza rules with variables, evaluated by the engine. It is written in Zig, in the engine
domain `stz_logic`, and vendors nothing. It follows the ruling COMPASS-EXTERCODE-01 (b) of 2026-12-02 and is built by
the stzlib-logic desk in three tiers:

| tier | what it does | rung | state |
|---|---|---|---|
| 1 | facts and rules over constants, evaluated bottom-up to a fixed point | R1 | built |
| 2 | questions with unknowns, answered top-down with unification and backtracking | R4 | built |
| 3 | constraints over finite sets of values | R5 | built |

The specialised solvers are vendored beside the core: Kissat (SAT) at R3, clingo (answer set programming) at R6 and
HiGHS (linear and integer programming) at R7, built; Z3 after them, once its size is measured.

This note is the contract of tier 1: the program form, the court, the engine API, and how a run is measured.

## Terms

- **A fact** is a predicate applied to constants: `edge(a, b).`
- **A rule** concludes a fact (its head) when its premises hold: `path(X, Z) :- path(X, Y), edge(Y, Z).`
- **The fixed point** is the state where applying every rule once more adds no new fact.
- **Semi-naive evaluation** joins the rules, at each round, only against the facts that are new since the round
  before. The engine evaluates every program this way.
- **A layer** (a stratum) is a group of predicates that depend on each other. A rule may say `not p(X)` only when
  `p` is complete in an earlier layer; this is stratified negation.
- **The court** reads a program and refuses it, with a named reason, before anything runs.
- **Provenance** is, for each derived fact, the rule and the facts that matched the rule's positive premises the
  first time the fact was derived. A proof is read from it.

## The program form

```
% a comment runs to the end of the line; // does too
#budget 50000.                               the most facts the run may hold, given and derived together
edge(a, b).                                  a fact
path(X, Y) :- edge(X, Y).                    a rule
path(X, Z) :- path(X, Y), edge(Y, Z).        a recursive rule
alone(X) :- node(X), not edge(X, _).         a negated premise
older(X, Y) :- age(X, A), age(Y, B), A > B. a comparison
done :- edge(a, _).                          a predicate of no argument
```

- A predicate and a constant begin with a lowercase letter, then letters, digits or `_`.
- A variable begins with an uppercase letter or `_`. `_` alone is a new variable each time it is written: it reads
  "any value".
- A number (`42`, `-3`, `2.5`) and a quoted text (`"New York"`) are constants too.
- The comparisons are `<`, `>`, `<=`, `>=`, `=` and `!=`. `=` and `!=` compare constants as written, so `1` and
  `1.0` are two constants. The four orderings compare two numbers as numbers and anything else by bytes.
- A program may be declared in several parts. Each part is judged with everything declared before it.

## The court

A declaration is judged before it is kept. A refused declaration changes nothing.

| name | what is refused | example |
|---|---|---|
| `LOGIC-SYNTAX` | text that does not parse; the line and column are given | `p(a) :- .` |
| `LOGIC-UNSAFE-HEAD` | a head variable that no positive premise binds; a fact with a variable | `p(X) :- q(Y).` |
| `LOGIC-UNSAFE-NEGATION` | a named variable under `not` that no positive premise binds | `p(X) :- q(X), not r(Y).` |
| `LOGIC-UNSAFE-COMPARISON` | a variable in a comparison that no positive premise binds | `p(X) :- q(X), X < Y.` |
| `LOGIC-NEGATION-CYCLE` | recursion through negation: a predicate that depends on its own negation | `p(X) :- q(X), not r(X). r(X) :- p(X).` |
| `LOGIC-ARITY` | one predicate used with two numbers of arguments | `p(a). p(a, b).` |
| `LOGIC-ARITY-LIMIT` | a predicate with more than 32 arguments | |
| `LOGIC-BUDGET-UNREADABLE` | a budget that is not a whole number from 1 to 1,000,000,000 | `#budget lots.` |

The run itself refuses one thing:

| name | when |
|---|---|
| `LOGIC-BUDGET-EXCEEDED` | the facts held would pass the budget; the facts derived until then are kept |

With no budget declared, a run holds at most 1,000,000 facts, and the stzlib face prints that line when it runs.

**Haro's court and the engine's court refuse the same programs.** The Haro form of rules belongs to Haro's WORLD and
ASK strata, which the Haro desk designs; this table is the engine's half of that agreement. A program that one court
refuses and the other accepts is a finding for both desks.

**The shared refusal cases** are one file both courts run: `base/logic/logic_court_cases.txt` (HARO-LOGIC-CASES-01).
Each case is a program in the text form above, in one or more parts, with the verdict tier 1 and tier 2 must give:
`ADMITTED`, a refusal code, or `-` when the case says nothing of that tier. Its header maps Haro's proposed names to
the engine's codes (`UNBOUND_HEAD_VARIABLE` is `LOGIC-UNSAFE-HEAD`, `UNBOUND_NEGATED_VARIABLE` is
`LOGIC-UNSAFE-NEGATION`, `NEGATION_CYCLE` is `LOGIC-NEGATION-CYCLE`, `ARITY_TWICE` is `LOGIC-ARITY`,
`BUDGET_UNREADABLE` is `LOGIC-BUDGET-UNREADABLE` and tier 2's two bounds, `UNBOUND_COMPARED_VARIABLE` is
`LOGIC-UNSAFE-COMPARISON`, `ARITY_OVER_LIMIT` is `LOGIC-ARITY-LIMIT`), and names the two codes that are one
court's alone: `LOGIC-SYNTAX` (the engine's text form is not Haro's) and Haro's `RELATION_UNDECLARED` (only Haro holds
a world's declaration). The guard `logic_court_cases_narrated.haro` runs the file through both tiers; Haro's guard runs
it through Haro's court. Writing the file found one defect: tier 2 returned `LOGIC-SYNTAX` for a term past 32
arguments while its message named `LOGIC-ARITY-LIMIT`; it returns `LOGIC-ARITY-LIMIT` now.

## Evaluation

1. The predicate graph (an edge from each premise's predicate to the head's) is cut into its strongly connected
   components. A negated edge inside a component is `LOGIC-NEGATION-CYCLE`.
2. Components are evaluated in dependency order. In each, round 0 applies every rule of the component to all the
   facts; each later round applies, for every rule and every premise inside the component, the rule with that
   premise read from the facts new in the round before, the premises before it from the older facts, and the
   premises after it from all facts. The component is done when a round adds nothing.
3. Each rule's body is ordered once per round: the premise read from the new facts first, then the positive premise
   with the most bound arguments, each negation and comparison as soon as its variables are bound. A premise with
   bound arguments is answered by a hash index on those arguments, built once and extended as facts are added.
4. Facts are interned: each constant is a 32-bit number, and a fact is a row of them.

## The engine API (prefix `StzEngineLogic`)

| function | answers |
|---|---|
| `New()` | a program handle |
| `Free(h)` | nothing; the handle is released |
| `Load(h, text)` | 0 when the court accepts the text and keeps it, else the refusal's number |
| `Check(h, text)` | the same judgement; nothing is kept |
| `AddFacts(h, pred, arity, values)` | 0 or a refusal; `values` holds n x arity constants in fact order |
| `SetBudget(h, n)` | 0 or `LOGIC-BUDGET-UNREADABLE` |
| `SetProvenance(h, 0 or 1)` | nothing; provenance is on by default |
| `Run(h)` | 0 at the fixed point, else `LOGIC-BUDGET-EXCEEDED` |
| `Error(h)` | the last refusal, `CODE line N: why` |
| `CodeName(n)` | the name of a refusal number |
| `Facts(h, pred)` | a list of facts, each a list of texts, in the order they were found |
| `Count(h, pred)`, `Has(h, pred, args)` | how many facts; whether one is held |
| `Proof(h, pred, args)` | a list of `[ depth, fact, how ]`; how is `given`, `rule N: <rule>` or `shown above` |
| `Stat(h, name)` | `rounds`, `strata`, `firings`, `derived`, `facts`, `given`, `rules`, `budget`, `budgetdeclared`, `provenance`, `ran`, `runns`, `peakbytes`, `bytes` |
| `ResetPeak(h)`, `Predicates(h)`, `Rules(h)`, `DefaultBudget()` | the peak counter restarted; `[ name, arity, count, rules ]` per predicate; the rules as written; 1,000,000 |

The refusal numbers: 0 none, 1 syntax, 2 unsafe head, 3 unsafe negation, 4 unsafe comparison, 5 negation cycle,
6 arity, 7 arity limit, 8 budget unreadable, 9 budget exceeded, 10 no memory.

The stzlib face is `base/logic/stzLogicProgram.haro`: the class `stzLogicProgram` (`Declare`, `Check`, `AddFacts`,
`SetBudget`, `Run`, `Facts`, `Count`, `Has`, `Proof`, `ProofText`, `Refusal`, `RefusalCode`, and the figures of the
last run) and the functions `StzLogicCheck` and `StzLogicFactsOf`.

## Tier 2: questions with unknowns (rung R4)

Tier 2 answers a question such as `append(X, Y, [a, b])` over facts and rules whose terms may be compound
(`s(z)`, `[H | T]`). Every answer is returned, in the order found, as the values of the question's named unknowns.

- **Unification** matches two terms both ways, binding unknowns on either side, with the occurs check.
- **Backtracking**: a goal is tried against each clause of its predicate in turn, and the body of a clause is solved
  left to right.
- **Every call is tabled**: the answers of a call are kept under its variant (the call with its unknowns numbered).
  A call met again while it is being solved reads the answers found so far, and the outermost such call repeats its
  clauses until a whole pass adds no answer anywhere. So `path(X, Z) :- path(X, Y), edge(Y, Z).` ends, and on a
  Datalog program the answers equal tier 1's facts (held by the guard on seven of the R2 programs).
- Clauses are indexed by their first argument, so a call with a bound first argument tries only the clauses that
  can match.
- The search runs on a thread of its own with a 64 MB stack (committed while the question runs), so a search 9,000
  goals deep is answered (48 ms) and the depth limit, not the process, decides how deep a search may go.
- **Where tier 2 is the wrong tier**: a call with every argument bound becomes a table of its own. On points-to over
  1,000 statements that is a table per pair of variables, nested past 10,000 deep -- the blow-up SWI-Prolog's
  variant tabling showed in R2. Tier 1 solves it bottom-up (5,000 statements in R2).

Bounds: `#steps N.` (resolution steps, default 1,000,000, at most 1,000,000,000) and `#depth N.` (goals nested in
one another and the deepest term an answer holds, default 2,000, at most 10,000).

| name | refused | when |
|---|---|---|
| `LOGIC-SYNTAX`, `LOGIC-ARITY`, `LOGIC-ARITY-LIMIT`, `LOGIC-NEGATION-CYCLE` | as in tier 1 | before anything runs |
| `LOGIC-STEPS-UNREADABLE`, `LOGIC-DEPTH-UNREADABLE` | a bound that is not a whole number in range | before anything runs |
| `LOGIC-STEP-BUDGET-EXCEEDED`, `LOGIC-DEPTH-LIMIT` | a bound reached | while a question runs |
| `LOGIC-FLOUNDER` | a goal under `not` asked with a named unknown in it (`_` reads "any value") | while a question runs |
| `LOGIC-UNBOUND-COMPARISON` | `<`, `>`, `<=`, `>=` between terms that are not both constants | while a question runs |

**The two tiers' courts differ by design**: tier 2 keeps facts and heads with unknowns (`id(X, X).`), which tier 1
refuses as LOGIC-UNSAFE-HEAD; and tier 2 judges a goal under `not` when it is asked (LOGIC-FLOUNDER), where tier 1
refuses the rule before it runs (LOGIC-UNSAFE-NEGATION). `=` unifies and `!=` holds when two terms do not unify.

The engine API (prefix `StzEngineLogicQ`): `New()`, `Free(h)`, `Load(h, text)`, `Check(h, text)`,
`SetSteps(h, n)`, `SetDepth(h, n)`, `Ask(h, question)`, `Error(h)`, `CodeName(n)`, `Unknowns(h)`, `Answers(h)`,
`Stat(h, name)` for `answers`, `steps`, `depth`, `tables`, `ns`, `stepbudget`, `depthlimit`, `stepsdeclared`,
`depthdeclared`, `clauses`, `peakbytes`. The stzlib face is `base/logic/stzLogicQuery.haro`: the class
`stzLogicQuery` and the function `StzLogicQueryCheck`.

## Tier 3: constraints over finite domains (rung R5)

A problem is variables, each taking one of a finite set of whole numbers (its **domain**, at most 65,536 values
wide), and constraints: **linear** (`a1*x1 + ... OP c`, OP one of `=`, `!=`, `<=`, `>=`, `<`, `>`) and
**all different**. Solving answers a solution, that there is none, or that the budget stopped it.

- **Search**: propagation removes the values no solution can take -- bounds reasoning on linear constraints, value
  removal and a pigeonhole count on all-different -- then a depth-first search tries the variable with the fewest
  values left, value by value. It can count every solution (8 queens: 92; 3 x 3 magic squares: 8).
- **SAT**: the direct encoding -- one Boolean for each variable and value, exactly one true per variable -- with
  all-different and linear constraints over one or two variables written as clauses, solved by the vendored
  Kissat. 50 queens: 203,400 clauses, 319 ms.
- **The engine's choice**: SAT when every constraint can be written as clauses and the domains hold more than
  2,000 values in all; search otherwise (a linear constraint over three or more variables is search's).
- **Every solution, from either method, is checked against every constraint** before it is given.

| name | refused |
|---|---|
| `LOGIC-FD-DOMAIN` | an empty domain, or one spanning more than 65,536 values |
| `LOGIC-FD-VARIABLE` | a variable that does not exist |
| `LOGIC-FD-CONSTRAINT` | an unknown operator, or coefficients and variables that do not pair up |
| `LOGIC-FD-NOT-ENCODABLE` | SAT asked for a linear constraint over more than two variables, or to count |
| `LOGIC-FD-SOLVED-ONCE` | a constraint added after the solve |
| `LOGIC-FD-SOLUTION-WRONG` | a solution that breaks a constraint (never expected; it is checked) |

The engine API (prefix `StzEngineLogicFd`): `New()`, `Free(h)`, `Var(h, lo, hi)`, `VarValues(h, values)`,
`Linear(h, coefs, vars, op, c)`, `AllDifferent(h, vars)`, `Solve(h, method, nodes, ms)` (method 0 the engine's
choice, 1 search, 2 SAT; answers 10, 20 or 0, or -1 when refused), `Count(h, limit, nodes, ms)`, `Value(h, v)`,
`Solution(h)`, `Stat(h, name)`, `Error(h)`, `CodeName(n)`. The stzlib face is `base/logic/stzLogicConstraints.haro`:
the class `stzLogicConstraints`.

## The SAT solver (rung R3)

Kissat 4.0.4 (MIT, C) is vendored in `engine/vendor/kissat`, unedited, and compiled into `stz_logic`. It answers
whether clauses over numbered variables can all hold at once.

- A literal is a whole number: `3` says variable 3 is true, `-3` says it is false. A clause holds when one of its
  literals does.
- Solving answers **satisfiable** with a model, **unsatisfiable**, or **stopped** by its budget: a number of
  conflicts (the same on every machine) and a number of milliseconds. Kissat 4.0.4 stores the callback of
  `kissat_set_terminate` and never calls it, so the time budget is a watchdog thread that calls `kissat_terminate`
  at the deadline.
- Every satisfiable answer is checked by the engine before it is returned: every clause is evaluated under the
  model. A model that leaves a clause false is refused as `LOGIC-SAT-MODEL-WRONG`.
- A problem is solved once (Kissat is not incremental).

| name | what is refused |
|---|---|
| `LOGIC-SAT-LITERAL` | a 0 inside a clause, a literal that is not a whole number, or past 2^28 - 1 |
| `LOGIC-SAT-BUDGET` | more than 50,000,000 literals in all |
| `LOGIC-SAT-SOLVED-ONCE` | a clause added, or a solve asked, after the solve |

The engine API (prefix `StzEngineLogicSat`): `New()`, `Free(h)`, `AddClause(h, lits)`, `AddClauses(h, lits with 0
after each clause)`, `Solve(h, conflicts, ms)` answering 10, 20 or 0 (or -1 when refused), `Value(h, v)`,
`Model(h)`, `Stat(h, name)` for `variables`, `clauses`, `literals`, `status`, `checked`, `ns`, `Error(h)`,
`CodeName(n)`, `Version()`. The stzlib face is `base/logic/stzSatProblem.haro`: the class `stzSatProblem`.

## Answer set programming: clingo (rung R6)

clingo 5.8.3 (MIT, C++; with Boost-1.0 and CC0 header-only parts) is vendored in `engine/vendor/clingo`, unedited,
and built into its own DLL, `stz_asp`, because it is C++ and `stz_logic` stays Zig and C (the RmlUi precedent).
Answer set programming describes a problem by rules; its solutions are the program's **answer sets**, the sets of
atoms the rules make true together. A program without negation has exactly one, its fixed point -- tier 1's facts.

- Measured before vendoring: 81 sources compile for x86_64-windows with zig c++ 0.15.2 with no source patch; a
  program solving through `clingo.h` links to 4,168,192 bytes; `stz_asp.dll` is 4,921,856 bytes.
- The two headers clingo's CMake generates are written from its own templates by substitution, 101 lines, in
  `engine/src/clingo_build`.
- **`stz_asp` is linked with mingw's DLL entry, `DllMainCRTStartup`.** Zig's own DLL entry calls `DllMain` and
  nothing else when libc is linked, so C++ static constructors never run, and clingo's first call crashes on an
  unconstructed `std::cerr`. Measured on a small DLL: a global set by a constructor reads 0 under Zig's entry and 42
  under mingw's.
- Bounds: the most answer sets to return, and milliseconds -- a watchdog calls `clingo_control_interrupt`.
- Refusals: `LOGIC-ASP-SYNTAX` and `LOGIC-ASP-GROUND` carry clingo's own message (an unsafe variable is refused at
  grounding: clingo's court refuses what tier 1's LOGIC-UNSAFE-HEAD refuses); `LOGIC-ASP-SOLVE`.
- Twin: on eight R2 programs -- closures, same generation, points-to over 1,000 statements, stzGraphRule's
  derivations, stratified negation -- the single answer set holds exactly tier 1's facts. clingo took 3 to 5 times
  tier 1's time on them (grounding and solving against tier 1's run).

The engine API (prefix `StzEngineAsp`): `New()`, `Free(h)`, `Add(h, text)`, `Solve(h, max, ms)` (10 answer sets,
20 none, 0 stopped, -1 refused), `AnswerSets(h)`, `Stat(h, name)` for `count`, `exhausted`, `status`, `ns`,
`Error(h)`, `CodeName(n)`, `Version()`. The stzlib face is `base/logic/stzLogicAnswerSets.haro`.

## Linear and integer programming: HiGHS (rung R7)

HiGHS 1.16.0 (MIT; BSD-3 and zlib header-only parts) is vendored in `engine/vendor/highs`, unedited, and built into
its own DLL, `stz_highs` (C++, mingw's DLL entry, as `stz_asp`). It stands **beside** the engine's own simplex and
branch-and-bound (`optim.zig`), never instead of them: `StzEngineHighsSolve` takes exactly the arguments
`StzEngineOptimSolve` takes, so one model goes to both.

- Measured before vendoring: 237 sources compile for x86_64-windows with zig c++ 0.15.2 with no source patch; a
  program solving through `highs_c_api.h` links to 5,956,608 bytes; `stz_highs.dll` is 6,643,200 bytes.
- `HConfig.h` is written from HiGHS's template (22 lines): no zlib, no HIPO, no shared extras library -- so HiGHS
  loads no library by name (the default build would look for `highs_extras.dll` while logging). METIS (Apache-2.0,
  used only by HIPO) is not vendored.
- HiGHS runs with one thread, its output off, and a time limit when one is given.
- **Every HiGHS solution is checked** against each row, bound and whole number (tolerance 1e-6 scaled by the size of
  the number compared) before it is returned; a solution that fails is status 6, never "optimal".
  `StzEngineHighsViolation` applies the same check to any solution, the engine's own included.
- Twin: on the eight models of base/optim's own test (`optim_modelling_narrated.ring`), a transportation problem
  worked out by hand (465), four knapsacks and four dense LPs, both solvers give the same status and objectives
  equal within 1e-6 of their size, and both solutions keep the model.

The stzlib face is `base/logic/stzLinearSolver.haro`: `StzLinearSolve(solver, ...)` with "engine" or "highs", and
`StzLinearViolation`. Wiring HiGHS in as stzOptimModel's `:highs` tier, which that class refuses today, belongs to
the class's move to Haro.

## Z3: satisfiability modulo theories (rung R8)

Z3 5.3.3 (MIT, C++) has one narrow job in this plan: proving properties of courts and declarations. The rung's rule
is to measure the built library's size and the build's peak memory first, and to vendor Z3 only if the size is
within the engine's practice.

Measured 2026-12-02 with zig c++ 0.15.2 for x86_64-windows, `-O2`, C++20 and the definitions of Z3's own release
build (`NDEBUG`, `_EXTERNAL_RELEASE`, `_MP_INTERNAL`, `_WINDOWS`), by `base/test/logic/bench/r8_z3_measure.py`:

| what | measured |
|---|---|
| sources compiled | 891, with no source patch: the library's 888 (every `.cpp` under `src` but the shell, the tests and the language bindings), `api/dll` and the two sources `update_api.py` generates |
| build time at two jobs | 1,837 s |
| build peak at two jobs | 935 MB, the summed working set of the compilers; one compiler reached 633 MB (sampled while `theory_arith.cpp` and `theory_char.cpp` compiled) |
| objects | 526,702,881 bytes |
| Z3 as a DLL | 39,715,328 bytes; stripped 37,704,704 (`.text` 22.7 MB, `.rdata` 16.2 MB) |
| a C program solving through `z3.h` | 35,717,632 bytes; it answers sat with x = 3, y = -3, and unsat for p and not p |

The engine's largest DLL is `stz_string.dll`, 22,621,184 bytes; `stz_highs.dll` is 6,643,200 and `stz_asp.dll`
4,921,856. Z3 stripped is 1.67 times the largest, so it was not vendored, and the row LOGIC-Z3-SIZE-01 carried these
numbers to the Principal, who ruled on 2026-12-02: "Go with (c), measure the -Os build" -- the same unedited tree,
built for size:

| what | `-O2` | `-Os` |
|---|---|---|
| build time at two jobs | 1,837 s | 1,858 s |
| build peak at two jobs | 935 MB | 547 MB (one compiler at 305 MB) |
| objects | 526,702,881 bytes | 121,183,235 bytes |
| Z3 as a DLL, stripped | 37,704,704 bytes (`.text` 22.7 MB, `.rdata` 16.2 MB) | 31,930,368 bytes (`.text` 16.1 MB, `.rdata` 14.9 MB) |
| against `stz_string.dll` | 1.67 times | 1.41 times |
| the C program through `z3.h` | sat (x = 3, y = -3), unsat | the same answers |

The Principal then ruled LOGIC-Z3-SIZE-01 (b), 2026-12-02: "Yes, vendor it". Z3 is the engine domain `stz_z3`, a
DLL of its own like `stz_asp` and `stz_highs`, so only an app that loads it carries it: `engine/vendor/z3` (Z3's
`src` with its licence and generator scripts, 2,123 files, none edited), the five generated files in
`engine/src/z3_build`, built with `-Os`, Z3's release definitions and mingw's DLL entry (Z3 registers its tactics
through static constructors). As the engine builds it, `stz_z3.dll` is 30,812,160 bytes.

- `engine/src/z3.zig` evaluates a script in SMT-LIB 2, the standard language of these solvers, in a context of its
  own, and returns Z3's output as text: "sat", "unsat" or "unknown" for each check, then the values asked for.
- Budgets: milliseconds (a watchdog thread calls `Z3_interrupt`; the running check answers "unknown") and
  megabytes (Z3's own `memory_max_size`). After Z3 has once run out of its memory budget, it stops recycling some
  internal ids for the rest of that process: a small leak, never a wrong answer.
- **Z3's default error handler prints and calls `exit(1)`**: one misspelt symbol would end the caller's process.
  Every context made here gets a handler that does nothing, and the error is read with `Z3_get_error_code`.
- Refusals, named: `LOGIC-SMT-EMPTY`, `LOGIC-SMT-TOO-LARGE` (over 16 MB), `LOGIC-SMT-SYNTAX` (a zero byte),
  `LOGIC-SMT-BUDGET-UNREADABLE`, and `LOGIC-SMT-ERROR` with Z3's own output and message.

The stzlib face is `base/logic/stzSmtSolver.haro`: `StzSmtRun(script, ms, mb)`, `StzSmtEval`, `StzSmtCheck`.

**The first proof is about tier 1's court.** A program with negation can be evaluated in layers exactly when whole
numbers s(p) exist, one per predicate, with s(head) >= s(premise) for each positive premise and s(head) >
s(premise) for each negated one. The court answers that question by strongly connected components
(`LOGIC-NEGATION-CYCLE`); Z3 answers it as a question about integers. On 40 generated programs, Z3's "unsat"
proves that no layering exists for each of the 29 the court refuses, and for each of the 11 it accepts Z3 gives
layers that the guard checks against every rule itself.

## Guards

| guard | what it holds |
|---|---|
| `base/test/logic/logic_tier1_narrated.haro` | 16 programs against hand-worked answers and a naive evaluator written in the guard; the court's refusals by name; the budget; proofs; provenance on and off |
| `base/test/logic/logic_court_cases_narrated.haro` | the shared refusal cases (HARO-LOGIC-CASES-01) through tier 1 and tier 2: each case's written verdict, Check agreeing with Load and keeping nothing, each refusal's text beginning with its name; the file's ids unique and every shared code expected by a case |
| `base/test/logic/logic_graphrule_twin_narrated.haro` | stzGraphRule's transitivity, symmetry and hierarchy, one call and to their closure, against tier 1 on six graphs |
| `base/test/logic/logic_tier2_narrated.haro` | tier 2: hand-worked answers on compound terms; tier 1's facts on seven R2 programs and a small points-to; the court, and where it differs from tier 1's; the bounds; the runtime refusals; a search 9,000 deep |
| `base/test/logic/logic_tier3_narrated.haro` | tier 3: queens counted and solved by both methods, 50 queens through Kissat, SEND + MORE = MONEY, a Sudoku by both methods, magic squares, colourings, problems with no solution, the budgets, the refusals -- every solution checked again by the guard's own reading |
| `base/test/logic/logic_asp_narrated.haro` | clingo: answer sets worked out by hand (two, six from a choice, none); the twin with tier 1 on eight R2 programs; the bounds; the refusals |
| `base/test/logic/logic_z3_narrated.haro` | Z3: answers worked out by hand over integers, reals, bit-vectors, strings, functions, a quantifier and an array; the time budget on a 62-bit factoring; the refusals; Z3's errors without the process ending; the court's verdict on 40 programs, proved by Z3 |
| `base/test/logic/logic_highs_narrated.haro` | HiGHS beside the engine's simplex: base/optim's own models, a hand-worked transportation problem, generated knapsacks and LPs -- same status, same objective, both solutions checked |
| `base/test/logic/logic_sat_narrated.haro` | Kissat: models checked again by the guard's own evaluation on 30 random problems and on problems with a known solution; unsatisfiable answers on pigeonhole problems, a complete graph of four in three colours and the empty clause; the budget; the refusals |
| `zig test -lc src/query.zig` (in the engine) | tier 2's unit tests, and tier 1's with them |
| `zig test -lc src/logic.zig` (in the engine) | the core's own unit tests |
| `zig test` of `src/fd.zig` with Kissat's sources (in the engine) | tier 3's unit tests, and the SAT layer's with them |
