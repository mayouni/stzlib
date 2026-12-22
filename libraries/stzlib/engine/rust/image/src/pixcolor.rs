//! Colour by pixel, in the space that matches the eye: engine/src/image_color.zig (IM10, the vision harness's REQ-04
//! items 1 and 2).
//!
//! One distance: `color` is stz_gpu's own module, taken by #[path], and holds the engine's Oklab conversion and its one
//! colour distance; this file walks an image and calls them, and writes no formula of its own. Three channels are
//! sRGB-encoded red, green and blue, one channel is a gray, and alpha is not read. A region's mean is taken in Oklab,
//! over the pixels whose mask's gray is 128 or more.

use crate::color::{self, Lab};
use crate::image::{Image, NO_IMAGE, OUT_OF_MEMORY, gray_of, grid_image_size, new_blank, try_vec, with};
use crate::imcore;

type Plane = Result<(usize, usize, Vec<f64>), String>;

/// srgb_to_linear of the 256 values a channel can hold.
fn linear_table() -> [f64; 256] {
    std::array::from_fn(|i| color::srgb_to_linear(imcore::f64_of(i) / 255.0))
}

fn lab_of(im: &Image, t: &[f64; 256], i: usize) -> Lab {
    let s = &im.px[i * im.cu()..];
    let at = |k: usize| t[usize::from(s[k])];
    if im.c < 3 { color::linear_to_oklab(at(0), at(0), at(0)) } else { color::linear_to_oklab(at(0), at(1), at(2)) }
}

fn lab_of_rgb24(rgb: u32, t: &[f64; 256]) -> Lab {
    let [_, r, g, b] = rgb.to_be_bytes();
    color::linear_to_oklab(t[usize::from(r)], t[usize::from(g)], t[usize::from(b)])
}

/// One number for each pixel of an image, an h x w grid.
fn plane_of(im: &Image, f: impl Fn(usize) -> f64) -> Plane {
    let mut data = try_vec(im.wu() * im.hu(), 0.0f64).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
    for (i, v) in data.iter_mut().enumerate() {
        *v = f(i);
    }
    Ok((im.hu(), im.wu(), data))
}

/// One plane of an image in Oklab: 1 is L (0 black, 1 white), 2 is a (green below 0, red above), 3 is b (blue below 0,
/// yellow above).
pub fn oklab_plane(id: i64, plane: u32) -> i64 {
    with(|s| {
        s.grid_op(id, |im| {
            let t = linear_table();
            match plane {
                1 => plane_of(im, |i| lab_of(im, &t, i).l),
                2 => plane_of(im, |i| lab_of(im, &t, i).a),
                3 => plane_of(im, |i| lab_of(im, &t, i).b),
                _ => Err(format!("image: Oklab has planes 1 (L), 2 (a) and 3 (b), not {plane}")),
            }
        })
    })
}

/// How far each pixel is from one colour 0xRRGGBB, in Oklab units.
pub fn distance_to(id: i64, rgb: u32) -> i64 {
    with(|s| {
        s.grid_op(id, |im| {
            let t = linear_table();
            let to = lab_of_rgb24(rgb, &t);
            plane_of(im, |i| color::lab_distance(lab_of(im, &t, i), to))
        })
    })
}

/// How far apart two images of one size are at each pixel, in Oklab units. Their channels may differ.
pub fn distance_between(a: i64, b: i64) -> i64 {
    with(|s| {
        let r = match (s.images.get(a), s.images.get(b)) {
            (Some(x), Some(y)) if x.w != y.w || x.h != y.h => Err(String::from("image: the two images differ in size")),
            (Some(x), Some(y)) => {
                let t = linear_table();
                plane_of(x, |i| color::lab_distance(lab_of(x, &t, i), lab_of(y, &t, i)))
            }
            _ => Err(String::from(NO_IMAGE)),
        };
        match r {
            Ok((rows, cols, data)) => s.adopt_grid(rows, cols, data),
            Err(m) => s.fail(m),
        }
    })
}

/// The mean colour of a region: [pixels in it, mean L, mean a, mean b, that mean as 0xRRGGBB, its distance to `rgb`].
/// `mask` 0 is the whole image. The distance is taken from the mean itself, before it is rounded to bytes. A region
/// with no pixel answers zeros; None, with the reason kept, for a missing image or a mask of another size.
pub fn mean(id: i64, mask: i64, rgb: u32) -> Option<[f64; 6]> {
    with(|s| {
        let r = match (s.images.get(id), if mask == 0 { None } else { Some(s.images.get(mask)) }) {
            (None, _) => Err(NO_IMAGE),
            (_, Some(None)) => Err("image: no such mask"),
            (Some(im), Some(Some(m))) if m.w != im.w || m.h != im.h => {
                Err("image: the mask and the image differ in size")
            }
            (Some(im), mk) => Ok(mean_of(im, mk.flatten(), rgb)),
        };
        r.map_err(|m| s.fail(m)).ok()
    })
}

fn mean_of(im: &Image, mask: Option<&Image>, rgb: u32) -> [f64; 6] {
    let t = linear_table();
    let mut n: usize = 0;
    let mut s = Lab { l: 0.0, a: 0.0, b: 0.0 };
    for i in 0..im.wu() * im.hu() {
        if mask.is_some_and(|m| gray_of(m, i) < 128) {
            continue;
        }
        let p = lab_of(im, &t, i);
        s.l += p.l;
        s.a += p.a;
        s.b += p.b;
        n += 1;
    }
    if n == 0 {
        return [0.0; 6];
    }
    let k = imcore::f64_of(n);
    let m = Lab { l: s.l / k, a: s.a / k, b: s.b / k };
    [k, m.l, m.a, m.b, f64::from(color::oklab_to_rgb24(m)), color::lab_distance(m, lab_of_rgb24(rgb, &t))]
}

/// Where a grid's value lies from `lo` to `hi`, both included: a one-channel picture, 255 there and 0 elsewhere. A value
/// that is not a number is outside.
pub fn grid_mask(gid: i64, lo: f64, hi: f64) -> i64 {
    with(|s| {
        let r = match s.grids.get(gid) {
            None => Err(String::from("image: no such grid")),
            Some(g) => grid_image_size(g).and_then(|(w, h)| {
                let mut out = new_blank(w, h, 1).ok_or_else(|| String::from(OUT_OF_MEMORY))?;
                for (o, &v) in out.iter_mut().zip(&g.data) {
                    *o = if v >= lo && v <= hi { 255 } else { 0 };
                }
                Ok((w, h, 1, out))
            }),
        };
        s.made(r)
    })
}
