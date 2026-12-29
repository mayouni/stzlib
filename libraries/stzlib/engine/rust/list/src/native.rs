//! The natives of the group written by hand: stz_seam reads and answers numbers, texts and handles, and these take a
//! Haro LIST, answer one, answer a value of a kind chosen at run time (reduce), or keep handle ids of their own (the
//! residency cache). Each reads its arguments through `stz_seam::call` like a generated native -- the count is
//! checked, a refusal names the native -- and reads or builds a list through the host's own list callbacks
//! (marshal.rs). A list answer is written into `out` after the call has answered.
//!
//! What stz_seam would need so that these become declarations in seam.decl (reported to the desk): an argument type
//! `list` (a borrowed Haro list, read as stz_valuecore::Plain values, or a `haro list` view), an answer type `list`
//! (a Vec<Plain>, built through list_new / list_push_*), an answer type for a value whose kind is decided at run time
//! (a Plain answered as Int, Num or Text), and a way to release a handle id that is not an argument (the cache).

use std::collections::{HashMap, VecDeque};
use std::ffi::{c_int, c_void};
use std::sync::{Mutex, PoisonError};

use stz_seam::{Answer, Args, Refusal, RppVal, TAG_LIST, TAG_NUM, call, host};

use crate::exprops::{self, Reduced};
use crate::list::{List, Mode, Node, Plain, boxed, to_i64};
use crate::marshal::{HaroList, NewList, list_from_haro};
use crate::sets;
use stz_valuecore as core;

/// The arguments of a call as Haro passes them, for reading a list.
///
/// # Safety
/// `args` and `argc` are as Haro passes them to a native: `argc` values at `args`, valid for the call.
unsafe fn raw<'a>(args: *const RppVal, argc: u32) -> &'a [RppVal] {
    let n = usize::try_from(argc).unwrap_or(0);
    if n == 0 || args.is_null() {
        return &[];
    }
    // SAFETY: as this function's contract says.
    unsafe { std::slice::from_raw_parts(args, n) }
}

/// Argument `k` (from 1) as a Haro list, or None when it is no list (the Zig bridge's `islist` test).
fn haro_list<'h>(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<HaroList<'h>>, Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Ok(None);
    }
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    let list = std::ptr::with_exposed_provenance_mut::<c_void>(addr);
    // SAFETY: a list argument is lent by Haro for the call (native.zig: a list argument is BORROWED).
    Ok(Some(unsafe { HaroList::new(h, list) }))
}

/// Writes a list into `out`, which holds a finished answer; leaves it as it is when the host cannot make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, fill: impl FnOnce(&NewList)) {
    let Some(h) = host() else { return };
    let Some(l) = NewList::new(h) else { return };
    fill(&l);
    let Ok(bits) = u64::try_from(l.list.expose_provenance()) else { return };
    // SAFETY: as this function's contract says; the list's one reference passes to the VM.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// A native whose body computes a list of values to answer.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn list_native(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args, &[RppVal]) -> Result<Vec<Plain>, Refusal>,
) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    let mut items: Vec<Plain> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = body(a, vals)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot.
        unsafe {
            answer_list(out, |l| {
                for v in &items {
                    l.push_value(v);
                }
            })
        };
    }
    rc
}

/// Positions from 0 as the bridge's retPositions answers them: numbers from 1.
fn positions(p: &[i64]) -> Vec<Plain> {
    p.iter().map(|&i| Plain::Int(i + 1)).collect()
}

// ---- list arguments ---------------------------------------------------------------------------------------------------

/// marshalfromringlist(list): the engine list a Haro list marshals into; the null handle 0 for an argument that is no
/// list, as the Zig bridge answers it.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn marshal_from_ring_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginelistmarshalfromringlist", args, argc, out, |a| {
            a.expect(1)?;
            match haro_list(a, vals, 1)? {
                Some(hl) => {
                    let l = list_from_haro(&hl).map_err(|why| a.refuse(format!("argument 1 {why}")))?;
                    stz_seam::store(l, a)
                }
                None => Ok(Answer::Int(0)),
            }
        })
    }
}

/// contenttoringlist(list): the items as a Haro list, nested lists nested (read as stored: Zig's typed resolver).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn content_to_ring_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistcontenttoringlist", args, argc, out, |a, _| {
            a.expect(1)?;
            Ok(a.nullable::<List>(1)?.map(List::snaps).unwrap_or_default())
        })
    }
}

/// evalcolumns(columns, nrows, formula): the formula for each row over a Haro list of column lists; an empty list when
/// the first argument is no list or the formula does not compile.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn eval_columns(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistevalcolumns", args, argc, out, |a, vals| {
            a.expect(3)?;
            let nrows = a.usize(2)?;
            let formula = a.bytes(3)?;
            let Some(hl) = haro_list(a, vals, 1)? else { return Ok(Vec::new()) };
            let cols = crate::marshal::from_haro(&hl).map_err(|why| a.refuse(format!("argument 1 {why}")))?.0;
            Ok(exprops::eval_columns(&cols, nrows, formula).unwrap_or_default())
        })
    }
}

