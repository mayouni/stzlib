//! Perceptual colour, engine-side: engine/src/color.zig at stzlib 9f08c4dec (C1 and C3 of SOFTANZA_COLOR_SYSTEM.md),
//! part B of GPU-SPLIT-01.
//!
//! Oklab is perceptually uniform: walking its lightness L while holding the hue makes a ramp that is monotonic and even
//! by construction. The matrices are Bjorn Ottosson's. Two contrast measures sit beside it: the WCAG 2 ratio (1 to 21)
//! and APCA Lc (the 0.98G-4g constants; its sign carries polarity).
//!
//! Every function keeps the Zig's arithmetic and its order. Colours cross as 0xRRGGBB integers; a channel is its byte
//! divided by 255. The powers, roots and angles are the standard library's, where the Zig calls its own std.math: the
//! two may differ in the last bit of a double, which no colour byte shows.
use stz_zmath::ZigMath;

/// sRGB encoded, each channel 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

/// h in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

/// The sRGB transfer function's inverse: the real piecewise curve, not a gamma of 2.2.
pub fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        return v / 12.92;
    }
    ((v + 0.055) / 1.055).zpow(2.4)
}

pub fn linear_to_srgb(v: f64) -> f64 {
    if v <= 0.0031308 {
        return v * 12.92;
    }
    1.055 * v.zpow(1.0 / 2.4) - 0.055
}

pub fn rgb_to_oklab(c: Rgb) -> Lab {
    linear_to_oklab(srgb_to_linear(c.r), srgb_to_linear(c.g), srgb_to_linear(c.b))
}

/// rgb_to_oklab after its transfer function: linear channels in, Oklab out (color.zig linearToOklab). The image crate
/// reads srgb_to_linear once per channel value and calls this once per pixel.
pub fn linear_to_oklab(r: f64, g: f64, b: f64) -> Lab {
    let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;

    let l_ = l.zcbrt();
    let m_ = m.zcbrt();
    let s_ = s.zcbrt();

    Lab {
        l: 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        a: 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        b: 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
    }
}

