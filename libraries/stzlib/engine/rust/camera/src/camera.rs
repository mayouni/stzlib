//! Frames from a camera, through the operating system's own interface (camera.zig's twin): Media Foundation on Windows
//! (win.rs), V4L2 on Linux (lin.rs), and on every system the TEST CAMERA, number 0, which draws its frames.
//!
//! NOTHING HERE OPENS A CAMERA BY ITSELF. `refresh` reads the list the system keeps; only `open` turns one on.
//!
//! ONE THREAD FOR EACH OPEN CAMERA reads without stopping and keeps the newest frame alone; `grab` waits for a frame that
//! was not given before, and the ones nobody took are counted.
//!
//! THE THREAD GIVES THE CAMERA BACK ITSELF. A device is shared by its slot and its thread; `close` lets the slot's share
//! go first, so the last one is the thread's, and the driver is told on the thread that reads it. A driver that never
//! answers holds that thread and not the program: `close` waits `PATIENCE`, then leaves the slot lost for good.

use crate::device::{self, Device};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const EXPOSURE: i64 = 1; // seconds
pub const GAIN: i64 = 2; // the driver's own number
pub const WHITE: i64 = 3; // kelvins

/// A camera the system lists. Its name and id are the system's bytes.
pub struct Entry {
    pub name: Vec<u8>,
    pub id: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
pub struct Setting {
    pub value: f64,
    pub auto: bool,
    pub min: f64,
    pub max: f64,
    pub can_auto: bool,
    pub can_lock: bool,
}

/// Windows writes an exposure as the base-2 logarithm of its seconds.
pub fn exposure_from_log(v: i32) -> f64 {
    2f64.powi(v)
}
pub fn exposure_to_log(s: f64) -> i32 {
    s.log2().round() as i32
}

/// The moment as epoch milliseconds, to the microsecond.
pub fn epoch_ms() -> f64 {
    let us = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros());
    us as f64 / 1000.0
}

/// A lock whose holder panicked still guards whole data here: every write under it is one frame or one setting.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------- the last error and the list

static LAST: Mutex<String> = Mutex::new(String::new());
static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

fn refuse(text: impl Into<String>) {
    *lock(&LAST) = text.into();
}

pub fn last_error() -> Vec<u8> {
    lock(&LAST).clone().into_bytes()
}

/// The camera tier of this system: 2 Media Foundation, 1 V4L2, 0 the test camera alone.
pub fn tier() -> i64 {
    device::TIER
}

/// Reads the system's list again; answers how many cameras it holds, the test camera not counted. Opens none.
pub fn refresh() -> i64 {
    let found = device::list().unwrap_or_else(|why| {
        refuse(why);
        Vec::new()
    });
    *lock(&ENTRIES) = found;
    count()
}

pub fn count() -> i64 {
    i64::try_from(lock(&ENTRIES).len()).unwrap_or(i64::MAX)
}

fn entry(i: i64, test: &str, pick: impl Fn(&Entry) -> &Vec<u8>) -> Vec<u8> {
    if i == 0 {
        return test.as_bytes().to_vec();
    }
    let at = usize::try_from(i).ok().and_then(|i| i.checked_sub(1));
    at.and_then(|k| lock(&ENTRIES).get(k).map(|e| pick(e).clone())).unwrap_or_default()
}

pub fn name_of(i: i64) -> Vec<u8> {
    entry(i, "test camera", |e| &e.name)
}
pub fn id_of(i: i64) -> Vec<u8> {
    entry(i, "test", |e| &e.id)
}

// ---------------------------------------------------------------- an open camera

pub const RGB: u8 = 1;
#[cfg(target_os = "linux")]
pub const JPEG: u8 = 2;

/// What a frame is, its pixels apart.
#[derive(Clone, Copy, Default)]
pub struct Shot {
    pub w: u32,
    pub h: u32,
    pub kind: u8,
    pub time_ms: f64,
    pub at_capture: bool,
}

#[derive(Default)]
struct Frame {
    shot: Shot,
    number: u64,
    data: Vec<u8>,
}

#[derive(Default)]
struct Newest {
    frame: Frame,         // what the thread wrote last
    failed: Option<u32>,  // the system's code, once the camera stopped by itself
}

