//! The host contract's numbers: engine/src/gpu_host.zig at stzlib 9f08c4dec (GL0), part B of GPU-SPLIT-01.
//! In stz_wgsl (the pure crate) since GPUOPS-SHARED-01, so the three places that read the contract read ONE source:
//! stz_gpu (which re-exports this module as `gpu_host`), the shared checker stz_gpuops, and the browser build.
//!
//! A kernel written in the spec language is run by a HOST (the checker, the library's face, the browser page, a later
//! language's runtime); the handful of numbers every host used to derive for itself -- the NaN margin, the workgroup
//! count, the hidden shape's size and data, the default band -- are defined once, here, and every host asks. Pure: no
//! state, no device.
//!
//! Numbers cross as doubles, as the Zig's C functions take them: a negative is read as 0 (and NaN, which `@max` sets
//! aside, as 0 too), a fraction is cut toward zero. Where the Zig stops the host -- a value past a size, an infinity,
//! a product that overflows a size, a hidden shape longer than its input -- this answers Err with the reason, which
//! the native refuses with.

use stz_gpunum::{cut_usize, f64_of_usize};

/// Bumped when a number or a rule below changes.
pub const VERSION: u32 = 1;
/// Threads in a group: the transpiler writes @workgroup_size(256).
pub const GROUP: usize = 256;
/// Floats of NaN after the output's region.
pub const MARGIN: usize = 256;
/// The checker's default allowed difference per element, and its timed repetitions.
pub const DEFAULT_BAND: f64 = 0.000001;
pub const DEFAULT_REPS: usize = 7;
/// The params uniform: a u32 n, a u32 pad, then each scalar as an f32; 64 bytes at most (14 scalars).
pub const PARAMS_HEAD: usize = 8;
pub const PARAMS_MAX: usize = 64;

fn overflow(what: &str) -> String {
    format!("{what} passes the largest size of this machine (the Zig stops the host there)")
}

// Each rule below is written once, over the sum or product it starts from. A host that can refuse (the native
// library, through the seam) asks the plain name, which answers Err where that sum or product passes a size; a host
// that cannot (the browser build's C exports, which answer a number and nothing else) asks the `_sat` name, which
// holds the sum or product at the largest size.

fn groups_of(n_plus: usize) -> usize {
    n_plus / GROUP
}

fn hidden_count_of(n5: usize) -> usize {
    let mut b = n5 / 7;
    if b < 1 {
        b = 1;
    }
    if b > 1 && b % 2 == 0 {
        b -= 1;
    }
    b
}

fn hidden_len_of(product: usize, n: usize) -> usize {
    let h = product / n;
    if h < 1 { 1 } else { h }
}

/// Workgroups to run n elements: one thread each, GROUP to a group.
pub fn groups(n: usize) -> Result<usize, String> {
    n.checked_add(GROUP - 1).map(groups_of).ok_or_else(|| overflow("n + 255"))
}

/// `groups` for a host that cannot refuse.
pub fn groups_sat(n: usize) -> usize {
    groups_of(n.saturating_add(GROUP - 1))
}

/// The hidden shape's element count for a visible n: five sevenths, at least one, and ODD when above one.
pub fn hidden_count(n: usize) -> Result<usize, String> {
    n.checked_mul(5).map(hidden_count_of).ok_or_else(|| overflow("n * 5"))
}

/// `hidden_count` for a host that cannot refuse.
pub fn hidden_count_sat(n: usize) -> usize {
    hidden_count_of(n.saturating_mul(5))
}

/// How many elements of an input of `len` the hidden shape (nb of n) keeps.
pub fn hidden_len(len: usize, n: usize, nb: usize) -> Result<usize, String> {
    if n == 0 {
        return Ok(1);
    }
    len.checked_mul(nb).map(|p| hidden_len_of(p, n)).ok_or_else(|| overflow("len * nb"))
}

/// `hidden_len` for a host that cannot refuse.
pub fn hidden_len_sat(len: usize, n: usize, nb: usize) -> usize {
    if n == 0 {
        return 1;
    }
    hidden_len_of(len.saturating_mul(nb), n)
}

/// The hidden shape's input: the TAIL of the visible one, REVERSED, element by element (an element of a vecN input is
/// its N floats, kept in order). `src` holds src.len() / w elements. The Zig writes into a destination of
/// hiddenLen(...) * w floats and answers 0 when the one it is given is shorter; this answers the floats themselves,
/// and an Err where the Zig stops the host: a hidden shape longer than the input (its element index runs below 0).
pub fn hidden_input(src: &[f32], w: usize, n: usize, nb: usize) -> Result<Vec<f32>, String> {
    if w == 0 {
        return Ok(Vec::new());
    }
    let len = src.len() / w;
    let hl = hidden_len(len, n, nb)?;
    if hl > len {
        return Err(format!(
            "the hidden shape keeps {hl} elements of an input of {len}, and its tail runs past the input's first element \
             (the Zig stops the host there)"
        ));
    }
    let mut dst = Vec::with_capacity(hl.saturating_mul(w));
    for j in 0..hl {
        let e = len - 1 - j;
        dst.extend_from_slice(&src[e * w..e * w + w]);
    }
    Ok(dst)
}

