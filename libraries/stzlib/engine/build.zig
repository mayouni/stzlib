const std = @import("std");
const builtin = @import("builtin");

const Domain = struct {
    name: []const u8,
    entry: []const u8,
    needs_utf8proc: bool = false,
    needs_pcre2: bool = false,
    needs_snowball: bool = false,
    needs_ring: bool = false,
    needs_sqlite: bool = false,
    needs_libuv: bool = false,
    needs_libcurl: bool = false,
    needs_ggml: bool = false,
    needs_mbedtls: bool = false,
    needs_treesitter: bool = false,
    needs_wgpu: bool = false,
    needs_zlib: bool = false, // vendored zlib compiled in (GR1: the PNG encoder)
    needs_stb: bool = false, // vendored stb_truetype + stb_image (GR1 text/texture)
    needs_webp: bool = false, // vendored libwebp, DECODER ONLY (IM9b) -- SEE addWebp
    needs_quirc: bool = false, // vendored quirc, the QR reader (IM9c) -- SEE addQuirc
    needs_kissat: bool = false, // vendored Kissat, the SAT solver (stzlib-logic R3) -- SEE addKissat
    needs_clingo: bool = false, // vendored clingo, answer set programming (stzlib-logic R6) -- SEE addClingo
    needs_highs: bool = false, // vendored HiGHS, linear and integer programming (stzlib-logic R7) -- SEE addHighs
    needs_z3: bool = false, // vendored Z3, satisfiability modulo theories (stzlib-logic R8) -- SEE addZ3
    needs_textshape: bool = false, // vendored HarfBuzz + SheenBidi (GR2 text pipeline)
    needs_glfw: bool = false, // vendored GLFW (GR5 windowing) -- SEE addGlfw
    needs_miniaudio_dec: bool = false, // miniaudio, decoders only (SN1 portable half)
    needs_miniaudio_dev: bool = false, // miniaudio, full device backends (SN1 per-OS half)
    needs_speech: bool = false, // the platform speech engine (VC1 -- SAPI on Windows)
    needs_camera: bool = false, // the platform's cameras (IM10 -- Media Foundation on Windows, V4L2 on Linux)
    needs_rmlui: bool = false, // vendored RmlUi (G1 layout/markup) -- SEE addRmlUi
    // vendored AccessKit (G4b). HEADER ONLY: accesskit.dll is loaded at
    // runtime by name, never linked, exactly as needs_wgpu arranges for
    // wgpu_native. So stz_a11y.dll always loads and a machine without the
    // vendored runtime simply has no screen-reader bridge.
    needs_accesskit: bool = false,
    // the OS boundary (B1, src/boundary.zig): AppContainer profiles (userenv) and access rules (advapi32) on Windows
    needs_boundary: bool = false,
};

// Core (stk_*): minimal, fast, constrained environments
const core_domains = [_]Domain{
    .{ .name = "stk_string", .entry = "src/stk_string_entry.zig", .needs_utf8proc = true, .needs_pcre2 = true, .needs_snowball = true, .needs_ring = true },
    .{ .name = "stk_datetime", .entry = "src/stk_datetime_entry.zig", .needs_ring = true },
    .{ .name = "stk_file", .entry = "src/stk_file_entry.zig", .needs_ring = true },
    .{ .name = "stk_locale", .entry = "src/stk_locale_entry.zig", .needs_ring = true },
};

// Base (stz_*): full features, superset of Core
const base_domains = [_]Domain{
    .{ .name = "stz_string", .entry = "src/stz_string_entry.zig", .needs_utf8proc = true, .needs_pcre2 = true, .needs_snowball = true, .needs_ring = true },
    .{ .name = "stz_datetime", .entry = "src/stz_datetime_entry.zig", .needs_ring = true },
    .{ .name = "stz_file", .entry = "src/stz_file_entry.zig", .needs_ring = true },
    .{ .name = "stz_locale", .entry = "src/stz_locale_entry.zig", .needs_ring = true },
    .{ .name = "stz_regex", .entry = "src/stz_regex_entry.zig", .needs_utf8proc = true, .needs_pcre2 = true, .needs_ring = true },
    .{ .name = "stz_bytes", .entry = "src/stz_bytes_entry.zig", .needs_ring = true },
    .{ .name = "stz_json", .entry = "src/stz_json_entry.zig", .needs_ring = true },
    .{ .name = "stz_url", .entry = "src/stz_url_entry.zig", .needs_ring = true },
    .{ .name = "stz_system", .entry = "src/stz_system_entry.zig", .needs_ring = true },
    .{ .name = "stz_unicode", .entry = "src/stz_unicode_entry.zig", .needs_utf8proc = true, .needs_ring = true },
    .{ .name = "stz_meta", .entry = "src/stz_meta_entry.zig", .needs_ring = true },
    .{ .name = "stz_value", .entry = "src/stz_value_entry.zig", .needs_utf8proc = true, .needs_ring = true },
    .{ .name = "stz_number", .entry = "src/stz_number_entry.zig", .needs_ring = true },
    .{ .name = "stz_list", .entry = "src/stz_list_entry.zig", .needs_utf8proc = true, .needs_ring = true },
    .{ .name = "stz_hashmap", .entry = "src/stz_hashmap_entry.zig", .needs_utf8proc = true, .needs_ring = true },
    .{ .name = "stz_unidata", .entry = "src/stz_unidata_entry.zig", .needs_sqlite = true, .needs_ring = true },
    .{ .name = "stz_table", .entry = "src/stz_table_entry.zig", .needs_utf8proc = true, .needs_ring = true },
    .{ .name = "stz_matrix", .entry = "src/stz_matrix_entry.zig", .needs_ring = true, .needs_ggml = true },
    .{ .name = "stz_random", .entry = "src/stz_random_entry.zig", .needs_ring = true },
    .{ .name = "stz_csv", .entry = "src/stz_csv_entry.zig", .needs_ring = true },
    // needs_wgpu: GS6a routes t-SNE epochs through its own wgpu device (tsne_gpu.zig), the neural precedent
    .{ .name = "stz_stats", .entry = "src/stz_stats_entry.zig", .needs_ring = true, .needs_utf8proc = true, .needs_wgpu = true },
    // needs_wgpu: GS3 routes the force layout through its own wgpu device (graph_layout_gpu.zig), the stats precedent
    .{ .name = "stz_graph", .entry = "src/stz_graph_entry.zig", .needs_ring = true, .needs_wgpu = true },
    .{ .name = "stz_text", .entry = "src/stz_text_entry.zig", .needs_ring = true },
    .{ .name = "stz_yielder", .entry = "src/stz_yielder_entry.zig", .needs_ring = true },
    .{ .name = "stz_uuid", .entry = "src/stz_uuid_entry.zig", .needs_ring = true },
    .{ .name = "stz_codec", .entry = "src/stz_codec_entry.zig", .needs_ring = true },
    .{ .name = "stz_bits", .entry = "src/stz_bits_entry.zig", .needs_ring = true },
    .{ .name = "stz_html", .entry = "src/stz_html_entry.zig", .needs_ring = true },
    .{ .name = "stz_http", .entry = "src/stz_http_entry.zig", .needs_ring = true, .needs_libcurl = true },
    .{ .name = "stz_tcp", .entry = "src/stz_tcp_entry.zig", .needs_ring = true },
    // WebSocket client (RFC 6455) over the engine socket; wss over mbedTLS, the engine's own TLS path
    .{ .name = "stz_ws", .entry = "src/stz_ws_entry.zig", .needs_ring = true, .needs_mbedtls = true, .needs_zlib = true },
    // the image plane (IM0): one image type, codecs, classical ops -- portable, no GPU (SOFTANZA_IMAGE_INTELLIGENCE.md)
    .{ .name = "stz_image", .entry = "src/stz_image_entry.zig", .needs_ring = true, .needs_zlib = true, .needs_stb = true, .needs_webp = true, .needs_quirc = true },
    .{ .name = "stz_fswatch", .entry = "src/stz_fswatch_entry.zig", .needs_ring = true },
    .{ .name = "stz_time", .entry = "src/stz_time_entry.zig", .needs_ring = true },
    .{ .name = "stz_pool", .entry = "src/stz_pool_entry.zig", .needs_ring = true },
    .{ .name = "stz_resilience", .entry = "src/stz_resilience_entry.zig", .needs_ring = true },
    .{ .name = "stz_histogram", .entry = "src/stz_histogram_entry.zig", .needs_ring = true },
    .{ .name = "stz_reactor", .entry = "src/stz_reactor_entry.zig", .needs_ring = true, .needs_libuv = true, .needs_libcurl = true, .needs_mbedtls = true },
    .{ .name = "stz_tracectx", .entry = "src/stz_tracectx_entry.zig", .needs_ring = true },
    .{ .name = "stz_testsrv", .entry = "src/stz_testsrv_entry.zig", .needs_ring = true },
    .{ .name = "stz_geo", .entry = "src/stz_geo_entry.zig", .needs_ring = true },
    .{ .name = "stz_compress", .entry = "src/stz_compress_entry.zig", .needs_ring = true, .needs_zlib = true },
    .{ .name = "stz_solver", .entry = "src/stz_solver_entry.zig", .needs_ring = true },
    .{ .name = "stz_db", .entry = "src/stz_db_entry.zig", .needs_sqlite = true, .needs_ring = true },
    .{ .name = "stz_polyglot", .entry = "src/stz_polyglot_entry.zig", .needs_treesitter = true, .needs_ring = true },
    .{ .name = "stz_watch", .entry = "src/stz_watch_entry.zig", .needs_ring = true },
    .{ .name = "stz_perf", .entry = "src/stz_perf_entry.zig", .needs_ring = true },
    // the Testoor core (P3 of base/testoor/SOFTANZA_TESTOOR_ROADMAP.md): judge, promises, logbook
    .{ .name = "stz_testoor", .entry = "src/stz_testoor_entry.zig", .needs_ring = true },
    .{ .name = "stz_seclog", .entry = "src/stz_seclog_entry.zig", .needs_ring = true, .needs_sqlite = true },
    .{ .name = "stz_cache", .entry = "src/stz_cache_entry.zig", .needs_ring = true },
    .{ .name = "stz_stream", .entry = "src/stz_stream_entry.zig", .needs_ring = true },
    .{ .name = "stz_process", .entry = "src/stz_process_entry.zig", .needs_ring = true, .needs_boundary = true },
    .{ .name = "stz_arith", .entry = "src/stz_arith_entry.zig", .needs_ring = true },
    .{ .name = "stz_profiler", .entry = "src/stz_profiler_entry.zig", .needs_ring = true },
    .{ .name = "stz_crypto", .entry = "src/stz_crypto_entry.zig", .needs_ring = true, .needs_mbedtls = true },
    .{ .name = "stz_embed", .entry = "src/stz_embed_entry.zig", .needs_ring = true },
    .{ .name = "stz_smallfn", .entry = "src/stz_smallfn_entry.zig", .needs_ring = true },
    .{ .name = "stz_numtheory", .entry = "src/stz_numtheory_entry.zig", .needs_ring = true },
    .{ .name = "stz_splitter", .entry = "src/stz_splitter_entry.zig", .needs_ring = true },
    .{ .name = "stz_pattern", .entry = "src/stz_pattern_entry.zig", .needs_ring = true },
    .{ .name = "stz_stringart", .entry = "src/stz_stringart_entry.zig", .needs_ring = true },
    .{ .name = "stz_display", .entry = "src/stz_display_entry.zig", .needs_ring = true },
    .{ .name = "stz_constraint", .entry = "src/stz_constraint_entry.zig", .needs_ring = true },
    .{ .name = "stz_natlang", .entry = "src/stz_natlang_entry.zig", .needs_utf8proc = true, .needs_ring = true },
    .{ .name = "stz_ccode", .entry = "src/stz_ccode_entry.zig", .needs_ring = true },
    .{ .name = "stz_reactive", .entry = "src/stz_reactive_entry.zig", .needs_ring = true },
    .{ .name = "stz_namedvars", .entry = "src/stz_namedvars_entry.zig", .needs_ring = true },
    .{ .name = "stz_adverb", .entry = "src/stz_adverb_entry.zig", .needs_ring = true },
    .{ .name = "stz_timeline", .entry = "src/stz_timeline_entry.zig", .needs_ring = true },
    .{ .name = "stz_gridnav", .entry = "src/stz_gridnav_entry.zig", .needs_ring = true },
    .{ .name = "stz_sectmerge", .entry = "src/stz_sectmerge_entry.zig", .needs_ring = true },
    .{ .name = "stz_deepops", .entry = "src/stz_deepops_entry.zig", .needs_ring = true },
    .{ .name = "stz_reaxis", .entry = "src/stz_reaxis_entry.zig", .needs_ring = true },
    .{ .name = "stz_softanzuter", .entry = "src/stz_softanzuter_entry.zig", .needs_ring = true },
    .{ .name = "stz_similarity", .entry = "src/stz_similarity_entry.zig", .needs_ring = true },
    .{ .name = "stz_validator", .entry = "src/stz_validator_entry.zig", .needs_ring = true },
    .{ .name = "stz_sequence", .entry = "src/stz_sequence_entry.zig", .needs_ring = true },
    .{ .name = "stz_intseq", .entry = "src/stz_intseq_entry.zig", .needs_ring = true },
    .{ .name = "stz_relations", .entry = "src/stz_relations_entry.zig", .needs_ring = true },
    .{ .name = "stz_statemachine", .entry = "src/stz_statemachine_entry.zig", .needs_ring = true },
    // the logic core, tier 1 (stzlib-logic R1, COMPASS-EXTERCODE-01 (b)): rules to a fixed point, written in Zig, vendoring nothing
    .{ .name = "stz_logic", .entry = "src/stz_logic_entry.zig", .needs_ring = true, .needs_kissat = true },
    // answer set programming (stzlib-logic R6): clingo is C++ (exceptions, libc++), so it is a DLL of its own, as
    // RmlUi is, and stz_logic stays Zig and C
    .{ .name = "stz_asp", .entry = "src/stz_asp_entry.zig", .needs_ring = true, .needs_clingo = true },
    // linear and integer programming (stzlib-logic R7): HiGHS is C++, a DLL of its own, BESIDE optim.zig's simplex
    .{ .name = "stz_highs", .entry = "src/stz_highs_entry.zig", .needs_ring = true, .needs_highs = true },
    // satisfiability modulo theories (stzlib-logic R8, LOGIC-Z3-SIZE-01 (b)): Z3 is C++, a DLL of its own, 31.9 MB
    .{ .name = "stz_z3", .entry = "src/stz_z3_entry.zig", .needs_ring = true, .needs_z3 = true },
    // Modern/neural tier: vendored ggml (CPU-only) for runtime GGUF inference.
    // needs_wgpu: the forward pass routes big matmuls through the wgpu plane
    // (neural_gpu.zig imports gpu.zig -- headers only, runtime LoadLibrary).
    .{ .name = "stz_neural", .entry = "src/stz_neural_entry.zig", .needs_ring = true, .needs_ggml = true, .needs_wgpu = true, .needs_stb = true, .needs_utf8proc = true }, // stb: the OCR pipeline decodes its page images (O3b); utf8proc: the CLIP tokenizer (IM9f)
    // GPU plane lifecycle (G1). Headers only: wgpu_native.dll is loaded at
    // RUNTIME (LoadLibrary in gpu.zig), never linked, so this DLL loads on
    // GPU-less machines and degrades to counted fallback.
    .{ .name = "stz_gpu", .entry = "src/stz_gpu_entry.zig", .needs_ring = true, .needs_wgpu = true, .needs_zlib = true, .needs_stb = true, .needs_textshape = true },
    // GR5 windowing. Its OWN DLL on purpose: GLFW is the one vendored
    // dependency that cannot cross-compile from here (X11/Cocoa headers
    // are not bundled with Zig), and linking it into stz_gpu would cost
    // the GPU plane a portability property that is already guarded.
    .{ .name = "stz_window", .entry = "src/stz_window_entry.zig", .needs_ring = true, .needs_glfw = true },
    // G1 of the GUI plane: layout and markup. Its OWN DLL for the same
    // reason stz_window is -- a dependency whose build requirements differ
    // from the GPU plane's does not get to impose them on it. RmlUi needs
    // C++ EXCEPTIONS and RTTI (measured in G0: itlib/flat_map throws,
    // Traits.h calls typeid), while stz_gpu compiles HarfBuzz with
    // -fno-exceptions -fno-rtti. It never touches wgpu: it hands out a
    // display list and the graphics plane draws it.
    // G2 adds needs_textshape + needs_stb: the SAME gpu_text.zig pipeline
    // (SheenBidi -> HarfBuzz -> stb_truetype) compiled a second time into
    // THIS DLL, so RmlUi lays out with real shaped widths. Two DLLs, two
    // copies, zero cross-DLL calls -- and the painting side (stz_gpu) runs
    // the same source on the same font bytes, so widths and pixels agree
    // by construction rather than by protocol.
    .{ .name = "stz_gui", .entry = "src/stz_gui_entry.zig", .needs_ring = true, .needs_rmlui = true, .needs_textshape = true, .needs_stb = true },
    // The accessibility bridge (G4b). SEPARATE from stz_gui for the same
    // reason stz_window is separate from stz_gpu: AccessKit is per-OS,
    // and a per-OS dependency does not belong in the portable half.
    .{ .name = "stz_a11y", .entry = "src/stz_a11y_entry.zig", .needs_ring = true, .needs_accesskit = true },
    // SN1 sound plane, TWO DLLs -- the split is FACT 3 of SOFTANZA_SOUND_PLAN.md,
    // adopted up front from the GR5 lesson above rather than rediscovered.
    // stz_sound is portable and cross-compiles everywhere; stz_audiodev carries
    // the device backends. SN0 measured that the device half ALSO cross-compiles
    // to Linux (miniaudio dlopens ALSA/Pulse instead of needing their headers),
    // so only macOS is genuinely per-OS here -- better than GLFW managed.
    .{ .name = "stz_sound", .entry = "src/stz_sound_entry.zig", .needs_ring = true, .needs_miniaudio_dec = true },
    .{ .name = "stz_audiodev", .entry = "src/stz_audiodev_entry.zig", .needs_ring = true, .needs_miniaudio_dev = true },
    // VC1 voice plane. A THIRD DLL, for the same reason there is a second one:
    // a platform voice is a per-OS service (SAPI here, AVSpeechSynthesizer on
    // macOS, espeak-ng or nothing on Linux), and stz_sound must stay portable.
    // It vendors NOTHING -- SAPI ships with the OS, so the only dependency is
    // ole32 for COM.
    .{ .name = "stz_voice", .entry = "src/stz_voice_entry.zig", .needs_ring = true, .needs_speech = true },
    // IM10: frames from a camera. Its own DLL for the reason of the three above, and it vendors nothing.
    .{ .name = "stz_camera", .entry = "src/stz_camera_entry.zig", .needs_ring = true, .needs_camera = true },
};

