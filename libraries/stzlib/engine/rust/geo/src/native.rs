//! The 77 natives of the group written by hand, ported from engine/src/ring_bridge_geo.zig: every name that takes a
//! list or answers one, since stz_seam reads numbers, texts and handles only and answers no list. Each reads its
//! arguments through `stz_seam::call` like a generated native -- the count is checked, a refusal names the native --
//! reads a list through the host's own callbacks (haro vm/src/native.zig, HostApi), and builds its answer list after
//! the call, through list_new, list_push_num, list_push_str and list_push_list.
//!
//! THE SHAPES THE BRIDGE READS, and what each refuses here where the Zig read it as 0 or as nothing:
//!   * a list of numbers (readPoints, readF64s): every item a number; a text, a list or nothing is refused. The
//!     lists a field's values travel in (a process's intensity surface, a vector field's u and v) take the empty
//!     text "" too, read as 0 as the Zig reads it, since a field writes an unknown value as "".
//!   * a field's values (readValues): a number is a value, anything else is "not known" (NaN), as the Zig reads it;
//!     an unknown value comes back as "".
//!   * a projection: eleven numbers or more, the first a whole number; a kind outside the table, or fewer than
//!     eleven numbers, answers the empty answer as in the Zig.
//!   * a grid: six numbers or more; nx and ny whole numbers (a negative one or NaN is 0, so no grid, as in the Zig).
//!   * rings: a list of lists of numbers; an empty list is "no rings", as in the Zig.
//!   * a count read with argUsize or argU64: a whole number; a negative one is 0, as in the Zig.
//! Every argument is read before anything is computed, so a value of the wrong kind is refused whatever the others
//! are.

use crate::geo_distortion as gdi;
use crate::geo_field::{self as gf, Grid, Kernel};
use crate::geo_furniture as gfu;
use crate::geo_geodesy::{self as gg, Ellipsoid};
use crate::geo_interp::{self as gi, Bin as VBin, Model, Variogram};
use crate::geo_process::{self as gpr, Process, Stat};
use crate::geo_projection::{self as gp, Kind, Pieces, Projection};
use crate::geo_stats::{self as gs, Window};
use crate::zig::ff;
use std::f64::consts::PI;
use std::ffi::{c_int, c_void};
use stz_seam::{
    Answer, Args, HostApi, Refusal, RppList, RppVal, TAG_INT, TAG_LIST, TAG_NIL, TAG_NUM, TAG_STR, call, exact_i64, exact_u64,
    host,
};

// ---- the answer ---------------------------------------------------------------------------------------------------

/// What a hand-written native answers.
pub enum Out {
    Num(f64),
    Text(Vec<u8>),
    /// a flat list of numbers
    Nums(Vec<f64>),
    /// a flat list of a field's values: NaN comes back as "", the value the library's own no-data already is
    Values(Vec<f64>),
    /// a list of lists, each a list of numbers, or of values when its flag is set
    Nested(Vec<(Vec<f64>, bool)>),
}

fn empty() -> Out {
    Out::Nums(Vec::new())
}

fn pieces(p: &Pieces) -> Out {
    Out::Nested(p.lists().into_iter().map(|l| (l, false)).collect())
}

/// An empty text needs a pointer and no byte.
static NOTHING: [u8; 1] = [0];

/// # Safety
/// `h` is Haro's table, and the call that answers is still running.
unsafe fn push_flat(h: &HostApi, list: RppList, v: &[f64], values: bool) {
    for &x in v {
        if values && x.is_nan() {
            // SAFETY: list_push_str copies no byte of an empty text; the list is the one this native is building.
            unsafe { (h.list_push_str)(list, NOTHING.as_ptr(), 0) };
        } else {
            // SAFETY: list_push_num is Haro's, given the list this native is building.
            unsafe { (h.list_push_num)(list, x) };
        }
    }
}

/// Writes the list answer into `out`, which holds a finished answer; leaves `out` as it is when the host cannot make
/// a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, ans: &Out) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    match ans {
        // SAFETY: the list was made just above, in this call.
        Out::Nums(v) => unsafe { push_flat(h, list, v, false) },
        // SAFETY: as above.
        Out::Values(v) => unsafe { push_flat(h, list, v, true) },
        Out::Nested(rows) => {
            for (row, values) in rows {
                // SAFETY: as above, for the row's own list.
                let inner = unsafe { (h.list_new)() };
                if inner.is_null() {
                    continue;
                }
                // SAFETY: as above.
                unsafe { push_flat(h, inner, row, *values) };
                // SAFETY: list_push_list moves the row's reference into the outer list; `inner` is not touched after.
                unsafe { (h.list_push_list)(list, inner) };
            }
        }
        Out::Num(_) | Out::Text(_) => {}
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

// ---- the arguments ------------------------------------------------------------------------------------------------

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

/// One call's arguments: the seam's readers, and the list readers this group needs.
pub struct L<'a, 'b> {
    a: &'a Args<'b>,
    vals: &'a [RppVal],
}

/// How an item of a number list that is not a number is read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lenient {
    /// refused
    No,
    /// the empty text "" is 0, as the Zig reads every text
    EmptyIsZero,
    /// anything but a number is NaN, as readValues reads it
    NanForOthers,
}

impl L<'_, '_> {
    fn refuse(&self, t: String) -> Refusal {
        self.a.refuse(t)
    }

    fn num(&self, k: usize) -> Result<f64, Refusal> {
        self.a.f64(k)
    }

    fn i64(&self, k: usize) -> Result<i64, Refusal> {
        self.a.i64(k)
    }

    fn val(&self, k: usize) -> Result<RppVal, Refusal> {
        k.checked_sub(1).and_then(|i| self.vals.get(i)).copied().ok_or_else(|| self.refuse(format!("argument {k} is missing")))
    }

    /// argUsize and argU64: a whole number, a negative one being 0 as the bridge reads it; a fraction, NaN, an
    /// infinity or a number past 2^64 is refused (the Zig truncates a fraction and stops the host on the rest).
    fn count(&self, k: usize) -> Result<u64, Refusal> {
        let v = self.val(k)?;
        match v.tag {
            TAG_INT => Ok(u64::try_from(v.bits.cast_signed()).unwrap_or(0)),
            TAG_NUM => {
                let f = f64::from_bits(v.bits);
                if f.is_finite() && f.fract() != 0.0 {
                    return Err(self.refuse(format!("argument {k} is {f}, which is no whole number")));
                }
                if !f.is_finite() {
                    return Err(self.refuse(format!("argument {k} is {f}, and a whole number is wanted")));
                }
                if f < 0.0 {
                    return Ok(0);
                }
                exact_u64(f).ok_or_else(|| self.refuse(format!("argument {k} is {f}, past the largest count")))
            }
            t => Err(self.refuse(format!("argument {k} is {} where a number is wanted", kind(t)))),
        }
    }

    fn size(&self, k: usize) -> Result<usize, Refusal> {
        let n = self.count(k)?;
        usize::try_from(n).map_err(|_| self.refuse(format!("argument {k} is {n}, past the largest size")))
    }

    fn list(&self, k: usize) -> Result<RppList, Refusal> {
        let v = self.val(k)?;
        if v.tag != TAG_LIST {
            return Err(self.refuse(format!("argument {k} is {} where a list is wanted", kind(v.tag))));
        }
        let addr = usize::try_from(v.bits).map_err(|_| self.refuse(format!("argument {k} is a list this machine cannot address")))?;
        Ok(std::ptr::with_exposed_provenance_mut::<c_void>(addr))
    }

