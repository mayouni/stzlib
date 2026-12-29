//! stz_seam -- the engine's side of Haro's native seam, ABI version 3, shared by every Rust group of the engine.
//!
//! Haro loads an engine library and calls its `rpp_init(host)` once. The library registers each of its names with
//! the native that answers it (`host.register`). A call then arrives as `(args, argc, out)`: the arguments as 16-byte
//! values, and one value to answer in. A return of 0 is an answer; any other return is an error, and `out` then holds
//! its message, which Haro raises as an error a `try` catches (haro `vm/src/native.zig`, F-103).
//!
//! # The input rule (SUBSTRATE-INPUT-01)
//!
//! Every conversion at the seam that could lose information is checked, and a value that does not fit is refused
//! with a message Haro can catch. Nothing is converted silently:
//!
//! * a call carries exactly the number of arguments the native declares;
//! * an integer parameter takes a Haro integer, or a double that is a whole number inside the parameter's range;
//!   a fraction, a number past the range, infinity, NaN, a text, a list or nothing is refused;
//! * an integer answer crosses as an integer, exactly. (The Zig engine answers a double, which rounds an answer
//!   past 2^53; below 2^53 Haro turns that double back into the same integer, so the two agree there.)
//!
//! The Zig engine reads every argument as a double, reads a text or a missing argument as 0, and converts with
//! `@intFromFloat`, which stops the host process in ReleaseSafe when the double does not fit (2,136 sites).
//!
//! # A panic is a refusal
//!
//! The arithmetic of a group is built with overflow checks on, as Zig's ReleaseSafe builds it. Where ReleaseSafe
//! stops the host on an overflow, here the panic is caught at the seam and the call is refused, naming the native
//! and the cause. The panic hook of the library is replaced once, at `rpp_init`, so a refused call writes nothing to
//! the host's standard error.
//!
//! # Lists (SEAM-LIST-01)
//!
//! A list argument is read through `Args::list_f64`, `list_finite`, `list_i64`, `list_text`, `list_bytes` (one kind
//! of item each) or `list_any` (any items, nested lists included, as `Item`s); a list is answered as `Answer::List`,
//! a tree of `Item`s, which `list_answer` makes from a `Vec` of anything `IntoItem`. The rules the host's list
//! functions set are written once, above the list section below.
//!
//! # Releasing a handle a library kept (SEAM-RETIRE-01)
//!
//! `release_id` takes back an object the library stored and kept the id of (a family's child histograms, freed with
//! the family), where `Args::release` releases only an id passed in as an argument.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;
use std::sync::atomic::{AtomicPtr, Ordering};

/// The ABI version this seam speaks: Haro's `native.VERSION`. Haro refuses a library that names a later one.
pub const ABI_VERSION: u32 = 3;

pub const TAG_NIL: u32 = 0;
pub const TAG_INT: u32 = 1;
pub const TAG_NUM: u32 = 2;
pub const TAG_STR: u32 = 3;
pub const TAG_HANDLE: u32 = 4;
pub const TAG_LIST: u32 = 5;
pub const TAG_OBJ: u32 = 6;

/// One value crossing the seam. Sixteen bytes, C layout: an i64, the bits of an f64, or a pointer, read by `tag`;
/// `len` is a text's length in bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RppVal {
    pub bits: u64,
    pub tag: u32,
    pub len: u32,
}

pub type RppFn = unsafe extern "C" fn(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int;
pub type RppRegister = unsafe extern "C" fn(name: *const c_char, f: RppFn);
pub type RppList = *mut c_void;

/// What Haro hands `rpp_init`: fifteen functions, in this order (ABI 3). Lists and handles are the VM's; the engine
/// reaches them only through these.
#[repr(C)]
pub struct HostApi {
    pub register: RppRegister,
    pub list_new: unsafe extern "C" fn() -> RppList,
    pub list_push_num: unsafe extern "C" fn(RppList, f64),
    pub list_push_str: unsafe extern "C" fn(RppList, *const u8, u32),
    pub list_push_list: unsafe extern "C" fn(RppList, RppList),
    pub list_len: unsafe extern "C" fn(RppList) -> u32,
    pub list_tag: unsafe extern "C" fn(RppList, u32) -> u32,
    pub list_num: unsafe extern "C" fn(RppList, u32) -> f64,
    pub list_str: unsafe extern "C" fn(RppList, u32, *mut u32) -> *const u8,
    pub list_list: unsafe extern "C" fn(RppList, u32) -> RppList,
    pub handle_store: unsafe extern "C" fn(*mut c_void) -> f64,
    pub handle_resolve: unsafe extern "C" fn(f64) -> *mut c_void,
    pub handle_state: unsafe extern "C" fn(f64) -> c_int,
    pub handle_release: unsafe extern "C" fn(f64) -> *mut c_void,
    pub handle_retire: unsafe extern "C" fn(*mut c_void) -> c_int,
}

/// Kept from `rpp_init`: the whole of what the engine stores about its host.
static HOST: AtomicPtr<HostApi> = AtomicPtr::new(std::ptr::null_mut());

/// The host's table, once `rpp_init` has run.
pub fn host() -> Option<&'static HostApi> {
    let p = HOST.load(Ordering::Acquire);
    // SAFETY: the only pointer ever stored is the HostApi Haro handed to rpp_init, which lives as long as the process.
    unsafe { p.as_ref() }
}

/// One registered name and the native that answers it.
pub struct Native {
    pub name: &'static CStr,
    pub f: RppFn,
}

/// The body of a library's `rpp_init`: keep the host, quiet the panic hook, register every native. Answers 0, or 1
/// when the host is null.
///
/// # Safety
/// `host` is the table Haro hands `rpp_init`, valid for the life of the process.
pub unsafe fn init(host: *const HostApi, natives: &[Native]) -> c_int {
    if host.is_null() {
        return 1;
    }
    HOST.store(host.cast_mut(), Ordering::Release);
    quiet_panics();
    // SAFETY: host is non-null and is Haro's table; register copies each name before it returns.
    let register = unsafe { (*host).register };
    for n in natives {
        unsafe { register(n.name.as_ptr(), n.f) };
    }
    0
}

thread_local! {
    /// The message of the last panic on this thread, kept by the hook for the refusal that follows it.
    static PANIC_TEXT: RefCell<String> = const { RefCell::new(String::new()) };
    /// The text of the last refusal on this thread. Haro copies it before the native returns to it, so it only has
    /// to outlive the call.
    static MESSAGE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn quiet_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        panic::set_hook(Box::new(|info| {
            let text = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                String::from("a panic with no message")
            };
            PANIC_TEXT.with(|t| *t.borrow_mut() = text);
        }));
    });
}

// ---- handles: engine objects kept in Haro's one handle table (ABI 3) --------------------------------------------------
//
// A handle is a number Haro's table mints for an object of the engine: `generation * 2^32 + slot + 1`, exact in a
// double. Releasing it makes every copy of the number stale (haro vm/src/handles.zig). Every object a Rust group puts
// in the table is a `Held<T>`: a mark, the object's Rust type, then the object. So a handle is refused, never read,
// when it is stale, when the number was never a handle, when its object was made by another library (a Zig one,
// during the move), or when it holds another type. The Zig engine's `getHandle` answers a null pointer for the first
// two, which most bridges turn into a silent 0, and casts the third and fourth without a check.

/// The first word of every object a Rust group keeps in Haro's handle table: "STZRUSTH".
const HELD_MARK: u64 = u64::from_le_bytes(*b"STZRUSTH");

#[repr(C)]
struct Held<T> {
    mark: u64,
    kind: std::any::TypeId,
    value: T,
}

/// Puts `value` in Haro's handle table and answers its handle -- what a native whose declared answer is `handle<T>`
/// returns.
pub fn store<T: 'static>(value: T, a: &Args) -> Result<Answer, Refusal> {
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let held = Box::new(Held { mark: HELD_MARK, kind: std::any::TypeId::of::<T>(), value });
    let p = Box::into_raw(held);
    // SAFETY: handle_store is Haro's; it keeps the pointer and answers the id it minted for it.
    let id = unsafe { (h.handle_store)(p.cast::<c_void>()) };
    match exact_i64(id) {
        Some(n) if n > 0 => Ok(Answer::Int(n)),
        _ => {
            // SAFETY: p came from Box::into_raw just above, and no handle to it was minted.
            drop(unsafe { Box::from_raw(p) });
            Err(a.refuse(format!("Haro's handle table could not keep the object (it answered {id})")))
        }
    }
}

/// What a native whose declared answer is `optional<T>` returns: the object's handle, or the null handle 0 when there
/// is no object (as the Zig bridges answer a null pointer, and as library code tests with StzIsNullValue).
pub fn store_optional<T: 'static>(value: Option<T>, a: &Args) -> Result<Answer, Refusal> {
    match value {
        Some(v) => store(v, a),
        None => Ok(Answer::Int(0)),
    }
}

/// Why a live handle's object is not one of ours of type T.
enum Stranger {
    OtherLibrary,
    OtherType,
}

/// The object's pointer when the object a live handle names is one of ours of type T.
fn held_as<T: 'static>(p: *mut c_void) -> Result<*mut Held<T>, Stranger> {
    // SAFETY: p is non-null and is what Haro's table holds for a live handle: an object some engine library made.
    // Its first eight bytes are read whatever made it; an object of fewer than eight bytes is not allocated by any
    // engine library (the smallest heap block is 16 bytes).
    let mark = unsafe { std::ptr::read_unaligned(p.cast::<u64>()) };
    if mark != HELD_MARK {
        return Err(Stranger::OtherLibrary);
    }
    let held = p.cast::<Held<T>>();
    // SAFETY: the mark says a Rust group made this Held; every Held starts with the same two fields.
    let kind = unsafe { (*held).kind };
    if kind != std::any::TypeId::of::<T>() {
        return Err(Stranger::OtherType);
    }
    Ok(held)
}

/// Refuses a value of the wrong kind with the reason, or answers the object's pointer when it is one of ours of type T.
fn held_at<T: 'static>(a: &Args, k: usize, p: *mut c_void) -> Result<*mut Held<T>, Refusal> {
    held_as::<T>(p).map_err(|s| match s {
        Stranger::OtherLibrary => a.refuse(format!("argument {k} is a handle to an object another library made")),
        Stranger::OtherType => a.refuse(format!("argument {k} is a handle to another kind of object")),
    })
}

// ---- which objects a running call has lent out, for `release_id` ----------------------------------------------------
//
// `Args::handle` lends a reference to an object in the table for the whole call. `release_id` frees an object by an id
// the library kept, so it must not free one that is lent: the reference would point at freed memory. Every object
// lent is noted here by its address, and `call` forgets the notes of its own call when the call ends (a native may
// run another through `call`; the outer call's notes stay).

