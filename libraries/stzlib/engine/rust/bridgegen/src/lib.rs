//! stz_bridgegen -- the bridge generator of the engine's Rust groups (stzlib-rust U2).
//!
//! A group declares, in one file, `seam.decl`, every name it registers with Haro: the name, the Rust function that
//! answers it, the types of its arguments and of its answer. A group's `build.rs` calls `generate`, which writes the
//! natives Haro calls and the table `rpp_init` registers into `$OUT_DIR/bridge.rs`. Every argument is read through
//! stz_seam's input rule and every answer crosses through `IntoAnswer`, so no group writes seam code by hand.
//!
//! This replaces the one design of the Zig engine that had no Rust twin: the comptime trampoline table that adapted
//! Ring-shaped bridge functions to Haro's call shape (substrate-poc UNMAPPED.md, item 1).
//!
//! # The declaration
//!
//! ```text
//! # a comment, and blank lines, are skipped
//! stzengine_numtheory_gcd   numtheory::gcd(i64, i64) -> i64
//! stzengine_x_parse         x::parse(text) -> i64?          a `?` answer: the function returns Result<T, String>,
//!                                                            and an Err is refused with its text
//! stzengine_x_reset         x::reset() -> none
//! stzengine_x_concat        x::concat_native!               a native written by hand in Haro's call shape, for a
//!                                                            bridge that counts or tests its arguments
//! ```
//!
//! Every registered name is a line here, a hand-written native included, so seam.decl is the one source of a
//! library's names and of their order.
//!
//! Argument types: `i64 i32 u16 u32 u64 usize f64 finite text bytes` (`finite` is an f64 that is not NaN or infinite;
//! `text` is `&str`, refused when not UTF-8; `bytes` is `&[u8]`), `handle<path>` (the object a live handle names, lent
//! for the call, `&path`), `nullable<path>` (the same, or None for the null handle 0 and Haro's empty value, which
//! library code passes for "no object") and `release<path>` (the object taken out of Haro's handle table,
//! `Option<path>`, None for a stale or null handle). Answer types: the same numbers, `text` (a `String`), `bytes` (a
//! `Vec<u8>`), `none`, `zero` (the function returns nothing and the native answers 0, as the Zig bridges that act do),
//! `handle<path>` (the function returns the object, which goes into Haro's handle table; the native answers its
//! handle) and `optional<path>` (the function returns `Option<path>`; None answers the null handle 0). A path is taken
//! from the crate's root. A line the generator cannot read stops the build, naming the line.
//!
//! # Lists (SEAM-LIST-01)
//!
//! ```text
//! stzengine_s_cosine   s::cosine(list<finite>, list<finite>) -> f64
//! stzengine_s_rows     s::rows(list<any>, i64) -> list?
//! ```
//!
//! A list argument is `list<item>`, and the function takes it as a slice, lent for the call: `list<f64>` is `&[f64]`
//! (NaN and the infinities taken), `list<finite>` is `&[f64]` (refused), `list<i64>` is `&[i64]`, `list<text>` is
//! `&[&str]` (each item refused when not UTF-8), `list<bytes>` is `&[&[u8]]`, and `list<any>` is `&[stz_seam::Item]`,
//! any items, nested lists included. An integer item of magnitude 2^53 or more is refused wherever it is read: the
//! host hands a list's numbers over as doubles. An item of another kind than the list's is refused, naming the
//! argument and the item. The answer `list` takes a `Vec` of anything `stz_seam::IntoItem` -- numbers, texts
//! (`String`, `Vec<u8>`), `Option` (None is nothing), `stz_seam::Item`, and `Vec`s of these, which nest -- and builds
//! it in Haro as a list, children first; `list?` takes `Result<Vec<..>, String>`.

use std::fmt::Write as _;
use std::path::Path;

const ARG_TYPES: [&str; 10] = ["i64", "i32", "u16", "u32", "u64", "usize", "f64", "finite", "text", "bytes"];
const ANSWER_TYPES: [&str; 11] = ["i64", "i32", "u32", "u64", "usize", "f64", "text", "bytes", "none", "zero", "list"];
/// The argument forms that name an object type: `handle<path>`, `nullable<path>`, `release<path>`.
const OBJECT_ARGS: [&str; 3] = ["handle", "nullable", "release"];
/// The items of a list argument, `list<item>`; each is read by stz_seam's `Args::list_<item>`.
const LIST_ITEMS: [&str; 6] = ["f64", "finite", "i64", "text", "bytes", "any"];

