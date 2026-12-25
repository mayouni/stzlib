#!/usr/bin/env python3
"""The seed files of the media fuzz harness (src/fuzz_media.zig): small valid files, one per variant, written once.

  python gen_fuzz_seeds.py            writes src/fuzz_seeds/

Pillow writes the pictures and fontTools the two fonts, whose glyphs are drawn here (no foundry's outlines). The FLAC
and the MP3 are written by hand: a FLAC of verbatim and fixed subframes, and MPEG-1 Layer III frames with filled side
information. Nothing here is copied from anybody's file."""
import io, os, random, struct, sys, wave
from PIL import Image

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src", "fuzz_seeds")
os.makedirs(OUT, exist_ok=True)
rnd = random.Random(20261225)

def put(name, data):
    with open(os.path.join(OUT, name), "wb") as f:
        f.write(data)
    print(f"{len(data):6} {name}")

# ---- pictures
W, H = 24, 17
rgb = Image.new("RGB", (W, H))
rgb.putdata([((x * 9 + y) % 256, (y * 13) % 256, rnd.randrange(256) if x > 12 else 80) for y in range(H) for x in range(W)])
rgba = rgb.convert("RGBA"); rgba.putalpha(Image.linear_gradient("L").resize((W, H)))
gray = rgb.convert("L"); pal = rgb.quantize(16); la = rgba.convert("LA")

def save(im, name, fmt, **k):
    b = io.BytesIO(); im.save(b, fmt, **k); put(name, b.getvalue())

save(rgb, "rgb.png", "PNG"); save(rgba, "rgba.png", "PNG"); save(pal, "pal.png", "PNG", transparency=3)
save(rgb.convert("I;16") if False else gray, "gray.png", "PNG")
save(rgb, "base.jpg", "JPEG", quality=60); save(rgb, "prog.jpg", "JPEG", quality=60, progressive=True)
save(rgb, "rst.jpg", "JPEG", quality=70, subsampling=2, restart_marker_blocks=2)
ex = Image.Exif(); ex[0x0112] = 6; save(rgb, "exif.jpg", "JPEG", exif=ex)
save(pal, "pal.gif", "GIF", transparency=2)
save(pal, "anim.gif", "GIF", save_all=True, append_images=[gray.quantize(8)], loop=0)
save(rgb, "rgb.bmp", "BMP"); save(pal, "pal.bmp", "BMP")
save(rgb, "rle.tga", "TGA", compression="tga_rle"); save(pal, "pal.tga", "TGA")
save(rgb, "lossy.webp", "WEBP", quality=50); save(rgba, "alpha.webp", "WEBP", quality=50)
save(rgba, "lossless.webp", "WEBP", lossless=True); save(pal.convert("RGB"), "pal.webp", "WEBP", lossless=True)
for c, n in ((None, "none"), ("tiff_lzw", "lzw"), ("tiff_adobe_deflate", "deflate"), ("packbits", "packbits")):
    save(rgb, f"{n}.tif", "TIFF", **({"compression": c} if c else {}))
save(pal, "pal.tif", "TIFF"); save(la, "la.tif", "TIFF")

def psd():  # 8BPS, RGB, 8 bits, run-length rows
    row = bytes([0xFD, 7, 3, 1, 2, 3, 4])            # four 7s, then four literals: eight pixels
    n = 6 * 3
    return (b"8BPS" + struct.pack(">H6xHIIHH", 1, 3, 6, 8, 8, 3) + struct.pack(">III", 0, 0, 0)
            + struct.pack(">H", 1) + struct.pack(">H", len(row)) * n + row * n)
put("rle.psd", psd())

# ---- sound
def wav(width, fn, ch=2, n=300):
    b = io.BytesIO(); w = wave.open(b, "wb"); w.setnchannels(ch); w.setsampwidth(width); w.setframerate(16000)
    w.writeframes(b"".join(fn(i) for i in range(n * ch))); w.close(); return b.getvalue()
put("s16.wav", wav(2, lambda i: struct.pack("<h", (i * 211) % 20000 - 10000)))
put("s24.wav", wav(3, lambda i: struct.pack("<i", (i * 70001) % 8000000 - 4000000)[:3], ch=1))
def riff(fmt, data, extra=b""):
    body = b"WAVE" + b"fmt " + struct.pack("<I", len(fmt)) + fmt + extra + b"data" + struct.pack("<I", len(data)) + data
    return b"RIFF" + struct.pack("<I", len(body)) + body