#[derive(Default)]
struct Given {
    frame: Frame, // what grab handed out: the caller reads it, the thread never touches it
    seen: u64,
    missed: u64,
}

/// What a camera's thread and its callers share, and where the thread puts its frames.
#[derive(Default)]
pub struct Sink {
    stop: AtomicBool,
    newest: Mutex<Newest>,
    came: Condvar,
    ended: Mutex<bool>, // the thread has given everything back
    end_came: Condvar,
}

impl Sink {
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    /// Keeps a new frame of `size` bytes, which `fill` writes, given its number.
    pub fn put(&self, shot: Shot, size: usize, fill: impl FnOnce(&mut [u8], u64)) {
        let mut n = lock(&self.newest);
        n.frame.data.resize(size, 0);
        n.frame.shot = shot;
        n.frame.number += 1;
        let number = n.frame.number;
        fill(&mut n.frame.data, number);
        drop(n);
        self.came.notify_all();
    }
    fn fail(&self, code: u32) {
        lock(&self.newest).failed = Some(code);
        self.came.notify_all();
    }
}

enum Source {
    Demo(Arc<Demo>),
    System(Arc<Device>),
}

struct Camera {
    w: u32,
    h: u32,
    fps: f64,
    sink: Arc<Sink>,
    given: Mutex<Given>,
    source: Source,
}

enum Place {
    Free,
    Taken, // being opened or closed
    Open(Arc<Camera>),
    Lost, // its thread may still wake, so the place is not used again
}

struct Slot {
    generation: i64,
    place: Place,
}

const SLOTS: usize = 8;
static CAMS: Mutex<[Slot; SLOTS]> = Mutex::new([const { Slot { generation: 0, place: Place::Free } }; SLOTS]);

fn place_of(h: i64) -> Option<(usize, i64)> {
    let s = usize::try_from(h.rem_euclid(16)).ok()?;
    if h > 0 && s < SLOTS { Some((s, h.div_euclid(16))) } else { None }
}

fn get(h: i64) -> Option<Arc<Camera>> {
    if let Some((s, generation)) = place_of(h) {
        let cams = lock(&CAMS);
        if let Place::Open(c) = &cams[s].place
            && cams[s].generation == generation
        {
            return Some(Arc::clone(c));
        }
    }
    refuse("this camera is not open");
    None
}

/// A size or a time as the bridge reads it: a value outside 0..4e9 counts as 0.
fn small(v: i64) -> u32 {
    if (0..=4_000_000_000).contains(&v) { u32::try_from(v).unwrap_or(0) } else { 0 }
}

pub fn open(index: i64, w: i64, h: i64, fps: f64) -> i64 {
    let (w, h) = (small(w), small(h));
    if !(16..=16384).contains(&w) || !(16..=16384).contains(&h) {
        refuse(format!("a frame of {w} by {h} is out of range: 16 to 16384 each way"));
        return 0;
    }
    if !(fps > 0.0 && fps <= 1000.0) {
        refuse("frames per second must be above 0 and at most 1000");
        return 0;
    }
    let listed = count();
    if index < 0 || index > listed {
        refuse(format!("there is no camera {index}: this machine lists {listed}"));
        return 0;
    }
    let (s, generation) = {
        let mut cams = lock(&CAMS);
        let Some(s) = cams.iter().position(|c| matches!(c.place, Place::Free)) else {
            refuse(format!("{SLOTS} cameras are open already; close one first"));
            return 0;
        };
        cams[s].generation += 1;
        cams[s].place = Place::Taken;
        (s, cams[s].generation)
    };
    let made = start(index, w, h, fps);
    let mut cams = lock(&CAMS);
    match made {
        Ok(c) => {
            cams[s].place = Place::Open(Arc::new(c));
            generation * 16 + i64::try_from(s).unwrap_or(0)
        }
        Err(why) => {
            cams[s].place = Place::Free;
            drop(cams);
            refuse(why);
            0
        }
    }
}

