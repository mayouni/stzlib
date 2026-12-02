//! The Ring-ABI bridge of stz_logic (tier 1): a program handle, the court, the run, and what it derived.
//! Function prefix: StzEngineLogic*. Every refusal is a number (0 = accepted) plus a named reason
//! (StzEngineLogicError); see logic.zig for the list of reasons.

const std = @import("std");
const logic = @import("logic.zig");
const R = @import("ring_api.zig");
const Program = logic.Program;

const gpa = std.heap.c_allocator;
const rn = R.ring_vm_api_retnumber;

fn prog(p: *anyopaque) ?*Program {
    const raw = R.getHandleOrRaise(p, 1, "logic program") orelse return null;
    const pr: *Program = @ptrCast(@alignCast(raw));
    if (pr.magic != logic.MAGIC) {
        R.ring_vm_error(p, "This handle is not a logic program.");
        return null;
    }
    return pr;
}

fn str(p: *anyopaque, n: c_int) []const u8 {
    if (R.ring_vm_api_isstring(p, n) == 0) return "";
    const s = R.ring_vm_api_getstring(p, n);
    return s[0..R.ring_vm_api_getstringsize(p, n)];
}

fn retText(p: *anyopaque, s: []const u8) void {
    R.ring_vm_api_retstring2(p, s.ptr, @intCast(s.len));
}

/// the strings of a list argument; non-strings read as numbers written as text
fn strList(p: *anyopaque, n: c_int, out: *std.ArrayListUnmanaged([]const u8), arena: std.mem.Allocator) bool {
    const lst = R.gl(p, n) orelse return false;
    const len: usize = @intCast(R.ringListSize(lst));
    for (0..len) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse return false;
        if (R.ringItemStringPtr(item)) |sp| {
            out.append(arena, sp[0..R.ringItemStringSize(item)]) catch return false;
        } else {
            const v = R.ring_item_getnumber(item);
            const t = numText(arena, v) catch return false;
            out.append(arena, t) catch return false;
        }
    }
    return true;
}

fn numText(a: std.mem.Allocator, v: f64) ![]const u8 {
    if (@floor(v) == v and @abs(v) < 9.0e15) return std.fmt.allocPrint(a, "{d}", .{@as(i64, @intFromFloat(v))});
    return std.fmt.allocPrint(a, "{d}", .{v});
}

// () -> handle
fn ring_New(p: *anyopaque) callconv(.c) void {
    R.retHandle(p, @ptrCast(logic.stz_logic_new()));
}

// (h) -> nothing
fn ring_Free(p: *anyopaque) callconv(.c) void {
    const raw = R.releaseHandle(p, 1) orelse return;
    const pr: *Program = @ptrCast(@alignCast(raw));
    pr.destroy();
}

// (h, text) -> 0 accepted, else the refusal's number
fn ring_Load(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(pr.load(str(p, 2)))));
}

// (h, text) -> the court alone: 0 or the refusal's number; nothing is kept
fn ring_Check(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(pr.check(str(p, 2)))));
}

// (h, pred, arity, [ values... ]) -> 0 or the refusal's number; n * arity values in tuple order
fn ring_AddFacts(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return rn(p, -1);
    var arena = std.heap.ArenaAllocator.init(gpa);
    defer arena.deinit();
    var vals = std.ArrayListUnmanaged([]const u8){};
    if (!strList(p, 4, &vals, arena.allocator())) return rn(p, @floatFromInt(@intFromEnum(logic.Code.syntax)));
    const ar = R.ring_vm_api_getnumber(p, 3);
    if (!(ar >= 0) or ar > 1000) return rn(p, @floatFromInt(@intFromEnum(logic.Code.arity_limit)));
    rn(p, @floatFromInt(@intFromEnum(pr.addFacts(str(p, 2), @intFromFloat(ar), vals.items))));
}

// (h, n) -> 0 or LOGIC-BUDGET-UNREADABLE's number
fn ring_SetBudget(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return rn(p, -1);
    if (R.ring_vm_api_isnumber(p, 2) == 0) {
        _ = pr.setBudget(-1);
        return rn(p, @floatFromInt(@intFromEnum(logic.Code.budget_unreadable)));
    }
    rn(p, @floatFromInt(@intFromEnum(pr.setBudget(R.ring_vm_api_getnumber(p, 2)))));
}

// (h, 0|1)
fn ring_SetProvenance(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return;
    logic.stz_logic_set_provenance(pr, @intFromFloat(R.ring_vm_api_getnumber(p, 2)));
}

