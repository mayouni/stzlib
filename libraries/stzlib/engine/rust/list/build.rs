// stz_list: utf8proc 2.11.3 from the engine's vendor folder, for the case fold of texts compared with case ignored
// (casefold.rs) and the character classes of the expression language (expr.rs), built by stz_cbuild with what
// build.zig's addUtf8proc gives it (the one file utf8proc.c, which includes utf8proc_data.c, and -DUTF8PROC_STATIC),
// as stz_unicode and stz_hashmap build it; then the seam generated from seam.decl.
fn main() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "utf8proc",
        dir: "../../vendor/utf8proc",
        files: &["utf8proc.c"],
        defines: &["UTF8PROC_STATIC"],
    });
    stz_bridgegen::generate("seam.decl");
}