    fn host(&self) -> Result<&'static HostApi, Refusal> {
        host().ok_or_else(|| self.refuse(String::from("no host: rpp_init has not run")))
    }

    fn numbers_in(&self, list: RppList, what: &str, how: Lenient) -> Result<Vec<f64>, Refusal> {
        let h = self.host()?;
        // SAFETY: list_len is Haro's; the list is lent for the call (native.zig: a list argument is BORROWED).
        let n = unsafe { (h.list_len)(list) };
        let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
        for i in 1..=n {
            // SAFETY: as above; i is 1-based and inside the list, as list_len counts.
            let tag = unsafe { (h.list_tag)(list, i) };
            if tag == TAG_INT || tag == TAG_NUM {
                // SAFETY: as above.
                out.push(unsafe { (h.list_num)(list, i) });
                continue;
            }
            match how {
                Lenient::NanForOthers => out.push(f64::NAN),
                Lenient::EmptyIsZero if tag == TAG_STR && self.empty_text(h, list, i) => out.push(0.0),
                _ => {
                    return Err(self.refuse(format!("{what}, item {i}, is {} where a number is wanted", kind(tag))));
                }
            }
        }
        Ok(out)
    }

    fn empty_text(&self, h: &HostApi, list: RppList, i: u32) -> bool {
        let mut len: u32 = 0;
        // SAFETY: list_str is Haro's; it writes the text's length and answers its bytes, lent for the call.
        let _ = unsafe { (h.list_str)(list, i, &mut len) };
        len == 0
    }

    /// readPoints: a list of numbers
    fn numbers(&self, k: usize) -> Result<Vec<f64>, Refusal> {
        let l = self.list(k)?;
        self.numbers_in(l, &format!("argument {k}"), Lenient::No)
    }

    /// readPoints over a field's values: numbers, and "" read as 0
    fn field_numbers(&self, k: usize) -> Result<Vec<f64>, Refusal> {
        let l = self.list(k)?;
        self.numbers_in(l, &format!("argument {k}"), Lenient::EmptyIsZero)
    }

    /// readValues: a number is a value, anything else is not known (NaN)
    fn values(&self, k: usize) -> Result<Vec<f64>, Refusal> {
        let l = self.list(k)?;
        self.numbers_in(l, &format!("argument {k}"), Lenient::NanForOthers)
    }

    /// the lists of a list, each read by `read`
    fn lists_in<T>(&self, k: usize, read: impl Fn(RppList, &str) -> Result<T, Refusal>) -> Result<Vec<T>, Refusal> {
        let l = self.list(k)?;
        let h = self.host()?;
        // SAFETY: as in numbers_in.
        let n = unsafe { (h.list_len)(l) };
        let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
        for i in 1..=n {
            // SAFETY: as in numbers_in.
            let tag = unsafe { (h.list_tag)(l, i) };
            if tag != TAG_LIST {
                return Err(self.refuse(format!("argument {k}, item {i}, is {} where a list is wanted", kind(tag))));
            }
            // SAFETY: list_list is Haro's; item i is a list, lent with its parent for the call.
            let inner = unsafe { (h.list_list)(l, i) };
            if inner.is_null() {
                return Err(self.refuse(format!("argument {k}, item {i}, could not be read as a list")));
            }
            out.push(read(inner, &format!("argument {k}, item {i}"))?);
        }
        Ok(out)
    }

    /// the lists of a lent list, each read by `read` (an item that is no list is refused, as lists_in refuses it)
    fn sublists_in<T>(&self, l: RppList, what: &str, read: &dyn Fn(RppList, &str) -> Result<T, Refusal>) -> Result<Vec<T>, Refusal> {
        let h = self.host()?;
        // SAFETY: as in numbers_in.
        let n = unsafe { (h.list_len)(l) };
        let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
        for i in 1..=n {
            // SAFETY: as in numbers_in.
            let tag = unsafe { (h.list_tag)(l, i) };
            if tag != TAG_LIST {
                return Err(self.refuse(format!("{what}, item {i}, is {} where a list is wanted", kind(tag))));
            }
            // SAFETY: list_list is Haro's; item i is a list, lent with its parent for the call.
            let inner = unsafe { (h.list_list)(l, i) };
            if inner.is_null() {
                return Err(self.refuse(format!("{what}, item {i}, could not be read as a list")));
            }
            out.push(read(inner, &format!("{what}, item {i}"))?);
        }
        Ok(out)
    }

    /// readRings: a list of lists of numbers; an empty list is no rings
    fn rings(&self, k: usize) -> Result<Option<Vec<Vec<f64>>>, Refusal> {
        let r = self.lists_in(k, |l, what| self.numbers_in(l, what, Lenient::No))?;
        Ok(if r.is_empty() { None } else { Some(r) })
    }

    /// a list item read with @intFromFloat into i64: a whole number inside i64's range, refused otherwise
    fn whole_item(&self, x: f64, what: &str) -> Result<i64, Refusal> {
        if x.is_finite() && x.fract() != 0.0 {
            return Err(self.refuse(format!("{what} is {x}, which is no whole number")));
        }
        exact_i64(x).ok_or_else(|| self.refuse(format!("{what} is {x}, outside the range of a 64-bit integer")))
    }

    /// a list item read with @intFromFloat(@max(x, 0)) into usize: NaN and a negative number are 0, as Zig's @max
    /// makes them; a fraction, an infinity or a number past 2^64 is refused
    fn size_item(&self, x: f64, what: &str) -> Result<usize, Refusal> {
        if x.is_nan() || x < 0.0 {
            return Ok(0);
        }
        if x.is_finite() && x.fract() != 0.0 {
            return Err(self.refuse(format!("{what} is {x}, which is no whole number")));
        }
        exact_u64(x)
            .and_then(|u| usize::try_from(u).ok())
            .ok_or_else(|| self.refuse(format!("{what} is {x}, past the largest size")))
    }

    /// readProjection: eleven numbers, angles in degrees; None for a short list or a kind outside the table
    fn projection(&self, k: usize) -> Result<Option<Projection>, Refusal> {
        let v = self.numbers(k)?;
        if v.len() < 11 {
            return Ok(None);
        }
        let ki = self.whole_item(v[0], &format!("argument {k}, the projection's kind,"))?;
        let Some(kd) = usize::try_from(ki).ok().and_then(Kind::at) else {
            return Ok(None);
        };
        let mut pr = Projection::from_kind(kd);
        let deg = PI / 180.0;
        pr.rot = [v[1] * deg, v[2] * deg, v[3] * deg];
        pr.par = [v[4] * deg, v[5] * deg];
        pr.scale = v[6];
        pr.tx = v[7];
        pr.ty = v[8];
        pr.clip_angle = v[9] * deg;
        pr.precision = v[10];
        Ok(Some(pr))
    }

    /// readGrid: [lon0, lat0, dlon, dlat, nx, ny]; None for a short list, fewer than 2 nodes a side, or more than
    /// forty million nodes
    fn grid(&self, k: usize) -> Result<Option<Grid>, Refusal> {
        let v = self.numbers(k)?;
        if v.len() < 6 {
            return Ok(None);
        }
        let nx = self.size_item(v[4], &format!("argument {k}, nx,"))?;
        let ny = self.size_item(v[5], &format!("argument {k}, ny,"))?;
        if nx < 2 || ny < 2 || nx * ny > 40_000_000 {
            return Ok(None);
        }
        Ok(Some(Grid { lon0: v[0], lat0: v[1], dlon: v[2], dlat: v[3], nx, ny }))
    }

    /// readWindow: the rings and the box [lon0, lat0, lon1, lat1]; None for no rings or a short box
    fn window(&self, rk: usize, bk: usize) -> Result<Option<Window>, Refusal> {
        let rings = self.rings(rk)?;
        let bx = self.numbers(bk)?;
        let Some(rings) = rings else {
            return Ok(None);
        };
        if bx.len() < 4 {
            return Ok(None);
        }
        Ok(Some(Window { rings, bbox: [bx[0], bx[1], bx[2], bx[3]] }))
    }

    /// readVariogram: [model, nugget, sill, rangeKm, rss]; None for a short list or a model past the three
    fn variogram(&self, k: usize) -> Result<Option<Variogram>, Refusal> {
        let v = self.numbers(k)?;
        if v.len() < 4 {
            return Ok(None);
        }
        let mi = self.whole_item(v[0], &format!("argument {k}, the model,"))?;
        let Some(model) = Model::at(mi) else {
            return Ok(None);
        };
        Ok(Some(Variogram { model, nugget: v[1], sill: v[2], range_km: v[3], rss: if v.len() > 4 { v[4] } else { 0.0 } }))
    }

    /// readBins: [[h, gamma, pairs], ...]; None for an empty list
    fn bins(&self, k: usize) -> Result<Option<Vec<VBin>>, Refusal> {
        let rows = self.lists_in(k, |l, what| {
            let v = self.numbers_in(l, what, Lenient::No)?;
            Ok(VBin {
                h_km: if v.is_empty() { 0.0 } else { v[0] },
                gamma: if v.len() > 1 { v[1] } else { 0.0 },
                pairs: if v.len() > 2 { self.size_item(v[2], &format!("{what}, its pairs,"))? } else { 0 },
            })
        })?;
        Ok(if rows.is_empty() { None } else { Some(rows) })
    }

    fn ellipsoid(&self, k: usize) -> Result<Ellipsoid, Refusal> {
        Ok(Ellipsoid { a: self.num(k)?, f: self.num(k + 1)? })
    }

    /// readProcess: the kind (a count; past the seven, Poisson, as the Zig reads it) and three numbers
    fn process(&self, k: usize) -> Result<Process, Refusal> {
        let ki = self.count(k)?;
        let kind = usize::try_from(ki).ok().and_then(gpr::Kind::at).unwrap_or(gpr::Kind::Poisson);
        Ok(Process { kind, a: self.num(k + 1)?, b: self.num(k + 2)?, c: self.num(k + 3)? })
    }
}