/// The camera turned on, and its thread.
fn start(index: i64, w: u32, h: u32, fps: f64) -> Result<Camera, String> {
    let (source, (w, h, fps)) = if index == 0 {
        (Source::Demo(Arc::new(Demo::default())), (w, h, fps))
    } else {
        let d = Device::open(&id_of(index), w, h, fps)?;
        let mode = d.mode();
        (Source::System(Arc::new(d)), mode)
    };
    let sink = Arc::new(Sink::default());
    let ending = Ending(Arc::clone(&sink));
    let body: Box<dyn FnOnce() + Send> = match &source {
        Source::Demo(demo) => {
            let demo = Arc::clone(demo);
            Box::new(move || {
                let _last = &ending; // set when all below has gone
                demo.draw_frames(&ending.0, w, h, fps);
            })
        }
        Source::System(d) => {
            let d = Arc::clone(d);
            Box::new(move || {
                let ending = ending;
                if let Err(code) = d.read_frames(&ending.0) {
                    ending.0.fail(code);
                }
                while !ending.0.stopped() {
                    std::thread::sleep(Duration::from_millis(5)); // it failed: wait to be closed
                }
                drop(d); // the slot's share went before `stop`: this is what gives the camera back
            })
        }
    };
    std::thread::Builder::new().spawn(body).map_err(|_| String::from("no thread for the camera"))?;
    Ok(Camera { w, h, fps, sink, given: Mutex::default(), source })
}

/// Says that the thread has ended, however it ended.
struct Ending(Arc<Sink>);

impl Drop for Ending {
    fn drop(&mut self) {
        *lock(&self.0.ended) = true;
        self.0.end_came.notify_all();
    }
}

/// How long close waits for the thread, in milliseconds: between two frames it sees `stop` at once.
static PATIENCE: AtomicU64 = AtomicU64::new(3000);

/// 1 when the camera was given back; 0 when it did not answer, or was not open.
pub fn close(h: i64) -> i64 {
    let Some(camera) = get(h) else { return 0 };
    let Some((s, generation)) = place_of(h) else { return 0 };
    {
        let mut cams = lock(&CAMS);
        if cams[s].generation != generation || !matches!(cams[s].place, Place::Open(_)) {
            return 0; // another thread is closing it
        }
        cams[s].place = Place::Taken;
    }
    let sink = Arc::clone(&camera.sink);
    drop(camera);
    sink.stop.store(true, Ordering::Release);
    let patience = Duration::from_millis(PATIENCE.load(Ordering::Relaxed));
    let (ended, _) =
        sink.end_came.wait_timeout_while(lock(&sink.ended), patience, |e| !*e).unwrap_or_else(PoisonError::into_inner);
    let answered = *ended;
    drop(ended);
    lock(&CAMS)[s].place = if answered { Place::Free } else { Place::Lost };
    if !answered {
        refuse("the camera did not answer when it was turned off; it is released when this program ends");
    }
    i64::from(answered)
}

pub fn open_count() -> i64 {
    lock(&CAMS).iter().map(|c| i64::from(matches!(c.place, Place::Open(_)))).sum()
}

/// Waits for a frame that was not given before: 1 and it is the current one, 0 when none came in time or the camera
/// stopped (last_error says which).
pub fn grab(h: i64, timeout_ms: i64) -> i64 {
    let Some(c) = get(h) else { return 0 };
    let timeout_ms = small(timeout_ms);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    let began = Instant::now();
    let mut given = lock(&c.given);
    let mut n = lock(&c.sink.newest);
    while n.frame.number <= given.seen {
        if let Some(code) = n.failed {
            refuse(format!("the camera stopped giving frames (code 0x{code:08x}): unplugged, or taken by another program"));
            return 0;
        }
        let Some(left) = limit.checked_sub(began.elapsed()).filter(|d| !d.is_zero()) else {
            refuse(format!("no frame came in {timeout_ms} ms"));
            return 0;
        };
        n = c.sink.came.wait_timeout(n, left).unwrap_or_else(PoisonError::into_inner).0;
    }
    // before the first grab nobody was waiting, so nothing was missed
    if given.seen > 0 {
        given.missed += n.frame.number - given.seen - 1;
    }
    given.seen = n.frame.number;
    given.frame.shot = n.frame.shot;
    given.frame.number = n.frame.number;
    std::mem::swap(&mut given.frame.data, &mut n.frame.data);
    1
}

