//! code_fit.zig -- where a decoded QR lies, to a fraction of a pixel (IM10 of SOFTANZA_IMAGE_INTELLIGENCE.md).
//!
//! quirc gives four corners in whole pixels, and the one far from the three finder patterns is an estimate. But a code
//! that was decoded is a drawing we know: every square is dark or light, so every border between a dark and a light
//! square is a line whose place in the grid is exact. This file finds those borders in the gray picture, each where the
//! brightness crosses half way, and fits the one perspective that puts the grid on them. Hundreds of borders fix eight
//! numbers, so the corners come out far finer than a pixel, the far one included.
//!
//! One more number is fitted with them: how far every border has moved from dark towards light. Printing ink spreads, and a
//! picture's gamma moves the half-way brightness; both move all borders alike, and neither may move a corner.
//!
//! Through a LENS that bends, a code's sides are curves and no perspective fits them: its corners would come out pushed
//! away from the middle of the picture. With the lens known, the same fit works in the straight picture and reads each
//! brightness where the lens put it, on the pixels of the picture itself; the corners are then the straight picture's.
//!
//! Coordinates are on pixel EDGES (the left edge of pixel 0 is 0), as quirc's corners are.

const std = @import("std");
const optics = @import("lens.zig");

pub const Fit = struct {
    pts: [8]f64, // the four corners, from the top left, clockwise
    edges: usize, // how many borders the fit rests on
    rms: f64, // how far they lie from the fitted grid, in pixels
    sigma: f64, // the standard error of the least certain corner, in pixels
};

const N = 9; // eight numbers of the perspective, and the spread

const Persp = struct {
    h: [8]f64,
    fn at(s: *const Persp, u: f64, v: f64) [3]f64 {
        const d = s.h[6] * u + s.h[7] * v + 1.0;
        return .{ (s.h[0] * u + s.h[1] * v + s.h[2]) / d, (s.h[3] * u + s.h[4] * v + s.h[5]) / d, d };
    }
};

/// solves A x = b in place by elimination with pivoting; false when A is singular
fn solve(comptime n: usize, a: *[n][n]f64, b: *[n]f64) bool {
    for (0..n) |k| {
        var p = k;
        for (k + 1..n) |r| {
            if (@abs(a[r][k]) > @abs(a[p][k])) p = r;
        }
        if (@abs(a[p][k]) < 1e-12) return false;
        std.mem.swap([n]f64, &a[k], &a[p]);
        std.mem.swap(f64, &b[k], &b[p]);
        for (k + 1..n) |r| {
            const f = a[r][k] / a[k][k];
            if (f == 0) continue;
            for (k..n) |c| a[r][c] -= f * a[k][c];
            b[r] -= f * b[k];
        }
    }
    var i: usize = n;
    while (i > 0) {
        i -= 1;
        var s = b[i];
        for (i + 1..n) |c| s -= a[i][c] * b[c];
        b[i] = s / a[i][i];
    }
    return true;
}

const square = [4][2]f64{ .{ -1, -1 }, .{ 1, -1 }, .{ 1, 1 }, .{ -1, 1 } };

fn fromCorners(c: [8]f64) ?Persp {
    var a = std.mem.zeroes([8][8]f64);
    var b = [_]f64{0} ** 8;
    for (0..4) |k| {
        const u = square[k][0];
        const v = square[k][1];
        a[2 * k] = .{ u, v, 1, 0, 0, 0, -u * c[2 * k], -v * c[2 * k] };
        a[2 * k + 1] = .{ 0, 0, 0, u, v, 1, -u * c[2 * k + 1], -v * c[2 * k + 1] };
        b[2 * k] = c[2 * k];
        b[2 * k + 1] = c[2 * k + 1];
    }
    if (!solve(8, &a, &b)) return null;
    return .{ .h = b };
}

