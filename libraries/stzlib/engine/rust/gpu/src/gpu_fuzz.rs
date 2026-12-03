//! Part H of GPU-SPLIT-01: the random-kernel fuzz (GT0), ported from `engine/src/gpu_fuzz.zig` at stzlib 9f08c4dec.
//!
//! One description has two readers: the transpiler writes WGSL from it (part D1) and the interpreter runs it on the
//! CPU (part D2). This generates descriptions nobody thought of, from the grammar, kind by kind, deterministically:
//! case `index` of run `seed` is the same description on every machine, so a disagreement is reproduced by two
//! numbers. The generator is Zig 0.15.2's `std.Random.DefaultPrng` -- Xoshiro256++ seeded through SplitMix64 -- with
//! its `int`, `uintLessThan`, `uintAtMost` and `intRangeAtMost` for u8, u32, usize and i32, written out here from
//! lib/std/Random.zig and Random/Xoshiro256.zig (an `int` of 1 or 4 bytes is the low bytes of one `next()`), and the
//! draws are taken in the Zig's order, argument by argument.
//!
//! A run (stzenginegpufuzzrun) generates `count` cases, asks both readers to admit each -- part D1's transpiler
//! (`crate::wgsl::transpile`) and part D2's interpreter (`crate::wgsl_interp::spec_compile`) -- and, with a device,
//! runs each kernel on it and the description through the interpreter under its sanitizer, and counts: the result
//! slots, the first defective case and a log of every defect. Two controls check the run itself: MUTATE gives each
//! kernel one wrong operator, SWAP exchanges the two values of its first select, and a run must catch them; RACE makes
//! every group kernel's first stage a race the sanitizer must name.
//!
//! Differences from the Zig, each in part H's report:
//! * a description is answered whole: the Zig writes it into 4,096 bytes and EMPTIES one that does not fit (its
//!   length becomes 0), and stzenginegpufuzzcase's bridge reads it through a buffer of 4,096 bytes; the draws are the
//!   Zig's either way, so a description under 4,096 bytes is the Zig's byte for byte;
//! * the first defective case is kept whole (the Zig cuts its description at 4,352 bytes) and so is the log (the Zig
//!   drops every line past 32,768 bytes), and a kernel is transpiled whole (the Zig refuses one past 65,536 bytes);
//! * a seed, an index or a mask @intFromFloat cannot cut (negative, NaN, past the type) is refused, where the Zig
//!   stops the host.

use crate::gpu;
use crate::gpu_host::MARGIN;
use crate::wgsl;
use crate::wgsl_interp;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use stz_gpucore::num::{cut_usize, f32_of, f64_of_i64, f64_of_u64, f64_of_usize};

// ---- Zig's std.Random.DefaultPrng --------------------------------------------------------------------------------

/// std.Random.SplitMix64, which seeds Xoshiro256.
struct SplitMix64 {
    s: u64,
}

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.s = self.s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// std.Random.Xoshiro256 (Xoshiro256++), the DefaultPrng, with the draws of std.Random the generator takes.
pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    /// `std.Random.DefaultPrng.init(seed)`
    pub fn init(seed: u64) -> Rng {
        let mut g = SplitMix64 { s: seed };
        Rng { s: [g.next(), g.next(), g.next(), g.next()] }
    }

    pub fn next(&mut self) -> u64 {
        let r = self.s[0].wrapping_add(self.s[3]).rotate_left(23).wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        r
    }

    /// `r.int(u64)`: eight bytes of one `next()`, read little-endian: that `next()`.
    pub fn int_u64(&mut self) -> u64 {
        self.next()
    }

    /// `r.int(u32)`: Xoshiro256.fill gives the first 4 bytes of one `next()`: its low 32 bits.
    pub fn int_u32(&mut self) -> u32 {
        let b = self.next().to_le_bytes();
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    /// `r.int(u8)`: the low byte of one `next()`.
    pub fn int_u8(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }

    /// `uintLessThan(u64, ..)` (usize on this target): Lemire's method with Random.zig's tweak.
    pub fn uint_less_than_u64(&mut self, less_than: u64) -> u64 {
        let mut x = self.int_u64();
        let mut m = u128::from(x) * u128::from(less_than);
        let mut l = low_u64(m);
        if l < less_than {
            let mut t = less_than.wrapping_neg();
            if t >= less_than {
                t -= less_than;
                if t >= less_than {
                    t %= less_than;
                }
            }
            while l < t {
                x = self.int_u64();
                m = u128::from(x) * u128::from(less_than);
                l = low_u64(m);
            }
        }
        u64::try_from(m >> 64).unwrap_or(0)
    }

    /// `uintLessThan(u32, ..)`
    pub fn uint_less_than_u32(&mut self, less_than: u32) -> u32 {
        let mut x = self.int_u32();
        let mut m = u64::from(x) * u64::from(less_than);
        let mut l = low_u32(m);
        if l < less_than {
            let mut t = less_than.wrapping_neg();
            if t >= less_than {
                t -= less_than;
                if t >= less_than {
                    t %= less_than;
                }
            }
            while l < t {
                x = self.int_u32();
                m = u64::from(x) * u64::from(less_than);
                l = low_u32(m);
            }
        }
        u32::try_from(m >> 32).unwrap_or(0)
    }

    /// `uintLessThan(u8, ..)`
    pub fn uint_less_than_u8(&mut self, less_than: u8) -> u8 {
        let mut x = self.int_u8();
        let mut m = u16::from(x) * u16::from(less_than);
        let mut l = m.to_le_bytes()[0];
        if l < less_than {
            let mut t = less_than.wrapping_neg();
            if t >= less_than {
                t -= less_than;
                if t >= less_than {
                    t %= less_than;
                }
            }
            while l < t {
                x = self.int_u8();
                m = u16::from(x) * u16::from(less_than);
                l = m.to_le_bytes()[0];
            }
        }
        m.to_le_bytes()[1]
    }

    /// `intRangeAtMost(usize, lo, hi)`: lo + uintAtMost(usize, hi - lo).
    pub fn int_range_at_most_usize(&mut self, lo: usize, hi: usize) -> usize {
        let span = u64::try_from(hi - lo).unwrap_or(u64::MAX);
        let d = if span == u64::MAX { self.int_u64() } else { self.uint_less_than_u64(span + 1) };
        lo + usize::try_from(d).unwrap_or(usize::MAX)
    }

    /// `intRangeAtMost(i32, lo, hi)`: in two's complement, lo +% uintAtMost(u32, hi -% lo).
    pub fn int_range_at_most_i32(&mut self, lo: i32, hi: i32) -> i32 {
        let (l, h) = (lo.cast_unsigned(), hi.cast_unsigned());
        let span = h.wrapping_sub(l);
        let d = if span == u32::MAX { self.int_u32() } else { self.uint_less_than_u32(span + 1) };
        l.wrapping_add(d).cast_signed()
    }
}

fn low_u64(m: u128) -> u64 {
    u64::try_from(m & u128::from(u64::MAX)).unwrap_or(0)
}

fn low_u32(m: u64) -> u32 {
    u32::try_from(m & u64::from(u32::MAX)).unwrap_or(0)
}

// ---- the kinds, the controls, the result slots -------------------------------------------------------------------

/// an elementwise expression
pub const K_MAP: u8 = 0;
/// ... under a custom guard
pub const K_GUARD: u8 = 1;
/// ... reading neighbours, inputs longer than n
pub const K_NEIGH: u8 = 2;
/// ... with a bounded sum
pub const K_SUM: u8 = 3;
/// shared arrays, stages, reductions
pub const K_GROUP: u8 = 4;
/// tiles, accumulate, width
pub const K_TILES: u8 = 5;
/// GL0: ints -- declared, wrapping, divided by zero, converted
pub const K_INT: u8 = 6;
/// GL0: vectors -- built, swizzled, spread, combined, reduced
pub const K_VEC: u8 = 7;
/// GL0: typed buffers -- vector inputs and outputs, N floats per element
pub const K_VIO: u8 = 8;
/// GL0: atomics -- many threads adding, maxing or mining into SIZE counters
pub const K_ATOM: u8 = 9;
/// GL0: loops -- iterate over exact state machines, with and without a stop
pub const K_LOOP: u8 = 10;
/// GL0: 3-D grids -- a stack of width grids, each cell knowing its slice, row and column
pub const K_GRID3: u8 = 11;
pub const KINDS: usize = 12;

/// The mask bit of kind k. Bits 6 to 8 are the controls, so the int kind takes bit 9.
pub fn kind_bit(k: usize) -> u32 {
    if k < 6 { 1u32 << k } else { 1u32 << (k + 3) }
}

/// mask bit 6: MUTATE, the run's own control (each kernel's WGSL given one wrong operator)
pub const MUTATE: u32 = 1 << 6;
/// mask bit 7: RACE, GZ0's control (every shared-memory kernel's first stage writes through a shared index)
pub const RACE: u32 = 1 << 7;
/// mask bit 8: SWAP, GL0's control for when() (the two values of the first select exchanged)
pub const SWAP: u32 = 1 << 8;

/// Set by a run with the RACE control: the group kind's first stage then writes through an index threads share.
static INJECT_RACE: AtomicBool = AtomicBool::new(false);

pub const MAX_IN: usize = 3;
pub const MAX_SC: usize = 4;

pub const R_GENERATED: usize = 0;
pub const R_REFUSED_BOTH: usize = 1;
pub const R_ADMISSION_SPLIT: usize = 2;
pub const R_COMPILE_FAILED: usize = 3;
pub const R_RAN: usize = 4;
pub const R_AGREED: usize = 5;
pub const R_DISAGREED: usize = 6;
pub const R_WRITE_OUTSIDE: usize = 7;
pub const R_NONFINITE: usize = 8;
pub const R_EXACT: usize = 9;
pub const R_INEXACT: usize = 10;
pub const R_WORST_RATIO: usize = 11;
pub const R_FIRST_BAD: usize = 12;
pub const R_FIRST_BAD_ELEM: usize = 13;
pub const R_WALL_MS: usize = 14;
pub const R_DEVICE_ERRORS: usize = 15;
pub const R_ELEMENTS: usize = 16;
pub const R_EXACT_DISAGREED: usize = 17;
pub const R_MUTATED: usize = 18;
pub const R_CAUGHT: usize = 19;
pub const R_GEN_KIND: usize = 20;
pub const R_WHEN: usize = 26;
pub const R_BAD_KIND: usize = 30;
pub const R_UNWRITTEN: usize = 36;
pub const R_SAN_RACE: usize = 37;
pub const R_SAN_QUIET: usize = 38;
pub const R_GEN_INT: usize = 40;
pub const R_BAD_INT: usize = 41;
pub const R_GEN_VEC: usize = 42;
pub const R_BAD_VEC: usize = 43;
pub const R_GEN_VIO: usize = 44;
pub const R_BAD_VIO: usize = 45;
pub const R_GEN_ATOM: usize = 46;
pub const R_BAD_ATOM: usize = 47;
pub const R_GEN_LOOP: usize = 48;
pub const R_BAD_LOOP: usize = 49;
pub const R_GEN_GRID3: usize = 50;
pub const R_BAD_GRID3: usize = 51;
pub const R_SLOTS: usize = 52;

