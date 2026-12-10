//! Part H of STRING-SPLIT-01: sentiment analysis (VADER), ported from `engine/src/string/sentiment.zig` and its bridges
//! in `ring_bridge_string.zig` (ring_StringSentiment, ring_StringSentimentExplainedList) at stzlib 9f08c4dec.
//!
//! VADER (Hutto and Gilbert, 2014): each whitespace-delimited token (space, tab, LF, CR) looked up, lowered and
//! stripped of its leading and trailing punctuation, in the lexicon (vader_lexicon.txt, MIT, 7,520 lines, compiled in
//! as sentiment.zig embeds it and read on first use, once for the process, in a `OnceLock`; a later line of the same
//! token wins), then moved by five heuristics: ALL-CAPS emphasis when only some tokens are all caps, the degree
//! boosters of the three tokens before it (damped 0.95 and 0.9 with distance), negation, the contrastive "but" (0.5
//! before it, 1.5 after), and the emphasis of "!" and "?". The compound score is sum / sqrt(sum^2 + 15), within
//! [-1, 1]; mode 1, 2, 3 answer the positive, negative and neutral proportions; any other mode answers 0.
//!
//! The explanation lists each token whose valence is not 0 as "token" 0x01 "valence", the token stripped of its
//! leading and trailing punctuation (case kept), the valence written as Zig's `{d:.3}` writes it: the shortest decimal
//! digits that read back as the double, rounded half up at the fourth decimal, three decimals always written (so a
//! double just below 0.6465 is written 0.647, where Rust's own `{:.3}` writes 0.646).
//!
//! Differences from the Zig, in part H's report: a token is lowered at any length, where Zig lowers into a 128-byte
//! buffer and looks a longer one up AS WRITTEN -- so Zig misses the negation of an upper-case token of more than 128
//! bytes ending in N'T (VADER lowers every token, and so does the Rust). No lexicon entry is longer than 19 bytes, so
//! no lookup differs. Zig writes the valence into 32 bytes, which no valence can fill (a valence is a few units).

use crate::ascii;
use crate::core::StzString;
use std::collections::HashMap;
use std::sync::OnceLock;

const LEXICON_DATA: &[u8] = include_bytes!("../../../src/string/data/vader_lexicon.txt");

const B_INCR: f64 = 0.293;
const B_DECR: f64 = -0.293;
const C_INCR: f64 = 0.733;
const N_SCALAR: f64 = -0.74;

static LEXICON: OnceLock<HashMap<&'static [u8], f64>> = OnceLock::new();

/// sentiment.zig's buildLex: "token TAB value" per line, CRs trimmed; a line with no tab or a value that does not
/// parse is skipped (every value of the data is a plain signed decimal, read alike by Zig's and Rust's parsers).
fn build_lex() -> HashMap<&'static [u8], f64> {
    let mut lex = HashMap::new();
    for raw in LEXICON_DATA.split(|&b| b == b'\n') {
        let mut end = raw.len();
        while end > 0 && raw[end - 1] == b'\r' {
            end -= 1;
        }
        let line = &raw[..end];
        if line.is_empty() {
            continue;
        }
        let Some(tab) = line.iter().position(|&b| b == b'\t') else { continue };
        let Some(val) = std::str::from_utf8(&line[tab + 1..]).ok().and_then(|v| v.parse::<f64>().ok()) else { continue };
        lex.insert(&line[..tab], val);
    }
    lex
}

fn lex() -> &'static HashMap<&'static [u8], f64> {
    LEXICON.get_or_init(build_lex)
}

const BOOSTERS_UP: &[&[u8]] = &[
    b"absolutely", b"amazingly", b"awfully", b"completely", b"considerable", b"considerably", b"decidedly", b"deeply",
    b"effing", b"enormous", b"enormously", b"entirely", b"especially", b"exceptional", b"exceptionally", b"extreme",
    b"extremely", b"fabulously", b"flipping", b"flippin", b"frickin", b"friggin", b"fully", b"fucking", b"greatly",
    b"hella", b"highly", b"hugely", b"incredible", b"incredibly", b"intensely", b"major", b"majorly", b"more", b"most",
    b"particularly", b"purely", b"quite", b"really", b"remarkably", b"so", b"substantially", b"thoroughly", b"total",
    b"totally", b"tremendous", b"tremendously", b"uber", b"unbelievably", b"unusually", b"utterly", b"very",
];

