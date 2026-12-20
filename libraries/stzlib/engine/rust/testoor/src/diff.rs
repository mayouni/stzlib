//! What a change touched, ported from `engine/src/testoor_diff.zig` at stzlib 9f08c4dec: a unified diff (`git diff`),
//! read into the ids of the graph's nodes its lines fall in (TESTOOR_PROTOCOL_3.md 6.7).
//!
//! THE GRAPH IS THE CODE AFTER THE CHANGE, so a diff is read on its new side. An added line names the definition it
//! stands in; a removed line, the definition the line before it stands in (0, the file's start, when nothing is before
//! it). A definition runs from its own line to the next definition of its file:
//!
//!   in a function or a method          that node
//!   in a class's own body (attributes) every method of the class and of the classes derived from it
//!   before any definition              the file's own statements, `<top>:FILE`, when the graph holds that node
//!   anywhere else                      no node: the record is NOT complete, and `why` names the file and the line
//!
//! A removed definition changes whatever still answers its name. A file changed that is a tour is selected for itself;
//! a file that is neither the unit's nor a tour is listed, and obliges nothing. A line that holds no code (a comment, a
//! blank, a line inside a /* comment) changes nothing and is counted `quiet`, read from the file's text after the change
//! when the request gives it.
//!
//! The one difference from the Zig column: the Zig keeps a hunk's line and its two counts in i64 and steps them without
//! a check, so a hunk header at the edge of i64 (a start of 9223372036854775807 with two added lines, or a count of
//! -9223372036854775808 followed by a context line) overflows and stops the host. They are kept in i128 here, where no
//! diff a request can hold reaches the edge, and the lines are placed as written.

use crate::graph::{same_id, DiffSummary, Fold, Graph};
use crate::harograph::{self, Scan};
use crate::text;

/// one file of a diff, as its headers and hunks say
#[derive(Default)]
pub struct FileChange {
    /// the path before the change, "" when the file is new
    pub old: Vec<u8>,
    /// the path after, "" when the file is deleted
    pub new: Vec<u8>,
    pub hunks: usize,
    /// added and removed lines, counted
    pub changed: usize,
    /// where each changed line lands on the new side: an added line on its own line, a removed one on the line before it
    pub at: Vec<Mark>,
    /// the definitions a removed line began, and the names an added line began
    pub removed: Vec<Removal>,
    pub added: Vec<Vec<u8>>,
}

/// a changed line: where it lands, whether it was removed, and whether its own text reads as a comment or a blank
#[derive(Clone, Copy)]
pub struct Mark {
    pub line: i128,
    pub removed: bool,
    pub comment: bool,
}

/// a definition a removed line began: its name, and the mark of that line
pub struct Removal {
    pub name: Vec<u8>,
    pub mark: usize,
}

/// a file's text after the change, by the path the diff names it with
pub struct Text<'a> {
    pub path: &'a [u8],
    pub text: &'a [u8],
}

/// a tour, by its file (as the record lists it) and its path, joined to its folder as `root` and `repo` are
pub struct Tour<'a> {
    pub file: &'a [u8],
    pub at: &'a [u8],
}

pub struct Mapping {
    /// the ids the change touched, each once, in the diff's order
    pub changed: Vec<Vec<u8>>,
    /// empty, or why the selection cannot rest on the graph: a line no node holds
    pub why: Vec<u8>,
    pub summary: DiffSummary,
}

fn trim_set<'s>(s: &'s [u8], set: &[u8]) -> &'s [u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && set.contains(&s[a]) {
        a += 1;
    }
    while b > a && set.contains(&s[b - 1]) {
        b -= 1;
    }
    &s[a..b]
}

fn trim_right_cr(s: &[u8]) -> &[u8] {
    let mut b = s.len();
    while b > 0 && s[b - 1] == b'\r' {
        b -= 1;
    }
    &s[..b]
}

/// does a line's own text read as a comment or a blank: nothing but spaces, or a `#` or `//` first
pub fn looks_comment(line: &[u8]) -> bool {
    let t = trim_set(line, b" \t\r");
    t.is_empty() || t[0] == b'#' || t.starts_with(b"//")
}

