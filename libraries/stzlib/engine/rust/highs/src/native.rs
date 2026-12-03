//! The natives of the group written by hand, ported from engine/src/ring_bridge_highs.zig: solve and violation take
//! LISTS of numbers and solve answers one, and stz_seam reads and answers no list. Each reads its arguments through
//! `stz_seam::call` like a generated native -- the count is checked, a refusal names the native -- reads a list
//! through the host's own callbacks (haro vm/src/native.zig, HostApi: a list argument is lent for the call), and
//! builds its answer list after the call, through list_new and list_push_num, as geo/src/native.rs does.
//!
//! What the bridge reads, kept: an argument that is no list, n or m out of range, and lists of the wrong lengths do not
//! make a model, and answer the number 0 (solve) or -1 (violation), which stzLinearSolver.haro tests for. What is
//! refused here where the Zig read it as 0: an item of a list that is no number, NaN, and a count, a number of
//! milliseconds or a flag that is a text or a fraction.

use crate::highs::{self, Model};
use std::ffi::{c_int, c_void};
use stz_seam::{Answer, Args, HostApi, Refusal, RppList, RppVal, TAG_INT, TAG_LIST, TAG_NIL, TAG_NUM, TAG_STR, call, host};

fn kind(tag: u32) -> &'static str {
    match tag {
        TAG_NIL => "nothing",
        TAG_INT | TAG_NUM => "a number",
        TAG_STR => "a text",
        TAG_LIST => "a list",
        _ => "a value of another kind",
    }
}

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

/// The list argument `k` read as numbers: None when it is no list (the bridge's "no model"); refused when an item is
/// no number, or NaN.
fn numbers(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<Vec<f64>>, Refusal> {
    let Some(v) = k.checked_sub(1).and_then(|i| vals.get(i)).copied() else {
        return Err(a.refuse(format!("argument {k} is missing")));
    };
    if v.tag != TAG_LIST {
        return Ok(None);
    }
    let h: &HostApi = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    let list: RppList = std::ptr::with_exposed_provenance_mut::<c_void>(addr);
    // SAFETY: list_len is Haro's; the list is lent for the call (native.zig: a list argument is BORROWED).
    let n = unsafe { (h.list_len)(list) };
    let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
    for i in 1..=n {
        // SAFETY: as above; i is 1-based and inside the list, as list_len counts.
        let tag = unsafe { (h.list_tag)(list, i) };
        if tag != TAG_INT && tag != TAG_NUM {
            return Err(a.refuse(format!("argument {k}, item {i}, is {} where a number is wanted", kind(tag))));
        }
        // SAFETY: as above.
        let x = unsafe { (h.list_num)(list, i) };
        if x.is_nan() {
            return Err(a.refuse(format!("argument {k}, item {i}, is NaN where a number is wanted")));
        }
        out.push(x);
    }
    Ok(Some(out))
}

/// The eight lists of a model (arguments 1 and 3 to 9), or None when one of them is no list.
fn lists(a: &Args, vals: &[RppVal]) -> Result<Option<[Vec<f64>; 8]>, Refusal> {
    let mut got: Vec<Vec<f64>> = Vec::with_capacity(8);
    for k in [1, 3, 4, 5, 6, 7, 8, 9] {
        match numbers(a, vals, k)? {
            Some(v) => got.push(v),
            None => return Ok(None),
        }
    }
    Ok(got.try_into().ok())
}

/// The model the lists make, for n variables and m rows; None when a list has the wrong length.
fn model(l: [Vec<f64>; 8], n: usize, m: usize, maximize: bool) -> Option<Model> {
    let [obj, lb, ubf, hasub, isint, mat, sensef, rhs] = l;
    let mn = m.checked_mul(n)?;
    if obj.len() != n
        || lb.len() != n
        || ubf.len() != n
        || hasub.len() != n
        || isint.len() != n
        || mat.len() != mn
        || sensef.len() != m
        || rhs.len() != m
    {
        return None;
    }
    let ub = (0..n).map(|j| if hasub[j] != 0.0 { ubf[j] } else { f64::INFINITY }).collect();
    let is_int = isint.iter().map(|&x| x != 0.0).collect();
    let sense = sensef.iter().map(|&s| if s < 0.0 { -1 } else if s > 0.0 { 1 } else { 0 }).collect();
    Some(Model { n, m, obj, maximize, lb, ub, is_int, mat, sense, rhs })
}

enum Out {
    Number(f64),
    Numbers(Vec<f64>),
}

/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer(out: *mut RppVal, ans: &Out) {
    let Out::Numbers(v) = ans else { return };
    let Some(h) = host() else { return };
    // SAFETY: list_new is Haro's; the list holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for &x in v {
        // SAFETY: list_push_num is Haro's, given the list this native is building.
        unsafe { (h.list_push_num)(list, x) };
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// Runs a native whose answer may be a list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn run(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args, &[RppVal]) -> Result<Out, Refusal>,
) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    let mut ans = Out::Number(0.0);
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            ans = body(a, vals)?;
            Ok(match &ans {
                Out::Number(x) => Answer::Num(*x),
                Out::Numbers(_) => Answer::Nil,
            })
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer(out, &ans) };
    }
    rc
}

