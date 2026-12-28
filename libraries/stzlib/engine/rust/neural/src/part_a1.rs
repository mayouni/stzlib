//! NEURAL-SPLIT-01 part A1: the ggml foundation and the GGUF export, ported from neural.zig (the smoke tests and the
//! version), gguf_export.zig (the writer and the inspection) and ring_bridge_neural.zig (their bridges) at stzlib
//! 9f08c4dec, over the shared crate stz_ggml (its `llamafile` build, the one the Zig neural library links).
//!
//! The smoke tests run ggml itself: a tensor written and read back through a context (`stzengineneuralsmoke`), and a
//! two-tensor add planned and computed (`stzengineneuralcomputesmoke`); each answers 1 when ggml gives the value.
//!
//! THE EXPORT. One session at a time, begin -> add a tensor (any number of times) -> write. `ggufbegin(arch, name)`
//! ends any session and opens one, with general.architecture and general.name set; `ggufaddtensor(name, rows, cols,
//! data)` adds an f32 tensor, 1-D of `cols` when rows is 1, else 2-D (ne0 = cols, ne1 = rows), from data given as rows
//! (rows lists of cols numbers) or flat (rows * cols numbers; items past them are not read), each number narrowed to
//! f32 (nearest); `ggufwrite(path)` writes the file and ends the session, and a file this process wrote is trusted in
//! this process (model_digest::trust_written). Each answers 1, or 0 when it did nothing: no session, a dimension below
//! 1, data not of that shape, a name already added, a file that could not be written.
//!
//! THE INSPECTION. `ggufinspect(path)` verifies the file's digest first (model_digest: -1 unreadable, -2 a digest that
//! differs from the one recorded, -3 none recorded), then reads its metadata: the tensor count, or -1 when ggml cannot
//! read it; `ggufinspectarch()` answers general.architecture of the last file inspected, "" when it had none (or none
//! that is a text), and keeps it while an inspection fails.
//!
//! Differences from the Zig column, each by rule (no host stop, no text cut, a value a parameter cannot hold refused):
//! * the Zig holds every tensor of a session in ONE 64 MB ggml pool it allocates at begin, and a tensor that does not
//!   fit what is left asserts inside ggml and stops the host; here each tensor has its own pool, allocated fallibly,
//!   so a session has no size limit but memory, and no memory answers 0 (ggml_mem.rs);
//! * a name already added stops the host in the Zig (ggml's gguf_add_tensor aborts on a duplicate): here it answers 0;
//! * a negative dimension, and rows * cols past i32, stop the Zig host (@intCast, an overflow): here they answer 0;
//! * a tensor name of 64 bytes or more is cut to 63 by ggml_set_name in the Zig, and a name, an architecture or a
//!   model name holding a zero byte is cut there (C strings): here each is refused, naming the argument;
//! * a path holding a zero byte names another file in the Zig (cut there): here nothing is written (0), and an
//!   inspection of it is unreadable (-1, model_digest);
//! * the architecture is answered whole; the Zig keeps 127 bytes of it;
//! * data that is not a list, and an item that is not a number (or a row that is not a list), are refused naming the
//!   argument and the item; the Zig answers 0 for some of them and reads others as numbers;
//! * the compute smoke test's work buffer is allocated to the plan's size; the Zig's is a fixed 1 MB on the stack.

use crate::ggml_mem::Pool;
use crate::gguf_read::GgufFile;
use crate::model_digest;
use std::ffi::{CStr, CString};
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_ggml::ffi as g;
use stz_seam::Item;

/// f64 to f32, nearest, as Zig's @floatCast (a float has no narrowing conversion but this one).
#[allow(clippy::cast_possible_truncation)]
fn narrow(v: f64) -> f32 {
    v as f32
}

/// An integer item as a double: exact, since the seam reads an integer item only below 2^53 in magnitude.
#[allow(clippy::cast_precision_loss)]
fn int_double(x: i64) -> f64 {
    x as f64
}

// ---- the smoke tests and the version ------------------------------------------------------------------------------------

