//! The cameras of Linux, through V4L2: /dev/video0 to 63, read by mmap'd buffers.
//!
//! The structures are linux/videodev2.h's on a 64-bit system, declared with the fields this file uses; every size, offset
//! and number was read from the header by check/headers_linux.c, and the sizes and offsets are
//! asserted below, when the file is compiled. The numbers are those of x86_64 and aarch64.

use crate::camera::{EXPOSURE, Entry, GAIN, JPEG, RGB, Setting, Shot, Sink, WHITE, epoch_ms};
use crate::pixels::yuyv_to_rgb;
use std::ffi::{CString, c_char, c_int, c_ulong, c_void};
use std::mem::{offset_of, size_of};

pub const TIER: i64 = 1;

const VIDIOC_QUERYCAP: c_ulong = 0x8068_5600;
const VIDIOC_S_FMT: c_ulong = 0xc0d0_5605;
const VIDIOC_REQBUFS: c_ulong = 0xc014_5608;
const VIDIOC_QUERYBUF: c_ulong = 0xc058_5609;
const VIDIOC_QBUF: c_ulong = 0xc058_560f;
const VIDIOC_DQBUF: c_ulong = 0xc058_5611;
const VIDIOC_STREAMON: c_ulong = 0x4004_5612;
const VIDIOC_STREAMOFF: c_ulong = 0x4004_5613;
const VIDIOC_S_PARM: c_ulong = 0xc0cc_5616;
const VIDIOC_G_CTRL: c_ulong = 0xc008_561b;
const VIDIOC_S_CTRL: c_ulong = 0xc008_561c;
const VIDIOC_QUERYCTRL: c_ulong = 0xc044_5624;

const CAP_DEVICE_CAPS: u32 = 0x8000_0000;
const CAP_VIDEO_CAPTURE: u32 = 0x1;
const CAP_STREAMING: u32 = 0x0400_0000;
const PIX_FMT_YUYV: u32 = 0x5659_5559;
const PIX_FMT_MJPEG: u32 = 0x4750_4a4d;
const VIDEO_CAPTURE: u32 = 1;
const MEMORY_MMAP: u32 = 1;
const BUF_FLAG_ERROR: u32 = 0x40;
const BUF_FLAG_TIMESTAMP_MASK: u32 = 0xe000;
const BUF_FLAG_TIMESTAMP_MONOTONIC: u32 = 0x2000;
const CTRL_FLAG_DISABLED: u32 = 0x1;
const CTRL_FLAG_READ_ONLY: u32 = 0x4;

const O_RDWR: c_int = 2;
const O_NONBLOCK: c_int = 0x800;
const PROT_READ_WRITE: c_int = 3;
const MAP_SHARED: c_int = 1;
const POLLIN: i16 = 1;
const EINTR: i32 = 4;
const EAGAIN: i32 = 11;
const EACCES: i32 = 13;
const EBUSY: i32 = 16;
const CLOCK_MONOTONIC: c_int = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus_info: [u8; 32],
    version: u32,
    capabilities: u32,
    device_caps: u32,
    reserved: [u32; 3],
}

/// v4l2_format, its union as the pix member
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Format {
    kind: u32,
    pad: u32,
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    rest: [u32; 45],
}