junk = bytes(rnd.randrange(256) for _ in range(512))
coefs = b"".join(struct.pack("<hh", a, b) for a, b in ((256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)))
put("ms.wav", riff(struct.pack("<HHIIHHHHH", 2, 1, 8000, 4096, 256, 4, 32, 500, 7) + coefs,
                   b"".join(bytes([k]) + junk[k:k + 255] for k in (0, 1)), b"fact" + struct.pack("<II", 4, 1000)))
put("ima.wav", riff(struct.pack("<HHIIHHHH", 0x11, 1, 8000, 4055, 256, 4, 2, 505),
                    (b"\x10\x00\x05\x00" + junk[:252]) * 2, b"fact" + struct.pack("<II", 4, 1010)))
put("ulaw.wav", riff(struct.pack("<HHIIHHH", 7, 1, 8000, 8000, 1, 8, 0), junk[:300]))

def crc8(d):
    c = 0
    for x in d:
        c ^= x
        for _ in range(8): c = ((c << 1) ^ 7) & 255 if c & 128 else (c << 1) & 255
    return c
def crc16(d):
    c = 0
    for x in d:
        c ^= x << 8
        for _ in range(8): c = ((c << 1) ^ 0x8005) & 0xFFFF if c & 0x8000 else (c << 1) & 0xFFFF
    return c
class Bits:
    def __init__(s): s.b = []
    def w(s, v, n): s.b += [(v >> (n - 1 - i)) & 1 for i in range(n)]
    def out(s):
        while len(s.b) % 8: s.b.append(0)
        return bytes(int("".join(map(str, s.b[i:i + 8])), 2) for i in range(0, len(s.b), 8))
def flac():
    BS, frames = 192, []
    for f in range(3):
        head = bytes([0xFF, 0xF8, 0x10 | 0x0, 0x08, f])       # 192 samples, the stream's rate, mono, 16 bits, frame f
        head += bytes([crc8(head)])
        b = Bits(); s = [(i * i * 7 + f * 31) % 4000 - 2000 for i in range(BS)]
        if f == 0:
            b.w(0b00000010, 8)                                  # verbatim
            for v in s: b.w(v & 0xFFFF, 16)
        else:
            b.w((0b001000 | f) << 1, 8)                         # fixed predictor of order f
            for v in s[:f]: b.w(v & 0xFFFF, 16)
            r = s
            for _ in range(f): r = [r[i] - r[i - 1] for i in range(1, len(r))]
            b.w(0, 2); b.w(0, 4); b.w(8, 4)                     # Rice, one partition, parameter 8
            for v in r:
                u = v * 2 if v >= 0 else -v * 2 - 1
                b.w(1, (u >> 8) + 1); b.w(u & 255, 8)
        fr = head + b.out(); frames.append(fr + struct.pack(">H", crc16(fr)))
    si = struct.pack(">HH", BS, BS) + bytes(6) + ((16000 << 44) | (0 << 41) | (15 << 36) | (BS * 3)).to_bytes(8, "big") + bytes(16)
    seek = struct.pack(">QQH", 0, 0, BS) + struct.pack(">QQH", BS, len(frames[0]), BS)
    vc = struct.pack("<I", 4) + b"stz " + struct.pack("<I", 1) + struct.pack("<I", 7) + b"TITLE=x"
    def blk(t, d, last=0): return bytes([last << 7 | t]) + len(d).to_bytes(3, "big") + d
    return b"fLaC" + blk(0, si) + blk(3, seek) + blk(4, vc, 1) + b"".join(frames)
put("mix.flac", flac())
def mp3():
    out = b""
    for f in range(5):                                          # MPEG-1 Layer III, 64 kbit/s, 44.1 kHz, mono: 208 bytes
        side = Bits(); side.w(0, 9); side.w(0, 5); side.w(0, 4)
        for g in range(2):
            side.w(700, 12); side.w(40, 9); side.w(170, 8); side.w(3, 4); side.w(0, 1)
            for t in (5, 7, 13): side.w(t, 5)
            side.w(4, 4); side.w(3, 3); side.w(0, 3)
        out += b"\xFF\xFB\x50\xC4" + side.out()[:17].ljust(17, b"\0") + bytes(rnd.randrange(256) for _ in range(208 - 21))
    return out
put("l3.mp3", mp3())

