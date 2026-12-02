"""usage: doc_apply.py <file> <blocks.txt>
blocks.txt: sections starting with a line  @@ MethodName  followed by the comment lines (without the leading tab-hash).
Each block replaces the contiguous tab-indented # lines directly above `<tab>def MethodName` in the file.
A line of the block is written as  '#' + (' ' + text if text else '').  Role lines are re-aligned to column 12."""
import re, sys
p, bp = sys.argv[1], sys.argv[2]
B = {}
cur = None
for l in open(bp, encoding='utf-8').read().split('\n'):
    if l.startswith('@@ '):
        cur = l[3:].strip(); B[cur] = []
    elif cur is not None:
        B[cur].append(l)
for k in B:
    while B[k] and B[k][-1] == '': B[k].pop()
KEYS = ('returns', 'note', 'warning', 'see', 'example', 'since', 'status', 'detour', 'forms', 'receiver')
raw = open(p, 'rb').read(); crlf = b'\r\n' in raw
L = raw.decode('utf-8').replace('\r\n', '\n').split('\n')
res = []
for line in L:
    m = re.match(r'^(\t)def (\w+)', line)
    if m and m.group(2) in B:
        while res and res[-1].startswith('\t#'): res.pop()
        blk = B.pop(m.group(2))
        rl = [re.match(r'^  (\w+)\s+(\S.*)$', t) for t in blk]
        w = max([12] + [len(r.group(1)) + 2 for r in rl if r])
        for t, rm in zip(blk, rl):
            if rm: t = '  ' + rm.group(1).ljust(w) + rm.group(2)
            res.append('	#' + ((' ' + t) if t else ''))
    res.append(line)
assert not B, ('no def for', list(B))
out = '\n'.join(res)
if crlf: out = out.replace('\n', '\r\n')
open(p, 'wb').write(out.encode('utf-8'))
print('ok')
