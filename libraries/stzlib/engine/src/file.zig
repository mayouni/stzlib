// Softanza Engine -- File Operations (Tier 2)
//
// Replaces QFile, QDir, QFileInfo with Zig std.fs.
// All functions use C ABI for Ring FFI compatibility.
// Paths are UTF-8 encoded.

const std = @import("std");
const builtin = @import("builtin");
const fs = std.fs;
const mem = std.mem;

const gpa = std.heap.c_allocator;


// ─── Path sanity ───
//
// Windows rejects < > " | ? * and control characters in a path component.
// Handed one, Zig's std hits an `unreachable` on the NTSTATUS that comes
// back rather than returning an error -- and an unreachable in a DLL takes
// the whole host process down, so a bad filename crashed Ring outright
// instead of returning false.
//
// This was reachable in practice: the folder listing used to mangle
// non-ASCII names to '?', and deleting from that listing handed a path full
// of wildcards straight to std.
//
// ':' '/' and '\' are NOT screened -- they are legal in a full path (drive
// letter, separators). POSIX allows everything but NUL and '/', so the
// screen only applies on Windows.
fn pathIsUsable(p: []const u8) bool {
    if (p.len == 0) return false;
    if (builtin.os.tag != .windows) return true;
    for (p) |c| {
        switch (c) {
            '<', '>', '"', '|', '?', '*' => return false,
            0...31 => return false,
            else => {},
        }
    }
    return true;
}

// ─── File Info ───

pub fn stz_file_exists(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    const stat = fs.cwd().statFile(p) catch return 0;
    _ = stat;
    return 1;
}

// The path the system opens for `path`, every symbolic link and junction followed (Windows: GetFinalPathNameByHandle
// through Zig's realpath). A caller that confines a path to a folder compares THIS against the folder's own real
// path, so a link or junction inside the folder cannot lead outside it (RADAR-GATESW49-01 (b)). Answers the bytes,
// freed with stz_file_read_free, or null when the path does not exist or cannot be opened.
pub fn stz_file_real_path(path: [*c]const u8, path_len: usize, out_len: *usize) callconv(.c) [*c]u8 {
    out_len.* = 0;
    if (path == null or path_len == 0) return null;
    if (!pathIsUsable(path[0..path_len])) return null;
    const real = fs.cwd().realpathAlloc(gpa, path[0..path_len]) catch return null;
    if (real.len == 0) {
        gpa.free(real);
        return null;
    }
    out_len.* = real.len;
    return real.ptr;
}

test "stz_file_real_path follows nothing for a plain file and answers null for a missing one" {
    var tmp = std.testing.tmpDir(.{});
    defer tmp.cleanup();
    try tmp.dir.writeFile(.{ .sub_path = "a.txt", .data = "x" });
    const dir = try tmp.dir.realpathAlloc(std.testing.allocator, ".");
    defer std.testing.allocator.free(dir);
    const full = try std.fs.path.join(std.testing.allocator, &.{ dir, "a.txt" });
    defer std.testing.allocator.free(full);
    var n: usize = 0;
    const r = stz_file_real_path(full.ptr, full.len, &n);
    try std.testing.expect(r != null);
    defer stz_file_read_free(r, n);
    try std.testing.expect(std.mem.endsWith(u8, r[0..n], "a.txt"));
    const missing = try std.fs.path.join(std.testing.allocator, &.{ dir, "none.txt" });
    defer std.testing.allocator.free(missing);
    var m: usize = 0;
    try std.testing.expect(stz_file_real_path(missing.ptr, missing.len, &m) == null);
}

pub fn stz_file_size(path: [*c]const u8, path_len: usize) callconv(.c) i64 {
    if (path == null or path_len == 0) return -1;
    if (!pathIsUsable(path[0..path_len])) return -1;
    const p = path[0..path_len];
    const stat = fs.cwd().statFile(p) catch return -1;
    return @intCast(stat.size);
}

// Last-modification time as Unix epoch SECONDS (-1 if the file is missing).
// stat.mtime is nanoseconds since the epoch; Ring formats it via
// stzDateTime([:FromEpochSeconds=...]).
pub fn stz_file_mtime(path: [*c]const u8, path_len: usize) callconv(.c) i64 {
    if (path == null or path_len == 0) return -1;
    if (!pathIsUsable(path[0..path_len])) return -1;
    const p = path[0..path_len];
    const stat = fs.cwd().statFile(p) catch return -1;
    return @intCast(@divFloor(stat.mtime, std.time.ns_per_s));
}

