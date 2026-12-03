//! THE VERDICT, ported from `engine/src/testoor_verdict.zig` at stzlib 9f08c4dec: the whole judgement of one walked
//! tour, as a pure function of its transcript (a port, in the Zig, of `TestoorVerdict` in the Ring reference).
//!
//! Five states and no sixth: kept, diverged, unreached, unjudged, unperceived. A stop is as bad as its worst claim:
//! diverged, then unreached, then unjudged, then unperceived, then kept; a stop with no claim is unjudged. The reader
//! assigns none of these; the judge assigns all.
//!
//! Times: a line's arrival is `ms / 1000` as an f64 and a stop's time is `floor((closed - opened) * 1000)` in f64, as the
//! reference computes it. Where the reference would RAISE on input it cannot read, the Zig ignores the line and judges
//! the rest (each such place is marked DEVIATION, and kept here).
//!
//! The verdict name takes no perception registry and no side file in its request, so a claim marked
//! `[testoor perceive ID]` is judged unperceived here, as the Zig judges it without a registry.

use crate::graph::{self, Graph, Hit, NodeEv};
use crate::json::Value;
use crate::perception;
use crate::promises;
use crate::property;
use crate::text::{self, find, starts_with, sub, trim_sp};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    None,
    Kept,
    Diverged,
    Unreached,
    Unjudged,
    Unperceived,
}

impl State {
    pub fn name(self) -> &'static [u8] {
        match self {
            State::None => b"",
            State::Kept => b"kept",
            State::Diverged => b"diverged",
            State::Unreached => b"unreached",
            State::Unjudged => b"unjudged",
            State::Unperceived => b"unperceived",
        }
    }

    /// a state by its name, as a logbook writes it; State::None for any other text
    pub fn from_name(name: &[u8]) -> State {
        [State::Kept, State::Diverged, State::Unreached, State::Unjudged, State::Unperceived]
            .into_iter()
            .find(|s| s.name() == name)
            .unwrap_or(State::None)
    }

    fn rank(self) -> u8 {
        match self {
            State::None => 0,
            State::Kept => 1,
            State::Unperceived => 2,
            State::Unjudged => 3,
            State::Unreached => 4,
            State::Diverged => 5,
        }
    }
}

pub fn worst(x: State, y: State) -> State {
    if y.rank() > x.rank() { y } else { x }
}

// ---- the inputs -----------------------------------------------------------------------------------------------------

pub struct RClaim {
    pub line: i64,
    pub kind: Vec<u8>,
    pub claim: Vec<u8>,
    pub want: Vec<u8>,
}

pub struct RStop {
    pub title: Vec<u8>,
    pub line: i64,
    pub claims: Vec<RClaim>,
}

#[derive(Clone)]
pub struct RRoute {
    pub item: Vec<u8>,
    pub stop: Vec<u8>,
    pub line: i64,
}

/// what a face read: only the fields the judge reads
pub struct Record {
    pub file: Vec<u8>,
    pub dialect: Vec<u8>,
    pub asserts: i64,
    pub stops: Vec<RStop>,
    pub routes: Vec<RRoute>,
}

#[derive(Clone)]
pub struct Line {
    pub text: Vec<u8>,
    pub at: f64,
}

pub struct Ending {
    pub text: Vec<u8>,
    pub ending: Vec<u8>,
}

/// a face's ending rules, as DATA (TESTOOR_PROTOCOL.md section 5)
#[derive(Default)]
pub struct Face {
    pub ignore: Vec<u8>,
    pub endings: Vec<Ending>,
    /// in a NARRATED tour, a verdict is only a line that begins (spaces aside) with this; empty: any line
    pub verdicts: Vec<u8>,
    /// the lines the face's narration helper prints under a failed claim (`expected: ...`, `got: ...`)
    pub detail: Vec<Vec<u8>>,
}

pub struct Meta<'a> {
    pub exit: i64,
    pub hung: bool,
    pub stderr: Vec<u8>,
    pub wall_ms: f64,
    pub seed: Option<f64>,
    pub unreadable: bool,
    pub face: Face,
    pub first_output_ms: Option<f64>,
    /// protocol 2: the program's graph and the names the tour's source mentions
    pub graph: Option<Graph<'a>>,
    pub names: Vec<&'a [u8]>,
}

