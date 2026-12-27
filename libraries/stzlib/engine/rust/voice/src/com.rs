//! What voice.rs and listen.rs call outside Rust, declared by hand: COM and SAPI 5.4 (sapi54.h, objbase.h,
//! combaseapi.h and winnls.h of the MinGW headers Zig ships, which the Zig engine compiles against). A SAPI interface
//! is reached through its vtable: `method::<F>(object, index)` reads slot `index`, its position in the header's
//! `<Interface>Vtbl` struct (IUnknown's three first). Every interface pointer is kept as its address in the modules'
//! tables, and every call goes through one of the functions here.

use std::ffi::{c_int, c_void};

pub type Hresult = i32;

/// GUID (guiddef.h)
#[repr(C)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

/// WAVEFORMATEX (mmeapi.h): every field at its natural offset, cbSize at 16.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WaveFormatEx {
    pub format_tag: u16,
    pub channels: u16,
    pub samples_per_sec: u32,
    pub avg_bytes_per_sec: u32,
    pub block_align: u16,
    pub bits_per_sample: u16,
    pub cb_size: u16,
}

/// SPEVENT (sapi54.h): two 16-bit fields (bit fields in C), a ULONG, an 8-aligned ULONGLONG, WPARAM, LPARAM -- 32
/// bytes on x64, as listen.zig's hand declaration and its layout test say.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SpEvent {
    pub event_id: u16,
    pub l_param_type: u16,
    pub stream_num: u32,
    pub audio_stream_offset: u64,
    pub w_param: usize,
    pub l_param: isize,
}

/// SPPHRASERULE (sapi54.h line 5675)
#[repr(C)]
pub struct SpPhraseRule {
    pub name: *const u16,
    pub id: u32,
    pub first_element: u32,
    pub count_of_elements: u32,
    pub next_sibling: *const c_void,
    pub first_child: *const c_void,
    pub sr_engine_confidence: f32,
    pub confidence: i8,
}

/// The head of SPPHRASE (SPPHRASE_50, sapi54.h line 5717), as far as Rule: the only field read.
#[repr(C)]
pub struct SpPhraseHead {
    pub cb_size: u32,
    pub lang_id: u16,
    pub homophone_group_id: u16,
    pub grammar_id: u64,
    pub start_time: u64,
    pub audio_stream_position: u64,
    pub audio_size_bytes: u32,
    pub retained_size_bytes: u32,
    pub audio_size_time: u32,
    pub rule: SpPhraseRule,
}

pub const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Guid {
    Guid { data1, data2, data3, data4 }
}

// the class and interface ids voice.zig and listen.zig write out
pub const CLSID_SP_VOICE: Guid = guid(0x96749377, 0x3391, 0x11D2, [0x9E, 0xE3, 0x00, 0xC0, 0x4F, 0x79, 0x73, 0x96]);
pub const IID_ISP_VOICE: Guid = guid(0x6C44DF74, 0x72B9, 0x4992, [0xA1, 0xEC, 0xEF, 0x99, 0x6E, 0x04, 0x22, 0xD4]);
pub const CLSID_SP_STREAM: Guid = guid(0x715D9C59, 0x4442, 0x11D2, [0x96, 0x05, 0x00, 0xC0, 0x4F, 0x8E, 0xE6, 0x28]);
pub const IID_ISP_STREAM: Guid = guid(0x12E3CCA9, 0x7518, 0x44C5, [0xA5, 0xE7, 0xBA, 0x5A, 0x79, 0xCB, 0x92, 0x9E]);
pub const SPDFID_WAVE_FORMAT_EX: Guid = guid(0xC31ADBAE, 0x527F, 0x4FF5, [0xA2, 0x30, 0xF6, 0x2B, 0xB6, 0x1F, 0xF7, 0x0C]);
pub const CLSID_SP_OBJECT_TOKEN_CATEGORY: Guid =
    guid(0xA910187F, 0x0C7A, 0x45AC, [0x92, 0xCC, 0x59, 0xED, 0xAF, 0xB7, 0x7B, 0x53]);
pub const IID_ISP_OBJECT_TOKEN_CATEGORY: Guid =
    guid(0x2D3D3845, 0x39AF, 0x4850, [0xBB, 0xF9, 0x40, 0xB4, 0x97, 0x80, 0x01, 0x1D]);