thread_local! {
    /// The addresses of the objects lent to the calls running on this thread.
    static LENT: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    /// How many native calls are running on this thread.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// A call begins: answers how many lent objects were noted before it.
fn enter_call() -> usize {
    let _ = DEPTH.try_with(|d| d.set(d.get().saturating_add(1)));
    LENT.try_with(|l| l.try_borrow().map_or(0, |v| v.len())).unwrap_or(0)
}

/// A call ends: the objects it lent are forgotten.
fn leave_call(mark: usize) {
    let _ = LENT.try_with(|l| {
        if let Ok(mut v) = l.try_borrow_mut() {
            v.truncate(mark);
        }
    });
    let _ = DEPTH.try_with(|d| d.set(d.get().saturating_sub(1)));
}

fn lend(p: *mut c_void) {
    let _ = LENT.try_with(|l| {
        if let Ok(mut v) = l.try_borrow_mut() {
            v.push(p.addr());
        }
    });
}

/// An object released: its address may be given to a new object in the same call, which is not lent.
fn unlend(p: *mut c_void) {
    let _ = LENT.try_with(|l| {
        if let Ok(mut v) = l.try_borrow_mut() {
            v.retain(|&x| x != p.addr());
        }
    });
}

fn is_lent(p: *mut c_void) -> bool {
    LENT.try_with(|l| l.try_borrow().map_or(true, |v| v.contains(&p.addr()))).unwrap_or(true)
}

fn in_call() -> bool {
    DEPTH.try_with(|d| d.get() > 0).unwrap_or(false)
}

/// SEAM-RETIRE-01: takes out of Haro's table the object of type T that this library stored (`store`) and kept the id
/// of, and answers it; every copy of the id goes stale. For an object that owns others by their ids -- a destroyed
/// family frees its child histograms -- where `Args::release` releases only an id passed in as an argument.
///
/// None when there is nothing to release: the null handle 0, or an id already stale. Refused, releasing nothing: an
/// id that is no handle; an object another library made, or of another type; an object lent to a running call as an
/// argument (`Args::handle`), whose reference is still live; and any call made outside a native call on Haro's thread,
/// where the host's table is not to be touched. The refusal's text names no native: `Args::release_id` adds it.
pub fn release_id<T: 'static>(id: i64) -> Result<Option<T>, String> {
    if id == 0 {
        return Ok(None);
    }
    if !in_call() {
        return Err(String::from("no native call is running on this thread, and a handle is released only during one"));
    }
    const LAST: i64 = 9_007_199_254_740_992; // 2^53: every id up to it is a double exactly
    if !(1..=LAST).contains(&id) {
        return Err(format!("{id} is no handle: a handle is a whole number from 1"));
    }
    // exact: id is a whole number from 1 to 2^53, checked just above
    let fid = id as f64;
    let h = host().ok_or_else(|| String::from("no host: rpp_init has not run"))?;
    // SAFETY: handle_resolve is Haro's; it answers the pointer a live id names, or null.
    let p = unsafe { (h.handle_resolve)(fid) };
    if p.is_null() {
        return Ok(None);
    }
    let held = held_as::<T>(p).map_err(|s| match s {
        Stranger::OtherLibrary => format!("handle {id} names an object another library made"),
        Stranger::OtherType => format!("handle {id} names another kind of object"),
    })?;
    if is_lent(p) {
        return Err(format!("handle {id} names an object lent to this call as an argument, which is not released while lent"));
    }
    // SAFETY: handle_release is Haro's; it retires the id and answers the pointer it held, which is `held`.
    let out = unsafe { (h.handle_release)(fid) };
    if out.cast::<Held<T>>() != held {
        return Err(format!("handle {id}: Haro's table released another object than it named"));
    }
    // SAFETY: held came from Box::into_raw in `store` for this type, the table no longer holds it, and no call has it lent.
    let b = unsafe { Box::from_raw(held) };
    Ok(Some(b.value))
}

/// A call refused: the text Haro raises.
#[derive(Debug)]
pub struct Refusal(pub String);

/// What a native answers.
pub enum Answer {
    /// an integer, exactly
    Int(i64),
    /// a double
    Num(f64),
    /// a text, copied by Haro
    Text(Vec<u8>),
    /// nothing (Haro reads it as an empty text, as it reads a Zig bridge that answers nothing)
    Nil,
    /// a list, built in Haro when the native returns, through the host's list functions (see `Item`)
    List(Vec<Item>),
}

/// A value a native's Rust function returns, turned into an Answer -- refused when it cannot cross exactly (a u64 or
/// a usize past i64's range: Haro's integers are signed and of 64 bits).
pub trait IntoAnswer {
    fn into_answer(self, a: &Args) -> Result<Answer, Refusal>;
}

impl IntoAnswer for i64 {
    fn into_answer(self, _: &Args) -> Result<Answer, Refusal> {
        Ok(Answer::Int(self))
    }
}
impl IntoAnswer for i32 {
    fn into_answer(self, _: &Args) -> Result<Answer, Refusal> {
        Ok(Answer::Int(i64::from(self)))
    }
}
impl IntoAnswer for u32 {
    fn into_answer(self, _: &Args) -> Result<Answer, Refusal> {
        Ok(Answer::Int(i64::from(self)))
    }
}
impl IntoAnswer for u64 {
    fn into_answer(self, a: &Args) -> Result<Answer, Refusal> {
        i64::try_from(self)
            .map(Answer::Int)
            .map_err(|_| a.refuse(format!("the answer {self} passes the largest 64-bit integer Haro holds")))
    }
}
impl IntoAnswer for usize {
    fn into_answer(self, a: &Args) -> Result<Answer, Refusal> {
        i64::try_from(self)
            .map(Answer::Int)
            .map_err(|_| a.refuse(format!("the answer {self} passes the largest 64-bit integer Haro holds")))
    }
}
impl IntoAnswer for f64 {
    fn into_answer(self, _: &Args) -> Result<Answer, Refusal> {
        Ok(Answer::Num(self))
    }
}
impl IntoAnswer for String {
    fn into_answer(self, _: &Args) -> Result<Answer, Refusal> {
        Ok(Answer::Text(self.into_bytes()))
    }
}
impl IntoAnswer for Vec<u8> {
    fn into_answer(self, _: &Args) -> Result<Answer, Refusal> {
        Ok(Answer::Text(self))
    }
}
impl IntoAnswer for () {
    fn into_answer(self, _: &Args) -> Result<Answer, Refusal> {
        Ok(Answer::Nil)
    }
}

// ---- lists: read from an argument, answered as a tree (SEAM-LIST-01) ---------------------------------------------------
//
// A list is Haro's, never the engine's: the engine reads one lent as an argument, and builds one to answer, only through
// the host's list functions (haro vm/src/native.zig, HostApi). Three facts of those functions set every rule here:
//
// * NUMBERS CROSS AS DOUBLES. The host hands the engine every number of a list as a double (list_num) and takes every
//   number as one (list_push_num). It says whether an item is an integer (list_tag), but not which integer past 2^53:
//   there the double it hands over may be the integer's nearest double (2^53 + 1 arrives as 2^53), and nothing tells
//   the two apart. So an integer item is read exactly when its magnitude is below 2^53, and refused from 2^53 on,
//   never rounded. Going out, Haro reads a pushed whole double of magnitude below 2^53 back as an integer (its
//   `narrow`), so an integer answered in a list is exact below 2^53 and refused from it; a whole double below 2^53
//   answered in a list is read back as an integer too, which is Haro's rule for every number it is handed.
// * NOTHING HAS NO PUSH. An item answered as nothing is pushed as the empty text: how Haro reads a native's Nil answer,
//   and how the Zig bridges answer JSON's null. An object of the program inside a list is shown to the engine by its
//   place only (list_tag answers `obj`, and nothing reads it), so it is read as `Item::Object` and cannot be answered.
// * ONE OWNERSHIP RULE. A list from list_new holds one reference for the engine; list_push_list hands that reference to
//   the parent, after which the inner list is never touched; the list placed in the answer slot hands its reference to
//   the VM. So an answer is built children first, each child list finished and then handed to its parent once -- and
//   the whole answer is checked BEFORE the first list is made, so a refused answer leaves no list behind. A list lent
//   as an argument is valid for the call, and its texts with it: the engine has no way to change it.

/// 2^53: every integer of smaller magnitude crosses a list's double exactly, both ways.
const LIST_EXACT: f64 = 9_007_199_254_740_992.0;
const LIST_EXACT_U: u64 = 9_007_199_254_740_992;

/// The deepest nesting `Args::list_any` reads, the argument itself being level 1; deeper is refused. It bounds the
/// stack the read tree takes to drop, and stops a list that held itself.
pub const LIST_DEPTH: usize = 1000;

/// Why an integer item past 2^53 is refused, after the item's place.
const LIST_INT_PAST: &str = "is an integer of magnitude 2^53 or more, which the host hands the engine as a double that may \
                             not be that integer, so it cannot be read exactly";

/// One item of a list crossing the seam: read from a list argument by `Args::list_any`, or answered in a list
/// (`Answer::List`, `list_answer`).
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// nothing. Answered as the empty text, the only nothing the host can push.
    Nil,
    /// an integer, exactly: of magnitude below 2^53, read or answered
    Int(i64),
    /// a double (a decimal of Haro's arrives as the double the host converts it to)
    Num(f64),
    /// a text's bytes, copied
    Text(Vec<u8>),
    /// a list inside the list
    List(Vec<Item>),
    /// an object of the program inside a list, of which the host shows the engine nothing but its place. Read only:
    /// an answer holding one is refused.
    Object,
}

/// A value a native answers as one item of a list.
pub trait IntoItem {
    fn into_item(self, a: &Args) -> Result<Item, Refusal>;
}

impl IntoItem for Item {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(self)
    }
}
impl IntoItem for i64 {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Int(self))
    }
}
impl IntoItem for i32 {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Int(i64::from(self)))
    }
}
impl IntoItem for u32 {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Int(i64::from(self)))
    }
}
impl IntoItem for u16 {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Int(i64::from(self)))
    }
}
impl IntoItem for u64 {
    fn into_item(self, a: &Args) -> Result<Item, Refusal> {
        i64::try_from(self)
            .map(Item::Int)
            .map_err(|_| a.refuse(format!("the answer {self} passes the largest 64-bit integer Haro holds")))
    }
}
impl IntoItem for usize {
    fn into_item(self, a: &Args) -> Result<Item, Refusal> {
        i64::try_from(self)
            .map(Item::Int)
            .map_err(|_| a.refuse(format!("the answer {self} passes the largest 64-bit integer Haro holds")))
    }
}
impl IntoItem for f64 {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Num(self))
    }
}
/// true and false as 1 and 0, as Haro hands a boolean to a native
impl IntoItem for bool {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Int(i64::from(self)))
    }
}
impl IntoItem for String {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Text(self.into_bytes()))
    }
}
impl IntoItem for &str {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Text(self.as_bytes().to_vec()))
    }
}
/// a text, as a `Vec<u8>` answer is everywhere at the seam
impl IntoItem for Vec<u8> {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Text(self))
    }
}
impl IntoItem for &[u8] {
    fn into_item(self, _: &Args) -> Result<Item, Refusal> {
        Ok(Item::Text(self.to_vec()))
    }
}
/// None is nothing (`Item::Nil`)
impl<T: IntoItem> IntoItem for Option<T> {
    fn into_item(self, a: &Args) -> Result<Item, Refusal> {
        match self {
            Some(x) => x.into_item(a),
            None => Ok(Item::Nil),
        }
    }
}
/// a nested list
impl<T: IntoItem> IntoItem for Vec<T> {
    fn into_item(self, a: &Args) -> Result<Item, Refusal> {
        let mut items = Vec::with_capacity(self.len());
        for x in self {
            items.push(x.into_item(a)?);
        }
        Ok(Item::List(items))
    }
}

/// What a native whose declared answer is `list` returns: its items as a Haro list -- `Vec<f64>`, `Vec<i64>`,
/// `Vec<String>`, `Vec<Vec<u8>>` (texts), `Vec<Vec<f64>>` (nested), `Vec<Option<i64>>`, `Vec<Item>` (mixed), and so on.
pub fn list_answer<T: IntoItem>(items: Vec<T>, a: &Args) -> Result<Answer, Refusal> {
    let mut out = Vec::with_capacity(items.len());
    for x in items {
        out.push(x.into_item(a)?);
    }
    Ok(Answer::List(out))
}

