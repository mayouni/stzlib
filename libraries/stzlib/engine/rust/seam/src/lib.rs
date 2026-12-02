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

use std::cell::RefCell;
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

/// Refuses a value of the wrong kind with the reason, or answers the object's pointer when it is one of ours of type T.
fn held_at<T: 'static>(a: &Args, k: usize, p: *mut c_void) -> Result<*mut Held<T>, Refusal> {
    // SAFETY: p is non-null and is what Haro's table holds for a live handle: an object some engine library made.
    // Its first eight bytes are read whatever made it; an object of fewer than eight bytes is not allocated by any
    // engine library (the smallest heap block is 16 bytes).
    let mark = unsafe { std::ptr::read_unaligned(p.cast::<u64>()) };
    if mark != HELD_MARK {
        return Err(a.refuse(format!("argument {k} is a handle to an object another library made")));
    }
    let held = p.cast::<Held<T>>();
    // SAFETY: the mark says a Rust group made this Held; every Held starts with the same two fields.
    let kind = unsafe { (*held).kind };
    if kind != std::any::TypeId::of::<T>() {
        return Err(a.refuse(format!("argument {k} is a handle to another kind of object")));
    }
    Ok(held)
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
        // SAFETY: held came from Box::into_raw in `store` for this type, and the table no longer holds it.
        let b = unsafe { Box::from_raw(held) };
        Ok(Some(b.value))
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

fn answer(out: *mut RppVal, a: Answer) {
    let v = match a {
        Answer::Int(x) => RppVal { bits: x.cast_unsigned(), tag: TAG_INT, len: 0 },
        Answer::Num(f) => RppVal { bits: f.to_bits(), tag: TAG_NUM, len: 0 },
        Answer::Nil => RppVal { bits: 0, tag: TAG_NIL, len: 0 },
        // an empty text needs no storage: Haro copies no byte of it
        Answer::Text(bytes) if bytes.is_empty() => RppVal { bits: EMPTY.as_ptr() as u64, tag: TAG_STR, len: 0 },
        Answer::Text(bytes) => TEXT.with(|t| {
            let mut t = t.borrow_mut();
            *t = bytes;
            let len = u32::try_from(t.len()).unwrap_or(u32::MAX);
            RppVal { bits: t.as_ptr() as u64, tag: TAG_STR, len }
        }),
    };
    // SAFETY: out is the answer slot Haro passes with every call.
    unsafe { *out = v };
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
    match panic::catch_unwind(AssertUnwindSafe(|| body(&a))) {
        Ok(Ok(ans)) => {
            answer(out, ans);
            0
        }
        Ok(Err(Refusal(text))) => refuse(out, text),
        Err(_) => {
            let cause = PANIC_TEXT.with(|t| std::mem::take(&mut *t.borrow_mut()));
            refuse(out, format!("{native}: the engine could not compute this call: {cause}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::exact_i64;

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
