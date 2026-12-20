# S2: the shared engine's build takes Rust groups

For the Haro desk, from the stzlib-rust desk, 2026-12-19. Row HARO-ENGINE-RUSTBUILD-01. Step S2 of `SWITCH-PLAN.md`.

The shared engine is built by Haro's `engine/build_engine.py`, which is the Haro desk's file. This page says what
option it gains and the exact commands that option runs. They are the commands this desk has used since 2026-12-16
to put Rust libraries in its own engine folders, and they were run once more against a copy made by
`build_engine.py` (section 6).

## 1. What changes, and what does not

- `build_engine.py` gains one option: `--rust=<group>,<group>,...` (or `--rust=all`), read with `--build`.
- Haro's VM does not change. A Rust library exports `rpp_init` and `rpp_abi_version` and registers the Zig library's
  names; Haro loads `zig-out/bin/<group>.dll` as it does today.
- The Zig build of every other group runs as today. The copy, the patches and `BUILT.txt` stay as they are.
- `data/`, `src/mtls_certs/`, `wgpu_native.dll` and `accesskit.dll` still come from the copy and the Zig build. The
  Rust gpu, a11y and gui libraries load the same two vendored DLLs from the same folder.

## 2. Where the list of groups lives

`engine/rust/GROUPS.tsv`, owned by this desk, is in the copy already: `git archive` of `libraries/stzlib/engine` takes
`engine/rust` with it. One line a group, three fields separated by tabs:

    stz_numtheory	numtheory	x86_64-pc-windows-gnu
    stz_highs	highs	x86_64-pc-windows-gnullvm

The group is the DLL's name, which is also the cargo package's name; the folder is the crate under `rust/`; the target
is rustc's. 96 groups: 89 for `x86_64-pc-windows-gnu`, and 7 C++-backed ones (asp, gpu, gui, highs, matrix, neural,
z3) for `x86_64-pc-windows-gnullvm`. `build_engine.py` keeps no list of its own. A name given to `--rust` that is not
in the file is refused before anything is built.

## 3. The steps, for each group named

1. **The toolchain.** `rustc -V` must begin `rustc 1.99.1 ` (the pin in `rust/rust-toolchain.toml`), run with
   `RUSTUP_TOOLCHAIN=stable` and `RUSTUP_AUTO_INSTALL=0`, so rustup is never asked to fetch anything. Anything else is
   refused before any build. Cargo and rustc are in `%USERPROFILE%\.cargo\bin`.
2. **One cargo invocation per group**, run in `<dst>/rust`:

       cargo build --release --offline -j2 -p <group>
       cargo build --release --offline -j2 -p <group> --target x86_64-pc-windows-gnullvm     (a gnullvm group)

   with `CARGO_TARGET_DIR=<dst>/rust-target` and, for a gnullvm group only,
   `CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=<dst>/rust/tools/zig-cc-gnullvm.cmd`. That script calls `zig` on the
   PATH, or the one `STZ_ZIG` names. One group per invocation because cargo merges features across a build, and
   stz_matrix and stz_neural take stz_ggml with different features (`CPP-TARGET.md`, section 1). Two jobs and offline
   are also set by `rust/.cargo/config.toml`; the flags say it again on the command line.
3. **The library** is `<dst>/rust-target/release/<group>.dll`, or
   `<dst>/rust-target/x86_64-pc-windows-gnullvm/release/<group>.dll` for a gnullvm group.
4. **Into the engine.** If `zig-out/bin/<group>.dll` is a Zig library, it is moved to
   `zig-out/zig-replaced/<group>.dll` first (once: a later Rust build does not overwrite the kept Zig). Then the Rust
   library is copied to `zig-out/bin/<group>.dll`.
5. **The record.** The group's line in `BUILT.txt` reads `built rust <sha256 of the DLL>` where a Zig group reads
   `built`. A failed build reads `FAILED`, and the stderr tail is printed as for a Zig batch.

`rust-target` joins `KEEP`, so a refresh of the copy keeps cargo's cache as it keeps `.zig-cache`.

**Order.** The Zig batches run first, over the domains *not* named in `--rust`; then the Rust groups, one at a time.
A group named in `--rust` is not built by Zig.

## 4. Going back

A group goes back to Zig with a build that does not name it in `--rust`. Before its Zig batch, `build_engine.py`
moves `zig-out/zig-replaced/<group>.dll` back to `zig-out/bin/` if it is there; if it is not, it deletes the Rust DLL
from `zig-out/bin/`, so Zig's install step writes its own. `BUILT.txt` then reads `built` again. A wave that goes
back costs one build, because nothing has been deleted.

**One group carries a new name** (SOFTANZUTER-NAME-01, 2026-12-20): the Rust group `stz_agentslots` replaces the Zig
group `stz_softanzuter`, so the two libraries never share a file name. Steps 3 and 4 apply as written: there is no Zig
`stz_agentslots.dll` to keep, and the Zig `stz_softanzuter.dll`, built by its own batch as before, stays beside it. The
loader (`engine/stz_agentslots.haro`) takes `stz_agentslots` when the folder has it and `stz_softanzuter` otherwise, so
the switch is the Rust library's arrival and going back is its deletion, which section 4 already does.

## 5. The limits

