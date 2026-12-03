//! The 55 natives of the group, all written by hand, in the order of ring_bridge_logic.zig's Reg table: twelve read a
//! Haro list or answer one, which stz_seam has no type for, and the bridge answers a neutral value on the null handle 0
//! (-1, 0, an empty text, an empty list or nothing, function by function), which no generated answer form writes. Each
//! reads its arguments through `stz_seam::call` like a generated native -- the count is checked, numbers read through
//! the input rule, a refusal names the native -- and reads or builds a list through the host's own callbacks, the only
//! way Haro lets an engine see or make one (a list argument is BORROWED for the call, `list_push_list` transfers the
//! inner list's reference into its parent, and the list placed in `out` transfers its reference to the VM).
//!
//! Where the bridge reads an argument by its kind, so does this layer: a text argument that is not a text reads as the
//! empty text (the bridge's `str`), a budget, a step count or a depth that is not a number answers the refusal's number
//! (`isnumber`), and a list argument that is not a list answers the bridge's code for it. The engine objects live in
//! Haro's one handle table, each in a RefCell (a handle lends its object for the call).
//!
//! Differences from the Zig bridge, each a divergence in the batch's report:
//!
//! * `stzenginelogicsetprovenance` refuses a value no 32-bit integer holds (NaN, 2^40): the bridge converts it with
//!   `@intFromFloat` to a C int, which stops the host;
//! * the proof is answered from rows built whole (logic.rs says why);
//! * a text where a handle is wanted is refused (the input rule); the bridge reads it as the null handle.

use crate::common::{f64_of_u64, f64_of_usize};
use crate::{fd, logic, query, sat};
use std::cell::RefCell;
use std::ffi::{c_int, c_void};
use stz_seam::{
    Answer, Args, HostApi, Refusal, RppList, RppVal, TAG_INT, TAG_LIST, TAG_NUM, TAG_STR, call, exact_i64, host,
};

type Prog = RefCell<logic::Program>;
type Solver = RefCell<sat::Sat>;
type Questions = RefCell<query::Db>;
type Problem = RefCell<fd::Problem>;

/// One item of a list answer.
enum Item {
    Num(f64),
    Text(Vec<u8>),
    List(Vec<Item>),
}

/// The arguments of a call as Haro passes them, for reading a list or a kind.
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

fn tag(vals: &[RppVal], k: usize) -> Option<u32> {
    k.checked_sub(1).and_then(|i| vals.get(i)).map(|v| v.tag)
}

fn is_number(vals: &[RppVal], k: usize) -> bool {
    matches!(tag(vals, k), Some(TAG_INT | TAG_NUM))
}

/// Argument `k` as the bridge's `str` reads it: its bytes when it is a text, else the empty text.
fn text_arg<'a>(a: &Args<'a>, vals: &[RppVal], k: usize) -> Result<&'a [u8], Refusal> {
    if tag(vals, k) == Some(TAG_STR) { a.bytes(k) } else { Ok(&[]) }
}

