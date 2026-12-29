//! The graph runner (NEURAL-SPLIT-01 part F1), ported from engine/src/ocr_graph.zig at stzlib 9f08c4dec: a network
//! converted by tools/onnx_to_gguf.py into a GGUF file that carries its weights and a PROGRAM -- one line per op over a
//! small op set that maps one-to-one onto ggml -- loaded, built into a ggml graph for a given input shape, computed on
//! the CPU through the graph allocator, and its output tensor handed back. The OCR pipeline (part F2) and the vision
//! models (part G) run on it; `model_for` is the path-keyed cache of loaded models the Zig keeps in vision.zig, here
//! beside the loader so the weights instruments (weights.rs) and the vision models share one.
//!
//! THE PROGRAM. `out=op(in1,in2;key=v1,v2;...;r=<rank of out in ONNX terms>)`. Tensors are ggml's: ne[0] is the
//! contiguous dim, so an ONNX [N,C,H,W] is ne = [W,H,C,N], and ONNX axis j of a rank-r tensor is ggml dim r-1-j. A name
//! is a tensor a line made, an input ("x", or the names of stz.graph.inputs), or a constant of the file (a name that
//! begins with 'c'). EVERY LINE IS CHECKED BEFORE IT REACHES GGML (SECURITY-MODELDATA-01c): ggml checks shapes with
//! GGML_ASSERT, which ends the process, so each op states what ggml would assert and refuses the line with a sentence
//! ("graph: ...") instead. The numbers of a line are read as Zig reads them (zigparse.rs), so a refusal names Zig's
//! error ("line failed (Overflow): ...").
//!
//! THE GATE. A model is parsed only once its SHA-256 is the recorded one (model_digest.rs: a SHA256SUMS line beside it,
//! a file this process wrote, or StzExpectModelDigest); the sentences are the Zig's.
//!
//! THE PARITY FILES. "STZT", u32 rank, 4 x i64 dims (ONNX order, 1 where unused), then f32 data, little-endian.
//!
//! What uses this: the part's natives (part_f1.rs: info, parity, the error), weights.rs, the probe the GGUF fuzzer
//! drives (`stz_graph_probe`, a C export as in the Zig), and parts F2 and G (`load`, `run`, `run_ids`, `run_inputs`,
//! `model_for`, `set_error`).
//!
//! Differences from the Zig column, each by rule (no stop of the host, no text cut):
//! * the error text is kept whole (the Zig keeps 256 bytes, and a longer sentence is the whole buffer, cut);
//! * an input dimension below 1, or dimensions whose product passes i64, is InputSizeMismatch: the Zig's @intCast of a
//!   negative product stops the host, and a zero dimension reaches ggml with an empty tensor;
//! * the arithmetic of a line's shape checks saturates where the Zig's i64 would overflow and stop the host, so such a
//!   line is refused by the same check; a repeat of a tensor with a dimension of 0, and a global pool of one, are
//!   refused by their checks, where the Zig divides by zero;
//! * a `heads` input whose fourth ggml dimension is not 1 is refused with the heads sentence, where ggml_reshape_4d
//!   asserts;
//! * a program that would pass what one graph holds -- more tensors than the graph's pool (16,384 objects), or more
//!   than 16,384 nodes or leaves -- is refused ("graph: ..."), where ggml asserts; an output that is not f32 values is
//!   refused, where the Zig reads it as f32 past its end;
//! * a tensor's data is read byte by byte, so a file whose alignment leaves f32 data unaligned is read, where the
//!   Zig's @alignCast stops the host;
//! * the graph's pool and the inputs' are allocated fallibly (ggml_mem.rs): no memory is OutOfMemory, where ggml_init
//!   asserts;
//! * the debug instruments the Zig reads from the environment (STZ_OCR_TRACE, STZ_OCR_PROFILE, STZ_OCR_PROFILE_MM,
//!   STZ_OCR_SUMS, STZ_OCR_TIMES: prints to the error stream) are not ported; STZ_OCR_CONV and STZ_OCR_POISON, which
//!   change what is computed, are.

use super::zigparse::{parse_f32, parse_i64, parse_u8, parse_usize};
use crate::ggml_mem::Pool;
use crate::gguf_read::{GgufFile, T_STR};
use crate::model_digest;
use crate::ocr_error;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_int};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;
use stz_ggml::ffi as g;

// ggml.h functions stz_ggml does not declare: this module's own (listed in the part's report).
unsafe extern "C" {
    fn ggml_used_mem(ctx: *const g::GgmlContext) -> usize;
    fn ggml_set_no_alloc(ctx: *mut g::GgmlContext, no_alloc: bool);
}

/// The most nodes (and leaves) one graph holds.
pub const MAX_NODES: usize = 16384;
/// No tensor of a graph holds more than 2^28 values (1 GiB of f32).
const MAX_ELEMS: i64 = 1 << 28;
/// A stride, a padding, a kernel, a dilation, a factor: never more.
const MAX_ATTR: i64 = 1 << 16;
/// Above this many bytes of materialised im2col a convolution runs the direct form.
const IM2COL_DIRECT: i64 = 64 << 20;
/// ggml.h's GGML_TENSOR_FLAG_PARAM: a tensor with it is a node of a graph even when it has no op.
const TENSOR_FLAG_PARAM: i32 = 4;
/// The most tensors one line makes in the graph's pool (a convolution through im2col: 8), with room.
const LINE_TENSORS: usize = 16;

// ---- errors ---------------------------------------------------------------------------------------------------------------

/// A failure, by the name the Zig gives its error: what a caller shows when no sentence was set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphError(pub &'static str);

impl From<&'static str> for GraphError {
    fn from(name: &'static str) -> GraphError {
        GraphError(name)
    }
}

pub type R<T> = Result<T, GraphError>;

const OOM: GraphError = GraphError("OutOfMemory");

fn fail<T>(name: &'static str) -> R<T> {
    Err(GraphError(name))
}

/// The error text: ocr_graph.zig's setError (ocr_error.rs holds it).
pub fn set_error(text: &[u8]) {
    ocr_error::set(text);
}

/// ocr_graph.zig's clearError.
pub fn clear_error() {
    ocr_error::clear();
}

/// ocr_graph.zig's lastError.
pub fn last_error() -> Vec<u8> {
    ocr_error::get()
}

/// A piece of a sentence: a name from a file is its own bytes, a number is written as Zig's `{d}` writes it.
pub trait Piece {
    fn put(&self, out: &mut Vec<u8>);
}

impl Piece for [u8] {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self);
    }
}

impl Piece for str {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.as_bytes());
    }
}

macro_rules! piece_int {
    ($($t:ty),*) => {$(
        impl Piece for $t {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(self.to_string().as_bytes());
            }
        }
    )*};
}
piece_int!(i64, i32, u32, u8, usize);

impl Piece for f32 {
    /// Zig's `{d}` of a float: the shortest decimal that reads back as it, never an exponent; "nan", "inf", "-inf".
    fn put(&self, out: &mut Vec<u8>) {
        if self.is_nan() {
            out.extend_from_slice(b"nan");
        } else {
            out.extend_from_slice(self.to_string().as_bytes());
        }
    }
}

/// A sentence of pieces, as bytes.
macro_rules! txt {
    ($($p:expr),* $(,)?) => {{
        #[allow(unused_imports)]
        use $crate::part_f1::ocr_graph::Piece as _;
        let mut v: Vec<u8> = Vec::new();
        $( ($p).put(&mut v); )*
        v
    }};
}
pub(crate) use txt;

/// A line's check: ok, or the line refused with "graph: <sentence>" (BadGraph).
fn need(ok: bool, sentence: impl FnOnce() -> Vec<u8>) -> R<()> {
    if ok {
        return Ok(());
    }
    let mut t = b"graph: ".to_vec();
    t.extend_from_slice(&sentence());
    set_error(&t);
    fail("BadGraph")
}

// ---- tensors --------------------------------------------------------------------------------------------------------------

/// A tensor ggml answered, never null. Every Tn this module makes is a tensor of a context that outlives its use: the
/// model's weights (alive while the Model is), or the run's inputs and graph (alive while run_feeds runs).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Tn(*mut g::GgmlTensor);

/// ggml's answer as a tensor; OutOfMemory for a null one.
fn tn(p: *mut g::GgmlTensor) -> R<Tn> {
    if p.is_null() { Err(OOM) } else { Ok(Tn(p)) }
}

impl Tn {
    fn ne(self) -> [i64; 4] {
        // SAFETY: a live tensor (the type's invariant).
        unsafe { (*self.0).ne }
    }
    fn nb(self) -> [usize; 4] {
        // SAFETY: as above.
        unsafe { (*self.0).nb }
    }
    fn ty(self) -> c_int {
        // SAFETY: as above.
        unsafe { (*self.0).type_ }
    }
    fn nel(self) -> i64 {
        // SAFETY: as above.
        unsafe { g::ggml_nelements(self.0) }
    }
    fn nbytes(self) -> usize {
        // SAFETY: as above.
        unsafe { g::ggml_nbytes(self.0) }
    }
    fn contiguous(self) -> bool {
        // SAFETY: as above.
        unsafe { g::ggml_is_contiguous(self.0) }
    }
    fn esize(self) -> usize {
        // SAFETY: as above.
        unsafe { g::ggml_element_size(self.0) }
    }
    fn is_f32(self) -> bool {
        self.ty() == g::GGML_TYPE_F32
    }
    /// A copy of the tensor's bytes; None when it has no data yet.
    fn data_copy(self) -> Option<Vec<u8>> {
        // SAFETY: as above.
        let p = unsafe { (*self.0).data };
        if p.is_null() {
            return None;
        }
        // SAFETY: a tensor with data holds nbytes bytes at `data` (a contiguous tensor; the one caller checks it).
        Some(unsafe { std::slice::from_raw_parts(p.cast::<u8>(), self.nbytes()) }.to_vec())
    }
}

/// The tensor, contiguous: itself, or a copy made contiguous.
fn contig(ctx: *mut g::GgmlContext, t: Tn) -> R<Tn> {
    if t.contiguous() {
        return Ok(t);
    }
    // SAFETY: the run's live graph context and a live tensor.
    tn(unsafe { g::ggml_cont(ctx, t.0) })
}

/// The number of values of a shape: -1 when a dimension is below 1, or the product passes MAX_ELEMS.
fn elems(ne: [i64; 4]) -> i64 {
    let mut n: i64 = 1;
    for v in ne {
        if v < 1 {
            return -1;
        }
        n = match n.checked_mul(v) {
            Some(x) => x,
            None => return -1,
        };
        if n > MAX_ELEMS {
            return -1;
        }
    }
    n
}

