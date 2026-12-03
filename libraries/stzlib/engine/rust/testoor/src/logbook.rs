//! The logbook's record of ONE tour, ported from `engine/src/testoor_logbook.zig` at stzlib 9f08c4dec (tourJson,
//! tourJsonDetail and tourJsonIn; the run's record, prose and exit code come with unit T5). Key order is the Ring
//! reference's (`TestoorLogbookKeys()`), strings carry the five escapes, and numbers print as Ring prints them.
//!
//! The one difference from the Zig column: with `detail`, a stop's opened and closed milliseconds are written as an
//! integer by a cast that stops the host when the value is past i64 (an output line timed past 9.2e18 ms, or at an
//! overflowing time); such a value is written here as the logbook writes every other number (fmtNum).

use crate::text::Buf;
use crate::verdict::{Run, Tour};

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
fn mention_word(word: &'static [u8], v3: bool) -> &'static [u8] {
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
            b.js(mention_word(nd.evidence, v3));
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
            b.s(pr);
        }
        b.c(b']');
    }
    b.c(b'}');
}