// ─── File Read ───

pub fn stz_file_read(path: [*c]const u8, path_len: usize, out_len: *usize) callconv(.c) [*c]u8 {
    if (path == null or path_len == 0) {
        out_len.* = 0;
        return null;
    }
    if (!pathIsUsable(path[0..path_len])) {
        out_len.* = 0;
        return null;
    }
    const p = path[0..path_len];
    const data = fs.cwd().readFileAlloc(gpa, p, 64 * 1024 * 1024) catch {
        out_len.* = 0;
        return null;
    };
    out_len.* = data.len;
    return data.ptr;
}

pub fn stz_file_read_free(ptr: [*c]u8, len: usize) callconv(.c) void {
    if (ptr != null and len > 0) {
        gpa.free(ptr[0..len]);
    }
}

// ─── File Write ───

pub fn stz_file_write(path: [*c]const u8, path_len: usize, data: [*c]const u8, data_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    const content = if (data != null and data_len > 0) data[0..data_len] else "";
    const file = fs.cwd().createFile(p, .{}) catch return 0;
    defer file.close();
    file.writeAll(content) catch return 0;
    return 1;
}

pub fn stz_file_append(path: [*c]const u8, path_len: usize, data: [*c]const u8, data_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    if (data == null or data_len == 0) return 1;
    const p = path[0..path_len];
    const file = fs.cwd().openFile(p, .{ .mode = .write_only }) catch {
        const new_file = fs.cwd().createFile(p, .{}) catch return 0;
        defer new_file.close();
        new_file.writeAll(data[0..data_len]) catch return 0;
        return 1;
    };
    defer file.close();
    file.seekFromEnd(0) catch return 0;
    file.writeAll(data[0..data_len]) catch return 0;
    return 1;
}

// ─── File Delete ───

pub fn stz_file_delete(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    fs.cwd().deleteFile(p) catch return 0;
    return 1;
}

// ─── Permissions ───
//
// These replace the shell strings `chmod a-w "<name>"` and `attrib +R
// "<name>"`, which handed the filename to a shell: a name holding `$(...)`
// ran it, and on Windows cmd.exe expanded a `%VAR%` inside the quotes before
// attrib ever saw the name. Here the path goes to the OS as a path.
// 1 = done, 0 = failed.

extern "kernel32" fn GetFileAttributesW(lpFileName: [*:0]const u16) callconv(.winapi) u32;
extern "kernel32" fn SetFileAttributesW(lpFileName: [*:0]const u16, dwFileAttributes: u32) callconv(.winapi) i32;
const WIN_ATTR_READONLY: u32 = 0x1;
const WIN_ATTR_INVALID: u32 = 0xFFFFFFFF;

/// Read-only on (flag != 0: POSIX a-w) or off (flag = 0: POSIX u+w).
pub fn stz_file_set_readonly(path: [*c]const u8, path_len: usize, flag: c_int) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    const p = path[0..path_len];
    if (!pathIsUsable(p)) return 0;
    if (builtin.os.tag == .windows) {
        const w = std.unicode.utf8ToUtf16LeAllocZ(gpa, p) catch return 0;
        defer gpa.free(w);
        const attrs = GetFileAttributesW(w.ptr);
        if (attrs == WIN_ATTR_INVALID) return 0;
        const next = if (flag != 0) attrs | WIN_ATTR_READONLY else attrs & ~WIN_ATTR_READONLY;
        return if (SetFileAttributesW(w.ptr, next) != 0) 1 else 0;
    }
    return if (flag != 0) chmodWith(p, false, 0o222) else chmodWith(p, true, 0o200);
}

