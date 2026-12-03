//! Schema -> GBNF: the grammar half of the structured-output rung (NEURAL-SPLIT-01, part B).
//!
//! Ported from `engine/src/schema_gbnf.zig` at stzlib 9f08c4dec, function for function. stzOutputSchema declares a
//! structure one field at a time; this compiles the declaration into the GBNF grammar a sampler enforces (the machine
//! in grammar.rs), in the MEMO shape the prompt asks the model for ("name: value" lines). A grammar constrains SHAPE,
//! never VALUE, so every `:must` clause is dropped by the compiler -- and reported, by field and by operator, never
//! dropped in silence.
//!
//! The declaration is the process's one declaration (the Zig file's globals), behind a `Mutex`.
//!
//! The Zig refusals are kept, with their codes and sentences: more than 64 fields (F1), no field (F2), an unknown type
//! (F3), an enumeration with no choices (F4), a nested structure (F5), a grammar past 8,192 bytes (F6), a name of 0 or
//! more than 64 bytes (F7). Differences from the Zig column, each a text Zig cuts and this keeps whole: a field's
//! choices and its `:must` operators (Zig keeps their first 512 bytes, so a longer list loses its last choices, or cuts
//! one in half), the report of what is not enforced (1,024 bytes in Zig) and the refusal sentence (512).

use std::sync::{Mutex, MutexGuard, PoisonError};

const MAX_FIELDS: usize = 64;
const MAX_NAME: usize = 64;
const MAX_OUT: usize = 8192;

pub const T_STRING: i32 = 0;
pub const T_NUMBER: i32 = 1;
pub const T_BOOLEAN: i32 = 2;
pub const T_ONEOF: i32 = 3;
pub const T_LIST: i32 = 4;
pub const T_STRUCTURE: i32 = 5;

pub const RC_OK: i32 = 0;
pub const RC_FULL: i32 = -1;
pub const RC_NO_FIELDS: i32 = -2;
pub const RC_BAD_TYPE: i32 = -3;
pub const RC_NO_CHOICES: i32 = -4;
pub const RC_NESTED: i32 = -5;
pub const RC_OVERFLOW: i32 = -6;
pub const RC_BAD_NAME: i32 = -7;

struct Field {
    name: Vec<u8>,
    ftype: i32,
    required: bool,
    /// the element type of a list
    of: i32,
    /// comma-separated, for an enumeration
    choices: Vec<u8>,
    /// comma-separated operator names, for the report
    musts: Vec<u8>,
}

struct Schema {
    fields: Vec<Field>,
    out: Vec<u8>,
    diag: Vec<u8>,
    unenf: Vec<u8>,
}

static SCHEMA: Mutex<Schema> = Mutex::new(Schema { fields: Vec::new(), out: Vec::new(), diag: Vec::new(), unenf: Vec::new() });

fn schema() -> MutexGuard<'static, Schema> {
    SCHEMA.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A sentence holding a field's name, which is the caller's bytes.
fn with_name(before: &str, name: &[u8], after: &str) -> Vec<u8> {
    let mut d = before.as_bytes().to_vec();
    d.extend_from_slice(name);
    d.extend_from_slice(after.as_bytes());
    d
}

// ---- declaring the schema, one field at a time ------------------------------------------------------------------------------

/// stzenginegbnfbegin() -> nothing: a new, empty declaration
pub fn gbnf_begin() {
    let mut s = schema();
    s.fields.clear();
    s.out.clear();
    s.diag.clear();
    s.unenf.clear();
}

/// stzenginegbnffield(cName, nType, bRequired, nOf, cChoices, cMusts) -> 0, or a refusal code
pub fn gbnf_field(name: &[u8], ftype: i32, required: i32, of: i32, choices: &[u8], musts: &[u8]) -> i32 {
    let mut s = schema();
    if s.fields.len() >= MAX_FIELDS {
        s.diag = format!("GBNF-F1: more than {MAX_FIELDS} fields; the compiler holds {MAX_FIELDS}.").into_bytes();
        return RC_FULL;
    }
    if name.is_empty() || name.len() > MAX_NAME {
        s.diag = format!("GBNF-F7: a field name of {} bytes cannot be compiled (1..{MAX_NAME}).", name.len()).into_bytes();
        return RC_BAD_NAME;
    }
    if !(T_STRING..=T_STRUCTURE).contains(&ftype) {
        s.diag = format!("GBNF-F3: field type {ftype} is not a type this compiler knows.").into_bytes();
        return RC_BAD_TYPE;
    }
    // a nested structure is a legal DECLARATION this compiler does not emit: refused by name rather than flattened
    if ftype == T_STRUCTURE || (ftype == T_LIST && of == T_STRUCTURE) {
        s.diag = with_name(
            "GBNF-F5: field '",
            name,
            "' is a nested structure. This compiler emits FLAT memo grammars only, and refuses rather than emitting a \
             grammar that would accept what the schema rejects. Validate this schema with the Ring court instead, or \
             flatten it.",
        );
        return RC_NESTED;
    }
    if ftype == T_ONEOF && choices.is_empty() {
        s.diag = with_name(
            "GBNF-F4: field '",
            name,
            "' is a closed enumeration with no choices; there is nothing to alternate.",
        );
        return RC_NO_CHOICES;
    }
    s.fields.push(Field {
        name: name.to_vec(),
        ftype,
        required: required != 0,
        of,
        choices: choices.to_vec(),
        musts: musts.to_vec(),
    });
    RC_OK
}

