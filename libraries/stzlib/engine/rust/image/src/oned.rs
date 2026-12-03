//! The common 1D barcodes read natively, ported from engine/src/codes_1d.zig (stzlib 9f08c4dec): EAN-13, EAN-8, UPC-A
//! and Code 128, scanned along lines at 24 angles, each line thresholded by a local mid-level and cut into runs at
//! sub-pixel edges, each symbol matched by its widths, and a read accepted only when its check digit agrees. The
//! arithmetic is the Zig's, in f32 where the Zig's is.
//!
//! One difference, by rule: the Zig reads a Code 128 into a 64-byte text and a 64-entry symbol table, and drops a code
//! whose text passes 64 characters or whose symbols pass 62; this reads such a code whole.

use crate::zmath;
use std::f32::consts::PI;

pub struct Hit {
    pub kind: &'static str,
    pub text: Vec<u8>,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

const EAN_L: [&[u8; 7]; 10] =
    [b"0001101", b"0011001", b"0010011", b"0111101", b"0100011", b"0110001", b"0101111", b"0111011", b"0110111", b"0001011"];
const EAN_G: [&[u8; 7]; 10] =
    [b"0100111", b"0110011", b"0011011", b"0100001", b"0011101", b"0111001", b"0000101", b"0010001", b"0001001", b"0010111"];
const EAN_PARITY: [&[u8; 6]; 10] =
    [b"LLLLLL", b"LLGLGG", b"LLGGLG", b"LLGGGL", b"LGLLGG", b"LGGLLG", b"LGGGLL", b"LGLGLG", b"LGLGGL", b"LGGLGL"];

/// The four run lengths of a 7-module digit pattern.
fn widths4(bits: &[u8; 7]) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    let mut n = 0;
    let mut i = 0;
    while i < 7 {
        let mut j = i;
        while j < 7 && bits[j] == bits[i] {
            j += 1;
        }
        if n < 4 {
            out[n] = f32::from(u8::try_from(j - i).unwrap_or(0));
        }
        n += 1;
        i = j;
    }
    out
}

fn table4(src: &[&[u8; 7]; 10]) -> [[f32; 4]; 10] {
    let mut t = [[0.0f32; 4]; 10];
    for (i, b) in src.iter().enumerate() {
        t[i] = widths4(b);
    }
    t
}

const C128: [&[u8; 6]; 106] = [
    b"212222", b"222122", b"222221", b"121223", b"121322", b"131222", b"122213", b"122312", b"132212", b"221213", b"221312",
    b"231212", b"112232", b"122132", b"122231", b"113222", b"123122", b"123221", b"223211", b"221132", b"221231", b"213212",
    b"223112", b"312131", b"311222", b"321122", b"321221", b"312212", b"322112", b"322211", b"212123", b"212321", b"232121",
    b"111323", b"131123", b"131321", b"112313", b"132113", b"132311", b"211313", b"231113", b"231311", b"112133", b"112331",
    b"132131", b"113123", b"113321", b"133121", b"313121", b"211331", b"231131", b"213113", b"213311", b"213131", b"311123",
    b"311321", b"331121", b"312113", b"312311", b"332111", b"314111", b"221411", b"431111", b"111224", b"111422", b"121124",
    b"121421", b"141122", b"141221", b"112214", b"112412", b"122114", b"122411", b"142112", b"142211", b"241211", b"221114",
    b"413111", b"241112", b"134111", b"111242", b"121142", b"121241", b"114212", b"124112", b"124211", b"411212", b"421112",
    b"421211", b"212141", b"214121", b"412121", b"111143", b"111341", b"131141", b"114113", b"114311", b"411113", b"411311",
    b"113141", b"114131", b"311141", b"411131", b"211412", b"211214", b"211232",
];
const STOP7: [f32; 7] = [2.0, 3.0, 3.0, 1.0, 1.0, 1.0, 2.0];