pub fn oklab_to_rgb(c: Lab) -> Rgb {
    let l_ = c.l + 0.3963377774 * c.a + 0.2158037573 * c.b;
    let m_ = c.l - 0.1055613458 * c.a - 0.0638541728 * c.b;
    let s_ = c.l - 0.0894841775 * c.a - 1.2914855480 * c.b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    Rgb {
        r: linear_to_srgb(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
        g: linear_to_srgb(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
        b: linear_to_srgb(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s),
    }
}

pub fn lab_to_lch(c: Lab) -> Lch {
    let h = c.b.zatan2(c.a) * 180.0 / std::f64::consts::PI;
    Lch { l: c.l, c: (c.a * c.a + c.b * c.b).sqrt(), h: if h < 0.0 { h + 360.0 } else { h } }
}

pub fn lch_to_lab(c: Lch) -> Lab {
    let rad = c.h * std::f64::consts::PI / 180.0;
    Lab { l: c.l, a: c.c * rad.zcos(), b: c.c * rad.zsin() }
}

fn in_gamut(c: Rgb) -> bool {
    let e = 0.0005; // the round trip is not bit-exact; this is float slack
    c.r >= -e && c.r <= 1.0 + e && c.g >= -e && c.g <= 1.0 + e && c.b >= -e && c.b <= 1.0 + e
}

/// Zig's `@min(1, @max(0, x))`: a NaN becomes 0 (each builtin returns the operand that is a number).
fn clamp01(x: f64) -> f64 {
    x.max(0.0).min(1.0)
}

/// Hold L and H, reduce C until the colour fits in sRGB (24 halvings): clipping the channels instead would shift the
/// hue, which is the one property a ramp exists to preserve.
pub fn gamut_clamp(target: Lch) -> Rgb {
    let mut direct = oklab_to_rgb(lch_to_lab(target));
    if in_gamut(direct) {
        return Rgb { r: clamp01(direct.r), g: clamp01(direct.g), b: clamp01(direct.b) };
    }

    let mut lo: f64 = 0.0;
    let mut hi: f64 = target.c;
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        let t = oklab_to_rgb(lch_to_lab(Lch { l: target.l, c: mid, h: target.h }));
        if in_gamut(t) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    direct = oklab_to_rgb(lch_to_lab(Lch { l: target.l, c: lo, h: target.h }));
    Rgb { r: clamp01(direct.r), g: clamp01(direct.g), b: clamp01(direct.b) }
}

/// One rung of a ramp: the seed's hue at a chosen perceptual lightness, its chroma scaled down toward the ends.
pub fn ramp_step(seed: Rgb, l_target: f64) -> Rgb {
    let base = lab_to_lch(rgb_to_oklab(seed));
    let d = (l_target - 0.62).abs();
    let falloff = (1.0 - (d * d) * 2.2).max(0.15);
    gamut_clamp(Lch { l: l_target, c: base.c * falloff, h: base.h })
}

/// MUTED: the seed's hue, keep_c of its chroma, at a stated lightness.
pub fn muted(seed: Rgb, keep_c: f64, l_target: f64) -> Rgb {
    let base = lab_to_lch(rgb_to_oklab(seed));
    gamut_clamp(Lch { l: l_target, c: base.c * keep_c.max(0.0), h: base.h })
}

// ------------------------------------------------------------------ the C ABI's functions

/// Zig's `@intFromFloat(@min(255.0, @max(0.0, @round(v * 255.0))))`: a whole number in 0..=255 by construction (a NaN
/// becomes 0).
fn u8f(v: f64) -> u32 {
    let x = (v * 255.0).round().max(0.0).min(255.0);
    stz_gpunum::cut_u32(x, "a channel").unwrap_or(0)
}

fn pack(c: Rgb) -> u32 {
    (u8f(c.r) << 16) | (u8f(c.g) << 8) | u8f(c.b)
}

fn unpack(rgb: u32) -> Rgb {
    Rgb {
        r: f64::from((rgb >> 16) & 0xFF) / 255.0,
        g: f64::from((rgb >> 8) & 0xFF) / 255.0,
        b: f64::from(rgb & 0xFF) / 255.0,
    }
}

/// stzenginecolorrampstep: 0xRRGGBB in, 0xRRGGBB out, at perceptual lightness l_target (0..1).
pub fn stz_color_ramp_step(rgb: u32, l_target: f64) -> u32 {
    pack(ramp_step(unpack(rgb), l_target))
}

/// stzenginecolormute: the seed's hue, keep_c of its chroma, at perceptual lightness l_target.
pub fn stz_color_mute(rgb: u32, keep_c: f64, l_target: f64) -> u32 {
    pack(muted(unpack(rgb), keep_c, l_target))
}

/// stzenginecolorlightness: Oklab L, 0..1.
pub fn stz_color_lightness(rgb: u32) -> f64 {
    rgb_to_oklab(unpack(rgb)).l
}

/// stzenginecolorhue: OKLCH hue in degrees.
pub fn stz_color_hue(rgb: u32) -> f64 {
    lab_to_lch(rgb_to_oklab(unpack(rgb))).h
}

/// stzenginecolorchroma: OKLCH chroma.
pub fn stz_color_chroma(rgb: u32) -> f64 {
    lab_to_lch(rgb_to_oklab(unpack(rgb))).c
}

// How far apart two colours are, written once (color.zig at stzlib f9da2a22f, HARNESS-COLOURDIST-ONCE-01): the Euclidean
// distance between the two colours' Oklab points, dE_OK. Unit: Oklab units, L running 0 (black) to 1 (white), so black
// to white is 1.0; it is not CIE76, CIEDE2000 or a percentage. Colours are sRGB-encoded; nothing is clamped or
// allocated. Registered since stzlib d4868a85a as stzenginecolordistance, as in the Zig.

/// Oklab distance between two colours already in Oklab. Unit: Oklab units.
pub fn lab_distance(a: Lab, b: Lab) -> f64 {
    let dl = a.l - b.l;
    let da = a.a - b.a;
    let db = a.b - b.b;
    (dl * dl + da * da + db * db).sqrt()
}

/// Oklab distance between two sRGB colours (0..1 channels). Unit: Oklab units.
pub fn color_distance(a: Rgb, b: Rgb) -> f64 {
    lab_distance(rgb_to_oklab(a), rgb_to_oklab(b))
}

/// Oklab distance between two packed 0xRRGGBB colours: the form a per-pixel pass calls. Unit: Oklab units.
pub fn color_distance_rgb24(a: u32, b: u32) -> f64 {
    color_distance(unpack(a), unpack(b))
}

/// The 0xRRGGBB colour nearest an Oklab point: hue and lightness held, chroma reduced where sRGB cannot show it, each
/// channel rounded (color.zig oklabToRgb24).
pub fn oklab_to_rgb24(c: Lab) -> u32 {
    pack(gamut_clamp(lab_to_lch(c)))
}

/// stzenginecolordistance: the same distance, the name the Zig registers at stzlib d4868a85a. Unit: Oklab units.
pub fn stz_color_distance(a: u32, b: u32) -> f64 {
    color_distance_rgb24(a, b)
}

// Which named colour is this (color.zig's nearestColour at stzlib d4868a85a, HARNESS-REQS-01 / REQ-04 item 4). Three
// answers, never a forced one: NAME when the nearest entry is within `tolerance` and no other entry within it is at
// most `margin` farther; AMBIGUOUS when one is (an exact tie always is, even with margin 0); NONE when no entry is
// within `tolerance`. The table and both thresholds are the caller's. Distances are Oklab units. No allocation.

/// The answer of `nearest_colour`, with the Zig enum's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NearestAnswer {
    None = 0,
    Name = 1,
    Ambiguous = 2,
}

/// The nearest entry of a table and its runner-up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    pub answer: NearestAnswer,
    /// index of the nearest entry; meaningful unless the table is empty
    pub first: usize,
    /// index of the runner-up; meaningful when the table has two entries or more
    pub second: usize,
    /// distance to the nearest entry (+inf for an empty table)
    pub d1: f64,
    /// distance to the runner-up (+inf when there is none)
    pub d2: f64,
}

