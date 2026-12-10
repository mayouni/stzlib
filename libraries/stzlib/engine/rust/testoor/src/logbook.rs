//! The logbook, ported from `engine/src/testoor_logbook.zig` at stzlib 9f08c4dec: one tour as JSON (unit T4) and as the
//! line a terminal shows, one run as JSON, as prose and as an exit code (unit T5). Key order is the Ring reference's
//! (`TestoorLogbookKeys()`), strings carry the five escapes, and numbers print as Ring prints them.
//!
//! The exit code is the RUNNER'S, never a tour's: 0 when every stop is kept or unperceived, 1 when a stop diverged, a
//! tour did not start, broke, hung, could not be read or is flaky, or a gate's floor of evidence was not met, 2 when the
//! runner itself refused. `owned` and `run` are two figures and are never summed.
//!
//! Where this port differs from the Zig column:
//!   - with `detail`, a stop's opened and closed milliseconds are written as an integer by a cast that stops the host
//!     when the value is past i64; such a value is written here as the logbook writes every other number (fmtNum);
//!   - the run's claim counts are sums over its tours, which the Zig adds in i64 without a check, so tours whose
//!     counts pass i64 together stop the host; they are summed in i128 here, and written whole.

use crate::evidence;
use crate::ladder;
use crate::text::Buf;
use crate::verdict::{Run, State, Tour};
use std::collections::HashMap;

/// `--values` is the testoor command line's switch (testoor_main.zig); nothing behind the 14 names sets it, so a claim
/// that diverged never carries the two results its test printed
const WRITE_VALUES: bool = false;

fn seed_json(b: &mut Buf, run: &Run) {
    match run.seed {
        Some(s) if s >= 0.0 => b.num(s),
        _ => b.s(b"null"),
    }
}

/// TESTOOR-NAMED-01 (b): in a protocol 3 logbook a tour's MENTION of a node is written `mentioned`
fn mention_word(word: &[u8], v3: bool) -> &[u8] {
    if v3 && word == b"named" { b"mentioned" } else { word }
}

