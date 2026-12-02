"""Probe for TESTOOR_ON_HARO.md rung 3: the declaration is the domain.

Reads a language's forged grammar (GBNF), makes N sentences from it with a seed, and near-misses of each by one change,
and has the forged court judge each. The claim is the one Haro's own design asks of a court: every sentence is judged,
either "ok" or refused with the line it names, and never by an error of the court itself. A sentence that breaks the
claim is reduced, declaration by declaration, to the smallest that still breaks it.

usage: python grammar_tour.py HARO_EXE SPIKE_DIR LANGUAGE N SEED
"""
import os
import random
import re
import subprocess
import sys
import tempfile

haro, spike, lang, n, seed = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
gbnf = open(os.path.join(spike, f"{lang}.gbnf"), encoding="utf-8").read()
court = f"{lang}_court.haro"

# the declarations and the clauses of each, read from the grammar
decls = re.findall(r'^decl_(\w+) ::=', gbnf, re.M)
clauses = {}
for k in decls:
    m = re.search(rf'^clause_{k} ::= (.*)$', gbnf, re.M)
    alts = [a.strip() for a in m.group(1).split("|")] if m else []
    clauses[k] = []
    for a in alts:
        kw = re.match(r'"([A-Z_]+)"(?: sp (\w+))?', a)
        if kw:
            clauses[k].append((kw.group(1), kw.group(2)))

rnd = random.Random(seed)
IDENTS = ["main", "petty", "night", "settle", "the_bank", "nowhere", "a", "x_1"]


def value(kind, names):
    if kind == "ident":
        return rnd.choice(names + IDENTS)
    if kind == "string":
        return '"' + rnd.choice(["the treasury", "", "amount <= daily", "a"]) + '"'
    if kind == "number":
        return str(rnd.choice([0, 1, 5000000, 1000000]))
    if kind == "namelist":
        return "[" + ", ".join(rnd.sample(names + IDENTS, rnd.randint(0, 2))) + "]"
    if kind == "stringlist":
        return "[" + ", ".join('"' + w + '"' for w in rnd.sample(["a", "b", "c"], rnd.randint(0, 2))) + "]"
    return ""


def sentence():
    names, out = [], []
    for i in range(rnd.randint(1, 4)):
        k = rnd.choice(decls)
        name = rnd.choice(IDENTS[:5]) + ("" if rnd.random() < 0.7 else f"_{i}")
        cs = rnd.sample(clauses[k], min(len(clauses[k]), rnd.randint(0, len(clauses[k]))))
        body = ", ".join((kw + (" " + value(t, names) if t else "")) for kw, t in cs)
        out.append(f'DEFINE {k} {name} AS ({body}) RATIONALE "r"')
        names.append(name)
    return out


def near_miss(decl_lines):
    """One change: a declaration dropped, a clause's keyword misspelt, or a value of the wrong kind."""
    lines = list(decl_lines)
    i = rnd.randrange(len(lines))
    how = rnd.choice(["drop", "keyword", "value"])
    if how == "drop" and len(lines) > 1:
        del lines[i]
    elif how == "keyword":
        lines[i] = re.sub(r"\(([A-Z_]+)", lambda m: "(" + m.group(1)[:-1], lines[i], count=1)
    else:
        lines[i] = re.sub(r'(\b[A-Z_]+ )(\d+)', r'\1"\2"', lines[i], count=1)
    return lines


def judge(decl_lines):
    with tempfile.NamedTemporaryFile("w", suffix=f".{lang}", delete=False, encoding="utf-8") as f:
        f.write("\n\n".join(decl_lines) + "\n")
        path = f.name
    try:
        r = subprocess.run([haro, court, "check", path], cwd=spike, capture_output=True, text=True, encoding="utf-8",
                           errors="replace", timeout=60)
    finally:
        os.remove(path)
    out = (r.stdout + r.stderr).strip()
    first = out.split("\n")[0] if out else ""
    judged = first == "ok" or re.match(rf"^{lang} \(line \d+\): ", first) is not None
    return judged, first


def smallest(decl_lines):
    cur = list(decl_lines)
    changed = True
    while changed and len(cur) > 1:
        changed = False
        for i in range(len(cur)):
            cand = cur[:i] + cur[i + 1:]
            if not judge(cand)[0]:
                cur, changed = cand, True
                break
    return cur


print(f"[testoor seed {seed}]")
print(f"[testoor plan {2 * n}]")
kinds = {"ok": 0, "refused": 0}
for i in range(n):
    s = sentence()
    for label, cand in (("a sentence", s), ("its near-miss", near_miss(s))):
        if label == "a sentence":
            print(f"[testoor stop sentence {i + 1} of {n}]")
        ok, first = judge(cand)
        if ok:
            kinds["ok" if first == "ok" else "refused"] += 1
            print(f"[testoor ok {label} is judged: {first[:80]}]")
        else:
            small = smallest(cand)
            print(f"[testoor fail {label} is not judged: {first[:80]} -- smallest: {' / '.join(small)[:200]}]")
print(f"judged ok {kinds['ok']}, refused with a line {kinds['refused']}", file=sys.stderr)