const Pic = struct {
    g: []const u8,
    w: usize,
    h: usize,
    ox: f64, // the fit works about the middle of the code
    oy: f64,
    glass: ?*const optics.Glass = null, // the lens the picture was taken through
    /// the brightness at a point, between pixel centres by straight lines; null outside the picture
    fn at(s: *const Pic, x: f64, y: f64) ?f64 {
        var fx = x + s.ox - 0.5;
        var fy = y + s.oy - 0.5;
        if (s.glass) |g| {
            const b = g.bent(fx, fy) orelse return null;
            fx = b[0];
            fy = b[1];
        }
        if (!(fx >= 0 and fy >= 0)) return null;
        if (fx > @as(f64, @floatFromInt(s.w - 1)) or fy > @as(f64, @floatFromInt(s.h - 1))) return null;
        const x0: usize = @intFromFloat(fx);
        const y0: usize = @intFromFloat(fy);
        const x1 = @min(x0 + 1, s.w - 1);
        const y1 = @min(y0 + 1, s.h - 1);
        const ax = fx - @as(f64, @floatFromInt(x0));
        const ay = fy - @as(f64, @floatFromInt(y0));
        const p = s.g;
        const a: f64 = @floatFromInt(p[y0 * s.w + x0]);
        const b: f64 = @floatFromInt(p[y0 * s.w + x1]);
        const c: f64 = @floatFromInt(p[y1 * s.w + x0]);
        const d: f64 = @floatFromInt(p[y1 * s.w + x1]);
        return (a * (1 - ax) + b * ax) * (1 - ay) + (c * (1 - ax) + d * ax) * ay;
    }
};

const Border = struct { row: [N]f64, d: f64 }; // row . step = d

fn dark(bits: []const u8, n: usize, r: isize, c: isize) bool {
    if (r < 0 or c < 0 or r >= n or c >= n) return false; // the quiet zone is light
    const i = @as(usize, @intCast(r)) * n + @as(usize, @intCast(c));
    return bits[i >> 3] & (@as(u8, 1) << @intCast(i & 7)) != 0;
}

/// The half-way brightness around each square: the middle of the mean of the dark and the mean of the light squares
/// within three squares of it, so a shadow over a part of the code moves only that part's level. 0 contrast: no level.
fn levels(pic: *const Pic, p: *const Persp, bits: []const u8, n: usize, out: [][2]f64, sums: [][4]f64) void {
    const fnn: f64 = @floatFromInt(n);
    const W = n + 1;
    for (0..W) |i| {
        sums[i] = .{ 0, 0, 0, 0 };
        sums[i * W] = .{ 0, 0, 0, 0 };
    }
    for (0..n) |r| {
        for (0..n) |c| {
            const q = p.at((@as(f64, @floatFromInt(c)) + 0.5) / fnn * 2 - 1, (@as(f64, @floatFromInt(r)) + 0.5) / fnn * 2 - 1);
            var v = [4]f64{ 0, 0, 0, 0 };
            if (pic.at(q[0], q[1])) |g| {
                if (dark(bits, n, @intCast(r), @intCast(c))) v = .{ g, 1, 0, 0 } else v = .{ 0, 0, g, 1 };
            }
            for (0..4) |k| sums[(r + 1) * W + c + 1][k] = v[k] + sums[r * W + c + 1][k] + sums[(r + 1) * W + c][k] - sums[r * W + c][k];
        }
    }
    for (0..n) |r| {
        for (0..n) |c| {
            const r0 = r -| 3;
            const c0 = c -| 3;
            const r1 = @min(n, r + 4);
            const c1 = @min(n, c + 4);
            var s: [4]f64 = undefined;
            for (0..4) |k| s[k] = sums[r1 * W + c1][k] - sums[r0 * W + c1][k] - sums[r1 * W + c0][k] + sums[r0 * W + c0][k];
            out[r * n + c] = .{ 0, 0 };
            if (s[1] > 0 and s[3] > 0) out[r * n + c] = .{ (s[0] / s[1] + s[2] / s[3]) / 2, s[2] / s[3] - s[0] / s[1] };
        }
    }
}

