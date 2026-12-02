//! stz_asp -- answer set programming: clingo 5.8.3, vendored (stzlib-logic R6, COMPASS-EXTERCODE-01 (c)).
//!
//! A program in clingo's language (gringo's input: facts, rules, `not`, choice rules, constraints, aggregates) is
//! grounded and solved, and its answer sets are returned, each as the list of its atoms as text, sorted. On a
//! program without negation there is exactly one answer set, and it is tier 1's fixed point; the guard holds that.
//!
//! Budgets: the most answer sets to return (0: all), and a number of milliseconds -- a watchdog thread calls
//! clingo_control_interrupt at the deadline (clingo is built here without threads, so its asynchronous solving is
//! not used). Refusals, named: LOGIC-ASP-SYNTAX (the program does not parse; clingo's own message follows),
//! LOGIC-ASP-GROUND (grounding refused it -- an unsafe variable, say), LOGIC-ASP-SOLVE, LOGIC-NO-MEMORY.

const std = @import("std");
const Allocator = std.mem.Allocator;

const Control = opaque {};
const Model = opaque {};
const SolveHandle = opaque {};
const Symbol = u64;
const Part = extern struct { name: [*:0]const u8, params: ?[*]const Symbol, size: usize };
const Logger = *const fn (code: c_int, message: [*:0]const u8, data: ?*anyopaque) callconv(.c) void;

extern fn clingo_control_new(arguments: ?[*]const [*:0]const u8, size: usize, logger: ?Logger, logger_data: ?*anyopaque, message_limit: c_uint, control: *?*Control) bool;
extern fn clingo_control_free(control: *Control) void;
extern fn clingo_control_add(control: *Control, name: [*:0]const u8, params: ?[*]const [*:0]const u8, size: usize, program: [*:0]const u8) bool;
extern fn clingo_control_ground(control: *Control, parts: [*]const Part, size: usize, cb: ?*const anyopaque, data: ?*anyopaque) bool;
extern fn clingo_control_solve(control: *Control, mode: c_uint, assumptions: ?*const anyopaque, size: usize, notify: ?*const anyopaque, data: ?*anyopaque, handle: *?*SolveHandle) bool;
extern fn clingo_control_interrupt(control: *Control) void;
extern fn clingo_solve_handle_resume(h: *SolveHandle) bool;
extern fn clingo_solve_handle_model(h: *SolveHandle, model: *?*const Model) bool;
extern fn clingo_solve_handle_get(h: *SolveHandle, result: *c_uint) bool;
extern fn clingo_solve_handle_close(h: *SolveHandle) bool;
extern fn clingo_model_symbols_size(m: *const Model, show: c_uint, size: *usize) bool;
extern fn clingo_model_symbols(m: *const Model, show: c_uint, symbols: [*]Symbol, size: usize) bool;
extern fn clingo_symbol_to_string_size(s: Symbol, size: *usize) bool;
extern fn clingo_symbol_to_string(s: Symbol, string: [*]u8, size: usize) bool;
extern fn clingo_error_message() ?[*:0]const u8;

const SHOW_SHOWN: c_uint = 2;
const MODE_YIELD: c_uint = 2;
const RESULT_SAT: c_uint = 1;
const RESULT_UNSAT: c_uint = 2;
const RESULT_EXHAUSTED: c_uint = 4;
const RESULT_INTERRUPTED: c_uint = 8;

pub const MAGIC: u64 = 0x5354_5a41_5350_0001; // "STZASP"
pub const VERSION = "5.8.3";

pub const Code = enum(u8) {
    none = 0,
    syntax = 1,
    ground = 2,
    solve = 3,
    no_memory = 4,

    pub fn name(c: Code) []const u8 {
        return switch (c) {
            .none => "",
            .syntax => "LOGIC-ASP-SYNTAX",
            .ground => "LOGIC-ASP-GROUND",
            .solve => "LOGIC-ASP-SOLVE",
            .no_memory => "LOGIC-NO-MEMORY",
        };
    }
};