const BOOSTERS_DOWN: &[&[u8]] = &[
    b"almost", b"barely", b"hardly", b"less", b"little", b"marginal", b"marginally", b"occasional", b"occasionally",
    b"partly", b"scarce", b"scarcely", b"slight", b"slightly", b"somewhat", b"sorta", b"sortof", b"kinda", b"kindof",
];

const NEGATIONS: &[&[u8]] = &[
    b"aint", b"arent", b"cannot", b"cant", b"couldnt", b"darent", b"didnt", b"doesnt", b"dont", b"hadnt", b"hasnt",
    b"havent", b"isnt", b"mightnt", b"mustnt", b"neither", b"neednt", b"never", b"none", b"nope", b"nor", b"not",
    b"nothing", b"nowhere", b"oughtnt", b"shant", b"shouldnt", b"uhuh", b"wasnt", b"werent", b"without", b"wont",
    b"wouldnt", b"rarely", b"seldom", b"despite", b"ain't", b"aren't", b"can't", b"couldn't", b"daren't", b"didn't",
    b"doesn't", b"don't", b"hadn't", b"hasn't", b"haven't", b"isn't", b"mightn't", b"mustn't", b"needn't", b"oughtn't",
    b"shan't", b"shouldn't", b"wasn't", b"weren't", b"won't", b"wouldn't", b"uh-uh",
];

fn booster_scalar_base(w: &[u8]) -> f64 {
    if BOOSTERS_UP.contains(&w) {
        return B_INCR;
    }
    if BOOSTERS_DOWN.contains(&w) {
        return B_DECR;
    }
    0.0
}

fn is_negation(w: &[u8]) -> bool {
    NEGATIONS.contains(&w) || w.windows(3).any(|x| x == b"n't")
}

fn is_ws(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'
}

/// At least one ASCII capital, no ASCII small letter, and longer than one byte.
fn is_all_cap(t: &[u8]) -> bool {
    let mut has_letter = false;
    for &c in t {
        if c.is_ascii_lowercase() {
            return false;
        }
        if c.is_ascii_uppercase() {
            has_letter = true;
        }
    }
    has_letter && t.len() > 1
}

fn is_wordish(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c >= 0x80 || c == b'\''
}

/// The token without its leading and trailing non-wordish bytes; the token itself when nothing in it is wordish (an
/// emoticon).
fn strip_punct(t: &[u8]) -> &[u8] {
    let mut s = 0;
    let mut e = t.len();
    while s < e && !is_wordish(t[s]) {
        s += 1;
    }
    while e > s && !is_wordish(t[e - 1]) {
        e -= 1;
    }
    if s < e { &t[s..e] } else { t }
}

/// The lexicon form: stripped, then ASCII-lowercased (whole, at any length).
fn lower_strip(t: &[u8]) -> Vec<u8> {
    strip_punct(t).iter().map(|&c| ascii::lower(c)).collect()
}

fn lower_eql(t: &[u8], lit: &[u8]) -> bool {
    lower_strip(t) == lit
}

/// sum / sqrt(sum^2 + 15), held within [-1, 1].
fn normalize(score: f64) -> f64 {
    let n = score / (score * score + 15.0).sqrt();
    if n > 1.0 {
        return 1.0;
    }
    if n < -1.0 {
        return -1.0;
    }
    n
}

/// 0.292 per "!" (four at most); for two or three "?" 0.18 each, for more 0.96.
fn punctuation_emphasis(text: &[u8]) -> f64 {
    let mut ep: u32 = 0;
    let mut qm: usize = 0;
    for &c in text {
        if c == b'!' {
            ep = ep.saturating_add(1);
        }
        if c == b'?' {
            qm += 1;
        }
    }
    if ep > 4 {
        ep = 4;
    }
    let mut amp = f64::from(ep) * 0.292;
    if qm > 1 {
        amp += if qm > 3 { 0.96 } else { f64::from(u32::try_from(qm).expect("2 or 3 here")) * 0.18 };
    }
    amp
}

