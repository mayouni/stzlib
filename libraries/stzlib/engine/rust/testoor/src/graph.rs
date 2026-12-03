//! The graph store, ported from `engine/src/testoor_graph.zig` at stzlib 9f08c4dec (TESTOOR_PROTOCOL_2.md sections 2 to
//! 5): the parts unit T3 (impact) calls. A program hands Testoor its own graph; the core never reads source. This reads
//! the graph record, compares two ids under the graph's declared fold and never parses one, closes a change over its
//! callers (the REACH), widens it by the open nodes (protocol 3), and picks the tours that must be walked again.
//!
//! The Zig's index (an id's first node, and its edges in and out, in the edges' order) is kept as maps keyed by the id
//! under the fold, so every walk follows the same edges in the same order. What the verdict and the run read of a graph
//! (cappedBy, functionCount, functionsOnly, the node lines and the nodes record) comes with T4 and T5.

use crate::json::Value;
use crate::text::Buf;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fold {
    None,
    Ascii,
}

/// two ids are the same under the fold: exact bytes, or A to Z folded to a to z and nothing else
pub fn same_id(fold: Fold, x: &[u8], y: &[u8]) -> bool {
    match fold {
        Fold::None => x == y,
        Fold::Ascii => x.eq_ignore_ascii_case(y),
    }
}

pub struct Node<'a> {
    pub id: &'a [u8],
    /// the identifier a tour mentions the node by; the id when the record gives none
    pub name: &'a [u8],
    pub kind: &'a [u8],
    pub file: &'a [u8],
    pub line: i64,
    pub open: bool,
}

pub struct Edge<'a> {
    pub from: &'a [u8],
    pub to: &'a [u8],
}

/// a class of the unit, the class it derives from ("" for none) and the line it begins on
pub struct Class<'a> {
    pub name: &'a [u8],
    pub parent: &'a [u8],
    pub file: &'a [u8],
    pub line: i64,
}

pub struct Graph<'a> {
    pub subject: &'a [u8],
    pub fold: Fold,
    pub complete: bool,
    pub why: Vec<u8>,
    pub nodes: Vec<Node<'a>>,
    pub edges: Vec<Edge<'a>>,
    /// the unit's files and classes, when the record carries them: where a change to a file's lines lands
    pub files: Vec<&'a [u8]>,
    pub classes: Vec<Class<'a>>,
    node_of: HashMap<Vec<u8>, usize>,
    into: HashMap<Vec<u8>, Vec<usize>>,
    out_of: HashMap<Vec<u8>, Vec<usize>>,
}

const NONE: &[usize] = &[];

/// an id as the index keys it: under an ascii fold, lower-cased
fn fold_key(fold: Fold, id: &[u8]) -> Cow<'_, [u8]> {
    if fold == Fold::Ascii && id.iter().any(u8::is_ascii_uppercase) {
        Cow::Owned(id.to_ascii_lowercase())
    } else {
        Cow::Borrowed(id)
    }
}

impl<'a> Graph<'a> {
    /// an id as the index keys it: under an ascii fold, lower-cased
    pub fn key<'s>(&self, id: &'s [u8]) -> Cow<'s, [u8]> {
        fold_key(self.fold, id)
    }

    /// the index of the first node with that id under the graph's fold
    pub fn index_of(&self, id: &[u8]) -> Option<usize> {
        self.node_of.get(self.key(id).as_ref()).copied()
    }

    pub fn edges_into(&self, id: &[u8]) -> &[usize] {
        self.into.get(self.key(id).as_ref()).map_or(NONE, Vec::as_slice)
    }

    pub fn edges_out_of(&self, id: &[u8]) -> &[usize] {
        self.out_of.get(self.key(id).as_ref()).map_or(NONE, Vec::as_slice)
    }

    /// the graph's own spelling of an id, or the id when the graph does not hold it
    pub fn canon(&self, id: &[u8]) -> Vec<u8> {
        self.index_of(id).map_or_else(|| id.to_vec(), |i| self.nodes[i].id.to_vec())
    }

    fn build_index(&mut self) {
        let fold = self.fold;
        for (i, n) in self.nodes.iter().enumerate() {
            self.node_of.entry(fold_key(fold, n.id).into_owned()).or_insert(i);
        }
        for (i, e) in self.edges.iter().enumerate() {
            self.into.entry(fold_key(fold, e.to).into_owned()).or_default().push(i);
            self.out_of.entry(fold_key(fold, e.from).into_owned()).or_default().push(i);
        }
    }
}

fn text_of<'a>(v: Value<'a>, key: &[u8]) -> &'a [u8] {
    v.get(key).map_or(&b""[..], |x| x.str_())
}

