//! The nineteen natives of the group written by hand: each answers a LIST (of numbers, of points, of codes), which
//! stz_seam does not answer yet. Their arguments are read through `stz_seam::call` like a generated native's -- the
//! count is checked, a refusal names the native -- and the list is made through the host's own callbacks (haro
//! vm/src/native.zig, HostApi), as db/src/native.rs makes its rows. A number crosses as list_push_num, which Haro keeps
//! an integer when it is whole, as the Zig bridge's ring_list_adddouble does.
//!
//! When the seam gains list answers, these natives become declarations in seam.decl and this file goes.

use crate::{codes, geom, image, lens, ops, pixcolor, thin};
use std::ffi::c_int;
use stz_seam::{Answer, Args, RppVal, TAG_LIST, call, host};

/// A value of a list answer.
enum Lv {
    Num(f64),
    Text(Vec<u8>),
    List(Vec<Lv>),
}

fn nums(v: &[f64]) -> Vec<Lv> {
    v.iter().map(|&x| Lv::Num(x)).collect()
}

fn points(v: &[[f64; 2]]) -> Vec<Lv> {
    v.iter().map(|p| Lv::List(nums(p))).collect()
}

/// Makes the host list of `items`; null when the host cannot make one.
fn make(items: &[Lv]) -> *mut std::ffi::c_void {
    let Some(h) = host() else { return std::ptr::null_mut() };
    // SAFETY: list_new is Haro's; the list it answers holds one reference, passed on to the caller.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return list;
    }
    for it in items {
        match it {
            // SAFETY: list_push_num is Haro's, given the list made above.
            Lv::Num(x) => unsafe { (h.list_push_num)(list, *x) },
            Lv::Text(t) => {
                let n = u32::try_from(t.len()).unwrap_or(u32::MAX);
                // SAFETY: list_push_str copies n bytes of t, which lives for the call.
                unsafe { (h.list_push_str)(list, t.as_ptr(), n) };
            }
            Lv::List(inner) => {
                let sub = make(inner);
                if sub.is_null() {
                    return list;
                }
                // SAFETY: list_push_list is Haro's: the inner list's reference passes to the outer list.
                unsafe { (h.list_push_list)(list, sub) };
            }
        }
    }
    list
}

/// Writes the list into the answer slot; leaves `out` as it is when the host cannot make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, items: &[Lv]) {
    let list = make(items);
    if list.is_null() {
        return;
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else { return };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// Runs a native whose answer is a list: `body` reads the arguments and answers the items.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn listing(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args) -> Result<Vec<Lv>, stz_seam::Refusal>,
) -> c_int {
    let mut items: Vec<Lv> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = body(a)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot.
        unsafe { answer_list(out, &items) };
    }
    rc
}

/// codes(image) -> [ [kind, text, [x, y, ...], error, borders] ... ], 0-based points; [] for no code or no image
///
/// # Safety
/// As every native: `args`, `argc` and `out` as Haro passes them.
pub unsafe extern "C" fn codes(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagecodes", args, argc, out, |a| {
            a.expect(1)?;
            let id = a.i64(1)?;
            let found = image::with(|s| codes::scan(s, id, None)).unwrap_or_default();
            Ok(found
                .into_iter()
                .map(|c| Lv::List(vec![Lv::Text(c.kind.as_bytes().to_vec()), Lv::Text(c.text), Lv::List(nums(&c.pts)), Lv::Num(c.sigma), Lv::Num(crate::imcore::f64_of(c.edges))]))
                .collect())
        })
    }
}

/// lensfit(views "sx sy x y;...|...", w, h) -> [f, cx, cy, k1, k2, p1, p2, k3, rms, worst, reach]; [] when no lens is found
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn lens_fit(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagelensfit", args, argc, out, |a| {
            a.expect(3)?;
            let (w, h) = (usize::try_from(a.u32(2)?).unwrap_or(0), usize::try_from(a.u32(3)?).unwrap_or(0));
            let fit = lens::fit_text(a.bytes(1)?, w, h);
            Ok(fit
                .map(|f| {
                    let l = f.lens;
                    nums(&[l.f, l.cx, l.cy, l.k1, l.k2, l.p1, l.p2, l.k3, f.rms, f.worst, f.reach])
                })
                .unwrap_or_default())
        })
    }
}

/// lenspoints(points, lens, to straight) -> [[x, y], ...], [] in the place of a point with no answer
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn lens_points(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagelenspoints", args, argc, out, |a| {
            a.expect(3)?;
            let back = a.f64(3)? != 0.0;
            let Some(l) = lens::finite::<8>(a.bytes(2)?).and_then(|v| lens::lens_of(&v)) else { return Ok(Vec::new()) };
            Ok(geom::points_of(a.bytes(1)?)
                .into_iter()
                .map(|p| if back { lens::to_straight(&l, p) } else { lens::to_bent(&l, p) })
                .map(|q| Lv::List(q.map(|v| nums(&v)).unwrap_or_default()))
                .collect())
        })
    }
}

