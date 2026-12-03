//! The credential broker (RADAR-OPENSHELL-CREDBROKER-01), ported from `engine/src/cred_broker.zig` at stzlib 9f08c4dec:
//! the runtime half of PRINCIPAL-SECRETNAME-01.
//!
//! An outbound call NAMES a credential; the engine attaches its value. The value is read by the engine from where it
//! is held -- an environment variable or a file -- and never crosses into Haro: no function answers it. A grant binds
//! one credential to one host and one header; the engine attaches it only to a request bound for that host, and masks
//! it out of the answer before the answer goes back. After the seal no grant can be added for the life of the
//! process; revoke stays open, because revoking only narrows.
//!
//! A request is refused, before anything is sent, when the grant is unknown or revoked; when the URL does not parse,
//! carries user:pass@, or its host is not the grant's; when the scheme is not https (plain http is allowed only to
//! 127.0.0.1 and [::1]); or when the caller's own headers already name the grant's header.
//!
//! Difference from the Zig column, recorded in the batch report: the value is held in this library's memory, wiped
//! when the grant is revoked; cred_broker.zig holds it in a secret cell of locked pages (secret_cell.zig, VirtualLock),
//! which the standard library cannot ask for.

use crate::uri;
use std::sync::{Mutex, MutexGuard};

pub const MAX_GRANTS: usize = 64;
const NAME_CAP: usize = 64;
const HOST_CAP: usize = 255;
const HEADER_CAP: usize = 64;
const PREFIX_CAP: usize = 32;
const VALUE_CAP: usize = 8192;

/// A held value: wiped when dropped.
struct Secret(Vec<u8>);

impl Drop for Secret {
    fn drop(&mut self) {
        for b in self.0.iter_mut() {
            *b = 0;
        }
        std::hint::black_box(&self.0);
    }
}

struct Grant {
    name: Vec<u8>,
    /// lower case
    host: Vec<u8>,
    header: Vec<u8>,
    prefix: Vec<u8>,
    secret: Secret,
    attached: u64,
    refused: u64,
}

struct Table {
    grants: Vec<Option<Grant>>,
    sealed: bool,
}

static TABLE: Mutex<Table> = Mutex::new(Table { grants: Vec::new(), sealed: false });

fn table() -> MutexGuard<'static, Table> {
    let mut t = TABLE.lock().unwrap_or_else(|p| p.into_inner());
    if t.grants.is_empty() {
        t.grants.resize_with(MAX_GRANTS, || None);
    }
    t
}

/// The answer of a grant: 1, or a negative code.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GrantError {
    Ok = 1,
    Sealed = -1,
    BadField = -2,
    NoSource = -3,
    BadValue = -4,
    Full = -5,
    Exists = -6,
}

pub fn grant_error_text(e: GrantError) -> &'static str {
    match e {
        GrantError::Ok => "granted",
        GrantError::Sealed => "the broker is sealed: no grant can be added in this process",
        GrantError::BadField => "a field is empty, too long, or holds a character a header cannot carry",
        GrantError::NoSource => "the source names nothing that could be read (env:NAME or file:PATH)",
        GrantError::BadValue => "the value read is empty, too long, or holds a line break",
        GrantError::Full => "the grant table is full",
        GrantError::Exists => "a grant of that name exists; revoke it first",
    }
}

fn valid_token(s: &[u8], cap: usize) -> bool {
    if s.is_empty() || s.len() > cap {
        return false;
    }
    s.iter().all(|&c| c > 32 && c < 127 && c != b':')
}

fn valid_prefix(s: &[u8]) -> bool {
    s.len() <= PREFIX_CAP && s.iter().all(|&c| (32..127).contains(&c))
}

fn find(t: &mut Table, name: &[u8]) -> Option<usize> {
    t.grants.iter().position(|g| g.as_ref().is_some_and(|g| g.name.eq_ignore_ascii_case(name)))
}

