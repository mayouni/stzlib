//! `#-->` promises, ported from `engine/src/testoor_promises.zig` at stzlib 9f08c4dec (itself a port of the Ring
//! reference, stzTraveller.ring, from `_TravNorm` to `_TravPromiseAt`). Every rule was learned by watching a harness
//! accuse the library of things it had not done:
//!   - a SHORT promise must equal the whole line; a promise of five bytes or more may be contained
//!   - whitespace is removed around [ ] and , and ONLY there (`@@()` prints "[ 6, 28 ]")
//!   - TRUE and FALSE print as 1 and 0; `:Symbol` prints bare; a note in parentheses or after a second # is not part of
//!     the value
//!   - "#--> ERROR: ..." means the line RAISES, and what is searched for is the message
//!   - a list printed without `@@()` arrives one bare item per line
//! Indices are 1-based as the reference's are; 0 means "not found".
//!
//! `norm` and `canon` reach the Zig's fixed points in one pass each: the Zig replaces "  " by " ", and " [" by "[" (and
//! so on), until none is left, which costs a pass per space of the longest run. Every replacement removes spaces only,
//! so a run of spaces keeps its two neighbours: `norm` leaves each run one space, `canon` removes each run that has
//! `[`, `]` or `,` on either side. The same text, in time proportional to the line.

use crate::text::{self, find, right, starts_with, sub, trim_sp};

/// whitespace runs collapsed to one space, the ends trimmed (tabs and CRs count as space)
pub fn norm(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &c in s {
        let c = if c == b'\t' || c == b'\r' { b' ' } else { c };
        if c == b' ' && out.last() == Some(&b' ') {
            continue;
        }
        out.push(c);
    }
    trim_sp(&out).to_vec()
}

fn bracket(c: u8) -> bool {
    matches!(c, b'[' | b']' | b',')
}

