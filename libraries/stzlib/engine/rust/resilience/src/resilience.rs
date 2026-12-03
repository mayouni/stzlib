//! Resilience primitives: a retry delay with full jitter, a token-bucket rate limiter, and a three-state circuit
//! breaker (closed 0, open 1, half-open 2). A limiter and a breaker cross the seam as handles in Haro's one table.
//!
//! Ported from `engine/src/resilience.zig` and `ring_bridge_resilience.zig` at stzlib 9f08c4dec, function for
//! function, with the bridge's reading of the null handle 0 as "no object" (the neutral answer: 0, 0.0, -1 for the
//! state, nothing for an action). The retry delay draws from Zig 0.15.2's `std.Random.DefaultPrng` -- Xoshiro256++
//! seeded through SplitMix64 -- and its `intRangeAtMost`, written out here, so a seed answers the Zig number.
//!
//! Differences from the Zig column:
//! * time is read from the monotonic clock (`Instant`); Zig reads the wall clock (`nanoTimestamp`), so a change of the
//!   system's time moved its refills and its reset windows, and a clock set back stopped the host in `can_pass`;
//! * `rate_wait_for` refuses a count it can never take -- more than the bucket holds, or any shortfall on a limiter
//!   that refills nothing. Zig waits forever on the first, and stops the host on the second (`@intFromFloat` of an
//!   infinite wait);
//! * the seed 0 asks the system for randomness through std's `RandomState` keys, where Zig reads
//!   `std.crypto.random`: both answer an unpredictable delay inside the window;
//! * outlier ejection (`outlier_config`, `outlier_record`, `outlier_should_eject`, `outlier_reset`) is exported to C
//!   but registered under no name, so no Haro program reaches it; it is not ported.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

// ---- retry delay ---------------------------------------------------------------------------------------------------

/// Zig's std.Random.SplitMix64, which seeds Xoshiro256.
struct SplitMix64 {
    s: u64,
}

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.s = self.s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// Zig's std.Random.Xoshiro256 (Xoshiro256++), the DefaultPrng.
struct Xoshiro256 {
    s: [u64; 4],
}

impl Xoshiro256 {
    fn init(seed: u64) -> Xoshiro256 {
        let mut g = SplitMix64 { s: seed };
        Xoshiro256 { s: [g.next(), g.next(), g.next(), g.next()] }
    }

    fn next(&mut self) -> u64 {
        let r = self.s[0].wrapping_add(self.s[3]).rotate_left(23).wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        r
    }

    /// std.Random.uintLessThan(u64, ..): Lemire's method with its rejection, as Zig writes it. `r.int(u64)` fills 8
    /// bytes from one `next()` in little-endian order, which is that `next()` itself.
    fn uint_less_than(&mut self, less_than: u64) -> u64 {
        let mut x = self.next();
        let mut m = u128::from(x) * u128::from(less_than);
        let mut l = low64(m);
        if l < less_than {
            let mut t = less_than.wrapping_neg();
            if t >= less_than {
                t -= less_than;
                if t >= less_than {
                    t %= less_than;
                }
            }
            while l < t {
                x = self.next();
                m = u128::from(x) * u128::from(less_than);
                l = low64(m);
            }
        }
        high64(m)
    }

    /// std.Random.intRangeAtMost(u64, 0, at_most), which is uintAtMost.
    fn uint_at_most(&mut self, at_most: u64) -> u64 {
        if at_most == u64::MAX { self.next() } else { self.uint_less_than(at_most + 1) }
    }
}

fn low64(m: u128) -> u64 {
    u64::try_from(m & u128::from(u64::MAX)).expect("masked to 64 bits")
}

fn high64(m: u128) -> u64 {
    u64::try_from(m >> 64).expect("a u128 shifted by 64 holds 64 bits")
}

/// A seed from the system's randomness, for the seed 0: std's RandomState draws its keys from the system.
fn system_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// A delay drawn evenly from 0 to min(max_ms, base_ms * 2^attempt), both ends included; 0 for a base or a window of
/// 0. The same (attempt, base, max, seed) answers the same delay; the seed 0 draws a new one each time.
pub fn retry_delay_ms(attempt: u32, base_ms: u64, max_ms: u64, seed: u64) -> u64 {
    if base_ms == 0 {
        return 0;
    }
    let mut window: u64 = base_ms;
    let mut a = attempt;
    while a > 0 {
        if window > max_ms / 2 {
            window = max_ms;
            break;
        }
        window *= 2;
        a -= 1;
    }
    if window > max_ms {
        window = max_ms;
    }
    if window == 0 {
        return 0;
    }
    let mut prng = Xoshiro256::init(if seed == 0 { system_seed() } else { seed });
    prng.uint_at_most(window)
}

