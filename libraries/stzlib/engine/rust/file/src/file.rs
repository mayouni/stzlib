//! Files, folders and paths, ported from `engine/src/file.zig` and the file part of `ring_bridge_file.zig` at stzlib
//! 9f08c4dec, and at 90999da77 for the real path, junctions and links, function for function; and the state of the bridge's PDF part (pdf.zig's caller).
//!
//! Every path is checked first as file.zig's pathIsUsable checks it: an empty path, and on Windows one holding
//! `< > " | ? *` or a control character, fails at once (Zig's std stops the host on such a name, so the check stands
//! in front of every call). A path that is not UTF-8 fails on Windows, as it fails in Zig's std. A failure is the
//! neutral answer the Zig gives: 0, -1, an empty text or an empty list.
//!
//! On Windows a file is what is not a folder: file_exists, file_size and file_mtime of a folder answer 0 and -1, as
//! the Zig's statFile (which opens the path as a file) does there.
//!
//! Differences from the Zig, each in the group's report:
//! * file_read answers a file of any size whole; the Zig reads at most 64 MiB and answers an empty text past it;
//! * path_extension, path_basename and path_dirname answer whole; the Zig copies through buffers of 256, 1,024 and
//!   1,024 bytes and answers an empty text past them;
//! * the PDF reader (pdf/, ported from pdf.zig) refuses a hostile document where the Zig stops the host or follows
//!   it until its memory runs out: see pdf/mod.rs and each part's header; pdf_error's sentence is kept whole (the Zig
//!   copies it into 512 bytes).

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Mutex;

use crate::pdf;

/// file.zig's pathIsUsable.
fn usable(p: &[u8]) -> bool {
    if p.is_empty() {
        return false;
    }
    if !cfg!(windows) {
        return true;
    }
    !p.iter().any(|&c| matches!(c, b'<' | b'>' | b'"' | b'|' | b'?' | b'*') || c < 32)
}

/// The path as the system takes it; None when it is not usable.
#[cfg(unix)]
fn os_path(p: &[u8]) -> Option<&Path> {
    use std::os::unix::ffi::OsStrExt;
    if !usable(p) {
        return None;
    }
    Some(Path::new(std::ffi::OsStr::from_bytes(p)))
}

/// The path as the system takes it; None when it is not usable, or not UTF-8.
#[cfg(not(unix))]
fn os_path(p: &[u8]) -> Option<&Path> {
    if !usable(p) {
        return None;
    }
    std::str::from_utf8(p).ok().map(Path::new)
}

/// The metadata statFile reads: on Windows only a file's (a folder fails, as Zig's openFile fails on one).
fn file_meta(p: &[u8]) -> Option<fs::Metadata> {
    let m = fs::metadata(os_path(p)?).ok()?;
    if cfg!(windows) && m.is_dir() {
        return None;
    }
    Some(m)
}

// ---- file info ---------------------------------------------------------------------------------------------------------

pub fn file_exists(p: &[u8]) -> i32 {
    i32::from(file_meta(p).is_some())
}

pub fn file_size(p: &[u8]) -> i64 {
    file_meta(p).and_then(|m| i64::try_from(m.len()).ok()).unwrap_or(-1)
}

/// The last modification as Unix epoch seconds, rounded down; -1 for no file.
pub fn file_mtime(p: &[u8]) -> i64 {
    let Some(t) = file_meta(p).and_then(|m| m.modified().ok()) else { return -1 };
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(-1),
        Err(e) => {
            let d = e.duration();
            let s = i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
            if d.subsec_nanos() > 0 { -s - 1 } else { -s }
        }
    }
}

// ---- the real path, junctions and links (stzlib 90999da77, RADAR-GATESW49-01 (b)) --------------------------------------

/// The path the system opens for `p`, every symbolic link and junction followed; empty when it does not exist, cannot
/// be opened, or has a name that is no Unicode text. A caller that confines a path to a folder compares this with the
/// folder's own real path, so an empty answer refuses.
pub fn file_real_path(p: &[u8]) -> Vec<u8> {
    let Some(real) = os_path(p).and_then(|path| fs::canonicalize(path).ok()) else { return Vec::new() };
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        real.into_os_string().into_vec()
    }
    #[cfg(not(unix))]
    {
        let Some(s) = real.to_str() else { return Vec::new() };
        plain_dos(s).into_bytes()
    }
}

