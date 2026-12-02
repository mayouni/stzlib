# mono_header_ab -- two strings of a fixed-width face placed apart are two cells (PDFREADER-MONOHEADER-01, 2026-12-02)

## What changed in the reader

A fixed-width face (Courier, and the like) never kerns: its glyphs abut exactly. A visible gap between two of its
glyphs is where the producer placed a second string. In golden_v35/y22, a cargo list drawn by ReportLab in Courier,
the header words "Line" and "Container" stand 2.4 points apart at 9 points, which is 0.27 em. The reader cut a line
into cells only at half an em, a limit made for proportional faces, whose kerning leaves small gaps inside a phrase.
It read "LineContainer", one cell over two columns.

`engine/src/pdf.zig`, `fragments()`:

1. **The cut.** Between two glyphs of a fixed-width face, on a page that writes its spaces, a gap wider than a fifth
   of an em cuts the line into two cells.
2. **The space.** Inside one piece of fixed-width text, a gap narrower than a column but wider than a fifth of an em
   is one space (a gap of whole columns is still that many spaces).
3. **Not for Japanese or Chinese.** A fixed-width face that sets them, such as MS Gothic, does not set them on a
   character grid. Neither rule applies when either glyph is of a script without spaces. A first build without this
   cut the page header of golden_v36/z18 in two at the space before "1-2".

## How it was measured

The same 806 documents of the 36 golden sets, one process each arm, on haro.exe v0.79:

- **before**: the file module built from stzlib 2abece05a (the standard fonts' widths);
- **after**: the file module built from this commit, the rest of the engine the same.

Each document is scored by `_doc_score.py`.

## The result

Two documents read differently, and both read better:

| document | score | before | after | what changed |
|---|---|---|---|---|
| golden_v35/y22 (Courier) | tables | 0.871 | 0.881 | the header row reads "Line", "Container", in its two columns, on both pages |
| golden_v5/h04 (a receipt in a fixed-width face) | tables | 0.400 | 0.467 | "Qtd." and "Valor €" are two header cells; each quantity and price are two cells |

Means over the 806 documents: tables 0.8579 to 0.8580; text, order, headings, lists, page furniture and code
unchanged. No other document's prediction changed by a byte.

## Guards

- `../../pdf_standard_widths_narrated.haro`: 15 of 15 after (scenes 5 and 6 are new); the module before fails the
  two y22 assertions on the header.
- `../../pdf_reader_narrated.ring` 285 of 285, `../../../ocr/ocr_scan_narrated.ring` 96 of 96,
  `../../../ocr/ocr_narrated.ring` 59 of 59, after.
