//! The fifteen natives of the group, all written by hand: the direct family reads a Haro list and seven of the names
//! answer one, and stz_seam reads and answers numbers, texts and handles only; the handle family answers NOTHING on the
//! null handle 0 (the bridge returns before it answers), which no generated answer form writes. Each reads its
//! arguments through `stz_seam::call` like a generated native -- the count is checked, numbers and texts read through
//! the input rule, a refusal names the native -- and reads or builds a list through the host's own callbacks, the only
//! way Haro lets an engine see or make one (haro vm/src/native.zig, HostApi; a list argument is BORROWED for the call,
//! `list_push_list` transfers the inner list's reference into its parent, and the list placed in `out` transfers its
//! reference to the VM).
//!
//! Differences from the Zig bridge, each a divergence in the batch's report:
//!
//! * a list item that is itself a list is answered as that list; the Zig bridge writes the text <list> in its place;
//! * a list item of a whole number outside i64 (10^100) is read as a float; the bridge converts every number with
//!   `@intFromFloat` to i64 first, which stops the host;
//! * the handle family reads the lists stz_list makes, stz_listcore's one list type (YIELDER-LISTHANDLE-01), and a
//!   handle of another kind or a stale one is refused, where the Zig casts it unchecked or reads it as null; a list
//!   list.zig keeps dense (marshalled, not yet boxed) is read whole, where yielder.zig reads its empty boxed items.

use crate::yielder::{self, FILTERS, List, REDUCTIONS, TRANSFORMS, Value};
use std::ffi::{c_int, c_void};
use stz_seam::{Answer, Args, HostApi, LIST_DEPTH, Refusal, RppList, RppVal, TAG_INT, TAG_LIST, TAG_NUM, TAG_STR, call, host};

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

/// The values of a Haro list: a number is an integer when whole and inside i64, a float otherwise; a text a string;
/// a list a nested list; an item of any other kind is skipped, as the bridge skips it.
///
/// `level` is the list's own, the argument being level 1. A list deeper than `LIST_DEPTH` is refused, as `Args::list_any`
/// refuses it: this function calls itself once a level, and a list a JSON text made 100,000 deep ran out of the stack,
/// which ends the program and which no `try` catches (SECURITY-DEEPLIST-01).
///
/// # Safety
/// `list` is a list Haro lent for the call.
unsafe fn read_list(h: &HostApi, list: RppList, level: usize) -> Result<Vec<Value>, String> {
    if level > LIST_DEPTH {
        return Err(format!("is a list nested deeper than {LIST_DEPTH} levels, the deepest read"));
    }
    // SAFETY: list_len is Haro's, given a list it lent.
    let n = unsafe { (h.list_len)(list) };
    let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
    for i in 1..=n {
        // SAFETY: as above; i is 1-based and inside the list.
        let tag = unsafe { (h.list_tag)(list, i) };
        match tag {
            TAG_INT | TAG_NUM => {
                // SAFETY: as above.
                let num = unsafe { (h.list_num)(list, i) };
                out.push(yielder::number_value(num));
            }
            TAG_STR => {
                let mut len: u32 = 0;
                // SAFETY: as above; list_str answers the text's bytes and writes their count into len.
                let p = unsafe { (h.list_str)(list, i, &mut len) };
                let n = usize::try_from(len).unwrap_or(0);
                if p.is_null() || n == 0 {
                    out.push(Value::Str(Vec::new()));
                } else {
                    // SAFETY: the text is `n` bytes at `p`, lent for the call.
                    out.push(Value::Str(unsafe { std::slice::from_raw_parts(p, n) }.to_vec()));
                }
            }
            TAG_LIST => {
                // SAFETY: as above; the inner list is lent with its parent.
                let sub = unsafe { (h.list_list)(list, i) };
                if !sub.is_null() {
                    // SAFETY: as this function's contract says.
                    out.push(Value::List(unsafe { read_list(h, sub, level + 1) }?));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Argument `k` as a list of values, or None when it is not a list (the bridge's `islist` check).
fn list_arg(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<Vec<Value>>, Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Ok(None);
    }
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    let list = std::ptr::with_exposed_provenance_mut::<c_void>(addr);
    // SAFETY: a list argument is lent by Haro for the call.
    unsafe { read_list(h, list, 1) }.map(Some).map_err(|why| a.refuse(format!("argument {k} {why}")))
}

/// Argument `k`, an operation number: an unsigned 8-bit integer, as the bridge reads it, below `count`.
fn op_arg(a: &Args, k: usize, count: u8, what: &str) -> Result<u8, Refusal> {
    let x = a.u16(k)?;
    let b = u8::try_from(x)
        .map_err(|_| a.refuse(format!("argument {k} is {x}, outside the range of an unsigned 8-bit integer")))?;
    if b >= count {
        return Err(a.refuse(format!("argument {k} is {b}, and there is no {what} {b}: they are 0 to {}", count - 1)));
    }
    Ok(b)
}

/// Pushes one value onto a list being built.
///
/// # Safety
/// `list` is a list the host made for this answer, and the call is still running.
unsafe fn push_value(h: &HostApi, list: RppList, v: &Value) {
    match v {
        // SAFETY (each arm): the push functions are Haro's, given a list it made; texts and numbers are copied.
        Value::Null => unsafe { (h.list_push_str)(list, b"".as_ptr(), 0) },
        Value::Bool(b) => unsafe { (h.list_push_num)(list, if *b { 1.0 } else { 0.0 }) },
        Value::Int(x) => unsafe { (h.list_push_num)(list, yielder::int_to_f64(*x)) },
        Value::Float(f) => unsafe { (h.list_push_num)(list, *f) },
        Value::Str(s) => {
            // a text the list answers came from Haro, which holds none longer than a u32 counts; a longer one is refused by
            // the seam (a panic is a refusal), never cut
            let len = stz_seam::text_len(s.len()).unwrap_or_else(|why| panic!("{why}"));
            unsafe { (h.list_push_str)(list, s.as_ptr(), len) }
        }
        Value::List(items) => {
            // SAFETY: list_new is Haro's; list_push_list transfers the new list's one reference into its parent.
            let sub = unsafe { (h.list_new)() };
            if sub.is_null() {
                return;
            }
            for item in items {
                // SAFETY: as this function's contract says, for the new list.
                unsafe { push_value(h, sub, item) };
            }
            unsafe { (h.list_push_list)(list, sub) };
        }
    }
}

/// Writes a list of these values into `out`, which holds a finished answer; leaves it as it is when the host cannot
/// make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, items: &[Value]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for item in items {
        // SAFETY: as this function's contract says, for the list just made.
        unsafe { push_value(h, list, item) };
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// A direct native that answers a list: `run` reads the arguments and answers the values.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn list_native(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    run: impl FnOnce(&Args, &[RppVal]) -> Result<Vec<Value>, Refusal>,
) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    let mut items: Vec<Value> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = run(a, vals)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_list(out, &items) };
    }
    rc
}

/// A native that answers a number or a text.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn scalar_native(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    run: impl FnOnce(&Args, &[RppVal]) -> Result<Answer, Refusal>,
) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe { call(name, args, argc, out, |a| run(a, vals)) }
}