/// A path as Windows answers it (`\\?\C:\a`, `\\?\UNC\server\share`) in the form the Zig gives: without the prefix.
#[cfg(any(windows, test))]
fn plain_dos(s: &str) -> String {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    s.strip_prefix(r"\\?\").unwrap_or(s).to_string()
}

/// Makes `link` a new folder that is a junction to the folder `target` (Windows; no shell, no privilege). 1 when made;
/// 0 when `link` already exists, the target is no folder, or the system refuses. Not Windows: 0.
pub fn dir_make_junction(link: &[u8], target: &[u8]) -> i32 {
    i32::from(make_junction(link, target).is_some())
}

#[cfg(not(windows))]
fn make_junction(_link: &[u8], _target: &[u8]) -> Option<()> {
    None
}

/// The bytes of a REPARSE_DATA_BUFFER (ntifs.h) that makes a folder a junction to `abs`: the tag, the length of what
/// follows, two bytes unused, the place and length of each name, then the two names, each closed by a zero. None past
/// the 16 KB the system takes.
#[cfg(any(windows, test))]
fn junction_buffer(abs: &str) -> Option<Vec<u8>> {
    const TAG_MOUNT_POINT: u32 = 0xA000_0003;
    let sub: Vec<u16> = format!(r"\??\{abs}").encode_utf16().collect();
    let shown: Vec<u16> = abs.encode_utf16().collect();
    let bytes = |n: usize| u16::try_from(n * 2).ok();
    let data_len = 8 + (sub.len() + 1 + shown.len() + 1) * 2;
    if data_len > 16 * 1024 {
        return None;
    }
    let mut buf = Vec::with_capacity(8 + data_len);
    buf.extend(TAG_MOUNT_POINT.to_le_bytes());
    for x in [u16::try_from(data_len).ok()?, 0, 0, bytes(sub.len())?, bytes(sub.len() + 1)?, bytes(shown.len())?] {
        buf.extend(x.to_le_bytes());
    }
    for x in sub.iter().chain([&0]).chain(&shown).chain([&0]) {
        buf.extend(x.to_le_bytes());
    }
    Some(buf)
}

#[cfg(windows)]
fn make_junction(link: &[u8], target: &[u8]) -> Option<()> {
    use crate::ffi;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    let (link, folder) = (os_path(link)?, os_path(target)?);
    if !fs::metadata(folder).ok()?.is_dir() {
        return None;
    }
    let abs = String::from_utf8(file_real_path(target)).ok().filter(|a| !a.is_empty())?;
    let buf = junction_buffer(&abs)?;
    let len = u32::try_from(buf.len()).ok()?;
    fs::create_dir(link).ok()?;
    let set = fs::OpenOptions::new()
        .access_mode(ffi::GENERIC_WRITE)
        .share_mode(0)
        .custom_flags(ffi::FILE_FLAG_BACKUP_SEMANTICS | ffi::FILE_FLAG_OPEN_REPARSE_POINT)
        .open(link)
        .is_ok_and(|h| {
            let mut returned = 0u32;
            let none = std::ptr::null_mut();
            // SAFETY: h is an open handle for the call; buf is len bytes, read only; no output is asked for.
            unsafe {
                ffi::DeviceIoControl(
                    h.as_raw_handle(),
                    ffi::FSCTL_SET_REPARSE_POINT,
                    buf.as_ptr().cast(),
                    len,
                    none,
                    0,
                    &raw mut returned,
                    none.cast(),
                ) != 0
            }
        });
    if !set {
        // the folder this call made, empty: nothing of the caller's is removed
        let _ = fs::remove_dir(link);
        return None;
    }
    Some(())
}

/// Makes `link` a symbolic link to the file `target`, the target's text kept as it is. 1 when made; 0 otherwise -- on
/// Windows an account without the privilege is refused unless the machine is in Developer Mode.
pub fn file_make_symlink(link: &[u8], target: &[u8]) -> i32 {
    let (Some(l), Some(t)) = (os_path(link), os_path(target)) else { return 0 };
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(t, l);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(t, l);
    #[cfg(not(any(windows, unix)))]
    let made: std::io::Result<()> = {
        let _ = (t, l);
        Err(std::io::ErrorKind::Unsupported.into())
    };
    i32::from(made.is_ok())
}

// ---- read, write, append, delete, copy ---------------------------------------------------------------------------------

pub fn file_read(p: &[u8]) -> Vec<u8> {
    let Some(path) = os_path(p) else { return Vec::new() };
    fs::read(path).unwrap_or_default()
}

pub fn file_write(p: &[u8], data: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    i32::from(fs::write(path, data).is_ok())
}

/// Adds `data` at the end of the file, making it when it is not there. No bytes: 1, and nothing is made.
pub fn file_append(p: &[u8], data: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    if data.is_empty() {
        return 1;
    }
    match fs::OpenOptions::new().write(true).open(path) {
        Ok(mut f) => i32::from(f.seek(SeekFrom::End(0)).is_ok() && f.write_all(data).is_ok()),
        Err(_) => i32::from(fs::write(path, data).is_ok()),
    }
}

pub fn file_delete(p: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    i32::from(fs::remove_file(path).is_ok())
}

/// Copies the bytes as Zig's copyFile does: into a new file beside the target, then renamed over it in one step. The
/// copy is a new file -- its time is now, and it takes none of the source's attributes (a read-only source gives a
/// writable copy), where the system's own copy would carry both.
pub fn file_copy(src: &[u8], dst: &[u8]) -> i32 {
    let (Some(s), Some(d)) = (os_path(src), os_path(dst)) else { return 0 };
    let Ok(mut from) = fs::File::open(s) else { return 0 };
    if from.metadata().is_ok_and(|m| m.is_dir()) {
        return 0;
    }
    let Some(name) = d.file_name() else { return 0 };
    let mut tmp_name = name.to_os_string();
    tmp_name.push(format!(".{}.copy", unique()));
    let tmp = d.with_file_name(tmp_name);
    let copied = fs::File::create(&tmp).and_then(|mut to| std::io::copy(&mut from, &mut to)).is_ok();
    if copied && fs::rename(&tmp, d).is_ok() {
        return 1;
    }
    let _ = fs::remove_file(&tmp);
    0
}

/// A number no other copy of this process uses at the same time: the process id, the clock and a counter.
fn unique() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    format!("{:x}{:x}{:x}", std::process::id(), nanos, N.fetch_add(1, Ordering::Relaxed))
}

