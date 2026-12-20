//! The layered and force layouts of the graph group, ported from `engine/src/graph_layout.zig` at stzlib 9f08c4dec,
//! function for function: the same passes in the same order and the same arithmetic in the same order (u32 where the
//! Zig counts in u32, so an overflow or an index outside a list stops the same inputs; here it is a panic, which the
//! seam refuses). The Zig's own comments say why each pass exists; this file keeps only what the code needs.
//!
//! Where this file does not follow the Zig, each case is in the group's report:
//! * scratch arrays the Zig allocates and leaves unwritten for a node no rank holds (positions, ranks) start at 0
//!   here; the Zig reads whatever the allocator left;
//! * `crossings` given a position 0 (positions count from 1): the Zig's Fenwick insert loops on index 0 until a u32
//!   counter overflows (about four billion steps, then the host stops); here it is refused at once;
//! * `shift_subtree` on a subtree that holds a cycle (a self-loop included): the Zig loops for ever; here it is refused
//!   once it has shifted more nodes than an acyclic subtree can hold;
//! * `force`'s cooling factor 0.94^i is computed by a port of Zig 0.15.2's `std.math.pow` and `ldexp` for f32, not by
//!   the C library, so the temperature is the Zig's to the last bit.

use std::cmp::Ordering;
use stz_zmath::ZigMath32;

pub const OK: i32 = 0;
pub const BAD_ARG: i32 = 3;

/// A list value as an index (u32 to usize widens on every target this engine is built for).
fn u(v: u32) -> usize {
    v as usize
}

/// A rank as the u32 the Zig stores: its `@intCast`, which stops the host past u32; here a panic, refused.
fn to_u32(i: usize) -> u32 {
    u32::try_from(i).expect("a rank or node index past the largest u32")
}

// ---- the barycentre sweep and the crossing count -----------------------------------------------------------------

#[derive(Clone, Copy)]
struct Key {
    bary: f64,
    id: u32,
}

/// The total order (barycentre, then id), so the result does not depend on which sort runs it. A barycentre is a mean
/// of positions, never NaN.
fn key_order(a: &Key, b: &Key) -> Ordering {
    if a.bary != b.bary {
        if a.bary < b.bary { Ordering::Less } else { Ordering::Greater }
    } else {
        a.id.cmp(&b.id)
    }
}

/// Barycentre sweeps down a layered graph, keeping the order with the fewest crossings seen (the input order is the
/// first). `off`/`src` are the in-edge CSR; `order` is rewritten in place.
#[allow(clippy::too_many_arguments)]
pub fn sweep(
    off: &[u32],
    src: &[u32],
    layer: &[u32],
    order: &mut [u32],
    starts: &[u32],
    nsweeps: u32,
    eu: &[u32],
    ev: &[u32],
) -> i32 {
    let n = order.len();
    if n == 0 || starts.len() < 2 {
        return BAD_ARG;
    }
    let mut pos = vec![0u32; n];
    let mut best_order = vec![0u32; n];
    let mut widest = 0usize;
    for l in 0..starts.len() - 1 {
        let w = starts[l + 1] - starts[l];
        if u(w) > widest {
            widest = u(w);
        }
    }
    let mut keys = vec![Key { bary: 0.0, id: 0 }; widest];

    write_positions(order, starts, &mut pos);
    let mut best = crossings(eu, ev, layer, &pos, starts);
    best_order.copy_from_slice(order);

    for _s in 0..nsweeps {
        write_positions(order, starts, &mut pos);
        // layer 0 has no predecessors to average, so it never moves
        for l in 1..starts.len() - 1 {
            let lo = starts[l];
            let hi = starts[l + 1];
            let w = hi - lo;
            if w < 2 {
                continue;
            }
            for (k, key) in keys.iter_mut().enumerate().take(u(w)) {
                let v = order[u(lo) + k];
                let e0 = off[u(v)];
                let e1 = off[u(v + 1)];
                let mut sum = 0.0f64;
                let mut cnt: u32 = 0;
                let mut q = e0;
                while q < e1 {
                    let pu = src[u(q)];
                    if layer[u(pu)] + 1 == layer[u(v)] {
                        sum += f64::from(pos[u(pu)]);
                        cnt += 1;
                    }
                    q += 1;
                }
                *key = Key { bary: if cnt == 0 { f64::from(pos[u(v)]) } else { sum / f64::from(cnt) }, id: v };
            }
            keys[..u(w)].sort_unstable_by(key_order);
            for k in 0..u(w) {
                order[u(lo) + k] = keys[k].id;
            }
        }
        write_positions(order, starts, &mut pos);
        let c = crossings(eu, ev, layer, &pos, starts);
        if c < best {
            best = c;
            best_order.copy_from_slice(order);
        }
    }

    order.copy_from_slice(&best_order);
    write_positions(order, starts, &mut pos);
    OK
}

fn write_positions(order: &[u32], starts: &[u32], pos: &mut [u32]) {
    for l in 0..starts.len() - 1 {
        let mut i = starts[l];
        let mut p: u32 = 1;
        while i < starts[l + 1] {
            pos[u(order[u(i)])] = p;
            p += 1;
            i += 1;
        }
    }
}

