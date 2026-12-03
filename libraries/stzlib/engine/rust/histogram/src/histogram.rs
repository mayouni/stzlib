//! The histogram of the group, from the shared crate stz_histcore: stz_perf makes histograms of the same type, and
//! stzLatencyHistogram.haro hands them to these natives (RUSTPORT-SHAREDOBJECT-01), so both libraries take the type
//! from one crate and a handle of either is the same kind of object.

pub use stz_histcore::*;