fn size_ok(ne: [i64; 4]) -> bool {
    elems(ne) > 0
}

/// ggml_mul_mat's precondition (static in ggml.c): a's rows are b's, b broadcasts over a.
fn can_mul_mat(a: Tn, b: Tn) -> bool {
    let (an, bn) = (a.ne(), b.ne());
    // SAFETY: a live tensor.
    let transposed = unsafe { g::ggml_is_transposed(a.0) };
    an[0] == bn[0] && an[2] > 0 && an[3] > 0 && bn[2] % an[2] == 0 && bn[3] % an[3] == 0 && !transposed
}

/// `y` broadcasts to `x` (ggml_can_repeat).
fn can_repeat(y: Tn, x: Tn) -> bool {
    // SAFETY: live tensors.
    unsafe { g::ggml_can_repeat(y.0, x.0) }
}

// ---- the model ------------------------------------------------------------------------------------------------------------

/// An input of a graph with fixed input dims (stz.graph.inputs): its program name, its ONNX rank, its dims in ggml
/// order, its number of values.
#[derive(Clone, Debug)]
pub struct InSpec {
    pub pname: Vec<u8>,
    pub rank: u8,
    pub dims: [i64; 4],
    pub n: usize,
}

/// A part of a packed output (stz.graph.outputs): its name, its number of values.
#[derive(Clone, Debug)]
pub struct OutPart {
    pub name: Vec<u8>,
    pub n: usize,
}

/// A graph model: the file's GGUF context and its weights' context (by address: a raw pointer is not Send, and the
/// cache keeps models in a static), with the metadata read at load. Dropped, it frees both, weights first.
pub struct Model {
    gguf: usize,
    wctx: usize,
    pub kind: Vec<u8>,
    pub output: Vec<u8>,
    pub output_rank: u32,
    pub lines: Vec<Vec<u8>>,
    /// IM3: the vision models' labels and fixed input size (0 when absent)
    pub labels: Vec<Vec<u8>>,
    pub input_w: u32,
    pub input_h: u32,
    /// IM6: the inputs of a graph with fixed input dims, in program order, and the parts of a packed output
    pub inputs: Vec<InSpec>,
    pub parts: Vec<OutPart>,
}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: the two contexts gguf_init_from_file made in `load`, each freed once, in the Zig's order.
        unsafe {
            g::ggml_free(self.wctx_ptr());
            g::gguf_free(self.gguf_ptr());
        }
    }
}

/// A weight of a model, borrowed from it.
#[derive(Clone, Copy)]
pub struct Weight<'m> {
    t: Tn,
    _m: std::marker::PhantomData<&'m Model>,
}

impl<'m> Weight<'m> {
    pub fn ne(&self) -> [i64; 4] {
        self.t.ne()
    }
    pub fn ty(&self) -> c_int {
        self.t.ty()
    }
    pub fn nelements(&self) -> i64 {
        self.t.nel()
    }
    pub fn nbytes(&self) -> usize {
        self.t.nbytes()
    }
    /// Its bytes (ggml_nbytes of them), borrowed from the model.
    pub fn bytes(&self) -> &'m [u8] {
        // SAFETY: a weight of a context gguf_init_from_file loaded (no_alloc false): its data is nbytes bytes, alive
        // while the model this borrows from is.
        unsafe { std::slice::from_raw_parts((*self.t.0).data.cast::<u8>(), self.t.nbytes()) }
    }
}

impl Model {
    /// The file's GGUF context.
    pub fn gguf_ptr(&self) -> *mut g::GgufContext {
        std::ptr::with_exposed_provenance_mut(self.gguf)
    }

    /// The weights' context.
    pub fn wctx_ptr(&self) -> *mut g::GgmlContext {
        std::ptr::with_exposed_provenance_mut(self.wctx)
    }

    /// The weight of that name (ggml_get_tensor); None when there is none, or the name holds a zero byte.
    fn weight_tn(&self, name: &[u8]) -> Option<Tn> {
        let z = CString::new(name).ok()?;
        // SAFETY: the model's live weights context and a C string.
        let t = unsafe { g::ggml_get_tensor(self.wctx_ptr(), z.as_ptr()) };
        tn(t).ok()
    }

    /// The weight of that name.
    pub fn weight(&self, name: &[u8]) -> Option<Weight<'_>> {
        self.weight_tn(name).map(|t| Weight { t, _m: std::marker::PhantomData })
    }

    /// The weight's bytes, to change (weights.rs's patch, on a model of its own).
    pub fn weight_bytes_mut(&mut self, name: &[u8]) -> Option<&mut [u8]> {
        let t = self.weight_tn(name)?;
        // SAFETY: as Weight::bytes; `self` is borrowed mutably, so no other view of the data is alive.
        Some(unsafe { std::slice::from_raw_parts_mut((*t.0).data.cast::<u8>(), t.nbytes()) })
    }
}

/// An array of strings of the metadata, by key id; BadMetadata when it is not one.
fn strings(meta: &GgufFile, id: i64) -> R<Vec<Vec<u8>>> {
    let n = meta.arr_n(id, T_STR).ok_or(GraphError("BadMetadata"))?;
    let mut v: Vec<Vec<u8>> = Vec::new();
    v.try_reserve_exact(n).map_err(|_| OOM)?;
    for i in 0..n {
        v.push(meta.arr_str(id, i).ok_or(GraphError("BadMetadata"))?.to_bytes().to_vec());
    }
    Ok(v)
}

/// "program name:rank:onnx name:d,d,...": dims positive, at most five, a rank-5 input keeping its outer 1 in the rank
/// only.
fn in_spec(line: &[u8]) -> R<InSpec> {
    let mut it = line.split(|&c| c == b':');
    let pname = it.next().ok_or(GraphError("BadInputs"))?;
    let rank = parse_u8(it.next().ok_or(GraphError("BadInputs"))?)?;
    let _ = it.next();
    let dtext = it.next().ok_or(GraphError("BadInputs"))?;
    let mut d = [1i64; 5];
    let mut nd = 0usize;
    for v in dtext.split(|&c| c == b',') {
        if nd >= 5 {
            return fail("BadInputs");
        }
        d[nd] = parse_i64(v)?;
        if d[nd] < 1 {
            return fail("BadInputs");
        }
        nd += 1;
    }
    if nd == 0 {
        return fail("BadInputs");
    }
    let mut n: usize = 1;
    for &v in &d[..nd] {
        let v = usize::try_from(v).map_err(|_| GraphError("BadInputs"))?;
        n = n.checked_mul(v).ok_or(GraphError("BadInputs"))?;
    }
    let mut dims = [1i64; 4];
    let first = usize::from(nd == 5);
    for (j, slot) in dims.iter_mut().enumerate().take(nd - first) {
        *slot = d[nd - 1 - j];
    }
    Ok(InSpec { pname: pname.to_vec(), rank, dims, n })
}

/// "name:n", split at the last colon.
fn out_part(line: &[u8]) -> R<OutPart> {
    let colon = line.iter().rposition(|&c| c == b':').ok_or(GraphError("BadOutputs"))?;
    Ok(OutPart { name: line[..colon].to_vec(), n: parse_usize(&line[colon + 1..])? })
}

fn read_meta(m: &mut Model, meta: &GgufFile) -> R<()> {
    let arch = meta.str(c"general.architecture").ok_or(GraphError("MissingKey"))?.to_bytes();
    if arch != b"stz-ocr-graph" {
        set_error(&txt!("the GGUF is a ", arch, ", not an stz-ocr-graph"));
        return fail("WrongArchitecture");
    }
    m.kind = meta.str(c"stz.ocr.kind").ok_or(GraphError("MissingKey"))?.to_bytes().to_vec();
    m.output = meta.str(c"stz.ocr.output").ok_or(GraphError("MissingKey"))?.to_bytes().to_vec();
    m.output_rank = meta.int_as::<u32>(c"stz.ocr.output_rank", 4);
    if !(1..=4).contains(&m.output_rank) {
        return fail("BadMetadata");
    }
    let pid = meta.find(c"stz.ocr.program");
    if pid < 0 {
        return fail("NoProgram");
    }
    m.lines = strings(meta, pid)?;
    let lid = meta.find(c"stz.graph.labels");
    if lid >= 0 {
        m.labels = strings(meta, lid)?;
    }
    m.input_w = meta.int_as::<u32>(c"stz.graph.input_w", 0);
    m.input_h = meta.int_as::<u32>(c"stz.graph.input_h", 0);
    let iid = meta.find(c"stz.graph.inputs");
    if iid >= 0 {
        for line in strings(meta, iid)? {
            m.inputs.push(in_spec(&line)?);
        }
    }
    let oid = meta.find(c"stz.graph.outputs");
    if oid >= 0 {
        for line in strings(meta, oid)? {
            m.parts.push(out_part(&line)?);
        }
    }
    Ok(())
}

/// Loads a graph model: its digest verified first, then the file read with its weights, then its metadata.
pub fn load(path: &[u8]) -> R<Model> {
    match model_digest::verify(path) {
        model_digest::OK => {}
        model_digest::ERR_MISMATCH => {
            set_error(&txt!(
                "the model ",
                path,
                " is not the recorded file: its sha256 differs from the one recorded for it (SHA256SUMS beside it)"
            ));
            return fail("DigestMismatch");
        }
        model_digest::ERR_UNKNOWN => {
            set_error(&txt!(
                "the model ",
                path,
                " has no recorded sha256 (no SHA256SUMS line beside it, no StzExpectModelDigest): refused before parsing"
            ));
            return fail("DigestUnknown");
        }
        _ => {
            set_error(&txt!("the file could not be read: ", path));
            return fail("NotGguf");
        }
    }
    let Ok(cpath) = CString::new(path) else {
        // (model_digest reads a path holding a zero byte as unreadable, above)
        set_error(&txt!("the file could not be read: ", path));
        return fail("NotGguf");
    };
    let mut wctx: *mut g::GgmlContext = std::ptr::null_mut();
    let params = g::GgufInitParams { no_alloc: false, ctx: &raw mut wctx };
    // SAFETY: a C string; ggml reads the file and writes the weights' context into `wctx`.
    let gg = unsafe { g::gguf_init_from_file(cpath.as_ptr(), params) };
    if gg.is_null() {
        set_error(&txt!("the file could not be read as GGUF: ", path));
        return fail("NotGguf");
    }
    if wctx.is_null() {
        // SAFETY: the context just made, freed once.
        unsafe { g::gguf_free(gg) };
        return fail("NoWeights");
    }
    let mut m = Model {
        gguf: gg.expose_provenance(),
        wctx: wctx.expose_provenance(),
        kind: Vec::new(),
        output: Vec::new(),
        output_rank: 4,
        lines: Vec::new(),
        labels: Vec::new(),
        input_w: 0,
        input_h: 0,
        inputs: Vec::new(),
        parts: Vec::new(),
    };
    // the metadata through gguf_read.rs, which checks every value's type before ggml's getters assert on it
    let Some(meta) = GgufFile::open(&cpath) else {
        set_error(&txt!("the file could not be read as GGUF: ", path));
        return fail("NotGguf");
    };
    read_meta(&mut m, &meta)?;
    Ok(m)
}

