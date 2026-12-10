//! Part A's six names that take or answer a LIST, written by hand until the seam reads and answers lists
//! (SEAM-LIST-01): each reads its arguments through `stz_seam::call` like a generated native -- the count is checked,
//! a refusal names the native, a panic is a refusal -- and reads a list, or builds its answer, through the host's own
//! list callbacks (haro vm/src/native.zig, HostApi: a list argument is lent for the call; a pushed list passes its
//! reference to its parent; the list placed in `out` passes its reference to the VM).
//!
//! Each follows its bridge function in ring_bridge_gpu.zig at stzlib 9f08c4dec, status for status: an argument
//! that should be a list and is not answers BAD_ARG (3), as the bridge's `R.gl(...) orelse` does, and so do an empty
//! list, a ragged row and a list of buffer ids longer than 8. Where the bridge reads an item with
//! `ring_item_getnumber`, which makes 0 of a text or a list, an item that is no number is REFUSED here; where it cuts
//! an item with @intFromFloat, the item is cut toward zero the same way, and refused where @intFromFloat stops the
//! host (NaN, an infinity, past the type).
//!
//! The list readers and the list answer below (`raw`, `Lent`, `list_arg`, `ids_arg`, `numbers_call`,
//! `answer_numbers`, `status`, `kind`) are the crate's, for the hand natives of the later parts until SEAM-LIST-01
//! lands; a part uses them and does not edit this file.

use crate::gpu;
use std::ffi::{c_int, c_void};
use stz_gpucore::num::{cut_i64, cut_u32, f32_of};
use stz_seam::{Answer, Args, Refusal, RppList, RppVal, TAG_INT, TAG_LIST, TAG_NIL, TAG_NUM, TAG_STR, call, host};

pub(crate) fn kind(tag: u32) -> &'static str {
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
pub(crate) unsafe fn raw<'a>(args: *const RppVal, argc: u32) -> &'a [RppVal] {
    let n = usize::try_from(argc).unwrap_or(0);
    if n == 0 || args.is_null() {
        return &[];
    }
    // SAFETY: as this function's contract says.
    unsafe { std::slice::from_raw_parts(args, n) }
}

/// A list lent for the call, read through the host.
#[derive(Clone, Copy)]
pub(crate) struct Lent {
    list: RppList,
}

impl Lent {
    pub(crate) fn len(self) -> u32 {
        // SAFETY: list_len is Haro's; the list is lent for the call (native.zig: a list argument is BORROWED).
        host().map_or(0, |h| unsafe { (h.list_len)(self.list) })
    }

    /// The tag of item i (1-based).
    pub(crate) fn tag(self, i: u32) -> u32 {
        // SAFETY: as in len; an index outside the list answers nil.
        host().map_or(TAG_NIL, |h| unsafe { (h.list_tag)(self.list, i) })
    }

    /// Item i, which must be a number.
    pub(crate) fn number(self, a: &Args, i: u32, place: &dyn Fn(u32) -> String) -> Result<f64, Refusal> {
        let tag = self.tag(i);
        if tag != TAG_INT && tag != TAG_NUM {
            return Err(a.refuse(format!("{} is {} where a number is wanted", place(i), kind(tag))));
        }
        // SAFETY: as in len; item i is a number.
        Ok(host().map_or(0.0, |h| unsafe { (h.list_num)(self.list, i) }))
    }

    /// Item i as a list, when it is one.
    pub(crate) fn sublist(self, i: u32) -> Option<Lent> {
        if self.tag(i) != TAG_LIST {
            return None;
        }
        // SAFETY: as in len; item i is a list, lent for the call as its parent is.
        let l = host().map(|h| unsafe { (h.list_list)(self.list, i) })?;
        if l.is_null() { None } else { Some(Lent { list: l }) }
    }
}

/// Argument k (1-based) as a list, or None when it is no list.
pub(crate) fn list_arg(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<Lent>, Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Ok(None);
    }
    if host().is_none() {
        return Err(a.refuse(String::from("no host: rpp_init has not run")));
    }
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    Ok(Some(Lent { list: std::ptr::with_exposed_provenance_mut::<c_void>(addr) }))
}