/// A graph record, read. A key it does not know is ignored, a kind it does not know is kept as text. COMPLETENESS is
/// the load-bearing field: a record that says `complete:false`, or holds an `open` node, is not complete; when no
/// reason is given the first open node names one.
pub fn from_value(v: Value<'_>) -> Graph<'_> {
    let fold = match v.get(b"fold") {
        Some(x) if x.str_() == b"ascii" => Fold::Ascii,
        _ => Fold::None,
    };
    let mut complete = v.get(b"complete").is_none_or(|x| x.truthy());
    let mut why = text_of(v, b"why").to_vec();
    let mut nodes = Vec::new();
    let mut first_open: Option<(&[u8], i64)> = None;
    if let Some(nv) = v.get(b"nodes") {
        for n in nv.items() {
            let Some(idv) = n.get(b"id") else { continue };
            let id = idv.str_();
            let node = Node {
                id,
                name: n.get(b"name").map_or(id, |x| x.str_()),
                kind: text_of(n, b"kind"),
                file: text_of(n, b"file"),
                line: n.get(b"line").map_or(0, |x| x.int_()),
                open: n.get(b"open").is_some_and(|x| x.truthy()),
            };
            if node.open {
                complete = false;
                if first_open.is_none() {
                    first_open = Some((node.id, node.line));
                }
            }
            nodes.push(node);
        }
    }
    let mut edges = Vec::new();
    if let Some(ev) = v.get(b"edges") {
        for e in ev.items() {
            let Some(from) = e.get(b"from") else { continue };
            let Some(to) = e.get(b"to") else { continue };
            edges.push(Edge { from: from.str_(), to: to.str_() });
        }
    }
    let files = v.get(b"files").map_or_else(Vec::new, |fv| fv.items().into_iter().map(|f| f.str_()).collect());
    let mut classes = Vec::new();
    if let Some(cv) = v.get(b"classes") {
        for c in cv.items() {
            let Some(name) = c.get(b"name") else { continue };
            classes.push(Class {
                name: name.str_(),
                parent: text_of(c, b"parent"),
                file: text_of(c, b"file"),
                line: c.get(b"line").map_or(0, |x| x.int_()),
            });
        }
    }
    if !complete && why.is_empty() {
        why = match first_open {
            Some((id, line)) => {
                let mut w = b"node ".to_vec();
                w.extend_from_slice(id);
                w.extend_from_slice(b" dispatches by a name built at run time (line ");
                w.extend_from_slice(line.to_string().as_bytes());
                w.push(b')');
                w
            }
            None => b"the graph is not complete".to_vec(),
        };
    }
    let mut g = Graph {
        subject: text_of(v, b"subject"),
        fold,
        complete,
        why,
        nodes,
        edges,
        files,
        classes,
        node_of: HashMap::new(),
        into: HashMap::new(),
        out_of: HashMap::new(),
    };
    g.build_index();
    g
}

/// The reach of a change: the ids that change, then the callers of those, then the callers of those, in the order they
/// were found. An edge counts when its `to` is an id already reached.
pub fn reach(g: &Graph, changed: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut out: Vec<Vec<u8>> = Vec::new();
    for c in changed {
        if seen.insert(g.key(c).into_owned()) {
            out.push(c.clone());
        }
    }
    let mut at = 0;
    while at < out.len() {
        for &k in g.edges_into(&out[at]) {
            let from = g.edges[k].from;
            if seen.insert(g.key(from).into_owned()) {
                out.push(from.to_vec());
            }
        }
        at += 1;
    }
    out
}

/// the names a tour would mention the reached ids by: a node's `name`, else the id itself; under an `ascii` fold they
/// are lower-cased, which is how a name is compared, and each appears once
pub fn reach_names(g: &Graph, ids: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        let raw = g.index_of(id).map_or(id.as_slice(), |i| g.nodes[i].name);
        let nm = if g.fold == Fold::Ascii { raw.to_ascii_lowercase() } else { raw.to_vec() };
        if seen.insert(g.key(&nm).into_owned()) {
            out.push(nm);
        }
    }
    out
}

pub struct TourNames<'a> {
    pub file: &'a [u8],
    pub names: Vec<&'a [u8]>,
}

/// protocol 3 (V4): the reach as ids, WIDENED by every open node and its callers, and the nodes an open node caps
pub struct Widened {
    pub reach: Vec<Vec<u8>>,
    pub widened: Vec<Vec<u8>>,
    /// each capped node, and the open node that caps it
    pub capped: Vec<(Vec<u8>, Vec<u8>)>,
}

/// what a diff held, beside the ids it named in `changed`
pub struct DiffSummary {
    pub files: usize,
    pub hunks: usize,
    pub lines: usize,
    /// changed lines that hold no code (a comment, a blank): placed nowhere
    pub quiet: usize,
    pub touched: Vec<Vec<u8>>,
    pub outside: Vec<Vec<u8>>,
    pub removed: Vec<Vec<u8>>,
}