// ─── Junction (Windows) ───
//
// Makes `link` a NEW folder that is an NTFS junction to the folder `target` (made absolute here), with no shell and no
// privilege: a junction is a mount-point reparse point, which any account may set on a folder it creates. A guard that
// proves a path cannot leave its folder through a junction builds its fixture with this (RADAR-GATESW49-01 (b)).
// 1 when made; 0 when `link` already exists, the target is not a folder, or the system refuses. Not Windows: 0.
extern "kernel32" fn CreateDirectoryW(lpPathName: [*:0]const u16, lpSecurityAttributes: ?*anyopaque) callconv(.winapi) i32;
extern "kernel32" fn RemoveDirectoryW(lpPathName: [*:0]const u16) callconv(.winapi) i32;
extern "kernel32" fn DeviceIoControl(h: ?*anyopaque, code: u32, in: ?*const anyopaque, in_len: u32, out: ?*anyopaque, out_len: u32, ret: *u32, ov: ?*anyopaque) callconv(.winapi) i32;

pub fn stz_dir_make_junction(link: [*c]const u8, link_len: usize, target: [*c]const u8, target_len: usize) callconv(.c) c_int {
    if (builtin.os.tag != .windows) return 0;
    if (link == null or link_len == 0 or target == null or target_len == 0) return 0;
    const lp = link[0..link_len];
    const tp = target[0..target_len];
    if (!pathIsUsable(lp) or !pathIsUsable(tp)) return 0;
    var tdir = fs.cwd().openDir(tp, .{}) catch return 0;
    tdir.close();
    const abs = fs.cwd().realpathAlloc(gpa, tp) catch return 0;
    defer gpa.free(abs);
    const sub_u8 = std.fmt.allocPrint(gpa, "\\??\\{s}", .{abs}) catch return 0;
    defer gpa.free(sub_u8);
    const sub = std.unicode.utf8ToUtf16LeAlloc(gpa, sub_u8) catch return 0;
    defer gpa.free(sub);
    const prn = std.unicode.utf8ToUtf16LeAlloc(gpa, abs) catch return 0;
    defer gpa.free(prn);
    const wl = std.unicode.utf8ToUtf16LeAllocZ(gpa, lp) catch return 0;
    defer gpa.free(wl);
    // REPARSE_DATA_BUFFER, mount point: tag, data length, reserved, four offsets/lengths, then both names NUL-ended
    const path_bytes = (sub.len + 1 + prn.len + 1) * 2;
    const data_len = 8 + path_bytes;
    if (data_len > 16 * 1024) return 0;
    const buf = gpa.alloc(u8, 8 + data_len) catch return 0;
    defer gpa.free(buf);
    @memset(buf, 0);
    std.mem.writeInt(u32, buf[0..4], 0xA0000003, .little);
    std.mem.writeInt(u16, buf[4..6], @intCast(data_len), .little);
    std.mem.writeInt(u16, buf[8..10], 0, .little);
    std.mem.writeInt(u16, buf[10..12], @intCast(sub.len * 2), .little);
    std.mem.writeInt(u16, buf[12..14], @intCast((sub.len + 1) * 2), .little);
    std.mem.writeInt(u16, buf[14..16], @intCast(prn.len * 2), .little);
    var at: usize = 16;
    for (sub) |c| {
        std.mem.writeInt(u16, buf[at..][0..2], c, .little);
        at += 2;
    }
    at += 2;
    for (prn) |c| {
        std.mem.writeInt(u16, buf[at..][0..2], c, .little);
        at += 2;
    }
    if (CreateDirectoryW(wl.ptr, null) == 0) return 0;
    // GENERIC_WRITE, share none, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
    const h = CreateFileW(wl.ptr, 0x40000000, 0, null, 3, 0x02000000 | 0x00200000, null);
    if (h == null or @intFromPtr(h) == std.math.maxInt(usize)) {
        _ = RemoveDirectoryW(wl.ptr);
        return 0;
    }
    var ret: u32 = 0;
    // FSCTL_SET_REPARSE_POINT
    const ok = DeviceIoControl(h, 0x000900A4, buf.ptr, @intCast(buf.len), null, 0, &ret, null);
    _ = CloseHandle(h);
    if (ok == 0) {
        _ = RemoveDirectoryW(wl.ptr);
        return 0;
    }
    return 1;
}

// Makes `link` a symbolic link to the file `target` (Windows: CreateSymbolicLinkW with the unprivileged flag, which
// the system honours only in Developer Mode or for an account holding the privilege). 1 when made, 0 otherwise --
// a guard skips its link scene BY NAME on 0. Not Windows: std's symLink.
extern "kernel32" fn CreateSymbolicLinkW(lpSymlinkFileName: [*:0]const u16, lpTargetFileName: [*:0]const u16, dwFlags: u32) callconv(.winapi) u8;

