// The library's seam is generated from seam.decl (stz_bridgegen); the one native that takes two forms is written by
// hand in src/native.rs and registered through the same file.
fn main() {
    stz_bridgegen::generate("seam.decl");
}
