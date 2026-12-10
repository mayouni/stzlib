//! The gpu group's 26 exports, wired as stz_wasm_entry.zig wires gpu_host.zig and gpu_wgsl.zig into stz.wasm.
//!
//! * THE TRANSPILER AND THE INTERPRETER are stz_wgsl's -- the crate stz_gpu.dll re-exports, so the browser and the
//!   native engine author and evaluate kernels with ONE Rust source, as the Zig compiles one gpu_wgsl.zig into both:
//!   wgsl_elementwise, wgsl_error, roof_wgsl and roof_number from `wgsl`; spec_compile, spec_eval_masked,
//!   spec_sanitize, sanitize_report and the readers of the description compiled last from `wgsl_interp`. What is
//!   here is the C entry's own work: the page's offsets made into slices, and an answer written into the room the
//!   page gave, cut as the Zig's Cursor cuts it (whole, or nothing).
//! * THE HOST CONTRACT (gpu_host.zig: the numbers every host asks the engine for, and the hidden shape's input) is
//!   carried here exactly -- pure arithmetic, numbers crossing as f64 as every export of this plane does.
//!
//! Differences from the Zig's column, beyond the crate's own (an array at offset 0 reads as empty):
//! * a refusal sentence is kept whole, as stz_wgsl keeps it: wgsl_error writes up to the room given, where the Zig's
//!   256-byte slot leaves the error EMPTY for a sentence longer than that (wgsl.rs, its head);
//! * spec_eval_masked and spec_sanitize evaluate into a copy of the output (and of the mask) and write it back when
//!   the evaluation ends, so an output that overlaps an input reads the input as it was before the call, where the
//!   Zig, writing in place, would read its own writes.

use crate::mem;
use stz_wgsl::{wgsl, wgsl_interp};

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

// ---- gpu_wgsl.zig: the transpiler, the interpreter and the roofs, from stz_wgsl --------------------------------------

/// `text` written into [out, out + cap) when all of it fits, as the Zig's Cursor writes into out[0..cap]: its
/// length, or None (nothing written) when it does not fit.
fn put_whole(text: &[u8], out: u32, cap: usize) -> Option<i32> {
    if text.len() > cap {
        return None;
    }
    mem::write_bytes(mem::at_mut(out), text);
    i32::try_from(text.len()).ok()
}

/// Transpile the spec at [spec, spec + spec_len) into WGSL, written at out: its length, or -1 with the reason in
/// stz_gpu_wgsl_error (and "kernel too large for the output buffer" when it passes out_cap).
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_wgsl_elementwise(spec: u32, spec_len: usize, out: u32, out_cap: usize) -> i32 {
    let Ok(kernel) = wgsl::transpile(mem::bytes(mem::at(spec), spec_len)) else { return -1 };
    put_whole(&kernel, out, out_cap).unwrap_or_else(|| {
        let _ = wgsl::fail::<()>(b"kernel too large for the output buffer".to_vec());
        -1
    })
}

/// Why the last transpile or compile refused, written into [out, out + cap): its length.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_wgsl_error(out: u32, out_cap: usize) -> i32 {
    let e = wgsl::last_error();
    let n = e.len().min(out_cap);
    mem::write_bytes(mem::at_mut(out), &e[..n]);
    i32::try_from(n).unwrap_or(0)
}

/// Compile the spec into the interpreter's one program: 0 ready, -1 with the reason in stz_gpu_wgsl_error.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_compile(spec: u32, spec_len: usize) -> i32 {
    match wgsl_interp::spec_compile(mem::bytes(mem::at(spec), spec_len)) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

/// The arguments of an evaluation, as the Zig's C entry reads them: n_ins u32 offsets of f32 arrays at ins, their
/// lengths (n_ins f64) at lens, the scalars (f32) at scalars, n elements; the output at out holds the region the
/// description compiled last writes (its counters when atomic, else n times its width), the mask at mask n bytes (0:
/// none). The output and the mask are copies, written back by `finish`.
struct Eval<'a> {
    ins: Vec<std::borrow::Cow<'a, [f32]>>,
    lens: Vec<f64>,
    scalars: Vec<f32>,
    n: usize,
    out: Vec<f32>,
    mask: Option<Vec<u8>>,
}

