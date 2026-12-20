// Ring bridge for stz_gpu -- the GPU lifecycle layer (G1).
// Numbers cross as f64; buffer/kernel ids are integer-valued doubles (exact
// to 2^53, far beyond any handle count). Lists of numbers marshal to f32
// staging engine-side -- ONE crossing per upload, per the residency law.
const std = @import("std");
const gpu = @import("gpu.zig");
const ops = @import("gpu_ops.zig");
const wgsl = @import("gpu_wgsl.zig");
const host_c = @import("gpu_host.zig");
const render = @import("gpu_render.zig");
// named gtext: these directories sit on C include paths, and a bare `text`
// local already exists in older bridge fns
const gtext = @import("gpu_text.zig");
const scene = @import("gpu_scene.zig");
const pcolor = @import("color.zig");
const atlas = @import("gpu_atlas.zig");
const gmesh = @import("gpu_mesh.zig");
const s3d = @import("gpu_scene3d.zig");
const surf = @import("gpu_surface.zig");
const gm = @import("gpu_math.zig");
const verify = @import("gpu_verify.zig");
const foundry = @import("gpu_foundry.zig");
const fuzz = @import("gpu_fuzz.zig");
const gfft = @import("gpu_fft.zig");
const gscan = @import("gpu_scan.zig");
const gcompact = @import("gpu_compact.zig");
const gsort = @import("gpu_sort.zig");
const gseg = @import("gpu_segscan.zig");
const gspmv = @import("gpu_spmv.zig");
const R = @import("ring_api.zig");

const gn = R.ring_vm_api_getnumber;
const rn = R.ring_vm_api_retnumber;
const allocator = std.heap.c_allocator;

fn getStr(p: *anyopaque, n: c_int) []const u8 {
    const ptr = R.ring_vm_api_getstring(p, n);
    const len = R.ring_vm_api_getstringsize(p, n);
    return ptr[0..len];
}

fn ring_Init(p: *anyopaque) callconv(.c) void {
    const path = getStr(p, 1);
    const z = allocator.dupeZ(u8, path) catch {
        rn(p, 0);
        return;
    };
    defer allocator.free(z);
    rn(p, @floatFromInt(gpu.stz_gpu_init(z)));
}

fn ring_FrameBegin(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_frame_begin()));
}

fn ring_FrameEnd(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_frame_end()));
}

fn ring_FrameActive(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_frame_active()));
}

fn ring_Shutdown(p: *anyopaque) callconv(.c) void {
    gpu.stz_gpu_shutdown();
    rn(p, 1);
}

fn ring_IsAvailable(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_is_available()));
}

fn ring_AdapterCount(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_adapter_count()));
}

fn ring_AdapterName(p: *anyopaque) callconv(.c) void {
    var buf: [256]u8 = undefined;
    const n = gpu.stz_gpu_adapter_name(@intFromFloat(gn(p, 1)), &buf, buf.len);
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

fn ring_SelectAdapter(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_select_adapter(@intFromFloat(gn(p, 1)))));
}

fn ring_SelectedAdapter(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_selected_adapter()));
}

fn ring_SetVramBudget(p: *anyopaque) callconv(.c) void {
    gpu.stz_gpu_set_vram_budget(gn(p, 1));
}

fn ring_VramBudget(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_vram_budget());
}

fn ring_VramInUse(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_vram_in_use());
}

fn ring_SetTileLimit(p: *anyopaque) callconv(.c) void {
    gpu.stz_gpu_set_tile_limit(gn(p, 1));
}

fn ring_TileLimit(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_tile_limit());
}

fn ring_Counter(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_counter(@intFromFloat(gn(p, 1))));
}

// SimulateDeviceLoss() -> 1 when the engine noticed a device destroyed under it (a test of the recovery path)
fn ring_SimulateDeviceLoss(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_simulate_device_loss()));
}

// CloseHooks(0) -> how many device-close hooks are registered; CloseHooks(1) -> how many registrations were dropped (must be 0)
fn ring_CloseHooks(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_close_hooks(@intFromFloat(gn(p, 1))));
}

// GT3b: this process's GPU memory as Windows counts it (0 dedicated, 1 shared, 2 committed; bytes, -1 unavailable)
fn ring_ProcessMemory(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_process_memory(@intFromFloat(gn(p, 1))));
}

// RADAR-GPU-OWNER-01: the GPU lease of the last opening (0 outcome, 1 ms waited, 2 the other holder's pid, 3 held now)
fn ring_Lease(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_lease(@intFromFloat(gn(p, 1))));
}

fn ring_CountersReset(p: *anyopaque) callconv(.c) void {
    gpu.stz_gpu_counters_reset();
    rn(p, 1);
}

fn ring_LastError(p: *anyopaque) callconv(.c) void {
    const e = gpu.lastError();
    R.ring_vm_api_retstring2(p, e.ptr, @intCast(e.len));
}

// the first error since the last clear -- the cause, where LastError is the symptom
fn ring_FirstError(p: *anyopaque) callconv(.c) void {
    const e = gpu.firstError();
    R.ring_vm_api_retstring2(p, e.ptr, @intCast(e.len));
}

fn ring_ErrorClear(p: *anyopaque) callconv(.c) void {
    gpu.stz_gpu_error_clear();
    rn(p, 1);
}

// ---------------- buffers

fn ring_BufferNew(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_buffer_new(gn(p, 1))));
}

fn ring_BufferFree(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_buffer_free(@intFromFloat(gn(p, 1)))));
}

fn ring_BufferSize(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_buffer_size(@intFromFloat(gn(p, 1))));
}

// UploadList(id, aNumbers) -> status. Ring f64 -> f32 staging -> device.
fn ring_BufferUploadList(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const lst = R.gl(p, 2) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    const n: usize = @intCast(R.ringListSize(lst));
    if (n == 0) {
        rn(p, gpu.BAD_ARG);
        return;
    }
    // THE FLATTENING TAX, the gpu doorway: a list of equal-length ROWS is
    // walked here, row-major -- the rows land in the staging buffer without
    // the face appending n*d numbers into a flat list first. A flat list
    // behaves exactly as before; a ragged row is refused.
    if (R.ring_list_islist_gc(null, lst, 1) != 0) {
        const first = R.ring_list_getlist_gc(null, lst, 1) orelse {
            rn(p, gpu.BAD_ARG);
            return;
        };
        const d: usize = @intCast(R.ringListSize(first));
        if (d == 0) {
            rn(p, gpu.BAD_ARG);
            return;
        }
        const staging = allocator.alloc(f32, n * d) catch {
            rn(p, gpu.BAD_ARG);
            return;
        };
        defer allocator.free(staging);
        for (0..n) |i| {
            if (R.ring_list_islist_gc(null, lst, @intCast(i + 1)) == 0) {
                rn(p, gpu.BAD_ARG);
                return;
            }
            const row = R.ring_list_getlist_gc(null, lst, @intCast(i + 1)) orelse {
                rn(p, gpu.BAD_ARG);
                return;
            };
            if (@as(usize, @intCast(R.ringListSize(row))) != d) {
                rn(p, gpu.BAD_ARG);
                return;
            }
            for (0..d) |j| {
                const item = R.ring_list_getitem_gc(null, row, @intCast(j + 1)) orelse {
                    staging[i * d + j] = 0;
                    continue;
                };
                staging[i * d + j] = @floatCast(R.ring_item_getnumber(item));
            }
        }
        rn(p, @floatFromInt(gpu.stz_gpu_buffer_write(id, @ptrCast(staging.ptr), @floatFromInt(n * d * 4))));
        return;
    }
    const staging = allocator.alloc(f32, n) catch {
        rn(p, gpu.BAD_ARG);
        return;
    };
    defer allocator.free(staging);
    for (0..n) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse {
            staging[i] = 0;
            continue;
        };
        staging[i] = @floatCast(R.ring_item_getnumber(item));
    }
    rn(p, @floatFromInt(gpu.stz_gpu_buffer_write(id, @ptrCast(staging.ptr), @floatFromInt(n * 4))));
}

// UploadListU32(id, aNumbers) -> status. For INDEX data (GR1): Ring numbers
// staged as little-endian u32, not f32.
fn ring_BufferUploadListU32(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const lst = R.gl(p, 2) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    const n: usize = @intCast(R.ringListSize(lst));
    if (n == 0) {
        rn(p, gpu.BAD_ARG);
        return;
    }
    const staging = allocator.alloc(u32, n) catch {
        rn(p, gpu.BAD_ARG);
        return;
    };
    defer allocator.free(staging);
    for (0..n) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse {
            staging[i] = 0;
            continue;
        };
        staging[i] = @intFromFloat(R.ring_item_getnumber(item));
    }
    rn(p, @floatFromInt(gpu.stz_gpu_buffer_write(id, @ptrCast(staging.ptr), @floatFromInt(n * 4))));
}

// GL0 (host contract). The numbers every host asks the engine for, so none
// derives its own: HostVersion() HostGroup() HostMargin() HostDefaultBand()
// HostDefaultReps(), HostGroups(n) HostHiddenCount(n) HostHiddenLen(len, n, nb)
// HostParamsBytes(nScalars), HostHiddenInput(aFloats, w, n, nb) -> a list, and
// SpecInLen(cSpec, k, n) SpecOutLen(cSpec, n) of a description.
fn ring_HostVersion(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_version());
}
fn ring_HostGroup(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_group());
}
fn ring_HostMargin(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_margin());
}
fn ring_HostDefaultBand(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_default_band());
}
fn ring_HostDefaultReps(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_default_reps());
}
fn ring_HostGroups(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_groups(gn(p, 1)));
}
fn ring_HostHiddenCount(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_hidden_count(gn(p, 1)));
}
fn ring_HostHiddenLen(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_hidden_len(gn(p, 1), gn(p, 2), gn(p, 3)));
}
fn ring_HostParamsBytes(p: *anyopaque) callconv(.c) void {
    rn(p, host_c.stz_gpu_host_params_bytes(gn(p, 1)));
}
fn ring_HostHiddenInput(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const lst = R.gl(p, 1) orelse {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    const w = gn(p, 2);
    const n = gn(p, 3);
    const nb = gn(p, 4);
    const len: usize = @intCast(R.ringListSize(lst));
    if (len == 0 or w < 1) {
        R.ring_vm_api_retlist(p, out);
        return;
    }
    const src = allocator.alloc(f32, len) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(src);
    for (0..len) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse {
            src[i] = 0;
            continue;
        };
        src[i] = @floatCast(R.ring_item_getnumber(item));
    }
    const hl: usize = @intFromFloat(host_c.stz_gpu_host_hidden_len(@floatFromInt(len / @as(usize, @intFromFloat(w))), n, nb));
    const wi: usize = @intFromFloat(w);
    const dst = allocator.alloc(f32, hl * wi) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(dst);
    const got: usize = @intFromFloat(host_c.stz_gpu_host_hidden_input(src.ptr, @floatFromInt(len), w, n, nb, dst.ptr));
    for (dst[0..got]) |v| R.ring_list_adddouble(out, @floatCast(v));
    R.ring_vm_api_retlist(p, out);
}
fn ring_SpecInLen(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) return rn(p, 0);
    rn(p, wgsl.stz_gpu_spec_in_len(@intFromFloat(gn(p, 2) - 1), gn(p, 3)));
}
fn ring_SpecOutLen(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) return rn(p, 0);
    rn(p, wgsl.stz_gpu_spec_out_len(gn(p, 2)));
}

// GL0 (atomics). BufferFillI32(id, nValue, nCount) -> status: nCount i32s of
// one value (an atomic output's identity); BufferDownloadI32List(id, nCount)
// -> nCount numbers read as i32s (an atomic output's counters).
fn ring_BufferFillI32(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const v: i32 = @intFromFloat(gn(p, 2));
    const n: usize = @intFromFloat(gn(p, 3));
    if (n == 0) {
        rn(p, gpu.BAD_ARG);
        return;
    }
    const staging = allocator.alloc(i32, n) catch {
        rn(p, gpu.BAD_ARG);
        return;
    };
    defer allocator.free(staging);
    @memset(staging, v);
    rn(p, @floatFromInt(gpu.stz_gpu_buffer_write(id, @ptrCast(staging.ptr), @floatFromInt(n * 4))));
}
fn ring_BufferDownloadI32List(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const n: usize = @intFromFloat(gn(p, 2));
    const out = R.ring_vm_api_newlist(p) orelse return;
    if (n == 0) {
        R.ring_vm_api_retlist(p, out);
        return;
    }
    const staging = allocator.alloc(i32, n) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(staging);
    if (gpu.stz_gpu_buffer_read(id, @ptrCast(staging.ptr), @floatFromInt(n * 4)) == gpu.OK) {
        for (staging) |v| R.ring_list_adddouble(out, @floatFromInt(v));
    }
    R.ring_vm_api_retlist(p, out);
}
// GL0 (atomics). SpecOutAtomic(cSpec) -> 1 when the output is SIZE counters;
// SpecOutSize(cSpec) -> SIZE; SpecOutIdentity(cSpec) -> the counters' start
fn ring_SpecOutAtomic(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) return rn(p, 0);
    rn(p, wgsl.stz_gpu_spec_out_atomic());
}
fn ring_SpecOutSize(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) return rn(p, 0);
    rn(p, wgsl.stz_gpu_spec_out_size());
}
fn ring_SpecOutIdentity(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) return rn(p, 0);
    rn(p, wgsl.stz_gpu_spec_out_identity());
}

// DownloadList(id, nCount) -> Ring list of nCount numbers ([] on failure).
fn ring_BufferDownloadList(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const n: usize = @intFromFloat(gn(p, 2));
    const out = R.ring_vm_api_newlist(p) orelse return;
    if (n == 0) {
        R.ring_vm_api_retlist(p, out);
        return;
    }
    const staging = allocator.alloc(f32, n) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(staging);
    const status = gpu.stz_gpu_buffer_read(id, @ptrCast(staging.ptr), @floatFromInt(n * 4));
    if (status == gpu.OK) {
        for (staging) |v| R.ring_list_adddouble(out, @floatCast(v));
    }
    R.ring_vm_api_retlist(p, out);
}

// ---------------- kernels

fn ring_KernelCompile(p: *anyopaque) callconv(.c) void {
    const text = getStr(p, 1);
    rn(p, @floatFromInt(gpu.stz_gpu_kernel_compile(text.ptr, @floatFromInt(text.len))));
}

// Dispatch(nKernel, aBufferIds, wx, wy) -> status
fn ring_Dispatch(p: *anyopaque) callconv(.c) void {
    const kernel: i64 = @intFromFloat(gn(p, 1));
    const lst = R.gl(p, 2) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    const n: usize = @intCast(R.ringListSize(lst));
    if (n == 0 or n > 8) {
        rn(p, gpu.BAD_ARG);
        return;
    }
    var ids: [8]i64 = undefined;
    for (0..n) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse {
            rn(p, gpu.BAD_ARG);
            return;
        };
        ids[i] = @intFromFloat(R.ring_item_getnumber(item));
    }
    rn(p, @floatFromInt(gpu.stz_gpu_dispatch(kernel, &ids, @intCast(n), gn(p, 3), gn(p, 4))));
}

fn ring_BatchBegin(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_batch_begin()));
}

fn ring_BatchEnd(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_batch_end()));
}

fn ring_BatchActive(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_batch_active()));
}

fn ring_Sync(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_sync()));
}

// ---------------- calibration

fn ring_CalibSet(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    gpu.stz_gpu_calib_set(name.ptr, @floatFromInt(name.len), gn(p, 2));
    rn(p, 1);
}

fn ring_CalibGet(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    rn(p, gpu.stz_gpu_calib_get(name.ptr, @floatFromInt(name.len)));
}

