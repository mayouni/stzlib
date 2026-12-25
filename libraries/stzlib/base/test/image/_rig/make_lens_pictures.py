"""The pictures image_lens_narrated.haro reads: a sheet of 40 QR codes and a board, seen through a lens that bends.

Run:  python make_lens_pictures.py <output folder>      (numpy, opencv-python, segno 1.6.6)

The lens is OpenCV's model, drawn by OpenCV itself: every pixel is the mean of 16 rays,
one at a random place of each sixteenth of it (even places would round every level edge the same way), each carried back through the lens
by cv2.undistortPoints until it agrees to a billionth, then through the camera's place onto the sheet. Then a lens blur, the
2.2 gamma of a camera, and 8 bits. lens_truth.csv holds the lens (f, cx, cy, k1, k2, p1, p2, k3; the first pixel's centre is
0) and, for the board, the nine numbers from millimetres to the straight picture's pixels (0-based).
"""
import sys, os
import numpy as np, cv2, segno
out = sys.argv[1]
W, H, SS = 1280, 720, 4
LENS = dict(f=900.0, cx=628.0, cy=371.0, k1=-0.28, k2=0.09, p1=0.0006, p2=-0.0009, k3=-0.012)
K = np.array([[LENS['f'], 0, LENS['cx']], [0, LENS['f'], LENS['cy']], [0, 0, 1.]])
D = np.array([LENS[k] for k in ('k1', 'k2', 'p1', 'p2', 'k3')])

def straight_rays():
    # the rays of a coarse grid, exact; between its points they are smooth, so cubic reading of the grid is enough
    step = 4
    gx, gy = np.meshgrid(np.arange(-8, W + 9, step, dtype=float), np.arange(-8, H + 9, step, dtype=float))
    p = cv2.undistortPoints(np.dstack([gx, gy]).reshape(-1, 1, 2), K, D, criteria=(3, 500, 1e-12))[:, 0]
    back = cv2.projectPoints(np.c_[p, np.ones(len(p))], np.zeros(3), np.zeros(3), K, D)[0][:, 0]
    assert abs(back - np.c_[gx.ravel(), gy.ravel()]).max() < 1e-7
    rng = np.random.default_rng(20261225)
    jx, jy = rng.random((2, H * SS, W * SS), dtype=np.float32)
    mx = ((np.arange(W * SS, dtype=np.float32)[None, :] + jx) / SS - .5 + 8) / step
    my = ((np.arange(H * SS, dtype=np.float32)[:, None] + jy) / SS - .5 + 8) / step
    return [cv2.remap(p[:, k].reshape(gx.shape).astype(np.float32), mx, my, cv2.INTER_CUBIC) for k in (0, 1)]
RX, RY = straight_rays()

def code(name):
    return np.array(segno.make(name, error='m', micro=False, version=1).matrix, dtype=np.uint8)

def place(rv, tv):  # millimetres to a ray: the sheet turned and moved before the camera
    R = cv2.Rodrigues(np.array(rv, float))[0]
    return np.c_[R[:, 0], R[:, 1], np.array(tv, float)]

def picture(m, codes, side, size):
    inv = np.linalg.inv(m)
    d = inv[2, 0] * RX + inv[2, 1] * RY + inv[2, 2]
    u = (inv[0, 0] * RX + inv[0, 1] * RY + inv[0, 2]) / d
    v = (inv[1, 0] * RX + inv[1, 1] * RY + inv[1, 2]) / d
    light = np.where((u >= 0) & (u < size[0]) & (v >= 0) & (v < size[1]), .75, .10).astype(np.float32)
    for name, x, y in codes:
        # only the part of the picture that can hold the code is looked at
        ring = np.array([[x + side * s, y + side * t, 1] for k in np.linspace(0, 1, 9) for s, t in ((k, 0), (k, 1), (0, k), (1, k))]) @ m.T
        at = cv2.projectPoints(ring / ring[:, 2:], np.zeros(3), np.zeros(3), K, D)[0][:, 0]
        x0, y0 = np.maximum(0, (at.min(0) - 3) * SS).astype(int)
        x1, y1 = np.maximum(0, (at.max(0) + 4) * SS).astype(int)
        if x0 >= W * SS or y0 >= H * SS or x1 <= 0 or y1 <= 0:
            continue
        cu, cv = u[y0:y1, x0:x1], v[y0:y1, x0:x1]
        sq = code(name)
        i, j = np.floor((cv - y) / side * 21).astype(int), np.floor((cu - x) / side * 21).astype(int)
        inside = (i >= 0) & (i < 21) & (j >= 0) & (j < 21)
        light[y0:y1, x0:x1][inside & (sq[np.clip(i, 0, 20), np.clip(j, 0, 20)] > 0)] = .04
    light = light.reshape(H, SS, W, SS).mean((1, 3))
    light = cv2.GaussianBlur(light, (0, 0), .7)
    return np.rint(255 * light ** (1 / 2.2)).astype(np.uint8)

def save(name, p):
    cv2.imwrite(os.path.join(out, name + '.png'), p, [cv2.IMWRITE_PNG_COMPRESSION, 9])

SHEET = [('S%02d' % (r * 8 + c + 1), 6 + 34 * c, 6 + 34 * r) for r in range(5) for c in range(8)]   # 24 mm, every 34 mm
for n, (rv, tv) in enumerate([((.05, -.04, .02), (-139, -88, 158)), ((.30, .12, -.05), (-150, -84, 165)), ((-.12, -.32, .08), (-118, -92, 160))]):
    save('lens_sheet_%d' % (n + 1), picture(place(rv, tv), SHEET, 24, (274, 172)))
BOARD = [('BOARD-TL', 12, 12), ('BOARD-TR', 346, 12), ('BOARD-BR', 346, 186), ('BOARD-BL', 12, 186)]
m = place((.12, -.1, .03), (-205, -128, 330))
save('lens_board', picture(m, BOARD, 42, (400, 240)))
h = K @ m
with open(os.path.join(out, 'lens_truth.csv'), 'w', newline='\n') as f:
    f.write('lens,' + ','.join('%.12g' % LENS[k] for k in ('f', 'cx', 'cy', 'k1', 'k2', 'p1', 'p2', 'k3')) + '\n')
    f.write('board,' + ','.join('%.12g' % t for t in (h / h[2, 2]).ravel()) + '\n')
