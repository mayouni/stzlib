//! A folder watched by a thread of its own: every 250 ms the thread lists the folder, compares each entry's
//! modification time and size with the last listing, and queues ADD, MOD and DEL events, which a poll drains. Ported
//! from `engine/src/fswatch.zig` and `ring_bridge_fswatch.zig` at stzlib 9f08c4dec, function for function.
//!
//! An event is `<kind>\t<name>\n`, the kind ADD, MOD or DEL and the name the entry's name inside the folder (WTF-8 on
//! Windows, as Zig's directory iterator writes it; the bytes the system holds elsewhere). As in Zig: the folder is
//! listed once at the start, so a file present then is not reported; a folder that cannot be opened lists nothing, and
//! its watcher reports nothing until it can be; within one listing the ADD and MOD events come in the listing's order,
//! then the DEL events; on Windows a sub-folder is not listed (Zig's `Dir.statFile` opens a file, and refuses a
//! folder); one last-error text serves the process, emptied by each start and by nothing else.
//!
//! Differences from the Zig column, recorded in batch 2's report:
//! * a listing compares names it owns: Zig's set of the names a listing saw keeps slices of the directory iterator's
//!   one name buffer, which the next entry overwrites, so on Windows a folder of two files or more reads as losing all
//!   but its last-listed file at every scan and finding them again at the next -- a DEL and an ADD every 250 ms;
//! * a poll answers every queued event: the Zig bridge copies at most 64 KB and empties the queue, losing the rest;
//! * the DEL events of one listing come in the order of the names' bytes (Zig: its hash map's order);
//! * stop wakes the thread, where Zig's thread sleeps out its 250 ms before it sees the stop;
//! * on Windows a path that is not UTF-8 names no folder (Zig opens a WTF-8 path with an unpaired surrogate).

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// How long the thread waits between two listings: fswatch.zig's poll_interval_ms.
const POLL_INTERVAL: Duration = Duration::from_millis(250);
/// fswatch.zig keeps 512 bytes of the last error.
const ERROR_CAP: usize = 512;

static LAST_ERROR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// A lock, taken back when a thread that held it panicked.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn set_error(msg: &str) {
    let mut e = lock(&LAST_ERROR);
    e.clear();
    e.extend_from_slice(&msg.as_bytes()[..msg.len().min(ERROR_CAP)]);
}

/// The last error: empty after a start that succeeded.
pub fn last_error() -> Vec<u8> {
    lock(&LAST_ERROR).clone()
}

/// What a listing keeps of one entry.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stat {
    mtime: Option<SystemTime>,
    size: u64,
}

/// The last listing: each name and what was read of it.
type Snapshot = BTreeMap<Vec<u8>, Stat>;

/// What the watcher and its thread share.
struct Shared {
    events: Mutex<Vec<u8>>,
    stopping: Mutex<bool>,
    wake: Condvar,
}

/// One watcher; its thread ends when the watcher is stopped (dropped).
pub struct Watcher {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        *lock(&self.shared.stopping) = true;
        self.shared.wake.notify_all();
        if let Some(t) = self.worker.take() {
            // a thread that panicked has ended all the same
            let _ = t.join();
        }
    }
}

/// A watcher of the folder `path` names; None, with the last error "empty path", for an empty path. A folder that
/// cannot be opened is watched all the same, as in Zig.
pub fn start(path: &[u8]) -> Option<Watcher> {
    lock(&LAST_ERROR).clear();
    if path.is_empty() {
        set_error("empty path");
        return None;
    }
    let folder = os_path(path);
    let mut snapshot = Snapshot::new();
    if let Some(f) = &folder {
        // a listing that fails part way keeps what it read, as Zig's snapshotInitial does
        let _ = snapshot_initial(f, &mut snapshot);
    }
    let shared = Arc::new(Shared { events: Mutex::new(Vec::new()), stopping: Mutex::new(false), wake: Condvar::new() });
    let theirs = Arc::clone(&shared);
    let spawned = std::thread::Builder::new()
        .name(String::from("stz_fswatch"))
        .spawn(move || watch(&theirs, folder.as_deref(), snapshot));
    let worker = match spawned {
        Ok(t) => Some(t),
        Err(_) => {
            set_error("thread spawn failed");
            None
        }
    };
    Some(Watcher { shared, worker })
}

/// Every event queued since the last poll, and the queue emptied; an empty text for no watcher.
pub fn poll(w: Option<&Watcher>) -> Vec<u8> {
    match w {
        Some(w) => std::mem::take(&mut *lock(&w.shared.events)),
        None => Vec::new(),
    }
}

/// The watcher's thread ends and the watcher is released; the null handle stops nothing.
pub fn stop(w: Option<Watcher>) {
    drop(w);
}

// ---- the thread -------------------------------------------------------------------------------------------------------

fn watch(shared: &Shared, folder: Option<&Path>, mut snapshot: Snapshot) {
    while rest(shared) {
        if let Some(f) = folder {
            // a listing that fails part way keeps the events it queued, as Zig's diffAndEmit does
            let _ = diff_and_emit(shared, f, &mut snapshot);
        }
    }
}

/// Waits out one interval: true when it passed, false when stop was asked before or during it.
fn rest(shared: &Shared) -> bool {
    let deadline = Instant::now() + POLL_INTERVAL;
    let mut stopping = lock(&shared.stopping);
    while !*stopping {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        stopping = match shared.wake.wait_timeout(stopping, left) {
            Ok((g, _)) => g,
            Err(p) => p.into_inner().0,
        };
    }
    false
}