fn ring_ShouldDispatch(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    rn(p, @floatFromInt(gpu.stz_gpu_should_dispatch(name.ptr, @floatFromInt(name.len), gn(p, 2))));
}

// ---------------- GK1 the shaped store

fn ring_CalibFill(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    gpu.stz_gpu_calib_fill(name.ptr, @floatFromInt(name.len), gn(p, 2));
    rn(p, 1);
}

// CalibSetShaped(op, n, d, ratio) / CalibFillShaped(op, n, d, ratio)
fn ring_CalibSetShaped(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    gpu.stz_gpu_calib_set_shaped(name.ptr, @floatFromInt(name.len), gn(p, 2), gn(p, 3), gn(p, 4));
    rn(p, 1);
}

fn ring_CalibFillShaped(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    gpu.stz_gpu_calib_fill_shaped(name.ptr, @floatFromInt(name.len), gn(p, 2), gn(p, 3), gn(p, 4));
    rn(p, 1);
}

fn ring_CalibGetShaped(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    rn(p, gpu.stz_gpu_calib_get_shaped(name.ptr, @floatFromInt(name.len), gn(p, 2), gn(p, 3)));
}

fn ring_CalibEstimateShaped(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    rn(p, gpu.stz_gpu_calib_estimate_shaped(name.ptr, @floatFromInt(name.len), gn(p, 2), gn(p, 3)));
}

fn ring_CalibRouteShaped(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    rn(p, @floatFromInt(gpu.stz_gpu_calib_route_shaped(name.ptr, @floatFromInt(name.len), gn(p, 2), gn(p, 3))));
}

fn ring_ShouldDispatchShaped(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    rn(p, @floatFromInt(gpu.stz_gpu_should_dispatch_shaped(name.ptr, @floatFromInt(name.len), gn(p, 2), gn(p, 3))));
}

fn ring_ShapeClass(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_shape_class(gn(p, 1)));
}

// ---------------- G2 op library

fn ring_OpMatmul(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(ops.stz_gpu_op_matmul(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        @intFromFloat(gn(p, 3)),
        gn(p, 4),
        gn(p, 5),
        gn(p, 6),
    )));
}

fn ring_OpPairDist(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(ops.stz_gpu_op_pairdist(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        @intFromFloat(gn(p, 3)),
        gn(p, 4),
        gn(p, 5),
        gn(p, 6),
    )));
}

fn ring_OpAxpby(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(ops.stz_gpu_op_axpby(
        gn(p, 1),
        @intFromFloat(gn(p, 2)),
        gn(p, 3),
        @intFromFloat(gn(p, 4)),
        @intFromFloat(gn(p, 5)),
        gn(p, 6),
    )));
}

fn ring_OpMul(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(ops.stz_gpu_op_mul(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        @intFromFloat(gn(p, 3)),
        gn(p, 4),
    )));
}

fn ring_OpScaleInPlace(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(ops.stz_gpu_op_scale_inplace(
        @intFromFloat(gn(p, 1)),
        gn(p, 2),
        gn(p, 3),
    )));
}

fn ring_OpSoftmax(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(ops.stz_gpu_op_softmax(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        gn(p, 3),
    )));
}

// Reductions return [status, value] -- the status is part of the answer,
// not a side channel.
fn ring_OpSum(p: *anyopaque) callconv(.c) void {
    var val: f64 = 0;
    const st = ops.stz_gpu_op_sum(@intFromFloat(gn(p, 1)), gn(p, 2), &val);
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, @floatFromInt(st));
    R.ring_list_adddouble(out, val);
    R.ring_vm_api_retlist(p, out);
}

fn ring_OpDot(p: *anyopaque) callconv(.c) void {
    var val: f64 = 0;
    const st = ops.stz_gpu_op_dot(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), gn(p, 3), &val);
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, @floatFromInt(st));
    R.ring_list_adddouble(out, val);
    R.ring_vm_api_retlist(p, out);
}

// ---------------- G4 declarative surface

// WgslElementwise(cSpec) -> generated WGSL text, or "" (reason via WgslError).
// Pure text work, needs no device -- ToWGSL() works on GPU-less machines.
fn ring_WgslElementwise(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    var buf: [8192]u8 = undefined;
    const n = wgsl.stz_gpu_wgsl_elementwise(spec.ptr, @floatFromInt(spec.len), &buf, buf.len);
    if (n < 0) {
        R.ring_vm_api_retstring2(p, &buf, 0);
        return;
    }
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

fn ring_WgslError(p: *anyopaque) callconv(.c) void {
    var buf: [256]u8 = undefined;
    const n = wgsl.stz_gpu_wgsl_error(&buf, buf.len);
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

// DispatchParams(hKernel, nElems, aScalars, aBufIds, wx) -> status.
// Packs the params uniform the generated kernels expect: u32 n, u32 pad,
// then the declared scalars as f32 IN DECLARATION ORDER.
fn ring_DispatchParams(p: *anyopaque) callconv(.c) void {
    const kernel: i64 = @intFromFloat(gn(p, 1));
    const nelems: u32 = @intFromFloat(gn(p, 2));
    var blob: [64]u8 = @splat(0);
    std.mem.writeInt(u32, blob[0..4], nelems, .little);
    var blen: usize = 8;
    if (R.gl(p, 3)) |lst| {
        const ns: usize = @intCast(R.ringListSize(lst));
        if (ns > 14) {
            rn(p, gpu.BAD_ARG);
            return;
        }
        for (0..ns) |i| {
            const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse continue;
            const v: f32 = @floatCast(R.ring_item_getnumber(item));
            std.mem.writeInt(u32, blob[8 + i * 4 ..][0..4], @bitCast(v), .little);
        }
        blen = 8 + ns * 4;
    }
    const bl = R.gl(p, 4) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    const nb: usize = @intCast(R.ringListSize(bl));
    if (nb == 0 or nb > 8) {
        rn(p, gpu.BAD_ARG);
        return;
    }
    var ids: [8]i64 = undefined;
    for (0..nb) |i| {
        const item = R.ring_list_getitem_gc(null, bl, @intCast(i + 1)) orelse {
            rn(p, gpu.BAD_ARG);
            return;
        };
        ids[i] = @intFromFloat(R.ring_item_getnumber(item));
    }
    rn(p, @floatFromInt(gpu.stz_gpu_dispatch_params(kernel, &blob, @floatFromInt(blen), &ids, @intCast(nb), gn(p, 5), 1)));
}

// ---------------- GK0 the checker

// the params uniform of the generated kernels: u32 n, u32 pad, scalars f32
fn packParams(p: *anyopaque, nelems: u32, scal_arg: c_int, blob: *[64]u8) ?usize {
    @memset(blob, 0);
    std.mem.writeInt(u32, blob[0..4], nelems, .little);
    var blen: usize = 8;
    if (R.gl(p, scal_arg)) |lst| {
        const ns: usize = @intCast(R.ringListSize(lst));
        if (ns > 14) return null;
        for (0..ns) |i| {
            const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse continue;
            const v: f32 = @floatCast(R.ring_item_getnumber(item));
            std.mem.writeInt(u32, blob[8 + i * 4 ..][0..4], @bitCast(v), .little);
        }
        blen = 8 + ns * 4;
    }
    return blen;
}

fn readIds(p: *anyopaque, arg: c_int, ids: *[8]i64) ?usize {
    const bl = R.gl(p, arg) orelse return null;
    const nb: usize = @intCast(R.ringListSize(bl));
    if (nb == 0 or nb > 8) return null;
    for (0..nb) |i| {
        const item = R.ring_list_getitem_gc(null, bl, @intCast(i + 1)) orelse return null;
        ids[i] = @intFromFloat(R.ring_item_getnumber(item));
    }
    return nb;
}

// Verify(kRef, kCand, nA, aScalars, aIdsA, wxRefA, wxCandA,
//        nB, aIdsB, wxRefB, wxCandB, reps, band) -> status.
// Shape A is the visible one, B the checker's hidden one; each id list ends
// with the REFERENCE output buffer (the candidate gets its own, engine-side).
fn ring_Verify(p: *anyopaque) callconv(.c) void {
    var blob_a: [64]u8 = undefined;
    var blob_b: [64]u8 = undefined;
    const la = packParams(p, @intFromFloat(gn(p, 3)), 4, &blob_a) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    const lb = packParams(p, @intFromFloat(gn(p, 8)), 4, &blob_b) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    var ids_a: [8]i64 = undefined;
    var ids_b: [8]i64 = undefined;
    const na = readIds(p, 5, &ids_a) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    const nb = readIds(p, 9, &ids_b) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    rn(p, @floatFromInt(verify.stz_gpu_verify(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        &blob_a,
        @floatFromInt(la),
        &ids_a,
        @intCast(na),
        gn(p, 3),
        gn(p, 6),
        gn(p, 7),
        &blob_b,
        @floatFromInt(lb),
        &ids_b,
        @intCast(nb),
        gn(p, 8),
        gn(p, 10),
        gn(p, 11),
        gn(p, 12),
        gn(p, 13),
    )));
}

// GK6. VerifySpec(cSpec, kCand, nA, aScalars, aIdsA, wxA, nB, aIdsB, wxB, reps, band [, aScalarsB]) -> status.
// Each id list is the inputs then the CANDIDATE's output buffer (n + margin floats).
// KP3: a twelfth argument gives the hidden shape its OWN scalars -- a matrix's
// hidden shape has another width and depth; without it both shapes share aScalars.
fn ring_VerifySpec(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    var blob_a: [64]u8 = undefined;
    var blob_b: [64]u8 = undefined;
    const la = packParams(p, @intFromFloat(gn(p, 3)), 4, &blob_a) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    const scal_b: c_int = if (R.ring_vm_api_paracount(p) >= 12) 12 else 4;
    const lb = packParams(p, @intFromFloat(gn(p, 7)), scal_b, &blob_b) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    var ids_a: [8]i64 = undefined;
    var ids_b: [8]i64 = undefined;
    const na = readIds(p, 5, &ids_a) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    const nb = readIds(p, 8, &ids_b) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    rn(p, @floatFromInt(verify.stz_gpu_verify_spec(
        spec.ptr,
        @floatFromInt(spec.len),
        @intFromFloat(gn(p, 2)),
        &blob_a,
        @floatFromInt(la),
        &ids_a,
        @intCast(na),
        gn(p, 3),
        gn(p, 6),
        &blob_b,
        @floatFromInt(lb),
        &ids_b,
        @intCast(nb),
        gn(p, 7),
        gn(p, 9),
        gn(p, 10),
        gn(p, 11),
    )));
}

// KP3. VerifyRoofline(hKernel, nElems, aScalars, aIds, wx, bytes, flops, reps) -> status
// (0, or -1 with no device); the numbers are read with VerifyResult(24..30).
fn ring_VerifyRoofline(p: *anyopaque) callconv(.c) void {
    var blob: [64]u8 = undefined;
    const l = packParams(p, @intFromFloat(gn(p, 2)), 3, &blob) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    var ids: [8]i64 = undefined;
    const ni = readIds(p, 4, &ids) orelse {
        rn(p, gpu.BAD_ARG);
        return;
    };
    rn(p, @floatFromInt(verify.stz_gpu_verify_roofline(@intFromFloat(gn(p, 1)), &blob, @floatFromInt(l), &ids, @intCast(ni), gn(p, 5), gn(p, 6), gn(p, 7), gn(p, 8))));
}

// GK5. Feature(which) -> 0/1: 0 shader-f16 offered, 1 granted, 2 subgroups offered, 3 timestamps granted
fn ring_Feature(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_feature(@intFromFloat(gn(p, 1)))));
}
// GK5. FoundryMatmulF16(m, k, n, reps [, variant]) -> status; FoundryF16Result(idx)
fn ring_FoundryMatmulF16(p: *anyopaque) callconv(.c) void {
    const vf: f64 = if (R.ring_vm_api_paracount(p) >= 5) gn(p, 5) else -1;
    rn(p, @floatFromInt(foundry.stz_gpu_foundry_matmul_f16(gn(p, 1), gn(p, 2), gn(p, 3), gn(p, 4), vf)));
}
// GK2e. FoundrySplitK(m, k, n, splits, reps, rival) -> status; FoundrySplitKResult(idx)
fn ring_FoundrySplitK(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(foundry.stz_gpu_foundry_matmul_splitk(gn(p, 1), gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5), gn(p, 6))));
}
fn ring_FoundrySplitKResult(p: *anyopaque) callconv(.c) void {
    rn(p, foundry.stz_gpu_foundry_splitk_result(@intFromFloat(gn(p, 1))));
}
fn ring_FoundryF16Result(p: *anyopaque) callconv(.c) void {
    rn(p, foundry.stz_gpu_foundry_f16_result(@intFromFloat(gn(p, 1))));
}

