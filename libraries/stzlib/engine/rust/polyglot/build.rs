// stz_polyglot: the tree-sitter runtime (runtime ABI 15) and its Python and JavaScript grammars from the engine's
// vendor folder, compiled as build.zig's addTreeSitter compiles them -- the same five files, the same four include
// folders, and its flags "-std=c11 -fno-sanitize=undefined" -- then the seam generated from seam.decl.
//
// WHY NOT stz_cbuild. Its CLib takes one include folder and adds "-fsanitize=undefined -fsanitize-trap=undefined" to
// every file it compiles. tree-sitter needs four include folders, and build.zig turns the sanitiser OFF for it on
// purpose: with the trap on, ANY parse dies with SIGILL (the generated parse tables are read unaligned and type-punned
// by design; build.zig's comment at addTreeSitter). So this file drives `zig cc` itself, the way stz_cbuild's default
// way (zigcc) does: two compilers at a time, then `zig ar`, for the target and CPU stz_cbuild names, at -O2. When
// stz_cbuild gains include folders and per-library flags, this becomes one CLib.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Instant;

const DIR: &str = "../../vendor/tree-sitter";
const INCLUDES: [&str; 4] = ["runtime/include", "runtime/src", "python", "javascript"];
/// addTreeSitter's five files, ordered so the two large generated parsers (3.6 MB and 3.0 MB of C) never compile at the
/// same time: with two compilers running, python/parser.c is waited for before javascript/parser.c starts.
const FILES: [&str; 5] = ["python/parser.c", "runtime/src/lib.c", "python/scanner.c", "javascript/scanner.c", "javascript/parser.c"];
const FLAGS: [&str; 2] = ["-std=c11", "-fno-sanitize=undefined"];
const TARGET: &str = "x86_64-windows-gnu";
const CPU: &str = "x86_64_v2";
const NAME: &str = "treesitter";

fn zig() -> String {
    std::env::var("STZ_ZIG").unwrap_or_else(|_| String::from("zig"))
}

fn wait(c: Child, what: &str) {
    let out = c.wait_with_output().unwrap_or_else(|e| panic!("{what}: {e}"));
    if !out.status.success() {
        panic!("{what} failed:\n{}", String::from_utf8_lossy(&out.stderr));
    }
}

fn compile(src: &Path, obj_dir: &Path, out: &Path) {
    let t0 = Instant::now();
    let archive = out.join(format!("lib{NAME}.a"));
    std::fs::create_dir_all(obj_dir).expect("object folder");
    let mut base: Vec<String> = vec![
        String::from("-target"),
        String::from(TARGET),
        format!("-mcpu={CPU}"),
        String::from("-O2"), prefix_map(),
    ];
    base.extend(FLAGS.iter().map(|f| f.to_string()));
    base.extend(INCLUDES.iter().map(|i| format!("-I{}", src.join(i).display())));
    let mut objs = Vec::new();
    let mut running: Vec<(Child, String)> = Vec::new();
    for f in FILES {
        // python/parser.c -> python_parser.o: one flat folder, no two files of one name
        let obj = obj_dir.join(format!("{}.o", f.trim_end_matches(".c").replace('/', "_")));
        let child = Command::new(zig())
            .arg("cc")
            .args(&base)
            .arg("-c")
            .arg(src.join(f))
            .arg("-o")
            .arg(&obj)
            .spawn()
            .unwrap_or_else(|e| panic!("zig cc {f}: {e}"));
        running.push((child, format!("zig cc {f}")));
        objs.push(obj);
        if running.len() == 2 {
            let (c, what) = running.remove(0);
            wait(c, &what);
        }
    }
    for (c, what) in running {
        wait(c, &what);
    }
    let _ = std::fs::remove_file(&archive);
    let ar = Command::new(zig()).arg("ar").arg("rcs").arg(&archive).args(&objs).spawn().expect("zig ar");
    wait(ar, "zig ar");
    let secs = t0.elapsed().as_secs_f64();
    let bytes = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
    println!("cargo::warning={NAME} via zig cc: {} C files in {secs:.1} s, {bytes} bytes", FILES.len());
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let src = manifest.join(DIR);
    println!("cargo::rerun-if-changed={}", src.display());
    println!("cargo::rerun-if-changed=build.rs");
    compile(&src, &out.join(format!("{NAME}-obj")), &out);
    println!("cargo::rustc-link-search=native={}", out.display());
    println!("cargo::rustc-link-lib=static={NAME}");
    stz_bridgegen::generate("seam.decl");
}

/// The engine folder, written as `engine` in every source path the C compiler records (an assert's `__FILE__`), so a
/// library's bytes do not depend on the folder it was built in (RUST-REPRO-PATH-01): the nearest ancestor of the crate
/// named `engine`.
fn prefix_map() -> String {
    let m = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let engine = m.ancestors().find(|p| p.file_name().is_some_and(|n| n == "engine")).unwrap_or(&m).to_path_buf();
    format!("-ffile-prefix-map={}=engine", engine.display())
}
