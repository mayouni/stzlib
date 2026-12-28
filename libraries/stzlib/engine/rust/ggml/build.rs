// stz_ggml: ggml 0.29.0 with Softanza's patches (vendor/ggml, unchanged since stzlib 9f08c4dec; its NOTICE and
// VERSION.txt say what is patched and pruned), compiled by `zig cc` / `zig c++` as build.zig's addGgml compiles it at
// 9f08c4dec:
//
//   C    src/ggml.c, src/ggml-alloc.c, src/ggml-quants.c, src/ggml-cpu/quants.c, src/ggml-cpu/arch/x86/quants.c and
//        src/ggml-cpu/ggml-cpu.c, with -DGGML_VERSION="0.0.0-stz" -DGGML_COMMIT="stz" -DGGML_USE_CPU
//        -DGGML_SCHED_MAX_COPIES=4 -DNDEBUG -fno-sanitize=undefined
//   C++  the eighteen files below, with the same definitions, -std=c++17 and -fno-sanitize=undefined
//   the include folders include, src, src/ggml-cpu, src/ggml-cpu/arch/x86
//
// The feature `llamafile` is build.zig's `tiny` (true for stz_neural only): -DGGML_USE_LLAMAFILE on ggml-cpu.c, and
// src/ggml-cpu/llamafile/sgemm.cpp compiled with the C++ flags. Without it these are the 24 translation units of
// stz_matrix; with it, the 25 of stz_neural. Cargo builds a dependency once per build with the union of the features
// its dependents ask for, so stz_matrix and stz_neural are built in separate cargo invocations (each lands in its own
// folder of the target directory): built together, stz_matrix would get llamafile's products.
//
// The feature `two-levels` (stz_neural only, SUBSTRATE-CPU-SPEED-01) compiles the files of src/ggml-cpu, ggml's
// arithmetic, a second time for x86-64-v3 (AVX2, FMA, F16C). Every name those objects define is then given the prefix
// `stz_v3_` in the object file itself (`rename_defined`), the C++ templates and inline functions included: two
// functions of one name would let the linker keep the v3 one for both, and a processor without AVX2 would stop on it.
// The rest of ggml calls into those files by one name, ggml_backend_cpu_reg, and the crate by two, ggml_graph_plan and
// ggml_graph_compute: src/level.rs chooses a copy for those two, once, by what the processor has.
//
// Before anything is compiled, the layout lib.rs declares is checked against the headers: a C file of _Static_asserts
// (the size and every field offset of struct ggml_tensor, ggml_init_params, ggml_cplan, gguf_init_params and
// ggml_type_traits, and the value of every constant lib.rs declares) is compiled (and its object left aside). lib.rs asserts the
// same numbers of its own declarations at compile time, so a header that moves a field, or a declaration that does,
// stops the build.
//
// THE C++ RUNTIME and THE TARGET (RUSTPORT-CPP-01, ruled (a)): as stz_asp, stz_highs and stz_z3 -- this crate builds
// for x86_64-pc-windows-gnullvm, linked by zig through engine/rust/tools/zig-cc-gnullvm.cmd, and refuses any other
// target before a compiler runs; engine/rust/CPP-TARGET.md is the recipe. ggml's C++ static state needs no
// constructor run at load (build.zig's note: "ctor-independent per-global patches", vendor/ggml/NOTICE), and a Rust
// cdylib on gnullvm runs them anyway.
//
// The driver below the line is stz_asp's, with the second level added.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// The header facts lib.rs declares, each checked against the headers by the C compiler.
const LAYOUT: &[(&str, u64)] = &[
    ("sizeof(struct ggml_tensor)", 336),
    ("offsetof(struct ggml_tensor, type)", 0),
    ("offsetof(struct ggml_tensor, buffer)", 8),
    ("offsetof(struct ggml_tensor, ne)", 16),
    ("offsetof(struct ggml_tensor, nb)", 48),
    ("offsetof(struct ggml_tensor, op)", 80),
    ("offsetof(struct ggml_tensor, op_params)", 84),
    ("offsetof(struct ggml_tensor, flags)", 148),
    ("offsetof(struct ggml_tensor, src)", 152),
    ("offsetof(struct ggml_tensor, view_src)", 232),
    ("offsetof(struct ggml_tensor, view_offs)", 240),
    ("offsetof(struct ggml_tensor, data)", 248),
    ("offsetof(struct ggml_tensor, name)", 256),
    ("offsetof(struct ggml_tensor, extra)", 320),
    ("offsetof(struct ggml_tensor, padding)", 328),
    ("sizeof(struct ggml_init_params)", 24),
    ("offsetof(struct ggml_init_params, mem_size)", 0),
    ("offsetof(struct ggml_init_params, mem_buffer)", 8),
    ("offsetof(struct ggml_init_params, no_alloc)", 16),
    ("sizeof(struct ggml_cplan)", 56),
    ("offsetof(struct ggml_cplan, work_size)", 0),
    ("offsetof(struct ggml_cplan, work_data)", 8),
    ("offsetof(struct ggml_cplan, n_threads)", 16),
    ("offsetof(struct ggml_cplan, threadpool)", 24),
    ("offsetof(struct ggml_cplan, abort_callback)", 32),
    ("offsetof(struct ggml_cplan, abort_callback_data)", 40),
    ("offsetof(struct ggml_cplan, use_ref)", 48),
    ("sizeof(struct gguf_init_params)", 16),
    ("offsetof(struct gguf_init_params, no_alloc)", 0),
    ("offsetof(struct gguf_init_params, ctx)", 8),
    ("sizeof(struct ggml_type_traits)", 56),
    ("offsetof(struct ggml_type_traits, type_name)", 0),
    ("offsetof(struct ggml_type_traits, blck_size)", 8),
    ("offsetof(struct ggml_type_traits, blck_size_interleave)", 16),
    ("offsetof(struct ggml_type_traits, type_size)", 24),
    ("offsetof(struct ggml_type_traits, is_quantized)", 32),
    ("offsetof(struct ggml_type_traits, to_float)", 40),
    ("offsetof(struct ggml_type_traits, from_float_ref)", 48),
    ("sizeof(enum ggml_type)", 4),
    ("sizeof(enum ggml_op)", 4),
    ("sizeof(enum ggml_status)", 4),
    ("sizeof(enum gguf_type)", 4),
    ("sizeof(bool)", 1),
    ("GGML_MAX_DIMS", 4),
    ("GGML_MAX_SRC", 10),
    ("GGML_MAX_NAME", 64),
    ("GGML_MAX_OP_PARAMS", 64),
    ("GGML_MEM_ALIGN", 16),
    ("GGML_DEFAULT_N_THREADS", 4),
    ("GGML_DEFAULT_GRAPH_SIZE", 2048),
    ("GGML_TYPE_F32", 0),
    ("GGML_TYPE_F16", 1),
    ("GGML_TYPE_Q8_0", 8),
    ("GGML_TYPE_I32", 26),
    ("GGML_OP_NONE", 0),
    ("GGML_OP_MUL_MAT", 29),
    ("GGML_OP_POOL_MAX", 0),
    ("GGML_OP_POOL_AVG", 1),
    ("GGML_STATUS_SUCCESS", 0),
    ("GGML_ROPE_TYPE_NORMAL", 0),
    ("GGML_ROPE_TYPE_NEOX", 2),
    ("GGML_SCALE_MODE_NEAREST", 0),
    ("GGML_SCALE_MODE_BILINEAR", 1),
    ("GGML_SCALE_MODE_COUNT", 3),
    ("GGML_SCALE_FLAG_ANTIALIAS", 512),
    ("GGUF_TYPE_UINT8", 0),
    ("GGUF_TYPE_INT8", 1),
    ("GGUF_TYPE_UINT16", 2),
    ("GGUF_TYPE_INT16", 3),
    ("GGUF_TYPE_UINT32", 4),
    ("GGUF_TYPE_INT32", 5),
    ("GGUF_TYPE_FLOAT32", 6),
    ("GGUF_TYPE_BOOL", 7),
    ("GGUF_TYPE_STRING", 8),
    ("GGUF_TYPE_ARRAY", 9),
    ("GGUF_TYPE_UINT64", 10),
    ("GGUF_TYPE_INT64", 11),
    ("GGUF_TYPE_FLOAT64", 12),
    ("GGUF_DEFAULT_ALIGNMENT", 32),
    ("GGUF_VERSION", 3),
];

