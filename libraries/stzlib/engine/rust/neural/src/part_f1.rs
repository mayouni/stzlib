//! NEURAL-SPLIT-01 part F1, NOT PORTED YET: the graphs: the GGUF graph interpreter the OCR and picture models run on,
//! the tensor instruments, the float comparison (ocr_graph.zig, weights.zig, image_core.zig).
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_f1.haro.

use crate::lists::stub_native;

stub_native!(
    /// StzEngineNeuralOcrGraphInfo(cModel) -> [ cKind, nOps, nConstants, nParams ], [] when the file is not one
    ///
    /// Zig: ring_OcrGraphInfo; modules: ocr_graph; vendored: ggml; library files calling: 0
    neuralocrgraphinfo,
    "stzengineneuralocrgraphinfo"
);

stub_native!(
    /// StzEngineNeuralOcrGraphParity(cModel, cInputBin, cExpectedBin, cOutputBin, nThreads)
    ///
    /// Zig: ring_OcrGraphParity; modules: ocr_graph,seclog_door; vendored: ggml+stz_seclog; runs a model (writes model.run); library files calling: 0
    neuralocrgraphparity,
    "stzengineneuralocrgraphparity"
);

stub_native!(
    /// arguments - -> text
    ///
    /// Zig: ring_OcrGraphError; modules: ocr_graph; vendored: ggml; library files calling: 3
    neuralocrgrapherror,
    "stzengineneuralocrgrapherror"
);

stub_native!(
    /// (cModel) -> the names of the tensors the GGUF holds, in file order
    ///
    /// Zig: ring_TensorNames; modules: ocr_graph,weights; vendored: ggml; library files calling: 0
    neuraltensornames,
    "stzengineneuraltensornames"
);

stub_native!(
    /// (cModel, cTensor) -> [ nRank, ne0, ne1, ne2, ne3, nType, nValues ]; [] when there is no such tensor
    ///
    /// Zig: ring_TensorInfo; modules: ocr_graph,weights; vendored: ggml; library files calling: 0
    neuraltensorinfo,
    "stzengineneuraltensorinfo"
);

stub_native!(
    /// (cModel, cTensor, nStart0, nCount) -> nCount values of an F32 tensor from the 0-based flat index, in ggml order
    ///
    /// Zig: ring_TensorSlice; modules: ocr_graph,weights; vendored: ggml; library files calling: 0
    neuraltensorslice,
    "stzengineneuraltensorslice"
);

stub_native!(
    /// (cModel, cTensor) -> the SHA-256 of the tensor's bytes, 64 hex characters; "" when there is no such tensor
    ///
    /// Zig: ring_TensorDigest; modules: ocr_graph,weights; vendored: ggml; library files calling: 0
    neuraltensordigest,
    "stzengineneuraltensordigest"
);

stub_native!(
    /// (cModel, cOut, cTensor, nCol0, nCols, cDirection: the values separated by spaces) -> [ nValuesChanged, nCols, wdFirst, wdAbsSum ]; [] on refusal
    ///
    /// Zig: ring_PatchRemoveDirection; modules: ocr_graph,weights; vendored: ggml; library files calling: 1
    neuralpatchremovedirection,
    "stzengineneuralpatchremovedirection"
);

stub_native!(
    /// (cA, cB) -> [ cosine, largest difference, largest magnitude in cA ] of two float32 buffers of one length ([] otherwise): a guard's parity with a reference's output
    ///
    /// Zig: ring_F32Compare; modules: -; vendored: -; library files calling: 0
    neuralf32compare,
    "stzengineneuralf32compare"
);
