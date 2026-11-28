# The RENDER RATCHET: a drift gate for the test files whose output is a picture.
#
# promises.py reads inline `#--> value` annotations. 298 test files carry an
# arrow that was left EMPTY, and measured over the 153 unambiguous ones, 102 of
# them are empty for a reason that filling cannot fix:
#
#     57 print a box-drawing RENDER (a calendar, a table, an org chart)
#     45 print more than ten lines (graph/74 prints 174)
#
# The blank is the author declining to paste a 25-line calendar into a comment,
# not an oversight. A further 88 cannot carry an inline promise at ALL, whatever
# is written in them, because promises.py:73 requires a `?` line directly above
# the arrow and their printing site is `.Show()` or a bare call.
#
# So this gate compares the file's WHOLE OUTPUT against a stored artefact. It
# needs no `?` line, no arrow, and no particular arrow count, which is exactly
# why it reaches the files the inline harness structurally cannot.
#
# WHAT IT CLOSES, AND WHAT IT DOES NOT.
#
# It closes DRIFT. Column padding, box-drawing junctions and unicode display
# width break silently and no existing assertion in this library sees them.
#
# It closes NOTHING ABOUT CORRECTNESS, and the house law is blunt about why:
# "a comparison proves SAMENESS, never RIGHTNESS" (PERCEPTION.md). Its worked
# example is this exact shape -- a cross-tier guard passing 26 assertions that
# prove a browser and a desktop render the identical motif, every one of which
# two tiers rendering the same WRONG motif also passes. A baseline captured from
# a run is a record of what the code DOES. Nobody has judged it.
#
# That is why every entry carries a `judged` flag and why `render-unjudged` is a
# standing WARNING: the perceptual debt is counted, it can only shrink, and it is
# paid a few entries at a time instead of in one impossible sitting of 102.
#
# WHY A RATCHET AND NOT A GOLDEN-FILE TOOL.
#
# base/meta/stzDocGate.ring already carries the house's ratchet contract, and one
# of its properties matters more than anything else here:
#
#     "StzDocGateBaselineUpdate never ADDS a key: it keeps the baseline roots
#      that still fail, so a regression of a written method shows as a doc-floor
#      error and cannot be hidden by running the update."
#
# Every snapshot tool I would otherwise have written does the opposite. Its
# `--update` re-blesses whatever it currently sees, so the first person who runs
# it to clear a red build launders the regression into the new truth. Transposed
# to renders, the property is NEVER OVERWRITES A KEY:
#
#     --seed            captures entries that do NOT exist yet. Never touches one
#                       that does.
#     --accept <file>   overwrites ONE named entry, and prints the diff it is
#                       about to bless. There is deliberately no --accept-all.
#
# Findings come out in the house shape so they can be ingested beside the other
# gates rather than read as a parallel contract (perf-law 9, CLAUDE.md):
#
#     [ rule, subject, where, severity, message ]
#
#     render-drift      ERROR    the stored render and the current output differ
#     render-gone       ERROR    a baseline entry whose file no longer renders
#     render-new        WARNING  a render-shaped file with no baseline entry, so
#                                new renders cannot silently escape coverage
#     render-unjudged   WARNING  a baseline entry no human has ever looked at
#
# COST. promises.py:298 does `continue` BEFORE calling run(), so a file with no
# readable promise is never executed by it at all -- the output of exactly this
# population is not already in hand. This gate therefore runs those files itself:
# ~0.4 s per root with a prefixed library image, a few seconds for the heavy
# graph scenarios. It is a pre-commit gate, not an edit-time check.
#
# Usage:
#     python renders.py <topic>                  judge
#     python renders.py <topic> --seed           capture what is missing
#     python renders.py <topic> --accept <file>  bless one changed render
#     python renders.py <topic> --judged <file>  mark one entry as looked at

import io, os, re, subprocess, sys, tempfile, time, hashlib, collections

# Same reason as promises.py:28 -- redirected to a file, Python picks the system
# codepage (cp1252 here) and these outputs are full of box-drawing, Arabic, CJK
# and emoji. A run whose counts survive and whose detail dies is the worst shape
# of failure, because it looks complete.
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")

RUNNER = os.environ.get("STZ_RUNNER", "D:/GitHub/haro/vm/zig-out/bin/haro.exe")
ENGINE_DIR = os.environ.get("STZ_ENGINE_DIR", "C:/haro-engine")

NL = chr(10)
CR = chr(13)
TAB = chr(9)

