//! The text-in, text-out surface, ported from `engine/src/testoor_api.zig` at stzlib 9f08c4dec: a request is a JSON
//! document, an answer is the bytes the reference would have written. Unit T1 carries the route join's two calls, unit
//! T2 the property's operations, unit T3 the impact record, unit T4 the verdict, unit T5 the run's
//! record, prose and exit code and a tour's prose.

use crate::diff;
use crate::evidence;
use crate::graph::{self, NodeEv, TourNames};
use crate::json::{self, Value};
use crate::logbook;
use crate::property;
use crate::verdict::{self, Claim, RRoute, Run, State, Stop, Tour};
use crate::routes::{self, Finding, Item, Map, Untouched, Walk};
use crate::text::Buf;

/// Why a request is refused, with the text ring_bridge_testoor.zig's `raise` gives each.
#[derive(Debug)]
pub enum Error {
    BadRequest,
    BadJson,
    BadDomain,
    OutOfMemory,
    BadOutputLine,
}

impl Error {
    pub fn message(&self) -> String {
        String::from(match self {
            Error::BadRequest => "Testoor: the request is missing a field the core reads",
            Error::BadJson => "Testoor: the request is not a JSON document",
            Error::BadDomain => "Testoor: the domain cannot be read, or the input is not one of its values",
            Error::OutOfMemory => "Testoor: out of memory",
            Error::BadOutputLine => "Testoor: a line of the tour's output has no numeric arrival time",
        })
    }
}

impl From<json::BadJson> for Error {
    fn from(_: json::BadJson) -> Error {
        Error::BadJson
    }
}

fn field<'a>(v: Value<'a>, key: &[u8]) -> Result<Value<'a>, Error> {
    v.get(key).ok_or(Error::BadRequest)
}

/// {"items":[{id,status,line,label}],"walks":[{id,file,stop,line}],"untouched":[{class,line,method,file}],
///  "court":[{rule,severity,where,message}]} -- what the face read and what its court said
fn read_routes(request: &[u8]) -> Result<Map, Error> {
    let doc = json::parse(request)?;
    let req = doc.root();
    let mut m = Map::default();
    if let Some(v) = req.get(b"items") {
        for x in v.items() {
            m.items.push(Item {
                id: field(x, b"id")?.str_().to_vec(),
                status: field(x, b"status")?.str_().to_vec(),
                line: field(x, b"line")?.int_(),
                label: field(x, b"label")?.str_().to_vec(),
            });
        }
    }
    if let Some(v) = req.get(b"walks") {
        for x in v.items() {
            m.walks.push(Walk {
                id: field(x, b"id")?.str_().to_vec(),
                file: field(x, b"file")?.str_().to_vec(),
                stop: field(x, b"stop")?.str_().to_vec(),
                line: field(x, b"line")?.int_(),
            });
        }
    }
    if let Some(v) = req.get(b"untouched") {
        for x in v.items() {
            m.untouched.push(Untouched {
                class: field(x, b"class")?.str_().to_vec(),
                line: field(x, b"line")?.int_(),
                method: field(x, b"method")?.str_().to_vec(),
                file: field(x, b"file")?.str_().to_vec(),
            });
        }
    }
    if let Some(v) = req.get(b"court") {
        for x in v.items() {
            m.court.push(Finding {
                rule: field(x, b"rule")?.str_().to_vec(),
                severity: field(x, b"severity")?.str_().to_vec(),
                where_: field(x, b"where")?.str_().to_vec(),
                message: field(x, b"message")?.str_().to_vec(),
            });
        }
    }
    Ok(m)
}

pub fn routes_json(request: &[u8]) -> Result<Vec<u8>, Error> {
    let m = read_routes(request)?;
    let mut b = Buf::new();
    routes::json(&mut b, &m);
    Ok(b.done())
}

/// The three operations a face asks of a property (protocol 3 section 4): the inputs of a domain, the candidates that
/// shrink a failing input, and the canonical line of a record. {"op":"inputs"|"shrink"|"line", ...} in, JSON or a
/// line out.
pub fn property_json(request: &[u8]) -> Result<Vec<u8>, Error> {
    let doc = json::parse(request)?;
    property::op(doc.root()).map_err(|e| match e {
        property::OpError::BadRequest => Error::BadRequest,
        property::OpError::BadDomain => Error::BadDomain,
        property::OpError::OutOfMemory => Error::OutOfMemory,
    })
}

