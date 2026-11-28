const std = @import("std");
const matrix = @import("matrix.zig");
const linalg = @import("linalg.zig");
const nmm = @import("neural_matmul.zig");
const sparse = @import("sparse.zig");
const R = @import("ring_api.zig");

const g = R.ring_vm_api_getnumber;
const rn = R.ring_vm_api_retnumber;

// Shadow the real cpointer functions: store/resolve via handle table.
fn rcp(p: *anyopaque, ptr: ?*anyopaque, _: [*:0]const u8) void {
    R.retHandle(p, ptr);
}

fn gcp(p: *anyopaque, n: c_int, _: [*:0]const u8) ?*anyopaque {
    return R.getHandle(p, n);
}

const MH: [*:0]const u8 = "StzMatrixHandle";

fn getM(p: *anyopaque, n: c_int) ?*matrix.StzMatrix {
    const ptr = gcp(p, n, MH);
    if (ptr) |raw| return @ptrCast(@alignCast(raw));
    return null;
}

fn getMC(p: *anyopaque, n: c_int) ?*const matrix.StzMatrix {
    const ptr = gcp(p, n, MH);
    if (ptr) |raw| return @ptrCast(@alignCast(raw));
    return null;
}

fn ring_New(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_new(@intFromFloat(g(p, 1)), @intFromFloat(g(p, 2)));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_Free(p: *anyopaque) callconv(.c) void {
    const raw = R.releaseHandle(p, 1);
    if (raw) |ptr| {
        const h: ?*matrix.StzMatrix = @ptrCast(@alignCast(ptr));
        nmm.noteMutation(h); // drop resident tensors before the address can recycle
        matrix.stz_matrix_free(h);
    }
}
fn ring_Rows(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(matrix.stz_matrix_rows(getMC(p, 1))));
}
fn ring_Cols(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(matrix.stz_matrix_cols(getMC(p, 1))));
}
fn ring_Set(p: *anyopaque) callconv(.c) void {
    const mm = getM(p, 1);
    nmm.noteMutation(mm);
    matrix.stz_matrix_set(mm, @intFromFloat(g(p, 2)), @intFromFloat(g(p, 3)), g(p, 4));
}
fn ring_Get(p: *anyopaque) callconv(.c) void {
    rn(p, matrix.stz_matrix_get(getMC(p, 1), @intFromFloat(g(p, 2)), @intFromFloat(g(p, 3))));
}
fn ring_Sum(p: *anyopaque) callconv(.c) void {
    rn(p, matrix.stz_matrix_sum(getMC(p, 1)));
}
fn ring_Min(p: *anyopaque) callconv(.c) void {
    rn(p, matrix.stz_matrix_min(getMC(p, 1)));
}
fn ring_Max(p: *anyopaque) callconv(.c) void {
    rn(p, matrix.stz_matrix_max(getMC(p, 1)));
}
fn ring_Mean(p: *anyopaque) callconv(.c) void {
    rn(p, matrix.stz_matrix_mean(getMC(p, 1)));
}
fn ring_AddScalar(p: *anyopaque) callconv(.c) void {
    const mm = getM(p, 1);
    nmm.noteMutation(mm);
    matrix.stz_matrix_add_scalar(mm, g(p, 2));
}
fn ring_MultiplyScalar(p: *anyopaque) callconv(.c) void {
    const mm = getM(p, 1);
    nmm.noteMutation(mm);
    matrix.stz_matrix_multiply_scalar(mm, g(p, 2));
}
// args: handle, op(0=add,1=mul), r1, r2, c1, c2, val  (rows/cols 1-based, inclusive)
fn ring_UpdateRegion(p: *anyopaque) callconv(.c) void {
    const mm = getM(p, 1);
    nmm.noteMutation(mm);
    matrix.stz_matrix_update_region(mm, @intFromFloat(g(p, 2)), @intFromFloat(g(p, 3)), @intFromFloat(g(p, 4)), @intFromFloat(g(p, 5)), @intFromFloat(g(p, 6)), g(p, 7));
}
fn ring_AddMatrix(p: *anyopaque) callconv(.c) void {
    const mm = getM(p, 1);
    nmm.noteMutation(mm);
    rn(p, @floatFromInt(matrix.stz_matrix_add_matrix(mm, getMC(p, 2))));
}
fn ring_Multiply(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_multiply(getMC(p, 1), getMC(p, 2));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MulGgml(p: *anyopaque) callconv(.c) void {
    const mres = getM(p, 3);
    nmm.noteMutation(mres); // the result write mutates arg 3
    rn(p, @floatFromInt(nmm.stz_neural_matmul_into(getMC(p, 1), getMC(p, 2), mres)));
}
fn ring_Transpose(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_transpose(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_Determinant(p: *anyopaque) callconv(.c) void {
    rn(p, matrix.stz_matrix_determinant(getMC(p, 1)));
}
fn ring_Inverse(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_inverse(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_Power(p: *anyopaque) callconv(.c) void {
    const mm = getM(p, 1);
    nmm.noteMutation(mm);
    matrix.stz_matrix_power(mm, g(p, 2));
}
// Solve Ax = b. Both arguments are matrix handles (A square n*n, b n*1) and the
// result is a new n*1 handle, or NULL for a singular A or mismatched shapes --
// the same handle-in/handle-out shape as Inverse above.
fn ring_Solve(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_solve(getMC(p, 1), getMC(p, 2));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
// Least squares for an overdetermined system: A is an m*n handle, b is m*1, the
// result is n*1 (or NULL for rank deficiency / bad shape).
fn ring_LeastSquares(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_least_squares(getMC(p, 1), getMC(p, 2));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_Cholesky(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_cholesky(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_EigenValues(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_eigenvalues(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_EigenVectors(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_eigenvectors(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_ConditionNumber(p: *anyopaque) callconv(.c) void {
    rn(p, matrix.stz_matrix_condition_number(getMC(p, 1)));
}
fn ring_Rank(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(matrix.stz_matrix_rank(getMC(p, 1))));
}
fn ring_SingularValues(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_singular_values(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_RankGeneral(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(matrix.stz_matrix_rank_general(getMC(p, 1))));
}
fn ring_ConditionGeneral(p: *anyopaque) callconv(.c) void {
    rn(p, matrix.stz_matrix_condition_general(getMC(p, 1)));
}
fn ring_PseudoInverse(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_pseudo_inverse(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_LowRank(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_low_rank(getMC(p, 1), @intFromFloat(g(p, 2)));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixPower(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_matrix_power(getMC(p, 1), g(p, 2));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_EigenReconstruct(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_eigen_reconstruct(getMC(p, 1), @intFromFloat(g(p, 2)));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_CholeskyInverse(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_cholesky_inverse(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_CholeskyFactorInverse(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_cholesky_factor_inverse(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_QrInverse(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_qr_inverse(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_LuInverse(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_lu_inverse(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_LuL(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_lu_l(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_LuU(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_lu_u(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_LuP(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_lu_p(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_QrQ(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_qr_q(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_QrR(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_qr_r(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_SqrtGeneral(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_sqrt_general(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAsec(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_asec(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAcsc(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_acsc(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAsech(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_asech(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAcsch(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_acsch(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAcot(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_acot(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAcoth(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_acoth(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixCot(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_cot(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixCoth(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_coth(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixSec(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_sec(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixCsc(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_csc(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixSech(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_sech(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixCsch(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_csch(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAsin(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_asin(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAcos(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_acos(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAsinh(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_asinh(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAcosh(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_acosh(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAtan(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_atan(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixAtanh(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_atanh(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixTan(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_tan(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixTanh(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_tanh(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixSinh(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_sinh(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixCosh(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_cosh(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixSin(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_sin(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixCos(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_cos(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixLog(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_log(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_PowerGeneral(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_power_general(getMC(p, 1), g(p, 2));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MatrixExp(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_exp(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_SchurQ(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_schur_q(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_SchurT(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_schur_t(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_SchurInverse(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_schur_inverse(getMC(p, 1));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_MinNormSolve(p: *anyopaque) callconv(.c) void {
    const ptr = matrix.stz_matrix_min_norm_solve(getMC(p, 1), getMC(p, 2));
    if (ptr) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}
fn ring_IsPositiveDefinite(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(matrix.stz_matrix_is_positive_definite(getMC(p, 1))));
}

fn ring_NewFromList(p: *anyopaque) callconv(.c) void {
    const nRows: usize = @intFromFloat(g(p, 1));
    const nCols: usize = @intFromFloat(g(p, 2));
    if (nRows == 0 or nCols == 0) {
        rcp(p, @ptrFromInt(0), MH);
        return;
    }
    if (R.ring_vm_api_islist(p, 3) == 0) {
        rcp(p, @ptrFromInt(0), MH);
        return;
    }
    const pOuterList = R.ring_vm_api_getlist(p, 3) orelse {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    const m = matrix.stz_matrix_new(@intCast(nRows), @intCast(nCols)) orelse {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    var r: usize = 0;
    while (r < nRows) : (r += 1) {
        const ri: c_uint = @intCast(r + 1);
        if (R.ring_list_islist_gc(null, pOuterList, ri) == 0) continue;
        const pRowList = R.ring_list_getlist_gc(null, pOuterList, ri) orelse continue;
        var c: usize = 0;
        while (c < nCols) : (c += 1) {
            const ci: c_uint = @intCast(c + 1);
            if (R.ring_list_isnumber_gc(null, pRowList, ci) == 0) continue;
            const pItem = R.ring_list_getitem_gc(null, pRowList, ci) orelse continue;
            const val = R.ring_item_getnumber(pItem);
            matrix.stz_matrix_set(m, @intCast(r), @intCast(c), val);
        }
    }
    rcp(p, @ptrCast(m), MH);
}

// ─── THE FULL SVD, ANY SHAPE (phase 7) ───────────────────────────────────────
//
//   StzEngineMatrixSvdFull(handle) -> [ converged, k, U (m*k), S (k), V (n*k) ]
//
// Until now only the singular VALUES reached Ring, and only for m >= n. Both are
// lifted. The wide case is NOT "transpose it and remember": the singular values of
// A and A' agree but U and V SWAP, so leaving the transpose to the caller produces
// a decomposition that multiplies back to A' rather than to A.
fn ring_SvdFull(p: *anyopaque) callconv(.c) void {
    const mat = getMC(p, 1) orelse {
        rn(p, 0);
        return;
    };
    if (mat.rows == 0 or mat.cols == 0) {
        rn(p, 0);
        return;
    }
    var d = linalg.svdAnyShape(std.heap.c_allocator, mat.data, mat.rows, mat.cols) catch {
        rn(p, 0);
        return;
    };
    defer d.deinit();

    const k = @min(mat.rows, mat.cols);
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, if (d.converged) 1 else 0);
    R.ring_list_adddouble(out, @floatFromInt(k));
    for (0..mat.rows * k) |i| R.ring_list_adddouble(out, d.u[i]);
    for (0..k) |i| R.ring_list_adddouble(out, d.values[i]);
    for (0..mat.cols * k) |i| R.ring_list_adddouble(out, d.v[i]);
    R.ring_vm_api_retlist(p, out);
}

// ---- sparse (CSR) -------------------------------------------------
// Registered HERE, in the matrix library, because the handle table is
// per-DLL: these functions take and return StzMatrix handles, so they
// have to live where those handles resolve.

fn getS(p: *anyopaque, n: c_int) ?*sparse.StzSparse {
    const ptr = gcp(p, n, MH);
    if (ptr) |raw| return @ptrCast(@alignCast(raw));
    return null;
}

// StzEngineSparseFromMatrix(matrixHandle, tol) -> sparse handle
fn ring_SparseFromMatrix(p: *anyopaque) callconv(.c) void {
    const m = getMC(p, 1) orelse {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    const sp = sparse.fromDense(std.heap.c_allocator, m, g(p, 2)) catch {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    rcp(p, @ptrCast(sp), MH);
}

fn ring_SparseFree(p: *anyopaque) callconv(.c) void {
    const raw = R.releaseHandle(p, 1);
    if (raw) |ptr| {
        const h: *sparse.StzSparse = @ptrCast(@alignCast(ptr));
        h.deinit();
    }
}

fn ring_SparseNnz(p: *anyopaque) callconv(.c) void {
    const sp = getS(p, 1) orelse {
        rn(p, 0);
        return;
    };
    rn(p, @floatFromInt(sp.nnz()));
}

fn ring_SparseDensity(p: *anyopaque) callconv(.c) void {
    const sp = getS(p, 1) orelse {
        rn(p, 0);
        return;
    };
    rn(p, sp.density());
}

fn ring_SparseRows(p: *anyopaque) callconv(.c) void {
    const sp = getS(p, 1) orelse {
        rn(p, 0);
        return;
    };
    rn(p, @floatFromInt(sp.rows));
}

fn ring_SparseCols(p: *anyopaque) callconv(.c) void {
    const sp = getS(p, 1) orelse {
        rn(p, 0);
        return;
    };
    rn(p, @floatFromInt(sp.cols));
}

// StzEngineSparseToMatrix(sparseHandle) -> matrix handle
fn ring_SparseToMatrix(p: *anyopaque) callconv(.c) void {
    const sp = getS(p, 1) orelse {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    const m = sparse.toDense(std.heap.c_allocator, sp) catch {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    rcp(p, @ptrCast(m), MH);
}

// StzEngineSparseMultiply(sparseHandle, denseHandle) -> matrix handle
fn ring_SparseMultiply(p: *anyopaque) callconv(.c) void {
    const sp = getS(p, 1) orelse {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    const b = getMC(p, 2) orelse {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    const out = sparse.spmm(std.heap.c_allocator, sp, b) catch {
        rcp(p, @ptrFromInt(0), MH);
        return;
    };
    if (out) |m| rcp(p, @ptrCast(m), MH) else rcp(p, @ptrFromInt(0), MH);
}

// NO SEPARATE MATVEC AT THE BRIDGE. A matrix-vector product is
// SparseMultiply with a 1-column B, and the two agree exactly: at n=1
// spmm's vector loop never runs and only its scalar tail executes,
// which IS the spmv inner loop. Passing the vector as an n*1 HANDLE
// also matches stz_matrix_solve, and keeps the vector out of Ring's
// boxed lists -- measured elsewhere at ~60 ms per 262k doubles, a cost
// no bridge design avoids.
//
// sparse.spmv stays in the Zig module: it is the primitive a future
// engine-side PageRank or power method wants, where nothing crosses.

fn ring_MulGgmlStats(p: *anyopaque) callconv(.c) void {
    var vals: [4]f64 = undefined;
    nmm.stz_neural_matmul_stats(&vals);
    const out = R.ring_vm_api_newlist(p) orelse return;
    for (vals) |v| R.ring_list_adddouble(out, v);
    R.ring_vm_api_retlist(p, out);
}

fn ring_MulGgmlStatsReset(p: *anyopaque) callconv(.c) void {
    nmm.stz_neural_matmul_stats_reset();
    rn(p, 1);
}

pub fn ringlib_init(p: *anyopaque) callconv(.c) void {
    const funcs = [_]R.Reg{
        .{ .name = "stzengine" ++ "sparsefrommatrix", .func = &ring_SparseFromMatrix },
        .{ .name = "stzengine" ++ "sparsefree", .func = &ring_SparseFree },
        .{ .name = "stzengine" ++ "sparsennz", .func = &ring_SparseNnz },
        .{ .name = "stzengine" ++ "sparsedensity", .func = &ring_SparseDensity },
        .{ .name = "stzengine" ++ "sparserows", .func = &ring_SparseRows },
        .{ .name = "stzengine" ++ "sparsecols", .func = &ring_SparseCols },
        .{ .name = "stzengine" ++ "sparsetomatrix", .func = &ring_SparseToMatrix },
        .{ .name = "stzengine" ++ "sparsemultiply", .func = &ring_SparseMultiply },
        .{ .name = "stzengine" ++ "matrixsvdfull", .func = &ring_SvdFull },
        .{ .name = "stzengine" ++ "matrixnew", .func = &ring_New },
        .{ .name = "stzengine" ++ "matrixfree", .func = &ring_Free },
        .{ .name = "stzengine" ++ "matrixrows", .func = &ring_Rows },
        .{ .name = "stzengine" ++ "matrixcols", .func = &ring_Cols },
        .{ .name = "stzengine" ++ "matrixset", .func = &ring_Set },
        .{ .name = "stzengine" ++ "matrixget", .func = &ring_Get },
        .{ .name = "stzengine" ++ "matrixsum", .func = &ring_Sum },
        .{ .name = "stzengine" ++ "matrixmin", .func = &ring_Min },
        .{ .name = "stzengine" ++ "matrixmax", .func = &ring_Max },
        .{ .name = "stzengine" ++ "matrixmean", .func = &ring_Mean },
        .{ .name = "stzengine" ++ "matrixaddscalar", .func = &ring_AddScalar },
        .{ .name = "stzengine" ++ "matrixmultiplyscalar", .func = &ring_MultiplyScalar },
        .{ .name = "stzengine" ++ "matrixupdateregion", .func = &ring_UpdateRegion },
        .{ .name = "stzengine" ++ "matrixaddmatrix", .func = &ring_AddMatrix },
        .{ .name = "stzengine" ++ "matrixmultiply", .func = &ring_Multiply },
        .{ .name = "stzengine" ++ "matrixtranspose", .func = &ring_Transpose },
        .{ .name = "stzengine" ++ "matrixmulggml", .func = &ring_MulGgml },
        .{ .name = "stzengine" ++ "matrixmulggmlstats", .func = &ring_MulGgmlStats },
        .{ .name = "stzengine" ++ "matrixmulggmlstatsreset", .func = &ring_MulGgmlStatsReset },
        .{ .name = "stzengine" ++ "matrixdeterminant", .func = &ring_Determinant },
        .{ .name = "stzengine" ++ "matrixinverse", .func = &ring_Inverse },
        .{ .name = "stzengine" ++ "matrixsolve", .func = &ring_Solve },
        .{ .name = "stzengine" ++ "matrixleastsquares", .func = &ring_LeastSquares },
        .{ .name = "stzengine" ++ "matrixcholesky", .func = &ring_Cholesky },
        .{ .name = "stzengine" ++ "matrixeigenvalues", .func = &ring_EigenValues },
        .{ .name = "stzengine" ++ "matrixeigenvectors", .func = &ring_EigenVectors },
        .{ .name = "stzengine" ++ "matrixconditionnumber", .func = &ring_ConditionNumber },
        .{ .name = "stzengine" ++ "matrixrank", .func = &ring_Rank },
        .{ .name = "stzengine" ++ "matrixsingularvalues", .func = &ring_SingularValues },
        .{ .name = "stzengine" ++ "matrixrankgeneral", .func = &ring_RankGeneral },
        .{ .name = "stzengine" ++ "matrixconditiongeneral", .func = &ring_ConditionGeneral },
        .{ .name = "stzengine" ++ "matrixpseudoinverse", .func = &ring_PseudoInverse },
        .{ .name = "stzengine" ++ "matrixlowrank", .func = &ring_LowRank },
        .{ .name = "stzengine" ++ "matrixmatrixpower", .func = &ring_MatrixPower },
        .{ .name = "stzengine" ++ "matrixcholeskyinverse", .func = &ring_CholeskyInverse },
        .{ .name = "stzengine" ++ "matrixqrinverse", .func = &ring_QrInverse },
        .{ .name = "stzengine" ++ "matrixluinverse", .func = &ring_LuInverse },
        .{ .name = "stzengine" ++ "matrixlul", .func = &ring_LuL },
        .{ .name = "stzengine" ++ "matrixluu", .func = &ring_LuU },
        .{ .name = "stzengine" ++ "matrixlup", .func = &ring_LuP },
        .{ .name = "stzengine" ++ "matrixqrq", .func = &ring_QrQ },
        .{ .name = "stzengine" ++ "matrixqrr", .func = &ring_QrR },
        .{ .name = "stzengine" ++ "matrixschurq", .func = &ring_SchurQ },
        .{ .name = "stzengine" ++ "matrixsqrtgeneral", .func = &ring_SqrtGeneral },
        .{ .name = "stzengine" ++ "matrixexp", .func = &ring_MatrixExp },
        .{ .name = "stzengine" ++ "matrixlog", .func = &ring_MatrixLog },
        .{ .name = "stzengine" ++ "matrixsin", .func = &ring_MatrixSin },
        .{ .name = "stzengine" ++ "matrixsinh", .func = &ring_MatrixSinh },
        .{ .name = "stzengine" ++ "matrixtan", .func = &ring_MatrixTan },
        .{ .name = "stzengine" ++ "matrixatan", .func = &ring_MatrixAtan },
        .{ .name = "stzengine" ++ "matrixasin", .func = &ring_MatrixAsin },
        .{ .name = "stzengine" ++ "matrixasec", .func = &ring_MatrixAsec },
        .{ .name = "stzengine" ++ "matrixacsc", .func = &ring_MatrixAcsc },
        .{ .name = "stzengine" ++ "matrixasech", .func = &ring_MatrixAsech },
        .{ .name = "stzengine" ++ "matrixacsch", .func = &ring_MatrixAcsch },
        .{ .name = "stzengine" ++ "matrixacot", .func = &ring_MatrixAcot },
        .{ .name = "stzengine" ++ "matrixacoth", .func = &ring_MatrixAcoth },
        .{ .name = "stzengine" ++ "matrixcot", .func = &ring_MatrixCot },
        .{ .name = "stzengine" ++ "matrixcoth", .func = &ring_MatrixCoth },
        .{ .name = "stzengine" ++ "matrixsec", .func = &ring_MatrixSec },
        .{ .name = "stzengine" ++ "matrixcsc", .func = &ring_MatrixCsc },
        .{ .name = "stzengine" ++ "matrixsech", .func = &ring_MatrixSech },
        .{ .name = "stzengine" ++ "matrixcsch", .func = &ring_MatrixCsch },
        .{ .name = "stzengine" ++ "matrixacos", .func = &ring_MatrixAcos },
        .{ .name = "stzengine" ++ "matrixasinh", .func = &ring_MatrixAsinh },
        .{ .name = "stzengine" ++ "matrixacosh", .func = &ring_MatrixAcosh },
        .{ .name = "stzengine" ++ "matrixatanh", .func = &ring_MatrixAtanh },
        .{ .name = "stzengine" ++ "matrixtanh", .func = &ring_MatrixTanh },
        .{ .name = "stzengine" ++ "matrixcosh", .func = &ring_MatrixCosh },
        .{ .name = "stzengine" ++ "matrixcos", .func = &ring_MatrixCos },
        .{ .name = "stzengine" ++ "matrixpowergeneral", .func = &ring_PowerGeneral },
        .{ .name = "stzengine" ++ "matrixschurt", .func = &ring_SchurT },
        .{ .name = "stzengine" ++ "matrixschurinverse", .func = &ring_SchurInverse },
        .{ .name = "stzengine" ++ "matrixcholeskyfactorinverse", .func = &ring_CholeskyFactorInverse },
        .{ .name = "stzengine" ++ "matrixeigenreconstruct", .func = &ring_EigenReconstruct },
        .{ .name = "stzengine" ++ "matrixminnormsolve", .func = &ring_MinNormSolve },
        .{ .name = "stzengine" ++ "matrixispositivedefinite", .func = &ring_IsPositiveDefinite },
        .{ .name = "stzengine" ++ "matrixpower", .func = &ring_Power },
        .{ .name = "stzengine" ++ "matrixnewfromlist", .func = &ring_NewFromList },
    };
    R.registerAll(p, &funcs);
}