/// The place of an item in nested lists, for a refusal: `item 3, item 1`, from each level's 1-based position.
fn item_path(places: impl Iterator<Item = usize>) -> String {
    places.map(|i| format!("item {i}")).collect::<Vec<_>>().join(", ")
}

/// Checks an answer's list before any list is made: every integer below 2^53 in magnitude, every text under 4 GiB, no
/// object. Walked with a stack of its own, so a deep answer takes no deep recursion here.
fn check_list(items: &[Item]) -> Result<(), String> {
    // each level: its items, and how many of them are checked (so the last checked is item `n`, 1-based)
    let mut stack: Vec<(&[Item], usize)> = vec![(items, 0)];
    while let Some(top) = stack.last_mut() {
        let (level, done) = (top.0, top.1);
        let Some(item) = level.get(done) else {
            stack.pop();
            continue;
        };
        top.1 = done + 1;
        let why = match item {
            Item::Int(x) if x.unsigned_abs() >= LIST_EXACT_U => Some(format!(
                "is the integer {x}, and a list's numbers cross the host as doubles, which Haro reads back as integers \
                 only below 2^53 in magnitude"
            )),
            Item::Text(t) if u32::try_from(t.len()).is_err() => {
                Some(format!("is a text of {} bytes, past the 4 GiB a text crosses the seam in", t.len()))
            }
            Item::Object => Some(String::from("is an object of the program, which the engine cannot make")),
            Item::List(children) => {
                stack.push((children, 0));
                None
            }
            Item::Nil | Item::Int(_) | Item::Num(_) | Item::Text(_) => None,
        };
        if let Some(why) = why {
            return Err(format!("in the answer, {}, {why}", item_path(stack.iter().map(|l| l.1))));
        }
    }
    Ok(())
}

/// Adds one item that is not a list to a list being built.
///
/// # Safety
/// `list` was made by the host's list_new for this answer and is not yet handed on; the answer was checked.
unsafe fn push_item(h: &HostApi, list: RppList, item: &Item) {
    match item {
        Item::Nil => {
            // SAFETY: list_push_str is Haro's, given a list it made; it copies no byte of an empty text.
            unsafe { (h.list_push_str)(list, EMPTY.as_ptr(), 0) }
        }
        Item::Int(x) => {
            // exact: check_list let through only magnitudes below 2^53, which a double holds
            let d = *x as f64;
            // SAFETY: list_push_num is Haro's, given a list it made.
            unsafe { (h.list_push_num)(list, d) }
        }
        Item::Num(f) => {
            // SAFETY: list_push_num is Haro's, given a list it made.
            unsafe { (h.list_push_num)(list, *f) }
        }
        Item::Text(t) => {
            // check_list let through only texts whose length fits u32
            if let Ok(n) = u32::try_from(t.len()) {
                // SAFETY: list_push_str is Haro's, given a list it made; it copies the n bytes of t.
                unsafe { (h.list_push_str)(list, t.as_ptr(), n) }
            }
        }
        // never here: a list is built by `build_list`, and check_list refused an object
        Item::List(_) | Item::Object => {}
    }
}

/// Builds the answer's list in Haro and answers the value that hands it to the VM.
fn build_list(native: &str, items: &[Item]) -> Result<RppVal, String> {
    check_list(items).map_err(|why| format!("{native}: {why}"))?;
    let h = host().ok_or_else(|| format!("{native}: no host: rpp_init has not run"))?;
    // SAFETY: list_new is Haro's; the list holds one reference for the engine, which the answer slot hands to the VM.
    let root = unsafe { (h.list_new)() };
    if root.is_null() {
        return Err(format!("{native}: Haro could not make a list for the answer"));
    }
    // each level: the items still to add, and the list they go into
    let mut stack: Vec<(std::slice::Iter<'_, Item>, RppList)> = vec![(items.iter(), root)];
    while let Some((rest, list)) = stack.last_mut() {
        let list = *list;
        match rest.next() {
            Some(Item::List(children)) => {
                // SAFETY: as for the root
                let sub = unsafe { (h.list_new)() };
                if sub.is_null() {
                    // The host makes a list whenever it made the first one; were it to fail here, the lists made so
                    // far stay unreferenced, which a refusal reports and a shortened answer would hide.
                    return Err(format!("{native}: Haro could not make a list for the answer"));
                }
                stack.push((children.iter(), sub));
            }
            // SAFETY: `list` was made by list_new in this build and is not yet handed on; the answer was checked.
            Some(item) => unsafe { push_item(h, list, item) },
            None => {
                stack.pop();
                if let Some((_, parent)) = stack.last() {
                    // SAFETY: list_push_list is Haro's: `list` is finished, its one reference passes to its parent,
                    // and it is not touched again.
                    unsafe { (h.list_push_list)(*parent, list) };
                }
            }
        }
    }
    let bits = u64::try_from(root.expose_provenance())
        .map_err(|_| format!("{native}: the answer's list has an address past 64 bits"))?;
    Ok(RppVal { bits, tag: TAG_LIST, len: 0 })
}

/// The bytes of text item `i` of a list.
///
/// # Safety
/// `list` is lent for the call (or is inside a list lent), `i` is 1-based inside it, and the item is a text. The bytes
/// are the VM's and live as long as the list, the whole call: the engine has no way to change a list lent to it.
unsafe fn text_item<'t>(h: &HostApi, list: RppList, i: u32) -> &'t [u8] {
    let mut len: u32 = 0;
    // SAFETY: as this function's contract says; list_str writes the text's length and answers its bytes.
    let p = unsafe { (h.list_str)(list, i, &raw mut len) };
    let n = usize::try_from(len).unwrap_or(0);
    if p.is_null() || n == 0 {
        return &[];
    }
    // SAFETY: the host answers n bytes at p, valid for the call.
    unsafe { std::slice::from_raw_parts(p, n) }
}

/// Item `i` (1-based) of a list lent for the call, as the double the host hands over; its tag when it is no number.
///
/// The host answers 0 for an item that is no number (haro vm/src/main.zig, hostListNum), so any other answer is a
/// number's and the item's tag is asked for only on a 0: one crossing an item instead of two (RUST-LISTREAD-01).
pub fn list_number(h: &HostApi, list: RppList, i: u32) -> Result<f64, u32> {
    // SAFETY: list_num is Haro's; it checks the list for null and i against its length.
    let d = unsafe { (h.list_num)(list, i) };
    if d != 0.0 {
        return Ok(d);
    }
    // SAFETY: as above, list_tag.
    let tag = unsafe { (h.list_tag)(list, i) };
    if tag == TAG_INT || tag == TAG_NUM { Ok(d) } else { Err(tag) }
}

/// The integer an integer item is, from the double the host hands over for it: exact below 2^53 in magnitude, None from
/// 2^53 on (the double may be the integer's nearest, not the integer).
fn list_int(d: f64) -> Option<i64> {
    if d.abs() < LIST_EXACT { exact_i64(d) } else { None }
}

/// The arguments of one call, read through the input rule.
pub struct Args<'a> {
    native: &'static str,
    vals: &'a [RppVal],
}

/// A double that is a whole number inside i64's range, as that i64; None for a fraction, a number past the range,
/// infinity and NaN.
pub fn exact_i64(f: f64) -> Option<i64> {
    if !f.is_finite() || f.fract() != 0.0 {
        return None;
    }
    // -2^63 is a double exactly and is i64::MIN; 2^63 is the first double past i64::MAX.
    if !(-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&f) {
        return None;
    }
    // exact: f is whole and inside i64's range, both checked above (each `as` of this file follows such a check)
    Some(f as i64)
}

fn kind(tag: u32) -> &'static str {
    match tag {
        TAG_NIL => "nothing",
        TAG_INT | TAG_NUM => "a number",
        TAG_STR => "a text",
        TAG_HANDLE => "a handle",
        TAG_LIST => "a list",
        TAG_OBJ => "an object",
        _ => "a value of an unknown kind",
    }
}

/// A double that is a whole number inside u64's range, as that u64; None otherwise.
pub fn exact_u64(f: f64) -> Option<u64> {
    if !f.is_finite() || f.fract() != 0.0 || !(0.0..18_446_744_073_709_551_616.0).contains(&f) {
        return None;
    }
    // exact: f is whole and inside u64's range, both checked above
    Some(f as u64)
}

impl<'a> Args<'a> {
    /// A refusal of this call, naming the native.
    pub fn refuse(&self, text: String) -> Refusal {
        Refusal(format!("{}: {}", self.native, text))
    }

    /// How many arguments the call carries: for a native written by hand that takes more than one form.
    pub fn count(&self) -> usize {
        self.vals.len()
    }

    /// The call carries exactly `n` arguments.
    pub fn expect(&self, n: usize) -> Result<(), Refusal> {
        let got = self.vals.len();
        if got == n {
            return Ok(());
        }
        let s = if n == 1 { "" } else { "s" };
        let verb = if got == 1 { "was" } else { "were" };
        Err(self.refuse(format!("takes {n} argument{s}, and {got} {verb} given")))
    }

    fn at(&self, k: usize) -> Result<RppVal, Refusal> {
        match k.checked_sub(1).and_then(|i| self.vals.get(i)) {
            Some(v) => Ok(*v),
            None => Err(self.refuse(format!("argument {k} is missing"))),
        }
    }

    /// Argument `k` (1-based, as Haro counts), an integer of 64 bits.
    pub fn i64(&self, k: usize) -> Result<i64, Refusal> {
        let v = self.at(k)?;
        match v.tag {
            TAG_INT => Ok(v.bits.cast_signed()),
            TAG_NUM => {
                let f = f64::from_bits(v.bits);
                match exact_i64(f) {
                    Some(x) => Ok(x),
                    None if f.is_finite() && f.fract() != 0.0 => {
                        Err(self.refuse(format!("argument {k} is {f}, which is no whole number")))
                    }
                    None => Err(self.refuse(format!("argument {k} is {f}, outside the range of a 64-bit integer"))),
                }
            }
            t => Err(self.refuse(format!("argument {k} is {} where a number is wanted", kind(t)))),
        }
    }

    /// Argument `k`, an integer of 32 bits.
    pub fn i32(&self, k: usize) -> Result<i32, Refusal> {
        let x = self.i64(k)?;
        i32::try_from(x).map_err(|_| self.refuse(format!("argument {k} is {x}, outside the range of a 32-bit integer")))
    }

    /// Argument `k`, an unsigned integer of 16 bits.
    pub fn u16(&self, k: usize) -> Result<u16, Refusal> {
        let x = self.i64(k)?;
        u16::try_from(x)
            .map_err(|_| self.refuse(format!("argument {k} is {x}, outside the range of an unsigned 16-bit integer")))
    }

    /// Argument `k`, an unsigned integer of 32 bits.
    pub fn u32(&self, k: usize) -> Result<u32, Refusal> {
        let x = self.i64(k)?;
        u32::try_from(x)
            .map_err(|_| self.refuse(format!("argument {k} is {x}, outside the range of an unsigned 32-bit integer")))
    }

