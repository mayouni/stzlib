//! A system whose cameras this library does not read: the test camera alone.

use crate::camera::{Entry, Setting, Sink};

pub const TIER: i64 = 0;

pub fn list() -> Result<Vec<Entry>, String> {
    Ok(Vec::new())
}

/// No camera of the system is ever listed, so none is ever opened.
pub enum Device {}

impl Device {
    pub fn open(_id: &[u8], _w: u32, _h: u32, _fps: f64) -> Result<Device, String> {
        Err(String::from("this system has no camera interface"))
    }
    pub fn mode(&self) -> (u32, u32, f64) {
        match *self {}
    }
    pub fn read_frames(&self, _sink: &Sink) -> Result<(), u32> {
        match *self {}
    }
    pub fn setting(&self, _which: i64) -> Option<Setting> {
        match *self {}
    }
    pub fn set(&self, _which: i64, _value: f64, _auto: bool) -> bool {
        match *self {}
    }
}
