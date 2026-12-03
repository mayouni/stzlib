//! The route join, ported from `engine/src/testoor_routes.zig` at stzlib 9f08c4dec: which routes the plans own, which
//! tours walk, which owned route no tour walks, which walk names a route no plan owns, and the findings the join
//! raises after the court's own. Owned and walked are two figures, never summed, and no percentage is printed. Ids
//! compare as exact bytes.

use crate::text::Buf;

/// a plan item: [id, status, line, label]
pub struct Item {
    pub id: Vec<u8>,
    pub status: Vec<u8>,
    pub line: i64,
    pub label: Vec<u8>,
}

/// a route a tour declares: [id, file, stop, line]
pub struct Walk {
    pub id: Vec<u8>,
    pub file: Vec<u8>,
    pub stop: Vec<u8>,
    pub line: i64,
}

/// a public method no tour names: [class, line, method, file]
pub struct Untouched {
    pub class: Vec<u8>,
    pub line: i64,
    pub method: Vec<u8>,
    pub file: Vec<u8>,
}

#[derive(Clone)]
pub struct Finding {
    pub rule: Vec<u8>,
    pub severity: Vec<u8>,
    pub where_: Vec<u8>,
    pub message: Vec<u8>,
}

#[derive(Default)]
pub struct Map {
    pub items: Vec<Item>,
    pub walks: Vec<Walk>,
    pub untouched: Vec<Untouched>,
    /// the court's findings, written before the join's own
    pub court: Vec<Finding>,
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn at(label: &[u8], line: i64) -> Vec<u8> {
    cat(&[label, b":", line.to_string().as_bytes()])
}

/// the distinct ids the plans own, in the order they were first met
pub fn owned(m: &Map) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = Vec::new();
    for it in &m.items {
        if !out.contains(&it.id.as_slice()) {
            out.push(&it.id);
        }
    }
    out
}

pub fn is_walked(m: &Map, id: &[u8]) -> bool {
    m.walks.iter().any(|w| w.id.as_slice() == id)
}

/// how many owned routes have at least one tour
pub fn walked_count(m: &Map) -> usize {
    owned(m).iter().filter(|id| is_walked(m, id)).count()
}

/// every owned route no tour walks, as the first plan row that defines it, in plan order
pub fn unwalked(m: &Map) -> Vec<&Item> {
    let mut out = Vec::new();
    let mut seen: Vec<&[u8]> = Vec::new();
    for it in &m.items {
        if seen.contains(&it.id.as_slice()) {
            continue;
        }
        seen.push(&it.id);
        if !is_walked(m, &it.id) {
            out.push(it);
        }
    }
    out
}

/// every walk that names a route no plan defines
pub fn unknown_walks(m: &Map) -> Vec<&Walk> {
    let own = owned(m);
    m.walks.iter().filter(|w| !own.contains(&w.id.as_slice())).collect()
}

/// the court's findings, then route_without_tour for each unwalked route (a warning when the plan reads it closed,
/// info otherwise), then method_without_tour for each untouched method
pub fn findings(m: &Map) -> Vec<Finding> {
    let mut out: Vec<Finding> = m.court.clone();
    for u in unwalked(m) {
        let closed = u.status.as_slice() == b"closed";
        let why: Vec<u8> = if closed {
            b"the plan reads it closed, and no tour walks it: something is claimed done that nothing walks".to_vec()
        } else {
            cat(&[b"the plan reads it ", &u.status, b", which is expected: nobody has promised it yet"])
        };
        out.push(Finding {
            rule: b"route_without_tour".to_vec(),
            severity: if closed { b"warning".to_vec() } else { b"info".to_vec() },
            where_: at(&u.label, u.line),
            message: cat(&[b"route ", &u.id, b" has no tour -- ", &why]),
        });
    }
    for u in &m.untouched {
        out.push(Finding {
            rule: b"method_without_tour".to_vec(),
            severity: b"info".to_vec(),
            where_: at(&u.file, u.line),
            message: cat(&[
                b"method ",
                &u.method,
                b" is named by no tour in scope (a static name join, not execution coverage)",
            ]),
        });
    }
    out
}

fn count(n: usize) -> Vec<u8> {
    n.to_string().into_bytes()
}

/// the routes report as text: the counts, then each unwalked route, unknown walk and untouched method
pub fn prose(b: &mut Buf, m: &Map) {
    let un = unwalked(m);
    b.s(b"routes owned ");
    b.s(&count(owned(m).len()));
    b.s(b", walked ");
    b.s(&count(walked_count(m)));
    b.s(b", unwalked ");
    b.s(&count(un.len()));
    b.s(b"  (counts, never summed, never a percentage)\n");
    for u in &un {
        b.s(b"  UNWALKED  ");
        b.s(&u.id);
        b.s(b"  (");
        b.s(&u.status);
        b.s(b")  ");
        b.s(&u.label);
        b.c(b':');
        b.int(u.line);
        b.c(b'\n');
    }
    for w in unknown_walks(m) {
        b.s(b"  UNKNOWN   ");
        b.s(&w.id);
        b.s(b"  declared in ");
        b.s(&w.file);
        b.c(b'\n');
    }
    if !m.untouched.is_empty() {
        b.s(b"untouched methods (a static name join, not execution coverage): ");
        b.s(&count(m.untouched.len()));
        b.c(b'\n');
        for u in &m.untouched {
            b.s(b"  ");
            b.s(&u.class);
            b.c(b'.');
            b.s(&u.method);
            b.s(b"  line ");
            b.int(u.line);
            b.c(b'\n');
        }
    }
}

/// the routes report as JSON: the counts, the unwalked and unknown routes, untouched methods and findings
pub fn json(b: &mut Buf, m: &Map) {
    b.s(b"{\"testoor\":\"logbook\",\"kind\":\"routes\",\"owned\":");
    b.s(&count(owned(m).len()));
    b.s(b",\"walked\":");
    b.s(&count(walked_count(m)));
    b.s(b",\"unwalked\":[");
    for (k, u) in unwalked(m).iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.s(b"{\"route\":");
        b.js(&u.id);
        b.s(b",\"status\":");
        b.js(&u.status);
        b.s(b",\"where\":");
        b.js(&at(&u.label, u.line));
        b.c(b'}');
    }
    b.s(b"],\"unknown\":[");
    for (k, w) in unknown_walks(m).iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.s(b"{\"route\":");
        b.js(&w.id);
        b.s(b",\"tour\":");
        b.js(&w.file);
        b.c(b'}');
    }
    b.s(b"],\"untouched_methods\":[");
    for (k, u) in m.untouched.iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.s(b"{\"class\":");
        b.js(&u.class);
        b.s(b",\"method\":");
        b.js(&u.method);
        b.s(b",\"line\":");
        b.int(u.line);
        b.c(b'}');
    }
    b.s(b"],\"findings\":[");
    for (k, f) in findings(m).iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.s(b"{\"rule\":");
        b.js(&f.rule);
        b.s(b",\"severity\":");
        b.js(&f.severity);
        b.s(b",\"where\":");
        b.js(&f.where_);
        b.s(b",\"message\":");
        b.js(&f.message);
        b.c(b'}');
    }
    b.s(b"]}");
}
