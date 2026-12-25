//! The Windows half of the boundary: the AppContainer, the access lists, the job object and the start of the node.
//! Ported from the `win` struct of `engine/src/boundary.zig` at stzlib 9f08c4dec, call for call and in the same order,
//! with the same constants (read from that file, which names the Windows ones it uses). Every call to Windows is
//! declared here by hand from the Windows API and is the only unsafe code of the group, each with what makes it sound.

use crate::boundary::{MAX_CAPS, MAX_MSGS, Slot, clip, text};
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{addr_of_mut, null, null_mut};
use std::sync::Mutex;
use std::time::Instant;

type Handle = usize;
type Pvoid = *mut c_void;
const INVALID: Handle = usize::MAX;

#[repr(C)]
struct SidAndAttributes {
    sid: Pvoid,
    attributes: u32,
}

#[repr(C)]
struct SecurityCapabilities {
    container: Pvoid,
    caps: *mut SidAndAttributes,
    count: u32,
    reserved: u32,
}

#[repr(C)]
struct StartupInfoW {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    xsize: u32,
    ysize: u32,
    xchars: u32,
    ychars: u32,
    fill: u32,
    flags: u32,
    show: u16,
    reserved2n: u16,
    reserved2: Pvoid,
    stdin: Handle,
    stdout: Handle,
    stderr: Handle,
}

#[repr(C)]
struct StartupInfoExW {
    si: StartupInfoW,
    attrs: Pvoid,
}

#[repr(C)]
struct ProcessInformation {
    process: Handle,
    thread: Handle,
    pid: u32,
    tid: u32,
}

#[repr(C)]
struct SecurityAttributes {
    len: u32,
    sd: Pvoid,
    inherit: i32,
}

#[repr(C)]
struct TrusteeW {
    multiple: Pvoid,
    op: i32,
    form: i32,
    ttype: i32,
    name: Pvoid,
}

#[repr(C)]
struct ExplicitAccessW {
    access: u32,
    mode: i32,
    inherit: u32,
    trustee: TrusteeW,
}

#[repr(C)]
#[derive(Default)]
struct BasicLimit {
    per_process_time: i64,
    per_job_time: i64,
    flags: u32,
    min_ws: usize,
    max_ws: usize,
    active: u32,
    affinity: usize,
    priority: u32,
    scheduling: u32,
}

#[repr(C)]
#[derive(Default)]
struct ExtLimit {
    basic: BasicLimit,
    io: [u64; 6],
    process_mem: usize,
    job_mem: usize,
    peak_process_mem: usize,
    peak_job_mem: usize,
}

#[repr(C)]
struct PortAssoc {
    key: Handle,
    port: Handle,
}

#[repr(C)]
#[derive(Default)]
struct AclSizeInfo {
    count: u32,
    used: u32,
    free: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(n: *const u16, a: u32, s: u32, sa: *mut SecurityAttributes, d: u32, f: u32, t: Handle) -> Handle;
    fn CloseHandle(h: Handle) -> i32;
    fn GetLastError() -> u32;
    fn GetFileAttributesW(n: *const u16) -> u32;
    fn GetEnvironmentVariableW(n: *const u16, buf: *mut u16, size: u32) -> u32;
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        pa: Pvoid,
        ta: Pvoid,
        inh: i32,
        flags: u32,
        env: Pvoid,
        dir: *const u16,
        si: Pvoid,
        pi: *mut ProcessInformation,
    ) -> i32;
    fn InitializeProcThreadAttributeList(l: Pvoid, n: u32, f: u32, size: *mut usize) -> i32;
    fn UpdateProcThreadAttribute(l: Pvoid, f: u32, attr: usize, v: Pvoid, size: usize, prev: Pvoid, ret: Pvoid) -> i32;
    fn DeleteProcThreadAttributeList(l: Pvoid);
    fn CreateJobObjectW(sa: Pvoid, name: *const u16) -> Handle;
    fn SetInformationJobObject(j: Handle, c: u32, info: Pvoid, n: u32) -> i32;
    fn QueryInformationJobObject(j: Handle, c: u32, info: Pvoid, n: u32, ret: *mut u32) -> i32;
    fn AssignProcessToJobObject(j: Handle, p: Handle) -> i32;
    fn TerminateJobObject(j: Handle, code: u32) -> i32;
    fn TerminateProcess(h: Handle, code: u32) -> i32;
    fn ResumeThread(t: Handle) -> u32;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn GetExitCodeProcess(h: Handle, code: *mut u32) -> i32;
    fn CreateIoCompletionPort(f: Handle, p: Handle, key: usize, n: u32) -> Handle;
    fn GetQueuedCompletionStatus(p: Handle, n: *mut u32, key: *mut usize, o: *mut Pvoid, ms: u32) -> i32;
    fn LocalFree(p: Pvoid) -> Pvoid;
    fn GetModuleHandleW(n: *const u16) -> Pvoid;
    fn LoadLibraryW(n: *const u16) -> Pvoid;
    fn GetProcAddress(m: Pvoid, n: *const u8) -> Pvoid;
}