/// The nearest entry of `table` to `c`, both packed 0xRRGGBB, judged against `tolerance` and `margin`.
pub fn nearest_colour(c: u32, table: &[u32], tolerance: f64, margin: f64) -> Nearest {
    let inf = f64::INFINITY;
    let mut out = Nearest { answer: NearestAnswer::None, first: 0, second: 0, d1: inf, d2: inf };
    if table.is_empty() {
        return out;
    }
    let lc = rgb_to_oklab(unpack(c));
    for (i, &entry) in table.iter().enumerate() {
        let d = lab_distance(lc, rgb_to_oklab(unpack(entry)));
        if d < out.d1 {
            out.d2 = out.d1;
            out.second = out.first;
            out.d1 = d;
            out.first = i;
        } else if d < out.d2 {
            out.d2 = d;
            out.second = i;
        }
    }
    if table.len() == 1 {
        out.second = 0;
    }
    out.answer = if !(out.d1 <= tolerance) {
        NearestAnswer::None
    } else if table.len() > 1 && out.d2 <= tolerance && out.d2 - out.d1 <= margin {
        NearestAnswer::Ambiguous
    } else {
        NearestAnswer::Name
    };
    out
}

fn rel_lum(c: Rgb) -> f64 {
    0.2126 * srgb_to_linear(c.r) + 0.7152 * srgb_to_linear(c.g) + 0.0722 * srgb_to_linear(c.b)
}

/// stzenginecolormixoklab: the colour t (clamped to 0..1) of the way from a to b in Oklab, gamut-clamped as a ramp
/// step is.
pub fn stz_color_mix_oklab(a: u32, b: u32, t: f64) -> u32 {
    let tt = t.max(0.0).min(1.0);
    let la = rgb_to_oklab(unpack(a));
    let lb = rgb_to_oklab(unpack(b));
    let m = Lab { l: la.l + (lb.l - la.l) * tt, a: la.a + (lb.a - la.a) * tt, b: la.b + (lb.b - la.b) * tt };
    pack(gamut_clamp(lab_to_lch(m)))
}