/// Moves a file to a new name in one step, replacing a file already there.
pub fn file_replace(src: &[u8], dst: &[u8]) -> i32 {
    let (Some(s), Some(d)) = (os_path(src), os_path(dst)) else { return 0 };
    i32::from(fs::rename(s, d).is_ok())
}

// ---- permissions --------------------------------------------------------------------------------------------------------

/// Read-only on (flag other than 0) or off: the Windows attribute; on POSIX a-w, or u+w.
pub fn file_set_readonly(p: &[u8], flag: i32) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    let Ok(m) = fs::metadata(path) else { return 0 };
    let mut perms = m.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = perms.mode() & 0o7777;
        perms.set_mode(if flag != 0 { mode & !0o222 } else { mode | 0o200 });
    }
    #[cfg(not(unix))]
    perms.set_readonly(flag != 0);
    i32::from(fs::set_permissions(path, perms).is_ok())
}

/// Owner-executable on (POSIX u+x). Windows has no such bit: whether the file exists.
pub fn file_set_executable(p: &[u8]) -> i32 {
    if cfg!(windows) {
        return file_exists(p);
    }
    let Some(path) = os_path(p) else { return 0 };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(m) = fs::metadata(path) else { return 0 };
        let mut perms = m.permissions();
        perms.set_mode((perms.mode() & 0o7777) | 0o100);
        return i32::from(fs::set_permissions(path, perms).is_ok());
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0
    }
}

/// 1 when the path is read-only: the Windows attribute (a folder's too), or no write bit at all.
pub fn file_is_readonly(p: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    fs::metadata(path).map_or(0, |m| i32::from(m.permissions().readonly()))
}

