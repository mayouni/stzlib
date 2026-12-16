#!/usr/bin/env python3
"""Expected values for exact_lu_narrated.haro (M7 row 4, MATH-EXACT-LU-01).

Every value here is computed with Python's fractions module, so no rounding
happens anywhere, and as far as possible by a DIFFERENT ROUTE from the one the
guard judges:

  - the solution of H x = [1, 1, ...] comes from exact_solve_ones, the function
    at lines 24-47 of base/test/number/_gen_numpy_reference.py (Gauss-Jordan,
    first nonzero pivot), lifted out of that file unchanged and run alone;
  - a determinant is the Leibniz sum over every permutation, with no
    elimination at all;
  - the pivots of LDL^T are ratios of leading principal minors, each minor a
    Leibniz sum: D_k = det(A_k) / det(A_(k-1));
  - an inverse is Gauss-Jordan on [A | I], first nonzero pivot.

The pivoted LU itself is pinned by running the guard's own rule (the largest
pivot in size, the first one on a tie) here, and the script asserts P A = L U
entry by entry before printing anything.

    python -I _gen_exact_lu_reference.py
"""

import ast
import itertools
import os
from fractions import Fraction as F

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, '..', 'number', '_gen_numpy_reference.py')


def lift(name):
    tree = ast.parse(open(SRC, encoding='utf-8').read())
    node = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == name)
    scope = {'Fraction': F}
    exec(compile(ast.Module([node], []), SRC, 'exec'), scope)
    return scope[name], node.lineno, node.end_lineno


exact_solve_ones, LINE0, LINE1 = lift('exact_solve_ones')


def leibniz_det(a):
    n = len(a)
    total = F(0)
    for perm in itertools.permutations(range(n)):
        inv = sum(1 for i in range(n) for j in range(i + 1, n) if perm[i] > perm[j])
        term = F(-1) ** inv
        for i in range(n):
            term *= a[i][perm[i]]
        total += term
    return total


def gauss_jordan_inverse(a):
    n = len(a)
    m = [list(a[i]) + [F(int(i == j)) for j in range(n)] for i in range(n)]
    for c in range(n):
        p = next(r for r in range(c, n) if m[r][c] != 0)
        m[c], m[p] = m[p], m[c]
        pv = m[c][c]
        m[c] = [v / pv for v in m[c]]
        for r in range(n):
            if r != c and m[r][c] != 0:
                f = m[r][c]
                m[r] = [x - f * y for x, y in zip(m[r], m[c])]
    return [row[n:] for row in m]


def exact_solve(a, b):
    n = len(a)
    m = [list(a[i]) + [b[i]] for i in range(n)]
    for c in range(n):
        p = next(r for r in range(c, n) if m[r][c] != 0)
        m[c], m[p] = m[p], m[c]
        pv = m[c][c]
        m[c] = [v / pv for v in m[c]]
        for r in range(n):
            if r != c and m[r][c] != 0:
                f = m[r][c]
                m[r] = [x - f * y for x, y in zip(m[r], m[c])]
    return [m[i][n] for i in range(n)]


def pivoted_lu(a):
    """The guard's rule: in column k, the largest entry in size among rows k..n, the first on a tie."""
    n = len(a)
    u = [list(r) for r in a]
    lo = [[F(0)] * n for _ in range(n)]
    perm = list(range(n))
    for k in range(n):
        best = k
        for i in range(k + 1, n):
            if abs(u[i][k]) > abs(u[best][k]):
                best = i
        if best != k:
            u[k], u[best] = u[best], u[k]
            lo[k], lo[best] = lo[best], lo[k]
            perm[k], perm[best] = perm[best], perm[k]
        if u[k][k] == 0:
            continue
        for i in range(k + 1, n):
            f = u[i][k] / u[k][k]
            lo[i][k] = f
            u[i] = [x - f * y for x, y in zip(u[i], u[k])]
    for i in range(n):
        lo[i][i] = F(1)
    pm = [[F(int(perm[i] == j)) for j in range(n)] for i in range(n)]
    pa = [[sum(pm[i][k] * a[k][j] for k in range(n)) for j in range(n)] for i in range(n)]
    lu = [[sum(lo[i][k] * u[k][j] for k in range(n)) for j in range(n)] for i in range(n)]
    assert pa == lu, 'P A = L U does not hold'
    return lo, u, pm