/// a stop's opened or closed time in milliseconds, -1 when it never was
fn ms_of(b: &mut Buf, at: f64) {
    if at < 0.0 {
        b.int(-1);
        return;
    }
    let r = (at * 1000.0).round();
    match stz_seam::exact_i64(r) {
        Some(n) => b.int(n),
        None => b.num(r),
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

/// the tour as the logbook writes it; `detail` adds to each stop the milliseconds it opened and closed at (-1 when it
/// never did), what the Ring runner's record holds beside the logbook's own fields
pub fn tour_json_detail(b: &mut Buf, t: &Tour, detail: bool) {
    tour_json_in(b, t, detail, false);
}

pub fn tour_json_in(b: &mut Buf, t: &Tour, detail: bool, v3: bool) {
    let r = &t.run;
    b.s(b"{\"file\":");
    b.js(&t.file);
    b.s(b",\"dialect\":");
    b.js(&t.dialect);
    b.s(b",\"state\":");
    b.js(r.state.name());
    b.s(b",\"end\":");
    b.js(&r.end);
    b.s(b",\"exit\":");
    b.int(r.exit);
    b.s(b",\"wall_ms\":");
    b.num(r.wall_ms);
    // when the first output arrived, written only when the walk measured one
    if let Some(f) = r.first_output_ms {
        b.s(b",\"first_output_ms\":");
        b.num(f);
    }
    b.s(b",\"seed\":");
    seed_json(b, r);
    b.s(b",\"flaky\":");
    b.s(if t.flaky { b"1" } else { b"0" });
    b.s(b",\"weather\":");
    str_arr(b, &t.weather);
    // what the tour said it controls, written only beside the functions it reached
    if !t.nodes.is_empty() && (!t.controls.clock.is_empty() || t.controls.seed) {
        b.s(b",\"controls\":{\"clock\":");
        if t.controls.clock.is_empty() {
            b.s(b"null");
        } else {
            b.js(&t.controls.clock);
        }
        b.s(b",\"seed\":");
        b.s(if t.controls.seed { b"1" } else { b"0" });
        b.c(b'}');
    }
    b.s(b",\"kept\":");
    b.int(r.kept);
    b.s(b",\"diverged\":");
    b.int(r.diverged);
    b.s(b",\"unreached\":");
    b.int(r.unreached);
    b.s(b",\"unjudged\":");
    b.int(r.unjudged);
    // TR6: written only when a claim waits on a person
    if r.unperceived > 0 {
        b.s(b",\"unperceived\":");
        b.int(r.unperceived);
    }
    b.s(b",\"stops\":[");
    for (k, st) in r.stops.iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.s(b"{\"title\":");
        b.js(&st.title);
        b.s(b",\"line\":");
        b.int(st.line);
        b.s(b",\"state\":");
        b.js(st.state.name());
        b.s(b",\"wall_ms\":");
        b.num(st.wall_ms);
        b.s(b",\"seed\":");
        seed_json(b, r);
        b.s(b",\"claims\":[");
        for (m, cl) in st.claims.iter().enumerate() {
            if m > 0 {
                b.c(b',');
            }
            b.s(b"{\"claim\":");
            b.js(&cl.claim);
            b.s(b",\"kind\":");
            b.js(&cl.kind);
            b.s(b",\"line\":");
            b.int(cl.line);
            b.s(b",\"state\":");
            b.js(cl.state.name());
            let values = WRITE_VALUES
                && cl.state == crate::verdict::State::Diverged
                && cl.kind != b"promise"
                && (!cl.want.is_empty() || !cl.got.is_empty());
            if values {
                b.s(b",\"expected\":");
                b.js(&cl.want);
                b.s(b",\"got\":");
                b.js(&cl.got);
            }
            // TR6: the registry entry's id, only on a claim a person settles (who and what they said come from the
            // registry, which the verdict name is not given)
            if let Some(id) = &cl.perceived {
                b.s(b",\"perceive\":{\"id\":");
                b.js(id);
                b.c(b'}');
            }
            b.c(b'}');
        }
        b.c(b']');
        if detail {
            b.s(b",\"opened_ms\":");
            ms_of(b, st.opened);
            b.s(b",\"closed_ms\":");
            ms_of(b, st.closed);
        }
        b.c(b'}');
    }
    b.s(b"],\"routes\":[");
    for (k, rt) in t.routes.iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.s(b"{\"item\":");
        b.js(&rt.item);
        b.s(b",\"stop\":");
        b.js(&rt.stop);
        b.s(b",\"line\":");
        b.int(rt.line);
        b.c(b'}');
    }
    b.c(b']');
    // protocol 2: a key appears only when it has something to say
    if !t.nodes.is_empty() {
        b.s(b",\"nodes\":[");
        for (k, nd) in t.nodes.iter().enumerate() {
            if k > 0 {
                b.c(b',');
            }
            b.s(b"{\"id\":");
            b.js(&nd.id);
            b.s(b",\"evidence\":");
            b.js(mention_word(&nd.evidence, v3));
            b.s(b",\"hits\":");
            b.int(nd.hits);
            b.c(b'}');
        }
        b.c(b']');
    }
    // protocol 3 (V2): the property lines the tour printed, in the core's key order
    if !t.properties.is_empty() {
        b.s(b",\"properties\":[");
        for (k, pr) in t.properties.iter().enumerate() {
            if k > 0 {
                b.c(b',');
            }
            b.s(&pr.record);
        }
        b.c(b']');
    }
    b.c(b'}');
}

fn is_trouble(end: &[u8]) -> bool {
    end == b"not-started" || end == b"broke" || end == b"hung" || end == b"unreadable"
}