const DEFINES: [&str; 5] =
    ["-DGGML_VERSION=\"0.0.0-stz\"", "-DGGML_COMMIT=\"stz\"", "-DGGML_USE_CPU", "-DGGML_SCHED_MAX_COPIES=4", "-DNDEBUG"];

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let g = manifest.join("../../vendor/ggml");
    let includes: Vec<PathBuf> =
        ["include", "src", "src/ggml-cpu", "src/ggml-cpu/arch/x86"].iter().map(|i| g.join(i)).collect();
    let tiny = std::env::var_os("CARGO_FEATURE_LLAMAFILE").is_some();
    let two = std::env::var_os("CARGO_FEATURE_TWO_LEVELS").is_some();
    check_target("ggml");
    check_layout(&includes);

    let cflags: Vec<&str> = DEFINES.iter().copied().chain(["-fno-sanitize=undefined"]).collect();
    let cflags_tiny: Vec<&str> = cflags.iter().copied().chain(["-DGGML_USE_LLAMAFILE"]).collect();
    let cxxflags: Vec<&str> = DEFINES.iter().copied().chain(["-std=c++17", "-fno-sanitize=undefined"]).collect();
    let files = |names: &[&str]| -> Vec<PathBuf> { names.iter().map(|n| g.join(n)).collect() };
    let mut parts = vec![
        Part {
            compiler: "cc",
            fast: false,
            flags: &cflags,
            files: files(&[
                "src/ggml.c",
                "src/ggml-alloc.c",
                "src/ggml-quants.c",
                "src/ggml-cpu/quants.c",
                "src/ggml-cpu/arch/x86/quants.c",
            ]),
        },
        Part { compiler: "cc", fast: false, flags: if tiny { &cflags_tiny } else { &cflags }, files: files(&["src/ggml-cpu/ggml-cpu.c"]) },
        Part {
            compiler: "c++",
            fast: false,
            flags: &cxxflags,
            files: files(&[
                "src/ggml.cpp",
                "src/ggml-threading.cpp",
                "src/ggml-backend.cpp",
                "src/ggml-backend-reg.cpp",
                "src/ggml-backend-meta.cpp",
                "src/ggml-backend-dl.cpp",
                "src/gguf.cpp",
                "src/ggml-cpu/ggml-cpu.cpp",
                "src/ggml-cpu/ops.cpp",
                "src/ggml-cpu/vec.cpp",
                "src/ggml-cpu/binary-ops.cpp",
                "src/ggml-cpu/unary-ops.cpp",
                "src/ggml-cpu/traits.cpp",
                "src/ggml-cpu/repack.cpp",
                "src/ggml-cpu/tiled/tiled.cpp",
                "src/ggml-cpu/tiled/tiled-kernel.cpp",
                "src/ggml-cpu/arch/x86/cpu-feats.cpp",
                "src/ggml-cpu/arch/x86/repack.cpp",
            ]),
        },
    ];
    if tiny {
        parts.push(Part { compiler: "c++", fast: false, flags: &cxxflags, files: files(&["src/ggml-cpu/llamafile/sgemm.cpp"]) });
    }
    if two {
        let kernels: Vec<Part> = parts
            .iter()
            .map(|p| Part {
                compiler: p.compiler,
                fast: true,
                flags: p.flags,
                files: p.files.iter().filter(|f| f.components().any(|c| c.as_os_str() == "ggml-cpu")).cloned().collect(),
            })
            .collect();
        parts.extend(kernels);
    }
    println!("cargo::rerun-if-env-changed=CARGO_FEATURE_LLAMAFILE");
    println!("cargo::rerun-if-env-changed=CARGO_FEATURE_TWO_LEVELS");
    build("ggml", &[g], &includes, &parts);
}