// (h) -> 0 reached the fixed point, else the refusal's number (LOGIC-BUDGET-EXCEEDED)
fn ring_Run(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(pr.run())));
}

// (h) -> the last refusal, "CODE line N: why", or ""
fn ring_Error(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return retText(p, "");
    retText(p, pr.errorText());
}

// (n) -> the name of a refusal number, "" for 0
fn ring_CodeName(p: *anyopaque) callconv(.c) void {
    const v = R.ring_vm_api_getnumber(p, 1);
    const max = @typeInfo(logic.Code).@"enum".fields.len;
    if (!(v >= 0) or v >= @as(f64, @floatFromInt(max))) return retText(p, "");
    const c: logic.Code = @enumFromInt(@as(u8, @intFromFloat(v)));
    retText(p, c.name());
}

// (h, pred) -> the facts of pred, a list of lists of texts, in the order they were found
fn ring_Facts(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const pr = prog(p) orelse return R.ring_vm_api_retlist(p, out);
    const rid = pr.relmap.get(str(p, 2)) orelse return R.ring_vm_api_retlist(p, out);
    const r = pr.rels.items[rid];
    var i: u32 = 0;
    while (i < r.count) : (i += 1) {
        const row = R.ring_list_newlist(out) orelse break;
        for (r.data.items[i * r.arity .. (i + 1) * r.arity]) |s| {
            const t = pr.syms.items[s];
            R.ring_list_addstring2(row, t.ptr, @intCast(t.len));
        }
    }
    R.ring_vm_api_retlist(p, out);
}

// (h, pred) -> how many facts pred holds
fn ring_Count(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return rn(p, 0);
    rn(p, @floatFromInt(pr.countOf(str(p, 2))));
}

// (h, pred, [ args ]) -> 1 if the fact is held
fn ring_Has(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return rn(p, 0);
    var arena = std.heap.ArenaAllocator.init(gpa);
    defer arena.deinit();
    var args = std.ArrayListUnmanaged([]const u8){};
    if (!strList(p, 3, &args, arena.allocator())) return rn(p, 0);
    rn(p, if (pr.has(str(p, 2), args.items)) 1 else 0);
}

// (h, pred, [ args ]) -> the proof: a list of [ depth, fact, how ], how = "given", "rule N: text" or "shown above";
// [] when the fact is not held
fn ring_Proof(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const pr = prog(p) orelse return R.ring_vm_api_retlist(p, out);
    var arena = std.heap.ArenaAllocator.init(gpa);
    defer arena.deinit();
    var args = std.ArrayListUnmanaged([]const u8){};
    if (!strList(p, 3, &args, arena.allocator())) return R.ring_vm_api_retlist(p, out);
    const ref = pr.findFact(str(p, 2), args.items) orelse return R.ring_vm_api_retlist(p, out);
    var text = std.ArrayListUnmanaged(u8){};
    defer text.deinit(pr.a);
    _ = logic.proofLines(pr, ref, &text, 10_000) catch return R.ring_vm_api_retlist(p, out);
    var it = std.mem.splitScalar(u8, text.items, '\n');
    while (it.next()) |line| {
        if (line.len == 0) continue;
        var parts = std.mem.splitScalar(u8, line, '|');
        const d = parts.next() orelse continue;
        const f = parts.next() orelse continue;
        const how = parts.rest();
        const row = R.ring_list_newlist(out) orelse break;
        R.ring_list_adddouble(row, @floatFromInt(std.fmt.parseInt(u32, d, 10) catch 0));
        R.ring_list_addstring2(row, f.ptr, @intCast(f.len));
        R.ring_list_addstring2(row, how.ptr, @intCast(how.len));
    }
    R.ring_vm_api_retlist(p, out);
}

