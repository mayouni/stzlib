//! Outlier ejection per host, ported from the outlier part of `engine/src/resilience.zig` at stzlib 9f08c4dec -- the
//! part ring_bridge_http.zig registers, so that these names and the HTTP client share one registry, as in Zig.
//!
//! A process-wide registry keyed by host counts consecutive failures; once a host reaches the threshold (10) it is
//! ejected for the cooldown (30,000 ms), then readmitted with a fresh count. A success clears the count and any
//! ejection. The latency a record carries is kept for a later refinement and changes nothing, as in Zig.
//!
//! Difference from the Zig column, recorded in the batch report: the cooldown runs on the monotonic clock
//! (resilience.zig reads the wall clock, which a change of the system's time moves).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
enum Ejected {
    No,
    Until(Instant),
    /// a cooldown past what the clock can add: ejected until a success or a reset
    Forever,
}

#[derive(Clone, Copy)]
struct Outlier {
    consecutive_failures: u32,
    ejected: Ejected,
}

struct Registry {
    map: Option<HashMap<Vec<u8>, Outlier>>,
    threshold: u32,
    cooldown_ms: u64,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { map: None, threshold: 10, cooldown_ms: 30_000 });

fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|p| p.into_inner())
}

/// Sets the ejection threshold (consecutive failures) and the cooldown (ms); a 0 leaves that one unchanged.
pub fn config(threshold: u32, cooldown_ms: u64) {
    let mut r = registry();
    if threshold != 0 {
        r.threshold = threshold;
    }
    if cooldown_ms != 0 {
        r.cooldown_ms = cooldown_ms;
    }
}

/// Records the outcome of a call to `host`: ok != 0 clears the run and any ejection; ok == 0 counts a failure and
/// ejects at the threshold.
pub fn record(host: &[u8], ok: i32, _latency_ms: f64) {
    let mut r = registry();
    let threshold = r.threshold;
    let cooldown = r.cooldown_ms;
    let map = r.map.get_or_insert_with(HashMap::new);
    let e = map.entry(host.to_vec()).or_insert(Outlier { consecutive_failures: 0, ejected: Ejected::No });
    if ok != 0 {
        e.consecutive_failures = 0;
        e.ejected = Ejected::No;
    } else {
        e.consecutive_failures += 1;
        if e.consecutive_failures >= threshold {
            e.ejected = match Instant::now().checked_add(Duration::from_millis(cooldown)) {
                Some(t) => Ejected::Until(t),
                None => Ejected::Forever,
            };
        }
    }
}

/// 1 while `host` is ejected, else 0. Once the cooldown has passed the host is readmitted with a fresh count.
pub fn should_eject(host: &[u8]) -> i32 {
    let mut r = registry();
    let map = r.map.get_or_insert_with(HashMap::new);
    let Some(e) = map.get_mut(host) else { return 0 };
    match e.ejected {
        Ejected::No => 0,
        Ejected::Forever => 1,
        Ejected::Until(t) => {
            if Instant::now() >= t {
                e.ejected = Ejected::No;
                e.consecutive_failures = 0;
                0
            } else {
                1
            }
        }
    }
}

/// Clears every state of `host`.
pub fn reset(host: &[u8]) {
    let mut r = registry();
    let map = r.map.get_or_insert_with(HashMap::new);
    if let Some(e) = map.get_mut(host) {
        *e = Outlier { consecutive_failures: 0, ejected: Ejected::No };
    }
}
