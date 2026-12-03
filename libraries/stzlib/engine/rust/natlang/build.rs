// stz_natlang: build.zig builds it with needs_utf8proc (the n-gram model lowercases through unicode.zig), so utf8proc
// 2.11.3 from the engine's vendor folder is built here as addUtf8proc builds it -- the one file utf8proc.c, which
// includes utf8proc_data.c, and -DUTF8PROC_STATIC -- then the seam generated from seam.decl.
fn main() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "utf8proc",
        dir: "../../vendor/utf8proc",
        files: &["utf8proc.c"],
        defines: &["UTF8PROC_STATIC"],
    });
    stz_bridgegen::generate("seam.decl");
}