// (h, name) -> one figure of the program or its last run:
//   rounds strata firings derived facts given rules budget budgetdeclared provenance ran runns peakbytes bytes
fn ring_Stat(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return rn(p, -1);
    const n = str(p, 2);
    const eq = std.ascii.eqlIgnoreCase;
    var v: f64 = -1;
    if (eq(n, "rounds")) v = @floatFromInt(pr.rounds) else if (eq(n, "strata")) v = @floatFromInt(pr.strata) else if (eq(n, "firings")) v = @floatFromInt(pr.firings) else if (eq(n, "derived")) v = @floatFromInt(pr.derived) else if (eq(n, "facts")) {
        var t: u64 = 0;
        for (pr.rels.items) |r| t += r.count;
        v = @floatFromInt(t);
    } else if (eq(n, "given")) {
        var t: u64 = 0;
        for (pr.rels.items) |r| t += r.nbase;
        v = @floatFromInt(t);
    } else if (eq(n, "rules")) v = @floatFromInt(pr.rules.items.len) else if (eq(n, "budget")) v = @floatFromInt(pr.budget) else if (eq(n, "budgetdeclared")) v = if (pr.budget_declared) 1 else 0 else if (eq(n, "provenance")) v = if (pr.provenance) 1 else 0 else if (eq(n, "ran")) v = if (pr.ran) 1 else 0 else if (eq(n, "runns")) v = @floatFromInt(pr.run_ns) else if (eq(n, "peakbytes")) v = @floatFromInt(pr.counting.peak) else if (eq(n, "bytes")) v = @floatFromInt(pr.counting.now);
    rn(p, v);
}

// (h) -> peak bytes start again from the bytes held now (to measure one run)
fn ring_ResetPeak(p: *anyopaque) callconv(.c) void {
    const pr = prog(p) orelse return;
    pr.counting.peak = pr.counting.now;
}

// (h) -> [ [ name, arity, count, rules ], ... ] for every predicate, in order of first use
fn ring_Predicates(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const pr = prog(p) orelse return R.ring_vm_api_retlist(p, out);
    for (pr.rels.items, 0..) |r, i| {
        const row = R.ring_list_newlist(out) orelse break;
        R.ring_list_addstring2(row, r.name.ptr, @intCast(r.name.len));
        R.ring_list_adddouble(row, @floatFromInt(r.arity));
        R.ring_list_adddouble(row, @floatFromInt(r.count));
        var nr: f64 = 0;
        for (pr.rules.items) |rl| if (rl.head_pred == i) {
            nr += 1;
        };
        R.ring_list_adddouble(row, nr);
    }
    R.ring_vm_api_retlist(p, out);
}

// (h) -> the rules, as written, in order (rule N of a proof is the Nth)
fn ring_Rules(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const pr = prog(p) orelse return R.ring_vm_api_retlist(p, out);
    for (pr.rules.items) |rl| R.ring_list_addstring2(out, rl.text.ptr, @intCast(rl.text.len));
    R.ring_vm_api_retlist(p, out);
}

// () -> the default fact budget
fn ring_DefaultBudget(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(logic.DEFAULT_BUDGET));
}

// ---------------------------------------------------------------- SAT (Kissat, R3)

const sat = @import("sat.zig");

fn satOf(p: *anyopaque) ?*sat.Sat {
    const raw = R.getHandleOrRaise(p, 1, "SAT problem") orelse return null;
    const s: *sat.Sat = @ptrCast(@alignCast(raw));
    if (s.magic != sat.MAGIC) {
        R.ring_vm_error(p, "This handle is not a SAT problem.");
        return null;
    }
    return s;
}

/// a list argument of numbers as literals; a number with no integer meaning reads as a literal past the limit
fn litList(p: *anyopaque, n: c_int, out: *std.ArrayListUnmanaged(i64)) bool {
    const lst = R.gl(p, n) orelse return false;
    const len: usize = @intCast(R.ringListSize(lst));
    out.ensureTotalCapacity(gpa, len) catch return false;
    for (0..len) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse return false;
        const v = R.ring_item_getnumber(item);
        if (@floor(v) != v or @abs(v) > 9.0e15) {
            out.appendAssumeCapacity(std.math.maxInt(i64));
        } else out.appendAssumeCapacity(@intFromFloat(v));
    }
    return true;
}

// () -> a SAT problem handle
fn ring_SatNew(p: *anyopaque) callconv(.c) void {
    R.retHandle(p, @ptrCast(sat.Sat.create(gpa)));
}

// (h) -> nothing
fn ring_SatFree(p: *anyopaque) callconv(.c) void {
    const s = satOf(p) orelse return;
    R.releaseParam(p, 1);
    s.destroy();
}

// (h, [ literals ]) -> 0 or a refusal's number: one clause
fn ring_SatAddClause(p: *anyopaque) callconv(.c) void {
    const s = satOf(p) orelse return rn(p, -1);
    var lits = std.ArrayListUnmanaged(i64){};
    defer lits.deinit(gpa);
    if (!litList(p, 2, &lits)) return rn(p, @floatFromInt(@intFromEnum(sat.Code.literal)));
    rn(p, @floatFromInt(@intFromEnum(s.addClause(lits.items))));
}

