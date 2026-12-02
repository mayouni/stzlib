"""stzlib-logic R8, measure first: Z3 5.3.3 built with zig c++ 0.15.2 for x86_64-windows -- the built library's size
and the build's peak memory at two jobs. Runs Z3's two generators (update_api.py, mk_pat_db.py) as its CMake does,
compiles every library source two at a time (waiting while free memory is under 4 GB), samples every 0.5 s the summed
working set of the compiler processes this run started (descendants only), then links Z3 as a DLL and a program that
solves through z3.h, and the same DLL stripped. Run with -I:
    python -I r8_z3_measure.py <the unpacked z3-z3-5.3.3 tree> <an empty build folder> [-O2 | -Os]
Measured 2026-12-02 (SOFTANZA_LOGIC_CORE.md, "Z3: measured, not vendored (rung R8)")."""
import os, subprocess, sys, time, ctypes, ctypes.wintypes as wt

SRC = os.path.abspath(sys.argv[1])
OUT = os.path.abspath(sys.argv[2])
OPT = sys.argv[3] if len(sys.argv) > 3 else '-O2'   # the optimisation level: -O2 (measured first) or -Os
GEN = os.path.join(OUT, 'gen')
for d in ['obj', 'gen/api', 'gen/ast/pattern', 'gen/util']:
    os.makedirs(os.path.join(OUT, d), exist_ok=True)

# ---- the generators, as Z3's CMake runs them
api_headers = [os.path.join(SRC, 'src', 'api', h) for h in ['z3_api.h', 'z3_ast_containers.h', 'z3_algebraic.h', 'z3_polynomial.h', 'z3_rcf.h', 'z3_fixedpoint.h', 'z3_optimization.h', 'z3_fpa.h', 'z3_spacer.h']]
r = subprocess.run([sys.executable, os.path.join(SRC, 'scripts', 'update_api.py')] + api_headers + ['--api_output_dir', os.path.join(GEN, 'api')], capture_output=True, text=True)
if r.returncode != 0: print('update_api failed', r.stderr[-800:]); sys.exit(1)
r = subprocess.run([sys.executable, os.path.join(SRC, 'scripts', 'mk_pat_db.py'), os.path.join(SRC, 'src', 'ast', 'pattern', 'database.smt2'), os.path.join(GEN, 'ast', 'pattern', 'database.h')], capture_output=True, text=True)
if r.returncode != 0: print('mk_pat_db failed', r.stderr[-800:]); sys.exit(1)
ver = open(os.path.join(SRC, 'src', 'util', 'z3_version.h.in'), encoding='utf-8').read()
ver = ver.replace('@Z3_VERSION_MAJOR@', '5').replace('@Z3_VERSION_MINOR@', '3').replace('@Z3_VERSION_PATCH@', '3').replace('@Z3_VERSION_TWEAK@', '0').replace('@Z3_FULL_VERSION@', '"Z3 5.3.3.0"')
assert '@' not in ver, ver
open(os.path.join(GEN, 'util', 'z3_version.h'), 'w', newline='\n').write(ver)
print('generated:', sorted(os.listdir(os.path.join(GEN, 'api'))), 'database.h', 'z3_version.h', flush=True)

# ---- the library's sources: every .cpp under src but the shell, the tests and the language bindings
sources = []
for dp, dn, fn in os.walk(os.path.join(SRC, 'src')):
    rel = os.path.relpath(dp, os.path.join(SRC, 'src')).replace(os.sep, '/')
    if rel.split('/')[0] in ('shell', 'test') or (rel.startswith('api/') and rel != 'api'):
        continue
    for f in fn:
        if f.endswith('.cpp'):
            sources.append(os.path.join(dp, f))
sources.sort()
# api/dll (the DLL's own component in Z3's CMake) and the two sources update_api.py generated
sources += [os.path.join(SRC, 'src', 'api', 'dll', 'dll.cpp'), os.path.join(GEN, 'api', 'api_commands.cpp'), os.path.join(GEN, 'api', 'api_log_macros.cpp')]
print(f'{len(sources)} sources', flush=True)
flags = ['-target', 'x86_64-windows-gnu', '-std=c++20', OPT, '-DNDEBUG', '-D_MP_INTERNAL', '-D_EXTERNAL_RELEASE', '-D_WINDOWS', '-D_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR', '-fno-sanitize=undefined', '-w',
         '-I' + os.path.join(SRC, 'src'), '-I' + GEN, '-I' + os.path.join(GEN, 'api')]