// VC1: the platform speech engine. Nothing is vendored and nothing is built --
// SAPI is part of Windows, and Zig already ships MinGW's sapi.h, so the whole
// dependency is COM. macOS and Linux link nothing yet and voice.zig refuses at
// runtime with a message, which is the honest state until each is measured.
fn addSpeech(lib: *std.Build.Step.Compile, os: std.Target.Os.Tag) void {
    if (os == .windows) {
        for ([_][]const u8{ "ole32", "oleaut32" }) |l| lib.linkSystemLibrary(l);
    }
}

fn addUtf8proc(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/utf8proc"));
    lib.addCSourceFiles(.{
        .files = &.{"vendor/utf8proc/utf8proc.c"},
        .flags = &.{"-DUTF8PROC_STATIC"},
    });
}

// Snowball stemmer (libstemmer) -- English UTF-8 only, minimal footprint.
fn addSnowball(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/snowball/runtime"));
    mod.addIncludePath(b.path("vendor/snowball/src_c"));
    lib.addCSourceFiles(.{
        .files = &.{
            "vendor/snowball/runtime/api.c",
            "vendor/snowball/runtime/utilities.c",
            "vendor/snowball/src_c/stem_UTF_8_arabic.c",
            "vendor/snowball/src_c/stem_UTF_8_basque.c",
            "vendor/snowball/src_c/stem_UTF_8_catalan.c",
            "vendor/snowball/src_c/stem_UTF_8_danish.c",
            "vendor/snowball/src_c/stem_UTF_8_dutch.c",
            "vendor/snowball/src_c/stem_UTF_8_english.c",
            "vendor/snowball/src_c/stem_UTF_8_finnish.c",
            "vendor/snowball/src_c/stem_UTF_8_french.c",
            "vendor/snowball/src_c/stem_UTF_8_german.c",
            "vendor/snowball/src_c/stem_UTF_8_greek.c",
            "vendor/snowball/src_c/stem_UTF_8_hindi.c",
            "vendor/snowball/src_c/stem_UTF_8_hungarian.c",
            "vendor/snowball/src_c/stem_UTF_8_indonesian.c",
            "vendor/snowball/src_c/stem_UTF_8_irish.c",
            "vendor/snowball/src_c/stem_UTF_8_italian.c",
            "vendor/snowball/src_c/stem_UTF_8_lithuanian.c",
            "vendor/snowball/src_c/stem_UTF_8_nepali.c",
            "vendor/snowball/src_c/stem_UTF_8_norwegian.c",
            "vendor/snowball/src_c/stem_UTF_8_portuguese.c",
            "vendor/snowball/src_c/stem_UTF_8_romanian.c",
            "vendor/snowball/src_c/stem_UTF_8_russian.c",
            "vendor/snowball/src_c/stem_UTF_8_spanish.c",
            "vendor/snowball/src_c/stem_UTF_8_swedish.c",
            "vendor/snowball/src_c/stem_UTF_8_tamil.c",
            "vendor/snowball/src_c/stem_UTF_8_turkish.c",
        },
    });
}

// Vendored ggml (CPU-only) -- the modern/neural inference core. Compiled from
// source like utf8proc/pcre2/snowball; GPU backends pruned. GGML_VERSION/COMMIT
// are normally injected by CMake, so we define them. C and C++ are split (C++
// needs c++17 + libc++).
fn addGgml(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    const g = "vendor/ggml";
    mod.addIncludePath(b.path(g ++ "/include"));
    mod.addIncludePath(b.path(g ++ "/src"));
    mod.addIncludePath(b.path(g ++ "/src/ggml-cpu"));
    mod.addIncludePath(b.path(g ++ "/src/ggml-cpu/arch/x86"));

    const cflags = &[_][]const u8{
        "-DGGML_VERSION=\"0.0.0-stz\"",
        "-DGGML_COMMIT=\"stz\"",
        "-DGGML_USE_CPU",
        "-DGGML_SCHED_MAX_COPIES=4",
        "-DNDEBUG",
        // ggml's own C relies on pointer arithmetic UBSan flags as UB (null+offset
        // in graph/hash-set code). It's vendored third-party code, not ours, and
        // works in production (llama.cpp) -- don't run it under our UBSan.
        "-fno-sanitize=undefined",
    };
    // llamafile's tinyBLAS for F32 x F32 products, in stz_neural ONLY (ggml-cpu.c is patched to use it for F32
    // weights only, so quantised language models keep ggml's kernels). Measured 2026-10-30 on the seven OCR golden
    // pages: the recogniser 20.2-20.8 s -> 16.0-17.4 s, every line's text and confidence identical. stz_matrix keeps
    // ggml's own kernels: its products are left exactly as they were.
    const tiny = std.mem.eql(u8, lib.name, "stz_neural");
    const cflags_tiny = cflags.* ++ [_][]const u8{"-DGGML_USE_LLAMAFILE"};
    lib.addCSourceFiles(.{
        .files = &.{
            g ++ "/src/ggml.c",
            g ++ "/src/ggml-alloc.c",
            g ++ "/src/ggml-quants.c",
            g ++ "/src/ggml-cpu/quants.c",
            g ++ "/src/ggml-cpu/arch/x86/quants.c",
        },
        .flags = cflags,
    });
    lib.addCSourceFiles(.{
        .files = &.{g ++ "/src/ggml-cpu/ggml-cpu.c"},
        .flags = if (tiny) &cflags_tiny else cflags,
    });

    const cxxflags = &[_][]const u8{
        "-DGGML_VERSION=\"0.0.0-stz\"",
        "-DGGML_COMMIT=\"stz\"",
        "-DGGML_USE_CPU",
        "-DGGML_SCHED_MAX_COPIES=4",
        "-DNDEBUG",
        "-std=c++17",
        "-fno-sanitize=undefined",
    };
    lib.addCSourceFiles(.{
        .files = &.{
            g ++ "/src/ggml.cpp",
            g ++ "/src/ggml-threading.cpp",
            g ++ "/src/ggml-backend.cpp",
            g ++ "/src/ggml-backend-reg.cpp",
            g ++ "/src/ggml-backend-meta.cpp",
            g ++ "/src/ggml-backend-dl.cpp",
            g ++ "/src/gguf.cpp",
            g ++ "/src/ggml-cpu/ggml-cpu.cpp",
            g ++ "/src/ggml-cpu/ops.cpp",
            g ++ "/src/ggml-cpu/vec.cpp",
            g ++ "/src/ggml-cpu/binary-ops.cpp",
            g ++ "/src/ggml-cpu/unary-ops.cpp",
            g ++ "/src/ggml-cpu/traits.cpp",
            g ++ "/src/ggml-cpu/repack.cpp",
            g ++ "/src/ggml-cpu/tiled/tiled.cpp",
            g ++ "/src/ggml-cpu/tiled/tiled-kernel.cpp",
            g ++ "/src/ggml-cpu/arch/x86/cpu-feats.cpp",
            g ++ "/src/ggml-cpu/arch/x86/repack.cpp",
        },
        .flags = cxxflags,
    });
    if (tiny) lib.addCSourceFiles(.{ .files = &.{g ++ "/src/ggml-cpu/llamafile/sgemm.cpp"}, .flags = cxxflags });
    lib.linkLibCpp();
}

// UBSan-trap flags for the fuzz harnesses (see addMbedtls). Appended to a
// vendored lib's base flags so UB in its C becomes an illegal-instruction
// trap -- no ubsan runtime needed, works in the plain fuzz executable.
fn ubsanFlags(b: *std.Build, base: []const []const u8) []const []const u8 {
    var f: std.ArrayList([]const u8) = .{};
    for (base) |x| f.append(b.allocator, x) catch @panic("oom");
    f.append(b.allocator, "-fsanitize=undefined") catch @panic("oom");
    f.append(b.allocator, "-fsanitize-trap=undefined") catch @panic("oom");
    return f.items;
}

const pcre2_dir = "vendor/pcre2/pcre2-10.47/src";
const pcre2_base_flags = [_][]const u8{
    "-DHAVE_CONFIG_H",
    "-DPCRE2_CODE_UNIT_WIDTH=8",
    "-DSUPPORT_PCRE2_8",
    "-DSUPPORT_UNICODE",
    "-DPCRE2_STATIC",
};
const pcre2_files = [_][]const u8{
    pcre2_dir ++ "/pcre2_auto_possess.c",
            pcre2_dir ++ "/pcre2_chartables.c",
            pcre2_dir ++ "/pcre2_chkdint.c",
            pcre2_dir ++ "/pcre2_compile.c",
            pcre2_dir ++ "/pcre2_compile_cgroup.c",
            pcre2_dir ++ "/pcre2_compile_class.c",
            pcre2_dir ++ "/pcre2_config.c",
            pcre2_dir ++ "/pcre2_context.c",
            pcre2_dir ++ "/pcre2_convert.c",
            pcre2_dir ++ "/pcre2_dfa_match.c",
            pcre2_dir ++ "/pcre2_error.c",
            pcre2_dir ++ "/pcre2_extuni.c",
            pcre2_dir ++ "/pcre2_find_bracket.c",
            pcre2_dir ++ "/pcre2_jit_compile.c",
            pcre2_dir ++ "/pcre2_maketables.c",
            pcre2_dir ++ "/pcre2_match.c",
            pcre2_dir ++ "/pcre2_match_data.c",
            pcre2_dir ++ "/pcre2_match_next.c",
            pcre2_dir ++ "/pcre2_newline.c",
            pcre2_dir ++ "/pcre2_ord2utf.c",
            pcre2_dir ++ "/pcre2_pattern_info.c",
            pcre2_dir ++ "/pcre2_script_run.c",
            pcre2_dir ++ "/pcre2_serialize.c",
            pcre2_dir ++ "/pcre2_string_utils.c",
            pcre2_dir ++ "/pcre2_study.c",
            pcre2_dir ++ "/pcre2_substitute.c",
            pcre2_dir ++ "/pcre2_substring.c",
            pcre2_dir ++ "/pcre2_tables.c",
            pcre2_dir ++ "/pcre2_ucd.c",
            pcre2_dir ++ "/pcre2_valid_utf.c",
            pcre2_dir ++ "/pcre2_xclass.c",
};

