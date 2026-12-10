//! What part D asks of part E (agreed with part E's helpers, NEURAL-SPLIT-01): the Gemma 4 and LFM3 decoders, the LFM3
//! contract, and the LLAMA3 cut of the text. neural_gen.zig calls them from part D's lines: forwardDecodeX (lines
//! 859-860), neural_model_has_generator (line 148) and segment (line 418). They are part E's code (neural_gen.zig lines
//! 2519-3356); part D reaches them only here.
//!
//! The contract between the two: a hook runs with part D's lock held and works on the `Gen` or `GenState` it is
//! handed; it never takes part D's lock, and reads the model in place through part C (part_d::meta).

use super::state::{Gen, GenState};
use crate::part_e;

/// The model in place is a Gemma 4 decoder (general.architecture = "gemma4").
pub fn is_gemma4() -> bool {
    part_e::is_gemma4()
}

/// The model in place is an LFM3 decoder (general.architecture = "lfm3").
pub fn is_lfm3() -> bool {
    part_e::is_lfm3()
}

/// The LFM3 model in place keeps its decoder's contract (l3Ok).
pub fn l3_ok() -> bool {
    part_e::l3_ok()
}

/// One Gemma 4 forward pass (forwardGemma4).
pub fn forward_gemma4(g: &mut Gen, ids: &[i32]) -> bool {
    part_e::forward_gemma4(g, ids)
}

/// One LFM3 forward pass (forwardLfm3).
pub fn forward_lfm3(g: &mut Gen, ids: &[i32]) -> bool {
    part_e::forward_lfm3(g, ids)
}

/// llama3Segment: the text cut by the LLAMA3 pattern, each piece the vocabulary holds whole as that token, any other
/// through the merges.
pub fn llama3_segment(st: &GenState, text: &[u8], out: &mut Vec<i32>) {
    part_e::llama3_segment(st, text, out);
}