/// evalcolumnsdense(columns, nrows, formula): the same over numbers only, read straight into a matrix of doubles; a
/// cell that is no number, a missing cell and a column that is no list read 0 (the Zig bridge leaves them unset).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn eval_columns_dense(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistevalcolumnsdense", args, argc, out, |a, vals| {
            a.expect(3)?;
            let nrows = a.usize(2)?;
            let formula = a.bytes(3)?;
            let Some(hl) = haro_list(a, vals, 1)? else { return Ok(Vec::new()) };
            let ncols = usize::try_from(hl.len()).expect("a u32 fits a usize");
            if ncols == 0 || nrows == 0 {
                return Ok(Vec::new());
            }
            let cells = ncols.checked_mul(nrows).ok_or_else(|| a.refuse(String::from("the matrix passes the largest size")))?;
            let mut m = vec![0.0f64; cells];
            for c in 0..ncols {
                let ci = u32::try_from(c + 1).expect("a column index fits a u32");
                if hl.tag(ci) != TAG_LIST {
                    continue;
                }
                let Some(col) = hl.sub(ci) else { continue };
                let rows = usize::try_from(col.len()).expect("a u32 fits a usize").min(nrows);
                for r in 0..rows {
                    let ri = u32::try_from(r + 1).expect("a row index fits a u32");
                    let t = col.tag(ri);
                    if t == stz_seam::TAG_INT || t == TAG_NUM {
                        m[c * nrows + r] = col.num(ri);
                    }
                }
            }
            Ok(exprops::eval_dense(&m, ncols, nrows, formula).unwrap_or_default().into_iter().map(Plain::Float).collect())
        })
    }
}

// ---- list answers -----------------------------------------------------------------------------------------------------

/// findallcs(list, value, cs): the positions (from 1) of the items equal to the value.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn find_all_cs(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistfindallcs", args, argc, out, |a, _| {
            a.expect(3)?;
            let l = boxed(a.nullable::<List>(1)?);
            let v = a.nullable::<Node>(2)?;
            let cs = a.i32(3)?;
            let (Some(l), Some(v)) = (l, v) else { return Ok(Vec::new()) };
            Ok(positions(&crate::basic::all_indexes(l, &v.snap(), cs != 0)))
        })
    }
}

/// findallint(list, n): the positions (from 1) of the items equal to the integer, as list.zig's typed bridge reads
/// them: in a dense int list every int, in a dense float list every float equal to it as a double, in a boxed list
/// the ints only.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn find_all_int(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistfindallint", args, argc, out, |a, _| {
            a.expect(2)?;
            let l = a.nullable::<List>(1)?;
            let needle = a.i64(2)?;
            let Some(l) = l else { return Ok(Vec::new()) };
            let floats = l.mode() == Mode::Floats;
            let fneedle = core::int_to_float(needle);
            let found: Vec<i64> = l
                .snaps()
                .iter()
                .enumerate()
                .filter(|(_, p)| match p {
                    Plain::Int(x) => *x == needle,
                    Plain::Float(f) => floats && *f == fneedle,
                    _ => false,
                })
                .map(|(i, _)| to_i64(i))
                .collect();
            Ok(positions(&found))
        })
    }
}

/// findallheldcs(host, holder, cs): the positions (from 1) of the items of `host` equal to the first item of `holder`.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn find_all_held_cs(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistfindallheldcs", args, argc, out, |a, _| {
            a.expect(3)?;
            let host_l = boxed(a.nullable::<List>(1)?);
            let holder = boxed(a.nullable::<List>(2)?);
            let cs = a.i32(3)?;
            let (Some(hl), Some(holder)) = (host_l, holder) else { return Ok(Vec::new()) };
            let Some(needle) = holder.get_snap(0) else { return Ok(Vec::new()) };
            Ok(positions(&crate::basic::all_indexes(hl, &needle, cs != 0)))
        })
    }
}

/// findallw(list, expression): the positions (from 1) of the items for which the expression is true.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn find_all_w(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistfindallw", args, argc, out, |a, _| {
            a.expect(2)?;
            let l = a.nullable::<List>(1)?;
            let src = a.bytes(2)?;
            Ok(positions(&exprops::find_all_w(l, src)))
        })
    }
}

/// findduplicatescs(list, cs): the positions (from 1) of the items equal to an item before them.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn find_duplicates_cs(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistfindduplicatescs", args, argc, out, |a, _| {
            a.expect(2)?;
            let l = boxed(a.nullable::<List>(1)?);
            let cs = a.i32(2)?;
            Ok(positions(&sets::find_duplicates_cs(l, cs).unwrap_or_default()))
        })
    }
}