// GT0. FuzzRun(seed, count, mask, rel) -> status: generate count kernels of the
// kinds in mask from seed, run each on the device and through the interpreter;
// FuzzResult(i) reads a slot; FuzzFirst() is the first defective case, named
// and written out; FuzzCase(seed, index, mask) regenerates one description.
fn ring_FuzzRun(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(fuzz.stz_gpu_fuzz_run(gn(p, 1), gn(p, 2), gn(p, 3), gn(p, 4))));
}
fn ring_FuzzResult(p: *anyopaque) callconv(.c) void {
    rn(p, fuzz.stz_gpu_fuzz_result(@intFromFloat(gn(p, 1))));
}
fn ring_FuzzFirst(p: *anyopaque) callconv(.c) void {
    var buf: [4352]u8 = undefined;
    const n = fuzz.stz_gpu_fuzz_first(&buf, buf.len);
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}
fn ring_FuzzLog(p: *anyopaque) callconv(.c) void {
    const buf = std.heap.c_allocator.alloc(u8, 32768) catch return;
    defer std.heap.c_allocator.free(buf);
    const n = fuzz.stz_gpu_fuzz_log(buf.ptr, @floatFromInt(buf.len));
    R.ring_vm_api_retstring2(p, buf.ptr, @intCast(n));
}
fn ring_FuzzCase(p: *anyopaque) callconv(.c) void {
    var buf: [4096]u8 = undefined;
    const n = fuzz.stz_gpu_fuzz_case(gn(p, 1), gn(p, 2), gn(p, 3), &buf, buf.len);
    if (n < 0) {
        R.ring_vm_api_retstring2(p, &buf, 0);
        return;
    }
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

// GK6. VerifyError() -> the checker's own refusal text (spec refused; shape)
fn ring_VerifyError(p: *anyopaque) callconv(.c) void {
    var buf: [256]u8 = undefined;
    const n = verify.stz_gpu_verify_error(&buf, buf.len);
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

// GK6/KP0. SpecEval(cSpec, aFlatInputs, aLens, n, aScalars) -> list of n numbers
// ([] with the reason in WgslError). The inputs are laid end to end, each
// aLens[k] numbers long (a stencil or a sum may read an input longer than n).
// Needs no device: the puzzle grader's CPU half.
fn ring_SpecEval(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    const out = R.ring_vm_api_newlist(p) orelse return;
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) {
        R.ring_vm_api_retlist(p, out);
        return;
    }
    const n: usize = @intFromFloat(gn(p, 4));
    const flat = R.gl(p, 2) orelse {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    const lens_l = R.gl(p, 3) orelse {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    const n_in: usize = @intCast(R.ringListSize(lens_l));
    var lens: [8]f64 = undefined;
    var total: usize = 0;
    if (n_in == 0 or n == 0 or n_in > 8) {
        R.ring_vm_api_retlist(p, out);
        return;
    }
    for (0..n_in) |k| {
        const item = R.ring_list_getitem_gc(null, lens_l, @intCast(k + 1)) orelse {
            R.ring_vm_api_retlist(p, out);
            return;
        };
        lens[k] = R.ring_item_getnumber(item);
        if (lens[k] < 1) {
            R.ring_vm_api_retlist(p, out);
            return;
        }
        total += @intFromFloat(lens[k]);
    }
    if (@as(usize, @intCast(R.ringListSize(flat))) < total) {
        R.ring_vm_api_retlist(p, out);
        return;
    }
    const host = allocator.alloc(f32, total) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(host);
    for (0..total) |i| {
        const item = R.ring_list_getitem_gc(null, flat, @intCast(i + 1)) orelse {
            R.ring_vm_api_retlist(p, out);
            return;
        };
        host[i] = @floatCast(R.ring_item_getnumber(item));
    }
    var ptrs: [8][*]const f32 = undefined;
    var off: usize = 0;
    for (0..n_in) |k| {
        ptrs[k] = host[off..].ptr;
        off += @intFromFloat(lens[k]);
    }
    var scal: [14]f32 = @splat(0);
    var n_scal: usize = 0;
    if (R.gl(p, 5)) |sl| {
        n_scal = @min(14, @as(usize, @intCast(R.ringListSize(sl))));
        for (0..n_scal) |i| {
            const item = R.ring_list_getitem_gc(null, sl, @intCast(i + 1)) orelse continue;
            scal[i] = @floatCast(R.ring_item_getnumber(item));
        }
    }
    // GL0 (typed buffers): a vecN output gives N numbers per element
    const ow: usize = @intFromFloat(wgsl.stz_gpu_spec_out_width());
    // GL0 (atomics): SIZE counters, whatever n is
    const nres: usize = if (wgsl.stz_gpu_spec_out_atomic() == 1) @intFromFloat(wgsl.stz_gpu_spec_out_size()) else n * ow;
    const res = allocator.alloc(f32, @max(nres, n * ow)) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(res);
    const sanitize = g_sanitize_next;
    g_sanitize_next = false;
    if (sanitize) {
        const mk = allocator.alloc(u8, n) catch {
            R.ring_vm_api_retlist(p, out);
            return;
        };
        defer allocator.free(mk);
        if (wgsl.stz_gpu_spec_sanitize(&ptrs, @intCast(n_in), &lens, &scal, @intCast(n_scal), @floatFromInt(n), res.ptr, mk.ptr) < 0) {
            R.ring_vm_api_retlist(p, out);
            return;
        }
    } else if (wgsl.stz_gpu_spec_eval(&ptrs, @intCast(n_in), &lens, &scal, @intCast(n_scal), @floatFromInt(n), res.ptr) != 0) {
        R.ring_vm_api_retlist(p, out);
        return;
    }
    for (res[0..nres]) |x| R.ring_list_adddouble(out, @floatCast(x));
    R.ring_vm_api_retlist(p, out);
}

// GZ0. SpecSanitizeNext() -> the next SpecEval runs under the sanitizer;
// SanitizeReport() -> one sentence per defect kind it met (empty: clean);
// SanitizeCount(kind) -> how often (0 race, 1 dropped write, 2 read past, 3 unwritten read)
var g_sanitize_next: bool = false;
fn ring_SpecSanitizeNext(p: *anyopaque) callconv(.c) void {
    g_sanitize_next = true;
    rn(p, 1);
}
fn ring_SanitizeReport(p: *anyopaque) callconv(.c) void {
    var buf: [4096]u8 = undefined;
    const n = wgsl.stz_gpu_sanitize_report(&buf, buf.len);
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}
fn ring_SanitizeCount(p: *anyopaque) callconv(.c) void {
    rn(p, wgsl.stz_gpu_sanitize_count(@intFromFloat(gn(p, 1))));
}
fn ring_SanitizeLine(p: *anyopaque) callconv(.c) void {
    rn(p, wgsl.stz_gpu_sanitize_line(@intFromFloat(gn(p, 1))));
}

// GL0 (typed buffers). SpecOutWidth(cSpec) -> the output's floats per element
// (1, or a vector's 2 to 4); SpecInWidth(cSpec, k) -> input k's (k from 1).
// The engine's reading of the declarations, so no host parses them itself.
fn ring_SpecOutWidth(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) {
        rn(p, 1);
        return;
    }
    rn(p, wgsl.stz_gpu_spec_out_width());
}
fn ring_SpecInWidth(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    const k: i32 = @intFromFloat(gn(p, 2));
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) {
        rn(p, 1);
        return;
    }
    rn(p, wgsl.stz_gpu_spec_in_width(k - 1));
}

// KP0. SpecEvalFlops() -> the operations the last SpecEval executed, loops included
fn ring_SpecEvalFlops(p: *anyopaque) callconv(.c) void {
    rn(p, wgsl.stz_gpu_spec_eval_flops());
}

// GK6. SpecFlops(cSpec) -> operations per element, loops counted once (0 if refused)
fn ring_SpecFlops(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    if (wgsl.stz_gpu_spec_compile(spec.ptr, @floatFromInt(spec.len)) != 0) {
        rn(p, 0);
        return;
    }
    rn(p, wgsl.stz_gpu_spec_flops());
}

fn ring_VerifyResult(p: *anyopaque) callconv(.c) void {
    rn(p, verify.stz_gpu_verify_result(@intFromFloat(gn(p, 1))));
}

// VerifyJudge(nBytes, nMs) -> verdict code (0 possible, 3 impossible, 5 no device)
fn ring_VerifyJudge(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(verify.stz_gpu_verify_judge(gn(p, 1), gn(p, 2))));
}

// Wake(nBudgetMs) -> copies dispatched (0 = no device). See stz_gpu_wake.
fn ring_Wake(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(verify.stz_gpu_wake(gn(p, 1))));
}

// GK3. VerifyJudgeFlops(nBytes, nFlops, nMs) -> verdict code, with the compute ceiling
fn ring_VerifyJudgeFlops(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(verify.stz_gpu_verify_judge_flops(gn(p, 1), gn(p, 2), gn(p, 3))));
}

// GK3. VerifyDeclareFlops(nVisible, nHidden): the NEXT Verify's candidate does this much work
fn ring_VerifyDeclareFlops(p: *anyopaque) callconv(.c) void {
    verify.stz_gpu_verify_declare_flops(gn(p, 1), gn(p, 2));
    rn(p, 1);
}

// GK3. VerifyPeakGflops() -> the compute peak the judge uses (the pin, else the measurement), GFLOP/s
fn ring_VerifyPeakGflops(p: *anyopaque) callconv(.c) void {
    rn(p, verify.stz_gpu_verify_peak_gflops());
}

// GK3. VerifyPeakMeasuredGflops() -> the measured peak alone, GFLOP/s
fn ring_VerifyPeakMeasuredGflops(p: *anyopaque) callconv(.c) void {
    rn(p, verify.stz_gpu_verify_peak_measured_gflops());
}

// GK3. VerifyPeakSet(nGflops): pin the peak for this process (0 clears)
fn ring_VerifyPeakSet(p: *anyopaque) callconv(.c) void {
    verify.stz_gpu_verify_peak_set(gn(p, 1));
    rn(p, 1);
}

// ---------------- GS1 FFT convolution (the GPU plane's op)

// OpConvolveReal(hA, nA, hB, nB, hOut) -> status; out holds nA+nB-1 f32
fn ring_OpConvolveReal(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gfft.stz_gpu_op_convolve_real(@intFromFloat(gn(p, 1)), gn(p, 2), @intFromFloat(gn(p, 3)), gn(p, 4), @intFromFloat(gn(p, 5)))));
}

// GB0 (scan): OpScan(hIn, hOut, n, nMode) -> status; mode 0 inclusive, 1 exclusive
fn ring_OpScan(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gscan.stz_gpu_op_scan(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), gn(p, 3), gn(p, 4))));
}

// GB0 (compaction): OpCompact(hIn, hMask, hOut, n) -> [status, count]; the kept elements, in order
fn ring_OpCompact(p: *anyopaque) callconv(.c) void {
    var cnt: f64 = 0;
    const st = gcompact.stz_gpu_op_compact(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)), gn(p, 4), &cnt);
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, @floatFromInt(st));
    R.ring_list_adddouble(out, cnt);
    R.ring_vm_api_retlist(p, out);
}

// OpCompactWhere(hIn, hOut, n, nCmp, nThreshold) -> [status, count]; nCmp 0 gt, 1 ge, 2 lt, 3 le, 4 eq, 5 ne
fn ring_OpCompactWhere(p: *anyopaque) callconv(.c) void {
    var cnt: f64 = 0;
    const st = gcompact.stz_gpu_op_compact_where(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), gn(p, 3), gn(p, 4), gn(p, 5), &cnt);
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, @floatFromInt(st));
    R.ring_list_adddouble(out, cnt);
    R.ring_vm_api_retlist(p, out);
}

// GB0 (sparse-dense): OpSpmv(hRowPtr, hCols, hVals, hX, hY, nRows, nNnz, nVariant) -> status; nVariant 0 auto, 1 scalar, 2 vector, 3 lanes
fn ring_OpSpmv(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gspmv.stz_gpu_op_spmv(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)), @intFromFloat(gn(p, 4)), @intFromFloat(gn(p, 5)), gn(p, 6), gn(p, 7), gn(p, 8))));
}

// OpSpmvLanes(hRowPtr, hCols, hVals, hX, hY, nRows, nNnz, nLanes) -> status; the lanes kernel, nLanes 2..32 threads a row (GB0-SPMV-V2)
fn ring_OpSpmvLanes(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gspmv.stz_gpu_op_spmv_lanes(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)), @intFromFloat(gn(p, 4)), @intFromFloat(gn(p, 5)), gn(p, 6), gn(p, 7), gn(p, 8))));
}

// SpmvPlan(hRowPtr, hList, nRows, nNnz) -> [status, nLong, nLanes]; the long rows (1,024 entries or more) into hList,
// which holds nNnz / 1024 entries and at least one, and the lanes for the others (GB0-SPMV-V2b)
fn ring_SpmvPlan(p: *anyopaque) callconv(.c) void {
    var nlong: f64 = 0;
    var lanes: f64 = 0;
    const st = gspmv.stz_gpu_spmv_plan(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), gn(p, 3), gn(p, 4), &nlong, &lanes);
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, @floatFromInt(st));
    R.ring_list_adddouble(out, nlong);
    R.ring_list_adddouble(out, lanes);
    R.ring_vm_api_retlist(p, out);
}

// OpSpmvBinned(hRowPtr, hCols, hVals, hX, hY, hList, nRows, nNnz, nLong, nLanes) -> status; the short rows on the
// lanes kernel, the nLong rows of hList a workgroup each (GB0-SPMV-V2b)
fn ring_OpSpmvBinned(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gspmv.stz_gpu_op_spmv_binned(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)), @intFromFloat(gn(p, 4)), @intFromFloat(gn(p, 5)), @intFromFloat(gn(p, 6)), gn(p, 7), gn(p, 8), gn(p, 9), gn(p, 10))));
}

// OpSpmm(hRowPtr, hCols, hVals, hX, hY, nRows, nNnz, nK) -> status; X is ncols x nK row-major, Y nRows x nK
fn ring_OpSpmm(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gspmv.stz_gpu_op_spmm(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)), @intFromFloat(gn(p, 4)), @intFromFloat(gn(p, 5)), gn(p, 6), gn(p, 7), gn(p, 8))));
}

// SpmvVariantFor(nRows, nNnz) -> 1 scalar or 2 vector: the variant auto picks
fn ring_SpmvVariantFor(p: *anyopaque) callconv(.c) void {
    rn(p, gspmv.stz_gpu_spmv_variant_for(gn(p, 1), gn(p, 2)));
}

// GB0 (segmented scan): OpSegScan(hIn, hFlags, hOut, n, nOp) -> status; nOp 0 sum, 1 max, 2 min
fn ring_OpSegScan(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gseg.stz_gpu_op_segscan(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)), gn(p, 4), gn(p, 5))));
}

// OpSegReduce(hIn, hFlags, hOut, n, nOp) -> [status, segments]; one number per segment, packed
fn ring_OpSegReduce(p: *anyopaque) callconv(.c) void {
    var cnt: f64 = 0;
    const st = gseg.stz_gpu_op_segreduce(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)), gn(p, 4), gn(p, 5), &cnt);
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, @floatFromInt(st));
    R.ring_list_adddouble(out, cnt);
    R.ring_vm_api_retlist(p, out);
}

// SegScanDispatches(n) -> how many dispatches a segmented scan of n elements makes
fn ring_SegScanDispatches(p: *anyopaque) callconv(.c) void {
    rn(p, gseg.stz_gpu_segscan_dispatches(gn(p, 1)));
}

// SegScanRelease() -> frees the scratch a segmented scan keeps between calls
fn ring_SegScanRelease(p: *anyopaque) callconv(.c) void {
    gseg.stz_gpu_segscan_release();
    rn(p, 0);
}

// GB0 (sort): OpSort(hIn, hOut, n, nDesc) -> status; stable, ascending or descending
fn ring_OpSort(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gsort.stz_gpu_op_sort(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), gn(p, 3), gn(p, 4))));
}

// OpSortPairs(hKeys, hVals, hOutKeys, hOutVals, n, nDesc) -> status; the values follow their keys
fn ring_OpSortPairs(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gsort.stz_gpu_op_sort_pairs(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)), @intFromFloat(gn(p, 4)), gn(p, 5), gn(p, 6))));
}

// OpArgSort(hKeys, hOutIdx, n, nDesc) -> status; out[k] = the 0-based place of the k-th key
fn ring_OpArgSort(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gsort.stz_gpu_op_argsort(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), gn(p, 3), gn(p, 4))));
}

// SortDispatches(n) -> how many dispatches a sort of n elements makes
fn ring_SortDispatches(p: *anyopaque) callconv(.c) void {
    rn(p, gsort.stz_gpu_sort_dispatches(gn(p, 1)));
}

// SortRelease() -> frees the scratch a sort keeps between calls
fn ring_SortRelease(p: *anyopaque) callconv(.c) void {
    gsort.stz_gpu_sort_release();
    rn(p, 0);
}

// CompactRelease() -> frees the scratch a compaction keeps between calls
fn ring_CompactRelease(p: *anyopaque) callconv(.c) void {
    gcompact.stz_gpu_compact_release();
    rn(p, 0);
}

// CompactDispatches(n) -> how many dispatches a compaction of n elements makes
fn ring_CompactDispatches(p: *anyopaque) callconv(.c) void {
    rn(p, gcompact.stz_gpu_compact_dispatches(gn(p, 1)));
}

// ScanDispatches(n) -> how many dispatches a scan of n elements makes
fn ring_ScanDispatches(p: *anyopaque) callconv(.c) void {
    rn(p, gscan.stz_gpu_scan_dispatches(gn(p, 1)));
}

// ConvolveSize(nA, nB) -> the transform size the op will use
fn ring_ConvolveSize(p: *anyopaque) callconv(.c) void {
    rn(p, gfft.stz_gpu_convolve_size(gn(p, 1), gn(p, 2)));
}

// BufferFillLcg(id, count, seed) -> status (a probe's staging, no Ring list)
fn ring_BufferFillLcg(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(foundry.stz_gpu_buffer_fill_lcg(@intFromFloat(gn(p, 1)), gn(p, 2), gn(p, 3))));
}

// ---------------- GK2 the foundry and the variant table

// FoundryPairdist(m, n, d, reps, mask) -> status; verdicts in FoundryResult(i)
fn ring_FoundryPairdist(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(foundry.stz_gpu_foundry_pairdist(gn(p, 1), gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5))));
}

