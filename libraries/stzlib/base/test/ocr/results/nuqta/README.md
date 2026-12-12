# nuqta -- Nuqta OCR 0.8B on the OCR golden pages (RADAR-NUQTA-01, 2026-12-10)

Nuqta is an Arabic document reader that keeps the short vowel marks (tashkeel): arXiv 2612.03484, by Salah
AlHaismawi, Mohamed Saleh Tulib and Ahmed ElSayed Mohamed Ibrahim. This folder holds one run of its 0.8B size on the
seven pages of the `:ocr` golden set, version v2, with the same rule as `../docling_v2/` and `../ocria1/`.

## What was run

- **The model**: the author's own llama.cpp files, `SalahALHaismawi/Nuqta-Arabic-OCR-0.8B-GGUF` at revision
  `65f1372ac46f891145b453606af0659fd87e5913`, Apache-2.0 (its card and its LICENSE file, read before the download):
  `nuqta-ocr-0.8b-Q4_K_M.gguf`, 559,595,520 bytes, SHA-256
  `e68f6da1531330fa499e30f4b8d240936299ee6e1e2865dd01aa8ec482960f07`, and the image part
  `nuqta-ocr-0.8b-mmproj-f16.gguf`, 204,986,688 bytes, SHA-256
  `ca24aaf3a572147676411ba661f754eeadb66aa1daf8d133dc001e556370ed41`. Both equal the repository's own checksums.
  765 MB in all, over the 500 MB band: the Principal approved the download on 2026-12-10.
- **The runner**: llama.cpp b12283's multimodal command line, built from source on this machine
  (`../../../clusterbench/_rig/llamacpp/`), eight threads, through `../../_rig/_nuqta_pages.py`, with the settings the
  model's card gives: each page enlarged to 2.4 megapixels (from 2.17), `--image-max-tokens 4096`, a context of 8192,
  greedy decoding, the card's own prompt ("Transcribe the Arabic text in this image exactly as written. Include only
  the diacritics (tashkeel) that are visible in the image."), no system prompt. The files read as published.

## The score

The faculty's own rule (`../../_rig/score_reference_text.haro`, on haro.exe v0.84): a golden sentence counts when the
text read from its document's pages contains it. "Without the marks" sets aside the hamza carried by alef, waw and
ya, the alef with madda, the final alef maqsura and the short-vowel marks, on both sides.

| reader | French (9) | Arabic (8) | Arabic, marks set aside | Russian (9) | seconds a page |
|---|---|---|---|---|---|
| the platform's reader (the floor) | 9 | 5 | | 0 | 0.5 to 0.8 |
| the engine's model (PP-OCR) | 9 | 0 | | 8 | about 7 |
| Granite Docling V2 500M | 9 | 1 | 5 | 7 | 47 |
| OCRia-1, 8 bits | 9 | 6 | 8 | 9 | 263 |
| **Nuqta 0.8B, 4 bits** | **8** | **8** | **8** | **0** | **49 (39 to 61)** |

**Arabic.** Every sentence is found exactly, the marks included: the first reader measured here to do so. On the two
Arabic pages it takes 42 and 45 seconds.

**French.** One sentence is missed by a misread word: "relève" for "relie".

**Russian.** It is an Arabic model and reads Russian with Arabic and Latin letters mixed into the Cyrillic ("сбора"
written with an Arabic س, "في таблице", "telemeterии"), so no sentence is found.

**What it means for the faculty.** For an Arabic page, Nuqta reads every golden sentence as written, at a fifth of
OCRia-1's time and about an eighth of its size, under a licence that lets Softanza ship it. Its place, if the court upholds it
on more pages, is the Arabic reader of the `:ocr` faculty, chosen by the page's script. Seven pages are a small set:
two of them Arabic.

## Files

- `<page>.md`: the model's answer, untouched.
- `<page>.txt`: its text, one element a line, written by `../../_rig/_nuqta_pages.py`.
- `times.tsv`: page, seconds, answer characters, exit status.
- `score.txt`: each golden sentence with its verdict, then the count per language.

The weights stay in their own folder outside the tree until the court's run on more Arabic pages is decided.
