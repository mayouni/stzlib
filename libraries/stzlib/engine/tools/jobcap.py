"""Run a build under a memory cap that holds -- LOGIC-ZIGJ-01 (a), ruled by the Principal 2026-12-02: "Go with (a)".

`zig build -j2` limits how many build STEPS run at once. It does not limit the compiler inside one step: a library's
C and C++ sources are compiled by the compiler's own thread pool, sized from the machine's processor count, and no
compile-step setting reaches it in Zig 0.15.2 (std/Build/Step/Compile.zig passes no -j; a CPU affinity mask does not
change the count Zig reads, measured). So a large vendored library compiles with one compiler per processor.

This tool puts itself, and so every process the command starts, in a Windows JOB OBJECT whose committed memory is
capped. Past the cap an allocation fails: the build stops with an error, and the machine does not run out of page
file. When the command ends it prints the job's peak committed memory and the most processes alive at once.

    python -I jobcap.py --mb 6000 -- zig build -j2 -Ddomains=stz_z3
    python -I jobcap.py --mb 6000 -- python -I <haro>/engine/build_engine.py --dst=<folder> --build stz_z3

Measured on this tool before it was used (2026-12-02): under a 600 MB cap, Python got 500 MB in 100 MB pieces and the
next piece was refused (MemoryError); the reported peak was 616 MB, the interpreter's own memory included. A single
request larger than the cap is refused too, but Windows counts it in the peak: under a 300 MB cap, one 1 GB request
was refused and the peak read 970 MB. A peak above the cap means a request was refused, never that the cap was
passed.

Exit: the command's own code; 3 when the job could not be made (nothing ran).
"""
import ctypes, ctypes.wintypes as wt, subprocess, sys, threading, time

JobObjectBasicAccountingInformation = 1
JobObjectExtendedLimitInformation = 9
JOB_OBJECT_LIMIT_JOB_MEMORY = 0x200
JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x2000


class IO_COUNTERS(ctypes.Structure):
    _fields_ = [(n, ctypes.c_ulonglong) for n in ('ReadOperationCount', 'WriteOperationCount', 'OtherOperationCount',
                                                  'ReadTransferCount', 'WriteTransferCount', 'OtherTransferCount')]


class BASIC_LIMIT(ctypes.Structure):
    _fields_ = [('PerProcessUserTimeLimit', ctypes.c_longlong), ('PerJobUserTimeLimit', ctypes.c_longlong),
                ('LimitFlags', wt.DWORD), ('MinimumWorkingSetSize', ctypes.c_size_t),
                ('MaximumWorkingSetSize', ctypes.c_size_t), ('ActiveProcessLimit', wt.DWORD),
                ('Affinity', ctypes.c_size_t), ('PriorityClass', wt.DWORD), ('SchedulingClass', wt.DWORD)]


class EXTENDED_LIMIT(ctypes.Structure):
    _fields_ = [('BasicLimitInformation', BASIC_LIMIT), ('IoInfo', IO_COUNTERS),
                ('ProcessMemoryLimit', ctypes.c_size_t), ('JobMemoryLimit', ctypes.c_size_t),
                ('PeakProcessMemoryUsed', ctypes.c_size_t), ('PeakJobMemoryUsed', ctypes.c_size_t)]


class BASIC_ACCOUNTING(ctypes.Structure):
    _fields_ = [('TotalUserTime', ctypes.c_longlong), ('TotalKernelTime', ctypes.c_longlong),
                ('ThisPeriodTotalUserTime', ctypes.c_longlong), ('ThisPeriodTotalKernelTime', ctypes.c_longlong),
                ('TotalPageFaultCount', wt.DWORD), ('TotalProcesses', wt.DWORD), ('ActiveProcesses', wt.DWORD),
                ('TotalTerminatedProcesses', wt.DWORD)]


def main(argv):
    if len(argv) < 4 or argv[0] != '--mb' or '--' not in argv:
        print(__doc__)
        return 3
    mb = int(argv[1])
    cmd = argv[argv.index('--') + 1:]
    k32 = ctypes.WinDLL('kernel32', use_last_error=True)
    k32.CreateJobObjectW.restype = wt.HANDLE
    k32.GetCurrentProcess.restype = wt.HANDLE
    job = k32.CreateJobObjectW(None, None)
    if not job:
        print(f'jobcap: CreateJobObject failed ({ctypes.get_last_error()}); nothing ran')
        return 3
    lim = EXTENDED_LIMIT()
    lim.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_JOB_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    lim.JobMemoryLimit = mb * 1024 * 1024
    if not k32.SetInformationJobObject(wt.HANDLE(job), JobObjectExtendedLimitInformation, ctypes.byref(lim), ctypes.sizeof(lim)):
        print(f'jobcap: SetInformationJobObject failed ({ctypes.get_last_error()}); nothing ran')
        return 3
    if not k32.AssignProcessToJobObject(wt.HANDLE(job), wt.HANDLE(k32.GetCurrentProcess())):
        print(f'jobcap: AssignProcessToJobObject failed ({ctypes.get_last_error()}); nothing ran')
        return 3

    peak_active = [0]
    stop = threading.Event()

    def sample():
        acc = BASIC_ACCOUNTING()
        while not stop.is_set():
            if k32.QueryInformationJobObject(wt.HANDLE(job), JobObjectBasicAccountingInformation, ctypes.byref(acc), ctypes.sizeof(acc), None):
                peak_active[0] = max(peak_active[0], acc.ActiveProcesses - 1)  # less this tool itself
            stop.wait(0.25)

    t = threading.Thread(target=sample, daemon=True)
    t.start()
    t0 = time.time()
    code = subprocess.call(cmd)
    stop.set()
    t.join()
    out = EXTENDED_LIMIT()
    k32.QueryInformationJobObject(wt.HANDLE(job), JobObjectExtendedLimitInformation, ctypes.byref(out), ctypes.sizeof(out), None)
    acc = BASIC_ACCOUNTING()
    k32.QueryInformationJobObject(wt.HANDLE(job), JobObjectBasicAccountingInformation, ctypes.byref(acc), ctypes.sizeof(acc), None)
    print(f'jobcap: exit {code}; {time.time() - t0:.0f} s; cap {mb} MB; peak committed {out.PeakJobMemoryUsed / 2**20:.0f} MB '
          f'(largest one process {out.PeakProcessMemoryUsed / 2**20:.0f} MB); most processes alive at once {peak_active[0]} '
          f'(sampled every 0.25 s); processes started {acc.TotalProcesses - 1}')
    return code


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
