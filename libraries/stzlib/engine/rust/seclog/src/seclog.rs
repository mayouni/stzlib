//! The security event ledger (incident analysis I1): engine/src/seclog.zig and ring_bridge_seclog.zig, ported
//! function by function. A bounded ring of canonical lines, each carrying
//!
//!     digest[i] = sha256( digest[i-1] || "|" || canonical[i] )
//!
//! computed HERE, never handed in, so an edit to any entry breaks every digest after it. A refused or failed line
//! spends a budget per kind (SECURITY-LEDGERFLOOD-01); a durable log (HaroBase rung 2) takes every line through, in
//! the same lock; one ledger can be the process's current one, which the engine door writes to.
//!
//! A ledger crosses as a handle in Haro's one table. Its object is shared (an Arc), so the process's current ledger
//! and its handle are one ledger, and `current` answers the id the ledger was created under, as the Zig keeps its
//! `ring_id`. seclog.zig's file-level `g_current` and the door's record count are static Mutexes here.
//!
//! Where it is not the Zig: a line longer than 512 bytes is cut to 512, as there; a severity past 255, a fraction or
//! a negative one is refused, where the Zig's conversion stopped the host or truncated; a budget past u32 is refused
//! (the Zig stopped the host). A path of more than 1,023 bytes is attached, where the Zig's buffer answered "cannot
//! open".

use crate::durable::{self, Store};
use crate::sha256;
use std::sync::{Arc, Mutex, MutexGuard};

const CANON_MAX: usize = 512;
const DIGEST_LEN: usize = 64;
const BUDGET_SLOTS: usize = 64;
const KIND_MAX: usize = 64;
const GENESIS: [u8; DIGEST_LEN] = [b'0'; DIGEST_LEN];

#[derive(Clone, Default)]
struct BudgetSlot {
    kind: Vec<u8>,
    start: f64,
    recorded: u32,
    suppressed: u32,
    used: bool,
}

struct Entry {
    canon: Vec<u8>,
    digest: [u8; DIGEST_LEN],
    wall: f64,
    sev: u8,
}

pub struct Inner {
    entries: Vec<Entry>,
    cap: usize,
    /// ever appended
    count: u64,
    /// the next slot written
    head: usize,
    /// the chain's head, which survives eviction
    head_digest: [u8; DIGEST_LEN],
    store: Option<Store>,
    durable_errors: u64,
    budget_max: u32,
    budget_window: f64,
    slots: Vec<BudgetSlot>,
    suppressed_total: u64,
}

/// One ledger: its state behind its lock, and the id of its handle in Haro's table (0 until one is minted).
pub struct Ledger {
    pub ring_id: Mutex<i64>,
    inner: Mutex<Inner>,
}

