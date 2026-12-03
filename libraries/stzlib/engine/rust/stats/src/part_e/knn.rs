//! STATS-SPLIT-01 part (e), k-nearest-neighbour classification, the whole operation engine-side: ported from
//! `engine/src/knn.zig` at stzlib 9f08c4dec -- everything above its first test, line 275 -- with its four natives from
//! `ring_bridge_stats.zig` (knnmodelnew, knnmodelfree, knnmodelclassify, knnmodelagreement).
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! As in Zig: a model holds a copy of the points and one label code per point, and is exact (`cluster::top_k`, whose
//! 1-based indices are made 0-based here) or approximate (an `ann` forest built with the model, whose squared
//! distances are made true ones here), so both answer the same call with output shaped alike; the vote counts the
//! codes below 256 directly and answers the most frequent code among the first n_labels, the SMALLEST code winning a
//! tie, and counts each candidate directly when a code passes 255; the agreement classifies every query twice, with
//! the forest and without it, and answers how often the label came out the same.
//!
//! Differences from the Zig, recorded in the report of STATS-SPLIT-01 (e):
//! * a label code that is not a whole number from 0 to 2^32 - 1 is refused (the Zig bridge truncates a fraction and
//!   stops the host past the range);
//! * a value that is not finite is refused in the points and in every query: neighbours are an order by distance, and
//!   an infinity on both sides makes the distance NaN, after which the search admits no closer point;
//! * the products Zig computes unchecked and that stop the host past a usize are refused: n * d (knnmodelnew), nq * d
//!   (knnmodelagreement), and the forest's default budget k * trees * 8 (budget 0, approximate model);
//! * the agreement gives the model its forest back whatever happens; Zig leaves it exact if the second classification
//!   of a query fails (it cannot: the first one, of the same shape, succeeded);
//! * knnmodelfree RELEASES its handle (every copy goes stale), where the Zig bridge frees the model and leaves the
//!   handle live over freed memory; a stale handle, or one of another kind, is refused by the seam;
//! * knn.zig's private `row` helper, which nothing calls, is not ported.

use super::ann;
use super::cluster::{self, all_finite, zero};
use crate::lists::{self, Reply};
use crate::numeric::f64_of;
use std::cell::{RefCell, RefMut};
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal};

/// knn.zig's KnnError.BadShape, as the text an `Err` carries.
pub const BAD_SHAPE: &str = "BadShape";

/// knn.zig's Model: the points (row-major n * d, owned), a label code per point, the size of the label alphabet, and
/// the forest of an approximate model.
pub struct Model {
    pub data: Vec<f64>,
    pub n: usize,
    pub d: usize,
    pub codes: Vec<u32>,
    pub n_labels: usize,
    /// present only for an approximate model
    pub index: Option<ann::Index>,
}

/// One classification: the verdict and the reasoning behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// winning label code
    pub code: u32,
    /// how many of the k neighbours carried it
    pub votes: u32,
    /// how many neighbours were actually consulted (min(k, n))
    pub used: usize,
}

/// A point number as an index (widening: a u32 into the usize of a 64-bit target).
fn at(id: u32) -> usize {
    usize::try_from(id).unwrap_or(usize::MAX)
}

/// A model of the points and their codes; approximate builds the forest of `trees` trees (0 builds one) from `seed`.
/// Err(BAD_SHAPE) for no point, no dimension, n * d not the points' length, a code count not n, or no label; the
/// forest's own errors as ann::build answers them.
#[allow(clippy::too_many_arguments)]
pub fn model_new(
    points: &[f64],
    n: usize,
    d: usize,
    codes: &[u32],
    n_labels: usize,
    approximate: bool,
    trees: usize,
    seed: u64,
) -> Result<Model, String> {
    if n == 0 || d == 0 || n.checked_mul(d) != Some(points.len()) || codes.len() != n || n_labels == 0 {
        return Err(String::from(BAD_SHAPE));
    }
    let data = points.to_vec();
    let index = if approximate { Some(ann::build(&data, n, d, trees, false, seed)?) } else { None };
    Ok(Model { data, n, d, codes: codes.to_vec(), n_labels, index })
}

