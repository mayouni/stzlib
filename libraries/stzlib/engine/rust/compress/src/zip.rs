//! The ZIP container, read and written by the engine, ported from `engine/src/zip_archive.zig` and the zip part of
//! `ring_bridge_compress.zig` at stzlib 9f08c4dec, function for function: the same records, the same checks, the same
//! error texts, kept for StzEngineZipLastError().
//!
//! Classic ZIP only: no ZIP64 (an archive over 2 GiB is not read, an entry over 4 GiB is not written), no
//! encryption, no multi-disk. An entry is written DEFLATE (method 8) through the vendored zlib when that is smaller,
//! else STORED (method 0). A read inflates into a buffer of the entry's DECLARED size, refuses to inflate past it, and
//! checks the CRC after. Names are taken as given, UTF-8, flag bit 11 set. The Ring face sends several entries as
//! names joined by "\n", sizes joined by ",", and one blob.
//!
//! Differences from the Zig, each in the group's report:
//! * the last error is kept whole; the Zig formats it into 512 bytes and keeps an empty text when it is longer (a
//!   path of some 490 bytes is enough);
//! * extract_all refuses, before it writes anything, an archive with an entry whose name is absolute or climbs out
//!   with "..": the Zig writes it where the name points (it leaves that check to the Ring face, stzZipFile.ring);
//! * sizes whose sum passes the largest size are "the sizes run past the data"; the Zig's addition overflows and
//!   stops the host. An archive of more than 65,535 entries or past 4 GiB is "too large" as the Zig's checks say it,
//!   where the Zig's @intCast would stop the host on the entry count;
//! * the folder of the ".part" file has no length limit of its own (the Zig formats it into std.fs.max_path_bytes).

use crate::ffi;
use std::ffi::{c_int, c_uint, c_ulong};
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_ARCHIVE: u64 = 1 << 31; // 2 GiB, below ZIP64
const SIG_LOCAL: u32 = 0x0403_4b50;
const SIG_CENTRAL: u32 = 0x0201_4b50;
const SIG_END: u32 = 0x0605_4b50;

static LAST_ERROR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The last error, empty when the last call succeeded.
pub fn last_error() -> Vec<u8> {
    LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Keeps the error made of `parts`, joined: texts and the names and paths the caller gave, byte for byte.
fn set_error(parts: &[&[u8]]) {
    let mut g = LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner());
    g.clear();
    for p in parts {
        g.extend_from_slice(p);
    }
}

fn clear_error() {
    LAST_ERROR.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

#[derive(Clone, Copy)]
struct Entry<'a> {
    name: &'a [u8], // a slice of the archive's bytes
    method: u16,
    flags: u16,
    crc: u32,
    csize: u32,
    usize_: u32,
    mtime: u16,
    mdate: u16,
    local_offset: u32,
}

fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// The central directory of `data`; None, with the error kept, when it cannot be read.
fn parse(data: &[u8]) -> Option<Vec<Entry<'_>>> {
    if data.len() < 22 {
        set_error(&[b"not a zip archive (too short)"]);
        return None;
    }
    // the end-of-central-directory record: scan back over a comment of up to 64 KiB
    let mut eocd: Option<usize> = None;
    let mut i = data.len() - 22;
    let stop = if data.len() > 22 + 65535 { data.len() - 22 - 65535 } else { 0 };
    loop {
        if rd32(data, i) == SIG_END {
            eocd = Some(i);
            break;
        }
        if i == stop {
            break;
        }
        i -= 1;
    }
    let Some(e) = eocd else {
        set_error(&[b"not a zip archive (no end of central directory)"]);
        return None;
    };
    let count = rd16(data, e + 10);
    let cd_size = rd32(data, e + 12);
    let cd_off = rd32(data, e + 16);
    if count == 0xffff || cd_off == 0xffff_ffff {
        set_error(&[b"ZIP64 archives are not read"]);
        return None;
    }
    if usize::try_from(u64::from(cd_off) + u64::from(cd_size)).map_or(true, |end| end > e) {
        set_error(&[b"the central directory lies outside the archive"]);
        return None;
    }
    let mut out = Vec::new();
    let mut p = usize::try_from(cd_off).ok()?;
    for _ in 0..count {
        if p + 46 > e || rd32(data, p) != SIG_CENTRAL {
            set_error(&[b"a central directory record is damaged"]);
            return None;
        }
        let name_len = usize::from(rd16(data, p + 28));
        let extra_len = usize::from(rd16(data, p + 30));
        let comment_len = usize::from(rd16(data, p + 32));
        if p + 46 + name_len > e {
            set_error(&[b"a name runs past the central directory"]);
            return None;
        }
        out.push(Entry {
            name: &data[p + 46..p + 46 + name_len],
            flags: rd16(data, p + 8),
            method: rd16(data, p + 10),
            mtime: rd16(data, p + 12),
            mdate: rd16(data, p + 14),
            crc: rd32(data, p + 16),
            csize: rd32(data, p + 20),
            usize_: rd32(data, p + 24),
            local_offset: rd32(data, p + 42),
        });
        p += 46 + name_len + extra_len + comment_len;
    }
    Some(out)
}

fn quoted<'a>(before: &'a [u8], name: &'a [u8], after: &'a [u8]) -> [&'a [u8]; 3] {
    [before, name, after]
}

/// The bytes of an entry's compressed data inside `data`.
fn raw_data<'a>(data: &'a [u8], en: &Entry) -> Option<&'a [u8]> {
    let lo = usize::try_from(en.local_offset).ok()?;
    if lo + 30 > data.len() || rd32(data, lo) != SIG_LOCAL {
        set_error(&quoted(b"the local header of '", en.name, b"' is damaged"));
        return None;
    }
    let start = lo + 30 + usize::from(rd16(data, lo + 26)) + usize::from(rd16(data, lo + 28));
    let csize = usize::try_from(en.csize).ok()?;
    if start + csize > data.len() {
        set_error(&quoted(b"the data of '", en.name, b"' runs past the archive"));
        return None;
    }
    Some(&data[start..start + csize])
}

/// zlib's CRC-32 of `b`, as the Zig asks zlib for it. Every caller passes fewer than 2^32 bytes.
fn zcrc(b: &[u8]) -> u32 {
    let n = c_uint::try_from(b.len()).unwrap_or(c_uint::MAX);
    // SAFETY: b is n bytes (n is b.len(), which every caller keeps below 2^32), read by zlib during the call only.
    let c = unsafe { ffi::crc32(0, b.as_ptr(), n) };
    u32::try_from(c).unwrap_or(0)
}

/// The uncompressed bytes of an entry, CRC-checked.
fn entry_bytes(data: &[u8], en: &Entry) -> Option<Vec<u8>> {
    if en.flags & 1 != 0 {
        set_error(&quoted(b"'", en.name, b"' is encrypted"));
        return None;
    }
    let raw = raw_data(data, en)?;
    let size = usize::try_from(en.usize_).ok()?;
    let mut out = vec![0u8; size];
    if en.method == 0 {
        if raw.len() != size {
            set_error(&quoted(b"the stored size of '", en.name, b"' disagrees"));
            return None;
        }
        out.copy_from_slice(raw);
    } else if en.method == 8 {
        match inflate_into(raw, &mut out) {
            None => {
                set_error(&[b"inflate could not start"]);
                return None;
            }
            Some(false) => {
                set_error(&quoted(b"'", en.name, b"' does not inflate to its declared size"));
                return None;
            }
            Some(true) => {}
        }
    } else {
        let tail = format!("' uses compression method {}, which is not read", en.method);
        set_error(&[b"'", en.name, tail.as_bytes()]);
        return None;
    }
    if zcrc(&out) != en.crc {
        set_error(&quoted(b"the CRC of '", en.name, b"' does not match"));
        return None;
    }
    Some(out)
}