#[link(name = "userenv")]
unsafe extern "system" {
    fn CreateAppContainerProfile(n: *const u16, d: *const u16, desc: *const u16, caps: Pvoid, cn: u32, sid: *mut Pvoid) -> i32;
    fn DeleteAppContainerProfile(n: *const u16) -> i32;
    fn DeriveAppContainerSidFromAppContainerName(n: *const u16, sid: *mut Pvoid) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn FreeSid(s: Pvoid) -> Pvoid;
    fn EqualSid(a: Pvoid, b: Pvoid) -> i32;
    fn CreateWellKnownSid(t: u32, dom: Pvoid, sid: Pvoid, size: *mut u32) -> i32;
    fn GetNamedSecurityInfoW(
        n: *const u16,
        t: u32,
        i: u32,
        o: Pvoid,
        g: Pvoid,
        dacl: *mut Pvoid,
        sacl: Pvoid,
        sd: *mut Pvoid,
    ) -> u32;
    fn SetNamedSecurityInfoW(n: *const u16, t: u32, i: u32, o: Pvoid, g: Pvoid, dacl: Pvoid, sacl: Pvoid) -> u32;
    fn SetEntriesInAclW(n: u32, ea: *mut ExplicitAccessW, old: Pvoid, new: *mut Pvoid) -> u32;
    fn GetAclInformation(acl: Pvoid, info: Pvoid, n: u32, class: u32) -> i32;
    fn GetAce(acl: Pvoid, i: u32, ace: *mut Pvoid) -> i32;
    fn GetLengthSid(sid: Pvoid) -> u32;
    fn CopySid(n: u32, dst: Pvoid, src: Pvoid) -> i32;
}

/// kernelbase's DeriveCapabilitySidsFromName, found at run time (no import library carries it).
type DeriveCapFn =
    unsafe extern "system" fn(name: *const u16, groups: *mut *mut Pvoid, ng: *mut u32, caps: *mut *mut Pvoid, nc: *mut u32) -> i32;

/// The address of DeriveCapabilitySidsFromName once found (0: not yet), as boundary.zig keeps derive_cap.
static DERIVE_CAP: Mutex<usize> = Mutex::new(0);

fn last_error() -> u32 {
    // SAFETY: GetLastError reads this thread's last error and takes nothing.
    unsafe { GetLastError() }
}

/// The size of a Windows structure, as the u32 the calls take.
fn size32<T>() -> u32 {
    u32::try_from(std::mem::size_of::<T>()).unwrap_or(u32::MAX)
}

/// A text as Windows takes it: UTF-16 ending in 0; None for a text that is not UTF-8 (Zig's utf8ToUtf16LeAllocZ).
fn w(s: &[u8]) -> Option<Vec<u16>> {
    let t = std::str::from_utf8(s).ok()?;
    Some(t.encode_utf16().chain(std::iter::once(0)).collect())
}

/// A SID copied into memory this module owns, 8-aligned (the SID's sub-authorities are 4-byte words).
struct Sid(Vec<u64>);

impl Sid {
    fn ptr(&self) -> Pvoid {
        self.0.as_ptr().cast_mut().cast()
    }
}

/// Frees a SID Windows allocated (FreeSid) when it goes out of scope.
struct WinSid(Pvoid);

impl Drop for WinSid {
    fn drop(&mut self) {
        // SAFETY: the pointer is a SID CreateAppContainerProfile or DeriveAppContainerSidFromAppContainerName answered,
        // freed once, here.
        unsafe { FreeSid(self.0) };
    }
}

/// Frees memory Windows allocated with LocalAlloc when it goes out of scope.
struct Local(Pvoid);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a Windows call that allocates with LocalAlloc, or is null; freed once, here.
        unsafe { LocalFree(self.0) };
    }
}

fn close(h: Handle) {
    // SAFETY: CloseHandle takes any value; for one that is not an open handle it answers an error and does nothing.
    unsafe { CloseHandle(h) };
}

fn own_copy(sid: Pvoid) -> Option<Sid> {
    // SAFETY: sid is a valid SID Windows answered.
    let len = unsafe { GetLengthSid(sid) };
    let words = usize::try_from(len).ok()?.div_ceil(8);
    let buf = Sid(vec![0u64; words]);
    // SAFETY: the buffer holds len bytes at least, and sid is a valid SID of len bytes.
    if unsafe { CopySid(len, buf.ptr(), sid) } == 0 {
        return None;
    }
    Some(buf)
}

fn derive_cap_fn() -> Option<DeriveCapFn> {
    let mut found = DERIVE_CAP.lock().unwrap_or_else(|p| p.into_inner());
    if *found == 0 {
        let kb = w(b"kernelbase.dll")?;
        // SAFETY: kb is a UTF-16 text ending in 0; both calls only read it.
        let mut m = unsafe { GetModuleHandleW(kb.as_ptr()) };
        if m.is_null() {
            // SAFETY: as above
            m = unsafe { LoadLibraryW(kb.as_ptr()) };
        }
        if m.is_null() {
            return None;
        }
        // SAFETY: m is a loaded module; the name is a text ending in 0.
        let f = unsafe { GetProcAddress(m, c"DeriveCapabilitySidsFromName".as_ptr().cast()) };
        if f.is_null() {
            return None;
        }
        *found = f.addr();
    }
    // SAFETY: the address is DeriveCapabilitySidsFromName's, which kernelbase exports with this signature (the one
    // boundary.zig declares), and kernelbase stays loaded for the life of the process.
    Some(unsafe { std::mem::transmute::<usize, DeriveCapFn>(*found) })
}