/// Argument `k` as a list lent for the call, or None when it is not a list (the bridge's `gl`).
fn list_arg(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<(&'static HostApi, RppList)>, Refusal> {
    let Some(v) = k.checked_sub(1).and_then(|i| vals.get(i)) else {
        return Err(a.refuse(format!("argument {k} is missing")));
    };
    if v.tag != TAG_LIST {
        return Ok(None);
    }
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let addr =
        usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    Ok(Some((h, std::ptr::with_exposed_provenance_mut::<c_void>(addr))))
}

/// The number of item `i` (1-based) of a lent list: the host's reading of a number, 0 for an item of another kind.
///
/// # Safety
/// `list` is a list Haro lent for the call, and `i` is inside it.
unsafe fn item_num(h: &HostApi, list: RppList, i: u32) -> f64 {
    // SAFETY: as this function's contract says.
    let t = unsafe { (h.list_tag)(list, i) };
    if t == TAG_INT || t == TAG_NUM {
        // SAFETY: as above.
        unsafe { (h.list_num)(list, i) }
    } else {
        0.0
    }
}

/// The items of a lent list as numbers.
///
/// # Safety
/// `list` is a list Haro lent for the call.
unsafe fn list_nums(h: &HostApi, list: RppList) -> Vec<f64> {
    // SAFETY: list_len is Haro's, given a list it lent.
    let n = unsafe { (h.list_len)(list) };
    // SAFETY: as this function's contract says; i runs inside the list.
    (1..=n).map(|i| unsafe { item_num(h, list, i) }).collect()
}

/// A number written as the bridge's `numText` writes it: a whole number below 9e15 as an integer, any other as Zig's
/// `{d}` of a double (the shortest decimal that reads back, never with an exponent; `nan`, `inf`).
fn num_text(v: f64) -> Vec<u8> {
    if v.floor() == v && v.abs() < 9.0e15 {
        return exact_i64(v).unwrap_or(0).to_string().into_bytes();
    }
    if v.is_nan() {
        return b"nan".to_vec();
    }
    format!("{v}").into_bytes()
}

/// The items of a lent list as the bridge's `strList` reads them: a text as its bytes, anything else as a number
/// written as text.
///
/// # Safety
/// `list` is a list Haro lent for the call.
unsafe fn list_texts(h: &HostApi, list: RppList) -> Vec<Vec<u8>> {
    // SAFETY: list_len is Haro's, given a list it lent.
    let n = unsafe { (h.list_len)(list) };
    let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
    for i in 1..=n {
        // SAFETY: as this function's contract says; i is inside the list.
        if unsafe { (h.list_tag)(list, i) } == TAG_STR {
            let mut len: u32 = 0;
            // SAFETY: as above; list_str answers the text's bytes and writes their count into len.
            let p = unsafe { (h.list_str)(list, i, &mut len) };
            let m = usize::try_from(len).unwrap_or(0);
            if p.is_null() || m == 0 {
                out.push(Vec::new());
            } else {
                // SAFETY: the text is `m` bytes at `p`, lent for the call.
                out.push(unsafe { std::slice::from_raw_parts(p, m) }.to_vec());
            }
        } else {
            // SAFETY: as above.
            out.push(num_text(unsafe { item_num(h, list, i) }));
        }
    }
    out
}

/// A whole number from a number: None when it has no integer meaning (a fraction, past 9e15, NaN, infinite).
fn whole_of(v: f64) -> Option<i64> {
    if v.floor() != v || v.abs() > 9.0e15 {
        return None;
    }
    exact_i64(v)
}

/// The bridge's `litList`: every item a literal; one with no integer meaning reads as the literal i64::MAX, which the
/// solver refuses as past the largest variable.
fn literals(nums: &[f64]) -> Vec<i64> {
    nums.iter().map(|&v| whole_of(v).unwrap_or(i64::MAX)).collect()
}

/// The bridge's `wholeList`: every item whole, or None.
fn wholes(nums: &[f64]) -> Option<Vec<i64>> {
    nums.iter().map(|&v| whole_of(v)).collect()
}

/// The bridge's `varList`: a variable number, 0 when it is none.
fn var_list(lits: &[i64]) -> Vec<u32> {
    lits.iter().map(|&v| if v < 1 { 0 } else { u32::try_from(v).unwrap_or(0) }).collect()
}

/// A number the bridge converts with `@intFromFloat` after a range check: its whole part.
fn trunc_u64(v: f64) -> u64 {
    stz_seam::exact_u64(v.trunc()).unwrap_or(0)
}

fn f64_of_i64(x: i64) -> f64 {
    let m = f64_of_u64(x.unsigned_abs());
    if x < 0 { -m } else { m }
}

/// The name of a refusal number, "" for 0 and for a number that names none (the bridges' CodeName).
fn code_name(v: f64, count: usize, name: impl Fn(usize) -> &'static str) -> Answer {
    if !(v >= 0.0) || v >= f64_of_usize(count) {
        return Answer::Text(Vec::new());
    }
    let n = usize::try_from(trunc_u64(v)).unwrap_or(usize::MAX);
    Answer::Text(name(n).as_bytes().to_vec())
}

/// Pushes one item onto a list being built.
///
/// # Safety
/// `list` is a list the host made for this answer, and the call is still running.
unsafe fn push_item(h: &HostApi, list: RppList, v: &Item) {
    match v {
        // SAFETY (each arm): the push functions are Haro's, given a list it made; texts and numbers are copied.
        Item::Num(f) => unsafe { (h.list_push_num)(list, *f) },
        Item::Text(s) => {
            let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
            let n = usize::try_from(len).unwrap_or(0);
            unsafe { (h.list_push_str)(list, s[..n].as_ptr(), len) }
        }
        Item::List(items) => {
            // SAFETY: list_new is Haro's; list_push_list transfers the new list's one reference into its parent.
            let sub = unsafe { (h.list_new)() };
            if sub.is_null() {
                return;
            }
            for item in items {
                // SAFETY: as this function's contract says, for the new list.
                unsafe { push_item(h, sub, item) };
            }
            unsafe { (h.list_push_list)(list, sub) };
        }
    }
}

/// Writes a list of these items into `out`; leaves it as it is when the host cannot make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, items: &[Item]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    for item in items {
        // SAFETY: as this function's contract says, for the list just made.
        unsafe { push_item(h, list, item) };
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

fn texts(v: Vec<Vec<u8>>) -> Vec<Item> {
    v.into_iter().map(Item::Text).collect()
}

/// A native that answers a number, a text or nothing: `$body` is a block answering `Result<Answer, Refusal>`.
macro_rules! scalar {
    ($fname:ident, $name:literal, $n:literal, |$a:ident, $v:ident| $body:block) => {
        #[doc = concat!("`", $name, "`, answered as ring_bridge_logic.zig answers it.")]
        ///
        /// # Safety
        /// `args`, `argc` and `out` are as Haro passes them to every native.
        pub unsafe extern "C" fn $fname(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
            // SAFETY: as this function's contract says.
            let $v = unsafe { raw(args, argc) };
            let _ = $v;
            let run = |$a: &Args| -> Result<Answer, Refusal> {
                $a.expect($n)?;
                $body
            };
            // SAFETY: as this function's contract says.
            unsafe { call($name, args, argc, out, run) }
        }
    };
}

/// A native that answers a list: `$body` is a block answering `Result<Vec<Item>, Refusal>`.
macro_rules! listing {
    ($fname:ident, $name:literal, $n:literal, |$a:ident, $v:ident| $body:block) => {
        #[doc = concat!("`", $name, "`, answered as ring_bridge_logic.zig answers it.")]
        ///
        /// # Safety
        /// `args`, `argc` and `out` are as Haro passes them to every native.
        pub unsafe extern "C" fn $fname(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
            // SAFETY: as this function's contract says.
            let $v = unsafe { raw(args, argc) };
            let _ = $v;
            let mut items: Vec<Item> = Vec::new();
            let run = |$a: &Args| -> Result<Answer, Refusal> {
                $a.expect($n)?;
                items = $body?;
                Ok(Answer::Nil)
            };
            // SAFETY: as this function's contract says.
            let rc = unsafe { call($name, args, argc, out, run) };
            if rc == 0 {
                // SAFETY: `out` is this call's answer slot, as this function's contract says.
                unsafe { answer_list(out, &items) };
            }
            rc
        }
    };
}

fn int(x: i64) -> Result<Answer, Refusal> {
    Ok(Answer::Int(x))
}

fn num(x: f64) -> Result<Answer, Refusal> {
    Ok(Answer::Num(x))
}

fn text(x: &[u8]) -> Result<Answer, Refusal> {
    Ok(Answer::Text(x.to_vec()))
}

// ---------------------------------------------------------------- tier 1: rules to a fixed point

scalar!(logic_new, "stzenginelogicnew", 0, |a, v| { stz_seam::store(RefCell::new(logic::Program::new()), a) });

scalar!(logic_free, "stzenginelogicfree", 1, |a, v| {
    drop(a.release::<Prog>(1)?);
    Ok(Answer::Nil)
});

scalar!(logic_load, "stzenginelogicload", 2, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return int(-1) };
    let t = text_arg(a, v, 2)?;
    int(p.borrow_mut().load(t).number())
});

