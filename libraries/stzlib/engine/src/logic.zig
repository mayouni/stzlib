//! stz_logic, tier 1 -- rules evaluated bottom-up to a fixed point (COMPASS-EXTERCODE-01 (b), rung R1 of stzlib-logic).
//!
//! A program is facts and rules over constants (Datalog): `edge(a, b).`, `path(X, Z) :- path(X, Y), edge(Y, Z).`
//! Evaluation is semi-naive: each round joins every rule only against the facts that are new since the round before,
//! until a round adds nothing (the fixed point). Negation is stratified: `not p(X)` is allowed only when p is complete
//! in an earlier layer. Comparisons (`<`, `>`, `<=`, `>=`, `=`, `!=`) filter bound values.
//!
//! The court reads a program and refuses it, with a named reason, before anything runs:
//!   LOGIC-SYNTAX             the text does not parse (line and column given)
//!   LOGIC-UNSAFE-HEAD        a variable in the head that no positive premise binds (a fact with a variable is one)
//!   LOGIC-UNSAFE-NEGATION    a named variable under `not` that no positive premise binds (`_` is allowed: "any value")
//!   LOGIC-UNSAFE-COMPARISON  a variable in a comparison that no positive premise binds
//!   LOGIC-NEGATION-CYCLE     recursion through negation (no layering exists)
//!   LOGIC-ARITY              one predicate used with two arities
//!   LOGIC-ARITY-LIMIT        a predicate with more than MAX_ARITY arguments
//!   LOGIC-BUDGET-UNREADABLE  a fact budget that is not a whole number from 1 to MAX_BUDGET
//! and the run refuses past its budget, keeping what it had:
//!   LOGIC-BUDGET-EXCEEDED    the facts held would pass the declared (or default) fact budget
//!
//! Every derived fact records its first derivation (the rule and the facts that matched its positive premises), so a
//! proof can be shown. Provenance can be turned off; the guard measures both.

const std = @import("std");
const Allocator = std.mem.Allocator;
const Alignment = std.mem.Alignment;

pub const MAX_ARITY: u32 = 32;
pub const DEFAULT_BUDGET: u64 = 1_000_000;
pub const MAX_BUDGET: u64 = 1_000_000_000;
const NONE: u32 = std.math.maxInt(u32);

// ---------------------------------------------------------------- counting allocator (peak bytes held by one program)

pub const Counting = struct {
    child: Allocator,
    now: usize = 0,
    peak: usize = 0,

    pub fn allocator(self: *Counting) Allocator {
        return .{ .ptr = self, .vtable = &.{ .alloc = alloc, .resize = resize, .remap = remap, .free = free } };
    }
    fn up(self: *Counting, n: usize) void {
        self.now += n;
        if (self.now > self.peak) self.peak = self.now;
    }
    fn alloc(ctx: *anyopaque, len: usize, a: Alignment, ra: usize) ?[*]u8 {
        const self: *Counting = @ptrCast(@alignCast(ctx));
        const p = self.child.rawAlloc(len, a, ra) orelse return null;
        self.up(len);
        return p;
    }
    fn resize(ctx: *anyopaque, m: []u8, a: Alignment, n: usize, ra: usize) bool {
        const self: *Counting = @ptrCast(@alignCast(ctx));
        if (!self.child.rawResize(m, a, n, ra)) return false;
        if (n > m.len) self.up(n - m.len) else self.now -= m.len - n;
        return true;
    }
    fn remap(ctx: *anyopaque, m: []u8, a: Alignment, n: usize, ra: usize) ?[*]u8 {
        const self: *Counting = @ptrCast(@alignCast(ctx));
        const p = self.child.rawRemap(m, a, n, ra) orelse return null;
        if (n > m.len) self.up(n - m.len) else self.now -= m.len - n;
        return p;
    }
    fn free(ctx: *anyopaque, m: []u8, a: Alignment, ra: usize) void {
        const self: *Counting = @ptrCast(@alignCast(ctx));
        self.child.rawFree(m, a, ra);
        self.now -= m.len;
    }
};

// ---------------------------------------------------------------- program form

pub const Code = enum {
    none,
    syntax,
    unsafe_head,
    unsafe_negation,
    unsafe_comparison,
    negation_cycle,
    arity,
    arity_limit,
    budget_unreadable,
    budget_exceeded,
    no_memory,

    pub fn name(c: Code) []const u8 {
        return switch (c) {
            .none => "",
            .syntax => "LOGIC-SYNTAX",
            .unsafe_head => "LOGIC-UNSAFE-HEAD",
            .unsafe_negation => "LOGIC-UNSAFE-NEGATION",
            .unsafe_comparison => "LOGIC-UNSAFE-COMPARISON",
            .negation_cycle => "LOGIC-NEGATION-CYCLE",
            .arity => "LOGIC-ARITY",
            .arity_limit => "LOGIC-ARITY-LIMIT",
            .budget_unreadable => "LOGIC-BUDGET-UNREADABLE",
            .budget_exceeded => "LOGIC-BUDGET-EXCEEDED",
            .no_memory => "LOGIC-NO-MEMORY",
        };
    }
};

const Term = struct {
    is_var: bool,
    id: u32, // variable number within the rule, or a symbol id
};

const Kind = enum { pos, neg, cmp };
const Op = enum { lt, gt, le, ge, eq, ne };

const Lit = struct {
    kind: Kind,
    pred: u32 = NONE, // predicate id (pos, neg)
    args: []Term = &.{},
    op: Op = .eq,
    line: u32,
};

const Rule = struct {
    head_pred: u32,
    head: []Term,
    body: []Lit,
    nvars: u32,
    var_names: [][]const u8,
    text: []const u8,
    line: u32,
};

// ---------------------------------------------------------------- relations

const Index = struct {
    mask: u32,
    upto: u32 = 0,
    map: std.AutoHashMapUnmanaged(u64, std.ArrayListUnmanaged(u32)) = .{},
};

const Prov = struct { rule: u32, prem: u32, n: u32 };
const PremRef = struct { rel: u32, idx: u32 };

const Relation = struct {
    name: []const u8,
    arity: u32,
    data: std.ArrayListUnmanaged(u32) = .{},
    count: u32 = 0,
    set: std.HashMapUnmanaged(u32, void, IdxCtx, 80) = .{},
    base: std.ArrayListUnmanaged(u32) = .{},
    base_set: std.HashMapUnmanaged(u32, void, BaseCtx, 80) = .{},
    nbase: u32 = 0,
    indexes: std.ArrayListUnmanaged(Index) = .{},
    prov: std.ArrayListUnmanaged(Prov) = .{},
    line: u32 = 0, // where it was first used (for LOGIC-ARITY)

    fn tuple(r: *const Relation, i: u32) []const u32 {
        return r.data.items[i * r.arity .. (i + 1) * r.arity];
    }
    fn baseTuple(r: *const Relation, i: u32) []const u32 {
        return r.base.items[i * r.arity .. (i + 1) * r.arity];
    }
};

fn hashTuple(t: []const u32) u64 {
    return std.hash.Wyhash.hash(0x51ab, std.mem.sliceAsBytes(t));
}

const IdxCtx = struct {
    rel: *const Relation,
    pub fn hash(c: IdxCtx, k: u32) u64 {
        return hashTuple(c.rel.tuple(k));
    }
    pub fn eql(c: IdxCtx, a: u32, b: u32) bool {
        return std.mem.eql(u32, c.rel.tuple(a), c.rel.tuple(b));
    }
};
const KeyCtx = struct {
    rel: *const Relation,
    pub fn hash(_: KeyCtx, k: []const u32) u64 {
        return hashTuple(k);
    }
    pub fn eql(c: KeyCtx, a: []const u32, b: u32) bool {
        return std.mem.eql(u32, a, c.rel.tuple(b));
    }
};
const BaseCtx = struct {
    rel: *const Relation,
    pub fn hash(c: BaseCtx, k: u32) u64 {
        return hashTuple(c.rel.baseTuple(k));
    }
    pub fn eql(c: BaseCtx, a: u32, b: u32) bool {
        return std.mem.eql(u32, c.rel.baseTuple(a), c.rel.baseTuple(b));
    }
};
const BaseKeyCtx = struct {
    rel: *const Relation,
    pub fn hash(_: BaseKeyCtx, k: []const u32) u64 {
        return hashTuple(k);
    }
    pub fn eql(c: BaseKeyCtx, a: []const u32, b: u32) bool {
        return std.mem.eql(u32, a, c.rel.baseTuple(b));
    }
};

fn projHash(t: []const u32, mask: u32) u64 {
    var h = std.hash.Wyhash.init(0x7e11);
    var i: u32 = 0;
    while (i < t.len) : (i += 1) {
        if (mask & (@as(u32, 1) << @intCast(i)) != 0) h.update(std.mem.asBytes(&t[i]));
    }
    return h.final();
}

// ---------------------------------------------------------------- the program

pub const MAGIC: u64 = 0x5354_5a4c_4f47_0001; // "STZLOG" -- a handle of another kind is refused