/// Reads a value from its source: "env:NAME" or "file:PATH", a file's trailing line breaks not part of it.
fn read_source(source: &[u8]) -> Option<Secret> {
    if let Some(n) = source.strip_prefix(b"env:") {
        if n.is_empty() {
            return None;
        }
        let name = std::str::from_utf8(n).ok()?;
        let v = std::env::var_os(name)?;
        return Some(Secret(v.into_encoded_bytes()));
    }
    if let Some(p) = source.strip_prefix(b"file:") {
        if p.is_empty() {
            return None;
        }
        let path = std::str::from_utf8(p).ok()?;
        let meta = std::fs::metadata(path).ok()?;
        // readFileAlloc's bound: a file past it is not read
        if meta.len() > u64::try_from(VALUE_CAP + 2).unwrap_or(u64::MAX) {
            return None;
        }
        let mut buf = Secret(std::fs::read(path).ok()?);
        if buf.0.len() > VALUE_CAP + 2 {
            return None;
        }
        while buf.0.last().is_some_and(|&c| c == b'\n' || c == b'\r') {
            let last = buf.0.len() - 1;
            buf.0[last] = 0;
            buf.0.truncate(last);
        }
        return Some(buf);
    }
    None
}

/// Grants a credential: read from source, attached as "header: prefix value" to requests bound for host.
pub fn grant(name: &[u8], source: &[u8], host: &[u8], header: &[u8], prefix: &[u8]) -> GrantError {
    if !valid_token(name, NAME_CAP) || !valid_token(header, HEADER_CAP) || !valid_prefix(prefix) {
        return GrantError::BadField;
    }
    if host.is_empty() || host.len() > HOST_CAP {
        return GrantError::BadField;
    }
    if host.iter().any(|&c| c <= 32 || c >= 127 || c == b'/' || c == b'@') {
        return GrantError::BadField;
    }
    {
        let mut t = table();
        if t.sealed {
            return GrantError::Sealed;
        }
        if find(&mut t, name).is_some() {
            return GrantError::Exists;
        }
    }
    let Some(v) = read_source(source) else { return GrantError::NoSource };
    if v.0.is_empty() || v.0.len() > VALUE_CAP {
        return GrantError::BadValue;
    }
    if v.0.iter().any(|&c| c == b'\n' || c == b'\r' || c == 0) {
        return GrantError::BadValue;
    }
    let mut t = table();
    if t.sealed {
        return GrantError::Sealed;
    }
    if find(&mut t, name).is_some() {
        return GrantError::Exists;
    }
    let Some(slot) = t.grants.iter_mut().find(|g| g.is_none()) else { return GrantError::Full };
    *slot = Some(Grant {
        name: name.to_vec(),
        host: host.to_ascii_lowercase(),
        header: header.to_vec(),
        prefix: prefix.to_vec(),
        secret: v,
        attached: 0,
        refused: 0,
    });
    GrantError::Ok
}

/// After it no grant can be added in this process. Answers true; a second seal changes nothing.
pub fn seal() -> bool {
    table().sealed = true;
    true
}

pub fn is_sealed() -> bool {
    table().sealed
}

/// Revokes a grant and wipes its value. Allowed after the seal. True when a grant of that name existed.
pub fn revoke(name: &[u8]) -> bool {
    let mut t = table();
    let Some(i) = find(&mut t, name) else { return false };
    t.grants[i] = None;
    true
}

pub fn count() -> usize {
    table().grants.iter().filter(|g| g.is_some()).count()
}

/// "name TAB host TAB header TAB attached TAB refused" lines, never a value.
pub fn describe() -> Vec<u8> {
    let t = table();
    let mut out = Vec::new();
    for g in t.grants.iter().flatten() {
        out.extend_from_slice(&g.name);
        out.push(b'\t');
        out.extend_from_slice(&g.host);
        out.push(b'\t');
        out.extend_from_slice(&g.header);
        out.extend_from_slice(format!("\t{}\t{}\n", g.attached, g.refused).as_bytes());
    }
    out
}

/// Why a request was refused.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Refusal {
    UnknownGrant,
    BadUrl,
    Userinfo,
    NotHttps,
    WrongHost,
    HeaderInjection,
}

