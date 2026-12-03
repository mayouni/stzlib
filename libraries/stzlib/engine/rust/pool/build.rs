// stz_pool: zlib 1.3.1 from the engine's vendor folder, for the gzip and deflate bodies Zig's std.http.Client inflates
// (POOL-HTTPS-01), built by stz_cbuild exactly as stz_ws's build.rs builds it -- the fifteen .c files compress/build.rs
// names, with -DHAVE_UNISTD_H=0; TLS comes from stz_tls, which builds Mbed TLS once for every network group; then the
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
