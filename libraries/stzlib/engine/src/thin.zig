//! thin.zig -- a shape thinned to its centre line, and the line followed as curves (IM10, REQ-05 item 5).
//!
//! SOFTANZA_IMAGE_INTELLIGENCE.md, IM10. The shape is what is brighter than middle gray (above 127); what lies outside the
//! picture is not shape. Two answers:
//!
//!   thin     the shape reduced to lines one pixel wide, by Guo and Hall's rule (1989) until nothing changes
//!   curves   those lines followed: each a list of places with the shape's width there, through the crossings
//!
//! A line of pixels is a staircase, so a curve's places are not its pixels. At each one the shape is cut across, square to
//! the curve, and the place is the middle of the cut, its two ends read between pixels at the level 127.5. A picture
//! whose edges are smooth is therefore read finer than one of 0 and 255 only.
//!
//! No length is given by the caller: every distance in the rules is a multiple of the shape's own half width there.

const std = @import("std");
const img = @import("image.zig");

const alloc = std.heap.c_allocator;
const Pt = [2]f64;

const AROUND = [8][2]i64{ .{ 0, -1 }, .{ 1, -1 }, .{ 1, 0 }, .{ 1, 1 }, .{ 0, 1 }, .{ -1, 1 }, .{ -1, 0 }, .{ -1, -1 } };

/// A gray plane and the shape's lines, with a border of one pixel that is not shape.
const Field = struct {
    w: usize, // with the border
    h: usize,
    gray: []u8,
    on: []u8,

    fn deinit(f: *Field) void {
        alloc.free(f.gray);
        alloc.free(f.on);
    }

    fn step(f: *const Field, i: usize, k: usize) usize {
        const d = AROUND[k];
        const j = @as(i64, @intCast(i)) + d[1] * @as(i64, @intCast(f.w)) + d[0];
        return @intCast(j);
    }

    /// The eight pixels around i, from the one above and clockwise.
    fn ring(f: *const Field, i: usize) [8]bool {
        var r: [8]bool = undefined;
        for (0..8) |k| r[k] = f.on[f.step(i, k)] != 0;
        return r;
    }

    fn degree(f: *const Field, i: usize) usize {
        var n: usize = 0;
        for (0..8) |k| n += @intFromBool(f.on[f.step(i, k)] != 0);
        return n;
    }

    fn at(f: *const Field, i: usize) Pt {
        return .{ @floatFromInt(i % f.w), @floatFromInt(i / f.w) };
    }

    /// The gray at a place between pixels, by the four around it; 0 outside.
    fn level(f: *const Field, p: Pt) f64 {
        const wide: f64 = @floatFromInt(f.w - 1);
        const high: f64 = @floatFromInt(f.h - 1);
        if (!(p[0] >= 0 and p[1] >= 0 and p[0] < wide and p[1] < high)) return 0;
        const x: usize = @intFromFloat(@floor(p[0]));
        const y: usize = @intFromFloat(@floor(p[1]));
        const fx = p[0] - @floor(p[0]);
        const fy = p[1] - @floor(p[1]);
        const i = y * f.w + x;
        const a = @as(f64, @floatFromInt(f.gray[i])) * (1 - fx) + @as(f64, @floatFromInt(f.gray[i + 1])) * fx;
        const b = @as(f64, @floatFromInt(f.gray[i + f.w])) * (1 - fx) + @as(f64, @floatFromInt(f.gray[i + f.w + 1])) * fx;
        return a * (1 - fy) + b * fy;
    }

    /// How far the nearest pixel that is not shape lies from pixel i: the shape's half width there.
    fn halfWidth(f: *const Field, i: usize) f64 {
        const x: i64 = @intCast(i % f.w);
        const y: i64 = @intCast(i / f.w);
        const w: i64 = @intCast(f.w);
        const h: i64 = @intCast(f.h);
        var best: i64 = std.math.maxInt(i64);
        var r: i64 = 1;
        while (r * r < best) : (r += 1) {
            var d: i64 = -r;
            while (d <= r) : (d += 1) {
                for ([4][2]i64{ .{ d, -r }, .{ d, r }, .{ -r, d }, .{ r, d } }) |q| {
                    const nx = x + q[0];
                    const ny = y + q[1];
                    const off = nx < 0 or ny < 0 or nx >= w or ny >= h or f.gray[@intCast(ny * w + nx)] < 128;
                    if (off) best = @min(best, q[0] * q[0] + q[1] * q[1]);
                }
            }
        }
        return @sqrt(@as(f64, @floatFromInt(best)));
    }
};

fn fieldOf(im: *const img.Image) ?Field {
    const w = @as(usize, im.w) + 2;
    const h = @as(usize, im.h) + 2;
    const gray = alloc.alloc(u8, w * h) catch return null;
    const on = alloc.alloc(u8, w * h) catch {
        alloc.free(gray);
        return null;
    };
    @memset(gray, 0);
    @memset(on, 0);
    for (0..im.h) |y| {
        for (0..im.w) |x| {
            const g = img.grayOf(im, y * im.w + x);
            const i = (y + 1) * w + x + 1;
            gray[i] = g;
            on[i] = @intFromBool(g > 127);
        }
    }
    return .{ .w = w, .h = h, .gray = gray, .on = on };
}

