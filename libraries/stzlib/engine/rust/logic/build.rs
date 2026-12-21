// The library's seam is generated from seam.decl (stz_bridgegen), and the vendored Kissat 4.0.4 is compiled and linked
// statically, as build.zig's `addKissat` compiles it at stzlib 9f08c4dec: every .c file of vendor/kissat/src but
// main.c, application.c and handle.c, in byte order, with build.zig's six flags (-DNDEBUG -DQUIET -DNPROOFS
// -mno-ms-bitfields -fno-sanitize=undefined -std=gnu11) and its two include folders (the sources, and the folder of
// the build.h the engine writes for Kissat, copied byte for byte into kissat_build/).
//
// stz_cbuild is not used: it passes -D definitions only, and always adds -fsanitize=undefined, so it cannot give
// Kissat the four other flags build.zig gives it. The way is cbuild's `zigcc` way otherwise: `zig cc -c` on each file,
// two at a time (the machine's cap), then `zig ar rcs`, for x86-64-v2 and the target Rust links, at -O2.
//
// The Zig used is `zig` on the PATH, or the one STZ_ZIG names; the Kissat sources are ../../vendor/kissat/src, or the
// folder STZ_KISSAT_SRC names.

use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::Instant;

const TARGET: &str = "x86_64-windows-gnu";
const CPU: &str = "x86_64_v2";
const LEFT_OUT: [&str; 3] = ["main.c", "application.c", "handle.c"];
const FLAGS: [&str; 6] =
    ["-DNDEBUG", "-DQUIET", "-DNPROOFS", "-mno-ms-bitfields", "-fno-sanitize=undefined", "-std=gnu11"];

fn zig() -> String {
    std::env::var("STZ_ZIG").unwrap_or_else(|_| String::from("zig"))
}

fn wait(c: Child, what: &str) {
    let out = c.wait_with_output().unwrap_or_else(|e| panic!("{what}: {e}"));
    if !out.status.success() {
        panic!("{what} failed:\n{}", String::from_utf8_lossy(&out.stderr));
    }
}

fn kissat() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let src = match std::env::var("STZ_KISSAT_SRC") {
        Ok(d) => PathBuf::from(d),
        Err(_) => manifest.join("../../vendor/kissat/src"),
    };
    let build_h = manifest.join("kissat_build");
    println!("cargo::rerun-if-changed={}", src.display());
    println!("cargo::rerun-if-changed={}", build_h.display());
    println!("cargo::rerun-if-env-changed=STZ_KISSAT_SRC");
    let mut files: Vec<String> = std::fs::read_dir(&src)
        .unwrap_or_else(|e| panic!("the Kissat sources at {}: {e}", src.display()))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".c") && !LEFT_OUT.contains(&n.as_str()))
        .collect();
    files.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let t0 = Instant::now();
    let obj_dir = out.join("kissat-obj");
    std::fs::create_dir_all(&obj_dir).expect("object folder");
    let mut objs = Vec::new();
    let mut running: Vec<(Child, String)> = Vec::new();
    for f in &files {
        let obj = obj_dir.join(format!("{}.o", f.trim_end_matches(".c")));
        let mut cmd = Command::new(zig());
        cmd.arg("cc")
            .arg("-target")
            .arg(TARGET)
            .arg(format!("-mcpu={CPU}"))
            .arg("-O2")
            .arg(prefix_map())
            .args(FLAGS)
            .arg(format!("-I{}", src.display()))
            .arg(format!("-I{}", build_h.display()))
            .arg("-c")
            .arg(src.join(f))
            .arg("-o")
            .arg(&obj);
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
    let archive = out.join("libkissat.a");
    let _ = std::fs::remove_file(&archive);
    let ar = Command::new(zig()).arg("ar").arg("rcs").arg(&archive).args(&objs).spawn().expect("zig ar");
    wait(ar, "zig ar");
    let secs = t0.elapsed().as_secs_f64();
    let bytes = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
    println!("cargo::warning=kissat via zig cc: {} C files in {secs:.1} s, {bytes} bytes", files.len());
    println!("cargo::rustc-link-search=native={}", out.display());
    println!("cargo::rustc-link-lib=static=kissat");
}

fn main() {
    stz_bridgegen::generate("seam.decl");
    kissat();
}

/// The engine folder, written as `engine` in every source path the C compiler records (an assert's `__FILE__`), so a
/// library's bytes do not depend on the folder it was built in (RUST-REPRO-PATH-01): the nearest ancestor of the crate
/// named `engine`.
fn prefix_map() -> String {
    let m = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let engine = m.ancestors().find(|p| p.file_name().is_some_and(|n| n == "engine")).unwrap_or(&m).to_path_buf();
    format!("-ffile-prefix-map={}=engine", engine.display())
}
