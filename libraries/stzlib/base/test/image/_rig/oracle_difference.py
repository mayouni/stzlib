"""THE ORACLE for the picture of a difference (SOFTANZA_IMAGE_INTELLIGENCE.md section 6, IM10 item 2).

OpenCV is the independent implementation StzImageDifference is measured against, as in oracle_opencv.py. This
script draws two deterministic colour pictures -- a board, and the same board with a wire laid on it and a little
noise of its own -- runs OpenCV and NumPy on them, and writes the expectations image_difference_narrated.haro
compares with:

    _oracle/diff_in_a.png, diff_in_b.png   the two pictures
    _oracle/diff_absdiff.png               cv2.absdiff(a, b), three channels
    _oracle/diff_largest.png               the largest channel difference at each pixel, one channel
    _oracle/diff_mask40.png                255 where that largest difference is at least 40, 0 elsewhere
    _oracle/diff_figures.csv               the four figures of stzImage.DifferenceWith, by NumPy: pixels that
                                           differ, largest, mean and mean squared channel difference
    _oracle/diff_sheet.png                 what a person looks at: the two pictures, the difference brightened four
                                           times and the mask, side by side at twice the size

Run it in the measurement venv, from anywhere:

    D:\\GitHub\\_wt_dl\\docling-venv\\Scripts\\python.exe -I oracle_difference.py

It is re-run only when an expectation is meant to change; the guard itself needs no Python.
"""
import os

import cv2
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.normpath(os.path.join(HERE, "..", "_oracle"))


def board():
    """160 x 120 colour: a board with two plates and a connector, and seeded noise, as a camera gives it."""
    a = np.zeros((120, 160, 3), np.uint8)
    a[:, :] = (200, 220, 230)  # BGR: a pale board
    cv2.rectangle(a, (10, 10), (60, 50), (90, 90, 90), -1)
    cv2.rectangle(a, (100, 70), (150, 110), (60, 120, 160), -1)
    cv2.circle(a, (130, 30), 12, (40, 40, 200), -1)
    rng = np.random.default_rng(20261222)
    noise = rng.integers(-6, 7, a.shape)
    return np.clip(a.astype(int) + noise, 0, 255).astype(np.uint8)


def with_wire(a):
    """The same board with a red wire laid from one plate to the other, antialiased, and noise of its own."""
    b = a.copy()
    pts = np.array([[60, 30], [85, 40], [95, 75], [100, 90]], np.int32)
    cv2.polylines(b, [pts], False, (30, 30, 220), 3, cv2.LINE_AA)
    rng = np.random.default_rng(777)
    noise = rng.integers(-2, 3, b.shape)
    return np.clip(b.astype(int) + noise, 0, 255).astype(np.uint8)


def main():
    os.makedirs(OUT, exist_ok=True)
    a = board()
    b = with_wire(a)
    cv2.imwrite(os.path.join(OUT, "diff_in_a.png"), a)
    cv2.imwrite(os.path.join(OUT, "diff_in_b.png"), b)
    d = cv2.absdiff(a, b)
    cv2.imwrite(os.path.join(OUT, "diff_absdiff.png"), d)
    largest = d.max(axis=2).astype(np.uint8)
    cv2.imwrite(os.path.join(OUT, "diff_largest.png"), largest)
    mask = np.where(largest >= 40, 255, 0).astype(np.uint8)
    cv2.imwrite(os.path.join(OUT, "diff_mask40.png"), mask)
    di = d.astype(np.float64)
    figures = [int((largest > 0).sum()), int(d.max()), float(di.mean()), float((di * di).mean())]
    bright = np.clip(d.astype(int) * 4, 0, 255).astype(np.uint8)
    sheet = np.hstack([a, b, bright, cv2.cvtColor(mask, cv2.COLOR_GRAY2BGR)])
    cv2.imwrite(os.path.join(OUT, "diff_sheet.png"), cv2.resize(sheet, None, fx=2, fy=2, interpolation=cv2.INTER_NEAREST))
    with open(os.path.join(OUT, "diff_figures.csv"), "w", newline="\n") as f:
        f.write("%d,%d,%.12f,%.12f\n" % tuple(figures))
    print("pixels %d, largest %d, mean %.6f, mean squared %.6f" % tuple(figures))
    print("mask at 40: %d pixels" % int((mask == 255).sum()))


if __name__ == "__main__":
    main()
