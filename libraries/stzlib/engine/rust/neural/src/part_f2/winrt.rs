//! The :ocr floor called in process: Windows.Media.Ocr through WinRT (O5), ported from engine/src/ocr_winrt.zig at
//! stzlib 9f08c4dec. combase.dll is opened at run time (no import library: a machine without WinRT answers
//! "unavailable", and the caller falls back to the script); each interface is a COM vtable called by index.
//!
//! What is declared by hand, and from where. The base of WinRT from the MinGW headers Zig ships
//! (lib/libc/include/any-windows-any): roapi.h (RoInitialize, RoGetActivationFactory; RO_INIT_MULTITHREADED = 1),
//! winstring.h (WindowsCreateString, WindowsDeleteString, WindowsGetStringRawBuffer), inspectable.h (IInspectable's
//! three methods after IUnknown's three: the first six slots of every WinRT vtable), asyncinfo.h (IAsyncInfo
//! 00000036-0000-0000-c000-000000000046: get_Id, get_Status, get_ErrorCode, Cancel, Close) and robuffer.h
//! (IBufferByteAccess 905a0fef-bc53-11df-8c49-001e4fc686da: Buffer, slot 3). The OCR interfaces' ids and slots, which no
//! header Zig ships declares, are the Zig file's own, read from the system's metadata (System32\WinMetadata):
//!   IOcrEngineStatics        5bffa85a-3384-3540-9940-699120d428a8  get_MaxImageDimension 6, TryCreateFromLanguage 9,
//!                                                                  TryCreateFromUserProfileLanguages 10
//!   ILanguageFactory         9b0252ac-0c27-44f8-b792-9793fb66c63e  CreateLanguage 6
//!   ISoftwareBitmapFactory   c99feb69-2d62-4d47-a6b3-4fdb6a07fdf8  Create(format, width, height) 6
//!   IBufferFactory           71af914d-c10f-484b-bc50-14bc623b3a27  Create(capacity) 6
//!   IBuffer                  put_Length 8;  ISoftwareBitmap  CopyFromBuffer 17;  IOcrEngine  RecognizeAsync 6
//!   IAsyncOperation<OcrResult>  GetResults 8;  IOcrResult  get_Lines 6;  IVectorView  GetAt 6, get_Size 7
//!   IOcrLine  get_Words 6;  IOcrWord  get_BoundingRect 6, get_Text 7
//!
//! The page is read as the floor's script reads it: as it stands; when a quarter of its words stand under the target
//! height, again enlarged to reach it (at most 4x, inside the engine's largest image); a run of small words set beside
//! large ones read again on its own; each line's box in the image's pixels with the median of its words' tops and
//! bottoms.
//!
//! Differences from the Zig column, each by rule: an image whose BGRA bytes pass the u32 a WinRT buffer is sized in, or
//! whose sides pass an i32, is refused, where the Zig's @intCast stops the host.

use super::Fail;
use super::image::{Image, load_image, new_image, resize};
use super::num::{cut_usize32, fu32};
use std::ffi::c_void;

pub type Hresult = i32;
type HString = *mut c_void;

/// GUID (guiddef.h)
#[repr(C)]
pub struct Guid {
    pub a: u32,
    pub b: u16,
    pub c: u16,
    pub d: [u8; 8],
}

const IID_IOCR_ENGINE_STATICS: Guid = Guid { a: 0x5bff_a85a, b: 0x3384, c: 0x3540, d: [0x99, 0x40, 0x69, 0x91, 0x20, 0xd4, 0x28, 0xa8] };
const IID_ILANGUAGE_FACTORY: Guid = Guid { a: 0x9b02_52ac, b: 0x0c27, c: 0x44f8, d: [0xb7, 0x92, 0x97, 0x93, 0xfb, 0x66, 0xc6, 0x3e] };
const IID_ISOFTWARE_BITMAP_FACTORY: Guid =
    Guid { a: 0xc99f_eb69, b: 0x2d62, c: 0x4d47, d: [0xa6, 0xb3, 0x4f, 0xdb, 0x6a, 0x07, 0xfd, 0xf8] };
