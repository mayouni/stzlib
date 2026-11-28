# PROBE for the pure half of renders.py -- no haro, no subprocess, no machine.
#
# PX.md: "a new guard section is born standalone, relayed in only when green."
# The rails in renders.py (the noise stripper, the render classifier, the four
# refusal reasons) are where the bugs would hide, and every one of them is a pure
# function of a list of strings. So they can be judged tonight while the machine
# belongs to other desks.
#
# And every case below includes the FAILING direction as well as the passing one:
# a rail nobody has watched refuse is not a rail. promises.py carries the same
# note for the same reason ("a harness nobody has watched fail is not evidence").

import importlib.util
import io
import os
import sys
import time

# Derived from THIS file's location, never written absolutely: the tree this
# probe lives in is the tree it must judge (promises.py:52 paid for the other
# way round -- an absolute ROOT meant a worktree silently graded the main
# checkout), and an absolute path on this machine may not enter a public
# repository at all.
SPEC = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'renders.py')
spec = importlib.util.spec_from_file_location('renders', SPEC)
R = importlib.util.module_from_spec(spec)
spec.loader.exec_module(R)   # safe: renders.py has a __main__ guard. promises.py
                             # does NOT, which is how I once ran the whole harness
                             # by importing it beside a live control run.

NL = chr(10)
ok = bad = 0


def check(label, got, want):
    global ok, bad
    if got == want:
        ok += 1
    else:
        bad += 1
        print('  FAIL  %s' % label)
        print('        got  %r' % (got,))
        print('        want %r' % (want,))


print('=== strip_noise ===')
check('drops the profiler line',
      R.strip_noise(['value', 'Executed in 0.43 second(s)']), ['value'])
check('drops the pf() success banner',
      R.strip_noise(['value', 'STOPPED!']), ['value'])
# THE WORDING THAT WAS MISSED. The numeric case above passed from the first day
# and this one did not exist, so 131 baselines stored a line whose wording
# depends on how busy the machine is. Both wordings are now cases, and so is
# the direction that must NOT be stripped.
check('drops the profiler line in its worded form',
      R.strip_noise(['value', 'Executed in almost 0 second(s)']), ['value'])
check('drops the profiler line with a number and the second(s) suffix',
      R.strip_noise(['value', 'Executed in 2.75 second(s)']), ['value'])
check('KEEPS a sentence that merely starts the same way',
      R.strip_noise(['Executed in haste, the query returned nothing']),
      ['Executed in haste, the query returned nothing'])
check('drops a pf() stack trace',
      R.strip_noise(['value', 'In raise()', 'In function stop() in file x',
                     'Called from line 18 In function pf() in file y']), ['value'])
check('drops the v0.78 cold-compile note',
      R.strip_noise(['value',
                     "note: the top level's own body compiled, but it calls functions",
                     '      that did not. Running it measures how far it gets, and a',
                     '      result it produces is NOT certified correct.']), ['value'])
check('trims blank lines at both ends',
      R.strip_noise(['', '  ', 'a', 'b', '', '']), ['a', 'b'])
check('KEEPS a blank line in the middle (a render has them)',
      R.strip_noise(['a', '', 'b']), ['a', '', 'b'])
check('KEEPS real content that merely mentions a line number',
      R.strip_noise(['Line 3 of the poem']), ['Line 3 of the poem'])
check('trailing spaces are normalised, not the line',
      R.strip_noise(['a   ']), ['a'])

print('=== is_render ===')
BOX = chr(0x250c) + chr(0x2500) * 4 + chr(0x2510)
check('box drawing in one line is a render', R.is_render([BOX, 'x']), True)
check('eleven lines is a render', R.is_render(['l%d' % i for i in range(11)]), True)
check('exactly ten lines is NOT', R.is_render(['l%d' % i for i in range(10)]), False)
check('three lines is NOT', R.is_render(['a', 'b', 'c']), False)
check('blank lines do not pad a file into a render',
      R.is_render(['a'] + [''] * 20), False)

print('=== unstorable: the four refusals ===')
check('empty output', R.unstorable([]), 'prints nothing')
check('whitespace-only output', R.unstorable(['', '   ']), 'prints nothing')
check('a raise is refused',
      R.unstorable(['Error (R14) blah']).startswith('it raises'), True)
check('an absolute path is refused',
      'absolute path' in R.unstorable(['out: C:/Users/somebody/thing/file.txt']), True)
check('this machine own base dir is refused',
      R.unstorable([R.BASE_DIR + '/test/x']) != '', True)
today = time.strftime('%Y-%m-%d')
check("today's date is refused",
      "today's date" in R.unstorable(['generated on ' + today]), True)
check("today's month name is refused",
      "today's date" in R.unstorable([time.strftime('%B %Y')]), True)
check('a clean render is STORABLE', R.unstorable([BOX, 'Mon Tue Wed', BOX]), '')
check('a FIXED old date is storable',
      R.unstorable(['1990-01-15']), '')

print('=== digest ===')
check('stable across calls', R.digest(['a', 'b']), R.digest(['a', 'b']))
check('order matters', R.digest(['a', 'b']) == R.digest(['b', 'a']), False)
check('16 hex chars', len(R.digest(['a'])), 16)
check('a trailing blank changes it (so padding drift is caught)',
      R.digest(['a']) == R.digest(['a', '']), False)

