//! NEURAL-SPLIT-01 part G, NOT PORTED YET: vision: classification, faces, objects, the picture and text embeddings,
//! saliency, depth, SAM, CLIP and OWL (vision.zig, bpe.zig, clip_text.zig, owl.zig).
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_g.haro.

use crate::lists::stub_native;

stub_native!(
    /// (cModel, cPixels, nW, nH, nC, nK, nThreads) -> [ [ cLabel, nScore, nIndex ], ... ] best first
    ///
    /// Zig: ring_VisionClassify; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvisionclassify,
    "stzengineneuralvisionclassify"
);

stub_native!(
    /// (cModel, cPixels, nW, nH, nC, nScore, nNms, nThreads) -> [ [ x, y, w, h, score, l1x, l1y, ... l5y ], ... ]
    ///
    /// Zig: ring_VisionFaces; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvisionfaces,
    "stzengineneuralvisionfaces"
);

stub_native!(
    /// (cModel, cPixels, nW, nH, nC, nScore, nNms, nThreads, nTiles 0|2) -> [ [ cLabel, score, x, y, w, h, nClass ], ... ]
    ///
    /// Zig: ring_VisionObjects; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvisionobjects,
    "stzengineneuralvisionobjects"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_VisionMs; modules: -; vendored: -; library files calling: 1
    neuralvisionms,
    "stzengineneuralvisionms"
);

stub_native!(
    /// arguments 1:text, 2:text, 3:text -> list
    ///
    /// Zig: ring_ClipIds; modules: clip_text,ocr_graph; vendored: ggml+utf8proc; library files calling: 0
    neuralclipids,
    "stzengineneuralclipids"
);

stub_native!(
    /// arguments 1:text, 2:text, 3:text, 4:text, 5:num -> list
    ///
    /// Zig: ring_ClipEmbed; modules: clip_text,ocr_graph,seclog_door; vendored: ggml+stz_seclog+utf8proc; runs a model (writes model.run); library files calling: 0
    neuralclipembed,
    "stzengineneuralclipembed"
);

stub_native!(
    /// arguments 1:text, 2:text, 3:text, 4:text, 5:text, 6:text -> list
    ///
    /// Zig: ring_OwlFind; modules: ocr_graph,owl,seclog_door; vendored: ggml+stz_seclog+utf8proc; runs a model (writes model.run); library files calling: 1
    neuralowlfind,
    "stzengineneuralowlfind"
);

stub_native!(
    /// arguments 1:text, 2:text, 3:text, 4:text, 5:text, 6:text -> list
    ///
    /// Zig: ring_OwlScores; modules: ocr_graph,owl,seclog_door; vendored: ggml+stz_seclog+utf8proc; runs a model (writes model.run); library files calling: 0
    neuralowlscores,
    "stzengineneuralowlscores"
);

stub_native!(
    /// arguments 1:text -> text
    ///
    /// Zig: ring_OwlPixels; modules: ocr_graph,owl; vendored: ggml+utf8proc; library files calling: 0
    neuralowlpixels,
    "stzengineneuralowlpixels"
);

stub_native!(
    /// (cVision, cPixels, nW, nH, nC, nThreads) -> 576 x [ shift, scale ] interleaved: the two per-patch heads of OWL-ViT for a picture
    ///
    /// Zig: ring_OwlHeads; modules: ocr_graph,owl; vendored: ggml+utf8proc; library files calling: 1
    neuralowlheads,
    "stzengineneuralowlheads"
);

stub_native!(
    /// arguments 1:text, 2:text -> list
    ///
    /// Zig: ring_VisionEmbedImage; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvisionembedimage,
    "stzengineneuralvisionembedimage"
);

stub_native!(
    /// arguments 1:text, 2:text, 3:num -> list
    ///
    /// Zig: ring_VisionEmbedText; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvisionembedtext,
    "stzengineneuralvisionembedtext"
);

stub_native!(
    /// arguments 1:text, 2:text -> list
    ///
    /// Zig: ring_VisionTokens; modules: ocr_graph,vision; vendored: ggml; library files calling: 1
    neuralvisiontokens,
    "stzengineneuralvisiontokens"
);

stub_native!(
    /// arguments 1:text, 2:text -> text
    ///
    /// Zig: ring_VisionSaliency; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvisionsaliency,
    "stzengineneuralvisionsaliency"
);

stub_native!(
    /// arguments 1:text, 2:text -> text
    ///
    /// Zig: ring_VisionDepth; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 2
    neuralvisiondepth,
    "stzengineneuralvisiondepth"
);

stub_native!(
    /// arguments 1:text, 2:text -> num
    ///
    /// Zig: ring_VisionSamEmbed; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvisionsamembed,
    "stzengineneuralvisionsamembed"
);

stub_native!(
    /// arguments 1:text -> text
    ///
    /// Zig: ring_VisionSamMask; modules: ocr_graph,seclog_door,vision; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 1
    neuralvisionsammask,
    "stzengineneuralvisionsammask"
);

stub_native!(
    /// arguments - -> list
    ///
    /// Zig: ring_VisionSamLast; modules: -; vendored: -; library files calling: 2
    neuralvisionsamlast,
    "stzengineneuralvisionsamlast"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_VisionSamFree; modules: vision; vendored: ggml; library files calling: 0
    neuralvisionsamfree,
    "stzengineneuralvisionsamfree"
);