pub const Program = struct {
    magic: u64 = MAGIC,
    counting: *Counting,
    a: Allocator,
    syms: std.ArrayListUnmanaged([]const u8) = .{},
    nums: std.ArrayListUnmanaged(?f64) = .{},
    symmap: std.StringHashMapUnmanaged(u32) = .{},
    rels: std.ArrayListUnmanaged(*Relation) = .{},
    relmap: std.StringHashMapUnmanaged(u32) = .{},
    rules: std.ArrayListUnmanaged(Rule) = .{},
    prems: std.ArrayListUnmanaged(PremRef) = .{},

    budget: u64 = DEFAULT_BUDGET,
    budget_declared: bool = false,
    provenance: bool = true,

    code: Code = .none,
    msg: std.ArrayListUnmanaged(u8) = .{},

    // the last run
    ran: bool = false,
    rounds: u64 = 0,
    strata: u32 = 0,
    firings: u64 = 0,
    derived: u64 = 0,
    run_ns: u64 = 0,

    pub fn create(child: Allocator) !*Program {
        const c = try child.create(Counting);
        c.* = .{ .child = child };
        const a = c.allocator();
        const p = try a.create(Program);
        p.* = .{ .counting = c, .a = a };
        return p;
    }

    pub fn destroy(p: *Program) void {
        const a = p.a;
        const c = p.counting;
        for (p.rels.items) |r| {
            r.data.deinit(a);
            r.set.deinit(a);
            r.base.deinit(a);
            r.base_set.deinit(a);
            r.prov.deinit(a);
            for (r.indexes.items) |*ix| {
                var it = ix.map.valueIterator();
                while (it.next()) |l| l.deinit(a);
                ix.map.deinit(a);
            }
            r.indexes.deinit(a);
            a.free(r.name);
            a.destroy(r);
        }
        p.rels.deinit(a);
        p.relmap.deinit(a);
        for (p.rules.items) |r| freeRule(a, r);
        p.rules.deinit(a);
        p.prems.deinit(a);
        for (p.syms.items) |s| a.free(s);
        p.syms.deinit(a);
        p.nums.deinit(a);
        p.symmap.deinit(a);
        p.msg.deinit(a);
        p.magic = 0;
        a.destroy(p);
        c.child.destroy(c);
    }

    fn fail(p: *Program, code: Code, line: u32, comptime fmt: []const u8, args: anytype) Code {
        p.code = code;
        p.msg.clearRetainingCapacity();
        const w = p.msg.writer(p.a);
        w.print("{s}", .{code.name()}) catch {};
        if (line > 0) w.print(" line {d}", .{line}) catch {};
        w.print(": ", .{}) catch {};
        w.print(fmt, args) catch {};
        return code;
    }

    pub fn errorText(p: *const Program) []const u8 {
        return p.msg.items;
    }

    // ---- symbols

    pub fn intern(p: *Program, s: []const u8) !u32 {
        if (p.symmap.get(s)) |id| return id;
        const own = try p.a.dupe(u8, s);
        errdefer p.a.free(own);
        const id: u32 = @intCast(p.syms.items.len);
        try p.syms.append(p.a, own);
        try p.nums.append(p.a, parseNum(own));
        try p.symmap.put(p.a, own, id);
        return id;
    }

    pub fn symText(p: *const Program, id: u32) []const u8 {
        return p.syms.items[id];
    }

    // ---- relations

    fn relFind(p: *const Program, name: []const u8) ?u32 {
        return p.relmap.get(name);
    }

    fn relGetOrAdd(p: *Program, name: []const u8, arity: u32, line: u32) !u32 {
        if (p.relmap.get(name)) |id| return id;
        const r = try p.a.create(Relation);
        r.* = .{ .name = try p.a.dupe(u8, name), .arity = arity, .line = line };
        const id: u32 = @intCast(p.rels.items.len);
        try p.rels.append(p.a, r);
        try p.relmap.put(p.a, r.name, id);
        return id;
    }

    fn totalFacts(p: *const Program) u64 {
        var n: u64 = 0;
        for (p.rels.items) |r| n += r.count;
        return n;
    }

    fn totalBase(p: *const Program) u64 {
        var n: u64 = 0;
        for (p.rels.items) |r| n += r.nbase;
        return n;
    }

    /// a base fact; false when it was already there
    fn addBase(p: *Program, rid: u32, t: []const u32) !bool {
        const r = p.rels.items[rid];
        const gop = try r.base_set.getOrPutContextAdapted(p.a, t, BaseKeyCtx{ .rel = r }, BaseCtx{ .rel = r });
        if (gop.found_existing) return false;
        try r.base.appendSlice(p.a, t);
        gop.key_ptr.* = r.nbase;
        r.nbase += 1;
        return true;
    }

    // ---- loading

    pub fn setBudget(p: *Program, n: f64) Code {
        if (!(n >= 1) or n > @as(f64, @floatFromInt(MAX_BUDGET)) or @floor(n) != n)
            return p.fail(.budget_unreadable, 0, "the fact budget must be a whole number from 1 to {d}", .{MAX_BUDGET});
        p.budget = @intFromFloat(n);
        p.budget_declared = true;
        p.code = .none;
        return .none;
    }

    /// Parse a program, judge it with everything already loaded, and keep it only if the court accepts it.
    pub fn load(p: *Program, text: []const u8) Code {
        p.code = .none;
        var parsed = Parsed{};
        defer parsed.deinit(p.a);
        var ps = Parser{ .p = p, .src = text, .out = &parsed };
        if (ps.parseProgram()) |c| return c;
        if (p.judge(&parsed)) |c| return c;
        p.commit(&parsed) catch return p.fail(.no_memory, 0, "out of memory while loading", .{});
        return .none;
    }

    /// The court alone: parse and judge, keep nothing. Judged against what is already loaded.
    pub fn check(p: *Program, text: []const u8) Code {
        p.code = .none;
        var parsed = Parsed{};
        defer parsed.deinit(p.a);
        var ps = Parser{ .p = p, .src = text, .out = &parsed };
        if (ps.parseProgram()) |c| return c;
        if (p.judge(&parsed)) |c| return c;
        return .none;
    }

    /// Facts of one predicate in bulk: `vals` holds n * arity symbols, in tuple order.
    pub fn addFacts(p: *Program, pred: []const u8, arity: u32, vals: []const []const u8) Code {
        p.code = .none;
        if (arity > MAX_ARITY) return p.fail(.arity_limit, 0, "{s} has {d} arguments; the limit is {d}", .{ pred, arity, MAX_ARITY });
        if (arity == 0 and vals.len != 0 or arity > 0 and vals.len % arity != 0)
            return p.fail(.syntax, 0, "{d} values do not make whole facts of arity {d}", .{ vals.len, arity });
        if (!isIdent(pred)) return p.fail(.syntax, 0, "'{s}' is not a predicate name (a lowercase letter, then letters, digits or _)", .{pred});
        if (p.relFind(pred)) |id| {
            const r = p.rels.items[id];
            if (r.arity != arity)
                return p.fail(.arity, 0, "{s} is used with {d} argument{s} (line {d}) and with {d} (added facts)", .{ pred, r.arity, plural(r.arity), r.line, arity });
        }
        const n = if (arity == 0) 1 else vals.len / arity;
        if (p.totalBase() + n > p.budget)
            return p.fail(.budget_exceeded, 0, "adding {d} facts would pass the fact budget of {d}", .{ n, p.budget });
        const rid = p.relGetOrAdd(pred, arity, 0) catch return p.fail(.no_memory, 0, "out of memory", .{});
        var t: [MAX_ARITY]u32 = undefined;
        var i: usize = 0;
        while (i < n) : (i += 1) {
            var j: usize = 0;
            while (j < arity) : (j += 1) t[j] = p.intern(vals[i * arity + j]) catch return p.fail(.no_memory, 0, "out of memory", .{});
            _ = p.addBase(rid, t[0..arity]) catch return p.fail(.no_memory, 0, "out of memory", .{});
        }
        p.ran = false;
        return .none;
    }

    // ---- the court

    fn judge(p: *Program, parsed: *Parsed) ?Code {
        // arities: what is loaded, then the new program in order
        var ar = std.StringHashMapUnmanaged(struct { n: u32, line: u32 }){};
        defer ar.deinit(p.a);
        for (p.rels.items) |r| ar.put(p.a, r.name, .{ .n = r.arity, .line = r.line }) catch return p.fail(.no_memory, 0, "out of memory", .{});
        for (parsed.uses.items) |u| {
            if (u.arity > MAX_ARITY) return p.fail(.arity_limit, u.line, "{s} has {d} arguments; the limit is {d}", .{ u.name, u.arity, MAX_ARITY });
            if (ar.get(u.name)) |have| {
                if (have.n != u.arity)
                    return p.fail(.arity, u.line, "{s} is used with {d} argument{s} at line {d}, and with {d} here", .{ u.name, have.n, plural(have.n), have.line, u.arity });
            } else ar.put(p.a, u.name, .{ .n = u.arity, .line = u.line }) catch return p.fail(.no_memory, 0, "out of memory", .{});
        }
        if (parsed.budget_line > 0) {
            if (parsed.budget_bad) return p.fail(.budget_unreadable, parsed.budget_line, "#budget must be followed by a whole number from 1 to {d}", .{MAX_BUDGET});
        }
        // safety, rule by rule
        for (parsed.rules.items) |*r| {
            var bound = p.a.alloc(bool, r.nvars) catch return p.fail(.no_memory, 0, "out of memory", .{});
            defer p.a.free(bound);
            @memset(bound, false);
            for (r.body) |l| if (l.kind == .pos) for (l.args) |t| if (t.is_var) {
                bound[t.id] = true;
            };
            for (r.head) |t| if (t.is_var and !bound[t.id]) {
                const nm = r.var_names[t.id];
                if (r.body.len == 0)
                    return p.fail(.unsafe_head, r.line, "the fact '{s}' holds a variable, {s}; a fact names constants only", .{ r.text, nm });
                if (nm[0] == '_')
                    return p.fail(.unsafe_head, r.line, "'_' in the head of '{s}' names no value", .{r.text});
                return p.fail(.unsafe_head, r.line, "{s} in the head of '{s}' is bound by no positive premise", .{ nm, r.text });
            };
            for (r.body) |l| switch (l.kind) {
                .pos => {},
                .neg => for (l.args) |t| if (t.is_var and !bound[t.id] and !isAnon(r.var_names[t.id]))
                    return p.fail(.unsafe_negation, l.line, "{s} under 'not' in '{s}' is bound by no positive premise", .{ r.var_names[t.id], r.text }),
                .cmp => for (l.args) |t| if (t.is_var and !bound[t.id]) {
                    if (isAnon(r.var_names[t.id]))
                        return p.fail(.unsafe_comparison, l.line, "'_' in a comparison in '{s}' names no value", .{r.text});
                    return p.fail(.unsafe_comparison, l.line, "{s} in a comparison in '{s}' is bound by no positive premise", .{ r.var_names[t.id], r.text });
                },
            };
        }
        // layering: no recursion through negation, over every rule loaded and new
        return p.judgeStrata(parsed);
    }

    /// Strongly connected components of the predicate graph; a negative edge inside one is recursion through negation.
    fn judgeStrata(p: *Program, parsed: *Parsed) ?Code {
        var names = std.StringHashMapUnmanaged(u32){};
        defer names.deinit(p.a);
        var list = std.ArrayListUnmanaged([]const u8){};
        defer list.deinit(p.a);
        var edges = std.ArrayListUnmanaged(Edge){};
        defer edges.deinit(p.a);
        const oom = p.fail(.no_memory, 0, "out of memory", .{});
        _ = oom;
        p.code = .none;
        p.msg.clearRetainingCapacity();
        for (p.rules.items) |r| collectEdges(p, &names, &list, &edges, p.rels.items[r.head_pred].name, r, null) catch return p.fail(.no_memory, 0, "out of memory", .{});
        for (parsed.rules.items) |r| collectEdges(p, &names, &list, &edges, parsed.headName(r), r, parsed) catch return p.fail(.no_memory, 0, "out of memory", .{});
        var g = Graph.build(p.a, list.items.len, edges.items) catch return p.fail(.no_memory, 0, "out of memory", .{});
        defer g.deinit(p.a);
        for (edges.items) |e| if (e.neg and g.comp[e.from] == g.comp[e.to]) {
            if (e.from == e.to)
                return p.fail(.negation_cycle, e.line, "{s} depends on 'not {s}', itself: recursion through negation has no layering", .{ list.items[e.to], list.items[e.from] });
            return p.fail(.negation_cycle, e.line, "{s} depends on 'not {s}', and {s} depends on {s} again: recursion through negation has no layering", .{ list.items[e.to], list.items[e.from], list.items[e.from], list.items[e.to] });
        };
        return null;
    }

    fn commit(p: *Program, parsed: *Parsed) !void {
        // relations for every use, in order of first use
        for (parsed.uses.items) |u| _ = try p.relGetOrAdd(u.name, u.arity, u.line);
        if (parsed.budget_line > 0) {
            p.budget = parsed.budget;
            p.budget_declared = true;
        }
        for (parsed.rules.items) |*r| {
            // the parser kept predicate names; map them to relation ids now
            r.head_pred = p.relFind(parsed.pnames.items[r.head_pred]).?;
            for (r.body) |*l| if (l.kind != .cmp) {
                l.pred = p.relFind(parsed.pnames.items[l.pred]).?;
            };
            if (r.body.len == 0) {
                var t: [MAX_ARITY]u32 = undefined;
                for (r.head, 0..) |x, i| t[i] = x.id;
                _ = try p.addBase(r.head_pred, t[0..r.head.len]);
                freeRule(p.a, r.*);
            } else {
                try p.rules.append(p.a, r.*);
            }
        }
        parsed.rules.clearRetainingCapacity(); // ownership moved
        p.ran = false;
    }

    // ---- the run

    pub fn run(p: *Program) Code {
        p.code = .none;
        p.msg.clearRetainingCapacity();
        var timer = std.time.Timer.start() catch unreachable;
        defer p.run_ns = timer.read();
        p.rounds = 0;
        p.firings = 0;
        p.derived = 0;
        p.strata = 0;
        p.ran = true;
        p.prems.clearRetainingCapacity();
        // start from the base facts
        if (p.totalBase() > p.budget)
            return p.fail(.budget_exceeded, 0, "the {d} given facts pass the fact budget of {d}", .{ p.totalBase(), p.budget });
        for (p.rels.items) |r| {
            r.data.clearRetainingCapacity();
            r.set.clearRetainingCapacity();
            r.prov.clearRetainingCapacity();
            r.count = 0;
            for (r.indexes.items) |*ix| {
                var it = ix.map.valueIterator();
                while (it.next()) |l| l.deinit(p.a);
                ix.map.clearRetainingCapacity();
                ix.upto = 0;
            }
            r.data.appendSlice(p.a, r.base.items) catch return p.fail(.no_memory, 0, "out of memory", .{});
            var i: u32 = 0;
            while (i < r.nbase) : (i += 1) {
                r.set.putContext(p.a, i, {}, IdxCtx{ .rel = r }) catch return p.fail(.no_memory, 0, "out of memory", .{});
                if (p.provenance) r.prov.append(p.a, .{ .rule = NONE, .prem = 0, .n = 0 }) catch return p.fail(.no_memory, 0, "out of memory", .{});
            }
            r.count = r.nbase;
        }
        var ev = Eval.init(p) catch return p.fail(.no_memory, 0, "out of memory", .{});
        defer ev.deinit();
        return ev.runAll();
    }

    // ---- reading

    pub fn has(p: *Program, pred: []const u8, args: []const []const u8) bool {
        const rid = p.relFind(pred) orelse return false;
        const r = p.rels.items[rid];
        if (r.arity != args.len) return false;
        var t: [MAX_ARITY]u32 = undefined;
        for (args, 0..) |s, i| t[i] = p.symmap.get(s) orelse return false;
        return r.set.containsAdapted(@as([]const u32, t[0..args.len]), KeyCtx{ .rel = r });
    }

    pub fn findFact(p: *Program, pred: []const u8, args: []const []const u8) ?PremRef {
        const rid = p.relFind(pred) orelse return null;
        const r = p.rels.items[rid];
        if (r.arity != args.len) return null;
        var t: [MAX_ARITY]u32 = undefined;
        for (args, 0..) |s, i| t[i] = p.symmap.get(s) orelse return null;
        const k = r.set.getKeyAdapted(@as([]const u32, t[0..args.len]), KeyCtx{ .rel = r }) orelse return null;
        return .{ .rel = rid, .idx = k };
    }

    pub fn countOf(p: *const Program, pred: []const u8) u32 {
        const rid = p.relFind(pred) orelse return 0;
        return p.rels.items[rid].count;
    }

    /// "name(a, b)" for a fact
    pub fn factText(p: *const Program, ref: PremRef, w: anytype) !void {
        const r = p.rels.items[ref.rel];
        try w.writeAll(r.name);
        if (r.arity == 0) return;
        try w.writeByte('(');
        for (r.tuple(ref.idx), 0..) |s, i| {
            if (i > 0) try w.writeAll(", ");
            try writeSym(p.syms.items[s], w);
        }
        try w.writeByte(')');
    }

    pub fn provOf(p: *const Program, ref: PremRef) ?Prov {
        const r = p.rels.items[ref.rel];
        if (ref.idx >= r.prov.items.len) return null;
        return r.prov.items[ref.idx];
    }
};