/// A buffer of `len` doubles reserved and not touched, or None when it cannot be had, as Zig's alloc fails.
fn reserve(len: usize) -> Option<Vec<f64>> {
    let mut v: Vec<f64> = Vec::new();
    v.try_reserve_exact(len).ok()?;
    Some(v)
}

/// Runs one hand-written native: the count is checked, the body reads the rest and answers, and a list answer is
/// built after the call.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn run(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    n: usize,
    body: impl FnOnce(&L) -> Result<Out, Refusal>,
) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    let mut list: Option<Out> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            a.expect(n)?;
            let l = L { a, vals };
            match body(&l)? {
                Out::Num(x) => Ok(Answer::Num(x)),
                Out::Text(t) => Ok(Answer::Text(t)),
                other => {
                    list = Some(other);
                    Ok(Answer::Nil)
                }
            }
        })
    };
    if rc == 0
        && let Some(ans) = list
    {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_list(out, &ans) };
    }
    rc
}

macro_rules! native {
    ($fname:ident, $name:literal, $argc:literal, |$l:ident| $body:block) => {
        /// # Safety
        /// `args`, `argc` and `out` are as Haro passes them to every native.
        pub unsafe extern "C" fn $fname(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
            // SAFETY: as this function's contract says.
            unsafe { run($name, args, argc, out, $argc, |$l: &L| -> Result<Out, Refusal> { $body }) }
        }
    };
}

fn b(x: bool) -> f64 {
    if x { 1.0 } else { 0.0 }
}

// ---- the scalar names declared in seam.decl that need a word of adaptation ----------------------------------------

pub fn kind_count() -> usize {
    Kind::count()
}

/// the projection's name, or "" past the table
pub fn kind_name(i: i64) -> String {
    usize::try_from(i).ok().and_then(Kind::at).map(|k| k.name().to_string()).unwrap_or_default()
}

pub fn ellipsoid_count() -> usize {
    gg::TABLE.len()
}

/// the ellipsoid's name, 1-based, or "" outside the table (a negative index is argUsize's 0)
pub fn ellipsoid_name(i: i64) -> String {
    if i < 1 {
        return String::new();
    }
    usize::try_from(i - 1).ok().and_then(|j| gg::TABLE.get(j)).map(|n| n.name.to_string()).unwrap_or_default()
}

pub fn meridian_arc(a: f64, f: f64, lat: f64) -> f64 {
    gg::meridian_arc(Ellipsoid { a, f }, lat)
}

pub fn latitude_at_arc(a: f64, f: f64, m: f64) -> f64 {
    gg::inverse_meridian_arc(Ellipsoid { a, f }, m)
}

pub fn parallel_length(a: f64, f: f64, lat: f64) -> f64 {
    gg::parallel_length(Ellipsoid { a, f }, lat)
}

pub fn process_count() -> i64 {
    7
}

/// the process's name, 1-based, or "" outside the seven
pub fn process_name(i: i64) -> String {
    if !(1..=7).contains(&i) {
        return String::new();
    }
    usize::try_from(i - 1).ok().and_then(gpr::Kind::at).map(|k| k.name().to_string()).unwrap_or_default()
}

/// a Poisson count drawn with the seed (argU64: a negative seed is 0)
pub fn poisson_count(lambda: f64, seed: i64) -> usize {
    let mut rnd = crate::zig::Prng::init(u64::try_from(seed).unwrap_or(0));
    gpr::poisson_count(&mut rnd, lambda)
}

pub fn solar_elevation(lat: f64, lon: f64, at_lon: f64, at_lat: f64) -> f64 {
    let sx = gfu::Sun { lat, lon, declination: lat, equation_of_time: 0.0 };
    gfu::solar_elevation(sx, at_lon, at_lat)
}

pub fn holes_dropped() -> u32 {
    gp::holes_dropped()
}

// ---- GE0: the sphere ----------------------------------------------------------------------------------------------

native!(project, "stzenginegeoproject", 3, |l| {
    let pr = l.projection(1)?;
    let (lon, lat) = (l.num(2)?, l.num(3)?);
    let Some(pr) = pr else { return Ok(empty()) };
    Ok(gp::forward(&pr, lon, lat).map_or_else(empty, |q| Out::Nums(q.to_vec())))
});

native!(invert, "stzenginegeoinvert", 3, |l| {
    let pr = l.projection(1)?;
    let (x, y) = (l.num(2)?, l.num(3)?);
    let Some(pr) = pr else { return Ok(empty()) };
    Ok(gp::invert(&pr, x, y).map_or_else(empty, |q| Out::Nums(q.to_vec())))
});

fn project_with(l: &L, f: fn(&Projection, &[f64], &mut Pieces)) -> Result<Out, Refusal> {
    let pr = l.projection(1)?;
    let pts = l.numbers(2)?;
    let Some(pr) = pr else { return Ok(empty()) };
    let mut pc = Pieces::default();
    f(&pr, &pts, &mut pc);
    Ok(pieces(&pc))
}

