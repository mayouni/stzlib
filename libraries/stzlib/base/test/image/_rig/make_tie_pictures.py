"""The pictures image_tie_narrated.haro reads: a board of 400 by 240 mm with a QR code near each corner, seen by a camera.

Run:  python make_tie_pictures.py <output folder>      (numpy, opencv-python for the blur and the PNG, segno 1.6.6)

The codes are made by segno, a library that is not the reader. Every pixel is the mean of 36 rays carried back to the
board by the camera's own perspective, so nothing here rounds a corner to a pixel; then a lens blur, the 2.2 gamma of a
camera, and 8 bits. tie_truth.csv holds, for each picture, the nine numbers that take a board point in millimetres to an
image point (counted from 1, the k-th pixel's centre at k).
"""
import sys, os
import numpy as np, cv2, segno
out = sys.argv[1]
W, H, SS, SIDE = 960, 600, 6, 42.0
NAMES = [('BOARD-TL', 12, 12), ('BOARD-TR', 346, 12), ('BOARD-BR', 346, 186), ('BOARD-BL', 12, 186)]
CODES = {n: np.array(segno.make(n, error='m', micro=False, version=1).matrix, dtype=np.uint8) for n, _, _ in NAMES}

def matrix(corners):  # the board's corners (0,0) (400,0) (400,240) (0,240) onto points on pixel edges
    a, b = [], []
    for (u, v), (x, y) in zip([(0, 0), (400, 0), (400, 240), (0, 240)], corners):
        a += [[u, v, 1, 0, 0, 0, -u * x, -v * x], [0, 0, 0, u, v, 1, -u * y, -v * y]]
        b += [x, y]
    return np.append(np.linalg.solve(np.array(a, float), np.array(b, float)), 1).reshape(3, 3)

def picture(m, places, cover=None):
    inv = np.linalg.inv(m)
    x, y = np.meshgrid((np.arange(W * SS) + .5) / SS, (np.arange(H * SS) + .5) / SS)
    d = inv[2, 0] * x + inv[2, 1] * y + inv[2, 2]
    u = (inv[0, 0] * x + inv[0, 1] * y + inv[0, 2]) / d
    v = (inv[1, 0] * x + inv[1, 1] * y + inv[1, 2]) / d
    light = np.where((u >= 0) & (u < 400) & (v >= 0) & (v < 240), .75, .10)
    for name, cx, cy in places:
        i, j = np.floor((v - cy) / SIDE * 21).astype(int), np.floor((u - cx) / SIDE * 21).astype(int)
        inside = (i >= 0) & (i < 21) & (j >= 0) & (j < 21)
        light = np.where(inside & (CODES[name][np.clip(i, 0, 20), np.clip(j, 0, 20)] > 0), .04, light)
    if cover:
        light = np.where((u >= cover[0]) & (u < cover[2]) & (v >= cover[1]) & (v < cover[3]), cover[4] if len(cover) > 4 else .35, light)
    light = light.reshape(H, SS, W, SS).mean((1, 3))
    light = cv2.GaussianBlur(light, (0, 0), .7)
    return np.rint(255 * light ** (1 / 2.2)).astype(np.uint8)

one = matrix([(62.3, 41.8), (905.6, 22.4), (921.7, 566.1), (38.9, 531.2)])
two = matrix([(65.3, 42.8), (908.1, 24.4), (923.7, 567.6), (41.4, 531.7)])  # the camera moved by a few pixels
off = [(n, x + (3 if n == 'BOARD-BR' else 0), y) for n, x, y in NAMES]      # the marker BR stuck 3 mm to the right
rows = []
for name, m, places, cover in [('tie_board', one, NAMES, None), ('tie_moved', two, NAMES, None),
                               ('tie_finger', one, NAMES, (378, 218, 400, 240)),  # 5 by 5 squares of BR: still read
                               ('tie_tape', one, NAMES, (387, 186, 395, 228, .75)),  # white tape over half of BR's last column
                               ('tie_hidden', one, NAMES, (365, 200, 400, 240)), ('tie_marker_off', one, off, None)]:
    cv2.imwrite(os.path.join(out, name + '.png'), picture(m, places, cover), [cv2.IMWRITE_PNG_COMPRESSION, 9])
    half = np.array([[1, 0, .5], [0, 1, .5], [0, 0, 1.]]) @ m   # edges to image points
    rows.append(name + ',' + ','.join('%.12g' % t for t in (half / half[2, 2]).ravel()))

# Four codes far apart, small for the board. Three finder patterns of three different codes stand as those of one enormous
# code would, and quirc measures it at more than the 177 squares a side a QR can have (HARNESS-CODES-WHOLEPICTURE-01).
W, H, SS = 1200, 600, 3
seen = np.float64([[79.5, 39.5], [1150, 9.5], [1190, 590], [29.5, 540]])
far = matrix(seen) @ np.diag([400 / 1200, 240 / 600, 1])
def far_apart():
    inv = np.linalg.inv(far)
    x, y = np.meshgrid((np.arange(W * SS) + .5) / SS, (np.arange(H * SS) + .5) / SS)
    d = inv[2, 0] * x + inv[2, 1] * y + inv[2, 2]
    u, v = [(inv[k, 0] * x + inv[k, 1] * y + inv[k, 2]) / d for k in (0, 1)]
    light = np.where((u >= 0) & (u < 1200) & (v >= 0) & (v < 600), .82, 0)
    for name, cx, cy in [('BOARD-TL', 30, 30), ('BOARD-TR', 1128, 30), ('BOARD-BR', 1128, 528), ('BOARD-BL', 30, 528)]:
        i, j = np.floor((v - cy) / 2).astype(int), np.floor((u - cx) / 2).astype(int)
        light = np.where((i >= -4) & (i < 25) & (j >= -4) & (j < 25), 1, light)
        inside = (i >= 0) & (i < 21) & (j >= 0) & (j < 21)
        light = np.where(inside & (CODES[name][np.clip(i, 0, 20), np.clip(j, 0, 20)] > 0), 0, light)
    return np.rint(255 * light.reshape(H, SS, W, SS).mean((1, 3))).astype(np.uint8)
cv2.imwrite(os.path.join(out, 'codes_far_apart.png'), far_apart(), [cv2.IMWRITE_PNG_COMPRESSION, 9])
open(os.path.join(out, 'tie_truth.csv'), 'w', newline='\n').write('\n'.join(rows) + '\n')
