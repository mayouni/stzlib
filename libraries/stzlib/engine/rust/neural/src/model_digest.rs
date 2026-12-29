//! Model digests: a model file is opened only once its SHA-256 is KNOWN (NEURAL-SPLIT-01, part A0).
//!
//! Ported from `engine/src/model_digest.zig` at stzlib 9f08c4dec. A model is opened only when its digest matches one
//! that was RECORDED for it, and the check runs before any parser sees a byte. The expected digest comes, in order,
//! from this process (a digest registered with `model_expect`, or by the GGUF export for a file this process wrote),
//! then from a `SHA256SUMS` file in the model's own folder (`<64 hex>  <name>`, the sha256sum format). No recorded
//! digest is a refusal, never a pass. A digest is cached per process against the file's path, size and modification
//! time. On Windows a path names the same file whatever the case of its letters and whichever separator it uses.
//!
//! The state is the Zig file's (its own mutex included): one static `Mutex`.
//!
//! Differences from the Zig column, each recorded in the part's report: a path is read as UTF-8, and a path that is
//! not UTF-8 or holds a zero byte is unreadable (Zig reads the path up to its first zero byte, so a path with one names
//! another file); `verify`, `last_hex` and `trust_written` are carried for the parts that load and write models.

use crate::sha256::{Sha256, hex};
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

pub const OK: i32 = 0;
pub const ERR_UNREADABLE: i32 = -1;
pub const ERR_MISMATCH: i32 = -2;
pub const ERR_UNKNOWN: i32 = -3;
/// the file is right, and there is no memory to hold it (NEURAL-NOMEMORY-01); -4 is part C's, a model an advisory shuts
pub const ERR_NO_MEMORY: i32 = -5;

const HEX: usize = 64;

struct Entry {
    path: Vec<u8>,
    hex: [u8; HEX],
}

struct Cached {
    path: Vec<u8>,
    size: u64,
    mtime: Option<SystemTime>,
    hex: [u8; HEX],
}

struct Digests {
    expected: Vec<Entry>,
    cache: Vec<Cached>,
    last_hex: Option<[u8; HEX]>,
}

static DIGESTS: Mutex<Digests> = Mutex::new(Digests { expected: Vec::new(), cache: Vec::new(), last_hex: None });

fn digests() -> MutexGuard<'static, Digests> {
    DIGESTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// On Windows, the same file whatever the case of its ASCII letters and whichever separator; elsewhere, the same bytes.
fn path_eql(a: &[u8], b: &[u8]) -> bool {
    if !cfg!(windows) {
        return a == b;
    }
    if a.len() != b.len() {
        return false;
    }
    let fold = |c: u8| if c == b'\\' { b'/' } else { c.to_ascii_lowercase() };
    a.iter().zip(b).all(|(&x, &y)| fold(x) == fold(y))
}

/// 64 hex characters, lower-cased; None for anything else.
fn norm_hex(src: &[u8]) -> Option<[u8; HEX]> {
    if src.len() != HEX || !src.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut out = [0u8; HEX];
    for (o, c) in out.iter_mut().zip(src) {
        *o = c.to_ascii_lowercase();
    }
    Some(out)
}

/// The path as the system takes it; None when it is not UTF-8 or holds a zero byte.
fn path_of(bytes: &[u8]) -> Option<&Path> {
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok().map(Path::new)
}

fn hex_array(text: &str) -> [u8; HEX] {
    let mut out = [0u8; HEX];
    out.copy_from_slice(&text.as_bytes()[..HEX]);
    out
}

/// The file's SHA-256 as 64 lowercase hex characters, from the cache when the path, size and time match.
fn digest_of(d: &mut Digests, path: &[u8]) -> Option<[u8; HEX]> {
    let p = path_of(path)?;
    let mut file = std::fs::File::open(p).ok()?;
    let meta = file.metadata().ok()?;
    if meta.is_dir() {
        return None;
    }
    let size = meta.len();
    let mtime = meta.modified().ok();
    for e in &d.cache {
        if path_eql(&e.path, path) && e.size == size && e.mtime == mtime {
            return Some(e.hex);
        }
    }
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let hexed = hex_array(&hex(&h.finish()));
    d.cache.push(Cached { path: path.to_vec(), size, mtime, hex: hexed });
    Some(hexed)
}

