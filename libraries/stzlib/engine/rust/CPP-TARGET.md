# The C++-backed crates: their target, their linker, and how to build them

RUSTPORT-CPP-01, ruled (a) on 2026-12-03. This page is the recipe for every Rust crate of the engine that links C++
compiled by `zig c++`: today stz_asp (clingo 5.8.3), stz_highs (HiGHS 1.16.0) and stz_z3 (Z3); next ggml (matrix,
neural) and harfbuzz (gpu), which follow it as written here.

## 1. The target: `x86_64-pc-windows-gnullvm`

`zig c++` compiles C++ against LLVM's C++ library (libc++ and libc++abi) and against the Universal C Runtime of
Windows (the UCRT). A Rust crate that links those objects must link the same two runtimes, once each.

rustc's usual Windows target here, `x86_64-pc-windows-gnu`, links a different pair: the older C runtime msvcrt, and
GCC's runtime, through GNU ld. Measured on that target (RUSTPORT-CPP-01, the report of 2026-12-03):

- GNU ld 2.44 refuses clang's weak definitions of operator new and delete ("multiple definition of
  `.weak._Znwy.default.__clang_call_terminate'"), and leaves them undefined;
- with rust-lld in its place, a small C++ probe links and runs, but clingo then stops on libc++abi's
  `__cxa_thread_atexit_impl`, and linking mingw's own runtime first to supply it collides with the UCRT over `exit`
  and `_exit`: two C runtimes in one DLL.

The target `x86_64-pc-windows-gnullvm` is mingw-w64 over the UCRT, with libc++, libunwind and LLVM's linker lld: the
same runtimes zig's C++ is built for. It is a standard rustc target; its standard library is a rustup component:

    rust-std 1.99.1 for x86_64-pc-windows-gnullvm, added to the stable toolchain on 2026-12-03
    from https://static.rust-lang.org/dist/2026-10-15/rust-std-1.99.1-x86_64-pc-windows-gnullvm.tar.xz
    SHA-256 8ddc26705e13c46530c898524b0d2657b7d416a25e8d9ffe369a97b23a619bf6 (verified by rustup), 142 MB installed

Every other crate of the workspace keeps building for `x86_64-pc-windows-gnu`. A C++-backed crate refuses, in its
build script and before any compiler runs, a build for any target but gnullvm ("stz_highs links C++ and builds for
x86_64-pc-windows-gnullvm only, with zig as its linker, not for x86_64-pc-windows-gnu: see engine/rust/CPP-TARGET.md
(RUSTPORT-CPP-01)"), which would otherwise end in a link error that does not say why. So a build of the whole
workspace for windows-gnu leaves every C++-backed crate out (`--exclude stz_asp --exclude stz_highs --exclude stz_z3
--exclude stz_ggml --exclude stz_matrix --exclude stz_neural --exclude stz_gpu`, and stz_gui once it lands), and builds
them apart, as section 5 says. stz_matrix and stz_neural are built in separate cargo invocations, never one: cargo
merges features across a build, and the two take stz_ggml with different features (the hook stub, llamafile). A gnullvm build with no linker named (section 2) is refused by the build script
too when the script runs; when its output is already there, rustc says it instead: "linker
`x86_64-w64-mingw32-clang` not found".

## 2. The linker: zig, through `tools/zig-cc-gnullvm.cmd`

rustc links gnullvm through a clang driver; its default name for one, `x86_64-w64-mingw32-clang`, is not installed.
`zig cc -target x86_64-windows-gnu` is such a driver, already on the machine. The wrapper
`engine/rust/tools/zig-cc-gnullvm.cmd` calls it with the CPU every group is built for (x86-64-v2,
SUBSTRATE-CPU-01) and changes three of the arguments rustc passes:

| rustc passes | the wrapper | why |
|---|---|---|
| `-Wl,<file>.def` | passes `<file>.def` | the module definition file naming a cdylib's exports; zig refuses it as a linker argument ("unsupported linker arg") and takes the same file as an input |
| `-lmsvcrt` | drops it | Rust's libc crate names msvcrt on both mingw targets; on gnullvm it stands for the C runtime, which zig links itself as the UCRT, and zig has no library of that name |
| `-Wl,-O1` | drops it | GNU ld's optimisation level; lld reports it as deprecated and ignores it, and the warning is the only one the link printed |

Every argument goes to zig through a response file, with backslashes made slashes: a link line can pass the 8,191
characters a cmd variable holds. When rustc's own line passes about 6,000 characters, rustc hands the linker a
response file instead (`@<file>`, one argument a line, a backslash and a space each escaped by a backslash); the
wrapper reads it, unescapes each line and applies the same three changes. Both ways were run: the probe of section 4
links either way, and a response file in rustc's format, with spaces in its paths, links a DLL.

The wrapper is a cmd script, and cmd reads a script while it runs it: do not edit it while a link may be running (a
link made during an edit read half of each version and failed; the same link run again passed).

The wrapper is named for ONE build at a time, through cargo's variable for the target's linker -- never in a global
cargo configuration, which would also reach crates and desks this recipe is not for:

    CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=<repository>/libraries/stzlib/engine/rust/tools/zig-cc-gnullvm.cmd

The zig it runs is the one the variable `STZ_ZIG` names, or `zig` on the PATH (0.15.2 here). The C++ compile in each
build script uses the same zig, with the same rule.

## 3. What is linked

| library | asked for by | what it is |
|---|---|---|
| `lib<name>.a` | the crate's build script | the vendored C and C++ compiled by `zig cc` / `zig c++` (`-target x86_64-windows-gnu -mcpu=x86_64_v2 -O2` and the flags build.zig used at 9f08c4dec), archived by `zig ar` |
| `-lc++` | the crate's build script | to zig, its own libc++ and libc++abi, built for the link's target and CPU and kept in zig's global cache |
| `-lunwind` | Rust's standard library | to zig, its own libunwind; C++ exceptions and Rust panics unwind through it |
| the UCRT | zig | mingw-w64's import libraries of the UCRT (`api-ms-win-crt-*`) |
| `kernel32`, `ntdll`, `userenv`, `ws2_32`, ... | Rust's standard library | mingw-w64's import libraries, from zig's definitions |
| `dbghelp` | stz_z3's build script | Z3's debug.cpp |

So a built DLL imports the UCRT, KERNEL32 and ntdll, and no msvcrt.dll. The Zig engine's stz_asp.dll imports the same
UCRT set; the Rust one adds api-ms-win-core-synch (WaitOnAddress, Rust's locks).

## 4. Static constructors and exceptions

C++ runs code before `main`: the constructors of static objects (std::cerr's, clingo's, the option tables of HiGHS,
the tactics Z3 registers). Zig's own DLL entry never runs them, which is why build.zig gives these libraries the entry
`DllMainCRTStartup`. A Rust cdylib on gnullvm is entered through mingw-w64's `DllMainCRTStartup` (dllcrt2.o), which
runs them: nothing is needed in the crate.

The probe of RUSTPORT-CPP-01 measured it on this target and this link. A C++ archive compiled by `zig c++` holds a
static object whose constructor sets a number to 42, a function that throws a `std::runtime_error` and catches it,
and a function that writes to `std::cerr` and builds a `std::vector<std::string>`. Linked into a Rust cdylib for
gnullvm through the wrapper, and called from a Rust program that loads the DLL:

| question | answer wanted | answer read |
|---|---|---|
| did the static constructor run when the DLL loaded? | 42 | 42 |
| is an exception thrown in the C++ caught in the C++? | 5 (the length of "boom!") | 5 |
| do std::cerr and std::string work? | 4 | 4 |

An exception never crosses into Rust: clingo's, HiGHS's and Z3's C interfaces catch their own before they return, and
a Rust panic is caught by `stz_seam::call` before it leaves the DLL.

## 5. The build command

One tree at a time, with two jobs (`.cargo/config.toml`), under a memory cap on this machine -- jobcap.py of
LOGIC-ZIGJ-01, `python -I jobcap.py --mb 6000 -- <the cargo command>`, which also prints the peak:

    RUSTUP_TOOLCHAIN=stable
    RUSTUP_AUTO_INSTALL=0
    CARGO_TARGET_DIR=<the desk's Rust target folder>
    CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=<repository>/libraries/stzlib/engine/rust/tools/zig-cc-gnullvm.cmd

    cargo build --release -p stz_asp --target x86_64-pc-windows-gnullvm

The DLL lands in `<CARGO_TARGET_DIR>/x86_64-pc-windows-gnullvm/release/stz_asp.dll`, beside the folder the
windows-gnu crates land in: that folder is the Rust column of these groups. Unit tests run the same way, with
`cargo test` in place of `cargo build`.

A first build compiles the vendored tree; zig keeps every object in its global cache, so a later build with the same
flags -- for another target folder, or `cargo test` -- reads them back in seconds.

## 6. Measured, 2026-12-03

Each build under a cap of 6,000 MB committed, two compilers at a time; the peak is the job's committed memory at its
highest. The size of the Zig engine's DLL, built at 9f08c4dec, is beside it.

| crate | sources | first build | peak | a relink | DLL | the Zig DLL |
|---|---|---|---|---|---|---|
| stz_asp | 81 C++ | 204 s | 1,954 MB | 9 s, 1,475 MB | 4,045,312 bytes | 4,921,856 bytes |
| stz_highs | 237 C and C++ | 441 s | 2,364 MB | 8 s, 899 MB | 5,809,152 bytes | 6,643,200 bytes |
| stz_z3 | 890 C++ | 1,751 s | 1,840 MB | 11 s, 898 MB | 24,005,632 bytes | 30,810,624 bytes |

stz_asp's first build is the compile measured on windows-gnu (the objects are the same: zig compiles them for zig's
target, whatever rustc's is); its gnullvm build read them back from zig's cache. stz_highs's first build compiled
every source and then failed its link, made while the wrapper was being edited (section 2); the relink is that link
run again. stz_z3's first build began by waiting for another build's lock on the shared target folder; the 1,751 s
hold that wait.

In each real DLL, loaded by a small program the way Haro loads it (LoadLibrary, `rpp_abi_version`, `rpp_init` with a
host table of that program's own) and asked a few questions -- a check of the C++ runtime, not the group's guard:

- stz_asp: ABI 3, 9 names; clingo 5.8.3 answers; `a :- not b. b :- not a.` solves (10) to the two answer sets {a}
  and {b}; `p(a :- q.` is refused as LOGIC-ASP-SYNTAX with clingo's own message -- clingo's parser throws and its C
  interface catches, inside the DLL.
- stz_highs: ABI 3, 3 names; HiGHS 1.16.0 answers; the first model of highs.rs's tests solves to 130 at x = (30, 20),
  HiGHS's status 7 (optimal), and its check reads a violation of 2 at (31, 20).
- stz_z3: ABI 3, 2 names; Z3 5.3.3 answers; `x > 2, x < 4` is sat with x = 3; `x < x` is unsat; `(assert (> y`
  answers LOGIC-SMT-ERROR with Z3's own "unknown constant y" -- Z3's parser throws and Z3 catches, inside the DLL.

The unit tests of stz_asp (2) and stz_highs (2) pass on this target; stz_z3 has none.

For a new C++-backed crate (ggml, harfbuzz): copy the driver of stz_asp's build.rs (the part below "the driver", the
same in the three crates), give it its file list and flags from build.zig, and build it with section 5.
