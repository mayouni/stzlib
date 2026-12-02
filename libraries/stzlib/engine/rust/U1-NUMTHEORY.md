# U1 -- the seam on today's runtime: numtheory in Rust, on haro.exe

The second unit of the stzlib-rust desk (COMPASS-RUSTMOVE-01 (b)). It rebuilds the October 2026 proof of concept's
numtheory crate for Haro's native seam, ABI version 3, runs one frozen guard on haro.exe against the Zig library and
the Rust library, and measures the two as the proof of concept did.

Read at stzlib **9f08c4dec**. The three Zig files of the group (`numtheory.zig`, `ring_bridge_numtheory.zig`,
`stz_numtheory_entry.zig`) are unchanged since the proof of concept's pin (1719303b8) and unchanged on origin/main at
33ead71dc. Runtime: `haro.exe` built from haro main 6152918 (sha256 prefix 72c788e093517d4c). Toolchains: Zig 0.15.2,
rustc 1.99.1 (x86_64-pc-windows-gnu).

## What was built

| part | what it is |
|---|---|
| `seam/` (`stz_seam`) | the engine's side of Haro's seam, for every Rust group: the ABI 3 types, `rpp_init`'s registration, typed argument readers that apply the input rule, and a panic turned into a refusal |
| `numtheory/` (`stz_numtheory`) | the group: `numtheory.rs` (the arithmetic, carried from the proof of concept), `bridge.rs` (the 16 registered names), `abi.rs` (the 16 C exports), `lib.rs` (`rpp_init`, `rpp_abi_version`) |
| `guard/numtheory_guard.haro` | the frozen guard, 172 assertions, committed (3b1d70c10) before either library ran under it |
| `tools/build.haro`, `tools/seam_gate.haro`, `tools/unsafe_count.haro` | the build with the pinned toolchain; the names check; the unsafe count |
| `bench/numtheory_bench.haro`, `bench/run_bench.haro` | the bench, and its driver that alternates the two libraries |

## The two columns

