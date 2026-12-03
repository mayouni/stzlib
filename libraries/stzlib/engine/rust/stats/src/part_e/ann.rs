//! STATS-SPLIT-01 part (e), the approximate nearest-neighbour index: a forest of random projection trees (the Annoy
//! algorithm), ported from `engine/src/ann.zig` at stzlib 9f08c4dec -- everything above its first test, line 636 --
//! with its seven natives from `ring_bridge_stats.zig` (annbuild, annfree, anncount, anndim, annsearch,
//! annsearchexact, annrecall).
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! The forest is the Zig's to the bit: each tree draws from its own `std.Random.DefaultPrng` (Xoshiro256++ seeded
//! through SplitMix64, ported below from Zig 0.15.2's std with the one draw ann.zig asks of it, `uintLessThan` by
//! Lemire's method), seeded `seed +% tree *% 0x9E3779B97F4A7C15`; the plane is the bisector of two sampled points; the
//! partition is the same two-pointer sweep; the search pops branches from a port of Zig's `std.PriorityQueue` (its
//! binary heap, sift for sift, so branches of equal margin come out in Zig's order) and reranks the candidates by the
//! scalar squared distance. Dot products and normalisation are similarity.zig's lanes (`super::similarity`).
//!
//! Differences from the Zig, recorded in the report of STATS-SPLIT-01 (e):
//! * a value that is not finite is refused, in the points of annbuild and in every query: the trees order points by a
//!   dot product and the search ranks them by distance, and an infinity on both sides makes that distance NaN, which
//!   is never selected (Zig answers fewer neighbours than asked, or a forest split on NaN planes);
//! * a tree is grown by a loop over an explicit stack instead of recursion, in the same preorder (the same draws, the
//!   same node numbers, the same forest), so no data can exhaust the host's stack;
//! * nodes are numbered in usize (Zig's i32 stops the host past 2^31 nodes; unreachable through a Haro list); more
//!   points than a u32 numbers are refused (Zig stops the host in its u32 loop);
//! * the products Zig computes unchecked and that stop the host when they pass a usize are refused: n * d in annbuild,
//!   nq * d in annrecall, and the default budget k * trees * 8 (budget 0) in annsearch and annrecall; inside `search`
//!   the default budget saturates rather than stopping;
//! * annfree RELEASES its handle (every copy goes stale), where the Zig bridge frees the index and leaves the handle
//!   live over freed memory; a stale handle, or one of another kind, is refused by the seam;
//! * an index Rust cannot allocate (a tree count past memory) answers the null handle 0, as Zig's OutOfMemory does.

use super::cluster::{all_finite, zero};
use super::similarity;
use crate::lists::{self, Reply};
use crate::numeric::f64_of;
use std::cell::{RefCell, RefMut};
use std::cmp::Ordering;
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal};

/// ann.zig's AnnError.BadShape, as the text an `Err` carries.
pub const BAD_SHAPE: &str = "BadShape";
/// ann.zig's AnnError.OutOfMemory, as the text an `Err` carries.
pub const OUT_OF_MEMORY: &str = "OutOfMemory";

const LEAF_MAX: usize = 32;

/// A leaf's `left` and `right` (Zig's -1).
const NO_CHILD: usize = usize::MAX;

// ---- Zig 0.15.2's std.Random.DefaultPrng ----------------------------------------------------------------------------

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

/// std.Random.DefaultPrng, Xoshiro256++.
struct Xoshiro256 {
    s: [u64; 4],
}

impl Xoshiro256 {
    fn init(seed: u64) -> Xoshiro256 {
        let mut sm = SplitMix64 { s: seed };
        Xoshiro256 { s: [sm.next(), sm.next(), sm.next(), sm.next()] }
    }

    /// Xoshiro256.next; also Random.int(u64) and Random.int(usize) on a 64-bit target: eight bytes of `fill`, read
    /// little-endian, are one `next` whole.
    fn next(&mut self) -> u64 {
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

    /// Random.uintLessThan(usize, less_than), `less_than` above 0: Lemire's method with Zig's extra tweak.
    fn uint_less_than(&mut self, less_than: usize) -> usize {
        let lt = u64::try_from(less_than).unwrap_or(u64::MAX);
        let mut x = self.next();
        let mut m = u128::from(x) * u128::from(lt);
        let mut l = low64(m);
        if l < lt {
            let mut t = lt.wrapping_neg();
            if t >= lt {
                t -= lt;
                if t >= lt {
                    t %= lt;
                }
            }
            while l < t {
                x = self.next();
                m = u128::from(x) * u128::from(lt);
                l = low64(m);
            }
        }
        // below `less_than`, so it fits the usize it came from
        usize::try_from(high64(m)).unwrap_or(usize::MAX)
    }
}

fn low64(m: u128) -> u64 {
    u64::try_from(m & u128::from(u64::MAX)).unwrap_or(0)
}

fn high64(m: u128) -> u64 {
    u64::try_from(m >> 64).unwrap_or(u64::MAX)
}

// ---- the index ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Node {
    /// NO_CHILD for a leaf; otherwise an index into `nodes`
    left: usize,
    right: usize,
    /// the plane: dot(normal, x) > threshold goes right
    threshold: f64,
    /// where this node's normal lives in `normals` (unused for a leaf)
    normal_at: usize,
    /// a leaf's slice of `items`
    start: usize,
    end: usize,
}