pub fn refusal_text(r: Refusal) -> &'static str {
    match r {
        Refusal::UnknownGrant => "no grant of that name (unknown or revoked)",
        Refusal::BadUrl => "the URL does not parse",
        Refusal::Userinfo => "the URL carries credentials of its own (user@host)",
        Refusal::NotHttps => "the URL is not https (plain http only to 127.0.0.1 or [::1])",
        Refusal::WrongHost => "the URL's host is not the host the credential is granted for",
        Refusal::HeaderInjection => "the request's own headers already name the granted header",
    }
}

fn is_loopback(host: &[u8]) -> bool {
    host == b"127.0.0.1" || host == b"[::1]" || host == b"::1"
}

fn trim<'a>(s: &'a [u8], set: &[u8]) -> &'a [u8] {
    let start = s.iter().position(|c| !set.contains(c)).unwrap_or(s.len());
    let end = s.iter().rposition(|c| !set.contains(c)).map_or(start, |e| e + 1);
    &s[start..end]
}

fn headers_name(headers: &[u8], header: &[u8]) -> bool {
    for line0 in headers.split(|&c| c == b'\n') {
        let line = trim(line0, b" \t\r");
        let Some(colon) = line.iter().position(|&c| c == b':') else { continue };
        if trim(&line[..colon], b" \t").eq_ignore_ascii_case(header) {
            return true;
        }
    }
    false
}

/// Checks a request against a grant. Ok: the header block to send -- the caller's headers and the granted line --
/// and the URL's host. Err: the refusal, and the URL's host when it parsed (for the fact the bridge records).
pub fn prepare(name: &[u8], url: &[u8], headers: &[u8]) -> (Result<Vec<u8>, Refusal>, Vec<u8>) {
    let mut t = table();
    let Some(i) = find(&mut t, name) else { return (Err(Refusal::UnknownGrant), Vec::new()) };
    let Some(g) = t.grants[i].as_mut() else { return (Err(Refusal::UnknownGrant), Vec::new()) };
    let (r, host) = check(g, url, headers);
    if let Err(e) = r {
        g.refused += 1;
        return (Err(e), host);
    }
    let mut out = Vec::new();
    if !headers.is_empty() {
        out.extend_from_slice(headers);
        if headers.last() != Some(&b'\n') {
            out.push(b'\n');
        }
    }
    out.extend_from_slice(&g.header);
    out.extend_from_slice(b": ");
    out.extend_from_slice(&g.prefix);
    out.extend_from_slice(&g.secret.0);
    g.attached += 1;
    (Ok(out), host)
}

fn check(g: &Grant, url: &[u8], headers: &[u8]) -> (Result<(), Refusal>, Vec<u8>) {
    let Some(u) = uri::parse(url) else { return (Err(Refusal::BadUrl), Vec::new()) };
    let Some(host) = u.host.filter(|h| !h.is_empty()) else { return (Err(Refusal::BadUrl), Vec::new()) };
    let host_out = host.to_vec();
    if u.has_user {
        return (Err(Refusal::Userinfo), host_out);
    }
    if !u.scheme.eq_ignore_ascii_case(b"https") && !(u.scheme.eq_ignore_ascii_case(b"http") && is_loopback(host)) {
        return (Err(Refusal::NotHttps), host_out);
    }
    if !host.eq_ignore_ascii_case(&g.host) {
        return (Err(Refusal::WrongHost), host_out);
    }
    if headers_name(headers, &g.header) {
        return (Err(Refusal::HeaderInjection), host_out);
    }
    (Ok(()), host_out)
}

/// Overwrites every occurrence of the grant's value in buf with '*', in place. Answers how many it masked.
pub fn mask(name: &[u8], buf: &mut [u8]) -> usize {
    let mut t = table();
    let Some(i) = find(&mut t, name) else { return 0 };
    let Some(g) = t.grants[i].as_ref() else { return 0 };
    let v = &g.secret.0;
    if v.is_empty() || buf.len() < v.len() {
        return 0;
    }
    let mut n = 0;
    let mut i = 0;
    while i + v.len() <= buf.len() {
        if &buf[i..i + v.len()] == v.as_slice() {
            buf[i..i + v.len()].fill(b'*');
            n += 1;
            i += v.len();
        } else {
            i += 1;
        }
    }
    n
}
