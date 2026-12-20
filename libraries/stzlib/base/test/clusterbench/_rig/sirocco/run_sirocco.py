"""RADAR-SIROCCO-01: Sirocco-ASR-v1 hears the 15 FLEURS Arabic (ar_eg) recordings Voxtral heard (stzlib 7e5137e39).

    <python> -I run_sirocco.py <model folder> <recordings folder> <out .tsv> [float32|bfloat16] [digits]

The model folder is ai71/Sirocco-ASR-v1 at revision c3abe7b714b0ae525bee8271d4f779ea961924e6 (CC BY-NC 4.0: research
use only). Its model class is imported as hybrid_reviewed.py, placed beside this script: the folder's own
modeling_hybrid.py, read line by line on 2026-12-19 and copied unchanged (SHA-256 198682e3...6991fe), so nothing runs
from the download folder and no trust_remote_code is used. That file is the model's and is not kept here.

Python packages: torch 2.14.1 (CPU), transformers 5.20.2, numpy, and librosa 1.1.0 (the feature extractor builds its
mel filters with it) with its dependencies at pinned versions, appended from a "site" folder beside this script.
WAVs are read here (16-bit PCM or 32-bit float) and passed as arrays. Decoding: the model card's settings, and with
"digits" its own switch that writes numbers as digits. Four threads. float32 on CPU is loaded in the stored bfloat16
and converted tensor by tensor (loading straight into float32 passed 11 GB). bfloat16 on this CPU took 196 s for an
8 s recording against 13.6 s in float32.
"""
import os, sys, struct, time
_here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, _here)
sys.path.append(os.path.join(_here, "site"))  # librosa and its 16 dependencies, pinned (../_wti_dl_librosa.SHA256SUMS)
sys.stdout.reconfigure(encoding="utf-8")
import numpy as np
import torch
from hybrid_reviewed import HybridAsrForConditionalGeneration
from transformers import AutoProcessor

RECS = ["10019390257075855641", "10035416633083120372", "10080665469720750912", "1021284281927612037",
        "10219273669592698682", "10223562251993082117", "10340788584398631536", "1035166469684084794",
        "10361044285640817256", "10366294495925707527", "10372562911047932559", "10394942145902478734",
        "10427622000895658817", "10459237854135592487", "10482686991657251883"]


def read_wav(path):
    b = open(path, "rb").read()
    assert b[:4] == b"RIFF" and b[8:12] == b"WAVE"
    i, fmt, data = 12, None, None
    while i + 8 <= len(b):
        cid, n = b[i:i + 4], struct.unpack("<I", b[i + 4:i + 8])[0]
        if cid == b"fmt ":
            fmt = struct.unpack("<HHIIHH", b[i + 8:i + 24])
        elif cid == b"data":
            data = b[i + 8:i + 8 + n]
        i += 8 + n + (n & 1)
    tag, ch, sr, _, _, bits = fmt
    a = np.frombuffer(data, dtype=np.float32) if tag == 3 else np.frombuffer(data, dtype=np.int16).astype(np.float32) / 32768.0
    a = a.reshape(-1, ch).mean(axis=1)
    return {"array": np.ascontiguousarray(a, dtype=np.float32), "sampling_rate": sr}


model_dir, rec_dir, out_path = sys.argv[1:4]
dtype = torch.float32 if (len(sys.argv) < 5 or sys.argv[4] == "float32") else torch.bfloat16
torch.set_num_threads(4)
t0 = time.time()
proc = AutoProcessor.from_pretrained(model_dir, local_files_only=True)
# loaded in the stored bfloat16, then converted one tensor at a time: loading straight into float32 holds both copies
# (11,018 MB at the cap, 2026-12-19 23:11) where this path holds about one
model = HybridAsrForConditionalGeneration.from_pretrained(model_dir, dtype=torch.bfloat16, local_files_only=True).eval()
if dtype == torch.float32:
    for prm in model.parameters():
        prm.data = prm.data.float()
    for buf_owner in model.modules():
        for k, b in list(buf_owner._buffers.items()):
            if b is not None and b.is_floating_point():
                buf_owner._buffers[k] = b.float()
model._hybrid_processor = proc
print("loaded in %.1f s, dtype %s" % (time.time() - t0, dtype), flush=True)
lines, times = [], ["recording\taudio s\tseconds"]
for r in RECS:
    a = read_wav(os.path.join(rec_dir, r + ".wav"))
    t = time.time()
    text = model.transcribe(a, processor=proc, digits=("digits" in sys.argv[5:]))
    dt = time.time() - t
    text = " ".join(text.split())
    lines.append("fleurs/ar_eg/%s.wav\t%s" % (r, text))
    times.append("%s\t%.2f\t%.2f" % (r, len(a["array"]) / a["sampling_rate"], dt))
    print("%s %.1f s: %s" % (r, dt, text), flush=True)
open(out_path, "w", encoding="utf-8", newline="\n").write("\n".join(lines) + "\n")
open(out_path.replace(".tsv", "_times.tsv"), "w", encoding="utf-8", newline="\n").write("\n".join(times) + "\n")
print("total %.1f s for the 15 recordings" % sum(float(x.split("\t")[2]) for x in times[1:]))
