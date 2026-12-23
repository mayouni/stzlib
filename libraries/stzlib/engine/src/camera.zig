//! camera.zig -- frames from a camera, through the operating system's own interface (IM10, REQ-01 of the vision harness).
//!
//! Media Foundation on Windows, V4L2 on Linux, and on every system the TEST CAMERA, number 0, which draws its frames: it
//! has settings, a clock and dropped frames like a real one, so all that stands on this file runs with no device.
//!
//! WHY ITS OWN DLL: a camera is a per-OS service, as a sound device and a voice are. stz_image stays portable. BYTES
//! cross to it, never a handle: a frame is RGB, 8 bits each, top row first, or a whole JPEG file (V4L2 cameras that
//! compress), and stz_image reads both.
//!
//! NOTHING HERE OPENS A CAMERA BY ITSELF. refresh() reads the list of devices the system keeps; only open() turns one on.
//!
//! ONE THREAD FOR EACH OPEN CAMERA reads without stopping and keeps the newest frame alone. A camera hands over old
//! frames first when nobody reads it, so a picture asked for now would show the past. grab() waits for a frame that was
//! not given before; the ones nobody took are counted.
//!
//! THE TIME OF A FRAME is the device's own stamp of its capture, moved to epoch milliseconds by reading both clocks
//! together. Where a driver gives none it is the moment of arrival, and timeKind() says which.
//!
//! A SETTING HAS ONE UNIT ON BOTH SYSTEMS: exposure in seconds (Windows keeps its base-2 logarithm, V4L2 counts 100
//! microseconds), white balance in kelvins; gain and focus are the driver's own numbers.

const std = @import("std");
const builtin = @import("builtin");
const is_windows = builtin.os.tag == .windows;
const is_linux = builtin.os.tag == .linux;
const alloc = std.heap.c_allocator;

const sys = if (is_windows) @cImport({
    @cDefine("_WIN32_WINNT", "0x0A00");
    @cDefine("WIN32_LEAN_AND_MEAN", "1");
    @cInclude("windows.h");
    @cInclude("objbase.h");
    @cInclude("mfapi.h");
    @cInclude("mfidl.h");
    @cInclude("mfreadwrite.h");
    @cInclude("strmif.h");
}) else if (is_linux) @cImport({
    @cInclude("fcntl.h");
    @cInclude("unistd.h");
    @cInclude("poll.h");
    @cInclude("errno.h");
    @cInclude("time.h");
    @cInclude("sys/ioctl.h");
    @cInclude("sys/mman.h");
    @cInclude("linux/videodev2.h");
}) else struct {};

// ---------------------------------------------------------------- errors

var err_buf: [512]u8 = @splat(0);
var err_len: usize = 0;

fn refuse(comptime fmt: []const u8, args: anytype) void {
    const s = std.fmt.bufPrint(&err_buf, fmt, args) catch "camera: refused";
    err_len = s.len;
}

pub fn lastError() []const u8 {
    return err_buf[0..err_len];
}

// ---------------------------------------------------------------- settings

pub const EXPOSURE = 1; // seconds
pub const GAIN = 2; // the driver's own number
pub const WHITE = 3; // kelvins
pub const FOCUS = 4; // the driver's own number

pub const Setting = struct { value: f64 = 0, auto: bool = false, min: f64 = 0, max: f64 = 0, can_auto: bool = false, can_lock: bool = false };

/// Windows writes an exposure as the base-2 logarithm of its seconds.
pub fn exposureFromLog(v: i64) f64 {
    return std.math.pow(f64, 2, @floatFromInt(v));
}
pub fn exposureToLog(s: f64) i64 {
    return @intFromFloat(@round(std.math.log2(s)));
}

// ---------------------------------------------------------------- pixels

fn clamp8(v: i32) u8 {
    return @intCast(std.math.clamp(v, 0, 255));
}

/// One pixel of BT.601 video-range YCbCr, the rule of a camera's YUY2.
pub fn yuvToRgb(y: u8, cb: u8, cr: u8) [3]u8 {
    const c = (@as(i32, y) - 16) * 298;
    const d = @as(i32, cb) - 128;
    const e = @as(i32, cr) - 128;
    return .{ clamp8((c + 409 * e + 128) >> 8), clamp8((c - 100 * d - 208 * e + 128) >> 8), clamp8((c + 516 * d + 128) >> 8) };
}

/// Two pixels in four bytes, Y0 Cb Y1 Cr, rows `stride` bytes apart.
pub fn yuyvToRgb(src: []const u8, w: usize, h: usize, stride: usize, out: []u8) void {
    for (0..h) |y| {
        const row = src[y * stride ..];
        for (0..w) |x| {
            const p = (x / 2) * 4;
            const px = yuvToRgb(row[p + (x % 2) * 2], row[p + 1], row[p + 3]);
            @memcpy(out[(y * w + x) * 3 ..][0..3], &px);
        }
    }
}

/// Blue, green, red and a spare byte; a negative stride means the bottom row comes first.
pub fn bgrxToRgb(src: []const u8, w: usize, h: usize, stride: isize, out: []u8) void {
    const step: usize = @abs(stride);
    for (0..h) |y| {
        const row = src[(if (stride < 0) h - 1 - y else y) * step ..];
        for (0..w) |x| {
            out[(y * w + x) * 3] = row[x * 4 + 2];
            out[(y * w + x) * 3 + 1] = row[x * 4 + 1];
            out[(y * w + x) * 3 + 2] = row[x * 4];
        }
    }
}

// ---------------------------------------------------------------- the list of cameras

const Entry = struct { name: []u8, id: []u8 };
var entries: std.ArrayList(Entry) = .empty;

fn clearEntries() void {
    for (entries.items) |e| {
        alloc.free(e.name);
        alloc.free(e.id);
    }
    entries.clearRetainingCapacity();
}

fn addEntry(name: []const u8, id: []const u8) void {
    const n = alloc.dupe(u8, name) catch return;
    const i = alloc.dupe(u8, id) catch return alloc.free(n);
    entries.append(alloc, .{ .name = n, .id = i }) catch {};
}

/// Reads the system's list again; answers how many cameras it holds, the test camera not counted. Opens none.
pub fn refresh() i64 {
    clearEntries();
    if (is_windows) Win.list() else if (is_linux) Lin.list();
    return @intCast(entries.items.len);
}

