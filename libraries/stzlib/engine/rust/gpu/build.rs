// stz_gpu: the seam generated from seam.decl. Part A builds no C; the vendored C of the later parts joins here with
// them (zlib and stb for the PNG codec, part B; harfbuzz and SheenBidi for shaped text, part C, which needs C++ in
// stz_cbuild).

//
// Part B's C, as engine/build.zig at stzlib 9f08c4dec builds it for stz_gpu (needs_zlib, needs_stb):
//   addZlib   every .c file of vendor/zlib, -DHAVE_UNISTD_H=0
//   addStb    vendor/stb/stz_stb_impl.c (stb_image and stb_truetype) with reader_flags; vendor/stb/stz_stb_write_impl.c
//             with -fno-sanitize=undefined
// stz_cbuild compiles every file with -fsanitize=undefined -fsanitize-trap=undefined (the Zig's ReleaseSafe for C) and
// takes no per-file flag, so the file build.zig builds WITHOUT the sanitizer is compiled through a wrapper written into
// OUT_DIR that includes it, unchanged, between `#pragma clang attribute push (__attribute__((no_sanitize("undefined"))),
// apply_to = function)` and its pop -- as stz_image's build.rs does.
use std::path::{Path, PathBuf};

// part C: SheenBidi and HarfBuzz (C++), which make stz_gpu a C++-backed crate built for x86_64-pc-windows-gnullvm
// (engine/rust/CPP-TARGET.md); its build is its own file, build_c.rs
mod build_c;

/// Part B: the .c files of a folder, sorted.
fn c_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("stz_gpu: cannot open {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".c"))
        .collect();
    names.sort();
    names
}

/// Part B: for each vendored file, a wrapper that includes it without the UB sanitizer; the wrappers' paths.
fn nosan(out: &Path, lib: &str, sources: &[PathBuf]) -> Vec<String> {
    let dir = out.join("nosan").join(lib);
    std::fs::create_dir_all(&dir).expect("the wrappers' folder");
    let mut files = Vec::new();
    for src in sources {
        let shown = src.to_string_lossy().replace('\\', "/");
        let name = src.file_name().expect("a file").to_string_lossy().into_owned();
        let path = dir.join(&name);
        let text = format!(
            "/* written by stz_gpu's build.rs: {shown}, unchanged, without the UB sanitizer, as build.zig builds it */\n\
             #pragma clang attribute push (__attribute__((no_sanitize(\"undefined\"))), apply_to = function)\n\
             #include \"{shown}\"\n\
             #pragma clang attribute pop\n"
        );
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::write(&path, text).expect("a wrapper");
        }
        println!("cargo::rerun-if-changed={}", src.display());
        files.push(path.to_string_lossy().replace('\\', "/"));
    }
    files
}

/// Part B: zlib and stb (addZlib, addStb).
fn part_b_c() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let vendor = manifest.join("../../vendor");

    let zfiles = c_files(&vendor.join("zlib"));
    let zrefs: Vec<&str> = zfiles.iter().map(String::as_str).collect();
    stz_cbuild::build(&stz_cbuild::CLib { name: "z", dir: "../../vendor/zlib", files: &zrefs, defines: &["HAVE_UNISTD_H=0"] });

    // through a wrapper that gives stb_image an allowance of memory, by the macros it offers for its own allocation
    let budget = stz_cbuild::stb_with_budget(&out, &vendor.join("stb/stz_stb_impl.c"));
    let stb = stz_cbuild::CLib { name: "stb", dir: "../../vendor/stb", files: &[&budget], defines: &[] };
    stz_cbuild::build_with(&stb, &stz_cbuild::READER_FLAGS);

    let w = nosan(&out, "stbw", &[vendor.join("stb/stz_stb_write_impl.c")]);
    let wrefs: Vec<&str> = w.iter().map(String::as_str).collect();
    stz_cbuild::build(&stz_cbuild::CLib { name: "stbw", dir: "../../vendor/stb", files: &wrefs, defines: &[] });
}

fn main() {
    part_b_c();
    build_c::part_c();
    stz_bridgegen::generate("seam.decl");
}