/// Bytes of the params uniform for k scalars.
pub fn params_bytes(k: usize) -> usize {
    k.saturating_mul(4).saturating_add(PARAMS_HEAD).min(PARAMS_MAX)
}

/// A count as the Zig's C functions read one: `@intFromFloat(@max(x, floor))`, NaN being set aside by `@max`.
pub fn count_of(x: f64, floor: f64, what: &str) -> Result<usize, String> {
    cut_usize(x.max(floor), what)
}

// ---------------------------------------------------------------- the C ABI's functions (numbers cross as doubles)

pub fn stz_gpu_host_version() -> f64 {
    f64::from(VERSION)
}
pub fn stz_gpu_host_group() -> f64 {
    f64_of_usize(GROUP)
}
pub fn stz_gpu_host_margin() -> f64 {
    f64_of_usize(MARGIN)
}
pub fn stz_gpu_host_default_band() -> f64 {
    DEFAULT_BAND
}
pub fn stz_gpu_host_default_reps() -> f64 {
    f64_of_usize(DEFAULT_REPS)
}
pub fn stz_gpu_host_groups(n: f64) -> Result<f64, String> {
    Ok(f64_of_usize(groups(count_of(n, 0.0, "n")?)?))
}
pub fn stz_gpu_host_hidden_count(n: f64) -> Result<f64, String> {
    Ok(f64_of_usize(hidden_count(count_of(n, 0.0, "n")?)?))
}
pub fn stz_gpu_host_hidden_len(len: f64, n: f64, nb: f64) -> Result<f64, String> {
    let l = count_of(len, 0.0, "len")?;
    let nn = count_of(n, 0.0, "n")?;
    let nbb = count_of(nb, 0.0, "nb")?;
    Ok(f64_of_usize(hidden_len(l, nn, nbb)?))
}
pub fn stz_gpu_host_params_bytes(k: f64) -> Result<f64, String> {
    Ok(f64_of_usize(params_bytes(count_of(k, 0.0, "k")?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_pinned() {
        assert_eq!(hidden_count(0), Ok(1));
        assert_eq!(hidden_count(1), Ok(1));
        assert_eq!(hidden_count(2), Ok(1));
        assert_eq!(hidden_count(7), Ok(5));
        assert_eq!(hidden_count(256), Ok(181));
        assert_eq!(hidden_count(4000), Ok(2857));
        assert_eq!(groups(1), Ok(1));
        assert_eq!(groups(256), Ok(1));
        assert_eq!(groups(257), Ok(2));
        assert_eq!(groups(4000), Ok(16));
        assert_eq!(params_bytes(0), 8);
        assert_eq!(params_bytes(3), 20);
        assert_eq!(params_bytes(14), 64);
        assert_eq!(params_bytes(40), 64);
        assert_eq!(hidden_len(1, 10, 3), Ok(1));
        assert_eq!(hidden_len(4000, 4000, 2857), Ok(2857));
        assert_eq!(hidden_len(8000, 4000, 2857), Ok(5714));
        assert!(groups(usize::MAX).is_err());
    }

    #[test]
    fn a_host_that_cannot_refuse_gets_the_same_numbers_held_at_the_largest_size() {
        for n in [0usize, 1, 2, 7, 14, 100, 256, 257, 4000] {
            assert_eq!(Ok(groups_sat(n)), groups(n));
            assert_eq!(Ok(hidden_count_sat(n)), hidden_count(n));
            assert_eq!(Ok(hidden_len_sat(2 * n, n, 5)), hidden_len(2 * n, n, 5));
        }
        assert_eq!(groups_sat(usize::MAX), usize::MAX / GROUP);
        assert_eq!(hidden_count_sat(usize::MAX) % 2, 1);
        assert_eq!(hidden_len_sat(usize::MAX, 4, 2), usize::MAX / 4);
    }

    #[test]
    fn the_hidden_input_is_the_reversed_tail() {
        let src = [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0];
        assert_eq!(hidden_input(&src, 1, 6, 4), Ok(vec![6.0, 5.0, 4.0, 3.0]));
        assert_eq!(hidden_input(&src, 2, 3, 2), Ok(vec![5.0, 6.0, 3.0, 4.0]));
        assert!(hidden_input(&src, 1, 2, 4).is_err());
    }
}
