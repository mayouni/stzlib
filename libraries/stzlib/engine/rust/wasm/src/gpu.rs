//! The gpu group's 26 exports.
//!
//! CARRIED EXACTLY: the host contract (gpu_host.zig: the numbers every host asks the engine for, and the hidden
//! shape's input) and the roof numbers (gpu_wgsl.zig's stz_gpu_roof_number) -- pure arithmetic, numbers crossing as
//! f64 as every export of this plane does.
//!
//! WAITING ON THE RUST GPU CRATE: the W->WGSL transpiler and its interpreter (gpu_wgsl.zig). Until it lands, the
//! exports that do work refuse with -1, the Zig's own refusal (wgsl_elementwise, spec_compile, spec_eval_masked,
//! spec_sanitize, roof_wgsl), and wgsl_error writes why; the queries about "the description compiled last" answer what
//! the Zig answers before any description is compiled (one float an element in and out, no atomics, no flops).

use crate::mem;

// ---- gpu_host.zig ----------------------------------------------------------------------------------------------------

const VERSION: u32 = 1;
const GROUP: usize = 256;
const MARGIN: usize = 256;
const DEFAULT_BAND: f64 = 0.000001;
const DEFAULT_REPS: usize = 7;
const PARAMS_HEAD: usize = 8;
const PARAMS_MAX: usize = 64;

fn groups(n: usize) -> usize {
    n.saturating_add(GROUP - 1) / GROUP
}

fn hidden_count(n: usize) -> usize {
    let mut b = n.saturating_mul(5) / 7;
    if b < 1 {
        b = 1;
    }
    if b > 1 && b % 2 == 0 {
        b -= 1;
    }
    b
}

fn hidden_len(len: usize, n: usize, nb: usize) -> usize {
    if n == 0 {
        return 1;
    }
    let h = len.saturating_mul(nb) / n;
    if h < 1 { 1 } else { h }
}

fn params_bytes(k: usize) -> usize {
    PARAMS_HEAD.saturating_add(k.saturating_mul(4)).min(PARAMS_MAX)
}

/// A whole double in [0, 2^64) as the integer it is, read from its bits (no float-to-integer cast).
fn whole_to_u64(t: f64) -> u64 {
    if t < 1.0 {
        return 0;
    }
    let bits = t.to_bits();
    let exp = i64::try_from((bits >> 52) & 0x7ff).unwrap_or(0) - 1075;
    let mant = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    if exp >= 0 {
        mant << u32::try_from(exp).unwrap_or(0).min(11)
    } else {
        mant >> u32::try_from(-exp).unwrap_or(63).min(63)
    }
}

/// @intFromFloat(@max(x, floor)): Zig's @max answers the floor for a NaN; the value truncated toward zero (exact for
/// whole values), held at usize's largest past it.
fn count(x: f64, floor: f64) -> usize {
    let v = if x > floor { x } else { floor };
    if !(v >= 0.0) {
        return 0;
    }
    let t = v.trunc();
    if t >= 18_446_744_073_709_551_615.0 {
        return usize::MAX;
    }
    usize::try_from(whole_to_u64(t)).unwrap_or(usize::MAX)
}