/// the texts of an array, each as `str_` reads it ("" for one that is no text); none for a missing key or no array
fn strings<'a>(v: Option<Value<'a>>) -> Vec<&'a [u8]> {
    v.map_or_else(Vec::new, |x| x.items().into_iter().map(|s| s.str_()).collect())
}

fn text_or_empty<'a>(v: Value<'a>, key: &[u8]) -> &'a [u8] {
    v.get(key).map_or(&b""[..], |x| x.str_())
}

impl From<verdict::Missing> for Error {
    fn from(_: verdict::Missing) -> Error {
        Error::BadRequest
    }
}

impl From<verdict::BadOutputLine> for Error {
    fn from(_: verdict::BadOutputLine) -> Error {
        Error::BadOutputLine
    }
}

/// The judgement of one walked tour: {"record":<tour record>,"output":"<ms TAB text per line>" or [[text, ms]...],
/// "meta":<walk facts>}, and with protocol 2 a "graph" and the "names" the tour's source mentions -> the tour as the
/// logbook writes it; with "detail":1 each stop also says the milliseconds it opened and closed at.
pub fn verdict_json(request: &[u8]) -> Result<Vec<u8>, Error> {
    let doc = json::parse(request)?;
    let req = doc.root();
    let rec = verdict::record_from_value(field(req, b"record")?)?;
    let mut meta = verdict::meta_from_value(field(req, b"meta")?)?;
    if let Some(gv) = req.get(b"graph") {
        meta.graph = Some(graph::from_value(gv));
    }
    if let Some(nv) = req.get(b"names") {
        meta.names = strings(Some(nv));
    }
    let out_v = field(req, b"output")?;
    let lines = match out_v.arr() {
        Some(_) => verdict::lines_from_value(out_v)?,
        None => verdict::lines_from_text(out_v.str_())?,
    };
    let tour = verdict::verdict(&rec, &lines, &meta);
    let detail = req.get(b"detail").is_some_and(|d| d.truthy());
    let mut b = Buf::new();
    logbook::tour_json_detail(&mut b, &tour, detail);
    if b.len() > property::ANSWER_MAX {
        return Err(Error::OutOfMemory);
    }
    Ok(b.done())
}

fn fits(b: Buf) -> Result<Vec<u8>, Error> {
    if b.len() > property::ANSWER_MAX { Err(Error::OutOfMemory) } else { Ok(b.done()) }
}

/// a tour as the logbook writes it, read back (what testoor_api.zig tourFromValue reads of it, and nothing more: a
/// tour's `unperceived` count, its controls and its claims' `perceive` are not read)
pub fn tour_from_value(v: Value) -> Result<Tour, Error> {
    let mut stops = Vec::new();
    for sv in field(v, b"stops")?.items() {
        let mut st = Stop::new(field(sv, b"title")?.str_().to_vec(), field(sv, b"line")?.int_());
        st.state = State::from_name(field(sv, b"state")?.str_());
        st.wall_ms = field(sv, b"wall_ms")?.num_();
        for cv in field(sv, b"claims")?.items() {
            st.claims.push(Claim {
                claim: field(cv, b"claim")?.str_().to_vec(),
                kind: field(cv, b"kind")?.str_().to_vec(),
                line: field(cv, b"line")?.int_(),
                want: Vec::new(),
                state: State::from_name(field(cv, b"state")?.str_()),
                perceived: None,
                got: Vec::new(),
            });
        }
        stops.push(st);
    }
    let mut routes = Vec::new();
    for rv in field(v, b"routes")?.items() {
        routes.push(RRoute {
            item: field(rv, b"item")?.str_().to_vec(),
            stop: field(rv, b"stop")?.str_().to_vec(),
            line: field(rv, b"line")?.int_(),
        });
    }
    let mut nodes = Vec::new();
    if let Some(nv) = v.get(b"nodes") {
        for n in nv.items() {
            nodes.push(NodeEv {
                id: field(n, b"id")?.str_().to_vec(),
                evidence: field(n, b"evidence")?.str_().to_vec(),
                hits: field(n, b"hits")?.int_(),
            });
        }
    }
    let properties = v.get(b"properties").map_or_else(Vec::new, |pv| {
        pv.items().into_iter().filter_map(property::from_value).map(|r| property::summarize(&r)).collect()
    });
    let weather = field(v, b"weather")?.items().into_iter().map(|w| w.str_().to_vec()).collect();
    let seed = field(v, b"seed")?.num();
    Ok(Tour {
        file: field(v, b"file")?.str_().to_vec(),
        dialect: field(v, b"dialect")?.str_().to_vec(),
        flaky: field(v, b"flaky")?.truthy(),
        weather,
        controls: verdict::Controls::default(),
        routes,
        nodes,
        properties,
        run: Run {
            end: field(v, b"end")?.str_().to_vec(),
            exit: field(v, b"exit")?.int_(),
            wall_ms: field(v, b"wall_ms")?.num_(),
            seed,
            first_output_ms: v.get(b"first_output_ms").and_then(|f| f.num()),
            state: State::from_name(field(v, b"state")?.str_()),
            kept: field(v, b"kept")?.int_(),
            diverged: field(v, b"diverged")?.int_(),
            unreached: field(v, b"unreached")?.int_(),
            unjudged: field(v, b"unjudged")?.int_(),
            unperceived: 0,
            stops,
        },
    })
}

