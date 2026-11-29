const std = @import("std");
const allocator = std.heap.c_allocator;

var prng: std.Random.DefaultPrng = std.Random.DefaultPrng.init(0);
var seeded: bool = false;

fn ensureSeeded() void {
    if (!seeded) {
        const seed: u64 = @bitCast(std.time.milliTimestamp());
        prng = std.Random.DefaultPrng.init(seed);
        seeded = true;
    }
}

// ─── C ABI: Seed ───

pub fn stz_random_seed(s: u64) callconv(.c) void {
    prng = std.Random.DefaultPrng.init(s);
    seeded = true;
}

// ─── C ABI: Single Random Numbers ───

pub fn stz_random_int(min: i64, max: i64) callconv(.c) i64 {
    ensureSeeded();
    if (min >= max) return min;
    // Span arithmetic is MODULAR on purpose. `max - min + 1` overflowed i64
    // for spans wider than 2^63 (e.g. minInt..maxInt), which panicked in
    // ReleaseSafe. `max -% min` bit-cast to u64 is the exact span for ANY
    // i64 pair, because the true span always fits in u64.
    const span: u64 = @bitCast(max -% min);
    if (span == std.math.maxInt(u64)) {
        // The full [minInt, maxInt] range: every i64 equally likely.
        return @bitCast(prng.random().int(u64));
    }
    // Unchanged draw path for every range that worked before -- seeded
    // sequences must not move for an edge fix.
    const r = prng.random().intRangeLessThan(u64, 0, span + 1);
    // Wrapping add is exact here: min + r lands in [min, max] by
    // construction, so the modular result IS the mathematical one.
    return min +% @as(i64, @bitCast(r));
}

pub fn stz_random_float(min: f64, max: f64) callconv(.c) f64 {
    ensureSeeded();
    if (min >= max) return min;
    const r = prng.random().float(f64);
    return min + r * (max - min);
}

// ─── C ABI: Gaussian / Exponential (F3 of the random audit) ───
//
// The library had ONLY uniform draws (int/float/bool/weighted) -- no normal,
// no exponential -- which a stats/ML tier cannot live on. Both ride Zig's
// std ziggurat samplers on the SAME seeded stream as everything else, so
// SeedRandom() governs them too and "seed once, reproduce everything" stays
// true. The N-variants fill a caller buffer and draw in the same order as N
// scalar calls would -- the bulk form IS the scalar sequence, and the guard
// asserts exactly that.

pub fn stz_random_gauss(mean: f64, stddev: f64) callconv(.c) f64 {
    ensureSeeded();
    return mean + stddev * prng.random().floatNorm(f64);
}

pub fn stz_random_exp(lambda: f64) callconv(.c) f64 {
    ensureSeeded();
    if (lambda <= 0) return 0;
    return prng.random().floatExp(f64) / lambda;
}

pub fn stz_random_n_gauss(n: usize, mean: f64, stddev: f64, buf: [*]f64) callconv(.c) usize {
    ensureSeeded();
    for (buf[0..n]) |*v| v.* = mean + stddev * prng.random().floatNorm(f64);
    return n;
}

pub fn stz_random_n_exp(n: usize, lambda: f64, buf: [*]f64) callconv(.c) usize {
    ensureSeeded();
    if (lambda <= 0) return 0;
    for (buf[0..n]) |*v| v.* = prng.random().floatExp(f64) / lambda;
    return n;
}

// ─── C ABI: Poisson / Binomial (MATH-DISCRETE-RANDOM-01) ───
//
// Discrete draws on the SAME seeded stream, so SeedRandom() governs them too. EXACT
// algorithms, never a normal approximation dressed as a count:
//   Poisson   lambda < 10: inversion by sequential search (one uniform per draw);
//             lambda >= 10: Hoermann's PTRS, transformed rejection with a squeeze
//             (W. Hoermann, "The transformed rejection method for generating Poisson
//             random variables", 1993), O(1) per draw however large lambda is.
//   Binomial  n*p < 30 (p taken as the smaller of p and 1 - p): inversion by sequential
//             search from P(X = 0) = (1-p)^n, exact and cheap because the search is short;
//             n*p >= 30: Hoermann's BTRS (W. Hoermann, "The generation of binomial random
//             variates", 1993), O(1) per draw. A p above one half is drawn as n - Binomial(n, 1-p).
// An argument that has no draw -- a negative or NaN lambda, a lambda past 1e15, a negative
// or non-integer-sized n, a p outside [0, 1] -- answers -1, which no draw can be.

const POISSON_MAX: f64 = 1e15;
const BINOMIAL_MAX_TRIALS: i64 = 1 << 53;

fn poissonInversion(lam: f64) i64 {
    const u = prng.random().float(f64);
    var p = @exp(-lam);
    var cdf = p;
    var k: i64 = 0;
    while (u > cdf) {
        k += 1;
        p *= lam / @as(f64, @floatFromInt(k));
        cdf += p;
        // the tail has fallen below one part in 2^53 of the mass: nothing past here can be drawn
        if (p == 0) break;
    }
    return k;
}

