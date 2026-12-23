//! The pixels a camera gives, as RGB rows from the top (camera.zig's "pixels").

#[cfg(any(target_os = "linux", test))]
fn clamp8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// One pixel of BT.601 video-range YCbCr, the rule of a camera's YUY2.
#[cfg(any(target_os = "linux", test))]
pub fn yuv_to_rgb(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let c = (i32::from(y) - 16) * 298;
    let d = i32::from(cb) - 128;
    let e = i32::from(cr) - 128;
    [clamp8((c + 409 * e + 128) >> 8), clamp8((c - 100 * d - 208 * e + 128) >> 8), clamp8((c + 516 * d + 128) >> 8)]
}

/// Two pixels in four bytes, Y0 Cb Y1 Cr, rows `stride` bytes apart.
#[cfg(any(target_os = "linux", test))]
pub fn yuyv_to_rgb(src: &[u8], w: usize, stride: usize, out: &mut [u8]) {
    for (to, row) in out.chunks_exact_mut(w * 3).zip(src.chunks(stride)) {
        for (x, px) in to.chunks_exact_mut(3).enumerate() {
            let p = (x / 2) * 4;
            px.copy_from_slice(&yuv_to_rgb(row[p + (x % 2) * 2], row[p + 1], row[p + 3]));
        }
    }
}

/// Blue, green, red and a spare byte; a negative stride means the bottom row comes first.
#[cfg(any(windows, test))]
pub fn bgrx_to_rgb(src: &[u8], w: usize, h: usize, stride: isize, out: &mut [u8]) {
    let step = stride.unsigned_abs();
    for (y, to) in out.chunks_exact_mut(w * 3).take(h).enumerate() {
        let from = if stride < 0 { h - 1 - y } else { y } * step;
        for (px, s) in to.chunks_exact_mut(3).zip(src[from..from + w * 4].chunks_exact(4)) {
            px.copy_from_slice(&[s[2], s[1], s[0]]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pixel_of_video_range_ycbcr() {
        assert_eq!(yuv_to_rgb(16, 128, 128), [0, 0, 0]);
        assert_eq!(yuv_to_rgb(235, 128, 128), [255, 255, 255]);
        assert_eq!(yuv_to_rgb(81, 90, 240), [255, 0, 0], "BT.601's red");
        assert_eq!(yuv_to_rgb(41, 240, 110), [0, 0, 255], "and blue");
    }

    #[test]
    fn rows_with_a_stride_and_from_the_bottom() {
        let src = [1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 7, 8, 9, 0, 10, 11, 12, 0, 9, 9];
        let mut out = [0u8; 12];
        bgrx_to_rgb(&src, 2, 2, 10, &mut out);
        assert_eq!(out, [3, 2, 1, 6, 5, 4, 9, 8, 7, 12, 11, 10]);
        bgrx_to_rgb(&src, 2, 2, -10, &mut out);
        assert_eq!(out, [9, 8, 7, 12, 11, 10, 3, 2, 1, 6, 5, 4]);
        yuyv_to_rgb(&[16, 128, 235, 128, 9, 9, 235, 128, 16, 128, 9, 9], 2, 6, &mut out);
        assert_eq!(out, [0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0]);
    }
}