pub fn count() i64 {
    return @intCast(entries.items.len);
}
pub fn nameOf(i: i64) []const u8 {
    if (i == 0) return "test camera";
    if (i < 1 or i > entries.items.len) return "";
    return entries.items[@intCast(i - 1)].name;
}
pub fn idOf(i: i64) []const u8 {
    if (i == 0) return "test";
    if (i < 1 or i > entries.items.len) return "";
    return entries.items[@intCast(i - 1)].id;
}

/// The camera tier of this system: 2 Media Foundation, 1 V4L2, 0 the test camera alone.
pub fn tier() i64 {
    return if (is_windows) 2 else if (is_linux) 1 else 0;
}

// ---------------------------------------------------------------- an open camera

const Frame = struct {
    data: std.ArrayList(u8) = .empty,
    kind: u8 = 1, // 1 RGB, 2 a JPEG file
    w: u32 = 0,
    h: u32 = 0,
    time_ms: f64 = 0,
    at_capture: bool = false,
    number: u64 = 0,
};

const Kind = enum { none, demo, device, lost };

const Camera = struct {
    kind: Kind = .none,
    gen: u32 = 0,
    w: u32 = 0,
    h: u32 = 0,
    fps: f64 = 0,
    ended: std.Thread.ResetEvent = .{}, // the thread has given everything back and touches this camera no more
    stuck: bool = false, // the test camera's way of being a driver that never answers
    stop: std.atomic.Value(bool) = .init(false),
    m: std.Thread.Mutex = .{},
    cv: std.Thread.Condition = .{},
    newest: Frame = .{}, // what the thread wrote last
    given: Frame = .{}, // what grab() handed out: the caller reads it, the thread never touches it
    seen: u64 = 0,
    missed: u64 = 0,
    failed: bool = false,
    fail_code: u32 = 0,
    demo: Demo = .{},
    dev: if (is_windows) Win.Dev else if (is_linux) Lin.Dev else struct {} = .{},

    fn put(self: *Camera, w: u32, h: u32, size: usize, time_ms: f64, at_capture: bool, kind: u8) ?[]u8 {
        // called with the lock held
        self.newest.data.resize(alloc, size) catch return null;
        self.newest.w = w;
        self.newest.h = h;
        self.newest.kind = kind;
        self.newest.time_ms = time_ms;
        self.newest.at_capture = at_capture;
        self.newest.number += 1;
        return self.newest.data.items;
    }
    fn fail(self: *Camera, code: u32) void {
        self.m.lock();
        self.failed = true;
        self.fail_code = code;
        self.m.unlock();
        self.cv.broadcast();
    }
};

const SLOTS = 8;
var cams: [SLOTS]Camera = @splat(.{});

fn get(h: i64) ?*Camera {
    if (h > 0) {
        const s: usize = @intCast(@mod(h, 16));
        if (s < SLOTS and cams[s].kind != .none and cams[s].kind != .lost and cams[s].gen == @divFloor(h, 16)) return &cams[s];
    }
    refuse("this camera is not open", .{});
    return null;
}

pub fn open(index: i64, w: u32, h: u32, fps: f64) i64 {
    if (w < 16 or h < 16 or w > 16384 or h > 16384) {
        refuse("a frame of {d} by {d} is out of range: 16 to 16384 each way", .{ w, h });
        return 0;
    }
    if (!(fps > 0 and fps <= 1000)) {
        refuse("frames per second must be above 0 and at most 1000", .{});
        return 0;
    }
    if (index < 0 or index > entries.items.len) {
        refuse("there is no camera {d}: this machine lists {d}", .{ index, entries.items.len });
        return 0;
    }
    const s = for (&cams, 0..) |*c, i| {
        if (c.kind == .none) break i;
    } else {
        refuse("{d} cameras are open already; close one first", .{SLOTS});
        return 0;
    };
    const c = &cams[s];
    const gen = c.gen + 1;
    c.* = .{ .gen = gen, .w = w, .h = h, .fps = fps };
    if (index == 0) {
        c.kind = .demo;
    } else {
        const ok = if (is_windows) Win.turnOn(c, entries.items[@intCast(index - 1)].id) else if (is_linux) Lin.turnOn(c, entries.items[@intCast(index - 1)].id) else false;
        if (!ok) return 0;
        c.kind = .device;
    }
    const t = std.Thread.spawn(.{}, run, .{c}) catch {
        refuse("no thread for the camera", .{});
        giveBack(c);
        forget(c);
        return 0;
    };
    t.detach();
    return @as(i64, gen) * 16 + @as(i64, @intCast(s));
}

fn run(c: *Camera) void {
    if (c.kind == .demo) Demo.loop(c) else if (is_windows) Win.loop(c) else if (is_linux) Lin.loop(c);
    while (!c.stop.load(.acquire)) std.Thread.sleep(5 * std.time.ns_per_ms); // it failed: wait to be closed
    giveBack(c);
    c.ended.set();
}

fn giveBack(c: *Camera) void {
    if (c.kind == .demo) return;
    if (is_windows) Win.turnOff(c) else if (is_linux) Lin.turnOff(c);
}

fn forget(c: *Camera) void {
    c.newest.data.deinit(alloc);
    c.given.data.deinit(alloc);
    const gen = c.gen;
    c.* = .{ .gen = gen };
}

/// How long close() waits for the thread, which gives the camera back itself: between two frames it sees `stop` at once.
/// A driver that never answers must not hold the program: its camera is then lost, and its place is not used again,
/// because its thread may still wake and touch it.
var patience_ns: u64 = 3 * std.time.ns_per_s;

/// 1 when the camera was given back; 0 when it did not answer, or was not open.
pub fn close(h: i64) i64 {
    const c = get(h) orelse return 0;
    c.stop.store(true, .release);
    c.ended.timedWait(patience_ns) catch {
        c.kind = .lost;
        refuse("the camera did not answer when it was turned off; it is released when this program ends", .{});
        return 0;
    };
    forget(c);
    return 1;
}

pub fn openCount() i64 {
    var n: i64 = 0;
    for (&cams) |*c| {
        if (c.kind != .none and c.kind != .lost) n += 1;
    }
    return n;
}

