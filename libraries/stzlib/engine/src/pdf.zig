//! pdf.zig -- Softanza's native PDF reader: the TEXT LAYER of a born-digital PDF, read in Zig.
//!
//! It is the deterministic FLOOR of the document faculty (SOFTANZA_DOCUMENT_INTELLIGENCE_MEMO.md): no model,
//! no OCR, no network. A scanned page has no text layer and yields nothing -- that is a model's job, measured
//! against this floor, never hidden inside it.
//!
//! Pipeline: scan every "N G obj" (so a broken or missing xref table does not matter), expand object streams,
//! find the catalog, walk the page tree, decode each page's content (Flate/ASCIIHex/ASCII85/LZW/RunLength),
//! interpret the text operators with the fonts' ToUnicode maps and widths, then LAY OUT the glyphs: rows,
//! fragments, right-to-left lines put back in logical order, tables found from ruling lines, a column-aware
//! reading order (an XY cut that keeps spanning titles apart), and blocks classified as heading, paragraph,
//! list item, code, table or page furniture.
//!
//! Everything a document allocates lives in one arena: a Result is freed whole.

const std = @import("std");
const std14 = @import("pdf_std14.zig");
const Allocator = std.mem.Allocator;

// ============================================================================================================
// Objects
// ============================================================================================================

pub const Ref = struct { num: u32, gen: u32 };

pub const Dict = struct {
    keys: []const []const u8,
    vals: []Obj,
    pub fn get(d: *const Dict, k: []const u8) ?Obj {
        for (d.keys, 0..) |key, i| if (std.mem.eql(u8, key, k)) return d.vals[i];
        return null;
    }
};

pub const Stream = struct { dict: *Dict, raw: []const u8 };

pub const Obj = union(enum) {
    nul,
    boolean: bool,
    num: f64,
    name: []const u8,
    str: []const u8,
    arr: []Obj,
    dict: *Dict,
    ref: Ref,
    stream: *Stream,
    op: []const u8,
};

fn isWs(c: u8) bool {
    return c == 0 or c == 9 or c == 10 or c == 12 or c == 13 or c == 32;
}
fn isDelim(c: u8) bool {
    return switch (c) {
        '(', ')', '<', '>', '[', ']', '{', '}', '/', '%' => true,
        else => false,
    };
}

fn parseNumber(t: []const u8) ?f64 {
    if (t.len == 0) return null;
    var i: usize = 0;
    var neg = false;
    while (i < t.len and (t[i] == '+' or t[i] == '-')) : (i += 1) {
        if (t[i] == '-') neg = !neg;
    }
    var v: f64 = 0;
    var seen = false;
    while (i < t.len and t[i] >= '0' and t[i] <= '9') : (i += 1) {
        v = v * 10 + @as(f64, @floatFromInt(t[i] - '0'));
        seen = true;
    }
    if (i < t.len and t[i] == '.') {
        i += 1;
        var f: f64 = 0.1;
        while (i < t.len and t[i] >= '0' and t[i] <= '9') : (i += 1) {
            v += f * @as(f64, @floatFromInt(t[i] - '0'));
            f *= 0.1;
            seen = true;
        }
    }
    if (!seen or i != t.len) return null;
    return if (neg) -v else v;
}

fn isInt(t: []const u8) bool {
    if (t.len == 0) return false;
    for (t) |c| if (c < '0' or c > '9') return false;
    return true;
}

const Parser = struct {
    s: []const u8,
    i: usize,
    a: Allocator,
    doc: ?*Doc,

    fn skipWs(p: *Parser) void {
        while (p.i < p.s.len) {
            const c = p.s[p.i];
            if (isWs(c)) {
                p.i += 1;
            } else if (c == '%') {
                while (p.i < p.s.len and p.s[p.i] != '\n' and p.s[p.i] != '\r') p.i += 1;
            } else break;
        }
    }

    fn regular(p: *Parser) []const u8 {
        const st = p.i;
        while (p.i < p.s.len and !isWs(p.s[p.i]) and !isDelim(p.s[p.i])) p.i += 1;
        return p.s[st..p.i];
    }

    fn parse(p: *Parser) anyerror!Obj {
        p.skipWs();
        if (p.i >= p.s.len) return error.Eof;
        const c = p.s[p.i];
        switch (c) {
            '[' => {
                p.i += 1;
                var list: std.ArrayList(Obj) = .empty;
                while (true) {
                    p.skipWs();
                    if (p.i >= p.s.len) break;
                    if (p.s[p.i] == ']') {
                        p.i += 1;
                        break;
                    }
                    const o = p.parse() catch |e| {
                        if (e == error.Eof) break;
                        continue;
                    };
                    try list.append(p.a, o);
                }
                return .{ .arr = list.items };
            },
            '<' => {
                if (p.i + 1 < p.s.len and p.s[p.i + 1] == '<') return p.parseDict();
                return p.parseHex();
            },
            '(' => return p.parseLiteral(),
            '/' => {
                p.i += 1;
                return .{ .name = try p.decodeName(p.regular()) };
            },
            ')', '>', ']', '{', '}' => {
                p.i += 1;
                return error.Unexpected;
            },
            else => {
                const t = p.regular();
                if (t.len == 0) {
                    p.i += 1;
                    return error.Unexpected;
                }
                if (parseNumber(t)) |v| {
                    if (isInt(t)) {
                        const save = p.i;
                        p.skipWs();
                        const t2 = p.regular();
                        if (isInt(t2)) {
                            p.skipWs();
                            if (p.i < p.s.len and p.s[p.i] == 'R' and (p.i + 1 >= p.s.len or isWs(p.s[p.i + 1]) or isDelim(p.s[p.i + 1]))) {
                                p.i += 1;
                                return .{ .ref = .{ .num = std.fmt.parseInt(u32, t, 10) catch 0, .gen = std.fmt.parseInt(u32, t2, 10) catch 0 } };
                            }
                        }
                        p.i = save;
                    }
                    return .{ .num = v };
                }
                if (std.mem.eql(u8, t, "true")) return .{ .boolean = true };
                if (std.mem.eql(u8, t, "false")) return .{ .boolean = false };
                if (std.mem.eql(u8, t, "null")) return .nul;
                return .{ .op = t };
            },
        }
    }

    fn decodeName(p: *Parser, raw: []const u8) ![]const u8 {
        if (std.mem.indexOfScalar(u8, raw, '#') == null) return raw;
        var out: std.ArrayList(u8) = .empty;
        var i: usize = 0;
        while (i < raw.len) : (i += 1) {
            if (raw[i] == '#' and i + 2 < raw.len) {
                const v = std.fmt.parseInt(u8, raw[i + 1 .. i + 3], 16) catch {
                    try out.append(p.a, raw[i]);
                    continue;
                };
                try out.append(p.a, v);
                i += 2;
            } else try out.append(p.a, raw[i]);
        }
        return out.items;
    }

    fn parseHex(p: *Parser) !Obj {
        p.i += 1;
        var out: std.ArrayList(u8) = .empty;
        var hi: ?u8 = null;
        while (p.i < p.s.len and p.s[p.i] != '>') : (p.i += 1) {
            const v = hexVal(p.s[p.i]) orelse continue;
            if (hi) |h| {
                try out.append(p.a, h * 16 + v);
                hi = null;
            } else hi = v;
        }
        if (hi) |h| try out.append(p.a, h * 16);
        if (p.i < p.s.len) p.i += 1;
        return .{ .str = out.items };
    }

    fn parseLiteral(p: *Parser) !Obj {
        p.i += 1;
        var out: std.ArrayList(u8) = .empty;
        var depth: usize = 1;
        while (p.i < p.s.len) {
            const c = p.s[p.i];
            if (c == '\\') {
                p.i += 1;
                if (p.i >= p.s.len) break;
                const e = p.s[p.i];
                switch (e) {
                    'n' => try out.append(p.a, 10),
                    'r' => try out.append(p.a, 13),
                    't' => try out.append(p.a, 9),
                    'b' => try out.append(p.a, 8),
                    'f' => try out.append(p.a, 12),
                    '\r' => {
                        if (p.i + 1 < p.s.len and p.s[p.i + 1] == '\n') p.i += 1;
                    },
                    '\n' => {},
                    '0'...'7' => {
                        var v: u32 = e - '0';
                        var k: usize = 0;
                        while (k < 2 and p.i + 1 < p.s.len and p.s[p.i + 1] >= '0' and p.s[p.i + 1] <= '7') : (k += 1) {
                            p.i += 1;
                            v = v * 8 + (p.s[p.i] - '0');
                        }
                        try out.append(p.a, @truncate(v));
                    },
                    else => try out.append(p.a, e),
                }
                p.i += 1;
                continue;
            }
            if (c == '(') depth += 1;
            if (c == ')') {
                depth -= 1;
                if (depth == 0) {
                    p.i += 1;
                    break;
                }
            }
            try out.append(p.a, c);
            p.i += 1;
        }
        return .{ .str = out.items };
    }

    fn parseDict(p: *Parser) !Obj {
        p.i += 2;
        var keys: std.ArrayList([]const u8) = .empty;
        var vals: std.ArrayList(Obj) = .empty;
        while (true) {
            p.skipWs();
            if (p.i >= p.s.len) break;
            if (p.s[p.i] == '>' and p.i + 1 < p.s.len and p.s[p.i + 1] == '>') {
                p.i += 2;
                break;
            }
            const k = p.parse() catch |e| {
                if (e == error.Eof) break;
                continue;
            };
            if (k != .name) continue;
            const v = p.parse() catch |e| {
                if (e == error.Eof) break;
                continue;
            };
            try keys.append(p.a, k.name);
            try vals.append(p.a, v);
        }
        const d = try p.a.create(Dict);
        d.* = .{ .keys = keys.items, .vals = vals.items };
        // a stream follows its dictionary
        const save = p.i;
        p.skipWs();
        if (p.i + 6 <= p.s.len and std.mem.eql(u8, p.s[p.i .. p.i + 6], "stream")) {
            p.i += 6;
            if (p.i < p.s.len and p.s[p.i] == '\r') p.i += 1;
            if (p.i < p.s.len and p.s[p.i] == '\n') p.i += 1;
            const start = p.i;
            var len: usize = 0;
            var ok = false;
            if (d.get("Length")) |lo| {
                var l = lo;
                if (l == .ref) {
                    if (p.doc) |doc| l = doc.load(l.ref.num);
                }
                if (l == .num and l.num >= 0) {
                    len = @intFromFloat(l.num);
                    if (start + len <= p.s.len) {
                        // the declared length is believed only when "endstream" follows it
                        const tail = p.s[start + len .. @min(p.s.len, start + len + 32)];
                        if (std.mem.indexOf(u8, tail, "endstream") != null) ok = true;
                    }
                }
            }
            if (!ok) {
                const e = std.mem.indexOfPos(u8, p.s, start, "endstream") orelse p.s.len;
                var end = e;
                if (end > start and p.s[end - 1] == '\n') end -= 1;
                if (end > start and p.s[end - 1] == '\r') end -= 1;
                len = end - start;
            }
            p.i = start + len;
            const st = try p.a.create(Stream);
            st.* = .{ .dict = d, .raw = p.s[start .. start + len] };
            if (std.mem.indexOfPos(u8, p.s, p.i, "endstream")) |e| {
                if (e < p.i + 64) p.i = e + 9;
            }
            return .{ .stream = st };
        }
        p.i = save;
        return .{ .dict = d };
    }
};

fn hexVal(c: u8) ?u8 {
    return switch (c) {
        '0'...'9' => c - '0',
        'a'...'f' => c - 'a' + 10,
        'A'...'F' => c - 'A' + 10,
        else => null,
    };
}

// ============================================================================================================
// Filters
// ============================================================================================================

fn inflate(a: Allocator, data: []const u8, container: std.compress.flate.Container) ![]u8 {
    var in: std.Io.Reader = .fixed(data);
    var aw: std.Io.Writer.Allocating = .init(a);
    const win = try a.alloc(u8, std.compress.flate.max_window_len);
    var dc: std.compress.flate.Decompress = .init(&in, container, win);
    _ = dc.reader.streamRemaining(&aw.writer) catch {
        // a damaged tail is common: keep what decoded
        if (aw.written().len == 0) return error.BadFlate;
    };
    return aw.written();
}

fn flate(a: Allocator, data: []const u8) ![]u8 {
    return inflate(a, data, .zlib) catch inflate(a, data, .raw);
}

fn asciiHex(a: Allocator, data: []const u8) ![]u8 {
    var out: std.ArrayList(u8) = .empty;
    var hi: ?u8 = null;
    for (data) |c| {
        if (c == '>') break;
        const v = hexVal(c) orelse continue;
        if (hi) |h| {
            try out.append(a, h * 16 + v);
            hi = null;
        } else hi = v;
    }
    if (hi) |h| try out.append(a, h * 16);
    return out.items;
}

fn ascii85(a: Allocator, data: []const u8) ![]u8 {
    var out: std.ArrayList(u8) = .empty;
    var tuple: u32 = 0;
    var n: usize = 0;
    var i: usize = 0;
    if (data.len >= 2 and data[0] == '<' and data[1] == '~') i = 2;
    while (i < data.len) : (i += 1) {
        const c = data[i];
        if (c == '~') break;
        if (isWs(c)) continue;
        if (c == 'z' and n == 0) {
            try out.appendSlice(a, &[_]u8{ 0, 0, 0, 0 });
            continue;
        }
        if (c < '!' or c > 'u') continue;
        tuple = tuple *% 85 +% (c - '!');
        n += 1;
        if (n == 5) {
            try out.appendSlice(a, &[_]u8{ @truncate(tuple >> 24), @truncate(tuple >> 16), @truncate(tuple >> 8), @truncate(tuple) });
            tuple = 0;
            n = 0;
        }
    }
    if (n > 1) {
        var k = n;
        while (k < 5) : (k += 1) tuple = tuple *% 85 +% 84;
        const bytes = [_]u8{ @truncate(tuple >> 24), @truncate(tuple >> 16), @truncate(tuple >> 8), @truncate(tuple) };
        try out.appendSlice(a, bytes[0 .. n - 1]);
    }
    return out.items;
}

fn lzw(a: Allocator, data: []const u8, early: bool) ![]u8 {
    var out: std.ArrayList(u8) = .empty;
    var table: std.ArrayList([]const u8) = .empty;
    var singles: [256]u8 = undefined;
    for (0..256) |k| singles[k] = @intCast(k);
    const reset = struct {
        fn f(t: *std.ArrayList([]const u8), al: Allocator, s: *[256]u8) !void {
            t.clearRetainingCapacity();
            for (0..256) |k| try t.append(al, s[k .. k + 1]);
            try t.append(al, "");
            try t.append(al, "");
        }
    }.f;
    try reset(&table, a, &singles);
    var bits: u32 = 9;
    var buf: u32 = 0;
    var nbuf: u32 = 0;
    var prev: ?[]const u8 = null;
    var i: usize = 0;
    while (true) {
        while (nbuf < bits and i < data.len) : (i += 1) {
            buf = (buf << 8) | data[i];
            nbuf += 8;
        }
        if (nbuf < bits) break;
        const code: u32 = (buf >> @intCast(nbuf - bits)) & ((@as(u32, 1) << @intCast(bits)) - 1);
        nbuf -= bits;
        if (code == 256) {
            try reset(&table, a, &singles);
            bits = 9;
            prev = null;
            continue;
        }
        if (code == 257) break;
        var entry: []const u8 = undefined;
        if (code < table.items.len) {
            entry = table.items[code];
        } else if (prev) |pv| {
            const e = try a.alloc(u8, pv.len + 1);
            @memcpy(e[0..pv.len], pv);
            e[pv.len] = pv[0];
            entry = e;
        } else break;
        try out.appendSlice(a, entry);
        if (prev) |pv| {
            const e = try a.alloc(u8, pv.len + 1);
            @memcpy(e[0..pv.len], pv);
            e[pv.len] = entry[0];
            try table.append(a, e);
        }
        prev = entry;
        const lim: usize = if (early) 1 else 0;
        if (table.items.len + lim >= (@as(usize, 1) << @intCast(bits)) and bits < 12) bits += 1;
    }
    return out.items;
}

fn runLength(a: Allocator, data: []const u8) ![]u8 {
    var out: std.ArrayList(u8) = .empty;
    var i: usize = 0;
    while (i < data.len) {
        const l = data[i];
        i += 1;
        if (l == 128) break;
        if (l < 128) {
            const n = @min(@as(usize, l) + 1, data.len - i);
            try out.appendSlice(a, data[i .. i + n]);
            i += n;
        } else {
            if (i >= data.len) break;
            try out.appendNTimes(a, data[i], 257 - @as(usize, l));
            i += 1;
        }
    }
    return out.items;
}

fn pngPredict(a: Allocator, data: []const u8, colors: usize, bpc: usize, columns: usize) ![]u8 {
    const bpp = @max(1, colors * bpc / 8);
    const rowlen = (columns * colors * bpc + 7) / 8;
    var out: std.ArrayList(u8) = .empty;
    const prevrow = try a.alloc(u8, rowlen);
    @memset(prevrow, 0);
    const row = try a.alloc(u8, rowlen);
    var i: usize = 0;
    while (i + 1 + rowlen <= data.len) : (i += 1 + rowlen) {
        const ft = data[i];
        @memcpy(row, data[i + 1 .. i + 1 + rowlen]);
        for (0..rowlen) |k| {
            const left: u8 = if (k >= bpp) row[k - bpp] else 0;
            const up: u8 = prevrow[k];
            const ul: u8 = if (k >= bpp) prevrow[k - bpp] else 0;
            row[k] = switch (ft) {
                1 => row[k] +% left,
                2 => row[k] +% up,
                3 => row[k] +% @as(u8, @truncate((@as(u16, left) + up) / 2)),
                4 => row[k] +% paeth(left, up, ul),
                else => row[k],
            };
        }
        try out.appendSlice(a, row);
        @memcpy(prevrow, row);
    }
    return out.items;
}

fn paeth(l: u8, u: u8, ul: u8) u8 {
    const p: i32 = @as(i32, l) + u - ul;
    const pa = @abs(p - l);
    const pb = @abs(p - u);
    const pc = @abs(p - ul);
    if (pa <= pb and pa <= pc) return l;
    if (pb <= pc) return u;
    return ul;
}

// ============================================================================================================
// The document
// ============================================================================================================

const StmCache = struct { data: []const u8, first: usize, offs: []usize };

pub const Doc = struct {
    a: Allocator,
    s: []const u8,
    offsets: std.AutoHashMapUnmanaged(u32, usize) = .empty,
    instm: std.AutoHashMapUnmanaged(u32, [2]u32) = .empty,
    stms: std.AutoHashMapUnmanaged(u32, StmCache) = .empty,
    cache: std.AutoHashMapUnmanaged(u32, Obj) = .empty,
    loading: std.AutoHashMapUnmanaged(u32, void) = .empty,
    encrypted: bool = false,
    tagged: bool = false,
    version: []const u8 = "",

    pub fn init(a: Allocator, s: []const u8) !Doc {
        var d = Doc{ .a = a, .s = s };
        if (s.len >= 8 and std.mem.eql(u8, s[0..5], "%PDF-")) {
            var e: usize = 5;
            while (e < s.len and e < 12 and !isWs(s[e])) e += 1;
            d.version = s[5..e];
        }
        try d.scan();
        d.encrypted = std.mem.indexOf(u8, s, "/Encrypt") != null;
        return d;
    }

    // Every "N G obj" in the file; a later definition of the same number wins (incremental updates).
    fn scan(d: *Doc) !void {
        const s = d.s;
        var i: usize = 0;
        while (std.mem.indexOfPos(u8, s, i, "obj")) |p| {
            i = p + 3;
            if (p + 3 < s.len and !isWs(s[p + 3]) and !isDelim(s[p + 3])) continue;
            if (p == 0 or !isWs(s[p - 1])) continue;
            var k = p;
            while (k > 0 and isWs(s[k - 1])) k -= 1;
            const ge = k;
            while (k > 0 and s[k - 1] >= '0' and s[k - 1] <= '9') k -= 1;
            if (k == ge) continue;
            while (k > 0 and isWs(s[k - 1])) k -= 1;
            const ne = k;
            while (k > 0 and s[k - 1] >= '0' and s[k - 1] <= '9') k -= 1;
            if (k == ne) continue;
            if (k > 0 and !isWs(s[k - 1]) and !isDelim(s[k - 1])) continue;
            const num = std.fmt.parseInt(u32, s[k..ne], 10) catch continue;
            try d.offsets.put(d.a, num, k);
        }
        // object streams
        var it = d.offsets.iterator();
        var stm_nums: std.ArrayList(u32) = .empty;
        while (it.next()) |e| {
            const off = e.value_ptr.*;
            const win = s[off..@min(s.len, off + 600)];
            if (std.mem.indexOf(u8, win, "/ObjStm") != null) try stm_nums.append(d.a, e.key_ptr.*);
        }
        for (stm_nums.items) |sn| {
            const o = d.load(sn);
            if (o != .stream) continue;
            const st = o.stream;
            const n = numOf(d.resolve(st.dict.get("N") orelse .nul)) orelse continue;
            const first = numOf(d.resolve(st.dict.get("First") orelse .nul)) orelse continue;
            const data = d.decode(st) catch continue;
            var p = Parser{ .s = data, .i = 0, .a = d.a, .doc = null };
            var offs: std.ArrayList(usize) = .empty;
            var idx: u32 = 0;
            while (idx < @as(u32, @intFromFloat(n))) : (idx += 1) {
                const on = p.parse() catch break;
                const oo = p.parse() catch break;
                if (on != .num or oo != .num) break;
                const onum: u32 = @intFromFloat(on.num);
                try offs.append(d.a, @intFromFloat(oo.num));
                if (!d.offsets.contains(onum)) try d.instm.put(d.a, onum, .{ sn, idx });
            }
            try d.stms.put(d.a, sn, .{ .data = data, .first = @intFromFloat(first), .offs = offs.items });
        }
    }

    pub fn load(d: *Doc, num: u32) Obj {
        if (d.cache.get(num)) |o| return o;
        if (d.loading.contains(num)) return .nul;
        d.loading.put(d.a, num, {}) catch return .nul;
        defer _ = d.loading.remove(num);
        var result: Obj = .nul;
        if (d.offsets.get(num)) |off| {
            var p = Parser{ .s = d.s, .i = off, .a = d.a, .doc = d };
            _ = p.regular();
            p.skipWs();
            _ = p.regular();
            p.skipWs();
            const kw = p.regular();
            if (std.mem.eql(u8, kw, "obj")) result = p.parse() catch .nul;
        } else if (d.instm.get(num)) |loc| {
            if (d.stms.get(loc[0])) |sc| {
                if (loc[1] < sc.offs.len) {
                    const at = sc.first + sc.offs[loc[1]];
                    if (at < sc.data.len) {
                        var p = Parser{ .s = sc.data, .i = at, .a = d.a, .doc = d };
                        result = p.parse() catch .nul;
                    }
                }
            }
        }
        d.cache.put(d.a, num, result) catch {};
        return result;
    }

    pub fn resolve(d: *Doc, o: Obj) Obj {
        var x = o;
        var n: usize = 0;
        while (x == .ref and n < 32) : (n += 1) x = d.load(x.ref.num);
        return if (x == .ref) .nul else x;
    }

    fn dictOf(d: *Doc, o: Obj) ?*Dict {
        return switch (d.resolve(o)) {
            .dict => |x| x,
            .stream => |st| st.dict,
            else => null,
        };
    }

    fn get(d: *Doc, dict: *Dict, k: []const u8) Obj {
        return d.resolve(dict.get(k) orelse .nul);
    }

    pub fn decode(d: *Doc, st: *Stream) ![]const u8 {
        var data: []const u8 = st.raw;
        const f = d.get(st.dict, "Filter");
        const parms = d.get(st.dict, "DecodeParms");
        var names: [8][]const u8 = undefined;
        var pars: [8]?*Dict = .{null} ** 8;
        var n: usize = 0;
        switch (f) {
            .name => |nm| {
                names[0] = nm;
                pars[0] = d.dictOf(parms);
                n = 1;
            },
            .arr => |arr| for (arr, 0..) |x, k| {
                if (n >= 8) break;
                const xr = d.resolve(x);
                if (xr != .name) continue;
                names[n] = xr.name;
                if (parms == .arr and k < parms.arr.len) pars[n] = d.dictOf(parms.arr[k]);
                n += 1;
            },
            else => {},
        }
        for (names[0..n], 0..) |nm, k| {
            if (eq(nm, "FlateDecode") or eq(nm, "Fl")) {
                data = try flate(d.a, data);
                data = try d.predict(data, pars[k]);
            } else if (eq(nm, "ASCIIHexDecode") or eq(nm, "AHx")) {
                data = try asciiHex(d.a, data);
            } else if (eq(nm, "ASCII85Decode") or eq(nm, "A85")) {
                data = try ascii85(d.a, data);
            } else if (eq(nm, "LZWDecode") or eq(nm, "LZW")) {
                var early = true;
                if (pars[k]) |pd| if (numOf(d.get(pd, "EarlyChange"))) |v| {
                    early = v != 0;
                };
                data = try lzw(d.a, data, early);
                data = try d.predict(data, pars[k]);
            } else if (eq(nm, "RunLengthDecode") or eq(nm, "RL")) {
                data = try runLength(d.a, data);
            } else return error.UnsupportedFilter; // images (DCT, JPX, CCITT, JBIG2): not text
        }
        return data;
    }

    fn predict(d: *Doc, data: []const u8, parms: ?*Dict) ![]const u8 {
        const pd = parms orelse return data;
        const pred = numOf(d.get(pd, "Predictor")) orelse return data;
        if (pred < 10) return data;
        const colors: usize = @intFromFloat(numOf(d.get(pd, "Colors")) orelse 1);
        const bpc: usize = @intFromFloat(numOf(d.get(pd, "BitsPerComponent")) orelse 8);
        const cols: usize = @intFromFloat(numOf(d.get(pd, "Columns")) orelse 1);
        return pngPredict(d.a, data, colors, bpc, cols);
    }

    // The catalog: the trailer's /Root (latest first), else an XRef stream's /Root, else any /Type /Catalog.
    fn catalog(d: *Doc) ?*Dict {
        var i: usize = d.s.len;
        while (i > 0) {
            const p = std.mem.lastIndexOf(u8, d.s[0..i], "trailer") orelse break;
            var ps = Parser{ .s = d.s, .i = p + 7, .a = d.a, .doc = d };
            if (ps.parse()) |o| {
                if (o == .dict) if (o.dict.get("Root")) |r| if (d.dictOf(r)) |c| return c;
            } else |_| {}
            i = p;
        }
        var best: ?*Dict = null;
        var best_off: usize = 0;
        var it = d.offsets.iterator();
        while (it.next()) |e| {
            const off = e.value_ptr.*;
            const win = d.s[off..@min(d.s.len, off + 1200)];
            const is_cat = std.mem.indexOf(u8, win, "/Catalog") != null;
            const is_x = std.mem.indexOf(u8, win, "/XRef") != null;
            if (!is_cat and !is_x) continue;
            const o = d.load(e.key_ptr.*);
            const dd = d.dictOf(o) orelse continue;
            var cand: ?*Dict = null;
            if (is_x) {
                if (dd.get("Root")) |r| cand = d.dictOf(r);
            }
            if (cand == null) {
                const t = d.get(dd, "Type");
                if (t == .name and eq(t.name, "Catalog")) cand = dd;
            }
            if (cand != null and off >= best_off) {
                best = cand;
                best_off = off;
            }
        }
        if (best == null) {
            var it2 = d.instm.iterator();
            while (it2.next()) |e| {
                const dd = d.dictOf(d.load(e.key_ptr.*)) orelse continue;
                const t = d.get(dd, "Type");
                if (t == .name and eq(t.name, "Catalog")) return dd;
            }
        }
        return best;
    }
};

fn eq(a: []const u8, b: []const u8) bool {
    return std.mem.eql(u8, a, b);
}

fn numOf(o: Obj) ?f64 {
    return switch (o) {
        .num => |v| v,
        else => null,
    };
}

// ============================================================================================================
// Fonts
// ============================================================================================================

const win_hi = [32]u21{ 0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0xFFFD, 0x017D, 0xFFFD, 0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0xFFFD, 0x017E, 0x0178 };

const mac_hi = [128]u21{
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1, 0x00E0, 0x00E2, 0x00E4, 0x00E3, 0x00E5, 0x00E7, 0x00E9, 0x00E8,
    0x00EA, 0x00EB, 0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3, 0x00F2, 0x00F4, 0x00F6, 0x00F5, 0x00FA, 0x00F9, 0x00FB, 0x00FC,
    0x2020, 0x00B0, 0x00A2, 0x00A3, 0x00A7, 0x2022, 0x00B6, 0x00DF, 0x00AE, 0x00A9, 0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8,
    0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5, 0x2202, 0x2211, 0x220F, 0x03C0, 0x222B, 0x00AA, 0x00BA, 0x03A9, 0x00E6, 0x00F8,
    0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248, 0x2206, 0x00AB, 0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153,
    0x2013, 0x2014, 0x201C, 0x201D, 0x2018, 0x2019, 0x00F7, 0x25CA, 0x00FF, 0x0178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02,
    0x2021, 0x00B7, 0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1, 0x00CB, 0x00C8, 0x00CD, 0x00CE, 0x00CF, 0x00CC, 0x00D3, 0x00D4,
    0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC, 0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD, 0x02DB, 0x02C7,
};

const GlyphName = struct { n: []const u8, c: u21 };
const glyph_names = [_]GlyphName{
    .{ .n = "space", .c = 0x20 },          .{ .n = "exclam", .c = '!' },          .{ .n = "quotedbl", .c = '"' },        .{ .n = "numbersign", .c = '#' },
    .{ .n = "dollar", .c = '$' },          .{ .n = "percent", .c = '%' },         .{ .n = "ampersand", .c = '&' },       .{ .n = "quotesingle", .c = '\'' },
    .{ .n = "parenleft", .c = '(' },       .{ .n = "parenright", .c = ')' },      .{ .n = "asterisk", .c = '*' },        .{ .n = "plus", .c = '+' },
    .{ .n = "comma", .c = ',' },           .{ .n = "hyphen", .c = '-' },          .{ .n = "period", .c = '.' },          .{ .n = "slash", .c = '/' },
    .{ .n = "zero", .c = '0' },            .{ .n = "one", .c = '1' },             .{ .n = "two", .c = '2' },             .{ .n = "three", .c = '3' },
    .{ .n = "four", .c = '4' },            .{ .n = "five", .c = '5' },            .{ .n = "six", .c = '6' },             .{ .n = "seven", .c = '7' },
    .{ .n = "eight", .c = '8' },           .{ .n = "nine", .c = '9' },            .{ .n = "colon", .c = ':' },           .{ .n = "semicolon", .c = ';' },
    .{ .n = "less", .c = '<' },            .{ .n = "equal", .c = '=' },           .{ .n = "greater", .c = '>' },         .{ .n = "question", .c = '?' },
    .{ .n = "at", .c = '@' },              .{ .n = "bracketleft", .c = '[' },     .{ .n = "backslash", .c = '\\' },      .{ .n = "bracketright", .c = ']' },
    .{ .n = "asciicircum", .c = '^' },     .{ .n = "underscore", .c = '_' },      .{ .n = "grave", .c = '`' },           .{ .n = "braceleft", .c = '{' },
    .{ .n = "bar", .c = '|' },             .{ .n = "braceright", .c = '}' },      .{ .n = "asciitilde", .c = '~' },      .{ .n = "quoteleft", .c = 0x2018 },
    .{ .n = "quoteright", .c = 0x2019 },   .{ .n = "quotedblleft", .c = 0x201C }, .{ .n = "quotedblright", .c = 0x201D }, .{ .n = "quotesinglbase", .c = 0x201A },
    .{ .n = "quotedblbase", .c = 0x201E }, .{ .n = "endash", .c = 0x2013 },       .{ .n = "emdash", .c = 0x2014 },       .{ .n = "bullet", .c = 0x2022 },
    .{ .n = "ellipsis", .c = 0x2026 },     .{ .n = "fi", .c = 0xFB01 },           .{ .n = "fl", .c = 0xFB02 },           .{ .n = "ff", .c = 0xFB00 },
    .{ .n = "ffi", .c = 0xFB03 },          .{ .n = "ffl", .c = 0xFB04 },          .{ .n = "Euro", .c = 0x20AC },         .{ .n = "trademark", .c = 0x2122 },
    .{ .n = "copyright", .c = 0xA9 },      .{ .n = "registered", .c = 0xAE },     .{ .n = "degree", .c = 0xB0 },         .{ .n = "section", .c = 0xA7 },
    .{ .n = "paragraph", .c = 0xB6 },      .{ .n = "dagger", .c = 0x2020 },       .{ .n = "daggerdbl", .c = 0x2021 },    .{ .n = "guillemotleft", .c = 0xAB },
    .{ .n = "guillemotright", .c = 0xBB }, .{ .n = "guilsinglleft", .c = 0x2039 }, .{ .n = "guilsinglright", .c = 0x203A }, .{ .n = "periodcentered", .c = 0xB7 },
    .{ .n = "minus", .c = 0x2212 },        .{ .n = "multiply", .c = 0xD7 },       .{ .n = "divide", .c = 0xF7 },         .{ .n = "plusminus", .c = 0xB1 },
    .{ .n = "germandbls", .c = 0xDF },     .{ .n = "AE", .c = 0xC6 },             .{ .n = "ae", .c = 0xE6 },             .{ .n = "OE", .c = 0x152 },
    .{ .n = "oe", .c = 0x153 },            .{ .n = "Oslash", .c = 0xD8 },         .{ .n = "oslash", .c = 0xF8 },         .{ .n = "dotlessi", .c = 0x131 },
    .{ .n = "nbspace", .c = 0xA0 },        .{ .n = "sterling", .c = 0xA3 },       .{ .n = "yen", .c = 0xA5 },            .{ .n = "cent", .c = 0xA2 },
    .{ .n = "exclamdown", .c = 0xA1 },     .{ .n = "questiondown", .c = 0xBF },   .{ .n = "ordfeminine", .c = 0xAA },    .{ .n = "ordmasculine", .c = 0xBA },
    .{ .n = "mu", .c = 0xB5 },             .{ .n = "Eth", .c = 0xD0 },            .{ .n = "eth", .c = 0xF0 },            .{ .n = "Thorn", .c = 0xDE },
    .{ .n = "thorn", .c = 0xFE },          .{ .n = "onehalf", .c = 0xBD },        .{ .n = "onequarter", .c = 0xBC },     .{ .n = "threequarters", .c = 0xBE },
    .{ .n = "brokenbar", .c = 0xA6 },      .{ .n = "logicalnot", .c = 0xAC },     .{ .n = "dieresis", .c = 0xA8 },       .{ .n = "acute", .c = 0xB4 },
    .{ .n = "cedilla", .c = 0xB8 },        .{ .n = "macron", .c = 0xAF },         .{ .n = "circumflex", .c = 0x2C6 },    .{ .n = "tilde", .c = 0x2DC },
};

// A letter with an accent named after it ("eacute", "Ccedilla") composes to its precomposed Latin-1 code point.
const Accent = struct { suffix: []const u8, base: []const u8, cps: []const u21 };
const accents = [_]Accent{
    .{ .suffix = "grave", .base = "AEIOUaeiou", .cps = &.{ 0xC0, 0xC8, 0xCC, 0xD2, 0xD9, 0xE0, 0xE8, 0xEC, 0xF2, 0xF9 } },
    .{ .suffix = "acute", .base = "AEIOUYaeiouy", .cps = &.{ 0xC1, 0xC9, 0xCD, 0xD3, 0xDA, 0xDD, 0xE1, 0xE9, 0xED, 0xF3, 0xFA, 0xFD } },
    .{ .suffix = "circumflex", .base = "AEIOUaeiou", .cps = &.{ 0xC2, 0xCA, 0xCE, 0xD4, 0xDB, 0xE2, 0xEA, 0xEE, 0xF4, 0xFB } },
    .{ .suffix = "dieresis", .base = "AEIOUaeiouy", .cps = &.{ 0xC4, 0xCB, 0xCF, 0xD6, 0xDC, 0xE4, 0xEB, 0xEF, 0xF6, 0xFC, 0xFF } },
    .{ .suffix = "tilde", .base = "ANOano", .cps = &.{ 0xC3, 0xD1, 0xD5, 0xE3, 0xF1, 0xF5 } },
    .{ .suffix = "ring", .base = "Aa", .cps = &.{ 0xC5, 0xE5 } },
    .{ .suffix = "cedilla", .base = "Cc", .cps = &.{ 0xC7, 0xE7 } },
    .{ .suffix = "caron", .base = "SZsz", .cps = &.{ 0x160, 0x17D, 0x161, 0x17E } },
};

fn glyphCodepoint(name_in: []const u8) ?u21 {
    var name = name_in;
    if (std.mem.indexOfScalar(u8, name, '.')) |k| name = name[0..k];
    if (name.len == 0) return null;
    if (name.len == 1 and std.ascii.isAlphabetic(name[0])) return name[0];
    if (name.len == 7 and std.mem.startsWith(u8, name, "uni")) return std.fmt.parseInt(u21, name[3..7], 16) catch null;
    if (name.len >= 5 and name.len <= 7 and name[0] == 'u') return std.fmt.parseInt(u21, name[1..], 16) catch null;
    for (glyph_names) |g| if (eq(g.n, name)) return g.c;
    if (name.len >= 2) {
        for (accents) |ac| {
            if (name.len == 1 + ac.suffix.len and std.mem.endsWith(u8, name, ac.suffix)) {
                if (std.mem.indexOfScalar(u8, ac.base, name[0])) |k| return ac.cps[k];
            }
        }
    }
    return null;
}

const Font = struct {
    two_byte: bool = false,
    cmap: std.AutoHashMapUnmanaged(u32, []const u8) = .empty,
    enc: [256]?[]const u8 = .{null} ** 256,
    widths: std.AutoHashMapUnmanaged(u32, f32) = .empty,
    dw: f32 = 500,
    wscale: f32 = 0.001, // widths to text space: 1/1000, or a Type3 font's own FontMatrix
    bold: bool = false,
    italic: bool = false,
    mono: bool = false,
    t3_face: []const u8 = "", // a Type3 font's descriptor face name, without its subset tag (a browser's synthetic bold?)
    std14w: ?[]const std14.Entry = null, // a standard font named without a /Widths array: its published widths, by code point

    fn text(f: *const Font, code: u32) []const u8 {
        if (f.cmap.get(code)) |t| return t;
        if (!f.two_byte and code < 256) {
            if (f.enc[code]) |t| return t;
        }
        return "";
    }
    fn width(f: *const Font, code: u32) f32 {
        if (f.widths.get(code)) |w| return w;
        // a standard font the file names without widths: the glyph's text, through the font's encoding, finds its
        // published width (every glyph used to take the 500 default, so a line of Helvetica ran a fifth too long)
        if (f.std14w) |t| {
            const s = f.text(code);
            if (s.len > 0) {
                const n = std.unicode.utf8ByteSequenceLength(s[0]) catch 1;
                if (n <= s.len) {
                    const cp = std.unicode.utf8Decode(s[0..n]) catch 0;
                    if (std14.widthOf(t, cp)) |w| return w;
                }
            }
        }
        return f.dw;
    }
};

fn utf8Of(a: Allocator, cp: u21) ![]const u8 {
    var buf: [4]u8 = undefined;
    const n = std.unicode.utf8Encode(cp, &buf) catch return "";
    return try a.dupe(u8, buf[0..n]);
}

fn latin1ToUtf8(a: Allocator, b: []const u8) ![]const u8 {
    var out: std.ArrayList(u8) = .empty;
    for (b) |c| {
        if (c < 0x80) {
            try out.append(a, c);
            continue;
        }
        var b4: [4]u8 = undefined;
        const n = std.unicode.utf8Encode(@as(u21, c), &b4) catch 0;
        try out.appendSlice(a, b4[0..n]);
    }
    return out.items;
}

fn utf16beToUtf8(a: Allocator, b: []const u8) ![]const u8 {
    var out: std.ArrayList(u8) = .empty;
    var i: usize = 0;
    while (i + 1 < b.len) : (i += 2) {
        var cp: u21 = (@as(u21, b[i]) << 8) | b[i + 1];
        if (cp >= 0xD800 and cp <= 0xDBFF and i + 3 < b.len) {
            const lo: u21 = (@as(u21, b[i + 2]) << 8) | b[i + 3];
            if (lo >= 0xDC00 and lo <= 0xDFFF) {
                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                i += 2;
            }
        }
        var buf: [4]u8 = undefined;
        const n = std.unicode.utf8Encode(cp, &buf) catch continue;
        try out.appendSlice(a, buf[0..n]);
    }
    return out.items;
}

fn codeOf(b: []const u8) u32 {
    var v: u32 = 0;
    for (b) |c| v = (v << 8) | c;
    return v;
}

// ToUnicode: codespace ranges set the code width; bfchar and bfrange (both forms) map codes to UTF-16BE text.
fn parseToUnicode(f: *Font, a: Allocator, data: []const u8) !void {
    var p = Parser{ .s = data, .i = 0, .a = a, .doc = null };
    var ops: std.ArrayList(Obj) = .empty;
    var mode: enum { none, cs, bfchar, bfrange } = .none;
    while (true) {
        const o = p.parse() catch |e| {
            if (e == error.Eof) break;
            continue;
        };
        if (o == .op) {
            const t = o.op;
            if (eq(t, "begincodespacerange")) {
                mode = .cs;
            } else if (eq(t, "beginbfchar")) {
                mode = .bfchar;
            } else if (eq(t, "beginbfrange")) {
                mode = .bfrange;
            } else if (eq(t, "endcodespacerange")) {
                var k: usize = 0;
                while (k + 1 < ops.items.len) : (k += 2) {
                    if (ops.items[k] == .str) f.two_byte = ops.items[k].str.len >= 2;
                }
                mode = .none;
            } else if (eq(t, "endbfchar")) {
                var k: usize = 0;
                while (k + 1 < ops.items.len) : (k += 2) {
                    if (ops.items[k] != .str or ops.items[k + 1] != .str) continue;
                    try f.cmap.put(a, codeOf(ops.items[k].str), try utf16beToUtf8(a, ops.items[k + 1].str));
                }
                mode = .none;
            } else if (eq(t, "endbfrange")) {
                var k: usize = 0;
                while (k + 2 < ops.items.len) : (k += 3) {
                    if (ops.items[k] != .str or ops.items[k + 1] != .str) continue;
                    const lo = codeOf(ops.items[k].str);
                    const hi = codeOf(ops.items[k + 1].str);
                    if (hi < lo or hi - lo > 65535) continue;
                    switch (ops.items[k + 2]) {
                        .str => |dst| {
                            var c = lo;
                            var cur = try a.dupe(u8, dst);
                            while (c <= hi) : (c += 1) {
                                try f.cmap.put(a, c, try utf16beToUtf8(a, cur));
                                const nxt = try a.dupe(u8, cur);
                                // (the destination counts up as a whole number: a range may run across a byte boundary,
                                //  <0249> <027b> <3131> and MuPDF's whole-font maps do)
                                var bi = nxt.len;
                                while (bi > 0) {
                                    bi -= 1;
                                    nxt[bi] +%= 1;
                                    if (nxt[bi] != 0 or nxt.len - bi >= 2) break;
                                }
                                cur = nxt;
                            }
                        },
                        .arr => |arr| for (arr, 0..) |x, j| {
                            if (x != .str) continue;
                            try f.cmap.put(a, lo + @as(u32, @intCast(j)), try utf16beToUtf8(a, x.str));
                        },
                        else => {},
                    }
                }
                mode = .none;
            }
            ops.clearRetainingCapacity();
            continue;
        }
        if (mode != .none) try ops.append(a, o);
    }
}

// A font name without its subset tag: "AAAAAA+FranklinGothic-Book" -> "FranklinGothic-Book"
fn faceBase(n: []const u8) []const u8 {
    if (n.len > 7 and n[6] == '+') return n[7..];
    return n;
}

fn loadFont(d: *Doc, fd: *Dict) !*Font {
    const a = d.a;
    const f = try a.create(Font);
    f.* = .{};
    const sub = d.get(fd, "Subtype");
    const is0 = sub == .name and eq(sub.name, "Type0");
    var base_name: []const u8 = "";
    const bf = d.get(fd, "BaseFont");
    if (bf == .name) base_name = bf.name;
    if (std.mem.indexOfScalar(u8, base_name, '+')) |k| base_name = base_name[k + 1 ..];
    var desc: ?*Dict = d.dictOf(fd.get("FontDescriptor") orelse .nul);
    if (is0) {
        f.two_byte = true;
        f.dw = 1000;
        const dfs = d.get(fd, "DescendantFonts");
        if (dfs == .arr and dfs.arr.len > 0) {
            if (d.dictOf(dfs.arr[0])) |cid| {
                if (numOf(d.get(cid, "DW"))) |v| f.dw = @floatCast(v);
                if (desc == null) desc = d.dictOf(cid.get("FontDescriptor") orelse .nul);
                const w = d.get(cid, "W");
                if (w == .arr) {
                    var k: usize = 0;
                    const items = w.arr;
                    while (k < items.len) {
                        const c0 = numOf(d.resolve(items[k])) orelse break;
                        if (k + 1 >= items.len) break;
                        const nx = d.resolve(items[k + 1]);
                        if (nx == .arr) {
                            for (nx.arr, 0..) |wv, j| if (numOf(d.resolve(wv))) |v| try f.widths.put(a, @as(u32, @intFromFloat(c0)) + @as(u32, @intCast(j)), @floatCast(v));
                            k += 2;
                        } else {
                            if (k + 2 >= items.len) break;
                            const c1 = numOf(nx) orelse break;
                            const v = numOf(d.resolve(items[k + 2])) orelse break;
                            var c: u32 = @intFromFloat(c0);
                            while (c <= @as(u32, @intFromFloat(c1)) and c - @as(u32, @intFromFloat(c0)) < 65536) : (c += 1) try f.widths.put(a, c, @floatCast(v));
                            k += 3;
                        }
                    }
                }
            }
        }
    } else {
        // simple font: base encoding, then /Differences
        var base_enc: enum { win, mac, std_ } = .win;
        const enc = d.get(fd, "Encoding");
        var diffs: ?[]Obj = null;
        switch (enc) {
            .name => |nm| {
                if (eq(nm, "MacRomanEncoding")) base_enc = .mac;
            },
            .dict => |ed| {
                const be = d.get(ed, "BaseEncoding");
                if (be == .name and eq(be.name, "MacRomanEncoding")) base_enc = .mac;
                const df = d.get(ed, "Differences");
                if (df == .arr) diffs = df.arr;
            },
            else => {},
        }
        var c: usize = 0;
        while (c < 256) : (c += 1) {
            var cp: u21 = @intCast(c);
            if (c < 32) continue;
            if (c >= 128) {
                if (base_enc == .mac) cp = mac_hi[c - 128] else if (c < 160) cp = win_hi[c - 128];
            }
            // (WinAnsiEncoding sends its unused codes to the bullet: ReportLab draws a list bullet as the byte 127)
            if (base_enc != .mac and (c == 0x7F or c == 0x81 or c == 0x8D or c == 0x8F or c == 0x90 or c == 0x9D)) cp = 0x2022;
            if (cp == 0xFFFD) continue;
            f.enc[c] = try utf8Of(a, cp);
        }
        if (diffs) |arr| {
            var code: u32 = 0;
            for (arr) |x| {
                const xr = d.resolve(x);
                switch (xr) {
                    .num => |v| code = @intFromFloat(v),
                    .name => |nm| {
                        if (code < 256) {
                            if (glyphCodepoint(nm)) |cp| f.enc[code] = try utf8Of(a, cp);
                        }
                        code += 1;
                    },
                    else => {},
                }
            }
        }
        const fc = numOf(d.get(fd, "FirstChar")) orelse 0;
        const ws = d.get(fd, "Widths");
        if (ws == .arr) for (ws.arr, 0..) |wv, j| if (numOf(d.resolve(wv))) |v| try f.widths.put(a, @as(u32, @intFromFloat(fc)) + @as(u32, @intCast(j)), @floatCast(v));
    }
    if (desc) |dd| {
        if (numOf(d.get(dd, "MissingWidth"))) |v| {
            if (!is0 and v > 0) f.dw = @floatCast(v);
        }
        if (numOf(d.get(dd, "Flags"))) |fl| {
            const flags: u32 = @intFromFloat(fl);
            if (flags & 1 != 0) f.mono = true;
            if (flags & 0x40000 != 0) f.bold = true;
            if (flags & 0x40 != 0) f.italic = true;
        }
        if (numOf(d.get(dd, "FontWeight"))) |v| {
            if (v >= 600) f.bold = true;
        }
    }
    var lower_buf: [128]u8 = undefined;
    const ln = @min(base_name.len, lower_buf.len);
    const lower = std.ascii.lowerString(lower_buf[0..ln], base_name[0..ln]);
    if (std.mem.indexOf(u8, lower, "bold") != null or std.mem.indexOf(u8, lower, "black") != null or std.mem.indexOf(u8, lower, "heavy") != null or std.mem.indexOf(u8, lower, "semibold") != null or std.mem.indexOf(u8, lower, "demi") != null) f.bold = true; // ("FranklinGothic-Demi" is a semibold)
    if (std.mem.indexOf(u8, lower, "italic") != null or std.mem.indexOf(u8, lower, "oblique") != null) f.italic = true;
    if (std.mem.indexOf(u8, lower, "mono") != null or std.mem.indexOf(u8, lower, "courier") != null or std.mem.indexOf(u8, lower, "consol") != null or std.mem.indexOf(u8, lower, "menlo") != null) f.mono = true;
    // a Type3 font gives its widths in glyph units, turned into text space by its own FontMatrix (Chrome draws
    // synthetic bold this way): read as thousandths, every advance would be wrong
    if (sub == .name and eq(sub.name, "Type3")) {
        const fm = d.get(fd, "FontMatrix");
        if (fm == .arr and fm.arr.len >= 1) {
            if (numOf(d.resolve(fm.arr[0]))) |v| {
                if (v != 0) f.wscale = @floatCast(@abs(v));
            }
        }
        // (a Type3 font whose descriptor names a real, upright face may be that face emboldened by the browser --
        //  the descriptor still says weight 400, the outlines are drawn thicker; whether it is, the page's other
        //  fonts tell: see fontFor)
        if (desc) |dd| {
            const fnm = d.get(dd, "FontName");
            const upright = (numOf(d.get(dd, "ItalicAngle")) orelse 0) == 0;
            if (fnm == .name and upright) f.t3_face = faceBase(fnm.name);
        }
    }
    // one of the twelve Latin standard fonts, named without a /Widths array: every reader is expected to know its
    // widths (PDF 1.7, 9.6.2.2), so they are taken from Adobe's published metrics (pdf_std14.zig)
    if (!f.two_byte and f.widths.count() == 0 and !(sub == .name and eq(sub.name, "Type3"))) f.std14w = std14.table(base_name);
    const tu = d.resolve(fd.get("ToUnicode") orelse .nul);
    if (tu == .stream) {
        if (d.decode(tu.stream)) |data| {
            const tb = f.two_byte;
            parseToUnicode(f, a, data) catch {};
            // (a simple font's codes are one byte whatever its ToUnicode codespace says: matplotlib writes <0000> <ffff>)
            f.two_byte = if (is0) tb or f.two_byte else tb;
        } else |_| {}
    }
    return f;
}

// ============================================================================================================
// Content streams
// ============================================================================================================

const M = [6]f64;
const ident: M = .{ 1, 0, 0, 1, 0, 0 };

fn mul(m1: M, m2: M) M {
    return .{
        m1[0] * m2[0] + m1[1] * m2[2],
        m1[0] * m2[1] + m1[1] * m2[3],
        m1[2] * m2[0] + m1[3] * m2[2],
        m1[2] * m2[1] + m1[3] * m2[3],
        m1[4] * m2[0] + m1[5] * m2[2] + m2[4],
        m1[4] * m2[1] + m1[5] * m2[3] + m2[5],
    };
}

fn apply(m: M, x: f64, y: f64) [2]f64 {
    return .{ x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5] };
}

pub const Glyph = struct {
    x: f32, // origin, page space with y DOWN from the page top
    y: f32,
    w: f32, // advance
    size: f32,
    bold: bool,
    mono: bool,
    italic: bool,
    t0: u32, // text in Result.text_bytes
    tn: u16,
    actual: bool = false, // its text is a marked span's ActualText: logical, never mirrored
    ink: f32 = -1, // its own width when character spacing (Tc) moves the pen further; -1 when that is the advance
};

const Rule = struct { x0: f32, y0: f32, x1: f32, y1: f32 }; // a thin rectangle or a stroked line: a table ruling
// an image XObject drawn on a page: where it lands (page coordinates, y down) and the stream it comes from
const ImageRef = struct { x0: f32, y0: f32, x1: f32, y1: f32, st: *Stream, w: u32, h: u32, bpc: u32 };

const GState = struct {
    ctm: M = ident,
    font: ?*Font = null,
    fs: f64 = 0,
    tc: f64 = 0,
    tw: f64 = 0,
    th: f64 = 1,
    tl: f64 = 0,
    rise: f64 = 0,
    tr: u8 = 0, // text render mode; 2 = fill and stroke, how a browser draws a bold it has no face for
    fill_white: bool = false, // the non-stroking colour is white (a white band behind a row is no band)
};

// An open marked-content span: its ActualText (null when none), the glyph count at its start, and the extent of
// every glyph shown inside it -- with or without text of its own -- plus one of them as a template
const MarkSpan = struct {
    actual: ?[]const u8,
    start: usize,
    x0: f32 = 1e9,
    x1: f32 = -1e9,
    tpl: ?Glyph = null,
};

const Interp = struct {
    d: *Doc,
    a: Allocator,
    glyphs: *std.ArrayList(Glyph),
    rules: *std.ArrayList(Rule),
    dots: *std.ArrayList(Rule),
    fills: *std.ArrayList(Rule),
    images: *std.ArrayList(ImageRef),
    text: *std.ArrayList(u8),
    fonts: *std.AutoHashMapUnmanaged(usize, *Font),
    page_top: f64,
    page_left: f64,
    gs: GState = .{},
    stack: std.ArrayList(GState) = .empty,
    tm: M = ident,
    tlm: M = ident,
    path: std.ArrayList([4]f64) = .empty, // pending rectangles and segments, user space
    pb: [4]f64 = .{ 1e18, 1e18, -1e18, -1e18 }, // the bounding box of the whole pending path, curves included
    curved: bool = false, // the pending path has a curve (a disc or a circle, not a ruling)
    squares: std.ArrayList([4]f64) = .empty, // the pending rectangles of a few points, square: check boxes if stroked
    cur: [2]f64 = .{ 0, 0 },
    start: [2]f64 = .{ 0, 0 },
    depth: u32 = 0,
    // open marked-content spans: the ActualText of each (null when it has none) and the glyph count at its start
    marked: std.ArrayList(MarkSpan) = .empty,

    fn fontFor(it: *Interp, res: ?*Dict, name: []const u8) ?*Font {
        const r = res orelse return null;
        const fdict = it.d.dictOf(r.get("Font") orelse .nul) orelse return null;
        const fo = fdict.get(name) orelse return null;
        const fd = it.d.dictOf(fo) orelse return null;
        const key = @intFromPtr(fd);
        if (it.fonts.get(key)) |f| return f;
        const f = loadFont(it.d, fd) catch return null;
        // a synthetic bold: the Type3 face has a twin on the page drawn from the real font file (k03's headings in
        // FranklinGothic-Book emboldened beside its body in FranklinGothic-Book) -- a variable font drawn entirely
        // as Type3 (Bahnschrift) has no such twin and keeps the weight its name says
        if (f.t3_face.len > 0 and !f.bold) {
            for (fdict.vals) |ov| {
                const od = it.d.dictOf(ov) orelse continue;
                if (od == fd) continue;
                const sub = it.d.resolve(od.get("Subtype") orelse .nul);
                if (sub == .name and eq(sub.name, "Type3")) continue;
                var desc_d: ?*Dict = it.d.dictOf(od.get("FontDescriptor") orelse .nul);
                if (desc_d == null) {
                    const dfs = it.d.resolve(od.get("DescendantFonts") orelse .nul);
                    if (dfs == .arr and dfs.arr.len > 0) {
                        if (it.d.dictOf(dfs.arr[0])) |df0| desc_d = it.d.dictOf(df0.get("FontDescriptor") orelse .nul);
                    }
                }
                const dd = desc_d orelse continue;
                const nm = it.d.resolve(dd.get("FontName") orelse .nul);
                if (nm == .name and eq(faceBase(nm.name), f.t3_face)) {
                    f.bold = true;
                    break;
                }
            }
        }
        it.fonts.put(it.a, key, f) catch {};
        return f;
    }

    fn show(it: *Interp, s: []const u8) !void {
        const f = it.gs.font orelse return;
        var i: usize = 0;
        while (i < s.len) {
            var code: u32 = s[i];
            var single = true;
            if (f.two_byte and i + 1 < s.len) {
                code = (@as(u32, s[i]) << 8) | s[i + 1];
                i += 2;
                single = false;
            } else i += 1;
            const w0: f64 = f.width(code) * f.wscale;
            const fs = it.gs.fs;
            const th = it.gs.th;
            const trm = mul(.{ fs * th, 0, 0, fs, 0, it.gs.rise }, mul(it.tm, it.gs.ctm));
            var tx = w0 * fs + it.gs.tc;
            if (single and code == 32) tx += it.gs.tw;
            tx *= th;
            const m = mul(it.tm, it.gs.ctm);
            const adv = @abs(tx * m[0]);
            // the glyph's own extent: positive character spacing (Tc) moves the pen past the ink and is a gap after
            // the glyph -- a producer that letter-spaces one heading and never resets Tc leaves every later cell 0.9 pt
            // wider, and two columns 8 pt apart touched (golden_v35/y13). Only the column cut reads it (fragments): the
            // word spaces keep the advance, or a letter-spaced word reads as spaced letters (golden_v36/z10)
            const ink: f64 = if (it.gs.tc > 0) @abs((tx - it.gs.tc * th) * m[0]) else adv;
            const size = @sqrt(trm[2] * trm[2] + trm[3] * trm[3]);
            const upright = m[0] > 0 and @abs(m[1]) < 0.2 * @abs(m[0]);
            var t = f.text(code);
            if (t.len == 3 and t[0] == 0xEF and t[1] == 0xAC and t[2] <= 0x86) t = switch (t[2]) {
                0x80 => "ff",
                0x81 => "fi",
                0x82 => "fl",
                0x83 => "ffi",
                0x84 => "ffl",
                else => "st",
            };
            // a producer may map its space glyph to a TAB (or a line end), and an accent piece to U+0000
            if (t.len == 1 and (t[0] == 9 or t[0] == 10 or t[0] == 13)) t = " ";
            if (t.len == 1 and t[0] == 0) t = "";
            // a spacing form of a diacritic -- MuPDF maps its shadda glyph to U+0020 U+0651 -- is the mark alone
            if (t.len > 2 and t[0] == ' ') {
                if (isMarkCp(firstCp(t[1..]))) t = t[1..];
            }
            if (upright and size > 0.5 and it.marked.items.len > 0) {
                // (inside a marked span every glyph counts for its extent: a conjunct or a vowel sign whose
                //  ToUnicode is empty still occupies its place, and the span's ActualText names it)
                const ms = &it.marked.items[it.marked.items.len - 1];
                const gx: f32 = @floatCast(trm[4] - it.page_left);
                ms.x0 = @min(ms.x0, gx);
                ms.x1 = @max(ms.x1, gx + @as(f32, @floatCast(adv)));
                if (ms.tpl == null) ms.tpl = .{
                    .x = gx,
                    .y = @floatCast(it.page_top - trm[5]),
                    .w = @floatCast(adv),
                    .size = @floatCast(size),
                    .bold = f.bold or it.gs.tr == 2,
                    .mono = f.mono,
                    .italic = f.italic,
                    .t0 = 0,
                    .tn = 0,
                };
            }
            if (upright and t.len > 0 and size > 0.5) {
                const t0: u32 = @intCast(it.text.items.len);
                try it.text.appendSlice(it.a, t);
                try it.glyphs.append(it.a, .{
                    .x = @floatCast(trm[4] - it.page_left),
                    .y = @floatCast(it.page_top - trm[5]),
                    .w = @floatCast(adv),
                    .size = @floatCast(size),
                    .bold = f.bold or it.gs.tr == 2,
                    .mono = f.mono,
                    .italic = f.italic,
                    .t0 = t0,
                    .tn = @intCast(@min(t.len, 65535)),
                    .ink = if (it.gs.tc > 0) @floatCast(ink) else -1,
                });
            }
            it.tm = mul(.{ 1, 0, 0, 1, tx, 0 }, it.tm);
        }
    }

    fn touch(it: *Interp, q: [2]f64) void {
        it.pb = .{ @min(it.pb[0], q[0]), @min(it.pb[1], q[1]), @max(it.pb[2], q[0]), @max(it.pb[3], q[1]) };
    }

    fn flushPath(it: *Interp, keep: bool, fill: bool) !void {
        // a small filled shape is a candidate list bullet (browsers draw list discs as paths, not glyphs)
        // (a stroked square of a few points -- a check box drawn before an item -- is a bullet too, one by one: a form
        //  draws all its boxes with one stroke)
        if (keep and !fill) {
            for (it.squares.items) |q| {
                try it.dots.append(it.a, .{
                    .x0 = @floatCast(q[0] - it.page_left),
                    .x1 = @floatCast(q[2] - it.page_left),
                    .y0 = @floatCast(it.page_top - q[3]),
                    .y1 = @floatCast(it.page_top - q[1]),
                });
            }
        }
        it.squares.clearRetainingCapacity();
        // (a box stroked as three or four straight lines -- GDI draws a check box so -- and a lone short stroke, a dash
        //  bullet, are bullets too)
        if (keep and !fill and it.pb[0] < 1e17) {
            const bw = it.pb[2] - it.pb[0];
            const bh = it.pb[3] - it.pb[1];
            var straight = it.path.items.len >= 1 and it.path.items.len <= 4;
            for (it.path.items) |q| {
                if (@abs(q[2] - q[0]) > 0.5 and @abs(q[3] - q[1]) > 0.5) straight = false;
            }
            const boxed = straight and it.path.items.len >= 3 and bw >= 4 and bh >= 4 and bw <= 10 and bh <= 10 and @abs(bw - bh) <= 1.5;
            const dash = straight and it.path.items.len == 1 and bw >= 3.5 and bw <= 9 and bh <= 0.6;
            if (boxed or dash) {
                const cyb = (it.pb[1] + it.pb[3]) / 2;
                const hh: f64 = if (dash) 1.5 else bh / 2;
                try it.dots.append(it.a, .{
                    .x0 = @floatCast(it.pb[0] - it.page_left),
                    .x1 = @floatCast(it.pb[2] - it.page_left),
                    .y0 = @floatCast(it.page_top - (cyb + hh)),
                    .y1 = @floatCast(it.page_top - (cyb - hh)),
                });
            }
        }
        if ((fill or it.curved) and it.pb[0] < 1e17) {
            const w = it.pb[2] - it.pb[0];
            const h = it.pb[3] - it.pb[1];
            if (w >= 1 and h >= 1 and w <= 9 and h <= 9 and w <= 2.2 * h and h <= 2.2 * w) {
                try it.dots.append(it.a, .{
                    .x0 = @floatCast(it.pb[0] - it.page_left),
                    .x1 = @floatCast(it.pb[2] - it.page_left),
                    .y0 = @floatCast(it.page_top - it.pb[3]),
                    .y1 = @floatCast(it.page_top - it.pb[1]),
                });
            }
        }
        it.pb = .{ 1e18, 1e18, -1e18, -1e18 };
        it.curved = false;
        if (keep and fill and !it.gs.fill_white) {
            for (it.path.items) |r| {
                const w = @abs(r[2] - r[0]);
                const h = @abs(r[3] - r[1]);
                if (w >= 20 and h >= 5 and h <= 80) {
                    try it.fills.append(it.a, .{
                        .x0 = @floatCast(@min(r[0], r[2]) - it.page_left),
                        .x1 = @floatCast(@max(r[0], r[2]) - it.page_left),
                        .y0 = @floatCast(it.page_top - @max(r[1], r[3])),
                        .y1 = @floatCast(it.page_top - @min(r[1], r[3])),
                    });
                }
            }
        }
        if (keep) {
            for (it.path.items) |r| {
                const x0 = @min(r[0], r[2]);
                const x1 = @max(r[0], r[2]);
                const y0 = @min(r[1], r[3]);
                const y1 = @max(r[1], r[3]);
                const w = x1 - x0;
                const h = y1 - y0;
                if ((h <= 2.5 and w > 4) or (w <= 2.5 and h > 4)) {
                    try it.rules.append(it.a, .{
                        .x0 = @floatCast(x0 - it.page_left),
                        .x1 = @floatCast(x1 - it.page_left),
                        .y0 = @floatCast(it.page_top - y1),
                        .y1 = @floatCast(it.page_top - y0),
                    });
                }
            }
        }
        it.path.clearRetainingCapacity();
    }

    fn run(it: *Interp, data: []const u8, res: ?*Dict) anyerror!void {
        if (it.depth > 8) return;
        it.depth += 1;
        defer it.depth -= 1;
        var p = Parser{ .s = data, .i = 0, .a = it.a, .doc = null };
        var ops: std.ArrayList(Obj) = .empty;
        while (true) {
            const o = p.parse() catch |e| {
                if (e == error.Eof) break;
                continue;
            };
            if (o != .op) {
                try ops.append(it.a, o);
                continue;
            }
            const op = o.op;
            const n = ops.items;
            defer ops.clearRetainingCapacity();
            if (eq(op, "BI")) {
                // inline image: skip to EI
                const idp = std.mem.indexOfPos(u8, data, p.i, "ID") orelse break;
                var k = idp + 2;
                while (k + 2 < data.len) : (k += 1) {
                    if (data[k] == 'E' and data[k + 1] == 'I' and isWs(data[k - 1]) and (k + 2 >= data.len or isWs(data[k + 2]))) break;
                }
                p.i = k + 2;
                continue;
            }
            if (eq(op, "BDC") or eq(op, "BMC")) {
                // marked content: a span with an /ActualText says what its glyphs READ as (Chrome writes one round
                // a letter drawn as a base glyph plus an accent glyph its ToUnicode cannot name)
                var actual: ?[]const u8 = null;
                if (eq(op, "BDC") and n.len >= 2 and n[1] == .dict) {
                    if (n[1].dict.get("ActualText")) |v| if (v == .str) {
                        const sv = v.str;
                        // (UTF-16 with its byte-order mark, or PDFDocEncoding -- Latin-1 above 0x9F: a no-break
                        //  space arrives as the byte A0, which copied raw is not UTF-8)
                        const dec = if (sv.len >= 2 and sv[0] == 0xFE and sv[1] == 0xFF) try utf16beToUtf8(it.a, sv[2..]) else try latin1ToUtf8(it.a, sv);
                        // (a soft hyphen marks where a word MAY break: invisible, and a hyphen drawn at a line end is
                        //  a glyph of its own)
                        actual = try std.mem.replaceOwned(u8, it.a, dec, "\u{00AD}", "");
                    };
                }
                try it.marked.append(it.a, .{ .actual = actual, .start = it.glyphs.items.len });
                continue;
            }
            if (eq(op, "EMC")) {
                if (it.marked.pop()) |m| if (m.actual) |act| {
                    const gl = it.glyphs.items;
                    if (gl.len > m.start or m.tpl != null) {
                        // the span's glyphs become ONE glyph over their width, reading as the ActualText
                        var x0: f32 = m.x0;
                        var x1: f32 = m.x1;
                        for (gl[m.start..]) |g| {
                            x0 = @min(x0, g.x);
                            x1 = @max(x1, g.x + g.w);
                        }
                        var first = if (gl.len > m.start) gl[m.start] else m.tpl.?;
                        first.x = x0;
                        first.w = x1 - x0;
                        first.t0 = @intCast(it.text.items.len);
                        first.tn = @intCast(act.len);
                        first.actual = true;
                        try it.text.appendSlice(it.a, act);
                        it.glyphs.shrinkRetainingCapacity(m.start);
                        if (act.len > 0) try it.glyphs.append(it.a, first);
                    }
                };
                continue;
            }
            if (eq(op, "q")) {
                try it.stack.append(it.a, it.gs);
            } else if (eq(op, "Q")) {
                if (it.stack.items.len > 0) it.gs = it.stack.pop().?;
            } else if (eq(op, "cm")) {
                if (n.len >= 6) it.gs.ctm = mul(nums6(n), it.gs.ctm);
            } else if (eq(op, "BT")) {
                it.tm = ident;
                it.tlm = ident;
            } else if (eq(op, "Tf")) {
                if (n.len >= 2) {
                    if (n[0] == .name) it.gs.font = it.fontFor(res, n[0].name);
                    if (n[1] == .num) it.gs.fs = n[1].num;
                }
            } else if (eq(op, "Td")) {
                if (n.len >= 2) it.td(nv(n[0]), nv(n[1]));
            } else if (eq(op, "TD")) {
                if (n.len >= 2) {
                    it.gs.tl = -nv(n[1]);
                    it.td(nv(n[0]), nv(n[1]));
                }
            } else if (eq(op, "Tm")) {
                if (n.len >= 6) {
                    it.tm = nums6(n);
                    it.tlm = it.tm;
                }
            } else if (eq(op, "T*")) {
                it.td(0, -it.gs.tl);
            } else if (eq(op, "Tc")) {
                if (n.len >= 1) it.gs.tc = nv(n[0]);
            } else if (eq(op, "Tw")) {
                if (n.len >= 1) it.gs.tw = nv(n[0]);
            } else if (eq(op, "Tz")) {
                if (n.len >= 1) it.gs.th = nv(n[0]) / 100.0;
            } else if (eq(op, "TL")) {
                if (n.len >= 1) it.gs.tl = nv(n[0]);
            } else if (eq(op, "Tr")) {
                if (n.len >= 1) it.gs.tr = @intFromFloat(@max(0, @min(7, nv(n[0]))));
            } else if (eq(op, "Ts")) {
                if (n.len >= 1) it.gs.rise = nv(n[0]);
            } else if (eq(op, "Tj")) {
                if (n.len >= 1 and n[0] == .str) try it.show(n[0].str);
            } else if (eq(op, "'")) {
                it.td(0, -it.gs.tl);
                if (n.len >= 1 and n[0] == .str) try it.show(n[0].str);
            } else if (eq(op, "\"")) {
                if (n.len >= 3) {
                    it.gs.tw = nv(n[0]);
                    it.gs.tc = nv(n[1]);
                    it.td(0, -it.gs.tl);
                    if (n[2] == .str) try it.show(n[2].str);
                }
            } else if (eq(op, "TJ")) {
                if (n.len >= 1 and n[0] == .arr) {
                    for (n[0].arr) |x| switch (x) {
                        .str => |s| try it.show(s),
                        .num => |v| it.tm = mul(.{ 1, 0, 0, 1, -v / 1000.0 * it.gs.fs * it.gs.th, 0 }, it.tm),
                        else => {},
                    };
                }
            } else if (eq(op, "rg") or eq(op, "g") or eq(op, "k") or eq(op, "sc") or eq(op, "scn")) {
                var white = n.len > 0;
                var nn: usize = 0;
                for (n) |v| {
                    if (v != .num) continue;
                    nn += 1;
                    const c = nv(v);
                    if (eq(op, "k")) {
                        if (c > 0.02) white = false;
                    } else if (c < 0.98) white = false;
                }
                it.gs.fill_white = white and nn > 0;
            } else if (eq(op, "re")) {
                if (n.len >= 4) {
                    const x = nv(n[0]);
                    const y = nv(n[1]);
                    const p0 = apply(it.gs.ctm, x, y);
                    const p1 = apply(it.gs.ctm, x + nv(n[2]), y + nv(n[3]));
                    it.touch(p0);
                    it.touch(p1);
                    // (a rectangle turned by the matrix -- a diamond bullet -- has its other corners elsewhere)
                    it.touch(apply(it.gs.ctm, x + nv(n[2]), y));
                    it.touch(apply(it.gs.ctm, x, y + nv(n[3])));
                    {
                        const sw = @abs(p1[0] - p0[0]);
                        const sh = @abs(p1[1] - p0[1]);
                        if (sw >= 4 and sh >= 4 and sw <= 10 and sh <= 10 and @abs(sw - sh) <= 1.5)
                            try it.squares.append(it.a, .{ @min(p0[0], p1[0]), @min(p0[1], p1[1]), @max(p0[0], p1[0]), @max(p0[1], p1[1]) });
                    }
                    try it.path.append(it.a, .{ p0[0], p0[1], p1[0], p1[1] });
                }
            } else if (eq(op, "m")) {
                if (n.len >= 2) {
                    it.cur = apply(it.gs.ctm, nv(n[0]), nv(n[1]));
                    it.start = it.cur;
                    it.touch(it.cur);
                }
            } else if (eq(op, "l")) {
                if (n.len >= 2) {
                    const q = apply(it.gs.ctm, nv(n[0]), nv(n[1]));
                    try it.path.append(it.a, .{ it.cur[0], it.cur[1], q[0], q[1] });
                    it.cur = q;
                    it.touch(q);
                }
            } else if (eq(op, "c") or eq(op, "v") or eq(op, "y")) {
                it.curved = true;
                var k: usize = 0;
                while (k + 1 < n.len) : (k += 2) {
                    const q = apply(it.gs.ctm, nv(n[k]), nv(n[k + 1]));
                    it.touch(q);
                    it.cur = q;
                }
            } else if (eq(op, "f") or eq(op, "F") or eq(op, "f*") or eq(op, "B") or eq(op, "B*") or eq(op, "b") or eq(op, "b*")) {
                try it.flushPath(true, true);
            } else if (eq(op, "S") or eq(op, "s")) {
                try it.flushPath(true, false);
            } else if (eq(op, "n")) {
                try it.flushPath(false, false);
            } else if (eq(op, "Do")) {
                if (n.len >= 1 and n[0] == .name) try it.doXObject(res, n[0].name);
            }
        }
    }

    fn td(it: *Interp, tx: f64, ty: f64) void {
        it.tlm = mul(.{ 1, 0, 0, 1, tx, ty }, it.tlm);
        it.tm = it.tlm;
    }

    fn doXObject(it: *Interp, res: ?*Dict, name: []const u8) !void {
        const r = res orelse return;
        const xd = it.d.dictOf(r.get("XObject") orelse .nul) orelse return;
        const xo = it.d.resolve(xd.get(name) orelse return);
        if (xo != .stream) return;
        const st = xo.stream;
        const sub = it.d.get(st.dict, "Subtype");
        if (sub == .name and eq(sub.name, "Image")) {
            // (the unit square under the current matrix is where the image lands)
            const c0 = apply(it.gs.ctm, 0, 0);
            const c1 = apply(it.gs.ctm, 1, 0);
            const c2 = apply(it.gs.ctm, 0, 1);
            const c3 = apply(it.gs.ctm, 1, 1);
            const xmin = @min(@min(c0[0], c1[0]), @min(c2[0], c3[0]));
            const xmax = @max(@max(c0[0], c1[0]), @max(c2[0], c3[0]));
            const ymin = @min(@min(c0[1], c1[1]), @min(c2[1], c3[1]));
            const ymax = @max(@max(c0[1], c1[1]), @max(c2[1], c3[1]));
            const wv = numOf(it.d.get(st.dict, "Width")) orelse 0;
            const hv = numOf(it.d.get(st.dict, "Height")) orelse 0;
            const bv = numOf(it.d.get(st.dict, "BitsPerComponent")) orelse 8;
            if (wv >= 1 and hv >= 1) try it.images.append(it.a, .{
                .x0 = @floatCast(xmin - it.page_left),
                .y0 = @floatCast(it.page_top - ymax),
                .x1 = @floatCast(xmax - it.page_left),
                .y1 = @floatCast(it.page_top - ymin),
                .st = st,
                .w = @intFromFloat(wv),
                .h = @intFromFloat(hv),
                .bpc = @intFromFloat(bv),
            });
            return;
        }
        if (sub != .name or !eq(sub.name, "Form")) return;
        const data = it.d.decode(st) catch return;
        const saved = it.gs;
        const saved_tm = it.tm;
        const saved_tlm = it.tlm;
        const mt = it.d.get(st.dict, "Matrix");
        if (mt == .arr and mt.arr.len >= 6) it.gs.ctm = mul(nums6(mt.arr), it.gs.ctm);
        const fres = it.d.dictOf(st.dict.get("Resources") orelse .nul) orelse res;
        try it.run(data, fres);
        it.gs = saved;
        it.tm = saved_tm;
        it.tlm = saved_tlm;
    }
};

fn nv(o: Obj) f64 {
    return switch (o) {
        .num => |v| v,
        else => 0,
    };
}

fn nums6(n: []const Obj) M {
    const b = n.len - 6;
    return .{ nv(n[b]), nv(n[b + 1]), nv(n[b + 2]), nv(n[b + 3]), nv(n[b + 4]), nv(n[b + 5]) };
}

// ============================================================================================================
// Layout
// ============================================================================================================

pub const Kind = enum { paragraph, heading, list_item, code, table, caption, page_header, page_footer };

pub const Block = struct {
    page: u32,
    kind: Kind,
    level: u32 = 0,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    size: f32,
    bold: bool,
    mono: bool,
    text: []const u8,
    italic: bool = false,
    rows: [][][]const u8 = &.{}, // a table's cells, row by row
    lines: u32 = 1,
    runin: bool = false, // a run-in heading cut from the start of a paragraph
};

const Frag = struct {
    page: u32,
    x0: f32,
    x1: f32,
    base: f32,
    y0: f32,
    y1: f32,
    size: f32,
    bold: bool,
    mono: bool,
    text: []const u8,
    table: i32 = -1, // >= 0: this unit is a whole table
    bullet: bool = false, // a vector bullet sits just left of it
    italic: bool = false,
    lead_bold: usize = 0, // bytes of a bold lead-in that opens a line of regular text (a run-in heading), 0 if none
};

/// An OCR line handed to the reader for a page that has NO text layer (O4): its box in the pixels of the page's
/// largest image (y down -- the image stzPdf.PageImageFile saves and :ocr reads) and its text in logical order.
/// `tight` is true for word-tight boxes (the platform's word rectangles) and false for a text detector's boxes,
/// which it grew by its unclip (PP-OCR): the size is estimated differently for each.
/// `stroke` is the median width of the line's ink strokes in pixels (0 unknown): a line whose strokes are clearly
/// wider than the page's is set in bold.
/// mid0/mid1: the median of its words' tops and of their bottoms, in the same pixels (0 and 0 when not given)
pub const OcrLine = struct { page: u32, x0: f32, y0: f32, x1: f32, y1: f32, text: []const u8, tight: bool = false, stroke: f32 = 0, mid0: f32 = 0, mid1: f32 = 0 };

/// A mark recovered from a scanned page's pixels (O4), in the same image pixels as the OCR lines: a rule ('r'), a
/// dot ('d'), a fill ('f') or a panel ('p', a shading taller than a table row) -- what a born-digital page draws as vector paths and the reader takes from them.
pub const OcrMark = struct { page: u32, kind: u8, x0: f32, y0: f32, x1: f32, y1: f32 };

// a line is bold when its strokes are this much wider than the page's median line's (the stroke width measured to
// a fraction of a pixel; measured on z09 and y11: bold lines 1.39-5.3 x the median, regular ones under 1.14 at their
// 80th percentile)
const OCR_BOLD_RATIO: f32 = 1.3;

/// The image an OCR page was read from: its largest one, as stzPdf.PageImageFile saves it.
fn ocrImage(pg: Page) ?ImageRef {
    if (pg.images.len == 0) return null;
    var best = pg.images[0];
    for (pg.images) |im| {
        if (@as(u64, im.w) * im.h > @as(u64, best.w) * best.h) best = im;
    }
    if (best.w == 0 or best.h == 0) return null;
    return best;
}

/// A scanned page in PRINTED points. Every rule of the reader is written in points of the printed sheet, but a scan
/// app sizes its page to its image (one point a pixel), so a 9-pt cell reads as 19 units and a 1.4-pt rule as 3 --
/// past the reader's own sizes for a heading and a rule. A page 400-900 wide is a sheet already; otherwise the
/// paper is told by its proportions, A4 (1.414) or Letter (1.294), the rule `stzPdf.ImagePixelsPerPoint` uses.
fn ocrPrinted(a: Allocator, pg: Page) !Page {
    const w = pg.width;
    const h = pg.height;
    if (w <= 0 or h <= 0 or (w >= 400 and w <= 900)) return pg;
    const r = @max(w, h) / @min(w, h);
    const k: f32 = if (@abs(r - 1.414) <= 0.04) 595.3 / @min(w, h) else if (@abs(r - 1.294) <= 0.04) 612 / @min(w, h) else return pg;
    const scaled = struct {
        fn of(al: Allocator, rs: []const Rule, f: f32) ![]Rule {
            const o = try al.alloc(Rule, rs.len);
            for (rs, o) |q, *d| d.* = .{ .x0 = q.x0 * f, .y0 = q.y0 * f, .x1 = q.x1 * f, .y1 = q.y1 * f };
            return o;
        }
    }.of;
    var out = pg;
    out.width = w * k;
    out.height = h * k;
    out.rules = try scaled(a, pg.rules, k);
    out.dots = try scaled(a, pg.dots, k);
    out.fills = try scaled(a, pg.fills, k);
    out.panels = try scaled(a, pg.panels, k);
    const ims = try a.alloc(ImageRef, pg.images.len);
    for (pg.images, ims) |q, *d| {
        d.* = q;
        d.x0 = q.x0 * k;
        d.y0 = q.y0 * k;
        d.x1 = q.x1 * k;
        d.y1 = q.y1 * k;
    }
    out.images = ims;
    return out;
}

/// A scanned page with the rules, dots and fills recovered from its pixels added, in page space.
fn withOcrMarks(a: Allocator, pg: Page, page_no: u32, marks: []const OcrMark) !Page {
    const im = ocrImage(pg) orelse return pg;
    const sx = (im.x1 - im.x0) / @as(f32, @floatFromInt(im.w));
    const sy = (im.y1 - im.y0) / @as(f32, @floatFromInt(im.h));
    var rules: std.ArrayList(Rule) = .empty;
    var dots: std.ArrayList(Rule) = .empty;
    var fills: std.ArrayList(Rule) = .empty;
    var panels: std.ArrayList(Rule) = .empty;
    try rules.appendSlice(a, pg.rules);
    try dots.appendSlice(a, pg.dots);
    try fills.appendSlice(a, pg.fills);
    for (marks) |m| {
        if (m.page != page_no) continue;
        const r = Rule{ .x0 = im.x0 + m.x0 * sx, .x1 = im.x0 + m.x1 * sx, .y0 = im.y0 + m.y0 * sy, .y1 = im.y0 + m.y1 * sy };
        switch (m.kind) {
            // (a rule is a line: its centre line, since a page sized in pixels makes a 1.4-pt rule 3 units thick and
            //  the readers' rules are at most 2.5)
            'r' => try rules.append(a, if (r.x1 - r.x0 >= r.y1 - r.y0)
                .{ .x0 = r.x0, .x1 = r.x1, .y0 = (r.y0 + r.y1) / 2, .y1 = (r.y0 + r.y1) / 2 }
            else
                .{ .x0 = (r.x0 + r.x1) / 2, .x1 = (r.x0 + r.x1) / 2, .y0 = r.y0, .y1 = r.y1 }),
            'd' => try dots.append(a, r),
            'p' => try panels.append(a, r),
            else => try fills.append(a, r),
        }
    }
    var out = pg;
    out.rules = rules.items;
    out.dots = dots.items;
    out.fills = fills.items;
    out.panels = panels.items;
    return out;
}

// An OCR box is not a glyph run: it carries no font size, and the detector grows it by area x 1.6 / perimeter on
// every side, so a short table cell comes out relatively TALLER than a long line of smaller text. Two estimates,
// fitted on golden_v36/z09 page 1 (the scan fixture against its born-digital twin, 25 lines of 8.5-20 pt):
//   - the box height x 0.78                                  (right for long lines, high for short cells)
//   - 2.0 x the width per character of the box with the detector's margin taken off (right for cells, a little
//     low for long lines)
// The smaller of the two keeps cells near the body size and titles the largest -- what the reader's rules compare.
const OCR_SIZE_PER_HEIGHT: f32 = 0.78;
const OCR_SIZE_PER_CORE_CHAR: f32 = 2.0;
const OCR_UNCLIP: f32 = 1.6;
// A word-tight box (the platform's word rectangles) runs from the tops of the letters to the bottom of the lowest
// one: down to the descenders when the line has one, only to the baseline when it has none. Calibrated on the same
// twin (24 lines): size = 1.04 x height with a descender, 1.28 x height without (ratios 1.02-1.04 and 1.23-1.34).
const OCR_SIZE_PER_TIGHT_DESC: f32 = 1.04;
const OCR_SIZE_PER_TIGHT_NODESC: f32 = 1.28;
// An ARABIC line's word-tight box grows with its length: it runs from the highest mark above any word to the deepest
// tail below any other, and the more words, the surer both extremes (golden_v35/y11: 11.5-pt text read 13.4-14.0 on a
// 17-20 word line, 10.9 on a 7-word one), while "any Arabic letter descends" sizes a word with no tail 20% small. The
// span from the median of its words' tops to the median of their bottoms does not grow with length: 1.17 x that span
// read the same page's 11.5-pt lines 11.0-12.2 at every length (spread 0.060 of the size against the box's 0.088).
const OCR_SIZE_PER_MEDIAN_ARABIC: f32 = 1.17;

// a letter that goes below the baseline: Latin g j p q y, the cedilla, the comma and semicolon, brackets; Cyrillic
// р у ф д ц щ; most Arabic letters (an Arabic line always has one)
// a line most of whose letters are Arabic
fn isArabicText(t: []const u8) bool {
    var view = std.unicode.Utf8View.init(t) catch return false;
    var it = view.iterator();
    var ar: usize = 0;
    var other: usize = 0;
    while (it.nextCodepoint()) |cp| {
        if ((cp >= 0x0620 and cp <= 0x064A) or (cp >= 0x066E and cp <= 0x06D3) or (cp >= 0xFB50 and cp <= 0xFEFC)) {
            ar += 1;
        } else if ((cp >= 'A' and cp <= 'Z') or (cp >= 'a' and cp <= 'z') or (cp >= '0' and cp <= '9') or (cp >= 0x00C0 and cp <= 0x04FF)) other += 1;
    }
    return ar > other;
}

fn hasDescender(t: []const u8) bool {
    var view = std.unicode.Utf8View.init(t) catch return true;
    var it = view.iterator();
    while (it.nextCodepoint()) |cp| {
        switch (cp) {
            'g', 'j', 'p', 'q', 'y', 'Q', ',', ';', '(', ')', '[', ']', '{', '}', '@', 0xE7, 0x0440, 0x0443, 0x0444, 0x0434, 0x0446, 0x0449 => return true,
            else => if (cp >= 0x0600 and cp <= 0x06FF) return true,
        }
    }
    return false;
}

fn ocrSize(w: f32, h: f32, nchars: usize) f32 {
    const by_h = OCR_SIZE_PER_HEIGHT * h;
    if (nchars == 0 or w <= 0 or h <= 0) return by_h;
    // the core box: W = w0 + 2d, H = h0 + 2d, d = unclip * w0 * h0 / (2 (w0 + h0)), solved for h0 by bisection
    var lo: f32 = 0.01;
    var hi: f32 = h;
    for (0..60) |_| {
        const h0 = (lo + hi) / 2;
        const d = (h - h0) / 2;
        const w0 = w - 2 * d;
        if (OCR_UNCLIP * w0 * h0 / (2 * (w0 + h0)) - d > 0) hi = h0 else lo = h0;
    }
    const w0 = w - (h - lo);
    const by_w = OCR_SIZE_PER_CORE_CHAR * w0 / @as(f32, @floatFromInt(nchars));
    if (by_w <= 0) return by_h;
    return @min(by_h, by_w);
}

/// A list marker an OCR engine glued to its word ("2)Подключите", "a)шлюз", "1.Назначение") given back its space,
/// so the reader's marker rules (a marker, then a space) see it: one or two digits, or one lower-case letter, then
/// ")" -- or digits then "." -- directly followed by a letter.
fn ocrMarkerSpace(a: Allocator, t: []const u8) ![]const u8 {
    var view = std.unicode.Utf8View.init(t) catch return t;
    var it = view.iterator();
    var nd: usize = 0;
    var nl: usize = 0;
    var cut: usize = 0;
    while (it.nextCodepointSlice()) |sl| {
        const cp = std.unicode.utf8Decode(sl) catch return t;
        if (cp >= '0' and cp <= '9' and nl == 0) {
            nd += 1;
            if (nd > 2) return t;
            continue;
        }
        if (nd == 0 and nl == 0 and isLowerLetter(cp)) {
            nl = 1;
            continue;
        }
        if ((cp == ')' and (nd > 0 or nl > 0)) or (cp == '.' and nd > 0 and nl == 0)) {
            cut = it.i;
            break;
        }
        return t;
    }
    if (cut == 0 or cut >= t.len) return t;
    const nxt_len = std.unicode.utf8ByteSequenceLength(t[cut]) catch return t;
    if (cut + nxt_len > t.len) return t;
    const nxt = std.unicode.utf8Decode(t[cut .. cut + nxt_len]) catch return t;
    if (!(isLowerLetter(nxt) or isUpperLetter(nxt))) return t;
    return std.mem.concat(a, u8, &.{ t[0..cut], " ", t[cut..] });
}

fn isLowerLetter(cp: u21) bool {
    return (cp >= 'a' and cp <= 'z') or (cp >= 0x0430 and cp <= 0x045F) or (cp >= 0x03B1 and cp <= 0x03C9);
}
fn isUpperLetter(cp: u21) bool {
    return (cp >= 'A' and cp <= 'Z') or (cp >= 0x0400 and cp <= 0x042F) or (cp >= 0x0391 and cp <= 0x03A9) or (cp >= 0xC0 and cp <= 0xDE);
}

// A character's advance in a proportional face, in em (Helvetica's metrics; other letters 0.55): the yardstick a
// line's width is held against to tell a proportional face from a monospaced one.
fn propAdvance(cp: u21) f32 {
    return switch (cp) {
        ' ', '.', ',', ':', ';', '!', '\'', '|', 'i', 'j', 'l', 'I', '[', ']', '(', ')', '/', 'f', 't' => 0.28,
        'r', '-' => 0.33,
        'm', 'M', 'W' => 0.83,
        'w' => 0.72,
        '=', '+', '<', '>', '~' => 0.58,
        '0'...'9', '#', '$', '_', '?' => 0.56,
        'A'...'H', 'J'...'L', 'N'...'V', 'X'...'Z' => 0.67,
        else => 0.55,
    };
}

/// The OCR lines of one page as reader fragments, placed in page space through the page's largest image. A
/// fragment keeps the born-digital geometry: its baseline is 0.8 of its size below its top and 0.25 above its
/// bottom, centred on the OCR box.
fn ocrFragments(a: Allocator, pg: Page, page_no: u32, ocr: []const OcrLine, out: *std.ArrayList(Frag)) !void {
    const best = ocrImage(pg) orelse return;
    const sx = (best.x1 - best.x0) / @as(f32, @floatFromInt(best.w));
    const sy = (best.y1 - best.y0) / @as(f32, @floatFromInt(best.h));
    // the page's median stroke: the bar a bold line clears
    var ratios: std.ArrayList(f32) = .empty;
    for (ocr) |l| {
        if (l.page != page_no or l.stroke <= 0) continue;
        try ratios.append(a, l.stroke);
    }
    var med: f32 = 0;
    if (ratios.items.len > 0) {
        std.sort.pdq(f32, ratios.items, {}, std.sort.asc(f32));
        med = ratios.items[ratios.items.len / 2];
    }
    const first = out.items.len;
    var tights: std.ArrayList(bool) = .empty;
    var widths: std.ArrayList([3]f32) = .empty; // per fragment: core width, characters, proportional ems
    for (ocr) |l| {
        if (l.page != page_no) continue;
        const t = try ocrMarkerSpace(a, trimSpace(l.text));
        if (t.len == 0) continue;
        const x0 = best.x0 + l.x0 * sx;
        const x1 = best.x0 + l.x1 * sx;
        const by0 = best.y0 + l.y0 * sy;
        const by1 = best.y0 + l.y1 * sy;
        const n = std.unicode.utf8CountCodepoints(t) catch t.len;
        // a lone letter standing on a dot the pixels show is that bullet, read as a letter ("e", "o" -- an enlarged
        // read makes a bullet big enough to be one): the dot already gives the reader its marker
        if (n == 1) {
            var on_dot = false;
            for (pg.dots) |dt| {
                const cx = (dt.x0 + dt.x1) / 2;
                const cy = (dt.y0 + dt.y1) / 2;
                if (cx >= x0 - 1 and cx <= x1 + 1 and cy >= by0 - 1 and cy <= by1 + 1) {
                    on_dot = true;
                    break;
                }
            }
            if (on_dot) continue;
        }
        const size = if (l.tight and l.mid1 > l.mid0 and isArabicText(t))
            OCR_SIZE_PER_MEDIAN_ARABIC * (l.mid1 - l.mid0) * sy
        else if (l.tight) (if (hasDescender(t)) OCR_SIZE_PER_TIGHT_DESC else OCR_SIZE_PER_TIGHT_NODESC) * (by1 - by0) else ocrSize(x1 - x0, by1 - by0, n);
        const base = (by0 + by1) / 2 + 0.275 * size;
        try out.append(a, .{
            .page = page_no,
            .x0 = x0,
            .x1 = x1,
            .base = base,
            .y0 = base - 0.8 * size,
            .y1 = base + 0.25 * size,
            .size = size,
            .bold = med > 0 and l.stroke > OCR_BOLD_RATIO * med,
            .mono = false,
            .text = try a.dupe(u8, t),
        });
        try tights.append(a, l.tight);
        // the width of the line's letters: a detector's box with its growth taken off
        var cw = x1 - x0;
        if (!l.tight) {
            const hh = by1 - by0;
            var lo: f32 = 0.01;
            var hi: f32 = hh;
            for (0..60) |_| {
                const h0 = (lo + hi) / 2;
                const d = (hh - h0) / 2;
                const w0 = cw - 2 * d;
                if (OCR_UNCLIP * w0 * h0 / (2 * (w0 + h0)) - d > 0) hi = h0 else lo = h0;
            }
            cw -= hh - lo;
        }
        var ems: f32 = 0;
        var view = std.unicode.Utf8View.init(t) catch unreachable;
        var it = view.iterator();
        while (it.nextCodepoint()) |cp| ems += propAdvance(cp);
        try widths.append(a, .{ cw, @floatFromInt(n), ems });
    }
    // MONOSPACE: OCR does not say a face is monospaced, but a block of lines shows it -- in a monospaced face a line's
    // width follows its number of characters, in a proportional one the sum of their advances. The lines that sit in
    // one shading (a code block's) are held against both: monospaced when width per character varies less across
    // them than width per proportional em -- clearly less, under 0.6 of it (the size cancels between lines of one
    // block). A block is three lines or more on two baselines or more; a lone line is never called monospaced (its
    // size is too loose an estimate to tell 0.6 em a character from its advances).
    const shadings = try std.mem.concat(a, Rule, &.{ pg.fills, pg.panels });
    for (shadings) |fl| {
        var ids: std.ArrayList(usize) = .empty;
        for (out.items[first..], 0..) |f, fi| {
            const cx = (f.x0 + f.x1) / 2;
            const cy = (f.y0 + f.y1) / 2;
            if (cx >= fl.x0 and cx <= fl.x1 and cy >= fl.y0 and cy <= fl.y1 and widths.items[fi][1] >= 4) try ids.append(a, fi);
        }
        if (ids.items.len < 3) continue;
        // a block of code has lines on more than one baseline: a title band, a table's header row or its cells sit
        // on one (measured: golden_v36/z09's title band read as code until this)
        var lines_n: usize = 1;
        {
            const b0 = out.items[first + ids.items[0]].base;
            for (ids.items[1..]) |fi| {
                if (@abs(out.items[first + fi].base - b0) > 0.5 * out.items[first + fi].size) {
                    lines_n = 2;
                    break;
                }
            }
        }
        if (lines_n < 2) continue;
        var mono = false;
        {
            var m1: f32 = 0;
            var m2: f32 = 0;
            for (ids.items) |fi| {
                m1 += widths.items[fi][0] / widths.items[fi][1];
                m2 += widths.items[fi][0] / widths.items[fi][2];
            }
            const k: f32 = @floatFromInt(ids.items.len);
            m1 /= k;
            m2 /= k;
            var v1: f32 = 0;
            var v2: f32 = 0;
            for (ids.items) |fi| {
                const d1 = widths.items[fi][0] / widths.items[fi][1] / m1 - 1;
                const d2 = widths.items[fi][0] / widths.items[fi][2] / m2 - 1;
                v1 += d1 * d1;
                v2 += d2 * d2;
            }
            mono = v1 < 0.6 * v2;
        }
        if (mono) {
            for (ids.items) |fi| out.items[first + fi].mono = true;
        }
    }
    // a monospaced line read in pieces (a statement and its comment, set apart by spaces) is one line of code: the
    // pieces on one baseline are joined, the gap given back as the spaces one character wide each that make it
    {
        var i: usize = first;
        while (i < out.items.len) : (i += 1) {
            const l = &out.items[i];
            if (!l.mono or l.text.len == 0) continue;
            var j: usize = first;
            while (j < out.items.len) : (j += 1) {
                if (j == i) continue;
                const r = &out.items[j];
                if (!r.mono or r.text.len == 0 or r.x0 <= l.x1) continue;
                if (@abs(r.base - l.base) > 0.3 * l.size) continue;
                const nl = std.unicode.utf8CountCodepoints(l.text) catch l.text.len;
                const cw = (l.x1 - l.x0) / @as(f32, @floatFromInt(@max(nl, 1)));
                const gap: usize = @intFromFloat(@max(1, @round((r.x0 - l.x1) / @max(cw, 0.1))));
                const sp = try a.alloc(u8, @min(gap, 60));
                @memset(sp, ' ');
                l.text = try std.mem.concat(a, u8, &.{ l.text, sp, r.text });
                l.x1 = r.x1;
                r.text = "";
            }
        }
        var k: usize = first;
        while (k < out.items.len) {
            if (out.items[k].text.len == 0) {
                _ = out.orderedRemove(k);
                _ = tights.orderedRemove(k - first);
                _ = widths.orderedRemove(k - first);
            } else k += 1;
        }
    }
    // STZ_PDF_OCR_TRACE=1 prints each OCR fragment: size, stroke ratio against the page's median, bold, mono, text
    if (std.process.hasNonEmptyEnvVarConstant("STZ_PDF_OCR_TRACE")) {
        for (out.items[first..], 0..) |f, fi| {
            // adv: the line's letters' width over its size times the sum of its characters' proportional advances
            // (about 1 in a proportional face, about 1.3 in a monospaced one)
            const adv = if (fi < widths.items.len and widths.items[fi][2] > 0) widths.items[fi][0] / (f.size * widths.items[fi][2]) else 0;
            std.debug.print("[ocr frag] size {d:.1} bold {} mono {} width {d:.0} adv {d:.2} | {s}\n", .{ f.size, f.bold, f.mono, f.x1 - f.x0, adv, f.text });
        }
        std.debug.print("[ocr frag] page median stroke {d:.3}\n", .{med});
    }
    // a detector's box can swallow the bullet that opens its line: the line then starts after the dot, so the
    // reader's own bullet rule (a dot just left of a line, on its middle) sees it. A word-tight box starts at its
    // first letter, so never: on a blurred page that letter is itself a dot-like blob, and the rule made headings
    // into list items ("Ligne 12 ...", "Direction ..." on golden_v36/z09 blurred)
    for (out.items[first..], 0..) |*f, fi| {
        if (tights.items[fi]) continue;
        for (pg.dots) |dt| {
            const cy = (dt.y0 + dt.y1) / 2;
            if (cy < f.y0 or cy > f.y1) continue;
            if (dt.x0 >= f.x0 - 1 and dt.x1 <= f.x0 + 2.5 * f.size) {
                f.x0 = dt.x1 + 0.3 * f.size;
                break;
            }
        }
    }
    try ocrListNumbers(a, out.items[first..]);
}

// "2.1 " or "3.4.2 " opening a line: a section's number of two levels or more
fn sectionNumber(t: []const u8) bool {
    var i: usize = 0;
    var levels: usize = 0;
    while (true) {
        const d0 = i;
        while (i < t.len and t[i] >= '0' and t[i] <= '9' and i - d0 < 3) : (i += 1) {}
        if (i == d0) return false;
        levels += 1;
        if (i < t.len and t[i] == '.' and i + 1 < t.len and t[i + 1] >= '0' and t[i + 1] <= '9') {
            i += 1;
            continue;
        }
        break;
    }
    if (i < t.len and t[i] == '.') i += 1;
    return levels >= 2 and i < t.len and t[i] == ' ';
}

// "2)" or "12." opening a line, then a space: its number and its sign
fn numberMarker(t: []const u8) ?struct { n: u32, sign: u8, len: usize } {
    var i: usize = 0;
    while (i < t.len and i < 3 and t[i] >= '0' and t[i] <= '9') : (i += 1) {}
    if (i == 0 or i + 1 >= t.len or (t[i] != ')' and t[i] != '.') or t[i + 1] != ' ') return null;
    return .{ .n = std.fmt.parseInt(u32, t[0..i], 10) catch return null, .sign = t[i], .len = i + 1 };
}

// A numbered list whose markers the recogniser read in part: golden_v33/u06's "1) Закрепите ..." came back without
// its "1)" and "3) Подключите ..." as "3 Подключите ..." while "2) Подключите ..." read whole. The numbering says what
// is missing: under item n, within six lines (an item wraps), the first line at the item's left edge that opens with
// the number n + 1 and no sign is item n + 1, given item n's sign; between item n and item n + 2, the one line at
// their edge with no marker is item n + 1 (the JPEG twin lost the "3" whole); and right above item 2, a line at its
// edge, of its size, regular like it and with no marker of its own, is item 1. The marker is given back to the text,
// and the reader's list rules do the rest.
fn ocrListNumbers(a: Allocator, frags: []Frag) !void {
    var changed = true;
    var rounds: usize = 0;
    while (changed and rounds < 50) : (rounds += 1) {
        changed = false;
        for (frags) |f| {
            const mk = numberMarker(f.text) orelse continue;
            if (f.bold) continue;
            // the next line down at the item's edge that opens with a digit
            var below: ?usize = null;
            var above: ?usize = null;
            for (frags, 0..) |g, gi| {
                if (@abs(g.x0 - f.x0) > 0.5 * f.size or g.page != f.page) continue;
                if (g.base > f.base + 0.5 * f.size and g.base - f.base <= 6 * f.size and g.text.len > 0 and g.text[0] >= '0' and g.text[0] <= '9') {
                    if (below == null or g.base < frags[below.?].base) below = gi;
                }
                if (g.base < f.base - 0.5 * f.size and f.base - g.base <= 1.8 * f.size) {
                    if (above == null or g.base > frags[above.?].base) above = gi;
                }
            }
            if (below) |bi| {
                const g = &frags[bi];
                var d: usize = 0;
                while (d < g.text.len and d < 3 and g.text[d] >= '0' and g.text[d] <= '9') : (d += 1) {}
                if (d > 0 and d < g.text.len and g.text[d] == ' ' and numberMarker(g.text) == null and
                    (std.fmt.parseInt(u32, g.text[0..d], 10) catch 0) == mk.n + 1)
                {
                    g.text = try std.mem.concat(a, u8, &.{ g.text[0..d], &.{mk.sign}, g.text[d..] });
                    changed = true;
                }
            }
            // item n + 2 further down, with one unmarked line at the edge between
            for (frags) |h| {
                const hm = numberMarker(h.text) orelse continue;
                if (hm.n != mk.n + 2 or hm.sign != mk.sign or h.page != f.page or @abs(h.x0 - f.x0) > 0.5 * f.size) continue;
                if (h.base <= f.base or h.base - f.base > 8 * f.size) continue;
                var only: ?usize = null;
                var n_between: usize = 0;
                for (frags, 0..) |g, gi| {
                    if (g.page != f.page or @abs(g.x0 - f.x0) > 0.5 * f.size) continue;
                    if (g.base > f.base + 0.5 * f.size and g.base < h.base - 0.5 * f.size) {
                        n_between += 1;
                        only = gi;
                    }
                }
                if (n_between == 1) {
                    const g = &frags[only.?];
                    if (!g.bold and @abs(g.size - f.size) <= 0.1 * f.size and startsListMarker(g.text) == 0 and numberMarker(g.text) == null) {
                        const num = try std.fmt.allocPrint(a, "{d}", .{mk.n + 1});
                        g.text = try std.mem.concat(a, u8, &.{ num, &.{mk.sign}, " ", g.text });
                        changed = true;
                    }
                }
                break;
            }
            if (mk.n == 2) {
                if (above) |ai| {
                    const g = &frags[ai];
                    if (!g.bold and @abs(g.size - f.size) <= 0.1 * f.size and startsListMarker(g.text) == 0 and numberMarker(g.text) == null) {
                        g.text = try std.mem.concat(a, u8, &.{ "1", &.{mk.sign}, " ", g.text });
                        changed = true;
                    }
                }
            }
        }
    }
}

fn isRtlCp(cp: u21) bool {
    if (isArabicDigit(cp)) return false;
    return (cp >= 0x0590 and cp <= 0x08FF) or (cp >= 0xFB1D and cp <= 0xFDFF) or (cp >= 0xFE70 and cp <= 0xFEFF);
}
// Arabic-Indic and Extended (Persian) digits and their separators: a number run, read left to right
fn isArabicDigit(cp: u21) bool {
    return (cp >= 0x0660 and cp <= 0x066C) or (cp >= 0x06F0 and cp <= 0x06F9);
}
fn isDigitCp(cp: u21) bool {
    return (cp >= '0' and cp <= '9') or isArabicDigit(cp);
}
// A combining mark drawn over or under a letter (Arabic harakat and hamza, Hebrew points, Latin accents)
fn isMarkCp(cp: u21) bool {
    // Indic combining signs (Devanagari to Malayalam, one 128-codepoint block each): candrabindu, anusvara and
    // visarga, nukta, the vowel signs and virama, the stress and length marks -- not the pre-base vowel signs a
    // font draws BEFORE their consonant (i, and e/ai outside Devanagari), which would attach to the wrong letter
    if (cp >= 0x0900 and cp <= 0x0D7F) {
        const off = (cp - 0x0900) % 0x80;
        const block = (cp - 0x0900) / 0x80;
        if (off == 0x3F) return false;
        if (block > 0 and off >= 0x46 and off <= 0x48) return false;
        return off <= 0x03 or (off >= 0x3A and off <= 0x4F and off != 0x3D) or (off >= 0x51 and off <= 0x57) or off == 0x62 or off == 0x63;
    }
    // Thai vowel and tone marks set above or below the consonant
    if (cp == 0x0E31 or (cp >= 0x0E34 and cp <= 0x0E3A) or (cp >= 0x0E47 and cp <= 0x0E4E)) return true;
    return (cp >= 0x0300 and cp <= 0x036F) or (cp >= 0x0591 and cp <= 0x05BD) or cp == 0x05BF or cp == 0x05C1 or cp == 0x05C2 or
        cp == 0x05C4 or cp == 0x05C5 or cp == 0x05C7 or (cp >= 0x0610 and cp <= 0x061A) or (cp >= 0x064B and cp <= 0x065F) or
        cp == 0x0670 or (cp >= 0x06D6 and cp <= 0x06DC) or (cp >= 0x06DF and cp <= 0x06E4) or cp == 0x06E7 or cp == 0x06E8 or
        (cp >= 0x06EA and cp <= 0x06ED);
}
fn isLtrCp(cp: u21) bool {
    return (cp >= 'A' and cp <= 'Z') or (cp >= 'a' and cp <= 'z') or (cp >= 0xC0 and cp <= 0x24F) or (cp >= 0x370 and cp <= 0x52F);
}
// A script written without spaces between words: Chinese, Japanese (kana and kanji), Thai, Lao, Khmer, Myanmar,
// and the full-width forms and CJK punctuation that go with them
fn isNoSpaceCp(cp: u21) bool {
    return (cp >= 0x0E00 and cp <= 0x0EFF) or (cp >= 0x1000 and cp <= 0x109F) or (cp >= 0x1780 and cp <= 0x17FF) or
        (cp >= 0x3000 and cp <= 0x30FF) or (cp >= 0x3400 and cp <= 0x9FFF) or (cp >= 0xF900 and cp <= 0xFAFF) or
        (cp >= 0xFF00 and cp <= 0xFFEF);
}
fn lastCp(s: []const u8) u21 {
    if (s.len == 0) return 0;
    var i: usize = s.len - 1;
    while (i > 0 and (s[i] & 0xC0) == 0x80) i -= 1;
    return firstCp(s[i..]);
}
fn firstCp(s: []const u8) u21 {
    if (s.len == 0) return 0;
    const n = std.unicode.utf8ByteSequenceLength(s[0]) catch return s[0];
    if (n > s.len) return s[0];
    return std.unicode.utf8Decode(s[0..n]) catch s[0];
}

// Arabic presentation forms (what a font's reverse cmap often yields) back to the logical letters, and, in text
// that is clearly Arabic, the two letters a font shares with Persian and Urdu (yeh, heh) back to their Arabic code.
const PForm = struct { start: u21, n: u21, base: u21 };
const pforms_b = [_]PForm{
    .{ .start = 0xFE80, .n = 1, .base = 0x0621 }, .{ .start = 0xFE81, .n = 2, .base = 0x0622 }, .{ .start = 0xFE83, .n = 2, .base = 0x0623 },
    .{ .start = 0xFE85, .n = 2, .base = 0x0624 }, .{ .start = 0xFE87, .n = 2, .base = 0x0625 }, .{ .start = 0xFE89, .n = 4, .base = 0x0626 },
    .{ .start = 0xFE8D, .n = 2, .base = 0x0627 }, .{ .start = 0xFE8F, .n = 4, .base = 0x0628 }, .{ .start = 0xFE93, .n = 2, .base = 0x0629 },
    .{ .start = 0xFE95, .n = 4, .base = 0x062A }, .{ .start = 0xFE99, .n = 4, .base = 0x062B }, .{ .start = 0xFE9D, .n = 4, .base = 0x062C },
    .{ .start = 0xFEA1, .n = 4, .base = 0x062D }, .{ .start = 0xFEA5, .n = 4, .base = 0x062E }, .{ .start = 0xFEA9, .n = 2, .base = 0x062F },
    .{ .start = 0xFEAB, .n = 2, .base = 0x0630 }, .{ .start = 0xFEAD, .n = 2, .base = 0x0631 }, .{ .start = 0xFEAF, .n = 2, .base = 0x0632 },
    .{ .start = 0xFEB1, .n = 4, .base = 0x0633 }, .{ .start = 0xFEB5, .n = 4, .base = 0x0634 }, .{ .start = 0xFEB9, .n = 4, .base = 0x0635 },
    .{ .start = 0xFEBD, .n = 4, .base = 0x0636 }, .{ .start = 0xFEC1, .n = 4, .base = 0x0637 }, .{ .start = 0xFEC5, .n = 4, .base = 0x0638 },
    .{ .start = 0xFEC9, .n = 4, .base = 0x0639 }, .{ .start = 0xFECD, .n = 4, .base = 0x063A }, .{ .start = 0xFED1, .n = 4, .base = 0x0641 },
    .{ .start = 0xFED5, .n = 4, .base = 0x0642 }, .{ .start = 0xFED9, .n = 4, .base = 0x0643 }, .{ .start = 0xFEDD, .n = 4, .base = 0x0644 },
    .{ .start = 0xFEE1, .n = 4, .base = 0x0645 }, .{ .start = 0xFEE5, .n = 4, .base = 0x0646 }, .{ .start = 0xFEE9, .n = 4, .base = 0x0647 },
    .{ .start = 0xFEED, .n = 2, .base = 0x0648 }, .{ .start = 0xFEEF, .n = 2, .base = 0x0649 }, .{ .start = 0xFEF1, .n = 4, .base = 0x064A },
    .{ .start = 0xFB56, .n = 4, .base = 0x067E }, .{ .start = 0xFB7A, .n = 4, .base = 0x0686 }, .{ .start = 0xFB8A, .n = 2, .base = 0x0698 },
    .{ .start = 0xFB8E, .n = 4, .base = 0x06A9 }, .{ .start = 0xFB92, .n = 4, .base = 0x06AF }, .{ .start = 0xFBAA, .n = 4, .base = 0x06BE },
    .{ .start = 0xFBFC, .n = 4, .base = 0x06CC },
};

// Arabic presentation forms A and B (U+FB50-U+FDFF, U+FE70-U+FEFF) to their letters: the Unicode NFKC
// compatibility mapping, generated from the Unicode database (Python unicodedata 15.1.0).
const PMap = struct { cp: u21, to: []const u8 };
const pforms_nfkc = [_]PMap{
    .{ .cp = 0xFB50, .to = "\u{671}" },
    .{ .cp = 0xFB51, .to = "\u{671}" },
    .{ .cp = 0xFB52, .to = "\u{67B}" },
    .{ .cp = 0xFB53, .to = "\u{67B}" },
    .{ .cp = 0xFB54, .to = "\u{67B}" },
    .{ .cp = 0xFB55, .to = "\u{67B}" },
    .{ .cp = 0xFB56, .to = "\u{67E}" },
    .{ .cp = 0xFB57, .to = "\u{67E}" },
    .{ .cp = 0xFB58, .to = "\u{67E}" },
    .{ .cp = 0xFB59, .to = "\u{67E}" },
    .{ .cp = 0xFB5A, .to = "\u{680}" },
    .{ .cp = 0xFB5B, .to = "\u{680}" },
    .{ .cp = 0xFB5C, .to = "\u{680}" },
    .{ .cp = 0xFB5D, .to = "\u{680}" },
    .{ .cp = 0xFB5E, .to = "\u{67A}" },
    .{ .cp = 0xFB5F, .to = "\u{67A}" },
    .{ .cp = 0xFB60, .to = "\u{67A}" },
    .{ .cp = 0xFB61, .to = "\u{67A}" },
    .{ .cp = 0xFB62, .to = "\u{67F}" },
    .{ .cp = 0xFB63, .to = "\u{67F}" },
    .{ .cp = 0xFB64, .to = "\u{67F}" },
    .{ .cp = 0xFB65, .to = "\u{67F}" },
    .{ .cp = 0xFB66, .to = "\u{679}" },
    .{ .cp = 0xFB67, .to = "\u{679}" },
    .{ .cp = 0xFB68, .to = "\u{679}" },
    .{ .cp = 0xFB69, .to = "\u{679}" },
    .{ .cp = 0xFB6A, .to = "\u{6A4}" },
    .{ .cp = 0xFB6B, .to = "\u{6A4}" },
    .{ .cp = 0xFB6C, .to = "\u{6A4}" },
    .{ .cp = 0xFB6D, .to = "\u{6A4}" },
    .{ .cp = 0xFB6E, .to = "\u{6A6}" },
    .{ .cp = 0xFB6F, .to = "\u{6A6}" },
    .{ .cp = 0xFB70, .to = "\u{6A6}" },
    .{ .cp = 0xFB71, .to = "\u{6A6}" },
    .{ .cp = 0xFB72, .to = "\u{684}" },
    .{ .cp = 0xFB73, .to = "\u{684}" },
    .{ .cp = 0xFB74, .to = "\u{684}" },
    .{ .cp = 0xFB75, .to = "\u{684}" },
    .{ .cp = 0xFB76, .to = "\u{683}" },
    .{ .cp = 0xFB77, .to = "\u{683}" },
    .{ .cp = 0xFB78, .to = "\u{683}" },
    .{ .cp = 0xFB79, .to = "\u{683}" },
    .{ .cp = 0xFB7A, .to = "\u{686}" },
    .{ .cp = 0xFB7B, .to = "\u{686}" },
    .{ .cp = 0xFB7C, .to = "\u{686}" },
    .{ .cp = 0xFB7D, .to = "\u{686}" },
    .{ .cp = 0xFB7E, .to = "\u{687}" },
    .{ .cp = 0xFB7F, .to = "\u{687}" },
    .{ .cp = 0xFB80, .to = "\u{687}" },
    .{ .cp = 0xFB81, .to = "\u{687}" },
    .{ .cp = 0xFB82, .to = "\u{68D}" },
    .{ .cp = 0xFB83, .to = "\u{68D}" },
    .{ .cp = 0xFB84, .to = "\u{68C}" },
    .{ .cp = 0xFB85, .to = "\u{68C}" },
    .{ .cp = 0xFB86, .to = "\u{68E}" },
    .{ .cp = 0xFB87, .to = "\u{68E}" },
    .{ .cp = 0xFB88, .to = "\u{688}" },
    .{ .cp = 0xFB89, .to = "\u{688}" },
    .{ .cp = 0xFB8A, .to = "\u{698}" },
    .{ .cp = 0xFB8B, .to = "\u{698}" },
    .{ .cp = 0xFB8C, .to = "\u{691}" },
    .{ .cp = 0xFB8D, .to = "\u{691}" },
    .{ .cp = 0xFB8E, .to = "\u{6A9}" },
    .{ .cp = 0xFB8F, .to = "\u{6A9}" },
    .{ .cp = 0xFB90, .to = "\u{6A9}" },
    .{ .cp = 0xFB91, .to = "\u{6A9}" },
    .{ .cp = 0xFB92, .to = "\u{6AF}" },
    .{ .cp = 0xFB93, .to = "\u{6AF}" },
    .{ .cp = 0xFB94, .to = "\u{6AF}" },
    .{ .cp = 0xFB95, .to = "\u{6AF}" },
    .{ .cp = 0xFB96, .to = "\u{6B3}" },
    .{ .cp = 0xFB97, .to = "\u{6B3}" },
    .{ .cp = 0xFB98, .to = "\u{6B3}" },
    .{ .cp = 0xFB99, .to = "\u{6B3}" },
    .{ .cp = 0xFB9A, .to = "\u{6B1}" },
    .{ .cp = 0xFB9B, .to = "\u{6B1}" },
    .{ .cp = 0xFB9C, .to = "\u{6B1}" },
    .{ .cp = 0xFB9D, .to = "\u{6B1}" },
    .{ .cp = 0xFB9E, .to = "\u{6BA}" },
    .{ .cp = 0xFB9F, .to = "\u{6BA}" },
    .{ .cp = 0xFBA0, .to = "\u{6BB}" },
    .{ .cp = 0xFBA1, .to = "\u{6BB}" },
    .{ .cp = 0xFBA2, .to = "\u{6BB}" },
    .{ .cp = 0xFBA3, .to = "\u{6BB}" },
    .{ .cp = 0xFBA4, .to = "\u{6C0}" },
    .{ .cp = 0xFBA5, .to = "\u{6C0}" },
    .{ .cp = 0xFBA6, .to = "\u{6C1}" },
    .{ .cp = 0xFBA7, .to = "\u{6C1}" },
    .{ .cp = 0xFBA8, .to = "\u{6C1}" },
    .{ .cp = 0xFBA9, .to = "\u{6C1}" },
    .{ .cp = 0xFBAA, .to = "\u{6BE}" },
    .{ .cp = 0xFBAB, .to = "\u{6BE}" },
    .{ .cp = 0xFBAC, .to = "\u{6BE}" },
    .{ .cp = 0xFBAD, .to = "\u{6BE}" },
    .{ .cp = 0xFBAE, .to = "\u{6D2}" },
    .{ .cp = 0xFBAF, .to = "\u{6D2}" },
    .{ .cp = 0xFBB0, .to = "\u{6D3}" },
    .{ .cp = 0xFBB1, .to = "\u{6D3}" },
    .{ .cp = 0xFBD3, .to = "\u{6AD}" },
    .{ .cp = 0xFBD4, .to = "\u{6AD}" },
    .{ .cp = 0xFBD5, .to = "\u{6AD}" },
    .{ .cp = 0xFBD6, .to = "\u{6AD}" },
    .{ .cp = 0xFBD7, .to = "\u{6C7}" },
    .{ .cp = 0xFBD8, .to = "\u{6C7}" },
    .{ .cp = 0xFBD9, .to = "\u{6C6}" },
    .{ .cp = 0xFBDA, .to = "\u{6C6}" },
    .{ .cp = 0xFBDB, .to = "\u{6C8}" },
    .{ .cp = 0xFBDC, .to = "\u{6C8}" },
    .{ .cp = 0xFBDD, .to = "\u{6C7}\u{674}" },
    .{ .cp = 0xFBDE, .to = "\u{6CB}" },
    .{ .cp = 0xFBDF, .to = "\u{6CB}" },
    .{ .cp = 0xFBE0, .to = "\u{6C5}" },
    .{ .cp = 0xFBE1, .to = "\u{6C5}" },
    .{ .cp = 0xFBE2, .to = "\u{6C9}" },
    .{ .cp = 0xFBE3, .to = "\u{6C9}" },
    .{ .cp = 0xFBE4, .to = "\u{6D0}" },
    .{ .cp = 0xFBE5, .to = "\u{6D0}" },
    .{ .cp = 0xFBE6, .to = "\u{6D0}" },
    .{ .cp = 0xFBE7, .to = "\u{6D0}" },
    .{ .cp = 0xFBE8, .to = "\u{649}" },
    .{ .cp = 0xFBE9, .to = "\u{649}" },
    .{ .cp = 0xFBEA, .to = "\u{626}\u{627}" },
    .{ .cp = 0xFBEB, .to = "\u{626}\u{627}" },
    .{ .cp = 0xFBEC, .to = "\u{626}\u{6D5}" },
    .{ .cp = 0xFBED, .to = "\u{626}\u{6D5}" },
    .{ .cp = 0xFBEE, .to = "\u{626}\u{648}" },
    .{ .cp = 0xFBEF, .to = "\u{626}\u{648}" },
    .{ .cp = 0xFBF0, .to = "\u{626}\u{6C7}" },
    .{ .cp = 0xFBF1, .to = "\u{626}\u{6C7}" },
    .{ .cp = 0xFBF2, .to = "\u{626}\u{6C6}" },
    .{ .cp = 0xFBF3, .to = "\u{626}\u{6C6}" },
    .{ .cp = 0xFBF4, .to = "\u{626}\u{6C8}" },
    .{ .cp = 0xFBF5, .to = "\u{626}\u{6C8}" },
    .{ .cp = 0xFBF6, .to = "\u{626}\u{6D0}" },
    .{ .cp = 0xFBF7, .to = "\u{626}\u{6D0}" },
    .{ .cp = 0xFBF8, .to = "\u{626}\u{6D0}" },
    .{ .cp = 0xFBF9, .to = "\u{626}\u{649}" },
    .{ .cp = 0xFBFA, .to = "\u{626}\u{649}" },
    .{ .cp = 0xFBFB, .to = "\u{626}\u{649}" },
    .{ .cp = 0xFBFC, .to = "\u{6CC}" },
    .{ .cp = 0xFBFD, .to = "\u{6CC}" },
    .{ .cp = 0xFBFE, .to = "\u{6CC}" },
    .{ .cp = 0xFBFF, .to = "\u{6CC}" },
    .{ .cp = 0xFC00, .to = "\u{626}\u{62C}" },
    .{ .cp = 0xFC01, .to = "\u{626}\u{62D}" },
    .{ .cp = 0xFC02, .to = "\u{626}\u{645}" },
    .{ .cp = 0xFC03, .to = "\u{626}\u{649}" },
    .{ .cp = 0xFC04, .to = "\u{626}\u{64A}" },
    .{ .cp = 0xFC05, .to = "\u{628}\u{62C}" },
    .{ .cp = 0xFC06, .to = "\u{628}\u{62D}" },
    .{ .cp = 0xFC07, .to = "\u{628}\u{62E}" },
    .{ .cp = 0xFC08, .to = "\u{628}\u{645}" },
    .{ .cp = 0xFC09, .to = "\u{628}\u{649}" },
    .{ .cp = 0xFC0A, .to = "\u{628}\u{64A}" },
    .{ .cp = 0xFC0B, .to = "\u{62A}\u{62C}" },
    .{ .cp = 0xFC0C, .to = "\u{62A}\u{62D}" },
    .{ .cp = 0xFC0D, .to = "\u{62A}\u{62E}" },
    .{ .cp = 0xFC0E, .to = "\u{62A}\u{645}" },
    .{ .cp = 0xFC0F, .to = "\u{62A}\u{649}" },
    .{ .cp = 0xFC10, .to = "\u{62A}\u{64A}" },
    .{ .cp = 0xFC11, .to = "\u{62B}\u{62C}" },
    .{ .cp = 0xFC12, .to = "\u{62B}\u{645}" },
    .{ .cp = 0xFC13, .to = "\u{62B}\u{649}" },
    .{ .cp = 0xFC14, .to = "\u{62B}\u{64A}" },
    .{ .cp = 0xFC15, .to = "\u{62C}\u{62D}" },
    .{ .cp = 0xFC16, .to = "\u{62C}\u{645}" },
    .{ .cp = 0xFC17, .to = "\u{62D}\u{62C}" },
    .{ .cp = 0xFC18, .to = "\u{62D}\u{645}" },
    .{ .cp = 0xFC19, .to = "\u{62E}\u{62C}" },
    .{ .cp = 0xFC1A, .to = "\u{62E}\u{62D}" },
    .{ .cp = 0xFC1B, .to = "\u{62E}\u{645}" },
    .{ .cp = 0xFC1C, .to = "\u{633}\u{62C}" },
    .{ .cp = 0xFC1D, .to = "\u{633}\u{62D}" },
    .{ .cp = 0xFC1E, .to = "\u{633}\u{62E}" },
    .{ .cp = 0xFC1F, .to = "\u{633}\u{645}" },
    .{ .cp = 0xFC20, .to = "\u{635}\u{62D}" },
    .{ .cp = 0xFC21, .to = "\u{635}\u{645}" },
    .{ .cp = 0xFC22, .to = "\u{636}\u{62C}" },
    .{ .cp = 0xFC23, .to = "\u{636}\u{62D}" },
    .{ .cp = 0xFC24, .to = "\u{636}\u{62E}" },
    .{ .cp = 0xFC25, .to = "\u{636}\u{645}" },
    .{ .cp = 0xFC26, .to = "\u{637}\u{62D}" },
    .{ .cp = 0xFC27, .to = "\u{637}\u{645}" },
    .{ .cp = 0xFC28, .to = "\u{638}\u{645}" },
    .{ .cp = 0xFC29, .to = "\u{639}\u{62C}" },
    .{ .cp = 0xFC2A, .to = "\u{639}\u{645}" },
    .{ .cp = 0xFC2B, .to = "\u{63A}\u{62C}" },
    .{ .cp = 0xFC2C, .to = "\u{63A}\u{645}" },
    .{ .cp = 0xFC2D, .to = "\u{641}\u{62C}" },
    .{ .cp = 0xFC2E, .to = "\u{641}\u{62D}" },
    .{ .cp = 0xFC2F, .to = "\u{641}\u{62E}" },
    .{ .cp = 0xFC30, .to = "\u{641}\u{645}" },
    .{ .cp = 0xFC31, .to = "\u{641}\u{649}" },
    .{ .cp = 0xFC32, .to = "\u{641}\u{64A}" },
    .{ .cp = 0xFC33, .to = "\u{642}\u{62D}" },
    .{ .cp = 0xFC34, .to = "\u{642}\u{645}" },
    .{ .cp = 0xFC35, .to = "\u{642}\u{649}" },
    .{ .cp = 0xFC36, .to = "\u{642}\u{64A}" },
    .{ .cp = 0xFC37, .to = "\u{643}\u{627}" },
    .{ .cp = 0xFC38, .to = "\u{643}\u{62C}" },
    .{ .cp = 0xFC39, .to = "\u{643}\u{62D}" },
    .{ .cp = 0xFC3A, .to = "\u{643}\u{62E}" },
    .{ .cp = 0xFC3B, .to = "\u{643}\u{644}" },
    .{ .cp = 0xFC3C, .to = "\u{643}\u{645}" },
    .{ .cp = 0xFC3D, .to = "\u{643}\u{649}" },
    .{ .cp = 0xFC3E, .to = "\u{643}\u{64A}" },
    .{ .cp = 0xFC3F, .to = "\u{644}\u{62C}" },
    .{ .cp = 0xFC40, .to = "\u{644}\u{62D}" },
    .{ .cp = 0xFC41, .to = "\u{644}\u{62E}" },
    .{ .cp = 0xFC42, .to = "\u{644}\u{645}" },
    .{ .cp = 0xFC43, .to = "\u{644}\u{649}" },
    .{ .cp = 0xFC44, .to = "\u{644}\u{64A}" },
    .{ .cp = 0xFC45, .to = "\u{645}\u{62C}" },
    .{ .cp = 0xFC46, .to = "\u{645}\u{62D}" },
    .{ .cp = 0xFC47, .to = "\u{645}\u{62E}" },
    .{ .cp = 0xFC48, .to = "\u{645}\u{645}" },
    .{ .cp = 0xFC49, .to = "\u{645}\u{649}" },
    .{ .cp = 0xFC4A, .to = "\u{645}\u{64A}" },
    .{ .cp = 0xFC4B, .to = "\u{646}\u{62C}" },
    .{ .cp = 0xFC4C, .to = "\u{646}\u{62D}" },
    .{ .cp = 0xFC4D, .to = "\u{646}\u{62E}" },
    .{ .cp = 0xFC4E, .to = "\u{646}\u{645}" },
    .{ .cp = 0xFC4F, .to = "\u{646}\u{649}" },
    .{ .cp = 0xFC50, .to = "\u{646}\u{64A}" },
    .{ .cp = 0xFC51, .to = "\u{647}\u{62C}" },
    .{ .cp = 0xFC52, .to = "\u{647}\u{645}" },
    .{ .cp = 0xFC53, .to = "\u{647}\u{649}" },
    .{ .cp = 0xFC54, .to = "\u{647}\u{64A}" },
    .{ .cp = 0xFC55, .to = "\u{64A}\u{62C}" },
    .{ .cp = 0xFC56, .to = "\u{64A}\u{62D}" },
    .{ .cp = 0xFC57, .to = "\u{64A}\u{62E}" },
    .{ .cp = 0xFC58, .to = "\u{64A}\u{645}" },
    .{ .cp = 0xFC59, .to = "\u{64A}\u{649}" },
    .{ .cp = 0xFC5A, .to = "\u{64A}\u{64A}" },
    .{ .cp = 0xFC5B, .to = "\u{630}\u{670}" },
    .{ .cp = 0xFC5C, .to = "\u{631}\u{670}" },
    .{ .cp = 0xFC5D, .to = "\u{649}\u{670}" },
    .{ .cp = 0xFC5E, .to = "\u{20}\u{64C}\u{651}" },
    .{ .cp = 0xFC5F, .to = "\u{20}\u{64D}\u{651}" },
    .{ .cp = 0xFC60, .to = "\u{20}\u{64E}\u{651}" },
    .{ .cp = 0xFC61, .to = "\u{20}\u{64F}\u{651}" },
    .{ .cp = 0xFC62, .to = "\u{20}\u{650}\u{651}" },
    .{ .cp = 0xFC63, .to = "\u{20}\u{651}\u{670}" },
    .{ .cp = 0xFC64, .to = "\u{626}\u{631}" },
    .{ .cp = 0xFC65, .to = "\u{626}\u{632}" },
    .{ .cp = 0xFC66, .to = "\u{626}\u{645}" },
    .{ .cp = 0xFC67, .to = "\u{626}\u{646}" },
    .{ .cp = 0xFC68, .to = "\u{626}\u{649}" },
    .{ .cp = 0xFC69, .to = "\u{626}\u{64A}" },
    .{ .cp = 0xFC6A, .to = "\u{628}\u{631}" },
    .{ .cp = 0xFC6B, .to = "\u{628}\u{632}" },
    .{ .cp = 0xFC6C, .to = "\u{628}\u{645}" },
    .{ .cp = 0xFC6D, .to = "\u{628}\u{646}" },
    .{ .cp = 0xFC6E, .to = "\u{628}\u{649}" },
    .{ .cp = 0xFC6F, .to = "\u{628}\u{64A}" },
    .{ .cp = 0xFC70, .to = "\u{62A}\u{631}" },
    .{ .cp = 0xFC71, .to = "\u{62A}\u{632}" },
    .{ .cp = 0xFC72, .to = "\u{62A}\u{645}" },
    .{ .cp = 0xFC73, .to = "\u{62A}\u{646}" },
    .{ .cp = 0xFC74, .to = "\u{62A}\u{649}" },
    .{ .cp = 0xFC75, .to = "\u{62A}\u{64A}" },
    .{ .cp = 0xFC76, .to = "\u{62B}\u{631}" },
    .{ .cp = 0xFC77, .to = "\u{62B}\u{632}" },
    .{ .cp = 0xFC78, .to = "\u{62B}\u{645}" },
    .{ .cp = 0xFC79, .to = "\u{62B}\u{646}" },
    .{ .cp = 0xFC7A, .to = "\u{62B}\u{649}" },
    .{ .cp = 0xFC7B, .to = "\u{62B}\u{64A}" },
    .{ .cp = 0xFC7C, .to = "\u{641}\u{649}" },
    .{ .cp = 0xFC7D, .to = "\u{641}\u{64A}" },
    .{ .cp = 0xFC7E, .to = "\u{642}\u{649}" },
    .{ .cp = 0xFC7F, .to = "\u{642}\u{64A}" },
    .{ .cp = 0xFC80, .to = "\u{643}\u{627}" },
    .{ .cp = 0xFC81, .to = "\u{643}\u{644}" },
    .{ .cp = 0xFC82, .to = "\u{643}\u{645}" },
    .{ .cp = 0xFC83, .to = "\u{643}\u{649}" },
    .{ .cp = 0xFC84, .to = "\u{643}\u{64A}" },
    .{ .cp = 0xFC85, .to = "\u{644}\u{645}" },
    .{ .cp = 0xFC86, .to = "\u{644}\u{649}" },
    .{ .cp = 0xFC87, .to = "\u{644}\u{64A}" },
    .{ .cp = 0xFC88, .to = "\u{645}\u{627}" },
    .{ .cp = 0xFC89, .to = "\u{645}\u{645}" },
    .{ .cp = 0xFC8A, .to = "\u{646}\u{631}" },
    .{ .cp = 0xFC8B, .to = "\u{646}\u{632}" },
    .{ .cp = 0xFC8C, .to = "\u{646}\u{645}" },
    .{ .cp = 0xFC8D, .to = "\u{646}\u{646}" },
    .{ .cp = 0xFC8E, .to = "\u{646}\u{649}" },
    .{ .cp = 0xFC8F, .to = "\u{646}\u{64A}" },
    .{ .cp = 0xFC90, .to = "\u{649}\u{670}" },
    .{ .cp = 0xFC91, .to = "\u{64A}\u{631}" },
    .{ .cp = 0xFC92, .to = "\u{64A}\u{632}" },
    .{ .cp = 0xFC93, .to = "\u{64A}\u{645}" },
    .{ .cp = 0xFC94, .to = "\u{64A}\u{646}" },
    .{ .cp = 0xFC95, .to = "\u{64A}\u{649}" },
    .{ .cp = 0xFC96, .to = "\u{64A}\u{64A}" },
    .{ .cp = 0xFC97, .to = "\u{626}\u{62C}" },
    .{ .cp = 0xFC98, .to = "\u{626}\u{62D}" },
    .{ .cp = 0xFC99, .to = "\u{626}\u{62E}" },
    .{ .cp = 0xFC9A, .to = "\u{626}\u{645}" },
    .{ .cp = 0xFC9B, .to = "\u{626}\u{647}" },
    .{ .cp = 0xFC9C, .to = "\u{628}\u{62C}" },
    .{ .cp = 0xFC9D, .to = "\u{628}\u{62D}" },
    .{ .cp = 0xFC9E, .to = "\u{628}\u{62E}" },
    .{ .cp = 0xFC9F, .to = "\u{628}\u{645}" },
    .{ .cp = 0xFCA0, .to = "\u{628}\u{647}" },
    .{ .cp = 0xFCA1, .to = "\u{62A}\u{62C}" },
    .{ .cp = 0xFCA2, .to = "\u{62A}\u{62D}" },
    .{ .cp = 0xFCA3, .to = "\u{62A}\u{62E}" },
    .{ .cp = 0xFCA4, .to = "\u{62A}\u{645}" },
    .{ .cp = 0xFCA5, .to = "\u{62A}\u{647}" },
    .{ .cp = 0xFCA6, .to = "\u{62B}\u{645}" },
    .{ .cp = 0xFCA7, .to = "\u{62C}\u{62D}" },
    .{ .cp = 0xFCA8, .to = "\u{62C}\u{645}" },
    .{ .cp = 0xFCA9, .to = "\u{62D}\u{62C}" },
    .{ .cp = 0xFCAA, .to = "\u{62D}\u{645}" },
    .{ .cp = 0xFCAB, .to = "\u{62E}\u{62C}" },
    .{ .cp = 0xFCAC, .to = "\u{62E}\u{645}" },
    .{ .cp = 0xFCAD, .to = "\u{633}\u{62C}" },
    .{ .cp = 0xFCAE, .to = "\u{633}\u{62D}" },
    .{ .cp = 0xFCAF, .to = "\u{633}\u{62E}" },
    .{ .cp = 0xFCB0, .to = "\u{633}\u{645}" },
    .{ .cp = 0xFCB1, .to = "\u{635}\u{62D}" },
    .{ .cp = 0xFCB2, .to = "\u{635}\u{62E}" },
    .{ .cp = 0xFCB3, .to = "\u{635}\u{645}" },
    .{ .cp = 0xFCB4, .to = "\u{636}\u{62C}" },
    .{ .cp = 0xFCB5, .to = "\u{636}\u{62D}" },
    .{ .cp = 0xFCB6, .to = "\u{636}\u{62E}" },
    .{ .cp = 0xFCB7, .to = "\u{636}\u{645}" },
    .{ .cp = 0xFCB8, .to = "\u{637}\u{62D}" },
    .{ .cp = 0xFCB9, .to = "\u{638}\u{645}" },
    .{ .cp = 0xFCBA, .to = "\u{639}\u{62C}" },
    .{ .cp = 0xFCBB, .to = "\u{639}\u{645}" },
    .{ .cp = 0xFCBC, .to = "\u{63A}\u{62C}" },
    .{ .cp = 0xFCBD, .to = "\u{63A}\u{645}" },
    .{ .cp = 0xFCBE, .to = "\u{641}\u{62C}" },
    .{ .cp = 0xFCBF, .to = "\u{641}\u{62D}" },
    .{ .cp = 0xFCC0, .to = "\u{641}\u{62E}" },
    .{ .cp = 0xFCC1, .to = "\u{641}\u{645}" },
    .{ .cp = 0xFCC2, .to = "\u{642}\u{62D}" },
    .{ .cp = 0xFCC3, .to = "\u{642}\u{645}" },
    .{ .cp = 0xFCC4, .to = "\u{643}\u{62C}" },
    .{ .cp = 0xFCC5, .to = "\u{643}\u{62D}" },
    .{ .cp = 0xFCC6, .to = "\u{643}\u{62E}" },
    .{ .cp = 0xFCC7, .to = "\u{643}\u{644}" },
    .{ .cp = 0xFCC8, .to = "\u{643}\u{645}" },
    .{ .cp = 0xFCC9, .to = "\u{644}\u{62C}" },
    .{ .cp = 0xFCCA, .to = "\u{644}\u{62D}" },
    .{ .cp = 0xFCCB, .to = "\u{644}\u{62E}" },
    .{ .cp = 0xFCCC, .to = "\u{644}\u{645}" },
    .{ .cp = 0xFCCD, .to = "\u{644}\u{647}" },
    .{ .cp = 0xFCCE, .to = "\u{645}\u{62C}" },
    .{ .cp = 0xFCCF, .to = "\u{645}\u{62D}" },
    .{ .cp = 0xFCD0, .to = "\u{645}\u{62E}" },
    .{ .cp = 0xFCD1, .to = "\u{645}\u{645}" },
    .{ .cp = 0xFCD2, .to = "\u{646}\u{62C}" },
    .{ .cp = 0xFCD3, .to = "\u{646}\u{62D}" },
    .{ .cp = 0xFCD4, .to = "\u{646}\u{62E}" },
    .{ .cp = 0xFCD5, .to = "\u{646}\u{645}" },
    .{ .cp = 0xFCD6, .to = "\u{646}\u{647}" },
    .{ .cp = 0xFCD7, .to = "\u{647}\u{62C}" },
    .{ .cp = 0xFCD8, .to = "\u{647}\u{645}" },
    .{ .cp = 0xFCD9, .to = "\u{647}\u{670}" },
    .{ .cp = 0xFCDA, .to = "\u{64A}\u{62C}" },
    .{ .cp = 0xFCDB, .to = "\u{64A}\u{62D}" },
    .{ .cp = 0xFCDC, .to = "\u{64A}\u{62E}" },
    .{ .cp = 0xFCDD, .to = "\u{64A}\u{645}" },
    .{ .cp = 0xFCDE, .to = "\u{64A}\u{647}" },
    .{ .cp = 0xFCDF, .to = "\u{626}\u{645}" },
    .{ .cp = 0xFCE0, .to = "\u{626}\u{647}" },
    .{ .cp = 0xFCE1, .to = "\u{628}\u{645}" },
    .{ .cp = 0xFCE2, .to = "\u{628}\u{647}" },
    .{ .cp = 0xFCE3, .to = "\u{62A}\u{645}" },
    .{ .cp = 0xFCE4, .to = "\u{62A}\u{647}" },
    .{ .cp = 0xFCE5, .to = "\u{62B}\u{645}" },
    .{ .cp = 0xFCE6, .to = "\u{62B}\u{647}" },
    .{ .cp = 0xFCE7, .to = "\u{633}\u{645}" },
    .{ .cp = 0xFCE8, .to = "\u{633}\u{647}" },
    .{ .cp = 0xFCE9, .to = "\u{634}\u{645}" },
    .{ .cp = 0xFCEA, .to = "\u{634}\u{647}" },
    .{ .cp = 0xFCEB, .to = "\u{643}\u{644}" },
    .{ .cp = 0xFCEC, .to = "\u{643}\u{645}" },
    .{ .cp = 0xFCED, .to = "\u{644}\u{645}" },
    .{ .cp = 0xFCEE, .to = "\u{646}\u{645}" },
    .{ .cp = 0xFCEF, .to = "\u{646}\u{647}" },
    .{ .cp = 0xFCF0, .to = "\u{64A}\u{645}" },
    .{ .cp = 0xFCF1, .to = "\u{64A}\u{647}" },
    .{ .cp = 0xFCF2, .to = "\u{640}\u{64E}\u{651}" },
    .{ .cp = 0xFCF3, .to = "\u{640}\u{64F}\u{651}" },
    .{ .cp = 0xFCF4, .to = "\u{640}\u{650}\u{651}" },
    .{ .cp = 0xFCF5, .to = "\u{637}\u{649}" },
    .{ .cp = 0xFCF6, .to = "\u{637}\u{64A}" },
    .{ .cp = 0xFCF7, .to = "\u{639}\u{649}" },
    .{ .cp = 0xFCF8, .to = "\u{639}\u{64A}" },
    .{ .cp = 0xFCF9, .to = "\u{63A}\u{649}" },
    .{ .cp = 0xFCFA, .to = "\u{63A}\u{64A}" },
    .{ .cp = 0xFCFB, .to = "\u{633}\u{649}" },
    .{ .cp = 0xFCFC, .to = "\u{633}\u{64A}" },
    .{ .cp = 0xFCFD, .to = "\u{634}\u{649}" },
    .{ .cp = 0xFCFE, .to = "\u{634}\u{64A}" },
    .{ .cp = 0xFCFF, .to = "\u{62D}\u{649}" },
    .{ .cp = 0xFD00, .to = "\u{62D}\u{64A}" },
    .{ .cp = 0xFD01, .to = "\u{62C}\u{649}" },
    .{ .cp = 0xFD02, .to = "\u{62C}\u{64A}" },
    .{ .cp = 0xFD03, .to = "\u{62E}\u{649}" },
    .{ .cp = 0xFD04, .to = "\u{62E}\u{64A}" },
    .{ .cp = 0xFD05, .to = "\u{635}\u{649}" },
    .{ .cp = 0xFD06, .to = "\u{635}\u{64A}" },
    .{ .cp = 0xFD07, .to = "\u{636}\u{649}" },
    .{ .cp = 0xFD08, .to = "\u{636}\u{64A}" },
    .{ .cp = 0xFD09, .to = "\u{634}\u{62C}" },
    .{ .cp = 0xFD0A, .to = "\u{634}\u{62D}" },
    .{ .cp = 0xFD0B, .to = "\u{634}\u{62E}" },
    .{ .cp = 0xFD0C, .to = "\u{634}\u{645}" },
    .{ .cp = 0xFD0D, .to = "\u{634}\u{631}" },
    .{ .cp = 0xFD0E, .to = "\u{633}\u{631}" },
    .{ .cp = 0xFD0F, .to = "\u{635}\u{631}" },
    .{ .cp = 0xFD10, .to = "\u{636}\u{631}" },
    .{ .cp = 0xFD11, .to = "\u{637}\u{649}" },
    .{ .cp = 0xFD12, .to = "\u{637}\u{64A}" },
    .{ .cp = 0xFD13, .to = "\u{639}\u{649}" },
    .{ .cp = 0xFD14, .to = "\u{639}\u{64A}" },
    .{ .cp = 0xFD15, .to = "\u{63A}\u{649}" },
    .{ .cp = 0xFD16, .to = "\u{63A}\u{64A}" },
    .{ .cp = 0xFD17, .to = "\u{633}\u{649}" },
    .{ .cp = 0xFD18, .to = "\u{633}\u{64A}" },
    .{ .cp = 0xFD19, .to = "\u{634}\u{649}" },
    .{ .cp = 0xFD1A, .to = "\u{634}\u{64A}" },
    .{ .cp = 0xFD1B, .to = "\u{62D}\u{649}" },
    .{ .cp = 0xFD1C, .to = "\u{62D}\u{64A}" },
    .{ .cp = 0xFD1D, .to = "\u{62C}\u{649}" },
    .{ .cp = 0xFD1E, .to = "\u{62C}\u{64A}" },
    .{ .cp = 0xFD1F, .to = "\u{62E}\u{649}" },
    .{ .cp = 0xFD20, .to = "\u{62E}\u{64A}" },
    .{ .cp = 0xFD21, .to = "\u{635}\u{649}" },
    .{ .cp = 0xFD22, .to = "\u{635}\u{64A}" },
    .{ .cp = 0xFD23, .to = "\u{636}\u{649}" },
    .{ .cp = 0xFD24, .to = "\u{636}\u{64A}" },
    .{ .cp = 0xFD25, .to = "\u{634}\u{62C}" },
    .{ .cp = 0xFD26, .to = "\u{634}\u{62D}" },
    .{ .cp = 0xFD27, .to = "\u{634}\u{62E}" },
    .{ .cp = 0xFD28, .to = "\u{634}\u{645}" },
    .{ .cp = 0xFD29, .to = "\u{634}\u{631}" },
    .{ .cp = 0xFD2A, .to = "\u{633}\u{631}" },
    .{ .cp = 0xFD2B, .to = "\u{635}\u{631}" },
    .{ .cp = 0xFD2C, .to = "\u{636}\u{631}" },
    .{ .cp = 0xFD2D, .to = "\u{634}\u{62C}" },
    .{ .cp = 0xFD2E, .to = "\u{634}\u{62D}" },
    .{ .cp = 0xFD2F, .to = "\u{634}\u{62E}" },
    .{ .cp = 0xFD30, .to = "\u{634}\u{645}" },
    .{ .cp = 0xFD31, .to = "\u{633}\u{647}" },
    .{ .cp = 0xFD32, .to = "\u{634}\u{647}" },
    .{ .cp = 0xFD33, .to = "\u{637}\u{645}" },
    .{ .cp = 0xFD34, .to = "\u{633}\u{62C}" },
    .{ .cp = 0xFD35, .to = "\u{633}\u{62D}" },
    .{ .cp = 0xFD36, .to = "\u{633}\u{62E}" },
    .{ .cp = 0xFD37, .to = "\u{634}\u{62C}" },
    .{ .cp = 0xFD38, .to = "\u{634}\u{62D}" },
    .{ .cp = 0xFD39, .to = "\u{634}\u{62E}" },
    .{ .cp = 0xFD3A, .to = "\u{637}\u{645}" },
    .{ .cp = 0xFD3B, .to = "\u{638}\u{645}" },
    .{ .cp = 0xFD3C, .to = "\u{627}\u{64B}" },
    .{ .cp = 0xFD3D, .to = "\u{627}\u{64B}" },
    .{ .cp = 0xFD50, .to = "\u{62A}\u{62C}\u{645}" },
    .{ .cp = 0xFD51, .to = "\u{62A}\u{62D}\u{62C}" },
    .{ .cp = 0xFD52, .to = "\u{62A}\u{62D}\u{62C}" },
    .{ .cp = 0xFD53, .to = "\u{62A}\u{62D}\u{645}" },
    .{ .cp = 0xFD54, .to = "\u{62A}\u{62E}\u{645}" },
    .{ .cp = 0xFD55, .to = "\u{62A}\u{645}\u{62C}" },
    .{ .cp = 0xFD56, .to = "\u{62A}\u{645}\u{62D}" },
    .{ .cp = 0xFD57, .to = "\u{62A}\u{645}\u{62E}" },
    .{ .cp = 0xFD58, .to = "\u{62C}\u{645}\u{62D}" },
    .{ .cp = 0xFD59, .to = "\u{62C}\u{645}\u{62D}" },
    .{ .cp = 0xFD5A, .to = "\u{62D}\u{645}\u{64A}" },
    .{ .cp = 0xFD5B, .to = "\u{62D}\u{645}\u{649}" },
    .{ .cp = 0xFD5C, .to = "\u{633}\u{62D}\u{62C}" },
    .{ .cp = 0xFD5D, .to = "\u{633}\u{62C}\u{62D}" },
    .{ .cp = 0xFD5E, .to = "\u{633}\u{62C}\u{649}" },
    .{ .cp = 0xFD5F, .to = "\u{633}\u{645}\u{62D}" },
    .{ .cp = 0xFD60, .to = "\u{633}\u{645}\u{62D}" },
    .{ .cp = 0xFD61, .to = "\u{633}\u{645}\u{62C}" },
    .{ .cp = 0xFD62, .to = "\u{633}\u{645}\u{645}" },
    .{ .cp = 0xFD63, .to = "\u{633}\u{645}\u{645}" },
    .{ .cp = 0xFD64, .to = "\u{635}\u{62D}\u{62D}" },
    .{ .cp = 0xFD65, .to = "\u{635}\u{62D}\u{62D}" },
    .{ .cp = 0xFD66, .to = "\u{635}\u{645}\u{645}" },
    .{ .cp = 0xFD67, .to = "\u{634}\u{62D}\u{645}" },
    .{ .cp = 0xFD68, .to = "\u{634}\u{62D}\u{645}" },
    .{ .cp = 0xFD69, .to = "\u{634}\u{62C}\u{64A}" },
    .{ .cp = 0xFD6A, .to = "\u{634}\u{645}\u{62E}" },
    .{ .cp = 0xFD6B, .to = "\u{634}\u{645}\u{62E}" },
    .{ .cp = 0xFD6C, .to = "\u{634}\u{645}\u{645}" },
    .{ .cp = 0xFD6D, .to = "\u{634}\u{645}\u{645}" },
    .{ .cp = 0xFD6E, .to = "\u{636}\u{62D}\u{649}" },
    .{ .cp = 0xFD6F, .to = "\u{636}\u{62E}\u{645}" },
    .{ .cp = 0xFD70, .to = "\u{636}\u{62E}\u{645}" },
    .{ .cp = 0xFD71, .to = "\u{637}\u{645}\u{62D}" },
    .{ .cp = 0xFD72, .to = "\u{637}\u{645}\u{62D}" },
    .{ .cp = 0xFD73, .to = "\u{637}\u{645}\u{645}" },
    .{ .cp = 0xFD74, .to = "\u{637}\u{645}\u{64A}" },
    .{ .cp = 0xFD75, .to = "\u{639}\u{62C}\u{645}" },
    .{ .cp = 0xFD76, .to = "\u{639}\u{645}\u{645}" },
    .{ .cp = 0xFD77, .to = "\u{639}\u{645}\u{645}" },
    .{ .cp = 0xFD78, .to = "\u{639}\u{645}\u{649}" },
    .{ .cp = 0xFD79, .to = "\u{63A}\u{645}\u{645}" },
    .{ .cp = 0xFD7A, .to = "\u{63A}\u{645}\u{64A}" },
    .{ .cp = 0xFD7B, .to = "\u{63A}\u{645}\u{649}" },
    .{ .cp = 0xFD7C, .to = "\u{641}\u{62E}\u{645}" },
    .{ .cp = 0xFD7D, .to = "\u{641}\u{62E}\u{645}" },
    .{ .cp = 0xFD7E, .to = "\u{642}\u{645}\u{62D}" },
    .{ .cp = 0xFD7F, .to = "\u{642}\u{645}\u{645}" },
    .{ .cp = 0xFD80, .to = "\u{644}\u{62D}\u{645}" },
    .{ .cp = 0xFD81, .to = "\u{644}\u{62D}\u{64A}" },
    .{ .cp = 0xFD82, .to = "\u{644}\u{62D}\u{649}" },
    .{ .cp = 0xFD83, .to = "\u{644}\u{62C}\u{62C}" },
    .{ .cp = 0xFD84, .to = "\u{644}\u{62C}\u{62C}" },
    .{ .cp = 0xFD85, .to = "\u{644}\u{62E}\u{645}" },
    .{ .cp = 0xFD86, .to = "\u{644}\u{62E}\u{645}" },
    .{ .cp = 0xFD87, .to = "\u{644}\u{645}\u{62D}" },
    .{ .cp = 0xFD88, .to = "\u{644}\u{645}\u{62D}" },
    .{ .cp = 0xFD89, .to = "\u{645}\u{62D}\u{62C}" },
    .{ .cp = 0xFD8A, .to = "\u{645}\u{62D}\u{645}" },
    .{ .cp = 0xFD8B, .to = "\u{645}\u{62D}\u{64A}" },
    .{ .cp = 0xFD8C, .to = "\u{645}\u{62C}\u{62D}" },
    .{ .cp = 0xFD8D, .to = "\u{645}\u{62C}\u{645}" },
    .{ .cp = 0xFD8E, .to = "\u{645}\u{62E}\u{62C}" },
    .{ .cp = 0xFD8F, .to = "\u{645}\u{62E}\u{645}" },
    .{ .cp = 0xFD92, .to = "\u{645}\u{62C}\u{62E}" },
    .{ .cp = 0xFD93, .to = "\u{647}\u{645}\u{62C}" },
    .{ .cp = 0xFD94, .to = "\u{647}\u{645}\u{645}" },
    .{ .cp = 0xFD95, .to = "\u{646}\u{62D}\u{645}" },
    .{ .cp = 0xFD96, .to = "\u{646}\u{62D}\u{649}" },
    .{ .cp = 0xFD97, .to = "\u{646}\u{62C}\u{645}" },
    .{ .cp = 0xFD98, .to = "\u{646}\u{62C}\u{645}" },
    .{ .cp = 0xFD99, .to = "\u{646}\u{62C}\u{649}" },
    .{ .cp = 0xFD9A, .to = "\u{646}\u{645}\u{64A}" },
    .{ .cp = 0xFD9B, .to = "\u{646}\u{645}\u{649}" },
    .{ .cp = 0xFD9C, .to = "\u{64A}\u{645}\u{645}" },
    .{ .cp = 0xFD9D, .to = "\u{64A}\u{645}\u{645}" },
    .{ .cp = 0xFD9E, .to = "\u{628}\u{62E}\u{64A}" },
    .{ .cp = 0xFD9F, .to = "\u{62A}\u{62C}\u{64A}" },
    .{ .cp = 0xFDA0, .to = "\u{62A}\u{62C}\u{649}" },
    .{ .cp = 0xFDA1, .to = "\u{62A}\u{62E}\u{64A}" },
    .{ .cp = 0xFDA2, .to = "\u{62A}\u{62E}\u{649}" },
    .{ .cp = 0xFDA3, .to = "\u{62A}\u{645}\u{64A}" },
    .{ .cp = 0xFDA4, .to = "\u{62A}\u{645}\u{649}" },
    .{ .cp = 0xFDA5, .to = "\u{62C}\u{645}\u{64A}" },
    .{ .cp = 0xFDA6, .to = "\u{62C}\u{62D}\u{649}" },
    .{ .cp = 0xFDA7, .to = "\u{62C}\u{645}\u{649}" },
    .{ .cp = 0xFDA8, .to = "\u{633}\u{62E}\u{649}" },
    .{ .cp = 0xFDA9, .to = "\u{635}\u{62D}\u{64A}" },
    .{ .cp = 0xFDAA, .to = "\u{634}\u{62D}\u{64A}" },
    .{ .cp = 0xFDAB, .to = "\u{636}\u{62D}\u{64A}" },
    .{ .cp = 0xFDAC, .to = "\u{644}\u{62C}\u{64A}" },
    .{ .cp = 0xFDAD, .to = "\u{644}\u{645}\u{64A}" },
    .{ .cp = 0xFDAE, .to = "\u{64A}\u{62D}\u{64A}" },
    .{ .cp = 0xFDAF, .to = "\u{64A}\u{62C}\u{64A}" },
    .{ .cp = 0xFDB0, .to = "\u{64A}\u{645}\u{64A}" },
    .{ .cp = 0xFDB1, .to = "\u{645}\u{645}\u{64A}" },
    .{ .cp = 0xFDB2, .to = "\u{642}\u{645}\u{64A}" },
    .{ .cp = 0xFDB3, .to = "\u{646}\u{62D}\u{64A}" },
    .{ .cp = 0xFDB4, .to = "\u{642}\u{645}\u{62D}" },
    .{ .cp = 0xFDB5, .to = "\u{644}\u{62D}\u{645}" },
    .{ .cp = 0xFDB6, .to = "\u{639}\u{645}\u{64A}" },
    .{ .cp = 0xFDB7, .to = "\u{643}\u{645}\u{64A}" },
    .{ .cp = 0xFDB8, .to = "\u{646}\u{62C}\u{62D}" },
    .{ .cp = 0xFDB9, .to = "\u{645}\u{62E}\u{64A}" },
    .{ .cp = 0xFDBA, .to = "\u{644}\u{62C}\u{645}" },
    .{ .cp = 0xFDBB, .to = "\u{643}\u{645}\u{645}" },
    .{ .cp = 0xFDBC, .to = "\u{644}\u{62C}\u{645}" },
    .{ .cp = 0xFDBD, .to = "\u{646}\u{62C}\u{62D}" },
    .{ .cp = 0xFDBE, .to = "\u{62C}\u{62D}\u{64A}" },
    .{ .cp = 0xFDBF, .to = "\u{62D}\u{62C}\u{64A}" },
    .{ .cp = 0xFDC0, .to = "\u{645}\u{62C}\u{64A}" },
    .{ .cp = 0xFDC1, .to = "\u{641}\u{645}\u{64A}" },
    .{ .cp = 0xFDC2, .to = "\u{628}\u{62D}\u{64A}" },
    .{ .cp = 0xFDC3, .to = "\u{643}\u{645}\u{645}" },
    .{ .cp = 0xFDC4, .to = "\u{639}\u{62C}\u{645}" },
    .{ .cp = 0xFDC5, .to = "\u{635}\u{645}\u{645}" },
    .{ .cp = 0xFDC6, .to = "\u{633}\u{62E}\u{64A}" },
    .{ .cp = 0xFDC7, .to = "\u{646}\u{62C}\u{64A}" },
    .{ .cp = 0xFDF0, .to = "\u{635}\u{644}\u{6D2}" },
    .{ .cp = 0xFDF1, .to = "\u{642}\u{644}\u{6D2}" },
    .{ .cp = 0xFDF2, .to = "\u{627}\u{644}\u{644}\u{647}" },
    .{ .cp = 0xFDF3, .to = "\u{627}\u{643}\u{628}\u{631}" },
    .{ .cp = 0xFDF4, .to = "\u{645}\u{62D}\u{645}\u{62F}" },
    .{ .cp = 0xFDF5, .to = "\u{635}\u{644}\u{639}\u{645}" },
    .{ .cp = 0xFDF6, .to = "\u{631}\u{633}\u{648}\u{644}" },
    .{ .cp = 0xFDF7, .to = "\u{639}\u{644}\u{64A}\u{647}" },
    .{ .cp = 0xFDF8, .to = "\u{648}\u{633}\u{644}\u{645}" },
    .{ .cp = 0xFDF9, .to = "\u{635}\u{644}\u{649}" },
    .{ .cp = 0xFDFA, .to = "\u{635}\u{644}\u{649}\u{20}\u{627}\u{644}\u{644}\u{647}\u{20}\u{639}\u{644}\u{64A}\u{647}\u{20}\u{648}\u{633}\u{644}\u{645}" },
    .{ .cp = 0xFDFB, .to = "\u{62C}\u{644}\u{20}\u{62C}\u{644}\u{627}\u{644}\u{647}" },
    .{ .cp = 0xFDFC, .to = "\u{631}\u{6CC}\u{627}\u{644}" },
    .{ .cp = 0xFE70, .to = "\u{20}\u{64B}" },
    .{ .cp = 0xFE71, .to = "\u{640}\u{64B}" },
    .{ .cp = 0xFE72, .to = "\u{20}\u{64C}" },
    .{ .cp = 0xFE74, .to = "\u{20}\u{64D}" },
    .{ .cp = 0xFE76, .to = "\u{20}\u{64E}" },
    .{ .cp = 0xFE77, .to = "\u{640}\u{64E}" },
    .{ .cp = 0xFE78, .to = "\u{20}\u{64F}" },
    .{ .cp = 0xFE79, .to = "\u{640}\u{64F}" },
    .{ .cp = 0xFE7A, .to = "\u{20}\u{650}" },
    .{ .cp = 0xFE7B, .to = "\u{640}\u{650}" },
    .{ .cp = 0xFE7C, .to = "\u{20}\u{651}" },
    .{ .cp = 0xFE7D, .to = "\u{640}\u{651}" },
    .{ .cp = 0xFE7E, .to = "\u{20}\u{652}" },
    .{ .cp = 0xFE7F, .to = "\u{640}\u{652}" },
    .{ .cp = 0xFE80, .to = "\u{621}" },
    .{ .cp = 0xFE81, .to = "\u{622}" },
    .{ .cp = 0xFE82, .to = "\u{622}" },
    .{ .cp = 0xFE83, .to = "\u{623}" },
    .{ .cp = 0xFE84, .to = "\u{623}" },
    .{ .cp = 0xFE85, .to = "\u{624}" },
    .{ .cp = 0xFE86, .to = "\u{624}" },
    .{ .cp = 0xFE87, .to = "\u{625}" },
    .{ .cp = 0xFE88, .to = "\u{625}" },
    .{ .cp = 0xFE89, .to = "\u{626}" },
    .{ .cp = 0xFE8A, .to = "\u{626}" },
    .{ .cp = 0xFE8B, .to = "\u{626}" },
    .{ .cp = 0xFE8C, .to = "\u{626}" },
    .{ .cp = 0xFE8D, .to = "\u{627}" },
    .{ .cp = 0xFE8E, .to = "\u{627}" },
    .{ .cp = 0xFE8F, .to = "\u{628}" },
    .{ .cp = 0xFE90, .to = "\u{628}" },
    .{ .cp = 0xFE91, .to = "\u{628}" },
    .{ .cp = 0xFE92, .to = "\u{628}" },
    .{ .cp = 0xFE93, .to = "\u{629}" },
    .{ .cp = 0xFE94, .to = "\u{629}" },
    .{ .cp = 0xFE95, .to = "\u{62A}" },
    .{ .cp = 0xFE96, .to = "\u{62A}" },
    .{ .cp = 0xFE97, .to = "\u{62A}" },
    .{ .cp = 0xFE98, .to = "\u{62A}" },
    .{ .cp = 0xFE99, .to = "\u{62B}" },
    .{ .cp = 0xFE9A, .to = "\u{62B}" },
    .{ .cp = 0xFE9B, .to = "\u{62B}" },
    .{ .cp = 0xFE9C, .to = "\u{62B}" },
    .{ .cp = 0xFE9D, .to = "\u{62C}" },
    .{ .cp = 0xFE9E, .to = "\u{62C}" },
    .{ .cp = 0xFE9F, .to = "\u{62C}" },
    .{ .cp = 0xFEA0, .to = "\u{62C}" },
    .{ .cp = 0xFEA1, .to = "\u{62D}" },
    .{ .cp = 0xFEA2, .to = "\u{62D}" },
    .{ .cp = 0xFEA3, .to = "\u{62D}" },
    .{ .cp = 0xFEA4, .to = "\u{62D}" },
    .{ .cp = 0xFEA5, .to = "\u{62E}" },
    .{ .cp = 0xFEA6, .to = "\u{62E}" },
    .{ .cp = 0xFEA7, .to = "\u{62E}" },
    .{ .cp = 0xFEA8, .to = "\u{62E}" },
    .{ .cp = 0xFEA9, .to = "\u{62F}" },
    .{ .cp = 0xFEAA, .to = "\u{62F}" },
    .{ .cp = 0xFEAB, .to = "\u{630}" },
    .{ .cp = 0xFEAC, .to = "\u{630}" },
    .{ .cp = 0xFEAD, .to = "\u{631}" },
    .{ .cp = 0xFEAE, .to = "\u{631}" },
    .{ .cp = 0xFEAF, .to = "\u{632}" },
    .{ .cp = 0xFEB0, .to = "\u{632}" },
    .{ .cp = 0xFEB1, .to = "\u{633}" },
    .{ .cp = 0xFEB2, .to = "\u{633}" },
    .{ .cp = 0xFEB3, .to = "\u{633}" },
    .{ .cp = 0xFEB4, .to = "\u{633}" },
    .{ .cp = 0xFEB5, .to = "\u{634}" },
    .{ .cp = 0xFEB6, .to = "\u{634}" },
    .{ .cp = 0xFEB7, .to = "\u{634}" },
    .{ .cp = 0xFEB8, .to = "\u{634}" },
    .{ .cp = 0xFEB9, .to = "\u{635}" },
    .{ .cp = 0xFEBA, .to = "\u{635}" },
    .{ .cp = 0xFEBB, .to = "\u{635}" },
    .{ .cp = 0xFEBC, .to = "\u{635}" },
    .{ .cp = 0xFEBD, .to = "\u{636}" },
    .{ .cp = 0xFEBE, .to = "\u{636}" },
    .{ .cp = 0xFEBF, .to = "\u{636}" },
    .{ .cp = 0xFEC0, .to = "\u{636}" },
    .{ .cp = 0xFEC1, .to = "\u{637}" },
    .{ .cp = 0xFEC2, .to = "\u{637}" },
    .{ .cp = 0xFEC3, .to = "\u{637}" },
    .{ .cp = 0xFEC4, .to = "\u{637}" },
    .{ .cp = 0xFEC5, .to = "\u{638}" },
    .{ .cp = 0xFEC6, .to = "\u{638}" },
    .{ .cp = 0xFEC7, .to = "\u{638}" },
    .{ .cp = 0xFEC8, .to = "\u{638}" },
    .{ .cp = 0xFEC9, .to = "\u{639}" },
    .{ .cp = 0xFECA, .to = "\u{639}" },
    .{ .cp = 0xFECB, .to = "\u{639}" },
    .{ .cp = 0xFECC, .to = "\u{639}" },
    .{ .cp = 0xFECD, .to = "\u{63A}" },
    .{ .cp = 0xFECE, .to = "\u{63A}" },
    .{ .cp = 0xFECF, .to = "\u{63A}" },
    .{ .cp = 0xFED0, .to = "\u{63A}" },
    .{ .cp = 0xFED1, .to = "\u{641}" },
    .{ .cp = 0xFED2, .to = "\u{641}" },
    .{ .cp = 0xFED3, .to = "\u{641}" },
    .{ .cp = 0xFED4, .to = "\u{641}" },
    .{ .cp = 0xFED5, .to = "\u{642}" },
    .{ .cp = 0xFED6, .to = "\u{642}" },
    .{ .cp = 0xFED7, .to = "\u{642}" },
    .{ .cp = 0xFED8, .to = "\u{642}" },
    .{ .cp = 0xFED9, .to = "\u{643}" },
    .{ .cp = 0xFEDA, .to = "\u{643}" },
    .{ .cp = 0xFEDB, .to = "\u{643}" },
    .{ .cp = 0xFEDC, .to = "\u{643}" },
    .{ .cp = 0xFEDD, .to = "\u{644}" },
    .{ .cp = 0xFEDE, .to = "\u{644}" },
    .{ .cp = 0xFEDF, .to = "\u{644}" },
    .{ .cp = 0xFEE0, .to = "\u{644}" },
    .{ .cp = 0xFEE1, .to = "\u{645}" },
    .{ .cp = 0xFEE2, .to = "\u{645}" },
    .{ .cp = 0xFEE3, .to = "\u{645}" },
    .{ .cp = 0xFEE4, .to = "\u{645}" },
    .{ .cp = 0xFEE5, .to = "\u{646}" },
    .{ .cp = 0xFEE6, .to = "\u{646}" },
    .{ .cp = 0xFEE7, .to = "\u{646}" },
    .{ .cp = 0xFEE8, .to = "\u{646}" },
    .{ .cp = 0xFEE9, .to = "\u{647}" },
    .{ .cp = 0xFEEA, .to = "\u{647}" },
    .{ .cp = 0xFEEB, .to = "\u{647}" },
    .{ .cp = 0xFEEC, .to = "\u{647}" },
    .{ .cp = 0xFEED, .to = "\u{648}" },
    .{ .cp = 0xFEEE, .to = "\u{648}" },
    .{ .cp = 0xFEEF, .to = "\u{649}" },
    .{ .cp = 0xFEF0, .to = "\u{649}" },
    .{ .cp = 0xFEF1, .to = "\u{64A}" },
    .{ .cp = 0xFEF2, .to = "\u{64A}" },
    .{ .cp = 0xFEF3, .to = "\u{64A}" },
    .{ .cp = 0xFEF4, .to = "\u{64A}" },
    .{ .cp = 0xFEF5, .to = "\u{644}\u{622}" },
    .{ .cp = 0xFEF6, .to = "\u{644}\u{622}" },
    .{ .cp = 0xFEF7, .to = "\u{644}\u{623}" },
    .{ .cp = 0xFEF8, .to = "\u{644}\u{623}" },
    .{ .cp = 0xFEF9, .to = "\u{644}\u{625}" },
    .{ .cp = 0xFEFA, .to = "\u{644}\u{625}" },
    .{ .cp = 0xFEFB, .to = "\u{644}\u{627}" },
    .{ .cp = 0xFEFC, .to = "\u{644}\u{627}" },
};

fn pformOf(cp: u21) ?[]const u8 {
    var lo: usize = 0;
    var hi: usize = pforms_nfkc.len;
    while (lo < hi) {
        const m = (lo + hi) / 2;
        if (pforms_nfkc[m].cp == cp) return pforms_nfkc[m].to;
        if (pforms_nfkc[m].cp < cp) lo = m + 1 else hi = m;
    }
    return null;
}

fn arabicLogical(a: Allocator, t: []const u8) ![]const u8 {
    var cps: std.ArrayList(u21) = .empty;
    var view = std.unicode.Utf8View.init(t) catch return t;
    var it = view.iterator();
    while (it.nextCodepoint()) |cp0| {
        var cp = cp0;
        if (pformOf(cp)) |to| {
            var v2 = std.unicode.Utf8View.init(to) catch continue;
            var it2 = v2.iterator();
            // (the spacing diacritic ligatures, U+FC5E..U+FC62, decompose to a space and marks: the marks alone)
            const spacing_mark = cp >= 0xFC5E and cp <= 0xFC63;
            while (it2.nextCodepoint()) |c2| {
                if (spacing_mark and c2 == 0x20) continue;
                try cps.append(a, c2);
            }
            continue;
        }
        if (cp >= 0xFEF5 and cp <= 0xFEFC) {
            // lam with alef: two letters
            try cps.append(a, 0x0644);
            try cps.append(a, switch ((cp - 0xFEF5) / 2) {
                0 => 0x0622,
                1 => 0x0623,
                2 => 0x0625,
                else => 0x0627,
            });
            continue;
        }
        for (pforms_b) |pf| {
            if (cp >= pf.start and cp < pf.start + pf.n) {
                cp = pf.base;
                break;
            }
        }
        try cps.append(a, cp);
    }
    // Arabic text: teh marbuta or Arabic kaf present, and no letter specific to Persian or Urdu
    var arabic = false;
    var persian = false;
    for (cps.items) |cp| {
        if (cp == 0x0629 or cp == 0x0643) arabic = true;
        switch (cp) {
            0x067E, 0x0686, 0x0698, 0x06AF, 0x06A9, 0x06D2, 0x0679, 0x0688, 0x0691, 0x06BA => persian = true,
            else => {},
        }
    }
    var out: std.ArrayList(u8) = .empty;
    for (cps.items) |cp0| {
        var cp = cp0;
        if (arabic and !persian) {
            if (cp == 0x06CC) cp = 0x064A;
            if (cp == 0x06BE) cp = 0x0647;
        }
        var buf: [4]u8 = undefined;
        const n = std.unicode.utf8Encode(cp, &buf) catch continue;
        try out.appendSlice(a, buf[0..n]);
    }
    return out.items;
}

fn arabicDocFix(a: Allocator, blocks: []Block) !void {
    var arabic = false;
    var persian = false;
    var urdu = false;
    var script = false;
    for (blocks) |b| {
        var view = std.unicode.Utf8View.init(b.text) catch continue;
        var it = view.iterator();
        while (it.nextCodepoint()) |cp| {
            if (cp >= 0x0620 and cp <= 0x06FF) script = true;
            if (cp == 0x0629 or cp == 0x0643) arabic = true;
            switch (cp) {
                0x067E, 0x0686, 0x0698, 0x06AF, 0x06A9 => persian = true,
                0x06D2, 0x0679, 0x0688, 0x0691, 0x06BA, 0x06C1 => urdu = true,
                else => {},
            }
        }
    }
    // a font draws heh in its initial and medial forms with the glyph it shares with U+06BE, which only Urdu writes
    if (script and !urdu) {
        for (blocks) |*b| {
            for (b.rows) |row| for (row) |*c| {
                if (std.mem.indexOf(u8, c.*, "\u{06BE}") != null) c.* = try std.mem.replaceOwned(u8, a, c.*, "\u{06BE}", "\u{0647}");
            };
            if (std.mem.indexOf(u8, b.text, "\u{06BE}") != null) b.text = try std.mem.replaceOwned(u8, a, b.text, "\u{06BE}", "\u{0647}");
        }
    }
    // a Persian page writes the Extended digits; the glyphs it shares with the Arabic-Indic ones read as those
    if (persian and !urdu and !arabic) {
        for (blocks) |*b| {
            for (b.rows) |row| for (row) |*c| {
                c.* = try persianDigits(a, c.*);
            };
            b.text = try persianDigits(a, b.text);
        }
    }
    if (!arabic or persian or urdu) return;
    for (blocks) |*b| {
        for (b.rows) |row| for (row) |*c| {
            if (std.mem.indexOf(u8, c.*, "\u{06CC}") == null and std.mem.indexOf(u8, c.*, "\u{06BE}") == null) continue;
            const t = try std.mem.replaceOwned(u8, a, c.*, "\u{06CC}", "\u{064A}");
            c.* = try std.mem.replaceOwned(u8, a, t, "\u{06BE}", "\u{0647}");
        };
        if (std.mem.indexOf(u8, b.text, "\u{06CC}") == null and std.mem.indexOf(u8, b.text, "\u{06BE}") == null) continue;
        var t = try std.mem.replaceOwned(u8, a, b.text, "\u{06CC}", "\u{064A}");
        t = try std.mem.replaceOwned(u8, a, t, "\u{06BE}", "\u{0647}");
        b.text = t;
    }
}

fn isGreekLetter(cp: u21) bool {
    return (cp >= 0x0386 and cp <= 0x03CE) or (cp >= 0x1F00 and cp <= 0x1FFC);
}

fn greekMu(a: Allocator, t: []const u8) ![]const u8 {
    if (std.mem.indexOf(u8, t, "\u{00B5}") == null) return t;
    var cps: std.ArrayList(u21) = .empty;
    var view = std.unicode.Utf8View.init(t) catch return t;
    var it = view.iterator();
    while (it.nextCodepoint()) |cp| try cps.append(a, cp);
    var out: std.ArrayList(u8) = .empty;
    for (cps.items, 0..) |cp, i| {
        var c = cp;
        if (cp == 0x00B5) {
            const before = i > 0 and isGreekLetter(cps.items[i - 1]);
            const after = i + 1 < cps.items.len and isGreekLetter(cps.items[i + 1]);
            if (before or after) c = 0x03BC;
        }
        var b4: [4]u8 = undefined;
        const n = std.unicode.utf8Encode(c, &b4) catch 0;
        try out.appendSlice(a, b4[0..n]);
    }
    return out.items;
}

// A section row: one text repeated in every cell (a heading spanning the table)
fn isSectionRow(row: [][]const u8) bool {
    if (row.len < 2 or row[0].len == 0) return false;
    for (row[1..]) |c| {
        if (!std.mem.eql(u8, c, row[0])) return false;
    }
    return true;
}

// A decimal digit of a script other than Latin: the ten digits that start at each of these code points
fn isScriptDigit(cp: u21) bool {
    const zeros = [_]u21{ 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x17E0, 0x1810, 0xFF10 };
    for (zeros) |z| {
        if (cp >= z and cp <= z + 9) return true;
    }
    if (cp >= 0x1369 and cp <= 0x137B) return true; // (Ethiopic digits one to nine, tens ten to ninety)
    return false;
}

fn hasLetter(t: []const u8) bool {
    var view = std.unicode.Utf8View.init(t) catch return true;
    var it = view.iterator();
    while (it.nextCodepoint()) |cp| {
        if (isLtrCp(cp) or isRtlCp(cp)) return true;
        if ((cp >= 0x0530 and cp <= 0x058F) or (cp >= 0x0900 and cp <= 0x10FF) or (cp >= 0x1200 and cp <= 0x137F) or
            (cp >= 0x1780 and cp <= 0x17FF) or (cp >= 0x1E00 and cp <= 0x1FFF) or cp >= 0x3040) return true;
    }
    return false;
}

fn persianDigits(a: Allocator, t: []const u8) ![]const u8 {
    var out: std.ArrayList(u8) = .empty;
    var view = std.unicode.Utf8View.init(t) catch return t;
    var it = view.iterator();
    var changed = false;
    while (it.nextCodepoint()) |cp| {
        var c = cp;
        if (cp >= 0x0660 and cp <= 0x0669) {
            c = cp - 0x0660 + 0x06F0;
            changed = true;
        }
        var b4: [4]u8 = undefined;
        const n = std.unicode.utf8Encode(c, &b4) catch 0;
        try out.appendSlice(a, b4[0..n]);
    }
    return if (changed) out.items else t;
}

// panels: tall shaded boxes recovered from a scanned page's pixels (O4), read only by the OCR monospace test
const Page = struct { glyphs: []Glyph, rules: []Rule, dots: []Rule, fills: []Rule = &.{}, images: []ImageRef = &.{}, width: f32, height: f32, panels: []Rule = &.{} };

fn trimSpace(t: []const u8) []const u8 {
    var s0: usize = 0;
    var e: usize = t.len;
    while (true) {
        if (s0 < e and (t[s0] == ' ' or t[s0] == '\t')) {
            s0 += 1;
        } else if (s0 + 1 < e and t[s0] == 0xC2 and t[s0 + 1] == 0xA0) {
            s0 += 2;
        } else break;
    }
    while (true) {
        if (e > s0 and (t[e - 1] == ' ' or t[e - 1] == '\t')) {
            e -= 1;
        } else if (e >= s0 + 2 and t[e - 2] == 0xC2 and t[e - 1] == 0xA0) {
            e -= 2;
        } else break;
    }
    return t[s0..e];
}

// a glyph's own width: its advance, less positive character spacing where the producer set it
fn inkOf(g: Glyph) f32 {
    return if (g.ink >= 0) g.ink else g.w;
}

fn isBlankGlyph(t: []const u8) bool {
    return trimSpace(t).len == 0;
}

// a space found between two glyphs of a right-to-left line, carried through its reordering
const space_item: u32 = std.math.maxInt(u32);

fn itemText(text: []const u8, gl: []Glyph, k: u32) []const u8 {
    if (k == space_item) return " ";
    return glyphText(text, gl[k]);
}

fn glyphText(text: []const u8, g: Glyph) []const u8 {
    return text[g.t0 .. g.t0 + g.tn];
}

// Rows of glyphs on one baseline, split into fragments wherever the horizontal gap is wider than a word gap.
fn fragments(a: Allocator, pg: Page, page_no: u32, text: []const u8, out: *std.ArrayList(Frag)) !void {
    const gl = pg.glyphs;
    if (gl.len == 0) return;
    var page_spaces = false;
    for (gl) |g| if (isBlankGlyph(glyphText(text, g))) {
        page_spaces = true;
        break;
    };
    const idx = try a.alloc(u32, gl.len);
    for (idx, 0..) |*v, k| v.* = @intCast(k);
    const ByY = struct {
        g: []Glyph,
        fn lt(ctx: @This(), l: u32, r: u32) bool {
            const a_ = ctx.g[l];
            const b_ = ctx.g[r];
            if (@abs(a_.y - b_.y) > 0.01) return a_.y < b_.y;
            return a_.x < b_.x;
        }
    };
    std.mem.sort(u32, idx, ByY{ .g = gl }, ByY.lt);
    var rows: std.ArrayList(std.ArrayList(u32)) = .empty;
    var row_y: f32 = -1e9;
    var row_size: f32 = 0;
    for (idx) |k| {
        const g = gl[k];
        if (rows.items.len == 0 or @abs(g.y - row_y) > 0.45 * @max(row_size, g.size)) {
            try rows.append(a, .empty);
            row_y = g.y;
            row_size = g.size;
        }
        try rows.items[rows.items.len - 1].append(a, k);
        row_size = @max(row_size, g.size);
    }
    const ByX = struct {
        g: []Glyph,
        fn lt(ctx: @This(), l: u32, r: u32) bool {
            return ctx.g[l].x < ctx.g[r].x;
        }
    };
    for (rows.items) |*row| {
        std.mem.sort(u32, row.items, ByX{ .g = gl }, ByX.lt);
        const row_spaces = page_spaces;
        // a justified line: four or more word gaps wider than a column cut, all alike, between pieces of real words --
        // the spaces were stretched, there is no column
        var justified = false;
        {
            var gmin: f32 = 1e9;
            var gmax: f32 = 0;
            var ng: usize = 0;
            var rt: f32 = gl[row.items[0]].x + gl[row.items[0]].w;
            for (row.items[1..], 1..) |gk, q| {
                const gap = gl[gk].x - rt;
                rt = @max(rt, gl[gk].x + gl[gk].w);
                const em = @max(gl[row.items[q - 1]].size, gl[gk].size);
                if (gap > 1.1 * em) {
                    ng += 1;
                    gmin = @min(gmin, gap / em);
                    gmax = @max(gmax, gap / em);
                }
            }
            justified = ng >= 4 and gmax <= 1.5 * gmin and gmax < 3.0 and row.items.len >= 4 * (ng + 1) and rt - gl[row.items[0]].x >= 0.7 * pg.width;
        }
        var st: usize = 0;
        var k: usize = 1;
        var right: f32 = gl[row.items[0]].x + gl[row.items[0]].w;
        var right_ink: f32 = gl[row.items[0]].x + inkOf(gl[row.items[0]]);
        while (k <= row.items.len) : (k += 1) {
            var cut = k == row.items.len;
            if (!cut) {
                const prev = gl[row.items[k - 1]];
                const g = gl[row.items[k]];
                // (from the furthest right edge so far: a mark drawn inside its letter leaves no gap after it)
                const gap = g.x - right;
                right = @max(right, g.x + g.w);
                // the same gap from the glyphs' ink, character spacing left out (Glyph.ink)
                const gap_ink = g.x - right_ink;
                right_ink = @max(right_ink, g.x + inkOf(g));
                if (gap > 1.1 * @max(prev.size, g.size) and !justified) cut = true;
                // a producer that writes its spaces leaves no wide gap between two visible glyphs of one phrase
                // (but a CJK title letter-spaced by half an em is one phrase: "采 购 订 单")
                const cjk_pair = isNoSpaceCp(firstCp(glyphText(text, prev))) and isNoSpaceCp(firstCp(glyphText(text, g)));
                // (in a fixed-width face glyphs abut exactly and are never kerned: a visible gap between two of them is
                //  where the producer placed a second string, "Line" and "Container" 0.27 em apart -- golden_v35/y22)
                //  (a fixed-width face setting Japanese or Chinese is not on a character grid: MS Gothic, golden_v36/z18)
                const mono_pair = prev.mono and g.mono and !isNoSpaceCp(firstCp(glyphText(text, prev))) and !isNoSpaceCp(firstCp(glyphText(text, g)));
                const lim: f32 = if (cjk_pair) 0.8 else if (mono_pair) 0.2 else 0.5;
                // a right-to-left item's marker, set apart at the row's right end (digits and a stop or brackets, three
                // glyphs or fewer): it belongs to the line, whose text it hangs from
                var marker_tail = false;
                if (gap > 0.5 * @max(prev.size, g.size) and gap <= 3.5 * @max(prev.size, g.size) and row.items.len - k <= 3 and row.items.len - k >= 2) {
                    var digit = false;
                    var punct = false;
                    var only = true;
                    for (row.items[k..]) |mk| {
                        const t0 = glyphText(text, gl[mk]);
                        const c0 = firstCp(t0);
                        if (isScriptDigit(c0) or (c0 >= '0' and c0 <= '9')) digit = true else if (c0 == '.' or c0 == ')' or c0 == '(' or c0 == '[' or c0 == ']') punct = true else only = false;
                    }
                    if (digit and punct and only and isRtlCp(firstCp(glyphText(text, gl[row.items[k - 1]])))) marker_tail = true;
                }
                if (row_spaces and @max(gap, gap_ink) > lim * @max(prev.size, g.size) and !isBlankGlyph(glyphText(text, prev)) and !isBlankGlyph(glyphText(text, g))) cut = true;
                if (marker_tail) cut = false;
                // a marker in the full-width conventions ("（一）", "1．", "①") set apart from its text by a hanging indent: the
                // text it heads is the rest of the line
                if (cut and gap <= 4.0 * @max(prev.size, g.size) and k - st <= 4) {
                    var mb: [32]u8 = undefined;
                    var ml: usize = 0;
                    var wide = false;
                    var okm = true;
                    for (row.items[st..k]) |mk| {
                        const t0 = glyphText(text, gl[mk]);
                        if (t0.len == 0 or ml + t0.len + 2 > mb.len) {
                            okm = false;
                            break;
                        }
                        @memcpy(mb[ml .. ml + t0.len], t0);
                        ml += t0.len;
                        if (firstCp(t0) >= 0x2460 or firstCp(t0) == 0xB0 or firstCp(t0) == 0xBA) wide = true;
                    }
                    if (okm and wide and ml > 0) {
                        mb[ml] = ' ';
                        mb[ml + 1] = 'x';
                        if (startsListMarker(mb[0 .. ml + 2]) == ml + 1) cut = false;
                    }
                }
            }
            if (!cut) continue;
            try out.append(a, try makeFrag(a, gl, row.items[st..k], text, page_no));
            st = k;
            if (k < row.items.len) {
                right = gl[row.items[k]].x + gl[row.items[k]].w;
                right_ink = gl[row.items[k]].x + inkOf(gl[row.items[k]]);
            }
        }
    }
}

fn makeFrag(a: Allocator, gl: []Glyph, ids_in: []u32, text: []const u8, page_no: u32) !Frag {
    var kept: std.ArrayList(u32) = .empty;
    for (ids_in) |k| {
        const g = gl[k];
        if (isBlankGlyph(glyphText(text, g)) and g.w > 0) {
            var covered = false;
            for (ids_in) |o| {
                if (o == k) continue;
                const h = gl[o];
                if (isBlankGlyph(glyphText(text, h))) continue;
                const ov = @min(g.x + g.w, h.x + h.w) - @max(g.x, h.x);
                if (ov > 0.6 * g.w) {
                    covered = true;
                    break;
                }
            }
            if (covered) continue;
        }
        try kept.append(a, k);
    }
    const ids0: []u32 = try a.dupe(u32, if (kept.items.len > 0) kept.items else ids_in);
    var rtl: usize = 0;
    {
        var r0: usize = 0;
        var l0: usize = 0;
        for (ids0) |k| {
            const cp = firstCp(glyphText(text, gl[k]));
            if (isRtlCp(cp) and !isMarkCp(cp)) r0 += 1;
            if (isLtrCp(cp)) l0 += 1;
        }
        rtl = if (r0 > l0) 1 else 0;
    }
    // a right-to-left line is set from the right: each glyph's RIGHT edge is where the pen put it, and a kerned
    // alef tucked into a ra's tail has its origin right of the ra's ("al-dirasiya" read "al-darisiya")
    if (rtl == 1) {
        const ByRight = struct {
            g: []Glyph,
            fn lt(ctx: @This(), l: u32, r: u32) bool {
                return ctx.g[l].x + ctx.g[l].w < ctx.g[r].x + ctx.g[r].w;
            }
        };
        std.mem.sort(u32, ids0, ByRight{ .g = gl }, ByRight.lt);
    }
    // a combining mark sits over its letter: in the visual (left to right) order it goes right after that letter
    // on a left-to-right line and right before it on a right-to-left one, so the logical order is letter, mark
    var placed: std.ArrayList(u32) = .empty;
    {
        var marks: std.ArrayList(u32) = .empty;
        for (ids0) |k| {
            if (isMarkCp(firstCp(glyphText(text, gl[k])))) try marks.append(a, k) else try placed.append(a, k);
        }
        for (marks.items) |m| {
            const mc = gl[m].x + gl[m].w / 2;
            var at: usize = placed.items.len;
            var bd: f32 = 1e9;
            for (placed.items, 0..) |b, j| {
                // (a mark's base is a letter, never a space or a full stop a leaning mark overhangs)
                const bc = firstCp(glyphText(text, gl[b]));
                if (isMarkCp(bc) or !(isRtlCp(bc) or isLtrCp(bc))) continue;
                const g = gl[b];
                const d: f32 = if (mc >= g.x and mc <= g.x + g.w) 0 else @min(@abs(mc - g.x), @abs(mc - g.x - g.w));
                if (d < bd) {
                    bd = d;
                    at = j;
                }
            }
            if (at == placed.items.len) {
                try placed.append(a, m);
            } else if (rtl == 1) {
                try placed.insert(a, at, m);
            } else try placed.insert(a, at + 1, m);
        }
    }
    const ids: []u32 = placed.items;
    rtl = 0;
    var ltr: usize = 0;
    var sizes: f32 = 0;
    var nb: usize = 0;
    var ni: usize = 0;
    var nm: usize = 0;
    var x0: f32 = 1e9;
    var x1: f32 = -1e9;
    var base: f32 = 0;
    var maxsize: f32 = 0;
    for (ids) |k| {
        const g = gl[k];
        const cp = firstCp(glyphText(text, g));
        if (isRtlCp(cp)) rtl += 1;
        if (isLtrCp(cp)) ltr += 1;
        sizes += g.size;
        if (g.bold) nb += 1;
        if (g.italic) ni += 1;
        if (g.mono) nm += 1;
        const gt = glyphText(text, g);
        if (!isBlankGlyph(gt)) {
            x0 = @min(x0, g.x);
            x1 = @max(x1, g.x + g.w);
        }
        if (g.size >= maxsize) {
            maxsize = g.size;
            base = g.y;
        }
    }
    const size = sizes / @as(f32, @floatFromInt(ids.len));
    // the visual order, then the logical order for a right-to-left line
    var order = try a.dupe(u32, ids);
    var in_ltr: []bool = &.{};
    if (rtl > ltr) {
        var vis: std.ArrayList(u32) = .empty;
        var right: f32 = -1e9;
        var pvk: ?u32 = null;
        // a mark stands over the letter whose extent holds it, set against the letter's own edge: it goes just before
        // that letter in the left-to-right order, and so just after it once the line is turned to read from the right
        // (a damma over the right edge of a letter sorted between that letter and the next, and read on the wrong one)
        var ids_re: std.ArrayList(u32) = .empty;
        {
            var base_for = try a.alloc(?usize, ids.len);
            for (ids, 0..) |k, q| {
                base_for[q] = null;
                const g = gl[k];
                if (!isMarkCp(firstCp(glyphText(text, g)))) continue;
                // (the glyph whose left edge the mark stands on -- HarfBuzz anchors a mark at its base's origin)
                var best: f32 = 0.35 * g.size;
                for (ids, 0..) |bk, bq| {
                    const bg = gl[bk];
                    if (isMarkCp(firstCp(glyphText(text, bg)))) continue;
                    const dd = @abs(g.x - bg.x);
                    if (dd < best) {
                        best = dd;
                        base_for[q] = bq;
                    }
                }
            }
            for (ids, 0..) |k, q| {
                if (isMarkCp(firstCp(glyphText(text, gl[k]))) and base_for[q] != null) continue;
                for (ids, 0..) |mk, mq| {
                    if (base_for[mq]) |bq| {
                        if (bq == q) try ids_re.append(a, mk);
                    }
                }
                try ids_re.append(a, k);
            }
        }
        for (ids_re.items) |k| {
            const g = gl[k];
            const is_mark = isMarkCp(firstCp(glyphText(text, g)));
            if (pvk) |pk| {
                const pv = gl[pk];
                const gap = g.x - right;
                if (!is_mark and gap > 0.2 * @max(pv.size, g.size) and !isBlankGlyph(glyphText(text, pv)) and !isBlankGlyph(glyphText(text, g))) {
                    // the space goes before the marks placed ahead of this letter: they belong to it
                    var at = vis.items.len;
                    while (at > 0 and vis.items[at - 1] != space_item and isMarkCp(firstCp(glyphText(text, gl[vis.items[at - 1]])))) at -= 1;
                    try vis.insert(a, at, space_item);
                }
            }
            try vis.append(a, k);
            if (!is_mark) {
                right = @max(right, g.x + g.w);
                pvk = k;
            }
        }
        order = vis.items;
        std.mem.reverse(u32, order);
        in_ltr = try a.alloc(bool, order.len);
        @memset(in_ltr, false);
        // runs of left-to-right letters and digits inside it read left to right again
        var k: usize = 0;
        while (k < order.len) {
            const cp = firstCp(itemText(text, gl, order[k]));
            if (isLtrCp(cp) or isDigitCp(cp)) {
                var e = k;
                while (e + 1 < order.len) {
                    const c2 = firstCp(itemText(text, gl, order[e + 1]));
                    const strong = isLtrCp(c2) or isDigitCp(c2);
                    const inner = c2 == '.' or c2 == ',' or c2 == '-' or c2 == ':' or c2 == '/';
                    const c3: u21 = if (e + 2 < order.len) firstCp(itemText(text, gl, order[e + 2])) else 0;
                    if (strong or (inner and (isLtrCp(c3) or isDigitCp(c3)))) {
                        e += 1;
                    } else if (c2 == ' ' and e + 2 < order.len and (isLtrCp(firstCp(itemText(text, gl, order[e + 2]))))) {
                        e += 1;
                    } else break;
                }
                std.mem.reverse(u32, order[k .. e + 1]);
                for (k..e + 1) |q| in_ltr[q] = true;
                k = e + 1;
            } else k += 1;
        }
    }
    // (a fixed-width face is not code when it sets Japanese or Chinese: MS Gothic and SimSun are monospaced by design)
    var cjk_line = false;
    for (ids) |k| {
        if (firstCp(glyphText(text, gl[k])) >= 0x3000) cjk_line = true;
    }
    const mono = nm * 2 > ids.len and !cjk_line;
    var space_gap: f32 = 0.2 * size;
    {
        var has_space = false;
        var gaps: std.ArrayList(f32) = .empty;
        for (ids, 0..) |k, j| {
            const t0 = glyphText(text, gl[k]);
            if (isBlankGlyph(t0)) has_space = true;
            if (j == 0) continue;
            const pv = gl[ids[j - 1]];
            if (isBlankGlyph(glyphText(text, pv)) or isBlankGlyph(t0)) continue;
            try gaps.append(a, gl[k].x - (pv.x + pv.w));
        }
        if (has_space and gaps.items.len >= 3) {
            std.mem.sort(f32, gaps.items, {}, std.sort.asc(f32));
            const lg = gaps.items[gaps.items.len / 2];
            if (lg > 0.05 * size) space_gap = @max(space_gap, 2.0 * lg + 0.1 * size);
        }
    }
    var buf: std.ArrayList(u8) = .empty;
    var prev: ?Glyph = null;
    var lead_bold: usize = 0;
    var all_bold = true;
    for (order) |k| {
        if (k != space_item and rtl <= ltr) {
            const gk = gl[k];
            if (!isBlankGlyph(glyphText(text, gk))) {
                if (all_bold and !gk.bold and buf.items.len >= 3) lead_bold = trimSpace(buf.items).len + (buf.items.len - std.mem.trimLeft(u8, buf.items, " ").len);
                if (!gk.bold) all_bold = false;
            }
        }
        if (k == space_item) {
            if (buf.items.len > 0 and buf.items[buf.items.len - 1] != ' ') try buf.append(a, ' ');
            continue;
        }
        const g = gl[k];
        const t = glyphText(text, g);
        if (rtl > ltr) {
            const qi_raw = std.mem.indexOfScalar(u32, order, k) orelse 0;
            // (a glyph whose text is an ActualText already reads logically: mirroring it would undo that)
            const qi = if (g.actual) in_ltr.len else qi_raw;
            const mirrored: ?[]const u8 = if (qi < in_ltr.len and !in_ltr[qi] and eq(t, "\u{00AB}")) "\u{00BB}" else if (qi < in_ltr.len and !in_ltr[qi] and eq(t, "\u{00BB}")) "\u{00AB}" else if (qi < in_ltr.len and !in_ltr[qi] and eq(t, "\u{2039}")) "\u{203A}" else if (qi < in_ltr.len and !in_ltr[qi] and eq(t, "\u{203A}")) "\u{2039}" else if (qi < in_ltr.len and !in_ltr[qi] and t.len == 1) switch (t[0]) {
                '(' => ")",
                ')' => "(",
                '[' => "]",
                ']' => "[",
                '{' => "}",
                '}' => "{",
                '<' => ">",
                '>' => "<",
                else => null,
            } else null;
            if (mirrored) |m| {
                try buf.appendSlice(a, m);
            } else if (!(isBlankGlyph(t) and buf.items.len > 0 and buf.items[buf.items.len - 1] == ' ')) try buf.appendSlice(a, t);
            prev = g;
            continue;
        }
        const g_mark = isMarkCp(firstCp(t));
        if (prev != null and g_mark) {
            // (a mark joins its letter: no space before it, and the next gap is measured from the letter)
            try buf.appendSlice(a, t);
            continue;
        }
        if (prev) |pv| {
            const gap = if (rtl > ltr) pv.x - (g.x + g.w) else g.x - (pv.x + pv.w);
            const last_space = buf.items.len > 0 and buf.items[buf.items.len - 1] == ' ';
            if (mono) {
                // code: every missing column is a space (and a gap of less than a column, off the grid, is a second
                //  string placed apart: one space)
                const cw = 0.6 * g.size;
                if (gap > 0.2 * g.size) try buf.appendNTimes(a, ' ', @intFromFloat(@max(1, @min(40, @round(gap / cw)))));
            } else if (gap > space_gap and !last_space and !(t.len > 0 and t[0] == ' ')) {
                // (between two glyphs of a no-space script a gap is a space only when it is wide: full-width
                //  punctuation and justification open gaps that are not word breaks)
                const cjk = isNoSpaceCp(lastCp(buf.items)) and isNoSpaceCp(firstCp(t));
                // (but a list marker set apart from its text by a visible gap is followed by a space: "１． 価格",
                //  where "（1）網口" set close stays as it is)
                const marker_gap = cjk and gap > 0.2 * g.size and buf.items.len <= 12 and blk: {
                    const probe = std.mem.concat(a, u8, &.{ buf.items, " x" }) catch break :blk false;
                    break :blk startsListMarker(probe) == buf.items.len + 1;
                };
                if (!cjk or gap > 0.6 * g.size or marker_gap) try buf.append(a, ' ');
            }
        }
        if (mono or !(t.len == 1 and t[0] == ' ' and buf.items.len > 0 and buf.items[buf.items.len - 1] == ' ')) try buf.appendSlice(a, t);
        prev = g;
    }
    var trimmed: []const u8 = trimSpace(buf.items);
    // a CJK title letter-spaced wide ("御 見 積 書"): single characters of a script without spaces, three or more,
    // each set apart by one space, are one word
    {
        var ok = true;
        var n: usize = 0;
        var singles: usize = 0;
        var it_toks = std.mem.splitScalar(u8, trimmed, ' ');
        while (it_toks.next()) |tok| {
            n += 1;
            const cl = std.unicode.utf8ByteSequenceLength(if (tok.len > 0) tok[0] else 0) catch 0;
            if (tok.len > 0 and cl == tok.len) singles += 1;
            // (a title in large type may keep a word whole among its spaced letters: the spacing is not even)
            if (tok.len == 0 or !isNoSpaceCp(firstCp(tok)) or (cl != tok.len and !(size >= 18 and trimmed.len <= 30))) ok = false;
        }
        if (ok and n >= 3 or (ok and n == 2 and singles >= 1 and size >= 18 and trimmed.len <= 30)) {
            var joined: std.ArrayList(u8) = .empty;
            for (trimmed) |c| {
                if (c != ' ') try joined.append(a, c);
            }
            trimmed = joined.items;
        }
    }
    // a no-break space is a space here (MuPDF writes every space of an HTML text as one)
    if (std.mem.indexOf(u8, trimmed, "\xC2\xA0") != null) {
        var nbs: std.ArrayList(u8) = .empty;
        var q: usize = 0;
        while (q < trimmed.len) {
            if (q + 1 < trimmed.len and trimmed[q] == 0xC2 and trimmed[q + 1] == 0xA0) {
                try nbs.append(a, ' ');
                q += 2;
            } else {
                try nbs.append(a, trimmed[q]);
                q += 1;
            }
        }
        trimmed = nbs.items;
    }
    if (rtl > 0) trimmed = try arabicLogical(a, trimmed);
    return .{
        .page = page_no,
        .x0 = x0,
        .x1 = x1,
        .base = base,
        .y0 = base - 0.8 * maxsize,
        .y1 = base + 0.25 * maxsize,
        .size = size,
        .bold = nb * 2 > ids.len,
        .mono = mono,
        .italic = ni * 2 > ids.len,
        .lead_bold = if (lead_bold > 0 and lead_bold < trimmed.len and nb * 2 <= ids.len) @min(lead_bold, trimmed.len) else 0,
        .text = trimmed,
    };
}

// A table: a region boxed by ruling lines that holds several fragments on several rows. Cells come from the rulings.
const TableOut = struct { x0: f32, y0: f32, x1: f32, y1: f32, rows: [][][]const u8, size: f32, cols: [][2]f32 = &.{}, ruled: bool = false };

fn clusterVals(a: Allocator, vals: []f32, tol: f32) ![]f32 {
    std.mem.sort(f32, vals, {}, std.sort.asc(f32));
    var out: std.ArrayList(f32) = .empty;
    for (vals) |v| {
        if (out.items.len == 0 or v - out.items[out.items.len - 1] > tol) try out.append(a, v);
    }
    return out.items;
}

fn findTables(a: Allocator, frags: []Frag, rules: []Rule, tables: *std.ArrayList(TableOut)) !void {
    if (rules.len < 4) return;
    // connected groups of rulings (touching within 3 pt)
    const n = rules.len;
    const grp = try a.alloc(u32, n);
    for (grp, 0..) |*g, k| g.* = @intCast(k);
    const Find = struct {
        fn f(gp: []u32, x: u32) u32 {
            var r = x;
            while (gp[r] != r) r = gp[r];
            return r;
        }
    };
    for (0..n) |i| {
        for (i + 1..n) |j| {
            const r1 = rules[i];
            const r2 = rules[j];
            if (r1.x0 - 3 <= r2.x1 and r2.x0 - 3 <= r1.x1 and r1.y0 - 3 <= r2.y1 and r2.y0 - 3 <= r1.y1) {
                const ri = Find.f(grp, @intCast(i));
                const rj = Find.f(grp, @intCast(j));
                if (ri != rj) grp[ri] = rj;
            }
        }
    }
    var done = try a.alloc(bool, n);
    @memset(done, false);
    for (0..n) |i| {
        const root = Find.f(grp, @intCast(i));
        if (done[root]) continue;
        done[root] = true;
        var xs: std.ArrayList(f32) = .empty;
        var ys: std.ArrayList(f32) = .empty;
        var bx0: f32 = 1e9;
        var by0: f32 = 1e9;
        var bx1: f32 = -1e9;
        var by1: f32 = -1e9;
        for (0..n) |j| {
            if (Find.f(grp, @intCast(j)) != root) continue;
            const r = rules[j];
            bx0 = @min(bx0, r.x0);
            by0 = @min(by0, r.y0);
            bx1 = @max(bx1, r.x1);
            by1 = @max(by1, r.y1);
            if (r.x1 - r.x0 <= 2.5) try xs.append(a, (r.x0 + r.x1) / 2) else try ys.append(a, (r.y0 + r.y1) / 2);
        }
        var cx = try clusterVals(a, xs.items, 3);
        const cy = try clusterVals(a, ys.items, 3);
        if (cx.len < 3 or cy.len < 3) continue; // at least 2 x 2 cells
        // a grid with no outer verticals (a statement ruled between its columns only, its rows' bottom borders running
        // the table's full width): the first and last columns lie outside the outermost verticals, bounded by the
        // horizontal rules' ends
        {
            var lo = false;
            var hi = false;
            for (frags) |f| {
                const mx = (f.x0 + f.x1) / 2;
                const my = (f.y0 + f.y1) / 2;
                if (f.text.len == 0 or my <= by0 or my >= by1) continue;
                if (mx > bx0 and mx < cx[0] - 3 and cx[0] - bx0 > 8) lo = true;
                if (mx < bx1 and mx > cx[cx.len - 1] + 3 and bx1 - cx[cx.len - 1] > 8) hi = true;
            }
            if (lo or hi) {
                var ext = try a.alloc(f32, cx.len + @as(usize, @intFromBool(lo)) + @as(usize, @intFromBool(hi)));
                var q: usize = 0;
                if (lo) {
                    ext[q] = bx0;
                    q += 1;
                }
                @memcpy(ext[q .. q + cx.len], cx);
                q += cx.len;
                if (hi) ext[q] = bx1;
                cx = ext;
            }
        }
        // the fragments inside
        var inside: usize = 0;
        for (frags) |f| {
            const mx = (f.x0 + f.x1) / 2;
            const my = (f.y0 + f.y1) / 2;
            if (mx > bx0 and mx < bx1 and my > by0 and my < by1) inside += 1;
        }
        if (inside < 3) continue;
        const nr = cy.len - 1;
        const nc = cx.len - 1;
        var rows = try a.alloc([][]const u8, nr);
        var cells = try a.alloc(std.ArrayList(u8), nr * nc);
        for (cells) |*c| c.* = .empty;
        var size: f32 = 0;
        for (frags) |*f| {
            const mx = (f.x0 + f.x1) / 2;
            const my = (f.y0 + f.y1) / 2;
            if (!(mx > bx0 and mx < bx1 and my > by0 and my < by1)) continue;
            var ri: usize = 0;
            while (ri + 1 < cy.len and my > cy[ri + 1]) ri += 1;
            var ci: usize = 0;
            while (ci + 1 < cx.len and mx > cx[ci + 1]) ci += 1;
            if (ri >= nr or ci >= nc) continue;
            const c = &cells[ri * nc + ci];
            if (c.items.len > 0) try c.append(a, ' ');
            try c.appendSlice(a, f.text);
            f.table = @intCast(tables.items.len);
            size = @max(size, f.size);
        }
        // which internal boundaries carry a ruling
        const hasH = struct {
            fn f(rs: []Rule, rt: u32, gp: []u32, y: f32, x: f32) bool {
                for (rs, 0..) |r, j| {
                    if (Find.f(gp, @intCast(j)) != rt) continue;
                    if (r.y1 - r.y0 > 2.5) continue;
                    if (@abs((r.y0 + r.y1) / 2 - y) <= 3 and r.x0 - 1 <= x and r.x1 + 1 >= x) return true;
                }
                return false;
            }
        }.f;
        const hasV = struct {
            fn f(rs: []Rule, rt: u32, gp: []u32, x: f32, y: f32) bool {
                for (rs, 0..) |r, j| {
                    if (Find.f(gp, @intCast(j)) != rt) continue;
                    if (r.x1 - r.x0 > 2.5) continue;
                    if (@abs((r.x0 + r.x1) / 2 - x) <= 3 and r.y0 - 1 <= y and r.y1 + 1 >= y) return true;
                }
                return false;
            }
        }.f;
        const cg = try a.alloc(u32, nr * nc);
        for (cg, 0..) |*g, k| g.* = @intCast(k);
        for (0..nr) |ri| for (0..nc) |ci| {
            const mx = (cx[ci] + cx[ci + 1]) / 2;
            const my = (cy[ri] + cy[ri + 1]) / 2;
            if (ri + 1 < nr and !hasH(rules, root, grp, cy[ri + 1], mx)) {
                const r1 = Find.f(cg, @intCast(ri * nc + ci));
                const r2 = Find.f(cg, @intCast((ri + 1) * nc + ci));
                if (r1 != r2) cg[r1] = r2;
            }
            if (ci + 1 < nc and !hasV(rules, root, grp, cx[ci + 1], my)) {
                const r1 = Find.f(cg, @intCast(ri * nc + ci));
                const r2 = Find.f(cg, @intCast(ri * nc + ci + 1));
                if (r1 != r2) cg[r1] = r2;
            }
        };
        // a merged cell's text is the text of whichever of its pieces holds some
        const gtext = try a.alloc([]const u8, nr * nc);
        for (gtext) |*g| g.* = "";
        for (0..nr * nc) |k| {
            const r = Find.f(cg, @intCast(k));
            if (gtext[r].len == 0 and cells[k].items.len > 0) gtext[r] = cells[k].items;
        }
        for (0..nr) |ri| {
            rows[ri] = try a.alloc([]const u8, nc);
            for (0..nc) |ci| {
                const k = ri * nc + ci;
                rows[ri][ci] = if (cells[k].items.len > 0) cells[k].items else gtext[Find.f(cg, @intCast(k))];
            }
        }
        // a grid ruled between its columns but not between its body rows holds several rows in one grid row: when
        // three baselines or more run across it and most carry cells in two columns or more, each is a row
        // (a quotation's items, "1 2 3 4 5" stacked in one cell before)
        {
            const tix: i32 = @intCast(tables.items.len);
            var out_rows: std.ArrayList([][]const u8) = .empty;
            for (0..nr) |ri| {
                var bases: std.ArrayList(f32) = .empty;
                for (frags) |f| {
                    if (f.table != tix or f.text.len == 0) continue;
                    const my = (f.y0 + f.y1) / 2;
                    if (my <= cy[ri] or my >= cy[ri + 1]) continue;
                    var seen = false;
                    for (bases.items) |bb| {
                        if (@abs(bb - f.base) <= 0.3 * f.size) seen = true;
                    }
                    if (!seen) try bases.append(a, f.base);
                }
                var split = false;
                if (bases.items.len >= 3) {
                    var wide: usize = 0;
                    for (bases.items) |bb| {
                        var cols_on = try a.alloc(bool, nc);
                        @memset(cols_on, false);
                        for (frags) |f| {
                            if (f.table != tix or f.text.len == 0 or @abs(f.base - bb) > 0.3 * f.size) continue;
                            const my = (f.y0 + f.y1) / 2;
                            if (my <= cy[ri] or my >= cy[ri + 1]) continue;
                            const mx = (f.x0 + f.x1) / 2;
                            var ci: usize = 0;
                            while (ci + 1 < cx.len and mx > cx[ci + 1]) ci += 1;
                            if (ci < nc) cols_on[ci] = true;
                        }
                        var nn: usize = 0;
                        for (cols_on) |o| {
                            if (o) nn += 1;
                        }
                        // (a row fills most columns; a wrapped cell's second line fills one or two)
                        if (nn >= 2 and nn * 10 >= nc * 6) wide += 1;
                    }
                    // (and only for a grid row far taller than the grid's others -- the body of a grid ruled between
                    //  its columns but not its rows; in a grid ruled under every row, the rows are of a height)
                    const hts = try a.alloc(f32, nr);
                    for (0..nr) |q| hts[q] = cy[q + 1] - cy[q];
                    std.mem.sort(f32, hts, {}, std.sort.asc(f32));
                    const med_h = hts[nr / 2];
                    split = wide + 1 >= bases.items.len and cy[ri + 1] - cy[ri] >= 2.5 * med_h;
                }
                if (!split) {
                    try out_rows.append(a, rows[ri]);
                    continue;
                }
                std.mem.sort(f32, bases.items, {}, std.sort.asc(f32));
                for (bases.items) |bb| {
                    var sub = try a.alloc(std.ArrayList(u8), nc);
                    for (sub) |*c| c.* = .empty;
                    for (frags) |f| {
                        if (f.table != tix or f.text.len == 0 or @abs(f.base - bb) > 0.3 * f.size) continue;
                        const my = (f.y0 + f.y1) / 2;
                        if (my <= cy[ri] or my >= cy[ri + 1]) continue;
                        const mx = (f.x0 + f.x1) / 2;
                        var ci: usize = 0;
                        while (ci + 1 < cx.len and mx > cx[ci + 1]) ci += 1;
                        if (ci >= nc) continue;
                        if (sub[ci].items.len > 0) try sub[ci].append(a, ' ');
                        try sub[ci].appendSlice(a, f.text);
                    }
                    var row = try a.alloc([]const u8, nc);
                    for (sub, 0..) |c, ci| row[ci] = c.items;
                    try out_rows.append(a, row);
                }
            }
            rows = out_rows.items;
        }
        var bands = try a.alloc([2]f32, nc);
        for (0..nc) |ci| bands[ci] = .{ cx[ci], cx[ci + 1] };
        // the table ends at its last horizontal rule: column rules running on below it frame rows the grid
        // does not hold (a timetable ruled only in its header), which another table may take
        const tbot = @min(by1, cy[cy.len - 1] + 1);
        try tables.append(a, .{ .x0 = bx0, .y0 = by0, .x1 = bx1, .y1 = tbot, .rows = rows, .size = size, .cols = bands, .ruled = true });
    }
}

// A table ruled only between its rows: a ladder of four or more horizontal rules of one width, each gap a row
// (so a cell of two lines, or a cell centred across two columns, stays in its row). The columns are read off the
// rows that hold the most cells; a cell that crosses a column boundary spans the columns it covers and repeats
// its text in each. A row above the first rule whose cells fall in two columns or more is the header.
fn findLadderTables(a: Allocator, frags: []Frag, rules: []Rule, tables: *std.ArrayList(TableOut)) ![]u32 {
    var released: std.ArrayList(u32) = .empty;
    var segs: std.ArrayList(Rule) = .empty;
    for (rules) |r| {
        if (r.y1 - r.y0 <= 2.5 and r.x1 - r.x0 > 2.5) try segs.append(a, r);
    }
    if (segs.items.len < 4) return &.{};
    const BySeg = struct {
        fn lt(_: void, l: Rule, r: Rule) bool {
            if (@abs(l.y0 - r.y0) > 1) return l.y0 < r.y0;
            return l.x0 < r.x0;
        }
    };
    std.mem.sort(Rule, segs.items, {}, BySeg.lt);
    // (a row's rule drawn as one segment per cell, end to end, is one rule)
    var hs: std.ArrayList(Rule) = .empty;
    for (segs.items) |r| {
        if (hs.items.len > 0) {
            const l = &hs.items[hs.items.len - 1];
            if (@abs(l.y0 - r.y0) <= 1 and r.x0 <= l.x1 + 2 and r.x0 >= l.x0) {
                l.x1 = @max(l.x1, r.x1);
                l.y1 = @max(l.y1, r.y1);
                continue;
            }
        }
        try hs.append(a, r);
    }
    {
        var k: usize = 0;
        while (k < hs.items.len) {
            if (hs.items[k].x1 - hs.items[k].x0 < 60) _ = hs.orderedRemove(k) else k += 1;
        }
    }
    if (hs.items.len < 3) return &.{};
    const used = try a.alloc(bool, hs.items.len);
    @memset(used, false);
    for (hs.items, 0..) |r0, h0| {
        if (used[h0]) continue;
        var ys: std.ArrayList(f32) = .empty;
        var yi: std.ArrayList(usize) = .empty;
        try ys.append(a, (r0.y0 + r0.y1) / 2);
        try yi.append(a, h0);
        used[h0] = true;
        for (hs.items[h0 + 1 ..], h0 + 1..) |r, j| {
            if (used[j]) continue;
            if (@abs(r.x0 - r0.x0) > 3 or @abs(r.x1 - r0.x1) > 3) continue;
            const y = (r.y0 + r.y1) / 2;
            const dy = y - ys.items[ys.items.len - 1];
            if (dy < 3) { // (a double rule)
                used[j] = true;
                continue;
            }
            if (dy > 60) break;
            try ys.append(a, y);
            try yi.append(a, j);
            used[j] = true;
        }
        if (ys.items.len < 3) continue;
        const lx0 = r0.x0;
        const lx1 = r0.x1;
        // (three rules make two rows: a table only under a bold header just above the first -- three or more cells)
        if (ys.items.len == 3) {
            var nbold: usize = 0;
            for (frags) |g| {
                const cx = (g.x0 + g.x1) / 2;
                if (g.text.len == 0 or !g.bold or cx < lx0 or cx > lx1 or g.y1 > ys.items[0] + 1 or g.y1 < ys.items[0] - 3 * g.size) continue;
                nbold += 1;
            }
            if (nbold < 3) continue;
        }
        var msz: f32 = 0;
        // a section row drawn with no rule under it shares its band with the row below: a lone bold label over a
        // line of cells is split from it at the gap between them ("Eritrograma" over "Hemácias 4,21 ...")
        {
            var bk: usize = 0;
            while (bk + 1 < ys.items.len) : (bk += 1) {
                const y0 = ys.items[bk];
                const y1 = ys.items[bk + 1];
                var top_base: f32 = 1e9;
                for (frags) |g| {
                    const cx = (g.x0 + g.x1) / 2;
                    const cy = (g.y0 + g.y1) / 2;
                    if (g.text.len == 0 or cx < lx0 or cx > lx1 or cy < y0 or cy > y1) continue;
                    top_base = @min(top_base, g.base);
                }
                if (top_base > 1e8) continue;
                var n_top: usize = 0;
                var top_bold = true;
                var top_y1: f32 = -1e9;
                var n_low: usize = 0;
                var low_y0: f32 = 1e9;
                for (frags) |g| {
                    const cx = (g.x0 + g.x1) / 2;
                    const cy = (g.y0 + g.y1) / 2;
                    if (g.text.len == 0 or cx < lx0 or cx > lx1 or cy < y0 or cy > y1) continue;
                    if (@abs(g.base - top_base) <= 0.3 * g.size) {
                        n_top += 1;
                        if (!g.bold) top_bold = false;
                        top_y1 = @max(top_y1, g.y1);
                    } else {
                        n_low += 1;
                        low_y0 = @min(low_y0, g.y0);
                    }
                }
                if (n_top == 1 and top_bold and n_low >= 2 and low_y0 > top_y1) {
                    try ys.insert(a, bk + 1, (top_y1 + low_y0) / 2);
                    try yi.insert(a, bk + 1, std.math.maxInt(usize)); // (no rule of the page)
                    bk += 1;
                }
            }
        }
        // a heading's underline is not a row rule, nor is the next table's top rule: a band holding one cell, all
        // bold or set larger than the cells (or set further apart than the rows), is a heading -- the ladder is the
        // first run of three bands or more without one, and the rules after it go back for the next table
        {
            const nb0 = ys.items.len - 1;
            const gaps = try a.alloc(f32, nb0);
            for (gaps, 0..) |*g, k| g.* = ys.items[k + 1] - ys.items[k];
            std.mem.sort(f32, gaps, {}, std.sort.asc(f32));
            const med = gaps[gaps.len / 2];
            var sizes: std.ArrayList(f32) = .empty;
            for (frags) |g| {
                const cx = (g.x0 + g.x1) / 2;
                const cy = (g.y0 + g.y1) / 2;
                if (g.text.len > 0 and cx >= lx0 and cx <= lx1 and cy > ys.items[0] and cy < ys.items[nb0]) try sizes.append(a, g.size);
            }
            if (sizes.items.len == 0) continue;
            std.mem.sort(f32, sizes.items, {}, std.sort.asc(f32));
            msz = sizes.items[sizes.items.len / 2];
            const head = try a.alloc(bool, nb0);
            for (0..nb0) |bk| {
                var n: usize = 0;
                var spans: usize = 0;
                var sx0: f32 = 1e9;
                var sx1: f32 = -1e9;
                var all_bold = true;
                var big = true;
                for (frags) |g| {
                    const cx = (g.x0 + g.x1) / 2;
                    const cy = (g.y0 + g.y1) / 2;
                    if (g.text.len == 0 or cx < lx0 or cx > lx1 or cy < ys.items[bk] or cy > ys.items[bk + 1]) continue;
                    n += 1;
                    if (g.x0 > sx1 + 0.3 * g.size or g.x1 < sx0 - 0.3 * g.size) spans += 1;
                    sx0 = @min(sx0, g.x0);
                    sx1 = @max(sx1, g.x1);
                    if (!g.bold) all_bold = false;
                    if (g.size < 1.1 * msz) big = false;
                }
                // (a bold section row of the cells' size, at the rows' own spacing, is a row: "ATIVO")
                const hgt = ys.items[bk + 1] - ys.items[bk];
                head[bk] = n > 0 and spans <= 1 and ((all_bold and hgt > 1.1 * med) or big or hgt > 1.3 * med);
                // (a tall band whose top line is a lone bold line at the table's left edge holds the NEXT table's
                //  heading over its header row: the ladder breaks there)
                if (!head[bk] and n > 1 and ys.items[bk + 1] - ys.items[bk] > 1.5 * med) {
                    var top_base: f32 = 1e9;
                    for (frags) |g| {
                        const cx = (g.x0 + g.x1) / 2;
                        const cy = (g.y0 + g.y1) / 2;
                        if (g.text.len == 0 or cx < lx0 or cx > lx1 or cy < ys.items[bk] or cy > ys.items[bk + 1]) continue;
                        top_base = @min(top_base, g.base);
                    }
                    var tn: usize = 0;
                    var t_ok = true;
                    var lower = false;
                    for (frags) |g| {
                        const cx = (g.x0 + g.x1) / 2;
                        const cy = (g.y0 + g.y1) / 2;
                        if (g.text.len == 0 or cx < lx0 or cx > lx1 or cy < ys.items[bk] or cy > ys.items[bk + 1]) continue;
                        if (@abs(g.base - top_base) <= 0.3 * g.size) {
                            tn += 1;
                            if (!(g.bold or g.size >= 1.1 * msz) or g.x0 > lx0 + 1.5 * g.size) t_ok = false;
                        } else lower = true;
                    }
                    if (tn == 1 and t_ok and lower) head[bk] = true;
                }
                if (n == 0 and (bk == 0 or bk + 1 == nb0)) head[bk] = true;
            }
            var rs: usize = 0;
            var re: usize = 0;
            var found = false;
            var bk: usize = 0;
            while (bk < nb0) {
                if (head[bk]) {
                    bk += 1;
                    continue;
                }
                var be = bk;
                while (be < nb0 and !head[be]) be += 1;
                if (be - bk >= (if (nb0 == 2) @as(usize, 2) else 3)) {
                    rs = bk;
                    re = be;
                    found = true;
                    break;
                }
                bk = be;
            }
            if (!found) continue;
            // (the rules below the run are free for a ladder of their own)
            for (yi.items[re + 1 ..]) |ri| {
                if (ri < used.len) used[ri] = false;
            }
            ys.items = ys.items[rs .. re + 1];
            // a zebra table's last row, unshaded, has no edge below it: the line just under the last edge, its
            // cells in two columns or more and no further than a row, is a row of the table
            {
                const ylast = ys.items[ys.items.len - 1];
                var lo: f32 = 1e9;
                var hi: f32 = -1e9;
                var pieces: std.ArrayList([2]f32) = .empty;
                for (frags) |g| {
                    const cx = (g.x0 + g.x1) / 2;
                    if (g.text.len == 0 or g.table >= 0 or cx < lx0 or cx > lx1) continue;
                    if (g.y0 < ylast or g.y0 > ylast + 0.6 * med) continue;
                    lo = @min(lo, g.y0);
                    hi = @max(hi, g.y1);
                    try pieces.append(a, .{ g.x0, g.x1 });
                }
                if (pieces.items.len >= 2 and hi - ylast <= 1.2 * med) {
                    const ByX0 = struct {
                        fn lt(_: void, l: [2]f32, r: [2]f32) bool {
                            return l[0] < r[0];
                        }
                    };
                    std.mem.sort([2]f32, pieces.items, {}, ByX0.lt);
                    var n_sp: usize = 1;
                    var end = pieces.items[0][1];
                    for (pieces.items[1..]) |pc| {
                        if (pc[0] > end + 2) n_sp += 1;
                        end = @max(end, pc[1]);
                    }
                    // (and nothing runs on right under it: a row, not the first line of a paragraph)
                    var follows = false;
                    for (frags) |g| {
                        const cx = (g.x0 + g.x1) / 2;
                        if (g.text.len == 0 or cx < lx0 or cx > lx1) continue;
                        if (g.y0 > hi and g.y0 < hi + 0.3 * med) follows = true;
                    }
                    if (n_sp >= 2 and !follows) try ys.append(a, hi + 2);
                }
            }
        }
        const nb = ys.items.len - 1;
        // the fragments of each row band; none may belong to a table already
        var bands = try a.alloc(std.ArrayList(u32), nb + 1); // band 0: a header above the first rule
        for (bands) |*b| b.* = .empty;
        // (a table found earlier without lines that runs across the ladder's edge mixes its rows with text beside it
        //  -- a timetable and the sidebar next to it: it gives way, and its text outside is read again)
        {
            var hit: std.ArrayList(usize) = .empty;
            for (frags) |f| {
                if (f.text.len == 0 or f.table < 0) continue;
                const cx = (f.x0 + f.x1) / 2;
                const cy = (f.y0 + f.y1) / 2;
                if (cx < lx0 or cx > lx1 or cy < ys.items[0] or cy > ys.items[nb]) continue;
                const ti: usize = @intCast(f.table);
                if (std.mem.indexOfScalar(usize, hit.items, ti) == null) try hit.append(a, ti);
            }
            // (and a table read line by line inside a ladder whose rows are nearly all of several lines -- cells of two
            //  lines beside cells centred between them -- gives way: the rules say where each row ends)
            var tall_rows = false;
            var clean = true; // (no band could be two rows merged by a missing rule)
            var nb_ne: usize = 0;
            {
                var nb_multi: usize = 0;
                // (the height of a row of one line: the lines of a taller band set closer than that are the wrapped
                //  lines of its cells, not rows a missing rule has merged)
                var one_h: std.ArrayList(f32) = .empty;
                for (0..nb) |bk| {
                    var b0: f32 = 1e9;
                    var b1: f32 = -1e9;
                    for (frags) |g| {
                        const cx = (g.x0 + g.x1) / 2;
                        const cy = (g.y0 + g.y1) / 2;
                        if (g.text.len == 0 or cx < lx0 or cx > lx1 or cy < ys.items[bk] or cy > ys.items[bk + 1]) continue;
                        b0 = @min(b0, g.base);
                        b1 = @max(b1, g.base);
                    }
                    if (b1 >= b0 and b1 - b0 < 1.0) try one_h.append(a, ys.items[bk + 1] - ys.items[bk]);
                }
                var med_one: f32 = 0;
                if (one_h.items.len >= 3) {
                    std.mem.sort(f32, one_h.items, {}, std.sort.asc(f32));
                    med_one = one_h.items[one_h.items.len / 2];
                }
                for (0..nb) |bk| {
                    var bases: std.ArrayList(f32) = .empty;
                    for (frags) |g| {
                        const cx = (g.x0 + g.x1) / 2;
                        const cy = (g.y0 + g.y1) / 2;
                        if (g.text.len == 0 or cx < lx0 or cx > lx1 or cy < ys.items[bk] or cy > ys.items[bk + 1]) continue;
                        var seen = false;
                        for (bases.items) |bb| {
                            if (@abs(bb - g.base) <= 0.3 * g.size) seen = true;
                        }
                        if (!seen) try bases.append(a, g.base);
                    }
                    if (bases.items.len == 0) continue;
                    nb_ne += 1;
                    // (a row of TALL cells beside SHORT ones: the lines of each cell, its fragments overlapping in x
                    //  -- two rows merged by a missing rule have two lines in every cell)
                    var minl: usize = 99;
                    var maxl: usize = 0;
                    for (frags) |g| {
                        const cx = (g.x0 + g.x1) / 2;
                        const cy = (g.y0 + g.y1) / 2;
                        if (g.text.len == 0 or cx < lx0 or cx > lx1 or cy < ys.items[bk] or cy > ys.items[bk + 1]) continue;
                        var nl: usize = 0;
                        for (frags) |h2| {
                            const hx = (h2.x0 + h2.x1) / 2;
                            const hy = (h2.y0 + h2.y1) / 2;
                            if (h2.text.len == 0 or hx < lx0 or hx > lx1 or hy < ys.items[bk] or hy > ys.items[bk + 1]) continue;
                            if (h2.x0 < g.x1 and h2.x1 > g.x0) nl += 1;
                        }
                        minl = @min(minl, nl);
                        maxl = @max(maxl, nl);
                    }
                    if (bases.items.len >= 2 and minl == 1 and maxl >= 2) nb_multi += 1;
                    if (bases.items.len >= 2 and !(minl == 1 and maxl >= 2)) {
                        var lo: f32 = 1e9;
                        var hi: f32 = -1e9;
                        for (bases.items) |bb| {
                            lo = @min(lo, bb);
                            hi = @max(hi, bb);
                        }
                        const pitch = (hi - lo) / @as(f32, @floatFromInt(bases.items.len - 1));
                        // (and padding stands round the band ONCE: rows merged by a missing rule each carry their own, inside the pitch)
                        const slack = (ys.items[bk + 1] - ys.items[bk]) - pitch * @as(f32, @floatFromInt(bases.items.len));
                        if (!(med_one > 0 and pitch < 0.85 * med_one and slack >= 0.15 * pitch)) clean = false;
                    }
                }
                tall_rows = nb_ne >= 3 and nb_multi * 4 >= nb_ne * 3;
            }
            // (all or nothing: a table that keeps its place makes the ladder give way, and then none is dissolved)
            var gives = try a.alloc(bool, hit.items.len);
            var all_give = true;
            for (hit.items, 0..) |ti, hk| {
                const t = tables.items[ti];
                const inside = t.x0 >= lx0 - 5 and t.x1 <= lx1 + 5 and t.y0 >= ys.items[0] - 3 * msz and t.y1 <= ys.items[nb] + 3;
                gives[hk] = true;
                // (or a clean ladder holding more rows than the table read inside it: its header and first
                //  section rows were left out)
                if (t.ruled or !(t.x0 < lx0 - 2 * msz or t.x1 > lx1 + 2 * msz or (tall_rows and inside and t.rows.len > nb) or (clean and inside and t.rows.len + 1 < nb_ne))) gives[hk] = false;
                // (a table that holds the ladder whole and adds ONE column to its left, mostly empty: the labels of row groups
                //  -- "Mlimani" centred beside its three stations -- which the ladder's own edge would cut off)
                if (gives[hk] and !t.ruled and t.cols.len >= 3 and t.cols[0][1] <= lx0 + 2 and t.cols[1][0] >= lx0 - 3 and t.y0 <= ys.items[0] + 3 and t.y1 >= ys.items[nb] - 3 and t.rows.len > nb) {
                    var filled: usize = 0;
                    for (t.rows[1..]) |row| {
                        if (row.len > 0 and row[0].len > 0) filled += 1;
                    }
                    // (and the label column is walled off from the ladder by a rule down its whole height)
                    var wall: f32 = 0;
                    for (rules) |vr| {
                        if (vr.x1 - vr.x0 <= 2.5 and @abs((vr.x0 + vr.x1) / 2 - lx0) <= 3) wall += @min(vr.y1, ys.items[nb]) - @max(vr.y0, ys.items[0]);
                    }
                    if (filled * 2 <= t.rows.len - 1 and wall >= 0.8 * (ys.items[nb] - ys.items[0])) gives[hk] = false;
                }
                // (two tables side by side, read as one: its header is the same header twice, and it is split later)
                if (t.rows.len > 0 and t.rows[0].len >= 4 and t.rows[0].len % 2 == 0) {
                    const h = t.rows[0].len / 2;
                    var twice = true;
                    for (0..h) |q| {
                        if (!eq(t.rows[0][q], t.rows[0][q + h])) twice = false;
                    }
                    if (twice) gives[hk] = false;
                }
                if (!gives[hk]) all_give = false;
            }
            for (hit.items) |ti| {
                if (!all_give) break;
                tables.items[ti].rows = &.{};
                for (frags, 0..) |*f, fk| {
                    if (f.table == @as(i32, @intCast(ti))) {
                        f.table = -1;
                        try released.append(a, @intCast(fk));
                    }
                }
            }
        }
        var clash = false;
        var above: std.ArrayList(u32) = .empty;
        for (frags, 0..) |f, k| {
            if (f.text.len == 0) continue;
            const cx = (f.x0 + f.x1) / 2;
            const cy = (f.y0 + f.y1) / 2;
            if (cx < lx0 or cx > lx1) continue;
            if (cy > ys.items[0] and cy < ys.items[nb]) {
                if (f.table >= 0) clash = true;
                var bi: usize = 0;
                while (bi + 1 < nb and cy > ys.items[bi + 1]) bi += 1;
                try bands[bi + 1].append(a, @intCast(k));
            } else if (cy < ys.items[0] and f.y1 <= ys.items[0] + 1 and f.base > ys.items[0] - 4.5 * f.size and f.table < 0 and f.size <= 1.1 * msz) {
                try above.append(a, @intCast(k));
            }
        }
        if (clash) continue;
        // (the header's line nearest the rule, then the narrow lines just above it -- a group label over some
        //  columns, never a caption or prose running across the table)
        {
            const ByBaseDesc = struct {
                f: []Frag,
                fn lt(ctx: @This(), l: u32, r: u32) bool {
                    return ctx.f[l].base > ctx.f[r].base;
                }
            };
            std.mem.sort(u32, above.items, ByBaseDesc{ .f = frags }, ByBaseDesc.lt);
            var low_base: f32 = 1e9;
            var lines: usize = 0;
            for (above.items) |k| {
                const f = frags[k];
                if (f.base > ys.items[0] - 2.2 * f.size) {
                    // (a table's title over it starts at its edge and runs across columns: not a header cell)
                    if (f.x0 < lx0 + f.size and f.x1 - f.x0 > 0.4 * (lx1 - lx0)) continue;
                    if (low_base > 1e8 or f.base < low_base - 0.3 * f.size) lines += 1;
                    low_base = @min(low_base, f.base);
                    try bands[0].append(a, k);
                    continue;
                }
                if (low_base > 1e8) break;
                if (f.x0 < lx0 + f.size) break; // (a line at the table's left edge above its header is a title)
                const new_line = f.base < low_base - 0.3 * f.size;
                if (new_line and (f.base < low_base - 1.6 * f.size or lines >= 3)) break;
                if (f.x1 - f.x0 > 0.4 * (lx1 - lx0)) break;
                if (new_line) lines += 1;
                low_base = @min(low_base, f.base);
                try bands[0].append(a, k);
            }
        }
        // the cells of a band: fragments that overlap across x merge into one cell
        const Span = struct { x0: f32, x1: f32 };
        var spans = try a.alloc([]Span, nb + 1);
        var maxc: usize = 0;
        var nonempty: usize = 0;
        for (bands, 0..) |b, bi| {
            var sp: std.ArrayList(Span) = .empty;
            const ByX = struct {
                f: []Frag,
                fn lt(ctx: @This(), l: u32, r: u32) bool {
                    return ctx.f[l].x0 < ctx.f[r].x0;
                }
            };
            std.mem.sort(u32, b.items, ByX{ .f = frags }, ByX.lt);
            for (b.items) |k| {
                const f = frags[k];
                if (sp.items.len > 0 and f.x0 <= sp.items[sp.items.len - 1].x1 + 0.3 * f.size) {
                    sp.items[sp.items.len - 1].x1 = @max(sp.items[sp.items.len - 1].x1, f.x1);
                } else try sp.append(a, .{ .x0 = f.x0, .x1 = f.x1 });
            }
            spans[bi] = sp.items;
            if (bi > 0) {
                if (sp.items.len > 0) nonempty += 1;
                maxc = @max(maxc, sp.items.len);
            }
        }
        if (maxc < 2 or nonempty * 4 < nb * 3) continue;
        // the columns: from the body rows holding the most cells
        var full: usize = 0;
        var cols = try a.alloc(Span, maxc);
        for (cols) |*c| c.* = .{ .x0 = 1e9, .x1 = -1e9 };
        for (spans[1..]) |sp| {
            if (sp.len != maxc) continue;
            full += 1;
            for (sp, 0..) |c, ci| {
                cols[ci].x0 = @min(cols[ci].x0, c.x0);
                cols[ci].x1 = @max(cols[ci].x1, c.x1);
            }
        }
        // (no body row fills every column -- a statement's debit and credit are never both in one row: the header
        //  row holding the most cells gives the columns, when nearly every body cell falls in one of them)
        if (full < 2 or full * 5 < nonempty * 2) {
            var wi: ?usize = null;
            for (spans, 0..) |sp, bi| {
                if (sp.len >= 3 and (wi == null or sp.len > spans[wi.?].len)) wi = bi;
            }
            const w = wi orelse continue;
            if (w > 1) continue; // (the header: above the first rule or in the first band)
            const ws = spans[w];
            var hb = try a.alloc(f32, ws.len + 1);
            hb[0] = lx0;
            hb[ws.len] = lx1;
            for (1..ws.len) |ci| hb[ci] = (ws[ci - 1].x1 + ws[ci].x0) / 2;
            var fit: usize = 0;
            var all: usize = 0;
            for (spans, 0..) |sp, bi| {
                if (bi == w or sp.len < 2) continue;
                for (sp) |c| {
                    all += 1;
                    var crosses: usize = 0;
                    for (1..ws.len) |ci| {
                        if (c.x0 < hb[ci] and c.x1 > hb[ci]) crosses += 1;
                    }
                    if (crosses == 0) fit += 1;
                }
            }
            if (all < 6 or fit * 10 < all * 9) continue;
            maxc = ws.len;
            cols = try a.alloc(Span, maxc);
            for (ws, 0..) |c, ci| cols[ci] = c;
            // (each column widened to the body cells centred in it: a long concept runs past its short header)
            for (spans, 0..) |sp, bi| {
                if (bi == w or sp.len < 2) continue;
                for (sp) |c| {
                    const cx = (c.x0 + c.x1) / 2;
                    for (0..maxc) |ci| {
                        if (cx >= hb[ci] and cx < hb[ci + 1]) {
                            cols[ci].x0 = @min(cols[ci].x0, c.x0);
                            cols[ci].x1 = @max(cols[ci].x1, c.x1);
                        }
                    }
                }
            }
        }
        var ok = true;
        for (cols[1..], 1..) |c, ci| {
            if (c.x0 <= cols[ci - 1].x1) ok = false;
        }
        if (!ok) continue;
        var bounds = try a.alloc(f32, maxc + 1);
        bounds[0] = lx0;
        bounds[maxc] = lx1;
        for (1..maxc) |ci| bounds[ci] = (cols[ci - 1].x1 + cols[ci].x0) / 2;
        // a header above the first rule only when its cells fall in two columns or more
        const take_head = spans[0].len >= 2 and spans[0].len <= maxc;
        var rows: std.ArrayList([][]const u8) = .empty;
        var size: f32 = 0;
        var ty0 = ys.items[0];
        const tix: i32 = @intCast(tables.items.len);
        var first_row = true;
        for (bands, 0..) |b, bi| {
            if (b.items.len == 0 or (bi == 0 and !take_head)) continue;
            const is_first = first_row;
            first_row = false;
            var cells = try a.alloc(std.ArrayList(u8), maxc);
            for (cells) |*c| c.* = .empty;
            // top to bottom, then left to right
            const ByYX = struct {
                f: []Frag,
                fn lt(ctx: @This(), l: u32, r: u32) bool {
                    if (@abs(ctx.f[l].base - ctx.f[r].base) > 0.3 * ctx.f[l].size) return ctx.f[l].base < ctx.f[r].base;
                    return ctx.f[l].x0 < ctx.f[r].x0;
                }
            };
            std.mem.sort(u32, b.items, ByYX{ .f = frags }, ByYX.lt);
            if (is_first) {
                var grouped = false;
                for (b.items) |k| {
                    const f = frags[k];
                    var ncov: usize = 0;
                    for (0..maxc) |ci| {
                        if (!(f.x1 <= bounds[ci] or f.x0 >= bounds[ci + 1])) ncov += 1;
                    }
                    if (ncov < 2 or ncov >= maxc) continue;
                    for (b.items) |k2| {
                        const g = frags[k2];
                        if (k2 != k and g.base > f.base + 0.5 * f.size and g.x0 < f.x1 and g.x1 > f.x0) grouped = true;
                    }
                }
                if (grouped) {
                    var grp = try a.alloc(std.ArrayList(u8), maxc);
                    var own = try a.alloc(std.ArrayList(u8), maxc);
                    for (grp) |*c| c.* = .empty;
                    for (own) |*c| c.* = .empty;
                    for (b.items) |k| {
                        const f = &frags[k];
                        var ncov: usize = 0;
                        for (0..maxc) |ci| {
                            if (!(f.x1 <= bounds[ci] or f.x0 >= bounds[ci + 1])) ncov += 1;
                        }
                        for (0..maxc) |ci| {
                            if (f.x1 <= bounds[ci] or f.x0 >= bounds[ci + 1]) continue;
                            const c = if (ncov >= 2) &grp[ci] else &own[ci];
                            if (c.items.len > 0) try c.append(a, ' ');
                            try c.appendSlice(a, f.text);
                        }
                        f.table = tix;
                        size = @max(size, f.size);
                        ty0 = @min(ty0, f.y0);
                    }
                    var row1 = try a.alloc([]const u8, maxc);
                    var row2 = try a.alloc([]const u8, maxc);
                    for (0..maxc) |ci| {
                        row1[ci] = if (grp[ci].items.len > 0) grp[ci].items else own[ci].items;
                        row2[ci] = own[ci].items;
                    }
                    try rows.append(a, row1);
                    try rows.append(a, row2);
                    continue;
                }
            }
            // (a section row is a label: a lone figure, "(22,500)", is a cell of its column)
            const lettered = blk2: {
                for (b.items) |k| {
                    if (hasLetter(frags[k].text)) break :blk2 true;
                }
                break :blk2 false;
            };
            const section = spans[bi].len == 1 and lettered and blk: {
                const sp = spans[bi][0];
                var ncov: usize = 0;
                for (0..maxc) |ci| {
                    if (!(sp.x1 <= bounds[ci] or sp.x0 >= bounds[ci + 1])) ncov += 1;
                }
                // (or a lone bold label, every other cell of the row empty: "Hemogram")
                var all_bold = true;
                for (b.items) |k| {
                    if (!frags[k].bold) all_bold = false;
                }
                break :blk ncov >= 2 or (all_bold and maxc >= 2);
            };
            for (b.items) |k| {
                const f = &frags[k];
                for (0..maxc) |ci| {
                    if (!section and (f.x1 <= bounds[ci] or f.x0 >= bounds[ci + 1])) continue;
                    const c = &cells[ci];
                    if (c.items.len > 0) try c.append(a, ' ');
                    try c.appendSlice(a, f.text);
                }
                f.table = tix;
                size = @max(size, f.size);
                if (bi == 0) ty0 = @min(ty0, f.y0);
            }
            var row = try a.alloc([]const u8, maxc);
            for (cells, 0..) |c, ci| row[ci] = c.items;
            try rows.append(a, row);
        }
        var cb = try a.alloc([2]f32, maxc);
        for (0..maxc) |ci| cb[ci] = .{ bounds[ci], bounds[ci + 1] };
        try tables.append(a, .{ .x0 = lx0, .y0 = ty0, .x1 = lx1, .y1 = ys.items[nb], .rows = rows.items, .size = size, .cols = cb });
    }
    return released.items;
}

// The filled rectangles of a page joined row by row: a row's background painted one cell at a time, end to end at
// the same height, is one band
fn mergeFillRows(a: Allocator, fills: []Rule) ![]Rule {
    const xs = try a.dupe(Rule, fills);
    const ByYX = struct {
        fn lt(_: void, l: Rule, r: Rule) bool {
            if (@abs(l.y0 - r.y0) > 1) return l.y0 < r.y0;
            return l.x0 < r.x0;
        }
    };
    std.mem.sort(Rule, xs, {}, ByYX.lt);
    var out: std.ArrayList(Rule) = .empty;
    for (xs) |r| {
        if (out.items.len > 0) {
            const l = &out.items[out.items.len - 1];
            if (@abs(l.y0 - r.y0) <= 1 and @abs(l.y1 - r.y1) <= 1 and r.x0 <= l.x1 + 2 and r.x0 >= l.x0) {
                l.x1 = @max(l.x1, r.x1);
                continue;
            }
        }
        try out.append(a, r);
    }
    return out.items;
}

// A header whose cells wrap: the table's first two rows are the two lines of the same header row -- the first holds
// the upper line of only some cells (the others, set on one line, sit low), the second has every cell and continues
// each of those with a bracket ("SGK işçi payı" over "(%14)"). They are one row.
fn mergeWrappedHeader(a: Allocator, tables: []TableOut) void {
    for (tables) |*t| {
        if (t.rows.len < 3) continue;
        const r0 = t.rows[0];
        const r1 = t.rows[1];
        if (r0.len != r1.len or r0.len < 3) continue;
        var up: usize = 0;
        var ok = true;
        for (r0, r1) |c0, c1| {
            if (c1.len == 0) ok = false;
            if (c0.len == 0) continue;
            up += 1;
            if (!(c1.len > 0 and c1[0] == '(')) ok = false;
        }
        if (!ok or up == 0 or up * 2 > r0.len) continue;
        for (r0, 0..) |c0, ci| {
            if (c0.len > 0) {
                const joined = std.mem.concat(a, u8, &.{ c0, " ", r1[ci] }) catch continue;
                r1[ci] = joined;
            }
        }
        t.rows = t.rows[1..];
    }
}

// A first column of row-group labels: each label is set centred beside the rows it spans, so it stands on the middle
// row of its group (odd groups of three or more); the group is the rows around it, and the label repeats in each. The
// groups tile the body from its first row, so each one's size follows from where its label stands. A last row that
// holds a label and a figure with empty cells between is a total, its label spanning them.
fn fillLabelColumns(tables: []TableOut) void {
    for (tables) |*t| {
        const n = t.rows.len;
        if (n < 5 or t.cols.len < 3) continue;
        var ok = true;
        for (t.rows) |row| {
            if (row.len != t.cols.len) ok = false;
        }
        if (!ok) continue;
        // (the body: rows 1.. with a middle column filled in every row but a total)
        var last = n; // one past the group rows
        if (t.rows[n - 1][0].len > 0 and t.rows[n - 1][1].len == 0 and t.rows[n - 1][t.cols.len - 1].len > 0) last = n - 1;
        var s: usize = 1;
        var nlab: usize = 0;
        var q: usize = 1;
        while (q < last) : (q += 1) {
            if (t.rows[q][0].len == 0) continue;
            nlab += 1;
            if (q < s) {
                ok = false;
                break;
            }
            const g = 2 * (q - s) + 1;
            if (g < 3 or s + g > last) {
                ok = false;
                break;
            }
            // (every row of the group has its other cells, and none of them a label of its own)
            for (s..s + g) |r| {
                if (r != q and t.rows[r][0].len > 0) ok = false;
                if (t.rows[r][1].len == 0) ok = false;
            }
            if (!ok) break;
            s += g;
        }
        if (!ok or nlab < 2 or s != last) continue;
        // (fill: each group takes its label)
        var gs: usize = 1;
        var qq: usize = 1;
        while (qq < last) : (qq += 1) {
            if (t.rows[qq][0].len == 0) continue;
            const g = 2 * (qq - gs) + 1;
            const lab = t.rows[qq][0];
            for (gs..gs + g) |r| t.rows[r][0] = lab;
            gs += g;
            qq = gs - 1;
        }
        if (last < n) {
            const row = t.rows[n - 1];
            for (1..t.cols.len - 1) |c| row[c] = row[0];
        }
    }
}

// A group label over some of a table's columns, set just above its header ("Wymagania" centred over "min." and
// "maks."): the header becomes two rows -- the label over the columns it covers, the header cell itself elsewhere --
// with the old header row under it.
fn groupHeaders(a: Allocator, frags: []Frag, tables: *std.ArrayList(TableOut)) !void {
    for (tables.items, 0..) |*t, ti| {
        if (t.rows.len < 2 or t.cols.len < 3 or t.rows[0].len != t.cols.len) continue;
        const n = t.cols.len;
        var lab = try a.alloc([]const u8, n);
        for (lab) |*l| l.* = "";
        var found: std.ArrayList(usize) = .empty;
        for (frags, 0..) |f, k| {
            if (f.text.len == 0 or f.table >= 0) continue;
            if (f.y1 > t.y0 + 1 or f.y1 < t.y0 - 1.8 * f.size) continue;
            if (f.size > 1.1 * t.size or f.x1 - f.x0 > 0.6 * (t.x1 - t.x0)) continue;
            // (a label of a few words inside the table's width, never a caption starting at its edge)
            if (proseWords(f.text) > 4 or f.x0 < t.x0 + f.size or f.x1 > t.x1 - f.size) continue;
            // (a caption is centred on the whole table; a group label on its own columns)
            if (@abs((f.x0 + f.x1) / 2 - (t.x0 + t.x1) / 2) < 0.1 * (t.x1 - t.x0)) continue;
            var c0: usize = n;
            var c1: usize = 0;
            for (t.cols, 0..) |c, ci| {
                if (f.x1 > c[0] and f.x0 < c[1]) {
                    c0 = @min(c0, ci);
                    c1 = ci;
                }
            }
            if (c0 >= n or c1 == c0 or c1 - c0 + 1 >= n) continue;
            // (centred over the columns it covers, as a group label is; a caption starts at the table's edge)
            const mid = (t.cols[c0][0] + t.cols[c1][1]) / 2;
            const w = t.cols[c1][1] - t.cols[c0][0];
            if (@abs((f.x0 + f.x1) / 2 - mid) > 0.15 * w) continue;
            for (c0..c1 + 1) |ci| lab[ci] = f.text;
            try found.append(a, k);
        }
        if (found.items.len == 0) continue;
        var top = try a.alloc([]const u8, n);
        for (0..n) |ci| top[ci] = if (lab[ci].len > 0) lab[ci] else t.rows[0][ci];
        var rows = try a.alloc([][]const u8, t.rows.len + 1);
        rows[0] = top;
        @memcpy(rows[1..], t.rows);
        t.rows = rows;
        for (found.items) |k| {
            frags[k].table = @intCast(ti);
            t.y0 = @min(t.y0, frags[k].y0);
        }
    }
}

// A table drawn WITHOUT lines: at least three consecutive rows, each holding two or more fragments, whose
// fragments fall into the same columns (the empty vertical bands they leave), and whose cells are short --
// mostly three words or fewer, which is what tells a table from two or three columns of prose.
// Words of running text, counting two characters as a word in scripts written without spaces
fn proseWords(t: []const u8) usize {
    var n = wordCount(t);
    var view = std.unicode.Utf8View.init(t) catch return n;
    var it = view.iterator();
    var ns: usize = 0;
    while (it.nextCodepoint()) |cp| {
        if (isNoSpaceCp(cp)) ns += 1;
    }
    n += ns / 2;
    return n;
}

fn wordCount(t: []const u8) usize {
    var n: usize = 0;
    var in_word = false;
    for (t) |c| {
        if (c == ' ') {
            in_word = false;
        } else if (!in_word) {
            in_word = true;
            n += 1;
        }
    }
    return n;
}

fn findAlignedTables(a: Allocator, frags: []Frag, rules: []Rule, tables: *std.ArrayList(TableOut)) !void {
    // a vertical rule between two columns of text -- tall, with text close on both sides -- separates them: the
    // text beside it is read for tables one side at a time, so two columns' wrapped lines never pair into rows
    var seps: std.ArrayList(Rule) = .empty;
    for (rules) |r| {
        if (r.x1 - r.x0 > 2.5 or r.y1 - r.y0 < 100) continue;
        const x = (r.x0 + r.x1) / 2;
        var left = false;
        var right = false;
        for (frags) |f| {
            if (f.text.len == 0 or f.y1 < r.y0 or f.y0 > r.y1) continue;
            if (f.x1 <= x and x - f.x1 < 3 * f.size) left = true;
            if (f.x0 >= x and f.x0 - x < 3 * f.size) right = true;
        }
        if (left and right) try seps.append(a, r);
    }
    // a numbered list of phrases set beside a table with no rule between them (a recipe's steps beside its ingredients):
    // the list's left edge is the boundary, over the rows the list and the table share
    {
        var used_y: std.ArrayList(f32) = .empty;
        for (frags) |g| {
            if (g.table >= 0 or g.text.len == 0 or startsListMarker(g.text) == 0 or proseWords(g.text) < 5) continue;
            // (the run of lines at this edge, one under another: its start, its end, and the steps in it)
            var start_y = g.y0;
            var moved = true;
            while (moved) {
                moved = false;
                for (frags) |h| {
                    if (h.table >= 0 or h.text.len == 0 or h.x0 < g.x0 - 2 or h.x0 > g.x0 + 3.5 * g.size) continue;
                    if (h.y0 < start_y - 0.1 and start_y - h.y1 <= 1.5 * g.size) {
                        start_y = h.y0;
                        moved = true;
                    }
                }
            }
            var seen = false;
            for (used_y.items) |uy| {
                if (@abs(uy - start_y) < 1) seen = true;
            }
            if (seen) continue;
            var n: usize = 0;
            const y0: f32 = start_y;
            var y1: f32 = start_y + 0.5 * g.size; // (inside the first line, whose end the loop then finds)
            moved = true;
            while (moved) {
                moved = false;
                for (frags) |h| {
                    if (h.table >= 0 or h.text.len == 0 or h.x0 < g.x0 - 2 or h.x0 > g.x0 + 3.5 * g.size) continue;
                    if (h.y0 > y1 + 0.1 and h.y0 - y1 <= 1.5 * g.size) {
                        y1 = h.y1;
                        moved = true;
                    }
                }
            }
            y1 = @max(y1, g.y1);
            for (frags) |h| {
                if (h.table >= 0 or h.text.len == 0 or startsListMarker(h.text) == 0 or proseWords(h.text) < 5 or @abs(h.x0 - g.x0) > 2) continue;
                if (h.y0 >= y0 - 1 and h.y1 <= y1 + 1) n += 1;
            }
            if (n < 3) continue;
            try used_y.append(a, start_y);
            const x = g.x0 - 0.8 * g.size;
            // the text of the table beside it: left of the boundary, within the list's rows, and the rows that go on
            var lefts: usize = 0;
            var grew = true;
            var ya = y0;
            var yb = y1 + 2.5 * g.size;
            while (grew) {
                grew = false;
                for (frags) |h| {
                    if (h.table >= 0 or h.text.len == 0 or (h.x0 + h.x1) / 2 >= x or x - h.x1 > 8 * h.size) continue;
                    if (h.y1 > ya - 0.3 * h.size and h.y0 < yb + 0.3 * h.size) {
                        if (h.y0 < ya - 0.1) {
                            ya = h.y0;
                            grew = true;
                        }
                        if (h.y1 > yb) {
                            yb = h.y1 + 1.6 * h.size;
                            grew = true;
                        }
                    }
                }
            }
            // (the table beside the list: three rows or more of two cells or more -- a column of plain text is not one)
            var multi: usize = 0;
            for (frags, 0..) |h, hk| {
                if (h.table >= 0 or h.text.len == 0 or (h.x0 + h.x1) / 2 >= x or h.y0 < ya - 1 or h.y1 > yb) continue;
                lefts += 1;
                // (counted once per row: at its leftmost cell)
                var first = true;
                var other = false;
                for (frags, 0..) |o, ok_| {
                    if (ok_ == hk or o.table >= 0 or o.text.len == 0 or (o.x0 + o.x1) / 2 >= x or @abs(o.base - h.base) > 0.3 * h.size) continue;
                    other = true;
                    if (o.x0 < h.x0) first = false;
                }
                if (first and other) multi += 1;
            }
            // (a clean boundary: no line of the region crosses it)
            // (and the right side holds nothing but the list: every line there starts at the list's own edge)
            var crossing = false;
            for (frags) |h| {
                if (h.table >= 0 or h.text.len == 0 or h.y0 < ya - 1 or h.y1 > yb) continue;
                if (h.x0 < x and h.x1 > x) crossing = true;
                if (h.x0 >= x and (h.x0 < g.x0 - 2 or h.x0 > g.x0 + 3.5 * g.size)) crossing = true;
            }
            if (lefts >= 4 and multi >= 3 and !crossing and yb - ya <= (y1 - y0) + 6 * g.size) try seps.append(a, .{ .x0 = x, .x1 = x, .y0 = ya, .y1 = yb });
        }
    }
    const gutter_start = seps.items.len;
    // a page set in two text columns: the gutter between them bounds the tables in each (a journal's Table 1 in the left
    // column and Table 2 in the right), over the rows from the nearest line that crosses it above to the nearest below
    {
        const Cl = struct { x0: f32, n: usize, maxx1: f32, miny: f32, maxy: f32 };
        var cls: std.ArrayList(Cl) = .empty;
        var pw: f32 = 0;
        var ph: f32 = 0;
        for (frags) |f| {
            pw = @max(pw, f.x1);
            ph = @max(ph, f.y1);
        }
        for (frags) |f| {
            if (f.table >= 0 or f.text.len == 0) continue;
            if (f.x1 - f.x0 < 0.18 * pw or wordCount(f.text) < 5) continue;
            // (not the running header or footer: it spans the gutter)
            if (f.y0 < 0.08 * ph or f.y1 > 0.93 * ph) continue;
            var hit = false;
            for (cls.items) |*c| {
                if (@abs(c.x0 - f.x0) <= 2) {
                    c.n += 1;
                    c.maxx1 = @max(c.maxx1, f.x1);
                    c.miny = @min(c.miny, f.y0);
                    c.maxy = @max(c.maxy, f.y1);
                    hit = true;
                }
            }
            if (!hit) try cls.append(a, .{ .x0 = f.x0, .n = 1, .maxx1 = f.x1, .miny = f.y0, .maxy = f.y1 });
        }
        var ai: ?usize = null;
        for (cls.items, 0..) |c, k| {
            if (c.n >= 8 and (ai == null or c.x0 < cls.items[ai.?].x0)) ai = k;
        }
        if (ai) |ak| {
            const A = cls.items[ak];
            for (cls.items) |B| {
                if (B.n < 8 or B.x0 < A.maxx1 + 6 or B.x0 - A.x0 < 0.25 * pw) continue;
                const gx = (A.maxx1 + B.x0) / 2;
                const top = @min(A.miny, B.miny);
                const bot = @max(A.maxy, B.maxy);
                // (the two columns run side by side down the page: their lines overlap over most of their length --
                //  a short column of news beside a long one with a table under it is not a two-column page)
                if ((@min(A.maxy, B.maxy) - @max(A.miny, B.miny)) < 0.45 * (bot - top)) continue;
                var ya: f32 = 0;
                var yb: f32 = 1e9;
                var inside = false;
                for (frags) |f| {
                    // (the gutter band itself is empty: a cell standing in it belongs to a table across both columns)
                    if (f.table >= 0 or f.text.len == 0 or !(f.x1 > A.maxx1 + 1 and f.x0 < B.x0 - 1)) continue;
                    if (f.y1 <= top + 0.5) ya = @max(ya, f.y1) else if (f.y0 >= bot - 0.5) yb = @min(yb, f.y0) else inside = true;
                }
                if (!inside) {
                    try seps.append(a, .{ .x0 = gx, .x1 = gx, .y0 = ya, .y1 = yb });
                    break;
                }
            }
        }
    }
    if (seps.items.len == 0) return findAlignedTablesIn(a, frags, rules, -1e9, 1e9, tables);
    const held = std.math.maxInt(i32) - 1;
    const inBand = struct {
        fn f(ss: []Rule, g: Frag) ?usize {
            const cy = (g.y0 + g.y1) / 2;
            for (ss, 0..) |r, k| {
                if (cy >= r.y0 and cy <= r.y1) return k;
            }
            return null;
        }
    }.f;
    for (frags) |*f| {
        if (f.table < 0 and inBand(seps.items, f.*) != null) f.table = held;
    }
    try findAlignedTablesIn(a, frags, rules, -1e9, 1e9, tables);
    for (seps.items, 0..) |r, si| {
        const x = (r.x0 + r.x1) / 2;
        const n0 = tables.items.len;
        for ([_]bool{ true, false }) |left_side| {
            // (only that side's text beside the rule: everything else free is held out of this reading)
            const out_held = std.math.maxInt(i32) - 2;
            for (frags) |*f| {
                if (f.table < 0) f.table = out_held;
            }
            for (frags) |*f| {
                if (f.table != held) continue;
                const cx = (f.x0 + f.x1) / 2;
                if ((inBand(seps.items, f.*) orelse 99999) == si and (cx < x) == left_side) f.table = -1;
            }
            try findAlignedTablesIn(a, frags, rules, -1e9, 1e9, tables);
            for (frags) |*f| {
                if (f.table < 0 and inBand(seps.items, f.*) != null) f.table = held;
                if (f.table < 0 or f.table == out_held) f.table = -1;
            }
        }
        // a gutter that cut ONE table in two: the halves are the same rows (same top, same foot, as many rows), so the
        // gutter fell between two of its columns -- the text of both is read again as one
        if (si >= gutter_start and tables.items.len == n0 + 2) {
            const t1 = tables.items[n0];
            const t2 = tables.items[n0 + 1];
            if ((@abs(t1.y0 - t2.y0) < 2 and @abs(t1.y1 - t2.y1) < 2 and t1.rows.len == t2.rows.len) or (@abs(t1.y1 - t2.y1) < 2.5 and @abs(t1.y0 - t2.y0) < 30)) {
                var rel: std.ArrayList(u32) = .empty;
                for (frags, 0..) |*f, fk| {
                    if (f.table == @as(i32, @intCast(n0)) or f.table == @as(i32, @intCast(n0 + 1))) {
                        f.table = -1;
                        try rel.append(a, @intCast(fk));
                    }
                }
                tables.items[n0].rows = &.{};
                tables.items[n0 + 1].rows = &.{};
                const out_held2 = std.math.maxInt(i32) - 3;
                // (the whole band is read again, the lines of a two-level header with the rest -- as one pass would have)
                for (frags, 0..) |*f, fk| {
                    if (f.table < 0 and std.mem.indexOfScalar(u32, rel.items, @intCast(fk)) == null and (inBand(seps.items, f.*) orelse 99999) != si) f.table = out_held2;
                }
                try findAlignedTablesIn(a, frags, rules, -1e9, 1e9, tables);
                for (frags) |*f| {
                    if (f.table == out_held2) f.table = -1;
                }
            }
        }
    }
    for (frags) |*f| {
        if (f.table == held) f.table = -1;
    }
}

// Three baseline rows that are one table row: the lines of one or more two-line cells above and below, and one-line
// cells centred between them in other columns
fn tallTriple(frags: []Frag, rows: [][]u32, q: usize) bool {
    if (!(q + 2 < rows.len and rows[q].len >= 1 and rows[q].len == rows[q + 2].len and rows[q].len <= 3 and rows[q + 1].len >= 1)) return false;
    const mid = rows[q + 1];
    for (rows[q], rows[q + 2]) |uk, dk| {
        const up = frags[uk];
        const dn = frags[dk];
        // (a body cell: a two-line HEADER cell is gathered by the header band, and merged here it joined the
        //  table above)
        if (!(@abs(up.x0 - dn.x0) <= 1.0 and dn.base - up.base <= 1.6 * up.size and @abs(up.size - dn.size) <= 0.05 * up.size and !up.bold and !dn.bold)) return false;
        for (mid) |mk| {
            const g = frags[mk];
            if (!(g.base > up.base + 0.2 * up.size and g.base < dn.base - 0.2 * up.size)) return false;
            if (g.x1 > @min(up.x0, dn.x0) - 1 and g.x0 < @max(up.x1, dn.x1) + 1) return false; // not in a tall cell's column
        }
    }
    return true;
}

fn findAlignedTablesIn(a: Allocator, frags: []Frag, rules: []Rule, lane0: f32, lane1: f32, tables: *std.ArrayList(TableOut)) !void {
    // rows: fragments outside any table, grouped by baseline
    var idx: std.ArrayList(u32) = .empty;
    for (frags, 0..) |f, k| {
        const cxm = (f.x0 + f.x1) / 2;
        // (a line with a bullet drawn before it is a list item, never a table cell: a list beside a table joined it)
        if (f.table < 0 and f.text.len > 0 and cxm >= lane0 and cxm < lane1 and !f.bullet and !isProseLine(frags, f)) try idx.append(a, @intCast(k));
    }
    if (idx.items.len < 6) return;
    const ByBase = struct {
        f: []Frag,
        fn lt(ctx: @This(), l: u32, r: u32) bool {
            if (@abs(ctx.f[l].base - ctx.f[r].base) > 0.5) return ctx.f[l].base < ctx.f[r].base;
            return ctx.f[l].x0 < ctx.f[r].x0;
        }
    };
    std.mem.sort(u32, idx.items, ByBase{ .f = frags }, ByBase.lt);
    var rows: std.ArrayList([]u32) = .empty;
    {
        var st: usize = 0;
        var k: usize = 1;
        while (k <= idx.items.len) : (k += 1) {
            if (k == idx.items.len or @abs(frags[idx.items[k]].base - frags[idx.items[st]].base) > 0.3 * frags[idx.items[st]].size) {
                try rows.append(a, idx.items[st..k]);
                st = k;
            }
        }
    }
    // a cell spanning two rows, centred between them ("101동" over its two lifts): a one-cell line on a baseline
    // midway between two fuller rows, in a column both leave empty, belongs to both rows and repeats in each
    {
        var spanned: std.ArrayList([]u32) = .empty;
        var q: usize = 0;
        while (q < rows.items.len) : (q += 1) {
            const lone = rows.items[q];
            if (lone.len == 1 and q > 0 and q + 1 < rows.items.len and rows.items[q - 1].len >= 2 and rows.items[q + 1].len >= 2 and spanned.items.len > 0) {
                const g = frags[lone[0]];
                const up = rows.items[q - 1];
                const dn = rows.items[q + 1];
                const ub = frags[up[0]].base;
                const db = frags[dn[0]].base;
                // (a short label in the first column, left of every cell of both rows, and the two rows cells of one
                //  table: as many, column by column)
                var ok = @abs(g.base - (ub + db) / 2) <= 0.3 * g.size and db - ub <= 3.2 * g.size and proseWords(g.text) <= 4 and up.len == dn.len;
                for (up) |k| {
                    if (frags[k].x0 < g.x1 + 1) ok = false;
                }
                for (dn) |k| {
                    if (frags[k].x0 < g.x1 + 1) ok = false;
                }
                if (ok) for (up, dn) |uk, dk| {
                    if (@abs(frags[uk].x0 - frags[dk].x0) > 2 and @abs(frags[uk].x1 - frags[dk].x1) > 2 and @abs((frags[uk].x0 + frags[uk].x1) - (frags[dk].x0 + frags[dk].x1)) > 4) ok = false;
                };
                if (ok) {
                    const prev = spanned.items[spanned.items.len - 1];
                    // (last in the row: a row's first cell stands for its baseline)
                    var r1 = try a.alloc(u32, prev.len + 1);
                    @memcpy(r1[0..prev.len], prev);
                    r1[prev.len] = lone[0];
                    spanned.items[spanned.items.len - 1] = r1;
                    var r2 = try a.alloc(u32, dn.len + 1);
                    @memcpy(r2[0..dn.len], dn);
                    r2[dn.len] = lone[0];
                    try spanned.append(a, r2);
                    q += 1;
                    continue;
                }
            }
            try spanned.append(a, lone);
        }
        rows = spanned;
    }
    // a cell of two lines beside cells of one, centred in their row (the default): the one-line cells sit on a
    // baseline BETWEEN the two lines of the tall cell -- three baseline rows that are one table row
    {
        var merged_rows: std.ArrayList([]u32) = .empty;
        var q: usize = 0;
        while (q < rows.items.len) {
            // (several tall cells too -- "Removal of the old deck / Dépose de l'ancien tablier" beside "Closed /
            //  Fermée" -- their lines paired column by column)
            //  (with several tall cells, only where the shape repeats in the next or previous three lines, as a
            //  table's rows do -- a single coincidence across two page columns merged a letterhead into a table)
            if (tallTriple(frags, rows.items, q)) {
                const mid = rows.items[q + 1];
                const ok = rows.items[q].len == 1 or (q + 5 < rows.items.len and tallTriple(frags, rows.items, q + 3)) or (q >= 3 and tallTriple(frags, rows.items, q - 3));
                if (ok) {
                    const nu = rows.items[q].len;
                    var row = try a.alloc(u32, mid.len + 2 * nu);
                    @memcpy(row[0..nu], rows.items[q]);
                    @memcpy(row[nu .. nu + mid.len], mid);
                    @memcpy(row[nu + mid.len ..], rows.items[q + 2]);
                    // cells in their column order; the tall cell's two lines stay top to bottom
                    const ByX2 = struct {
                        f: []Frag,
                        fn lt(ctx: @This(), l: u32, rr: u32) bool {
                            if (@abs(ctx.f[l].x0 - ctx.f[rr].x0) > 1.0) return ctx.f[l].x0 < ctx.f[rr].x0;
                            return ctx.f[l].base < ctx.f[rr].base;
                        }
                    };
                    std.mem.sort(u32, row, ByX2{ .f = frags }, ByX2.lt);
                    try merged_rows.append(a, row);
                    q += 3;
                    continue;
                }
            }
            try merged_rows.append(a, rows.items[q]);
            q += 1;
        }
        rows = merged_rows;
    }
    var r: usize = 0;
    while (r < rows.items.len) {
        if (rows.items[r].len < 2) {
            r += 1;
            continue;
        }
        // grow a run of multi-cell rows close below one another
        var e = r + 1;
        while (e < rows.items.len) : (e += 1) {
            const pf = frags[rows.items[e - 1][0]];
            const cf = frags[rows.items[e][0]];
            if (cf.base - pf.base > 3.2 * pf.size) break;
            if (@abs(cf.size - pf.size) > 0.05 * pf.size) break;
            // a key/value panel of two cells a row, then a row of four or more set further off: the next table's header
            if (e >= r + 3 and rows.items[e].len >= 4 and rows.items[e - 1].len == 2 and rows.items[e - 2].len == 2 and rows.items[e - 3].len == 2 and
                pf.base - frags[rows.items[e - 2][0]].base >= 1.2 * pf.size and cf.base - pf.base > 1.3 * (pf.base - frags[rows.items[e - 2][0]].base)) break;
            if (rows.items[e].len >= 2) continue;
            // (a wrapped one-cell line in general was tried as part of the run: it pulled prose into tables -- off;
            //  but the second line of a top-aligned cell is in: one line under its row, at the left edge of one of
            //  that row's cells, the next row holding cells again -- an invoice's item under its title)
            {
                var last_multi: usize = e - 1;
                while (last_multi > r and rows.items[last_multi].len < 2) last_multi -= 1;
                const g = frags[rows.items[e][0]];
                const pr = frags[rows.items[e - 1][0]];
                var at_cell = false;
                var at_last = true; // (the cell it continues is the row's last, a description: those wrap at looser leading)
                for (rows.items[last_multi]) |k| {
                    if (@abs(frags[k].x0 - g.x0) <= 2) at_cell = true;
                    if (frags[k].x0 > g.x0 + 2) at_last = false;
                }
                // (and no ladder of rules down the rows: a ruled table's wrapped cells are the ladder's to read -- the
                //  header's single rule is no ladder)
                {
                    var ys3: [2]f32 = undefined;
                    var ny: usize = 0;
                    const top = frags[rows.items[r][0]].y0 - 3;
                    for (rules) |rr| {
                        if (rr.y1 - rr.y0 > 2.5 or rr.x1 - rr.x0 <= 20 or rr.y0 < top or rr.y0 > top + 20 * g.size or rr.x0 > g.x1 or rr.x1 < g.x0) continue;
                        var seen = false;
                        for (ys3[0..ny]) |yy| {
                            if (@abs(yy - rr.y0) < 3) seen = true;
                        }
                        if (!seen and ny < 2) {
                            ys3[ny] = rr.y0;
                            ny += 1;
                        }
                    }
                    if (ny >= 2) at_last = false;
                }
                const next_cells = e + 1 < rows.items.len and rows.items[e + 1].len >= 2;
                if (at_cell and g.base - pr.base <= (if (at_last) @as(f32, 1.5) else 1.35) * g.size and (next_cells or e + 1 == rows.items.len or rows.items[e + 1].len < 2) and e - last_multi <= 2 and !isProseLine(frags, g)) {
                    if (next_cells) continue;
                }
            }
            break;
        }
        const run = rows.items[r..e];
        if (run.len < 3) {
            r = e;
            continue;
        }
        // the cells must be short
        var nf: usize = 0;
        var short: usize = 0;
        const short_words: usize = 3;
        for (run) |row| {
            if (row.len < 2) continue;
            for (row) |k| {
                nf += 1;
                if (wordCount(frags[k].text) <= short_words) short += 1; // (five words was tried: it let short prose in)
            }
        }
        // a key/value table: every row exactly a short label (four words or fewer) and its value (fifteen or
        // fewer), the labels in one column -- the values may be phrases
        // (likewise a table of short cells whose LAST column holds descriptions: every row as wide, the other cells
        //  four words or fewer)
        var keyval = run.len >= 3;
        {
            var lx: f32 = -1e9;
            const w0 = run[0].len;
            for (run) |row_in| {
                if (row_in.len == 1) continue; // (a value's wrapped second line, joined to its cell later)
                if (row_in.len != w0 or w0 < 2 or w0 > 4) {
                    keyval = false;
                    break;
                }
                // (the row's cells left to right: a label in another face sits a point off its value's baseline,
                //  and the row lists it second)
                const row = try a.dupe(u32, row_in);
                const ByX0 = struct {
                    f: []Frag,
                    fn lt(ctx: @This(), l2: u32, r2: u32) bool {
                        return ctx.f[l2].x0 < ctx.f[r2].x0;
                    }
                };
                std.mem.sort(u32, row, ByX0{ .f = frags }, ByX0.lt);
                const l = frags[row[0]];
                const v = frags[row[w0 - 1]];
                // (a list set in two columns is not one: its items carry bullets)
                if (wordCount(v.text) > 15 or l.bullet or v.bullet) keyval = false;
                for (row[0 .. w0 - 1], 0..) |kc, ci| {
                    if (wordCount(frags[kc].text) > 4) keyval = false;
                    if (frags[row[ci + 1]].x0 <= frags[kc].x1) keyval = false;
                }
                if (lx > -1e8 and @abs(l.x0 - lx) > 1.0 * l.size) keyval = false;
                lx = l.x0;
            }
        }
        if (short * 10 < nf * 7 and !keyval) {
            r = e;
            continue;
        }
        // (a first column of list markers -- "1-", "(a)", "※" set apart by a hanging indent -- is a list)
        {
            // (only the list's own shape: two columns, the second running text of four words or more on
            //  average -- a table whose first column numbers its rows ("1.1", "2.") is still a table)
            var nm: usize = 0;
            var n0: usize = 0;
            var words2: usize = 0;
            var two_col = true;
            for (run) |row| {
                if (row.len < 2) continue;
                if (row.len != 2) two_col = false;
                // (a script written without spaces: a word is about three characters)
                const lt = frags[row[row.len - 1]].text;
                var pwn = proseWords(lt);
                if (isNoSpaceCp(firstCp(lt))) pwn = @max(pwn, (std.unicode.utf8CountCodepoints(lt) catch 0) / 3);
                words2 += pwn;
            }
            for (run) |row| {
                if (row.len < 2 or !two_col) continue;
                n0 += 1;
                const mt = frags[row[0]].text;
                if (mt.len <= 12) {
                    const probe = std.mem.concat(a, u8, &.{ mt, " x" }) catch continue;
                    if (startsListMarker(probe) == mt.len + 1) nm += 1;
                }
            }
            if (n0 >= 2 and nm * 10 >= n0 * 8 and words2 >= 4 * n0) {
                r = e;
                continue;
            }
        }
        // columns: the x bands covered by the run's fragments -- except a cell that SPANS columns (a "Subtotal"
        // label over two of them): one that two cells of ONE other row both overlap
        var spans: std.ArrayList([2]f32) = .empty;
        for (run, 0..) |row, ri| for (row) |k| {
            const f = frags[k];
            var spanning = false;
            for (run, 0..) |row2, rj| {
                if (rj == ri) continue;
                var under: usize = 0;
                for (row2) |k2| {
                    const g = frags[k2];
                    if (g.x1 > f.x0 + 1 and g.x0 < f.x1 - 1) under += 1;
                }
                if (under >= 2) {
                    spanning = true;
                    break;
                }
            }
            if (spanning) continue;
            try spans.append(a, .{ f.x0, f.x1 });
        };
        const BySpan = struct {
            fn lt(_: void, l: [2]f32, rr: [2]f32) bool {
                return l[0] < rr[0];
            }
        };
        std.mem.sort([2]f32, spans.items, {}, BySpan.lt);
        var cols: std.ArrayList([2]f32) = .empty;
        for (spans.items) |sp| {
            if (cols.items.len > 0 and sp[0] < cols.items[cols.items.len - 1][1]) {
                cols.items[cols.items.len - 1][1] = @max(cols.items[cols.items.len - 1][1], sp[1]);
            } else try cols.append(a, sp);
        }
        // a band that only ONE row of a longer run fills is not a column: a header cell centred over
        // right-aligned figures overlaps none of them; its cells go to the nearest band
        if (run.len >= 4 and cols.items.len > 2) {
            var kept_cols: std.ArrayList([2]f32) = .empty;
            const fsz = frags[run[0][0]].size;
            // which bands hold data (a row below the header)
            var has_data = try a.alloc(bool, cols.items.len);
            for (cols.items, 0..) |c, ci| {
                has_data[ci] = false;
                for (run[1..]) |row| for (row) |k| {
                    const mx = (frags[k].x0 + frags[k].x1) / 2;
                    if (mx >= c[0] and mx <= c[1]) has_data[ci] = true;
                };
            }
            for (cols.items, 0..) |c, ci| {
                // a header-only band right beside a band of figures is that column's header, set off-centre;
                // over an empty column (no figures on this page) it is a column of its own
                var beside = false;
                for (cols.items, 0..) |c2, cj| {
                    if (cj == ci or !has_data[cj]) continue;
                    const gap = @max(c2[0] - c[1], c[0] - c2[1]);
                    if (gap < 1.5 * fsz) beside = true;
                }
                if (!beside) {
                    try kept_cols.append(a, c);
                    continue;
                }
                var nrows: usize = 0;
                var data_rows: usize = 0;
                for (run, 0..) |row, ri| {
                    for (row) |k| {
                        const mx = (frags[k].x0 + frags[k].x1) / 2;
                        if (mx >= c[0] and mx <= c[1]) {
                            nrows += 1;
                            if (ri > 0) data_rows += 1;
                            break;
                        }
                    }
                }
                // (only the HEADER row's lonely bands: a sparse column of figures filled once is a real column)
                if (nrows >= 2 or data_rows > 0) try kept_cols.append(a, c);
            }
            if (kept_cols.items.len >= 2) cols = kept_cols;
        }
        if (cols.items.len < 2) {
            r = e;
            continue;
        }
        // every row must use at least two of the columns
        var ok = true;
        for (run) |row| {
            if (row.len < 2) continue;
            // (cells placed as they will be: a spanning cell's centre may fall between two bands)
            const c0 = colOf(cols.items, (frags[row[0]].x0 + frags[row[0]].x1) / 2);
            var two = false;
            for (row[1..]) |k| {
                if (colOf(cols.items, (frags[k].x0 + frags[k].x1) / 2) != c0) two = true;
            }
            if (!two) ok = false;
        }
        if (!ok) {
            r = e;
            continue;
        }
        const nc = cols.items.len;
        var grid = try a.alloc([][]const u8, run.len);
        var bx0: f32 = 1e9;
        var by0: f32 = 1e9;
        var bx1: f32 = -1e9;
        var by1: f32 = -1e9;
        var size: f32 = 0;
        for (run, 0..) |row, ri| {
            var cells = try a.alloc(std.ArrayList(u8), nc);
            for (cells) |*c| c.* = .empty;
            for (row) |k| {
                const f = &frags[k];
                const mx = (f.x0 + f.x1) / 2;
                var ci: usize = colOf(cols.items, mx);
                _ = &ci;
                if (cells[ci].items.len > 0) try cells[ci].append(a, ' ');
                try cells[ci].appendSlice(a, f.text);
                f.table = @intCast(tables.items.len);
                bx0 = @min(bx0, f.x0);
                by0 = @min(by0, f.y0);
                bx1 = @max(bx1, f.x1);
                by1 = @max(by1, f.y1);
                size = @max(size, f.size);
            }
            grid[ri] = try a.alloc([]const u8, nc);
            for (0..nc) |j| grid[ri][j] = cells[j].items;
        }
        // a wrapped line joins the cell above it, in its column -- a one-cell line, and also a line of several
        // cells set at LINE pitch under its row where the run's rows are set further apart (top-aligned cells of
        // two lines: their second lines are not a row of their own)
        var med_pitch: f32 = 0;
        {
            var pitches: std.ArrayList(f32) = .empty;
            for (run[1..], 1..) |row, ri| {
                if (row.len < 2 or run[ri - 1].len < 2) continue;
                try pitches.append(a, frags[row[0]].base - frags[run[ri - 1][0]].base);
            }
            if (pitches.items.len >= 2) {
                std.mem.sort(f32, pitches.items, {}, std.sort.asc(f32));
                med_pitch = pitches.items[pitches.items.len / 2];
            }
        }
        var kept: std.ArrayList([][]const u8) = .empty;
        for (run, 0..) |row, ri| {
            var wrapped = row.len < 2;
            if (!wrapped and ri > 0 and med_pitch > 0) {
                const pitch = frags[row[0]].base - frags[run[ri - 1][0]].base;
                const sz = frags[row[0]].size;
                // (and its first column empty: the row's label fits one line while its values wrap)
                // (not under a cell spanning two columns: that is a two-level header, "Priority" over its parts)
                var spans_above = false;
                for (run[ri - 1]) |kk| {
                    var ncol: usize = 0;
                    for (cols.items) |c| {
                        if (frags[kk].x0 < c[1] - 1 and frags[kk].x1 > c[0] + 1) ncol += 1;
                    }
                    if (ncol >= 2) spans_above = true;
                }
                // (nor into the run's FIRST row: a header's second row is a two-level header as often as a wrap)
                if (pitch < 0.8 * med_pitch and pitch <= 1.35 * sz and grid[ri][0].len == 0 and !spans_above and ri >= 2) wrapped = true;
            }
            if (!wrapped or kept.items.len == 0) {
                try kept.append(a, grid[ri]);
                continue;
            }
            const last = kept.items[kept.items.len - 1];
            for (0..nc) |j| {
                if (grid[ri][j].len == 0) continue;
                last[j] = if (last[j].len == 0) grid[ri][j] else try std.mem.concat(a, u8, &.{ last[j], " ", grid[ri][j] });
            }
        }
        try tables.append(a, .{ .x0 = bx0, .y0 = by0, .x1 = bx1, .y1 = by1, .rows = kept.items, .size = size, .cols = try a.dupe([2]f32, cols.items) });
        r = e;
    }
}

// A line of running prose: ten words or more over at least 35 per cent of the text width. It is never a cell
// of a borderless table, even when it shares a baseline with one in the next column.
fn isProseLine(frags: []Frag, f: Frag) bool {
    if (isLongProse(frags, f)) return true;
    if (inNarrowParagraph(frags, f)) return true;
    // the last line of a paragraph: right under a long prose line that starts where it starts
    for (frags) |o| {
        if (o.text.len == 0) continue;
        if (@abs(o.x0 - f.x0) < 2 and o.y1 <= f.y0 + 1 and f.y0 - o.y1 < 0.8 * f.size and (isLongProse(frags, o) or inNarrowParagraph(frags, o))) return true;
    }
    return false;
}

fn startsLower(t: []const u8) bool {
    var view = std.unicode.Utf8View.init(t) catch return false;
    var it = view.iterator();
    const c = it.nextCodepoint() orelse return false;
    if (c < 0x80) return std.ascii.isLower(@intCast(c));
    // (a lower-case letter of Latin, Greek or Cyrillic: its upper-case form differs)
    return (c >= 0xDF and c <= 0xFF and c != 0xF7) or (c >= 0x3B1 and c <= 0x3C9) or (c >= 0x430 and c <= 0x45F);
}

fn inNarrowParagraph(frags: []Frag, f: Frag) bool {
    // a line of a narrow paragraph -- a column beside a floated table: three lines or more of five words or more,
    // one under the other from the same left edge, set at the leading of a paragraph (a table's rows carry
    // padding) and running on from line to line (a line starting in lower case continues a sentence; a table's
    // next row starts an item of its own)
    if (proseWords(f.text) >= 5) {
        var above: ?Frag = f;
        var below: ?Frag = f;
        var n: usize = 1;
        var runs_on: usize = 0;
        var step: usize = 0;
        while (step < 2) : (step += 1) {
            var na: ?Frag = null;
            var nbl: ?Frag = null;
            for (frags) |o| {
                if (o.text.len == 0 or proseWords(o.text) < 5) continue;
                // (the same left edge -- or a first line indented, up to two and a half ems, over the lines below)
                if (above) |u| if (o.y1 <= u.y0 + 1 and u.y0 - o.y1 < 0.45 * f.size and (@abs(o.x0 - u.x0) < 2 or (o.x0 > u.x0 and o.x0 - u.x0 <= 2.5 * f.size))) {
                    na = o;
                };
                if (below) |d| if (o.y0 >= d.y1 - 1 and o.y0 - d.y1 < 0.45 * f.size and (@abs(o.x0 - d.x0) < 2 or (d.x0 > o.x0 and d.x0 - o.x0 <= 2.5 * f.size))) {
                    nbl = o;
                };
            }
            if (na != null) {
                n += 1;
                if (above) |u| if (startsLower(u.text)) {
                    runs_on += 1;
                };
            }
            if (nbl) |d| {
                n += 1;
                if (startsLower(d.text)) runs_on += 1;
            }
            above = na;
            below = nbl;
        }
        if (n >= 3 and runs_on >= 1) return true;
    }
    return false;
}

fn isLongProse(frags: []Frag, f: Frag) bool {
    if (wordCount(f.text) < 10) return false;
    var minx: f32 = 1e9;
    var maxx: f32 = -1e9;
    for (frags) |o| {
        if (o.text.len == 0) continue;
        minx = @min(minx, o.x0);
        maxx = @max(maxx, o.x1);
    }
    return f.x1 - f.x0 >= 0.35 * (maxx - minx);
}

fn colOf(cols: [][2]f32, x: f32) usize {
    var best: usize = 0;
    var bd: f32 = 1e9;
    for (cols, 0..) |c, j| {
        if (x >= c[0] and x <= c[1]) return j;
        const dd = @min(@abs(x - c[0]), @abs(x - c[1]));
        if (dd < bd) {
            bd = dd;
            best = j;
        }
    }
    return best;
}

// The free fragments of one row (one baseline) inside a table's x range, nearest to y going up (dir -1) or down.
fn rowNear(a: Allocator, frags: []Frag, t: TableOut, dir: i32) ![]u32 {
    var bestb: f32 = if (dir < 0) -1e9 else 1e9;
    for (frags) |f| {
        if (f.table >= 0 or f.text.len == 0) continue;
        const cm = (f.x0 + f.x1) / 2;
        if (cm < t.x0 - 5 or cm > t.x1 + 5) continue;
        if (dir < 0 and f.y1 <= t.y0 + 1 and f.base > bestb) bestb = f.base;
        if (dir > 0 and f.y0 >= t.y1 - 1 and f.base < bestb) bestb = f.base;
    }
    var out: std.ArrayList(u32) = .empty;
    if (@abs(bestb) > 1e8) return out.items;
    for (frags, 0..) |f, k| {
        if (f.table >= 0 or f.text.len == 0) continue;
        const cm = (f.x0 + f.x1) / 2;
        if (cm < t.x0 - 5 or cm > t.x1 + 5) continue;
        if (@abs(f.base - bestb) < 0.3 * f.size) try out.append(a, @intCast(k));
    }
    const ByX = struct {
        f: []Frag,
        fn lt(ctx: @This(), l: u32, r: u32) bool {
            return ctx.f[l].x0 < ctx.f[r].x0;
        }
    };
    std.mem.sort(u32, out.items, ByX{ .f = frags }, ByX.lt);
    return out.items;
}

// The free fragments just above `edge` inside a table's x range: the nearest line, and the lines stacked right
// above it (a header cell wrapped onto several lines), up to three lines.
fn bandAbove(a: Allocator, frags: []Frag, t: TableOut, edge: f32) ![]u32 {
    // the nearest free fragment above the edge, then every free fragment whose height overlaps the band so far
    // (cells of one header row are centred differently when one of them wraps), up to three and a half lines tall
    var nearest: ?u32 = null;
    var nb: f32 = -1e9;
    for (frags, 0..) |f, k| {
        if (f.table >= 0 or f.text.len == 0) continue;
        const cm = (f.x0 + f.x1) / 2;
        if (cm < t.x0 - 5 or cm > t.x1 + 5) continue;
        if (f.y1 <= edge + 1 and f.y1 > nb) {
            nb = f.y1;
            nearest = @intCast(k);
        }
    }
    var out: std.ArrayList(u32) = .empty;
    const n0 = nearest orelse return out.items;
    var top = frags[n0].y0;
    const bottom = frags[n0].y1;
    var in_band = try a.alloc(bool, frags.len);
    @memset(in_band, false);
    in_band[n0] = true;
    var grew = true;
    while (grew) {
        grew = false;
        for (frags, 0..) |f, k| {
            if (in_band[k] or f.table >= 0 or f.text.len == 0) continue;
            const cm = (f.x0 + f.x1) / 2;
            if (cm < t.x0 - 5 or cm > t.x1 + 5) continue;
            if (f.y1 > edge + 1) continue;
            if (f.y1 >= top - 0.3 * f.size and bottom - @min(top, f.y0) <= 3.5 * f.size) {
                in_band[k] = true;
                top = @min(top, f.y0);
                grew = true;
            }
        }
    }
    for (in_band, 0..) |v, k| if (v) try out.append(a, @intCast(k));
    return out.items;
}

// A table grows by its header row (free fragments right above it, one per column) and by its totals rows (right
// below it, the amount in the last column; the label fills the cells it spans, as a merged cell does).
fn growTables(a: Allocator, frags: []Frag, tables: *std.ArrayList(TableOut)) !void {
    for (tables.items, 0..) |*t, ti| {
        const n = t.cols.len;
        if (n < 2 or t.rows.len == 0) continue;
        // header rows above, possibly several (a two-level header), possibly past one section row; a header cell
        // may wrap onto two or three lines, so the header is gathered as a BAND of lines, joined per column
        var hguard: usize = 0;
        var edge: f32 = t.y0;
        var pending_section: ?u32 = null;
        var headers: usize = 0;
        var header_bold = false;
        // (a table drawn as a full grid whose first row is already a header, all bold, takes no header rows from
        //  above: the key/value panel and the address over an invoice's items grid are not its header)
        if (t.ruled) {
            var any = false;
            var top_bold = true;
            for (frags) |f| {
                if (f.table != @as(i32, @intCast(ti)) or f.text.len == 0 or f.y0 > t.y0 + 1.5 * t.size) continue;
                any = true;
                if (!f.bold) top_bold = false;
            }
            // (a first row that is a section row -- one label in every cell -- is no header: the header lies above it)
            if (any and top_bold and !(t.rows.len > 0 and isSectionRow(t.rows[0]))) hguard = 6;
        }
        while (hguard < 6) : (hguard += 1) {
            var band = try bandAbove(a, frags, t.*, edge);
            if (band.len == 0) break;
            const b0 = frags[band[0]];
            var bottom: f32 = -1e9;
            for (band) |k| bottom = @max(bottom, frags[k].y1);
            if (edge - bottom > 1.8 * t.size) break;
            var same_size = true;
            for (band) |k| if (frags[k].size > 1.05 * t.size) {
                same_size = false;
            };
            if (!same_size) break;
            // header cells are short: no sentence, nothing wider than most of the table
            var short_cells = true;
            for (band) |k| if (wordCount(frags[k].text) > 6 or frags[k].x1 - frags[k].x0 > 0.6 * (t.x1 - t.x0)) {
                short_cells = false;
            };
            if (!short_cells) break;
            if (headers > 0 and edge - bottom > 1.5 * t.size) break; // a further header row sits close above the first
            if (band.len == 1) {
                // one cell starting at the first column: a section row, kept only if a header sits above it
                if (pending_section != null or @abs(b0.x0 - t.cols[0][0]) > 1.5 * t.size) break;
                pending_section = band[0];
                edge = b0.y0;
                continue;
            }
            // a band whose every line holds several cells is a header of several ROWS (a two-level header):
            // only its lowest line is taken now, the loop takes the others; a band with one-cell lines is a
            // single row whose cells wrap, joined below
            {
                var lines_n: usize = 0;
                var multi = true;
                var low_base: f32 = -1e9;
                var seen = try a.alloc(bool, band.len);
                @memset(seen, false);
                for (band, 0..) |k, q| {
                    if (seen[q]) continue;
                    var cnt: usize = 0;
                    for (band, 0..) |k2, q2| {
                        if (@abs(frags[k2].base - frags[k].base) < 0.3 * frags[k].size) {
                            seen[q2] = true;
                            cnt += 1;
                        }
                    }
                    lines_n += 1;
                    if (cnt < 2) multi = false;
                    low_base = @max(low_base, frags[k].base);
                }
                if (lines_n > 1 and multi) {
                    var low: std.ArrayList(u32) = .empty;
                    for (band) |k| if (@abs(frags[k].base - low_base) < 0.3 * frags[k].size) try low.append(a, k);
                    band = low.items;
                }
            }
            var cells = try a.alloc(std.ArrayList(u8), n);
            for (cells) |*c| c.* = .empty;
            var col_x0 = try a.alloc(f32, n);
            for (col_x0) |*x| x.* = 1e9;
            var conflict = false;
            // top to bottom, so a wrapped cell reads in order
            const ByY = struct {
                f: []Frag,
                fn lt(ctx: @This(), l: u32, r: u32) bool {
                    if (@abs(ctx.f[l].base - ctx.f[r].base) > 0.5) return ctx.f[l].base < ctx.f[r].base;
                    return ctx.f[l].x0 < ctx.f[r].x0;
                }
            };
            const sorted = try a.dupe(u32, band);
            std.mem.sort(u32, sorted, ByY{ .f = frags }, ByY.lt);
            for (sorted) |k| {
                var placed = false;
                for (t.cols, 0..) |c, jj| {
                    const m = (c[0] + c[1]) / 2;
                    if (m >= frags[k].x0 - 2 and m <= frags[k].x1 + 2) {
                        if (cells[jj].items.len > 0) {
                            // a second line in the same column must start where the first did (a wrapped cell)
                            if (@abs(frags[k].x0 - col_x0[jj]) > 1.5 * t.size and @abs(frags[k].x1 - (col_x0[jj])) > 1e8) conflict = true;
                            try cells[jj].append(a, ' ');
                        }
                        try cells[jj].appendSlice(a, frags[k].text);
                        col_x0[jj] = @min(col_x0[jj], frags[k].x0);
                        placed = true;
                    }
                }
                if (!placed) {
                    const jj = colOf(t.cols, (frags[k].x0 + frags[k].x1) / 2);
                    if (cells[jj].items.len > 0) try cells[jj].append(a, ' ');
                    try cells[jj].appendSlice(a, frags[k].text);
                }
            }
            var used: usize = 0;
            for (cells) |c| {
                if (c.items.len > 0) used += 1;
            }
            if (conflict or used < 2) break;
            const extra: usize = if (pending_section != null) 2 else 1;
            var rows = try a.alloc([][]const u8, t.rows.len + extra);
            var hrow = try a.alloc([]const u8, n);
            for (0..n) |jj| hrow[jj] = cells[jj].items;
            rows[0] = hrow;
            if (pending_section) |sk| {
                const sc = try a.alloc([]const u8, n);
                for (sc) |*c| c.* = frags[sk].text;
                rows[1] = sc;
                frags[sk].table = @intCast(ti);
            }
            @memcpy(rows[extra..], t.rows);
            t.rows = rows;
            for (band) |k| {
                frags[k].table = @intCast(ti);
                t.y0 = @min(t.y0, frags[k].y0);
            }
            pending_section = null;
            edge = t.y0;
            if (headers == 0) {
                var nbold: usize = 0;
                for (band) |k| {
                    if (frags[k].bold) nbold += 1;
                }
                header_bold = nbold * 2 >= band.len;
            }
            headers += 1;
        }
        // totals rows below
        var guard: usize = 0;
        while (guard < 40) : (guard += 1) {
            const row = try rowNear(a, frags, t.*, 1);
            if (row.len < 2 or frags[row[0]].y0 - t.y1 > 1.8 * frags[row[0]].size) break;
            const last = frags[row[row.len - 1]];
            if (colOf(t.cols, (last.x0 + last.x1) / 2) != n - 1) break;
            var cells = try a.alloc([]const u8, n);
            for (cells) |*c| c.* = "";
            if (row.len == 2) {
                for (0..n - 1) |j| cells[j] = frags[row[0]].text;
                cells[n - 1] = last.text;
            } else {
                var distinct = true;
                for (row) |k| {
                    const j = colOf(t.cols, (frags[k].x0 + frags[k].x1) / 2);
                    if (cells[j].len > 0) distinct = false;
                    cells[j] = frags[k].text;
                }
                if (!distinct) break;
            }
            var rows = try a.alloc([][]const u8, t.rows.len + 1);
            @memcpy(rows[0..t.rows.len], t.rows);
            rows[t.rows.len] = cells;
            t.rows = rows;
            for (row) |k| {
                frags[k].table = @intCast(ti);
                t.y1 = @max(t.y1, frags[k].y1);
                t.x0 = @min(t.x0, frags[k].x0);
            }
        }
    }
}

// Two tables one right above the other, sharing their x range, are one table: a section row between them (one
// cell across the table) becomes a row of its own, its text in every cell; the lower table's cells go to the
// upper table's columns; a repeated header row is dropped. A merged-away table keeps no rows.
fn stackTables(a: Allocator, frags: []Frag, tables: *std.ArrayList(TableOut)) !void {
    var changed = true;
    var rounds: usize = 0;
    while (changed and rounds < 20) : (rounds += 1) {
        changed = false;
        for (tables.items, 0..) |*t1, i| {
            if (t1.rows.len == 0 or t1.cols.len < 2) continue;
            for (tables.items, 0..) |*t2, j| {
                if (i == j or t2.rows.len == 0) continue;
                if (t2.y0 < t1.y1 - 1) continue;
                const ov = @min(t1.x1, t2.x1) - @max(t1.x0, t2.x0);
                if (ov < 0.6 * @min(t1.x1 - t1.x0, t2.x1 - t2.x0)) continue;
                // the section rows between them, and nothing else
                var between: std.ArrayList(u32) = .empty;
                var foreign = false;
                for (frags, 0..) |f, k| {
                    if (f.text.len == 0 or f.table >= 0) continue;
                    if (f.y0 >= t1.y1 - 1 and f.y1 <= t2.y0 + 1 and (f.x0 + f.x1) / 2 > t1.x0 - 5 and (f.x0 + f.x1) / 2 < t1.x1 + 5) {
                        if (wordCount(f.text) > 8) foreign = true;
                        // (a heading set larger than the cells, between two tables, is a heading: "18 ноября, среда")
                        if (f.size >= 1.15 * @max(t1.size, t2.size)) foreign = true;
                        try between.append(a, @intCast(k));
                    }
                }
                const gap = t2.y0 - t1.y1;
                if (foreign or gap > 3.5 * t1.size + @as(f32, @floatFromInt(between.items.len)) * 2.0 * t1.size) continue;
                // the lower table's columns must fall on the upper table's: as many and in place, or a totals
                // block (two columns, its amounts in the upper table's last column)
                if (t2.cols.len > t1.cols.len or t2.cols.len == 0) continue;
                var totals = false;
                if (t2.cols.len == t1.cols.len) {
                    var used = try a.alloc(bool, t1.cols.len);
                    @memset(used, false);
                    var inj = true;
                    for (t2.cols) |c2| {
                        const jj = colOf(t1.cols, (c2[0] + c2[1]) / 2);
                        if (used[jj]) inj = false;
                        used[jj] = true;
                    }
                    if (!inj) continue;
                } else if (t2.cols.len == 2 and colOf(t1.cols, (t2.cols[1][0] + t2.cols[1][1]) / 2) == t1.cols.len - 1) {
                    totals = true;
                } else continue;
                // no other table sits between them
                var other = false;
                for (tables.items, 0..) |t3, q| {
                    if (q == i or q == j or t3.rows.len == 0) continue;
                    if (t3.y0 >= t1.y1 - 1 and t3.y1 <= t2.y0 + 1) other = true;
                }
                if (other) continue;
                const n = t1.cols.len;
                var rows: std.ArrayList([][]const u8) = .empty;
                try rows.appendSlice(a, t1.rows);
                for (between.items) |k| {
                    const cells = try a.alloc([]const u8, n);
                    for (cells) |*c| c.* = frags[k].text;
                    try rows.append(a, cells);
                    frags[k].table = @intCast(i);
                }
                for (t2.rows, 0..) |r2, ri| {
                    var cells = try a.alloc([]const u8, n);
                    for (cells) |*c| c.* = "";
                    if (t2.cols.len == n) {
                        for (r2, 0..) |c, ci| cells[ci] = c;
                    } else if (totals and r2.len == 2) {
                        for (0..n - 1) |q| cells[q] = r2[0];
                        cells[n - 1] = r2[1];
                    } else if (t2.cols.len > 0) {
                        for (r2, 0..) |c, ci| {
                            if (ci >= t2.cols.len) break;
                            const jj = colOf(t1.cols, (t2.cols[ci][0] + t2.cols[ci][1]) / 2);
                            if (cells[jj].len == 0) cells[jj] = c;
                        }
                    }
                    // the upper table's header repeated at the top of the lower one is dropped
                    if (ri == 0 and t1.rows.len > 0) {
                        var same = true;
                        for (cells, t1.rows[0]) |c1, c2| if (!eq(c1, c2)) {
                            same = false;
                        };
                        if (same) continue;
                    }
                    try rows.append(a, cells);
                }
                t1.rows = rows.items;
                t1.y1 = t2.y1;
                t1.x0 = @min(t1.x0, t2.x0);
                t1.x1 = @max(t1.x1, t2.x1);
                for (frags) |*f| if (f.table == @as(i32, @intCast(j))) {
                    f.table = @intCast(i);
                };
                t2.rows = &.{};
                changed = true;
                break;
            }
            if (changed) break;
        }
    }
}

// Reading order: a recursive XY cut. A vertical gutter splits columns (left first); without one, units wider
// than most of the region (a title over two columns) become their own strips so they do not interleave the
// columns; otherwise the region is read strip by strip from the top.
fn xycut(a: Allocator, units: []Frag, ids: []u32, out: *std.ArrayList(u32), aside: *std.ArrayList(u32), depth: u32) anyerror!void {
    if (ids.len <= 1 or depth > 60) {
        try out.appendSlice(a, ids);
        return;
    }
    var rx0: f32 = 1e9;
    var rx1: f32 = -1e9;
    var med: f32 = 0;
    for (ids) |k| {
        rx0 = @min(rx0, units[k].x0);
        rx1 = @max(rx1, units[k].x1);
        med += units[k].size;
    }
    med /= @as(f32, @floatFromInt(ids.len));
    // vertical gutter
    if (try gutterSplit(a, units, ids, med, out, aside, depth)) return;
    // spanning units
    const rw = rx1 - rx0;
    var wide: usize = 0;
    for (ids) |k| {
        if (units[k].x1 - units[k].x0 > 0.6 * rw) wide += 1;
    }
    if (wide > 0 and wide < ids.len) {
        var narrow: std.ArrayList(u32) = .empty;
        for (ids) |k| if (units[k].x1 - units[k].x0 <= 0.6 * rw) try narrow.append(a, k);
        if (try gutterAt(a, units, narrow.items, med)) |ng| {
            const sorted = try a.dupe(u32, ids);
            const ByTop = struct {
                u: []Frag,
                fn lt(ctx: @This(), l: u32, r: u32) bool {
                    return ctx.u[l].y0 < ctx.u[r].y0;
                }
            };
            std.mem.sort(u32, sorted, ByTop{ .u = units }, ByTop.lt);
            var seg: std.ArrayList(u32) = .empty;
            for (sorted) |k| {
                // (a wide unit spans only when it crosses the narrow units' gutter: a wide line of the right-hand
                //  box beside a narrow one is part of that box)
                if (units[k].x1 - units[k].x0 > 0.6 * rw and units[k].x0 < ng and units[k].x1 > ng) {
                    try xycut(a, units, seg.items, out, aside, depth + 1);
                    seg = .empty;
                    try out.append(a, k);
                } else try seg.append(a, k);
            }
            try xycut(a, units, seg.items, out, aside, depth + 1);
            return;
        }
    }
    // a gutter that a few lines cross (a title, a date line, a heading, a footer): the stretches between those
    // lines are read on their own, each with its own gutter, and each bridging line where it falls
    if (try bridgeSplit(a, units, ids, med, rx0, rx1, out, aside, depth)) return;
    // strips from the top
    const sorted = try a.dupe(u32, ids);
    const ByTop = struct {
        u: []Frag,
        fn lt(ctx: @This(), l: u32, r: u32) bool {
            if (@abs(ctx.u[l].y0 - ctx.u[r].y0) > 0.5) return ctx.u[l].y0 < ctx.u[r].y0;
            return ctx.u[l].x0 < ctx.u[r].x0;
        }
    };
    std.mem.sort(u32, sorted, ByTop{ .u = units }, ByTop.lt);
    // the widest horizontal gap between strips cuts first: a band of boxes side by side between two full-width
    // tables then becomes a region of its own and finds its gutter (peeling one strip from the top read such
    // boxes line by line across both)
    {
        var bot: f32 = units[sorted[0]].y1;
        var best_gap: f32 = 0;
        var best_at: usize = 0;
        var nstrips: usize = 1;
        var q: usize = 1;
        while (q < sorted.len) : (q += 1) {
            const u = units[sorted[q]];
            if (u.y0 > bot + 0.05 * med) {
                nstrips += 1;
                const gap = u.y0 - bot;
                if (gap > best_gap) {
                    best_gap = gap;
                    best_at = q;
                }
            }
            bot = @max(bot, u.y1);
        }
        if (nstrips >= 3 and best_at > 0 and best_gap >= 0.8 * med) {
            try xycut(a, units, sorted[0..best_at], out, aside, depth + 1);
            try xycut(a, units, sorted[best_at..], out, aside, depth + 1);
            return;
        }
    }
    var bottom: f32 = units[sorted[0]].y1;
    var k: usize = 1;
    while (k < sorted.len) : (k += 1) {
        if (units[sorted[k]].y0 > bottom + 0.05 * med) break;
        bottom = @max(bottom, units[sorted[k]].y1);
    }
    if (k == sorted.len) {
        // one strip: left to right
        const ByX = struct {
            u: []Frag,
            fn lt(ctx: @This(), l: u32, r: u32) bool {
                return ctx.u[l].x0 < ctx.u[r].x0;
            }
        };
        std.mem.sort(u32, sorted, ByX{ .u = units }, ByX.lt);
        try out.appendSlice(a, sorted);
        return;
    }
    try xycut(a, units, sorted[0..k], out, aside, depth + 1);
    try xycut(a, units, sorted[k..], out, aside, depth + 1);
}

// Two boxes side by side with lines crossing between them: the x where the ink crossing is lowest, over a run at
// least 1.2 sizes wide, carrying at most a fifth of the region's ink height. Both sides must hold lines of a third
// of the region's width or more -- a column of labels beside its values is a table, not two boxes.
fn bridgeSplit(a: Allocator, units: []Frag, ids: []u32, med: f32, rx0: f32, rx1: f32, out: *std.ArrayList(u32), aside: *std.ArrayList(u32), depth: u32) anyerror!bool {
    if (ids.len < 6) return false;
    const rw = rx1 - rx0;
    if (rw < 10 * med) return false;
    var ink: f32 = 0;
    for (ids) |k| ink += units[k].y1 - units[k].y0;
    if (ink <= 0) return false;
    const n: usize = @intFromFloat(@ceil(rw));
    const cov = try a.alloc(f32, n + 1);
    @memset(cov, 0);
    for (ids) |k| {
        const u = units[k];
        const h = u.y1 - u.y0;
        var i: usize = @intFromFloat(@max(0, @floor(u.x0 - rx0)));
        const j: usize = @min(n, @as(usize, @intFromFloat(@max(0, @ceil(u.x1 - rx0)))));
        while (i < j) : (i += 1) cov[i] += h;
    }
    // the widest run of low crossing ink, away from both edges
    const limit = 0.2 * ink;
    var best_lo: usize = 0;
    var best_hi: usize = 0;
    var i: usize = 0;
    while (i <= n) {
        if (cov[i] > limit) {
            i += 1;
            continue;
        }
        const lo = i;
        while (i <= n and cov[i] <= limit) i += 1;
        if (lo == 0 or i > n) continue; // a margin, not a gutter
        if (i - lo > best_hi - best_lo) {
            best_lo = lo;
            best_hi = i;
        }
    }
    if (@as(f32, @floatFromInt(best_hi - best_lo)) < 1.2 * med) return false;
    // the gutter: the lowest point of the run
    var g = best_lo;
    for (best_lo..best_hi) |x| {
        if (cov[x] < cov[g]) g = x;
    }
    const gx = rx0 + @as(f32, @floatFromInt(g)) + 0.5;
    var nb: usize = 0;
    var lw: f32 = 0;
    var rwid: f32 = 0;
    var ly = [2]f32{ 1e9, -1e9 };
    var ry = [2]f32{ 1e9, -1e9 };
    for (ids) |k| {
        const u = units[k];
        if (u.x0 < gx and u.x1 > gx) {
            nb += 1;
        } else if (u.x1 <= gx) {
            lw = @max(lw, u.x1 - u.x0);
            ly = .{ @min(ly[0], u.y0), @max(ly[1], u.y1) };
        } else {
            rwid = @max(rwid, u.x1 - u.x0);
            ry = .{ @min(ry[0], u.y0), @max(ry[1], u.y1) };
        }
    }
    // nothing crosses the gutter, though a few lines run into the gap so the plain gutter test missed it: the
    // left side, then the right
    if (nb == 0) {
        if (lw < rw / 3 or rwid < rw / 3) return false;
        if (@min(ly[1], ry[1]) - @max(ly[0], ry[0]) <= 0) return false;
        var ls: std.ArrayList(u32) = .empty;
        var rs: std.ArrayList(u32) = .empty;
        for (ids) |k| {
            if (units[k].x1 <= gx) try ls.append(a, k) else try rs.append(a, k);
        }
        if (ls.items.len == 0 or rs.items.len == 0) return false;
        try xycut(a, units, ls.items, out, aside, depth + 1);
        try xycut(a, units, rs.items, out, aside, depth + 1);
        return true;
    }
    // a narrow side is a box only when it holds a gutter of its own (a small key/value box); a single column of
    // labels beside its values is a table, not two boxes
    if (lw < rw / 3 or rwid < rw / 3) {
        var ls: std.ArrayList(u32) = .empty;
        var rs: std.ArrayList(u32) = .empty;
        for (ids) |k| {
            const u = units[k];
            if (u.x1 <= gx) try ls.append(a, k) else if (u.x0 >= gx) try rs.append(a, k);
        }
        if (lw < rw / 3 and !(try hasGutter(a, units, ls.items, med))) return false;
        if (rwid < rw / 3 and !(try hasGutter(a, units, rs.items, med))) return false;
    }
    if (@min(ly[1], ry[1]) - @max(ly[0], ry[0]) <= 0) return false;
    const sorted = try a.dupe(u32, ids);
    const ByTop = struct {
        u: []Frag,
        fn lt(ctx: @This(), l: u32, r: u32) bool {
            return ctx.u[l].y0 < ctx.u[r].y0;
        }
    };
    std.mem.sort(u32, sorted, ByTop{ .u = units }, ByTop.lt);
    var seg: std.ArrayList(u32) = .empty;
    for (sorted) |k| {
        const u = units[k];
        if (u.x0 < gx and u.x1 > gx) {
            try xycut(a, units, seg.items, out, aside, depth + 1);
            seg = .empty;
            try out.append(a, k);
        } else try seg.append(a, k);
    }
    try xycut(a, units, seg.items, out, aside, depth + 1);
    return true;
}

fn gutterAt(a: Allocator, units: []Frag, ids: []u32, med: f32) !?f32 {
    if (ids.len < 2) return null;
    const sorted = try a.dupe(u32, ids);
    const ByX = struct {
        u: []Frag,
        fn lt(ctx: @This(), l: u32, r: u32) bool {
            return ctx.u[l].x0 < ctx.u[r].x0;
        }
    };
    std.mem.sort(u32, sorted, ByX{ .u = units }, ByX.lt);
    var right: f32 = units[sorted[0]].x1;
    var best: f32 = 0;
    var at: ?f32 = null;
    for (sorted[1..]) |k| {
        const gap = units[k].x0 - right;
        if (gap > best) {
            best = gap;
            at = (units[k].x0 + right) / 2;
        }
        right = @max(right, units[k].x1);
    }
    if (best >= 1.2 * med) return at;
    return null;
}

fn hasGutter(a: Allocator, units: []Frag, ids: []u32, med: f32) !bool {
    return (try gutterAt(a, units, ids, med)) != null;
}

fn spanY(units: []Frag, ids: []u32) [2]f32 {
    var y0: f32 = 1e9;
    var y1: f32 = -1e9;
    for (ids) |k| {
        y0 = @min(y0, units[k].y0);
        y1 = @max(y1, units[k].y1);
    }
    return .{ y0, y1 };
}

fn medSize(units: []Frag, ids: []u32) f32 {
    if (ids.len == 0) return 0;
    var buf: [512]f32 = undefined;
    const n = @min(ids.len, buf.len);
    for (ids[0..n], 0..) |k, j| buf[j] = units[k].size;
    std.mem.sort(f32, buf[0..n], {}, std.sort.asc(f32));
    return buf[n / 2];
}

fn gutterSplit(a: Allocator, units: []Frag, ids: []u32, med: f32, out: *std.ArrayList(u32), aside: *std.ArrayList(u32), depth: u32) anyerror!bool {
    const at = (try gutterAt(a, units, ids, med)) orelse return false;
    var l: std.ArrayList(u32) = .empty;
    var r: std.ArrayList(u32) = .empty;
    for (ids) |k| if (units[k].x1 <= at) try l.append(a, k) else try r.append(a, k);
    if (l.items.len == 0 or r.items.len == 0) return false;
    const ly = spanY(units, l.items);
    const ry = spanY(units, r.items);
    // two columns stand SIDE BY SIDE: units on different rows (a centred byline above a heading) are not columns
    if (@min(ly[1], ry[1]) - @max(ly[0], ry[0]) <= 0) return false;
    // the left column runs on below everything on the right and, somewhere below the right column's end, a gap
    // sets the rest apart: the columns end at that gap, and what follows (a heading, a caption, a table's title)
    // is read after BOTH columns
    {
        var below: std.ArrayList(u32) = .empty;
        for (l.items) |k| try below.append(a, k);
        const ByTop = struct {
            u: []Frag,
            fn lt(ctx: @This(), x: u32, y: u32) bool {
                return ctx.u[x].y0 < ctx.u[y].y0;
            }
        };
        std.mem.sort(u32, below.items, ByTop{ .u = units }, ByTop.lt);
        var right_beyond = false;
        for (r.items) |k| if (units[k].x1 > at) {
            right_beyond = true;
        };
        var cut_y: ?f32 = null;
        var prev_y1: f32 = -1e9;
        for (below.items) |k| {
            const u = units[k];
            if (u.y0 > ry[1] + 0.2 * med and prev_y1 > -1e8 and u.y0 - prev_y1 >= 1.0 * med) {
                cut_y = u.y0 - 0.1;
                break;
            }
            prev_y1 = @max(prev_y1, u.y1);
        }
        if (right_beyond) {
            if (cut_y) |cy| {
                var top: std.ArrayList(u32) = .empty;
                var tail: std.ArrayList(u32) = .empty;
                for (ids) |k| if (units[k].y0 >= cy) try tail.append(a, k) else try top.append(a, k);
                var tail_left = true;
                for (tail.items) |k| if (units[k].x1 > at) {
                    tail_left = false;
                };
                if (tail_left and top.items.len > 0 and tail.items.len > 0) {
                    try xycut(a, units, top.items, out, aside, depth + 1);
                    try xycut(a, units, tail.items, out, aside, depth + 1);
                    return true;
                }
            }
        }
    }
    // a narrower right column in smaller type, shorter than the left one, is an aside: it is read after the flow
    const lm = medSize(units, l.items);
    const rm = medSize(units, r.items);
    if (rm < 0.95 * lm and ry[1] - ry[0] < ly[1] - ly[0] and r.items.len < l.items.len) {
        try xycut(a, units, l.items, out, aside, depth + 1);
        try aside.appendSlice(a, r.items);
        return true;
    }
    try xycut(a, units, l.items, out, aside, depth + 1);
    try xycut(a, units, r.items, out, aside, depth + 1);
    return true;
}

// The bytes to drop when a text ends with a word broken by a hyphen ("versorgungs-" or "versorgungs -"): 0 when
// it does not. Only a letter before the hyphen counts, so a dash after a number or a space-separated dash stays.
fn dehyphen(t: []const u8) usize {
    if (t.len < 3) return 0;
    var n: usize = 0;
    var e = t.len;
    if (t[e - 1] == '-') {
        n = 1;
        e -= 1;
    } else if (e >= 3 and t[e - 2] == 0xC2 and t[e - 1] == 0xAD) {
        n = 2;
        e -= 2;
    } else if (e >= 4 and t[e - 3] == 0xE2 and t[e - 2] == 0x80 and t[e - 1] == 0x90) {
        // (U+2010, the hyphen an ActualText gives for a hyphen drawn at a line end)
        n = 3;
        e -= 3;
    } else return 0;
    if (e > 0 and t[e - 1] == ' ') {
        n += 1;
        e -= 1;
    }
    if (e == 0) return 0;
    const c = t[e - 1];
    if (!(std.ascii.isAlphabetic(c) or c >= 0x80)) return 0;
    if (e >= 2 and t[e - 2] == ' ') return 0; // a one-letter word before a dash is not a broken word
    if (compoundBreak(t)) return 0;
    return n;
}

// TRUE when a text ends with a compound broken after one of its own hyphens ("two-hundred-"): the hyphen is
// part of the word and stays when the line is joined.
fn compoundBreak(t: []const u8) bool {
    var e = t.len;
    while (e > 0 and t[e - 1] == ' ') e -= 1;
    if (e < 3 or t[e - 1] != '-') return false;
    var k = e - 1;
    while (k > 0 and t[k - 1] != ' ' and t[k - 1] != '\n') k -= 1;
    const word = t[k .. e - 1];
    return word.len > 0 and std.ascii.isAlphabetic(word[word.len - 1]) and std.mem.indexOfScalar(u8, word, '-') != null;
}

fn hasLower(t: []const u8) bool {
    var view = std.unicode.Utf8View.init(t) catch return true;
    var it = view.iterator();
    while (it.nextCodepoint()) |cp| {
        if (cp < 128 and std.ascii.isLower(@intCast(cp))) return true;
        if (cp >= 0xDF and cp <= 0xFF and cp != 0xF7) return true;
    }
    return false;
}

fn startsQuote(t: []const u8) bool {
    const qs = [_][]const u8{ "\"", "'", "\u{201C}", "\u{2018}", "\u{00AB}", "\u{201E}" };
    for (qs) |q| if (std.mem.startsWith(u8, t, q)) return true;
    return false;
}

// Line numbers in a gutter: a column of monospaced integers counting up, each beside a monospaced line of code.
fn dropLineNumbers(frags: []Frag) void {
    var n: usize = 0;
    var beside: usize = 0;
    for (frags) |f| {
        if (!f.mono or !isInt(f.text) or f.text.len > 5) continue;
        n += 1;
        for (frags) |o| {
            if (o.mono and !isInt(o.text) and @abs(o.base - f.base) < 0.3 * f.size and o.x0 > f.x1 and o.x0 - f.x1 < 12 * f.size) {
                beside += 1;
                break;
            }
        }
    }
    if (n < 3 or beside * 2 < n) return;
    // the numbers, top to bottom, count up by one (a column of figures in code does not)
    var vals: [4096][2]f32 = undefined;
    var m: usize = 0;
    for (frags) |f| {
        if (!f.mono or !isInt(f.text) or f.text.len > 5 or m >= vals.len) continue;
        vals[m] = .{ f.base, @floatFromInt(std.fmt.parseInt(u32, f.text, 10) catch 0) };
        m += 1;
    }
    const ByB = struct {
        fn lt(_: void, l: [2]f32, r: [2]f32) bool {
            return l[0] < r[0];
        }
    };
    std.mem.sort([2]f32, vals[0..m], {}, ByB.lt);
    var steps: usize = 0;
    for (1..m) |q| {
        if (vals[q][1] - vals[q - 1][1] == 1) steps += 1;
    }
    if (steps * 10 < (m - 1) * 8) return;
    for (frags) |*f| {
        if (f.mono and isInt(f.text) and f.text.len <= 5) f.text = "";
    }
}

// A block in a monospaced font that reads as prose: at least two sentence ends, and code punctuation in under
// one character in a hundred.
fn isMonoProse(t: []const u8) bool {
    var ends: usize = 0;
    var punct: usize = 0;
    for (t, 0..) |c, i| {
        if ((c == '.' or c == '?' or c == '!') and (i + 1 == t.len or t[i + 1] == ' ' or t[i + 1] == '\n')) ends += 1;
        switch (c) {
            '{', '}', '[', ']', '(', ')', ';', '=', '<', '>', '#', '$', '_', '"', '*', '/', '\\' => punct += 1,
            else => {},
        }
    }
    return ends >= 2 and punct * 100 < t.len;
}

fn startsListMarker(t: []const u8) usize {
    // returns the byte length of the marker (with its trailing space), 0 when the text does not start a list item
    const bullets = [_][]const u8{ "\u{2022}", "\u{25E6}", "\u{25AA}", "\u{25CF}", "\u{25CB}", "\u{25A0}", "\u{2023}", "\u{2043}", "\u{2013}", "\u{2192}", "\u{2713}", "\u{2714}", "-", "*", "\u{00B7}", "\u{203B}", "\u{25C6}", "\u{25C7}", "\u{25B6}", "\u{25BA}", "\u{27A2}", "\u{2014}", "\u{25A1}", "\u{2610}", "\u{2611}", "\u{2612}", "\u{30FB}" };
    if (otherListMarker(t)) |n| return n;
    for (bullets) |b| {
        if (std.mem.startsWith(u8, t, b)) {
            var e = b.len;
            if (e < t.len and t[e] == ' ') e += 1 else if (b.len == 1) return 0;
            return e;
        }
    }
    // a check box typed in ASCII: "[x] ", "[X] " or "[ ] "
    if (t.len >= 5 and t[0] == '[' and t[2] == ']' and t[3] == ' ' and (t[1] == 'x' or t[1] == 'X' or t[1] == ' ')) return 4;
    // a bracketed marker: (a) (iv) (12) or [3], then a space
    if (t.len >= 4 and (t[0] == '(' or t[0] == '[')) {
        const close: u8 = if (t[0] == '(') ')' else ']';
        var j: usize = 1;
        var digits = true;
        var letters = true;
        while (j < t.len and j <= 4 and t[j] != close) : (j += 1) {
            if (!(t[j] >= '0' and t[j] <= '9')) digits = false;
            if (!std.ascii.isLower(t[j])) letters = false;
        }
        const n = j - 1;
        const ok_inner = n >= 1 and (digits or (letters and (n == 1 or std.mem.indexOfNone(u8, t[1..j], "ivxlc") == null)));
        // (a square bracket holds a number only: [a] is an editor's note, not a list)
        if (ok_inner and !(close == ']' and !digits) and j + 1 < t.len and t[j] == close and t[j + 1] == ' ') return j + 2;
    }
    // the decimal digits of another script (Arabic-Indic, Persian, Devanagari, Bengali, Thai, Khmer ...), then a full
    // stop, a bracket, a dash or the Urdu full stop, then a space
    {
        var j: usize = 0;
        var nd: usize = 0;
        while (j + 1 < t.len and nd < 3) {
            const sl = std.unicode.utf8ByteSequenceLength(t[j]) catch break;
            if (sl < 2 or j + sl > t.len) break;
            const cp = std.unicode.utf8Decode(t[j .. j + sl]) catch break;
            if (!isScriptDigit(cp)) break;
            j += sl;
            nd += 1;
        }
        if (nd > 0 and j < t.len) {
            var m: usize = 0;
            if (t[j] == '.' or t[j] == ')' or t[j] == '-') m = 1 else if (std.mem.startsWith(u8, t[j..], "\u{06D4}")) m = 2;
            if (m > 0 and j + m < t.len and t[j + m] == ' ') return j + m + 1;
        }
    }
    var i: usize = 0;
    while (i < t.len and i < 3 and t[i] >= '0' and t[i] <= '9') i += 1;
    if (i == 0) {
        // a roman numeral, all lower or all upper case: i. ii. iv) ... XII.
        var r: usize = 0;
        const lower = t.len > 0 and std.ascii.isLower(t[0]);
        while (r < t.len and r < 5 and std.mem.indexOfScalar(u8, if (lower) "ivxlc" else "IVXLC", t[r]) != null) r += 1;
        if (r >= 1 and r + 1 < t.len and (t[r] == '.' or t[r] == ')') and t[r + 1] == ' ' and !(r == 1 and !lower and t[r] == '.')) return r + 2;
    }
    if (i == 0 and t.len >= 2 and std.ascii.isLower(t[0])) i = 1;
    if (i > 0 and i + 1 < t.len and (t[i] == '.' or t[i] == ')') and t[i + 1] == ' ') return i + 2;
    // digits and a full stop, then the text itself: Chinese sets "1.本报告" with no space after the number
    if (i > 0 and i + 3 < t.len and t[i] == '.' and t[i + 1] >= 0xE4 and t[i + 1] <= 0xE9) return i + 1;
    return 0;
}

// List markers in the conventions documents in many languages use, each followed by a space (or, for a full-width
// CJK marker, by the text itself): "1.1" / "1.1." / "2.3.4", "1-", "1.ª" / "1.º", "（1）" / "（一）", a letter of any
// script in brackets "(क)" / "(א)", a single non-Latin letter then "." or ")" ("א.", "б)", "α)").
fn otherListMarker(t: []const u8) ?usize {
    // multi-level decimal and dash forms
    {
        var i: usize = 0;
        var groups: usize = 0;
        var numberlike = false; // "850.00": a group of three digits, or a later group with a leading zero
        while (i < t.len) {
            var d: usize = 0;
            const gstart = i;
            while (i < t.len and t[i] >= '0' and t[i] <= '9' and d < 3) : (i += 1) d += 1;
            if (d == 0) break;
            if (d > 2 or (groups > 0 and d > 1 and t[gstart] == '0')) numberlike = true;
            groups += 1;
            if (i < t.len and t[i] == '.' and i + 1 < t.len and t[i + 1] >= '0' and t[i + 1] <= '9') {
                i += 1;
                continue;
            }
            break;
        }
        if (groups >= 2 and !numberlike) {
            var e = i;
            if (e < t.len and t[e] == '.') e += 1;
            if (e < t.len and t[e] == ' ') return e + 1;
        }
        if (groups == 1 and i + 1 < t.len and t[i] == '-' and t[i + 1] == ' ') return i + 2;
        // "1°" / "2º": a number and the ordinal sign, then a space
        if (groups == 1 and i + 2 < t.len and (std.mem.startsWith(u8, t[i..], "\u{00B0} ") or std.mem.startsWith(u8, t[i..], "\u{00BA} "))) return i + 3;
        if (groups == 1 and i + 3 < t.len and t[i] == '.' and (std.mem.startsWith(u8, t[i + 1 ..], "\u{00AA} ") or std.mem.startsWith(u8, t[i + 1 ..], "\u{00BA} "))) return i + 4;
    }
    // the Persian "alef" marker, three letters: "الف)"
    if (std.mem.startsWith(u8, t, "الف) ")) return 9;
    var view = std.unicode.Utf8View.init(t) catch return null;
    var it = view.iterator();
    const c0 = it.nextCodepoint() orelse return null;
    // a circled or bracketed digit as one character: "①", "❶", "⑴", "⒈" -- then a space, or the text itself in a
    // script written without spaces
    if ((c0 >= 0x2460 and c0 <= 0x249B) or (c0 >= 0x2776 and c0 <= 0x2793)) {
        const e = it.i;
        if (e < t.len and t[e] == ' ') return e + 1;
        if (std.mem.startsWith(u8, t[e..], "\u{3000}")) return e + 3;
        var v2 = std.unicode.Utf8View.init(t[e..]) catch return null;
        var it2 = v2.iterator();
        if (it2.nextCodepoint()) |nx| if (isNoSpaceCp(nx)) return e;
        return null;
    }
    // full-width digits then a full-width full stop, an ideographic comma or a full-width bracket ("１．", "２、",
    // "３）"), and a CJK numeral or a katakana letter then the ideographic comma ("一、", "イ、")
    {
        var nd: usize = 0;
        var cp = c0;
        while (((cp >= 0xFF10 and cp <= 0xFF19) or (cp >= '0' and cp <= '9')) and nd < 2) {
            nd += 1;
            cp = it.nextCodepoint() orelse return null;
        }
        const cjk_num = std.mem.indexOfScalar(u21, &[_]u21{ 0x4E00, 0x4E8C, 0x4E09, 0x56DB, 0x4E94, 0x516D, 0x4E03, 0x516B, 0x4E5D, 0x5341 }, c0) != null;
        const kana = c0 >= 0x30A1 and c0 <= 0x30FA;
        var ok = false;
        if (nd > 0 and (cp == 0xFF0E or cp == 0x3001 or cp == 0xFF09)) ok = true;
        if (nd == 0 and (cjk_num or kana)) {
            const nx = it.nextCodepoint() orelse return null;
            if (nx == 0x3001 or nx == 0xFF0E) ok = true;
        }
        if (ok) {
            var e = it.i;
            if (e < t.len and t[e] == ' ') e += 1 else if (std.mem.startsWith(u8, t[e..], "\u{3000}")) e += 3;
            if (e < t.len) return e;
            return null;
        }
        it = view.iterator();
        _ = it.nextCodepoint();
    }
    // full-width brackets round digits or CJK numerals
    if (c0 == 0xFF08) {
        var n: usize = 0;
        var ok = true;
        while (it.nextCodepoint()) |cp| {
            if (cp == 0xFF09) break;
            n += 1;
            const numeral = (cp >= '0' and cp <= '9') or (cp >= 0xFF10 and cp <= 0xFF19) or std.mem.indexOfScalar(u21, &[_]u21{ 0x4E00, 0x4E8C, 0x4E09, 0x56DB, 0x4E94, 0x516D, 0x4E03, 0x516B, 0x4E5D, 0x5341 }, cp) != null;
            if (!numeral or n > 3) ok = false;
        }
        if (ok and n >= 1 and it.i < t.len) {
            var e = it.i;
            if (t[e] == ' ') e += 1;
            return e;
        }
        return null;
    }
    // a reference number in square brackets, in the digits of another script: "[۱]"
    if (c0 == '[') {
        var n: usize = 0;
        while (it.nextCodepoint()) |cp| {
            if (cp == ']') break;
            n += 1;
            if (!isScriptDigit(cp) or n > 3) return null;
        } else return null;
        if (n >= 1 and it.i < t.len and t[it.i] == ' ') return it.i + 1;
        return null;
    }
    // a letter of any non-Latin script in brackets
    if (c0 == '(') {
        const l = it.nextCodepoint() orelse return null;
        if (l < 0x0370 or isMarkCp(l)) return null;
        var close = it.nextCodepoint() orelse return null;
        while (isMarkCp(close)) close = it.nextCodepoint() orelse return null; // a vowel sign on the letter
        if (close != ')') return null;
        if (it.i < t.len and t[it.i] == ' ') return it.i + 1;
        return null;
    }
    // a single non-Latin letter then "." or ")"
    // (Thai consonants, Hangul syllables and kana count too: "ก.", "가.", "ア)")
    const own_letter = (c0 >= 0x0904 and c0 <= 0x0939) or (c0 >= 0x0E01 and c0 <= 0x0E2E) or (c0 >= 0xAC00 and c0 <= 0xD7A3) or (c0 >= 0x3041 and c0 <= 0x30FA) or (c0 >= 0x1200 and c0 <= 0x135A) or (c0 >= 0x10D0 and c0 <= 0x10FA);
    if (c0 >= 0x0370 and (isLtrCp(c0) or isRtlCp(c0) or own_letter) and !isMarkCp(c0)) {
        const p = it.nextCodepoint() orelse return null;
        // (or a dash, the Arabic convention: "أ-", "ب-")
        if ((p == '.' or p == ')' or p == '-') and it.i < t.len and t[it.i] == ' ') return it.i + 1;
        // a katakana letter alone, set apart before its text, is the iroha marker of Japanese documents ("ア")
        // (the markers of the a-i-u-e-o order and the i-ro-ha order only: a letter-spaced title starts with
        //  any letter -- "ダ イ ヤ")
        const iroha = [_]u21{ 0x30A2, 0x30A4, 0x30A6, 0x30A8, 0x30AA, 0x30AB, 0x30AD, 0x30AF, 0x30B1, 0x30B3, 0x30ED, 0x30CF, 0x30CB, 0x30DB, 0x30D8, 0x30C8 };
        if (std.mem.indexOfScalar(u21, &iroha, c0) != null and p == ' ' and t.len == it.i + 1) return it.i;
    }
    return null;
}

fn normFurniture(a: Allocator, t: []const u8) ![]const u8 {
    const out = try a.dupe(u8, t);
    for (out) |*c| {
        if (c.* >= '0' and c.* <= '9') c.* = '#';
    }
    return out;
}

fn isPageNumber(t: []const u8) bool {
    if (pageNumberAnyLanguage(t)) return true;
    var lower_buf: [64]u8 = undefined;
    if (t.len > 40) return false;
    const l = std.ascii.lowerString(lower_buf[0..t.len], t);
    var s = l;
    if (std.mem.startsWith(u8, s, "page ")) s = s[5..];
    var i: usize = 0;
    while (i < s.len and s[i] >= '0' and s[i] <= '9') i += 1;
    if (i == 0) return false;
    if (i == s.len) return true;
    const rest = std.mem.trim(u8, s[i..], " ");
    if (std.mem.startsWith(u8, rest, "of ") or std.mem.startsWith(u8, rest, "/")) {
        const tail = std.mem.trim(u8, rest[if (rest[0] == '/') 1 else 3..], " ");
        if (tail.len == 0) return false;
        for (tail) |c| if (c < '0' or c > '9') return false;
        return true;
    }
    return false;
}

// A page number in any language: a short line holding one or two small numbers (the second, a page count, not
// below the first), at most three words and the usual separators -- "Seite 1 von 2", "1/1. oldal", "Strona 2 z 3",
// "- 3 -", and the same with Arabic-script digits. No word list: the words are whatever the language uses.
fn pageNumberAnyLanguage(t: []const u8) bool {
    var view = std.unicode.Utf8View.init(t) catch return false;
    var it = view.iterator();
    var nums: [3]u32 = undefined;
    var nn: usize = 0;
    var words: usize = 0;
    var cps: usize = 0;
    var cur: u32 = 0;
    var digits: usize = 0;
    var in_word = false;
    var word_len: usize = 0;
    var words_after_last_num: usize = 0;
    var between_ok = false; // a word or a slash stands between the two numbers ("1 von 2", "1/2"), not a full stop ("1.2")
    while (true) {
        const cpo = it.nextCodepoint();
        cps += 1;
        if (cps > 32) return false;
        const cp: u21 = cpo orelse ' ';
        var dv: ?u32 = null;
        if (cp >= '0' and cp <= '9') dv = cp - '0' else if (cp >= 0x0660 and cp <= 0x0669) dv = cp - 0x0660 else if (cp >= 0x06F0 and cp <= 0x06F9) dv = cp - 0x06F0;
        if (dv) |d| {
            if (in_word) return false; // a digit inside a word: a code, not a page number
            cur = cur * 10 + d;
            digits += 1;
            if (digits > 3) return false;
            if (cpo == null) break;
            continue;
        }
        if (digits > 0) {
            if (nn >= 2) return false;
            nums[nn] = cur;
            nn += 1;
            cur = 0;
            digits = 0;
            words_after_last_num = 0;
        }
        const letter = isLtrCp(cp) or isRtlCp(cp) or (cp >= 0x0400 and cp <= 0x04FF) or (cp >= 0x1200 and cp <= 0x137F) or (cp >= 0x0900 and cp <= 0x0E7F);
        if (letter) {
            if (!in_word) {
                words += 1;
                word_len = 0;
                if (words > 3) return false;
                if (nn > 0) {
                    words_after_last_num += 1;
                    if (nn == 1) between_ok = true;
                }
            }
            in_word = true;
            word_len += 1;
            if (word_len > 12) return false;
        } else {
            in_word = false;
            // separators a page number uses; anything else (a colon, a comma, an at sign) is a sentence or a contact line
            const sep = cp == ' ' or cp == '/' or cp == '.' or cp == '-' or cp == 0x2013 or cp == 0x2014 or cp == '|' or cp == 0x00B7 or cp == '(' or cp == ')' or cp == 0x00A0 or cp == 0x0640;
            if (!sep) return false;
            if (nn == 1 and cp == '/') between_ok = true;
        }
        if (cpo == null) break;
    }
    if (nn == 0) return false;
    if (nums[0] == 0) return false;
    // one number comes LAST (or alone): "Seite 3", "- 3 -"; a number first and words after is a numbered heading
    if (nn == 1) return words_after_last_num == 0;
    // two numbers: a page and a count, apart by a word or a slash; "1.2 Background" is a numbered heading
    if (!between_ok or nums[1] < nums[0]) return false;
    return words_after_last_num <= 1;
}

pub const Result = struct {
    arena: std.heap.ArenaAllocator,
    pages: u32 = 0,
    glyphs: usize = 0,
    version: []const u8 = "",
    encrypted: bool = false,
    tagged: bool = false,
    page_heights: []f32 = &.{}, // each page's height in points, from its crop box (or media box)
    blocks: []Block = &.{},
    text: []const u8 = "",
    images: []ImageOut = &.{}, // the page images, in page order (a scan is one image and no text)

    pub fn deinit(r: *Result) void {
        r.arena.deinit();
    }
};

/// A page image as the reader hands it out: 8-bit samples with `ncomp` channels (1 gray, 3 RGB, 4 CMYK) when it could
/// decode them, the raw JPEG bytes when the stream is DCT-encoded, or nothing when the encoding is not read (JPX,
/// CCITT, JBIG2, a colour space it does not know, an image too large).
pub const ImageKind = enum { samples, jpeg, unsupported };
pub const ImageOut = struct {
    page: u32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    w: u32,
    h: u32,
    bpc: u32,
    ncomp: u32,
    filter: []const u8,
    kind: ImageKind,
    data: []const u8,
};

/// The image as a 24-bit BMP file (BGR, rows padded to four bytes, bottom-up), for a decoder that reads files.
pub fn imageBmp(a: Allocator, img: ImageOut) ![]u8 {
    if (img.kind != .samples) return error.NotSamples;
    const w: usize = img.w;
    const h: usize = img.h;
    const rowlen = (w * 3 + 3) & ~@as(usize, 3);
    const size = 54 + rowlen * h;
    const out = try a.alloc(u8, size);
    @memset(out, 0);
    out[0] = 'B';
    out[1] = 'M';
    std.mem.writeInt(u32, out[2..6], @intCast(size), .little);
    std.mem.writeInt(u32, out[10..14], 54, .little);
    std.mem.writeInt(u32, out[14..18], 40, .little);
    std.mem.writeInt(i32, out[18..22], @intCast(w), .little);
    std.mem.writeInt(i32, out[22..26], @intCast(h), .little);
    std.mem.writeInt(u16, out[26..28], 1, .little);
    std.mem.writeInt(u16, out[28..30], 24, .little);
    std.mem.writeInt(u32, out[34..38], @intCast(rowlen * h), .little);
    std.mem.writeInt(u32, out[38..42], 2835, .little);
    std.mem.writeInt(u32, out[42..46], 2835, .little);
    const nc: usize = img.ncomp;
    var y: usize = 0;
    while (y < h) : (y += 1) {
        const dst = out[54 + (h - 1 - y) * rowlen ..];
        const src = img.data[y * w * nc ..];
        var x: usize = 0;
        while (x < w) : (x += 1) {
            var r: u8 = 0;
            var g: u8 = 0;
            var b: u8 = 0;
            switch (nc) {
                1 => {
                    r = src[x];
                    g = r;
                    b = r;
                },
                3 => {
                    r = src[x * 3];
                    g = src[x * 3 + 1];
                    b = src[x * 3 + 2];
                },
                4 => {
                    const c: u32 = src[x * 4];
                    const m: u32 = src[x * 4 + 1];
                    const yy: u32 = src[x * 4 + 2];
                    const k: u32 = src[x * 4 + 3];
                    r = @intCast((255 - c) * (255 - k) / 255);
                    g = @intCast((255 - m) * (255 - k) / 255);
                    b = @intCast((255 - yy) * (255 - k) / 255);
                },
                else => {},
            }
            dst[x * 3] = b;
            dst[x * 3 + 1] = g;
            dst[x * 3 + 2] = r;
        }
    }
    return out;
}

// the number of components of a colour space, and the palette of an indexed one (base components, hival, lookup)
const ColorInfo = struct { n: u32 = 0, index_base: u32 = 0, index_hival: u32 = 0, index_lookup: []const u8 = &.{} };

fn colorInfo(d: *Doc, cs: Obj, depth: u32) ColorInfo {
    if (depth > 4) return .{};
    const csr = d.resolve(cs);
    switch (csr) {
        .name => |nm| {
            if (eq(nm, "DeviceGray") or eq(nm, "G") or eq(nm, "CalGray")) return .{ .n = 1 };
            if (eq(nm, "DeviceRGB") or eq(nm, "RGB") or eq(nm, "CalRGB")) return .{ .n = 3 };
            if (eq(nm, "DeviceCMYK") or eq(nm, "CMYK")) return .{ .n = 4 };
            return .{};
        },
        .arr => |arr| {
            if (arr.len == 0) return .{};
            const fam = d.resolve(arr[0]);
            if (fam != .name) return .{};
            if (eq(fam.name, "ICCBased")) {
                if (arr.len < 2) return .{ .n = 3 };
                const stv = d.resolve(arr[1]);
                if (stv == .stream) {
                    if (numOf(d.get(stv.stream.dict, "N"))) |ncomp| return .{ .n = @intFromFloat(ncomp) };
                }
                return .{ .n = 3 };
            }
            if (eq(fam.name, "CalRGB") or eq(fam.name, "Lab")) return .{ .n = 3 };
            if (eq(fam.name, "CalGray")) return .{ .n = 1 };
            if (eq(fam.name, "DeviceGray") or eq(fam.name, "DeviceRGB") or eq(fam.name, "DeviceCMYK")) return colorInfo(d, arr[0], depth + 1);
            if (eq(fam.name, "Indexed") or eq(fam.name, "I")) {
                if (arr.len < 4) return .{};
                const base = colorInfo(d, arr[1], depth + 1);
                if (base.n == 0 or base.index_base != 0) return .{};
                const hival = numOf(d.resolve(arr[2])) orelse return .{};
                const lk = d.resolve(arr[3]);
                var lookup: []const u8 = &.{};
                if (lk == .str) lookup = lk.str else if (lk == .stream) lookup = d.decode(lk.stream) catch return .{} else return .{};
                return .{ .n = base.n, .index_base = base.n, .index_hival = @intFromFloat(hival), .index_lookup = lookup };
            }
            return .{};
        },
        else => return .{},
    }
}

// the image's samples as 8-bit channels, from its stream: one byte per component per pixel
fn imageSamples(d: *Doc, a: Allocator, img: ImageRef, ci: ColorInfo, invert: bool) ![]const u8 {
    const raw = try d.decode(img.st);
    const w: usize = img.w;
    const h: usize = img.h;
    const bpc: usize = img.bpc;
    const nin: usize = if (ci.index_base != 0) 1 else ci.n;
    const nout: usize = ci.n;
    const rowbits = w * nin * bpc;
    const rowbytes = (rowbits + 7) / 8;
    if (raw.len < rowbytes * h) return error.ShortImage;
    const out = try a.alloc(u8, w * h * nout);
    const maxv: u32 = (@as(u32, 1) << @intCast(bpc)) - 1;
    var y: usize = 0;
    while (y < h) : (y += 1) {
        const row = raw[y * rowbytes ..];
        var x: usize = 0;
        while (x < w * nin) : (x += 1) {
            var v: u32 = 0;
            switch (bpc) {
                8 => v = row[x],
                16 => v = row[x * 2],
                1, 2, 4 => {
                    const bit = x * bpc;
                    const byte = row[bit / 8];
                    const shift: u3 = @intCast(8 - bpc - (bit % 8));
                    v = (byte >> shift) & @as(u8, @intCast(maxv));
                    v = v * 255 / maxv;
                },
                else => return error.UnsupportedDepth,
            }
            if (bpc == 1 and ci.index_base == 0 and invert) v = 255 - v;
            if (ci.index_base != 0) {
                // (the sample is an index into the palette; bpc 1-8 indices come scaled above, so undo that)
                var iv: u32 = v;
                if (bpc < 8) iv = (v * maxv + 127) / 255;
                const nb: usize = ci.index_base;
                const pi = (y * w + x) * nout;
                var c: usize = 0;
                while (c < nb) : (c += 1) {
                    const li = @as(usize, iv) * nb + c;
                    out[pi + c] = if (li < ci.index_lookup.len) ci.index_lookup[li] else 0;
                }
            } else {
                out[y * w * nout + x] = @intCast(v);
            }
        }
    }
    return out;
}

// every image drawn on the pages, materialised while the file's bytes are still alive
fn collectImages(d: *Doc, a: Allocator, page_list: []const Page) ![]ImageOut {
    var out: std.ArrayList(ImageOut) = .empty;
    for (page_list, 0..) |pg, pi| {
        for (pg.images) |img| {
            var filt: []const u8 = "";
            var dct = false;
            var nfilt: usize = 0;
            const f = d.get(img.st.dict, "Filter");
            switch (f) {
                .name => |nm| {
                    filt = nm;
                    nfilt = 1;
                    dct = eq(nm, "DCTDecode") or eq(nm, "DCT");
                },
                .arr => |arr| {
                    nfilt = arr.len;
                    if (arr.len > 0) {
                        const last = d.resolve(arr[arr.len - 1]);
                        if (last == .name) {
                            filt = last.name;
                            dct = eq(last.name, "DCTDecode") or eq(last.name, "DCT");
                        }
                    }
                },
                else => {},
            }
            var o = ImageOut{ .page = @intCast(pi + 1), .x0 = img.x0, .y0 = img.y0, .x1 = img.x1, .y1 = img.y1, .w = img.w, .h = img.h, .bpc = img.bpc, .ncomp = 0, .filter = try a.dupe(u8, filt), .kind = .unsupported, .data = &.{} };
            const too_big = @as(u64, img.w) * @as(u64, img.h) > 80_000_000;
            if (dct and nfilt == 1 and !too_big) {
                o.kind = .jpeg;
                o.data = try a.dupe(u8, img.st.raw);
                o.ncomp = 3;
            } else if (!dct and !too_big) {
                const mask = d.get(img.st.dict, "ImageMask");
                var ci = colorInfo(d, d.get(img.st.dict, "ColorSpace"), 0);
                if (mask == .boolean and mask.boolean) ci = .{ .n = 1 };
                var invert = false;
                const dec = d.get(img.st.dict, "Decode");
                if (dec == .arr and dec.arr.len >= 2) {
                    if (numOf(d.resolve(dec.arr[0]))) |d0| invert = d0 > 0.5;
                }
                if (ci.n > 0 and ci.n <= 4) {
                    if (imageSamples(d, a, img, ci, invert)) |samples| {
                        o.kind = .samples;
                        o.ncomp = ci.n;
                        o.data = samples;
                    } else |_| {}
                }
            }
            try out.append(a, o);
        }
    }
    return out.items;
}

pub const ReadError = error{ NotPdf, Encrypted, NoPages, OutOfMemory };

/// Reads a PDF held in `bytes`. The result owns its memory (one arena): call deinit.
pub fn read(gpa: Allocator, bytes: []const u8) !Result {
    return readOcr(gpa, bytes, &.{}, &.{});
}

/// Reads a PDF, and a page that has no text layer reads its OCR lines instead (O4): they enter the layout as
/// fragments, so tables, lists, headings, furniture and reading order come from the reader's own rules.
pub fn readOcr(gpa: Allocator, bytes: []const u8, ocr: []const OcrLine, marks: []const OcrMark) !Result {
    var res = Result{ .arena = std.heap.ArenaAllocator.init(gpa) };
    errdefer res.arena.deinit();
    const a = res.arena.allocator();
    if (bytes.len < 8 or std.mem.indexOf(u8, bytes[0..@min(bytes.len, 1024)], "%PDF") == null) return error.NotPdf;
    var d = try Doc.init(a, bytes);
    res.version = try a.dupe(u8, d.version); // the file's bytes are freed when read returns: nothing may point into them
    if (d.encrypted) {
        res.encrypted = true;
        return error.Encrypted;
    }

    // the pages, in page-tree order
    var pages: std.ArrayList(struct { dict: *Dict, res: ?*Dict, box: [4]f64 }) = .empty;
    const Walk = struct {
        fn go(dd: *Doc, al: Allocator, node: *Dict, res_in: ?*Dict, box_in: [4]f64, list: anytype, depth: u32) !void {
            if (depth > 64 or list.items.len > 100000) return;
            var resd = res_in;
            if (dd.dictOf(node.get("Resources") orelse .nul)) |r| resd = r;
            var box = box_in;
            const mb = dd.get(node, "CropBox");
            const mb2 = if (mb == .arr) mb else dd.get(node, "MediaBox");
            if (mb2 == .arr and mb2.arr.len >= 4) box = .{ nv(dd.resolve(mb2.arr[0])), nv(dd.resolve(mb2.arr[1])), nv(dd.resolve(mb2.arr[2])), nv(dd.resolve(mb2.arr[3])) };
            const kids = dd.get(node, "Kids");
            if (kids == .arr) {
                for (kids.arr) |kd| if (dd.dictOf(kd)) |kdd| try go(dd, al, kdd, resd, box, list, depth + 1);
                return;
            }
            try list.append(al, .{ .dict = node, .res = resd, .box = box });
        }
    };
    if (d.catalog()) |cat| {
        if (d.dictOf(cat.get("Pages") orelse .nul)) |root| try Walk.go(&d, a, root, null, .{ 0, 0, 612, 792 }, &pages, 0);
        if (cat.get("StructTreeRoot") != null) d.tagged = true;
    }
    res.tagged = d.tagged;
    if (pages.items.len == 0) return error.NoPages;
    res.pages = @intCast(pages.items.len);

    var text_bytes: std.ArrayList(u8) = .empty;
    var fonts: std.AutoHashMapUnmanaged(usize, *Font) = .empty;
    var page_list: std.ArrayList(Page) = .empty;
    for (pages.items) |pg| {
        var glyphs: std.ArrayList(Glyph) = .empty;
        var rules: std.ArrayList(Rule) = .empty;
        var dots: std.ArrayList(Rule) = .empty;
        var fills: std.ArrayList(Rule) = .empty;
        var images: std.ArrayList(ImageRef) = .empty;
        var it = Interp{ .d = &d, .a = a, .glyphs = &glyphs, .rules = &rules, .dots = &dots, .fills = &fills, .images = &images, .text = &text_bytes, .fonts = &fonts, .page_top = pg.box[3], .page_left = pg.box[0] };
        const contents = d.resolve(pg.dict.get("Contents") orelse .nul);
        var data: std.ArrayList(u8) = .empty;
        switch (contents) {
            .stream => |st| if (d.decode(st)) |x| try data.appendSlice(a, x) else |_| {},
            .arr => |arr| for (arr) |c| {
                const cr = d.resolve(c);
                if (cr == .stream) {
                    if (d.decode(cr.stream)) |x| {
                        try data.appendSlice(a, x);
                        try data.append(a, '\n');
                    } else |_| {}
                }
            },
            else => {},
        }
        it.run(data.items, pg.res) catch {};
        res.glyphs += glyphs.items.len;
        try page_list.append(a, .{ .glyphs = glyphs.items, .rules = rules.items, .dots = dots.items, .fills = fills.items, .images = images.items, .width = @floatCast(pg.box[2] - pg.box[0]), .height = @floatCast(pg.box[3] - pg.box[1]) });
    }
    res.images = collectImages(&d, a, page_list.items) catch &.{};
    const tb = text_bytes.items;
    // (a scanned page read through OCR is read in printed points: its blocks' places and sizes too)
    if (ocr.len > 0) {
        for (page_list.items) |*pg| {
            if (pg.glyphs.len == 0) pg.* = try ocrPrinted(a, pg.*);
        }
    }
    {
        var hs = try a.alloc(f32, page_list.items.len);
        for (page_list.items, 0..) |pg, k| hs[k] = pg.height;
        res.page_heights = hs;
    }

    // fragments, tables and reading order, page by page
    var blocks: std.ArrayList(Block) = .empty;
    var all_frags: std.ArrayList(Frag) = .empty;
    var frag_page_start: std.ArrayList(usize) = .empty;
    var ocr_read: std.ArrayList(bool) = .empty; // per page: its text was read through OCR
    for (page_list.items, 0..) |pg_read, pi| {
        // a scanned page (no glyph) read through OCR also takes the rules, dots and fills found in its pixels
        const pg = if (pg_read.glyphs.len == 0 and marks.len > 0) try withOcrMarks(a, pg_read, @intCast(pi + 1), marks) else pg_read;
        try frag_page_start.append(a, all_frags.items.len);
        var frags: std.ArrayList(Frag) = .empty;
        try fragments(a, pg, @intCast(pi + 1), tb, &frags);
        const by_ocr = frags.items.len == 0 and ocr.len > 0;
        if (by_ocr) try ocrFragments(a, pg, @intCast(pi + 1), ocr, &frags);
        try ocr_read.append(a, by_ocr and frags.items.len > 0);
        for (frags.items) |*f| {
            const rtl = isRtlCp(firstCp(f.text));
            for (pg.dots) |dt| {
                const cy = (dt.y0 + dt.y1) / 2;
                if (cy < f.y0 - 0.1 * f.size or cy > f.y1 + 0.1 * f.size) continue;
                const left = dt.x1 <= f.x0 + 1 and f.x0 - dt.x1 < 2.5 * f.size;
                const right = dt.x0 >= f.x1 - 1 and dt.x0 - f.x1 < 2.5 * f.size;
                if ((!rtl and left) or (rtl and right)) {
                    f.bullet = true;
                    break;
                }
            }
        }
        dropLineNumbers(frags.items);
        for (frags.items) |*mk| {
            if (mk.text.len == 0 or mk.text.len > 12) continue;
            const t2 = try std.mem.concat(a, u8, &.{ mk.text, " x" });
            if (startsListMarker(t2) != mk.text.len + 1) continue;
            for (frags.items) |*it| {
                if (it == mk or it.text.len == 0) continue;
                const after_ltr = it.x0 > mk.x1 and it.x0 - mk.x1 < 3 * mk.size and !isRtlCp(firstCp(it.text));
                const after_rtl = it.x1 < mk.x0 and mk.x0 - it.x1 < 3 * mk.size and isRtlCp(firstCp(it.text));
                // (the item's text starts with a letter or a quote, never a figure: "850.00 | 850.00" is a table row)
                const ic = firstCp(it.text);
                const starts_word = !(ic >= '0' and ic <= '9') and !isArabicDigit(ic);
                if (@abs(it.base - mk.base) < 0.3 * mk.size and (after_ltr or after_rtl) and starts_word) {
                    it.bullet = true;
                    // a marker set apart by a hanging indent is TEXT the producer wrote, so it stays at the head of its
                    // item (Chrome draws CSS bullets as shapes, and over golden_v1..v14 a CSS-numbered list never left
                    // its number standing apart: keeping numbers moved no earlier set and raised v14 .50 -> .73)
                    it.text = try std.mem.concat(a, u8, &.{ mk.text, " ", it.text });
                    if (after_ltr) it.x0 = mk.x0 else it.x1 = mk.x1;
                    mk.text = "";
                    break;
                }
            }
        }
        var tables: std.ArrayList(TableOut) = .empty;
        try findTables(a, frags.items, pg.rules, &tables);
        try growTables(a, frags.items, &tables);
        try findAlignedTables(a, frags.items, pg.rules, &tables);
        try growTables(a, frags.items, &tables);
        {
            // (a zebra table has no rules: the edges of its shaded rows bound every row, shaded or not)
            var lad: std.ArrayList(Rule) = .empty;
            try lad.appendSlice(a, pg.rules);
            // (only bands in a run: two or more of one width, each gap between them no taller than a band -- a code
            //  block's grey box, a callout or a shaded heading bar alone is no zebra)
            const bands = try mergeFillRows(a, pg.fills);
            // (and a band holds a row's cells: text in two columns or more, none of it code)
            const rowlike = try a.alloc(bool, bands.len);
            const codeband = try a.alloc(bool, bands.len);
            for (bands, 0..) |f, bi| {
                var pieces: std.ArrayList([2]f32) = .empty;
                var code = false;
                for (frags.items) |g| {
                    const cy = (g.y0 + g.y1) / 2;
                    if (g.text.len == 0 or cy < f.y0 or cy > f.y1 or g.x1 < f.x0 or g.x0 > f.x1) continue;
                    if (g.mono) code = true;
                    try pieces.append(a, .{ g.x0, g.x1 });
                }
                const ByX0 = struct {
                    fn lt(_: void, l: [2]f32, r: [2]f32) bool {
                        return l[0] < r[0];
                    }
                };
                std.mem.sort([2]f32, pieces.items, {}, ByX0.lt);
                var n_sp: usize = 0;
                var end: f32 = -1e9;
                for (pieces.items) |pc| {
                    if (pc[0] > end + 2) n_sp += 1;
                    end = @max(end, pc[1]);
                }
                rowlike[bi] = n_sp >= 2 and !code;
                if (code) rowlike[bi] = false;
                codeband[bi] = code;
            }
            // (a shaded section row holds one cell: it counts beside a row band of the same width close by)
            const nearrow = try a.alloc(bool, bands.len);
            for (bands, 0..) |f, bi| {
                nearrow[bi] = rowlike[bi];
                if (rowlike[bi] or codeband[bi]) continue;
                for (bands, 0..) |g, bj| {
                    if (bi == bj or !rowlike[bj] or @abs(g.x0 - f.x0) > 3 or @abs(g.x1 - f.x1) > 3) continue;
                    const gap = if (g.y0 >= f.y1) g.y0 - f.y1 else if (f.y0 >= g.y1) f.y0 - g.y1 else 0;
                    if (gap <= 3.0 * @max(f.y1 - f.y0, g.y1 - g.y0)) nearrow[bi] = true;
                }
            }
            for (bands, 0..) |f, bi| {
                if (!nearrow[bi]) continue;
                var run = false;
                for (bands, 0..) |g, bj| {
                    if (bi == bj or !nearrow[bj] or @abs(g.x0 - f.x0) > 3 or @abs(g.x1 - f.x1) > 3) continue;
                    const gap = if (g.y0 >= f.y1) g.y0 - f.y1 else if (f.y0 >= g.y1) f.y0 - g.y1 else 0;
                    // (an unshaded row between two bands may hold two lines: the gap is then nearly two bands tall)
                    if (gap <= 2.6 * @max(f.y1 - f.y0, g.y1 - g.y0)) run = true;
                }
                if (!run) continue;
                try lad.append(a, .{ .x0 = f.x0, .x1 = f.x1, .y0 = f.y0, .y1 = f.y0 });
                try lad.append(a, .{ .x0 = f.x0, .x1 = f.x1, .y0 = f.y1, .y1 = f.y1 });
            }
            // (a lone shaded row of cells over a ladder of its own width is the ladder's header row: a scan finds no
            //  rule along the band's edge -- ink on one side only -- so the header was left above the first rule)
            for (bands, 0..) |f, bi| {
                if (!rowlike[bi]) continue;
                // (the band's edge and the rules' ends agree within a fifth of the band's height -- a photographed
                //  band bleeds a few pixels -- and the band's edges are drawn along the rule it meets)
                const fh = f.y1 - f.y0;
                const tol = @max(3, 0.2 * fh);
                var meet: ?Rule = null;
                for (pg.rules) |r| {
                    if (r.y1 - r.y0 > 2.5 or @abs(r.x0 - f.x0) > tol or @abs(r.x1 - f.x1) > tol) continue;
                    if (r.y0 >= f.y1 - 1 and r.y0 - f.y1 <= 1.5 * fh) meet = r;
                }
                const m = meet orelse continue;
                try lad.append(a, .{ .x0 = m.x0, .x1 = m.x1, .y0 = f.y0, .y1 = f.y0 });
                try lad.append(a, .{ .x0 = m.x0, .x1 = m.x1, .y0 = f.y1, .y1 = f.y1 });
            }
            // (the text a dissolved table leaves outside the ladder is read again for tables of its own)
            const rel = try findLadderTables(a, frags.items, lad.items, &tables);
            if (rel.len > 0) {
                // (only the released text: every other free fragment is held out of this second reading)
                const held = std.math.maxInt(i32);
                for (frags.items, 0..) |*f, fk| {
                    if (f.table < 0 and std.mem.indexOfScalar(u32, rel, @intCast(fk)) == null) f.table = held;
                }
                try findAlignedTables(a, frags.items, pg.rules, &tables);
                for (frags.items) |*f| {
                    if (f.table == held) f.table = -1;
                }
            }
        }
        try stackTables(a, frags.items, &tables);
        fillLabelColumns(tables.items);
        mergeWrappedHeader(a, tables.items);
        try groupHeaders(a, frags.items, &tables);
        // units: the fragments outside tables, plus one unit per table
        var units: std.ArrayList(Frag) = .empty;
        for (frags.items) |f| if (f.table < 0 and f.text.len > 0) try units.append(a, f);
        for (tables.items, 0..) |t, ti| {
            if (t.rows.len == 0) continue; // merged into another table
            try units.append(a, .{ .page = @intCast(pi + 1), .x0 = t.x0, .x1 = t.x1, .base = t.y1, .y0 = t.y0, .y1 = t.y1, .size = t.size, .bold = false, .mono = false, .text = "", .table = @intCast(ti) });
        }
        const ids = try a.alloc(u32, units.items.len);
        for (ids, 0..) |*v, k| v.* = @intCast(k);
        var order: std.ArrayList(u32) = .empty;
        var aside: std.ArrayList(u32) = .empty;
        try xycut(a, units.items, ids, &order, &aside, 0);
        // an aside (a sidebar in smaller type beside the main text) is read after the page's main flow
        try order.appendSlice(a, aside.items);
        for (order.items) |k| {
            const u = units.items[k];
            if (u.table >= 0) {
                const t = tables.items[@intCast(u.table)];
                var flat: std.ArrayList(u8) = .empty;
                for (t.rows) |row| {
                    for (row, 0..) |c, ci| {
                        if (ci > 0) try flat.append(a, ' ');
                        try flat.appendSlice(a, c);
                    }
                    try flat.append(a, ' ');
                }
                try blocks.append(a, .{ .page = u.page, .kind = .table, .x0 = t.x0, .y0 = t.y0, .x1 = t.x1, .y1 = t.y1, .size = t.size, .bold = false, .mono = false, .text = std.mem.trim(u8, flat.items, " "), .rows = t.rows });
                continue;
            }
            try all_frags.append(a, u);
        }
        // paragraphs: merge the ordered fragments of this page
        _ = &blocks;
    }

    // merge consecutive fragments into blocks (per page, already in reading order)
    var merged: std.ArrayList(Block) = .empty;
    {
        var cur: ?Block = null;
        var cur_text: std.ArrayList(u8) = .empty;
        var last: Frag = undefined;
        var list_x: f32 = 0;
        var list_rtl = false;
        const flush = struct {
            fn f(al: Allocator, m: *std.ArrayList(Block), c: *?Block, t: *std.ArrayList(u8)) !void {
                if (c.*) |*b| {
                    b.text = try al.dupe(u8, t.items);
                    try m.append(al, b.*);
                }
                c.* = null;
                t.* = .empty;
            }
        }.f;
        for (all_frags.items) |f| {
            const mk = startsListMarker(f.text);
            const item = mk > 0 or f.bullet;
            var join = false;
            var mixed_bold = false;
            if (cur) |b| {
                var same_style = @abs(f.size - b.size) <= 0.15 * b.size and f.bold == b.bold and f.mono == b.mono and f.italic == b.italic;
                // (a short line set larger than the one under it is a heading over it, however little larger: 13 pt over 11.5;
                //  on a page read through OCR, whose sizes hold some 5% either way, 12.5 over 11.5 measured 1.056)
                const ocr_pg = b.page >= 1 and b.page <= ocr_read.items.len and ocr_read.items[b.page - 1];
                // (on a page read through OCR a line that goes on in lower case continues the one above it, however much
                //  smaller it reads: a detector's box loses the capitals' height, and golden_v33/u06's 20-pt title's
                //  second line, "по настройке", read 15)
                const goes_on = ocr_pg and startsLower(f.text) and f.bold == b.bold and @abs(f.size - b.size) <= 0.35 * b.size and
                    cur_text.items.len > 0 and std.mem.indexOfScalar(u8, ".;!?", cur_text.items[cur_text.items.len - 1]) == null;
                if (goes_on) same_style = true;
                // (on a page read through OCR a paragraph's line with a few words set bold reads bold or not as its share
                //  of them goes: two full lines of one size, about as wide as each other and each longer than a heading,
                //  are one paragraph whatever their strokes say -- a scanned letter's first line, two names in it set bold,
                //  read 1.5 times the page's median stroke)
                const fw = f.x1 - f.x0;
                const lw = last.x1 - last.x0;
                mixed_bold = ocr_pg and f.bold != b.bold and f.mono == b.mono and f.italic == b.italic and
                    @abs(f.size - b.size) <= 0.15 * b.size and wordCount(f.text) > 6 and wordCount(last.text) > 6 and
                    @min(fw, lw) >= 0.85 * @max(fw, lw);
                if (mixed_bold) same_style = true;
                const over: f32 = if (ocr_pg) 1.04 else 1.08;
                if (!goes_on and same_style and b.lines == 1 and b.kind == .paragraph and b.size > over * f.size and wordCount(cur_text.items) <= 6 and
                    cur_text.items.len > 0 and std.mem.indexOfScalar(u8, ".,;:", cur_text.items[cur_text.items.len - 1]) == null) same_style = false;
                const maxgap: f32 = if (b.mono and f.mono) 3.5 * f.size else 0.9 * f.size;
                const below = f.page == b.page and f.y0 >= last.y0 + 0.3 * f.size and f.y0 - last.y1 <= maxgap;
                // (an indented line of code under a short one -- "{" -- does not overlap it and still continues it)
                const overlap = (f.x0 < b.x1 + 1 and f.x1 > b.x0 - 1) or (b.mono and f.mono and f.x0 >= b.x0 - 0.5 * f.size);
                if (same_style and below and overlap and !item) {
                    if (b.kind == .list_item) {
                        join = if (list_rtl) f.x1 <= list_x + 0.5 * f.size else f.x0 >= list_x - 0.5 * f.size;
                        // (a line wrapped flush with the marker -- an item set "inside" -- when the item has not ended
                        //  and the line goes on in lower case)
                        if (!join and !list_rtl and f.x0 >= b.x0 - 1.5 * f.size and f.x0 <= b.x0 + 1.0 * f.size and startsLower(f.text) and cur_text.items.len > 0 and
                            std.mem.indexOfScalar(u8, ".;:!?", cur_text.items[cur_text.items.len - 1]) == null) join = true;
                    } else join = true;
                }
            }
            if (join) {
                var b = &cur.?;
                // (a paragraph with some words bold is not a bold paragraph)
                if (mixed_bold) b.bold = false;
                if (b.mono) {
                    try cur_text.append(a, '\n');
                    // a blank line of code leaves a gap of whole lines
                    const blank: usize = @intFromFloat(@max(0, @round((f.y0 - last.y1) / (1.15 * f.size))));
                    try cur_text.appendNTimes(a, '\n', @min(blank, 4));
                    const indent: usize = @intFromFloat(@max(0, @round((f.x0 - b.x0) / (0.6 * f.size))));
                    try cur_text.appendNTimes(a, ' ', @min(indent, 40));
                } else if (compoundBreak(cur_text.items) and f.text.len > 0 and std.ascii.isLower(f.text[0])) {
                    while (cur_text.items.len > 0 and cur_text.items[cur_text.items.len - 1] == ' ') cur_text.shrinkRetainingCapacity(cur_text.items.len - 1);
                } else if (dehyphen(cur_text.items) > 0 and f.text.len > 0 and std.ascii.isLower(f.text[0])) {
                    cur_text.shrinkRetainingCapacity(cur_text.items.len - dehyphen(cur_text.items));
                } else if (isNoSpaceCp(lastCp(cur_text.items)) and isNoSpaceCp(firstCp(f.text))) {
                    // (Japanese, Chinese, Thai: a line wrapped inside a sentence joins with no space)
                } else try cur_text.append(a, ' ');
                try cur_text.appendSlice(a, f.text);
                b.lines += 1;
                b.x0 = @min(b.x0, f.x0);
                b.x1 = @max(b.x1, f.x1);
                b.y1 = @max(b.y1, f.y1);
            } else {
                try flush(a, &merged, &cur, &cur_text);
                var kind: Kind = .paragraph;
                if (item) {
                    kind = .list_item;
                    // a typed marker: the next line of the item is indented past it; a drawn bullet: the item's text
                    // starts where its next line does
                    list_rtl = isRtlCp(firstCp(f.text[mk..]));
                    list_x = if (list_rtl)
                        (if (mk > 0) f.x1 - 1.0 * f.size else f.x1 - 0.4 * f.size)
                    else if (mk > 0) f.x0 + 1.0 * f.size else f.x0 + 0.4 * f.size; // (0.4: a line starting exactly where the item does)
                } else if (f.mono) kind = .code;
                cur = .{ .page = f.page, .kind = kind, .x0 = f.x0, .y0 = f.y0, .x1 = f.x1, .y1 = f.y1, .size = f.size, .bold = f.bold, .mono = f.mono, .italic = f.italic, .text = "" };
                const lb = f.lead_bold;
                const lead = if (lb > 0 and lb < f.text.len) trimSpace(f.text[0..lb]) else "";
                if (kind == .paragraph and lead.len > 0 and lead.len <= 60 and wordCount(lead) <= 8) {
                    // the bold lead-in is a heading block of its own; the rest of the line opens the paragraph
                    try merged.append(a, .{ .page = f.page, .kind = .paragraph, .x0 = f.x0, .y0 = f.y0, .x1 = f.x1, .y1 = f.y1, .size = f.size, .bold = true, .mono = false, .text = try a.dupe(u8, lead), .runin = true });
                    try cur_text.appendSlice(a, trimSpace(f.text[lb..]));
                } else try cur_text.appendSlice(a, f.text);
            }
            last = f;
        }
        try flush(a, &merged, &cur, &cur_text);
    }

    // classify: headings by size (and bold short lines), furniture by repetition in the page margins
    var body: f32 = 0;
    {
        var hist: std.AutoHashMapUnmanaged(u32, usize) = .empty;
        var best: usize = 0;
        for (merged.items) |b| {
            const key: u32 = @intFromFloat(@round(b.size * 2));
            const e = try hist.getOrPut(a, key);
            if (!e.found_existing) e.value_ptr.* = 0;
            e.value_ptr.* += b.text.len;
            if (e.value_ptr.* > best) {
                best = e.value_ptr.*;
                body = @as(f32, @floatFromInt(key)) / 2;
            }
        }
    }
    var marg: std.StringHashMapUnmanaged(std.AutoHashMapUnmanaged(u32, void)) = .empty;
    for (merged.items) |b| {
        const h = page_list.items[b.page - 1].height;
        if (!(b.y1 < 0.12 * h or b.y0 > 0.88 * h)) continue;
        const key = try normFurniture(a, b.text);
        const e = try marg.getOrPut(a, key);
        if (!e.found_existing) e.value_ptr.* = .empty;
        try e.value_ptr.put(a, b.page, {});
    }
    var hsizes: std.ArrayList(f32) = .empty;
    for (merged.items) |*b| {
        const h = page_list.items[b.page - 1].height;
        const top = b.y1 < 0.12 * h;
        const bottom = b.y0 > 0.88 * h;
        if (top or bottom) {
            const key = try normFurniture(a, b.text);
            const pagesn = if (marg.get(key)) |m| m.count() else 0;
            // (a page number is never set larger than the body: "AquaSense 300" at the top of a page is a title)
            // (a title repeated as a small running header: the same words at a much smaller size elsewhere make the
            //  large one the title, not furniture)
            var title_copy = false;
            if (pagesn >= 2 and b.bold and b.size >= 1.8 * body) {
                for (merged.items) |o| {
                    if (o.size < 0.75 * b.size and o.page != b.page and eq(try normFurniture(a, o.text), key)) title_copy = true;
                }
                // (centred on the page: a masthead or a letterhead stands at a side)
                if (title_copy) {
                    const pw = page_list.items[b.page - 1].width;
                    if (@abs((b.x0 + b.x1) / 2 - pw / 2) > 0.06 * pw) title_copy = false;
                }
            }
            if ((pagesn >= 2 and !title_copy) or (isPageNumber(b.text) and (body <= 0 or b.size <= 1.05 * body))) {
                b.kind = if (top) .page_header else .page_footer;
                continue;
            }
            if (b.kind == .paragraph and body > 0 and ((b.lines == 1 and b.size <= 0.92 * body and wordCount(b.text) <= 12) or (b.lines <= 3 and b.size <= 0.85 * body) or (b.lines <= 3 and b.size <= 0.92 * body and wordCount(b.text) <= 6 * b.lines))) {
                b.kind = if (top) .page_header else .page_footer;
                continue;
            }
            // (one small line at the very foot of the page is its footer however long: "Forum 2026 · Centre · Programme
            //  subject to change")
            if (bottom and b.kind == .paragraph and body > 0 and b.lines == 1 and b.size <= 0.92 * body and b.y0 > 0.92 * h and b.text.len > 0 and b.text[b.text.len - 1] != '.') {
                b.kind = .page_footer;
                continue;
            }
        }
        if (b.kind == .list_item and startsListMarker(b.text) > 0 and body > 0 and b.lines == 1 and b.text.len <= 120 and
            (b.size >= 1.08 * body or (b.bold and b.text[b.text.len - 1] != '.') or
            // (an italic numbered line, like an italic paragraph line, is a heading: "2.1 Decision ...")
            (b.italic and b.text.len <= 80 and b.text[b.text.len - 1] != '.' and b.size >= 0.95 * body) or
            // (on a page read through OCR, where bold is not always seen -- golden_v33/u06's photo lost it on "2.1
            //  Комплектность" -- a short line under a number of two levels or more, ending in no sign, is a section's
            //  title: a list numbers its items "2)" or "2.", a document its sections "2.1")
            (b.page >= 1 and b.page <= ocr_read.items.len and ocr_read.items[b.page - 1] and sectionNumber(b.text) and
                wordCount(b.text) <= 6 and std.mem.indexOfScalar(u8, ".,;:", b.text[b.text.len - 1]) == null)))
        {
            b.kind = .heading;
            try hsizes.append(a, b.size);
            continue;
        }
        if (b.kind == .code and isMonoProse(b.text)) b.kind = .paragraph;
        // one line of monospaced type, larger than the body or bold, is a heading set in a typewriter face
        if (b.kind == .code and b.lines == 1 and body > 0 and b.text.len <= 80 and (b.size >= 1.15 * body or b.bold)) {
            b.kind = .heading;
            try hsizes.append(a, b.size);
            continue;
        }
        if (b.kind == .paragraph and b.runin) {
            b.kind = .heading;
            try hsizes.append(a, b.size);
            continue;
        }
        if (b.kind != .paragraph) continue;
        const short = b.text.len <= 160;
        const ends = b.text.len > 0 and (b.text[b.text.len - 1] == '.' or b.text[b.text.len - 1] == ':' or b.text[b.text.len - 1] == ',');
        const plain_head = b.lines == 1 and !ends and body > 0 and b.size >= 1.1 * body and wordCount(b.text) <= 6 and b.y1 > 0;
        // a size read from a scan's box holds about 3% either way, so a ratio of two of them about 5%: a bold line of
        // the body's size (a 10-pt sub-heading over 10.5-pt text, 0.952) reads anywhere from 0.90 to 1.0 of it
        const bold_floor: f32 = if (b.page >= 1 and b.page <= ocr_read.items.len and ocr_read.items[b.page - 1]) 0.90 else 0.95;
        if (body > 0 and (b.size >= 1.15 * body or plain_head) and short) {
            b.kind = .heading;
            try hsizes.append(a, b.size);
        } else if (b.bold and short and !ends and (b.size >= bold_floor * body or (firstCp(b.text) >= 0x0600 and firstCp(b.text) <= 0x06FF and b.size >= 0.85 * body)) and b.lines == 1) {
            // (an Arabic heading's face may look larger at a smaller size than the body's: 14 pt bold over 16 pt)
            b.kind = .heading;
            try hsizes.append(a, b.size);
        } else if (b.bold and short and !ends and body > 0 and b.size >= 1.08 * body and b.lines == 2 and b.text.len <= 90) {
            // (a title of two lines, set bold and larger than the body: "АКТ № 47 сдачи-приёмки выполненных работ")
            b.kind = .heading;
            try hsizes.append(a, b.size);
        } else if (b.italic and short and !ends and b.size >= 0.95 * body and b.lines == 1 and b.text.len <= 80 and !startsQuote(b.text)) {
            b.kind = .heading;
            try hsizes.append(a, b.size);
        }
    }
    // a heading is never a label ending in a colon or a full stop ("Note:", "Decision:"), nor a figure with no
    // letter (a price, a total): measured over golden_v1..v11, 78 such headings were false and one true. A run-in
    // lead so refused goes back into the paragraph it opens.
    {
        var k: usize = 0;
        while (k < merged.items.len) {
            const b = merged.items[k];
            if (b.kind != .heading or b.text.len == 0) {
                k += 1;
                continue;
            }
            const last = b.text[b.text.len - 1];
            const label = last == ':' or last == '.' or std.mem.endsWith(u8, b.text, "\u{FF1A}");
            // a heading that shares its baseline with two or more other short blocks is a cell of a row
            var mates: usize = 0;
            if (b.lines == 1) for (merged.items, 0..) |o, q| {
                if (q == k or o.page != b.page or o.lines != 1 or wordCount(o.text) > 4) continue;
                if (@abs(o.y1 - b.y1) <= 0.3 * b.size and (o.x1 <= b.x0 or o.x0 >= b.x1)) mates += 1;
            };
            // (column headings of a poster share a baseline too, but prose follows each of them)
            const prose_next = k + 1 < merged.items.len and merged.items[k + 1].kind == .paragraph and merged.items[k + 1].lines >= 2;
            if (!label and hasLetter(b.text) and (mates < 2 or prose_next)) {
                k += 1;
                continue;
            }
            merged.items[k].kind = .paragraph;
            merged.items[k].level = 0;
            if (b.runin and k + 1 < merged.items.len and merged.items[k + 1].kind == .paragraph and merged.items[k + 1].page == b.page) {
                const nx = &merged.items[k + 1];
                nx.text = try std.mem.concat(a, u8, &.{ b.text, " ", nx.text });
                nx.x0 = @min(nx.x0, b.x0);
                nx.y0 = @min(nx.y0, b.y0);
                _ = merged.orderedRemove(k);
                continue;
            }
            k += 1;
        }
    }
    // the lowest line of a page, when one of its blocks is a page number, is the page's footer wherever it sits
    // (a footer set inside the page box, above the bottom band: "Σελίδα 1 από 1" beside a legal line)
    {
        var pgi: u32 = 1;
        while (pgi <= page_list.items.len) : (pgi += 1) {
            var low: f32 = -1e9;
            for (merged.items) |b| {
                if (b.page == pgi and b.y1 > low) low = b.y1;
            }
            if (low < -1e8) continue;
            var has_num = false;
            for (merged.items) |b| {
                if (b.page == pgi and b.lines == 1 and @abs(b.y1 - low) <= 0.3 * b.size and isPageNumber(b.text)) has_num = true;
            }
            if (!has_num) continue;
            for (merged.items) |*b| {
                if (b.page == pgi and b.lines <= 2 and @abs(b.y1 - low) <= 0.3 * b.size and b.kind == .paragraph) b.kind = .page_footer;
            }
        }
    }
    // a letterhead: on the first page, the blocks of the top band that end above the title (the largest heading
    // near the top) are furniture, not the document's own text
    {
        var title: ?usize = null;
        for (merged.items, 0..) |b, k| {
            if (b.page != 1 or b.kind != .heading) continue;
            const h = page_list.items[0].height;
            if (b.y0 > 0.3 * h) continue;
            if (title == null or b.size > merged.items[title.?].size) title = k;
        }
        // (an organisation's name set larger than the title, at the very top, over short lines of figures -- an
        //  address, a telephone, a registration -- is a letterhead: the next heading down is the title)
        var letter: ?usize = null;
        if (title) |ti| {
            const h = page_list.items[0].height;
            const top = merged.items[ti];
            if (top.y1 < 0.12 * h) {
                var below: ?usize = null;
                for (merged.items, 0..) |b, k| {
                    if (b.page != 1 or b.kind != .heading or b.y0 <= top.y1 or b.y0 > 0.3 * h or b.size < 0.75 * top.size) continue;
                    if (below == null or b.y0 < merged.items[below.?].y0) below = k;
                }
                if (below) |bk| {
                    var figures = false;
                    for (merged.items) |b| {
                        if (b.page != 1 or b.kind != .paragraph or b.y0 < top.y1 or b.y1 > merged.items[bk].y0) continue;
                        var run: usize = 0;
                        var best: usize = 0;
                        var dv = std.unicode.Utf8View.init(b.text) catch continue;
                        var dit = dv.iterator();
                        while (dit.nextCodepoint()) |c| {
                            if ((c >= '0' and c <= '9') or isScriptDigit(c)) run += 1 else run = 0;
                            best = @max(best, run);
                        }
                        // (a postcode, a telephone or a registration number -- five digits running -- never a date)
                        // (or an e-mail or web address: a telephone is often written in groups, "0510-2440 718")
                        const contact = std.mem.indexOfScalar(u8, b.text, '@') != null or std.mem.indexOf(u8, b.text, "www.") != null;
                        if (b.lines <= 3 and (best >= 5 or contact) and b.y1 < 0.18 * h) figures = true;
                    }
                    if (figures) {
                        letter = ti;
                        title = bk;
                    }
                }
            }
        }
        if (title) |ti| {
            const tblk = merged.items[ti];
            const h = page_list.items[0].height;
            for (merged.items, 0..) |*b, k| {
                if (k == ti or b.page != 1) continue;
                if (letter != null and k == letter.?) {
                    b.kind = .page_header;
                    continue;
                }
                // (above the title, or beside it in the top band: a company's block left, the title right)
                // (the company's address under its name, beside the title's subtitle, is beside it too)
                const reach: f32 = if (b.kind == .paragraph) 2 * tblk.size else 0;
                const beside = (b.x1 < tblk.x0 or b.x0 > tblk.x1) and b.y0 < tblk.y1 + reach and b.size < tblk.size;
                if (!((b.y1 < tblk.y0 or beside) and b.y1 < 0.18 * h and b.size <= @max(tblk.size, if (letter) |l| merged.items[l].size else 0))) continue;
                // a letterhead holds a logo name (in capitals) and short lines (an address), never a sentence
                // (or a short bold name smaller than the title: "Sahel Learning Partnership" in a browser's bold)
                //  -- above the title only: a sidebar's heading beside it is a heading)
                const logo = b.kind == .heading and (!hasLower(b.text) or (b.y1 < tblk.y0 and b.size < 0.9 * tblk.size and wordCount(b.text) <= 6 and b.lines <= 2));
                // (address lines read together as one block: up to eight words a line, and no sentence's full stop)
                const ends_stop = b.text.len > 0 and b.text[b.text.len - 1] == '.';
                const short_line = b.kind == .paragraph and ((b.lines <= 3 and wordCount(b.text) <= 12) or (b.lines <= 4 and wordCount(b.text) <= 8 * b.lines and !ends_stop) or
                    (b.lines == 1 and !ends_stop and b.size < tblk.size and (std.mem.indexOfScalar(u8, b.text, '@') != null or std.mem.indexOf(u8, b.text, "www.") != null)));
                if (logo or short_line) b.kind = .page_header;
            }
        }
    }
    // heading levels: distinct sizes, largest first
    std.mem.sort(f32, hsizes.items, {}, std.sort.desc(f32));
    var levels: std.ArrayList(f32) = .empty;
    for (hsizes.items) |s| {
        if (levels.items.len == 0 or levels.items[levels.items.len - 1] - s > 0.06 * s) try levels.append(a, s);
    }
    for (merged.items) |*b| {
        if (b.kind != .heading) continue;
        var lv: u32 = 1;
        for (levels.items, 0..) |s, k| {
            if (@abs(s - b.size) <= 0.06 * s) {
                lv = @intCast(k + 1);
                break;
            }
        }
        b.level = lv;
    }
    // an italic heading that shares its size with a bold one sits one level below it
    for (merged.items) |*b| {
        if (b.kind != .heading or !b.italic or b.bold) continue;
        for (merged.items) |o| {
            if (o.kind == .heading and o.bold and @abs(o.size - b.size) <= 0.06 * b.size) {
                b.level = o.level + 1;
                break;
            }
        }
    }
    // list levels: indentation within a run of list items
    {
        var k: usize = 0;
        while (k < merged.items.len) {
            if (merged.items[k].kind != .list_item) {
                k += 1;
                continue;
            }
            var e = k;
            var minx: f32 = 1e9;
            while (e < merged.items.len and merged.items[e].kind == .list_item and merged.items[e].page == merged.items[k].page) : (e += 1) minx = @min(minx, merged.items[e].x0);
            // a right-to-left list is indented from the right: its edge is the right one
            var nrtl: usize = 0;
            for (merged.items[k..e]) |b| {
                if (isRtlCp(firstCp(b.text[startsListMarker(b.text)..]))) nrtl += 1;
            }
            var rtl = 2 * nrtl > e - k;
            // (but a right-to-left list set flush LEFT -- MuPDF does not align it -- has its edge on the left: the edge the
            //  items agree on is the one that counts)
            if (rtl) {
                var xl: std.ArrayList(f32) = .empty;
                var xr: std.ArrayList(f32) = .empty;
                for (merged.items[k..e]) |b| {
                    try xl.append(a, b.x0);
                    try xr.append(a, -b.x1);
                }
                const sl = try clusterVals(a, xl.items, 4);
                const sr = try clusterVals(a, xr.items, 4);
                if (sl.len < sr.len) rtl = false;
            }
            var xs: std.ArrayList(f32) = .empty;
            for (merged.items[k..e]) |b| try xs.append(a, if (rtl) -b.x1 else b.x0);
            const steps = try clusterVals(a, xs.items, 4);
            for (merged.items[k..e]) |*b| {
                var lv: u32 = 0;
                const edge = if (rtl) -b.x1 else b.x0;
                for (steps, 0..) |sx, si| {
                    if (@abs(sx - edge) <= 4) lv = @intCast(si);
                }
                b.level = lv;
            }
            k = @max(e, k + 1);
        }
    }

    // tables and text blocks share one order: by page, then by the merged position
    var final: std.ArrayList(Block) = .empty;
    for (0..page_list.items.len) |pi| {
        // place the page's tables among its blocks by vertical position
        var page_blocks: std.ArrayList(Block) = .empty;
        for (merged.items) |b| if (b.page == pi + 1) try page_blocks.append(a, b);
        for (blocks.items) |t| {
            if (t.page != pi + 1) continue;
            var at: usize = page_blocks.items.len;
            for (page_blocks.items, 0..) |b, k| {
                if (b.y0 > t.y0 and b.x1 > t.x0 and b.x0 < t.x1) {
                    at = k;
                    break;
                }
            }
            try page_blocks.insert(a, at, t);
        }
        try final.appendSlice(a, page_blocks.items);
    }
    // a paragraph that ends with a broken word continues in the next paragraph (the next column or page)
    {
        var k: usize = 0;
        while (k + 1 < final.items.len) {
            const b1 = final.items[k];
            const b2 = final.items[k + 1];
            const cut = dehyphen(b1.text);
            const new_column = b2.page == b1.page + 1 or (b2.page == b1.page and b2.y0 < b1.y0);
            const runs_on = b1.text.len > 0 and std.mem.indexOfScalar(u8, ".!?:;", b1.text[b1.text.len - 1]) == null and cut == 0 and !compoundBreak(b1.text);
            if (b1.kind == .paragraph and b2.kind == .paragraph and runs_on and new_column and b2.text.len > 0 and std.ascii.isLower(b2.text[0])) {
                final.items[k].text = try std.mem.concat(a, u8, &.{ b1.text, " ", b2.text });
                final.items[k].lines += b2.lines;
                _ = final.orderedRemove(k + 1);
                continue;
            }
            if (b1.kind == .paragraph and b2.kind == .paragraph and compoundBreak(b1.text) and b2.text.len > 0 and std.ascii.isLower(b2.text[0]) and b2.page <= b1.page + 1) {
                final.items[k].text = try std.mem.concat(a, u8, &.{ std.mem.trimRight(u8, b1.text, " "), b2.text });
                final.items[k].lines += b2.lines;
                _ = final.orderedRemove(k + 1);
                continue;
            }
            if (b1.kind == .paragraph and b2.kind == .paragraph and cut > 0 and b2.text.len > 0 and std.ascii.isLower(b2.text[0]) and b2.page <= b1.page + 1) {
                final.items[k].text = try std.mem.concat(a, u8, &.{ b1.text[0 .. b1.text.len - cut], b2.text });
                final.items[k].lines += b2.lines;
                _ = final.orderedRemove(k + 1);
                continue;
            }
            k += 1;
        }
    }
    // a table that ends a page and one that starts the next, with as many columns, are one table
    {
        var k: usize = 0;
        // the page a table joined so far ENDS on (a table over three pages joins its third part to its second)
        var tail_k: usize = std.math.maxInt(usize);
        var tail_page: u32 = 0;
        while (k + 1 < final.items.len) {
            const t1 = final.items[k];
            if (tail_k != k) {
                tail_k = k;
                tail_page = t1.page;
            }
            var j2 = k + 1;
            while (j2 < final.items.len and (final.items[j2].kind == .page_header or final.items[j2].kind == .page_footer)) j2 += 1;
            if (j2 >= final.items.len) break;
            const t2 = final.items[j2];
            if (t1.kind == .table and t2.kind == .table and t2.page == tail_page + 1 and t1.rows.len > 0 and t2.rows.len > 0 and t1.rows[0].len == t2.rows[0].len) {
                // (the header repeated at the top of the next page is dropped -- all of its rows, for a header of
                //  two or three)
                var from: usize = 0;
                while (from < 3 and from < t1.rows.len and from + 1 < t2.rows.len and t1.rows[from].len == t2.rows[from].len) : (from += 1) {
                    var same = true;
                    for (t1.rows[from], t2.rows[from]) |c1, c2| if (!eq(c1, c2)) {
                        same = false;
                    };
                    if (!same) break;
                }
                var rows = try a.alloc([][]const u8, t1.rows.len + t2.rows.len - from);
                @memcpy(rows[0..t1.rows.len], t1.rows);
                @memcpy(rows[t1.rows.len..], t2.rows[from..]);
                final.items[k].rows = rows;
                final.items[k].text = try std.mem.concat(a, u8, &.{ t1.text, " ", t2.text });
                tail_page = t2.page;
                _ = final.orderedRemove(j2);
                continue;
            }
            k += 1;
        }
    }
    // a caption: a short block right above a table, or one right below it that names itself
    for (final.items, 0..) |t, k| {
        if (t.kind != .table) continue;
        if (k > 0) {
            const c = &final.items[k - 1];
            // (a HEADING above a table is its caption only when it names itself with a number -- "Table 2",
            //  "Tableau 1"; 65 of the 84 captions in golden_v1..v16 hold a digit, and a bold section title does not)
            // (in any script's digits: "جدول ١")
            const numbered = std.mem.indexOfAny(u8, c.text, "0123456789") != null or blk: {
                var view = std.unicode.Utf8View.init(c.text) catch break :blk false;
                var it = view.iterator();
                while (it.nextCodepoint()) |cp| {
                    if (isScriptDigit(cp)) break :blk true;
                }
                break :blk false;
            };
            if (c.page == t.page and (c.kind == .paragraph or (c.kind == .heading and c.size <= 1.05 * t.size and numbered)) and c.lines <= 2 and t.y0 - c.y1 <= 2.0 * c.size and c.x1 > t.x0 and c.x0 < t.x1) {
                // (a heading in larger type than the table is a section heading, not the table's caption)
                c.kind = .caption;
                c.level = 0;
            }
        }
        if (k + 1 < final.items.len) {
            const c = &final.items[k + 1];
            const names = std.mem.startsWith(u8, c.text, "Table") or std.mem.startsWith(u8, c.text, "Figure") or std.mem.startsWith(u8, c.text, "Source");
            if (c.page == t.page and c.kind == .paragraph and names and c.lines <= 2 and c.y0 - t.y1 <= 2.0 * c.size) c.kind = .caption;
        }
    }
    for (final.items) |*b| {
        if (b.kind != .table) continue;
        // blank rows ABOVE the first row with text are a band (a double border, a header's background), not rows;
        // a blank row further down is kept: a form's empty row is part of the table
        var first: usize = 0;
        while (first < b.rows.len) : (first += 1) {
            var any = false;
            for (b.rows[first]) |c| {
                if (c.len > 0) any = true;
            }
            if (any) break;
        }
        if (first < b.rows.len) b.rows = b.rows[first..];
    }
    for (final.items) |*b| {
        if (b.kind != .table) continue;
        for (b.rows) |row| {
            const n = row.len;
            if (n < 3 or row[n - 1].len == 0) continue;
            var lab: ?usize = null;
            var others: usize = 0;
            for (row[0 .. n - 1], 0..) |c, j| {
                if (c.len > 0) {
                    others += 1;
                    if (lab == null) lab = j;
                }
            }
            if (others != 1) continue;
            const l = lab.?;
            if (l == 0) continue;
            for (0..n - 1) |j| row[j] = row[l];
        }
    }
    // two tables side by side read as one: its columns fall into a left and a right group that NO row fills both of
    // (each row belongs to one table or the other) -- one table per group, left then right; and a row repeating the
    // header row exactly starts a table of its own (two tables stacked, the second with its own header)
    {
        var k: usize = 0;
        while (k < final.items.len) : (k += 1) {
            const t = final.items[k];
            if (t.kind != .table or t.rows.len < 4) continue;
            const n = t.rows[0].len;
            var split: ?usize = null;
            // (a header row that is the same header twice -- "Place Name Club Mark Place Name Club Mark" -- is two
            //  tables side by side even when every row fills both halves)
            if (n >= 4 and n % 2 == 0) {
                const hk = n / 2;
                var twice = true;
                for (0..hk) |j| {
                    if (t.rows[0][j].len == 0 or !eq(t.rows[0][j], t.rows[0][j + hk])) twice = false;
                }
                if (twice) split = hk;
            }
            if (split == null and n >= 4) {
                var m: usize = 2;
                while (m + 2 <= n) : (m += 1) {
                    var both = false;
                    var nl: usize = 0;
                    var nr: usize = 0;
                    for (t.rows) |row| {
                        if (isSectionRow(row)) continue;
                        var l = false;
                        var r = false;
                        for (row[0..m]) |c| {
                            if (c.len > 0) l = true;
                        }
                        for (row[m..]) |c| {
                            if (c.len > 0) r = true;
                        }
                        if (l and r) both = true;
                        if (l and !r) nl += 1;
                        if (r and !l) nr += 1;
                    }
                    if (!both and nl >= 2 and nr >= 2) {
                        split = m;
                        break;
                    }
                }
            }
            var parts: std.ArrayList(Block) = .empty;
            if (split) |m| {
                const halves = [_][2]usize{ .{ 0, m }, .{ m, n } };
                for (halves) |hv| {
                    var rows: std.ArrayList([][]const u8) = .empty;
                    for (t.rows, 0..) |row, ri| {
                        if (isSectionRow(row)) {
                            // (with the half of the next row that is not a section row)
                            var nx = ri + 1;
                            while (nx < t.rows.len and isSectionRow(t.rows[nx])) nx += 1;
                            if (nx < t.rows.len) {
                                var mine = false;
                                for (t.rows[nx][hv[0]..hv[1]]) |c| {
                                    if (c.len > 0) mine = true;
                                }
                                if (mine) try rows.append(a, row[hv[0]..hv[1]]);
                            }
                            continue;
                        }
                        var any = false;
                        for (row[hv[0]..hv[1]]) |c| {
                            if (c.len > 0) any = true;
                        }
                        if (any) try rows.append(a, row[hv[0]..hv[1]]);
                    }
                    var tb2 = t;
                    tb2.rows = rows.items;
                    const w = (t.x1 - t.x0) / @as(f32, @floatFromInt(n));
                    tb2.x0 = t.x0 + w * @as(f32, @floatFromInt(hv[0]));
                    tb2.x1 = t.x0 + w * @as(f32, @floatFromInt(hv[1]));
                    try parts.append(a, tb2);
                }
            } else try parts.append(a, t);
            // a row repeating the header row starts a new table
            var out_parts: std.ArrayList(Block) = .empty;
            for (parts.items) |pt| {
                var st: usize = 0;
                var ri: usize = 1;
                while (ri <= pt.rows.len) : (ri += 1) {
                    var cut = ri == pt.rows.len;
                    if (!cut and ri - st >= 2) {
                        var same = pt.rows[ri].len == pt.rows[st].len;
                        var filled: usize = 0;
                        if (same) for (pt.rows[ri], pt.rows[st]) |c1, c2| {
                            if (!eq(c1, c2)) same = false;
                            if (c1.len > 0) filled += 1;
                        };
                        if (same and filled >= 2) cut = true;
                    }
                    if (!cut) continue;
                    var tb3 = pt;
                    tb3.rows = pt.rows[st..ri];
                    try out_parts.append(a, tb3);
                    st = ri;
                }
            }
            if (out_parts.items.len <= 1) continue;
            for (out_parts.items) |*pt| {
                var flat: std.ArrayList(u8) = .empty;
                for (pt.rows) |row| for (row) |c| {
                    if (c.len == 0) continue;
                    if (flat.items.len > 0) try flat.append(a, ' ');
                    try flat.appendSlice(a, c);
                };
                pt.text = flat.items;
            }
            try final.replaceRange(a, k, 1, out_parts.items);
            k += out_parts.items.len - 1;
        }
    }
    // boxes side by side, each a small table under its own title, read as ONE table whose first row holds only
    // the titles ([title] [] [title] []): one table per box, its title a heading above it, box by box
    {
        var k: usize = 0;
        while (k < final.items.len) : (k += 1) {
            const t = final.items[k];
            if (t.kind != .table or t.rows.len < 3) continue;
            const n = t.rows[0].len;
            if (n < 4) continue;
            var starts: std.ArrayList(usize) = .empty;
            for (t.rows[0], 0..) |c, j| {
                if (c.len > 0) try starts.append(a, j);
            }
            if (starts.items.len < 2 or starts.items[0] != 0) continue;
            var groups_ok = true;
            for (starts.items, 0..) |st, gi| {
                const en = if (gi + 1 < starts.items.len) starts.items[gi + 1] else n;
                if (en - st < 2) groups_ok = false;
            }
            if (!groups_ok) continue;
            // the title row is not data: the next row has text in more cells than the titles
            var filled: usize = 0;
            for (t.rows[1]) |c| {
                if (c.len > 0) filled += 1;
            }
            if (filled <= starts.items.len) continue;
            var rtl_n: usize = 0;
            var ltr_n: usize = 0;
            for (t.rows) |row| for (row) |c| {
                const cp = firstCp(c);
                if (isRtlCp(cp)) rtl_n += 1;
                if (isLtrCp(cp)) ltr_n += 1;
            };
            var level: u32 = 2;
            {
                var q = k;
                while (q > 0) {
                    q -= 1;
                    if (final.items[q].kind == .heading) {
                        level = final.items[q].level + 1;
                        break;
                    }
                }
            }
            var parts: std.ArrayList(Block) = .empty;
            const ng = starts.items.len;
            for (0..ng) |gq| {
                const gi = if (rtl_n > ltr_n) ng - 1 - gq else gq;
                const st = starts.items[gi];
                const en = if (gi + 1 < ng) starts.items[gi + 1] else n;
                const w = (t.x1 - t.x0) / @as(f32, @floatFromInt(n));
                const gx0 = t.x0 + w * @as(f32, @floatFromInt(st));
                const gx1 = t.x0 + w * @as(f32, @floatFromInt(en));
                var rows: std.ArrayList([][]const u8) = .empty;
                var flat: std.ArrayList(u8) = .empty;
                for (t.rows[1..]) |row| {
                    try rows.append(a, row[st..en]);
                    for (row[st..en]) |c| {
                        if (c.len == 0) continue;
                        if (flat.items.len > 0) try flat.append(a, ' ');
                        try flat.appendSlice(a, c);
                    }
                }
                var hb = t;
                hb.kind = .heading;
                hb.level = level;
                hb.bold = true;
                hb.rows = &.{};
                hb.text = t.rows[0][st];
                hb.x0 = gx0;
                hb.x1 = gx1;
                try parts.append(a, hb);
                var tb2 = t;
                tb2.rows = rows.items;
                tb2.text = flat.items;
                tb2.x0 = gx0;
                tb2.x1 = gx1;
                try parts.append(a, tb2);
            }
            try final.replaceRange(a, k, 1, parts.items);
            k += parts.items.len - 1;
        }
    }
    for (final.items) |*b| {
        if (b.kind != .table) continue;
        var nr: usize = 0;
        var nl: usize = 0;
        for (b.rows) |row| for (row) |c| {
            var view = std.unicode.Utf8View.init(c) catch continue;
            var it = view.iterator();
            while (it.nextCodepoint()) |cp| {
                if (isRtlCp(cp)) {
                    nr += 1;
                    break;
                }
                if (isLtrCp(cp)) {
                    nl += 1;
                    break;
                }
            }
        };
        if (nr <= nl) continue;
        for (b.rows) |row| std.mem.reverse([]const u8, row);
    }
    try arabicDocFix(a, final.items);
    // a font draws Greek mu and the micro sign with one glyph and its ToUnicode says micro: beside a Greek letter
    // it is mu (Programma read with U+00B5)
    for (final.items) |*b| {
        b.text = try greekMu(a, b.text);
        for (b.rows) |row| for (row) |*c| {
            c.* = try greekMu(a, c.*);
        };
    }
    res.blocks = final.items;

    var all: std.ArrayList(u8) = .empty;
    for (final.items) |b| {
        if (b.kind == .page_header or b.kind == .page_footer) continue;
        if (all.items.len > 0) try all.appendSlice(a, "\n\n");
        try all.appendSlice(a, b.text);
    }
    res.text = all.items;
    return res;
}

pub fn readFile(gpa: Allocator, path: []const u8) !Result {
    return readFileOcr(gpa, path, &.{}, &.{});
}

pub fn readFileOcr(gpa: Allocator, path: []const u8, ocr: []const OcrLine, marks: []const OcrMark) !Result {
    const bytes = try std.fs.cwd().readFileAlloc(gpa, path, 1 << 30);
    defer gpa.free(bytes);
    // every slice a Result holds lives in its arena, never in `bytes`
    return readOcr(gpa, bytes, ocr, marks);
}

pub fn kindName(k: Kind) []const u8 {
    return switch (k) {
        .paragraph => "paragraph",
        .heading => "heading",
        .list_item => "list_item",
        .code => "code",
        .table => "table",
        .caption => "caption",
        .page_header => "page_header",
        .page_footer => "page_footer",
    };
}

test "numbers and refs" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    var p = Parser{ .s = "[1 0 R -.5 3. /A#20B (a\\(b\\)) <48 69>]", .i = 0, .a = arena.allocator(), .doc = null };
    const o = try p.parse();
    try std.testing.expect(o == .arr);
    try std.testing.expectEqual(@as(usize, 6), o.arr.len);
    try std.testing.expect(o.arr[0] == .ref);
    try std.testing.expectEqual(@as(f64, -0.5), o.arr[1].num);
    try std.testing.expectEqualStrings("A B", o.arr[3].name);
    try std.testing.expectEqualStrings("a(b)", o.arr[4].str);
    try std.testing.expectEqualStrings("Hi", o.arr[5].str);
}

test "page numbers" {
    try std.testing.expect(isPageNumber("Page 2 of 3"));
    try std.testing.expect(isPageNumber("7"));
    try std.testing.expect(!isPageNumber("Page two"));
}
