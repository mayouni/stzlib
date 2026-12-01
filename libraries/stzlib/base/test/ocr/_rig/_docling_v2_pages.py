# _docling_v2_pages.py <packages dir> <model dir> <out dir> <page.png> ... -- the reference run of Granite Docling V2
# (RADAR-DOCLINGV2-01 a) on rendered pages, by the path its model card gives: the page image and the prompt <doclang>,
# the model's density router choosing 64 or 256 tokens a tile, greedy decoding. On a machine with no CUDA device the
# weights run as float32 on the processor.
#
#   <packages dir>   a folder holding transformers 5.23.0 or later, put first on the import path (the card's minimum)
#   <model dir>      the model's files, as downloaded from its repository at a pinned revision
#   <out dir>        receives <page>.doclang.txt (the model's markup, untouched) and times.tsv (page, tokens a tile,
#                    tokens in, tokens out, seconds); _doclang_text.py then writes each page's text
#
# DOCLING_TOKENS_A_TILE=64 or 256 in the environment takes the choice from the router and gives it to the caller (the
# card: "To force a route").
#
# Run it with the interpreter's isolated mode (python -I): nothing is imported from the model's folder.
import os, sys, time, pathlib
sys.path.insert(0, sys.argv[1])
import torch
from PIL import Image
from transformers import AutoModelForImageTextToText, AutoProcessor
import transformers

model_dir, out = sys.argv[2], pathlib.Path(sys.argv[3])
out.mkdir(parents=True, exist_ok=True)
t0 = time.perf_counter()
processor = AutoProcessor.from_pretrained(model_dir, local_files_only=True)
model = AutoModelForImageTextToText.from_pretrained(model_dir, dtype=torch.float32, local_files_only=True)
model.eval()
print("transformers", transformers.__version__, "torch", torch.__version__, "threads", torch.get_num_threads(),
      "loaded in", round(time.perf_counter() - t0, 1), "s", flush=True)

forced = os.environ.get("DOCLING_TOKENS_A_TILE", "")
rows = ["page\ttokens a tile\ttokens in\ttokens out\tseconds"]
for png in sys.argv[4:]:
    image = Image.open(png).convert("RGB")
    messages = [{"role": "user", "content": [{"type": "image", "image": image}, {"type": "text", "text": "<doclang>"}]}]

    def prepare(fine_route=False):
        return processor.apply_chat_template(
            messages, add_generation_prompt=True, tokenize=True, return_dict=True, return_tensors="pt",
            processor_kwargs={"fine_route": fine_route},
        ).to(model.device, dtype=torch.float32)

    t = time.perf_counter()
    with torch.inference_mode():
        inputs = prepare()
        fine = bool(model.model.predict_fine_route(inputs["pixel_values"], inputs["pixel_attention_mask"])[0])
        if forced in ("64", "256"):
            fine = forced == "256"
        if fine:
            inputs = prepare(fine_route=True)
        output = model.generate(**inputs, max_new_tokens=8192, do_sample=False)
    s = time.perf_counter() - t
    n_in = inputs["input_ids"].shape[1]
    doclang = processor.decode(output[0, n_in:], skip_special_tokens=False)
    doclang = doclang.removesuffix(processor.tokenizer.eos_token)
    stem = pathlib.Path(png).stem
    (out / (stem + ".doclang.txt")).write_text(doclang, encoding="utf-8", newline="\n")
    row = f"{stem}\t{'256' if fine else '64'}\t{n_in}\t{output.shape[1] - n_in}\t{s:.1f}"
    rows.append(row)
    print(row, flush=True)
(out / "times.tsv").write_text("\n".join(rows) + "\n", encoding="utf-8", newline="\n")