/// v4l2_streamparm, its union as the capture member
#[repr(C)]
#[derive(Clone, Copy)]
struct StreamParm {
    kind: u32,
    capability: u32,
    capturemode: u32,
    numerator: u32,
    denominator: u32,
    rest: [u32; 46],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RequestBuffers {
    count: u32,
    kind: u32,
    memory: u32,
    rest: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Buffer {
    index: u32,
    kind: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    pad: u32,
    tv_sec: i64,
    tv_usec: i64,
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    offset: u32,
    offset_rest: u32,
    length: u32,
    rest: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct QueryCtrl {
    id: u32,
    kind: u32,
    name: [u8; 32],
    minimum: i32,
    maximum: i32,
    step: i32,
    default_value: i32,
    flags: u32,
    reserved: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Control {
    id: u32,
    value: i32,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct TimeSpec {
    sec: i64,
    nsec: i64,
}

const _: () = {
    assert!(size_of::<Capability>() == 104 && offset_of!(Capability, card) == 16);
    assert!(offset_of!(Capability, capabilities) == 84 && offset_of!(Capability, device_caps) == 88);
    assert!(size_of::<Format>() == 208 && offset_of!(Format, width) == 8 && offset_of!(Format, pixelformat) == 16);
    assert!(offset_of!(Format, field) == 20 && offset_of!(Format, bytesperline) == 24);
    assert!(size_of::<StreamParm>() == 204 && offset_of!(StreamParm, numerator) == 12);
    assert!(size_of::<RequestBuffers>() == 20 && offset_of!(RequestBuffers, memory) == 8);
    assert!(size_of::<Buffer>() == 88 && offset_of!(Buffer, bytesused) == 8 && offset_of!(Buffer, flags) == 12);
    assert!(offset_of!(Buffer, tv_sec) == 24 && offset_of!(Buffer, memory) == 60);
    assert!(offset_of!(Buffer, offset) == 64 && offset_of!(Buffer, length) == 72);
    assert!(size_of::<QueryCtrl>() == 68 && offset_of!(QueryCtrl, minimum) == 40);
    assert!(offset_of!(QueryCtrl, maximum) == 44 && offset_of!(QueryCtrl, flags) == 56);
    assert!(size_of::<Control>() == 8 && offset_of!(Control, value) == 4);
};

/// The structures above: plain numbers, for which all zeros is a value, each the one its ioctl reads and writes.
///
/// # Safety
/// The type is `repr(C)`, made of integers alone, and `size_of` equals the size its requests carry.
unsafe trait Plain: Copy {}
// SAFETY: integers alone, their sizes asserted above.
unsafe impl Plain for Capability {}
// SAFETY: as above.
unsafe impl Plain for Format {}
// SAFETY: as above.
unsafe impl Plain for StreamParm {}
// SAFETY: as above.
unsafe impl Plain for RequestBuffers {}
// SAFETY: as above.
unsafe impl Plain for Buffer {}
// SAFETY: as above.
unsafe impl Plain for QueryCtrl {}
// SAFETY: as above.
unsafe impl Plain for Control {}
// SAFETY: the int VIDIOC_STREAMON and STREAMOFF read, 4 bytes.
unsafe impl Plain for u32 {}

fn zero<T: Plain>() -> T {
    // SAFETY: Plain says all zeros is a value of T.
    unsafe { std::mem::zeroed() }
}

unsafe extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn mmap(at: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn munmap(at: *mut c_void, len: usize) -> c_int;
    fn poll(fds: *mut PollFd, n: c_ulong, timeout_ms: c_int) -> c_int;
    fn clock_gettime(clock: c_int, t: *mut TimeSpec) -> c_int;
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// An open device file, closed when dropped.
struct Fd(c_int);

impl Fd {
    fn open(path: &[u8]) -> Option<Fd> {
        let path = CString::new(path).ok()?;
        // SAFETY: path is NUL-terminated; O_CREAT is not among the flags, so no mode is read.
        let fd = unsafe { open(path.as_ptr(), O_RDWR | O_NONBLOCK) };
        if fd < 0 { None } else { Some(Fd(fd)) }
    }
    /// One request, tried again when a signal cut it short.
    fn io<T: Plain>(&self, request: c_ulong, arg: &mut T) -> bool {
        // the size a request carries, bits 16 to 29, is the size of what the kernel reads and writes
        if (request >> 16) & 0x3fff != size_of::<T>() as c_ulong {
            return false;
        }
        loop {
            // SAFETY: arg is a writable T of the size this request says, checked above.
            if unsafe { ioctl(self.0, request, std::ptr::from_mut(arg)) } >= 0 {
                return true;
            }
            if errno() != EINTR {
                return false;
            }
        }
    }
    fn control(&self, id: u32) -> Option<QueryCtrl> {
        let mut q = QueryCtrl { id, ..zero() };
        if self.io(VIDIOC_QUERYCTRL, &mut q) && q.flags & CTRL_FLAG_DISABLED == 0 { Some(q) } else { None }
    }
    fn value(&self, id: u32) -> Option<i32> {
        let mut v = Control { id, value: 0 };
        if self.io(VIDIOC_G_CTRL, &mut v) { Some(v.value) } else { None }
    }
    fn put(&self, id: u32, value: i32) -> bool {
        self.io(VIDIOC_S_CTRL, &mut Control { id, value })
    }
}

impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: this value owns the descriptor, closed once, here.
        unsafe { close(self.0) };
    }
}

pub fn list() -> Result<Vec<Entry>, String> {
    let mut all = Vec::new();
    for i in 0..64 {
        let path = format!("/dev/video{i}").into_bytes();
        let Some(fd) = Fd::open(&path) else { continue };
        let mut c: Capability = zero();
        if !fd.io(VIDIOC_QUERYCAP, &mut c) {
            continue;
        }
        let caps = if c.capabilities & CAP_DEVICE_CAPS != 0 { c.device_caps } else { c.capabilities };
        if caps & CAP_VIDEO_CAPTURE != 0 && caps & CAP_STREAMING != 0 {
            all.push(Entry { name: c.card.iter().copied().take_while(|&b| b != 0).collect(), id: path });
        }
    }
    Ok(all)
}

/// One of the driver's buffers, seen from this process until dropped.
struct Map {
    p: *mut c_void,
    len: usize,
}

// SAFETY: a mapping belongs to the process, not to a thread; this one is unmapped once, in Drop.
unsafe impl Send for Map {}
// SAFETY: its bytes are only read, and only while the driver has handed the buffer over (between DQBUF and QBUF).
unsafe impl Sync for Map {}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: p and len are what mmap was given and answered.
        unsafe { munmap(self.p, self.len) };
    }
}

pub struct Device {
    // dropped in this order after Drop has stopped the stream: the maps, then the file
    maps: Vec<Map>,
    fd: Fd,
    live: bool,
    jpeg: bool,
    stride: usize,
    w: u32,
    h: u32,
    fps: f64,
}

impl Drop for Device {
    fn drop(&mut self) {
        if self.live {
            let mut kind = VIDEO_CAPTURE;
            self.fd.io(VIDIOC_STREAMOFF, &mut kind);
        }
    }
}

fn refused(what: &str) -> String {
    match errno() {
        EACCES => String::from("this user may not use the camera (the video group)"),
        EBUSY => String::from("another program is using this camera"),
        e => format!("could not {what} the camera (errno {e})"),
    }
}

fn buffer(index: u32) -> Buffer {
    Buffer { index, kind: VIDEO_CAPTURE, memory: MEMORY_MMAP, ..zero() }
}

/// The controls of a setting: its value, its automatic switch, and what turns the switch on and off.
struct Ids {
    value: u32,
    auto: u32,
    on: i32,
    off: i32,
}

fn ids(which: i64) -> Ids {
    match which {
        // V4L2_CID_EXPOSURE_ABSOLUTE and _AUTO: aperture priority, and manual
        EXPOSURE => Ids { value: 0x009a_0902, auto: 0x009a_0901, on: 3, off: 1 },
        GAIN => Ids { value: 0x0098_0913, auto: 0x0098_0912, on: 1, off: 0 },
        WHITE => Ids { value: 0x0098_091a, auto: 0x0098_090c, on: 1, off: 0 },
        _ => Ids { value: 0x009a_090a, auto: 0x009a_090c, on: 1, off: 0 },
    }
}

impl Device {
    pub fn open(path: &[u8], w: u32, h: u32, fps: f64) -> Result<Device, String> {
        let fd = Fd::open(path).ok_or_else(|| refused("open"))?;
        let agreed = [PIX_FMT_YUYV, PIX_FMT_MJPEG].into_iter().find_map(|wanted| {
            let mut f = Format { kind: VIDEO_CAPTURE, width: w, height: h, pixelformat: wanted, ..zero() };
            let took = fd.io(VIDIOC_S_FMT, &mut f) && f.pixelformat == wanted && f.width == w && f.height == h;
            if took { Some(f) } else { None }
        });
        let Some(f) = agreed else {
            return Err(format!("this camera has no mode of {w} by {h}"));
        };
        let jpeg = f.pixelformat == PIX_FMT_MJPEG;
        let least = if jpeg { 0 } else { w as usize * 2 };
        let stride = (f.bytesperline as usize).max(least);
        let mut d = Device { maps: Vec::new(), fd, live: false, jpeg, stride, w, h, fps };
        let mut p = StreamParm {
            kind: VIDEO_CAPTURE,
            numerator: 1000,
            denominator: (fps * 1000.0).round() as u32,
            ..zero()
        };
        if d.fd.io(VIDIOC_S_PARM, &mut p) && p.numerator > 0 {
            d.fps = f64::from(p.denominator) / f64::from(p.numerator);
        }
        let mut r = RequestBuffers { count: 4, kind: VIDEO_CAPTURE, memory: MEMORY_MMAP, ..zero() };
        if !d.fd.io(VIDIOC_REQBUFS, &mut r) || r.count < 2 {
            return Err(refused("get buffers from"));
        }
        for i in 0..r.count.min(4) {
            let mut q = buffer(i);
            if !d.fd.io(VIDIOC_QUERYBUF, &mut q) {
                return Err(refused("map"));
            }
            let len = q.length as usize;
            // SAFETY: a new mapping of the length and the offset the driver stated for this buffer.
            let m = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ_WRITE, MAP_SHARED, d.fd.0, i64::from(q.offset)) };
            if m.addr() == usize::MAX {
                return Err(refused("map"));
            }
            d.maps.push(Map { p: m, len });
            if !d.fd.io(VIDIOC_QBUF, &mut q) {
                return Err(refused("queue"));
            }
        }
        let mut kind = VIDEO_CAPTURE;
        if !d.fd.io(VIDIOC_STREAMON, &mut kind) {
            return Err(refused("start"));
        }
        d.live = true;
        Ok(d)
    }