pub fn stz_file_make_symlink(link: [*c]const u8, link_len: usize, target: [*c]const u8, target_len: usize) callconv(.c) c_int {
    if (link == null or link_len == 0 or target == null or target_len == 0) return 0;
    const lp = link[0..link_len];
    const tp = target[0..target_len];
    if (!pathIsUsable(lp) or !pathIsUsable(tp)) return 0;
    if (builtin.os.tag != .windows) {
        fs.cwd().symLink(tp, lp, .{}) catch return 0;
        return 1;
    }
    const wl = std.unicode.utf8ToUtf16LeAllocZ(gpa, lp) catch return 0;
    defer gpa.free(wl);
    const wt = std.unicode.utf8ToUtf16LeAllocZ(gpa, tp) catch return 0;
    defer gpa.free(wt);
    // SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE
    return if (CreateSymbolicLinkW(wl.ptr, wt.ptr, 0x2) != 0) 1 else 0;
}

test "stz_dir_make_junction: a junction leads to its target, and stz_file_real_path follows it" {
    if (builtin.os.tag != .windows) return;
    var tmp = std.testing.tmpDir(.{});
    defer tmp.cleanup();
    try tmp.dir.makePath("out");
    try tmp.dir.writeFile(.{ .sub_path = "out/s.txt", .data = "x" });
    const dir = try tmp.dir.realpathAlloc(std.testing.allocator, ".");
    defer std.testing.allocator.free(dir);
    const tgt = try std.fs.path.join(std.testing.allocator, &.{ dir, "out" });
    defer std.testing.allocator.free(tgt);
    const lnk = try std.fs.path.join(std.testing.allocator, &.{ dir, "j" });
    defer std.testing.allocator.free(lnk);
    try std.testing.expectEqual(@as(c_int, 1), stz_dir_make_junction(lnk.ptr, lnk.len, tgt.ptr, tgt.len));
    try std.testing.expectEqual(@as(c_int, 0), stz_dir_make_junction(lnk.ptr, lnk.len, tgt.ptr, tgt.len));
    const via = try std.fs.path.join(std.testing.allocator, &.{ lnk, "s.txt" });
    defer std.testing.allocator.free(via);
    var n: usize = 0;
    const r = stz_file_real_path(via.ptr, via.len, &n);
    try std.testing.expect(r != null);
    defer stz_file_read_free(r, n);
    try std.testing.expect(std.mem.indexOf(u8, r[0..n], "out") != null);
}

/// Owner-executable on (POSIX u+x). Windows has no such bit: 1, as before.
pub fn stz_file_set_executable(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    const p = path[0..path_len];
    if (!pathIsUsable(p)) return 0;
    if (builtin.os.tag == .windows) return stz_file_exists(path, path_len);
    return chmodWith(p, true, 0o100);
}

fn chmodWith(p: []const u8, set: bool, bits: u32) c_int {
    if (builtin.os.tag == .windows) return 0;
    const file = fs.cwd().openFile(p, .{}) catch return 0;
    defer file.close();
    const st = file.stat() catch return 0;
    const mode: u32 = @intCast(st.mode & 0o7777);
    const next = if (set) mode | bits else mode & ~bits;
    file.chmod(@intCast(next)) catch return 0;
    return 1;
}

// -- A private file: the bytes, readable by their owner alone (SECURITY-PRIVATEFILE-01) --
//
// The read-only setters above stop a file being OVERWRITTEN; they say nothing
// about who may READ it. A key or a token written to disk for a call that
// wants a path (a TLS client key) needs the other half. Windows: the file is
// CREATED with a protected DACL granting only the owner (SDDL D:P(A;;FA;;;OW)),
// so there is no moment when it exists with the inherited, wider ACL. POSIX:
// created 0600 and chmod'ed 0600 again in case the file already existed.
// An existing file is replaced. 1 = written, 0 = failed.
const SecurityAttributes = extern struct {
    nLength: u32,
    lpSecurityDescriptor: ?*anyopaque,
    bInheritHandle: i32,
};
extern "advapi32" fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
    sddl: [*:0]const u16,
    revision: u32,
    sd: *?*anyopaque,
    size: ?*u32,
) callconv(.winapi) i32;
extern "kernel32" fn LocalFree(mem: ?*anyopaque) callconv(.winapi) ?*anyopaque;
extern "kernel32" fn CreateFileW(
    name: [*:0]const u16,
    access: u32,
    share: u32,
    sa: ?*SecurityAttributes,
    disposition: u32,
    flags: u32,
    template: ?*anyopaque,
) callconv(.winapi) ?*anyopaque;
extern "kernel32" fn WriteFile(h: ?*anyopaque, buf: [*]const u8, n: u32, written: *u32, ov: ?*anyopaque) callconv(.winapi) i32;
extern "kernel32" fn CloseHandle(h: ?*anyopaque) callconv(.winapi) i32;

