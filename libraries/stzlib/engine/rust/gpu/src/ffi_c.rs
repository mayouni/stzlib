//! The vendored C and C++ part C calls (GPU-SPLIT-01), declared by hand from the headers under engine/vendor at stzlib
//! 9f08c4dec: HarfBuzz 14.3.0 (hb-common.h, hb-blob.h, hb-face.h, hb-font.h, hb-buffer.h, hb-shape.h, hb-unicode.h; one
//! C++ translation unit, harfbuzz.cc), SheenBidi 3.0.0 (Headers/SheenBidi, one C unity file) and stb_truetype
//! (stb_truetype.h, built by part B's stz_stb_impl.c with STB_TRUETYPE_IMPLEMENTATION). build_c.rs builds the first
//! two as engine/build.zig's addTextShape does. Every constant and layout here is read from those headers.

use std::ffi::{c_char, c_float, c_int, c_uint, c_void};

// ---- HarfBuzz

/// hb-common.h: `typedef uint32_t hb_codepoint_t`
pub type HbCodepoint = u32;
/// hb-common.h: `typedef int32_t hb_position_t`
pub type HbPosition = i32;
/// hb-common.h: `typedef int hb_bool_t`
pub type HbBool = c_int;

/// The opaque objects.
#[repr(C)]
pub struct HbBlob {
    _private: [u8; 0],
}
#[repr(C)]
pub struct HbFace {
    _private: [u8; 0],
}
#[repr(C)]
pub struct HbFont {
    _private: [u8; 0],
}
#[repr(C)]
pub struct HbBuffer {
    _private: [u8; 0],
}
#[repr(C)]
pub struct HbUnicodeFuncs {
    _private: [u8; 0],
}

/// hb-draw.h: hb_draw_funcs_t, and hb_draw_state_t as the callbacks take it (never read here)
#[repr(C)]
pub struct HbDrawFuncs {
    _private: [u8; 0],
}
#[repr(C)]
pub struct HbDrawState {
    _private: [u8; 0],
}
/// hb-draw.h: hb_draw_move_to_func_t and hb_draw_line_to_func_t, hb_draw_quadratic_to_func_t, hb_draw_cubic_to_func_t
pub type HbDrawPoint = unsafe extern "C" fn(*mut HbDrawFuncs, *mut c_void, *mut HbDrawState, c_float, c_float, *mut c_void);
pub type HbDrawQuad =
    unsafe extern "C" fn(*mut HbDrawFuncs, *mut c_void, *mut HbDrawState, c_float, c_float, c_float, c_float, *mut c_void);
pub type HbDrawCubic = unsafe extern "C" fn(
    *mut HbDrawFuncs,
    *mut c_void,
    *mut HbDrawState,
    c_float,
    c_float,
    c_float,
    c_float,
    c_float,
    c_float,
    *mut c_void,
);
/// hb-common.h: hb_destroy_func_t
pub type HbDestroy = Option<unsafe extern "C" fn(*mut c_void)>;

/// hb-blob.h: `HB_MEMORY_MODE_DUPLICATE, HB_MEMORY_MODE_READONLY, ...` -- READONLY is 1
pub const HB_MEMORY_MODE_READONLY: c_int = 1;

/// hb-common.h: `HB_DIRECTION_LTR = 4, HB_DIRECTION_RTL, HB_DIRECTION_TTB, HB_DIRECTION_BTT`
pub const HB_DIRECTION_LTR: c_int = 4;
pub const HB_DIRECTION_RTL: c_int = 5;
pub const HB_DIRECTION_TTB: c_int = 6;

/// hb-unicode.h, hb_unicode_general_category_t: CONTROL 0, FORMAT 1, UNASSIGNED 2, PRIVATE_USE 3, SURROGATE 4,
/// LOWERCASE_LETTER 5, MODIFIER_LETTER 6, OTHER_LETTER 7, TITLECASE_LETTER 8, UPPERCASE_LETTER 9, SPACING_MARK 10,
/// ENCLOSING_MARK 11, NON_SPACING_MARK 12, ...
pub const HB_UNICODE_GENERAL_CATEGORY_FORMAT: c_int = 1;
pub const HB_UNICODE_GENERAL_CATEGORY_SPACING_MARK: c_int = 10;
pub const HB_UNICODE_GENERAL_CATEGORY_ENCLOSING_MARK: c_int = 11;
pub const HB_UNICODE_GENERAL_CATEGORY_NON_SPACING_MARK: c_int = 12;

