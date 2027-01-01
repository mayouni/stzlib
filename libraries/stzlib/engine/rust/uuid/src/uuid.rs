//! Version-4 UUIDs: drawn, checked, read and compared. Ported from `engine/src/uuid.zig` at stzlib 9f08c4dec, function
//! by function, with the bridge's conversions (`ring_bridge_uuid.zig`: a UUID answered as its 36 or 32 bytes).
//!
//! The 16 random bytes come from the operating system's cryptographic random source -- BCryptGenRandom with the
//! system's preferred generator on Windows, /dev/urandom elsewhere -- where uuid.zig draws them from Zig's
//! `std.crypto.random`, a generator seeded from the same source. Drawing can fail; a failure is refused, where Zig's
//! generator stops the host.

/// The digits a UUID is written in, lowercase as uuid.zig writes them.
const HEX: &[u8; 16] = b"0123456789abcdef";

/// The digits `is_valid` accepts, of either case.
const HEX_ANY_CASE: &[u8; 22] = b"0123456789abcdefABCDEF";

/// The nil UUID.
const NIL: &str = "00000000-0000-0000-0000-000000000000";

/// Fills `buf` from the operating system's cryptographic random source.
#[cfg(windows)]
fn os_random(buf: &mut [u8]) -> Result<(), String> {
    use std::ffi::c_void;
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(algorithm: *mut c_void, buffer: *mut u8, length: u32, flags: u32) -> i32;
    }
    // no algorithm handle: the system's preferred random generator
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let len = u32::try_from(buf.len()).map_err(|_| String::from("too many random bytes asked for at once"))?;
    // SAFETY: buffer and length name `buf`, owned and writable for the call; a null algorithm handle with this flag is
    // the documented way to ask for the system's generator.
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), len, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status == 0 {
        Ok(())
    } else {
        Err(format!("the system's random source failed (NTSTATUS {status:#010x})"))
    }
}

/// Fills `buf` from the host's cryptographic random source: in a page, the browser's.
#[cfg(target_arch = "wasm32")]
fn os_random(buf: &mut [u8]) -> Result<(), String> {
    #[link(wasm_import_module = "wasi_snapshot_preview1")]
    unsafe extern "C" {
        fn random_get(buffer: *mut u8, length: usize) -> i32;
    }
    // SAFETY: buffer and length name `buf`, owned and writable for the call.
    let status = unsafe { random_get(buf.as_mut_ptr(), buf.len()) };
    if status == 0 { Ok(()) } else { Err(format!("the host's random source failed (WASI errno {status})")) }
}

/// Fills `buf` from the operating system's cryptographic random source.
#[cfg(not(any(windows, target_arch = "wasm32")))]
fn os_random(buf: &mut [u8]) -> Result<(), String> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(buf))
        .map_err(|e| format!("the system's random source failed: {e}"))
}

/// 16 random bytes with the version (4) and the variant (binary 10) set, as uuid.zig sets them.
fn draw() -> Result<[u8; 16], String> {
    let mut bytes = [0u8; 16];
    os_random(&mut bytes)?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(bytes)
}

fn push_hex(out: &mut String, b: u8) {
    out.push(char::from(HEX[usize::from(b >> 4)]));
    out.push(char::from(HEX[usize::from(b & 0x0f)]));
}

/// A random version-4 UUID: 36 bytes, lowercase hex in groups of 8, 4, 4, 4 and 12 joined by dashes.
pub fn v4() -> Result<String, String> {
    let bytes = draw()?;
    let mut out = String::with_capacity(36);
    for (i, &b) in bytes.iter().enumerate() {
        if i == 4 || i == 6 || i == 8 || i == 10 {
            out.push('-');
        }
        push_hex(&mut out, b);
    }
    Ok(out)
}

/// A random version-4 UUID without its dashes: 32 lowercase hex digits.
pub fn v4_compact() -> Result<String, String> {
    let bytes = draw()?;
    let mut out = String::with_capacity(32);
    for &b in &bytes {
        push_hex(&mut out, b);
    }
    Ok(out)
}

/// 1 when `data` is a version-4 UUID of 36 bytes (hex digits of either case), 0 otherwise.
pub fn is_valid(data: &[u8]) -> i32 {
    if data.len() != 36 {
        return 0;
    }
    for (i, c) in data.iter().enumerate() {
        if i == 8 || i == 13 || i == 18 || i == 23 {
            if *c != b'-' {
                return 0;
            }
        } else if !HEX_ANY_CASE.contains(c) {
            return 0;
        }
    }
    if data[14] != b'4' {
        return 0;
    }
    let variant = data[19];
    if variant != b'8' && variant != b'9' && variant != b'a' && variant != b'b' && variant != b'A' && variant != b'B' {
        return 0;
    }
    1
}

/// The digit at byte 15 of any text of 15 bytes or more, or -1 (a shorter text, or no decimal digit there).
pub fn version(data: &[u8]) -> i32 {
    if data.len() < 15 {
        return -1;
    }
    let ch = data[14];
    if ch.is_ascii_digit() {
        return i32::from(ch - b'0');
    }
    -1
}

/// The nil UUID, all zeros.
pub fn nil() -> String {
    String::from(NIL)
}

/// A to F read as a to f; every other byte as it is.
fn fold(c: u8) -> u8 {
    if (b'A'..=b'F').contains(&c) { c + 32 } else { c }
}

/// -2 unless both texts are 36 bytes; else -1, 0 or 1 at the first byte that differs once A to F are folded.
pub fn compare(a: &[u8], b: &[u8]) -> i32 {
    if a.len() != 36 || b.len() != 36 {
        return -2;
    }
    for (&x, &y) in a.iter().zip(b) {
        let ca = fold(x);
        let cb = fold(y);
        if ca < cb {
            return -1;
        }
        if ca > cb {
            return 1;
        }
    }
    0
}
