//! Reaxis, a reactive table of rules: a rule is a pattern and an action; an event fires every active rule whose
//! pattern it contains (a substring, compared byte for byte; an empty pattern is in every event).
//!
//! The twin of `engine/src/reaxis.zig` (stzlib 9f08c4dec), function for function. The table is the process's one
//! table, as the Zig file's `var rules` and `var rule_count` are: a `static` `Mutex` here, taken back when poisoned.
//! It holds 128 rules, and an add answers the rule's index, or -1 when it is full, as in Zig.
//!
//! Two differences, each a divergence from the Zig column:
//!
//! * a pattern and an action are kept WHOLE. The Zig rule keeps at most 128 bytes of each (`MAX_PATTERN`,
//!   `MAX_ACTION`), so a longer pattern fires on events that hold only its first 128 bytes, and `match_count` of the
//!   pattern as given answers 0;
//! * `emit` writes the fired actions into a text that grows. The Zig bridge hands `stz_rx_emit` a 16,384-byte stack
//!   buffer and no length, and 128 fired actions of 128 bytes write 16,512 bytes into it. The bridge answers only the
//!   count, as this one does.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The rules a table holds, as the Zig file sets it.
pub const MAX_RULES: usize = 128;

struct Rule {
    pattern: Vec<u8>,
    action: Vec<u8>,
}

struct Table {
    /// a slot is a rule when it is active (the Zig rule's `active`), nothing when it is not
    rules: [Option<Rule>; MAX_RULES],
    rule_count: usize,
}

static TABLE: Mutex<Table> = Mutex::new(Table { rules: [const { None }; MAX_RULES], rule_count: 0 });

fn table() -> MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn substring_match(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// `stz_rx_add_rule`: the index of the new rule, the first free slot, or -1 when the table is full.
pub fn add_rule(pattern: &[u8], action: &[u8]) -> i32 {
    let mut t = table();
    if t.rule_count >= MAX_RULES {
        return -1;
    }
    for i in 0..MAX_RULES {
        if t.rules[i].is_none() {
            t.rules[i] = Some(Rule { pattern: pattern.to_vec(), action: action.to_vec() });
            t.rule_count += 1;
            return i32::try_from(i).expect("an index is below 128");
        }
    }
    -1
}

/// `stz_rx_emit`: appends the action of every rule `event` fires to `out`, each followed by a line feed, in the
/// table's order, and answers how many fired.
pub fn emit_into(event: &[u8], out: &mut Vec<u8>) -> i32 {
    let t = table();
    let mut triggered: i32 = 0;
    for rule in t.rules.iter().flatten() {
        if substring_match(event, &rule.pattern) {
            out.extend_from_slice(&rule.action);
            out.push(b'\n');
            triggered += 1;
        }
    }
    triggered
}

/// `stzenginereaxisemit`: how many rules `event` fires. The bridge's buffer of actions is dropped, as the Zig bridge
/// drops its own.
pub fn emit(event: &[u8]) -> i32 {
    let mut actions: Vec<u8> = Vec::new();
    emit_into(event, &mut actions)
}

/// `stz_rx_rule_count`
pub fn rule_count() -> i32 {
    i32::try_from(table().rule_count).expect("a count is at most 128")
}

/// `stz_rx_match_count`: how many active rules have exactly this pattern.
pub fn match_count(pattern: &[u8]) -> i32 {
    let t = table();
    let mut count: i32 = 0;
    for rule in t.rules.iter().flatten() {
        if rule.pattern == pattern {
            count += 1;
        }
    }
    count
}

/// `stz_rx_remove_rule`: an index outside the table, or of an empty slot, removes nothing.
pub fn remove_rule(idx: i32) {
    let Ok(i) = usize::try_from(idx) else {
        return;
    };
    if i >= MAX_RULES {
        return;
    }
    let mut t = table();
    if t.rules[i].take().is_some() {
        t.rule_count -= 1;
    }
}

/// `stz_rx_clear`
pub fn clear() {
    let mut t = table();
    for slot in t.rules.iter_mut() {
        *slot = None;
    }
    t.rule_count = 0;
}

// ---- the test blocks of reaxis.zig, the same values, in one test (the table is the process's) --------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_blocks_and_whole_patterns() {
        // add rule and count
        clear();
        assert!(add_rule(b"error", b"alert") >= 0);
        assert_eq!(1, rule_count());
        clear();
        // emit triggers matching rules
        add_rule(b"error", b"alert");
        add_rule(b"warn", b"log");
        let mut buf = Vec::new();
        assert_eq!(1, emit_into(b"system error occurred", &mut buf));
        assert_eq!(b"alert\n".to_vec(), buf);
        clear();
        // emit with no match
        add_rule(b"error", b"alert");
        assert_eq!(0, emit(b"all good"));
        clear();
        // match count
        add_rule(b"error", b"a1");
        add_rule(b"error", b"a2");
        add_rule(b"warn", b"a3");
        assert_eq!(2, match_count(b"error"));
        clear();
        // remove rule
        let idx = add_rule(b"test", b"action");
        remove_rule(idx);
        assert_eq!(0, rule_count());
        clear();
        // a pattern past 128 bytes is kept whole
        let mut long = vec![b'x'; 128];
        long.extend_from_slice(b"TAIL");
        add_rule(&long, b"a");
        assert_eq!(0, emit(&long[..128]));
        assert_eq!(1, emit(&long));
        assert_eq!(1, match_count(&long));
        clear();
    }
}