/// The capability SID of a name, owned; on a failure the reason is the last error.
fn capability_sid(name: &[u8], last: &mut Vec<u8>) -> Option<Sid> {
    let Some(f) = derive_cap_fn() else {
        *last = b"DeriveCapabilitySidsFromName is not on this Windows".to_vec();
        return None;
    };
    let n = w(name)?;
    let mut groups: *mut Pvoid = null_mut();
    let mut ngroups: u32 = 0;
    let mut caps: *mut Pvoid = null_mut();
    let mut ncaps: u32 = 0;
    // SAFETY: n is a text ending in 0; the four out-parameters are locals Windows fills.
    let ok = unsafe { f(n.as_ptr(), &mut groups, &mut ngroups, &mut caps, &mut ncaps) };
    if ok == 0 || ncaps == 0 {
        *last = text(&[b"the capability '", name, format!("' could not be derived: Windows error {}", last_error()).as_bytes()]);
        return None;
    }
    // SAFETY: Windows answered ncaps >= 1 SIDs at caps.
    let first = unsafe { *caps };
    let copy = own_copy(first);
    for k in 0..usize::try_from(ngroups).unwrap_or(0) {
        // SAFETY: groups holds ngroups SIDs, each LocalAlloc'd, freed once here.
        unsafe { LocalFree(*groups.add(k)) };
    }
    for k in 0..usize::try_from(ncaps).unwrap_or(0) {
        // SAFETY: caps holds ncaps SIDs, each LocalAlloc'd, freed once here.
        unsafe { LocalFree(*caps.add(k)) };
    }
    // SAFETY: the two arrays are LocalAlloc'd by Windows, freed once here.
    unsafe {
        LocalFree(groups.cast());
        LocalFree(caps.cast());
    }
    copy
}

/// A profile's container SID (FreeSid it), created first when asked.
fn container_sid(name: &[u8], create: bool) -> Option<WinSid> {
    let n = w(name)?;
    let mut sid: Pvoid = null_mut();
    if create {
        // SAFETY: n is a text ending in 0, given as the name, the display name and the description; sid is a local.
        if unsafe { CreateAppContainerProfile(n.as_ptr(), n.as_ptr(), n.as_ptr(), null_mut(), 0, &mut sid) } == 0 {
            return Some(WinSid(sid));
        }
    }
    // SAFETY: as above
    if unsafe { DeriveAppContainerSidFromAppContainerName(n.as_ptr(), &mut sid) } == 0 {
        return Some(WinSid(sid));
    }
    None
}

/// A trustee's SID, owned: a profile's container SID, or "cap:<name>"'s capability SID.
fn trustee_sid(name: &[u8], create: bool, last: &mut Vec<u8>) -> Option<Sid> {
    if let Some(cap) = name.strip_prefix(b"cap:") {
        return capability_sid(cap, last);
    }
    let sid = container_sid(name, create)?;
    own_copy(sid.0)
}

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_EXECUTE: u32 = 0x2000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
// what the generic rights become once written on a file object: what an existing rule is compared against
const FILE_READ_EXECUTE: u32 = 0x1200A9;
const FILE_ALL: u32 = 0x1F01FF;

/// A rule may keep its generic bits (an inherit-only rule does): read them as what they mean on a file.
fn map_generic(m: u32) -> u32 {
    let mut r = m & 0x0FFF_FFFF;
    if m & GENERIC_ALL != 0 {
        r |= FILE_ALL;
    }
    if m & GENERIC_READ != 0 {
        r |= 0x120089;
    }
    if m & GENERIC_EXECUTE != 0 {
        r |= 0x1200A0;
    }
    if m & GENERIC_WRITE != 0 {
        r |= 0x120116;
    }
    r
}

const ENV_CAP: usize = 32768;

/// Always in a kept block: SystemRoot, and the three Windows rewrites to the container's own folder when it starts an
/// AppContainer process (without them CreateProcessW fails with 203).
const ENV_ALWAYS: [&[u8]; 4] = [b"SystemRoot", b"TEMP", b"TMP", b"LOCALAPPDATA"];

fn is_always(name: &[u8]) -> bool {
    ENV_ALWAYS.iter().any(|a| a.eq_ignore_ascii_case(name))
}

