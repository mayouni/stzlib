//! Node counters, ported from `engine/src/testoor_counters.zig` at stzlib 9f08c4dec: how many times a tour reached
//! each node of its program, written at the end as `[testoor node ID N]` lines.
//!
//! An id is non-empty and holds no byte of 32 or below; a count saturates at 10^15 - 1; `reset` zeroes every count and
//! keeps the slots; a slot never registered is ignored by `hit`.

use crate::text::Buf;
use std::collections::HashMap;

pub const MAX_HITS: u64 = 999_999_999_999_999;

/// does `id` read back from a `[testoor node ID N]` line?
pub fn valid_id(id: &[u8]) -> bool {
    !id.is_empty() && id.iter().all(|&c| c > 32)
}

#[derive(Default)]
pub struct Counters {
    /// the ids, in the order they were registered; slot k is ids[k - 1]
    ids: Vec<Vec<u8>>,
    hits: Vec<u64>,
    index: HashMap<Vec<u8>, u32>,
}

impl Counters {
    /// the slot of `id`, registering it on first sight; 0 when the id cannot be a node line's
    pub fn slot(&mut self, id: &[u8]) -> u32 {
        if let Some(&k) = self.index.get(id) {
            return k + 1;
        }
        if !valid_id(id) {
            return 0;
        }
        let Ok(k) = u32::try_from(self.ids.len()) else { return 0 };
        self.ids.push(id.to_vec());
        self.hits.push(0);
        self.index.insert(id.to_vec(), k);
        k + 1
    }

    /// `n` hits on a slot; the count after, or 0 for a slot never registered
    pub fn hit(&mut self, s: u32, n: u64) -> u64 {
        let Ok(i) = usize::try_from(s) else { return 0 };
        if s == 0 || i > self.hits.len() {
            return 0;
        }
        let p = &mut self.hits[i - 1];
        *p = MAX_HITS.min(p.saturating_add(n));
        *p
    }

    pub fn hit_id(&mut self, id: &[u8], n: u64) -> u64 {
        let s = self.slot(id);
        self.hit(s, n)
    }

    pub fn count(&self, id: &[u8]) -> u64 {
        self.index.get(id).and_then(|&k| usize::try_from(k).ok()).and_then(|k| self.hits.get(k).copied()).unwrap_or(0)
    }

    pub fn registered(&self) -> usize {
        self.ids.len()
    }

    /// every count to zero; the slots stay
    pub fn reset(&mut self) {
        self.hits.iter_mut().for_each(|h| *h = 0);
    }

    /// the ids reached at least once, as `[testoor node ID N]` lines in the order they were registered, no line feed
    /// after the last; nothing when no node was reached
    pub fn report(&self, b: &mut Buf) {
        let mut first = true;
        for (id, &n) in self.ids.iter().zip(&self.hits) {
            if n == 0 {
                continue;
            }
            if !first {
                b.c(b'\n');
            }
            first = false;
            b.s(b"[testoor node ");
            b.s(id);
            b.c(b' ');
            b.s(n.to_string().as_bytes());
            b.c(b']');
        }
    }
}