/// one border: where along its own normal the brightness crosses the level from dark to light, nearest to where it is expected
fn measure(pic: *const Pic, p: *const Persp, n: usize, gx: f64, gy: f64, vertical: bool, dark_first: bool, level: f64, win: f64) ?Border {
    const fnn: f64 = @floatFromInt(n);
    const u = gx / fnn * 2 - 1;
    const v = gy / fnn * 2 - 1;
    const q = p.at(u, v);
    const D = q[2];
    // the steps of one square along u and along v, in pixels
    const k = 2.0 / fnn / D;
    const du = [2]f64{ (p.h[0] - q[0] * p.h[6]) * k, (p.h[3] - q[1] * p.h[6]) * k };
    const dv = [2]f64{ (p.h[1] - q[0] * p.h[7]) * k, (p.h[4] - q[1] * p.h[7]) * k };
    const along = if (vertical) dv else du;
    const across = if (vertical) du else dv;
    const len = @sqrt(along[0] * along[0] + along[1] * along[1]);
    if (!(len > 0.5)) return null;
    var nx = -along[1] / len;
    var ny = along[0] / len;
    var m = nx * across[0] + ny * across[1]; // a square's width along the normal
    if (m < 0) {
        nx = -nx;
        ny = -ny;
        m = -m;
    }
    if (!(m > 0.8)) return null;
    if (!dark_first) {
        nx = -nx;
        ny = -ny;
    }
    const reach = win * m;
    const count: usize = @intFromFloat(@min(400.0, @ceil(2 * reach / 0.25)));
    const step = 2 * reach / @as(f64, @floatFromInt(count));
    var best: ?f64 = null;
    var before: f64 = pic.at(q[0] - reach * nx, q[1] - reach * ny) orelse return null;
    for (1..count + 1) |i| {
        const t = -reach + step * @as(f64, @floatFromInt(i));
        const now = pic.at(q[0] + t * nx, q[1] + t * ny) orelse return null;
        if (before < level and now >= level) {
            const at = t - step * (now - level) / (now - before);
            if (best == null or @abs(at) < @abs(best.?)) best = at;
        }
        before = now;
    }
    const d = best orelse return null;
    return .{ .d = d, .row = .{
        nx * u / D,                               nx * v / D,                               nx / D,
        ny * u / D,                               ny * v / D,                               ny / D,
        -(nx * q[0] + ny * q[1]) * u / D,         -(nx * q[0] + ny * q[1]) * v / D,         1,
    } };
}

fn lessThan(_: void, a: f64, b: f64) bool {
    return a < b;
}

