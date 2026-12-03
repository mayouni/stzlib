//! The ten natives of the group written by hand: those whose answer is a 64-bit word. The generator answers a `u64`
//! as an integer and refuses one past 2^63 - 1, since Haro's integers are signed; a bits group answers words from 2^63
//! as often as below it (the top bit set), and the Zig bridge answers them as doubles. So these natives read their
//! arguments through stz_seam like generated ones, and answer through `bits::word`: an integer up to 2^63 - 1, a double
//! from 2^63 when a double holds the word exactly, a refusal otherwise.

use crate::bits;
use std::ffi::c_int;
use stz_seam::{Args, Refusal, RppVal, call};

/// One native that takes `n` arguments, read by `f`, and answers a 64-bit word.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn answer_word(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    n: usize,
    f: impl FnOnce(&Args) -> Result<u64, Refusal>,
) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call(name, args, argc, out, |a| {
            a.expect(n)?;
            let v = f(a)?;
            bits::word(v, a)
        })
    }
}

/// `stzenginebitsset(val, bit)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn set(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { answer_word("stzenginebitsset", args, argc, out, 2, |a| Ok(bits::set(a.u64(1)?, a.u32(2)?))) }
}

/// `stzenginebitssclear(val, bit)` -- the name as the Zig Reg table spells it
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn clear(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { answer_word("stzenginebitssclear", args, argc, out, 2, |a| Ok(bits::clear(a.u64(1)?, a.u32(2)?))) }
}

/// `stzenginebitstoggle(val, bit)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn toggle(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { answer_word("stzenginebitstoggle", args, argc, out, 2, |a| Ok(bits::toggle(a.u64(1)?, a.u32(2)?))) }
}

/// `stzenginebitsrotateleft(val, amount)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn rotate_left(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        answer_word("stzenginebitsrotateleft", args, argc, out, 2, |a| Ok(bits::rotate_left(a.u64(1)?, a.u32(2)?)))
    }
}

/// `stzenginebitsrotateright(val, amount)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn rotate_right(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        answer_word("stzenginebitsrotateright", args, argc, out, 2, |a| Ok(bits::rotate_right(a.u64(1)?, a.u32(2)?)))
    }
}

/// `stzenginebitsreverse(val)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn reverse(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { answer_word("stzenginebitsreverse", args, argc, out, 1, |a| Ok(bits::reverse(a.u64(1)?))) }
}

/// `stzenginebitsbyteswap(val)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn byte_swap(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { answer_word("stzenginebitsbyteswap", args, argc, out, 1, |a| Ok(bits::byte_swap(a.u64(1)?))) }
}

/// `stzenginebitsextract(val, start, count)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn extract(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        answer_word("stzenginebitsextract", args, argc, out, 3, |a| {
            Ok(bits::extract(a.u64(1)?, a.u32(2)?, a.u32(3)?))
        })
    }
}

/// `stzenginebitsdeposit(val, bits, start, count)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn deposit(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        answer_word("stzenginebitsdeposit", args, argc, out, 4, |a| {
            Ok(bits::deposit(a.u64(1)?, a.u64(2)?, a.u32(3)?, a.u32(4)?))
        })
    }
}

/// `stzenginebitsfrombinarystring(text)`
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn from_binary_string(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        answer_word("stzenginebitsfrombinarystring", args, argc, out, 1, |a| Ok(bits::from_binary_string(a.bytes(1)?)))
    }
}