/// findnonduplicatedcs(list, cs): the positions (from 1) of the items equal to no other item.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn find_non_duplicated_cs(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginelistfindnonduplicatedcs", args, argc, out, |a, _| {
            a.expect(2)?;
            let l = boxed(a.nullable::<List>(1)?);
            let cs = a.i32(2)?;
            Ok(positions(&sets::find_non_duplicated_cs(l, cs).unwrap_or_default()))
        })
    }
}

// ---- reduce: an int, a float or a text ----------------------------------------------------------------------------------

fn reduced_answer(r: Reduced) -> Answer {
    match r {
        Reduced::Int(n) => Answer::Int(n),
        Reduced::Float(f) => Answer::Num(f),
        Reduced::Text(s) => Answer::Text(s),
    }
}

/// reduceexpr(list, expression, init): the fold from the integer `init`.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn reduce_expr(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginelistreduceexpr", args, argc, out, |a| {
            a.expect(3)?;
            let l = a.nullable::<List>(1)?;
            let src = a.bytes(2)?;
            let init = a.i64(3)?;
            Ok(reduced_answer(exprops::reduce_expr(l, src, Some(init))))
        })
    }
}

/// reduceexprnoinit(list, expression): the fold from the first item.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn reduce_expr_no_init(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginelistreduceexprnoinit", args, argc, out, |a| {
            a.expect(2)?;
            let l = a.nullable::<List>(1)?;
            let src = a.bytes(2)?;
            Ok(reduced_answer(exprops::reduce_expr(l, src, None)))
        })
    }
}

// ---- the residency cache ----------------------------------------------------------------------------------------------
//
// ring_bridge_list.zig's bounded cache of marshalled lists: it OWNS the handles registered in it, answers a generation
// for each, and evicts the oldest live entries when the items it holds pass 8,000,000 or its entries 1,024 (never the
// last one), freeing the list and releasing its handle. Generations count from 1, so 0 is "not cached".

const CACHE_MAX_ITEMS: usize = 8_000_000;
const CACHE_MAX_ENTRIES: usize = 1024;

struct Cache {
    map: HashMap<u64, (i64, usize)>,
    fifo: VecDeque<u64>,
    generation: u64,
    total_items: usize,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn with_cache<R>(f: impl FnOnce(&mut Cache) -> R) -> R {
    let mut g = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let c = g.get_or_insert_with(|| Cache { map: HashMap::new(), fifo: VecDeque::new(), generation: 0, total_items: 0 });
    f(c)
}

/// Frees the list a handle id names and releases the id, as cacheFreeEntry does; a stale id releases nothing.
fn release_id(id: i64) {
    let Ok(n) = u64::try_from(id) else { return };
    let arg = RppVal { bits: n, tag: stz_seam::TAG_INT, len: 0 };
    let mut slot = RppVal { bits: 0, tag: stz_seam::TAG_NIL, len: 0 };
    // SAFETY: one argument at &arg and one answer slot, both live for the call; the release is the seam's own.
    let _ = unsafe {
        call("stzenginelistcacheinvalidate", &arg, 1, &mut slot, |a| {
            drop(a.release::<List>(1)?);
            Ok(Answer::Nil)
        })
    };
}

/// Removes one entry; the id to release, when there was one.
fn cache_take(c: &mut Cache, generation: u64) -> Option<i64> {
    let (id, items) = c.map.remove(&generation)?;
    c.total_items -= items;
    Some(id)
}

/// cacheregister(handle): the generation it is cached under; 0 for the null handle. A stale handle is refused.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn cache_register(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut evicted: Vec<i64> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginelistcacheregister", args, argc, out, |a| {
            a.expect(1)?;
            let Some(l) = a.nullable::<List>(1)? else { return Ok(Answer::Int(0)) };
            let id = a.i64(1)?;
            let n = l.len();
            let generation = with_cache(|c| {
                c.generation += 1;
                let generation = c.generation;
                c.map.insert(generation, (id, n));
                c.total_items += n;
                c.fifo.push_back(generation);
                while (c.total_items > CACHE_MAX_ITEMS || c.map.len() > CACHE_MAX_ENTRIES) && c.map.len() > 1 {
                    let Some(victim) = c.fifo.pop_front() else { break };
                    if let Some(vid) = cache_take(c, victim) {
                        evicted.push(vid);
                    }
                }
                generation
            });
            stz_seam::IntoAnswer::into_answer(generation, a)
        })
    };
    for id in evicted {
        release_id(id);
    }
    rc
}

/// cacheget(generation): the handle id cached under it, or 0 when it was evicted, invalidated or never given.
pub fn cache_get(generation: u64) -> i64 {
    with_cache(|c| c.map.get(&generation).map_or(0, |e| e.0))
}

/// cacheinvalidate(generation): frees the cached list and releases its handle; answers nothing.
pub fn cache_invalidate(generation: u64) {
    let id = with_cache(|c| {
        let id = cache_take(c, generation);
        c.fifo.retain(|&g| g != generation);
        id
    });
    if let Some(id) = id {
        release_id(id);
    }
}
