//! A camera's lens: how it bends a picture, measured from pictures of a flat sheet and removed (IM10, the vision harness's
//! REQ-02 item 2).
//!
//! THE MODEL is OpenCV's, eight numbers in its order but the scale said once: f, cx, cy, k1, k2, p1, p2, k3. A point of the
//! straight picture (0-based pixels), u = (x - cx) / f, v = (y - cy) / f, r = u u + v v, is seen in the bent one at
//!     u (1 + k1 r + k2 r r + k3 r r r) + 2 p1 u v + p2 (r + 2 u u)        and likewise v
//! times f plus the centre. f is not the lens's focal length: it is the picture's longer side, and the k's go with it.
//!
//! THE FIT needs no camera matrix and no pose. A flat sheet seen by a lens that does not bend is a perspective of the sheet,
//! whatever the camera, so each picture has eight free numbers of its own and the lens seven that all pictures share. One
//! picture is enough. Levenberg and Marquardt's steps; each picture's eight are eliminated first, so the work grows with
//! the number of pictures and not with its cube.
//!
//! PAST ITS OWN FOLD the model comes back towards the middle, and would draw the picture a second time around its border.
//! `fold` is the radius where that begins, and nothing is read past it.

const std = @import("std");
const img = @import("image.zig");
const alloc = std.heap.c_allocator;

pub const Lens = struct { f: f64, cx: f64, cy: f64, k1: f64, k2: f64, p1: f64, p2: f64, k3: f64 };

pub fn lensOf(v: []const f64) ?Lens {
    if (v.len != 8) return null;
    for (v) |x| {
        if (!std.math.isFinite(x)) return null;
    }
    if (!(v[0] > 0)) return null;
    return .{ .f = v[0], .cx = v[1], .cy = v[2], .k1 = v[3], .k2 = v[4], .p1 = v[5], .p2 = v[6], .k3 = v[7] };
}

/// a lens and its fold, for many readings
pub const Glass = struct {
    lens: Lens,
    edge: f64,
    pub fn of(l: Lens) Glass {
        return .{ .lens = l, .edge = fold(&l) };
    }
    /// where a point of the straight picture is in the bent one; null past the fold
    pub fn bent(s: *const Glass, x: f64, y: f64) ?[2]f64 {
        const l = &s.lens;
        const u = (x - l.cx) / l.f;
        const v = (y - l.cy) / l.f;
        if (!(u * u + v * v <= s.edge)) return null;
        const b = bend(l, u, v);
        return .{ b[0] * l.f + l.cx, b[1] * l.f + l.cy };
    }
};

/// a point about the centre, bent, and how that moves with the point: [ x, y, dx/du, dx/dv = dy/du, dy/dv ]
fn bend(l: *const Lens, u: f64, v: f64) [5]f64 {
    const r = u * u + v * v;
    const g = 1.0 + r * (l.k1 + r * (l.k2 + r * l.k3));
    const dg = l.k1 + r * (2.0 * l.k2 + r * 3.0 * l.k3);
    return .{
        u * g + 2.0 * l.p1 * u * v + l.p2 * (r + 2.0 * u * u),
        v * g + l.p1 * (r + 2.0 * v * v) + 2.0 * l.p2 * u * v,
        g + 2.0 * u * u * dg + 2.0 * l.p1 * v + 6.0 * l.p2 * u,
        2.0 * u * v * dg + 2.0 * l.p1 * u + 2.0 * l.p2 * v,
        g + 2.0 * v * v * dg + 6.0 * l.p1 * v + 2.0 * l.p2 * u,
    };
}

/// The squared radius, in units of f, where the bent radius stops growing; 100 when it does not within ten f.
fn fold(l: *const Lens) f64 {
    var i: usize = 1;
    while (i <= 10_000) : (i += 1) {
        const r = @as(f64, @floatFromInt(i)) * 0.001;
        const q = r * r;
        if (1.0 + q * (3.0 * l.k1 + q * (5.0 * l.k2 + q * 7.0 * l.k3)) <= 0.0) return (r - 0.001) * (r - 0.001);
    }
    return 100.0;
}

