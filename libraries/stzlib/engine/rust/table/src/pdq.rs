//! Zig's `std.sort.pdq`, the sort table.zig orders rows with and pivot.zig's median orders values with, ported line
//! for line from Zig 0.15.2 (the compiler of the engine at stzlib 9f08c4dec): `lib/std/sort/pdq.zig`, with the
//! insertion and heap sorts of `lib/std/sort.zig` it falls back on.
//!
//! The sort is unstable: past 24 items, items that compare equal may change places. Porting it rather than taking
//! the standard library's sort is what makes them change places as the Zig engine moves them, so a table sorted on a
//! column with repeated values lists its rows in the same order in both. Every step is deterministic (the pattern
//! breaker's xorshift is seeded by the length).

/// Sorts `items` ascending by `less`, as `std.sort.pdq(T, items, context, lessThan)` does.
pub fn pdq<T, F: Fn(&T, &T) -> bool>(items: &mut [T], less: F) {
    let n = items.len();
    let mut s = Sorter { items, less };
    s.pdq_context(0, n);
}

#[derive(Clone, Copy, PartialEq)]
enum Hint {
    Increasing,
    Decreasing,
    Unknown,
}

#[derive(Clone, Copy)]
struct Range {
    a: usize,
    b: usize,
    limit: usize,
}

/// `std.math.floorPowerOfTwo(usize, n)`: the largest power of two not above n; 0 for 0.
fn floor_power_of_two(n: usize) -> usize {
    if n == 0 { 0 } else { 1 << (usize::BITS - 1 - n.leading_zeros()) }
}

struct Sorter<'a, T, F> {
    items: &'a mut [T],
    less: F,
}

