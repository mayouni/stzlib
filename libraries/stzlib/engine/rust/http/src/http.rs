//! The functions the library registers, as `ring_bridge_http.zig` and `http.zig` write them at stzlib 9f08c4dec: the
//! request verbs over the transport (client.rs), the last error, status and headers, the default timeouts, the
//! parallel GET, the pool counts, the DNS cache (dns.rs), the request-latency histogram, the verified download, and
//! the credential broker's bridge (broker.rs, with the engine door of seclog_door.rs).
//!
//! As in Zig, a request answers its body when its status is above 0 and an empty text otherwise; -1 is a transport
//! error, with its reason in the last error. Only request, requestwithtimeouts, requestex and requestbrokered set the
//! last status. Every request that reaches the transport records its latency, in whole milliseconds, and its outcome
//! for the host's outlier count; a request to an ejected host is refused before it is sent.
//!
//! A body past 4 MiB answers -2, one of a parallel GET past 2 MiB, and a parallel answer past 4 MiB is refused whole: the
//! Zig's buffers (HTTP-BODYLIMIT-01).
//!
//! Differences from the Zig column, recorded in the batch report: the last error and the broker's error are
//! kept whole (512 and 256 bytes in Zig); a download's URL and path have no length bound (8,192 and 4,090 bytes in
//! Zig); latencies are measured on the monotonic clock (http.zig reads the wall clock).

use crate::client::{self, Call, Fail};
use crate::{broker, dns, seclog_door, sha256, uri};
use std::io::Write;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use stz_histcore::Histogram;

/// http.zig's last error: set by every verb, read by StzEngineHttpLastError.
static LAST_ERROR: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// Default connect, request and idle timeouts in ms (the idle one is kept and not used, as in Zig).
static DEFAULTS: Mutex<[u32; 3]> = Mutex::new([5_000, 30_000, 60_000]);
/// ring_bridge_http.zig's last_request_status.
static LAST_REQUEST_STATUS: AtomicI32 = AtomicI32::new(0);
static LATENCY: OnceLock<Histogram> = OnceLock::new();
/// The last download's byte count and digest.
static DOWNLOAD: Mutex<(u64, String)> = Mutex::new((0, String::new()));
/// ring_bridge_http.zig's broker_err.
static BROKER_ERR: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The answer of a parallel GET past which there are no more URLs.
const MAX_PARALLEL: usize = 32;
const RECORD_SEP: u8 = 0x1E;
/// ring_bridge_http.zig's BODY_CAP: the most a request answers, and a whole parallel GET.
const BODY_CAP: usize = 4 * 1024 * 1024;
/// http.zig's PARALLEL_BODY_CAP: the most one page of a parallel GET answers.
const PARALLEL_BODY_CAP: usize = 2 * 1024 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn set_error(msg: &[u8]) {
    let mut e = lock(&LAST_ERROR);
    e.clear();
    e.extend_from_slice(msg);
}

fn defaults() -> [u32; 3] {
    *lock(&DEFAULTS)
}

fn latency() -> &'static Histogram {
    LATENCY.get_or_init(stz_histcore::create)
}

fn status_i32(s: i64) -> i32 {
    i32::try_from(s).unwrap_or(-1)
}