struct Tree {
    nodes: Vec<Node>,
    items: Vec<u32>,
    normals: Vec<f64>,
}

/// ann.zig's Index: the points (row-major n * d, copied, normalised for a cosine index) and the forest. The search's
/// "already seen" marks are generation stamps kept in the index, so one index serves one search at a time.
pub struct Index {
    pub data: Vec<f64>,
    pub n: usize,
    pub d: usize,
    pub normalized: bool,
    trees: Vec<Tree>,
    visited: Vec<u32>,
    visit_gen: u32,
}

impl Index {
    fn row(&self, i: usize) -> &[f64] {
        row_of(&self.data, self.d, i)
    }
}

fn row_of(data: &[f64], d: usize, i: usize) -> &[f64] {
    &data[i * d..(i + 1) * d]
}

/// A point number as an index (widening: a u32 into the usize of a 64-bit target).
fn at(id: u32) -> usize {
    usize::try_from(id).unwrap_or(usize::MAX)
}

/// ann.zig's `sqDist`. The Zig keeps three copies of this sum, in ann.zig, tsne.zig and umap.zig (each file its own),
/// and so does this crate: `tsne::sq_dist`, `umap::sq_dist` and this one answer alike.
fn sq_dist(a: &[f64], b: &[f64]) -> f64 {
    let mut s = 0.0;
    for (x, y) in a.iter().zip(b) {
        let t = x - y;
        s += t * t;
    }
    s
}

/// similarity.zig's `dim: i32` for a row's length (a row past 2^31 values cannot come through a Haro list).
fn dim(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX)
}

/// similarity.zig's lane dot product: ONE dot product in the engine.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    similarity::stz_sim_dot_product(a, b, dim(a.len()))
}

/// similarity.zig's normalise, which leaves a zero vector alone.
fn normalize_row(v: &mut [f64]) {
    let n = dim(v.len());
    similarity::stz_sim_normalize(v, n);
}

/// Build the forest. `points` is row-major n*d and is COPIED; `n_trees` more trees means better recall and a bigger
/// index (0 builds one). Err(BAD_SHAPE) for no point, no dimension, or n * d not the points' length; Err(OUT_OF_MEMORY)
/// when the trees cannot be allocated.
pub fn build(points: &[f64], n: usize, d: usize, n_trees: usize, normalize: bool, seed: u64) -> Result<Index, String> {
    if n == 0 || d == 0 || n.checked_mul(d) != Some(points.len()) {
        return Err(String::from(BAD_SHAPE));
    }
    let Ok(n32) = u32::try_from(n) else {
        return Err(format!("{n} points: an index numbers its points in 32 bits"));
    };

    let mut data = points.to_vec();
    if normalize {
        for i in 0..n {
            normalize_row(&mut data[i * d..(i + 1) * d]);
        }
    }

    let count = n_trees.max(1);
    let mut trees: Vec<Tree> = Vec::new();
    trees.try_reserve_exact(count).map_err(|_| String::from(OUT_OF_MEMORY))?;
    for built in 0..count {
        // each tree gets its own stream, so a tree's shape depends on its index and the seed and nothing else
        let stream = u64::try_from(built).unwrap_or(u64::MAX).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut prng = Xoshiro256::init(seed.wrapping_add(stream));
        let mut items: Vec<u32> = Vec::new();
        items.try_reserve_exact(n).map_err(|_| String::from(OUT_OF_MEMORY))?;
        items.extend(0..n32);
        let mut t = Tree { nodes: Vec::new(), items, normals: Vec::new() };
        grow(&data, d, &mut t, &mut prng);
        trees.push(t);
    }

    Ok(Index { data, n, d, normalized: normalize, trees, visited: vec![0; n], visit_gen: 0 })
}

