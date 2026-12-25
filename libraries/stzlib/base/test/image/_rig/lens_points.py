"""Writes the assertions of scene 1 of image_lens_narrated.haro: OpenCV's own projectPoints with the lens of
lens_truth.csv. Run: python lens_points.py ../_oracle/lens_truth.csv      Points are image points, counted from 1."""
import sys, numpy as np, cv2
f, cx, cy, *d = [float(x) for x in open(sys.argv[1]).readline().split(',')[1:]]
K = np.array([[f, 0, cx], [0, f, cy], [0, 0, 1]])
for x, y in ((1, 1), (1280, 100), (640, 720), (-150, 300), (1400, 800)):
    q = cv2.projectPoints(np.array([[(x - 1 - cx) / f, (y - 1 - cy) / f, 1.]]), np.zeros(3), np.zeros(3), K, np.array(d))[0].ravel() + 1
    print('\tThen("OpenCV puts (%d, %d) at (%.3f, %.3f)", LensGap(oTrue.ToBent([ %d, %d ]), [ %.7ff, %.7ff ]) < 0.00001f, true)' % (x, y, *q, x, y, *q))
    print('\tThen("...and it comes back", LensGap(oTrue.ToStraight(oTrue.ToBent([ %d, %d ])), [ %d, %d ]) < 0.00001f, true)' % (x, y, x, y))
