//! Dates, times of day and date-times: a proleptic Gregorian calendar, a 24-hour clock in milliseconds, conversion to
//! and from Unix seconds, arithmetic, comparison and text.
//!
//! Ported from `engine/src/datetime.zig` at stzlib 9f08c4dec, function for function, with the Zig arithmetic in the
//! Zig order (the Julian day number both ways, the day of the week from it, the wrap of a time of day), so an
//! overflow happens on the same inputs; built with overflow checks, it panics, and stz_seam turns the panic into a
//! refusal where ReleaseSafe stops the host. The same file is the stz_datetime and the stk_datetime library.
//!
//! The seam hands a function `Option<&T>` for an object: None for the null handle 0, which every Zig function answers
//! with its neutral value (0, an empty text, the null handle); a stale handle, a number that was never a handle and
//! an object of another kind are refused before the function runs.
//!
//! Differences from the Zig column, each recorded in the group's report:
//!
//! * a parameter Zig reads as a u8 (month, day, hour, minute, second) takes an integer and refuses one outside 0..=255
//!   (the seam has no u8 reader); Zig's `@intFromFloat` stops the host there;
//! * a text is answered whole: Zig formats a date into an 11-byte buffer, so a year of six digits or more answers an
//!   empty text (`to_string`, `to_iso`, `format`, the date-time's `to_iso`);
//! * a date-time from Unix seconds is computed through the Julian day number, which is the same calendar as Zig's
//!   `std.time.epoch`, whose year is a u16: past the year 65535 Zig stops the host, here the date is answered, and a
//!   year past the range of an i32 is refused;
//! * a date whose year passes the range of an i32 (by `add_days` or `add_seconds`) is refused with that reason, where
//!   Zig's `@intCast` stops the host.
//!
//! Kept as Zig answers it, and reported: `format` does not read its format (any non-empty format answers yyyy-MM-dd);
//! a negative year is written without its sign (Zig writes the absolute year); `is_between` answers 1 when a handle is
//! null, since both comparisons then answer 0.

use std::time::{SystemTime, UNIX_EPOCH};

/// Zig's `@intCast` to a narrower type: the value, or a panic -- a refusal at the seam -- when it does not fit.
fn int_cast<T: TryFrom<i64>>(x: i64) -> T {
    match T::try_from(x) {
        Ok(v) => v,
        Err(_) => panic!("integer cast truncated bits: {x}"),
    }
}

/// A parameter Zig reads as a u8.
fn u8_arg(k: usize, x: i64) -> Result<u8, String> {
    u8::try_from(x).map_err(|_| format!("argument {k} is {x}, outside the range of an unsigned 8-bit integer"))
}

/// The seconds since 1970-01-01 00:00:00 UTC, as Zig's `std.time.timestamp()` answers them.
fn timestamp() -> Result<i64, String> {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| String::from("the system clock is set before 1970"))?;
    i64::try_from(d.as_secs()).map_err(|_| String::from("the system clock passes the range of a 64-bit integer"))
}

/// The Julian day number of 1970-01-01.
const UNIX_EPOCH_JD: i64 = 2440588;
const DAY_MS: i64 = 86_400_000;

// ═══ Date ═══

#[derive(Clone, Copy)]
pub struct Date {
    year: i32,
    month: u8, // 1..12
    day: u8,   // 1..31
}

impl Date {
    fn is_valid(&self) -> bool {
        if self.month < 1 || self.month > 12 {
            return false;
        }
        if self.day < 1 {
            return false;
        }
        self.day <= days_in_month_of(self.month, self.year)
    }

    fn to_julian_day(&self) -> i64 {
        gregorian_to_julian(self.year, self.month, self.day)
    }

    fn from_julian_day(jd: i64) -> Result<Date, String> {
        julian_to_gregorian(jd)
    }
}

