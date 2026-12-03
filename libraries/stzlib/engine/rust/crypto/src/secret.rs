//! A secret held by the engine, never by a Haro text -- engine/src/secret_cell.zig (COMPASS-KERN-07), ported.
//!
//! A cell keeps its value in whole pages the engine owns, locked in RAM before the value is written (VirtualLock, or
//! mlock elsewhere); on Windows "is it locked" is asked of the operating system's own page table
//! (QueryWorkingSetEx). Release zeroes the pages and counts what the wipe left, before and after; equality visits the
//! whole secret whatever the candidate. A cell crosses as a handle in Haro's one table, so a copy of a released id is
//! refused, never read.
//!
//! The pages are the page-aligned run inside a heap buffer one page larger, which is std's allocator rather than the
//! Zig's page allocator: the locked pages hold the value and nothing else. The counters of secret_cell.zig's
//! file-level `var`s are a static Mutex here.

use std::sync::Mutex;
use std::time::Instant;

const PAGE: usize = 4096;

pub struct Cell {
    buf: Vec<u8>,
    off: usize,
    size: usize,
    len: usize,
    locked: bool,
}

struct Counters {
    live: usize,
    last_before: usize,
    last_after: usize,
}

static COUNTERS: Mutex<Counters> = Mutex::new(Counters { live: 0, last_before: 0, last_after: 0 });

fn counters() -> std::sync::MutexGuard<'static, Counters> {
    COUNTERS.lock().unwrap_or_else(|p| p.into_inner())
}

impl Cell {
    fn pages(&self) -> &[u8] {
        &self.buf[self.off..self.off + self.size]
    }

    fn pages_mut(&mut self) -> &mut [u8] {
        let (o, s) = (self.off, self.size);
        &mut self.buf[o..o + s]
    }

    pub fn value(&self) -> &[u8] {
        &self.pages()[..self.len]
    }

    /// Wipes the pages and unlocks them, once.
    fn wipe_and_unlock(&mut self) {
        let p = self.pages_mut();
        p.fill(0);
        std::hint::black_box(&*p);
        if self.locked {
            os::unlock(self.pages_mut());
            self.locked = false;
        }
    }
}

impl Drop for Cell {
    fn drop(&mut self) {
        self.wipe_and_unlock();
    }
}

/// A cell of whole pages for `n` bytes, locked before anything is written to it.
fn new_cell(n: usize) -> Cell {
    let size = n.max(1).div_ceil(PAGE) * PAGE;
    let buf = vec![0u8; size + PAGE];
    let off = buf.as_ptr().align_offset(PAGE);
    let mut c = Cell { buf, off, size, len: 0, locked: false };
    c.locked = os::lock(c.pages_mut());
    c
}

/// A cell holding a copy of `bytes`; the caller's own copy is the caller's to drop.
pub fn hold(bytes: &[u8]) -> Result<Cell, String> {
    let mut c = new_cell(bytes.len());
    c.pages_mut()[..bytes.len()].copy_from_slice(bytes);
    c.len = bytes.len();
    counters().live += 1;
    Ok(c)
}

/// A cell holding the environment variable's value; an unset variable (or a name that cannot be one) holds "".
pub fn hold_env(name: &[u8]) -> Result<Cell, String> {
    let value = std::str::from_utf8(name)
        .ok()
        .filter(|n| !n.is_empty() && !n.contains('=') && !n.contains('\0'))
        .and_then(std::env::var_os);
    match value {
        Some(v) => {
            let mut bytes = v.into_encoded_bytes();
            let c = hold(&bytes);
            bytes.fill(0);
            std::hint::black_box(&bytes);
            c
        }
        None => hold(b""),
    }
}

/// A cell holding a file's content (at most 1 MiB), surrounding spaces, tabs and line ends trimmed; refused when the
/// file cannot be read.
pub fn hold_file(path: &[u8]) -> Result<Cell, String> {
    let fail = || String::from("secret: the file source could not be read");
    let p = std::str::from_utf8(path).map_err(|_| fail())?;
    let mut data = read_capped(p, 1 << 20).ok_or_else(fail)?;
    let is_ws = |c: &u8| matches!(c, b' ' | b'\t' | b'\r' | b'\n');
    let start = data.iter().position(|c| !is_ws(c)).unwrap_or(data.len());
    let end = data.iter().rposition(|c| !is_ws(c)).map_or(start, |e| e + 1);
    let c = hold(&data[start..end.max(start)]);
    data.fill(0);
    std::hint::black_box(&data);
    c
}

/// The file's bytes, None when it cannot be read or passes `max` bytes (Zig's readFileAlloc answers FileTooBig).
fn read_capped(path: &str, max: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let f = std::fs::File::open(path).ok()?;
    let mut data = Vec::new();
    f.take(max + 1).read_to_end(&mut data).ok()?;
    if u64::try_from(data.len()).ok()? > max { None } else { Some(data) }
}