    /// Argument `k`, an unsigned integer of 64 bits: a Haro integer from 0, or a whole double below 2^64.
    pub fn u64(&self, k: usize) -> Result<u64, Refusal> {
        let v = self.at(k)?;
        match v.tag {
            TAG_INT => {
                let x = v.bits.cast_signed();
                u64::try_from(x).map_err(|_| {
                    self.refuse(format!("argument {k} is {x}, outside the range of an unsigned 64-bit integer"))
                })
            }
            TAG_NUM => {
                let f = f64::from_bits(v.bits);
                if f.is_finite() && f.fract() != 0.0 {
                    return Err(self.refuse(format!("argument {k} is {f}, which is no whole number")));
                }
                exact_u64(f).ok_or_else(|| {
                    self.refuse(format!("argument {k} is {f}, outside the range of an unsigned 64-bit integer"))
                })
            }
            t => Err(self.refuse(format!("argument {k} is {} where a number is wanted", kind(t)))),
        }
    }

    /// Argument `k`, a size or an index.
    pub fn usize(&self, k: usize) -> Result<usize, Refusal> {
        let x = self.u64(k)?;
        usize::try_from(x).map_err(|_| self.refuse(format!("argument {k} is {x}, past the largest size of this machine")))
    }

    /// Argument `k`, a double. A Haro integer is taken when a double holds it exactly (magnitude up to 2^53).
    pub fn f64(&self, k: usize) -> Result<f64, Refusal> {
        let v = self.at(k)?;
        match v.tag {
            TAG_NUM => Ok(f64::from_bits(v.bits)),
            TAG_INT => {
                let x = v.bits.cast_signed();
                const EXACT: i64 = 9_007_199_254_740_992; // 2^53
                if (-EXACT..=EXACT).contains(&x) {
                    // exact: every integer of magnitude up to 2^53 is a double
                    Ok(x as f64)
                } else {
                    Err(self.refuse(format!("argument {k} is {x}, which a double cannot hold exactly")))
                }
            }
            t => Err(self.refuse(format!("argument {k} is {} where a number is wanted", kind(t)))),
        }
    }

    /// Argument `k`, a finite double: NaN and the infinities are refused.
    pub fn finite(&self, k: usize) -> Result<f64, Refusal> {
        let f = self.f64(k)?;
        if f.is_finite() {
            Ok(f)
        } else {
            Err(self.refuse(format!("argument {k} is {f}, and a finite number is wanted")))
        }
    }

    /// The number argument `k` holds when it is read as a handle: a whole number from 1 to 2^53.
    fn handle_id(&self, k: usize) -> Result<f64, Refusal> {
        let v = self.at(k)?;
        let n = match v.tag {
            TAG_INT => Some(v.bits.cast_signed()),
            TAG_NUM => exact_i64(f64::from_bits(v.bits)),
            t => return Err(self.refuse(format!("argument {k} is {} where a handle is wanted", kind(t)))),
        };
        const LAST: i64 = 9_007_199_254_740_992; // 2^53: every id up to it is a double exactly
        match n {
            // exact: a whole number from 1 to 2^53 is a double
            Some(x) if (1..=LAST).contains(&x) => Ok(x as f64),
            _ => Err(self.refuse(format!("argument {k} is no handle: a handle is a whole number from 1"))),
        }
    }

    /// Argument `k`, the object of type T a live handle names, lent for the call. Refused when the handle is stale,
    /// was never a handle, names an object another library made, or names another type.
    pub fn handle<T: 'static>(&self, k: usize) -> Result<&'a T, Refusal> {
        let id = self.handle_id(k)?;
        let h = host().ok_or_else(|| self.refuse(String::from("no host: rpp_init has not run")))?;
        // SAFETY: handle_resolve is Haro's; it answers the pointer a live id names, or null.
        let p = unsafe { (h.handle_resolve)(id) };
        if p.is_null() {
            return Err(self.refuse(format!(
                "argument {k} is no live handle: its object was destroyed, or the number was never a handle"
            )));
        }
        let held = held_at::<T>(self, k, p)?;
        // noted, so `release_id` does not free it while this reference lives
        lend(p);
        // SAFETY: held is a live Held<T> this library's type made; it stays in the table for the whole call, since
        // only a release takes it out, and a release takes it by value.
        Ok(unsafe { &(*held).value })
    }

    /// Argument `k`, an object of type T or no object: the null handle 0 and Haro's empty value are "no object" (None),
    /// as the Zig engine reads them and as library code passes them; anything else must be a live handle of type T.
    pub fn nullable<T: 'static>(&self, k: usize) -> Result<Option<&'a T>, Refusal> {
        let v = self.at(k)?;
        let null = match v.tag {
            TAG_INT => v.bits == 0,
            TAG_NUM => f64::from_bits(v.bits) == 0.0,
            TAG_STR | TAG_NIL => v.len == 0,
            _ => false,
        };
        if null { Ok(None) } else { self.handle::<T>(k).map(Some) }
    }

