#!/usr/bin/env python3
"""The case and the expected values for smoothlsq_narrated.haro (RADAR-SMOOTHLSQ-01).

THE CASE: a hidden heat flow, after Radar's rebuild of a published example (stzradar b0cd568). A slab of
thickness 1 and diffusivity 1, insulated at x = 1, is heated at x = 0 by an unknown flow q(t) over 0 <= t <= 1.
Its temperature obeys u_t = u_xx, u = 0 at t = 0, -u_x(0, t) = q(t), u_x(1, t) = 0. A sensor a fifth of the way
in (the cell centred at x = 0.208) reads the temperature at 40 times. The flow is piecewise constant on the 40
intervals, so the readings are a LINEAR function of the 40 flow values: b = A q. A is built here column by
column -- the response to a unit flow on one interval -- by the method of lines (60 cells, implicit Euler, 50
steps per interval).

WHY THIS SENSOR: the heat reaches it smoothed by the slab, which makes going back ill-posed: A's condition number
is about 57, a plain solve gives about 21% error, and smoothing about 8%. At the heated face itself the problem is
easy (condition 7, plain and smoothed both 5%: Radar's own case); at the far face it is hopeless in floats
(condition 1e22).

THE TRUTH is the flow itself, written here: two Gaussian peaks, q(t) = exp(-((t-0.3)/0.07)^2) +
0.8 exp(-((t-0.7)/0.06)^2). The guard holds the recovered flow to it. The measurements are the sensor's readings
of that flow with 1% Gaussian noise, from a fixed seed, written to smoothlsq_heat.txt beside the guard with A.

THE METHOD under test minimises |A q - b|^2 + s |D q|^2, D the differences of order 0 (the identity), 1 or 2, by
solving the stacked system [A; sqrt(s) D] q = [b; 0] in least squares by Householder QR -- no matrix is squared.
With no s given, s is chosen by generalised cross-validation,
    GCV(s) = m |A q_s - b|^2 / (m - trace(H_s))^2,    H_s = A (A'A + s D'D)^-1 A',
where trace(H_s) is the squared norm of the first m rows of the stacked system's thin Q (A = Q1 R, so
H_s = Q1 Q1'). s runs over rho 10^g, rho = |A|_F^2 / |D|_F^2 so the choice does not move when A is scaled,
g = -12 + k/10 for k = 0 ... 140; the best grid point is refined by golden section on g within one grid step on
each side, to a width of 1e-6. This script runs the same choice in NumPy, so the engine's s and solution can be
held to NumPy's: that comparison proves SAMENESS. The error against the true flow proves RIGHTNESS, and does not
depend on NumPy at all.

    python -I _gen_smoothlsq_reference.py
"""

import math
import os
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
N, CELLS, SUB = 40, 60, 50
SENSOR = 12   # the cell centred at x = 0.208, a sensor a fifth of the way in


def forward_matrix():
    dx = 1.0 / CELLS
    dt = (1.0 / N) / SUB
    m = CELLS
    # implicit Euler on cell centres: (I - dt L) u_new = u_old + dt * q * e0 / dx, insulated at both ends but the flow at x = 0
    L = np.zeros((m, m))
    for i in range(m):
        if i > 0:
            L[i, i - 1] = 1.0
            L[i, i] -= 1.0
        if i < m - 1:
            L[i, i + 1] = 1.0
            L[i, i] -= 1.0
    L /= dx * dx
    M = np.eye(m) - dt * L
    Minv = np.linalg.inv(M)
    e0 = np.zeros(m)
    e0[0] = 1.0 / dx
    A = np.zeros((N, N))
    for j in range(N):
        u = np.zeros(m)
        for k in range(N):
            for _ in range(SUB):
                u = Minv.dot(u + dt * (e0 if k == j else 0.0))
            A[k, j] = u[SENSOR]   # the sensor's cell, a fifth of the way into the slab
    return A


def true_flow():
    t = (np.arange(N) + 0.5) / N
    return np.exp(-((t - 0.3) / 0.07) ** 2) + 0.8 * np.exp(-((t - 0.7) / 0.06) ** 2)


def differences(n, order):
    if order == 0:
        return np.eye(n)
    if order == 1:
        D = np.zeros((n - 1, n))
        for i in range(n - 1):
            D[i, i], D[i, i + 1] = -1.0, 1.0
        return D
    D = np.zeros((n - 2, n))
    for i in range(n - 2):
        D[i, i], D[i, i + 1], D[i, i + 2] = 1.0, -2.0, 1.0
    return D


def stacked_qr(A, D, s):
    Q, R = np.linalg.qr(np.vstack([A, math.sqrt(s) * D]))
    return Q, R


def solve(A, b, D, s):
    Q, R = stacked_qr(A, D, s)
    rhs = np.concatenate([b, np.zeros(D.shape[0])])
    return np.linalg.solve(R, Q.T @ rhs)


