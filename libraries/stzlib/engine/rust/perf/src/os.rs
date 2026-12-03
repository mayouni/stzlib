//! The engine's senses of the process and the machine: memory in bytes, CPU time in nanoseconds. Rust's standard
//! library reads none of them, so the system's own calls are declared here, as tcp's poll.rs declares WSAPoll: four
//! kernel32 functions on Windows (what perf.zig declares), /proc and clock_gettime on Linux. Every answer is -1 when
//! the system refuses, as in Zig, and -1 on any other system.

/// The current working set (Windows) or resident set (Linux), in bytes.
pub fn mem_rss() -> i64 {
    imp::mem_rss()
}

/// The peak working set (Windows) or the largest resident set (Linux), in bytes.
pub fn mem_peak() -> i64 {
    imp::mem_peak()
}

/// The machine's physical memory, in bytes.
pub fn sys_mem_total() -> i64 {
    imp::sys_mem_total()
}

/// The machine's available physical memory, in bytes.
pub fn sys_mem_free() -> i64 {
    imp::sys_mem_free()
}

/// The process's CPU time, user and kernel, in nanoseconds.
pub fn cpu_ns() -> i64 {
    imp::cpu_ns()
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
/// A count of bytes or nanoseconds the system answered, as the i64 the seam carries; -1 past i64, which no machine
/// reaches (8 EiB, 292 years).
fn int(x: u64) -> i64 {
    i64::try_from(x).unwrap_or(-1)
}

#[cfg(windows)]
mod imp {
    use super::int;
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        _page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        _quota_peak_paged_pool_usage: usize,
        _quota_paged_pool_usage: usize,
        _quota_peak_non_paged_pool_usage: usize,
        _quota_non_paged_pool_usage: usize,
        _pagefile_usage: usize,
        _peak_pagefile_usage: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        dw_length: u32,
        _dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        _ull_total_page_file: u64,
        _ull_avail_page_file: u64,
        _ull_total_virtual: u64,
        _ull_avail_virtual: u64,
        _ull_avail_extended_virtual: u64,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }

    // K32* exports live in kernel32 since Windows 7, as perf.zig notes: no psapi link needed.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut ProcessMemoryCounters, cb: u32) -> i32;
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
        fn GetProcessTimes(
            process: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }

    fn mem_counters() -> Option<ProcessMemoryCounters> {
        let mut c = ProcessMemoryCounters::default();
        c.cb = u32::try_from(std::mem::size_of::<ProcessMemoryCounters>()).ok()?;
        // SAFETY: GetCurrentProcess answers a pseudo-handle that needs no closing; c is a writable
        // PROCESS_MEMORY_COUNTERS of c.cb bytes, laid out as the Windows header declares it.
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        if ok == 0 { None } else { Some(c) }
    }

    fn mem_status() -> Option<MemoryStatusEx> {
        let mut m = MemoryStatusEx::default();
        m.dw_length = u32::try_from(std::mem::size_of::<MemoryStatusEx>()).ok()?;
        // SAFETY: m is a writable MEMORYSTATUSEX whose dwLength names its size, as the call requires.
        let ok = unsafe { GlobalMemoryStatusEx(&mut m) };
        if ok == 0 { None } else { Some(m) }
    }

    fn usize_int(x: usize) -> i64 {
        u64::try_from(x).map_or(-1, int)
    }

    pub fn mem_rss() -> i64 {
        mem_counters().map_or(-1, |c| usize_int(c.working_set_size))
    }

    pub fn mem_peak() -> i64 {
        mem_counters().map_or(-1, |c| usize_int(c.peak_working_set_size))
    }

    pub fn sys_mem_total() -> i64 {
        mem_status().map_or(-1, |m| int(m.ull_total_phys))
    }

    pub fn sys_mem_free() -> i64 {
        mem_status().map_or(-1, |m| int(m.ull_avail_phys))
    }

    /// A FILETIME counts 100-ns intervals.
    fn ticks(ft: FileTime) -> u64 {
        (u64::from(ft.hi) << 32) | u64::from(ft.lo)
    }

    pub fn cpu_ns() -> i64 {
        let mut c = FileTime::default();
        let mut e = FileTime::default();
        let mut k = FileTime::default();
        let mut u = FileTime::default();
        // SAFETY: the pseudo-handle of this process, and four writable FILETIMEs.
        let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) };
        if ok == 0 {
            return -1;
        }
        // Zig: filetimeToNs(kernel) + filetimeToNs(user), each ticks * 100
        let k_ns = ticks(k).checked_mul(100);
        let u_ns = ticks(u).checked_mul(100);
        match (k_ns, u_ns) {
            (Some(a), Some(b)) => a.checked_add(b).map_or(-1, int),
            _ => -1,
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::int;

    // /proc/self/statm field 2 = resident pages; the page size is 4096 on every Linux target built (perf.zig).
    const PAGE_SIZE: u64 = 4096;

    fn read(path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    pub fn mem_rss() -> i64 {
        let Some(text) = read("/proc/self/statm") else { return -1 };
        let mut it = text.split_ascii_whitespace();
        let _total = it.next();
        it.next()
            .and_then(|pages| pages.parse::<u64>().ok())
            .and_then(|pages| pages.checked_mul(PAGE_SIZE))
            .map_or(-1, int)
    }

    /// The value of `key` in a /proc file of "Key:   value kB" lines, in bytes.
    fn kb_field(path: &str, key: &str) -> i64 {
        let Some(text) = read(path) else { return -1 };
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix(key) {
                let Some(rest) = rest.trim_start().strip_prefix(':') else { continue };
                return rest
                    .split_ascii_whitespace()
                    .next()
                    .and_then(|kb| kb.parse::<u64>().ok())
                    .and_then(|kb| kb.checked_mul(1024))
                    .map_or(-1, int);
            }
        }
        -1
    }

    /// Zig reads getrusage's ru_maxrss (KB); /proc/self/status VmHWM is the same peak resident set, in kB.
    pub fn mem_peak() -> i64 {
        kb_field("/proc/self/status", "VmHWM")
    }

    pub fn sys_mem_total() -> i64 {
        kb_field("/proc/meminfo", "MemTotal")
    }

    pub fn sys_mem_free() -> i64 {
        kb_field("/proc/meminfo", "MemAvailable")
    }

    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }

    const CLOCK_PROCESS_CPUTIME_ID: i32 = 2;

    unsafe extern "C" {
        fn clock_gettime(clock: i32, tp: *mut Timespec) -> i32;
    }

    pub fn cpu_ns() -> i64 {
        let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: ts is a writable timespec of the 64-bit Linux layout; the clock id is the process CPU clock.
        if unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut ts) } != 0 {
            return -1;
        }
        ts.tv_sec.checked_mul(1_000_000_000).and_then(|ns| ns.checked_add(ts.tv_nsec)).unwrap_or(-1)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub fn mem_rss() -> i64 {
        -1
    }
    pub fn mem_peak() -> i64 {
        -1
    }
    pub fn sys_mem_total() -> i64 {
        -1
    }
    pub fn sys_mem_free() -> i64 {
        -1
    }
    pub fn cpu_ns() -> i64 {
        -1
    }
}
