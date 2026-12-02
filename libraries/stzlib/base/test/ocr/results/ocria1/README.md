# ocria1 -- OCRia-1 on the OCR golden pages, as an evaluation reference (RADAR-OCRREFERENCE-01, 2026-12-02)

OCRia-1 is LlamaIndex's model that reads a picture of a page and writes it as Markdown, its tables as HTML tables.
It was made from Qwen3.5 4B. This folder holds one run of it on the seven pages of the `:ocr` golden set, version
v2, the same pages and the same rule as `../docling_v2/`: two French pages (z09), two Arabic pages (y11) and three
Russian pages (u06), each a 150-dpi grey image from `_data`.

It is a point of comparison only. Its licence names "evaluating or benchmarking the Model, by any person or
organization, including publishing the results" among the uses anyone may make, and it forbids building a
document reader that competes with LlamaIndex's own. Nothing Softanza ships calls it.

## What was run

- **The model**: the files of its published Ollama package `llamaindex/ocria-1`, read from the registry by their
  digests: `OCRia-1-Q8_0.gguf` (numbers at 8 bits), 5,157,830,528 bytes, SHA-256
  `559d048ff7051ee6c9a6358e55637e0a1d882a0ded1b86e805665e4e3dfa0420`, and the image projector
  `mmproj-OCRia-1-f16.gguf`, 672,423,040 bytes, SHA-256
  `14ce448b6433c9261a749899c511ebe30b3945cbd8f6a5da27113a66bc0b1205`. The package's system prompt (its rules for
  Markdown, tables, page headers and footers) and its temperature, 0, were used as published. Its licence file was
  read before the weights were downloaded. Ollama itself was not installed.
- **The runner**: llama.cpp b12283's multimodal command line, built from source with Zig on this machine
  (`../../../clusterbench/_rig/llamacpp/`), eight threads, through `../../_rig/_ocria_pages.py`. The package says the
  model's thinking mode must be off; the command line has no switch for it, so the runner gives the chat template
  with the ending the model's own template writes when thinking is off.
- **One conversion.** In each of its 24 linear-attention layers, the package stores two pairs of weights fused,
  `attn_qkv_gate` and `ssm_beta_alpha`. llama.cpp b12283 accepts that fused form for another architecture only, and
  needs the two parts of each pair for Qwen3.5. `../../_rig/_gguf_split_fused.py` wrote a copy with each pair split.
  A weight's output rows are whole rows of its 8-bit blocks, so the split moves bytes and changes no value. The
  answers read cleanly on every page, which a wrong split would not allow.

## The score

The rule is the faculty's own: a golden sentence counts when the text read from its document's pages contains it
(`../../_rig/score_reference_text.haro`, on haro.exe v0.79). The first rows are the readers filed in
`base/ocr/ocr.zmdl.txt` and the Granite Docling V2 run of the day before.

| reader | French (9 sentences) | Arabic (8) | Russian (9) | seconds a page |
|---|---|---|---|---|
| the platform's reader (the floor) | 9 | 5 | 0 | 0.5 to 0.8 |
| the engine's model (PP-OCR) | 9 | 0 | 8 | about 7 |
| Granite Docling V2 500M, 64 tokens a tile | 9 | 1 (5 without the marks) | 7 | 46.9 |
| **OCRia-1, 8 bits** | **9** | **6 (8 without the marks)** | **9** | **263 on average (237 to 301)** |

**Arabic.** Every sentence is there. Two differ from the golden text by a mark: تغطي is written for تغطى (a ya where
the page has an alef maqsura), and the short vowels of المؤمَّن and يُردّ come back as المؤمّن and يُرَدّ. No
word is misread.

**Russian and French.** Every sentence is found, including the two Russian sentences Granite Docling V2 missed by
one character (ТМ-200, `config.ini`).

**Time.** 237 to 301 seconds a page on this processor, about 5.6 times Granite Docling V2's time, for an answer of
1,249 to 2,134 characters a page.

## What the Markdown holds

Over the seven pages: 28 headings, 10 HTML tables (6 cells merged downward and 2 across, in the Russian table of
parameters), and the page header and footer of each page marked as such. The French timetables come back as tables
with their stops and times in their columns.

## Files

- `<page>.md`: the model's answer, untouched.
- `<page>.txt`: its text, one element a line (each table cell its own line), written by `../../_rig/_ocria_pages.py`.
- `times.tsv`: page, seconds, answer characters, exit status.
- `score.txt`: each golden sentence with its verdict, then the count per language.

The weights were deleted after this run.
