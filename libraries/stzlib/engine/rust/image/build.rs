// stz_image: the vendored C the Zig library links, built by stz_cbuild as engine/build.zig at stzlib 9f08c4dec builds it
// for stz_image (needs_zlib, needs_stb, needs_webp, needs_quirc), then the seam generated from seam.decl.
//
//   addZlib   every .c file of vendor/zlib, -DHAVE_UNISTD_H=0
//   addStb    vendor/stb/stz_stb_impl.c with reader_flags; vendor/stb/stz_stb_write_impl.c with -fno-sanitize=undefined
//   addQuirc  vendor/quirc/{decode,identify,quirc,version_db}.c and src/quirc_full.c with -fno-sanitize=undefined
//   addWebp   every .c file of vendor/libwebp/src/dec, src/dsp and src/utils with -fno-sanitize=undefined
//
// stz_cbuild compiles every file with -fsanitize=undefined -fsanitize-trap=undefined (the Zig's ReleaseSafe for C) and
// takes no per-file flag. For the files build.zig builds WITHOUT the sanitizer, this writes a wrapper into OUT_DIR that
// includes the vendored file, unchanged, between
//     #pragma clang attribute push (__attribute__((no_sanitize("undefined"))), apply_to = function)
//     #pragma clang attribute pop
// which takes the sanitizer back from every function of the file: the same code, the same -D definitions (none), and
// no trap where build.zig compiles none -- stb_image_write's JPEG encoder shifts negative values, and libwebp's and
// quirc's bit readers shift by design; with the trap, a JPEG encode stops the host ("Illegal instruction", measured on
// the Zig 2026-11-01). The wrapper's include path is the tree's own folder, as build.zig's addIncludePath gives it.
use std::path::{Path, PathBuf};

fn c_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("stz_image: cannot open {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".c"))
        .collect();
    names.sort();
    names
}

/// Writes, for each vendored file, a wrapper that includes it without the UB sanitizer; answers the wrappers' paths.
fn nosan(out: &Path, lib: &str, sources: &[PathBuf]) -> Vec<String> {
    let dir = out.join("nosan").join(lib);
    std::fs::create_dir_all(&dir).expect("the wrappers' folder");
    let mut files = Vec::new();
    for src in sources {
        let shown = src.to_string_lossy().replace('\\', "/");
        let parent = src.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = format!("{parent}_{}", src.file_name().expect("a file").to_string_lossy());
        let path = dir.join(&name);
        let text = format!(
            "/* written by stz_image's build.rs: {shown}, unchanged, without the UB sanitizer, as build.zig builds it */\n\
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

/// Writes the wrapper of stb_image's file: the vendored file unchanged, its allocations counted against what
/// stz_stb_allow gave this thread; past it they answer null, which stb_image reports as "outofmem" (RADAR-READBOUND-01).
fn with_budget(out: &Path, src: &Path) -> String {
    let shown = src.to_string_lossy().replace('\\', "/");
    let path = out.join("stb_budget.c");
    let text = format!(
        "/* written by stz_image's build.rs: {shown}, unchanged, its memory counted */\n\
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

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let vendor = manifest.join("../../vendor");

    // zlib (addZlib)
    let zfiles = c_files(&vendor.join("zlib"));
    let zrefs: Vec<&str> = zfiles.iter().map(String::as_str).collect();
    stz_cbuild::build(&stz_cbuild::CLib { name: "z", dir: "../../vendor/zlib", files: &zrefs, defines: &["HAVE_UNISTD_H=0"] });

    // stb_image and stb_truetype (addStb, a reader of outside files)
    // through a wrapper that gives stb_image an allowance of memory, by the macros it offers for its own allocation
    let budget = with_budget(&out, &vendor.join("stb/stz_stb_impl.c"));
    let stb = stz_cbuild::CLib { name: "stb", dir: "../../vendor/stb", files: &[&budget], defines: &[] };
    stz_cbuild::build_with(&stb, &stz_cbuild::READER_FLAGS);

    // stb_image_write (addStb, without it)
    let w = nosan(&out, "stbw", &[vendor.join("stb/stz_stb_write_impl.c")]);
    let wrefs: Vec<&str> = w.iter().map(String::as_str).collect();
    stz_cbuild::build(&stz_cbuild::CLib { name: "stbw", dir: "../../vendor/stb", files: &wrefs, defines: &[] });

    // quirc (addQuirc)
    let qsrc: Vec<PathBuf> =
        ["decode.c", "identify.c", "quirc.c", "version_db.c"].iter().map(|f| vendor.join("quirc").join(f)).collect();
    let mut q = nosan(&out, "quirc", &qsrc);
    q.extend(nosan(&out, "quirc_full", &[PathBuf::from("../../src/quirc_full.c")]));
    let qrefs: Vec<&str> = q.iter().map(String::as_str).collect();
    stz_cbuild::build(&stz_cbuild::CLib { name: "quirc", dir: "../../vendor/quirc", files: &qrefs, defines: &[] });

    // libwebp's decoder (addWebp)
    let mut wsrc: Vec<PathBuf> = Vec::new();
    for sub in ["src/dec", "src/dsp", "src/utils"] {
        let d = vendor.join("libwebp").join(sub);
        for f in c_files(&d) {
            wsrc.push(d.join(f));
        }
    }
    let wp = nosan(&out, "webp", &wsrc);
    let wprefs: Vec<&str> = wp.iter().map(String::as_str).collect();
    stz_cbuild::build(&stz_cbuild::CLib { name: "webp", dir: "../../vendor/libwebp", files: &wprefs, defines: &[] });

    stz_bridgegen::generate("seam.decl");
}