/// {"run":<settings>,"tours":[<tour as the logbook writes it>...]}
fn read_run(request: &[u8]) -> Result<(logbook::Settings, Vec<Tour>), Error> {
    let doc = json::parse(request)?;
    let req = doc.root();
    let rv = field(req, b"run")?;
    let mut st = logbook::Settings::default();
    let text = |key: &[u8]| rv.get(key).map(|x| x.str_().to_vec());
    if let Some(x) = text(b"by") {
        st.by = x;
    }
    if let Some(x) = text(b"root") {
        st.root = x;
    }
    if let Some(x) = text(b"topic") {
        st.topic = x;
    }
    if let Some(x) = text(b"subject") {
        st.subject = x;
    }
    if let Some(x) = text(b"refusal") {
        st.refusal = x;
    }
    if let Some(x) = rv.get(b"seed") {
        st.seed = x.num_();
    }
    if let Some(x) = rv.get(b"repeat") {
        st.repeat = x.num_();
    }
    if let Some(x) = rv.get(b"timeout_ms") {
        st.timeout_ms = x.num_();
    }
    if let Some(x) = rv.get(b"start_ms") {
        st.start_ms = x.num_();
    }
    if let Some(gv) = rv.get(b"graph") {
        st.graph = Some(logbook::GraphSettings {
            complete: gv.get(b"complete").is_none_or(|x| x.truthy()),
            why: gv.get(b"why").map_or_else(Vec::new, |x| x.str_().to_vec()),
            owned: gv.get(b"owned").map_or(0, |x| x.int_()),
        });
    }
    if let Some(ev) = rv.get(b"evidence") {
        st.evidence = Some(evidence::from_value(ev));
    }
    if let Some(x) = rv.get(b"ladder") {
        st.ladder = x.truthy();
    }
    if let Some(x) = rv.get(b"impact") {
        st.impact = Some(evidence::impact_from_value(x));
    }
    st.skipped = strings(rv.get(b"skipped")).into_iter().map(<[u8]>::to_vec).collect();
    st.topics_skipped = strings(rv.get(b"topics_skipped")).into_iter().map(<[u8]>::to_vec).collect();
    let mut tours = Vec::new();
    if let Some(tv) = req.get(b"tours") {
        for t in tv.items() {
            tours.push(tour_from_value(t)?);
        }
    }
    Ok((st, tours))
}

/// the run as the logbook writes it
pub fn run_json(request: &[u8]) -> Result<Vec<u8>, Error> {
    let (st, tours) = read_run(request)?;
    let mut b = Buf::new();
    logbook::run_json(&mut b, &st, &tours);
    fits(b)
}

/// the run as a terminal shows it
pub fn run_prose(request: &[u8]) -> Result<Vec<u8>, Error> {
    let (st, tours) = read_run(request)?;
    let mut b = Buf::new();
    logbook::run_prose(&mut b, &st, &tours);
    fits(b)
}