fn with_frame<T: Default>(h: i64, read: impl FnOnce(&Given) -> T) -> T {
    let Some(c) = get(h) else { return T::default() };
    let given = lock(&c.given);
    if given.seen == 0 {
        refuse("no frame was taken from this camera yet");
        return T::default();
    }
    read(&given)
}

/// [ width, height, kind (1 RGB, 2 a JPEG file), epoch microseconds, 1 when stamped at capture, number, missed ]
pub fn frame(h: i64) -> Vec<f64> {
    with_frame(h, |g| {
        let s = g.frame.shot;
        vec![
            f64::from(s.w),
            f64::from(s.h),
            f64::from(s.kind),
            (s.time_ms * 1000.0).round(),
            flag(s.at_capture),
            g.frame.number as f64,
            g.missed as f64,
        ]
    })
}

pub fn frame_bytes(h: i64) -> Vec<u8> {
    with_frame(h, |g| g.frame.data.clone())
}

/// [ width, height, frames per second ] of the mode it runs in
pub fn mode(h: i64) -> Vec<f64> {
    get(h).map_or_else(Vec::new, |c| vec![f64::from(c.w), f64::from(c.h), c.fps])
}

fn flag(b: bool) -> f64 {
    f64::from(u8::from(b))
}

fn setting_of(c: &Camera, which: i64) -> Option<Setting> {
    if !(1..=4).contains(&which) {
        refuse(format!("there is no setting {which}"));
        return None;
    }
    let s = match &c.source {
        Source::Demo(d) => d.setting(which),
        Source::System(d) => d.setting(which),
    };
    if s.is_none() {
        refuse("this camera has no such setting");
    }
    s
}

/// [ value, automatic, least, most, can be automatic, can be locked ], empty when it has none
pub fn setting(h: i64, which: i64) -> Vec<f64> {
    get(h)
        .and_then(|c| setting_of(&c, which))
        .map_or_else(Vec::new, |s| vec![s.value, flag(s.auto), s.min, s.max, flag(s.can_auto), flag(s.can_lock)])
}

/// Locks a setting at a value, or hands it back to the camera. What the camera holds then is read with `setting`.
pub fn set(h: i64, which: i64, value: f64, auto: f64) -> i64 {
    let auto = auto != 0.0;
    let Some(c) = get(h) else { return 0 };
    let Some(now) = setting_of(&c, which) else { return 0 };
    if auto && !now.can_auto {
        refuse("this camera does not adjust that setting by itself");
        return 0;
    }
    if !auto {
        if !now.can_lock {
            refuse("this camera does not let that setting be locked");
            return 0;
        }
        if !(value >= now.min && value <= now.max) {
            refuse(format!("{value} is outside what this camera takes: {} to {}", now.min, now.max));
            return 0;
        }
    }
    let ok = match &c.source {
        Source::Demo(d) => d.set(which, value, auto),
        Source::System(d) => d.set(which, value, auto),
    };
    if !ok {
        refuse("the camera refused the setting");
    }
    i64::from(ok)
}

// ---------------------------------------------------------------- the test camera
//
// Its picture: gray 128 at an exposure of 1/64 s and a gain of 0, brighter in proportion to both, in the top half; the
// bottom half carries the number of the frame, one square for each of 16 bits, white for 1, the lowest bit at the left.

struct Demo {
    settings: Mutex<[Setting; 3]>, // exposure, gain, white balance
    stuck: AtomicBool,             // its way of being a driver that never answers, for the test of close
}

impl Default for Demo {
    fn default() -> Demo {
        let s = |value, auto, min, max| Setting { value, auto, min, max, can_auto: auto, can_lock: true };
        Demo {
            settings: Mutex::new([
                s(1.0 / 64.0, true, 1.0 / 1024.0, 1.0 / 4.0),
                s(0.0, false, 0.0, 100.0),
                s(5000.0, true, 2800.0, 6500.0),
            ]),
            stuck: AtomicBool::new(false),
        }
    }
}

