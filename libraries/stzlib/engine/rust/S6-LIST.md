# The list for S6: deleting the engine's Zig

Prepared 2027-01-01 at stzlib 2f535aee4, by reading and building. **Nothing is deleted by this page.** The deletion is a
proposal of its own, for the Principal, after the week of S5 ends (2027-01-06, 19:11).

## The result

- **The Rust builds need none of it.** With every `.zig` file taken out of the engine folder, all 97 Rust libraries built:
  90 for the gnu target, 7 for gnullvm, and `stz_wasm` for the browser besides.
- **The Zig compiler stays.** `zig cc` compiles the vendored C and C++ and links seven libraries (`cbuild`,
  `tools/zig-cc-gnullvm.cmd`). What goes is Zig source, not the tool.
- **Eight things use the Zig today and need an answer first.** They are in the second table. The largest is Haro's browser
  build, and it is smaller than it looked.

## What can go

| What | Files | Lines | Notes |
|---|---|---|---|
| The libraries' sources (`src/*.zig`, `src/string/*.zig`) | 494 | 253,292 | what the 97 domains of `build.zig` reach; 423 files serve one library, 71 serve several |
| `build.zig` | 1 | 1,915 | last, with the sources |
| Programs, probes and generators reached by no library | 51 | 15,659 | `src/` 19, `tools/` 15, `tools/data/` 17; five of them need an answer below |
| Vendored C that only the Zig links: `vendor/curl`, `vendor/libuv`, `vendor/nghttp2` | 601 | 280,374 of C | the Rust http, pool, ws and reactor are written on the standard library and were built with these three absent. `SWITCH-PLAN.md` said every vendored tree stays: that is corrected here |
| C and headers the Rust crates hold a copy of: `src/stz_rmlui.cpp`, `src/clingo_build`, `src/highs_build`, `src/kissat_build`, `src/z3_build` | 10 | | each crate has its own, in `build-gen/`, `cpp/` or `kissat_build/` |

## What stays, though it sits in `src/`

| What | Who reads it |
|---|---|
| `src/quirc_full.c` | the build of stz_image |
| `src/string/data/` (13 files) | compiled into stz_string |
| `src/mtls_certs/` | the web-socket tests and the http guards |
| `src/fuzz_seeds/` (39 files) | `untrusted_media_narrated.haro` |
| `data/*.db` | stz_unidata, while a program runs |
| `vendor/accesskit`, `vendor/wgpu` | the libraries that stz_a11y and stz_gpu load while a program runs |

## What uses the Zig today

| # | What | Why it matters | Answer proposed | Whose |
|---|---|---|---|---|
| 1 | **Haro in the browser** holds forty engine modules compiled from Zig (`build_web.py`, HARO-RUSTWEB-01): 202 of the files, 123,913 lines | the page would stay for ever on the engine of its last Zig commit | take the forty from Rust. Two are ready, `stz_regex` and `stz_uuid`, and run together in one WebAssembly program; the other thirty-eight follow when the Haro desk has run these in a page (see "The forty in one program") | Haro desk, with this desk |
| 2 | **`build_engine.py`** patches `build.zig` and `ring_api.zig`, and builds with Zig every library that is not named for Rust | the next build of the shared engine would stop | Rust by default, and no Zig path. Both scripts take a commit of stzlib, so an older one still builds | Haro desk |
| 3 | **65 of the shared libraries were built before the common Rust layer changed** (27 and 28 December: a request larger than the memory is refused, a handle inside a list) | what runs is not what the source says, and the Zig would leave while that holds | build all from one commit, run the guards, share them once | this desk, then Haro |
| 4 | **The safety tests**: eight fuzz programs and three property programs (`src/fuzz_*.zig`, `src/prop_*.zig`), run by `security_gate.py` | they feed damaged files to the vendored C, which stays C: pictures, SQLite, PCRE2, TLS. Only stz_gpu has such a test in Rust | write them again in Rust before the Zig goes | security desk, with this desk |
| 5 | **Linux.** `build.zig` can name Linux and macOS. In Rust, every library but six passes `cargo check` for Linux; stz_ggml, stz_gpu, stz_gui, stz_asp, stz_highs and stz_z3 refuse, as their build scripts name Windows' target alone | after the deletion no source builds those six elsewhere. stz_matrix and stz_neural stand on stz_ggml | give the six scripts the Linux target | this desk |
| 6 | **`stz_softanzuter`**, the one library of the shared engine still built from Zig | kept for one release; its names are in stz_agentslots as aliases, and in the library only a comment still mentions it | confirm that no other repository loads it, then leave it out | this desk |
| 7 | **Library code and tests**: `StzBuildEngineWasm` (`stzBuilder.haro`, used by `stzEmulator.haro`) runs `zig build wasm`; `wasm_narrated.ring` and `deployment_narrated.ring` test it; `model_file_is_data_narrated.ring` expects more than 100 `.zig` files; `agents_door_narrated.ring` looks for `build.zig`; three Testoor tests and `sound_studio.ring` name programs that `build.zig` makes | they fail the same day | `StzBuildEngineWasm` builds the Rust `stz_wasm`, which has the same 123 exports; the tests follow; the Testoor tests take the program of Testoor's own repository | this desk, with each owner |
| 8 | **Generators**: `gen_refdata.zig` with its 17 data files and `gen_unicode_db.zig` write `data/*.db`; `gen_locale_tables.py` writes `locale_data.zig` | the data stays and could no longer be made again | write the two generators in `.haro`, and make the Python one write the Rust table | this desk |

