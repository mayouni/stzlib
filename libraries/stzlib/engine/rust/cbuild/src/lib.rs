//! stz_cbuild -- a group's vendored C, built into a static library its Rust crate links (stzlib-rust U3).
//!
//! The only C compiler on the machine the engine is built on is Zig's (`zig cc`, clang 20). Two ways to use it are
//! offered, chosen by the variable `STZ_CBUILD`, so they can be measured against each other:
//!
//! * `zigcc` (the default): every C file through `zig cc -c`, two at a time, then `zig ar` -- Zig as a C compiler
//!   only, driven by this crate;
//! * `zigbuildlib`: one `zig build-lib -static` over all the files -- the way the engine's own build.zig compiles C,
//!   with Zig's cache.
//!
//! Both compile as the Zig engine compiles its C in ReleaseSafe: `-O2`, undefined-behaviour checks that trap, for
//! x86-64-v2 (the CPU named in .cargo/config.toml), for the target Rust links (x86_64-windows-gnu, or wasm32-wasi when
//! cargo builds for the browser). A build prints its
//! wall time as a cargo warning, which is how U3 measures it.
//!
//! Standard library only. The Zig used is `zig` on the PATH, or the one `STZ_ZIG` names.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Instant;

/// One vendored C library.
pub struct CLib<'a> {
    /// the library's name: lib<name>.a
    pub name: &'a str,
    /// the folder of its sources, relative to the crate
    pub dir: &'a str,
    /// its .c files, relative to `dir`
    pub files: &'a [&'a str],
    /// its -D definitions, without the -D
    pub defines: &'a [&'a str],
}

/// The flags of a reader of outside files, stb_image and miniaudio (build.zig's reader_flags): signed arithmetic wraps
/// instead of ending the program, and an index outside its array still ends it. Named after the sanitizer's own flags,
/// so these win. Without them one odd picture or sound ended the program that opened it (RUST-READERFLAGS-01).
pub const READER_FLAGS: [&str; 4] = ["-fwrapv", "-fno-sanitize=undefined", "-fsanitize=bounds", "-fsanitize-trap=bounds"];

/// The target and the CPU of the C, as Zig names them: the browser's when cargo builds for wasm32, else Windows'.
fn target_flags() -> Vec<String> {
    let browser = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "wasm32");
    let words: &[&str] =
        if browser { &["-target", "wasm32-wasi"] } else { &["-target", "x86_64-windows-gnu", "-mcpu=x86_64_v2"] };
    words.iter().map(|w| String::from(*w)).collect()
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

/// Builds `lib` into `$OUT_DIR/lib<name>.a` and tells cargo to link it.
pub fn build(lib: &CLib) {
    build_with(lib, &[]);
}

/// `build`, with flags of the library's own after the usual ones.
pub fn build_with(lib: &CLib, extra: &[&str]) {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let src = manifest.join(lib.dir);
    println!("cargo::rerun-if-changed={}", src.display());
    println!("cargo::rerun-if-env-changed=STZ_CBUILD");
    let mode = std::env::var("STZ_CBUILD").unwrap_or_else(|_| String::from("zigcc"));
    let t0 = Instant::now();
    let archive = out.join(format!("lib{}.a", lib.name));
    match mode.as_str() {
        "zigcc" => zig_cc(lib, extra, &src, &out, &archive),
        "zigbuildlib" => zig_build_lib(lib, extra, &src, &out, &archive),
        m => panic!("STZ_CBUILD={m}: the ways are zigcc and zigbuildlib"),
    }
    let secs = t0.elapsed().as_secs_f64();
    let bytes = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
    println!("cargo::warning={} via {mode}: {} C files in {secs:.1} s, {bytes} bytes", lib.name, lib.files.len());
    println!("cargo::rustc-link-search=native={}", out.display());
    println!("cargo::rustc-link-lib=static={}", lib.name);
}

fn flags(lib: &CLib, src: &Path) -> Vec<String> {
    let mut f = target_flags();
    f.extend([
        String::from("-O2"),
        prefix_map(),
        String::from("-fsanitize=undefined"),
        String::from("-fsanitize-trap=undefined"),
        format!("-I{}", src.display()),
    ]);
    f.extend(lib.defines.iter().map(|d| format!("-D{d}")));
    f
}

