// stz_regex: pcre2 10.47 from the engine's vendor folder, built by stz_cbuild with the flags build.zig gives it
// (pcre2_base_flags), then the seam generated from seam.decl. build.zig also links utf8proc into stz_regex; regex.zig
// calls none of it, so it is not built here.
fn main() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "pcre2",
        dir: "../../vendor/pcre2/pcre2-10.47/src",
        files: &[
            "pcre2_auto_possess.c",
            "pcre2_chartables.c",
            "pcre2_chkdint.c",
            "pcre2_compile.c",
            "pcre2_compile_cgroup.c",
            "pcre2_compile_class.c",
            "pcre2_config.c",
            "pcre2_context.c",
            "pcre2_convert.c",
            "pcre2_dfa_match.c",
            "pcre2_error.c",
            "pcre2_extuni.c",
            "pcre2_find_bracket.c",
            "pcre2_jit_compile.c",
            "pcre2_maketables.c",
            "pcre2_match.c",
            "pcre2_match_data.c",
            "pcre2_match_next.c",
            "pcre2_newline.c",
            "pcre2_ord2utf.c",
            "pcre2_pattern_info.c",
            "pcre2_script_run.c",
            "pcre2_serialize.c",
            "pcre2_string_utils.c",
            "pcre2_study.c",
            "pcre2_substitute.c",
            "pcre2_substring.c",
            "pcre2_tables.c",
            "pcre2_ucd.c",
            "pcre2_valid_utf.c",
            "pcre2_xclass.c",
        ],
        defines: &["HAVE_CONFIG_H", "PCRE2_CODE_UNIT_WIDTH=8", "SUPPORT_PCRE2_8", "SUPPORT_UNICODE", "PCRE2_STATIC"],
    });
    stz_bridgegen::generate("seam.decl");
}
