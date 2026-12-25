// Fuzz harness for the vendored C that reads LENGTHS FROM OUTSIDE DATA: pictures, codes, sound, fonts, archives and
// HTTP/2 frames (RADAR-USB2SHELL-01 (a), after CVE-2026-98232: a USB device whose reply declared a total shorter than
// its own header, and a length that wrapped).
//
//   fuzz_media <target> [rounds] [first round]
//
// THE SHAPE OF THE BUG IS THE MUTATION. Random bytes stop at a parser's first check. So each round takes a small VALID
// file (src/fuzz_seeds, tools/gen_fuzz_seeds.py) and changes one to four FIELDS: a run of 1, 2, 3 or 4 bytes, read in
// either order, becomes 0, 1, its neighbour, its double, the file's length, what is left of the file, or the largest
// value it can hold. Two such fields that disagree are what this bug was. Cuts, copies and flipped bits do the rest.
//
// WHAT STOPS IT: the vendored C runs on the fence allocator (fuzz_fence.c), so the first byte read or written past a
// heap block, or past the input, faults there; the UB sanitizer traps on what it knows; the Zig is ReleaseSafe. Any of
// them ends the program with the round's number, the place in the C, and the input in a file: the same round runs
// alone with `fuzz_media <target> 1 <round>`.
//
// A round that does not come back in five seconds is a stop as well.
//
// WHAT IT DOES NOT SEE: a read inside the right block at the wrong place, an uninitialised read, and an over-read that
// ends within the 1 to 7 bytes alignment leaves before the fence. Buffers the Zig side allocates are slices, checked
// by Zig, and are not fenced when C writes into them (sound's sample buffer, TIFF's strip).

const std = @import("std");
const image = @import("image.zig");
const sound = @import("sound.zig");
const zip = @import("zip_archive.zig");
const gtext = @import("gpu_text.zig");
const c = @cImport({
    @cInclude("quirc.h");
    @cInclude("stb_truetype.h");
    @cDefine("NGHTTP2_STATICLIB", "1");
    @cInclude("nghttp2/nghttp2.h");
    @cInclude("sqlite3.h");
});
const win = std.os.windows;

extern fn stz_fence_malloc(n: usize) ?[*]u8;
extern fn stz_fence_free(p: ?*anyopaque) void;
extern var stz_fence_live: usize;
extern var stz_fence_refused: usize;
extern fn stz_quirc_payload(bytes: [*]const u8, bits: c_int, version: c_int, out: *c.quirc_data) c_int;

fn seed(comptime name: []const u8) []const u8 {
    return @embedFile("fuzz_seeds/" ++ name);
}
const pictures = [_][]const u8{
    seed("rgb.png"),    seed("rgba.png"),  seed("pal.png"),       seed("gray.png"),  seed("base.jpg"), seed("prog.jpg"),
    seed("rst.jpg"),    seed("exif.jpg"),  seed("pal.gif"),       seed("anim.gif"),  seed("rgb.bmp"),  seed("pal.bmp"),
    seed("rle.tga"),    seed("pal.tga"),   seed("rle.psd"),
};
const webps = [_][]const u8{ seed("lossy.webp"), seed("alpha.webp"), seed("lossless.webp"), seed("pal.webp") };
const tiffs = [_][]const u8{ seed("none.tif"), seed("lzw.tif"), seed("deflate.tif"), seed("packbits.tif"), seed("pal.tif"), seed("la.tif") };
const sounds = [_][]const u8{ seed("s16.wav"), seed("s24.wav"), seed("ms.wav"), seed("ima.wav"), seed("ulaw.wav"), seed("mix.flac"), seed("l3.mp3") };
const databases = [_][]const u8{ seed("small.db"), seed("vacuum.db") };
const fonts = [_][]const u8{ seed("seed.ttf"), seed("seed.otf") };

// ---------------------------------------------------------------- the round, and what is said when one stops

var g_target: []const u8 = "";
var g_round: usize = 0;
var g_input: []const u8 = &.{};
var g_done = false;