/// `form<path>`: the path inside, when the type is that form.
fn object_type<'t>(t: &'t str, form: &str) -> Option<&'t str> {
    let inner = t.strip_prefix(form)?.strip_prefix('<')?.strip_suffix('>')?;
    if is_path(inner) { Some(inner) } else { None }
}

/// `list<item>`: the item, when the type is a list argument.
fn list_item(t: &str) -> Option<&str> {
    let inner = t.strip_prefix("list<")?.strip_suffix('>')?;
    LIST_ITEMS.iter().find(|&&i| i == inner).copied()
}

fn arg_ok(t: &str) -> bool {
    ARG_TYPES.contains(&t) || OBJECT_ARGS.iter().any(|f| object_type(t, f).is_some()) || list_item(t).is_some()
}

fn answer_ok(t: &str) -> bool {
    ANSWER_TYPES.contains(&t) || object_type(t, "handle").is_some() || object_type(t, "optional").is_some()
}

/// The reader of argument k of type t, as generated code.
fn reader(t: &str, k: usize) -> String {
    for f in OBJECT_ARGS {
        if let Some(p) = object_type(t, f) {
            return format!("a.{f}::<crate::{p}>({k})?");
        }
    }
    // a list is read whole, and lent to the function as a slice
    if let Some(i) = list_item(t) {
        return format!("&a.list_{i}({k})?");
    }
    format!("a.{t}({k})?")
}

/// How the function's value r becomes the answer, as generated code.
fn answering(t: &str) -> String {
    if t == "list" {
        String::from("::stz_seam::list_answer(r, a)")
    } else if object_type(t, "handle").is_some() {
        String::from("::stz_seam::store(r, a)")
    } else if object_type(t, "optional").is_some() {
        String::from("::stz_seam::store_optional(r, a)")
    } else if t == "zero" {
        String::from("{ let () = r; Ok(::stz_seam::Answer::Int(0)) }")
    } else {
        String::from("::stz_seam::IntoAnswer::into_answer(r, a)")
    }
}

/// One line of a seam.decl.
#[derive(Debug, PartialEq)]
pub struct Decl {
    pub name: String,
    pub path: String,
    pub args: Vec<String>,
    pub answer: String,
    pub fallible: bool,
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_path(s: &str) -> bool {
    !s.is_empty() && s.split("::").all(is_name)
}

/// Reads a seam.decl's text; an error names the line and what is wrong with it.
pub fn parse(text: &str) -> Result<Vec<Decl>, String> {
    let mut out: Vec<Decl> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line_no = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |why: &str| format!("seam.decl line {line_no}: {why}: {line}");
        let (name, rest) = line.split_once(char::is_whitespace).ok_or_else(|| bad("no function after the name"))?;
        let rest = rest.trim();
        if !is_name(name) {
            return Err(bad("a registered name is letters, digits and _"));
        }
        if out.iter().any(|d| d.name.eq_ignore_ascii_case(name)) {
            return Err(bad("this name is declared twice (Haro finds names without regard to case)"));
        }
        // `name  path!`: a native written by hand in Haro's call shape, registered as it is (a bridge that counts
        // or tests its arguments); it reads them through stz_seam::call like a generated one
        if let Some(hand) = rest.strip_suffix('!') {
            let hand = hand.trim();
            if !is_path(hand) {
                return Err(bad("a hand-written native is a path of names joined by ::, then !"));
            }
            out.push(Decl {
                name: name.to_string(),
                path: hand.to_string(),
                args: Vec::new(),
                answer: String::from("native"),
                fallible: false,
            });
            continue;
        }
        let open = rest.find('(').ok_or_else(|| bad("no ( after the function"))?;
        let close = rest.find(')').ok_or_else(|| bad("no ) closing the arguments"))?;
        let path = rest[..open].trim();
        if !is_path(path) {
            return Err(bad("the function is a path of names joined by ::"));
        }
        let args: Vec<String> = rest[open + 1..close]
            .split(',')
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect();
        for a in &args {
            if !arg_ok(a) {
                return Err(bad(&format!(
                    "no argument type {a}; the types are {}, handle<path>, nullable<path>, release<path> and \
                     list<item> of an item {}",
                    ARG_TYPES.join(" "),
                    LIST_ITEMS.join(" ")
                )));
            }
        }
        let after = rest[close + 1..].trim();
        let answer = after.strip_prefix("->").ok_or_else(|| bad("no -> before the answer's type"))?.trim();
        let (answer, fallible) = match answer.strip_suffix('?') {
            Some(a) => (a.trim(), true),
            None => (answer, false),
        };
        if !answer_ok(answer) {
            return Err(bad(&format!(
                "no answer type {answer}; the types are {}, handle<path> and optional<path>",
                ANSWER_TYPES.join(" ")
            )));
        }
        out.push(Decl {
            name: name.to_string(),
            path: path.to_string(),
            args,
            answer: answer.to_string(),
            fallible,
        });
    }
    Ok(out)
}

