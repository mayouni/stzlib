//! Commands, child processes, the environment, the working folder and the host, ported from `engine/src/system.zig`
//! and `ring_bridge_system.zig` at stzlib 9f08c4dec, function for function.
//!
//! A command runs as the Zig runs it: through the shell (`cmd.exe /c <command>` on Windows, `/bin/sh -c` elsewhere)
//! for run, run_xt, exec and spawn; from an argument list, no shell between, for run_argv and spawn_argv (the
//! arguments joined by a zero byte, the program first). No console window is made; the child's standard input is
//! the host's. A command that cannot start answers "", -1, or the null handle 0.
//!
//! The environment read and written is the system's own store (GetEnvironmentVariableW / SetEnvironmentVariableW),
//! the one a child inherits.
//!
//! Differences from the Zig, each in the group's report:
//! * an exit code is the system's whole code (Windows: the 32-bit one, as an unsigned number). Zig's std cuts it to
//!   its low 8 bits in run, run_xt, run_argv, exec and wait (`exit 300` answers 44), and wait_for masks it to 31
//!   bits; here all six answer 300;
//! * output is answered whole and both streams are read together; the Zig reads at most 10 MiB of standard output,
//!   then at most 1 MiB of standard error, one after the other, and a child that fills its error pipe first blocks
//!   it for ever;
//! * env reads the same store as env_get: the Zig reads the C runtime's copy, made at start, which does not see what
//!   env_set writes; env, hostname and username answer a value of any length (the Zig: 4,096 and 256 bytes, then "");
//! * a name or a value holding a zero byte is not set (0); the Zig sets it cut at the zero byte;
//! * wait_for of more milliseconds than 32 bits hold is refused; the Zig's conversion stops the host;
//! * read_stdout_available is carried on Windows only (the Zig's POSIX branch was never run either).

use std::ffi::OsStr;
use std::io::Read;
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::{Mutex, MutexGuard};

/// CREATE_NO_WINDOW (winbase.h line 440)
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const CHUNK: usize = 65536;

fn shell() -> (&'static str, &'static str) {
    if cfg!(windows) { ("cmd.exe", "/c") } else { ("/bin/sh", "-c") }
}

/// The text of an argument as the system takes it; None when it is not UTF-8 on Windows (Zig's std fails there).
#[cfg(unix)]
fn os(b: &[u8]) -> Option<&OsStr> {
    use std::os::unix::ffi::OsStrExt;
    Some(OsStr::from_bytes(b))
}

#[cfg(not(unix))]
fn os(b: &[u8]) -> Option<&OsStr> {
    std::str::from_utf8(b).ok().map(OsStr::new)
}

fn no_window(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = c;
}

/// The command of a program and its arguments; None when one is no text the system takes.
fn command_of(argv: &[&[u8]]) -> Option<Command> {
    let (first, rest) = argv.split_first()?;
    let mut c = Command::new(os(first)?);
    for a in rest {
        c.arg(os(a)?);
    }
    no_window(&mut c);
    Some(c)
}

fn shell_argv(cmd: &[u8]) -> [&[u8]; 3] {
    let (name, flag) = shell();
    [name.as_bytes(), flag.as_bytes(), cmd]
}

/// The arguments packed with zero bytes between them; None when there is no program.
fn unpack(packed: &[u8]) -> Option<Vec<&[u8]>> {
    let v: Vec<&[u8]> = packed.split(|&b| b == 0).collect();
    if packed.is_empty() || v.first().is_none_or(|a| a.is_empty()) {
        return None;
    }
    Some(v)
}

/// The exit code as the system gives it: on Windows the 32-bit code read unsigned; -1 for a child ended otherwise.
fn code_of(s: ExitStatus) -> i64 {
    match s.code() {
        Some(c) if cfg!(windows) => i64::from(u32::from_ne_bytes(c.to_ne_bytes())),
        Some(c) => i64::from(c),
        None => -1,
    }
}

/// One run: standard output, the exit code, standard error.
pub struct Run {
    pub out: Vec<u8>,
    pub code: i64,
    pub err: Vec<u8>,
}

fn failed() -> Run {
    Run { out: Vec::new(), code: -1, err: Vec::new() }
}

fn run_argv_list(argv: &[&[u8]]) -> Run {
    let Some(mut c) = command_of(argv) else { return failed() };
    c.stdin(Stdio::inherit()).stdout(Stdio::piped()).stderr(Stdio::piped());
    match c.output() {
        Ok(o) => Run { out: o.stdout, code: code_of(o.status), err: o.stderr },
        Err(_) => failed(),
    }
}

/// stdout of the command through the shell; "" when it cannot run.
pub fn run(cmd: &[u8]) -> Vec<u8> {
    if cmd.is_empty() {
        return Vec::new();
    }
    run_argv_list(&shell_argv(cmd)).out
}