/// Edge crossings between adjacent layers, counted as inversions with a Fenwick tree. Positions count from 1.
pub fn crossings(eu: &[u32], ev: &[u32], layer: &[u32], pos: &[u32], starts: &[u32]) -> f64 {
    let ne = eu.len();
    if ne == 0 || starts.len() < 2 {
        return 0.0;
    }
    let nlayers = starts.len() - 1;

    let mut counts = vec![0u32; nlayers];
    for &a in eu {
        let l = layer[u(a)];
        if u(l) < nlayers {
            counts[u(l)] += 1;
        }
    }
    let mut lstart = vec![0u32; nlayers + 1];
    let mut acc: u32 = 0;
    for l in 0..nlayers {
        lstart[l] = acc;
        acc += counts[l];
    }
    lstart[nlayers] = acc;

    let mut pairs = vec![[0u32; 2]; ne];
    let mut fill = vec![0u32; nlayers];
    for e in 0..ne {
        let l = layer[u(eu[e])];
        if u(l) >= nlayers {
            continue;
        }
        pairs[u(lstart[u(l)] + fill[u(l)])] = [pos[u(eu[e])], pos[u(ev[e])]];
        fill[u(l)] += 1;
    }

    let mut maxw = 0usize;
    for l in 0..nlayers {
        let w = starts[l + 1] - starts[l];
        if u(w) > maxw {
            maxw = u(w);
        }
    }
    let mut bit = vec![0u32; maxw + 2];

    let mut total = 0.0f64;
    for l in 0..nlayers {
        let lo = lstart[l];
        let hi = lstart[l + 1];
        let m = hi - lo;
        if m < 2 {
            continue;
        }
        let seg = &mut pairs[u(lo)..u(hi)];
        seg.sort_unstable_by(|a, b| a[0].cmp(&b[0]).then(a[1].cmp(&b[1])));

        bit.fill(0);
        let mut placed: u32 = 0;
        for pr in seg.iter() {
            // how many already-placed lower endpoints sit strictly right of this one
            let mut i = pr[1];
            let mut le: u32 = 0;
            while i > 0 {
                le += bit[u(i)];
                i -= i & (!i).wrapping_add(1);
            }
            total += f64::from(placed - le);
            let mut j = pr[1];
            // the Zig's loop never advances from index 0: it adds to bit[0] until the counter overflows
            assert!(j != 0, "a lower endpoint at position 0, and positions count from 1");
            while u(j) <= maxw {
                bit[u(j)] += 1;
                j += j & (!j).wrapping_add(1);
            }
            placed += 1;
        }
    }
    total
}

// ---- force layout --------------------------------------------------------------------------------------------------

/// Zig 0.15.2's `std.math.frexp` for a normal f32: the significand in [0.5, 1) and the exponent.
fn frexp_f32(x: f32) -> (f32, i32) {
    let bits = x.to_bits();
    let biased = i32::try_from((bits >> 23) & 0xff).unwrap_or(0);
    let sig = f32::from_bits((bits & 0x807f_ffff) | (126 << 23));
    (sig, biased - 126)
}

/// Zig 0.15.2's `std.math.ldexp` for f32 (its `scalbn`): x * 2^n, rounded as the Zig rounds a subnormal result.
fn ldexp_f32(x: f32, n: i32) -> f32 {
    const MANTISSA_BITS: i32 = 23;
    const MAX_BIASED_EXPONENT: i32 = 254;
    const MANTISSA_MASK: u32 = (1 << 23) - 1;
    let repr = x.to_bits();
    let sign_bit = repr & (1 << 31);
    if x.is_nan() || !x.is_finite() {
        return x;
    }
    let mut exponent = i32::try_from((repr << 1) >> (MANTISSA_BITS + 1)).unwrap_or(0);
    if exponent == 0 {
        exponent += 8 - i32::try_from((repr << 1).leading_zeros()).unwrap_or(32);
    }
    let shift = |k: i32| u32::try_from(k).expect("a shift outside 0..32");
    if n >= 0 {
        if n > MAX_BIASED_EXPONENT - exponent {
            return f32::from_bits(f32::INFINITY.to_bits() | sign_bit);
        } else if exponent + n <= 0 {
            return f32::from_bits((repr << shift(n)) | sign_bit);
        } else if exponent <= 0 {
            let mut result = shift(n + exponent) << MANTISSA_BITS;
            result |= (repr << shift(1 - exponent)) & MANTISSA_MASK;
            return f32::from_bits(result | sign_bit);
        }
        f32::from_bits(repr + (shift(n) << MANTISSA_BITS))
    } else {
        if n <= -exponent {
            if n < -(MANTISSA_BITS + exponent) {
                return f32::from_bits(sign_bit);
            }
            let sh = shift((-n).min(-(exponent + n) + 1));
            let exact_tie = repr.trailing_zeros() == sh - 1;
            let mut result = repr & MANTISSA_MASK;
            result |= u32::from(exponent > 0) << MANTISSA_BITS;
            result >>= sh - 1;
            result = ((result + 1) >> 1) & !u32::from(exact_tie);
            return f32::from_bits(result | sign_bit);
        }
        f32::from_bits(repr - (shift(-n) << MANTISSA_BITS))
    }
}