pub struct Impact<'a> {
    pub subject: &'a [u8],
    pub changed: Vec<Vec<u8>>,
    pub complete: bool,
    pub why: Vec<u8>,
    pub names: Vec<Vec<u8>>,
    pub selected: Vec<Vec<u8>>,
    pub skipped: Vec<Vec<u8>>,
    /// written only when the request asked for protocol 3
    pub v3: Option<Widened>,
    /// written only when the change was read from a diff
    pub diff: Option<DiffSummary>,
}

/// the first open node among a node and its callees, followed breadth first in the edges' order; None when none is
pub fn open_cause(g: &Graph, id: &[u8]) -> Option<Vec<u8>> {
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let first = g.canon(id);
    seen.insert(g.key(&first).into_owned());
    let mut queue = vec![first];
    let mut at = 0;
    while at < queue.len() {
        if let Some(i) = g.index_of(&queue[at]) {
            if g.nodes[i].open {
                return Some(g.nodes[i].id.to_vec());
            }
        }
        for &k in g.edges_out_of(&queue[at]) {
            let to = g.edges[k].to;
            if seen.insert(g.key(to).into_owned()) {
                queue.push(g.canon(to));
            }
        }
        at += 1;
    }
    None
}

fn add_callers(g: &Graph, seen: &mut HashSet<Vec<u8>>, out: &mut Vec<Vec<u8>>, from: usize) {
    let mut at = from;
    while at < out.len() {
        for &k in g.edges_into(&out[at]) {
            let caller = g.edges[k].from;
            if seen.insert(g.key(caller).into_owned()) {
                out.push(g.canon(caller));
            }
        }
        at += 1;
    }
}

/// The reach a FLOOR is judged over. An open node dispatches by a name built at run time, so it may call the changed
/// node through an edge no reader saw: every open node joins the reach, with its callers -- the graph widens, it never
/// guesses. Then each reached node an open node caps.
pub fn widened_reach(g: &Graph, changed: &[Vec<u8>]) -> Widened {
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut out: Vec<Vec<u8>> = Vec::new();
    for id in reach(g, changed) {
        let c = g.canon(&id);
        if seen.insert(g.key(&c).into_owned()) {
            out.push(c);
        }
    }
    let mut widened = Vec::new();
    for n in &g.nodes {
        if !n.open || !seen.insert(g.key(n.id).into_owned()) {
            continue;
        }
        widened.push(n.id.to_vec());
        out.push(n.id.to_vec());
        let from = out.len() - 1;
        add_callers(g, &mut seen, &mut out, from);
    }
    let mut capped = Vec::new();
    for id in &out {
        if let Some(by) = open_cause(g, id) {
            capped.push((id.clone(), by));
        }
    }
    Widened { reach: out, widened, capped }
}

/// a file's own statements: they run when the file is loaded, whoever loads it
pub fn is_top(n: &Node) -> bool {
    n.kind == b"top"
}

/// Which tours a change obliges you to walk again. A graph that is not complete selects EVERY tour and skips none. A
/// reach that holds a file's own statements (a node of kind `top`) selects every tour too: a tour of the unit loads the
/// unit, and loading a file runs its own statements, whatever names the tour mentions.
pub fn impact<'a>(g: &Graph<'a>, changed: Vec<Vec<u8>>, tours: &[TourNames]) -> Impact<'a> {
    let ids = reach(g, &changed);
    let names = reach_names(g, &ids);
    let loads = ids.iter().any(|id| g.index_of(id).is_some_and(|i| is_top(&g.nodes[i])));
    let mut selected = Vec::new();
    let mut skipped = Vec::new();
    for t in tours {
        let hit = !g.complete || loads || t.names.iter().any(|tn| names.iter().any(|rn| same_id(g.fold, tn, rn)));
        if hit {
            selected.push(t.file.to_vec());
        } else {
            skipped.push(t.file.to_vec());
        }
    }
    Impact {
        subject: g.subject,
        changed,
        complete: g.complete,
        why: g.why.clone(),
        names,
        selected,
        skipped,
        v3: None,
        diff: None,
    }
}

