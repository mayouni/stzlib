// stz_gui: RmlUi 6.2 and the house's C ABI over it, the text pipeline's vendored stages, and stb -- compiled by
// `zig cc` / `zig c++` as engine/build.zig compiles stz_gui at stzlib 9f08c4dec (needs_rmlui, needs_textshape,
// needs_stb) -- then the seam generated from seam.decl.
//
//   addRmlUi      every .cpp directly in vendor/rmlui/Source/Core, Core/Elements and Core/Layout (no subfolder, 183
//                 files), and the C ABI cpp/stz_rmlui.cpp: -std=c++14 -DRMLUI_STATIC_LIB -DNDEBUG -w, exceptions and
//                 RTTI left ON (RmlUi's itlib/flat_map throws, Traits.h calls typeid)
//   addTextShape  vendor/sheenbidi/Source/SheenBidi.c (-DSB_CONFIG_UNITY -I Source) and vendor/harfbuzz/harfbuzz.cc
//                 (-fno-exceptions -fno-rtti)
//   addStb        vendor/stb/stz_stb_impl.c with reader_flags; vendor/stb/stz_stb_write_impl.c with -fno-sanitize=undefined
// with the module's include folders, all four, for every file. The engine's build is ReleaseSafe: -O2, and the
// undefined-behaviour checks that trap, for every file but the one that turns them off.
//
// cpp/stz_rmlui.cpp is engine/src/stz_rmlui.cpp at 9f08c4dec, copied unchanged (git blob b3cbb2fd, SHA-256
// e119bd7218237d12567507cca8d7bfd40db911ad893325ff2eaa604ce3f61870), so this crate builds from the vendor folder and
// its own files alone. Its font calls (stz_guifont_*) are answered by this crate's Rust (src/gui_font.rs).
//
// THE C++ RUNTIME (RUSTPORT-CPP-01, ruled (a); engine/rust/CPP-TARGET.md). zig c++ compiles against zig's libc++ and
// the UCRT, so this crate builds for rustc's target x86_64-pc-windows-gnullvm and is linked by zig through
// engine/rust/tools/zig-cc-gnullvm.cmd: one C runtime and one C++ runtime in the DLL. A build for another target, or
// with no linker named, is refused before any compiler runs.
//
// THE C++ STATIC CONSTRUCTORS. build.zig gives stz_gui the entry DllMainCRTStartup ("THE flag that makes a C++ DLL work
// here, and it cost a day": without it RmlUi corrupts the heap the moment a document loads). A Rust cdylib on gnullvm
// is entered through mingw-w64's DllMainCRTStartup, which runs them: nothing is needed here (CPP-TARGET.md, section 4).
//
// Every compiler runs two at a time (this machine freezes under memory pressure); an object newer than its source and
// built with the same flags is kept. The Zig used is `zig` on the PATH, or the one STZ_ZIG names. The driver below the
// line is stz_asp's.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// The undefined-behaviour checks of the engine's ReleaseSafe build, which trap.
const UBSAN: [&str; 2] = ["-fsanitize=undefined", "-fsanitize-trap=undefined"];

/// build.zig's reader_flags, for stb: signed arithmetic wraps, and an index outside its array still ends the program
/// (stz_cbuild::READER_FLAGS says why; RUST-READERFLAGS-01).
const READER: [&str; 4] = ["-fwrapv", "-fno-sanitize=undefined", "-fsanitize=bounds", "-fsanitize-trap=bounds"];

/// Every file directly in `dir` (no subfolder) whose name ends with `ext`, sorted: build.zig's directory listing.
fn files_in(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("stz_gui: cannot open {}: {e}", dir.display()))
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(ext))
        .collect();
    names.sort();
    out.extend(names);
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let vendor = manifest.join("../../vendor");
    let own = manifest.join("cpp");
    let includes = vec![vendor.join("rmlui/Include"), vendor.join("sheenbidi/Headers"), vendor.join("harfbuzz"), vendor.join("stb")];

    let mut rml_files = Vec::new();
    for d in ["rmlui/Source/Core", "rmlui/Source/Core/Elements", "rmlui/Source/Core/Layout"] {
        files_in(&vendor.join(d), ".cpp", &mut rml_files);
    }
    rml_files.push(own.join("stz_rmlui.cpp"));
    let mut rml_flags = vec!["-std=c++14", "-DRMLUI_STATIC_LIB", "-DNDEBUG", "-w"];
    rml_flags.extend(UBSAN);
    let rmlui = Part { compiler: "c++", flags: &rml_flags, files: rml_files };

    let bidi_source = format!("-I{}", vendor.join("sheenbidi/Source").display());
    let mut bidi_flags = vec!["-DSB_CONFIG_UNITY", bidi_source.as_str()];
    bidi_flags.extend(UBSAN);
    let bidi = Part { compiler: "cc", flags: &bidi_flags, files: vec![vendor.join("sheenbidi/Source/SheenBidi.c")] };
    let mut hb_flags = vec!["-fno-exceptions", "-fno-rtti"];
    hb_flags.extend(UBSAN);
    let shaper = Part { compiler: "c++", flags: &hb_flags, files: vec![vendor.join("harfbuzz/harfbuzz.cc")] };

    let stb = Part { compiler: "cc", flags: &READER, files: vec![vendor.join("stb/stz_stb_impl.c")] };
    let stbw = Part { compiler: "cc", flags: &["-fno-sanitize=undefined"], files: vec![vendor.join("stb/stz_stb_write_impl.c")] };

    build(
        "gui",
        &[vendor.join("rmlui"), vendor.join("sheenbidi"), vendor.join("harfbuzz"), vendor.join("stb"), own.clone()],
        &[vendor, own],
        &includes,
        &[rmlui, bidi, shaper, stb, stbw],
    );
    stz_bridgegen::generate("seam.decl");
}

// ---- the driver: stz_asp's ------------------------------------------------------------------------------------------------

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
            "stz_{name} links C++ (RmlUi, HarfBuzz) and builds for {RUST_TARGET} only, with zig as its linker, not for \
             {target}: see engine/rust/CPP-TARGET.md (RUSTPORT-CPP-01)"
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
fn build(name: &str, watched: &[PathBuf], roots: &[PathBuf], includes: &[PathBuf], parts: &[Part]) {
    check_target(name);
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    for r in watched {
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