fn poissonPtrs(lam: f64) i64 {
    const slam = @sqrt(lam);
    const loglam = @log(lam);
    const b = 0.931 + 2.53 * slam;
    const a = -0.059 + 0.02483 * b;
    const invalpha = 1.1239 + 1.1328 / (b - 3.4);
    const vr = 0.9277 - 3.6224 / (b - 2.0);
    while (true) {
        const u = prng.random().float(f64) - 0.5;
        const v = prng.random().float(f64);
        const us = 0.5 - @abs(u);
        const kf = @floor((2.0 * a / us + b) * u + lam + 0.43);
        if (us >= 0.07 and v <= vr) return @intFromFloat(kf);
        if (kf < 0 or (us < 0.013 and v > us)) continue;
        if (@log(v) + @log(invalpha) - @log(a / (us * us) + b) <= -lam + kf * loglam - std.math.lgamma(f64, kf + 1.0)) {
            return @intFromFloat(kf);
        }
    }
}

pub fn stz_random_poisson(lambda: f64) callconv(.c) i64 {
    ensureSeeded();
    // `!(x >= 0)` rather than `x < 0`: a NaN has no draw either
    if (!(lambda >= 0) or lambda > POISSON_MAX) return -1;
    if (lambda == 0) return 0;
    if (lambda < 10.0) return poissonInversion(lambda);
    return poissonPtrs(lambda);
}

fn binomialInversion(n: i64, p: f64) i64 {
    const nf: f64 = @floatFromInt(n);
    const q = 1.0 - p;
    const g = p / q;
    // P(X = 0) = (1-p)^n, through log1p so a tiny p loses nothing
    var pk = @exp(nf * std.math.log1p(-p));
    var cdf = pk;
    const u = prng.random().float(f64);
    var k: i64 = 0;
    while (u > cdf) {
        if (k >= n) return n;
        pk *= (nf - @as(f64, @floatFromInt(k))) / @as(f64, @floatFromInt(k + 1)) * g;
        k += 1;
        cdf += pk;
        if (pk == 0) break;
    }
    return k;
}

/// the remainder of Stirling's formula for ln(k!): ln(k!) minus ((k + 1/2) ln(k + 1) - (k + 1) + 1/2 ln(2 pi))
fn stirlingTail(k: f64) f64 {
    if (k <= 9.0) {
        return std.math.lgamma(f64, k + 1.0) - ((k + 0.5) * @log(k + 1.0) - (k + 1.0) + 0.9189385332046728);
    }
    const kp1sq = (k + 1.0) * (k + 1.0);
    return (1.0 / 12.0 - (1.0 / 360.0 - 1.0 / 1260.0 / kp1sq) / kp1sq) / (k + 1.0);
}

fn binomialBtrs(n: i64, p: f64) i64 {
    const nf: f64 = @floatFromInt(n);
    const spq = @sqrt(nf * p * (1.0 - p));
    const b = 1.15 + 2.53 * spq;
    const a = -0.0873 + 0.0248 * b + 0.01 * p;
    const c = nf * p + 0.5;
    const vr = 0.92 - 4.2 / b;
    const r = p / (1.0 - p);
    const alpha = (2.83 + 5.1 / b) * spq;
    const m = @floor((nf + 1.0) * p);
    while (true) {
        const u = prng.random().float(f64) - 0.5;
        var v = prng.random().float(f64);
        const us = 0.5 - @abs(u);
        const k = @floor((2.0 * a / us + b) * u + c);
        if (k < 0 or k > nf) continue;
        if (us >= 0.07 and v <= vr) return @intFromFloat(k);
        v = @log(v * alpha / (a / (us * us) + b));
        const ub = (m + 0.5) * @log((m + 1.0) / (r * (nf - m + 1.0))) +
            (nf + 1.0) * @log((nf - m + 1.0) / (nf - k + 1.0)) +
            (k + 0.5) * @log(r * (nf - k + 1.0) / (k + 1.0)) +
            stirlingTail(m) + stirlingTail(nf - m) - stirlingTail(k) - stirlingTail(nf - k);
        if (v <= ub) return @intFromFloat(k);
    }
}

pub fn stz_random_binomial(trials: i64, p: f64) callconv(.c) i64 {
    ensureSeeded();
    if (trials < 0 or trials > BINOMIAL_MAX_TRIALS or !(p >= 0 and p <= 1)) return -1;
    if (trials == 0 or p == 0) return 0;
    if (p == 1) return trials;
    const flip = p > 0.5;
    const pp = if (flip) 1.0 - p else p;
    const nf: f64 = @floatFromInt(trials);
    const x = if (nf * pp < 30.0) binomialInversion(trials, pp) else binomialBtrs(trials, pp);
    return if (flip) trials - x else x;
}

pub fn stz_random_n_poisson(n: usize, lambda: f64, buf: [*]i64) callconv(.c) usize {
    ensureSeeded();
    if (!(lambda >= 0) or lambda > POISSON_MAX) return 0;
    for (buf[0..n]) |*v| v.* = stz_random_poisson(lambda);
    return n;
}

