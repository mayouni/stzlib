// stz_compress: zlib 1.3.1 from the engine's vendor folder, built by stz_cbuild as build.zig's addZlib builds it --
// every .c file of vendor/zlib (addZlib lists the folder; these are its fifteen) with -DHAVE_UNISTD_H=0 -- then the
// seam generated from seam.decl.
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
