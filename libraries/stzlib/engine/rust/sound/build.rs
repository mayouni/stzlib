// stz_sound: miniaudio's PORTABLE translation unit, built by stz_cbuild as engine/build.zig at stzlib 9f08c4dec builds
// it for stz_sound (needs_miniaudio_dec, addMiniaudioDecode): vendor/miniaudio/stz_miniaudio_dec_impl.c, reader_flags (its
// definitions -- MINIAUDIO_IMPLEMENTATION, MA_NO_DEVICE_IO, MA_NO_ENGINE, MA_NO_RESOURCE_MANAGER, MA_NO_NODE_GRAPH --
// are in the file), no system library. Then the crate's C glue (csrc/ma_shim.c: the decoder and encoder sound.zig
// declares through @cImport, see the file's head), which states in its own head the four definitions the Zig's
// @cImport gives, and the seam generated from seam.decl.
//
// The glue is built FIRST: a static library is searched in the order it is named, and the glue calls miniaudio.
fn main() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "stz_sound_glue",
        dir: "csrc",
        files: &["ma_shim.c"],
        defines: &[],
    });
    let miniaudio = stz_cbuild::CLib { name: "miniaudio_dec", dir: "../../vendor/miniaudio", files: &["stz_miniaudio_dec_impl.c"], defines: &[] };
    stz_cbuild::build_with(&miniaudio, &stz_cbuild::READER_FLAGS);
    stz_bridgegen::generate("seam.decl");
}
