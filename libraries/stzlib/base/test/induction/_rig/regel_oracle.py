# regel_oracle.py -- the judge of rung S4a (the Softanzuter learns a pattern from examples).
#
# Reads the StackOverflow tasks of the Regel project (utopia-group/regel, MIT,
# exp/so/benchmark), each a list of strings marked + or - and the pattern its
# authors wrote for it ("gt"), in Regel's own pattern language. This file:
#
#   1. parses that language and decides, EXACTLY, whether a string is in it
#      (a set-of-end-positions matcher: not, and, contain run inside a concat
#      too, which a translation to a regex with lookaheads would get wrong);
#   2. checks every task's pattern against the task's own examples -- a task
#      whose pattern disagrees with its examples is excluded, by name;
#   3. writes, for every task, a fixed set of JUDGING STRINGS made by mutating
#      the task's examples (seeded by the task number), each labelled by the
#      authors' pattern. The strings are made before the learner exists; the
#      labels come from the authors, never from this desk.
#
# Usage:  python -I regel_oracle.py <benchmark folder> <out folder>
# Writes: <out>/induction_so.tsv            id, split, kind, sign, string
#         <out>/induction_so_judging.tsv    id, label, string
#         <out>/induction_so_excluded.txt   tasks excluded, with the reason
#
# Strings are written with \t, \n and \\ escaped, so one line is one string.

import os
import random
import re
import sys

NAMED = {
    "num": "0123456789",
    "num1-9": "123456789",
    "let": "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",
    "cap": "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    "low": "abcdefghijklmnopqrstuvwxyz",
    "alphanum": "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",
    "hex": "0123456789abcdefABCDEF",
    "vow": "AEIOUaeiou",
    "spec": "-!@#$%^&*()_.",
    "any": None,  # every character
}


# ---- parsing ---------------------------------------------------------------

def parse(text):
    pos = [0]
    s = text.strip()

    def peek():
        return s[pos[0]] if pos[0] < len(s) else ""

    def expr():
        c = peek()
        if c == "<":
            if pos[0] + 2 < len(s) and s[pos[0] + 2] == ">":
                ch = s[pos[0] + 1]
                pos[0] += 3
                return ("cc", ch)
            j = s.index(">", pos[0] + 1)
            name = s[pos[0] + 1:j]
            pos[0] = j + 1
            if name not in NAMED:
                raise ValueError("unknown class <%s>" % name)
            return ("cls", name)
        if c.isdigit():
            j = pos[0]
            while j < len(s) and s[j].isdigit():
                j += 1
            n = int(s[pos[0]:j])
            pos[0] = j
            return ("int", n)
        m = re.match(r"[a-z]+\(", s[pos[0]:])
        if not m:
            raise ValueError("cannot read at %d: %r" % (pos[0], s[pos[0]:pos[0] + 20]))
        op = m.group(0)[:-1]
        pos[0] += len(m.group(0))
        args = [expr()]
        while peek() == ",":
            pos[0] += 1
            args.append(expr())
        if peek() != ")":
            raise ValueError("expected ) at %d" % pos[0])
        pos[0] += 1
        return (op, args)

    node = expr()
    if pos[0] != len(s):
        raise ValueError("text after the pattern at %d" % pos[0])
    return node


# ---- the exact matcher -----------------------------------------------------

def in_class(node, ch):
    kind = node[0]
    if kind == "cc":
        return ch == node[1]
    chars = NAMED[node[1]]
    return True if chars is None else ch in chars