/// [ stdout, exit code, stderr ] of one run through the shell; [ "", -1, "" ] when it cannot run.
pub fn run_xt(cmd: &[u8]) -> Run {
    if cmd.is_empty() {
        return failed();
    }
    run_argv_list(&shell_argv(cmd))
}

/// [ stdout, exit code, stderr ] of one run of a program from its arguments, no shell between.
pub fn run_argv(packed: &[u8]) -> Run {
    match unpack(packed) {
        Some(v) => run_argv_list(&v),
        None => failed(),
    }
}

/// The exit code of the command through the shell, its output the host's own; -1 when it cannot run.
pub fn exec(cmd: &[u8]) -> i64 {
    if cmd.is_empty() {
        return -1;
    }
    let Some(mut c) = command_of(&shell_argv(cmd)) else { return -1 };
    c.status().map_or(-1, code_of)
}

/// Opens a file or folder in its default application; no shell sees the path. 0, or -1 a bad path, -2 a path the
/// system cannot take, -3 the launch failed.
pub fn open_default(p: &[u8]) -> i32 {
    if p.is_empty() || p.contains(&0) {
        return -1;
    }
    open_with_system(p)
}

#[cfg(windows)]
fn open_with_system(p: &[u8]) -> i32 {
    use crate::ffi;
    let Ok(s) = std::str::from_utf8(p) else { return -2 };
    let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let op: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: both texts are NUL-ended UTF-16 and live through the call; no window, parameters or folder are named.
    let r = unsafe {
        ffi::ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            ffi::SW_SHOWNORMAL,
        )
    };
    if r > 32 { 0 } else { -3 }
}

#[cfg(not(windows))]
fn open_with_system(p: &[u8]) -> i32 {
    let opener: &[u8] = if cfg!(target_os = "macos") { b"open" } else { b"xdg-open" };
    // a path that begins with '-' would be read as an option: make it ./-x
    let arg: Vec<u8> = if p[0] == b'-' { [b"./".as_slice(), p].concat() } else { p.to_vec() };
    let Some(mut c) = command_of(&[opener, &arg]) else { return -2 };
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    match c.status() {
        Ok(s) if s.success() => 0,
        _ => -3,
    }
}

// ---- the environment ------------------------------------------------------------------------------------------------

/// A variable's value from the system's store, its bytes as the system holds them (UTF-8); None when it is not
/// there or the name is none the store can hold.
fn var(name: &[u8]) -> Option<Vec<u8>> {
    if name.is_empty() || name.contains(&0) || name.contains(&b'=') {
        return None;
    }
    std::env::var_os(os(name)?).map(|v| v.into_encoded_bytes())
}

/// env: the variable's value, "" when it is not there.
pub fn env(name: &[u8]) -> Vec<u8> {
    var(name).unwrap_or_default()
}

/// env_get: the same; an empty value is "".
pub fn env_get(name: &[u8]) -> Vec<u8> {
    var(name).unwrap_or_default()
}

/// Sets a variable in the store a child inherits. 1, or 0 when it cannot be set.
pub fn env_set(name: &[u8], value: &[u8]) -> i32 {
    if name.is_empty() || name.contains(&0) || value.contains(&0) {
        return 0;
    }
    set_var(name, Some(value))
}

pub fn env_unset(name: &[u8]) -> i32 {
    if name.is_empty() || name.contains(&0) {
        return 0;
    }
    set_var(name, None)
}

#[cfg(windows)]
fn set_var(name: &[u8], value: Option<&[u8]>) -> i32 {
    use crate::ffi;
    let Ok(n) = std::str::from_utf8(name) else { return 0 };
    let wn: Vec<u16> = n.encode_utf16().chain(std::iter::once(0)).collect();
    let wv: Option<Vec<u16>> = match value {
        Some(v) => match std::str::from_utf8(v) {
            Ok(s) => Some(s.encode_utf16().chain(std::iter::once(0)).collect()),
            Err(_) => return 0,
        },
        None => None,
    };
    let vp = wv.as_ref().map_or(std::ptr::null(), |w| w.as_ptr());
    // SAFETY: wn is a NUL-ended UTF-16 name and vp a NUL-ended value or null (which deletes the variable); both live
    // through the call.
    let ok = unsafe { ffi::SetEnvironmentVariableW(wn.as_ptr(), vp) };
    i32::from(ok != 0)
}