print('=== calls_declared: the library own not-run-here marker ===')
import tempfile
fd, probe = tempfile.mkstemp(suffix='.ring')
os.close(fd)
DECLARED = {'view': 'graph/stzDiagram.ring:17988',
            'executeandview': 'extercode/stzDotCode.ring:298'}


def write_probe(text):
    with io.open(probe, 'w', encoding='utf-8') as fh:
        fh.write(text)
    return probe


check('a file calling View() is caught',
      R.calls_declared(write_probe('oDiag = new stzDiagram()' + NL + 'oDiag.View()'),
                       DECLARED) is not None, True)
check('the reason names the method and where it is declared',
      R.calls_declared(write_probe('oDiag.View()'), DECLARED),
      ('View', 'graph/stzDiagram.ring:17988'))
check('case does not matter, since Ring is case-insensitive',
      R.calls_declared(write_probe('oDiag.view()'), DECLARED) is not None, True)
# THE FAILING DIRECTION, and the one that matters most: a console print must NOT
# be refused. `.Show()` on a table prints the render this gate exists to store,
# and a first guess at method names matched it in 239 files.
check('a file calling Show() is NOT refused',
      R.calls_declared(write_probe('oTable.Show()'), DECLARED), None)
check('a plain print is NOT refused',
      R.calls_declared(write_probe('? "hello"'), DECLARED), None)
check('an empty declared set refuses nothing',
      R.calls_declared(write_probe('oDiag.View()'), {}), None)
try:
    os.unlink(probe)
except OSError:
    pass

print('=== not_run_here: read from the library, never a list in this file ===')
DECL = R.not_run_here()
check('the walk finds at least ten declared methods', len(DECL) >= 10, True)
check('View is among them', 'view' in DECL, True)
check('Display is among them', 'display' in DECL, True)
check('ExecuteAndView is among them', 'executeandview' in DECL, True)
# Show must NOT be declared: if it ever is, the gate would refuse the corpus and
# this case is the alarm rather than a silent collapse of coverage.
check('Show is NOT declared not-run-here', 'show' in DECL, False)
check('each entry says where it was declared',
      all(':' in v for v in DECL.values()), True)

print('=== expected_diffs: an annotation, never an allow-list ===')
EXP = R.expected_diffs()
check('the held key is read from the file',
      'render/agents_door_narrated.ring' in EXP, True)
check('its row id came through',
      EXP.get('render/agents_door_narrated.ring', {}).get('row'),
      'AGENTDOOR-HAROSHAPE-01')
check('its expected digest came through',
      EXP.get('render/agents_door_narrated.ring', {}).get('digest'),
      '530c63bf982c54ac')
check('every entry carries all six fields',
      all(set(v) == set(['row', 'digest', 'who', 'date', 'note'])
          for v in EXP.values()), True)
# THE FAILING DIRECTIONS. An expectation file is one editing slip away from
# becoming an allow-list that covers the corpus, so each of these is the alarm.
check('the header line is not read as a key', 'key' in EXP, False)
check('a comment line is not read as a key',
      any(k.startswith('#') for k in EXP), False)
check('a key nobody holds is absent',
      'calendar/22_test_15_stats.ring' in EXP, False)
check('it holds ONE key, so a slip that matched everything would fail here',
      len(EXP), 1)

print('=== known_wrong: the verdict the judged column cannot hold ===')
KW = R.known_wrong()
# FOUR, not two. The register was written with two entries after three renders
# had been read, and reading the other nineteen found two more -- 09 and 42
# reach the same defect through the display paths. An incomplete known-wrong
# register is worse than none: it implies the ones it omits were checked.
check('all four calendar baselines carrying the defect are listed', len(KW), 4)
for k in ('22_test_15_stats', '49_stats_method',
          '09_test_8_display_options', '42_display_variants'):
    check('%s is listed' % k, 'calendar/%s.ring' % k in KW, True)
# The control, and it must stay OUT: both of these state the figure correctly,
# because neither configures a holiday on a weekend.
check('the no-holiday control 01_pr is NOT listed',
      'calendar/01_pr.ring' in KW, False)
check('the no-holiday control 24_timeline_integration is NOT listed',
      'calendar/24_timeline_integration.ring' in KW, False)
check('they name the row that holds the defect',
      set(v['row'] for v in KW.values()), set(['CALENDARWEEK-01']))
check('every entry carries all four fields',
      all(set(v) == set(['row', 'who', 'date', 'note']) for v in KW.values()), True)
# THE FAILING DIRECTIONS, same reasoning as the expectation register: a register
# that grew to cover the corpus would be a store that agrees with everything.
check('the header line is not read as a key', 'key' in KW, False)
check('a render verified CORRECT is not listed',
      'calendar/01_pr.ring' in KW, False)
check('the two registers are separate questions and share no key',
      set(KW) & set(R.expected_diffs()), set())
# One reader serves both registers, so the column lists must not be interchangeable.
check('the readers disagree about shape, which is why each names its columns',
      len(R.read_register(R.KNOWN_WRONG_FILE, ['row', 'who', 'date', 'note'])), 4)

print('=== store paths stay inside the tree ===')
p = R.store_path('09_test_8_display_options.ring')
check('a .ring becomes a .out', p.endswith('09_test_8_display_options.out'), True)
check('it lands under test/_renders',
      os.path.normpath(R.STORE).endswith(os.path.join('test', '_renders')), True)
check('the artefact is under the store',
      os.path.normpath(p).startswith(os.path.normpath(R.STORE)), True)

print()
print('%d passed, %d failed' % (ok, bad))
sys.exit(1 if bad else 0)