/// What a handle holds: the ledger, shared with the process's current one.
pub struct SecLog(pub Arc<Ledger>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Inner {
    fn size(&self) -> usize {
        if self.count < u64::try_from(self.cap).unwrap_or(u64::MAX) {
            usize::try_from(self.count).unwrap_or(self.cap)
        } else {
            self.cap
        }
    }

    fn phys(&self, i: usize) -> usize {
        if self.count < u64::try_from(self.cap).unwrap_or(u64::MAX) { i } else { (self.head + i) % self.cap }
    }

    /// The ring half of an append: the entry chained onto the head and kept in the window. Answers the new digest.
    fn append_mem(&mut self, canonical: &[u8], wall_ms: f64, sev: u8) -> [u8; DIGEST_LEN] {
        let cl = canonical.len().min(CANON_MAX);
        let line = &canonical[..cl];
        let d = chain_digest(&self.head_digest, line);
        let e = Entry { canon: line.to_vec(), digest: d, wall: wall_ms, sev };
        let h = self.head;
        if h < self.entries.len() {
            self.entries[h] = e;
        } else {
            self.entries.push(e);
        }
        self.head_digest = d;
        self.head = (self.head + 1) % self.cap;
        self.count += 1;
        d
    }

    /// One entry into the ring and, when attached, the durable log.
    fn write_entry(&mut self, canonical: &[u8], wall_ms: f64, sev: u8) {
        let d = self.append_mem(canonical, wall_ms, sev);
        if let Some(st) = &self.store {
            if !durable::insert(st, self.count, wall_ms, sev, canonical, &d) {
                self.durable_errors += 1;
            }
        }
    }

    /// A line the ledger writes about itself: the same kind, outcome "observed", actor "ledger".
    fn write_note(&mut self, kind: &[u8], wall_ms: f64, reason: &str) {
        let mut c = Vec::with_capacity(CANON_MAX);
        c.extend_from_slice(kind);
        c.extend_from_slice(b"|warning|ledger|engine|record|0|budget:");
        c.extend_from_slice(kind);
        c.extend_from_slice(b"|engine|observed|");
        c.extend_from_slice(reason.as_bytes());
        c.push(b'|');
        c.extend_from_slice(whole(wall_ms).as_bytes());
        c.push(b'|');
        // seclog.zig formats the note into a buffer of 512 bytes and writes nothing when it does not fit
        if c.len() > CANON_MAX {
            return;
        }
        self.write_entry(&c, wall_ms, 1);
    }

    fn write_summary(&mut self, slot: usize, wall_ms: f64) {
        if self.slots[slot].suppressed == 0 {
            return;
        }
        let reason = format!(
            "{} further refusal(s) of this kind were counted, not recorded one by one (budget {} per {} ms)",
            self.slots[slot].suppressed,
            self.budget_max,
            whole(self.budget_window)
        );
        let kind = self.slots[slot].kind.clone();
        self.write_note(&kind, wall_ms, &reason);
    }

    fn slot_for(&mut self, kind: &[u8], wall_ms: f64) -> usize {
        let mut free: Option<usize> = None;
        let mut oldest: usize = 0;
        for (i, sl) in self.slots.iter().enumerate() {
            if sl.used && sl.kind == kind {
                return i;
            }
            if !sl.used && free.is_none() {
                free = Some(i);
            }
            if sl.used && sl.start < self.slots[oldest].start {
                oldest = i;
            }
        }
        let i = match free {
            Some(i) => i,
            None => {
                // every slot is taken: the oldest window closes now, with its count
                self.write_summary(oldest, wall_ms);
                oldest
            }
        };
        self.slots[i] = BudgetSlot { kind: kind.to_vec(), start: wall_ms, recorded: 0, suppressed: 0, used: true };
        i
    }
}

/// digest = sha256(prev_hex || "|" || canonical[..512])
fn chain_digest(prev: &[u8], canonical: &[u8]) -> [u8; DIGEST_LEN] {
    let cl = canonical.len().min(CANON_MAX);
    let mut buf = Vec::with_capacity(prev.len() + 1 + cl);
    buf.extend_from_slice(prev);
    buf.push(b'|');
    buf.extend_from_slice(&canonical[..cl]);
    sha256::hex(&buf)
}

/// A wall time as the Zig prints `@as(i64, @intFromFloat(x))`: the integer part.
fn whole(x: f64) -> String {
    match stz_seam::exact_i64(x.trunc()) {
        Some(i) => i.to_string(),
        None => format!("{:.0}", x.trunc()),
    }
}

/// Field i (0-based) of a pipe-separated line.
fn field(canonical: &[u8], i: usize) -> &[u8] {
    canonical.split(|c| *c == b'|').nth(i).unwrap_or(&[])
}

/// The kind, when this line spends the refusal budget.
fn budgeted_kind(canonical: &[u8]) -> Option<&[u8]> {
    let outcome = field(canonical, 8);
    if outcome != b"refused" && outcome != b"failed" {
        return None;
    }
    let k = field(canonical, 0);
    if k.is_empty() {
        return None;
    }
    Some(&k[..k.len().min(KIND_MAX)])
}

/// A new ledger of `cap` entries; None for a capacity of 0 or one the allocator cannot hold.
pub fn new_ledger(cap: usize) -> Option<Arc<Ledger>> {
    if cap < 1 {
        return None;
    }
    let mut entries: Vec<Entry> = Vec::new();
    entries.try_reserve_exact(cap).ok()?;
    Some(Arc::new(Ledger {
        ring_id: Mutex::new(0),
        inner: Mutex::new(Inner {
            entries,
            cap,
            count: 0,
            head: 0,
            head_digest: GENESIS,
            store: None,
            durable_errors: 0,
            budget_max: 64,
            budget_window: 60000.0,
            slots: vec![BudgetSlot::default(); BUDGET_SLOTS],
            suppressed_total: 0,
        }),
    }))
}

/// A severity as the Zig's `@intFromFloat` into a u8 holds it: 0 to 255.
fn severity(sev: u16) -> Result<u8, String> {
    u8::try_from(sev).map_err(|_| format!("the severity {sev} is past 255"))
}

impl Ledger {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    /// seclog_append: one line, spending the refusal budget when it is a refused or failed one.
    pub fn append(&self, canonical: &[u8], wall_ms: f64, sev: u8) {
        let mut s = self.inner();
        let line = &canonical[..canonical.len().min(CANON_MAX)];
        if s.budget_max > 0 {
            if let Some(kind) = budgeted_kind(line) {
                let sl = s.slot_for(kind, wall_ms);
                if wall_ms - s.slots[sl].start >= s.budget_window {
                    s.write_summary(sl, wall_ms);
                    let slot = &mut s.slots[sl];
                    slot.start = wall_ms;
                    slot.recorded = 0;
                    slot.suppressed = 0;
                }
                if s.slots[sl].recorded >= s.budget_max {
                    if s.slots[sl].suppressed == 0 {
                        let reason = format!(
                            "budget reached: further refusals of this kind are counted, not recorded, until the window ends ({} per {} ms)",
                            s.budget_max,
                            whole(s.budget_window)
                        );
                        s.write_note(kind, wall_ms, &reason);
                    }
                    s.slots[sl].suppressed += 1;
                    s.suppressed_total += 1;
                    return;
                }
                s.slots[sl].recorded += 1;
            }
        }
        s.write_entry(line, wall_ms, sev);
    }
}

// ---- the functions the seam names -------------------------------------------------------------------------------

pub fn append(s: Option<&SecLog>, canonical: &[u8], wall_ms: f64, sev: u16) -> Result<(), String> {
    let sev = severity(sev)?;
    if let Some(s) = s {
        s.0.append(canonical, wall_ms, sev);
    }
    Ok(())
}

/// The refusal budget: at most `max` lines of one refused kind per `window_ms`; 0 turns it off; a window below 1 is 1.
pub fn set_refusal_budget(s: Option<&SecLog>, max: u32, window_ms: f64) {
    let Some(s) = s else { return };
    let mut g = s.0.inner();
    g.budget_max = max;
    g.budget_window = if window_ms < 1.0 { 1.0 } else { window_ms };
}

pub fn budget_max(s: Option<&SecLog>) -> u32 {
    s.map_or(0, |s| s.0.inner().budget_max)
}

pub fn budget_window(s: Option<&SecLog>) -> f64 {
    s.map_or(0.0, |s| s.0.inner().budget_window)
}

pub fn suppressed(s: Option<&SecLog>) -> u64 {
    s.map_or(0, |s| s.0.inner().suppressed_total)
}

/// Closes every open window now: each kind with counted refusals gets its summary line.
pub fn flush_budget(s: Option<&SecLog>, wall_ms: f64) {
    let Some(s) = s else { return };
    let mut g = s.0.inner();
    for i in 0..BUDGET_SLOTS {
        if !g.slots[i].used {
            continue;
        }
        g.write_summary(i, wall_ms);
        g.slots[i].used = false;
    }
}

/// Attaches the durable log at `path`: the stored entries verified (>= 0) and replayed, or -seq of the first that
/// breaks the chain (nothing attached, the ledger left empty), -1,000,000,001 / -002 the file cannot be opened / read,
/// -1,000,000,003 already attached, -1,000,000,004 not empty; -1 for the null handle.
pub fn attach(s: Option<&SecLog>, path: &[u8]) -> i64 {
    let Some(s) = s else { return -1 };
    let mut g = s.0.inner();
    if g.store.is_some() {
        return -1_000_000_003;
    }
    if g.count != 0 {
        return -1_000_000_004;
    }
    let Some(conn) = durable::open(path) else { return durable::ERR_OPEN };
    let n = durable::walk(conn.raw(), |row| {
        let d = g.append_mem(row.canonical, row.wall_ms, row.severity);
        d.as_slice() == row.digest
    });
    if n < 0 {
        clear_mem(&mut g);
        return n;
    }
    let Some(store) = durable::into_store(conn) else {
        clear_mem(&mut g);
        return durable::ERR_SCHEMA;
    };
    g.store = Some(store);
    n
}

fn clear_mem(g: &mut Inner) {
    g.count = 0;
    g.head = 0;
    g.head_digest = GENESIS;
}

/// Re-verifies the whole stored history from genesis: 0 intact, the seq of the first broken entry, -1 not durable,
/// -2 unreadable.
pub fn verify_durable(s: Option<&SecLog>) -> i64 {
    let Some(s) = s else { return -1 };
    let g = s.0.inner();
    let Some(st) = &g.store else { return -1 };
    let mut prev = GENESIS;
    let n = durable::walk(st.db(), |row| {
        let d = chain_digest(&prev, row.canonical);
        if d.as_slice() != row.digest {
            return false;
        }
        prev = d;
        true
    });
    if n >= 0 {
        return 0;
    }
    if n <= durable::ERR_OPEN {
        return -2;
    }
    -n
}

/// The anchor (count, head digest) kept off the machine, checked against the stored chain: 0 it holds, -1 not durable,
/// -2 unreadable, -3 truncated, -4 diverged, > 0 the chain breaks at that entry.
pub fn verify_anchor(s: Option<&SecLog>, seq: i64, digest: &[u8]) -> i64 {
    let Some(s) = s else { return -1 };
    let g = s.0.inner();
    let Some(st) = &g.store else { return -1 };
    if seq < 1 {
        return -3;
    }
    let mut prev = GENESIS;
    let mut matched: i8 = 0;
    let n = durable::walk(st.db(), |row| {
        let d = chain_digest(&prev, row.canonical);
        if d.as_slice() != row.digest {
            return false;
        }
        prev = d;
        if row.seq == seq {
            matched = if row.digest == digest { 1 } else { -1 };
        }
        true
    });
    if n <= durable::ERR_OPEN {
        return -2;
    }
    if n < 0 {
        return -n;
    }
    match matched {
        0 => -3,
        m if m < 0 => -4,
        _ => 0,
    }
}

pub fn is_durable(s: Option<&SecLog>) -> i32 {
    match s {
        Some(s) if s.0.inner().store.is_some() => 1,
        _ => 0,
    }
}

pub fn durable_errors(s: Option<&SecLog>) -> u64 {
    s.map_or(0, |s| s.0.inner().durable_errors)
}

pub fn count(s: Option<&SecLog>) -> u64 {
    s.map_or(0, |s| s.0.inner().count)
}

pub fn capacity(s: Option<&SecLog>) -> usize {
    s.map_or(0, |s| s.0.inner().cap)
}

pub fn size(s: Option<&SecLog>) -> usize {
    s.map_or(0, |s| s.0.inner().size())
}

/// The physical slot of the 1-based entry i (oldest retained first), when it is held.
fn at(g: &Inner, i: i64) -> Option<usize> {
    let i = usize::try_from(i).ok()?;
    if i < 1 || i > g.size() {
        return None;
    }
    Some(g.phys(i - 1))
}

pub fn canonical_at(s: Option<&SecLog>, i: i64) -> Vec<u8> {
    let Some(s) = s else { return Vec::new() };
    let g = s.0.inner();
    at(&g, i).map(|p| g.entries[p].canon.clone()).unwrap_or_default()
}

pub fn digest_at(s: Option<&SecLog>, i: i64) -> Vec<u8> {
    let Some(s) = s else { return Vec::new() };
    let g = s.0.inner();
    at(&g, i).map(|p| g.entries[p].digest.to_vec()).unwrap_or_default()
}

pub fn head_digest(s: Option<&SecLog>) -> Vec<u8> {
    s.map(|s| s.0.inner().head_digest.to_vec()).unwrap_or_default()
}

pub fn wall_at(s: Option<&SecLog>, i: i64) -> f64 {
    let Some(s) = s else { return -1.0 };
    let g = s.0.inner();
    at(&g, i).map_or(-1.0, |p| g.entries[p].wall)
}

pub fn severity_at(s: Option<&SecLog>, i: i64) -> i64 {
    let Some(s) = s else { return -1 };
    let g = s.0.inner();
    at(&g, i).map_or(-1, |p| i64::from(g.entries[p].sev))
}

/// Recomputes the chain over the RETAINED window: the 1-based index of the first entry whose digest disagrees, or 0.
pub fn verify(s: Option<&SecLog>) -> i64 {
    let Some(s) = s else { return -1 };
    let g = s.0.inner();
    let n = g.size();
    if n < 2 {
        return 0;
    }
    for i in 1..n {
        let prev = &g.entries[g.phys(i - 1)];
        let cur = &g.entries[g.phys(i)];
        if chain_digest(&prev.digest, &cur.canon) != cur.digest {
            return i64::try_from(i + 1).unwrap_or(i64::MAX);
        }
    }
    0
}

/// Starts the chain again at genesis; a durable ledger cannot, and is left as it is.
pub fn reset(s: Option<&SecLog>) {
    let Some(s) = s else { return };
    let mut g = s.0.inner();
    if g.store.is_some() {
        return;
    }
    clear_mem(&mut g);
}

/// Releases the ledger: every copy of its id goes stale, and it stops being the process's current one.
pub fn destroy(s: Option<SecLog>) {
    let Some(s) = s else { return };
    let mut cur = current_slot();
    if cur.as_ref().is_some_and(|c| Arc::ptr_eq(c, &s.0)) {
        *cur = None;
    }
}

// ---- the process ledger (I2) ----------------------------------------------------------------------------------------

static CURRENT: Mutex<Option<Arc<Ledger>>> = Mutex::new(None);

pub fn current_slot() -> MutexGuard<'static, Option<Arc<Ledger>>> {
    lock(&CURRENT)
}

