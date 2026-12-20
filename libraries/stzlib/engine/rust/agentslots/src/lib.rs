//! stz_agentslots -- the agent slots and the tick loop that reads their mailboxes: the Rust twin of the engine's Zig
//! group softanzuter (engine/src/softanzuter.zig, agentloop.zig), renamed at its switch (SOFTANZUTER-NAME-01: the crate
//! agentslots, the library stz_agentslots.dll, the bridge names StzEngineAgentSlot*, with the Zig's StzEngineZuter*
//! names kept as aliases for one release). Its names are generated from `seam.decl` by stz_bridgegen. One library, two
//! modules, as the Zig DLL carries two bridges: the agent slots (`agentslots.rs`) and the loop (`agentloop.rs`).

pub mod agentloop;
pub mod agentslots;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: every name registered.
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