fn plural(n: u32) []const u8 {
    return if (n == 1) "" else "s";
}

fn isAnon(name: []const u8) bool {
    return name.len > 0 and name[0] == '_';
}

fn freeRule(a: Allocator, r: Rule) void {
    for (r.body) |l| a.free(l.args);
    a.free(r.body);
    a.free(r.head);
    for (r.var_names) |n| a.free(n);
    a.free(r.var_names);
    a.free(r.text);
}

pub fn writeSym(s: []const u8, w: anytype) !void {
    if (isIdent(s) or parseNum(s) != null) return w.writeAll(s);
    try w.writeByte('"');
    for (s) |ch| {
        if (ch == '"' or ch == '\\') try w.writeByte('\\');
        try w.writeByte(ch);
    }
    try w.writeByte('"');
}

pub fn isIdent(s: []const u8) bool {
    if (s.len == 0 or !(s[0] >= 'a' and s[0] <= 'z')) return false;
    for (s) |ch| if (!(std.ascii.isAlphanumeric(ch) or ch == '_')) return false;
    if (std.mem.eql(u8, s, "not")) return false;
    return true;
}

pub fn parseNum(s: []const u8) ?f64 {
    if (s.len == 0) return null;
    var i: usize = 0;
    if (s[0] == '-') i = 1;
    if (i >= s.len) return null;
    var digits: usize = 0;
    var dot = false;
    while (i < s.len) : (i += 1) {
        if (s[i] >= '0' and s[i] <= '9') {
            digits += 1;
        } else if (s[i] == '.' and !dot and digits > 0) {
            dot = true;
            if (i + 1 >= s.len) return null;
        } else return null;
    }
    if (digits == 0) return null;
    return std.fmt.parseFloat(f64, s) catch null;
}

// ---------------------------------------------------------------- stratification graph

pub const Edge = struct { from: u32, to: u32, neg: bool, line: u32 };

fn nameId(a: Allocator, names: *std.StringHashMapUnmanaged(u32), list: *std.ArrayListUnmanaged([]const u8), n: []const u8) !u32 {
    if (names.get(n)) |id| return id;
    const id: u32 = @intCast(list.items.len);
    try list.append(a, n);
    try names.put(a, n, id);
    return id;
}