pub fn stz_random_n_binomial(n: usize, trials: i64, p: f64, buf: [*]i64) callconv(.c) usize {
    ensureSeeded();
    if (trials < 0 or trials > BINOMIAL_MAX_TRIALS or !(p >= 0 and p <= 1)) return 0;
    for (buf[0..n]) |*v| v.* = stz_random_binomial(trials, p);
    return n;
}

// ─── C ABI: N Random Integers in Range ───

pub fn stz_random_n_in_range(n: usize, min: i64, max: i64, buf: [*]i64) callconv(.c) usize {
    ensureSeeded();
    if (n == 0 or min > max) return 0;
    var i: usize = 0;
    while (i < n) : (i += 1) {
        buf[i] = stz_random_int(min, max);
    }
    return n;
}

pub fn stz_random_n_unique_in_range(n: usize, min: i64, max: i64, buf: [*]i64) callconv(.c) usize {
    ensureSeeded();
    if (min > max) return 0;
    const range: u64 = @intCast(max - min + 1);
    const actual_n = @min(n, range);
    if (actual_n == 0) return 0;

    if (range <= 10000) {
        const pool = allocator.alloc(i64, range) catch return 0;
        defer allocator.free(pool);
        var val = min;
        for (pool) |*slot| {
            slot.* = val;
            val += 1;
        }
        var remaining = range;
        var count: usize = 0;
        while (count < actual_n) : (count += 1) {
            const idx = prng.random().intRangeLessThan(u64, 0, remaining);
            buf[count] = pool[@intCast(idx)];
            remaining -= 1;
            pool[@intCast(idx)] = pool[@intCast(remaining)];
        }
        return actual_n;
    }

    // Same rejection sampling as always -- draw, skip duplicates -- so the
    // draw ORDER and distribution are untouched. Only the membership test
    // changed: it was a linear scan over everything accepted so far, making
    // the whole fill O(n^2); a hash set makes it O(n) expected. At n=5000
    // from a wide range that is ~12.5M comparisons replaced by 5000 probes.
    if (actual_n > std.math.maxInt(u32)) return 0;
    var seen = std.AutoHashMap(i64, void).init(allocator);
    defer seen.deinit();
    seen.ensureTotalCapacity(@intCast(actual_n)) catch return 0;
    var count: usize = 0;
    while (count < actual_n) {
        const candidate = stz_random_int(min, max);
        const gop = seen.getOrPutAssumeCapacity(candidate);
        if (gop.found_existing) continue;
        buf[count] = candidate;
        count += 1;
    }
    return actual_n;
}

// ─── C ABI: Shuffle array in-place ───

pub fn stz_random_shuffle(buf: [*]i64, len: usize) callconv(.c) void {
    ensureSeeded();
    if (len <= 1) return;
    var i = len - 1;
    while (i > 0) : (i -= 1) {
        const j = prng.random().intRangeLessThan(usize, 0, i + 1);
        const tmp = buf[i];
        buf[i] = buf[j];
        buf[j] = tmp;
    }
}

// ─── C ABI: Random boolean with probability ───

pub fn stz_random_bool(probability: f64) callconv(.c) i32 {
    ensureSeeded();
    const r = prng.random().float(f64);
    return if (r < probability) 1 else 0;
}

// ─── C ABI: Random pick from weighted distribution ───

pub fn stz_random_weighted(weights: [*]const f64, n: usize) callconv(.c) usize {
    ensureSeeded();
    if (n == 0) return 0;
    var total: f64 = 0;
    for (weights[0..n]) |w| total += w;
    if (total <= 0) return 0;
    var r = prng.random().float(f64) * total;
    for (weights[0..n], 0..) |w, i| {
        r -= w;
        if (r <= 0) return i;
    }
    return n - 1;
}

// ─── Tests ───

test "random int in range" {
    stz_random_seed(42);
    var i: usize = 0;
    while (i < 100) : (i += 1) {
        const v = stz_random_int(1, 10);
        try std.testing.expect(v >= 1 and v <= 10);
    }
}

test "random int same min max" {
    stz_random_seed(42);
    try std.testing.expectEqual(@as(i64, 5), stz_random_int(5, 5));
}

test "random float in range" {
    stz_random_seed(42);
    var i: usize = 0;
    while (i < 100) : (i += 1) {
        const v = stz_random_float(0.0, 1.0);
        try std.testing.expect(v >= 0.0 and v < 1.0);
    }
}

test "random n in range" {
    stz_random_seed(42);
    var buf: [10]i64 = undefined;
    const count = stz_random_n_in_range(10, 1, 100, &buf);
    try std.testing.expectEqual(@as(usize, 10), count);
    for (buf[0..count]) |v| {
        try std.testing.expect(v >= 1 and v <= 100);
    }
}

test "random n unique in range" {
    stz_random_seed(42);
    var buf: [5]i64 = undefined;
    const count = stz_random_n_unique_in_range(5, 1, 10, &buf);
    try std.testing.expectEqual(@as(usize, 5), count);
    var i: usize = 0;
    while (i < count) : (i += 1) {
        try std.testing.expect(buf[i] >= 1 and buf[i] <= 10);
        var j = i + 1;
        while (j < count) : (j += 1) {
            try std.testing.expect(buf[i] != buf[j]);
        }
    }
}