scalar!(logic_check, "stzenginelogiccheck", 2, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return int(-1) };
    let t = text_arg(a, v, 2)?;
    int(p.borrow_mut().check(t).number())
});

scalar!(logic_add_facts, "stzenginelogicaddfacts", 4, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return int(-1) };
    let Some((h, list)) = list_arg(a, v, 4)? else { return int(logic::Code::Syntax.number()) };
    // SAFETY: the list is lent by Haro for the call.
    let vals = unsafe { list_texts(h, list) };
    let ar = a.f64(3)?;
    if !(ar >= 0.0) || ar > 1000.0 {
        return int(logic::Code::ArityLimit.number());
    }
    let arity = u32::try_from(trunc_u64(ar)).unwrap_or(0);
    let pred = text_arg(a, v, 2)?;
    int(p.borrow_mut().add_facts(pred, arity, &vals).number())
});

scalar!(logic_set_budget, "stzenginelogicsetbudget", 2, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return int(-1) };
    if !is_number(v, 2) {
        p.borrow_mut().set_budget(-1.0);
        return int(logic::Code::BudgetUnreadable.number());
    }
    let n = a.f64(2)?;
    int(p.borrow_mut().set_budget(n).number())
});

scalar!(logic_set_provenance, "stzenginelogicsetprovenance", 2, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return Ok(Answer::Nil) };
    let x = a.f64(2)?;
    let on = exact_i64(x.trunc()).and_then(|t| i32::try_from(t).ok());
    let Some(on) = on else {
        return Err(a.refuse(format!("argument 2 is {x}, outside the range of a 32-bit integer")));
    };
    p.borrow_mut().set_provenance(on);
    Ok(Answer::Nil)
});