// ---- emitting ----------------------------------------------------------------------------------------------------------------

/// A GBNF rule name takes [a-zA-Z0-9-]; anything else folds to '-'.
fn rule_name_into(w: &mut Vec<u8>, f: &Field) {
    for &ch in &f.name {
        w.push(if ch.is_ascii_alphanumeric() || ch == b'-' { ch } else { b'-' });
    }
}

/// A quoted terminal; a newline inside it is written as the two characters backslash-n, so the rule stays one line.
fn emit_literal(w: &mut Vec<u8>, s: &[u8]) {
    w.push(b'"');
    for &ch in s {
        match ch {
            b'"' | b'\\' => {
                w.push(b'\\');
                w.push(ch);
            }
            b'\n' => w.extend_from_slice(b"\\n"),
            b'\r' => w.extend_from_slice(b"\\r"),
            b'\t' => w.extend_from_slice(b"\\t"),
            _ => w.push(ch),
        }
    }
    w.push(b'"');
}

/// std.mem.trim(u8, s, " "): spaces only (not tabs or newlines).
fn trim_spaces(s: &[u8]) -> &[u8] {
    let start = s.iter().position(|&c| c != b' ').unwrap_or(s.len());
    let end = s.iter().rposition(|&c| c != b' ').map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}

/// The value production for one field.
fn emit_value(w: &mut Vec<u8>, f: &Field) {
    match f.ftype {
        T_NUMBER => w.extend_from_slice(b"number"),
        T_BOOLEAN => w.extend_from_slice(b"boolean"),
        T_ONEOF => {
            w.push(b'(');
            let mut first = true;
            for ch in f.choices.split(|&c| c == b',') {
                let t = trim_spaces(ch);
                if t.is_empty() {
                    continue;
                }
                if !first {
                    w.extend_from_slice(b" | ");
                }
                emit_literal(w, t);
                first = false;
            }
            w.push(b')');
        }
        _ => w.extend_from_slice(b"text"),
    }
}

/// stzenginegbnfcompile() -> 0, or a refusal code; the grammar is then stzenginegbnftext()
pub fn gbnf_compile() -> i32 {
    let mut s = schema();
    s.out.clear();
    s.unenf.clear();
    s.diag.clear();
    if s.fields.is_empty() {
        s.diag = b"GBNF-F2: no fields were declared; there is no grammar to emit.".to_vec();
        return RC_NO_FIELDS;
    }

    let mut w: Vec<u8> = Vec::new();
    // root
    w.extend_from_slice(b"root ::=");
    for f in &s.fields {
        w.push(b' ');
        rule_name_into(&mut w, f);
        w.extend_from_slice(b"-line");
        if !f.required {
            w.push(b'?');
        }
    }
    w.push(b'\n');
    // one rule per field
    for f in &s.fields {
        rule_name_into(&mut w, f);
        w.extend_from_slice(b"-line ::= ");
        let mut head = f.name.clone();
        if f.ftype == T_LIST {
            // "tags:\n" then one "  - value" line per element
            head.extend_from_slice(b":\n");
            emit_literal(&mut w, &head);
            w.extend_from_slice(b" (\"  - \" ");
            match f.of {
                T_NUMBER => w.extend_from_slice(b"number"),
                T_BOOLEAN => w.extend_from_slice(b"boolean"),
                _ => w.extend_from_slice(b"text"),
            }
            w.extend_from_slice(if f.required { b" \"\\n\")+\n" } else { b" \"\\n\")*\n" });
        } else {
            head.extend_from_slice(b": ");
            emit_literal(&mut w, &head);
            w.push(b' ');
            emit_value(&mut w, f);
            w.extend_from_slice(b" \"\\n\"\n");
        }
    }
    // the shared terminals
    w.extend_from_slice(b"text ::= [^\\n]+\n");
    w.extend_from_slice(b"number ::= \"-\"? [0-9]+ (\".\" [0-9]+)?\n");
    w.extend_from_slice(b"boolean ::= (\"yes\" | \"no\" | \"true\" | \"false\")\n");
    if w.len() > MAX_OUT {
        s.diag = format!("GBNF-F6: the emitted grammar exceeded {MAX_OUT} bytes.").into_bytes();
        return RC_OVERFLOW;
    }

    // and the report of what this grammar does NOT carry
    let mut u: Vec<u8> = Vec::new();
    for f in &s.fields {
        for m in f.musts.split(|&c| c == b',') {
            let t = trim_spaces(m);
            if t.is_empty() {
                continue;
            }
            u.extend_from_slice(&f.name);
            u.extend_from_slice(b": '");
            u.extend_from_slice(t);
            u.extend_from_slice(
                b"' is NOT enforced by the grammar (a grammar constrains shape, never value) -- the Ring court still checks it.\n",
            );
        }
    }
    s.out = w;
    s.unenf = u;
    RC_OK
}