pub const CLSID_SP_OBJECT_TOKEN: Guid = guid(0xEF411752, 0x3736, 0x4CB4, [0x9C, 0x8C, 0x8E, 0xF4, 0xCC, 0xB5, 0x8E, 0xFE]);
pub const IID_ISP_OBJECT_TOKEN: Guid = guid(0x14056589, 0xE16C, 0x11D2, [0xBB, 0x90, 0x00, 0xC0, 0x4F, 0x8E, 0xE6, 0xC0]);
pub const CLSID_SP_INPROC_RECOGNIZER: Guid =
    guid(0x41B89B6B, 0x9399, 0x11D2, [0x96, 0x23, 0x00, 0xC0, 0x4F, 0x8E, 0xE6, 0x28]);
pub const IID_ISP_RECOGNIZER: Guid = guid(0xC2B5F241, 0xDAA0, 0x4507, [0x9E, 0x16, 0x5A, 0x1E, 0xAA, 0x2B, 0x7A, 0x5C]);

// combaseapi.h line 135, objbase.h line 17, winnt.h line 1391
pub const CLSCTX_ALL: u32 = 0x1 | 0x2 | 0x4 | 0x10;
pub const COINIT_APARTMENTTHREADED: u32 = 0x2;
pub const LOCALE_NAME_MAX_LENGTH: usize = 85;
/// RPC_E_CHANGED_MODE (winerror.h)
pub const RPC_E_CHANGED_MODE: Hresult = i32::from_ne_bytes(0x8001_0106u32.to_ne_bytes());

// vtable slots (sapi54.h, each interface's Vtbl struct; IUnknown is 0..2)
pub const RELEASE: usize = 2;
pub mod istream {
    pub const WRITE: usize = 4;
    pub const SEEK: usize = 5;
}
pub mod ispstream {
    pub const SET_BASE_STREAM: usize = 15;
}
pub mod ispvoice {
    pub const SET_OUTPUT: usize = 13;
    pub const SET_VOICE: usize = 18;
    pub const SPEAK: usize = 20;
    pub const SET_RATE: usize = 28;
    pub const SET_VOLUME: usize = 30;
}
pub mod ispdatakey {
    pub const GET_STRING_VALUE: usize = 6;
    pub const OPEN_KEY: usize = 9;
}
pub mod ispcategory {
    pub const SET_ID: usize = 15;
    pub const ENUM_TOKENS: usize = 18;
}
pub mod isptoken {
    pub const SET_ID: usize = 15;
}
pub mod ienumtokens {
    pub const ITEM: usize = 7;
    pub const GET_COUNT: usize = 8;
}
pub mod isprecognizer {
    pub const SET_PROPERTY_NUM: usize = 3; // ISpProperties, which ISpRecognizer extends
    pub const SET_INPUT: usize = 9;
    pub const CREATE_RECO_CONTEXT: usize = 12;
    pub const SET_RECO_PROFILE: usize = 14;
}
pub mod isprecocontext {
    pub const WAIT_FOR_NOTIFY_EVENT: usize = 8;
    pub const SET_INTEREST: usize = 10;
    pub const GET_EVENTS: usize = 11;
    pub const CREATE_GRAMMAR: usize = 14;
}
pub mod isprecogrammar {
    pub const RESET_GRAMMAR: usize = 3;
    pub const GET_RULE: usize = 4;
    pub const CLEAR_RULE: usize = 5;
    pub const ADD_WORD_TRANSITION: usize = 7;
    pub const COMMIT: usize = 10;
    pub const SET_RULE_STATE: usize = 18;
}
pub mod isprecoresult {
    pub const GET_PHRASE: usize = 3;
    pub const GET_TEXT: usize = 5;
}

#[link(name = "ole32")]
unsafe extern "system" {
    pub fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> Hresult;
    pub fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut c_void,
        cls_context: u32,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hresult;
    pub fn CoTaskMemFree(p: *mut c_void);
    pub fn CreateStreamOnHGlobal(hglobal: *mut c_void, delete_on_release: c_int, out: *mut *mut c_void) -> Hresult;
    pub fn GetHGlobalFromStream(stream: *mut c_void, out: *mut *mut c_void) -> Hresult;
}