/// Guo and Hall's rule for one pixel in one of the two half steps.
fn goes(p: [8]bool, second: bool) bool {
    const n = p[0];
    const ne = p[1];
    const e = p[2];
    const se = p[3];
    const s = p[4];
    const sw = p[5];
    const w = p[6];
    const nw = p[7];
    const c = @as(u8, @intFromBool(!n and (ne or e))) + @intFromBool(!e and (se or s)) +
        @intFromBool(!s and (sw or w)) + @intFromBool(!w and (nw or n));
    if (c != 1) return false;
    const a = @as(u8, @intFromBool(nw or n)) + @intFromBool(ne or e) + @intFromBool(se or s) + @intFromBool(sw or w);
    const b = @as(u8, @intFromBool(n or ne)) + @intFromBool(e or se) + @intFromBool(s or sw) + @intFromBool(w or nw);
    const least = @min(a, b);
    if (least < 2 or least > 3) return false;
    return if (second) !((s or sw or !nw) and w) else !((n or ne or !se) and e);
}

/// Both half steps, turn about, until neither takes a pixel away. A pixel is asked again only when one of its eight has
/// gone since that half step last asked it: the answer would be the same, so a large shape costs its outline each time
/// and not its area.
fn thinField(f: *Field) !void {
    const asked = try alloc.alloc(u8, f.on.len);
    defer alloc.free(asked);
    @memset(asked, 0);
    var todo: [2]std.ArrayList(usize) = .{ .{}, .{} };
    defer for (&todo) |*t| t.deinit(alloc);
    var now: std.ArrayList(usize) = .{};
    defer now.deinit(alloc);
    for (f.on, 0..) |v, i| {
        if (v == 0 or f.degree(i) == 8) continue;
        asked[i] = 3;
        for (&todo) |*t| try t.append(alloc, i);
    }
    var half: usize = 0;
    while (todo[0].items.len > 0 or todo[1].items.len > 0) : (half = 1 - half) {
        const bit = @as(u8, 1) << @intCast(half);
        now.clearRetainingCapacity();
        for (todo[half].items) |i| {
            asked[i] &= ~bit;
            if (f.on[i] != 0 and goes(f.ring(i), half == 1)) try now.append(alloc, i);
        }
        todo[half].clearRetainingCapacity();
        for (now.items) |i| f.on[i] = 0;
        for (now.items) |i| {
            for (0..8) |k| {
                const j = f.step(i, k);
                if (f.on[j] == 0) continue;
                for (&todo, 0..) |*t, s| {
                    const its = @as(u8, 1) << @intCast(s);
                    if (asked[j] & its != 0) continue;
                    asked[j] |= its;
                    try t.append(alloc, j);
                }
            }
        }
    }
}

/// The shape of a picture as lines one pixel wide: a one-channel picture, 255 on the lines and 0 elsewhere.
pub fn thin(id: i64) i64 {
    const im = img.get(id) orelse return img.fail("image: no such image", .{});
    var f = fieldOf(im) orelse return img.fail("image: out of memory", .{});
    defer f.deinit();
    thinField(&f) catch return img.fail("image: out of memory", .{});
    const out = alloc.alloc(u8, @as(usize, im.w) * im.h) catch return img.fail("image: out of memory", .{});
    for (0..im.h) |y| {
        for (0..im.w) |x| out[y * im.w + x] = if (f.on[(y + 1) * f.w + x + 1] != 0) 255 else 0;
    }
    return img.adopt(im.w, im.h, 1, out);
}

// ------------------------------------------------------------------ the lines followed

/// One place of a curve: x and y counted from 0 at the first pixel's centre, and the shape's width there.
pub const Place = [3]f64;

pub const Curve = struct {
    closed: bool,
    places: []Place,
};

pub fn freeCurves(list: []Curve) void {
    for (list) |c| alloc.free(c.places);
    alloc.free(list);
}

const NONE: usize = std.math.maxInt(usize);

/// A run of line pixels between two ends; an end is a crossing (its number) or NONE.
const Branch = struct {
    px: []usize,
    from: usize,
    to: usize,
    half: f64, // the usual half width of the shape along it
    dead: bool = false,
    ring: bool = false,

    fn end(b: *const Branch, last: bool) usize {
        return if (last) b.to else b.from;
    }
};

const Crossing = struct {
    at: Pt,
    n: f64,
    half: f64,
    into: usize, // the crossing it was merged into, itself when it was not
    first: usize = NONE, // the first of the branch ends there; Net.next has the one after each
    last: usize = NONE,
};

/// Takes away the pixels a line one pixel wide does not need, the corners of its staircase.
fn trim(f: *Field) void {
    for (f.on, 0..) |v, i| {
        if (v == 0) continue;
        const p = f.ring(i);
        var n: usize = 0;
        for (p) |x| n += @intFromBool(x);
        if (n < 2) continue;
        // how many separate groups its neighbours make among themselves; one group: they stay joined without it
        var groups: usize = 0;
        for ([4]usize{ 0, 2, 4, 6 }) |k| {
            if (!p[k] and (p[k + 1] or p[(k + 2) % 8])) groups += 1;
        }
        if (groups == 1 and n <= 3) f.on[i] = 0;
    }
}