/// Where a point of the straight picture is in the bent one; null past the fold.
pub fn toBent(l: *const Lens, p: [2]f64) ?[2]f64 {
    const u = (p[0] - l.cx) / l.f;
    const v = (p[1] - l.cy) / l.f;
    if (!(u * u + v * v <= fold(l))) return null;
    const b = bend(l, u, v);
    return .{ b[0] * l.f + l.cx, b[1] * l.f + l.cy };
}

/// Where a point of the bent picture is in the straight one, by Newton's steps; null when no point before the fold is seen
/// there.
pub fn toStraight(l: *const Lens, p: [2]f64) ?[2]f64 {
    const far = fold(l);
    const x = (p[0] - l.cx) / l.f;
    const y = (p[1] - l.cy) / l.f;
    if (!std.math.isFinite(x) or !std.math.isFinite(y)) return null;
    var u = x;
    var v = y;
    const r0 = u * u + v * v;
    if (r0 > far) {
        const s = 0.98 * @sqrt(far / r0);
        u *= s;
        v *= s;
    }
    var it: usize = 0;
    while (it < 60) : (it += 1) {
        const b = bend(l, u, v);
        const ex = x - b[0];
        const ey = y - b[1];
        if (@abs(ex) < 1e-13 and @abs(ey) < 1e-13) break;
        const det = b[2] * b[4] - b[3] * b[3];
        if (!(@abs(det) > 1e-9)) return null;
        var du = (ex * b[4] - ey * b[3]) / det;
        var dv = (ey * b[2] - ex * b[3]) / det;
        // a step stays this side of the fold
        var k: usize = 0;
        while ((u + du) * (u + du) + (v + dv) * (v + dv) > far) : (k += 1) {
            if (k == 40) return null;
            du *= 0.5;
            dv *= 0.5;
        }
        u += du;
        v += dv;
    }
    const b = bend(l, u, v);
    if (!(@abs(x - b[0]) < 1e-9 and @abs(y - b[1]) < 1e-9)) return null;
    return .{ u * l.f + l.cx, v * l.f + l.cy };
}

// ------------------------------------------------------------------ the fit

/// a place on the sheet and where it is seen (0-based pixels)
pub const Pair = struct { s: [2]f64, q: [2]f64 };

pub const Fit = struct {
    lens: Lens,
    /// the root mean square distance between a corner seen and the fit, in pixels, for the numbers left over
    rms: f64,
    /// the largest such distance
    worst: f64,
    /// how far from the centre the corners went, as a part of the way to the farthest corner of the picture
    reach: f64,
};

const L = 7;
const P = 8;

