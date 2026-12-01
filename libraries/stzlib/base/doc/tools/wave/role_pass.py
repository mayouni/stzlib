"""Rename stale role tokens in doc blocks to the parameter names of the def below.

usage: role_pass.py <base folder> [--apply] [--show N]

A role line is  #   token   text  (indent >= 2, then 2+ blanks or a tab).
A token that is neither a doc key nor a parameter of the def, in a position where
the parser would open a field, is STALE. Stale tokens are paired with the
parameters that have no role line: first by stem (type letters stripped), then
by position when the counts are equal. The text column is kept, so continuation
lines still belong to their field.
"""
import re, glob, os, sys, collections

KEYS = {"returns", "note", "warning", "see", "example", "since", "status", "detour", "forms", "receiver"}
base = sys.argv[1]
apply_ = "--apply" in sys.argv
show = 0
if "--show" in sys.argv:
    show = int(sys.argv[sys.argv.index("--show") + 1])
os.chdir(base)

pat_def = re.compile(r'^(\s*)(?:def|func)\s+(\w+)\s*(?:\(([^)]*)\))?')
role_re = re.compile(r'^(\s*#)(\s{2,}|\t+)(\w+)(\s{2,}|\t+|$)(.*)$')


def stem(n):
    s = n
    if s[:1] == 'p' and len(s) > 1:
        s = s[1:]
    m = re.match(r'^[a-z]{1,2}(?=[A-Z])', s)
    if m:
        s = s[m.end():]
    return s.lower()


def params_of(txt):
    out = []
    for p in (txt or '').split(','):
        p = p.strip()
        if not p:
            continue
        p = re.split(r'\s*=\s*', p)[0].strip()
        if re.match(r'^\w+$', p):
            out.append(p)
    return out


def col_of(prefix, gap, tok):
    # width of the text up to the value, tabs as 4 like the parser
    g = 0
    for ch in gap:
        g += 4 if ch == '\t' else 1
    return len(prefix.replace('\t', '    ')) + g + len(tok)  # not used for absolute, only relative


stats = collections.Counter()
unresolved = []
changes = []
files = [f for f in glob.glob('**/*.haro', recursive=True)
         if '/test/' not in f.replace(chr(92), '/') and not f.replace(chr(92), '/').startswith('test/')]
for f in files:
    raw = open(f, 'rb').read()
    crlf = b'\r\n' in raw
    L = raw.decode('utf-8', errors='replace').replace('\r\n', '\n').split('\n')
    edited = False
    for i, line in enumerate(L):
        m = pat_def.match(line)
        if not m:
            continue
        name = m.group(2)
        params = params_of(m.group(3))
        if not params:
            continue
        j = i - 1
        while j >= 0 and L[j].strip().startswith('#'):
            j -= 1
        run = list(range(j + 1, i))
        if not run:
            continue
        plow = {p.lower(): p for p in params}
        have = set()
        stale = []  # (line index, token)
        valcol = 0
        for k in run:
            mm = role_re.match(L[k])
            if not mm:
                continue
            prefix, gap1, tok, gap2, text = mm.groups()
            ind = len(gap1.replace('\t', '    ')) + len(prefix) - 1  # comment-text indent
            if valcol and ind >= valcol:
                continue
            if tok.lower() in KEYS or tok.lower() in plow:
                if tok.lower() in plow:
                    have.add(tok.lower())
                gap = gap2.replace('\t', '    ')
                valcol = ind + len(tok) + (len(gap) if text or gap else 2)
                continue
            if gap2 == '' and text == '':
                gsz = 2
            elif len(gap2.replace('\t', '    ')) < 2:
                continue
            else:
                gsz = len(gap2.replace('\t', '    '))
            if tok.startswith('_'):
                continue
            stale.append((k, tok))
            valcol = ind + len(tok) + gsz
        if not stale:
            continue
        free = [p for p in params if p.lower() not in have]
        if not free:
            continue
        pairs = []
        used = set()
        rest = []
        for k, tok in stale:
            hit = None
            for p in free:
                if p in used:
                    continue
                if stem(p) == stem(tok):
                    hit = p
                    break
            if hit:
                used.add(hit)
                pairs.append((k, tok, hit, 'stem'))
            else:
                rest.append((k, tok))
        left = [p for p in free if p not in used]
        if rest and len(rest) == len(left):
            ok_all = all(stem(p) in stem(tok) or stem(tok) in stem(p) or re.match(r'^p\d$', tok) for (k, tok), p in zip(rest, left))
            if ok_all:
                for (k, tok), p in zip(rest, left):
                    pairs.append((k, tok, p, 'pos'))
                rest = []
            else:
                unresolved.append((f, i + 1, name, params, [t for _, t in rest], left))
                rest = []
        elif rest:
            unresolved.append((f, i + 1, name, params, [t for _, t in rest], left))
        for k, tok, p, how in pairs:
            stats[how] += 1
            mm = role_re.match(L[k])
            prefix, gap1, t0, gap2, text = mm.groups()
            if text == '':
                new = prefix + gap1 + p
            else:
                g = len(gap2.replace('\t', '    '))
                ng = g + len(t0) - len(p)
                shifted = ng < 2
                if shifted:
                    ng = 2
                new = prefix + gap1 + p + ' ' * ng + text
                if shifted:
                    delta = (len(p) + 2) - (len(t0) + g)
                    # re-indent continuation lines that follow
                    q = k + 1
                    while q in run and q < i:
                        if role_re.match(L[q]) and not L[q].lstrip('# \t').startswith(' '):
                            pass
                        cm = re.match(r'^(\s*#)(\s*)(.*)$', L[q])
                        cind = len(cm.group(2))
                        # a continuation sits at or past the old value column
                        oldcol = len(gap1) + len(t0) + g
                        if cind >= oldcol and cm.group(3) != '':
                            L[q] = cm.group(1) + ' ' * (cind + delta) + cm.group(3)
                            q += 1
                        else:
                            break
            changes.append((f, i + 1, name, tok, p, how))
            L[k] = new
            edited = True
    if edited and apply_:
        out = '\n'.join(L)
        if crlf:
            out = out.replace('\n', '\r\n')
        open(f, 'wb').write(out.encode('utf-8'))

print("files scanned", len(files))
print("renames", sum(stats.values()), dict(stats))
print("methods left unresolved", len(unresolved))
import random
random.seed(3)
pc=[c for c in changes if c[5]=='pos']
for c in random.sample(pc, min(show, len(pc))):
    print("  ", c)
for u in unresolved[:show]:
    print("  UNRESOLVED", u)