// ---- the handle family ------------------------------------------------------------------------------------------------

/// map(list handle, transform): a new list's handle; nothing for the null handle 0.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn map(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyieldermap", args, argc, out, |a, _| {
            a.expect(2)?;
            let Some(l) = a.nullable::<List>(1)? else { return Ok(Answer::Nil) };
            let op = op_arg(a, 2, TRANSFORMS, "transform")?;
            stz_seam::store(yielder::list_of(&yielder::map(&yielder::values_of(l), op)), a)
        })
    }
}

/// filter(list handle, filter).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn filter(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyielderfilter", args, argc, out, |a, _| {
            a.expect(2)?;
            let Some(l) = a.nullable::<List>(1)? else { return Ok(Answer::Nil) };
            let op = op_arg(a, 2, FILTERS, "filter")?;
            stz_seam::store(yielder::list_of(&yielder::filter(&yielder::values_of(l), op)), a)
        })
    }
}

/// reduce(list handle, reduction): a number.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn reduce(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyielderreduce", args, argc, out, |a, _| {
            a.expect(2)?;
            let Some(l) = a.nullable::<List>(1)? else { return Ok(Answer::Nil) };
            let op = op_arg(a, 2, REDUCTIONS, "reduction")?;
            Ok(Answer::Num(yielder::reduce(&yielder::values_of(l), op)))
        })
    }
}

/// reduce_concat(list handle, separator): a text.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn reduce_concat(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyielderreduceconcat", args, argc, out, |a, _| {
            a.expect(2)?;
            let Some(l) = a.nullable::<List>(1)? else { return Ok(Answer::Nil) };
            let sep = a.bytes(2)?;
            Ok(Answer::Text(yielder::reduce_concat(&yielder::values_of(l), sep)))
        })
    }
}