pub fn date_new(year: i32, month: i64, day: i64) -> Result<Option<Date>, String> {
    let d = Date { year, month: u8_arg(2, month)?, day: u8_arg(3, day)? };
    Ok(if d.is_valid() { Some(d) } else { None })
}

/// Today's date in UTC.
pub fn date_today() -> Result<Date, String> {
    let secs = timestamp()?;
    Date::from_julian_day(UNIX_EPOCH_JD + secs.div_euclid(86400))
}

pub fn date_free(_date: Option<Date>) {}

pub fn date_year(d: Option<&Date>) -> i32 {
    d.map_or(0, |d| d.year)
}

pub fn date_month(d: Option<&Date>) -> u32 {
    d.map_or(0, |d| u32::from(d.month))
}

pub fn date_day(d: Option<&Date>) -> u32 {
    d.map_or(0, |d| u32::from(d.day))
}

/// 1 for Monday to 7 for Sunday: Julian day 0 is a Monday.
fn day_of_week(d: &Date) -> u8 {
    let jd = d.to_julian_day();
    int_cast(jd.rem_euclid(7) + 1)
}

pub fn date_day_of_week(d: Option<&Date>) -> u32 {
    d.map_or(0, |d| u32::from(day_of_week(d)))
}

pub fn date_day_of_year(d: Option<&Date>) -> u32 {
    let Some(d) = d else { return 0 };
    let mut doy: u16 = 0;
    let mut m: u8 = 1;
    while m < d.month {
        doy += u16::from(days_in_month_of(m, d.year));
        m += 1;
    }
    doy += u16::from(d.day);
    u32::from(doy)
}

pub fn date_days_in_month(d: Option<&Date>) -> u32 {
    d.map_or(0, |d| u32::from(days_in_month_of(d.month, d.year)))
}

pub fn date_days_in_year(d: Option<&Date>) -> u32 {
    d.map_or(0, |d| if is_leap_year(d.year) { 366 } else { 365 })
}

pub fn date_is_leap_year(d: Option<&Date>) -> i32 {
    d.map_or(0, |d| if is_leap_year(d.year) { 1 } else { 0 })
}

pub fn date_add_days(d: Option<&Date>, n: i32) -> Result<Option<Date>, String> {
    let Some(d) = d else { return Ok(None) };
    let jd = d.to_julian_day() + i64::from(n);
    Date::from_julian_day(jd).map(Some)
}

pub fn date_diff_days(a: Option<&Date>, b: Option<&Date>) -> i64 {
    match (a, b) {
        (Some(da), Some(db)) => da.to_julian_day() - db.to_julian_day(),
        _ => 0,
    }
}

pub fn date_to_string(d: Option<&Date>) -> String {
    d.map_or_else(String::new, format_date)
}

pub fn date_to_iso(d: Option<&Date>) -> String {
    date_to_string(d)
}

/// The format is not read, as in Zig: an empty one answers an empty text, any other yyyy-MM-dd.
pub fn date_format(d: Option<&Date>, fmt: &[u8]) -> String {
    let Some(d) = d else { return String::new() };
    if fmt.is_empty() {
        return String::new();
    }
    format_date(d)
}

pub fn date_compare(a: Option<&Date>, b: Option<&Date>) -> i32 {
    match (a, b) {
        (Some(da), Some(db)) => {
            let ja = da.to_julian_day();
            let jb = db.to_julian_day();
            if ja < jb {
                -1
            } else if ja > jb {
                1
            } else {
                0
            }
        }
        _ => 0,
    }
}

const DAY_NAMES: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

pub fn date_day_name(d: Option<&Date>) -> String {
    let Some(d) = d else { return String::new() };
    let dow = usize::from(day_of_week(d));
    match DAY_NAMES.get(dow.wrapping_sub(1)) {
        Some(name) => String::from(*name),
        None => String::new(),
    }
}

pub fn date_month_name(d: Option<&Date>) -> String {
    let Some(d) = d else { return String::new() };
    match MONTH_NAMES.get(usize::from(d.month).wrapping_sub(1)) {
        Some(name) => String::from(*name),
        None => String::new(),
    }
}