fn collectEdges(p: *Program, names: *std.StringHashMapUnmanaged(u32), list: *std.ArrayListUnmanaged([]const u8), edges: *std.ArrayListUnmanaged(Edge), head: []const u8, r: Rule, parsed: ?*Parsed) !void {
    const h = try nameId(p.a, names, list, head);
    for (r.body) |l| {
        if (l.kind == .cmp) continue;
        const bn = if (parsed) |ps| ps.pnames.items[l.pred] else p.rels.items[l.pred].name;
        const b = try nameId(p.a, names, list, bn);
        try edges.append(p.a, .{ .from = b, .to = h, .neg = l.kind == .neg, .line = l.line });
    }
}

/// Tarjan's components, iterative. comp[v] numbers components in reverse topological order of the condensation
/// (a component is numbered after every component it can reach), so evaluation goes from the highest number down.
pub const Graph = struct {
    comp: []u32,
    ncomp: u32,

    pub fn build(a: Allocator, n: usize, edges: []const Edge) !Graph {
        // adjacency: from -> to
        var start = try a.alloc(u32, n + 1);
        defer a.free(start);
        @memset(start, 0);
        for (edges) |e| start[e.from + 1] += 1;
        for (1..n + 1) |i| start[i] += start[i - 1];
        var adj = try a.alloc(u32, edges.len);
        defer a.free(adj);
        var fill = try a.dupe(u32, start[0..n]);
        defer a.free(fill);
        for (edges) |e| {
            adj[fill[e.from]] = e.to;
            fill[e.from] += 1;
        }
        const comp = try a.alloc(u32, n);
        errdefer a.free(comp);
        var index = try a.alloc(u32, n);
        defer a.free(index);
        var low = try a.alloc(u32, n);
        defer a.free(low);
        var on = try a.alloc(bool, n);
        defer a.free(on);
        @memset(index, NONE);
        @memset(on, false);
        var stack = std.ArrayListUnmanaged(u32){};
        defer stack.deinit(a);
        var call = std.ArrayListUnmanaged(struct { v: u32, next: u32 }){};
        defer call.deinit(a);
        var counter: u32 = 0;
        var ncomp: u32 = 0;
        for (0..n) |root| {
            if (index[root] != NONE) continue;
            try call.append(a, .{ .v = @intCast(root), .next = start[root] });
            index[root] = counter;
            low[root] = counter;
            counter += 1;
            try stack.append(a, @intCast(root));
            on[root] = true;
            while (call.items.len > 0) {
                const top = &call.items[call.items.len - 1];
                const v = top.v;
                if (top.next < start[v + 1]) {
                    const w = adj[top.next];
                    top.next += 1;
                    if (index[w] == NONE) {
                        index[w] = counter;
                        low[w] = counter;
                        counter += 1;
                        try stack.append(a, w);
                        on[w] = true;
                        try call.append(a, .{ .v = w, .next = start[w] });
                    } else if (on[w]) {
                        low[v] = @min(low[v], index[w]);
                    }
                } else {
                    if (low[v] == index[v]) {
                        while (true) {
                            const w = stack.pop().?;
                            on[w] = false;
                            comp[w] = ncomp;
                            if (w == v) break;
                        }
                        ncomp += 1;
                    }
                    _ = call.pop();
                    if (call.items.len > 0) {
                        const u = call.items[call.items.len - 1].v;
                        low[u] = @min(low[u], low[v]);
                    }
                }
            }
        }
        return .{ .comp = comp, .ncomp = ncomp };
    }

    pub fn deinit(g: *Graph, a: Allocator) void {
        a.free(g.comp);
    }
};

// ---------------------------------------------------------------- parser

const Use = struct { name: []const u8, arity: u32, line: u32 };

const Parsed = struct {
    rules: std.ArrayListUnmanaged(Rule) = .{},
    pnames: std.ArrayListUnmanaged([]const u8) = .{}, // predicate names by parse-local id
    uses: std.ArrayListUnmanaged(Use) = .{},
    budget: u64 = 0,
    budget_line: u32 = 0,
    budget_bad: bool = false,

    fn headName(ps: *const Parsed, r: Rule) []const u8 {
        return ps.pnames.items[r.head_pred];
    }

    fn deinit(ps: *Parsed, a: Allocator) void {
        for (ps.rules.items) |r| freeRule(a, r);
        ps.rules.deinit(a);
        for (ps.pnames.items) |n| a.free(n);
        ps.pnames.deinit(a);
        ps.uses.deinit(a);
    }

    fn pid(ps: *Parsed, a: Allocator, name: []const u8, arity: u32, line: u32) !u32 {
        for (ps.pnames.items, 0..) |n, i| if (std.mem.eql(u8, n, name)) {
            // record every distinct arity once, so the court sees a mismatch
            for (ps.uses.items) |u| if (std.mem.eql(u8, u.name, name) and u.arity == arity) return @intCast(i);
            try ps.uses.append(a, .{ .name = n, .arity = arity, .line = line });
            return @intCast(i);
        };
        const own = try a.dupe(u8, name);
        try ps.pnames.append(a, own);
        try ps.uses.append(a, .{ .name = own, .arity = arity, .line = line });
        return @intCast(ps.pnames.items.len - 1);
    }
};

const Tok = enum { ident, variable, number, string, lparen, rparen, comma, dot, implies, op, kw_not, directive, eof, bad };