test "random n unique capped by range" {
    stz_random_seed(42);
    var buf: [10]i64 = undefined;
    const count = stz_random_n_unique_in_range(10, 1, 3, &buf);
    try std.testing.expectEqual(@as(usize, 3), count);
}

test "random shuffle" {
    stz_random_seed(42);
    var arr = [_]i64{ 1, 2, 3, 4, 5 };
    stz_random_shuffle(&arr, 5);
    var sum: i64 = 0;
    for (arr) |v| sum += v;
    try std.testing.expectEqual(@as(i64, 15), sum);
}

test "random bool" {
    stz_random_seed(42);
    var trues: u32 = 0;
    var i: usize = 0;
    while (i < 1000) : (i += 1) {
        if (stz_random_bool(0.5) == 1) trues += 1;
    }
    try std.testing.expect(trues > 300 and trues < 700);
}

test "random weighted" {
    stz_random_seed(42);
    const weights = [_]f64{ 1.0, 0.0, 0.0 };
    const idx = stz_random_weighted(&weights, 3);
    try std.testing.expectEqual(@as(usize, 0), idx);
}

test "gaussian: seeded moments inside bands, bulk equals scalar sequence" {
    stz_random_seed(4242);
    var sum: f64 = 0;
    var sumsq: f64 = 0;
    const N = 20000;
    var i: usize = 0;
    while (i < N) : (i += 1) {
        const v = stz_random_gauss(0, 1);
        sum += v;
        sumsq += v * v;
    }
    const mean = sum / N;
    const sd = @sqrt(sumsq / N - mean * mean);
    // stderr(mean)=0.0071, stderr(sd)~0.005: these bands are >5 sigma wide,
    // set from arithmetic, not from a run that happened to pass.
    try std.testing.expect(@abs(mean) < 0.04);
    try std.testing.expect(sd > 0.96 and sd < 1.04);

    // mean/stddev transform actually applies
    stz_random_seed(7);
    const a = stz_random_gauss(10, 2);
    stz_random_seed(7);
    const z = stz_random_gauss(0, 1);
    try std.testing.expectApproxEqAbs(10 + 2 * z, a, 1e-12);

    // bulk IS the scalar sequence
    var bulk: [8]f64 = undefined;
    stz_random_seed(99);
    _ = stz_random_n_gauss(8, 1.5, 0.5, &bulk);
    stz_random_seed(99);
    for (bulk) |b| {
        try std.testing.expectApproxEqAbs(stz_random_gauss(1.5, 0.5), b, 0);
    }
}

test "exponential: positive, mean 1/lambda, bulk equals scalar sequence" {
    stz_random_seed(1234);
    var sum2: f64 = 0;
    const N = 20000;
    var i: usize = 0;
    while (i < N) : (i += 1) {
        const v = stz_random_exp(2.0);
        try std.testing.expect(v > 0);
        sum2 += v;
    }
    const mean = sum2 / N;
    try std.testing.expect(mean > 0.47 and mean < 0.53); // true 0.5, stderr 0.0035

    try std.testing.expectEqual(@as(f64, 0), stz_random_exp(0));
    try std.testing.expectEqual(@as(f64, 0), stz_random_exp(-1));

    var bulk: [8]f64 = undefined;
    stz_random_seed(55);
    _ = stz_random_n_exp(8, 3.0, &bulk);
    stz_random_seed(55);
    for (bulk) |b| {
        try std.testing.expectApproxEqAbs(stz_random_exp(3.0), b, 0);
    }
}

test "random int survives the extremes of i64" {
    stz_random_seed(1);
    // The full span used to overflow the range computation and panic.
    var i: usize = 0;
    while (i < 50) : (i += 1) {
        _ = stz_random_int(std.math.minInt(i64), std.math.maxInt(i64));
    }
    // Narrow ranges pressed against both ends stay in range.
    i = 0;
    while (i < 200) : (i += 1) {
        const hi = stz_random_int(std.math.maxInt(i64) - 3, std.math.maxInt(i64));
        try std.testing.expect(hi >= std.math.maxInt(i64) - 3);
        const lo = stz_random_int(std.math.minInt(i64), std.math.minInt(i64) + 3);
        try std.testing.expect(lo <= std.math.minInt(i64) + 3);
        const mid = stz_random_int(-2, 1);
        try std.testing.expect(mid >= -2 and mid <= 1);
    }
}

test "n unique above the pool cutoff: unique, in range, complete" {
    stz_random_seed(7);
    var buf: [5000]i64 = undefined;
    // range 1e6 > 10000 forces the rejection path (the old O(n^2) one).
    const got = stz_random_n_unique_in_range(5000, 1, 1_000_000, &buf);
    try std.testing.expectEqual(@as(usize, 5000), got);
    var seen = std.AutoHashMap(i64, void).init(std.testing.allocator);
    defer seen.deinit();
    for (buf[0..got]) |v| {
        try std.testing.expect(v >= 1 and v <= 1_000_000);
        const gop = try seen.getOrPut(v);
        try std.testing.expect(!gop.found_existing);
    }
}

