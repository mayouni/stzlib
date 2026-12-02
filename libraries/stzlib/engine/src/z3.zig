//! stz_z3 -- satisfiability modulo theories: Z3 5.3.3, vendored (stzlib-logic R8, LOGIC-Z3-SIZE-01 (b), ruled by the
//! Principal 2026-12-02: "Yes, vendor it").
//!
//! One call: a script in SMT-LIB 2 (declare-const, assert, check-sat, get-value, get-model ...) is evaluated by Z3's
//! own command interpreter, in a context of its own, and Z3's output is returned as text -- exactly what Z3 prints,
//! one answer per line ("sat", "unsat", "unknown", the values asked for). Z3 decides over integers, reals,
//! bit-vectors, arrays, strings and uninterpreted functions with quantifiers, where Kissat, clingo and tier 3 decide
//! over finite things.
//!
//! Budgets: a number of milliseconds -- a watchdog thread calls Z3_interrupt at the deadline, and the check that was
//! running answers "unknown" -- and a number of megabytes, Z3's own memory_max_size. Refusals, named, before Z3 sees
//! the script: LOGIC-SMT-EMPTY, LOGIC-SMT-TOO-LARGE (over 16 MB), LOGIC-SMT-SYNTAX (a zero byte),
//! LOGIC-SMT-BUDGET-UNREADABLE (in the bridge). After: LOGIC-SMT-ERROR,
//! with Z3's own output and message (a parse error, an unknown symbol, a sort error, memory out).
//!
//! Z3's DEFAULT error handler prints and calls exit(1): one misspelt symbol would end the caller's process. Every
//! context made here gets a handler that does nothing, and the error is read with Z3_get_error_code instead.

const std = @import("std");
const Allocator = std.mem.Allocator;

const Config = opaque {};
const Context = opaque {};
const ErrorHandler = *const fn (c: ?*Context, e: c_int) callconv(.c) void;

extern fn Z3_mk_config() ?*Config;
extern fn Z3_del_config(c: *Config) void;
extern fn Z3_set_param_value(c: *Config, id: [*:0]const u8, value: [*:0]const u8) void;
extern fn Z3_mk_context(c: *Config) ?*Context;
extern fn Z3_del_context(c: *Context) void;
extern fn Z3_set_error_handler(c: *Context, h: ?ErrorHandler) void;
extern fn Z3_eval_smtlib2_string(c: *Context, str: [*:0]const u8) ?[*:0]const u8;
extern fn Z3_get_error_code(c: *Context) c_int;
extern fn Z3_get_error_msg(c: *Context, e: c_int) ?[*:0]const u8;
extern fn Z3_interrupt(c: *Context) void;
extern fn Z3_global_param_set(id: [*:0]const u8, value: [*:0]const u8) void;
extern fn Z3_get_version(major: *c_uint, minor: *c_uint, build: *c_uint, revision: *c_uint) void;

pub const max_script = 16 * 1024 * 1024;

pub const Status = enum(u8) {
    answered = 0, // Z3 read the whole script; the text is its output
    stopped = 1, // the time budget ran out; the check that was running answered "unknown"
    z3_error = 2, // LOGIC-SMT-ERROR: Z3 reported an error; the text is its output, then its message
    refused = 3, // refused before Z3 saw the script; the text names the refusal
};

pub const Result = struct {
    status: Status,
    text: []u8, // owned by the caller's allocator
    ms: u64,
};

fn quietHandler(c: ?*Context, e: c_int) callconv(.c) void {
    _ = c;
    _ = e;
}

const Dog = struct {
    ctx: *Context,
    deadline_ns: u64,
    done: std.Thread.ResetEvent = .{},
    fired: bool = false,

    fn run(d: *Dog) void {
        d.done.timedWait(d.deadline_ns) catch {
            d.fired = true;
            Z3_interrupt(d.ctx);
        };
    }
};

fn refuse(a: Allocator, comptime fmt: []const u8, args: anytype) !Result {
    return .{ .status = .refused, .text = try std.fmt.allocPrint(a, fmt, args), .ms = 0 };
}

/// The version of the vendored Z3, such as "5.3.3".
pub fn version(buf: []u8) []const u8 {
    var ma: c_uint = 0;
    var mi: c_uint = 0;
    var bu: c_uint = 0;
    var re: c_uint = 0;
    Z3_get_version(&ma, &mi, &bu, &re);
    return std.fmt.bufPrint(buf, "{d}.{d}.{d}", .{ ma, mi, bu }) catch "";
}

/// Evaluates an SMT-LIB 2 script within `ms` milliseconds and `mb` megabytes (0: no limit of that kind).
pub fn eval(a: Allocator, script: []const u8, ms: u32, mb: u32) !Result {
    if (std.mem.trim(u8, script, " \t\r\n").len == 0) return refuse(a, "LOGIC-SMT-EMPTY: the script is empty", .{});
    if (script.len > max_script) return refuse(a, "LOGIC-SMT-TOO-LARGE: the script is {d} bytes; the most is {d}", .{ script.len, max_script });
    if (std.mem.indexOfScalar(u8, script, 0) != null) return refuse(a, "LOGIC-SMT-SYNTAX: the script holds a zero byte", .{});
    const z = try a.dupeZ(u8, script);
    defer a.free(z);

    // memory_max_size is Z3's own, process-wide: set on every call, so one call's budget is never another's
    var mbuf: [16]u8 = undefined;
    const mtext = std.fmt.bufPrintZ(&mbuf, "{d}", .{mb}) catch unreachable;
    Z3_global_param_set("memory_max_size", mtext.ptr);

    const cfg = Z3_mk_config() orelse return error.OutOfMemory;
    Z3_set_param_value(cfg, "model", "true");
    const ctx = Z3_mk_context(cfg) orelse {
        Z3_del_config(cfg);
        return error.OutOfMemory;
    };
    Z3_del_config(cfg);
    defer Z3_del_context(ctx);
    Z3_set_error_handler(ctx, &quietHandler);

    var timer = std.time.Timer.start() catch unreachable;
    var dog = Dog{ .ctx = ctx, .deadline_ns = @as(u64, ms) * std.time.ns_per_ms };
    var thread: ?std.Thread = null;
    if (ms > 0) thread = try std.Thread.spawn(.{}, Dog.run, .{&dog});
    const out = Z3_eval_smtlib2_string(ctx, z.ptr);
    if (thread) |t| {
        dog.done.set();
        t.join();
    }
    const elapsed = timer.read() / std.time.ns_per_ms;
    const text: []const u8 = if (out) |o| std.mem.span(o) else "";
    const code = Z3_get_error_code(ctx);
    if (dog.fired) return .{ .status = .stopped, .text = try a.dupe(u8, text), .ms = elapsed };
    if (code != 0) {
        const msg: []const u8 = if (Z3_get_error_msg(ctx, code)) |m| std.mem.span(m) else "";
        const both = if (std.mem.indexOf(u8, text, msg) != null or msg.len == 0)
            try std.fmt.allocPrint(a, "LOGIC-SMT-ERROR: {s}", .{text})
        else
            try std.fmt.allocPrint(a, "LOGIC-SMT-ERROR: {s}{s}{s}", .{ text, if (text.len > 0) "\n" else "", msg });
        return .{ .status = .z3_error, .text = both, .ms = elapsed };
    }
    return .{ .status = .answered, .text = try a.dupe(u8, text), .ms = elapsed };
}