/// @floatFromInt for the answers below (exact below 2^53)
fn num(v: usize) -> f64 {
    v as f64
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_version() -> f64 {
    f64::from(VERSION)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_group() -> f64 {
    num(GROUP)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_margin() -> f64 {
    num(MARGIN)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_default_band() -> f64 {
    DEFAULT_BAND
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_default_reps() -> f64 {
    num(DEFAULT_REPS)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_groups(n: f64) -> f64 {
    num(groups(count(n, 0.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_hidden_count(n: f64) -> f64 {
    num(hidden_count(count(n, 0.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_hidden_len(len: f64, n: f64, nb: f64) -> f64 {
    num(hidden_len(count(len, 0.0), count(n, 0.0), count(nb, 0.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_params_bytes(k: f64) -> f64 {
    num(params_bytes(count(k, 0.0)))
}

/// The hidden shape's input: the tail of the visible one, reversed element by element (an element is its w floats,
/// kept in order), into dst; the floats written, 0 when w is 0.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_host_hidden_input(src: u32, len_floats: f64, w: f64, n: f64, nb: f64, dst: u32) -> f64 {
    let lf = count(len_floats, 0.0);
    let wi = count(w, 1.0);
    let nn = count(n, 1.0);
    let nbb = count(nb, 1.0);
    if wi == 0 {
        return 0.0;
    }
    let len = lf / wi;
    let hl = hidden_len(len, nn, nbb);
    let (s, d) = (mem::at::<f32>(src), mem::at_mut::<f32>(dst));
    for j in 0..hl {
        // e = len - 1 - j: a hidden length past the visible one reads before its start, as the Zig's index would
        let Some(e) = len.checked_sub(1).and_then(|x| x.checked_sub(j)) else { return 0.0 };
        for c in 0..wi {
            mem::write_f32(d, j * wi + c, mem::f32_at(s, e * wi + c));
        }
    }
    num(hl * wi)
}

// ---- gpu_wgsl.zig: the roof numbers ----------------------------------------------------------------------------------

const COPY_N: usize = 4 * 1024 * 1024;
const PEAK_CHAINS: usize = 16;
const PEAK_UNROLL: usize = 16;
const PEAK_THREADS: usize = 4096 * 256;
const PEAK_ROUNDS: u32 = 1024;

/// 0 the copy's floats, 1 the peak kernel's threads, 2 its rounds per unrolled loop, 3 its flops; 0 for another.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_roof_number(which: i32) -> f64 {
    match which {
        0 => num(COPY_N),
        1 => num(PEAK_THREADS),
        2 => f64::from(PEAK_ROUNDS / u32::try_from(PEAK_UNROLL).unwrap_or(1)),
        // PEAK_THREADS * PEAK_CHAINS * 2 rounds: 1,048,576 * 16 * 2 * 1024 = 34,359,738,368, exact in a double
        3 => num(PEAK_THREADS * PEAK_CHAINS * 2) * f64::from(PEAK_ROUNDS),
        _ => 0.0,
    }
}

// ---- gpu_wgsl.zig: the transpiler and the interpreter, waiting on the Rust gpu crate --------------------------------

const NOT_YET: &[u8] = b"the W->WGSL transpiler is not in the Rust stz.wasm yet: it waits on the Rust gpu crate (RUSTPORT-WASM-01)";

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_wgsl_elementwise(_spec: u32, _spec_len: usize, _out: u32, _out_cap: usize) -> i32 {
    -1
}

/// Why the last call refused, written into [out, out + cap): its length.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_wgsl_error(out: u32, out_cap: usize) -> i32 {
    let n = NOT_YET.len().min(out_cap);
    mem::write_bytes(mem::at_mut(out), &NOT_YET[..n]);
    i32::try_from(n).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_compile(_spec: u32, _spec_len: usize) -> i32 {
    -1
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn stz_gpu_spec_eval_masked(_ins: u32, _n_ins: i32, _lens: u32, _scalars: u32, _n_scalars: i32, _n: usize, _out: u32, _mask: u32) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_eval_flops() -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_width() -> f64 {
    1.0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_in_width(_k: i32) -> f64 {
    1.0
}

/// n times input k's width (1 before any description).
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_in_len(_k: i32, n: f64) -> f64 {
    n
}

/// n times the output's width (1 before any description, which is not atomic).
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_len(n: f64) -> f64 {
    n
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_atomic() -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_size() -> f64 {
    0.0
}

/// atomIdentity(.add), the operation before any description: 0
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_identity() -> f64 {
    0.0
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn stz_gpu_spec_sanitize(_ins: u32, _n_ins: i32, _lens: u32, _scalars: u32, _n_scalars: i32, _n: usize, _out: u32, _mask: u32) -> i32 {
    -1
}

/// The sanitizer's report: none, since no evaluation ran.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_sanitize_report(_out: u32, _cap: usize) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_roof_wgsl(_which: i32, _out: u32, _cap: usize) -> i32 {
    -1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_become_counts_as_zig_converts_them() {
        assert_eq!((count(f64::NAN, 1.0), count(-3.0, 0.0), count(2.9, 0.0), count(4096.0, 0.0)), (1, 0, 2, 4096));
        assert_eq!(count(9_007_199_254_740_993.0, 0.0), 9_007_199_254_740_992);
    }

    #[test]
    fn the_host_contract_pinned_as_gpu_host_zig_pins_it() {
        assert_eq!((stz_gpu_host_version(), stz_gpu_host_group(), stz_gpu_host_margin()), (1.0, 256.0, 256.0));
        assert_eq!((stz_gpu_host_default_band(), stz_gpu_host_default_reps()), (0.000001, 7.0));
        assert_eq!((stz_gpu_host_groups(0.0), stz_gpu_host_groups(256.0), stz_gpu_host_groups(257.0)), (0.0, 1.0, 2.0));
        // 5/7 of 100 is 71 (odd), of 14 is 10 -> 9 (odd), of 1 is 0 -> 1
        assert_eq!((stz_gpu_host_hidden_count(100.0), stz_gpu_host_hidden_count(14.0), stz_gpu_host_hidden_count(1.0)), (71.0, 9.0, 1.0));
        assert_eq!((stz_gpu_host_params_bytes(0.0), stz_gpu_host_params_bytes(3.0), stz_gpu_host_params_bytes(100.0)), (8.0, 20.0, 64.0));
        assert_eq!(stz_gpu_roof_number(3), 34_359_738_368.0);
        assert_eq!(stz_gpu_roof_number(2), 64.0);
    }
}
