//! Engine introspection: the engine's version, the system and processor the library was built for, and a registry of
//! named feature flags a program sets and reads.
//!
//! Ported from `engine/src/embed.zig` at stzlib 9f08c4dec, function for function. The Zig file-level `var features`
//! (64 slots, each a name of at most 32 bytes) is one static `Mutex` here, the same table for the whole process,
//! taken back when poisoned. A slot keeps the Zig layout: an inactive slot is reused from the first, so a program
//! reads the same index for a name as it does from the Zig library.
//!
//! `build_os` and `build_arch` answer Rust's names for the target (`std::env::consts`). They are Zig's tag names on
//! the targets the engine is built for (windows, linux, macos; x86_64, aarch64, x86, arm); on Android Rust says
//! `android` where Zig says `linux`, and a few processors are named apart (Zig's `powerpc64le`, Rust's `powerpc64`).

use std::sync::{Mutex, MutexGuard};

const ENGINE_VERSION_MAJOR: u8 = 0;
const ENGINE_VERSION_MINOR: u8 = 8;
const ENGINE_VERSION_PATCH: u8 = 0;

const MAX_FEATURES: usize = 64;
const MAX_FEAT_NAME: usize = 32;

#[derive(Clone, Copy)]
struct Feature {
    name: [u8; MAX_FEAT_NAME],
    name_len: usize,
    enabled: bool,
    active: bool,
}

const NO_FEATURE: Feature = Feature { name: [0; MAX_FEAT_NAME], name_len: 0, enabled: false, active: false };

static FEATURES: Mutex<[Feature; MAX_FEATURES]> = Mutex::new([NO_FEATURE; MAX_FEATURES]);

fn features() -> MutexGuard<'static, [Feature; MAX_FEATURES]> {
    // the slots are plain values, whole after any panic, so a poisoned lock is taken back
    FEATURES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Feature {
    fn is(&self, name: &[u8]) -> bool {
        self.active && self.name_len == name.len() && self.name[..self.name_len] == *name
    }
}

pub fn version_major() -> u32 {
    u32::from(ENGINE_VERSION_MAJOR)
}

pub fn version_minor() -> u32 {
    u32::from(ENGINE_VERSION_MINOR)
}

pub fn version_patch() -> u32 {
    u32::from(ENGINE_VERSION_PATCH)
}

pub fn version_string() -> String {
    format!("{ENGINE_VERSION_MAJOR}.{ENGINE_VERSION_MINOR}.{ENGINE_VERSION_PATCH}")
}

pub fn build_os() -> String {
    String::from(std::env::consts::OS)
}

pub fn build_arch() -> String {
    String::from(std::env::consts::ARCH)
}

/// Registers `name` (enabled when `enabled` is not 0), or changes a registered name's state, and answers its slot;
/// -1 for a name longer than 32 bytes, -2 when the 64 slots are taken.
pub fn register_feature(name: &[u8], enabled: i32) -> i32 {
    if name.len() > MAX_FEAT_NAME {
        return -1;
    }
    let mut table = features();
    for (slot, i) in table.iter_mut().zip(0_i32..) {
        if slot.is(name) {
            slot.enabled = enabled != 0;
            return i;
        }
    }
    for (slot, i) in table.iter_mut().zip(0_i32..) {
        if !slot.active {
            slot.name[..name.len()].copy_from_slice(name);
            slot.name_len = name.len();
            slot.enabled = enabled != 0;
            slot.active = true;
            return i;
        }
    }
    -2
}

/// 1 when `name` is registered and enabled, 0 when registered and disabled, -1 when it is not registered.
pub fn has_feature(name: &[u8]) -> i32 {
    match features().iter().find(|slot| slot.is(name)) {
        Some(slot) if slot.enabled => 1,
        Some(_) => 0,
        None => -1,
    }
}

pub fn feature_count() -> u32 {
    let mut count: u32 = 0;
    for slot in features().iter() {
        if slot.active {
            count += 1;
        }
    }
    count
}

pub fn clear_features() {
    for slot in features().iter_mut() {
        slot.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // one test, since the table is the process's: the Zig file's test blocks, in order
    #[test]
    fn the_zig_test_blocks() {
        assert_eq!(version_string(), "0.8.0");
        assert_eq!((version_major(), version_minor(), version_patch()), (0, 8, 0));
        clear_features();
        assert_eq!(register_feature(b"unicode", 1), 0);
        assert_eq!(register_feature(b"pcre2", 1), 1);
        assert_eq!(has_feature(b"unicode"), 1);
        assert_eq!(feature_count(), 2);
        assert_eq!(register_feature(b"unicode", 0), 0);
        assert_eq!(has_feature(b"unicode"), 0);
        clear_features();
        assert_eq!(has_feature(b"nope"), -1);
        assert_eq!(register_feature(&[b'x'; 42], 1), -1);
        for i in 0..64 {
            assert_eq!(register_feature(format!("f{i}").as_bytes(), 1), i);
        }
        assert_eq!(register_feature(b"one more", 1), -2);
        assert_eq!(register_feature(b"f9", 0), 9);
        clear_features();
        assert_eq!(feature_count(), 0);
    }
}