// ---- the outputs ----------------------------------------------------------------------------------------------------

pub struct Claim {
    pub claim: Vec<u8>,
    pub kind: Vec<u8>,
    pub line: i64,
    pub want: Vec<u8>,
    pub state: State,
    /// TR6: the id of the registry entry a claim a person settles is judged by (without a registry: no more than that)
    pub perceived: Option<Vec<u8>>,
    pub got: Vec<u8>,
}

pub struct Stop {
    pub title: Vec<u8>,
    pub line: i64,
    pub state: State,
    pub opened: f64,
    pub closed: f64,
    pub wall_ms: f64,
    pub claims: Vec<Claim>,
}

impl Stop {
    pub fn new(title: Vec<u8>, line: i64) -> Stop {
        Stop { title, line, state: State::None, opened: -1.0, closed: -1.0, wall_ms: 0.0, claims: Vec::new() }
    }
}

pub struct Run {
    pub end: Vec<u8>,
    pub exit: i64,
    pub wall_ms: f64,
    pub seed: Option<f64>,
    pub first_output_ms: Option<f64>,
    pub state: State,
    pub kept: i64,
    pub diverged: i64,
    pub unreached: i64,
    pub unjudged: i64,
    pub unperceived: i64,
    pub stops: Vec<Stop>,
}

/// what a tour said it controls: the clock it set (`[testoor clock MODE]`) and whether it seeded its generators
#[derive(Default)]
pub struct Controls {
    pub clock: Vec<u8>,
    pub seed: bool,
}

pub struct Tour {
    pub file: Vec<u8>,
    pub dialect: Vec<u8>,
    pub run: Run,
    pub flaky: bool,
    pub weather: Vec<Vec<u8>>,
    pub controls: Controls,
    pub routes: Vec<RRoute>,
    /// protocol 2: the nodes this tour reached or named
    pub nodes: Vec<NodeEv>,
    /// protocol 3 (V2): the property lines it printed, in order
    pub properties: Vec<property::Line>,
}

fn len_i(s: &[u8]) -> i64 {
    i64::try_from(s.len()).unwrap_or(i64::MAX)
}