// FoundryMatmul(m, k, n, reps, mask) -> status; verdicts in FoundryResult(i)
fn ring_FoundryMatmul(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(foundry.stz_gpu_foundry_matmul(gn(p, 1), gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5))));
}

fn ring_MmVariantName(p: *anyopaque) callconv(.c) void {
    var buf: [32]u8 = undefined;
    const n = ops.stz_gpu_mm_variant_name(gn(p, 1), &buf, buf.len);
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

fn ring_FoundryResult(p: *anyopaque) callconv(.c) void {
    rn(p, foundry.stz_gpu_foundry_result(@intFromFloat(gn(p, 1))));
}

// VariantSet(op, m, n, d, v) / VariantGet(op, m, n, d) / VariantClear() / VariantName(v)
fn ring_VariantSet(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    rn(p, @floatFromInt(ops.stz_gpu_variant_set(name.ptr, @floatFromInt(name.len), gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5))));
}

fn ring_VariantGet(p: *anyopaque) callconv(.c) void {
    const name = getStr(p, 1);
    rn(p, ops.stz_gpu_variant_get(name.ptr, @floatFromInt(name.len), gn(p, 2), gn(p, 3), gn(p, 4)));
}

fn ring_VariantClear(p: *anyopaque) callconv(.c) void {
    ops.stz_gpu_variant_clear();
    rn(p, 1);
}

fn ring_VariantName(p: *anyopaque) callconv(.c) void {
    var buf: [32]u8 = undefined;
    const n = ops.stz_gpu_variant_name(gn(p, 1), &buf, buf.len);
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

// TopK(hDistances, n, k) -> [status, idx0, dist0, idx1, dist1, ...]
// (indices 0-based -- the engine's truth; faces translate to 1-based).
fn ring_OpTopK(p: *anyopaque) callconv(.c) void {
    const n = gn(p, 2);
    const k: usize = @intFromFloat(gn(p, 3));
    const out = R.ring_vm_api_newlist(p) orelse return;
    if (k == 0 or k > 65536) {
        R.ring_list_adddouble(out, gpu.BAD_ARG);
        R.ring_vm_api_retlist(p, out);
        return;
    }
    const idx = allocator.alloc(f64, k) catch {
        R.ring_list_adddouble(out, gpu.BAD_ARG);
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(idx);
    const dist = allocator.alloc(f64, k) catch {
        R.ring_list_adddouble(out, gpu.BAD_ARG);
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(dist);
    var count: i32 = 0;
    const st = ops.stz_gpu_op_topk(@intFromFloat(gn(p, 1)), n, @floatFromInt(k), idx.ptr, dist.ptr, &count);
    R.ring_list_adddouble(out, @floatFromInt(st));
    if (st == gpu.OK) {
        for (0..@intCast(count)) |i| {
            R.ring_list_adddouble(out, idx[i]);
            R.ring_list_adddouble(out, dist[i]);
        }
    }
    R.ring_vm_api_retlist(p, out);
}

// ---------------- GR1 render lifecycle

fn ring_TextureNew(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_texture_new(gn(p, 1), gn(p, 2), gn(p, 3))));
}

fn ring_TextureFree(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gpu.stz_gpu_texture_free(@intFromFloat(gn(p, 1)))));
}

fn ring_TextureWidth(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_texture_width(@intFromFloat(gn(p, 1))));
}

fn ring_TextureHeight(p: *anyopaque) callconv(.c) void {
    rn(p, gpu.stz_gpu_texture_height(@intFromFloat(gn(p, 1))));
}

// TextureWrite(id, cRgbaBytes) -> status. The string IS the pixel payload
// (binary-safe, counted); its length must be exactly w*h*4.
fn ring_TextureWrite(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const bytes = getStr(p, 2);
    rn(p, @floatFromInt(gpu.stz_gpu_texture_write(id, bytes.ptr, @floatFromInt(bytes.len))));
}

// RenderPipeline(cWgsl, cFmt, bBlend) -> pipeline id (cached) or 0
fn ring_RenderPipeline(p: *anyopaque) callconv(.c) void {
    const text = getStr(p, 1);
    const fmt = getStr(p, 2);
    rn(p, @floatFromInt(render.stz_gpu_render_pipeline(text.ptr, @floatFromInt(text.len), fmt.ptr, @floatFromInt(fmt.len), gn(p, 3))));
}

fn ring_RenderBegin(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(render.stz_gpu_render_begin(@intFromFloat(gn(p, 1)), gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5))));
}

fn ring_RenderDraw(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(render.stz_gpu_render_draw(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        gn(p, 3),
        gn(p, 4),
        @intFromFloat(gn(p, 5)),
    )));
}

fn ring_RenderDrawIndexed(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(render.stz_gpu_render_draw_indexed(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        @intFromFloat(gn(p, 3)),
        gn(p, 4),
        @intFromFloat(gn(p, 5)),
    )));
}

fn ring_RenderEnd(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(render.stz_gpu_render_end()));
}

fn ring_RenderActive(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(render.stz_gpu_render_active()));
}

// TargetRead(hTarget) -> tight RGBA8 bytes as a binary string ("" on refusal)
fn ring_TargetRead(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const w = gpu.stz_gpu_texture_width(id);
    const h = gpu.stz_gpu_texture_height(id);
    if (w < 1 or h < 1) {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    }
    const n: usize = @intFromFloat(w * h * 4);
    const buf = allocator.alloc(u8, n) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    defer allocator.free(buf);
    const st = render.stz_gpu_target_read(id, buf.ptr, @floatFromInt(n));
    if (st != gpu.OK) {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    }
    R.ring_vm_api_retstring2(p, buf.ptr, @intCast(n));
}

// PngEncode(nW, nH, cRgbaBytes, nLevel) -> PNG bytes ("" on refusal).
// Level 1 is the measured default; pass 0 to take it.
fn ring_PngEncode(p: *anyopaque) callconv(.c) void {
    const w: u32 = @intFromFloat(gn(p, 1));
    const h: u32 = @intFromFloat(gn(p, 2));
    const rgba = getStr(p, 3);
    const level: i32 = @intFromFloat(gn(p, 4));
    const png = render.pngEncode(w, h, rgba, level) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    defer allocator.free(png);
    R.ring_vm_api_retstring2(p, png.ptr, @intCast(png.len));
}

// ImageGrid(cTiles, nTileW, nTileH, nCount, nCols, nGutter, nBgR, nBgG, nBgB)
//   -> [nW, nH, cRgbaBytes], or [] if the tile buffer is short.
// cTiles is the tiles CONCATENATED (row-major RGBA8, all the same size).
fn ring_ImageGrid(p: *anyopaque) callconv(.c) void {
    const tiles = getStr(p, 1);
    const out = R.ring_vm_api_newlist(p) orelse return;
    const bg = [4]u8{
        @intFromFloat(gn(p, 7)),
        @intFromFloat(gn(p, 8)),
        @intFromFloat(gn(p, 9)),
        255,
    };
    if (render.imageGrid(
        tiles,
        @intFromFloat(gn(p, 2)),
        @intFromFloat(gn(p, 3)),
        @intFromFloat(gn(p, 4)),
        @intFromFloat(gn(p, 5)),
        @intFromFloat(gn(p, 6)),
        bg,
    )) |img| {
        defer allocator.free(img.rgba);
        R.ring_list_adddouble(out, @floatFromInt(img.w));
        R.ring_list_adddouble(out, @floatFromInt(img.h));
        R.ring_list_addstring2(out, img.rgba.ptr, @intCast(img.rgba.len));
    } else |_| {}
    R.ring_vm_api_retlist(p, out);
}

// ImageDecode(cBytes) -> [nW, nH, cRgbaBytes] or [] on failure (stb_image:
// PNG/JPG/BMP/GIF/TGA/PSD, always RGBA8 out)
fn ring_ImageDecode(p: *anyopaque) callconv(.c) void {
    const bytes = getStr(p, 1);
    const out = R.ring_vm_api_newlist(p) orelse return;
    if (render.imageDecode(bytes)) |img| {
        defer allocator.free(img.rgba);
        R.ring_list_adddouble(out, @floatFromInt(img.w));
        R.ring_list_adddouble(out, @floatFromInt(img.h));
        R.ring_list_addstring2(out, img.rgba.ptr, @intCast(img.rgba.len));
    }
    R.ring_vm_api_retlist(p, out);
}

// ---------------- GR2 text pipeline (CPU-side: works with NO device)

// FontLoad(cFontBytes) -> gen-keyed id (0 = refusal)
fn ring_FontLoad(p: *anyopaque) callconv(.c) void {
    const bytes = getStr(p, 1);
    rn(p, @floatFromInt(gtext.fontLoad(bytes)));
}

fn ring_FontFree(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gtext.fontFree(@intFromFloat(gn(p, 1)))));
}

fn ring_FontGlyphCount(p: *anyopaque) callconv(.c) void {
    rn(p, gtext.fontGlyphCount(@intFromFloat(gn(p, 1))));
}

// TextLayout(hFont, cUtf8, nSizePx) ->
//   [ nWidth, nRunCount,
//     [ [gid, x, y, byteCluster, pen, adv, clusterEnd, bidiLevel], ... ],
//     nAscender, nDescender, nLineGap, bParaRtl,
//     nInkTop, nInkBottom ]                                        or [].
// Glyphs come in VISUAL left-to-right order (bidi already applied); gids
// are GLYPH ids (post-shaping), never codepoints. Fields 5..8 of a glyph
// and items 4..7 of the list are the REVERSIBILITY data (§0): they were
// appended, never reordered, so index-based readers of the first shape
// keep working. Items 8 and 9 are the INK extents (DN12), appended under
// the same rule: how far the drawn glyphs reach above and below the
// baseline, both positive -- the em box's ascender and descender are the
// font's, these are the string's.
// ONE EMITTER, THREE CALLERS. The plain, the XT and the justified faces
// answer the SAME list, and until 2026-09-12 two of them said so by
// carrying two copies of the code that builds it -- which is how a field
// gets appended to one and forgotten in the other. The shape is written
// once here now, so the three cannot disagree about it.
fn emitLayout(p: *anyopaque, out: *anyopaque, layout: anytype) void {
    R.ring_list_adddouble(out, layout.width);
    R.ring_list_adddouble(out, @floatFromInt(layout.run_count));
    const gl = R.ring_list_newlist(out) orelse {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    for (layout.glyphs) |g| {
        const item = R.ring_list_newlist(gl) orelse continue;
        R.ring_list_adddouble(item, @floatFromInt(g.gid));
        R.ring_list_adddouble(item, g.x);
        R.ring_list_adddouble(item, g.y);
        R.ring_list_adddouble(item, @floatFromInt(g.cluster));
        R.ring_list_adddouble(item, g.pen);
        R.ring_list_adddouble(item, g.adv);
        R.ring_list_adddouble(item, @floatFromInt(g.cl_end));
        R.ring_list_adddouble(item, @floatFromInt(g.level));
        R.ring_list_adddouble(item, @floatFromInt(g.font)); // which font drew it
    }
    R.ring_list_adddouble(out, layout.ascender);
    R.ring_list_adddouble(out, layout.descender);
    R.ring_list_adddouble(out, layout.line_gap);
    R.ring_list_adddouble(out, if (layout.para_rtl) 1 else 0);
    R.ring_list_adddouble(out, layout.ink_top);
    R.ring_list_adddouble(out, layout.ink_bottom);
    R.ring_list_adddouble(out, @floatFromInt(layout.fallback_glyphs));
    R.ring_list_adddouble(out, @floatFromInt(layout.notdef_glyphs));
    R.ring_list_adddouble(out, layout.height);
    R.ring_list_adddouble(out, if (layout.vertical) 1 else 0);
    // --- what justification did (GR2e): items 14, 15, 16 ---------------
    R.ring_list_adddouble(out, if (layout.justified) 1 else 0);
    R.ring_list_adddouble(out, @floatFromInt(layout.kashidas));
    R.ring_list_adddouble(out, layout.space_stretch);
    R.ring_vm_api_retlist(p, out);
}

fn ring_TextLayout(p: *anyopaque) callconv(.c) void {
    const font: i64 = @intFromFloat(gn(p, 1));
    const utf8 = getStr(p, 2);
    const out = R.ring_vm_api_newlist(p) orelse return;
    const layout = gtext.textLayout(font, utf8, gn(p, 3)) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer layout.deinit();
    emitLayout(p, out, layout);
}

// TextLayoutXT(hFont, cUtf8, nSizePx, bVertical) -> the same list, shaped
// down a column when the last argument is 1.
fn ring_TextLayoutXT(p: *anyopaque) callconv(.c) void {
    const font: i64 = @intFromFloat(gn(p, 1));
    const utf8 = getStr(p, 2);
    const out = R.ring_vm_api_newlist(p) orelse return;
    const layout = gtext.textLayoutXT(font, utf8, gn(p, 3), gn(p, 4) != 0) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer layout.deinit();
    emitLayout(p, out, layout);
}

// TextLayoutJustified(hFont, cUtf8, nSizePx, nTargetPx) -> the same list,
// stretched to fill nTargetPx: kashida inside the Arabic words first, then
// the remainder on the spaces. Items 14..16 say what was done. A target no
// wider than the text returns the text -- this never compresses.
fn ring_TextLayoutJustified(p: *anyopaque) callconv(.c) void {
    const font: i64 = @intFromFloat(gn(p, 1));
    const utf8 = getStr(p, 2);
    const out = R.ring_vm_api_newlist(p) orelse return;
    const layout = gtext.textLayoutJustified(font, utf8, gn(p, 3), gn(p, 4)) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer layout.deinit();
    emitLayout(p, out, layout);
}

// FontAddFallback(hFont, hFallback) -> 0 on success, refusing an unknown id,
// a font naming itself, or a chain at its limit. FontFallbackCount(hFont)
// answers how many are named; FontClearFallbacks(hFont) empties it.
fn ring_FontAddFallback(p: *anyopaque) callconv(.c) void {
    R.ring_vm_api_retnumber(p, @floatFromInt(gtext.fontAddFallback(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
    )));
}

fn ring_FontFallbackCount(p: *anyopaque) callconv(.c) void {
    R.ring_vm_api_retnumber(p, @floatFromInt(gtext.fontFallbackCount(@intFromFloat(gn(p, 1)))));
}

fn ring_FontClearFallbacks(p: *anyopaque) callconv(.c) void {
    R.ring_vm_api_retnumber(p, @floatFromInt(gtext.fontClearFallbacks(@intFromFloat(gn(p, 1)))));
}

fn addRect(parent: *anyopaque, r: gtext.Rect) void {
    const item = R.ring_list_newlist(parent) orelse return;
    R.ring_list_adddouble(item, r.x);
    R.ring_list_adddouble(item, r.top);
    R.ring_list_adddouble(item, r.w);
    R.ring_list_adddouble(item, r.h);
}

// TextRects(hFont, cUtf8, nSizePx, nStartByte, nEndByte) -> [ [x,top,w,h], ... ]
// The visual rects covering a LOGICAL byte range. Several, not one, when the
// range crosses a bidi seam. Empty range -> empty list (see TextCaretRect).
fn ring_TextRects(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const layout = gtext.textLayout(@intFromFloat(gn(p, 1)), getStr(p, 2), gn(p, 3)) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer layout.deinit();
    var rects: std.ArrayList(gtext.Rect) = .{};
    defer rects.deinit(std.heap.c_allocator);
    gtext.rectsForRange(&layout, @intFromFloat(gn(p, 4)), @intFromFloat(gn(p, 5)), &rects) catch {};
    for (rects.items) |r| addRect(out, r);
    R.ring_vm_api_retlist(p, out);
}

// TextCaretRect(hFont, cUtf8, nSizePx, nIndex, nTrailing) -> [x, top, w, h]
// Zero-width, full line height: the rect a platform IME is positioned by.
// nTrailing is the affinity bit -- at a bidi seam one byte has two screen
// positions and only the caller's affinity chooses.
fn ring_TextCaretRect(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const layout = gtext.textLayout(@intFromFloat(gn(p, 1)), getStr(p, 2), gn(p, 3)) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer layout.deinit();
    const r = gtext.caretRect(&layout, @intFromFloat(gn(p, 4)), gn(p, 5) != 0);
    R.ring_list_adddouble(out, r.x);
    R.ring_list_adddouble(out, r.top);
    R.ring_list_adddouble(out, r.w);
    R.ring_list_adddouble(out, r.h);
    R.ring_vm_api_retlist(p, out);
}

// TextIndexAt(hFont, cUtf8, nSizePx, nX) -> [nIndex, nTrailing, nCaretByte]
// The character under a point. nIndex is the cluster's first byte (what the
// platform APIs return); nCaretByte is that resolved through the affinity.
fn ring_TextIndexAt(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const layout = gtext.textLayout(@intFromFloat(gn(p, 1)), getStr(p, 2), gn(p, 3)) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer layout.deinit();
    const h = gtext.indexAtPoint(&layout, gn(p, 4));
    R.ring_list_adddouble(out, @floatFromInt(h.index));
    R.ring_list_adddouble(out, if (h.trailing) 1 else 0);
    R.ring_list_adddouble(out, @floatFromInt(h.caret));
    R.ring_vm_api_retlist(p, out);
}

// GlyphBitmap(hFont, nGlyphId, nSizePx) -> [w, h, xoff, yoff, cGrayBytes]
// or [] on refusal. Whitespace glyphs answer [0,0,0,0,""] -- ink-free, valid.
fn ring_GlyphBitmap(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const bm = gtext.glyphBitmap(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), gn(p, 3)) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer bm.deinit();
    R.ring_list_adddouble(out, @floatFromInt(bm.w));
    R.ring_list_adddouble(out, @floatFromInt(bm.h));
    R.ring_list_adddouble(out, @floatFromInt(bm.xoff));
    R.ring_list_adddouble(out, @floatFromInt(bm.yoff));
    R.ring_list_addstring2(out, bm.gray.ptr, @intCast(bm.gray.len));
    R.ring_vm_api_retlist(p, out);
}