/// The recorded digest for `path`: from this process, else from SHA256SUMS in the file's folder.
fn expected_of(d: &Digests, path: &[u8]) -> Option<[u8; HEX]> {
    if let Some(e) = d.expected.iter().find(|e| path_eql(&e.path, path)) {
        return Some(e.hex);
    }
    let p = path_of(path)?;
    let dir = match p.parent() {
        Some(x) if !x.as_os_str().is_empty() => x,
        _ => Path::new("."),
    };
    let base = p.file_name()?.to_str()?.as_bytes();
    let sums = dir.join("SHA256SUMS");
    // readFileAlloc(.., 1 << 20): a list past 1 MiB is not read
    if std::fs::metadata(&sums).ok()?.len() > 1 << 20 {
        return None;
    }
    let text = std::fs::read(&sums).ok()?;
    for raw in text.split(|&c| c == b'\n') {
        let line = trim(raw, b" \t\r");
        if line.len() < HEX + 2 || line[0] == b'#' {
            continue;
        }
        let mut name = trim_left(&line[HEX..], b" \t");
        if let Some(rest) = name.strip_prefix(b"*") {
            name = rest; // the binary-mode marker
        }
        if !path_eql(name, base) {
            continue;
        }
        if let Some(h) = norm_hex(&line[..HEX]) {
            return Some(h);
        }
    }
    None
}

fn trim_left<'a>(s: &'a [u8], set: &[u8]) -> &'a [u8] {
    let start = s.iter().position(|c| !set.contains(c)).unwrap_or(s.len());
    &s[start..]
}

fn trim<'a>(s: &'a [u8], set: &[u8]) -> &'a [u8] {
    let s = trim_left(s, set);
    let end = s.iter().rposition(|c| !set.contains(c)).map_or(0, |e| e + 1);
    &s[..end]
}

/// Verifies `path` against its recorded digest: OK, or ERR_UNREADABLE, ERR_UNKNOWN, ERR_MISMATCH. For the parts that
/// load a model.
pub fn verify(path: &[u8]) -> i32 {
    let mut d = digests();
    let Some(got) = digest_of(&mut d, path) else {
        return ERR_UNREADABLE;
    };
    d.last_hex = Some(got);
    let Some(want) = expected_of(&d, path) else {
        return ERR_UNKNOWN;
    };
    if got == want { OK } else { ERR_MISMATCH }
}

/// The digest the last verify or digest computed: the loader keeps it as the model's identity.
pub fn last_hex() -> Option<[u8; HEX]> {
    digests().last_hex
}

/// stzenginemodelexpect(cPath, cHex) -> 1, or 0 when cHex is not 64 hex characters: the digest `path` must have, for
/// this process (a later call for the same file replaces it)
pub fn model_expect(path: &[u8], hex_text: &[u8]) -> i32 {
    let Some(h) = norm_hex(hex_text) else {
        return 0;
    };
    let mut d = digests();
    if let Some(e) = d.expected.iter_mut().find(|e| path_eql(&e.path, path)) {
        e.hex = h;
        return 1;
    }
    d.expected.push(Entry { path: path.to_vec(), hex: h });
    1
}

/// stzenginemodeldigest(cPath) -> the file's SHA-256 as 64 lowercase hex characters, "" when it cannot be read
pub fn model_digest(path: &[u8]) -> String {
    let mut d = digests();
    match digest_of(&mut d, path) {
        Some(h) => {
            d.last_hex = Some(h);
            String::from_utf8_lossy(&h).into_owned()
        }
        None => String::new(),
    }
}

/// A file this process has just written itself is trusted in this process (the GGUF export, part A1).
pub fn trust_written(path: &[u8]) {
    let h = model_digest(path);
    if h.len() == HEX {
        model_expect(path, h.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_unless_recorded_and_a_mismatch_is_refused() {
        let dir = std::env::temp_dir().join(format!("stz_neural_digest_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp folder");
        let file = dir.join("m.gguf");
        std::fs::write(&file, b"abc").expect("written");
        let path = file.to_str().expect("UTF-8").as_bytes().to_vec();
        assert_eq!(ERR_UNKNOWN, verify(&path));
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(good, model_digest(&path));
        std::fs::write(dir.join("SHA256SUMS"), format!("{good}  m.gguf\n")).expect("written");
        assert_eq!(OK, verify(&path));
        std::fs::write(dir.join("SHA256SUMS"), format!("{}  m.gguf\n", "0".repeat(64))).expect("written");
        assert_eq!(ERR_MISMATCH, verify(&path));
        assert_eq!(1, model_expect(&path, good.to_uppercase().as_bytes()));
        assert_eq!(OK, verify(&path));
        assert_eq!(0, model_expect(&path, b"abc"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_path_matches_across_case_and_separator_on_windows() {
        if cfg!(windows) {
            assert!(path_eql(b"C:/m/ocr\\x.gguf", b"c:\\M\\ocr/X.GGUF"));
            assert!(!path_eql(b"C:/m/ocr/x.gguf", b"C:/m/ocr/y.gguf"));
            assert!(!path_eql(b"C:/m/ocr/x.gguf", b"C:/m/ocr/x.gguf2"));
        }
    }
}