// ---- token bucket ----------------------------------------------------------------------------------------------------

struct Bucket {
    capacity: f64,
    refill_per_sec: f64,
    tokens: f64,
    last_refill: Instant,
}

pub struct RateLimiter {
    bucket: Mutex<Bucket>,
}

impl RateLimiter {
    fn lock(&self) -> MutexGuard<'_, Bucket> {
        // the bucket is plain numbers, whole after any panic, so a poisoned lock is taken back
        self.bucket.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A full bucket of `capacity` tokens, refilled at `refill_per_sec` tokens a second up to its capacity.
pub fn rate_create(capacity: u32, refill_per_sec: u32) -> RateLimiter {
    RateLimiter {
        bucket: Mutex::new(Bucket {
            capacity: f64::from(capacity),
            refill_per_sec: f64::from(refill_per_sec),
            tokens: f64::from(capacity),
            last_refill: Instant::now(),
        }),
    }
}

/// The limiter is freed when the released object is dropped; a stale or null handle releases nothing.
pub fn rate_destroy(r: Option<RateLimiter>) {
    drop(r);
}

fn refill_locked(b: &mut Bucket) {
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(b.last_refill);
    if elapsed.is_zero() {
        return;
    }
    // Zig: @floatFromInt of the nanoseconds as an i64, then / 1e9 -- round to nearest, which `as f64` is
    let ns = i64::try_from(elapsed.as_nanos()).unwrap_or(i64::MAX);
    let elapsed_s = (ns as f64) / 1_000_000_000.0;
    b.tokens += elapsed_s * b.refill_per_sec;
    if b.tokens > b.capacity {
        b.tokens = b.capacity;
    }
    b.last_refill = now;
}

/// Takes `n` tokens when the bucket holds them: 1; 0 and nothing taken otherwise, or for the null handle.
pub fn rate_try_take(r: Option<&RateLimiter>, n: u32) -> i32 {
    let Some(r) = r else { return 0 };
    let mut b = r.lock();
    refill_locked(&mut b);
    let want = f64::from(n);
    if b.tokens >= want {
        b.tokens -= want;
        return 1;
    }
    0
}

/// A wait in whole milliseconds as Zig makes it, `@intFromFloat(@ceil(seconds * 1000))`; None where Zig stops.
fn wait_ms(seconds: f64) -> Option<u64> {
    let ms = (seconds * 1000.0).ceil();
    if ms.is_finite() && (0.0..18_446_744_073_709_551_616.0).contains(&ms) {
        // exact: ms is whole and inside u64's range, both checked above
        Some(ms as u64)
    } else {
        None
    }
}

/// Waits until `n` tokens are there and takes them: the milliseconds slept (the sum of the sleeps asked). The null
/// handle answers 0 at once. A count the bucket can never hold, or a shortfall on a bucket that refills nothing, is
/// refused rather than waited for.
pub fn rate_wait_for(r: Option<&RateLimiter>, n: u32) -> Result<u64, String> {
    let Some(r) = r else { return Ok(0) };
    let mut total_wait_ms: u64 = 0;
    loop {
        let sleep_ms = {
            let mut b = r.lock();
            refill_locked(&mut b);
            let want = f64::from(n);
            if b.tokens >= want {
                b.tokens -= want;
                return Ok(total_wait_ms);
            }
            if want > b.capacity {
                return Err(format!("{n} tokens can never be taken: the bucket holds {}", b.capacity));
            }
            let deficit = want - b.tokens;
            let seconds_needed = deficit / b.refill_per_sec;
            let Some(ms_needed) = wait_ms(seconds_needed) else {
                return Err(format!("the bucket refills no tokens, so {n} can never be taken"));
            };
            if ms_needed == 0 { 1 } else { ms_needed }
        };
        std::thread::sleep(Duration::from_millis(sleep_ms));
        total_wait_ms += sleep_ms;
    }
}

/// The tokens in the bucket now, refilled first; 0 for the null handle.
pub fn rate_available(r: Option<&RateLimiter>) -> f64 {
    let Some(r) = r else { return 0.0 };
    let mut b = r.lock();
    refill_locked(&mut b);
    b.tokens
}

// ---- circuit breaker -------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum State {
    Closed = 0,
    Open = 1,
    HalfOpen = 2,
}

struct Circuit {
    failure_threshold: u32,
    reset_after_ms: u64,
    state: State,
    failure_count: u32,
    last_change: Instant,
}

