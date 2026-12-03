//! The DNS cache with time-to-live, ported from `engine/src/dns.zig` at stzlib 9f08c4dec. In this library it answers
//! only StzEngineDnsResolve, StzEngineDnsStats and StzEngineDnsCacheClear: the HTTP client resolves for itself, as
//! libcurl does in the Zig column, and never through this cache.
//!
//! A lookup keyed by "host|port" answers a fresh cached address without resolving (a hit); a miss or an expired entry
//! resolves, outside the lock, and stores the first address -- or, when the resolve fails, a negative entry, so a
//! broken resolver is not asked again at once. Positive entries live 60 s, negative ones 5 s.
//!
//! Differences from the Zig column, recorded in the batch report: the key is the whole "host|port" whatever the
//! host's length (dns.zig writes it into 320 bytes and, past them, keys by the host alone, so two ports of a long host
//! share an entry); entries expire on the monotonic clock (dns.zig reads the wall clock).

use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const POSITIVE_TTL_MS: u64 = 60_000;
const NEGATIVE_TTL_MS: u64 = 5_000;

struct Entry {
    /// None: a negative entry, a failed lookup
    addr: Option<SocketAddr>,
    expiry: Instant,
}

static CACHE: Mutex<Option<HashMap<Vec<u8>, Entry>>> = Mutex::new(None);

/// Real resolves, and lookups a fresh entry answered.
pub static RESOLVES: AtomicU64 = AtomicU64::new(0);
pub static HITS: AtomicU64 = AtomicU64::new(0);

fn cache() -> MutexGuard<'static, Option<HashMap<Vec<u8>, Entry>>> {
    CACHE.lock().unwrap_or_else(|p| p.into_inner())
}

fn key(host: &[u8], port: u16) -> Vec<u8> {
    let mut k = host.to_vec();
    k.push(b'|');
    k.extend_from_slice(port.to_string().as_bytes());
    k
}

/// The first address of `host`, from the cache when fresh; Err when the resolve fails (or failed, a moment ago).
pub fn lookup(host: &[u8], port: u16) -> Result<SocketAddr, ()> {
    let k = key(host, port);
    let now = Instant::now();
    {
        let mut c = cache();
        let map = c.get_or_insert_with(HashMap::new);
        if let Some(e) = map.get(&k) {
            if now < e.expiry {
                let addr = e.addr;
                drop(c);
                HITS.fetch_add(1, Ordering::Relaxed);
                return addr.ok_or(());
            }
        }
    }
    RESOLVES.fetch_add(1, Ordering::Relaxed);
    let resolved = std::str::from_utf8(host)
        .ok()
        .and_then(|h| (h, port).to_socket_addrs().ok())
        .and_then(|mut list| list.next());
    store(k, resolved);
    resolved.ok_or(())
}

fn store(k: Vec<u8>, addr: Option<SocketAddr>) {
    let ttl = if addr.is_some() { POSITIVE_TTL_MS } else { NEGATIVE_TTL_MS };
    let now = Instant::now();
    let expiry = now.checked_add(Duration::from_millis(ttl)).unwrap_or(now);
    let mut c = cache();
    c.get_or_insert_with(HashMap::new).insert(k, Entry { addr, expiry });
}

/// Drops every cached entry, positive and negative.
pub fn clear() {
    if let Some(map) = cache().as_mut() {
        map.clear();
    }
}