/// stzenginegbnftext() -> the grammar the last compile emitted; empty when it emitted none
pub fn gbnf_text() -> Vec<u8> {
    schema().out.clone()
}

/// stzenginegbnflastrefusal() -> the sentence of the last refusal, whole
pub fn gbnf_last_refusal() -> Vec<u8> {
    schema().diag.clone()
}

/// stzenginegbnfunenforced() -> every constraint the emitted grammar does not carry, by field and by operator
pub fn gbnf_unenforced() -> Vec<u8> {
    schema().unenf.clone()
}

/// stzenginegbnfdecodingsupported() -> 1: the sampler of the generator enforces the grammar (part D carries it)
pub fn gbnf_decoding_supported() -> i32 {
    1
}

/// The claim and its limits, word for word as schema_gbnf.zig writes them.
pub const DECODING_STATUS: &str = concat!(
    "CONSTRAINED. A grammar installed with StzGenerateXT([:Grammar = ...]) ",
    "is enforced AT THE SAMPLER: every candidate token is judged against a ",
    "GBNF stack machine and a token whose bytes cannot continue the grammar ",
    "is never drawn -- unemittable, not caught afterwards. A token whose ",
    "bytes are a valid PREFIX and an invalid completion is refused too: the ",
    "whole piece must survive. End-of-generation is legal only where the ",
    "grammar is satisfied. ",
    "WHAT IT DOES NOT DO: it constrains SHAPE, never VALUE and never TRUTH. ",
    "No context-free rule says 'between 0 and 130', so every :must clause is ",
    "still checked by the Ring court in stzOutputSchema, and ",
    "UnenforcedByGrammar() lists them by name. A schema-valid lie is still a ",
    "lie. Nested structures, left recursion and non-ASCII character classes ",
    "are refused by name rather than approximated."
);

/// stzenginegbnfdecodingstatus() -> what the constrained decoding does, and what it does not
pub fn gbnf_decoding_status() -> String {
    String::from(DECODING_STATUS)
}

