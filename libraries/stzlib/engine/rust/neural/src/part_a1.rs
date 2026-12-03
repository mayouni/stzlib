//! NEURAL-SPLIT-01 part A1, NOT PORTED YET: the ggml foundation: the build of the vendored ggml, stb_image and utf8proc
//! through the shared stz_ggml crate, its FFI with the struct layouts declared and checked, the ggml smoke tests and
//! the GGUF export (neural.zig, gguf_export.zig, gguf_read.zig). It waits for RUSTPORT-CPP-01 (C++ into a Rust
//! library).
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_a1.haro.

use crate::lists::stub_native;

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralSmoke; modules: neural; vendored: ggml; library files calling: 1
    neuralsmoke,
    "stzengineneuralsmoke"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralComputeSmoke; modules: neural; vendored: ggml; library files calling: 0
    neuralcomputesmoke,
    "stzengineneuralcomputesmoke"
);

stub_native!(
    /// arguments - -> text
    ///
    /// Zig: ring_NeuralVersion; modules: neural; vendored: ggml; library files calling: 1
    neuralversion,
    "stzengineneuralversion"
);

stub_native!(
    /// arguments 1:text, 2:text -> num
    ///
    /// Zig: ring_GgufBegin; modules: gguf_export; vendored: ggml; library files calling: 1
    neuralggufbegin,
    "stzengineneuralggufbegin"
);

stub_native!(
    /// arguments 1:text, 2:num, 3:num, 4:list -> num
    ///
    /// Zig: ring_GgufAddTensor; modules: gguf_export; vendored: ggml; library files calling: 1
    neuralggufaddtensor,
    "stzengineneuralggufaddtensor"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_GgufWrite; modules: gguf_export; vendored: ggml; library files calling: 1
    neuralggufwrite,
    "stzengineneuralggufwrite"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_GgufInspect; modules: gguf_export; vendored: ggml; library files calling: 0
    neuralggufinspect,
    "stzengineneuralggufinspect"
);

stub_native!(
    /// arguments - -> text
    ///
    /// Zig: ring_GgufInspectArch; modules: gguf_export; vendored: ggml; library files calling: 0
    neuralggufinspectarch,
    "stzengineneuralggufinspectarch"
);
