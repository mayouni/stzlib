//! The meta group: the named-param registry, the error catalog, the per-class alias tables, the method generation
//! rules and two toggles -- ported from `engine/src/meta.zig`, `named_params.zig`, `error_catalog.zig`,
//! `method_gen.zig` and `ring_bridge_meta.zig` at stzlib 9f08c4dec. Their data tables are `tables.rs`, generated from
//! those files byte for byte.
//!
//! The state, as meta.zig and the bridge keep it: ONE engine per process, made at its first use (the registry, the
//! catalog and the alias tables empty, param checks on, history off); `init` fills the registry with 768 keywords and
//! the catalog with 18 templates, and gives the bridge's rule set the 79 stzList rules; `shutdown` drops the engine and
//! the rule set, so the next use starts a fresh engine and no rules. Every lookup is exact, byte for byte (a class
//! "stzlist" is not "stzList").
//!
//! Differences from the Zig column, each in the batch report:
//! * the engine and the rule set are `Mutex`es, not file-level `var`s;
//! * format_error answers its text whole: the bridge formats into 1,024 bytes and answers "Unknown error code" when the
//!   text is longer, and reads at most 16 key and value pairs, ignoring the rest;
//! * every argument is checked by the seam: a number where a text is wanted, a missing argument, an extra argument, a
//!   key without its value, a fraction or a negative rule index are refused, where the bridge answers 0, "" or a fixed
//!   text, ignores the call or the rest of the pairs, cuts the fraction, and stops the host on a negative index.

use crate::tables::{ALL_KEYWORDS, STANDARD_ERRORS, STZLIST_RULES};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

/// How a generated method derives from its canonical one (meta.zig's GenKind).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Cs,
    FluentQ,
    Passive,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Cs => "cs",
            Kind::FluentQ => "fluent_q",
            Kind::Passive => "passive",
        }
    }
}

/// meta.zig's MetaEngine.
struct Engine {
    named_params: HashSet<Vec<u8>>,
    errors: HashMap<Vec<u8>, Vec<u8>>,
    aliases: HashMap<Vec<u8>, HashMap<Vec<u8>, Vec<u8>>>,
    param_check_enabled: bool,
    history_enabled: bool,
}

impl Engine {
    fn new() -> Engine {
        Engine {
            named_params: HashSet::new(),
            errors: HashMap::new(),
            aliases: HashMap::new(),
            param_check_enabled: true,
            history_enabled: false,
        }
    }
}

/// One rule of method_gen.zig's RuleSet.
struct Rule {
    class: &'static str,
    generated: &'static str,
    canonical: &'static str,
    kind: Kind,
}

/// meta.zig's `_engine`, made at its first use.
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
/// ring_bridge_meta.zig's `_rules`: none until init.
static RULES: Mutex<Option<Vec<Rule>>> = Mutex::new(None);

/// The engine, made when there is none. A panic while it was held leaves it as far as it got: taken back.
fn with_engine<R>(f: impl FnOnce(&mut Engine) -> R) -> R {
    let mut g = ENGINE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(g.get_or_insert_with(Engine::new))
}

fn rules() -> MutexGuard<'static, Option<Vec<Rule>>> {
    RULES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---- lifecycle -----------------------------------------------------------------------------------------------------

/// The registry and the catalog filled, and a new rule set of the stzList rules (a second init leaves the same).
pub fn init() {
    with_engine(|e| {
        for kw in ALL_KEYWORDS {
            e.named_params.insert(kw.as_bytes().to_vec());
        }
        for (code, template) in STANDARD_ERRORS {
            e.errors.insert(code.as_bytes().to_vec(), template.as_bytes().to_vec());
        }
    });
    let set: Vec<Rule> = STZLIST_RULES
        .iter()
        .map(|&(kind, generated, canonical)| Rule { class: "stzList", generated, canonical, kind })
        .collect();
    *rules() = Some(set);
}