/// stzenginecolorcontrastwcag: the WCAG 2.x contrast ratio, 1.0 to 21.0.
pub fn stz_color_contrast_wcag(a: u32, b: u32) -> f64 {
    let la = rel_lum(unpack(a));
    let lb = rel_lum(unpack(b));
    let hi = la.max(lb);
    let lo = la.min(lb);
    (hi + 0.05) / (lo + 0.05)
}

/// stzenginecolorcontrastapca: APCA Lc of text on a background; positive for dark text on a light background.
pub fn stz_color_contrast_apca(text: u32, bg: u32) -> f64 {
    let trc = 2.4;
    let t = unpack(text);
    let b = unpack(bg);

    let mut ytxt = 0.2126729 * t.r.zpow(trc) + 0.7151522 * t.g.zpow(trc) + 0.0721750 * t.b.zpow(trc);
    let mut ybg = 0.2126729 * b.r.zpow(trc) + 0.7151522 * b.g.zpow(trc) + 0.0721750 * b.b.zpow(trc);

    // soft clamp near black: below the threshold, dark values are lifted
    let blk_thrs = 0.022;
    let blk_clmp = 1.414;
    if ytxt < blk_thrs {
        ytxt += (blk_thrs - ytxt).zpow(blk_clmp);
    }
    if ybg < blk_thrs {
        ybg += (blk_thrs - ybg).zpow(blk_clmp);
    }

    if (ybg - ytxt).abs() < 0.0005 {
        return 0.0;
    }

    let out = if ybg > ytxt {
        // dark text on a light background
        let s = (ybg.zpow(0.56) - ytxt.zpow(0.57)) * 1.14;
        if s < 0.1 { 0.0 } else { s - 0.027 }
    } else {
        // light text on a dark background
        let s = (ybg.zpow(0.65) - ytxt.zpow(0.62)) * 1.14;
        if s > -0.1 { 0.0 } else { s + 0.027 }
    };
    out * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcag_anchors_are_exact() {
        assert!((stz_color_contrast_wcag(0xFFFFFF, 0x000000) - 21.0).abs() < 0.01);
        assert!((stz_color_contrast_wcag(0xFFFFFF, 0xFFFFFF) - 1.0).abs() < 0.001);
    }

    #[test]
    fn apca_polarity() {
        assert!(stz_color_contrast_apca(0x000000, 0xFFFFFF) > 100.0);
        assert!(stz_color_contrast_apca(0xFFFFFF, 0x000000) < -100.0);
    }

    #[test]
    fn oklab_round_trip() {
        let cases = [
            Rgb { r: 1.0, g: 0.0, b: 0.0 },
            Rgb { r: 0.0, g: 0.0, b: 1.0 },
            Rgb { r: 0.2, g: 0.6, b: 0.4 },
            Rgb { r: 1.0, g: 1.0, b: 1.0 },
            Rgb { r: 0.0, g: 0.0, b: 0.0 },
        ];
        for c in cases {
            let back = oklab_to_rgb(rgb_to_oklab(c));
            assert!((back.r - c.r).abs() < 0.002);
            assert!((back.g - c.g).abs() < 0.002);
            assert!((back.b - c.b).abs() < 0.002);
        }
    }

    #[test]
    fn the_worked_values() {
        assert_eq!(stz_color_ramp_step(0x0000FF, 0.62), 0x447CFF);
        assert_eq!(stz_color_ramp_step(0x0000FF, 0.30), 0x001785);
        assert_eq!(stz_color_mix_oklab(0xFF0000, 0x0000FF, 0.5), 0x8C53A2);
        assert_eq!(stz_color_mute(0xFF0000, 0.3, 0.5), 0x8A5249);
        assert!((stz_color_hue(0xFF0000) - 29.23388519234264).abs() < 1e-9);
        assert!((stz_color_contrast_apca(0xFFFFFF, 0x000000) + 107.88473318309848).abs() < 1e-9);
    }

    #[test]
    fn a_ramp_is_monotonic_in_l() {
        let seed = Rgb { r: 0.0, g: 0.0, b: 1.0 };
        let mut prev = 2.0;
        for lt in [0.92, 0.78, 0.62, 0.46, 0.30] {
            let got = rgb_to_oklab(ramp_step(seed, lt)).l;
            assert!(got < prev);
            prev = got;
        }
    }
}

#[cfg(test)]
mod distance_tests {
    use super::*;

