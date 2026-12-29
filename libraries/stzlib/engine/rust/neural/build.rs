// stz_neural: the seam generated from seam.decl (stz_bridgegen). The vendored ggml is built by the shared crate
// stz_ggml (part A1, RUSTPORT-CPP-01); stb_image (the OCR pipeline's page images, part F2) and utf8proc (the CLIP
// tokenizer, part G) are built when those parts are ported, since no name before them reaches either.
mod build_f2;

fn main() {
    stz_bridgegen::generate("seam.decl");
    // every generated native runs through this library's own call, which refuses it when memory runs out
    // (src/memory.rs, NEURAL-NOMEMORY-01)
    let bridge = std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo")).join("bridge.rs");
    let text = std::fs::read_to_string(&bridge).expect("bridge.rs was just written");
    assert!(text.contains("::stz_seam::call("), "stz_bridgegen names the seam's call another way: see src/memory.rs");
    std::fs::write(&bridge, text.replace("::stz_seam::call(", "crate::memory::call(")).expect("OUT_DIR is writable");
    // part F2: stb_image (build_f2.rs)
    build_f2::part_f2();
    // part G: utf8proc, as build.zig's addUtf8proc builds it at stzlib 9f08c4dec (-DUTF8PROC_STATIC; utf8proc.c
    // includes its tables, utf8proc_data.c), compiled by stz_cbuild for the CPU and the C target every group uses
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "utf8proc",
        dir: "../../vendor/utf8proc",
        files: &["utf8proc.c"],
        defines: &["UTF8PROC_STATIC"],
    });
}