/// The models loaded by path (vision.zig's modelFor): a path loads once and is kept for the process.
static CACHE: Mutex<Vec<(Vec<u8>, Arc<Model>)>> = Mutex::new(Vec::new());

/// The model at `path`, loaded once and kept (the weights instruments and the vision models share it).
pub fn model_for(path: &[u8]) -> R<Arc<Model>> {
    let mut c = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, m)) = c.iter().find(|(p, _)| p == path) {
        return Ok(Arc::clone(m));
    }
    let m = Arc::new(load(path)?);
    c.try_reserve(1).map_err(|_| OOM)?;
    c.push((path.to_vec(), Arc::clone(&m)));
    Ok(m)
}

// ---- the builder ----------------------------------------------------------------------------------------------------------

struct Builder<'m> {
    m: &'m Model,
    ctx: *mut g::GgmlContext,
    tensors: HashMap<Vec<u8>, Tn>,
    ranks: HashMap<Vec<u8>, u8>,
}

impl Builder<'_> {
    fn get(&mut self, name: &[u8]) -> R<Tn> {
        if let Some(&t) = self.tensors.get(name) {
            return Ok(t);
        }
        if name.first() == Some(&b'c')
            && let Some(t) = self.m.weight_tn(name)
        {
            self.tensors.insert(name.to_vec(), t);
            return Ok(t);
        }
        set_error(&txt!("program reads ", name, " before it is produced"));
        fail("UnknownTensor")
    }

    fn rank_of(&self, name: &[u8]) -> u8 {
        self.ranks.get(name).copied().unwrap_or(4)
    }
}

/// One program line: `out=op(inputs;key=value;...)`.
struct Line<'a> {
    out: &'a [u8],
    op: &'a [u8],
    inputs: Vec<&'a [u8]>,
    kv: Vec<(&'a [u8], &'a [u8])>,
}

impl<'a> Line<'a> {
    fn val(&self, key: &[u8]) -> Option<&'a [u8]> {
        self.kv.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }

    /// Item `idx` of the key's comma-separated values, as an integer.
    fn int(&self, key: &[u8], idx: usize) -> R<i64> {
        let v = self.val(key).ok_or(GraphError("MissingAttr"))?;
        match v.split(|&c| c == b',').nth(idx) {
            Some(s) => Ok(parse_i64(s)?),
            None => fail("MissingAttr"),
        }
    }

    fn flt(&self, key: &[u8]) -> R<f32> {
        let v = self.val(key).ok_or(GraphError("MissingAttr"))?;
        Ok(parse_f32(v)?)
    }

    /// Input `i` (0-based): the builder's checks have made sure it is there.
    fn input(&self, i: usize) -> &'a [u8] {
        self.inputs.get(i).copied().unwrap_or(&[])
    }
}

fn parse(s: &[u8]) -> R<Line<'_>> {
    let eq = s.iter().position(|&c| c == b'=').ok_or(GraphError("BadLine"))?;
    let out = &s[..eq];
    let op_end = s[eq + 1..].iter().position(|&c| c == b'(').map(|p| p + eq + 1).ok_or(GraphError("BadLine"))?;
    let op = &s[eq + 1..op_end];
    if s.last() != Some(&b')') {
        return fail("BadLine");
    }
    let body = &s[op_end + 1..s.len() - 1];
    let mut parts = body.split(|&c| c == b';');
    let ins = parts.next().ok_or(GraphError("BadLine"))?;
    let mut inputs: Vec<&[u8]> = Vec::new();
    for x in ins.split(|&c| c == b',') {
        if x.is_empty() {
            continue;
        }
        if inputs.len() >= 8 {
            return fail("BadLine");
        }
        inputs.push(x);
    }
    let mut kv: Vec<(&[u8], &[u8])> = Vec::new();
    for item in parts {
        let e = item.iter().position(|&c| c == b'=').ok_or(GraphError("BadLine"))?;
        if kv.len() >= 8 {
            return fail("BadLine");
        }
        kv.push((&item[..e], &item[e + 1..]));
    }
    Ok(Line { out, op, inputs, kv })
}

/// An attribute that a stride, a padding, a size or a factor may be: lo..MAX_ATTR.
fn attr(l: &Line, key: &[u8], i: usize, lo: i64) -> R<i64> {
    let v = l.int(key, i)?;
    need(v >= lo && v <= MAX_ATTR, || txt!("attribute ", key, "[", i, "] = ", v, " is outside ", lo, "..", MAX_ATTR))?;
    Ok(v)
}

/// A checked attribute (at most 2^16) as a C int.
fn ci(v: i64) -> R<c_int> {
    c_int::try_from(v).map_err(|_| GraphError("Overflow"))
}

/// A checked attribute (0..=2^16) as f32, exactly.
fn attr_f32(v: i64) -> f32 {
    u16::try_from(v).map_or(65_536.0, f32::from)
}

/// x + 2p - kd*(k-1) - 1, saturating: what a convolution's output size divides.
fn conv_span(x: i64, p: i64, kd: i64, k: i64) -> i64 {
    x.saturating_add(p.saturating_mul(2)).saturating_sub(kd.saturating_mul(k.saturating_sub(1))).saturating_sub(1)
}

/// STZ_OCR_CONV=direct or =im2col forces one form of convolution (for measuring); else the direct form above
/// IM2COL_DIRECT bytes of materialised im2col.
fn use_direct(im2col_bytes: i64) -> bool {
    if let Some(v) = std::env::var_os("STZ_OCR_CONV") {
        if v == "direct" {
            return true;
        }
        if v == "im2col" {
            return false;
        }
    }
    im2col_bytes > IM2COL_DIRECT
}

fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// The shape a reshape asks for, in ggml order. An ONNX rank-5 shape is accepted when its OUTERMOST axis is 1 (that
/// axis is kept in the rank bookkeeping and dropped from the memory).
fn reshape_dims(b: &mut Builder, l: &Line, x: Tn) -> R<[i64; 4]> {
    let spec = l.val(b"d").ok_or(GraphError("MissingAttr"))?;
    let mut dims = [1i64; 5];
    let mut n = 0usize;
    for item in spec.split(|&c| c == b',') {
        if n >= 5 {
            return fail("BadReshape");
        }
        if item.first() == Some(&b'@') {
            let colon = item.iter().position(|&c| c == b':').ok_or(GraphError("BadReshape"))?;
            let tname = &item[1..colon];
            let j = parse_usize(&item[colon + 1..])?;
            let t = b.get(tname)?;
            let r = usize::from(b.rank_of(tname));
            if j >= r {
                return fail("BadReshape");
            }
            // the hidden outer axis of a rank-5 tensor is 1
            dims[n] = if r - 1 - j >= 4 { 1 } else { t.ne()[r - 1 - j] };
        } else {
            dims[n] = parse_i64(item)?;
        }
        let v = dims[n];
        need(v >= 1 || v == -1, || txt!("reshape: size ", v))?;
        n += 1;
    }
    let mut total: i64 = 1;
    let mut infer: Option<usize> = None;
    for (i, &v) in dims.iter().enumerate().take(n) {
        if v == -1 {
            if infer.is_some() {
                return fail("BadReshape");
            }
            infer = Some(i);
        } else {
            total = total.checked_mul(v).ok_or(GraphError("BadReshape"))?;
            need(total <= MAX_ELEMS, || txt!("reshape: the sizes hold more than a graph allows"))?;
        }
    }
    if let Some(k) = infer {
        let have = x.nel();
        need(have % total == 0, || txt!("reshape: ", have, " values do not divide into sizes of ", total))?;
        dims[k] = have / total;
    }
    let mut first = 0usize;
    if n == 5 {
        if dims[0] != 1 {
            set_error(&txt!("a rank-5 reshape whose outer axis is ", dims[0], ", not 1: ggml has four dimensions"));
            return fail("BadReshape");
        }
        first = 1;
    }
    let mut out = [1i64; 4];
    for (i, slot) in out.iter_mut().enumerate().take(n - first) {
        *slot = dims[n - 1 - i];
    }
    Ok(out)
}