fn report(what: []const u8, addr: usize) void {
    if (g_done) return;
    g_done = true;
    var nb: [80]u8 = undefined;
    const name = std.fmt.bufPrint(&nb, "fuzz_stop_{s}_{d}.bin", .{ g_target, g_round }) catch "fuzz_stop.bin";
    std.fs.cwd().writeFile(.{ .sub_path = name, .data = g_input }) catch {};
    std.debug.print("\nSTOPPED {s} round {d}: {s} at 0x{x} (offset 0x{x}), input {d} bytes in {s}\n", .{
        g_target, g_round, what, addr, addr -% @intFromPtr(win.kernel32.GetModuleHandleW(null).?), g_input.len, name,
    });
}

fn onException(info: *win.EXCEPTION_POINTERS) callconv(.winapi) c_long {
    const code = info.ExceptionRecord.ExceptionCode;
    const what: []const u8 = switch (code) {
        0xC0000005 => "a read or write outside its memory",
        0xC000001D => "undefined behaviour (sanitizer trap)",
        0xC0000094 => "a division by zero",
        0xC00000FD => "the stack ran out",
        else => return 0,
    };
    report(what, @intFromPtr(info.ExceptionRecord.ExceptionAddress));
    if (code != 0xC00000FD) {
        var eb: [512]u8 = undefined;
        const w = std.debug.lockStderrWriter(&eb);
        // the instruction itself first: the trace below starts at its caller
        if (std.debug.getSelfDebugInfo()) |di| {
            std.debug.printSourceAtAddress(di, w, @intFromPtr(info.ExceptionRecord.ExceptionAddress), .no_color) catch {};
        } else |_| {}
        std.debug.dumpStackTraceFromBase(info.ContextRecord, w);
        std.debug.unlockStderrWriter();
    }
    std.process.exit(3);
}

pub const std_options: std.Options = .{ .enable_segfault_handler = false };
pub const panic = std.debug.FullPanic(onPanic);
fn onPanic(msg: []const u8, ra: ?usize) noreturn {
    report(msg, ra orelse 0);
    std.debug.dumpCurrentStackTrace(ra);
    std.process.exit(3);
}

// ---------------------------------------------------------------- the mutation

const MAX = 32 * 1024;

fn field(r: std.Random, b: []u8) void {
    if (b.len == 0) return;
    const w = @min(b.len, 1 + r.uintLessThan(usize, 4));
    // half of the time in the first 128 bytes: that is where the headers are
    const top = b.len - w + 1;
    const at = r.uintLessThan(usize, if (r.boolean()) @min(top, 128) else top);
    const big = r.boolean();
    var v: u64 = 0;
    for (0..w) |i| v |= @as(u64, b[at + i]) << @intCast(8 * (if (big) w - 1 - i else i));
    const max: u64 = (@as(u64, 1) << @intCast(8 * w)) - 1;
    const left: u64 = b.len - at - w;
    v = switch (r.uintLessThan(u8, 16)) {
        0 => 0,
        1 => 1,
        2 => v +% 1,
        3 => v -% 1,
        4 => v *% 2,
        5 => v / 2,
        6 => max,
        7 => max - r.uintLessThan(u64, 16),
        8 => max / 2,
        9 => max / 2 + 1,
        10 => b.len,
        11 => left,
        12 => left +% 1,
        13 => left -% 1,
        14 => r.uintLessThan(u64, 64),
        else => r.int(u64),
    } & max;
    for (0..w) |i| b[at + i] = @truncate(v >> @intCast(8 * (if (big) w - 1 - i else i)));
}

fn mutate(r: std.Random, src: []const u8, buf: *[MAX]u8) usize {
    var n = src.len;
    @memcpy(buf[0..n], src);
    for (0..1 + r.uintLessThan(usize, 4)) |_| field(r, buf[0..n]);
    switch (r.uintLessThan(u8, 8)) {
        0 => n = r.uintLessThan(usize, n + 1), // cut
        1 => { // one part copied over another
            const k = 1 + r.uintLessThan(usize, @min(n, 64));
            const a = r.uintLessThan(usize, n - k + 1);
            const b = r.uintLessThan(usize, n - k + 1);
            var t: [64]u8 = undefined;
            @memcpy(t[0..k], buf[a..][0..k]);
            @memcpy(buf[b..][0..k], t[0..k]);
        },
        2 => for (0..8) |_| {
            buf[r.uintLessThan(usize, n)] ^= @as(u8, 1) << r.int(u3);
        },
        else => {},
    }
    return n;
}