/// stzengineneuralsmoke() -> 1 when a context, a 3-element f32 tensor and its data buffer work: 3.5 + -1.25 written
/// and read back as 2.25 (neural_ggml_smoke, a 64 KB context), else 0
pub fn neural_smoke() -> i32 {
    let Some(pool) = Pool::new(64 * 1024) else { return 0 };
    // SAFETY: the pool's live context; a 3-element f32 tensor fits 64 KB.
    let t = unsafe { g::ggml_new_tensor_1d(pool.ctx(), g::GGML_TYPE_F32, 3) };
    if t.is_null() {
        return 0;
    }
    // SAFETY: t's data is 3 contiguous f32 in the pool, nothing else refers to it.
    let d = unsafe { std::slice::from_raw_parts_mut((*t).data.cast::<f32>(), 3) };
    d[0] = 3.5;
    d[1] = -1.25;
    d[2] = d[0] + d[1];
    i32::from(d[2] > 2.24 && d[2] < 2.26)
}

/// stzengineneuralcomputesmoke() -> 1 when ggml plans and computes [1, 2, 3] + [10, 20, 30] on one thread and the
/// first element is 11 (between 10.9 and 11.1, neural_ggml_compute_smoke, a 16 MB context), else 0
pub fn neural_compute_smoke() -> i32 {
    let Some(pool) = Pool::new(16 * 1024 * 1024) else { return 0 };
    let ctx = pool.ctx();
    // SAFETY: the pool's live context; two 3-element tensors, their sum and its graph fit 16 MB.
    let (a, b) = unsafe { (g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_F32, 3), g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_F32, 3)) };
    if a.is_null() || b.is_null() {
        return 0;
    }
    // SAFETY: a's and b's data are 3 contiguous f32 each, in the pool.
    unsafe {
        std::slice::from_raw_parts_mut((*a).data.cast::<f32>(), 3).copy_from_slice(&[1.0, 2.0, 3.0]);
        std::slice::from_raw_parts_mut((*b).data.cast::<f32>(), 3).copy_from_slice(&[10.0, 20.0, 30.0]);
    }
    // SAFETY: tensors of the live context.
    let c = unsafe { g::ggml_add(ctx, a, b) };
    if c.is_null() {
        return 0;
    }
    // SAFETY: as above.
    let graph = unsafe { g::ggml_new_graph(ctx) };
    if graph.is_null() {
        return 0;
    }
    // SAFETY: the graph and the tensor of the live context; one thread, no thread pool, as the Zig asks.
    let mut plan = unsafe {
        g::ggml_build_forward_expand(graph, c);
        g::ggml_graph_plan(graph, 1, std::ptr::null_mut())
    };
    let Some(mut work) = crate::ggml_mem::zeroed::<u8>(plan.work_size) else {
        return 0;
    };
    if plan.work_size > 0 {
        plan.work_data = work.as_mut_ptr();
    }
    // SAFETY: the plan's work buffer, when it asks for one, is `work`, alive until the call returns.
    unsafe { g::ggml_graph_compute(graph, &raw mut plan) };
    // SAFETY: c is a 3-element f32 tensor computed in the pool.
    let c0 = unsafe { *(*c).data.cast::<f32>() };
    i32::from(c0 > 10.9 && c0 < 11.1)
}

/// stzengineneuralversion() -> the version the vendored ggml was built with ("0.0.0-stz", build.zig's GGML_VERSION)
pub fn neural_version() -> String {
    // SAFETY: ggml_version answers a static C string.
    unsafe { CStr::from_ptr(g::ggml_version()) }.to_string_lossy().into_owned()
}

/// stzengineneuralcpulevel() -> the level of the arithmetic that computes this process's graphs on the processor: "v3" or
/// "v2", in the spelling STZ_NEURAL_CPU takes. The two round differently, so a record that names a model, a prompt and
/// this can be answered again elsewhere (SUBSTRATE-CPULEVEL-RECORD-01). Asking settles the level, as a first graph does.
pub fn neural_cpu_level() -> String {
    stz_ggml::level::name().to_owned()
}

// ---- the export ---------------------------------------------------------------------------------------------------------

/// The open export: the gguf context (by address) and one pool per tensor added, which hold the tensors' data until
/// the write. Dropped, it frees the context first, then the pools.
struct Session {
    gguf: usize,
    tensors: Vec<Pool>,
}