/// the line a terminal shows for one tour
pub fn tour_prose(b: &mut Buf, t: &Tour) {
    let r = &t.run;
    let tag = if is_trouble(&r.end) { r.end.to_ascii_uppercase() } else { r.state.name().to_ascii_uppercase() };
    b.s(&tag);
    for _ in tag.len()..11 {
        b.c(b' ');
    }
    b.c(b' ');
    b.s(&t.file);
    b.s(b"  ");
    b.int(i64::try_from(r.stops.len()).unwrap_or(i64::MAX));
    b.s(b" stops: ");
    b.int(r.kept);
    b.s(b" kept");
    for (n, word) in [(r.diverged, &b" diverged"[..]), (r.unreached, b" unreached"), (r.unjudged, b" unjudged"), (r.unperceived, b" unperceived")] {
        if n > 0 {
            b.s(b", ");
            b.int(n);
            b.s(word);
        }
    }
    if t.flaky {
        b.s(b"  FLAKY");
    }
    // the seed is printed when something FAILED -- a diverged or unreached claim, a tour that did not finish, or a flaky
    // one -- because that is the run somebody will want to walk again. An unjudged claim is not a failure.
    let failed = r.diverged > 0 || r.unreached > 0 || t.flaky || (r.end != b"finished" && r.end != b"finished-timed");
    if failed {
        if let Some(s) = r.seed {
            if s >= 0.0 {
                b.s(b"  seed ");
                b.num(s);
            }
        }
    }
    b.s(b"  (");
    b.num(r.wall_ms / 1000.0);
    b.s(b" s");
    if r.end == b"finished-timed" {
        b.s(b", finished, timed");
    }
    // a start of 10 s or more is named (TESTOOR-COLD-DEADLINE-01)
    if let Some(f) = r.first_output_ms {
        if f >= 10000.0 {
            b.s(b", first output at ");
            b.num(f / 1000.0);
            b.s(b" s");
        }
    }
    b.c(b')');
    for st in &r.stops {
        if st.state == State::Kept {
            continue;
        }
        b.s(b"\n    ");
        b.s(st.state.name());
        b.s(b"  ");
        b.s(&st.title);
        b.s(b"  (");
        b.num(st.wall_ms / 1000.0);
        b.s(b" s)");
        for cl in &st.claims {
            if cl.state == State::Kept {
                continue;
            }
            b.s(b"\n        ");
            b.s(cl.state.name());
            b.s(b"  ");
            b.s(&cl.claim);
            if WRITE_VALUES && cl.state == State::Diverged && cl.kind != b"promise" && (!cl.want.is_empty() || !cl.got.is_empty()) {
                b.s(b"\n            expected: ");
                b.s(&cl.want);
                b.s(b"\n            got:      ");
                b.s(&cl.got);
            }
        }
    }
    // protocol 3 (V2): a property that did not hold shows its counterexample, shrunk, and the seed that replays it
    for pr in &t.properties {
        if pr.held {
            continue;
        }
        b.c(b'\n');
        b.s(&pr.counterexample);
    }
}

// ---- one run (unit T5) ---------------------------------------------------------------------------------------------

/// what the runner knows of its graph; `named` and `observed` are counted from the tours
pub struct GraphSettings {
    pub complete: bool,
    pub why: Vec<u8>,
    pub owned: i64,
}