/// One program line built into the graph. Every op checks what ggml would assert before it calls ggml.
#[allow(clippy::too_many_lines)]
fn build(b: &mut Builder, s: &[u8]) -> R<()> {
    let ctx = b.ctx;
    let l = parse(s)?;
    let op = l.op;
    let x = match l.inputs.first() {
        Some(name) => b.get(name)?,
        None => return fail("BadLine"),
    };
    // the activation every operation but a table lookup reads is f32 values (a weight, or token ids, is not one)
    need(op == b"embed" || x.is_f32(), || txt!(op, ": its input ", l.input(0), " is not f32 values"))?;
    let xn = x.ne();
    let r: Tn = match op {
        b"conv" => {
            need(l.inputs.len() >= 2, || txt!("conv: no kernel"))?;
            let w = b.get(l.input(1))?;
            let s0 = attr(&l, b"s", 0, 1)?;
            let s1 = attr(&l, b"s", 1, 1)?;
            let p0 = attr(&l, b"p", 0, 0)?;
            let p1 = attr(&l, b"p", 1, 0)?;
            let dw = l.int(b"dw", 0)?;
            // a dilation (IM6: U2-Net), d=[w, h]; absent means 1
            let has_d = l.val(b"d").is_some();
            let d0 = if has_d { attr(&l, b"d", 0, 1)? } else { 1 };
            let d1 = if has_d { attr(&l, b"d", 1, 1)? } else { 1 };
            let (kd0, kd1) = if dw == 1 { (1, 1) } else { (d0, d1) };
            let wn = w.ne();
            let span0 = conv_span(xn[0], p0, kd0, wn[0]);
            let span1 = conv_span(xn[1], p1, kd1, wn[1]);
            let cow = span0 / s0 + 1;
            let coh = span1 / s1 + 1;
            need(wn[0] >= 1 && wn[1] >= 1 && span0 >= 0 && span1 >= 0, || {
                txt!("conv: the kernel ", wn[0], "x", wn[1], " is larger than its input ", xn[0], "x", xn[1])
            })?;
            // ggml computes a convolution only over an f16 or f32 kernel (anything else aborts while computing)
            let wt = w.ty();
            need(wt == g::GGML_TYPE_F16 || wt == g::GGML_TYPE_F32, || txt!("conv: a kernel of type ", wt, " (f16 or f32 only)"))?;
            if dw == 1 {
                need(wn[2] == 1 && wn[3] == xn[2], || txt!("conv: a depthwise kernel has one channel per input channel"))?;
            } else {
                need(wn[2] == xn[2] && xn[3] == 1, || txt!("conv: the kernel's ", wn[2], " channels are not the input's ", xn[2]))?;
            }
            need(
                size_ok([cow, coh, wn[3], xn[3]])
                    && size_ok([cow.saturating_mul(coh), wn[0].saturating_mul(wn[1]), wn[2], 1]),
                || txt!("conv: the output is too large"),
            )?;
            let (s0, s1, p0c, p1c) = (ci(s0)?, ci(s1)?, ci(p0)?, ci(p1)?);
            if dw == 1 {
                let xc = contig(ctx, x)?;
                // SAFETY: live tensors of the run; the shapes ggml asserts on are checked above.
                tn(unsafe { g::ggml_conv_2d_dw_direct(ctx, w.0, xc.0, s0, s1, p0c, p1c, 1, 1) })?
            } else {
                let ow = conv_span(xn[0], p0, d0, wn[0]) / i64::from(s0) + 1;
                let oh = conv_span(xn[1], p1, d1, wn[1]) / i64::from(s1) + 1;
                let bytes = ow
                    .saturating_mul(oh)
                    .saturating_mul(wn[0])
                    .saturating_mul(wn[1])
                    .saturating_mul(wn[2])
                    .saturating_mul(4);
                let direct = use_direct(bytes);
                need(!direct || wt == x.ty(), || txt!("conv: the direct form wants the kernel's type to be the input's"))?;
                let (d0c, d1c) = (ci(d0)?, ci(d1)?);
                // SAFETY: as above.
                tn(unsafe {
                    if direct {
                        g::ggml_conv_2d_direct(ctx, w.0, x.0, s0, s1, p0c, p1c, d0c, d1c)
                    } else {
                        g::ggml_conv_2d(ctx, w.0, x.0, s0, s1, p0c, p1c, d0c, d1c)
                    }
                })?
            }
        }
        b"convt" => {
            need(l.inputs.len() >= 2, || txt!("convt: no kernel"))?;
            let w = b.get(l.input(1))?;
            let st = attr(&l, b"s", 0, 1)?;
            let wn = w.ne();
            need(wn[3] == xn[2] && wn[0] >= 1 && wn[1] >= 1, || txt!("convt: the kernel's channels are not the input's"))?;
            let wt = w.ty();
            need(wt == g::GGML_TYPE_F16 || wt == g::GGML_TYPE_F32, || txt!("convt: a kernel of type ", wt, " (f16 or f32 only)"))?;
            let ow = xn[0].saturating_sub(1).saturating_mul(st).saturating_add(wn[0]);
            let oh = xn[1].saturating_sub(1).saturating_mul(st).saturating_add(wn[1]);
            need(size_ok([ow, oh, wn[2], xn[3]]), || txt!("convt: the output is too large"))?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_conv_transpose_2d_p0(ctx, w.0, x.0, ci(st)?) })?
        }
        b"pad" => {
            if l.val(b"q").is_some() {
                // zeros before and after each ggml dim, q = [before0, after0, before1, after1, ...]
                let mut q = [0i64; 8];
                for (k, v) in q.iter_mut().enumerate() {
                    *v = attr(&l, b"q", k, 0)?;
                }
                let grown = [
                    xn[0].saturating_add(q[0]).saturating_add(q[1]),
                    xn[1].saturating_add(q[2]).saturating_add(q[3]),
                    xn[2].saturating_add(q[4]).saturating_add(q[5]),
                    xn[3].saturating_add(q[6]).saturating_add(q[7]),
                ];
                need(size_ok(grown), || txt!("pad: the output is too large"))?;
                let xc = contig(ctx, x)?;
                let qc = [ci(q[0])?, ci(q[1])?, ci(q[2])?, ci(q[3])?, ci(q[4])?, ci(q[5])?, ci(q[6])?, ci(q[7])?];
                // SAFETY: as above.
                tn(unsafe { g::ggml_pad_ext(ctx, xc.0, qc[0], qc[1], qc[2], qc[3], qc[4], qc[5], qc[6], qc[7]) })?
            } else {
                let pr = attr(&l, b"r", 0, 0)?;
                let pb = attr(&l, b"b", 0, 0)?;
                need(size_ok([xn[0].saturating_add(pr), xn[1].saturating_add(pb), xn[2], xn[3]]), || {
                    txt!("pad: the output is too large")
                })?;
                // SAFETY: as above.
                tn(unsafe { g::ggml_pad(ctx, x.0, ci(pr)?, ci(pb)?, 0, 0) })?
            }
        }
        b"win" => {
            // TinyViT's window partition or its reverse: [D*E, C, B, A] with dims 1 and 2 swapped
            let mut q = [0i64; 4];
            for (k, v) in q.iter_mut().enumerate() {
                *v = l.int(b"q", k)?;
            }
            need(elems(q) == x.nel(), || txt!("win: [", q[0], ",", q[1], ",", q[2], ",", q[3], "] does not hold the input's values"))?;
            let xc = contig(ctx, x)?;
            // SAFETY: as above (a reshape of a contiguous tensor to the same number of values).
            let t = tn(unsafe { g::ggml_reshape_4d(ctx, xc.0, q[0], q[1], q[2], q[3]) })?;
            // SAFETY: as above.
            let p = tn(unsafe { g::ggml_permute(ctx, t.0, 0, 2, 1, 3) })?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_cont(ctx, p.0) })?
        }
        b"ln" => {
            // LayerNorm over ggml dim 0, then the scale and the optional bias
            need(l.inputs.len() >= 2, || txt!("ln: no scale"))?;
            let lw = b.get(l.input(1))?;
            need(can_repeat(lw, x) && lw.is_f32(), || txt!("ln: the scale does not fit the input"))?;
            if l.inputs.len() > 2 {
                let lb = b.get(l.input(2))?;
                need(can_repeat(lb, x) && lb.is_f32(), || txt!("ln: the bias does not fit the input"))?;
            }
            // ggml asserts eps >= 0 while COMPUTING, where it ends the process
            let eps = l.flt(b"e")?;
            need(eps.is_finite() && eps >= 0.0, || txt!("ln: epsilon ", eps))?;
            let xc = contig(ctx, x)?;
            // SAFETY: as above.
            let mut r = tn(unsafe { g::ggml_norm(ctx, xc.0, eps) })?;
            // SAFETY: as above.
            r = tn(unsafe { g::ggml_mul(ctx, r.0, lw.0) })?;
            if l.inputs.len() > 2 {
                let lb = b.get(l.input(2))?;
                // SAFETY: as above.
                r = tn(unsafe { g::ggml_add(ctx, r.0, lb.0) })?;
            }
            r
        }
        b"repeat" => {
            let mut q = [0i64; 4];
            for (k, v) in q.iter_mut().enumerate() {
                *v = l.int(b"q", k)?;
            }
            let whole = |k: usize| q[k].checked_rem(xn[k]) == Some(0);
            need(size_ok(q) && whole(0) && whole(1) && whole(2) && whole(3), || {
                txt!("repeat: [", q[0], ",", q[1], ",", q[2], ",", q[3], "] is not a whole repeat of the input")
            })?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_repeat_4d(ctx, x.0, q[0], q[1], q[2], q[3]) })?
        }
        b"sin" | b"cos" => {
            let xc = contig(ctx, x)?;
            // SAFETY: as above.
            tn(unsafe { if op == b"sin" { g::ggml_sin(ctx, xc.0) } else { g::ggml_cos(ctx, xc.0) } })?
        }
        // SAFETY: as above.
        b"abs" => tn(unsafe { g::ggml_abs(ctx, x.0) })?,
        b"pool" => {
            let kind = l.val(b"kind").ok_or(GraphError("MissingAttr"))?;
            let pop = if kind == b"max" { g::GGML_OP_POOL_MAX } else { g::GGML_OP_POOL_AVG };
            // optional symmetric padding (IM3: YOLOX's spatial pyramid); ggml's max pool skips padded cells
            let has_p = l.val(b"p").is_some();
            let pp0 = if has_p { attr(&l, b"p", 0, 0)? } else { 0 };
            let pp1 = if has_p { attr(&l, b"p", 1, 0)? } else { 0 };
            let pk0 = attr(&l, b"k", 0, 1)?;
            let pk1 = attr(&l, b"k", 1, 1)?;
            let ps0 = attr(&l, b"s", 0, 1)?;
            let ps1 = attr(&l, b"s", 1, 1)?;
            need(xn[0].saturating_add(2 * pp0) >= pk0 && xn[1].saturating_add(2 * pp1) >= pk1, || {
                txt!("pool: the window ", pk0, "x", pk1, " is larger than its input")
            })?;
            let mut xin = x;
            if l.val(b"ceil").is_some() {
                // ceil mode (IM6): zero-pad right and bottom so the last window fits
                let k0 = l.int(b"k", 0)?;
                let k1 = l.int(b"k", 1)?;
                let st0 = l.int(b"s", 0)?;
                let st1 = l.int(b"s", 1)?;
                let r0 = ci((st0 - xn[0].saturating_sub(k0).rem_euclid(st0)).rem_euclid(st0))?;
                let r1 = ci((st1 - xn[1].saturating_sub(k1).rem_euclid(st1)).rem_euclid(st1))?;
                if r0 > 0 || r1 > 0 {
                    let xc = contig(ctx, x)?;
                    // SAFETY: as above.
                    xin = tn(unsafe { g::ggml_pad(ctx, xc.0, r0, r1, 0, 0) })?;
                }
            }
            // SAFETY: as above.
            tn(unsafe {
                g::ggml_pool_2d(ctx, xin.0, pop, ci(pk0)?, ci(pk1)?, ci(ps0)?, ci(ps1)?, attr_f32(pp0), attr_f32(pp1))
            })?
        }
        b"resize" => {
            // to the width and height of another tensor (input 1) or to w, h, or by factors fw, fh; m is ggml's scale
            // mode with its flags
            let mode_i = l.int(b"m", 0)?;
            let base = mode_i & 0xFF;
            let anti = i64::from(g::GGML_SCALE_FLAG_ANTIALIAS);
            need(
                mode_i >= 0
                    && mode_i < 1 << 16
                    && base < i64::from(g::GGML_SCALE_MODE_COUNT)
                    && ((mode_i & anti) == 0 || base == i64::from(g::GGML_SCALE_MODE_BILINEAR)),
                || txt!("resize: mode ", mode_i, " is not one of ggml's"),
            )?;
            let mode = u32::try_from(mode_i).map_err(|_| GraphError("Overflow"))?;
            let (tw, th) = if l.inputs.len() > 1 {
                let rf = b.get(l.input(1))?;
                (rf.ne()[0], rf.ne()[1])
            } else if l.val(b"fw").is_some() {
                let tw = xn[0].saturating_mul(attr(&l, b"fw", 0, 1)?);
                let th = xn[1].saturating_mul(attr(&l, b"fh", 0, 1)?);
                (tw, th)
            } else {
                (l.int(b"w", 0)?, l.int(b"h", 0)?)
            };
            need(size_ok([tw, th, xn[2], xn[3]]), || txt!("resize: ", tw, "x", th, " is not a size"))?;
            let xc = contig(ctx, x)?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_interpolate(ctx, xc.0, tw, th, xn[2], xn[3], mode) })?
        }
        b"step2" => {
            // every second element along ggml dim a (0 columns, 1 rows) from offset o (IM3: YOLOX's Focus): a reshape that
            // splits the dim into (n/2, 2) and a view that keeps one of the two
            let a = l.int(b"a", 0)?;
            let o_i = l.int(b"o", 0)?;
            need((a == 0 || a == 1) && (o_i == 0 || o_i == 1), || txt!("step2: a=", a, " o=", o_i, " (each 0 or 1)"))?;
            let along = if a == 0 { xn[0] } else { xn[1] };
            need(along % 2 == 0, || txt!("step2: the ", if a == 0 { "columns" } else { "rows" }, " are odd"))?;
            let o = usize::try_from(o_i).unwrap_or(0);
            let xc = contig(ctx, x)?;
            let es = xc.esize();
            let [w_, h_, c2, c3] = xc.ne();
            let cn = c2.saturating_mul(c3);
            let (wu, hu) = (usize::try_from(w_).unwrap_or(0), usize::try_from(h_).unwrap_or(0));
            if a == 0 {
                // SAFETY: as above (2 * W/2 * H * C2*C3 values: W is even).
                let t = tn(unsafe { g::ggml_reshape_4d(ctx, xc.0, 2, w_ / 2, h_, cn) })?;
                // SAFETY: a view inside t.
                let v = tn(unsafe { g::ggml_view_4d(ctx, t.0, 1, w_ / 2, h_, cn, 2 * es, wu * es, wu * hu * es, o * es) })?;
                // SAFETY: as above.
                let c = tn(unsafe { g::ggml_cont(ctx, v.0) })?;
                // SAFETY: as above.
                tn(unsafe { g::ggml_reshape_4d(ctx, c.0, w_ / 2, h_, c2, c3) })?
            } else {
                // SAFETY: as above (W * 2 * H/2 * C2*C3 values: H is even).
                let t = tn(unsafe { g::ggml_reshape_4d(ctx, xc.0, w_, 2, h_ / 2, cn) })?;
                // SAFETY: a view inside t.
                let v = tn(unsafe {
                    g::ggml_view_4d(ctx, t.0, w_, 1, h_ / 2, cn, wu * es, 2 * wu * es, wu * hu * es, o * wu * es)
                })?;
                // SAFETY: as above.
                let c = tn(unsafe { g::ggml_cont(ctx, v.0) })?;
                // SAFETY: as above.
                tn(unsafe { g::ggml_reshape_4d(ctx, c.0, w_, h_ / 2, c2, c3) })?
            }
        }
        b"slice" => {
            // n elements from offset o along ggml dim d, the other dims whole (IM5)
            let d_i = l.int(b"d", 0)?;
            need((0..4).contains(&d_i), || txt!("slice: dimension ", d_i))?;
            let d = usize::try_from(d_i).unwrap_or(0);
            let mut o = l.int(b"o", 0)?;
            let n = l.int(b"n", 0)?;
            let xc = contig(ctx, x)?;
            let cn = xc.ne();
            if o < 0 {
                // -1: the last one
                o = o.saturating_add(cn[d]);
            }
            need(n >= 1 && o >= 0 && o <= cn[d].saturating_sub(n), || txt!("slice: ", n, " from ", o, " is not inside ", cn[d]))?;
            let mut ne = cn;
            ne[d] = n;
            let nb = xc.nb();
            let off = usize::try_from(o).unwrap_or(0).saturating_mul(nb[d]);
            // SAFETY: a view inside xc (checked above).
            let v = tn(unsafe { g::ggml_view_4d(ctx, xc.0, ne[0], ne[1], ne[2], ne[3], nb[1], nb[2], nb[3], off) })?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_cont(ctx, v.0) })?
        }
        b"embed" => {
            // rows of a table (x) for the token ids (input 1, I32): ONNX [1, N, D]
            need(l.inputs.len() >= 2, || txt!("embed: no ids"))?;
            let ids = b.get(l.input(1))?;
            need(ids.ty() == g::GGML_TYPE_I32 && ids.contiguous() && xn[2] == 1 && xn[3] == 1, || {
                txt!("embed: a table and I32 ids")
            })?;
            // every id the lookup reads is a row of the table: ggml asserts the range only while computing
            if let Some(bytes) = ids.data_copy() {
                for c in bytes.chunks_exact(4) {
                    let v = i32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
                    need(v >= 0 && i64::from(v) < xn[1], || txt!("embed: id ", v, " is not a row of the ", xn[1], "-row table"))?;
                }
            }
            // SAFETY: as above (ids is contiguous).
            let flat = tn(unsafe { g::ggml_reshape_1d(ctx, ids.0, ids.nel()) })?;
            // SAFETY: as above (a table of one plane, I32 ids of one row).
            let rows = tn(unsafe { g::ggml_get_rows(ctx, x.0, flat.0) })?;
            let rn = rows.ne();
            // SAFETY: as above.
            tn(unsafe { g::ggml_reshape_3d(ctx, rows.0, rn[0], rn[1], 1) })?
        }
        b"gap" => {
            need(xn[0] >= 1 && xn[1] >= 1 && xn[0] <= MAX_ATTR && xn[1] <= MAX_ATTR, || txt!("gap: the input is too large"))?;
            let (k0, k1) = (ci(xn[0])?, ci(xn[1])?);
            // SAFETY: as above.
            tn(unsafe { g::ggml_pool_2d(ctx, x.0, g::GGML_OP_POOL_AVG, k0, k1, k0, k1, 0.0, 0.0) })?
        }
        b"up" => {
            let f = attr(&l, b"f", 0, 1)?;
            let (uw, uh) = (xn[0].saturating_mul(f), xn[1].saturating_mul(f));
            need(size_ok([uw, uh, xn[2], xn[3]]), || txt!("up: the output is too large"))?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_interpolate(ctx, x.0, uw, uh, xn[2], xn[3], g::GGML_SCALE_MODE_NEAREST) })?
        }
        b"concat" => {
            let d_i = l.int(b"d", 0)?;
            need((0..4).contains(&d_i), || txt!("concat: dimension ", d_i))?;
            let d = usize::try_from(d_i).unwrap_or(0);
            let mut tot = xn[d];
            for i in 1..l.inputs.len() {
                let y = b.get(l.input(i))?;
                let yn = y.ne();
                for k in 0..4 {
                    need(k == d || yn[k] == xn[k], || txt!("concat: ", l.input(i), " differs outside dimension ", d_i))?;
                }
                need(y.ty() == x.ty(), || txt!("concat: ", l.input(i), " is of another type"))?;
                tot = tot.saturating_add(yn[d]);
            }
            let mut cne = xn;
            cne[d] = tot;
            need(size_ok(cne), || txt!("concat: the output is too large"))?;
            let dc = ci(d_i)?;
            let mut r = x;
            for i in 1..l.inputs.len() {
                let y = b.get(l.input(i))?;
                // SAFETY: as above (same type, same dims outside d).
                r = tn(unsafe { g::ggml_concat(ctx, r.0, y.0, dc) })?;
            }
            r
        }
        b"add" | b"sub" | b"mul" | b"div" => {
            need(l.inputs.len() >= 2, || txt!(op, ": one operand"))?;
            let y = b.get(l.input(1))?;
            need(can_repeat(y, x) && y.is_f32(), || txt!(op, ": ", l.input(1), " does not broadcast to ", l.input(0)))?;
            // SAFETY: as above (y broadcasts to x).
            tn(unsafe {
                match op {
                    b"add" => g::ggml_add(ctx, x.0, y.0),
                    b"sub" => g::ggml_sub(ctx, x.0, y.0),
                    b"mul" => g::ggml_mul(ctx, x.0, y.0),
                    _ => g::ggml_div(ctx, x.0, y.0),
                }
            })?
        }
        b"sb" => {
            let sv = l.flt(b"s")?;
            let bv = l.flt(b"b")?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_scale_bias(ctx, x.0, sv, bv) })?
        }
        b"clamp" => {
            let lo = l.flt(b"lo")?;
            let hi = l.flt(b"hi")?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_clamp(ctx, x.0, lo, hi) })?
        }
        // SAFETY (each of the six): a live tensor of the run.
        b"relu" => tn(unsafe { g::ggml_relu(ctx, x.0) })?,
        b"tanh" => tn(unsafe { g::ggml_tanh(ctx, x.0) })?,
        b"sigmoid" => tn(unsafe { g::ggml_sigmoid(ctx, x.0) })?,
        b"gelu" => tn(unsafe { g::ggml_gelu_erf(ctx, x.0) })?,
        b"sqr" => tn(unsafe { g::ggml_sqr(ctx, x.0) })?,
        b"sqrt" => tn(unsafe { g::ggml_sqrt(ctx, x.0) })?,
        b"hswish" | b"mean" | b"softmax" => {
            // ONNX HardSwish is ggml_hardswish; mean and softmax read a contiguous tensor
            let xc = contig(ctx, x)?;
            // SAFETY: as above.
            tn(unsafe {
                match op {
                    b"hswish" => g::ggml_hardswish(ctx, xc.0),
                    b"mean" => g::ggml_mean(ctx, xc.0),
                    _ => g::ggml_soft_max(ctx, xc.0),
                }
            })?
        }
        b"linear" => {
            need(l.inputs.len() >= 2, || txt!("linear: no weight"))?;
            let lw = b.get(l.input(1))?;
            let wn = lw.ne();
            need(can_mul_mat(lw, x), || txt!("linear: the weight's ", wn[0], " inputs are not the input's ", xn[0]))?;
            need(size_ok([wn[1], xn[1], xn[2], xn[3]]), || txt!("linear: the output is too large"))?;
            let xc = contig(ctx, x)?;
            // SAFETY: as above (ggml_can_mul_mat checked).
            tn(unsafe { g::ggml_mul_mat(ctx, lw.0, xc.0) })?
        }
        b"matmul" => {
            need(l.inputs.len() >= 2, || txt!("matmul: one operand"))?;
            let y = b.get(l.input(1))?;
            let yn = y.ne();
            // y transposed is [y.ne1, y.ne0, ...]: its rows are y's columns
            need(
                yn[1] == xn[0] && yn[2] > 0 && yn[3] > 0 && xn[2] % yn[2] == 0 && xn[3] % yn[3] == 0,
                || txt!("matmul: ", l.input(0), " and ", l.input(1), " do not multiply"),
            )?;
            need(size_ok([yn[0], xn[1], xn[2], xn[3]]), || txt!("matmul: the output is too large"))?;
            // SAFETY: as above.
            let yt = tn(unsafe { g::ggml_transpose(ctx, y.0) })?;
            // SAFETY: as above.
            let yc = tn(unsafe { g::ggml_cont(ctx, yt.0) })?;
            let xc = contig(ctx, x)?;
            // SAFETY: as above (the product's shapes checked).
            tn(unsafe { g::ggml_mul_mat(ctx, yc.0, xc.0) })?
        }
        b"permute" => {
            let rank = usize::from(b.rank_of(l.input(0)));
            need((1..=4).contains(&rank), || txt!("permute: rank ", rank))?;
            let mut ax: [c_int; 4] = [0, 1, 2, 3];
            let mut seen = [false; 4];
            for i in 0..rank {
                let p_i = l.int(b"p", i)?;
                let ok = usize::try_from(p_i).is_ok_and(|p| p < rank && !seen[p]);
                need(ok, || txt!("permute: axis ", p_i, " of a rank-", rank, " tensor"))?;
                let p = usize::try_from(p_i).unwrap_or(0);
                seen[p] = true;
                ax[rank - 1 - p] = ci(i64::try_from(rank - 1 - i).unwrap_or(0))?;
            }
            // SAFETY: as above (the axes are a permutation).
            let pm = tn(unsafe { g::ggml_permute(ctx, x.0, ax[0], ax[1], ax[2], ax[3]) })?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_cont(ctx, pm.0) })?
        }
        b"reshape" => {
            let ne = reshape_dims(b, &l, x)?;
            let have = x.nel();
            need(elems(ne) == have, || {
                txt!("reshape: [", ne[0], ",", ne[1], ",", ne[2], ",", ne[3], "] does not hold the input's ", have, " values")
            })?;
            let xc = contig(ctx, x)?;
            // SAFETY: as above (the same number of values, contiguous).
            tn(unsafe { g::ggml_reshape_4d(ctx, xc.0, ne[0], ne[1], ne[2], ne[3]) })?
        }
        b"heads" => {
            // x is ONNX [1, N, 3*h*d]: head i of q (0), k (1) or v (2) as ONNX [1, h, N, d]
            let h = l.int(b"h", 0)?;
            let d = l.int(b"d", 0)?;
            let which = l.int(b"i", 0)?;
            need(
                h >= 1 && d >= 1 && h <= MAX_ATTR && d <= MAX_ATTR && (0..=2).contains(&which),
                || txt!("heads: h=", h, " d=", d, " i=", which),
            )?;
            let xc = contig(ctx, x)?;
            let cn = xc.ne();
            if cn[2] != 1 || cn[3] != 1 || cn[0] != 3 * h * d {
                set_error(&txt!("heads: the input is not [1, N, 3*", h, "*", d, "]"));
                return fail("BadHeads");
            }
            let n = cn[1];
            // SAFETY: as above (3*h*d*N values).
            let t = tn(unsafe { g::ggml_reshape_4d(ctx, xc.0, d, h, 3, n) })?;
            let tb = t.nb();
            let off = usize::try_from(which).unwrap_or(0) * tb[2];
            // SAFETY: a view inside t.
            let v = tn(unsafe { g::ggml_view_3d(ctx, t.0, d, h, n, tb[1], tb[3], off) })?;
            // SAFETY: as above.
            let pm = tn(unsafe { g::ggml_permute(ctx, v.0, 0, 2, 1, 3) })?;
            // SAFETY: as above.
            tn(unsafe { g::ggml_cont(ctx, pm.0) })?
        }
        _ => {
            set_error(&txt!("op ", op, " is not one the runner knows"));
            return fail("UnknownOp");
        }
    };
    b.tensors.insert(l.out.to_vec(), r);
    let rk = l.int(b"r", 0)?;
    need((0..=5).contains(&rk), || txt!("rank ", rk))?;
    b.ranks.insert(l.out.to_vec(), u8::try_from(rk).unwrap_or(4));
    Ok(())
}