native!(project_line, "stzenginegeoprojectline", 2, |l| { project_with(l, gp::project_line) });
native!(project_ring, "stzenginegeoprojectring", 2, |l| { project_with(l, gp::project_ring) });
native!(project_ring_filled, "stzenginegeoprojectringfilled", 2, |l| { project_with(l, gp::project_ring_filled) });

native!(project_polygon_filled, "stzenginegeoprojectpolygonfilled", 2, |l| {
    let pr = l.projection(1)?;
    let rr = l.rings(2)?;
    let (Some(pr), Some(rr)) = (pr, rr) else { return Ok(empty()) };
    let mut pc = Pieces::default();
    gp::project_polygon_filled(&pr, &rr, &mut pc);
    Ok(pieces(&pc))
});

native!(ring_contains, "stzenginegeoringcontains", 3, |l| {
    let pts = l.numbers(1)?;
    let (lon, lat) = (l.num(2)?, l.num(3)?);
    Ok(Out::Num(b(gp::ring_contains(&pts, lon, lat))))
});

// ---- RADAR-CUGEO-01 (a): many points in one call (ring_bridge_geo.zig at stzlib 78c115901) -------------------------

/// GeoProjectMany / GeoInvertMany: [ [x1, y1, x2, y2, ...], [1, 0, ...] ], the pairs and per pair 1 when it has an
/// image (0, and its pair 0, 0, when it has none: flagged, never dropped)
fn many_pairs(l: &L, inverse: bool) -> Result<Out, Refusal> {
    let pr = l.projection(1)?;
    let pts = l.numbers(2)?;
    let Some(pr) = pr else { return Ok(empty()) };
    let n = pts.len() / 2;
    let mut xy = Vec::with_capacity(n * 2);
    let mut ok = Vec::with_capacity(n);
    for i in 0..n {
        let q = if inverse { gp::invert(&pr, pts[i * 2], pts[i * 2 + 1]) } else { gp::forward(&pr, pts[i * 2], pts[i * 2 + 1]) };
        match q {
            Some(v) => {
                xy.extend_from_slice(&[v[0], v[1]]);
                ok.push(1.0);
            }
            None => {
                xy.extend_from_slice(&[0.0, 0.0]);
                ok.push(0.0);
            }
        }
    }
    Ok(Out::Nested(vec![(xy, false), (ok, false)]))
}

native!(project_many, "stzenginegeoprojectmany", 2, |l| { many_pairs(l, false) });
native!(invert_many, "stzenginegeoinvertmany", 2, |l| { many_pairs(l, true) });

// GeoLocateMany(aFeatures, aLonLat) -> one number a place: the position, from 1, of the first feature holding it, or
// 0 -- stzGeoFeatures.IndexAt's answer. aFeatures: features, each a list of parts, each a list of flat rings.
native!(locate_many, "stzenginegeolocatemany", 2, |l| {
    let ring = |r: RppList, what: &str| l.numbers_in(r, what, Lenient::No);
    let part = |p: RppList, what: &str| l.sublists_in(p, what, &ring);
    let feats: Vec<Vec<Vec<Vec<f64>>>> = l.lists_in(1, |f, what| l.sublists_in(f, what, &part))?;
    let pts = l.numbers(2)?;
    let loc = crate::geo_locate::Locator::new(&feats);
    let n = pts.len() / 2;
    Ok(Out::Nums((0..n).map(|i| ff(loc.locate(pts[i * 2], pts[i * 2 + 1]))).collect()))
});

native!(graticule, "stzenginegeograticule", 2, |l| {
    let pr = l.projection(1)?;
    let mut step = l.num(2)?;
    let Some(pr) = pr else { return Ok(empty()) };
    if step <= 0.0 {
        step = 10.0;
    }
    let mut pc = Pieces::default();
    gp::graticule(&pr, step, &mut pc);
    Ok(pieces(&pc))
});

native!(outline, "stzenginegeooutline", 1, |l| {
    let Some(pr) = l.projection(1)? else { return Ok(empty()) };
    let mut pc = Pieces::default();
    gp::outline(&pr, &mut pc);
    Ok(pieces(&pc))
});

native!(circle, "stzenginegeocircle", 4, |l| {
    let (lon, lat, r) = (l.num(1)?, l.num(2)?, l.num(3)?);
    let n = l.i64(4)?.clamp(8, 3600);
    let mut ring: Vec<f64> = Vec::new();
    gp::circle(&mut ring, lon, lat, r, usize::try_from(n).unwrap_or(8));
    Ok(Out::Nums(ring))
});

native!(hex_bin, "stzenginegeohexbin", 2, |l| {
    let pts = l.numbers(1)?;
    let radius = l.num(2)?;
    let mut bins: Vec<gp::Bin> = Vec::new();
    gp::hexbin(&pts, radius, &mut bins);
    Ok(Out::Nested(bins.iter().map(|bn| (vec![bn.cx, bn.cy, f64::from(bn.n)], false)).collect()))
});

native!(hexagon, "stzenginegeohexagon", 3, |l| {
    let (cx, cy, r) = (l.num(1)?, l.num(2)?, l.num(3)?);
    let mut ring: Vec<f64> = Vec::new();
    gp::hexagon(cx, cy, r, &mut ring);
    Ok(Out::Nums(ring))
});

native!(fit_points, "stzenginegeofitpoints", 7, |l| {
    let pr = l.projection(1)?;
    let pts = l.numbers(2)?;
    let (x0, y0, x1, y1, pad) = (l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?, l.num(7)?);
    let Some(mut pr) = pr else { return Ok(empty()) };
    if !gp::fit_points(&mut pr, &pts, x0, y0, x1, y1, pad) {
        return Ok(empty());
    }
    Ok(Out::Nums(vec![pr.scale, pr.tx, pr.ty]))
});

native!(fit_sphere, "stzenginegeofitsphere", 6, |l| {
    let pr = l.projection(1)?;
    let (x0, y0, x1, y1, pad) = (l.num(2)?, l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?);
    let Some(mut pr) = pr else { return Ok(empty()) };
    if !gp::fit_sphere(&mut pr, x0, y0, x1, y1, pad) {
        return Ok(empty());
    }
    Ok(Out::Nums(vec![pr.scale, pr.tx, pr.ty]))
});

native!(interpolate, "stzenginegeointerpolate", 5, |l| {
    let deg = PI / 180.0;
    let (lon1, lat1, lon2, lat2, t) = (l.num(1)?, l.num(2)?, l.num(3)?, l.num(4)?, l.num(5)?);
    let q = gp::interpolate([lon1 * deg, lat1 * deg], [lon2 * deg, lat2 * deg], t);
    Ok(Out::Nums(vec![q[0] / deg, q[1] / deg]))
});

native!(ring_area, "stzenginegeoringarea", 1, |l| {
    let pts = l.numbers(1)?;
    Ok(Out::Num(gp::ring_area(&pts)))
});

native!(kind_traits, "stzenginegeokindtraits", 1, |l| {
    let ki = l.i64(1)?;
    let Some(k) = usize::try_from(ki).ok().and_then(Kind::at) else { return Ok(empty()) };
    Ok(Out::Nums(vec![b(k.is_equal_area()), b(k.is_conformal()), b(k.is_azimuthal()), k.default_clip_angle()]))
});

// ---- GE7a: point patterns -----------------------------------------------------------------------------------------