scalar!(logic_run, "stzenginelogicrun", 1, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return int(-1) };
    int(p.borrow_mut().run().number())
});

scalar!(logic_error, "stzenginelogicerror", 1, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return text(b"") };
    text(p.borrow().error_text())
});

scalar!(logic_code_name, "stzenginelogiccodename", 1, |a, v| {
    let x = a.f64(1)?;
    Ok(code_name(x, logic::Code::COUNT, |n| logic::Code::from_number(n).map_or("", logic::Code::name)))
});

listing!(logic_facts, "stzenginelogicfacts", 2, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return Ok(Answer::Nil) };
    let pred = text_arg(a, v, 2)?;
    let rows = p.borrow().facts(pred);
    Ok::<Vec<Item>, Refusal>(rows.into_iter().map(|r| Item::List(texts(r))).collect())
});

scalar!(logic_count, "stzenginelogiccount", 2, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return int(0) };
    let pred = text_arg(a, v, 2)?;
    int(i64::from(p.borrow().count_of(pred)))
});

scalar!(logic_has, "stzenginelogichas", 3, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return int(0) };
    let Some((h, list)) = list_arg(a, v, 3)? else { return int(0) };
    // SAFETY: the list is lent by Haro for the call.
    let args = unsafe { list_texts(h, list) };
    let pred = text_arg(a, v, 2)?;
    int(i64::from(p.borrow_mut().has(pred, &args)))
});

listing!(logic_proof, "stzenginelogicproof", 3, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return Ok(Answer::Nil) };
    let Some((h, list)) = list_arg(a, v, 3)? else { return Ok(Answer::Nil) };
    // SAFETY: the list is lent by Haro for the call.
    let args = unsafe { list_texts(h, list) };
    let pred = text_arg(a, v, 2)?;
    let rows = p.borrow_mut().proof(pred, &args);
    Ok::<Vec<Item>, Refusal>(
        rows.into_iter()
            .map(|(d, f, how)| Item::List(vec![Item::Num(f64::from(d)), Item::Text(f), Item::Text(how)]))
            .collect(),
    )
});

scalar!(logic_stat, "stzenginelogicstat", 2, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return num(-1.0) };
    let name = text_arg(a, v, 2)?;
    num(p.borrow().stat(name))
});

