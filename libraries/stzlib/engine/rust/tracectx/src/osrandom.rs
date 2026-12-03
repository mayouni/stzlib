//! Random bytes from the operating system's cryptographic generator: what Zig's `std.crypto.random` draws from.
//! Rust's standard library exposes no generator, so the system's own is declared here, as tcp's poll.rs declares
//! WSAPoll: `BCryptGenRandom` with the system's preferred generator (bcrypt.dll) on Windows, /dev/urandom elsewhere.
//!
//! On Windows, `ProcessPrng` (bcryptprimitives.dll, what std itself calls) has no import library in the toolchain
//! this engine builds with (x86_64-pc-windows-gnu), and declaring it `raw-dylib` needs a dlltool the toolchain does
//! not carry; bcrypt.dll's import library is in the toolchain, so BCryptGenRandom is declared instead.

/// Fills `buf` with random bytes, or answers why the system could not.
#[cfg(windows)]
pub fn fill(buf: &mut [u8]) -> Result<(), String> {
    use std::ffi::c_void;

    /// The flag that names the system's preferred generator, with no algorithm handle.
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(algorithm: *mut c_void, pbbuffer: *mut u8, cbbuffer: u32, flags: u32) -> i32;
    }
    // a buffer of more than 4 GiB is filled in parts, since the call counts its bytes in a u32
    for part in buf.chunks_mut(1 << 30) {
        let len = u32::try_from(part.len()).map_err(|_| String::from("a part of more than 4 GiB"))?;
        // SAFETY: part is valid for writing len bytes for the whole call, and BCryptGenRandom writes no more than that;
        // a null algorithm handle is what BCRYPT_USE_SYSTEM_PREFERRED_RNG requires.
        let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), part.as_mut_ptr(), len, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        if status != 0 {
            return Err(format!("the system's random generator (BCryptGenRandom) failed with NTSTATUS {status:#010x}"));
        }
    }
    Ok(())
}

/// Fills `buf` with random bytes, or answers why the system could not.
#[cfg(unix)]
pub fn fill(buf: &mut [u8]) -> Result<(), String> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(buf))
        .map_err(|e| format!("the system's random generator (/dev/urandom) could not be read: {e}"))
}
