#!/usr/bin/env python3
"""The expected values for estimator_narrated.haro (RADAR-ESTIMATOR-01), and the study behind its rule for "lost".

THE CASE is Radar's (stzradar d21b98a, .central/probes/fuse-2026-12-27.haro): a thing moves 10 m a step; its speed is
measured with a constant error of 0.3 m a step and a noise of 0.2, so a position computed from the speed alone drifts;
every 10 steps a position arrives with a noise of 3 m, and one in five is wrong by 60 m. Two unknowns are kept, the
position and the speed's error: F = [[1, -1], [0, 1]], the measured speed enters through B = [1, 0], Q = diag(0.04, 0),
H = [1, 0], R = 9, starting from x = (0, 0) with P = diag(0.01, 0.25). A run is 300 steps, 30 corrections.

THE DRAWS are Radar's own generator, so the guard on haro.exe and this script see the SAME numbers: a Lehmer generator
(seed <- seed * 16807 mod 2^31 - 1, a draw is seed / (2^31 - 1)), a Gaussian as the sum of 12 draws less 6, and run r
seeded with 1000 + 7919 r.

THE METHOD under test, exactly as the engine runs it:
  Predict(u):  x <- F x + B u,  P <- F P F' + Q
  Correct(z):  v = z - H x,  S = H P H' + R,  d2 = v' S^-1 v,  the distance is sqrt(d2), in deviations
    NORMAL:     accepted when d2 <= g^2 (the gate, g = 4 deviations). The last w = 6 decisions are kept; when the
                window is full and holds at least k refusals, the estimator says LOST (this correction is not applied).
                k is the smallest count whose binomial tail P(at least k of w refused) under the declared share of wrong
                corrections p (here 0.2) is at most alpha = 0.002: k = 5.
    LOST:       no correction is applied until two in a row agree with each other: (v - v_held)' (2R)^-1 (v - v_held)
                <= g^2. Then the certainty is widened, P <- c P with c = max(1, d2), the correction is applied, and the
                estimator is REOPENED, on probation for the next 2 corrections; otherwise v is held and refused.
    PROBATION:  as NORMAL, but a refusal says LOST again at once.
  Accepting:   K = P H' S^-1,  x <- x + K v,  P <- P - K (H P).

THE STUDY (printed, not asserted): on 4,000 runs, how many END lost (|error| > 30 m at step 300) under each rule:
speed alone, every correction, the gate alone (Radar: 42), reopening after 3 refusals (Radar: 32), and the method.

    python -I _gen_estimator_reference.py
"""

import math
import numpy as np

STEPS, EVERY, WRONG_SHARE, OFF = 300, 10, 0.2, 60.0
F = np.array([[1.0, -1.0], [0.0, 1.0]])
B = np.array([[1.0], [0.0]])
Q = np.array([[0.04, 0.0], [0.0, 0.0]])
H = np.array([[1.0, 0.0]])
R = np.array([[9.0]])
X0 = np.zeros(2)
P0 = np.array([[0.01, 0.0], [0.0, 0.25]])
GATE, WINDOW, ALPHA, PROBATION = 4.0, 6, 0.002, 2


class Lehmer:
    def __init__(self, seed):
        self.s = seed

    def draw(self):
        self.s = (self.s * 16807) % 2147483647
        return self.s / 2147483647.0

    def gauss(self):
        t = 0.0
        for _ in range(12):
            t += self.draw()
        return t - 6.0


def lost_count(w, p, alpha):
    for k in range(1, w + 1):
        tail = sum(math.comb(w, j) * p ** j * (1 - p) ** (w - j) for j in range(k, w + 1))
        if tail <= alpha:
            return k
    return w + 1


