// The library's seam is generated from seam.decl (stz_bridgegen). pcre2 comes from the crate stz_pcre2. build.zig also
// links utf8proc into stz_regex; regex.zig calls none of it, so it is not built here.
fn main() {
    stz_bridgegen::generate("seam.decl");
}