/// `zig cc -c` over each file, two compilers at a time (the machine's cap), then `zig ar rcs`.
fn zig_cc(lib: &CLib, extra: &[&str], src: &Path, out: &Path, archive: &Path) {
    let obj_dir = out.join(format!("{}-obj", lib.name));
    std::fs::create_dir_all(&obj_dir).expect("object folder");
    let mut base = flags(lib, src);
    base.extend(extra.iter().map(|f| String::from(*f)));
    let mut objs = Vec::new();
    let mut running: Vec<(Child, String)> = Vec::new();
    for f in lib.files {
        let obj = obj_dir.join(format!("{}.o", f.trim_end_matches(".c")));
        let mut cmd = Command::new(zig());
        cmd.arg("cc").args(&base).arg("-c").arg(src.join(f)).arg("-o").arg(&obj);
        let child = cmd.spawn().unwrap_or_else(|e| panic!("zig cc {f}: {e}"));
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
    let _ = std::fs::remove_file(archive);
    let ar = Command::new(zig()).arg("ar").arg("rcs").arg(archive).args(&objs).spawn().expect("zig ar");
    wait(ar, "zig ar");
}

/// One `zig build-lib -static` over every file, ReleaseSafe, with Zig's cache kept in OUT_DIR.
fn zig_build_lib(lib: &CLib, extra: &[&str], src: &Path, out: &Path, archive: &Path) {
    let mut cmd = Command::new(zig());
    cmd.arg("build-lib")
        .arg("-static")
        .arg("-OReleaseSafe")
        .args(target_flags())
        .arg("-lc")
        .arg("--name")
        .arg(lib.name)
        .arg(format!("-femit-bin={}", archive.display()))
        .arg("--cache-dir")
        .arg(out.join("zig-cache"))
        .arg("-j2")
        .arg(format!("-I{}", src.display()));
    for d in lib.defines {
        cmd.arg(format!("-D{d}"));
    }
    if !extra.is_empty() {
        cmd.arg("-cflags").args(extra).arg("--");
    }
    for f in lib.files {
        cmd.arg(src.join(f));
    }
    let c = cmd.spawn().unwrap_or_else(|e| panic!("zig build-lib: {e}"));
    wait(c, "zig build-lib");
}

/// The engine folder, written as `engine` in every source path the C compiler records (an assert's `__FILE__`), so a
/// library's bytes do not depend on the folder it was built in (RUST-REPRO-PATH-01): the nearest ancestor of the crate
/// named `engine`.
fn prefix_map() -> String {
    let m = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let engine = m.ancestors().find(|p| p.file_name().is_some_and(|n| n == "engine")).unwrap_or(&m).to_path_buf();
    format!("-ffile-prefix-map={}=engine", engine.display())
}

/// Writes the wrapper of stb_image's file: the vendored file unchanged, its allocations counted against what
/// stz_stb_allow gave this thread; past it they answer null, which stb_image reports as "outofmem" (RADAR-READBOUND-01).
pub fn stb_with_budget(out: &std::path::Path, src: &std::path::Path) -> String {
    let shown = src.to_string_lossy().replace('\\', "/");
    let path = out.join("stb_budget.c");
    let text = format!(
        "/* written by stz_cbuild: {shown}, unchanged, its memory counted */\n\
         #include <stdlib.h>\n\
         static _Thread_local size_t left = (size_t)-1;\n\
         void stz_stb_allow(size_t bytes) {{ left = bytes; }}\n\
         static int take(size_t n) {{\n\
           if (left == (size_t)-1) return 1;\n\
           if (n > left) return 0;\n\
           left -= n;\n\
           return 1;\n\
         }}\n\
         static void *stb_new(size_t n) {{ return take(n) ? malloc(n) : NULL; }}\n\
         static void *stb_grow(void *p, size_t had, size_t n) {{ return take(n > had ? n - had : 0) ? realloc(p, n) : NULL; }}\n\
         #define STBI_MALLOC(n) stb_new(n)\n\
         #define STBI_REALLOC_SIZED(p, had, n) stb_grow(p, had, n)\n\
         #define STBI_FREE(p) free(p)\n\
         #include \"{shown}\"\n"
    );
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&path, text).expect("a wrapper");
    }
    println!("cargo::rerun-if-changed={}", src.display());
    path.to_string_lossy().replace('\\', "/")
}