/// Inflates the raw DEFLATE stream `raw` into exactly `out`: false when it does not end there, None when inflate
/// could not start. Both lengths come from 32-bit fields of the archive.
fn inflate_into(raw: &[u8], out: &mut [u8]) -> Option<bool> {
    let (Ok(avail_in), Ok(avail_out)) = (c_uint::try_from(raw.len()), c_uint::try_from(out.len())) else {
        return Some(false);
    };
    let mut z = ffi::ZStream::zeroed();
    let size = c_int::try_from(std::mem::size_of::<ffi::ZStream>()).ok()?;
    // SAFETY: z is a zeroed z_stream (zlib's own allocator), the version and size are zlib's own.
    if unsafe { ffi::inflateInit2_(&raw mut z, -15, ffi::zlibVersion(), size) } != ffi::Z_OK {
        return None;
    }
    let mut one = [0u8; 1];
    z.next_in = raw.as_ptr();
    z.avail_in = avail_in;
    z.next_out = if out.is_empty() { one.as_mut_ptr() } else { out.as_mut_ptr() };
    z.avail_out = avail_out;
    // SAFETY: next_in and next_out point at avail_in and avail_out bytes that live through the call; zlib reads and
    // writes no further. inflateEnd frees what inflateInit2_ allocated.
    let (rc, total) = unsafe {
        let rc = ffi::inflate(&raw mut z, ffi::Z_FINISH);
        let total = z.total_out;
        ffi::inflateEnd(&raw mut z);
        (rc, total)
    };
    Some(rc == ffi::Z_STREAM_END && usize::try_from(total).ok() == Some(out.len()))
}

/// The bytes of the archive at `path`, or None with the error kept.
fn read_file(path: &[u8]) -> Option<Vec<u8>> {
    let fail = || {
        set_error(&[b"cannot read the archive: ", path]);
        None
    };
    let Ok(p) = std::str::from_utf8(path) else { return fail() };
    match fs::metadata(p) {
        Ok(m) if m.len() <= MAX_ARCHIVE => {}
        _ => return fail(),
    }
    match fs::read(p) {
        Ok(b) if u64::try_from(b.len()).is_ok_and(|n| n <= MAX_ARCHIVE) => Some(b),
        _ => fail(),
    }
}

fn find_entry<'a>(entries: &[Entry<'a>], name: &[u8]) -> Option<Entry<'a>> {
    entries.iter().find(|en| en.name == name).copied()
}

/// One entry to write: its name, and either new bytes or the raw record of an entry carried over from the old
/// archive (copied without recompressing).
struct Pending<'a> {
    name: &'a [u8],
    method: u16,
    crc: u32,
    csize: u32,
    usize_: u32,
    mtime: u16,
    mdate: u16,
    payload: std::borrow::Cow<'a, [u8]>, // compressed (or stored) bytes
}

/// The days since 1970-01-01 as (year, month 1-12, day 1-31) of the proleptic Gregorian calendar.
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    (y, m, d)
}

/// dosNow: the DOS time and date of now, UTC, as the Zig computes them (a time before 1980 counts as 1980).
fn dos_now() -> [u16; 2] {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let secs = now.max(315_532_800);
    let (y, m, d) = civil(secs / 86_400);
    let ds = secs % 86_400;
    let year = u16::try_from(y.saturating_sub(1980)).unwrap_or(u16::MAX);
    let month = u16::try_from(m).unwrap_or(0);
    let day = u16::try_from(d).unwrap_or(0);
    let date: u16 = (year << 9) | (month << 5) | day;
    let (h, mi, s) = (ds / 3600, (ds / 60) % 60, ds % 60);
    let time = u16::try_from((h << 11) | (mi << 5) | (s / 2)).unwrap_or(0);
    [time, date]
}