pub struct Settings {
    pub by: Vec<u8>,
    pub root: Vec<u8>,
    pub topic: Vec<u8>,
    pub subject: Vec<u8>,
    pub refusal: Vec<u8>,
    pub seed: f64,
    pub repeat: f64,
    /// the tour's deadline, counted from the child's first output
    pub timeout_ms: f64,
    /// the deadline for that first output, counted from the child's start; 0 is the tour's deadline
    pub start_ms: f64,
    pub skipped: Vec<Vec<u8>>,
    pub topics_skipped: Vec<Vec<u8>>,
    /// protocol 2: the graph the run was walked against, when it had one
    pub graph: Option<GraphSettings>,
    /// protocol 2: the floor of evidence a gate demands of this run
    pub evidence: Option<evidence::Settings>,
    /// protocol 3 (V1): write the evidence ladder
    pub ladder: bool,
    /// protocol 3 (V4): the impact set a floor's `min_grade` is judged over
    pub impact: Option<evidence::ImpactSet>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            by: b"shell".to_vec(),
            root: Vec::new(),
            topic: Vec::new(),
            subject: Vec::new(),
            refusal: Vec::new(),
            seed: -1.0,
            repeat: 1.0,
            timeout_ms: 120000.0,
            start_ms: 0.0,
            skipped: Vec::new(),
            topics_skipped: Vec::new(),
            graph: None,
            evidence: None,
            ladder: false,
            impact: None,
        }
    }
}

/// Distinct nodes by their strongest evidence across the tours: a node is counted once, as observed if any tour observed
/// it and as named otherwise. Never summed, never a percentage.
fn graph_figures(tours: &[Tour]) -> (i64, i64) {
    let mut m: HashMap<&[u8], bool> = HashMap::new();
    for t in tours {
        for n in &t.nodes {
            let obs = n.evidence == b"observed";
            let e = m.entry(n.id.as_slice()).or_insert(obs);
            if obs {
                *e = true;
            }
        }
    }
    let observed = m.values().filter(|v| **v).count();
    let named = m.len() - observed;
    (i64::try_from(named).unwrap_or(i64::MAX), i64::try_from(observed).unwrap_or(i64::MAX))
}

fn is_protocol2(st: &Settings, tours: &[Tour]) -> bool {
    st.graph.is_some() || st.evidence.is_some() || tours.iter().any(|t| !t.nodes.is_empty())
}

/// the version a run's logbook says it is: the highest version of any key it carries, and none for 1
fn protocol_of(st: &Settings, tours: &[Tour]) -> i64 {
    if st.ladder || tours.iter().any(|t| !t.properties.is_empty()) {
        return 3;
    }
    if st.evidence.as_ref().is_some_and(|ev| ev.floor.min_grade.is_some()) {
        return 3;
    }
    if is_protocol2(st, tours) { 2 } else { 1 }
}

fn graph_owned(st: &Settings) -> Option<i64> {
    st.graph.as_ref().map(|g| g.owned)
}

#[derive(Default)]
struct Counts {
    kept: i128,
    diverged: i128,
    unreached: i128,
    unjudged: i128,
    unperceived: i128,
    finished: i64,
    finished_timed: i64,
    not_started: i64,
    broke: i64,
    hung: i64,
    unreadable: i64,
    flaky: i64,
    owned: i64,
    run: i64,
    wall_ms: f64,
}

/// owned is every tour in scope, run is every tour whose child was started
fn counts(tours: &[Tour]) -> Counts {
    let mut c = Counts::default();
    for t in tours {
        let r = &t.run;
        c.owned += 1;
        if r.end != b"unreadable" {
            c.run += 1;
        }
        c.wall_ms += r.wall_ms;
        if t.flaky {
            c.flaky += 1;
        }
        c.kept += i128::from(r.kept);
        c.diverged += i128::from(r.diverged);
        c.unreached += i128::from(r.unreached);
        c.unjudged += i128::from(r.unjudged);
        c.unperceived += i128::from(r.unperceived);
        match r.end.as_slice() {
            b"finished" => c.finished += 1,
            b"finished-timed" => c.finished_timed += 1,
            b"not-started" => c.not_started += 1,
            b"broke" => c.broke += 1,
            b"hung" => c.hung += 1,
            b"unreadable" => c.unreadable += 1,
            _ => {}
        }
    }
    c
}

/// the evidence verdict of a run that carries a floor
fn evidence_verdict(st: &Settings, ev: &evidence::Settings, tours: &[Tour]) -> evidence::Verdict {
    evidence::judge(ev, evidence::counts_for(ev, tours, st.impact.as_ref()))
}

