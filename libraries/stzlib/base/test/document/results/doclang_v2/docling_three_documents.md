# docling on three_documents

Scored by `_doc_score.py`, the same function for every reader. Total None s.

| doc | difficulty | text | order | headings | tables | lists | furniture | code | s |
|---|---|---|---|---|---|---|---|---|---|
| u06 | Russian technical manual, 3 pages; numbered headings 1. 2.1; typed Cyrillic-letter list а) б) and decimal 1) nested; two code blocks (Consolas, Cyrillic comments); two-level header table continued across pages; small icon table; running header and "Стр. N из 3" footers | 1.00 | 1.00 | 1.00 | 0.71 | 0.38 | 1.00 | 0.50 | -- |
| y11 | very hard: Arabic insurance policy summary, 2 pages, right-to-left PyMuPDF HTML (dir=rtl), shaped Arabic, RTL grid tables (logical column order right to left), Arabic-Indic and Western numerals, numbered lists with nested hyphens, side-by-side boxes | 0.00 | -- | 0.00 | 0.33 | 0.00 | 1.00 | -- | -- |
| z09 | medium: French, two timetables side by side, drawn circle bullets and drawn dash bullets, band header, rule-only price table drawn as aligned columns | 1.00 | 1.00 | 1.00 | 0.87 | 1.00 | 1.00 | -- | -- |
| **macro** | | 0.67 | 1.00 | 0.67 | 0.64 | 0.46 | 1.00 | 0.50 | |