/// Zig 0.15.2's `std.math.pow(f32, x, y)` for the case the force layout calls: x = 0.94 and y a whole number from 0
/// (an iteration index), so the fraction part is 0 and the special cases of NaN, infinity and 0 never arise.
pub(crate) fn pow_whole_f32(x: f32, y: f32) -> f32 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if y == 1.0 {
        return x;
    }
    let yi = y.abs().trunc();
    if yi >= 2_147_483_648.0 {
        return (y * x.zln()).zexp();
    }
    let mut a1: f32 = 1.0;
    let mut ae: i32 = 0;
    let (mut x1, mut xe) = frexp_f32(x);
    // exact: yi is whole and below 2^31, checked above (the Zig's @intFromFloat into i32)
    let mut i = yi as i32;
    while i != 0 {
        const OVERFLOW_SHIFT: i32 = 9;
        if xe < -(1 << OVERFLOW_SHIFT) || (1 << OVERFLOW_SHIFT) < xe {
            ae += xe;
            break;
        }
        if i & 1 == 1 {
            a1 *= x1;
            ae += xe;
        }
        x1 *= x1;
        xe <<= 1;
        if x1 < 0.5 {
            x1 += x1;
            xe -= 1;
        }
        i >>= 1;
    }
    if y < 0.0 {
        a1 = 1.0 / a1;
        ae = -ae;
    }
    ldexp_f32(a1, ae)
}

/// Fruchterman-Reingold, seeded and deterministic: `pos` is 2n floats (x, y per node), written in place. `off`/`src`
/// are the edges each node is attracted along.
pub fn force(off: &[u32], src: &[u32], pos: &mut [f32], iters: u32, k: f32) -> i32 {
    let n = pos.len() / 2;
    if n == 0 {
        return BAD_ARG;
    }
    if off.len() < n + 1 {
        return BAD_ARG;
    }
    let mut disp = vec![0.0f32; n * 2];
    for it in 0..iters {
        // @floatFromInt of the iteration index, rounded to f32 as the Zig rounds it
        let temp: f32 = 100.0 * pow_whole_f32(0.94, it as f32);
        disp.fill(0.0);
        for i in 0..n {
            let px = pos[i * 2];
            let py = pos[i * 2 + 1];
            let mut dx: f32 = 0.0;
            let mut dy: f32 = 0.0;
            for j in 0..n {
                if j == i {
                    continue;
                }
                let ox = px - pos[j * 2];
                let oy = py - pos[j * 2 + 1];
                let mut d2 = ox * ox + oy * oy;
                if d2 < 0.01 {
                    d2 = 0.01;
                }
                let f = (k * k) / d2;
                dx += ox * f;
                dy += oy * f;
            }
            let s = off[i];
            let e = off[i + 1];
            let mut q = s;
            while q < e {
                let j = u(src[u(q)]);
                q += 1;
                if j >= n {
                    continue;
                }
                let ox = pos[j * 2] - px;
                let oy = pos[j * 2 + 1] - py;
                let d = (ox * ox + oy * oy).sqrt();
                if d > 0.0001 {
                    let f = d / k;
                    dx += ox * f;
                    dy += oy * f;
                }
            }
            disp[i * 2] = dx;
            disp[i * 2 + 1] = dy;
        }
        for i in 0..n {
            let dx = disp[i * 2];
            let dy = disp[i * 2 + 1];
            let mag = (dx * dx + dy * dy).sqrt();
            if mag > 0.0001 {
                let capped = mag.min(temp);
                pos[i * 2] += dx / mag * capped;
                pos[i * 2 + 1] += dy / mag * capped;
            }
        }
    }
    OK
}

// ---- x coordinates of a layered graph ------------------------------------------------------------------------------

/// A node's extra half-width demand, or 0 when none was given (an empty list, an index past it, or NaN).
fn demand(extra: &[f64], v: u32) -> f64 {
    if extra.is_empty() {
        return 0.0;
    }
    let i = u(v);
    if i >= extra.len() {
        return 0.0;
    }
    let d = extra[i];
    if d.is_nan() {
        return 0.0;
    }
    d
}

/// The CSRs and order a coordinate pass reads.
pub struct Layered<'a> {
    pub in_off: &'a [u32],
    pub in_src: &'a [u32],
    pub out_off: &'a [u32],
    pub out_dst: &'a [u32],
    pub order: &'a [u32],
    pub starts: &'a [u32],
}

