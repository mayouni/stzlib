//! What tier 1 (logic.rs) and tier 2 (query.rs) share: how a symbol is written back, what a number and a name are, the
//! stratification graph, and the figure of the bytes a program holds.
//!
//! Ported from `engine/src/logic.zig` (stzlib 9f08c4dec): `writeSym`, `isIdent`, `parseNum`, `Edge`, `Graph` (Tarjan's
//! components, iterative, numbered as the Zig numbers them), which query.zig imports from it.
//!
//! THE BYTES A PROGRAM HOLDS. The Zig counts every byte its program's allocator hands out (a counting allocator wrapping
//! the C allocator), so its `bytes` and `peakbytes` are the sizes Zig's own containers ask for. Rust's containers grow
//! by other steps, and a counting allocator here would be a `GlobalAlloc`, which is unsafe code outside a C call. So
//! `Counting` holds the bytes a program's containers hold (their capacities), noted at each step of the work: the
//! figures are this library's own, of the same order as the Zig's, never equal to them (a divergence in the batch's
//! report).

/// No component, no index: Zig's `maxInt(u32)`.
pub const NONE: u32 = u32::MAX;

/// The bytes one program holds now, and the most it held since its birth or the last reset.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counting {
    pub now: usize,
    pub peak: usize,
}

impl Counting {
    /// The program holds `now` bytes at this step.
    pub fn note(&mut self, now: usize) {
        self.now = now;
        if now > self.peak {
            self.peak = now;
        }
    }

    /// The peak starts again from the bytes held now (to measure one run).
    pub fn reset_peak(&mut self) {
        self.peak = self.now;
    }
}

/// The bytes a vector holds: its capacity times the size of one item.
pub fn vec_bytes<T>(v: &Vec<T>) -> usize {
    v.capacity().saturating_mul(std::mem::size_of::<T>())
}

/// The bytes a vector of byte vectors holds, the inner ones counted.
pub fn texts_bytes(v: &Vec<Vec<u8>>) -> usize {
    v.iter().fold(vec_bytes(v), |n, t| n.saturating_add(t.capacity()))
}

/// A double that is a whole number from 0 below 2^64, as that u64 (the seam's reading of an exact number).
pub fn whole_u64(f: f64) -> Option<u64> {
    stz_seam::exact_u64(f)
}