const IID_IBUFFER_FACTORY: Guid = Guid { a: 0x71af_914d, b: 0xc10f, c: 0x484b, d: [0xbc, 0x50, 0x14, 0xbc, 0x62, 0x3b, 0x3a, 0x27] };
const IID_IBUFFER_BYTE_ACCESS: Guid =
    Guid { a: 0x905a_0fef, b: 0xbc53, c: 0x11df, d: [0x8c, 0x49, 0x00, 0x1e, 0x4f, 0xc6, 0x86, 0xda] };
const IID_IASYNC_INFO: Guid = Guid { a: 0x0000_0036, b: 0x0000, c: 0x0000, d: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46] };

/// IInspectable's methods take the first six slots of every WinRT vtable; an interface's own follow in metadata order.
const SLOT: usize = 6;
/// IUnknown::QueryInterface, IUnknown::Release.
const QUERY: usize = 0;
const RELEASE: usize = 2;
/// BitmapPixelFormat.Bgra8
const BGRA8: i32 = 87;

#[derive(Clone, Copy)]
struct Combase {
    ro_initialize: unsafe extern "system" fn(u32) -> Hresult,
    ro_get_activation_factory: unsafe extern "system" fn(HString, *const Guid, *mut *mut c_void) -> Hresult,
    windows_create_string: unsafe extern "system" fn(*const u16, u32, *mut HString) -> Hresult,
    windows_delete_string: unsafe extern "system" fn(HString) -> Hresult,
    windows_get_string_raw_buffer: unsafe extern "system" fn(HString, *mut u32) -> *const u16,
}

// SAFETY: five function pointers into combase.dll, which stays loaded for the process: they may be called from any
// thread (WinRT says whether the thread is initialised).
unsafe impl Send for Combase {}

/// The functions of combase.dll, opened on the first call that finds it and kept (the Zig's g_combase); RoInitialize
/// is called once then, on that call's thread.
static COMBASE: std::sync::Mutex<Option<Combase>> = std::sync::Mutex::new(None);

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    // (as seclog_door.rs declares it: one signature for the crate)
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
}

/// combase.dll's five functions, or None when it cannot be opened (no WinRT) or lacks one.
#[cfg(windows)]
fn combase() -> Option<Combase> {
    let mut g = COMBASE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(c) = *g {
        return Some(c);
    }
    let name: Vec<u16> = "combase.dll".encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: a NUL-terminated UTF-16 name; the library stays loaded for the process (the Zig keeps g_lib, never closed).
    let lib = unsafe { LoadLibraryW(name.as_ptr()) };
    if lib.is_null() {
        return None;
    }
    let get = |sym: &[u8]| -> Option<*const c_void> {
        // SAFETY: a loaded module and a NUL-terminated ASCII name.
        let p = unsafe { GetProcAddress(lib, sym.as_ptr()) };
        if p.is_null() { None } else { Some(p) }
    };
    let (a, b, c, d, e) = (
        get(b"RoInitialize\0")?,
        get(b"RoGetActivationFactory\0")?,
        get(b"WindowsCreateString\0")?,
        get(b"WindowsDeleteString\0")?,
        get(b"WindowsGetStringRawBuffer\0")?,
    );
    // SAFETY: each address is the export of that name in combase.dll, whose C signature (roapi.h, winstring.h, WINAPI)
    // is the function pointer type it is read as.
    let cb = unsafe {
        Combase {
            ro_initialize: std::mem::transmute::<*const c_void, unsafe extern "system" fn(u32) -> Hresult>(a),
            ro_get_activation_factory: std::mem::transmute::<
                *const c_void,
                unsafe extern "system" fn(HString, *const Guid, *mut *mut c_void) -> Hresult,
            >(b),
            windows_create_string: std::mem::transmute::<*const c_void, unsafe extern "system" fn(*const u16, u32, *mut HString) -> Hresult>(c),
            windows_delete_string: std::mem::transmute::<*const c_void, unsafe extern "system" fn(HString) -> Hresult>(d),
            windows_get_string_raw_buffer: std::mem::transmute::<*const c_void, unsafe extern "system" fn(HString, *mut u32) -> *const u16>(e),
        }
    };
    *g = Some(cb);
    // a thread already initialised for COM answers RPC_E_CHANGED_MODE and stays as it is: WinRT works either way
    // SAFETY: RoInitialize(RO_INIT_MULTITHREADED) on this thread.
    unsafe { (cb.ro_initialize)(1) };
    Some(cb)
}