    /// Argument `k`, released: the object of type T comes out of Haro's table, and every copy of its handle goes
    /// stale. A stale handle releases nothing (None), as in the Zig engine; any other wrong value is refused, and an
    /// object of another library or type is refused before anything is released.
    pub fn release<T: 'static>(&self, k: usize) -> Result<Option<T>, Refusal> {
        // the null handle 0 and Haro's empty value release nothing, as the Zig engine's releaseParam reads them
        let v = self.at(k)?;
        let null = match v.tag {
            TAG_INT => v.bits == 0,
            TAG_NUM => f64::from_bits(v.bits) == 0.0,
            TAG_STR | TAG_NIL => v.len == 0,
            _ => false,
        };
        if null {
            return Ok(None);
        }
        let id = self.handle_id(k)?;
        let h = host().ok_or_else(|| self.refuse(String::from("no host: rpp_init has not run")))?;
        // SAFETY: as in `handle`
        let p = unsafe { (h.handle_resolve)(id) };
        if p.is_null() {
            return Ok(None);
        }
        let held = held_at::<T>(self, k, p)?;
        // SAFETY: handle_release is Haro's; it retires the id and answers the pointer it held, which is `held`.
        let out = unsafe { (h.handle_release)(id) };
        if out.cast::<Held<T>>() != held {
            return Err(self.refuse(format!("argument {k}: Haro's table released another object than it named")));
        }
        // its address may be given to an object stored later in this call, which is not lent
        unlend(p);
        // SAFETY: held came from Box::into_raw in `store` for this type, and the table no longer holds it.
        let b = unsafe { Box::from_raw(held) };
        Ok(Some(b.value))
    }

    /// `release_id` (SEAM-RETIRE-01) for a native: the object of type T this library stored and kept the id of, taken
    /// out of Haro's table; a refusal names the native.
    pub fn release_id<T: 'static>(&self, id: i64) -> Result<Option<T>, Refusal> {
        release_id::<T>(id).map_err(|e| self.refuse(e))
    }

    /// RUST-ODE-SEAM-01: item `i` of list argument `k`, whose number `id` the native read from the list, taken as a
    /// handle -- the object of type T it names, lent for the call as `handle` lends an argument's (the seam has no type
    /// for a list of handles). Refused as `handle` refuses, naming the item: a number that is no whole number from 1
    /// (zero and a fraction included), a stale id, an object another library made, an object of another type.
    pub fn handle_in_list<T: 'static>(&self, k: usize, i: usize, id: f64) -> Result<&'a T, Refusal> {
        const LAST: i64 = 9_007_199_254_740_992; // 2^53: every id up to it is a double exactly
        let fid = match exact_i64(id) {
            // exact: a whole number from 1 to 2^53 is a double
            Some(x) if (1..=LAST).contains(&x) => x as f64,
            _ => return Err(self.refuse(format!("argument {k}, item {i}, is no handle: a handle is a whole number from 1"))),
        };
        let h = host().ok_or_else(|| self.refuse(String::from("no host: rpp_init has not run")))?;
        // SAFETY: handle_resolve is Haro's; it answers the pointer a live id names, or null.
        let p = unsafe { (h.handle_resolve)(fid) };
        if p.is_null() {
            return Err(self.refuse(format!(
                "argument {k}, item {i}, is no live handle: its object was destroyed, or the number was never a handle"
            )));
        }
        let held = held_as::<T>(p).map_err(|s| match s {
            Stranger::OtherLibrary => {
                self.refuse(format!("argument {k}, item {i}, is a handle to an object another library made"))
            }
            Stranger::OtherType => self.refuse(format!("argument {k}, item {i}, is a handle to another kind of object")),
        })?;
        // noted, so `release_id` does not free it while this reference lives
        lend(p);
        // SAFETY: as in `handle`: held is a live Held<T> this library's type made, and it stays in the table for the
        // whole call, since only a release takes it out, and a release takes it by value.
        Ok(unsafe { &(*held).value })
    }

    // ---- list arguments (SEAM-LIST-01; the rules are above the list section) ----------------------------------------

    /// Argument `k`, a list lent for the call, and the host to read it with.
    fn list_of(&self, k: usize, wanted: &str) -> Result<(&'static HostApi, RppList), Refusal> {
        let v = self.at(k)?;
        if v.tag != TAG_LIST {
            return Err(self.refuse(format!("argument {k} is {} where {wanted} is wanted", kind(v.tag))));
        }
        let h = host().ok_or_else(|| self.refuse(String::from("no host: rpp_init has not run")))?;
        let addr =
            usize::try_from(v.bits).map_err(|_| self.refuse(format!("argument {k} is a list this machine cannot address")))?;
        Ok((h, std::ptr::with_exposed_provenance_mut::<c_void>(addr)))
    }

    /// How many items a list lent for the call holds.
    fn list_len(h: &HostApi, list: RppList) -> u32 {
        // SAFETY: list_len is Haro's, given a list lent for the call (or inside one lent).
        unsafe { (h.list_len)(list) }
    }

    /// Item `i` of argument `k`'s list, a double: a number item as the host hands it, an integer item when a double
    /// holds it exactly (below 2^53 in magnitude).
    fn list_double(&self, h: &HostApi, list: RppList, k: usize, i: u32) -> Result<f64, Refusal> {
        // one crossing for most items (RUST-LISTREAD-01): not 0, so a number; below 2^53, so exact if an integer
        // SAFETY: list_num is Haro's; the list is lent for the call and i is 1-based inside it.
        let d = unsafe { (h.list_num)(list, i) };
        if d != 0.0 && d.abs() < LIST_EXACT {
            return Ok(d);
        }
        // SAFETY: list_tag is Haro's; the list is lent for the call and i is 1-based inside it.
        let tag = unsafe { (h.list_tag)(list, i) };
        if tag != TAG_INT && tag != TAG_NUM {
            return Err(self.refuse(format!("argument {k}, item {i}, is {} where a number is wanted", kind(tag))));
        }
        if tag == TAG_INT && list_int(d).is_none() {
            return Err(self.refuse(format!("argument {k}, item {i}, {LIST_INT_PAST}")));
        }
        Ok(d)
    }

    /// Argument `k`, a list of numbers, as doubles: a Haro integer is taken when a double holds it exactly (magnitude
    /// below 2^53). NaN and the infinities are taken; `list_finite` refuses them.
    pub fn list_f64(&self, k: usize) -> Result<Vec<f64>, Refusal> {
        let (h, list) = self.list_of(k, "a list of numbers")?;
        let n = Self::list_len(h, list);
        let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
        for i in 1..=n {
            out.push(self.list_double(h, list, k, i)?);
        }
        Ok(out)
    }

    /// Argument `k`, a list of finite numbers: as `list_f64`, and NaN and the infinities are refused.
    pub fn list_finite(&self, k: usize) -> Result<Vec<f64>, Refusal> {
        let (h, list) = self.list_of(k, "a list of numbers")?;
        let n = Self::list_len(h, list);
        let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
        for i in 1..=n {
            let d = self.list_double(h, list, k, i)?;
            if !d.is_finite() {
                return Err(self.refuse(format!("argument {k}, item {i}, is {d}, and a finite number is wanted")));
            }
            out.push(d);
        }
        Ok(out)
    }

    /// Argument `k`, a list of 64-bit integers. An integer item is read exactly below 2^53 in magnitude and refused
    /// from it (the host hands it over as a double; see the list rules); a double item is taken when it is a whole
    /// number inside i64's range, as `i64` takes a double argument.
    pub fn list_i64(&self, k: usize) -> Result<Vec<i64>, Refusal> {
        let (h, list) = self.list_of(k, "a list of integers")?;
        let n = Self::list_len(h, list);
        let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
        for i in 1..=n {
            // one crossing for most items, as in `list_double`; a whole number below 2^53 reads the same from either tag
            // SAFETY: list_num is Haro's; the list is lent for the call and i is 1-based inside it.
            let d = unsafe { (h.list_num)(list, i) };
            if d != 0.0
                && let Some(x) = list_int(d)
            {
                out.push(x);
                continue;
            }
            // SAFETY: list_tag is Haro's; as above.
            let tag = unsafe { (h.list_tag)(list, i) };
            if tag != TAG_INT && tag != TAG_NUM {
                return Err(self.refuse(format!("argument {k}, item {i}, is {} where a number is wanted", kind(tag))));
            }
            let x = if tag == TAG_INT {
                list_int(d).ok_or_else(|| self.refuse(format!("argument {k}, item {i}, {LIST_INT_PAST}")))?
            } else {
                match exact_i64(d) {
                    Some(x) => x,
                    None if d.is_finite() && d.fract() != 0.0 => {
                        return Err(self.refuse(format!("argument {k}, item {i}, is {d}, which is no whole number")));
                    }
                    None => {
                        return Err(self.refuse(format!(
                            "argument {k}, item {i}, is {d}, outside the range of a 64-bit integer"
                        )));
                    }
                }
            };
            out.push(x);
        }
        Ok(out)
    }

    /// Argument `k`, a list of texts, their bytes as Haro holds them, lent for the call.
    pub fn list_bytes(&self, k: usize) -> Result<Vec<&'a [u8]>, Refusal> {
        let (h, list) = self.list_of(k, "a list of texts")?;
        let n = Self::list_len(h, list);
        let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
        for i in 1..=n {
            // SAFETY: list_tag is Haro's; the list is lent for the call and i is 1-based inside it.
            let tag = unsafe { (h.list_tag)(list, i) };
            if tag != TAG_STR {
                return Err(self.refuse(format!("argument {k}, item {i}, is {} where a text is wanted", kind(tag))));
            }
            // SAFETY: the list is lent for the call, i is inside it, and the item is a text.
            out.push(unsafe { text_item(h, list, i) });
        }
        Ok(out)
    }

    /// Argument `k`, a list of texts that must each be UTF-8: one that is not is refused, never repaired.
    pub fn list_text(&self, k: usize) -> Result<Vec<&'a str>, Refusal> {
        let raw = self.list_bytes(k)?;
        let mut out = Vec::with_capacity(raw.len());
        for (j, b) in raw.into_iter().enumerate() {
            let s = std::str::from_utf8(b).map_err(|e| {
                self.refuse(format!("argument {k}, item {}, is no UTF-8 text (from byte {})", j + 1, e.valid_up_to() + 1))
            })?;
            out.push(s);
        }
        Ok(out)
    }

    /// Argument `k`, a list of any items, nested lists included (`Item`): nothing, an integer (exact below 2^53 in
    /// magnitude, refused from it), a double, a text (copied), a list, or an object of the program (its place only).
    /// Read with a stack of its own; a list nested deeper than `LIST_DEPTH` levels is refused.
    pub fn list_any(&self, k: usize) -> Result<Vec<Item>, Refusal> {
        /// One list being read: the list, its length, how many of its items are read, and those items.
        struct Level {
            list: RppList,
            len: u32,
            read: u32,
            items: Vec<Item>,
        }
        let open = |h: &HostApi, list: RppList| {
            let len = Self::list_len(h, list);
            Level { list, len, read: 0, items: Vec::with_capacity(usize::try_from(len).unwrap_or(0)) }
        };
        let place = |stack: &[Level]| {
            let at = item_path(stack.iter().filter_map(|l| usize::try_from(l.read).ok()));
            format!("argument {k}, {at},")
        };
        let (h, root) = self.list_of(k, "a list")?;
        let mut stack = vec![open(h, root)];
        while let Some(top) = stack.last_mut() {
            if top.read == top.len {
                let Some(done) = stack.pop() else { break };
                match stack.last_mut() {
                    Some(parent) => parent.items.push(Item::List(done.items)),
                    None => return Ok(done.items),
                }
                continue;
            }
            // read < len, so this cannot overflow
            top.read += 1;
            let (list, i) = (top.list, top.read);
            // SAFETY: list_tag is Haro's; the list is lent for the call (or inside one lent), and i is 1-based inside it.
            let tag = unsafe { (h.list_tag)(list, i) };
            let item = match tag {
                TAG_NIL => Item::Nil,
                TAG_INT => {
                    // SAFETY: as above; the item is a number.
                    let d = unsafe { (h.list_num)(list, i) };
                    match list_int(d) {
                        Some(x) => Item::Int(x),
                        None => return Err(self.refuse(format!("{} {LIST_INT_PAST}", place(stack.as_slice())))),
                    }
                }
                // SAFETY: as above; the item is a number.
                TAG_NUM => Item::Num(unsafe { (h.list_num)(list, i) }),
                // SAFETY: the list is lent for the call, i is inside it, and the item is a text.
                TAG_STR => Item::Text(unsafe { text_item(h, list, i) }.to_vec()),
                TAG_OBJ => Item::Object,
                TAG_LIST => {
                    if stack.len() >= LIST_DEPTH {
                        return Err(self.refuse(format!(
                            "{} is a list nested deeper than {LIST_DEPTH} levels, the deepest read",
                            place(stack.as_slice())
                        )));
                    }
                    // SAFETY: list_list is Haro's; the item is a list, lent with its parent.
                    let sub = unsafe { (h.list_list)(list, i) };
                    stack.push(open(h, sub));
                    continue;
                }
                t => return Err(self.refuse(format!("{} is {}", place(stack.as_slice()), kind(t)))),
            };
            if let Some(top) = stack.last_mut() {
                top.items.push(item);
            }
        }
        Ok(Vec::new())
    }

    /// Argument `k`, a text's bytes as Haro holds them, lent for the call.
    pub fn bytes(&self, k: usize) -> Result<&'a [u8], Refusal> {
        let v = self.at(k)?;
        if v.tag != TAG_STR {
            return Err(self.refuse(format!("argument {k} is {} where a text is wanted", kind(v.tag))));
        }
        if v.len == 0 {
            return Ok(&[]);
        }
        let len = usize::try_from(v.len).unwrap_or(0);
        // SAFETY: a text argument is `len` bytes at `bits`, lent by Haro for the call (haro native.zig, RppVal.str).
        Ok(unsafe { std::slice::from_raw_parts(v.bits as *const u8, len) })
    }

    /// Argument `k`, a text that must be UTF-8: a text that is not is refused, never repaired.
    pub fn text(&self, k: usize) -> Result<&'a str, Refusal> {
        let b = self.bytes(k)?;
        std::str::from_utf8(b)
            .map_err(|e| self.refuse(format!("argument {k} is no UTF-8 text (from byte {})", e.valid_up_to() + 1)))
    }
}

thread_local! {
    /// The last text answered on this thread; Haro copies it before the call returns to the program.
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// What an empty text answer points at.
static EMPTY: [u8; 1] = [0];

/// An empty text with room for `bytes` bytes, or the refusal when the memory for them cannot be had. For an answer whose
/// length a caller's number says: a plain allocation that fails ends the program, and no `try` catches that
/// (SECURITY-HUGEASK-01). None is a length past what a number of this machine counts.
pub fn room(bytes: Option<usize>) -> Result<Vec<u8>, String> {
    let Some(n) = bytes else {
        return Err(String::from("the answer is longer than the memory of any machine"));
    };
    let mut v = Vec::new();
    match v.try_reserve_exact(n) {
        Ok(()) => Ok(v),
        Err(_) => Err(format!("the answer would be {n} bytes, and there is no memory for it")),
    }
}

/// The length of a text answer as Haro's seam carries it; a longer text is refused, never cut.
pub fn text_len(bytes: usize) -> Result<u32, String> {
    u32::try_from(bytes).map_err(|_| {
        format!("the answer is {bytes} bytes, past the longest text Haro holds (4,294,967,295 bytes)")
    })
}

/// Writes the answer into `out`; a list answer that cannot be built is refused instead (its text answered).
fn answer(native: &str, out: *mut RppVal, a: Answer) -> Result<(), String> {
    let v = match a {
        Answer::List(items) => build_list(native, &items)?,
        Answer::Int(x) => RppVal { bits: x.cast_unsigned(), tag: TAG_INT, len: 0 },
        Answer::Num(f) => RppVal { bits: f.to_bits(), tag: TAG_NUM, len: 0 },
        Answer::Nil => RppVal { bits: 0, tag: TAG_NIL, len: 0 },
        // an empty text needs no storage: Haro copies no byte of it
        Answer::Text(bytes) if bytes.is_empty() => RppVal { bits: EMPTY.as_ptr() as u64, tag: TAG_STR, len: 0 },
        Answer::Text(bytes) => {
            let len = text_len(bytes.len()).map_err(|why| format!("{native}: {why}"))?;
            TEXT.with(|t| {
                let mut t = t.borrow_mut();
                *t = bytes;
                RppVal { bits: t.as_ptr() as u64, tag: TAG_STR, len }
            })
        }
    };
    // SAFETY: out is the answer slot Haro passes with every call.
    unsafe { *out = v };
    Ok(())
}

fn refuse(out: *mut RppVal, text: String) -> c_int {
    MESSAGE.with(|m| {
        let mut m = m.borrow_mut();
        m.clear();
        m.extend_from_slice(text.as_bytes());
        let len = u32::try_from(m.len()).unwrap_or(u32::MAX);
        let v = RppVal { bits: m.as_ptr() as u64, tag: TAG_STR, len };
        // SAFETY: out is the answer slot Haro passes with every call; the text stays in MESSAGE until the next
        // refusal on this thread, and Haro copies it before the call returns to the program.
        unsafe { *out = v };
    });
    1
}

/// Runs one native call: the body reads its arguments through `Args`, and its answer, its refusal or its panic is
/// written for Haro.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to a native: `argc` values at `args`, and one answer slot.
pub unsafe fn call(
    native: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args) -> Result<Answer, Refusal>,
) -> c_int {
    let vals: &[RppVal] = if argc == 0 || args.is_null() {
        &[]
    } else {
        // SAFETY: Haro passes argc values at args, valid for the call (u32 to usize widens on every target built).
        unsafe { std::slice::from_raw_parts(args, argc as usize) }
    };
    let a = Args { native, vals };
    let mark = enter_call();
    let run = panic::catch_unwind(AssertUnwindSafe(|| body(&a)));
    // the body has returned: no reference it was lent is alive
    leave_call(mark);
    match run {
        Ok(Ok(ans)) => match answer(native, out, ans) {
            Ok(()) => 0,
            Err(text) => refuse(out, text),
        },
        Ok(Err(Refusal(text))) => refuse(out, text),
        Err(_) => {
            let cause = PANIC_TEXT.with(|t| std::mem::take(&mut *t.borrow_mut()));
            refuse(out, format!("{native}: the engine could not compute this call: {cause}"))
        }
    }
}

