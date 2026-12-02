"""OCRia-1 on the :ocr golden pages, as an evaluation reference only (RADAR-OCRREFERENCE-01, 2026-12-02).

    python -I _rig/_ocria_pages.py <llama-mtmd-cli> <model gguf> <mmproj gguf> <system prompt file> <out dir> <page.png> ...

OCRia-1 is LlamaIndex's page reader (a Qwen3.5 4B fine-tune). Its licence allows evaluating and benchmarking it and
publishing the results; nothing Softanza ships calls it. It runs here on llama.cpp's multimodal command line, built
from source (base/test/clusterbench/_rig/llamacpp), with the files of its published Ollama package: the weights at
8 bits, the image projector, and the package's own system prompt and parameters (temperature 0). The package says its
thinking mode must be off; the command line has no switch for it, so the model's chat template is given with the
ending the template writes when thinking is off (an empty <think></think>).

For each page: <page>.md, the answer untouched; <page>.txt, its text one element a line (tags and Markdown marks
taken off, each table cell its own line); and a line of times.tsv: page, seconds, answer characters.
"""
import html
import os
import re
import subprocess
import sys
import time

cli, model, mmproj, sysfile, out = sys.argv[1:6]
pages = sys.argv[6:]
system = open(sysfile, encoding="utf-8").read().strip()
TEMPLATE = ("{%- for message in messages -%}"
            "{{- '<|im_start|>' + message.role + '\\n' + message.content + '<|im_end|>\\n' -}}"
            "{%- endfor -%}"
            "{%- if add_generation_prompt -%}{{- '<|im_start|>assistant\\n<think>\\n\\n</think>\\n\\n' -}}{%- endif -%}")
os.makedirs(out, exist_ok=True)


def text_of(md):
    """the answer's text, one element a line"""
    m = re.search(r"```markdown\s*\n(.*?)(```\s*$|\Z)", md, re.S)
    body = m.group(1) if m else md
    body = re.sub(r"</?(td|th)[^>]*>", "\n", body)
    body = re.sub(r"<br\s*/?>|</?(tr|table|thead|tbody|p|div|li|ul|ol)[^>]*>", "\n", body)
    body = re.sub(r"<[^>]+>", "", body)
    body = html.unescape(body)
    lines = []
    for ln in body.splitlines():
        ln = re.sub(r"^\s*(#+|>|\\\*|\*|-|\d+[.)])\s+", "", ln)
        ln = ln.replace("**", "").replace("~~", "").replace("\\*", "*").replace("`", "")
        ln = re.sub(r"(?<![\w*])\*(?=\S)(.+?)(?<=\S)\*(?![\w*])", r"\1", ln)
        ln = ln.replace("$", "").strip()
        if ln and not re.fullmatch(r"[-|: ]+", ln):
            lines.append(ln)
    return "\n".join(lines) + "\n"


rows = []
for png in pages:
    name = os.path.splitext(os.path.basename(png))[0]
    cmd = [cli, "-m", model, "--mmproj", mmproj, "--image", png, "-sys", system, "-p", "Transcribe this page.",
           "--jinja", "--chat-template", TEMPLATE, "--temp", "0", "-n", "6144", "-c", "16384", "-t", "8"]
    t0 = time.time()
    r = subprocess.run(cmd, capture_output=True)
    sec = time.time() - t0
    answer = r.stdout.decode("utf-8", "replace")
    open(os.path.join(out, name + ".md"), "w", encoding="utf-8", newline="\n").write(answer)
    open(os.path.join(out, name + ".txt"), "w", encoding="utf-8", newline="\n").write(text_of(answer))
    if r.returncode != 0:
        open(os.path.join(out, name + ".err.txt"), "w", encoding="utf-8").write(r.stderr.decode("utf-8", "replace")[-4000:])
    rows.append("%s\t%.1f\t%d\t%d" % (name, sec, len(answer), r.returncode))
    print(rows[-1], flush=True)
open(os.path.join(out, "times.tsv"), "a", encoding="utf-8", newline="\n").write("\n".join(rows) + "\n")
