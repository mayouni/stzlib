//! NEURAL-SPLIT-01 part H, NOT PORTED YET: the vision-language model and speech (vlm.zig, whisper.zig, neural_gen.zig
//! lines 1564-1704).
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_h.haro.

use crate::lists::stub_native;

stub_native!(
    /// (cProjector, cPixels, nW, nH, nC, nThreads) -> the picture's rows for the decoder, float32 bytes (tokens x width), "" on failure (StzEngineNeuralOcrGraphError says why)
    ///
    /// Zig: ring_VlmEmbed; modules: ocr_graph,seclog_door,vlm; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 0
    neuralvlmembed,
    "stzengineneuralvlmembed"
);

stub_native!(
    /// (cProjector, cInputF32, nThreads) -> the rows for a tower input already prepared (3 x S x S float32 bytes, channel-major): parity with a reference's own preprocessing
    ///
    /// Zig: ring_VlmEmbedInput; modules: ocr_graph,seclog_door,vlm; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 0
    neuralvlmembedinput,
    "stzengineneuralvlmembedinput"
);

stub_native!(
    /// (cBefore, cRows, cAfter, nMaxNew) -> 1 when the decoder (the loaded model) has read the text, the picture's rows and the text after it, and generation can go on with StzEngineNeuralGenNext; 0 otherwis
    ///
    /// Zig: ring_VlmStart; modules: neural_gen; vendored: ggml; runs a model (writes model.run); library files calling: 0
    neuralvlmstart,
    "stzengineneuralvlmstart"
);

stub_native!(
    /// (nTop) -> [ [ id, logit ], ... ] the decoder's most likely next tokens after the latest forward, best first
    ///
    /// Zig: ring_VlmTop; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralvlmtop,
    "stzengineneuralvlmtop"
);

stub_native!(
    /// () -> the milliseconds the last picture took to become rows
    ///
    /// Zig: ring_VlmLastMs; modules: -; vendored: -; library files calling: 0
    neuralvlmlastms,
    "stzengineneuralvlmlastms"
);

stub_native!(
    /// (nId) -> 1 when the decoder has read the token after the current sequence (teacher forcing), else 0
    ///
    /// Zig: ring_VlmFeed; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralvlmfeed,
    "stzengineneuralvlmfeed"
);

stub_native!(
    /// arguments 1:text, 2:text, 6:text, 7:text -> text
    ///
    /// Zig: ring_VlmDescribe; modules: neural_gen,ocr_graph,seclog_door,vlm; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvlmdescribe,
    "stzengineneuralvlmdescribe"
);

stub_native!(
    /// (cModel, cWavFile, cLanguage, nMaxTokens, nThreads) -> the words of a 16 kHz mono recording (16-bit PCM or 32-bit float) (its first 30 s), greedy; cLanguage is a code ("fr", "en", "ha", "ar") or "auto
    ///
    /// Zig: ring_WhisperTranscribe; modules: ocr_graph,whisper; vendored: ggml; runs a model (writes model.run); library files calling: 1
    neuralwhispertranscribe,
    "stzengineneuralwhispertranscribe"
);

stub_native!(
    /// (cModel, cWavFile, cLanguage, cPrompt, nMaxTokens, nThreads) -> as StzEngineNeuralWhisperTranscribe, the decoder reading cPrompt first: the words the recording is expected to hold (names, places, term
    ///
    /// Zig: ring_WhisperTranscribePrompted; modules: ocr_graph,whisper; vendored: ggml; runs a model (writes model.run); library files calling: 1
    neuralwhispertranscribeprompted,
    "stzengineneuralwhispertranscribeprompted"
);

stub_native!(
    /// () -> the language code the last StzEngineNeuralWhisperTranscribe used (the one heard, with "auto")
    ///
    /// Zig: ring_WhisperLanguage; modules: whisper; vendored: ggml; library files calling: 1
    neuralwhisperlanguage,
    "stzengineneuralwhisperlanguage"
);

stub_native!(
    /// () -> [ the log-mel's ms, the encoder's ms, the decoding's ms, tokens made ] of the last transcription
    ///
    /// Zig: ring_WhisperStats; modules: whisper; vendored: ggml; library files calling: 0
    neuralwhisperstats,
    "stzengineneuralwhisperstats"
);

stub_native!(
    /// (cWhich) -> the last recording's "mel", "encoder" or "logits" (its first step) as float32 bytes, for a parity check
    ///
    /// Zig: ring_WhisperDump; modules: whisper; vendored: ggml; library files calling: 0
    neuralwhisperdump,
    "stzengineneuralwhisperdump"
);

stub_native!(
    /// (nW, nH, nLongest, nTile) -> [ rows, cols, canvas w, canvas h, views ] of the tiling Idefics3 makes of a page (rows and cols are 0 when the page is a single view)
    ///
    /// Zig: ring_VlmGrid; modules: vlm; vendored: ggml; library files calling: 1
    neuralvlmgrid,
    "stzengineneuralvlmgrid"
);

stub_native!(
    /// (cProjector, cPixels, nW, nH, nC, nLongest) -> the page's views for the tower, float32 bytes (views x 3 x S x S, channel-major, the tiles row by row and the whole page last), "" on failure: parity wit
    ///
    /// Zig: ring_VlmPageViews; modules: ocr_graph,vlm; vendored: ggml; library files calling: 0
    neuralvlmpageviews,
    "stzengineneuralvlmpageviews"
);

stub_native!(
    /// (cProjector, cPixels, nW, nH, nC, nLongest, cTexts, nMaxNew, nThreads) -> what the loaded decoder says about the page, greedy, until its end token or nMaxNew tokens ("" on failure, the error set). cTe
    ///
    /// Zig: ring_VlmPage; modules: neural_gen,ocr_graph,seclog_door,vlm; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvlmpage,
    "stzengineneuralvlmpage"
);

stub_native!(
    /// StzEngineNeuralVlmStats() then gives [ the picture's ms, the words' ms, the tokens made ]
    ///
    /// Zig: ring_VlmStats; modules: -; vendored: -; library files calling: 1
    neuralvlmstats,
    "stzengineneuralvlmstats"
);
