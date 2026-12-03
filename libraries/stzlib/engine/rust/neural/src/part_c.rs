//! NEURAL-SPLIT-01 part C, NOT PORTED YET: the text model: load, model information, tokenizer, the embedding on the
//! CPU, NER and rerank (neural_embed.zig). The GPU route of the embedding is part I's.
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_c.haro.

use crate::lists::stub_native;

stub_native!(
    /// arguments 1:num -> text
    ///
    /// Zig: ring_NeuralVocabToken; modules: neural_embed; vendored: ggml; library files calling: 0
    neuralvocabtoken,
    "stzengineneuralvocabtoken"
);

stub_native!(
    /// arguments 1:num -> text
    ///
    /// Zig: ring_NeuralModelTensorName; modules: neural_embed; vendored: ggml; library files calling: 0
    neuralmodeltensorname,
    "stzengineneuralmodeltensorname"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralTokenize; modules: neural_embed; vendored: ggml; library files calling: 1
    neuraltokenize,
    "stzengineneuraltokenize"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_NeuralTokenAt; modules: neural_embed; vendored: ggml; library files calling: 1
    neuraltokenat,
    "stzengineneuraltokenat"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralEmbed; modules: neural_backbone; vendored: ggml+wgpu; runs a model (writes model.run); library files calling: 2
    neuralembed,
    "stzengineneuralembed"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_NeuralEmbedAt; modules: neural_embed; vendored: ggml; library files calling: 2
    neuralembedat,
    "stzengineneuralembedat"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralEmbedTokens; modules: neural_embed; vendored: ggml; runs a model (writes model.run); library files calling: 0
    neuralembedtokens,
    "stzengineneuralembedtokens"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralTokenDim; modules: neural_embed; vendored: ggml; library files calling: 0
    neuraltokendim,
    "stzengineneuraltokendim"
);

stub_native!(
    /// arguments 1:num, 2:num -> num
    ///
    /// Zig: ring_NeuralTokenValue; modules: neural_embed; vendored: ggml; library files calling: 0
    neuraltokenvalue,
    "stzengineneuraltokenvalue"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelHasNer; modules: neural_embed; vendored: ggml; library files calling: 2
    neuralmodelhasner,
    "stzengineneuralmodelhasner"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralNer; modules: neural_embed; vendored: ggml; runs a model (writes model.run); library files calling: 1
    neuralner,
    "stzengineneuralner"
);

stub_native!(
    /// arguments 1:num -> text
    ///
    /// Zig: ring_NeuralNerText; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralnertext,
    "stzengineneuralnertext"
);

stub_native!(
    /// arguments 1:num -> text
    ///
    /// Zig: ring_NeuralNerType; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralnertype,
    "stzengineneuralnertype"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelHasReranker; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralmodelhasreranker,
    "stzengineneuralmodelhasreranker"
);

stub_native!(
    /// arguments 1:text, 2:text -> num
    ///
    /// Zig: ring_NeuralRerank; modules: neural_embed; vendored: ggml; runs a model (writes model.run); library files calling: 2
    neuralrerank,
    "stzengineneuralrerank"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralModelLoad; modules: neural_embed,neural_gen,ocr_graph,seclog_door; vendored: ggml+stz_seclog; library files calling: 2
    neuralmodelload,
    "stzengineneuralmodelload"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelLoadStatus; modules: neural_embed; vendored: ggml; library files calling: 2
    neuralmodelloadstatus,
    "stzengineneuralmodelloadstatus"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelFree; modules: neural_embed,neural_gen; vendored: ggml; library files calling: 1
    neuralmodelfree,
    "stzengineneuralmodelfree"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelLoaded; modules: neural_embed; vendored: ggml; library files calling: 4
    neuralmodelloaded,
    "stzengineneuralmodelloaded"
);

stub_native!(
    /// arguments - -> text
    ///
    /// Zig: ring_NeuralModelArch; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralmodelarch,
    "stzengineneuralmodelarch"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelNEmbd; modules: neural_embed; vendored: ggml; library files calling: 3
    neuralmodelnembd,
    "stzengineneuralmodelnembd"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelNLayers; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralmodelnlayers,
    "stzengineneuralmodelnlayers"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelNHeads; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralmodelnheads,
    "stzengineneuralmodelnheads"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelNCtx; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralmodelnctx,
    "stzengineneuralmodelnctx"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelNVocab; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralmodelnvocab,
    "stzengineneuralmodelnvocab"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelNTensors; modules: neural_embed; vendored: ggml; library files calling: 1
    neuralmodelntensors,
    "stzengineneuralmodelntensors"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralModelKvCount; modules: neural_embed; vendored: ggml; library files calling: 0
    neuralmodelkvcount,
    "stzengineneuralmodelkvcount"
);

stub_native!(
    /// arguments 1:num -> text
    ///
    /// Zig: ring_NeuralModelKey; modules: neural_embed; vendored: ggml; library files calling: 0
    neuralmodelkey,
    "stzengineneuralmodelkey"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_NeuralModelKeyType; modules: neural_embed; vendored: ggml; library files calling: 0
    neuralmodelkeytype,
    "stzengineneuralmodelkeytype"
);