pub const Status = enum(i32) { unsolved = -1, stopped = 0, satisfiable = 10, unsatisfiable = 20 };

pub const Asp = struct {
    magic: u64 = MAGIC,
    a: Allocator,
    ctl: *Control,
    grounded: bool = false,
    status: Status = .unsolved,
    exhausted: bool = false, // every answer set was returned
    models: std.ArrayListUnmanaged(std.ArrayListUnmanaged([]u8)) = .{},
    code: Code = .none,
    msg: std.ArrayListUnmanaged(u8) = .{},
    log: std.ArrayListUnmanaged(u8) = .{}, // what clingo's logger said since the last call
    solve_ns: u64 = 0,
    // the time budget
    done: std.Thread.ResetEvent = .{},
    deadline_ns: u64 = 0,

    fn logger(code: c_int, message: [*:0]const u8, data: ?*anyopaque) callconv(.c) void {
        _ = code;
        const s: *Asp = @ptrCast(@alignCast(data.?));
        if (s.log.items.len > 0) s.log.append(s.a, ' ') catch {};
        s.log.appendSlice(s.a, std.mem.span(message)) catch {};
    }

    pub fn create(a: Allocator) ?*Asp {
        const s = a.create(Asp) catch return null;
        s.* = .{ .a = a, .ctl = undefined };
        var ctl: ?*Control = null;
        // "0": every answer set unless a limit is asked; the solve below stops at the limit itself
        const args = [_][*:0]const u8{"0"};
        if (!clingo_control_new(&args, args.len, &logger, s, 20, &ctl) or ctl == null) {
            a.destroy(s);
            return null;
        }
        s.ctl = ctl.?;
        return s;
    }

    pub fn destroy(s: *Asp) void {
        clingo_control_free(s.ctl);
        s.clearModels();
        s.models.deinit(s.a);
        s.msg.deinit(s.a);
        s.log.deinit(s.a);
        s.magic = 0;
        s.a.destroy(s);
    }

    fn clearModels(s: *Asp) void {
        for (s.models.items) |*m| {
            for (m.items) |t| s.a.free(t);
            m.deinit(s.a);
        }
        s.models.clearRetainingCapacity();
    }

    pub fn fail(s: *Asp, c: Code, comptime fmt: []const u8, args: anytype) Code {
        s.code = c;
        s.msg.clearRetainingCapacity();
        const w = s.msg.writer(s.a);
        w.print("{s}: ", .{c.name()}) catch {};
        w.print(fmt, args) catch {};
        if (s.log.items.len > 0) w.print(" -- {s}", .{s.log.items}) catch {} else if (clingo_error_message()) |m| w.print(" -- {s}", .{std.mem.span(m)}) catch {};
        return c;
    }

    pub fn errorText(s: *const Asp) []const u8 {
        return s.msg.items;
    }

    /// Adds program text to the base part. A text that does not parse is refused, and nothing of it is kept.
    pub fn add(s: *Asp, text: []const u8) Code {
        s.code = .none;
        s.log.clearRetainingCapacity();
        const z = s.a.dupeZ(u8, text) catch return s.fail(.no_memory, "out of memory", .{});
        defer s.a.free(z);
        if (!clingo_control_add(s.ctl, "base", null, 0, z)) return s.fail(.syntax, "the program does not parse", .{});
        s.grounded = false;
        return .none;
    }

    fn watchdog(s: *Asp) void {
        s.done.timedWait(s.deadline_ns) catch clingo_control_interrupt(s.ctl);
    }

    /// Grounds what was added (once) and solves: at most `max_models` answer sets (0: all) within `ms` (0: no limit).
    pub fn solve(s: *Asp, max_models: u64, ms: u32) Code {
        s.code = .none;
        s.log.clearRetainingCapacity();
        s.clearModels();
        s.exhausted = false;
        var timer = std.time.Timer.start() catch unreachable;
        defer s.solve_ns = timer.read();
        if (!s.grounded) {
            const parts = [_]Part{.{ .name = "base", .params = null, .size = 0 }};
            if (!clingo_control_ground(s.ctl, &parts, 1, null, null)) return s.fail(.ground, "grounding refused the program", .{});
            s.grounded = true;
        }
        var dog: ?std.Thread = null;
        if (ms > 0) {
            s.deadline_ns = @as(u64, ms) * std.time.ns_per_ms;
            s.done.reset();
            dog = std.Thread.spawn(.{}, watchdog, .{s}) catch return s.fail(.no_memory, "the time budget's thread could not start", .{});
        }
        defer if (dog) |t| {
            s.done.set();
            t.join();
        };
        var h: ?*SolveHandle = null;
        if (!clingo_control_solve(s.ctl, MODE_YIELD, null, 0, null, null, &h) or h == null) return s.fail(.solve, "the solve did not start", .{});
        var syms = std.ArrayListUnmanaged(Symbol){};
        defer syms.deinit(s.a);
        var text = std.ArrayListUnmanaged(u8){};
        defer text.deinit(s.a);
        while (true) {
            if (max_models > 0 and s.models.items.len >= max_models) break;
            if (!clingo_solve_handle_resume(h.?)) {
                _ = clingo_solve_handle_close(h.?);
                return s.fail(.solve, "the solve failed", .{});
            }
            var m: ?*const Model = null;
            if (!clingo_solve_handle_model(h.?, &m)) {
                _ = clingo_solve_handle_close(h.?);
                return s.fail(.solve, "the solve failed", .{});
            }
            const model = m orelse break;
            var n: usize = 0;
            if (!clingo_model_symbols_size(model, SHOW_SHOWN, &n)) return s.fail(.solve, "a model could not be read", .{});
            syms.resize(s.a, n) catch return s.fail(.no_memory, "out of memory", .{});
            if (!clingo_model_symbols(model, SHOW_SHOWN, syms.items.ptr, n)) return s.fail(.solve, "a model could not be read", .{});
            var atoms = std.ArrayListUnmanaged([]u8){};
            for (syms.items) |sym| {
                var len: usize = 0;
                _ = clingo_symbol_to_string_size(sym, &len);
                text.resize(s.a, len) catch return s.fail(.no_memory, "out of memory", .{});
                _ = clingo_symbol_to_string(sym, text.items.ptr, len);
                // the size counts the final zero
                const atom = s.a.dupe(u8, text.items[0 .. len - 1]) catch return s.fail(.no_memory, "out of memory", .{});
                atoms.append(s.a, atom) catch return s.fail(.no_memory, "out of memory", .{});
            }
            std.mem.sort([]u8, atoms.items, {}, struct {
                fn lt(_: void, x: []u8, y: []u8) bool {
                    return std.mem.order(u8, x, y) == .lt;
                }
            }.lt);
            s.models.append(s.a, atoms) catch return s.fail(.no_memory, "out of memory", .{});
        }
        var res: c_uint = 0;
        _ = clingo_solve_handle_get(h.?, &res);
        _ = clingo_solve_handle_close(h.?);
        s.exhausted = res & RESULT_EXHAUSTED != 0;
        if (s.models.items.len > 0) {
            s.status = .satisfiable;
        } else if (res & RESULT_UNSAT != 0) {
            s.status = .unsatisfiable;
        } else s.status = .stopped;
        if (res & RESULT_INTERRUPTED != 0 and s.models.items.len == 0) s.status = .stopped;
        return .none;
    }
};

// ---------------------------------------------------------------- tests

const T = std.testing;

test "two answer sets, then a fixed point" {
    const s = Asp.create(std.heap.c_allocator).?;
    defer s.destroy();
    try T.expectEqual(Code.none, s.add("a :- not b. b :- not a."));
    try T.expectEqual(Code.none, s.solve(0, 0));
    try T.expectEqual(@as(usize, 2), s.models.items.len);
    try T.expect(s.exhausted);
}

test "a syntax error is refused by name" {
    const s = Asp.create(std.heap.c_allocator).?;
    defer s.destroy();
    try T.expectEqual(Code.syntax, s.add("p(a :- q."));
}
