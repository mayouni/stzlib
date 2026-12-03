//! TR6 perception, ported from `engine/src/testoor_perception.zig` at stzlib 9f08c4dec: the mark a tour prints for a
//! claim only a person's sense can settle, `[testoor perceive ID]`. A claim so marked is never judged by the run.
//!
//! The registry of what a person perceived (its reading, writing, recording and court) is the testoor command line's:
//! the verdict name takes no registry in its request, so a marked claim judged through it is unperceived, a state and
//! not a failure. Only the two functions the verdict reads are ported.

const OPEN: &[u8] = b"[testoor perceive ";

fn index_of(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// `[testoor perceive ID]` in a printed line: the ID, or None
pub fn mark_of(line: &[u8]) -> Option<&[u8]> {
    let at = index_of(line, OPEN)?;
    let rest = &line[at + OPEN.len()..];
    let close = rest.iter().position(|&c| c == b']')?;
    let id = crate::text::trim_sp(&rest[..close]);
    if id.is_empty() { None } else { Some(id) }
}

/// the line with its mark taken out, for the claim's text
pub fn without_mark(line: &[u8]) -> Vec<u8> {
    let Some(at) = index_of(line, OPEN) else { return line.to_vec() };
    let Some(close) = line[at..].iter().position(|&c| c == b']') else { return line.to_vec() };
    let mut out = line[..at].to_vec();
    out.extend_from_slice(&line[at + close + 1..]);
    out
}