#[cfg(not(windows))]
fn combase() -> Option<Combase> {
    let _ = &COMBASE;
    None
}

/// The function in slot `index` of a COM object's vtable, typed as `F`.
///
/// # Safety
/// `obj` is a live COM interface pointer whose vtable has a slot `index` of the C signature `F` declares (with the
/// object as its first argument); `F` is an `extern "system"` function pointer.
unsafe fn method<F: Copy>(obj: *mut c_void, index: usize) -> F {
    // SAFETY: as this function's contract says: the object's first word is its vtable, an array of function pointers.
    unsafe {
        let vtbl: *const *const c_void = *obj.cast::<*const *const c_void>();
        let f: *const c_void = *vtbl.add(index);
        std::mem::transmute_copy::<*const c_void, F>(&f)
    }
}

/// An interface pointer, released once when dropped (the Zig's `defer release(..)`).
struct Com(*mut c_void);

impl Drop for Com {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        // SAFETY: a live interface pointer this value owns one reference of; slot 2 is Release(This) -> ULONG.
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 = method(self.0, RELEASE);
            f(self.0);
        }
    }
}

/// QueryInterface for `iid`; None when the object does not answer it.
fn query(obj: *mut c_void, iid: &Guid) -> Option<Com> {
    let mut out: *mut c_void = std::ptr::null_mut();
    // SAFETY: obj is a live interface pointer; slot 0 is QueryInterface(This, REFIID, void**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult = method(obj, QUERY);
        f(obj, iid, &raw mut out)
    };
    if hr < 0 || out.is_null() { None } else { Some(Com(out)) }
}

/// An HSTRING of a UTF-8 text, deleted when dropped; InvalidUtf8 when the text is not UTF-8.
struct HStr {
    c: Combase,
    h: HString,
}

impl Drop for HStr {
    fn drop(&mut self) {
        // SAFETY: the HSTRING WindowsCreateString made, deleted once (a null HSTRING is the empty one, also accepted).
        unsafe { (self.c.windows_delete_string)(self.h) };
    }
}

fn hstring(c: Combase, s: &[u8]) -> Result<HStr, Fail> {
    let text = std::str::from_utf8(s).map_err(|_| Fail::Err("InvalidUtf8"))?;
    let w: Vec<u16> = text.encode_utf16().collect();
    let n = u32::try_from(w.len()).map_err(|_| Fail::Stop("a text past 2^32 UTF-16 units (the Zig's @intCast stops the host)".into()))?;
    let mut h: HString = std::ptr::null_mut();
    // SAFETY: w holds n units; h receives the new HSTRING.
    if unsafe { (c.windows_create_string)(w.as_ptr(), n, &raw mut h) } < 0 {
        return Err(Fail::Err("WinRT"));
    }
    Ok(HStr { c, h })
}

/// UTF-16 to UTF-8 (std.unicode.utf16LeToUtf8Alloc), naming a broken surrogate as Zig does.
fn utf8_of_wide(w: &[u16]) -> Result<Vec<u8>, Fail> {
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < w.len() {
        let u = w[i];
        let cp: u32 = if (0xD800..=0xDBFF).contains(&u) {
            let Some(&lo) = w.get(i + 1) else { return Err(Fail::Err("DanglingSurrogateHalf")) };
            if !(0xDC00..=0xDFFF).contains(&lo) {
                return Err(Fail::Err("ExpectedSecondSurrogateHalf"));
            }
            i += 1;
            0x10000 + ((u32::from(u) - 0xD800) << 10) + (u32::from(lo) - 0xDC00)
        } else if (0xDC00..=0xDFFF).contains(&u) {
            return Err(Fail::Err("UnexpectedSecondSurrogateHalf"));
        } else {
            u32::from(u)
        };
        let ch = char::from_u32(cp).ok_or(Fail::Err("UnexpectedSecondSurrogateHalf"))?;
        let mut b = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
        i += 1;
    }
    Ok(out)
}

