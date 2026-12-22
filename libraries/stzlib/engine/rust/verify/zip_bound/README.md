# zip_bound -- a proof that an archive entry never reaches past its data

When the engine writes a zip archive, it receives one block of data and a list of sizes, and cuts the block into
entries. The sizes come from outside as text. `entry_end`, in `compress/src/zip.rs`, decides where an entry ends, or
refuses the size. This folder proves, with [Verus](https://github.com/verus-lang/verus), that for **every** position,
size and length:

- an answer is exactly the position plus the size, and is inside the data;
- a refusal means that the entry would have ended past the data;
- a loop that cuts one entry after another in this way never cuts outside the block.

A test tries some values. A proof covers all of them, the ones nobody thought of included.

| File | What it is |
|---|---|
| `zip_bound.rs` | the function, word for word as shipped, with what it promises, and the loop |
| `check.py` | runs Verus on it, and on five copies broken on purpose, which Verus must reject |

The function in the proof and the function in the library cannot drift apart: `cargo test -p stz_compress` compares
the two texts. After a change to either, run `check.py` again.

**What the proof does not cover:** the reading of a size from its text, and the reading of an existing archive. The
proof also trusts Verus, its solver Z3, the Rust compiler, and Verus's own statement of what `checked_add` does.

## Running it

Verus is not needed to build the engine, and nothing here is part of the workspace. The proof was checked with:

| Tool | Version | Licence |
|---|---|---|
| Verus | 0.2026.12.20.7c69201, from its GitHub releases; its archive holds its own Z3 | MIT |
| Rust | 1.100.1, `x86_64-pc-windows-msvc`, minimal profile, the version this Verus asks for | MIT or Apache-2.0 |

Set `RUSTUP_HOME` to a folder of its own to keep this Rust apart from the one that builds the engine, and
`RUSTUP_TOOLCHAIN` to `1.100.1-x86_64-pc-windows-msvc`, with `rustup` on the PATH. Then:

    rustup toolchain install 1.100.1-x86_64-pc-windows-msvc --profile minimal
    python -I check.py <path of the verus executable> <an empty folder>

The sizes, the SHA-256 of each download and the verdicts are in `guard/results/zip-bound-verus.txt`.