/// A cell holding `n` random bytes written as 2n lowercase hex characters, made inside the cell. n is 1 to 1024.
pub fn hold_random_hex(n: usize) -> Result<Cell, String> {
    if !(1..=1024).contains(&n) {
        return Err(String::from("secret: random size must be 1..1024 bytes"));
    }
    let mut c = new_cell(0);
    let need = n * 2;
    if need > c.size {
        return Err(String::from("secret: the engine could not allocate a cell"));
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    {
        let mut g = crate::mbed::rng().ok_or_else(|| String::from("secret: no random source"))?;
        let rng = g.as_mut().ok_or_else(|| String::from("secret: no random source"))?;
        let p = c.pages_mut();
        for i in 0..n {
            let mut b = [0u8; 1];
            if !rng.fill(&mut b) {
                return Err(String::from("secret: no random source"));
            }
            p[i * 2] = HEX[usize::from(b[0] >> 4)];
            p[i * 2 + 1] = HEX[usize::from(b[0] & 15)];
            b[0] = 0;
            std::hint::black_box(&b);
        }
    }
    c.len = need;
    counters().live += 1;
    Ok(c)
}

/// The value, as a text; "" for the null handle.
pub fn reveal(c: Option<&Cell>) -> Vec<u8> {
    c.map(|c| c.value().to_vec()).unwrap_or_default()
}

/// The bytes held; 0 for the null handle.
pub fn size(c: Option<&Cell>) -> usize {
    c.map_or(0, |c| c.len)
}

/// 1 when the candidate equals the secret, compared over the whole secret; 0 otherwise or for the null handle.
pub fn equals(c: Option<&Cell>, candidate: &[u8]) -> i32 {
    match c {
        Some(c) if ct_equal(c.value(), candidate) => 1,
        _ => 0,
    }
}

/// The same comparison for two texts.
pub fn secure_equals(a: &[u8], b: &[u8]) -> i32 {
    if ct_equal(a, b) { 1 } else { 0 }
}

/// Equality whose time depends on the secret's length only: every byte of the secret is visited whatever the
/// candidate holds, and no branch reads a byte of either side.
pub fn ct_equal(secret: &[u8], candidate: &[u8]) -> bool {
    let mut d: u8 = 0;
    for (i, s) in secret.iter().enumerate() {
        let b = if i < candidate.len() { candidate[i] } else { 0 };
        d |= s ^ b;
    }
    let d = std::hint::black_box(d);
    let same_len = u8::from(secret.len() == candidate.len());
    d == 0 && same_len == 1
}

/// 1 when every page of the cell is locked, 0 when one is not, -1 when the system cannot say.
pub fn os_says_locked(c: &Cell) -> i32 {
    os::says_locked(c.pages(), c.locked)
}

/// Wipes, counts what the wipe left, unlocks and frees: the bytes still non-zero after the wipe (0); a released or
/// null handle releases nothing and answers 0.
pub fn release(c: Option<Cell>) -> usize {
    let Some(mut c) = c else { return 0 };
    let before = count_non_zero(c.pages());
    c.pages_mut().fill(0);
    std::hint::black_box(c.pages());
    let after = count_non_zero(c.pages());
    c.wipe_and_unlock();
    drop(c);
    let mut k = counters();
    k.last_before = before;
    k.last_after = after;
    if k.live > 0 {
        k.live -= 1;
    }
    after
}

fn count_non_zero(buf: &[u8]) -> usize {
    std::hint::black_box(buf).iter().filter(|b| **b != 0).count()
}

pub fn last_residue_before() -> usize {
    counters().last_before
}

pub fn last_residue_after() -> usize {
    counters().last_after
}

pub fn live() -> usize {
    counters().live
}

/// Nanoseconds for n comparisons (the plain flag times the early-exit comparison instead).
fn time_compares(secret: &[u8], candidate: &[u8], n: usize, plain: bool) -> u64 {
    let t0 = Instant::now();
    let mut hits: usize = 0;
    for _ in 0..n {
        // the inputs pass through black_box each time, so no comparison is hoisted out of the loop
        let (sc, cd) = (std::hint::black_box(secret), std::hint::black_box(candidate));
        let eq = if plain { sc == cd } else { ct_equal(sc, cd) };
        hits += usize::from(eq);
        std::hint::black_box(hits);
    }
    u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// The median over `rounds` paired rounds (at most 1,001) of time(b) / time(a), `per` comparisons each; 0 for the
/// null handle, or when rounds or per is 0.
pub fn compare_ratio(c: Option<&Cell>, a: &[u8], b: &[u8], rounds: usize, per: usize, plain: f64) -> f64 {
    let Some(c) = c else { return 0.0 };
    if rounds < 1 || per < 1 {
        return 0.0;
    }
    let plain = plain == 1.0;
    let secret = c.value();
    let r = rounds.clamp(1, 1001);
    let mut ratios = Vec::with_capacity(r);
    for i in 0..r {
        // alternate which arm goes first, so neither always pays a cold cache
        let ta = if i & 1 == 0 { time_compares(secret, a, per, plain) } else { 0 };
        let tb = time_compares(secret, b, per, plain);
        let ta2 = if i & 1 == 1 { time_compares(secret, a, per, plain) } else { ta };
        ratios.push(as_f64(tb) / as_f64(ta2.max(1)));
    }
    ratios.sort_by(f64::total_cmp);
    ratios[r / 2]
}

/// A count of nanoseconds as a double: exact below 2^53 ns (104 days); rounded past it, as @floatFromInt rounds.
fn as_f64(x: u64) -> f64 {
    let hi = u32::try_from(x >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(x & 0xFFFF_FFFF).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

#[cfg(windows)]
mod os {
    use super::PAGE;
    use crate::ffi::os as win;
    use std::ffi::c_void;

    /// Windows lets a process lock only what fits in its minimum working set: a refused lock grows the minimum by the
    /// cell plus 64 pages, and tries once more.
    pub fn lock(buf: &mut [u8]) -> bool {
        let p: *mut c_void = buf.as_mut_ptr().cast();
        // SAFETY: p and len are the cell's own committed pages.
        if unsafe { win::VirtualLock(p, buf.len()) } != 0 {
            return true;
        }
        // SAFETY: the pseudo-handle of this process; it needs no closing.
        let proc_ = unsafe { win::GetCurrentProcess() };
        let mut lo: usize = 0;
        let mut hi: usize = 0;
        // SAFETY: proc_ is this process; lo and hi are written.
        if unsafe { win::GetProcessWorkingSetSize(proc_, &mut lo, &mut hi) } == 0 {
            return false;
        }
        let more = buf.len() + 64 * PAGE;
        let (Some(new_lo), Some(new_hi)) = (lo.checked_add(more), hi.max(lo.saturating_add(more)).checked_add(more))
        else {
            return false;
        };
        // SAFETY: proc_ is this process; the sizes are in bytes.
        if unsafe { win::SetProcessWorkingSetSize(proc_, new_lo, new_hi) } == 0 {
            return false;
        }
        // SAFETY: as for the first VirtualLock.
        unsafe { win::VirtualLock(p, buf.len()) != 0 }
    }

    pub fn unlock(buf: &mut [u8]) {
        // SAFETY: the cell's own pages, locked by `lock`.
        unsafe { win::VirtualUnlock(buf.as_mut_ptr().cast(), buf.len()) };
    }

    /// Bit 0 Valid and bit 22 Locked of PSAPI_WORKING_SET_EX_BLOCK, for every page.
    pub fn says_locked(pages: &[u8], _locked: bool) -> i32 {
        let mut off = 0;
        while off < pages.len() {
            let mut info = win::WsEx { va: pages[off..].as_ptr().cast_mut().cast(), attrs: 0 };
            let size = u32::try_from(std::mem::size_of::<win::WsEx>()).unwrap_or(16);
            // SAFETY: info is one PSAPI_WORKING_SET_EX_INFORMATION naming an address of this process; the call
            // fills its attributes.
            let ok = unsafe { win::K32QueryWorkingSetEx(win::GetCurrentProcess(), (&raw mut info).cast(), size) };
            if ok == 0 {
                return -1;
            }
            if info.attrs & 1 == 0 || (info.attrs >> 22) & 1 == 0 {
                return 0;
            }
            off += PAGE;
        }
        1
    }
}

#[cfg(not(windows))]
mod os {
    use crate::ffi::os as posix;

    pub fn lock(buf: &mut [u8]) -> bool {
        // SAFETY: the cell's own pages.
        unsafe { posix::mlock(buf.as_ptr().cast(), buf.len()) == 0 }
    }

    pub fn unlock(buf: &mut [u8]) {
        // SAFETY: the cell's own pages.
        unsafe { posix::munlock(buf.as_ptr().cast(), buf.len()) };
    }

    /// POSIX has no page table to ask: mlock's own answer.
    pub fn says_locked(_pages: &[u8], locked: bool) -> i32 {
        if locked { 1 } else { -1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_holds_compares_and_wipes() {
        let c = hold(b"invented-secret").unwrap();
        assert!(ct_equal(c.value(), b"invented-secret"));
        assert!(!ct_equal(c.value(), b"invented-secreT"));
        assert!(!ct_equal(c.value(), b"invented-secret-longer"));
        assert!(!ct_equal(c.value(), b"invented"));
        assert_eq!(release(Some(c)), 0);
        assert_eq!(last_residue_before(), 15);
        let r = hold_random_hex(32).unwrap();
        assert_eq!(r.value().len(), 64);
    }
}
