//! The engine-side shut list (SECURITY-R18c): engine/src/door_shut.zig, ported. A row is a kind, a name and the
//! advisory that shut it; kinds and names compare with ASCII case ignored, and the name "*" covers every name of its
//! kind. The table is fixed at 256 rows: a shut that does not fit is refused, never dropped silently. door_shut.zig's
//! file-level table and lock are one static Mutex here.

use std::sync::{Mutex, MutexGuard};

pub const MAX_ROWS: usize = 256;
const KIND_CAP: usize = 16;
const NAME_CAP: usize = 192;
const ADV_CAP: usize = 64;

#[derive(Clone)]
struct Row {
    /// stored lowercased
    kind: Vec<u8>,
    /// stored lowercased
    name: Vec<u8>,
    adv: Vec<u8>,
}

static ROWS: Mutex<Vec<Option<Row>>> = Mutex::new(Vec::new());

fn rows() -> MutexGuard<'static, Vec<Option<Row>>> {
    let mut g = ROWS.lock().unwrap_or_else(|p| p.into_inner());
    if g.is_empty() {
        g.resize(MAX_ROWS, None);
    }
    g
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Shuts the door of a kind to a name (or "*") for an advisory; true when the row is in the list (a second shut of
/// the same row is a no-op, still true), false for an empty or oversized field or a full table.
pub fn shut(kind: &[u8], name: &[u8], advisory: &[u8]) -> i32 {
    if kind.is_empty() || kind.len() > KIND_CAP || name.is_empty() || name.len() > NAME_CAP {
        return 0;
    }
    if advisory.is_empty() || advisory.len() > ADV_CAP {
        return 0;
    }
    let mut g = rows();
    let mut free: Option<usize> = None;
    for (i, r) in g.iter().enumerate() {
        match r {
            None => {
                if free.is_none() {
                    free = Some(i);
                }
            }
            Some(r) => {
                if same(&r.kind, kind) && same(&r.name, name) && r.adv == advisory {
                    return 1;
                }
            }
        }
    }
    let Some(i) = free else { return 0 };
    g[i] = Some(Row { kind: kind.to_ascii_lowercase(), name: name.to_ascii_lowercase(), adv: advisory.to_vec() });
    1
}

/// Opens every door one advisory shut: how many rows it removed.
pub fn reopen(advisory: &[u8]) -> usize {
    let mut g = rows();
    let mut n = 0;
    for r in g.iter_mut() {
        if r.as_ref().is_some_and(|r| r.adv == advisory) {
            *r = None;
            n += 1;
        }
    }
    n
}

/// The advisory that shut the door of this kind to this name, at most `cap` bytes of it; None when the door is open.
pub fn query(kind: &[u8], name: &[u8], cap: usize) -> Option<Vec<u8>> {
    let g = rows();
    for r in g.iter().flatten() {
        if !same(&r.kind, kind) {
            continue;
        }
        if r.name.as_slice() != b"*" && !same(&r.name, name) {
            continue;
        }
        let n = r.adv.len().min(cap);
        return Some(r.adv[..n].to_vec());
    }
    None
}

/// The advisory, or "" when the door is open (StzEngineSecLogDoorIsShut).
pub fn is_shut(kind: &[u8], name: &[u8]) -> Vec<u8> {
    query(kind, name, ADV_CAP).unwrap_or_default()
}

/// The rows in the list.
pub fn count() -> usize {
    rows().iter().flatten().count()
}