scalar!(logic_reset_peak, "stzenginelogicresetpeak", 1, |a, v| {
    if let Some(p) = a.nullable::<Prog>(1)? {
        p.borrow_mut().reset_peak();
    }
    Ok(Answer::Nil)
});

listing!(logic_predicates, "stzenginelogicpredicates", 1, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return Ok(Answer::Nil) };
    let rows = p.borrow().predicates();
    Ok::<Vec<Item>, Refusal>(
        rows.into_iter()
            .map(|(name, arity, count, rules)| {
                Item::List(vec![
                    Item::Text(name),
                    Item::Num(f64::from(arity)),
                    Item::Num(f64::from(count)),
                    Item::Num(f64::from(rules)),
                ])
            })
            .collect(),
    )
});

listing!(logic_rules, "stzenginelogicrules", 1, |a, v| {
    let Some(p) = a.nullable::<Prog>(1)? else { return Ok(Answer::Nil) };
    let rules = p.borrow().rules();
    Ok::<Vec<Item>, Refusal>(texts(rules))
});

scalar!(logic_default_budget, "stzenginelogicdefaultbudget", 0, |a, v| {
    int(i64::try_from(logic::DEFAULT_BUDGET).unwrap_or(i64::MAX))
});

// ---------------------------------------------------------------- SAT (Kissat)

scalar!(sat_new, "stzenginelogicsatnew", 0, |a, v| { stz_seam::store_optional(sat::Sat::create().map(RefCell::new), a) });

scalar!(sat_free, "stzenginelogicsatfree", 1, |a, v| {
    // the bridge resolves the handle first (a stale one is refused), then releases it
    if a.nullable::<Solver>(1)?.is_none() {
        return Ok(Answer::Nil);
    }
    drop(a.release::<Solver>(1)?);
    Ok(Answer::Nil)
});

scalar!(sat_add_clause, "stzenginelogicsataddclause", 2, |a, v| {
    let Some(s) = a.nullable::<Solver>(1)? else { return int(-1) };
    let Some((h, list)) = list_arg(a, v, 2)? else { return int(sat::Code::Literal.number()) };
    // SAFETY: the list is lent by Haro for the call.
    let lits = literals(&unsafe { list_nums(h, list) });
    int(s.borrow_mut().add_clause(&lits).number())
});

scalar!(sat_add_clauses, "stzenginelogicsataddclauses", 2, |a, v| {
    let Some(s) = a.nullable::<Solver>(1)? else { return int(-1) };
    let Some((h, list)) = list_arg(a, v, 2)? else { return int(sat::Code::Literal.number()) };
    // SAFETY: the list is lent by Haro for the call.
    let lits = literals(&unsafe { list_nums(h, list) });
    let mut s = s.borrow_mut();
    let mut start: usize = 0;
    for (i, &l) in lits.iter().enumerate() {
        if l == 0 {
            let c = s.add_clause(&lits[start..i]);
            if c != sat::Code::None {
                return int(c.number());
            }
            start = i + 1;
        }
    }
    if start != lits.len() {
        return int(s.add_clause(&lits[start..]).number());
    }
    int(0)
});

scalar!(sat_solve, "stzenginelogicsatsolve", 3, |a, v| {
    let Some(s) = a.nullable::<Solver>(1)? else { return int(-1) };
    let c = a.f64(2)?;
    let m = a.f64(3)?;
    let conflicts = if (1.0..=4.0e9).contains(&c) { u32::try_from(trunc_u64(c)).unwrap_or(0) } else { 0 };
    let ms = if (1.0..=4.0e9).contains(&m) { u32::try_from(trunc_u64(m)).unwrap_or(0) } else { 0 };
    let mut s = s.borrow_mut();
    if s.solve(conflicts, ms) != sat::Code::None {
        return int(-1);
    }
    int(s.status.number())
});

scalar!(sat_value, "stzenginelogicsatvalue", 2, |a, v| {
    let Some(s) = a.nullable::<Solver>(1)? else { return int(0) };
    let x = a.f64(2)?;
    if !(x >= 1.0) || x > 1.0e12 {
        return int(0);
    }
    let var = i64::try_from(trunc_u64(x)).unwrap_or(0);
    int(i64::from(s.borrow().value(var)))
});

