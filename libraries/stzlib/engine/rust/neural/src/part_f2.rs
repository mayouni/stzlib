//! NEURAL-SPLIT-01 part F2, NOT PORTED YET: OCR: the page pipeline and the platform engine (ocr_pipeline.zig,
//! ocr_winrt.zig).
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_f2.haro.

use crate::lists::stub_native;

stub_native!(
    /// StzEngineNeuralOcrRead(cModelsDir, cImage, nThreads)
    ///
    /// Zig: ring_OcrRead; modules: ocr_graph,ocr_pipeline,seclog_door; vendored: ggml+stb_image+stz_seclog; runs a model (writes model.run); library files calling: 0
    neuralocrread,
    "stzengineneuralocrread"
);

stub_native!(
    /// StzEngineNeuralOcrReadWith(cModelsDir, cRecogniserFile, cImage, nThreads) -- the same rows, read with the named
    ///
    /// Zig: ring_OcrReadWith; modules: ocr_graph,ocr_pipeline,seclog_door; vendored: ggml+stb_image+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralocrreadwith,
    "stzengineneuralocrreadwith"
);

stub_native!(
    /// StzEngineNeuralOcrStats() -> [ nBoxes, nMsDetect, nMsClassify, nMsRecognise, nMsTotal, nVotes180 ] of the last read
    ///
    /// Zig: ring_OcrStats; modules: -; vendored: -; library files calling: 1
    neuralocrstats,
    "stzengineneuralocrstats"
);

stub_native!(
    /// StzEngineNeuralOcrMarks(cImage, nPixelsPerPoint, cBoxes) -> [ aMarks, aStrokes ] (O4): what a scanned page shows
    ///
    /// Zig: ring_OcrMarks; modules: ocr_graph,ocr_pipeline; vendored: ggml+stb_image; library files calling: 1
    neuralocrmarks,
    "stzengineneuralocrmarks"
);

stub_native!(
    /// StzEngineNeuralOcrDeskew(cImage, cOut, nMinDegrees) -> the page's skew in degrees (O4): when it is at least
    ///
    /// Zig: ring_OcrDeskew; modules: ocr_graph,ocr_pipeline; vendored: ggml+stb_image; library files calling: 0
    neuralocrdeskew,
    "stzengineneuralocrdeskew"
);

stub_native!(
    /// StzEngineNeuralOcrPrepare(cImage, cOut, nMinDegrees, bMaySharpen) -> [ nSkew, nSharpness, bSharpened, bWritten ]
    ///
    /// Zig: ring_OcrPrepare; modules: ocr_graph,ocr_pipeline; vendored: ggml+stb_image; library files calling: 1
    neuralocrprepare,
    "stzengineneuralocrprepare"
);

stub_native!(
    /// StzEngineNeuralOcrDarkBands(cImage, nPixelsPerPoint, cOutPrefix) -> [ [ nX0, nY0, nX1, nY1, cFile ], ... ] (O4):
    ///
    /// Zig: ring_OcrDarkBands; modules: ocr_graph,ocr_pipeline; vendored: ggml+stb_image; library files calling: 1
    neuralocrdarkbands,
    "stzengineneuralocrdarkbands"
);

stub_native!(
    /// StzEngineNeuralOcrFigures(cImage, nPixelsPerPoint, cBoxes) -> [ [ cKind, nX0, nY0, nX1, nY1, nEx0, nEx1 ], ... ]
    ///
    /// Zig: ring_OcrFigures; modules: ocr_graph,ocr_pipeline; vendored: ggml+stb_image; library files calling: 2
    neuralocrfigures,
    "stzengineneuralocrfigures"
);

stub_native!(
    /// StzEngineNeuralOcrWipeDrawn(cImage, cOut, nPpt, cBoxes "x0 y0 x1 y1;...") -> [ 1|0, ... ] one per box (O4): whether a
    ///
    /// Zig: ring_OcrWipeDrawn; modules: ocr_graph,ocr_pipeline; vendored: ggml+stb_image; library files calling: 1
    neuralocrwipedrawn,
    "stzengineneuralocrwipedrawn"
);

stub_native!(
    /// StzEngineNeuralOcrRegion(cImage, cOut, nX0, nY0, nX1, nY1, nScale) -> 1, or 0 on failure (O4): writes to cOut the
    ///
    /// Zig: ring_OcrRegion; modules: ocr_graph,ocr_pipeline; vendored: ggml+stb_image; library files calling: 1
    neuralocrregion,
    "stzengineneuralocrregion"
);

stub_native!(
    /// StzEngineNeuralOcrPlatformRead(cImage, cLang, nTarget) -> [ cSummary, [ [ cText, nX0, nY0, nX1, nY1, nMidTop,
    ///
    /// Zig: ring_OcrPlatformRead; modules: ocr_graph,ocr_winrt,seclog_door; vendored: WinRT+ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralocrplatformread,
    "stzengineneuralocrplatformread"
);
