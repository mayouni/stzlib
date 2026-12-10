//! THE EVIDENCE FLOOR, ported from `engine/src/testoor_evidence.zig` at stzlib 9f08c4dec (TESTOOR_PROTOCOL_2.md section
//! 6). A gate can demand a FLOOR of evidence before it accepts a change; the record states what the floor was, what the
//! walk found, and whether the walk met it. `met` is computed from the counts and the floor and from nothing else.
//!
//!   * a claim that DIVERGED, or a claim never REACHED, fails every floor
//!   * `allow_unjudged` absent means false; an unjudged claim never raises `kept`
//!   * the record carries five counts: kept, diverged, unreached, unjudged, routes_walked (distinct route ids)
//!   * the reason given is the FIRST failing check: diverged, unreached, kept below `min_kept`, unjudged not allowed,
//!     routes below `min_routes`, then the grade (protocol 3, V4) over the impact set
//!
//! The one difference from the Zig column: the claim counts are sums over the run's tours, which the Zig adds in i64
//! without a check, so a run whose tours' counts pass i64 together stops the host. They are summed in i128 here, and
//! written whole.

use crate::json::Value;
use crate::ladder::{self, Grade};
use crate::text::{fmt_num, Buf};
use crate::verdict::Tour;
use std::collections::HashSet;

#[derive(Default)]
pub struct Floor {
    pub min_kept: Option<f64>,
    pub allow_unjudged: Option<bool>,
    pub min_routes: Option<f64>,
    /// protocol 3 (V4): the grade every node of the set must stand on, and the set ("impact")
    pub min_grade: Option<Vec<u8>>,
    pub over: Option<Vec<u8>>,
}

/// the set a grade is judged over: the reach of the core's impact record, and the nodes an open node caps
pub struct ImpactSet {
    pub reach: Vec<Vec<u8>>,
    pub capped: Vec<(Vec<u8>, Vec<u8>)>,
}

fn text_or_empty(v: Value, key: &[u8]) -> Vec<u8> {
    v.get(key).map_or_else(Vec::new, |x| x.str_().to_vec())
}

pub fn impact_from_value(v: Value) -> ImpactSet {
    let reach = v.get(b"reach").map_or_else(Vec::new, |r| r.items().into_iter().map(|x| x.str_().to_vec()).collect());
    let capped = v.get(b"capped").map_or_else(Vec::new, |c| {
        c.items().into_iter().map(|x| (text_or_empty(x, b"id"), text_or_empty(x, b"by"))).collect()
    });
    ImpactSet { reach, capped }
}

const GRADE_NAMES: [&[u8]; 6] = [b"named", b"observed", b"exemplified", b"generalised", b"exhausted", b"proved"];

/// a grade's place on the ladder, 0 to 5, or None for a name that is not a grade
pub fn grade_rank(name: &[u8]) -> Option<u8> {
    GRADE_NAMES.iter().position(|g| *g == name).and_then(|i| u8::try_from(i).ok())
}

const EXEMPLIFIED_RANK: u8 = 2;

/// what the gate asks: who proposed the change, how risky the thing changed is, and the floor
#[derive(Default)]
pub struct Settings {
    pub posture: Vec<u8>,
    pub tier: Vec<u8>,
    pub floor: Floor,
}

#[derive(Default)]
pub struct Counts {
    pub kept: i128,
    pub diverged: i128,
    pub unreached: i128,
    pub unjudged: i128,
    pub routes_walked: i64,
    /// protocol 3 (V4), only when the floor asks for a grade
    pub reach: i64,
    pub below: i64,
    pub grade_why: Vec<u8>,
}

pub struct Verdict {
    pub counts: Counts,
    pub met: bool,
    pub why: Vec<u8>,
}

