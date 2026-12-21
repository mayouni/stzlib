// stz_z3: Z3 5.3.3 from the engine's vendor folder, compiled by `zig c++` as build.zig's addZ3 compiles it at stzlib
// 9f08c4dec -- every .cpp under vendor/z3/src (the library only: the shell, the tests and the bindings are not
// vendored) and the two sources Z3's update_api.py generates, the same include folders, the same definitions: the
// definitions of Z3's own CMake release build on Windows, and -Os, the size build the Principal took Z3 in at
// (LOGIC-Z3-SIZE-01 (b)) -- then the seam generated from seam.decl. dbghelp: Z3's debug.cpp.
//
// The generated sources and headers (api/api_commands.cpp, api/api_log_macros.cpp and .h, ast/pattern/database.h,
// util/z3_version.h) were engine/src/z3_build at 9f08c4dec; they are copied unchanged into build-gen/, so this crate
// builds from the vendor folder alone.
//
// THE C++ RUNTIME (RUSTPORT-CPP-01, ruled (a)) and THE C++ STATIC CONSTRUCTORS: as stz_asp's build.rs says, word for
// word -- built for rustc's target x86_64-pc-windows-gnullvm and linked by zig through
// engine/rust/tools/zig-cc-gnullvm.cmd, with zig's libc++, libc++abi and libunwind (engine/rust/CPP-TARGET.md); the
// constructors run by mingw-w64's DllMainCRTStartup, the entry build.zig gives stz_z3 for the same reason it gives
// stz_asp -- and here they matter twice: Z3 registers its tactics, probes and simplifiers through static constructors.
//
// Every compiler runs two at a time; an object newer than its source and built with the same flags is kept. The Zig
// used is `zig` on the PATH, or the one STZ_ZIG names. The driver below the line is the same in stz_asp, stz_highs and
// stz_z3.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let vendor = manifest.join("../../vendor/z3/src");
    let generated = manifest.join("build-gen");
    let includes = vec![vendor.clone(), generated.clone(), generated.join("api")];
    let mut files = Vec::new();
    sources(&vendor, &[".cpp"], &[], &mut files);
    files.push(generated.join("api/api_commands.cpp"));
    files.push(generated.join("api/api_log_macros.cpp"));
    // clang reads the last -O it is given: -Os comes after the driver's -O2, as build.zig's flags come after Zig's
    let cxx = Part {
        compiler: "c++",
        flags: &[
            "-std=c++20",
            "-Os",
            "-DNDEBUG",
            "-D_MP_INTERNAL",
            "-D_EXTERNAL_RELEASE",
            "-D_WINDOWS",
            "-D_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR",
            "-fno-sanitize=undefined",
            "-w",
        ],
        files,
    };
    build("z3", &[vendor, generated], &includes, &[cxx]);
    println!("cargo::rustc-link-lib=dylib=dbghelp");
    stz_bridgegen::generate("seam.decl");
}

// ---- the driver: the same in stz_asp, stz_highs and stz_z3 --------------------------------------------------------------

/// rustc's target of a C++-backed crate, and zig's name for the same ABI: mingw-w64 over the UCRT (RUSTPORT-CPP-01).
const RUST_TARGET: &str = "x86_64-pc-windows-gnullvm";
const TARGET: &str = "x86_64-windows-gnu";
const CPU: &str = "x86_64_v2";

/// Files compiled by one compiler ("cc" or "c++") with one set of flags.
struct Part<'a> {
    compiler: &'a str,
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

/// Every file under `dir` whose name ends with one of `exts`, but those named in `skip`, sorted.
fn sources(dir: &Path, exts: &[&str], skip: &[&str], out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            sources(&p, exts, skip, out);
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if exts.iter().any(|x| name.ends_with(x)) && !skip.contains(&name.as_str()) {
            out.push(p);
        }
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
    let base: Vec<String> = [String::from("-target"), String::from(TARGET), format!("-mcpu={CPU}"), String::from("-O2"), prefix_map()]
        .into_iter()
        .chain(includes.iter().map(|i| format!("-I{}", i.display())))
        .collect();
    // the flags the objects were built with: a change rebuilds every object
    let stamp = obj_dir.join("flags.txt");
    let mut flags_now = base.join("\n");
    for p in parts {
        flags_now.push_str(&format!("\n[{}] {}", p.compiler, p.flags.join(" ")));
    }
    if std::fs::read_to_string(&stamp).ok().as_deref() != Some(flags_now.as_str()) {
        let _ = std::fs::remove_dir_all(&obj_dir);
        std::fs::create_dir_all(&obj_dir).expect("object folder");
        std::fs::write(&stamp, &flags_now).expect("flags stamp");
    }
    let mut objs = Vec::new();
    let mut running: Vec<(Child, String)> = Vec::new();
    for p in parts {
        for src in &p.files {
            let obj = obj_dir.join(object_name(roots, src));
            objs.push(obj.clone());
            if let (Some(o), Some(s)) = (modified(&obj), modified(src))
                && o >= s
            {
                continue;
            }
            let child = Command::new(zig())
                .arg(p.compiler)
                .args(&base)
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

/// The engine folder, written as `engine` in every source path the C compiler records (an assert's `__FILE__`), so a
/// library's bytes do not depend on the folder it was built in (RUST-REPRO-PATH-01): the nearest ancestor of the crate
/// named `engine`.
fn prefix_map() -> String {
    let m = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let engine = m.ancestors().find(|p| p.file_name().is_some_and(|n| n == "engine")).unwrap_or(&m).to_path_buf();
    format!("-ffile-prefix-map={}=engine", engine.display())
}
