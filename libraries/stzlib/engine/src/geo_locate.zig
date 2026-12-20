//! Map work on many points in ONE call (RADAR-CUGEO-01 (a), decided 2026-12-20).
//!
//! Measured before this file existed: through haro.exe a projected point cost
//! 0.64 us against 0.042 us of math, and a place located in Niger's eight
//! regions 13.5 us, most of it the call into the engine and the copy of a
//! whole ring on every containment test. These functions take every point at
//! once, so each ring is read once and each point costs its math.
//!
//! THE ANSWERS ARE THE ONE-POINT ANSWERS, BIT FOR BIT:
//!   - project / invert call geo_projection.forward / invert, the functions
//!     the one-point calls use, and say per point whether it has an image;
//!   - locate answers what stzGeoFeatures.IndexAt answers: the first feature
//!     whose box holds the place and one of whose parts holds it outside that
//!     part's holes. A ring's containment is the parity of the edges that flip
//!     it (geo_projection.ringEdgeFlips); the band index below only chooses
//!     WHICH edges to ask, and an edge that cannot flip the place is never
//!     needed, so the parity is the same.

const std = @import("std");
const gp = @import("geo_projection.zig");

const DEG: f64 = std.math.pi / 180.0;

fn wrapPi(x: f64) f64 {
    var y = @mod(x + std.math.pi, 2.0 * std.math.pi);
    if (y < 0) y += 2.0 * std.math.pi;
    return y - std.math.pi;
}

// ------------------------------------------------------------ one ring, indexed

/// A ring with its edges sorted into longitude bands. A place's meridian can
/// only be crossed by an edge whose longitude span covers it, so the test asks
/// the edges of the place's band and no others. A ring the bands cannot
/// describe safely (wider than 179 degrees, or with an edge of 180 degrees or
/// more) is not indexed, and its test is the plain one over every edge.
pub const RingIndex = struct {
    ring: []const f64,
    n: usize = 0,
    lon0: f64 = 0, // degrees: the ring's westernmost longitude
    span: f64 = 0, // degrees
    w: f64 = 1, // degrees: one band's width
    bands: usize = 0, // 0 = not indexed
    starts: []u32 = &.{},
    edges: []u32 = &.{},

    pub fn init(a: std.mem.Allocator, ring: []const f64) !RingIndex {
        var r = RingIndex{ .ring = ring, .n = ring.len / 2 };
        if (r.n < 3) return r;
        var lo = ring[0];
        var hi = ring[0];
        var k: usize = 0;
        while (k < r.n) : (k += 1) {
            const x = ring[k * 2];
            if (x < lo) lo = x;
            if (x > hi) hi = x;
            const y = ring[((k + 1) % r.n) * 2];
            if (@abs(y - x) >= 180.0) return r;
        }
        if (hi - lo >= 179.0) return r;
        const nb: usize = @max(1, @min(r.n / 2, 4096));
        r.lon0 = lo;
        r.span = hi - lo;
        r.w = if (r.span > 0) r.span / @as(f64, @floatFromInt(nb)) else 1.0;
        // a band narrower than this is near the rounding the margin absorbs
        if (r.w < 1e-7) return r;
        // count, then fill: each edge goes in every band its span touches,
        // one band wider on each side, which absorbs the rounding between
        // degrees here and the radians of the test
        const counts = try a.alloc(u32, nb + 1);
        defer a.free(counts);
        @memset(counts, 0);
        k = 0;
        while (k < r.n) : (k += 1) {
            const b = r.bandRange(k, nb);
            var t = b[0];
            while (t <= b[1]) : (t += 1) counts[t] += 1;
        }
        const starts = try a.alloc(u32, nb + 1);
        errdefer a.free(starts);
        var acc: u32 = 0;
        for (0..nb) |t| {
            starts[t] = acc;
            acc += counts[t];
        }
        starts[nb] = acc;
        const edges = try a.alloc(u32, acc);
        @memset(counts, 0);
        k = 0;
        while (k < r.n) : (k += 1) {
            const b = r.bandRange(k, nb);
            var t = b[0];
            while (t <= b[1]) : (t += 1) {
                edges[starts[t] + counts[t]] = @intCast(k);
                counts[t] += 1;
            }
        }
        r.bands = nb;
        r.starts = starts;
        r.edges = edges;
        return r;
    }

    fn bandOf(self: *const RingIndex, t_deg: f64, nb: usize) usize {
        const f = @floor(t_deg / self.w);
        if (!(f > 0)) return 0;
        const b: usize = @intFromFloat(@min(f, @as(f64, @floatFromInt(nb - 1))));
        return b;
    }

    fn bandRange(self: *const RingIndex, k: usize, nb: usize) [2]usize {
        const x = self.ring[k * 2] - self.lon0;
        const y = self.ring[((k + 1) % self.n) * 2] - self.lon0;
        var b0 = self.bandOf(@min(x, y), nb);
        var b1 = self.bandOf(@max(x, y), nb);
        if (b0 > 0) b0 -= 1;
        if (b1 + 1 < nb) b1 += 1;
        return .{ b0, b1 };
    }

    pub fn deinit(self: *RingIndex, a: std.mem.Allocator) void {
        if (self.bands > 0) {
            a.free(self.starts);
            a.free(self.edges);
        }
        self.bands = 0;
    }

    /// The answer gp.ringContains gives for this ring and place.
    pub fn contains(self: *const RingIndex, lon_deg: f64, lat_deg: f64) bool {
        if (self.bands == 0) return gp.ringContains(self.ring, lon_deg, lat_deg);
        const l0 = lon_deg * DEG;
        const f0 = lat_deg * DEG;
        // the place's longitude measured east of the ring's western edge
        const t = wrapPi(l0 - self.lon0 * DEG) / DEG;
        if (t < -self.w or t > self.span + self.w) return false; // no edge spans it
        const b = self.bandOf(t, self.bands);
        var inside = false;
        var e = self.starts[b];
        const e1 = self.starts[b + 1];
        while (e < e1) : (e += 1) {
            if (gp.ringEdgeFlips(self.ring, self.edges[e], self.n, l0, f0)) inside = !inside;
        }
        return inside;
    }
};

