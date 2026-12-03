//! stk_string -- the string group built a second time (the core twin, stk_string.dll), as build.zig builds
//! stk_string beside stz_string from the same Zig bridge: the same module files (taken from the string crate by
//! path), the same vendored C, and the same 536 entries generated from the string crate's seam.decl. Only the C exports
//! of the two Zig entries differ, and no library calls them, so none is carried.

#[path = "../../string/src/ascii.rs"]
pub mod ascii;
#[path = "../../string/src/char.rs"]
pub mod char;
#[path = "../../string/src/core.rs"]
pub mod core;
#[path = "../../string/src/native.rs"]
pub mod native;
#[path = "../../string/src/unicode.rs"]
pub mod unicode;
#[path = "../../string/src/word_break.rs"]
pub mod word_break;

#[path = "../../string/src/count.rs"]
pub mod count;
#[path = "../../string/src/find.rs"]
pub mod find;

#[path = "../../string/src/replace.rs"]
pub mod replace;
#[path = "../../string/src/trim.rs"]
pub mod trim;

#[path = "../../string/src/extract.rs"]
pub mod extract;
#[path = "../../string/src/split.rs"]
pub mod split;

#[path = "../../string/src/compare.rs"]
pub mod compare;
#[path = "../../string/src/inspect.rs"]
pub mod inspect;
#[path = "../../string/src/transform.rs"]
pub mod transform;

#[path = "../../string/src/encode.rs"]
pub mod encode;
#[path = "../../string/src/format.rs"]
pub mod format;
#[path = "../../string/src/locale.rs"]
pub mod locale;

#[path = "../../string/src/regex.rs"]
pub mod regex;

#[path = "../../string/src/fuzzy.rs"]
pub mod fuzzy;
#[path = "../../string/src/lemma.rs"]
pub mod lemma;
#[path = "../../string/src/ner.rs"]
pub mod ner;
#[path = "../../string/src/phonetics.rs"]
pub mod phonetics;
#[path = "../../string/src/pos.rs"]
pub mod pos;
#[path = "../../string/src/sentiment.rs"]
pub mod sentiment;
#[path = "../../string/src/stem.rs"]
pub mod stem;
#[path = "../../string/src/textrank.rs"]
pub mod textrank;
#[path = "../../string/src/textstats.rs"]
pub mod textstats;
#[path = "../../string/src/textutil.rs"]
pub mod textutil;
#[path = "../../string/src/wordnet.rs"]
pub mod wordnet;

/// The natives and the table `NATIVES`, generated from the string crate's seam.decl.
pub mod bridge {
    include!(concat!(env!("OUT_DIR"), "/bridge.rs"));
}

use std::ffi::c_int;

/// What Haro calls when it loads the library: every name registered, in the Zig Reg table's order, with
/// `stzenginestringremove` twice in a row as the Zig table has it (see stz_string's lib.rs).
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
