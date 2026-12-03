//! The z3 group: satisfiability modulo theories through Z3 5.3.3, vendored (stzlib-logic R8). Ported from
//! engine/src/z3.zig (stzlib 9f08c4dec) function for function; the bridge, ring_bridge_z3.zig, is native.rs.
//!
//! One call: an SMT-LIB 2 script is evaluated by Z3's own command interpreter, in a context of its own, and Z3's output
//! is returned as text. Budgets: milliseconds (a watchdog thread calls Z3_interrupt at the deadline, and the running
//! check answers "unknown") and megabytes (Z3's own memory_max_size, process-wide, set on every call). Refusals, named,
//! before Z3 sees the script: LOGIC-SMT-EMPTY, LOGIC-SMT-TOO-LARGE (over 16 MB), LOGIC-SMT-SYNTAX (a zero byte). After:
//! LOGIC-SMT-ERROR, with Z3's own output and message.
//!
//! Z3's DEFAULT error handler prints and calls exit(1): every context made here gets a handler that does nothing, and
//! the error is read with Z3_get_error_code instead.
//!
//! Every Z3 call is here, each with its SAFETY comment; the declarations are ffi.rs.

use crate::ffi;
use std::ffi::{CStr, CString, c_int, c_uint};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const MAX_SCRIPT: usize = 16 * 1024 * 1024;

/// 0 answered, 1 the time budget ran out, 2 LOGIC-SMT-ERROR, 3 refused before Z3 saw the script.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Answered = 0,
    Stopped = 1,
    Z3Error = 2,
    Refused = 3,
}

pub struct Outcome {
    pub status: Status,
    pub text: Vec<u8>,
    pub ms: u64,
}

fn refused(text: String) -> Outcome {
    Outcome { status: Status::Refused, text: text.into_bytes(), ms: 0 }
}

unsafe extern "C" fn quiet_handler(_c: *mut ffi::Context, _e: c_int) {}

/// The version of the vendored Z3, such as "5.3.3".
pub fn version() -> Vec<u8> {
    let (mut ma, mut mi, mut bu, mut re): (c_uint, c_uint, c_uint, c_uint) = (0, 0, 0, 0);
    // SAFETY: four writable unsigned integers.
    unsafe { ffi::Z3_get_version(&mut ma, &mut mi, &mut bu, &mut re) };
    format!("{ma}.{mi}.{bu}").into_bytes()
}

/// A context, deleted when dropped.
struct Ctx(*mut ffi::Context);

impl Drop for Ctx {
    fn drop(&mut self) {
        // SAFETY: self.0 is the context Z3_mk_context made, deleted once, here.
        unsafe { ffi::Z3_del_context(self.0) };
    }
}