/// THE RUNNER'S exit code
pub fn exit_code(st: &Settings, tours: &[Tour]) -> i64 {
    if !st.refusal.is_empty() {
        return 2;
    }
    if tours.iter().any(|t| t.flaky || t.run.diverged > 0 || is_trouble(&t.run.end)) {
        return 1;
    }
    // a gate's floor of evidence that the walk did not meet: the run exits 1, which a gate reads as a refusal
    if let Some(ev) = &st.evidence {
        if !evidence_verdict(st, ev, tours).met {
            return 1;
        }
    }
    0
}

fn str_list(b: &mut Buf, items: &[Vec<u8>]) {
    for (k, s) in items.iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        b.js(s);
    }
}

pub fn run_json(b: &mut Buf, st: &Settings, tours: &[Tour]) {
    let c = counts(tours);
    b.s(b"{\"testoor\":\"logbook\",\"kind\":\"run\"");
    let pv = protocol_of(st, tours);
    let v3 = pv == 3;
    if pv > 1 {
        b.s(b",\"protocol\":");
        b.int(pv);
    }
    b.s(b",\"by\":");
    b.js(&st.by);
    b.s(b",\"root\":");
    b.js(&st.root);
    b.s(b",\"topic\":");
    b.js(&st.topic);
    b.s(b",\"subject\":");
    b.js(&st.subject);
    b.s(b",\"refusal\":");
    b.js(&st.refusal);
    b.s(b",\"exit\":");
    b.int(exit_code(st, tours));
    b.s(b",\"owned\":");
    b.int(c.owned);
    b.s(b",\"run\":");
    b.int(c.run);
    b.s(b",\"wall_ms\":");
    b.num(c.wall_ms);
    b.s(b",\"timeout_ms\":");
    b.num(st.timeout_ms);
    // written only when a start deadline was set
    if st.start_ms > 0.0 {
        b.s(b",\"start_ms\":");
        b.num(st.start_ms);
    }
    b.s(b",\"seed\":");
    b.num(st.seed);
    b.s(b",\"repeat\":");
    b.num(st.repeat);
    b.s(b",\"flaky\":");
    b.int(c.flaky);
    b.s(b",\"claims\":{\"kept\":");
    b.wide(c.kept);
    b.s(b",\"diverged\":");
    b.wide(c.diverged);
    b.s(b",\"unreached\":");
    b.wide(c.unreached);
    b.s(b",\"unjudged\":");
    b.wide(c.unjudged);
    // TR6: only when a claim waits on a person
    if c.unperceived > 0 {
        b.s(b",\"unperceived\":");
        b.wide(c.unperceived);
    }
    b.c(b'}');
    if let Some(g) = &st.graph {
        let (named, observed) = graph_figures(tours);
        b.s(b",\"graph\":{\"complete\":");
        b.s(if g.complete { b"true" } else { b"false" });
        if !g.complete {
            b.s(b",\"why\":");
            b.js(&g.why);
        }
        b.s(b",\"owned\":");
        b.int(g.owned);
        b.s(if v3 { b",\"mentioned\":" } else { b",\"named\":" });
        b.int(named);
        b.s(if v3 { b",\"reached\":" } else { b",\"observed\":" });
        b.int(observed);
        b.c(b'}');
    }
    if st.ladder {
        b.s(b",\"ladder\":");
        ladder::write_json(b, &ladder::build(tours), graph_owned(st));
    }
    if let Some(ev) = &st.evidence {
        b.s(b",\"evidence\":");
        evidence::write_json(b, ev, &evidence_verdict(st, ev, tours));
    }
    b.s(b",\"tours_by_end\":{\"finished\":");
    b.int(c.finished);
    b.s(b",\"finished-timed\":");
    b.int(c.finished_timed);
    b.s(b",\"not-started\":");
    b.int(c.not_started);
    b.s(b",\"broke\":");
    b.int(c.broke);
    b.s(b",\"hung\":");
    b.int(c.hung);
    b.s(b",\"unreadable\":");
    b.int(c.unreadable);
    b.s(b"},\"skipped\":[");
    str_list(b, &st.skipped);
    b.s(b"],\"topics_skipped\":[");
    str_list(b, &st.topics_skipped);
    b.s(b"],\"tours\":[");
    for (k, t) in tours.iter().enumerate() {
        if k > 0 {
            b.c(b',');
        }
        tour_json_in(b, t, false, v3);
    }
    b.s(b"]}");
}