// -- A file out of the system's file cache, so the next read comes from the disk (HARO-CMDLINE-SURFACE-01) --
//
// A measurement of a cold start (a model file loaded as after a restart) needs the file's pages gone from the cache.
// Windows drops them when the file is opened unbuffered (FILE_FLAG_NO_BUFFERING) and closed; nothing is read or
// written. This replaces a PowerShell line built as text, which Haro refuses from v0.75 (a shell is no command).
// 1 = done, 0 = not done (no such file, or a system where this is not done: the cache is then left as it is).
pub fn stz_file_drop_cache(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    const p = path[0..path_len];
    if (!pathIsUsable(p)) return 0;
    if (builtin.os.tag != .windows) return 0;
    const w = std.unicode.utf8ToUtf16LeAllocZ(gpa, p) catch return 0;
    defer gpa.free(w);
    const GENERIC_READ: u32 = 0x80000000;
    const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4; // read, write, delete: another process holding the file is not disturbed
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_NO_BUFFERING: u32 = 0x20000000;
    const h = CreateFileW(w.ptr, GENERIC_READ, SHARE_ALL, null, OPEN_EXISTING, FILE_FLAG_NO_BUFFERING, null);
    if (h == null or @intFromPtr(h) == std.math.maxInt(usize)) return 0;
    _ = CloseHandle(h);
    return 1;
}

pub fn stz_file_write_private(path: [*c]const u8, path_len: usize, data: [*c]const u8, data_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    const p = path[0..path_len];
    if (!pathIsUsable(p)) return 0;
    const bytes: []const u8 = if (data_len == 0) "" else data[0..data_len];
    if (builtin.os.tag == .windows) {
        const w = std.unicode.utf8ToUtf16LeAllocZ(gpa, p) catch return 0;
        defer gpa.free(w);
        const sddl = std.unicode.utf8ToUtf16LeStringLiteral("D:P(A;;FA;;;OW)");
        var sd: ?*anyopaque = null;
        if (ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, 1, &sd, null) == 0) return 0;
        defer _ = LocalFree(sd);
        var sa = SecurityAttributes{ .nLength = @sizeOf(SecurityAttributes), .lpSecurityDescriptor = sd, .bInheritHandle = 0 };
        const GENERIC_WRITE: u32 = 0x40000000;
        const CREATE_ALWAYS: u32 = 2;
        const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
        const h = CreateFileW(w.ptr, GENERIC_WRITE, 0, &sa, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, null);
        if (h == null or @intFromPtr(h) == std.math.maxInt(usize)) return 0;
        defer _ = CloseHandle(h);
        var off: usize = 0;
        while (off < bytes.len) {
            const chunk: u32 = @intCast(@min(bytes.len - off, 1 << 20));
            var wrote: u32 = 0;
            if (WriteFile(h, bytes.ptr + off, chunk, &wrote, null) == 0 or wrote == 0) return 0;
            off += wrote;
        }
        return 1;
    }
    const file = fs.cwd().createFile(p, .{ .truncate = true, .mode = 0o600 }) catch return 0;
    defer file.close();
    file.chmod(0o600) catch return 0;
    file.writeAll(bytes) catch return 0;
    return 1;
}

/// 1 when the file is read-only (Windows attribute, or no write bit at all).
pub fn stz_file_is_readonly(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    const p = path[0..path_len];
    if (!pathIsUsable(p)) return 0;
    if (builtin.os.tag == .windows) {
        const w = std.unicode.utf8ToUtf16LeAllocZ(gpa, p) catch return 0;
        defer gpa.free(w);
        const attrs = GetFileAttributesW(w.ptr);
        if (attrs == WIN_ATTR_INVALID) return 0;
        return if ((attrs & WIN_ATTR_READONLY) != 0) 1 else 0;
    }
    const st = fs.cwd().statFile(p) catch return 0;
    return if ((st.mode & 0o222) == 0) 1 else 0;
}