| measure | Zig | Rust |
|---|---|---|
| source lines | `numtheory.zig` 240 production lines, its bridge 109, its entry 13; the shared backend `ring_api.zig` 325 | `numtheory.rs` 287 code lines, `bridge.rs` 44, `abi.rs` 17, `lib.rs` 12; the shared `stz_seam` 208 |
| registered names | 16 | 16 -- **identical and in the same order** (`seam_gate.haro`: PASS) |
| **the frozen guard on haro.exe** | **156 of 172**: every one of the 156 carried assertions; none of the 16 new ones (below) | **172 of 172, on the first run** |
| build, one job pair (`-j2`) | 38 s (`build_engine.py`), 40 s (again, `-Dcpu=x86_64_v2`) | 3.8 s to 9.2 s cold, three builds |
| library bytes | 741,888 (ReleaseSafe, the build machine's CPU, as the engine ships); 729,600 (ReleaseSafe, x86-64-v2) | 295,936 (release: overflow checks, unwinding, LTO, stripped; x86-64-v2) |
| libraries it imports | KERNEL32, ntdll, four `api-ms-win-crt-*` (the Universal C runtime) | KERNEL32, ntdll, msvcrt, `api-ms-win-core-synch-l1-2-0` |
| bench, x86-64-v2 both, 5 rounds alternated | sections S1-S7, medians summed: 3,510 ms | 3,469 ms: **0.988 of Zig**; sections 0.888 to 1.048; the control S0 moved 1.005; every check value agrees |
| unsafe code | -- | 12 sites in 568 code lines, **2.1 per cent**: 8 in `stz_seam`, 2 in `lib.rs`, 2 in `bridge.rs`'s one macro; **none in the arithmetic** (the proof of concept had 2 there, a `static mut` table, now a `Mutex`) |

The size row compares each library as it is built to ship. The Zig library keeps the stack-trace support ReleaseSafe
carries; the Rust library is stripped. The proof of concept, comparing like builds, measured Rust about 20 per cent
larger.

## What the 16 new assertions found

Scenes 7 and 8 of the guard send what the October guard did not: values a parameter's type cannot hold, and values
whose answer the type cannot hold. Each runs in a child process, so a library that stops the host is read as an exit
code.

| case | Zig library | Rust library |
|---|---|---|
| `gcd(12.5, 18)` | answers 6 (the fraction dropped) | refused: argument 1 is 12.5, which is no whole number |
| `gcd(9.3e18, 1)`, `gcd(-9.3e18, 1)`, `gcd(infinity, 1)`, `gcd(NaN, 1)` | **stops the host** (exit code 3) | refused: outside the range of a 64-bit integer |
| `nth_prime(3000000000)`, `fibonacci(-2147483649)`, `factor_at(3000000000)` | **stops the host** | refused: outside the range of a 32-bit integer |
| `gcd("12", 18)` | answers 18 (the text read as 0) | refused: a text where a number is wanted |
| `gcd(12)`, `gcd(12, 18, 5)` | answer 12 and 6 (the missing one read as 0; the extra one ignored) | refused: takes 2 arguments |
| the library answers after a refusal | the host stopped at the refusal | answers `gcd(12, 18) = 6` |
| `fibonacci(93)`, `lcm(2^40, 2^40 + 1)`, `gcd(-2^63, 0)` | **stops the host** (an overflow in ReleaseSafe) | refused: the engine could not compute this call (the overflow named) |
| `factor_at(-1)` | **stops the host** (`@intCast` of a negative index) | -1, as for an index past the end |

So on haro.exe, of the 15 inputs, the Zig library stops the host process on 11 and converts 4 to a wrong value
without a word; the 16th assertion, an answer after a refusal, fails because the host stopped. This is SUBSTRATE-INPUT-01, measured on today's runtime, and the input rule answers it in
`stz_seam`, once, for every group to come.

## Divergences from the Zig column, recorded

The port claims sameness with the Zig column, and sameness is not rightness. Where the Rust library answers
differently, it is here, and none of it was fixed silently:

1. **The input rule** (11 cases above): a refusal where Zig converts or stops. Fixing the Zig column is the 2,136
   `@intFromFloat` sites; the Rust bridge generator (U2) carries the rule to every group instead.
2. **An answer the type cannot hold** (3 cases): a refusal where Zig stops the host. In Rust a panic is caught at the
   seam (`panic = "unwind"`, `catch_unwind`); the arithmetic is the Zig one, with overflow checks on, so it overflows
   on the same inputs.
3. **`factor_at` with a negative index** answers -1; in Zig it stops the host. A defect of the Zig column, recorded as
   NUMTHEORY-NEGINDEX-01; the group has no owning desk (no library code calls it), so it is reported to Central.
4. **An integer answer crosses as an integer, exactly.** The Zig bridge answers a double, which rounds an answer past
   2^53; Haro turns a whole double below 2^53 back into the same integer, so the two agree below 2^53, where every
   expected value of the guard lies. No assertion sends an answer above 2^53, so this one is untested by design.

## Two findings about the build, for the units after this one

- **`build_engine.py` empties its folder at each refresh**, keeping only `.zig-cache`, `zig-out`, `BUILT.txt` and
  `REF.txt`. The first Rust build, put in the desk's engine folder, was deleted by the next Zig build. Rust output
  lives outside it (`STZ_RUST_TARGET`); when a group switches, the Haro desk is asked to make the script build or
  collect the Rust library into the shared engine's `zig-out/bin`.
- **The pinned toolchain is installed under the name `stable`.** `rust-toolchain.toml` pins `1.99.1`; asking rustup
  for that name would fetch a toolchain, which is an install. `tools/build.haro` checks that `rustc -V` reports
  exactly the pinned version and runs the installed one. Installing the toolchain under its own name is the
  Principal's, and changes nothing measured here.

## Why numtheory does not switch yet

The group is green for Rust, and it stays Zig in the shared engine for now, for three reasons that U1 cannot remove:
the switch rule asks for a recording of real calls replayed through both libraries, and **no library code calls
numtheory** (PORT-MAP.md), so there is no application to record; the group has no owning desk to tell; and the shared
engine's build is the Haro desk's to change. The question of what to do with the 22 groups nobody calls goes to the
Principal with the end date.

## How to run it again

```
STZ_RUST_TARGET=<folder outside any engine copy> haro tools/build.haro stz_numtheory
python <haro>/engine/build_engine.py --dst=<folder> --ref=9f08c4dec --build stz_numtheory
cd guard;  STZ_NUMTHEORY_DLL=<library> haro numtheory_guard.haro
cd tools;  STZ_ZIG_DLL=<zig library> STZ_RUST_DLL=<rust library> haro seam_gate.haro
cd bench;  STZ_BENCH=numtheory_bench.haro STZ_DLL_A=<zig> STZ_DLL_B=<rust> STZ_ROUNDS=5 haro run_bench.haro
cd tools;  haro unsafe_count.haro ../seam/src/lib.rs ../numtheory/src/*.rs
```

The result files are in `guard/results/` and `bench/results/`, with the machine's folders written as `<zig-engine>`,
`<rust-target>` and `<shared-engine>`.