fn addPcre2(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path(pcre2_dir));
    lib.addCSourceFiles(.{ .files = &pcre2_files, .flags = &pcre2_base_flags });
}

// --- UBSan-trap fuzz variants (same sources as production, + UBSan) ---
fn addPcre2Fuzz(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path(pcre2_dir));
    lib.addCSourceFiles(.{ .files = &pcre2_files, .flags = ubsanFlags(b, &pcre2_base_flags) });
}

fn addUtf8procFuzz(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/utf8proc"));
    lib.addCSourceFiles(.{ .files = &.{"vendor/utf8proc/utf8proc.c"}, .flags = ubsanFlags(b, &.{"-DUTF8PROC_STATIC"}) });
}

fn addSqliteFuzz(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/sqlite"));
    lib.addCSourceFiles(.{ .files = &.{"vendor/sqlite/sqlite3.c"}, .flags = ubsanFlags(b, &.{ "-DSQLITE_THREADSAFE=1", "-DSQLITE_OMIT_LOAD_EXTENSION", "-DSQLITE_DQS=0" }) });
}

// The vendored C that reads lengths from outside data, for src/fuzz_media.zig (RADAR-USB2SHELL-01 (a)): production's
// sources with malloc, calloc, realloc and free renamed to the fence allocator (src/fuzz_fence.c) and the UB sanitizer
// trapping. libwebp and quirc shift by design, so there the sanitizer watches array bounds only.
fn addMediaFuzz(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    const fence = [_][]const u8{ "-Dmalloc=stz_fence_malloc", "-Dcalloc=stz_fence_calloc", "-Drealloc=stz_fence_realloc", "-Dfree=stz_fence_free" };
    const bounds = fence ++ [_][]const u8{ "-fno-sanitize=undefined", "-fsanitize=bounds", "-fsanitize-trap=bounds" };
    for ([_][]const u8{ "vendor/stb", "vendor/quirc", "vendor/libwebp", "vendor/zlib", "vendor/miniaudio", "vendor/harfbuzz", "vendor/nghttp2/lib/includes" }) |d| mod.addIncludePath(b.path(d));
    lib.addCSourceFiles(.{ .files = &.{"src/fuzz_fence.c"}, .flags = &.{} });
    lib.addCSourceFiles(.{ .files = &.{"vendor/stb/stz_stb_impl.c"}, .flags = std.mem.concat(b.allocator, []const u8, &.{ ubsanFlags(b, &fence), &reader_flags }) catch @panic("oom") });
    // production's own flags come after the sanitizer's: the last one named wins
    lib.addCSourceFiles(.{ .files = &.{"vendor/miniaudio/stz_miniaudio_dec_impl.c"}, .flags = std.mem.concat(b.allocator, []const u8, &.{ ubsanFlags(b, &fence), &reader_flags }) catch @panic("oom") });
    lib.addCSourceFiles(.{ .files = &.{"vendor/stb/stz_stb_write_impl.c"}, .flags = &.{"-fno-sanitize=undefined"} });
    lib.addCSourceFiles(.{ .files = &.{ "src/fuzz_quirc_shim.c", "vendor/quirc/identify.c", "vendor/quirc/quirc.c", "vendor/quirc/version_db.c" }, .flags = &bounds });
    lib.addCSourceFiles(.{ .files = &.{"vendor/harfbuzz/harfbuzz.cc"}, .flags = ubsanFlags(b, &(fence ++ [_][]const u8{ "-fno-exceptions", "-fno-rtti" })) });
    mod.addIncludePath(b.path("vendor/sheenbidi/Headers"));
    lib.addCSourceFiles(.{ .files = &.{"vendor/sheenbidi/Source/SheenBidi.c"}, .flags = ubsanFlags(b, &(fence ++ [_][]const u8{ "-DSB_CONFIG_UNITY", "-Ivendor/sheenbidi/Source" })) });
    mod.addIncludePath(b.path("vendor/sqlite"));
    // production's three switches; the page cache takes its blocks one by one, so the fence stands after each page
    lib.addCSourceFiles(.{ .files = &.{"vendor/sqlite/sqlite3.c"}, .flags = ubsanFlags(b, &(fence ++ [_][]const u8{ "-DSQLITE_THREADSAFE=1", "-DSQLITE_OMIT_LOAD_EXTENSION", "-DSQLITE_DQS=0", "-DSQLITE_DEFAULT_PCACHE_INITSZ=0" })) });
    lib.linkLibCpp();
    addCDir(lib, b, &.{ "vendor/libwebp/src/dec", "vendor/libwebp/src/dsp", "vendor/libwebp/src/utils" }, &bounds);
    addCDir(lib, b, &.{"vendor/zlib"}, ubsanFlags(b, &(fence ++ [_][]const u8{"-DHAVE_UNISTD_H=0"})));
    addCDir(lib, b, &.{"vendor/nghttp2/lib"}, std.mem.concat(b.allocator, []const u8, &.{ ubsanFlags(b, &fence), &ng_flags }) catch @panic("oom"));
}

fn addCDir(lib: *std.Build.Step.Compile, b: *std.Build, dirs: []const []const u8, flags: []const []const u8) void {
    var files: std.ArrayList([]const u8) = .{};
    for (dirs) |d| {
        var dir = std.fs.cwd().openDir(d, .{ .iterate = true }) catch |e| std.debug.panic("cannot open {s}: {s}", .{ d, @errorName(e) });
        defer dir.close();
        var it = dir.iterate();
        while (it.next() catch null) |entry| {
            if (entry.kind == .file and std.mem.endsWith(u8, entry.name, ".c")) files.append(b.allocator, b.fmt("{s}/{s}", .{ d, entry.name })) catch @panic("oom");
        }
    }
    lib.addCSourceFiles(.{ .files = files.items, .flags = b.allocator.dupe([]const u8, flags) catch @panic("oom") });
}

// Vendored libuv (Tier 2 reactor backbone) -- compiled from source like
// utf8proc / pcre2 / sqlite. File lists + defines + system libs mirror
// libuv's own CMakeLists.txt (v1.52.1).
fn addLibuv(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build, os_tag: std.Target.Os.Tag) void {
    const uv = "vendor/libuv";
    mod.addIncludePath(b.path(uv ++ "/include"));
    mod.addIncludePath(b.path(uv ++ "/src"));

    const common = [_][]const u8{
        uv ++ "/src/fs-poll.c",
        uv ++ "/src/idna.c",
        uv ++ "/src/inet.c",
        uv ++ "/src/random.c",
        uv ++ "/src/strscpy.c",
        uv ++ "/src/strtok.c",
        uv ++ "/src/thread-common.c",
        uv ++ "/src/threadpool.c",
        uv ++ "/src/timer.c",
        uv ++ "/src/uv-common.c",
        uv ++ "/src/uv-data-getter-setters.c",
        uv ++ "/src/version.c",
    };

    const win_sources = [_][]const u8{
        uv ++ "/src/win/async.c",        uv ++ "/src/win/core.c",
        uv ++ "/src/win/detect-wakeup.c", uv ++ "/src/win/dl.c",
        uv ++ "/src/win/error.c",        uv ++ "/src/win/fs.c",
        uv ++ "/src/win/fs-event.c",     uv ++ "/src/win/getaddrinfo.c",
        uv ++ "/src/win/getnameinfo.c",  uv ++ "/src/win/handle.c",
        uv ++ "/src/win/loop-watcher.c", uv ++ "/src/win/pipe.c",
        uv ++ "/src/win/poll.c",         uv ++ "/src/win/process.c",
        uv ++ "/src/win/process-stdio.c", uv ++ "/src/win/signal.c",
        uv ++ "/src/win/snprintf.c",     uv ++ "/src/win/stream.c",
        uv ++ "/src/win/tcp.c",          uv ++ "/src/win/thread.c",
        uv ++ "/src/win/tty.c",          uv ++ "/src/win/udp.c",
        uv ++ "/src/win/util.c",         uv ++ "/src/win/winapi.c",
        uv ++ "/src/win/winsock.c",
    };

    const unix_common = [_][]const u8{
        uv ++ "/src/unix/async.c",       uv ++ "/src/unix/core.c",
        uv ++ "/src/unix/dl.c",          uv ++ "/src/unix/fs.c",
        uv ++ "/src/unix/getaddrinfo.c", uv ++ "/src/unix/getnameinfo.c",
        uv ++ "/src/unix/loop-watcher.c", uv ++ "/src/unix/loop.c",
        uv ++ "/src/unix/pipe.c",        uv ++ "/src/unix/poll.c",
        uv ++ "/src/unix/process.c",     uv ++ "/src/unix/random-devurandom.c",
        uv ++ "/src/unix/signal.c",      uv ++ "/src/unix/stream.c",
        uv ++ "/src/unix/tcp.c",         uv ++ "/src/unix/thread.c",
        uv ++ "/src/unix/tty.c",         uv ++ "/src/unix/udp.c",
        uv ++ "/src/unix/proctitle.c",
    };
    const linux_sources = [_][]const u8{
        uv ++ "/src/unix/linux.c",
        uv ++ "/src/unix/procfs-exepath.c",
        uv ++ "/src/unix/random-getrandom.c",
        uv ++ "/src/unix/random-sysctl-linux.c",
    };
    const darwin_sources = [_][]const u8{
        uv ++ "/src/unix/bsd-ifaddrs.c",
        uv ++ "/src/unix/darwin.c",
        uv ++ "/src/unix/darwin-proctitle.c",
        uv ++ "/src/unix/fsevents.c",
        uv ++ "/src/unix/kqueue.c",
        uv ++ "/src/unix/random-getentropy.c",
    };

    const win_flags = [_][]const u8{ "-DWIN32_LEAN_AND_MEAN", "-D_WIN32_WINNT=0x0A00", "-D_CRT_DECLARE_NONSTDC_NAMES=0" };
    const linux_flags = [_][]const u8{ "-D_GNU_SOURCE", "-D_POSIX_C_SOURCE=200112", "-D_FILE_OFFSET_BITS=64", "-D_LARGEFILE_SOURCE" };
    const darwin_flags = [_][]const u8{ "-D_DARWIN_USE_64_BIT_INODE=1", "-D_DARWIN_UNLIMITED_SELECT=1" };

    const flags: []const []const u8 = switch (os_tag) {
        .windows => &win_flags,
        .macos => &darwin_flags,
        else => &linux_flags,
    };

    lib.addCSourceFiles(.{ .files = &common, .flags = flags });
    switch (os_tag) {
        .windows => {
            lib.addCSourceFiles(.{ .files = &win_sources, .flags = flags });
            const win_libs = [_][]const u8{ "psapi", "user32", "advapi32", "iphlpapi", "userenv", "ws2_32", "dbghelp", "ole32", "shell32" };
            for (win_libs) |l| lib.linkSystemLibrary(l);
        },
        .macos => {
            lib.addCSourceFiles(.{ .files = &unix_common, .flags = flags });
            lib.addCSourceFiles(.{ .files = &darwin_sources, .flags = flags });
            lib.linkFramework("CoreFoundation");
            lib.linkFramework("CoreServices");
        },
        else => {
            lib.addCSourceFiles(.{ .files = &unix_common, .flags = flags });
            lib.addCSourceFiles(.{ .files = &linux_sources, .flags = flags });
            lib.linkSystemLibrary("pthread");
            lib.linkSystemLibrary("dl");
            lib.linkSystemLibrary("rt");
        },
    }
}

// Vendored libcurl (Tier 2 HTTP stack -- HTTP/1.1+2, TLS, pooling, DNS).
// Compiled from source like our other C deps. On Windows, -DHAVE_CONFIG_H
// selects vendor/curl/lib/curl_config.h (Softanza-owned: curl 8.22 limits
// its own config-win32.h to MSVC IDE builds), giving a CMake-free build; TLS is native Schannel (no extra
// dependency). Sources are globbed from the 7 lib dirs at configure time
// so the list tracks the vendored tree. POSIX needs a generated
// curl_config.h (future work); Windows is the supported target today.
// nghttp2 reads a 32-bit number on Windows as `*p++ << 24`, a signed shift that loses its top bit's meaning on paper and
// keeps it in every compiler: clang defines it. The sanitizer did not, so a server's legal SETTINGS value of 0xFFFFFFFF
// ended the whole program (found by `zig build fuzz-media`, confirmed on a loopback server 2026-12-25;
// RADAR-USB2SHELL-01 (a)). Only that check is off; every other one of the sanitizer stays.
const ng_flags = [_][]const u8{ "-DNGHTTP2_STATICLIB", "-DBUILDING_NGHTTP2", "-fno-sanitize=shift-base" };