impl Session {
    fn gguf(&self) -> *mut g::GgufContext {
        std::ptr::with_exposed_provenance_mut(self.gguf)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the context gguf_init_empty made at begin, freed once; it holds copies of the tensors' headers and
        // never frees their data, which the pools hold.
        unsafe { g::gguf_free(self.gguf()) };
    }
}

/// gguf_export.zig's file-level `var`s: the session, and the architecture of the last file inspected.
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static ARCH: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn session() -> MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

fn arch() -> MutexGuard<'static, Vec<u8>> {
    ARCH.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Argument `k`, a text ggml reads as a C string: refused when it holds a zero byte, where ggml would cut it.
fn c_text(bytes: &[u8], k: usize) -> Result<CString, String> {
    CString::new(bytes).map_err(|e| {
        format!(
            "argument {k} holds a zero byte (byte {}), where ggml would cut the text, so it is not taken",
            e.nul_position() + 1
        )
    })
}

/// stzengineneuralggufbegin(cArch, cName) -> 1: any session ended, a new one opened with general.architecture and
/// general.name set; 0 when ggml cannot make its context
pub fn gguf_begin(arch_name: &[u8], model_name: &[u8]) -> Result<i32, String> {
    let arch_c = c_text(arch_name, 1)?;
    let name_c = c_text(model_name, 2)?;
    let mut s = session();
    *s = None;
    // SAFETY: gguf_init_empty makes a context or answers null.
    let gg = unsafe { g::gguf_init_empty() };
    if gg.is_null() {
        return Ok(0);
    }
    // SAFETY: gg is live; keys and values are C strings, copied by ggml.
    unsafe {
        g::gguf_set_val_str(gg, c"general.architecture".as_ptr(), arch_c.as_ptr());
        g::gguf_set_val_str(gg, c"general.name".as_ptr(), name_c.as_ptr());
    }
    *s = Some(Session { gguf: gg.expose_provenance(), tensors: Vec::new() });
    Ok(1)
}

/// What an item is, for a refusal.
fn kind(item: &Item) -> &'static str {
    match item {
        Item::Nil => "nothing",
        Item::Int(_) | Item::Num(_) => "a number",
        Item::Text(_) => "a text",
        Item::List(_) => "a list",
        Item::Object => "an object",
    }
}

fn number(item: &Item) -> Option<f64> {
    match item {
        Item::Int(x) => Some(int_double(*x)),
        Item::Num(x) => Some(*x),
        _ => None,
    }
}

/// The `rows * cols` values of the data, row by row, narrowed to f32: Ok(None) when the data is not of that shape (the
/// Zig's 0), Err for an item of the wrong kind. Rows when the first item is a list, else flat.
fn read_values(data: &[Item], rows: usize, cols: usize) -> Result<Option<Vec<f32>>, String> {
    let Some(want) = rows.checked_mul(cols) else { return Ok(None) };
    let row_form = matches!(data.first(), Some(Item::List(_)));
    // RUST-NEURALMEM-01: reserve only what the data can hold -- its length flat, rows x cols in rows (each row must
    // hold cols numbers to be read) -- never the declared rows x cols alone. A declared 65536 x 65536 tensor with one
    // value reserved 16 GiB before the shape check answered 0; the answers are unchanged, the reservation is gone.
    let bound = if row_form { data.len().saturating_mul(cols) } else { data.len() };
    let mut out: Vec<f32> = Vec::new();
    if out.try_reserve_exact(want.min(bound)).is_err() {
        return Ok(None);
    }
    if row_form {
        if data.len() != rows {
            return Ok(None);
        }
        for (r, row) in data.iter().enumerate() {
            let Item::List(cells) = row else {
                return Err(format!(
                    "argument 4, item {}, is {} where a row (a list of {cols} numbers) is wanted",
                    r + 1,
                    kind(row)
                ));
            };
            if cells.len() != cols {
                return Ok(None);
            }
            for (c, cell) in cells.iter().enumerate() {
                let v = number(cell).ok_or_else(|| {
                    format!("argument 4, item {}, item {}, is {} where a number is wanted", r + 1, c + 1, kind(cell))
                })?;
                out.push(narrow(v));
            }
        }
    } else {
        for i in 0..want {
            let Some(item) = data.get(i) else { return Ok(None) };
            let v = number(item)
                .ok_or_else(|| format!("argument 4, item {}, is {} where a number is wanted", i + 1, kind(item)))?;
            out.push(narrow(v));
        }
    }
    Ok(Some(out))
}