// ═══ Time ═══

#[derive(Clone, Copy)]
pub struct Time {
    hour: u8,   // 0..23
    minute: u8, // 0..59
    second: u8, // 0..59
    ms: u16,    // 0..999
}

impl Time {
    fn total_ms(&self) -> i64 {
        i64::from(self.hour) * 3_600_000
            + i64::from(self.minute) * 60_000
            + i64::from(self.second) * 1000
            + i64::from(self.ms)
    }

    /// A time from milliseconds, taken modulo one day; `total` is not negative.
    fn from_total_ms(total: i64) -> Time {
        let clamped = total % DAY_MS;
        Time {
            hour: int_cast(clamped / 3_600_000),
            minute: int_cast((clamped % 3_600_000) / 60_000),
            second: int_cast((clamped % 60_000) / 1000),
            ms: int_cast(clamped % 1000),
        }
    }
}

fn time_checked(hour: u8, minute: u8, second: u8, ms: u16) -> Option<Time> {
    if hour > 23 || minute > 59 || second > 59 || ms > 999 {
        return None;
    }
    Some(Time { hour, minute, second, ms })
}

pub fn time_new(hour: i64, minute: i64, second: i64) -> Result<Option<Time>, String> {
    Ok(time_checked(u8_arg(1, hour)?, u8_arg(2, minute)?, u8_arg(3, second)?, 0))
}

pub fn time_new_ms(hour: i64, minute: i64, second: i64, ms: u16) -> Result<Option<Time>, String> {
    Ok(time_checked(u8_arg(1, hour)?, u8_arg(2, minute)?, u8_arg(3, second)?, ms))
}

/// The time of day in UTC, to the second.
pub fn time_now() -> Result<Time, String> {
    let secs_in_day = timestamp()?.rem_euclid(86400);
    Ok(Time::from_total_ms(secs_in_day * 1000))
}

pub fn time_free(_time: Option<Time>) {}

pub fn time_hour(t: Option<&Time>) -> u32 {
    t.map_or(0, |t| u32::from(t.hour))
}

pub fn time_minute(t: Option<&Time>) -> u32 {
    t.map_or(0, |t| u32::from(t.minute))
}

pub fn time_second(t: Option<&Time>) -> u32 {
    t.map_or(0, |t| u32::from(t.second))
}

pub fn time_millisecond(t: Option<&Time>) -> u32 {
    t.map_or(0, |t| u32::from(t.ms))
}

pub fn time_hour12(t: Option<&Time>) -> u32 {
    let Some(t) = t else { return 0 };
    let h12 = t.hour % 12;
    u32::from(if h12 == 0 { 12 } else { h12 })
}

pub fn time_is_pm(t: Option<&Time>) -> i32 {
    t.map_or(0, |t| if t.hour >= 12 { 1 } else { 0 })
}

pub fn time_add_seconds(t: Option<&Time>, n: i64) -> Option<Time> {
    let t = t?;
    let current = t.total_ms();
    let added = current + n * 1000;
    let normalized = added.rem_euclid(DAY_MS) + DAY_MS;
    Some(Time::from_total_ms(normalized % DAY_MS))
}

pub fn time_add_ms(t: Option<&Time>, n: i64) -> Option<Time> {
    let t = t?;
    let current = t.total_ms();
    let added = current + n;
    let normalized = (added.rem_euclid(DAY_MS) + DAY_MS).rem_euclid(DAY_MS);
    Some(Time::from_total_ms(normalized))
}

pub fn time_to_string(t: Option<&Time>) -> String {
    t.map_or_else(String::new, format_time24)
}

pub fn time_to_string_12h(t: Option<&Time>) -> String {
    t.map_or_else(String::new, format_time12)
}