/// the name a line of code defines, when it begins `def`, `func` or `class`: `def Eval(pnX)` is `Eval`
pub fn defined_name(line: &[u8]) -> Option<&[u8]> {
    let mut s0 = 0;
    while s0 < line.len() && (line[s0] == b' ' || line[s0] == b'\t') {
        s0 += 1;
    }
    let t = &line[s0..];
    let mut j = 0;
    while j < t.len() && t[j].is_ascii_alphabetic() {
        j += 1;
    }
    let w = &t[..j];
    if !(w.eq_ignore_ascii_case(b"def") || w.eq_ignore_ascii_case(b"func") || w.eq_ignore_ascii_case(b"class")) {
        return None;
    }
    if j >= t.len() || (t[j] != b' ' && t[j] != b'\t') {
        return None;
    }
    while j < t.len() && (t[j] == b' ' || t[j] == b'\t') {
        j += 1;
    }
    let s = j;
    while j < t.len() && (t[j].is_ascii_alphanumeric() || matches!(t[j], b'_' | b'@' | b'$')) {
        j += 1;
    }
    if j > s { Some(&t[s..j]) } else { None }
}

/// a header's path: a timestamp after a tab cut, quotes taken off, `/dev/null` read as no file
fn header_path(raw: &[u8]) -> &[u8] {
    let mut p = trim_right_cr(raw);
    if let Some(k) = p.iter().position(|&c| c == b'\t') {
        p = &p[..k];
    }
    if p.len() >= 2 && p[0] == b'"' && p[p.len() - 1] == b'"' {
        p = &p[1..p.len() - 1];
    }
    if p == b"/dev/null" { b"" } else { p }
}

fn parse_i(s: &[u8]) -> i128 {
    text::zig_parse_i64(s).map_or(0, i128::from)
}

/// `-a,b` or `+c,d` of a hunk header: the start and the count, a count left out being 1
fn range(s: &[u8]) -> (i128, i128) {
    let body = &s[1..];
    match body.iter().position(|&c| c == b',') {
        Some(k) => (parse_i(&body[..k]), parse_i(&body[k + 1..])),
        None => (parse_i(body), 1),
    }
}

/// git's prefixes taken off when both sides carry them (`a/` before, `b/` after, a missing side counting as either)
fn drop_prefixes(fc: &mut FileChange) {
    let a_ok = fc.old.is_empty() || fc.old.starts_with(b"a/");
    let b_ok = fc.new.is_empty() || fc.new.starts_with(b"b/");
    if !(a_ok && b_ok) || (fc.old.is_empty() && fc.new.is_empty()) {
        return;
    }
    if !fc.old.is_empty() {
        fc.old.drain(..2);
    }
    if !fc.new.is_empty() {
        fc.new.drain(..2);
    }
}

fn last_index_of(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).rev().find(|&i| &hay[i..i + needle.len()] == needle)
}

fn prefixed(prefix: &[u8], p: &[u8]) -> Vec<u8> {
    let mut v = prefix.to_vec();
    v.extend_from_slice(p);
    v
}

