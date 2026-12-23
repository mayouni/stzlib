//! The cameras of Windows, through Media Foundation, and their settings, through DirectShow's two control interfaces.
//!
//! A COM interface is reached through its vtable, as voice's com.rs does; every slot and constant here was read from the
//! headers Zig ships (mfobjects.h, mfidl.h, mfreadwrite.h, strmif.h) by check/headers_win.c.
//! mfplat.dll, mf.dll and mfreadwrite.dll have no import library in the toolchain this engine builds with, so they are
//! loaded from the system folder on first use. A Windows without them (the N editions) says so and lists no camera.

use crate::camera::{EXPOSURE, Entry, GAIN, RGB, Setting, Shot, Sink, WHITE, epoch_ms, exposure_from_log, exposure_to_log};
use crate::pixels::bgrx_to_rgb;
use std::ffi::{CStr, c_int, c_void};
use std::ptr::{NonNull, null_mut};
use std::sync::OnceLock;

pub const TIER: i64 = 2;

type Hresult = i32;
type Raw = *mut c_void;

/// GUID (guiddef.h)
#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const SOURCE_TYPE: Guid = Guid(0xc60ac5fe, 0x252a, 0x478f, [0xa0, 0xef, 0xbc, 0x8f, 0xa5, 0xf7, 0xca, 0xd3]);
const VIDCAP: Guid = Guid(0x8ac3587a, 0x4ae7, 0x42d8, [0x99, 0xe0, 0x0a, 0x60, 0x13, 0xee, 0xf9, 0x0f]);
const LINK: Guid = Guid(0x58f0aad8, 0x22bf, 0x4f8a, [0xbb, 0x3d, 0xd2, 0xc4, 0x97, 0x8c, 0x6e, 0x2f]);
const FRIENDLY: Guid = Guid(0x60d0e559, 0x52f8, 0x4fa2, [0xbb, 0xce, 0xac, 0xdb, 0x34, 0xa8, 0xec, 0x01]);
const IID_SOURCE: Guid = Guid(0x279a808d, 0xaec7, 0x40c8, [0x9c, 0x6b, 0xa6, 0xb4, 0x92, 0xc7, 0x8a, 0x66]);
const VIDEO_PROCESSING: Guid = Guid(0xfb394f3d, 0xccf1, 0x42ee, [0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d]);
const MAJOR_TYPE: Guid = Guid(0x48eba18e, 0xf8c9, 0x4687, [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f]);
const SUBTYPE: Guid = Guid(0xf7e34c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
const FRAME_SIZE: Guid = Guid(0x1652c33d, 0xd6b2, 0x4012, [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d]);
const FRAME_RATE: Guid = Guid(0xc459a2e8, 0x3d2c, 0x4e44, [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0]);
const DEFAULT_STRIDE: Guid = Guid(0x644b4e48, 0x1e02, 0x4516, [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6]);
const VIDEO: Guid = Guid(0x73646976, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
const RGB32: Guid = Guid(22, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
const DEVICE_TIME: Guid = Guid(0x8f3e35e7, 0x2dcd, 0x4887, [0x86, 0x22, 0x2a, 0x58, 0xba, 0xa6, 0x52, 0xb0]);
const IID_CONTROL: Guid = Guid(0xc6e13370, 0x30ac, 0x11d0, [0xa1, 0x8c, 0x00, 0xa0, 0xc9, 0x11, 0x89, 0x56]);
const IID_AMP: Guid = Guid(0xc6e13360, 0x30ac, 0x11d0, [0xa1, 0x8c, 0x00, 0xa0, 0xc9, 0x11, 0x89, 0x56]);

const FIRST_VIDEO: u32 = 0xFFFF_FFFC;
const COINIT_MULTITHREADED: u32 = 0;
const MF_VERSION: u32 = 0x0002_0070;
const MFSTARTUP_LITE: u32 = 1;
const READ_ERROR_OR_END: u32 = 0x1 | 0x2; // MF_SOURCE_READERF_ERROR, _ENDOFSTREAM
const READ_TYPE_CHANGED: u32 = 0x20; // MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;

// vtable slots, each the member's place in its interface's Vtbl struct
const QUERY_INTERFACE: usize = 0;
const RELEASE: usize = 2;
mod attributes {
    // IMFAttributes, which IMFActivate, IMFMediaType and IMFSample begin with
    pub const GET_UINT32: usize = 7;
    pub const GET_UINT64: usize = 8;
    pub const GET_ALLOCATED_STRING: usize = 13;
    pub const SET_UINT32: usize = 21;
    pub const SET_GUID: usize = 24;
}
const ACTIVATE_OBJECT: usize = 33;
const SOURCE_SHUTDOWN: usize = 12;
mod reader {
    pub const GET_NATIVE_MEDIA_TYPE: usize = 5;
    pub const GET_CURRENT_MEDIA_TYPE: usize = 6;
    pub const SET_CURRENT_MEDIA_TYPE: usize = 7;
    pub const READ_SAMPLE: usize = 9;
}
const CONVERT_TO_CONTIGUOUS_BUFFER: usize = 41;
const BUFFER_LOCK: usize = 3;
const BUFFER_UNLOCK: usize = 4;
// IAMCameraControl and IAMVideoProcAmp have the same three
const CONTROL_GET_RANGE: usize = 3;
const CONTROL_SET: usize = 4;
const CONTROL_GET: usize = 5;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: Raw, co_init: u32) -> Hresult;
    fn CoUninitialize();
    fn CoTaskMemFree(p: Raw);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Raw, flags: u32) -> Raw;
    fn GetProcAddress(module: Raw, name: *const u8) -> *const c_void;
    fn QueryPerformanceCounter(n: *mut i64) -> c_int;
    fn QueryPerformanceFrequency(n: *mut i64) -> c_int;
}

