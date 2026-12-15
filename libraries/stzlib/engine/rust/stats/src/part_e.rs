//! STATS-SPLIT-01 part (e), stzlib-rust batch 5, 2026-12-03: neighbours and embeddings with their GPU paths -- 61
//! names. k nearest neighbours and k-means over data or a resident data set (`cluster.zig`), the kNN classifier
//! (`knn.zig`), the approximate index (`ann.zig`), t-SNE (`tsne.zig`), trustworthiness, UMAP and its resident graph
//! (`umap.zig`), parametric t-SNE and UMAP and the decoder (`ptsne.zig`, `pumap.zig`, `decoder.zig`), and the wgpu
//! paths (`tsne_gpu.zig`, `umap_gpu.zig`, `kmeans_gpu.zig`) over stz_gpucore, the Rust port of `gpu.zig`, and
//! stz_gpuops, the shared port of the checker `gpu_verify.zig` (`device` names what the three share). Ported from
//! stzlib 9f08c4dec.
//!
//! One module per Zig file, each naming in its own header what it ports and where it differs from the Zig; the
//! support modules (`density`, `lbfgs`, `nn`, `similarity`, `calib`) are the Zig files the others import. `zmath` is
//! the one home of the transcendental functions (compiler_rt's `@exp`, `@log`, `@log2`, `@sin`, `@cos`, `@tan` and
//! Zig std's `expm1`, `tanh`, `atan`, `atan2`, `pow`), which every part of the group calls where its Zig does. This
//! file only wires them: seam.decl registers `part_e::<name>`, and each name is re-exported here from its module.

pub mod ann;
pub mod calib;
pub mod cluster;
pub mod decoder;
pub mod density;
pub mod device;
pub mod kmeans_gpu;
pub mod knn;
pub mod lbfgs;
pub mod nn;
pub mod ptsne;
pub mod pumap;
pub mod similarity;
pub mod trustworthiness;
pub mod tsne;
pub mod tsne_gpu;
pub mod umap;
pub mod umap_gpu;
/// The transcendental functions as the Zig library runs them (compiler_rt's and Zig std's), for every part of the group.
pub use stz_zmath as zmath;

// cluster.zig (5)
pub use cluster::{ClusterData, cluster_data_free, cluster_data_new, kmeans_run, knn_top_k, knn_top_k_on};
// knn.zig (4)
pub use knn::{KnnModel, knn_model_agreement, knn_model_classify, knn_model_free, knn_model_new};
// ann.zig (7)
pub use ann::{AnnIndex, ann_build, ann_count, ann_dim, ann_free, ann_recall, ann_search, ann_search_exact};
// tsne.zig (4), trustworthiness.zig (1)
pub use trustworthiness::embedding_trustworthiness;
pub use tsne::{local_radii_of_new, tsne, tsne_joint_p, tsne_transform};
// umap.zig (8)
pub use umap::{
    UmapGraph, umap, umap_graph_build, umap_graph_builds, umap_graph_free, umap_graph_info, umap_knn,
    umap_run_on_graph, umap_transform,
};
// ptsne.zig (2), pumap.zig (1), decoder.zig (1)
pub use decoder::embedding_decoder;
pub use ptsne::{ptsne, ptsne_transform};
pub use pumap::pumap;
// tsne_gpu.zig (9)
pub use tsne_gpu::{
    stats_gpu_first_error, stats_gpu_last_error, tsne_gpu_counter, tsne_gpu_counters_reset, tsne_gpu_joint_p,
    tsne_gpu_min_n, tsne_gpu_runtime_path, tsne_gpu_set_min_n, tsne_gpu_state,
};
// umap_gpu.zig (14)
pub use umap_gpu::{
    umap_gpu_counter, umap_gpu_counters_reset, umap_gpu_knn_min_n, umap_gpu_min_n, umap_gpu_set_knn_min_n,
    umap_gpu_set_min_n, umap_gpu_set_trust_min_n, umap_gpu_trust_min_n, umap_knn_foundry, umap_knn_foundry_result,
    umap_knn_variant_clear, umap_knn_variant_get, umap_knn_variant_name, umap_knn_variant_set,
};
// kmeans_gpu.zig (5)
pub use kmeans_gpu::{
    kmeans_gpu_counter, kmeans_gpu_counters_reset, kmeans_gpu_min_work, kmeans_gpu_run, kmeans_gpu_set_min_work,
};