# The tree THIS FILE lives in, so a worktree gates its own files. promises.py
# learned this the hard way: ROOT named D:/GitHub/stzlib absolutely, so a run
# from a worktree silently graded the main checkout and reported the number as
# the worktree's own.
BASE_DIR = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

argv = sys.argv[1:]
MODE = 'judge'
TARGET = None
if '--seed' in argv:
    MODE = 'seed'
    argv.remove('--seed')
for flag in ('--accept', '--judged'):
    if flag in argv:
        i = argv.index(flag)
        MODE = flag[2:]
        TARGET = argv[i + 1] if i + 1 < len(argv) else None
        del argv[i:i + 2]

TOPIC = argv[0] if argv else 'calendar'
if ':' in TOPIC or '/' in TOPIC or os.path.isdir(TOPIC):
    ROOT = TOPIC
    TOPIC = os.path.basename(os.path.normpath(TOPIC))
else:
    ROOT = os.path.join(BASE_DIR, 'test', TOPIC)

STORE = os.path.join(BASE_DIR, 'test', '_renders')
TOPIC_STORE = os.path.join(STORE, TOPIC)
MANIFEST = os.path.join(STORE, 'MANIFEST.tsv')
EXPECTED_FILE = os.path.join(STORE, 'EXPECTED-DIFFS.tsv')
KNOWN_WRONG_FILE = os.path.join(STORE, 'KNOWN-WRONG.tsv')


# ------------------------------------------------------------ expected diffs
#
# A key here is one somebody has ALREADY told us will differ, with the row id
# of whoever is holding it. It exists so a known difference does not read as a
# surprise to the next reader -- the GPU desk asked for exactly that, 2026-11-28,
# for a guard whose AGENTS.md paragraph changed under it.
#
# IT SUPPRESSES NOTHING, and the design is the point. An entry does not lower a
# severity, does not leave the drift count, and does not keep a run green. It
# adds a sentence naming the row. The temptation is to make it an allow-list,
# and an allow-list is how a gate stops seeing: "coverage dropped silently is a
# green nobody earned" (PX.md), and this file's own volatility notes exist
# because a gate that cries every morning gets ignored -- so does a gate that
# has been taught to stop crying.
#
# Two further properties, each one a defect somebody has already paid for:
#
#   - an entry carries the DIGEST the difference is expected to have. A drift
#     matching it is the held one; a drift NOT matching it is a second,
#     unrelated change, and the message says so loudly rather than letting the
#     first expectation cover everything that happens to the same file after.
#   - an entry whose key no longer differs is reported as STALE. A deferral
#     whose event has passed reads on a board exactly like a deferral with no
#     end (SECURITY-SIGNING-01), and an expectation outliving its cause is that
#     same shape: it would sit here for ever, explaining a difference that is
#     not there any more.
#
# Columns: key, row, digest, who, date, note. A line starting with # is a
# comment and a blank line is ignored.
def read_register(path, cols):
    """Read one of the store's TSV registers: {key: {col: value}}.

    One reader for both registers on purpose. The second one was three lines
    from being a copy of the first, and duplicated logic diverges in cost --
    the copy gets the fix the original got six months later, or never.
    """
    found = {}
    if not os.path.isfile(path):
        return found
    with io.open(path, encoding='utf-8') as fh:
        for raw in fh:
            line = raw.rstrip(NL).rstrip(CR)
            if not line.strip() or line.lstrip().startswith('#'):
                continue
            parts = line.split(TAB)
            if len(parts) < len(cols) + 1 or parts[0] == 'key':
                continue
            found[parts[0]] = dict(zip(cols, parts[1:]))
    return found


def expected_diffs():
    return read_register(EXPECTED_FILE, ['row', 'digest', 'who', 'date', 'note'])


# ------------------------------------------------------------- known wrong
#
# A baseline records what the code DOES. When somebody has looked and found
# that what it does is WRONG, the store has nowhere to say so -- `judged` is a
# boolean meaning "a human looked", with no room for the verdict. So marking a
# defective baseline judged CLEARS its warning and leaves a clean-looking
# entry certifying a wrong answer, which is worse than leaving it unjudged.
#
# Found on the calendar family, 2026-11-28: 2 of its 22 baselines record a
# Weekend Days figure of 7 for a month with 8, and nothing in the store said
# so -- the defect was routed in stzCalendar.ring's doc blocks, which the
# store does not read. Two true records that could not be joined.
#
# So a key here is reported EVERY run, drift or no drift, naming the row that
# holds the defect. It suppresses nothing and it fixes nothing: the baseline
# goes on reproducing the wrong answer, by design, because the gate's question
# is whether the output CHANGED and that question still has to work while a
# defect is open. The register's whole job is that nobody reads the green as
# agreement.
#
# Columns: key, row, who, date, note.
def known_wrong():
    return read_register(KNOWN_WRONG_FILE, ['row', 'who', 'date', 'note'])