/// hb-buffer.h: `hb_glyph_info_t { codepoint; mask; cluster; var1; var2 }`, five 32-bit fields
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HbGlyphInfo {
    pub codepoint: HbCodepoint,
    pub mask: u32,
    pub cluster: u32,
    pub var1: u32,
    pub var2: u32,
}

/// hb-buffer.h: `hb_glyph_position_t { x_advance; y_advance; x_offset; y_offset; var }`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HbGlyphPosition {
    pub x_advance: HbPosition,
    pub y_advance: HbPosition,
    pub x_offset: HbPosition,
    pub y_offset: HbPosition,
    pub var: u32,
}

/// hb-font.h: `hb_font_extents_t { ascender; descender; line_gap; reserved9 .. reserved1 }`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct HbFontExtents {
    pub ascender: HbPosition,
    pub descender: HbPosition,
    pub line_gap: HbPosition,
    pub reserved: [HbPosition; 9],
}

/// hb-common.h: `hb_glyph_extents_t { x_bearing; y_bearing; width; height }`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct HbGlyphExtents {
    pub x_bearing: HbPosition,
    pub y_bearing: HbPosition,
    pub width: HbPosition,
    pub height: HbPosition,
}

unsafe extern "C" {
    pub fn hb_blob_create(
        data: *const c_char,
        length: c_uint,
        mode: c_int,
        user_data: *mut c_void,
        destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> *mut HbBlob;
    pub fn hb_blob_destroy(blob: *mut HbBlob);
    pub fn hb_blob_get_length(blob: *mut HbBlob) -> c_uint;
    pub fn hb_face_create(blob: *mut HbBlob, index: c_uint) -> *mut HbFace;
    pub fn hb_face_destroy(face: *mut HbFace);
    pub fn hb_face_get_glyph_count(face: *const HbFace) -> c_uint;
    pub fn hb_face_reference_table(face: *const HbFace, tag: u32) -> *mut HbBlob;
    pub fn hb_face_get_upem(face: *const HbFace) -> c_uint;
    pub fn hb_font_create(face: *mut HbFace) -> *mut HbFont;
    pub fn hb_font_destroy(font: *mut HbFont);
    pub fn hb_font_set_scale(font: *mut HbFont, x_scale: c_int, y_scale: c_int);
    pub fn hb_font_get_nominal_glyph(font: *mut HbFont, unicode: HbCodepoint, glyph: *mut HbCodepoint) -> HbBool;
    pub fn hb_font_get_h_extents(font: *mut HbFont, extents: *mut HbFontExtents) -> HbBool;
    pub fn hb_font_get_glyph_extents(font: *mut HbFont, glyph: HbCodepoint, extents: *mut HbGlyphExtents) -> HbBool;
    pub fn hb_font_draw_glyph(font: *mut HbFont, glyph: HbCodepoint, dfuncs: *mut HbDrawFuncs, draw_data: *mut c_void);
    pub fn hb_draw_funcs_create() -> *mut HbDrawFuncs;
    pub fn hb_draw_funcs_make_immutable(dfuncs: *mut HbDrawFuncs);
    pub fn hb_draw_funcs_set_move_to_func(d: *mut HbDrawFuncs, f: HbDrawPoint, user: *mut c_void, destroy: HbDestroy);
    pub fn hb_draw_funcs_set_line_to_func(d: *mut HbDrawFuncs, f: HbDrawPoint, user: *mut c_void, destroy: HbDestroy);
    pub fn hb_draw_funcs_set_quadratic_to_func(d: *mut HbDrawFuncs, f: HbDrawQuad, user: *mut c_void, destroy: HbDestroy);
    pub fn hb_draw_funcs_set_cubic_to_func(d: *mut HbDrawFuncs, f: HbDrawCubic, user: *mut c_void, destroy: HbDestroy);
    pub fn hb_buffer_create() -> *mut HbBuffer;
    pub fn hb_buffer_reset(buffer: *mut HbBuffer);
    pub fn hb_buffer_add_utf8(buffer: *mut HbBuffer, text: *const c_char, text_length: c_int, item_offset: c_uint, item_length: c_int);
    pub fn hb_buffer_guess_segment_properties(buffer: *mut HbBuffer);
    pub fn hb_buffer_set_direction(buffer: *mut HbBuffer, direction: c_int);
    pub fn hb_buffer_get_glyph_infos(buffer: *mut HbBuffer, length: *mut c_uint) -> *mut HbGlyphInfo;
    pub fn hb_buffer_get_glyph_positions(buffer: *mut HbBuffer, length: *mut c_uint) -> *mut HbGlyphPosition;
    pub fn hb_shape(font: *mut HbFont, buffer: *mut HbBuffer, features: *const c_void, num_features: c_uint);
    pub fn hb_unicode_funcs_get_default() -> *mut HbUnicodeFuncs;
    pub fn hb_unicode_general_category(ufuncs: *mut HbUnicodeFuncs, unicode: HbCodepoint) -> c_int;
}

// ---- SheenBidi (Headers/SheenBidi: SBBase.h, SBCodepointSequence.h, SBRun.h, SBAlgorithm.h, SBParagraph.h, SBLine.h)

/// SBBase.h: `typedef uintptr_t SBUInteger`, `typedef SBUInt8 SBLevel`
pub type SbUInteger = usize;
pub type SbLevel = u8;
/// SBBase.h: `#define SBLevelDefaultLTR 0xFE`
pub const SB_LEVEL_DEFAULT_LTR: SbLevel = 0xFE;
/// SBCodepointSequence.h: `SBStringEncodingUTF8 = 0`
pub const SB_STRING_ENCODING_UTF8: u32 = 0;

#[repr(C)]
pub struct SbAlgorithm {
    _private: [u8; 0],
}
#[repr(C)]
pub struct SbParagraph {
    _private: [u8; 0],
}
#[repr(C)]
pub struct SbLine {
    _private: [u8; 0],
}

/// SBCodepointSequence.h: `{ SBStringEncoding stringEncoding; void *stringBuffer; SBUInteger stringLength; }`
#[repr(C)]
pub struct SbCodepointSequence {
    pub string_encoding: u32,
    pub string_buffer: *mut c_void,
    pub string_length: SbUInteger,
}

/// SBRun.h: `{ SBUInteger offset; SBUInteger length; SBLevel level; }`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SbRun {
    pub offset: SbUInteger,
    pub length: SbUInteger,
    pub level: SbLevel,
}