/// The Rust source of the natives and of the table `NATIVES`, from the declarations.
pub fn render(decls: &[Decl]) -> String {
    let mut s = String::new();
    s.push_str("// Generated by stz_bridgegen from seam.decl. Do not edit: change seam.decl.\n");
    for (i, d) in decls.iter().enumerate() {
        if d.answer == "native" {
            continue;
        }
        let reads: Vec<String> = d.args.iter().enumerate().map(|(k, t)| reader(t, k + 1)).collect();
        let call = format!("crate::{}({})", d.path, reads.join(", "));
        let value = if d.fallible { format!("{call}.map_err(|e| a.refuse(e))?") } else { call };
        let _ = writeln!(
            s,
            "\nunsafe extern \"C\" fn native_{i}(args: *const ::stz_seam::RppVal, argc: u32, out: *mut ::stz_seam::RppVal) -> ::std::ffi::c_int {{\n    \
             // SAFETY: args, argc and out are as Haro passes them to every native.\n    \
             unsafe {{\n        ::stz_seam::call(\"{name}\", args, argc, out, |a| {{\n            \
             a.expect({n})?;\n            let r = {value};\n            {answer}\n        }})\n    }}\n}}",
            name = d.name,
            n = d.args.len(),
            answer = answering(&d.answer),
        );
    }
    let _ = writeln!(s, "\n/// The names this library registers, in the order of seam.decl.");
    let _ = writeln!(s, "pub static NATIVES: [::stz_seam::Native; {}] = [", decls.len());
    for (i, d) in decls.iter().enumerate() {
        if d.answer == "native" {
            let _ = writeln!(s, "    ::stz_seam::Native {{ name: c\"{}\", f: crate::{} }},", d.name, d.path);
        } else {
            let _ = writeln!(s, "    ::stz_seam::Native {{ name: c\"{}\", f: native_{i} }},", d.name);
        }
    }
    s.push_str("];\n");
    s
}

