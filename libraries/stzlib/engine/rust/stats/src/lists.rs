//! Lists across the seam, for the group's hand-written natives: stz_seam reads and answers numbers, texts and handles
//! only (SEAM-LIST-01 will add lists; until then every name of this group that takes or answers a list is a native
//! written by hand, in the shape of sequence/src/native.rs, and goes through this module).
//!
//! A native's arguments are read through `stz_seam::call` like a generated native's -- the count is checked, a scalar
//! or a handle is read through `Args`, a refusal names the native -- and a list argument is read through the host's own
//! list callbacks (haro vm/src/native.zig, HostApi). A list answer is built after the call has succeeded, so a refused
//! call leaves no half-built list behind.
//!
//! The unsafe code here is the calls into the host's C callbacks, and the reading of the argument array Haro passes
//! (`Args` keeps it private; the seam's list reader will remove that).

use std::ffi::{c_int, c_void};
use stz_seam::{Answer, Args, HostApi, Refusal, RppVal, TAG_INT, TAG_LIST, TAG_NIL, TAG_NUM, TAG_STR, call, host};

fn kind(tag: u32) -> &'static str {
    match tag {
        TAG_NIL => "nothing",
        TAG_INT | TAG_NUM => "a number",
        TAG_STR => "a text",
        TAG_LIST => "a list",
        _ => "a value of another kind",
    }
}

/// One item of a list answer.
pub enum Item {
    Num(f64),
    Text(Vec<u8>),
    List(Vec<Item>),
}

/// What a hand-written native answers: a value the seam answers, or a list.
pub enum Reply {
    Value(Answer),
    List(Vec<Item>),
}

