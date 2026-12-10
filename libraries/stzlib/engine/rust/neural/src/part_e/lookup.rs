//! Drafting from the text itself (prompt lookup, RADAR-BATCHDECODE-01 (b)): neural_gen.zig's `lookupDrafts` at stzlib
//! 9f08c4dec. The last `ngram` tokens of the text so far are looked for earlier in that same text, the latest
//! occurrence first, from `ngram` tokens down to 1; the tokens that followed it there are the drafts, up to k.

/// The drafts for the history `hist`: what followed the latest earlier occurrence of its longest matching tail of at
/// most `ngram_max` tokens, at most `k` of them; none when nothing matches.
pub fn lookup_drafts(hist: &[i32], ngram_max: usize, k: usize) -> Vec<i32> {
    if k == 0 || hist.len() < 2 {
        return Vec::new();
    }
    let mut g = ngram_max.min(hist.len() - 1);
    while g >= 1 {
        let tail = &hist[hist.len() - g..];
        // the latest earlier occurrence whose following tokens exist: its end is before the tail's own start
        let mut j = hist.len() - g;
        while j > 0 {
            j -= 1;
            if j + g > hist.len() - 1 {
                continue;
            }
            if &hist[j..j + g] == tail {
                let from = j + g;
                let upto = (from + k).min(hist.len());
                if from < upto {
                    return hist[from..upto].to_vec();
                }
            }
        }
        if g == 1 {
            break;
        }
        g -= 1;
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Zig file's own test, "prompt lookup drafts what followed the latest earlier occurrence of the text's last
    /// tokens", and the edges around it.
    #[test]
    fn as_the_zig_test() {
        assert_eq!(lookup_drafts(&[1, 5, 6, 7, 8, 9, 2, 5, 6], 3, 3), vec![7, 8, 9]);
        assert!(lookup_drafts(&[1, 2, 3, 4], 3, 3).is_empty());
        assert_eq!(lookup_drafts(&[4, 9, 4], 2, 5), vec![9, 4]);
        // ngram 0 matches nothing; a history of one token has no earlier text
        assert!(lookup_drafts(&[4, 9, 4], 0, 5).is_empty());
        assert!(lookup_drafts(&[4], 3, 5).is_empty());
        assert!(lookup_drafts(&[4, 4], 3, 0).is_empty());
        // the latest occurrence wins: [3] was last followed by 8
        assert_eq!(lookup_drafts(&[3, 7, 3, 8, 3], 1, 1), vec![8]);
        // a longer tail is tried first: [2, 3] was followed by 9, though [3] alone was last followed by 5
        assert_eq!(lookup_drafts(&[2, 3, 9, 3, 5, 2, 3], 2, 2), vec![9, 3]);
    }
}
