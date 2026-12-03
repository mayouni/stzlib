//! The eight functions of Kissat 4.0.4 the group calls, declared by hand from `vendor/kissat/src/kissat.h` (the
//! declarations sat.zig writes as `extern fn`). Kissat is compiled from the vendored sources by build.rs, as build.zig's
//! `addKissat` compiles it at stzlib 9f08c4dec, and linked statically.

use std::ffi::{c_char, c_int, c_uint};

/// Kissat's solver, opaque: only ever behind a pointer Kissat made.
#[repr(C)]
pub struct Kissat {
    _private: [u8; 0],
}

unsafe extern "C" {
    /// A new solver, or null when it could not be made.
    pub fn kissat_init() -> *mut Kissat;
    /// Frees a solver.
    pub fn kissat_release(solver: *mut Kissat);
    /// Adds one literal of the clause being built; 0 ends the clause.
    pub fn kissat_add(solver: *mut Kissat, lit: c_int);
    /// Solves: 10 satisfiable, 20 unsatisfiable, 0 stopped.
    pub fn kissat_solve(solver: *mut Kissat) -> c_int;
    /// After 10: the literal when it is true, its negation when false, 0 when it may take either value.
    pub fn kissat_value(solver: *mut Kissat, lit: c_int) -> c_int;
    /// Sets the flag a running solve polls, from any thread.
    pub fn kissat_terminate(solver: *mut Kissat);
    /// Stops the next solve after this many conflicts.
    pub fn kissat_set_conflict_limit(solver: *mut Kissat, limit: c_uint);
    /// The version, a static text.
    pub fn kissat_version() -> *const c_char;
}