// ─── discrete draws, against exact mass functions computed OUTSIDE the engine (MATH-DISCRETE-RANDOM-01) ───
//
// The cell probabilities below are the exact Poisson and binomial mass functions, summed into
// cells of about two per cent of the mass each, computed with Python's decimal module at eighty
// digits and written out as plain numbers (scratchpad/gen_discrete_oracle.py). Nothing here
// calls the engine's own lgamma or its own special functions to say what the answer should be.
// Each case draws 200,000 values on a fixed seed and holds the chi-square statistic under
// df + 6 sqrt(2 df): a band six standard deviations wide, set by arithmetic and not by a run
// that happened to pass.

const ChiCase = struct { edges: []const i64, probs: []const f64 };

const pois_3_5 = ChiCase{
    .edges = &[_]i64{ 0, 1, 2, 3, 4, 5, 6, 7, 8 },
    .probs = &[_]f64{ 0.0301973834223185, 0.10569084197811475, 0.18495897346170082, 0.21578546903865095, 0.18881228540881959, 0.1321685997861737, 0.077098349875268, 0.038549174937634, 0.02673892209131969 },
};
const pois_9_5 = ChiCase{
    .edges = &[_]i64{ 0, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18 },
    .probs = &[_]f64{ 0.04026268234060995, 0.04826576592007957, 0.07642079604012599, 0.10371393748302812, 0.1231603007610959, 0.13000253969226788, 0.1235024127076545, 0.10666117461115615, 0.0844400965671653, 0.061706224414466944, 0.041872080852674, 0.026518984540026866, 0.02454468513952854, 0.008928318930120305 },
};
const pois_10_5 = ChiCase{
    .edges = &[_]i64{ 0, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 19 },
    .probs = &[_]f64{ 0.021093565587437958, 0.029286885501497842, 0.05125204962762123, 0.07687807444143184, 0.10090247270437928, 0.1177195514884425, 0.12360552906286462, 0.11798709592364351, 0.10323870893318807, 0.08338511106142113, 0.06253883329606585, 0.043777183307246094, 0.02872877654538025, 0.028095053533349804, 0.011511108986030014 },
};
const pois_40 = ChiCase{
    .edges = &[_]i64{ 0, 29, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 52, 55 },
    .probs = &[_]f64{ 0.029379578931185014, 0.032314574181284625, 0.02382641414288267, 0.029783017678603342, 0.03610062748921617, 0.04247132645790138, 0.04853865880903015, 0.05393184312114461, 0.058304695266102276, 0.0613733634380024, 0.0629470394235922, 0.0629470394235922, 0.061411745779114346, 0.05848737693248985, 0.054406862262781255, 0.04946078387525569, 0.0439651412224495, 0.03823055758473869, 0.0325366447529691, 0.02711387062747425, 0.02213377194079531, 0.03159487445666467, 0.024717891850367213, 0.014022300352363066 },
};
const pois_1000 = ChiCase{
    .edges = &[_]i64{ 0, 937, 947, 953, 958, 962, 966, 969, 972, 975, 978, 980, 982, 984, 986, 988, 990, 992, 994, 996, 998, 1000, 1002, 1004, 1006, 1008, 1010, 1012, 1014, 1016, 1018, 1020, 1022, 1025, 1028, 1031, 1034, 1037, 1041, 1045, 1050, 1057, 1068 },
    .probs = &[_]f64{ 0.021456668685511382, 0.022927459671663847, 0.021277868211136707, 0.023110718893061998, 0.02243857469980491, 0.026194489904263176, 0.022190684096041715, 0.024387768599001203, 0.026555153653142555, 0.0286492551788853, 0.020206363032358364, 0.021039322446476622, 0.021817499901064314, 0.022532607444536383, 0.023176867557737093, 0.023743154518082715, 0.02422512611702615, 0.024617342312505074, 0.024915367701826327, 0.02511585510956437, 0.02521660808609428, 0.025216620688103618, 0.025116093542508582, 0.02491642585710625, 0.02462018371127557, 0.024231045614164188, 0.02375372693299801, 0.02319388534920803, 0.022558009976502015, 0.021853297157811244, 0.02108751623624262, 0.020268868762183548, 0.02877362525973088, 0.0267205093088865, 0.02459741876192184, 0.02244605729102851, 0.020305203138488253, 0.02382616941551695, 0.02029257004987287, 0.020799688358189, 0.021718087000707202, 0.020754352267919746, 0.01715588949985008 },
};
const bin_20_03 = ChiCase{
    .edges = &[_]i64{ 0, 3, 4, 5, 6, 7, 8, 9, 10, 11 },
    .probs = &[_]f64{ 0.03548313229846868, 0.07160367220526231, 0.13042097437387065, 0.17886305056987975, 0.19163898275344257, 0.1642619852172365, 0.11439673970486113, 0.06536956554563493, 0.030817080900085038, 0.017144816431258435 },
};
const bin_58_05 = ChiCase{
    .edges = &[_]i64{ 0, 22, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 38 },
    .probs = &[_]f64{ 0.023970162035833485, 0.0500327383442695, 0.04452065700125676, 0.060548093521709194, 0.07684950331601552, 0.09108089281898135, 0.10083955990672935, 0.10431678611040968, 0.10083955990672935, 0.09108089281898135, 0.07684950331601552, 0.060548093521709194, 0.04452065700125676, 0.030528450515147493, 0.031101431943735096, 0.012373017921220399 },
};
const bin_62_05 = ChiCase{
    .edges = &[_]i64{ 0, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 41 },
    .probs = &[_]f64{ 0.027948613349855565, 0.02102860690989812, 0.03196348250304514, 0.04548649433125655, 0.06064865910834207, 0.07581082388542759, 0.08888165558981165, 0.09776982114879282, 0.10092368634714097, 0.09776982114879282, 0.08888165558981165, 0.07581082388542759, 0.06064865910834207, 0.04548649433125655, 0.03196348250304514, 0.02102860690989812, 0.020381572851132027, 0.0075670404987235405 },
};
const bin_1000_03 = ChiCase{
    .edges = &[_]i64{ 0, 271, 276, 279, 281, 283, 285, 287, 289, 290, 291, 292, 293, 294, 295, 296, 297, 298, 299, 300, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311, 312, 314, 316, 318, 320, 322, 325, 329, 338 },
    .probs = &[_]f64{ 0.02012650822366458, 0.02446607998924782, 0.02358965643670676, 0.020397277956330763, 0.0245908101344476, 0.029067525124630615, 0.03369103708483897, 0.03829373001162228, 0.020814826394777875, 0.02187094812810897, 0.02286947447858228, 0.023798127307213555, 0.02464515962970336, 0.025399603291837138, 0.026051505942910922, 0.026592150129950098, 0.027014247751060417, 0.027312103790501637, 0.027481744186715933, 0.027521003821268385, 0.027429571914885435, 0.027208993522003195, 0.026862627267833422, 0.026395560910263013, 0.02581448767242584, 0.025127547524280053, 0.024344138643811575, 0.023474705120818305, 0.02253050755007804, 0.021523383479867177, 0.020465504732808937, 0.03761555633288296, 0.03307765098459418, 0.02855378407414514, 0.024198130684813635, 0.020133344284927954, 0.023422257861465845, 0.02089508658974171, 0.020152652286122837, 0.00518098874811079 },
};
const bin_100000_0001 = ChiCase{
    .edges = &[_]i64{ 0, 81, 84, 86, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 114, 116, 118, 121 },
    .probs = &[_]f64{ 0.02259721232576407, 0.023643259195129024, 0.02441092818646131, 0.03298877370123797, 0.020050569691742497, 0.02253143614447455, 0.025037685648210396, 0.027516694420934126, 0.029912145002623357, 0.03216617244041993, 0.034221730134443316, 0.036025037361695315, 0.03752795876731076, 0.0386901663796726, 0.039480947190337595, 0.03988054302999066, 0.0398809422346256, 0.039486081420421384, 0.03871145702387364, 0.03758318642692137, 0.03613659404106187, 0.034414425838466246, 0.03246481452333074, 0.030339125873477226, 0.028089814822964267, 0.025768408613159457, 0.023423715577187292, 0.021100334108930897, 0.03550586962657918, 0.027330263150888663, 0.020318489066364655, 0.020151487158969337, 0.0226137308723307 },
};
const bin_500_08 = ChiCase{
    .edges = &[_]i64{ 0, 382, 385, 387, 389, 390, 391, 392, 393, 394, 395, 396, 397, 398, 399, 400, 401, 402, 403, 404, 405, 406, 407, 408, 409, 410, 411, 412, 414, 416, 419 },
    .probs = &[_]f64{ 0.020924448816816873, 0.02248752684864907, 0.023890578998403095, 0.03313718267747191, 0.020535398896613273, 0.023378761820759725, 0.026308581077069768, 0.029261585075516374, 0.032165406495224105, 0.034941101471969334, 0.03750639752940506, 0.03977951253118718, 0.04168331791681075, 0.043149565280718664, 0.04412286374569728, 0.04456409238315426, 0.04445295998319627, 0.04378948296852169, 0.042594236535137726, 0.04090733607830059, 0.038786214948314635, 0.03630236867083635, 0.033537323391239486, 0.030578147797894823, 0.027512856698350355, 0.02442604838585251, 0.021395078878118985, 0.03424349292218273, 0.02422321967554015, 0.021945386256971483, 0.017469525244075492 },
};
const bin_2000000_04 = ChiCase{
    .edges = &[_]i64{ 0, 798578, 798788, 798924, 799028, 799114, 799188, 799254, 799314, 799369, 799420, 799468, 799514, 799558, 799600, 799641, 799681, 799720, 799758, 799795, 799832, 799868, 799904, 799939, 799974, 800009, 800044, 800079, 800115, 800151, 800187, 800224, 800261, 800299, 800338, 800378, 800419, 800462, 800507, 800554, 800604, 800657, 800714, 800776, 800845, 800924, 801017, 801133, 801293, 801587 },
    .probs = &[_]f64{ 0.02001898671436226, 0.020023570711934075, 0.020066103522818127, 0.0200910319213755, 0.020146181305253974, 0.020099993389987306, 0.020185354725530257, 0.020241715115109835, 0.020147375719532734, 0.020032885104545373, 0.020018783263105477, 0.020212143510972082, 0.020236242136563488, 0.020098221584383597, 0.020311162859679145, 0.020426278696545636, 0.02044644402034164, 0.020375741783768896, 0.020219265419339813, 0.02054187967673481, 0.020244731893352776, 0.020446723429775254, 0.020021455262727837, 0.020111275980594583, 0.02015001948753703, 0.0201373904816343, 0.020073486251877954, 0.020526862886637208, 0.020351234184695092, 0.020122718696375008, 0.020389866264013613, 0.020041539601396093, 0.02016799518292779, 0.02020852235038106, 0.020158464223521876, 0.020014208505864897, 0.020234811504732098, 0.02029790215858541, 0.020194719808053405, 0.020313880983455778, 0.02018143867424057, 0.02013015355078374, 0.020040626055374607, 0.020060943986065633, 0.020160657063958268, 0.02010947899650639, 0.020097051198615525, 0.020012879163313433, 0.02004058647856749, 0.011019014512551266 },
};