/// Waits for a frame that was not given before: 1 and it is the current one, 0 when none came in time or the camera
/// stopped (lastError says which).
pub fn grab(h: i64, timeout_ms: u32) i64 {
    const c = get(h) orelse return 0;
    var clock = std.time.Timer.start() catch return 0;
    c.m.lock();
    defer c.m.unlock();
    while (c.newest.number <= c.seen) {
        if (c.failed) {
            refuse("the camera stopped giving frames (code 0x{x:0>8}): unplugged, or taken by another program", .{c.fail_code});
            return 0;
        }
        const spent = clock.read();
        const limit = @as(u64, timeout_ms) * std.time.ns_per_ms;
        if (spent >= limit) {
            refuse("no frame came in {d} ms", .{timeout_ms});
            return 0;
        }
        c.cv.timedWait(&c.m, limit - spent) catch {};
    }
    // before the first grab nobody was waiting, so nothing was missed
    if (c.seen > 0) c.missed += c.newest.number - c.seen - 1;
    c.seen = c.newest.number;
    std.mem.swap(std.ArrayList(u8), &c.given.data, &c.newest.data);
    const d = c.given.data;
    c.given = c.newest;
    c.given.data = d;
    return 1;
}

pub fn frame(h: i64) ?*const Frame {
    const c = get(h) orelse return null;
    if (c.seen == 0) {
        refuse("no frame was taken from this camera yet", .{});
        return null;
    }
    return &c.given;
}

pub fn missed(h: i64) i64 {
    const c = get(h) orelse return -1;
    return @intCast(c.missed);
}

pub fn mode(h: i64) ?struct { w: u32, h: u32, fps: f64 } {
    const c = get(h) orelse return null;
    return .{ .w = c.w, .h = c.h, .fps = c.fps };
}

pub fn setting(h: i64, which: i64) ?Setting {
    const c = get(h) orelse return null;
    if (which < 1 or which > 4) {
        refuse("there is no setting {d}", .{which});
        return null;
    }
    const s = if (c.kind == .demo) c.demo.read(@intCast(which)) else if (is_windows) Win.read(c, which) else if (is_linux) Lin.read(c, which) else null;
    if (s == null) refuse("this camera has no such setting", .{});
    return s;
}

/// Locks a setting at a value, or hands it back to the camera. What the camera holds then is read with setting().
pub fn set(h: i64, which: i64, value: f64, auto: bool) i64 {
    const c = get(h) orelse return 0;
    const now = setting(h, which) orelse return 0;
    if (auto and !now.can_auto) {
        refuse("this camera does not adjust that setting by itself", .{});
        return 0;
    }
    if (!auto) {
        if (!now.can_lock) {
            refuse("this camera does not let that setting be locked", .{});
            return 0;
        }
        if (!(value >= now.min and value <= now.max)) {
            refuse("{d} is outside what this camera takes: {d} to {d}", .{ value, now.min, now.max });
            return 0;
        }
    }
    const ok = if (c.kind == .demo) c.demo.write(c, @intCast(which), value, auto) else if (is_windows) Win.write(c, which, value, auto) else if (is_linux) Lin.write(c, which, value, auto) else false;
    if (!ok) {
        refuse("the camera refused the setting", .{});
        return 0;
    }
    return 1;
}

// ---------------------------------------------------------------- the test camera
//
// Its picture: gray 128 at an exposure of 1/64 s and a gain of 0, brighter in proportion to both, in the top half; the
// bottom half carries the number of the frame, one square for each of 16 bits, white for 1, the lowest bit at the left.

const Demo = struct {
    s: [5]Setting = .{
        .{},
        .{ .value = 1.0 / 64.0, .auto = true, .min = 1.0 / 1024.0, .max = 1.0 / 4.0, .can_auto = true, .can_lock = true },
        .{ .value = 0, .auto = false, .min = 0, .max = 100, .can_auto = false, .can_lock = true },
        .{ .value = 5000, .auto = true, .min = 2800, .max = 6500, .can_auto = true, .can_lock = true },
        .{},
    },

    fn read(self: *const Demo, which: usize) ?Setting {
        return if (which == FOCUS) null else self.s[which];
    }
    fn write(self: *Demo, c: *Camera, which: usize, value: f64, auto: bool) bool {
        c.m.lock();
        defer c.m.unlock();
        self.s[which].auto = auto;
        if (!auto) self.s[which].value = if (which == EXPOSURE) exposureFromLog(exposureToLog(value)) else @round(value);
        return true;
    }
    fn draw(self: *const Demo, out: []u8, w: usize, h: usize, number: u64) void {
        const g = std.math.clamp(128 * (self.s[EXPOSURE].value * 64) * (1 + self.s[GAIN].value / 100), 0, 255);
        const gray: u8 = @intFromFloat(@round(g));
        for (0..h) |y| {
            for (0..w) |x| {
                const v = if (y < h / 2) gray else if ((number >> @intCast(x * 16 / w)) & 1 == 1) @as(u8, 255) else 0;
                @memset(out[(y * w + x) * 3 ..][0..3], v);
            }
        }
    }
    fn loop(c: *Camera) void {
        const step: u64 = @intFromFloat(1e9 / c.fps);
        var clock = std.time.Timer.start() catch return c.fail(0);
        var due: u64 = 0;
        while (!c.stop.load(.acquire)) {
            const now = clock.read();
            if (now < due) {
                std.Thread.sleep(@min(due - now, 20 * std.time.ns_per_ms));
                continue;
            }
            while (c.stuck) std.Thread.sleep(std.time.ns_per_ms);
            due += step;
            if (due < now) due = now;
            c.m.lock();
            const t = epochMs();
            if (c.put(c.w, c.h, @as(usize, c.w) * c.h * 3, t, true, 1)) |px| c.demo.draw(px, c.w, c.h, c.newest.number);
            c.m.unlock();
            c.cv.broadcast();
        }
    }
};

fn epochMs() f64 {
    return @as(f64, @floatFromInt(@divFloor(std.time.nanoTimestamp(), 1000))) / 1000.0;
}

// ---------------------------------------------------------------- Windows