/// (obj, maximize, lb, ub, hasUb, int, mat, sense, rhs, n, m, ms) -> [ status, objective, iterations, nodes, worst,
/// HiGHS's own status, x1 .. xn ], or the number 0 when the arguments do not make a model.
fn solve_body(a: &Args, vals: &[RppVal]) -> Result<Out, Refusal> {
    a.expect(12)?;
    let Some(l) = lists(a, vals)? else { return Ok(Out::Number(0.0)) };
    let n = a.i64(10)?;
    let m = a.i64(11)?;
    if n < 1 || m < 0 || n > 1_000_000 || m > 1_000_000 {
        return Ok(Out::Number(0.0));
    }
    let (Ok(n), Ok(m)) = (usize::try_from(n), usize::try_from(m)) else { return Ok(Out::Number(0.0)) };
    let ms = a.i64(12)?;
    let maximize = a.f64(2)? != 0.0;
    let Some(model) = model(l, n, m, maximize) else { return Ok(Out::Number(0.0)) };
    // milliseconds from 1 to 4,000,000,000 are a limit, any other number none, as the bridge reads them
    let ms = if (1..=4_000_000_000).contains(&ms) { u32::try_from(ms).unwrap_or(0) } else { 0 };
    let Some(r) = highs::solve(&model, ms) else { return Ok(Out::Number(0.0)) };
    let mut v = vec![
        f64::from(r.status as i32),
        r.objective,
        f64::from(r.iterations),
        // exact: a count of nodes is far below 2^53
        r.nodes as f64,
        r.worst,
        f64::from(r.highs_status),
    ];
    v.extend_from_slice(&r.values);
    Ok(Out::Numbers(v))
}

/// (obj, maximize, lb, ub, hasUb, int, mat, sense, rhs, n, m, [ x1 .. xn ]) -> the largest violation of the model by x;
/// -1 when the arguments do not make a model. The bridge does not read maximize, and neither does this.
fn violation_body(a: &Args, vals: &[RppVal]) -> Result<Out, Refusal> {
    a.expect(12)?;
    let Some(l) = lists(a, vals)? else { return Ok(Out::Number(-1.0)) };
    let Some(x) = numbers(a, vals, 12)? else { return Ok(Out::Number(-1.0)) };
    // a negative count is 0, as the bridge reads it (@max(0, n))
    let n = usize::try_from(a.i64(10)?.max(0)).unwrap_or(0);
    let m = usize::try_from(a.i64(11)?.max(0)).unwrap_or(0);
    if n == 0 || x.len() != n {
        return Ok(Out::Number(-1.0));
    }
    let Some(model) = model(l, n, m, false) else { return Ok(Out::Number(-1.0)) };
    Ok(Out::Number(highs::violation(&model, &x)))
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn solve(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { run("stzenginehighssolve", args, argc, out, solve_body) }
}

/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn violation(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { run("stzenginehighsviolation", args, argc, out, violation_body) }
}