// ---- running --------------------------------------------------------------------------------------------------------------

/// A run's output: its values (f32), its shape in ggml order, the model's output rank, the run's milliseconds.
#[derive(Clone, Debug)]
pub struct Output {
    pub data: Vec<f32>,
    pub ne: [i64; 4],
    pub rank: u32,
    pub ms: f64,
}

struct Feed<'a> {
    name: &'a [u8],
    f: Option<&'a [f32]>,
    ids: Option<&'a [i32]>,
    ne: [i64; 4],
    rank: u8,
}

/// Runs a token-id model (stz.graph.input_kind = ids, IM5) on one sequence of ids.
pub fn run_ids(m: &Model, ids: &[i32], n_threads: c_int) -> R<Output> {
    let n = i64::try_from(ids.len()).map_err(|_| GraphError("InputSizeMismatch"))?;
    run_any(m, None, Some(ids), [1, n, 1, 1], n_threads)
}

/// Runs the model on one input tensor given in ONNX order [N, C, H, W] (data NCHW, row-major).
pub fn run(m: &Model, input: &[f32], dims: [i64; 4], n_threads: c_int) -> R<Output> {
    run_any(m, Some(input), None, dims, n_threads)
}

/// Runs a graph whose inputs have fixed dims (stz.graph.inputs, IM6), one array per input in the order the GGUF lists
/// them, each row-major in its ONNX shape.
pub fn run_inputs(m: &Model, data: &[&[f32]], n_threads: c_int) -> R<Output> {
    if m.inputs.is_empty() || data.len() != m.inputs.len() {
        set_error(&txt!("the graph takes ", m.inputs.len(), " inputs, ", data.len(), " were given"));
        return fail("InputSizeMismatch");
    }
    let mut feeds: Vec<Feed> = Vec::new();
    for (s, d) in m.inputs.iter().zip(data) {
        if d.len() != s.n {
            set_error(&txt!("input ", &s.pname[..], " wants ", s.n, " values, ", d.len(), " were given"));
            return fail("InputSizeMismatch");
        }
        feeds.push(Feed { name: &s.pname, f: Some(d), ids: None, ne: s.dims, rank: s.rank });
    }
    run_feeds(m, &feeds, n_threads)
}

