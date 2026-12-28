# PORTING -- how one engine group moves from Zig to Rust, the method of U1 to U4 written down

This is the stzlib-rust desk's method for one group, as it ran on numtheory, histogram, regex and tcp. Everything here
is checked against those four: read them when a step is unclear (`guard/*_guard.haro`, `*/seam.decl`, `*/src/`).

## 0. What a group is made of

A group is one engine library: an entry file `engine/src/stz_<g>_entry.zig`, its bridge `ring_bridge_<g>.zig` (the Reg
table of registered names and one bridge function each) and the group's own Zig files. Read them at the ref the desk
names (today 9f08c4dec) with `git show <ref>:libraries/stzlib/engine/src/<file>`. Never at the working tree: the
stzlib folder stands on another session's branch.

## 1. The guard comes first, and is frozen before any library runs under it

`guard/<g>_guard.haro`, and `guard/<g>_refusal.haro` when cases run in a child process. Built on the scaffolding of
`guard/numtheory_guard.haro` (scenes, `Chk` comparing `String()` of both sides, `ChkRefused`, `ChkAnswer`, a child per
risky case). The library's path comes from `STZ_<G>_DLL`.

- **Scene 0, the seam**: every registered name answers one simple call (each inside its own try).
- **Behaviour scenes**: the group's functions, with expected values read from the Zig source and computed by hand --
  never by running a library. The Zig file's own `test` blocks are a good first source. Prefer exact integers and
  short texts; for a double, choose values whose text is exact (0.5, 2.25), since answers are compared as text.
- **The input rule scene** (children): for parameters, values their type cannot hold -- a fraction, a number past the
  range, a negative where the type is unsigned, NaN, a text where a number is wanted, a number where a text is
  wanted, a missing and an extra argument -- each must be REFUSED. A refusal is the library's own when its message
  names the group (`ChkRefused` tests a lowercase word of the group and the absence of "(R3)").
- **What Zig answers on bad input is not asserted**: the guard asserts what is right. That Zig fails those cases is the
  finding.
- A guard is never run against either library of its group until the desk commits it. A dry run against a library
  that registers none of its names (it must pass nothing) is allowed and expected. `haro check` must report no error.
- Once committed, it is never edited. An assertion the guard got wrong is reported, with evidence, not fixed.

## 2. The Rust twin

- `<g>/seam.decl`: one line per registered name, in the Reg table's order -- `name  module::function(types) -> type`
  (types and forms: `bridgegen/src/lib.rs`, head). `name  module::native!` registers a native written by hand, for a
  bridge that counts or tests its arguments (see `tcp/src/native.rs`).
- `<g>/src/<g>.rs`: the group's functions, ported from the Zig function by function, the same arithmetic in the same
  order, so an overflow happens on the same inputs (overflow checks are on; a panic becomes a refusal at the seam).
- Choose each argument's type from the Zig bridge: `@intFromFloat` into `i64`, `i32`, `u32`, `u64`, `usize`, `u16` ->
  that type; a number kept as a double -> `f64` (or `finite` where NaN or infinity cannot mean anything); `gs`/`gss`
  -> `bytes` (or `text` when the Zig code needs UTF-8). Each answer from what the bridge answers: `rn(p,
  @floatFromInt(x))` -> the integer type of x; `rn(p, f)` -> `f64`; `rs`/`rs2` -> `bytes`; nothing -> `none`; `rn(p, 0)`
  after an action -> `zero`.
- **Sameness, and where it stops**: answer what the Zig answers for every value the Zig handles. Do not reproduce a
  defect: a fixed buffer that truncates or empties a text (answer it whole), a stop of the host (refuse instead). Every
  such difference is written in the group's report lines as a divergence or a finding.
- Process-wide state in Zig (`var` at file level) becomes a `static` `Mutex` in Rust, taken back when poisoned.
- Standard library only. No `as` for a narrowing conversion (use `try_from`). No `unsafe` in the group's code unless it
  calls C. `cargo build --release -p stz_<g>` builds it (two jobs, offline, x86-64-v2, from `.cargo/config.toml`).

## 3. After the freeze

Run the guard against the Zig library (the shared engine's build) and the Rust library; save both outputs in
`guard/results/` with the machine's folders written as `<shared-engine>` and `<rust-target>`; run `tools/seam_gate.haro`
(identical names, same order). Fix the Rust until its guard is green, never the guard.

## 4. What it reports

Per group: names, Zig lines (group file production, bridge, entry), Rust code lines, assertions, the Zig result, the
Rust result on its first run, divergences and findings.

## 5. A call the Zig never had (RUST-ODE-SEAM-01, 2026-12-27)

The desk PORT-MAP.md names as owner of a group may add calls to its Rust crate once the shared engine runs that group in
Rust. It writes them itself, and no Zig twin.

- Branch from `origin/main`, in a worktree of its own. One commit per group, holding the code, the seam lines and the guard.
- The code goes in a module of its own; the ported modules change only where the new code must reach something private.
- The seam lines go **at the end** of `seam.decl`, under a comment with the task's name. The Zig's names keep their places,
  and `tools/seam_gate.haro` is run with `STZ_SEAM_ADDED` naming the new ones, in order.
- The guard is a new file, frozen before the code. The group's frozen guards are not edited: they must stay green, whole.
- `cargo build --offline --locked -j2 -p stz_<g>` under `jobcap.py`. No new crate without asking this desk first.
- Asked of this desk at the end: a read of the diff. Then the build of the shared library and its check go as for a switch.
- **What it costs, to say in the commit**: the group's Zig library no longer covers it. Going back to the kept Zig file
  loses these calls, so the face that uses them answers that the engine lacks them, and says so in words.
- An answer whose length the caller names (a width, a count) takes its memory from `stz_seam::room`, never
  `Vec::with_capacity` or `repeat`: memory that cannot be had is then a refusal, not the end of the program.