/// An HSTRING's text as UTF-8; the empty text for a null HSTRING.
fn utf8_of(c: Combase, h: HString) -> Result<Vec<u8>, Fail> {
    if h.is_null() {
        return Ok(Vec::new());
    }
    let mut n: u32 = 0;
    // SAFETY: a live HSTRING; the buffer it answers holds n units while the HSTRING lives.
    let p = unsafe { (c.windows_get_string_raw_buffer)(h, &raw mut n) };
    if p.is_null() {
        return Ok(Vec::new());
    }
    let len = usize::try_from(n).unwrap_or(0);
    // SAFETY: as above: p holds n UTF-16 units.
    utf8_of_wide(unsafe { std::slice::from_raw_parts(p, len) })
}

/// The activation factory of a runtime class, for `iid`.
fn factory(c: Combase, class: &[u8], iid: &Guid) -> Result<Com, Fail> {
    let h = hstring(c, class)?;
    let mut f: *mut c_void = std::ptr::null_mut();
    // SAFETY: a live HSTRING, an interface id, a place for the factory.
    let hr = unsafe { (c.ro_get_activation_factory)(h.h, iid, &raw mut f) };
    if hr < 0 || f.is_null() {
        return Err(Fail::Err("WinRT"));
    }
    Ok(Com(f))
}

/// Calls a method answering an interface pointer through its last argument: `call(obj, out)`.
fn out_ptr(call: impl FnOnce(*mut *mut c_void) -> Hresult) -> Option<Com> {
    let mut out: *mut c_void = std::ptr::null_mut();
    let hr = call(&raw mut out);
    if hr < 0 || out.is_null() {
        // a failed call may still have answered a pointer: it is released
        drop(Com(out));
        None
    } else {
        Some(Com(out))
    }
}