/// The raw DEFLATE of `src` at the default level; None when zlib could not.
fn deflate_bytes(src: &[u8]) -> Option<Vec<u8>> {
    let avail_in = c_uint::try_from(src.len()).ok()?;
    let mut z = ffi::ZStream::zeroed();
    let size = c_int::try_from(std::mem::size_of::<ffi::ZStream>()).ok()?;
    // SAFETY: z is a zeroed z_stream; the parameters are those the Zig passes; the version and size are zlib's.
    let rc = unsafe {
        ffi::deflateInit2_(
            &raw mut z,
            ffi::Z_DEFAULT_COMPRESSION,
            ffi::Z_DEFLATED,
            -15,
            8,
            ffi::Z_DEFAULT_STRATEGY,
            ffi::zlibVersion(),
            size,
        )
    };
    if rc != ffi::Z_OK {
        return None;
    }
    // SAFETY: z was initialized by deflateInit2_ just above.
    let bound = unsafe { ffi::deflateBound(&raw mut z, c_ulong::from(avail_in)) };
    let Some(cap) = usize::try_from(bound).ok().and_then(|b| b.checked_add(16)) else {
        // SAFETY: z was initialized by deflateInit2_; deflateEnd frees what it allocated.
        unsafe {
            ffi::deflateEnd(&raw mut z);
        }
        return None;
    };
    let mut out = vec![0u8; cap];
    let one = [0u8; 1];
    z.next_in = if src.is_empty() { one.as_ptr() } else { src.as_ptr() };
    z.avail_in = avail_in;
    z.next_out = out.as_mut_ptr();
    z.avail_out = c_uint::try_from(out.len()).unwrap_or(0);
    // SAFETY: next_in and next_out point at avail_in and avail_out bytes that live through the call; deflateEnd frees
    // what deflateInit2_ allocated.
    let (rc, total) = unsafe {
        let rc = ffi::deflate(&raw mut z, ffi::Z_FINISH);
        let total = z.total_out;
        ffi::deflateEnd(&raw mut z);
        (rc, total)
    };
    if rc != ffi::Z_STREAM_END {
        return None;
    }
    out.truncate(usize::try_from(total).ok()?);
    Some(out)
}

fn pending_from_bytes<'a>(name: &'a [u8], bytes: &'a [u8], when: [u16; 2]) -> Option<Pending<'a>> {
    let Some(n) = u32::try_from(bytes.len()).ok().filter(|&n| n <= 0xffff_fffe) else {
        set_error(&quoted(b"'", name, b"' is over 4 GiB (ZIP64 is not written)"));
        return None;
    };
    let crc = zcrc(bytes);
    if let Some(d) = deflate_bytes(bytes) {
        if d.len() < bytes.len() {
            let csize = u32::try_from(d.len()).ok()?;
            return Some(Pending {
                name,
                method: 8,
                crc,
                csize,
                usize_: n,
                mtime: when[0],
                mdate: when[1],
                payload: std::borrow::Cow::Owned(d),
            });
        }
    }
    Some(Pending {
        name,
        method: 0,
        crc,
        csize: n,
        usize_: n,
        mtime: when[0],
        mdate: when[1],
        payload: std::borrow::Cow::Borrowed(bytes),
    })
}

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// The archive of `items`; None when it is too large for classic ZIP.
fn serialize(items: &[Pending]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut offsets: Vec<u32> = Vec::with_capacity(items.len());
    for it in items {
        if out.len() > 0xffff_fff0 {
            return None;
        }
        offsets.push(u32::try_from(out.len()).ok()?);
        let name_len = u16::try_from(it.name.len()).ok()?;
        put32(&mut out, SIG_LOCAL);
        put16(&mut out, 20); // version needed: 2.0
        put16(&mut out, 0x0800); // UTF-8 names
        put16(&mut out, it.method);
        put16(&mut out, it.mtime);
        put16(&mut out, it.mdate);
        put32(&mut out, it.crc);
        put32(&mut out, it.csize);
        put32(&mut out, it.usize_);
        put16(&mut out, name_len);
        put16(&mut out, 0);
        out.extend_from_slice(it.name);
        out.extend_from_slice(&it.payload);
    }
    let cd_start = u32::try_from(out.len()).ok()?;
    for (it, off) in items.iter().zip(&offsets) {
        let name_len = u16::try_from(it.name.len()).ok()?;
        put32(&mut out, SIG_CENTRAL);
        put16(&mut out, 20); // made by: 2.0
        put16(&mut out, 20);
        put16(&mut out, 0x0800);
        put16(&mut out, it.method);
        put16(&mut out, it.mtime);
        put16(&mut out, it.mdate);
        put32(&mut out, it.crc);
        put32(&mut out, it.csize);
        put32(&mut out, it.usize_);
        put16(&mut out, name_len);
        put16(&mut out, 0); // extra
        put16(&mut out, 0); // comment
        put16(&mut out, 0); // disk
        put16(&mut out, 0); // internal attributes
        put32(&mut out, 0); // external attributes
        put32(&mut out, *off);
        out.extend_from_slice(it.name);
    }
    let cd_size = u32::try_from(out.len()).ok()?.checked_sub(cd_start)?;
    let count = u16::try_from(items.len()).ok()?;
    put32(&mut out, SIG_END);
    put16(&mut out, 0);
    put16(&mut out, 0);
    put16(&mut out, count);
    put16(&mut out, count);
    put32(&mut out, cd_size);
    put32(&mut out, cd_start);
    put16(&mut out, 0);
    Some(out)
}