    pub fn mode(&self) -> (u32, u32, f64) {
        (self.w, self.h, self.fps)
    }

    /// Reads until the sink is stopped, or until the camera fails: then the system's code.
    pub fn read_frames(&self, sink: &Sink) -> Result<(), u32> {
        while !sink.stopped() {
            let mut p = PollFd { fd: self.fd.0, events: POLLIN, revents: 0 };
            // SAFETY: one pollfd, writable, for the length of the call.
            let k = unsafe { poll(&mut p, 1, 100) };
            if k < 0 && errno() != EINTR {
                return Err(errno().unsigned_abs());
            }
            if k <= 0 {
                continue;
            }
            let mut q = buffer(0);
            if !self.fd.io(VIDIOC_DQBUF, &mut q) {
                match errno() {
                    EAGAIN => continue,
                    e => return Err(e.unsigned_abs()),
                }
            }
            self.keep(&q, sink);
            self.fd.io(VIDIOC_QBUF, &mut q);
        }
        Ok(())
    }

    /// One buffer's picture and time, into the sink; a damaged or short one is let go.
    fn keep(&self, q: &Buffer, sink: &Sink) {
        let Some(m) = self.maps.get(q.index as usize) else { return };
        if q.flags & BUF_FLAG_ERROR != 0 {
            return;
        }
        // SAFETY: the mapping holds m.len bytes, and the driver has handed this buffer over until the QBUF that follows.
        let src = unsafe { std::slice::from_raw_parts(m.p.cast::<u8>(), (q.bytesused as usize).min(m.len)) };
        let (w, h) = (self.w as usize, self.h as usize);
        if !self.jpeg && src.len() < self.stride * h {
            return;
        }
        let at_capture = q.flags & BUF_FLAG_TIMESTAMP_MASK == BUF_FLAG_TIMESTAMP_MONOTONIC;
        let age = if at_capture { monotonic_ms() - (q.tv_sec as f64 * 1000.0 + q.tv_usec as f64 / 1e3) } else { 0.0 };
        let kind = if self.jpeg { JPEG } else { RGB };
        let shot = Shot { w: self.w, h: self.h, kind, time_ms: epoch_ms() - age, at_capture };
        if self.jpeg {
            sink.put(shot, src.len(), |to, _| to.copy_from_slice(src));
        } else {
            sink.put(shot, w * h * 3, |to, _| yuyv_to_rgb(src, w, self.stride, to));
        }
    }