/// FILE_FLAG_NO_BUFFERING (winbase.h line 86) and the three share modes (winnt.h lines 6139-6141).
#[cfg(windows)]
const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
#[cfg(windows)]
const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;

/// Drops the file's pages from the system's file cache: opened unbuffered and closed, nothing read. 1 done, 0 not
/// (no such file, a folder, or a system where this is not done).
pub fn file_drop_cache(p: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let opened = fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_ALL)
            .custom_flags(FILE_FLAG_NO_BUFFERING)
            .open(path);
        return i32::from(opened.is_ok());
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        0
    }
}

/// Writes `data` to a file readable by its owner alone, replacing one already there. Windows: the file is CREATED
/// with the protected access list D:P(A;;FA;;;OW), so it never exists with a wider one; POSIX: 0600.
pub fn file_write_private(p: &[u8], data: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    write_private(path, data)
}

#[cfg(windows)]
fn write_private(path: &Path, data: &[u8]) -> i32 {
    use crate::ffi;
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let sddl: Vec<u16> = "D:P(A;;FA;;;OW)".encode_utf16().chain(std::iter::once(0)).collect();
    let mut sd: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: sddl is a NUL-ended UTF-16 text; sd receives a descriptor that LocalFree releases below.
    let ok = unsafe {
        ffi::ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            ffi::SDDL_REVISION_1,
            &raw mut sd,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return 0;
    }
    let mut sa = ffi::SecurityAttributes {
        n_length: u32::try_from(std::mem::size_of::<ffi::SecurityAttributes>()).unwrap_or(0),
        lp_security_descriptor: sd,
        b_inherit_handle: 0,
    };
    // SAFETY: wide is a NUL-ended UTF-16 path, sa a valid SECURITY_ATTRIBUTES whose descriptor lives until LocalFree.
    let h = unsafe {
        ffi::CreateFileW(
            wide.as_ptr(),
            ffi::GENERIC_WRITE,
            0,
            &raw mut sa,
            ffi::CREATE_ALWAYS,
            ffi::FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: sd came from ConvertStringSecurityDescriptorToSecurityDescriptorW and is released once; CreateFileW has
    // returned, so nothing reads it any more.
    unsafe {
        ffi::LocalFree(sd);
    }
    if h.is_null() || h.addr() == ffi::INVALID_HANDLE_VALUE {
        return 0;
    }
    let mut done = 1;
    for chunk in data.chunks(1 << 20) {
        let mut off = 0;
        while off < chunk.len() {
            let n = u32::try_from(chunk.len() - off).unwrap_or(u32::MAX);
            let mut wrote: u32 = 0;
            // SAFETY: h is the file just created; the n bytes at chunk[off..] live through the call.
            let ok = unsafe { ffi::WriteFile(h, chunk[off..].as_ptr(), n, &raw mut wrote, std::ptr::null_mut()) };
            if ok == 0 || wrote == 0 {
                done = 0;
                break;
            }
            off += usize::try_from(wrote).unwrap_or(chunk.len());
        }
        if done == 0 {
            break;
        }
    }
    // SAFETY: h is the file just created, closed once, here.
    unsafe {
        ffi::CloseHandle(h);
    }
    done
}

#[cfg(not(windows))]
fn write_private(path: &Path, data: &[u8]) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let Ok(mut f) = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path) else {
            return 0;
        };
        if f.set_permissions(fs::Permissions::from_mode(0o600)).is_err() {
            return 0;
        }
        return i32::from(f.write_all(data).is_ok());
    }
    #[cfg(not(unix))]
    {
        let _ = (path, data);
        0
    }
}

// ---- folders -------------------------------------------------------------------------------------------------------------

pub fn dir_exists(p: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    i32::from(fs::metadata(path).is_ok_and(|m| m.is_dir()))
}

pub fn dir_create(p: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    i32::from(fs::create_dir(path).is_ok())
}

/// The folder and every folder above it that is missing.
pub fn dir_create_path(p: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    i32::from(fs::create_dir_all(path).is_ok())
}

pub fn dir_delete(p: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    i32::from(fs::remove_dir(path).is_ok())
}

