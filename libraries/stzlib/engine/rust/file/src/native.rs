//! The natives of the group written by hand. Five answer a LIST (a folder's files or folders, and the PDF reader's
//! info, blocks and images), and stz_seam answers numbers, texts and handles only; one, pdf_ocr_add, takes 8 or 10
//! arguments (ring_bridge_file.zig reads `paracount`). Each reads its arguments through `stz_seam::call` like a
//! generated native -- the count checked, a refusal naming the native -- and a list is built after, through the
//! host's own list callbacks, the only way Haro lets an engine make one (haro vm/src/native.zig, HostApi). The
//! sequence group does the same; when the seam gains list answers, these become declarations in seam.decl.

use crate::file;
use crate::pdf;
use std::ffi::c_int;
use stz_seam::{Answer, HostApi, IntoAnswer, RppList, RppVal, TAG_LIST, call, host};

/// One item of a list answer: a number, a text, or a list (nested).
enum Item {
    Num(f64),
    Text(Vec<u8>),
    List(Vec<Item>),
}

fn n32(x: f32) -> Item {
    Item::Num(f64::from(x))
}

fn nu(x: u32) -> Item {
    Item::Num(f64::from(x))
}

fn flag(b: bool) -> Item {
    Item::Num(if b { 1.0 } else { 0.0 })
}

fn texts(v: Vec<Vec<u8>>) -> Vec<Item> {
    v.into_iter().map(Item::Text).collect()
}

/// A new host list holding `items`; null when the host cannot make one.
///
/// # Safety
/// `h` is the host's table, and a native call is running.
unsafe fn make_list(h: &HostApi, items: &[Item]) -> RppList {
    // SAFETY: list_new is Haro's; the list it answers holds one reference, passed on to whoever takes the list.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return list;
    }
    for it in items {
        match it {
            // SAFETY: list_push_num is Haro's, given the list it just made.
            Item::Num(x) => unsafe { (h.list_push_num)(list, *x) },
            Item::Text(t) => {
                let Ok(n) = u32::try_from(t.len()) else { continue };
                // SAFETY: list_push_str is Haro's, given the list it just made and n bytes it copies before returning.
                unsafe { (h.list_push_str)(list, t.as_ptr(), n) };
            }
            Item::List(inner) => {
                // SAFETY: as this function's contract says.
                let sub = unsafe { make_list(h, inner) };
                if !sub.is_null() {
                    // SAFETY: list_push_list is Haro's; it TRANSFERS the inner list's reference into the parent.
                    unsafe { (h.list_push_list)(list, sub) };
                }
            }
        }
    }
    list
}

/// Writes a list of these items into `out`, which holds a finished answer; leaves it as it is when the host cannot
/// make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, items: &[Item]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: h is the host's table and the call is running.
    let list = unsafe { make_list(h, items) };
    if list.is_null() {
        return;
    }
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// A native answering a list: `body` checks the arguments and computes the items.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn list_native(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&stz_seam::Args) -> Result<Vec<Item>, stz_seam::Refusal>,
) -> c_int {
    let mut items: Vec<Item> = Vec::new();
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = body(a)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0 {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_list(out, &items) };
    }
    rc
}

/// stzenginedirlistfiles(cFolder): the names of its files.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn dir_list_files(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginedirlistfiles", args, argc, out, |a| {
            a.expect(1)?;
            Ok(texts(file::dir_list(a.bytes(1)?, file::Kind::File)))
        })
    }
}

/// stzenginedirlistdirs(cFolder): the names of its folders.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn dir_list_dirs(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginedirlistdirs", args, argc, out, |a| {
            a.expect(1)?;
            Ok(texts(file::dir_list(a.bytes(1)?, file::Kind::Folder)))
        })
    }
}