pub struct CircuitBreaker {
    circuit: Mutex<Circuit>,
}

impl CircuitBreaker {
    fn lock(&self) -> MutexGuard<'_, Circuit> {
        // the breaker is plain numbers, whole after any panic, so a poisoned lock is taken back
        self.circuit.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A closed breaker that opens after `failure_threshold` failures in a row (0: 5) and lets one call through again
/// after `reset_after_ms` (0: 5,000).
pub fn circuit_create(failure_threshold: u32, reset_after_ms: u64) -> CircuitBreaker {
    CircuitBreaker {
        circuit: Mutex::new(Circuit {
            failure_threshold: if failure_threshold == 0 { 5 } else { failure_threshold },
            reset_after_ms: if reset_after_ms == 0 { 5000 } else { reset_after_ms },
            state: State::Closed,
            failure_count: 0,
            last_change: Instant::now(),
        }),
    }
}

pub fn circuit_destroy(c: Option<CircuitBreaker>) {
    drop(c);
}

/// 1 when a call may go through: closed, half-open, or open for `reset_after_ms` already (it turns half-open); 0
/// while open, and for the null handle.
pub fn circuit_can_pass(c: Option<&CircuitBreaker>) -> i32 {
    let Some(c) = c else { return 0 };
    let mut s = c.lock();
    match s.state {
        State::Closed | State::HalfOpen => 1,
        State::Open => {
            let now = Instant::now();
            let elapsed_ms = u64::try_from(now.saturating_duration_since(s.last_change).as_millis()).unwrap_or(u64::MAX);
            if elapsed_ms >= s.reset_after_ms {
                s.state = State::HalfOpen;
                s.last_change = now;
                return 1;
            }
            0
        }
    }
}

/// A call that went through succeeded: the failures are forgotten and the breaker closes.
pub fn circuit_record_success(c: Option<&CircuitBreaker>) {
    let Some(c) = c else { return };
    let mut s = c.lock();
    s.failure_count = 0;
    if s.state != State::Closed {
        s.state = State::Closed;
        s.last_change = Instant::now();
    }
}

/// A call that went through failed: closed, it counts and opens at the threshold; half-open, it opens again.
pub fn circuit_record_failure(c: Option<&CircuitBreaker>) {
    let Some(c) = c else { return };
    let mut s = c.lock();
    match s.state {
        State::Closed => {
            s.failure_count += 1;
            if s.failure_count >= s.failure_threshold {
                s.state = State::Open;
                s.last_change = Instant::now();
            }
        }
        State::HalfOpen => {
            s.state = State::Open;
            s.failure_count = s.failure_threshold;
            s.last_change = Instant::now();
        }
        State::Open => {}
    }
}

/// 0 closed, 1 open, 2 half-open; -1 for the null handle.
pub fn circuit_state(c: Option<&CircuitBreaker>) -> i32 {
    let Some(c) = c else { return -1 };
    let s = c.lock();
    match s.state {
        State::Closed => 0,
        State::Open => 1,
        State::HalfOpen => 2,
    }
}

/// Closes the breaker and forgets its failures.
pub fn circuit_reset(c: Option<&CircuitBreaker>) {
    let Some(c) = c else { return };
    let mut s = c.lock();
    s.state = State::Closed;
    s.failure_count = 0;
    s.last_change = Instant::now();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Xoshiro256.zig's own test "sequence": init(0).
    #[test]
    fn xoshiro_answers_zigs_test_vector() {
        let mut r = Xoshiro256::init(0);
        let want = [0x53175d61490b23df_u64, 0x61da6f3dc380d507, 0x5c0fdf91ec9a7bfc, 0x02eebf8c3bbe5e1a];
        for w in want {
            assert_eq!(r.next(), w);
        }
    }

    /// The windows of resilience.zig and the draws of Zig's intRangeAtMost, as computed apart from this file.
    #[test]
    fn retry_delays_for_fixed_seeds() {
        assert_eq!(retry_delay_ms(0, 100, 5000, 42), 82);
        assert_eq!(retry_delay_ms(3, 100, 5000, 42), 652);
        assert_eq!(retry_delay_ms(20, 100, 5000, 42), 4072);
        assert_eq!(retry_delay_ms(1, 1, 1000, 1), 2);
        assert_eq!(retry_delay_ms(0, 7000, 5000, 9), 2995);
        assert_eq!(retry_delay_ms(62, 1, 9_223_372_036_854_775_807, 5), 1_346_717_793_744_191_239);
        assert_eq!(retry_delay_ms(5, 0, 1000, 1), 0);
    }
}