/// ann.zig's `growNode` from the root, items[0..n): each node is appended, then split by the bisector of two distinct
/// points drawn at random, its left subtree grown whole before its right one -- Zig's recursion, as a loop.
fn grow(data: &[f64], d: usize, t: &mut Tree, rnd: &mut Xoshiro256) {
    let Tree { nodes, items, normals } = t;
    // (lo, hi, parent, the right child of it); the root has no parent
    let mut todo: Vec<(usize, usize, usize, bool)> = vec![(0, items.len(), NO_CHILD, false)];
    while let Some((lo, hi, parent, on_right)) = todo.pop() {
        let me = nodes.len();
        nodes.push(Node { left: NO_CHILD, right: NO_CHILD, threshold: 0.0, normal_at: 0, start: lo, end: hi });
        if parent != NO_CHILD {
            if on_right {
                nodes[parent].right = me;
            } else {
                nodes[parent].left = me;
            }
        }

        if hi - lo <= LEAF_MAX {
            continue; // a leaf
        }

        // two DISTINCT points chosen at random define the splitting plane
        let span = hi - lo;
        let ia = lo + rnd.uint_less_than(span);
        let mut ib = lo + rnd.uint_less_than(span);
        let mut guard = 0;
        while ib == ia && guard < 16 {
            ib = lo + rnd.uint_less_than(span);
            guard += 1;
        }
        if ib == ia {
            continue; // degenerate: all one point, keep it as a leaf
        }

        let pa = row_of(data, d, at(items[ia]));
        let pb = row_of(data, d, at(items[ib]));

        let normal_at = normals.len();
        normals.reserve(d);
        let mut norm2 = 0.0;
        for k in 0..d {
            let v = pa[k] - pb[k];
            normals.push(v);
            norm2 += v * v;
        }
        if norm2 <= 0.0 {
            // the two sampled points coincide in value; no plane exists
            normals.truncate(normal_at);
            continue;
        }
        let normal = &normals[normal_at..normal_at + d];

        // the plane through the midpoint: dot(normal, (pa+pb)/2)
        let mut thr = 0.0;
        for k in 0..d {
            thr += normal[k] * 0.5 * (pa[k] + pb[k]);
        }

        // partition in place (Hoare-style two-pointer sweep)
        let (mut left, mut right) = (lo, hi);
        while left < right {
            if dot(row_of(data, d, at(items[left])), normal) <= thr {
                left += 1;
            } else {
                right -= 1;
                items.swap(left, right);
            }
        }

        // a plane that separates nothing would recurse forever: split down the middle instead
        let mut mid = left;
        if mid == lo || mid == hi {
            mid = lo + (hi - lo) / 2;
        }

        nodes[me].threshold = thr;
        nodes[me].normal_at = normal_at;
        // popped left first: the left subtree is grown whole before the right, as Zig's recursion does
        todo.push((mid, hi, me, true));
        todo.push((lo, mid, me, false));
    }
}

// ---- the search -----------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Branch {
    tree: usize,
    node: usize,
    /// how confidently the query sits inside this branch; explored largest-first
    margin: f64,
}