fn solve(comptime n: usize, a_in: *const [n][n]f64, b_in: *const [n]f64) ?[n]f64 {
    var a = a_in.*;
    var b = b_in.*;
    for (0..n) |k| {
        var p = k;
        for (k + 1..n) |r| {
            if (@abs(a[r][k]) > @abs(a[p][k])) p = r;
        }
        if (!(@abs(a[p][k]) > 1e-300)) return null;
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
    return b;
}

/// a picture's own perspective, sheet to straight picture, both about their middle and near 1
const Look = struct {
    h: [P]f64,
    mid: [2]f64,
    scale: f64,
    fn place(k: *const Look, s: [2]f64) [2]f64 {
        return .{ (s[0] - k.mid[0]) * k.scale, (s[1] - k.mid[1]) * k.scale };
    }
};

/// the first perspective of a picture, as if its lens did not bend: linear, by least squares
fn first(pairs: []const Pair, mid: [2]f64, f: f64) ?Look {
    var k = Look{ .h = undefined, .mid = .{ 0, 0 }, .scale = 1 };
    const nf: f64 = @floatFromInt(pairs.len);
    for (pairs) |p| {
        k.mid[0] += p.s[0] / nf;
        k.mid[1] += p.s[1] / nf;
    }
    var far: f64 = 0;
    for (pairs) |p| far = @max(far, @max(@abs(p.s[0] - k.mid[0]), @abs(p.s[1] - k.mid[1])));
    if (!(far > 0)) return null;
    k.scale = 1.0 / far;
    var a = std.mem.zeroes([P][P]f64);
    var b = std.mem.zeroes([P]f64);
    for (pairs) |p| {
        const s = k.place(p.s);
        const x = (p.q[0] - mid[0]) / f;
        const y = (p.q[1] - mid[1]) / f;
        const rows = [2][P]f64{
            .{ s[0], s[1], 1, 0, 0, 0, -s[0] * x, -s[1] * x },
            .{ 0, 0, 0, s[0], s[1], 1, -s[0] * y, -s[1] * y },
        };
        const want = [2]f64{ x, y };
        for (0..2) |t| {
            for (0..P) |i| {
                b[i] += rows[t][i] * want[t];
                for (0..P) |j| a[i][j] += rows[t][i] * rows[t][j];
            }
        }
    }
    k.h = solve(P, &a, &b) orelse return null;
    return k;
}

/// the seven of the lens: the centre's move from the picture's middle, k1, k2, k3, p1, p2, in units of f
fn lensFrom(v: *const [L]f64, mid: [2]f64, f: f64) Lens {
    return .{ .f = f, .cx = mid[0] + v[0] * f, .cy = mid[1] + v[1] * f, .k1 = v[2], .k2 = v[3], .k3 = v[4], .p1 = v[5], .p2 = v[6] };
}

/// How far a pair is from the fit, and how that moves with the lens and with the picture's perspective.
fn gap(v: *const [L]f64, l: *const Lens, k: *const Look, p: *const Pair, mid: [2]f64, jl: *[2][L]f64, jh: *[2][P]f64) ?[2]f64 {
    const s = k.place(p.s);
    const h = &k.h;
    const d = h[6] * s[0] + h[7] * s[1] + 1.0;
    if (!(d > 1e-6)) return null;
    const x = (h[0] * s[0] + h[1] * s[1] + h[2]) / d;
    const y = (h[3] * s[0] + h[4] * s[1] + h[5]) / d;
    const u = x - v[0];
    const w = y - v[1];
    const r = u * u + w * w;
    const b = bend(l, u, w);
    const dx = [2][2]f64{ .{ b[2], b[3] }, .{ b[3], b[4] } };
    jl[0] = .{ 1.0 - b[2], -b[3], u * r, u * r * r, u * r * r * r, 2.0 * u * w, r + 2.0 * u * u };
    jl[1] = .{ -b[3], 1.0 - b[4], w * r, w * r * r, w * r * r * r, r + 2.0 * w * w, 2.0 * u * w };
    for (0..2) |t| {
        const a = dx[t][0] / d;
        const c = dx[t][1] / d;
        jh[t] = .{ a * s[0], a * s[1], a, c * s[0], c * s[1], c, -(a * x + c * y) * s[0], -(a * x + c * y) * s[1] };
    }
    return .{ (p.q[0] - mid[0]) / l.f - (b[0] + v[0]), (p.q[1] - mid[1]) / l.f - (b[1] + v[1]) };
}

fn total(v: *const [L]f64, looks: []const Look, views: []const []const Pair, mid: [2]f64, f: f64) ?f64 {
    const l = lensFrom(v, mid, f);
    var jl: [2][L]f64 = undefined;
    var jh: [2][P]f64 = undefined;
    var sum: f64 = 0;
    for (views, 0..) |pairs, i| {
        for (pairs) |*p| {
            const e = gap(v, &l, &looks[i], p, mid, &jl, &jh) orelse return null;
            sum += e[0] * e[0] + e[1] * e[1];
        }
    }
    return if (std.math.isFinite(sum)) sum else null;
}

/// The lens that `views` were taken through, each a flat sheet's places and where they are seen in a picture of w by h.
/// null when there are too few places to tell, or when they agree with no lens of the model.
pub fn fit(views: []const []const Pair, w: usize, h: usize) ?Fit {
    if (views.len == 0 or w < 2 or h < 2) return null;
    var count: usize = 0;
    for (views) |v| {
        if (v.len < 12) return null;
        count += v.len;
    }
    const free = 2 * count - (L + P * views.len);
    const f: f64 = @floatFromInt(@max(w, h));
    const mid = [2]f64{ (@as(f64, @floatFromInt(w)) - 1.0) / 2.0, (@as(f64, @floatFromInt(h)) - 1.0) / 2.0 };
    const looks = alloc.alloc(Look, views.len) catch return null;
    defer alloc.free(looks);
    const tries = alloc.alloc(Look, views.len) catch return null;
    defer alloc.free(tries);
    const Block = struct { a: [P][P]f64, b: [L][P]f64, g: [P]f64, y: [L + 1][P]f64 };
    const blocks = alloc.alloc(Block, views.len) catch return null;
    defer alloc.free(blocks);
    for (views, 0..) |v, i| looks[i] = first(v, mid, f) orelse return null;
    var v = std.mem.zeroes([L]f64);
    var now = total(&v, looks, views, mid, f) orelse return null;
    var damp: f64 = 1e-3;
    var it: usize = 0;
    while (it < 100) : (it += 1) {
        // the normal equations: the lens's block, each picture's, and what ties the two
        const l = lensFrom(&v, mid, f);
        var c = std.mem.zeroes([L][L]f64);
        var g = std.mem.zeroes([L]f64);
        for (views, 0..) |pairs, n| {
            const bk = &blocks[n];
            bk.* = std.mem.zeroes(Block);
            for (pairs) |*p| {
                var jl: [2][L]f64 = undefined;
                var jh: [2][P]f64 = undefined;
                const e = gap(&v, &l, &looks[n], p, mid, &jl, &jh) orelse return null;
                for (0..2) |t| {
                    for (0..L) |i| {
                        g[i] += jl[t][i] * e[t];
                        for (0..L) |j| c[i][j] += jl[t][i] * jl[t][j];
                        for (0..P) |j| bk.b[i][j] += jl[t][i] * jh[t][j];
                    }
                    for (0..P) |i| {
                        bk.g[i] += jh[t][i] * e[t];
                        for (0..P) |j| bk.a[i][j] += jh[t][i] * jh[t][j];
                    }
                }
            }
        }
        var better = false;
        var gain: f64 = 0;
        var tries_left: usize = 12;
        while (tries_left > 0 and !better) : (tries_left -= 1) {
            var cc = c;
            var gg = g;
            for (0..L) |i| cc[i][i] += damp * c[i][i] + 1e-12;
            var fine = true;
            for (blocks) |*bk| {
                var a = bk.a;
                for (0..P) |i| a[i][i] += damp * bk.a[i][i] + 1e-15;
                bk.y[L] = solve(P, &a, &bk.g) orelse {
                    fine = false;
                    break;
                };
                for (0..L) |i| {
                    bk.y[i] = solve(P, &a, &bk.b[i]) orelse {
                        fine = false;
                        break;
                    };
                }
                if (!fine) break;
                for (0..L) |i| {
                    for (0..P) |k| gg[i] -= bk.b[i][k] * bk.y[L][k];
                    for (0..L) |j| {
                        for (0..P) |k| cc[i][j] -= bk.b[i][k] * bk.y[j][k];
                    }
                }
            }
            if (fine) {
                if (solve(L, &cc, &gg)) |step| {
                    var vv = v;
                    for (0..L) |i| vv[i] += step[i];
                    for (blocks, 0..) |*bk, n| {
                        tries[n] = looks[n];
                        for (0..P) |k| {
                            var s = bk.y[L][k];
                            for (0..L) |i| s -= bk.y[i][k] * step[i];
                            tries[n].h[k] += s;
                        }
                    }
                    if (total(&vv, tries, views, mid, f)) |then| {
                        if (then <= now) {
                            better = true;
                            gain = now - then;
                            now = then;
                            v = vv;
                            @memcpy(looks, tries);
                        }
                    }
                }
            }
            damp = if (better) @max(damp * 0.2, 1e-12) else damp * 8.0;
        }
        if (!better or gain <= 1e-13 * now) break;
    }
    const l = lensFrom(&v, mid, f);
    // what the corners say about the fit, in pixels
    var worst: f64 = 0;
    var out2: f64 = 0;
    var jl: [2][L]f64 = undefined;
    var jh: [2][P]f64 = undefined;
    const edge = fold(&l);
    for (views, 0..) |pairs, n| {
        for (pairs) |*p| {
            const e = gap(&v, &l, &looks[n], p, mid, &jl, &jh) orelse return null;
            worst = @max(worst, @sqrt(e[0] * e[0] + e[1] * e[1]) * f);
            const s = toStraight(&l, p.q) orelse return null;
            const a = (s[0] - l.cx) / f;
            const b = (s[1] - l.cy) / f;
            if (!(a * a + b * b < edge)) return null;
            const qx = p.q[0] - l.cx;
            const qy = p.q[1] - l.cy;
            out2 = @max(out2, qx * qx + qy * qy);
        }
    }
    const rx = @max(l.cx + 0.5, @as(f64, @floatFromInt(w)) - 0.5 - l.cx);
    const ry = @max(l.cy + 0.5, @as(f64, @floatFromInt(h)) - 0.5 - l.cy);
    // a centre far outside the picture is a fit that found no lens
    if (!(@abs(v[0]) < 0.25 and @abs(v[1]) < 0.25)) return null;
    return .{
        .lens = l,
        .rms = @sqrt(now * f * f / @as(f64, @floatFromInt(free)) * 2.0),
        .worst = worst,
        .reach = @min(1.0, @sqrt(out2 / (rx * rx + ry * ry))),
    };
}

// ------------------------------------------------------------------ the picture

fn invert(m: *const [9]f64) ?[9]f64 {
    const c = [9]f64{
        m[4] * m[8] - m[5] * m[7], m[2] * m[7] - m[1] * m[8], m[1] * m[5] - m[2] * m[4],
        m[5] * m[6] - m[3] * m[8], m[0] * m[8] - m[2] * m[6], m[2] * m[3] - m[0] * m[5],
        m[3] * m[7] - m[4] * m[6], m[1] * m[6] - m[0] * m[7], m[0] * m[4] - m[1] * m[3],
    };
    const det = m[0] * c[0] + m[1] * c[3] + m[2] * c[6];
    if (!(@abs(det) > 1e-300)) return null;
    var out: [9]f64 = undefined;
    for (0..9) |i| out[i] = c[i] / det;
    return out;
}

/// The bent picture made straight and then moved by the matrix `m` (straight pixels to pixels of the result), in ONE reading
/// of the pixels: bilinear as `geom.warp`; what the picture does not hold, or the lens folds, is `fill`.
pub fn warp(id: i64, m: *const [9]f64, l: *const Lens, dw: u32, dh: u32, fill: u8) i64 {
    const im = img.get(id) orelse return img.fail("image: no such image", .{});
    if (dw == 0 or dh == 0) return img.fail("image: a straightened picture needs a target size", .{});
    const inv = invert(m) orelse return img.fail("image: the matrix of a straightened picture is singular", .{});
    const c: usize = im.c;
    const area = std.math.mul(usize, dw, dh) catch return img.fail("image: out of memory", .{});
    const size = std.math.mul(usize, area, c) catch return img.fail("image: out of memory", .{});
    const out = alloc.alloc(u8, size) catch return img.fail("image: out of memory", .{});
    const W: f64 = @floatFromInt(im.w);
    const H: f64 = @floatFromInt(im.h);
    const edge = fold(l);
    for (0..dh) |y| {
        const fy: f64 = @floatFromInt(y);
        for (0..dw) |x| {
            const fx: f64 = @floatFromInt(x);
            const o = out[(y * dw + x) * c ..][0..c];
            const d = inv[6] * fx + inv[7] * fy + inv[8];
            const u = ((inv[0] * fx + inv[1] * fy + inv[2]) / d - l.cx) / l.f;
            const v = ((inv[3] * fx + inv[4] * fy + inv[5]) / d - l.cy) / l.f;
            if (!(u * u + v * v <= edge)) {
                @memset(o, fill);
                continue;
            }
            const b = bend(l, u, v);
            const X = b[0] * l.f + l.cx;
            const Y = b[1] * l.f + l.cy;
            if (!(X > -1.0 and Y > -1.0 and X < W and Y < H)) {
                @memset(o, fill);
                continue;
            }
            const x0 = @floor(X);
            const y0 = @floor(Y);
            const ax = X - x0;
            const ay = Y - y0;
            const ix: i64 = @intFromFloat(x0);
            const iy: i64 = @intFromFloat(y0);
            for (0..c) |k| {
                const p00 = tap(im, ix, iy, k, fill);
                const p10 = tap(im, ix + 1, iy, k, fill);
                const p01 = tap(im, ix, iy + 1, k, fill);
                const p11 = tap(im, ix + 1, iy + 1, k, fill);
                o[k] = img.round8((p00 * (1.0 - ax) + p10 * ax) * (1.0 - ay) + (p01 * (1.0 - ax) + p11 * ax) * ay);
            }
        }
    }
    return img.adopt(dw, dh, im.c, out);
}

inline fn tap(im: *const img.Image, x: i64, y: i64, k: usize, fill: u8) f64 {
    if (x < 0 or y < 0 or x >= im.w or y >= im.h) return @floatFromInt(fill);
    return @floatFromInt(im.px[(@as(usize, @intCast(y)) * im.w + @as(usize, @intCast(x))) * im.c + k]);
}

// ------------------------------------------------------------------ the texts the numbers cross in

/// The numbers of a text, between blanks; null when one is not a number.
pub fn numbers(t: []const u8, out: *std.ArrayList(f64)) bool {
    var it = std.mem.tokenizeAny(u8, t, " ,");
    while (it.next()) |x| {
        out.append(alloc, std.fmt.parseFloat(f64, x) catch return false) catch return false;
    }
    return true;
}

/// "sx sy x y;sx sy x y|..." : a picture's pairs between bars; null when it is not so written.
pub fn fitText(t: []const u8, w: usize, h: usize) ?Fit {
    var pairs: std.ArrayList(Pair) = .{};
    defer pairs.deinit(alloc);
    var ends: std.ArrayList(usize) = .{};
    defer ends.deinit(alloc);
    var row: std.ArrayList(f64) = .{};
    defer row.deinit(alloc);
    var pics = std.mem.tokenizeScalar(u8, t, '|');
    while (pics.next()) |pic| {
        var rows = std.mem.tokenizeScalar(u8, pic, ';');
        while (rows.next()) |r| {
            row.clearRetainingCapacity();
            if (!numbers(r, &row) or row.items.len != 4) return null;
            for (row.items) |x| {
                if (!std.math.isFinite(x)) return null;
            }
            pairs.append(alloc, .{ .s = .{ row.items[0], row.items[1] }, .q = .{ row.items[2], row.items[3] } }) catch return null;
        }
        ends.append(alloc, pairs.items.len) catch return null;
    }
    const views = alloc.alloc([]const Pair, ends.items.len) catch return null;
    defer alloc.free(views);
    var from: usize = 0;
    for (ends.items, 0..) |e, i| {
        views[i] = pairs.items[from..e];
        from = e;
    }
    return fit(views, w, h);
}
