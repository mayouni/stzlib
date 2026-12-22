// Perceptual colour, engine-side (C1 of SOFTANZA_COLOR_SYSTEM.md).
//
// WHY THIS EXISTS. The shade algebra was arithmetic in sRGB, and equal RGB
// steps are not equal PERCEIVED steps. Measured on the shipped palette:
//
//     blue   --=227  -=173  base=29  +=91  ++=11
//
// The base is DARKER than both its neighbours -- the ramp zigzags -- and
// yellow's four steps were 6, 18, 180, 34. That is why the `light` theme
// rendered :Success as near-black olive.
//
// Oklab is perceptually uniform: equal steps in L look equal ACROSS HUES,
// so a yellow and a blue at the same L read as the same brightness. Walking
// L while holding H makes a ramp that is monotonic and even BY
// CONSTRUCTION -- a zigzag is not representable.
//
// Engine-side because plots, gradients and scenes will call it in bulk, and
// because Ring must never be the tier doing per-colour arithmetic.
//
// Reference: Björn Ottosson's Oklab. The matrices are his.

const std = @import("std");

pub const Rgb = struct { r: f64, g: f64, b: f64 }; // 0..1, sRGB encoded
pub const Lab = struct { l: f64, a: f64, b: f64 };
pub const Lch = struct { l: f64, c: f64, h: f64 }; // h in degrees

// sRGB transfer function and its inverse. NOT a gamma of 2.2 -- the real
// piecewise curve, because the linear segment near black is exactly where
// dark UI colours live.
pub fn srgbToLinear(v: f64) f64 {
    if (v <= 0.04045) return v / 12.92;
    return std.math.pow(f64, (v + 0.055) / 1.055, 2.4);
}

pub fn linearToSrgb(v: f64) f64 {
    if (v <= 0.0031308) return v * 12.92;
    return 1.055 * std.math.pow(f64, v, 1.0 / 2.4) - 0.055;
}

pub fn rgbToOklab(c: Rgb) Lab {
    return linearToOklab(srgbToLinear(c.r), srgbToLinear(c.g), srgbToLinear(c.b));
}

/// rgbToOklab after its transfer function: LINEAR channels in, Oklab out. A
/// picture has 256 channel values and millions of pixels, so image_color.zig
/// reads srgbToLinear once per value and calls this once per pixel; the
/// answer is rgbToOklab's own, to the bit.
pub fn linearToOklab(r: f64, g: f64, b: f64) Lab {
    const l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    const m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    const s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;

    const l_ = std.math.cbrt(l);
    const m_ = std.math.cbrt(m);
    const s_ = std.math.cbrt(s);

    return .{
        .l = 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        .a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        .b = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
    };
}