fn run_any(m: &Model, input_f: Option<&[f32]>, input_ids: Option<&[i32]>, dims: [i64; 4], n_threads: c_int) -> R<Output> {
    let ne_in = [dims[3], dims[2], dims[1], dims[0]];
    let mut total: i64 = 1;
    for v in ne_in {
        if v < 1 {
            return fail("InputSizeMismatch");
        }
        total = total.checked_mul(v).ok_or(GraphError("InputSizeMismatch"))?;
    }
    let in_len = match (input_f, input_ids) {
        (Some(f), _) => f.len(),
        (None, Some(i)) => i.len(),
        (None, None) => 0,
    };
    if usize::try_from(total) != Ok(in_len) {
        return fail("InputSizeMismatch");
    }
    // a single input given its dims; a token-id sequence is rank 2
    let feed = match input_f {
        Some(f) => Feed { name: b"x", f: Some(f), ids: None, ne: ne_in, rank: 4 },
        None => Feed { name: b"x", f: None, ids: input_ids, ne: [total, 1, 1, 1], rank: 2 },
    };
    run_feeds(m, &[feed], n_threads)
}

/// The nodes and leaves ggml_build_forward_expand would give the graph of `out` (ggml_visit_parents_graph's count:
/// a tensor with no op and no PARAM flag is a leaf).
fn count_graph(out: Tn) -> (usize, usize) {
    let mut seen: HashSet<usize> = HashSet::new();
    let mut stack: Vec<*mut g::GgmlTensor> = vec![out.0];
    let (mut nodes, mut leaves) = (0usize, 0usize);
    while let Some(t) = stack.pop() {
        if !seen.insert(t.addr()) {
            continue;
        }
        // SAFETY: a live tensor of the run, or one its sources name.
        let (op, flags, src) = unsafe { ((*t).op, (*t).flags, (*t).src) };
        stack.extend(src.iter().copied().filter(|s| !s.is_null()));
        if op == g::GGML_OP_NONE && flags & TENSOR_FLAG_PARAM == 0 {
            leaves += 1;
        } else {
            nodes += 1;
        }
    }
    (nodes, leaves)
}

/// ggml's graph allocator, freed when dropped.
struct Gallocr(g::ggml_gallocr_t);

impl Drop for Gallocr {
    fn drop(&mut self) {
        // SAFETY: the allocator ggml_gallocr_new made, freed once.
        unsafe { g::ggml_gallocr_free(self.0) };
    }
}