impl Demo {
    fn place(which: i64) -> Option<usize> {
        match which {
            EXPOSURE => Some(0),
            GAIN => Some(1),
            WHITE => Some(2),
            _ => None,
        }
    }
    fn setting(&self, which: i64) -> Option<Setting> {
        Demo::place(which).map(|k| lock(&self.settings)[k])
    }
    fn set(&self, which: i64, value: f64, auto: bool) -> bool {
        let Some(k) = Demo::place(which) else { return false };
        let s = &mut lock(&self.settings)[k];
        s.auto = auto;
        if !auto {
            s.value = if which == EXPOSURE { exposure_from_log(exposure_to_log(value)) } else { value.round() };
        }
        true
    }
    fn draw(&self, out: &mut [u8], w: usize, h: usize, number: u64) {
        let gray = {
            let s = lock(&self.settings);
            (128.0 * (s[0].value * 64.0) * (1.0 + s[1].value / 100.0)).clamp(0.0, 255.0).round() as u8
        };
        let (top, bottom) = out.split_at_mut((h / 2) * w * 3);
        top.fill(gray);
        for row in bottom.chunks_exact_mut(w * 3) {
            for (x, px) in row.chunks_exact_mut(3).enumerate() {
                px.fill(if (number >> (x * 16 / w)) & 1 == 1 { 255 } else { 0 });
            }
        }
    }
    fn draw_frames(&self, sink: &Sink, w: u32, h: u32, fps: f64) {
        let (wide, high) = (w as usize, h as usize);
        let step = Duration::from_nanos((1e9 / fps) as u64);
        let began = Instant::now();
        let mut due = Duration::ZERO;
        while !sink.stopped() {
            let now = began.elapsed();
            if now < due {
                std::thread::sleep((due - now).min(Duration::from_millis(20)));
                continue;
            }
            while self.stuck.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            due = due.saturating_add(step).max(now);
            let shot = Shot { w, h, kind: RGB, time_ms: epoch_ms(), at_capture: true };
            sink.put(shot, wide * high * 3, |px, number| self.draw(px, wide, high, number));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slots and the patience are the process's, so the tests that use them run one at a time.
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn an_exposure_keeps_its_seconds() {
        assert_eq!(exposure_from_log(-6), 1.0 / 64.0);
        assert_eq!(exposure_to_log(1.0 / 60.0), -6);
    }

    #[test]
    fn the_test_camera_its_newest_frame_and_a_closed_handle() {
        let _one = lock(&ONE);
        let h = open(0, 64, 32, 100.0);
        assert!(h > 0);
        assert_eq!(grab(h, 2000), 1);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(grab(h, 2000), 1);
        assert!(frame(h)[6] > 0.0, "some were missed");
        assert_eq!(frame_bytes(h).len(), 64 * 32 * 3);
        assert_eq!(close(h), 1);
        assert_eq!(grab(h, 10), 0);
        let h2 = open(0, 64, 32, 100.0);
        assert!(h2 != h && get(h).is_none());
        assert_eq!(close(h2), 1);
    }

    #[test]
    fn a_driver_that_never_answers_does_not_hold_the_program() {
        let _one = lock(&ONE);
        let h = open(0, 64, 32, 100.0);
        let c = get(h).unwrap();
        let Source::Demo(demo) = &c.source else { panic!("camera 0 is the test camera") };
        let demo = Arc::clone(demo);
        drop(c);
        assert_eq!(grab(h, 2000), 1);
        demo.stuck.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(30));
        PATIENCE.store(50, Ordering::Relaxed);
        assert_eq!(close(h), 0);
        PATIENCE.store(3000, Ordering::Relaxed);
        assert_eq!(open_count(), 0);
        let h2 = open(0, 64, 32, 100.0);
        assert!(h2 > 0 && h2 % 16 != h % 16, "the lost place is not used again");
        demo.stuck.store(false, Ordering::Release);
        assert_eq!(close(h2), 1);
    }

    #[test]
    fn a_camera_that_stops_says_so_and_can_be_closed() {
        let _one = lock(&ONE);
        let h = open(0, 64, 32, 1.0);
        assert_eq!(grab(h, 2000), 1);
        get(h).unwrap().sink.fail(0xC00D_3EA2);
        assert_eq!(grab(h, 2000), 0);
        assert_eq!(
            last_error(),
            b"the camera stopped giving frames (code 0xc00d3ea2): unplugged, or taken by another program"
        );
        assert_eq!(close(h), 1);
    }
}
