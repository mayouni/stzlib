//! The four functions the library registers, as `ring_bridge_testsrv.zig` writes them: the engine door's test probe
//! (SECURITY-R18b) and the loopback HTTP server's start and stop.

use crate::{seclog_door, testserver};

/// A model-shaped call from this library, writing its record through the engine door without passing any Haro
/// function: 1 when the record was written, 0 when it was missed.
pub fn door_probe(subject: &[u8], what: &[u8]) -> i32 {
    if seclog_door::record_fact(b"model.call", b"stzEngineDoorProbe", subject, b"", what) { 1 } else { 0 }
}

/// The calls of this library whose record could not be written.
pub fn door_missed() -> u64 {
    seclog_door::missed_count()
}

/// Starts the loopback server on 127.0.0.1:`port` (0 = a port the system chooses): the port bound, or -1.
pub fn server_start(port: u16) -> i32 {
    testserver::server_start(port)
}

/// Stops the loopback server; nothing when none runs.
pub fn server_stop() {
    testserver::server_stop();
}