const Win = struct {
    var started = false;

    fn g(a: u32, b: u16, c: u16, d: [8]u8) sys.GUID {
        return .{ .Data1 = a, .Data2 = b, .Data3 = c, .Data4 = d };
    }
    const SOURCE_TYPE = g(0xc60ac5fe, 0x252a, 0x478f, .{ 0xa0, 0xef, 0xbc, 0x8f, 0xa5, 0xf7, 0xca, 0xd3 });
    const VIDCAP = g(0x8ac3587a, 0x4ae7, 0x42d8, .{ 0x99, 0xe0, 0x0a, 0x60, 0x13, 0xee, 0xf9, 0x0f });
    const LINK = g(0x58f0aad8, 0x22bf, 0x4f8a, .{ 0xbb, 0x3d, 0xd2, 0xc4, 0x97, 0x8c, 0x6e, 0x2f });
    const FRIENDLY = g(0x60d0e559, 0x52f8, 0x4fa2, .{ 0xbb, 0xce, 0xac, 0xdb, 0x34, 0xa8, 0xec, 0x01 });
    const IID_SOURCE = g(0x279a808d, 0xaec7, 0x40c8, .{ 0x9c, 0x6b, 0xa6, 0xb4, 0x92, 0xc7, 0x8a, 0x66 });
    const VIDEO_PROCESSING = g(0xfb394f3d, 0xccf1, 0x42ee, .{ 0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d });
    const MAJOR_TYPE = g(0x48eba18e, 0xf8c9, 0x4687, .{ 0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f });
    const SUBTYPE = g(0xf7e34c9a, 0x42e8, 0x4714, .{ 0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5 });
    const FRAME_SIZE = g(0x1652c33d, 0xd6b2, 0x4012, .{ 0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d });
    const FRAME_RATE = g(0xc459a2e8, 0x3d2c, 0x4e44, .{ 0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0 });
    const DEFAULT_STRIDE = g(0x644b4e48, 0x1e02, 0x4516, .{ 0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6 });
    const VIDEO = g(0x73646976, 0x0000, 0x0010, .{ 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71 });
    const RGB32 = g(22, 0x0000, 0x0010, .{ 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71 });
    const DEVICE_TIME = g(0x8f3e35e7, 0x2dcd, 0x4887, .{ 0x86, 0x22, 0x2a, 0x58, 0xba, 0xa6, 0x52, 0xb0 });
    const IID_CONTROL = g(0xc6e13370, 0x30ac, 0x11d0, .{ 0xa1, 0x8c, 0x00, 0xa0, 0xc9, 0x11, 0x89, 0x56 });
    const IID_AMP = g(0xc6e13360, 0x30ac, 0x11d0, .{ 0xa1, 0x8c, 0x00, 0xa0, 0xc9, 0x11, 0x89, 0x56 });
    const FIRST_VIDEO: u32 = 0xFFFFFFFC;

    const Dev = struct {
        source: ?*sys.IMFMediaSource = null,
        reader: ?*sys.IMFSourceReader = null,
        control: ?*sys.IAMCameraControl = null,
        amp: ?*sys.IAMVideoProcAmp = null,
        stride: i32 = 0,
    };

    fn bad(hr: sys.HRESULT) bool {
        return hr < 0;
    }
    fn hex(hr: sys.HRESULT) u32 {
        return @bitCast(hr);
    }
    fn drop(p: anytype) void {
        if (p) |x| _ = x.lpVtbl.*.Release.?(x);
    }

    fn start() bool {
        // an apartment of another kind on this thread is no obstacle: Media Foundation's objects are free-threaded
        _ = sys.CoInitializeEx(null, sys.COINIT_MULTITHREADED);
        if (started) return true;
        const hr = sys.MFStartup(sys.MF_VERSION, sys.MFSTARTUP_LITE);
        if (bad(hr)) refuse("Media Foundation did not start (0x{x:0>8})", .{hex(hr)});
        started = !bad(hr);
        return started;
    }

    fn text(a: *sys.IMFActivate, key: *const sys.GUID, buf: []u8) []const u8 {
        var p: sys.LPWSTR = null;
        var n: u32 = 0;
        if (bad(a.lpVtbl.*.GetAllocatedString.?(a, key, &p, &n)) or p == null) return "";
        defer sys.CoTaskMemFree(p);
        const wide: [*]const u16 = @ptrCast(p);
        if (@as(usize, n) * 3 > buf.len) return "";
        const k = std.unicode.utf16LeToUtf8(buf, wide[0..n]) catch return "";
        return buf[0..k];
    }

    /// Every camera the system lists; `want` picks one and it is returned with a reference of its own.
    fn each(want: ?[]const u8) ?*sys.IMFActivate {
        if (!start()) return null;
        var attrs: ?*sys.IMFAttributes = null;
        if (bad(sys.MFCreateAttributes(&attrs, 1))) return null;
        defer drop(attrs);
        _ = attrs.?.lpVtbl.*.SetGUID.?(attrs, &SOURCE_TYPE, &VIDCAP);
        var list_p: [*c][*c]sys.IMFActivate = null;
        var n: u32 = 0;
        const hr = sys.MFEnumDeviceSources(attrs, &list_p, &n);
        if (bad(hr)) {
            refuse("the system gave no list of cameras (0x{x:0>8})", .{hex(hr)});
            return null;
        }
        defer sys.CoTaskMemFree(@ptrCast(list_p));
        var found: ?*sys.IMFActivate = null;
        for (0..n) |i| {
            const a: *sys.IMFActivate = list_p[i];
            var b1: [1024]u8 = undefined;
            var b2: [2048]u8 = undefined;
            const id = text(a, &LINK, &b2);
            if (want) |w| {
                if (found == null and std.mem.eql(u8, w, id)) {
                    found = a;
                    continue;
                }
            } else addEntry(text(a, &FRIENDLY, &b1), id);
            _ = a.lpVtbl.*.Release.?(a);
        }
        return found;
    }

    fn list() void {
        _ = each(null);
    }

    fn sizeOf(t: *sys.IMFMediaType, key: *const sys.GUID) [2]u32 {
        var v: u64 = 0;
        if (bad(t.lpVtbl.*.GetUINT64.?(t, key, &v))) return .{ 0, 0 };
        return .{ @intCast(v >> 32), @truncate(v) };
    }

    fn turnOn(c: *Camera, id: []const u8) bool {
        const act = each(id) orelse {
            refuse("that camera is not there any more", .{});
            return false;
        };
        defer drop(@as(?*sys.IMFActivate, act));
        var hr = act.lpVtbl.*.ActivateObject.?(act, &IID_SOURCE, @ptrCast(&c.dev.source));
        if (bad(hr)) return refused(c, "open", hr);
        const src: [*c]sys.IUnknown = @ptrCast(c.dev.source);
        _ = src.*.lpVtbl.*.QueryInterface.?(src, &IID_CONTROL, @ptrCast(&c.dev.control));
        _ = src.*.lpVtbl.*.QueryInterface.?(src, &IID_AMP, @ptrCast(&c.dev.amp));

        var attrs: ?*sys.IMFAttributes = null;
        if (bad(sys.MFCreateAttributes(&attrs, 1))) return refused(c, "prepare", -1);
        defer drop(attrs);
        _ = attrs.?.lpVtbl.*.SetUINT32.?(attrs, &VIDEO_PROCESSING, 1);
        hr = sys.MFCreateSourceReaderFromMediaSource(c.dev.source, attrs, @ptrCast(&c.dev.reader));
        if (bad(hr)) return refused(c, "read", hr);
        const r = c.dev.reader.?;

        // the camera's own mode of that size, its rate the nearest to the one asked for
        var best: ?*sys.IMFMediaType = null;
        defer drop(best);
        var gap: f64 = 1e9;
        var rate: f64 = 0;
        var i: u32 = 0;
        while (true) : (i += 1) {
            var t: ?*sys.IMFMediaType = null;
            if (bad(r.lpVtbl.*.GetNativeMediaType.?(r, FIRST_VIDEO, i, @ptrCast(&t)))) break;
            const sz = sizeOf(t.?, &FRAME_SIZE);
            const fr = sizeOf(t.?, &FRAME_RATE);
            const f = if (fr[1] == 0) 0 else @as(f64, @floatFromInt(fr[0])) / @as(f64, @floatFromInt(fr[1]));
            if (sz[0] == c.w and sz[1] == c.h and @abs(f - c.fps) < gap) {
                drop(best);
                best = t;
                gap = @abs(f - c.fps);
                rate = f;
            } else drop(t);
        }
        if (best == null) {
            refuse("this camera has no mode of {d} by {d}", .{ c.w, c.h });
            closeAll(c);
            return false;
        }
        c.fps = rate;
        hr = r.lpVtbl.*.SetCurrentMediaType.?(r, FIRST_VIDEO, null, best);
        if (bad(hr)) return refused(c, "set the mode of", hr);
        var out: ?*sys.IMFMediaType = null;
        if (bad(sys.MFCreateMediaType(@ptrCast(&out)))) return refused(c, "prepare", -1);
        defer drop(out);
        _ = out.?.lpVtbl.*.SetGUID.?(out, &MAJOR_TYPE, &VIDEO);
        _ = out.?.lpVtbl.*.SetGUID.?(out, &SUBTYPE, &RGB32);
        hr = r.lpVtbl.*.SetCurrentMediaType.?(r, FIRST_VIDEO, null, out);
        if (bad(hr)) return refused(c, "convert the pixels of", hr);
        return layout(c);
    }

    fn layout(c: *Camera) bool {
        const r = c.dev.reader.?;
        var t: ?*sys.IMFMediaType = null;
        if (bad(r.lpVtbl.*.GetCurrentMediaType.?(r, FIRST_VIDEO, @ptrCast(&t)))) return refused(c, "describe the frames of", -1);
        defer drop(t);
        const sz = sizeOf(t.?, &FRAME_SIZE);
        c.w = sz[0];
        c.h = sz[1];
        var v: u32 = 0;
        // RGB32 with no stride stated is Windows' old bitmap: the bottom row first
        c.dev.stride = if (bad(t.?.lpVtbl.*.GetUINT32.?(t, &DEFAULT_STRIDE, &v))) -@as(i32, @intCast(c.w * 4)) else @bitCast(v);
        return true;
    }

    fn refused(c: *Camera, comptime what: []const u8, hr: sys.HRESULT) bool {
        if (hex(hr) == 0x80070005) {
            refuse("Windows does not let this program use the camera (Settings, Privacy, Camera)", .{});
        } else if (hex(hr) == 0xC00D3704 or hex(hr) == 0xC00D3EA3) {
            refuse("another program is using this camera", .{});
        } else refuse("could not " ++ what ++ " the camera (0x{x:0>8})", .{hex(hr)});
        closeAll(c);
        return false;
    }

    fn turnOff(c: *Camera) void {
        closeAll(c);
    }
    fn closeAll(c: *Camera) void {
        drop(c.dev.amp);
        drop(c.dev.control);
        drop(c.dev.reader);
        if (c.dev.source) |s| _ = s.lpVtbl.*.Shutdown.?(s);
        drop(c.dev.source);
        c.dev = .{};
    }

    fn loop(c: *Camera) void {
        _ = sys.CoInitializeEx(null, sys.COINIT_MULTITHREADED);
        defer sys.CoUninitialize();
        const r = c.dev.reader.?;
        while (!c.stop.load(.acquire)) {
            var flags: u32 = 0;
            var smp: ?*sys.IMFSample = null;
            var ts: i64 = 0;
            const hr = r.lpVtbl.*.ReadSample.?(r, FIRST_VIDEO, 0, null, &flags, &ts, @ptrCast(&smp));
            defer drop(smp);
            if (bad(hr) or flags & (sys.MF_SOURCE_READERF_ERROR | sys.MF_SOURCE_READERF_ENDOFSTREAM) != 0) return c.fail(hex(hr));
            if (flags & sys.MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED != 0) return c.fail(1);
            const s = smp orelse continue;
            var buf: ?*sys.IMFMediaBuffer = null;
            if (bad(s.lpVtbl.*.ConvertToContiguousBuffer.?(s, @ptrCast(&buf)))) continue;
            defer drop(buf);
            var p: [*c]u8 = null;
            var len: u32 = 0;
            if (bad(buf.?.lpVtbl.*.Lock.?(buf, &p, null, &len))) continue;
            defer _ = buf.?.lpVtbl.*.Unlock.?(buf);
            const step: usize = @abs(c.dev.stride);
            if (@as(usize, len) < step * c.h or step < @as(usize, c.w) * 4) continue;
            var dev_t: u64 = 0;
            const stamped = !bad(s.lpVtbl.*.GetUINT64.?(s, &DEVICE_TIME, &dev_t)) and dev_t > 0;
            const t = if (stamped) epochMs() - (qpcMs() - @as(f64, @floatFromInt(dev_t)) / 10_000.0) else epochMs();
            c.m.lock();
            if (c.put(c.w, c.h, @as(usize, c.w) * c.h * 3, t, stamped, 1)) |px| bgrxToRgb(p[0..len], c.w, c.h, c.dev.stride, px);
            c.m.unlock();
            c.cv.broadcast();
        }
    }

    fn qpcMs() f64 {
        var n: sys.LARGE_INTEGER = undefined;
        var f: sys.LARGE_INTEGER = undefined;
        _ = sys.QueryPerformanceCounter(&n);
        _ = sys.QueryPerformanceFrequency(&f);
        return @as(f64, @floatFromInt(n.QuadPart)) * 1000.0 / @as(f64, @floatFromInt(f.QuadPart));
    }

    // exposure 4 and focus 6 are the camera's; gain 9 and white balance 7 the picture processor's. Flag 1 auto, 2 manual.
    const Raw = struct { min: c_long = 0, max: c_long = 0, step: c_long = 0, def: c_long = 0, caps: c_long = 0, v: c_long = 0, flag: c_long = 0 };

    fn raw(c: *Camera, which: i64) ?Raw {
        var q: Raw = .{};
        if (which == EXPOSURE or which == FOCUS) {
            const k = c.dev.control orelse return null;
            const p: c_long = if (which == EXPOSURE) 4 else 6;
            if (bad(k.lpVtbl.*.GetRange.?(k, p, &q.min, &q.max, &q.step, &q.def, &q.caps))) return null;
            if (bad(k.lpVtbl.*.Get.?(k, p, &q.v, &q.flag))) return null;
        } else {
            const k = c.dev.amp orelse return null;
            const p: c_long = if (which == GAIN) 9 else 7;
            if (bad(k.lpVtbl.*.GetRange.?(k, p, &q.min, &q.max, &q.step, &q.def, &q.caps))) return null;
            if (bad(k.lpVtbl.*.Get.?(k, p, &q.v, &q.flag))) return null;
        }
        return q;
    }
    fn unit(which: i64, v: c_long) f64 {
        return if (which == EXPOSURE) exposureFromLog(v) else @floatFromInt(v);
    }
    fn read(c: *Camera, which: i64) ?Setting {
        const q = raw(c, which) orelse return null;
        return .{ .value = unit(which, q.v), .auto = q.flag & 1 != 0, .min = unit(which, q.min), .max = unit(which, q.max), .can_auto = q.caps & 1 != 0, .can_lock = q.caps & 2 != 0 };
    }
    fn write(c: *Camera, which: i64, value: f64, auto: bool) bool {
        const q = raw(c, which) orelse return false;
        const v: c_long = if (auto) q.v else if (which == EXPOSURE) @intCast(exposureToLog(value)) else onStep(value, q);
        const flag: c_long = if (auto) 1 else 2;
        if (which == EXPOSURE or which == FOCUS) {
            const k = c.dev.control orelse return false;
            return !bad(k.lpVtbl.*.Set.?(k, if (which == EXPOSURE) 4 else 6, v, flag));
        }
        const k = c.dev.amp orelse return false;
        return !bad(k.lpVtbl.*.Set.?(k, if (which == GAIN) 9 else 7, v, flag));
    }
    fn onStep(value: f64, q: Raw) c_long {
        const st: f64 = @floatFromInt(@max(q.step, 1));
        const lo: f64 = @floatFromInt(q.min);
        return @intFromFloat(@min(lo + @round((value - lo) / st) * st, @as(f64, @floatFromInt(q.max))));
    }
};