class Estimator:
    def __init__(self, window=WINDOW, share=WRONG_SHARE):
        self.x, self.P = X0.copy(), P0.copy()
        self.window = window
        self.k = lost_count(window, share, ALPHA) if window > 0 else None
        self.mode, self.recent, self.held, self.prob = 'normal', [], None, 0
        self.journal = []
        self.step = 0

    def predict(self, u):
        self.x = F @ self.x + (B @ np.array(u))
        self.P = F @ self.P @ F.T + Q
        self.step += 1

    def _apply(self, v, S):
        K = self.P @ H.T @ np.linalg.inv(S)
        self.x = self.x + K @ v
        self.P = self.P - K @ (H @ self.P)

    def correct(self, z):
        v = np.array(z) - H @ self.x
        S = H @ self.P @ H.T + R
        d2 = float(v @ np.linalg.solve(S, v))
        ok = d2 <= GATE * GATE
        event = 0
        if self.mode == 'lost':
            if self.held is not None and float((v - self.held) @ np.linalg.solve(2.0 * R, v - self.held)) <= GATE * GATE:
                self.P = self.P * max(1.0, d2)
                S = H @ self.P @ H.T + R
                self._apply(v, S)
                self.mode, self.prob, self.recent, self.held = 'probation', PROBATION, [], None
                ok, event = True, 2
            else:
                self.held, ok = v, False
        else:
            if self.window > 0:
                self.recent = (self.recent + [0 if ok else 1])[-self.window:]
            if self.mode == 'probation':
                self.prob -= 1
                if not ok:
                    self.mode, self.held, event = 'lost', v, 1
                elif self.prob == 0:
                    self.mode = 'normal'
            elif self.window > 0 and len(self.recent) == self.window and sum(self.recent) >= self.k:
                self.mode, self.held, event = 'lost', (None if ok else v), 1
                ok = False
            if ok:
                self._apply(v, S)
        self.journal.append([self.step, 1 if ok else 0, math.sqrt(d2), event])
        return ok


def walk(seed, rule):
    g = Lehmer(seed)
    est = Estimator(window=(WINDOW if rule == 'method' else 0))
    truth, refused_row = 0.0, 0
    for i in range(1, STEPS + 1):
        truth += 10.0
        seen = 10.0 + 0.3 + 0.2 * g.gauss()
        est.predict([seen])
        if rule != 'speed' and i % EVERY == 0:
            z = truth + 3.0 * g.gauss()
            if g.draw() < WRONG_SHARE:
                z += OFF
            if rule == 'all':
                v = z - est.x[0]
                S = est.P[0, 0] + 9.0
                est._apply(np.array([v]), np.array([[S]]))
            elif rule == 'reopen3':
                v = np.array([z]) - H @ est.x
                S = H @ est.P @ H.T + R
                ok = float(v @ np.linalg.solve(S, v)) <= GATE * GATE
                refused_row = 0 if ok else refused_row + 1
                if ok or refused_row >= 3:
                    est._apply(v, S)
                    refused_row = 0
            else:
                est.correct([z])
    return abs(est.x[0] - truth), est


def study(rule, runs):
    ends, said, unsaid, good_said = [], 0, 0, 0
    for r in range(1, runs + 1):
        e, est = walk(1000 + 7919 * r, rule)
        ends.append(e)
        lost = e > 30.0
        if rule == 'method':
            if lost and est.mode == 'lost':
                said += 1
            elif lost:
                unsaid += 1
            elif est.mode == 'lost':
                good_said += 1
    ends = np.array(ends)
    return int(np.sum(ends > 30.0)), float(np.median(ends)), said, unsaid, good_said


if __name__ == '__main__':
    print('# GENERATED by _gen_estimator_reference.py')
    print('lost count k for w = 6, p = 0.2, alpha = 0.002:', lost_count(6, 0.2, 0.002))
    # one seeded run of the method, for sameness
    e, est = walk(1000 + 7919 * 1, 'method')
    acc = sum(j[1] for j in est.journal)
    print('run 1: x =', repr(float(est.x[0])), repr(float(est.x[1])), ' P00 =', repr(float(est.P[0, 0])),
          ' accepted', acc, 'refused', len(est.journal) - acc, ' |error|', e, ' mode', est.mode)
    print('run 1 journal distances 1..5:', [round(j[2], 12) for j in est.journal[:5]])
    # the run that the guard reads for a reopening, if any among the first 1000
    for r in range(1, 1001):
        e, est = walk(1000 + 7919 * r, 'method')
        if any(j[3] == 2 for j in est.journal):
            print('first run with a reopening:', r, ' events', [j for j in est.journal if j[3] != 0][:4], ' end error', e)
            break
    for runs in (1000, 4000):
        for rule in ('speed', 'all', 'gate', 'reopen3', 'method'):
            n, med, said, unsaid, good = study(rule, runs)
            print('%5d runs %-8s end lost %4d  median %.3f  (method: said %d, unsaid %d, good runs said lost %d)'
                  % (runs, rule, n, med, said, unsaid, good))