fn cellIndex(edges: []const i64, k: i64) usize {
    var i: usize = edges.len;
    while (i > 0) {
        i -= 1;
        if (k >= edges[i]) return i;
    }
    return 0;
}

fn chiStatistic(counts: []const u64, probs: []const f64, n: u64) f64 {
    var s: f64 = 0;
    for (counts, probs) |c, pr| {
        const e = pr * @as(f64, @floatFromInt(n));
        const d = @as(f64, @floatFromInt(c)) - e;
        s += d * d / e;
    }
    return s;
}

fn chiBand(df: f64) f64 {
    return df + 6.0 * @sqrt(2.0 * df);
}

fn poissonChi(seed: u64, lam: f64, c: ChiCase) !void {
    var counts = [_]u64{0} ** 128;
    stz_random_seed(seed);
    const n: u64 = 200000;
    var i: u64 = 0;
    while (i < n) : (i += 1) {
        const k = stz_random_poisson(lam);
        try std.testing.expect(k >= 0);
        counts[cellIndex(c.edges, k)] += 1;
    }
    const stat = chiStatistic(counts[0..c.probs.len], c.probs, n);
    try std.testing.expect(stat < chiBand(@floatFromInt(c.probs.len - 1)));
}

fn binomialChi(seed: u64, trials: i64, p: f64, c: ChiCase) !void {
    var counts = [_]u64{0} ** 128;
    stz_random_seed(seed);
    const n: u64 = 200000;
    var i: u64 = 0;
    while (i < n) : (i += 1) {
        const k = stz_random_binomial(trials, p);
        try std.testing.expect(k >= 0 and k <= trials);
        counts[cellIndex(c.edges, k)] += 1;
    }
    const stat = chiStatistic(counts[0..c.probs.len], c.probs, n);
    try std.testing.expect(stat < chiBand(@floatFromInt(c.probs.len - 1)));
}