/// THE COMPLETE OPERATION: nearest neighbours, then the vote, then the verdict. `out_idx`, `out_dist` and `out_code`
/// receive the neighbours consulted (nearest first, 0-based, TRUE distances); each must hold min(k, n) entries.
/// Err(BAD_SHAPE) for a query of another width, k 0, or outputs too short.
#[allow(clippy::too_many_arguments)]
pub fn classify(
    m: &mut Model,
    query: &[f64],
    k: usize,
    budget: usize,
    out_idx: &mut [u32],
    out_dist: &mut [f64],
    out_code: &mut [u32],
) -> Result<Verdict, String> {
    if query.len() != m.d || k == 0 {
        return Err(String::from(BAD_SHAPE));
    }
    let take = k.min(m.n);
    if out_idx.len() < take || out_dist.len() < take || out_code.len() < take {
        return Err(String::from(BAD_SHAPE));
    }

    if let Some(ix) = m.index.as_mut() {
        let got = ann::search(ix, query, take, budget, out_idx, out_dist);
        // ann reports SQUARED euclidean; this module's contract is the true distance
        for v in &mut out_dist[..got] {
            *v = v.sqrt();
        }
        for t in 0..got {
            out_code[t] = m.codes[at(out_idx[t])];
        }
        return Ok(tally(m, &out_code[..got], got));
    }

    // exact: cluster::top_k answers 1-BASED indices, because it was written for Ring; made 0-based here
    let mut tmp = vec![0i32; take];
    let got = cluster::top_k(&m.data, m.n, m.d, query, take, &mut tmp, out_dist);
    for t in 0..got {
        // top_k's indices run from 1 to n
        out_idx[t] = u32::try_from(i64::from(tmp[t]) - 1).unwrap_or(0);
        out_code[t] = m.codes[at(out_idx[t])];
    }
    Ok(tally(m, &out_code[..got], got))
}

/// The majority vote. THE TIE RULE IS PART OF THE CONTRACT: on an equal count the SMALLEST label code wins.
fn tally(m: &Model, codes: &[u32], used: usize) -> Verdict {
    if used == 0 {
        return Verdict { code: 0, votes: 0, used: 0 };
    }

    // n_labels is small (it is a label alphabet), so a direct count beats any map
    let mut counts = [0u32; 256];
    let mut overflow = false;
    for &c in codes {
        match counts.get_mut(at(c)) {
            Some(slot) => *slot += 1,
            None => overflow = true,
        }
    }

    if !overflow {
        let mut best: u32 = 0;
        let mut bestn: u32 = 0;
        for (i, &cn) in counts.iter().enumerate().take(counts.len().min(m.n_labels)) {
            if cn > bestn {
                bestn = cn;
                // below 256
                best = u32::try_from(i).unwrap_or(u32::MAX);
            }
        }
        return Verdict { code: best, votes: bestn, used };
    }

    // a label alphabet past 256: count each candidate directly, still smallest-code-wins
    let mut best = codes[0];
    let mut bestn: u32 = 0;
    for &c in codes {
        let mut cn: u32 = 0;
        for &o in codes {
            if o == c {
                cn += 1;
            }
        }
        if cn > bestn || (cn == bestn && c < best) {
            bestn = cn;
            best = c;
        }
    }
    Verdict { code: best, votes: bestn, used }
}