unsafe extern "C" {
    pub fn SBAlgorithmCreate(codepoint_sequence: *const SbCodepointSequence) -> *mut SbAlgorithm;
    pub fn SBAlgorithmRelease(algorithm: *mut SbAlgorithm);
    pub fn SBAlgorithmCreateParagraph(
        algorithm: *mut SbAlgorithm,
        paragraph_offset: SbUInteger,
        suggested_length: SbUInteger,
        base_level: SbLevel,
    ) -> *mut SbParagraph;
    pub fn SBParagraphRelease(paragraph: *mut SbParagraph);
    pub fn SBParagraphGetLength(paragraph: *mut SbParagraph) -> SbUInteger;
    pub fn SBParagraphGetBaseLevel(paragraph: *mut SbParagraph) -> SbLevel;
    pub fn SBParagraphCreateLine(paragraph: *mut SbParagraph, line_offset: SbUInteger, line_length: SbUInteger) -> *mut SbLine;
    pub fn SBLineRelease(line: *mut SbLine);
    pub fn SBLineGetRunCount(line: *mut SbLine) -> SbUInteger;
    pub fn SBLineGetRunsPtr(line: *mut SbLine) -> *const SbRun;
}

// ---- stb_truetype (stb_truetype.h)

/// stb_truetype.h: `typedef struct { stbtt_vertex_type x,y,cx,cy,cx1,cy1; unsigned char type,padding; } stbtt_vertex`
/// with `#define stbtt_vertex_type short`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StbttVertex {
    pub x: i16,
    pub y: i16,
    pub cx: i16,
    pub cy: i16,
    pub cx1: i16,
    pub cy1: i16,
    pub kind: u8,
    pub padding: u8,
}

/// stb_truetype.h: `typedef struct { int w,h,stride; unsigned char *pixels; } stbtt__bitmap`
#[repr(C)]
pub struct StbttBitmap {
    pub w: c_int,
    pub h: c_int,
    pub stride: c_int,
    pub pixels: *mut u8,
}

// stb_truetype only fills shapes: it never reads a font file here (gpu_text.rs, "WHO READS THE FONT FILE")
unsafe extern "C" {
    pub fn stbtt_Rasterize(
        result: *mut StbttBitmap,
        flatness_in_pixels: c_float,
        vertices: *mut StbttVertex,
        num_verts: c_int,
        scale_x: c_float,
        scale_y: c_float,
        shift_x: c_float,
        shift_y: c_float,
        x_off: c_int,
        y_off: c_int,
        invert: c_int,
        userdata: *mut c_void,
    );
}