// (h, [ literals, 0, literals, 0, ... ]) -> 0 or a refusal's number: many clauses, each ended by 0 (DIMACS order)
fn ring_SatAddClauses(p: *anyopaque) callconv(.c) void {
    const s = satOf(p) orelse return rn(p, -1);
    var lits = std.ArrayListUnmanaged(i64){};
    defer lits.deinit(gpa);
    if (!litList(p, 2, &lits)) return rn(p, @floatFromInt(@intFromEnum(sat.Code.literal)));
    var start: usize = 0;
    for (lits.items, 0..) |l, i| if (l == 0) {
        const c = s.addClause(lits.items[start..i]);
        if (c != .none) return rn(p, @floatFromInt(@intFromEnum(c)));
        start = i + 1;
    };
    if (start != lits.items.len) return rn(p, @floatFromInt(@intFromEnum(s.addClause(lits.items[start..]))));
    rn(p, 0);
}

// (h, conflicts, ms) -> 10 satisfiable (the model checked), 20 unsatisfiable, 0 stopped by the budget, -1 refused
fn ring_SatSolve(p: *anyopaque) callconv(.c) void {
    const s = satOf(p) orelse return rn(p, -1);
    const c = R.ring_vm_api_getnumber(p, 2);
    const m = R.ring_vm_api_getnumber(p, 3);
    const conflicts: u32 = if (c >= 1 and c <= 4.0e9) @intFromFloat(c) else 0;
    const ms: u32 = if (m >= 1 and m <= 4.0e9) @intFromFloat(m) else 0;
    if (s.solve(conflicts, ms) != .none) return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(s.status)));
}

// (h, v) -> 1 true, -1 false, 0 no model
fn ring_SatValue(p: *anyopaque) callconv(.c) void {
    const s = satOf(p) orelse return rn(p, 0);
    const v = R.ring_vm_api_getnumber(p, 2);
    if (!(v >= 1) or v > 1.0e12) return rn(p, 0);
    rn(p, @floatFromInt(s.value(@intFromFloat(v))));
}

// (h) -> the model as signed literals, 1..variables: [ 1, -2, 3, ... ]; [] with no model
fn ring_SatModel(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const s = satOf(p) orelse return R.ring_vm_api_retlist(p, out);
    if (s.status == .sat) {
        var v: u32 = 1;
        while (v <= s.nvars) : (v += 1) R.ring_list_adddouble(out, @as(f64, @floatFromInt(v)) * @as(f64, @floatFromInt(s.model.items[v])));
    }
    R.ring_vm_api_retlist(p, out);
}

// (h, name) -> variables clauses literals status checked ns
fn ring_SatStat(p: *anyopaque) callconv(.c) void {
    const s = satOf(p) orelse return rn(p, -1);
    const n = str(p, 2);
    const eq = std.ascii.eqlIgnoreCase;
    var v: f64 = -1;
    if (eq(n, "variables")) {
        v = @floatFromInt(s.nvars);
    } else if (eq(n, "clauses")) {
        v = @floatFromInt(s.nclauses);
    } else if (eq(n, "literals")) {
        v = @floatFromInt(s.lits.items.len - s.nclauses);
    } else if (eq(n, "status")) {
        v = @floatFromInt(@intFromEnum(s.status));
    } else if (eq(n, "checked")) {
        v = if (s.checked) 1 else 0;
    } else if (eq(n, "ns")) {
        v = @floatFromInt(s.solve_ns);
    }
    rn(p, v);
}

// (h) -> the last refusal, "LOGIC-SAT-...: why", or ""
fn ring_SatError(p: *anyopaque) callconv(.c) void {
    const s = satOf(p) orelse return retText(p, "");
    retText(p, s.errorText());
}

// (n) -> the name of a SAT refusal number
fn ring_SatCodeName(p: *anyopaque) callconv(.c) void {
    const v = R.ring_vm_api_getnumber(p, 1);
    const max = @typeInfo(sat.Code).@"enum".fields.len;
    if (!(v >= 0) or v >= @as(f64, @floatFromInt(max))) return retText(p, "");
    retText(p, @as(sat.Code, @enumFromInt(@as(u8, @intFromFloat(v)))).name());
}

// () -> the vendored solver's version
fn ring_SatVersion(p: *anyopaque) callconv(.c) void {
    retText(p, sat.version());
}

// ---------------------------------------------------------------- tier 2: questions (R4)

const query = @import("query.zig");