// ─── File Copy ───

pub fn stz_file_copy(src: [*c]const u8, src_len: usize, dst: [*c]const u8, dst_len: usize) callconv(.c) c_int {
    if (src == null or src_len == 0 or dst == null or dst_len == 0) return 0;
    if (!pathIsUsable(src[0..src_len]) or !pathIsUsable(dst[0..dst_len])) return 0;
    const s = src[0..src_len];
    const d = dst[0..dst_len];
    fs.cwd().copyFile(s, fs.cwd(), d, .{}) catch return 0;
    return 1;
}

// ─── Directory ───

pub fn stz_dir_exists(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    var dir = fs.cwd().openDir(p, .{}) catch return 0;
    dir.close();
    return 1;
}

pub fn stz_dir_create(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    fs.cwd().makeDir(p) catch return 0;
    return 1;
}

pub fn stz_dir_create_path(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    fs.cwd().makePath(p) catch return 0;
    return 1;
}

pub fn stz_dir_delete(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    fs.cwd().deleteDir(p) catch return 0;
    return 1;
}

/// A folder and everything beneath it; a folder that is not there is 1 (nothing left to take away).
/// Replaces the shell's `rmdir /s /q "<name>"` and `rm -rf "<name>"`, which handed the name to a shell.
/// 1 = gone, 0 = failed.
pub fn stz_dir_delete_tree(path: [*c]const u8, path_len: usize) callconv(.c) c_int {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    fs.cwd().deleteTree(p) catch return 0;
    return 1;
}

/// Moves a file to a new name in ONE step, replacing a file already there: a reader of the target sees the
/// old file or the new one, never neither and never part of one. Both names on one volume (a rename, never a
/// copy). Replaces the shell's `move /y` and `mv -f`; Ring's and Haro's Rename refuse an existing target.
/// 1 = moved, 0 = failed (the source is left where it was).
pub fn stz_file_replace(src: [*c]const u8, src_len: usize, dst: [*c]const u8, dst_len: usize) callconv(.c) c_int {
    if (src == null or src_len == 0 or dst == null or dst_len == 0) return 0;
    if (!pathIsUsable(src[0..src_len]) or !pathIsUsable(dst[0..dst_len])) return 0;
    fs.cwd().rename(src[0..src_len], dst[0..dst_len]) catch return 0;
    return 1;
}

// ─── Directory Counting ───

pub fn stz_dir_count_files(path: [*c]const u8, path_len: usize) callconv(.c) i32 {
    if (path == null or path_len == 0) return -1;
    if (!pathIsUsable(path[0..path_len])) return -1;
    const p = path[0..path_len];
    var dir = fs.cwd().openDir(p, .{ .iterate = true }) catch return -1;
    defer dir.close();
    var count: i32 = 0;
    var it = dir.iterate();
    while (it.next() catch null) |entry| {
        if (entry.kind == .file) count += 1;
    }
    return count;
}

pub fn stz_dir_count_dirs(path: [*c]const u8, path_len: usize) callconv(.c) i32 {
    if (path == null or path_len == 0) return -1;
    if (!pathIsUsable(path[0..path_len])) return -1;
    const p = path[0..path_len];
    var dir = fs.cwd().openDir(p, .{ .iterate = true }) catch return -1;
    defer dir.close();
    var count: i32 = 0;
    var it = dir.iterate();
    while (it.next() catch null) |entry| {
        if (entry.kind == .directory) count += 1;
    }
    return count;
}

// ─── Directory LISTING ───
//
// Ring's dir() builtin goes through the ANSI code page on Windows, so every
// byte it cannot map becomes '?'. Two files named with Arabic and CJK come
// back as the SAME string, "??.txt" -- the listing is not merely lossy, it is
// ambiguous, and a name read from it can no longer be joined back onto a path
// that opens anything.
//
// Zig's dir.iterate() goes through the wide (W) API and yields UTF-8, which
// is what the rest of this library speaks. Note the count functions above
// were already correct for exactly this reason -- counting never had to carry
// the name back out.
//
// Result is one buffer with a NUL after EVERY entry, including the last, so a
// trailing empty name (which cannot occur here, but the convention is shared
// with the string list emitters) survives the round trip. Free with
// stz_file_read_free.