pub fn time_compare(a: Option<&Time>, b: Option<&Time>) -> i32 {
    match (a, b) {
        (Some(ta), Some(tb)) => compare_ms(ta.total_ms(), tb.total_ms()),
        _ => 0,
    }
}

fn compare_ms(ma: i64, mb: i64) -> i32 {
    if ma < mb {
        -1
    } else if ma > mb {
        1
    } else {
        0
    }
}

// ═══ DateTime ═══

#[derive(Clone, Copy)]
pub struct DateTime {
    date: Date,
    time: Time,
}

pub fn datetime_new(
    year: i32,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
) -> Result<Option<DateTime>, String> {
    let (month, day) = (u8_arg(2, month)?, u8_arg(3, day)?);
    let (hour, minute, second) = (u8_arg(4, hour)?, u8_arg(5, minute)?, u8_arg(6, second)?);
    let date = Date { year, month, day };
    if !date.is_valid() {
        return Ok(None);
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Ok(None);
    }
    Ok(Some(DateTime { date, time: Time { hour, minute, second, ms: 0 } }))
}

/// The date and time of `secs` seconds after 1970-01-01 00:00:00 UTC, `secs` not negative.
fn datetime_at(secs: i64) -> Result<DateTime, String> {
    let date = Date::from_julian_day(UNIX_EPOCH_JD + secs / 86400)?;
    let day_secs = secs % 86400;
    let time = Time {
        hour: int_cast(day_secs / 3600),
        minute: int_cast((day_secs % 3600) / 60),
        second: int_cast(day_secs % 60),
        ms: 0,
    };
    Ok(DateTime { date, time })
}

/// Now, in UTC, to the second.
pub fn datetime_now() -> Result<DateTime, String> {
    let secs = timestamp()?;
    datetime_at(secs)
}

pub fn datetime_from_unix(timestamp: i64) -> Result<Option<DateTime>, String> {
    if timestamp < 0 {
        return Ok(None);
    }
    datetime_at(timestamp).map(Some)
}

pub fn datetime_free(_datetime: Option<DateTime>) {}

pub fn datetime_year(dt: Option<&DateTime>) -> i32 {
    dt.map_or(0, |dt| dt.date.year)
}

pub fn datetime_month(dt: Option<&DateTime>) -> u32 {
    dt.map_or(0, |dt| u32::from(dt.date.month))
}

pub fn datetime_day(dt: Option<&DateTime>) -> u32 {
    dt.map_or(0, |dt| u32::from(dt.date.day))
}

pub fn datetime_hour(dt: Option<&DateTime>) -> u32 {
    dt.map_or(0, |dt| u32::from(dt.time.hour))
}

pub fn datetime_minute(dt: Option<&DateTime>) -> u32 {
    dt.map_or(0, |dt| u32::from(dt.time.minute))
}

pub fn datetime_second(dt: Option<&DateTime>) -> u32 {
    dt.map_or(0, |dt| u32::from(dt.time.second))
}

pub fn datetime_add_days(dt: Option<&DateTime>, n: i32) -> Result<Option<DateTime>, String> {
    let Some(dt) = dt else { return Ok(None) };
    let jd = dt.date.to_julian_day() + i64::from(n);
    let new_date = Date::from_julian_day(jd)?;
    Ok(Some(DateTime { date: new_date, time: dt.time }))
}

pub fn datetime_add_seconds(dt: Option<&DateTime>, n: i64) -> Result<Option<DateTime>, String> {
    let Some(dt) = dt else { return Ok(None) };
    let total_secs = i64::from(dt.time.hour) * 3600 + i64::from(dt.time.minute) * 60 + i64::from(dt.time.second) + n;
    // Zig's @divFloor and @mod by a positive divisor: the remainder is never negative
    let extra_days = total_secs.div_euclid(86400);
    let rem_secs = total_secs.rem_euclid(86400);
    let jd = dt.date.to_julian_day() + extra_days;
    let new_date = Date::from_julian_day(jd)?;
    let new_time = Time::from_total_ms(rem_secs * 1000 + i64::from(dt.time.ms));
    Ok(Some(DateTime { date: new_date, time: new_time }))
}