/// lenscodes(image, lens) -> the rows of codes, their places in the straight picture, and sixth what lensrefit is given
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn lens_codes(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagelenscodes", args, argc, out, |a| {
            a.expect(2)?;
            let id = a.i64(1)?;
            let Some(l) = lens::finite::<8>(a.bytes(2)?).and_then(|v| lens::lens_of(&v)) else { return Ok(Vec::new()) };
            let found = image::with(|s| codes::scan(s, id, Some(l))).unwrap_or_default();
            Ok(found
                .into_iter()
                .map(|c| {
                    let known = c.known().into_bytes();
                    Lv::List(vec![
                        Lv::Text(c.kind.as_bytes().to_vec()),
                        Lv::Text(c.text),
                        Lv::List(nums(&c.pts)),
                        Lv::Num(c.sigma),
                        Lv::Num(crate::imcore::f64_of(c.edges)),
                        Lv::Text(known),
                    ])
                })
                .collect())
        })
    }
}

/// curves(image) -> [ [closed, [x, y, width, ...]], ... ]; [ [-1, []] ] when there is no answer
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn curves(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagecurves", args, argc, out, |a| {
            a.expect(1)?;
            let Some(found) = thin::curves(a.i64(1)?) else {
                return Ok(vec![Lv::List(vec![Lv::Num(-1.0), Lv::List(Vec::new())])]);
            };
            Ok(found
                .into_iter()
                .map(|c| Lv::List(vec![Lv::Num(f64::from(u8::from(c.closed))), Lv::List(nums(c.places.as_flattened()))]))
                .collect())
        })
    }
}

/// lensrefit(image, lens, known) -> [[points, sigma, borders], ...], one for each code between the ';' of known
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn lens_refit(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagelensrefit", args, argc, out, |a| {
            a.expect(3)?;
            let id = a.i64(1)?;
            let Some(l) = lens::finite::<8>(a.bytes(2)?).and_then(|v| lens::lens_of(&v)) else { return Ok(Vec::new()) };
            let known = a.bytes(3)?;
            Ok(image::with(|s| codes::refit(s, id, l, known))
                .into_iter()
                .map(|c| match c {
                    Some(c) => Lv::List(vec![Lv::List(nums(&c.pts)), Lv::Num(c.sigma), Lv::Num(crate::imcore::f64_of(c.edges))]),
                    None => Lv::List(vec![Lv::List(Vec::new()), Lv::Num(-1.0), Lv::Num(0.0)]),
                })
                .collect())
        })
    }
}

/// gridmeanbymask(grid, mask, level) -> [mean inside, mean outside]; [] on a mismatch
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn grid_mean_by_mask(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagegridmeanbymask", args, argc, out, |a| {
            a.expect(3)?;
            let r = image::grid_mean_by_mask(a.i64(1)?, a.i64(2)?, a.i64(3)?);
            Ok(r.map(|v| nums(&v)).unwrap_or_default())
        })
    }
}

/// components(image, conn8) -> [labels grid, stats grid]
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn components(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagecomponents", args, argc, out, |a| {
            a.expect(2)?;
            let r = ops::components(a.i64(1)?, a.finite(2)?);
            Ok(r.iter().map(|&x| Lv::Num(imcore_f(x))).collect())
        })
    }
}

/// i64 to f64 as Zig's @floatFromInt, for a handle crossing in a list as the Zig bridge's ring_list_adddouble sends it.
#[allow(clippy::cast_precision_loss)]
fn imcore_f(x: i64) -> f64 {
    x as f64
}

/// depthscore(prediction grid or 0, truth grid, mask) -> [AbsRel, delta1, valid pixels]; [] on a mismatch
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn depth_score(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagedepthscore", args, argc, out, |a| {
            a.expect(3)?;
            let r = image::depth_score(a.i64(1)?, a.i64(2)?, a.i64(3)?);
            Ok(r.map(|v| nums(&v)).unwrap_or_default())
        })
    }
}

/// textluminance(image, x0, y0, x1, y1) 0-based -> [text, background, spread, ink pixels, background pixels, split]
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn text_luminance(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagetextluminance", args, argc, out, |a| {
            a.expect(5)?;
            let (id, x0, y0, x1, y1) = (a.i64(1)?, a.i64(2)?, a.i64(3)?, a.i64(4)?, a.i64(5)?);
            let r = image::with(|s| image::text_luminance(s, id, x0, y0, x1, y1));
            Ok(r.map(|t| {
                nums(&[
                    t.fg,
                    t.bg,
                    t.spread,
                    crate::imcore::f64_of(t.n_ink),
                    crate::imcore::f64_of(t.n_bg),
                    crate::imcore::f64_of(t.t),
                ])
            })
            .unwrap_or_default())
        })
    }
}

