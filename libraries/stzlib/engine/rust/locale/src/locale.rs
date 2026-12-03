//! The locale group: AM and PM, ASCII case conversion, a number with thousands separators, month and day names, and
//! the currency table -- ported from `engine/src/locale.zig` and its table `locale_data.zig` at stzlib 9f08c4dec,
//! function by function. The same file is the module of both libraries, stz_locale and stk_locale (the stk_locale
//! crate takes it by #[path], as build.zig builds both from one bridge).
//!
//! Units, as locale.zig counts them: texts are bytes, and the case conversions change the ASCII letters only (a byte
//! past 127 is copied as it is); a currency name or code is compared without regard to ASCII case. `format_number`
//! writes the number as Zig 0.15.2's `{d:.N}` writes it (its shortest digits rounded half up at the last decimal),
//! then puts a comma between every three digits of its whole part.
//!
//! Differences from the Zig column, each in the batch report:
//! * every answer is whole: the bridge converts case through a 4,096-byte buffer and answers "" for a longer text,
//!   and format_number formats into 64 bytes (answering "" past them) and puts the commas into a 64-byte array, where
//!   a number whose digits and commas pass 64 bytes stops the host (an index check of ReleaseSafe);
//! * a month, a day or a decimals count past 255 or below 0 is refused (the seam reads a u16, this file the byte):
//!   the bridge's @intFromFloat into a u8 stops the host there;
//! * every argument is checked by the seam: a number where a text is wanted, a missing or an extra argument is
//!   refused, where the bridge reads a number as "" for the currency names and ignores an extra argument;
//! * the C exports of the two entries are not carried: Haro reaches the group through the registered names.

include!("locale_data.rs");

// ---- AM and PM ---------------------------------------------------------------------------------------------------------

pub fn am_text() -> Vec<u8> {
    b"AM".to_vec()
}

pub fn pm_text() -> Vec<u8> {
    b"PM".to_vec()
}

// ---- case conversion: ASCII letters only -------------------------------------------------------------------------------

pub fn to_upper(src: &[u8]) -> Vec<u8> {
    src.iter().map(u8::to_ascii_uppercase).collect()
}

pub fn to_lower(src: &[u8]) -> Vec<u8> {
    src.iter().map(u8::to_ascii_lowercase).collect()
}

/// A letter after a space, a tab, an LF or a hyphen (or at the start) to upper case, every other byte to lower case.
/// Any other byte, a digit or a byte past 127 included, ends "after a space" without being capitalized.
pub fn to_titlecase(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut after_space = true;
    for &byte in src {
        if after_space && byte.is_ascii_alphabetic() {
            out.push(byte.to_ascii_uppercase());
            after_space = false;
        } else {
            out.push(byte.to_ascii_lowercase());
            after_space = byte == b' ' || byte == b'\t' || byte == b'\n' || byte == b'-';
        }
    }
    out
}

// ---- Zig 0.15.2's decimal writing of a double (std/fmt/float.zig: round, formatDecimal) ------------------------------
// The same port as the display group's (display.rs), where the Zig column agreed with all 20 of its rounding cases.

struct Decimal {
    mantissa: u64,
    exponent: i32,
    sign: bool,
}