/// filter_map(list handle, filter, transform).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn filter_map(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyielderfiltermap", args, argc, out, |a, _| {
            a.expect(3)?;
            let Some(l) = a.nullable::<List>(1)? else { return Ok(Answer::Nil) };
            let fop = op_arg(a, 2, FILTERS, "filter")?;
            let top = op_arg(a, 3, TRANSFORMS, "transform")?;
            stz_seam::store(yielder::list_of(&yielder::filter_map(&yielder::values_of(l), fop, top)), a)
        })
    }
}

/// count_where(list handle, filter): a count.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn count_where(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyieldercountwhere", args, argc, out, |a, _| {
            a.expect(2)?;
            let Some(l) = a.nullable::<List>(1)? else { return Ok(Answer::Nil) };
            let op = op_arg(a, 2, FILTERS, "filter")?;
            Ok(Answer::Int(i64::from(yielder::count_where(&yielder::values_of(l), op))))
        })
    }
}

/// free(list handle): releases it; nothing is answered.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn free(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyielderfree", args, argc, out, |a, _| {
            a.expect(1)?;
            drop(a.release::<List>(1)?);
            Ok(Answer::Nil)
        })
    }
}

/// map_indexed(list handle, transform): pairs [index from 1, value].
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn map_indexed(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyieldermapindexed", args, argc, out, |a, _| {
            a.expect(2)?;
            let Some(l) = a.nullable::<List>(1)? else { return Ok(Answer::Nil) };
            let op = op_arg(a, 2, TRANSFORMS, "transform")?;
            stz_seam::store(yielder::list_of(&yielder::map_indexed(&yielder::values_of(l), op)), a)
        })
    }
}

// ---- the direct family: a Haro list in -------------------------------------------------------------------------------

/// map_direct(list, transform): a list; an empty list when the first argument is not a list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn map_direct(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzengineyieldermapdirect", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(items) = list_arg(a, vals, 1)? else { return Ok(Vec::new()) };
            let op = op_arg(a, 2, TRANSFORMS, "transform")?;
            Ok(yielder::map(&items, op))
        })
    }
}

/// map_indexed_direct(list, transform): a list of pairs [index from 1, value].
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn map_indexed_direct(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzengineyieldermapindexeddirect", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(items) = list_arg(a, vals, 1)? else { return Ok(Vec::new()) };
            let op = op_arg(a, 2, TRANSFORMS, "transform")?;
            Ok(yielder::map_indexed(&items, op))
        })
    }
}

/// filter_direct(list, filter).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn filter_direct(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzengineyielderfilterdirect", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(items) = list_arg(a, vals, 1)? else { return Ok(Vec::new()) };
            let op = op_arg(a, 2, FILTERS, "filter")?;
            Ok(yielder::filter(&items, op))
        })
    }
}

/// filter_map_direct(list, filter, transform).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn filter_map_direct(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzengineyielderfiltermapdirect", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(items) = list_arg(a, vals, 1)? else { return Ok(Vec::new()) };
            let fop = op_arg(a, 2, FILTERS, "filter")?;
            let top = op_arg(a, 3, TRANSFORMS, "transform")?;
            Ok(yielder::filter_map(&items, fop, top))
        })
    }
}

/// reduce_direct(list, reduction): a number; 0 when the first argument is not a list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn reduce_direct(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyielderreducedirect", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(items) = list_arg(a, vals, 1)? else { return Ok(Answer::Num(0.0)) };
            let op = op_arg(a, 2, REDUCTIONS, "reduction")?;
            Ok(Answer::Num(yielder::reduce(&items, op)))
        })
    }
}

/// count_where_direct(list, filter): a count; 0 when the first argument is not a list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn count_where_direct(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyieldercountwheredirect", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(items) = list_arg(a, vals, 1)? else { return Ok(Answer::Int(0)) };
            let op = op_arg(a, 2, FILTERS, "filter")?;
            Ok(Answer::Int(i64::from(yielder::count_where(&items, op))))
        })
    }
}

/// reduce_concat_direct(list, separator): a text; an empty text when the first argument is not a list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn reduce_concat_direct(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        scalar_native("stzengineyielderreduceconcatdirect", args, argc, out, |a, vals| {
            a.expect(2)?;
            let Some(items) = list_arg(a, vals, 1)? else { return Ok(Answer::Text(Vec::new())) };
            let sep = a.bytes(2)?;
            Ok(Answer::Text(yielder::reduce_concat(&items, sep)))
        })
    }
}