/// The last run: its result slots, its first defective case (a line, then the description) and its log.
pub struct Run {
    pub result: [f64; R_SLOTS],
    pub first: Vec<u8>,
    pub log: Vec<u8>,
}

static RUN: Mutex<Run> = Mutex::new(Run { result: [0.0; R_SLOTS], first: Vec::new(), log: Vec::new() });

pub fn run_state() -> MutexGuard<'static, Run> {
    RUN.lock().unwrap_or_else(|p| p.into_inner())
}

/// Result slot idx of the last run; 0 outside 0 to 51.
pub fn stz_gpu_fuzz_result(idx: i32) -> f64 {
    match usize::try_from(idx) {
        Ok(i) if i < R_SLOTS => run_state().result[i],
        _ => 0.0,
    }
}

/// The first defective case of the last run: a line naming its index, kind and defect, then its description.
pub fn stz_gpu_fuzz_first() -> Vec<u8> {
    run_state().first.clone()
}

/// Every defective case of the last run, one line each.
pub fn stz_gpu_fuzz_log() -> Vec<u8> {
    run_state().log.clone()
}

// ---- the case ----------------------------------------------------------------------------------------------------

/// One generated case: its description and what its data needs.
#[derive(Clone, Default)]
pub struct Case {
    pub spec: Vec<u8>,
    pub kind: u8,
    pub exact: bool,
    pub n: usize,
    pub n_ins: usize,
    pub in_len: [usize; MAX_IN],
    pub n_sc: usize,
    pub sc: [f32; MAX_SC],
    pub sc_name: [&'static str; MAX_SC],
    /// GL0: an int input gets whole numbers
    pub in_int: [bool; MAX_IN],
    /// GL0: floats per element of each input
    pub in_w: [u8; MAX_IN],
    pub out_w: u8,
    pub data_seed: u64,
}

impl Case {
    fn fresh(kind: u8) -> Case {
        Case { kind, exact: true, in_w: [1; MAX_IN], out_w: 1, ..Case::default() }
    }
}

const IN_NAMES: [&str; 3] = ["a", "b", "x"];
const SC_NAMES: [&str; 4] = ["s", "alpha", "beta", "q"];
const LITS: [&str; 9] = ["0.5", "0.25", "1", "2", "3", "0.125", "1.5", "4", "0"];
const OPS: [&str; 6] = [" < ", " <= ", " > ", " >= ", " == ", " != "];

#[derive(Clone, Copy)]
struct Ctx<'a> {
    /// a bare @a reads this thread's element
    elem: bool,
    /// @l @g @lx @ly
    group: bool,
    /// @row @col
    rowcol: bool,
    acc: bool,
    /// @a[index] reads
    neigh: bool,
    sumvar: Option<&'static str>,
    /// shared arrays this line may read
    shared: &'a [&'static str],
}

impl Default for Ctx<'_> {
    fn default() -> Self {
        Ctx { elem: true, group: false, rowcol: false, acc: false, neigh: false, sumvar: None, shared: &[] }
    }
}

/// A small number as an f32 (every number here is far inside the range an f32 holds exactly).
fn f32_small(v: i32) -> f32 {
    f32::from(i16::try_from(v).unwrap_or(0))
}

fn f32_count(v: usize) -> f32 {
    f32::from(u16::try_from(v).unwrap_or(u16::MAX))
}

/// A multiple of 1/8 in [-2, 2]: rounds nowhere.
fn dyadic(r: &mut Rng) -> f32 {
    f32_small(r.int_range_at_most_i32(-16, 16)) / 8.0
}

struct Gen<'c> {
    r: Rng,
    w: Vec<u8>,
    c: &'c mut Case,
    muls: u8,
    /// GL0: sums written in this case (an expression holds at most 4)
    sums: u8,
}