// ---------------- GR2b display list (one model, two renderers)
//
// Colors cross as PACKED 0xRRGGBBAA doubles: a 32-bit value is exact in
// f64 (2^53 headroom), and one argument beats four. Point lists cross FLAT
// ([x0,y0,x1,y1,...]) -- one shape of list to get wrong instead of two.

fn packedColor(p: *anyopaque, n: c_int) u32 {
    const v = gn(p, n);
    if (v < 0 or v > 4294967295.0) return 0;
    return @intFromFloat(v);
}

fn flatPoints(p: *anyopaque, n: c_int) ?[]f64 {
    const lst = R.gl(p, n) orelse return null;
    const cnt: usize = @intCast(R.ringListSize(lst));
    if (cnt == 0) return null;
    const out = allocator.alloc(f64, cnt) catch return null;
    for (0..cnt) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse {
            out[i] = 0;
            continue;
        };
        out[i] = R.ring_item_getnumber(item);
    }
    return out;
}

fn ring_SceneNew(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneNew(gn(p, 1), gn(p, 2))));
}

fn ring_SceneFree(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneFree(@intFromFloat(gn(p, 1)))));
}

fn ring_SceneClear(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneClear(@intFromFloat(gn(p, 1)), packedColor(p, 2))));
}

fn ring_SceneRect(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneRect(@intFromFloat(gn(p, 1)), gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5), packedColor(p, 6))));
}

fn ring_SceneRectGradient(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneRectGradient(
        @intFromFloat(gn(p, 1)),
        gn(p, 2),
        gn(p, 3),
        gn(p, 4),
        gn(p, 5),
        packedColor(p, 6),
        packedColor(p, 7),
        gn(p, 8) != 0,
    )));
}

fn ring_SceneCircle(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneCircle(@intFromFloat(gn(p, 1)), gn(p, 2), gn(p, 3), gn(p, 4), packedColor(p, 5))));
}

fn ring_SceneLine(p: *anyopaque) callconv(.c) void {
    const pts = [_]f64{ gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5) };
    rn(p, @floatFromInt(scene.sceneStroke(@intFromFloat(gn(p, 1)), &pts, gn(p, 6), packedColor(p, 7))));
}

fn ring_ScenePolyline(p: *anyopaque) callconv(.c) void {
    const pts = flatPoints(p, 2) orelse {
        rn(p, scene.BAD_ARG);
        return;
    };
    defer allocator.free(pts);
    rn(p, @floatFromInt(scene.sceneStroke(@intFromFloat(gn(p, 1)), pts, gn(p, 3), packedColor(p, 4))));
}

fn ring_ScenePolygon(p: *anyopaque) callconv(.c) void {
    const pts = flatPoints(p, 2) orelse {
        rn(p, scene.BAD_ARG);
        return;
    };
    defer allocator.free(pts);
    rn(p, @floatFromInt(scene.scenePolygon(@intFromFloat(gn(p, 1)), pts, packedColor(p, 3))));
}

// SceneMesh(hScene, aVerts, aIndices) -> 0 or a refusal code.
// aVerts is flat x,y,r,g,b,a per vertex (pixel space, 0..255 channels);
// aIndices is 0-based triangle indices. The shape a UI toolkit emits: it
// has already tessellated, so the display list takes the triangles rather
// than pretending they are rectangles.
fn ring_SceneMesh(p: *anyopaque) callconv(.c) void {
    const verts = flatPoints(p, 2) orelse {
        rn(p, scene.BAD_ARG);
        return;
    };
    defer allocator.free(verts);
    const idx = flatPoints(p, 3) orelse {
        rn(p, scene.BAD_ARG);
        return;
    };
    defer allocator.free(idx);

    const vf = allocator.alloc(f32, verts.len) catch {
        rn(p, scene.BAD_ARG);
        return;
    };
    defer allocator.free(vf);
    for (verts, 0..) |v, i| vf[i] = @floatCast(v);

    const iu = allocator.alloc(u32, idx.len) catch {
        rn(p, scene.BAD_ARG);
        return;
    };
    defer allocator.free(iu);
    // A negative or fractional index is a caller error, not a cast: clamp
    // to something sceneMesh's range check will REFUSE rather than wrap.
    for (idx, 0..) |v, i| iu[i] = if (v < 0) std.math.maxInt(u32) else @intFromFloat(v);

    rn(p, @floatFromInt(scene.sceneMesh(@intFromFloat(gn(p, 1)), vf, iu)));
}

fn ring_SceneText(p: *anyopaque) callconv(.c) void {
    const str = getStr(p, 3);
    rn(p, @floatFromInt(scene.sceneText(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        str,
        gn(p, 4),
        gn(p, 5),
        gn(p, 6),
        packedColor(p, 7),
    )));
}

// SceneTextXT(nId, hFont, cStr, nX, nY, nSize, colour, bVertical) -- the
// same text, flowing down a column when the last argument is 1.
fn ring_SceneTextXT(p: *anyopaque) callconv(.c) void {
    const str = getStr(p, 3);
    rn(p, @floatFromInt(scene.sceneTextXT(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        str,
        gn(p, 4),
        gn(p, 5),
        gn(p, 6),
        packedColor(p, 7),
        gn(p, 8) != 0,
    )));
}

// SceneTextJustified(nId, hFont, cStr, nX, nY, nSize, colour, nWidth) --
// the same text, STRETCHED to fill nWidth: kashida inside the Arabic
// words first, the remainder shared over the spaces. A width of zero, or
// one narrower than the text, leaves the line at its natural width.
fn ring_SceneTextJustified(p: *anyopaque) callconv(.c) void {
    const str = getStr(p, 3);
    rn(p, @floatFromInt(scene.sceneTextJust(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        str,
        gn(p, 4),
        gn(p, 5),
        gn(p, 6),
        packedColor(p, 7),
        false,
        gn(p, 8),
    )));
}

fn ring_SceneCommandCount(p: *anyopaque) callconv(.c) void {
    rn(p, scene.sceneCommandCount(@intFromFloat(gn(p, 1))));
}

// SceneStats(id) -> [commands, shapeVerts, textVerts, drawSegments, builds,
//                    vertexUploads]
fn ring_SceneStats(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    if (scene.sceneStats(@intFromFloat(gn(p, 1)))) |st| {
        for (st) |v| R.ring_list_adddouble(out, v);
    }
    R.ring_vm_api_retlist(p, out);
}

// SceneToSvg(id) -> SVG text ("" on a stale handle). NEVER needs a device.
fn ring_SceneToSvg(p: *anyopaque) callconv(.c) void {
    const svg = scene.sceneToSvg(@intFromFloat(gn(p, 1))) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    if (svg) |s| {
        defer allocator.free(s);
        R.ring_vm_api_retstring2(p, s.ptr, @intCast(s.len));
    } else {
        R.ring_vm_api_retstring2(p, "", 0);
    }
}

// SceneToPng(id, nLevel) -> PNG bytes ("" when there is no device -- and
// that refusal is COUNTED, so a face can fall to the SVG tier knowing why)
// GpuSceneSetView(nId, nX, nY, nW, nH) -> 1/0
//
// Render-region: the scene draws the rectangle (x, y, w, h) of itself into
// a target of that size. Width 0 restores the whole picture. This is the
// one engine addition tiling needs -- and the same one a screen viewer
// panning a huge diagram needs, so panning and printing are one feature.
// GpuSceneSetPickTag(nId, nTag)
//
// Everything drawn after this belongs to nTag. The display list knows
// shapes, not identities -- this is how a face lends it one, so that a
// click can be answered as "Web A" rather than "a rounded rectangle".
fn ring_SceneSetPickTag(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneSetPickTag(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)))));
}

// GpuSceneSetSvgIdent(nId, cName, cClasses) -> 1/0
//
// Everything drawn after this is ONE element of the DOCUMENT, named cName
// and carrying the space-separated classes cClasses. Both empty clears it.
//
// A pick tag answers a POINTER -- what is under this pixel. This answers a
// READER OF THE FILE, which a tag cannot do: a tag is a number chosen at
// draw time, and a consumer contract needs a name that survives being
// written out and read back somewhere else. BPMN's L18/L19 is the contract
// that asked for it.
//
// Answers 0 for a name that is not an XML name -- refused rather than
// escaped, because a mangled identifier is discovered by the consumer and a
// refused one is discovered here.
fn ring_SceneSetSvgIdent(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneSetSvgIdent(
        @intFromFloat(gn(p, 1)),
        getStr(p, 2),
        getStr(p, 3),
    )));
}

// GpuScenePick(nId, nX, nY, nTol) -> tag under the point, 0 for paper
fn ring_ScenePick(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.scenePick(@intFromFloat(gn(p, 1)), gn(p, 2), gn(p, 3), gn(p, 4))));
}

fn ring_SceneSetView(p: *anyopaque) callconv(.c) void {
    const okv = scene.sceneSetView(@intFromFloat(gn(p, 1)), gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5));
    rn(p, if (okv) 1 else 0);
}

// WHAT THE ENCODER SAW AND WHAT IT DECIDED -- prompt 29's third question,
// "is there a fidelity report worth returning alongside the bytes". For a
// LOSSLESS encoder the fidelity is not in question, so what is worth
// returning is the DECISION: how many colours the picture actually held, the
// colour type that bought, and which filters the rows chose. A caller who
// knows can act; a caller who knows nothing cannot.
//   -> [ colors, colorType, bytes, none, sub, up, avg, paeth ]
fn ring_PngLastStat(p: *anyopaque) callconv(.c) void {
    const st = render.pngLastStat();
    const lst = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(lst, @floatFromInt(st.colors));
    R.ring_list_adddouble(lst, @floatFromInt(st.color_type));
    R.ring_list_adddouble(lst, @floatFromInt(st.bytes));
    for (st.filters) |f| R.ring_list_adddouble(lst, @floatFromInt(f));
    R.ring_vm_api_retlist(p, lst);
}

// SceneToPngSS(id, level, ss) -> PNG bytes, supersampled ss times each way
// and box-averaged down. ss=1 is the plain render.
fn ring_SceneToPngSS(p: *anyopaque) callconv(.c) void {
    var ss: i64 = @intFromFloat(gn(p, 3));
    if (ss < 1) ss = 1;
    if (ss > 4) ss = 4;
    const png = scene.sceneToPngSS(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intCast(ss)) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    if (png) |b| {
        defer allocator.free(b);
        R.ring_vm_api_retstring2(p, b.ptr, @intCast(b.len));
    } else {
        R.ring_vm_api_retstring2(p, "", 0);
    }
}

fn ring_SceneToPng(p: *anyopaque) callconv(.c) void {
    const png = scene.sceneToPng(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2))) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    if (png) |b| {
        defer allocator.free(b);
        R.ring_vm_api_retstring2(p, b.ptr, @intCast(b.len));
    } else {
        R.ring_vm_api_retstring2(p, "", 0);
    }
}

// SceneToPixels(id) -> raw RGBA8 of the GPU tier (the parity witness:
// the same bytes the PNG encodes, before compression can be blamed)
fn ring_SceneToPixelsSS(p: *anyopaque) callconv(.c) void {
    var ss: i64 = @intFromFloat(gn(p, 2));
    if (ss < 1) ss = 1;
    if (ss > 4) ss = 4;
    const px = scene.sceneToPixelsSS(@intFromFloat(gn(p, 1)), @intCast(ss)) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    if (px) |b| {
        defer allocator.free(b);
        R.ring_vm_api_retstring2(p, b.ptr, @intCast(b.len));
    } else {
        R.ring_vm_api_retstring2(p, "", 0);
    }
}

fn ring_SceneToPixels(p: *anyopaque) callconv(.c) void {
    const px = scene.sceneToPixels(@intFromFloat(gn(p, 1))) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    if (px) |b| {
        defer allocator.free(b);
        R.ring_vm_api_retstring2(p, b.ptr, @intCast(b.len));
    } else {
        R.ring_vm_api_retstring2(p, "", 0);
    }
}

// AtlasStats() -> [w, h, entries, uploads]
fn ring_AtlasStats(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    for (atlas.stats()) |v| R.ring_list_adddouble(out, v);
    R.ring_vm_api_retlist(p, out);
}

fn ring_AtlasReset(p: *anyopaque) callconv(.c) void {
    atlas.reset();
    rn(p, 1);
}

// CircleSegments(nRadius) -> the tessellation count the error bound picks
// (exposed so a guard can check the sagitta claim arithmetically)
fn ring_CircleSegments(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.circleSegments(gn(p, 1))));
}

// ---------------- GR3 meshes and the 3D scene

fn ring_MeshCube(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gmesh.buildCube(@floatCast(gn(p, 1)))));
}

fn ring_MeshSphere(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gmesh.buildSphere(@floatCast(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)))));
}

fn ring_MeshTorus(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gmesh.buildTorus(@floatCast(gn(p, 1)), @floatCast(gn(p, 2)),
        @intFromFloat(gn(p, 3)), @intFromFloat(gn(p, 4)))));
}

fn ring_MeshPlane(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gmesh.buildPlane(@floatCast(gn(p, 1)))));
}

fn ring_MeshFromObj(p: *anyopaque) callconv(.c) void {
    const src = getStr(p, 1);
    rn(p, @floatFromInt(gmesh.loadObj(src)));
}