const Net = struct {
    f: *const Field,
    owner: []usize, // the crossing a pixel belongs to
    seen: []bool,
    branches: std.ArrayList(Branch) = .{},
    crossings: std.ArrayList(Crossing) = .{},
    next: std.ArrayList(usize) = .{},

    fn deinit(n: *Net) void {
        alloc.free(n.owner);
        alloc.free(n.seen);
        for (n.branches.items) |b| alloc.free(b.px);
        n.branches.deinit(alloc);
        n.crossings.deinit(alloc);
        n.next.deinit(alloc);
    }

    /// The crossing k has become; the way there is shortened for the next to ask.
    fn root(n: *const Net, k: usize) usize {
        const x = n.crossings.items;
        var i = k;
        while (x[i].into != i) {
            x[i].into = x[x[i].into].into;
            i = x[i].into;
        }
        return i;
    }

    /// Hangs every branch end on its crossing.
    fn hang(n: *Net) !void {
        try n.next.appendNTimes(alloc, NONE, n.branches.items.len * 2);
        for (n.branches.items, 0..) |*b, i| {
            for ([2]bool{ false, true }) |last| {
                const k = b.end(last);
                if (k == NONE) continue;
                const x = &n.crossings.items[k];
                const e = endOf(i, last);
                if (x.last == NONE) x.first = e else n.next.items[x.last] = e;
                x.last = e;
            }
        }
    }

    /// The pixels where three lines or more meet, those that touch as one crossing.
    fn findCrossings(n: *Net) !void {
        var todo: std.ArrayList(usize) = .{};
        defer todo.deinit(alloc);
        for (n.f.on, 0..) |v, first| {
            if (v == 0 or n.owner[first] != NONE or n.f.degree(first) < 3) continue;
            const k = n.crossings.items.len;
            var sum: Pt = .{ 0, 0 };
            var count: f64 = 0;
            var half: f64 = 0;
            n.owner[first] = k;
            try todo.append(alloc, first);
            while (todo.pop()) |i| {
                const q = n.f.at(i);
                sum[0] += q[0];
                sum[1] += q[1];
                count += 1;
                half = @max(half, n.f.halfWidth(i));
                for (0..8) |d| {
                    const j = n.f.step(i, d);
                    if (n.f.on[j] == 0 or n.owner[j] != NONE or n.f.degree(j) < 3) continue;
                    n.owner[j] = k;
                    try todo.append(alloc, j);
                }
            }
            try n.crossings.append(alloc, .{ .at = .{ sum[0] / count, sum[1] / count }, .n = count, .half = half, .into = k });
        }
    }

    /// Walks from pixel `first` until the line ends or meets a crossing.
    fn walk(n: *Net, first: usize, from: usize) !void {
        var px: std.ArrayList(usize) = .{};
        errdefer px.deinit(alloc);
        var i = first;
        var to: usize = NONE;
        while (true) {
            n.seen[i] = true;
            try px.append(alloc, i);
            var next: usize = NONE;
            var meets: usize = NONE;
            for (0..8) |d| {
                const j = n.f.step(i, d);
                if (n.f.on[j] == 0) continue;
                if (n.owner[j] != NONE) {
                    // the crossing it came from counts again only once the line has left it
                    if (n.owner[j] != from or px.items.len > 2) meets = n.owner[j];
                } else if (!n.seen[j] and next == NONE) next = j;
            }
            if (meets != NONE) {
                to = meets;
                break;
            }
            if (next == NONE) break;
            i = next;
        }
        try n.branches.append(alloc, .{ .half = try n.usualHalf(px.items), .px = try px.toOwnedSlice(alloc), .from = from, .to = to });
    }

    fn findBranches(n: *Net) !void {
        for (n.f.on, 0..) |v, i| {
            if (v == 0 or n.owner[i] == NONE) continue;
            for (0..8) |d| {
                const j = n.f.step(i, d);
                if (n.f.on[j] != 0 and n.owner[j] == NONE and !n.seen[j]) try n.walk(j, n.owner[i]);
            }
        }
        for (n.f.on, 0..) |v, i| {
            if (v != 0 and n.owner[i] == NONE and !n.seen[i] and n.f.degree(i) == 1) try n.walk(i, NONE);
        }
        for (n.f.on, 0..) |v, i| {
            if (v == 0 or n.owner[i] != NONE or n.seen[i] or n.f.degree(i) == 0) continue;
            try n.walk(i, NONE);
            n.branches.items[n.branches.items.len - 1].ring = true;
        }
    }

    /// Takes away what the shape's outline adds to its middle: a free end into a corner of it, which lies the square root
    /// of two half widths from the crossing, and the bridge between the two halves of one crossing.
    fn clean(n: *Net) !void {
        try n.hang();
        for (n.branches.items) |*b| {
            if (b.ring or (b.from == NONE) == (b.to == NONE)) continue;
            const k = if (b.from != NONE) b.from else b.to;
            if (n.lengthOf(b) <= 1.5 * n.crossings.items[k].half) b.dead = true;
        }
        for (n.branches.items) |*b| {
            if (b.dead or b.from == NONE or b.to == NONE) continue;
            const p = n.root(b.from);
            const q = n.root(b.to);
            const half = @max(n.crossings.items[p].half, n.crossings.items[q].half);
            if (n.lengthOf(b) > 2 * half) continue;
            n.merge(b, p, q, half);
        }
        // two lines that cross at a small angle are one shape for a while: the bridge is then longer
        for (n.branches.items, 0..) |*b, i| {
            if (b.dead or b.from == NONE or b.to == NONE) continue;
            const p = n.root(b.from);
            const q = n.root(b.to);
            if (p == q or !try n.shared(i, p, q)) continue;
            const middle = n.f.at(b.px[b.px.len / 2]);
            n.merge(b, p, q, @max(n.crossings.items[p].half, n.crossings.items[q].half));
            n.crossings.items[p].at = middle;
        }
    }

    fn merge(n: *Net, b: *Branch, p: usize, q: usize, half: f64) void {
        b.dead = true;
        if (p == q) return;
        const x = &n.crossings.items[p];
        const y = n.crossings.items[q];
        const all = x.n + y.n;
        x.at = .{ (x.at[0] * x.n + y.at[0] * y.n) / all, (x.at[1] * x.n + y.at[1] * y.n) / all };
        x.n = all;
        x.half = half;
        n.crossings.items[q].into = p;
        if (y.first == NONE) return;
        if (x.last == NONE) x.first = y.first else n.next.items[x.last] = y.first;
        x.last = y.last;
    }

    /// The live branch ends at crossing k, but for those of branch `but`; no more than MOST_ENDS + 1 of them.
    fn endsAt(n: *const Net, k: usize, but: usize, ends: *std.ArrayList(usize)) !void {
        ends.clearRetainingCapacity();
        var e = n.crossings.items[k].first;
        while (e != NONE and ends.items.len <= MOST_ENDS) : (e = n.next.items[e]) {
            if (e / 2 != but and !n.branches.items[e / 2].dead) try ends.append(alloc, e);
        }
        std.mem.sort(usize, ends.items, {}, std.sort.asc(usize));
    }

    /// TRUE when branch i is the stretch two crossing lines have in common: at each of its ends two others leave, both of
    /// them going on from it and not from each other, and it is about as long as their width and their angle make it.
    fn shared(n: *const Net, i: usize, p: usize, q: usize) !bool {
        var ends: std.ArrayList(usize) = .{};
        defer ends.deinit(alloc);
        var expected: f64 = 0;
        for ([2]usize{ p, q }, [2]bool{ false, true }) |k, last| {
            try n.endsAt(k, i, &ends);
            if (ends.items.len != 2) return false;
            const own = n.branches.items[ends.items[0] / 2].half;
            const d = leaving(n, &n.branches.items[i], last, own, 3 * own);
            const a = leaving(n, &n.branches.items[ends.items[0] / 2], ends.items[0] % 2 == 1, own, 5 * own);
            const c = leaving(n, &n.branches.items[ends.items[1] / 2], ends.items[1] % 2 == 1, own, 5 * own);
            if (dot(d, a) > -@sqrt(0.5) or dot(d, c) > -@sqrt(0.5) or dot(a, c) < 0) return false;
            // two bands of half width h that part at an angle t are clear of each other h / sin(t/2) from where they cross
            const parting = @sqrt(@max(0, (1 - dot(a, c)) / 2));
            if (parting < 0.05) return false;
            expected += own / parting;
        }
        return n.lengthOf(&n.branches.items[i]) <= 1.5 * expected;
    }

    /// For each branch end at a crossing, how far from the crossing its line is again apart from all the others there: the
    /// first place farther than a width, and a tenth for the rounding of the shape, from every pixel of theirs.
    fn clearings(n: *const Net, clear: []f64) !void {
        @memset(clear, 0);
        var ends: std.ArrayList(usize) = .{};
        defer ends.deinit(alloc);
        for (n.crossings.items, 0..) |x, k| {
            if (x.into != k) continue;
            try n.endsAt(k, NONE, &ends);
            if (ends.items.len > MOST_ENDS) continue;
            for (ends.items) |e| {
                const b = &n.branches.items[e / 2];
                const own = b.half;
                const least = 2.2 * own;
                const most: usize = @intFromFloat(@ceil(24 * own));
                var s: usize = 0;
                while (s + 1 < b.px.len and s < most) : (s += 1) {
                    const p = n.f.at(pixelFrom(b, e, s));
                    if (apart(p, x.at) >= own and n.alone(p, e, ends.items, least, most)) break;
                }
                clear[e] = apart(n.f.at(pixelFrom(b, e, s)), x.at);
            }
        }
    }

    fn alone(n: *const Net, p: Pt, e: usize, ends: []const usize, least: f64, most: usize) bool {
        for (ends) |g| {
            if (g == e) continue;
            const c = &n.branches.items[g / 2];
            for (0..@min(c.px.len, most)) |t| {
                if (apart(p, n.f.at(pixelFrom(c, g, t))) < least) return false;
            }
        }
        return true;
    }

    /// TRUE when a branch end is the shape's own: no crossing, or one where nothing else is left.
    fn loose(n: *const Net, e: usize) !bool {
        const k = n.branches.items[e / 2].end(e % 2 == 1);
        if (k == NONE) return true;
        var ends: std.ArrayList(usize) = .{};
        defer ends.deinit(alloc);
        try n.endsAt(n.root(k), NONE, &ends);
        return ends.items.len == 1;
    }

    fn usualHalf(n: *const Net, px: []const usize) !f64 {
        const v = try alloc.alloc(f64, px.len);
        defer alloc.free(v);
        for (px, 0..) |i, k| v[k] = n.f.halfWidth(i);
        return median(v);
    }

    fn lengthOf(n: *const Net, b: *const Branch) f64 {
        var sum: f64 = 0;
        for (b.px[1..], b.px[0 .. b.px.len - 1]) |i, j| sum += apart(n.f.at(i), n.f.at(j));
        return sum;
    }
};