fn addLibcurl(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build, os_tag: std.Target.Os.Tag) void {
    const cu = "vendor/curl";
    mod.addIncludePath(b.path(cu ++ "/include"));
    mod.addIncludePath(b.path(cu ++ "/lib"));

    if (os_tag != .windows) {
        std.debug.panic("libcurl vendoring is currently Windows-only (POSIX needs a generated curl_config.h)", .{});
    }

    var files: std.ArrayList([]const u8) = .{};
    // lib/vdns: curl 8.22 moved its resolver code (hostip, doh, asyn-*)
    // there -- a folder missing from this list is sources silently not built
    const subdirs = [_][]const u8{ "lib", "lib/vauth", "lib/vtls", "lib/vquic", "lib/vssh", "lib/curlx", "lib/vdns" };
    for (subdirs) |sd| {
        const dirpath = b.fmt("{s}/{s}", .{ cu, sd });
        var dir = std.fs.cwd().openDir(dirpath, .{ .iterate = true }) catch |e|
            std.debug.panic("libcurl: cannot open {s}: {s}", .{ dirpath, @errorName(e) });
        defer dir.close();
        var it = dir.iterate();
        while (it.next() catch null) |entry| {
            if (entry.kind != .file) continue;
            if (!std.mem.endsWith(u8, entry.name, ".c")) continue;
            files.append(b.allocator, b.fmt("{s}/{s}", .{ dirpath, entry.name })) catch @panic("oom");
        }
    }

    // HTTP/2 via vendored nghttp2 (compiled below); tell curl to use it
    // and to treat nghttp2 symbols as static (not dllimport).
    const ng = "vendor/nghttp2";
    mod.addIncludePath(b.path(ng ++ "/lib/includes"));
    mod.addIncludePath(b.path(ng ++ "/lib"));

    // gzip/deflate auto-decompression via vendored zlib.
    const zl = "vendor/zlib";
    mod.addIncludePath(b.path(zl));

    const flags = [_][]const u8{
        "-DBUILDING_LIBCURL",
        "-DHAVE_CONFIG_H", // vendor/curl/lib/curl_config.h -- Softanza-owned, see its header
        "-DCURL_STATICLIB",
        "-DUSE_WINDOWS_SSPI",
        "-DUSE_SCHANNEL",
        "-DUSE_NGHTTP2",
        "-DNGHTTP2_STATICLIB",
        "-DCURL_HAVE_ZLIB", // curl 8.24 renamed HAVE_LIBZ; under the old name every gzip answer is refused
        // Trim to HTTP(S): drop protocols we don't ship (also avoids
        // pulling optional third-party deps).
        "-DCURL_DISABLE_LDAP",   "-DCURL_DISABLE_LDAPS",
        "-DCURL_DISABLE_DICT",   "-DCURL_DISABLE_FILE",
        "-DCURL_DISABLE_FTP",    "-DCURL_DISABLE_GOPHER",
        "-DCURL_DISABLE_IMAP",   "-DCURL_DISABLE_MQTT",
        "-DCURL_DISABLE_POP3",   "-DCURL_DISABLE_RTSP",
        "-DCURL_DISABLE_SMTP",
        "-DCURL_DISABLE_TELNET", "-DCURL_DISABLE_TFTP",
    };
    lib.addCSourceFiles(.{ .files = files.items, .flags = &flags });

    // Compile vendored nghttp2 (HTTP/2) into the same DLL. No config.h
    // needed (ssize_t comes from the MinGW headers zig cc uses).
    var ngfiles: std.ArrayList([]const u8) = .{};
    {
        const dirpath = ng ++ "/lib";
        var dir = std.fs.cwd().openDir(dirpath, .{ .iterate = true }) catch |e|
            std.debug.panic("nghttp2: cannot open {s}: {s}", .{ dirpath, @errorName(e) });
        defer dir.close();
        var it = dir.iterate();
        while (it.next() catch null) |entry| {
            if (entry.kind != .file) continue;
            if (!std.mem.endsWith(u8, entry.name, ".c")) continue;
            ngfiles.append(b.allocator, b.fmt("{s}/{s}", .{ dirpath, entry.name })) catch @panic("oom");
        }
    }
    lib.addCSourceFiles(.{ .files = ngfiles.items, .flags = &ng_flags });

    // Compile vendored zlib (flat .c list; zconf.h is committed -- no gen).
    var zfiles: std.ArrayList([]const u8) = .{};
    {
        var dir = std.fs.cwd().openDir(zl, .{ .iterate = true }) catch |e|
            std.debug.panic("zlib: cannot open {s}: {s}", .{ zl, @errorName(e) });
        defer dir.close();
        var it = dir.iterate();
        while (it.next() catch null) |entry| {
            if (entry.kind != .file) continue;
            if (!std.mem.endsWith(u8, entry.name, ".c")) continue;
            zfiles.append(b.allocator, b.fmt("{s}/{s}", .{ zl, entry.name })) catch @panic("oom");
        }
    }
    const zl_flags = [_][]const u8{"-DHAVE_UNISTD_H=0"};
    lib.addCSourceFiles(.{ .files = zfiles.items, .flags = &zl_flags });

    const win_libs = [_][]const u8{ "ws2_32", "crypt32", "secur32", "advapi32", "bcrypt", "normaliz" };
    for (win_libs) |l| lib.linkSystemLibrary(l);
}

// Vendored zlib compiled straight into the DLL (the curl path already does
// this inside addLibcurl; this is the standalone flag for domains that want
// zlib alone -- GR1's PNG encoder in stz_gpu).
fn addZlib(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    const zl = "vendor/zlib";
    mod.addIncludePath(b.path(zl));
    var zfiles: std.ArrayList([]const u8) = .{};
    {
        var dir = std.fs.cwd().openDir(zl, .{ .iterate = true }) catch |e|
            std.debug.panic("zlib: cannot open {s}: {s}", .{ zl, @errorName(e) });
        defer dir.close();
        var it = dir.iterate();
        while (it.next() catch null) |entry| {
            if (entry.kind != .file) continue;
            if (!std.mem.endsWith(u8, entry.name, ".c")) continue;
            zfiles.append(b.allocator, b.fmt("{s}/{s}", .{ zl, entry.name })) catch @panic("oom");
        }
    }
    const zl_flags = [_][]const u8{"-DHAVE_UNISTD_H=0"};
    lib.addCSourceFiles(.{ .files = zfiles.items, .flags = &zl_flags });
}

// WHAT THE SANITIZER DOES IN A READER OF OUTSIDE FILES (stb_image, miniaudio). By default the C of this build stops the
// WHOLE PROGRAM on any undefined arithmetic, and these two have plenty that is harmless: a sum that wraps before it is
// clamped, a colour below zero turned into a byte. One such picture or sound ended the program that opened it, on the
// shared engine too (`zig build fuzz-media`; RADAR-USB2SHELL-01 (a), 2026-12-25). So here signed arithmetic wraps, and
// what stops the program is what touches memory: an index outside its array.
const reader_flags = [_][]const u8{ "-fwrapv", "-fno-sanitize=undefined", "-fsanitize=bounds", "-fsanitize-trap=bounds" };

// Vendored stb single-file libraries; stz_stb_impl.c is the ONE translation
// unit owning the implementations (see vendor/stb/VERSION).
fn addStb(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/stb"));
    lib.addCSourceFiles(.{ .files = &.{"vendor/stb/stz_stb_impl.c"}, .flags = &reader_flags });
    // stb_image_write (IM1): its JPEG encoder shifts negative ints, so no UB sanitizer here
    lib.addCSourceFiles(.{ .files = &.{"vendor/stb/stz_stb_write_impl.c"}, .flags = &.{"-fno-sanitize=undefined"} });
}

// quirc, the QR reader (IM9c of SOFTANZA_IMAGE_INTELLIGENCE.md): its four translation units, listed. Not one file is
// edited. -fno-sanitize=undefined as for libwebp: its fixed-point geometry shifts and converts by design.
fn addQuirc(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/quirc"));
    lib.addCSourceFiles(.{
        .files = &.{ "vendor/quirc/decode.c", "vendor/quirc/identify.c", "vendor/quirc/quirc.c", "vendor/quirc/version_db.c", "src/quirc_full.c" },
        .flags = &.{"-fno-sanitize=undefined"},
    });
}

// Kissat, the SAT solver (stzlib-logic R3; vendor/kissat/VERSION.txt): every src/*.c but the command-line program
// (main.c, application.c, handle.c), unedited. -DNDEBUG -DQUIET -DNPROOFS: no assertions, no messages, no proof
// files. The one header the upstream build generates, build.h, is src/kissat_build/build.h (five lines). Without the
// UB sanitizer: Kissat packs bits and indexes by design, as its own release build does. -mno-ms-bitfields: on
// Windows the compiler lays out bit-fields of mixed types the Microsoft way, which makes Kissat's packed watch 8
// bytes where it is 4 (its own assertion, inline.h:79), and the release build then corrupts memory; GCC's layout is
// Kissat's. No structure with bit-fields crosses kissat.h, so the flag changes nothing the engine sees. -DQUIET is
// what lets resources.c compile on Windows (it reads getrusage only to print statistics).
fn addKissat(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/kissat/src"));
    mod.addIncludePath(b.path("src/kissat_build"));
    var files: std.ArrayListUnmanaged([]const u8) = .{};
    var dir = std.fs.cwd().openDir(b.pathFromRoot("vendor/kissat/src"), .{ .iterate = true }) catch @panic("vendor/kissat/src");
    defer dir.close();
    var it = dir.iterate();
    while (it.next() catch null) |e| {
        if (e.kind != .file or !std.mem.endsWith(u8, e.name, ".c")) continue;
        if (std.mem.eql(u8, e.name, "main.c") or std.mem.eql(u8, e.name, "application.c") or std.mem.eql(u8, e.name, "handle.c")) continue;
        files.append(b.allocator, b.fmt("vendor/kissat/src/{s}", .{e.name})) catch @panic("oom");
    }
    std.mem.sort([]const u8, files.items, {}, struct {
        fn lt(_: void, x: []const u8, y: []const u8) bool {
            return std.mem.order(u8, x, y) == .lt;
        }
    }.lt);
    lib.addCSourceFiles(.{
        .files = files.items,
        .flags = &.{ "-DNDEBUG", "-DQUIET", "-DNPROOFS", "-mno-ms-bitfields", "-fno-sanitize=undefined", "-std=gnu11" },
    });
}

// clingo 5.8.3 (stzlib-logic R6; vendor/clingo/VERSION.txt): libclingo, libgringo, clasp with libpotassco, libreify,
// and the header-only libraries gringo reads, unedited. The two headers clingo's CMake generates are
// src/clingo_build/clasp/config.h and src/clingo_build/input/clingopath.hh, written from clingo's own templates by
// substitution (no threads; no search path). C++17 with three of libc++'s C++17 removals kept on request
// (unary_function, the binders and random_shuffle), which clasp still uses. parallel_solve.cpp is left out: it is
// built only with threads. -w: the warnings are clingo's, and none is an error.
fn addClingo(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    const v = "vendor/clingo/";
    const incs = [_][]const u8{
        "src/clingo_build",       v ++ "clasp/libpotassco",                 v ++ "clasp",                           v ++ "libgringo",
        v ++ "libgringo/src",     v ++ "libgringo/gen/src",                 v ++ "libclingo",                       v ++ "libreify",
        v ++ "third_party/hopscotch-map/include", v ++ "third_party/ordered-map/include", v ++ "third_party/sparse-map/include",
        v ++ "third_party/variant/include",       v ++ "third_party/optional/include",    v ++ "third_party/wide-integer",
    };
    for (incs) |i| mod.addIncludePath(b.path(i));
    var files: std.ArrayListUnmanaged([]const u8) = .{};
    const roots = [_][]const u8{ v ++ "clasp/libpotassco/src", v ++ "clasp/src", v ++ "libgringo/src", v ++ "libgringo/gen/src", v ++ "libclingo/src", v ++ "libreify/src" };
    for (roots) |root| {
        var dir = std.fs.cwd().openDir(b.pathFromRoot(root), .{ .iterate = true }) catch @panic(root);
        defer dir.close();
        var walker = dir.walk(b.allocator) catch @panic("oom");
        defer walker.deinit();
        while (walker.next() catch null) |e| {
            if (e.kind != .file) continue;
            if (!std.mem.endsWith(u8, e.basename, ".cc") and !std.mem.endsWith(u8, e.basename, ".cpp")) continue;
            if (std.mem.eql(u8, e.basename, "parallel_solve.cpp")) continue;
            const rel = std.mem.replaceOwned(u8, b.allocator, e.path, "\\", "/") catch @panic("oom");
            files.append(b.allocator, b.fmt("{s}/{s}", .{ root, rel })) catch @panic("oom");
        }
    }
    std.mem.sort([]const u8, files.items, {}, struct {
        fn lt(_: void, x: []const u8, y: []const u8) bool {
            return std.mem.order(u8, x, y) == .lt;
        }
    }.lt);
    lib.addCSourceFiles(.{
        .files = files.items,
        .flags = &.{ "-std=c++17", "-DNDEBUG", "-DCLINGO_NO_VISIBILITY", "-DCLINGO_MAP_TYPE=0", "-DCLASP_HAS_THREADS=0", "-D_LIBCPP_ENABLE_CXX17_REMOVED_UNARY_BINARY_FUNCTION", "-D_LIBCPP_ENABLE_CXX17_REMOVED_BINDERS", "-D_LIBCPP_ENABLE_CXX17_REMOVED_RANDOM_SHUFFLE", "-fno-sanitize=undefined", "-w" },
    });
    lib.linkLibCpp();
}

// Z3 5.3.3 (stzlib-logic R8; vendor/z3/VERSION.txt): every .cpp under vendor/z3/src, which holds the library only (the
// shell, the tests and the language bindings are not vendored), and the two sources Z3's update_api.py generates, in
// src/z3_build with the three generated headers. Built with -Os: the Principal took Z3 in at its size-built figure,
// 31.9 MB (LOGIC-Z3-SIZE-01 (b)); clang reads the last -O it is given, and these flags come after Zig's own. The
// definitions are those of Z3's own CMake release build on Windows. -w: Z3's warnings. dbghelp: Z3's debug.cpp.
fn addZ3(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    const v = "vendor/z3/src";
    mod.addIncludePath(b.path(v));
    mod.addIncludePath(b.path("src/z3_build"));
    mod.addIncludePath(b.path("src/z3_build/api"));
    var files: std.ArrayListUnmanaged([]const u8) = .{};
    var dir = std.fs.cwd().openDir(b.pathFromRoot(v), .{ .iterate = true }) catch @panic(v);
    defer dir.close();
    var walker = dir.walk(b.allocator) catch @panic("oom");
    defer walker.deinit();
    while (walker.next() catch null) |e| {
        if (e.kind != .file or !std.mem.endsWith(u8, e.basename, ".cpp")) continue;
        const rel = std.mem.replaceOwned(u8, b.allocator, e.path, "\\", "/") catch @panic("oom");
        files.append(b.allocator, b.fmt("{s}/{s}", .{ v, rel })) catch @panic("oom");
    }
    files.append(b.allocator, "src/z3_build/api/api_commands.cpp") catch @panic("oom");
    files.append(b.allocator, "src/z3_build/api/api_log_macros.cpp") catch @panic("oom");
    std.mem.sort([]const u8, files.items, {}, struct {
        fn f(_: void, x: []const u8, y: []const u8) bool {
            return std.mem.order(u8, x, y) == .lt;
        }
    }.f);
    lib.addCSourceFiles(.{ .files = files.items, .flags = &.{ "-std=c++20", "-Os", "-DNDEBUG", "-D_MP_INTERNAL", "-D_EXTERNAL_RELEASE", "-D_WINDOWS", "-D_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR", "-fno-sanitize=undefined", "-w" } });
    lib.linkLibCpp();
    lib.linkSystemLibrary("dbghelp");
}