pub fn shutdown() {
    *rules() = None;
    *ENGINE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

// ---- the named-param registry and the toggles ----------------------------------------------------------------------

pub fn is_named_param(keyword: &[u8]) -> i32 {
    with_engine(|e| i32::from(e.named_params.contains(keyword)))
}

pub fn param_check_enabled() -> i32 {
    with_engine(|e| i32::from(e.param_check_enabled))
}

/// On for any number but 0 (NaN included, as `val != 0` reads it).
pub fn set_param_check(val: f64) {
    with_engine(|e| e.param_check_enabled = val != 0.0);
}

pub fn history_enabled() -> i32 {
    with_engine(|e| i32::from(e.history_enabled))
}

pub fn set_history(val: f64) {
    with_engine(|e| e.history_enabled = val != 0.0);
}

// ---- the error catalog ---------------------------------------------------------------------------------------------

/// meta.zig's applyTemplate, into a growing text: each `${key}` replaced by the value of the first pair with that key,
/// or kept as it is when no pair has it; None when a `${` has no `}` after it. A value is copied, never read again.
fn apply_template(tmpl: &[u8], params: &[(&[u8], &[u8])]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(tmpl.len());
    let mut i = 0;
    while i < tmpl.len() {
        if i + 1 < tmpl.len() && tmpl[i] == b'$' && tmpl[i + 1] == b'{' {
            let start = i + 2;
            let end = start + tmpl[start..].iter().position(|&c| c == b'}')?;
            let key = &tmpl[start..end];
            match params.iter().find(|(k, _)| *k == key) {
                Some((_, value)) => out.extend_from_slice(value),
                None => out.extend_from_slice(&tmpl[i..=end]),
            }
            i = end + 1;
        } else {
            out.push(tmpl[i]);
            i += 1;
        }
    }
    Some(out)
}

/// The template of `code` with the pairs applied; "Unknown error code" for a code the catalog does not hold.
pub fn format_error(code: &[u8], params: &[(&[u8], &[u8])]) -> Vec<u8> {
    let formatted = with_engine(|e| e.errors.get(code).and_then(|t| apply_template(t, params)));
    formatted.unwrap_or_else(|| b"Unknown error code".to_vec())
}

// ---- the alias tables ----------------------------------------------------------------------------------------------

/// The alias goes into the class's table, made when there is none; an alias registered again takes the new canonical.
pub fn register_alias(class: &[u8], alias: &[u8], canonical: &[u8]) {
    with_engine(|e| {
        e.aliases.entry(class.to_vec()).or_default().insert(alias.to_vec(), canonical.to_vec());
    });
}

/// The canonical name, or "" when the class or the alias is unknown.
pub fn resolve_alias(class: &[u8], method: &[u8]) -> Vec<u8> {
    with_engine(|e| e.aliases.get(class).and_then(|t| t.get(method)).cloned().unwrap_or_default())
}

pub fn alias_count(class: &[u8]) -> usize {
    with_engine(|e| e.aliases.get(class).map_or(0, HashMap::len))
}

// ---- the method generation rules -----------------------------------------------------------------------------------

/// method_gen.zig's rulesForClass: from the class's first rule to its last (the rules of one class are kept together).
fn rules_for_class<'r>(set: &'r [Rule], class: &[u8]) -> &'r [Rule] {
    let first = set.iter().position(|r| r.class.as_bytes() == class);
    let last = set.iter().rposition(|r| r.class.as_bytes() == class);
    match (first, last) {
        (Some(a), Some(z)) => &set[a..=z],
        _ => &[],
    }
}

/// 0 before init, and for a class with no rules.
pub fn gen_rule_count(class: &[u8]) -> usize {
    rules().as_ref().map_or(0, |set| rules_for_class(set, class).len())
}

/// Rule `index` of the class, counted from 1, as "kind|generated|canonical"; "" before init and outside the rules.
pub fn gen_rule_get(class: &[u8], index: usize) -> Vec<u8> {
    let g = rules();
    let Some(set) = g.as_ref() else {
        return Vec::new();
    };
    let for_class = rules_for_class(set, class);
    match index.checked_sub(1).and_then(|i| for_class.get(i)) {
        Some(r) => format!("{}|{}|{}", r.kind.word(), r.generated, r.canonical).into_bytes(),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zig_files_tests() {
        let p: [(&[u8], &[u8]); 2] = [(b"param", b"pItem"), (b"expected", b"string")];
        assert_eq!(
            apply_template(b"Incorrect param type! ${param} must be a ${expected}.", &p).unwrap(),
            b"Incorrect param type! pItem must be a string."
        );
        let q: [(&[u8], &[u8]); 1] = [(b"param", b"x")];
        assert_eq!(apply_template(b"${param} is ${unknown}", &q).unwrap(), b"x is ${unknown}");
        assert_eq!(ALL_KEYWORDS.len(), 768);
        assert_eq!(STANDARD_ERRORS.len(), 18);
        for (i, kw) in ALL_KEYWORDS.iter().enumerate() {
            assert!(!kw.is_empty());
            assert!(!ALL_KEYWORDS[i + 1..].contains(kw));
        }
        for &(kind, generated, canonical) in &STZLIST_RULES {
            if kind == Kind::Cs {
                assert!(canonical.ends_with("CS") && !generated.ends_with("CS"));
            }
            if kind == Kind::FluentQ {
                assert!(generated.ends_with('Q'));
            }
        }
    }
}