/// A unified diff, read: each file with the new-side lines its changes land on. A hunk is read by its counts, so a
/// removed line that reads `--- x` is a line, never a header.
pub fn parse(text: &[u8]) -> Vec<FileChange> {
    let mut out: Vec<FileChange> = Vec::new();
    let mut pos: i128 = 0;
    let mut old_left: i128 = 0;
    let mut new_left: i128 = 0;
    let mut headed = false; // the current file has had its `+++` line
    for raw in text.split(|&c| c == b'\n') {
        let ln = trim_right_cr(raw);
        if old_left > 0 || new_left > 0 {
            if ln.is_empty() {
                // a context line whose single space an editor took off
                pos += 1;
                old_left -= 1;
                new_left -= 1;
                continue;
            }
            let Some(fc) = out.last_mut() else {
                old_left = 0;
                new_left = 0;
                continue;
            };
            match ln[0] {
                b' ' => {
                    pos += 1;
                    old_left -= 1;
                    new_left -= 1;
                }
                b'+' => {
                    pos += 1;
                    new_left -= 1;
                    fc.changed += 1;
                    fc.at.push(Mark { line: pos, removed: false, comment: false });
                    if let Some(n) = defined_name(&ln[1..]) {
                        fc.added.push(n.to_vec());
                    }
                }
                b'-' => {
                    old_left -= 1;
                    fc.changed += 1;
                    fc.at.push(Mark { line: pos, removed: true, comment: looks_comment(&ln[1..]) });
                    if let Some(n) = defined_name(&ln[1..]) {
                        let mark = fc.at.len() - 1;
                        fc.removed.push(Removal { name: n.to_vec(), mark });
                    }
                }
                b'\\' => {} // "\ No newline at end of file"
                _ => {
                    old_left = 0;
                    new_left = 0;
                }
            }
            continue;
        }
        if ln.starts_with(b"diff --git ") {
            let mut fc = FileChange::default();
            headed = false;
            // the paths, when no `---`/`+++` line follows (a rename, a mode change): `a/X b/Y`
            let rest = &ln[b"diff --git ".len()..];
            if let Some(k) = last_index_of(rest, b" b/") {
                fc.old = rest[..k].to_vec();
                fc.new = rest[k + 1..].to_vec();
            }
            out.push(fc);
        } else if ln.starts_with(b"--- ") {
            if out.is_empty() || headed {
                out.push(FileChange::default());
                headed = false;
            }
            if let Some(fc) = out.last_mut() {
                fc.old = header_path(&ln[4..]).to_vec();
            }
        } else if ln.starts_with(b"+++ ") {
            if out.is_empty() {
                out.push(FileChange::default());
            }
            if let Some(fc) = out.last_mut() {
                fc.new = header_path(&ln[4..]).to_vec();
            }
            headed = true;
        } else if ln.starts_with(b"rename from ") && !out.is_empty() {
            if let Some(fc) = out.last_mut() {
                fc.old = prefixed(b"a/", header_path(&ln[b"rename from ".len()..]));
            }
        } else if ln.starts_with(b"rename to ") && !out.is_empty() {
            if let Some(fc) = out.last_mut() {
                fc.new = prefixed(b"b/", header_path(&ln[b"rename to ".len()..]));
            }
        } else if ln.starts_with(b"@@ -") && !out.is_empty() {
            let mut it = ln[3..].split(|&c| c == b' ').filter(|t| !t.is_empty());
            let Some(o) = it.next() else { continue };
            let o = range(o);
            let Some(n) = it.next() else { continue };
            let n = range(n);
            old_left = o.1;
            new_left = n.1;
            // a hunk that adds no line names the line before the removal; one that does, its first line
            pos = if n.1 == 0 { n.0 } else { n.0 - 1 };
            if let Some(fc) = out.last_mut() {
                fc.hunks += 1;
            }
        }
    }
    for fc in &mut out {
        drop_prefixes(fc);
    }
    out
}

fn same_path(x: &[u8], y: &[u8]) -> bool {
    x.eq_ignore_ascii_case(y)
}

/// two names of the unit, compared as its graph compares them: without regard to ASCII capitals for a Haro unit, as
/// they are spelled for a unit in another language (testoor_diff.zig at stzlib cf63db163; TESTOOR_PROTOCOL_3.md 6.23)
fn same_name(fold: Fold, x: &[u8], y: &[u8]) -> bool {
    same_id(fold, x, y)
}

/// a path joined to its folder, as a key paths are compared by
fn key(base: &[u8], p: &[u8]) -> Vec<u8> {
    if base.is_empty() {
        return harograph::norm_path(p);
    }
    let mut j = base.to_vec();
    j.push(b'/');
    j.extend_from_slice(p);
    harograph::norm_path(&j)
}

/// what a file's text says of each of its lines: whether it holds code, and whether a string or a /* comment is still
/// open after it (index 0: before the first line)
struct Lines {
    code: Vec<bool>,
    in_string: Vec<bool>,
    in_block: Vec<bool>,
}

