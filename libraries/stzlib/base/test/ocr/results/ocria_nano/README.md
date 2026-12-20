# ocria_nano -- OCRia-nano 1.5 on the OCR golden pages (RADAR-OCRIANANO15-01, 2026-12-15)

OCRia-nano is LlamaIndex's reader for documents on a processor alone: a text detector, a router that sends each line
to one of four recognizers (Latin, CJK, right-to-left, about seventeen other scripts), and a table and layout model,
32 million parameters and 99 MB of files in all. This folder holds one run of it on the seven pages of the `:ocr`
golden set, version v2, with the same rule as `../docling_v2/`, `../ocria1/` and `../nuqta/`. Its licence (the
OCRia-nano Model License, a modified Open RAIL-M) charges companies above two million dollars a year, so it is a
comparison here and does not ship with Softanza.

## What was run

- **The model**: `huggingface.co/llamaindex/OCRia-nano` at revision `acdb19905831e1ab757e9c52d2c41acdf93ad9e7`,
  downloaded by the Radar desk on the Principal's approval (2026-12-15, "Approve the OCRia-nano download"), every
  model file equal to the SHA-256 the Hub publishes; the hashes are in `SHA256SUMS` beside this file.
- **The runner**: LiteParse 2.24.0 (Apache-2.0), the parser these files are made for, installed into a venv of its
  own from its wheel `liteparse-2.24.0-cp310-abi3-win_amd64.whl` (pypi.org, 12,996,081 bytes, SHA-256
  `b1cf17c3479e07cc97c954dc1edb4b0847a9aa52699f56d6a6fe19015c97c060`), no other package. The model package was installed
  from the local copy (`models.pull("ocria-nano", from_dir=...)`); LiteParse fetched ONNX Runtime 1.31.1 itself,
  `onnxruntime.dll`, 17,253,728 bytes, SHA-256 `cb2fa518b18356617f6f9f460c012501da2819ec7e5c1d80bd8f5de20492db0c`,
  equal to the hash LiteParse pins. `../../_rig/_ocria_nano_pages.py` hands each page image to LiteParse with its
  own settings, once with plain text out (`text/`) and once with Markdown (`markdown/`).

## The score

The faculty's own rule (`../../_rig/score_reference_text.haro`, on haro.exe v0.84): a golden sentence counts when the
text read from its document's pages contains it, punctuation included. "Without the marks" sets aside the hamza
carried by alef, waw and ya, the alef with madda, the final alef maqsura and the short-vowel marks, on both sides.
The two forms of output give the same counts.

| reader | French (9) | Arabic (8) | Arabic, marks set aside | Russian (9) | seconds a page |
|---|---|---|---|---|---|
| the platform's reader (the floor) | 9 | 5 | | 0 | 0.5 to 0.8 |
| the engine's model (PP-OCR) | 9 | 0 | | 8 | about 7 |
| Granite Docling V2 500M | 9 | 1 | 5 | 7 | 47 |
| OCRia-1, 8 bits | 9 | 6 | 8 | 9 | 263 |
| Nuqta 0.8B, 4 bits | 8 | 8 | 8 | 0 | 49 (39 to 61) |
| **OCRia-nano 1.5** | **8** | **1** | **2** | **7** | **2.0 (1.3 to 3.2)** |

**Arabic.** The words are mostly read right, and the sentences are lost at their punctuation: in a right-to-left
line the final period lands on the wrong side of the last word ("وبطاقة .الهوية" for "وبطاقة الهوية."), and where two
sentences run on in one line the period or the comma between them is dropped. Two words are misread ("والا" for
"ولا", "األأمان" for "الأمان"). The rule needs the sentence whole, so each of these is a miss.

**French.** One sentence is missed by "IIs" read for "Ils".

**Russian.** Two sentences are missed: "TM-200" written with the Latin T and M where the page has the Cyrillic
letters, and "соотвествие" with a letter dropped.

**What it means for the faculty.** At about two seconds a page on a processor, it reads French and Russian nearly
as the model readers do, about 25 times faster than Granite Docling and Nuqta and 130 times faster than OCRia-1, which
reads all three scripts better (9, 6, 9). Its Arabic punctuation is where it falls short of Nuqta and OCRia-1. Its
licence keeps it a comparison: the shippable readers of the faculty stay the floor, the engine's PP-OCR, and Nuqta
for Arabic.

## Files

- `text/<page>.raw`, `markdown/<page>.raw`: LiteParse's answer, untouched.
- `text/<page>.txt`, `markdown/<page>.txt`: its text, one element a line.
- `text/times.tsv`, `markdown/times.tsv`: page, seconds, answer characters, exit status.
- `text/score.txt`, `markdown/score.txt`: each golden sentence with its verdict, then the count per language.
- `SHA256SUMS`: the model files run, as the Radar desk recorded them.

The model files, LiteParse's venv and its model folder were outside the tree and are removed after this run; the
revision and the hashes above bring them back.
