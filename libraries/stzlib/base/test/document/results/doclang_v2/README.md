# doclang_v2 -- a document model's pages as blocks, scored beside the native reader (RADAR-DOCLINGV2-01 b, 2026-12-01)

Granite Docling V2 500M read three golden documents as page images and answered in DocLang, a markup that gives
each part of a page a type, a box and its text (`base/test/ocr/results/docling_v2`, the pass where the model chose
64 tokens a tile). The library turns each answer into the blocks the PDF reader gives (`StzDocLangBlocks`,
`base/file/stzDocLang.haro`), and `_doclang_predict.haro` writes them in the prediction format of `_doc_score.py`.
So the model is scored by the function that scores every other reader of this folder.

The three documents are the ones the `:ocr` golden set renders: **z09** (French timetable, golden_v36), **y11**
(Arabic insurance summary, golden_v35) and **u06** (Russian technical manual, golden_v33).

## The three readers on the same three documents

Each figure is a share between 0 and 1, as `_doc_score.py` defines it; `--` means the document has nothing of that
kind. The native reader's predictions are today's (stzlib at this commit); Docling's pipeline is the filed run.

| reader | reads | document | text | order | headings | tables | lists | page headers and footers | code |
|---|---|---|---|---|---|---|---|---|---|
| Softanza's native reader | the PDF's text layer | z09 | 1.00 | 1.00 | 0.71 | 0.81 | 1.00 | 0.83 | -- |
| | | y11 | 1.00 | 1.00 | 0.90 | 0.25 | 0.44 | 0.86 | -- |
| | | u06 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 |
| | | **mean** | **1.00** | **1.00** | **0.87** | **0.69** | **0.81** | **0.90** | **1.00** |
| Docling's pipeline | the PDF | z09 | 1.00 | 1.00 | 1.00 | 0.87 | 1.00 | 1.00 | -- |
| | | y11 | 0.00 | -- | 0.00 | 0.33 | 0.00 | 1.00 | -- |
| | | u06 | 1.00 | 1.00 | 1.00 | 0.71 | 0.38 | 1.00 | 0.50 |
| | | **mean** | **0.67** | **1.00** | **0.67** | **0.64** | **0.46** | **1.00** | **0.50** |
| Granite Docling V2 500M | the page's image, 150 dpi | z09 | 1.00 | 1.00 | 1.00 | 0.87 | 1.00 | 1.00 | -- |
| | | y11 | 0.12 | -- | 0.30 | 0.47 | 0.00 | 0.86 | -- |
| | | u06 | 0.78 | 1.00 | 0.89 | 0.82 | 0.62 | 1.00 | 0.50 |
| | | **mean** | **0.63** | **1.00** | **0.73** | **0.72** | **0.54** | **0.95** | **0.50** |

What the table says:

- **The native reader leads on text, lists and code**, since it takes the characters from the file where the model
  reads them from pixels.
- **The model leads on tables** (0.72 against 0.69), and its lead is on the two documents where the native reader's
  tables are weakest: the Arabic one (0.47 against 0.25) and the French one (0.87 against 0.81).
- **On the French document the model finds every heading** (1.00 against 0.71) and keeps every page header and
  footer out of the body (1.00 against 0.83).
- **On the Arabic document the model's text is 0.12**: it writes Arabic without the hamza, as the OCR run found.

So a model's page is a second reading of a page's structure, strongest where the native reader is least sure: a
table on a right-to-left page, a heading set in the body's weight.

## The boxes

`predictions/doclang.boxes.txt`: each block of the model is paired with the native reader's block of the same page,
kind and text (tables aside), and each edge of the two boxes is compared within two steps of DocLang's 512 grid,
which is 2.3 points across and 3.3 points down on an A4 page.

| document | pairs | left edge agrees | top | right | bottom |
|---|---|---|---|---|---|
| z09 | 16 | 16 | 16 | 2 | 16 |
| y11 | 5 | 5 | 5 | 5 | 5 |
| u06 | 27 | 26 | 27 | 26 | 26 |

The left, top and bottom edges agree on 47, 48 and 47 of the 48 pairs: a box read from a page image lands where the
file puts the text. The right edge agrees on 33. Of the 15 that differ, 14 are on z09, and there the native reader's
right edge runs past the text: one paragraph's box ends at 634.5 points on a page 595.3 points wide. That is a
finding about the native reader's text width on this document, which the model's boxes made visible.

**Corrected the next day (PDFREADER-RIGHTEDGE-01).** z09 names Helvetica without its widths, and the reader gave every
glyph half an em. It now reads Adobe's published widths for the standard fonts. With the corrected reader, z09's right
edges agree on 16 of 16 pairs, and all four edges on 47 or 48 of the 48 (`predictions/doclang.boxes.after.txt`). The
predictions and scores above are the reader before the correction; `../std14_widths_ab/README.md` measures it.

## Files

- `predictions/<id>.doclang.tsv`: the model's blocks; `<id>.native.tsv`, `<id>.docling.tsv`: the two other readers.
- `<reader>_three_documents.md` and `.json`: the scorer's output for each reader.
- `predictions/doclang.boxes.txt`: the box counts.