fn nearest(pts: &[f64]) -> Vec<f64> {
    let mut nn = vec![0.0f64; pts.len() / 2];
    gs::nearest_neighbour_km(pts, &mut nn);
    nn
}

native!(nearest_neighbour, "stzenginegeonearestneighbour", 1, |l| {
    let pts = l.numbers(1)?;
    Ok(Out::Nums(nearest(&pts)))
});

native!(clark_evans, "stzenginegeoclarkevans", 3, |l| {
    let pts = l.numbers(1)?;
    let (area, perim) = (l.num(2)?, l.num(3)?);
    let ce = gs::clark_evans(&nearest(&pts), area, perim);
    Ok(Out::Nums(vec![ce.r, ce.z, ce.observed_km, ce.expected_km]))
});

native!(ring_length, "stzenginegeoringlength", 1, |l| {
    let pts = l.numbers(1)?;
    Ok(Out::Num(gs::ring_length_km(&pts)))
});

native!(ripley_k, "stzenginegeoripleyk", 3, |l| {
    let pts = l.numbers(1)?;
    let area = l.num(2)?;
    let radii = l.numbers(3)?;
    let mut out = vec![0.0f64; radii.len()];
    gs::ripley_k(&pts, area, &radii, &mut out);
    Ok(Out::Nums(out))
});

native!(g_function, "stzenginegeogfunction", 2, |l| {
    let pts = l.numbers(1)?;
    let radii = l.numbers(2)?;
    let mut out = vec![0.0f64; radii.len()];
    gs::cdf_at(&nearest(&pts), &radii, &mut out);
    Ok(Out::Nums(out))
});

native!(f_function, "stzenginegeoffunction", 6, |l| {
    let pts = l.numbers(1)?;
    let wd = l.window(2, 3)?;
    let m = l.size(4)?;
    let seed = l.count(5)?;
    let radii = l.numbers(6)?;
    let Some(wd) = wd else { return Ok(empty()) };
    let Some(mut es) = reserve(m) else { return Ok(empty()) };
    let Some(got) = gs::empty_space_km(&pts, &wd, m, seed, &mut es) else { return Ok(empty()) };
    let mut out = vec![0.0f64; radii.len()];
    gs::cdf_at(&es[..got], &radii, &mut out);
    Ok(Out::Nums(out))
});

native!(k_envelope, "stzenginegeokenvelope", 7, |l| {
    let wd = l.window(1, 2)?;
    let n = l.size(3)?;
    let area = l.num(4)?;
    let radii = l.numbers(5)?;
    let sims = l.size(6)?;
    let seed = l.count(7)?;
    let Some(wd) = wd else { return Ok(empty()) };
    let mut out = vec![0.0f64; radii.len() * 3];
    if gs::k_envelope(&wd, n, area, &radii, sims, seed, &mut out).is_none() {
        return Ok(empty());
    }
    Ok(Out::Nums(out))
});

native!(sample_inside, "stzenginegeosampleinside", 4, |l| {
    let wd = l.window(1, 2)?;
    let n = l.size(3)?;
    let seed = l.count(4)?;
    let Some(wd) = wd else { return Ok(empty()) };
    let Some(mut out) = reserve(n * 2) else { return Ok(empty()) };
    gs::sample_inside(&wd, n, seed, &mut out);
    Ok(Out::Nums(out))
});

native!(matern_cluster, "stzenginegeomaterncluster", 6, |l| {
    let wd = l.window(1, 2)?;
    let parents = l.size(3)?;
    let children = l.size(4)?;
    let radius = l.num(5)?;
    let seed = l.count(6)?;
    let Some(wd) = wd else { return Ok(empty()) };
    let cap = parents * children;
    let Some(mut out) = reserve(cap * 2) else { return Ok(empty()) };
    gs::matern_cluster(&wd, parents, children, radius, seed, cap, &mut out);
    Ok(Out::Nums(out))
});

native!(hard_core, "stzenginegeohardcore", 5, |l| {
    let wd = l.window(1, 2)?;
    let n = l.size(3)?;
    let min_km = l.num(4)?;
    let seed = l.count(5)?;
    let Some(wd) = wd else { return Ok(empty()) };
    let Some(mut out) = reserve(n * 2) else { return Ok(empty()) };
    if gs::hard_core(&wd, n, min_km, seed, &mut out).is_none() {
        return Ok(empty());
    }
    Ok(Out::Nums(out))
});

native!(mean_centre, "stzenginegeomeancentre", 1, |l| {
    let pts = l.numbers(1)?;
    Ok(Out::Nums(gs::mean_centre(&pts).to_vec()))
});

native!(spatial_median, "stzenginegeospatialmedian", 1, |l| {
    let pts = l.numbers(1)?;
    Ok(Out::Nums(gs::spatial_median(&pts).to_vec()))
});

native!(ellipse, "stzenginegeoellipse", 1, |l| {
    let pts = l.numbers(1)?;
    let e = gs::ellipse(&pts);
    Ok(Out::Nums(vec![e.lon, e.lat, e.sd_km, e.major_km, e.minor_km, e.bearing_deg]))
});

native!(ellipse_ring, "stzenginegeoellipsering", 6, |l| {
    let (lon, lat, major, minor, bearing) = (l.num(1)?, l.num(2)?, l.num(3)?, l.num(4)?, l.num(5)?);
    let n = l.size(6)?.max(3);
    let Some(mut out) = reserve(n * 2) else { return Ok(empty()) };
    out.resize(n * 2, 0.0);
    gs::ellipse_ring(lon, lat, major, minor, bearing, n, &mut out);
    Ok(Out::Nums(out))
});

// ---- GE7b: fields -------------------------------------------------------------------------------------------------

fn grid_out(g: &Grid) -> Vec<f64> {
    vec![g.lon0, g.lat0, g.dlon, g.dlat, ff(g.nx), ff(g.ny)]
}

native!(grid_over, "stzenginegeogridover", 2, |l| {
    let bx = l.numbers(1)?;
    let cell = l.num(2)?;
    if bx.len() < 4 {
        return Ok(empty());
    }
    Ok(Out::Nums(grid_out(&gf::grid_over([bx[0], bx[1], bx[2], bx[3]], cell))))
});

native!(grid_mask, "stzenginegeogridmask", 3, |l| {
    let g = l.grid(1)?;
    let wd = l.window(2, 3)?;
    let (Some(g), Some(wd)) = (g, wd) else { return Ok(empty()) };
    let mut m = vec![false; g.count()];
    gf::mask_inside(&g, &wd, &mut m);
    Ok(Out::Nums(m.iter().map(|&x| b(x)).collect()))
});

native!(kernel_density, "stzenginegeokerneldensity", 7, |l| {
    let pts = l.numbers(1)?;
    let g = l.grid(2)?;
    let bandwidth = l.num(3)?;
    let kind = if l.num(4)? >= 1.0 { Kernel::Gaussian } else { Kernel::Quartic };
    let wd = l.window(5, 6)?;
    let edge = l.num(7)? != 0.0;
    let Some(g) = g else { return Ok(empty()) };
    let mut out = vec![0.0f64; g.count()];
    let mask: Option<Vec<bool>> = wd.map(|w| {
        let mut m = vec![false; g.count()];
        gf::mask_inside(&g, &w, &mut m);
        m
    });
    gf::kernel_density(&pts, &g, bandwidth, kind, mask.as_deref(), edge, &mut out);
    Ok(Out::Values(out))
});