fn dot(a: Pt, b: Pt) f64 {
    return a[0] * b[0] + a[1] * b[1];
}

fn apart(a: Pt, b: Pt) f64 {
    const dx = a[0] - b[0];
    const dy = a[1] - b[1];
    return @sqrt(dx * dx + dy * dy);
}

/// One end of a branch, as a number: twice the branch, plus one for its last pixel.
fn endOf(b: usize, last: bool) usize {
    return b * 2 + @intFromBool(last);
}

/// The way a branch leaves its crossing, seen from `near` to `far` pixels out, or as near that as its length allows.
fn leaving(n: *const Net, b: *const Branch, last: bool, near: f64, far: f64) Pt {
    const len = b.px.len;
    const from: usize = @min(@as(usize, @intFromFloat(@ceil(near))), (len - 1) / 2);
    const to: usize = @min(@as(usize, @intFromFloat(@ceil(far))) + 2, len - 1);
    const i = if (last) len - 1 - from else from;
    const j = if (last) len - 1 - to else to;
    var a = n.f.at(b.px[i]);
    const c = n.f.at(b.px[j]);
    if (i == j) a = n.crossings.items[n.root(b.end(last))].at;
    const d = apart(a, c);
    if (d == 0) return .{ 0, 0 };
    return .{ (c[0] - a[0]) / d, (c[1] - a[1]) / d };
}