#[cfg(unix)]
fn set_var(name: &[u8], value: Option<&[u8]>) -> i32 {
    use crate::ffi;
    let Ok(n) = std::ffi::CString::new(name) else { return 0 };
    match value {
        Some(v) => {
            let Ok(v) = std::ffi::CString::new(v) else { return 0 };
            // SAFETY: both are NUL-ended C texts that live through the call.
            i32::from(unsafe { ffi::setenv(n.as_ptr(), v.as_ptr(), 1) } == 0)
        }
        None => {
            // SAFETY: n is a NUL-ended C text that lives through the call.
            unsafe {
                ffi::unsetenv(n.as_ptr());
            }
            1
        }
    }
}

/// The whole environment, "KEY=VALUE" each.
pub fn env_list() -> Vec<Vec<u8>> {
    std::env::vars_os()
        .map(|(k, v)| {
            let mut e = k.into_encoded_bytes();
            e.push(b'=');
            e.extend_from_slice(&v.into_encoded_bytes());
            e
        })
        .collect()
}

// ---- the working folder, the host ---------------------------------------------------------------------------------

pub fn cwd_get() -> Vec<u8> {
    std::env::current_dir().map(|p| p.into_os_string().into_encoded_bytes()).unwrap_or_default()
}

pub fn cwd_set(p: &[u8]) -> i32 {
    if p.is_empty() {
        return 0;
    }
    let Some(path) = os(p) else { return 0 };
    i32::from(std::env::set_current_dir(path).is_ok())
}

/// The machine's name: COMPUTERNAME on Windows, gethostname elsewhere.
pub fn hostname() -> Vec<u8> {
    if cfg!(windows) {
        return env_get(b"COMPUTERNAME");
    }
    host_name()
}

#[cfg(unix)]
fn host_name() -> Vec<u8> {
    let mut buf = [0u8; 256];
    // SAFETY: buf holds 256 bytes, the length passed.
    if unsafe { crate::ffi::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return Vec::new();
    }
    let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    buf[..n].to_vec()
}

#[cfg(not(unix))]
fn host_name() -> Vec<u8> {
    Vec::new()
}

pub fn username() -> Vec<u8> {
    env_get(if cfg!(windows) { b"USERNAME" } else { b"USER" })
}

pub fn cpu_count() -> i32 {
    std::thread::available_parallelism().map_or(-1, |n| i32::try_from(n.get()).unwrap_or(i32::MAX))
}

pub fn is_windows() -> i32 {
    i32::from(cfg!(windows))
}

pub fn is_linux() -> i32 {
    i32::from(cfg!(target_os = "linux"))
}

pub fn is_macos() -> i32 {
    i32::from(cfg!(target_os = "macos"))
}

// ---- a managed child process --------------------------------------------------------------------------------------
// STARTED, its output READ while it runs, then WAITED on or KILLED. Read stdout to its end, then wait: a child that
// fills its stderr pipe while only stdout is drained can block, as in the Zig.

struct Proc {
    child: Child,
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    waited: bool,
    exit_code: i64,
}

/// A child process, kept in Haro's handle table.
pub struct Process {
    inner: Mutex<Proc>,
}