// HiGHS 1.16.0 (stzlib-logic R7; vendor/highs/VERSION.txt): every source under vendor/highs/highs (HiGHS's own
// lists: the simplex, MIP, IPX, basiclu, PDLP and HIPO's C++, all MIT) and the extras API linked statically without
// HIPO, so HiGHS offers no extras and loads no library (HIGHS_SHARED_EXTRAS_LIBRARY is off in the generated
// src/highs_build/HConfig.h, 22 lines from HiGHS's template). METIS (Apache-2.0) is not vendored. C11 and C++17;
// HIGHS_EXTRAS_VERSION is the definition HiGHS's own extern/CMakeLists.txt gives the extras API. -w: HiGHS's warnings.
fn addHighs(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    const v = "vendor/highs/";
    mod.addIncludePath(b.path("src/highs_build"));
    mod.addIncludePath(b.path(v ++ "extern"));
    const subs = [_][]const u8{ "", "interfaces", "io", "io/filereader", "ipm", "ipm/ipx", "ipm/basiclu", "lp_data", "mip", "model", "parallel", "pdlp", "pdlp/cupdlp", "pdlp/hipdlp", "presolve", "qpsolver", "simplex", "util" };
    for (subs) |sd| mod.addIncludePath(b.path(b.fmt("{s}highs/{s}", .{ v, sd })));
    var cfiles: std.ArrayListUnmanaged([]const u8) = .{};
    var cxxfiles: std.ArrayListUnmanaged([]const u8) = .{};
    const roots = [_][]const u8{ v ++ "highs", v ++ "extern" };
    for (roots) |root| {
        var dir = std.fs.cwd().openDir(b.pathFromRoot(root), .{ .iterate = true }) catch @panic(root);
        defer dir.close();
        var walker = dir.walk(b.allocator) catch @panic("oom");
        defer walker.deinit();
        while (walker.next() catch null) |e| {
            if (e.kind != .file) continue;
            const rel = std.mem.replaceOwned(u8, b.allocator, e.path, "\\", "/") catch @panic("oom");
            const path = b.fmt("{s}/{s}", .{ root, rel });
            if (std.mem.endsWith(u8, e.basename, ".c")) {
                cfiles.append(b.allocator, path) catch @panic("oom");
            } else if (std.mem.endsWith(u8, e.basename, ".cc") or std.mem.endsWith(u8, e.basename, ".cpp")) {
                cxxfiles.append(b.allocator, path) catch @panic("oom");
            }
        }
    }
    const lt = struct {
        fn f(_: void, x: []const u8, y: []const u8) bool {
            return std.mem.order(u8, x, y) == .lt;
        }
    }.f;
    std.mem.sort([]const u8, cfiles.items, {}, lt);
    std.mem.sort([]const u8, cxxfiles.items, {}, lt);
    lib.addCSourceFiles(.{ .files = cfiles.items, .flags = &.{ "-std=c11", "-DNDEBUG", "-fno-sanitize=undefined", "-w" } });
    lib.addCSourceFiles(.{ .files = cxxfiles.items, .flags = &.{ "-std=c++17", "-DNDEBUG", "-DHIGHS_EXTRAS_VERSION=\"1.16.0\"", "-fno-sanitize=undefined", "-w" } });
    lib.linkLibCpp();
}

// libwebp, DECODER ONLY (IM9b of SOFTANZA_IMAGE_INTELLIGENCE.md): src/dec, src/dsp and src/utils of vendor/libwebp,
// listed from their folders (the zlib pattern). There is no config header, so no threads (WEBP_USE_THREAD is
// undefined) and every SIMD variant is chosen by the compiler's own target macros and, at run time, by libwebp's CPU
// probe; the encoder, the muxers and the mips/msa variants are not vendored (vendor/libwebp/VERSION.txt says which
// files). -fno-sanitize=undefined: libwebp's bit readers shift by design, as stb's JPEG writer does.
fn addWebp(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/libwebp"));
    var wfiles: std.ArrayList([]const u8) = .{};
    const dirs = [_][]const u8{ "vendor/libwebp/src/dec", "vendor/libwebp/src/dsp", "vendor/libwebp/src/utils" };
    for (dirs) |wd| {
        var dir = std.fs.cwd().openDir(wd, .{ .iterate = true }) catch |e|
            std.debug.panic("libwebp: cannot open {s}: {s}", .{ wd, @errorName(e) });
        defer dir.close();
        var it = dir.iterate();
        while (it.next() catch null) |entry| {
            if (entry.kind != .file) continue;
            if (!std.mem.endsWith(u8, entry.name, ".c")) continue;
            wfiles.append(b.allocator, b.fmt("{s}/{s}", .{ wd, entry.name })) catch @panic("oom");
        }
    }
    lib.addCSourceFiles(.{ .files = wfiles.items, .flags = &.{"-fno-sanitize=undefined"} });
}

// The GR2 text pipeline's two vendored stages: SheenBidi (UAX#9 reorder,
// pure C unity build) + HarfBuzz (OpenType shaping, ONE C++ TU -- the
// amalgamation, compiled by zig c++ with no cmake/SDK/config; see
// vendor/harfbuzz/VERSION). stb_truetype (the raster stage) rides needs_stb.
fn addTextShape(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/sheenbidi/Headers"));
    lib.addCSourceFiles(.{
        .files = &.{"vendor/sheenbidi/Source/SheenBidi.c"},
        .flags = &.{ "-DSB_CONFIG_UNITY", "-Ivendor/sheenbidi/Source" },
    });
    mod.addIncludePath(b.path("vendor/harfbuzz"));
    lib.addCSourceFiles(.{
        .files = &.{"vendor/harfbuzz/harfbuzz.cc"},
        .flags = &.{ "-fno-exceptions", "-fno-rtti" },
    });
    lib.linkLibCpp();
}

// RmlUi, from its own directory listing. NO cmake -- the harfbuzz pattern,
// at 183 translation units instead of one.
//
// Two flags are NOT optional and both were paid for in G0's build errors:
//   -DRMLUI_STATIC_LIB  else RMLUICORE_API is __declspec(dllimport) and
//                       every non-inline definition is an error (22 of them)
//   exceptions + RTTI   left ON, unlike every other C++ vendor here.
//                       itlib/flat_map throws; Traits.h calls typeid(T).
//                       -fno-rtti alone produces 391 errors.
// -w because RmlUi's own dllimport/dllexport annotations warn loudly under
// clang when built statically, and they are not our warnings to fix.
fn addRmlUi(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/rmlui/Include"));
    var files: std.ArrayList([]const u8) = .{};
    const dirs = [_][]const u8{
        "vendor/rmlui/Source/Core",
        "vendor/rmlui/Source/Core/Elements",
        "vendor/rmlui/Source/Core/Layout",
    };
    for (dirs) |dirpath| {
        var dir = std.fs.cwd().openDir(dirpath, .{ .iterate = true }) catch |e|
            std.debug.panic("rmlui: cannot open {s}: {s}", .{ dirpath, @errorName(e) });
        defer dir.close();
        var it = dir.iterate();
        while (it.next() catch null) |entry| {
            if (entry.kind != .file) continue;
            if (!std.mem.endsWith(u8, entry.name, ".cpp")) continue;
            files.append(b.allocator, b.fmt("{s}/{s}", .{ dirpath, entry.name })) catch @panic("oom");
        }
    }
    // the house's own C ABI over it -- see src/stz_rmlui.cpp
    files.append(b.allocator, "src/stz_rmlui.cpp") catch @panic("oom");
    lib.addCSourceFiles(.{
        .files = files.items,
        .flags = &.{ "-std=c++14", "-DRMLUI_STATIC_LIB", "-DNDEBUG", "-w" },
        .language = .cpp,
    });
    lib.linkLibCpp();
}

// GLFW, from per-platform source lists (the libuv pattern). NO cmake.
//
// This is the ONLY vendored dependency that cannot cross-compile from a
// Windows box: Zig bundles libc, not X11 or Cocoa, and Apple's frameworks
// are not redistributable. Measured before deciding -- see
// vendor/glfw/VERSION.txt. That is precisely why the window tier is its
// own DLL: linking this into stz_gpu.dll would have cost the GPU plane
// its cross-compilability, which is already guarded.
fn addGlfw(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build, os: std.Target.Os.Tag) void {
    const g = "vendor/glfw";
    mod.addIncludePath(b.path(g ++ "/include"));
    mod.addIncludePath(b.path(g ++ "/src"));

    // platform-independent core, plus the null backend GLFW always wants
    const common = [_][]const u8{
        g ++ "/src/context.c",  g ++ "/src/init.c",        g ++ "/src/input.c",
        g ++ "/src/monitor.c",  g ++ "/src/platform.c",    g ++ "/src/vulkan.c",
        g ++ "/src/window.c",   g ++ "/src/egl_context.c", g ++ "/src/osmesa_context.c",
        g ++ "/src/null_init.c", g ++ "/src/null_monitor.c", g ++ "/src/null_window.c",
        g ++ "/src/null_joystick.c",
    };
    var files: std.ArrayList([]const u8) = .{};
    files.appendSlice(b.allocator, &common) catch @panic("oom");

    var flags: std.ArrayList([]const u8) = .{};
    switch (os) {
        .windows => {
            files.appendSlice(b.allocator, &[_][]const u8{
                g ++ "/src/win32_init.c",   g ++ "/src/win32_joystick.c",
                g ++ "/src/win32_module.c", g ++ "/src/win32_monitor.c",
                g ++ "/src/win32_thread.c", g ++ "/src/win32_time.c",
                g ++ "/src/win32_window.c", g ++ "/src/wgl_context.c",
            }) catch @panic("oom");
            flags.append(b.allocator, "-D_GLFW_WIN32") catch @panic("oom");
            for ([_][]const u8{ "gdi32", "user32", "shell32" }) |l| lib.linkSystemLibrary(l);
        },
        .linux => {
            files.appendSlice(b.allocator, &[_][]const u8{
                g ++ "/src/x11_init.c",     g ++ "/src/x11_monitor.c",
                g ++ "/src/x11_window.c",   g ++ "/src/xkb_unicode.c",
                g ++ "/src/posix_module.c", g ++ "/src/posix_time.c",
                g ++ "/src/posix_thread.c", g ++ "/src/posix_poll.c",
                g ++ "/src/linux_joystick.c", g ++ "/src/glx_context.c",
            }) catch @panic("oom");
            flags.append(b.allocator, "-D_GLFW_X11") catch @panic("oom");
            for ([_][]const u8{ "X11", "Xrandr", "Xi", "Xcursor", "Xinerama" }) |l| lib.linkSystemLibrary(l);
        },
        .macos => {
            files.appendSlice(b.allocator, &[_][]const u8{
                g ++ "/src/cocoa_init.m",   g ++ "/src/cocoa_joystick.m",
                g ++ "/src/cocoa_monitor.m", g ++ "/src/cocoa_window.m",
                g ++ "/src/cocoa_time.c",   g ++ "/src/nsgl_context.m",
                g ++ "/src/posix_module.c", g ++ "/src/posix_thread.c",
                g ++ "/src/posix_poll.c",
            }) catch @panic("oom");
            flags.append(b.allocator, "-D_GLFW_COCOA") catch @panic("oom");
            for ([_][]const u8{ "Cocoa", "IOKit", "CoreFoundation" }) |fw| lib.linkFramework(fw);
        },
        else => {
            // no backend for this OS: the null platform still compiles, and
            // the DLL answers "no window" rather than failing to build
            flags.append(b.allocator, "-D_GLFW_NULL") catch @panic("oom");
        },
    }
    lib.addCSourceFiles(.{ .files = files.items, .flags = flags.items });
}

// miniaudio, ONE header compiled as ONE translation unit -- the stb pattern,
// and measured before it was relied on (SN0 kill criterion #2, results in
// vendor/miniaudio/VERSION.txt). No cmake, no SDK.
//
// TWO functions rather than one flag, because there are two DLLs and the
// difference between them IS MA_NO_DEVICE_IO. Keeping the define in the
// vendored .c files rather than here means the compiler -- not a build-flag
// comment -- is what stops device code reaching the portable DLL.
fn addMiniaudioDecode(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/miniaudio"));
    lib.addCSourceFiles(.{ .files = &.{"vendor/miniaudio/stz_miniaudio_dec_impl.c"}, .flags = &reader_flags });
}

fn addMiniaudioDevice(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build, os_tag: std.Target.Os.Tag) void {
    mod.addIncludePath(b.path("vendor/miniaudio"));
    lib.addCSourceFiles(.{ .files = &.{"vendor/miniaudio/stz_miniaudio_impl.c"}, .flags = &reader_flags });
    switch (os_tag) {
        // WASAPI/DirectSound/WinMM reach these through COM and the multimedia
        // timer; miniaudio LoadLibrary's the rest itself.
        .windows => for ([_][]const u8{ "ole32", "user32", "advapi32" }) |l| lib.linkSystemLibrary(l),
        // Nothing to link on Linux: ALSA/PulseAudio/JACK are dlopen'd at
        // RUNTIME by miniaudio, which is exactly why this DLL cross-compiles
        // there and stz_window.dll does not.
        .linux => for ([_][]const u8{ "pthread", "dl", "m" }) |l| lib.linkSystemLibrary(l),
        .macos => for ([_][]const u8{ "CoreAudio", "CoreFoundation", "AudioToolbox" }) |fw| lib.linkFramework(fw),
        else => {},
    }
}

fn addRing(b: *std.Build, mod: *std.Build.Module, lib: *std.Build.Step.Compile, ring_dir: []const u8) void {
    mod.addIncludePath(.{ .cwd_relative = b.fmt("{s}/language/include", .{ring_dir}) });
    lib.addLibraryPath(.{ .cwd_relative = b.fmt("{s}/lib", .{ring_dir}) });
    lib.linkSystemLibrary("ring");
}

// A Ring install is identified by the presence of its public header.
fn ringHasHeaders(b: *std.Build, dir: []const u8) bool {
    const probe = b.fmt("{s}/language/include/state.h", .{dir});
    std.fs.cwd().access(probe, .{}) catch return false;
    return true;
}