/// X coordinates for a layered graph whose order is decided: per-layer isotonic regression against the neighbours,
/// then the alignment, territory, family-air, centring and straddle passes. `x` is one value per node. Answers OK, or
/// BAD_ARG before anything is written when the CSR is malformed.
pub fn coords(g: &Layered, sep: f64, iters: u32, extra: &[f64], peers: bool, x: &mut [f64]) -> i32 {
    let n = x.len();
    if g.order.len() != n {
        return BAD_ARG;
    }
    if g.starts.len() < 2 {
        return BAD_ARG;
    }
    if g.in_off.len() != n + 1 || g.out_off.len() != n + 1 {
        return BAD_ARG;
    }
    if !(sep > 0.0) {
        return BAD_ARG;
    }
    if !extra.is_empty() && extra.len() != n {
        return BAD_ARG;
    }
    let nl = g.starts.len() - 1;
    if u(g.starts[nl]) != n {
        return BAD_ARG;
    }
    if g.order.iter().any(|&v| u(v) >= n) {
        return BAD_ARG;
    }
    let mut maxw = 0usize;
    for l in 0..nl {
        if g.starts[l + 1] < g.starts[l] {
            return BAD_ARG;
        }
        let w = g.starts[l + 1] - g.starts[l];
        if u(w) > maxw {
            maxw = u(w);
        }
    }
    if maxw == 0 {
        return OK;
    }
    let mut scratch = Scratch { t: vec![0.0; maxw], bval: vec![0.0; maxw], bcnt: vec![0.0; maxw], cofs: vec![0.0; maxw] };

    // the even spread, accumulating the same demands the relaxation enforces
    for l in 0..nl {
        let mut k = 0usize;
        let mut acc = 0.0f64;
        while u(g.starts[l]) + k < u(g.starts[l + 1]) {
            let v = g.order[u(g.starts[l]) + k];
            if k > 0 {
                let prev = g.order[u(g.starts[l]) + k - 1];
                acc += sep + demand(extra, prev) + demand(extra, v);
            }
            x[u(v)] = acc;
            k += 1;
        }
    }

    for _it in 0..iters {
        for l in 1..nl {
            relax_layer(g.in_off, g.in_src, g, l, sep, extra, x, &mut scratch);
        }
        let mut lu = nl - 1;
        while lu > 0 {
            lu -= 1;
            relax_layer(g.out_off, g.out_dst, g, lu, sep, extra, x, &mut scratch);
        }
        for lb in 0..nl {
            relax_layer_both(g, lb, sep, extra, x, &mut scratch);
        }
    }

    snap_align(g, sep, extra, peers, x);
    if is_forest(g.in_off, n) {
        tidy_territories(g, sep, extra, x);
    }
    family_air(g, sep, extra, x);
    snap_align(g, sep, extra, peers, x);
    center_parents(g, sep, extra, peers, x);
    sibling_straddle(g, sep, extra, x);
    OK
}

/// The scratch arrays of the layer solver, sized once for the widest layer.
struct Scratch {
    t: Vec<f64>,
    bval: Vec<f64>,
    bcnt: Vec<f64>,
    cofs: Vec<f64>,
}

/// Two nodes are siblings when their parent sets meet.
fn shares_parent(in_off: &[u32], in_src: &[u32], a: u32, b: u32) -> bool {
    let mut i = in_off[u(a)];
    while i < in_off[u(a + 1)] {
        let mut j = in_off[u(b)];
        while j < in_off[u(b + 1)] {
            if in_src[u(i)] == in_src[u(j)] {
                return true;
            }
            j += 1;
        }
        i += 1;
    }
    false
}

/// Opens 0.40 of a separation between two neighbours of a rank that share no parent, sliding the rest of the rank.
fn family_air(g: &Layered, sep: f64, extra: &[f64], x: &mut [f64]) {
    let nl = g.starts.len() - 1;
    for l in 0..nl {
        let s = g.starts[l];
        let e = g.starts[l + 1];
        let mut k = s + 1;
        while k < e {
            let prev = g.order[u(k - 1)];
            let cur = g.order[u(k)];
            if !shares_parent(g.in_off, g.in_src, prev, cur) {
                let want = x[u(prev)] + sep + demand(extra, prev) + demand(extra, cur) + sep * 0.40;
                let need = want - x[u(cur)];
                if need > 0.0 {
                    let mut j = k;
                    while j < e {
                        x[u(g.order[u(j)])] += need;
                        j += 1;
                    }
                }
            }
            k += 1;
        }
    }
}

/// The rank of every node a rank holds (0 for a node none holds).
fn ranks(g: &Layered, n: usize) -> Vec<u32> {
    let mut rank = vec![0u32; n];
    let mut rl = 0usize;
    while rl + 1 < g.starts.len() {
        let mut rk = g.starts[rl];
        while rk < g.starts[rl + 1] {
            rank[u(g.order[u(rk)])] = to_u32(rl);
            rk += 1;
        }
        rl += 1;
    }
    rank
}