// ---- schema_gbnf.zig's test blocks, the same cases --------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grammar::Machine;

    // the declaration is the process's one: the tests that use it take turns
    static TURN: Mutex<()> = Mutex::new(());

    fn turn() -> MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // the declaration is the process's: the cases run in one test, one after another
    #[test]
    fn the_compiler_and_the_machine() {
        let _turn = turn();
        let text = || String::from_utf8(gbnf_text()).expect("ASCII here");
        gbnf_begin();
        assert_eq!(RC_OK, gbnf_field(b"city", T_STRING, 1, 0, b"", b""));
        assert_eq!(RC_OK, gbnf_field(b"founded", T_NUMBER, 1, 0, b"", b""));
        assert_eq!(RC_OK, gbnf_compile());
        assert!(text().contains("root ::= city-line founded-line"));
        assert!(text().contains("city-line ::= \"city: \" text"));
        gbnf_begin();
        gbnf_field(b"mood", T_ONEOF, 1, 0, b"positive,negative", b"");
        gbnf_compile();
        assert!(text().contains("(\"positive\" | \"negative\")"));
        gbnf_begin();
        gbnf_field(b"tags", T_LIST, 0, T_STRING, b"", b"");
        gbnf_compile();
        assert!(text().contains("(\"  - \" text \"\\n\")*"));
        gbnf_begin();
        assert_eq!(RC_NESTED, gbnf_field(b"author", T_STRUCTURE, 1, 0, b"", b""));
        assert!(String::from_utf8_lossy(&gbnf_last_refusal()).contains("accept what the schema rejects"));
        assert_eq!(RC_NO_CHOICES, gbnf_field(b"mood", T_ONEOF, 1, 0, b"", b""));
        gbnf_begin();
        assert_eq!(RC_NO_FIELDS, gbnf_compile());
        gbnf_begin();
        gbnf_field(b"age", T_NUMBER, 1, 0, b"", b"greaterequal,lessequal");
        gbnf_field(b"city", T_STRING, 1, 0, b"", b"");
        gbnf_compile();
        let u = String::from_utf8(gbnf_unenforced()).expect("ASCII here");
        assert!(u.contains("greaterequal") && u.contains("lessequal") && u.contains("never value") && !u.contains("city"));
        gbnf_begin();
        gbnf_field(b"first name", T_STRING, 1, 0, b"", b"");
        gbnf_compile();
        assert!(text().contains("first-name-line") && text().contains("\"first name: \""));

        // the two halves agree
        gbnf_begin();
        gbnf_field(b"city", T_STRING, 1, 0, b"", b"");
        gbnf_field(b"mood", T_ONEOF, 1, 0, b"positive,negative", b"");
        gbnf_field(b"founded", T_NUMBER, 1, 0, b"", b"greaterequal");
        gbnf_field(b"tags", T_LIST, 0, T_STRING, b"", b"");
        assert_eq!(RC_OK, gbnf_compile());
        let mut m = Machine::new();
        assert_eq!(crate::grammar::RC_OK, m.set(&gbnf_text()));
        assert!(m.can_accept_bytes(b"city: Paris\n"));
        assert!(!m.can_accept_bytes(b"town: Paris\n"));
        m.accept_bytes(b"city: Paris\nmood: ");
        assert!(!m.can_accept_bytes(b"delighted"));
        m.accept_bytes(b"positive\nfounded: ");
        assert!(!m.can_accept_bytes(b"<"));
        assert!(m.can_accept_bytes(b"52"));
    }

    // the edges neural_guard_b.haro asserts (scenes 1, 2 and 6), in the one test that owns the declaration
    #[test]
    fn the_compiler_at_its_edges() {
        let _turn = turn();
        let text = || String::from_utf8(gbnf_text()).expect("ASCII here");
        let refusal = || String::from_utf8(gbnf_last_refusal()).expect("ASCII here");
        gbnf_begin();
        let choices = b"a\"b,c\\d,x\ty,u\nv,p\rq";
        assert_eq!(RC_OK, gbnf_field(b"say\"it", T_ONEOF, 1, 0, choices, b""));
        assert_eq!(RC_OK, gbnf_compile());
        assert!(text().starts_with(
            "root ::= say-it-line\nsay-it-line ::= \"say\\\"it: \" (\"a\\\"b\" | \"c\\\\d\" | \"x\\ty\" | \"u\\nv\" | \"p\\rq\") \"\\n\"\n"
        ));
        gbnf_begin();
        gbnf_field(b"m", T_ONEOF, 1, 0, b" , ,", b"");
        gbnf_compile();
        assert!(text().contains("m-line ::= \"m: \" () \"\\n\""));
        gbnf_begin();
        for k in 1..=64 {
            assert_eq!(RC_OK, gbnf_field(format!("f{k}").as_bytes(), T_STRING, 1, 0, b"", b""));
        }
        assert_eq!(RC_FULL, gbnf_field(b"", T_STRING, 1, 0, b"", b""));
        assert_eq!(refusal(), "GBNF-F1: more than 64 fields; the compiler holds 64.");
        let name = |k: usize| format!("{}{k:02}", "n".repeat(45));
        for last_required in [1, 0] {
            gbnf_begin();
            for k in 1..=46 {
                gbnf_field(name(k).as_bytes(), T_STRING, 1, 0, b"", b"");
            }
            gbnf_field(name(47).as_bytes(), T_STRING, last_required, 0, b"", b"min");
            if last_required == 1 {
                assert_eq!(RC_OK, gbnf_compile());
                assert_eq!(8192, gbnf_text().len());
                assert_eq!(1, String::from_utf8(gbnf_unenforced()).expect("ASCII").lines().count());
            } else {
                assert_eq!(RC_OVERFLOW, gbnf_compile());
                assert_eq!(refusal(), "GBNF-F6: the emitted grammar exceeded 8192 bytes.");
                assert!(gbnf_text().is_empty() && gbnf_unenforced().is_empty());
            }
        }
        gbnf_begin();
        let musts = (1..=12).map(|k| format!("m{k:02}")).collect::<Vec<_>>().join(",");
        gbnf_field(b"age", T_NUMBER, 1, 0, b"", musts.as_bytes());
        gbnf_compile();
        assert_eq!(1428, gbnf_unenforced().len());
    }

    #[test]
    fn the_status_fits_the_bridge_buffer() {
        // ring_bridge_neural.zig copies it into 1,024 bytes
        assert_eq!(827, DECODING_STATUS.len());
    }
}