impl Reply {
    /// A flat list of numbers.
    pub fn numbers(v: impl IntoIterator<Item = f64>) -> Reply {
        Reply::List(v.into_iter().map(Item::Num).collect())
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

/// The host's handle of list argument `k` (1-based); refused when the argument is no list.
fn list_at(a: &Args, vals: &[RppVal], k: usize) -> Result<(&'static HostApi, *mut c_void), Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Err(a.refuse(format!("argument {k} is {} where a list of numbers is wanted", kind(v.tag))));
    }
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    Ok((h, std::ptr::with_exposed_provenance_mut::<c_void>(addr)))
}

/// The numbers of one list, items 1 to n; refused when an item is not a number.
fn row_numbers(a: &Args, h: &HostApi, list: *mut c_void, k: usize, out: &mut Vec<f64>) -> Result<(), Refusal> {
    // SAFETY: list_len is Haro's; the list is lent for the call (native.zig: a list argument is BORROWED).
    let n = unsafe { (h.list_len)(list) };
    for i in 1..=n {
        // SAFETY: as above; i is 1-based and inside the list.
        let tag = unsafe { (h.list_tag)(list, i) };
        if tag != TAG_INT && tag != TAG_NUM {
            return Err(a.refuse(format!("argument {k} holds {} where a number is wanted", kind(tag))));
        }
        // SAFETY: as above.
        out.push(unsafe { (h.list_num)(list, i) });
    }
    Ok(())
}

/// ring_bridge_stats.zig's `listToF64`: the numbers of list argument `k`, a FLAT list or a list of ROWS of one width
/// walked row by row. None, as Zig answers null, for an empty list, an empty first row, and rows that are ragged or mixed
/// with numbers; refused when the argument is no list, or an item is not a number (Zig reads it as 0).
pub fn numbers(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<Vec<f64>>, Refusal> {
    let (h, list) = list_at(a, vals, k)?;
    // SAFETY: list_len and list_tag are Haro's; the list is lent for the call.
    let n = unsafe { (h.list_len)(list) };
    if n == 0 {
        return Ok(None);
    }
    // SAFETY: as above.
    if unsafe { (h.list_tag)(list, 1) } != TAG_LIST {
        let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
        row_numbers(a, h, list, k, &mut out)?;
        return Ok(Some(out));
    }
    // rows: the first row's width is the width
    // SAFETY: list_list is Haro's; item 1 is a list, lent for the call with its parent.
    let first = unsafe { (h.list_list)(list, 1) };
    // SAFETY: as above.
    let width = unsafe { (h.list_len)(first) };
    if width == 0 {
        return Ok(None);
    }
    let mut out = Vec::new();
    for i in 1..=n {
        // SAFETY: as above.
        if unsafe { (h.list_tag)(list, i) } != TAG_LIST {
            return Ok(None);
        }
        // SAFETY: as above.
        let row = unsafe { (h.list_list)(list, i) };
        // SAFETY: as above.
        if unsafe { (h.list_len)(row) } != width {
            return Ok(None);
        }
        row_numbers(a, h, row, k, &mut out)?;
    }
    Ok(Some(out))
}

/// A TABLE argument, as ring_bridge_stats.zig's Tukey faces read one (`tukeyTableDims` then listToF64): a non-empty
/// list whose first item is a row of a non-zero width, every row that width; answered as (the values row by row, rows,
/// columns). None for any other shape, where the Zig bridge answers its empty text; refused when the argument is no
/// list, or a value is not a number.
pub fn table(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<(Vec<f64>, usize, usize)>, Refusal> {
    let (h, list) = list_at(a, vals, k)?;
    // SAFETY: list_len and list_tag are Haro's; the list is lent for the call.
    let n = unsafe { (h.list_len)(list) };
    // SAFETY: as above.
    if n == 0 || unsafe { (h.list_tag)(list, 1) } != TAG_LIST {
        return Ok(None);
    }
    // SAFETY: list_list is Haro's; item 1 is a list, lent for the call with its parent.
    let width = unsafe { (h.list_len)((h.list_list)(list, 1)) };
    if width == 0 {
        return Ok(None);
    }
    let (rows, cols) = (usize::try_from(n).unwrap_or(0), usize::try_from(width).unwrap_or(0));
    match numbers(a, vals, k)? {
        Some(v) if rows.checked_mul(cols) == Some(v.len()) => Ok(Some((v, rows, cols))),
        _ => Ok(None),
    }
}

/// The rows of list argument `k`, each a list of numbers of its own length; refused when the argument is no list, an
/// item is not a list, or a row holds anything but numbers. For the names that take a table (Tukey's polish).
pub fn rows(a: &Args, vals: &[RppVal], k: usize) -> Result<Vec<Vec<f64>>, Refusal> {
    let (h, list) = list_at(a, vals, k)?;
    // SAFETY: list_len is Haro's; the list is lent for the call.
    let n = unsafe { (h.list_len)(list) };
    let mut out = Vec::new();
    for i in 1..=n {
        // SAFETY: as above.
        if unsafe { (h.list_tag)(list, i) } != TAG_LIST {
            return Err(a.refuse(format!("argument {k}, item {i}, is no row: a list of lists of numbers is wanted")));
        }
        // SAFETY: as above.
        let row = unsafe { (h.list_list)(list, i) };
        let mut r = Vec::new();
        row_numbers(a, h, row, k, &mut r)?;
        out.push(r);
    }
    Ok(out)
}

/// Builds `items` as a list the host owns; None when the host cannot make one.
///
/// # Safety
/// Called during a native call, with Haro's host table.
unsafe fn build(h: &HostApi, items: &[Item]) -> Option<*mut c_void> {
    // SAFETY: list_new is Haro's; the list holds one reference, passed on to its parent or to `out`.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return None;
    }
    for it in items {
        match it {
            // SAFETY: list_push_num is Haro's, given the list it made.
            Item::Num(x) => unsafe { (h.list_push_num)(list, *x) },
            Item::Text(t) => {
                let len = u32::try_from(t.len()).unwrap_or(u32::MAX);
                // SAFETY: list_push_str copies `len` bytes of the text, held here for the call.
                unsafe { (h.list_push_str)(list, t.as_ptr(), len) };
            }
            Item::List(sub) => {
                // SAFETY: as this function's contract says.
                if let Some(s) = unsafe { build(h, sub) } {
                    // SAFETY: list_push_list moves the inner list's reference into this one; `s` is not touched after.
                    unsafe { (h.list_push_list)(list, s) };
                }
            }
        }
    }
    Some(list)
}

/// Runs a native that may answer a list: `body` reads its arguments (through `Args`, and through `vals` for a list)
/// and answers a value or a list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe fn native(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args, &[RppVal]) -> Result<Reply, Refusal>,
) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    let mut list: Option<Vec<Item>> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| match body(a, vals)? {
            Reply::Value(v) => Ok(v),
            Reply::List(items) => {
                list = Some(items);
                Ok(Answer::Nil)
            }
        })
    };
    if rc == 0
        && let Some(items) = list
        && let Some(h) = host()
    {
        // SAFETY: called during this native call, with Haro's table.
        if let Some(l) = unsafe { build(h, &items) }
            && let Ok(bits) = u64::try_from(l.expose_provenance())
        {
            // SAFETY: `out` is this call's answer slot, as this function's contract says.
            unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
        }
    }
    rc
}
