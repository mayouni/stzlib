//! NEURAL-SPLIT-01 part D, NOT PORTED YET: generation I: the KV cache, the decoder graph, sampling, grammar-constrained
//! decoding (with grammar.rs, part B), the stream session, the prompt window, termination, the probabilities of chosen
//! tokens (neural_gen.zig lines 1-1563 and 1705-1837).
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_d.haro.

use crate::lists::stub_native;

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralSetGrammar; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralsetgrammar,
    "stzengineneuralsetgrammar"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralClearGrammar; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralcleargrammar,
    "stzengineneuralcleargrammar"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGrammarActive; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgrammaractive,
    "stzengineneuralgrammaractive"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGrammarMasked; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgrammarmasked,
    "stzengineneuralgrammarmasked"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGrammarJudged; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgrammarjudged,
    "stzengineneuralgrammarjudged"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGrammarSteps; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgrammarsteps,
    "stzengineneuralgrammarsteps"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGrammarStalled; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgrammarstalled,
    "stzengineneuralgrammarstalled"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralGrammarComplete; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgrammarcomplete,
    "stzengineneuralgrammarcomplete"
);

stub_native!(
    /// arguments - -> text
    ///
    /// Zig: ring_NeuralGrammarRefusal; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgrammarrefusal,
    "stzengineneuralgrammarrefusal"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralHasGenerator; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralhasgenerator,
    "stzengineneuralhasgenerator"
);

stub_native!(
    /// StzEngineNeuralGenerate(cPrompt, nMaxNew) -> generated text (greedy)
    ///
    /// Zig: ring_NeuralGenerate; modules: neural_gen; vendored: ggml; runs a model (writes model.run); library files calling: 1
    neuralgenerate,
    "stzengineneuralgenerate"
);

stub_native!(
    /// arguments 1:num, 2:num -> num
    ///
    /// Zig: ring_NeuralGenSetThreads; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgensetthreads,
    "stzengineneuralgensetthreads"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_NeuralGenTokenize; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgentokenize,
    "stzengineneuralgentokenize"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_NeuralGenTokenAt; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgentokenat,
    "stzengineneuralgentokenat"
);

stub_native!(
    /// StzEngineNeuralGenProbeText() -> the text of the ids StzEngineNeuralGenTokenize last produced (a round trip)
    ///
    /// Zig: ring_NeuralGenProbeText; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgenprobetext,
    "stzengineneuralgenprobetext"
);

stub_native!(
    /// StzEngineNeuralGenerateXT(prompt, maxNew, temp, topP, topK, seed) -> text
    ///
    /// Zig: ring_NeuralGenerateXT; modules: neural_gen; vendored: ggml; runs a model (writes model.run); library files calling: 1
    neuralgeneratext,
    "stzengineneuralgeneratext"
);

stub_native!(
    /// StzEngineNeuralGenContextWindow() -> tokens the loaded generator can hold (0 if none)
    ///
    /// Zig: ring_NeuralGenContextWindow; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgencontextwindow,
    "stzengineneuralgencontextwindow"
);

stub_native!(
    /// StzEngineNeuralGenSetContextLimit(n) -> the window now in force (0 restores the trained context)
    ///
    /// Zig: ring_NeuralGenSetContextLimit; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgensetcontextlimit,
    "stzengineneuralgensetcontextlimit"
);

stub_native!(
    /// StzEngineNeuralGenLastError() -> 0 none, 1 no generator, 2 prompt does not fit the window, 3 forward pass failed
    ///
    /// Zig: ring_NeuralGenLastError; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgenlasterror,
    "stzengineneuralgenlasterror"
);

stub_native!(
    /// StzEngineNeuralGenTruncated() -> 1 when the last generation stopped because the window filled
    ///
    /// Zig: ring_NeuralGenTruncated; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgentruncated,
    "stzengineneuralgentruncated"
);

stub_native!(
    /// StzEngineNeuralGenPromptTokens() -> tokens in the last prompt handed to a start
    ///
    /// Zig: ring_NeuralGenPromptTokens; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgenprompttokens,
    "stzengineneuralgenprompttokens"
);

stub_native!(
    /// StzEngineNeuralGenLastPool() -> bytes the last forward pass's graph needed
    ///
    /// Zig: ring_NeuralGenLastPool; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralgenlastpool,
    "stzengineneuralgenlastpool"
);

stub_native!(
    /// arguments - -> list
    ///
    /// Zig: ring_NeuralGenStepPhases; modules: neural_gen; vendored: ggml; library files calling: 0
    neuralgenstepphases,
    "stzengineneuralgenstepphases"
);

stub_native!(
    /// StzEngineNeuralSetTermination(nRepeatPenalty, nRepeatLastN, nStopOnRepeat, nEndBias)
    ///
    /// Zig: ring_NeuralSetTermination; modules: neural_gen; vendored: ggml; library files calling: 2
    neuralsettermination,
    "stzengineneuralsettermination"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralClearTermination; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralcleartermination,
    "stzengineneuralcleartermination"
);

stub_native!(
    /// StzEngineNeuralStoppedOnRepeat() -> 1 when the last generation was ended by stop-on-repeat
    ///
    /// Zig: ring_NeuralStoppedOnRepeat; modules: neural_gen; vendored: ggml; library files calling: 1
    neuralstoppedonrepeat,
    "stzengineneuralstoppedonrepeat"
);

stub_native!(
    /// StzEngineNeuralPrefillLogits(cPrompt) -> 1 when the prompt was prefilled and its next-token logits are kept
    ///
    /// Zig: ring_NeuralPrefillLogits; modules: neural_gen; vendored: ggml; runs a model (writes model.run); library files calling: 1
    neuralprefilllogits,
    "stzengineneuralprefilllogits"
);

stub_native!(
    /// StzEngineNeuralLogitAt(nTokenId) -> that token's logit after the last prefill
    ///
    /// Zig: ring_NeuralLogitAt; modules: neural_gen; vendored: ggml; library files calling: 1
    neurallogitat,
    "stzengineneurallogitat"
);

stub_native!(
    /// StzEngineNeuralLogitLse() -> log-sum-exp of all logits (the softmax normaliser)
    ///
    /// Zig: ring_NeuralLogitLse; modules: neural_gen; vendored: ggml; library files calling: 1
    neurallogitlse,
    "stzengineneurallogitlse"
);