/// The tests compile the demonstration bridge stz_bridgegen renders, whose paths name this crate as a group names it.
#[cfg(test)]
extern crate self as stz_seam;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    // ---- a host of the tests' own: Haro's list and handle functions, as native.zig and main.zig define them ----------
    //
    // Every list and every handle lives in this thread's state, so the tests run in parallel without meeting.

    enum Fake {
        Nil,
        Int(i64),
        Num(f64),
        Str(Vec<u8>),
        List(RppList),
        Obj,
    }

    struct FakeList {
        items: Vec<Fake>,
        /// how many times list_push_list handed this list to a parent
        handed: u32,
    }

    thread_local! {
        /// every list list_new made on this thread, in order
        static MADE: RefCell<Vec<RppList>> = const { RefCell::new(Vec::new()) };
        /// the handle table: the last id issued, and the live ones
        static TABLE: RefCell<(u64, HashMap<u64, *mut c_void>)> = RefCell::new((0, HashMap::new()));
    }

    fn fl<'x>(l: RppList) -> &'x mut FakeList {
        // SAFETY: every list the tests hand the seam is a FakeList made by f_list_new, never freed during a test.
        unsafe { &mut *l.cast::<FakeList>() }
    }

    fn item<'x>(l: RppList, i: u32) -> Option<&'x Fake> {
        let i = usize::try_from(i).ok()?.checked_sub(1)?;
        fl(l).items.get(i)
    }

    unsafe extern "C" fn f_register(_: *const c_char, _: RppFn) {}
    unsafe extern "C" fn f_list_new() -> RppList {
        let p = Box::into_raw(Box::new(FakeList { items: Vec::new(), handed: 0 })).cast::<c_void>();
        MADE.with(|m| m.borrow_mut().push(p));
        p
    }
    /// Haro's `narrow`: a whole double below 2^53 in magnitude is held as an integer.
    unsafe extern "C" fn f_push_num(l: RppList, x: f64) {
        let v = if x == x.trunc() && x.abs() < 9_007_199_254_740_992.0 { Fake::Int(exact_i64(x).unwrap()) } else { Fake::Num(x) };
        fl(l).items.push(v);
    }
    unsafe extern "C" fn f_push_str(l: RppList, p: *const u8, n: u32) {
        // SAFETY: the seam passes n bytes at p.
        let b = if n == 0 { Vec::new() } else { unsafe { std::slice::from_raw_parts(p, usize::try_from(n).unwrap()) }.to_vec() };
        fl(l).items.push(Fake::Str(b));
    }
    unsafe extern "C" fn f_push_list(l: RppList, inner: RppList) {
        fl(inner).handed += 1;
        fl(l).items.push(Fake::List(inner));
    }
    unsafe extern "C" fn f_list_len(l: RppList) -> u32 {
        if l.is_null() { 0 } else { u32::try_from(fl(l).items.len()).unwrap() }
    }
    unsafe extern "C" fn f_list_tag(l: RppList, i: u32) -> u32 {
        match item(l, i) {
            None | Some(Fake::Nil) => TAG_NIL,
            Some(Fake::Int(_)) => TAG_INT,
            Some(Fake::Num(_)) => TAG_NUM,
            Some(Fake::Str(_)) => TAG_STR,
            Some(Fake::List(_)) => TAG_LIST,
            Some(Fake::Obj) => TAG_OBJ,
        }
    }
    /// Haro's hostListNum: an integer is handed over as the double nearest it.
    unsafe extern "C" fn f_list_num(l: RppList, i: u32) -> f64 {
        match item(l, i) {
            #[allow(clippy::cast_precision_loss)]
            Some(Fake::Int(x)) => *x as f64,
            Some(Fake::Num(d)) => *d,
            _ => 0.0,
        }
    }
    unsafe extern "C" fn f_list_str(l: RppList, i: u32, len: *mut u32) -> *const u8 {
        let (p, n) = match item(l, i) {
            Some(Fake::Str(s)) => (s.as_ptr(), u32::try_from(s.len()).unwrap()),
            _ => (EMPTY.as_ptr(), 0),
        };
        // SAFETY: the seam passes a place for the length.
        unsafe { *len = n };
        p
    }
    unsafe extern "C" fn f_list_list(l: RppList, i: u32) -> RppList {
        match item(l, i) {
            Some(Fake::List(p)) => *p,
            _ => std::ptr::null_mut(),
        }
    }
    unsafe extern "C" fn f_store(p: *mut c_void) -> f64 {
        TABLE.with(|t| {
            let mut t = t.borrow_mut();
            t.0 += 1;
            let id = t.0;
            t.1.insert(id, p);
            #[allow(clippy::cast_precision_loss)]
            let f = id as f64;
            f
        })
    }
    fn id_of(f: f64) -> Option<u64> {
        exact_u64(f)
    }
    unsafe extern "C" fn f_resolve(id: f64) -> *mut c_void {
        let Some(id) = id_of(id) else { return std::ptr::null_mut() };
        TABLE.with(|t| t.borrow().1.get(&id).copied().unwrap_or(std::ptr::null_mut()))
    }
    unsafe extern "C" fn f_state(id: f64) -> c_int {
        let Some(id) = id_of(id) else { return 0 };
        TABLE.with(|t| if t.borrow().1.contains_key(&id) { 1 } else { 0 })
    }
    unsafe extern "C" fn f_release(id: f64) -> *mut c_void {
        let Some(id) = id_of(id) else { return std::ptr::null_mut() };
        TABLE.with(|t| t.borrow_mut().1.remove(&id).unwrap_or(std::ptr::null_mut()))
    }
    unsafe extern "C" fn f_retire(p: *mut c_void) -> c_int {
        TABLE.with(|t| {
            let mut t = t.borrow_mut();
            let before = t.1.len();
            t.1.retain(|_, v| *v != p);
            if t.1.len() < before { 1 } else { 0 }
        })
    }

    static FAKE: HostApi = HostApi {
        register: f_register,
        list_new: f_list_new,
        list_push_num: f_push_num,
        list_push_str: f_push_str,
        list_push_list: f_push_list,
        list_len: f_list_len,
        list_tag: f_list_tag,
        list_num: f_list_num,
        list_str: f_list_str,
        list_list: f_list_list,
        handle_store: f_store,
        handle_resolve: f_resolve,
        handle_state: f_state,
        handle_release: f_release,
        handle_retire: f_retire,
    };

    fn install() {
        HOST.store((&raw const FAKE).cast_mut(), Ordering::Release);
    }

    /// A list the tests lend the seam, holding these items.
    fn list_of(items: Vec<Fake>) -> RppList {
        // SAFETY: the tests' own list_new.
        let p = unsafe { f_list_new() };
        fl(p).items = items;
        p
    }

    fn list_arg(p: RppList) -> RppVal {
        RppVal { bits: u64::try_from(p.expose_provenance()).unwrap(), tag: TAG_LIST, len: 0 }
    }

    fn int_arg(x: i64) -> RppVal {
        RppVal { bits: x.cast_unsigned(), tag: TAG_INT, len: 0 }
    }

    fn num_arg(x: f64) -> RppVal {
        RppVal { bits: x.to_bits(), tag: TAG_NUM, len: 0 }
    }

    fn text_arg(s: &'static str) -> RppVal {
        RppVal {
            bits: u64::try_from(s.as_ptr().expose_provenance()).unwrap(),
            tag: TAG_STR,
            len: u32::try_from(s.len()).unwrap(),
        }
    }

    fn texts(v: &[&str]) -> Vec<Fake> {
        v.iter().map(|s| Fake::Str(s.as_bytes().to_vec())).collect()
    }

    /// The text a value points at: an answer's text, or a refusal's message.
    fn text_of(v: RppVal) -> String {
        if v.len == 0 {
            return String::new();
        }
        let p = std::ptr::with_exposed_provenance::<u8>(usize::try_from(v.bits).unwrap());
        // SAFETY: the seam answered len bytes at bits, kept until the next answer on this thread.
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(p, usize::try_from(v.len).unwrap()) }).into_owned()
    }

    /// Runs a body as a native named "t" with these arguments: its answer, or its refusal's message.
    fn run(args: &[RppVal], body: impl FnOnce(&Args) -> Result<Answer, Refusal>) -> Result<RppVal, String> {
        install();
        let mut out = RppVal { bits: 0, tag: TAG_NIL, len: 0 };
        // SAFETY: args.len() values at args, and one answer slot, all live for the call.
        let rc = unsafe { call("t", args.as_ptr(), u32::try_from(args.len()).unwrap(), &raw mut out, body) };
        if rc == 0 { Ok(out) } else { Err(text_of(out)) }
    }

    /// A list the seam built, read back as items (the tests' host keeps an integer as Fake::Int, so Item::Int).
    fn back(l: RppList) -> Vec<Item> {
        fl(l)
            .items
            .iter()
            .map(|x| match x {
                Fake::Nil => Item::Nil,
                Fake::Int(i) => Item::Int(*i),
                Fake::Num(d) => Item::Num(*d),
                Fake::Str(s) => Item::Text(s.clone()),
                Fake::List(p) => Item::List(back(*p)),
                Fake::Obj => Item::Object,
            })
            .collect()
    }

    fn answer_list(v: RppVal) -> RppList {
        assert_eq!(v.tag, TAG_LIST, "the answer is no list");
        std::ptr::with_exposed_provenance_mut::<c_void>(usize::try_from(v.bits).unwrap())
    }

    fn made() -> usize {
        MADE.with(|m| m.borrow().len())
    }

    fn made_since(mark: usize) -> Vec<RppList> {
        MADE.with(|m| m.borrow()[mark..].to_vec())
    }

    fn t(s: &str) -> Item {
        Item::Text(s.as_bytes().to_vec())
    }

    // ---- reading list arguments ---------------------------------------------------------------------------------

    #[test]
    fn reads_a_list_of_numbers_and_refuses_what_it_cannot_read_exactly() {
        let l = list_of(vec![Fake::Int(3), Fake::Num(2.5), Fake::Int(-9_007_199_254_740_991), Fake::Num(f64::NAN)]);
        let mut got = Vec::new();
        run(&[list_arg(l)], |a| {
            got = a.list_f64(1)?;
            Ok(Answer::Nil)
        })
        .unwrap();
        assert_eq!(got[..3], [3.0, 2.5, -9_007_199_254_740_991.0]);
        assert!(got[3].is_nan());
        // finite: NaN refused, naming the item
        let e = run(&[list_arg(l)], |a| a.list_finite(1).map(|_| Answer::Nil)).unwrap_err();
        assert_eq!(e, "t: argument 1, item 4, is NaN, and a finite number is wanted");
        // an integer item from 2^53 on: refused (the host hands 2^53 + 1 over as 2^53)
        let big = list_of(vec![Fake::Int(1), Fake::Int(9_007_199_254_740_993)]);
        let e = run(&[list_arg(big)], |a| a.list_f64(1).map(|_| Answer::Nil)).unwrap_err();
        assert!(e.starts_with("t: argument 1, item 2, is an integer of magnitude 2^53 or more"), "{e}");
        let edge = list_of(vec![Fake::Int(-9_007_199_254_740_992)]);
        assert!(run(&[list_arg(edge)], |a| a.list_f64(1).map(|_| Answer::Nil)).is_err());
        // an item of another kind, and an argument that is no list
        let mixed = list_of(vec![Fake::Num(1.0), Fake::Str(b"x".to_vec())]);
        let e = run(&[int_arg(1), list_arg(mixed)], |a| a.list_f64(2).map(|_| Answer::Nil)).unwrap_err();
        assert_eq!(e, "t: argument 2, item 2, is a text where a number is wanted");
        let e = run(&[text_arg("abc")], |a| a.list_f64(1).map(|_| Answer::Nil)).unwrap_err();
        assert_eq!(e, "t: argument 1 is a text where a list of numbers is wanted");
        let e = run(&[], |a| a.list_f64(1).map(|_| Answer::Nil)).unwrap_err();
        assert_eq!(e, "t: argument 1 is missing");
        // the empty list
        let empty = list_of(Vec::new());
        run(&[list_arg(empty)], |a| {
            assert!(a.list_finite(1)?.is_empty());
            Ok(Answer::Nil)
        })
        .unwrap();
    }

    #[test]
    fn reads_a_list_of_integers_exactly() {
        let two60 = 1_152_921_504_606_846_976.0; // 2^60, a whole double
        let l = list_of(vec![Fake::Int(-5), Fake::Num(1e15), Fake::Num(two60), Fake::Int(9_007_199_254_740_991)]);
        let mut got = Vec::new();
        run(&[list_arg(l)], |a| {
            got = a.list_i64(1)?;
            Ok(Answer::Nil)
        })
        .unwrap();
        assert_eq!(got, [-5, 1_000_000_000_000_000, 1_152_921_504_606_846_976, 9_007_199_254_740_991]);
        for (items, want) in [
            (vec![Fake::Num(2.5)], "t: argument 1, item 1, is 2.5, which is no whole number"),
            (vec![Fake::Int(0), Fake::Num(1e19)], "t: argument 1, item 2, is 10000000000000000000, outside the range of a 64-bit integer"),
            (vec![Fake::Num(f64::INFINITY)], "t: argument 1, item 1, is inf, outside the range of a 64-bit integer"),
            (vec![Fake::Nil], "t: argument 1, item 1, is nothing where a number is wanted"),
            (vec![Fake::Obj], "t: argument 1, item 1, is an object where a number is wanted"),
        ] {
            let l = list_of(items);
            assert_eq!(run(&[list_arg(l)], |a| a.list_i64(1).map(|_| Answer::Nil)).unwrap_err(), want);
        }
        let l = list_of(vec![Fake::Int(9_007_199_254_740_993)]);
        let e = run(&[list_arg(l)], |a| a.list_i64(1).map(|_| Answer::Nil)).unwrap_err();
        assert!(e.contains("item 1, is an integer of magnitude 2^53 or more"), "{e}");
    }

    #[test]
    fn reads_a_list_of_texts_lent_for_the_call() {
        let l = list_of(texts(&["abc", "", "\u{e9}t\u{e9}"]));
        let mut got: Vec<String> = Vec::new();
        run(&[list_arg(l)], |a| {
            got = a.list_text(1)?.into_iter().map(String::from).collect();
            Ok(Answer::Nil)
        })
        .unwrap();
        assert_eq!(got, ["abc", "", "\u{e9}t\u{e9}"]);
        // not UTF-8: refused as text, taken as bytes
        let l = list_of(vec![Fake::Str(b"ok".to_vec()), Fake::Str(vec![b'a', 0xff])]);
        let e = run(&[list_arg(l)], |a| a.list_text(1).map(|_| Answer::Nil)).unwrap_err();
        assert_eq!(e, "t: argument 1, item 2, is no UTF-8 text (from byte 2)");
        let mut raw: Vec<Vec<u8>> = Vec::new();
        run(&[list_arg(l)], |a| {
            raw = a.list_bytes(1)?.into_iter().map(<[u8]>::to_vec).collect();
            Ok(Answer::Nil)
        })
        .unwrap();
        assert_eq!(raw, [b"ok".to_vec(), vec![b'a', 0xff]]);
        let l = list_of(vec![Fake::Str(b"a".to_vec()), Fake::Int(1)]);
        let e = run(&[list_arg(l)], |a| a.list_bytes(1).map(|_| Answer::Nil)).unwrap_err();
        assert_eq!(e, "t: argument 1, item 2, is a number where a text is wanted");
    }

    #[test]
    fn reads_a_list_of_any_items_nested() {
        let inner = list_of(vec![Fake::Int(2), Fake::Str(b"y".to_vec())]);
        let empty = list_of(Vec::new());
        let mid = list_of(vec![Fake::List(inner), Fake::List(empty), Fake::Nil]);
        let l = list_of(vec![Fake::Nil, Fake::Int(-1), Fake::Num(1.5), Fake::Str(b"x".to_vec()), Fake::List(mid), Fake::Obj]);
        let mut got = Vec::new();
        run(&[list_arg(l)], |a| {
            got = a.list_any(1)?;
            Ok(Answer::Nil)
        })
        .unwrap();
        let want = vec![
            Item::Nil,
            Item::Int(-1),
            Item::Num(1.5),
            t("x"),
            Item::List(vec![Item::List(vec![Item::Int(2), t("y")]), Item::List(vec![]), Item::Nil]),
            Item::Object,
        ];
        assert_eq!(got, want);
        // an integer past 2^53 deep inside: refused with its place
        let deep = list_of(vec![Fake::Int(9_007_199_254_740_992)]);
        let l = list_of(vec![Fake::Int(1), Fake::List(list_of(vec![Fake::Nil, Fake::List(deep)]))]);
        let e = run(&[list_arg(l)], |a| a.list_any(1).map(|_| Answer::Nil)).unwrap_err();
        assert!(e.starts_with("t: argument 1, item 2, item 2, item 1, is an integer of magnitude 2^53"), "{e}");
    }

    #[test]
    fn reads_lists_nested_to_the_depth_and_refuses_deeper() {
        // a list nested `levels` deep: the argument is level 1
        let nest = |levels: usize| {
            let mut l = list_of(vec![Fake::Int(7)]);
            for _ in 1..levels {
                l = list_of(vec![Fake::List(l)]);
            }
            l
        };
        let at_depth = nest(LIST_DEPTH);
        let mut depth = 0;
        run(&[list_arg(at_depth)], |a| {
            let mut level = a.list_any(1)?;
            depth = 1;
            while let Some(Item::List(inner)) = level.pop() {
                level = inner;
                depth += 1;
            }
            Ok(Answer::Nil)
        })
        .unwrap();
        assert_eq!(depth, LIST_DEPTH);
        let too_deep = nest(LIST_DEPTH + 1);
        let e = run(&[list_arg(too_deep)], |a| a.list_any(1).map(|_| Answer::Nil)).unwrap_err();
        assert!(e.ends_with("is a list nested deeper than 1000 levels, the deepest read"), "{e}");
    }

    // ---- answering lists --------------------------------------------------------------------------------------------

    #[test]
    fn answers_a_nested_list_children_first_each_handed_once() {
        let mark = made();
        let out = run(&[], |a| {
            list_answer(
                vec![
                    Item::Int(1),
                    Item::List(vec![t("ab"), Item::List(vec![]), Item::Nil]),
                    Item::Num(2.5),
                    Item::Num(4.0),
                    Item::Int(-9_007_199_254_740_991),
                ],
                a,
            )
        })
        .unwrap();
        let root = answer_list(out);
        // nothing arrives as the empty text; a whole double below 2^53 arrives as an integer (Haro's narrow)
        assert_eq!(
            back(root),
            vec![
                Item::Int(1),
                Item::List(vec![t("ab"), Item::List(vec![]), t("")]),
                Item::Num(2.5),
                Item::Int(4),
                Item::Int(-9_007_199_254_740_991),
            ]
        );
        // the ownership rule: three lists made; the root goes to the answer slot, every other to one parent, once
        let lists = made_since(mark);
        assert_eq!(lists.len(), 3);
        assert_eq!(lists[0], root);
        for l in lists {
            assert_eq!(fl(l).handed, u32::from(l != root));
        }
    }

    #[test]
    fn refuses_an_answer_it_cannot_carry_and_makes_no_list() {
        for (items, want) in [
            (
                vec![Item::Int(0), Item::List(vec![Item::Nil, Item::Int(9_007_199_254_740_992)])],
                "t: in the answer, item 2, item 2, is the integer 9007199254740992",
            ),
            (vec![Item::Int(i64::MIN)], "t: in the answer, item 1, is the integer -9223372036854775808"),
            (vec![Item::List(vec![Item::Object])], "t: in the answer, item 1, item 1, is an object of the program"),
        ] {
            let mark = made();
            let e = run(&[], |a| list_answer(items, a)).unwrap_err();
            assert!(e.starts_with(want), "{e}");
            assert!(made_since(mark).is_empty(), "a refused answer made a list");
        }
        let e = run(&[], |a| list_answer(vec![u64::MAX], a)).unwrap_err();
        assert_eq!(e, "t: the answer 18446744073709551615 passes the largest 64-bit integer Haro holds");
    }

    #[test]
    fn answers_rust_values_as_items() {
        let ask = |f: &dyn Fn(&Args) -> Result<Answer, Refusal>| back(answer_list(run(&[], |a| f(a)).unwrap()));
        assert_eq!(
            ask(&|a| list_answer(vec![vec![1.5, 2.0], vec![]], a)),
            vec![Item::List(vec![Item::Num(1.5), Item::Int(2)]), Item::List(vec![])]
        );
        assert_eq!(ask(&|a| list_answer(vec![Some(3_i64), None], a)), vec![Item::Int(3), t("")]);
        assert_eq!(ask(&|a| list_answer(vec![String::from("x"), String::new()], a)), vec![t("x"), t("")]);
        assert_eq!(ask(&|a| list_answer(vec![b"y".to_vec()], a)), vec![t("y")]);
        assert_eq!(ask(&|a| list_answer(vec![true, false], a)), vec![Item::Int(1), Item::Int(0)]);
        assert_eq!(ask(&|a| list_answer(vec![7_usize, 8], a)), vec![Item::Int(7), Item::Int(8)]);
        assert_eq!(ask(&|a| list_answer(Vec::<f64>::new(), a)), Vec::<Item>::new());
        // a Vec<u8> answer is still a text, as it was before lists
        let out = run(&[], |a| IntoAnswer::into_answer(b"hi".to_vec(), a)).unwrap();
        assert_eq!((out.tag, text_of(out).as_str()), (TAG_STR, "hi"));
    }

    #[test]
    fn an_answer_too_large_is_refused_and_never_cut() {
        assert!(room(Some(0)).unwrap().is_empty());
        assert!(room(Some(1000)).unwrap().capacity() >= 1000);
        for n in [None, Some(usize::MAX), Some(usize::MAX / 2)] {
            assert!(room(n).unwrap_err().contains("memory"), "{n:?}");
        }
        assert_eq!(text_len(4_294_967_295), Ok(u32::MAX));
        assert!(text_len(4_294_967_296).unwrap_err().contains("4,294,967,295"));
    }

    // ---- releasing a kept id (SEAM-RETIRE-01) -----------------------------------------------------------------------

    #[derive(Debug)]
    struct Kept(u32);

    #[test]
    fn releases_a_kept_id_once_and_never_a_lent_object() {
        let mut ids = (0, 0);
        run(&[], |a| {
            if let Answer::Int(x) = store(Kept(7), a)? {
                ids.0 = x;
            }
            if let Answer::Int(y) = store(Kept(8), a)? {
                ids.1 = y;
            }
            Ok(Answer::Nil)
        })
        .unwrap();
        assert!(ids.0 > 0 && ids.1 > 0);
        // outside a native call: refused, nothing released
        assert!(release_id::<Kept>(ids.0).unwrap_err().starts_with("no native call is running"));
        // released once; the id is stale after
        run(&[], |a| {
            assert_eq!(a.release_id::<Kept>(ids.0)?.map(|k| k.0), Some(7));
            assert!(a.release_id::<Kept>(ids.0)?.is_none());
            assert!(a.release_id::<Kept>(0)?.is_none());
            Ok(Answer::Nil)
        })
        .unwrap();
        // of another type, or no handle: refused, nothing released
        let e = run(&[], |a| a.release_id::<u64>(ids.1).map(|_| Answer::Nil)).unwrap_err();
        assert_eq!(e, format!("t: handle {} names another kind of object", ids.1));
        let e = run(&[], |a| a.release_id::<Kept>(-3).map(|_| Answer::Nil)).unwrap_err();
        assert_eq!(e, "t: -3 is no handle: a handle is a whole number from 1");
        // lent to this call as argument 1: refused, and still live after
        let e = run(&[int_arg(ids.1)], |a| {
            let k = a.handle::<Kept>(1)?;
            let r = a.release_id::<Kept>(ids.1);
            assert_eq!(k.0, 8);
            r.map(|_| Answer::Nil)
        })
        .unwrap_err();
        assert!(e.contains("lent to this call"), "{e}");
        // released by argument in the same call (nullable, then release, as the destroy natives do), then no longer
        // noted as lent: an object stored after may take its address and be released by id
        run(&[int_arg(ids.1)], |a| {
            a.nullable::<Kept>(1)?;
            assert_eq!(a.release::<Kept>(1)?.map(|k| k.0), Some(8));
            let Answer::Int(id) = store(Kept(9), a)? else { return Err(a.refuse(String::from("no id"))) };
            assert_eq!(a.release_id::<Kept>(id)?.map(|k| k.0), Some(9));
            Ok(Answer::Nil)
        })
        .unwrap();
        // the notes of a call end with it
        assert_eq!(LENT.with(|l| l.borrow().len()), 0);
        assert_eq!(DEPTH.with(Cell::get), 0);
    }

    // ---- a handle inside a list (RUST-ODE-SEAM-01) --------------------------------------------------------------------

    #[test]
    fn lends_a_handle_named_inside_a_list_and_refuses_each_kind_of_wrong_item() {
        let mut ids = (0, 0, 0);
        run(&[], |a| {
            if let Answer::Int(x) = store(Kept(7), a)? {
                ids.0 = x;
            }
            if let Answer::Int(y) = store(Kept(8), a)? {
                ids.1 = y;
            }
            if let Answer::Int(z) = store(5_u64, a)? {
                ids.2 = z;
            }
            Ok(Answer::Nil)
        })
        .unwrap();
        // an object another library made: no mark at its start
        let foreign = Box::into_raw(Box::new([0_u64; 4]));
        // SAFETY: the tests' own handle_store, given a live object.
        #[allow(clippy::cast_possible_truncation)]
        let id_foreign = unsafe { f_store(foreign.cast::<c_void>()) } as i64;
        let dead = ids.1;
        run(&[int_arg(dead)], |a| {
            a.release::<Kept>(1)?;
            Ok(Answer::Nil)
        })
        .unwrap();
        #[allow(clippy::cast_precision_loss)]
        let f = |x: i64| x as f64;
        // a good item, and the same live handle twice in one list: both lent, both the same object
        run(&[], |a| {
            let k1 = a.handle_in_list::<Kept>(1, 1, f(ids.0))?;
            let k2 = a.handle_in_list::<Kept>(1, 2, f(ids.0))?;
            assert_eq!((k1.0, k2.0), (7, 7));
            assert!(std::ptr::eq(k1, k2));
            // lent: release_id refuses it while the references live
            assert!(a.release_id::<Kept>(ids.0).is_err());
            Ok(Answer::Nil)
        })
        .unwrap();
        // the notes end with the call, and the object is still live
        assert_eq!(LENT.with(|l| l.borrow().len()), 0);
        run(&[], |a| a.handle_in_list::<Kept>(1, 1, f(ids.0)).map(|k| Answer::Int(i64::from(k.0)))).unwrap();
        for (id, want) in [
            (f(dead), "t: argument 1, item 3, is no live handle: its object was destroyed, or the number was never a handle"),
            (f(ids.2 + 1000), "t: argument 1, item 3, is no live handle: its object was destroyed, or the number was never a handle"),
            (2.5, "t: argument 1, item 3, is no handle: a handle is a whole number from 1"),
            (0.0, "t: argument 1, item 3, is no handle: a handle is a whole number from 1"),
            (-4.0, "t: argument 1, item 3, is no handle: a handle is a whole number from 1"),
            (f(ids.2), "t: argument 1, item 3, is a handle to another kind of object"),
            (f(id_foreign), "t: argument 1, item 3, is a handle to an object another library made"),
        ] {
            let e = run(&[], |a| a.handle_in_list::<Kept>(1, 3, id).map(|_| Answer::Nil)).unwrap_err();
            assert_eq!(e, want);
        }
        assert_eq!(LENT.with(|l| l.borrow().len()), 0);
        // SAFETY: the tests' own handle_release, then the box this test made.
        unsafe {
            #[allow(clippy::cast_precision_loss)]
            f_release(id_foreign as f64);
            drop(Box::from_raw(foreign));
        }
    }

    // ---- the demonstration: stz_bridgegen's demo.decl, rendered, compiled here and called ---------------------------

    mod demo {
        use stz_seam::Item;

        pub fn dot(x: &[f64], y: &[f64]) -> Result<f64, String> {
            if x.len() != y.len() {
                return Err(format!("the lists hold {} and {} numbers", x.len(), y.len()));
            }
            Ok(x.iter().zip(y).map(|(a, b)| a * b).sum())
        }
        pub fn sum(x: &[i64]) -> Result<i64, String> {
            x.iter().try_fold(0_i64, |s, &v| s.checked_add(v)).ok_or_else(|| String::from("the sum passes 64 bits"))
        }
        pub fn join(parts: &[&str], sep: &str) -> String {
            parts.join(sep)
        }
        pub fn sizes(texts: &[&[u8]]) -> Vec<usize> {
            texts.iter().map(|t| t.len()).collect()
        }
        pub fn scale(x: &[f64], by: f64) -> Vec<f64> {
            x.iter().map(|v| v * by).collect()
        }
        pub fn echo(items: &[Item]) -> Vec<Item> {
            items.to_vec()
        }
        pub fn grid(rows: usize, cols: usize) -> Result<Vec<Vec<String>>, String> {
            if rows.saturating_mul(cols) > 10_000 {
                return Err(String::from("a grid holds at most 10,000 cells"));
            }
            Ok((1..=rows).map(|r| (1..=cols).map(|c| format!("r{r}c{c}")).collect()).collect())
        }

        include!("../../bridgegen/src/demo_bridge.rs");
    }

    /// Calls the demonstration's native `name` with these arguments.
    fn demo(name: &str, args: &[RppVal]) -> Result<RppVal, String> {
        install();
        let n = demo::NATIVES.iter().find(|n| n.name.to_bytes() == name.as_bytes()).unwrap();
        let mut out = RppVal { bits: 0, tag: TAG_NIL, len: 0 };
        // SAFETY: args.len() values at args, and one answer slot, all live for the call.
        let rc = unsafe { (n.f)(args.as_ptr(), u32::try_from(args.len()).unwrap(), &raw mut out) };
        if rc == 0 { Ok(out) } else { Err(text_of(out)) }
    }

    #[test]
    fn the_generated_list_natives_read_and_answer_through_the_host() {
        let x = list_of(vec![Fake::Int(1), Fake::Num(2.5), Fake::Int(3)]);
        let y = list_of(vec![Fake::Num(2.0), Fake::Int(2), Fake::Num(-1.0)]);
        let out = demo("stzengine_demo_dot", &[list_arg(x), list_arg(y)]).unwrap();
        assert_eq!((out.tag, f64::from_bits(out.bits)), (TAG_NUM, 4.0));
        let short = list_of(vec![Fake::Int(1)]);
        assert_eq!(
            demo("stzengine_demo_dot", &[list_arg(x), list_arg(short)]).unwrap_err(),
            "stzengine_demo_dot: the lists hold 3 and 1 numbers"
        );
        let nan = list_of(vec![Fake::Num(f64::NAN)]);
        assert_eq!(
            demo("stzengine_demo_dot", &[list_arg(nan), list_arg(short)]).unwrap_err(),
            "stzengine_demo_dot: argument 1, item 1, is NaN, and a finite number is wanted"
        );

        let ints = list_of(vec![Fake::Int(40), Fake::Num(2.0)]);
        let out = demo("stzengine_demo_sum", &[list_arg(ints)]).unwrap();
        assert_eq!((out.tag, out.bits.cast_signed()), (TAG_INT, 42));

        let words = list_of(texts(&["a", "b", "c"]));
        let out = demo("stzengine_demo_join", &[list_arg(words), text_arg("-")]).unwrap();
        assert_eq!(text_of(out), "a-b-c");

        let raw = list_of(vec![Fake::Str(vec![0xff, 0]), Fake::Str(Vec::new())]);
        let out = demo("stzengine_demo_sizes", &[list_arg(raw)]).unwrap();
        assert_eq!(back(answer_list(out)), vec![Item::Int(2), Item::Int(0)]);

        let out = demo("stzengine_demo_scale", &[list_arg(x), num_arg(0.5)]).unwrap();
        assert_eq!(back(answer_list(out)), vec![Item::Num(0.5), Item::Num(1.25), Item::Num(1.5)]);

        let inner = list_of(vec![Fake::Str(b"k".to_vec()), Fake::Num(0.25)]);
        let mixed = list_of(vec![Fake::List(inner), Fake::Nil, Fake::Int(5)]);
        let out = demo("stzengine_demo_echo", &[list_arg(mixed)]).unwrap();
        assert_eq!(back(answer_list(out)), vec![Item::List(vec![t("k"), Item::Num(0.25)]), t(""), Item::Int(5)]);
        // an object read is refused when answered
        let obj = list_of(vec![Fake::Obj]);
        let e = demo("stzengine_demo_echo", &[list_arg(obj)]).unwrap_err();
        assert!(e.starts_with("stzengine_demo_echo: in the answer, item 1, is an object"), "{e}");

        let mark = made();
        let out = demo("stzengine_demo_grid", &[int_arg(2), int_arg(3)]).unwrap();
        let rows = back(answer_list(out));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1], Item::List(vec![t("r2c1"), t("r2c2"), t("r2c3")]));
        assert_eq!(made_since(mark).len(), 3);
        assert_eq!(
            demo("stzengine_demo_grid", &[int_arg(200), int_arg(200)]).unwrap_err(),
            "stzengine_demo_grid: a grid holds at most 10,000 cells"
        );
        assert_eq!(
            demo("stzengine_demo_sum", &[int_arg(1)]).unwrap_err(),
            "stzengine_demo_sum: argument 1 is a number where a list of integers is wanted"
        );
    }

    #[test]
    fn exact_i64_takes_whole_numbers_in_range_and_nothing_else() {
        assert_eq!(exact_i64(12.0), Some(12));
        assert_eq!(exact_i64(-9_223_372_036_854_775_808.0), Some(i64::MIN));
        assert_eq!(exact_i64(9_223_372_036_854_775_808.0), None);
        assert_eq!(exact_i64(12.5), None);
        assert_eq!(exact_i64(f64::INFINITY), None);
        assert_eq!(exact_i64(f64::NAN), None);
        assert_eq!(exact_i64(9.3e18), None);
    }
}