fn pos_i(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn eq(a: &[u8], b: &[u8]) -> bool {
    a == b
}

// ---- how a tour ended -----------------------------------------------------------------------------------------------

/// How a tour ENDED, from its output, its error stream and its exit code. What a language's errors LOOK like is the
/// face's business (its endings, tried in order); the core knows only the neutral line "[testoor end timed]", a non-zero
/// exit as broke and a zero exit as finished.
pub fn ending_of(lines: &[Line], err: &[u8], exit: i64, hung: bool, face: &Face) -> Vec<u8> {
    if hung {
        return b"hung".to_vec();
    }
    let mut all = err.to_vec();
    for l in lines {
        let t = trim_sp(&l.text);
        if !face.ignore.is_empty() && starts_with(t, &face.ignore) {
            continue;
        }
        if face.detail.iter().any(|d| starts_with(t, d)) {
            continue;
        }
        all.push(b'\n');
        all.extend_from_slice(&l.text);
    }
    if find(&all, b"[testoor end timed]") > 0 {
        return b"finished-timed".to_vec();
    }
    for e in &face.endings {
        if find(&all, &e.text) > 0 {
            return e.ending.clone();
        }
    }
    if exit != 0 { b"broke".to_vec() } else { b"finished".to_vec() }
}

// ---- reading one printed line ---------------------------------------------------------------------------------------

struct Verdict {
    state: State,
    text: Vec<u8>,
    perceived: Option<Vec<u8>>,
}

const NO_VERDICT: Verdict = Verdict { state: State::None, text: Vec::new(), perceived: None };

fn verdict_of(line: &[u8]) -> Verdict {
    let t = trim_sp(line);
    if let Some(id) = perception::mark_of(t) {
        // TR6: judged by the registry, never by the run; the verdict name has none, so the claim is unperceived
        let text = claim_text_of(trim_sp(&perception::without_mark(t)));
        return Verdict { state: State::Unperceived, text, perceived: Some(id.to_vec()) };
    }
    let lt = t.to_ascii_lowercase();
    let tn = len_i(t);
    if find(&lt, b"[pass]") > 0 || find(&lt, b"[ok]") > 0 {
        return Verdict { state: State::Kept, text: claim_text_of(t), perceived: None };
    }
    if find(&lt, b"[fail]") > 0 {
        return Verdict { state: State::Diverged, text: claim_text_of(t), perceived: None };
    }
    if starts_with(t, b"ok   ") {
        return Verdict { state: State::Kept, text: trim_sp(sub(t, 6, tn - 5)).to_vec(), perceived: None };
    }
    if starts_with(t, b"FAIL  ") {
        return Verdict { state: State::Diverged, text: trim_sp(sub(t, 7, tn - 6)).to_vec(), perceived: None };
    }
    NO_VERDICT
}

/// "THEN  the bare form is 32 chars  [PASS]" -> "the bare form is 32 chars"
fn claim_text_of(trimmed: &[u8]) -> Vec<u8> {
    let mut c: Vec<u8> = trimmed.to_vec();
    if starts_with(&c, b"THEN ") {
        c = trim_sp(sub(&c, 6, len_i(&c) - 5)).to_vec();
    }
    const MARKERS: [&[u8]; 7] = [b"[PASS]", b"[FAIL]", b"[OK]", b"[ok]", b"[pass]", b"[fail]", b"[Ok]"];
    for m in MARKERS {
        let n = find(&c, m);
        if n > 0 {
            let ni = pos_i(n);
            let mut joined = sub(&c, 1, ni - 1).to_vec();
            joined.extend_from_slice(sub(&c, ni + len_i(m), len_i(&c)));
            c = joined;
            break;
        }
    }
    trim_sp(&c).to_vec()
}

/// a printed line that opens a stop: its 1-based index, or 0
fn stop_opened(line: &[u8], stops: &[Stop]) -> usize {
    let mut t = trim_sp(line);
    if t.is_empty() {
        return 0;
    }
    if starts_with(t, b"SCENARIO: ") {
        t = sub(t, 11, len_i(t) - 10);
    }
    stops.iter().position(|s| s.title == t).map_or(0, |k| k + 1)
}

/// The claim a verdict line lands on: the first one of that text not judged yet, else the longest one its text begins
/// with, not judged yet. A claim already judged is never judged again: a second verdict of the same text is a SECOND
/// check and joins the stop as its own.
fn claim_named(text: &[u8], stops: &[Stop]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut n_best = 0usize;
    for (s, st) in stops.iter().enumerate() {
        for (c, cl) in st.claims.iter().enumerate() {
            if cl.claim.is_empty() {
                continue;
            }
            if cl.claim == text {
                if cl.state == State::None {
                    return Some((s, c));
                }
            } else if starts_with(text, &cl.claim) && cl.claim.len() > n_best && cl.state == State::None {
                best = Some((s, c));
                n_best = cl.claim.len();
            }
        }
    }
    best
}

/// keeps a stop list from being empty where the reference would index past its end
fn ensure_stop(stops: &mut Vec<Stop>) {
    if stops.is_empty() {
        stops.push(Stop::new(b"(the tour)".to_vec(), 1));
    }
}

fn kept_an_error_promise(stops: &[Stop]) -> bool {
    stops.iter().any(|st| {
        st.claims.iter().any(|cl| eq(&cl.kind, b"promise") && cl.state == State::Kept && promises::is_error_promise(&cl.want))
    })
}

fn claim(text: Vec<u8>, kind: &[u8], state: State, perceived: Option<Vec<u8>>) -> Claim {
    Claim { claim: text, kind: kind.to_vec(), line: 0, want: Vec::new(), state, perceived, got: Vec::new() }
}

// ---- THE JUDGEMENT of one tour --------------------------------------------------------------------------------------

/// the judgement, reading a verdict only from a line that begins with `only` when it is not empty (Face.verdicts)
pub fn judge_only(rec: &Record, lines: &[Line], end: &[u8], exit: i64, wall: f64, only: &[u8]) -> Run {
    let mut stops: Vec<Stop> = Vec::new();
    for rs in &rec.stops {
        let mut st = Stop::new(rs.title.clone(), rs.line);
        for rc in &rs.claims {
            st.claims.push(Claim {
                claim: rc.claim.clone(),
                kind: rc.kind.clone(),
                line: rc.line,
                want: rc.want.clone(),
                state: State::None,
                perceived: None,
                got: Vec::new(),
            });
        }
        stops.push(st);
    }

    // pass 1: stops open, verdicts land
    let nl = lines.len();
    let mut cur = 0usize;
    for (li, ln) in lines.iter().enumerate() {
        let open = stop_opened(&ln.text, &stops);
        if open > 0 && open != cur {
            if cur > 0 && stops[cur - 1].closed < 0.0 {
                stops[cur - 1].closed = ln.at;
            }
            cur = open;
            if stops[cur - 1].opened < 0.0 {
                stops[cur - 1].opened = ln.at;
            }
            continue;
        }
        let v = if !only.is_empty() && !starts_with(trim_sp(&ln.text), only) { NO_VERDICT } else { verdict_of(&ln.text) };
        if v.state == State::None {
            continue;
        }
        if let Some((s, c)) = claim_named(&v.text, &stops) {
            let cl = &mut stops[s].claims[c];
            cl.state = v.state;
            cl.perceived = v.perceived;
            // the two results the test printed under a claim that diverged: `expected: ...`, then `got: ...`
            if v.state == State::Diverged && !eq(&cl.kind, b"promise") {
                let mut k = li + 1;
                while k < nl && k <= li + 2 {
                    let d = trim_sp(&lines[k].text);
                    if starts_with(d, b"expected:") {
                        cl.want = trim_sp(&d[9..]).to_vec();
                    } else if starts_with(d, b"got:") {
                        cl.got = trim_sp(&d[4..]).to_vec();
                    } else {
                        break;
                    }
                    k += 1;
                }
            }
            if stops[s].opened < 0.0 {
                stops[s].opened = ln.at;
            }
        } else {
            // a verdict the reader had no claim for (a dynamic text, a Then() in a loop): it joins the stop in progress
            ensure_stop(&mut stops);
            let to = if cur == 0 { 1 } else { cur };
            stops[to - 1].claims.push(claim(v.text, b"sees", v.state, v.perceived));
        }
    }
    if cur > 0 && stops[cur - 1].closed < 0.0 && nl > 0 {
        stops[cur - 1].closed = lines[nl - 1].at;
    }

    // PROMISES, walked in order against the output: an ordered subsequence. A promise that is not found consumes one
    // line. A file that RAISED part-way, never started or was killed has not broken the promises below it: unreached.
    let raised = eq(end, b"broke") || eq(end, b"not-started") || eq(end, b"hung") || eq(end, b"unreadable");
    let normed: Vec<Vec<u8>> = lines.iter().map(|ln| promises::norm(&ln.text)).collect();
    let mut cursor = 1usize;
    for st in &mut stops {
        for cl in &mut st.claims {
            if eq(&cl.kind, b"prose") {
                cl.state = State::Unjudged; // a note, not a checkable promise: reported, never judged
                continue;
            }
            if !eq(&cl.kind, b"promise") {
                continue;
            }
            let found = promises::promise_at(&cl.want, &normed, cursor);
            if found > 0 {
                cl.state = State::Kept;
                if !promises::is_error_promise(&cl.want) {
                    cursor = found + 1;
                }
            } else if raised {
                cl.state = State::Unreached;
            } else {
                cl.state = State::Diverged;
                if cursor <= nl {
                    cursor += 1;
                }
            }
        }
    }

    // PICTURES: a success prints nothing, so which picture failed cannot be read from the output, only that one did
    // and which row. A mismatch joins the stop in progress as a diverged claim of its own, and the file's picture claims
    // are unjudged. A face that names its verdicts has no picture claims.
    let mut mis: Vec<u8> = Vec::new();
    if only.is_empty() {
        for (i, ln) in lines.iter().enumerate() {
            if find(&ln.text, b"DOES NOT MATCH") > 0 {
                mis = trim_sp(&ln.text).to_vec();
                if i + 2 < nl && find(&lines[i + 2].text, b"first difference at row") > 0 {
                    mis.extend_from_slice(b" -- ");
                    mis.extend_from_slice(trim_sp(&lines[i + 2].text));
                }
                ensure_stop(&mut stops);
                let to = if cur == 0 { 1 } else { cur };
                stops[to - 1].claims.push(claim(mis.clone(), b"picture", State::Diverged, None));
                break;
            }
        }
    }
    let finished = eq(end, b"finished") || eq(end, b"finished-timed");
    for st in &mut stops {
        for cl in &mut st.claims {
            if !eq(&cl.kind, b"picture") || cl.state != State::None {
                continue;
            }
            if !mis.is_empty() {
                cl.state = State::Unjudged;
            } else if finished {
                cl.state = State::Kept;
            }
        }
    }

    // pass 2: what printed nothing is unreached or unjudged by how the tour ended
    let silent = if eq(end, b"broke") || eq(end, b"hung") || eq(end, b"not-started") { State::Unreached } else { State::Unjudged };
    let mut tour_state = State::Kept;
    let (mut n_kept, mut n_div, mut n_unr, mut n_unj, mut n_unp) = (0i64, 0i64, 0i64, 0i64, 0i64);
    let ns = stops.len();
    for s in 0..ns {
        let next_opened = if s + 1 < ns { stops[s + 1].opened } else { -1.0 };
        let st = &mut stops[s];
        let mut cst = if st.claims.is_empty() { State::Unjudged } else { State::Kept };
        for cl in &mut st.claims {
            if cl.state == State::None {
                cl.state = silent;
            }
            cst = worst(cst, cl.state);
            match cl.state {
                State::Kept => n_kept += 1,
                State::Diverged => n_div += 1,
                State::Unreached => n_unr += 1,
                State::Unjudged => n_unj += 1,
                State::Unperceived => n_unp += 1,
                State::None => {}
            }
        }
        st.state = cst;
        tour_state = worst(tour_state, cst);
        // wall time: from the stop's opening line to the next stop's, else to the end
        let n_o = st.opened;
        let mut n_cl = st.closed;
        if n_o >= 0.0 && n_cl < 0.0 {
            n_cl = if s + 1 < ns && next_opened >= 0.0 { next_opened } else { wall / 1000.0 };
        }
        if n_o >= 0.0 && n_cl >= n_o {
            st.wall_ms = ((n_cl - n_o) * 1000.0).floor();
        }
    }
    // A TOUR WITH NO CLAIM JUDGED NOTHING: unjudged, as a stop with no claim is, whatever its ending
    if stops.iter().all(|st| st.claims.is_empty()) {
        tour_state = State::Unjudged;
    }

    // A RAISE THAT WAS PROMISED IS NOT A BREAK
    let mut c_end = end.to_vec();
    if eq(&c_end, b"broke") && n_div == 0 && n_unr == 0 && kept_an_error_promise(&stops) {
        c_end = b"finished".to_vec();
    }
    Run {
        end: c_end,
        exit,
        wall_ms: wall,
        seed: None,
        first_output_ms: None,
        state: tour_state,
        kept: n_kept,
        diverged: n_div,
        unreached: n_unr,
        unjudged: n_unj,
        unperceived: n_unp,
        stops,
    }
}

// ---- a self-describing tour -----------------------------------------------------------------------------------------

fn has_protocol_verdicts(lines: &[Line]) -> bool {
    lines.iter().any(|l| {
        let t = trim_sp(&l.text);
        starts_with(t, b"[testoor ok ")
            || starts_with(t, b"[testoor fail ")
            || starts_with(t, b"[testoor stop ")
            || property::looks_like_line(t)
    })
}

fn ends_bracket(t: &[u8]) -> bool {
    t.last() == Some(&b']')
}

fn the_tour(stops: &mut Vec<RStop>, out: Option<(&mut Vec<Line>, f64)>) {
    stops.push(RStop { title: b"(the tour)".to_vec(), line: 1, claims: Vec::new() });
    if let Some((o, at)) = out {
        o.push(Line { text: b"(the tour)".to_vec(), at });
    }
}

/// A SELF-DESCRIBING tour (TESTOOR_PROTOCOL.md section 3) turned into the record a reader would have made and the lines
/// the judge already understands: [testoor stop T] opens a stop titled T, [testoor ok X] and [testoor fail X] are claims
/// with their verdict, [testoor plan N] announces claims the tour owes, [testoor route ID] is a route. One judge, any
/// language.
fn adopt_protocol(rec: &Record, lines: &[Line]) -> (Record, Vec<Line>) {
    let mut stops: Vec<RStop> = Vec::new();
    let mut routes: Vec<RRoute> = Vec::new();
    let mut out: Vec<Line> = Vec::new();
    let mut printed: i64 = 0;
    let mut plan: f64 = 0.0;
    for (idx, ln) in lines.iter().enumerate() {
        let i = pos_i(idx + 1);
        let t = trim_sp(&ln.text);
        let tn = len_i(t);
        if starts_with(t, b"[testoor stop ") && ends_bracket(t) {
            // the title, the claim and the route are trimmed as the judge trims them
            let title = trim_sp(sub(t, 15, tn - 15)).to_vec();
            stops.push(RStop { title: title.clone(), line: i, claims: Vec::new() });
            out.push(Line { text: title, at: ln.at });
        } else if (starts_with(t, b"[testoor ok ") || starts_with(t, b"[testoor fail ")) && ends_bracket(t) {
            let ok = starts_with(t, b"[testoor ok ");
            let text = trim_sp(if ok { sub(t, 13, tn - 13) } else { sub(t, 15, tn - 15) }).to_vec();
            if stops.is_empty() {
                the_tour(&mut stops, Some((&mut out, ln.at)));
            }
            let mut shown = if ok { b"  [OK] ".to_vec() } else { b"  [FAIL] ".to_vec() };
            shown.extend_from_slice(&text);
            if let Some(st) = stops.last_mut() {
                st.claims.push(RClaim { line: i, kind: b"sees".to_vec(), claim: text, want: Vec::new() });
            }
            printed += 1;
            out.push(Line { text: shown, at: ln.at });
        } else if let Some(pr) = property::parse_line(t) {
            // protocol 3 (V2): in a self-describing tour a property is a claim of the stop it is printed in
            let mut text = b"property ".to_vec();
            text.extend_from_slice(&pr.id);
            if stops.is_empty() {
                the_tour(&mut stops, Some((&mut out, ln.at)));
            }
            let mut shown = if pr.held { b"  [OK] ".to_vec() } else { b"  [FAIL] ".to_vec() };
            shown.extend_from_slice(&text);
            if let Some(st) = stops.last_mut() {
                st.claims.push(RClaim { line: i, kind: b"property".to_vec(), claim: text, want: Vec::new() });
            }
            printed += 1;
            out.push(Line { text: shown, at: ln.at });
        } else if starts_with(t, b"[testoor route ") && ends_bracket(t) {
            let stop = stops.last().map_or_else(Vec::new, |s| s.title.clone());
            routes.push(RRoute { item: trim_sp(sub(t, 16, tn - 16)).to_vec(), stop, line: i });
        } else if starts_with(t, b"[testoor plan ") && ends_bracket(t) {
            // DEVIATION: the reference raises R41 on a plan that is not a number; the core ignores the number
            if let Some(n) = text::parse_number(sub(t, 15, tn - 15)) {
                plan = n;
            }
            out.push(ln.clone());
        } else {
            out.push(ln.clone());
        }
    }
    // the claims a tour announced and never printed (a million at most)
    // printed counts lines, far below 2^53: the nearest double is the count itself, as the Zig's @floatFromInt gives it
    if plan > printed as f64 {
        if stops.is_empty() {
            the_tour(&mut stops, None);
        }
        let last = stz_seam::exact_i64(plan.floor().min(1.0e6)).unwrap_or(0);
        let mut k = printed + 1;
        while k <= last {
            let mut text = b"(planned claim ".to_vec();
            text.extend_from_slice(k.to_string().as_bytes());
            text.push(b')');
            if let Some(st) = stops.last_mut() {
                st.claims.push(RClaim { line: 0, kind: b"sees".to_vec(), claim: text, want: Vec::new() });
            }
            k += 1;
        }
    }
    if stops.is_empty() {
        the_tour(&mut stops, None);
    }
    (Record { file: rec.file.clone(), dialect: b"protocol".to_vec(), asserts: 1, stops, routes }, out)
}

// ---- THE VERDICT ----------------------------------------------------------------------------------------------------

/// The whole judgement of ONE walked tour. `seed` is the seed the child was handed; a seed the tour printed wins.
pub fn verdict(rec: &Record, lines: &[Line], meta: &Meta) -> Tour {
    if meta.unreadable {
        // the reader could not read the file: nothing ran, nothing is claimed
        let mut run = judge_only(rec, &[], b"unreadable", -1, 0.0, b"");
        run.end = b"unreadable".to_vec();
        return Tour {
            file: rec.file.clone(),
            dialect: rec.dialect.clone(),
            run,
            flaky: false,
            weather: Vec::new(),
            controls: Controls::default(),
            routes: rec.routes.clone(),
            nodes: Vec::new(),
            properties: Vec::new(),
        };
    }
    let end = ending_of(lines, &meta.stderr, meta.exit, meta.hung, &meta.face);
    // a self-describing tour has no static record: build it from what it said
    let adopted = if eq(&rec.dialect, b"protocol") || (rec.asserts == 0 && has_protocol_verdicts(lines)) {
        Some(adopt_protocol(rec, lines))
    } else {
        None
    };
    let (r, ls): (&Record, &[Line]) = match &adopted {
        Some((r, l)) => (r, l),
        None => (rec, lines),
    };
    let only: &[u8] = if eq(&r.dialect, b"narrated") { &meta.face.verdicts } else { b"" };
    let mut run = judge_only(r, ls, &end, meta.exit, meta.wall_ms, only);
    // the seed the child walked with: the runner's, unless the tour printed its own
    run.seed = meta.seed;
    run.first_output_ms = meta.first_output_ms;
    let mut weather = Vec::new();
    let mut hits: Vec<Hit> = Vec::new();
    let mut controls = Controls::default();
    let mut props = Vec::new();
    // the lines as the child printed them: adoption turns a property line into its verdict, and node, seed and weather
    // lines pass through it unchanged
    for ln in lines {
        let t = trim_sp(&ln.text);
        let tn = len_i(t);
        if starts_with(t, b"[testoor property ") {
            // protocol 3 (V2): every tour keeps its property lines; a malformed one stays ordinary output
            if let Some(pr) = property::parse_line(t) {
                props.push(pr);
            }
        } else if starts_with(t, b"[testoor node ") {
            // protocol 2; a line whose count is malformed is ignored and stays ordinary output
            if let Some(h) = graph::parse_node_line(t) {
                hits.push(h);
            }
        } else if starts_with(t, b"[testoor seed ") {
            // DEVIATION: the reference raises R41 on a seed that is not a number
            if let Some(n) = text::parse_number(sub(t, 15, tn - 15)) {
                run.seed = Some(n);
                controls.seed = true;
            }
        } else if starts_with(t, b"[testoor clock ") && t.len() > 16 && t.last() == Some(&b']') {
            controls.clock = trim_sp(sub(t, 16, tn - 16)).to_vec();
        } else if starts_with(t, b"[testoor weather ") && !starts_with(t, b"[testoor weather fired ") {
            weather.push(sub(t, 18, tn - 18).to_vec());
        }
    }
    let nodes = graph::node_evidence(meta.graph.as_ref(), &hits, &meta.names);
    Tour {
        file: r.file.clone(),
        dialect: r.dialect.clone(),
        run,
        flaky: false,
        weather,
        controls,
        routes: r.routes.clone(),
        nodes,
        properties: props,
    }
}

// ---- reading the request --------------------------------------------------------------------------------------------

/// A field the request does not carry: the Zig's error.BadRequest.
pub struct Missing;

fn need<'a>(v: Value<'a>, key: &[u8]) -> Result<Value<'a>, Missing> {
    v.get(key).ok_or(Missing)
}