/// AGREEMENT BETWEEN AN APPROXIMATE MODEL AND EXACT SEARCH: the fraction of the nq queries (row-major nq * d) whose
/// label comes out the same with the forest and without it. Err(BAD_SHAPE) for no query, nq * d not the queries'
/// length, or k 0. The model keeps its forest.
pub fn agreement_with_exact(
    m: &mut Model,
    queries: &[f64],
    nq: usize,
    k: usize,
    budget: usize,
) -> Result<f64, String> {
    let d = m.d;
    if nq == 0 || nq.checked_mul(d) != Some(queries.len()) {
        return Err(String::from(BAD_SHAPE));
    }
    let take = k.min(m.n);

    let mut ai = vec![0u32; take];
    let mut ad = vec![0.0f64; take];
    let mut ac = vec![0u32; take];

    // the exact comparison runs against the SAME vectors, with the index bypassed
    let mut saved = m.index.take();
    let mut same = 0usize;
    for q in 0..nq {
        let query = &queries[q * d..(q + 1) * d];
        m.index = saved.take();
        let va = classify(m, query, take, budget, &mut ai, &mut ad, &mut ac);
        saved = m.index.take();
        let ve = va.and_then(|va| classify(m, query, take, budget, &mut ai, &mut ad, &mut ac).map(|ve| (va, ve)));
        match ve {
            Ok((va, ve)) => {
                if va.code == ve.code {
                    same += 1;
                }
            }
            Err(e) => {
                m.index = saved;
                return Err(e);
            }
        }
    }
    m.index = saved;
    Ok(f64_of(same) / f64_of(nq))
}

// ---- the handle and the natives -------------------------------------------------------------------------------------

/// A kNN classifier as it crosses the seam (the object behind knnmodelnew's handle): knn.Model, borrowed for each call
/// (a search writes the forest's "already seen" stamps, and the agreement lends the forest out).
pub struct KnnModel {
    model: RefCell<Model>,
}

impl KnnModel {
    fn model_mut<'a>(&'a self, a: &Args) -> Result<RefMut<'a, Model>, Refusal> {
        self.model.try_borrow_mut().map_err(|_| a.refuse(String::from("the model is in use by a running call")))
    }
}

/// Refuses a search with budget 0 whose default budget, k * trees * 8, Zig computes past a usize.
fn check_budget(a: &Args, m: &Model, take: usize, budget: usize) -> Result<(), Refusal> {
    match &m.index {
        Some(ix) if budget == 0 && ann::default_budget_overflows(ix, take) => {
            Err(a.refuse(format!("the default budget of {take} neighbours passes a usize")))
        }
        _ => Ok(()),
    }
}

/// knnmodelnew(list points, n usize, d usize, list codes, labels usize, approximate: not 0, trees usize, seed u64) ->
/// a model's handle; the null handle 0 for an empty list, no point, no dimension, n * d not the points' length, a code
/// count not n, no label, or a forest that cannot be allocated.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn knn_model_new(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineknnmodelnew", args, argc, out, |a, vals| {
            a.expect(8)?;
            let Some(pts) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let Some(codesf) = lists::numbers(a, vals, 4)? else {
                return Ok(zero());
            };
            let codes = codesf
                .iter()
                .map(|&v| {
                    stz_seam::exact_u64(v).and_then(|c| u32::try_from(c).ok()).ok_or_else(|| {
                        let what = "which is no label code: a whole number from 0 to 2^32 - 1";
                        a.refuse(format!("argument 4 holds {v}, {what}"))
                    })
                })
                .collect::<Result<Vec<u32>, Refusal>>()?;
            let n_labels = a.usize(5)?;
            let approximate = a.f64(6)? != 0.0;
            let trees = a.usize(7)?;
            let seed = a.u64(8)?;
            // modelNew's shape test, with Zig's unchecked n * d refused
            if n == 0 || d == 0 {
                return Ok(zero());
            }
            let cells = n.checked_mul(d).ok_or_else(|| a.refuse(format!("{n} rows of {d} values pass a usize")))?;
            if pts.len() != cells || codes.len() != n || n_labels == 0 {
                return Ok(zero());
            }
            all_finite(a, 1, &pts)?;
            if approximate && u32::try_from(n).is_err() {
                return Err(a.refuse(format!("{n} points: a forest numbers its points in 32 bits")));
            }
            match model_new(&pts, n, d, &codes, n_labels, approximate, trees, seed) {
                Ok(m) => Ok(Reply::Value(stz_seam::store(KnnModel { model: RefCell::new(m) }, a)?)),
                Err(_) => Ok(zero()),
            }
        })
    }
}

/// knnmodelfree(model) -> 1, or 0 for the null handle (or a handle already released)
pub fn knn_model_free(m: Option<KnnModel>) -> Result<i32, String> {
    Ok(i32::from(m.is_some()))
}