const Parser = struct {
    p: *Program,
    src: []const u8,
    out: *Parsed,
    i: usize = 0,
    line: u32 = 1,
    col_start: usize = 0,
    // current token
    tok: Tok = .eof,
    tline: u32 = 1,
    tcol: usize = 1,
    text: []const u8 = "",
    op: Op = .eq,
    sbuf: std.ArrayListUnmanaged(u8) = .{},
    // the rule being built
    vnames: std.ArrayListUnmanaged([]const u8) = .{},

    fn err(ps: *Parser, comptime fmt: []const u8, args: anytype) Code {
        ps.p.code = .syntax;
        ps.p.msg.clearRetainingCapacity();
        const w = ps.p.msg.writer(ps.p.a);
        w.print("LOGIC-SYNTAX line {d} column {d}: ", .{ ps.tline, ps.tcol }) catch {};
        w.print(fmt, args) catch {};
        return .syntax;
    }

    fn skip(ps: *Parser) void {
        while (ps.i < ps.src.len) {
            const c = ps.src[ps.i];
            if (c == '\n') {
                ps.line += 1;
                ps.i += 1;
                ps.col_start = ps.i;
            } else if (c == ' ' or c == '\t' or c == '\r') {
                ps.i += 1;
            } else if (c == '%' or (c == '/' and ps.i + 1 < ps.src.len and ps.src[ps.i + 1] == '/')) {
                while (ps.i < ps.src.len and ps.src[ps.i] != '\n') ps.i += 1;
            } else break;
        }
    }

    fn next(ps: *Parser) void {
        ps.skip();
        ps.tline = ps.line;
        ps.tcol = ps.i - ps.col_start + 1;
        if (ps.i >= ps.src.len) {
            ps.tok = .eof;
            ps.text = "";
            return;
        }
        const s = ps.src;
        const c = s[ps.i];
        const st = ps.i;
        if (std.ascii.isAlphabetic(c) or c == '_') {
            while (ps.i < s.len and (std.ascii.isAlphanumeric(s[ps.i]) or s[ps.i] == '_')) ps.i += 1;
            ps.text = s[st..ps.i];
            if (std.mem.eql(u8, ps.text, "not")) {
                ps.tok = .kw_not;
            } else ps.tok = if (c == '_' or std.ascii.isUpper(c)) .variable else .ident;
            return;
        }
        if (std.ascii.isDigit(c) or (c == '-' and ps.i + 1 < s.len and std.ascii.isDigit(s[ps.i + 1]))) {
            ps.i += 1;
            while (ps.i < s.len and std.ascii.isDigit(s[ps.i])) ps.i += 1;
            if (ps.i + 1 < s.len and s[ps.i] == '.' and std.ascii.isDigit(s[ps.i + 1])) {
                ps.i += 1;
                while (ps.i < s.len and std.ascii.isDigit(s[ps.i])) ps.i += 1;
            }
            ps.text = s[st..ps.i];
            ps.tok = .number;
            return;
        }
        if (c == '"') {
            ps.sbuf.clearRetainingCapacity();
            ps.i += 1;
            while (ps.i < s.len and s[ps.i] != '"') {
                if (s[ps.i] == '\n') break;
                if (s[ps.i] == '\\' and ps.i + 1 < s.len) ps.i += 1;
                ps.sbuf.append(ps.p.a, s[ps.i]) catch {};
                ps.i += 1;
            }
            if (ps.i >= s.len or s[ps.i] != '"') {
                ps.tok = .bad;
                ps.text = "an unclosed text";
                return;
            }
            ps.i += 1;
            ps.text = ps.sbuf.items;
            ps.tok = .string;
            return;
        }
        ps.i += 1;
        switch (c) {
            '(' => ps.tok = .lparen,
            ')' => ps.tok = .rparen,
            ',' => ps.tok = .comma,
            '.' => ps.tok = .dot,
            ':' => {
                if (ps.i < s.len and s[ps.i] == '-') {
                    ps.i += 1;
                    ps.tok = .implies;
                } else ps.tok = .bad;
            },
            '<', '>', '=', '!' => {
                const two = ps.i < s.len and s[ps.i] == '=';
                if (two) ps.i += 1;
                ps.tok = .op;
                ps.op = switch (c) {
                    '<' => if (two) .le else .lt,
                    '>' => if (two) .ge else .gt,
                    '=' => .eq,
                    else => if (two) .ne else blk: {
                        ps.tok = .bad;
                        break :blk .eq;
                    },
                };
            },
            '#' => {
                while (ps.i < s.len and std.ascii.isAlphabetic(s[ps.i])) ps.i += 1;
                ps.tok = .directive;
            },
            else => ps.tok = .bad,
        }
        ps.text = s[st..ps.i];
    }

    fn parseProgram(ps: *Parser) ?Code {
        defer ps.sbuf.deinit(ps.p.a);
        defer ps.vnames.deinit(ps.p.a);
        ps.next();
        while (ps.tok != .eof) {
            if (ps.tok == .directive) {
                if (ps.directive()) |c| return c;
                continue;
            }
            if (ps.clause()) |c| return c;
        }
        return null;
    }

    fn directive(ps: *Parser) ?Code {
        if (!std.mem.eql(u8, ps.text, "#budget")) return ps.err("'{s}' is not a directive here; the one directive is #budget", .{ps.text});
        ps.out.budget_line = ps.tline;
        ps.next();
        if (ps.tok == .number) {
            const v = std.fmt.parseInt(u64, ps.text, 10) catch 0;
            if (v >= 1 and v <= MAX_BUDGET) ps.out.budget = v else ps.out.budget_bad = true;
            ps.next();
        } else {
            ps.out.budget_bad = true;
            while (ps.tok != .dot and ps.tok != .eof) ps.next();
        }
        if (ps.tok != .dot) return ps.err("#budget ends with '.'", .{});
        ps.next();
        return null;
    }

    fn varId(ps: *Parser, name: []const u8) !u32 {
        if (!std.mem.eql(u8, name, "_")) {
            for (ps.vnames.items, 0..) |n, i| if (std.mem.eql(u8, n, name)) return @intCast(i);
        }
        // every `_` is a variable of its own
        try ps.vnames.append(ps.p.a, try ps.p.a.dupe(u8, name));
        return @intCast(ps.vnames.items.len - 1);
    }

    fn term(ps: *Parser) !?Term {
        switch (ps.tok) {
            .variable => {
                const t = Term{ .is_var = true, .id = try ps.varId(ps.text) };
                ps.next();
                return t;
            },
            .ident, .number, .string => {
                const t = Term{ .is_var = false, .id = try ps.p.intern(ps.text) };
                ps.next();
                return t;
            },
            else => return null,
        }
    }

    /// name [ ( term, ... ) ] -> pred id (parse-local) and args
    fn atomRest(ps: *Parser, _: []const u8, line: u32, args: *std.ArrayListUnmanaged(Term)) !?Code {
        if (ps.tok == .lparen) {
            ps.next();
            while (true) {
                const t = (try ps.term()) orelse return ps.err("expected a constant or a variable, found '{s}'", .{ps.text});
                try args.append(ps.p.a, t);
                if (ps.tok == .comma) {
                    ps.next();
                    continue;
                }
                if (ps.tok == .rparen) {
                    ps.next();
                    break;
                }
                return ps.err("expected ',' or ')' after an argument, found '{s}'", .{ps.text});
            }
        }
        _ = line;
        return null;
    }

    fn clause(ps: *Parser) ?Code {
        return ps.clauseInner() catch ps.p.fail(.no_memory, 0, "out of memory while parsing", .{});
    }

    fn clauseInner(ps: *Parser) !?Code {
        const a = ps.p.a;
        for (ps.vnames.items) |n| a.free(n);
        ps.vnames.clearRetainingCapacity();
        const start = ps.i - ps.text.len;
        const line = ps.tline;
        if (ps.tok != .ident) return ps.err("a clause begins with a predicate name (a lowercase letter), found '{s}'", .{ps.text});
        const hname = ps.text;
        ps.next();
        var hargs = std.ArrayListUnmanaged(Term){};
        defer hargs.deinit(a);
        if (try ps.atomRest(hname, line, &hargs)) |c| return c;
        var body = std.ArrayListUnmanaged(Lit){};
        defer {
            for (body.items) |l| a.free(l.args);
            body.deinit(a);
        }
        if (ps.tok == .implies) {
            ps.next();
            while (true) {
                const lline = ps.tline;
                if (ps.tok == .kw_not) {
                    ps.next();
                    if (ps.tok != .ident) return ps.err("'not' is followed by a predicate, found '{s}'", .{ps.text});
                    const nm = ps.text;
                    ps.next();
                    var args = std.ArrayListUnmanaged(Term){};
                    errdefer args.deinit(a);
                    if (try ps.atomRest(nm, lline, &args)) |c| {
                        args.deinit(a);
                        return c;
                    }
                    const id = try ps.out.pid(a, nm, @intCast(args.items.len), lline);
                    try body.append(a, .{ .kind = .neg, .pred = id, .args = try args.toOwnedSlice(a), .line = lline });
                } else if (ps.tok == .ident) {
                    // an atom, or a constant on the left of a comparison
                    const nm = ps.text;
                    const save_i = ps.i;
                    const save_line = ps.line;
                    const save_cs = ps.col_start;
                    ps.next();
                    if (ps.tok == .op) {
                        ps.i = save_i;
                        ps.line = save_line;
                        ps.col_start = save_cs;
                        ps.tok = .ident;
                        ps.text = nm;
                        if (try ps.comparison(&body, lline)) |c| return c;
                    } else {
                        var args = std.ArrayListUnmanaged(Term){};
                        errdefer args.deinit(a);
                        if (try ps.atomRest(nm, lline, &args)) |c| {
                            args.deinit(a);
                            return c;
                        }
                        const id = try ps.out.pid(a, nm, @intCast(args.items.len), lline);
                        try body.append(a, .{ .kind = .pos, .pred = id, .args = try args.toOwnedSlice(a), .line = lline });
                    }
                } else if (ps.tok == .variable or ps.tok == .number or ps.tok == .string) {
                    if (try ps.comparison(&body, lline)) |c| return c;
                } else return ps.err("expected a premise, found '{s}'", .{if (ps.tok == .eof) "the end of the text" else ps.text});
                if (ps.tok == .comma) {
                    ps.next();
                    continue;
                }
                break;
            }
        }
        if (ps.tok != .dot) return ps.err("a clause ends with '.', found '{s}'", .{if (ps.tok == .eof) "the end of the text" else ps.text});
        const end = ps.i;
        ps.next();
        const hid = try ps.out.pid(a, hname, @intCast(hargs.items.len), line);
        const names = try a.alloc([]const u8, ps.vnames.items.len);
        for (ps.vnames.items, 0..) |n, i| names[i] = n;
        ps.vnames.clearRetainingCapacity();
        const text = try a.dupe(u8, std.mem.trim(u8, ps.src[start..end], " \t\r\n"));
        try ps.out.rules.append(a, .{
            .head_pred = hid,
            .head = try hargs.toOwnedSlice(a),
            .body = try body.toOwnedSlice(a),
            .nvars = @intCast(names.len),
            .var_names = names,
            .text = text,
            .line = line,
        });
        return null;
    }

    fn comparison(ps: *Parser, body: *std.ArrayListUnmanaged(Lit), line: u32) !?Code {
        const a = ps.p.a;
        const l = (try ps.term()) orelse return ps.err("expected a term", .{});
        if (ps.tok != .op) return ps.err("expected a comparison (<, >, <=, >=, =, !=), found '{s}'", .{ps.text});
        const op = ps.op;
        ps.next();
        const r = (try ps.term()) orelse return ps.err("expected a constant or a variable after the comparison, found '{s}'", .{ps.text});
        const args = try a.alloc(Term, 2);
        args[0] = l;
        args[1] = r;
        try body.append(a, .{ .kind = .cmp, .op = op, .args = args, .line = line });
        return null;
    }
};

// ---------------------------------------------------------------- evaluation

const Range = enum { old, delta, full };

/// One way to evaluate a rule: the body in a chosen order, with what is known bound at each step.
const Step = struct {
    lit: u32, // index into rule.body
    range: Range,
    mask: u32 = 0, // columns bound before this step (pos/neg)
    index: u32 = NONE, // which index of the relation answers the mask
    anon: u32 = 0, // neg: columns that are `_`
};

const Plan = struct {
    rule: u32,
    steps: []Step,
};

const Pending = struct { rel: u32, start: u32, prov: Prov };

// The facts found in one pass wait in a list before they are added; the list holds each one once, so a fact found by
// many derivations in the same pass costs one entry, and the budget counts distinct facts (found by R2: points-to on
// 5,000 statements was refused at 475,889 facts held, its pending list full of the same facts).
fn pendHash(rel: u32, vals: []const u32) u64 {
    var h = std.hash.Wyhash.init(@as(u64, rel) *% 0x9e3779b97f4a7c15);
    h.update(std.mem.sliceAsBytes(vals));
    return h.final();
}
const PendKey = struct { rel: u32, vals: []const u32 };
const PendCtx = struct {
    e: *const Eval,
    pub fn hash(c: PendCtx, k: u32) u64 {
        const pd = c.e.pend.items[k];
        return pendHash(pd.rel, c.e.pendVals(pd));
    }
    pub fn eql(c: PendCtx, a: u32, b: u32) bool {
        const pa = c.e.pend.items[a];
        const pb = c.e.pend.items[b];
        return pa.rel == pb.rel and std.mem.eql(u32, c.e.pendVals(pa), c.e.pendVals(pb));
    }
};
const PendKeyCtx = struct {
    e: *const Eval,
    pub fn hash(_: PendKeyCtx, k: PendKey) u64 {
        return pendHash(k.rel, k.vals);
    }
    pub fn eql(c: PendKeyCtx, a: PendKey, b: u32) bool {
        const pb = c.e.pend.items[b];
        return a.rel == pb.rel and std.mem.eql(u32, a.vals, c.e.pendVals(pb));
    }
};