// Locate the `ring` executable on PATH and return its install dir (the parent
// of the bin/ directory, or the bin dir itself if headers live alongside).
fn findRingViaPath(b: *std.Build) ?[]const u8 {
    const exe = if (builtin.os.tag == .windows) "ring.exe" else "ring";
    const sep: u8 = if (builtin.os.tag == .windows) ';' else ':';
    const path = std.process.getEnvVarOwned(b.allocator, "PATH") catch return null;
    var it = std.mem.splitScalar(u8, path, sep);
    while (it.next()) |entry| {
        if (entry.len == 0) continue;
        const exe_path = b.fmt("{s}/{s}", .{ entry, exe });
        std.fs.cwd().access(exe_path, .{}) catch continue;
        if (std.fs.path.dirname(entry)) |parent| {
            if (ringHasHeaders(b, parent)) return parent;
        }
        if (ringHasHeaders(b, entry)) return entry;
    }
    return null;
}

// Scan common install roots for a ring<NNN> dir (newest with valid headers).
fn scanRootsForRing(b: *std.Build) ?[]const u8 {
    const home = std.process.getEnvVarOwned(b.allocator, if (builtin.os.tag == .windows) "USERPROFILE" else "HOME") catch null;
    const win_roots = [_][]const u8{ "C:/", "D:/", "E:/" };
    const nix_roots = [_][]const u8{ "/usr/local", "/opt", "/usr" };
    const roots: []const []const u8 = if (builtin.os.tag == .windows) &win_roots else &nix_roots;
    var best: ?[]const u8 = null;
    var best_n: u32 = 0;
    var root_i: usize = 0;
    const total = roots.len + @as(usize, if (home != null) 1 else 0);
    while (root_i < total) : (root_i += 1) {
        const root = if (root_i < roots.len) roots[root_i] else home.?;
        var dir = std.fs.cwd().openDir(root, .{ .iterate = true }) catch continue;
        defer dir.close();
        var it = dir.iterate();
        while (it.next() catch null) |entry| {
            if (entry.kind != .directory) continue;
            if (entry.name.len < 5 or !std.ascii.startsWithIgnoreCase(entry.name, "ring")) continue;
            const n = std.fmt.parseInt(u32, entry.name[4..], 10) catch continue;
            const cand = b.fmt("{s}/{s}", .{ root, entry.name });
            if (n > best_n and ringHasHeaders(b, cand)) {
                best_n = n;
                best = cand;
            }
        }
    }
    return best;
}

// Discover the Ring install without hardcoding a path, so any user's setup
// works. Priority: env vars (RING_HOME/RING_PATH/RING) -> `ring` on PATH ->
// scan common roots. Override anytime with `zig build -Dring=PATH`.
fn discoverRingDir(b: *std.Build) ?[]const u8 {
    const env_names = [_][]const u8{ "RING_HOME", "RING_PATH", "RING" };
    for (env_names) |name| {
        if (std.process.getEnvVarOwned(b.allocator, name)) |val| {
            if (ringHasHeaders(b, val)) return val;
        } else |_| {}
    }
    if (findRingViaPath(b)) |d| return d;
    if (scanRootsForRing(b)) |d| return d;
    // The older runtime is retired and its install removed from this machine (PRINCIPAL-NORING-01, 2026-11-29). With none
    // found, the build goes on: every step that links nothing of it (the Testoor runner, the tests of the Zig modules)
    // builds, and a library that would link it fails at its own link, by its name. Haro's engine is built by Haro's
    // engine/build_engine.py, which searches for no installation at all.
    std.debug.print("[softanza] no installation of the older runtime found: building the steps that need none\n", .{});
    return "_no_older_runtime";
}

// Read RING_VERSION_MINOR from <ring_dir>/language/include/state.h so the
// engine can match the Ring ABI (the internal List struct layout changed in
// 1.27). Defaults to 27 if the header can't be read/parsed.
fn readRingMinor(b: *std.Build, ring_dir: []const u8) u32 {
    const path = b.fmt("{s}/language/include/state.h", .{ring_dir});
    const data = std.fs.cwd().readFileAlloc(b.allocator, path, 1 << 20) catch return 27;
    const needle = "RING_VERSION_MINOR";
    const at = std.mem.indexOf(u8, data, needle) orelse return 27;
    var i = at + needle.len;
    while (i < data.len and (data[i] == ' ' or data[i] == '\t')) : (i += 1) {}
    var n: u32 = 0;
    var found = false;
    while (i < data.len and data[i] >= '0' and data[i] <= '9') : (i += 1) {
        n = n * 10 + (data[i] - '0');
        found = true;
    }
    return if (found) n else 27;
}

fn addSqlite(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/sqlite"));
    lib.addCSourceFiles(.{
        .files = &.{"vendor/sqlite/sqlite3.c"},
        .flags = &.{
            "-DSQLITE_THREADSAFE=1",
            "-DSQLITE_OMIT_LOAD_EXTENSION",
            "-DSQLITE_DQS=0",
        },
    });
}

// tree-sitter: the language-agnostic runtime (one amalgamated TU, lib.c) +
// per-language grammars (parser.c + external scanner.c). Compiles as plain
// C via Zig, no external runtime. Add a language by dropping its grammar
// under vendor/tree-sitter/<lang>/ and listing its two C files here.
fn addTreeSitter(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build) void {
    mod.addIncludePath(b.path("vendor/tree-sitter/runtime/include"));
    mod.addIncludePath(b.path("vendor/tree-sitter/runtime/src"));
    mod.addIncludePath(b.path("vendor/tree-sitter/python"));
    mod.addIncludePath(b.path("vendor/tree-sitter/javascript"));
    lib.addCSourceFiles(.{
        .files = &.{
            "vendor/tree-sitter/runtime/src/lib.c",
            "vendor/tree-sitter/python/parser.c",
            "vendor/tree-sitter/python/scanner.c",
            "vendor/tree-sitter/javascript/parser.c",
            "vendor/tree-sitter/javascript/scanner.c",
        },
        // UBSan OFF for this one vendored library, unlike pcre2 / utf8proc /
        // sqlite above which opt IN to trap mode.
        //
        // Once the default optimize mode became ReleaseSafe, Zig's implicit C
        // sanitiser started trapping here: ANY tree-sitter parse -- `class A {}`
        // is enough -- died with SIGILL and no message (a bare ud2, which is what
        // trap mode emits, as against a Zig safety panic which prints). Debug and
        // ReleaseFast were both fine, which is what identified it as a sanitiser
        // trap rather than a miscompile.
        //
        // These parser.c files are MACHINE-GENERATED by tree-sitter's codegen and
        // are not ours to correct; the runtime does deliberate unaligned and
        // type-punned access for its packed parse tables. Turning the check off
        // for vendored code we do not own is the narrow fix -- OUR Zig keeps every
        // safety check ReleaseSafe gives it, which is the point of choosing it.
        .flags = &.{ "-std=c11", "-fno-sanitize=undefined" },
    });
}

// Vendored mbedTLS (Tier 2 TLS backbone -- server-side TLS termination for
// wire mTLS between nodes). Self-contained C (crypto + TLS + x509 in
// library/*.c); the default include/mbedtls/mbedtls_config.h is auto-picked
// (no MBEDTLS_CONFIG_FILE), enabling TLS 1.2/1.3 + x509 + PEM + EC/RSA. On
// Windows the entropy source uses the CryptoAPI (advapi32) + bcrypt.
fn addMbedtls(mod: *std.Build.Module, lib: *std.Build.Step.Compile, b: *std.Build, os_tag: std.Target.Os.Tag, ubsan: bool) void {
    const mt = "vendor/mbedtls";
    mod.addIncludePath(b.path(mt ++ "/include"));
    var files: std.ArrayList([]const u8) = .{};
    const dirpath = mt ++ "/library";
    var dir = std.fs.cwd().openDir(dirpath, .{ .iterate = true }) catch |e|
        std.debug.panic("mbedtls: cannot open {s}: {s}", .{ dirpath, @errorName(e) });
    defer dir.close();
    var it = dir.iterate();
    while (it.next() catch null) |entry| {
        if (entry.kind != .file) continue;
        if (!std.mem.endsWith(u8, entry.name, ".c")) continue;
        files.append(b.allocator, b.fmt("{s}/{s}", .{ dirpath, entry.name })) catch @panic("oom");
    }
    // UBSan (trap mode) for the fuzz harnesses: any undefined behavior in the
    // C TLS parser (signed overflow, misaligned access, bad shift, null deref)
    // becomes an illegal-instruction trap -> the fuzzer crashes + the step
    // fails. Trap mode needs no ubsan runtime, so it works in any binary.
    var cflags: std.ArrayList([]const u8) = .{};
    if (ubsan) {
        cflags.append(b.allocator, "-fsanitize=undefined") catch @panic("oom");
        cflags.append(b.allocator, "-fsanitize-trap=undefined") catch @panic("oom");
    }
    lib.addCSourceFiles(.{ .files = files.items, .flags = cflags.items });
    if (os_tag == .windows) {
        for ([_][]const u8{ "bcrypt", "advapi32", "crypt32", "ws2_32" }) |l| lib.linkSystemLibrary(l);
    }
}