fn c128w() -> Vec<[f32; 6]> {
    C128.iter()
        .map(|p| {
            let mut t = [0.0f32; 6];
            for k in 0..6 {
                t[k] = f32::from(p[k] - b'0');
            }
            t
        })
        .collect()
}

/// The tables, built once per scan.
struct Tables {
    l4: [[f32; 4]; 10],
    g4: [[f32; 4]; 10],
    c128: Vec<[f32; 6]>,
}

#[allow(clippy::cast_precision_loss)]
fn fu(v: usize) -> f32 {
    // Zig's @floatFromInt to f32: round to nearest
    v as f32
}

fn usize_of_f32(v: f32) -> usize {
    crate::imcore::usize_of(f64::from(v.trunc()))
}

const BLOCK: usize = 16;
const WIN_BLOCKS: usize = 6;
const MIN_CONTRAST: f32 = 32.0;

/// The edges of a line: where each light/dark transition falls (fractional samples), and what lies after it.
struct Edges {
    pos: Vec<f32>,
    dark_after: Vec<bool>,
}

fn edges_of(line: &[f32], bmin: &mut [f32], bmax: &mut [f32], e: &mut Edges) {
    let n = line.len();
    let nb = n.div_ceil(BLOCK);
    for b in 0..nb {
        let mut mn: f32 = 255.0;
        let mut mx: f32 = 0.0;
        let hi = n.min((b + 1) * BLOCK);
        for &v in &line[b * BLOCK..hi] {
            mn = mn.min(v);
            mx = mx.max(v);
        }
        bmin[b] = mn;
        bmax[b] = mx;
    }
    let mut prev_dark = false;
    let mut prev_thr: f32 = 0.0;
    for i in 0..n {
        let bi = i / BLOCK;
        let lo = bi.saturating_sub(WIN_BLOCKS);
        let hib = (nb - 1).min(bi + WIN_BLOCKS);
        let mut mn: f32 = 255.0;
        let mut mx: f32 = 0.0;
        for k in lo..=hib {
            mn = mn.min(bmin[k]);
            mx = mx.max(bmax[k]);
        }
        let thr = (mn + mx) * 0.5;
        let dark = (mx - mn) >= MIN_CONTRAST && line[i] < thr;
        if i > 0 && dark != prev_dark {
            let tm = (thr + prev_thr) * 0.5;
            let d = line[i] - line[i - 1];
            let mut f: f32 = 0.5;
            if d.abs() > 1e-6 {
                f = (tm - line[i - 1]) / d;
            }
            f = 0.0f32.max(1.0f32.min(f));
            e.pos.push(fu(i - 1) + f);
            e.dark_after.push(dark);
        }
        prev_dark = dark;
        prev_thr = thr;
    }
}

struct Read {
    kind: &'static str,
    text: Vec<u8>,
    end_edge: usize,
}

fn wd(pos: &[f32], j: usize, e: usize) -> f32 {
    pos[j + e + 1] - pos[j + e]
}

fn quiet_before(pos: &[f32], j: usize, u: f32) -> bool {
    if j == 0 {
        return true;
    }
    pos[j] - pos[j - 1] >= 4.0 * u
}

/// The best digit for 4 widths in the tables, its table and its error (the widths normalised to 7 modules).
fn best_digit(a: [f32; 4], tables: &[&[[f32; 4]; 10]]) -> (u8, u8, f32) {
    let s = a[0] + a[1] + a[2] + a[3];
    let mut best: f32 = 1e9;
    let mut bd: u8 = 0;
    let mut bs: u8 = 0;
    for (ti, t) in tables.iter().enumerate() {
        for d in 0..10 {
            let mut err: f32 = 0.0;
            for k in 0..4 {
                let m = a[k] * 7.0 / s - t[d][k];
                err += m * m;
            }
            if err < best {
                best = err;
                bd = u8::try_from(d).unwrap_or(0);
                bs = u8::try_from(ti).unwrap_or(0);
            }
        }
    }
    (bd, bs, best)
}