fn bad(hr: Hresult) -> bool {
    hr < 0
}
fn hex(hr: Hresult) -> u32 {
    hr.cast_unsigned()
}

// ---------------------------------------------------------------- COM

/// An interface pointer this library owns one reference of, released when it is dropped.
struct Com(NonNull<c_void>);

// SAFETY: the objects kept here are Media Foundation's (free-threaded) and the capture source's two control interfaces,
// which camera.zig also calls from its caller's thread while its own thread reads; a reference may be released on any
// thread of the process' multithreaded apartment.
unsafe impl Send for Com {}
// SAFETY: as above: their methods may be called from several threads at once.
unsafe impl Sync for Com {}

impl Com {
    /// The reference a call wrote to `p`; None when it wrote none.
    fn own(p: Raw) -> Option<Com> {
        NonNull::new(p).map(Com)
    }
    fn raw(&self) -> Raw {
        self.0.as_ptr()
    }
    /// The function in slot `index` of the object's vtable, typed as `F`.
    ///
    /// # Safety
    /// The object's interface has a slot `index` of the C signature `F` declares, the object its first argument; `F` is
    /// an `unsafe extern "system"` function pointer.
    unsafe fn method<F: Copy>(&self, index: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        // SAFETY: a COM object's first word is its vtable, an array of function pointers; the rest is this contract.
        unsafe {
            let vtbl: *const *const c_void = *self.raw().cast::<*const *const c_void>();
            std::mem::transmute_copy::<*const c_void, F>(&*vtbl.add(index))
        }
    }
    fn query(&self, iid: &Guid) -> Option<Com> {
        let mut out: Raw = null_mut();
        // SAFETY: IUnknown::QueryInterface(This, REFIID, void**), slot 0 of every interface.
        let hr = unsafe {
            let f: unsafe extern "system" fn(Raw, *const Guid, *mut Raw) -> Hresult = self.method(QUERY_INTERFACE);
            f(self.raw(), iid, &mut out)
        };
        if bad(hr) { None } else { Com::own(out) }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: this value owns one reference, given back once, here; IUnknown::Release(This), slot 2.
        unsafe {
            let f: unsafe extern "system" fn(Raw) -> u32 = self.method(RELEASE);
            f(self.raw());
        }
    }
}

// The attributes every caller below reads and writes: `a` is an IMFAttributes, or an interface that begins with it.

fn get_u32(a: &Com, key: &Guid) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: IMFAttributes::GetUINT32(This, REFGUID, UINT32*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(Raw, *const Guid, *mut u32) -> Hresult = a.method(attributes::GET_UINT32);
        f(a.raw(), key, &mut v)
    };
    if bad(hr) { None } else { Some(v) }
}

