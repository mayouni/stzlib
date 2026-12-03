//! stz_testoor -- the Rust twin of the engine's testoor group (`engine/src/testoor.zig` and its modules,
//! `ring_bridge_testoor.zig`, `stz_testoor_entry.zig`), behind the seam Haro loads the Zig library through.
//!
//! Ported in five units (TESTOOR-SPLIT-01); all 14 names are registered from unit T1, and a name whose unit is not
//! yet ported refuses (`testoor.rs`). The names are generated from `seam.decl` by stz_bridgegen, but for nodehit and
//! nodehitid, which take one argument or two and are written by hand (`native.rs`).
//!
//! The modules follow the Zig files: `text` (testoor_text.zig), `json` (testoor_json.zig), `clock`
//! (testoor_clock.zig), `counters` (testoor_counters.zig), `routes` (testoor_routes.zig), `api` (testoor_api.zig);
//! from unit T2, `domain` (testoor_domain.zig) and `property` (testoor_property.zig); from unit T3, `graph`
//! (testoor_graph.zig), `diff` (testoor_diff.zig) and `harograph` (testoor_harograph.zig, the parts impact reads); from
//! unit T4, `verdict` (testoor_verdict.zig), `promises` (testoor_promises.zig), `perception` (testoor_perception.zig, the
//! marks) and `logbook` (testoor_logbook.zig, one tour's record).

pub mod api;
pub mod clock;
pub mod counters;
pub mod diff;
pub mod domain;
pub mod graph;
pub mod harograph;
pub mod json;
pub mod logbook;
pub mod native;
pub mod perception;
pub mod promises;
pub mod property;
pub mod routes;
pub mod testoor;
pub mod text;
pub mod verdict;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: the 14 names registered.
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