// ---------------------------------------------------------------- the targets: each through the engine's own door

var ok: usize = 0; // inputs the reader accepted: a harness whose inputs are all refused at the door tests the door

fn onePicture(b: []const u8) void {
    const id = image.decode(b);
    if (id != 0) {
        ok += 1;
        _ = image.free(id);
    }
}

fn oneSound(b: []const u8) void {
    const id = sound.loadMemory(b);
    if (id != 0) {
        ok += 1;
        _ = sound.free(id);
    }
}

/// A database file as an application meets it: its schema read, every table walked and searched, the two checks run,
/// then rows written, changed and removed. The file is given to SQLite as memory, so the pages take the road of a file
/// but for the journal beside it.
fn oneDatabase(b: []const u8) void {
    var db: ?*c.sqlite3 = null;
    if (c.sqlite3_open(":memory:", &db) != c.SQLITE_OK) return;
    defer _ = c.sqlite3_close(db);
    const copy: [*c]u8 = @ptrCast(c.sqlite3_malloc64(b.len + 1) orelse return);
    @memcpy(copy[0..b.len], b);
    if (c.sqlite3_deserialize(db, "main", copy, @intCast(b.len), @intCast(b.len), c.SQLITE_DESERIALIZE_FREEONCLOSE | c.SQLITE_DESERIALIZE_RESIZEABLE) != c.SQLITE_OK) return;
    if (!sql(db, "SELECT name, sql FROM sqlite_master ORDER BY name")) return;
    ok += 1;
    for ([_][:0]const u8{
        "SELECT * FROM t",                                   "SELECT * FROM t ORDER BY a DESC, b",
        "SELECT id, length(c) FROM t WHERE a > 'key-05'",    "SELECT count(*), sum(b), max(c) FROM t",
        "SELECT * FROM w WHERE k = 'key-07'",                "SELECT * FROM w ORDER BY k DESC",
        "SELECT x, y, z FROM g",                             "SELECT * FROM v",
        "SELECT * FROM t WHERE length(c) = 9 AND b > 2",     "PRAGMA quick_check",
        "PRAGMA integrity_check",                            "INSERT INTO g(x) VALUES(77)",
        "UPDATE t SET a = a || '-changed', c = zeroblob(700) WHERE id % 3 = 0",
        "DELETE FROM t WHERE id % 4 = 1",                    "INSERT INTO t(a, c) SELECT k, k FROM w",
        "DELETE FROM w WHERE k > 'key-10'",                  "PRAGMA incremental_vacuum",
        "VACUUM",
    }) |q| _ = sql(db, q);
}
fn sql(db: ?*c.sqlite3, q: [:0]const u8) bool {
    var st: ?*c.sqlite3_stmt = null;
    if (c.sqlite3_prepare_v2(db, q.ptr, -1, &st, null) != c.SQLITE_OK) return false;
    defer _ = c.sqlite3_finalize(st);
    var rows: usize = 0;
    while (rows < 5000) : (rows += 1) {
        const rc = c.sqlite3_step(st);
        if (rc == c.SQLITE_DONE) return true;
        if (rc != c.SQLITE_ROW) return false;
        var i: c_int = 0;
        while (i < c.sqlite3_column_count(st)) : (i += 1) {
            // every cell read to its last byte, as the engine copies it out
            const p: [*c]const u8 = @ptrCast(c.sqlite3_column_blob(st, i));
            const n: usize = @intCast(c.sqlite3_column_bytes(st, i));
            if (p != null) for (0..n) |k| {
                seen +%= p[k];
            };
            _ = c.sqlite3_column_double(st, i);
        }
    }
    return true;
}
var seen: u8 = 0;

fn oneZip(b: []const u8) void {
    var list: std.ArrayList(zip.Entry) = .{};
    defer list.deinit(std.heap.c_allocator);
    if (!zip.parse(b, &list)) return;
    for (list.items) |e| {
        if (e.usize_ > 1 << 20) continue; // the declared size is allocated; the caller's limit is not this test
        if (zip.entryBytes(b, e)) |x| {
            ok += 1;
            std.heap.c_allocator.free(x);
        }
    }
}