/// std.math.order over two margins. A margin is never NaN: it is the root's infinity or a `min` with it, and `min`
/// answers its other operand for a NaN, as Zig's @min does (where Zig's order would stop the host).
fn order(a: f64, b: f64) -> Ordering {
    if a == b {
        Ordering::Equal
    } else if a < b {
        Ordering::Less
    } else if a > b {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// ann.zig's branchLess: the queue pops the SMALLEST, so invert to get largest-margin-first.
fn branch_less(a: &Branch, b: &Branch) -> Ordering {
    order(b.margin, a.margin)
}

/// Zig 0.15.2's std.PriorityQueue(Branch, void, branchLess): add with siftUp, remove as removeIndex(0) with siftDown.
struct Queue {
    items: Vec<Branch>,
}

impl Queue {
    fn count(&self) -> usize {
        self.items.len()
    }

    fn add(&mut self, elem: Branch) {
        self.items.push(elem);
        self.sift_up(self.items.len() - 1);
    }

    fn sift_up(&mut self, start_index: usize) {
        let child = self.items[start_index];
        let mut child_index = start_index;
        while child_index > 0 {
            let parent_index = (child_index - 1) >> 1;
            let parent = self.items[parent_index];
            if branch_less(&child, &parent) != Ordering::Less {
                break;
            }
            self.items[child_index] = parent;
            child_index = parent_index;
        }
        self.items[child_index] = child;
    }

    /// The highest priority element; the queue is not empty.
    fn remove(&mut self) -> Branch {
        let last = self.items[self.items.len() - 1];
        let item = self.items[0];
        self.items[0] = last;
        self.items.pop();
        if !self.items.is_empty() {
            self.sift_down(0);
        }
        item
    }

    fn sift_down(&mut self, target_index: usize) {
        let target = self.items[target_index];
        let mut index = target_index;
        loop {
            let Some(twice) = index.checked_mul(2) else {
                break;
            };
            let mut lesser = twice | 1;
            if lesser >= self.items.len() {
                break;
            }
            let next = lesser + 1;
            if next < self.items.len() && branch_less(&self.items[next], &self.items[lesser]) == Ordering::Less {
                lesser = next;
            }
            if branch_less(&target, &self.items[lesser]) == Ordering::Less {
                break;
            }
            self.items[index] = self.items[lesser];
            index = lesser;
        }
        self.items[index] = target;
    }
}

/// The search's default candidate budget (budget 0), k * trees * 8 for `want` neighbours; None where Zig's unchecked
/// product passes a usize and stops the host.
fn default_budget(ix: &Index, want: usize) -> Option<usize> {
    want.checked_mul(ix.trees.len())?.checked_mul(8)
}

/// Whether a search of `want` neighbours with budget 0 would pass a usize in Zig's default budget: the natives of this
/// module and of knn.rs refuse such a call.
pub(super) fn default_budget_overflows(ix: &Index, want: usize) -> bool {
    default_budget(ix, want.min(ix.n)).is_none()
}

/// Search for the `k` nearest neighbours of `query`. `budget` is the number of candidates to examine before
/// reranking -- the recall/speed dial; 0 asks for k * trees * 8. Writes at most `k` results, nearest first, and
/// answers how many were written. Distances are TRUE squared Euclidean distances over the stored (possibly
/// normalised) vectors; the trees only nominate candidates.
pub fn search(
    ix: &mut Index,
    query: &[f64],
    k: usize,
    budget: usize,
    out_idx: &mut [u32],
    out_dist: &mut [f64],
) -> usize {
    if query.len() != ix.d || k == 0 {
        return 0;
    }

    // a cosine index compares directions, so the query must be a direction too
    let owned: Vec<f64>;
    let qbuf: &[f64] = if ix.normalized {
        let mut q = query.to_vec();
        normalize_row(&mut q);
        owned = q;
        &owned
    } else {
        query
    };

    let want = k.min(ix.n);
    let target = if budget == 0 {
        ix.n.min(default_budget(ix, want).unwrap_or(usize::MAX))
    } else {
        ix.n.min(budget)
    };

    // bump the generation instead of clearing anything
    ix.visit_gen = ix.visit_gen.wrapping_add(1);
    if ix.visit_gen == 0 {
        // wrapped after 4 billion queries: one clear, then carry on
        ix.visited.fill(0);
        ix.visit_gen = 1;
    }
    let generation = ix.visit_gen;

    let mut cand: Vec<u32> = Vec::with_capacity(target + LEAF_MAX);
    let mut pq = Queue { items: Vec::new() };

    // every tree starts fully in play
    for ti in 0..ix.trees.len() {
        pq.add(Branch { tree: ti, node: 0, margin: f64::INFINITY });
    }

    while pq.count() > 0 && cand.len() < target {
        let br = pq.remove();
        let t = &ix.trees[br.tree];
        let nd = t.nodes[br.node];

        if nd.left == NO_CHILD {
            // a leaf: everything in it becomes a candidate, once
            for &id in &t.items[nd.start..nd.end] {
                let slot = at(id);
                if ix.visited[slot] != generation {
                    ix.visited[slot] = generation;
                    cand.push(id);
                }
            }
            continue;
        }

        let normal = &t.normals[nd.normal_at..nd.normal_at + ix.d];
        let m = dot(qbuf, normal) - nd.threshold;
        // the near side keeps this branch's confidence, the far side is capped by how far the query sits from the plane
        let near = if m > 0.0 { nd.right } else { nd.left };
        let far = if m > 0.0 { nd.left } else { nd.right };
        pq.add(Branch { tree: br.tree, node: near, margin: br.margin.min(m.abs()) });
        pq.add(Branch { tree: br.tree, node: far, margin: br.margin.min(-m.abs()) });
    }

    // RERANK BY TRUE DISTANCE: every distance computed exactly once, then selected
    let dists: Vec<f64> = cand.iter().map(|&id| sq_dist(qbuf, ix.row(at(id)))).collect();
    let mut used = vec![false; cand.len()];
    let mut filled = 0;
    while filled < want && filled < cand.len() {
        let mut best = usize::MAX;
        let mut bestd = f64::INFINITY;
        for (ci, &dd) in dists.iter().enumerate() {
            if used[ci] {
                continue;
            }
            if dd < bestd {
                bestd = dd;
                best = ci;
            }
        }
        if best == usize::MAX {
            break;
        }
        used[best] = true;
        out_idx[filled] = cand[best];
        out_dist[filled] = bestd;
        filled += 1;
    }
    filled
}

/// Exact search by full scan -- the ground truth the approximate path is measured against. Same output convention.
pub fn search_exact(ix: &mut Index, query: &[f64], k: usize, out_idx: &mut [u32], out_dist: &mut [f64]) -> usize {
    if query.len() != ix.d || k == 0 {
        return 0;
    }

    let owned: Vec<f64>;
    let qbuf: &[f64] = if ix.normalized {
        let mut q = query.to_vec();
        normalize_row(&mut q);
        owned = q;
        &owned
    } else {
        query
    };

    let want = k.min(ix.n);
    let mut used = vec![false; ix.n];
    let mut filled = 0;
    while filled < want {
        let mut best = usize::MAX;
        let mut bestd = f64::INFINITY;
        for i in 0..ix.n {
            if used[i] {
                continue;
            }
            let dd = sq_dist(qbuf, ix.row(i));
            if dd < bestd {
                bestd = dd;
                best = i;
            }
        }
        if best == usize::MAX {
            break;
        }
        used[best] = true;
        // a point number of an index, which numbers its points in 32 bits
        out_idx[filled] = u32::try_from(best).unwrap_or(u32::MAX);
        out_dist[filled] = bestd;
        filled += 1;
    }
    filled
}

/// RECALL@K AGAINST THE EXACT SEARCH, over the first nq rows of `queries` (row-major, AT LEAST nq * d values): the
/// fraction of the true k nearest neighbours the approximate search returned; 0 for no query, too few values, or k 0.
pub fn recall_against_exact(ix: &mut Index, queries: &[f64], nq: usize, k: usize, budget: usize) -> f64 {
    let d = ix.d;
    if nq == 0 || nq.checked_mul(d).is_none_or(|need| queries.len() < need) || k == 0 {
        return 0.0;
    }
    let take = k.min(ix.n);

    let (mut ai, mut ad) = (vec![0u32; take], vec![0.0f64; take]);
    let (mut ei, mut ed) = (vec![0u32; take], vec![0.0f64; take]);

    let mut hits = 0usize;
    let mut total = 0usize;
    for q in 0..nq {
        let query = &queries[q * d..(q + 1) * d];
        let na = search(ix, query, take, budget, &mut ai, &mut ad);
        let ne = search_exact(ix, query, take, &mut ei, &mut ed);
        total += ne;
        for want in &ei[..ne] {
            if ai[..na].contains(want) {
                hits += 1;
            }
        }
    }
    if total == 0 {
        return 0.0;
    }
    f64_of(hits) / f64_of(total)
}

// ---- the handle and the natives -------------------------------------------------------------------------------------

/// An approximate nearest-neighbour index as it crosses the seam (the object behind annbuild's handle): ann.Index,
/// borrowed for each search, which writes its "already seen" stamps.
pub struct AnnIndex {
    index: RefCell<Index>,
}

impl AnnIndex {
    fn index_mut<'a>(&'a self, a: &Args) -> Result<RefMut<'a, Index>, Refusal> {
        self.index.try_borrow_mut().map_err(|_| a.refuse(String::from("the index is in use by a running call")))
    }

    fn read<T>(&self, f: impl FnOnce(&Index) -> T) -> Result<T, String> {
        self.index.try_borrow().map(|ix| f(&ix)).map_err(|_| String::from("the index is in use by a running call"))
    }
}