/// The most line ends at one crossing whose pairs are looked for; where more meet, each line ends there.
const MOST_ENDS = 8;

/// An end that leaves a crossing: where it is clear of the others, and which way it goes on from there.
const Leaver = struct { p: Pt, d: Pt };

/// The pixel s steps from end e of branch b.
fn pixelFrom(b: *const Branch, e: usize, s: usize) usize {
    return b.px[if (e % 2 == 1) b.px.len - 1 - s else s];
}

/// How much a line must turn to come in by a and go out by b: the two angles its straight middle makes with them, squared
/// and added; null when either is past 45 degrees.
fn turnOf(a: Leaver, b: Leaver) ?f64 {
    const l = apart(a.p, b.p);
    if (l == 0) return null;
    const m: Pt = .{ (b.p[0] - a.p[0]) / l, (b.p[1] - a.p[1]) / l };
    const c1 = -dot(m, a.d);
    const c2 = dot(m, b.d);
    if (c1 < @sqrt(0.5) or c2 < @sqrt(0.5)) return null;
    // 2 - 2 cos t is t squared for a small angle, and needs no inverse cosine
    return 4 - 2 * c1 - 2 * c2;
}

/// The pairing of the ends at one crossing that joins the most of them and, of those, turns the least.
const Pairing = struct {
    cost: [MOST_ENDS][MOST_ENDS]?f64 = @splat(@splat(null)),
    n: usize,
    now: [MOST_ENDS]usize = @splat(NONE),
    best: [MOST_ENDS]usize = @splat(NONE),
    pairs: usize = 0,
    turn: f64 = 0,

    fn look(s: *Pairing, first: usize, pairs: usize, turn: f64) void {
        var i = first;
        while (i < s.n and s.now[i] != NONE) i += 1;
        if (i >= s.n) {
            if (pairs > s.pairs or (pairs == s.pairs and pairs > 0 and turn < s.turn)) {
                s.best = s.now;
                s.pairs = pairs;
                s.turn = turn;
            }
            return;
        }
        for (i + 1..s.n) |j| {
            if (s.now[j] != NONE) continue;
            const c = s.cost[i][j] orelse continue;
            s.now[i] = j;
            s.now[j] = i;
            s.look(i + 1, pairs + 1, turn + c);
            s.now[i] = NONE;
            s.now[j] = NONE;
        }
        s.look(i + 1, pairs, turn);
    }
};

