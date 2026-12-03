//! The aggregation group, as stz_wasm_entry.zig writes it (self-contained): a marshalled f64 array reduced to one
//! number, summed left to right in its order.

use crate::mem;

fn sum(ptr: *const f64, len: usize) -> f64 {
    let mut total = 0.0;
    for i in 0..len {
        total += mem::f64_at(ptr, i);
    }
    total
}

/// The mean of the `len` doubles at `ptr`; 0 for none.
#[unsafe(no_mangle)]
pub extern "C" fn stz_mean(ptr: u32, len: usize) -> f64 {
    if len == 0 {
        return 0.0;
    }
    // @floatFromInt(len): exact below 2^53, as Zig's
    sum(mem::at(ptr), len) / len as f64
}

/// The sum of the `len` doubles at `ptr`.
#[unsafe(no_mangle)]
pub extern "C" fn stz_sum(ptr: u32, len: usize) -> f64 {
    sum(mem::at(ptr), len)
}