# ---- memory: free physical, and the working sets of this run's compiler processes
class MEM(ctypes.Structure):
    _fields_ = [('dwLength', ctypes.c_ulong), ('dwMemoryLoad', ctypes.c_ulong), ('ullTotalPhys', ctypes.c_ulonglong), ('ullAvailPhys', ctypes.c_ulonglong),
                ('ullTotalPageFile', ctypes.c_ulonglong), ('ullAvailPageFile', ctypes.c_ulonglong), ('ullTotalVirtual', ctypes.c_ulonglong),
                ('ullAvailVirtual', ctypes.c_ulonglong), ('ullAvailExtendedVirtual', ctypes.c_ulonglong)]
def free_gb():
    m = MEM(); m.dwLength = ctypes.sizeof(MEM); ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(m)); return m.ullAvailPhys / 2**30

class PE32(ctypes.Structure):
    _fields_ = [('dwSize', wt.DWORD), ('cntUsage', wt.DWORD), ('th32ProcessID', wt.DWORD), ('th32DefaultHeapID', ctypes.c_void_p), ('th32ModuleID', wt.DWORD),
                ('cntThreads', wt.DWORD), ('th32ParentProcessID', wt.DWORD), ('pcPriClassBase', ctypes.c_long), ('dwFlags', wt.DWORD), ('szExeFile', ctypes.c_char * 260)]
class PMC(ctypes.Structure):
    _fields_ = [('cb', wt.DWORD), ('PageFaultCount', wt.DWORD), ('PeakWorkingSetSize', ctypes.c_size_t), ('WorkingSetSize', ctypes.c_size_t),
                ('QuotaPeakPagedPoolUsage', ctypes.c_size_t), ('QuotaPagedPoolUsage', ctypes.c_size_t), ('QuotaPeakNonPagedPoolUsage', ctypes.c_size_t),
                ('QuotaNonPagedPoolUsage', ctypes.c_size_t), ('PagefileUsage', ctypes.c_size_t), ('PeakPagefileUsage', ctypes.c_size_t)]
k32 = ctypes.windll.kernel32
psapi = ctypes.windll.psapi
k32.OpenProcess.restype = wt.HANDLE
k32.CreateToolhelp32Snapshot.restype = wt.HANDLE
def descendants_ws(roots):
    snap = k32.CreateToolhelp32Snapshot(2, 0)
    e = PE32(); e.dwSize = ctypes.sizeof(PE32)
    parent = {}
    ok = k32.Process32First(snap, ctypes.byref(e))
    while ok:
        parent[e.th32ProcessID] = e.th32ParentProcessID
        ok = k32.Process32Next(snap, ctypes.byref(e))
    k32.CloseHandle(snap)
    mine = set(roots); grew = True
    while grew:
        grew = False
        for pid, pp in parent.items():
            if pp in mine and pid not in mine:
                mine.add(pid); grew = True
    total = 0; single = 0
    for pid in mine:
        h = k32.OpenProcess(0x0400 | 0x0010, False, pid)
        if not h: continue
        c = PMC(); c.cb = ctypes.sizeof(PMC)
        if psapi.GetProcessMemoryInfo(h, ctypes.byref(c), c.cb):
            total += c.WorkingSetSize; single = max(single, c.WorkingSetSize)
        k32.CloseHandle(h)
    return total, single

def obj_of(s):
    base = GEN if s.startswith(GEN) else SRC
    return os.path.join(OUT, 'obj', ('gen_' if base == GEN else '') + os.path.relpath(s, base).replace(os.sep, '_') + '.o')

