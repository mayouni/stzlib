// stz_neural, part F2's vendored code (NEURAL-SPLIT-01): stb_image, which the OCR pipeline decodes its page images with
// (ocr_pipeline.zig's loadImage: stbi_load_from_memory, stbi_image_free), as engine/build.zig's addStb builds it for
// stz_neural at stzlib 9f08c4dec (needs_stb): vendor/stb/stz_stb_impl.c, the translation unit that owns the
// stb_image and stb_truetype implementations (STBI_NO_STDIO, STBI_NO_HDR, STBI_NO_PIC, STBI_NO_PNM), with
// addStb's reader_flags, compiled by stz_cbuild as the Zig compiles C in ReleaseSafe. addStb's second file, stb_image_write, is not
// built here: no name of stz_neural reaches it (the pipeline writes its BMPs with image_core's bmp24).
//
// Called from build.rs's main; everything here is part F2's.

pub fn part_f2() {
    let stb = stz_cbuild::CLib { name: "stb", dir: "../../vendor/stb", files: &["stz_stb_impl.c"], defines: &[] };
    stz_cbuild::build_with(&stb, &stz_cbuild::READER_FLAGS);
}