/// The layout and constants lib.rs declares, asserted against the headers by the C compiler.
fn check_layout(includes: &[PathBuf]) {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let mut c = String::from(
        "/* written by stz_ggml's build.rs: the layout lib.rs declares, checked against the headers */\n\
         #include <stddef.h>\n#include <stdbool.h>\n#include \"ggml.h\"\n#include \"ggml-cpu.h\"\n#include \"gguf.h\"\n\
         #include \"ggml-alloc.h\"\n#include \"ggml-backend.h\"\n",
    );
    for (expr, val) in LAYOUT {
        c.push_str(&format!("_Static_assert(({expr}) == {val}, \"{expr} is not {val}: update lib.rs\");\n"));
    }
    let file = out.join("ggml_layout_check.c");
    std::fs::write(&file, c).expect("the layout check");
    let mut cmd = Command::new(zig());
    cmd.arg("cc").args(["-target", TARGET]).arg(format!("-mcpu={CPU}"));
    for i in includes {
        cmd.arg(format!("-I{}", i.display()));
    }
    cmd.args(DEFINES).arg("-c").arg(&file).arg("-o").arg(out.join("ggml_layout_check.o"));
    let c = cmd.spawn().unwrap_or_else(|e| panic!("zig cc (the layout check): {e}"));
    wait(c, "the layout check of lib.rs against ggml's headers");
}