#[allow(clippy::too_many_lines)]
fn run_feeds(m: &Model, feeds: &[Feed], n_threads: c_int) -> R<Output> {
    let t0 = Instant::now();
    let mut in_bytes: usize = 0;
    for f in feeds {
        let n = f.f.map_or(0, <[f32]>::len).max(f.ids.map_or(0, <[i32]>::len));
        in_bytes = n.checked_mul(4).and_then(|b| in_bytes.checked_add(b)).ok_or(OOM)?;
    }
    // SAFETY: ggml_tensor_overhead and ggml_graph_overhead_custom read constants.
    let (overhead, graph_bytes) = unsafe { (g::ggml_tensor_overhead(), g::ggml_graph_overhead_custom(MAX_NODES, false)) };
    let meta = Pool::new(overhead * MAX_NODES + graph_bytes + (1 << 20)).ok_or(OOM)?;
    let mctx = meta.ctx();
    // SAFETY: the pool's live context: its tensors get no data, the graph allocator places them (no_alloc, as the Zig).
    unsafe { ggml_set_no_alloc(mctx, true) };
    let in_pool = (overhead + 64)
        .checked_mul(feeds.len() + 4)
        .and_then(|x| x.checked_add(in_bytes))
        .and_then(|x| x.checked_add(4096))
        .ok_or(OOM)?;
    let dpool = Pool::new(in_pool).ok_or(OOM)?;
    let dctx = dpool.ctx();
    let mut b = Builder { m, ctx: mctx, tensors: HashMap::new(), ranks: HashMap::new() };
    for f in feeds {
        let xin = if let Some(input) = f.f {
            // SAFETY: the inputs' live context, sized for every input's values.
            let t = tn(unsafe { g::ggml_new_tensor_4d(dctx, g::GGML_TYPE_F32, f.ne[0], f.ne[1], f.ne[2], f.ne[3]) })?;
            let n = usize::try_from(t.nel()).unwrap_or(0).min(input.len());
            // SAFETY: t's data is nel f32, contiguous and aligned in the pool; n is at most nel.
            let d = unsafe { std::slice::from_raw_parts_mut((*t.0).data.cast::<f32>(), n) };
            d.copy_from_slice(&input[..n]);
            t
        } else {
            let ids = f.ids.unwrap_or(&[]);
            let n = i64::try_from(ids.len()).map_err(|_| OOM)?;
            // SAFETY: as above.
            let t = tn(unsafe { g::ggml_new_tensor_2d(dctx, g::GGML_TYPE_I32, n, 1) })?;
            // SAFETY: t's data is ids.len() i32, contiguous and aligned in the pool.
            let d = unsafe { std::slice::from_raw_parts_mut((*t.0).data.cast::<i32>(), ids.len()) };
            d.copy_from_slice(ids);
            t
        };
        b.tensors.insert(f.name.to_vec(), xin);
        b.ranks.insert(f.name.to_vec(), f.rank);
    }
    // SAFETY: the graph's live context.
    let pool_size = unsafe { g::ggml_get_mem_size(mctx) };
    for line in &m.lines {
        // room in the graph's pool for this line's tensors, the output's copy and the graph itself
        // SAFETY: as above.
        let used = unsafe { ggml_used_mem(mctx) };
        need(pool_size.saturating_sub(used) >= (LINE_TENSORS + 1) * overhead + graph_bytes, || {
            txt!("the program builds more tensors than a graph holds (", MAX_NODES, ")")
        })?;
        if let Err(e) = build(&mut b, line) {
            if last_error().is_empty() {
                set_error(&txt!("line failed (", e.0, "): ", &line[..]));
            }
            return Err(e);
        }
    }
    let Some(&out_t) = b.tensors.get(&m.output) else {
        set_error(&txt!("the output ", &m.output[..], " was not produced"));
        return fail("NoOutput");
    };
    need(out_t.is_f32(), || txt!("the output ", &m.output[..], " is not f32 values"))?;
    // SAFETY: the graph's live context and a live tensor.
    let out = tn(unsafe { g::ggml_cont(mctx, out_t.0) })?;
    // SAFETY: as above; the pool has room for the graph (checked before every line).
    let graph = unsafe { g::ggml_new_graph_custom(mctx, MAX_NODES, false) };
    if graph.is_null() {
        return Err(OOM);
    }
    let (nodes, leaves) = count_graph(out);
    need(nodes <= MAX_NODES && leaves <= MAX_NODES, || {
        txt!("the graph has ", nodes, " nodes and ", leaves, " leaves, past the ", MAX_NODES, " it holds")
    })?;
    // SAFETY: a graph of the live context and its output; its nodes and leaves fit (counted above).
    unsafe { g::ggml_build_forward_expand(graph, out.0) };
    // SAFETY: the CPU buffer type is a static of ggml's.
    let galloc = Gallocr(unsafe { g::ggml_gallocr_new(g::ggml_backend_cpu_buffer_type()) });
    if galloc.0.is_null() {
        return Err(OOM);
    }
    // SAFETY: the allocator and the graph, both live.
    if !crate::memory::lend(|| unsafe { g::ggml_gallocr_alloc_graph(galloc.0, graph) }) {
        set_error(b"the graph's buffers could not be allocated");
        return Err(OOM);
    }
    // STZ_OCR_POISON=1 fills the graph's buffer with NaN bytes before computing: an op that reads memory it never wrote
    // then answers NaN every time
    let poison = env_set("STZ_OCR_POISON");
    if poison {
        // SAFETY: the live graph.
        let n_nodes = unsafe { g::ggml_graph_n_nodes(graph) };
        for k in 0..n_nodes {
            // SAFETY: a node index of the live graph.
            let nd = unsafe { g::ggml_graph_node(graph, k) };
            // SAFETY: a live node; its buffer is the allocator's.
            let buffer = unsafe { (*nd).buffer };
            if !buffer.is_null() {
                // SAFETY: as above.
                unsafe { g::ggml_backend_buffer_clear(buffer, 0xFF) };
                break;
            }
        }
    }
    // (the plan + compute pair, as the rest of the tier computes)
    // SAFETY: the live graph; no thread pool (ggml makes one for the compute).
    let mut plan = unsafe { g::ggml_graph_plan(graph, n_threads, std::ptr::null_mut()) };
    let mut work: Vec<u8> = Vec::new();
    if plan.work_size > 0 {
        work.try_reserve_exact(plan.work_size).map_err(|_| OOM)?;
        work.resize(plan.work_size, if poison { 0xFF } else { 0 });
        plan.work_data = work.as_mut_ptr();
    }
    // SAFETY: the graph, allocated; the plan's work buffer, when it asks for one, is `work`, alive until the call returns.
    let st = crate::memory::lend(|| unsafe { g::ggml_graph_compute(graph, &raw mut plan) });
    if st != g::GGML_STATUS_SUCCESS {
        set_error(&txt!("the graph did not compute (status ", st, ")"));
        return fail("ComputeFailed");
    }
    let n_out = usize::try_from(out.nel()).unwrap_or(0);
    let mut data: Vec<f32> = Vec::new();
    data.try_reserve_exact(n_out).map_err(|_| OOM)?;
    // SAFETY: the output is a contiguous f32 tensor (checked above) of n_out values, computed in the graph's buffer.
    let bytes = unsafe { std::slice::from_raw_parts((*out.0).data.cast::<u8>(), n_out * 4) };
    data.extend(bytes.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])));
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(Output { data, ne: out.ne(), rank: m.output_rank, ms })
}

// ---- parity files ---------------------------------------------------------------------------------------------------------

/// A parity file: its values, its dims (ONNX order), its rank.
struct TensorFile {
    data: Vec<f32>,
    dims: [i64; 4],
}

/// Zig's name for a file system failure.
fn io_name(e: &std::io::Error) -> GraphError {
    use std::io::ErrorKind as K;
    GraphError(match e.kind() {
        K::NotFound => "FileNotFound",
        K::PermissionDenied => "AccessDenied",
        K::IsADirectory => "IsDir",
        K::NotADirectory => "NotDir",
        K::InvalidInput | K::InvalidFilename => "BadPathName",
        K::AlreadyExists => "PathAlreadyExists",
        K::OutOfMemory => "OutOfMemory",
        K::StorageFull => "NoSpaceLeft",
        K::FileTooLarge => "FileTooBig",
        _ => "Unexpected",
    })
}

/// A path's bytes as the system's path: on Windows the bytes must be UTF-8 (Zig's WTF-8 conversion refuses the rest).
pub(crate) fn os_path(p: &[u8]) -> R<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(p)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(p).map(PathBuf::from).map_err(|_| GraphError("InvalidWtf8"))
    }
}

pub(crate) fn io_err(e: std::io::Error) -> GraphError {
    io_name(&e)
}

/// "STZT", u32 rank, 4 x i64 dims, then f32 data; a file past 2^31 bytes is FileTooBig (Zig's readToEndAlloc limit).
fn read_tensor(path: &[u8]) -> R<TensorFile> {
    const LIMIT: u64 = 1 << 31;
    let p = os_path(path)?;
    let mut f = std::fs::File::open(&p).map_err(io_err)?;
    let len = f.metadata().map_err(io_err)?.len();
    if len > LIMIT {
        return fail("FileTooBig");
    }
    let mut bytes: Vec<u8> = Vec::new();
    bytes.try_reserve_exact(usize::try_from(len).map_err(|_| OOM)?).map_err(|_| OOM)?;
    f.read_to_end(&mut bytes).map_err(io_err)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > LIMIT {
        return fail("FileTooBig");
    }
    if bytes.len() < 40 || &bytes[..4] != b"STZT" {
        return fail("NotTensorFile");
    }
    let mut dims = [0i64; 4];
    for (i, d) in dims.iter_mut().enumerate() {
        let at = 8 + i * 8;
        let mut b8 = [0u8; 8];
        b8.copy_from_slice(&bytes[at..at + 8]);
        *d = i64::from_le_bytes(b8);
    }
    let n = (bytes.len() - 40) / 4;
    let mut data: Vec<f32> = Vec::new();
    data.try_reserve_exact(n).map_err(|_| OOM)?;
    data.extend(bytes[40..40 + n * 4].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
    Ok(TensorFile { data, dims })
}

/// The output in the same file shape: its dims in ONNX order, the ggml ne reversed over the rank.
fn write_tensor(path: &[u8], o: &Output) -> R<()> {
    let p = os_path(path)?;
    let mut f = std::fs::File::create(&p).map_err(io_err)?;
    let mut hdr = [0u8; 40];
    hdr[..4].copy_from_slice(b"STZT");
    hdr[4..8].copy_from_slice(&o.rank.to_le_bytes());
    let rank = usize::try_from(o.rank).unwrap_or(4).min(4);
    for i in 0..4 {
        let v: i64 = if i < rank { o.ne[rank - 1 - i] } else { 1 };
        hdr[8 + i * 8..16 + i * 8].copy_from_slice(&v.to_le_bytes());
    }
    f.write_all(&hdr).map_err(io_err)?;
    let mut body: Vec<u8> = Vec::new();
    body.try_reserve_exact(o.data.len() * 4).map_err(|_| OOM)?;
    for v in &o.data {
        body.extend_from_slice(&v.to_le_bytes());
    }
    f.write_all(&body).map_err(io_err)?;
    Ok(())
}

/// A parity run: the number of values, the largest and the mean absolute difference, the cosine, the run's
/// milliseconds, and the share of rows whose argmax agrees.
#[derive(Clone, Copy, Debug)]
pub struct Parity {
    pub n: usize,
    pub max_abs: f64,
    pub mean_abs: f64,
    pub cosine: f64,
    pub ms: f64,
    pub argmax_agree: f64,
}

/// usize to f64, as Zig's @floatFromInt: exact below 2^53, the nearest double above.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn dbl(n: usize) -> f64 {
    // a widening of the value's kind: Zig's @floatFromInt rounds the same way
    n as f64
}