// ---------------------------------------------------------------- Linux

const Lin = struct {
    const Map = struct { p: [*]u8 = undefined, len: usize = 0 };
    const Dev = struct { fd: c_int = -1, maps: [4]Map = @splat(.{}), n: usize = 0, stride: usize = 0, jpeg: bool = false, live: bool = false };

    fn io(fd: c_int, req: anytype, arg: anytype) bool {
        while (true) {
            if (sys.ioctl(fd, @as(c_ulong, @intCast(req)), arg) >= 0) return true;
            if (std.c._errno().* != sys.EINTR) return false;
        }
    }
    fn zero(comptime T: type) T {
        return std.mem.zeroes(T);
    }

    fn list() void {
        for (0..64) |i| {
            var b: [32]u8 = undefined;
            const path = std.fmt.bufPrintZ(&b, "/dev/video{d}", .{i}) catch return;
            const fd = sys.open(path.ptr, sys.O_RDWR | sys.O_NONBLOCK);
            if (fd < 0) continue;
            defer _ = sys.close(fd);
            var cap = zero(sys.struct_v4l2_capability);
            if (!io(fd, sys.VIDIOC_QUERYCAP, &cap)) continue;
            const caps = if (cap.capabilities & sys.V4L2_CAP_DEVICE_CAPS != 0) cap.device_caps else cap.capabilities;
            if (caps & sys.V4L2_CAP_VIDEO_CAPTURE == 0 or caps & sys.V4L2_CAP_STREAMING == 0) continue;
            addEntry(std.mem.sliceTo(&cap.card, 0), path);
        }
    }

    fn no(c: *Camera, comptime what: []const u8) bool {
        const e = std.c._errno().*;
        if (e == sys.EACCES) {
            refuse("this user may not use the camera (the video group)", .{});
        } else if (e == sys.EBUSY) {
            refuse("another program is using this camera", .{});
        } else refuse("could not " ++ what ++ " the camera (errno {d})", .{e});
        turnOff(c);
        return false;
    }

    fn turnOn(c: *Camera, path: []const u8) bool {
        var b: [64]u8 = undefined;
        const z = std.fmt.bufPrintZ(&b, "{s}", .{path}) catch return false;
        c.dev.fd = sys.open(z.ptr, sys.O_RDWR | sys.O_NONBLOCK);
        const fd = c.dev.fd;
        if (fd < 0) return no(c, "open");
        var f = zero(sys.struct_v4l2_format);
        for ([_]u32{ sys.V4L2_PIX_FMT_YUYV, sys.V4L2_PIX_FMT_MJPEG }) |pf| {
            f = zero(sys.struct_v4l2_format);
            f.type = sys.V4L2_BUF_TYPE_VIDEO_CAPTURE;
            f.fmt.pix.width = c.w;
            f.fmt.pix.height = c.h;
            f.fmt.pix.pixelformat = pf;
            f.fmt.pix.field = sys.V4L2_FIELD_ANY;
            if (io(fd, sys.VIDIOC_S_FMT, &f) and f.fmt.pix.pixelformat == pf and f.fmt.pix.width == c.w and f.fmt.pix.height == c.h) break;
        } else {
            refuse("this camera has no mode of {d} by {d}", .{ c.w, c.h });
            turnOff(c);
            return false;
        }
        c.dev.jpeg = f.fmt.pix.pixelformat == sys.V4L2_PIX_FMT_MJPEG;
        c.dev.stride = f.fmt.pix.bytesperline;
        if (!c.dev.jpeg and c.dev.stride < @as(usize, c.w) * 2) c.dev.stride = @as(usize, c.w) * 2;
        var p = zero(sys.struct_v4l2_streamparm);
        p.type = sys.V4L2_BUF_TYPE_VIDEO_CAPTURE;
        p.parm.capture.timeperframe = .{ .numerator = 1000, .denominator = @intFromFloat(@round(c.fps * 1000)) };
        if (io(fd, sys.VIDIOC_S_PARM, &p) and p.parm.capture.timeperframe.numerator > 0)
            c.fps = @as(f64, @floatFromInt(p.parm.capture.timeperframe.denominator)) / @as(f64, @floatFromInt(p.parm.capture.timeperframe.numerator));
        var rq = zero(sys.struct_v4l2_requestbuffers);
        rq.count = 4;
        rq.type = sys.V4L2_BUF_TYPE_VIDEO_CAPTURE;
        rq.memory = sys.V4L2_MEMORY_MMAP;
        if (!io(fd, sys.VIDIOC_REQBUFS, &rq) or rq.count < 2) return no(c, "get buffers from");
        for (0..@min(rq.count, 4)) |i| {
            var q = buffer(i);
            if (!io(fd, sys.VIDIOC_QUERYBUF, &q)) return no(c, "map");
            const m = sys.mmap(null, q.length, sys.PROT_READ | sys.PROT_WRITE, sys.MAP_SHARED, fd, @intCast(q.m.offset));
            if (m == sys.MAP_FAILED) return no(c, "map");
            c.dev.maps[i] = .{ .p = @ptrCast(m), .len = q.length };
            c.dev.n = i + 1;
            if (!io(fd, sys.VIDIOC_QBUF, &q)) return no(c, "queue");
        }
        var ty: c_int = sys.V4L2_BUF_TYPE_VIDEO_CAPTURE;
        if (!io(fd, sys.VIDIOC_STREAMON, &ty)) return no(c, "start");
        c.dev.live = true;
        return true;
    }

    fn buffer(i: usize) sys.struct_v4l2_buffer {
        var q = zero(sys.struct_v4l2_buffer);
        q.type = sys.V4L2_BUF_TYPE_VIDEO_CAPTURE;
        q.memory = sys.V4L2_MEMORY_MMAP;
        q.index = @intCast(i);
        return q;
    }

    fn turnOff(c: *Camera) void {
        if (c.dev.live) {
            var ty: c_int = sys.V4L2_BUF_TYPE_VIDEO_CAPTURE;
            _ = io(c.dev.fd, sys.VIDIOC_STREAMOFF, &ty);
        }
        for (c.dev.maps[0..c.dev.n]) |m| _ = sys.munmap(m.p, m.len);
        if (c.dev.fd >= 0) _ = sys.close(c.dev.fd);
        c.dev = .{};
    }

    fn loop(c: *Camera) void {
        while (!c.stop.load(.acquire)) {
            var pf = sys.struct_pollfd{ .fd = c.dev.fd, .events = sys.POLLIN, .revents = 0 };
            const k = sys.poll(&pf, 1, 100);
            if (k < 0 and std.c._errno().* != sys.EINTR) return c.fail(@intCast(std.c._errno().*));
            if (k <= 0) continue;
            var q = buffer(0);
            if (!io(c.dev.fd, sys.VIDIOC_DQBUF, &q)) {
                if (std.c._errno().* == sys.EAGAIN) continue;
                return c.fail(@intCast(std.c._errno().*));
            }
            defer _ = io(c.dev.fd, sys.VIDIOC_QBUF, &q);
            if (q.index >= c.dev.n or q.flags & sys.V4L2_BUF_FLAG_ERROR != 0) continue;
            const src = c.dev.maps[q.index].p[0..@min(q.bytesused, c.dev.maps[q.index].len)];
            if (!c.dev.jpeg and src.len < c.dev.stride * c.h) continue;
            const mono = q.flags & sys.V4L2_BUF_FLAG_TIMESTAMP_MASK == sys.V4L2_BUF_FLAG_TIMESTAMP_MONOTONIC;
            var now: sys.struct_timespec = undefined;
            _ = sys.clock_gettime(sys.CLOCK_MONOTONIC, &now);
            const n_ms = @as(f64, @floatFromInt(now.tv_sec)) * 1000 + @as(f64, @floatFromInt(now.tv_nsec)) / 1e6;
            const q_ms = @as(f64, @floatFromInt(q.timestamp.tv_sec)) * 1000 + @as(f64, @floatFromInt(q.timestamp.tv_usec)) / 1e3;
            const t = if (mono) epochMs() - (n_ms - q_ms) else epochMs();
            c.m.lock();
            if (c.dev.jpeg) {
                if (c.put(c.w, c.h, src.len, t, mono, 2)) |o| @memcpy(o, src);
            } else if (c.put(c.w, c.h, @as(usize, c.w) * c.h * 3, t, mono, 1)) |o| yuyvToRgb(src, c.w, c.h, c.dev.stride, o);
            c.m.unlock();
            c.cv.broadcast();
        }
    }

    const Ids = struct { value: u32, auto: u32, on: i32, off: i32 };
    fn ids(which: i64) Ids {
        return switch (which) {
            EXPOSURE => .{ .value = sys.V4L2_CID_EXPOSURE_ABSOLUTE, .auto = sys.V4L2_CID_EXPOSURE_AUTO, .on = sys.V4L2_EXPOSURE_APERTURE_PRIORITY, .off = sys.V4L2_EXPOSURE_MANUAL },
            GAIN => .{ .value = sys.V4L2_CID_GAIN, .auto = sys.V4L2_CID_AUTOGAIN, .on = 1, .off = 0 },
            WHITE => .{ .value = sys.V4L2_CID_WHITE_BALANCE_TEMPERATURE, .auto = sys.V4L2_CID_AUTO_WHITE_BALANCE, .on = 1, .off = 0 },
            else => .{ .value = sys.V4L2_CID_FOCUS_ABSOLUTE, .auto = sys.V4L2_CID_FOCUS_AUTO, .on = 1, .off = 0 },
        };
    }
    fn has(fd: c_int, id: u32) ?sys.struct_v4l2_queryctrl {
        var q = zero(sys.struct_v4l2_queryctrl);
        q.id = id;
        if (!io(fd, sys.VIDIOC_QUERYCTRL, &q) or q.flags & sys.V4L2_CTRL_FLAG_DISABLED != 0) return null;
        return q;
    }
    fn value(fd: c_int, id: u32) ?i32 {
        var v = zero(sys.struct_v4l2_control);
        v.id = id;
        return if (io(fd, sys.VIDIOC_G_CTRL, &v)) v.value else null;
    }
    fn put(fd: c_int, id: u32, x: i32) bool {
        var v = zero(sys.struct_v4l2_control);
        v.id = id;
        v.value = x;
        return io(fd, sys.VIDIOC_S_CTRL, &v);
    }
    fn unit(which: i64, x: i32) f64 {
        return if (which == EXPOSURE) @as(f64, @floatFromInt(x)) / 10_000.0 else @floatFromInt(x);
    }
    fn read(c: *Camera, which: i64) ?Setting {
        const k = ids(which);
        const q = has(c.dev.fd, k.value) orelse return null;
        const v = value(c.dev.fd, k.value) orelse return null;
        const a = has(c.dev.fd, k.auto) != null;
        return .{ .value = unit(which, v), .auto = a and (value(c.dev.fd, k.auto) orelse k.off) != k.off, .min = unit(which, q.minimum), .max = unit(which, q.maximum), .can_auto = a, .can_lock = q.flags & sys.V4L2_CTRL_FLAG_READ_ONLY == 0 };
    }
    fn write(c: *Camera, which: i64, x: f64, auto: bool) bool {
        const k = ids(which);
        const a = has(c.dev.fd, k.auto) != null;
        if (auto) return put(c.dev.fd, k.auto, k.on);
        if (a and !put(c.dev.fd, k.auto, k.off)) return false;
        return put(c.dev.fd, k.value, @intFromFloat(@round(if (which == EXPOSURE) x * 10_000.0 else x)));
    }
};

