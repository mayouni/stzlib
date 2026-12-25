//! stz_gui's font half: engine/src/gui_font.zig at stzlib 9f08c4dec -- four C functions the C++ font engine of
//! cpp/stz_rmlui.cpp calls to measure text, answered by the text pipeline stz_gpu carries (gpu_text.rs, compiled into
//! this library a second time: see lib.rs). RmlUi measures with this copy and the canvas paints with stz_gpu's, the
//! same code on the same font bytes at the same size, so widths agree by construction.
//!
//! THE X-HEIGHT is the top of the letter x's box, which gpu_text answers from HarfBuzz (`char_top`). No other reader
//! sees the font file.
//!
//! Divergences from the Zig, each where the Zig stops the host: a size whose layout gpu_text refuses (a size whose
//! `size * 64` passes a C int, or NaN) answers BAD_ARG from metrics and -1 from width -- the C++ then keeps its stub
//! metrics, or a width of 0 -- and a panic inside the pipeline answers the same instead of unwinding into C++.

use crate::gpu_text;
use std::ffi::{c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Load a font from memory: gpu_text's generation-keyed id, 0 on refusal (no bytes, or a file
/// gpu_text refuses).
///
/// # Safety
/// `bytes` points at `len` readable bytes when `len` is above 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stz_guifont_load(bytes: *const u8, len: c_int) -> i64 {
    if len <= 0 || bytes.is_null() {
        return 0;
    }
    let Ok(n) = usize::try_from(len) else { return 0 };
    // SAFETY: `n` readable bytes at `bytes`, as this function's contract says; read during the call only.
    let data = unsafe { std::slice::from_raw_parts(bytes, n) };
    catch_unwind(AssertUnwindSafe(|| gpu_text::font_load(data).unwrap_or(0))).unwrap_or(0)
}

/// Free a font: OK, or STALE for an id gpu_text does not hold.
#[unsafe(no_mangle)]
pub extern "C" fn stz_guifont_free(id: i64) -> i32 {
    catch_unwind(|| gpu_text::font_free(id)).unwrap_or(gpu_text::BAD_ARG)
}

/// The vertical metrics at a pixel size, from the same scaled font the widths come from: out6 = [ascender,
/// descender, line gap, x-height, 0, 0], the descender positive (a distance below the baseline). The x-height is the
/// top of the letter x's box, on the same em-to-pixel scale, and size / 2 when the face has no x. OK, or
/// BAD_ARG for a font gpu_text does not hold or a size it refuses (out6 then left as it was).
///
/// # Safety
/// `out6` points at six writable doubles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stz_guifont_metrics(id: i64, size_px: f64, out6: *mut f64) -> i32 {
    if out6.is_null() {
        return gpu_text::BAD_ARG;
    }
    let got = catch_unwind(|| {
        // one space shaped, to borrow text_layout's metrics path (it sets HarfBuzz's scale and reads its extents)
        let layout = gpu_text::text_layout(id, b" ", size_px).ok()?;
        let x_height = gpu_text::char_top(id, u32::from('x'), size_px).unwrap_or(size_px * 0.5);
        Some([layout.ascender, layout.descender, layout.line_gap, x_height, 0.0, 0.0])
    });
    match got {
        Ok(Some(m)) => {
            // SAFETY: six writable doubles, as this function's contract says.
            unsafe { std::ptr::copy_nonoverlapping(m.as_ptr(), out6, 6) };
            gpu_text::OK
        }
        _ => gpu_text::BAD_ARG,
    }
}

/// The shaped advance width of a UTF-8 text at a pixel size (SheenBidi's visual order, then HarfBuzz): exactly what
/// the canvas paints. 0 for no text, -1 for a font gpu_text does not hold or a size it refuses.
///
/// # Safety
/// `utf8` points at `len` readable bytes when `len` is above 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stz_guifont_width(id: i64, utf8: *const c_char, len: c_int, size_px: f64) -> f64 {
    if len <= 0 || utf8.is_null() {
        return 0.0;
    }
    let Ok(n) = usize::try_from(len) else { return 0.0 };
    // SAFETY: `n` readable bytes at `utf8`, as this function's contract says; read during the call only.
    let text = unsafe { std::slice::from_raw_parts(utf8.cast::<u8>(), n) };
    catch_unwind(|| match gpu_text::text_layout(id, text, size_px) {
        Ok(l) => l.width,
        Err(_) => -1.0,
    })
    .unwrap_or(-1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_bytes_and_no_font_answer_the_zigs_refusals() {
        // SAFETY: a null pointer with a length of 0 or less, never read; a stale id never reaches a font.
        unsafe {
            assert_eq!(stz_guifont_load(std::ptr::null(), 0), 0);
            assert_eq!(stz_guifont_load(b"abc".as_ptr(), -1), 0);
            // fewer than 12 bytes: gpu_text refuses before HarfBuzz is asked
            assert_eq!(stz_guifont_load(b"abc".as_ptr(), 3), 0);
            assert_eq!(stz_guifont_width(7, b"ab".as_ptr().cast::<c_char>(), 0, 16.0), 0.0);
            assert_eq!(stz_guifont_width(7, b"ab".as_ptr().cast::<c_char>(), 2, 16.0), -1.0);
            let mut out = [9.0f64; 6];
            assert_eq!(stz_guifont_metrics(7, 16.0, out.as_mut_ptr()), gpu_text::BAD_ARG);
            assert_eq!(out, [9.0; 6]);
        }
        assert_eq!(stz_guifont_free(7), gpu_text::STALE);
    }

    /// Arial from Windows' fonts folder, read only, when the machine has it; the test says so and passes when not.
    fn arial() -> Option<Vec<u8>> {
        let root = std::env::var("SystemRoot").ok()?;
        std::fs::read(format!("{root}/Fonts/arial.ttf")).ok()
    }

    #[test]
    fn a_loaded_font_measures_and_frees() {
        let Some(b) = arial() else {
            eprintln!("arial.ttf not found: the font test did not run");
            return;
        };
        let n = c_int::try_from(b.len()).unwrap();
        // SAFETY: `b` is `n` bytes; `out` six doubles.
        unsafe {
            let id = stz_guifont_load(b.as_ptr(), n);
            assert_ne!(id, 0);
            let mut out = [0.0f64; 6];
            assert_eq!(stz_guifont_metrics(id, 32.0, out.as_mut_ptr()), gpu_text::OK);
            // ascender and descender positive, x-height inside the ascender and not the size / 2 fallback
            assert!(out[0] > 0.0 && out[1] > 0.0, "{out:?}");
            assert!(out[3] > 0.0 && out[3] < out[0] && out[3] != 16.0, "{out:?}");
            assert_eq!((out[4], out[5]), (0.0, 0.0));
            // a width is HarfBuzz's at size * 64, a multiple of 1/64 pixel; "ii" is two "i"s (no kerning pair)
            let w1 = stz_guifont_width(id, b"i".as_ptr().cast::<c_char>(), 1, 32.0);
            let w2 = stz_guifont_width(id, b"ii".as_ptr().cast::<c_char>(), 2, 32.0);
            assert!(w1 > 0.0 && (w1 * 64.0).fract() == 0.0, "{w1}");
            assert_eq!(w2, 2.0 * w1);
            assert_eq!(stz_guifont_free(id), gpu_text::OK);
            assert_eq!(stz_guifont_free(id), gpu_text::STALE);
            assert_eq!(stz_guifont_metrics(id, 32.0, out.as_mut_ptr()), gpu_text::BAD_ARG);
        }
    }
}