/// i64 to f64, as Zig's @floatFromInt.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn dbl_i(n: i64) -> f64 {
    n as f64
}

/// Runs the model on a saved input (several files joined by ';' for a graph of fixed inputs, at most 8) and compares
/// its output with a saved expected tensor; when `out_path` is not empty the output is written there first.
pub fn parity(model_path: &[u8], in_path: &[u8], exp_path: &[u8], out_path: &[u8], n_threads: c_int) -> R<Parity> {
    clear_error();
    let m = load(model_path)?;
    let texp = read_tensor(exp_path)?;
    let mut tins: Vec<TensorFile> = Vec::new();
    for pth in in_path.split(|&c| c == b';') {
        if tins.len() >= 8 {
            return fail("InputSizeMismatch");
        }
        tins.push(read_tensor(pth)?);
    }
    let o = if m.inputs.is_empty() {
        let first = tins.first().ok_or(GraphError("InputSizeMismatch"))?;
        run(&m, &first.data, first.dims, n_threads)?
    } else {
        let datas: Vec<&[f32]> = tins.iter().map(|t| t.data.as_slice()).collect();
        run_inputs(&m, &datas, n_threads)?
    };
    if !out_path.is_empty() {
        write_tensor(out_path, &o)?;
    }
    if o.data.len() != texp.data.len() {
        set_error(&txt!("the output has ", o.data.len(), " values, the expected ", texp.data.len()));
        return fail("ShapeMismatch");
    }
    let (mut max_abs, mut sum_abs, mut dot, mut na, mut nb) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for (&a, &e) in o.data.iter().zip(&texp.data) {
        let (a, e) = (f64::from(a), f64::from(e));
        let d = (a - e).abs();
        if d > max_abs {
            max_abs = d;
        }
        sum_abs += d;
        dot += a * e;
        na += a * a;
        nb += e * e;
    }
    let n = o.data.len();
    // for a classifier or recogniser output (rows of probabilities over ne0), the share of rows whose argmax agrees
    let mut agree = 1.0f64;
    let row = usize::try_from(o.ne[0]).unwrap_or(0);
    if row > 1 && n % row == 0 && n / row >= 1 {
        let rows = n / row;
        let mut ok = 0usize;
        for ri in 0..rows {
            let (mut ia, mut ie) = (0usize, 0usize);
            for j in 1..row {
                if o.data[ri * row + j] > o.data[ri * row + ia] {
                    ia = j;
                }
                if texp.data[ri * row + j] > texp.data[ri * row + ie] {
                    ie = j;
                }
            }
            if ia == ie {
                ok += 1;
            }
        }
        agree = dbl(ok) / dbl(rows);
    }
    let cosine = if na > 0.0 && nb > 0.0 { dot / (na.sqrt() * nb.sqrt()) } else { 0.0 };
    Ok(Parity { n, max_abs, mean_abs: sum_abs / dbl(n), cosine, ms: o.ms, argmax_agree: agree })
}

/// What a graph file is: its kind, its number of program lines, of constants (the c<N> tensors) and of their values.
#[derive(Clone, Debug)]
pub struct Info {
    pub ops: usize,
    pub consts: usize,
    pub params: usize,
    pub kind: Vec<u8>,
}

pub fn info(model_path: &[u8]) -> R<Info> {
    clear_error();
    let m = load(model_path)?;
    let (mut params, mut nconst) = (0usize, 0usize);
    let w = m.wctx_ptr();
    // SAFETY: the model's live weights context.
    let mut t = unsafe { g::ggml_get_first_tensor(w) };
    while !t.is_null() {
        // (gguf keeps the whole data blob as one more tensor; the constants are the c<N> ones)
        // SAFETY: a tensor of the live context.
        let first: c_char = unsafe { (*t).name[0] };
        if u8::try_from(first).ok() == Some(b'c') {
            // SAFETY: as above.
            let n = unsafe { g::ggml_nelements(t) };
            params = params.saturating_add(usize::try_from(n).unwrap_or(0));
            nconst += 1;
        }
        // SAFETY: as above.
        t = unsafe { g::ggml_get_next_tensor(w, t) };
    }
    Ok(Info { ops: m.lines.len(), consts: nconst, params, kind: m.kind.clone() })
}

// ---- the fuzzer's door ----------------------------------------------------------------------------------------------------

/// SECURITY-MODELDATA-01c: load a graph model (through the digest gate) and run it once, on zeros of the inputs it
/// declares, else on the token ids 0..n_ids-1 when n_ids > 0, else on a grey image w x h. 1 it ran, 0 it was refused
/// (stz_graph_probe_error says why). A file that lies must answer 0 here, never end the process.
///
/// # Safety
/// `path` is a C string, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stz_graph_probe(path: *const c_char, w: c_int, h: c_int, n_ids: c_int) -> c_int {
    clear_error();
    if path.is_null() {
        return 0;
    }
    // SAFETY: a C string, as this function's contract says.
    let p = unsafe { CStr::from_ptr(path) }.to_bytes();
    c_int::from(probe(p, w, h, n_ids).is_some())
}

fn zeros(n: usize, v: f32) -> Option<Vec<f32>> {
    let mut x: Vec<f32> = Vec::new();
    x.try_reserve_exact(n).ok()?;
    x.resize(n, v);
    Some(x)
}

fn probe(p: &[u8], w: c_int, h: c_int, n_ids: c_int) -> Option<()> {
    let m = load(p).ok()?;
    if !m.inputs.is_empty() {
        let n = m.inputs.len().min(8);
        let mut bufs: Vec<Vec<f32>> = Vec::new();
        for s in &m.inputs[..n] {
            bufs.push(zeros(s.n, 0.0)?);
        }
        let views: Vec<&[f32]> = bufs.iter().map(Vec::as_slice).collect();
        return run_inputs(&m, &views, 2).ok().map(|_| ());
    }
    if n_ids > 0 {
        let ids: Vec<i32> = (0..n_ids).collect();
        return run_ids(&m, &ids, 2).ok().map(|_| ());
    }
    if w < 1 || h < 1 {
        return None;
    }
    let (wu, hu) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
    let img = zeros(wu.checked_mul(hu)?.checked_mul(3)?, 0.5)?;
    run(&m, &img, [1, 3, i64::from(h), i64::from(w)], 2).ok().map(|_| ())
}

static PROBE_ERR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The reason of the last refusal (the fuzzer's log), whole, as a C string: valid until the next call.
#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_probe_error() -> *const c_char {
    let mut e = last_error();
    if let Some(z) = e.iter().position(|&c| c == 0) {
        e.truncate(z);
    }
    e.push(0);
    let mut slot = PROBE_ERR.lock().unwrap_or_else(PoisonError::into_inner);
    *slot = e;
    slot.as_ptr().cast::<c_char>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_parse_as_the_zig_reads_them() {
        let _serial = crate::ocr_error::serial();
        let l = parse(b"t1=conv(x,c0;s=2,2;p=1,1;dw=0;r=4)").expect("a line");
        assert_eq!((l.out, l.op), (&b"t1"[..], &b"conv"[..]));
        assert_eq!(l.inputs, vec![&b"x"[..], &b"c0"[..]]);
        assert_eq!(l.int(b"s", 1), Ok(2));
        assert_eq!(l.int(b"s", 2), Err(GraphError("MissingAttr")));
        assert_eq!(l.int(b"q", 0), Err(GraphError("MissingAttr")));
        assert_eq!(l.int(b"r", 0), Ok(4));
        assert!(parse(b"y=relu(x;r=4").is_err());
        assert!(parse(b"y relu(x)").is_err());
        assert_eq!(parse(b"y=relu(,x,;r=4)").map(|l| l.inputs.len()), Ok(1));
        assert!(parse(b"y=add(a,b,c,d,e,f,g,h,i;r=4)").is_err());
        let s = parse(b"y=sb(x;s=2;b=1e-05;r=4)").expect("a line");
        assert_eq!(s.flt(b"b"), Ok(1e-5));
        let bad = parse(b"y=sb(x;s=2x)").expect("a line");
        assert_eq!(bad.flt(b"s"), Err(GraphError("InvalidCharacter")));
    }

    #[test]
    fn input_specs_and_output_parts() {
        let _serial = crate::ocr_error::serial();
        let s = in_spec(b"x:4:a:1,3,48,192").expect("a spec");
        assert_eq!((s.rank, s.dims, s.n), (4, [192, 48, 3, 1], 27648));
        let five = in_spec(b"x1:5:b:1,2,3,4,5").expect("a spec");
        assert_eq!((five.dims, five.n), ([5, 4, 3, 2], 120));
        assert_eq!(in_spec(b"x:4:a:1,0").map(|s| s.n), Err(GraphError("BadInputs")));
        assert_eq!(in_spec(b"x:4:a:1,1,1,1,1,1").map(|s| s.n), Err(GraphError("BadInputs")));
        assert_eq!(in_spec(b"x:400:a:1").map(|s| s.n), Err(GraphError("Overflow")));
        assert_eq!(in_spec(b"x:4").map(|s| s.n), Err(GraphError("BadInputs")));
        assert_eq!(in_spec(b"x:four:a:1").map(|s| s.n), Err(GraphError("InvalidCharacter")));
        let p = out_part(b"masks:a:256").expect("a part");
        assert_eq!((p.name, p.n), (b"masks:a".to_vec(), 256));
        assert_eq!(out_part(b"none").map(|p| p.n), Err(GraphError("BadOutputs")));
    }

    #[test]
    fn sizes_and_sentences() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(elems([2, 3, 1, 1]), 6);
        assert_eq!(elems([2, 0, 1, 1]), -1);
        assert_eq!(elems([1 << 20, 1 << 9, 1, 1]), -1);
        assert_eq!(txt!("ln: epsilon ", -0.5f32), b"ln: epsilon -0.5".to_vec());
        assert_eq!(txt!("ln: epsilon ", f32::NAN), b"ln: epsilon nan".to_vec());
        assert_eq!(txt!("ln: epsilon ", f32::NEG_INFINITY), b"ln: epsilon -inf".to_vec());
        assert_eq!(txt!("ln: epsilon ", 0.00001f32), b"ln: epsilon 0.00001".to_vec());
        // 3 + 0 - 1*(2-1) - 1 = 1: a 2-wide kernel over 3 columns at stride 1 gives 1/1 + 1 = 2 outputs
        assert_eq!(conv_span(3, 0, 1, 2), 1);
        assert_eq!(conv_span(1, 0, 1, 3), -2);
        // x + 2p saturates at i64::MAX, then the last - 1
        assert_eq!(conv_span(i64::MAX, 1, 1, 1), i64::MAX - 1);
    }
}
