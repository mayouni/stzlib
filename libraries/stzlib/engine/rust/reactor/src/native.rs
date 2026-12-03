//! The natives of the group written by hand: STZM pack reads a value of any kind (a number, a text, or a list of them,
//! nested), unpack and netdefaults answer a list, and lastcorrelation answers a u64 that may pass i64. stz_seam answers
//! numbers, texts and handles only, so these read their arguments through `stz_seam::call` like a generated native and
//! write a list answer after it, through the host's own list callbacks (as csv's native.rs does: a list from list_new
//! holds one reference; list_push_list hands it to the parent; the list placed in `out` hands its reference to the VM).
//!
//! A nested list is walked with a stack, both ways, where ring_bridge_reactor.zig recurses; and an unpacked list is
//! checked whole before any Haro list is made, so a malformed frame leaves nothing half-built.

use crate::stzm::{self, Cursor, Emit, Enc, Token};
use std::ffi::{c_int, c_void};
use stz_seam::{Answer, HostApi, RppVal, TAG_INT, TAG_LIST, TAG_NUM, TAG_STR, call, host};

/// pack(value, encoding, correlation id, flags) -> the frame, or "" with last status -1 for a value that does not
/// cross (an object, a handle, nothing) or a payload past the header's u32 length. Encoding 1 is msgpack, any other
/// STZB; the flags are a byte; the encoding bit of the flags is the encoding's.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pack(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: Haro passes argc values at args; the first is read only when there is one.
    let first: Option<RppVal> = if argc >= 1 && !args.is_null() { Some(unsafe { *args }) } else { None };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginestzmpack", args, argc, out, |a| {
            a.expect(4)?;
            let enc = if a.i32(2)? == 1 { Enc::Msgpack } else { Enc::Stzb };
            let corr = a.u64(3)?;
            let f = a.u32(4)?;
            let flags = u8::try_from(f).map_err(|_| a.refuse(format!("argument 4 is {f}, and flags are a byte (0 to 255)")))?;
            stzm::begin();
            let Some(v) = first else { return Err(a.refuse(String::from("argument 1 is missing"))) };
            let mut e = Emit::default();
            let ok = match v.tag {
                // @floatFromInt: an integer crosses as the nearest double, as the bridge's getnumber reads it
                TAG_INT => {
                    e.num(enc, v.bits.cast_signed() as f64);
                    true
                }
                TAG_NUM => {
                    e.num(enc, f64::from_bits(v.bits));
                    true
                }
                TAG_STR => e.str(enc, a.bytes(1)?).is_ok(),
                TAG_LIST => match host() {
                    Some(h) => {
                        let addr = usize::try_from(v.bits).map_err(|_| a.refuse(String::from("argument 1 is no list")))?;
                        pack_list(h, std::ptr::with_exposed_provenance_mut(addr), enc, &mut e)
                    }
                    None => false,
                },
                // objects and handles do not cross the wire: messages are values
                _ => false,
            };
            if !ok {
                stzm::fail();
                return Ok(Answer::Text(Vec::new()));
            }
            Ok(Answer::Text(stzm::finish_pack(e, enc, corr, flags).unwrap_or_default()))
        })
    }
}

/// One item of a Haro list.
enum Item {
    Num(f64),
    Str(Vec<u8>),
    List(*mut c_void),
    Other,
}

/// Item `i` (from 1) of `list`.
fn item(h: &HostApi, list: *mut c_void, i: u32) -> Item {
    // SAFETY: list is a list Haro lent for the call (the argument, or a list inside it); its items are read through
    // Haro's own functions, at an index from 1 to its length.
    unsafe {
        match (h.list_tag)(list, i) {
            TAG_INT | TAG_NUM => Item::Num((h.list_num)(list, i)),
            TAG_STR => {
                let mut n: u32 = 0;
                let p = (h.list_str)(list, i, &mut n);
                if p.is_null() || n == 0 {
                    Item::Str(Vec::new())
                } else {
                    // a text item is n bytes at p, valid while the list is
                    Item::Str(std::slice::from_raw_parts(p, usize::try_from(n).unwrap_or(0)).to_vec())
                }
            }
            TAG_LIST => Item::List((h.list_list)(list, i)),
            _ => Item::Other,
        }
    }
}

fn len_of(h: &HostApi, list: *mut c_void) -> u32 {
    // SAFETY: as in `item`
    unsafe { (h.list_len)(list) }
}

/// stzmPackList, with a stack of (list, its length, the next index) for the recursion. False for an item that does not
/// cross.
fn pack_list(h: &HostApi, root: *mut c_void, enc: Enc, e: &mut Emit) -> bool {
    if root.is_null() {
        return false;
    }
    let n = len_of(h, root);
    e.list_begin(enc, n);
    let mut stack: Vec<(*mut c_void, u32, u32)> = vec![(root, n, 1)];
    while let Some(top) = stack.last_mut() {
        if top.2 > top.1 {
            stack.pop();
            continue;
        }
        let (list, i) = (top.0, top.2);
        top.2 += 1;
        match item(h, list, i) {
            Item::Num(v) => e.num(enc, v),
            Item::Str(s) => {
                if e.str(enc, &s).is_err() {
                    return false;
                }
            }
            Item::List(sub) => {
                if sub.is_null() {
                    return false;
                }
                let m = len_of(h, sub);
                e.list_begin(enc, m);
                stack.push((sub, m, 1));
            }
            Item::Other => return false,
        }
    }
    true
}

