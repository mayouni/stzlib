"""THE ORACLE for colour by pixel (SOFTANZA_IMAGE_INTELLIGENCE.md section 6, IM10 item 3).

The engine goes from sRGB to Oklab through one combined matrix. This script goes the long way round, with NumPy: the
sRGB curve, then XYZ by the matrix of CSS Color 4, then the two matrices of Bjorn Ottosson's definition of Oklab. It
first checks those two matrices against the four XYZ-to-Oklab pairs Ottosson publishes, and stops if one is wrong. It
draws two deterministic pictures -- a board with six coloured wires, and the same board where the blue wire is a violet
one and the light has changed a little -- and writes what image_color_narrated.haro compares with:

    _oracle/color_in_a.png, color_in_b.png   the two pictures, 64 x 48
    _oracle/color_wire_mask.png              the pixels of the blue wire of the first, 255
    _oracle/color_figures.csv                one line for each pixel, row by row: L, a, b, the distance to #1F3FBF, and
                                             the distance between the two pictures
    _oracle/color_mean.csv                   the blue wire's pixels, their mean L, a, b, and the distance of that mean
                                             to #1F3FBF
    _oracle/color_sheet.png                  what a person looks at: the two pictures, the distance to the blue (dark is
                                             near), the mask within 0.1 of it, and the difference of the two pictures

Run it in the measurement venv, from anywhere:

    D:\\GitHub\\_wt_dl\\docling-venv\\Scripts\\python.exe -I oracle_color.py

It is re-run only when an expectation is meant to change; the guard itself needs no Python.
"""
import os

import cv2
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.normpath(os.path.join(HERE, "..", "_oracle"))
W, H = 64, 48
BLUE = (0x1F, 0x3F, 0xBF)
WIRES = [BLUE, (0x1E, 0x8E, 0x3E), (0xC8, 0x1E, 0x1E), (0xE8, 0x7A, 0x12), (0x7D, 0x7D, 0x7D), (0xE8, 0xD0, 0x20)]

SRGB_TO_XYZ = np.array([[506752 / 1228815, 87881 / 245763, 12673 / 70218],
                        [87098 / 409605, 175762 / 245763, 12673 / 175545],
                        [7918 / 409605, 87881 / 737289, 1001167 / 1053270]])
M1 = np.array([[0.8189330101, 0.3618667424, -0.1288597137],
               [0.0329845436, 0.9293118715, 0.0361456387],
               [0.0482003018, 0.2643662691, 0.6338517070]])
M2 = np.array([[0.2104542553, 0.7936177850, -0.0040720468],
               [1.9779984951, -2.4285922050, 0.4505937099],
               [0.0259040371, 0.7827717662, -0.8086757660]])
PUBLISHED = [((0.950, 1.000, 1.089), (1.000, 0.000, 0.000)), ((1, 0, 0), (0.450, 1.236, -0.019)),
             ((0, 1, 0), (0.922, -0.671, 0.263)), ((0, 0, 1), (0.153, -1.415, -0.449))]


def xyz_to_oklab(xyz):
    return np.cbrt(xyz @ M1.T) @ M2.T


def oklab(rgb):
    v = np.asarray(rgb, np.float64) / 255.0
    linear = np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)
    return xyz_to_oklab(linear @ SRGB_TO_XYZ.T)


def board(wires, light, seed):
    """64 x 48 in red, green and blue: a pale board, six wires 4 pixels wide, seeded noise, under a light."""
    a = np.zeros((H, W, 3))
    a[:, :] = (228, 226, 214)
    for k, colour in enumerate(wires):
        a[:, 5 + 10 * k:9 + 10 * k] = colour
    noise = np.random.default_rng(seed).integers(-5, 6, a.shape)
    return np.clip(np.rint(a * light) + noise, 0, 255).astype(np.uint8)


def save(name, rgb):
    cv2.imwrite(os.path.join(OUT, name), rgb if rgb.ndim == 2 else rgb[:, :, ::-1])


def main():
    for xyz, lab in PUBLISHED:
        got = xyz_to_oklab(np.array(xyz, np.float64))
        if np.abs(got - np.array(lab)).max() > 0.00051:
            raise SystemExit("the matrices miss a published pair: %s gives %s, not %s" % (xyz, got, lab))
    a = board(WIRES, 1.0, 20261223)
    b = board([(0x6A, 0x3F, 0xBF)] + WIRES[1:], 0.97, 404)
    wire = np.zeros((H, W), np.uint8)
    wire[:, 5:9] = 255
    la, lb = oklab(a), oklab(b)
    blue = oklab(BLUE)
    far = np.sqrt(((la - blue) ** 2).sum(axis=2))
    apart = np.sqrt(((la - lb) ** 2).sum(axis=2))
    mean = la[wire == 255].mean(axis=0)
    save("color_in_a.png", a)
    save("color_in_b.png", b)
    save("color_wire_mask.png", wire)
    with open(os.path.join(OUT, "color_figures.csv"), "w", newline="\n") as f:
        for y in range(H):
            for x in range(W):
                f.write("%.9f,%.9f,%.9f,%.9f,%.9f\n" % (*la[y, x], far[y, x], apart[y, x]))
    with open(os.path.join(OUT, "color_mean.csv"), "w", newline="\n") as f:
        f.write("%d,%.9f,%.9f,%.9f,%.9f\n" % ((wire == 255).sum(), *mean, np.sqrt(((mean - blue) ** 2).sum())))
    near = np.where(far <= 0.1, 255, 0).astype(np.uint8)
    show = lambda g: np.repeat(np.clip(g * 255, 0, 255).astype(np.uint8)[:, :, None], 3, axis=2)
    panels = [("the board", a), ("the other board", b), ("distance to the blue", show(far)),
              ("within 0.1 of it", show(near / 255.0)), ("between the two, x3", show(apart * 3))]
    sheet = np.full((H * 4 + 40, (W * 4 + 16) * len(panels) + 16, 3), (150, 170, 190), np.uint8)
    for k, (title, p) in enumerate(panels):
        x = 16 + k * (W * 4 + 16)
        sheet[28:28 + H * 4, x:x + W * 4] = cv2.resize(p, None, fx=4, fy=4, interpolation=cv2.INTER_NEAREST)
        cv2.putText(sheet, title, (x, 20), cv2.FONT_HERSHEY_SIMPLEX, 0.55, (0, 0, 0), 1, cv2.LINE_AA)
    save("color_sheet.png", sheet)
    print("distance to the blue: %.4f to %.4f; within 0.1 of it: %d pixels, %d of them off the wire"
          % (far.min(), far.max(), (near == 255).sum(), ((near == 255) & (wire == 0)).sum()))
    print("between the pictures: the wire that changed %.4f, elsewhere %.4f (means)" % (apart[wire == 255].mean(), apart[wire == 0].mean()))


if __name__ == "__main__":
    main()