/// R20: the node's environment block when the grant keeps a list -- ENV_ALWAYS, then each kept name the supervisor
/// holds, as NAME=VALUE, each ended by 0 and the block by one more 0. A name the supervisor does not hold is left out.
fn env_block(s: &Slot) -> Vec<u16> {
    let mut buf = vec![0u16; ENV_CAP];
    let mut n: usize = 0;
    let na = ENV_ALWAYS.len();
    let mut i = 0;
    while i < na + s.keeps.len() {
        let name: &[u8] = if i < na { ENV_ALWAYS[i] } else { &s.keeps[i - na] };
        i += 1;
        if i > na && is_always(name) {
            continue;
        }
        let Some(wn) = w(name) else {
            continue;
        };
        let wlen = wn.len() - 1; // without its ending 0
        // SAFETY: wn is a text ending in 0; a null buffer of size 0 asks for the size.
        let need = unsafe { GetEnvironmentVariableW(wn.as_ptr(), null_mut(), 0) };
        if need <= 1 {
            continue;
        }
        let need_n = usize::try_from(need).unwrap_or(ENV_CAP);
        if n + wlen + 1 + need_n + 2 >= ENV_CAP {
            break;
        }
        buf[n..n + wlen].copy_from_slice(&wn[..wlen]);
        buf[n + wlen] = u16::from(b'=');
        let at = n + wlen + 1;
        // SAFETY: the buffer has room for need units from at (checked above); wn is a text ending in 0.
        let got = unsafe { GetEnvironmentVariableW(wn.as_ptr(), buf[at..].as_mut_ptr(), need) };
        if got == 0 || got >= need {
            continue;
        }
        n = at + usize::try_from(got).unwrap_or(0);
        buf[n] = 0;
        n += 1;
    }
    buf[n] = 0;
    if n == 0 {
        buf[1] = 0;
    }
    buf
}

/// Some(true) for a folder, Some(false) for a file, None when the path cannot be read.
fn is_dir(p: &[u16]) -> Option<bool> {
    // SAFETY: p is a text ending in 0.
    let a = unsafe { GetFileAttributesW(p.as_ptr()) };
    if a == 0xFFFF_FFFF {
        return None;
    }
    Some(a & 0x10 != 0)
}

/// The access mask the path's list gives the SID (0 when it names it nowhere), or None when it cannot be read.
fn rule_mask(p: &[u16], sid: Pvoid) -> Option<u32> {
    let mut dacl: Pvoid = null_mut();
    let mut sd: Pvoid = null_mut();
    // SAFETY: p is a text ending in 0; SE_FILE_OBJECT (1), DACL_SECURITY_INFORMATION (4); dacl and sd are locals.
    if unsafe { GetNamedSecurityInfoW(p.as_ptr(), 1, 4, null_mut(), null_mut(), &mut dacl, null_mut(), &mut sd) } != 0 {
        return None;
    }
    let _sd = Local(sd);
    if dacl.is_null() {
        return Some(0);
    }
    let mut info = AclSizeInfo::default();
    // SAFETY: dacl points into sd, alive until _sd drops; AclSizeInformation (2) fills info.
    if unsafe { GetAclInformation(dacl, addr_of_mut!(info).cast(), size32::<AclSizeInfo>(), 2) } == 0 {
        return None;
    }
    let mut mask: u32 = 0;
    for i in 0..info.count {
        let mut ace: Pvoid = null_mut();
        // SAFETY: i is below the ACL's count of entries.
        if unsafe { GetAce(dacl, i, &mut ace) } == 0 {
            continue;
        }
        let base = ace.cast::<u8>();
        // SAFETY: every ACE begins with a 4-byte header whose first byte is its type.
        let kind = unsafe { *base };
        if kind != 0 {
            continue; // ACCESS_ALLOWED_ACE only
        }
        // SAFETY: an ACCESS_ALLOWED_ACE is the header, a 4-byte mask, then the SID, inside the ACL.
        let ace_mask = unsafe { std::ptr::read_unaligned(base.add(4).cast::<u32>()) };
        // SAFETY: as above: the SID begins 8 bytes into the ACE.
        let here = unsafe { base.add(8) }.cast::<c_void>();
        // SAFETY: both are valid SIDs.
        if unsafe { EqualSid(here, sid) } != 0 {
            mask |= map_generic(ace_mask);
        }
    }
    Some(mask)
}

fn set_rule(p: &[u16], sid: Pvoid, access: u32, mode: i32, dir: bool) -> u32 {
    let mut old: Pvoid = null_mut();
    let mut sd: Pvoid = null_mut();
    // SAFETY: as in rule_mask
    let r = unsafe { GetNamedSecurityInfoW(p.as_ptr(), 1, 4, null_mut(), null_mut(), &mut old, null_mut(), &mut sd) };
    if r != 0 {
        return r;
    }
    let _sd = Local(sd);
    // TRUSTEE_IS_SID (0), TRUSTEE_IS_WELL_KNOWN_GROUP (5); a folder's rule is inherited by files and folders (3)
    let mut ea = ExplicitAccessW {
        access,
        mode,
        inherit: if dir { 3 } else { 0 },
        trustee: TrusteeW { multiple: null_mut(), op: 0, form: 0, ttype: 5, name: sid },
    };
    let mut new_acl: Pvoid = null_mut();
    // SAFETY: one entry; old points into sd, alive until _sd drops; new_acl is a local Windows fills.
    let mut r = unsafe { SetEntriesInAclW(1, &mut ea, old, &mut new_acl) };
    let _new = Local(new_acl);
    if r == 0 {
        // SAFETY: p is a text ending in 0; new_acl is the list SetEntriesInAclW built.
        r = unsafe { SetNamedSecurityInfoW(p.as_ptr(), 1, 4, null_mut(), null_mut(), new_acl, null_mut()) };
    }
    r
}