impl Process {
    fn lock(&self) -> MutexGuard<'_, Proc> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Drop for Proc {
    /// A dropped handle never leaves a process running: one not waited for is killed and reaped.
    fn drop(&mut self) {
        if !self.waited {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn start(mut c: Command) -> Option<Process> {
    c.stdin(Stdio::inherit()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().ok()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    Some(Process { inner: Mutex::new(Proc { child, stdout, stderr, waited: false, exit_code: -1 }) })
}

/// The command through the shell, started; None (the null handle) when it cannot start.
pub fn spawn(cmd: &[u8]) -> Option<Process> {
    if cmd.is_empty() {
        return None;
    }
    start(command_of(&shell_argv(cmd))?)
}

/// A program from its arguments, no shell between, in the folder `cwd` (empty: the host's).
pub fn spawn_argv(packed: &[u8], cwd: &[u8]) -> Option<Process> {
    let v = unpack(packed)?;
    let mut c = command_of(&v)?;
    if !cwd.is_empty() {
        c.current_dir(os(cwd)?);
    }
    start(c)
}

/// One read of at most 64 KiB, waiting for at least a byte; "" at the end, on an error, or for no process.
fn read_some<R: Read>(r: Option<&mut R>) -> Vec<u8> {
    let Some(r) = r else { return Vec::new() };
    let mut buf = vec![0u8; CHUNK];
    match r.read(&mut buf) {
        Ok(n) => {
            buf.truncate(n);
            buf
        }
        Err(_) => Vec::new(),
    }
}

pub fn read_stdout(p: Option<&Process>) -> Vec<u8> {
    let Some(p) = p else { return Vec::new() };
    read_some(p.lock().stdout.as_mut())
}

pub fn read_stderr(p: Option<&Process>) -> Vec<u8> {
    let Some(p) = p else { return Vec::new() };
    read_some(p.lock().stderr.as_mut())
}

/// What read_stdout_available answers: the bytes there, or a number -- 0 nothing yet, -2 the stream ended, -1 an
/// error or no process.
pub enum Avail {
    Bytes(Vec<u8>),
    Code(i64),
}

pub fn read_stdout_available(p: Option<&Process>) -> Avail {
    let Some(p) = p else { return Avail::Code(-1) };
    let mut g = p.lock();
    let Some(out) = g.stdout.as_mut() else { return Avail::Code(-1) };
    available(out)
}

#[cfg(windows)]
fn available(out: &mut ChildStdout) -> Avail {
    use std::os::windows::io::AsRawHandle;
    let mut avail: u32 = 0;
    // SAFETY: the handle is the pipe this ChildStdout owns, live for the call; only the count of bytes waiting is
    // asked, none is read.
    let ok = unsafe {
        crate::ffi::PeekNamedPipe(
            out.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &raw mut avail,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Avail::Code(-2);
    }
    if avail == 0 {
        return Avail::Code(0);
    }
    let want = usize::try_from(avail).map_or(CHUNK, |a| a.min(CHUNK));
    let mut buf = vec![0u8; want];
    match out.read(&mut buf) {
        Ok(0) => Avail::Code(-2),
        Ok(n) => {
            buf.truncate(n);
            Avail::Bytes(buf)
        }
        Err(_) => Avail::Code(-1),
    }
}

#[cfg(not(windows))]
fn available(_out: &mut ChildStdout) -> Avail {
    Avail::Code(-1)
}

/// Waits for the child to end and answers its exit code, remembered for a second call; the pipes are closed, as
/// Zig's wait closes them. -1 on an error or for no process.
pub fn wait(p: Option<&Process>) -> i64 {
    let Some(p) = p else { return -1 };
    let mut g = p.lock();
    if g.waited {
        return g.exit_code;
    }
    let Ok(s) = g.child.wait() else { return -1 };
    g.waited = true;
    g.exit_code = code_of(s);
    g.stdout = None;
    g.stderr = None;
    g.exit_code
}

/// Waits up to `ms` milliseconds (none for 0 or less): the exit code once the child has ended, -2 while it runs, -1
/// on an error. THE PIPES STAY OPEN, so what the child wrote before it ended can still be read.
pub fn wait_for(p: Option<&Process>, ms: i64) -> Result<i64, String> {
    let ms = if ms <= 0 { 0 } else { u32::try_from(ms).map_err(|_| format!("{ms} milliseconds pass the largest wait, {}", u32::MAX))? };
    let Some(p) = p else { return Ok(-1) };
    let mut g = p.lock();
    if g.waited {
        return Ok(g.exit_code);
    }
    Ok(wait_ms(&mut g, ms))
}

#[cfg(windows)]
fn wait_ms(g: &mut Proc, ms: u32) -> i64 {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: the handle is the child's process handle, owned by `g.child` and live for the call.
    let r = unsafe { crate::ffi::WaitForSingleObject(g.child.as_raw_handle(), ms) };
    if r == crate::ffi::WAIT_TIMEOUT {
        return -2;
    }
    match g.child.try_wait() {
        Ok(Some(s)) => {
            g.waited = true;
            g.exit_code = code_of(s);
            g.exit_code
        }
        _ => -1,
    }
}

#[cfg(not(windows))]
fn wait_ms(g: &mut Proc, ms: u32) -> i64 {
    let mut waited: u32 = 0;
    loop {
        match g.child.try_wait() {
            Ok(Some(s)) => {
                g.waited = true;
                g.exit_code = code_of(s);
                return g.exit_code;
            }
            Ok(None) => {}
            Err(_) => return -1,
        }
        if waited >= ms {
            return -2;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        waited = waited.saturating_add(5);
    }
}

/// Ends the child now: 1, or 0 when it cannot (one that already ended and was not waited for: Zig's
/// AlreadyTerminated). 1 for a child already waited for. 0 for no process.
pub fn kill(p: Option<&Process>) -> i32 {
    let Some(p) = p else { return 0 };
    let mut g = p.lock();
    if g.waited {
        return 1;
    }
    if let Ok(Some(_)) = g.child.try_wait() {
        return 0;
    }
    if g.child.kill().is_err() {
        return 0;
    }
    g.waited = true;
    g.exit_code = g.child.wait().map_or(-1, code_of);
    g.stdout = None;
    g.stderr = None;
    1
}

/// The child's process id; -1 for no process.
pub fn pid(p: Option<&Process>) -> i64 {
    p.map_or(-1, |p| i64::from(p.lock().child.id()))
}

/// Takes the process out of Haro's handle table; dropping it kills a child still running.
pub fn free(p: Option<Process>) {
    drop(p);
}