/// whitespace around [ ] , removed, and only there
pub fn canon(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] != b' ' {
            out.push(s[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < s.len() && s[i] == b' ' {
            i += 1;
        }
        let before = start > 0 && bracket(s[start - 1]);
        let after = i < s.len() && bracket(s[i]);
        if !(before || after) {
            out.extend_from_slice(&s[start..i]);
        }
    }
    out
}

pub fn strip_quotes(s: &[u8]) -> &[u8] {
    let n = s.len();
    if n >= 2 && ((s[0] == b'"' && s[n - 1] == b'"') || (s[0] == b'\'' && s[n - 1] == b'\'')) {
        return &s[1..n - 1];
    }
    s
}

fn is_alpha(ch: u8) -> bool {
    ch.is_ascii_alphabetic()
}

fn is_word_char(ch: u8) -> bool {
    ch.is_ascii_alphanumeric() || ch == b'_'
}

fn len_i(s: &[u8]) -> i64 {
    i64::try_from(s.len()).unwrap_or(i64::MAX)
}

fn pos_i(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// "#--> ERROR: message", "ERRORS!" or "ERR:" -- THIS LINE RAISES
pub fn is_error_promise(raw: &[u8]) -> bool {
    let lt = trim_sp(raw).to_ascii_lowercase();
    let n = len_i(&lt);
    let mut c: &[u8] = if starts_with(&lt, b"error") {
        sub(&lt, 6, n - 5)
    } else if starts_with(&lt, b"err") {
        sub(&lt, 4, n - 3)
    } else {
        return false;
    };
    if starts_with(c, b"s") {
        c = sub(c, 2, len_i(c) - 1);
    }
    let c = trim_sp(c);
    starts_with(c, b":") || starts_with(c, b"!")
}

/// the message after the first : or !, quotes off
pub fn error_message(raw: &[u8]) -> Vec<u8> {
    let c = trim_sp(raw);
    let mut n = find(c, b":");
    let m = find(c, b"!");
    if n == 0 || (m > 0 && m < n) {
        n = m;
    }
    if n == 0 {
        return Vec::new();
    }
    let ni = pos_i(n);
    strip_quotes(&norm(sub(c, ni + 1, len_i(c) - ni))).to_vec()
}

fn last_index_of(s: &[u8], needle: &[u8]) -> usize {
    if needle.len() > s.len() {
        return 0;
    }
    (0..=s.len() - needle.len()).rev().find(|&i| &s[i..i + needle.len()] == needle).map_or(0, |i| i + 1)
}

fn is_symbol(s: &[u8]) -> bool {
    s.len() >= 2 && s[0] == b':' && is_alpha(s[1]) && s[2..].iter().all(|&c| is_word_char(c))
}

/// ":Name" inside a list, where the colon follows no word character, prints as "name"
fn lower_symbols(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let n = s.len();
    let mut k = 0;
    while k < n {
        let ch = s[k];
        if ch == b':' && k + 1 < n && is_alpha(s[k + 1]) && (k == 0 || !is_word_char(s[k - 1])) {
            let mut j = k + 1;
            while j < n && is_word_char(s[j]) {
                j += 1;
            }
            out.extend_from_slice(&s[k + 1..j].to_ascii_lowercase());
            k = j;
        } else {
            out.push(ch);
            k += 1;
        }
    }
    out
}

fn add_variant(seen: &mut Vec<Vec<u8>>, v: &[u8]) {
    let c = norm(v);
    if c.is_empty() || seen.contains(&c) {
        return;
    }
    seen.push(c);
}

/// every spelling the promised value could legitimately print as
pub fn variants(raw: &[u8]) -> Vec<Vec<u8>> {
    let mut seen: Vec<Vec<u8>> = Vec::new();
    add_variant(&mut seen, raw);
    let c = norm(raw);
    if right(&c, 1) == b")" {
        let open = last_index_of(&c, b" (");
        if open > 0 {
            add_variant(&mut seen, sub(&c, 1, pos_i(open) - 1));
        }
    }
    let h = find(&c, b" #");
    if h > 0 {
        add_variant(&mut seen, sub(&c, 1, pos_i(h) - 1));
    }
    let nb = seen.len();
    for k in 0..nb {
        let cb = seen[k].clone();
        let cq = strip_quotes(&cb);
        if cq != cb.as_slice() {
            add_variant(&mut seen, cq);
        }
        let cu = cb.to_ascii_uppercase();
        if cu == b"TRUE" {
            add_variant(&mut seen, b"1");
        }
        if cu == b"FALSE" {
            add_variant(&mut seen, b"0");
        }
        if is_symbol(&cb) {
            let rest = sub(&cb, 2, len_i(&cb) - 1);
            add_variant(&mut seen, rest);
            add_variant(&mut seen, &rest.to_ascii_lowercase());
        }
        if starts_with(&cb, b"[") && find(&cb, b":") > 0 {
            add_variant(&mut seen, &lower_symbols(&cb));
        }
    }
    seen
}

/// the items of "[a, b, c]", quotes off; empty when it is not a list text
fn list_items(inner: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    if !starts_with(inner, b"[") || inner.last() != Some(&b']') {
        return out;
    }
    let c = sub(inner, 2, len_i(inner) - 2);
    for part in c.split(|&ch| ch == b',') {
        let t = trim_sp(part);
        if !t.is_empty() {
            out.push(strip_quotes(t).to_vec());
        }
    }
    out
}

/// the output line (normalised, 1-based, from `from` on) where the promise is met, or 0
pub fn promise_at(raw: &[u8], norm_lines: &[Vec<u8>], from: usize) -> usize {
    let nl = norm_lines.len();
    if find(raw, b"\n") > 0 {
        return multiline(raw, norm_lines, from);
    }
    // the lines from `from` on, as the Zig's `while (k >= 1 and k <= nl)` visits them
    let range = || (from.max(1)..=nl).filter(move |_| from >= 1);
    if is_error_promise(raw) {
        let msg = error_message(raw);
        if msg.is_empty() {
            return 0;
        }
        return range().find(|&k| find(&norm_lines[k - 1], &msg) > 0).unwrap_or(0);
    }
    let cn = norm(raw);
    if cn == b"''" || cn == b"\"\"" {
        return range().find(|&k| norm_lines[k - 1].is_empty()).unwrap_or(0);
    }
    let acv = variants(raw);
    let canon_lines: Vec<Vec<u8>> = norm_lines.iter().map(|l| canon(l)).collect();
    for cand in &acv {
        let cc = canon(cand);
        let loose = cc.len() >= 5;
        for k in range() {
            let line = &norm_lines[k - 1];
            let cl = &canon_lines[k - 1];
            if cc == *cl || cand == line {
                return k;
            }
            if loose && (find(line, cand) > 0 || find(cl, &cc) > 0) {
                return k;
            }
        }
    }
    // a list printed without @@() arrives one bare item per line
    if starts_with(trim_sp(raw), b"[") && !acv.is_empty() {
        let items = list_items(&canon(&acv[0]));
        let ni = items.len();
        if ni > 0 {
            for k in range() {
                let mut seg: Vec<&[u8]> = Vec::new();
                let mut j = k;
                while j <= nl && seg.len() < ni {
                    if !norm_lines[j - 1].is_empty() {
                        seg.push(strip_quotes(&norm_lines[j - 1]));
                    }
                    j += 1;
                }
                if seg.len() < ni {
                    break;
                }
                if items.iter().zip(&seg).all(|(it, s)| it.as_slice() == *s) {
                    return j - 1;
                }
            }
        }
    }
    0
}

/// a promise of several lines: its first line is found as any promise is, then each following line must be the next
/// non-blank output line (canonical-equal, or contained when long enough). A value WRAPPED over several comment lines
/// but PRINTED on one is found first, by joining the block with spaces.
fn multiline(raw: &[u8], norm_lines: &[Vec<u8>], from: usize) -> usize {
    let nl = norm_lines.len();
    let want: Vec<&[u8]> = text::split_lines(raw).into_iter().filter(|l| !trim_sp(l).is_empty()).collect();
    let nw = want.len();
    if nw == 0 {
        return 0;
    }
    let joined = want.join(&b' ');
    let one = promise_at(&joined, norm_lines, from);
    if one > 0 {
        return one;
    }
    let first = promise_at(want[0], norm_lines, from);
    if first == 0 || nw == 1 {
        return first;
    }
    let mut at = first;
    for w in &want[1..] {
        at += 1;
        while at <= nl && norm_lines[at - 1].is_empty() {
            at += 1;
        }
        if at > nl {
            return 0;
        }
        let cc = canon(&norm(w));
        let cl = canon(&norm_lines[at - 1]);
        if cc == cl || (cc.len() >= 5 && find(&cl, &cc) > 0) {
            continue;
        }
        return 0;
    }
    at
}