# ---- fonts
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.t2CharStringPen import T2CharStringPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
ORDER = [".notdef", "space", "x", "o", "f", "i", "fi", "xo"]
CMAP = {32: "space", 0x78: "x", 0x6F: "o", 0x66: "f", 0x69: "i", 0xFB01: "fi"}
def draw(p, g):
    if g in ("x", "f", "i", ".notdef", "fi"):
        k = ORDER.index(g) * 30
        p.moveTo((50 + k, 0)); p.lineTo((50 + k, 600)); p.lineTo((400 + k, 500)); p.lineTo((300, 0)); p.closePath()
    if g in ("o", "fi"):
        p.moveTo((250, 0))
        if isinstance(p, TTGlyphPen):
            p.qCurveTo((0, 0), (0, 250), (0, 500), (250, 500)); p.qCurveTo((500, 500), (500, 250), (500, 0), (250, 0))
        else:
            p.curveTo((0, 0), (0, 500), (250, 500)); p.curveTo((500, 500), (500, 0), (250, 0))
        p.closePath()
FEA = "languagesystem DFLT dflt; feature liga { sub f i by fi; } liga; feature kern { pos x o -40; pos [x f] [o i] <-10 0 -20 0>; } kern;"
for ttf in (True, False):
    fb = FontBuilder(1000, isTTF=ttf); fb.setupGlyphOrder(ORDER); fb.setupCharacterMap(CMAP)
    if ttf:
        gl = {}
        for g in ORDER[:-1]:
            p = TTGlyphPen(None); draw(p, g); gl[g] = p.glyph()
        p = TTGlyphPen(gl); p.addComponent("x", (1, 0, 0, 1, 0, 0)); p.addComponent("o", (0.5, 0.1, 0, 0.5, 300, 40)); gl["xo"] = p.glyph()
        fb.setupGlyf(gl)
    else:
        cs = {}
        for g in ORDER:
            p = T2CharStringPen(600, None); draw(p, g); cs[g] = p.getCharString()
        fb.setupCFF("StzSeed", {}, cs, {})
    fb.setupHorizontalMetrics({g: (600, 0) for g in ORDER}); fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupOS2(sTypoAscender=800, usWinAscent=800, usWinDescent=200); fb.setupPost(); fb.setupNameTable({"familyName": "StzSeed", "styleName": "R"})
    fb.addOpenTypeFeatures(FEA)
    b = io.BytesIO(); fb.save(b); put("seed.ttf" if ttf else "seed.otf", b.getvalue())

# ---- databases: small pages, so that a file of a few KB holds every kind of page
import sqlite3, tempfile
def database(name, page, vacuum, encoding):
    p = os.path.join(tempfile.mkdtemp(), "s.db")
    d = sqlite3.connect(p, isolation_level=None)
    for t in (f"PRAGMA page_size={page}", f"PRAGMA auto_vacuum={vacuum}", f"PRAGMA encoding='{encoding}'",
              "CREATE TABLE t(id INTEGER PRIMARY KEY AUTOINCREMENT, a TEXT, b REAL, c BLOB)",
              "CREATE INDEX ia ON t(a, b)", "CREATE INDEX ie ON t(length(c)) WHERE b > 2",
              "CREATE TABLE w(k TEXT PRIMARY KEY, v ANY) WITHOUT ROWID",
              "CREATE TABLE g(x INT, y INT AS (x * 2), z TEXT AS (x || 'z') STORED, CHECK (x < 100000))",
              "CREATE VIEW v AS SELECT t.a, w.v FROM t JOIN w ON t.a = w.k",
              "CREATE TRIGGER r AFTER INSERT ON g BEGIN INSERT INTO w VALUES('t' || new.x, new.x); END"):
        d.execute(t)
    for i in range(24):
        d.execute("INSERT INTO t(a, b, c) VALUES(?, ?, ?)", (f"key-{i * 7 % 24:02d}", i / 3, bytes([i]) * (1500 if i == 5 else 9 * (i % 4))))
        d.execute("INSERT INTO w VALUES(?, ?)", (f"key-{i:02d}", [i, i / 7, "v" * i, None][i % 4]))
    for i in range(6): d.execute("INSERT INTO g(x) VALUES(?)", (i * 300,))
    d.execute("DELETE FROM t WHERE id BETWEEN 15 AND 20")      # free pages and free blocks
    d.execute("ANALYZE"); d.close()
    put(name, open(p, "rb").read()); os.remove(p); os.rmdir(os.path.dirname(p))
database("small.db", 512, 0, "UTF-8")
database("vacuum.db", 512, 1, "UTF-16le")