// MeshCustom(aComps, aVerts, aIndices) -> id. The §3b hinge from Ring:
// any attribute layout, and everything downstream adapts.
fn ring_MeshCustom(p: *anyopaque) callconv(.c) void {
    const comps_l = R.gl(p, 1) orelse {
        rn(p, 0);
        return;
    };
    const nc: usize = @intCast(R.ringListSize(comps_l));
    if (nc == 0 or nc > gmesh.MAX_ATTRS) {
        rn(p, 0);
        return;
    }
    var comps: [gmesh.MAX_ATTRS]u8 = undefined;
    for (0..nc) |i| {
        const item = R.ring_list_getitem_gc(null, comps_l, @intCast(i + 1)) orelse {
            rn(p, 0);
            return;
        };
        comps[i] = @intFromFloat(R.ring_item_getnumber(item));
    }
    const verts = flatPoints(p, 2) orelse {
        rn(p, 0);
        return;
    };
    defer allocator.free(verts);
    const idxs = flatPoints(p, 3) orelse {
        rn(p, 0);
        return;
    };
    defer allocator.free(idxs);
    const vf = allocator.alloc(f32, verts.len) catch {
        rn(p, 0);
        return;
    };
    defer allocator.free(vf);
    for (verts, 0..) |v, i| vf[i] = @floatCast(v);
    const iu = allocator.alloc(u32, idxs.len) catch {
        rn(p, 0);
        return;
    };
    defer allocator.free(iu);
    for (idxs, 0..) |v, i| iu[i] = @intFromFloat(v);
    rn(p, @floatFromInt(gmesh.buildCustom(comps[0..nc], vf, iu)));
}

fn ring_MeshFree(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(gmesh.meshFree(@intFromFloat(gn(p, 1)))));
}

// MeshStats(id) -> [vertices, indices, attributes, strideFloats, cFormat]
fn ring_MeshStats(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const out = R.ring_vm_api_newlist(p) orelse return;
    const nv = gmesh.vertexCount(id);
    if (nv < 0) {
        R.ring_vm_api_retlist(p, out);
        return;
    }
    R.ring_list_adddouble(out, nv);
    R.ring_list_adddouble(out, gmesh.indexCount(id));
    R.ring_list_adddouble(out, gmesh.attrCount(id));
    R.ring_list_adddouble(out, gmesh.strideFloats(id));
    var fbuf: [32]u8 = undefined;
    if (gmesh.formatString(id, &fbuf)) |f| {
        R.ring_list_addstring2(out, f.ptr, @intCast(f.len));
    }
    R.ring_vm_api_retlist(p, out);
}

fn vec3At(p: *anyopaque, n: c_int) gm.Vec3 {
    return .{ .x = @floatCast(gn(p, n)), .y = @floatCast(gn(p, n + 1)), .z = @floatCast(gn(p, n + 2)) };
}

fn ring_Scene3dNew(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.sceneNew(gn(p, 1), gn(p, 2))));
}

fn ring_Scene3dFree(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.sceneFree(@intFromFloat(gn(p, 1)))));
}

fn ring_Scene3dClear(p: *anyopaque) callconv(.c) void {
    const col = packedColor(p, 2);
    rn(p, @floatFromInt(s3d.setClear(
        @intFromFloat(gn(p, 1)),
        @as(f32, @floatFromInt((col >> 24) & 0xff)) / 255.0,
        @as(f32, @floatFromInt((col >> 16) & 0xff)) / 255.0,
        @as(f32, @floatFromInt((col >> 8) & 0xff)) / 255.0,
        @as(f32, @floatFromInt(col & 0xff)) / 255.0,
    )));
}

// Scene3dCamera(id, ex,ey,ez, tx,ty,tz, fovDeg, near, far)
fn ring_Scene3dCamera(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.setCamera(
        @intFromFloat(gn(p, 1)),
        vec3At(p, 2),
        vec3At(p, 5),
        @floatCast(gn(p, 8)),
        @floatCast(gn(p, 9)),
        @floatCast(gn(p, 10)),
    )));
}

// Scene3dLight(id, dx,dy,dz, nRGB, nAmbientRGB)
fn ring_Scene3dLight(p: *anyopaque) callconv(.c) void {
    const lc = packedColor(p, 5);
    const am = packedColor(p, 6);
    rn(p, @floatFromInt(s3d.setLight(
        @intFromFloat(gn(p, 1)),
        vec3At(p, 2),
        @as(f32, @floatFromInt((lc >> 24) & 0xff)) / 255.0,
        @as(f32, @floatFromInt((lc >> 16) & 0xff)) / 255.0,
        @as(f32, @floatFromInt((lc >> 8) & 0xff)) / 255.0,
        @as(f32, @floatFromInt((am >> 24) & 0xff)) / 255.0,
        @as(f32, @floatFromInt((am >> 16) & 0xff)) / 255.0,
        @as(f32, @floatFromInt((am >> 8) & 0xff)) / 255.0,
    )));
}

fn transformFrom(p: *anyopaque, base: c_int) gm.Transform {
    var tr = gm.Transform{};
    tr.position = vec3At(p, base);
    const axis = vec3At(p, base + 3);
    const angle: f32 = @floatCast(gn(p, base + 6));
    if (axis.length() > 0 and angle != 0) {
        tr.rotation = gm.Quat.fromAxisAngle(axis, angle * std.math.pi / 180.0);
    }
    const sx: f32 = @floatCast(gn(p, base + 7));
    const sy: f32 = @floatCast(gn(p, base + 8));
    const sz: f32 = @floatCast(gn(p, base + 9));
    tr.scale = .{ .x = if (sx == 0) 1 else sx, .y = if (sy == 0) 1 else sy, .z = if (sz == 0) 1 else sz };
    return tr;
}

// Scene3dAdd(id, hMesh, px,py,pz, ax,ay,az, angleDeg, sx,sy,sz, nRGBA) -> index
fn ring_Scene3dAdd(p: *anyopaque) callconv(.c) void {
    const col = packedColor(p, 13);
    rn(p, s3d.addInstance(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        transformFrom(p, 3),
        .{
            @as(f32, @floatFromInt((col >> 24) & 0xff)) / 255.0,
            @as(f32, @floatFromInt((col >> 16) & 0xff)) / 255.0,
            @as(f32, @floatFromInt((col >> 8) & 0xff)) / 255.0,
            @as(f32, @floatFromInt(col & 0xff)) / 255.0,
        },
    ));
}

// Scene3dSetTransform(id, nIndex, px,py,pz, ax,ay,az, angleDeg, sx,sy,sz)
// The §3b door from Ring: writes transform state, nothing else.
fn ring_Scene3dSetTransform(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.setTransform(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        transformFrom(p, 3),
    )));
}

fn ring_Scene3dSetColor(p: *anyopaque) callconv(.c) void {
    const col = packedColor(p, 3);
    rn(p, @floatFromInt(s3d.setInstanceColor(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        .{
            @as(f32, @floatFromInt((col >> 24) & 0xff)) / 255.0,
            @as(f32, @floatFromInt((col >> 16) & 0xff)) / 255.0,
            @as(f32, @floatFromInt((col >> 8) & 0xff)) / 255.0,
            @as(f32, @floatFromInt(col & 0xff)) / 255.0,
        },
    )));
}

// Scene3dStats(id) -> [instances, meshesResident, drawCalls, geometryUploads,
//                      transformUploads]
fn ring_Scene3dStats(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    if (s3d.stats(@intFromFloat(gn(p, 1)))) |st| {
        for (st) |v| R.ring_list_adddouble(out, v);
    }
    R.ring_vm_api_retlist(p, out);
}

// ---------------- GR4: the f32 math, reachable from Ring
// (the challenge pass's gap 4 -- a caller wanting its own camera had to
// re-derive lookAt/perspective by hand). Matrices cross as flat lists of
// 16 numbers in COLUMN-MAJOR order, the same layout the shaders read.

fn matFrom(p: *anyopaque, n: c_int) ?gm.Mat4 {
    const lst = R.gl(p, n) orelse return null;
    if (R.ringListSize(lst) != 16) return null;
    var m = gm.Mat4{ .m = @splat(0) };
    for (0..16) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse return null;
        m.m[i] = @floatCast(R.ring_item_getnumber(item));
    }
    return m;
}

fn retMat(p: *anyopaque, m: gm.Mat4) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    for (m.m) |v| R.ring_list_adddouble(out, v);
    R.ring_vm_api_retlist(p, out);
}

fn ring_Mat4LookAt(p: *anyopaque) callconv(.c) void {
    retMat(p, gm.Mat4.lookAt(vec3At(p, 1), vec3At(p, 4), vec3At(p, 7)));
}

fn ring_Mat4Perspective(p: *anyopaque) callconv(.c) void {
    const fov: f32 = @floatCast(gn(p, 1) * std.math.pi / 180.0);
    retMat(p, gm.Mat4.perspective(fov, @floatCast(gn(p, 2)), @floatCast(gn(p, 3)), @floatCast(gn(p, 4))));
}

fn ring_Mat4Mul(p: *anyopaque) callconv(.c) void {
    const a = matFrom(p, 1) orelse return;
    const b = matFrom(p, 2) orelse return;
    retMat(p, a.mul(b));
}

// Mat4Project(aM, x, y, z, nW, nH) -> [screenX, screenY, depth, bVisible]
// The perspective divide made explicit -- w <= 0 means behind the camera,
// which is a real answer, not a NaN.
fn ring_Mat4Project(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const m = matFrom(p, 1) orelse {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    const v = gm.Vec3{ .x = @floatCast(gn(p, 2)), .y = @floatCast(gn(p, 3)), .z = @floatCast(gn(p, 4)) };
    const w: f64 = gn(p, 5);
    const h: f64 = gn(p, 6);
    const c4 = m.mulPoint4(v);
    if (c4[3] <= 0) {
        R.ring_list_adddouble(out, 0);
        R.ring_list_adddouble(out, 0);
        R.ring_list_adddouble(out, 0);
        R.ring_list_adddouble(out, 0); // not visible
        R.ring_vm_api_retlist(p, out);
        return;
    }
    const nx = c4[0] / c4[3];
    const ny = c4[1] / c4[3];
    const nz = c4[2] / c4[3];
    R.ring_list_adddouble(out, (nx * 0.5 + 0.5) * w);
    R.ring_list_adddouble(out, (1.0 - (ny * 0.5 + 0.5)) * h);
    R.ring_list_adddouble(out, nz);
    R.ring_list_adddouble(out, 1);
    R.ring_vm_api_retlist(p, out);
}

// WgslFragment(cSpec) -> the generated material shader, or "" (reason via
// WgslError). Pure text: a material can be authored and inspected with no
// device, exactly like a kernel.
fn ring_WgslFragment(p: *anyopaque) callconv(.c) void {
    const spec = getStr(p, 1);
    var buf: [8192]u8 = undefined;
    const n = wgsl.stz_gpu_wgsl_fragment(spec.ptr, @floatFromInt(spec.len), &buf, buf.len);
    if (n < 0) {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    }
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

// Scene3dSetMaterial(id, cWgsl, aParams) -> status. aParams is the
// declared colours (4 numbers each, in declaration order) then the
// declared scalars. An empty shader clears back to the built-in shading.
fn ring_Scene3dSetMaterial(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    const shader = getStr(p, 2);
    var params: [s3d.MAX_MAT_FLOATS]f32 = @splat(0);
    var np: usize = 0;
    if (R.gl(p, 3)) |lst| {
        const cnt: usize = @intCast(R.ringListSize(lst));
        if (cnt > s3d.MAX_MAT_FLOATS) {
            rn(p, gpu.BAD_ARG);
            return;
        }
        for (0..cnt) |i| {
            const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse continue;
            params[i] = @floatCast(R.ring_item_getnumber(item));
        }
        np = cnt;
    }
    rn(p, @floatFromInt(s3d.setMaterial(id, shader, params[0..np])));
}

// Scene3dSetMaterialTextures(hScene, aTextureIds) -> status
fn ring_Scene3dSetMaterialTextures(p: *anyopaque) callconv(.c) void {
    const id: i64 = @intFromFloat(gn(p, 1));
    var ids: [4]i64 = @splat(0);
    var n: usize = 0;
    if (R.gl(p, 2)) |lst| {
        const cnt: usize = @intCast(R.ringListSize(lst));
        if (cnt > ids.len) {
            rn(p, gpu.BAD_ARG);
            return;
        }
        for (0..cnt) |i| {
            const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse continue;
            ids[i] = @intFromFloat(R.ring_item_getnumber(item));
        }
        n = cnt;
    }
    rn(p, @floatFromInt(s3d.setMaterialTextures(id, ids[0..n])));
}

fn ring_Scene3dMaterialTextureCount(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.materialTextureCount(@intFromFloat(gn(p, 1)))));
}

fn ring_Scene3dHasMaterial(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.hasMaterial(@intFromFloat(gn(p, 1)))));
}

fn ring_Scene3dInstanceBuffer(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.instanceBuffer(@intFromFloat(gn(p, 1)))));
}

fn ring_Scene3dInstanceStride(p: *anyopaque) callconv(.c) void {
    rn(p, s3d.instanceStrideFloats());
}

fn ring_Scene3dSetGpuDriven(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.setGpuDriven(@intFromFloat(gn(p, 1)), gn(p, 2) != 0)));
}

fn ring_Scene3dIsGpuDriven(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.isGpuDriven(@intFromFloat(gn(p, 1)))));
}

fn ring_Scene3dToPixels(p: *anyopaque) callconv(.c) void {
    const px = s3d.sceneToPixels(@intFromFloat(gn(p, 1))) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    if (px) |b| {
        defer allocator.free(b);
        R.ring_vm_api_retstring2(p, b.ptr, @intCast(b.len));
    } else {
        R.ring_vm_api_retstring2(p, "", 0);
    }
}

fn ring_Scene3dToPng(p: *anyopaque) callconv(.c) void {
    const png = s3d.sceneToPng(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2))) catch {
        R.ring_vm_api_retstring2(p, "", 0);
        return;
    };
    if (png) |b| {
        defer allocator.free(b);
        R.ring_vm_api_retstring2(p, b.ptr, @intCast(b.len));
    } else {
        R.ring_vm_api_retstring2(p, "", 0);
    }
}

// ---- GR5 presentation -------------------------------------------------

fn ring_SurfaceNew(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(surf.stz_gpu_surface_new(gn(p, 1), gn(p, 2), gn(p, 3), gn(p, 4))));
}

fn ring_SurfaceFree(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(surf.stz_gpu_surface_free(@intFromFloat(gn(p, 1)))));
}

fn ring_SurfaceResize(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(surf.stz_gpu_surface_resize(@intFromFloat(gn(p, 1)), gn(p, 2), gn(p, 3))));
}

fn ring_SurfaceSetPresentMode(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(surf.stz_gpu_surface_set_present_mode(@intFromFloat(gn(p, 1)), gn(p, 2))));
}

fn ring_SurfaceAcquire(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(surf.stz_gpu_surface_acquire(@intFromFloat(gn(p, 1)))));
}

fn ring_SurfacePresent(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(surf.stz_gpu_surface_present(@intFromFloat(gn(p, 1)))));
}

fn ring_SurfaceFormatName(p: *anyopaque) callconv(.c) void {
    var buf: [32]u8 = undefined;
    const n = surf.stz_gpu_surface_format_name(@intFromFloat(gn(p, 1)), &buf, buf.len);
    R.ring_vm_api_retstring2(p, &buf, @intCast(n));
}

fn ring_SurfaceStat(p: *anyopaque) callconv(.c) void {
    rn(p, surf.stz_gpu_surface_stat(@intFromFloat(gn(p, 1)), gn(p, 2)));
}

fn ring_SceneResize(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneResize(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)))));
}

fn ring_SceneCircleStroke(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneCircleStroke(@intFromFloat(gn(p, 1)),
        gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5), @intFromFloat(gn(p, 6)))));
}

