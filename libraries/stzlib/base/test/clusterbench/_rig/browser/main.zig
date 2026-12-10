// AICHA-ATELIER-SLM-01, the browser probe: the engine's own encoder (neural_embed.zig over ggml), built for wasm32-wasi,
// names the choice of each line of a set as _rig/name_the_line.haro does natively. One thread.
//   <kind: embed | rerank> <model .gguf> <set .tsv>
const std = @import("std");
const emb = @import("neural_embed.zig");

var g_vec: [2048]f32 = undefined;

fn vectorOf(text: []const u8, out: []f32) usize {
    const dim: usize = @intCast(emb.neural_embed_text(text.ptr, text.len));
    var i: usize = 0;
    while (i < dim and i < out.len) : (i += 1) out[i] = @floatCast(emb.neural_embed_at(@intCast(i)));
    return dim;
}

pub fn main() !void {
    const gpa = std.heap.c_allocator;
    const args = try std.process.argsAlloc(gpa);
    if (args.len < 4) return;
    const rerank = std.mem.eql(u8, args[1], "rerank");
    const t0 = std.time.milliTimestamp();
    const mz = try gpa.dupeZ(u8, args[2]);
    if (emb.neural_model_load(mz.ptr) == 0) {
        std.debug.print("the model load was refused, status {d}\n", .{emb.neural_model_load_status()});
        return;
    }
    const load_ms = std.time.milliTimestamp() - t0;
    const data = try std.fs.cwd().readFileAlloc(gpa, args[3], 1 << 20);
    var lines = std.mem.splitScalar(u8, data, '\n');
    _ = lines.next();
    var times: [128]i64 = undefined;
    var n: usize = 0;
    var line_vec: [2048]f32 = undefined;
    while (lines.next()) |raw| {
        const line = std.mem.trimRight(u8, raw, "\r");
        if (line.len == 0) continue;
        var cells = std.mem.splitScalar(u8, line, '\t');
        const id = cells.next() orelse continue;
        const want = cells.next() orelse continue;
        const said = cells.next() orelse continue;
        const choices = cells.next() orelse continue;
        const t1 = std.time.milliTimestamp();
        var best: usize = 0;
        var best_score: f64 = -1.0e30;
        var k: usize = 0;
        var dim: usize = 0;
        if (!rerank) dim = vectorOf(said, &line_vec);
        var it = std.mem.splitSequence(u8, choices, " | ");
        while (it.next()) |ch| {
            k += 1;
            var score: f64 = 0;
            if (rerank) {
                score = emb.neural_rerank(said.ptr, said.len, ch.ptr, ch.len);
            } else {
                _ = vectorOf(ch, &g_vec);
                var dot: f64 = 0;
                var na: f64 = 0;
                var nb: f64 = 0;
                var i: usize = 0;
                while (i < dim) : (i += 1) {
                    dot += @as(f64, line_vec[i]) * g_vec[i];
                    na += @as(f64, line_vec[i]) * line_vec[i];
                    nb += @as(f64, g_vec[i]) * g_vec[i];
                }
                score = if (na > 0 and nb > 0) dot / @sqrt(na * nb) else 0;
            }
            if (score > best_score) {
                best_score = score;
                best = k;
            }
        }
        const ms = std.time.milliTimestamp() - t1;
        if (n < times.len) {
            times[n] = ms;
            n += 1;
        }
        std.debug.print("{s}\t{s}\t{c}\t{d}\n", .{ id, want, "ABCDEFGHIJKLMNOPQRST"[best - 1], ms });
    }
    std.mem.sort(i64, times[0..n], {}, std.sort.asc(i64));
    std.debug.print("lines {d}; time a line: median {d} ms; model loaded in {d} ms\n", .{ n, times[(n + 1) / 2 - 1], load_ms });
}