/// Grants the path unless its list already gives the SID that access: Some(0) left alone, Some(1) written, None on an
/// error (in `err`, but for a path that is not UTF-8, which Zig leaves without a reason too).
fn ensure(err: &mut Vec<u8>, path: &[u8], sid: Pvoid, write: bool) -> Option<u32> {
    let p = w(path)?;
    let Some(dir) = is_dir(&p) else {
        *err = text(&[b"the granted path does not exist: ", clip(path, 200)]);
        return None;
    };
    let want = if write { FILE_ALL } else { FILE_READ_EXECUTE };
    let have = rule_mask(&p, sid).unwrap_or(0);
    if have & want == want {
        return Some(0);
    }
    let access = if write { GENERIC_ALL } else { GENERIC_READ | GENERIC_EXECUTE };
    let r = set_rule(&p, sid, access, 1, dir); // GRANT_ACCESS
    if r != 0 {
        *err = text(&[b"granting ", clip(path, 200), format!(" failed: Windows error {r}").as_bytes()]);
        return None;
    }
    Some(1)
}

/// One of the node's standard handles: the file, or NUL; inheritable.
fn open_std(path: Option<&[u8]>, write: bool) -> Handle {
    let mut sa = SecurityAttributes { len: size32::<SecurityAttributes>(), sd: null_mut(), inherit: 1 };
    let target: &[u8] = path.unwrap_or(b"NUL");
    let Some(p) = w(target) else {
        return INVALID;
    };
    // SAFETY: p is a text ending in 0; sa is a local. Share read and write; create always (2) or open existing (3).
    unsafe {
        if write {
            CreateFileW(p.as_ptr(), GENERIC_WRITE, 3, &mut sa, 2, 0x80, 0)
        } else {
            CreateFileW(p.as_ptr(), GENERIC_READ, 3, &mut sa, 3, 0x80, 0)
        }
    }
}

/// @floatFromInt of a u64, the nearest double, which is what `as f64` gives.
fn u64_f64(x: u64) -> f64 {
    x as f64
}

fn elapsed_ms(t0: Instant) -> f64 {
    let ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
    u64_f64(ns) / 1e6
}

/// @intFromFloat: the whole part, refused (a panic, refused at the seam) when it passes i64, where Zig stops the host.
fn whole_i64(f: f64) -> i64 {
    let t = f.trunc();
    if !(-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&t) {
        panic!("a processor time of {f} (in 100 ns units) passes the largest i64");
    }
    // exact: t is whole and inside i64's range, checked above
    t as i64
}

/// The three standard handles the node inherits, closed when start returns, as boundary.zig's defer closes them.
struct StdHandles {
    h_in: Handle,
    h_out: Handle,
    h_err: Handle,
    same: bool,
}

impl Drop for StdHandles {
    fn drop(&mut self) {
        close(self.h_in);
        close(self.h_out);
        if !self.same {
            close(self.h_err);
        }
    }
}

/// The attribute list, deleted when start returns.
struct AttrList(Pvoid);