// Perceptual colour (C1). Ramp steps and Oklab lightness, so the shade
// algebra stops being sRGB arithmetic.
fn ring_ColorRampStep(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(pcolor.stz_color_ramp_step(@intFromFloat(gn(p, 1)), gn(p, 2))));
}

fn ring_ColorMixOklab(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(pcolor.stz_color_mix_oklab(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), gn(p, 3))));
}

fn ring_ColorMute(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(pcolor.stz_color_mute(@intFromFloat(gn(p, 1)), gn(p, 2), gn(p, 3))));
}

fn ring_ColorLightness(p: *anyopaque) callconv(.c) void {
    rn(p, pcolor.stz_color_lightness(@intFromFloat(gn(p, 1))));
}

fn ring_ContrastWcag(p: *anyopaque) callconv(.c) void {
    rn(p, pcolor.stz_color_contrast_wcag(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2))));
}

fn ring_ContrastApca(p: *anyopaque) callconv(.c) void {
    rn(p, pcolor.stz_color_contrast_apca(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2))));
}

fn ring_ColorHue(p: *anyopaque) callconv(.c) void {
    rn(p, pcolor.stz_color_hue(@intFromFloat(gn(p, 1))));
}

// The one colour distance (HARNESS-COLOURDIST-ONCE-01): Oklab units, black to white 1.0.
fn ring_ColorDistance(p: *anyopaque) callconv(.c) void {
    rn(p, pcolor.stz_color_distance(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2))));
}

// Nearest named colour (REQ-04 item 4). Arguments: the colour 0xRRGGBB, a list of the caller's table colours
// 0xRRGGBB, the tolerance and the margin, both in Oklab units. Answer: [ answer, first, second, d1, d2 ] where
// answer is 0 none, 1 name, 2 ambiguous; first and second are 1-based places in the table, 0 when there is none.
fn ring_ColorNearest(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const c: u32 = @intFromFloat(gn(p, 1));
    const tol = gn(p, 3);
    const margin = gn(p, 4);
    var len: usize = 0;
    const lst = R.gl(p, 2);
    if (lst) |l| len = @intCast(R.ringListSize(l));
    const table = allocator.alloc(u32, len) catch {
        R.ring_vm_api_retlist(p, out);
        return;
    };
    defer allocator.free(table);
    if (lst) |l| {
        for (0..len) |i| {
            const item = R.ring_list_getitem_gc(null, l, @intCast(i + 1)) orelse {
                table[i] = 0;
                continue;
            };
            const v = R.ring_item_getnumber(item);
            table[i] = if (v < 0 or v > 16777215) 0 else @intFromFloat(v);
        }
    }
    const r = pcolor.nearestColour(c, table, tol, margin);
    R.ring_list_adddouble(out, @floatFromInt(@intFromEnum(r.answer)));
    R.ring_list_adddouble(out, if (len >= 1) @floatFromInt(r.first + 1) else 0);
    R.ring_list_adddouble(out, if (len >= 2) @floatFromInt(r.second + 1) else 0);
    R.ring_list_adddouble(out, if (len >= 1) r.d1 else -1);
    R.ring_list_adddouble(out, if (len >= 2) r.d2 else -1);
    R.ring_vm_api_retlist(p, out);
}

fn ring_ColorChroma(p: *anyopaque) callconv(.c) void {
    rn(p, pcolor.stz_color_chroma(@intFromFloat(gn(p, 1))));
}

fn ring_SceneRoundRect(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneRoundRect(@intFromFloat(gn(p, 1)),
        gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5), gn(p, 6), @intFromFloat(gn(p, 7)))));
}

fn ring_SceneRoundRectStroke(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneRoundRectStroke(@intFromFloat(gn(p, 1)),
        gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5), gn(p, 6), gn(p, 7), @intFromFloat(gn(p, 8)))));
}

fn ring_SceneEllipse(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneEllipse(@intFromFloat(gn(p, 1)),
        gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5), @intFromFloat(gn(p, 6)))));
}

fn ring_SceneEllipseStroke(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneEllipseStroke(@intFromFloat(gn(p, 1)),
        gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5), gn(p, 6), @intFromFloat(gn(p, 7)))));
}

fn ring_SceneDrawOverTarget(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(@intFromBool(scene.sceneDrawOverTarget(
        @intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)),
        @intFromFloat(gn(p, 3)), @intFromFloat(gn(p, 4)), @intFromFloat(gn(p, 5))))));
}

// SceneImage(hScene, x, y, w, h, iw, ih, cRgbaBytes, nTint)
fn ring_SceneImage(p: *anyopaque) callconv(.c) void {
    const px = getStr(p, 8);
    rn(p, @floatFromInt(scene.sceneImage(
        @intFromFloat(gn(p, 1)),
        gn(p, 2), gn(p, 3), gn(p, 4), gn(p, 5),
        @intFromFloat(gn(p, 6)), @intFromFloat(gn(p, 7)),
        px, @intFromFloat(gn(p, 9)))));
}

fn ring_SceneReset(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(scene.sceneReset(@intFromFloat(gn(p, 1)))));
}

/// tfmt is passed as the surface reports it, so a scene drawn to a window
/// compiles for the window's actual format instead of guessing.
fn ring_SceneDrawToTarget(p: *anyopaque) callconv(.c) void {
    const okd = scene.sceneDrawToTarget(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        @intFromFloat(gn(p, 3)),
        @intFromFloat(gn(p, 4)),
        @intFromFloat(gn(p, 5)),
    );
    rn(p, if (okd) 1 else 0);
}

fn ring_Scene3dSetParent(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(s3d.setParent(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), @intFromFloat(gn(p, 3)))));
}

fn ring_Scene3dHierarchyDepth(p: *anyopaque) callconv(.c) void {
    rn(p, s3d.hierarchyDepth(@intFromFloat(gn(p, 1))));
}

fn ring_Scene3dCyclesRefused(p: *anyopaque) callconv(.c) void {
    rn(p, s3d.cyclesRefused(@intFromFloat(gn(p, 1))));
}

// -> [x, y, z] world position, the witness that a child FOLLOWED its parent
fn ring_Scene3dWorldPosition(p: *anyopaque) callconv(.c) void {
    var xyz: [3]f32 = @splat(0);
    const st = s3d.worldPosition(@intFromFloat(gn(p, 1)), @intFromFloat(gn(p, 2)), &xyz);
    const out = R.ring_vm_api_newlist(p) orelse return;
    if (st == s3d.OK) {
        for (xyz) |v| R.ring_list_adddouble(out, @floatCast(v));
    }
    R.ring_vm_api_retlist(p, out);
}

fn ring_Scene3dDrawToTarget(p: *anyopaque) callconv(.c) void {
    const okd = s3d.sceneDrawToTarget(
        @intFromFloat(gn(p, 1)),
        @intFromFloat(gn(p, 2)),
        @intFromFloat(gn(p, 3)),
        @intFromFloat(gn(p, 4)),
        @intFromFloat(gn(p, 5)),
    );
    rn(p, if (okd) 1 else 0);
}

