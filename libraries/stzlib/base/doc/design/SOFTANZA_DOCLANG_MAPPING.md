# DocLang mapped onto the PDF reader's blocks

*RADAR-DOCLINGV2-01 (b), 2026-12-01. Read: the DocLang specification, version 0.10, repository
`doclang-project/doclang` at commit `b5b22b7c` (file `spec.md`, SHA-256 `1c9a17a6…c45f`); the reader's block record
in `engine/src/pdf.zig` (`Kind` and `Block`). The model card of Granite Docling V2 names version 0.9; the file read
is the specification as published on the day of this note.*

## What the two things are

**DocLang** is a markup for a document's content. A model that reads a page image answers in it. Each part of the
page is an *element*: a tag that names its type (`<text>`, `<heading>`, `<table>`), an optional box of four
`<location>` values, and its content. The elements come in reading order.

**A block** is what Softanza's PDF reader gives for each part of a page: a record with a kind, a level, a box in
points, a type size, three style marks and a text. `stzPdf.Blocks()` returns them as
`[ :page, :kind, :level, :box, :size, :bold, :mono, :text, :rows ]`.

This note says how each DocLang element becomes a block. With that mapping, a page read by a model and the same
page read by the reader are two lists of blocks, and they compare block by block.

## The box

A DocLang box is four values in the order x0, y0, x1, y1. Each is a whole number from 0 to 511 on a grid of 512
steps a side, counted from the page's top-left corner. A block's box is in points, y counted down from the top of
the page. So, for a page `w` points wide and `h` points high:

    x in points = value x w / 512          y in points = value x h / 512

One grid step is 1.16 points across and 1.64 points down on an A4 page (595 x 842 points). A box read from DocLang
is therefore exact to about one step on each edge. The comparison of two boxes allows for that.

A `<head>` may carry `<default_resolution width="" height=""/>`, and a `<location>` its own `resolution`; either
replaces 512 for the values it covers.

## Element by element

| DocLang element | Block kind | How the rest of the block is filled |
|---|---|---|
| `<text>` | `paragraph` | the text is the element's raw text |
| `<heading level="n">` | `heading` | `level` is n (1 when the attribute is absent) |
| `<list>` with items opened by `<ldiv/>` | one `list_item` a item | the `<marker>` (a bullet, "1.", a checkbox) opens the text, as the reader keeps it; `level` is the depth of the list the item sits in, 1 for the outer list |
| `<table>` | `table` | `rows` is the grid of cells, see below; `text` is the cells joined, as the reader joins them |
| `<caption>` inside a table or a picture | `caption` | a block of its own, placed before or after its table by its box |
| `<code>` | `code` | `mono` is true |
| `<page_header>` | `page_header` | |
| `<page_footer>` | `page_footer` | |
| `<footnote>` | `paragraph` | the reader has no footnote kind |
| `<formula>` | `paragraph` | the text is the formula's LaTeX source |
| `<field_region>`, `<field_item>`, `<key>`, `<value>` | one `paragraph` a field item | the text is the key, a blank, the values |
| `<picture>` | no block | its caption gives a `caption` block |
| `<page_break/>` | no block | the page number of the blocks that follow goes up by one |

**Text direction.** `<rtl>` wraps right-to-left text. A block's text is in logical order (the order of reading),
which is also how DocLang writes it, so the wrapper is dropped and the text is kept as it is.

**Style.** A block is bold when the whole of its text sits inside `<bold>`. The other marks (`<italic>`,
`<underline>`, `<strikethrough>`, `<superscript>`, `<subscript>`, `<handwriting>`) are dropped and their text kept.

**Layer.** `<layer value="furniture"/>` marks repeated page material; it adds nothing to a `page_header` or a
`page_footer`. An element on the `background` layer (a watermark) gives no block.

**Reserved characters.** DocLang is XML. A text that holds a character XML reserves is written with an entity
(`&amp;`, `&lt;`) or inside a CDATA section; the entity gives its character and the section its text unchanged.

## A table's cells

Inside `<table>` each cell opens with one tag, and `<nl/>` ends a row. Every row has the same number of cell tags.

| Cell tag | Meaning | In `rows` |
|---|---|---|
| `<fcel/>` | a cell with content | the cell's text |
| `<ecel/>` | an empty cell | an empty text |
| `<ched/>` | a column header | the cell's text |
| `<rhed/>` | a row header | the cell's text |
| `<corn/>` | the corner where the two headers meet | the cell's text |
| `<srow/>` | a row that titles a section of the table | the cell's text |
| `<lcel/>` | the cell to the left goes on over this place | an empty text |
| `<ucel/>` | the cell above goes on over this place | an empty text |
| `<xcel/>` | a cell goes on both across and down over this place | an empty text |

`rows` is a rectangular grid of texts, and so is DocLang's table. A merged cell keeps its text at its first place.

## What each side holds that the other does not

**A block holds, and DocLang does not give:**

- the type size (`size`), which the mapping leaves at 0;
- the number of lines (`lines`);
- a heading cut from the start of a paragraph (`runin`);
- `mono` outside a `<code>` element.

**DocLang gives, and a block does not hold:**

- the kinds footnote, formula, picture and form field;
- which cells of a table are headers, and which places a merged cell covers;
- whether a list is ordered;
- a code element's language (`<label value="Python"/>`);
- a picture's type, its description and the text printed inside it;
- style inside a block (one bold word in a paragraph), underline, strike-through, raised and lowered text,
  handwriting;
- a part that goes on over a page or a column (`<thread thread_id="n"/>`).

Two of these matter for a comparison today: header cells, because the reader's own tables do not mark them
either, so the two sides agree by saying nothing; and footnotes and formulas, which the mapping turns into
paragraphs so that no text is lost.

## What a model's page holds in practice

Granite Docling V2 500M read the seven pages of the `:ocr` golden set on 2026-12-01
(`base/test/ocr/results/docling_v2`). Its answers hold these elements, all of which the tables above map: 29
`<text>`, 27 `<heading>`, 10 `<table>` (196 `<fcel/>`, 33 `<ched/>`, 6 `<ucel/>`, 2 `<lcel/>`, 1 `<ecel/>`), 5
`<list>` with 19 `<ldiv/>` and 16 `<marker>`, 2 `<code>`, 1 `<picture>`, 1 `<caption>`, 9 `<page_header>`, 9
`<page_footer>`. Each paragraph, heading, table, list item, code element, picture, caption, page header and page footer carries its four `<location>` values: 107 boxes in all. Arabic
text comes inside `<rtl>` (21 times). No footnote, formula or form field occurs on these pages.

## The mapping in the library, and what it measured

`StzDocLangBlocks(text, page, width, height)` in `base/file/stzDocLang.haro` is this mapping: it returns the records
`stzPdf.Blocks()` returns. Its guard is `base/test/document/doclang_blocks_narrated.haro`, one hand-written page
holding every element above.

With it, the model's seven pages were scored by the function that scores every reader of the golden documents
(`base/test/document/_doc_score.py`), beside the native reader and Docling's pipeline. On the three documents the
native reader leads on text, lists and code; the model leads on tables (0.72 against 0.69) and, on the French
document, on headings (1.00 against 0.71). The boxes of the two readers were compared edge by edge on the 48 blocks
they both hold with the same page, kind and text: the left, top and bottom edges agree within two grid steps on 47,
48 and 47 of them. Figures and method: `base/test/document/results/doclang_v2/README.md`.