native!(field_stats, "stzenginegeofieldstats", 1, |l| {
    let v = l.values(1)?;
    let s = gf::stats(&v);
    Ok(Out::Nums(vec![s.min, s.max, ff(s.known), ff(s.unknown)]))
});

native!(field_at, "stzenginegeofieldat", 4, |l| {
    let v = l.values(1)?;
    let g = l.grid(2)?;
    let (lon, lat) = (l.num(3)?, l.num(4)?);
    let Some(g) = g else { return Ok(Out::Text(Vec::new())) };
    let r = gf::sample_at(&v, &g, lon, lat);
    Ok(if r.is_nan() { Out::Text(Vec::new()) } else { Out::Num(r) })
});

native!(contour, "stzenginegeocontour", 3, |l| {
    let v = l.values(1)?;
    let g = l.grid(2)?;
    let level = l.num(3)?;
    let Some(g) = g else { return Ok(empty()) };
    if v.len() < g.count() {
        return Ok(empty());
    }
    let mut pc = Pieces::default();
    gf::contour(&v, &g, level, &mut pc);
    Ok(pieces(&pc))
});

/// `@intFromFloat(@min(@max(x, 0), 255))`: a colour byte, truncated as the Zig does (NaN is 0)
fn byte_of(x: f64) -> u8 {
    let c = 255.0f64.min(0.0f64.max(x));
    u8::try_from(crate::zig::usize_from(c)).unwrap_or(255)
}

native!(field_image, "stzenginegeofieldimage", 11, |l| {
    let pr = l.projection(1)?;
    let v = l.values(2)?;
    let g = l.grid(3)?;
    let (x0, y0) = (l.num(4)?, l.num(5)?);
    let w = l.size(6)?;
    let h = l.size(7)?;
    let edges = l.numbers(8)?;
    let pal = l.numbers(9)?;
    let alpha = byte_of(l.num(10)?);
    let clip = l.rings(11)?.unwrap_or_default();
    let nothing = || Ok(Out::Text(Vec::new()));
    let (Some(pr), Some(g)) = (pr, g) else { return nothing() };
    if w == 0 || h == 0 || w * h > 64_000_000 {
        return nothing();
    }
    if edges.len() < 2 || pal.len() < (edges.len() - 1) * 3 {
        return nothing();
    }
    let bytes: Vec<u8> = pal.iter().map(|&x| byte_of(x)).collect();
    let mut img = vec![0u8; w * h * 4];
    gf::field_image(&v, &g, &pr, x0, y0, w, h, &edges, &bytes, alpha, &clip, &mut img);
    Ok(Out::Text(img))
});

native!(read_ascii_grid, "stzenginegeoreadasciigrid", 1, |l| {
    let text = l.a.bytes(1)?;
    let Some((g, values)) = gf::read_ascii_grid(text) else { return Ok(empty()) };
    Ok(Out::Nested(vec![(grid_out(&g), false), (values, true)]))
});

// ---- GE7c: interpolation ------------------------------------------------------------------------------------------

fn variogram_out(v: &Variogram) -> Vec<f64> {
    vec![ff(v.model.index()), v.nugget, v.sill, v.range_km, v.rss]
}

native!(idw_field, "stzenginegeoidwfield", 5, |l| {
    let sm = l.numbers(1)?;
    let g = l.grid(2)?;
    let power = l.num(3)?;
    let wd = l.window(4, 5)?;
    let Some(g) = g else { return Ok(empty()) };
    let mut out = vec![0.0f64; g.count()];
    for j in 0..g.ny {
        let lat = g.lat_at(j);
        for i in 0..g.nx {
            let lon = g.lon_at(i);
            if let Some(w) = &wd
                && !w.contains(lon, lat)
            {
                out[j * g.nx + i] = f64::NAN;
                continue;
            }
            out[j * g.nx + i] = gi::idw_at(&sm, lon, lat, power);
        }
    }
    Ok(Out::Values(out))
});

native!(variogram, "stzenginegeovariogram", 3, |l| {
    let sm = l.numbers(1)?;
    let mut lags = l.size(2)?;
    let max_km = l.num(3)?;
    if lags == 0 {
        lags = 12;
    }
    if lags > 200 {
        lags = 200;
    }
    let bins = gi::empirical_variogram(&sm, lags, max_km);
    Ok(Out::Nested(bins.iter().map(|bn| (vec![bn.h_km, bn.gamma, ff(bn.pairs)], false)).collect()))
});

native!(fit_variogram, "stzenginegeofitvariogram", 2, |l| {
    let bins = l.bins(1)?;
    let mi = l.num(2)?;
    // a model below 0 fits all three; otherwise @intFromFloat: a whole number, refused when it is none
    let pick = if mi < 0.0 { None } else { Some(l.whole_item(mi, "argument 2")?) };
    let Some(bins) = bins else { return Ok(empty()) };
    let v = match pick {
        None => gi::fit_best(&bins),
        Some(k) if k > 2 => return Ok(empty()),
        Some(k) => gi::fit_variogram(&bins, Model::at(k).unwrap_or(Model::Spherical)),
    };
    Ok(Out::Nums(variogram_out(&v)))
});

native!(variogram_at, "stzenginegeovariogramat", 2, |l| {
    let v = l.variogram(1)?;
    let h = l.num(2)?;
    Ok(Out::Num(v.map_or(0.0, |v| v.gamma(h))))
});

native!(krige_field, "stzenginegeokrigefield", 5, |l| {
    let sm = l.numbers(1)?;
    let v = l.variogram(2)?;
    let g = l.grid(3)?;
    let wd = l.window(4, 5)?;
    let n = sm.len() / 3;
    if !(2..=1200).contains(&n) {
        return Ok(empty());
    }
    let (Some(v), Some(g)) = (v, g) else { return Ok(empty()) };
    let mut kr = gi::prepare(&sm, v);
    let mut est = vec![0.0f64; g.count()];
    let mut vr = vec![0.0f64; g.count()];
    for j in 0..g.ny {
        let lat = g.lat_at(j);
        for i in 0..g.nx {
            let lon = g.lon_at(i);
            let k = j * g.nx + i;
            if let Some(w) = &wd
                && !w.contains(lon, lat)
            {
                est[k] = f64::NAN;
                vr[k] = f64::NAN;
                continue;
            }
            let r = kr.at(lon, lat);
            est[k] = r.estimate;
            vr[k] = r.variance;
        }
    }
    Ok(Out::Nested(vec![(est, true), (vr, true)]))
});

native!(krige_at, "stzenginegeokrigeat", 4, |l| {
    let sm = l.numbers(1)?;
    let v = l.variogram(2)?;
    let (lon, lat) = (l.num(3)?, l.num(4)?);
    let n = sm.len() / 3;
    if !(2..=1200).contains(&n) {
        return Ok(empty());
    }
    let Some(v) = v else { return Ok(empty()) };
    let mut kr = gi::prepare(&sm, v);
    let r = kr.at(lon, lat);
    if r.estimate.is_nan() {
        return Ok(empty());
    }
    Ok(Out::Nums(vec![r.estimate, r.variance]))
});

native!(cross_validate, "stzenginegeocrossvalidate", 2, |l| {
    let sm = l.numbers(1)?;
    let v = l.variogram(2)?;
    let n = sm.len() / 3;
    if !(3..=400).contains(&n) {
        return Ok(empty());
    }
    let Some(v) = v else { return Ok(empty()) };
    Ok(Out::Nums(gi::cross_validate(&sm, v).to_vec()))
});