const DIGIT_ERR: f32 = 1.1;

fn try_ean(tb: &Tables, pos: &[f32], dark: &[bool], j: usize) -> Option<Read> {
    if !dark[j] {
        return None;
    }
    let have = pos.len() - j;
    if have < 44 {
        return None;
    }
    let unit0 = (wd(pos, j, 0) + wd(pos, j, 1) + wd(pos, j, 2)) / 3.0;
    if unit0 < 0.8 {
        return None;
    }
    for e in 0..3 {
        let r = wd(pos, j, e) / unit0;
        if r < 0.55 || r > 1.7 {
            return None;
        }
    }
    if !quiet_before(pos, j, unit0) {
        return None;
    }
    let mut digits = [0u8; 13];
    for half in [6usize, 4] {
        let elems: usize = 3 + 4 * half + 5 + 4 * half + 3;
        if have < elems + 1 {
            continue;
        }
        let centre = 3 + 4 * half;
        let lbase: usize = if half == 6 { 1 } else { 0 };
        let rbase: usize = if half == 6 { 7 } else { 4 };
        let mut ok = true;
        let mut parity = [0u8; 6];
        let mut d = 0;
        while d < half && ok {
            let base = 3 + 4 * d;
            let a = [wd(pos, j, base), wd(pos, j, base + 1), wd(pos, j, base + 2), wd(pos, j, base + 3)];
            let s = a[0] + a[1] + a[2] + a[3];
            if s < 5.0 * unit0 || s > 9.5 * unit0 {
                ok = false;
                break;
            }
            let r = if half == 6 { best_digit(a, &[&tb.l4, &tb.g4]) } else { best_digit(a, &[&tb.l4]) };
            if r.2 > DIGIT_ERR {
                ok = false;
            }
            digits[lbase + d] = r.0;
            parity[d] = if r.1 == 0 { b'L' } else { b'G' };
            d += 1;
        }
        if !ok {
            continue;
        }
        for e in 0..5 {
            let r = wd(pos, j, centre + e) / unit0;
            if r < 0.5 || r > 1.8 {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        d = 0;
        while d < half && ok {
            let base = centre + 5 + 4 * d;
            let a = [wd(pos, j, base), wd(pos, j, base + 1), wd(pos, j, base + 2), wd(pos, j, base + 3)];
            let s = a[0] + a[1] + a[2] + a[3];
            if s < 5.0 * unit0 || s > 9.5 * unit0 {
                ok = false;
                break;
            }
            let r = best_digit(a, &[&tb.l4]);
            if r.2 > DIGIT_ERR {
                ok = false;
            }
            digits[rbase + d] = r.0;
            d += 1;
        }
        if !ok {
            continue;
        }
        for e in 0..3 {
            let r = wd(pos, j, elems - 3 + e) / unit0;
            if r < 0.5 || r > 1.8 {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        let mut rd = Read { kind: "ean8", text: Vec::new(), end_edge: j + elems };
        if half == 6 {
            let mut first: Option<u8> = None;
            for (v, p) in EAN_PARITY.iter().enumerate() {
                if p[..] == parity[..6] {
                    first = u8::try_from(v).ok();
                }
            }
            let Some(f0) = first else { continue };
            digits[0] = f0;
            let mut sum: u32 = 0;
            for k in 0..12 {
                sum += u32::from(digits[k]) * if k % 2 == 0 { 1 } else { 3 };
            }
            let chk = u8::try_from((10 - sum % 10) % 10).unwrap_or(0);
            if chk != digits[12] {
                continue;
            }
            if digits[0] == 0 {
                rd.kind = "upca";
                rd.text = digits[1..13].iter().map(|&x| b'0' + x).collect();
            } else {
                rd.kind = "ean13";
                rd.text = digits[..13].iter().map(|&x| b'0' + x).collect();
            }
        } else {
            let mut sum: u32 = 0;
            for k in 0..7 {
                sum += u32::from(digits[k]) * if k % 2 == 0 { 3 } else { 1 };
            }
            let chk = u8::try_from((10 - sum % 10) % 10).unwrap_or(0);
            if chk != digits[7] {
                continue;
            }
            rd.text = digits[..8].iter().map(|&x| b'0' + x).collect();
        }
        return Some(rd);
    }
    None
}

const C128_ERR: f32 = 1.3;

fn best_c128(tb: &Tables, a: [f32; 6], from: usize, to: usize) -> (usize, f32) {
    let s = a[0] + a[1] + a[2] + a[3] + a[4] + a[5];
    let mut best: f32 = 1e9;
    let mut bv: usize = 0;
    for v in from..to {
        let mut err: f32 = 0.0;
        for k in 0..6 {
            let m = a[k] * 11.0 / s - tb.c128[v][k];
            err += m * m;
        }
        if err < best {
            best = err;
            bv = v;
        }
    }
    (bv, best)
}

fn try_code128(tb: &Tables, pos: &[f32], dark: &[bool], j: usize) -> Option<Read> {
    if !dark[j] {
        return None;
    }
    if pos.len() - j < 6 + 6 + 6 + 8 {
        return None;
    }
    let w6 = [wd(pos, j, 0), wd(pos, j, 1), wd(pos, j, 2), wd(pos, j, 3), wd(pos, j, 4), wd(pos, j, 5)];
    let unit0 = (w6[0] + w6[1] + w6[2] + w6[3] + w6[4] + w6[5]) / 11.0;
    if unit0 < 0.8 {
        return None;
    }
    let st = best_c128(tb, w6, 103, 106);
    if st.1 > C128_ERR {
        return None;
    }
    if !quiet_before(pos, j, unit0) {
        return None;
    }
    let mut vals: Vec<usize> = vec![st.0];
    let mut e: usize = 6;
    let end_edge;
    loop {
        if j + e + 8 > pos.len() {
            return None;
        }
        let mut ss: f32 = 0.0;
        for k in 0..7 {
            ss += wd(pos, j, e + k);
        }
        let mut serr: f32 = 0.0;
        for k in 0..7 {
            let m = wd(pos, j, e + k) * 13.0 / ss - STOP7[k];
            serr += m * m;
        }
        if serr <= C128_ERR * 1.4 && vals.len() >= 3 {
            end_edge = j + e + 7;
            break;
        }
        if j + e + 7 > pos.len() {
            return None;
        }
        let a = [wd(pos, j, e), wd(pos, j, e + 1), wd(pos, j, e + 2), wd(pos, j, e + 3), wd(pos, j, e + 4), wd(pos, j, e + 5)];
        let s = a[0] + a[1] + a[2] + a[3] + a[4] + a[5];
        if s < 7.0 * unit0 || s > 16.0 * unit0 {
            return None;
        }
        let r = best_c128(tb, a, 0, 103);
        if r.1 > C128_ERR {
            return None;
        }
        vals.push(r.0);
        e += 6;
    }
    let nv = vals.len();
    if nv < 3 {
        return None;
    }
    let mut sum: usize = vals[0];
    for i in 1..nv - 1 {
        sum += i * vals[i];
    }
    if sum % 103 != vals[nv - 1] {
        return None;
    }
    let mut set: u8 = if vals[0] == 103 {
        b'A'
    } else if vals[0] == 104 {
        b'B'
    } else {
        b'C'
    };
    let mut shift: u8 = 0;
    let mut text: Vec<u8> = Vec::new();
    for &v in &vals[1..nv - 1] {
        let mut cur = set;
        if shift != 0 {
            cur = shift;
            shift = 0;
        }
        if cur == b'C' {
            if v < 100 {
                text.push(b'0' + u8::try_from(v / 10).unwrap_or(0));
                text.push(b'0' + u8::try_from(v % 10).unwrap_or(0));
            } else if v == 100 {
                set = b'B';
            } else if v == 101 {
                set = b'A';
            }
        } else if v < 96 {
            let ch = if cur == b'A' && v >= 64 { v - 64 } else { v + 32 };
            text.push(u8::try_from(ch).unwrap_or(0));
        } else if v == 98 {
            shift = if cur == b'A' { b'B' } else { b'A' };
        } else if v == 99 {
            set = b'C';
        } else if cur == b'A' && v == 100 {
            set = b'B';
        } else if cur == b'B' && v == 101 {
            set = b'A';
        }
    }
    if text.is_empty() {
        return None;
    }
    Some(Read { kind: "code128", text, end_edge })
}

fn bilinear(g: &[u8], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let fx = 0.0f32.max(fu(w - 1).min(x));
    let fy = 0.0f32.max(fu(h - 1).min(y));
    let x0 = usize_of_f32(fx);
    let y0 = usize_of_f32(fy);
    let x1 = (w - 1).min(x0 + 1);
    let y1 = (h - 1).min(y0 + 1);
    let ax = fx - fu(x0);
    let ay = fy - fu(y0);
    let a = f32::from(g[y0 * w + x0]);
    let b = f32::from(g[y0 * w + x1]);
    let c = f32::from(g[y1 * w + x0]);
    let d = f32::from(g[y1 * w + x1]);
    (a * (1.0 - ax) + b * ax) * (1.0 - ay) + (c * (1.0 - ax) + d * ax) * ay
}

const STEP: f32 = 0.5;
const ANGLES: usize = 24;

fn add_hit(out: &mut Vec<Hit>, kind: &'static str, text: &[u8], x0: f64, y0: f64, x1: f64, y1: f64) {
    if out.iter().any(|h| h.kind == kind && h.text == text) {
        return;
    }
    out.push(Hit { kind, text: text.to_vec(), x0, y0, x1, y1 });
}

/// The barcodes of a gray picture (w x h), as `Hit`s in the order they were read, nested reads dropped.
pub fn scan(gray: &[u8], w: usize, h: usize, out: &mut Vec<Hit>) {
    if w < 24 || h < 8 {
        return;
    }
    let tb = Tables { l4: table4(&EAN_L), g4: table4(&EAN_G), c128: c128w() };
    let diag = fu(w * w + h * h).sqrt();
    let cx = fu(w - 1) / 2.0;
    let cy = fu(h - 1) / 2.0;
    let spacing: f32 = 4.0f32.max(diag / 220.0);
    let maxn: usize = usize_of_f32(diag / STEP) + 8;
    let Some(mut line) = crate::image::try_vec(maxn, 0.0f32) else { return };
    let Some(mut bmin) = crate::image::try_vec(maxn / BLOCK + 2, 0.0f32) else { return };
    let Some(mut bmax) = crate::image::try_vec(maxn / BLOCK + 2, 0.0f32) else { return };
    for a in 0..ANGLES {
        let th = PI * fu(a) / fu(ANGLES);
        let dx = zmath::cosf(th);
        let dy = zmath::sinf(th);
        let nx = -dy;
        let ny = dx;
        let mut t: f32 = -diag / 2.0;
        while t <= diag / 2.0 {
            let ox = cx + nx * t;
            let oy = cy + ny * t;
            let mut s0: f32 = -diag;
            let mut s1: f32 = diag;
            let lim_x = fu(w - 1);
            let lim_y = fu(h - 1);
            let mut skip = false;
            if dx.abs() > 1e-6 {
                let sa = (0.0 - ox) / dx;
                let sb = (lim_x - ox) / dx;
                s0 = s0.max(sa.min(sb));
                s1 = s1.min(sa.max(sb));
            } else if ox < 0.0 || ox > lim_x {
                skip = true;
            }
            if !skip {
                if dy.abs() > 1e-6 {
                    let sa = (0.0 - oy) / dy;
                    let sb = (lim_y - oy) / dy;
                    s0 = s0.max(sa.min(sb));
                    s1 = s1.min(sa.max(sb));
                } else if oy < 0.0 || oy > lim_y {
                    skip = true;
                }
            }
            if !skip && s1 - s0 >= 40.0 {
                let n = maxn.min(usize_of_f32((s1 - s0) / STEP) + 1);
                for i in 0..n {
                    let s = s0 + fu(i) * STEP;
                    line[i] = bilinear(gray, w, h, ox + dx * s, oy + dy * s);
                }
                let mut e = Edges { pos: Vec::new(), dark_after: Vec::new() };
                edges_of(&line[..n], &mut bmin, &mut bmax, &mut e);
                if e.pos.len() >= 12 {
                    decode_line(&tb, &e, out, ox, oy, dx, dy, s0, false);
                    let m = e.pos.len();
                    let r = Edges {
                        pos: (0..m).map(|k| -e.pos[m - 1 - k]).collect(),
                        dark_after: (0..m).map(|k| !e.dark_after[m - 1 - k]).collect(),
                    };
                    decode_line(&tb, &r, out, ox, oy, dx, dy, s0, true);
                }
            }
            t += spacing;
        }
    }
    drop_nested(out);
}

#[allow(clippy::too_many_arguments)]
fn decode_line(tb: &Tables, e: &Edges, out: &mut Vec<Hit>, ox: f32, oy: f32, dx: f32, dy: f32, s0: f32, reversed: bool) {
    let pos = &e.pos[..];
    let dark = &e.dark_after[..];
    let mut j: usize = 0;
    while j + 20 < pos.len() {
        if !dark[j] {
            j += 1;
            continue;
        }
        let found = try_ean(tb, pos, dark, j).or_else(|| try_code128(tb, pos, dark, j));
        let Some(f) = found else {
            j += 1;
            continue;
        };
        let mut p0 = pos[j];
        let mut p1 = pos[f.end_edge.min(pos.len() - 1)];
        if reversed {
            p0 = -p0;
            p1 = -p1;
        }
        let sa = s0 + p0 * STEP;
        let sb = s0 + p1 * STEP;
        add_hit(
            out,
            f.kind,
            &f.text,
            f64::from(ox + dx * sa),
            f64::from(oy + dy * sa),
            f64::from(ox + dx * sb),
            f64::from(oy + dy * sb),
        );
        j = j.max(f.end_edge);
        j += 1;
    }
}

fn hit_len(h: &Hit) -> f32 {
    let dx = narrow(h.x1 - h.x0);
    let dy = narrow(h.y1 - h.y0);
    (dx * dx + dy * dy).sqrt()
}

/// f64 to f32 as Zig's @floatCast: round to nearest.
#[allow(clippy::cast_possible_truncation)]
fn narrow(v: f64) -> f32 {
    v as f32
}

/// `a` lies inside `b` along b's line, beside it by no more than half b's length, and clearly shorter.
fn nested_in(a: &Hit, b: &Hit) -> bool {
    let l = hit_len(b);
    if l < 1.0 {
        return false;
    }
    if hit_len(a) >= 0.9 * l {
        return false;
    }
    let bx = narrow(b.x1 - b.x0);
    let by = narrow(b.y1 - b.y0);
    for q in [[a.x0, a.y0], [a.x1, a.y1]] {
        let qx = narrow(q[0] - b.x0);
        let qy = narrow(q[1] - b.y0);
        let t = (qx * bx + qy * by) / (l * l);
        let perp = (qx * by - qy * bx).abs() / l;
        if t < -0.03 || t > 1.03 || perp > 0.5 * l {
            return false;
        }
    }
    true
}

fn drop_nested(out: &mut Vec<Hit>) {
    let mut i = 0;
    while i < out.len() {
        let drop = (0..out.len()).any(|gi| gi != i && nested_in(&out[i], &out[gi]));
        if drop {
            out.remove(i);
        } else {
            i += 1;
        }
    }
}
