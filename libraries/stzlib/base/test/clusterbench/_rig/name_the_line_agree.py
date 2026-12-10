"""Two models that must agree, else "none of these" (AICHA-ATELIER-SLM-01).

    python -I _rig/name_the_line_agree.py <set .tsv> <results of one model> <results of another> [<results of a third, alone>]

Each results file is what _rig/name_the_line.haro wrote for one model on the set. When the two models name the same
choice, that choice is the answer; when they differ, the answer is the set's last choice, "none of these". Prints the
verdicts of each model alone and of the pair, counted as the rig counts them.
"""
import io
import sys

L = "ABCDEFGHIJKLMNOPQRST"
rows = [l.rstrip("\n").split("\t") for l in io.open(sys.argv[1], encoding="utf-8")][1:]
none = {r[0]: L[len(r[3].split(" | ")) - 1] for r in rows if len(r) >= 4}
right = {r[0]: r[1] for r in rows if len(r) >= 4}


def named(path):
    out = {}
    for line in io.open(path, encoding="utf-8"):
        f = line.rstrip("\n").split("\t")
        if len(f) >= 6 and f[0] in right:
            out[f[0]] = f[2]
    return out


def count(names):
    c = {"right": 0, "wrong fact": 0, "wrongly none": 0, "unreadable": 0}
    for i, n in names.items():
        if n == right[i]:
            c["right"] += 1
        elif n == "-":
            c["unreadable"] += 1
        elif n == none[i]:
            c["wrongly none"] += 1
        else:
            c["wrong fact"] += 1
    return ", ".join("%s %d" % kv for kv in c.items())


a, b = named(sys.argv[2]), named(sys.argv[3])
print("first alone:   " + count(a))
print("second alone:  " + count(b))
print("the two agree: " + count({i: (a[i] if a[i] == b[i] else none[i]) for i in a}))
if len(sys.argv) > 4:
    print("third alone:   " + count(named(sys.argv[4])))