fn get_u64(a: &Com, key: &Guid) -> Option<u64> {
    let mut v = 0u64;
    // SAFETY: IMFAttributes::GetUINT64(This, REFGUID, UINT64*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(Raw, *const Guid, *mut u64) -> Hresult = a.method(attributes::GET_UINT64);
        f(a.raw(), key, &mut v)
    };
    if bad(hr) { None } else { Some(v) }
}

/// Two numbers kept in one, the first in the high half: a size, or a rate's two terms.
fn get_pair(a: &Com, key: &Guid) -> (u32, u32) {
    get_u64(a, key).map_or((0, 0), |v| ((v >> 32) as u32, v as u32))
}

/// A text; empty when there is none or it is not UTF-16.
fn get_text(a: &Com, key: &Guid) -> Vec<u8> {
    let mut p: *mut u16 = null_mut();
    let mut n = 0u32;
    // SAFETY: IMFAttributes::GetAllocatedString(This, REFGUID, LPWSTR*, UINT32*); the text is CoTaskMem, freed below.
    let hr = unsafe {
        let f: unsafe extern "system" fn(Raw, *const Guid, *mut *mut u16, *mut u32) -> Hresult =
            a.method(attributes::GET_ALLOCATED_STRING);
        f(a.raw(), key, &mut p, &mut n)
    };
    if bad(hr) || p.is_null() {
        return Vec::new();
    }
    // SAFETY: the call answered n units at p, this function's to free, once.
    unsafe {
        let text = String::from_utf16(std::slice::from_raw_parts(p, n as usize)).unwrap_or_default();
        CoTaskMemFree(p.cast());
        text.into_bytes()
    }
}

fn set_u32(a: &Com, key: &Guid, v: u32) {
    // SAFETY: IMFAttributes::SetUINT32(This, REFGUID, UINT32).
    unsafe {
        let f: unsafe extern "system" fn(Raw, *const Guid, u32) -> Hresult = a.method(attributes::SET_UINT32);
        f(a.raw(), key, v);
    }
}

fn set_guid(a: &Com, key: &Guid, v: &Guid) {
    // SAFETY: IMFAttributes::SetGUID(This, REFGUID, REFGUID), which copies both.
    unsafe {
        let f: unsafe extern "system" fn(Raw, *const Guid, *const Guid) -> Hresult = a.method(attributes::SET_GUID);
        f(a.raw(), key, v);
    }
}

// ---------------------------------------------------------------- Media Foundation

/// The functions of Media Foundation this file calls.
struct Mf {
    startup: unsafe extern "system" fn(u32, u32) -> Hresult,
    create_attributes: unsafe extern "system" fn(*mut Raw, u32) -> Hresult,
    create_media_type: unsafe extern "system" fn(*mut Raw) -> Hresult,
    enum_device_sources: unsafe extern "system" fn(Raw, *mut *mut Raw, *mut u32) -> Hresult,
    create_reader: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> Hresult,
}

fn load() -> Option<Mf> {
    fn module(name: &str) -> Raw {
        let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: w is a NUL-terminated wide text that lives for the call; the system folder alone is searched.
        unsafe { LoadLibraryExW(w.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }
    }
    /// # Safety
    /// `F` is the signature of the function `name` in `module`.
    unsafe fn symbol<F: Copy>(module: Raw, name: &CStr) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        if module.is_null() {
            return None;
        }
        // SAFETY: module is a loaded library, never let go; name is NUL-terminated; F is this function's contract.
        unsafe {
            let p = GetProcAddress(module, name.as_ptr().cast());
            if p.is_null() { None } else { Some(std::mem::transmute_copy::<*const c_void, F>(&p)) }
        }
    }
    let (plat, mf, rw) = (module("mfplat.dll"), module("mf.dll"), module("mfreadwrite.dll"));
    // SAFETY: the signatures of mfapi.h, mfidl.h and mfreadwrite.h.
    unsafe {
        Some(Mf {
            startup: symbol(plat, c"MFStartup")?,
            create_attributes: symbol(plat, c"MFCreateAttributes")?,
            create_media_type: symbol(plat, c"MFCreateMediaType")?,
            enum_device_sources: symbol(mf, c"MFEnumDeviceSources")?,
            create_reader: symbol(rw, c"MFCreateSourceReaderFromMediaSource")?,
        })
    }
}

