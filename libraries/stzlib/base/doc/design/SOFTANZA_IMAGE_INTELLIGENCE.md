# SOFTANZA IMAGE INTELLIGENCE — plan of record

*2026-11-01, stzlib-intelligence. Directed by the author the same day: "after OCR, the same ease
and power in Softanza Intelligence regarding image processing", built on what the graphics engine
already offers, with the classical and the neural capabilities, wise native/vendored choices, and a
selection of small models.*

**Status 2026-11-03: IM0 to IM8 are done. The record of what was achieved, measured and left open is
`SOFTANZA_IMAGE_INTELLIGENCE_ACHIEVED.md`; this plan keeps every number in full.**

This plan **does not replace** `base/graphics/SOFTANZA_VISION_PLAN.md`. That plan is the graphics
plane's doctrine and it governs here: **an analysis returns a GRID, never a picture**; the grid is
named **`stzImageGrid`**; deterministic generation stays the default and neural generation is
quarantined. Its phase **V2 (IMAGE → DATA)** was assigned to the graphics plane and never started;
this plan builds V2 and adds the neural tier the vision plan did not cover (it stopped at OCR and
generation). Where the two disagree, the vision plan is right and this file is the bug.

---

## 0. What exists, measured 2026-11-01 (the inventory, so nothing is built twice)

| | state |
|---|---|
| decode | `stb_image` v2.30 vendored (PNG/JPEG/BMP/GIF/TGA/PSD from memory), linked into stz_neural, stz_gpu, stz_gui |
| encode | ONE PNG encoder (adaptive filters, palette when <= 256 colours) — moved to `engine/src/png_encode.zig` by this plan so a DLL without a GPU can write PNG; private 24-bit BMP writers in OCR and PDF. **No JPEG encoder** |
| pixel types | **three unrelated structs**: `ocr_pipeline.Image` (RGB8), `gpu_render.DecodedImage` (RGBA8), `pdf.ImageOut` |
| classical ops | **all private to the OCR pipeline** (stz_neural): bilinear resize (OpenCV geometry), crop, rot90/180, a 256-bin histogram, 8-connected components, chamfer distance transform, projection-profile skew + bilinear deskew, separable Gaussian unsharp, colour-blob labelling. Gray is rebuilt inline four times. **No** Otsu/Sauvola, general convolution, morphology, edges, 2D FFT, warp |
| graphics | `stzCanvas.AddImage` (V0, done), `ToPixels`, PNG via the wgpu device; **no CPU rasterizer**; `color.zig` has sRGB/linear/Oklab/WCAG/APCA |
| neural runtime | vendored ggml (CPU, x86, + llamafile tinyBLAS in stz_neural); **the house's own graph interpreter** `ocr_graph.zig` runs ONNX graphs converted to GGUF+PROGRAM by `engine/tools/onnx_to_gguf.py` (30 ops: conv, dw-conv, convT, pool, upsample, attention heads, matmul, softmax, GELU, h-swish) — parity with onnxruntime proven on three PP-OCR graphs |
| decoders | own `neural_gen.zig` (llama, qwen2, qwen3, granite) — **takes token ids only, one model slot** |
| absent | llama.cpp / mtmd / clip.cpp, ONNX Runtime, OpenCV, Tesseract, any vision encoder, `stzImage`, `stzImageGrid`, `stz_vision.dll` |

The decisive fact is the graph interpreter: **the estate can already run a converted vision network
natively.** Everything below leans on it.

---

## 1. The native / vendored decisions

### 1.1 Classical image processing: NATIVE Zig, not OpenCV

Decided against vendoring OpenCV (or any OpenCV-class C++ library), for four reasons that are facts
of this estate, not preferences:

1. **The build.** OpenCV is CMake-generated C++ with static initialisers. The estate builds without
   CMake, and stz_neural's own rule is "no C++ static init" (the ggml DLL was patched to honour it).
2. **The weight.** core + imgproc alone is ~1M lines and tens of MB per DLL, for a subset we need
   perhaps 3% of.
3. **Half of it is already written here, in OpenCV's own geometry** (bilinear half-pixel centres,
   replicate borders) — privately, in the OCR pipeline. The work is to **lift it into one shared
   core**, not to replace it.
4. **The engine is the product.** Classical image ops are loops over bytes — exactly what Zig with
   `@Vector` does as well as OpenCV's C++ does, without the seam.

**OpenCV stays the ORACLE, never a dependency**: `opencv-python` in a measurement venv (as Docling is
for documents and onnxruntime is for graph parity) answers "what would OpenCV say?" and every ported
op is checked against it to a stated tolerance. **Kill line, per op:** an op whose native port costs
more than two focused sessions is vendored as a single-file C library if one exists (stb_image_resize2,
public domain, is the named runner-up for resampling) — never as OpenCV.

**Where it lives:** a new portable DLL **`stz_image`** (no GPU, no OS, no ggml), sources
`engine/src/image*.zig`. stz_neural (OCR) imports the same Zig sources so OCR and the image plane run
one implementation: duplicated logic diverges (measured in this repository more than once). The vision
plan's `stz_vision.dll` was named for the per-OS OCR bridge; OCR landed in stz_neural instead, and the
portable core takes the name of what it holds.

### 1.2 Codecs

| | decision |
|---|---|
| decode PNG/JPEG/BMP/GIF/TGA | **stb_image** (vendored, public domain) — kept |
| encode PNG | **native** (`png_encode.zig`, one encoder) |
| encode JPEG | **stb_image_write** (single header, public domain) — the only new vendoring of the classical tier, IM1 |
| WebP, TIFF | **deferred, named**: libwebp (BSD) when a caller brings a WebP; a native baseline TIFF reader when a scanner brings one (CCITT G4 is the hard part and is shared with the PDF reader's unsupported filters) |

### 1.3 Neural vision: ggml + the house's graph interpreter, not ONNX Runtime, not llama.cpp

- **CNN / ViT models** (classify, detect, segment, depth, embed) are converted ONNX → GGUF+PROGRAM
  and run by the graph interpreter, generalised from `ocr_graph.zig` into a vision graph runtime
  (adding what ViTs need: layer norm, patch embedding, position-embedding interpolation). ONNX files
  are a **conversion source**, never a runtime. `onnxruntime` is the PARITY ORACLE only.
- **VLMs** run on the house's own decoder (`neural_gen.zig`, which already speaks llama — SmolLM2 is
  llama) plus a SigLIP tower in the graph runtime, a pixel-shuffle connector, and the two seams the
  decoder lacks: **an entry that accepts embeddings** and **more than one model slot**. llama.cpp's
  MIT `mtmd/models/*.cpp` are read as reference for the graphs, not vendored.
- **GPU**: CPU floor first; wgpu compute kernels (already used for matmul/softmax) for the heavy ops
  later, measured as two paths that must agree.

### 1.4 Governance — every model call leaves a record