/// A folder and everything beneath it, or a file (Zig's deleteTree takes either); nothing there is 1.
pub fn dir_delete_tree(p: &[u8]) -> i32 {
    let Some(path) = os_path(p) else { return 0 };
    let m = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return 1,
        Err(_) => return 0,
    };
    let gone = if m.is_dir() {
        fs::remove_dir_all(path).is_ok()
    } else {
        fs::remove_file(path).is_ok() || (m.file_type().is_symlink() && fs::remove_dir(path).is_ok())
    };
    i32::from(gone)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    File,
    Folder,
}

/// Windows, as the Zig's std reads an entry: what carries the folder attribute is a folder, a junction and a link to a
/// folder included; what is neither a folder nor a link is a file.
#[cfg(windows)]
fn entry_is(e: &fs::DirEntry, kind: Kind) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FOLDER: u32 = 0x10; // FILE_ATTRIBUTE_DIRECTORY
    const LINK: u32 = 0x400; // FILE_ATTRIBUTE_REPARSE_POINT
    // the entry's own metadata: a link is not followed
    e.metadata().is_ok_and(|m| match kind {
        Kind::File => m.file_attributes() & (FOLDER | LINK) == 0,
        Kind::Folder => m.file_attributes() & FOLDER != 0,
    })
}

#[cfg(not(windows))]
fn entry_is(e: &fs::DirEntry, kind: Kind) -> bool {
    e.file_type().is_ok_and(|t| match kind {
        Kind::File => t.is_file(),
        Kind::Folder => t.is_dir(),
    })
}

fn count_of(p: &[u8], kind: Kind) -> i32 {
    let Some(path) = os_path(p) else { return -1 };
    let Ok(rd) = fs::read_dir(path) else { return -1 };
    let mut n: i32 = 0;
    for e in rd {
        let Ok(e) = e else { break };
        if entry_is(&e, kind) {
            n += 1;
        }
    }
    n
}

pub fn dir_count_files(p: &[u8]) -> i32 {
    count_of(p, Kind::File)
}

pub fn dir_count_dirs(p: &[u8]) -> i32 {
    count_of(p, Kind::Folder)
}

/// The names of the folder's files or folders, as they are on disk (UTF-8, byte for byte), in the order the system
/// lists them; none for a folder that cannot be read.
pub fn dir_list(p: &[u8], kind: Kind) -> Vec<Vec<u8>> {
    let Some(path) = os_path(p) else { return Vec::new() };
    let Ok(rd) = fs::read_dir(path) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd {
        let Ok(e) = e else { break };
        if entry_is(&e, kind) {
            let name = e.file_name();
            if !name.is_empty() {
                out.push(name.as_encoded_bytes().to_vec());
            }
        }
    }
    out
}

// ---- paths -----------------------------------------------------------------------------------------------------------------
// Both separators, / and \, on every system.

fn is_sep(c: u8) -> bool {
    c == b'/' || c == b'\\'
}

/// From the last dot after the last separator to the end, the dot included; empty when there is none.
pub fn path_extension(p: &[u8]) -> Vec<u8> {
    if !usable(p) {
        return Vec::new();
    }
    let last_sep = p.iter().rposition(|&c| is_sep(c)).map_or(0, |i| i + 1);
    match p.iter().rposition(|&c| c == b'.') {
        Some(dot) if dot >= last_sep => p[dot..].to_vec(),
        _ => Vec::new(),
    }
}

/// What follows the last separator.
pub fn path_basename(p: &[u8]) -> Vec<u8> {
    if !usable(p) {
        return Vec::new();
    }
    let start = p.iter().rposition(|&c| is_sep(c)).map_or(0, |i| i + 1);
    p[start..].to_vec()
}

/// What precedes the last separator; empty when there is none.
pub fn path_dirname(p: &[u8]) -> Vec<u8> {
    if !usable(p) {
        return Vec::new();
    }
    match p.iter().rposition(|&c| is_sep(c)) {
        Some(sep) => p[..sep].to_vec(),
        None => Vec::new(),
    }
}

