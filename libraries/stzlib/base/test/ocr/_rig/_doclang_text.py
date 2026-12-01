# _doclang_text.py <dir> -- the text of each <page>.doclang.txt in <dir>, written beside it as <page>.txt, and the
# count of each element kind over all of them, written as elements.tsv.
#
# DocLang is the markup a document model answers in (elements with a type, a box and a content). The text is what
# stays when the markup goes: one element a line (a paragraph, a heading, a list item, a table row), in the order the
# model wrote them. DocLang is XML: a CDATA section gives its text unchanged and an entity (&amp;, &lt;) its character.
# Nothing is corrected: a letter the model misread stays misread.
import sys, re, html, pathlib, collections

BREAKS = re.compile(r"</[a-z_]{1,40}>|<nl/>|<ldiv/>|<page_break/>")
TAG = re.compile(r"<[a-z_/][^<>]{0,80}>")

def text_of(doclang):
    parts, at = [], 0
    for m in re.finditer(r"<!\[CDATA\[(.*?)\]\]>", doclang, flags=re.S):
        parts.append(html.unescape(TAG.sub(" ", BREAKS.sub("\n", doclang[at:m.start()]))))
        parts.append(m.group(1))
        at = m.end()
    parts.append(html.unescape(TAG.sub(" ", BREAKS.sub("\n", doclang[at:]))))
    lines = [re.sub(r"[ \t]+", " ", ln).strip() for ln in "".join(parts).split("\n")]
    return "\n".join(ln for ln in lines if ln) + "\n"

folder = pathlib.Path(sys.argv[1])
kinds = collections.Counter()
for f in sorted(folder.glob("*.doclang.txt")):
    doclang = f.read_text(encoding="utf-8")
    outside = re.sub(r"<!\[CDATA\[.*?\]\]>", "", doclang, flags=re.S)
    kinds.update(re.findall(r"<([a-z_]+)[ />]", outside))
    (folder / f.name.replace(".doclang.txt", ".txt")).write_text(text_of(doclang), encoding="utf-8", newline="\n")
rows = ["element\tcount"] + [f"{k}\t{n}" for k, n in sorted(kinds.items(), key=lambda kn: (-kn[1], kn[0]))]
(folder / "elements.tsv").write_text("\n".join(rows) + "\n", encoding="utf-8", newline="\n")
print("\n".join(rows))
