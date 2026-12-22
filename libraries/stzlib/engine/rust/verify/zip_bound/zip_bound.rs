// zip_bound.rs -- a proof, by Verus, that an archive entry never reaches past the data it is cut from.
//
// The archive writer (compress/src/zip.rs, write_archive) receives one block of data and a list of sizes, and cuts the
// block into entries. The sizes come from the caller as text, so any size can arrive, the largest a usize holds
// included. `entry_end` below is the shipped function, word for word; the test `the_proof_is_of_this_code` in zip.rs
// fails when the two texts differ. `walk` is the shape of the writer's loop, with the same start, cut and step.
//
// PROVED, for every value of every argument, on a 64-bit usize and a 32-bit one alike:
//   entry_end   an answer is exactly at + sz and is inside the data; a refusal means at + sz is past it
//   walk        no cut starts after its end or ends past the data, and no addition overflows
//
// NOT IN THE PROOF: the reading of a size from its text, and the reading of an archive that already exists.
//
// RUN: see README.md.
use vstd::prelude::*;
use vstd::slice::slice_subrange;

verus! {

fn entry_end(at: usize, sz: usize, len: usize) -> (r: Option<usize>)
    ensures
        match r {
            Some(end) => end == at + sz && end <= len,
            None => at + sz > len,
        },
{
    match at.checked_add(sz) {
        Some(end) if end <= len => Some(end),
        _ => None,
    }
}

fn walk(sizes: &Vec<usize>, blob: &[u8]) -> (cut: Option<usize>)
    ensures
        cut matches Some(at) ==> at <= blob@.len(),
{
    let mut at: usize = 0;
    let mut i: usize = 0;
    while i < sizes.len()
        invariant
            at <= blob@.len(),
            i <= sizes@.len(),
        decreases sizes@.len() - i,
    {
        let Some(end) = entry_end(at, sizes[i], blob.len()) else {
            return None;
        };
        let _entry = slice_subrange(blob, at, end);
        at = end;
        i += 1;
    }
    Some(at)
}

} // verus!

fn main() {}