/// std.fmt.parseInt(usize, s, 10), as Zig 0.15 reads it: an optional + or -, then decimal digits, `_` allowed
/// between them; a minus is taken only before a value of zero.
fn parse_size(s: &[u8]) -> Option<usize> {
    let (neg, digits) = match s.split_first() {
        None => return None,
        Some((b'+', rest)) => (false, rest),
        Some((b'-', rest)) => (true, rest),
        Some(_) => (false, s),
    };
    if digits.is_empty() || digits[0] == b'_' || digits[digits.len() - 1] == b'_' {
        return None;
    }
    let mut acc: usize = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = usize::from(c - b'0');
        if acc != 0 {
            acc = acc.checked_mul(10)?;
        } else if neg {
            if d != 0 {
                return None;
            }
            continue;
        }
        acc = acc.checked_add(d)?;
    }
    Some(acc)
}

/// std.mem.trim(u8, s, " ")
fn trim_spaces(s: &[u8]) -> &[u8] {
    let start = s.iter().position(|&b| b != b' ').unwrap_or(s.len());
    let end = s.iter().rposition(|&b| b != b' ').map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}

/// Where the entry of `sz` bytes that starts at `at` ends, None when that is past `len` bytes of data.
/// Proved for every input by Verus: verify/zip_bound (RUST-VERUS-01).
fn entry_end(at: usize, sz: usize, len: usize) -> Option<usize> {
    match at.checked_add(sz) {
        Some(end) if end <= len => Some(end),
        _ => None,
    }
}

/// Writes `path` from new entries (names "\n"-joined, sizes ","-joined, one blob). With `append` other than 0, the
/// entries already in `path` are kept first, and a new entry replaces an old one of the same name. 1 or 0.
pub fn write(path: &[u8], names_joined: &[u8], sizes_joined: &[u8], blob: &[u8], append: i64) -> i64 {
    clear_error();
    i64::from(write_archive(path, names_joined, sizes_joined, blob, append != 0))
}

