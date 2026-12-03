//! The four natives of the group written by hand, because each takes or answers a LIST, and stz_seam reads and answers
//! numbers, texts and handles only: the bulk fill (a list in), the bulk read and the two finds (a list out). Each reads
//! its arguments through `stz_seam::call` like a generated native -- the count is checked, the table is a nullable
//! handle, a refusal names the native -- and a list is read or built through the host's own list callbacks, the only
//! way Haro lets an engine see or make one (haro vm/src/native.zig, HostApi: a list argument is borrowed for the call;
//! a pushed list passes its reference to its parent, and the list placed in `out` passes its reference to the VM).
//!
//! When the seam gains list types, these natives become declarations in seam.decl and this file goes.

use crate::table::{self, Cell, Table, count_to_f64};
use std::ffi::{c_int, c_void};
use stz_seam::{Answer, Args, HostApi, Refusal, RppList, RppVal, TAG_INT, TAG_LIST, TAG_NUM, TAG_STR, call, host};
use stz_valuecore::int_to_float;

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

/// A Haro list, borrowed for the call, read through the host's callbacks.
#[derive(Clone, Copy)]
struct ListRef<'h> {
    h: &'h HostApi,
    list: RppList,
}

impl ListRef<'_> {
    fn len(self) -> u32 {
        // SAFETY: list_len is Haro's, given a list it lent for the call.
        unsafe { (self.h.list_len)(self.list) }
    }

    /// The kind of item i (from 1); nothing past the end.
    fn tag(self, i: u32) -> u32 {
        if i == 0 || i > self.len() {
            return stz_seam::TAG_NIL;
        }
        // SAFETY: as in len; i is inside the list.
        unsafe { (self.h.list_tag)(self.list, i) }
    }

    /// Item i when it is a list.
    fn sublist(self, i: u32) -> Option<Self> {
        if self.tag(i) != TAG_LIST {
            return None;
        }
        // SAFETY: as in len; item i is a list, which the parent keeps alive for the call.
        let list = unsafe { (self.h.list_list)(self.list, i) };
        if list.is_null() { None } else { Some(ListRef { h: self.h, list }) }
    }

    /// Item i, a number, as the double Haro gives (an integer past 2^53 is the double nearest it).
    fn num(self, i: u32) -> f64 {
        // SAFETY: as in len; the caller has seen item i is a number.
        unsafe { (self.h.list_num)(self.list, i) }
    }

    /// Item i, a text, copied.
    fn text(self, i: u32) -> Vec<u8> {
        let mut len: u32 = 0;
        // SAFETY: as in len; the caller has seen item i is a text; list_str writes its length to `len`.
        let p = unsafe { (self.h.list_str)(self.list, i, &mut len) };
        let n = usize::try_from(len).unwrap_or(0);
        if p.is_null() || n == 0 {
            return Vec::new();
        }
        // SAFETY: the text's `len` bytes at p, lent by Haro for the call.
        unsafe { std::slice::from_raw_parts(p, n) }.to_vec()
    }
}

/// A list Haro makes, filled by this library and handed to the VM in `out`.
struct ListOut<'h> {
    h: &'h HostApi,
    list: RppList,
}

impl<'h> ListOut<'h> {
    fn new(h: &'h HostApi) -> Option<ListOut<'h>> {
        // SAFETY: list_new is Haro's; the list holds one reference, which a parent or `out` takes over.
        let list = unsafe { (h.list_new)() };
        if list.is_null() { None } else { Some(ListOut { h, list }) }
    }

    fn num(&self, x: f64) {
        // SAFETY: list_push_num is Haro's, given a list it made.
        unsafe { (self.h.list_push_num)(self.list, x) };
    }

    fn text(&self, s: &[u8]) {
        let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
        // SAFETY: list_push_str copies `len` bytes of s (never more than s holds), which this function holds.
        unsafe { (self.h.list_push_str)(self.list, s.as_ptr(), len) };
    }

    /// Moves `inner`'s reference into this list.
    fn list(&self, inner: ListOut) {
        // SAFETY: list_push_list is Haro's; `inner` is consumed and never touched after.
        unsafe { (self.h.list_push_list)(self.list, inner.list) };
    }

    /// Places the list in `out`, which holds a finished answer.
    ///
    /// # Safety
    /// `out` is the answer slot Haro passed to the native, and the call is still running.
    unsafe fn answer(self, out: *mut RppVal) {
        let Ok(bits) = u64::try_from(self.list.expose_provenance()) else {
            return;
        };
        // SAFETY: as this function's contract says.
        unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
    }
}

/// Builds a list with `fill` and places it in `out`; leaves `out` as it is when the host cannot make a list (the Zig
/// bridge then answers nothing too).
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, fill: impl FnOnce(&HostApi, &ListOut)) {
    let Some(h) = host() else {
        return;
    };
    let Some(l) = ListOut::new(h) else {
        return;
    };
    fill(h, &l);
    // SAFETY: as this function's contract says.
    unsafe { l.answer(out) };
}

/// The list argument k holds, borrowed for the call; refused when it is no list.
fn list_arg<'h>(a: &Args, h: &'h HostApi, vals: &[RppVal], k: usize) -> Result<ListRef<'h>, Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Err(a.refuse(format!("argument {k} is no list: the content is a list of [name, cells] lists")));
    }
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    Ok(ListRef { h, list: std::ptr::with_exposed_provenance_mut::<c_void>(addr) })
}

/// What ring_Fill does to a table, read whole before the table changes: the names of the columns it adds, the rows
/// it adds, and each cell (column and row from 0).
struct FillPlan {
    names: Vec<Vec<u8>>,
    nrows: usize,
    cells: Vec<(usize, usize, Cell)>,
}