/// The four scores of a text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scores {
    pub compound: f64,
    pub pos: f64,
    pub neg: f64,
    pub neu: f64,
}

/// The tokens of `text` and the net valence of each (after caps, boosters, negation and "but"); None for a text with
/// no token. Shared by `analyze` and the explanation, so the explanation matches the score exactly.
fn tokenize_and_score(text: &[u8]) -> Option<(Vec<&[u8]>, Vec<f64>)> {
    let lex = lex();
    let mut toks: Vec<&[u8]> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        while i < text.len() && is_ws(text[i]) {
            i += 1;
        }
        if i >= text.len() {
            break;
        }
        let start = i;
        while i < text.len() && !is_ws(text[i]) {
            i += 1;
        }
        toks.push(&text[start..i]);
    }
    let n = toks.len();
    if n == 0 {
        return None;
    }

    // the ALL-CAPS differential: some, but not all, tokens are all caps
    let caps = toks.iter().filter(|t| is_all_cap(t)).count();
    let cap_diff = caps > 0 && caps != n;

    let mut sentiments = vec![0.0_f64; n];
    for i in 0..n {
        let mut v: f64 = 0.0;
        let wl = lower_strip(toks[i]);
        // the booster words themselves carry no sentiment
        if booster_scalar_base(&wl) == 0.0 {
            if let Some(&lv) = lex.get(wl.as_slice()) {
                v = lv;
                if is_all_cap(toks[i]) && cap_diff {
                    v += if v > 0.0 { C_INCR } else { -C_INCR };
                }
                for si in 0..3 {
                    if i <= si {
                        break;
                    }
                    let prev = lower_strip(toks[i - si - 1]);
                    if lex.contains_key(prev.as_slice()) {
                        continue;
                    }
                    let mut s = booster_scalar_base(&prev);
                    if s != 0.0 {
                        if v < 0.0 {
                            s = -s;
                        }
                        if is_all_cap(toks[i - si - 1]) && cap_diff {
                            s += if v > 0.0 { C_INCR } else { -C_INCR };
                        }
                        if si == 1 {
                            s *= 0.95;
                        }
                        if si == 2 {
                            s *= 0.9;
                        }
                    }
                    v += s;
                    v = negation_check(v, &toks, si, i);
                }
            }
        }
        sentiments[i] = v;
    }

    but_check(&toks, &mut sentiments);
    Some((toks, sentiments))
}

fn negation_check(valence: f64, toks: &[&[u8]], start_i: usize, i: usize) -> f64 {
    let mut v = valence;
    if start_i == 0 {
        if i >= 1 && is_negation(&lower_strip(toks[i - 1])) {
            v *= N_SCALAR;
        }
    } else if start_i == 1 {
        if i >= 2 {
            if lower_eql(toks[i - 2], b"never") && (lower_eql(toks[i - 1], b"so") || lower_eql(toks[i - 1], b"this")) {
                v *= 1.25;
            } else if !(lower_eql(toks[i - 2], b"without") && lower_eql(toks[i - 1], b"doubt"))
                && is_negation(&lower_strip(toks[i - 2]))
            {
                v *= N_SCALAR;
            }
        }
    } else if start_i == 2 && i >= 3 {
        let never3 = lower_eql(toks[i - 3], b"never");
        let so_this = lower_eql(toks[i - 2], b"so")
            || lower_eql(toks[i - 2], b"this")
            || lower_eql(toks[i - 1], b"so")
            || lower_eql(toks[i - 1], b"this");
        let without3 = lower_eql(toks[i - 3], b"without");
        let doubt = lower_eql(toks[i - 2], b"doubt") || lower_eql(toks[i - 1], b"doubt");
        if never3 && so_this {
            v *= 1.25;
        } else if !(without3 && doubt) && is_negation(&lower_strip(toks[i - 3])) {
            v *= N_SCALAR;
        }
    }
    v
}