fn read_lines(text: &[u8]) -> Lines {
    let n = 1 + text.iter().filter(|&&c| c == b'\n').count();
    let mut l = Lines { code: vec![true; n + 1], in_string: vec![false; n + 1], in_block: vec![false; n + 1] };
    l.code[0] = false;
    let mut st = Scan::default();
    for (i, ln) in text.split(|&c| c == b'\n').enumerate() {
        l.code[i + 1] = harograph::holds_code(ln, &mut st);
        l.in_string[i + 1] = st.q != 0;
        l.in_block[i + 1] = st.block;
    }
    l
}

/// does a changed line change code? With no text, every line does
fn changes_code(ls: Option<&Lines>, m: Mark) -> bool {
    let Some(l) = ls else { return true };
    let Ok(k) = usize::try_from(m.line) else { return true };
    if k >= l.code.len() {
        return true;
    }
    if !m.removed {
        return k == 0 || l.code[k];
    }
    // removed: from inside a string it was the string's text; from inside a /* comment, comment; else its own text says
    if l.in_string[k] {
        return true;
    }
    if l.in_block[k] {
        return false;
    }
    !m.comment
}

fn put(fold: Fold, list: &mut Vec<Vec<u8>>, x: &[u8]) {
    if !list.iter().any(|y| same_name(fold, x, y)) {
        list.push(x.to_vec());
    }
}

fn add_why(why: &mut Vec<u8>, part: &[u8]) {
    if !why.is_empty() {
        why.extend_from_slice(b"; ");
    }
    why.extend_from_slice(part);
}