/// stzengineneuralggufaddtensor(cName, nRows, nCols, aData) -> 1: the f32 tensor added to the session; 0 when there is
/// no session, a dimension is below 1, the data is not of that shape, or the name is already added
pub fn gguf_add_tensor(name: &[u8], rows: i32, cols: i32, data: &[Item]) -> Result<i32, String> {
    let name_c = c_text(name, 1)?;
    if name.len() >= g::GGML_MAX_NAME {
        return Err(format!(
            "argument 1 is {} bytes, and a tensor's name holds at most {} (ggml would cut it)",
            name.len(),
            g::GGML_MAX_NAME - 1
        ));
    }
    let (Ok(r), Ok(c)) = (usize::try_from(rows), usize::try_from(cols)) else { return Ok(0) };
    if r == 0 || c == 0 {
        return Ok(0);
    }
    let Some(values) = read_values(data, r, c)? else { return Ok(0) };
    let mut s = session();
    let Some(sess) = s.as_mut() else { return Ok(0) };
    // SAFETY: the session's live context; name_c is a C string.
    if unsafe { g::gguf_find_tensor(sess.gguf(), name_c.as_ptr()) } != -1 {
        return Ok(0);
    }
    let Some(pool) = values.len().checked_mul(4).and_then(Pool::for_tensor).and_then(Pool::new) else { return Ok(0) };
    let (Ok(ne0), Ok(ne1)) = (i64::try_from(c), i64::try_from(r)) else { return Ok(0) };
    // SAFETY: the pool's live context, sized for exactly this tensor (Pool::for_tensor).
    let t = unsafe {
        if r == 1 {
            g::ggml_new_tensor_1d(pool.ctx(), g::GGML_TYPE_F32, ne0)
        } else {
            g::ggml_new_tensor_2d(pool.ctx(), g::GGML_TYPE_F32, ne0, ne1)
        }
    };
    if t.is_null() {
        return Ok(0);
    }
    // SAFETY: t is a contiguous f32 tensor of rows * cols = values.len() elements in the pool; name_c is a C string
    // of at most 63 bytes, which ggml_set_name copies whole; gguf_add_tensor copies t's header, and its data stays in
    // the pool, which the session keeps until the write.
    unsafe {
        g::ggml_set_name(t, name_c.as_ptr());
        std::slice::from_raw_parts_mut((*t).data.cast::<f32>(), values.len()).copy_from_slice(&values);
        g::gguf_add_tensor(sess.gguf(), t);
    }
    sess.tensors.push(pool);
    Ok(1)
}

/// stzengineneuralggufwrite(cPath) -> 1: the session written to the file (which this process then trusts) and ended;
/// 0 when there is no session, or the file could not be written (the session ends all the same)
pub fn gguf_write(path: &[u8]) -> i32 {
    let Some(sess) = session().take() else { return 0 };
    let Ok(path_c) = CString::new(path) else { return 0 };
    // SAFETY: the session's live context and a C string; the tensors' data is in the session's pools.
    let ok = unsafe { g::gguf_write_to_file(sess.gguf(), path_c.as_ptr(), false) };
    drop(sess);
    if !ok {
        return 0;
    }
    model_digest::trust_written(path);
    1
}

/// stzengineneuralggufinspect(cPath) -> the file's tensor count; -1 unreadable, -2 a digest that differs from the one
/// recorded, -3 none recorded (model_digest, checked before ggml reads a byte)
pub fn gguf_inspect(path: &[u8]) -> i64 {
    let vr = model_digest::verify(path);
    if vr != model_digest::OK {
        return i64::from(vr);
    }
    let Ok(path_c) = CString::new(path) else { return -1 };
    let Some(f) = GgufFile::open(&path_c) else { return -1 };
    let n = f.n_tensors();
    *arch() = f.str(c"general.architecture").map(|v| v.to_bytes().to_vec()).unwrap_or_default();
    n
}