/// The place of a decoded code whose squares are `bits` (quirc's cell_bitmap, `n` squares a side), starting from the
/// corners quirc gave; with a `glass`, both are in the straight picture. null when the borders do not agree on a place near them; the caller then keeps what it had.
pub fn fit(alloc: std.mem.Allocator, gray: []const u8, w: usize, h: usize, n: usize, bits: []const u8, start: [8]f64, glass: ?*const optics.Glass) ?Fit {
    if (n < 21 or w < 2 or h < 2) return null;
    var pic = Pic{ .g = gray, .w = w, .h = h, .ox = 0, .oy = 0, .glass = glass };
    for (0..4) |k| {
        pic.ox += start[2 * k] / 4;
        pic.oy += start[2 * k + 1] / 4;
    }
    var c = start;
    for (0..4) |k| {
        c[2 * k] -= pic.ox;
        c[2 * k + 1] -= pic.oy;
    }
    var p = fromCorners(c) orelse return null;
    // a square's size in pixels, from the four sides
    var round: f64 = 0;
    for (0..4) |k| round += std.math.hypot(c[2 * k] - c[(2 * k + 2) % 8], c[2 * k + 1] - c[(2 * k + 3) % 8]);
    const module = round / 4 / @as(f64, @floatFromInt(n));
    if (!(module > 1)) return null;
    // a long side of a large square is read at several places; a very large code is read at every few borders
    const reads: usize = @intFromFloat(@max(1.0, @min(4.0, @floor(module / 3))));
    const skip: usize = 1 + n * n * reads / 8000;

    const lv = alloc.alloc([2]f64, n * n) catch return null;
    defer alloc.free(lv);
    const sums = alloc.alloc([4]f64, (n + 1) * (n + 1)) catch return null;
    defer alloc.free(sums);
    var list: std.ArrayList(Border) = .{};
    defer list.deinit(alloc);
    var gaps: std.ArrayList(f64) = .{};
    defer gaps.deinit(alloc);

    var result: ?Fit = null;
    const rounds = 12;
    for (0..rounds) |it| {
        levels(&pic, &p, bits, n, lv, sums);
        list.clearRetainingCapacity();
        const win: f64 = if (it < 4) 0.95 else 0.6;
        var tried: usize = 0;
        var turn: usize = 0;
        for (0..2) |way| {
            for (0..n + 1) |line| {
                for (0..n) |pos| {
                    const l: isize = @intCast(line);
                    const o: isize = @intCast(pos);
                    const first = if (way == 0) dark(bits, n, o, l - 1) else dark(bits, n, l - 1, o);
                    const second = if (way == 0) dark(bits, n, o, l) else dark(bits, n, l, o);
                    if (first == second) continue;
                    turn += 1;
                    if (turn % skip != 0) continue;
                    const near = @min(line, n - 1);
                    const level = if (way == 0) lv[pos * n + near] else lv[near * n + pos];
                    if (level[1] < 12) continue; // too little contrast to say where a border is
                    for (0..reads) |k| {
                        const f = @as(f64, @floatFromInt(pos)) + (@as(f64, @floatFromInt(k)) + 0.5) / @as(f64, @floatFromInt(reads));
                        const g: f64 = @floatFromInt(line);
                        tried += 1;
                        const b = (if (way == 0) measure(&pic, &p, n, g, f, true, first, level[0], win) else measure(&pic, &p, n, f, g, false, first, level[0], win)) orelse continue;
                        list.append(alloc, b) catch return null;
                    }
                }
            }
        }
        if (list.items.len < 40 or list.items.len * 2 < tried) return null;

        // Tukey's weights about the present fit, a few times: a border that is hidden or misread loses its say
        var x = [_]f64{0} ** N;
        var cov: [N][N]f64 = undefined;
        var used: usize = 0;
        var sum2: f64 = 0;
        for (0..5) |inner| {
            gaps.clearRetainingCapacity();
            for (list.items) |b| {
                var e = b.d;
                for (0..N) |i| e -= b.row[i] * x[i];
                gaps.append(alloc, @abs(e)) catch return null;
            }
            std.mem.sort(f64, gaps.items, {}, lessThan);
            const scale = @max(0.01, 1.4826 * gaps.items[gaps.items.len / 2]);
            const far = if (inner == 0) @max(4.7 * scale, 0.6 * module) else 4.7 * scale;
            var a = std.mem.zeroes([N][N]f64);
            var r = [_]f64{0} ** N;
            used = 0;
            sum2 = 0;
            for (list.items) |b| {
                var e = b.d;
                for (0..N) |i| e -= b.row[i] * x[i];
                if (@abs(e) >= far) continue;
                const z = 1 - (e / far) * (e / far);
                const wt = z * z;
                used += 1;
                sum2 += e * e;
                for (0..N) |i| {
                    r[i] += wt * b.row[i] * b.d;
                    for (0..N) |j| a[i][j] += wt * b.row[i] * b.row[j];
                }
            }
            if (used < 40) return null;
            cov = a;
            if (!solve(N, &a, &r)) return null;
            x = r;
        }
        for (0..8) |i| p.h[i] += x[i];

        var moved: f64 = 0;
        var now: [8]f64 = undefined;
        for (0..4) |k| {
            const q = p.at(square[k][0], square[k][1]);
            if (!(q[2] > 0)) return null;
            now[2 * k] = q[0];
            now[2 * k + 1] = q[1];
            moved = @max(moved, std.math.hypot(q[0] - c[2 * k], q[1] - c[2 * k + 1]));
        }
        if (!(moved < 2 * module + 1)) return null; // it settled on another part of the picture
        if (it < 4 or used * 10 < list.items.len * 6) continue;

        const rms = @sqrt(sum2 / @as(f64, @floatFromInt(used - N)));
        var worst: f64 = 0;
        for (0..4) |k| {
            const q = [2]f64{ now[2 * k], now[2 * k + 1] };
            const D = p.h[6] * square[k][0] + p.h[7] * square[k][1] + 1;
            const u = square[k][0] / D;
            const v = square[k][1] / D;
            var var2: f64 = 0;
            for (0..2) |axis| {
                var g = [_]f64{0} ** N;
                g[3 * axis] = u;
                g[3 * axis + 1] = v;
                g[3 * axis + 2] = 1 / D;
                g[6] = -q[axis] * u;
                g[7] = -q[axis] * v;
                var a = cov;
                var s = g;
                if (!solve(N, &a, &s)) return null;
                for (0..N) |i| var2 += g[i] * s[i];
            }
            worst = @max(worst, @sqrt(var2) * rms);
        }
        for (0..4) |k| {
            now[2 * k] += pic.ox;
            now[2 * k + 1] += pic.oy;
        }
        const last = result;
        result = .{ .pts = now, .edges = used, .rms = rms, .sigma = worst };
        if (last) |b| {
            var step: f64 = 0;
            for (0..8) |i| step = @max(step, @abs(b.pts[i] - now[i]));
            if (step < 0.0005) break;
        }
    }
    const f = result orelse return null;
    if (f.rms > 0.25 * module) return null;
    return f;
}