fn qOf(p: *anyopaque) ?*query.Db {
    const raw = R.getHandleOrRaise(p, 1, "logic question database") orelse return null;
    const d: *query.Db = @ptrCast(@alignCast(raw));
    if (d.magic != query.MAGIC) {
        R.ring_vm_error(p, "This handle is not a logic question database.");
        return null;
    }
    return d;
}

// () -> a handle
fn ring_QNew(p: *anyopaque) callconv(.c) void {
    R.retHandle(p, @ptrCast(query.Db.create(gpa) catch null));
}

// (h) -> nothing
fn ring_QFree(p: *anyopaque) callconv(.c) void {
    const d = qOf(p) orelse return;
    R.releaseParam(p, 1);
    d.destroy();
}

// (h, text) -> 0 when the court accepts the clauses and keeps them, else the refusal's number
fn ring_QLoad(p: *anyopaque) callconv(.c) void {
    const d = qOf(p) orelse return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(d.load(str(p, 2)))));
}

// (h, text) -> the court alone
fn ring_QCheck(p: *anyopaque) callconv(.c) void {
    const d = qOf(p) orelse return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(d.check(str(p, 2)))));
}

// (h, n) -> 0 or LOGIC-STEPS-UNREADABLE's number
fn ring_QSetSteps(p: *anyopaque) callconv(.c) void {
    const d = qOf(p) orelse return rn(p, -1);
    const n: f64 = if (R.ring_vm_api_isnumber(p, 2) != 0) R.ring_vm_api_getnumber(p, 2) else -1;
    rn(p, @floatFromInt(@intFromEnum(d.setSteps(n))));
}

// (h, n) -> 0 or LOGIC-DEPTH-UNREADABLE's number
fn ring_QSetDepth(p: *anyopaque) callconv(.c) void {
    const d = qOf(p) orelse return rn(p, -1);
    const n: f64 = if (R.ring_vm_api_isnumber(p, 2) != 0) R.ring_vm_api_getnumber(p, 2) else -1;
    rn(p, @floatFromInt(@intFromEnum(d.setDepth(n))));
}

// (h, question) -> 0 when every answer was found, else the refusal's number
fn ring_QAsk(p: *anyopaque) callconv(.c) void {
    const d = qOf(p) orelse return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(d.ask(str(p, 2)))));
}

// (h) -> the last refusal, "CODE line N: why", or ""
fn ring_QError(p: *anyopaque) callconv(.c) void {
    const d = qOf(p) orelse return retText(p, "");
    retText(p, d.errorText());
}

// (n) -> the name of a tier-2 refusal number
fn ring_QCodeName(p: *anyopaque) callconv(.c) void {
    const v = R.ring_vm_api_getnumber(p, 1);
    const max = @typeInfo(query.Code).@"enum".fields.len;
    if (!(v >= 0) or v >= @as(f64, @floatFromInt(max))) return retText(p, "");
    retText(p, @as(query.Code, @enumFromInt(@as(u8, @intFromFloat(v)))).name());
}

// (h) -> the unknowns of the last question, in the order they appear: [ "X", "Y" ]
fn ring_QUnknowns(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const d = qOf(p) orelse return R.ring_vm_api_retlist(p, out);
    for (d.q_vars.items) |v| R.ring_list_addstring2(out, v.ptr, @intCast(v.len));
    R.ring_vm_api_retlist(p, out);
}

// (h) -> the answers of the last question, in the order found: each a list of values as texts, one per unknown
fn ring_QAnswers(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const d = qOf(p) orelse return R.ring_vm_api_retlist(p, out);
    for (d.results.items) |r| {
        const row = R.ring_list_newlist(out) orelse break;
        for (r.items) |v| R.ring_list_addstring2(row, v.ptr, @intCast(v.len));
    }
    R.ring_vm_api_retlist(p, out);
}

