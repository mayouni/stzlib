// stz_neural: the seam generated from seam.decl (stz_bridgegen). Part A1 adds the vendored ggml, stb_image and utf8proc
// builds here, through the shared stz_ggml crate, once RUSTPORT-CPP-01 says how C++ links into a Rust library.
fn main() {
    stz_bridgegen::generate("seam.decl");
}