t0 = time.time()
objs, fails, running, queue = [], [], [], list(sources)
peak_total = 0; peak_single = 0; peak_file = ''; last_sample = 0
while queue or running:
    while queue and len(running) < 2:
        if free_gb() < 4.0:
            time.sleep(5); break
        s = queue.pop(0); o = obj_of(s)
        if os.path.exists(o) and os.path.getmtime(o) > os.path.getmtime(s):
            objs.append(o); continue
        log = open(o + '.log', 'w')
        p = subprocess.Popen(['zig', 'c++', '-c'] + flags + [s, '-o', o], stdout=log, stderr=subprocess.STDOUT)
        log.close()
        running.append((s, o, p))
    if time.time() - last_sample >= 0.5 and running:
        last_sample = time.time()
        tot, single = descendants_ws([p.pid for _, _, p in running])
        if tot > peak_total: peak_total = tot
        if single > peak_single: peak_single = single; peak_file = ' + '.join(os.path.basename(s) for s, _, _ in running)
    for item in list(running):
        s, o, p = item
        if p.poll() is not None:
            running.remove(item)
            if p.returncode == 0:
                objs.append(o)
                if len(objs) % 50 == 0: print(f'  {len(objs)} compiled, {time.time() - t0:.0f} s, peak so far {peak_total / 2**20:.0f} MB', flush=True)
            else:
                out = open(o + '.log', encoding='utf-8', errors='replace').read()
                first = next((l for l in out.splitlines() if 'error' in l), out[:300])
                fails.append((os.path.relpath(s, SRC), first.strip()))
    time.sleep(0.1)
build_s = time.time() - t0
print(f'compiled {len(objs)} of {len(sources)} sources in {build_s:.0f} s', flush=True)
print(f'build peak at two jobs: {peak_total / 2**20:.0f} MB summed working set; largest single compile {peak_single / 2**20:.0f} MB ({peak_file})', flush=True)
for f, e in fails[:30]:
    print('  FAIL', f, '::', e[:220])
if fails:
    print(f'{len(fails)} failures'); sys.exit(1)
print(f'object bytes {sum(os.path.getsize(o) for o in objs):,}', flush=True)

# ---- link: the library as a DLL (its size is the measure), and a program that solves through z3.h
dll = os.path.join(OUT, 'z3probe.dll')
rsp = os.path.join(OUT, 'objs.rsp')
open(rsp, 'w').write('\n'.join('"' + o.replace(os.sep, '/') + '"' for o in objs))
r = subprocess.run(['zig', 'c++', '-target', 'x86_64-windows-gnu', '-shared', OPT, '@' + rsp, '-ldbghelp', '-o', dll], capture_output=True, text=True)
if r.returncode != 0:
    print('DLL LINK FAILED', r.stdout[-1500:], r.stderr[-1500:]); sys.exit(1)
print(f'DLL {os.path.getsize(dll):,} bytes', flush=True)
r = subprocess.run(['zig', 'c++', '-target', 'x86_64-windows-gnu', '-shared', OPT, '@' + rsp, '-ldbghelp', '-s', '-o', dll.replace('.dll', '_stripped.dll')], capture_output=True, text=True)
if r.returncode == 0:
    print(f'DLL stripped {os.path.getsize(dll.replace(".dll", "_stripped.dll")):,} bytes', flush=True)
test = os.path.join(OUT, 'solve.c')
open(test, 'w').write(r'''
#include <stdio.h>
#include "z3.h"
int main(void) {
  Z3_config cfg = Z3_mk_config(); Z3_context ctx = Z3_mk_context(cfg); Z3_del_config(cfg);
  const char* r = Z3_eval_smtlib2_string(ctx, "(declare-const x Int) (declare-const y Int) (assert (> x 2)) (assert (< (+ x y) 1)) (check-sat) (get-value (x y))");
  printf("%s", r);
  const char* u = Z3_eval_smtlib2_string(ctx, "(reset) (declare-const p Bool) (assert (and p (not p))) (check-sat)");
  printf("%s", u);
  Z3_del_context(ctx);
  return 0;
}
''')
exe = os.path.join(OUT, 'solve.exe')
r = subprocess.run(['zig', 'c++', '-target', 'x86_64-windows-gnu', OPT, '-I' + os.path.join(SRC, 'src', 'api'), '-x', 'c', test, '-x', 'none', '@' + rsp, '-ldbghelp', '-o', exe], capture_output=True, text=True)
if r.returncode != 0:
    print('EXE LINK FAILED', r.stderr[-1500:]); sys.exit(1)
print(f'program {os.path.getsize(exe):,} bytes', flush=True)
run = subprocess.run([exe], capture_output=True, text=True, timeout=120)
print(run.stdout.strip(), run.stderr.strip()[:300])
