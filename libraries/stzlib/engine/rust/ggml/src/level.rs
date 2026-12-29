//! Which of the two copies of ggml's arithmetic runs (SUBSTRATE-CPU-SPEED-01).
//!
//! Every engine library is built for x86-64-v2, so it loads on a processor without AVX2. ggml's kernels are about four
//! times faster with AVX2, FMA and F16C, so build.rs compiles the files of src/ggml-cpu twice: for v2 under their own
//! names, and for v3 with `stz_v3_` before every name they define. A graph is planned and computed by one of the two,
//! chosen here once and kept until the program ends. The rest of ggml exists once and serves both.
//!
//! The two copies round differently (FMA rounds once where v2 rounds twice), as a Zig engine built for each level does.
//! `STZ_NEURAL_CPU=v2` in the environment keeps the v2 copy, to compare them or to repeat another machine's answer.

use crate::ffi::{GgmlCgraph, GgmlCplan, GgmlThreadpool, ggml_status};
use std::ffi::c_int;
use std::sync::OnceLock;

mod v2 {
    use super::*;
    unsafe extern "C" {
        pub fn ggml_graph_plan(cgraph: *const GgmlCgraph, n_threads: c_int, threadpool: *mut GgmlThreadpool) -> GgmlCplan;
        pub fn ggml_graph_compute(cgraph: *mut GgmlCgraph, cplan: *mut GgmlCplan) -> ggml_status;
    }
}

unsafe extern "C" {
    fn stz_v3_ggml_graph_plan(cgraph: *const GgmlCgraph, n_threads: c_int, threadpool: *mut GgmlThreadpool) -> GgmlCplan;
    fn stz_v3_ggml_graph_compute(cgraph: *mut GgmlCgraph, cplan: *mut GgmlCplan) -> ggml_status;
}

/// Whether this processor, and the system under it, have all of x86-64-v3.
fn has_v3() -> bool {
    use std::arch::is_x86_feature_detected as has;
    has!("avx") && has!("avx2") && has!("bmi1") && has!("bmi2") && has!("f16c") && has!("fma") && has!("lzcnt") && has!("movbe")
}

/// Whether the v3 copy runs: decided at the first graph, and the same from then on.
pub fn v3() -> bool {
    static V3: OnceLock<bool> = OnceLock::new();
    *V3.get_or_init(|| has_v3() && std::env::var_os("STZ_NEURAL_CPU").is_none_or(|v| v != "v2"))
}

/// The processor level of the copy that runs, by its full name: a record that holds it is read by people who do not know
/// this file.
pub fn name() -> &'static str {
    if v3() { "x86-64-v3" } else { "x86-64-v2" }
}

/// # Safety
/// ggml-cpu.h's: a graph built by this library's ggml.
pub unsafe fn ggml_graph_plan(cgraph: *const GgmlCgraph, n_threads: c_int, threadpool: *mut GgmlThreadpool) -> GgmlCplan {
    // SAFETY: the caller's promise; the v3 copy runs only where the processor has its instructions.
    unsafe {
        if v3() { stz_v3_ggml_graph_plan(cgraph, n_threads, threadpool) } else { v2::ggml_graph_plan(cgraph, n_threads, threadpool) }
    }
}

/// # Safety
/// ggml-cpu.h's: `cplan` was made for `cgraph` by `ggml_graph_plan`, its work buffer given.
pub unsafe fn ggml_graph_compute(cgraph: *mut GgmlCgraph, cplan: *mut GgmlCplan) -> ggml_status {
    // SAFETY: as above, and the plan came from the same copy, since the choice never changes.
    unsafe {
        if v3() { stz_v3_ggml_graph_compute(cgraph, cplan) } else { v2::ggml_graph_compute(cgraph, cplan) }
    }
}