impl Gen<'_> {
    fn s(&mut self, t: &str) {
        self.w.extend_from_slice(t.as_bytes());
    }

    fn pick(&mut self, n: usize) -> usize {
        let d = self.r.uint_less_than_u64(u64::try_from(n).unwrap_or(u64::MAX));
        usize::try_from(d).unwrap_or(0)
    }

    fn chance(&mut self, pct: u8) -> bool {
        self.r.uint_less_than_u8(100) < pct
    }

    fn int(&mut self, lo: usize, hi: usize) -> usize {
        self.r.int_range_at_most_usize(lo, hi)
    }

    fn atom(&mut self, cx: Ctx) {
        for _ in 0..64 {
            match self.pick(11) {
                0 | 1 => {
                    if cx.elem && self.c.n_ins > 0 {
                        let k = self.pick(self.c.n_ins);
                        if self.c.in_w[k] == 1 {
                            self.s("@");
                            self.s(IN_NAMES[k]);
                            return;
                        }
                    }
                }
                2 => {
                    if self.c.n_sc > 0 {
                        let k = self.pick(self.c.n_sc);
                        let nm = self.c.sc_name[k];
                        self.s(nm);
                        return;
                    }
                }
                3 => {
                    let k = self.pick(LITS.len());
                    self.s(LITS[k]);
                    return;
                }
                4 => {
                    const P: [&str; 3] = ["(@i % 16)", "(@i % 4)", "(n % 8)"];
                    let k = self.pick(P.len());
                    self.s(P[k]);
                    return;
                }
                5 => {
                    if cx.group {
                        const G: [&str; 4] = ["(@l % 8)", "(@lx % 4)", "(@ly % 4)", "(@g % 4)"];
                        let k = self.pick(G.len());
                        self.s(G[k]);
                        return;
                    }
                }
                6 => {
                    if cx.acc {
                        self.s("@acc");
                        return;
                    }
                }
                7 => {
                    if let Some(v) = cx.sumvar {
                        self.s(&format!("({v} % 4)"));
                        return;
                    }
                }
                8 => {
                    if !cx.shared.is_empty() {
                        let sn = cx.shared[self.pick(cx.shared.len())];
                        const SI: [&str; 8] =
                            ["0", "@l", "255 - @l", "(@l * 3) % 256", "(@g % 4)", "@lx", "@ly * 16 + @lx", "@l + 1"];
                        let k = self.pick(SI.len());
                        self.s(&format!("@{sn}[{}]", SI[k]));
                        return;
                    }
                }
                9 => {
                    if cx.neigh && self.c.n_ins > 0 {
                        self.neighbour();
                        return;
                    }
                }
                10 => {
                    if cx.rowcol {
                        let t = if self.chance(50) { "(@row % 8)" } else { "(@col % 8)" };
                        self.s(t);
                        return;
                    }
                }
                _ => {}
            }
        }
        self.s("1");
    }

    /// A body in a group kind reads a shared array at least once.
    fn atom_shared(&mut self, cx: Ctx) {
        let sn = cx.shared[self.pick(cx.shared.len())];
        const SI: [&str; 7] = ["0", "@l", "255 - @l", "(@l * 3) % 256", "(@g % 4)", "@lx", "@ly * 16 + @lx"];
        let k = self.pick(SI.len());
        self.s(&format!("@{sn}[{}]", SI[k]));
    }

    fn neighbour(&mut self) {
        let nm = IN_NAMES[self.pick(self.c.n_ins)];
        let k = self.int(1, 5);
        match self.pick(8) {
            0 => self.s(&format!("@{nm}[@i + {k}]")),
            1 => self.s(&format!("@{nm}[@i - {k}]")),
            2 => self.s(&format!("@{nm}[n - 1 - @i]")),
            3 => self.s(&format!("@{nm}[@i * 2]")),
            4 => self.s(&format!("@{nm}[@i * 2 + 1]")),
            5 => {
                let other = IN_NAMES[self.pick(self.c.n_ins)];
                self.s(&format!("@{nm}[floor(@{other} * 4) + @i]"));
            }
            6 => self.s(&format!("@{nm}[(@i + {k}) % 7]")),
            _ => self.s(&format!("@{nm}[@i]")),
        }
    }

    /// An exact expression: rounds nowhere on any device.
    fn exact(&mut self, depth: u8, cx: Ctx) {
        if depth == 0 || self.chance(25) {
            return self.atom(cx);
        }
        let d = depth - 1;
        match self.pick(19) {
            0 => self.bin(" + ", d, cx),
            1 => self.bin(" - ", d, cx),
            2 => {
                if self.muls < 2 {
                    self.muls += 1;
                    self.bin(" * ", d, cx);
                } else {
                    self.bin(" + ", d, cx);
                }
            }
            3 => self.call1("abs", d, cx),
            4 => self.call2("min", d, cx),
            5 => self.call2("max", d, cx),
            6 => {
                self.s("clamp(");
                self.exact(d, cx);
                self.s(", -1, 2)");
            }
            7 => self.call1("floor", d, cx),
            8 => self.call1("ceil", d, cx),
            9 => self.call1("round", d, cx),
            10 => self.call1("fract", d, cx),
            11 => self.call1("sign", d, cx),
            12 => self.call2("step", d, cx),
            13 => {
                const M: [&str; 5] = [" % 2)", " % 0.5)", " / 2)", " / 4)", " % 4)"];
                self.s("(");
                self.exact(d, cx);
                let k = self.pick(M.len());
                self.s(M[k]);
            }
            14 => {
                self.s("mix(");
                self.exact(d, cx);
                self.s(", ");
                self.exact(d, cx);
                let t = if self.chance(50) { ", 0.25)" } else { ", 0.5)" };
                self.s(t);
            }
            15 => {
                self.s("(-");
                self.exact(d, cx);
                self.s(")");
            }
            16 => {
                self.s("(");
                self.exact(d, cx);
                self.s(" - -0.5)");
            }
            17 => {
                // GL0: an exact condition picks one of two exact values
                self.s("when(");
                self.cond(d, cx);
                self.s(", ");
                self.exact(d, cx);
                self.s(", ");
                self.exact(d, cx);
                self.s(")");
            }
            _ => self.atom(cx),
        }
    }

    fn bin(&mut self, op: &str, d: u8, cx: Ctx) {
        self.s("(");
        self.exact(d, cx);
        self.s(op);
        self.exact(d, cx);
        self.s(")");
    }

    fn call1(&mut self, name: &str, d: u8, cx: Ctx) {
        self.s(name);
        self.s("(");
        self.exact(d, cx);
        self.s(")");
    }

    fn call2(&mut self, name: &str, d: u8, cx: Ctx) {
        self.s(name);
        self.s("(");
        self.exact(d, cx);
        self.s(", ");
        self.exact(d, cx);
        self.s(")");
    }

    /// One inexact operation over exact arguments.
    fn inexact(&mut self, cx: Ctx) {
        self.c.exact = false;
        const F: [[&str; 2]; 12] = [
            ["sin(clamp(", ", -3, 3))"],
            ["cos(clamp(", ", -3, 3))"],
            ["tan(clamp(", ", -1.2, 1.2))"],
            ["tanh(", ")"],
            ["exp(clamp(", ", -4, 4))"],
            ["log(abs(", ") + 0.5)"],
            ["sqrt(abs(", "))"],
            ["inversesqrt(abs(", ") + 0.5)"],
            ["asin(clamp(", ", -0.9, 0.9))"],
            ["acos(clamp(", ", -0.9, 0.9))"],
            ["length(", ")"],
            ["smoothstep(-1, 1, ", ")"],
        ];
        let k = self.pick(F.len() + 3);
        if k == F.len() {
            self.s("pow(abs(");
            self.exact(2, cx);
            self.s(") + 0.5, clamp(");
            self.exact(1, cx);
            self.s(", -2, 2))");
        } else if k == F.len() + 1 {
            self.s("atan2(");
            self.exact(2, cx);
            self.s(", abs(");
            self.exact(1, cx);
            self.s(") + 0.5)");
        } else if k == F.len() + 2 {
            self.s("(");
            self.exact(2, cx);
            self.s(" / (abs(");
            self.exact(1, cx);
            self.s(") + 0.5))");
        } else {
            self.s(F[k][0]);
            self.exact(2, cx);
            self.s(F[k][1]);
        }
    }

    /// A value: exact, or exact arithmetic around one or two inexact operations.
    fn value(&mut self, cx: Ctx, inexact_pct: u8) {
        self.muls = 0;
        if !self.chance(inexact_pct) {
            return self.exact(3, cx);
        }
        match self.pick(6) {
            5 => {
                self.s("when(");
                self.cond(1, cx);
                self.s(", ");
                self.inexact(cx);
                self.s(", ");
                self.exact(2, cx);
                self.s(")");
            }
            0 => self.inexact(cx),
            1 => {
                self.s("(");
                self.exact(2, cx);
                self.s(" + ");
                self.inexact(cx);
                self.s(")");
            }
            2 => {
                self.s("(");
                self.exact(1, cx);
                self.s(" * ");
                self.inexact(cx);
                self.s(")");
            }
            3 => {
                self.s("(");
                self.inexact(cx);
                self.s(" - ");
                self.inexact(cx);
                self.s(")");
            }
            _ => {
                self.s("mix(");
                self.exact(2, cx);
                self.s(", ");
                self.inexact(cx);
                self.s(", 0.5)");
            }
        }
    }

    /// GL0: a when's condition, from exact values only. Leaves the product budget alone.
    fn cond(&mut self, d: u8, cx: Ctx) {
        match self.pick(6) {
            0 => {
                self.s("(");
                self.exact(0, cx);
                let k = self.pick(OPS.len());
                self.s(OPS[k]);
                self.exact(0, cx);
                let t = if self.chance(50) { ") and (" } else { ") or (" };
                self.s(t);
                self.exact(0, cx);
                let k = self.pick(OPS.len());
                self.s(OPS[k]);
                self.exact(0, cx);
                self.s(")");
            }
            _ => {
                self.exact(d, cx);
                let k = self.pick(OPS.len());
                self.s(OPS[k]);
                self.exact(0, cx);
            }
        }
    }

    fn compare(&mut self, cx: Ctx) {
        self.muls = 0;
        self.exact(2, cx);
        let k = self.pick(OPS.len());
        self.s(OPS[k]);
        self.exact(1, cx);
    }

    // ---- GL0: an int expression, exact by nature ----

    fn iatom(&mut self) {
        for _ in 0..32 {
            match self.pick(9) {
                0 | 1 => {
                    if let Some(nm) = self.int_in() {
                        self.s(&format!("@{nm}"));
                        return;
                    }
                }
                2 => {
                    if let Some(nm) = self.int_in() {
                        let k = self.int(1, 4);
                        match self.pick(3) {
                            0 => self.s(&format!("@{nm}[@i + {k}]")),
                            1 => self.s(&format!("@{nm}[@i - {k}]")),
                            _ => self.s(&format!("@{nm}[(@i * 3) % 7]")),
                        }
                        return;
                    }
                }
                3 => {
                    if self.c.n_sc > 0 {
                        let k = self.pick(self.c.n_sc);
                        let nm = self.c.sc_name[k];
                        self.s(nm);
                        return;
                    }
                }
                4 | 5 => {
                    const L: [&str; 12] =
                        ["0", "1", "2", "3", "7", "13", "100", "1000", "65536", "2147483647", "1103515245", "1664525"];
                    let k = self.pick(L.len());
                    self.s(L[k]);
                    return;
                }
                6 => {
                    const P: [&str; 4] = ["(@i % 9)", "(@i - 100)", "n", "(n - @i)"];
                    let k = self.pick(P.len());
                    self.s(P[k]);
                    return;
                }
                7 => {
                    if let Some(nm) = self.float_in() {
                        // a float read as an int: toward zero
                        match self.pick(3) {
                            0 => self.s(&format!("int(@{nm} * 4)")),
                            1 => self.s(&format!("int(@{nm})")),
                            _ => self.s(&format!("int(floor(@{nm} * 8) / 2)")),
                        }
                        return;
                    }
                }
                _ => {
                    if let Some(nm) = self.int_in() {
                        if self.sums < 3 {
                            self.sums += 1;
                            self.s(&format!("sum(k, 0, 3, @{nm}[@i + k])"));
                            return;
                        }
                    }
                }
            }
        }
        self.s("1");
    }

    fn int_in(&mut self) -> Option<&'static str> {
        let have: Vec<usize> = (0..self.c.n_ins).filter(|&k| self.c.in_int[k]).collect();
        if have.is_empty() {
            return None;
        }
        Some(IN_NAMES[have[self.pick(have.len())]])
    }

    fn float_in(&self) -> Option<&'static str> {
        (0..self.c.n_ins).find(|&k| !self.c.in_int[k]).map(|k| IN_NAMES[k])
    }

    fn iexpr(&mut self, depth: u8) {
        if depth == 0 || self.chance(20) {
            return self.iatom();
        }
        let d = depth - 1;
        match self.pick(14) {
            0 | 1 => self.ibin(" + ", d),
            2 => self.ibin(" - ", d),
            3 | 4 => self.ibin(" * ", d),
            5 => self.ibin(" / ", d),
            6 | 7 => self.ibin(" % ", d),
            8 => {
                let t = if self.chance(50) { "min(" } else { "max(" };
                self.s(t);
                self.iexpr(d);
                self.s(", ");
                self.iexpr(d);
                self.s(")");
            }
            9 => {
                let t = if self.chance(50) { "abs(" } else { "sign(" };
                self.s(t);
                self.iexpr(d);
                self.s(")");
            }
            10 => {
                self.s("clamp(");
                self.iexpr(d);
                self.s(", -50, 50)");
            }
            11 => {
                self.s("when(");
                self.iexpr(d);
                let k = self.pick(OPS.len());
                self.s(OPS[k]);
                self.iatom();
                self.s(", ");
                self.iexpr(d);
                self.s(", ");
                self.iexpr(d);
                self.s(")");
            }
            12 => {
                self.s("(-");
                self.iexpr(d);
                self.s(")");
            }
            _ => self.iatom(),
        }
    }

    fn ibin(&mut self, op: &str, d: u8) {
        self.s("(");
        self.iexpr(d);
        self.s(op);
        self.iexpr(d);
        self.s(")");
    }

    // ---- GL0: a vector of width n, exact as the scalar forms are ----

    fn vexpr(&mut self, n: u8, depth: u8, cx: Ctx) {
        if depth == 0 || self.chance(20) {
            return self.vatom(n, cx);
        }
        let d = depth - 1;
        match self.pick(13) {
            0 | 1 => self.vbin(" + ", n, d, cx),
            2 => self.vbin(" - ", n, d, cx),
            3 => {
                if self.muls < 2 {
                    self.muls += 1;
                    self.s("(");
                    self.vexpr(n, d, cx);
                    self.s(" * ");
                    self.exact(0, cx);
                    self.s(")");
                } else {
                    self.vbin(" + ", n, d, cx);
                }
            }
            4 => {
                self.s("(-");
                self.vexpr(n, d, cx);
                self.s(")");
            }
            5 => {
                const F: [&str; 5] = ["abs(", "floor(", "ceil(", "fract(", "sign("];
                let k = self.pick(F.len());
                self.s(F[k]);
                self.vexpr(n, d, cx);
                self.s(")");
            }
            6 => {
                let t = if self.chance(50) { "min(" } else { "max(" };
                self.s(t);
                self.vexpr(n, d, cx);
                self.s(", ");
                self.vexpr(n, d, cx);
                self.s(")");
            }
            7 => {
                self.s("mix(");
                self.vexpr(n, d, cx);
                self.s(", ");
                self.vexpr(n, d, cx);
                let t = if self.chance(50) { ", 0.5)" } else { ", 0.25)" };
                self.s(t);
            }
            8 => {
                self.s("when(");
                self.cond(0, cx);
                self.s(", ");
                self.vexpr(n, d, cx);
                self.s(", ");
                self.vexpr(n, d, cx);
                self.s(")");
            }
            9 => {
                if n == 3 && self.muls == 0 {
                    self.muls = 2;
                    self.s("cross(");
                    self.vatom(3, cx);
                    self.s(", ");
                    self.vatom(3, cx);
                    self.s(")");
                } else {
                    self.vbin(" - ", n, d, cx);
                }
            }
            10 => {
                if self.muls == 0 {
                    self.muls = 2;
                    self.s("reflect(");
                    self.vatom(n, cx);
                    self.s(", ");
                    self.vatom(n, cx);
                    self.s(")");
                } else {
                    self.vbin(" + ", n, d, cx);
                }
            }
            11 => {
                self.s("step(");
                self.vexpr(n, d, cx);
                self.s(", ");
                self.vexpr(n, d, cx);
                self.s(")");
            }
            _ => self.vatom(n, cx),
        }
    }

    fn vbin(&mut self, op: &str, n: u8, d: u8, cx: Ctx) {
        self.s("(");
        self.vexpr(n, d, cx);
        self.s(op);
        // a number spread across it
        if self.chance(25) {
            self.exact(0, cx);
        } else {
            self.vexpr(n, d, cx);
        }
        self.s(")");
    }

    fn vatom(&mut self, n: u8, cx: Ctx) {
        // only a case with a vector input draws here, so the vector kind's cases stay the ones it always generated
        let vin = (0..self.c.n_ins).any(|k| self.c.in_w[k] > 1);
        if vin && self.chance(40) {
            for k in 0..self.c.n_ins {
                let wk = self.c.in_w[k];
                if wk == n {
                    match self.pick(3) {
                        0 => self.s(&format!("@{}", IN_NAMES[k])),
                        1 => {
                            let j = self.int(1, 3);
                            self.s(&format!("@{}[@i + {j}]", IN_NAMES[k]));
                        }
                        _ => self.s(&format!("@{}[@i - 1]", IN_NAMES[k])),
                    }
                    return;
                }
                if wk > n {
                    const SW: [&str; 4] = ["", "", ".yx", ".zxy"];
                    self.s(&format!("@{}{}", IN_NAMES[k], SW[usize::from(n)]));
                    return;
                }
            }
        }
        // a vec4 has no wider vector to swizzle from: it takes the other forms
        let form = if n == 4 { [0usize, 2, 3][self.pick(3)] } else { self.pick(4) };
        match form {
            0 => {
                self.s(&format!("vec{n}("));
                self.exact(0, cx);
                self.s(")");
            }
            1 => {
                if n < 4 {
                    // a swizzle of a wider vector
                    const SW: [&str; 4] = ["", "", ".zx", ".yzx"];
                    self.s("vec4(");
                    for k in 0..4 {
                        if k > 0 {
                            self.s(", ");
                        }
                        self.exact(0, cx);
                    }
                    self.s(&format!("){}", SW[usize::from(n)]));
                } else {
                    self.vatom(n, cx);
                }
            }
            2 => {
                if n >= 3 {
                    // a vector and a number make a wider one
                    self.s(&format!("vec{n}("));
                    self.vatom(n - 1, cx);
                    self.s(", ");
                    self.exact(0, cx);
                    self.s(")");
                } else {
                    self.vatom(2, cx);
                }
            }
            _ => {
                self.s(&format!("vec{n}("));
                for k in 0..n {
                    if k > 0 {
                        self.s(", ");
                    }
                    self.exact(1, cx);
                }
                self.s(")");
            }
        }
    }

    /// A number from a vector: a component, or a dot (exact under the budget); now and then a length or a distance,
    /// which round.
    fn vreduce(&mut self, cx: Ctx) {
        let n = u8::try_from(self.int(2, 4)).unwrap_or(2);
        match self.pick(6) {
            0 | 1 => {
                self.s("(");
                self.vexpr(n, 2, cx);
                self.s(if n == 2 {
                    ").y"
                } else if n == 3 {
                    ").z"
                } else {
                    ").w"
                });
            }
            2 => {
                self.s("(");
                self.vexpr(n, 2, cx);
                self.s(").x");
            }
            3 => {
                if self.muls == 0 {
                    self.muls = 2;
                    self.s("dot(");
                    self.vexpr(n, 1, cx);
                    self.s(", ");
                    self.vexpr(n, 1, cx);
                    self.s(")");
                } else {
                    self.vreduce(cx);
                }
            }
            4 => {
                self.c.exact = false;
                self.s("length(");
                self.vexpr(n, 2, cx);
                self.s(")");
            }
            _ => {
                self.c.exact = false;
                self.s("distance(");
                self.vexpr(n, 1, cx);
                self.s(", ");
                self.vexpr(n, 1, cx);
                self.s(")");
            }
        }
    }

    fn declare(&mut self, n_ins: usize, n_sc: usize) {
        self.c.n_ins = n_ins;
        self.c.n_sc = n_sc;
        for name in IN_NAMES.iter().take(n_ins) {
            self.s(&format!("in {name}\n"));
        }
        for (k, name) in SC_NAMES.iter().enumerate().take(n_sc) {
            self.s(&format!("scalar {name}\n"));
            self.c.sc[k] = dyadic(&mut self.r);
            self.c.sc_name[k] = name;
        }
        self.s("out res\n");
    }

    fn pick_n(&mut self) -> usize {
        const N: [usize; 8] = [1, 7, 255, 256, 257, 1000, 1023, 2048];
        if self.chance(40) { self.int(1, 3000) } else { N[self.pick(N.len())] }
    }
}