/// stzengineneuralggufinspectarch() -> general.architecture of the last file inspected, whole; "" before any
pub fn gguf_inspect_arch() -> Vec<u8> {
    arch().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smoke_tests_and_the_version() {
        assert_eq!(neural_smoke(), 1);
        assert_eq!(neural_compute_smoke(), 1);
        assert_eq!(neural_version(), "0.0.0-stz");
    }

    #[test]
    fn shapes_and_kinds_of_the_data() {
        let n = |x: i64| Item::Int(x);
        assert_eq!(read_values(&[n(1), n(2), n(3)], 1, 3), Ok(Some(vec![1.0, 2.0, 3.0])));
        assert_eq!(read_values(&[n(1), n(2), n(3), n(4)], 1, 3), Ok(Some(vec![1.0, 2.0, 3.0])));
        assert_eq!(read_values(&[n(1), n(2)], 1, 3), Ok(None));
        let rows = [Item::List(vec![n(1), n(2)]), Item::List(vec![n(3), Item::Num(0.5)])];
        assert_eq!(read_values(&rows, 2, 2), Ok(Some(vec![1.0, 2.0, 3.0, 0.5])));
        assert_eq!(read_values(&rows, 3, 2), Ok(None));
        assert_eq!(read_values(&rows, 2, 3), Ok(None));
        assert!(read_values(&[n(1), Item::Text(b"a".to_vec())], 1, 2).is_err());
        assert!(read_values(&[Item::List(vec![n(1)]), n(5)], 2, 1).is_err());
    }

    /// The bytes gguf.cpp's writer gives for this export, worked out from the format independently of ggml (24 bytes of
    /// header, 43 and 37 of the two strings, 41 and 33 of the two tensor records, padding to 192, the two tensors'
    /// data each padded to 32): 256 bytes.
    const PROBE: &str = concat!(
        "474755460300000002000000000000000200000000000000140000000000000067656e6572616c2e61726368697465637475726508000000",
        "030000000000000073747a0c0000000000000067656e6572616c2e6e616d6508000000050000000000000070726f62650100000000000000",
        "77020000000300000000000000020000000000000000000000000000000000000001000000000000006201000000030000000000000000",
        "000000200000000000000000000000000000000000000000000000803f0000004000004040000080400000a0400000c040000000000000",
        "00000000003f000080becdcccc3d0000000000000000000000000000000000000000"
    );

    #[test]
    fn an_export_written_byte_for_byte_then_inspected() {
        let dir = std::env::temp_dir().join(format!("stz_neural_a1_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp folder");
        let file = dir.join("probe.gguf");
        let path = file.to_str().expect("UTF-8").as_bytes().to_vec();
        let n = |x: i64| Item::Int(x);
        assert_eq!(gguf_add_tensor(b"w", 1, 1, &[n(1)]), Ok(0), "no session");
        assert_eq!(gguf_begin(b"stz", b"probe"), Ok(1));
        let w = [Item::List(vec![n(1), n(2), n(3)]), Item::List(vec![n(4), n(5), n(6)])];
        assert_eq!(gguf_add_tensor(b"w", 2, 3, &w), Ok(1));
        assert_eq!(gguf_add_tensor(b"w", 1, 1, &[n(9)]), Ok(0), "a name already added");
        assert!(gguf_add_tensor(&[b'n'; 64], 1, 1, &[n(9)]).is_err(), "a 64-byte name");
        assert!(gguf_add_tensor(b"a\0b", 1, 1, &[n(9)]).is_err(), "a zero byte");
        assert_eq!(gguf_add_tensor(b"z", -1, 2, &[n(9)]), Ok(0));
        let b = [Item::Num(0.5), Item::Num(-0.25), Item::Num(0.1), n(99)];
        assert_eq!(gguf_add_tensor(b"b", 1, 3, &b), Ok(1));
        assert_eq!(gguf_write(&path), 1);
        let bytes = std::fs::read(&file).expect("written");
        let hexed: String = bytes.iter().map(|x| format!("{x:02x}")).collect();
        assert_eq!(hexed, PROBE);
        assert_eq!(gguf_add_tensor(b"c", 1, 1, &[n(1)]), Ok(0), "the write ended the session");
        assert_eq!(gguf_inspect(&path), 2);
        assert_eq!(gguf_inspect_arch(), b"stz");
        std::fs::write(&file, b"x").expect("rewritten");
        assert_eq!(gguf_inspect(&path), -2);
        assert_eq!(gguf_inspect_arch(), b"stz", "kept while an inspection fails");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