fn write_archive(path: &[u8], names_joined: &[u8], sizes_joined: &[u8], blob: &[u8], append: bool) -> bool {
    // the new entries
    let mut new_names: Vec<&[u8]> = Vec::new();
    let mut new_bytes: Vec<&[u8]> = Vec::new();
    if !names_joined.is_empty() {
        let mut sizes = sizes_joined.split(|&b| b == b',');
        let mut at: usize = 0;
        for nm in names_joined.split(|&b| b == b'\n') {
            let Some(sz_txt) = sizes.next() else {
                set_error(&[b"fewer sizes than names"]);
                return false;
            };
            let Some(sz) = parse_size(trim_spaces(sz_txt)) else {
                set_error(&[b"a size is not a number: ", sz_txt]);
                return false;
            };
            if nm.is_empty() || nm.len() > 0xffff {
                set_error(&[b"an entry name is empty or too long"]);
                return false;
            }
            let Some(end) = entry_end(at, sz, blob.len()) else {
                set_error(&[b"the sizes run past the data"]);
                return false;
            };
            new_names.push(nm);
            new_bytes.push(&blob[at..end]);
            at = end;
        }
        if at != blob.len() {
            set_error(&[b"the sizes do not add up to the data"]);
            return false;
        }
    }

    // the old entries, carried over raw
    let old_data: Option<Vec<u8>> = if append && std::str::from_utf8(path).is_ok_and(|p| fs::metadata(p).is_ok()) {
        match read_file(path) {
            Some(d) => Some(d),
            None => return false,
        }
    } else {
        None
    };
    let mut items: Vec<Pending> = Vec::new();
    if let Some(od) = old_data.as_deref() {
        let Some(old) = parse(od) else { return false };
        for en in &old {
            if new_names.iter().any(|nm| *nm == en.name) {
                continue;
            }
            let Some(raw) = raw_data(od, en) else { return false };
            items.push(Pending {
                name: en.name,
                method: en.method,
                crc: en.crc,
                csize: en.csize,
                usize_: en.usize_,
                mtime: en.mtime,
                mdate: en.mdate,
                payload: std::borrow::Cow::Borrowed(raw),
            });
        }
    }

    let when = dos_now();
    for (nm, bytes) in new_names.iter().zip(&new_bytes) {
        let Some(p) = pending_from_bytes(nm, bytes, when) else { return false };
        items.push(p);
    }

    let Some(out) = serialize(&items) else {
        set_error(&[b"the archive is too large (ZIP64 is not written)"]);
        return false;
    };

    // write beside, then rename: a failed write leaves the old archive whole
    let Ok(p) = std::str::from_utf8(path) else {
        set_error(&[b"cannot write the archive: ", path]);
        return false;
    };
    let tmp = format!("{p}.part");
    let Ok(mut f) = fs::File::create(&tmp) else {
        set_error(&[b"cannot write the archive: ", path]);
        return false;
    };
    if f.write_all(&out).is_err() {
        drop(f);
        let _ = fs::remove_file(&tmp);
        set_error(&[b"cannot write the archive: ", path]);
        return false;
    }
    drop(f);
    if fs::rename(&tmp, p).is_err() {
        let _ = fs::remove_file(&tmp);
        set_error(&[b"cannot replace the archive: ", path]);
        return false;
    }
    true
}

/// An entry name that would be written outside the folder: absolute, on a drive, or with a ".." part.
fn leaves_folder(name: &[u8]) -> bool {
    if name.first().is_some_and(|&b| b == b'/' || b == b'\\') || name.get(1) == Some(&b':') {
        return true;
    }
    name.split(|&b| b == b'/' || b == b'\\').any(|part| part == b"..")
}

