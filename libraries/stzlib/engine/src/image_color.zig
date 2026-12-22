// Colour by pixel, in the space that matches the eye (IM10, the vision
// harness's REQ-04 items 1 and 2).
//
// ONE DISTANCE. color.zig holds the engine's Oklab conversion and its one
// colour distance (labDistance, the Euclidean distance between two Oklab
// points; black to white is 1.0). This file writes no formula of its own: it
// walks an image and calls them. A pixel's distance here is
// stz_color_distance of its bytes, the same function of the same colours;
// compiled into two libraries, stz_image and stz_gpu, its two answers may
// differ in the last digit of a double (measured: at most 6e-17).
//
// A PIXEL'S COLOUR. Three channels are sRGB-encoded red, green and blue; one
// channel is a gray (red = green = blue); a fourth channel, alpha, is not read,
// as gray() does not read it.
//
// A REGION'S MEAN is taken in Oklab: the mean of L, of a and of b over the
// region's pixels, never of their bytes. It is the point whose squared
// distances to those pixels sum to the least, in the space the distance is
// measured in. A pixel is in a region when its mask's gray is 128 or more.

const std = @import("std");
const img = @import("image.zig");
const color = @import("color.zig");

const alloc = std.heap.c_allocator;

/// srgbToLinear of the 256 values a channel can hold.
fn linearTable() [256]f64 {
    var t: [256]f64 = undefined;
    for (&t, 0..) |*v, i| v.* = color.srgbToLinear(@as(f64, @floatFromInt(i)) / 255.0);
    return t;
}

fn labOf(im: *const img.Image, t: *const [256]f64, i: usize) color.Lab {
    const s = im.px[i * im.c ..];
    if (im.c < 3) return color.linearToOklab(t[s[0]], t[s[0]], t[s[0]]);
    return color.linearToOklab(t[s[0]], t[s[1]], t[s[2]]);
}

fn labOfRgb24(rgb: u32, t: *const [256]f64) color.Lab {
    return color.linearToOklab(t[(rgb >> 16) & 0xFF], t[(rgb >> 8) & 0xFF], t[rgb & 0xFF]);
}

/// One plane of an image in Oklab, an h x w grid: 1 is L (0 black, 1 white),
/// 2 is a (green below 0, red above), 3 is b (blue below 0, yellow above).
pub fn oklabPlane(id: i64, plane: u32) i64 {
    const im = img.get(id) orelse return img.fail("image: no such image", .{});
    if (plane < 1 or plane > 3) return img.fail("image: Oklab has planes 1 (L), 2 (a) and 3 (b), not {d}", .{plane});
    const data = alloc.alloc(f64, @as(usize, im.w) * im.h) catch return img.fail("image: out of memory", .{});
    const t = linearTable();
    for (data, 0..) |*v, i| {
        const p = labOf(im, &t, i);
        v.* = switch (plane) {
            1 => p.l,
            2 => p.a,
            else => p.b,
        };
    }
    return img.adoptGrid(im.h, im.w, data);
}

/// How far each pixel is from one colour 0xRRGGBB, an h x w grid in Oklab units.
pub fn distanceTo(id: i64, rgb: u32) i64 {
    const im = img.get(id) orelse return img.fail("image: no such image", .{});
    const data = alloc.alloc(f64, @as(usize, im.w) * im.h) catch return img.fail("image: out of memory", .{});
    const t = linearTable();
    const to = labOfRgb24(rgb, &t);
    for (data, 0..) |*v, i| v.* = color.labDistance(labOf(im, &t, i), to);
    return img.adoptGrid(im.h, im.w, data);
}

/// How far apart two images of one size are at each pixel, an h x w grid in
/// Oklab units. Their channels may differ: a gray picture has colours too.
pub fn distanceBetween(a: i64, b: i64) i64 {
    const x = img.get(a) orelse return img.fail("image: no such image", .{});
    const y = img.get(b) orelse return img.fail("image: no such image", .{});
    if (x.w != y.w or x.h != y.h) return img.fail("image: the two images differ in size", .{});
    const data = alloc.alloc(f64, @as(usize, x.w) * x.h) catch return img.fail("image: out of memory", .{});
    const t = linearTable();
    for (data, 0..) |*v, i| v.* = color.labDistance(labOf(x, &t, i), labOf(y, &t, i));
    return img.adoptGrid(x.h, x.w, data);
}

/// The mean colour of a region: [pixels in it, mean L, mean a, mean b, that
/// mean as 0xRRGGBB, its distance to `rgb`]. `mask` 0 is the whole image. The
/// distance is taken from the mean itself, before it is rounded to bytes. A
/// region with no pixel answers its count, 0, and zeros. False, with a reason,
/// for a missing image or a mask of another size.
pub fn mean(id: i64, mask: i64, rgb: u32, out: *[6]f64) bool {
    const im = img.get(id) orelse {
        _ = img.fail("image: no such image", .{});
        return false;
    };
    const mk: ?*img.Image = if (mask == 0) null else img.get(mask) orelse {
        _ = img.fail("image: no such mask", .{});
        return false;
    };
    if (mk) |m| if (m.w != im.w or m.h != im.h) {
        _ = img.fail("image: the mask and the image differ in size", .{});
        return false;
    };
    const t = linearTable();
    var n: usize = 0;
    var s = color.Lab{ .l = 0, .a = 0, .b = 0 };
    for (0..@as(usize, im.w) * im.h) |i| {
        if (mk) |m| if (img.grayOf(m, i) < 128) continue;
        const p = labOf(im, &t, i);
        s.l += p.l;
        s.a += p.a;
        s.b += p.b;
        n += 1;
    }
    if (n == 0) {
        out.* = .{ 0, 0, 0, 0, 0, 0 };
        return true;
    }
    const k: f64 = @floatFromInt(n);
    const m = color.Lab{ .l = s.l / k, .a = s.a / k, .b = s.b / k };
    out.* = .{ k, m.l, m.a, m.b, @floatFromInt(color.oklabToRgb24(m)), color.labDistance(m, labOfRgb24(rgb, &t)) };
    return true;
}

/// Where a grid's value lies from `lo` to `hi`, both included: a one-channel
/// picture, 255 there and 0 elsewhere. A value that is not a number is outside.
pub fn gridMask(gid: i64, lo: f64, hi: f64) i64 {
    const g = img.getGrid(gid) orelse return img.fail("image: no such grid", .{});
    if (g.rows == 0 or g.cols == 0) return img.fail("image: a size of {d} x {d} has no pixel", .{ g.cols, g.rows });
    const out = alloc.alloc(u8, g.data.len) catch return img.fail("image: out of memory", .{});
    for (g.data, out) |v, *o| o.* = if (v >= lo and v <= hi) 255 else 0;
    return img.adopt(@intCast(g.cols), @intCast(g.rows), 1, out);
}