def ldl(a):
    n = len(a)
    lo = [[F(int(i == j)) for j in range(n)] for i in range(n)]
    d = []
    for j in range(n):
        s = a[j][j] - sum(lo[j][k] ** 2 * d[k] for k in range(j))
        d.append(s)
        for i in range(j + 1, n):
            lo[i][j] = (a[i][j] - sum(lo[i][k] * lo[j][k] * d[k] for k in range(j))) / s
    back = [[sum(lo[i][k] * d[k] * lo[j][k] for k in range(n)) for j in range(n)] for i in range(n)]
    assert back == a, 'L D L^T does not give A back'
    minors = [F(1)] + [leibniz_det([r[:k] for r in a[:k]]) for k in range(1, n + 1)]
    assert d == [minors[k + 1] / minors[k] for k in range(n)], 'a pivot is not its ratio of minors'
    return lo, d


def t(x):
    x = F(x)
    return str(x.numerator) if x.denominator == 1 else f'{x.numerator}/{x.denominator}'


def hv(v):
    return '[ ' + ', '.join(f'"{t(x)}"' for x in v) + ' ]'


def hm(m):
    return '[ ' + ', '.join(hv(r) for r in m) + ' ]'


def hilbert(n):
    return [[F(1, i + j + 1) for j in range(n)] for i in range(n)]


print(f'# GENERATED by _gen_exact_lu_reference.py -- exact_solve_ones from lines {LINE0}-{LINE1}')
print(f'# of ../number/_gen_numpy_reference.py; everything else from fractions.')

H4 = hilbert(4)
print('H4 x = ones (exact_solve_ones):', hv(exact_solve_ones(H4)))
print('det H4 (Leibniz):              ', t(leibniz_det(H4)))
print('inverse H4 (Gauss-Jordan):     ', hm(gauss_jordan_inverse(H4)))
L4, U4, P4 = pivoted_lu(H4)
print('H4 pivots (U diagonal):        ', hv([U4[i][i] for i in range(4)]))
print('H4 P:                          ', hm(P4))
lo4, d4 = ldl(H4)
print('H4 LDL D (ratios of minors):   ', hv(d4))
print('H4 LDL L:                      ', hm(lo4))

H8 = hilbert(8)
x8 = exact_solve_ones(H8)
print('H8 x = ones (exact_solve_ones):', hv(x8))
print('det H8 (Leibniz, 40320 terms): ', t(leibniz_det(H8)))

A3 = [[F(1), F(2), F(3)], [F(4), F(5), F(6)], [F(7), F(8), F(10)]]
L3, U3, P3 = pivoted_lu(A3)
print('A3 L:', hm(L3))
print('A3 U:', hm(U3))
print('A3 P:', hm(P3))
print('A3 det (Leibniz):', t(leibniz_det(A3)))

# a 4 x 4 system with every kind of exact input, and a swap at the first pivot
M = [[F(1, 2), F(3), F(-1), F(2, 3)],
     [F(4), F(-1, 5), F('0.25'), F(1)],
     [F(-2), F(1), F(7, 3), F(0)],
     [F(0), F(5, 4), F(1), F(-3)]]
bM = [F(1), F(1, 2), F(-2), F(3, 7)]
LM, UM, PM = pivoted_lu(M)
print('M x = b (Gauss-Jordan):', hv(exact_solve(M, bM)))
print('M det (Leibniz):       ', t(leibniz_det(M)))
print('M pivots:              ', hv([UM[i][i] for i in range(4)]))
print('M P:                   ', hm(PM))

S = [[F(1), F(2), F(3)], [F(2), F(4), F(6)], [F(1), F(1), F(1)]]
LS, US, PS = pivoted_lu(S)
print('S det (Leibniz):', t(leibniz_det(S)), ' S pivots:', hv([US[i][i] for i in range(3)]))

Q = [[F(1), F(2)], [F(2), F(1)]]
lq, dq = ldl(Q)
print('Q LDL D (indefinite):', hv(dq))