listing!(sat_model, "stzenginelogicsatmodel", 1, |a, v| {
    let Some(s) = a.nullable::<Solver>(1)? else { return Ok(Answer::Nil) };
    let s = s.borrow();
    let mut out = Vec::new();
    if s.status == sat::Status::Sat {
        for var in 1..=s.nvars {
            let sign = usize::try_from(var).ok().and_then(|i| s.model.get(i)).copied().unwrap_or(0);
            out.push(Item::Num(f64::from(var) * f64::from(sign)));
        }
    }
    Ok::<Vec<Item>, Refusal>(out)
});

scalar!(sat_stat, "stzenginelogicsatstat", 2, |a, v| {
    let Some(s) = a.nullable::<Solver>(1)? else { return num(-1.0) };
    let name = text_arg(a, v, 2)?;
    let s = s.borrow();
    let is = |n: &str| name.eq_ignore_ascii_case(n.as_bytes());
    let x = if is("variables") {
        f64::from(s.nvars)
    } else if is("clauses") {
        f64_of_u64(s.nclauses)
    } else if is("literals") {
        f64_of_u64(u64::try_from(s.lits.len()).unwrap_or(u64::MAX).saturating_sub(s.nclauses))
    } else if is("status") {
        f64_of_i64(s.status.number())
    } else if is("checked") {
        if s.checked { 1.0 } else { 0.0 }
    } else if is("ns") {
        f64_of_u64(s.solve_ns)
    } else {
        -1.0
    };
    num(x)
});

scalar!(sat_error, "stzenginelogicsaterror", 1, |a, v| {
    let Some(s) = a.nullable::<Solver>(1)? else { return text(b"") };
    text(s.borrow().error_text())
});

scalar!(sat_code_name, "stzenginelogicsatcodename", 1, |a, v| {
    let x = a.f64(1)?;
    Ok(code_name(x, sat::Code::COUNT, |n| sat::Code::from_number(n).map_or("", sat::Code::name)))
});

scalar!(sat_version, "stzenginelogicsatversion", 0, |a, v| { text(&sat::version()) });

// ---------------------------------------------------------------- tier 2: questions

scalar!(q_new, "stzenginelogicqnew", 0, |a, v| { stz_seam::store(RefCell::new(query::Db::new()), a) });

scalar!(q_free, "stzenginelogicqfree", 1, |a, v| {
    if a.nullable::<Questions>(1)?.is_none() {
        return Ok(Answer::Nil);
    }
    drop(a.release::<Questions>(1)?);
    Ok(Answer::Nil)
});

scalar!(q_load, "stzenginelogicqload", 2, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return int(-1) };
    let t = text_arg(a, v, 2)?;
    int(d.borrow_mut().load(t).number())
});

scalar!(q_check, "stzenginelogicqcheck", 2, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return int(-1) };
    let t = text_arg(a, v, 2)?;
    int(d.borrow_mut().check(t).number())
});

scalar!(q_set_steps, "stzenginelogicqsetsteps", 2, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return int(-1) };
    let n = if is_number(v, 2) { a.f64(2)? } else { -1.0 };
    int(d.borrow_mut().set_steps(n).number())
});

scalar!(q_set_depth, "stzenginelogicqsetdepth", 2, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return int(-1) };
    let n = if is_number(v, 2) { a.f64(2)? } else { -1.0 };
    int(d.borrow_mut().set_depth(n).number())
});

scalar!(q_ask, "stzenginelogicqask", 2, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return int(-1) };
    let t = text_arg(a, v, 2)?;
    int(d.borrow_mut().ask(t).number())
});

scalar!(q_error, "stzenginelogicqerror", 1, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return text(b"") };
    text(d.borrow().error_text())
});

scalar!(q_code_name, "stzenginelogicqcodename", 1, |a, v| {
    let x = a.f64(1)?;
    Ok(code_name(x, query::Code::COUNT, |n| query::Code::from_number(n).map_or("", query::Code::name)))
});

