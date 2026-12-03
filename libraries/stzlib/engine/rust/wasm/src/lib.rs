//! stz_wasm -- the Rust twin of stz.wasm, the engine's web edge (engine/src/stz_wasm_entry.zig at stzlib 9f08c4dec,
//! built by build.zig's `wasm` step): the engine's differential compute as a freestanding wasm32 module for the
//! browser, NOT a Haro library. It registers no name with Haro; its seam is its exports, the C functions the
//! emulator's stz.js and the pages call by name, with scalars by value and arrays as offsets into the linear memory
//! JavaScript owns (imported). RUSTPORT-WASM-01.
//!
//! THE EXPORTS: the 123 of the Zig module built with every group -- the 85 stz_wasm_entry.zig exports itself (the
//! marshalling heap and abi version, and each group's wrappers), and the 38 C-ABI functions solver.zig, numtheory.zig
//! and pattern.zig export of their own (`pub export fn stz_solver_...`), which the Zig module carries because it is
//! linked with `rdynamic`. tools/wasm_exports.haro compares the two modules' exports.
//!
//! THE GROUPS are cargo features, in place of `-Dwasm-groups`: an off group's code is not compiled and its exports
//! do not exist, as in the Zig. Where they come from:
//! * solver, numtheory, pattern: the committed Rust ports (engine/rust/{solver,numtheory,pattern}/src/*.rs), compiled
//!   in by path; what those ports left out because Haro registers no name for it -- the polynomial evaluation and the
//!   five sequence tests -- is carried here from solver.zig and pattern.zig;
//! * aggregation: stz_wasm_entry.zig's own (a mean and a sum over a marshalled array);
//! * graph: graph.zig's C ABI, carried here (a graph is a pointer the page holds, nodes are numbered, the components
//!   are written as labels) -- the Rust graph crate ports the Haro surface over handles, another API;
//! * gpu: the host contract (gpu_host.zig) and the roof numbers, carried here exactly; the W->WGSL transpiler and its
//!   interpreter wait on the Rust gpu crate, and until it lands their exports refuse (-1) or answer what the Zig
//!   answers before any description is compiled;
//! * sound: waits on the Rust sound crate; until it lands its exports refuse (-1), or answer the Zig's answer for
//!   nothing there (0 frames, 0 instruments, -1 for an instrument out of range).
//!
//! Differences from the Zig column: an array at offset 0 with a length is read as empty and nothing is written there
//! (stz_alloc answers 0 for "no room", never for a block; Rust cannot read through a null pointer); a sum that passes
//! the address space answers "no room" where the Zig wraps.

mod heap;
mod mem;

#[cfg(feature = "aggregation")]
mod aggregate;
#[cfg(feature = "gpu")]
mod gpu;
#[cfg(feature = "graph")]
mod graph;
#[cfg(feature = "numtheory")]
mod nt;
#[cfg(feature = "pattern")]
mod pat;
#[cfg(feature = "solver")]
mod solve;
#[cfg(feature = "sound")]
mod sound;

/// The committed solver port, as the native stz_solver library carries it.
#[cfg(feature = "solver")]
#[allow(dead_code)]
#[path = "../../solver/src/solver.rs"]
mod solver_port;

/// The committed numtheory port.
#[cfg(feature = "numtheory")]
#[allow(dead_code)]
#[path = "../../numtheory/src/numtheory.rs"]
mod numtheory_port;

/// The committed pattern port.
#[cfg(feature = "pattern")]
#[allow(dead_code)]
#[path = "../../pattern/src/pattern.rs"]
mod pattern_port;