impl Eval<'_> {
    /// None for a count the Zig refuses before it reads anything: a negative one, or more inputs than a description
    /// declares (MAX_VECS), which can never equal the compiled program's.
    fn read(ins: u32, n_ins: i32, lens: u32, scalars: u32, n_scalars: i32, n: usize, out: u32, mask: u32) -> Option<Self> {
        let ni = usize::try_from(n_ins).ok().filter(|&k| k <= wgsl::MAX_VECS)?;
        let ns = usize::try_from(n_scalars).ok()?;
        let offsets = mem::copy_u32s(mem::at(ins), ni);
        let lens = mem::copy_f64s(mem::at(lens), ni);
        // input k is read as far as its length says, as the Zig reads it (`i < lens[k]`, else 0)
        let ins = offsets
            .iter()
            .zip(&lens)
            .map(|(&o, &l)| mem::f32s(mem::at(o), stz_gpunum::cut_usize(l, "length").unwrap_or(0)))
            .collect();
        // the program reads its declared scalars, at most MAX_SCALARS: so many are enough to tell the count's check
        let scalars = mem::copy_f32s(mem::at(scalars), ns.min(wgsl::MAX_SCALARS));
        let region = if wgsl_interp::out_atomic() {
            wgsl_interp::out_size()
        } else {
            n.saturating_mul(stz_gpunum::cut_usize(wgsl_interp::out_width(), "width").unwrap_or(1))
        };
        let out = mem::copy_f32s(mem::at(out), region);
        let mask = (mask != 0).then(|| mem::copy_bytes(mem::at(mask), n));
        Some(Eval { ins, lens, scalars, n, out, mask })
    }

    /// The output and the mask written back where the page gave them, once the inputs' views are dropped.
    fn finish(self, out: u32, mask: u32) {
        let Eval { ins, out: values, mask: written, .. } = self;
        drop(ins);
        mem::write_f32s(mem::at_mut(out), &values);
        if let Some(m) = written {
            mem::write_bytes(mem::at_mut(mask), &m);
        }
    }
}

/// Evaluate the compiled spec over n elements: 0, or -1 (nothing compiled, wrong counts, a fault). An element the
/// guard refuses is left NaN and its mask byte 0.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn stz_gpu_spec_eval_masked(ins: u32, n_ins: i32, lens: u32, scalars: u32, n_scalars: i32, n: usize, out: u32, mask: u32) -> i32 {
    let Some(mut e) = Eval::read(ins, n_ins, lens, scalars, n_scalars, n, out, mask) else { return -1 };
    let views: Vec<&[f32]> = e.ins.iter().map(|c| c.as_ref()).collect();
    let r = wgsl_interp::spec_eval_masked(&views, &e.lens, &e.scalars, e.n, &mut e.out, e.mask.as_deref_mut());
    drop(views);
    e.finish(out, mask);
    if r.is_ok() { 0 } else { -1 }
}

/// The operations the last evaluation executed, loops included.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_eval_flops() -> f64 {
    wgsl_interp::eval_flops()
}

/// The floats per element of the output, in the description compiled last (1 before any).
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_width() -> f64 {
    wgsl_interp::out_width()
}

/// The floats per element of input k (from 0); 1 outside the inputs.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_in_width(k: i32) -> f64 {
    wgsl_interp::in_width(i64::from(k))
}

/// The floats input k must hold for n elements: n times its width.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_in_len(k: i32, n: f64) -> f64 {
    n * wgsl_interp::in_width(i64::from(k))
}

/// The floats the output's region holds for n elements: its counters when atomic, else n times its width.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_len(n: f64) -> f64 {
    wgsl_interp::out_len(n)
}

/// 1 when the output is atomic counters, 0 when not.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_atomic() -> f64 {
    if wgsl_interp::out_atomic() { 1.0 } else { 0.0 }
}

/// The counters' count (0 when the output is not atomic).
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_size() -> f64 {
    stz_gpunum::f64_of_usize(wgsl_interp::out_size())
}

/// The counters' starting value: the identity of the description's atomic operation (0 for add, before any).
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_spec_out_identity() -> f64 {
    f64::from(wgsl_interp::out_identity())
}

/// The same evaluation with the sanitizer watching: the defect kinds found (0: clean), or -1 when the evaluation
/// refused. The findings are cleared first, refused or not, as the Zig clears them.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn stz_gpu_spec_sanitize(ins: u32, n_ins: i32, lens: u32, scalars: u32, n_scalars: i32, n: usize, out: u32, mask: u32) -> i32 {
    let Some(mut e) = Eval::read(ins, n_ins, lens, scalars, n_scalars, n, out, mask) else {
        wgsl_interp::sanitize_clear();
        return -1;
    };
    let views: Vec<&[f32]> = e.ins.iter().map(|c| c.as_ref()).collect();
    let r = wgsl_interp::spec_sanitize(&views, &e.lens, &e.scalars, e.n, &mut e.out, e.mask.as_deref_mut());
    drop(views);
    e.finish(out, mask);
    r.unwrap_or(-1)
}

/// The last sanitized run, one sentence a line, written into [out, out + cap) line by line while each fits -- the
/// Zig's Cursor writes nothing more once one line does not: the bytes written.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_sanitize_report(out: u32, cap: usize) -> i32 {
    let report = wgsl_interp::sanitize_report();
    let mut w = wgsl::Cursor::new(cap);
    for line in report.split_inclusive(|&c| c == b'\n') {
        w.put(line);
    }
    put_whole(w.items(), out, cap).unwrap_or(0)
}

/// The roof kernels' texts: 0 the copy kernel, 1 the peak kernel, written at out when it fits in cap; its length, or
/// -1 (another kernel, or no room).
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_roof_wgsl(which: i32, out: u32, cap: usize) -> i32 {
    wgsl::roof_wgsl(which).and_then(|s| put_whole(s.as_bytes(), out, cap)).unwrap_or(-1)
}

/// 0 the copy's floats, 1 the peak kernel's threads, 2 its rounds per unrolled loop, 3 its flops; 0 for another.
#[unsafe(no_mangle)]
pub extern "C" fn stz_gpu_roof_number(which: i32) -> f64 {
    wgsl::roof_number(which)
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