def ends(node, s, i, memo):
    key = (id(node), i)
    if key in memo:
        return memo[key]
    n = len(s)
    kind = node[0]
    if kind in ("cc", "cls"):
        out = {i + 1} if i < n and in_class(node, s[i]) else set()
    else:
        op, a = node
        if op == "concat":
            cur = {i}
            for sub in a:
                nxt = set()
                for j in cur:
                    nxt |= ends(sub, s, j, memo)
                cur = nxt
            out = cur
        elif op == "or":
            out = set()
            for sub in a:
                out |= ends(sub, s, i, memo)
        elif op == "and":
            out = ends(a[0], s, i, memo)
            for sub in a[1:]:
                out = out & ends(sub, s, i, memo)
        elif op == "not":
            out = set(range(i, n + 1)) - ends(a[0], s, i, memo)
        elif op == "notcc":
            out = {i + 1} if i < n and not in_class(a[0], s[i]) else set()
        elif op == "optional":
            out = {i} | ends(a[0], s, i, memo)
        elif op in ("star", "repeat", "repeatatleast", "repeatrange"):
            lo, hi = {"star": (0, None),
                      "repeat": (a[1][1] if len(a) > 1 else 0, a[1][1] if len(a) > 1 else 0),
                      "repeatatleast": (a[1][1] if len(a) > 1 else 0, None),
                      "repeatrange": (a[1][1] if len(a) > 1 else 0, a[2][1] if len(a) > 2 else 0)}[op]
            def step(starts):
                nxt = set()
                for j in starts:
                    nxt |= ends(a[0], s, j, memo)
                return nxt

            cur = {i}
            for _ in range(lo):
                cur = step(cur)
            out = set(cur)
            if hi is None:
                frontier = set(cur)
                while frontier:
                    frontier = step(frontier) - out
                    out |= frontier
            else:
                for _ in range(lo, hi):
                    cur = step(cur)
                    out |= cur
        elif op == "startwith":
            first = ends(a[0], s, i, memo)
            out = set(range(min(first), n + 1)) if first else set()
        elif op == "endwith":
            out = set()
            for m in range(i, n + 1):
                out |= ends(a[0], s, m, memo)
        elif op == "contain":
            least = None
            for m in range(i, n + 1):
                e = ends(a[0], s, m, memo)
                if e:
                    least = min(e) if least is None else min(least, min(e))
            out = set(range(least, n + 1)) if least is not None else set()
        else:
            raise ValueError("unknown operator " + op)
    memo[key] = out
    return out


def accepts(node, s):
    return len(s) in ends(node, s, 0, {})


# ---- reading a task --------------------------------------------------------

def read_task(path):
    lines = open(path, encoding="utf-8", errors="replace").read().split("\n")
    examples, gt, part, text = [], None, None, []
    for ln in lines:
        t = ln.rstrip("\r")
        if t.startswith("//"):
            part = t[2:].strip()
            continue
        if not t.strip():
            continue
        if part.startswith("natural"):
            # the sentence the task's author wrote; one task may spread it over several lines
            text.append(t.strip())
        elif part.startswith("ex"):
            # one task (37) opens a string with a curly quote and closes it with a straight one
            m = re.match('^["\'\u201c\u201d](.*)["\'\u201c\u201d],([+-])\\s*$', t)
            if not m:
                raise ValueError("example line not read: %r" % t)
            examples.append((m.group(1), m.group(2)))
        elif part == "gt" and gt is None:
            gt = t.strip()
    return examples, gt, " ".join(text)


# ---- the judging strings ---------------------------------------------------

DIGITS = "0123456789"
LOWER = "abcdefghijklmnopqrstuvwxyz"
UPPER = LOWER.upper()


def same_class(ch, rnd):
    if ch in DIGITS:
        return rnd.choice(DIGITS)
    if ch in LOWER:
        return rnd.choice(LOWER)
    if ch in UPPER:
        return rnd.choice(UPPER)
    return ch


def other_class(ch, rnd):
    if ch in DIGITS:
        return rnd.choice(LOWER + UPPER)
    if ch in LOWER or ch in UPPER:
        return rnd.choice(DIGITS)
    return rnd.choice(DIGITS + LOWER)