/// http.zig's doRequest: the request, its latency and its outcome recorded; (status, body). A body past `most` bytes
/// is -2.
#[allow(clippy::too_many_arguments)]
pub fn do_request(
    method: i32,
    url: &[u8],
    ct: &[u8],
    body: &[u8],
    headers: &[u8],
    connect_ms: u32,
    request_ms: u32,
    opts: &[u8],
    most: usize,
) -> (i32, Vec<u8>) {
    lock(&LAST_ERROR).clear();
    if url.is_empty() {
        set_error(b"empty URL");
        return (-1, Vec::new());
    }
    let host = uri::host_of(url).unwrap_or(b"");
    if !host.is_empty() && crate::outlier::should_eject(host) != 0 {
        set_error(b"host ejected by outlier detector");
        return (-1, Vec::new());
    }
    let t0 = Instant::now();
    let mut out: Vec<u8> = Vec::new();
    let mut sink = |piece: &[u8]| {
        out.extend_from_slice(piece);
        true
    };
    let call = Call { method, url, ct, body, headers, connect_ms, request_ms, opts, most, download: false };
    let r = client::perform(&call, &mut sink);
    let dt_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
    // exact below 2^53 ms, as Zig's @floatFromInt
    stz_histcore::record(latency(), dt_ms as f64);
    let status = match r {
        Ok(code) => {
            lock(&LAST_ERROR).clear();
            status_i32(code)
        }
        Err(Fail::Method) => {
            set_error(b"unsupported HTTP method code");
            -1
        }
        Err(Fail::Curl(reason)) => {
            let m = client::method_name(method).unwrap_or("request");
            set_error(format!("{m} failed: {reason}").as_bytes());
            -1
        }
        // curlcore.zig's status and words for a body past its limit
        Err(Fail::TooLarge) => {
            set_error(b"response body exceeds output buffer");
            -2
        }
        Err(Fail::Sink) => {
            set_error(b"request failed");
            -1
        }
    };
    if !host.is_empty() {
        crate::outlier::record(host, i32::from(status > 0), if status > 0 { dt_ms as f64 } else { 0.0 });
    }
    if status > 0 { (status, out) } else { (status, Vec::new()) }
}

fn body_if_ok(r: (i32, Vec<u8>)) -> Vec<u8> {
    if r.0 > 0 { r.1 } else { Vec::new() }
}

// ---- the verbs ---------------------------------------------------------------------------------------------------------------

pub fn get(url: &[u8]) -> Vec<u8> {
    let d = defaults();
    body_if_ok(do_request(0, url, b"", b"", b"", d[0], d[1], b"", BODY_CAP))
}

pub fn get_status(url: &[u8]) -> i32 {
    let d = defaults();
    do_request(0, url, b"", b"", b"", d[0], d[1], b"", BODY_CAP).0
}

pub fn post(url: &[u8], ct: &[u8], body: &[u8]) -> Vec<u8> {
    let d = defaults();
    let ct: &[u8] = if ct.is_empty() { b"application/octet-stream" } else { ct };
    body_if_ok(do_request(1, url, ct, body, b"", d[0], d[1], b"", BODY_CAP))
}

pub fn last_error() -> Vec<u8> {
    lock(&LAST_ERROR).clone()
}

pub fn request(method: i32, url: &[u8], headers: &[u8], ct: &[u8], body: &[u8]) -> Vec<u8> {
    let d = defaults();
    let r = do_request(method, url, ct, body, headers, d[0], d[1], b"", BODY_CAP);
    LAST_REQUEST_STATUS.store(r.0, Ordering::Relaxed);
    body_if_ok(r)
}

pub fn last_status() -> i32 {
    LAST_REQUEST_STATUS.load(Ordering::Relaxed)
}