/// Makes the ledger the process's current one; the null handle clears it, as seclog_set_current(null) does.
pub fn set_current(s: Option<&SecLog>) {
    *current_slot() = s.map(|s| Arc::clone(&s.0));
}

pub fn clear_current() {
    *current_slot() = None;
}

pub fn has_current() -> i32 {
    if current_slot().is_some() { 1 } else { 0 }
}

/// Appends to whichever ledger is current; nothing when none is.
pub fn current_append(canonical: &[u8], wall_ms: f64, sev: u16) -> Result<(), String> {
    let sev = severity(sev)?;
    let cur = current_slot().clone();
    if let Some(l) = cur {
        l.append(canonical, wall_ms, sev);
    }
    Ok(())
}

// ---- the engine door's half that lives here (SECURITY-R18b) ----------------------------------------------------------

static DOOR_RECORDS: Mutex<u64> = Mutex::new(0);

pub fn door_records() -> u64 {
    *lock(&DOOR_RECORDS)
}

/// A field of a door line, its pipes turned to slashes.
fn no_pipe(out: &mut Vec<u8>, field: &[u8]) {
    out.extend(field.iter().map(|c| if *c == b'|' { b'/' } else { *c }));
}

/// Writes one observed fact into the process ledger, opening a ledger of 4,096 entries when none is current. The line
/// is the one stzSecurityEvent.CanonicalString writes for an observed fact:
/// kind|info|actor|||0|subject|origin|observed|what|wall|
pub fn door_fact(kind: &[u8], actor: &[u8], subject: &[u8], origin: &[u8], what: &[u8]) -> bool {
    let ledger = {
        let mut cur = current_slot();
        match cur.as_ref() {
            Some(l) => Arc::clone(l),
            None => {
                let Some(l) = new_ledger(4096) else { return false };
                *cur = Some(Arc::clone(&l));
                l
            }
        }
    };
    let wall = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0);
    let mut line = Vec::new();
    no_pipe(&mut line, kind);
    line.extend_from_slice(b"|info|");
    no_pipe(&mut line, actor);
    line.extend_from_slice(b"|||0|");
    no_pipe(&mut line, subject);
    line.push(b'|');
    no_pipe(&mut line, origin);
    line.extend_from_slice(b"|observed|");
    no_pipe(&mut line, what);
    line.extend_from_slice(format!("|{wall}|").as_bytes());
    let wall_ms = stz_seam_wall(wall);
    ledger.append(&line, wall_ms, 0);
    *lock(&DOOR_RECORDS) += 1;
    true
}