EXPECTED = expected_diffs()
KNOWN_WRONG = known_wrong()


# ---------------------------------------------------------------- volatility
#
# A drift gate over volatile output is a gate that cries every morning, and
# "flaky is a latency defect" (PX.md) -- a re-run is the most expensive wait
# there is. Three separate hazards, and only the first is the obvious one.

# 1. NOISE: present every run, differing every run. Stripped before comparison.
#     The patterns are matched against the STRIPPED line, so none of them may
#     anchor on leading whitespace. The first version of this matched the v0.78
#     note's continuation lines as `      that did not`, which never fired: two
#     lines of the note leaked through into the comparison. That is the worst
#     possible leak here, because the note is emitted ONLY ON A COLD COMPILE
#     (reference_haro_cold_compile_note) -- the baseline would have depended on
#     the image cache's state rather than on the code, and a gate that answers
#     differently on a cold run is not a gate. Found by renders_selftest.py
#     before this ever touched a file.
#     AND THE PROFILER LINE HAS A SECOND WORDING THAT THIS PATTERN MISSED FOR
#     THE WHOLE OF THE FIRST SWEEP. `Executed in [0-9.]+` does not match
#     "Executed in almost 0 second(s)", which is what the profiler prints when
#     the elapsed time rounds to nothing -- so the wording depends on how BUSY
#     THE MACHINE IS, and the corpus was seeded while two other desks were
#     working. 131 of 1,265 baselines stored the line, every one of them
#     load-flaky in both directions: it disappears when the machine is busy
#     enough to measure a number, and reappears when the machine is idle.
#     Found 2026-11-28 because two calendar baselines drifted twelve hours
#     after being seeded and the diff was one line long.
#
#     The lesson is not "add the second wording". It is that a noise pattern
#     anchored to a FORMAT is anchored to the wrong thing: the line is noise
#     because of what it MEANS, so the match is on the sentence, not on the
#     digits inside it.
NOISE = re.compile(
    r'^(Executed in .*second\(s\)|Executed in [0-9.]+|STOPPED!|'
    r'In raise\(\)|In (method|function) |Called from line |'
    r'Line [0-9]+\s*$|'
    r'note: the top level|'
    r'that did not\. Running it measures|'
    r'result it produces is NOT certified)', re.I)

# 2. NON-REPRODUCIBLE CONTENT: differs between two runs of the same code. Caught
#    by running twice, which this gate does on every capture.

# 3. DATE-DEPENDENT CONTENT: identical across two runs today and different
#    tomorrow. RUNNING TWICE DOES NOT CATCH IT, and a calendar module is the
#    single most likely place in this library to render "the current month".
#    So a capture is refused outright when today's date appears in the output in
#    any of the forms this library prints. The cost is refusing a handful of
#    legitimately fixed renders that happen to contain today's numbers; the
#    alternative is a baseline that goes red at midnight.
def date_tokens():
    t = time.localtime()
    out = {
        time.strftime('%Y-%m-%d', t), time.strftime('%d/%m/%Y', t),
        time.strftime('%m/%d/%Y', t), time.strftime('%Y/%m/%d', t),
        time.strftime('%d-%m-%Y', t), time.strftime('%B %Y', t),
        time.strftime('%b %Y', t), time.strftime('%B %d, %Y', t),
    }
    return {s for s in out if s}

DATES = date_tokens()

# 4. MACHINE IDENTITY. This repository is PUBLIC and the baseline is tracked, so
#    an absolute path, a drive letter or the operator's account name must never
#    reach a stored artefact. The account name on this machine contains spaces,
#    which is also why an earlier instrument's awk column indices were wrong.
HOME = os.path.expanduser('~')
SECRETS = [p for p in (HOME, BASE_DIR, os.path.dirname(RUNNER), ENGINE_DIR) if p]
DRIVEPATH = re.compile(r'\b[A-Za-z]:[/\\][A-Za-z0-9_.\\/ -]{6,}')

DIDNOTRUN = re.compile(r'Error \([CSE][0-9]+\)')
RAISED = re.compile(r'Error \(|Traceback', re.I)
BOXDRAW = re.compile('[' + ''.join(chr(c) for c in (0x2500, 0x2502, 0x250c, 0x2510,
                                                    0x2514, 0x2518, 0x251c, 0x2524,
                                                    0x252c, 0x2534, 0x253c, 0x2550,
                                                    0x2551, 0x2554, 0x2557, 0x255a,
                                                    0x255d, 0x2588, 0x2591)) + ']')


