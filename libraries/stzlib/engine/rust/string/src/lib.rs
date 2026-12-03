//! stz_string -- the Rust twin of the engine's string group (`engine/src/string.zig`, `engine/src/string/*.zig`,
//! `char.zig`, `unicode.zig`, `ascii.zig`, `ring_bridge_string.zig`), behind the seam Haro loads the Zig library
//! through. stk_string is the same group built a second time from these files.
//!
//! Ported in eight parts (STRING-SPLIT-01): A the core, char, unicode, ascii, word_break and the list natives; B find
//! and count; C replace and trim; D split and extract; E inspect, compare and transform; F format, encode and locale;
//! G regex; H the text analytics (textstats, fuzzy, phonetics, stem, lemma, sentiment, pos, ner, textutil, textrank,
//! wordnet). Each part owns its module files and nothing else: seam.decl, this file and native.rs are part A's.
//!
//! The 536 entries of the Zig Reg table are generated from `seam.decl` by stz_bridgegen, the 19 that answer a list
//! written by hand in `native.rs`. utf8proc and pcre2 are built by build.rs (and Snowball, once its vendor folder is
//! checked out).

pub mod ascii;
pub mod char;
pub mod core;
pub mod native;
pub mod unicode;
pub mod word_break;

pub mod count;
pub mod find;

pub mod replace;
pub mod trim;

pub mod extract;
pub mod split;

pub mod compare;
pub mod inspect;
pub mod transform;

pub mod encode;
pub mod format;
pub mod locale;

pub mod regex;

pub mod fuzzy;
pub mod lemma;
pub mod ner;
pub mod phonetics;
pub mod pos;
pub mod sentiment;
pub mod stem;
pub mod textrank;
pub mod textstats;
pub mod textutil;
pub mod wordnet;

/// The natives and the table `NATIVES`, generated from seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: every name registered, in the Zig Reg table's order.
///
/// The Zig table names `stzenginestringremove` twice in a row (ring_bridge_string.zig, lines 3918 and 3919); seam.decl
/// declares it once, since stz_bridgegen refuses a name declared twice, and it is registered twice here, at the same
/// place, so the two libraries register the same 536 entries in the same order.
///
/// # Safety
/// `host` is the table Haro hands every engine library, valid for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rpp_init(host: *const stz_seam::HostApi) -> c_int {
    let all = &bridge::NATIVES[..];
    match all.iter().position(|n| n.name.to_bytes() == b"stzenginestringremove") {
        Some(k) => {
            // SAFETY: host is Haro's table, as this function's contract says.
            let rc = unsafe { stz_seam::init(host, &all[..=k]) };
            if rc != 0 {
                return rc;
            }
            // SAFETY: as above; the slice starts with the name just registered, which registers it a second time.
            unsafe { stz_seam::init(host, &all[k..]) }
        }
        // SAFETY: as above.
        None => unsafe { stz_seam::init(host, all) },
    }
}

/// The ABI version this library speaks; Haro refuses a library that names a later one than its own.
#[unsafe(no_mangle)]
pub extern "C" fn rpp_abi_version() -> u32 {
    stz_seam::ABI_VERSION
}