/// knnmodelclassify(model, list query, k usize, budget usize) -> [code, votes, used, (index, distance, code) per
/// neighbour consulted]; 0 for the null handle, an empty list, k 0, or a query of another width than the model's.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn knn_model_classify(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineknnmodelclassify", args, argc, out, |a, vals| {
            a.expect(4)?;
            let Some(cell) = a.nullable::<KnnModel>(1)? else {
                return Ok(zero());
            };
            let mut m = cell.model_mut(a)?;
            let Some(q) = lists::numbers(a, vals, 2)? else {
                return Ok(zero());
            };
            let k = a.usize(3)?;
            let budget = a.usize(4)?;
            if k == 0 || q.len() != m.d {
                return Ok(zero());
            }
            all_finite(a, 2, &q)?;
            let take = k.min(m.n);
            check_budget(a, &m, take, budget)?;
            let mut idx = vec![0u32; take];
            let mut dst = vec![0.0f64; take];
            let mut cod = vec![0u32; take];
            let Ok(v) = classify(&mut m, &q, take, budget, &mut idx, &mut dst, &mut cod) else {
                return Ok(zero());
            };
            let mut flat = Vec::with_capacity(3 + 3 * v.used);
            flat.extend([f64::from(v.code), f64::from(v.votes), f64_of(v.used)]);
            for t in 0..v.used {
                flat.extend([f64::from(idx[t]), dst[t], f64::from(cod[t])]);
            }
            Ok(Reply::numbers(flat))
        })
    }
}

