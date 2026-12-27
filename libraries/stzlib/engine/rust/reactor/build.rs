// stz_reactor: zlib 1.3.1 from the engine's vendor folder, for stz_http's decode.rs, which this crate compiles with the
// client, built as http/build.rs builds it; then the library's seam, generated from seam.decl (stz_bridgegen).
fn main() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "z",
        dir: "../../vendor/zlib",
        files: &[
            "adler32.c",
            "compress.c",
            "crc32.c",
            "deflate.c",
            "gzclose.c",
            "gzlib.c",
            "gzread.c",
            "gzwrite.c",
            "infback.c",
            "inffast.c",
            "inflate.c",
            "inftrees.c",
            "trees.c",
            "uncompr.c",
            "zutil.c",
        ],
        defines: &["HAVE_UNISTD_H=0"],
    });
    stz_bridgegen::generate("seam.decl");
}