pub const regs = [_]R.Reg{
    .{ .name = "stzenginegpusurfacenew", .func = &ring_SurfaceNew },
    .{ .name = "stzenginegpusurfacefree", .func = &ring_SurfaceFree },
    .{ .name = "stzenginegpusurfaceresize", .func = &ring_SurfaceResize },
    .{ .name = "stzenginegpusurfacesetpresentmode", .func = &ring_SurfaceSetPresentMode },
    .{ .name = "stzenginegpusurfaceacquire", .func = &ring_SurfaceAcquire },
    .{ .name = "stzenginegpusurfacepresent", .func = &ring_SurfacePresent },
    .{ .name = "stzenginegpusurfaceformatname", .func = &ring_SurfaceFormatName },
    .{ .name = "stzenginegpusurfacestat", .func = &ring_SurfaceStat },
    .{ .name = "stzenginegpusceneresize", .func = &ring_SceneResize },
    .{ .name = "stzenginegpuscenecirclestroke", .func = &ring_SceneCircleStroke },
    .{ .name = "stzenginecolorrampstep", .func = &ring_ColorRampStep },
    .{ .name = "stzenginecolormixoklab", .func = &ring_ColorMixOklab },
    .{ .name = "stzenginecolormute", .func = &ring_ColorMute },
    .{ .name = "stzenginecolorlightness", .func = &ring_ColorLightness },
    .{ .name = "stzenginecolorcontrastwcag", .func = &ring_ContrastWcag },
    .{ .name = "stzenginecolorcontrastapca", .func = &ring_ContrastApca },
    .{ .name = "stzenginecolorhue", .func = &ring_ColorHue },
    .{ .name = "stzenginecolorchroma", .func = &ring_ColorChroma },
    .{ .name = "stzenginecolordistance", .func = &ring_ColorDistance },
    .{ .name = "stzenginecolornearest", .func = &ring_ColorNearest },
    .{ .name = "stzenginegpusceneroundrect", .func = &ring_SceneRoundRect },
    .{ .name = "stzenginegpusceneroundrectstroke", .func = &ring_SceneRoundRectStroke },
    .{ .name = "stzenginegpusceneellipse", .func = &ring_SceneEllipse },
    .{ .name = "stzenginegpusceneellipsestroke", .func = &ring_SceneEllipseStroke },
    .{ .name = "stzenginegpuscenedrawovertarget", .func = &ring_SceneDrawOverTarget },
    .{ .name = "stzenginegpusceneimage", .func = &ring_SceneImage },
    .{ .name = "stzenginegpuscenereset", .func = &ring_SceneReset },
    .{ .name = "stzenginegpuscenedrawtotarget", .func = &ring_SceneDrawToTarget },
    .{ .name = "stzenginegpuscene3dsetparent", .func = &ring_Scene3dSetParent },
    .{ .name = "stzenginegpuscene3dhierarchydepth", .func = &ring_Scene3dHierarchyDepth },
    .{ .name = "stzenginegpuscene3dcyclesrefused", .func = &ring_Scene3dCyclesRefused },
    .{ .name = "stzenginegpuscene3dworldposition", .func = &ring_Scene3dWorldPosition },
    .{ .name = "stzenginegpuscene3ddrawtotarget", .func = &ring_Scene3dDrawToTarget },
    .{ .name = "stzenginegpuinit", .func = &ring_Init },
    .{ .name = "stzenginegpuframebegin", .func = &ring_FrameBegin },
    .{ .name = "stzenginegpuframeend", .func = &ring_FrameEnd },
    .{ .name = "stzenginegpuframeactive", .func = &ring_FrameActive },
    .{ .name = "stzenginegpushutdown", .func = &ring_Shutdown },
    .{ .name = "stzenginegpuisavailable", .func = &ring_IsAvailable },
    .{ .name = "stzenginegpuadaptercount", .func = &ring_AdapterCount },
    .{ .name = "stzenginegpuadaptername", .func = &ring_AdapterName },
    .{ .name = "stzenginegpuselectadapter", .func = &ring_SelectAdapter },
    .{ .name = "stzenginegpuselectedadapter", .func = &ring_SelectedAdapter },
    .{ .name = "stzenginegpusetvrambudget", .func = &ring_SetVramBudget },
    .{ .name = "stzenginegpuvrambudget", .func = &ring_VramBudget },
    .{ .name = "stzenginegpuvraminuse", .func = &ring_VramInUse },
    .{ .name = "stzenginegpusettilelimit", .func = &ring_SetTileLimit },
    .{ .name = "stzenginegputilelimit", .func = &ring_TileLimit },
    .{ .name = "stzenginegpucounter", .func = &ring_Counter },
    .{ .name = "stzenginegpuclosehooks", .func = &ring_CloseHooks },
    .{ .name = "stzenginegpuprocessmemory", .func = &ring_ProcessMemory },
    .{ .name = "stzenginegpulease", .func = &ring_Lease },
    .{ .name = "stzenginegpusimulatedeviceloss", .func = &ring_SimulateDeviceLoss },
    .{ .name = "stzenginegpucountersreset", .func = &ring_CountersReset },
    .{ .name = "stzenginegpulasterror", .func = &ring_LastError },
    .{ .name = "stzenginegpufirsterror", .func = &ring_FirstError },
    .{ .name = "stzenginegpuerrorclear", .func = &ring_ErrorClear },
    .{ .name = "stzenginegpubuffernew", .func = &ring_BufferNew },
    .{ .name = "stzenginegpubufferfree", .func = &ring_BufferFree },
    .{ .name = "stzenginegpubuffersize", .func = &ring_BufferSize },
    .{ .name = "stzenginegpubufferuploadlist", .func = &ring_BufferUploadList },
    .{ .name = "stzenginegpubufferuploadlistu32", .func = &ring_BufferUploadListU32 },
    .{ .name = "stzenginegpubufferdownloadlist", .func = &ring_BufferDownloadList },
    .{ .name = "stzenginegpuhostversion", .func = &ring_HostVersion },
    .{ .name = "stzenginegpuhostgroup", .func = &ring_HostGroup },
    .{ .name = "stzenginegpuhostmargin", .func = &ring_HostMargin },
    .{ .name = "stzenginegpuhostdefaultband", .func = &ring_HostDefaultBand },
    .{ .name = "stzenginegpuhostdefaultreps", .func = &ring_HostDefaultReps },
    .{ .name = "stzenginegpuhostgroups", .func = &ring_HostGroups },
    .{ .name = "stzenginegpuhosthiddencount", .func = &ring_HostHiddenCount },
    .{ .name = "stzenginegpuhosthiddenlen", .func = &ring_HostHiddenLen },
    .{ .name = "stzenginegpuhostparamsbytes", .func = &ring_HostParamsBytes },
    .{ .name = "stzenginegpuhosthiddeninput", .func = &ring_HostHiddenInput },
    .{ .name = "stzenginegpuspecinlen", .func = &ring_SpecInLen },
    .{ .name = "stzenginegpuspecoutlen", .func = &ring_SpecOutLen },
    .{ .name = "stzenginegpubufferfilli32", .func = &ring_BufferFillI32 },
    .{ .name = "stzenginegpubufferdownloadi32list", .func = &ring_BufferDownloadI32List },
    .{ .name = "stzenginegpuspecoutatomic", .func = &ring_SpecOutAtomic },
    .{ .name = "stzenginegpuspecoutsize", .func = &ring_SpecOutSize },
    .{ .name = "stzenginegpuspecoutidentity", .func = &ring_SpecOutIdentity },
    .{ .name = "stzenginegpukernelcompile", .func = &ring_KernelCompile },
    .{ .name = "stzenginegpudispatch", .func = &ring_Dispatch },
    .{ .name = "stzenginegpusync", .func = &ring_Sync },
    .{ .name = "stzenginegpubatchbegin", .func = &ring_BatchBegin },
    .{ .name = "stzenginegpubatchend", .func = &ring_BatchEnd },
    .{ .name = "stzenginegpubatchactive", .func = &ring_BatchActive },
    .{ .name = "stzenginegpucalibset", .func = &ring_CalibSet },
    .{ .name = "stzenginegpucalibget", .func = &ring_CalibGet },
    .{ .name = "stzenginegpushoulddispatch", .func = &ring_ShouldDispatch },
    // GK1 the shaped store
    .{ .name = "stzenginegpucalibfill", .func = &ring_CalibFill },
    .{ .name = "stzenginegpucalibsetshaped", .func = &ring_CalibSetShaped },
    .{ .name = "stzenginegpucalibfillshaped", .func = &ring_CalibFillShaped },
    .{ .name = "stzenginegpucalibgetshaped", .func = &ring_CalibGetShaped },
    .{ .name = "stzenginegpucalibestimateshaped", .func = &ring_CalibEstimateShaped },
    .{ .name = "stzenginegpucalibrouteshaped", .func = &ring_CalibRouteShaped },
    .{ .name = "stzenginegpushoulddispatchshaped", .func = &ring_ShouldDispatchShaped },
    .{ .name = "stzenginegpushapeclass", .func = &ring_ShapeClass },
    .{ .name = "stzenginegpuopmatmul", .func = &ring_OpMatmul },
    .{ .name = "stzenginegpuoppairdist", .func = &ring_OpPairDist },
    .{ .name = "stzenginegpuopaxpby", .func = &ring_OpAxpby },
    .{ .name = "stzenginegpuopmul", .func = &ring_OpMul },
    .{ .name = "stzenginegpuopscaleinplace", .func = &ring_OpScaleInPlace },
    .{ .name = "stzenginegpuopsoftmax", .func = &ring_OpSoftmax },
    .{ .name = "stzenginegpuopsum", .func = &ring_OpSum },
    .{ .name = "stzenginegpuopdot", .func = &ring_OpDot },
    .{ .name = "stzenginegpuoptopk", .func = &ring_OpTopK },
    .{ .name = "stzenginegpuwgslelementwise", .func = &ring_WgslElementwise },
    .{ .name = "stzenginegpuwgslerror", .func = &ring_WgslError },
    .{ .name = "stzenginegpudispatchparams", .func = &ring_DispatchParams },
    // GK0 the checker
    .{ .name = "stzenginegpuverify", .func = &ring_Verify },
    .{ .name = "stzenginegpuverifyresult", .func = &ring_VerifyResult },
    .{ .name = "stzenginegpuverifyspec", .func = &ring_VerifySpec },
    .{ .name = "stzenginegpuverifyerror", .func = &ring_VerifyError },
    .{ .name = "stzenginegpuverifyroofline", .func = &ring_VerifyRoofline },
    .{ .name = "stzenginegpufeature", .func = &ring_Feature },
    .{ .name = "stzenginegpufoundrysplitk", .func = &ring_FoundrySplitK },
    .{ .name = "stzenginegpufoundrysplitkresult", .func = &ring_FoundrySplitKResult },
    .{ .name = "stzenginegpufuzzrun", .func = &ring_FuzzRun },
    .{ .name = "stzenginegpuspecsanitizenext", .func = &ring_SpecSanitizeNext },
    .{ .name = "stzenginegpusanitizereport", .func = &ring_SanitizeReport },
    .{ .name = "stzenginegpusanitizecount", .func = &ring_SanitizeCount },
    .{ .name = "stzenginegpusanitizeline", .func = &ring_SanitizeLine },
    .{ .name = "stzenginegpufuzzresult", .func = &ring_FuzzResult },
    .{ .name = "stzenginegpufuzzfirst", .func = &ring_FuzzFirst },
    .{ .name = "stzenginegpufuzzcase", .func = &ring_FuzzCase },
    .{ .name = "stzenginegpufuzzlog", .func = &ring_FuzzLog },
    .{ .name = "stzenginegpufoundrymatmulf16", .func = &ring_FoundryMatmulF16 },
    .{ .name = "stzenginegpufoundryf16result", .func = &ring_FoundryF16Result },
    .{ .name = "stzenginegpuspeceval", .func = &ring_SpecEval },
    .{ .name = "stzenginegpuspecflops", .func = &ring_SpecFlops },
    .{ .name = "stzenginegpuspecevalflops", .func = &ring_SpecEvalFlops },
    .{ .name = "stzenginegpuspecoutwidth", .func = &ring_SpecOutWidth },
    .{ .name = "stzenginegpuspecinwidth", .func = &ring_SpecInWidth },
    .{ .name = "stzenginegpuverifyjudge", .func = &ring_VerifyJudge },
    .{ .name = "stzenginegpuverifyjudgeflops", .func = &ring_VerifyJudgeFlops },
    .{ .name = "stzenginegpuverifydeclareflops", .func = &ring_VerifyDeclareFlops },
    .{ .name = "stzenginegpuverifypeakgflops", .func = &ring_VerifyPeakGflops },
    .{ .name = "stzenginegpuverifypeakmeasuredgflops", .func = &ring_VerifyPeakMeasuredGflops },
    .{ .name = "stzenginegpuverifypeakset", .func = &ring_VerifyPeakSet },
    .{ .name = "stzenginegpuwake", .func = &ring_Wake },
    // GK2 the foundry and the variant table
    // GS1 FFT convolution
    .{ .name = "stzenginegpuopconvolvereal", .func = &ring_OpConvolveReal },
    .{ .name = "stzenginegpuconvolvesize", .func = &ring_ConvolveSize },
    .{ .name = "stzenginegpuopscan", .func = &ring_OpScan },
    .{ .name = "stzenginegpuscandispatches", .func = &ring_ScanDispatches },
    .{ .name = "stzenginegpuopcompact", .func = &ring_OpCompact },
    .{ .name = "stzenginegpuopcompactwhere", .func = &ring_OpCompactWhere },
    .{ .name = "stzenginegpucompactdispatches", .func = &ring_CompactDispatches },
    .{ .name = "stzenginegpucompactrelease", .func = &ring_CompactRelease },
    .{ .name = "stzenginegpuopsort", .func = &ring_OpSort },
    .{ .name = "stzenginegpuopsortpairs", .func = &ring_OpSortPairs },
    .{ .name = "stzenginegpuopargsort", .func = &ring_OpArgSort },
    .{ .name = "stzenginegpusortdispatches", .func = &ring_SortDispatches },
    .{ .name = "stzenginegpusortrelease", .func = &ring_SortRelease },
    .{ .name = "stzenginegpuopsegscan", .func = &ring_OpSegScan },
    .{ .name = "stzenginegpuopsegreduce", .func = &ring_OpSegReduce },
    .{ .name = "stzenginegpusegscandispatches", .func = &ring_SegScanDispatches },
    .{ .name = "stzenginegpusegscanrelease", .func = &ring_SegScanRelease },
    .{ .name = "stzenginegpuopspmv", .func = &ring_OpSpmv },
    .{ .name = "stzenginegpuopspmvlanes", .func = &ring_OpSpmvLanes },
    .{ .name = "stzenginegpuspmvplan", .func = &ring_SpmvPlan },
    .{ .name = "stzenginegpuopspmvbinned", .func = &ring_OpSpmvBinned },
    .{ .name = "stzenginegpuopspmm", .func = &ring_OpSpmm },
    .{ .name = "stzenginegpuspmvvariantfor", .func = &ring_SpmvVariantFor },
    .{ .name = "stzenginegpubufferfilllcg", .func = &ring_BufferFillLcg },
    .{ .name = "stzenginegpufoundrypairdist", .func = &ring_FoundryPairdist },
    .{ .name = "stzenginegpufoundrymatmul", .func = &ring_FoundryMatmul },
    .{ .name = "stzenginegpummvariantname", .func = &ring_MmVariantName },
    .{ .name = "stzenginegpufoundryresult", .func = &ring_FoundryResult },
    .{ .name = "stzenginegpuvariantset", .func = &ring_VariantSet },
    .{ .name = "stzenginegpuvariantget", .func = &ring_VariantGet },
    .{ .name = "stzenginegpuvariantclear", .func = &ring_VariantClear },
    .{ .name = "stzenginegpuvariantname", .func = &ring_VariantName },
    // GR1 render lifecycle
    .{ .name = "stzenginegputexturenew", .func = &ring_TextureNew },
    .{ .name = "stzenginegputexturefree", .func = &ring_TextureFree },
    .{ .name = "stzenginegputexturewidth", .func = &ring_TextureWidth },
    .{ .name = "stzenginegputextureheight", .func = &ring_TextureHeight },
    .{ .name = "stzenginegputexturewrite", .func = &ring_TextureWrite },
    .{ .name = "stzenginegpurenderpipeline", .func = &ring_RenderPipeline },
    .{ .name = "stzenginegpurenderbegin", .func = &ring_RenderBegin },
    .{ .name = "stzenginegpurenderdraw", .func = &ring_RenderDraw },
    .{ .name = "stzenginegpurenderdrawindexed", .func = &ring_RenderDrawIndexed },
    .{ .name = "stzenginegpurenderend", .func = &ring_RenderEnd },
    .{ .name = "stzenginegpurenderactive", .func = &ring_RenderActive },
    .{ .name = "stzenginegputargetread", .func = &ring_TargetRead },
    .{ .name = "stzenginegpupngencode", .func = &ring_PngEncode },
    .{ .name = "stzenginegpuimagedecode", .func = &ring_ImageDecode },
    .{ .name = "stzenginegpuimagegrid", .func = &ring_ImageGrid },
    // GR2 text pipeline
    .{ .name = "stzenginegpufontload", .func = &ring_FontLoad },
    .{ .name = "stzenginegpufontaddfallback", .func = &ring_FontAddFallback },
    .{ .name = "stzenginegpufontfallbackcount", .func = &ring_FontFallbackCount },
    .{ .name = "stzenginegpufontclearfallbacks", .func = &ring_FontClearFallbacks },
    .{ .name = "stzenginegpufontfree", .func = &ring_FontFree },
    .{ .name = "stzenginegpufontglyphcount", .func = &ring_FontGlyphCount },
    .{ .name = "stzenginegputextlayout", .func = &ring_TextLayout },
    .{ .name = "stzenginegputextlayoutxt", .func = &ring_TextLayoutXT },
    .{ .name = "stzenginegputextlayoutjustified", .func = &ring_TextLayoutJustified },
    .{ .name = "stzenginegputextrects", .func = &ring_TextRects },
    .{ .name = "stzenginegputextcaretrect", .func = &ring_TextCaretRect },
    .{ .name = "stzenginegputextindexat", .func = &ring_TextIndexAt },
    .{ .name = "stzenginegpuglyphbitmap", .func = &ring_GlyphBitmap },
    // GR2b display list
    .{ .name = "stzenginegpuscenenew", .func = &ring_SceneNew },
    .{ .name = "stzenginegpuscenefree", .func = &ring_SceneFree },
    .{ .name = "stzenginegpusceneclear", .func = &ring_SceneClear },
    .{ .name = "stzenginegpuscenerect", .func = &ring_SceneRect },
    .{ .name = "stzenginegpuscenerectgradient", .func = &ring_SceneRectGradient },
    .{ .name = "stzenginegpuscenecircle", .func = &ring_SceneCircle },
    .{ .name = "stzenginegpusceneline", .func = &ring_SceneLine },
    .{ .name = "stzenginegpuscenepolyline", .func = &ring_ScenePolyline },
    .{ .name = "stzenginegpuscenepolygon", .func = &ring_ScenePolygon },
    .{ .name = "stzenginegpuscenemesh", .func = &ring_SceneMesh },
    .{ .name = "stzenginegpuscenetext", .func = &ring_SceneText },
    .{ .name = "stzenginegpuscenetextxt", .func = &ring_SceneTextXT },
    .{ .name = "stzenginegpuscenetextjustified", .func = &ring_SceneTextJustified },
    .{ .name = "stzenginegpuscenecommandcount", .func = &ring_SceneCommandCount },
    .{ .name = "stzenginegpuscenestats", .func = &ring_SceneStats },
    .{ .name = "stzenginegpuscenetosvg", .func = &ring_SceneToSvg },
    .{ .name = "stzenginegpuscenetopng", .func = &ring_SceneToPng },
    .{ .name = "stzenginegpuscenetopngss", .func = &ring_SceneToPngSS },
    .{ .name = "stzenginepnglaststat", .func = &ring_PngLastStat },
    .{ .name = "stzenginegpuscenesetview", .func = &ring_SceneSetView },
    .{ .name = "stzenginegpuscenesetpicktag", .func = &ring_SceneSetPickTag },
    .{ .name = "stzenginegpuscenesetsvgident", .func = &ring_SceneSetSvgIdent },
    .{ .name = "stzenginegpuscenepick", .func = &ring_ScenePick },
    .{ .name = "stzenginegpuscenetopixels", .func = &ring_SceneToPixels },
    .{ .name = "stzenginegpuscenetopixelsss", .func = &ring_SceneToPixelsSS },
    .{ .name = "stzenginegpuatlasstats", .func = &ring_AtlasStats },
    .{ .name = "stzenginegpuatlasreset", .func = &ring_AtlasReset },
    .{ .name = "stzenginegpucirclesegments", .func = &ring_CircleSegments },
    // GR3 meshes + 3D scene
    .{ .name = "stzenginegpumeshcube", .func = &ring_MeshCube },
    .{ .name = "stzenginegpumeshsphere", .func = &ring_MeshSphere },
    .{ .name = "stzenginegpumeshtorus", .func = &ring_MeshTorus },
    .{ .name = "stzenginegpumeshplane", .func = &ring_MeshPlane },
    .{ .name = "stzenginegpumeshfromobj", .func = &ring_MeshFromObj },
    .{ .name = "stzenginegpumeshcustom", .func = &ring_MeshCustom },
    .{ .name = "stzenginegpumeshfree", .func = &ring_MeshFree },
    .{ .name = "stzenginegpumeshstats", .func = &ring_MeshStats },
    .{ .name = "stzenginegpuscene3dnew", .func = &ring_Scene3dNew },
    .{ .name = "stzenginegpuscene3dfree", .func = &ring_Scene3dFree },
    .{ .name = "stzenginegpuscene3dclear", .func = &ring_Scene3dClear },
    .{ .name = "stzenginegpuscene3dcamera", .func = &ring_Scene3dCamera },
    .{ .name = "stzenginegpuscene3dlight", .func = &ring_Scene3dLight },
    .{ .name = "stzenginegpuscene3dadd", .func = &ring_Scene3dAdd },
    .{ .name = "stzenginegpuscene3dsettransform", .func = &ring_Scene3dSetTransform },
    .{ .name = "stzenginegpuscene3dsetcolor", .func = &ring_Scene3dSetColor },
    .{ .name = "stzenginegpuscene3dstats", .func = &ring_Scene3dStats },
    .{ .name = "stzenginegpuscene3dtopixels", .func = &ring_Scene3dToPixels },
    .{ .name = "stzenginegpuscene3dtopng", .func = &ring_Scene3dToPng },
    // GR4: math reachable from Ring + the GPU-driven instance door
    .{ .name = "stzenginegpumat4lookat", .func = &ring_Mat4LookAt },
    .{ .name = "stzenginegpumat4perspective", .func = &ring_Mat4Perspective },
    .{ .name = "stzenginegpumat4mul", .func = &ring_Mat4Mul },
    .{ .name = "stzenginegpumat4project", .func = &ring_Mat4Project },
    .{ .name = "stzenginegpuwgslfragment", .func = &ring_WgslFragment },
    .{ .name = "stzenginegpuscene3dsetmaterial", .func = &ring_Scene3dSetMaterial },
    .{ .name = "stzenginegpuscene3dsetmaterialtextures", .func = &ring_Scene3dSetMaterialTextures },
    .{ .name = "stzenginegpuscene3dmaterialtexturecount", .func = &ring_Scene3dMaterialTextureCount },
    .{ .name = "stzenginegpuscene3dhasmaterial", .func = &ring_Scene3dHasMaterial },
    .{ .name = "stzenginegpuscene3dinstancebuffer", .func = &ring_Scene3dInstanceBuffer },
    .{ .name = "stzenginegpuscene3dinstancestride", .func = &ring_Scene3dInstanceStride },
    .{ .name = "stzenginegpuscene3dsetgpudriven", .func = &ring_Scene3dSetGpuDriven },
    .{ .name = "stzenginegpuscene3disgpudriven", .func = &ring_Scene3dIsGpuDriven },
};

pub fn registerAll(pState: *anyopaque) void {
    R.registerAll(pState, &regs);
}