// ---- GE8: the ellipsoid -------------------------------------------------------------------------------------------

native!(ellipsoid_at, "stzenginegeoellipsoidat", 1, |l| {
    let i = l.size(1)?;
    if i < 1 || i > gg::TABLE.len() {
        return Ok(empty());
    }
    let e = gg::TABLE[i - 1].e;
    Ok(Out::Nums(vec![
        e.a,
        e.f,
        e.b(),
        e.e2(),
        e.ep2(),
        e.third_flattening(),
        e.surface_area(),
        e.authalic_radius(),
        gg::quarter_meridian(e),
    ]))
});

native!(geodesic_inverse, "stzenginegeogeodesicinverse", 6, |l| {
    let e = l.ellipsoid(1)?;
    let (lat1, lon1, lat2, lon2) = (l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?);
    let r = gg::inverse(e, lat1, lon1, lat2, lon2);
    Ok(Out::Nums(vec![r.s12, r.azi1, r.azi2, r.m12, r.a12, ff(r.iterations)]))
});

native!(geodesic_direct, "stzenginegeogeodesicdirect", 6, |l| {
    let e = l.ellipsoid(1)?;
    let (lat1, lon1, azi1, s12) = (l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?);
    let r = gg::direct(e, lat1, lon1, azi1, s12);
    Ok(Out::Nums(vec![r.lat2, r.lon2, r.azi2, r.m12, r.a12]))
});

type LineFn = fn(Ellipsoid, f64, f64, f64, f64, usize, &mut [f64]) -> usize;

fn line_with(l: &L, f: LineFn) -> Result<Out, Refusal> {
    let e = l.ellipsoid(1)?;
    let (lat1, lon1, lat2, lon2) = (l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?);
    let n = l.size(7)?.clamp(2, 100_000);
    let mut out = vec![0.0f64; n * 2];
    let got = f(e, lat1, lon1, lat2, lon2, n, &mut out);
    out.truncate(got * 2);
    Ok(Out::Nums(out))
}

native!(geodesic_line, "stzenginegeogeodesicline", 7, |l| { line_with(l, gg::line) });
native!(rhumb_line, "stzenginegeorhumbline", 7, |l| { line_with(l, gg::rhumb_line) });

native!(rhumb_inverse, "stzenginegeorhumbinverse", 6, |l| {
    let e = l.ellipsoid(1)?;
    let (lat1, lon1, lat2, lon2) = (l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?);
    let r = gg::rhumb_inverse(e, lat1, lon1, lat2, lon2);
    Ok(Out::Nums(vec![r.s12, r.azi12]))
});

native!(rhumb_direct, "stzenginegeorhumbdirect", 6, |l| {
    let e = l.ellipsoid(1)?;
    let (lat1, lon1, azi, s12) = (l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?);
    let r = gg::rhumb_direct(e, lat1, lon1, azi, s12);
    // lat, lon -- the face's order everywhere
    Ok(Out::Nums(vec![r[1], r[0]]))
});

native!(to_ecef, "stzenginegeotoecef", 5, |l| {
    let e = l.ellipsoid(1)?;
    Ok(Out::Nums(gg::to_ecef(e, l.num(3)?, l.num(4)?, l.num(5)?).to_vec()))
});

native!(from_ecef, "stzenginegeofromecef", 5, |l| {
    let e = l.ellipsoid(1)?;
    Ok(Out::Nums(gg::from_ecef(e, l.num(3)?, l.num(4)?, l.num(5)?).to_vec()))
});

native!(to_enu, "stzenginegeotoenu", 8, |l| {
    let e = l.ellipsoid(1)?;
    let (a, b2, c, d, f, g) = (l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?, l.num(7)?, l.num(8)?);
    Ok(Out::Nums(gg::to_enu(e, a, b2, c, d, f, g).to_vec()))
});

native!(from_enu, "stzenginegeofromenu", 8, |l| {
    let e = l.ellipsoid(1)?;
    let (a, b2, c, d, f, g) = (l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?, l.num(7)?, l.num(8)?);
    Ok(Out::Nums(gg::from_enu(e, a, b2, c, d, f, g).to_vec()))
});

native!(geodesic_area, "stzenginegeogeodesicarea", 3, |l| {
    let e = l.ellipsoid(1)?;
    let pts = l.numbers(3)?;
    let r = gg::polygon_area(e, &pts);
    Ok(Out::Nums(vec![r.area, r.perimeter]))
});

// ---- GE7d: point processes ----------------------------------------------------------------------------------------

/// the grid a process reads, or the empty grid the bridge puts in its place
fn grid_or_none(g: Option<Grid>) -> Grid {
    g.unwrap_or(Grid { lon0: 0.0, lat0: 0.0, dlon: 0.0, dlat: 0.0, nx: 0, ny: 0 })
}

native!(process_generate, "stzenginegeoprocessgenerate", 12, |l| {
    let pr = l.process(1)?;
    let wd = l.window(5, 6)?;
    let (area, box_area) = (l.num(7)?, l.num(8)?);
    let g = grid_or_none(l.grid(9)?);
    let lam = l.field_numbers(10)?;
    let seed = l.count(11)?;
    let cap = l.size(12)?.clamp(1, 2_000_000);
    let Some(wd) = wd else { return Ok(empty()) };
    let mut out: Vec<f64> = Vec::new();
    if gpr::generate(&wd, pr, &g, &lam, area, box_area, seed, cap, &mut out).is_none() {
        return Ok(empty());
    }
    Ok(Out::Nums(out))
});

native!(process_expected, "stzenginegeoprocessexpected", 7, |l| {
    let pr = l.process(1)?;
    let lam = l.field_numbers(5)?;
    let (area, box_area) = (l.num(6)?, l.num(7)?);
    Ok(Out::Num(gpr::expected_count(pr, &lam, area, box_area)))
});

native!(process_envelope, "stzenginegeoprocessenvelope", 14, |l| {
    let pr = l.process(1)?;
    let wd = l.window(5, 6)?;
    let (area, box_area) = (l.num(7)?, l.num(8)?);
    let g = grid_or_none(l.grid(9)?);
    let lam = l.field_numbers(10)?;
    let radii = l.numbers(11)?;
    let sims = l.size(12)?;
    let seed = l.count(13)?;
    let stat = match l.count(14)? {
        1 => Stat::L,
        2 => Stat::G,
        _ => Stat::K,
    };
    let Some(wd) = wd else { return Ok(empty()) };
    let mut out = vec![0.0f64; radii.len() * 3];
    if gpr::envelope(&wd, pr, &g, &lam, area, box_area, &radii, sims, seed, stat, &mut out).is_none() {
        return Ok(empty());
    }
    Ok(Out::Nums(out))
});

native!(process_thin, "stzenginegeoprocessthin", 3, |l| {
    let pts = l.numbers(1)?;
    let p = l.num(2)?;
    let seed = l.count(3)?;
    let mut out: Vec<f64> = Vec::new();
    gpr::thin(&pts, p, seed, pts.len() / 2, &mut out);
    Ok(Out::Nums(out))
});

native!(process_escapes, "stzenginegeoprocessescapes", 2, |l| {
    let obs = l.numbers(1)?;
    let env = l.numbers(2)?;
    if env.len() < obs.len() * 3 {
        return Ok(empty());
    }
    let mut out = vec![0.0f64; obs.len()];
    gpr::escapes(&obs, &env, &mut out);
    Ok(Out::Nums(out))
});

// ---- GE9: the gallery's distortion --------------------------------------------------------------------------------

