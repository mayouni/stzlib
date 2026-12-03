// stz_crypto: Mbed TLS 3.6.7 from the engine's vendor folder, built by stz_cbuild as build.zig's addMbedtls builds it --
// every library/*.c, the default include/mbedtls/mbedtls_config.h, no -D definitions -- and linked with the same
// Windows libraries (bcrypt, advapi32, crypt32, ws2_32); then the seam generated from seam.decl.
//
// stz_cbuild puts `dir` on the include path, and Mbed TLS includes "mbedtls/..." from include/ and "common.h" from
// the C file's own folder, library/. So `dir` is include/ and each file is named "../library/<name>.c": the compiler
// finds a quoted header beside the file first. stz_cbuild names each object after its file, which puts the objects in
// $OUT_DIR/library, made here first.
fn main() {
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let lib_dir = manifest.join("../../vendor/mbedtls/library");
    println!("cargo::rerun-if-changed={}", lib_dir.display());
    let mut names: Vec<String> = std::fs::read_dir(&lib_dir)
        .unwrap_or_else(|e| panic!("mbedtls: cannot open {}: {e}", lib_dir.display()))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".c"))
        .map(|n| format!("../library/{n}"))
        .collect();
    names.sort();
    let files: Vec<&str> = names.iter().map(String::as_str).collect();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    std::fs::create_dir_all(out.join("library")).expect("the objects' folder");
    stz_cbuild::build(&stz_cbuild::CLib { name: "mbedtls", dir: "../../vendor/mbedtls/include", files: &files, defines: &[] });
    for l in ["bcrypt", "advapi32", "crypt32", "ws2_32"] {
        println!("cargo::rustc-link-lib={l}");
    }
    stz_bridgegen::generate("seam.decl");
}