/// A parent stands at the middle of its owned children (all its children among peers), over the child that carries
/// the longest owned continuation when exactly one does, over the median child among an odd number of peers --
/// when the whole distance is free.
fn center_parents(g: &Layered, sep: f64, extra: &[f64], peers: bool, x: &mut [f64]) {
    let (in_off, out_off, out_dst, order, starts) = (g.in_off, g.out_off, g.out_dst, g.order, g.starts);
    let n = x.len();
    let mut height = vec![0u32; n];
    let rank = ranks(g, n);
    let mut hl = starts.len() - 1;
    while hl > 0 {
        hl -= 1;
        let mut hk = starts[hl];
        while hk < starts[hl + 1] {
            let v = order[u(hk)];
            let mut hj = out_off[u(v)];
            let mut best: u32 = 0;
            while hj < out_off[u(v + 1)] {
                let c = out_dst[u(hj)];
                hj += 1;
                if c == v || rank[u(c)] <= rank[u(v)] || in_off[u(c + 1)] - in_off[u(c)] != 1 {
                    continue;
                }
                if height[u(c)] + 1 > best {
                    best = height[u(c)] + 1;
                }
            }
            height[u(v)] = best;
            hk += 1;
        }
    }

    let mut l = starts.len() - 1;
    while l > 0 {
        l -= 1;
        let s = starts[l];
        let e = starts[l + 1];
        let mut k = s;
        while k < e {
            let kk = k;
            k += 1;
            let v = order[u(kk)];
            if out_off[u(v + 1)] - out_off[u(v)] < 1 {
                continue;
            }
            let mut clo = 0.0f64;
            let mut chi = 0.0f64;
            let mut owned: u32 = 0;
            let mut j = out_off[u(v)];
            while j < out_off[u(v + 1)] {
                let c = out_dst[u(j)];
                j += 1;
                if c == v || rank[u(c)] <= rank[u(v)] || (!peers && in_off[u(c + 1)] - in_off[u(c)] != 1) {
                    continue;
                }
                let cx = x[u(c)];
                if owned == 0 {
                    clo = cx;
                    chi = cx;
                } else {
                    if cx < clo {
                        clo = cx;
                    }
                    if cx > chi {
                        chi = cx;
                    }
                }
                owned += 1;
            }
            if owned < 1 {
                continue;
            }
            let mut target = (clo + chi) / 2.0;
            let mut best_h: u32 = 0;
            let mut best_c: u32 = 0;
            let mut ties: u32 = 0;
            j = out_off[u(v)];
            while j < out_off[u(v + 1)] {
                let c = out_dst[u(j)];
                j += 1;
                if c == v || rank[u(c)] <= rank[u(v)] || in_off[u(c + 1)] - in_off[u(c)] != 1 {
                    continue;
                }
                // the Zig's two inner branches (a taller child; the first child) make the same three assignments
                if height[u(c)] > best_h || ties == 0 {
                    best_h = height[u(c)];
                    best_c = c;
                    ties = 1;
                } else if height[u(c)] == best_h {
                    ties += 1;
                }
            }
            if ties == 1 && best_h > 0 && !peers {
                target = x[u(best_c)];
            }
            if peers && owned % 2 == 1 {
                let mut jj = out_off[u(v)];
                while jj < out_off[u(v + 1)] {
                    let c1 = out_dst[u(jj)];
                    jj += 1;
                    if c1 == v || rank[u(c1)] <= rank[u(v)] {
                        continue;
                    }
                    let mut left: u32 = 0;
                    let mut j2 = out_off[u(v)];
                    while j2 < out_off[u(v + 1)] {
                        let c2 = out_dst[u(j2)];
                        j2 += 1;
                        if c2 == v || c2 == c1 || rank[u(c2)] <= rank[u(v)] {
                            continue;
                        }
                        if x[u(c2)] < x[u(c1)] {
                            left += 1;
                        }
                    }
                    if left == owned / 2 {
                        target = x[u(c1)];
                        break;
                    }
                }
            }
            let mid = target;
            if (mid - x[u(v)]).abs() < 0.0001 {
                continue;
            }
            if kk > s {
                let p = order[u(kk - 1)];
                if mid < x[u(p)] + sep + demand(extra, p) + demand(extra, v) {
                    continue;
                }
            }
            if kk + 1 < e {
                let nx = order[u(kk + 1)];
                if mid > x[u(nx)] - sep - demand(extra, nx) - demand(extra, v) {
                    continue;
                }
            }
            x[u(v)] = mid;
        }
    }
}

/// Two passes: a node moves EXACTLY onto the nearest neighbour's position within 0.75 sep (parents first) when its
/// rank's separations allow; then the centring, the straddle, and the leaves.
pub fn snap_align(g: &Layered, sep: f64, extra: &[f64], peers: bool, x: &mut [f64]) {
    let (in_off, in_src, out_off, out_dst, order, starts) = (g.in_off, g.in_src, g.out_off, g.out_dst, g.order, g.starts);
    let nl = starts.len() - 1;
    let tol = sep * 0.75;
    for _pass in 0..2 {
        for l in 0..nl {
            let s = starts[l];
            let e = starts[l + 1];
            let mut k = s;
            while k < e {
                let kk = k;
                k += 1;
                let v = order[u(kk)];
                let mut best = tol;
                let mut target = 0.0f64;
                let mut found = false;
                let mut j = in_off[u(v)];
                while j < in_off[u(v + 1)] {
                    let c = x[u(in_src[u(j)])];
                    let d = (c - x[u(v)]).abs();
                    if d > 0.0001 && d < best {
                        best = d;
                        target = c;
                        found = true;
                    }
                    j += 1;
                }
                j = out_off[u(v)];
                while j < out_off[u(v + 1)] {
                    let c = x[u(out_dst[u(j)])];
                    let d = (c - x[u(v)]).abs();
                    if d > 0.0001 && d < best {
                        best = d;
                        target = c;
                        found = true;
                    }
                    j += 1;
                }
                if !found {
                    continue;
                }
                if kk > s {
                    let p = order[u(kk - 1)];
                    if target < x[u(p)] + sep + demand(extra, p) + demand(extra, v) {
                        continue;
                    }
                }
                if kk + 1 < e {
                    let nx = order[u(kk + 1)];
                    if target > x[u(nx)] - sep - demand(extra, nx) - demand(extra, v) {
                        continue;
                    }
                }
                x[u(v)] = target;
            }
        }
    }
    center_parents(g, sep, extra, peers, x);
    sibling_straddle(g, sep, extra, x);
    follow_leaves(g, sep, extra, x);
}