/// Writes a list of numbers into `out`, which holds a finished answer; leaves `out` as it is when the host cannot
/// make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
pub(crate) unsafe fn answer_numbers(out: *mut RppVal, items: &[f64]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for &x in items {
        // SAFETY: list_push_num is Haro's, given a list it made during this call.
        unsafe { (h.list_push_num)(list, x) };
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// Runs a native whose answer is a list of numbers.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub(crate) unsafe fn numbers_call(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args) -> Result<Vec<f64>, Refusal>,
) -> c_int {
    let mut items: Option<Vec<f64>> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = Some(body(a)?);
            Ok(Answer::Nil)
        })
    };
    if rc == 0
        && let Some(v) = items
    {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_numbers(out, &v) };
    }
    rc
}

/// The ids of list argument k: BAD_ARG unless it is a list of 1 to 8 items; each item a number, cut toward zero.
pub(crate) fn ids_arg(a: &Args, vals: &[RppVal], k: usize) -> Result<Result<Vec<i64>, i32>, Refusal> {
    let Some(l) = list_arg(a, vals, k)? else {
        return Ok(Err(gpu::BAD_ARG));
    };
    let n = l.len();
    if n == 0 || n > 8 {
        return Ok(Err(gpu::BAD_ARG));
    }
    let place = |i: u32| format!("argument {k}, item {i},");
    let mut ids = Vec::with_capacity(8);
    for i in 1..=n {
        let x = l.number(a, i, &place)?;
        ids.push(cut_i64(x, &place(i)).map_err(|e| a.refuse(e))?);
    }
    Ok(Ok(ids))
}

pub(crate) fn status(st: i32) -> Answer {
    Answer::Int(i64::from(st))
}

/// stzenginegpubufferuploadlist(id, aNumbers): the numbers as f32s (the nearest f32 of each, as @floatCast makes it)
/// into the buffer; a status. A list whose first item is a list is a list of equal ROWS, walked row-major (the
/// bridge's flattening doorway): a row that is no list, an empty first row or a row of another length is BAD_ARG.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn buffer_upload_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpubufferuploadlist", args, argc, out, |a| {
            a.expect(2)?;
            let id = a.i64(1)?;
            let Some(l) = list_arg(a, vals, 2)? else {
                return Ok(status(gpu::BAD_ARG));
            };
            let n = l.len();
            if n == 0 {
                return Ok(status(gpu::BAD_ARG));
            }
            let mut data: Vec<u8> = Vec::new();
            if let Some(first) = l.sublist(1) {
                let d = first.len();
                if d == 0 {
                    return Ok(status(gpu::BAD_ARG));
                }
                for i in 1..=n {
                    let Some(row) = l.sublist(i) else {
                        return Ok(status(gpu::BAD_ARG));
                    };
                    if row.len() != d {
                        return Ok(status(gpu::BAD_ARG));
                    }
                    let place = |j: u32| format!("argument 2, row {i}, item {j},");
                    for j in 1..=d {
                        data.extend_from_slice(&f32_of(row.number(a, j, &place)?).to_le_bytes());
                    }
                }
            } else {
                let place = |i: u32| format!("argument 2, item {i},");
                for i in 1..=n {
                    data.extend_from_slice(&f32_of(l.number(a, i, &place)?).to_le_bytes());
                }
            }
            Ok(status(gpu::stz_gpu_buffer_write(id, &data)))
        })
    }
}

/// stzenginegpubufferuploadlistu32(id, aNumbers): the numbers as little-endian u32s (index data), each cut toward
/// zero; a status.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn buffer_upload_list_u32(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpubufferuploadlistu32", args, argc, out, |a| {
            a.expect(2)?;
            let id = a.i64(1)?;
            let Some(l) = list_arg(a, vals, 2)? else {
                return Ok(status(gpu::BAD_ARG));
            };
            let n = l.len();
            if n == 0 {
                return Ok(status(gpu::BAD_ARG));
            }
            let place = |i: u32| format!("argument 2, item {i},");
            let mut data: Vec<u8> = Vec::new();
            for i in 1..=n {
                let x = l.number(a, i, &place)?;
                data.extend_from_slice(&cut_u32(x, &place(i)).map_err(|e| a.refuse(e))?.to_le_bytes());
            }
            Ok(status(gpu::stz_gpu_buffer_write(id, &data)))
        })
    }
}