/// A u64 as the nearest double, as Zig's `@floatFromInt` rounds it: the high half times 2^32 is exact, and the one
/// addition rounds once.
pub fn f64_of_u64(x: u64) -> f64 {
    let hi = u32::try_from(x >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(x & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// A usize as the nearest double.
pub fn f64_of_usize(x: usize) -> f64 {
    f64_of_u64(u64::try_from(x).unwrap_or(u64::MAX))
}

/// A symbol as the program would write it: bare when it is a name or a number, else quoted, with `"` and `\` escaped.
pub fn write_sym(s: &[u8], w: &mut Vec<u8>) {
    if is_ident(s) || parse_num(s).is_some() {
        w.extend_from_slice(s);
        return;
    }
    w.push(b'"');
    for &ch in s {
        if ch == b'"' || ch == b'\\' {
            w.push(b'\\');
        }
        w.push(ch);
    }
    w.push(b'"');
}

/// A name: a lower-case ASCII letter, then letters, digits and `_`, and not the word `not`.
pub fn is_ident(s: &[u8]) -> bool {
    let Some(&c0) = s.first() else { return false };
    if !c0.is_ascii_lowercase() {
        return false;
    }
    if !s.iter().all(|&ch| ch.is_ascii_alphanumeric() || ch == b'_') {
        return false;
    }
    s != b"not"
}

/// A number as the program writes one: an optional `-`, digits, and at most one `.` between digits.
pub fn parse_num(s: &[u8]) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let mut i: usize = 0;
    if s[0] == b'-' {
        i = 1;
    }
    if i >= s.len() {
        return None;
    }
    let mut digits: usize = 0;
    let mut dot = false;
    while i < s.len() {
        if s[i].is_ascii_digit() {
            digits += 1;
        } else if s[i] == b'.' && !dot && digits > 0 {
            dot = true;
            if i + 1 >= s.len() {
                return None;
            }
        } else {
            return None;
        }
        i += 1;
    }
    if digits == 0 {
        return None;
    }
    // the text is ASCII digits, '-' and '.', checked above, so it is UTF-8; Rust's parse rounds as Zig's parseFloat
    std::str::from_utf8(s).ok()?.parse::<f64>().ok()
}

/// One dependency of a head on a premise's predicate: `neg` when the premise is negated.
#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub from: u32,
    pub to: u32,
    pub neg: bool,
    pub line: u32,
}

/// Tarjan's components, iterative. `comp[v]` numbers components in reverse topological order of the condensation (a
/// component is numbered after every component it can reach), so evaluation goes from the highest number down.
pub struct Graph {
    pub comp: Vec<u32>,
    pub ncomp: u32,
}

struct Frame {
    v: u32,
    next: u32,
}

fn ix(x: u32) -> usize {
    // u32 to usize widens on every target this library is built for (64-bit)
    usize::try_from(x).unwrap_or(usize::MAX)
}

fn u32_of(x: usize) -> u32 {
    u32::try_from(x).unwrap_or(NONE)
}

impl Graph {
    pub fn build(n: usize, edges: &[Edge]) -> Graph {
        // adjacency: from -> to
        let mut start: Vec<u32> = vec![0; n + 1];
        for e in edges {
            start[ix(e.from) + 1] += 1;
        }
        for i in 1..n + 1 {
            start[i] += start[i - 1];
        }
        let mut adj: Vec<u32> = vec![0; edges.len()];
        let mut fill: Vec<u32> = start[0..n].to_vec();
        for e in edges {
            adj[ix(fill[ix(e.from)])] = e.to;
            fill[ix(e.from)] += 1;
        }
        let mut comp: Vec<u32> = vec![0; n];
        let mut index: Vec<u32> = vec![NONE; n];
        let mut low: Vec<u32> = vec![0; n];
        let mut on: Vec<bool> = vec![false; n];
        let mut stack: Vec<u32> = Vec::new();
        let mut call: Vec<Frame> = Vec::new();
        let mut counter: u32 = 0;
        let mut ncomp: u32 = 0;
        for root in 0..n {
            if index[root] != NONE {
                continue;
            }
            call.push(Frame { v: u32_of(root), next: start[root] });
            index[root] = counter;
            low[root] = counter;
            counter += 1;
            stack.push(u32_of(root));
            on[root] = true;
            while let Some(top) = call.last_mut() {
                let v = ix(top.v);
                if top.next < start[v + 1] {
                    let w = adj[ix(top.next)];
                    top.next += 1;
                    let wi = ix(w);
                    if index[wi] == NONE {
                        index[wi] = counter;
                        low[wi] = counter;
                        counter += 1;
                        stack.push(w);
                        on[wi] = true;
                        call.push(Frame { v: w, next: start[wi] });
                    } else if on[wi] {
                        low[v] = low[v].min(index[wi]);
                    }
                } else {
                    if low[v] == index[v] {
                        while let Some(w) = stack.pop() {
                            on[ix(w)] = false;
                            comp[ix(w)] = ncomp;
                            if ix(w) == v {
                                break;
                            }
                        }
                        ncomp += 1;
                    }
                    call.pop();
                    if let Some(up) = call.last() {
                        let u = ix(up.v);
                        low[u] = low[u].min(low[v]);
                    }
                }
            }
        }
        Graph { comp, ncomp }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_numbers_and_names() {
        assert!(is_ident(b"edge_2"));
        assert!(!is_ident(b"not"));
        assert!(!is_ident(b"Edge"));
        assert_eq!(parse_num(b"-12.5"), Some(-12.5));
        assert_eq!(parse_num(b"1."), None);
        assert_eq!(parse_num(b"-.5"), None);
        assert_eq!(parse_num(b"-"), None);
        let mut w = Vec::new();
        write_sym(b"a b\"c", &mut w);
        assert_eq!(w, b"\"a b\\\"c\"".to_vec());
    }

    #[test]
    fn components_in_reverse_topological_order() {
        // 0 -> 1 -> 2 -> 1: {1, 2} is reached from 0, so it is numbered first
        let e = |from, to| Edge { from, to, neg: false, line: 1 };
        let g = Graph::build(3, &[e(0, 1), e(1, 2), e(2, 1)]);
        assert_eq!(g.ncomp, 2);
        assert_eq!(g.comp[1], g.comp[2]);
        assert!(g.comp[0] > g.comp[1]);
    }
}
