//! The validator group: one table of 64 named validation rules and one list of 128 violations for the process.
//! Ported from engine/src/validator.zig (stzlib 9f08c4dec) function for function, with the bridge's answers of
//! ring_bridge_validator.zig.
//!
//! The Zig file's `var` tables become one `static` `Mutex`, taken back when poisoned. Two differences, each recorded
//! in the group's report:
//!
//! * a rule's name and its message are kept whole. Zig keeps the first 64 bytes of a name, so a longer name is added
//!   but never found again (its stored length is 64, the asked one longer), and the first 256 bytes of a message;
//! * a negative kind is refused before anything is written. Zig casts `@min(kind, 6)` to u8, which stops the host
//!   for a negative kind (after the rule's name was written into the free slot).

use std::sync::{Mutex, MutexGuard};

const MAX_RULES: usize = 64;
const MAX_VIOLATIONS: usize = 128;

#[derive(Clone, Copy, PartialEq, Debug)]
enum RuleKind {
    Required,
    MinValue,
    MaxValue,
    MinLength,
    MaxLength,
    Pattern,
    Custom,
}

impl RuleKind {
    /// Zig's `@enumFromInt` on a kind already brought to 0..6 by `@min(kind, 6)`.
    fn from_u8(k: u8) -> RuleKind {
        match k {
            0 => RuleKind::Required,
            1 => RuleKind::MinValue,
            2 => RuleKind::MaxValue,
            3 => RuleKind::MinLength,
            4 => RuleKind::MaxLength,
            5 => RuleKind::Pattern,
            _ => RuleKind::Custom,
        }
    }
}

struct Rule {
    name: Vec<u8>,
    kind: RuleKind,
    threshold: i64,
    message: Vec<u8>,
    active: bool,
}

const EMPTY_RULE: Rule = Rule { name: Vec::new(), kind: RuleKind::Required, threshold: 0, message: Vec::new(), active: false };

struct Tables {
    rules: [Rule; MAX_RULES],
    rule_count: usize,
    /// Zig's `violations`: an active violation holds the rule index it was given (which Zig never reads back).
    violations: [Option<usize>; MAX_VIOLATIONS],
    violation_count: usize,
}

static TABLES: Mutex<Tables> = Mutex::new(Tables {
    rules: [EMPTY_RULE; MAX_RULES],
    rule_count: 0,
    violations: [None; MAX_VIOLATIONS],
    violation_count: 0,
});

fn tables() -> MutexGuard<'static, Tables> {
    // No step below panics while the tables are held; were one to, they are as far as they got, and are taken back
    // rather than refused for good.
    TABLES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A slot or a count, as the i32 Zig answers with `@intCast`: none passes 128.
fn small(i: usize) -> i32 {
    i32::try_from(i).expect("a slot or a count of a table is at most 128")
}

/// Zig's `if (rule_idx < 0 or rule_idx >= MAX_RULES) ...; const idx: usize = @intCast(rule_idx);`.
fn rule_index(rule_idx: i32) -> Option<usize> {
    usize::try_from(rule_idx).ok().filter(|&i| i < MAX_RULES)
}

fn find_by_name(t: &Tables, name: &[u8]) -> Option<usize> {
    (0..MAX_RULES).find(|&idx| t.rules[idx].active && t.rules[idx].name == name)
}

/// Adds a rule in the first free slot and answers the slot, or -1 when the table is full. A kind past 6 is custom (6);
/// a negative kind is refused.
pub fn add_rule(name: &[u8], kind: i32, threshold: i64, msg: &[u8]) -> Result<i32, String> {
    let mut t = tables();
    for idx in 0..MAX_RULES {
        if !t.rules[idx].active {
            let k = u8::try_from(kind.min(6)).map_err(|_| {
                format!(
                    "the kind {kind} is no rule kind: 0 required, 1 min value, 2 max value, 3 min length, \
                     4 max length, 5 pattern, 6 custom (a kind past 6 is custom)"
                )
            })?;
            let r = &mut t.rules[idx];
            r.name = name.to_vec();
            r.kind = RuleKind::from_u8(k);
            r.threshold = threshold;
            r.message = msg.to_vec();
            r.active = true;
            t.rule_count += 1;
            return Ok(small(idx));
        }
    }
    Ok(-1)
}