impl Mf {
    fn attributes(&self) -> Option<Com> {
        let mut a: Raw = null_mut();
        // SAFETY: MFCreateAttributes(IMFAttributes**, UINT32).
        let hr = unsafe { (self.create_attributes)(&mut a, 1) };
        if bad(hr) { None } else { Com::own(a) }
    }
    fn media_type(&self) -> Option<Com> {
        let mut t: Raw = null_mut();
        // SAFETY: MFCreateMediaType(IMFMediaType**).
        let hr = unsafe { (self.create_media_type)(&mut t) };
        if bad(hr) { None } else { Com::own(t) }
    }
}

/// Media Foundation, started once for the process and never shut down.
fn media_foundation() -> Result<&'static Mf, String> {
    static MF: OnceLock<Option<Mf>> = OnceLock::new();
    static STARTED: OnceLock<()> = OnceLock::new();
    // SAFETY: a call with no pointer. An apartment of another kind on this thread is no obstacle: Media Foundation's
    // objects are free-threaded.
    unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) };
    let Some(mf) = MF.get_or_init(load) else {
        return Err(String::from("this Windows has no Media Foundation"));
    };
    if STARTED.get().is_none() {
        // SAFETY: MFStartup(ULONG, DWORD); a second start, were two threads here at once, only counts one more.
        let hr = unsafe { (mf.startup)(MF_VERSION, MFSTARTUP_LITE) };
        if bad(hr) {
            return Err(format!("Media Foundation did not start (0x{:08x})", hex(hr)));
        }
        STARTED.get_or_init(|| ());
    }
    Ok(mf)
}

/// Every camera the system lists, not one of them opened.
fn activates(mf: &Mf) -> Result<Vec<Com>, String> {
    let Some(attrs) = mf.attributes() else { return Ok(Vec::new()) };
    set_guid(&attrs, &SOURCE_TYPE, &VIDCAP);
    let mut list: *mut Raw = null_mut();
    let mut n = 0u32;
    // SAFETY: MFEnumDeviceSources(IMFAttributes*, IMFActivate***, UINT32*).
    let hr = unsafe { (mf.enum_device_sources)(attrs.raw(), &mut list, &mut n) };
    if bad(hr) {
        return Err(format!("the system gave no list of cameras (0x{:08x})", hex(hr)));
    }
    if list.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: the call answered n pointers at list, each with a reference that is the caller's, and list to free.
    unsafe {
        let all = std::slice::from_raw_parts(list, n as usize).iter().filter_map(|&p| Com::own(p)).collect();
        CoTaskMemFree(list.cast());
        Ok(all)
    }
}

pub fn list() -> Result<Vec<Entry>, String> {
    let all = activates(media_foundation()?)?;
    Ok(all.iter().map(|a| Entry { name: get_text(a, &FRIENDLY), id: get_text(a, &LINK) }).collect())
}

// ---------------------------------------------------------------- a camera that is on

pub struct Device {
    amp: Option<Com>,
    control: Option<Com>,
    reader: Option<Com>,
    source: Com,
    w: u32,
    h: u32,
    fps: f64,
    stride: i32,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.amp = None;
        self.control = None;
        self.reader = None;
        // SAFETY: IMFMediaSource::Shutdown(This), on the source this value still holds; its reference goes after.
        unsafe {
            let f: unsafe extern "system" fn(Raw) -> Hresult = self.source.method(SOURCE_SHUTDOWN);
            f(self.source.raw());
        }
    }
}

fn refused(what: &str, hr: Hresult) -> String {
    match hex(hr) {
        0x8007_0005 => String::from("Windows does not let this program use the camera (Settings, Privacy, Camera)"),
        0xC00D_3704 | 0xC00D_3EA3 => String::from("another program is using this camera"),
        code => format!("could not {what} the camera (0x{code:08x})"),
    }
}

/// The type number `i` of the camera's own; None past the last.
fn native_type(r: &Com, i: u32) -> Option<Com> {
    let mut t: Raw = null_mut();
    // SAFETY: IMFSourceReader::GetNativeMediaType(This, DWORD, DWORD, IMFMediaType**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(Raw, u32, u32, *mut Raw) -> Hresult = r.method(reader::GET_NATIVE_MEDIA_TYPE);
        f(r.raw(), FIRST_VIDEO, i, &mut t)
    };
    if bad(hr) { None } else { Com::own(t) }
}