/// A wall time in milliseconds as the double the Zig passes (@floatFromInt): exact for every time this century.
fn stz_seam_wall(ms: i64) -> f64 {
    let hi = i32::try_from(ms >> 32).unwrap_or(0);
    let lo = u32::try_from(ms & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn led(cap: usize) -> SecLog {
        SecLog(new_ledger(cap).unwrap())
    }

    #[test]
    fn appends_chain_and_evict() {
        let s = led(2);
        let o = Some(&s);
        append(o, b"one", 1.0, 0).unwrap();
        append(o, b"two", 2.0, 0).unwrap();
        append(o, b"three", 3.0, 0).unwrap();
        assert_eq!(count(o), 3);
        assert_eq!(size(o), 2);
        assert_eq!(canonical_at(o, 1), b"two");
        assert_eq!(verify(o), 0);
    }

    #[test]
    fn the_durable_log_replays_and_refuses_an_edit() {
        let dir = std::env::temp_dir().join(format!("stz_seclog_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("ledger.db");
        let pb = p.to_str().unwrap().as_bytes();
        let s = led(8);
        assert_eq!(attach(Some(&s), pb), 0);
        for (i, l) in [&b"one"[..], b"two", b"three"].iter().enumerate() {
            append(Some(&s), l, f64::from(u32::try_from(i).unwrap() + 1), 0).unwrap();
        }
        assert_eq!(verify_durable(Some(&s)), 0);
        let d2 = digest_at(Some(&s), 2);
        assert_eq!(d2, b"962f1598d1abcc1da1f37b300d9cbea522521906b5abb78fa2e6ceff863f43e3");
        assert_eq!(verify_anchor(Some(&s), 2, &d2), 0);
        assert_eq!(verify_anchor(Some(&s), 4, &d2), -3);
        assert_eq!(verify_anchor(Some(&s), 3, &d2), -4);
        assert_eq!(attach(Some(&s), pb), -1_000_000_003);
        destroy(Some(s));
        let s2 = led(8);
        assert_eq!(attach(Some(&s2), pb), 3);
        assert_eq!(head_digest(Some(&s2)), b"46206c07b59cfb1a52eb0e68468571bebce7a53175c0646d7dc08f915d12254b");
        destroy(Some(s2));
        let mut data = std::fs::read(&p).unwrap();
        let at = data.windows(3).position(|w| w == b"two").unwrap();
        data[at + 2] = b'X';
        std::fs::write(&p, &data).unwrap();
        let s3 = led(8);
        assert_eq!(attach(Some(&s3), pb), -2);
        assert_eq!(count(Some(&s3)), 0);
        destroy(Some(s3));
        let s4 = led(8);
        assert_eq!(attach(Some(&s4), dir.to_str().unwrap().as_bytes()), -1_000_000_001);
        destroy(Some(s4));
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_flood_is_budgeted() {
        let s = led(64);
        let o = Some(&s);
        set_refusal_budget(o, 8, 60000.0);
        let real = b"secret.reveal.refused|error|intruder||||secret:db||refused|real|1000|";
        append(o, real, 1000.0, 2).unwrap();
        for _ in 0..1000 {
            append(o, b"webhook.signature.forged|error|hub||||body||refused|forged|1001|", 1001.0, 2).unwrap();
        }
        assert_eq!(count(o), 10);
        assert_eq!(suppressed(o), 992);
        append(o, b"webhook.signature.forged|error|hub||||body||refused|forged|70000|", 70000.0, 2).unwrap();
        assert_eq!(count(o), 12);
        let m = canonical_at(o, 11);
        assert!(String::from_utf8(m).unwrap().contains("992 further"));
        assert_eq!(verify(o), 0);
    }
}