/// The seed of case `index` of run `seed`.
pub fn case_seed(seed: u64, index: u64) -> u64 {
    seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(index.wrapping_mul(0xBF58_476D_1CE4_E5B9)).wrapping_add(1)
}

/// Generate case `index` of run `seed`, of the kind given.
pub fn generate(seed: u64, index: u64, kind: u8) -> Case {
    let mut r = Rng::init(case_seed(seed, index));
    let mut c = Case::fresh(kind);
    c.data_seed = r.int_u64();
    let mut g = Gen { r, w: Vec::new(), c: &mut c, muls: 0, sums: 0 };
    generate_body(&mut g, kind);
    let spec = std::mem::take(&mut g.w);
    c.spec = spec;
    c
}

fn generate_body(g: &mut Gen, kind: u8) {
    match kind {
        K_MAP | K_GUARD | K_NEIGH => gen_map(g, kind),
        K_SUM => gen_sum(g),
        K_GROUP => gen_group(g),
        K_TILES => gen_tiles(g),
        K_LOOP => gen_loop(g),
        K_GRID3 => gen_grid3(g),
        K_ATOM => gen_atom(g),
        K_VIO => gen_vio(g),
        K_VEC => gen_vec(g),
        K_INT => gen_int(g),
        _ => {}
    }
}

fn gen_map(g: &mut Gen, kind: u8) {
    let ni = g.int(1, MAX_IN);
    let ns = g.int(0, MAX_SC);
    g.declare(ni, ns);
    g.c.n = g.pick_n();
    for k in 0..g.c.n_ins {
        g.c.in_len[k] = g.c.n;
    }
    let cx = Ctx { neigh: kind == K_NEIGH, ..Ctx::default() };
    if kind == K_NEIGH {
        for k in 0..g.c.n_ins {
            g.c.in_len[k] = match g.pick(3) {
                0 => g.c.n,
                1 => g.c.n + g.int(1, 300),
                _ => 2 * g.c.n + 2,
            };
        }
    }
    if kind == K_GUARD {
        g.s("guard { ");
        match g.pick(5) {
            4 => {
                // and and or side by side need parentheses (WGSL's rule, refused by both readers since GT0 found it)
                g.s("(@i < n and ");
                g.compare(cx);
                g.s(") or (@i < n and ");
                g.compare(cx);
                g.s(")");
            }
            0 => {
                g.s("@i < n and ");
                g.compare(cx);
            }
            1 => {
                g.compare(cx);
                g.s(" and @i < n");
            }
            2 => {
                g.s("@i < n and (");
                g.compare(cx);
                g.s(" or ");
                g.compare(cx);
                g.s(")");
            }
            _ => {
                g.s("@i >= 3 and @i < n and ");
                g.compare(cx);
            }
        }
        g.s(" }\n");
    }
    g.s("body { @res = ");
    if kind == K_NEIGH {
        g.muls = 0;
        g.s("(");
        g.neighbour();
        g.s(" + ");
        g.value(cx, 25);
        g.s(")");
    } else {
        g.value(cx, 35);
    }
    g.s(" }\n");
}

fn gen_sum(g: &mut Gen) {
    let n_ins = g.int(1, 2);
    let use_scalar = g.chance(40);
    let ns = if use_scalar { 0 } else { g.int(0, 2) };
    g.declare(n_ins, ns);
    let m = g.int(1, 6);
    if use_scalar {
        // the bound as a scalar named m, holding an integer
        g.s("scalar m\n");
        g.c.n_sc = 1;
        g.c.sc[0] = f32_count(m);
        g.c.sc_name[0] = "m";
    }
    g.c.n = g.pick_n();
    for k in 0..g.c.n_ins {
        g.c.in_len[k] = g.c.n * m + g.int(0, 8);
    }
    let from: usize = if g.chance(25) { 1 } else { 0 };
    let bound: &str = if use_scalar {
        "m"
    } else {
        match m {
            1 => "1",
            2 => "2",
            3 => "3",
            4 => "4",
            5 => "5",
            _ => "6",
        }
    };
    let nm = IN_NAMES[g.pick(g.c.n_ins)];
    let inner = Ctx { sumvar: Some("j"), elem: true, ..Ctx::default() };
    g.s(&format!("body {{ @res = sum(j, {from}, {bound}, @{nm}[@i * {bound} + j] * "));
    g.muls = 1;
    g.exact(2, inner);
    g.s(")");
    if g.chance(50) {
        g.s(" + ");
        g.value(Ctx::default(), 30);
    }
    g.s(" }\n");
}