fn set_type(r: &Com, t: &Com) -> Hresult {
    // SAFETY: IMFSourceReader::SetCurrentMediaType(This, DWORD, DWORD* reserved, IMFMediaType*).
    unsafe {
        let f: unsafe extern "system" fn(Raw, u32, *mut u32, Raw) -> Hresult = r.method(reader::SET_CURRENT_MEDIA_TYPE);
        f(r.raw(), FIRST_VIDEO, null_mut(), t.raw())
    }
}

/// A setting as the driver holds it.
#[derive(Default)]
struct Held {
    min: i32,
    max: i32,
    step: i32,
    caps: i32,
    v: i32,
    flag: i32,
}

impl Device {
    pub fn open(id: &[u8], w: u32, h: u32, fps: f64) -> Result<Device, String> {
        let gone = || String::from("that camera is not there any more");
        let mf = media_foundation().map_err(|_| gone())?;
        let all = activates(mf).map_err(|_| gone())?;
        let act = all.into_iter().find(|a| get_text(a, &LINK) == id).ok_or_else(gone)?;
        let mut source: Raw = null_mut();
        // SAFETY: IMFActivate::ActivateObject(This, REFIID, void**).
        let hr = unsafe {
            let f: unsafe extern "system" fn(Raw, *const Guid, *mut Raw) -> Hresult = act.method(ACTIVATE_OBJECT);
            f(act.raw(), &IID_SOURCE, &mut source)
        };
        let source = match Com::own(source) {
            Some(s) if !bad(hr) => s,
            _ => return Err(refused("open", hr)),
        };
        // from here on the camera is on, and Device's Drop turns it off whatever fails
        let mut d = Device {
            amp: source.query(&IID_AMP),
            control: source.query(&IID_CONTROL),
            reader: None,
            source,
            w,
            h,
            fps,
            stride: 0,
        };
        let attrs = mf.attributes().ok_or_else(|| refused("prepare", -1))?;
        set_u32(&attrs, &VIDEO_PROCESSING, 1);
        let mut r: Raw = null_mut();
        // SAFETY: MFCreateSourceReaderFromMediaSource(IMFMediaSource*, IMFAttributes*, IMFSourceReader**).
        let hr = unsafe { (mf.create_reader)(d.source.raw(), attrs.raw(), &mut r) };
        let r = match Com::own(r) {
            Some(r) if !bad(hr) => &*d.reader.insert(r),
            _ => return Err(refused("read", hr)),
        };

        // the camera's own mode of that size, its rate the nearest to the one asked for
        let mut best: Option<(Com, f64)> = None;
        for t in (0..).map_while(|i| native_type(r, i)) {
            let (num, den) = get_pair(&t, &FRAME_RATE);
            let rate = if den == 0 { 0.0 } else { f64::from(num) / f64::from(den) };
            let gap = best.as_ref().map_or(1e9, |(_, had)| (had - fps).abs());
            if get_pair(&t, &FRAME_SIZE) == (w, h) && (rate - fps).abs() < gap {
                best = Some((t, rate));
            }
        }
        let Some((mode, rate)) = best else {
            return Err(format!("this camera has no mode of {w} by {h}"));
        };
        d.fps = rate;
        let hr = set_type(r, &mode);
        if bad(hr) {
            return Err(refused("set the mode of", hr));
        }
        let out = mf.media_type().ok_or_else(|| refused("prepare", -1))?;
        set_guid(&out, &MAJOR_TYPE, &VIDEO);
        set_guid(&out, &SUBTYPE, &RGB32);
        let hr = set_type(r, &out);
        if bad(hr) {
            return Err(refused("convert the pixels of", hr));
        }
        let mut now: Raw = null_mut();
        // SAFETY: IMFSourceReader::GetCurrentMediaType(This, DWORD, IMFMediaType**).
        let hr = unsafe {
            let f: unsafe extern "system" fn(Raw, u32, *mut Raw) -> Hresult = r.method(reader::GET_CURRENT_MEDIA_TYPE);
            f(r.raw(), FIRST_VIDEO, &mut now)
        };
        let now = match Com::own(now) {
            Some(t) if !bad(hr) => t,
            _ => return Err(refused("describe the frames of", -1)),
        };
        (d.w, d.h) = get_pair(&now, &FRAME_SIZE);
        // RGB32 with no stride stated is Windows' old bitmap: the bottom row first
        d.stride = get_u32(&now, &DEFAULT_STRIDE).map_or_else(|| -((d.w * 4).cast_signed()), u32::cast_signed);
        Ok(d)
    }