    #[test]
    fn colour_distance_anchors() {
        // equal colours are 0 apart; black to white is 1.0 Oklab units (L runs 0..1)
        assert_eq!(color_distance_rgb24(0x336699, 0x336699), 0.0);
        assert!((color_distance_rgb24(0x000000, 0xFFFFFF) - 1.0).abs() < 0.001);
        // pure sRGB red to pure sRGB green, from Ottosson's published Oklab values: 0.5207
        assert!((color_distance_rgb24(0xFF0000, 0x00FF00) - 0.5207).abs() < 0.002);
    }

    #[test]
    fn colour_distance_symmetric_and_triangle() {
        let cs = [0xFF0000u32, 0x00FF00, 0x0000FF, 0xFFFF00, 0x808080, 0x123456, 0xFFFFFF, 0x000000];
        for &a in &cs {
            for &b in &cs {
                assert_eq!(color_distance_rgb24(a, b), color_distance_rgb24(b, a));
                for &c in &cs {
                    assert!(color_distance_rgb24(a, c) <= color_distance_rgb24(a, b) + color_distance_rgb24(b, c) + 1e-12);
                }
            }
        }
    }

    /// The 64 distances as bits, for a comparison with the same lines printed by Zig (`cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn colour_distance_print_bits() {
        let cs = [0xFF0000u32, 0x00FF00, 0x0000FF, 0xFFFF00, 0x808080, 0x123456, 0xFFFFFF, 0x000000];
        for &a in &cs {
            for &b in &cs {
                println!("{a:06X} {b:06X} {:016x}", color_distance_rgb24(a, b).to_bits());
            }
        }
    }

    #[test]
    fn colour_distance_three_layers_agree() {
        let (a, b) = (0xC0392Bu32, 0x2980B9u32);
        let d1 = color_distance_rgb24(a, b);
        let d2 = color_distance(unpack(a), unpack(b));
        let d3 = lab_distance(rgb_to_oklab(unpack(a)), rgb_to_oklab(unpack(b)));
        assert_eq!(d1, d2);
        assert_eq!(d2, d3);
    }

    #[test]
    fn nearest_name_ambiguous_none() {
        let t = [0xFF0000, 0x0000FF, 0xFFFFFF];
        let r = nearest_colour(0xE00010, &t, 0.10, 0.02);
        assert_eq!(r.answer, NearestAnswer::Name);
        assert_eq!(r.first, 0);
        assert_eq!(nearest_colour(0x00FF00, &t, 0.10, 0.02).answer, NearestAnswer::None);
        assert_eq!(nearest_colour(0x00FF00, &t, 0.60, 0.02).answer, NearestAnswer::Name);
        let twin = [0x0000FF, 0x0000FF];
        let a = nearest_colour(0x0000FF, &twin, 0.10, 0.0);
        assert_eq!(a.answer, NearestAnswer::Ambiguous);
        assert_ne!(a.first, a.second);
    }

    #[test]
    fn nearest_margin_decides() {
        let t = [0x1F3FBF, 0x2A4FCF];
        let gap = color_distance_rgb24(0x1F3FBF, 0x2A4FCF);
        assert!(gap > 0.01 && gap < 0.10);
        let r = nearest_colour(0x1F3FBF, &t, 0.20, gap * 0.5);
        assert_eq!(r.answer, NearestAnswer::Name);
        assert_eq!((r.first, r.second), (0, 1));
        assert_eq!(nearest_colour(0x1F3FBF, &t, 0.20, gap * 1.5).answer, NearestAnswer::Ambiguous);
        let far = [0x0000FF, 0xFFFF00];
        assert_eq!(nearest_colour(0x0000F0, &far, 0.10, 5.0).answer, NearestAnswer::Name);
    }

    #[test]
    fn nearest_empty_and_single() {
        assert_eq!(nearest_colour(0x123456, &[], 1.0, 0.1).answer, NearestAnswer::None);
        let r = nearest_colour(0x123456, &[0x123456], 0.01, 0.5);
        assert_eq!(r.answer, NearestAnswer::Name);
        assert_eq!(r.d1, 0.0);
        assert!(r.d2.is_infinite());
    }
}
