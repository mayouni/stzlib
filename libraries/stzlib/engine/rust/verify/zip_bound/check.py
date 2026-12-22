"""check.py -- run Verus on zip_bound.rs, and on five copies broken on purpose, which it must reject.

A proof that would also accept a wrong calculation says nothing, so each broken copy changes one thing the proof is
about and must be refused for that reason. The exit code is the number of verdicts that were not the expected one.

RUN: python -I check.py <verus executable> <an empty folder for the copies>   (README.md says which Verus and Rust)
"""
import pathlib
import subprocess
import sys
import time

BODY = """    match at.checked_add(sz) {
        Some(end) if end <= len => Some(end),
        _ => None,
    }
"""
# what is changed, the text taken out, the text put in, what Verus must say
BROKEN = [
    ("no overflow check: at + sz", BODY,
     "    let end = at + sz;\n    if end <= len { Some(end) } else { None }\n", "possible arithmetic underflow/overflow"),
    ("an addition that wraps", BODY,
     "    let end = at.wrapping_add(sz);\n    if end <= len { Some(end) } else { None }\n", "postcondition not satisfied"),
    ("no comparison with the data's length", "Some(end) if end <= len => Some(end)", "Some(end) => Some(end)",
     "postcondition not satisfied"),
    ("one byte too many", "if end <= len => Some(end)", "if end <= len + 1 => Some(end)",
     "possible arithmetic underflow/overflow"),
    ("the last entry refused when it ends exactly at the data's end", "if end <= len => Some(end)",
     "if end < len => Some(end)", "postcondition not satisfied"),
]


def verify(verus, path):
    r = subprocess.run([verus, str(path)], capture_output=True, text=True, cwd=path.parent)
    return r.returncode, r.stdout + r.stderr


def main():
    verus, out = sys.argv[1], pathlib.Path(sys.argv[2]).resolve()
    source = pathlib.Path(__file__).resolve().with_name("zip_bound.rs").read_text(encoding="utf-8")
    print(subprocess.run([verus, "--version"], capture_output=True, text=True).stdout.strip())
    wrong = 0
    cases = [("the shipped calculation", "", "", None)] + BROKEN
    for n, (what, old, new, reason) in enumerate(cases):
        if reason and source.count(old) != 1:
            print(f"  FAIL {what}: the text to change is not in zip_bound.rs once")
            wrong += 1
            continue
        path = out / f"case{n}.rs"
        path.write_text(source.replace(old, new) if reason else source, encoding="utf-8")
        t = time.perf_counter()
        code, said = verify(verus, path)
        took = time.perf_counter() - t
        summary = next((line for line in said.splitlines() if "verification results" in line), "no verification result")
        errors = [line for line in said.splitlines() if line.startswith("error") and "aborting" not in line]
        if reason is None:
            good = code == 0 and ", 0 errors" in summary
        else:
            good = code != 0 and "verification results" in summary and any(reason in e for e in errors)
        wrong += not good
        print(f"  {'ok  ' if good else 'FAIL'} {'accepted' if code == 0 else 'rejected'}: {what} ({took:.1f} s)")
        print(f"         {summary}")
        for e in errors:
            print(f"         {e}")
        if not good and not errors:
            print(said)
    print(f"{len(cases) - wrong} of {len(cases)} verdicts as expected")
    return wrong


sys.exit(main())