test "poisson: the exact mass function, by inversion and by PTRS, either side of lambda = 10" {
    try poissonChi(101, 3.5, pois_3_5);
    try poissonChi(102, 9.5, pois_9_5);
    try poissonChi(103, 10.5, pois_10_5);
    try poissonChi(104, 40.0, pois_40);
    try poissonChi(105, 1000.0, pois_1000);
}

test "binomial: the exact mass function, by inversion and by BTRS, either side of n*p = 30 and p = 1/2" {
    try binomialChi(201, 20, 0.3, bin_20_03);
    try binomialChi(202, 58, 0.5, bin_58_05);
    try binomialChi(203, 62, 0.5, bin_62_05);
    try binomialChi(204, 1000, 0.3, bin_1000_03);
    try binomialChi(205, 100000, 0.001, bin_100000_0001);
    try binomialChi(206, 500, 0.8, bin_500_08);
    try binomialChi(207, 2000000, 0.4, bin_2000000_04);
}

test "poisson and binomial: mean and variance over a million draws, inside bands six standard errors wide" {
    // Poisson(250): mean 250, variance 250; se(mean) = 0.0158, se(variance) = 0.354
    stz_random_seed(301);
    var sum: f64 = 0;
    var sumsq: f64 = 0;
    var i: u32 = 0;
    while (i < 1000000) : (i += 1) {
        const v: f64 = @floatFromInt(stz_random_poisson(250.0));
        sum += v;
        sumsq += v * v;
    }
    var mean = sum / 1000000.0;
    var variance = sumsq / 1000000.0 - mean * mean;
    try std.testing.expect(@abs(mean - 250.0) < 0.095);
    try std.testing.expect(@abs(variance - 250.0) < 2.2);
    // Binomial(10000, 0.2): mean 2000, variance 1600; se(mean) = 0.04, se(variance) = 2.26
    stz_random_seed(302);
    sum = 0;
    sumsq = 0;
    i = 0;
    while (i < 1000000) : (i += 1) {
        const v: f64 = @floatFromInt(stz_random_binomial(10000, 0.2));
        sum += v;
        sumsq += v * v;
    }
    mean = sum / 1000000.0;
    variance = sumsq / 1000000.0 - mean * mean;
    try std.testing.expect(@abs(mean - 2000.0) < 0.25);
    try std.testing.expect(@abs(variance - 1600.0) < 14.0);
}