/// The contrastive conjunction: before the first "but" a valence counts half, after it one and a half.
fn but_check(toks: &[&[u8]], sentiments: &mut [f64]) {
    let Some(b) = toks.iter().position(|t| lower_eql(t, b"but")) else { return };
    for (idx, s) in sentiments.iter_mut().enumerate() {
        if idx < b {
            *s *= 0.5;
        } else if idx > b {
            *s *= 1.5;
        }
    }
}

/// The four scores of a text (sentiment.zig's analyze).
pub fn analyze(text: &[u8]) -> Scores {
    let Some((_, sentiments)) = tokenize_and_score(text) else {
        return Scores { compound: 0.0, pos: 0.0, neg: 0.0, neu: 0.0 };
    };

    // the sum, and the emphasis of the punctuation
    let mut sum: f64 = 0.0;
    for &s in &sentiments {
        sum += s;
    }
    let punct = punctuation_emphasis(text);
    if sum > 0.0 {
        sum += punct;
    } else if sum < 0.0 {
        sum -= punct;
    }
    let compound = normalize(sum);

    // the positive, negative and neutral proportions (VADER's sift and normalization)
    let mut pos: f64 = 0.0;
    let mut neg: f64 = 0.0;
    let mut neu: f64 = 0.0;
    for &s in &sentiments {
        if s > 0.0 {
            pos += s + 1.0;
        } else if s < 0.0 {
            neg += s - 1.0;
        } else {
            neu += 1.0;
        }
    }
    if pos > neg.abs() {
        pos += punct;
    } else if pos < neg.abs() {
        neg -= punct;
    }
    let total = pos + neg.abs() + neu;
    if total == 0.0 {
        return Scores { compound, pos: 0.0, neg: 0.0, neu: 0.0 };
    }
    Scores { compound, pos: (pos / total).abs(), neg: (neg / total).abs(), neu: (neu / total).abs() }
}

/// The number of decimal digits of `x` (1 for 0), as Zig's decimalLength counts them.
fn decimal_length(x: u64) -> usize {
    let mut n = 1;
    let mut v = x / 10;
    while v != 0 {
        n += 1;
        v /= 10;
    }
    n
}

/// std/fmt/float.zig's isPowerOf10, as written: true only when every digit is 0 (so only for 0).
fn is_power_of_10(x: u64) -> bool {
    let mut n = x;
    while n != 0 {
        if n % 10 != 0 {
            return false;
        }
        n /= 10;
    }
    true
}

/// Zig 0.15's `{d:.N}` of a finite double (std/fmt/float.zig: binaryToDecimal, then round in decimal mode, then
/// formatDecimal). The shortest round-trip digits are Rust's `{:e}` digits (both the shortest digits nearest the
/// double, which Ryu answers too).
fn zig_decimal(v: f64, prec: usize) -> Vec<u8> {
    let sci = format!("{v:e}");
    let (neg, body) = match sci.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, sci.as_str()),
    };
    let (mant, e) = body.split_once('e').expect("{:e} writes an exponent");
    let digits: String = mant.chars().filter(|&c| c != '.').collect();
    let mut output: u64 = digits.parse().expect("at most 17 digits");
    let e10: i32 = e.parse().expect("an exponent");
    let ndig = i32::try_from(digits.len()).expect("at most 17 digits");
    let mut exp: i32 = e10 - (ndig - 1);

    // round, decimal mode
    let olength = decimal_length(output);
    let mut round_digit: usize = 0;
    if exp > 0 {
        round_digit = (olength - 1) + prec + usize::try_from(exp).expect("positive");
    } else {
        let min_exp_required = usize::try_from(-exp).expect("not negative");
        if prec + olength > min_exp_required {
            round_digit = prec + olength - min_exp_required;
        }
    }
    if round_digit < olength {
        for _ in round_digit + 1..olength {
            output /= 10;
            exp += 1;
        }
        if output % 10 >= 5 {
            output /= 10;
            output += 1;
            exp += 1;
            if is_power_of_10(output) {
                output /= 10;
                exp += 1;
            }
        }
    }

    // formatDecimal with a precision
    let ds = output.to_string().into_bytes();
    let olength = ds.len();
    let mut out: Vec<u8> = Vec::new();
    if neg {
        out.push(b'-');
    }
    let dp_offset = exp + i32::try_from(olength).expect("at most 18 digits");
    if dp_offset <= 0 {
        out.extend_from_slice(b"0.");
        let dp_index = out.len();
        let zeros = usize::try_from(-dp_offset).expect("not negative");
        out.resize(out.len() + zeros, b'0');
        out.extend_from_slice(&ds);
        out.resize(dp_index + prec - usize::from(prec == 0), b'0');
    } else {
        let dp_uoffset = usize::try_from(dp_offset).expect("positive");
        if dp_uoffset >= olength {
            out.extend_from_slice(&ds);
            out.resize(out.len() + (dp_uoffset - olength), b'0');
            if prec != 0 {
                out.push(b'.');
                out.resize(out.len() + prec, b'0');
            }
        } else {
            out.extend_from_slice(&ds[..dp_uoffset]);
            out.push(b'.');
            let dp_index = out.len();
            out.extend_from_slice(&ds[dp_uoffset..]);
            out.resize(dp_index + prec - usize::from(prec == 0), b'0');
        }
    }
    out
}

