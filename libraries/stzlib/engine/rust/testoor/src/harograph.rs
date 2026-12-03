//! The Haro face's reading rules, ported from `engine/src/testoor_harograph.zig` at stzlib 9f08c4dec: the parts unit T3
//! (impact) calls. `holdsCode` and its carried `Scan` say which lines of a file hold code -- a string over as many lines
//! as it runs is code, a /* comment, a blank and a comment line are not -- and `normPath` writes a path with forward
//! slashes and its `.` and `..` resolved. Reading `haro graph`'s lines into a graph record (fromLines) is not called by
//! any of the 14 names, and is not ported.

/// what the reading of a file carries from one line to the next: a /* comment, or a string not yet closed. A literal of
/// any of the three forms runs over lines to its own delimiter, with no escape.
#[derive(Default, Clone, Copy)]
pub struct Scan {
    pub block: bool,
    pub q: u8,
}

/// does this line hold code -- anything outside a comment, a string's text included? A line inside a string is code
/// (it is the string's text); one inside a /* comment, a blank line and a comment line are not.
pub fn holds_code(line: &[u8], st: &mut Scan) -> bool {
    let mut code = st.q != 0;
    let mut i = 0;
    while i < line.len() {
        let ch = line[i];
        if st.block {
            if ch == b'*' && i + 1 < line.len() && line[i + 1] == b'/' {
                st.block = false;
                i += 1;
            }
            i += 1;
            continue;
        }
        if st.q != 0 {
            code = true;
            if ch == st.q {
                st.q = 0;
            }
            i += 1;
            continue;
        }
        match ch {
            b'"' | b'\'' | b'`' => {
                st.q = ch;
                code = true;
            }
            b'#' => return code,
            b'/' => {
                if i + 1 < line.len() && line[i + 1] == b'/' {
                    return code;
                }
                if i + 1 < line.len() && line[i + 1] == b'*' {
                    st.block = true;
                    i += 1;
                } else {
                    code = true;
                }
            }
            b' ' | b'\t' | b'\r' => {}
            _ => code = true,
        }
        i += 1;
    }
    code
}

/// a path with forward slashes, `.` dropped and `..` taken back where it can be
pub fn norm_path(p: &[u8]) -> Vec<u8> {
    let mut parts: Vec<&[u8]> = Vec::new();
    for seg in p.split(|&c| c == b'/' || c == b'\\') {
        if seg.is_empty() || seg == b"." {
            continue;
        }
        if seg == b".." && parts.last().is_some_and(|l| *l != b"..") {
            parts.pop();
            continue;
        }
        parts.push(seg);
    }
    parts.join(&b'/')
}