struct Word {
    text: Vec<u8>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct Engine {
    c: Combase,
    engine: Com,
    bitmaps: Com,
    buffers: Com,
    max_dim: f32,
}

/// One recognition of an RGB image: its lines and their words, in the image's pixels.
fn recognise(e: &Engine, im: &Image) -> Result<Vec<Vec<Word>>, Fail> {
    let c = e.c;
    let wi = i32::try_from(im.w).map_err(|_| Fail::Stop("an image wider than an i32 (the Zig's @intCast stops the host)".into()))?;
    let hi = i32::try_from(im.h).map_err(|_| Fail::Stop("an image taller than an i32 (the Zig's @intCast stops the host)".into()))?;
    // ISoftwareBitmapFactory.Create(Bgra8 = 87, width, height)
    let bitmaps = e.bitmaps.0;
    let bmp = out_ptr(|o| {
        // SAFETY: a live ISoftwareBitmapFactory; Create(This, BitmapPixelFormat, INT32, INT32, ISoftwareBitmap**).
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, i32, i32, i32, *mut *mut c_void) -> Hresult = method(bitmaps, SLOT);
            f(bitmaps, BGRA8, wi, hi, o)
        }
    })
    .ok_or(Fail::Err("WinRT"))?;
    let n = im
        .w
        .checked_mul(im.h)
        .and_then(|p| p.checked_mul(4))
        .and_then(|p| u32::try_from(p).ok())
        .ok_or_else(|| Fail::Stop("an image whose BGRA bytes pass a u32 (the Zig's @intCast stops the host)".into()))?;
    let buffers = e.buffers.0;
    let buf = out_ptr(|o| {
        // SAFETY: a live IBufferFactory; Create(This, UINT32 capacity, IBuffer**).
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hresult = method(buffers, SLOT);
            f(buffers, n, o)
        }
    })
    .ok_or(Fail::Err("WinRT"))?;
    // IBuffer.put_Length (slot 2 of its own), then the bytes through IBufferByteAccess.Buffer (an IUnknown: slot 3)
    // SAFETY: a live IBuffer; put_Length(This, UINT32), within the capacity it was made with.
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u32) -> Hresult = method(buf.0, SLOT + 2);
        f(buf.0, n);
    }
    let acc = query(buf.0, &IID_IBUFFER_BYTE_ACCESS).ok_or(Fail::Err("WinRT"))?;
    let mut bytes: *mut u8 = std::ptr::null_mut();
    // SAFETY: a live IBufferByteAccess; Buffer(This, byte**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut *mut u8) -> Hresult = method(acc.0, 3);
        f(acc.0, &raw mut bytes)
    };
    if hr < 0 || bytes.is_null() {
        return Err(Fail::Err("WinRT"));
    }
    let len = usize::try_from(n).unwrap_or(0);
    // SAFETY: the buffer's bytes: its capacity is n, and its length was set to n; the buffer lives while `buf` does.
    let dst = unsafe { std::slice::from_raw_parts_mut(bytes, len) };
    for i in 0..im.w * im.h {
        dst[i * 4] = im.px[i * 3 + 2];
        dst[i * 4 + 1] = im.px[i * 3 + 1];
        dst[i * 4 + 2] = im.px[i * 3];
        dst[i * 4 + 3] = 255;
    }
    // ISoftwareBitmap.CopyFromBuffer: its twelfth method
    // SAFETY: a live ISoftwareBitmap and a live IBuffer; CopyFromBuffer(This, IBuffer*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult = method(bmp.0, SLOT + 11);
        f(bmp.0, buf.0)
    };
    if hr < 0 {
        return Err(Fail::Err("WinRT"));
    }
    // IOcrEngine.RecognizeAsync, waited on through IAsyncInfo.get_Status (0 started, 1 completed)
    let engine = e.engine.0;
    let op = out_ptr(|o| {
        // SAFETY: a live IOcrEngine and a live ISoftwareBitmap; RecognizeAsync(This, ISoftwareBitmap*, IAsyncOperation**).
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> Hresult = method(engine, SLOT);
            f(engine, bmp.0, o)
        }
    })
    .ok_or(Fail::Err("WinRT"))?;
    let info = query(op.0, &IID_IASYNC_INFO).ok_or(Fail::Err("WinRT"))?;
    let mut status: i32 = 0;
    loop {
        // SAFETY: a live IAsyncInfo; get_Status(This, AsyncStatus*).
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut i32) -> Hresult = method(info.0, SLOT + 1);
            f(info.0, &raw mut status)
        };
        if hr < 0 {
            return Err(Fail::Err("WinRT"));
        }
        if status != 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    if status != 1 {
        return Err(Fail::Err("WinRT"));
    }
    // IAsyncOperation<OcrResult>.GetResults: after put_Completed and get_Completed
    let res = out_ptr(|o| {
        // SAFETY: a live IAsyncOperation<OcrResult>, completed; GetResults(This, IOcrResult**).
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult = method(op.0, SLOT + 2);
            f(op.0, o)
        }
    })
    .ok_or(Fail::Err("WinRT"))?;
    let lines_v = out_ptr(|o| {
        // SAFETY: a live IOcrResult; get_Lines(This, IVectorView<OcrLine>**).
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult = method(res.0, SLOT);
            f(res.0, o)
        }
    })
    .ok_or(Fail::Err("WinRT"))?;
    let size = |v: *mut c_void| -> u32 {
        let mut n: u32 = 0;
        // SAFETY: a live IVectorView; get_Size(This, UINT32*).
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut u32) -> Hresult = method(v, SLOT + 1);
            f(v, &raw mut n);
        }
        n
    };
    let at = |v: *mut c_void, i: u32| -> Option<Com> {
        out_ptr(|o| {
            // SAFETY: a live IVectorView; GetAt(This, UINT32, T**).
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hresult = method(v, SLOT);
                f(v, i, o)
            }
        })
    };
    let mut out: Vec<Vec<Word>> = Vec::new();
    for li in 0..size(lines_v.0) {
        let Some(line) = at(lines_v.0, li) else { continue };
        let Some(words_v) = out_ptr(|o| {
            // SAFETY: a live IOcrLine; get_Words(This, IVectorView<OcrWord>**).
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult = method(line.0, SLOT);
                f(line.0, o)
            }
        }) else {
            continue;
        };
        let mut words: Vec<Word> = Vec::new();
        for wi in 0..size(words_v.0) {
            let Some(word) = at(words_v.0, wi) else { continue };
            let mut rect = [0.0f32; 4];
            let mut ht: HString = std::ptr::null_mut();
            // SAFETY: a live IOcrWord; get_BoundingRect(This, Rect*) (four f32: X, Y, Width, Height), get_Text(This,
            // HSTRING*).
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void, *mut [f32; 4]) -> Hresult = method(word.0, SLOT);
                f(word.0, &raw mut rect);
                let g: unsafe extern "system" fn(*mut c_void, *mut HString) -> Hresult = method(word.0, SLOT + 1);
                g(word.0, &raw mut ht);
            }
            let t = utf8_of(c, ht);
            // SAFETY: the HSTRING get_Text answered, deleted once (a null one is accepted).
            unsafe { (c.windows_delete_string)(ht) };
            words.push(Word { text: t?, x: rect[0], y: rect[1], w: rect[2], h: rect[3] });
        }
        out.push(words);
    }
    Ok(out)
}