Every build runs under `engine/tools/jobcap.py`, one cargo invocation at a time, and the free-space floor of the Zig
batches (11 GB) is checked before each group. The figures are in section 6. Each Rust group builds its own vendored C
or C++ with `zig cc` through stz_cbuild; a cold build of stz_crypto or stz_tls compiles Mbed TLS (109 files, about
6 minutes on this machine).

## 6. The check

The commands of section 3 were run by this desk on 2026-12-19, cold, against a copy `build_engine.py` made from
stzlib fe1f51f40 (`--dst`, a folder of this desk's own), for three groups: one pure Rust, one Rust over a C library,
and one C++-backed.

| Group | Kind | Cold build | Guard, run by haro.exe on `zig-out/bin/<group>.dll` |
|---|---|---|---|
| stz_numtheory | pure Rust, `x86_64-pc-windows-gnu` | 9 s | 172 of 172 |
| stz_logic | Rust over Kissat (C), `x86_64-pc-windows-gnu` | 35 s | 406 of 406 |
| stz_highs | C++-backed, `x86_64-pc-windows-gnullvm` | 241 s | 76 of 76 |

All three in one run under `jobcap.py --mb 6000`: 285 s, peak committed memory 1,990 MB, the largest process 857 MB.
The Zig stz_logic.dll was moved to `zig-out/zig-replaced/`; the other two had no Zig library in that folder. The
logic guard reads 406 of 406 because that copy (fe1f51f40) is older than the Rust fix of 72e83d71b's defect (stzlib
ec6d207ef); a copy from today's main reads 405, as `guard/results/s1-zig-changes-evidence.txt` explains.

The step was run by the function in the appendix, which does exactly section 3 and is the reference for the change to
`build_engine.py`.

## 7. What this desk does after the option exists

- It sends the groups of each wave as one `--rust=` list (`SWITCH-PLAN.md`, S3), with the guards to run and the sweep to
  compare against.
- It checks the first build's `BUILT.txt` against its own SHA-256 of each library built from the same commit.
- It keeps `GROUPS.tsv` current. A group added to the engine in Rust gets its line in the same commit.

## Appendix: the reference function

The check of section 6 ran this, as `rust_build(<dst>, [<group>, ...])`. Section 4 (going back) is not in it: it is
the reverse move, made before a Zig batch.

```python
import hashlib, os, shutil, subprocess, sys, time

GNULLVM = 'x86_64-pc-windows-gnullvm'
PIN = 'rustc 1.99.1'


def rust_build(dst, groups, groups_file=None):
    rust = os.path.join(dst, 'rust')
    table = {}
    for line in open(groups_file or os.path.join(rust, 'GROUPS.tsv'), encoding='utf-8'):
        if line.startswith('#') or not line.strip():
            continue
        g, folder, target = line.rstrip('\r\n').split('\t')
        table[g] = (folder, target)
    unknown = [g for g in groups if g not in table]
    if unknown:
        print('rust: not a Rust group: ' + ' '.join(unknown) + '; nothing was built')
        return {}
    cargo_bin = os.path.join(os.environ['USERPROFILE'], '.cargo', 'bin')
    env = dict(os.environ)
    env['RUSTUP_TOOLCHAIN'] = env.get('STZ_RUST_TOOLCHAIN', 'stable')
    env['RUSTUP_AUTO_INSTALL'] = '0'
    env['CARGO_TARGET_DIR'] = os.path.join(dst, 'rust-target')
    v = subprocess.run([os.path.join(cargo_bin, 'rustc'), '-V'], env=env, capture_output=True, text=True).stdout.strip()
    if not v.startswith(PIN + ' '):
        print(f'rust: the toolchain reports {v!r}, not {PIN}; nothing was built')
        return {}
    bindir = os.path.join(dst, 'zig-out', 'bin')
    kept = os.path.join(dst, 'zig-out', 'zig-replaced')
    os.makedirs(kept, exist_ok=True)
    results = {}
    for g in groups:
        folder, target = table[g]
        cmd = [os.path.join(cargo_bin, 'cargo'), 'build', '--release', '--offline', '-j2', '-p', g]
        genv = dict(env)
        if target == GNULLVM:
            cmd += ['--target', GNULLVM]
            genv['CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER'] = os.path.join(rust, 'tools', 'zig-cc-gnullvm.cmd')
            out = os.path.join(dst, 'rust-target', GNULLVM, 'release', g + '.dll')
        else:
            out = os.path.join(dst, 'rust-target', 'release', g + '.dll')
        t0 = time.time()
        r = subprocess.run(cmd, cwd=rust, env=genv, capture_output=True, timeout=7200)
        dt = time.time() - t0
        if r.returncode != 0 or not os.path.exists(out):
            results[g] = 'FAILED'
            print(f'{g}\tFAILED\t{dt:.0f} s\n' + r.stderr.decode('utf-8', 'replace')[-800:], flush=True)
            continue
        live = os.path.join(bindir, g + '.dll')
        if os.path.exists(live) and not os.path.exists(os.path.join(kept, g + '.dll')):
            shutil.move(live, os.path.join(kept, g + '.dll'))
        shutil.copyfile(out, live)
        sha = hashlib.sha256(open(live, 'rb').read()).hexdigest()
        results[g] = 'built rust ' + sha
        print(f'{g}\tbuilt rust {sha}\t{dt:.0f} s', flush=True)
    return results
```