fn onePayload(b: []const u8) void {
    if (b.len == 0) return;
    var d: c.quirc_data = undefined;
    const version: c_int = 1 + @as(c_int, b[b.len - 1] % 40);
    if (stz_quirc_payload(b.ptr, @intCast(b.len * 8), version, &d) == 0) {
        ok += 1;
        if (d.payload_len < 0 or d.payload_len > c.QUIRC_MAX_PAYLOAD) @panic("a payload length outside its buffer");
    }
}

/// The engine's font door: loaded, a line shaped and laid out, every glyph's outline and pixels.
fn oneFace(b: []const u8) void {
    const id = gtext.fontLoad(b);
    if (id == 0) return;
    defer _ = gtext.fontFree(id);
    ok += 1;
    if (gtext.textLayout(id, "x o fi xo\xEF\xAC\x81", 24)) |l| l.deinit() else |_| {}
    _ = gtext.charTop(id, 'x', 24);
    const ng: usize = @intFromFloat(@max(0, gtext.fontGlyphCount(id)));
    for (0..@min(ng, 32)) |g| {
        const bm = gtext.glyphBitmap(id, @intCast(g), 24) catch continue;
        if (bm.w > 0) bm.deinit();
    }
}

/// font-compare <files>: the shapes and pixels of every glyph, as this engine draws them against stb_truetype reading
/// the same file itself. For fonts one trusts, since stb reads them.
fn compareFonts(args: *std.process.ArgIterator) void {
    var nf: usize = 0;
    var ng: usize = 0;
    var same: usize = 0;
    var near: usize = 0;
    var apart: usize = 0;
    while (args.next()) |path| {
        const b = std.fs.cwd().readFileAlloc(std.heap.c_allocator, path, 1 << 28) catch continue;
        defer std.heap.c_allocator.free(b);
        const id = gtext.fontLoad(b);
        var f: c.stbtt_fontinfo = undefined;
        const stb = c.stbtt_InitFont(&f, b.ptr, 0) != 0;
        if ((id != 0) != stb) std.debug.print("  {s}: engine {s}, stb {s}\n", .{ path, if (id != 0) "loads" else "refuses", if (stb) "loads" else "refuses" });
        if (id == 0) continue;
        defer _ = gtext.fontFree(id);
        if (!stb) continue;
        nf += 1;
        var bad: usize = 0;
        var worst: i32 = 0;
        const s = c.stbtt_ScaleForMappingEmToPixels(&f, 24);
        const total: usize = @intCast(@max(0, f.numGlyphs));
        const step = @max(1, total / 400);
        var g: usize = 0;
        while (g < total) : (g += step) {
            ng += 1;
            const bm = gtext.glyphBitmap(id, @intCast(g), 24) catch {
                bad += 1;
                apart += 1;
                continue;
            };
            defer if (bm.w > 0) bm.deinit();
            var x0: c_int = 0;
            var y0: c_int = 0;
            var x1: c_int = 0;
            var y1: c_int = 0;
            c.stbtt_GetGlyphBitmapBox(&f, @intCast(g), s, s, &x0, &y0, &x1, &y1);
            const w: usize = @intCast(@max(0, x1 - x0));
            const h: usize = @intCast(@max(0, y1 - y0));
            const n = if (h == 0) 0 else w * h;
            if (n != @as(usize, bm.w) * bm.h or (n > 0 and (bm.xoff != x0 or bm.yoff != y0 or bm.w != w))) {
                // an empty glyph with a box is still an empty glyph
                bad += 1;
                apart += 1;
                continue;
            }
            if (n == 0) {
                same += 1;
                continue;
            }
            const px = std.heap.c_allocator.alloc(u8, n) catch continue;
            defer std.heap.c_allocator.free(px);
            c.stbtt_MakeGlyphBitmap(&f, px.ptr, @intCast(w), @intCast(h), @intCast(w), s, s, @intCast(g));
            var d: i32 = 0;
            for (px, bm.gray) |p, q| d = @max(d, @as(i32, @intCast(@abs(@as(i32, p) - q))));
            if (d == 0) same += 1 else if (d <= 16) near += 1 else {
                apart += 1;
                bad += 1;
                worst = @max(worst, d);
            }
        }
        if (bad > 0) std.debug.print("  {s}: {d} glyphs apart, worst {d}\n", .{ std.fs.path.basename(path), bad, worst });
    }
    std.debug.print("font-compare: {d} fonts, {d} glyphs: {d} the same, {d} within 16 of 255, {d} apart\n", .{ nf, ng, same, near, apart });
}

