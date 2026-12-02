"""Write a GGUF whose fused Qwen3.5 linear-attention weights are split in two (RADAR-OCRREFERENCE-01, 2026-12-02).

    python -I _rig/_gguf_split_fused.py <in.gguf> <out.gguf>

OCRia-1's published Ollama package stores, in each linear-attention layer, the matmul weights that read the same input
fused: `attn_qkv_gate` ([q k v | z]) and `ssm_beta_alpha` ([beta | alpha]). llama.cpp b12283 reads that fused form for
its qwen4exp architecture only ("the merged [a | b] weight the converter writes", src/models/qwen4exp.cpp) and needs
`attn_qkv` + `attn_gate` and `ssm_beta` + `ssm_alpha` for qwen35. A weight's output rows are whole rows of its quantized
blocks, so the split is a slice of bytes: no value changes. z has value_dim rows (the input of ssm_out); beta and alpha
have half the rows each. Every other byte of the file is copied as it is.
"""
import struct
import sys

src, dst = sys.argv[1:3]
f = open(src, "rb")


def rd(fmt):
    return struct.unpack("<" + fmt, f.read(struct.calcsize("<" + fmt)))[0]


def rstr():
    n = rd("Q")
    return f.read(n)


SCALAR = {0: 1, 1: 1, 2: 2, 3: 2, 4: 4, 5: 4, 6: 4, 7: 1, 10: 8, 11: 8, 12: 8}


def skip_value(t):
    if t == 8:
        rstr()
    elif t == 9:
        et = rd("I")
        n = rd("Q")
        if et in (8, 9):
            for _ in range(n):
                skip_value(et)
        else:
            f.read(SCALAR[et] * n)
    else:
        f.read(SCALAR[t])


assert f.read(4) == b"GGUF"
version = rd("I")
n_t = rd("Q")
n_kv = rd("Q")
kv_start = f.tell()
align = 32
for _ in range(n_kv):
    key = rstr()
    t = rd("I")
    if key == b"general.alignment" and t == 4:
        align = rd("I")
    else:
        skip_value(t)
kv_end = f.tell()
infos = []
for _ in range(n_t):
    name = rstr()
    nd = rd("I")
    dims = [rd("Q") for _ in range(nd)]
    typ = rd("I")
    off = rd("Q")
    infos.append([name, dims, typ, off])
head_end = f.tell()
data0 = (head_end + align - 1) // align * align
f.seek(0, 2)
total = f.tell()
order = sorted(range(n_t), key=lambda i: infos[i][3])
size = {}
for k, i in enumerate(order):
    nxt = infos[order[k + 1]][3] if k + 1 < n_t else total - data0
    size[i] = nxt - infos[i][3]

value_dim = None
for name, dims, typ, off in infos:
    if name.endswith(b".ssm_out.weight"):
        value_dim = dims[0]
        break
assert value_dim

# the new tensor list: (name, dims, type, source offset, byte count)
out = []
n_split = 0
for i, (name, dims, typ, off) in enumerate(infos):
    rows = dims[1] if len(dims) == 2 else None
    if name.endswith(b".attn_qkv_gate.weight") or name.endswith(b".ssm_beta_alpha.weight"):
        rb = size[i] // rows
        assert rb * rows <= size[i]
        if b"attn_qkv_gate" in name:
            n_b = value_dim
            na, nb = name.replace(b"attn_qkv_gate", b"attn_qkv"), name.replace(b"attn_qkv_gate", b"attn_gate")
        else:
            n_b = rows // 2
            na, nb = name.replace(b"ssm_beta_alpha", b"ssm_beta"), name.replace(b"ssm_beta_alpha", b"ssm_alpha")
        n_a = rows - n_b
        out.append((na, [dims[0], n_a], typ, off, rb * n_a))
        out.append((nb, [dims[0], n_b], typ, off + rb * n_a, rb * n_b))
        n_split += 1
    else:
        out.append((name, dims, typ, off, size[i]))

g = open(dst, "wb")
g.write(b"GGUF" + struct.pack("<IQQ", version, len(out), n_kv))
f.seek(kv_start)
g.write(f.read(kv_end - kv_start))
new_off = []
o = 0
for name, dims, typ, _, nbytes in out:
    new_off.append(o)
    o = (o + nbytes + align - 1) // align * align
for (name, dims, typ, _, _), no in zip(out, new_off):
    g.write(struct.pack("<Q", len(name)) + name + struct.pack("<I", len(dims)))
    for d in dims:
        g.write(struct.pack("<Q", d))
    g.write(struct.pack("<IQ", typ, no))
pos = g.tell()
g.write(b"\0" * ((pos + align - 1) // align * align - pos))
base = g.tell()
for (name, dims, typ, soff, nbytes), no in zip(out, new_off):
    cur = g.tell() - base
    g.write(b"\0" * (no - cur))
    f.seek(data0 + soff)
    left = nbytes
    while left:
        chunk = f.read(min(left, 1 << 24))
        g.write(chunk)
        left -= len(chunk)
g.close()
print("tensors %d -> %d, %d fused weights split; value_dim %d; alignment %d" % (n_t, len(out), n_split, value_dim, align))