fn gen_group(g: &mut Gen) {
    let ni = g.int(1, 2);
    let ns = g.int(0, 2);
    g.declare(ni, ns);
    g.c.n = if g.chance(50) { 256 * g.int(1, 8) } else { g.pick_n() };
    for k in 0..g.c.n_ins {
        g.c.in_len[k] = g.c.n;
    }
    const SIZES: [usize; 4] = [256, 256, 128, 64];
    let size = SIZES[g.pick(SIZES.len())];
    let two = g.chance(40);
    g.s(&format!("shared sa {size}\n"));
    if two {
        g.s("shared sb 256\n");
    }
    const PERM: [&str; 5] = ["@l", "255 - @l", "(@l + 37) % 256", "@lx * 16 + @ly", "@ly * 16 + @lx"];
    const SHARED_SLOT: [&str; 4] = ["(@l % 64)", "floor(@l / 2)", "@lx * 16", "(@l % 128)"];
    let gcx = Ctx { group: true, ..Ctx::default() };
    if INJECT_RACE.load(Ordering::Relaxed) {
        let k = g.pick(SHARED_SLOT.len());
        g.s(&format!("stage {{ @sa[{}] = ", SHARED_SLOT[k]));
    } else {
        let k = g.pick(PERM.len());
        g.s(&format!("stage {{ @sa[{}] = ", PERM[k]));
    }
    g.value(gcx, 25);
    g.s(" }\n");
    if two {
        let k = g.pick(PERM.len());
        g.s(&format!("stage {{ @sb[{}] = ", PERM[k]));
        g.value(Ctx { group: true, shared: &["sa"], ..Ctx::default() }, 20);
        g.s(" }\n");
    }
    if g.chance(50) {
        const RO: [&str; 3] = ["sum", "max", "min"];
        let arr = if two && g.chance(50) { "sb" } else { "sa" };
        let k = g.pick(RO.len());
        g.s(&format!("reduce {arr} {}\n", RO[k]));
    }
    let readable: &[&'static str] = if two { &["sa", "sb"] } else { &["sa"] };
    g.s("body { @res = ");
    let bcx = Ctx { group: true, shared: readable, ..Ctx::default() };
    g.muls = 0;
    g.s("(");
    g.atom_shared(bcx);
    g.s(" + ");
    g.value(bcx, 20);
    g.s(") }\n");
}

fn gen_tiles(g: &mut Gen) {
    if g.chance(70) {
        // the 2-D tiled product, with a random combination per term
        let rr = g.int(1, 3);
        let cc = g.int(1, 3);
        let tt = g.int(1, 3);
        g.c.n_ins = 2;
        g.s("in a\nin b\nscalar k\nscalar w\n");
        g.c.n_sc = 2;
        g.c.sc[0] = f32_count(16 * tt);
        g.c.sc[1] = f32_count(16 * cc);
        g.c.sc_name[0] = "k";
        g.c.sc_name[1] = "w";
        let with_alpha = g.chance(40);
        if with_alpha {
            g.s("scalar alpha\n");
            g.c.n_sc = 3;
            g.c.sc[2] = dyadic(&mut g.r);
            g.c.sc_name[2] = "alpha";
        }
        g.s("out res\nwidth w\nshared ta 256\nshared tb 256\ntiles t { k / 16 }\n");
        g.c.n = 16 * rr * 16 * cc;
        g.c.in_len[0] = 16 * rr * 16 * tt;
        g.c.in_len[1] = 16 * tt * 16 * cc;
        const SA: [&str; 3] =
            ["@a[@row * k + t * 16 + @lx]", "(@a[@row * k + t * 16 + @lx] * 2)", "abs(@a[@row * k + t * 16 + @lx])"];
        const SB: [&str; 3] = [
            "@b[(t * 16 + @ly) * w + @col]",
            "(@b[(t * 16 + @ly) * w + @col] - 0.5)",
            "floor(@b[(t * 16 + @ly) * w + @col])",
        ];
        let k = g.pick(SA.len());
        g.s(&format!("stage {{ @ta[@ly * 16 + @lx] = {} }}\n", SA[k]));
        let k = g.pick(SB.len());
        g.s(&format!("stage {{ @tb[@ly * 16 + @lx] = {} }}\n", SB[k]));
        const T: [&str; 5] = ["X * Y", "max(X, Y)", "X + Y", "abs(X - Y)", "X * Y * 0.5"];
        let term = T[g.pick(T.len())];
        g.s("accumulate { @acc = @acc + sum(j, 0, 16, ");
        for ch in term.chars() {
            match ch {
                'X' => g.s("@ta[@ly * 16 + j]"),
                'Y' => g.s("@tb[j * 16 + @lx]"),
                other => g.s(other.encode_utf8(&mut [0u8; 4])),
            }
        }
        g.s(") }\n");
        const B: [&str; 3] = ["@acc", "@acc - (@col % 8) * 0.5", "@acc + (@row % 8)"];
        if with_alpha && g.chance(50) {
            g.s("body { @res = @acc * alpha }\n");
        } else if g.chance(25) {
            g.c.exact = false;
            g.s("body { @res = tanh(@acc * 0.125) }\n");
        } else {
            let k = g.pick(B.len());
            g.s(&format!("body {{ @res = {} }}\n", B[k]));
        }
    } else {
        // the 1-D loop: each pass stages a slice of a longer input
        let ns = g.int(0, 1);
        g.declare(1, ns);
        let passes = g.int(1, 4);
        g.c.n = if g.chance(50) { 256 * g.int(1, 4) } else { g.pick_n() };
        g.c.in_len[0] = passes * g.c.n;
        g.s("shared sa 256\n");
        g.s(&format!("tiles t {{ {passes} }}\n"));
        g.s("stage { @sa[@l] = @a[t * n + @i] }\n");
        const ACC: [&str; 4] =
            ["@acc + @sa[255 - @l]", "max(@acc, @sa[@l])", "@acc + @sa[(@l + 1) % 256] * 0.5", "@acc * 0.5 + @sa[@l]"];
        let k = g.pick(ACC.len());
        g.s(&format!("accumulate {{ @acc = {} }}\n", ACC[k]));
        g.s("body { @res = @acc }\n");
    }
}

fn gen_loop(g: &mut Gen) {
    // GL0 (loops): '@res = iterate(k, from, to, s, init, step[, stop])' over state machines whose every operation
    // rounds the same on any device
    g.s("in a\nin b int\n");
    g.c.n_ins = 2;
    g.c.in_int[1] = true;
    g.c.n_sc = 0;
    g.c.n = g.pick_n();
    g.c.in_len[0] = g.c.n;
    g.c.in_len[1] = g.c.n;
    const FROMS: [&str; 5] = ["0", "0", "1", "-2", "(@b % 3)"];
    const TOS: [&str; 7] = ["6", "12", "20", "0", "(@b % 25)", "(abs(@b) % 9 + 4)", "int(abs(@a) * 4)"];
    let stop = g.chance(55);
    let from = FROMS[g.pick(FROMS.len())];
    let to = TOS[g.pick(TOS.len())];
    match g.pick(3) {
        0 => {
            const INIT: [&str; 4] = ["0", "@a", "1", "@a * 0.5"];
            const STEP: [&str; 8] = [
                "s + k * 0.5",
                "s + @a",
                "s * 0.5 + @a",
                "max(s, k - @a)",
                "s - 0.25",
                "when(s > 4, s - 4, s + @a)",
                "abs(s - @a)",
                "min(s + 1, 16)",
            ];
            const STOP: [&str; 4] = ["s > 12", "s < -3", "k >= 7", "s == 2"];
            g.s("out res\n");
            let init = INIT[g.pick(INIT.len())];
            let step = STEP[g.pick(STEP.len())];
            g.s(&format!("body {{ @res = iterate(k, {from}, {to}, s, {init}, {step}"));
            if stop {
                let k = g.pick(STOP.len());
                g.s(&format!(", {}", STOP[k]));
            }
            g.s(") }\n");
        }
        1 => {
            const INIT: [&str; 3] = ["int(0)", "int(@b)", "int(1)"];
            const STEP: [&str; 8] = [
                "s * 31 + k",
                "s + k * k",
                "s * 1103515245 + 12345",
                "s - @b",
                "s / 2 + k",
                "(s + @b) % 1000",
                "max(s, k * 3 - @b)",
                "s * 3 + 1",
            ];
            const STOP: [&str; 4] = ["s > 100000", "s < -100000", "k >= 9", "s % 7 == 0"];
            g.s("out res int\n");
            let init = INIT[g.pick(INIT.len())];
            let step = STEP[g.pick(STEP.len())];
            g.s(&format!("body {{ @res = iterate(k, {from}, {to}, s, {init}, {step}"));
            if stop {
                let k = g.pick(STOP.len());
                g.s(&format!(", {}", STOP[k]));
            }
            g.s(") }\n");
        }
        _ => {
            const INIT: [&str; 3] = ["vec2(0, 1)", "vec2(@a, 1)", "vec2(@a, @a * 0.5)"];
            const STEP: [&str; 5] = [
                "vec2(s.y, s.x + s.y)",
                "s * 0.5 + vec2(@a, k)",
                "vec2(s.x + 1, max(s.y, s.x))",
                "s + vec2(1, 2)",
                "vec2(abs(s.x - @a), s.y * 0.5)",
            ];
            const STOP: [&str; 3] = ["s.x > 50", "s.y > 1000", "k >= 5"];
            g.s("out res\n");
            let init = INIT[g.pick(INIT.len())];
            let step = STEP[g.pick(STEP.len())];
            g.s(&format!("body {{ @res = iterate(k, {from}, {to}, s, {init}, {step}"));
            if stop {
                let k = g.pick(STOP.len());
                g.s(&format!(", {}", STOP[k]));
            }
            let comp = if g.chance(50) { ".x" } else { ".y" };
            g.s(&format!("){comp} }}\n"));
        }
    }
}

fn gen_grid3(g: &mut Gen) {
    // GL0 (3-D grids): 'width' and 'depth' make the output a stack of grids
    let tpr = g.int(1, 3);
    let rows = g.int(1, 2);
    let dd: usize = if g.chance(15) { 1 } else { g.int(2, 4) };
    let wd = 16 * tpr;
    let per = wd * 16 * rows;
    g.c.n_ins = 1;
    g.c.n = per * dd;
    g.c.in_len[0] = g.c.n;
    g.c.n_sc = 3;
    g.c.sc[0] = f32_count(wd);
    g.c.sc[1] = f32_count(dd);
    g.c.sc[2] = f32_count(per);
    g.c.sc_name[0] = "w";
    g.c.sc_name[1] = "d";
    g.c.sc_name[2] = "p";
    g.s("in a\nscalar w\nscalar d\nscalar p\nout res\n");
    if g.chance(50) {
        g.s(&format!("width {wd}\n"));
    } else {
        g.s("width w\n");
    }
    if g.chance(50) {
        g.s(&format!("depth {dd}\n"));
    } else {
        g.s("depth d\n");
    }
    const B: [&str; 8] = [
        "@a + @slice",
        "@a * (@slice + 1) + @row * 0.5",
        "when(@slice > 0, @a - @a[@i - p], @a)",
        "@a[@i + p] + @a",
        "@slice * 1000 + @row * 16 + @col",
        "max(@a, @col - @row) + @slice",
        "sum(j, 0, d, @a[j * p + @row * w + @col])",
        "sum(j, 0, d, @a[j * p + @row * w + @col] * (j + 1))",
    ];
    let k = g.pick(B.len());
    g.s(&format!("body {{ @res = {} }}\n", B[k]));
}

fn gen_atom(g: &mut Gen) {
    // GL0 (atomics): '@res[index] op value' -- an index outside the counters is dropped
    g.c.n_ins = g.int(1, 2);
    let mut any = false;
    for k in 0..g.c.n_ins {
        g.c.in_int[k] = g.chance(60);
        if g.c.in_int[k] {
            any = true;
        }
    }
    if !any {
        g.c.in_int[0] = true;
    }
    for k in 0..g.c.n_ins {
        let t = if g.c.in_int[k] { " int" } else { "" };
        g.s(&format!("in {}{t}\n", IN_NAMES[k]));
    }
    g.c.n_sc = g.int(0, 1);
    for (k, name) in SC_NAMES.iter().enumerate().take(g.c.n_sc) {
        g.s(&format!("scalar {name} int\n"));
        g.c.sc[k] = f32_small(g.r.int_range_at_most_i32(-20, 20));
        g.c.sc_name[k] = name;
    }
    g.c.n = g.pick_n();
    for k in 0..g.c.n_ins {
        g.c.in_len[k] = g.c.n;
    }
    let size = g.int(1, 64);
    g.s(&format!("out res atomic {size}\n"));
    if g.chance(20) {
        g.s("guard { @i < n and ");
        g.iexpr(1);
        g.s(" != ");
        g.iatom();
        g.s(" }\n");
    }
    g.s("body { @res[");
    match g.pick(3) {
        0 => g.s(&format!("@i % {size}")),
        1 => {
            g.s("(");
            g.iexpr(2);
            // may be negative: dropped
            g.s(&format!(") % {size}"));
        }
        // anywhere, mostly outside: dropped
        _ => g.iexpr(2),
    }
    let op = match g.pick(3) {
        0 => "] += ",
        1 => "] max= ",
        _ => "] min= ",
    };
    g.s(op);
    if g.chance(30) {
        g.s("1");
    } else {
        g.iexpr(2);
    }
    g.s(" }\n");
}

fn gen_vio(g: &mut Gen) {
    // a, a number; b and maybe x, vectors; the output a vector or a number
    g.c.n_ins = g.int(2, MAX_IN);
    g.c.in_w[0] = 1;
    for k in 1..g.c.n_ins {
        g.c.in_w[k] = u8::try_from(g.int(2, 4)).unwrap_or(2);
    }
    g.c.n = g.pick_n();
    for k in 0..g.c.n_ins {
        let t = match g.c.in_w[k] {
            2 => " vec2",
            3 => " vec3",
            4 => " vec4",
            _ => "",
        };
        g.s(&format!("in {}{t}\n", IN_NAMES[k]));
        // a neighbour read may reach past n: some inputs are longer
        let extra: usize = if g.chance(30) { g.int(1, 20) } else { 0 };
        g.c.in_len[k] = (g.c.n + extra) * usize::from(g.c.in_w[k]);
    }
    g.c.out_w = if g.chance(30) { 1 } else { u8::try_from(g.int(2, 4)).unwrap_or(2) };
    let out = match g.c.out_w {
        2 => "out res vec2\n",
        3 => "out res vec3\n",
        4 => "out res vec4\n",
        _ => "out res\n",
    };
    g.s(out);
    let cx = Ctx::default();
    g.muls = 0;
    if g.chance(15) {
        g.s("guard { @i < n and (");
        g.cond(0, cx);
        g.s(") }\n");
    }
    g.s("body { @res = ");
    if g.c.out_w == 1 {
        g.vreduce(cx);
    } else {
        let w = g.c.out_w;
        g.vexpr(w, 3, cx);
    }
    g.s(" }\n");
}

fn gen_vec(g: &mut Gen) {
    let ni = g.int(1, MAX_IN);
    let ns = g.int(0, MAX_SC);
    g.declare(ni, ns);
    g.c.n = g.pick_n();
    for k in 0..g.c.n_ins {
        g.c.in_len[k] = g.c.n;
    }
    let cx = Ctx::default();
    g.s("body { @res = ");
    g.muls = 0;
    g.vreduce(cx);
    if g.chance(40) {
        g.s(" + ");
        g.exact(1, cx);
    }
    g.s(" }\n");
}

fn gen_int(g: &mut Gen) {
    let ni = g.int(1, MAX_IN);
    g.c.n_ins = ni;
    let mut any = false;
    for k in 0..ni {
        g.c.in_int[k] = g.chance(70);
        if g.c.in_int[k] {
            any = true;
        }
    }
    if !any {
        g.c.in_int[0] = true;
    }
    for k in 0..ni {
        let t = if g.c.in_int[k] { " int" } else { "" };
        g.s(&format!("in {}{t}\n", IN_NAMES[k]));
    }
    g.c.n_sc = g.int(0, 2);
    for (k, name) in SC_NAMES.iter().enumerate().take(g.c.n_sc) {
        g.s(&format!("scalar {name} int\n"));
        g.c.sc[k] = f32_small(g.r.int_range_at_most_i32(-20, 20));
        g.c.sc_name[k] = name;
    }
    g.c.n = g.pick_n();
    for k in 0..ni {
        g.c.in_len[k] = if g.chance(30) { g.c.n + g.int(1, 50) } else { g.c.n };
    }
    let float_out = g.chance(20);
    g.s(if float_out { "out res\n" } else { "out res int\n" });
    if g.chance(20) {
        g.s("guard { @i < n and ");
        g.iexpr(1);
        g.s(" != ");
        g.iatom();
        g.s(" }\n");
    }
    g.s("body { @res = ");
    if float_out {
        // an int crossing back: f32(i) rounds to nearest, the same everywhere
        g.s("float(");
        g.iexpr(3);
        g.s(") * 0.5");
    } else {
        g.iexpr(3);
    }
    g.s(" }\n");
}

/// The kinds a mask asks for, in order.
pub fn kinds_of(mask: u32) -> Vec<u8> {
    (0..KINDS).filter(|&k| mask & kind_bit(k) != 0).map(|k| u8::try_from(k).unwrap_or(0)).collect()
}

/// The description of case `index` of run `seed`, round robin over the kinds of `mask`; the empty text when the mask
/// names no kind.
pub fn stz_gpu_fuzz_case(seed: u64, index: u64, mask: u32) -> Vec<u8> {
    let kinds = kinds_of(mask);
    if kinds.is_empty() {
        return Vec::new();
    }
    let nk = u64::try_from(kinds.len()).unwrap_or(1);
    let kind = kinds[usize::try_from(index % nk).unwrap_or(0)];
    generate(seed, index, kind).spec
}

// ---- the data ----------------------------------------------------------------------------------------------------

/// An i32 as the f32 Zig's @floatFromInt makes of it: the nearest, ties to even (exact for |v| <= 2^24, so for every
/// input drawn here).
fn f32_exact(v: i32) -> f32 {
    f32_of(f64::from(v))
}

/// The case's inputs, from its own data seed: dyadic floats, or for an int input mostly small whole numbers, now and
/// then a large one or a dyadic one (read through int(): toward zero).
pub fn fill_inputs(c: &Case) -> Vec<Vec<f32>> {
    let mut r = Rng::init(c.data_seed);
    let mut host: Vec<Vec<f32>> = Vec::with_capacity(c.n_ins);
    for k in 0..c.n_ins {
        let mut v = Vec::with_capacity(c.in_len[k]);
        for _ in 0..c.in_len[k] {
            let x = if !c.in_int[k] {
                dyadic(&mut r)
            } else {
                match r.uint_less_than_u8(10) {
                    0 => f32_exact(r.int_range_at_most_i32(-(1 << 20), 1 << 20)),
                    1 => dyadic(&mut r),
                    _ => f32_exact(r.int_range_at_most_i32(-300, 300)),
                }
            };
            v.push(x);
        }
        host.push(v);
    }
    host
}

// ---- the run -----------------------------------------------------------------------------------------------------

fn gen_slot(k: u8) -> usize {
    match k {
        0..=5 => R_GEN_KIND + usize::from(k),
        K_INT => R_GEN_INT,
        K_VEC => R_GEN_VEC,
        K_VIO => R_GEN_VIO,
        K_ATOM => R_GEN_ATOM,
        K_LOOP => R_GEN_LOOP,
        _ => R_GEN_GRID3,
    }
}

fn bad_slot(k: u8) -> usize {
    match k {
        0..=5 => R_BAD_KIND + usize::from(k),
        K_INT => R_BAD_INT,
        K_VEC => R_BAD_VEC,
        K_VIO => R_BAD_VIO,
        K_ATOM => R_BAD_ATOM,
        K_LOOP => R_BAD_LOOP,
        _ => R_BAD_GRID3,
    }
}

/// A double as Zig's `{d}` prints it: the shortest decimal that reads back, nan and inf by those names.
fn zfmt(x: f64) -> String {
    if x.is_nan() {
        String::from("nan")
    } else if x.is_infinite() {
        String::from(if x > 0.0 { "inf" } else { "-inf" })
    } else {
        format!("{x}")
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w == n)
}

fn find_byte_from(h: &[u8], from: usize, b: u8) -> Option<usize> {
    h.get(from..)?.iter().position(|&x| x == b).map(|p| p + from)
}

impl Run {
    fn log_line(&mut self, line: &str) {
        self.log.extend_from_slice(line.as_bytes());
    }

    /// The first defective case: a line naming its index, kind and defect, then its description.
    fn record(&mut self, index: u64, c: &Case, what: &str, elem: i64) {
        if self.result[R_FIRST_BAD] >= 0.0 {
            return;
        }
        self.result[R_FIRST_BAD] = f64_of_u64(index);
        self.result[R_FIRST_BAD_ELEM] = f64_of_i64(elem);
        let ex = if c.exact { " (exact)" } else { " (inexact)" };
        let mut first = format!("case {index}, kind {}, n {}, {what}{ex}\n", c.kind, c.n).into_bytes();
        first.extend_from_slice(&c.spec);
        self.first = first;
    }

    fn bad(&mut self, index: u64, c: &Case, slot: usize, what: &str, elem: i64) {
        self.badv(index, c, slot, what, elem, f64::NAN, f64::NAN);
    }

    #[allow(clippy::too_many_arguments)]
    fn badv(&mut self, index: u64, c: &Case, slot: usize, what: &str, elem: i64, reference: f64, dev: f64) {
        self.result[slot] += 1.0;
        self.result[bad_slot(c.kind)] += 1.0;
        self.record(index, c, what, elem);
        if !reference.is_nan() || !dev.is_nan() {
            let line = format!(
                "case {index}, kind {}: {what} at element {elem}: interpreter {}, device {}\n",
                c.kind,
                zfmt(reference),
                zfmt(dev)
            );
            self.log_line(&line);
        } else if slot == R_COMPILE_FAILED {
            // the compiler's first line, at most 200 bytes of it
            let e = gpu::first_error();
            let cut = e.iter().position(|&b| b == b'\n').unwrap_or(e.len()).min(200);
            let line = format!("case {index}, kind {}: {what}: {}\n", c.kind, String::from_utf8_lossy(&e[..cut]));
            self.log_line(&line);
        } else {
            let line = format!("case {index}, kind {}: {what}\n", c.kind);
            self.log_line(&line);
        }
    }

    /// Run one admitted case on the device and through the interpreter, its program the one compiled last.
    fn run_case(&mut self, index: u64, c: &Case, kernel: i64, rel: f64, written: &mut usize) -> Result<(), String> {
        let host = fill_inputs(c);
        // the interpreter. GL0: w floats per element of the output, one mask byte per element; atomics: SIZE
        // counters, one float each once read, every one compared
        let ow0 = cut_usize(wgsl_interp::out_width(), "the output's width")?;
        let atomic = wgsl_interp::out_atomic();
        let asz = wgsl_interp::out_size();
        let ow = if atomic { 1 } else { ow0 };
        let ne = if atomic { asz } else { c.n };
        let mut reference = vec![0f32; (ne * ow).max(c.n * ow0)];
        let mut mask = vec![0u8; c.n];
        let lens: Vec<f64> = (0..c.n_ins).map(|k| f64_of_usize(c.in_len[k])).collect();
        let ins: Vec<&[f32]> = host.iter().map(Vec::as_slice).collect();
        let scal: Vec<f32> = c.sc[..c.n_sc].to_vec();
        // GZ0: the reference runs under the sanitizer (it changes no value)
        let Ok(kinds) = wgsl_interp::spec_sanitize(&ins, &lens, &scal, c.n, &mut reference, Some(&mut mask)) else {
            self.bad(index, c, R_ADMISSION_SPLIT, "the interpreter compiled it and then refused to run it", -1);
            return Ok(());
        };
        let inject = INJECT_RACE.load(Ordering::Relaxed);
        if wgsl_interp::san_count(i64::try_from(wgsl_interp::SAN_RACE).unwrap_or(0)) > 0.0 {
            self.result[R_SAN_RACE] += 1.0;
            if !inject {
                let line = format!("case {index}, kind {}: the sanitizer found a race the generator cannot write\n", c.kind);
                self.log_line(&line);
            }
        } else {
            if inject && c.kind == K_GROUP {
                let line = format!("case {index}, kind {}: an injected race the sanitizer MISSED\n", c.kind);
                self.log_line(&line);
            }
            if kinds > 0 {
                self.result[R_SAN_QUIET] += 1.0;
            }
        }
        // the device; every buffer made here is freed when the case ends
        let mut ids = Ids(Vec::with_capacity(MAX_IN + 1));
        for k in 0..c.n_ins {
            let id = gpu::stz_gpu_buffer_new(f64_of_usize(c.in_len[k] * 4))?;
            if id > 0 {
                ids.0.push(id);
            }
            let bytes: Vec<u8> = host[k].iter().flat_map(|x| x.to_le_bytes()).collect();
            if id <= 0 || gpu::stz_gpu_buffer_write(id, &bytes) != gpu::OK {
                self.bad(index, c, R_DEVICE_ERRORS, "no device buffer", -1);
                return Ok(());
            }
        }
        let total = ne * ow + MARGIN;
        let mut cand = vec![f32::NAN; total];
        // the counters at their identity, written as bits (min's identity is NaN-shaped as a float)
        if atomic {
            let id = f32::from_bits(wgsl_interp::out_identity().cast_unsigned());
            cand[..asz].fill(id);
        }
        let out_id = gpu::stz_gpu_buffer_new(f64_of_usize(total * 4))?;
        if out_id > 0 {
            ids.0.push(out_id);
        }
        let bytes: Vec<u8> = cand.iter().flat_map(|x| x.to_le_bytes()).collect();
        if out_id <= 0 || gpu::stz_gpu_buffer_write(out_id, &bytes) != gpu::OK {
            self.bad(index, c, R_DEVICE_ERRORS, "no device buffer for the output", -1);
            return Ok(());
        }
        let mut params = [0u8; 64];
        let n32 = u32::try_from(c.n).map_err(|_| format!("n = {} passes a u32", c.n))?;
        params[0..4].copy_from_slice(&n32.to_le_bytes());
        for k in 0..c.n_sc {
            params[8 + k * 4..12 + k * 4].copy_from_slice(&c.sc[k].to_bits().to_le_bytes());
        }
        let plen = 8 + c.n_sc * 4;
        let wx = f64_of_usize(c.n.div_ceil(256));
        let ok = gpu::stz_gpu_dispatch_params(kernel, &params[..plen], &ids.0, wx, 1.0)? == gpu::OK
            && gpu::stz_gpu_sync() == gpu::OK;
        let read = if ok { gpu::stz_gpu_buffer_read(out_id, total * 4) } else { (gpu::GPU_ERROR, Vec::new()) };
        if read.0 != gpu::OK {
            self.bad(index, c, R_DEVICE_ERRORS, "the dispatch or the read failed", -1);
            return Ok(());
        }
        let mut cand: Vec<f32> = read.1.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        self.result[R_RAN] += 1.0;
        if c.exact {
            self.result[R_EXACT] += 1.0;
        } else {
            self.result[R_INEXACT] += 1.0;
        }
        // the margin: anything that is not NaN was written past the region
        if atomic {
            for x in cand.iter_mut().take(asz) {
                *x = f32_exact(x.to_bits().cast_signed());
            }
        }
        for (k, x) in cand[ne * ow..total].iter().enumerate() {
            if !x.is_nan() {
                let at = i64::try_from(ne + k / ow).unwrap_or(i64::MAX);
                self.bad(index, c, R_WRITE_OUTSIDE, "stored past the output region", at);
                return Ok(());
            }
        }
        let mut worst: f64 = 0.0;
        let mut nonfinite = false;
        *written = 0;
        for kf in 0..ne * ow {
            let (x, y) = (reference[kf], cand[kf]);
            let i = kf / ow;
            let at = i64::try_from(i).unwrap_or(i64::MAX);
            let m = if atomic { 1 } else { mask[i] };
            let first = kf % ow == 0;
            if first {
                self.result[R_ELEMENTS] += 1.0;
            }
            if m == 0 {
                if first {
                    self.result[R_UNWRITTEN] += 1.0;
                }
                if !y.is_nan() {
                    self.bad(index, c, R_WRITE_OUTSIDE, "stored where the guard left the element unwritten", at);
                    return Ok(());
                }
                continue;
            }
            if first {
                *written += 1;
            }
            if !x.is_finite() {
                nonfinite = true;
                continue;
            }
            let d = (f64::from(x) - f64::from(y)).abs();
            if c.exact {
                if d != 0.0 {
                    self.result[R_EXACT_DISAGREED] += 1.0;
                    let what = "an exact description gave a different value";
                    self.badv(index, c, R_DISAGREED, what, at, f64::from(x), f64::from(y));
                    return Ok(());
                }
            } else {
                let allowed = rel * f64::from(x).abs().max(1.0);
                if !(d <= allowed) {
                    self.badv(index, c, R_DISAGREED, "a value outside the band", at, f64::from(x), f64::from(y));
                    return Ok(());
                }
                if d / allowed > worst {
                    worst = d / allowed;
                }
            }
        }
        if nonfinite {
            self.result[R_NONFINITE] += 1.0;
        }
        if worst > self.result[R_WORST_RATIO] {
            self.result[R_WORST_RATIO] = worst;
        }
        self.result[R_AGREED] += 1.0;
        Ok(())
    }
}

/// The device buffers of one case, freed when it ends (the Zig's `defer ... buffer_free`).
struct Ids(Vec<i64>);

impl Drop for Ids {
    fn drop(&mut self) {
        for &id in &self.0 {
            let _ = gpu::stz_gpu_buffer_free(id);
        }
    }
}

/// Where the output's store begins in a kernel the transpiler wrote.
fn store_at(w: &[u8]) -> Option<usize> {
    find(w, b"v_res[i] = ").or_else(|| find(w, b"let o_ = ")).or_else(|| find(w, b"{ let k_ = "))
}

/// MUTATE's one wrong operator, in place; false when the kernel has none to change.
fn mutate_wgsl(w: &mut [u8]) -> bool {
    // GL0 (3-D grids): the slice stride -- the elements per slice read as the tiles per slice
    if let Some(at) = find(w, b"let i = slc * per + row") {
        w[at + 14..at + 17].copy_from_slice(b"tps");
        return true;
    }
    // GL0 (loops): the STEP's first '+' made '-', else its first '-' made '+'
    if let Some(at) = find(w, b"        it0 = ") {
        let Some(end) = find_byte_from(w, at, b';') else { return false };
        if let Some(q) = find(&w[at..end], b" + ") {
            w[at + q + 1] = b'-';
            return true;
        }
        if let Some(q) = find(&w[at..end], b" - ") {
            w[at + q + 1] = b'+';
            return true;
        }
        return false;
    }
    // GL0 (atomics): add, max and min rotated, in place
    if find(w, b"atomic").is_some() {
        for (from, to) in [(b"atomicAdd(", b"atomicMax("), (b"atomicMax(", b"atomicMin("), (b"atomicMin(", b"atomicAdd(")] {
            if let Some(at) = find(w, from) {
                w[at..at + to.len()].copy_from_slice(to);
                return true;
            }
        }
    }
    let Some(store) = store_at(w) else { return false };
    let Some(end) = find_byte_from(w, store, b';') else { return false };
    let Some(plus) = find(&w[store..end], b" + ") else { return false };
    w[store + plus + 1] = b'-';
    true
}

/// SWAP's one wrong operator: the first select in the stored expression gets its two values exchanged, in place (the
/// rewriter writes select((f), (t), (c)), so the two spans are bracketed). False with none.
fn swap_select(w: &mut [u8]) -> bool {
    let Some(store) = store_at(w) else { return false };
    let Some(end) = find_byte_from(w, store, b';') else { return false };
    let Some(at) = find(&w[store..end], b"select(") else { return false };
    let a0 = store + at + 7;
    let Some(m0) = close_of(w, a0) else { return false };
    if m0 + 3 >= w.len() || w[m0 + 1] != b',' || w[m0 + 2] != b' ' {
        return false;
    }
    let a1 = m0 + 3;
    let Some(m1) = close_of(w, a1) else { return false };
    let mut tmp: Vec<u8> = Vec::with_capacity(m1 + 1 - a0);
    tmp.extend_from_slice(&w[a1..=m1]);
    tmp.extend_from_slice(b", ");
    tmp.extend_from_slice(&w[a0..=m0]);
    w[a0..=m1].copy_from_slice(&tmp);
    true
}

/// The bracket that closes the one at `open`.
fn close_of(w: &[u8], open: usize) -> Option<usize> {
    if open >= w.len() || w[open] != b'(' {
        return None;
    }
    let mut depth: usize = 0;
    for (j, &ch) in w.iter().enumerate().skip(open) {
        if ch == b'(' {
            depth += 1;
        }
        if ch == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(j);
            }
        }
    }
    None
}