/// What gpu_text did with the same bytes on stb_truetype's side until 2026-12-25. Kept so that the reason stays
/// demonstrable: `fuzz_media font-stb` stops within the first rounds. It is not part of `zig build fuzz`.
fn oneStbFont(b: []const u8) void {
    if (b.len < 12) return;
    var f: c.stbtt_fontinfo = undefined;
    if (c.stbtt_InitFont(&f, b.ptr, 0) == 0) return;
    ok += 1;
    const s = c.stbtt_ScaleForMappingEmToPixels(&f, 24);
    for (0..@intCast(@min(@max(f.numGlyphs, 0), 32))) |g| {
        var x0: c_int = 0;
        var y0: c_int = 0;
        var x1: c_int = 0;
        var y1: c_int = 0;
        c.stbtt_GetGlyphBitmapBox(&f, @intCast(g), s, s, &x0, &y0, &x1, &y1);
        var v: [*c]c.stbtt_vertex = undefined;
        if (c.stbtt_GetGlyphShape(&f, @intCast(g), &v) > 0) c.stbtt_FreeShape(&f, v);
    }
}

// HTTP/2: a real server's answer, recorded once from nghttp2 itself, then changed and fed to a client session the way
// curl feeds it. The frame header's 24-bit length, padding lengths and HPACK's own integers are the outside lengths.
var h2_buf: [MAX]u8 = undefined;
var h2_len: usize = 0;
fn h2Record(_: ?*c.nghttp2_session, data: [*c]const u8, len: usize, _: c_int, _: ?*anyopaque) callconv(.c) isize {
    @memcpy(h2_buf[h2_len..][0..len], data[0..len]);
    h2_len += len;
    return @intCast(len);
}
fn h2Drop(_: ?*c.nghttp2_session, _: [*c]const u8, len: usize, _: c_int, _: ?*anyopaque) callconv(.c) isize {
    return @intCast(len);
}
fn h2Body(_: ?*c.nghttp2_session, _: i32, buf: [*c]u8, len: usize, flags: [*c]u32, _: [*c]c.nghttp2_data_source, _: ?*anyopaque) callconv(.c) isize {
    const n = @min(len, 100);
    @memset(buf[0..n], 'b');
    flags.* |= c.NGHTTP2_DATA_FLAG_EOF;
    return @intCast(n);
}
fn nv(name: []const u8, value: []const u8) c.nghttp2_nv {
    return .{ .name = @constCast(name.ptr), .value = @constCast(value.ptr), .namelen = name.len, .valuelen = value.len, .flags = 0 };
}
fn h2Client(cb: ?*c.nghttp2_session_callbacks, s: *?*c.nghttp2_session) void {
    _ = c.nghttp2_session_client_new(s, cb, null);
    _ = c.nghttp2_submit_settings(s.*, 0, null, 0);
    const rq = [_]c.nghttp2_nv{ nv(":method", "GET"), nv(":scheme", "https"), nv(":authority", "a.b"), nv(":path", "/") };
    _ = c.nghttp2_submit_request(s.*, null, &rq, rq.len, null, null);
    _ = c.nghttp2_session_send(s.*);
}
fn h2Seed() void {
    var cb: ?*c.nghttp2_session_callbacks = null;
    _ = c.nghttp2_session_callbacks_new(&cb);
    defer c.nghttp2_session_callbacks_del(cb);
    c.nghttp2_session_callbacks_set_send_callback(cb, h2Record);
    var cl: ?*c.nghttp2_session = null;
    h2Client(cb, &cl);
    var asked: [MAX]u8 = undefined;
    const n = h2_len;
    @memcpy(asked[0..n], h2_buf[0..n]);
    h2_len = 0;
    var sv: ?*c.nghttp2_session = null;
    _ = c.nghttp2_session_server_new(&sv, cb, null);
    const iv = [_]c.nghttp2_settings_entry{ .{ .settings_id = c.NGHTTP2_SETTINGS_MAX_CONCURRENT_STREAMS, .value = 100 }, .{ .settings_id = c.NGHTTP2_SETTINGS_HEADER_TABLE_SIZE, .value = 4096 } };
    _ = c.nghttp2_submit_settings(sv, 0, &iv, iv.len);
    _ = c.nghttp2_session_mem_recv(sv, &asked, n);
    const rs = [_]c.nghttp2_nv{ nv(":status", "200"), nv("server", "stz"), nv("content-type", "text/plain; charset=utf-8"), nv("x-long", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa") };
    var pr = c.nghttp2_data_provider{ .source = .{ .fd = 0 }, .read_callback = h2Body };
    _ = c.nghttp2_submit_response(sv, 1, &rs, rs.len, &pr);
    _ = c.nghttp2_submit_ping(sv, 0, "12345678");
    _ = c.nghttp2_submit_window_update(sv, 0, 0, 1000);
    _ = c.nghttp2_session_send(sv);
    _ = c.nghttp2_submit_goaway(sv, 0, 1, 0, "bye", 3);
    _ = c.nghttp2_session_send(sv);
    c.nghttp2_session_del(sv);
    c.nghttp2_session_del(cl);
}
var h2_cb: ?*c.nghttp2_session_callbacks = null;
fn oneH2(b: []const u8) void {
    if (h2_cb == null) {
        _ = c.nghttp2_session_callbacks_new(&h2_cb);
        c.nghttp2_session_callbacks_set_send_callback(h2_cb, h2Drop);
    }
    var s: ?*c.nghttp2_session = null;
    h2Client(h2_cb, &s);
    defer c.nghttp2_session_del(s);
    // in two parts, as a socket hands it over: a frame cut across two reads is its own path
    const cut = if (b.len > 1) (b[b.len / 2] *% 7) % @min(b.len, 255) else 0;
    const a = c.nghttp2_session_mem_recv(s, b.ptr, cut);
    if (a < 0) return;
    const e = c.nghttp2_session_mem_recv(s, b.ptr + cut, b.len - cut);
    if (e >= 0) ok += 1;
    _ = c.nghttp2_session_send(s);
}

fn zipSeed(buf: []u8) []const u8 {
    // one stored entry and one deflated, written by hand
    var w = std.io.fixedBufferStream(buf);
    const o = w.writer();
    const defl = [_]u8{ 0x4B, 0x4C, 0x4A, 0x4E, 0x49, 0x4D, 0x4B, 0x4C, 0x4A, 0x4E, 0x49, 0x4D, 0x03, 0x00 }; // "abcdefabcdef"
    const plain = "abcdefabcdef";
    const crc = std.hash.Crc32.hash(plain);
    var offs: [2]u32 = undefined;
    for (0..2) |i| {
        offs[i] = @intCast(w.pos);
        const d: []const u8 = if (i == 0) plain else &defl;
        o.writeInt(u32, 0x04034b50, .little) catch unreachable;
        for ([_]u16{ 20, 0, if (i == 0) 0 else 8, 0, 0 }) |x| o.writeInt(u16, x, .little) catch unreachable;
        for ([_]u32{ crc, @intCast(d.len), plain.len }) |x| o.writeInt(u32, x, .little) catch unreachable;
        for ([_]u16{ 5, 0 }) |x| o.writeInt(u16, x, .little) catch unreachable;
        o.writeAll(if (i == 0) "a.txt" else "b.txt") catch unreachable;
        o.writeAll(d) catch unreachable;
    }
    const cd: u32 = @intCast(w.pos);
    for (0..2) |i| {
        const d: []const u8 = if (i == 0) plain else &defl;
        o.writeInt(u32, 0x02014b50, .little) catch unreachable;
        for ([_]u16{ 20, 20, 0, if (i == 0) 0 else 8, 0, 0 }) |x| o.writeInt(u16, x, .little) catch unreachable;
        for ([_]u32{ crc, @intCast(d.len), plain.len }) |x| o.writeInt(u32, x, .little) catch unreachable;
        for ([_]u16{ 5, 0, 0, 0, 0 }) |x| o.writeInt(u16, x, .little) catch unreachable;
        for ([_]u32{ 0, offs[i] }) |x| o.writeInt(u32, x, .little) catch unreachable;
        o.writeAll(if (i == 0) "a.txt" else "b.txt") catch unreachable;
    }
    const cdn: u32 = @as(u32, @intCast(w.pos)) - cd;
    o.writeInt(u32, 0x06054b50, .little) catch unreachable;
    for ([_]u16{ 0, 0, 2, 2 }) |x| o.writeInt(u16, x, .little) catch unreachable;
    for ([_]u32{ cdn, cd }) |x| o.writeInt(u32, x, .little) catch unreachable;
    o.writeInt(u16, 0, .little) catch unreachable;
    return buf[0..w.pos];
}

fn runSeeds(one: *const fn ([]const u8) void, seeds: []const []const u8, rounds: usize, first: usize) void {
    // the seeds themselves, unchanged: a reader that refuses its own valid file makes every round after it worthless
    for (seeds, 0..) |s, i| {
        g_input = s;
        g_round = i;
        ok = 0;
        fenced(one, s);
        if (ok == 0) {
            std.debug.print("FAIL {s}: seed {d} is refused unchanged\n", .{ g_target, i });
            std.process.exit(2);
        }
    }
    ok = 0;
    var buf: [MAX]u8 = undefined;
    for (first..first + rounds) |i| {
        var prng = std.Random.DefaultPrng.init(0x55B2_5E11 +% i);
        const r = prng.random();
        g_round = i;
        const n = mutate(r, seeds[i % seeds.len], &buf);
        const t0 = std.time.milliTimestamp();
        fenced(one, buf[0..n]);
        const ms = std.time.milliTimestamp() - t0;
        if (ms > slow_ms) {
            slow_ms = ms;
            slow_round = i;
        }
    }
}
// a small file that costs seconds is a finding too, though nothing stops
var slow_ms: i64 = 0;
var slow_round: usize = 0;

/// the input itself ends at the fence, so one byte read past it stops the round
fn fenced(one: *const fn ([]const u8) void, b: []const u8) void {
    const p = stz_fence_malloc(b.len) orelse return;
    @memcpy(p[0..b.len], b);
    g_input = p[0..b.len];
    _ = @atomicRmw(usize, &g_count, .Add, 1, .monotonic);
    one(p[0..b.len]);
    stz_fence_free(p);
}

/// A round that does not come back in five seconds is a stop like the others: a small file that never ends hangs the
/// program that opens it.
fn watchdog() void {
    var last: usize = 0;
    var same: usize = 0;
    while (true) {
        std.Thread.sleep(500 * std.time.ns_per_ms);
        const n = @atomicLoad(usize, &g_count, .monotonic);
        same = if (n == last) same + 1 else 0;
        last = n;
        if (same >= 10 and @atomicLoad(bool, &g_watch, .monotonic)) {
            report("a round did not end in five seconds", 0);
            var cx: win.CONTEXT align(16) = std.mem.zeroes(win.CONTEXT);
            cx.ContextFlags = 0x0010000B; // the control, integer and floating registers
            if (SuspendThread(g_main) != 0xFFFFFFFF and GetThreadContext(g_main, &cx) != 0) {
                var eb: [512]u8 = undefined;
                const w = std.debug.lockStderrWriter(&eb);
                if (std.debug.getSelfDebugInfo()) |di| {
                    std.debug.printSourceAtAddress(di, w, cx.Rip, .no_color) catch {};
                } else |_| {}
                std.debug.dumpStackTraceFromBase(&cx, w);
                std.debug.unlockStderrWriter();
            } else std.debug.print("(its place could not be read: {d})\n", .{@intFromEnum(win.GetLastError())});
            std.process.exit(3);
        }
    }
}
var g_count: usize = 0;
var g_watch = true;
var g_main: win.HANDLE = undefined;
extern "kernel32" fn OpenThread(access: u32, inherit: i32, id: u32) callconv(.winapi) win.HANDLE;
extern "kernel32" fn SuspendThread(t: win.HANDLE) callconv(.winapi) u32;
extern "kernel32" fn GetThreadContext(t: win.HANDLE, cx: *win.CONTEXT) callconv(.winapi) i32;

pub fn main() void {
    g_main = OpenThread(0x001F03FF, 0, win.GetCurrentThreadId());
    if (std.Thread.spawn(.{}, watchdog, .{})) |t| t.detach() else |_| {}
    _ = win.kernel32.AddVectoredExceptionHandler(1, onException);
    var args = std.process.argsWithAllocator(std.heap.c_allocator) catch return;
    _ = args.next();
    g_target = args.next() orelse "";
    if (std.mem.eql(u8, g_target, "font-compare")) {
        g_watch = false;
        return compareFonts(&args);
    }
    const rounds = std.fmt.parseInt(usize, args.next() orelse "20000", 10) catch 20000;
    const first = std.fmt.parseInt(usize, args.next() orelse "0", 10) catch 0;
    const t0 = std.time.milliTimestamp();
    const T = g_target;
    const eql = std.mem.eql;
    var zb: [1024]u8 = undefined;
    var pay: [600]u8 = undefined;
    if (eql(u8, T, "picture")) {
        runSeeds(onePicture, &pictures, rounds, first);
    } else if (eql(u8, T, "webp")) {
        runSeeds(onePicture, &webps, rounds, first);
    } else if (eql(u8, T, "tiff")) {
        runSeeds(onePicture, &tiffs, rounds, first);
    } else if (eql(u8, T, "sound")) {
        runSeeds(oneSound, &sounds, rounds, first);
    } else if (eql(u8, T, "font")) {
        runSeeds(oneFace, &fonts, rounds, first);
    } else if (eql(u8, T, "font-stb")) {
        runSeeds(oneStbFont, &fonts, rounds, first);
    } else if (eql(u8, T, "database")) {
        // no pool of small blocks inside SQLite: each block is the fence's own
        _ = c.sqlite3_config(c.SQLITE_CONFIG_LOOKASIDE, @as(c_int, 0), @as(c_int, 0));
        runSeeds(oneDatabase, &databases, rounds, first);
        std.mem.doNotOptimizeAway(seen);
    } else if (eql(u8, T, "zip")) {
        runSeeds(oneZip, &.{zipSeed(&zb)}, rounds, first);
    } else if (eql(u8, T, "http2")) {
        h2Seed();
        runSeeds(oneH2, &.{h2_buf[0..h2_len]}, rounds, first);
    } else if (eql(u8, T, "qr")) {
        // a byte segment that says 5 bytes and holds them, then the end mark; the rest is what a mutation can claim
        @memset(&pay, 0x11);
        const head = [_]u8{ 0x40, 0x56, 0x86, 0x56, 0xC6, 0xC6, 0xF0 };
        @memcpy(pay[0..head.len], &head);
        pay[pay.len - 1] = 0; // the last byte chooses the version: 1
        // numeric, alphanumeric, ECI and Kanji segments one after the other
        const kinds = [_]u8{ 0x10, 0x20, 0x70, 0x80 };
        var alt: [4][600]u8 = undefined;
        for (0..4) |i| {
            @memset(&alt[i], 0);
            alt[i][0] = kinds[i];
            alt[i][1] = 0x10;
        }
        runSeeds(onePayload, &.{ &pay, &alt[0], &alt[1] }, rounds, first);
    } else {
        std.debug.print("fuzz_media: picture webp tiff sound font zip http2 qr database (font-stb: the reader left behind)\n", .{});
        std.process.exit(2);
    }
    std.debug.print("{s}: {d} rounds, no stop; {d} accepted, {d} over-large blocks refused, {d} blocks left, {d} ms; slowest round {d}, {d} ms\n", .{
        T, rounds, ok, stz_fence_refused, stz_fence_live, std.time.milliTimestamp() - t0, slow_round, slow_ms,
    });
}
