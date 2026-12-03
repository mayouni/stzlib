//! NEURAL-SPLIT-01 part I, NOT PORTED YET: the GPU routes: the per-node router, the resident backbone, the vision tower
//! on the GPU, the variant table (neural_gpu.zig, neural_backbone.zig, neural_vit.zig). It waits for the GPU plane's
//! shared crate stz_gpucore.
//!
//! Every name of the part is registered (seam.decl) by the native below, which refuses "stzengine<name>: not
//! ported yet" whatever its arguments. Each doc line gives the Zig bridge's signature, read from its comment in
//! ring_bridge_neural.zig at stzlib 9f08c4dec where it has one, else the argument and answer kinds read from its
//! body, then the bridge function, the Zig modules and vendored code it reaches, and how many library files call
//! it (the full row: the neural inventory, NEURAL-SPLIT-01). The part's owner replaces these natives with the
//! port, in this file only, and types the names in seam.decl; the part's guard is neural_guard_i.haro.

use crate::lists::stub_native;

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_VisionGpu; modules: neural_vit; vendored: ggml+wgpu; library files calling: 1
    neuralvisiongpu,
    "stzengineneuralvisiongpu"
);

stub_native!(
    /// () -> [ views the GPU tower made, the milliseconds of the last one, the stage the last call reached (10 = done) ]
    ///
    /// Zig: ring_VisionGpuStats; modules: neural_vit; vendored: ggml+wgpu; library files calling: 0
    neuralvisiongpustats,
    "stzengineneuralvisiongpustats"
);

stub_native!(
    /// () -> the GPU layer's first error of the last GPU tower call ("" when none)
    ///
    /// Zig: ring_VisionGpuMessage; modules: neural_vit; vendored: ggml+wgpu; library files calling: 0
    neuralvisiongpumessage,
    "stzengineneuralvisiongpumessage"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_VisionGpuSkip; modules: neural_vit; vendored: ggml+wgpu; library files calling: 0
    neuralvisiongpuskip,
    "stzengineneuralvisiongpuskip"
);

stub_native!(
    /// arguments 1:text -> list
    ///
    /// Zig: ring_BackboneEmbed; modules: neural_backbone,neural_embed; vendored: ggml+wgpu; runs a model (writes model.run); library files calling: 0
    neuralbackboneembed,
    "stzengineneuralbackboneembed"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_BackboneSupported; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonesupported,
    "stzengineneuralbackbonesupported"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_BackboneSetMinTokens; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonesetmintokens,
    "stzengineneuralbackbonesetmintokens"
);

stub_native!(
    /// arguments 1:num -> none
    ///
    /// Zig: ring_BackboneSetWeightsF16; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonesetweightsf16,
    "stzengineneuralbackbonesetweightsf16"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_BackboneDispatches; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonedispatches,
    "stzengineneuralbackbonedispatches"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_BackbonePhaseMs; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonephasems,
    "stzengineneuralbackbonephasems"
);

stub_native!(
    /// arguments 1:num -> none
    ///
    /// Zig: ring_BackboneSetMergeQkv; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonesetmergeqkv,
    "stzengineneuralbackbonesetmergeqkv"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_BackboneMergeQkv; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonemergeqkv,
    "stzengineneuralbackbonemergeqkv"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_BackboneWeightsF16; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackboneweightsf16,
    "stzengineneuralbackboneweightsf16"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_BackboneF16Available; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonef16available,
    "stzengineneuralbackbonef16available"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_BackboneWeightBytes; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackboneweightbytes,
    "stzengineneuralbackboneweightbytes"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_BackboneMinTokens; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackbonemintokens,
    "stzengineneuralbackbonemintokens"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_BackboneRouteCount; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackboneroutecount,
    "stzengineneuralbackboneroutecount"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_BackboneRouteReset; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralbackboneroutereset,
    "stzengineneuralbackboneroutereset"
);

stub_native!(
    /// arguments 1:num, 2:num, 3:num, 4:num, 5:num -> num
    ///
    /// Zig: ring_AttentionFoundry; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 1
    neuralattentionfoundry,
    "stzengineneuralattentionfoundry"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_AttentionFoundryResult; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 1
    neuralattentionfoundryresult,
    "stzengineneuralattentionfoundryresult"
);

stub_native!(
    /// arguments 1:num -> text
    ///
    /// Zig: ring_AttentionVariantName; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 1
    neuralattentionvariantname,
    "stzengineneuralattentionvariantname"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_AttentionVariantUsed; modules: neural_backbone; vendored: ggml+wgpu; library files calling: 0
    neuralattentionvariantused,
    "stzengineneuralattentionvariantused"
);

stub_native!(
    /// arguments 1:text, 2:num, 3:num, 4:num, 5:num -> num
    ///
    /// Zig: ring_NeuralVariantSet; modules: gpu_ops; vendored: wgpu; library files calling: 2
    neuralvariantset,
    "stzengineneuralvariantset"
);

stub_native!(
    /// arguments 1:text, 2:num, 3:num, 4:num -> num
    ///
    /// Zig: ring_NeuralVariantGet; modules: gpu_ops; vendored: wgpu; library files calling: 0
    neuralvariantget,
    "stzengineneuralvariantget"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_NeuralVariantClear; modules: gpu_ops; vendored: wgpu; library files calling: 0
    neuralvariantclear,
    "stzengineneuralvariantclear"
);

stub_native!(
    /// arguments 1:text -> num
    ///
    /// Zig: ring_GpuRuntimePath; modules: neural_gpu; vendored: wgpu; library files calling: 0
    neuralgpuruntimepath,
    "stzengineneuralgpuruntimepath"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_GpuSetThreshold; modules: neural_gpu; vendored: wgpu; library files calling: 0
    neuralgpusetthreshold,
    "stzengineneuralgpusetthreshold"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_GpuThreshold; modules: neural_gpu; vendored: wgpu; library files calling: 0
    neuralgputhreshold,
    "stzengineneuralgputhreshold"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_GpuState; modules: neural_gpu; vendored: wgpu; library files calling: 0
    neuralgpustate,
    "stzengineneuralgpustate"
);

stub_native!(
    /// arguments 1:num -> num
    ///
    /// Zig: ring_GpuCounter; modules: neural_gpu; vendored: wgpu; library files calling: 0
    neuralgpucounter,
    "stzengineneuralgpucounter"
);

stub_native!(
    /// arguments - -> num
    ///
    /// Zig: ring_GpuCountersReset; modules: neural_gpu; vendored: wgpu; library files calling: 0
    neuralgpucountersreset,
    "stzengineneuralgpucountersreset"
);
