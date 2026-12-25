"""The pictures image_curves_narrated.haro reads: wires whose middle is known, and a board before and after a wire is laid.

Run:  python make_curve_pictures.py <output folder> [<folder that holds scikit-image>]      (numpy, opencv-python, segno)

curve_wires.png     two wires that cross, a ring that one of them crosses and a hoop alone, 9 pixels wide, each pixel the mean of 64; the middles are WIRES below
curve_slants.png    a bar 30 pixels wide, cut square and turned by 20 degrees; two wires 11 wide that cross at 17 degrees
curve_blobs.png     a random shape; curve_blobs_thin.png is scikit-image 0.26's morphology.thin of it (only made when the
                    second argument is given)
curve_board.png     a board with its four QR codes, seen aslant; curve_board_wire.png the same with one wire laid on it, and
                    each with its own camera noise
curve_truth.csv     the points of each wire's middle: name, x, y (image points for the wires, millimetres for the board)
"""
import sys
import numpy as np, cv2, segno
out = sys.argv[1]
rng = np.random.default_rng(20261225)
rows = []

def wires():
    k, w, h = 8, 400, 260
    t = np.linspace(0, 1, 801)
    lines = {
        'wave': np.c_[30 + 340 * t, 130 + 60 * np.sin(2 * np.pi * t)],
        'bow': np.c_[200 + 60 * np.sin(np.pi * t) - 30, 20 + 215 * t],
        'ring': np.c_[330 + 38 * np.cos(2 * np.pi * t), 60 - 38 * np.sin(2 * np.pi * t)],
        'hoop': np.c_[60 + 22 * np.cos(2 * np.pi * t), 220 - 22 * np.sin(2 * np.pi * t)],
    }
    a = np.zeros((h * k, w * k), np.uint8)
    for name, p in lines.items():
        cv2.polylines(a, [np.round((p - .5) * k * 16 - 8).astype(np.int32)], False, 255, 9 * k, cv2.LINE_8, 4)
        for q in p[::8]:
            rows.append((name, q[0], q[1]))
    cv2.imwrite(f'{out}/curve_wires.png', cv2.resize(a, (w, h), interpolation=cv2.INTER_AREA))

def slants():
    k = 8
    a = np.zeros((240 * k, 640 * k), np.uint8)
    def bar(x, y, long, degrees, t):
        u = np.array([np.cos(np.radians(degrees)), np.sin(np.radians(degrees))])
        v = np.array([-u[1], u[0]]) * t / 2
        p = np.array([x, y]) - .5
        cv2.fillPoly(a, [np.round((np.array([p - u * long / 2 + v, p + u * long / 2 + v, p + u * long / 2 - v, p - u * long / 2 - v])) * k).astype(np.int32)], 255)
    bar(160, 120, 180, 20, 30)
    bar(480, 120, 280, 8.5, 11)
    bar(480, 120, 280, -8.5, 11)
    cv2.imwrite(f'{out}/curve_slants.png', cv2.resize(a, (640, 240), interpolation=cv2.INTER_AREA))

def blobs(where):
    a = np.where(cv2.GaussianBlur(rng.normal(size=(200, 300)), (0, 0), 4) > 0, 255, 0).astype(np.uint8)
    cv2.imwrite(f'{out}/curve_blobs.png', a)
    sys.path.insert(0, where)
    from skimage.morphology import thin
    cv2.imwrite(f'{out}/curve_blobs_thin.png', thin(a > 127).astype(np.uint8) * 255)

def board():
    # h-small.harness's wire W3 with the detour stzHarnessDeviation_measured.haro works out on paper
    seen = np.array([[100, 300], [300, 300], [330, 342], [450, 342], [480, 300], [700, 300], [940, 120]], float)
    for q in seen:
        rows.append(('w3', q[0], q[1]))
    mm = 4                                     # pixels a millimetre in the flat drawing
    flat = np.full((560 * mm, 1200 * mm), 170, np.uint8)
    for name, x, y in (('CB-TL', 20, 20), ('CB-TR', 1096, 20), ('CB-BR', 1096, 456), ('CB-BL', 20, 456)):
        code = np.array(segno.make(name, error='m', micro=False, version=1).matrix, np.uint8)
        side = 84 * mm
        i = np.arange(side) * 21 // side
        quiet = 16 * mm
        flat[y * mm - quiet:y * mm + side + quiet, x * mm - quiet:x * mm + side + quiet] = 235
        flat[y * mm:y * mm + side, x * mm:x * mm + side] = np.where(code[np.ix_(i, i)] > 0, 15, 235)
    laid = flat.copy()
    cv2.polylines(laid, [np.round((seen * mm - .5) * 16).astype(np.int32)], False, 40, 8 * mm, cv2.LINE_AA, 4)
    ss = 3
    corners = np.float32([[0, 0], [1200, 0], [1200, 560], [0, 560]]) * mm - .5
    camera = np.float32([[60, 70], [1225, 40], [1190, 640], [95, 600]]) * ss
    m = cv2.getPerspectiveTransform(corners, camera)
    for name, a in (('board', flat), ('board_wire', laid)):
        b = cv2.warpPerspective(a, m, (1280 * ss, 720 * ss), flags=cv2.INTER_AREA, borderValue=60)
        b = cv2.resize(b, (1280, 720), interpolation=cv2.INTER_AREA).astype(float)
        cv2.imwrite(f'{out}/curve_{name}.png', np.clip(np.round(cv2.GaussianBlur(b, (0, 0), .7) + rng.normal(0, 2, b.shape)), 0, 255))

wires()
slants()
if len(sys.argv) > 2:
    blobs(sys.argv[2])
board()
with open(f'{out}/curve_truth.csv', 'w', newline='\n') as f:
    for n, x, y in rows:
        f.write(f'{n},{x:.6f},{y:.6f}\n')