test "discrete draws: the edges of the domain" {
    stz_random_seed(7);
    // an argument with no draw answers -1, which no draw can be
    try std.testing.expectEqual(@as(i64, -1), stz_random_poisson(-0.5));
    try std.testing.expectEqual(@as(i64, -1), stz_random_poisson(std.math.nan(f64)));
    try std.testing.expectEqual(@as(i64, -1), stz_random_poisson(std.math.inf(f64)));
    try std.testing.expectEqual(@as(i64, -1), stz_random_poisson(2e15));
    try std.testing.expectEqual(@as(i64, -1), stz_random_binomial(-1, 0.5));
    try std.testing.expectEqual(@as(i64, -1), stz_random_binomial(10, -0.1));
    try std.testing.expectEqual(@as(i64, -1), stz_random_binomial(10, 1.1));
    try std.testing.expectEqual(@as(i64, -1), stz_random_binomial(10, std.math.nan(f64)));
    try std.testing.expectEqual(@as(i64, -1), stz_random_binomial((1 << 53) + 1, 0.5));
    // the degenerate cases are exact and draw nothing wrong
    try std.testing.expectEqual(@as(i64, 0), stz_random_poisson(0));
    try std.testing.expectEqual(@as(i64, 0), stz_random_binomial(0, 0.5));
    try std.testing.expectEqual(@as(i64, 0), stz_random_binomial(100, 0));
    try std.testing.expectEqual(@as(i64, 100), stz_random_binomial(100, 1));
    // a single trial is a coin; a huge n with a tiny p is a rare count, drawn exactly and cheaply
    var heads: u32 = 0;
    var j: u32 = 0;
    while (j < 20000) : (j += 1) heads += @intCast(stz_random_binomial(1, 0.25));
    try std.testing.expect(heads > 4700 and heads < 5300); // 5000, se 61
    var total: f64 = 0;
    j = 0;
    while (j < 20000) : (j += 1) total += @floatFromInt(stz_random_binomial(1000000000, 1e-9));
    try std.testing.expect(total / 20000.0 > 0.95 and total / 20000.0 < 1.05); // mean 1, se 0.007
    // a lambda of a trillion stays finite and within ten standard deviations of itself
    const big = stz_random_poisson(1e12);
    try std.testing.expect(big > 1000000000000 - 10000000 and big < 1000000000000 + 10000000);
    // a lambda of nothing at all draws zero
    j = 0;
    while (j < 100) : (j += 1) try std.testing.expectEqual(@as(i64, 0), stz_random_poisson(1e-300));
}

test "discrete draws: the same seed gives the same sequence, and bulk IS the scalar sequence" {
    var bulk: [12]i64 = undefined;
    stz_random_seed(55);
    try std.testing.expectEqual(@as(usize, 12), stz_random_n_poisson(12, 47.5, &bulk));
    stz_random_seed(55);
    for (bulk) |b| try std.testing.expectEqual(stz_random_poisson(47.5), b);
    stz_random_seed(56);
    try std.testing.expectEqual(@as(usize, 12), stz_random_n_binomial(12, 4000, 0.37, &bulk));
    stz_random_seed(56);
    for (bulk) |b| try std.testing.expectEqual(stz_random_binomial(4000, 0.37), b);
    // an argument with no draw fills nothing and answers zero draws
    try std.testing.expectEqual(@as(usize, 0), stz_random_n_poisson(12, -1.0, &bulk));
    try std.testing.expectEqual(@as(usize, 0), stz_random_n_binomial(12, 10, 2.0, &bulk));
}

test "stirling tail: ln(k!) minus Stirling's formula, against exact factorials at sixty digits" {
    // the oracle is Python's decimal module on the integer factorial: no lgamma, no series, nothing shared with the engine
    const ks = [_]f64{ 0.0, 1.0, 2.0, 5.0, 9.0, 10.0, 11.0, 20.0, 30.0, 100.0, 1000.0 };
    const want = [_]f64{ 0.08106146679532726, 0.0413406959554093, 0.02767792568499834, 0.013876128823070748, 0.00833056343336287, 0.007573675487951841, 0.00694284010720953, 0.00396795421864086, 0.002688078828531143, 0.0008250798122425884, 8.325008048062296e-05 };
    for (ks, want) |k, w| {
        // the series stops at the z^-7 term: its truncation error is under 3e-11 at k = 10 and falls from there
        try std.testing.expect(@abs(stirlingTail(k) - w) < 1e-10);
    }
}