/// The watchdog of a time budget: at the deadline it interrupts the context and records that it did; dropped, it is
/// told to stop and joined.
struct Dog {
    stop: Arc<(Mutex<bool>, Condvar)>,
    fired: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Dog {
    fn start(ctx: *mut ffi::Context, ms: u32) -> Option<Dog> {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let fired = Arc::new(AtomicBool::new(false));
        let (s2, f2) = (Arc::clone(&stop), Arc::clone(&fired));
        let addr = ctx.expose_provenance();
        let thread = std::thread::Builder::new()
            .name(String::from("stz-z3-watchdog"))
            .spawn(move || {
                let deadline = Instant::now() + Duration::from_millis(u64::from(ms));
                let (flag, cv) = &*s2;
                let mut done = flag.lock().unwrap_or_else(|p| p.into_inner());
                while !*done {
                    let now = Instant::now();
                    if now >= deadline {
                        f2.store(true, Ordering::SeqCst);
                        let ctx = std::ptr::with_exposed_provenance_mut::<ffi::Context>(addr);
                        // SAFETY: the context lives until the eval that started this watchdog has joined it;
                        // Z3_interrupt is Z3's way to stop a running check from another thread.
                        unsafe { ffi::Z3_interrupt(ctx) };
                        return;
                    }
                    done = cv.wait_timeout(done, deadline - now).map_or_else(|p| p.into_inner().0, |(g, _)| g);
                }
            })
            .ok()?;
        Some(Dog { stop, fired, thread: Some(thread) })
    }

    /// Stops the watchdog and answers whether it fired.
    fn finish(mut self) -> bool {
        self.halt();
        self.fired.load(Ordering::SeqCst)
    }

    fn halt(&mut self) {
        let (flag, cv) = &*self.stop;
        *flag.lock().unwrap_or_else(|p| p.into_inner()) = true;
        cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Dog {
    fn drop(&mut self) {
        self.halt();
    }
}

/// Evaluates an SMT-LIB 2 script within `ms` milliseconds and `mb` megabytes (0: no limit of that kind). None when Z3
/// could not start (out of memory).
pub fn eval(script: &[u8], ms: u32, mb: u32) -> Option<Outcome> {
    // z3.zig trims " \t\r\n", and those four only
    if script.iter().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')) {
        return Some(refused(String::from("LOGIC-SMT-EMPTY: the script is empty")));
    }
    if script.len() > MAX_SCRIPT {
        return Some(refused(format!("LOGIC-SMT-TOO-LARGE: the script is {} bytes; the most is {MAX_SCRIPT}", script.len())));
    }
    let Ok(z) = CString::new(script) else {
        return Some(refused(String::from("LOGIC-SMT-SYNTAX: the script holds a zero byte")));
    };
    // memory_max_size is Z3's own, process-wide: set on every call, so one call's budget is never another's
    let mtext = CString::new(mb.to_string()).ok()?;
    // SAFETY: both texts are zero-terminated and alive for the call.
    unsafe { ffi::Z3_global_param_set(c"memory_max_size".as_ptr(), mtext.as_ptr()) };
    // SAFETY: Z3_mk_config takes nothing and answers a new configuration or null.
    let cfg = unsafe { ffi::Z3_mk_config() };
    if cfg.is_null() {
        return None;
    }
    // SAFETY: cfg is live; both texts are zero-terminated literals; the configuration is deleted once, after the
    // context is made from it (Z3 copies what it needs).
    let raw = unsafe {
        ffi::Z3_set_param_value(cfg, c"model".as_ptr(), c"true".as_ptr());
        let ctx = ffi::Z3_mk_context(cfg);
        ffi::Z3_del_config(cfg);
        ctx
    };
    if raw.is_null() {
        return None;
    }
    let ctx = Ctx(raw);
    // SAFETY: ctx.0 is live; the handler does nothing and is valid for the life of the library.
    unsafe { ffi::Z3_set_error_handler(ctx.0, Some(quiet_handler)) };
    let t0 = Instant::now();
    let dog = if ms > 0 { Some(Dog::start(ctx.0, ms)?) } else { None };
    // SAFETY: ctx.0 is live; z is zero-terminated and alive for the call. The answer is a text the context owns, read
    // before the context is deleted.
    let out = unsafe { ffi::Z3_eval_smtlib2_string(ctx.0, z.as_ptr()) };
    let fired = dog.map(Dog::finish).unwrap_or(false);
    let elapsed = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
    // SAFETY: out is null or a zero-terminated text owned by the live context.
    let text: Vec<u8> = if out.is_null() { Vec::new() } else { unsafe { CStr::from_ptr(out) }.to_bytes().to_vec() };
    // SAFETY: ctx.0 is live.
    let code = unsafe { ffi::Z3_get_error_code(ctx.0) };
    if fired {
        return Some(Outcome { status: Status::Stopped, text, ms: elapsed });
    }
    if code != ffi::OK {
        // SAFETY: ctx.0 is live; the message is null or a zero-terminated text Z3 owns.
        let m = unsafe { ffi::Z3_get_error_msg(ctx.0, code) };
        // SAFETY: m is non-null and zero-terminated where read.
        let msg: Vec<u8> = if m.is_null() { Vec::new() } else { unsafe { CStr::from_ptr(m) }.to_bytes().to_vec() };
        let mut both = b"LOGIC-SMT-ERROR: ".to_vec();
        both.extend_from_slice(&text);
        let holds = msg.is_empty() || text.windows(msg.len()).any(|w| w == msg.as_slice());
        if !holds {
            if !text.is_empty() {
                both.push(b'\n');
            }
            both.extend_from_slice(&msg);
        }
        return Some(Outcome { status: Status::Z3Error, text: both, ms: elapsed });
    }
    Some(Outcome { status: Status::Answered, text, ms: elapsed })
}