pub fn build(b: *std.Build) void {
    const target = b.standardTargetOptions(.{});

    // THE DEFAULT IS ReleaseSafe, NOT Debug.
    //
    // `standardOptimizeOption(.{})` defaults to Debug, and every documented build
    // command in this repo is a bare `zig build` -- so every DLL the library has
    // ever loaded was compiled UNOPTIMISED. The DLLs are not tracked in git, so
    // this was true for every developer and every deploy, not just one machine.
    //
    // Measured on 2M engine-resident f64s, twenty passes each:
    //
    //                    Debug     ReleaseSafe
    //     Sum            0.14s        0.04s      3.5x
    //     Mean           0.14s        0.04s      3.5x
    //     Variance       0.22s        0.07s      3.1x
    //     Dot            0.08s        0.03s      2.7x
    //     Scale          0.05s        0.01s      5x
    //
    // On string / list / matrix work the same change buys only ~15%, because
    // there the marshalling dominates and the engine loop is a small share of the
    // time. That contrast is the point: PHASE 3 MADE COMPUTE RESIDENT, so from
    // here on the engine loop IS the cost, and how it is compiled starts to
    // matter. Fixing this before writing a single SIMD kernel is the difference
    // between optimising code and optimising code that was never compiled.
    //
    // ReleaseSafe rather than ReleaseFast because it measured the SAME on every
    // kernel above while keeping bounds, overflow and alignment checks. This
    // engine is called across a C ABI by a dynamically typed interpreter that can
    // hand it any index; a clean panic beats silent memory corruption, and here
    // it costs nothing. The fuzz harnesses below already made that argument.
    //
    // `-Doptimize=Debug` still works for debugging.
    //
    // Declared with b.option rather than standardOptimizeOption: passing
    // `.preferred_optimize_mode` to the latter does NOT change the default, it
    // replaces `-Doptimize=<mode>` with a `-Drelease` boolean and still leaves
    // Debug in force unless that flag is given. Checked with `zig build --help`.
    const optimize = b.option(
        std.builtin.OptimizeMode,
        "optimize",
        "Optimization mode (default: ReleaseSafe -- see the note above)",
    ) orelse .ReleaseSafe;

    // mTLS slice 1: a standalone mbedTLS handshake smoke (no reactor). Run
    // with `zig build mtls-smoke`. Proves the vendored TLS lib builds +
    // handshakes in this toolchain before slice 2 wires it into the server.
    {
        const smoke_mod = b.createModule(.{
            .root_source_file = b.path("src/mtls_smoke.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        const smoke = b.addExecutable(.{ .name = "mtls_smoke", .root_module = smoke_mod });
        addMbedtls(smoke_mod, smoke, b, target.result.os.tag, false);
        const run = b.addRunArtifact(smoke);
        const step = b.step("mtls-smoke", "Build + run the mbedTLS handshake smoke (mTLS slice 1)");
        step.dependOn(&run.step);
    }

    // Memory-safety fuzzing (quality track #2). Each harness is built with
    // safety checks ON (ReleaseSafe) so an OOB read / overflow / UAF inside
    // the fuzzed code PANICS and fails the step. `zig build fuzz` runs all.
    const fuzz_all = b.step("fuzz", "Run all memory-safety fuzz harnesses");
    {
        // HTTP framing -- the reactor's untrusted-input request parser.
        const fh_mod = b.createModule(.{
            .root_source_file = b.path("src/fuzz_http.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const fh = b.addExecutable(.{ .name = "fuzz_http", .root_module = fh_mod });
        const fh_run = b.addRunArtifact(fh);
        const fh_step = b.step("fuzz-http", "Fuzz the HTTP framing parser (memory safety)");
        fh_step.dependOn(&fh_run.step);
        fuzz_all.dependOn(&fh_run.step);

        // STZM message-plane frames -- read from a peer before it is known, unless mutual TLS
        // (stzm.zig; RADAR-PRELOGINPARSE-01 (b), 2026-12-17).
        const fz_mod = b.createModule(.{
            .root_source_file = b.path("src/fuzz_stzm.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const fz = b.addExecutable(.{ .name = "fuzz_stzm", .root_module = fz_mod });
        const fz_run = b.addRunArtifact(fz);
        const fz_step = b.step("fuzz-stzm", "Fuzz the STZM message-plane frame and payload parser (memory safety)");
        fz_step.dependOn(&fz_run.step);
        fuzz_all.dependOn(&fz_run.step);

        // WebSocket frame parser -- a frame length is attacker-controlled (ws.zig).
        const fw_mod = b.createModule(.{
            .root_source_file = b.path("src/fuzz_ws.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const fw = b.addExecutable(.{ .name = "fuzz_ws", .root_module = fw_mod });
        addMbedtls(fw_mod, fw, b, target.result.os.tag, false); // ws.zig imports ws_tls.zig outside a test build
        addZlib(fw_mod, fw, b); // ... and ws_deflate.zig, which is zlib
        const fw_run = b.addRunArtifact(fw);
        const fw_step = b.step("fuzz-ws", "Fuzz the WebSocket frame parser, round-trip properties, mutants (memory safety)");
        fw_step.dependOn(&fw_run.step);
        fuzz_all.dependOn(&fw_run.step);

        // TLS input parsing -- feed malformed certs + ciphertext to mbedTLS.
        const ft_mod = b.createModule(.{
            .root_source_file = b.path("src/fuzz_tls.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const ft = b.addExecutable(.{ .name = "fuzz_tls", .root_module = ft_mod });
        addMbedtls(ft_mod, ft, b, target.result.os.tag, true); // UBSan-trap the TLS parser
        const ft_run = b.addRunArtifact(ft);
        const ft_step = b.step("fuzz-tls", "Fuzz mbedTLS cert/record parsing (memory safety)");
        ft_step.dependOn(&ft_run.step);
        fuzz_all.dependOn(&ft_run.step);

        // PCRE2 -- the regex compiler/matcher (untrusted patterns + subjects).
        const fp_mod = b.createModule(.{
            .root_source_file = b.path("src/fuzz_pcre2.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const fp = b.addExecutable(.{ .name = "fuzz_pcre2", .root_module = fp_mod });
        addPcre2Fuzz(fp_mod, fp, b);
        const fp_run = b.addRunArtifact(fp);
        const fp_step = b.step("fuzz-pcre2", "Fuzz the PCRE2 regex engine (memory safety)");
        fp_step.dependOn(&fp_run.step);
        fuzz_all.dependOn(&fp_run.step);

        // utf8proc -- Unicode normalization on every (possibly invalid) string.
        const fu_mod = b.createModule(.{
            .root_source_file = b.path("src/fuzz_utf8.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const fu = b.addExecutable(.{ .name = "fuzz_utf8", .root_module = fu_mod });
        addUtf8procFuzz(fu_mod, fu, b);
        const fu_run = b.addRunArtifact(fu);
        const fu_step = b.step("fuzz-utf8", "Fuzz utf8proc normalization (memory safety)");
        fu_step.dependOn(&fu_run.step);
        fuzz_all.dependOn(&fu_run.step);

        // SQLite -- the SQL parser + bytecode engine (untrusted SQL).
        const fs_mod = b.createModule(.{
            .root_source_file = b.path("src/fuzz_sqlite.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const fs = b.addExecutable(.{ .name = "fuzz_sqlite", .root_module = fs_mod });
        addSqliteFuzz(fs_mod, fs, b);
        const fs_run = b.addRunArtifact(fs);
        const fs_step = b.step("fuzz-sqlite", "Fuzz the SQLite SQL parser (memory safety)");
        fs_step.dependOn(&fs_run.step);
        fuzz_all.dependOn(&fs_run.step);

        // Pictures, codes, sound, fonts, archives, HTTP/2: the vendored C that reads lengths from outside data.
        // Windows only: the fence allocator is written on its page calls.
        if (target.result.os.tag == .windows) {
            const fd_mod = b.createModule(.{
                .root_source_file = b.path("src/fuzz_media.zig"),
                .target = target,
                .optimize = .ReleaseSafe,
                .link_libc = true,
            });
            const fd = b.addExecutable(.{ .name = "fuzz_media", .root_module = fd_mod });
            addMediaFuzz(fd_mod, fd, b);
            const fd_step = b.step("fuzz-media", "Fuzz the readers of pictures, codes, sound, fonts, zip, databases and HTTP/2 (memory safety)");
            fd_step.dependOn(&b.addInstallArtifact(fd, .{}).step);
            for ([_][]const u8{ "picture", "webp", "tiff", "sound", "font", "zip", "http2", "qr", "database" }) |t| {
                const r = b.addRunArtifact(fd);
                // a database round reads, checks and rewrites a whole file: 3,000 take about a minute
                r.addArgs(&.{ t, if (std.mem.eql(u8, t, "database")) "3000" else "20000" });
                fd_step.dependOn(&r.step);
                fuzz_all.dependOn(&r.step);
            }
            const fd_exe = b.step("fuzz-media-exe", "Build fuzz_media without running it");
            fd_exe.dependOn(&b.addInstallArtifact(fd, .{}).step);
        }
    }

    // Property-based + mutation testing (quality track #3). Invariants over
    // generated inputs (not examples), and mutants that must be killed.
    {
        const ph_mod = b.createModule(.{
            .root_source_file = b.path("src/prop_http.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const ph = b.addExecutable(.{ .name = "prop_http", .root_module = ph_mod });
        const ph_run = b.addRunArtifact(ph);
        const ph_step = b.step("prop-http", "Property + mutation test the HTTP framing (quality)");
        ph_step.dependOn(&ph_run.step);
        const prop_all = b.step("prop", "Run all property/mutation test harnesses");
        prop_all.dependOn(&ph_run.step);

        // token-bucket rate limiter -- the burst-bound invariant
        const pr_mod = b.createModule(.{
            .root_source_file = b.path("src/prop_ratebucket.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true, // resilience.zig uses the C allocator
        });
        const pr = b.addExecutable(.{ .name = "prop_ratebucket", .root_module = pr_mod });
        const pr_run = b.addRunArtifact(pr);
        const pr_step = b.step("prop-ratebucket", "Property + mutation test the token bucket (quality)");
        pr_step.dependOn(&pr_run.step);
        prop_all.dependOn(&pr_run.step);

        // crypto primitives -- SHA-256 + PBKDF2 (signing + Commons KDF)
        const pc_mod = b.createModule(.{
            .root_source_file = b.path("src/prop_crypto.zig"),
            .target = target,
            .optimize = .ReleaseSafe,
            .link_libc = true,
        });
        const pc = b.addExecutable(.{ .name = "prop_crypto", .root_module = pc_mod });
        const pc_run = b.addRunArtifact(pc);
        const pc_step = b.step("prop-crypto", "Property + mutation test SHA-256/PBKDF2 (quality)");
        pc_step.dependOn(&pc_run.step);
        prop_all.dependOn(&pc_run.step);
    }

    // NOTE: we tried building stz_neural with the msvc ABI (so C++ global ctors
    // land in .CRT$XCU and can be run at load) -- BLOCKED by a Zig 0.15.2 bug:
    // its bundled libc++abi fails to compile for x86_64-windows-msvc
    // (stdlib_stdexcept.cpp declaration mismatch). So stz_neural stays on the
    // default (gnu) ABI, and ggml's C++ static state is initialised via
    // ctor-independent per-global patches (see vendor/ggml/NOTICE + gguf.cpp).
    const ggml_target = target;

    // Ring install to build against (override with -Dring=PATH). The Ring ABI
    // (internal List struct layout) changed in 1.27, so the engine must be
    // built for the Ring version it will run under. We read the minor version
    // from the chosen install's state.h and expose it to the Zig code.
    const ring_dir = b.option([]const u8, "ring", "Ring install directory (auto-detected from RING_HOME / PATH if omitted)") orelse (discoverRingDir(b) orelse {
        std.debug.print(
            \\
            \\[softanza] ERROR: could not locate a Ring installation.
            \\  Fix one of:
            \\   * pass it explicitly:   zig build -Dring=/path/to/ring
            \\   * set an env var:        RING_HOME=/path/to/ring   (or RING_PATH / RING)
            \\   * put ring on your PATH  (so `ring`/`ring.exe` is found)
            \\  A valid dir contains:    <dir>/language/include/state.h
            \\
        , .{});
        @panic("Ring installation not found");
    });
    const ring_minor = readRingMinor(b, ring_dir);
    std.debug.print("[softanza] building against Ring dir='{s}' minor={d}\n", .{ ring_dir, ring_minor });
    const ring_opts = b.addOptions();
    ring_opts.addOption(u32, "ring_minor", ring_minor);
    const ring_opts_mod = ring_opts.createModule();

    // -Ddomains=stz_gpu,stz_neural builds ONLY the named DLLs (GK3, 2026-10-24):
    // the engine is 92 DLLs and a desk changing one file in one of them owes a
    // rebuild of that one, not of the world -- one heavy job at a time is the
    // machine's law, and a full build is the heaviest job here. Omitted, every
    // domain builds as before. A name that matches nothing builds nothing and
    // says so.
    const only_domains = b.option([]const u8, "domains", "Build only these DLLs (comma-separated domain names, e.g. stz_gpu,stz_neural)");
    if (only_domains) |od| std.debug.print("[softanza] -Ddomains: building only {s}\n", .{od});

    // Core layer DLLs
    for (core_domains) |dom| {
        if (!domainWanted(only_domains, dom.name)) continue;
        const mod = b.createModule(.{
            .root_source_file = b.path(dom.entry),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        mod.addImport("ring_build_options", ring_opts_mod);
        const lib = b.addLibrary(.{
            .name = @constCast(dom.name),
            .root_module = mod,
            .linkage = .dynamic,
        });
        if (dom.needs_utf8proc) addUtf8proc(mod, lib, b);
        if (dom.needs_pcre2) addPcre2(mod, lib, b);
        if (dom.needs_snowball) addSnowball(mod, lib, b);
        if (dom.needs_ring) addRing(b, mod, lib, ring_dir);
        if (dom.needs_sqlite) addSqlite(mod, lib, b);
        if (dom.needs_mbedtls) addMbedtls(mod, lib, b, target.result.os.tag, false);
        b.installArtifact(lib);
    }

    // Base layer DLLs
    for (base_domains) |dom| {
        if (!domainWanted(only_domains, dom.name)) continue;
        const mod = b.createModule(.{
            .root_source_file = b.path(dom.entry),
            .target = if (dom.needs_ggml) ggml_target else target,
            .optimize = optimize,
            .link_libc = true,
        });
        mod.addImport("ring_build_options", ring_opts_mod);
        const lib = b.addLibrary(.{
            .name = @constCast(dom.name),
            .root_module = mod,
            .linkage = .dynamic,
        });
        if (dom.needs_utf8proc) addUtf8proc(mod, lib, b);
        if (dom.needs_pcre2) addPcre2(mod, lib, b);
        if (dom.needs_snowball) addSnowball(mod, lib, b);
        if (dom.needs_ring) addRing(b, mod, lib, ring_dir);
        if (dom.needs_sqlite) addSqlite(mod, lib, b);
        if (dom.needs_libuv) addLibuv(mod, lib, b, target.result.os.tag);
        if (dom.needs_libcurl) addLibcurl(mod, lib, b, target.result.os.tag);
        if (dom.needs_mbedtls) addMbedtls(mod, lib, b, target.result.os.tag, false);
        if (dom.needs_treesitter) addTreeSitter(mod, lib, b);
        if (dom.needs_ggml) addGgml(mod, lib, b);
        if (dom.needs_zlib) addZlib(mod, lib, b);
        if (dom.needs_stb) addStb(mod, lib, b);
        if (dom.needs_webp) addWebp(mod, lib, b);
        if (dom.needs_quirc) addQuirc(mod, lib, b);
        if (dom.needs_kissat) addKissat(mod, lib, b);
        if (dom.needs_clingo) {
            addClingo(mod, lib, b);
            // C++ STATIC CONSTRUCTORS: Zig's own DLL entry (_DllMainCRTStartup in std/start.zig) calls DllMain and
            // nothing else when libc is linked, so the mingw C runtime's _CRT_INIT -- which runs __main, the C++
            // static constructors -- never runs. clingo's first call then reads an unconstructed global (std::cerr)
            // and crashes inside ucrtbase. mingw's own entry runs _CRT_INIT, then DllMain (measured, stzlib-logic
            // R6: a global set by a constructor reads 0 under Zig's entry and 42 under this one).
            lib.entry = .{ .symbol_name = "DllMainCRTStartup" };
        }
        if (dom.needs_highs) {
            addHighs(mod, lib, b);
            // C++ static constructors: the same entry as stz_asp, for the same reason (see there)
            lib.entry = .{ .symbol_name = "DllMainCRTStartup" };
        }
        if (dom.needs_z3) {
            addZ3(mod, lib, b);
            // C++ static constructors: the same entry as stz_asp, for the same reason (see there) -- and here they
            // matter twice: Z3 registers its tactics, probes and simplifiers through static constructors
            lib.entry = .{ .symbol_name = "DllMainCRTStartup" };
        }
        if (dom.needs_textshape) addTextShape(mod, lib, b);
        if (dom.needs_glfw) addGlfw(mod, lib, b, target.result.os.tag);
        if (dom.needs_rmlui) {
            addRmlUi(mod, lib, b);
            // THE flag that makes a C++ DLL work here, and it cost a day.
            //
            // `zig build-lib -dynamic` with a Zig root module gives the DLL
            // Zig's own entry point, which never runs the C CRT startup --
            // so C++ STATIC CONSTRUCTORS NEVER RUN. Measured, not guessed: a
            // global whose constructor sets a flag to 42 still reads 0 after
            // LoadLibrary, and a DllMain added for the test was never called.
            //
            // It presents as heap corruption (0xC0000374) deep inside the
            // library, not as anything that points at initialisation. RmlUi
            // initialises and creates contexts fine without its constructors
            // and corrupts the heap the moment a document is loaded.
            //
            // Pointing the entry at mingw's DllMainCRTStartup runs the real
            // startup, constructors included. Verified against an isolated
            // build: identical sources linked with `zig c++ -shared` (which
            // uses that entry by default) work; `build-lib` without this flag
            // does not; `build-lib` WITH it does.
            //
            // Only this domain sets it. Every other DLL here is Zig or C and
            // has never needed a constructor to run -- HarfBuzz survives
            // because it initialises lazily, and build.zig's ggml note above
            // records the house hitting the same wall from the other side.
            lib.entry = .{ .symbol_name = "DllMainCRTStartup" };
        }
        if (dom.needs_miniaudio_dec) addMiniaudioDecode(mod, lib, b);
        if (dom.needs_miniaudio_dev) addMiniaudioDevice(mod, lib, b, target.result.os.tag);
        if (dom.needs_speech) addSpeech(lib, target.result.os.tag);
        if (dom.needs_camera and target.result.os.tag == .windows) {
            for ([_][]const u8{ "ole32", "mfplat", "mf", "mfreadwrite" }) |l| lib.linkSystemLibrary(l);
        }
        if (dom.needs_boundary and target.result.os.tag == .windows) {
            for ([_][]const u8{ "userenv", "advapi32" }) |l| lib.linkSystemLibrary(l);
        }
        if (dom.needs_accesskit) {
            mod.addIncludePath(b.path("vendor/accesskit/include"));
            // Ship the vendored runtime beside the engine DLLs, the same
            // arrangement wgpu_native has, so the Ring loader can hand
            // stz_a11y an absolute path to it.
            if (target.result.os.tag == .windows) {
                b.getInstallStep().dependOn(&b.addInstallBinFile(b.path("vendor/accesskit/lib/accesskit.dll"), "accesskit.dll").step);
            }
        }
        if (dom.needs_wgpu) {
            mod.addIncludePath(b.path("vendor/wgpu/include"));
            // Ship the vendored runtime next to the engine DLLs so the Ring
            // loader can hand stz_gpu an absolute path to it.
            if (target.result.os.tag == .windows) {
                b.getInstallStep().dependOn(&b.addInstallBinFile(b.path("vendor/wgpu/lib/wgpu_native.dll"), "wgpu_native.dll").step);
            }
        }
        b.installArtifact(lib);
    }

    // G0 of the GUI plane (base/gui/SOFTANZA_GUI_PLAN.md §8): the RmlUi
    // spike. MEASUREMENT ONLY -- it answers the phase's kill criteria and
    // nothing links it. Not built by the default `zig build`, exactly like
    // voice-spike below: a spike is not a product.
    //
    // It builds the vendored RmlUi core (183 C++ TUs, no cmake, no SDK) and
    // links a probe with STUB render/font/system interfaces. Notes paid for
    // in G0, each one a build error until it was found:
    //   -DRMLUI_STATIC_LIB  -- else RMLUICORE_API is __declspec(dllimport)
    //                          and every non-inline definition is an error.
    //   NO -fno-exceptions  -- unlike HarfBuzz. RmlUi's in-tree itlib
    //                          flat_map throws; 3 TUs refuse to compile
    //                          without it.
    //   NO -fno-rtti        -- also unlike HarfBuzz: Traits.h calls
    //                          typeid(T).name(), so 391 errors without it.
    // BOTH C++ features RmlUi needs are ones the house's other big C++
    // vendor does not. Recorded in G0 STATUS; it is a real difference in
    // what a DLL linking this must carry.
    // `zig build rmlui-g0`.
    {
        const probe_mod = b.createModule(.{
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        probe_mod.link_libcpp = true;
        probe_mod.addIncludePath(b.path("vendor/rmlui/Include"));

        var rml_files: std.ArrayList([]const u8) = .{};
        for ([_][]const u8{ "vendor/rmlui/Source/Core", "vendor/rmlui/Source/Core/Elements", "vendor/rmlui/Source/Core/Layout" }) |dirpath| {
            var dir = std.fs.cwd().openDir(dirpath, .{ .iterate = true }) catch |e|
                std.debug.panic("rmlui: cannot open {s}: {s}", .{ dirpath, @errorName(e) });
            defer dir.close();
            var it = dir.iterate();
            while (it.next() catch null) |entry| {
                if (entry.kind != .file) continue;
                if (!std.mem.endsWith(u8, entry.name, ".cpp")) continue;
                rml_files.append(b.allocator, b.fmt("{s}/{s}", .{ dirpath, entry.name })) catch @panic("oom");
            }
        }
        rml_files.append(b.allocator, "tools/rmlui_g0_probe.cpp") catch @panic("oom");

        const probe = b.addExecutable(.{ .name = "rmlui_g0_probe", .root_module = probe_mod });
        probe.addCSourceFiles(.{
            .files = rml_files.items,
            .flags = &.{ "-std=c++14", "-DRMLUI_STATIC_LIB", "-DNDEBUG", "-w" },
            .language = .cpp,
        });
        const run_probe = b.addRunArtifact(probe);
        if (b.args) |a| run_probe.addArgs(a);
        const probe_step = b.step("rmlui-g0", "G0: measure whether RmlUi can carry the GUI plane");
        probe_step.dependOn(&run_probe.step);
    }

    // THE SOUND STUDIO -- the sound plane's listening bench, in a browser.
    //
    // VC0: the voice spike. MEASUREMENT ONLY -- it earns the voice plane's
    // phases or refuses them, exactly as SN0 did for sound. Not built by the
    // default `zig build`: a spike is not a product, and nothing links it.
    // `zig build voice-spike`.
    {
        const vs_mod = b.createModule(.{
            .root_source_file = b.path("tools/voice_spike.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        const vspike = b.addExecutable(.{ .name = "voice_spike", .root_module = vs_mod });
        if (target.result.os.tag == .windows) {
            // ole32 for COM, and that is the whole dependency: SAPI ships with
            // the OS. No vendored model, no download, no cloud.
            for ([_][]const u8{ "ole32", "oleaut32", "uuid" }) |l| vspike.linkSystemLibrary(l);
        }
        const run_vspike = b.addRunArtifact(vspike);
        if (b.args) |a| run_vspike.addArgs(a);
        const vspike_step = b.step("voice-spike", "VC0: measure whether the engine can speak (Windows/SAPI)");
        vspike_step.dependOn(&run_vspike.step);
    }

    // Built by the DEFAULT `zig build`, deliberately: a studio that can drift
    // from the engine it measures is worse than no studio. Rebuild the engine
    // and the studio is rebuilt with it, against the same soundgraph.zig the
    // guards use.
    //
    // It links the DEVICE miniaudio TU (not the portable one) because it does
    // both jobs: render a patch to a WAV for the page, and play it live
    // through the SN3 device path. The two TUs define the same ma_* symbols,
    // so exactly one of them may be linked -- and the device TU is a superset.
    //
    // `zig build studio` builds it and runs it; it opens the browser itself.
    {
        const studio_mod = b.createModule(.{
            .root_source_file = b.path("tools/stz_sound_studio.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        const sg_mod = b.createModule(.{
            .root_source_file = b.path("src/soundgraph.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        sg_mod.addIncludePath(b.path("vendor/miniaudio"));
        studio_mod.addImport("gph", sg_mod);

        const studio = b.addExecutable(.{ .name = "stz_sound_studio", .root_module = studio_mod });
        studio.addCSourceFiles(.{ .files = &.{"vendor/miniaudio/stz_miniaudio_impl.c"}, .flags = &.{} });
        if (target.result.os.tag == .windows) {
            for ([_][]const u8{ "ole32", "user32", "advapi32" }) |l| studio.linkSystemLibrary(l);
        } else if (target.result.os.tag == .linux) {
            for ([_][]const u8{ "pthread", "dl", "m" }) |l| studio.linkSystemLibrary(l);
        } else if (target.result.os.tag == .macos) {
            for ([_][]const u8{ "CoreAudio", "CoreFoundation", "AudioToolbox" }) |fw| studio.linkFramework(fw);
        }
        b.installArtifact(studio);

        const run_studio = b.addRunArtifact(studio);
        run_studio.step.dependOn(b.getInstallStep());
        if (b.args) |a| run_studio.addArgs(a);
        const studio_step = b.step("studio", "Build and open the sound studio in your browser");
        studio_step.dependOn(&run_studio.step);
    }

    // Web EDGE: the differential engine subset compiled to stz.wasm. This is
    // "compile the ENGINE, not the interpreter" -- the browser gets Softanza's
    // differential value (numeric solving, number theory, aggregation) as a real
    // wasm module, NOT a Ring VM. Freestanding wasm32, JS owns the linear memory
    // (imported), only the curated exports are callable. `zig build wasm`.
    {
        const wasm_target = b.resolveTargetQuery(.{
            .cpu_arch = .wasm32,
            .os_tag = .freestanding,
        });
        // Which engine groups to compile in -- the brain sets this per part from
        // its [stz.wasm]-placed capabilities, so we emit ONLY the plan's subset.
        // Default = all (a superset build for `zig build wasm` with no arg).
        const wasm_groups = b.option([]const u8, "wasm-groups", "engine groups in stz.wasm (comma-sep: solver,aggregation,numtheory,pattern,graph,gpu,sound)") orelse "solver,aggregation,numtheory,pattern,graph,gpu,sound";
        const wg_opts = b.addOptions();
        wg_opts.addOption([]const u8, "groups", wasm_groups);
        const wasm_mod = b.createModule(.{
            .root_source_file = b.path("src/stz_wasm_entry.zig"),
            .target = wasm_target,
            .optimize = .ReleaseSmall,
        });
        wasm_mod.addImport("wasm_groups", wg_opts.createModule());
        const wasm = b.addExecutable(.{
            .name = "stz",
            .root_module = wasm_mod,
        });
        wasm.entry = .disabled; // no _start: a library of exports, not a program
        wasm.rdynamic = true; // root the exports (with --no-entry + gc-sections,
        //                       this is what keeps the exported functions alive)
        wasm.import_memory = true; // JS owns the linear memory (the stz.js bridge)
        // MU6: the instruments keep delay lines on the stack (two of 16 KiB in
        // the worst engine), so the stack is set, not assumed: 1 MiB.
        wasm.stack_size = 1 << 20;
        const wasm_step = b.step("wasm", "Build the differential engine subset as stz.wasm (the web EDGE)");
        wasm_step.dependOn(&b.addInstallArtifact(wasm, .{}).step);
    }

    // Static library linking everything (for Zin direct linking / CLI)
    const static_mod = b.createModule(.{
        .root_source_file = b.path("src/engine.zig"),
        .target = target,
        .optimize = optimize,
        .link_libc = true,
    });
    static_mod.addImport("ring_build_options", ring_opts_mod);
    const static_lib = b.addLibrary(.{
        .name = "softanza_engine_static",
        .root_module = static_mod,
        .linkage = .static,
    });
    addUtf8proc(static_mod, static_lib, b);
    addPcre2(static_mod, static_lib, b);
    addSnowball(static_mod, static_lib, b);
    addSqlite(static_mod, static_lib, b);
    b.installArtifact(static_lib);

    // Tests run through engine.zig (covers all modules)
    const test_mod = b.createModule(.{
        .root_source_file = b.path("src/engine.zig"),
        .target = target,
        .optimize = optimize,
        .link_libc = true,
    });
    test_mod.addImport("ring_build_options", ring_opts_mod);
    const tests = b.addTest(.{ .root_module = test_mod });
    addUtf8proc(test_mod, tests, b);
    addPcre2(test_mod, tests, b);
    addSnowball(test_mod, tests, b);
    addSqlite(test_mod, tests, b);

    // THE TEST STEP NEEDS THE wgpu HEADERS TOO, and did not have them.
    //
    // The root of this module is engine.zig, which reaches gpu.zig, which does
    // @cInclude("webgpu/webgpu.h"). Every DLL that needs it gets the path from
    // `if (dom.needs_wgpu)` in the domain loop above; the test module got
    // utf8proc, pcre2, snowball and sqlite and nothing else, so
    // `zig build test` failed at the C import with "file not found".
    //
    // It only LOOKED fine where the cache was warm: a tree that had run
    // `zig build` already had the cimport resolved, so the missing path cost
    // nothing until someone ran the tests in a fresh checkout. Found that way
    // -- a worktree cut from origin/main could not run the engine suite at all,
    // while the same command passed in a long-lived tree beside it.
    test_mod.addIncludePath(b.path("vendor/wgpu/include"));
    const run_tests = b.addRunArtifact(tests);
    const test_step = b.step("test", "Run Softanza Engine tests");
    test_step.dependOn(&run_tests.step);

    // X.509 / RSA tests need mbedTLS linked, so they get their own step rather
    // than dragging the whole TLS stack into the main test binary.
    {
        const x_mod = b.createModule(.{
            .root_source_file = b.path("src/x509.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        const x_tests = b.addTest(.{ .root_module = x_mod });
        addMbedtls(x_mod, x_tests, b, target.result.os.tag, false);
        const x_run = b.addRunArtifact(x_tests);
        const x_step = b.step("test-x509", "Test X.509 certificate parsing + RSA signing (mbedTLS)");
        x_step.dependOn(&x_run.step);

        // the general XML parser + canonicalizer + query surface (no C deps)
        const xm_mod = b.createModule(.{
            .root_source_file = b.path("src/xml.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        const xm_tests = b.addTest(.{ .root_module = xm_mod });
        const xm_run = b.addRunArtifact(xm_tests);
        const xm_step = b.step("test-xml", "Test the XML parser, exclusive C14N and query paths");
        xm_step.dependOn(&xm_run.step);

        // the Testoor core: no C deps, run from this folder so the golden logbooks resolve
        const to_mod = b.createModule(.{
            .root_source_file = b.path("src/testoor.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        const to_tests = b.addTest(.{ .root_module = to_mod });
        const to_run = b.addRunArtifact(to_tests);
        to_run.setCwd(b.path("."));
        const to_step = b.step("test-testoor", "Test the Testoor core: promises, judge, logbook and the golden logbooks byte for byte");
        to_step.dependOn(&to_run.step);

        // the Testoor runner as a native program (P3.5): no Ring, so a command line can call it as a child
        const tr_mod = b.createModule(.{
            .root_source_file = b.path("src/testoor_main.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        });
        const tr_exe = b.addExecutable(.{ .name = "testoor", .root_module = tr_mod });
        const tr_install = b.addInstallArtifact(tr_exe, .{});
        const tr_step = b.step("testoor-exe", "Build the native Testoor runner: zig-out/bin/testoor");
        tr_step.dependOn(&tr_install.step);
    }

    // Generator: populate reference data tables into unicode.db
    const gen_refdata_mod = b.createModule(.{
        .root_source_file = b.path("tools/gen_refdata.zig"),
        .target = target,
        .optimize = optimize,
        .link_libc = true,
    });
    const gen_refdata = b.addExecutable(.{
        .name = "gen_refdata",
        .root_module = gen_refdata_mod,
    });
    addSqlite(gen_refdata_mod, gen_refdata, b);
    b.installArtifact(gen_refdata);
    const gen_refdata_step = b.step("gen-refdata", "Generate per-class reference databases");
    const gen_refdata_run = b.addRunArtifact(gen_refdata);
    gen_refdata_run.setCwd(b.path("."));
    gen_refdata_step.dependOn(&gen_refdata_run.step);

    // Tool: clean reference tables from unicode.db (one-time migration)
    const clean_mod = b.createModule(.{
        .root_source_file = b.path("tools/clean_unicode_db.zig"),
        .target = target,
        .optimize = optimize,
        .link_libc = true,
    });
    const clean_exe = b.addExecutable(.{
        .name = "clean_unicode_db",
        .root_module = clean_mod,
    });
    addSqlite(clean_mod, clean_exe, b);
    const clean_step = b.step("clean-unicode-db", "Remove reference tables from unicode.db");
    const clean_run = b.addRunArtifact(clean_exe);
    clean_run.setCwd(b.path("."));
    clean_step.dependOn(&clean_run.step);
}

/// -Ddomains filter: null = everything; otherwise the name must appear in the
/// comma-separated list exactly.
fn domainWanted(only: ?[]const u8, name: []const u8) bool {
    const list = only orelse return true;
    var it = std.mem.splitScalar(u8, list, ',');
    while (it.next()) |item| {
        if (std.mem.eql(u8, std.mem.trim(u8, item, " "), name)) return true;
    }
    return false;
}