// ------------------------------------------------------------ features

/// One part of a feature: its outer ring and its holes.
pub const Part = struct {
    outer: RingIndex,
    holes: []RingIndex,
};

/// One feature: the box stzGeoFeatures keeps for it (lon0, lat0, lon1, lat1,
/// over every vertex of every ring, as BoundsOf computes it) and its parts.
pub const Feature = struct {
    box: [4]f64,
    parts: []Part,
};

/// Features in the order stzGeoFeatures holds them. A feature is a list of
/// parts, a part a list of flat [lon, lat, ...] rings: the outer edge, then
/// its holes. The rings are borrowed; they must outlive the locator.
pub const Locator = struct {
    a: std.mem.Allocator,
    feats: []Feature,

    pub fn init(a: std.mem.Allocator, rings: []const []const []const []const f64) !Locator {
        const feats = try a.alloc(Feature, rings.len);
        var made: usize = 0;
        errdefer {
            for (feats[0..made]) |*f| freeFeature(a, f);
            a.free(feats);
        }
        for (rings, 0..) |fr, fi| {
            var box = [4]f64{ 0, 0, 0, 0 };
            var seen = false;
            for (fr) |pr| for (pr) |rg| {
                var k: usize = 0;
                while (k + 1 < rg.len) : (k += 2) {
                    const x = rg[k];
                    const y = rg[k + 1];
                    if (!seen) {
                        box = .{ x, y, x, y };
                        seen = true;
                    } else {
                        if (x < box[0]) box[0] = x;
                        if (x > box[2]) box[2] = x;
                        if (y < box[1]) box[1] = y;
                        if (y > box[3]) box[3] = y;
                    }
                }
            };
            const parts = try a.alloc(Part, fr.len);
            var pm: usize = 0;
            errdefer {
                for (parts[0..pm]) |*p| freePart(a, p);
                a.free(parts);
            }
            for (fr) |pr| {
                // a part with no ring answers FALSE, as IndexAt's would raise; it is skipped
                const outer_ring: []const f64 = if (pr.len > 0) pr[0] else &.{};
                var outer = try RingIndex.init(a, outer_ring);
                errdefer outer.deinit(a);
                const nh = if (pr.len > 0) pr.len - 1 else 0;
                const holes = try a.alloc(RingIndex, nh);
                var hm: usize = 0;
                errdefer {
                    for (holes[0..hm]) |*h| h.deinit(a);
                    a.free(holes);
                }
                for (0..nh) |h| {
                    holes[h] = try RingIndex.init(a, pr[h + 1]);
                    hm += 1;
                }
                parts[pm] = .{ .outer = outer, .holes = holes };
                pm += 1;
            }
            feats[fi] = .{ .box = box, .parts = parts };
            made += 1;
        }
        return .{ .a = a, .feats = feats };
    }

    fn freePart(a: std.mem.Allocator, p: *Part) void {
        p.outer.deinit(a);
        for (p.holes) |*h| h.deinit(a);
        a.free(p.holes);
    }

    fn freeFeature(a: std.mem.Allocator, f: *Feature) void {
        for (f.parts) |*p| freePart(a, p);
        a.free(f.parts);
    }

    pub fn deinit(self: *Locator) void {
        for (self.feats) |*f| freeFeature(self.a, f);
        self.a.free(self.feats);
    }

    /// The position, from 1, of the first feature holding the place, or 0.
    pub fn locate(self: *const Locator, lon: f64, lat: f64) usize {
        for (self.feats, 0..) |*f, i| {
            if (lon < f.box[0] or lon > f.box[2] or lat < f.box[1] or lat > f.box[3]) continue;
            for (f.parts) |*p| {
                if (p.outer.n == 0) continue;
                if (!p.outer.contains(lon, lat)) continue;
                var hole = false;
                for (p.holes) |*h| {
                    if (h.contains(lon, lat)) hole = true;
                }
                if (!hole) return i + 1;
            }
        }
        return 0;
    }
};

