"""Nuqta OCR 0.8B on the :ocr golden pages (RADAR-NUQTA-01, 2026-12-10).

    <python with Pillow> -I _rig/_nuqta_pages.py <llama-mtmd-cli> <model gguf> <mmproj gguf> <out dir> <page.png> ...

Nuqta is an Arabic document reader that keeps the short vowel marks (arXiv 2612.03484; code Apache-2.0; weights
Apache-2.0 on their card, revision 65f1372a). It runs here on llama.cpp's multimodal command line, built from source
(base/test/clusterbench/_rig/llamacpp), with the settings its card gives: each page enlarged to 2.4 megapixels (the
size it was trained at), --image-max-tokens 4096 so llama.cpp does not shrink it again, a context of 8192, greedy
decoding, the card's own prompt and no system prompt; the chat template in the file switches thinking off. A <think>
or </think> tag left in an answer is dropped.

For each page: <page>.md, the answer untouched; <page>.txt, its text one element a line (Markdown marks and tags taken
off, each table cell its own line, as _ocria_pages.py does); and a line of times.tsv: page, seconds, characters, exit.
The scaled images are written to <out dir>/scaled/ and are not part of the run's record.
"""
import html
import os
import re
import subprocess
import sys
import time

from PIL import Image

PROMPT = ("Transcribe the Arabic text in this image exactly as written. "
          "Include only the diacritics (tashkeel) that are visible in the image.")
TARGET = 2.4e6


def text_of(md):
    """the answer's text, one element a line"""
    body = re.sub(r"</?think>", "", md)
    body = re.sub(r"</?(td|th)[^>]*>", "\n", body)
    body = re.sub(r"<br\s*/?>|</?(tr|table|thead|tbody|p|div|li|ul|ol)[^>]*>", "\n", body)
    body = re.sub(r"<[^>]+>", "", body)
    body = html.unescape(body)
    lines = []
    for ln in body.splitlines():
        ln = re.sub(r"^\s*(#+|>|\\\*|\*|-|\d+[.)])\s+", "", ln)
        ln = ln.replace("**", "").replace("~~", "").replace("\\*", "*").replace("`", "")
        ln = ln.replace("$", "").strip()
        if ln and not re.fullmatch(r"[-|: ]+", ln):
            lines.append(ln)
    return "\n".join(lines) + "\n"


def main(argv):
    cli, model, mmproj, out = argv[1:5]
    pages = argv[5:]
    os.makedirs(os.path.join(out, "scaled"), exist_ok=True)
    rows = []
    for png in pages:
        name = os.path.splitext(os.path.basename(png))[0]
        im = Image.open(png)
        w, h = im.size
        k = (TARGET / (w * h)) ** 0.5
        scaled = os.path.join(out, "scaled", name + ".png")
        im.resize((round(w * k), round(h * k)), Image.LANCZOS).save(scaled)
        cmd = [cli, "-m", model, "--mmproj", mmproj, "--image", scaled, "-p", PROMPT,
               "--temp", "0", "-c", "8192", "--image-max-tokens", "4096", "-n", "4096", "-t", "8"]
        t0 = time.time()
        r = subprocess.run(cmd, capture_output=True)
        sec = time.time() - t0
        answer = r.stdout.decode("utf-8", "replace")
        open(os.path.join(out, name + ".md"), "w", encoding="utf-8", newline="\n").write(answer)
        open(os.path.join(out, name + ".txt"), "w", encoding="utf-8", newline="\n").write(text_of(answer))
        if r.returncode != 0:
            open(os.path.join(out, name + ".err.txt"), "w", encoding="utf-8").write(r.stderr.decode("utf-8", "replace")[-4000:])
        rows.append("%s\t%.1f\t%d\t%d" % (name, sec, len(answer), r.returncode))
        print(rows[-1], flush=True)
    open(os.path.join(out, "times.tsv"), "a", encoding="utf-8", newline="\n").write("\n".join(rows) + "\n")


if __name__ == "__main__":
    main(sys.argv)