const Eval = struct {
    p: *Program,
    a: Allocator,
    // per relation: round markers
    dstart: []u32,
    dend: []u32,
    // current join
    binding: []u32,
    chosen: []u32, // per body literal: the tuple index matched (pos), for provenance
    // facts found this pass, flushed after it
    pend_vals: std.ArrayListUnmanaged(u32) = .{},
    pend: std.ArrayListUnmanaged(Pending) = .{},
    pend_prems: std.ArrayListUnmanaged(PremRef) = .{},
    pend_set: std.HashMapUnmanaged(u32, void, PendCtx, 80) = .{},
    stop: Code = .none,

    fn init(p: *Program) !Eval {
        const n = p.rels.items.len;
        var maxv: u32 = 0;
        var maxb: usize = 0;
        for (p.rules.items) |r| {
            maxv = @max(maxv, r.nvars);
            maxb = @max(maxb, r.body.len);
        }
        return .{
            .p = p,
            .a = p.a,
            .dstart = try p.a.alloc(u32, n),
            .dend = try p.a.alloc(u32, n),
            .binding = try p.a.alloc(u32, maxv),
            .chosen = try p.a.alloc(u32, maxb),
        };
    }

    fn deinit(e: *Eval) void {
        e.a.free(e.dstart);
        e.a.free(e.dend);
        e.a.free(e.binding);
        e.a.free(e.chosen);
        e.pend_vals.deinit(e.a);
        e.pend.deinit(e.a);
        e.pend_prems.deinit(e.a);
        e.pend_set.deinit(e.a);
    }

    fn runAll(e: *Eval) Code {
        const p = e.p;
        // the predicate graph over relation ids
        var edges = std.ArrayListUnmanaged(Edge){};
        defer edges.deinit(e.a);
        for (p.rules.items) |r| for (r.body) |l| if (l.kind != .cmp) {
            edges.append(e.a, .{ .from = l.pred, .to = r.head_pred, .neg = l.kind == .neg, .line = l.line }) catch return p.fail(.no_memory, 0, "out of memory", .{});
        };
        var g = Graph.build(e.a, p.rels.items.len, edges.items) catch return p.fail(.no_memory, 0, "out of memory", .{});
        defer g.deinit(e.a);
        // a component is numbered after every component it reaches: evaluate from the highest number down
        var c: u32 = g.ncomp;
        while (c > 0) {
            c -= 1;
            var any = false;
            for (p.rules.items) |r| if (g.comp[r.head_pred] == c) {
                any = true;
                break;
            };
            if (!any) continue;
            p.strata += 1;
            const code = e.stratum(&g, c);
            if (code != .none) return code;
        }
        return .none;
    }

    fn inComp(e: *Eval, g: *const Graph, c: u32, rel: u32) bool {
        _ = e;
        return g.comp[rel] == c;
    }

    fn stratum(e: *Eval, g: *const Graph, c: u32) Code {
        const p = e.p;
        // round 0: every rule of the layer against every fact (all ranges full)
        for (p.rels.items, 0..) |r, i| {
            e.dstart[i] = 0;
            e.dend[i] = r.count;
        }
        const mark = e.a.alloc(u32, p.rels.items.len) catch return p.fail(.no_memory, 0, "out of memory", .{});
        defer e.a.free(mark);
        for (p.rels.items, 0..) |r, i| mark[i] = r.count;
        p.rounds += 1;
        for (p.rules.items, 0..) |r, ri| if (g.comp[r.head_pred] == c) {
            const code = e.evalRule(@intCast(ri), NONE, g, c);
            if (code != .none) return code;
        };
        // then semi-naive rounds over the rules that read this layer
        while (true) {
            var grew = false;
            for (p.rels.items, 0..) |r, i| {
                e.dstart[i] = mark[i];
                e.dend[i] = r.count;
                if (g.comp[i] == c and r.count > mark[i]) grew = true;
            }
            if (!grew) break;
            for (p.rels.items, 0..) |r, i| mark[i] = r.count;
            p.rounds += 1;
            for (p.rules.items, 0..) |r, ri| if (g.comp[r.head_pred] == c) {
                for (r.body, 0..) |l, li| if (l.kind == .pos and g.comp[l.pred] == c) {
                    const code = e.evalRule(@intCast(ri), @intCast(li), g, c);
                    if (code != .none) return code;
                };
            };
        }
        return .none;
    }

    /// Evaluate one rule. `dl` is the body literal read from the delta (NONE in round 0, where every range is full).
    fn evalRule(e: *Eval, ri: u32, dl: u32, g: *const Graph, c: u32) Code {
        const p = e.p;
        const r = p.rules.items[ri];
        var steps_buf: [64]Step = undefined;
        const steps = e.plan(r, dl, g, c, &steps_buf) catch return p.fail(.no_memory, 0, "out of memory", .{});
        e.join(r, ri, steps, 0);
        if (e.stop != .none) return e.stop;
        return e.flush();
    }

    /// Order the body: the delta literal first, then the positive literal with the most bound columns, each filter
    /// (negation, comparison) as soon as its variables are bound.
    fn plan(e: *Eval, r: Rule, dl: u32, g: *const Graph, c: u32, buf: *[64]Step) ![]Step {
        const p = e.p;
        var bound: [256]bool = undefined;
        @memset(bound[0..r.nvars], false);
        var used: [64]bool = undefined;
        @memset(used[0..r.body.len], false);
        var n: usize = 0;
        const Helper = struct {
            fn maskOf(lit: Lit, b: []const bool) u32 {
                var m: u32 = 0;
                for (lit.args, 0..) |t, i| if (!t.is_var or b[t.id]) {
                    m |= @as(u32, 1) << @intCast(i);
                };
                return m;
            }
            fn ready(lit: Lit, b: []const bool, names: [][]const u8) bool {
                for (lit.args) |t| if (t.is_var and !b[t.id] and !(lit.kind == .neg and isAnon(names[t.id]))) return false;
                return true;
            }
        };
        var remaining: usize = r.body.len;
        while (remaining > 0) {
            // filters first, as soon as they can run
            var placed = false;
            for (r.body, 0..) |l, li| {
                if (used[li] or l.kind == .pos) continue;
                if (Helper.ready(l, bound[0..r.nvars], r.var_names)) {
                    var st = Step{ .lit = @intCast(li), .range = .full };
                    if (l.kind == .neg) {
                        var anon: u32 = 0;
                        for (l.args, 0..) |t, i| if (t.is_var and !bound[t.id]) {
                            anon |= @as(u32, 1) << @intCast(i);
                        };
                        st.anon = anon;
                        st.mask = Helper.maskOf(l, bound[0..r.nvars]) & ~anon;
                        if (anon != 0) st.index = try e.indexFor(l.pred, st.mask);
                    }
                    buf[n] = st;
                    n += 1;
                    used[li] = true;
                    remaining -= 1;
                    placed = true;
                }
            }
            if (placed) continue;
            // the next positive literal
            var best: u32 = NONE;
            if (dl != NONE and !used[dl]) {
                best = dl;
            } else {
                var best_score: i32 = -1;
                for (r.body, 0..) |l, li| {
                    if (used[li] or l.kind != .pos) continue;
                    const score: i32 = @popCount(Helper.maskOf(l, bound[0..r.nvars]));
                    if (score > best_score) {
                        best_score = score;
                        best = @intCast(li);
                    }
                }
            }
            if (best == NONE) unreachable; // the court guarantees every filter is bound by positive literals
            const l = r.body[best];
            var range: Range = .full;
            if (dl != NONE and g.comp[l.pred] == c) {
                if (best == dl) range = .delta else if (best < dl) range = .old else range = .full;
            }
            const mask = Helper.maskOf(l, bound[0..r.nvars]);
            var st = Step{ .lit = best, .range = range, .mask = mask };
            if (mask != 0) st.index = try e.indexFor(l.pred, mask);
            buf[n] = st;
            n += 1;
            used[best] = true;
            remaining -= 1;
            for (l.args) |t| if (t.is_var) {
                bound[t.id] = true;
            };
        }
        _ = p;
        return buf[0..n];
    }

    fn indexFor(e: *Eval, rel: u32, mask: u32) !u32 {
        const r = e.p.rels.items[rel];
        for (r.indexes.items, 0..) |ix, i| if (ix.mask == mask) return @intCast(i);
        try r.indexes.append(e.a, .{ .mask = mask });
        return @intCast(r.indexes.items.len - 1);
    }

    fn ensureIndexed(e: *Eval, r: *Relation, ix: *Index) !void {
        while (ix.upto < r.count) : (ix.upto += 1) {
            const h = projHash(r.tuple(ix.upto), ix.mask);
            const gop = try ix.map.getOrPut(e.a, h);
            if (!gop.found_existing) gop.value_ptr.* = .{};
            try gop.value_ptr.append(e.a, ix.upto);
        }
    }

    fn rangeOf(e: *Eval, rel: u32, range: Range) struct { lo: u32, hi: u32 } {
        return switch (range) {
            .old => .{ .lo = 0, .hi = e.dstart[rel] },
            .delta => .{ .lo = e.dstart[rel], .hi = e.dend[rel] },
            .full => .{ .lo = 0, .hi = e.dend[rel] },
        };
    }

    fn valueOf(e: *Eval, t: Term) u32 {
        return if (t.is_var) e.binding[t.id] else t.id;
    }

    fn join(e: *Eval, r: Rule, ri: u32, steps: []const Step, k: usize) void {
        if (e.stop != .none) return;
        if (k == steps.len) return e.emit(r, ri);
        const p = e.p;
        const st = steps[k];
        const l = r.body[st.lit];
        switch (l.kind) {
            .cmp => {
                if (e.compare(l.op, e.valueOf(l.args[0]), e.valueOf(l.args[1]))) e.join(r, ri, steps, k + 1);
            },
            .neg => {
                const rel = p.rels.items[l.pred];
                var key: [MAX_ARITY]u32 = undefined;
                for (l.args, 0..) |t, i| key[i] = if (st.anon & (@as(u32, 1) << @intCast(i)) != 0) 0 else e.valueOf(t);
                var found = false;
                if (st.anon == 0) {
                    found = rel.set.containsAdapted(@as([]const u32, key[0..l.args.len]), KeyCtx{ .rel = rel });
                } else if (st.mask == 0) {
                    found = rel.count > 0;
                } else {
                    const ix = &rel.indexes.items[st.index];
                    e.ensureIndexed(rel, ix) catch {
                        e.stop = p.fail(.no_memory, 0, "out of memory", .{});
                        return;
                    };
                    if (ix.map.get(projHash(key[0..l.args.len], st.mask))) |list| {
                        for (list.items) |ti| if (matches(rel.tuple(ti), key[0..l.args.len], st.mask)) {
                            found = true;
                            break;
                        };
                    }
                }
                if (!found) e.join(r, ri, steps, k + 1);
            },
            .pos => {
                const rel = p.rels.items[l.pred];
                const rg = e.rangeOf(l.pred, st.range);
                if (rg.lo >= rg.hi) return;
                var key: [MAX_ARITY]u32 = undefined;
                for (l.args, 0..) |t, i| key[i] = if (st.mask & (@as(u32, 1) << @intCast(i)) != 0) e.valueOf(t) else 0;
                if (st.mask == 0) {
                    var ti = rg.lo;
                    while (ti < rg.hi) : (ti += 1) {
                        e.tryTuple(r, ri, steps, k, l, rel, ti);
                        if (e.stop != .none) return;
                    }
                } else {
                    const ix = &rel.indexes.items[st.index];
                    e.ensureIndexed(rel, ix) catch {
                        e.stop = p.fail(.no_memory, 0, "out of memory", .{});
                        return;
                    };
                    const list = ix.map.get(projHash(key[0..l.args.len], st.mask)) orelse return;
                    // the list is ascending: start at the range's low end
                    var lo: usize = 0;
                    var hi: usize = list.items.len;
                    while (lo < hi) {
                        const mid = (lo + hi) / 2;
                        if (list.items[mid] < rg.lo) lo = mid + 1 else hi = mid;
                    }
                    var j = lo;
                    while (j < list.items.len) : (j += 1) {
                        const ti = list.items[j];
                        if (ti >= rg.hi) break;
                        if (!matches(rel.tuple(ti), key[0..l.args.len], st.mask)) continue;
                        e.tryTuple(r, ri, steps, k, l, rel, ti);
                        if (e.stop != .none) return;
                    }
                }
            },
        }
    }

    fn tryTuple(e: *Eval, r: Rule, ri: u32, steps: []const Step, k: usize, l: Lit, rel: *const Relation, ti: u32) void {
        const t = rel.tuple(ti);
        // bind the unbound variables; a variable seen twice in this literal must agree with itself
        var newly: u32 = 0;
        var ok = true;
        for (l.args, 0..) |a, i| {
            if (!a.is_var) {
                if (t[i] != a.id) {
                    ok = false;
                    break;
                }
                continue;
            }
            const bit = @as(u32, 1) << @intCast(i);
            if (steps[k].mask & bit != 0) {
                if (e.binding[a.id] != t[i]) {
                    ok = false;
                    break;
                }
                continue;
            }
            // first occurrence in this literal binds; a later one checks
            var first = true;
            for (l.args[0..i]) |b| if (b.is_var and b.id == a.id) {
                first = false;
            };
            if (first) {
                e.binding[a.id] = t[i];
                newly |= bit;
            } else if (e.binding[a.id] != t[i]) {
                ok = false;
                break;
            }
        }
        if (!ok) return;
        e.chosen[steps[k].lit] = ti;
        e.join(r, ri, steps, k + 1);
    }

    fn compare(e: *Eval, op: Op, x: u32, y: u32) bool {
        const p = e.p;
        switch (op) {
            .eq => return x == y,
            .ne => return x != y,
            else => {},
        }
        const nx = p.nums.items[x];
        const ny = p.nums.items[y];
        const ord: std.math.Order = if (nx != null and ny != null)
            std.math.order(nx.?, ny.?)
        else
            std.mem.order(u8, p.syms.items[x], p.syms.items[y]);
        return switch (op) {
            .lt => ord == .lt,
            .gt => ord == .gt,
            .le => ord != .gt,
            .ge => ord != .lt,
            else => unreachable,
        };
    }

    fn emit(e: *Eval, r: Rule, ri: u32) void {
        const p = e.p;
        p.firings += 1;
        const rel = p.rels.items[r.head_pred];
        var t: [MAX_ARITY]u32 = undefined;
        for (r.head, 0..) |h, i| t[i] = e.valueOf(h);
        const key = t[0..r.head.len];
        if (rel.set.containsAdapted(@as([]const u32, key), KeyCtx{ .rel = rel })) return;
        // found already in this pass: the first derivation stands
        if (e.pend_set.containsAdapted(PendKey{ .rel = r.head_pred, .vals = key }, PendKeyCtx{ .e = e })) return;
        // the budget counts every fact held, and the distinct facts waiting to be added
        if (p.totalFacts() + e.pend.items.len + 1 > p.budget) {
            e.stop = p.fail(.budget_exceeded, r.line, "the run reached its fact budget of {d} ({s}, round {d}); the facts derived so far are kept", .{ p.budget, if (p.budget_declared) "declared" else "the default", p.rounds });
            return;
        }
        const start: u32 = @intCast(e.pend_vals.items.len);
        e.pend_vals.appendSlice(e.a, key) catch {
            e.stop = p.fail(.no_memory, 0, "out of memory", .{});
            return;
        };
        var pv = Prov{ .rule = ri, .prem = 0, .n = 0 };
        if (p.provenance) {
            pv.prem = @intCast(e.pend_prems.items.len);
            for (r.body, 0..) |l, li| if (l.kind == .pos) {
                e.pend_prems.append(e.a, .{ .rel = l.pred, .idx = e.chosen[li] }) catch {
                    e.stop = p.fail(.no_memory, 0, "out of memory", .{});
                    return;
                };
                pv.n += 1;
            };
        }
        e.pend.append(e.a, .{ .rel = r.head_pred, .start = start, .prov = pv }) catch {
            e.stop = p.fail(.no_memory, 0, "out of memory", .{});
            return;
        };
        e.pend_set.putContext(e.a, @intCast(e.pend.items.len - 1), {}, PendCtx{ .e = e }) catch {
            e.stop = p.fail(.no_memory, 0, "out of memory", .{});
        };
    }

    fn pendVals(e: *const Eval, pd: Pending) []const u32 {
        return e.pend_vals.items[pd.start .. pd.start + e.p.rels.items[pd.rel].arity];
    }

    fn flush(e: *Eval) Code {
        const p = e.p;
        defer {
            e.pend.clearRetainingCapacity();
            e.pend_vals.clearRetainingCapacity();
            e.pend_prems.clearRetainingCapacity();
            e.pend_set.clearRetainingCapacity();
        }
        for (e.pend.items) |pd| {
            const rel = p.rels.items[pd.rel];
            const key = e.pend_vals.items[pd.start .. pd.start + rel.arity];
            const gop = rel.set.getOrPutContextAdapted(e.a, @as([]const u32, key), KeyCtx{ .rel = rel }, IdxCtx{ .rel = rel }) catch return p.fail(.no_memory, 0, "out of memory", .{});
            if (gop.found_existing) continue; // found twice in one pass: the first derivation stands
            rel.data.appendSlice(e.a, key) catch return p.fail(.no_memory, 0, "out of memory", .{});
            gop.key_ptr.* = rel.count;
            rel.count += 1;
            p.derived += 1;
            if (p.provenance) {
                const at: u32 = @intCast(p.prems.items.len);
                p.prems.appendSlice(e.a, e.pend_prems.items[pd.prov.prem .. pd.prov.prem + pd.prov.n]) catch return p.fail(.no_memory, 0, "out of memory", .{});
                rel.prov.append(e.a, .{ .rule = pd.prov.rule, .prem = at, .n = pd.prov.n }) catch return p.fail(.no_memory, 0, "out of memory", .{});
            }
        }
        return .none;
    }
};

