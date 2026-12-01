# docling_v2 -- Granite Docling V2 500M on the OCR golden pages (RADAR-DOCLINGV2-01 a, 2026-12-01)

Granite Docling V2 is IBM's open model that reads a page image and answers with the page's content in DocLang, a
markup that gives each part of the page a type (heading, paragraph, table, list), a box and its text. This folder
holds one run of its 500M size on the seven pages of the `:ocr` golden set, version v2: two French pages (z09), two
Arabic pages (y11) and three Russian pages (u06), each a 150-dpi grey image from `_data`.

## What was run

- **The model**: `ibm-granite/granite-docling-v2-500m`, revision `54ee27705cf09546fe711a6641a30fc65db52bf9`,
  Apache 2.0. Its weights file `model.safetensors` is 1,153,217,716 bytes, SHA-256
  `eb24074394103f012c7286c221bcc44bd90724b1d0ee7a592efb205cdeac8338`; `tokenizer.json` is 13,385,514 bytes, SHA-256
  `15021f1dcf6a15acdd41da0894165be39af26e75ca96b0bcd9db9a444fa62461`. The whole repository at that revision is
  1,169,290,714 bytes.
- **The runner**: the path the model card gives, in `_rig/_docling_v2_pages.py`: transformers 5.23.0 (wheel
  13,336,114 bytes, SHA-256 `018e82fd07490ad5bb58414f65e31576033dc7f36bed10c574843f69b90991bf`), torch 2.14.1 on the
  processor, eight threads, float32, the prompt `<doclang>`, greedy decoding.
- **Two passes.** The model looks at a page in tiles and spends 64 or 256 tokens on each. A small part of the
  model, which the card calls the density router, chooses between the two for each page. `router/` is the pass
  where it chose: 64 tokens a tile on all seven pages. `tokens256/` is a second pass with 256 asked for.

## The score

The rule is the faculty's own: a golden sentence counts when the text read from its document's pages contains it
(`_rig/score_reference_text.haro` calls the library's checker on each page's text, on haro.exe v0.79). The first two
rows are the readers filed in `base/ocr/ocr.zmdl.txt`.

| reader | French (9 sentences) | Arabic (8) | Russian (9) | seconds a page |
|---|---|---|---|---|
| the platform's reader (the floor) | 9 | 5 | 0 | 0.5 to 0.8 |
| the engine's model (PP-OCR) | 9 | 0 | 8 | about 7 |
| Granite Docling V2 500M, 64 tokens a tile | 9 | 1 | 7 | 46.9 (36.8 to 60.1) |
| Granite Docling V2 500M, 256 tokens a tile | 9 | 1 | 8 | 52.7 (41.6 to 64.3) |

**Arabic.** The model writes Arabic almost without the hamza, the small mark that alef, waw and ya carry: it
writes الامان for الأمان and يوخذ for يؤخذ. The golden sentences carry it, so seven of eight are missed. With that
mark, the alef with madda, the final alef maqsura and the short-vowel marks set aside on both sides, it finds 5 of
8 at 64 tokens a tile and 3 of 8 at 256. The three it still misses at 64 hold a misread word each: غيني for يغني,
المجهورات for المجوهرات, ثلقائياً for تلقائيًا. The platform's reader finds 5 of 8 under the faculty's rule as it
stands, so the floor keeps Arabic.

**Russian.** The two misses at 64 tokens a tile are one character each: ТМ-2000 for ТМ-200 and `config.in` for
`config.ini`. At 256 the first is read right.

**French.** Every sentence is found in both passes.

**Time.** 13.3 tokens a second on this processor at 64 tokens a tile, 11.8 at 256. A page costs 455 to 742 tokens
of answer. The model's files load in 2 to 3 seconds.

## What the markup holds

Over the seven pages at 64 tokens a tile the model wrote 29 paragraphs, 27 headings, 10 tables (196 cells with
content, 33 column headers, 6 cells merged downward and 2 merged across), 5 lists with 19 items, 2 code elements,
9 page headers and 9 page footers, each with its box (`router/elements.tsv`). The Russian
table of parameters comes back with its two-row header, "min." and "max." under one merged title. This is the
part of a page the two line readers above do not give, and it is what
`base/doc/design/SOFTANZA_DOCLANG_MAPPING.md` maps onto the PDF reader's blocks.

## Files

- `<page>.doclang.txt`: the model's answer, untouched.
- `<page>.txt`: its text, one element a line, written by `_rig/_doclang_text.py`.
- `times.tsv`: page, tokens a tile, tokens of the question, tokens of the answer, seconds.
- `elements.tsv`: the count of each element kind.
- `score.txt`: each golden sentence with its verdict, then the count per language.
