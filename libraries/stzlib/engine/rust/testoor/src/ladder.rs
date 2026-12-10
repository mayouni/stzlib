//! THE EVIDENCE LADDER, step V1, ported from `engine/src/testoor_ladder.zig` at stzlib 9f08c4dec. For each node, the
//! highest grade of evidence the run holds, and the tours that gave it:
//!
//!   0 named        the graph holds the node (counted, never listed: owned minus the listed rows)
//!   1 observed     a tour reached it (`[testoor node ID]`, hits above zero)
//!   2 exemplified  a tour that EXEMPLIFIES reached it: it kept a claim and did not fail
//!   3 generalised  a property HELD over generated inputs, in a tour that did not fail, about the node
//!   4 exhausted    the same, over every value of a finite domain
//!
//! A property raises the nodes its line names that the same tour observed, or, naming none, every node that tour
//! observed: it cannot raise a node no tour reached.

use crate::text::Buf;
use crate::verdict::Tour;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    Named,
    Observed,
    Exemplified,
    Generalised,
    Exhausted,
}

impl Grade {
    pub fn name(self) -> &'static [u8] {
        match self {
            Grade::Named => b"named",
            Grade::Observed => b"observed",
            Grade::Exemplified => b"exemplified",
            Grade::Generalised => b"generalised",
            Grade::Exhausted => b"exhausted",
        }
    }

    /// the grade's place on the ladder, 0 to 4
    pub fn rank(self) -> u8 {
        match self {
            Grade::Named => 0,
            Grade::Observed => 1,
            Grade::Exemplified => 2,
            Grade::Generalised => 3,
            Grade::Exhausted => 4,
        }
    }
}

pub struct Row {
    pub id: Vec<u8>,
    pub grade: Grade,
    /// the tours that gave the node its grade, in run order, each once
    pub tours: Vec<Vec<u8>>,
    /// grades 3 and 4: the properties that gave it, in run order, each once
    pub properties: Vec<Vec<u8>>,
}

pub struct Ladder {
    pub rows: Vec<Row>,
    pub observed: i64,
    pub exemplified: i64,
    pub generalised: i64,
    pub exhausted: i64,
    /// any tour of the run printed a property: the counts of grades 3 and 4 are then written, zeros included
    pub with_properties: bool,
}

/// a tour that did not fail: no claim diverged or unreached, not flaky, finished
pub fn holds_up(t: &Tour) -> bool {
    let r = &t.run;
    !t.flaky && r.diverged <= 0 && r.unreached <= 0 && (r.end == b"finished" || r.end == b"finished-timed")
}

/// a tour that kept a claim and did not fail
pub fn exemplifies(t: &Tour) -> bool {
    holds_up(t) && t.run.kept >= 1
}

fn add_once(list: &mut Vec<Vec<u8>>, x: &[u8]) {
    if !list.iter().any(|f| f.as_slice() == x) {
        list.push(x.to_vec());
    }
}

fn property_about(nodes: &Option<Vec<Vec<u8>>>, id: &[u8]) -> bool {
    match nodes {
        None => true,
        Some(ns) => ns.iter().any(|n| n.as_slice() == id),
    }
}

