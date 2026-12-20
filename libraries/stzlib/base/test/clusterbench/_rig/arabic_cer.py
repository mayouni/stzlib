"""Character and word error rates of Arabic transcripts against FLEURS' own transcriptions (RADAR-VOXTRALAR-01).

    python -I _rig/arabic_cer.py <transcripts .tsv> [<more .tsv> ...]

A transcripts file holds one line a recording: its path (ending in ar_eg/<file>.wav), a tab, the words -- the format
_rig/wer.py reads. The reference is FLEURS' normalised transcription (column 4 of data/ar_eg/test.tsv, fetched once).

Two readings of each score:
  plain   both sides in NFC, punctuation removed, blanks collapsed
  folded  as plain, and the marks that Arabic writers and models write or leave out freely set aside on both sides:
          the hamza carried by alef, waw and ya, the alef with madda or wasla, the final alef maqsura, the ta marbuta
          read as ha, the short-vowel marks and the tatweel; Arabic-Indic digits read as Western digits
The character rate counts characters of the text with its blanks removed, so a word split in two costs nothing.
"""
import io
import os
import sys
import unicodedata
import urllib.request

FLEURS_TSV = "https://huggingface.co/datasets/google/fleurs/resolve/main/data/ar_eg/test.tsv"
FOLD = {"أ": "ا", "إ": "ا", "آ": "ا", "ٱ": "ا", "ؤ": "و", "ئ": "ي", "ى": "ي", "ة": "ه", "ـ": ""}
MARKS = set(chr(c) for c in range(0x064B, 0x0653)) | {"ٰ"}
DIGITS = {chr(0x0660 + i): str(i) for i in range(10)}


def plain(t):
    t = unicodedata.normalize("NFC", t).lower()
    t = "".join(c if (c.isalnum() or c.isspace() or unicodedata.category(c) == "Mn") else " " for c in t)
    return " ".join(t.split())


def folded(t):
    t = plain(t)
    t = "".join(DIGITS.get(c, FOLD.get(c, c)) for c in t if c not in MARKS)
    return " ".join(t.split())


def edits(a, b):
    d = list(range(len(b) + 1))
    for i in range(1, len(a) + 1):
        prev, d[0] = d[0], i
        for j in range(1, len(b) + 1):
            cur = min(d[j] + 1, d[j - 1] + 1, prev + (a[i - 1] != b[j - 1]))
            prev, d[j] = d[j], cur
    return d[len(b)]


meta = (open(os.environ["FLEURS_TSV_LOCAL"], encoding="utf-8").read() if os.environ.get("FLEURS_TSV_LOCAL")
        else urllib.request.urlopen(FLEURS_TSV).read().decode("utf-8"))
refs = {}
for row in meta.splitlines():
    f = row.split("\t")
    if len(f) > 3:
        refs[f[1]] = f[3]

for path in sys.argv[1:]:
    tot = {k: [0, 0] for k in ("wer plain", "wer folded", "cer plain", "cer folded")}
    for line in io.open(path, encoding="utf-8"):
        if "\t" not in line:
            continue
        rec, hyp = line.rstrip("\n").split("\t", 1)
        ref = refs[rec.replace("\\", "/").split("/")[-1]]
        for name, fn in (("plain", plain), ("folded", folded)):
            r, h = fn(ref), fn(hyp)
            tot["wer " + name][0] += edits(r.split(), h.split())
            tot["wer " + name][1] += len(r.split())
            tot["cer " + name][0] += edits(r.replace(" ", ""), h.replace(" ", ""))
            tot["cer " + name][1] += len(r.replace(" ", ""))
    print("%s: " % os.path.basename(path) + ", ".join("%s %.1f%%" % (k, 100.0 * e / n) for k, (e, n) in tot.items()))
