"""OCRia-nano 1.5 on the :ocr golden pages, through LiteParse (RADAR-OCRIANANO15-01, 2026-12-15).

    <python with liteparse> -I -X utf8 _rig/_ocria_nano_pages.py <out dir> <text|markdown> <page.png> ...

    with LITEPARSE_MODEL_DIR naming the folder the ocria-nano package was installed into, and ORT_DISABLE_TELEMETRY=1.

OCRia-nano is LlamaIndex's CPU document reader: a text detector, a router that sends each line to one of four
recognizers (Latin, CJK, right-to-left, about seventeen other scripts), and a table and layout model, 32 million
parameters in all. Its files are not a model with its own inference script: LiteParse runs them (Apache-2.0), and so
does this runner, with LiteParse's own settings and nothing changed. Its licence (a modified Open RAIL-M) charges
companies above two million dollars, so it is a comparison here and never ships.

For each page: <page>.raw, LiteParse's answer untouched; <page>.txt, its text one element a line (for markdown the
marks and tags taken off and each table cell its own line, as _nuqta_pages.py does; for text the columns LiteParse
spaces apart split at a run of three blanks or more); and a line of times.tsv: page, seconds, characters, exit.
"""
import html
import os
import re
import sys
import time

from liteparse import LiteParse


def text_of_markdown(md):
    """the answer's text, one element a line"""
    body = re.sub(r"</?(td|th)[^>]*>", "\n", md)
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


def text_of_text(tx):
    """the layout text, one element a line: a run of three blanks or more parts two columns"""
    lines = []
    for ln in tx.splitlines():
        for cell in re.split(r" {3,}", ln):
            cell = cell.strip()
            if cell:
                lines.append(cell)
    return "\n".join(lines) + "\n"


def main(argv):
    out, fmt = argv[1], argv[2]
    pages = argv[3:]
    if fmt not in ("text", "markdown"):
        print("the format is text or markdown")
        return 2
    os.makedirs(out, exist_ok=True)
    parser = LiteParse(ocr_backend="ocria-nano", output_format=fmt)
    rows = []
    for png in pages:
        name = os.path.splitext(os.path.basename(png))[0]
        t0 = time.time()
        status = 0
        answer = ""
        try:
            answer = parser.parse(png).text
        except Exception as e:  # a page that fails is recorded, not hidden
            status = 1
            answer = ""
            print(name, "failed:", e)
        secs = time.time() - t0
        with open(os.path.join(out, name + ".raw"), "w", encoding="utf-8", newline="\n") as f:
            f.write(answer)
        text = text_of_markdown(answer) if fmt == "markdown" else text_of_text(answer)
        with open(os.path.join(out, name + ".txt"), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        rows.append(f"{name}\t{secs:.1f}\t{len(answer)}\t{status}")
        print(rows[-1])
    with open(os.path.join(out, "times.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(rows) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