/// A line read: its text, its box in the image's pixels, the medians of its words' tops and bottoms.
pub struct PLine {
    pub text: Vec<u8>,
    pub bbox: [f32; 4],
    pub mid: [f32; 2],
}

pub struct PRead {
    pub summary: Vec<u8>,
    pub lines: Vec<PLine>,
}

/// An image enlarged by k, bilinear (the pipeline's own resize).
fn scaled(im: &Image, k: f32) -> Result<Image, Fail> {
    let w = cut_usize32((fu32(im.w) * k).round(), "a scaled width")?;
    let h = cut_usize32((fu32(im.h) * k).round(), "a scaled height")?;
    resize(im, w.max(1), h.max(1))
}

fn cropped(im: &Image, x0: usize, y0: usize, x1: usize, y1: usize) -> Result<Image, Fail> {
    let w = x1 - x0;
    let h = y1 - y0;
    let mut out = new_image(w, h)?;
    for y in 0..h {
        let s = ((y0 + y) * im.w + x0) * 3;
        out.px[y * w * 3..(y + 1) * w * 3].copy_from_slice(&im.px[s..s + w * 3]);
    }
    Ok(out)
}

fn sort_f32(v: &mut [f32]) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
}

/// Reads one image with the platform's engine for a language ("" for the user's own languages). The summary says
/// "NO ENGINE for <lang>" when the machine has no pack for it (no lines then); Unavailable when WinRT cannot be reached.
pub fn read(image_path: &[u8], lang: &[u8], target: f32) -> Result<PRead, Fail> {
    let c = combase().ok_or(Fail::Err("Unavailable"))?;
    let statics = factory(c, b"Windows.Media.Ocr.OcrEngine", &IID_IOCR_ENGINE_STATICS).map_err(|_| Fail::Err("Unavailable"))?;
    let st = statics.0;
    let engine: Option<Com> = if lang.is_empty() {
        out_ptr(|o| {
            // SAFETY: a live IOcrEngineStatics; TryCreateFromUserProfileLanguages(This, IOcrEngine**).
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult = method(st, SLOT + 4);
                f(st, o)
            }
        })
    } else {
        let lf = factory(c, b"Windows.Globalization.Language", &IID_ILANGUAGE_FACTORY).map_err(|_| Fail::Err("Unavailable"))?;
        let ht = hstring(c, lang)?;
        let lfp = lf.0;
        let language = out_ptr(|o| {
            // SAFETY: a live ILanguageFactory and a live HSTRING; CreateLanguage(This, HSTRING, ILanguage**).
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void, HString, *mut *mut c_void) -> Hresult = method(lfp, SLOT);
                f(lfp, ht.h, o)
            }
        });
        language.and_then(|l| {
            out_ptr(|o| {
                // SAFETY: a live IOcrEngineStatics and a live ILanguage; TryCreateFromLanguage(This, ILanguage*,
                // IOcrEngine**).
                unsafe {
                    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> Hresult = method(st, SLOT + 3);
                    f(st, l.0, o)
                }
            })
        })
    };
    let Some(engine) = engine else {
        let mut s = b"NO ENGINE for ".to_vec();
        s.extend_from_slice(lang);
        return Ok(PRead { summary: s, lines: Vec::new() });
    };
    let mut max_dim: u32 = 0;
    // SAFETY: a live IOcrEngineStatics; get_MaxImageDimension(This, UINT32*).
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut u32) -> Hresult = method(st, SLOT);
        f(st, &raw mut max_dim);
    }
    let bitmaps =
        factory(c, b"Windows.Graphics.Imaging.SoftwareBitmap", &IID_ISOFTWARE_BITMAP_FACTORY).map_err(|_| Fail::Err("Unavailable"))?;
    let buffers = factory(c, b"Windows.Storage.Streams.Buffer", &IID_IBUFFER_FACTORY).map_err(|_| Fail::Err("Unavailable"))?;
    let e = Engine { c, engine, bitmaps, buffers, max_dim: super::num::f32_of(f64::from(max_dim)) };

    let Ok(im) = load_image(image_path) else {
        let mut s = b"NO IMAGE at ".to_vec();
        s.extend_from_slice(image_path);
        return Ok(PRead { summary: s, lines: Vec::new() });
    };
    let big_w = fu32(im.w);
    let big_h = fu32(im.h);
    let fit = e.max_dim / big_w.max(big_h);
    let timer = std::time::Instant::now();

    // pass 1 as the image stands; small text read again enlarged
    let mut k: f32 = 1.0;
    let mut lines = recognise(&e, &im)?;
    let mut hs: Vec<f32> = lines.iter().flat_map(|l| l.iter().map(|w| w.h)).collect();
    if !hs.is_empty() {
        sort_f32(&mut hs);
        let qi = cut_usize32((fu32(hs.len() - 1) * 0.25).floor(), "a quartile's index")?;
        let q = hs[qi];
        k = 4.0f32.min(target / 1.0f32.max(q)).min(fit);
        if k < 1.2 {
            k = 1.0;
        } else {
            let big = scaled(&im, k)?;
            lines = recognise(&e, &big)?;
        }
    }
    let mut out: Vec<PLine> = Vec::new();
    let mut n_words: usize = 0;
    let mut n_reread: usize = 0;
    for ws in &lines {
        if ws.is_empty() {
            continue;
        }
        n_words += ws.len();
        let mut texts: Vec<Vec<u8>> = ws.iter().map(|w| w.text.clone()).collect();
        // a run of small words set beside large ones is read again on its own
        if ws.len() >= 2 {
            let mut hh: Vec<f32> = ws.iter().map(|w| w.h).collect();
            sort_f32(&mut hh);
            let mut cut: f32 = -1.0;
            let mut best: f32 = 1.7;
            for i in 0..hh.len() - 1 {
                let r = hh[i + 1] / 1.0f32.max(hh[i]);
                if r >= best {
                    best = r;
                    cut = hh[i];
                }
            }
            if cut > 0.0 {
                let sm: Vec<usize> = ws.iter().enumerate().filter(|(_, w)| w.h <= cut).map(|(i, _)| i).collect();
                if sm.len() >= 2 && sm.len() < ws.len() && sm[sm.len() - 1] - sm[0] + 1 == sm.len() {
                    let (mut x0, mut y0, mut x1, mut y1) = (1e9f32, 1e9f32, 0.0f32, 0.0f32);
                    for &i in &sm {
                        x0 = x0.min(ws[i].x);
                        y0 = y0.min(ws[i].y);
                        x1 = x1.max(ws[i].x + ws[i].w);
                        y1 = y1.max(ws[i].y + ws[i].h);
                    }
                    let h0 = (y1 - y0) / k;
                    let ks = k.max(4.0f32.min(target / 1.0f32.max(h0))).min(fit);
                    let p = 0.6 * h0;
                    let ox0 = cut_usize32(0.0f32.max(x0 / k - p), "a run's left")?;
                    let oy0 = cut_usize32(0.0f32.max(y0 / k - p), "a run's top")?;
                    let ox1 = cut_usize32(big_w.min(x1 / k + p), "a run's right")?;
                    let oy1 = cut_usize32(big_h.min(y1 / k + p), "a run's bottom")?;
                    if ox1 > ox0 + 2 && oy1 > oy0 + 2 {
                        let piece = cropped(&im, ox0, oy0, ox1, oy1)?;
                        let big = scaled(&piece, ks)?;
                        let again = recognise(&e, &big)?;
                        if again.len() == 1 {
                            let mut t2: Vec<u8> = Vec::new();
                            for (i, w) in again[0].iter().enumerate() {
                                if i > 0 {
                                    t2.push(b' ');
                                }
                                t2.extend_from_slice(&w.text);
                            }
                            let mut nt: Vec<Vec<u8>> = Vec::new();
                            for i in 0..ws.len() {
                                if i == sm[0] {
                                    nt.push(t2.clone());
                                } else if !sm.contains(&i) {
                                    nt.push(texts[i].clone());
                                }
                            }
                            texts = nt;
                            n_reread += 1;
                        }
                    }
                }
            }
        }
        let text = texts.join(&b' ');
        let (mut bx0, mut by0, mut bx1, mut by1) = (1e9f32, 1e9f32, 0.0f32, 0.0f32);
        let mut tops: Vec<f32> = Vec::new();
        let mut bots: Vec<f32> = Vec::new();
        for w in ws {
            bx0 = bx0.min(w.x);
            by0 = by0.min(w.y);
            bx1 = bx1.max(w.x + w.w);
            by1 = by1.max(w.y + w.h);
            tops.push(w.y);
            bots.push(w.y + w.h);
        }
        sort_f32(&mut tops);
        sort_f32(&mut bots);
        let lo = (ws.len() - 1) / 2;
        let hi = ws.len() / 2;
        out.push(PLine {
            text,
            bbox: [(bx0 / k).round(), (by0 / k).round(), (bx1 / k).round(), (by1 / k).round()],
            mid: [((tops[lo] + tops[hi]) / 2.0 / k * 10.0).round() / 10.0, ((bots[lo] + bots[hi]) / 2.0 / k * 10.0).round() / 10.0],
        });
    }
    let ms = timer.elapsed().as_nanos() / 1_000_000;
    let mut summary = b"lang ".to_vec();
    summary.extend_from_slice(lang);
    summary.extend_from_slice(
        format!("  image {}x{}  lines {}  words {}  angle 0  ms {}  scale {:.2}  reread {}  in process", im.w, im.h, out.len(), n_words, ms, k, n_reread)
            .as_bytes(),
    );
    Ok(PRead { summary, lines: out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_is_read_as_zig_reads_it() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(utf8_of_wide(&[0x48, 0xE9]).ok(), Some("Hé".as_bytes().to_vec()));
        assert_eq!(utf8_of_wide(&[0xD83D, 0xDE00]).ok(), Some("😀".as_bytes().to_vec()));
        assert!(matches!(utf8_of_wide(&[0xD83D]), Err(Fail::Err("DanglingSurrogateHalf"))));
        assert!(matches!(utf8_of_wide(&[0xD83D, 0x41]), Err(Fail::Err("ExpectedSecondSurrogateHalf"))));
        assert!(matches!(utf8_of_wide(&[0xDE00]), Err(Fail::Err("UnexpectedSecondSurrogateHalf"))));
    }
}