// ---------------------------------------------------------------- tests: zig test src/camera.zig -lc (and the libraries of addCamera)

test "a pixel of video-range YCbCr" {
    try std.testing.expectEqual([3]u8{ 0, 0, 0 }, yuvToRgb(16, 128, 128));
    try std.testing.expectEqual([3]u8{ 255, 255, 255 }, yuvToRgb(235, 128, 128));
    try std.testing.expectEqual([3]u8{ 255, 0, 0 }, yuvToRgb(81, 90, 240)); // BT.601's red
    try std.testing.expectEqual([3]u8{ 0, 0, 255 }, yuvToRgb(41, 240, 110)); // and blue
}

test "rows with a stride, and from the bottom" {
    var out: [12]u8 = undefined;
    bgrxToRgb(&.{ 1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 7, 8, 9, 0, 10, 11, 12, 0, 9, 9 }, 2, 2, 10, &out);
    try std.testing.expectEqualSlices(u8, &.{ 3, 2, 1, 6, 5, 4, 9, 8, 7, 12, 11, 10 }, &out);
    bgrxToRgb(&.{ 1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 7, 8, 9, 0, 10, 11, 12, 0, 9, 9 }, 2, 2, -10, &out);
    try std.testing.expectEqualSlices(u8, &.{ 9, 8, 7, 12, 11, 10, 3, 2, 1, 6, 5, 4 }, &out);
    var two: [12]u8 = undefined;
    yuyvToRgb(&.{ 16, 128, 235, 128, 9, 9, 235, 128, 16, 128, 9, 9 }, 2, 2, 6, &two);
    try std.testing.expectEqualSlices(u8, &.{ 0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0 }, &two);
}