/// Resets the RACE control when a run ends, however it ends.
struct RaceOff;

impl Drop for RaceOff {
    fn drop(&mut self) {
        INJECT_RACE.store(false, Ordering::Relaxed);
    }
}

/// Generate `count` cases of the kinds in `mask`, round robin, from `seed`; ask both readers to admit each, and with a
/// device judge each on it and through the interpreter. `rel` is the inexact band. OK, FALLBACK when no device exists
/// (the admission checks still ran), BAD_ARG for no kind or no case.
pub fn stz_gpu_fuzz_run(seed: u64, count: u64, mask: u32, rel: f64) -> Result<i32, String> {
    let mut run = run_state();
    run.result = [0.0; R_SLOTS];
    run.result[R_FIRST_BAD] = -1.0;
    run.result[R_FIRST_BAD_ELEM] = -1.0;
    run.first.clear();
    run.log.clear();
    let swap = mask & SWAP != 0;
    let mutate = mask & MUTATE != 0 || swap;
    INJECT_RACE.store(mask & RACE != 0, Ordering::Relaxed);
    let _race_off = RaceOff;
    let kinds = kinds_of(mask);
    if kinds.is_empty() || count == 0 {
        return Ok(gpu::BAD_ARG);
    }
    let nk = u64::try_from(kinds.len()).unwrap_or(1);
    let device = gpu::is_avail();
    let timer = Instant::now();
    // the elements the last case's guard let through: set where a case reaches its compare, and kept from an earlier
    // case by one that stops before it, as the Zig's g_written is
    let mut written: usize = 0;
    for i in 0..count {
        let c = generate(seed, i, kinds[usize::try_from(i % nk).unwrap_or(0)]);
        run.result[R_GENERATED] += 1.0;
        run.result[gen_slot(c.kind)] += 1.0;
        if find(&c.spec, b"when(").is_some() {
            run.result[R_WHEN] += 1.0;
        }
        if c.spec.is_empty() {
            run.bad(i, &c, R_REFUSED_BOTH, "the generator overflowed its buffer", -1);
            continue;
        }
        let a_wgsl = wgsl::transpile(&c.spec);
        let a_int = wgsl_interp::spec_compile(&c.spec);
        match (a_wgsl, a_int) {
            (Err(_), Err(_)) => {
                run.bad(i, &c, R_REFUSED_BOTH, "both readers refused it (a generator defect)", -1);
                continue;
            }
            (Err(_), Ok(())) => {
                run.bad(i, &c, R_ADMISSION_SPLIT, "the transpiler refused what the interpreter admitted", -1);
                continue;
            }
            (Ok(_), Err(_)) => {
                run.bad(i, &c, R_ADMISSION_SPLIT, "the interpreter refused what the transpiler admitted", -1);
                continue;
            }
            (Ok(mut out), Ok(())) => {
                if !device {
                    continue;
                }
                if mutate {
                    let changed = if swap { swap_select(&mut out) } else { mutate_wgsl(&mut out) };
                    if !changed {
                        continue;
                    }
                    run.result[R_MUTATED] += 1.0;
                }
                let before = run.result[R_DISAGREED] + run.result[R_WRITE_OUTSIDE];
                let kernel = gpu::stz_gpu_kernel_compile(&out);
                if kernel <= 0 {
                    run.bad(i, &c, R_COMPILE_FAILED, "the device refused the WGSL", -1);
                    // GL0: the compiler's own first words, which name the line
                    let fe = gpu::first_error();
                    let line = format!("  {}\n", String::from_utf8_lossy(&fe[..fe.len().min(400)]));
                    run.log_line(&line);
                    continue;
                }
                // the interpreter's program is the last one compiled: recompile it, since nothing else ran
                // between, but keep the order explicit
                let _ = wgsl_interp::spec_compile(&c.spec);
                run.run_case(i, &c, kernel, rel, &mut written)?;
                if mutate {
                    if run.result[R_DISAGREED] + run.result[R_WRITE_OUTSIDE] > before {
                        run.result[R_CAUGHT] += 1.0;
                    } else {
                        let line = format!(
                            "case {i}, kind {}: the mutant escaped (n {}, {written} elements written)\n",
                            c.kind, c.n
                        );
                        run.log_line(&line);
                    }
                }
            }
        }
    }
    run.result[R_WALL_MS] = f64_of_u64(u64::try_from(timer.elapsed().as_nanos()).unwrap_or(u64::MAX)) / 1e6;
    Ok(if device { gpu::OK } else { gpu::FALLBACK })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Xoshiro256.zig's own test "sequence": init(0).
    #[test]
    fn xoshiro_answers_zigs_test_vector() {
        let mut r = Rng::init(0);
        for w in [0x53175d61490b23df_u64, 0x61da6f3dc380d507, 0x5c0fdf91ec9a7bfc, 0x02eebf8c3bbe5e1a, 0x7eca04ebaf4a5eea] {
            assert_eq!(r.next(), w);
        }
    }

    /// uintLessThan(u64, 10) of Zig's own std.Random, seed 42 (the random crate's reference draws).
    #[test]
    fn less_than_answers_zigs_draws() {
        let mut r = Rng::init(42);
        let lt: Vec<u64> = (0..5).map(|_| r.uint_less_than_u64(10)).collect();
        assert_eq!(lt, vec![8, 3, 9, 7, 7]);
    }

    fn fnv1a64(b: &[u8]) -> u64 {
        b.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &x| (h ^ u64::from(x)).wrapping_mul(0x0000_0100_0000_01b3))
    }

    /// Run seed 20261028, every kind, indices 0 to 9: the length and the FNV-1a hash of each description as an
    /// independent reimplementation in Python of gpu_fuzz.zig's generator gives it (scratch fuzzref.py, whose
    /// std.Random draws were checked against a Zig 0.15.2 program's).
    #[test]
    fn the_generator_gives_the_reference_descriptions() {
        const REF: [(u8, u64, usize, u64); 120] = [
        (0, 0, 106, 0xe9ac2e1fb81f706c), (0, 1, 123, 0x59fd769c1cc5b8ec), (0, 2, 147, 0xdc7294514f81b5f5),
        (0, 3, 85, 0xc42a15916dd1c658), (0, 4, 59, 0x76cbb7a52cfd68ac), (0, 5, 145, 0x3b316a1198ccf1c9),
        (0, 6, 145, 0x72a70fdbc1d64308), (0, 7, 48, 0xe220f6f2189dd5b2), (0, 8, 59, 0x03e02be2db8853a1),
        (0, 9, 60, 0x6e407a281d0b8f50), (1, 0, 223, 0x8e8b6ea6aab3cd00), (1, 1, 138, 0xb34ca29651fab0f1),
        (1, 2, 119, 0xb0c76e8919951631), (1, 3, 179, 0xa808f944cea2c66b), (1, 4, 172, 0x206243820448250a),
        (1, 5, 175, 0x1d27416cefb6063a), (1, 6, 163, 0x60c80a779ffddb14), (1, 7, 156, 0xaf8ac953e915ec93),
        (1, 8, 207, 0x9b01e31a5748f030), (1, 9, 97, 0x4e266e68037bf331), (2, 0, 85, 0xbf39bfc84d2d0b8b),
        (2, 1, 99, 0x4111631f218be9f7), (2, 2, 198, 0xe15925f35d8f9b07), (2, 3, 122, 0x16f1488cff275bb6),
        (2, 4, 85, 0x3fec8ce98d023dd0), (2, 5, 126, 0x1c8d9fcc49a927d8), (2, 6, 197, 0xeb7755a7ec213a1c),
        (2, 7, 82, 0xbccff0c447ca0bf1), (2, 8, 101, 0x15168da2bfd7398a), (2, 9, 88, 0x6ae9e6135f1c1e06),
        (3, 0, 96, 0x8e5d20a30517b148), (3, 1, 162, 0xd682b514b318dcf1), (3, 2, 82, 0x0e0fd18276a3ca36),
        (3, 3, 118, 0x9c0c8214ce7902e7), (3, 4, 190, 0x5c0eb8a34ea76750), (3, 5, 77, 0x91641ece27a5fe0e),
        (3, 6, 78, 0xcc99caefbb6e7244), (3, 7, 88, 0x4d389255d7db1b55), (3, 8, 72, 0x0d6a1a93c2c21e9f),
        (3, 9, 101, 0x566cae28a3a07e27), (4, 0, 179, 0x66397802eba1efae), (4, 1, 271, 0xdacc466b7df08648),
        (4, 2, 103, 0xd110e734a4f5ac56), (4, 3, 169, 0x43f481b201ca96c6), (4, 4, 227, 0x5019615797bac6a8),
        (4, 5, 144, 0x53a314ac092c86f4), (4, 6, 222, 0x90ef81df82733269), (4, 7, 256, 0xd23eab40939bdbef),
        (4, 8, 330, 0x725496aa3d32673f), (4, 9, 197, 0x8b65e962ad98ff8d), (5, 0, 138, 0x4ccddf07b89b0ea8),
        (5, 1, 138, 0xb5d6277c3c41557a), (5, 2, 140, 0x46733b2d5f960f61), (5, 3, 138, 0x4161f515b21296f9),
        (5, 4, 138, 0x4ccddf07b89b0ea8), (5, 5, 353, 0xe91efd09cabab538), (5, 6, 348, 0x99ed0f72c7679a95),
        (5, 7, 351, 0x7116b2b406c01f8c), (5, 8, 342, 0xa57f6dff4151c977), (5, 9, 340, 0x1e1ed95253217c8d),
        (6, 0, 72, 0x1cc35aa25cf3f592), (6, 1, 154, 0x18e539253e5f6f22), (6, 2, 144, 0x31b37d00d9cffbe9),
        (6, 3, 222, 0xbc0357e3d05164c7), (6, 4, 148, 0x2c9312c13b518741), (6, 5, 197, 0xff01fbeadf5d8851),
        (6, 6, 136, 0x2903f58ecdbd898c), (6, 7, 202, 0x4058fffcfde42927), (6, 8, 115, 0x03874a1aea7c2e63),
        (6, 9, 103, 0x9405f04bd91ef937), (7, 0, 80, 0x2bb8132bcee9d6f3), (7, 1, 300, 0x4aebe7b5c43e64eb),
        (7, 2, 155, 0xc96cbd42b6b69baf), (7, 3, 108, 0xb320ffe383733529), (7, 4, 57, 0x7c931562b5866cf1),
        (7, 5, 71, 0x6d97d05e067ef405), (7, 6, 200, 0x20b487012236be68), (7, 7, 173, 0xc65f9eae774b9117),
        (7, 8, 69, 0xd92183a7c9c8e381), (7, 9, 90, 0xe0048af2a17bc9ce), (8, 0, 64, 0x269941c0ef4de454),
        (8, 1, 186, 0x7f03f803cb30d091), (8, 2, 203, 0xfa3a5507684b4b77), (8, 3, 261, 0xa787b1e16b84758b),
        (8, 4, 137, 0x6a50835eca0f5d21), (8, 5, 319, 0x9fd76ea7546edc37), (8, 6, 53, 0xea5d7fc3f1b9f699),
        (8, 7, 250, 0x11b402a2fbf0815a), (8, 8, 55, 0xc01eb0d8b38f11ff), (8, 9, 233, 0x0fa8cf89cd023624),
        (9, 0, 62, 0x7d77a5255dcc8f8a), (9, 1, 110, 0x92ce13e7cdfcae02), (9, 2, 69, 0x8f19bcb3b8297c61),
        (9, 3, 201, 0x1ac039719790a631), (9, 4, 59, 0x3884b714aed20b56), (9, 5, 100, 0xb12ef5afa700848c),
        (9, 6, 199, 0xcc3fc34d5b26c343), (9, 7, 164, 0x2504e957198dc8b5), (9, 8, 98, 0x48f213af308a2305),
        (9, 9, 118, 0x34d8f83b2ac376ac), (10, 0, 97, 0x498104bb6264eba4), (10, 1, 98, 0x271a3e5be5a9e5c1),
        (10, 2, 98, 0x049e4d874857439a), (10, 3, 70, 0xc2172485e963c577), (10, 4, 118, 0x492ca58ba24bf156),
        (10, 5, 118, 0x1699c6b546ada94b), (10, 6, 111, 0x15102025e2ba3975), (10, 7, 95, 0x33f994b41aa4ba00),
        (10, 8, 72, 0x2589d7eacdf69b99), (10, 9, 103, 0x5cb2d14743f8e90f), (11, 0, 84, 0x037db3f5f92a5bab),
        (11, 1, 110, 0x2ec8449434274c06), (11, 2, 85, 0xae10deb176984598), (11, 3, 103, 0x29cf07cf58e149ae),
        (11, 4, 88, 0xe58621b087389910), (11, 5, 103, 0x6da6c86bdc4559df), (11, 6, 102, 0x62a97aefd5062c4b),
        (11, 7, 105, 0x1faea16e74723b94), (11, 8, 104, 0x16aad04a91eebb2f), (11, 9, 104, 0x15b40b461e1b5f52),
        ];
        for (kind, index, len, hash) in REF {
            let spec = generate(20261028, index, kind).spec;
            assert_eq!((spec.len(), fnv1a64(&spec)), (len, hash), "kind {kind}, case {index}");
        }
    }

    /// gpu_fuzz.zig's test "the fuzz: every generated description is admitted by both readers, and the interpreter
    /// runs it": run 20261028, every kind, cases 0 to 59 -- part D1's transpiler and part D2's interpreter both admit
    /// each description, and the interpreter runs it over the case's own inputs to the end.
    #[test]
    fn every_description_is_admitted_by_both_readers_and_the_interpreter_runs_it() {
        let mut refused = 0;
        let mut split = 0;
        let mut ran = 0;
        for kind in 0..12u8 {
            for i in 0..60u64 {
                let c = generate(20261028, i, kind);
                assert!(!c.spec.is_empty());
                let a = wgsl::transpile(&c.spec).is_ok();
                let b = wgsl_interp::spec_compile(&c.spec).is_ok();
                if !a && !b {
                    refused += 1;
                    continue;
                }
                if a != b {
                    split += 1;
                    continue;
                }
                let host = fill_inputs(&c);
                let ins: Vec<&[f32]> = host.iter().map(Vec::as_slice).collect();
                let lens: Vec<f64> = (0..c.n_ins).map(|k| f64_of_usize(c.in_len[k])).collect();
                let mut reference = vec![0f32; (c.n * usize::from(c.out_w)).max(64)];
                let r = wgsl_interp::spec_eval_masked(&ins, &lens, &c.sc[..c.n_sc], c.n, &mut reference, None);
                assert!(r.is_ok(), "kind {kind}, case {i}");
                ran += 1;
            }
        }
        assert_eq!((refused, split, ran), (0, 0, 12 * 60));
    }

    #[test]
    fn the_controls_change_one_operator_in_place() {
        let mut w = b"let o_ = (a + b);".to_vec();
        assert!(mutate_wgsl(&mut w));
        assert_eq!(w, b"let o_ = (a - b);");
        let mut s = b"v_res[i] = select((f(1)), (t), (c));".to_vec();
        assert!(swap_select(&mut s));
        assert_eq!(s, b"v_res[i] = select((t), (f(1)), (c));");
        assert_eq!(close_of(b"((a)(b))", 0), Some(7));
    }

    #[test]
    fn the_fuzz_is_deterministic() {
        for kind in 0..12u8 {
            assert_eq!(generate(7, 42, kind).spec, generate(7, 42, kind).spec);
            assert!(!generate(7, 42, kind).spec.is_empty());
        }
    }
}