/// Each 0 leaves that default unchanged.
pub fn set_default_timeouts(connect_ms: u32, request_ms: u32, idle_ms: u32) {
    let mut d = lock(&DEFAULTS);
    if connect_ms != 0 {
        d[0] = connect_ms;
    }
    if request_ms != 0 {
        d[1] = request_ms;
    }
    if idle_ms != 0 {
        d[2] = idle_ms;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn request_with_timeouts(
    method: i32,
    url: &[u8],
    headers: &[u8],
    ct: &[u8],
    body: &[u8],
    connect_ms: u32,
    request_ms: u32,
) -> Vec<u8> {
    request_ex(method, url, headers, ct, body, connect_ms, request_ms, b"")
}

#[allow(clippy::too_many_arguments)]
pub fn request_ex(
    method: i32,
    url: &[u8],
    headers: &[u8],
    ct: &[u8],
    body: &[u8],
    connect_ms: u32,
    request_ms: u32,
    opts: &[u8],
) -> Vec<u8> {
    let d = defaults();
    let cms = if connect_ms == 0 { d[0] } else { connect_ms };
    let rms = if request_ms == 0 { d[1] } else { request_ms };
    let r = do_request(method, url, ct, body, headers, cms, rms, opts, BODY_CAP);
    LAST_REQUEST_STATUS.store(r.0, Ordering::Relaxed);
    body_if_ok(r)
}

pub fn last_headers() -> Vec<u8> {
    client::last_headers()
}

pub fn last_version() -> i32 {
    client::last_http_version()
}

pub fn engine_version() -> String {
    format!("{} (stz_http: Rust std::net, HTTP/1.1 and HTTP/2 over TCP)", client::USER_AGENT)
}

// ---- the parallel GET --------------------------------------------------------------------------------------------------------

/// One thread per URL (one per line, empty lines skipped, at most 32), each a GET with the client's headers, options
/// and timeouts; the answers "<status>:<body>" each followed by the separator 30, in the order of the URLs.
pub fn parallel_get_ex(urls: &[u8], headers: &[u8], opts: &[u8], connect_ms: u32, request_ms: u32) -> Vec<u8> {
    lock(&LAST_ERROR).clear();
    if urls.is_empty() {
        set_error(b"empty URL list");
        return Vec::new();
    }
    let list: Vec<&[u8]> = urls.split(|&c| c == b'\n').filter(|l| !l.is_empty()).collect();
    if list.len() > MAX_PARALLEL {
        set_error(b"too many URLs (max 32)");
        return Vec::new();
    }
    if list.is_empty() {
        set_error(b"empty URL list");
        return Vec::new();
    }
    let d = defaults();
    let cms = if connect_ms == 0 { d[0] } else { connect_ms };
    let rms = if request_ms == 0 { d[1] } else { request_ms };
    let results: Vec<(i32, Vec<u8>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = list
            .iter()
            .map(|url| {
                std::thread::Builder::new().spawn_scoped(scope, move || {
                    do_request(0, url, b"", b"", headers, cms, rms, opts, PARALLEL_BODY_CAP)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| match h {
                Ok(h) => h.join().unwrap_or((-1, Vec::new())),
                Err(_) => (-1, Vec::new()),
            })
            .collect()
    });
    let mut out = Vec::new();
    for (status, body) in results {
        let said = format!("{status}:");
        if out.len() + said.len() + body.len() + 1 > BODY_CAP {
            set_error(b"parallel response exceeds output buffer");
            return Vec::new();
        }
        out.extend_from_slice(said.as_bytes());
        out.extend_from_slice(&body);
        out.push(RECORD_SEP);
    }
    out
}

// ---- pool counts, DNS cache, latency -------------------------------------------------------------------------------------

pub fn pool_stats() -> String {
    format!(
        "opens={}\treuses={}\tidle=0\tactive=0",
        client::OPENS.load(Ordering::Relaxed),
        client::REUSES.load(Ordering::Relaxed)
    )
}

/// Drops the idle connections; answers 0, as http_pool_shutdown does.
pub fn pool_shutdown() -> i32 {
    client::reset_pool();
    0
}

/// "ip:port" of the first address (cached), or "" when it does not resolve.
pub fn dns_resolve(host: &[u8], port: u16) -> String {
    match dns::lookup(host, port) {
        Ok(addr) => addr.to_string(),
        Err(()) => String::new(),
    }
}

pub fn dns_stats() -> String {
    format!("resolves={}\thits={}", dns::RESOLVES.load(Ordering::Relaxed), dns::HITS.load(Ordering::Relaxed))
}

pub fn dns_cache_clear() {
    dns::clear();
}

pub fn latency_percentile(p: f64) -> f64 {
    stz_histcore::percentile(latency(), p)
}

pub fn latency_count() -> u64 {
    stz_histcore::count(latency())
}

pub fn latency_reset() {
    stz_histcore::reset(latency());
}

// ---- the verified download -----------------------------------------------------------------------------------------------

const DL_OK: i64 = 1;
const DL_TRANSPORT: i64 = -1;
const DL_STATUS: i64 = -2;
const DL_MISMATCH: i64 = -3;
const DL_SIZE: i64 = -4;
const DL_FILE: i64 = -5;
const DL_NODIGEST: i64 = -6;

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// GET url into path, kept only when the body's SHA-256 is want_hex (and its length want_bytes, when not 0). The body
/// streams into <path>.part while its digest and length are computed; the file takes its name only when both are the
/// recorded ones, so nothing that failed a check is ever at path.
pub fn download_verified(url: &[u8], path: &[u8], hex: &[u8], want_bytes: u64, opts: &[u8]) -> i64 {
    let r = download(url, path, hex, want_bytes, opts);
    let (code, msg) = match r {
        Ok(()) => (DL_OK, String::new()),
        Err((code, msg)) => (code, msg),
    };
    set_error(msg.as_bytes());
    code
}

fn download(url: &[u8], path_b: &[u8], hex: &[u8], want_bytes: u64, opts: &[u8]) -> Result<(), (i64, String)> {
    *lock(&DOWNLOAD) = (0, String::new());
    let path = lossy(path_b);
    if hex.len() != 64 {
        return Err((
            DL_NODIGEST,
            format!("no recorded sha256 for {path}: a model is fetched only against the digest it must have"),
        ));
    }
    if !hex.iter().all(u8::is_ascii_hexdigit) {
        return Err((DL_NODIGEST, format!("the recorded sha256 for {path} is not 64 hex characters")));
    }
    let want = lossy(hex).to_ascii_lowercase();
    let part = format!("{path}.part");
    if let Some(dir) = std::path::Path::new(&path).parent() {
        if !dir.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(dir);
        }
    }
    let Ok(mut file) = std::fs::File::create(&part) else {
        return Err((DL_FILE, format!("cannot write {part}")));
    };
    let mut hash = sha256::Sha256::new();
    let mut n: u64 = 0;
    let mut too_big = false;
    let mut write_failed = false;
    let r = {
        let mut sink = |piece: &[u8]| {
            let total = u64::try_from(piece.len()).unwrap_or(u64::MAX);
            if want_bytes > 0 && n.saturating_add(total) > want_bytes {
                too_big = true;
                return false;
            }
            if file.write_all(piece).is_err() {
                write_failed = true;
                return false;
            }
            hash.update(piece);
            n += total;
            true
        };
        let call = Call {
            method: 0,
            url,
            ct: b"",
            body: b"",
            headers: b"",
            connect_ms: defaults()[0],
            request_ms: 0,
            opts,
            most: usize::MAX,
            download: true,
        };
        client::perform(&call, &mut sink)
    };
    lock(&DOWNLOAD).0 = n;
    let fail = |code: i64, msg: String| {
        let _ = std::fs::remove_file(&part);
        Err((code, msg))
    };
    if too_big {
        drop(file);
        return fail(DL_SIZE, format!("{path}: the body passed the recorded {want_bytes} bytes; nothing was kept"));
    }
    if write_failed {
        drop(file);
        return fail(DL_FILE, format!("{path}: writing {part} failed (disk full?); nothing was kept"));
    }
    let code = match r {
        Ok(code) => code,
        Err(Fail::Curl(reason)) => {
            drop(file);
            return fail(DL_TRANSPORT, format!("GET {} failed: {reason}", lossy(url)));
        }
        Err(_) => {
            drop(file);
            return fail(DL_TRANSPORT, format!("GET {} failed: transport error", lossy(url)));
        }
    };
    if !(200..=299).contains(&code) {
        drop(file);
        return fail(DL_STATUS, format!("GET {} answered HTTP {code}; nothing was kept", lossy(url)));
    }
    let got = sha256::hex(&hash.finish());
    lock(&DOWNLOAD).1 = got.clone();
    if want_bytes > 0 && n != want_bytes {
        drop(file);
        return fail(DL_SIZE, format!("{path}: {n} bytes arrived, not the recorded {want_bytes}; nothing was kept"));
    }
    if got != want {
        drop(file);
        return fail(DL_MISMATCH, format!("{path}: the body's sha256 is {got}, not the recorded {want}; nothing was kept"));
    }
    // Windows renames no open file
    drop(file);
    if std::fs::rename(&part, &path).is_err() {
        return fail(DL_FILE, format!("{part} was fetched and verified but could not be renamed to {path}"));
    }
    Ok(())
}

pub fn download_sha256() -> String {
    lock(&DOWNLOAD).1.clone()
}

pub fn download_bytes() -> u64 {
    lock(&DOWNLOAD).0
}

// ---- the credential broker's bridge --------------------------------------------------------------------------------------

fn broker_say(msg: &str) {
    let mut e = lock(&BROKER_ERR);
    e.clear();
    e.extend_from_slice(msg.as_bytes());
}

fn grant_code(e: broker::GrantError) -> i32 {
    match e {
        broker::GrantError::Ok => 1,
        broker::GrantError::Sealed => -1,
        broker::GrantError::BadField => -2,
        broker::GrantError::NoSource => -3,
        broker::GrantError::BadValue => -4,
        broker::GrantError::Full => -5,
        broker::GrantError::Exists => -6,
    }
}

/// Grants a credential: 1, or a negative code with its reason in the broker's last error.
pub fn broker_grant(name: &[u8], source: &[u8], host: &[u8], header: &[u8], prefix: &[u8]) -> i32 {
    let e = broker::grant(name, source, host, header, prefix);
    let text = broker::grant_error_text(e);
    broker_say(text);
    let kind: &[u8] = if e == broker::GrantError::Ok { b"secret.broker.granted" } else { b"secret.broker.refused" };
    seclog_door::record_fact(kind, b"stz_http", name, host, text.as_bytes());
    grant_code(e)
}

pub fn broker_seal() -> i32 {
    broker::seal();
    seclog_door::record_fact(b"secret.broker.sealed", b"stz_http", b"broker", b"", b"no grant can be added in this process");
    1
}

pub fn broker_is_sealed() -> i32 {
    i32::from(broker::is_sealed())
}

pub fn broker_revoke(name: &[u8]) -> i32 {
    let ok = broker::revoke(name);
    if ok {
        seclog_door::record_fact(b"secret.broker.revoked", b"stz_http", name, b"", b"value wiped");
    }
    i32::from(ok)
}

pub fn broker_count() -> usize {
    broker::count()
}

pub fn broker_describe() -> Vec<u8> {
    broker::describe()
}

pub fn broker_last_error() -> Vec<u8> {
    lock(&BROKER_ERR).clone()
}

/// A request that names a grant: the granted value attached, masked out of the body and the headers that come back.
/// A refusal sends nothing: the status is -3. Redirects are not followed.
#[allow(clippy::too_many_arguments)]
pub fn request_brokered(
    name: &[u8],
    method: i32,
    url: &[u8],
    headers: &[u8],
    ct: &[u8],
    body: &[u8],
    connect_ms: u32,
    request_ms: u32,
) -> Vec<u8> {
    let (prepared, host) = broker::prepare(name, url, headers);
    let mut hb = match prepared {
        Err(r) => {
            let text = broker::refusal_text(r);
            broker_say(text);
            seclog_door::record_fact(b"secret.broker.refused", b"stz_http", name, &host, text.as_bytes());
            LAST_REQUEST_STATUS.store(-3, Ordering::Relaxed);
            return Vec::new();
        }
        Ok(hb) => hb,
    };
    let shut = seclog_door::is_shut(b"fetch", &host).or_else(|| seclog_door::is_shut(b"secret", name));
    if let Some(advisory) = shut {
        hb.fill(0);
        broker_say("the door is shut by an advisory");
        seclog_door::record_fact(b"capability.refused", b"stz_http", name, &host, &advisory);
        LAST_REQUEST_STATUS.store(-3, Ordering::Relaxed);
        return Vec::new();
    }
    let (status, mut b) = do_request(method, url, ct, body, &hb, connect_ms, request_ms, b"followredirects=0", BODY_CAP);
    hb.fill(0);
    drop(hb);
    LAST_REQUEST_STATUS.store(status, Ordering::Relaxed);
    let masked = broker::mask(name, &mut b) + client::mask_headers(|h| broker::mask(name, h));
    broker_say(if masked > 0 { "attached; the value came back and was masked" } else { "attached" });
    let what = format!("status {status}, masked {masked}");
    seclog_door::record_fact(b"secret.broker.attached", b"stz_http", name, &host, what.as_bytes());
    b
}