fn matches(t: []const u32, key: []const u32, mask: u32) bool {
    for (t, 0..) |v, i| if (mask & (@as(u32, 1) << @intCast(i)) != 0 and v != key[i]) return false;
    return true;
}

// ---------------------------------------------------------------- proofs

/// The proof of one fact, as lines "depth|fact|how": how is "given", "rule N: <text>", or "shown above".
pub fn proofLines(p: *Program, ref: PremRef, out: *std.ArrayListUnmanaged(u8), max_lines: u32) !u32 {
    var seen = std.AutoHashMapUnmanaged(u64, void){};
    defer seen.deinit(p.a);
    var n: u32 = 0;
    try proofRec(p, ref, 0, out, &seen, &n, max_lines);
    return n;
}

fn proofRec(p: *Program, ref: PremRef, depth: u32, out: *std.ArrayListUnmanaged(u8), seen: *std.AutoHashMapUnmanaged(u64, void), n: *u32, max_lines: u32) !void {
    if (n.* >= max_lines) return;
    const w = out.writer(p.a);
    n.* += 1;
    try w.print("{d}|", .{depth});
    try p.factText(ref, w);
    const key = (@as(u64, ref.rel) << 32) | ref.idx;
    const pv = p.provOf(ref) orelse {
        try w.writeAll("|no provenance kept\n");
        return;
    };
    if (pv.rule == NONE) {
        try w.writeAll("|given\n");
        return;
    }
    if (seen.contains(key)) {
        try w.writeAll("|shown above\n");
        return;
    }
    try seen.put(p.a, key, {});
    const r = p.rules.items[pv.rule];
    try w.print("|rule {d}: {s}\n", .{ pv.rule + 1, r.text });
    var i: u32 = 0;
    while (i < pv.n) : (i += 1) {
        const pr = p.prems.items[pv.prem + i];
        try proofRec(p, pr, depth + 1, out, seen, n, max_lines);
    }
}