native!(distortion_at, "stzenginegeodistortionat", 3, |l| {
    let pr = l.projection(1)?;
    let (lon, lat) = (l.num(2)?, l.num(3)?);
    let Some(pr) = pr else { return Ok(empty()) };
    let d = gdi::distortion_at(&pr, lon, lat);
    if !d.ok {
        return Ok(empty());
    }
    Ok(Out::Nums(vec![d.h, d.k, d.a, d.b, d.areal, d.angular, d.crossing]))
});

native!(distortion_summary, "stzenginegeodistortionsummary", 3, |l| {
    let pr = l.projection(1)?;
    let nx = l.size(2)?.clamp(2, 2000);
    let ny = l.size(3)?.clamp(2, 2000);
    let Some(pr) = pr else { return Ok(empty()) };
    let s = gdi::summarise(&pr, nx, ny);
    Ok(Out::Nums(vec![s.areal_min, s.areal_max, s.areal_mean, s.angular_max, s.angular_mean, ff(s.sampled)]))
});

native!(indicatrix, "stzenginegeoindicatrix", 5, |l| {
    let pr = l.projection(1)?;
    let (lon, lat, r) = (l.num(2)?, l.num(3)?, l.num(4)?);
    let n = l.size(5)?.clamp(8, 4096);
    let Some(pr) = pr else { return Ok(empty()) };
    let mut out: Vec<f64> = Vec::new();
    gdi::indicatrix(&pr, lon, lat, r, n, &mut out);
    Ok(Out::Nums(out))
});

native!(utm_zone, "stzenginegeoutmzone", 2, |l| {
    let u = gdi::utm_zone_of(l.num(1)?, l.num(2)?);
    Ok(Out::Nums(vec![
        f64::from(u.zone),
        b(u.north),
        u.central_meridian,
        f64::from(u.band),
        gdi::utm_false_easting(),
        gdi::utm_false_northing(u.north),
    ]))
});

native!(utm_projection, "stzenginegeoutmprojection", 1, |l| {
    let z = l.size(1)?.clamp(1, 60);
    let pr = gdi::utm_projection(u8::try_from(z).unwrap_or(60));
    let deg = 180.0 / PI;
    Ok(Out::Nums(vec![
        ff(pr.kind.index()),
        pr.rot[0] * deg,
        pr.rot[1] * deg,
        pr.rot[2] * deg,
        pr.par[0] * deg,
        pr.par[1] * deg,
        pr.scale,
        pr.tx,
        pr.ty,
        pr.clip_angle * deg,
        pr.precision,
    ]))
});

native!(kind_claims, "stzenginegeokindclaims", 1, |l| {
    let i = l.size(1)?;
    if i < 1 || i > Kind::count() {
        return Ok(empty());
    }
    let Some(k) = Kind::at(i - 1) else { return Ok(empty()) };
    Ok(Out::Nums(vec![b(k.is_equal_area()), b(k.is_conformal()), b(k.is_equator_symmetric()), b(k.is_azimuthal())]))
});

// ---- GE10: furniture and flow -------------------------------------------------------------------------------------

native!(sun_at, "stzenginegeosunat", 1, |l| {
    let sx = gfu::sun_at(l.num(1)?);
    Ok(Out::Nums(vec![sx.lat, sx.lon, sx.declination, sx.equation_of_time]))
});

fn cap_with(l: &L, f: fn(gfu::Sun, f64, usize, &mut [f64]) -> usize) -> Result<Out, Refusal> {
    let (lat, lon, angle) = (l.num(1)?, l.num(2)?, l.num(3)?);
    let n = l.size(4)?.clamp(8, 4096);
    let sx = gfu::Sun { lat, lon, declination: lat, equation_of_time: 0.0 };
    let mut out = vec![0.0f64; n * 2];
    let got = f(sx, angle, n, &mut out);
    out.truncate(got * 2);
    Ok(Out::Nums(out))
}

native!(terminator, "stzenginegeoterminator", 4, |l| { cap_with(l, gfu::terminator) });
native!(night_cap, "stzenginegeonightcap", 4, |l| { cap_with(l, gfu::night_cap) });

native!(scale_bar, "stzenginegeoscalebar", 8, |l| {
    let pr = l.projection(1)?;
    let (t, rl, rn, x0, y0, x1, y1) = (l.num(2)?, l.num(3)?, l.num(4)?, l.num(5)?, l.num(6)?, l.num(7)?, l.num(8)?);
    let Some(pr) = pr else { return Ok(empty()) };
    let s = gfu::scale_bar(&pr, t, rl, rn, x0, y0, x1, y1);
    Ok(Out::Nums(vec![s.km, s.pixels, s.at_lat, s.variation]))
});

native!(streamline, "stzenginegeostreamline", 7, |l| {
    let g = l.grid(1)?;
    let u = l.field_numbers(2)?;
    let v = l.field_numbers(3)?;
    let (lon, lat, step) = (l.num(4)?, l.num(5)?, l.num(6)?);
    let steps = l.size(7)?.clamp(2, 200_000);
    let Some(g) = g else { return Ok(empty()) };
    let mut out: Vec<f64> = Vec::new();
    gfu::streamline(&g, &u, &v, lon, lat, step, steps, steps, &mut out);
    Ok(Out::Nums(out))
});

native!(vector_field, "stzenginegeovectorfield", 4, |l| {
    let g = l.grid(1)?;
    let u = l.field_numbers(2)?;
    let v = l.field_numbers(3)?;
    let every = l.size(4)?;
    let Some(g) = g else { return Ok(empty()) };
    let cap = g.nx * g.ny + 8;
    let mut out: Vec<f64> = Vec::new();
    gfu::vector_field(&g, &u, &v, every, cap, &mut out);
    Ok(Out::Nums(out))
});

native!(even_streamlines, "stzenginegeoevenstreamlines", 11, |l| {
    let g = l.grid(1)?;
    let u = l.field_numbers(2)?;
    let v = l.field_numbers(3)?;
    let (lon0, lat0, lon1, lat1) = (l.num(4)?, l.num(5)?, l.num(6)?, l.num(7)?);
    let (d_sep, step) = (l.num(8)?, l.num(9)?);
    let steps = l.size(10)?.clamp(4, 100_000);
    let lines = l.size(11)?.clamp(1, 20_000);
    let Some(g) = g else { return Ok(empty()) };
    let room = lines * steps * 2 + 64;
    let mut pts: Vec<f64> = Vec::new();
    let mut ends: Vec<usize> = Vec::new();
    let n = gfu::even_streamlines(&g, &u, &v, lon0, lat0, lon1, lat1, d_sep, step, steps, room, lines, &mut pts, &mut ends);
    if n == 0 {
        return Ok(empty());
    }
    let total = ends[n - 1];
    let mut out: Vec<f64> = Vec::with_capacity(1 + n + total * 2);
    out.push(ff(n));
    out.extend(ends.iter().map(|&e| ff(e)));
    out.extend_from_slice(&pts[..total * 2]);
    Ok(Out::Nums(out))
});

native!(speed_at, "stzenginegeospeedat", 5, |l| {
    let g = l.grid(1)?;
    let u = l.field_numbers(2)?;
    let v = l.field_numbers(3)?;
    let (lon, lat) = (l.num(4)?, l.num(5)?);
    let Some(g) = g else { return Ok(Out::Num(0.0)) };
    Ok(Out::Num(gfu::speed_at(&g, &u, &v, lon, lat)))
});