/// A node with exactly one neighbour (not itself) moves onto that neighbour's position when it is the only node of its
/// rank hanging from it, and the move is free.
fn follow_leaves(g: &Layered, sep: f64, extra: &[f64], x: &mut [f64]) {
    let (in_off, in_src, out_off, out_dst, order, starts) = (g.in_off, g.in_src, g.out_off, g.out_dst, g.order, g.starts);
    let n = x.len();
    let nl = starts.len() - 1;
    let rank = ranks(g, n);
    for l in 0..nl {
        let s = starts[l];
        let e = starts[l + 1];
        let mut k = s;
        while k < e {
            let kk = k;
            k += 1;
            let v = order[u(kk)];
            let mut w: u32 = 0;
            let mut deg: u32 = 0;
            let mut j = in_off[u(v)];
            while j < in_off[u(v + 1)] {
                if in_src[u(j)] != v {
                    w = in_src[u(j)];
                    deg += 1;
                }
                j += 1;
            }
            j = out_off[u(v)];
            while j < out_off[u(v + 1)] {
                if out_dst[u(j)] != v {
                    w = out_dst[u(j)];
                    deg += 1;
                }
                j += 1;
            }
            if deg != 1 {
                continue;
            }
            let mut peers: u32 = 0;
            let mut pj = in_off[u(w)];
            while pj < in_off[u(w + 1)] {
                if in_src[u(pj)] != v && rank[u(in_src[u(pj)])] == rank[u(v)] {
                    peers += 1;
                }
                pj += 1;
            }
            pj = out_off[u(w)];
            while pj < out_off[u(w + 1)] {
                if out_dst[u(pj)] != v && rank[u(out_dst[u(pj)])] == rank[u(v)] {
                    peers += 1;
                }
                pj += 1;
            }
            if peers > 0 {
                continue;
            }
            let target = x[u(w)];
            if kk > s {
                let pv = order[u(kk - 1)];
                if target < x[u(pv)] + sep + demand(extra, pv) + demand(extra, v) {
                    continue;
                }
            }
            if kk + 1 < e {
                let nx = order[u(kk + 1)];
                if target > x[u(nx)] - sep - demand(extra, nx) - demand(extra, v) {
                    continue;
                }
            }
            x[u(v)] = target;
        }
    }
}

/// A parent with fewer than two owned children, whose children all sit on one side of it, moves the owned leaf on its
/// column one full slot outward when that space is free.
fn sibling_straddle(g: &Layered, sep: f64, extra: &[f64], x: &mut [f64]) {
    let (in_off, out_off, out_dst, order, starts) = (g.in_off, g.out_off, g.out_dst, g.order, g.starts);
    let none = u32::MAX;
    let tol = sep * 0.75;
    let nl = starts.len() - 1;
    let mut l = 0usize;
    while l + 1 < nl {
        let mut k = starts[l];
        while k < starts[l + 1] {
            let v = order[u(k)];
            k += 1;
            if out_off[u(v + 1)] - out_off[u(v)] < 2 {
                continue;
            }
            let mut owned: u32 = 0;
            let mut jo = out_off[u(v)];
            while jo < out_off[u(v + 1)] {
                let c = out_dst[u(jo)];
                jo += 1;
                if c == v {
                    continue;
                }
                if in_off[u(c + 1)] - in_off[u(c)] == 1 {
                    owned += 1;
                }
            }
            if owned >= 2 {
                continue;
            }
            let mut lo = 0.0f64;
            let mut hi = 0.0f64;
            let mut cnt: u32 = 0;
            let mut on = none;
            let mut best = tol;
            let mut j = out_off[u(v)];
            while j < out_off[u(v + 1)] {
                let c = out_dst[u(j)];
                j += 1;
                if c == v {
                    continue;
                }
                let cx = x[u(c)];
                if cnt == 0 {
                    lo = cx;
                    hi = cx;
                } else {
                    if cx < lo {
                        lo = cx;
                    }
                    if cx > hi {
                        hi = cx;
                    }
                }
                cnt += 1;
                let d = (cx - x[u(v)]).abs();
                if d <= best && out_off[u(c + 1)] == out_off[u(c)] && in_off[u(c + 1)] - in_off[u(c)] == 1 {
                    best = d;
                    on = c;
                }
            }
            if cnt < 2 || on == none {
                continue;
            }
            if x[u(v)] > lo + 0.5 && x[u(v)] < hi - 0.5 {
                continue;
            }
            let dir: f64 = if x[u(v)] >= hi - 0.5 { 1.0 } else { -1.0 };
            let step = (sep + demand(extra, v) + demand(extra, on)) * dir;
            let s2 = starts[l + 1];
            let e2 = starts[l + 2];
            let mut kk = s2;
            while kk < e2 && order[u(kk)] != on {
                kk += 1;
            }
            if kk >= e2 {
                continue;
            }
            if dir > 0.0 {
                if kk + 1 < e2 {
                    let nb = order[u(kk + 1)];
                    if x[u(nb)] - (x[u(on)] + step) < sep + demand(extra, nb) + demand(extra, on) {
                        continue;
                    }
                }
            } else if kk > s2 {
                let pb = order[u(kk - 1)];
                if (x[u(on)] + step) - x[u(pb)] < sep + demand(extra, pb) + demand(extra, on) {
                    continue;
                }
            }
            x[u(on)] += step;
        }
        l += 1;
    }
}