/// the runner's exit code
pub fn run_exit(request: &[u8]) -> Result<i64, Error> {
    let (st, tours) = read_run(request)?;
    Ok(logbook::exit_code(&st, &tours))
}

/// one tour, as the logbook writes it, as a terminal shows it
pub fn tour_prose_json(tour_json: &[u8]) -> Result<Vec<u8>, Error> {
    let doc = json::parse(tour_json)?;
    let t = tour_from_value(doc.root())?;
    let mut b = Buf::new();
    logbook::tour_prose(&mut b, &t);
    fits(b)
}

/// The impact record (protocol 2 section 5) for a change: {"graph":<graph record>,"changed":[ids],
/// "tours":[{"file":..,"names":[..]}]}. A graph that is not complete selects every tour. With "diff" (and "root",
/// "repo", "texts", and each tour's "at"), the ids the diff's lines fall in join those named; with "protocol" 3 or more,
/// the reach is widened by the open nodes and the nodes they cap are listed.
pub fn impact_json(request: &[u8]) -> Result<Vec<u8>, Error> {
    let doc = json::parse(request)?;
    let req = doc.root();
    let g = graph::from_value(field(req, b"graph")?);
    let mut changed: Vec<Vec<u8>> = strings(req.get(b"changed")).into_iter().map(<[u8]>::to_vec).collect();
    let mut tours: Vec<TourNames> = Vec::new();
    let mut tours_at: Vec<diff::Tour> = Vec::new();
    if let Some(tv) = req.get(b"tours") {
        for t in tv.items() {
            let file = text_or_empty(t, b"file");
            tours.push(TourNames { file, names: strings(t.get(b"names")) });
            if let Some(x) = t.get(b"at") {
                tours_at.push(diff::Tour { file, at: x.str_() });
            }
        }
    }
    // a change read from a diff: the ids its lines fall in join those named
    let mut mapping: Option<diff::Mapping> = None;
    if let Some(dv) = req.get(b"diff") {
        let root = text_or_empty(req, b"root");
        let repo = text_or_empty(req, b"repo");
        // the files' texts after the change, where the caller gave them: which changed lines hold code
        let texts: Vec<diff::Text> = req.get(b"texts").map_or_else(Vec::new, |xv| {
            xv.items().into_iter().map(|x| diff::Text { path: text_or_empty(x, b"path"), text: text_or_empty(x, b"text") }).collect()
        });
        let m = diff::map(&g, &diff::parse(dv.str_()), root, repo, &tours_at, &texts);
        diff::join_changed(&g, &mut changed, &m.changed);
        mapping = Some(m);
    }
    let mut im = graph::impact(&g, changed.clone(), &tours);
    // protocol 3 (V4): the reach as ids, widened by the open nodes, and the nodes they cap
    if req.get(b"protocol").is_some_and(|pv| pv.int_() >= 3) {
        im.v3 = Some(graph::widened_reach(&g, &changed));
    }
    if let Some(m) = mapping {
        if !m.why.is_empty() {
            im.complete = false;
            let mut why = m.why.clone();
            if !im.why.is_empty() {
                why.extend_from_slice(b"; ");
                why.extend_from_slice(&im.why);
            }
            im.why = why;
        }
        // in the tours' order: a tour is selected when the reach's names select it, when its own file changed, or when
        // the record is not complete
        let mut selected = Vec::new();
        let mut skipped = Vec::new();
        for t in &tours {
            let hit = !im.complete
                || im.selected.iter().any(|x| x.as_slice() == t.file)
                || m.summary.touched.iter().any(|x| x.as_slice() == t.file);
            if hit {
                selected.push(t.file.to_vec());
            } else {
                skipped.push(t.file.to_vec());
            }
        }
        im.selected = selected;
        im.skipped = skipped;
        im.diff = Some(m.summary);
    }
    let mut b = Buf::new();
    graph::impact_json(&mut b, &im);
    if b.len() > property::ANSWER_MAX {
        return Err(Error::OutOfMemory);
    }
    Ok(b.done())
}

pub fn routes_prose(request: &[u8]) -> Result<Vec<u8>, Error> {
    let m = read_routes(request)?;
    let mut b = Buf::new();
    routes::prose(&mut b, &m);
    Ok(b.done())
}