#[link(name = "oleaut32")]
unsafe extern "system" {}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GlobalSize(hmem: *mut c_void) -> usize;
    pub fn GlobalLock(hmem: *mut c_void) -> *mut c_void;
    pub fn GlobalUnlock(hmem: *mut c_void) -> c_int;
    pub fn LCIDToLocaleName(locale: u32, name: *mut u16, cch_name: c_int, flags: u32) -> c_int;
}

/// The function in slot `index` of a COM object's vtable, typed as `F`.
///
/// # Safety
/// `obj` is a live COM interface pointer whose vtable has a slot `index` of the C signature `F` declares (with the
/// object as its first argument); `F` is an `extern "system"` function pointer.
pub unsafe fn method<F: Copy>(obj: *mut c_void, index: usize) -> F {
    // SAFETY: as this function's contract says: the object's first word is its vtable, an array of function pointers.
    unsafe {
        let vtbl: *const *const c_void = *obj.cast::<*const *const c_void>();
        let f: *const c_void = *vtbl.add(index);
        std::mem::transmute_copy::<*const c_void, F>(&f)
    }
}

/// IUnknown::Release, for a pointer that may be null.
pub fn release(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    // SAFETY: obj is a live COM interface pointer, released once by its owner; slot 2 is Release(This) -> ULONG.
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = method(obj, RELEASE);
        f(obj);
    }
}

/// The address a table keeps for an interface pointer, and back.
pub fn addr(p: *mut c_void) -> usize {
    p.expose_provenance()
}

pub fn ptr(a: usize) -> *mut c_void {
    std::ptr::with_exposed_provenance_mut(a)
}

/// A NUL-terminated UTF-16 copy of a Rust text.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// An HRESULT as the Zig prints it with {x}: lowercase hexadecimal of its 32 bits.
pub fn hex(hr: Hresult) -> String {
    format!("{:x}", hr.cast_unsigned())
}

/// The UTF-16 text a COM call answered (CoTaskMem, NUL-terminated), as UTF-8, freed; None when it is not UTF-16.
///
/// # Safety
/// `p` is a NUL-terminated UTF-16 text a COM call allocated with CoTaskMemAlloc, owned by the caller.
pub unsafe fn take_wide(p: *mut u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: as this function's contract says: the units up to the NUL are readable.
    let units = unsafe {
        let mut n = 0usize;
        while *p.add(n) != 0 {
            n += 1;
        }
        std::slice::from_raw_parts(p, n).to_vec()
    };
    // SAFETY: p was allocated by CoTaskMemAlloc and is freed once, here.
    unsafe { CoTaskMemFree(p.cast()) };
    String::from_utf16(&units).ok()
}

/// A count as the double the Zig's @floatFromInt makes: its two 32-bit halves, exact below 2^53.
pub fn count_f64(n: u64) -> f64 {
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xffff_ffff).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// Where enumerating a token category stopped, and its HRESULT.
pub enum EnumFail {
    Category(Hresult),
    SetId(Hresult),
    EnumTokens(Hresult),
}

/// IEnumSpObjectTokens over a SAPI token category (`HKEY_LOCAL_MACHINE\...\Voices` or `...\Recognizers`); the caller
/// releases it.
pub fn enum_tokens(category: &str) -> Result<*mut c_void, EnumFail> {
    let mut cat: *mut c_void = std::ptr::null_mut();
    // SAFETY: the ids are SAPI's; cat receives an ISpObjectTokenCategory.
    let hr = unsafe {
        CoCreateInstance(&CLSID_SP_OBJECT_TOKEN_CATEGORY, std::ptr::null_mut(), CLSCTX_ALL, &IID_ISP_OBJECT_TOKEN_CATEGORY, &mut cat)
    };
    if hr < 0 || cat.is_null() {
        return Err(EnumFail::Category(hr));
    }
    let id = wide(category);
    // SAFETY: cat is a live ISpObjectTokenCategory; SetId(This, LPCWSTR, WINBOOL).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const u16, c_int) -> Hresult = method(cat, ispcategory::SET_ID);
        f(cat, id.as_ptr(), 0)
    };
    if hr < 0 {
        release(cat);
        return Err(EnumFail::SetId(hr));
    }
    let mut e: *mut c_void = std::ptr::null_mut();
    // SAFETY: cat is a live ISpObjectTokenCategory; EnumTokens(This, LPCWSTR, LPCWSTR, IEnumSpObjectTokens**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const u16, *const u16, *mut *mut c_void) -> Hresult =
            method(cat, ispcategory::ENUM_TOKENS);
        f(cat, std::ptr::null(), std::ptr::null(), &mut e)
    };
    release(cat);
    if hr < 0 || e.is_null() {
        return Err(EnumFail::EnumTokens(hr));
    }
    Ok(e)
}