pub fn datetime_to_unix(dt: Option<&DateTime>) -> i64 {
    let Some(dt) = dt else { return 0 };
    let jd = dt.date.to_julian_day();
    let days = jd - UNIX_EPOCH_JD;
    days * 86400 + i64::from(dt.time.hour) * 3600 + i64::from(dt.time.minute) * 60 + i64::from(dt.time.second)
}

pub fn datetime_to_iso(dt: Option<&DateTime>) -> String {
    let Some(dt) = dt else { return String::new() };
    let mut out = format_date(&dt.date);
    out.push('T');
    out.push_str(&format_time24(&dt.time));
    out
}

pub fn datetime_compare(a: Option<&DateTime>, b: Option<&DateTime>) -> i32 {
    match (a, b) {
        (Some(dta), Some(dtb)) => {
            let date_cmp = compare_dates(&dta.date, &dtb.date);
            if date_cmp != 0 {
                return date_cmp;
            }
            compare_ms(dta.time.total_ms(), dtb.time.total_ms())
        }
        _ => 0,
    }
}

pub fn datetime_is_between(dt: Option<&DateTime>, start: Option<&DateTime>, end: Option<&DateTime>) -> i32 {
    let cmp_start = datetime_compare(dt, start);
    let cmp_end = datetime_compare(dt, end);
    if cmp_start >= 0 && cmp_end <= 0 { 1 } else { 0 }
}

// ═══ The calendar ═══

fn is_leap_year(year: i32) -> bool {
    if year.rem_euclid(400) == 0 {
        return true;
    }
    if year.rem_euclid(100) == 0 {
        return false;
    }
    year.rem_euclid(4) == 0
}

fn days_in_month_of(month: u8, year: i32) -> u8 {
    const TABLE: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&month) {
        return 0;
    }
    if month == 2 && is_leap_year(year) {
        return 29;
    }
    TABLE[usize::from(month - 1)]
}

/// The Julian day number of a proleptic Gregorian date (Zig's @divFloor is `div_euclid` by a positive divisor).
fn gregorian_to_julian(year: i32, month: u8, day: u8) -> i64 {
    let mut y = i64::from(year);
    let mut m = i64::from(month);
    if m <= 2 {
        y -= 1;
        m += 12;
    }
    let a = y.div_euclid(100);
    let b = 2 - a + a.div_euclid(4);
    (36525 * (y + 4716)).div_euclid(100) + (306001 * (m + 1)).div_euclid(10000) + i64::from(day) + b - 1524
}

/// The proleptic Gregorian date of a Julian day number; refused when its year passes the range of an i32.
fn julian_to_gregorian(jd: i64) -> Result<Date, String> {
    let a_temp = jd + 32044;
    let b = (4 * a_temp + 3).div_euclid(146097);
    let c = a_temp - (146097 * b).div_euclid(4);
    let d = (4 * c + 3).div_euclid(1461);
    let e = c - (1461 * d).div_euclid(4);
    let m = (5 * e + 2).div_euclid(153);

    let day: u8 = int_cast(e - (153 * m + 2).div_euclid(5) + 1);
    let month: u8 = int_cast(m + 3 - 12 * m.div_euclid(10));
    let year = 100 * b + d - 4800 + m.div_euclid(10);
    let year = i32::try_from(year)
        .map_err(|_| format!("the date falls in the year {year}, past the range of a 32-bit integer"))?;
    Ok(Date { year, month, day })
}

fn compare_dates(a: &Date, b: &Date) -> i32 {
    if a.year < b.year {
        return -1;
    }
    if a.year > b.year {
        return 1;
    }
    if a.month < b.month {
        return -1;
    }
    if a.month > b.month {
        return 1;
    }
    if a.day < b.day {
        return -1;
    }
    if a.day > b.day {
        return 1;
    }
    0
}