// ---- the PDF part: one document open at a time (ring_bridge_file.zig) ------------------------------------------------
// StzEnginePdfOpen reads and lays a document out once (pdf/read.rs); the other calls read that result until
// StzEnginePdfClose or the next open. A refusal (not a PDF, encrypted, no page) answers -1 and StzEnginePdfError says
// why in a sentence. The OCR lines and marks handed over are kept for StzEnginePdfOpenOcr.


struct PdfState {
    doc: Option<pdf::PdfResult>,
    error: Vec<u8>,
    ocr: Vec<pdf::OcrLine>,
    marks: Vec<pdf::OcrMark>,
}

static PDF: Mutex<PdfState> = Mutex::new(PdfState { doc: None, error: Vec::new(), ocr: Vec::new(), marks: Vec::new() });

fn pdf_state() -> std::sync::MutexGuard<'static, PdfState> {
    PDF.lock().unwrap_or_else(|p| p.into_inner())
}

/// The sentence the Zig's pdfSetError gives each error, or the error's name (@errorName) for the others.
fn pdf_error_text(e: pdf::PdfError) -> &'static str {
    match e {
        pdf::PdfError::NotPdf => "the file is not a PDF",
        pdf::PdfError::Encrypted => "the PDF is encrypted; it is not read",
        pdf::PdfError::NoPages => "the PDF has no page that could be found",
        pdf::PdfError::FileNotFound => "the file does not exist",
        pdf::PdfError::Eof => "Eof",
        pdf::PdfError::Unexpected => "Unexpected",
        pdf::PdfError::UnsupportedFilter => "UnsupportedFilter",
        pdf::PdfError::BadData => "BadFlate",
        pdf::PdfError::TooDeep => "TooDeep",
        pdf::PdfError::TooLarge => "TooLarge",
        pdf::PdfError::Other(n) => n,
    }
}

/// The names the Zig gives the errors of reading a file (readFileAlloc's), for the ones a reader meets.
fn read_error_name(e: &std::io::Error) -> &'static str {
    match e.kind() {
        std::io::ErrorKind::NotFound => "the file does not exist",
        std::io::ErrorKind::PermissionDenied => "AccessDenied",
        std::io::ErrorKind::IsADirectory => "IsDir",
        std::io::ErrorKind::InvalidFilename => "BadPathName",
        std::io::ErrorKind::OutOfMemory => "out of memory while reading the PDF",
        _ => "Unexpected",
    }
}

/// The file's bytes, as pdf.zig's readFileOcr reads them (at most 1 GiB), or the error's sentence.
fn pdf_bytes(p: &[u8]) -> Result<Vec<u8>, &'static str> {
    let Ok(path) = std::str::from_utf8(p) else { return Err("BadPathName") };
    match fs::metadata(path) {
        Ok(m) if m.len() > (1 << 30) => Err("FileTooBig"),
        Ok(_) => fs::read(path).map_err(|e| read_error_name(&e)),
        Err(e) => Err(read_error_name(&e)),
    }
}

/// pdf_open and pdf_open_ocr: the number of pages, or -1 with the error kept. The document is read without the
/// state held: a document the reader refuses (a panic of a hostile file) leaves no half-read state behind.
fn open(p: &[u8], with_ocr: bool) -> i64 {
    let (ocr, marks) = {
        let mut st = pdf_state();
        st.doc = None;
        st.error.clear();
        if with_ocr { (st.ocr.clone(), st.marks.clone()) } else { (Vec::new(), Vec::new()) }
    };
    let read = pdf_bytes(p).and_then(|bytes| pdf::read_ocr(&bytes, &ocr, &marks).map_err(pdf_error_text));
    let mut st = pdf_state();
    match read {
        Ok(r) => {
            let pages = i64::from(r.pages);
            st.doc = Some(r);
            pages
        }
        Err(msg) => {
            st.error = msg.as_bytes().to_vec();
            -1
        }
    }
}

pub fn pdf_open(p: &[u8]) -> i64 {
    open(p, false)
}

pub fn pdf_open_ocr(p: &[u8]) -> i64 {
    open(p, true)
}

/// Why the last open or image save failed; "" after a success.
pub fn pdf_error() -> Vec<u8> {
    pdf_state().error.clone()
}