/// Rows in the order the run first OBSERVED each node (tours in run order, each tour's nodes in its own order). Ids are
/// compared exactly.
pub fn build(tours: &[Tour]) -> Ladder {
    let mut rows: Vec<Row> = Vec::new();
    let mut index: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut with_props = false;
    for t in tours {
        if !t.properties.is_empty() {
            with_props = true;
        }
        let ex = exemplifies(t);
        let up = holds_up(t);
        for n in &t.nodes {
            if n.evidence != b"observed" || n.hits <= 0 {
                continue;
            }
            // the grade THIS tour gives the node, and the properties that gave it
            let mut g = if ex { Grade::Exemplified } else { Grade::Observed };
            let mut by: Vec<Vec<u8>> = Vec::new();
            if up {
                for pr in &t.properties {
                    if !pr.held || !property_about(&pr.nodes, &n.id) {
                        continue;
                    }
                    let pg = if pr.exhaustive { Grade::Exhausted } else { Grade::Generalised };
                    if pg > g {
                        g = pg;
                        by.clear();
                    }
                    if pg == g {
                        add_once(&mut by, &pr.id);
                    }
                }
            }
            let at = *index.entry(n.id.clone()).or_insert_with(|| {
                rows.push(Row { id: n.id.clone(), grade: g, tours: Vec::new(), properties: Vec::new() });
                rows.len() - 1
            });
            let row = &mut rows[at];
            if g > row.grade {
                row.grade = g;
                row.tours.clear();
                row.properties.clear();
            }
            if g == row.grade {
                add_once(&mut row.tours, &t.file);
                for id in &by {
                    add_once(&mut row.properties, id);
                }
            }
        }
    }
    let mut l = Ladder { rows, observed: 0, exemplified: 0, generalised: 0, exhausted: 0, with_properties: with_props };
    for r in &l.rows {
        match r.grade {
            Grade::Observed => l.observed += 1,
            Grade::Exemplified => l.exemplified += 1,
            Grade::Generalised => l.generalised += 1,
            Grade::Exhausted => l.exhausted += 1,
            Grade::Named => {}
        }
    }
    l
}

/// grade 0: the owned nodes no tour reached; never below zero, whatever `owned` the runner was told
pub fn named_count(l: &Ladder, owned: i64) -> i64 {
    let listed = i64::try_from(l.rows.len()).unwrap_or(i64::MAX);
    if owned > listed { owned - listed } else { 0 }
}

/// `"ladder":{...}` without its key. `owned` is the graph's size when the run had a graph, else None, and then `owned`
/// and `named` are absent: grade 0 cannot be counted without a graph.
pub fn write_json(b: &mut Buf, l: &Ladder, owned: Option<i64>) {
    b.c(b'{');
    if let Some(w) = owned {
        b.s(b"\"owned\":");
        b.int(w);
        b.s(b",\"named\":");
        b.int(named_count(l, w));
        b.c(b',');
    }
    b.s(b"\"observed\":");
    b.int(l.observed);
    b.s(b",\"exemplified\":");
    b.int(l.exemplified);
    if l.with_properties {
        b.s(b",\"generalised\":");
        b.int(l.generalised);
        b.s(b",\"exhausted\":");
        b.int(l.exhausted);
    }
    b.s(b",\"nodes\":[");
    for (k, r) in l.rows.iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.s(b"{\"id\":");
        b.js(&r.id);
        b.s(b",\"grade\":");
        b.js(r.grade.name());
        b.s(b",\"tours\":[");
        for (j, f) in r.tours.iter().enumerate() {
            if j > 0 {
                b.c(b',');
            }
            b.js(f);
        }
        b.c(b']');
        if r.grade > Grade::Exemplified {
            b.s(b",\"properties\":[");
            for (j, id) in r.properties.iter().enumerate() {
                if j > 0 {
                    b.c(b',');
                }
                b.js(id);
            }
            b.c(b']');
        }
        b.c(b'}');
    }
    b.s(b"]}");
}

/// the summary line, without its leading newline and indent
pub fn write_prose(b: &mut Buf, l: &Ladder, owned: Option<i64>) {
    b.s(b"ladder: ");
    if l.with_properties {
        b.int(l.exhausted);
        b.s(b" exhausted, ");
        b.int(l.generalised);
        b.s(b" generalised, ");
    }
    b.int(l.exemplified);
    b.s(b" exemplified, ");
    b.int(l.observed);
    b.s(b" observed");
    match owned {
        Some(w) => {
            b.s(b", ");
            b.int(named_count(l, w));
            b.s(b" named, of ");
            b.int(w);
            b.s(b" owned");
        }
        None => b.s(b"; no graph, so named nodes are not counted"),
    }
}