/// yyyy-MM-dd, the year zero-padded to four digits and written without its sign, as Zig writes it.
fn format_date(d: &Date) -> String {
    let year_abs: u32 = int_cast(i64::from(if d.year < 0 { -d.year } else { d.year }));
    format!("{:0>4}-{:0>2}-{:0>2}", year_abs, d.month, d.day)
}

fn format_time24(t: &Time) -> String {
    format!("{:0>2}:{:0>2}:{:0>2}", t.hour, t.minute, t.second)
}

fn format_time12(t: &Time) -> String {
    let h12 = if t.hour % 12 == 0 { 12 } else { t.hour % 12 };
    let ampm = if t.hour >= 12 { "PM" } else { "AM" };
    format!("{:0>2}:{:0>2}:{:0>2} {}", h12, t.minute, t.second, ampm)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: i64, d: i64) -> Date {
        date_new(y, m, d).unwrap().unwrap()
    }

    // the Zig file's test blocks
    #[test]
    fn the_zig_test_blocks() {
        let d = date(2026, 5, 13);
        assert_eq!((date_year(Some(&d)), date_month(Some(&d)), date_day(Some(&d))), (2026, 5, 13));
        assert!(date_new(2026, 13, 1).unwrap().is_none());
        assert!(date_new(2026, 2, 30).unwrap().is_none());
        assert!(date_new(2023, 2, 29).unwrap().is_none());
        assert_eq!(date_is_leap_year(Some(&date(2024, 2, 29))), 1);
        let d2 = date_add_days(Some(&d), 20).unwrap().unwrap();
        assert_eq!(date_to_string(Some(&d2)), "2026-06-02");
        let d3 = date_add_days(Some(&d), -13).unwrap().unwrap();
        assert_eq!(date_to_string(Some(&d3)), "2026-04-30");
        assert_eq!(date_diff_days(Some(&date(2026, 1, 1)), Some(&date(2026, 1, 31))), -30);
        assert_eq!(date_day_of_week(Some(&d)), 3);
        assert_eq!(date_day_name(Some(&d)), "Wednesday");
        let t = time_new(14, 5, 9).unwrap().unwrap();
        assert_eq!(time_to_string(Some(&t)), "14:05:09");
        assert_eq!(time_to_string_12h(Some(&t)), "02:05:09 PM");
        let t0 = time_new(0, 0, 0).unwrap().unwrap();
        assert_eq!((time_hour12(Some(&t0)), time_is_pm(Some(&t0))), (12, 0));
        let dt = datetime_new(2026, 5, 13, 14, 30, 45).unwrap().unwrap();
        assert_eq!(datetime_to_iso(Some(&dt)), "2026-05-13T14:30:45");
        assert_eq!(datetime_to_unix(Some(&dt)), 1_778_682_645);
        let back = datetime_from_unix(1_778_682_645).unwrap().unwrap();
        assert_eq!(datetime_to_iso(Some(&back)), "2026-05-13T14:30:45");
        let dt1 = datetime_new(2026, 1, 1, 0, 0, 0).unwrap().unwrap();
        let dt2 = datetime_new(2026, 6, 15, 12, 0, 0).unwrap().unwrap();
        let dt3 = datetime_new(2026, 12, 31, 23, 59, 59).unwrap().unwrap();
        assert_eq!(datetime_compare(Some(&dt1), Some(&dt2)), -1);
        assert_eq!(datetime_is_between(Some(&dt2), Some(&dt1), Some(&dt3)), 1);
        assert_eq!(datetime_is_between(Some(&dt1), Some(&dt2), Some(&dt3)), 0);
        let big = datetime_from_unix(2_005_949_145_600).unwrap().unwrap();
        assert_eq!(datetime_to_iso(Some(&big)), "65536-01-01T00:00:00");
    }
}