def judging_strings(task_id, examples, cap=60):
    rnd = random.Random(task_id * 7919 + 17)
    given = {s for s, _ in examples}
    alphabet = sorted({c for s, _ in examples for c in s} | set("aZ5 -._"))
    pos = [s for s, sg in examples if sg == "+"]
    made = []

    def add(t):
        if t not in given and t not in made:
            made.append(t)

    for s, _ in examples:
        n = len(s)
        for _ in range(3):
            if n:
                p = rnd.randrange(n)
                add(s[:p] + same_class(s[p], rnd) + s[p + 1:])
        if n:
            p = rnd.randrange(n)
            add(s[:p] + other_class(s[p], rnd) + s[p + 1:])
            p = rnd.randrange(n)
            add(s[:p] + s[p + 1:])
            p = rnd.randrange(n)
            add(s[:p] + s[p] + s[p:])
        p = rnd.randrange(n + 1)
        add(s[:p] + rnd.choice(alphabet) + s[p:])
        add(s.swapcase())
        add(rnd.choice(alphabet) + s)
        add(s + rnd.choice(alphabet))
    for _ in range(4):
        if len(pos) >= 2:
            a, b = rnd.sample(pos, 2)
            add(a + b)
    rnd.shuffle(made)
    return made[:cap]


# ---- main ------------------------------------------------------------------

def esc(t):
    return t.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n").replace("\r", "\\r")


def main():
    bench, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    ids = sorted(int(f) for f in os.listdir(bench) if f.isdigit())
    read_before = {1, 2, 3, 10}   # tasks this desk read before the split; never judged
    tasks_rows, judge_rows, excluded, text_rows = [], [], [], []
    kept = {"dev": 0, "judge": 0}
    for tid in ids:
        examples, gt, text = read_task(os.path.join(bench, str(tid)))
        try:
            node = parse(gt)
        except Exception as e:
            excluded.append("%d\tpattern not read: %s" % (tid, e))
            continue
        wrong = [s for s, sg in examples if accepts(node, s) != (sg == "+")]
        if wrong:
            excluded.append("%d\tthe authors' pattern disagrees with %d of its own examples: %s"
                            % (tid, len(wrong), " | ".join(esc(w) for w in wrong[:3])))
            continue
        if not any(sg == "+" for _, sg in examples):
            excluded.append("%d\tno string marked +" % tid)
            continue
        split = "dev" if (tid % 2 == 1 or tid in read_before) else "judge"
        kept[split] += 1
        hard = "logic" if re.search(r"\b(not|and|contain|notcc)\(", gt) else "shape"
        for s, sg in examples:
            tasks_rows.append("%d\t%s\t%s\t%s\t%s" % (tid, split, hard, sg, esc(s)))
        tasks_rows.append("%d\t%s\t%s\tgt\t%s" % (tid, split, hard, gt))
        text_rows.append("%d\t%s\t%s" % (tid, split, esc(text)))
        for t in judging_strings(tid, examples):
            judge_rows.append("%d\t%s\t%s" % (tid, "+" if accepts(node, t) else "-", esc(t)))
    with open(os.path.join(out, "induction_so.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write("id\tsplit\tkind\tsign\tstring\n" + "\n".join(tasks_rows) + "\n")
    with open(os.path.join(out, "induction_so_judging.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write("id\tlabel\tstring\n" + "\n".join(judge_rows) + "\n")
    with open(os.path.join(out, "induction_so_text.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write("id\tsplit\ttext\n" + "\n".join(text_rows) + "\n")
    with open(os.path.join(out, "induction_so_excluded.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(excluded) + ("\n" if excluded else ""))
    plus = sum(1 for r in judge_rows if r.split("\t")[1] == "+")
    print("tasks read %d, kept dev %d judge %d, excluded %d; judging strings %d (%d marked +)"
          % (len(ids), kept["dev"], kept["judge"], len(excluded), len(judge_rows), plus))


if __name__ == "__main__":
    main()