    pub fn mode(&self) -> (u32, u32, f64) {
        (self.w, self.h, self.fps)
    }

    /// Reads until the sink is stopped, or until the camera fails: then the system's code.
    pub fn read_frames(&self, sink: &Sink) -> Result<(), u32> {
        let _apartment = Apartment::enter();
        let Some(r) = &self.reader else { return Err(1) };
        while !sink.stopped() {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, null_mut());
            // SAFETY: IMFSourceReader::ReadSample(This, DWORD, DWORD, DWORD*, DWORD*, LONGLONG*, IMFSample**).
            let hr = unsafe {
                let f: unsafe extern "system" fn(Raw, u32, u32, *mut u32, *mut u32, *mut i64, *mut Raw) -> Hresult =
                    r.method(reader::READ_SAMPLE);
                f(r.raw(), FIRST_VIDEO, 0, null_mut(), &mut flags, &mut time, &mut sample)
            };
            let sample = Com::own(sample);
            if bad(hr) || flags & READ_ERROR_OR_END != 0 {
                return Err(hex(hr));
            }
            if flags & READ_TYPE_CHANGED != 0 {
                return Err(1);
            }
            if let Some(s) = sample {
                self.keep(&s, sink);
            }
        }
        Ok(())
    }

    /// One sample's pixels and time, into the sink; a sample too short for a picture is let go.
    fn keep(&self, sample: &Com, sink: &Sink) {
        let mut b: Raw = null_mut();
        // SAFETY: IMFSample::ConvertToContiguousBuffer(This, IMFMediaBuffer**).
        let hr = unsafe {
            let f: unsafe extern "system" fn(Raw, *mut Raw) -> Hresult = sample.method(CONVERT_TO_CONTIGUOUS_BUFFER);
            f(sample.raw(), &mut b)
        };
        let Some(buffer) = Com::own(b).filter(|_| !bad(hr)) else { return };
        let Some(locked) = Locked::new(&buffer) else { return };
        let bytes = locked.bytes();
        let (w, h) = (self.w as usize, self.h as usize);
        let step = self.stride.unsigned_abs() as usize;
        if bytes.len() < step * h || step < w * 4 {
            return;
        }
        let stamp = get_u64(sample, &DEVICE_TIME).filter(|&t| t > 0);
        let time_ms = stamp.map_or_else(epoch_ms, |t| epoch_ms() - (counter_ms() - t as f64 / 10_000.0));
        let shot = Shot { w: self.w, h: self.h, kind: RGB, time_ms, at_capture: stamp.is_some() };
        sink.put(shot, w * h * 3, |px, _| bgrx_to_rgb(bytes, w, h, self.stride as isize, px));
    }

    // exposure 4 and focus 6 are the camera's; gain 9 and white balance 7 the picture processor's
    fn control_of(&self, which: i64) -> Option<(&Com, i32)> {
        match which {
            EXPOSURE => self.control.as_ref().map(|k| (k, 4)),
            GAIN => self.amp.as_ref().map(|k| (k, 9)),
            WHITE => self.amp.as_ref().map(|k| (k, 7)),
            _ => self.control.as_ref().map(|k| (k, 6)),
        }
    }

    fn held(&self, which: i64) -> Option<Held> {
        let (k, property) = self.control_of(which)?;
        let mut q = Held::default();
        let mut default = 0i32;
        // SAFETY: GetRange(This, long, long* min, max, step, default, caps) and Get(This, long, long* value, flags), at
        // the same slots of IAMCameraControl and IAMVideoProcAmp; a C long of Windows has 32 bits.
        unsafe {
            type Range = unsafe extern "system" fn(Raw, i32, *mut i32, *mut i32, *mut i32, *mut i32, *mut i32) -> Hresult;
            let f: Range = k.method(CONTROL_GET_RANGE);
            if bad(f(k.raw(), property, &mut q.min, &mut q.max, &mut q.step, &mut default, &mut q.caps)) {
                return None;
            }
            let f: unsafe extern "system" fn(Raw, i32, *mut i32, *mut i32) -> Hresult = k.method(CONTROL_GET);
            if bad(f(k.raw(), property, &mut q.v, &mut q.flag)) {
                return None;
            }
        }
        Some(q)
    }

    pub fn setting(&self, which: i64) -> Option<Setting> {
        let q = self.held(which)?;
        let unit = |v: i32| if which == EXPOSURE { exposure_from_log(v) } else { f64::from(v) };
        Some(Setting {
            value: unit(q.v),
            auto: q.flag & 1 != 0,
            min: unit(q.min),
            max: unit(q.max),
            can_auto: q.caps & 1 != 0,
            can_lock: q.caps & 2 != 0,
        })
    }

    pub fn set(&self, which: i64, value: f64, auto: bool) -> bool {
        let (Some(q), Some((k, property))) = (self.held(which), self.control_of(which)) else { return false };
        let v = if auto {
            q.v
        } else if which == EXPOSURE {
            exposure_to_log(value)
        } else {
            on_step(value, &q)
        };
        // SAFETY: Set(This, long property, long value, long flags); flag 1 automatic, 2 by hand.
        let hr = unsafe {
            let f: unsafe extern "system" fn(Raw, i32, i32, i32) -> Hresult = k.method(CONTROL_SET);
            f(k.raw(), property, v, if auto { 1 } else { 2 })
        };
        !bad(hr)
    }
}