test "an exposure keeps its seconds" {
    try std.testing.expectEqual(@as(f64, 1.0 / 64.0), exposureFromLog(-6));
    try std.testing.expectEqual(@as(i64, -6), exposureToLog(1.0 / 60.0));
}

test "the test camera, its newest frame, and a closed handle" {
    const h = open(0, 64, 32, 100);
    try std.testing.expect(h > 0);
    try std.testing.expectEqual(@as(i64, 1), grab(h, 2000));
    std.Thread.sleep(100 * std.time.ns_per_ms);
    try std.testing.expectEqual(@as(i64, 1), grab(h, 2000));
    try std.testing.expect(missed(h) > 0);
    try std.testing.expectEqual(@as(usize, 64 * 32 * 3), frame(h).?.data.items.len);
    try std.testing.expectEqual(@as(i64, 1), close(h));
    try std.testing.expectEqual(@as(i64, 0), grab(h, 10));
    const h2 = open(0, 64, 32, 100);
    try std.testing.expect(h2 != h and get(h) == null);
    _ = close(h2);
}

test "a driver that never answers does not hold the program" {
    const h = open(0, 64, 32, 100);
    const c = get(h).?;
    _ = grab(h, 2000);
    c.stuck = true;
    std.Thread.sleep(30 * std.time.ns_per_ms);
    patience_ns = 50 * std.time.ns_per_ms;
    defer patience_ns = 3 * std.time.ns_per_s;
    try std.testing.expectEqual(@as(i64, 0), close(h));
    try std.testing.expectEqual(@as(i64, 0), openCount());
    const h2 = open(0, 64, 32, 100);
    try std.testing.expect(h2 > 0 and get(h2).? != c);
    c.stuck = false;
    try std.testing.expectEqual(@as(i64, 1), close(h2));
}