fn is_forest(in_off: &[u32], n: usize) -> bool {
    (0..n).all(|v| in_off[v + 1] - in_off[v] <= 1)
}

/// The one parent of v in a forest, or u32::MAX for a root.
fn parent_of(in_off: &[u32], in_src: &[u32], v: u32) -> u32 {
    if in_off[u(v + 1)] > in_off[u(v)] {
        return in_src[u(in_off[u(v)])];
    }
    u32::MAX
}

/// Shifts v and everything below it by d. The Zig's stack holds n entries; a subtree holding a cycle makes its loop
/// run for ever, so here the shift is refused once it has moved more nodes than an acyclic subtree can hold.
fn shift_subtree(out_off: &[u32], out_dst: &[u32], v: u32, d: f64, x: &mut [f64], tm: &mut Territory) {
    let cap = tm.stack.len();
    let budget = (cap + 1) * (out_dst.len() + 1);
    let mut moved = 0usize;
    let mut sp = 0usize;
    tm.stack[sp] = v;
    sp += 1;
    while sp > 0 {
        sp -= 1;
        moved += 1;
        assert!(moved <= budget, "the subtree to shift holds a cycle, and shifting it would never end");
        let w = tm.stack[sp];
        x[u(w)] += d;
        tm.lo[u(w)] += d;
        tm.hi[u(w)] += d;
        let mut j = out_off[u(w)];
        while j < out_off[u(w + 1)] {
            if sp < cap {
                tm.stack[sp] = out_dst[u(j)];
                sp += 1;
            }
            j += 1;
        }
    }
}

/// The territories of the tidy pass, and its stack.
struct Territory {
    lo: Vec<f64>,
    hi: Vec<f64>,
    stack: Vec<u32>,
}

/// On a forest, bottom-up: each parent is clamped into its children's span and owns their territory, and each node's
/// subtree is pushed right until it clears its left neighbour's (plus 0.40 sep between cousins).
fn tidy_territories(g: &Layered, sep: f64, extra: &[f64], x: &mut [f64]) -> i32 {
    let (in_off, in_src, out_off, out_dst, order, starts) = (g.in_off, g.in_src, g.out_off, g.out_dst, g.order, g.starts);
    let n = x.len();
    let nl = starts.len() - 1;
    if nl == 0 {
        return OK;
    }
    let mut tm = Territory { lo: vec![0.0; n], hi: vec![0.0; n], stack: vec![0u32; n] };
    for v in 0..n {
        let h = sep / 2.0 + demand(extra, to_u32(v));
        tm.lo[v] = x[v] - h;
        tm.hi[v] = x[v] + h;
    }
    let rank = ranks(g, n);

    let mut l = nl;
    while l > 0 {
        l -= 1;
        let s = starts[l];
        let e = starts[l + 1];

        let mut k = s;
        while k < e {
            let v = order[u(k)];
            k += 1;
            if out_off[u(v + 1)] == out_off[u(v)] {
                continue;
            }
            let mut fwd: u32 = 0;
            let mut jf = out_off[u(v)];
            while jf < out_off[u(v + 1)] {
                if rank[u(out_dst[u(jf)])] > rank[u(v)] {
                    fwd += 1;
                }
                jf += 1;
            }
            if fwd == 0 {
                continue;
            }
            let mut clo = 0.0f64;
            let mut chi = 0.0f64;
            let mut first = true;
            let mut j = out_off[u(v)];
            while j < out_off[u(v + 1)] {
                let c = out_dst[u(j)];
                j += 1;
                if rank[u(c)] <= rank[u(v)] {
                    continue;
                }
                let cx = x[u(c)];
                if first {
                    clo = cx;
                    chi = cx;
                    first = false;
                } else {
                    if cx < clo {
                        clo = cx;
                    }
                    if cx > chi {
                        chi = cx;
                    }
                }
            }
            if x[u(v)] < clo {
                x[u(v)] = clo;
            }
            if x[u(v)] > chi {
                x[u(v)] = chi;
            }
            let h = sep / 2.0 + demand(extra, v);
            tm.lo[u(v)] = x[u(v)] - h;
            tm.hi[u(v)] = x[u(v)] + h;
            j = out_off[u(v)];
            while j < out_off[u(v + 1)] {
                let c = out_dst[u(j)];
                j += 1;
                if rank[u(c)] <= rank[u(v)] {
                    continue;
                }
                if tm.lo[u(c)] < tm.lo[u(v)] {
                    tm.lo[u(v)] = tm.lo[u(c)];
                }
                if tm.hi[u(c)] > tm.hi[u(v)] {
                    tm.hi[u(v)] = tm.hi[u(c)];
                }
            }
        }

        let mut k = s + 1;
        while k < e {
            let prev = order[u(k - 1)];
            let cur = order[u(k)];
            let mut gap = 0.0f64;
            if parent_of(in_off, in_src, prev) != parent_of(in_off, in_src, cur) {
                gap = sep * 0.40;
            }
            let need = tm.hi[u(prev)] + gap - tm.lo[u(cur)];
            if need > 0.0 {
                shift_subtree(out_off, out_dst, cur, need, x, &mut tm);
            }
            k += 1;
        }
    }
    OK
}