// ---------------------------------------------------------------- C ABI

pub fn stz_logic_new() callconv(.c) ?*Program {
    return Program.create(std.heap.c_allocator) catch null;
}
pub fn stz_logic_free(p: ?*Program) callconv(.c) void {
    if (p) |x| x.destroy();
}
pub fn stz_logic_load(p: *Program, s: [*]const u8, n: usize) callconv(.c) c_int {
    return @intFromEnum(p.load(s[0..n]));
}
pub fn stz_logic_check(p: *Program, s: [*]const u8, n: usize) callconv(.c) c_int {
    return @intFromEnum(p.check(s[0..n]));
}
pub fn stz_logic_run(p: *Program) callconv(.c) c_int {
    return @intFromEnum(p.run());
}
pub fn stz_logic_set_budget(p: *Program, n: f64) callconv(.c) c_int {
    return @intFromEnum(p.setBudget(n));
}
pub fn stz_logic_set_provenance(p: *Program, on: c_int) callconv(.c) void {
    p.provenance = on != 0;
    p.ran = false;
}
pub fn stz_logic_count(p: *Program, s: [*]const u8, n: usize) callconv(.c) u32 {
    return p.countOf(s[0..n]);
}

// ---------------------------------------------------------------- tests

const T = std.testing;

fn factsOf(p: *Program, pred: []const u8, buf: *std.ArrayListUnmanaged(u8)) ![]const u8 {
    buf.clearRetainingCapacity();
    const rid = p.relFind(pred) orelse return buf.items;
    const r = p.rels.items[rid];
    // sorted text, one fact a line
    var lines = std.ArrayListUnmanaged([]u8){};
    defer {
        for (lines.items) |l| T.allocator.free(l);
        lines.deinit(T.allocator);
    }
    var i: u32 = 0;
    while (i < r.count) : (i += 1) {
        var one = std.ArrayListUnmanaged(u8){};
        try p.factText(.{ .rel = rid, .idx = i }, one.writer(T.allocator));
        try lines.append(T.allocator, try one.toOwnedSlice(T.allocator));
    }
    std.mem.sort([]u8, lines.items, {}, struct {
        fn lt(_: void, a: []u8, b: []u8) bool {
            return std.mem.order(u8, a, b) == .lt;
        }
    }.lt);
    for (lines.items) |l| {
        try buf.appendSlice(T.allocator, l);
        try buf.append(T.allocator, ' ');
    }
    return buf.items;
}

test "transitive closure on a chain" {
    const p = try Program.create(T.allocator);
    defer p.destroy();
    try T.expectEqual(Code.none, p.load(
        \\edge(a, b). edge(b, c). edge(c, d).
        \\path(X, Y) :- edge(X, Y).
        \\path(X, Z) :- path(X, Y), edge(Y, Z).
    ));
    try T.expectEqual(Code.none, p.run());
    var buf = std.ArrayListUnmanaged(u8){};
    defer buf.deinit(T.allocator);
    try T.expectEqualStrings("path(a, b) path(a, c) path(a, d) path(b, c) path(b, d) path(c, d) ", try factsOf(p, "path", &buf));
    try T.expectEqual(@as(u64, 6), p.derived);
}

test "stratified negation and comparisons" {
    const p = try Program.create(T.allocator);
    defer p.destroy();
    try T.expectEqual(Code.none, p.load(
        \\node(a). node(b). node(c). edge(a, b). rank(a, 1). rank(b, 2). rank(c, 10).
        \\linked(X) :- edge(X, _).
        \\linked(Y) :- edge(_, Y).
        \\lonely(X) :- node(X), not linked(X).
        \\higher(X, Y) :- rank(X, A), rank(Y, B), A > B.
        \\nosucc(X) :- node(X), not edge(X, _).
    ));
    try T.expectEqual(Code.none, p.run());
    var buf = std.ArrayListUnmanaged(u8){};
    defer buf.deinit(T.allocator);
    try T.expectEqualStrings("lonely(c) ", try factsOf(p, "lonely", &buf));
    try T.expectEqualStrings("higher(b, a) higher(c, a) higher(c, b) ", try factsOf(p, "higher", &buf));
    try T.expectEqualStrings("nosucc(b) nosucc(c) ", try factsOf(p, "nosucc", &buf));
}

test "the court refuses" {
    const cases = [_]struct { src: []const u8, code: Code }{
        .{ .src = "p(X).", .code = .unsafe_head },
        .{ .src = "p(X) :- q(Y).", .code = .unsafe_head },
        .{ .src = "p(X) :- q(X), not r(Y).", .code = .unsafe_negation },
        .{ .src = "p(X) :- q(X), X < Y.", .code = .unsafe_comparison },
        .{ .src = "p(X) :- q(X), not p(X).", .code = .negation_cycle },
        .{ .src = "p(X) :- q(X), not r(X). r(X) :- p(X).", .code = .negation_cycle },
        .{ .src = "p(a). p(a, b).", .code = .arity },
        .{ .src = "#budget lots.", .code = .budget_unreadable },
        .{ .src = "#budget 0.", .code = .budget_unreadable },
        .{ .src = "p(a) :- .", .code = .syntax },
        .{ .src = "p(X) :- q(X), _ < X.", .code = .unsafe_comparison },
        .{ .src = "p(_) :- q(a).", .code = .unsafe_head },
    };
    for (cases) |cs| {
        const p = try Program.create(T.allocator);
        defer p.destroy();
        const got = p.load(cs.src);
        if (got != cs.code) {
            std.debug.print("case '{s}': got {s} ({s})\n", .{ cs.src, got.name(), p.errorText() });
            return error.TestUnexpectedResult;
        }
    }
}

test "the budget counts distinct facts: many derivations of one fact in a pass cost one" {
    const p = try Program.create(T.allocator);
    defer p.destroy();
    // 20 given facts and one derived fact, found 20 times in one pass: 21 facts, within a budget of 25
    try T.expectEqual(Code.none, p.load(
        \\#budget 25.
        \\e(a, 1). e(a, 2). e(a, 3). e(a, 4). e(a, 5). e(a, 6). e(a, 7). e(a, 8). e(a, 9). e(a, 10).
        \\e(b, 1). e(b, 2). e(b, 3). e(b, 4). e(b, 5). e(b, 6). e(b, 7). e(b, 8). e(b, 9). e(b, 10).
        \\any :- e(X, Y).
    ));
    try T.expectEqual(Code.none, p.run());
    try T.expectEqual(@as(u64, 21), p.totalFacts());
}

test "budget refuses past it and keeps what it had" {
    const p = try Program.create(T.allocator);
    defer p.destroy();
    try T.expectEqual(Code.none, p.load(
        \\#budget 8.
        \\edge(a, b). edge(b, c). edge(c, d). edge(d, e).
        \\path(X, Y) :- edge(X, Y).
        \\path(X, Z) :- path(X, Y), edge(Y, Z).
    ));
    try T.expectEqual(Code.budget_exceeded, p.run());
    try T.expect(p.totalFacts() <= 8);
}

test "proof of a derived fact" {
    const p = try Program.create(T.allocator);
    defer p.destroy();
    try T.expectEqual(Code.none, p.load(
        \\edge(a, b). edge(b, c).
        \\path(X, Y) :- edge(X, Y).
        \\path(X, Z) :- path(X, Y), edge(Y, Z).
    ));
    try T.expectEqual(Code.none, p.run());
    const ref = p.findFact("path", &.{ "a", "c" }).?;
    var out = std.ArrayListUnmanaged(u8){};
    defer out.deinit(p.a);
    _ = try proofLines(p, ref, &out, 1000);
    try T.expectEqualStrings(
        \\0|path(a, c)|rule 2: path(X, Z) :- path(X, Y), edge(Y, Z).
        \\1|path(a, b)|rule 1: path(X, Y) :- edge(X, Y).
        \\2|edge(a, b)|given
        \\1|edge(b, c)|given
        \\
    , out.items);
}

test "same generation, no memory leak, bulk facts" {
    const p = try Program.create(T.allocator);
    defer p.destroy();
    try T.expectEqual(Code.none, p.addFacts("par", 2, &.{ "b", "a", "c", "a", "d", "b", "e", "c" }));
    try T.expectEqual(Code.none, p.load(
        \\sg(X, X) :- par(X, _).
        \\sg(X, X) :- par(_, X).
        \\sg(X, Y) :- par(X, XP), sg(XP, YP), par(Y, YP).
    ));
    try T.expectEqual(Code.none, p.run());
    try T.expect(p.has("sg", &.{ "d", "e" }));
    try T.expect(p.has("sg", &.{ "b", "c" }));
    try T.expect(!p.has("sg", &.{ "b", "d" }));
    try T.expectEqual(Code.arity, p.addFacts("par", 3, &.{ "a", "b", "c" }));
}