/// The open document's body text, blocks separated by a blank line; "" when none is open.
pub fn pdf_text() -> Vec<u8> {
    pdf_state().doc.as_ref().map(|d| d.text.clone()).unwrap_or_default()
}

/// Runs `f` on the open document, if one is open.
pub fn with_doc<T>(f: impl FnOnce(&pdf::PdfResult) -> T) -> Option<T> {
    pdf_state().doc.as_ref().map(f)
}

/// Saves image `n` (from 1) of the open document: a 24-bit BMP of its decoded samples, or the JPEG stream's bytes as
/// they are. 1 written, 0 otherwise (pdf_error says why).
pub fn pdf_image_save(n: usize, p: &[u8]) -> i64 {
    let mut st = pdf_state();
    let fail = |st: &mut PdfState, msg: &str| {
        st.error = msg.as_bytes().to_vec();
        0
    };
    let bytes: Vec<u8> = {
        let Some(doc) = st.doc.as_ref() else { return fail(&mut st, "no PDF is open") };
        if n < 1 || n > doc.images.len() {
            return fail(&mut st, "no image with that number");
        }
        let im = &doc.images[n - 1];
        match im.kind {
            pdf::ImageKind::Jpeg => im.data.clone(),
            pdf::ImageKind::Samples => match pdf::images::image_bmp(im) {
                Ok(b) => b,
                Err(_) => return fail(&mut st, "the image could not be laid out as a BMP"),
            },
            pdf::ImageKind::Unsupported => return fail(&mut st, "the image's encoding is not one the engine hands out"),
        }
    };
    let Ok(path) = std::str::from_utf8(p) else { return fail(&mut st, "the file could not be created") };
    let Ok(mut f) = fs::File::create(path) else { return fail(&mut st, "the file could not be created") };
    if f.write_all(&bytes).is_err() {
        return fail(&mut st, "the file could not be written");
    }
    1
}

pub fn pdf_close() -> i64 {
    pdf_state().doc = None;
    1
}

/// Forgets the OCR lines and marks handed over so far.
pub fn pdf_ocr_clear() -> i64 {
    let mut st = pdf_state();
    st.ocr.clear();
    st.marks.clear();
    1
}

/// Keeps one OCR line; the number of lines held.
pub fn pdf_ocr_add(line: pdf::OcrLine) -> usize {
    let mut st = pdf_state();
    st.ocr.push(line);
    st.ocr.len()
}

/// Keeps one mark: its kind is the first byte of `kind` ('f' for an empty one); the number of marks held. The
/// coordinates are narrowed to f32 as the Zig's @floatCast narrows them.
pub fn pdf_ocr_mark(page: u32, kind: &[u8], x0: f64, y0: f64, x1: f64, y1: f64) -> usize {
    let mut st = pdf_state();
    let f = pdf::num::f32_of;
    st.marks.push(pdf::OcrMark { page, kind: kind.first().copied().unwrap_or(b'f'), x0: f(x0), y0: f(y0), x1: f(x1), y1: f(y1) });
    st.marks.len()
}

#[cfg(test)]
mod tests {
    use super::{junction_buffer, plain_dos};

    #[test]
    fn a_real_path_loses_only_the_system_prefix() {
        assert_eq!(plain_dos(r"\\?\C:\a\b"), r"C:\a\b");
        assert_eq!(plain_dos(r"\\?\UNC\server\share\x"), r"\\server\share\x");
        assert_eq!(plain_dos(r"C:\a"), r"C:\a");
    }

    #[test]
    fn a_junction_is_written_as_the_system_reads_it() {
        let b = junction_buffer(r"C:\t").unwrap();
        let at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        assert_eq!(b[..4], [3, 0, 0, 0xA0]);
        assert_eq!(usize::from(at(4)), b.len() - 8);
        // the first name at 0, 8 units; the second after its closing zero, 4 units
        assert_eq!([at(6), at(8), at(10), at(12), at(14)], [0, 0, 16, 18, 8]);
        let units: Vec<u16> = b[16..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "\\??\\C:\\t\0C:\\t\0");
        assert_eq!(junction_buffer(&"x".repeat(5000)), None);
    }
}
