//! Lists across the seam, for the group's hand-written natives, until SEAM-LIST-01 gives stz_seam and stz_bridgegen
//! list types: the list answer (taken from stz_stats's lists.rs, which the same rule shaped), the native that refuses
//! "not ported yet", and the macro that writes one per name of a part not ported.
//!
//! A native's arguments are read through `stz_seam::call` like a generated native's -- the count is checked, a refusal
//! names the native -- and a list answer is built after the call has succeeded, through the host's own list callbacks
//! (haro vm/src/native.zig, HostApi), so a refused call leaves no half-built list behind. The unsafe code is the calls
//! into the host's C callbacks.

use std::ffi::{c_int, c_void};
use stz_seam::{Answer, Args, HostApi, Refusal, RppVal, TAG_LIST, call, host};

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

/// Runs a native that may answer a list: `body` reads its arguments through `Args` and answers a value or a list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe fn native(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args) -> Result<Reply, Refusal>,
) -> c_int {
    let mut list: Option<Vec<Item>> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| match body(a)? {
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

/// A native whose body is not ported yet: every call is refused, naming it, whatever its arguments.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe fn not_ported(name: &'static str, args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { call(name, args, argc, out, |a| Err(a.refuse(String::from("not ported yet")))) }
}

/// A registered name whose part is not ported yet: its Rust native, its name in Haro, and a doc line with the Zig
/// bridge's arguments and answer. The part's owner replaces the line with the native, or with a typed declaration in
/// seam.decl.
macro_rules! stub_native {
    ($(#[$doc:meta])* $f:ident, $name:literal) => {
        $(#[$doc])*
        ///
        /// Not ported yet: every call is refused, naming the native.
        ///
        /// # Safety
        /// `args`, `argc` and `out` are as Haro passes them to every native.
        pub unsafe extern "C" fn $f(
            args: *const ::stz_seam::RppVal,
            argc: u32,
            out: *mut ::stz_seam::RppVal,
        ) -> ::std::ffi::c_int {
            // SAFETY: as this function's contract says.
            unsafe { $crate::lists::not_ported($name, args, argc, out) }
        }
    };
}

pub(crate) use stub_native;