/// annbuild(list points, n usize, d usize, trees usize, cosine: not 0, seed u64) -> an index's handle; the null handle
/// 0 for an empty list, no point, no dimension, n * d not the list's length, or an index that cannot be allocated.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn ann_build(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineannbuild", args, argc, out, |a, vals| {
            a.expect(6)?;
            let Some(pts) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let trees = a.usize(4)?;
            let cosine = a.f64(5)? != 0.0;
            let seed = a.u64(6)?;
            if n == 0 || d == 0 {
                return Ok(zero());
            }
            let cells = n.checked_mul(d).ok_or_else(|| a.refuse(format!("{n} points of {d} values pass a usize")))?;
            if pts.len() != cells {
                return Ok(zero());
            }
            all_finite(a, 1, &pts)?;
            if u32::try_from(n).is_err() {
                return Err(a.refuse(format!("{n} points: an index numbers its points in 32 bits")));
            }
            match build(&pts, n, d, trees, cosine, seed) {
                Ok(ix) => Ok(Reply::Value(stz_seam::store(AnnIndex { index: RefCell::new(ix) }, a)?)),
                Err(_) => Ok(zero()),
            }
        })
    }
}

/// annfree(index) -> 1, or 0 for the null handle (or a handle already released)
pub fn ann_free(ix: Option<AnnIndex>) -> Result<i32, String> {
    Ok(i32::from(ix.is_some()))
}

/// anncount(index) -> how many points; 0 for the null handle
pub fn ann_count(ix: Option<&AnnIndex>) -> Result<usize, String> {
    ix.map_or(Ok(0), |i| i.read(|ix| ix.n))
}

/// anndim(index) -> the dimension; 0 for the null handle
pub fn ann_dim(ix: Option<&AnnIndex>) -> Result<usize, String> {
    ix.map_or(Ok(0), |i| i.read(|ix| ix.d))
}

/// The bridge's annQuery: [index, squared distance, ...] nearest first, indices 0-based; 0 for the null handle, an
/// empty list, k 0, or a query of another width than the index's.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn ann_query(name: &'static str, exact: bool, args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native(name, args, argc, out, |a, vals| {
            a.expect(if exact { 3 } else { 4 })?;
            let Some(cell) = a.nullable::<AnnIndex>(1)? else {
                return Ok(zero());
            };
            let mut ix = cell.index_mut(a)?;
            let Some(q) = lists::numbers(a, vals, 2)? else {
                return Ok(zero());
            };
            let k = a.usize(3)?;
            if k == 0 || q.len() != ix.d {
                return Ok(zero());
            }
            all_finite(a, 2, &q)?;
            let take = k.min(ix.n);
            let mut idx = vec![0u32; take];
            let mut dst = vec![0.0f64; take];
            let got = if exact {
                search_exact(&mut ix, &q, take, &mut idx, &mut dst)
            } else {
                let budget = a.usize(4)?;
                if budget == 0 && default_budget_overflows(&ix, take) {
                    return Err(a.refuse(format!("the default budget of {take} neighbours passes a usize")));
                }
                search(&mut ix, &q, take, budget, &mut idx, &mut dst)
            };
            let mut flat = Vec::with_capacity(got * 2);
            for i in 0..got {
                flat.push(f64::from(idx[i]));
                flat.push(dst[i]);
            }
            Ok(Reply::numbers(flat))
        })
    }
}