pub fn record_from_value(v: Value) -> Result<Record, Missing> {
    let mut stops = Vec::new();
    for sv in need(v, b"stops")?.items() {
        let mut claims = Vec::new();
        for cv in need(sv, b"claims")?.items() {
            claims.push(RClaim {
                line: need(cv, b"line")?.int_(),
                kind: need(cv, b"kind")?.str_().to_vec(),
                claim: need(cv, b"claim")?.str_().to_vec(),
                want: need(cv, b"want")?.str_().to_vec(),
            });
        }
        stops.push(RStop { title: need(sv, b"title")?.str_().to_vec(), line: need(sv, b"line")?.int_(), claims });
    }
    let mut routes = Vec::new();
    for rv in need(v, b"routes")?.items() {
        routes.push(RRoute {
            item: need(rv, b"item")?.str_().to_vec(),
            stop: need(rv, b"stop")?.str_().to_vec(),
            line: need(rv, b"line")?.int_(),
        });
    }
    Ok(Record {
        file: need(v, b"file")?.str_().to_vec(),
        dialect: need(v, b"dialect")?.str_().to_vec(),
        asserts: need(v, b"asserts")?.int_(),
        stops,
        routes,
    })
}

pub fn meta_from_value<'a>(v: Value<'a>) -> Result<Meta<'a>, Missing> {
    let mut face = Face::default();
    if let Some(f) = v.get(b"face") {
        if let Some(ig) = f.get(b"ignore") {
            face.ignore = ig.str_().to_vec();
        }
        if let Some(vd) = f.get(b"verdicts") {
            face.verdicts = vd.str_().to_vec();
        }
        if let Some(dv) = f.get(b"detail") {
            face.detail = dv.items().into_iter().map(|d| d.str_().to_vec()).collect();
        }
        if let Some(ev) = f.get(b"endings") {
            for e in ev.items() {
                let pair = e.items();
                if pair.len() >= 2 {
                    face.endings.push(Ending { text: pair[0].str_().to_vec(), ending: pair[1].str_().to_vec() });
                }
            }
        }
    }
    Ok(Meta {
        exit: need(v, b"exit")?.int_(),
        hung: need(v, b"hung")?.truthy(),
        stderr: need(v, b"stderr")?.str_().to_vec(),
        wall_ms: need(v, b"wall_ms")?.num_(),
        seed: v.get(b"seed").and_then(|s| s.num()),
        unreadable: v.get(b"unreadable").is_some_and(|u| u.truthy()),
        face,
        first_output_ms: v.get(b"first_output_ms").and_then(|f| f.num()),
        graph: None,
        names: Vec::new(),
    })
}