/// gridargmax(grid) -> [row, column, value] 1-based; [] for no grid
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn grid_arg_max(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagegridargmax", args, argc, out, |a| {
            a.expect(1)?;
            Ok(ops::grid_arg_max(a.i64(1)?).map(|v| nums(&v)).unwrap_or_default())
        })
    }
}

/// compare(a, b) -> [differing pixels, max abs, mean abs, mean squared]; [] when not comparable
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn compare(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagecompare", args, argc, out, |a| {
            a.expect(2)?;
            Ok(ops::compare(a.i64(1)?, a.i64(2)?).map(|v| nums(&v)).unwrap_or_default())
        })
    }
}

/// colormean(image, mask or 0, 0xRRGGBB) -> [pixels, mean L, mean a, mean b, the mean as 0xRRGGBB, its distance to the
/// colour]; [] when the mask does not fit
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn color_mean(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagecolormean", args, argc, out, |a| {
            a.expect(3)?;
            Ok(pixcolor::mean(a.i64(1)?, a.i64(2)?, a.u32(3)?).map(|v| nums(&v)).unwrap_or_default())
        })
    }
}

/// perspectivefrom(src points, dst points) -> [m0..m8] from 4 pairs; [] when degenerate or not 4 pairs
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn perspective_from(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimageperspectivefrom", args, argc, out, |a| {
            a.expect(2)?;
            let p = geom::points_of(a.bytes(1)?);
            let q = geom::points_of(a.bytes(2)?);
            if p.len() != 4 || q.len() != 4 {
                return Ok(Vec::new());
            }
            Ok(geom::perspective_from(&p, &q).map(|m| nums(&m)).unwrap_or_default())
        })
    }
}

/// affinefrom(src points, dst points) -> [m0..m8] from 3 pairs; [] when degenerate or not 3 pairs
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn affine_from(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimageaffinefrom", args, argc, out, |a| {
            a.expect(2)?;
            let p = geom::points_of(a.bytes(1)?);
            let q = geom::points_of(a.bytes(2)?);
            if p.len() != 3 || q.len() != 3 {
                return Ok(Vec::new());
            }
            Ok(geom::affine_from(&p, &q).map(|m| nums(&m)).unwrap_or_default())
        })
    }
}

/// rotationmatrix(cx, cy, degrees counter-clockwise, scale) -> [m0..m8]
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn rotation_matrix(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagerotationmatrix", args, argc, out, |a| {
            a.expect(4)?;
            Ok(nums(&geom::rotation_matrix(a.f64(1)?, a.f64(2)?, a.f64(3)?, a.f64(4)?)))
        })
    }
}

/// contours(image, simple) -> [ [ [x, y], ... ], ... ] 0-based, one list per outer contour
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn contours(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimagecontours", args, argc, out, |a| {
            a.expect(2)?;
            let r = geom::contours(a.i64(1)?, a.finite(2)?).unwrap_or_default();
            Ok(r.iter()
                .map(|c| {
                    Lv::List(
                        c.iter()
                            .map(|p| Lv::List(vec![Lv::Num(imcore_f(p[0])), Lv::Num(imcore_f(p[1]))]))
                            .collect(),
                    )
                })
                .collect())
        })
    }
}

/// approxpoly(points, epsilon) -> [ [x, y], ... ]
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn approx_poly(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimageapproxpoly", args, argc, out, |a| {
            a.expect(2)?;
            let p = geom::points_of(a.bytes(1)?);
            Ok(geom::approx_poly(&p, a.f64(2)?).map(|v| points(&v)).unwrap_or_default())
        })
    }
}

/// convexhull(points) -> [ [x, y], ... ]
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn convex_hull(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimageconvexhull", args, argc, out, |a| {
            a.expect(1)?;
            let p = geom::points_of(a.bytes(1)?);
            Ok(geom::convex_hull(&p).map(|v| points(&v)).unwrap_or_default())
        })
    }
}

/// minarearect(points) -> [ [x, y] x 4 corners, [area, 0] ]
///
/// # Safety
/// As every native.
pub unsafe extern "C" fn min_area_rect(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        listing("stzengineimageminarearect", args, argc, out, |a| {
            a.expect(1)?;
            let p = geom::points_of(a.bytes(1)?);
            let (bx, area) = geom::min_area_rect(&p);
            let mut v = points(&bx);
            v.push(Lv::List(nums(&[area, 0.0])));
            Ok(v)
        })
    }
}