// ---- the driver: stz_asp's, stz_highs' and stz_z3's, with a part's `fast` added ------------------------------------------

/// rustc's target of a C++-backed crate, and zig's name for the same ABI: mingw-w64 over the UCRT (RUSTPORT-CPP-01).
const RUST_TARGET: &str = "x86_64-pc-windows-gnullvm";
const TARGET: &str = "x86_64-windows-gnu";
const CPU: &str = "x86_64_v2";
/// The second level's CPU, and what the names its objects define begin with.
const FAST_CPU: &str = "x86_64_v3";
const FAST_PREFIX: &str = "stz_v3_";

/// Files compiled by one compiler ("cc" or "c++") with one set of flags.
struct Part<'a> {
    compiler: &'a str,
    /// compiled for FAST_CPU, its defined names given FAST_PREFIX
    fast: bool,
    flags: &'a [&'a str],
    files: Vec<PathBuf>,
}

fn zig() -> String {
    std::env::var("STZ_ZIG").unwrap_or_else(|_| String::from("zig"))
}

fn wait(c: Child, what: &str) {
    let out = c.wait_with_output().unwrap_or_else(|e| panic!("{what}: {e}"));
    if !out.status.success() {
        panic!("{what} failed:\n{}", String::from_utf8_lossy(&out.stderr));
    }
}

