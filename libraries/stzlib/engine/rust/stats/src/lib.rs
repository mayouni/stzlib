//! stz_stats -- the Rust twin of the engine's stats group (`engine/src/stz_stats_entry.zig`, `ring_bridge_stats.zig`
//! and the 47 Zig files they reach), behind the seam Haro loads the Zig library through.
//!
//! The group is too large for one port, so STATS-SPLIT-01 cuts it in five parts, one module each; all 205 names are
//! ported, and the five parts passed the stats guard on one build (Rust 505 + 178 + 149 + 430, the device scene
//! included).
//!
//! * `numeric` -- the arithmetic every part shares (THE summation, THE variance convention, the percentile, the
//!   calibration gates), ported once from stats.zig and calib.zig;
//! * `lists` -- list arguments and list answers for the hand-written natives, until the seam has list types;
//! * `part_a` -- descriptive statistics and the number buffer (54 names);
//! * `part_b` -- special functions, hypothesis tests, Tukey (42 names);
//! * `part_c` -- optimisation and models (24 names);
//! * `part_d` -- linear algebra and signal (24 names);
//! * `part_e` -- neighbours and embeddings, with their GPU paths (61 names).
//!
//! And one module the Zig never had (engine/rust/PORTING.md section 5): `ode`, a system of ordinary differential
//! equations solved by Dormand-Prince 5(4) on part (c)'s tapes (8 names, RUST-ODE-SEAM-01, by stzlib-math).
//! And `complexfn`, the complex logarithm, exponential, square root and power under a written branch-cut policy
//! (4 names, MATH-BRANCH-CUT-01, by stzlib-math), then the trigonometric and hyperbolic functions and their inverses
//! under the same policy (12 names, MATH-TRIG-CUT-01, by stzlib-math).

pub mod lanes;
pub mod lists;
pub mod numeric;
pub mod part_a;
pub mod part_b;
pub mod part_c;
pub mod part_d;
pub mod part_e;
/// RUST-ODE-SEAM-01: a call the Zig never had, written by the group's owning desk (PORTING.md section 5).
pub mod ode;
/// MATH-BRANCH-CUT-01 and MATH-TRIG-CUT-01: calls the Zig never had, written by the group's owning desk
/// (PORTING.md section 5).
pub mod complexfn;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 205 names registered, and the 8 of `ode` and 16 of `complexfn` the Zig never had.
///
/// # Safety
/// `host` is the table Haro hands every engine library, valid for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rpp_init(host: *const stz_seam::HostApi) -> c_int {
    // SAFETY: host is Haro's table, as this function's contract says.
    unsafe { stz_seam::init(host, &bridge::NATIVES) }
}

/// The ABI version this library speaks; Haro refuses a library that names a later one than its own.
#[unsafe(no_mangle)]
pub extern "C" fn rpp_abi_version() -> u32 {
    stz_seam::ABI_VERSION
}
