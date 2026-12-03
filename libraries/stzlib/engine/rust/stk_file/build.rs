// stk_file is the file group built a second time, as build.zig builds stk_file beside stz_file from
// the same bridge: its seam is generated from the file crate's seam.decl.
fn main() {
    stz_bridgegen::generate("../file/seam.decl");
}