// ------------------------------------------------------------ tests

test "the band index answers what the plain test answers, on a ring and on many places" {
    const a = std.testing.allocator;
    // a ring of 697 vertices with a wobble, and a concave notch
    var ring: [697 * 2]f64 = undefined;
    for (0..697) |i| {
        const t = @as(f64, @floatFromInt(i)) / 697.0 * 2.0 * std.math.pi;
        const r = 5.0 + 1.5 * @sin(7.0 * t);
        ring[i * 2] = 8.0 + r * @cos(t);
        ring[i * 2 + 1] = 17.0 + 0.8 * r * @sin(t);
    }
    var ix = try RingIndex.init(a, &ring);
    defer ix.deinit(a);
    try std.testing.expect(ix.bands > 0);
    var agree: usize = 0;
    var inside: usize = 0;
    var k: usize = 0;
    while (k < 40000) : (k += 1) {
        // a grid finer than the bands, reaching past the ring on every side,
        // with places exactly on vertex longitudes too
        const lon = -2.0 + @as(f64, @floatFromInt(k % 200)) * 0.1;
        const lat = 8.0 + @as(f64, @floatFromInt(k / 200)) * 0.09;
        const p = gp.ringContains(&ring, lon, lat);
        const q = ix.contains(lon, lat);
        if (p == q) agree += 1;
        if (p) inside += 1;
    }
    var v: usize = 0;
    while (v < 697) : (v += 1) {
        const p = gp.ringContains(&ring, ring[v * 2], ring[v * 2 + 1] - 0.01);
        if (p == ix.contains(ring[v * 2], ring[v * 2 + 1] - 0.01)) agree += 1;
    }
    try std.testing.expectEqual(@as(usize, 40000 + 697), agree);
    try std.testing.expect(inside > 1000 and inside < 39000);
}

test "a ring the bands cannot describe falls back to the plain test" {
    const a = std.testing.allocator;
    const wide = [_]f64{ -170, 10, 170, 10, 170, 20, -170, 20 };
    var ix = try RingIndex.init(a, &wide);
    defer ix.deinit(a);
    try std.testing.expectEqual(@as(usize, 0), ix.bands);
    try std.testing.expectEqual(gp.ringContains(&wide, 179, 15), ix.contains(179, 15));
    try std.testing.expectEqual(gp.ringContains(&wide, 0, 15), ix.contains(0, 15));
}

test "locate gives the first feature holding a place, and a hole excludes" {
    const a = std.testing.allocator;
    const sq1 = [_]f64{ 0, 0, 10, 0, 10, 10, 0, 10 };
    const hole = [_]f64{ 4, 4, 6, 4, 6, 6, 4, 6 };
    const sq2 = [_]f64{ 5, 5, 15, 5, 15, 15, 5, 15 };
    const p1 = [_][]const f64{ &sq1, &hole };
    const p2 = [_][]const f64{&sq2};
    const f1 = [_][]const []const f64{&p1};
    const f2 = [_][]const []const f64{&p2};
    const feats = [_][]const []const []const f64{ &f1, &f2 };
    var loc = try Locator.init(a, &feats);
    defer loc.deinit();
    try std.testing.expectEqual(@as(usize, 1), loc.locate(2, 2));
    try std.testing.expectEqual(@as(usize, 2), loc.locate(5.5, 5.5)); // in feature 1's hole, so feature 2
    try std.testing.expectEqual(@as(usize, 1), loc.locate(8, 8)); // both: the first wins
    try std.testing.expectEqual(@as(usize, 0), loc.locate(20, 20));
}
