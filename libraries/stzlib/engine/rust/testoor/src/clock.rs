//! The clock that runs backwards, and the weather, ported from `engine/src/testoor_clock.zig` at stzlib 9f08c4dec.
//!
//! A tour's side of the replay bargain: it prints its seed, and the same seed walks the same path. This module owns
//! the seed, the stepped clock that moves only when the tour moves it, and the weather a tour declares with the tick
//! each one falls due at. A weather declared without a tick has its tick picked as `1 + splitmix64(seed, n) % 6`, n
//! counting the picks made since the seed was set; a schedule in TESTOOR_SCHEDULE ("3,1,6", read once) imposes the
//! first picks.
//!
//! One difference from the Zig column: the Zig reads TESTOOR_SCHEDULE through a 512-byte buffer and ignores a longer
//! value; this reads it whole (a schedule holds at most 32 ticks either way).

use crate::text;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Live,
    Frozen,
    Stepped,
}

impl Mode {
    pub fn name(self) -> &'static [u8] {
        match self {
            Mode::Live => b"live",
            Mode::Frozen => b"frozen",
            Mode::Stepped => b"stepped",
        }
    }

    pub fn from_name(s: &[u8]) -> Option<Mode> {
        match s {
            b"live" => Some(Mode::Live),
            b"frozen" => Some(Mode::Frozen),
            b"stepped" => Some(Mode::Stepped),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ChildKilled,
    Skew,
}

/// A declared fault. Tick 0 is "at once": it was applied when declared and stays planned for ever.
#[derive(Clone, Copy)]
pub struct Weather {
    pub kind: Kind,
    pub tick: f64,
    pub fired: bool,
    /// a restarted stepped clock drops what already fell due, so every ordinal the caller holds stays where it was
    pub dropped: bool,
}

/// The clock is not the stepped one.
pub struct NotStepped;

pub const MAX_SCHEDULE: usize = 32;
pub const SCHEDULE_VAR: &str = "TESTOOR_SCHEDULE";

pub struct World {
    /// -1: nobody has set a seed in this world
    pub seed: f64,
    pub mode: Mode,
    pub ms: f64,
    pub step: f64,
    pub tick: f64,
    /// ticks picked since the seed was set
    pub picks: u64,
    pub weather: Vec<Weather>,
    schedule: [f64; MAX_SCHEDULE],
    schedule_len: usize,
    schedule_read: bool,
}

impl Default for World {
    fn default() -> World {
        World {
            seed: -1.0,
            mode: Mode::Live,
            ms: 0.0,
            step: 0.0,
            tick: 0.0,
            picks: 0,
            weather: Vec::new(),
            schedule: [0.0; MAX_SCHEDULE],
            schedule_len: 0,
            schedule_read: false,
        }
    }
}

/// "3,1,6" into ticks; a part that is not a whole number from 1 ends the schedule there.
pub fn parse_schedule(text: &[u8], out: &mut [f64; MAX_SCHEDULE]) -> usize {
    let mut n = 0;
    for part in text.split(|&c| c == b',') {
        if n >= MAX_SCHEDULE {
            break;
        }
        let mut t = part;
        while let [b' ' | b'\t' | b'\r' | b'\n', rest @ ..] = t {
            t = rest;
        }
        while let [rest @ .., b' ' | b'\t' | b'\r' | b'\n'] = t {
            t = rest;
        }
        let Some(v) = text::zig_parse_uint(t, 10, u64::from(u32::MAX)) else { break };
        if v < 1 {
            break;
        }
        let Ok(v) = u32::try_from(v) else { break };
        out[n] = f64::from(v);
        n += 1;
    }
    n
}

/// The splitmix64 finaliser over the seed's bits and the pick's number: a tick is a function of the two only.
fn mix(seed: f64, n: u64) -> u64 {
    let mut x: u64 = seed.to_bits();
    x = x.wrapping_add(n.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl World {
    pub fn reset(&mut self) {
        self.seed = -1.0;
        self.mode = Mode::Live;
        self.ms = 0.0;
        self.step = 0.0;
        self.tick = 0.0;
        self.picks = 0;
        self.weather.clear();
        self.schedule_read = false;
        self.schedule_len = 0;
    }

    /// the schedule a runner set for this process, read once
    fn read_schedule(&mut self) {
        self.schedule_read = true;
        let Ok(v) = std::env::var(SCHEDULE_VAR) else { return };
        self.schedule_len = parse_schedule(v.as_bytes(), &mut self.schedule);
    }

    /// the seed a runner-less run draws from the clock: 1 to 90000, from the milliseconds the caller read
    pub fn draw(entropy_ms: f64) -> f64 {
        let e = if entropy_ms.is_finite() { entropy_ms.abs().floor() } else { 0.0 };
        1.0 + e.rem_euclid(90000.0)
    }

    pub fn seed_set(&mut self, n: f64) -> f64 {
        self.seed = n;
        self.picks = 0;
        n
    }

    /// the runner's seed (as text; "" when absent), or a draw from the clock; a seed that is not a number, or is
    /// negative, is no seed
    pub fn seed_run(&mut self, arg: &[u8], entropy_ms: f64) -> f64 {
        let mut n = -1.0;
        if !arg.is_empty() {
            if let Some(v) = text::parse_number(arg) {
                if v.is_finite() {
                    n = v;
                }
            }
        }
        if n < 0.0 {
            n = World::draw(entropy_ms);
        }
        self.seed_set(n)
    }

    pub fn clock_to(&mut self, m: Mode, start: f64, step: f64) {
        self.mode = m;
        if m != Mode::Stepped {
            return;
        }
        self.ms = start;
        self.step = step;
        self.tick = 0.0;
        for e in &mut self.weather {
            if e.fired {
                e.dropped = true;
            }
        }
    }

    pub fn now(&self) -> Option<f64> {
        (self.mode == Mode::Stepped).then_some(self.ms)
    }

    pub fn advance(&mut self, ms: f64) -> Result<f64, NotStepped> {
        if self.mode != Mode::Stepped {
            return Err(NotStepped);
        }
        self.ms += ms;
        Ok(self.ms)
    }

    /// one step, and the ordinals (from 0) of the weather that falls due at it, in the order declared
    pub fn tick_once(&mut self) -> Result<Vec<usize>, NotStepped> {
        if self.mode != Mode::Stepped {
            return Err(NotStepped);
        }
        self.tick += 1.0;
        self.ms += self.step;
        let mut due = Vec::new();
        for (i, e) in self.weather.iter_mut().enumerate() {
            if e.dropped || e.fired {
                continue;
            }
            if e.tick == self.tick {
                e.fired = true;
                due.push(i);
            }
        }
        Ok(due)
    }

    /// the tick the seeded generator picks next: 1 to 6
    fn pick(&mut self) -> f64 {
        let n = self.picks;
        self.picks += 1;
        if !self.schedule_read {
            self.read_schedule();
        }
        if let Ok(k) = usize::try_from(n) {
            if k < self.schedule_len {
                return self.schedule[k];
            }
        }
        // mix % 6 is below 6
        1.0 + f64::from(u8::try_from(mix(self.seed, n) % 6).unwrap_or(0))
    }

    /// a child killed at the tick named, or at one the seed picks; answers the ordinal (from 0) and the tick
    pub fn declare_kill(&mut self, tick: Option<f64>) -> (usize, f64) {
        let t = match tick {
            Some(t) => t,
            None => self.pick(),
        };
        self.weather.push(Weather { kind: Kind::ChildKilled, tick: t, fired: false, dropped: false });
        (self.weather.len() - 1, t)
    }

    /// a skew: the stepped clock jumps at once
    pub fn declare_skew(&mut self, ms: f64) -> Result<(usize, f64), NotStepped> {
        if self.mode != Mode::Stepped {
            return Err(NotStepped);
        }
        self.ms += ms;
        self.weather.push(Weather { kind: Kind::Skew, tick: 0.0, fired: false, dropped: false });
        Ok((self.weather.len() - 1, 0.0))
    }
}

fn num(v: f64) -> Vec<u8> {
    text::fmt_f64(v).into_bytes()
}

fn lines2(x: usize, t: f64) -> Vec<u8> {
    format!("{}\n{}", x + 1, text::fmt_f64(t)).into_bytes()
}

/// The text surface: an operation, a text and two numbers, and an answer that is a text. A refusal answers "!" and a
/// code; ordinals are counted from 1; a list answers one item a line. None for an unknown operation.
pub fn call(w: &mut World, op: &[u8], text: &[u8], na: f64, nb: f64) -> Option<Vec<u8>> {
    Some(match op {
        b"reset" => {
            w.reset();
            b"1".to_vec()
        }
        b"seedset" => num(w.seed_set(na)),
        b"seedrun" => num(w.seed_run(text, na)),
        b"draw" => num(World::draw(na)),
        b"seed" => num(w.seed),
        b"clockto" => match Mode::from_name(text) {
            None => b"!mode".to_vec(),
            Some(m) => {
                w.clock_to(m, na, nb);
                m.name().to_vec()
            }
        },
        b"mode" => w.mode.name().to_vec(),
        b"now" => w.now().map(num).unwrap_or_default(),
        b"advance" => match w.advance(na) {
            Ok(v) => num(v),
            Err(NotStepped) => b"!stepped".to_vec(),
        },
        b"ticks" => num(w.tick),
        b"tick" => match w.tick_once() {
            Err(NotStepped) => b"!stepped".to_vec(),
            Ok(due) => {
                let parts: Vec<String> = due.iter().map(|o| (o + 1).to_string()).collect();
                parts.join("\n").into_bytes()
            }
        },
        b"declarekill" => {
            let (o, t) = w.declare_kill(Some(na));
            lines2(o, t)
        }
        b"declarepick" => {
            let (o, t) = w.declare_kill(None);
            lines2(o, t)
        }
        b"declareskew" => match w.declare_skew(na) {
            Ok((o, t)) => lines2(o, t),
            Err(NotStepped) => b"!stepped".to_vec(),
        },
        b"planned" => {
            let parts: Vec<String> = w
                .weather
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.dropped && !e.fired)
                .map(|(i, e)| format!("{}\n{}", i + 1, text::fmt_f64(e.tick)))
                .collect();
            parts.join("\n").into_bytes()
        }
        b"declared" => {
            let parts: Vec<String> =
                w.weather.iter().enumerate().filter(|(_, e)| !e.dropped).map(|(i, _)| (i + 1).to_string()).collect();
            parts.join("\n").into_bytes()
        }
        _ => return None,
    })
}
