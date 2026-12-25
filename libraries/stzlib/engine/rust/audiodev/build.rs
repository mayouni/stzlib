// stz_audiodev: miniaudio's DEVICE translation unit, built by stz_cbuild as engine/build.zig at stzlib 9f08c4dec builds
// it for stz_audiodev (needs_miniaudio_dev, addMiniaudioDevice): vendor/miniaudio/stz_miniaudio_impl.c, reader_flags (its
// definitions -- MINIAUDIO_IMPLEMENTATION, MA_NO_ENGINE, MA_NO_RESOURCE_MANAGER, MA_NO_NODE_GRAPH -- are in the file),
// and on Windows the system libraries ole32, user32 and advapi32. Then the crate's C glue (csrc/ma_shim.c: the struct
// accesses audiodev.zig makes through @cImport, see the file's head), which states the three definitions the Zig's
// @cImport gives in its own head, and the seam generated from seam.decl.
//
// The glue is built FIRST: a static library is searched in the order it is named, and the glue calls miniaudio.
fn main() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "stz_audiodev_glue",
        dir: "csrc",
        files: &["ma_shim.c"],
        defines: &[],
    });
    let miniaudio = stz_cbuild::CLib { name: "miniaudio_dev", dir: "../../vendor/miniaudio", files: &["stz_miniaudio_impl.c"], defines: &[] };
    stz_cbuild::build_with(&miniaudio, &stz_cbuild::READER_FLAGS);
    for lib in ["ole32", "user32", "advapi32"] {
        println!("cargo::rustc-link-lib=dylib={lib}");
    }
    stz_bridgegen::generate("seam.decl");
}