/// The value the driver has nearest to the one asked for.
fn on_step(value: f64, q: &Held) -> i32 {
    let step = f64::from(q.step.max(1));
    let least = f64::from(q.min);
    (least + ((value - least) / step).round() * step).min(f64::from(q.max)) as i32
}

/// The performance counter in milliseconds, the clock of a sample's device time.
fn counter_ms() -> f64 {
    let (mut n, mut f) = (0i64, 0i64);
    // SAFETY: each call writes one 64-bit integer.
    unsafe {
        QueryPerformanceCounter(&mut n);
        QueryPerformanceFrequency(&mut f);
    }
    n as f64 * 1000.0 / f as f64
}

/// This thread's place in the multithreaded apartment, left when dropped.
struct Apartment(bool);

impl Apartment {
    fn enter() -> Apartment {
        // SAFETY: a call with no pointer, on a thread this library made.
        Apartment(!bad(unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) }))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: it answers the CoInitializeEx of enter, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// A media buffer's bytes, held in place until this is dropped.
struct Locked<'a> {
    buffer: &'a Com,
    p: *const u8,
    len: usize,
}

impl Locked<'_> {
    fn new(buffer: &Com) -> Option<Locked<'_>> {
        let (mut p, mut len): (*mut u8, u32) = (null_mut(), 0);
        // SAFETY: IMFMediaBuffer::Lock(This, BYTE**, DWORD* max or null, DWORD* length).
        let hr = unsafe {
            let f: unsafe extern "system" fn(Raw, *mut *mut u8, *mut u32, *mut u32) -> Hresult = buffer.method(BUFFER_LOCK);
            f(buffer.raw(), &mut p, null_mut(), &mut len)
        };
        if bad(hr) {
            return None;
        }
        Some(Locked { buffer, p, len: if p.is_null() { 0 } else { len as usize } })
    }
    fn bytes(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: Lock answered len bytes at p, which stay readable until Unlock, in this value's Drop.
        unsafe { std::slice::from_raw_parts(self.p, self.len) }
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        // SAFETY: IMFMediaBuffer::Unlock(This), once for the Lock that made this value.
        unsafe {
            let f: unsafe extern "system" fn(Raw) -> Hresult = self.buffer.method(BUFFER_UNLOCK);
            f(self.buffer.raw());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_goes_to_the_drivers_nearest_step() {
        let q = Held { min: 2800, max: 6500, step: 10, ..Held::default() };
        assert_eq!(on_step(4004.0, &q), 4000);
        assert_eq!(on_step(4006.0, &q), 4010);
        let q = Held { min: 0, max: 255, step: 100, ..Held::default() };
        assert_eq!(on_step(255.0, &q), 255, "never past the most");
        let q = Held { min: 0, max: 100, step: 0, ..Held::default() };
        assert_eq!(on_step(33.4, &q), 33, "a driver that states no step has a step of 1");
    }

    #[test]
    fn the_systems_list_can_be_read_twice() {
        assert_eq!(list().map(|l| l.len()), list().map(|l| l.len()));
    }
}