def gcv(A, b, D, s):
    m = A.shape[0]
    Q, R = stacked_qr(A, D, s)
    rhs = np.concatenate([b, np.zeros(D.shape[0])])
    x = np.linalg.solve(R, Q.T @ rhs)
    r = A @ x - b
    tr = float(np.sum(Q[:m, :] ** 2))
    return m * float(r @ r) / (m - tr) ** 2


def rho_of(A, D):
    return float(np.sum(A * A)) / float(np.sum(D * D))


def choose_s(A, b, D):
    rho = rho_of(A, D)
    f = lambda g: gcv(A, b, D, rho * 10.0 ** g)
    grid = [-12.0 + k / 10.0 for k in range(141)]
    vals = [f(g) for g in grid]
    k = int(np.argmin(vals))
    lo, hi = grid[max(k - 1, 0)], grid[min(k + 1, 140)]
    phi = (math.sqrt(5.0) - 1.0) / 2.0
    a, c = hi - phi * (hi - lo), lo + phi * (hi - lo)
    fa, fc = f(a), f(c)
    while hi - lo > 1e-6:
        if fa < fc:
            hi, c, fc = c, a, fa
            a = hi - phi * (hi - lo)
            fa = f(a)
        else:
            lo, a, fa = a, c, fc
            c = lo + phi * (hi - lo)
            fc = f(c)
    return rho * 10.0 ** ((lo + hi) / 2.0), grid, vals


A = forward_matrix()
q = true_flow()
clean = A @ q
rng = np.random.default_rng(20261227)
b = clean + 0.01 * float(np.max(np.abs(clean))) * rng.standard_normal(N)
D = differences(N, 2)
s, grid, vals = choose_s(A, b, D)
qs = solve(A, b, D, s)
plain = np.linalg.solve(A, b)

def rel(x):
    return float(np.linalg.norm(x - q) / np.linalg.norm(q))

with open(os.path.join(HERE, 'smoothlsq_heat.txt'), 'w', newline='\n') as f:
    f.write('# the hidden heat flow case of smoothlsq_narrated.haro, written by _gen_smoothlsq_reference.py\n')
    f.write('# 40 rows of A, then b (40 values), the true flow q (40 values), and NumPy\'s smoothed solution with s\n')
    f.write('# chosen by GCV (40 values): one row per line, spaces between\n')
    for row in A:
        f.write(' '.join(repr(float(v)) for v in row) + '\n')
    f.write(' '.join(repr(float(v)) for v in b) + '\n')
    f.write(' '.join(repr(float(v)) for v in q) + '\n')
    f.write(' '.join(repr(float(v)) for v in qs) + '\n')

print('# GENERATED by _gen_smoothlsq_reference.py')
print('face temperature peak, clean      ', float(np.max(clean)))
print('condition number of A             ', float(np.linalg.cond(A)))
print('s chosen by GCV (NumPy)           ', s)
print('log10 s                           ', math.log10(s))
print('rho = |A|^2 / |D|^2                ', rho_of(A, D), ' g =', math.log10(s / rho_of(A, D)))
print('GCV at g = -12, -10, -8, -6, -4, min', vals[0], vals[20], vals[40], vals[60], vals[80], min(vals))
print('error of the smoothed flow vs truth', rel(qs))
print('error of the plain solve vs truth ', rel(plain))
print('q_s[10], q_s[20], q_s[28]         ', float(qs[10]), float(qs[20]), float(qs[28]))
print('|q_s|_2                           ', float(np.linalg.norm(qs)))
for s_fixed in (1e-6, 1e-4):
    print(f'with s = {s_fixed:g}: error vs truth      ', rel(solve(A, b, D, s_fixed)), ' |q|_2', float(np.linalg.norm(solve(A, b, D, s_fixed))))

# the closed forms the guard holds by hand, checked here by the same method
I3 = np.eye(3)
print('order 1, A = I3, b = (0, 3, 0), s = 1 (by hand: 0.75, 1.5, 0.75)', solve(I3, np.array([0.0, 3.0, 0.0]), differences(3, 1), 1.0))
I2 = np.eye(2)
print('order 0, A = I2, b = (2, 4), s = 1 (by hand: 1, 2)              ', solve(I2, np.array([2.0, 4.0]), differences(2, 0), 1.0))
A32 = np.array([[1.0, 0.0], [0.0, 1.0], [1.0, 1.0]])
print('order 0, s = 0, 3x2 (by hand: 4/3, 7/3)                         ', solve(A32, np.array([1.0, 2.0, 4.0]), differences(2, 0), 0.0))
I5 = np.eye(5)
x5 = solve(I5, np.array([1.0, 3.0, 2.0, 5.0, 4.0]), differences(5, 2), 1e8)
print('order 2, A = I5, s = 1e8 (by hand, the line: 1.4 2.2 3 3.8 4.6)  ', x5, ' worst', float(np.max(np.abs(x5 - np.array([1.4, 2.2, 3.0, 3.8, 4.6])))))
s1000, _, _ = choose_s(1000.0 * A, 1000.0 * b, D)
print('scaled by 1000: s / 1e6, and the solution against the unscaled one', s1000 / 1e6, float(np.max(np.abs(solve(1000.0 * A, 1000.0 * b, D, s1000) - qs))))