/// Which branch end goes on into which. Two ends alone at a crossing are one line, whatever the turn.
fn pairUp(n: *const Net, clear: []const f64, mate: []usize) !void {
    @memset(mate, NONE);
    var ends: std.ArrayList(usize) = .{};
    defer ends.deinit(alloc);
    for (n.crossings.items, 0..) |x, k| {
        if (x.into != k) continue;
        try n.endsAt(k, NONE, &ends);
        const v = ends.items;
        if (v.len == 2) {
            mate[v[0]] = v[1];
            mate[v[1]] = v[0];
        }
        if (v.len < 3 or v.len > MOST_ENDS) continue;
        var out: [MOST_ENDS]Leaver = undefined;
        for (v, 0..) |e, i| {
            const b = &n.branches.items[e / 2];
            const last = e % 2 == 1;
            var at: usize = 0;
            while (at + 1 < b.px.len and apart(n.f.at(pixelFrom(b, e, at)), x.at) < clear[e]) at += 1;
            at = @min(at, (b.px.len - 1) / 2);
            const from: f64 = @floatFromInt(at);
            out[i] = .{ .p = n.f.at(pixelFrom(b, e, at)), .d = leaving(n, b, last, from, from + 2 * x.half) };
        }
        var s = Pairing{ .n = v.len };
        for (0..v.len) |i| {
            for (i + 1..v.len) |j| s.cost[i][j] = turnOf(out[i], out[j]);
        }
        s.look(0, 0, 0);
        for (v, 0..) |e, i| {
            if (s.best[i] != NONE) mate[e] = v[s.best[i]];
        }
    }
}

/// A place of the line being made: where it is, and whether it was seen or stands for a stretch inside a crossing.
const Raw = struct { p: Pt, seen: bool };

const Line = std.ArrayList(Raw);

/// Adds a branch's pixels, but for those that are not yet clear of the others at a crossing it goes on through.
fn addBranch(n: *const Net, line: *Line, b: *const Branch, backwards: bool, clear: []const f64, mate: []const usize, index: usize) !void {
    const len = b.px.len;
    for (0..len) |s| {
        const i = if (backwards) len - 1 - s else s;
        const p = n.f.at(b.px[i]);
        var inside = false;
        for ([2]bool{ false, true }) |last| {
            const e = b.end(last);
            if (e == NONE or mate[endOf(index, last)] == NONE) continue;
            const k = n.crossings.items[n.root(e)];
            if (apart(p, k.at) < clear[endOf(index, last)]) inside = true;
        }
        if (!inside) try line.append(alloc, .{ .p = p, .seen = true });
    }
}

/// Fills a gap between two places by the curve that leaves and arrives in the line's own directions, a place a pixel.
fn bridge(line: *const Line, i: usize, j: usize, reach: usize, out: *Line, closed: bool) !void {
    const a = line.items[i].p;
    const b = line.items[j].p;
    const gap = apart(a, b);
    if (gap <= 1.5) return;
    const len = line.items.len;
    const first = if (i >= reach) i - reach else if (closed) (i + len - reach % len) % len else 0;
    const final = if (j + reach < len) j + reach else if (closed) (j + reach) % len else len - 1;
    const p = line.items[first].p;
    const q = line.items[final].p;
    var ta: Pt = .{ b[0] - a[0], b[1] - a[1] };
    var tb = ta;
    const dp = apart(p, a);
    const dq = apart(q, b);
    if (dp > 0) ta = .{ (a[0] - p[0]) / dp * gap, (a[1] - p[1]) / dp * gap };
    if (dq > 0) tb = .{ (q[0] - b[0]) / dq * gap, (q[1] - b[1]) / dq * gap };
    const steps: usize = @intFromFloat(@round(gap));
    for (1..@max(steps, 2)) |s| {
        const t = @as(f64, @floatFromInt(s)) / @as(f64, @floatFromInt(@max(steps, 2)));
        const h1 = (1 + 2 * t) * (1 - t) * (1 - t);
        const h2 = t * (1 - t) * (1 - t);
        const h3 = t * t * (3 - 2 * t);
        const h4 = t * t * (t - 1);
        try out.append(alloc, .{
            .p = .{ h1 * a[0] + h2 * ta[0] + h3 * b[0] + h4 * tb[0], h1 * a[1] + h2 * ta[1] + h3 * b[1] + h4 * tb[1] },
            .seen = false,
        });
    }
}

fn joined(line: *const Line, reach: usize, closed: bool) !Line {
    var out: Line = .{};
    errdefer out.deinit(alloc);
    const len = line.items.len;
    for (0..len) |i| {
        try out.append(alloc, line.items[i]);
        if (i + 1 < len) try bridge(line, i, i + 1, reach, &out, closed);
        if (i + 1 == len and closed and len > 2) try bridge(line, i, 0, reach, &out, true);
    }
    return out;
}

/// The place `off` steps along from i: round again on a closed line, null past the end of an open one.
fn along(i: usize, off: i64, len: usize, closed: bool) ?usize {
    const j = @as(i64, @intCast(i)) + off;
    const l: i64 = @intCast(len);
    if (closed) return @intCast(@mod(j, l));
    if (j < 0 or j >= l) return null;
    return @intCast(j);
}