/// What a group's build.rs calls: reads `decl` (relative to the crate) and writes `$OUT_DIR/bridge.rs`.
pub fn generate(decl: &str) {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let path = Path::new(&dir).join(decl);
    println!("cargo::rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let decls = parse(&text).unwrap_or_else(|e| panic!("{e}"));
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo")).join("bridge.rs");
    std::fs::write(&out, render(&decls)).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_line_and_refuses_bad_ones() {
        let d = parse("# x\n\nstzengine_a_f   m::f(i64, text) -> u64?\n").unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].args, vec!["i64", "text"]);
        assert!(d[0].fallible);
        assert!(parse("stzengine_a_f m::f(i65) -> i64").is_err());
        assert!(parse("stzengine_a_f m::f(i64) -> float").is_err());
        assert!(parse("stzengine_a_f m::f(i64) i64").is_err());
        assert!(parse("stzengine_a_f m::f() -> none\nSTZENGINE_A_F m::g() -> none").is_err());
    }

    #[test]
    fn registers_a_hand_written_native_as_it_is() {
        let d = parse("stzengine_a_v   m::variadic!\nstzengine_a_f m::f() -> none\n").unwrap();
        let s = render(&d);
        assert!(s.contains("f: crate::m::variadic }"));
        assert!(!s.contains("fn native_0("));
        assert!(s.contains("fn native_1("));
        assert!(parse("stzengine_a_v   m::bad path!").is_err());
    }

    #[test]
    fn writes_handles_releases_and_zero_answers() {
        let d = parse(
            "stzengine_h_c   h::create() -> handle<h::Hist>\n\
             stzengine_h_r   h::record(handle<h::Hist>, finite) -> zero\n\
             stzengine_h_d   h::destroy(release<h::Hist>) -> zero\n",
        )
        .unwrap();
        let s = render(&d);
        assert!(s.contains("::stz_seam::store(r, a)"));
        assert!(s.contains("a.handle::<crate::h::Hist>(1)?"));
        assert!(s.contains("a.finite(2)?"));
        assert!(s.contains("a.release::<crate::h::Hist>(1)?"));
        assert!(s.contains("Answer::Int(0)"));
        let d = parse("stzengine_r_n   r::new(bytes, u32) -> optional<r::Rx>\nstzengine_r_l   r::limit(nullable<r::Rx>, u16) -> none\n")
            .unwrap();
        let s = render(&d);
        assert!(s.contains("::stz_seam::store_optional(r, a)"));
        assert!(s.contains("a.nullable::<crate::r::Rx>(1)?"));
        assert!(s.contains("a.u16(2)?"));
        assert!(parse("stzengine_h_x h::f(handle<not a path>) -> i64").is_err());
        assert!(parse("stzengine_h_x h::f(i64) -> release<h::Hist>").is_err());
    }

    /// The engine's whole seam at once: 3,300 declarations, the standing count of PORT-MAP.md.
    #[test]
    fn renders_the_engines_size_in_well_under_a_second() {
        let mut text = String::new();
        for i in 0..3300 {
            text.push_str(&format!("stzengine_g_f{i}   g::f{i}(i64, text, f64) -> u64?\n"));
        }
        let t0 = std::time::Instant::now();
        let d = parse(&text).unwrap();
        let s = render(&d);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!("3,300 declarations parsed and rendered in {ms:.1} ms, {} bytes of Rust", s.len());
        assert_eq!(d.len(), 3300);
        assert!(ms < 1000.0);
    }

    #[test]
    fn reads_list_arguments_and_list_answers() {
        let d = parse(
            "stzengine_s_dot    s::dot(list<finite>, list<f64>) -> f64\n\
             stzengine_s_ids    s::ids(list<i64>, list<text>, list<bytes>) -> list\n\
             stzengine_s_rows   s::rows(list<any>, i64) -> list?\n",
        )
        .unwrap();
        assert_eq!(d[1].args, vec!["list<i64>", "list<text>", "list<bytes>"]);
        assert_eq!(d[2].answer, "list");
        let s = render(&d);
        assert!(s.contains("crate::s::dot(&a.list_finite(1)?, &a.list_f64(2)?)"));
        assert!(s.contains("crate::s::ids(&a.list_i64(1)?, &a.list_text(2)?, &a.list_bytes(3)?)"));
        assert!(s.contains("crate::s::rows(&a.list_any(1)?, a.i64(2)?).map_err(|e| a.refuse(e))?"));
        assert_eq!(s.matches("::stz_seam::list_answer(r, a)").count(), 2);
        // a list of an item no reader takes, a typed nesting, an empty item, a list answer with an item type
        for bad in [
            "stzengine_s_x s::f(list<u8>) -> i64",
            "stzengine_s_x s::f(list<list<f64>>) -> i64",
            "stzengine_s_x s::f(list<>) -> i64",
            "stzengine_s_x s::f(list) -> i64",
            "stzengine_s_x s::f(i64) -> list<f64>",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    /// The demonstration: demo.decl, rendered, is demo_bridge.rs byte for byte -- the file stz_seam's tests compile and
    /// call through a host of their own, so the list forms are shown generated, compiled and run.
    #[test]
    fn the_demonstration_bridge_is_what_the_generator_writes() {
        let d = parse(include_str!("demo.decl")).unwrap();
        let want = include_str!("demo_bridge.rs").replace("\r\n", "\n");
        assert_eq!(render(&d), want, "demo_bridge.rs is out of date: render demo.decl again");
    }

    #[test]
    fn renders_one_native_per_line_and_the_table() {
        let d = parse("stzengine_a_f m::f(i32) -> i64\nstzengine_a_g m::g() -> none\n").unwrap();
        let s = render(&d);
        assert!(s.contains("a.i32(1)?"));
        assert!(s.contains("a.expect(0)?"));
        assert!(s.contains("[::stz_seam::Native; 2]"));
    }
}