/// unpack(frame) -> the value the frame carries: a number, a text, or a list; "" with last status -1 for bytes that
/// hold no whole frame or value. The frame's correlation id and flags are kept for lastcorrelation and lastflags.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn unpack(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut built: Option<*mut c_void> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginestzmunpack", args, argc, out, |a| {
            a.expect(1)?;
            let bytes = a.bytes(1)?;
            stzm::begin();
            let Some((mut cur, enc)) = stzm::open_frame(bytes) else { return Ok(Answer::Text(Vec::new())) };
            let Ok(tok) = cur.next(enc) else {
                stzm::fail();
                return Ok(Answer::Text(Vec::new()));
            };
            match tok {
                Token::Num(v) => Ok(Answer::Num(v)),
                Token::Str(s) => Ok(Answer::Text(s.to_vec())),
                Token::List(n) => {
                    // checked whole first, then built: a malformed list makes no Haro list
                    let mut check = Cursor { bytes: cur.bytes, pos: cur.pos };
                    let made = match (stzm::check_list(&mut check, enc, n), host()) {
                        (Ok(()), Some(h)) => build_list(h, &mut cur, enc, n),
                        _ => None,
                    };
                    match made {
                        Some(l) => {
                            built = Some(l);
                            Ok(Answer::Nil)
                        }
                        None => {
                            stzm::fail();
                            Ok(Answer::Text(Vec::new()))
                        }
                    }
                }
            }
        })
    };
    if rc == 0 {
        if let Some(l) = built {
            // SAFETY: out is this call's answer slot, as this function's contract says.
            unsafe { answer_list(out, l) };
        }
    }
    rc
}

/// The Haro list of `count` values the cursor stands before, nested lists included; a child list is handed to its
/// parent once it is complete, so the items keep their order. None when the host cannot make a list.
fn build_list(h: &HostApi, cur: &mut Cursor, enc: Enc, count: u32) -> Option<*mut c_void> {
    // SAFETY: list_new is Haro's; each list it answers is filled, then handed to its parent (or answered) once.
    let root = unsafe { (h.list_new)() };
    if root.is_null() {
        return None;
    }
    let mut stack: Vec<(*mut c_void, u32)> = vec![(root, count)];
    loop {
        let Some(top) = stack.last_mut() else { return None };
        if top.1 == 0 {
            let (done, _) = stack.pop()?;
            match stack.last() {
                // SAFETY: as above: `done` is complete and goes to its parent once
                Some(&(parent, _)) => unsafe { (h.list_push_list)(parent, done) },
                None => return Some(done),
            }
            continue;
        }
        top.1 -= 1;
        let list = top.0;
        match cur.next(enc).ok()? {
            // SAFETY: list is a list this function made and still holds
            Token::Num(v) => unsafe { (h.list_push_num)(list, v) },
            Token::Str(s) => {
                let n = u32::try_from(s.len()).ok()?;
                // SAFETY: as above; s is n bytes of the frame, lent for the call
                unsafe { (h.list_push_str)(list, s.as_ptr(), n) }
            }
            Token::List(m) => {
                // SAFETY: as above
                let child = unsafe { (h.list_new)() };
                if child.is_null() {
                    return None;
                }
                stack.push((child, m));
            }
        }
    }
}

/// A new Haro list of the numbers `vs`; None when the host cannot make one.
fn number_list(h: &HostApi, vs: &[f64]) -> Option<*mut c_void> {
    // SAFETY: list_new and list_push_num are Haro's; the list is filled, then answered once.
    let l = unsafe { (h.list_new)() };
    if l.is_null() {
        return None;
    }
    for &v in vs {
        // SAFETY: as above
        unsafe { (h.list_push_num)(l, v) };
    }
    Some(l)
}

/// Writes `list` into `out` as the answer.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, list: *mut c_void) {
    let Ok(bits) = u64::try_from(list.expose_provenance()) else { return };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// lastcorrelation() -> the last unpacked frame's correlation id: exact as an integer up to i64's largest, past it
/// the nearest double, as the Zig bridge's f64 answers every id.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn last_correlation(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginestzmlastcorrelation", args, argc, out, |a| {
            a.expect(0)?;
            let c = stzm::last_corr();
            // past i64: @floatFromInt, the nearest double
            Ok(i64::try_from(c).map_or(Answer::Num(c as f64), Answer::Int))
        })
    }
}

/// netdefaults() -> [rtt_us, msgs_per_sec, ser_ns_per_kb], the net.* calibration gates; -1 when the host cannot
/// make a list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn net_defaults(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    let mut built: Option<*mut c_void> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call("stzenginestzmnetdefaults", args, argc, out, |a| {
            a.expect(0)?;
            let Some(l) = host().and_then(|h| number_list(h, &stzm::net_defaults())) else {
                return Ok(Answer::Int(-1));
            };
            built = Some(l);
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        if let Some(l) = built {
            // SAFETY: out is this call's answer slot, as this function's contract says.
            unsafe { answer_list(out, l) };
        }
    }
    rc
}