Also to correct, with no effect on a build: `AGENTS.md`, `CLAUDE.md` and `SECURITY.md`; comments in about ninety library
files that name a `.zig` source; `shape_sweep.py`, `portmap.haro`, `bridgescan.haro` and `names_check.haro`, which read Zig and have no work
after it. About a hundred design documents tell the engine's history and stay as they are.

Not touched: the command-line program's repository holds an engine copy of its own, taken at stzlib 03b843865, and
Testoor's repository holds its own Zig sources. Neither reads this folder.

## The order

`SWITCH-PLAN.md` says group by group. **One deletion is proposed instead.** 28 of the libraries share files with one
another and hold 174,869 of the lines, so they can only go together, and each partial deletion would mean editing and
proving a `build.zig` that is about to go.

1. **Now, during the week of S5**: rows 3, 5, 6, 7 and 8 here; rows 1, 2 and 4 asked of their desks.
2. **2027-01-06, after 19:11**: read what the desks reported. An open difference stops this.
3. **The proposal to the Principal**, with what is then still open.
4. **On their yes, three commits**: the Zig sources with `build.zig`; the three vendored trees and the copied headers; the
   documents. The commit before the first is written here, and it is the way back: the whole Zig engine builds from it.
5. **After**: every Rust library built from the new main, its sum compared with the shared one, and the guards run.

## The forty in one program

`cargo check` passes for all forty on `wasm32-wasip1`, and it does not show what a link and a run show: until 2027-01-01
stz_cbuild compiled every C file for Windows, whatever the target, and stz_uuid asked `/dev/urandom` for its random bytes.

How a group is made ready, as stz_regex and stz_uuid are:

- `pub unsafe fn register(host)` in `src/lib.rs` registers the names, and `rpp_init` calls it;
- the feature `embedded`, off by default, leaves out `rpp_init` and `rpp_abi_version`, whose names forty groups share. It has
  no `default` list, because one changes the desktop library's bytes; without it they stay the same;
- a C library that several groups call is a crate of its own, which alone compiles it. `stz_pcre2` is the first, with
  `links = "pcre2"`, so cargo refuses a second. `stz_string` still compiles its own pcre2 and moves to this crate with the
  thirty-eight, as utf8proc and snowball get theirs;
- a page has no Windows and no files of a system: what a group asks of them goes through WASI (`random_get` for stz_uuid).

Of the forty, string, stk_string, unicode, natlang, list, hashmap and table compile C. No other exported name is there twice.

On wasm32-wasip1 a panic ends the program: Rust does not unwind there, so a refusal that the seam makes from a panic on
Windows stops the page. A refusal by the input rule is no panic, and answers as on Windows.
