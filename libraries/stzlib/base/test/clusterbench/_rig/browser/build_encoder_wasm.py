"""The engine's own encoder, built for a browser's target (AICHA-ATELIER-SLM-01, 2026-12-04).

    python -I build_encoder_wasm.py <stzlib engine folder> <empty output folder>
    cd <output folder> ; node run.mjs <embed|rerank> models/<model .gguf> <set .tsv>

Builds encoder.wasm: engine/src/neural_embed.zig (the sentence encoder and the reranker, over the vendored ggml) with
the driver main.zig, for wasm32-wasi with 128-bit SIMD, by Zig's own C and C++ compiler. Nothing is installed and the
engine's tree is not changed: what the target needs differently is done on copies, in the output folder. The models
go in <output folder>/models with a SHA256SUMS beside them, as the engine's model door asks.

Four things differ from the engine's build for a computer, each a fact for whoever builds the engine for a browser:

  1. one thread.          neural_embed.zig plans its graphs on 4 threads; a plain page has one. A copy plans on 1.
  2. no backend registry. ggml-backend-reg.cpp searches folders for plug-ins (std::filesystem's directory_iterator and
                          current_path, which this target's C++ library does not have). The encoder computes through
                          ggml's processor backend directly, so the file is left out.
  3. plain kernels for quantized weights.  The vendored tree keeps ggml-cpu/arch/x86 only; upstream's SIMD kernels for
                          4-bit and 8-bit weights on this target were pruned. quants.c and repack.cpp are compiled with
                          GGML_CPU_GENERIC, so those products run without SIMD: the times measured are an upper bound.
  4. stand-ins (stubs.c). A C++ throw ends the program (the target's runtime has no exceptions); the locks do nothing
                          (one thread); no thread is created; the engine's hook toward a graphics processor answers no.

The files are compiled one at a time: this machine does not take a parallel build.
"""
import pathlib
import shutil
import subprocess
import sys

engine = pathlib.Path(sys.argv[1]).resolve()
out = pathlib.Path(sys.argv[2]).resolve()
here = pathlib.Path(__file__).resolve().parent
g = engine / "vendor" / "ggml"
out.mkdir(parents=True, exist_ok=True)
(out / "obj").mkdir(exist_ok=True)

for name in ("model_digest.zig", "gguf_read.zig"):
    shutil.copy(engine / "src" / name, out / name)
src = (engine / "src" / "neural_embed.zig").read_text(encoding="utf-8")
assert src.count("c.ggml_graph_plan(graph, 4, null)") == 3, "the encoder's thread plans moved: read neural_embed.zig again"
(out / "neural_embed.zig").write_text(src.replace("c.ggml_graph_plan(graph, 4, null)", "c.ggml_graph_plan(graph, 1, null)"),
                                      encoding="utf-8", newline="\n")
for name in ("main.zig", "stubs.c", "run.mjs"):
    shutil.copy(here / name, out / name)

INC = ["-I" + str(g / "include"), "-I" + str(g / "src"), "-I" + str(g / "src" / "ggml-cpu")]
DEF = ['-DGGML_VERSION="0.0.0-stz"', '-DGGML_COMMIT="stz"', "-DGGML_USE_CPU", "-DGGML_SCHED_MAX_COPIES=4", "-DNDEBUG",
       "-D_WASI_EMULATED_SIGNAL", "-D_WASI_EMULATED_PROCESS_CLOCKS", "-D_WASI_EMULATED_MMAN"]
C = ["src/ggml.c", "src/ggml-alloc.c", "src/ggml-quants.c", "src/ggml-cpu/quants.c", "src/ggml-cpu/ggml-cpu.c"]
CXX = ["src/ggml.cpp", "src/ggml-threading.cpp", "src/ggml-backend.cpp", "src/ggml-backend-meta.cpp",
       "src/ggml-backend-dl.cpp", "src/gguf.cpp", "src/ggml-cpu/ggml-cpu.cpp", "src/ggml-cpu/ops.cpp",
       "src/ggml-cpu/vec.cpp", "src/ggml-cpu/binary-ops.cpp", "src/ggml-cpu/unary-ops.cpp", "src/ggml-cpu/traits.cpp",
       "src/ggml-cpu/repack.cpp", "src/ggml-cpu/tiled/tiled.cpp", "src/ggml-cpu/tiled/tiled-kernel.cpp"]
GENERIC = {"src/ggml-cpu/quants.c", "src/ggml-cpu/repack.cpp"}

objects = []
for f in C + CXX:
    o = out / "obj" / (f.replace("/", "_") + ".o")
    cmd = ["zig", "c++" if f.endswith(".cpp") else "cc", "-target", "wasm32-wasi", "-msimd128", "-O2"]
    if f.endswith(".cpp"):
        cmd.append("-std=c++17")
    cmd += INC + DEF + (["-DGGML_CPU_GENERIC"] if f in GENERIC else []) + ["-c", str(g / f), "-o", str(o)]
    subprocess.run(cmd, check=True)
    objects.append(str(o))
stubs = out / "obj" / "stubs.o"
subprocess.run(["zig", "cc", "-target", "wasm32-wasi", "-O2", "-c", str(out / "stubs.c"), "-o", str(stubs)], check=True)
subprocess.run(["zig", "build-exe", "main.zig", "-target", "wasm32-wasi", "-mcpu=generic+simd128", "-O", "ReleaseFast",
                "-lc", "-lc++"] + INC + ["-lwasi-emulated-signal", "-lwasi-emulated-process-clocks", "-lwasi-emulated-mman"]
               + objects + [str(stubs), "-femit-bin=encoder.wasm"], check=True, cwd=out)
print("built", out / "encoder.wasm", (out / "encoder.wasm").stat().st_size, "bytes;", len(objects), "ggml sources")