/// knnmodelagreement(model, list queries, nq usize, k usize, budget usize) -> the fraction of the queries whose label
/// the forest and the exact search agree on; 0 for the null handle or an empty list; -1 for no query, nq * d not the
/// queries' length, or k 0.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn knn_model_agreement(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineknnmodelagreement", args, argc, out, |a, vals| {
            a.expect(5)?;
            let Some(cell) = a.nullable::<KnnModel>(1)? else {
                return Ok(zero());
            };
            let mut m = cell.model_mut(a)?;
            let Some(qs) = lists::numbers(a, vals, 2)? else {
                return Ok(zero());
            };
            let nq = a.usize(3)?;
            let k = a.usize(4)?;
            let budget = a.usize(5)?;
            // agreementWithExact's tests, in its order, with the products Zig leaves unchecked refused
            if nq != 0 {
                let need = nq
                    .checked_mul(m.d)
                    .ok_or_else(|| a.refuse(format!("{nq} queries of {} values pass a usize", m.d)))?;
                if qs.len() == need && k != 0 {
                    all_finite(a, 2, &qs)?;
                    check_budget(a, &m, k.min(m.n), budget)?;
                }
            }
            match agreement_with_exact(&mut m, &qs, nq, k, budget) {
                Ok(r) => Ok(Reply::Value(Answer::Num(r))),
                Err(_) => Ok(Reply::Value(Answer::Int(-1))),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A uniform number in [0, 1) from a small LCG, for the clouds of the tests.
    fn unit(s: &mut u64) -> f64 {
        *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        f64_of(usize::try_from(*s >> 11).unwrap()) / 9_007_199_254_740_992.0
    }

    /// knn.zig's twoClusters: `per` points in the unit square labelled 0, `per` around (5.5, 5.5) labelled 1,
    /// interleaved.
    fn two_clusters(per: usize, seed: u64) -> (Vec<f64>, Vec<u32>) {
        let mut s = seed;
        let (mut x, mut c) = (vec![0.0; per * 4], vec![0u32; per * 2]);
        for i in 0..per {
            x[i * 4] = unit(&mut s);
            x[i * 4 + 1] = unit(&mut s);
            c[i * 2] = 0;
            x[i * 4 + 2] = 5.0 + unit(&mut s);
            x[i * 4 + 3] = 5.0 + unit(&mut s);
            c[i * 2 + 1] = 1;
        }
        (x, c)
    }

    #[test]
    fn the_verdict_is_the_whole_answer() {
        let (x, c) = two_clusters(150, 99);
        let mut m = model_new(&x, 300, 2, &c, 2, false, 0, 0).unwrap();
        let (mut idx, mut dst, mut cod) = ([0u32; 5], [0.0; 5], [0u32; 5]);
        let v = classify(&mut m, &[0.5, 0.5], 5, 0, &mut idx, &mut dst, &mut cod).unwrap();
        assert_eq!(v.code, 0);
        assert_eq!(v.used, 5);
        assert!(v.votes >= 3);
        for i in 0..v.used {
            assert!(idx[i] < 300);
            assert_eq!(m.codes[at(idx[i])], cod[i]);
            if i > 0 {
                assert!(dst[i] >= dst[i - 1]);
            }
        }
        let p = at(idx[0]) * 2;
        let want = ((m.data[p] - 0.5).powi(2) + (m.data[p + 1] - 0.5).powi(2)).sqrt();
        assert!((want - dst[0]).abs() < 1e-12);
        let v2 = classify(&mut m, &[5.5, 5.5], 5, 0, &mut idx, &mut dst, &mut cod).unwrap();
        assert_eq!(v2.code, 1);
    }

    #[test]
    fn exact_and_approximate_answer_the_same_call() {
        let (x, c) = two_clusters(400, 7);
        let mut exact = model_new(&x, 800, 2, &c, 2, false, 0, 0).unwrap();
        let mut appr = model_new(&x, 800, 2, &c, 2, true, 24, 42).unwrap();
        let (mut ei, mut ed, mut ec) = ([0u32; 5], [0.0; 5], [0u32; 5]);
        let (mut ai, mut ad, mut ac) = ([0u32; 5], [0.0; 5], [0u32; 5]);
        let q = [0.4, 0.6];
        let ve = classify(&mut exact, &q, 5, 0, &mut ei, &mut ed, &mut ec).unwrap();
        let va = classify(&mut appr, &q, 5, 0, &mut ai, &mut ad, &mut ac).unwrap();
        assert_eq!(ve.code, va.code);
        assert_eq!(ve.used, va.used);
        assert!(ei.iter().chain(ai.iter()).all(|&i| i < 800));
        // a budget of every point: the forest finds exactly the exact neighbours, distances true in both
        let vf = classify(&mut appr, &q, 5, 800, &mut ai, &mut ad, &mut ac).unwrap();
        assert_eq!((vf, ai, ac), (ve, ei, ec));
        for t in 0..5 {
            assert!((ad[t] - ed[t]).abs() < 1e-12);
        }
    }

    #[test]
    fn the_tie_rule_is_fixed_the_smallest_code_wins() {
        let x = [1.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, -1.0];
        let c = [1, 1, 0, 0];
        let mut m = model_new(&x, 4, 2, &c, 2, false, 0, 0).unwrap();
        let (mut idx, mut dst, mut cod) = ([0u32; 4], [0.0; 4], [0u32; 4]);
        let v = classify(&mut m, &[0.0, 0.0], 4, 0, &mut idx, &mut dst, &mut cod).unwrap();
        assert_eq!(v.votes, 2);
        assert_eq!(v.code, 0);
        // the same rule past 256 codes
        let c2 = [300, 300, 299, 299];
        let mut m2 = model_new(&x, 4, 2, &c2, 400, false, 0, 0).unwrap();
        let v2 = classify(&mut m2, &[0.0, 0.0], 4, 0, &mut idx, &mut dst, &mut cod).unwrap();
        assert_eq!((v2.code, v2.votes), (299, 2));
    }

    #[test]
    fn agreement_is_measured_here_and_leaves_the_model_approximate() {
        let (x, c) = two_clusters(500, 3);
        let mut m = model_new(&x, 1000, 2, &c, 2, true, 24, 7).unwrap();
        let mut s = 4242u64;
        let qs: Vec<f64> = (0..80).map(|_| unit(&mut s) * 6.0).collect();
        let agree = agreement_with_exact(&mut m, &qs, 40, 5, 0).unwrap();
        assert!(agree > 0.9, "{agree}");
        assert!(m.index.is_some());
        // k 0 is a bad shape, and the model still keeps its forest
        assert_eq!(agreement_with_exact(&mut m, &qs, 40, 0, 0).err().as_deref(), Some(BAD_SHAPE));
        assert!(m.index.is_some());
        assert_eq!(agreement_with_exact(&mut m, &qs, 39, 5, 0).err().as_deref(), Some(BAD_SHAPE));
    }

    #[test]
    fn the_awkward_shapes_are_refused_rather_than_half_answered() {
        let x = [1.0, 2.0, 3.0, 4.0];
        let c = [0, 1];
        assert!(model_new(&x, 2, 2, &c[..1], 2, false, 0, 0).is_err());
        assert!(model_new(&x, 3, 2, &c, 2, false, 0, 0).is_err());
        assert!(model_new(&x, 2, 2, &c, 0, false, 0, 0).is_err());
        let mut m = model_new(&x, 2, 2, &c, 2, false, 0, 0).unwrap();
        let (mut idx, mut dst, mut cod) = ([0u32; 5], [0.0; 5], [0u32; 5]);
        let v = classify(&mut m, &[1.0, 2.0], 5, 0, &mut idx, &mut dst, &mut cod).unwrap();
        assert_eq!(v.used, 2);
        assert!(classify(&mut m, &[1.0], 2, 0, &mut idx, &mut dst, &mut cod).is_err());
    }

    // The answers knn.zig gives (stzlib 9f08c4dec, Zig 0.15.2, run 2026-12-03 from a harness importing it): the exact
    // and the approximate model's verdicts, neighbours and distances to the bit, and the agreement.
    #[test]
    fn the_model_is_zigs() {
        use super::super::cluster::tests::{fnv, lcg};
        let n = 400;
        let x = lcg(n * 2, 9, 0);
        let c: Vec<u32> = (0..n)
            .map(|i| {
                let (a, b) = (x[i * 2], x[i * 2 + 1]);
                if a + b > 0.5 {
                    2
                } else if a - b > 0.0 {
                    1
                } else {
                    0
                }
            })
            .collect();
        let mut ex = model_new(&x, n, 2, &c, 3, false, 0, 0).unwrap();
        let mut ap = model_new(&x, n, 2, &c, 3, true, 6, 13).unwrap();
        let q0 = [0.2, 0.31];
        let (mut idx, mut dst, mut cod) = ([0u32; 7], [0.0; 7], [0u32; 7]);
        let ve = classify(&mut ex, &q0, 7, 0, &mut idx, &mut dst, &mut cod).unwrap();
        assert_eq!(ve, Verdict { code: 2, votes: 5, used: 7 });
        assert_eq!(idx, [280, 313, 230, 241, 368, 308, 119]);
        assert_eq!(fnv(dst.iter().map(|v| v.to_bits())), 0xdaf17b6f6d037973);
        let va = classify(&mut ap, &q0, 7, 9, &mut idx, &mut dst, &mut cod).unwrap();
        assert_eq!(va, Verdict { code: 2, votes: 4, used: 7 });
        assert_eq!(idx, [280, 313, 257, 118, 200, 135, 324]);
        assert_eq!(fnv(dst.iter().map(|v| v.to_bits())), 0x6629a30fd2bbdb96);
        let qs = lcg(60, 31, 0);
        assert_eq!(agreement_with_exact(&mut ap, &qs, 30, 7, 9).map(f64::to_bits), Ok(0x3ff0000000000000));
    }

    // hand case: three points on a line, k 3; the exact path answers 0-based indices and true distances
    #[test]
    fn exact_knn_on_a_few_points() {
        let x = [0.0, 0.0, 3.0, 4.0, 1.0, 0.0];
        let c = [2, 0, 2];
        let mut m = model_new(&x, 3, 2, &c, 3, false, 0, 0).unwrap();
        let (mut idx, mut dst, mut cod) = ([0u32; 3], [0.0; 3], [0u32; 3]);
        let v = classify(&mut m, &[0.0, 0.0], 3, 0, &mut idx, &mut dst, &mut cod).unwrap();
        assert_eq!(v, Verdict { code: 2, votes: 2, used: 3 });
        assert_eq!(idx, [0, 2, 1]);
        assert_eq!(dst, [0.0, 1.0, 5.0]);
        assert_eq!(cod, [2, 2, 0]);
    }
}
