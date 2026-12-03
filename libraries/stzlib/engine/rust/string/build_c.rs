// The vendored C of the string group, as build.zig gives it to stz_string and stk_string at stzlib 9f08c4dec
// (needs_utf8proc, needs_pcre2, needs_snowball): the same files and -D definitions as addUtf8proc, addPcre2 and
// addSnowball. Included by string/build.rs and stk_string/build.rs, whose crates sit at the same depth, so every
// folder below is relative to either crate.
//
// Snowball is built once its vendor folder is checked out beside the others (engine/vendor/snowball): until then
// part H's stemmer has nothing to link, and the build script reruns when the folder appears.

fn build_c() {
    stz_cbuild::build(&stz_cbuild::CLib {
        name: "utf8proc",
        dir: "../../vendor/utf8proc",
        files: &["utf8proc.c"],
        defines: &["UTF8PROC_STATIC"],
    });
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
    println!("cargo::rerun-if-changed=../../vendor/snowball");
    if std::path::Path::new("../../vendor/snowball/runtime/api.c").exists() {
        // stz_cbuild writes each object beside its file's name, so the two folders are two libraries: the stemmers
        // first, then the runtime they call, the order a static link resolves them in
        stz_cbuild::build(&stz_cbuild::CLib {
            name: "snowball",
            dir: "../../vendor/snowball/src_c",
            files: &[
                "stem_UTF_8_arabic.c",
                "stem_UTF_8_basque.c",
                "stem_UTF_8_catalan.c",
                "stem_UTF_8_danish.c",
                "stem_UTF_8_dutch.c",
                "stem_UTF_8_english.c",
                "stem_UTF_8_finnish.c",
                "stem_UTF_8_french.c",
                "stem_UTF_8_german.c",
                "stem_UTF_8_greek.c",
                "stem_UTF_8_hindi.c",
                "stem_UTF_8_hungarian.c",
                "stem_UTF_8_indonesian.c",
                "stem_UTF_8_irish.c",
                "stem_UTF_8_italian.c",
                "stem_UTF_8_lithuanian.c",
                "stem_UTF_8_nepali.c",
                "stem_UTF_8_norwegian.c",
                "stem_UTF_8_portuguese.c",
                "stem_UTF_8_romanian.c",
                "stem_UTF_8_russian.c",
                "stem_UTF_8_spanish.c",
                "stem_UTF_8_swedish.c",
                "stem_UTF_8_tamil.c",
                "stem_UTF_8_turkish.c",
            ],
            defines: &[],
        });
        stz_cbuild::build(&stz_cbuild::CLib {
            name: "snowball_runtime",
            dir: "../../vendor/snowball/runtime",
            files: &["api.c", "utilities.c"],
            defines: &[],
        });
    }
}