fn summary(b: &mut Buf, st: &Settings, tours: &[Tour]) {
    if !st.refusal.is_empty() {
        b.s(b"REFUSED: ");
        b.s(&st.refusal);
        b.s(b"\nexit 2");
        return;
    }
    let c = counts(tours);
    b.s(b"owned ");
    b.int(c.owned);
    b.s(b" tours, run ");
    b.int(c.run);
    b.s(b" (two figures, never summed)\n  claims: ");
    b.wide(c.kept);
    b.s(b" kept, ");
    b.wide(c.diverged);
    b.s(b" diverged, ");
    b.wide(c.unreached);
    b.s(b" unreached, ");
    b.wide(c.unjudged);
    b.s(b" unjudged");
    if c.unperceived > 0 {
        b.s(b", ");
        b.wide(c.unperceived);
        b.s(b" unperceived");
    }
    if let Some(g) = &st.graph {
        let (named, observed) = graph_figures(tours);
        let v3 = protocol_of(st, tours) == 3;
        b.s(b"\n  graph: ");
        b.int(g.owned);
        b.s(b" owned, ");
        b.int(named);
        b.s(if v3 { b" mentioned, " } else { b" named, " });
        b.int(observed);
        b.s(if v3 { b" reached (three figures, never summed)" } else { b" observed (three figures, never summed)" });
        if !g.complete {
            b.s(b"\n  graph incomplete: ");
            b.s(&g.why);
            b.s(b"; a selection from it takes every tour");
        }
    }
    if st.ladder {
        b.s(b"\n  ");
        ladder::write_prose(b, &ladder::build(tours), graph_owned(st));
    }
    if let Some(ev) = &st.evidence {
        b.c(b'\n');
        evidence::write_prose(b, ev, &evidence_verdict(st, ev, tours));
    }
    b.s(b"\n  tours: ");
    b.int(c.finished);
    b.s(b" finished, ");
    b.int(c.finished_timed);
    b.s(b" finished-timed, ");
    b.int(c.not_started);
    b.s(b" not-started, ");
    b.int(c.broke);
    b.s(b" broke, ");
    b.int(c.hung);
    b.s(b" hung, ");
    b.int(c.unreadable);
    b.s(b" unreadable\n  wall: ");
    b.num(c.wall_ms / 1000.0);
    b.s(b" s, by ");
    b.s(&st.by);
    b.s(b"\n  skipped by name: ");
    b.int(i64::try_from(st.skipped.len()).unwrap_or(i64::MAX));
    for s in &st.skipped {
        b.s(b"\n    ");
        b.s(s);
    }
    if !st.topics_skipped.is_empty() {
        b.s(b"\n  topics not walked (--topic ");
        b.s(&st.topic);
        b.s(b"): ");
        b.int(i64::try_from(st.topics_skipped.len()).unwrap_or(i64::MAX));
        for s in &st.topics_skipped {
            b.s(b"\n    ");
            b.s(s);
        }
    }
    b.s(b"\nexit ");
    b.int(exit_code(st, tours));
}

/// what a terminal shows: one line per tour, then the summary
pub fn run_prose(b: &mut Buf, st: &Settings, tours: &[Tour]) {
    for t in tours {
        tour_prose(b, t);
        b.c(b'\n');
    }
    summary(b, st, tours);
}