fn dirListKind(path: [*c]const u8, path_len: usize, out_len: *usize, want: fs.Dir.Entry.Kind) [*c]u8 {
    out_len.* = 0;
    if (path == null or path_len == 0) return null;
    if (!pathIsUsable(path[0..path_len])) return null;

    var dir = fs.cwd().openDir(path[0..path_len], .{ .iterate = true }) catch return null;
    defer dir.close();

    var buf = std.ArrayList(u8){};
    defer buf.deinit(gpa);

    var it = dir.iterate();
    while (it.next() catch null) |entry| {
        if (entry.kind != want) continue;
        buf.appendSlice(gpa, entry.name) catch return null;
        buf.append(gpa, 0) catch return null;
    }

    const owned = buf.toOwnedSlice(gpa) catch return null;
    out_len.* = owned.len;
    return owned.ptr;
}

pub fn stz_dir_list_files(path: [*c]const u8, path_len: usize, out_len: *usize) callconv(.c) [*c]u8 {
    return dirListKind(path, path_len, out_len, .file);
}

pub fn stz_dir_list_dirs(path: [*c]const u8, path_len: usize, out_len: *usize) callconv(.c) [*c]u8 {
    return dirListKind(path, path_len, out_len, .directory);
}

// ─── Path Utilities ───

pub fn stz_path_extension(path: [*c]const u8, path_len: usize, buf: [*c]u8, buf_len: usize) callconv(.c) usize {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    // Find last dot after last separator
    var last_dot: ?usize = null;
    var last_sep: usize = 0;
    for (p, 0..) |c, i| {
        if (c == '/' or c == '\\') last_sep = i + 1;
        if (c == '.') last_dot = i;
    }
    const dot = last_dot orelse return 0;
    if (dot < last_sep) return 0;
    const ext = p[dot..];
    if (ext.len > buf_len) return 0;
    @memcpy(buf[0..ext.len], ext);
    return ext.len;
}

pub fn stz_path_basename(path: [*c]const u8, path_len: usize, buf: [*c]u8, buf_len: usize) callconv(.c) usize {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    // Find last separator (either / or \)
    var last_sep: usize = 0;
    var found = false;
    for (p, 0..) |c, i| {
        if (c == '/' or c == '\\') {
            last_sep = i + 1;
            found = true;
        }
    }
    const start = if (found) last_sep else 0;
    const base = p[start..];
    if (base.len > buf_len) return 0;
    @memcpy(buf[0..base.len], base);
    return base.len;
}

pub fn stz_path_dirname(path: [*c]const u8, path_len: usize, buf: [*c]u8, buf_len: usize) callconv(.c) usize {
    if (path == null or path_len == 0) return 0;
    if (!pathIsUsable(path[0..path_len])) return 0;
    const p = path[0..path_len];
    // Find last separator
    var last_sep: ?usize = null;
    for (p, 0..) |c, i| {
        if (c == '/' or c == '\\') last_sep = i;
    }
    const sep = last_sep orelse return 0;
    if (sep > buf_len) return 0;
    @memcpy(buf[0..sep], p[0..sep]);
    return sep;
}

// ─── Tests ───

test "file write and read" {
    const test_path = "stz_test_file.tmp";

    const ok_write = stz_file_write(test_path, test_path.len, "Hello Engine", 12);
    try std.testing.expectEqual(@as(c_int, 1), ok_write);

    try std.testing.expectEqual(@as(c_int, 1), stz_file_exists(test_path, test_path.len));
    try std.testing.expectEqual(@as(i64, 12), stz_file_size(test_path, test_path.len));

    var out_len: usize = 0;
    const data = stz_file_read(test_path, test_path.len, &out_len);
    try std.testing.expectEqual(@as(usize, 12), out_len);
    try std.testing.expect(mem.eql(u8, data[0..out_len], "Hello Engine"));
    stz_file_read_free(data, out_len);

    const ok_del = stz_file_delete(test_path, test_path.len);
    try std.testing.expectEqual(@as(c_int, 1), ok_del);
    try std.testing.expectEqual(@as(c_int, 0), stz_file_exists(test_path, test_path.len));
}