impl Drop for AttrList {
    fn drop(&mut self) {
        // SAFETY: the list was initialized by InitializeProcThreadAttributeList and its buffer outlives this guard.
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

pub fn start(s: &mut Slot, last: &mut Vec<u8>, cmdline: &[u8]) -> i64 {
    let t_grant = Instant::now();
    let Some(sid) = container_sid(&s.name, true) else {
        s.error_text = text(&[b"the AppContainer profile '", &s.name, b"' could not be created or found"]);
        return 0;
    };

    for k in 0..s.reads.len() {
        let p = s.reads[k].clone();
        let Some(r) = ensure(&mut s.error_text, &p, sid.0, false) else {
            return 0;
        };
        s.granted += r;
    }
    for k in 0..s.writes.len() {
        let p = s.writes[k].clone();
        let Some(r) = ensure(&mut s.error_text, &p, sid.0, true) else {
            return 0;
        };
        s.granted += r;
    }
    s.grant_ms = elapsed_ms(t_grant);

    // the capabilities: internetClient when the grant asks for the network, and the named ones (rung B4)
    let mut caps: Vec<SidAndAttributes> = Vec::with_capacity(1 + MAX_CAPS);
    let mut capsid = [0u64; 9]; // 68 bytes are asked for, 8-aligned
    let mut owned: Vec<Sid> = Vec::with_capacity(MAX_CAPS);
    if s.network {
        let mut n: u32 = 68;
        // SAFETY: WinCapabilityInternetClientSid (86) into a local buffer of n bytes.
        if unsafe { CreateWellKnownSid(86, null_mut(), capsid.as_mut_ptr().cast(), &mut n) } == 0 {
            s.error_text = format!("the internetClient capability could not be built: Windows error {}", last_error()).into_bytes();
            return 0;
        }
        caps.push(SidAndAttributes { sid: capsid.as_mut_ptr().cast(), attributes: 4 });
    }
    for k in 0..s.caps.len() {
        let name = s.caps[k].clone();
        let Some(b) = capability_sid(&name, last) else {
            s.error_text = last.clone();
            return 0;
        };
        owned.push(b);
    }
    for b in &owned {
        caps.push(SidAndAttributes { sid: b.ptr(), attributes: 4 }); // SE_GROUP_ENABLED
    }
    let mut sc = SecurityCapabilities { container: sid.0, caps: null_mut(), count: 0, reserved: 0 };
    if !caps.is_empty() {
        sc.caps = caps.as_mut_ptr();
        sc.count = u32::try_from(caps.len()).unwrap_or(0);
    }

    // the three standard handles, and ONLY they are inherited
    let h_in = open_std(None, false);
    let h_out = open_std(s.out.as_deref(), true);
    let same = s.err.is_some() && s.out.is_some() && s.err == s.out;
    let h_err = if same { h_out } else { open_std(s.err.as_deref(), true) };
    let _std = StdHandles { h_in, h_out, h_err, same };
    if h_in == INVALID || h_out == INVALID || h_err == INVALID {
        s.error_text = format!("the output files could not be opened: Windows error {}", last_error()).into_bytes();
        return 0;
    }
    let mut inherit: [Handle; 3] = [h_in, h_out, h_err];
    let ninherit: usize = if same { 2 } else { 3 };

    let mut size: usize = 0;
    // SAFETY: a null list asks for the size of a list of 2 attributes.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size) };
    let mut list = vec![0u64; size.div_ceil(8)];
    let lp: Pvoid = list.as_mut_ptr().cast();
    // SAFETY: the buffer holds size bytes, 8-aligned.
    if unsafe { InitializeProcThreadAttributeList(lp, 2, 0, &mut size) } == 0 {
        s.error_text = format!("InitializeProcThreadAttributeList: Windows error {}", last_error()).into_bytes();
        return 0;
    }
    let _attrs = AttrList(lp);
    // SAFETY: PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES (0x20009) and PROC_THREAD_ATTRIBUTE_HANDLE_LIST (0x20002);
    // sc, the SIDs it points to and inherit live until the list is deleted, after CreateProcessW.
    let updated = unsafe {
        UpdateProcThreadAttribute(lp, 0, 0x0002_0009, addr_of_mut!(sc).cast(), std::mem::size_of::<SecurityCapabilities>(), null_mut(), null_mut()) != 0
            && UpdateProcThreadAttribute(lp, 0, 0x0002_0002, inherit.as_mut_ptr().cast(), ninherit * std::mem::size_of::<Handle>(), null_mut(), null_mut()) != 0
    };
    if !updated {
        s.error_text = format!("UpdateProcThreadAttribute: Windows error {}", last_error()).into_bytes();
        return 0;
    }

    let Some(mut cmd) = w(cmdline) else {
        return 0;
    };

    // the job: kill on close, die on an unhandled exception, the active-process, memory and processor limits
    // SAFETY: no attributes, no name.
    let job = unsafe { CreateJobObjectW(null_mut(), null()) };
    if job == 0 {
        s.error_text = format!("CreateJobObject: Windows error {}", last_error()).into_bytes();
        return 0;
    }
    let mut ext = ExtLimit::default();
    ext.basic.flags = 0x2000 | 0x400 | 0x8 | 0x200;
    ext.basic.active = 1 + s.children;
    ext.job_mem = s.memory_mb << 20;
    if s.processor_s > 0.0 {
        ext.basic.flags |= 0x4;
        ext.basic.per_job_time = whole_i64(s.processor_s * 10_000_000.0);
    }
    // SAFETY: a new completion port, associated with no file.
    let port = unsafe { CreateIoCompletionPort(INVALID, 0, 0, 1) };
    let mut assoc = PortAssoc { key: job, port };
    // SAFETY: JobObjectExtendedLimitInformation (9) and JobObjectAssociateCompletionPortInformation (7), from locals.
    let limited = unsafe {
        SetInformationJobObject(job, 9, addr_of_mut!(ext).cast(), size32::<ExtLimit>()) != 0
            && port != 0
            && SetInformationJobObject(job, 7, addr_of_mut!(assoc).cast(), size32::<PortAssoc>()) != 0
    };
    if !limited {
        s.error_text = format!("the job's limits could not be set: Windows error {}", last_error()).into_bytes();
        close(job);
        if port != 0 {
            close(port);
        }
        return 0;
    }

    // R20: a grant that keeps a list gets its own environment block (CREATE_UNICODE_ENVIRONMENT)
    let mut env_buf: Option<Vec<u16>> = if s.env_on { Some(env_block(s)) } else { None };
    let env_ptr: Pvoid = match env_buf.as_mut() {
        Some(b) => b.as_mut_ptr().cast(),
        None => null_mut(),
    };
    let env_flag: u32 = if env_buf.is_some() { 0x400 } else { 0 };

    let mut si = StartupInfoExW {
        si: StartupInfoW {
            cb: size32::<StartupInfoExW>(),
            reserved: null_mut(),
            desktop: null_mut(),
            title: null_mut(),
            x: 0,
            y: 0,
            xsize: 0,
            ysize: 0,
            xchars: 0,
            ychars: 0,
            fill: 0,
            flags: 0x100, // STARTF_USESTDHANDLES
            show: 0,
            reserved2n: 0,
            reserved2: null_mut(),
            stdin: inherit[0],
            stdout: inherit[1],
            stderr: if same { inherit[1] } else { inherit[2] },
        },
        attrs: lp,
    };
    let mut pi = ProcessInformation { process: 0, thread: 0, pid: 0, tid: 0 };
    s.t0 = Some(Instant::now());
    // extended startup info, suspended until it is in the job, no console window
    // SAFETY: cmd is a writable text ending in 0; si carries the attribute list built above; env_ptr is null or a
    // block ending in two 0s; pi is a local Windows fills.
    let created = unsafe {
        CreateProcessW(
            null(),
            cmd.as_mut_ptr(),
            null_mut(),
            null_mut(),
            1,
            0x0008_0000 | 0x4 | 0x0800_0000 | env_flag,
            env_ptr,
            null(),
            addr_of_mut!(si).cast(),
            &mut pi,
        )
    };
    if created == 0 {
        s.error_text = format!("the process could not be started inside the boundary: Windows error {}", last_error()).into_bytes();
        close(job);
        close(port);
        return 0;
    }
    // SAFETY: both are open handles CreateJobObjectW and CreateProcessW answered.
    if unsafe { AssignProcessToJobObject(job, pi.process) } == 0 {
        s.error_text = format!("the process could not be put in its job: Windows error {}", last_error()).into_bytes();
        // SAFETY: pi.process is the open handle of the suspended process just made.
        unsafe { TerminateProcess(pi.process, 1) };
        close(pi.thread);
        close(pi.process);
        close(job);
        close(port);
        return 0;
    }
    // SAFETY: pi.thread is the open handle of the process's suspended first thread.
    unsafe { ResumeThread(pi.thread) };
    close(pi.thread);
    s.process = pi.process;
    s.job = job;
    s.port = port;
    s.pid = pi.pid;
    s.started = true;
    i64::from(pi.pid)
}

fn drain(s: &mut Slot, ms: u32) {
    loop {
        let mut msg: u32 = 0;
        let mut key: usize = 0;
        let mut o: Pvoid = null_mut();
        // SAFETY: s.port is the job's open completion port; the out-parameters are locals.
        if unsafe { GetQueuedCompletionStatus(s.port, &mut msg, &mut key, &mut o, ms) } == 0 {
            return;
        }
        if s.msgs.len() < MAX_MSGS {
            s.msgs.push(msg);
        }
        if msg == 4 {
            return; // ACTIVE_PROCESS_ZERO: the job is empty, nothing follows
        }
    }
}

pub fn wait(s: &mut Slot, ms: u32) -> i64 {
    // SAFETY: s.process is the open handle of the started process.
    if unsafe { WaitForSingleObject(s.process, ms) } != 0 {
        drain(s, 0);
        return 0;
    }
    if let Some(t) = s.t0 {
        s.wall_ms = elapsed_ms(t);
    }
    let mut code: u32 = 0;
    // SAFETY: as above; code is a local.
    unsafe { GetExitCodeProcess(s.process, &mut code) };
    s.exit_code = code;
    let mut q = ExtLimit::default();
    // SAFETY: s.job is the open job; JobObjectExtendedLimitInformation (9) into a local.
    if unsafe { QueryInformationJobObject(s.job, 9, addr_of_mut!(q).cast(), size32::<ExtLimit>(), null_mut()) } != 0 {
        s.peak_mb = u64_f64(u64::try_from(q.peak_job_mem).unwrap_or(u64::MAX)) / 1_048_576.0;
    }
    drain(s, 200);
    s.ended = true;
    1
}

pub fn end_job(s: &mut Slot) {
    // SAFETY: s.job is the open job; 0xC000013A is the code its processes end with.
    unsafe { TerminateJobObject(s.job, 0xC000_013A) };
}

pub fn release(s: &mut Slot) {
    if s.process != 0 {
        close(s.process);
    }
    if s.job != 0 {
        close(s.job); // kill on close: nothing the grant started outlives it
    }
    if s.port != 0 {
        close(s.port);
    }
    s.process = 0;
    s.job = 0;
    s.port = 0;
}

pub fn has_rule(name: &[u8], path: &[u8], last: &mut Vec<u8>) -> i64 {
    let Some(own) = trustee_sid(name, false, last) else {
        return -1;
    };
    let Some(p) = w(path) else {
        return -1;
    };
    match rule_mask(&p, own.ptr()) {
        Some(m) if m != 0 => 1,
        Some(_) => 0,
        None => -1,
    }
}

pub fn revoke(name: &[u8], path: &[u8], last: &mut Vec<u8>) -> i64 {
    let Some(own) = trustee_sid(name, false, last) else {
        return -1;
    };
    let Some(p) = w(path) else {
        return -1;
    };
    let Some(dir) = is_dir(&p) else {
        return 2; // ERROR_FILE_NOT_FOUND
    };
    i64::from(set_rule(&p, own.ptr(), 0, 4, dir)) // REVOKE_ACCESS
}

pub fn ensure_profile(name: &[u8], last: &mut Vec<u8>) -> i64 {
    let Some(n) = w(name) else {
        return -1;
    };
    let mut sid: Pvoid = null_mut();
    // SAFETY: n is a text ending in 0; sid is a local.
    let hr = unsafe { CreateAppContainerProfile(n.as_ptr(), n.as_ptr(), n.as_ptr(), null_mut(), 0, &mut sid) };
    if hr == 0 {
        drop(WinSid(sid));
        return 1;
    }
    let code = hr.cast_unsigned();
    if code == 0x8007_00B7 {
        return 0; // HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)
    }
    *last = text(&[b"CreateAppContainerProfile refused '", name, format!("': HRESULT 0x{code:X}").as_bytes()]);
    -1
}

pub fn grant_path(name: &[u8], path: &[u8], write: bool, last: &mut Vec<u8>) -> i64 {
    let Some(own) = trustee_sid(name, true, last) else {
        if !name.starts_with(b"cap:") {
            *last = text(&[b"the profile '", name, b"' could not be created or found"]);
        }
        return -1;
    };
    let mut err: Vec<u8> = Vec::new();
    match ensure(&mut err, path, own.ptr(), write) {
        Some(r) => i64::from(r),
        None => {
            *last = err;
            -1
        }
    }
}

pub fn rules_left(name: &[u8], path: &[u8], max: i64, last: &mut Vec<u8>, walked: &mut i64) -> i64 {
    let Some(own) = trustee_sid(name, false, last) else {
        return -1;
    };
    let Some(root) = w(path) else {
        return -1;
    };
    let mut left: i64 = 0;
    let Some(top) = rule_mask(&root, own.ptr()) else {
        *last = text(&[b"the access list of ", clip(path, 200), b" cannot be read"]);
        return -1;
    };
    *walked = 1;
    if top != 0 {
        left += 1;
    }
    if !is_dir(&root).unwrap_or(false) {
        return left;
    }
    // the path is UTF-8: w() read it
    let base = String::from_utf8_lossy(path).into_owned();
    // std.fs.openDirAbsolute asserts an absolute path (one with a root), which stops the host on any other: refused
    if !std::path::Path::new(&base).has_root() {
        panic!("rules_left walks an absolute path; {base} is relative");
    }
    let Ok(rd) = std::fs::read_dir(&base) else {
        *last = text(&[b"the folder ", clip(path, 200), b" cannot be walked"]);
        return -1;
    };
    // A pre-order walk, each entry's path relative to the root (None when a name on the way is not UTF-8). It follows a
    // link to a folder, since what lies behind it is reached through this tree, and it enters each real folder once, so
    // a link that leads back cannot hold it. A folder that cannot be opened is counted and passed over. Zig's walk ends
    // without a word at the first link that leads back or nowhere, and answers 0 for a rule left after it.
    let here = std::fs::canonicalize(&base).unwrap_or_else(|_| PathBuf::from(&base));
    let mut entered: HashSet<PathBuf> = HashSet::from([here.clone()]);
    let mut stack: Vec<(std::fs::ReadDir, Option<String>, PathBuf)> = vec![(rd, Some(String::new()), here)];
    while let Some((it, prefix, real)) = stack.last_mut() {
        let Some(Ok(entry)) = it.next() else {
            stack.pop(); // its end, or the rest of it cannot be listed
            continue;
        };
        let name = entry.file_name();
        let rel: Option<String> = match (prefix.as_ref(), name.to_str()) {
            (Some(pre), Some(n)) => Some(format!("{pre}{n}")),
            _ => None,
        };
        let kind = entry.file_type().ok();
        let is_link = kind.is_some_and(|t| t.is_symlink());
        // the real folder this entry is, or leads to
        let folder = if is_link {
            std::fs::canonicalize(entry.path()).ok().filter(|p| p.is_dir())
        } else {
            kind.filter(|t| t.is_dir()).map(|_| real.join(&name))
        };
        let known = folder.as_ref().is_some_and(|f| entered.contains(f));
        if known && !is_link {
            continue; // a link led here before: it is counted, and all it holds
        }
        if max > 0 && *walked >= max {
            break;
        }
        if let Some(p) = rel.as_ref().and_then(|r| w(format!("{base}\\{r}").as_bytes())) {
            *walked += 1;
            if rule_mask(&p, own.ptr()).unwrap_or(0) != 0 {
                left += 1;
            }
        }
        let Some(folder) = folder.filter(|_| !known) else {
            continue;
        };
        // the list read above is the link's own; the folder it leads to has another
        if is_link && let Some(p) = folder.to_str().and_then(|t| w(t.as_bytes())) {
            if max > 0 && *walked >= max {
                break;
            }
            *walked += 1;
            if rule_mask(&p, own.ptr()).unwrap_or(0) != 0 {
                left += 1;
            }
        }
        if let Ok(sub) = std::fs::read_dir(entry.path()) {
            stack.push((sub, rel.map(|r| format!("{r}\\")), folder.clone()));
        }
        entered.insert(folder);
    }
    left
}

pub fn delete_profile(name: &[u8]) -> i64 {
    let Some(n) = w(name) else {
        return -1;
    };
    // SAFETY: n is a text ending in 0.
    i64::from(unsafe { DeleteAppContainerProfile(n.as_ptr()) })
}