/// The shortest digits that read back as `v` (Rust's `{:e}`, shortest and closest, as ryu); zero is 0e0.
fn shortest(v: f64) -> Decimal {
    let sign = v.is_sign_negative();
    if v == 0.0 {
        return Decimal { mantissa: 0, exponent: 0, sign };
    }
    let s = format!("{:e}", v.abs());
    let (digits, exp) = s.split_once('e').unwrap_or((s.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let mut mantissa: u64 = 0;
    let mut n: i32 = 0;
    for b in digits.bytes().filter(|b| b.is_ascii_digit()) {
        mantissa = mantissa * 10 + u64::from(b - b'0');
        n += 1;
    }
    Decimal { mantissa, exponent: exp - (n - 1), sign }
}

fn decimal_length(v: u64) -> usize {
    let mut n = 1;
    let mut x = v;
    while x >= 10 {
        x /= 10;
        n += 1;
    }
    n
}

/// Zig 0.15.2's isPowerOf10, which is true for 0 only (it tests the leading digit too). Kept for sameness.
fn is_power_of_10(n: u64) -> bool {
    let mut x = n;
    while x != 0 {
        if x % 10 != 0 {
            return false;
        }
        x /= 10;
    }
    true
}

fn round(f: Decimal, precision: usize) -> Decimal {
    let mut round_digit: usize = 0;
    let mut output = f.mantissa;
    let mut exp = f.exponent;
    let olength = decimal_length(output);
    if f.exponent > 0 {
        round_digit = (olength - 1) + precision + usize::try_from(f.exponent).unwrap_or(0);
    } else {
        let min_exp_required = usize::try_from(-i64::from(f.exponent)).unwrap_or(0);
        if precision + olength > min_exp_required {
            round_digit = precision + olength - min_exp_required;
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
    Decimal { mantissa: output, exponent: exp, sign: f.sign }
}

fn cut(out: &mut Vec<u8>, dp_index: usize, precision: usize) {
    let end = dp_index + precision;
    if out.len() < end {
        out.resize(end, b'0');
    }
    out.truncate(end - usize::from(precision == 0));
}

fn format_decimal(f: &Decimal, precision: usize) -> Vec<u8> {
    let digits = f.mantissa.to_string().into_bytes();
    let olength = digits.len();
    let mut out = Vec::new();
    if f.sign {
        out.push(b'-');
    }
    let dp_offset = i64::from(f.exponent) + i64::try_from(olength).unwrap_or(0);
    if dp_offset <= 0 {
        out.extend_from_slice(b"0.");
        let dp_index = out.len();
        let zeros = usize::try_from(-dp_offset).unwrap_or(0);
        out.resize(out.len() + zeros, b'0');
        out.extend_from_slice(&digits);
        cut(&mut out, dp_index, precision);
    } else {
        let dp = usize::try_from(dp_offset).unwrap_or(0);
        if dp >= olength {
            out.extend_from_slice(&digits);
            out.resize(out.len() + (dp - olength), b'0');
            if precision != 0 {
                out.push(b'.');
                out.resize(out.len() + precision, b'0');
            }
        } else {
            out.extend_from_slice(&digits[..dp]);
            out.push(b'.');
            let dp_index = out.len();
            out.extend_from_slice(&digits[dp..]);
            cut(&mut out, dp_index, precision);
        }
    }
    out
}

/// `{d:.N}`: NaN and the infinities as copySpecialStr writes them, every other double from its shortest digits.
fn render(v: f64, precision: usize) -> Vec<u8> {
    if !v.is_finite() {
        let mut out = Vec::new();
        if v.is_sign_negative() {
            out.push(b'-');
        }
        out.extend_from_slice(if v.is_nan() { b"nan" } else { b"inf" });
        return out;
    }
    format_decimal(&round(shortest(v), precision), precision)
}

// ---- number formatting ---------------------------------------------------------------------------------------------

/// A count the bridge reads with `@intFromFloat(..) : u8`.
fn byte(n: u16, what: &str) -> Result<u8, String> {
    u8::try_from(n).map_err(|_| format!("the {what} {n} is no byte (0 to 255), which locale.zig takes"))
}

/// The number with 0 to 4 decimals (any other count is 2), and a comma between every three digits of its whole part.
pub fn format_number(value: f64, decimals: u16) -> Result<Vec<u8>, String> {
    let d = byte(decimals, "decimals count")?;
    let precision = match d {
        0..=4 => usize::from(d),
        _ => 2,
    };
    let raw = render(value, precision);
    // split on the first point
    let dot_pos = raw.iter().position(|&c| c == b'.').unwrap_or(raw.len());
    let int_part = &raw[..dot_pos];
    let frac_part = &raw[dot_pos..];
    let digit_start = usize::from(!int_part.is_empty() && int_part[0] == b'-');
    let digits = &int_part[digit_start..];

    let mut out = Vec::with_capacity(raw.len() + raw.len() / 3);
    if digit_start > 0 {
        out.push(b'-');
    }
    let mut first_group = digits.len() % 3;
    if first_group == 0 {
        first_group = 3;
    }
    for (i, &digit) in digits.iter().enumerate() {
        if i > 0 && i == first_group {
            out.push(b',');
            first_group += 3;
        }
        out.push(digit);
    }
    out.extend_from_slice(frac_part);
    Ok(out)
}

// ---- month and day names -------------------------------------------------------------------------------------------

const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];
const MONTH_ABBR: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAY_NAMES: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const DAY_ABBR: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Entry `n` (from 1) of a table, or "" outside it.
fn entry(table: &[&str], n: u8) -> Vec<u8> {
    match usize::from(n).checked_sub(1).and_then(|i| table.get(i)) {
        Some(name) => name.as_bytes().to_vec(),
        None => Vec::new(),
    }
}

pub fn month_name(month: u16) -> Result<Vec<u8>, String> {
    Ok(entry(&MONTH_NAMES, byte(month, "month")?))
}

pub fn month_abbr(month: u16) -> Result<Vec<u8>, String> {
    Ok(entry(&MONTH_ABBR, byte(month, "month")?))
}

/// Day 1 is Monday, day 7 Sunday.
pub fn day_name(dow: u16) -> Result<Vec<u8>, String> {
    Ok(entry(&DAY_NAMES, byte(dow, "day")?))
}

pub fn day_abbr(dow: u16) -> Result<Vec<u8>, String> {
    Ok(entry(&DAY_ABBR, byte(dow, "day")?))
}

// ---- currencies ------------------------------------------------------------------------------------------------------

fn find_by_name(name: &[u8]) -> Option<&'static Currency> {
    CURRENCIES.iter().find(|c| c.name.as_bytes().eq_ignore_ascii_case(name))
}

fn find_by_iso(iso: &[u8]) -> Option<&'static Currency> {
    CURRENCIES.iter().find(|c| c.iso.as_bytes().eq_ignore_ascii_case(iso))
}

pub fn currency_count() -> i32 {
    // 143 rows
    i32::try_from(CURRENCIES.len()).unwrap_or(i32::MAX)
}

/// The ISO 4217 code of a currency name (Afghan_afghani -> AFN); "" for a name the table does not hold.
pub fn currency_iso(name: &[u8]) -> Vec<u8> {
    find_by_name(name).map(|c| c.iso.as_bytes().to_vec()).unwrap_or_default()
}

/// The sign a place writes (the euro sign, not EUR); "" for a name the table does not hold.
pub fn currency_symbol(name: &[u8]) -> Vec<u8> {
    find_by_name(name).map(|c| c.symbol.as_bytes().to_vec()).unwrap_or_default()
}

/// The same sign, by ISO code; "" for a code the table does not hold.
pub fn currency_symbol_by_iso(iso: &[u8]) -> Vec<u8> {
    find_by_iso(iso).map(|c| c.symbol.as_bytes().to_vec()).unwrap_or_default()
}

/// The name of currency `index`, counted from 1; "" outside the table.
pub fn currency_name_at(index: i32) -> Vec<u8> {
    match usize::try_from(index).ok().and_then(|i| i.checked_sub(1)).and_then(|i| CURRENCIES.get(i)) {
        Some(c) => c.name.as_bytes().to_vec(),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zig_files_tests() {
        assert_eq!(to_upper(b"hello world"), b"HELLO WORLD");
        assert_eq!(to_titlecase(b"jean-pierre dupont"), b"Jean-Pierre Dupont");
        assert_eq!(format_number(1234567.89, 2).unwrap(), b"1,234,567.89");
        assert_eq!(format_number(42.0, 0).unwrap(), b"42");
        assert_eq!(format_number(-500.5, 1).unwrap(), b"-500.5");
        assert_eq!(month_name(1).unwrap(), b"January");
        assert_eq!(day_abbr(7).unwrap(), b"Sun");
        assert_eq!(currency_symbol(b"Euro"), "\u{20ac}".as_bytes());
        assert_eq!(currency_iso(b"Japanese_yen"), b"JPY");
        assert_eq!(currency_symbol_by_iso(b"JPY"), "JP\u{a5}".as_bytes());
        assert_eq!(currency_count(), 143);
        assert!(currency_name_at(143).len() > 0);
        assert!(currency_name_at(144).is_empty());
        for c in &CURRENCIES {
            assert!(!c.symbol.eq_ignore_ascii_case(c.iso));
        }
    }
}