test "file append" {
    const test_path = "stz_test_append.tmp";
    _ = stz_file_write(test_path, test_path.len, "Hello", 5);
    _ = stz_file_append(test_path, test_path.len, " World", 6);

    var out_len: usize = 0;
    const data = stz_file_read(test_path, test_path.len, &out_len);
    try std.testing.expectEqual(@as(usize, 11), out_len);
    try std.testing.expect(mem.eql(u8, data[0..out_len], "Hello World"));
    stz_file_read_free(data, out_len);

    _ = stz_file_delete(test_path, test_path.len);
}

test "dir operations" {
    const test_dir = "stz_test_dir_tmp";

    try std.testing.expectEqual(@as(c_int, 1), stz_dir_create(test_dir, test_dir.len));
    try std.testing.expectEqual(@as(c_int, 1), stz_dir_exists(test_dir, test_dir.len));

    // Create a file inside
    const inner_path = "stz_test_dir_tmp/inner.txt";
    _ = stz_file_write(inner_path, inner_path.len, "test", 4);
    try std.testing.expectEqual(@as(i32, 1), stz_dir_count_files(test_dir, test_dir.len));
    try std.testing.expectEqual(@as(i32, 0), stz_dir_count_dirs(test_dir, test_dir.len));

    _ = stz_file_delete(inner_path, inner_path.len);
    try std.testing.expectEqual(@as(c_int, 1), stz_dir_delete(test_dir, test_dir.len));

    // a tree goes whole; a file is replaced in one step
    const tree = "_stz_test_tree";
    const leaf = "_stz_test_tree/a/b";
    try std.testing.expectEqual(@as(c_int, 1), stz_dir_create_path(leaf, leaf.len));
    const f1 = "_stz_test_tree/a/one.txt";
    const f2 = "_stz_test_tree/a/two.txt";
    _ = stz_file_write(f1, f1.len, "new", 3);
    _ = stz_file_write(f2, f2.len, "old", 3);
    try std.testing.expectEqual(@as(c_int, 1), stz_file_replace(f1, f1.len, f2, f2.len));
    try std.testing.expectEqual(@as(c_int, 0), stz_file_exists(f1, f1.len));
    try std.testing.expectEqual(@as(i64, 3), stz_file_size(f2, f2.len));
    try std.testing.expectEqual(@as(c_int, 0), stz_file_replace(f1, f1.len, f2, f2.len));
    try std.testing.expectEqual(@as(c_int, 0), stz_dir_delete(tree, tree.len));
    try std.testing.expectEqual(@as(c_int, 1), stz_dir_delete_tree(tree, tree.len));
    try std.testing.expectEqual(@as(c_int, 0), stz_dir_exists(tree, tree.len));
    try std.testing.expectEqual(@as(c_int, 1), stz_dir_delete_tree(tree, tree.len));
    try std.testing.expectEqual(@as(c_int, 0), stz_dir_exists(test_dir, test_dir.len));
}

test "path utilities" {
    var buf: [256]u8 = undefined;

    const ext_len = stz_path_extension("document.txt", 12, &buf, 256);
    try std.testing.expect(mem.eql(u8, buf[0..ext_len], ".txt"));

    // Our path functions handle both / and \ on all platforms
    const fwd = "path/to/file.zig";
    const base_len = stz_path_basename(fwd, fwd.len, &buf, 256);
    try std.testing.expect(mem.eql(u8, buf[0..base_len], "file.zig"));

    const dir_len = stz_path_dirname(fwd, fwd.len, &buf, 256);
    try std.testing.expect(mem.eql(u8, buf[0..dir_len], "path/to"));

    // Backslash variant
    const bck = "path\\to\\file.zig";
    const base_len2 = stz_path_basename(bck, bck.len, &buf, 256);
    try std.testing.expect(mem.eql(u8, buf[0..base_len2], "file.zig"));
}

test "nonexistent file" {
    try std.testing.expectEqual(@as(c_int, 0), stz_file_exists("no_such_file_xyz.tmp", 20));
    try std.testing.expectEqual(@as(i64, -1), stz_file_size("no_such_file_xyz.tmp", 20));
}