fn modified(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// An object's name: the source's path from its root, flattened, so no two sources share one.
fn object_name(roots: &[PathBuf], src: &Path) -> String {
    let rel = roots.iter().find_map(|r| src.strip_prefix(r).ok()).unwrap_or(src);
    format!("{}.o", rel.to_string_lossy().replace(['/', '\\', '.', ':'], "_"))
}

/// Refuses, before any compiler runs, a build the link cannot finish: a target other than gnullvm, or no linker named
/// for it (rustc's default for gnullvm, x86_64-w64-mingw32-clang, is not on this machine; zig is).
fn check_target(name: &str) {
    let target = std::env::var("TARGET").expect("set by cargo");
    if target != RUST_TARGET {
        panic!(
            "stz_{name} links C++ and builds for {RUST_TARGET} only, with zig as its linker, not for {target}: \
             see engine/rust/CPP-TARGET.md (RUSTPORT-CPP-01)"
        );
    }
    if std::env::var_os("RUSTC_LINKER").is_none() {
        panic!(
            "stz_{name}: no linker named for {RUST_TARGET}; set CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER to \
             engine/rust/tools/zig-cc-gnullvm.cmd for this build: see engine/rust/CPP-TARGET.md (RUSTPORT-CPP-01)"
        );
    }
}

/// Compiles every part two compilers at a time, archives the objects into lib<name>.a, and tells cargo to link it
/// and zig's C++ runtime.
fn build(name: &str, roots: &[PathBuf], includes: &[PathBuf], parts: &[Part]) {
    check_target(name);
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    for r in roots {
        println!("cargo::rerun-if-changed={}", r.display());
    }
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=STZ_ZIG");
    let obj_dir = out.join(format!("{name}-obj"));
    std::fs::create_dir_all(&obj_dir).expect("object folder");
    let base: Vec<String> = [String::from("-target"), String::from(TARGET), String::from("-O2"), prefix_map()]
        .into_iter()
        .chain(includes.iter().map(|i| format!("-I{}", i.display())))
        .collect();
    // the flags the objects were built with: a change rebuilds every object
    let stamp = obj_dir.join("flags.txt");
    let mut flags_now = base.join("\n");
    for p in parts {
        flags_now.push_str(&format!("\n[{} {}] {}", p.compiler, if p.fast { FAST_CPU } else { CPU }, p.flags.join(" ")));
    }
    if std::fs::read_to_string(&stamp).ok().as_deref() != Some(flags_now.as_str()) {
        let _ = std::fs::remove_dir_all(&obj_dir);
        std::fs::create_dir_all(&obj_dir).expect("object folder");
        std::fs::write(&stamp, &flags_now).expect("flags stamp");
    }
    let mut objs = Vec::new();
    let mut fast_objs = Vec::new();
    let mut running: Vec<(Child, String)> = Vec::new();
    for p in parts {
        for src in &p.files {
            let obj = if p.fast {
                let obj = obj_dir.join(format!("v3_{}", object_name(roots, src)));
                fast_objs.push(obj.clone());
                obj
            } else {
                let obj = obj_dir.join(object_name(roots, src));
                objs.push(obj.clone());
                obj
            };
            if let (Some(o), Some(s)) = (modified(&obj), modified(src))
                && o >= s
            {
                continue;
            }
            let child = Command::new(zig())
                .arg(p.compiler)
                .args(&base)
                .arg(format!("-mcpu={}", if p.fast { FAST_CPU } else { CPU }))
                .args(p.flags)
                .arg("-c")
                .arg(src)
                .arg("-o")
                .arg(&obj)
                .spawn()
                .unwrap_or_else(|e| panic!("zig {} {}: {e}", p.compiler, src.display()));
            running.push((child, format!("zig {} {}", p.compiler, src.display())));
            if running.len() == 2 {
                let (c, what) = running.remove(0);
                wait(c, &what);
            }
        }
    }
    for (c, what) in running {
        wait(c, &what);
    }
    objs.extend(rename_defined(&fast_objs));
    let archive = out.join(format!("lib{name}.a"));
    let _ = std::fs::remove_file(&archive);
    // a response file: the objects' paths pass the length of one command line
    let rsp = out.join(format!("{name}-objs.rsp"));
    let list: Vec<String> = objs.iter().map(|o| format!("\"{}\"", o.display().to_string().replace('\\', "/"))).collect();
    std::fs::write(&rsp, list.join("\n")).expect("response file");
    let ar = Command::new(zig()).arg("ar").arg("rcs").arg(&archive).arg(format!("@{}", rsp.display())).spawn().expect("zig ar");
    wait(ar, "zig ar");
    println!("cargo::rustc-link-search=native={}", out.display());
    println!("cargo::rustc-link-lib=static={name}");
    // zig's libc++ and libc++abi, the runtime the objects were compiled against: to zig cc, the linker of this target,
    // -lc++ means its own libc++, built for the target and CPU of the link; the Rust standard library already asks for
    // -lunwind, which zig cc reads as its own libunwind the same way
    println!("cargo::rustc-link-lib=c++");
}

/// Copies COFF objects with FAST_PREFIX before every external name that one of them defines, wherever the set defines or
/// uses it. A name none of them defines (the C runtime, libc++, the rest of ggml) stays as it is, so it is shared.
fn rename_defined(objs: &[PathBuf]) -> Vec<PathBuf> {
    const SYMBOL: usize = 18;
    const EXTERNAL: u8 = 2;
    const WEAK_EXTERNAL: u8 = 105;
    let u32_at = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes")) as usize;
    /// One external symbol: where its record starts, its name, and whether this object defines it.
    struct Name {
        at: usize,
        name: Vec<u8>,
        defined: bool,
    }
    let mut files = Vec::new();
    let mut defined = std::collections::HashSet::new();
    for path in objs {
        let b = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(b.len() > 20 && b[..2] == [0x64, 0x86], "{}: not a plain x86-64 COFF object", path.display());
        let table = u32_at(&b, 8);
        let count = u32_at(&b, 12);
        let strings = table + count * SYMBOL;
        assert_eq!(strings + u32_at(&b, strings), b.len(), "{}: the string table is not last", path.display());
        let mut names = Vec::new();
        let mut i = 0;
        while i < count {
            let at = table + i * SYMBOL;
            let class = b[at + 16];
            if class == EXTERNAL || class == WEAK_EXTERNAL {
                let raw = if b[at..at + 4] == [0; 4] { &b[strings + u32_at(&b, at + 4)..] } else { &b[at..at + 8] };
                let name = raw.split(|c| *c == 0).next().unwrap_or_default().to_vec();
                // a weak definition could be kept from either level; clang makes none for this target
                assert!(class != WEAK_EXTERNAL, "{}: {} is weak", path.display(), String::from_utf8_lossy(&name));
                // a section number, or a size in no section (a common symbol)
                let here = b[at + 12..at + 14] != [0, 0] || u32_at(&b, at + 8) != 0;
                if here {
                    defined.insert(name.clone());
                }
                names.push(Name { at, name, defined: here });
            }
            i += 1 + usize::from(b[at + 17]);
        }
        files.push((path, b, strings, names));
    }
    assert!(files.is_empty() || !defined.is_empty(), "the second level defines nothing");
    let mut out = Vec::new();
    for (path, mut b, strings, names) in files {
        for n in names {
            if !n.defined && !defined.contains(&n.name) {
                continue;
            }
            let offset = u32::try_from(b.len() - strings).expect("a string table under 4 GB");
            b.extend_from_slice(FAST_PREFIX.as_bytes());
            b.extend_from_slice(&n.name);
            b.push(0);
            b[n.at..n.at + 4].fill(0);
            b[n.at + 4..n.at + 8].copy_from_slice(&offset.to_le_bytes());
        }
        let size = u32::try_from(b.len() - strings).expect("a string table under 4 GB");
        b[strings..strings + 4].copy_from_slice(&size.to_le_bytes());
        let to = path.with_extension("renamed.o");
        std::fs::write(&to, &b).unwrap_or_else(|e| panic!("{}: {e}", to.display()));
        out.push(to);
    }
    out
}

/// The engine folder, written as `engine` in every source path the C compiler records (an assert's `__FILE__`), so a
/// library's bytes do not depend on the folder it was built in (RUST-REPRO-PATH-01): the nearest ancestor of the crate
/// named `engine`.
fn prefix_map() -> String {
    let m = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let engine = m.ancestors().find(|p| p.file_name().is_some_and(|n| n == "engine")).unwrap_or(&m).to_path_buf();
    format!("-ffile-prefix-map={}=engine", engine.display())
}