// (h, name) -> answers steps depth tables ns stepbudget depthlimit stepsdeclared depthdeclared clauses peakbytes
fn ring_QStat(p: *anyopaque) callconv(.c) void {
    const d = qOf(p) orelse return rn(p, -1);
    const n = str(p, 2);
    const eq = std.ascii.eqlIgnoreCase;
    var v: f64 = -1;
    if (eq(n, "answers")) {
        v = @floatFromInt(d.results.items.len);
    } else if (eq(n, "steps")) {
        v = @floatFromInt(d.steps_used);
    } else if (eq(n, "depth")) {
        v = @floatFromInt(d.depth_used);
    } else if (eq(n, "tables")) {
        v = @floatFromInt(d.tables_used);
    } else if (eq(n, "ns")) {
        v = @floatFromInt(d.ask_ns);
    } else if (eq(n, "stepbudget")) {
        v = @floatFromInt(d.steps);
    } else if (eq(n, "depthlimit")) {
        v = @floatFromInt(d.depth);
    } else if (eq(n, "stepsdeclared")) {
        v = if (d.steps_declared) 1 else 0;
    } else if (eq(n, "depthdeclared")) {
        v = if (d.depth_declared) 1 else 0;
    } else if (eq(n, "clauses")) {
        v = @floatFromInt(d.clauses.items.len);
    } else if (eq(n, "peakbytes")) {
        v = @floatFromInt(d.counting.peak);
    }
    rn(p, v);
}

pub const regs = [_]R.Reg{
    .{ .name = "stzenginelogicnew", .func = &ring_New },
    .{ .name = "stzenginelogicfree", .func = &ring_Free },
    .{ .name = "stzenginelogicload", .func = &ring_Load },
    .{ .name = "stzenginelogiccheck", .func = &ring_Check },
    .{ .name = "stzenginelogicaddfacts", .func = &ring_AddFacts },
    .{ .name = "stzenginelogicsetbudget", .func = &ring_SetBudget },
    .{ .name = "stzenginelogicsetprovenance", .func = &ring_SetProvenance },
    .{ .name = "stzenginelogicrun", .func = &ring_Run },
    .{ .name = "stzenginelogicerror", .func = &ring_Error },
    .{ .name = "stzenginelogiccodename", .func = &ring_CodeName },
    .{ .name = "stzenginelogicfacts", .func = &ring_Facts },
    .{ .name = "stzenginelogiccount", .func = &ring_Count },
    .{ .name = "stzenginelogichas", .func = &ring_Has },
    .{ .name = "stzenginelogicproof", .func = &ring_Proof },
    .{ .name = "stzenginelogicstat", .func = &ring_Stat },
    .{ .name = "stzenginelogicresetpeak", .func = &ring_ResetPeak },
    .{ .name = "stzenginelogicpredicates", .func = &ring_Predicates },
    .{ .name = "stzenginelogicrules", .func = &ring_Rules },
    .{ .name = "stzenginelogicdefaultbudget", .func = &ring_DefaultBudget },
    .{ .name = "stzenginelogicsatnew", .func = &ring_SatNew },
    .{ .name = "stzenginelogicsatfree", .func = &ring_SatFree },
    .{ .name = "stzenginelogicsataddclause", .func = &ring_SatAddClause },
    .{ .name = "stzenginelogicsataddclauses", .func = &ring_SatAddClauses },
    .{ .name = "stzenginelogicsatsolve", .func = &ring_SatSolve },
    .{ .name = "stzenginelogicsatvalue", .func = &ring_SatValue },
    .{ .name = "stzenginelogicsatmodel", .func = &ring_SatModel },
    .{ .name = "stzenginelogicsatstat", .func = &ring_SatStat },
    .{ .name = "stzenginelogicsaterror", .func = &ring_SatError },
    .{ .name = "stzenginelogicsatcodename", .func = &ring_SatCodeName },
    .{ .name = "stzenginelogicsatversion", .func = &ring_SatVersion },
    .{ .name = "stzenginelogicqnew", .func = &ring_QNew },
    .{ .name = "stzenginelogicqfree", .func = &ring_QFree },
    .{ .name = "stzenginelogicqload", .func = &ring_QLoad },
    .{ .name = "stzenginelogicqcheck", .func = &ring_QCheck },
    .{ .name = "stzenginelogicqsetsteps", .func = &ring_QSetSteps },
    .{ .name = "stzenginelogicqsetdepth", .func = &ring_QSetDepth },
    .{ .name = "stzenginelogicqask", .func = &ring_QAsk },
    .{ .name = "stzenginelogicqerror", .func = &ring_QError },
    .{ .name = "stzenginelogicqcodename", .func = &ring_QCodeName },
    .{ .name = "stzenginelogicqunknowns", .func = &ring_QUnknowns },
    .{ .name = "stzenginelogicqanswers", .func = &ring_QAnswers },
    .{ .name = "stzenginelogicqstat", .func = &ring_QStat },
};

pub fn ringlib_init(pRingState: ?*anyopaque) callconv(.c) void {
    if (pRingState) |state| R.registerAll(state, &regs);
}
