//! Testoor core (roadmap P3, TESTOOR_ZIG_CORE.md): the judge, the promises, the logbook.
//! Nothing here imports Ring; `zig test` runs it with no virtual machine. The Ring face
//! reaches it through ring_bridge_testoor.zig.

pub const text = @import("testoor_text.zig");
pub const json = @import("testoor_json.zig");
pub const promises = @import("testoor_promises.zig");
pub const verdict = @import("testoor_verdict.zig");
pub const logbook = @import("testoor_logbook.zig");
pub const api = @import("testoor_api.zig");
pub const clock = @import("testoor_clock.zig");
pub const graph = @import("testoor_graph.zig");
pub const routes = @import("testoor_routes.zig");
pub const counters = @import("testoor_counters.zig");
pub const walk = @import("testoor_walk.zig");
pub const evidence = @import("testoor_evidence.zig");
pub const runner = @import("testoor_runner.zig");
pub const ladder = @import("testoor_ladder.zig");
pub const domain = @import("testoor_domain.zig");
pub const property = @import("testoor_property.zig");
pub const reader = @import("testoor_reader.zig");
pub const harograph = @import("testoor_harograph.zig");
pub const probe = @import("testoor_probe.zig");
pub const report = @import("testoor_report.zig");
pub const diff = @import("testoor_diff.zig");
pub const recall = @import("testoor_recall.zig");
pub const mutant = @import("testoor_mutant.zig");
pub const excursion = @import("testoor_excursion.zig");
pub const perception = @import("testoor_perception.zig");
pub const inherit = @import("testoor_inherit.zig");
pub const explain = @import("testoor_explain.zig");
pub const propose = @import("testoor_propose.zig");
pub const exhaust = @import("testoor_exhaust.zig");
pub const cases = @import("testoor_cases.zig");
pub const varies = @import("testoor_varies.zig");
pub const golden = @import("testoor_golden.zig");
pub const gate = @import("testoor_gate.zig");

test {
    _ = mutant;
    _ = excursion;
    _ = perception;
    _ = inherit;
    _ = explain;
    _ = propose;
    _ = exhaust;
    _ = cases;
    _ = varies;
    _ = golden;
    _ = gate;
    _ = ladder;
    _ = domain;
    _ = property;
    _ = reader;
    _ = harograph;
    _ = probe;
    _ = report;
    _ = diff;
    _ = recall;
    _ = clock;
    _ = graph;
    _ = routes;
    _ = counters;
    _ = walk;
    _ = evidence;
    _ = runner;
    _ = text;
    _ = json;
    _ = promises;
    _ = verdict;
    _ = logbook;
    _ = api;
    _ = @import("testoor_golden_test.zig");
}