Every vision model call goes through ONE door that writes a chained seclog record before the answer
returns (this is the image plane's answer to COMPASS-KERN-05), and face *identification* is **refused
by default**: detection of faces is a capability, recognising who a person is is a governed act behind
a declared risk and a grant, never a default.

---

## 2. The model kit — small, permissive, practical

Selection rules: **Apache-2.0 / MIT / BSD only**; small enough for a laptop CPU; every model is a
FACULTY implementation that earns its place by **strictly beating a measured floor on an independent
golden set** (the model-flow law); the author said yes on 2026-11-01 and the kit is DOWNLOADED (19 files, sha256 in `models/MODELS.md`), held outside the tree until IM3 converts it.

| faculty | model | licence | size (approx.) | floor it must beat |
|---|---|---|---|---|
| `:classify` (1000 classes) | MobileNetV3-Large (timm `ra_in1k`) | Apache-2.0 | 5.5M params, ~22 MB | colour-histogram + kNN |
| `:embed-image`, `:zero-shot`, image search | **SigLIP2-base/16-224** | Apache-2.0 | vision tower ~93M; with text tower ~375M | histogram + edge-orientation descriptor |
| `:detect` (objects, 80 COCO classes) | YOLOX-Nano / -Tiny | Apache-2.0 | 0.9M / 5.1M | none exists — refused until a model measures |
| `:faces` (boxes + 5 landmarks) | YuNet (OpenCV model zoo) | MIT | ~0.1M params, ~0.3 MB | Windows.Media.FaceAnalysis (platform) |
| `:segment` (promptable: point/box → mask) | MobileSAM | Apache-2.0 | 9.7M, ~40 MB | colour flood-fill from the point |
| `:depth` (relative) | Depth-Anything-V2-**Small** (Base/Large are CC-BY-NC: excluded) | Apache-2.0 | 24.8M, ~50 MB F16 | none — refused until measured |
| `:cut-out` (background removal) | U²-Net-p | Apache-2.0 | 1.1M, ~4.7 MB | border-colour flood + morphology |
| `:describe`, visual questions | **SmolVLM-256M-Instruct** | Apache-2.0 | 175 MB + 104 MB mmproj | none — refused until measured |
| `:doc-vlm` (page → structure) | Granite-Docling-258M | Apache-2.0 | ~0.5 GB | the native PDF/OCR reader (it is the floor) |

**Why SigLIP2 carries the middle of the table:** SmolVLM's vision tower IS a SigLIP-base/16 — one
tower, built once in the graph runtime, serves embeddings, zero-shot labels, image search AND the VLM.

**Excluded, with reasons:** Ultralytics YOLO (AGPL-3.0); Depth-Anything Base/Large, MODNet, RMBG-1.4
(non-commercial); Qwen2.5-VL-3B (research licence); Moondream 3 (BSL). **Deferred:** Florence-2 (MIT,
but an encoder-decoder the house decoder does not run), D-FINE/RF-DETR (deformable attention),
Real-ESRGAN (16M for upscaling — Lanczos is the floor first).

---

## 3. The Ring surface — the same ease as OCR

```ring
oImg = StzImageQ("market.jpg")                    # decode once, an engine handle
? oImg.Size()                                     #--> [ 1600, 1200 ]
oImg { ApplyGrayScale() ApplyThreshold(:otsu) SaveAs("ink.png") }   # CHANGES oImg
? oImg.Components()                               # data: one row per region (box, area, centroid)

? oImg.Detect(:objects)                           # [ [ "person", 0.91, [x, y, w, h] ], ... ]
? oImg.ClassifyAs([ "a receipt", "a photo of food", "a diagram" ])   # zero-shot
? oImg.Describe()                                 # SmolVLM, with the engine named in Why()
oProduct = oImg.CutOut()                          # data: a new image, oImg untouched
oProduct.SaveAs("product.png")
oDepth = oImg.Depth()                             # a stzImageGrid: one number per pixel
```

- `stzImage` holds pixels (an engine handle, gen-keyed, freed once), and its names follow the house
  forms: `ApplyBlur()` CHANGES the image, `ApplyBlurQ()` changes it and returns it to chain, and
  `Blurred()` returns DATA -- a new image -- without altering the object. A pipeline is written
  with the Apply forms (`oImg { ApplyGrayScale() ApplyThreshold(:otsu) }`, or
  `oImg.ApplyGrayScaleQ().ApplyThresholdQ(:otsu)`), never as a chain of `...ed()` calls, each of
  which would be a new image left unreleased (corrected by the author, 2026-11-01).
- `stzImageGrid` holds what an analysis returns (rows × columns of numbers with what a row and a
  column MEAN), and is lossless back to an image when the grid IS the pixels (vision plan §3).
- Every neural answer carries `Why()`: which model, which floor it beat, on which golden.

---

## 4. The rungs

| rung | content | done means |
|---|---|---|
| **IM0** ✓ | shipped 2026-11-01 (e10c34f24) | image_core_narrated 46/46 under rnxc |
| **IM1** ✓ | analysis (engine/src/image_ops.zig): morphology (7 operations x rect/cross/ellipse), median, histogram equalisation, Sobel/Scharr, Canny (L1 and L2), adaptive mean and Sauvola thresholds, integral images, template matching (TM_CCOEFF_NORMED), connected components with statistics, 2D FFT (fft.zig, exact for every size), image comparison; JPEG out (stb_image_write v1.16, own translation unit without the UB sanitizer) | image_ops_narrated 28/28 under rnxc against `_oracle/` (OpenCV 5.0.0): every image result PIXEL-EXACT, Sobel/Scharr/integral value-exact, correlation within 1e-4, FFT within 1e-6 of the peak, JPEG q90 36.4 dB |
| **IM1b** ✓ | `engine/src/image_core.zig`, imported by stz_neural (OCR) and stz_image: ONE gray -- OpenCV 5's RGB2GRAY bit for bit, `(9798 R + 19235 G + 3735 B + 16384) >> 15`, derived over all 16,777,216 colours (the engine had three grays before, differing from OpenCV on up to 43,864 colours) --, the OCR pipeline's own bilinear resize, replicate crop, quarter turns, components, BMP; `ToImageScaled` | OCR guards unchanged under rnxc (59 / 43 / 38 / 96, pdf_reader 285); image_core 47, image_ops 29 incl. 3,072 random colours pixel-exact |
| **IM2** ✓ | `engine/src/image_geom.zig`: warps (affine, perspective) as OpenCV 5 computes them -- continuous positions, float bilinear, MEASURED (the pre-4.11 1/32-pixel fixed point differed on 874 of 6,912 pixels) --; matrices from points and angles; free-angle rotation; outer contours by OpenCV's border following; Douglas-Peucker, convex hull, minimum-area rectangle; `ForegroundMask` (background = border-connected, border-coloured, tolerance MEASURED as 3 robust sigmas of the border); `PageCorners`, `FlattenedPage(XT)` | image_geom_narrated 29/29: warps pixel-exact, contours point-for-point in OpenCV's order, a photographed page's corners within 1 px, flattened to 3.5 levels of the true page, and read by OCR. Limit stated: one photograph does not give a page's true proportions -- a known size is given with `FlattenedPageXT` |
| **IM3** ✓ | the vision graph runtime: `onnx_to_gguf.py` gains conv bias, Flatten, Gemm, padded max pool, `step2` (YOLOX's Focus), YuNet's 12 heads fused, labels and input size in the file; `ocr_graph.zig` runs them; `engine/src/vision.zig` prepares (image_core), runs and decodes MobileNetV3 / YuNet / YOLOX (+ `ObjectsTiled`: whole + four overlapping tiles); `stzImage.Classify / Faces / Objects / ObjectsTiled`, `ApplyBox / ApplyDot / ApplyFindings`; ONE governed door (`stzVision.ring`) records every call as `model.call` in the security ledger, opening it when none is open | image_vision_narrated 21/21: the engine equals onnxruntime on all four models (cosine 1.00, max diff < 0.001); golden retriever 0.77; 7 of 7 crew faces with landmarks; tiles 9 objects against 2; the detector's "sheep" for the dog MEASURED and kept (onnxruntime agrees: the model, not the engine); 8 calls, 8 ledger records, chain intact |
| **IM4** ✓ | three faculties in the model-flow registry (`StzVisionDeclare`): `:faces` (floor: the platform's Windows.Media.FaceAnalysis; model YuNet), `:objects` (floor: "nothing found"; models YOLOX-nano, -tiny), `:image-label` (floor: a fixed "chair", the vocabulary category in the most COCO val2017 images OUTSIDE the golden set; model MobileNetV3 mapped ImageNet -> COCO); golden sets from COCO val2017's OWN annotations (`_rig/coco_golden.py` -> `_golden/coco_v1.ring`, fixed rules, picked before any model ran); checkers `faces-anchors`, `boxes-f1`; measurements filed in `base/image/vision.zmdl.txt` | image_faculties_narrated 14/14. Measured: objects -- nothing 0, nano 0.85, **tiny 0.88 (chosen)**; image-label -- chair 0, **MobileNetV3 0.62 (chosen)**; faces -- at OpenCV's default threshold 0.9 YuNet scored 0.50 and the platform floor (0.80) kept the faculty; YuNet's threshold was then CHOSEN ON A DEV SET (`_rig/coco_dev.py`: the next 30 COCO images, no overlap): 0.9 -> 20/30, 0.5 -> 27/30, platform 25/30; re-measured on the untouched golden, **YuNet 0.87 beats the platform 0.80 and now answers** |
| **IM5** ✓ | SigLIP2 base patch16-224, both towers: `onnx_to_gguf.py` gains Tanh, shape-domain Gather/Tile, the packed k/v split, an embedding lookup, constant folding over a STATIC input (`--seq=64`), and `--tokenizer` (Gemma's 256,000 tokens and 580,604 merges stored in the GGUF); `ocr_graph.zig` gains `embed`, `tanh`, slices from the end and an id input (`runIds`); `engine/src/bpe.zig` is the byte-fallback BPE; `vision.zig` resizes as PIL does (its fixed-point antialiased bilinear) and returns unit vectors; `stzImage.Embedding / ClassifyAs(XT) / SimilarityTo / ToJpegDataURI`, `stzImageIndex` (`Search`, `SearchLike`) storing and ranking through `stzSemanticIndex`; a second `:image-label` model, `siglip2`, answering in the category NAMES (no mapping table) | image_search_narrated 21/21 under rnxc: tokens = HF's for 10 of 10 texts (French, Arabic, emoji, edge spaces, empty); text tower worst cosine 0.9999999, image tower 1.0000000 (max diff 3.3e-6), end to end from the JPEG >= 0.9998; ClassifyAs right in 8 of 8 sets incl. French, Arabic, Japanese labels; search over 118 COCO images judged by COCO's annotations, 25 queries fixed by rule (`_rig/coco_search.py`): **P@1 0.88, P@3 0.76, random 0.088**. image_faculties_narrated 16/16: `:image-label` **siglip2 0.82 (chosen) > MobileNetV3 0.62**. Cost: 160 ms a picture, 50 ms a text, 22 s to index 118 pictures |
| **IM6** ✓ | dense, U²-Net-p and Depth-Anything-V2-Small: the converter gains dilated convolution, ceil-mode max pool (only over a provably non-negative input), bilinear Resize to another tensor's size or to fixed sizes with corners aligned, ConvTranspose with a bias, and `--static` -- the input's dims fixed, ONNX shape inference with data propagation, every Shape of a known tensor folded, a constant Resize computed (DINOv2's position embeddings), unit-step slices; the PIL resampler gains Lanczos and bicubic. `stzImage.SalientMask` (a one-channel mask, as `ForegroundMask`), `BackgroundRemoved / ApplyBackgroundRemoval / ApplyMask`, `DepthMap` (a `stzImageGrid`: relative inverse depth, larger nearer); faculty `:foreground` (floor: the classical `ForegroundMask`; model U²-Net-p), golden `masks_v1` = 30 COCO polygons by a fixed rule (`_rig/coco_masks.py`), checker `mask-iou` (IoU >= 0.5 at level 128). **MobileSAM** (3 of 3): the converter gains several inputs, `--static-inputs` (every tensor's shape LEARNED by running the graph once in onnxruntime: TinyViT's computed pads stop ONNX shape inference), constants folded through onnxruntime when no fold knows the op, `--outputs` (pruned to what the named tensors need, packed end to end), `--zero-inputs`, `--int-inputs` (point labels: Equal as 1 - min(1, |x - k|)), LayerNormalization, Pad, Split, Sin/Cos, Expand, the channel mean of LayerNorm2d, and TinyViT's six-axis window partition as ONE four-axis swap (`win`); `vision.zig` encodes a picture once (kept per pixels, 8 at a time) and decodes each point or box, choosing the mask as the export does and resizing as SAM's postprocess. `stzImage.MaskAt / MaskAtXT / MaskInBox(XT) / CutOutAt / ApplyCutOutAt`; faculty `:object-at` ([ image, x, y ] -> mask; floor: the region of the classical foreground holding the point, `StzEngineImageComponentAt`), golden `points_v1` = the 30 COCO objects of masks_v1, each prompted by the pixel deepest inside COCO's mask (`_rig/coco_points.py`). And DEPTH JUDGED: faculty `:depth` (floor: "lower is nearer"), golden `depth_v1` = every 10th picture of DIODE's validation split, 78 laser scans (`_rig/diode_depth.py`), checker `depth-absrel` (a scale and a shift fitted, the MiDaS protocol, AbsRel <= 0.20; `StzEngineImageDepthScore`). FOUND ON THE WAY: the GPU router (`neural_gpu.zig`) cached a mul_mat's first operand on the GPU BY ADDRESS as if it were a weight -- through `ggml_conv_2d` it is the im2col of the activation, at the same address run after run, so a picture was encoded with the PREVIOUS picture's columns; fixed (only a leaf the graph does not compute is a weight). Only MobileSAM's neck crossed the router's threshold; OCR, U²-Net-p, Depth-Anything and SigLIP2 never reach it (counter 0), their measurements stand | image_dense_narrated 16/16 under rnxc: U²-Net-p = onnxruntime (cosine 1.000000, max diff 3.9e-5), its masks = rembg's end to end (IoU >= 0.988); DA-V2 = onnxruntime (max diff 4.5e-4), its maps = HF's end to end (0.08 of 255); the salient dog is NEARER than its background by the depth model (3.9 against 1.7); **:foreground u2netp 0.70 > classical 0.10 (chosen)**. Cost: 0.7 s a mask, 1.0 s a depth map. image_promptable_narrated 25/25 under rnxc: the MobileSAM encoder = onnxruntime (cosine 1.000000, max diff 2e-6), masks = the export's end to end for a point and a box on three photos (IoU >= 0.998, IoU estimates within 0.001); **:object-at mobilesam 0.633 > classical 0.133 (chosen)**; **:depth depth-anything-v2-small 0.615 > lower-is-nearer 0.308 (chosen)**, mean AbsRel 0.186 against 0.296. Two runs of 12 objects agree exactly after the router fix (before it: 0.467 and 0.500 on the same 30). Cost: 1.2 s to encode a picture, 0.07 s a point |
| **IM7** (2 of 2 ✓ 2026-11-03: v1 a TIE, v2 CHOSEN) | 2026-11-03: SmolVLM's SigLIP tower and idefics3 connector as a ggml graph of their own (engine/src/vlm.zig, read from the mmproj GGUF), the house decoder given an embedding entry (neural_gen.startWithRows). Parity with Hugging Face's own SmolVLM code loaded with the same weights: tower cosine >= 0.99984, the prompt's 79 tokens equal to an independent tokenizer's, the top-5 next tokens identical, 38 to 40 of 40 tokens agreeing under teacher forcing. `Describe()`, `DescribeXT()`, `Ask()`; about 1.2 s for the picture and 1.4 s for 96 tokens. :describe on 99 COCO pictures (does it name the main object COCO annotated): SmolVLM 0.828 against a fixed sentence 0.444, so SmolVLM answers; 35 of 99 also name a COCO category COCO did not annotate there. Granite-Docling (`:doc-vlm`) is 2 of 2 | `Describe()` and `:doc-vlm` beat their floors or are refused **2 of 2: Granite-Docling (`:doc-vlm`) ties its floor on golden v1 and BEATS it on the fresh golden v2.** Its tower is SmolVLM's (same graph); what is new is the PAGE: Idefics3's tiling (2048 on the long side, 512 x 512 tiles, one more view of the whole page: 13 views, 832 rows for an A4 page at 150 dpi; `vlm.pageViews`), a decoder entry that reads several pictures between texts (`neural_gen.startWithSegments`, DocTags' control tokens given back as text), DocTags read into the blocks the native PDF reader returns (`stzDocTags.ring`), and the house's one document scorer in Ring (`StzDocBlocksScores`, equal to `_doc_score.py` on 434 metrics). Parity with Hugging Face's Idefics3 on the same weights, three pages: the page's pixels identical (cosine 1, difference 0), the 878 prompt tokens equal, the views' rows cosine 0.9999, the two likeliest next tokens equal, 59 to 60 of 60 tokens agreeing under teacher forcing. Judged on the 31 golden pages (the first one-page English document of each of golden_v2 ... v33, a rule fixed before any model read a page), each read as a scan; the floor is the native PDF reader on the scan (OCR, then its own layout rules); a page agrees at a metric mean of 0.9: **native reader 4 of 31, Granite-Docling 4 of 31, a tie, so the registry keeps the floor**. Mean of the pages' means 0.755 and 0.750. The two read DIFFERENT things well: Granite-Docling wins on tables (0.53 against 0.29 of cells at the right row and column) and headings (0.86 against 0.72); the native reader wins on text (0.96 against 0.87) and on keeping page furniture out of the body (0.74 against 0.50). Cost: median 78 s a page against 6.7 s. Three pages (10%) fall into greedy repetition loops and run to the 3072-token cap (about 280 s): an alternating loop, an identical-line loop, a loop inside one line; a loop stop must be measured on a golden set of its own, these three being known now. The candidate for the next version is the COMBINATION (tables and headings from the model, text and furniture from the native reader), measured on a fresh golden set **DECIDED 2026-11-03, on the author's behalf (the two open points of the first verdict), THE RULE WRITTEN BEFORE ANY FRESH PAGE WAS READ:** (1) a COMBINATION `native-plus-granite` becomes a third implementation of `:doc-vlm`: the reader's blocks are the base; a reader paragraph that is exactly a cell of a table the model wrote is dropped and the model's table (with its caption) stands at the first such paragraph's place; a reader paragraph that is exactly a heading the model wrote becomes that heading; text, lists and page furniture stay the reader's (`StzDocBlocksCombine`). (2) the repetition loops get the engine's own stop, an identical line 3 times in a row, and a cap of 2048 tokens (the longest answer a page needed was 934); no loop detector is invented from the three known bad pages. Both are judged on golden v2, FRESH: the second and, when there is one, the third one-page English document of each of golden_v2 ... v33 (27 pages), read as scans, which no model had read; the faculty's golden version moves to doc-vlm-v2 and every implementation is measured on it; the combination is chosen only if it STRICTLY beats the native reader on that set, as any model must; v1's tie stays on record **THE FRESH SET'S VERDICT (golden v2, 27 pages, none read by any model before the rule was written; the floor was run again in the guard, the model and the combination read from results/doc_vlm_v2/):** pages reaching the bar of 0.9: native reader 6 of 27, **Granite-Docling 12 of 27**, native-plus-granite 10 of 27; mean of the pages' means 0.798, 0.823, 0.831; pages at 0.8 or more 16, 16, 20. By the registered rule (strictly beat the floor on pages reaching the bar, the best implementation wins) **the registry chooses granite-docling-258m**; the combination also strictly beats the floor, was never worse than it on any page (better on 12, equal on 15), and is not chosen because it is not the best by that rule. By metric on v2 (native, Granite, combined): tables 0.28, 0.42, **0.53**; headings 0.79, **0.91**, 0.79; text **0.97**, 0.93, **0.97**; furniture **0.81**, 0.77, **0.81**. What the combination taught: its TABLE half works (the model's grids stand where the reader tore tables apart, and the reader's own ruled tables stay, 0.53 against 0.42), its HEADING half did nothing (0.79 = the reader's: an exact-text match almost never promotes a paragraph, because the two readers split a heading differently); a better heading rule is a new rule and owes a third golden set. v1's tie (4 of 31 each) stays on record: the model's 3 repetition loops weighed on it. Loops on v2 with the engine's stop (an identical line 3 times) and the cap of 2048: 3 of 27 pages again, one stopped by the line stop, two (an alternating loop and an in-line loop, shapes that stop does not see) ran to the cap, 153 s instead of 280 s |
| **IM8** (a ✓ b ✓ 2026-11-03) | **a: the vision tower resident on the GPU** (`engine/src/neural_vit.zig`, built from the BERT backbone's kernels, plus a residual-add kernel and a flash-form attention). THE MEASUREMENT CHOSE THE TARGET: of the 65 s a Granite-Docling page took, the tower (13 views of a 12-layer, 1024-token SigLIP) was 17 to 30 s, and the existing per-node router (`neural_gpu.zig`), lowered to claim the tower's matmuls, was SLOWER (3.3 to 3.7 s a view against 2.0 to 2.5 s): every claimed node pays an upload and a readback, so a graph that hops CPU and GPU per node is not a resident chain. Measured on the way (RTX 3050 Laptop): the generic matmul variant the table names for these shapes is 6.3 times slower than the register-tiled 8 x 8 (620 against 98 ms for the pass without attention), and the tower files the faster one for its own shapes unless a calibration filed another; the backbone's attention, one workgroup per (head, row), re-reads every key and value from global memory (77 GB a pass, a second), and its tree-reduction variants were WORSE at 1024 tokens (1.5 s and 2.9 s against 1.0 s, and the 128-wide one lost the device); a flash-form kernel (32 rows a workgroup, 16-key tiles through workgroup memory, online softmax rescaled once a tile) took the pass from 1.9 s to about 0.45 s. **THE TWO PATHS AGREE, and the GPU one is the more faithful:** against Hugging Face's own tower on the page's 13 views the GPU rows have cosine 1.000 and largest difference 0.004 on rows up to 190, the CPU graph (which quantises its activations to Q8) 11.3. **SPEED, which moves with the load:** the page's 13 views took 18.3 to 23.7 s on the CPU graph and 6.4 to 8.0 s on the GPU tower on a free GPU (2.6 to 3.5 times), 10 to 28 s while another process shared the GPU (1.1 to 1.9 times): a GPU shared in time slows the GPU path far more than the CPU one, so the guard asserts the direction at the best round and the range lives here. **WHAT IT CHANGED:** SmolVLM's `:describe` on COCO rose from 0.828 to **0.879** (the exact rows; the Q8 tower had cost five points), and Granite-Docling's verdict on golden v2 is unchanged (12 of 27 pages, mean 0.829 against 0.823; 13 of the 27 pages byte-identical), the page 64 s to 58 s median: the tower fell from about 18 s to 7 to 10 s and the DECODER is now the page's cost. On by default; `StzEngineNeuralVisionGpu(0)` puts the CPU graph back. **b: THE DECODER'S STEP IS FLAT IN THE CONTEXT (`neural_gen.zig`, not GPU).** Measured by phase first: a step took 27 ms at a context of 82 tokens and 55 ms at 1439 (27, 33, 36, 39, 55 ms at 82, 348, 679, 878, 1439), and the whole slope was two phases, the compute (17 to 28 ms: the concat and transpose copies inside the graph) and the build with the cache copied in (6 to 18 ms: scalar loops over every layer's cache, and the first touch of a pool of 14 to 166 MB allocated each step). The cache was two lists of f32 per layer copied into fresh tensors on every step, concatenated with the new K and V, and V transposed again for the attention. It is now PERSISTENT, per layer, in the layout the attention reads it (K [hd, cap, n_kv], V transposed [cap, hd, n_kv], the capacity doubling as a prompt grows), written in place from inside the graph (a `ggml_cpy` into a view; the writes are expanded first, in layer order, so every read of the cache comes after its write) and read through views: only the new tokens are written. **Result: 8.6, 9.6, 10.5, 10.5, 12.8 ms at the same contexts (3 to 4 times faster at long context, 0.035 -> 0.003 ms per context token), the pool 3 to 5 MB instead of 14 to 166 MB, the append phase 0.** THE ANSWERS DID NOT CHANGE: the greedy text of four decoder families (SmolLM2 llama, Qwen2.5-Coder with biases, Qwen3 with q/k norms, Granite 4.0) on prompts of 5, 11 and 1100+ tokens (every capacity doubling crossed) is byte-identical to what the old decoder wrote (built from the commit before and diffed; the old outputs are the fixture `base/test/neural/_data/decode_equiv_expected.txt`), as are four Granite-Docling pages; the eight generation guards that report (granite 21, options 15, pool 17, qwen3 17, termination 20, window 23, generative 14, door 14) keep their counts (and ran in a third to a fifteenth of the time, cold start of the baseline included); four (constrained_decoding, llmfunction, structuredoutput, schema_grammar) cannot run under Ring++ at all (a bare global `nPass` in `chk()`, Rule A) before or after and are NOT RUN. A Granite-Docling page: 57.8 s -> 17.9 s end to end (the views 8.9 s on the GPU tower, the words 8.9 s). **And a hazard the work met, whose cause is NOT established:** two guard runs died with `Parent device is lost` while another session's `rnxc` (`D:\ringpp\ringpp-win64\bin\rnxc.exe`) was on the same GPU, and Windows logged NVIDIA driver timeouts (LiveKernelEvent 0x141, nvlddmkm) in the same minutes; a driver reset kills every client of the adapter. Whether the other session's work or the tower's single 0.45-1.4 s submit crossed Windows' 2 s limit is not known: the pass is now a submit every three layers as a precaution, at no measurable cost, and the rule stands that one neural job uses the GPU at a time; both guards then passed on a rerun | guards `image_gpu_tower_narrated` 13/13, `decode_cache_narrated` 9/9 (new), `image_describe` 32/32, `image_docvlm` 55/55 on the new engine |
| **IM9a** ✓ 2026-11-03 | **Wiring audit** (the first move, no code before it): can an agent (`.pia`), the app server or a Ring caller reach the image faculties -- `:describe`, `:image-label`, `:objects`, `:foreground`, `:depth`, `:doc-vlm` -- through the model-flow registry and the governed door, with the ledger record and the registry's choice? Measure it: one call per faculty from an agent's declaration. What is found missing is built in this rung and nothing else is  **MEASURED, then built.** Two gaps. (1) In a fresh process NO image faculty was declared -- only a guard called `StzVisionDeclare` -- so every registry call from an agent was refused `unknown-faculty`: `stzBase` now declares them. (2) Once declared, an agent's ask left no record of ITS call: the model door writes only when a model runs (a repeated ask is answered from the memo and never reaches a door), and its actor was always `stzImage`, so nothing said who asked. Built: an agent's `Cycle()` sets the ambient caller `$cStzCaller` (restored after, like the ambient workbench); the registry files an agent's ask as `faculty.call` (who, which implementation, ran or from the memo, answered or refused); the door writes `agent:<name>` as the origin of the `model.call`. A person asking is not filed by the registry (the doors already record the runs). Not built: `stzImage` methods (`Describe()`, `Classify()`) still name their model directly and do not consult the registry -- a model added in IM9e reaches `Describe()` only when that method is made to resolve. One `image-label` ask writes 42 `model.call` records when the label text embeddings are not cached (a measured fact, not changed). Guard: `image_wiring_narrated` (38 assertions, CPU only); `:doc-vlm` and `:object-at` are declared and resolved there but run in their own guards (owned, not run in this one) | one governed call per faculty from outside `stzImage`, each leaving its `model.call` record, and the registry's choice honoured |
| **IM9b** (3 of 3 ✓ 2026-11-04: orientation, GPS, TIFF, WebP; HEIC and AVIF OPEN) | **Input hygiene**: EXIF orientation read and APPLIED on load (an option keeps the stored orientation), GPS and other EXIF dropped on save by default; WebP (`libwebp`, BSD, vendored, in its own translation unit as `stb` is) and baseline TIFF in; on Windows the platform's decoder (WIC) is the FLOOR for HEIC and AVIF, never a vendored HEVC or AV1 decoder (patents and size)  **SLICE 1 DONE: EXIF orientation and GPS.** `decode` and `StzImageQ` now turn the pixels upright by the tag (read from a JPEG's APP1 segment, a PNG's eXIf chunk or a TIFF's first directory; `StzImageRawQ` and `StzImageFromBytesRaw` keep the stored pixels; `StoredOrientation()` and `IsOrientationApplied()` say what the file carried and what was done). PIXEL-EXACT against Pillow's `exif_transpose` for all eight orientations on lossless PNG carriers; JPEG carriers: the nearest of Pillow's eight uprights is its own, mean difference 0.02 (two decoders). GPS: found by reading the code and proved on bytes -- every save re-encodes from pixels (the engine's PNG writer, stb's JPEG writer, which writes no EXIF), so a saved JPEG, PNG or BMP carries none; the fixture's GPS block is shown present first. Guard `image_orientation_narrated` (49), fixtures from `_rig/exif_make.py`, loader guards unchanged (core 47, ops 29, geom 29). **SLICE 2 DONE: baseline TIFF, native, no download** (`engine/src/tiff_decode.zig`, over the vendored zlib): striped, one plane, 8 bits; uncompressed, PackBits, LZW (TIFF's early width change) and Deflate, with the horizontal predictor; gray, gray+alpha (widened to RGBA), RGB, RGBA and palette; either byte order; WhiteIsZero; the Orientation tag. PIXEL-EXACT against Pillow/libtiff on 31 files it wrote (5 modes x 6 codecs, plus a 300 x 200 noise picture whose LZW table fills and resets) and on hand-built big-endian and WhiteIsZero files. Refused BY NAME: tiles, 16 bits, CMYK (and YCbCr, planar-separate, float, JPEG-in-TIFF, fax). Guard `image_tiff_narrated` (41). A first run found my own fixture wrong, not the reader: Pillow silently drops the tile tags on a strip file, so the 'tiled' file was not tiled; the header is hand-built now. **SLICE 3 DONE: WebP, with the reference decoder** (the author said yes to the download, 2026-11-03: `libwebp` 1.5.0, 3,821,241 bytes, BSD-3, from the v1.5.0 tag; GitHub publishes no hash for a tag archive, so the sha256 in `vendor/libwebp/VERSION.txt` is the one computed). Vendored as the DECODER only (89 files, 1.3 MB: `src/dec`, `src/dsp`, `src/utils` minus the encoder, plus the headers they include; not one file edited; no threads), built into `stz_image` by `addWebp`, recorded in the SBOM (20 records, none failing). `decode` reads lossy, lossless, with and without alpha (RGB, or RGBA); the EXIF chunk of a WebP is read for orientation; an animated WebP is refused by name (its frames need the demux library). Against Pillow's libwebp (1.6.0, ours is 1.5.0): BYTE-IDENTICAL on all five readable files, lossy and noise-heavy ones included (0 bytes differ); `image_webp_narrated` (10). **NOT DONE, and why: HEIC and AVIF through the Windows decoder (WIC).** Measured on this machine: the HEIF (1.2.62), HEVC (2.4.150) and AV1 (2.0.35) extensions ARE installed, so the route is feasible here; but there is no independent file maker (Pillow writes neither without `pillow-heif`, another download), and a decoder nobody can check against a reference is the one thing this plane refuses to ship. It waits for the author's word on that second download (the deferred list). Not read, named: 16-bit and tiled TIFF, animated WebP. | PIL's `ImageOps.exif_transpose` as the oracle, PIXEL-EXACT on test pictures made with all eight orientations (our 122 test JPEGs carry none, which is why the gap never showed); WebP and TIFF against Pillow; GPS gone from a saved file, checked by reading its bytes |
| **IM9c** ✓ 2026-11-04 (two verdicts on record: the first missed, the second met every bar) | **Codes**: QR (a small permissive decoder: quirc, ISC, or a native one) and the common 1D barcodes (EAN-13/8, UPC-A, Code 128) read from a picture, with the code's corners; `Codes()` returns text, kind and corners | decode rate on codes GENERATED by independent libraries (the encoded string is the truth, the decoder never saw it) at rotations, blur, perspective and noise, against OpenCV's detector as the oracle; the floor is "no code found"  **THE JUDGING RULE, written BEFORE the judging set was made.** The decoders were built against a DEV set (`_rig/codes_gen.py 11`, then `codes_render.py`): 12 standard QR codes and 4 each of EAN-13, EAN-8, UPC-A and Code 128, every one made by libraries that are not the decoder (segno 1.6.6, python-barcode 0.16.1) in 14 conditions (clean; rotated 17, 45, 90, 180, and for QR 133 and 271 degrees; two blurs; perspective; two noises; low contrast; in a 640 x 480 scene; QR also two to a picture), plus 24 negative pictures that hold no code (noise, gradients, text lines, parallel stripes, random blocks, a checkerboard, COCO and the four photographs). The JUDGING set is the same recipe with a fresh seed (`codes_gen.py 777`), made ONCE and judged ONCE, never tuned on. A picture is READ when `Codes()` returns EXACTLY the set encoded in it, kind and text (`StzCodesAgree`: a code missed and a code invented both fail). THE BARS, fixed now: QR pictures read >= 90%; 1D pictures read >= 95%; the negatives return NO code at all (0 false reads); and, on the same files, the engine reads strictly more 1D pictures than OpenCV's barcode detector and at least as many QR pictures as OpenCV's QR detector (OpenCV is a MEASURING oracle, never the truth: the truth is the string that was encoded). The floor, "no code found", scores 0, so any reading beats it; the bars above are the real test. A harsher LIMITS set (stronger blur, perspective, noise, JPEG quality 30, shrunk, rotated and blurred) is reported and never gated: it says where reading stops. A missed bar is reported as missed. **RESULTS.** FIRST reading of the first judging set (seed 777), before any fix: QR 171 of 174 (98.2%, passed); 1D 179 of 192 (93.2%, **MISSED** the 95% bar); negatives 0 false of 24 (passed); **12 codes INVENTED (bar 0: MISSED)**; OpenCV 157 and 97. The cause was ONE defect, not a hard condition: an EAN-8 read INSIDE a genuine UPC-A (digits 3 to 10 of `194785981415` form `47859814`, whose check digit agrees one time in ten), so a correctly read picture also returned a wrong code. Fixed three ways: a symbol that was read is not searched for another inside; a shorter 1D read lying inside a longer one is dropped; a 1D read inside a decoded QR's area is dropped. That set had been SEEN and had led to a code change, so it is spent (re-read after the fix, reported and never gated: 1D 191/192, 0 invented). **VERDICT, on the SECOND judging set (seed 4242), made after the fix and judged once: QR 170 of 174 (97.7%), 1D 192 of 192, negatives 0 false of 24, 0 invented; OpenCV reads 138 and 99 of the same files. Every bar met.** Dev (the set it was built on): QR 168/174 (OpenCV 147), 1D 192/192. LIMITS (reported, never gated): a blur of 0.7 module or more defeats every symbology (0 to 7 of 12 or 16), strong perspective costs a few; heavy noise, JPEG at quality 30, 60% size, low contrast and rotated-and-blurred are read; no code was invented in ANY set, the limits included. About 57 ms per picture (the QR passes are most of it). Built: quirc 1.2 vendored (ISC, 42,916 bytes, the author's yes; `vendor/quirc`, SBOM) read through merged passes (as it is, sharpened, 2x and 3x enlarged); EAN-13, EAN-8, UPC-A and Code 128 NATIVE (`engine/src/codes_1d.zig`: 24 scan angles, a local threshold, widths against the standard's tables, accepted only when the check digit agrees; both tables were typed from memory and agree entry by entry with python-barcode's); `stzImage.Codes()`; the faculty `:codes` (floor 'nothing', checker `StzCodesAgree`: the SET returned must be exactly the set encoded), both verdicts filed in `vision.zmdl.txt`. The generators, segno 1.6.6 and python-barcode 0.16.1, were installed from PyPI into an isolated venv with the author's yes (76,503 and 228,046 bytes). Guard `image_codes_narrated` (18 assertions, two sets of 390 pictures and three of 224). **Not read, named: Micro QR, PDF417, Data Matrix, Code 39, ITF, Codabar, DataBar (the deferred list); quirc's own limit of 254 regions in a very cluttered picture.** |
| **IM9d** ✓ 2026-11-04 (the measures exact; 20 of 21 blur and exposure bars met, one MISSED; near-duplicates: every bar met) | **Quality gate**: blur (variance of the Laplacian), exposure (clipping and histogram spread), and near-duplicate (a perceptual hash, and the SigLIP2 embedding cosine already in `stzImageIndex`), as `Quality()` and `IsNearDuplicateOf()` | against OpenCV and `imagehash` as oracles on synthetic degradations of known strength; duplicates judged on pairs from COCO made by fixed rules (a crop, a resize, a re-encode against two different pictures)  **SLICE 1 DONE: the measures, against their definitions.** `LaplacianVariance()`, `SharpnessAt(n)`, `Sharpness()` (at a long side of 512), `RelativeSharpness()` (the Sharpness over the gray's variance, so a darker or brighter picture keeps its value), `ExposureStats()` and the 64-bit `PerceptualHash()` (imagehash's phash by definition). On 54 lossless pictures (40 COCO, the 4 photographs, 10 synthetic extremes), every figure equals OpenCV's and numpy's to 1e-9 (the Laplacian variance at the picture's own size, the mean, the standard deviation, the 1st and 99th percentile levels, the crushed and blown fractions); the 512 figure within 0.005% (worst 4.6e-5); the hash BIT FOR BIT on all 44 real pictures. Seven of the ten synthetic extremes differ in some hash bits, and the cause is known: flat, white, checker and gradient pictures have tied DCT coefficients (the median is not defined to the bit) and a 5 x 7 or 1-pixel-wide picture is enlarged, which OpenCV does in fixed point. **A FINDING about an earlier claim:** the engine's AREA resize equals OpenCV's INTER_AREA at an integer ratio (IM2's guard) but NOT bit for bit at a fractional one (720 of 7,078,400 pixels, by one level, on real pictures; 16 of 45,056 at 32 x 32): OpenCV accumulates in float32. The doc said INTER_AREA without that limit. Another finding: Ring's `^` is a power and `bitxor` does not exist under Ring++ (R3, named). Guard `image_quality_narrated`. **SLICE 2: THE JUDGING RULE, written BEFORE the judging pictures were made.** The truth is what was DONE to a picture, never what a measure says: from each COCO picture (a long side of at most 640, area-shrunk) eight pictures are made by `_rig/quality_golden.py` -- the original; Gaussian blur sigma 3 and sigma 5 and a 25-pixel motion blur (blurry); gain 0.30 and 0.45 (underexposed, and as sharp as the original); gain 2.2 and 3.0 clipped (overexposed). Only decisive degradations are made. The DEV slice is COCO pictures 0 to 40 (sorted), the JUDGING slice 40 to the end (79 sources, 632 pictures), disjoint, judged once. THRESHOLDS, chosen on dev alone: blurry when `RelativeSharpness()` < 0.008 (the dev maxima are 0.0060 for sigma 3 and 0.0035 for sigma 5, the dev minimum for an original is 0.0107: the geometric midpoint); underexposed when the 99th-percentile level < 128 (the dev maxima are 76 and 114, the dev minimum for an original 144); overexposed when at least 10% of the pixels are at 250 or above (dev: 10th percentile 0.109 for gain 2.2, maximum 0.096 for an original). THE BARS, fixed now: sigma 3 and sigma 5 recalled >= 95% each; a darkened picture called blurry <= 5%; an original called blurry <= 10% (a COCO photograph can itself be out of focus: that counts as a false alarm and is reported); underexposed recalled >= 95%; overexposed recalled >= 85% (a gain of 2.2 does not always reach 10% of the pixels); an originals-and-blurs picture called under- or overexposed <= 5% each. Motion blur is REPORTED and not gated: a blur in one direction leaves detail across it, and an isotropic measure sees that (dev: median relative sharpness 0.011, above the threshold). A missed bar is reported as missed. **SLICE 2 RESULT (the judging slice held 78 sources and 624 pictures, not the 79 and 632 the rule said: one file of the folder was not a picture).** 20 of the 21 bars MET on fresh pictures: sigma 3 and sigma 5 recalled 78 of 78 each, a darkened picture called blurry 0 of 156, an original 0 of 78, underexposed recalled 156 of 156, overexposed 147 of 156 (94%), an original or a blur called underexposed 0 of 312; the dev slice met all 21 (overexposed 76 of 80, motion blur 15 of 40). **ONE BAR MISSED: an original or a blur called overexposed 19 of 312 (6.1%, bar 5%).** The cause is in the table: 7 of the 78 ORIGINALS are bright scenes (snow, sky, white backgrounds) with a tenth of their pixels at 250 or above, past the dev maximum of 0.096; a global saturation rule cannot tell a bright scene from a blown-out picture. The threshold is NOT retuned on the judging slice (a caller may reassign `$nStzOverLight`); the measured rate is pinned in the guard. Motion blur, reported and not gated: 36 of 78 (dev 15 of 40). **SLICE 3: THE JUDGING RULE FOR NEAR-DUPLICATES, written BEFORE the judging pairs were made.** The truth is whether two files came from the same photograph, made by `_rig/quality_pairs.py`: for each COCO source a picture and five copies (its central 90%, half its size, a JPEG at quality 30, brighter by a gain of 1.3, darker by 0.8); POSITIVES five per source (the picture against each copy), NEGATIVES five per source (the picture against a copy of a DIFFERENT source chosen by a fixed rule, so a negative is often a photograph against an edited copy of another). Equal numbers of both: a verdict that always says one thing scores 50%. DEV is COCO 0 to 40 (400 pairs), JUDGING 40 to the end, disjoint, judged once. Two measures: `IsNearDuplicateOf` by the perceptual hash and `SimilarityToImage` by the SigLIP2 cosine. THRESHOLDS, chosen on dev alone, where both separate the pairs completely (hash distance: same 0 to 16 bits, different 18 to 42; cosine: same 0.886 to 0.999, different 0.290 to 0.773): at most 17 bits apart, and a cosine of at least 0.83 (the midpoints of the gaps). THE BARS, fixed now: each measure's accuracy on the judging pairs >= 95%, and a different pair called the same <= 3%; the floor, `identical pixels`, scores about 50% by construction, so each must strictly beat it. The faculty `:near-duplicate` is declared with the floor and the two measures, each measured, and the registry chooses by its own rule.  **SLICE 3 RESULT, on the judging pairs (390 same-photograph, 390 different, from COCO 40 to the end), judged once: every bar met.** The perceptual hash is right on 779 of 780 (99.9%: one crop of a photograph, 18 bits against the threshold of 17, was missed; no different pair called the same), the SigLIP2 cosine on 780 of 780, the floor (identical pixels) on 390 of 780 (50%, by construction). The dev pairs: both 400 of 400. The method renamed one thing: the picture-to-picture cosine is `SimilarityToImage` (not `SimilarityTo`, which IM5 already uses for a picture against a WORD: Ring let the second definition silently shadow the first, and the faculty fell back to its floor until the guard's registry scene showed it). The faculty `:near-duplicate` (floor `identical-pixels`, `phash`, `siglip2-cosine`) is declared, the three measurements are filed in `vision.zmdl.txt`, and the registry CHOOSES `siglip2-cosine` (the better measured score) and answers a pair through itself. The perceptual hash needs no model and 1 ms; the cosine needs the SigLIP2 tower (about a second a picture on the CPU) and is right on one more pair in 780: the author picks by cost. Guard `image_quality_narrated` (34 assertions, a page the author can open). Loader and neighbouring guards unchanged (core 47, ops 29, geom 29, wiring 38, orientation 49, tiff 41, webp 10, faculties 16, codes 18). **Not done, named:** motion blur is found about half the time (an isotropic measure; a directional one would do better); a global saturation rule cannot tell a bright scene from a blown-out picture; tiled or cropped-and-rotated near-duplicates and a copy that was MIRRORED are not tested. |
| **IM9e** ✓ 2026-11-04 (a REFUSAL, by the rule written beforehand: 86 of 99 against the bar of 88) | **A larger `:describe`**: SmolVLM-500M and 2.2B (Apache-2.0; the same idefics3 family, so `vlm.zig` should run them after the model files are converted and their digests recorded) put in the registry beside SmolVLM-256M | the SAME 99-picture golden set and checker: a larger model answers only if it STRICTLY beats 0.879 and its cost (time per picture, memory) is recorded beside its score. A refusal is a result | **THE RULE, written BEFORE the model was run.** The author said yes to the download of SmolVLM-500M-Instruct (Q8_0, 436,806,912 bytes, and its mmproj, 108,783,360 bytes, from `ggml-org/SmolVLM-500M-Instruct-GGUF`, Apache-2.0). It is judged on the SAME golden and the SAME checker as the 256M model, with nothing chosen on it: the 99 COCO pictures of `coco-describe-v1` (a picture's description agrees when it names the largest annotated object, by a list of words fixed before any run: `names-main-object`), in which the 256M model scored 0.879 (87 of 99). THE BAR, fixed now: the 500M model answers `:describe` only if it STRICTLY beats 0.879, that is 88 of 99 or more; a tie keeps the 256M model (the cheaper). Its COST is recorded beside its score: the time per picture and the decoder's memory. Reported, not gated: how many of its 99 descriptions also name a COCO category that COCO did not annotate there (the 256M model: 38 of 99). A model that does not beat the bar is a refusal and is recorded as one, with its score. What this rung will NOT claim: that the engine runs the 500M model exactly as its reference does (no Hugging Face weights of it are held, so no parity check against the reference is run); its captions will be read by the author's eye on a page, and a score below the 256M's would be read first as a possible fault of the run and not only as the model's. | **RESULT: A REFUSAL.** SmolVLM-500M-Instruct (downloaded with the author's yes: 436,806,912 and 108,783,360 bytes, sha256 in `models/MODELS.md`) runs in the engine AS IT IS: only the decoder differs (32 layers, 960 wide, 15 heads over 5, against 30, 576, 9 over 3); its SigLIP tower and connector are the 256M model's, so `vlm.zig`, the GPU tower and the house decoder took it unchanged. On the SAME 99 pictures and the SAME checker it agrees on **86 of 99 (0.869)**, against the bar of 88 (strictly more than the 256M model's 87): **NOT chosen**; the 256M model, measured again in the same session, reproduced its 87. Its COST: 2.5 s a picture against 1.4 s. Reported: 33 of 99 captions name a COCO category COCO did not annotate there (the 256M model: 38). Read on a page (by the session that ran it; the author has not yet looked), its captions are fluent and DETAILED, and the rule said a lower score is read first as a possible fault of the run: it is not one. Its misses are mostly pictures whose main annotated object the caption does not name (a plate of food for a dining table, a roller coaster for COCO's `train`, a banana where COCO's main object is the donut beside it), plus a few real errors (a papaya for a banana). A model can describe MORE and still name the checker's one object less often: that is what this measure judges, and it is the measure the rule fixed. Not claimed, as the rule said: that the engine runs it exactly as its reference does (no reference weights are held, so no parity was run). The model stays a measured implementation `smolvlm-500m` of the faculty so the registry's rule shows the comparison, and the registry keeps `smolvlm-256m`; the digest gate was tested both ways (the model is refused with another digest, loaded with its own). The 2.2B model was not run (about 2.3 GB; not asked of the author). Guard `image_describe500_narrated` (9 assertions, 5 minutes, a captions page); the describe, faculties, wiring and codes guards are unchanged (32, 16, 38, 18). |
| **IM9f** ✓ 2026-11-04 (CHOSEN: owlvit 252 of 320 judging pairs against the floor's 187; the rule below, written beforehand) | **Find by words** (`:find`, open-vocabulary detection: "the red mug" -> boxes): an OWL-ViT-class model (a plain ViT with a box head and a text tower: it reuses the tower runtime and its GPU path). A SPIKE first (convert, run, agree with the reference on one picture); a go or no-go on it before the rung is built | COCO and LVIS annotations on COCO images (LVIS has about 1,200 categories: names COCO's 80 do not have): the floor is YOLOX-tiny with the query mapped to a COCO class when it names one; the model must at least match it on COCO names and beat it on the rest, on boxes found at IoU >= 0.5 | **THE SPIKE (the author said yes to the download of `google/owlvit-base-patch32`, Apache-2.0: `model.safetensors` 612,983,940 bytes, sha256 `4dbe0399f0b7d7c8dddf1535a98769cc30743bebc877aea681998c8d984ce52b`, and the BPE vocabulary and merges; a first download came back TRUNCATED at 499,305,666 bytes, found by checking the file against its own header, and was resumed). Question: can OWL-ViT's vision side run on the engine and give what its reference gives? ANSWER: YES.** (1) The Hugging Face reference (`_rig/owlvit_reference.py`) on a COCO picture of a cat on a laptop with three queries: cat 0.8217, keyboard 0.1242, laptop 0.1052. (2) The vision side exported as ONE ONNX graph, pixels [1,3,768,768] -> [576,518] (a patch's class embedding, logit shift, logit scale, box), ONNX Runtime within 0.0003 of the reference (`_rig/owlvit_export.py`). Three things the converter refused BY NAME and how each was met, none by changing the model: an `Expand` to a runtime shape (the class token's batch broadcast, and `broadcast_to`, rewritten as plain broadcasting for a batch of one); `ReduceL2` and `Elu` (both are arithmetic on 512 or 1 numbers per patch, done by the CALLER after the graph, exactly). (3) `engine/tools/onnx_to_gguf.py --static --input=768`: 416 ops, 89.4M parameters, 357.8 MB in F32, only ops already in its set. (4) THE ENGINE runs it: against ONNX Runtime on the reference's own pixels, cosine 1.00000000, mean difference 8e-7, largest 0.0005, 690 ms on the CPU. (5) End to end (`_rig/owlvit_check.py`): the engine's output after the caller's steps gives the reference's DETECTIONS EXACTLY (the same three boxes to four decimals and the same scores, the same top-10 patches), its logits within 0.0018 over a range of -17 to +1.5. **GO on the vision side. WHAT REMAINS, in order:** (a) the TEXT side at run time: the CLIP text tower (12 layers, 512 wide, causal; its pooling reads the end-of-text token's row, which the caller picks from a fixed-length output) and a CLIP BPE tokenizer in the engine (49,408 tokens), each held to the reference on many prompts; (b) the pipeline `FindByWords(query)`: the picture squashed to 768 x 768 and normalised with CLIP's statistics, boxes mapped back, a class-agnostic NMS; (c) the GOLDEN: COCO annotations for the COCO names and LVIS annotations on COCO images for the rest (LVIS is a further download, to be asked of the author with its size and source), the floor YOLOX with the query mapped to a COCO class when it names one; (d) the rule committed before the judging set, as for IM9c and IM9d; (e) the faculty `:find` and its guard. Cost to know: the 357.8 MB F32 graph (a half-precision file would halve it) and 690 ms a picture on the CPU. |

**IM9f: what is built, and the judging rule (written 2026-11-04, committed BEFORE any pair was made).**

*Built and held to the reference* (commits `74386aff5`, `2d9169553`): `engine/src/clip_text.zig`, a CLIP BPE tokenizer read from the model's own `vocab.json` and `merges.txt`
(utf8proc now linked into `stz_neural` for NFC, lower-case and the letter/number classes) and the query embedding; `engine/src/owl.zig`, the preprocessing (squash to 768 x 768,
PIL bicubic, CLIP mean/std), the per-patch scoring and the non-maximum suppression. Held to Hugging Face: **98 of 98 prompts give the same 16 token ids**; the first run was 94 of
98 and each of the four was a fact no description of CLIP's tokenizer states -- *every `!` is a token of its own with id 0 (it is OWL-ViT's pad token, an added token)*, and a
capital accented letter needs the full Unicode lower-case. The converted text graph's normalised query embedding is within 7e-7 of the reference's on 13 queries. The tensor the
vision graph reads equals PIL bicubic + CLIP normalisation of the same decoded pixels to 3e-7; against the Hugging Face input it differs by up to 0.03 on 0.8% of samples, which is
the engine's JPEG decoder against libjpeg's (up to 2 levels on 0.6% of samples), a stated limit of every plane that decodes a JPEG. On the spike's picture the cat scores 0.8216
against 0.8217 and every probability is within 0.0019 of the reference's.

*The golden* is (picture, WORD) pairs with truth from LVIS v1 val (Facebook AI Research, annotations CC BY 4.0; `lvis_v1_val.json.zip`, 64,026,968 bytes, sha256
`5cae9a3c79aadb667550c2b5dcf7f4d86e059a41ec91ef690225b667e28e9ba5`, downloaded with the author's yes) on the COCO val2017 pictures already on disk (116 of the 119 are in LVIS val).
`_rig/owl_golden.py` makes it, by this rule: the pictures sorted by id, the first 40 are DEV (they choose each implementation's score threshold and nothing else), the rest JUDGING,
run once. A **word** is a LVIS category's first synonym without a parenthesis ("_" -> " "). A **positive** pair: the category has an instance whose box is at least 2% of the
picture and the picture is not in the category's not-exhaustive list; the truth is those boxes. A **negative** pair: the category is in the picture's `neg_category_ids` (LVIS
verified it absent), sampled to as many as the positives of the split by sha1 order. **Kind A**: the word is one of YOLOX's 80 COCO names (the floor can answer it); **kind B**: it is not.

*The scoring* (`find-f1`, the checker): detections under 2% of the picture are dropped; a positive pair AGREES when F1 >= 0.5 at IoU >= 0.5 (greedy by score, the same word), a
negative pair AGREES when nothing is left. The golden is balanced, so the share of pairs that agree is a balanced accuracy and an implementation that says nothing scores 0.5.

*The implementations.* The **floor** `yolox-by-name`: YOLOX-tiny's detections whose COCO label IS the word (lower-cased, a plural "s" allowed); a word that is not a COCO name gets
nothing. **`owlvit`**: the engine's OWL-ViT run on the word. Each takes the score threshold that maximises its share on the DEV pairs from a grid fixed here: floor {0.2, 0.3, 0.4, 0.5},
owlvit {0.05, 0.08, 0.1, 0.15, 0.2, 0.3}; non-maximum suppression 0.5 within the word, at most 20 boxes. Those thresholds are written into the code and committed before the judging run.

*The bar.* `owlvit` answers `:find` only if its share on the JUDGING pairs is STRICTLY more than the floor's. The shares by kind and by polarity are recorded beside it whichever way
it goes; a loss on kind A (the floor's own words) is a finding, not a failure of the bar. A miss is recorded as a miss and nothing is retuned on the judging pairs.

**IM9f RESULT (2026-11-04, judged once, thresholds fixed on the DEV pairs and committed first: `5e68a1f78`).** On the 320 judging pairs (76 pictures, 224 words, 160 positive, 160 negative):
**owlvit agreed on 252 (0.7875), the floor on 187 (0.5844): the bar is met and `owlvit` is CHOSEN** (`vision.zmdl.txt`, `find|...|find-v1`). By kind: kind A positives (the floor's own COCO
names) floor 27 / owlvit 34 of 42; kind A negatives 9 / 9 of 9; **kind B positives (words outside COCO's 80) floor 0 / owlvit 67 of 118**; kind B negatives 151 / 142 of 151 (9 false alarms).
The DEV choice: owlvit 0.08 (0.7647; the grid was 0.05 to 0.3), floor 0.2 (0.6471). Two things to read in it honestly: the floor's 0.5844 is mostly the 160 negatives it gets for free by
saying nothing (a floor that says nothing scores 0.5); and the 51 kind A pairs are a small sample, so "owlvit also beats YOLOX on YOLOX's own words" (34 against 27) is a measurement of 42
pairs under F1 >= 0.5, not a ranking of the two detectors. `FindByWords` costs about 0.7 s for a picture's first words on the CPU (the 358 MB graph) and 0 ms of graph for more words about
the same pixels. Guard: `image_find_narrated.ring`, 31 assertions on rnxc (tokenizer 98 of 98, embeddings within 1e-6, detections within 0.003 of the reference's, the face, the judging
record re-added and ten pairs re-run live, the registry, the page). The page `_find-out/find.html` was looked at by the session that ran it; the author has not yet. NOT BUILT, and on
the deferred list: words that need a larger model than the 32-pixel-patch base (small objects are out of reach: boxes under 2% of the picture are not even scored), a half-precision graph
(it would halve the 611 MB), and a golden with more than 116 pictures (the pictures on disk are what LVIS and the COCO subset share).

**WSP-SPIKE-01 (2026-11-05), the first weight edit under the court -- see `SOFTANZA_WEIGHT_SPACE_GOVERNANCE.md`.** OWL-ViT's nine false
alarms are warm pictures (the logit_shift head's mean over the 576 patches ranks every judging picture; all nine fall in the warmer half). Three
implementations of `:find` were judged once on the 320 pairs above: the incumbent 252; a listex rule over the shift field raising the threshold
on warm pictures 252 (refused, not strictly above); the shift head with the warm direction removed by the engine's `remove-direction` op 253
(chosen by the rule as written, by one pair, with six of nine false alarms gone and nine positives lost -- recorded as noise-level). The engine
gained tensors read, digested and patched by name (`weights.zig`) and the heads tap (`owl.zig`); the patched file loads only with its digest.

**The court (2026-11-05).** A one-pair win passes "strictly more" and is noise, so the registry gained a court (`stzModelRegistry.ring`, step
5b; `base/image/vision.zcrt`): on the same items, a challenger is upheld over the incumbent only when its gains among the discordant items
pass the exact one-sided sign test at 0.05. Read on the find-v1 record it refuses both WSP challengers (10 vs 9, P = 0.50; 1 vs 1, P = 0.75)
and `:find` resolves to `owlvit` again. A fresh set (find-v2, 952 pairs on 292 pictures no implementation has seen) is defined, and judged once,
by `SOFTANZA_WEIGHT_SPACE_GOVERNANCE.md` section 8.

**find-v2, judged once on 952 fresh pairs (2026-11-05).** The court upheld `owlvit+warm-rule` over the incumbent `owlvit` (792 against 783;
10 gains, 1 loss, P = 0.006) and refused the weight patch (790; 44 against 37, P = 0.25). `:find` resolves to the warm rule. All eleven of its
disagreements with the incumbent are present words: on a warm picture it drops the extra boxes around an object it found anyway, not false
alarms on absent words. The edit of the weights is refused twice; the rule built on reading them is upheld.

**The perception gate** (`CENTRAL-PERCEPTGATE-01`) binds every rung: images reach a person through
sight, so each rung ships PNGs a person can open, and records who looked and what they said. A
counter proves delivery; only a look proves the picture is right.

## 5. IM9 (approved 2026-11-03) and what is deferred, with its trigger

**IM9, "inputs and finders",** is the six rungs above, in that order, each standing alone: a rung that finds its premise false (the audit finds the wiring there; a larger model does not beat 0.879; the spike of `:find` says no-go)
is closed with that finding and the next rung goes on. The method of IM0 to IM8 binds: a floor, a golden set from independent truth fixed before any model runs, the measurement before the sentence, two paths asserted equal before
the fast one is the default, and what is not run named. The reason these six: the closing record (`SOFTANZA_IMAGE_INTELLIGENCE_ACHIEVED.md`) found the understanding stack covered and the INPUTS and a few common tasks not --
formats and EXIF a phone produces, codes, quality, the weakest faculty (captions), and the one capability a user asks for that is missing (finding a thing by its name).

**Deferred, and what reopens each.** Nothing here is refused except where it says so; each waits for a named trigger, so that the plan does not decide on a need nobody has.

| deferred | why it waits | the trigger that reopens it |
|---|---|---|
| **Video files** (frame sampling, shot boundaries, tracking; a camera's frames are section 6) | a different plane: it needs a decoder (the platform's, as the floor, before any vendored one) and a temporal model, and deserves its own compass | the first consumer that must read a video; then a compass, then a plan |
| **Multilingual page structure** (`:doc-vlm` beyond English) | Granite-Docling is English only; the OCR plane already reads French, Arabic and Russian lines. A candidate (PaddleOCR-VL, 0.9B) needs a licence check and is heavy | a non-English document consumer, and a golden set in that language written by an author who never saw a reader |
| **Charts, handwriting, text in a scene** | not measured; Granite-Docling's DocTags have a chart tag nobody has tested | a golden set exists (each needs independent truth: a chart's source data, a handwriting transcription, a photographed sign's text) |
| **Pose and keypoints** | no consumer has asked | one asks; the model kit then gets a pose model and the same measurement |
| **The classical operations on the GPU** | never measured as a cost: the heavy cost of IM8 was the neural tower and the decoder | a measured slow classical path in a real caller (IM8's method: by phase, before any kernel) |
| **An alt-text composer** (`Describe()` + OCR text + a safe fallback) | the description is the weakest faculty (38 of 99 captions name an object COCO did not annotate there); a composer on top would present it as more reliable than it is | IM9e's result: a model that earns a better score, and an accessibility consumer |
| **Generation, inpainting, upscaling** (Real-ESRGAN and kin) | QUARANTINED, not refused (`SOFTANZA_VISION_PLAN.md` section 2 and phase V5): the plane's method asserts a mechanism and gives every positive a negative sibling, and a generated picture has no guard for "the picture is right"; deterministic generation (plots, diagrams, surfaces) stays the default because it is guardable. Lanczos is the upscaling floor | the vision plan's own gate: V1 to V4 done, the licence and the weights' provenance answered before a byte is vendored, and output that leaves the guarded part of the library said to do so; then a compass of its own |
| **Face identification** | REFUSED by default (the governance of section 1.4) | not planned; a consented one-to-one match would need the author's explicit ruling and its own ledger rules |
| **Other codes**: Micro QR, PDF417, Data Matrix, Code 39, ITF, Codabar, GS1 DataBar, and a QR with a logo or damage beyond Reed-Solomon | IM9c reads the four symbologies a person scans most (QR, EAN-13/8, UPC-A, Code 128); each more needs its own tables and its own independent generator and oracle | a consumer that scans one of them; then the same method: a generator that is not the decoder, a dev set, a rule written before a fresh judging set |
| **HEIC and AVIF** | no vendored decoder (patents for HEVC, size for AV1). The Windows decoder (WIC) is the route here: the extensions are installed on the author's machine (measured 2026-11-04). It was NOT built in IM9b because no independent file maker exists to check it against (needs `pillow-heif` or another tool: a download, the author's word) | the author's yes to that download, or a consumer that sends HEIC or AVIF; a platform without a decoder (Linux, the browser edge) would then reopen a vendored one |

## 6. IM10, the vision harness's requests (taken 2026-12-17): where a pixel's centre is

**One convention for the plane.** An *image point* counts pixels from 1, and the centre of the k-th pixel is at k:
the first pixel covers 0.5 to 1.5. Every point stzImage takes or gives is an image point: `StzEngineImageAt`, the
boxes of the finders, the corners of a code, and the points the matrix calls take (`StzPerspectiveMatrix`,
`StzAffineMatrix`, `StzRotationMatrix`). The nine numbers of a matrix are in the engine's coordinates, where the first
pixel's centre is 0, as in OpenCV's warp (`engine/src/image_geom.zig`); the matrix calls make that shift themselves.
stzCanvas draws with the edges of its pixels at whole numbers, so a *canvas point* (x, y) is the image point
(x + 0.5, y + 0.5). `base/image/stzImagePoint.haro` names the move both ways: `StzImagePointFromCanvas` and
`StzCanvasPointFromImage`, the number's kind kept (an integer or a decimal gives an exact decimal, a float a float).
Guard: `base/test/image/image_point_narrated.haro`, 15 assertions; 7 faults planted in copies of the file, each caught.

**Measured 2026-12-20**, on the canvas's own render with no warp: six dots drawn at canvas points have the centre of
their pixels at x + 0.5, y + 0.5 to the hundredth, counted by threshold and by weight; a square drawn over canvas 20
to 60 covers pixels 21 to 60.

**What it explains.** The vision harness tied a skewed picture back to its board with four points and found every
dot within 1.12 pixels (its REQ-02, `probes/calibration/tie_picture.haro`, read at harness-vision `1a99689`). The
same tie, run again three ways (`base/test/image/tie_three_ways.haro`, on the two calls above):

| the tie | worst | mean |
|---|---|---|
| as the probe: canvas points used as image points, marker centres rounded to a whole pixel | 1.12 | 1.03 |
| the convention applied, marker centres rounded | 0.48 | 0.25 |
| the convention applied, marker centres exact | 0.12 | 0.08 |

Most of the 1.12 is the half pixel between the canvas and the image; up to 0.48 is the rounding of marker centres
given by hand; the warp itself is within 0.12, the resampling of a dot of radius 4 found by a threshold.

**The corners of a code (2026-12-21, HARNESS-CODES-CORNERCONVENTION-01).** The vision harness found `Codes()` giving
a QR's corners half a pixel past this convention, 16 corners of 16 on a picture with no skew
(`probes/calibration/codes_corners.haro`, harness-vision `3b88248`). The cause was two frames in one engine answer: a
QR's corners are quirc's, on pixel edges (the left edge of the first pixel is 0), and a 1D code's ends are sampled at
pixel centres (the centre of the first pixel is 0); the face added one pixel to both. It now adds half a pixel to a
QR's corners and one pixel to a 1D code's ends, so both are image points: a QR's corners are the outer corners of the
symbol, where the edges of its outermost modules meet, and a 1D code's ends are the outer edges of its first and last
bar. A QR whose pixels run from column 31 to 93 has its corners at x 30.5 and 93.5.

Measured on drawn codes, before and after: a QR with modules of 3, 4, 5 and 8 pixels, drawn from an even and an odd
place, put all 32 of its corner numbers 0.50 past the drawn edges before, and on them to the hundredth after; an EAN-8
with modules of 2, 3 and 4 pixels had its 12 end numbers on the edges to the hundredth before and after. Guard:
`base/test/image/image_codes_corners_narrated.haro`, 28 assertions (a QR made by segno 1.6.6, a library that is not
the reader); 5 faults planted in copies of the face, each caught.

On the harness's skewed board (`probes/calibration/tie_by_codes.haro`, read at harness-vision `3b88248`, run here
before and after on the same engine), the test dots as image points, the code centres half a pixel off before and
image points after:

| codes of | worst corner of all codes | worst error after the tie |
|---|---|---|
| 3 mm a module, before | 1.84 | 0.52 |
| 3 mm a module, after | 1.61 | 0.53 |
| 4 mm a module, before | 4.19 | 1.52 |
| 4 mm a module, after | 3.48 | 0.99 |

What remains is quirc's own geometry on a skewed code: its corners are whole pixels of the buffer it read (divided by
2 or 3 when an enlarged pass read the code), and the corner far from the three finder patterns is estimated. Corners
refined to a fraction of a pixel came on 2026-12-25, below.

**The picture of a difference (2026-12-22, the vision harness's REQ-05 item 4).** `stzImage.DifferenceWith` answers
four figures; three calls in `base/image/stzImageDifference.haro` answer the picture they are counted from:
`StzImageDifference(oA, oB)`, each channel |a - b| (OpenCV's `cv2.absdiff`); `StzImageLargestDifference(oA, oB)`, one
channel holding the largest channel difference at each pixel; and `StzImageChangeMask(oA, oB, nAtLeast)`, 255 where
that largest difference is at least the level, 0 elsewhere. The work is one engine operation,
`stzengineimagedifference` (engine `image_ops.zig` `difference`, and its Rust twin in `engine/rust/image`, so the
image library's move to Rust carries it). Two images of different sizes or channels are refused, and the refusal names
the call and says why.

Measured: on pixels written by hand every byte is the one worked out; on a board and the same board with a wire laid
on it (`_rig/oracle_difference.py`, OpenCV 5.0 and NumPy, pictures in `_oracle/`) the difference is `cv2.absdiff`'s,
the largest difference and the change mask at level 40 NumPy's, byte for byte; and the pictures give back
`DifferenceWith`'s four figures (the mask's 255s at level 1 are its pixels, the largest picture's top value its
largest, the mean of the difference's bytes and of their squares its mean and mean squared difference), which agree
with NumPy's to a billionth. On that board 19,034 pixels of 19,200 differ by the noise alone, and the change mask at
level 40 keeps the wire's 480. Guard: `base/test/image/image_difference_narrated.haro`, 27 assertions, green on the
Zig library and on the Rust one; 8 faults planted, 6 in the face and 2 in the Zig operation, each caught. The Rust
desk's frozen image guard reads 509 of 509 on the Rust library and the same 460 of 509 on the Zig as its stored Zig
run. Until the shared engine is built from stzlib 9880b3b8e or later, the three calls refuse by the native's name, and
the guard prints NOT RUN.

What a person sees: `base/test/image/_oracle/diff_sheet.png` -- the board, the board with the wire, the difference
brightened four times, and the change mask at level 40 -- drawn by the oracle script from the pictures the calls equal
byte for byte.

**Colour by pixel, in the space that matches the eye (REQ-04 items 1 and 2, taken 2026-12-22).** Two colours that a
person sees as close can be far apart in red, green and blue, and the reverse. Oklab is a colour space whose distances
follow the eye: L is the lightness (0 black, 1 white), a runs from green to red, b from blue to yellow; black to white
is 1.0, and about 0.02 is the figure usually quoted as just noticeable. `base/image/stzImageColor.haro` asks an image
about its colours there:

| call | answer |
|---|---|
| `StzImageOklab(oImage)` | the whole image converted: three grids, L, a and b |
| `StzImageColorDistance(oImage, colour)` | a grid: how far each pixel is from a colour |
| `StzImageColorDifference(oFirst, oSecond)` | a grid: how far apart two images of one size are at each pixel |
| `StzImageColorMask(oImage, colour, within)` | a mask: the pixels within a distance of a colour |
| `StzImageGridMask(oGrid, from, to)` | a mask: where any grid's value lies between two numbers, before any rounding |
| `StzImageMeanColor(oImage)`, `StzImageMeanColorIn(oImage, oMask)` | the pixels, their mean in Oklab, and that mean as a hex text |
| `StzImageMeanColorDistanceIn(oImage, oMask, colour)` | how far a region's mean is from a colour, taken before rounding |

There is one colour distance. It is the graphics plane's `color.zig`, and `engine/src/image_color.zig` calls it for each
pixel and writes no formula; the Rust twin takes `stz_gpu`'s `color.rs` by path in the same way. `color.zig` gained two
functions for this: `linearToOklab`, the conversion after its transfer curve, so that a picture reads the curve once for
each of the 256 channel values, and `oklabToRgb24`. A region's mean is the mean of L, of a and of b, never of the bytes:
it is the point nearest its pixels, by squared distance, in the space the distance is measured in. The name of a wire is
then `StzNearestColorName` on that mean, against the caller's own table (REQ-04 item 4, the graphics plane's).

Measured, on a board of six wires drawn with noise (`_rig/oracle_color.py`, NumPy, pictures in `_oracle/`): L, a, b and
both distances lie within 0.000112 of NumPy's at all 3,072 pixels. NumPy goes another way, through XYZ, by CSS Color 4's
matrix and Ottosson's two, and the two ways are themselves up to 0.000125 apart over 140,608 colours of sRGB, so the
guard's limit is 0.00015. A pixel's distance is `StzColorDistance` of its colour within 6e-17 on 439 pixels: one source,
compiled into two libraries, whose last digit may differ. The blue wire's pixels are 0.0080 from their blue on average
and their mean is 0.0005 from it, so the mean is what to name. On a second board, 3 per cent dimmer, the wire replaced
by a violet one takes no name and the five others keep theirs. These are drawn pictures: whether it holds under a
factory's lamp is question Q2 of the harness's own bench. Guard: `base/test/image/image_color_narrated.haro`, 40
assertions, green on the Zig library and on the Rust one, with the same text; 15 faults planted, 10 in the face and 5
in the Zig operation, each caught. The Rust desk's frozen image guard reads 509 of 509 on the Rust library and 460 of
509 on the Zig, as before. On a picture of 12 million pixels the distance to a colour takes 0.26 s, the distance
between two pictures 0.49 s and a mean 0.24 s, in Zig and in Rust alike. Until the shared engine carries the five
names (stzlib 0ac793ff3 on), the calls refuse by the native's name and the guard prints NOT RUN.

What a person sees: `base/test/image/_oracle/color_sheet.png` -- the board, the other board, the distance to the blue
(dark is near), the pixels within 0.1 of it, and the distance between the two boards brightened three times -- drawn by
the oracle script from NumPy's numbers.

### Camera frames (REQ-01 items 1, 2, 3 and 6; 2026-12-23)

`engine/src/camera.zig` (its own library, `stz_camera`, as sound devices and voices have theirs) and
`base/image/stzCamera.haro`. Media Foundation on Windows, V4L2 on Linux, nothing vendored. A frame is a `stzImage`.

- **The newest frame.** One thread reads the camera without stopping and keeps the last frame only: a camera nobody reads
  hands over old frames first. `FramesMissed` counts what nobody took.
- **The time** is the camera's own stamp, moved to microseconds since 1970 by reading both clocks together; where a
  driver gives none it is the moment of arrival, and `IsTimedAtCapture` says which.
- **Settings** have one unit on both systems: exposure in seconds, white balance in kelvins, gain and focus in the
  camera's own numbers. `Lock` answers what the camera holds then: Windows takes an exposure as a power of two, so 1/60 s
  becomes 1/64 s.
- **Recorded and replayed**: PNG files and a list with each frame's time, number and SHA-256. `stzCameraReplay` answers
  `NextFrame` as a camera does, and refuses a picture that was changed.
- **The test camera** draws its frames (its settings show in their gray, its number in 16 squares), so all of this runs
  with no camera. Building a `stzCamera` turns nothing on; `TurnOn` does, and writes `camera.opened` in the security ledger.

Guard: `base/test/image/camera_narrated.haro`, 55 assertions on the test camera; 25 faults planted in the classes and 6 in
the engine, each caught. The engine's own four tests pass on Windows and on Linux.
**On a real camera** (2026-12-23, an ASUS FHD webcam, 1280 by 720 at 30 frames a second; `base/test/image/camera_live.haro`,
started with the Principal's yes): the frames are upright, their colours right (the Principal, on one of them), and carry the camera's own stamp, and one reached the program 49 ms
after it. Exposure and gain were locked at every value asked, and the picture darkens step by step from 1/2 s to 1/64 s, where
this dim room is black. Two things it taught:

- The first run never came back at its end. The thread that reads the camera now gives it back by itself, and `TurnOff`
  waits three seconds at most, then raises; a test holds a camera that never answers. The second run turned the camera
  off, on and off again.
- While the camera adjusts its exposure it still reports 1/64 s, and its picture is as bright as one locked between 1/4
  and 1/2 s. The value of a setting that is not locked may be old, and `Setting` says so.

Not explained: locked at 1 s the picture was darker than at 1/2 s. V4L2 has read no camera: the Linux here has none.

**The corners of a code to a fraction of a pixel, and the tie (2026-12-25).** quirc answers a corner in whole pixels, and
guesses the fourth. A decoded code says which of its squares are dark, so the engine now looks for the border between
every dark and light neighbour, where the brightness crosses half way, and fits one perspective to all of them
(`engine/src/code_fit.zig`, and its Rust twin `codefit.rs`). Ink that spreads, or a camera's gamma, moves every border the
same way: that one distance is fitted too. A border that disagrees (a finger, a scratch) loses its weight. When the borders
do not agree on a place, the corners stay quirc's.

`Codes()` gives two more facts for each code: `:error`, the standard error of the least certain corner in pixels (-1: not
fitted), and `:borders`, how many it rests on. Drawn codes with corners known exactly, 12 cases of 10 (squares of 4 to 8
pixels, skewed, blurred, noisy; numpy and segno 1.6.6):

| the worst corner of a code | mean of a case | the worst case of all |
|---|---|---|
| quirc's | 0.9 to 2.1 px | 3.1 px |
| fitted | 0.010 to 0.074 px | 0.095 px |

The error it says for itself is one to two times smaller than its worst corner. A code takes 2 to 9 ms more.

`stzImageTie` (`base/image/stzImageTie.haro`) ties a picture to a flat board by the codes on it: `TieTo`, then `ToBoard` and
`ToImage` for a point, `Flattened` for the board seen straight on. All corners read go into one least-squares fit, so
three codes tie a picture, and one does. **The error at a marker is measured by the others** (`ErrorAt`): the picture is
tied without it and its corners placed by that tie, since a fit always agrees with the points it was made from. With one
marker it is said to be unknown, and with one or two others it says far more than the tie is off, since they check it from
afar (58 mm said for 0.2 mm true, on two small codes). `Suspect` names the marker that has moved, from three markers on, and `ShiftFrom` says in
pixels how far the camera moved since an earlier tie.

Guard: `base/test/image/image_tie_narrated.haro`, 47 assertions, on pictures drawn from a known perspective
(`_rig/make_tie_pictures.py`). On a board of 400 by 240 mm in a picture of 960 by 600, the farthest of 45 places is
0.008 mm off, and 0.006 with one code hidden; a marker stuck 3 mm aside is named; a camera moved by 3.16 pixels is measured
at 3.14. On the harness's own board (`tie_by_codes.haro`, a copy
run at `43a3ab0`), the worst corner went from 1.61 to 0.04 pixels with codes of 3 mm a module and from 3.48 to 0.04 with
4 mm, and the six test places are within 0.02 mm; with one code half covered, where four centres could not tie the picture,
three codes tie it within 0.05 mm. These pictures have no lens: a real one bends the board, which is the next item. 21 faults planted in the class
and 6 in the reader, each caught.

**A picture that stopped the process (HARNESS-CODES-WHOLEPICTURE-01).** The vision harness had seen `Codes()` stop haro on
one whole picture and read it in quarters. Three finder patterns of three different codes can stand as those of one far
larger code; quirc keeps such a grid without its squares, and our two callers then asked `quirc_flip` to mirror it, which
wrote past its buffer. Any picture could do that. Both callers now drop a size no QR has, and three finder patterns alone
are the check (`image_guard.haro`). quirc is 16 commits newer (92ebeb543), for its bound on a search that a crafted picture
could make almost endless.

**A lens that bends (REQ-02 item 2; 2026-12-25).** `stzImageLens` measures how a camera's lens bends its pictures, from
pictures of a flat sheet of QR codes, and removes it. The measurement and the straightening are the engine's (`lens.zig` and
its Rust twin `lens.rs`).

- *The model* is OpenCV's five numbers k1, k2, p1, p2, k3 about a centre. Fewer were tried on simulated corners first: without
  p1 and p2, a centre alone leaves 0.3 to 0.5 pixels at worst where the seven leave 0.03.
- *The fit* gives each picture a perspective of its own and all pictures one lens. It asks for neither the camera's focal
  length nor its place, so one picture is enough to measure and two to check.
- *The corners* are found through the lens. A code's own sides are curves in a bent picture, so a perspective fitted to them
  pushes its corners outwards, by up to 1.3 pixels here. Reading the codes again in a straightened picture lost up to half of
  them; the borders are now fitted on the picture's own pixels, each looked for where the lens puts it, three rounds.
- *How good a lens is* is said by the other pictures: each is judged by the lens measured without it.

On pictures drawn by OpenCV (`_rig/make_lens_pictures.py`), whose lens moves a corner by up to 218 pixels, the bend that is
left is 0.10 pixels at worst over the whole picture. A place on a board is 7.5 mm off without the lens and 0.03 mm off
through it (`stzImageTie.TieThrough`). The same edge, straightened by OpenCV with the true lens and by ours with the measured
one, agrees to 0.01 pixels. These pictures are drawn, not taken: no camera's picture has been through it yet.

**A crowded picture (found by the sheet).** quirc keeps 32 finder patterns of a picture, those of about ten codes, and is
silent about the rest: `Codes()` read 8 of the sheet's 40. When quirc is full (`src/quirc_full.c` asks it), the codes found are
painted over with the light around their squares and the rest is read again, then in overlapping halves. And two labels of
one text side by side were taken for one label read twice; they are now two.

**Line thinning, and the line as a curve (REQ-05 item 5; 2026-12-25).** `base/image/stzImageCurve.haro`: `StzImageThinned`
is the shape as lines one pixel wide, `StzImageCurves` the same lines as `stzImageCurve` objects. The work is the engine's
(`thin.zig` and its Rust twin `thin.rs`, the same to the last digit).

- *Thinning* is Guo and Hall's, in two half steps. It is scikit-image's `morphology.thin` pixel for pixel, on 13 random shapes.
- *A thinned line is a staircase*, up to a pixel off the wire's middle. So each place of a curve is moved to the middle of
  the shape, measured across the line between pixels, and the places are averaged over a few neighbours, which
  draws a tight bend inwards (0.2 pixels at a radius of 22). It gives the width there too.
- *Where lines cross*, the thinned lines are pulled together and say nothing of the wires. That stretch is left out, up to
  where the lines are clear of each other, and each line goes on into the one that makes it turn the least; a smooth curve
  fills the gap. Two wires that cross at a small angle share one line for a while, and are parted by the same rule,
  down to about 12 degrees for wires 11 pixels wide.
- *An end* is half a width inside the shape's own end, the centre of a round tip. A mask of 0 and 255 has no half tones, so
  an end is right to about a pixel there.

On drawn wires of known middle, 3 to 20 pixels wide: a wire alone or a ring is at most 0.3 pixels off its middle, its length
right to 1 in 1,000. Where three cross, up to 0.7 pixels for wires of 11 and 1.7 for wires of 20; a small ring that a wire crosses twice at a slant, 0.9. A picture of 640 by 480
takes 2 to 8 ms; pure noise of 1500 by 1000, 0.2 s.

**A curve against a planned path (item 6)** needed nothing new. `OnBoard` gives the curve in millimetres through a
`stzImageTie`, and that is an observation of `stzHarnessDeviation`. The guard goes the whole way: two pictures of a board
seen aslant, `StzImageChangeMask` between them, the curve, the tie, the plan. The wire is 0.1 mm off on average and 1.0 at
worst, and its detour is reported as on paper. These pictures are drawn, not taken.

Guard: `base/test/image/image_curves_narrated.haro` (54 assertions; pictures by `_rig/make_curve_pictures.py`).

**The rest of IM10, in order:** Code 39, then Data Matrix. Code 39 and Data Matrix leave the deferred table of section 5: the vision harness is the
consumer its trigger names.
