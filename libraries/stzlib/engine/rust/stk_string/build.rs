// stk_string is the string group built a second time, as build.zig builds stk_string beside stz_string from the same
// bridge: the same vendored C (the string crate's build_c.rs), and its seam generated from the string crate's seam.decl.
include!("../string/build_c.rs");

fn main() {
    build_c();
    stz_bridgegen::generate("../string/seam.decl");
}