listing!(q_unknowns, "stzenginelogicqunknowns", 1, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return Ok(Answer::Nil) };
    let names = d.borrow().unknowns();
    Ok::<Vec<Item>, Refusal>(texts(names))
});

listing!(q_answers, "stzenginelogicqanswers", 1, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return Ok(Answer::Nil) };
    let rows = d.borrow().answers();
    Ok::<Vec<Item>, Refusal>(rows.into_iter().map(|r| Item::List(texts(r))).collect())
});

scalar!(q_stat, "stzenginelogicqstat", 2, |a, v| {
    let Some(d) = a.nullable::<Questions>(1)? else { return num(-1.0) };
    let name = text_arg(a, v, 2)?;
    num(d.borrow().stat(name))
});

// ---------------------------------------------------------------- tier 3: finite domains

scalar!(fd_new, "stzenginelogicfdnew", 0, |a, v| { stz_seam::store(RefCell::new(fd::Problem::new()), a) });

scalar!(fd_free, "stzenginelogicfdfree", 1, |a, v| {
    if a.nullable::<Problem>(1)?.is_none() {
        return Ok(Answer::Nil);
    }
    drop(a.release::<Problem>(1)?);
    Ok(Answer::Nil)
});

scalar!(fd_var, "stzenginelogicfdvar", 3, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return int(0) };
    let lo = whole_of(a.f64(2)?);
    let hi = whole_of(a.f64(3)?);
    let mut f = f.borrow_mut();
    let (Some(lo), Some(hi)) = (lo, hi) else {
        f.fail(fd::Code::Domain, "a bound of the domain is not a whole number");
        return int(0);
    };
    int(i64::from(f.add_range(lo, hi)))
});

scalar!(fd_var_values, "stzenginelogicfdvarvalues", 2, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return int(0) };
    let list = list_arg(a, v, 2)?;
    // SAFETY: the list is lent by Haro for the call.
    let vals = list.and_then(|(h, l)| wholes(&unsafe { list_nums(h, l) }));
    let mut f = f.borrow_mut();
    let Some(vals) = vals else {
        f.fail(fd::Code::Domain, "the values of a domain are whole numbers");
        return int(0);
    };
    int(i64::from(f.add_values(&vals)))
});

scalar!(fd_linear, "stzenginelogicfdlinear", 5, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return int(-1) };
    let coefs_list = list_arg(a, v, 2)?;
    let vars_list = list_arg(a, v, 3)?;
    // SAFETY (both): each list is lent by Haro for the call.
    let coefs = coefs_list.and_then(|(h, l)| wholes(&unsafe { list_nums(h, l) }));
    let raw_vars = match coefs {
        Some(_) => vars_list.and_then(|(h, l)| wholes(&unsafe { list_nums(h, l) })),
        None => None,
    };
    let op_text = text_arg(a, v, 4)?;
    let mut f = f.borrow_mut();
    let (Some(coefs), Some(raw_vars)) = (coefs, raw_vars) else {
        return int(f.fail(fd::Code::Constraint, "coefficients and variables are lists of whole numbers").number());
    };
    let vars = var_list(&raw_vars);
    let Some(op) = fd::op_of(op_text) else {
        let why = format!(
            "'{}' is not an operator; the operators are = != <= >= < >",
            String::from_utf8_lossy(op_text)
        );
        return int(f.fail(fd::Code::Constraint, &why).number());
    };
    let Some(c) = whole_of(a.f64(5)?) else {
        return int(f.fail(fd::Code::Constraint, "the constant is not a whole number").number());
    };
    int(f.add_linear(&coefs, &vars, op, c).number())
});

scalar!(fd_all_different, "stzenginelogicfdalldifferent", 2, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return int(-1) };
    let list = list_arg(a, v, 2)?;
    // SAFETY: the list is lent by Haro for the call.
    let raw_vars = list.and_then(|(h, l)| wholes(&unsafe { list_nums(h, l) }));
    let mut f = f.borrow_mut();
    let Some(raw_vars) = raw_vars else {
        return int(f.fail(fd::Code::Constraint, "the variables are a list of whole numbers").number());
    };
    int(f.add_all_different(&var_list(&raw_vars)).number())
});

