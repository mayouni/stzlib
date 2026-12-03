// stk_datetime is the datetime group built a second time, as build.zig builds stk_datetime beside stz_datetime from
// the same bridge: its seam is generated from the datetime crate's seam.decl.
fn main() {
    stz_bridgegen::generate("../datetime/seam.decl");
}