/// `str_sentiment_explained`, which the list native stzenginestringsentimentexplainedlist calls (its items joined by NUL bytes, as the Zig answers them)
///
/// Each token whose net valence is not 0, in order, as "token" 0x01 "valence" (three decimals); an empty string for
/// the null handle or a text with no such token.
pub fn str_sentiment_explained(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let src = s.slice();
    let Some((toks, sentiments)) = tokenize_and_score(&src) else { return Some(StzString::new()) };
    let mut out = Vec::new();
    let mut first = true;
    for (tok, &v) in toks.iter().zip(&sentiments) {
        if v == 0.0 {
            continue;
        }
        if !first {
            out.push(0);
        }
        out.extend_from_slice(strip_punct(tok));
        out.push(1);
        out.extend_from_slice(&zig_decimal(v, 3));
        first = false;
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringsentiment (ring_StringSentiment)
///
/// mode 0 the compound score, 1 the positive proportion, 2 the negative, 3 the neutral; any other mode, and the null
/// handle, answer 0.
pub fn string_sentiment(h: Option<&StzString>, mode: i32) -> f64 {
    let Some(s) = h else { return 0.0 };
    let r = analyze(&s.slice());
    match mode {
        0 => r.compound,
        1 => r.pos,
        2 => r.neg,
        3 => r.neu,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(text: &str) -> StzString {
        StzString::from_vec(text.as_bytes().to_vec())
    }

    fn explained(text: &str) -> Vec<Vec<u8>> {
        let v = str_sentiment_explained(Some(&st(text))).expect("a string").to_vec();
        if v.is_empty() { Vec::new() } else { v.split(|&b| b == 0).map(<[u8]>::to_vec).collect() }
    }

    fn item(tok: &str, val: &str) -> Vec<u8> {
        let mut v = tok.as_bytes().to_vec();
        v.push(1);
        v.extend_from_slice(val.as_bytes());
        v
    }

    // sentiment.zig: test "vader positive/negative/booster/negation"
    #[test]
    fn vader_positive_negative_booster_negation() {
        assert!(string_sentiment(Some(&st("VADER is smart, handsome, and funny!")), 0) > 0.5);
        assert!(string_sentiment(Some(&st("The movie was horrible and boring.")), 0) < -0.3);
        assert!(string_sentiment(Some(&st("The movie was not good.")), 0) < 0.0);
    }

    // the guard's scene H35, worked out by hand from the lexicon lines named there
    #[test]
    fn exact_scores() {
        let alright = st("alright");
        assert_eq!(string_sentiment(Some(&alright), 0), 0.25);
        assert_eq!(string_sentiment(Some(&alright), 1), 1.0);
        assert_eq!(string_sentiment(Some(&alright), 2), 0.0);
        assert_eq!(string_sentiment(Some(&alright), 3), 0.0);
        assert_eq!(string_sentiment(Some(&alright), 4), 0.0);
        assert_eq!(string_sentiment(Some(&alright), -1), 0.0);
        assert_eq!(string_sentiment(Some(&st("alone")), 0), -0.25);
        assert_eq!(string_sentiment(Some(&st("amor amor alright")), 0), 0.875);
        assert_eq!(string_sentiment(Some(&st("alright is here")), 1), 0.5);
        assert_eq!(string_sentiment(Some(&st("alright is here")), 3), 0.5);
        let but = st("alright but alone");
        assert_eq!(string_sentiment(Some(&but), 0), -0.25);
        assert_eq!(string_sentiment(Some(&but), 1), 0.3);
        assert_eq!(string_sentiment(Some(&but), 2), 0.5);
        assert_eq!(string_sentiment(Some(&but), 3), 0.2);
        assert_eq!(string_sentiment(Some(&st("alright!!")), 1), 1.0);
        assert!((string_sentiment(Some(&st("alright!!")), 0) - 0.37855).abs() <= 0.0001);
        assert!((string_sentiment(Some(&st("alright!!!!")), 0) - 0.48845).abs() <= 0.0001);
        assert_eq!(string_sentiment(Some(&st("alright!!!!!!!")), 0), string_sentiment(Some(&st("alright!!!!")), 0));
        assert_eq!(string_sentiment(Some(&st("is here")), 3), 1.0);
        assert_eq!(string_sentiment(Some(&st("is here")), 0), 0.0);
        assert!((string_sentiment(Some(&st("alright????")), 0) - 0.45154).abs() <= 0.0001);
        assert_eq!(string_sentiment(Some(&st("")), 3), 0.0);
        assert_eq!(string_sentiment(None, 0), 0.0);
    }

    // the guard's scene H36
    #[test]
    fn explained_valences() {
        assert_eq!(explained("alright is here"), vec![item("alright", "1.000")]);
        assert_eq!(explained("not alright"), vec![item("alright", "-0.740")]);
        assert_eq!(explained("very good"), vec![item("good", "2.193")]);
        assert_eq!(explained("very is good"), vec![item("good", "2.178")]);
        assert_eq!(explained("very is is good"), vec![item("good", "2.164")]);
        assert_eq!(explained("not very good"), vec![item("good", "-1.623")]);
        assert_eq!(explained("never so good"), vec![item("good", "2.741")]);
        assert_eq!(explained("VERY good"), vec![item("good", "2.926")]);
        assert_eq!(explained("ALRIGHT alright"), vec![item("ALRIGHT", "1.733"), item("alright", "1.000")]);
        assert_eq!(explained("alright but alone"), vec![item("alright", "0.500"), item("alone", "-1.500")]);
        assert_eq!(explained("very alright but is"), vec![item("alright", "0.647")]);
        assert_eq!(explained("(alright!!)"), vec![item("alright", "1.000")]);
        assert!(explained("is here").is_empty());
        assert!(explained("").is_empty());
        let long = "A".repeat(127) + "N'T good";
        assert_eq!(explained(&long), vec![item("good", "-1.406")]);
    }

    #[test]
    fn zig_decimal_rounds_the_shortest_digits_half_up() {
        assert_eq!(zig_decimal(1.9, 3), b"1.900");
        assert_eq!(zig_decimal(-0.74, 3), b"-0.740");
        assert_eq!(zig_decimal(20.0, 3), b"20.000");
        assert_eq!(zig_decimal(0.0005, 3), b"0.001");
        assert_eq!(zig_decimal(0.0004, 3), b"0.000");
        assert_eq!(zig_decimal(0.99995, 3), b"1.000");
        assert_eq!(zig_decimal(2.17835, 3), b"2.178");
        assert_eq!(zig_decimal(0.6465, 3), b"0.647");
        assert_eq!(format!("{:.3}", 0.6465), "0.646");
        assert_eq!(zig_decimal(1.5, 0), b"2");
        assert_eq!(zig_decimal(12.5, 1), b"12.5");
    }
}