fn snapshot_initial(folder: &Path, snapshot: &mut Snapshot) -> std::io::Result<()> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    for entry in entries {
        let name = entry?.file_name();
        let Some(stat) = stat_file(folder, &name) else {
            continue;
        };
        snapshot.insert(name_bytes(&name), stat);
    }
    Ok(())
}

fn diff_and_emit(shared: &Shared, folder: &Path, snapshot: &mut Snapshot) -> std::io::Result<()> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    for entry in entries {
        let name = entry?.file_name();
        let Some(stat) = stat_file(folder, &name) else {
            continue;
        };
        let key = name_bytes(&name);
        match snapshot.get_mut(&key) {
            Some(old) => {
                if *old != stat {
                    emit(shared, b"MOD", &key);
                    *old = stat;
                }
            }
            None => {
                emit(shared, b"ADD", &key);
                snapshot.insert(key.clone(), stat);
            }
        }
        seen.insert(key);
    }
    let gone: Vec<Vec<u8>> = snapshot.keys().filter(|k| !seen.contains(*k)).cloned().collect();
    for key in gone {
        emit(shared, b"DEL", &key);
        snapshot.remove(&key);
    }
    Ok(())
}

fn emit(shared: &Shared, kind: &[u8], name: &[u8]) {
    let mut q = lock(&shared.events);
    q.extend_from_slice(kind);
    q.push(b'\t');
    q.extend_from_slice(name);
    q.push(b'\n');
}

/// What Zig's `Dir.statFile` reads of one entry: its modification time and its size. None when it cannot be read --
/// and, on Windows, for a folder, which statFile opens as a file and refuses.
fn stat_file(folder: &Path, name: &OsStr) -> Option<Stat> {
    let m = std::fs::metadata(folder.join(name)).ok()?;
    if cfg!(windows) && m.is_dir() {
        return None;
    }
    Some(Stat { mtime: m.modified().ok(), size: m.len() })
}

// ---- names and paths as bytes -----------------------------------------------------------------------------------------

/// The folder a path's bytes name: any bytes on Unix, as Zig takes them; UTF-8 on Windows, None otherwise.
#[cfg(unix)]
fn os_path(path: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    Some(PathBuf::from(OsStr::from_bytes(path)))
}

#[cfg(not(unix))]
fn os_path(path: &[u8]) -> Option<PathBuf> {
    std::str::from_utf8(path).ok().map(PathBuf::from)
}

/// An entry's name as Zig's iterator gives it: the bytes on Unix.
#[cfg(unix)]
fn name_bytes(name: &OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    name.as_bytes().to_vec()
}

/// An entry's name as Zig's iterator gives it on Windows: WTF-8, its UTF-16 written as UTF-8, an unpaired surrogate in
/// three bytes (std.unicode.wtf16LeToWtf8).
#[cfg(windows)]
fn name_bytes(name: &OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    if let Some(s) = name.to_str() {
        return s.as_bytes().to_vec();
    }
    let mut out = Vec::new();
    for c in char::decode_utf16(name.encode_wide()) {
        match c {
            Ok(ch) => {
                let mut b = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
            }
            Err(e) => {
                let [hi, lo] = e.unpaired_surrogate().to_be_bytes();
                out.push(0xE0 | (hi >> 4));
                out.push(0x80 | ((hi & 0x0F) << 2) | (lo >> 6));
                out.push(0x80 | (lo & 0x3F));
            }
        }
    }
    out
}

#[cfg(not(any(unix, windows)))]
fn name_bytes(name: &OsStr) -> Vec<u8> {
    name.as_encoded_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The events of `w` until `want` is among them, polled every 20 ms for at most 5 s.
    fn gather(w: &Watcher, want: &[u8]) -> Vec<u8> {
        let mut all = Vec::new();
        for _ in 0..250 {
            all.extend(poll(Some(w)));
            if all.windows(want.len()).any(|x| x == want) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        all
    }

    #[test]
    fn reports_add_mod_del_and_keeps_still_files_quiet() {
        let work = std::env::temp_dir().join(format!("stz_fswatch_test_{}", std::process::id()));
        let dir = work.join("w");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("p.txt"), b"present").unwrap();
        std::fs::write(dir.join("q.txt"), b"present too").unwrap();
        let w = start(dir.to_str().unwrap().as_bytes()).unwrap();
        assert!(last_error().is_empty());
        // written beside the folder and moved in whole, so no scan finds it half written
        std::fs::write(work.join("a.txt"), b"one").unwrap();
        std::fs::rename(work.join("a.txt"), dir.join("a.txt")).unwrap();
        assert_eq!(gather(&w, b"ADD\ta.txt\n"), b"ADD\ta.txt\n");
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(poll(Some(&w)), b"", "two still files and one added stay quiet");
        std::fs::write(dir.join("a.txt"), b"one two three").unwrap();
        assert!(gather(&w, b"MOD\ta.txt\n").starts_with(b"MOD\ta.txt\n"));
        std::fs::remove_file(dir.join("a.txt")).unwrap();
        assert!(gather(&w, b"DEL\ta.txt\n").ends_with(b"DEL\ta.txt\n"));
        stop(Some(w));
        assert!(start(b"").is_none());
        assert_eq!(last_error(), b"empty path");
        std::fs::remove_dir_all(&work).unwrap();
    }
}