pub fn check_int(name: &[u8], value: i64) -> i32 {
    let t = tables();
    let Some(idx) = find_by_name(&t, name) else { return -1 };
    let r = &t.rules[idx];
    match r.kind {
        RuleKind::Required => 1,
        RuleKind::MinValue => i32::from(value >= r.threshold),
        RuleKind::MaxValue => i32::from(value <= r.threshold),
        _ => 1,
    }
}

pub fn check_len(name: &[u8], length: i64) -> i32 {
    let t = tables();
    let Some(idx) = find_by_name(&t, name) else { return -1 };
    let r = &t.rules[idx];
    match r.kind {
        RuleKind::MinLength => i32::from(length >= r.threshold),
        RuleKind::MaxLength => i32::from(length <= r.threshold),
        _ => 1,
    }
}

/// The message of the rule at slot `rule_idx`; empty for a slot outside the table or with no rule. The Zig bridge
/// answers the same through a 256-byte buffer.
pub fn message(rule_idx: i32) -> Vec<u8> {
    let t = tables();
    let Some(idx) = rule_index(rule_idx) else { return Vec::new() };
    if !t.rules[idx].active {
        return Vec::new();
    }
    t.rules[idx].message.clone()
}

pub fn rule_count() -> i32 {
    small(tables().rule_count)
}

/// Records a violation of the rule at slot `rule_idx` (any slot of the table, with a rule or not): 1, or 0 for a slot
/// outside the table or when the list is full.
pub fn add_violation(rule_idx: i32) -> i32 {
    let mut t = tables();
    let Some(idx) = rule_index(rule_idx) else { return 0 };
    for vi in 0..MAX_VIOLATIONS {
        if t.violations[vi].is_none() {
            t.violations[vi] = Some(idx);
            t.violation_count += 1;
            return 1;
        }
    }
    0
}

pub fn violation_count() -> i32 {
    small(tables().violation_count)
}

pub fn is_valid() -> i32 {
    i32::from(tables().violation_count == 0)
}

fn clear_violations_of(t: &mut Tables) {
    for v in t.violations.iter_mut() {
        *v = None;
    }
    t.violation_count = 0;
}

pub fn clear_violations() {
    clear_violations_of(&mut tables());
}

pub fn clear() {
    let mut t = tables();
    for r in t.rules.iter_mut() {
        r.active = false;
    }
    t.rule_count = 0;
    clear_violations_of(&mut t);
}

#[cfg(test)]
mod tests {
    use super::*;

    // The tables are the process's, so the Zig test blocks run as one test, in order.
    #[test]
    fn the_zig_test_blocks() {
        clear();
        add_rule(b"min_age", 1, 18, b"Must be 18+").unwrap();
        assert_eq!(check_int(b"min_age", 25), 1);
        assert_eq!(check_int(b"min_age", 15), 0);
        clear();

        add_rule(b"min_name", 3, 2, b"Too short").unwrap();
        assert_eq!(check_len(b"min_name", 5), 1);
        assert_eq!(check_len(b"min_name", 1), 0);
        clear();

        let r = add_rule(b"r1", 0, 0, b"required").unwrap();
        assert_eq!(is_valid(), 1);
        add_violation(r);
        assert_eq!(is_valid(), 0);
        assert_eq!(violation_count(), 1);
        clear_violations();
        assert_eq!(is_valid(), 1);
        clear();

        let r = add_rule(b"test", 2, 100, b"Max is 100").unwrap();
        assert_eq!(message(r), b"Max is 100");
        clear();

        assert!(add_rule(b"neg", -1, 0, b"m").is_err());
        assert_eq!(rule_count(), 0);
        assert_eq!(add_rule(b"seven", 7, 0, b"m"), Ok(0));
        assert_eq!(tables().rules[0].kind, RuleKind::Custom);
        clear();
    }
}