/// The direction of the line at i, by the straight line of least squares through the places `reach` to either side, not
/// past the line's end nor over a gap in it.
fn heading(line: []const Raw, i: usize, reach: i64, closed: bool) Pt {
    var from: i64 = 0;
    var to: i64 = 0;
    while (from > -reach) : (from -= 1) {
        const j = along(i, from - 1, line.len, closed) orelse break;
        if (apart(line[j].p, line[along(i, from, line.len, closed).?].p) > 3) break;
    }
    while (to < reach) : (to += 1) {
        const j = along(i, to + 1, line.len, closed) orelse break;
        if (apart(line[j].p, line[along(i, to, line.len, closed).?].p) > 3) break;
    }
    const n: f64 = @floatFromInt(to - from + 1);
    const mid = @as(f64, @floatFromInt(from + to)) / 2;
    var sum: Pt = .{ 0, 0 };
    var off = from;
    while (off <= to) : (off += 1) {
        const p = line[along(i, off, line.len, closed).?].p;
        sum[0] += p[0];
        sum[1] += p[1];
    }
    var d: Pt = .{ 0, 0 };
    off = from;
    while (off <= to) : (off += 1) {
        const p = line[along(i, off, line.len, closed).?].p;
        const t = @as(f64, @floatFromInt(off)) - mid;
        d[0] += t * (p[0] - sum[0] / n);
        d[1] += t * (p[1] - sum[1] / n);
    }
    const l = @sqrt(d[0] * d[0] + d[1] * d[1]);
    if (l == 0) return .{ 1, 0 };
    return .{ d[0] / l, d[1] / l };
}

/// How far from p, going along d, the shape ends: null when it does not within `most`.
fn edgeFrom(f: *const Field, p: Pt, d: Pt, most: f64) ?f64 {
    const STEP = 0.25;
    var before = f.level(p);
    if (before < 127.5) return null;
    var t: f64 = STEP;
    while (t <= most) : (t += STEP) {
        const now = f.level(.{ p[0] + d[0] * t, p[1] + d[1] * t });
        if (now < 127.5) return t - STEP * (127.5 - now) / (before - now);
        before = now;
    }
    return null;
}

fn median(v: []f64) f64 {
    std.mem.sort(f64, v, {}, std.sort.asc(f64));
    return v[v.len / 2];
}

/// Moves each place that was seen to the middle of the shape across the line there, and measures the width; 0 where the
/// cut does not end.
fn toMiddle(f: *const Field, line: []Raw, half: f64, closed: bool, width: []f64) !void {
    const moved = try alloc.alloc(Pt, line.len);
    defer alloc.free(moved);
    const reach: i64 = @intFromFloat(@max(3, @ceil(half * 1.5)));
    for (line, 0..) |q, i| {
        moved[i] = q.p;
        width[i] = 0;
        if (!q.seen) continue;
        const d = heading(line, i, reach, closed);
        const side: Pt = .{ -d[1], d[0] };
        const a = edgeFrom(f, q.p, side, 3 * half + 2) orelse continue;
        const b = edgeFrom(f, q.p, .{ -side[0], -side[1] }, 3 * half + 2) orelse continue;
        const m = (a - b) / 2;
        moved[i] = .{ q.p[0] + side[0] * m, q.p[1] + side[1] * m };
        width[i] = a + b;
    }
    for (line, 0..) |*q, i| q.p = moved[i];
}

/// The places of a line without gaps, each in the middle of the shape and smoothed, with the width there.
fn centre(f: *const Field, line: []Raw, half: f64, closed: bool, free: [2]bool) ![]Place {
    const len = line.len;
    const width = try alloc.alloc(f64, len);
    defer alloc.free(width);
    try toMiddle(f, line, half, closed, width);
    var seen: std.ArrayList(f64) = .{};
    defer seen.deinit(alloc);
    for (width) |x| {
        if (x > 0) try seen.append(alloc, x);
    }
    const usual = if (seen.items.len > 0) median(seen.items) else 2 * half;
    // the staircase left in the places is taken out by a mean over a few of them, fewer towards an open end
    const soft: i64 = @intFromFloat(@min(4, @max(2, @round(half))));
    var out: std.ArrayList(Place) = .{};
    errdefer out.deinit(alloc);
    for (0..len) |i| {
        var r = soft;
        if (!closed) r = @min(r, @min(@as(i64, @intCast(i)), @as(i64, @intCast(len - 1 - i))));
        var sum: Pt = .{ 0, 0 };
        var n: f64 = 0;
        var off = -r;
        while (off <= r) : (off += 1) {
            const j = along(i, off, len, closed) orelse continue;
            sum[0] += line[j].p[0];
            sum[1] += line[j].p[1];
            n += 1;
        }
        try out.append(alloc, .{ sum[0] / n, sum[1] / n, if (width[i] > 0) width[i] else usual });
    }
    if (!closed) {
        for ([2]bool{ true, false }, 0..) |last, k| {
            if (last) std.mem.reverse(Place, out.items);
            if (free[1 - k]) try atTip(f, &out, half);
            if (last) std.mem.reverse(Place, out.items);
        }
    }
    // the border of one pixel is taken off again
    for (out.items) |*q| {
        q[0] -= 1;
        q[1] -= 1;
    }
    return out.toOwnedSlice(alloc);
}