NOTRUN = re.compile(r'^\s*#\s*warning\b.*\bnot run here\b', re.I)
NOTRUN_DEF = re.compile(r'^\s*(?:def|func)\s+([A-Za-z_][A-Za-z0-9_]*)')


def not_run_here():
    """Methods the LIBRARY ITSELF declares must not be executed.

    Each is marked in its own doc block as `warning ... not run here`, because it
    opens a viewer, starts a second process, binds a port or waits on one. The
    marker is the contract, and reading it is how the gate avoids the two hours
    diagram/41_import_as_subdiagram.ring cost on 2026-11-27: the hazard was
    already written down one line above the definition.

    WHY NOT A LIST OF NAMES IN THIS FILE. It would drift from the library the
    first time a method was added, and a stale shield is worse than none because
    it reads as protection. This walk takes about a second and cannot be wrong.
    A first attempt at guessing names instead matched `.Show()`, which appears in
    239 test files and is a CONSOLE PRINT in nearly all of them -- the very
    output this gate exists to capture. Guessing would have refused the corpus.

    Returns {method name lowercased: "file:line" where it is declared}.
    """
    found = {}
    for root, dirs, files in os.walk(BASE_DIR):
        dirs[:] = [d for d in dirs if d != 'test']
        for fn in files:
            if not fn.endswith('.ring'):
                continue
            path = os.path.join(root, fn)
            try:
                with io.open(path, encoding='utf-8', errors='replace') as fh:
                    lines = fh.read().split(NL)
            except OSError:
                continue
            for i, line in enumerate(lines):
                if not NOTRUN.match(line):
                    continue
                for j in range(i + 1, min(i + 12, len(lines))):
                    m = NOTRUN_DEF.match(lines[j])
                    if m:
                        rel = os.path.relpath(path, BASE_DIR).replace(os.sep, '/')
                        found.setdefault(m.group(1).lower(),
                                         '%s:%d' % (rel, j + 1))
                        break
    return found


def calls_declared(path, declared):
    """(method, where) if this test file calls a not-run-here method, else None.

    The receiver is deliberately not checked: `oDiag.View()` and `oChart.View()`
    are both refused, because a false refusal costs one INFO line in a report
    while a false admission costs the full 180-second bound and, before the pipe
    fix, cost two hours.
    """
    if not declared:
        return None
    try:
        with io.open(path, encoding='utf-8', errors='replace') as fh:
            body = fh.read()
    except OSError:
        return None
    for m in re.finditer(r'\.([A-Za-z_][A-Za-z0-9_]*)\s*\(', body):
        name = m.group(1).lower()
        if name in declared:
            return (m.group(1), declared[name])
    return None


