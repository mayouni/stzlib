//! NEURAL-SPLIT-01 part E, NOT PORTED YET: generation II: speculative decoding, drafting from the text, the read prompt
//! kept, the Gemma 4 and LFM3 decoders and their tokenizers, the model slots (neural_gen.zig lines 1838-3944, with
//! clip_text.zig's Unicode classes).
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_e.haro.

use crate::lists::stub_native;

stub_native!(
    /// arguments 1:text, 2:text -> num
    ///
    /// Zig: ring_NeuralSlotLoad; modules: neural_embed,neural_gen,ocr_graph,seclog_door; vendored: ggml+stz_seclog; library files calling: 0
    neuralslotload,
    "stzengineneuralslotload"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralSlotSelect; modules: neural_embed,neural_gen,ocr_graph,seclog_door; vendored: ggml+stz_seclog; library files calling: 0
    neuralslotselect,
    "stzengineneuralslotselect"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralSlotFree; modules: neural_embed,neural_gen; vendored: ggml; library files calling: 0
    neuralslotfree,
    "stzengineneuralslotfree"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_NeuralSlotSetBudget; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotsetbudget,
    "stzengineneuralslotsetbudget"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralSlotBudget; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotbudget,
    "stzengineneuralslotbudget"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralSlotHeldBytes; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotheldbytes,
    "stzengineneuralslotheldbytes"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralSlotBytes; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotbytes,
    "stzengineneuralslotbytes"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralSlotResident; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotresident,
    "stzengineneuralslotresident"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralSlotCount; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotcount,
    "stzengineneuralslotcount"
);

stub_native!(
    /// arguments 1:num -> text
    ///
    /// Zig: ring_NeuralSlotNameAt; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotnameat,
    "stzengineneuralslotnameat"
);

stub_native!(
    /// arguments - -> text
    ///
    /// Zig: ring_NeuralSlotInPlace; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotinplace,
    "stzengineneuralslotinplace"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralSlotStatus; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotstatus,
    "stzengineneuralslotstatus"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_NeuralSlotStat; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralslotstat,
    "stzengineneuralslotstat"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralDraftLoad; modules: neural_gen,ocr_graph,seclog_door; vendored: ggml+stz_seclog; library files calling: 0
    neuraldraftload,
    "stzengineneuraldraftload"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralDraftFree; modules: neural_gen; vendored: ggml; library files calling: 0
    neuraldraftfree,
    "stzengineneuraldraftfree"
);

stub_native!(
    /// StzEngineNeuralGenerateSpec(cPrompt, nMaxNew, nDraft) -> the target's greedy text, drafted nDraft tokens at a time
    ///
    /// Zig: ring_NeuralGenerateSpec; modules: neural_gen,ocr_graph,seclog_door; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 0
    neuralgeneratespec,
    "stzengineneuralgeneratespec"
);

stub_native!(
    /// StzEngineNeuralGenerateLookup(cPrompt, nMaxNew, nK, nNgram) -> the greedy text, drafting up to nK tokens a pass from
    ///
    /// Zig: ring_NeuralGenerateLookup; modules: neural_gen,ocr_graph,seclog_door; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 0
    neuralgeneratelookup,
    "stzengineneuralgeneratelookup"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralSpecStatus; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralspecstatus,
    "stzengineneuralspecstatus"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_NeuralGenSetPrefixReuse; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgensetprefixreuse,
    "stzengineneuralgensetprefixreuse"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGenReusedTokens; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgenreusedtokens,
    "stzengineneuralgenreusedtokens"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGenLogitsHash; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgenlogitshash,
    "stzengineneuralgenlogitshash"
);

stub_native!(
    /// arguments 1:text, 2:num -> num
    ///
    /// Zig: ring_NeuralGenPrefixSave; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgenprefixsave,
    "stzengineneuralgenprefixsave"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralGenPrefixLoad; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgenprefixload,
    "stzengineneuralgenprefixload"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGenPrefixStatus; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgenprefixstatus,
    "stzengineneuralgenprefixstatus"
);

stub_native!(
    /// arguments - -> list
    ///
    /// Zig: ring_NeuralSpecStats; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralspecstats,
    "stzengineneuralspecstats"
);

stub_native!(
    /// arguments 1:text, 2:num, 3:num, 4:num, 5:num, 6:num -> num
    ///
    /// Zig: ring_NeuralGenStart; modules: neural_gen; vendored: ggml; runs a model (writes model.run); library files calling: 1
    neuralgenstart,
    "stzengineneuralgenstart"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGenNext; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgennext,
    "stzengineneuralgennext"
);

stub_native!(
    /// arguments - -> text
    ///
    /// Zig: ring_NeuralGenChunk; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgenchunk,
    "stzengineneuralgenchunk"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGenActive; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgenactive,
    "stzengineneuralgenactive"
);

stub_native!(
    /// arguments 1:text, 2:num, 3:num, 4:num, 5:num, 6:num -> text
    ///
    /// Zig: ring_NeuralGenerateCont; modules: neural_gen; vendored: ggml; runs a model (writes model.run); library files calling: 1
    neuralgeneratecont,
    "stzengineneuralgeneratecont"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGenCached; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgencached,
    "stzengineneuralgencached"
);