/// A line of the output that has no numeric arrival time: the Zig's error.BadOutputLine.
pub struct BadOutputLine;

/// output.txt: "<ms><TAB><text>" per line, carriage returns removed first, a line with no TAB skipped. DEVIATION (the
/// Zig's): a first field that is not a number is an error here, where the reference would raise.
pub fn lines_from_text(text: &[u8]) -> Result<Vec<Line>, BadOutputLine> {
    let clean = text::remove_cr(text);
    let mut out = Vec::new();
    for row in text::split_lines(&clean) {
        let tab = find(row, b"\t");
        if tab == 0 {
            continue;
        }
        let ti = pos_i(tab);
        let ms = text::parse_number(sub(row, 1, ti - 1)).ok_or(BadOutputLine)?;
        let rest = sub(row, ti + 1, len_i(row) - ti);
        out.push(Line { text: rest.to_vec(), at: ms / 1000.0 });
    }
    Ok(out)
}

/// the live form: an array of [text, arrival in milliseconds] pairs, which keeps a carriage return that sits inside a
/// line, where the text form removes it
pub fn lines_from_value(v: Value) -> Result<Vec<Line>, BadOutputLine> {
    let mut out = Vec::new();
    for pair in v.items() {
        let p = pair.items();
        if p.len() < 2 {
            return Err(BadOutputLine);
        }
        out.push(Line { text: p[0].str_().to_vec(), at: p[1].num_() / 1000.0 });
    }
    Ok(out)
}