/// Writes every entry of `path` under `dir`; a name ending in "/" is a folder. The number of files written, or -1.
pub fn extract_all(path: &[u8], dir: &[u8]) -> i64 {
    clear_error();
    let Some(data) = read_file(path) else { return -1 };
    let Some(entries) = parse(&data) else { return -1 };
    if let Some(en) = entries.iter().find(|en| leaves_folder(en.name)) {
        set_error(&quoted(b"'", en.name, b"' would be written outside the folder"));
        return -1;
    }
    let target = match std::str::from_utf8(dir) {
        Ok(d) if fs::create_dir_all(d).is_ok() => Path::new(d).to_path_buf(),
        _ => {
            set_error(&[b"cannot make the folder: ", dir]);
            return -1;
        }
    };
    if !target.is_dir() {
        set_error(&[b"cannot open the folder: ", dir]);
        return -1;
    }
    let mut written: i64 = 0;
    for en in &entries {
        if let Some(folder) = en.name.strip_suffix(b"/") {
            let made = std::str::from_utf8(folder).is_ok_and(|f| fs::create_dir_all(target.join(f)).is_ok());
            if !made {
                set_error(&quoted(b"cannot make the folder of '", en.name, b"'"));
                return -1;
            }
            continue;
        }
        let Some(bytes) = entry_bytes(&data, en) else { return -1 };
        let Ok(name) = std::str::from_utf8(en.name) else {
            // the Zig fails on such a name where Windows first sees it: making its folder, or else creating the file
            if en.name.iter().any(|&b| b == b'/' || b == b'\\') {
                set_error(&quoted(b"cannot make the folder of '", en.name, b"'"));
            } else {
                set_error(&quoted(b"cannot write '", en.name, b"'"));
            }
            return -1;
        };
        let file = target.join(name);
        if let Some(parent) = Path::new(name).parent().filter(|p| !p.as_os_str().is_empty()) {
            if fs::create_dir_all(target.join(parent)).is_err() {
                set_error(&quoted(b"cannot make the folder of '", en.name, b"'"));
                return -1;
            }
        }
        if fs::write(&file, &bytes).is_err() {
            set_error(&quoted(b"cannot write '", en.name, b"'"));
            return -1;
        }
        written += 1;
    }
    written
}

/// The names of `path`'s entries, "\n"-joined; empty, with the error kept, when the archive cannot be read.
pub fn names(path: &[u8]) -> Vec<u8> {
    clear_error();
    let Some(data) = read_file(path) else { return Vec::new() };
    let Some(entries) = parse(&data) else { return Vec::new() };
    let mut out = Vec::new();
    for (k, en) in entries.iter().enumerate() {
        if k > 0 {
            out.push(b'\n');
        }
        out.extend_from_slice(en.name);
    }
    out
}

/// The bytes of the entry `name` of `path`; empty, with the error kept, when they cannot be read.
pub fn read(path: &[u8], name: &[u8]) -> Vec<u8> {
    clear_error();
    let Some(data) = read_file(path) else { return Vec::new() };
    let Some(entries) = parse(&data) else { return Vec::new() };
    let Some(en) = find_entry(&entries, name) else {
        set_error(&quoted(b"no entry named '", name, b"'"));
        return Vec::new();
    };
    entry_bytes(&data, &en).unwrap_or_default()
}

/// The CRC-32 stored for `name`, or -1.
pub fn crc(path: &[u8], name: &[u8]) -> i64 {
    clear_error();
    let Some(data) = read_file(path) else { return -1 };
    let Some(entries) = parse(&data) else { return -1 };
    let Some(en) = find_entry(&entries, name) else {
        set_error(&quoted(b"no entry named '", name, b"'"));
        return -1;
    };
    i64::from(en.crc)
}

#[cfg(test)]
mod tests {
    use super::entry_end;

    /// `entry_end` as a source file has it: its body, from the line after the signature's brace to the closing one.
    fn body(source: &str) -> String {
        let source = source.replace("\r\n", "\n");
        let at = source.find("\nfn entry_end(at: usize, sz: usize, len: usize) -> ").expect("the function is there");
        let rest = &source[at..];
        let from = rest.find("    match at").expect("its body starts with the match");
        let to = rest.find("\n}\n").expect("it closes");
        rest[from..to].to_string()
    }

    #[test]
    fn the_proof_is_of_this_code() {
        let shipped = body(include_str!("zip.rs"));
        assert_eq!(shipped, body(include_str!("../../verify/zip_bound/zip_bound.rs")));
        assert!(shipped.contains("checked_add"));
    }

    #[test]
    fn an_entry_ends_inside_the_data_or_nowhere() {
        assert_eq!(entry_end(0, 0, 0), Some(0));
        assert_eq!(entry_end(3, 4, 7), Some(7));
        assert_eq!(entry_end(3, 5, 7), None);
        assert_eq!(entry_end(1, usize::MAX, 7), None);
    }
}