pub fn oklabToRgb(c: Lab) Rgb {
    const l_ = c.l + 0.3963377774 * c.a + 0.2158037573 * c.b;
    const m_ = c.l - 0.1055613458 * c.a - 0.0638541728 * c.b;
    const s_ = c.l - 0.0894841775 * c.a - 1.2914855480 * c.b;

    const l = l_ * l_ * l_;
    const m = m_ * m_ * m_;
    const s = s_ * s_ * s_;

    return .{
        .r = linearToSrgb(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
        .g = linearToSrgb(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
        .b = linearToSrgb(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s),
    };
}

pub fn labToLch(c: Lab) Lch {
    const h = std.math.atan2(c.b, c.a) * 180.0 / std.math.pi;
    return .{
        .l = c.l,
        .c = @sqrt(c.a * c.a + c.b * c.b),
        .h = if (h < 0) h + 360.0 else h,
    };
}

pub fn lchToLab(c: Lch) Lab {
    const rad = c.h * std.math.pi / 180.0;
    return .{ .l = c.l, .a = c.c * @cos(rad), .b = c.c * @sin(rad) };
}

fn inGamut(c: Rgb) bool {
    const e = 0.0005; // the round trip is not bit-exact; this is float slack
    return c.r >= -e and c.r <= 1 + e and
        c.g >= -e and c.g <= 1 + e and
        c.b >= -e and c.b <= 1 + e;
}

/// Hold L and H, reduce C until the colour fits in sRGB. Binary search --
/// clipping the RGB channels instead would shift the HUE, which is the one
/// property the ramp exists to preserve.
pub fn gamutClamp(target: Lch) Rgb {
    var direct = oklabToRgb(lchToLab(target));
    if (inGamut(direct)) return .{
        .r = @min(1, @max(0, direct.r)),
        .g = @min(1, @max(0, direct.g)),
        .b = @min(1, @max(0, direct.b)),
    };

    var lo: f64 = 0;
    var hi: f64 = target.c;
    var i: usize = 0;
    while (i < 24) : (i += 1) {
        const mid = (lo + hi) / 2;
        const t = oklabToRgb(lchToLab(.{ .l = target.l, .c = mid, .h = target.h }));
        if (inGamut(t)) lo = mid else hi = mid;
    }
    direct = oklabToRgb(lchToLab(.{ .l = target.l, .c = lo, .h = target.h }));
    return .{
        .r = @min(1, @max(0, direct.r)),
        .g = @min(1, @max(0, direct.g)),
        .b = @min(1, @max(0, direct.b)),
    };
}

/// One rung of a ramp: the seed's HUE, at a chosen perceptual lightness.
///
/// Chroma is scaled down toward the ends, because a fully saturated colour
/// at L=0.95 is not a pale tint, it is a neon smear. The curve peaks in the
/// middle where a solid fill lives.
pub fn rampStep(seed: Rgb, l_target: f64) Rgb {
    const base = labToLch(rgbToOklab(seed));
    const d = @abs(l_target - 0.62);
    const falloff = @max(0.15, 1.0 - (d * d) * 2.2);
    return gamutClamp(.{ .l = l_target, .c = base.c * falloff, .h = base.h });
}

/// MUTED: the same colour, temporarily not live.
///
/// Hold the HUE, keep a fraction of the chroma, and put the result at a
/// stated lightness. Hue is held for the reason the whole ramp holds it: a
/// waiting danger and a waiting success are different facts, and a picture
/// that renders both as one grey asserts they are the same. Chroma is kept
/// rather than removed for the same reason -- what is left is enough to
/// tell a dusty red from a dusty green, and not enough to compete with a
/// live status beside it.
///
/// Not rampStep. That rescales chroma by a falloff curve built for a
/// four-rung ramp, which would fight the fraction asked for here; this
/// takes the fraction it was given and says so. The POLICY -- how much
/// chroma survives, and how far the lightness travels -- is the face's,
/// beside the role-step lightnesses it belongs with. This is the
/// mechanism only.
pub fn muted(seed: Rgb, keep_c: f64, l_target: f64) Rgb {
    const base = labToLch(rgbToOklab(seed));
    return gamutClamp(.{
        .l = l_target,
        .c = base.c * @max(0, keep_c),
        .h = base.h,
    });
}

// ------------------------------------------------------------------ C ABI

fn u8f(v: f64) u8 {
    return @intFromFloat(@min(255.0, @max(0.0, @round(v * 255.0))));
}

/// 0xRRGGBB in, 0xRRGGBB out, at perceptual lightness l_target (0..1).
pub fn stz_color_ramp_step(rgb: u32, l_target: f64) callconv(.c) u32 {
    const seed = Rgb{
        .r = @as(f64, @floatFromInt((rgb >> 16) & 0xFF)) / 255.0,
        .g = @as(f64, @floatFromInt((rgb >> 8) & 0xFF)) / 255.0,
        .b = @as(f64, @floatFromInt(rgb & 0xFF)) / 255.0,
    };
    const out = rampStep(seed, l_target);
    return (@as(u32, u8f(out.r)) << 16) | (@as(u32, u8f(out.g)) << 8) | u8f(out.b);
}

/// 0xRRGGBB in, 0xRRGGBB out: the seed's hue, keep_c of its chroma, at
/// perceptual lightness l_target.
pub fn stz_color_mute(rgb: u32, keep_c: f64, l_target: f64) callconv(.c) u32 {
    const seed = Rgb{
        .r = @as(f64, @floatFromInt((rgb >> 16) & 0xFF)) / 255.0,
        .g = @as(f64, @floatFromInt((rgb >> 8) & 0xFF)) / 255.0,
        .b = @as(f64, @floatFromInt(rgb & 0xFF)) / 255.0,
    };
    const out = muted(seed, keep_c, l_target);
    return (@as(u32, u8f(out.r)) << 16) | (@as(u32, u8f(out.g)) << 8) | u8f(out.b);
}

/// Oklab L of a colour, 0..1. The honest "how light is this", usable across
/// hues -- unlike the BT.709 figure, which calls a saturated yellow much
/// lighter than a saturated blue of the same perceived weight.
pub fn stz_color_lightness(rgb: u32) callconv(.c) f64 {
    const c = Rgb{
        .r = @as(f64, @floatFromInt((rgb >> 16) & 0xFF)) / 255.0,
        .g = @as(f64, @floatFromInt((rgb >> 8) & 0xFF)) / 255.0,
        .b = @as(f64, @floatFromInt(rgb & 0xFF)) / 255.0,
    };
    return rgbToOklab(c).l;
}

/// OKLCH hue in degrees. Exposed because judging a perceptual ramp with an
/// HSL hue is the wrong instrument: HSL hue is meaningless as chroma tends
/// to zero, and it disagrees with perception at high chroma. A ramp built
/// in OKLCH has to be judged in OKLCH.
pub fn stz_color_hue(rgb: u32) callconv(.c) f64 {
    const c = Rgb{
        .r = @as(f64, @floatFromInt((rgb >> 16) & 0xFF)) / 255.0,
        .g = @as(f64, @floatFromInt((rgb >> 8) & 0xFF)) / 255.0,
        .b = @as(f64, @floatFromInt(rgb & 0xFF)) / 255.0,
    };
    return labToLch(rgbToOklab(c)).h;
}

/// OKLCH chroma. A hue comparison is only meaningful where there is chroma
/// to have a hue, so a guard needs this to know when to stop asking.
pub fn stz_color_chroma(rgb: u32) callconv(.c) f64 {
    const c = Rgb{
        .r = @as(f64, @floatFromInt((rgb >> 16) & 0xFF)) / 255.0,
        .g = @as(f64, @floatFromInt((rgb >> 8) & 0xFF)) / 255.0,
        .b = @as(f64, @floatFromInt(rgb & 0xFF)) / 255.0,
    };
    return labToLch(rgbToOklab(c)).c;
}

// ------------------------------------------------------- distance
//
// HOW FAR APART TWO COLOURS ARE, written once. HARNESS-REQS-01 / REQ-04
// (HARNESS-COLOURDIST-ONCE-01, decided 2026-12-17): the harness desk names a
// wire's colour by the nearest name, the image plane asks the same question per
// pixel, and one definition keeps both answers the same.
//
// DEFINITION. The Euclidean distance between the two colours' Oklab points,
//
//     d = sqrt( (L1-L2)^2 + (a1-a2)^2 + (b1-b2)^2 )
//
// which is dE_OK, the colour difference Ottosson's Oklab is built for.
// UNIT. Oklab units, with L running 0 (black) to 1 (white): black to white is
// 1.0, and a difference of about 0.02 is the figure usually quoted as just
// noticeable. It is NOT CIE76, CIEDE2000 or a percentage; a threshold taken
// from one of those does not carry over.
// INPUT. Colours are sRGB-encoded, as everywhere in this file (Rgb 0..1, or
// packed 0xRRGGBB). Nothing is clamped or allocated; the result is symmetric,
// is 0 for equal colours, and obeys the triangle inequality.

/// Oklab distance between two colours already in Oklab. Unit: Oklab units.
pub fn labDistance(a: Lab, b: Lab) f64 {
    const dl = a.l - b.l;
    const da = a.a - b.a;
    const db = a.b - b.b;
    return @sqrt(dl * dl + da * da + db * db);
}

/// Oklab distance between two sRGB colours (0..1 channels). Unit: Oklab units.
pub fn colorDistance(a: Rgb, b: Rgb) f64 {
    return labDistance(rgbToOklab(a), rgbToOklab(b));
}

/// Oklab distance between two packed 0xRRGGBB colours: the form a per-pixel
/// pass calls. Unit: Oklab units. No allocation.
pub fn colorDistanceRgb24(a: u32, b: u32) f64 {
    return colorDistance(unpack(a), unpack(b));
}

/// The 0xRRGGBB colour nearest an Oklab point: its hue and lightness held, its
/// chroma reduced where sRGB cannot show it, each channel rounded. What a
/// region's mean colour is written as (image_color.zig).
pub fn oklabToRgb24(c: Lab) u32 {
    const o = gamutClamp(labToLch(c));
    return (@as(u32, u8f(o.r)) << 16) | (@as(u32, u8f(o.g)) << 8) | u8f(o.b);
}

/// The same distance across the C ABI, for the bridges. Unit: Oklab units.
pub fn stz_color_distance(a: u32, b: u32) callconv(.c) f64 {
    return colorDistanceRgb24(a, b);
}

// ------------------------------------------------------- nearest name
//
// WHICH NAMED COLOUR IS THIS. HARNESS-REQS-01 / REQ-04 item 4: a wire seen by
// a camera is "blue" only if blue is the nearest colour of the factory's own
// table AND near enough AND no other name is about as near. Three answers,
// never a forced one:
//
//   NAME       the nearest entry is within `tolerance`, and no other entry
//              within `tolerance` is less than `margin` farther away
//   AMBIGUOUS  two entries are within `tolerance` and the second is at most
//              `margin` farther than the first (an exact tie is always
//              ambiguous, even with margin 0)
//   NONE       no entry is within `tolerance`
//
// The table and both thresholds are the CALLER'S: the engine ships no colour
// names and no default tolerance, because whether a factory's blue reads as
// blue under its lamp is the factory's question, answered on its bench (the
// harness desk's Q2), not this file's. Distances are colorDistanceRgb24's
// Oklab units. No allocation.

pub const NearestAnswer = enum(u8) { none = 0, name = 1, ambiguous = 2 };

pub const Nearest = struct {
    answer: NearestAnswer,
    /// index of the nearest entry; meaningful unless the table is empty
    first: usize,
    /// index of the runner-up; meaningful when the table has two entries or more
    second: usize,
    /// distance to the nearest entry (+inf for an empty table)
    d1: f64,
    /// distance to the runner-up (+inf when there is none)
    d2: f64,
};

pub fn nearestColour(c: u32, table: []const u32, tolerance: f64, margin: f64) Nearest {
    const inf = std.math.inf(f64);
    var out = Nearest{ .answer = .none, .first = 0, .second = 0, .d1 = inf, .d2 = inf };
    if (table.len == 0) return out;
    const lc = rgbToOklab(unpack(c));
    for (table, 0..) |entry, i| {
        const d = labDistance(lc, rgbToOklab(unpack(entry)));
        if (d < out.d1) {
            out.d2 = out.d1;
            out.second = out.first;
            out.d1 = d;
            out.first = i;
        } else if (d < out.d2) {
            out.d2 = d;
            out.second = i;
        }
    }
    if (table.len == 1) out.second = 0;
    if (!(out.d1 <= tolerance)) {
        out.answer = .none;
    } else if (table.len > 1 and out.d2 <= tolerance and out.d2 - out.d1 <= margin) {
        out.answer = .ambiguous;
    } else {
        out.answer = .name;
    }
    return out;
}

// ------------------------------------------------------- contrast (C3)
//
// TWO METRICS, because they answer different questions and the plan's risk
// section says to name which one is being quoted.
//
// WCAG 2 contrast ratio: the legal/standard one. 1.0 (identical) to 21.0
// (black on white). Its anchor is exact and checkable -- pure white on pure
// black is 21.0 -- which is why it is implemented first and trusted.
//
// APCA Lc: the modern successor, which models POLARITY (dark text on light
// behaves differently from light on dark) and is far better on the
// mid-tones where WCAG 2 is known to be wrong. Reported alongside, never
// instead of, and checked against its own published anchor before use.

fn relLum(c: Rgb) f64 {
    return 0.2126 * srgbToLinear(c.r) +
        0.7152 * srgbToLinear(c.g) +
        0.0722 * srgbToLinear(c.b);
}

fn unpack(rgb: u32) Rgb {
    return .{
        .r = @as(f64, @floatFromInt((rgb >> 16) & 0xFF)) / 255.0,
        .g = @as(f64, @floatFromInt((rgb >> 8) & 0xFF)) / 255.0,
        .b = @as(f64, @floatFromInt(rgb & 0xFF)) / 255.0,
    };
}

/// 0xRRGGBB a, 0xRRGGBB b, t in 0..1: the colour t of the way from a to b
/// in OKLAB -- perceptually straight, so a ramp between two colours is even
/// in lightness by construction. The endpoint is gamut-clamped through the
/// same path as a ramp step. This is the mix a two-colour ramp on a picture
/// must use: interpolated in sRGB the lightness zigzags, which is the
/// defect the colour plan measured and the math plane's DN7j ramp shipped
/// with anyway.
pub fn stz_color_mix_oklab(a: u32, b: u32, t: f64) callconv(.c) u32 {
    const tt = @min(1.0, @max(0.0, t));
    const la = rgbToOklab(unpack(a));
    const lb = rgbToOklab(unpack(b));
    const m = Lab{
        .l = la.l + (lb.l - la.l) * tt,
        .a = la.a + (lb.a - la.a) * tt,
        .b = la.b + (lb.b - la.b) * tt,
    };
    const out = gamutClamp(labToLch(m));
    return (@as(u32, u8f(out.r)) << 16) | (@as(u32, u8f(out.g)) << 8) | u8f(out.b);
}

/// WCAG 2.x contrast ratio, 1.0 .. 21.0.
pub fn stz_color_contrast_wcag(a: u32, b: u32) callconv(.c) f64 {
    const la = relLum(unpack(a));
    const lb = relLum(unpack(b));
    const hi = @max(la, lb);
    const lo = @min(la, lb);
    return (hi + 0.05) / (lo + 0.05);
}

/// APCA Lc (0.98G-4g constants), text on background. Sign carries polarity:
/// positive = dark text on a light background, negative = the reverse.
/// A guard should compare @abs(Lc) against a threshold.
pub fn stz_color_contrast_apca(text: u32, bg: u32) callconv(.c) f64 {
    const trc = 2.4;
    const t = unpack(text);
    const b = unpack(bg);

    var ytxt = 0.2126729 * std.math.pow(f64, t.r, trc) +
        0.7151522 * std.math.pow(f64, t.g, trc) +
        0.0721750 * std.math.pow(f64, t.b, trc);
    var ybg = 0.2126729 * std.math.pow(f64, b.r, trc) +
        0.7151522 * std.math.pow(f64, b.g, trc) +
        0.0721750 * std.math.pow(f64, b.b, trc);

    // soft clamp near black: below the threshold, dark values are lifted
    const blk_thrs = 0.022;
    const blk_clmp = 1.414;
    if (ytxt < blk_thrs) ytxt += std.math.pow(f64, blk_thrs - ytxt, blk_clmp);
    if (ybg < blk_thrs) ybg += std.math.pow(f64, blk_thrs - ybg, blk_clmp);

    if (@abs(ybg - ytxt) < 0.0005) return 0.0;

    var out: f64 = 0;
    if (ybg > ytxt) { // dark text on light background
        const s = (std.math.pow(f64, ybg, 0.56) - std.math.pow(f64, ytxt, 0.57)) * 1.14;
        out = if (s < 0.1) 0.0 else s - 0.027;
    } else { // light text on dark background
        const s = (std.math.pow(f64, ybg, 0.65) - std.math.pow(f64, ytxt, 0.62)) * 1.14;
        out = if (s > -0.1) 0.0 else s + 0.027;
    }
    return out * 100.0;
}

test "WCAG anchors are exact" {
    // the two values every implementation must reproduce
    const w: u32 = 0xFFFFFF;
    const k: u32 = 0x000000;
    try std.testing.expect(@abs(stz_color_contrast_wcag(w, k) - 21.0) < 0.01);
    try std.testing.expect(@abs(stz_color_contrast_wcag(w, w) - 1.0) < 0.001);
}

test "APCA polarity" {
    // black text on white is POSITIVE; white text on black is NEGATIVE
    try std.testing.expect(stz_color_contrast_apca(0x000000, 0xFFFFFF) > 100);
    try std.testing.expect(stz_color_contrast_apca(0xFFFFFF, 0x000000) < -100);
}

test "oklab round trip" {
    const cases = [_]Rgb{
        .{ .r = 1, .g = 0, .b = 0 },
        .{ .r = 0, .g = 0, .b = 1 },
        .{ .r = 0.2, .g = 0.6, .b = 0.4 },
        .{ .r = 1, .g = 1, .b = 1 },
        .{ .r = 0, .g = 0, .b = 0 },
    };
    for (cases) |c| {
        const back = oklabToRgb(rgbToOklab(c));
        try std.testing.expect(@abs(back.r - c.r) < 0.002);
        try std.testing.expect(@abs(back.g - c.g) < 0.002);
        try std.testing.expect(@abs(back.b - c.b) < 0.002);
    }
}

test "a ramp is monotonic in L" {
    const seed = Rgb{ .r = 0, .g = 0, .b = 1 };
    var prev: f64 = 2;
    for ([_]f64{ 0.92, 0.78, 0.62, 0.46, 0.30 }) |lt| {
        const step = rampStep(seed, lt);
        const got = rgbToOklab(step).l;
        try std.testing.expect(got < prev);
        prev = got;
    }
}

test "colour distance: anchors" {
    // equal colours are 0 apart; black to white is 1.0 Oklab units (L runs 0..1)
    try std.testing.expectEqual(@as(f64, 0.0), colorDistanceRgb24(0x336699, 0x336699));
    try std.testing.expect(@abs(colorDistanceRgb24(0x000000, 0xFFFFFF) - 1.0) < 0.001);
    // pure sRGB red to pure sRGB green, from Ottosson's published Oklab values
    // (0.6280, 0.2249, 0.1258) and (0.8664, -0.2339, 0.1795): 0.5207
    try std.testing.expect(@abs(colorDistanceRgb24(0xFF0000, 0x00FF00) - 0.5207) < 0.002);
}

test "colour distance: symmetric, and the triangle inequality holds" {
    const cs = [_]u32{ 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0x808080, 0x123456, 0xFFFFFF, 0x000000 };
    for (cs) |a| {
        for (cs) |b| {
            try std.testing.expectEqual(colorDistanceRgb24(a, b), colorDistanceRgb24(b, a));
            for (cs) |c| {
                try std.testing.expect(colorDistanceRgb24(a, c) <= colorDistanceRgb24(a, b) + colorDistanceRgb24(b, c) + 1e-12);
            }
        }
    }
}

test "colour distance: the three layers agree" {
    const a: u32 = 0xC0392B;
    const b: u32 = 0x2980B9;
    const d1 = colorDistanceRgb24(a, b);
    const d2 = colorDistance(unpack(a), unpack(b));
    const d3 = labDistance(rgbToOklab(unpack(a)), rgbToOklab(unpack(b)));
    try std.testing.expectEqual(d1, d2);
    try std.testing.expectEqual(d2, d3);
}

test "nearest colour: name, ambiguous, none" {
    // a table the caller owns: red, blue, white
    const t = [_]u32{ 0xFF0000, 0x0000FF, 0xFFFFFF };
    // a slightly dark red is red
    const r = nearestColour(0xE00010, &t, 0.10, 0.02);
    try std.testing.expectEqual(NearestAnswer.name, r.answer);
    try std.testing.expectEqual(@as(usize, 0), r.first);
    // a green is far from all three
    const g = nearestColour(0x00FF00, &t, 0.10, 0.02);
    try std.testing.expectEqual(NearestAnswer.none, g.answer);
    // the same green with a tolerance wide enough is named, never forced below it
    try std.testing.expectEqual(NearestAnswer.name, nearestColour(0x00FF00, &t, 0.60, 0.02).answer);
    // an exact tie is ambiguous even with margin 0: the table holds the same colour twice
    const twin = [_]u32{ 0x0000FF, 0x0000FF };
    const a = nearestColour(0x0000FF, &twin, 0.10, 0.0);
    try std.testing.expectEqual(NearestAnswer.ambiguous, a.answer);
    try std.testing.expect(a.first != a.second);
}

test "nearest colour: the margin decides between two near names" {
    // two near blues; the colour asked is the first of them exactly
    const t = [_]u32{ 0x1F3FBF, 0x2A4FCF };
    const gap = colorDistanceRgb24(0x1F3FBF, 0x2A4FCF);
    try std.testing.expect(gap > 0.01 and gap < 0.10);
    // a margin below the gap names it
    const r = nearestColour(0x1F3FBF, &t, 0.20, gap * 0.5);
    try std.testing.expectEqual(NearestAnswer.name, r.answer);
    try std.testing.expectEqual(@as(usize, 0), r.first);
    try std.testing.expectEqual(@as(usize, 1), r.second);
    // a margin above the gap makes it ambiguous between the two
    try std.testing.expectEqual(NearestAnswer.ambiguous, nearestColour(0x1F3FBF, &t, 0.20, gap * 1.5).answer);
    // a runner-up outside the tolerance never makes it ambiguous
    const far = [_]u32{ 0x0000FF, 0xFFFF00 };
    try std.testing.expectEqual(NearestAnswer.name, nearestColour(0x0000F0, &far, 0.10, 5.0).answer);
}

test "nearest colour: empty and single tables" {
    const empty = [_]u32{};
    try std.testing.expectEqual(NearestAnswer.none, nearestColour(0x123456, &empty, 1.0, 0.1).answer);
    const one = [_]u32{0x123456};
    const r = nearestColour(0x123456, &one, 0.01, 0.5);
    try std.testing.expectEqual(NearestAnswer.name, r.answer);
    try std.testing.expectEqual(@as(f64, 0.0), r.d1);
    try std.testing.expect(std.math.isInf(r.d2));
}