/// Pool-adjacent-violators on u[k] = t[k] - c[k], c[k] the cumulative minimum offset of position k: the L2-optimal
/// placement of one layer against the targets `t`, keeping its order and separations.
fn solve_layer(g: &Layered, l: usize, sep: f64, extra: &[f64], x: &mut [f64], sc: &mut Scratch) {
    let order = g.order;
    let s = g.starts[l];
    let w = g.starts[l + 1] - s;
    if w == 0 {
        return;
    }
    let mut nb = 0usize;
    let mut cum = 0.0f64;
    for k in 0..u(w) {
        if k > 0 {
            cum += sep + demand(extra, order[u(s) + k - 1]) + demand(extra, order[u(s) + k]);
        }
        sc.cofs[k] = cum;
        sc.bval[nb] = sc.t[k] - cum;
        sc.bcnt[nb] = 1.0;
        nb += 1;
        while nb > 1 && sc.bval[nb - 1] < sc.bval[nb - 2] {
            let c1 = sc.bcnt[nb - 2];
            let c2 = sc.bcnt[nb - 1];
            sc.bval[nb - 2] = (sc.bval[nb - 2] * c1 + sc.bval[nb - 1] * c2) / (c1 + c2);
            sc.bcnt[nb - 2] = c1 + c2;
            nb -= 1;
        }
    }
    let mut k = 0usize;
    for b in 0..nb {
        let mut c = 0.0f64;
        while c < sc.bcnt[b] {
            x[u(order[u(s) + k])] = sc.bval[b] + sc.cofs[k];
            k += 1;
            c += 1.0;
        }
    }
}

/// One layer placed against the mean of its predecessors and successors together.
fn relax_layer_both(g: &Layered, l: usize, sep: f64, extra: &[f64], x: &mut [f64], sc: &mut Scratch) {
    let s = g.starts[l];
    let e = g.starts[l + 1];
    let w = e - s;
    if w == 0 {
        return;
    }
    for k in 0..u(w) {
        let v = g.order[u(s) + k];
        let mut sum = 0.0f64;
        let mut cnt = 0.0f64;
        let mut j = g.in_off[u(v)];
        while j < g.in_off[u(v + 1)] {
            sum += x[u(g.in_src[u(j)])];
            cnt += 1.0;
            j += 1;
        }
        let mut j2 = g.out_off[u(v)];
        while j2 < g.out_off[u(v + 1)] {
            sum += x[u(g.out_dst[u(j2)])];
            cnt += 1.0;
            j2 += 1;
        }
        sc.t[k] = if cnt > 0.0 { sum / cnt } else { x[u(v)] };
    }
    solve_layer(g, l, sep, extra, x, sc);
}

/// One layer placed against the mean of its neighbours in `adj`; a node with none holds its place.
#[allow(clippy::too_many_arguments)]
fn relax_layer(adj_off: &[u32], adj: &[u32], g: &Layered, l: usize, sep: f64, extra: &[f64], x: &mut [f64], sc: &mut Scratch) {
    let s = g.starts[l];
    let e = g.starts[l + 1];
    let w = e - s;
    if w == 0 {
        return;
    }
    for k in 0..u(w) {
        let v = g.order[u(s) + k];
        let mut sum = 0.0f64;
        let mut cnt = 0.0f64;
        let mut j = adj_off[u(v)];
        while j < adj_off[u(v + 1)] {
            sum += x[u(adj[u(j)])];
            cnt += 1.0;
            j += 1;
        }
        sc.t[k] = if cnt > 0.0 { sum / cnt } else { x[u(v)] };
    }
    solve_layer(g, l, sep, extra, x, sc);
}