pub fn from_value(v: Value) -> Settings {
    let mut s = Settings::default();
    if let Some(x) = v.get(b"posture") {
        s.posture = x.str_().to_vec();
    }
    if let Some(x) = v.get(b"tier") {
        s.tier = x.str_().to_vec();
    }
    if let Some(f) = v.get(b"floor") {
        s.floor.min_kept = f.get(b"min_kept").map(|x| x.num_());
        s.floor.allow_unjudged = f.get(b"allow_unjudged").map(|x| x.truthy());
        s.floor.min_routes = f.get(b"min_routes").map(|x| x.num_());
        s.floor.min_grade = f.get(b"min_grade").map(|x| x.str_().to_vec());
        s.floor.over = f.get(b"over").map(|x| x.str_().to_vec());
    }
    s
}

/// the five counts, read from the walk
pub fn counts_of(tours: &[Tour]) -> Counts {
    let mut c = Counts::default();
    let mut seen: HashSet<&[u8]> = HashSet::new();
    for t in tours {
        c.kept += i128::from(t.run.kept);
        c.diverged += i128::from(t.run.diverged);
        c.unreached += i128::from(t.run.unreached);
        c.unjudged += i128::from(t.run.unjudged);
        for r in &t.routes {
            if !r.item.is_empty() && seen.insert(&r.item) {
                c.routes_walked += 1;
            }
        }
    }
    c
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// the five counts and, when the floor asks for a grade, the grade check over the impact set
pub fn counts_for(s: &Settings, tours: &[Tour], impact: Option<&ImpactSet>) -> Counts {
    let mut c = counts_of(tours);
    let Some(want_name) = &s.floor.min_grade else { return c };
    let Some(want) = grade_rank(want_name) else {
        c.grade_why = cat(&[b"the floor's min_grade ", want_name, b" is not a grade"]);
        return c;
    };
    let over: &[u8] = s.floor.over.as_deref().unwrap_or(b"impact");
    if over != b"impact" {
        c.grade_why = cat(&[b"the floor's over ", over, b" is not a set this core knows"]);
        return c;
    }
    let Some(set) = impact else {
        c.grade_why = b"the floor asks for a grade over the impact set, and the run carries no impact record".to_vec();
        return c;
    };
    let lad = ladder::build(tours);
    c.reach = i64::try_from(set.reach.len()).unwrap_or(i64::MAX);
    for id in &set.reach {
        let mut have = Grade::Named;
        for r in &lad.rows {
            if r.id == *id {
                have = r.grade;
            }
        }
        let mut by: Option<&[u8]> = None;
        for (cid, cby) in &set.capped {
            if cid == id {
                by = Some(cby);
            }
        }
        let why = match by {
            Some(b) if want > EXEMPLIFIED_RANK => Some(if b == id.as_slice() {
                cat(&[id, b" dispatches by a name built at run time: it can reach no grade above exemplified"])
            } else {
                cat(&[id, b" can reach no grade above exemplified: it calls ", b, b", which is open"])
            }),
            _ if have.rank() < want => Some(cat(&[id, b" is ", have.name(), b", below the floor's min_grade ", want_name])),
            _ => None,
        };
        if let Some(w) = why {
            c.below += 1;
            if c.grade_why.is_empty() {
                c.grade_why = w;
            }
        }
    }
    c
}

fn claims_text(n: i128) -> Vec<u8> {
    format!("{n} {}", if n == 1 { "claim" } else { "claims" }).into_bytes()
}

/// the nearest double to a sum of counts, as the Zig's @floatFromInt gives it
fn approx(n: i128) -> f64 {
    n as f64
}

/// met or not, and the first reason it was not
pub fn judge(s: &Settings, c: Counts) -> Verdict {
    let f = &s.floor;
    let fail = |c: Counts, why: Vec<u8>| Verdict { counts: c, met: false, why };
    if c.diverged > 0 {
        let why = cat(&[&claims_text(c.diverged), b" diverged"]);
        return fail(c, why);
    }
    if c.unreached > 0 {
        let why = cat(&[&claims_text(c.unreached), b" never reached"]);
        return fail(c, why);
    }
    if let Some(m) = f.min_kept {
        if approx(c.kept) < m {
            let why = format!("kept {} is below the floor's min_kept {}", c.kept, fmt_num(m)).into_bytes();
            return fail(c, why);
        }
    }
    if c.unjudged > 0 && !f.allow_unjudged.unwrap_or(false) {
        let why = cat(&[&claims_text(c.unjudged), b" unjudged, and the floor does not allow it"]);
        return fail(c, why);
    }
    if let Some(m) = f.min_routes {
        if approx(i128::from(c.routes_walked)) < m {
            let why = format!("routes walked {} is below the floor's min_routes {}", c.routes_walked, fmt_num(m)).into_bytes();
            return fail(c, why);
        }
    }
    if f.min_grade.is_some() && !c.grade_why.is_empty() {
        let why = c.grade_why.clone();
        return fail(c, why);
    }
    Verdict { counts: c, met: true, why: Vec::new() }
}

/// the evidence record, one JSON object
pub fn write_json(b: &mut Buf, s: &Settings, v: &Verdict) {
    b.s(b"{\"posture\":");
    b.js(&s.posture);
    b.s(b",\"tier\":");
    b.js(&s.tier);
    b.s(b",\"floor\":{");
    let mut first = true;
    if let Some(m) = s.floor.min_kept {
        b.s(b"\"min_kept\":");
        b.num(m);
        first = false;
    }
    if let Some(x) = s.floor.allow_unjudged {
        if !first {
            b.c(b',');
        }
        b.s(b"\"allow_unjudged\":");
        b.s(if x { b"true" } else { b"false" });
        first = false;
    }
    if let Some(m) = s.floor.min_routes {
        if !first {
            b.c(b',');
        }
        b.s(b"\"min_routes\":");
        b.num(m);
        first = false;
    }
    if let Some(g) = &s.floor.min_grade {
        if !first {
            b.c(b',');
        }
        b.s(b"\"min_grade\":");
        b.js(g);
        b.s(b",\"over\":");
        b.js(s.floor.over.as_deref().unwrap_or(b"impact"));
    }
    b.s(b"},\"kept\":");
    b.wide(v.counts.kept);
    b.s(b",\"diverged\":");
    b.wide(v.counts.diverged);
    b.s(b",\"unreached\":");
    b.wide(v.counts.unreached);
    b.s(b",\"unjudged\":");
    b.wide(v.counts.unjudged);
    b.s(b",\"routes_walked\":");
    b.int(v.counts.routes_walked);
    if s.floor.min_grade.is_some() {
        b.s(b",\"reach\":");
        b.int(v.counts.reach);
        b.s(b",\"below\":");
        b.int(v.counts.below);
    }
    b.s(b",\"met\":");
    b.s(if v.met { b"true" } else { b"false" });
    b.s(b",\"why\":");
    b.js(&v.why);
    b.c(b'}');
}

/// the line a terminal shows, indented as the summary's lines are, with no line feed
pub fn write_prose(b: &mut Buf, s: &Settings, v: &Verdict) {
    b.s(b"  evidence: ");
    if v.met {
        b.s(b"met -- ");
    } else {
        b.s(b"NOT MET -- ");
        b.s(&v.why);
        b.s(b"; ");
    }
    let c = &v.counts;
    b.s(format!(
        "{} kept, {} diverged, {} unreached, {} unjudged, {} routes walked",
        c.kept, c.diverged, c.unreached, c.unjudged, c.routes_walked
    )
    .as_bytes());
    if let Some(g) = &s.floor.min_grade {
        b.s(format!(", {} of {} nodes in the impact set below ", c.below, c.reach).as_bytes());
        b.s(g);
    }
    b.s(b" (posture ");
    b.s(if s.posture.is_empty() { b"unstated" } else { &s.posture });
    b.s(b", tier ");
    b.s(if s.tier.is_empty() { b"unstated" } else { &s.tier });
    b.c(b')');
}