/// stzenginegpubufferdownloadlist(id, nCount): nCount f32s read back as numbers; the empty list on any failure (no
/// device, a stale id, more bytes than the buffer holds) and for a count of 0.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn buffer_download_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        numbers_call("stzenginegpubufferdownloadlist", args, argc, out, |a| {
            a.expect(2)?;
            let id = a.i64(1)?;
            let n = a.usize(2)?;
            Ok(read_words(id, n).iter().map(|w| f64::from(f32::from_le_bytes(*w))).collect())
        })
    }
}

/// stzenginegpubufferdownloadi32list(id, nCount): nCount i32s read back as numbers (an atomic output's counters); the
/// empty list on any failure and for a count of 0.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn buffer_download_i32_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        numbers_call("stzenginegpubufferdownloadi32list", args, argc, out, |a| {
            a.expect(2)?;
            let id = a.i64(1)?;
            let n = a.usize(2)?;
            Ok(read_words(id, n).iter().map(|w| f64::from(i32::from_le_bytes(*w))).collect())
        })
    }
}

/// n 4-byte words of the buffer, or none (a count of 0, a count whose bytes overflow, any status but OK).
fn read_words(id: i64, n: usize) -> Vec<[u8; 4]> {
    if n == 0 {
        return Vec::new();
    }
    let Some(nbytes) = n.checked_mul(4) else {
        return Vec::new();
    };
    let (st, bytes) = gpu::stz_gpu_buffer_read(id, nbytes);
    if st != gpu::OK {
        return Vec::new();
    }
    bytes.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect()
}

/// stzenginegpudispatch(nKernel, aBufferIds, wx, wy): the kernel over the buffers, bound at 1.. in order, with (wx, wy)
/// workgroups; a status. The ids: a list of 1 to 8, else BAD_ARG.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn dispatch(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpudispatch", args, argc, out, |a| {
            a.expect(4)?;
            let kernel = a.i64(1)?;
            let ids = match ids_arg(a, vals, 2)? {
                Ok(ids) => ids,
                Err(st) => return Ok(status(st)),
            };
            let (wx, wy) = (a.f64(3)?, a.f64(4)?);
            gpu::stz_gpu_dispatch(kernel, &ids, wx, wy).map(status).map_err(|e| a.refuse(e))
        })
    }
}

/// stzenginegpudispatchparams(nKernel, nElems, aScalars, aBufferIds, wx): the generated kernels' dispatch -- the
/// params uniform packed as u32 nElems, u32 0, then the scalars as f32s in order (at most 14; an argument that is no
/// list carries none), the buffers bound from 2; one row of workgroups. A status.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn dispatch_params(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegpudispatchparams", args, argc, out, |a| {
            a.expect(5)?;
            let kernel = a.i64(1)?;
            let nelems = a.u32(2)?;
            let mut blob = [0u8; gpu::PARAMS_BYTES];
            blob[0..4].copy_from_slice(&nelems.to_le_bytes());
            let mut blen: usize = 8;
            if let Some(l) = list_arg(a, vals, 3)? {
                let ns = l.len();
                if ns > 14 {
                    return Ok(status(gpu::BAD_ARG));
                }
                let place = |i: u32| format!("argument 3, item {i},");
                for i in 1..=ns {
                    let at = 8 + 4 * usize::try_from(i - 1).unwrap_or(0);
                    blob[at..at + 4].copy_from_slice(&f32_of(l.number(a, i, &place)?).to_bits().to_le_bytes());
                }
                blen = 8 + 4 * usize::try_from(ns).unwrap_or(0);
            }
            let ids = match ids_arg(a, vals, 4)? {
                Ok(ids) => ids,
                Err(st) => return Ok(status(st)),
            };
            let wx = a.f64(5)?;
            gpu::stz_gpu_dispatch_params(kernel, &blob[..blen], &ids, wx, 1.0).map(status).map_err(|e| a.refuse(e))
        })
    }
}