impl<T, F: Fn(&T, &T) -> bool> Sorter<'_, T, F> {
    fn lt(&self, a: usize, b: usize) -> bool {
        (self.less)(&self.items[a], &self.items[b])
    }

    fn swap(&mut self, a: usize, b: usize) {
        self.items.swap(a, b);
    }

    /// pdq.zig's `pdqContext`.
    fn pdq_context(&mut self, a: usize, b: usize) {
        // slices of up to this length get sorted using insertion sort
        const MAX_INSERTION: usize = 24;
        // number of allowed imbalanced partitions before switching to heap sort
        let max_limit = floor_power_of_two(b - a) + 1;
        let mut stack: Vec<Range> = Vec::new();
        let mut range = Range { a, b, limit: max_limit };
        loop {
            let mut was_balanced = true;
            let mut was_partitioned = true;
            loop {
                let len = range.b - range.a;
                if len <= MAX_INSERTION {
                    self.insertion(range.a, range.b);
                    break;
                }
                if range.limit == 0 {
                    self.heap(range.a, range.b);
                    break;
                }
                if !was_balanced {
                    self.break_patterns(range.a, range.b);
                    range.limit -= 1;
                }
                let mut pivot: usize = 0;
                let mut hint = self.choose_pivot(range.a, range.b, &mut pivot);
                if hint == Hint::Decreasing {
                    self.reverse_range(range.a, range.b);
                    pivot = (range.b - 1) - (pivot - range.a);
                    hint = Hint::Increasing;
                }
                if was_balanced && was_partitioned && hint == Hint::Increasing && self.partial_insertion_sort(range.a, range.b)
                {
                    break;
                }
                // the pivot equal to its predecessor is the smallest element of the slice
                if range.a > a && !self.lt(range.a - 1, pivot) {
                    range.a = self.partition_equal(range.a, range.b, pivot);
                    continue;
                }
                let mut mid = pivot;
                was_partitioned = self.partition(range.a, range.b, &mut mid);
                let left_len = mid - range.a;
                let right_len = range.b - mid;
                let balanced_threshold = len / 8;
                if left_len < right_len {
                    was_balanced = left_len >= balanced_threshold;
                    stack.push(Range { a: range.a, b: mid, limit: range.limit });
                    range.a = mid + 1;
                } else {
                    was_balanced = right_len >= balanced_threshold;
                    stack.push(Range { a: mid + 1, b: range.b, limit: range.limit });
                    range.b = mid;
                }
            }
            match stack.pop() {
                Some(r) => range = r,
                None => break,
            }
        }
    }

    /// Items smaller than the pivot, then items not smaller; the pivot's new place in `pivot`. True when the slice
    /// was already partitioned.
    fn partition(&mut self, a: usize, b: usize, pivot: &mut usize) -> bool {
        self.swap(a, *pivot);
        let mut i = a + 1;
        let mut j = b - 1;
        while i <= j && self.lt(i, a) {
            i += 1;
        }
        while i <= j && !self.lt(j, a) {
            j -= 1;
        }
        if i > j {
            self.swap(j, a);
            *pivot = j;
            return true;
        }
        self.swap(i, j);
        i += 1;
        j -= 1;
        loop {
            while i <= j && self.lt(i, a) {
                i += 1;
            }
            while i <= j && !self.lt(j, a) {
                j -= 1;
            }
            if i > j {
                break;
            }
            self.swap(i, j);
            i += 1;
            j -= 1;
        }
        self.swap(j, a);
        *pivot = j;
        false
    }

    /// Items equal to the pivot, then items greater; the slice holds nothing smaller than the pivot.
    fn partition_equal(&mut self, a: usize, b: usize, pivot: usize) -> usize {
        self.swap(a, pivot);
        let mut i = a + 1;
        let mut j = b - 1;
        loop {
            while i <= j && !self.lt(a, i) {
                i += 1;
            }
            while i <= j && self.lt(a, j) {
                j -= 1;
            }
            if i > j {
                break;
            }
            self.swap(i, j);
            i += 1;
            j -= 1;
        }
        i
    }

    /// Shifts a few out-of-order items; true when the slice ends sorted.
    fn partial_insertion_sort(&mut self, a: usize, b: usize) -> bool {
        // maximum number of adjacent out-of-order pairs that will get shifted
        const MAX_STEPS: usize = 5;
        // if the slice is shorter than this, don't shift any elements
        const SHORTEST_SHIFTING: usize = 50;
        let mut i = a + 1;
        for _ in 0..MAX_STEPS {
            while i < b && !self.lt(i, i - 1) {
                i += 1;
            }
            if i == b {
                return true;
            }
            if b - a < SHORTEST_SHIFTING {
                return false;
            }
            self.swap(i, i - 1);
            if i - a >= 2 {
                let mut j = i - 1;
                while j > a {
                    if !self.lt(j, j - 1) {
                        break;
                    }
                    self.swap(j, j - 1);
                    j -= 1;
                }
            }
            if b - i >= 2 {
                let mut j = i + 1;
                while j < b {
                    if !self.lt(j, j - 1) {
                        break;
                    }
                    self.swap(j, j - 1);
                    j += 1;
                }
            }
        }
        false
    }

    fn break_patterns(&mut self, a: usize, b: usize) {
        let len = b - a;
        if len < 8 {
            return;
        }
        let len64 = u64::try_from(len).expect("a length fits a u64");
        let mut rand = len64;
        let modulus = len64.next_power_of_two();
        let mut i = a + (len / 4) * 2 - 1;
        while i <= a + (len / 4) * 2 + 1 {
            // xorshift64
            rand ^= rand << 13;
            rand ^= rand >> 7;
            rand ^= rand << 17;
            let mut other = usize::try_from(rand & (modulus - 1)).expect("below the length's power of two");
            if other >= len {
                other -= len;
            }
            self.swap(i, a + other);
            i += 1;
        }
    }

    /// The pivot's place in `pivot`, and a guess whether the slice is sorted or reversed.
    fn choose_pivot(&mut self, a: usize, b: usize, pivot: &mut usize) -> Hint {
        // minimum length for using the Tukey's ninther method
        const SHORTEST_NINTHER: usize = 50;
        // the maximum number of swaps allowed in this function
        const MAX_SWAPS: usize = 4 * 3;
        let len = b - a;
        let i = a + len / 4;
        let j = a + len / 4 * 2;
        let k = a + len / 4 * 3;
        let mut swaps: usize = 0;
        if len >= 8 {
            if len >= SHORTEST_NINTHER {
                self.sort3(i - 1, i, i + 1, &mut swaps);
                self.sort3(j - 1, j, j + 1, &mut swaps);
                self.sort3(k - 1, k, k + 1, &mut swaps);
            }
            self.sort3(i, j, k, &mut swaps);
        }
        *pivot = j;
        match swaps {
            0 => Hint::Increasing,
            MAX_SWAPS => Hint::Decreasing,
            _ => Hint::Unknown,
        }
    }

    fn sort3(&mut self, a: usize, b: usize, c: usize, swaps: &mut usize) {
        if self.lt(b, a) {
            *swaps += 1;
            self.swap(b, a);
        }
        if self.lt(c, b) {
            *swaps += 1;
            self.swap(c, b);
        }
        if self.lt(b, a) {
            *swaps += 1;
            self.swap(b, a);
        }
    }

    fn reverse_range(&mut self, a: usize, b: usize) {
        let mut i = a;
        let mut j = b - 1;
        while i < j {
            self.swap(i, j);
            i += 1;
            j -= 1;
        }
    }

    /// sort.zig's `insertionContext`: stable.
    fn insertion(&mut self, a: usize, b: usize) {
        let mut i = a + 1;
        while i < b {
            let mut j = i;
            while j > a && self.lt(j, j - 1) {
                self.swap(j, j - 1);
                j -= 1;
            }
            i += 1;
        }
    }

    /// sort.zig's `heapContext`.
    fn heap(&mut self, a: usize, b: usize) {
        let mut i = a + (b - a) / 2;
        while i > a {
            i -= 1;
            self.sift_down(a, i, b);
        }
        i = b;
        while i > a {
            i -= 1;
            self.swap(a, i);
            self.sift_down(a, a, i);
        }
    }

    fn sift_down(&mut self, a: usize, target: usize, b: usize) {
        let mut cur = target;
        loop {
            let Some(twice) = (cur - a).checked_mul(2) else {
                break;
            };
            let mut child = twice + a + 1;
            if child >= b {
                break;
            }
            let next_child = child + 1;
            if next_child < b && self.lt(child, next_child) {
                child = next_child;
            }
            if self.lt(child, cur) {
                break;
            }
            self.swap(child, cur);
            cur = child;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pdq;

    #[test]
    fn sorts_and_keeps_ties_in_insertion_order_up_to_24() {
        let mut v: Vec<(i32, i32)> = vec![(2, 0), (1, 1), (2, 2), (1, 3)];
        pdq(&mut v, |x, y| x.0 < y.0);
        assert_eq!(v, vec![(1, 1), (1, 3), (2, 0), (2, 2)]);
        let mut w: Vec<i64> = (0..1000).map(|i| (i * 7919) % 1009).collect();
        pdq(&mut w, |x, y| x < y);
        assert!(w.windows(2).all(|p| p[0] <= p[1]));
        let mut r: Vec<i64> = (0..300).rev().collect();
        pdq(&mut r, |x, y| x < y);
        assert_eq!(r, (0..300).collect::<Vec<i64>>());
    }
}