/// The ids a diff touched, over the graph it changed into. `root` is the folder the graph's paths start from, `repo` the
/// one the diff's start from; `tours` are the walkable tours; `texts` the files' texts after the change, where known.
pub fn map(g: &Graph, changes: &[FileChange], root: &[u8], repo: &[u8], tours: &[Tour], texts: &[Text]) -> Mapping {
    let mut changed: Vec<Vec<u8>> = Vec::new();
    let mut touched: Vec<Vec<u8>> = Vec::new();
    let mut outside: Vec<Vec<u8>> = Vec::new();
    let mut removed: Vec<Vec<u8>> = Vec::new();
    let mut why: Vec<u8> = Vec::new();
    let mut n_hunks = 0usize;
    let mut n_lines = 0usize;
    let mut n_quiet = 0usize;

    if g.files.is_empty() && !changes.is_empty() {
        why.extend_from_slice(b"the graph record names no files, so no line of the diff could be placed");
    }
    let file_keys: Vec<Vec<u8>> = g.files.iter().map(|f| key(root, f)).collect();

    for fc in changes {
        n_hunks += fc.hunks;
        n_lines += fc.changed;
        // the diff's name for the file, and its key
        let named: &[u8] = if fc.new.is_empty() { &fc.old } else { &fc.new };
        let k_path = key(repo, named);
        // the last text given for the file is the one read, as the Zig's loop leaves it
        let mut ls: Option<Lines> = None;
        if !fc.new.is_empty() {
            for t in texts {
                if same_path(t.path, &fc.new) {
                    ls = Some(read_lines(t.text));
                }
            }
        }
        n_quiet += fc.at.iter().filter(|&&m| !changes_code(ls.as_ref(), m)).count();

        // a definition gone: whatever still answers its name is what its callers now reach
        for r in &fc.removed {
            if !changes_code(ls.as_ref(), fc.at[r.mark]) {
                continue;
            }
            if fc.added.iter().any(|x| same_name(g.fold, x, &r.name)) {
                continue;
            }
            put(g.fold, &mut removed, &r.name);
            for n in &g.nodes {
                if same_name(g.fold, n.name, &r.name) {
                    put(g.fold, &mut changed, n.id);
                }
            }
        }

        let mut tour: Option<&[u8]> = None;
        for t in tours {
            if same_path(&harograph::norm_path(t.at), &k_path) {
                tour = Some(t.file);
            }
        }
        if let Some(t) = tour {
            if !fc.new.is_empty() {
                put(g.fold, &mut touched, t);
            }
            continue;
        }
        // the graph's own spelling of the file, which its nodes and classes carry
        let mut gfile: Option<&[u8]> = None;
        for (i, fk) in file_keys.iter().enumerate() {
            if same_path(fk, &k_path) {
                gfile = Some(g.files[i]);
            }
        }
        let Some(path) = gfile else {
            put(g.fold, &mut outside, named);
            continue;
        };
        if fc.new.is_empty() {
            let mut w = path.to_vec();
            w.extend_from_slice(b" is deleted and the graph still holds it: the graph is older than the change");
            add_why(&mut why, &w);
            continue;
        }

        let mut unplaced: Vec<i128> = Vec::new();
        for &mark in &fc.at {
            if !changes_code(ls.as_ref(), mark) {
                continue;
            }
            let line = mark.line;
            // the definition the line stands in: the last beginning at or before it
            let mut best_line: i128 = 0;
            let mut best_node: Option<usize> = None;
            let mut best_class: Option<usize> = None;
            for (k, n) in g.nodes.iter().enumerate() {
                let nl = i128::from(n.line);
                if nl <= 0 || nl > line || !same_path(n.file, path) {
                    continue;
                }
                if nl >= best_line {
                    best_line = nl;
                    best_node = Some(k);
                    best_class = None;
                }
            }
            for (k, c) in g.classes.iter().enumerate() {
                let cl = i128::from(c.line);
                if cl <= 0 || cl > line || !same_path(c.file, path) {
                    continue;
                }
                if cl > best_line || (cl == best_line && best_node.is_none()) {
                    best_line = cl;
                    best_class = Some(k);
                    best_node = None;
                }
            }
            if let Some(k) = best_node {
                put(g.fold, &mut changed, g.nodes[k].id);
                continue;
            }
            let mut reached = false;
            if let Some(k) = best_class {
                // the class and every class deriving from it, as far as they go; then their methods
                let mut family: Vec<&[u8]> = vec![g.classes[k].name];
                let mut at = 0;
                while at < family.len() {
                    for c in &g.classes {
                        if !same_name(g.fold, c.parent, family[at]) {
                            continue;
                        }
                        if !family.iter().any(|f| same_name(g.fold, f, c.name)) {
                            family.push(c.name);
                        }
                    }
                    at += 1;
                }
                for n in &g.nodes {
                    let Some(dot) = n.id.iter().position(|&c| c == b'.') else { continue };
                    for f in &family {
                        if same_name(g.fold, &n.id[..dot], f) {
                            put(g.fold, &mut changed, n.id);
                            reached = true;
                        }
                    }
                }
            } else {
                // before any definition: the file's own statements
                let top = prefixed(b"<top>:", path);
                if let Some(k) = g.index_of(&top) {
                    put(g.fold, &mut changed, g.nodes[k].id);
                    reached = true;
                }
            }
            if !reached && !unplaced.contains(&line) {
                unplaced.push(line);
            }
        }
        // one reason a file, however many of its lines no node holds
        if let Some(&first) = unplaced.iter().min() {
            let mut w = b"the change to ".to_vec();
            w.extend_from_slice(path);
            if unplaced.len() == 1 {
                w.extend_from_slice(b" at line ");
                w.extend_from_slice(first.to_string().as_bytes());
                w.extend_from_slice(b" is in no node of the graph");
            } else {
                w.extend_from_slice(b" at ");
                w.extend_from_slice(unplaced.len().to_string().as_bytes());
                w.extend_from_slice(b" lines is in no node of the graph, the first at line ");
                w.extend_from_slice(first.to_string().as_bytes());
            }
            add_why(&mut why, &w);
        }
    }
    Mapping {
        changed,
        why,
        summary: DiffSummary {
            files: changes.len(),
            hunks: n_hunks,
            lines: n_lines,
            quiet: n_quiet,
            touched,
            outside,
            removed,
        },
    }
}

/// the ids of `extra` that `into` does not hold under the graph's fold, appended in order (the API's join of the ids a
/// request names with the ids its diff touched)
pub fn join_changed(g: &Graph, into: &mut Vec<Vec<u8>>, extra: &[Vec<u8>]) {
    for c in extra {
        if !into.iter().any(|x| same_id(g.fold, x, c)) {
            into.push(c.clone());
        }
    }
}
