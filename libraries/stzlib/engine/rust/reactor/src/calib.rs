//! The calibration store, as engine/src/calib.zig at stzlib 9f08c4dec resolves a gate: the value a file gives, else
//! the compiled default. The file is `stz_calibration.txt` in the working directory, read once by the first gate
//! asked: one `key = value` a line, `#` comments, a line that does not parse skipped, the last line of a key winning.
//! (Overrides exist for the engine's own tests; nothing reaches them through the seam.)
//!
//! Differences from the Zig column: the file is read whole and every key kept -- calib.zig reads its first 16 KiB and
//! keeps 64 keys -- and a key is compared as text where calib.zig compares a 64-bit hash of it; a value is read with
//! Rust's f64 parser, so one written with `_` or in hexadecimal, which std.fmt.parseFloat takes, is skipped.

use std::collections::HashMap;
use std::sync::OnceLock;

pub const CALIB_FILE: &str = "stz_calibration.txt";

static FILE: OnceLock<HashMap<String, f64>> = OnceLock::new();

fn trim_ws(s: &str, set: &[char]) -> String {
    s.trim_matches(|c| set.contains(&c)).to_string()
}

/// calib.zig's loadFromText.
pub fn parse(text: &str) -> HashMap<String, f64> {
    let mut m = HashMap::new();
    for raw in text.split('\n') {
        let line = trim_ws(raw, &[' ', '\t', '\r']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let key = trim_ws(k, &[' ', '\t']);
        let Ok(val) = trim_ws(v, &[' ', '\t']).parse::<f64>() else { continue };
        if key.is_empty() {
            continue;
        }
        m.insert(key, val);
    }
    m
}

/// The gate `key`: the file's value, else `def`.
pub fn value(key: &str, def: f64) -> f64 {
    let file = FILE.get_or_init(|| match std::fs::read(CALIB_FILE) {
        Ok(bytes) => parse(&String::from_utf8_lossy(&bytes)),
        Err(_) => HashMap::new(),
    });
    file.get(key).copied().unwrap_or(def)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn reads_lines_as_calib_zig() {
        let m = parse("# c\n net.a = 5 \r\nnet.b=x\n=3\nnet.a = 7\nnoequals\n");
        assert_eq!(m.get("net.a").copied(), Some(7.0));
        assert_eq!(m.get("net.b"), None);
        assert_eq!(m.len(), 1);
    }
}