/// Reads the content [ [name, [cells..]], .. ] as ring_Fill reads it. A pair that is no list, or holds fewer than two
/// items, adds no column; a name that is no text names the column ""; the first pair's cells give the row count; the
/// cells of pair c go to column c - 1. A number is an int when it is a whole number and a float otherwise; a number
/// whose integer part no i64 holds (NaN, infinity, past 2^63) stops the host in Zig and is refused here, before the
/// table changes; an item that is neither a number nor a text leaves its cell null.
fn plan_fill(a: &Args, content: ListRef) -> Result<FillPlan, Refusal> {
    let ncols = content.len();
    let mut plan = FillPlan { names: Vec::new(), nrows: 0, cells: Vec::new() };
    for c in 1..=ncols {
        let Some(pair) = content.sublist(c) else {
            continue;
        };
        if pair.len() < 2 {
            continue;
        }
        plan.names.push(if pair.tag(1) == TAG_STR { pair.text(1) } else { Vec::new() });
        if c == 1
            && let Some(d) = pair.sublist(2)
        {
            plan.nrows = usize::try_from(d.len()).unwrap_or(0);
        }
    }
    for c in 1..=ncols {
        let Some(data) = content.sublist(c).and_then(|pair| pair.sublist(2)) else {
            continue;
        };
        let ci = usize::try_from(c - 1).unwrap_or(0);
        let n = usize::try_from(data.len()).unwrap_or(0).min(plan.nrows);
        for ri in 0..n {
            let i = u32::try_from(ri + 1).unwrap_or(u32::MAX);
            let cell = match data.tag(i) {
                TAG_INT | TAG_NUM => {
                    let num = data.num(i);
                    let iv = stz_seam::exact_i64(num.trunc()).ok_or_else(|| {
                        a.refuse(format!(
                            "argument 2, pair {c}, cell {i}, is the number {num}, whose integer part no 64-bit \
                             integer holds: the table is left as it was"
                        ))
                    })?;
                    if int_to_float(iv) == num { Cell::Int(iv) } else { Cell::Float(num) }
                }
                TAG_STR => Cell::Str(data.text(i)),
                _ => continue,
            };
            plan.cells.push((ci, ri, cell));
        }
    }
    Ok(plan)
}

/// fill(table, content): 1 when the content was read into the table; 0 for the null handle or an empty content.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn fill(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginetablefill", args, argc, out, |a| {
            a.expect(2)?;
            let t = a.nullable::<Table>(1)?;
            let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
            let content = list_arg(a, h, vals, 2)?;
            let Some(t) = t else {
                return Ok(Answer::Int(0));
            };
            if content.len() == 0 {
                return Ok(Answer::Int(0));
            }
            let plan = plan_fill(a, content)?;
            table::fill_from(t, &plan.names, plan.nrows, plan.cells);
            Ok(Answer::Int(1))
        })
    }
}

/// content(table): [ [name, [cells..]], .. ] -- an int or a float cell as a number (an int as the double nearest it,
/// as the Zig bridge pushes it), a text as itself, a null cell as "". An empty list for the null handle.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn content(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut cols: Vec<(Vec<u8>, Vec<Cell>)> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginetablecontent", args, argc, out, |a| {
            a.expect(1)?;
            if let Some(t) = a.nullable::<Table>(1)? {
                cols = table::content(t);
            }
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe {
            answer_list(out, |h, outer| {
                for (name, cells) in &cols {
                    let Some(pair) = ListOut::new(h) else {
                        continue;
                    };
                    pair.text(name);
                    let Some(data) = ListOut::new(h) else {
                        outer.list(pair);
                        continue;
                    };
                    for cell in cells {
                        match cell {
                            Cell::Int(n) => data.num(int_to_float(*n)),
                            Cell::Float(f) => data.num(*f),
                            Cell::Str(s) => data.text(s),
                            Cell::Null => data.text(b""),
                        }
                    }
                    pair.list(data);
                    outer.list(pair);
                }
            });
        }
    }
    rc
}

/// findcellstringcs(table, text, case_sensitive): every [column, row], counted from 1, whose cell is the text.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn find_cell_string_cs(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut found: Vec<(usize, usize)> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginetablefindcellstringcs", args, argc, out, |a| {
            a.expect(3)?;
            let t = a.nullable::<Table>(1)?;
            let needle = a.bytes(2)?;
            let cs = a.i32(3)?;
            if let Some(t) = t {
                found = table::find_cells(t, needle, cs != 0);
            }
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe {
            answer_list(out, |h, outer| {
                for &(ci, ri) in &found {
                    let Some(pair) = ListOut::new(h) else {
                        continue;
                    };
                    pair.num(count_to_f64(ci + 1));
                    pair.num(count_to_f64(ri + 1));
                    outer.list(pair);
                }
            });
        }
    }
    rc
}

/// findincolstringcs(table, column, text, case_sensitive): every row, counted from 1, whose cell in the column (from 0)
/// is the text.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn find_in_col_string_cs(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut rows: Vec<usize> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginetablefindincolstringcs", args, argc, out, |a| {
            a.expect(4)?;
            let t = a.nullable::<Table>(1)?;
            let col = a.i64(2)?;
            let needle = a.bytes(3)?;
            let cs = a.i32(4)?;
            if let Some(t) = t {
                rows = table::find_in_col(t, col, needle, cs != 0);
            }
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe {
            answer_list(out, |_, outer| {
                for &ri in &rows {
                    outer.num(count_to_f64(ri + 1));
                }
            });
        }
    }
    rc
}