    pub fn setting(&self, which: i64) -> Option<Setting> {
        let k = ids(which);
        let q = self.fd.control(k.value)?;
        let v = self.fd.value(k.value)?;
        let can_auto = self.fd.control(k.auto).is_some();
        // V4L2 counts an exposure in 100 microseconds
        let unit = |x: i32| if which == EXPOSURE { f64::from(x) / 10_000.0 } else { f64::from(x) };
        Some(Setting {
            value: unit(v),
            auto: can_auto && self.fd.value(k.auto).unwrap_or(k.off) != k.off,
            min: unit(q.minimum),
            max: unit(q.maximum),
            can_auto,
            can_lock: q.flags & CTRL_FLAG_READ_ONLY == 0,
        })
    }

    pub fn set(&self, which: i64, value: f64, auto: bool) -> bool {
        let k = ids(which);
        if auto {
            return self.fd.put(k.auto, k.on);
        }
        if self.fd.control(k.auto).is_some() && !self.fd.put(k.auto, k.off) {
            return false;
        }
        let v = if which == EXPOSURE { value * 10_000.0 } else { value };
        self.fd.put(k.value, v.round() as i32)
    }
}

fn monotonic_ms() -> f64 {
    let mut t = TimeSpec { sec: 0, nsec: 0 };
    // SAFETY: t is a writable timespec.
    unsafe { clock_gettime(CLOCK_MONOTONIC, &mut t) };
    t.sec as f64 * 1000.0 + t.nsec as f64 / 1e6
}