def kill_tree(pid):
    """Kill a process AND everything it spawned.

    p.kill() kills only the direct child. A test file that shelled out to
    graphviz and to the system viewer leaves both of those running, holding
    handles and -- see run() below -- holding a pipe open.
    """
    if os.name == 'nt':
        subprocess.call(['taskkill', '/T', '/F', '/PID', str(pid)],
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    else:
        subprocess.call(['pkill', '-9', '-P', str(pid)],
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def run(path, timeout=180):
    """Run one test file; return its output lines, or None if it did not terminate.

    THE OUTPUT GOES TO A FILE, NEVER TO A PIPE, AND THAT IS THE WHOLE POINT OF
    THIS FUNCTION'S SHAPE. It used to say capture_output=True with this same
    180-second timeout, and on 2026-11-27 that cost TWO HOURS on one file and
    produced nothing: the timeout fired exactly as written and bought nothing at
    all. `subprocess.run` handles a timeout by killing the direct child and then
    draining the pipes -- and diagram/41_import_as_subdiagram.ring calls
    oDiag.View(), which shells out to graphviz and then to the system viewer,
    both of which INHERIT THE WRITE END of the captured pipe. A pipe a surviving
    grandchild still holds never reaches EOF, so the drain blocks for ever. A
    180-second rail became an unbounded wait, and the only reason it ended was
    the DRIVER's own two-hour topic timeout one level up.

    A file has no EOF to wait for, so the timeout below is now a real bound.
    Three rails, because any one of them alone has a hole:
      - output to a temporary FILE: a surviving grandchild cannot block the read;
      - stdin from DEVNULL: a file that reads input would otherwise wait for a
        keystroke that never comes, which is the same hang wearing another coat;
      - kill_tree on timeout: so the viewer and graphviz die with the test, and a
        sweep of 5,416 files does not leave 5,416 windows behind.
    """
    env = dict(os.environ)
    env['STZ_ENGINE_DIR'] = ENGINE_DIR
    # stzlib 5e7aabfb9 added this for exactly the viewer case. It is honoured in
    # ONE helper so far (stzImageToAscii.ring:413), so treat it as a courtesy
    # that saves a window, never as the rail -- the rails are the three above.
    env['STZ_NO_VIEW'] = '1'

    fd, tmp = tempfile.mkstemp(prefix='render-', suffix='.txt')
    os.close(fd)
    try:
        with io.open(tmp, 'wb') as sink:
            p = subprocess.Popen([RUNNER, os.path.basename(path)],
                                 cwd=os.path.dirname(path), env=env,
                                 stdin=subprocess.DEVNULL,
                                 stdout=sink, stderr=subprocess.STDOUT)
            try:
                p.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                kill_tree(p.pid)
                try:
                    p.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    pass
                return None
        with io.open(tmp, 'rb') as fh:
            raw = fh.read().decode('utf-8', 'replace')
    finally:
        try:
            os.unlink(tmp)
        except OSError:
            pass
    return raw.replace(CR + NL, NL).split(NL)


def strip_noise(lines):
    out = [l.rstrip() for l in lines]
    out = [l for l in out if not NOISE.match(l.strip())]
    while out and out[-1].strip() == '':
        out.pop()
    while out and out[0].strip() == '':
        out.pop(0)
    return out


def is_render(lines):
    """Render-shaped: box drawing, or more than ten lines of output."""
    if any(BOXDRAW.search(l) for l in lines):
        return True
    return len([l for l in lines if l.strip()]) > 10


def digest(lines):
    return hashlib.sha256(NL.join(lines).encode('utf-8')).hexdigest()[:16]


def unstorable(lines):
    """Why this output may not become a tracked artefact. '' when it may."""
    text = NL.join(lines)
    if not [l for l in lines if l.strip()]:
        return 'prints nothing'
    if any(RAISED.search(l) for l in lines):
        return 'it raises -- a stack trace is not an expectation'
    for s in SECRETS:
        if s and s.lower() in text.lower():
            return 'the output names a path on this machine (public repository)'
    m = DRIVEPATH.search(text)
    if m:
        return 'the output carries an absolute path: %s' % m.group(0)[:40]
    for d in DATES:
        if d in text:
            return "the output contains today's date (%s): it would go red at midnight" % d
    return ''


# ---------------------------------------------------------------- the store
#
# One artefact per test, not one bundle. A bundle tells you that something moved;
# a per-test file makes `git diff` print the render that changed, next to the one
# that was blessed. The whole value of this gate is being able to LOOK at the
# difference, which is also why the store holds full text and not hashes.
#
# This is 102 tracked files, four commits after 28f2fd989 deleted 844 generated
# test outputs ("the folders only grew", 513 of them committed). The distinction
# that makes it legitimate: those SVGs carried a CLOCK in the filename, so every
# run wrote a NEW file and nothing ever compared them. These have fixed names,
# are overwritten rather than accumulated, and are read on every run. An artefact
# nobody compares is litter; an artefact a gate reads is the gate.

def store_path(fn):
    return os.path.join(TOPIC_STORE, fn[:-5] + '.out' if fn.endswith('.ring') else fn + '.out')


def read_store(fn):
    p = store_path(fn)
    if not os.path.isfile(p):
        return None
    with io.open(p, encoding='utf-8', errors='replace', newline='') as fh:
        return fh.read().replace(CR + NL, NL).split(NL)


def write_store(fn, lines):
    os.makedirs(TOPIC_STORE, exist_ok=True)
    with io.open(store_path(fn), 'w', encoding='utf-8', newline='') as fh:
        fh.write(NL.join(lines))


def read_manifest():
    rows = {}
    if not os.path.isfile(MANIFEST):
        return rows
    with io.open(MANIFEST, encoding='utf-8') as fh:
        head = fh.readline()
        for line in fh:
            p = line.rstrip(NL).split(TAB)
            if len(p) >= 6:
                rows[p[0]] = {'lines': p[1], 'digest': p[2], 'judged': p[3],
                              'runtime': p[4], 'engine': p[5],
                              'captured': p[6] if len(p) > 6 else ''}
    return rows


def write_manifest(rows):
    os.makedirs(STORE, exist_ok=True)
    with io.open(MANIFEST, 'w', encoding='utf-8', newline='') as fh:
        fh.write(TAB.join(('key', 'lines', 'digest', 'judged',
                           'runtime', 'engine', 'captured')) + NL)
        for k in sorted(rows):
            r = rows[k]
            fh.write(TAB.join((k, str(r['lines']), r['digest'], str(r['judged']),
                               r['runtime'], r['engine'], r['captured'])) + NL)


def runtime_id():
    try:
        with open(RUNNER, 'rb') as fh:
            return hashlib.sha256(fh.read()).hexdigest()[:16]
    except OSError:
        return 'unknown'


def engine_id():
    # REF.txt's first line reads "stzlib c2b930b71 = c2b930b71", so the FIRST
    # whitespace token is the word "stzlib" and carries no information at all.
    # The first seeded manifest recorded exactly that, which is a provenance
    # field that lies: the whole reason to record the engine is to pin WHICH
    # engine produced the baseline. Keep the first line whole instead, with
    # internal whitespace collapsed -- robust to the format changing, and a
    # tab-separated manifest does not mind the spaces.
    ref = os.path.join(ENGINE_DIR, 'REF.txt')
    try:
        with io.open(ref, encoding='utf-8', errors='replace') as fh:
            first = fh.read().strip().split(NL)[0]
        return ' '.join(first.split())[:48] or 'unknown'
    except OSError:
        return 'unknown'


# ---------------------------------------------------------------- findings

findings = []


def finding(rule, subject, severity, message):
    findings.append((rule, subject, '%s/%s' % (TOPIC, subject), severity, message))


def main():
    if not os.path.isdir(ROOT):
        print('no such topic directory: %s' % ROOT)
        return 2

    files = sorted(f for f in os.listdir(ROOT)
                   if f.endswith('.ring') and not f.startswith('_'))
    manifest = read_manifest()
    rt, eng = runtime_id(), engine_id()

    if MODE in ('accept', 'judged'):
        return single(manifest, rt, eng)

    t0 = time.time()
    seeded = refused = drifted = unchanged = skipped = 0
    timings = []

    declared = not_run_here()

    for fn in files:
        key = '%s/%s' % (TOPIC, fn)
        stored = read_store(fn)
        known = key in manifest

        # ASK THE LIBRARY BEFORE RUNNING THE FILE. 55 of the 5,522 test files
        # call a method whose own doc block says "warning: not run here" -- it
        # opens a viewer, starts a second process, or waits on a port. Running
        # one costs the full 180 s bound and yields nothing; reading the marker
        # costs nothing and says WHY. This is the rail that diagram/41 needed:
        # stzDiagram.ring:17985 had already declared it, and the harness ran it
        # anyway for two hours.
        hit = calls_declared(os.path.join(ROOT, fn), declared)
        if hit:
            if not known:
                finding('render-ungateable', fn, 'info',
                        'calls %s(), which %s documents as "not run here"'
                        % (hit[0], hit[1]))
            skipped += 1
            continue

        # A file with no baseline entry is only interesting if it is
        # render-shaped; everything else is promises.py's business.
        t1 = time.time()
        out = run(os.path.join(ROOT, fn))
        timings.append((time.time() - t1, fn))

        if out is None:
            if known:
                finding('render-gone', fn, 'error', 'the file now times out (180 s)')
            else:
                # NAME IT. This branch used to fall straight into `skipped`, so a
                # file that never terminates was indistinguishable from a file
                # that simply prints two lines -- and the one file in the corpus
                # that hangs is precisely the one worth knowing about. It is INFO
                # and not an error because a non-terminating file is a fact about
                # the test, not a regression in the library.
                finding('render-hangs', fn, 'info',
                        'does not terminate in %d s, so no baseline can be taken '
                        '(a test that opens a viewer is the usual cause)' % 180)
            skipped += 1
            continue

        joined = NL.join(l for l in out if not l.lstrip().startswith('eval '))
        if DIDNOTRUN.search(joined):
            # A FILE THAT DID NOT COMPILE HAS NOT DRIFTED -- the same lesson
            # promises.py:314 paid for, where one unrelated parse failure was
            # reported as 277 divergences out of 286.
            if known:
                finding('render-gone', fn, 'error',
                        'the file no longer compiles, so its render cannot be checked')
            skipped += 1
            continue

        cur = strip_noise(out)

        if not known:
            if not is_render(cur):
                skipped += 1
                continue
            why = unstorable(cur)
            if why:
                if MODE == 'seed':
                    print('   REFUSED  %-52s %s' % (fn[:52], why))
                    refused += 1
                else:
                    # INFO, not WARNING, and a rule of its own. This file can
                    # NEVER be gated, so a warning here would stand for ever and
                    # inflate the count the ratchet exists to shrink. A gate with
                    # permanent noise in it is a gate people stop reading.
                    finding('render-ungateable', fn, 'info',
                            'render-shaped and cannot be baselined at all: ' + why)
                continue
            if MODE != 'seed':
                finding('render-new', fn, 'warning',
                        'a render-shaped file with no baseline entry (%d lines): run --seed'
                        % len(cur))
                continue

            # RUN IT TWICE. Two runs of the same code that differ mean the output
            # is not reproducible, and a baseline taken from one of them is a
            # trap for whoever reads the first red build. This rail was bought:
            # uuid/06_multiple_generations was nearly filled with a UUID.
            out2 = run(os.path.join(ROOT, fn))
            if out2 is None or strip_noise(out2) != cur:
                print('   REFUSED  %-52s not reproducible across two runs' % fn[:52])
                refused += 1
                continue

            write_store(fn, cur)
            manifest[key] = {'lines': len(cur), 'digest': digest(cur), 'judged': 0,
                             'runtime': rt, 'engine': eng,
                             'captured': time.strftime('%Y-%m-%dT%H:%M:%S')}
            print('   SEEDED   %-52s %4d lines  %s' % (fn[:52], len(cur), digest(cur)))
            seeded += 1
            continue

        # Known entry: compare.
        if stored is None:
            finding('render-gone', fn, 'error',
                    'the manifest has this entry and its artefact file is missing')
            continue
        # Reported on EVERY run, whether it drifted or not, because the point is
        # that nobody reads an unchanged baseline as an agreeing one. See
        # known_wrong().
        if key in KNOWN_WRONG:
            kw = KNOWN_WRONG[key]
            finding('render-known-wrong', fn, 'warning',
                    'this baseline records output somebody has looked at and found '
                    'WRONG: %s, recorded %s by %s -- %s. It is reproduced on purpose '
                    'while that row is open, because the gate asks whether the output '
                    'changed and that question still has to work. Do not read an '
                    'unchanged verdict here as agreement.'
                    % (kw['row'], kw['date'], kw['who'], kw['note']))

        if cur == stored:
            unchanged += 1
            # An expectation that outlived its cause. See expected_diffs().
            if key in EXPECTED:
                e = EXPECTED[key]
                finding('render-expectation-stale', fn, 'warning',
                        'EXPECTED-DIFFS.tsv still holds this key for %s, recorded '
                        '%s, and the render does not differ IN THIS CHECKOUT. Three '
                        'readings and only two mean drop the row: the cause was '
                        'settled, or the baseline was accepted -- or this checkout '
                        'simply predates the change that causes the difference, '
                        'which is not staleness at all. Check which before acting.'
                        % (e['row'], e['date']))
            if str(manifest[key].get('judged', '0')) != '1':
                finding('render-unjudged', fn, 'warning',
                        'nobody has ever looked at this render: it records what the '
                        'code DOES, not what it should do (--judged to clear)')
            continue

        drifted += 1
        a, b = len(stored), len(cur)
        first = next((i for i in range(min(a, b)) if stored[i] != cur[i]), min(a, b))
        msg = ('the render changed: %d lines -> %d, first difference at line %d '
               '(--accept to bless it, after looking)' % (a, b, first + 1))
        # An EXPECTED divergence is ANNOTATED and never suppressed: the severity
        # stays error, the count stays in `drifted`, and the row id is added so
        # the reader knows who is already holding it. See expected_diffs().
        exp = EXPECTED.get(key)
        if exp:
            if exp['digest'] == digest(cur):
                msg += ('. EXPECTED: %s, recorded %s by %s -- %s. The severity is '
                        'unchanged on purpose: the gate still refuses, because an '
                        'expectation is a note about who is holding a difference '
                        'and never a reason to stop seeing it.'
                        % (exp['row'], exp['date'], exp['who'], exp['note']))
            else:
                msg += ('. %s expected this key to differ with digest %s, and it '
                        'differs with %s instead, so THIS IS A SECOND CHANGE and '
                        'not the one being held. Read it before anything else.'
                        % (exp['row'], exp['digest'], digest(cur)))
        finding('render-drift', fn, 'error', msg)

    # Baseline entries whose file is gone from the topic entirely.
    for key in sorted(manifest):
        if not key.startswith(TOPIC + '/'):
            continue
        fn = key.split('/', 1)[1]
        if fn not in files:
            finding('render-gone', fn, 'error',
                    'the baseline has this entry and the test file no longer exists')

    # AND THE OTHER DIRECTION, which went unchecked until 2026-11-28 and cost 5
    # ungated artefacts. The loop above walks the manifest and asks whether the
    # test file is still there; nothing walked the STORE and asked whether the
    # artefact has a manifest row. An artefact without one is invisible to this
    # gate: every comparison above iterates the manifest, so an orphan is never
    # read, never compared, and never reported -- while still sitting in the
    # store looking exactly like coverage, and still counted by anybody who
    # measures the store with `find -name '*.out'`.
    #
    # The five were diagram's. Its first run was killed after two hours, having
    # written artefacts for part of the topic; the manifest is written when a
    # topic finishes, so those artefacts never got rows. The re-sweep then
    # SKIPPED them, because --seed refuses to overwrite an artefact that exists,
    # and the skip is what made the gap permanent rather than temporary. Two
    # reasonable behaviours -- write the manifest at the end, never overwrite an
    # artefact -- meeting at an interruption.
    if os.path.isdir(TOPIC_STORE):
        for art in sorted(os.listdir(TOPIC_STORE)):
            if not art.endswith('.out'):
                continue
            fn = art[:-4] + '.ring'
            if '%s/%s' % (TOPIC, fn) not in manifest:
                finding('render-orphan', fn, 'error',
                        'the store holds this artefact and the manifest has no row '
                        'for it, so the gate never compares it: it looks like '
                        'coverage and is none. Delete the artefact and re-seed the '
                        'topic, which will run this file because nothing claims it.')

    if MODE == 'seed':
        write_manifest(manifest)

    # PX.md: a long suite prints per-section wall time, and a scoped run PRINTS
    # WHAT IT SKIPPED. A budget nobody can attribute is unenforceable.
    print()
    print('topic %s -- %d files in %.1f s' % (TOPIC, len(files), time.time() - t0))
    if MODE == 'seed':
        print('   seeded %d   refused %d   skipped (not render-shaped) %d'
              % (seeded, refused, skipped))
    else:
        print('   baselined and unchanged %d   drifted %d   not checked %d'
              % (unchanged, drifted, skipped))
    timings.sort(reverse=True)
    if timings:
        print('   slowest: ' + ', '.join('%s %.1fs' % (f, t) for t, f in timings[:3]))

    print()
    if not findings:
        print('no findings')
        return 0
    order = {'error': 0, 'warning': 1}
    findings.sort(key=lambda f: (order.get(f[3], 2), f[0], f[1]))
    counts = collections.Counter((f[0], f[3]) for f in findings)
    for (rule, sev), n in sorted(counts.items(), key=lambda kv: order.get(kv[0][1], 2)):
        print('   %-9s %-16s %3d' % (sev.upper(), rule, n))
    print()
    for rule, subject, where, sev, msg in findings:
        print('%-9s %-16s %-44s %s' % (sev.upper(), rule, where[:44], msg))
    return 1 if any(f[3] == 'error' for f in findings) else 0


def single(manifest, rt, eng):
    """--accept one render, or --judged one entry. One file, named, never bulk."""
    if not TARGET:
        print('name the file: --%s <file.ring>' % MODE)
        return 2
    fn = os.path.basename(TARGET)
    key = '%s/%s' % (TOPIC, fn)

    if MODE == 'judged':
        if key not in manifest:
            print('%s is not in the baseline' % key)
            return 2
        manifest[key]['judged'] = 1
        write_manifest(manifest)
        print('%s marked as looked at. One artefact, one act of looking.' % key)
        return 0

    stored = read_store(fn)
    out = run(os.path.join(ROOT, fn))
    if out is None:
        print('%s timed out' % fn)
        return 2
    cur = strip_noise(out)
    why = unstorable(cur)
    if why:
        print('refusing to store this output: %s' % why)
        return 2
    if stored == cur:
        print('%s has not changed; nothing to accept' % key)
        return 0

    # PRINT THE DIFF IT IS ABOUT TO BLESS. An accept that shows nothing is the
    # laundering this whole design exists to prevent -- the operator must see
    # what they are making true.
    import difflib
    print('about to bless this change to %s:' % key)
    print()
    for line in list(difflib.unified_diff(stored or [], cur, 'stored', 'current',
                                          lineterm='', n=2))[:120]:
        print('   ' + line)
    print()
    write_store(fn, cur)
    manifest[key] = {'lines': len(cur), 'digest': digest(cur), 'judged': 1,
                     'runtime': rt, 'engine': eng,
                     'captured': time.strftime('%Y-%m-%dT%H:%M:%S')}
    write_manifest(manifest)
    print('blessed, and marked judged because you were shown the diff.')
    return 0


if __name__ == '__main__':
    sys.exit(main())