/// Sets the first place where a round tip has its centre: half a width inside the shape's end.
fn atTip(f: *const Field, out: *std.ArrayList(Place), half: f64) !void {
    const v = out.items;
    const far: usize = @min(v.len - 1, @as(usize, @intFromFloat(@max(4, @ceil(2 * half)))));
    const a: Pt = .{ v[0][0], v[0][1] };
    const b: Pt = .{ v[far][0], v[far][1] };
    const l = apart(a, b);
    if (l == 0) return;
    const d: Pt = .{ (a[0] - b[0]) / l, (a[1] - b[1]) / l };
    const more = edgeFrom(f, a, d, 3 * half + 2) orelse return;
    const wide = v[far][2];
    const go = more - wide / 2;
    const tip: Place = .{ a[0] + d[0] * go, a[1] + d[1] * go, wide };
    if (go >= 0) {
        if (go > 0.25) try out.insert(alloc, 0, tip);
        return;
    }
    var k: usize = 0;
    while (k < far and -go > (a[0] - v[k][0]) * d[0] + (a[1] - v[k][1]) * d[1]) k += 1;
    if (k == 0) return;
    out.items[k - 1] = tip;
    std.mem.copyForwards(Place, out.items[0 .. v.len - k + 1], out.items[k - 1 ..]);
    out.shrinkRetainingCapacity(v.len - k + 1);
}

/// Adds what one line of raw places gives: nothing when it is shorter than it is wide, for that is a spot and not a curve.
fn finish(f: *const Field, list: *std.ArrayList(Curve), raw: *Line, half: f64, closed: bool, free: [2]bool) !void {
    if (raw.items.len < 2) return;
    // the middle first, so that a stretch filled in starts from it
    const width = try alloc.alloc(f64, raw.items.len);
    defer alloc.free(width);
    try toMiddle(f, raw.items, half, closed, width);
    var line = try joined(raw, @intFromFloat(@max(3, @ceil(2 * half))), closed);
    defer line.deinit(alloc);
    var long: f64 = 0;
    for (line.items[1..], line.items[0 .. line.items.len - 1]) |a, b| long += apart(a.p, b.p);
    if (long < 2 * half) return;
    const places = try centre(f, line.items, half, closed, free);
    errdefer alloc.free(places);
    try list.append(alloc, .{ .closed = closed, .places = places });
}

fn follow(f: *Field) ![]Curve {
    try thinField(f);
    trim(f);
    const owner = try alloc.alloc(usize, f.on.len);
    @memset(owner, NONE);
    const seen = alloc.alloc(bool, f.on.len) catch |e| {
        alloc.free(owner);
        return e;
    };
    @memset(seen, false);
    var net = Net{ .f = f, .owner = owner, .seen = seen };
    defer net.deinit();
    try net.findCrossings();
    try net.findBranches();
    try net.clean();
    const mate = try alloc.alloc(usize, net.branches.items.len * 2);
    defer alloc.free(mate);
    const clear = try alloc.alloc(f64, net.branches.items.len * 2);
    defer alloc.free(clear);
    try net.clearings(clear);
    try pairUp(&net, clear, mate);

    var list: std.ArrayList(Curve) = .{};
    errdefer {
        for (list.items) |c| alloc.free(c.places);
        list.deinit(alloc);
    }
    const used = try alloc.alloc(bool, net.branches.items.len);
    defer alloc.free(used);
    @memset(used, false);
    // first the lines with an end, each from its end; what is left goes round
    for ([2]bool{ false, true }) |round| {
        for (net.branches.items, 0..) |*b, first| {
            if (b.dead or used[first]) continue;
            var at = endOf(first, false);
            if (!round and !b.ring) {
                if (mate[at] != NONE) at = endOf(first, true);
                if (mate[at] != NONE) continue;
            }
            var raw: Line = .{};
            defer raw.deinit(alloc);
            var widths: std.ArrayList(f64) = .{};
            defer widths.deinit(alloc);
            var closed = b.ring;
            var free: [2]bool = .{ try net.loose(at), false };
            while (true) {
                const k = at / 2;
                used[k] = true;
                const backwards = at % 2 == 1;
                try addBranch(&net, &raw, &net.branches.items[k], backwards, clear, mate, k);
                try widths.append(alloc, net.branches.items[k].half);
                if (b.ring) break;
                free[1] = try net.loose(endOf(k, !backwards));
                const next = mate[endOf(k, !backwards)];
                if (next == NONE) break;
                if (used[next / 2]) {
                    closed = true;
                    break;
                }
                at = next;
            }
            try finish(f, &list, &raw, median(widths.items), closed, free);
        }
    }
    return list.toOwnedSlice(alloc);
}

/// The curves of the shape in a picture; null, with the reason said, when there is no answer. The caller frees them.
pub fn curves(id: i64) ?[]Curve {
    const im = img.get(id) orelse {
        _ = img.fail("image: no such image", .{});
        return null;
    };
    var f = fieldOf(im) orelse {
        _ = img.fail("image: out of memory", .{});
        return null;
    };
    defer f.deinit();
    return follow(&f) catch {
        _ = img.fail("image: out of memory", .{});
        return null;
    };
}
