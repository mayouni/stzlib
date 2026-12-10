// stz_string: the group's vendored C (build_c.rs: utf8proc, pcre2, and Snowball once checked out), built by
// stz_cbuild, then the seam generated from seam.decl.
include!("build_c.rs");

fn main() {
    build_c();
    stz_bridgegen::generate("seam.decl");
}
