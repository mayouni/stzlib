// stk_locale is the locale group built a second time, as build.zig builds stk_locale beside stz_locale from
// the same bridge: its seam is generated from the locale crate's seam.decl.
fn main() {
    stz_bridgegen::generate("../locale/seam.decl");
}