/// annsearch(index, list query, k usize, budget usize) -> [index, distance, ...]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn ann_search(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { ann_query("stzengineannsearch", false, args, argc, out) }
}

/// annsearchexact(index, list query, k usize) -> [index, distance, ...]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn ann_search_exact(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { ann_query("stzengineannsearchexact", true, args, argc, out) }
}

/// annrecall(index, list queries, nq usize, k usize, budget usize) -> the recall, a number; -1 for the null handle or
/// an empty list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn ann_recall(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineannrecall", args, argc, out, |a, vals| {
            a.expect(5)?;
            let Some(cell) = a.nullable::<AnnIndex>(1)? else {
                return Ok(Reply::Value(Answer::Int(-1)));
            };
            let mut ix = cell.index_mut(a)?;
            let Some(qs) = lists::numbers(a, vals, 2)? else {
                return Ok(Reply::Value(Answer::Int(-1)));
            };
            let nq = a.usize(3)?;
            let k = a.usize(4)?;
            let budget = a.usize(5)?;
            // recallAgainstExact's tests, in its order, with the products Zig leaves unchecked refused
            if nq != 0 {
                let need = nq
                    .checked_mul(ix.d)
                    .ok_or_else(|| a.refuse(format!("{nq} queries of {} values pass a usize", ix.d)))?;
                if qs.len() >= need && k != 0 {
                    all_finite(a, 2, &qs[..need])?;
                    if budget == 0 && default_budget_overflows(&ix, k) {
                        return Err(a.refuse(format!("the default budget of {k} neighbours passes a usize")));
                    }
                }
            }
            Ok(Reply::Value(Answer::Num(recall_against_exact(&mut ix, &qs, nq, k, budget))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic normal cloud (Box-Muller over Xoshiro256), so a recall number means something.
    fn cloud(n: usize, d: usize, seed: u64) -> Vec<f64> {
        let mut r = Xoshiro256::init(seed);
        let mut unit = || (f64_of(usize::try_from(r.next() >> 11).unwrap()) + 0.5) / 9_007_199_254_740_992.0;
        (0..n * d).map(|_| (-2.0 * unit().ln()).sqrt() * (std::f64::consts::TAU * unit()).cos()).collect()
    }

    fn recall(ix: &mut Index, qs: &[f64], nq: usize, k: usize, budget: usize) -> f64 {
        recall_against_exact(ix, qs, nq, k, budget)
    }

    // Zig's own test "sequence" (std/Random/Xoshiro256.zig): the first six outputs of init(0)
    #[test]
    fn the_generator_is_zigs() {
        let mut r = Xoshiro256::init(0);
        let want: [u64; 6] = [
            0x5317_5d61_490b_23df,
            0x61da_6f3d_c380_d507,
            0x5c0f_df91_ec9a_7bfc,
            0x02ee_bf8c_3bbe_5e1a,
            0x7eca_04eb_af4a_5eea,
            0x0543_c377_57f0_8d9a,
        ];
        for w in want {
            assert_eq!(r.next(), w);
        }
        let mut d = Xoshiro256::init(7);
        for _ in 0..1000 {
            assert!(d.uint_less_than(33) < 33);
        }
    }

    #[test]
    fn every_returned_distance_is_exact_and_the_order_is_correct() {
        let (n, d) = (400, 8);
        let pts = cloud(n, d, 12345);
        let mut ix = build(&pts, n, d, 8, false, 42).unwrap();
        let k = 10;
        let (mut ai, mut ad) = (vec![0u32; k], vec![0.0; k]);
        let q = pts[3 * d..4 * d].to_vec();
        let got = search(&mut ix, &q, k, 0, &mut ai, &mut ad);
        assert!(got > 0);
        for i in 0..got {
            let want = sq_dist(&q, ix.row(at(ai[i])));
            assert!((want - ad[i]).abs() < 1e-12);
            if i > 0 {
                assert!(ad[i] >= ad[i - 1]);
            }
        }
        assert_eq!(ai[0], 3);
        assert!(ad[0].abs() < 1e-12);
    }

    #[test]
    fn recall_is_measured_and_rises_with_the_budget() {
        let (n, d) = (2000, 16);
        let pts = cloud(n, d, 777);
        // 20 queries where the Zig test asks 40, to keep the test fast unoptimised
        let qs = cloud(20, d, 999);
        let mut ix = build(&pts, n, d, 10, false, 2024).unwrap();
        let lo = recall(&mut ix, &qs, 20, 10, 40);
        let mid = recall(&mut ix, &qs, 20, 10, 200);
        let hi = recall(&mut ix, &qs, 20, 10, 1000);
        assert!(lo > 0.2, "{lo}");
        assert!(mid > lo);
        assert!(hi >= mid);
        assert!(hi > 0.9, "{hi}");
        let full = recall(&mut ix, &qs, 20, 10, n);
        assert!((full - 1.0).abs() < 1e-12);
    }

    #[test]
    fn more_trees_give_better_recall_at_the_same_budget() {
        let (n, d) = (1500, 12);
        let pts = cloud(n, d, 31337);
        let qs = cloud(30, d, 4242);
        let mut one = build(&pts, n, d, 1, false, 5).unwrap();
        let mut many = build(&pts, n, d, 16, false, 5).unwrap();
        let r1 = recall(&mut one, &qs, 30, 10, 150);
        let r16 = recall(&mut many, &qs, 30, 10, 150);
        assert!(r16 > r1, "{r16} {r1}");
    }

    #[test]
    fn the_index_is_deterministic_given_its_seed() {
        let (n, d) = (300, 6);
        let pts = cloud(n, d, 8);
        let mut a = build(&pts, n, d, 4, false, 99).unwrap();
        let mut b = build(&pts, n, d, 4, false, 99).unwrap();
        let k = 5;
        let (mut ia, mut da) = (vec![0u32; k], vec![0.0; k]);
        let (mut ib, mut db) = (vec![0u32; k], vec![0.0; k]);
        let q = pts[7 * d..8 * d].to_vec();
        let na = search(&mut a, &q, k, 50, &mut ia, &mut da);
        let nb = search(&mut b, &q, k, 50, &mut ib, &mut db);
        assert_eq!(na, nb);
        assert_eq!(ia[..na], ib[..nb]);
        assert_eq!(da[..na], db[..nb]);
    }

    #[test]
    fn cosine_mode_ranks_by_direction_not_by_length() {
        let pts = [1.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.9, 0.9, 0.0, 0.0, 0.0, 1.0];
        let q = [1.0, 0.0, 0.0];
        let (mut ei, mut ed) = (vec![0u32; 4], vec![0.0; 4]);
        let mut euc = build(&pts, 4, 3, 4, false, 1).unwrap();
        search_exact(&mut euc, &q, 2, &mut ei, &mut ed);
        assert_eq!(ei[..2], [0, 2]);
        let mut cos = build(&pts, 4, 3, 4, true, 1).unwrap();
        search_exact(&mut cos, &q, 2, &mut ei, &mut ed);
        assert!((ei[0] == 0 && ei[1] == 1) || (ei[0] == 1 && ei[1] == 0));
        assert!(ed[0].abs() < 1e-12 && ed[1].abs() < 1e-12);
    }

    #[test]
    fn the_awkward_shapes_do_not_break_it() {
        let one = [1.0, 2.0];
        let mut ix1 = build(&one, 1, 2, 4, false, 3).unwrap();
        let (mut oi, mut od) = (vec![0u32; 5], vec![0.0; 5]);
        assert_eq!(search(&mut ix1, &[1.0, 2.0], 5, 0, &mut oi, &mut od), 1);

        let dup = vec![5.0; 400];
        let mut ix2 = build(&dup, 200, 2, 4, false, 7).unwrap();
        let got2 = search(&mut ix2, &[5.0, 5.0], 3, 0, &mut oi, &mut od);
        assert_eq!(got2, 3);
        assert!(od[..got2].iter().all(|v| v.abs() < 1e-12));

        let withzero = [0.0, 0.0, 1.0, 0.0];
        let mut ix3 = build(&withzero, 2, 2, 2, true, 11).unwrap();
        let got3 = search(&mut ix3, &[1.0, 0.0], 2, 0, &mut oi, &mut od);
        assert_eq!(got3, 2);
        assert!(od[..got3].iter().all(|v| !v.is_nan()));

        assert_eq!(build(&one, 5, 2, 4, false, 1).err().as_deref(), Some(BAD_SHAPE));
        assert_eq!(build(&one, 0, 2, 4, false, 1).err().as_deref(), Some(BAD_SHAPE));
    }

    // hand case: the exact search is a brute-force sort by squared distance, ties in index order
    #[test]
    fn the_exact_search_is_brute_force() {
        let (n, d) = (150, 3);
        let pts = cloud(n, d, 5);
        let mut ix = build(&pts, n, d, 3, false, 1).unwrap();
        let q = [0.1, -0.2, 0.3];
        let mut brute: Vec<(f64, usize)> = (0..n).map(|i| (sq_dist(&q, &pts[i * d..(i + 1) * d]), i)).collect();
        brute.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(&b.1)));
        let k = 12;
        let (mut ei, mut ed) = (vec![0u32; k], vec![0.0; k]);
        assert_eq!(search_exact(&mut ix, &q, k, &mut ei, &mut ed), k);
        for t in 0..k {
            assert_eq!(at(ei[t]), brute[t].1);
            assert_eq!(ed[t], brute[t].0);
        }
        // a budget that admits every point finds exactly the same
        let (mut ai, mut ad) = (vec![0u32; k], vec![0.0; k]);
        assert_eq!(search(&mut ix, &q, k, n, &mut ai, &mut ad), k);
        assert_eq!(ai, ei);
        assert_eq!(ad, ed);
    }

    /// The cloud of the Zig reference run: an LCG's values, uniform in [-2, 2), or 0 and 1 when quantised.
    fn lcg_cloud(len: usize, seed: u64, quant: bool) -> Vec<f64> {
        let mut s = seed;
        (0..len)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                if quant {
                    f64_of(usize::try_from((s >> 33) % 2).unwrap())
                } else {
                    f64_of(usize::try_from(s >> 11).unwrap()) / 9_007_199_254_740_992.0 * 4.0 - 2.0
                }
            })
            .collect()
    }

    fn answer(ix: &mut Index, q: &[f64], k: usize, budget: usize, exact: bool) -> (Vec<u32>, Vec<u64>) {
        let (mut idx, mut dst) = (vec![0u32; k], vec![0.0; k]);
        let got = if exact {
            search_exact(ix, q, k, &mut idx, &mut dst)
        } else {
            search(ix, q, k, budget, &mut idx, &mut dst)
        };
        (idx[..got].to_vec(), dst[..got].iter().map(|v| v.to_bits()).collect())
    }

    // The answers ann.zig gives (stzlib 9f08c4dec, Zig 0.15.2, run 2026-12-03 from a harness importing it): the same
    // draws, the same forests, the same candidates, the same bits. A budget below the exact search's (b33 misses 286)
    // makes the answer depend on every split and on the queue's order.
    #[test]
    fn the_forest_is_zigs() {
        let mut r = Xoshiro256::init(123);
        let draws: Vec<usize> = (0..12).map(|_| r.uint_less_than(37)).collect();
        assert_eq!(draws, [23, 31, 24, 19, 2, 22, 28, 33, 35, 23, 28, 19]);

        let (n, d) = (300, 5);
        let pts = lcg_cloud(n * d, 11, false);
        let mut ix = build(&pts, n, d, 5, false, 42).unwrap();
        assert_eq!(
            answer(&mut ix, &pts[..d], 8, 0, false),
            (
                vec![0, 44, 166, 283, 1, 125, 135, 252],
                vec![
                    0x0,
                    0x3ff0c410192bfb2d,
                    0x40039016003f0ced,
                    0x4005a1231fcef7e8,
                    0x4005d685b3a5656a,
                    0x400bb61bc32ebbd9,
                    0x400c89c3cb56a628,
                    0x400f4a240400e8ba
                ]
            )
        );
        assert_eq!(answer(&mut ix, &pts[17 * d..18 * d], 8, 40, false).0, [17, 183, 151, 20, 235, 234, 250, 16]);
        assert_eq!(answer(&mut ix, &pts[123 * d..124 * d], 8, 12, false).0, [123, 226, 68, 95, 223, 275, 289, 253]);
        let off = [0.3, -0.7, 1.1, 0.05, -1.9];
        assert_eq!(
            answer(&mut ix, &off, 10, 33, false),
            (
                vec![218, 259, 66, 110, 192, 129, 186, 8, 133, 15],
                vec![
                    0x3ff2a040de386dbc,
                    0x3ffe25b0b65687a5,
                    0x3fffd636c7db8da0,
                    0x40013b85b891e737,
                    0x4001c957a28bf263,
                    0x40025625b7585a42,
                    0x4002e085276a8142,
                    0x4004a3a2ea0c19bf,
                    0x40072538a71f8c12,
                    0x4009564c0b521c7d
                ]
            )
        );
        assert_eq!(answer(&mut ix, &off, 10, 0, true).0, [218, 259, 66, 110, 192, 129, 186, 286, 8, 133]);
        let qs = lcg_cloud(10 * d, 77, false);
        assert_eq!(recall_against_exact(&mut ix, &qs, 10, 6, 20).to_bits(), 0x3fea222222222222);

        let mut cix = build(&pts, n, d, 3, true, 7).unwrap();
        assert_eq!(
            answer(&mut cix, &off, 6, 30, false),
            (
                vec![218, 15, 66, 192, 142, 129],
                vec![
                    0x3fc14692a68a28b2,
                    0x3fd22086781906e1,
                    0x3fd6277a4df27b61,
                    0x3fd6a8500f28a348,
                    0x3fd6a8eb3b03c24c,
                    0x3fd6c51c437c0739
                ]
            )
        );
        assert_eq!(answer(&mut cix, &pts[5 * d..6 * d], 6, 0, false).0, [5, 279, 153, 292, 266, 280]);

        let dup = lcg_cloud(400, 5, true);
        let mut dix = build(&dup, 200, 2, 4, false, 9).unwrap();
        assert_eq!(answer(&mut dix, &[1.0, 0.0], 5, 50, false), (vec![5, 12, 13, 26, 29], vec![0; 5]));
    }

    // the queue pops the largest margin first, and equal margins in Zig's heap order
    #[test]
    fn the_queue_is_zigs_heap() {
        let mut pq = Queue { items: Vec::new() };
        for (i, m) in [1.0, 5.0, 3.0, 5.0, f64::INFINITY, 0.5, -2.0, 3.0].iter().enumerate() {
            pq.add(Branch { tree: i, node: 0, margin: *m });
        }
        let mut margins = Vec::new();
        while pq.count() > 0 {
            margins.push(pq.remove().margin);
        }
        assert_eq!(margins, vec![f64::INFINITY, 5.0, 5.0, 3.0, 3.0, 1.0, 0.5, -2.0]);
    }
}