/// stzenginepdfinfo(): [ nPages, cVersion, bEncrypted, bTagged, nGlyphs, nBlocks, anPageHeights ] of the open
/// document; [] when none is open.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pdf_info(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginepdfinfo", args, argc, out, |a| {
            a.expect(0)?;
            Ok(file::with_doc(|r| {
                vec![
                    nu(r.pages),
                    Item::Text(r.version.clone()),
                    flag(r.encrypted),
                    flag(r.tagged),
                    Item::Num(pdf::num::f64_of_usize(r.glyphs)),
                    Item::Num(pdf::num::f64_of_usize(r.blocks.len())),
                    Item::List(r.page_heights.iter().map(|&h| n32(h)).collect()),
                ]
            })
            .unwrap_or_default())
        })
    }
}

/// stzenginepdfblocks(): one [ nPage, cKind, nLevel, nX0, nY0, nX1, nY1, nSize, bBold, bMono, cText, aRows ] per
/// block, in reading order; aRows holds a table's cells row by row ([] for any other kind).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pdf_blocks(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginepdfblocks", args, argc, out, |a| {
            a.expect(0)?;
            Ok(file::with_doc(|r| {
                r.blocks
                    .iter()
                    .map(|b| {
                        Item::List(vec![
                            nu(b.page),
                            Item::Text(pdf::kind_name(b.kind).as_bytes().to_vec()),
                            nu(b.level),
                            n32(b.x0),
                            n32(b.y0),
                            n32(b.x1),
                            n32(b.y1),
                            n32(b.size),
                            flag(b.bold),
                            flag(b.mono),
                            Item::Text(b.text.clone()),
                            Item::List(b.rows.iter().map(|row| Item::List(texts(row.clone()))).collect()),
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default())
        })
    }
}

/// stzenginepdfimages(): one [ nPage, nX0, nY0, nX1, nY1, nWidth, nHeight, nBits, nComponents, cFilter, cKind ] per
/// image drawn on a page, in page order; cKind is "samples", "jpeg" or "unsupported".
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pdf_images(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        list_native("stzenginepdfimages", args, argc, out, |a| {
            a.expect(0)?;
            Ok(file::with_doc(|r| {
                r.images
                    .iter()
                    .map(|im| {
                        let kind: &[u8] = match im.kind {
                            pdf::ImageKind::Samples => b"samples",
                            pdf::ImageKind::Jpeg => b"jpeg",
                            pdf::ImageKind::Unsupported => b"unsupported",
                        };
                        Item::List(vec![
                            nu(im.page),
                            n32(im.x0),
                            n32(im.y0),
                            n32(im.x1),
                            n32(im.y1),
                            nu(im.w),
                            nu(im.h),
                            nu(im.bpc),
                            nu(im.ncomp),
                            Item::Text(im.filter.clone()),
                            Item::Text(kind.to_vec()),
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default())
        })
    }
}

/// stzenginepdfocradd(nPage, nX0, nY0, nX1, nY1, cText, bTight, nStroke [, nMidTop, nMidBottom]): the number of
/// lines held. Both of the last two, or neither. The coordinates are narrowed to f32 as the Zig's @floatCast does.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pdf_ocr_add(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginepdfocradd", args, argc, out, |a| {
            let f = pdf::num::f32_of;
            let (mid0, mid1) = match a.count() {
                8 => (0.0, 0.0),
                10 => (f(a.finite(9)?), f(a.finite(10)?)),
                n => return Err(a.refuse(format!("takes 8 or 10 arguments, and {n} were given"))),
            };
            let line = pdf::OcrLine {
                page: a.u32(1)?,
                x0: f(a.finite(2)?),
                y0: f(a.finite(3)?),
                x1: f(a.finite(4)?),
                y1: f(a.finite(5)?),
                text: a.bytes(6)?.to_vec(),
                tight: a.i64(7)? != 0,
                stroke: f(a.finite(8)?),
                mid0,
                mid1,
            };
            file::pdf_ocr_add(line).into_answer(a)
        })
    }
}