fn method_of(x: f64) -> fd::Method {
    if x == 1.0 {
        fd::Method::Search
    } else if x == 2.0 {
        fd::Method::Sat
    } else {
        fd::Method::Auto
    }
}

/// The bridge's node budget: a number from 1, capped at 10^15, else 0 (none).
fn node_budget(nb: f64) -> u64 {
    if nb >= 1.0 { trunc_u64(nb.min(1.0e15)) } else { 0 }
}

/// The bridge's time budget in milliseconds: 1 to 4e9, else 0 (none).
fn millis(ms: f64) -> u32 {
    if (1.0..=4.0e9).contains(&ms) { u32::try_from(trunc_u64(ms)).unwrap_or(0) } else { 0 }
}

scalar!(fd_solve, "stzenginelogicfdsolve", 4, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return int(-1) };
    let m = method_of(a.f64(2)?);
    let nb = node_budget(a.f64(3)?);
    let ms = millis(a.f64(4)?);
    let mut f = f.borrow_mut();
    if f.solve(m, nb, ms, 1) != fd::Code::None {
        return int(-1);
    }
    int(f.status.number())
});

scalar!(fd_count, "stzenginelogicfdcount", 4, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return int(-1) };
    let lim = a.f64(2)?;
    let nb = node_budget(a.f64(3)?);
    let ms = millis(a.f64(4)?);
    let limit = if lim >= 2.0 { trunc_u64(lim.min(1.0e15)) } else { 2 };
    let mut f = f.borrow_mut();
    if f.solve(fd::Method::Search, nb, ms, limit) != fd::Code::None {
        return int(-1);
    }
    num(f64_of_u64(f.solutions_counted))
});

scalar!(fd_value, "stzenginelogicfdvalue", 2, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return int(0) };
    let x = a.f64(2)?;
    let f = f.borrow();
    if f.status != fd::Status::Solved || !(x >= 1.0) || x > f64_of_usize(f.solution.len()) {
        return int(0);
    }
    let i = usize::try_from(trunc_u64(x - 1.0)).unwrap_or(usize::MAX);
    num(f.solution.get(i).copied().map_or(0.0, f64_of_i64))
});

listing!(fd_solution, "stzenginelogicfdsolution", 1, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return Ok(Answer::Nil) };
    let f = f.borrow();
    let mut out = Vec::new();
    if f.status == fd::Status::Solved {
        out.extend(f.solution.iter().map(|&x| Item::Num(f64_of_i64(x))));
    }
    Ok::<Vec<Item>, Refusal>(out)
});

scalar!(fd_stat, "stzenginelogicfdstat", 2, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return num(-1.0) };
    let name = text_arg(a, v, 2)?;
    let f = f.borrow();
    let is = |n: &str| name.eq_ignore_ascii_case(n.as_bytes());
    let x = if is("variables") {
        f64_of_usize(f.variables())
    } else if is("constraints") {
        f64_of_usize(f.constraints())
    } else if is("status") {
        f64_of_i64(f.status.number())
    } else if is("method") {
        f64_of_i64(f.method_used.number())
    } else if is("checked") {
        if f.checked { 1.0 } else { 0.0 }
    } else if is("nodes") {
        f64_of_u64(f.nodes)
    } else if is("propagations") {
        f64_of_u64(f.propagations)
    } else if is("solutions") {
        f64_of_u64(f.solutions_counted)
    } else if is("satvariables") {
        f64_of_u64(f.sat_vars)
    } else if is("satclauses") {
        f64_of_u64(f.sat_clauses)
    } else if is("ns") {
        f64_of_u64(f.solve_ns)
    } else {
        -1.0
    };
    num(x)
});

scalar!(fd_error, "stzenginelogicfderror", 1, |a, v| {
    let Some(f) = a.nullable::<Problem>(1)? else { return text(b"") };
    text(f.borrow().error_text())
});

scalar!(fd_code_name, "stzenginelogicfdcodename", 1, |a, v| {
    let x = a.f64(1)?;
    Ok(code_name(x, fd::Code::COUNT, |n| fd::Code::from_number(n).map_or("", fd::Code::name)))
});
