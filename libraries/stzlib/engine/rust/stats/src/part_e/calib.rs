//! A dispatch threshold of the one calibration store: a key, a measured default, and the resolution order OVERRIDE >
//! FILE > DEFAULT. Ported from `engine/src/calib.zig` at stzlib 9f08c4dec (its production code, lines 1-142): the
//! `Gate` that cluster.zig (`topk_gate`, "cpu.topk.par_min_work") and umap.zig (`knn_gate`,
//! "cpu.knn.allpairs_par_min_n") declare as file-level vars -- a `static Mutex<Gate>` each in Rust, which
//! `Gate::init` (a `const fn`) can build.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! THE FILE IS READ ONCE, BY `numeric::gate`. calib.zig's store is `stz_calibration.txt` in the working directory, its
//! first 16 KiB, `key = value` lines, `#` comments, at most 64 keys, a later line of a key replacing its value -- and
//! numeric.rs reads that file exactly so for the stats group's own gates. A Gate here asks numeric for its key rather
//! than keeping a second copy of the store; what it adds is the override a test sets and resets.
//!
//! Differences from the Zig:
//! * `Gate.value` (the gate's raw double) and `loadFromText` (filling the store from a text) are not carried: no code
//!   of part (e) calls them, and numeric's store answers a gate's size, not its double, and is filled from the file
//!   only. `lookup` and `ensureFileLoaded` are numeric's private `calibration()`;
//! * a key is compared as text where calib.zig compares a 64-bit Wyhash of it (two keys whose hashes collide would
//!   share a value in Zig; no gate key of the engine does);
//! * a value that is NaN (in the file, or an override) reads as 0, where Zig's @intFromFloat stops the host;
//! * `override` is a reserved word in Rust: the method is `r#override` (`gate.r#override(v)`).

use crate::numeric::{self, f64_of, index_of};

/// The calibration file, in the working directory.
pub const CALIB_FILE: &str = "stz_calibration.txt";

/// A dispatch threshold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    pub key: &'static [u8],
    pub def: f64,
    /// the overriding value, while `locked`
    pub cached: f64,
    /// set once the file (or the default) has answered
    pub resolved: bool,
    /// set by an override, cleared by `reset`
    pub locked: bool,
}

/// calib.zig's `valueUsize` of a double: 0 at or below 0 (and for NaN), every size from 2^63, else the whole part.
fn usize_of(v: f64) -> usize {
    if v.is_nan() || v <= 0.0 {
        return 0;
    }
    if v >= f64_of(usize::MAX >> 1) {
        return usize::MAX;
    }
    index_of(v.trunc()).unwrap_or(usize::MAX)
}

impl Gate {
    pub const fn init(key: &'static [u8], def: f64) -> Gate {
        Gate { key, def, cached: 0.0, resolved: false, locked: false }
    }

    /// The gate as a size: the override when one is set, else the file's value for the key, else the default.
    pub fn value_usize(&mut self) -> usize {
        if self.locked {
            return usize_of(self.cached);
        }
        self.resolved = true;
        numeric::gate(self.key, self.def)
    }

    /// Sets the gate whatever the file says, until `reset`.
    pub fn r#override(&mut self, v: f64) {
        self.cached = v;
        self.locked = true;
    }

    /// Sets the gate to a size; from 2^63 - 1 up, to the "effectively infinite" value that reads back as usize::MAX.
    pub fn override_usize(&mut self, v: usize) {
        if v >= usize::MAX >> 1 {
            self.r#override(f64_of(usize::MAX >> 1));
        } else {
            self.r#override(f64_of(v));
        }
    }

    /// Clears the override: the gate reads the file (or its default) again.
    pub fn reset(&mut self) {
        self.locked = false;
        self.resolved = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_order_override_then_default() {
        // no calibration file sets this key, so the default answers
        let mut g = Gate::init(b"test.some_gate", 1234.0);
        assert_eq!(g.value_usize(), 1234);
        assert!(g.resolved);
        g.r#override(42.0);
        assert_eq!(g.value_usize(), 42);
        g.reset();
        assert!(!g.locked && !g.resolved);
        assert_eq!(g.value_usize(), 1234);
    }

    #[test]
    fn usize_round_trip_including_the_huge_sentinel() {
        let mut g = Gate::init(b"test.usize_gate", 4096.0);
        assert_eq!(g.value_usize(), 4096);
        g.override_usize(usize::MAX); // the force-serial idiom
        assert!(g.value_usize() > (1usize << 60));
        assert_eq!(g.value_usize(), usize::MAX);
        g.override_usize(16);
        assert_eq!(g.value_usize(), 16);
        g.r#override(-3.0);
        assert_eq!(g.value_usize(), 0);
        g.r#override(f64::NAN);
        assert_eq!(g.value_usize(), 0);
        g.r#override(7.9);
        assert_eq!(g.value_usize(), 7);
    }

    #[test]
    fn a_gate_can_sit_in_a_static() {
        static GATE: std::sync::Mutex<Gate> = std::sync::Mutex::new(Gate::init(b"test.static_gate", 8_000_000.0));
        let mut g = GATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(g.value_usize(), 8_000_000);
    }
}