fn str_arr(b: &mut Buf, items: &[Vec<u8>]) {
    b.c(b'[');
    for (k, s) in items.iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.js(s);
    }
    b.c(b']');
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// the impact record (protocol 2 section 5), one JSON document
pub fn impact_json(b: &mut Buf, im: &Impact) {
    b.s(if im.v3.is_some() {
        b"{\"testoor\":\"logbook\",\"kind\":\"impact\",\"protocol\":3,\"subject\":"
    } else {
        b"{\"testoor\":\"logbook\",\"kind\":\"impact\",\"protocol\":2,\"subject\":"
    });
    b.js(im.subject);
    b.s(b",\"changed\":");
    str_arr(b, &im.changed);
    b.s(b",\"method\":");
    b.js(im.changed.first().map_or(&b""[..], Vec::as_slice));
    b.s(b",\"complete\":");
    b.s(if im.complete { b"true" } else { b"false" });
    b.s(b",\"why\":");
    b.js(&im.why);
    b.s(b",\"names\":");
    str_arr(b, &im.names);
    b.s(b",\"selected\":");
    str_arr(b, &im.selected);
    b.s(b",\"skipped\":");
    str_arr(b, &im.skipped);
    if let Some(w) = &im.v3 {
        b.s(b",\"reach\":");
        str_arr(b, &w.reach);
        b.s(b",\"widened\":");
        str_arr(b, &w.widened);
        b.s(b",\"capped\":[");
        for (k, (id, by)) in w.capped.iter().enumerate() {
            if k > 0 {
                b.c(b',');
            }
            b.s(b"{\"id\":");
            b.js(id);
            b.s(b",\"by\":");
            b.js(by);
            b.c(b'}');
        }
        b.c(b']');
    }
    if let Some(d) = &im.diff {
        b.s(b",\"diff\":{\"files\":");
        b.int(count(d.files));
        b.s(b",\"hunks\":");
        b.int(count(d.hunks));
        b.s(b",\"lines\":");
        b.int(count(d.lines));
        b.s(b",\"quiet\":");
        b.int(count(d.quiet));
        b.s(b",\"touched\":");
        str_arr(b, &d.touched);
        b.s(b",\"outside\":");
        str_arr(b, &d.outside);
        b.s(b",\"removed\":");
        str_arr(b, &d.removed);
        b.c(b'}');
    }
    b.c(b'}');
}

// ---- what a tour reported, and what it named (unit T4) -------------------------------------------------------------

/// a node a tour reported reaching, with how many times
pub struct Hit {
    pub id: Vec<u8>,
    pub hits: i64,
}

/// one row of a tour's nodes record
pub struct NodeEv {
    pub id: Vec<u8>,
    pub evidence: Vec<u8>,
    pub hits: i64,
}

const MAX_COUNT_DIGITS: usize = 15;

/// A `[testoor node ID]` or `[testoor node ID N]` line, or None when the line is not one or its count is malformed (a
/// malformed line is ignored and stays ordinary output). `t` is trimmed.
pub fn parse_node_line(t: &[u8]) -> Option<Hit> {
    const OPEN: &[u8] = b"[testoor node ";
    if !t.starts_with(OPEN) || t.len() < OPEN.len() + 1 || t.last() != Some(&b']') {
        return None;
    }
    let inner = crate::text::trim_sp(&t[OPEN.len()..t.len() - 1]);
    let mut it = inner.split(|&c| c == b' ').filter(|w| !w.is_empty());
    let id = it.next()?;
    let Some(count) = it.next() else { return Some(Hit { id: id.to_vec(), hits: 1 }) };
    if it.next().is_some() || count.len() > MAX_COUNT_DIGITS || !count.iter().all(u8::is_ascii_digit) {
        return None;
    }
    // at most 15 digits: below 10^15, an i64
    let n = count.iter().fold(0i64, |n, &ch| n * 10 + i64::from(ch - b'0'));
    Some(Hit { id: id.to_vec(), hits: n })
}

/// The nodes record of one tour. With a graph the rows follow the graph's order and spelling; without one, the ids as
/// the tour reported them, first seen first.
pub fn node_evidence(g: Option<&Graph>, reported: &[Hit], names: &[&[u8]]) -> Vec<NodeEv> {
    let mut out: Vec<NodeEv> = Vec::new();
    if let Some(gr) = g {
        for n in &gr.nodes {
            let hits = reported.iter().filter(|h| same_id(gr.fold, &h.id, n.id)).fold(0i64, |t, h| t.saturating_add(h.hits));
            if hits > 0 {
                out.push(NodeEv { id: n.id.to_vec(), evidence: b"observed".to_vec(), hits });
                continue;
            }
            if names.iter().any(|nm| same_id(gr.fold, nm, n.name)) {
                out.push(NodeEv { id: n.id.to_vec(), evidence: b"named".to_vec(), hits: 0 });
            }
        }
        return out;
    }
    for h in reported {
        if let Some(o) = out.iter_mut().find(|o| o.id == h.id) {
            o.hits = o.hits.saturating_add(h.hits);
            continue;
        }
        // a first report of zero hits proves nothing, but a later report may add to it
        out.push(NodeEv { id: h.id.clone(), evidence: b"observed".to_vec(), hits: h.hits });
    }
    // drop the ones that never got a hit
    out.retain(|o| o.hits > 0);
    out
}