/// IEnumSpObjectTokens::GetCount
pub fn token_count(e: *mut c_void) -> Option<u32> {
    let mut n: u32 = 0;
    // SAFETY: e is a live IEnumSpObjectTokens; GetCount(This, ULONG*).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut u32) -> Hresult = method(e, ienumtokens::GET_COUNT);
        f(e, &mut n)
    };
    if hr < 0 { None } else { Some(n) }
}

/// IEnumSpObjectTokens::Item: the token at `index` (the caller releases it), or None.
pub fn token_item(e: *mut c_void, index: u32) -> Option<*mut c_void> {
    let mut t: *mut c_void = std::ptr::null_mut();
    // SAFETY: e is a live IEnumSpObjectTokens; Item(This, ULONG, ISpObjectToken**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hresult = method(e, ienumtokens::ITEM);
        f(e, index, &mut t)
    };
    if hr < 0 || t.is_null() { None } else { Some(t) }
}

/// ISpDataKey::GetStringValue (an ISpObjectToken is one): the value named `name` (None: the default value), or None
/// when there is none or it is not UTF-16. The outer None is "no value", the inner one "not UTF-16".
pub fn string_value(key: *mut c_void, name: Option<&str>) -> Option<Option<String>> {
    let w = name.map(wide);
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: key is a live ISpDataKey; GetStringValue(This, LPCWSTR, LPWSTR*); the name is NUL-terminated or null.
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut u16) -> Hresult =
            method(key, ispdatakey::GET_STRING_VALUE);
        f(key, w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()), &mut out)
    };
    if hr < 0 || out.is_null() {
        return None;
    }
    // SAFETY: out is the CoTaskMem text GetStringValue answered, owned here.
    Some(unsafe { take_wide(out) })
}

/// ISpDataKey::OpenKey: the sub-key named `name` (the caller releases it), or None.
pub fn open_key(key: *mut c_void, name: &str) -> Option<*mut c_void> {
    let w = wide(name);
    let mut sub: *mut c_void = std::ptr::null_mut();
    // SAFETY: key is a live ISpDataKey; OpenKey(This, LPCWSTR, ISpDataKey**).
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> Hresult =
            method(key, ispdatakey::OPEN_KEY);
        f(key, w.as_ptr(), &mut sub)
    };
    if hr < 0 || sub.is_null() { None } else { Some(sub) }
}

/// The hexadecimal LCID text of a token's `Attributes\Language`, as the Zig reads it: up to the first ';' or NUL, at
/// most 16 units, each kept to 7 bits.
pub fn lcid_text(raw: &str) -> String {
    raw.encode_utf16()
        .take_while(|&c| c != u16::from(b';') && c != 0)
        .take(16)
        .map(|c| char::from(u8::try_from(c & 0x7F).unwrap_or(0)))
        .collect()
}

/// std.fmt.parseInt(u32, text, 16): an optional '+', hexadecimal digits, '_' between digits.
pub fn parse_hex_u32(text: &str) -> Option<u32> {
    let t = text.strip_prefix('+').unwrap_or(text);
    if t.is_empty() || t.starts_with('_') || t.ends_with('_') {
        return None;
    }
    let digits: String = t.chars().filter(|&c| c != '_').collect();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(&digits, 16).ok()
}

/// LCIDToLocaleName: the BCP-47 tag of an LCID, or None when the OS has none.
pub fn locale_name(lcid: u32) -> Option<Option<String>> {
    let mut buf = [0u16; LOCALE_NAME_MAX_LENGTH];
    let cap = c_int::try_from(buf.len()).unwrap_or(0);
    // SAFETY: buf holds cap units, as the call is told.
    let got = unsafe { LCIDToLocaleName(lcid, buf.as_mut_ptr(), cap, 0) };
    if got <= 1 {
        return None;
    }
    let n = usize::try_from(got - 1).unwrap_or(0).min(buf.len());
    Some(String::from_utf16(&buf[..n]).ok())
}
