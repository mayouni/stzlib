//! HTTP/2 (RFC 9113), a client's side of it, one request at a time on a connection (RUST-HTTP2-01).
//!
//! `State` is the protocol and touches no socket: a frame goes in, what the frame means is kept, and the frames to
//! answer are added to `out`. The functions under it carry those bytes over a client connection.
//!
//! What a server sends is untrusted. Every size it can grow has a bound: a frame (16 KiB), a head (hpack.rs, and
//! `MOST_BLOCK` before it is decoded), what it may send before it is read (the windows), and how many frames that bring
//! nothing it may send in a row (`MOST_IDLE`). The failures are libcurl's, in its words: "Error in the HTTP2 framing
//! layer" for a connection that broke a rule, "Stream error in the HTTP/2 framing layer" for an answer that did.
//!
//! Differences from the Zig's libcurl: requests that run together open a connection each and do not share one; the
//! windows are 10 and 16 MiB from the first frame, where libcurl's grow.

use crate::client::{Clock, Conn, Fail, curl, last_headers_push};
use crate::hpack::{self, Bad, Field};
use std::collections::VecDeque;

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const PRIORITY: u8 = 2;
const RST_STREAM: u8 = 3;
const SETTINGS: u8 = 4;
const PUSH_PROMISE: u8 = 5;
const PING: u8 = 6;
const GOAWAY: u8 = 7;
const WINDOW_UPDATE: u8 = 8;
const CONTINUATION: u8 = 9;

const END_STREAM: u8 = 1;
const ACK: u8 = 1;
const END_HEADERS: u8 = 4;
const PADDED: u8 = 8;
const WITH_PRIORITY: u8 = 0x20;

const NO_ERROR: u32 = 0;
const PROTOCOL_ERROR: u32 = 1;
const REFUSED_STREAM: u32 = 7;
const CANCEL: u32 = 8;
const HTTP_1_1_REQUIRED: u32 = 13;

/// The largest frame either side sends here (the protocol's default).
const FRAME: usize = 16 * 1024;
/// What a server may send before this side has read it, on the stream and on the connection.
const STREAM_WINDOW: u32 = 10 * 1024 * 1024;
const CONN_WINDOW: u32 = 16 * 1024 * 1024;
/// The window both sides begin with.
const FIRST_WINDOW: u32 = 65_535;
const TOP_WINDOW: i64 = 0x7fff_ffff;
/// A head's coded bytes, over all its frames.
const MOST_BLOCK: usize = 300 * 1024;
/// How many frames that bring no head and no body a server may send in a row.
const MOST_IDLE: u32 = 10_000;
/// How many frames may carry one head.
const MOST_PIECES: u32 = 64;

/// Why the connection cannot go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    Framing,
    TooMuch,
}

/// Why the answer cannot be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// it breaks a rule of HTTP
    Malformed,
    /// its first field is not the status
    NoStatus,
    /// the server never read the request
    Refused,
    /// the server ended it with this error
    Peer(u32),
}

pub struct Head {
    pub status: i64,
    pub fields: Vec<Field>,
}

/// The request in hand and its answer so far.
struct Stream {
    id: u32,
    /// the method or the status says there is no body
    no_body: bool,
    window: i64,
    heads: VecDeque<Head>,
    /// the head that is the answer, not an early one, has come
    answered: bool,
    data: VecDeque<Vec<u8>>,
    got: u64,
    length: Option<u64>,
    trailers: Vec<Field>,
    ended: bool,
    failed: Option<Why>,
    /// a frame of this stream has come
    touched: bool,
    /// read and not yet given back to the window
    owed: u32,
}

impl Stream {
    fn new(id: u32, window: i64, no_body: bool) -> Stream {
        Stream {
            id,
            no_body,
            window,
            heads: VecDeque::new(),
            answered: false,
            data: VecDeque::new(),
            got: 0,
            length: None,
            trailers: Vec::new(),
            ended: false,
            failed: None,
            touched: false,
            owed: 0,
        }
    }

    fn open(&self) -> bool {
        !self.ended && self.failed.is_none()
    }
}

/// A head whose frames are still coming.
struct Block {
    stream: u32,
    /// a page the server offers: its stream
    promised: Option<u32>,
    ends: bool,
    bytes: Vec<u8>,
    pieces: u32,
}

pub struct State {
    decoder: hpack::Decoder,
    next_id: u32,
    promised: u32,
    window: i64,
    /// the peer's settings: a stream's first window, the largest frame it takes
    first_window: i64,
    max_frame: usize,
    /// the peer changed the size of its table, and the next head must say what this side keeps in it
    say_table: bool,
    settled: bool,
    block: Option<Block>,
    idle: u32,
    /// received on the connection and not yet given back to the window
    owed: u32,
    held: u32,
    /// GOAWAY has come: the server takes no new request here
    gone: bool,
    /// the answer ended before the request's body did
    unsent: bool,
    s: Stream,
}

fn frame(out: &mut Vec<u8>, kind: u8, flags: u8, id: u32, payload: &[u8]) {
    let len = u32::try_from(payload.len()).unwrap_or(0);
    out.extend_from_slice(&len.to_be_bytes()[1..]);
    out.push(kind);
    out.push(flags);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(payload);
}

fn be32(b: &[u8]) -> Option<u32> {
    b.first_chunk::<4>().map(|b| u32::from_be_bytes(*b))
}

/// A frame's payload without its padding.
fn unpad(flags: u8, p: &[u8]) -> Result<&[u8], Broken> {
    if flags & PADDED == 0 {
        return Ok(p);
    }
    let (n, rest) = p.split_first().ok_or(Broken::Framing)?;
    let keep = rest.len().checked_sub(usize::from(*n)).ok_or(Broken::Framing)?;
    Ok(&rest[..keep])
}

fn token(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c)
}

fn number(v: &[u8]) -> Option<u64> {
    if v.is_empty() || !v.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(v).ok()?.parse().ok()
}

impl State {
    /// A new connection, and the bytes that open it.
    pub fn new(out: &mut Vec<u8>) -> State {
        out.extend_from_slice(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
        let mut set = Vec::new();
        // ENABLE_PUSH 0, INITIAL_WINDOW_SIZE, MAX_HEADER_LIST_SIZE
        for (k, v) in [(2u16, 0u32), (4, STREAM_WINDOW), (6, 300 * 1024)] {
            set.extend_from_slice(&k.to_be_bytes());
            set.extend_from_slice(&v.to_be_bytes());
        }
        frame(out, SETTINGS, 0, 0, &set);
        frame(out, WINDOW_UPDATE, 0, 0, &(CONN_WINDOW - FIRST_WINDOW).to_be_bytes());
        let mut s = Stream::new(0, 0, true);
        s.ended = true;
        State {
            decoder: hpack::Decoder::new(),
            next_id: 1,
            promised: 0,
            window: i64::from(FIRST_WINDOW),
            first_window: i64::from(FIRST_WINDOW),
            max_frame: FRAME,
            say_table: false,
            settled: false,
            block: None,
            idle: 0,
            owed: 0,
            held: 0,
            gone: false,
            unsent: false,
            s,
        }
    }

    /// Another request may be sent on it.
    fn usable(&self) -> bool {
        !self.gone && self.next_id < 1 << 30 && self.block.is_none() && self.s.ended && self.s.failed.is_none()
    }

    /// Opens a stream with the request's head; `alone`: no body follows.
    fn request(&mut self, fields: &[Field], alone: bool, no_body: bool, out: &mut Vec<u8>) {
        let id = self.next_id;
        self.next_id += 2;
        self.idle = 0;
        self.s = Stream::new(id, self.first_window, no_body);
        let mut block = Vec::new();
        if std::mem::take(&mut self.say_table) {
            hpack::put_no_table(&mut block);
        }
        for (n, v) in fields {
            hpack::put_field(&mut block, n, v);
        }
        let last = block.len().div_ceil(FRAME).max(1) - 1;
        for (i, piece) in block.chunks(FRAME).enumerate() {
            let mut flags = if i == last { END_HEADERS } else { 0 };
            if i == 0 && alone {
                flags |= END_STREAM;
            }
            frame(out, if i == 0 { HEADERS } else { CONTINUATION }, flags, id, piece);
        }
    }

    /// The next frame of the request's body, as large as the server's windows allow; 0 when it must wait.
    fn body(&mut self, rest: &[u8], out: &mut Vec<u8>) -> usize {
        let room = usize::try_from(self.window.min(self.s.window)).unwrap_or(0);
        let n = rest.len().min(room).min(self.max_frame.min(FRAME));
        if n > 0 {
            frame(out, DATA, if n == rest.len() { END_STREAM } else { 0 }, self.s.id, &rest[..n]);
            let spent = i64::try_from(n).unwrap_or(0);
            self.window -= spent;
            self.s.window -= spent;
        }
        n
    }

    /// Gives back to the connection's window what was read, once it is half of it.
    fn give_back(&mut self, n: u32, out: &mut Vec<u8>) {
        self.held = self.held.saturating_sub(n);
        self.owed += n;
        if self.owed >= CONN_WINDOW / 2 {
            frame(out, WINDOW_UPDATE, 0, 0, &self.owed.to_be_bytes());
            self.owed = 0;
        }
    }

    /// The next piece of the answer's body, its room given back.
    fn take(&mut self, out: &mut Vec<u8>) -> Option<Vec<u8>> {
        let piece = self.s.data.pop_front()?;
        let n = u32::try_from(piece.len()).unwrap_or(0);
        self.give_back(n, out);
        self.s.owed += n;
        if self.s.owed >= STREAM_WINDOW / 2 && self.s.open() {
            frame(out, WINDOW_UPDATE, 0, self.s.id, &self.s.owed.to_be_bytes());
            self.s.owed = 0;
        }
        Some(piece)
    }

    fn fail(&mut self, why: Why, out: &mut Vec<u8>) {
        if self.s.open() {
            self.s.failed = Some(why);
            frame(out, RST_STREAM, 0, self.s.id, &PROTOCOL_ERROR.to_be_bytes());
        }
    }

    /// A stream of this side's that a frame may still name.
    fn mine(&self, id: u32) -> bool {
        id % 2 == 1 && id < self.next_id
    }

    /// One frame from the server.
    fn on_frame(&mut self, kind: u8, flags: u8, id: u32, p: &[u8], out: &mut Vec<u8>) -> Result<(), Broken> {
        if !self.settled && (kind != SETTINGS || flags & ACK != 0) {
            return Err(Broken::Framing);
        }
        if self.block.as_ref().is_some_and(|b| kind != CONTINUATION || b.stream != id) {
            return Err(Broken::Framing);
        }
        self.idle += 1;
        if self.idle > MOST_IDLE {
            return Err(Broken::TooMuch);
        }
        if id == self.s.id && id != 0 {
            self.s.touched = true;
        }
        match kind {
            DATA => self.on_data(flags, id, p, out)?,
            HEADERS => {
                if !self.mine(id) && !(id != 0 && id % 2 == 0 && id <= self.promised) {
                    return Err(Broken::Framing);
                }
                let mut b = unpad(flags, p)?;
                if flags & WITH_PRIORITY != 0 {
                    b = b.get(5..).ok_or(Broken::Framing)?;
                }
                let block = Block { stream: id, promised: None, ends: flags & END_STREAM != 0, bytes: b.to_vec(), pieces: 1 };
                self.on_block(block, flags, out)?;
            }
            PUSH_PROMISE => {
                // not asked for: it is read, since it changes the table, and its stream is refused
                let b = unpad(flags, p)?;
                let to = be32(b).ok_or(Broken::Framing)? & 0x7fff_ffff;
                if !self.mine(id) || to % 2 == 1 || to <= self.promised {
                    return Err(Broken::Framing);
                }
                self.promised = to;
                let block = Block { stream: id, promised: Some(to), ends: false, bytes: b[4..].to_vec(), pieces: 1 };
                self.on_block(block, flags, out)?;
            }
            CONTINUATION => {
                let mut b = self.block.take().ok_or(Broken::Framing)?;
                b.bytes.extend_from_slice(p);
                b.pieces += 1;
                self.on_block(b, flags, out)?;
            }
            PRIORITY if id == 0 || p.len() != 5 => return Err(Broken::Framing),
            RST_STREAM => {
                let code = be32(p).filter(|_| p.len() == 4).ok_or(Broken::Framing)?;
                if id == 0 || (id % 2 == 1 && !self.mine(id)) {
                    return Err(Broken::Framing);
                }
                if id == self.s.id && self.s.open() {
                    self.s.failed = Some(if code == REFUSED_STREAM { Why::Refused } else { Why::Peer(code) });
                }
            }
            SETTINGS => self.on_settings(flags, id, p, out)?,
            PING => {
                if id != 0 || p.len() != 8 {
                    return Err(Broken::Framing);
                }
                if flags & ACK == 0 {
                    frame(out, PING, ACK, 0, p);
                }
            }
            GOAWAY => {
                let (Some(last), Some(code)) = (be32(p), p.get(4..).and_then(be32)) else { return Err(Broken::Framing) };
                if id != 0 {
                    return Err(Broken::Framing);
                }
                let last = last & 0x7fff_ffff;
                self.gone = true;
                if self.s.open() && self.s.id > last {
                    self.s.failed = Some(if code == NO_ERROR { Why::Refused } else { Why::Peer(code) });
                }
            }
            WINDOW_UPDATE => {
                let more = i64::from(be32(p).filter(|_| p.len() == 4).ok_or(Broken::Framing)? & 0x7fff_ffff);
                if id == 0 {
                    self.window += more;
                    if more == 0 || self.window > TOP_WINDOW {
                        return Err(Broken::Framing);
                    }
                } else if id == self.s.id && self.s.open() {
                    self.s.window += more;
                    if more == 0 || self.s.window > TOP_WINDOW {
                        self.fail(Why::Malformed, out);
                    }
                } else if id % 2 == 1 && !self.mine(id) {
                    return Err(Broken::Framing);
                }
            }
            // a kind nobody knows is passed over
            _ => {}
        }
        Ok(())
    }

    fn on_data(&mut self, flags: u8, id: u32, p: &[u8], out: &mut Vec<u8>) -> Result<(), Broken> {
        // the padding counts in the windows too
        let whole = u32::try_from(p.len()).map_err(|_| Broken::Framing)?;
        self.held += whole;
        if self.held + self.owed > CONN_WINDOW {
            return Err(Broken::Framing);
        }
        let b = unpad(flags, p)?;
        if id == 0 || (id % 2 == 1 && !self.mine(id)) || (id % 2 == 0 && id > self.promised) {
            return Err(Broken::Framing);
        }
        let n = u32::try_from(b.len()).map_err(|_| Broken::Framing)?;
        if id != self.s.id || self.s.failed.is_some() {
            // of a request that is over: its room is given back
            self.give_back(whole, out);
            return Ok(());
        }
        if !self.s.answered || self.s.ended {
            return Err(Broken::Framing);
        }
        self.give_back(whole - n, out);
        if n > 0 {
            self.idle = 0;
            self.s.got += u64::from(n);
            if self.s.no_body {
                self.give_back(n, out);
            } else {
                self.s.data.push_back(b.to_vec());
            }
        }
        if !self.s.no_body && self.s.length.is_some_and(|l| self.s.got > l) {
            self.fail(Why::Malformed, out);
        } else if flags & END_STREAM != 0 {
            self.end(out);
        }
        Ok(())
    }

    /// The server has said all it had to say.
    fn end(&mut self, out: &mut Vec<u8>) {
        if !self.s.no_body && self.s.length.is_some_and(|l| self.s.got != l) {
            self.fail(Why::Malformed, out);
        } else if self.s.failed.is_none() {
            self.s.ended = true;
        }
    }

    fn on_block(&mut self, b: Block, flags: u8, out: &mut Vec<u8>) -> Result<(), Broken> {
        if b.bytes.len() > MOST_BLOCK || b.pieces > MOST_PIECES {
            return Err(Broken::TooMuch);
        }
        if flags & END_HEADERS == 0 {
            self.block = Some(b);
            return Ok(());
        }
        let fields = self.decoder.head(&b.bytes).map_err(|e| match e {
            Bad::Coding => Broken::Framing,
            Bad::Size => Broken::TooMuch,
        })?;
        if let Some(to) = b.promised {
            frame(out, RST_STREAM, 0, to, &REFUSED_STREAM.to_be_bytes());
            return Ok(());
        }
        if b.stream != self.s.id || self.s.failed.is_some() {
            return Ok(());
        }
        if self.s.ended {
            return Err(Broken::Framing);
        }
        let r = if self.s.answered { self.on_trailers(fields, b.ends) } else { self.on_head(fields, b.ends) };
        match r {
            Err(why) => self.fail(why, out),
            Ok(()) if b.ends => self.end(out),
            Ok(()) => {}
        }
        Ok(())
    }

    /// The rules nghttp2 holds an answer's head to: the status first and once; no header of HTTP/1's connection; one
    /// length, a number; names in small letters. A field whose name or value has a character no header may have is
    /// dropped, so nothing in it can be read as another header.
    fn on_head(&mut self, fields: Vec<Field>, ends: bool) -> Result<(), Why> {
        let mut it = fields.into_iter();
        let status = match it.next() {
            Some((n, v)) if n == b":status" => {
                if v.len() != 3 {
                    return Err(Why::Malformed);
                }
                number(&v).and_then(|s| i64::try_from(s).ok()).filter(|s| *s >= 100 && *s != 101).ok_or(Why::Malformed)?
            }
            Some((n, _)) if n.first() == Some(&b':') => return Err(Why::Malformed),
            _ => return Err(Why::NoStatus),
        };
        let early = status < 200;
        let mut length = None;
        let mut kept = Vec::new();
        for (n, v) in it {
            if n.first() == Some(&b':') || n.iter().any(u8::is_ascii_uppercase) {
                return Err(Why::Malformed);
            }
            match n.as_slice() {
                b"connection" | b"keep-alive" | b"proxy-connection" | b"transfer-encoding" | b"upgrade" => return Err(Why::Malformed),
                b"te" if !v.eq_ignore_ascii_case(b"trailers") => return Err(Why::Malformed),
                b"content-length" => {
                    let l = number(&v).ok_or(Why::Malformed)?;
                    if length.is_some() || early || (status == 204 && l != 0) {
                        return Err(Why::Malformed);
                    }
                    length = Some(l);
                    if status == 204 {
                        continue;
                    }
                }
                _ => {}
            }
            if !n.is_empty() && n.iter().all(|c| token(*c)) && v.iter().all(|c| *c == b'\t' || (*c >= b' ' && *c != 0x7f)) {
                kept.push((n, v));
            }
        }
        if early && ends {
            return Err(Why::Malformed);
        }
        self.idle = 0;
        if !early {
            self.s.answered = true;
            self.s.length = length;
            self.s.no_body |= status == 204 || status == 304;
        } else if self.s.heads.len() > 100 {
            return Err(Why::Malformed);
        }
        self.s.heads.push_back(Head { status, fields: kept });
        Ok(())
    }

    fn on_trailers(&mut self, fields: Vec<Field>, ends: bool) -> Result<(), Why> {
        if !ends || fields.iter().any(|(n, _)| n.first() == Some(&b':') || n.iter().any(u8::is_ascii_uppercase)) {
            return Err(Why::Malformed);
        }
        self.s.trailers = fields
            .into_iter()
            .filter(|(n, v)| !n.is_empty() && n.iter().all(|c| token(*c)) && v.iter().all(|c| *c == b'\t' || (*c >= b' ' && *c != 0x7f)))
            .collect();
        Ok(())
    }

    fn on_settings(&mut self, flags: u8, id: u32, p: &[u8], out: &mut Vec<u8>) -> Result<(), Broken> {
        if id != 0 || p.len() % 6 != 0 || (flags & ACK != 0 && !p.is_empty()) {
            return Err(Broken::Framing);
        }
        if flags & ACK != 0 {
            return Ok(());
        }
        self.settled = true;
        for one in p.chunks_exact(6) {
            let key = u16::from_be_bytes([one[0], one[1]]);
            let value = u32::from_be_bytes([one[2], one[3], one[4], one[5]]);
            match key {
                1 => self.say_table = true,
                2 if value > 1 => return Err(Broken::Framing),
                4 => {
                    let new = i64::from(value);
                    if new > TOP_WINDOW {
                        return Err(Broken::Framing);
                    }
                    self.s.window += new - self.first_window;
                    self.first_window = new;
                    if self.s.window > TOP_WINDOW {
                        return Err(Broken::Framing);
                    }
                }
                5 => {
                    self.max_frame = usize::try_from(value).ok().filter(|n| (FRAME..1 << 24).contains(n)).ok_or(Broken::Framing)?;
                }
                _ => {}
            }
        }
        frame(out, SETTINGS, ACK, 0, &[]);
        Ok(())
    }
}

// ---- the same over a connection ----------------------------------------------------------------------------------------------

/// Why an exchange has no answer.
pub enum Stop {
    /// the server never read the request: it may be sent again on another connection
    Again,
    /// the server wants this request in HTTP/1.1
    Old,
    Fail(Fail),
}

impl From<Fail> for Stop {
    fn from(f: Fail) -> Stop {
        Stop::Fail(f)
    }
}

fn receiving() -> Fail {
    curl("Failure when receiving data from the peer")
}
fn framing() -> Fail {
    curl("Error in the HTTP2 framing layer")
}

/// What came of looking for a frame.
#[derive(PartialEq)]
enum Step {
    Did,
    /// no whole frame is here, and it was not to be waited for
    Nothing,
    End,
}

/// Reads one frame and answers it.
fn step(conn: &mut Conn, st: &mut State, clock: Clock, waiting: bool) -> Result<Step, Fail> {
    loop {
        let have = conn.unread();
        if let Some(h) = have.first_chunk::<9>() {
            let len = usize::from(h[0]) << 16 | usize::from(h[1]) << 8 | usize::from(h[2]);
            if len > FRAME {
                return Err(leave(conn, st, framing()));
            }
            if have.len() >= 9 + len {
                let id = u32::from_be_bytes([h[5], h[6], h[7], h[8]]) & 0x7fff_ffff;
                let mut out = Vec::new();
                let r = st.on_frame(h[3], h[4], id, &have[9..9 + len], &mut out);
                conn.used(9 + len);
                if let Err(b) = r {
                    return Err(leave(conn, st, if b == Broken::Framing { framing() } else { receiving() }));
                }
                if !out.is_empty() {
                    conn.send(&out, clock)?;
                }
                return Ok(Step::Did);
            }
        }
        let n = if waiting { Some(conn.fill(clock)?) } else { conn.fill_now()? };
        match n {
            None => return Ok(Step::Nothing),
            Some(0) => return Ok(Step::End),
            Some(_) => {}
        }
    }
}

/// Tells the server why this side leaves, if that can be told at once, and answers the reason.
fn leave(conn: &mut Conn, st: &State, why: Fail) -> Fail {
    let mut out = Vec::new();
    let mut p = st.promised.to_be_bytes().to_vec();
    p.extend_from_slice(&PROTOCOL_ERROR.to_be_bytes());
    frame(&mut out, GOAWAY, 0, 0, &p);
    let _ = conn.send(&out, Clock::soon());
    why
}

/// Reads what has come, without waiting: false when the server has closed the connection.
fn catch_up(conn: &mut Conn, st: &mut State, clock: Clock) -> Result<bool, Fail> {
    loop {
        match step(conn, st, clock, false)? {
            Step::Did => {}
            Step::Nothing => return Ok(true),
            Step::End => return Ok(false),
        }
    }
}

/// The connection ended while an answer was awaited.
fn ended(st: &State) -> Fail {
    if st.s.got > 0 {
        curl("Transferred a partial file")
    } else if st.settled {
        framing()
    } else {
        receiving()
    }
}

fn failure(why: Why) -> Stop {
    match why {
        Why::Refused => Stop::Again,
        Why::Peer(HTTP_1_1_REQUIRED) => Stop::Old,
        Why::NoStatus => Stop::Fail(curl("Weird server reply")),
        Why::Malformed | Why::Peer(_) => Stop::Fail(curl("Stream error in the HTTP/2 framing layer")),
    }
}

/// An HTTP/1.1 request, as client.rs writes it, in HTTP/2's fields, by the rules of libcurl's Curl_http_req_to_h2: the
/// line and the Host as the four pseudo-headers, names in small letters, what belongs to HTTP/1's connection left out,
/// and of TE only "trailers". Answers where its body begins.
fn translated(req: &[u8]) -> (Vec<Field>, usize) {
    let end = req.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(req.len());
    let mut lines = req[..end].split(|c| *c == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l));
    let mut first = lines.next().unwrap_or(b"").split(|c| *c == b' ');
    let method = first.next().unwrap_or(b"").to_vec();
    let path = first.next().unwrap_or(b"/").to_vec();
    let mut authority = None;
    let mut rest: Vec<Field> = Vec::new();
    for l in lines {
        let Some(colon) = l.iter().position(|c| *c == b':') else { continue };
        let name = l[..colon].trim_ascii().to_ascii_lowercase();
        let value = l[colon + 1..].trim_ascii();
        match name.as_slice() {
            b"host" => authority = authority.or_else(|| Some(value.to_vec())),
            b"upgrade" | b"connection" | b"keep-alive" | b"proxy-connection" | b"transfer-encoding" => {}
            b"te" => {
                let said = value.split(|c| *c == b',').any(|t| t.split(|c| *c == b';').next().is_some_and(|t| t.trim_ascii().eq_ignore_ascii_case(b"trailers")));
                if said {
                    rest.push((name, b"trailers".to_vec()));
                }
            }
            _ => rest.push((name, value.to_vec())),
        }
    }
    let mut fields = vec![(b":method".to_vec(), method), (b":scheme".to_vec(), b"https".to_vec())];
    if let Some(a) = authority {
        fields.push((b":authority".to_vec(), a));
    }
    fields.push((b":path".to_vec(), path));
    fields.append(&mut rest);
    (fields, (end + 4).min(req.len()))
}

/// Opens HTTP/2 on a new connection.
pub fn open(conn: &mut Conn, clock: Clock) -> Result<Box<State>, Fail> {
    let mut out = Vec::new();
    let st = State::new(&mut out);
    conn.send(&out, clock)?;
    Ok(Box::new(st))
}

/// Sends a request and answers its head; `reused`: the connection has served before.
pub fn exchange(conn: &mut Conn, st: &mut State, req: &[u8], head_only: bool, reused: bool, clock: Clock, capture: bool) -> Result<Head, Stop> {
    // what the server said while nobody listened: it may have left
    if reused && (!matches!(catch_up(conn, st, clock), Ok(true)) || !st.usable()) {
        return Err(Stop::Again);
    }
    let (fields, at) = translated(req);
    let body = &req[at..];
    let mut out = Vec::new();
    st.request(&fields, body.is_empty(), head_only, &mut out);
    let mut sent = conn.send(&out, clock);
    let mut from = 0;
    while sent.is_ok() && from < body.len() && st.s.open() {
        out.clear();
        let n = st.body(&body[from..], &mut out);
        if n > 0 {
            from += n;
            sent = conn.send(&out, clock);
            if sent.is_ok() && !catch_up(conn, st, clock)? {
                break;
            }
        } else if step(conn, st, clock, true)? == Step::End {
            break;
        }
    }
    st.unsent = from < body.len();
    if let Err(e) = sent {
        // the server may have said why before it closed
        let _ = catch_up(conn, st, clock);
        if st.s.heads.is_empty() && st.s.failed.is_none() {
            return Err(if reused && !st.s.touched { Stop::Again } else { Stop::Fail(e) });
        }
    }
    loop {
        while let Some(h) = st.s.heads.pop_front() {
            if capture {
                let mut text = format!("HTTP/2 {} \r\n", h.status).into_bytes();
                write_fields(&mut text, &h.fields);
                text.extend_from_slice(b"\r\n");
                last_headers_push(&text);
            }
            if h.status >= 200 {
                return Ok(h);
            }
        }
        if let Some(why) = st.s.failed {
            return Err(failure(why));
        }
        if step(conn, st, clock, true)? == Step::End {
            return Err(if reused && !st.s.touched { Stop::Again } else { Stop::Fail(ended(st)) });
        }
    }
}

fn write_fields(text: &mut Vec<u8>, fields: &[Field]) {
    for (n, v) in fields {
        text.extend_from_slice(n);
        text.extend_from_slice(b": ");
        text.extend_from_slice(v);
        text.extend_from_slice(b"\r\n");
    }
}

/// Reads the answer's body into `sink`; true when the connection can take another request.
pub fn body(conn: &mut Conn, st: &mut State, clock: Clock, capture: bool, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<bool, Fail> {
    loop {
        let mut out = Vec::new();
        while let Some(piece) = st.take(&mut out) {
            if !sink(&piece) {
                return Err(Fail::Sink);
            }
        }
        if !out.is_empty() {
            conn.send(&out, clock)?;
        }
        if st.s.ended {
            if std::mem::take(&mut st.unsent) {
                out.clear();
                frame(&mut out, RST_STREAM, 0, st.s.id, &CANCEL.to_be_bytes());
                conn.send(&out, clock)?;
            }
            if capture && !st.s.trailers.is_empty() {
                let mut text = Vec::new();
                write_fields(&mut text, &st.s.trailers);
                last_headers_push(&text);
            }
            return Ok(st.usable());
        }
        match st.s.failed {
            None => {}
            Some(_) if st.s.no_body => return Ok(false),
            Some(Why::Refused) => return Err(receiving()),
            Some(Why::Peer(NO_ERROR)) => return Err(curl("Transferred a partial file")),
            Some(_) => return Err(curl("Stream error in the HTTP/2 framing layer")),
        }
        if step(conn, st, clock, true)? == Step::End {
            return Err(ended(st));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(frames: &[(u8, u8, u32, Vec<u8>)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (k, f, id, p) in frames {
            frame(&mut out, *k, *f, *id, p);
        }
        out
    }

    /// Every whole frame of `wire`, as `step` would cut them.
    fn feed(st: &mut State, mut wire: &[u8]) -> Result<(), Broken> {
        while let Some(h) = wire.first_chunk::<9>() {
            let len = usize::from(h[0]) << 16 | usize::from(h[1]) << 8 | usize::from(h[2]);
            if len > FRAME {
                return Err(Broken::Framing);
            }
            let Some(p) = wire.get(9..9 + len) else { return Ok(()) };
            let id = u32::from_be_bytes([h[5], h[6], h[7], h[8]]) & 0x7fff_ffff;
            let mut out = Vec::new();
            st.on_frame(h[3], h[4], id, p, &mut out)?;
            assert!(out.len() < 64, "one frame asks for a few bytes at most");
            assert!(st.held + st.owed <= CONN_WINDOW);
            wire = &wire[9 + len..];
        }
        Ok(())
    }

    fn asked() -> State {
        let mut out = Vec::new();
        let mut st = State::new(&mut out);
        st.request(&[(b":method".to_vec(), b"GET".to_vec())], true, false, &mut out);
        st
    }

    #[test]
    fn a_translated_request() {
        let (f, at) = translated(b"POST /a?b HTTP/1.1\r\nHost: h:1\r\nX-A:  v \r\nConnection: close\r\nTE: gzip;q=1, trailers\r\n\r\nbody");
        let text: Vec<String> = f.iter().map(|(n, v)| format!("{}={}", String::from_utf8_lossy(n), String::from_utf8_lossy(v))).collect();
        assert_eq!(text.join("|"), ":method=POST|:scheme=https|:authority=h:1|:path=/a?b|x-a=v|te=trailers");
        assert_eq!(at, 86);
    }

    #[test]
    fn the_windows_are_given_back() {
        let mut st = asked();
        let mut wire = bytes(&[(SETTINGS, 0, 0, vec![]), (HEADERS, END_HEADERS, 1, vec![0x88])]);
        feed(&mut st, &wire).unwrap();
        // 20 MiB, read as they come: both windows are given back on the way
        let (mut conn, mut stream) = (0u32, 0u32);
        for _ in 0..1280 {
            wire = bytes(&[(DATA, 0, 1, vec![b'x'; FRAME])]);
            feed(&mut st, &wire).unwrap();
            let mut out = Vec::new();
            assert_eq!(st.take(&mut out).map(|p| p.len()), Some(FRAME));
            for w in out.chunks(13) {
                let n = u32::from_be_bytes([w[9], w[10], w[11], w[12]]);
                if w[8] == 0 { conn += n } else { stream += n }
            }
        }
        assert_eq!((conn, stream), (16 << 20, 20 << 20));
        // not read, they are refused once the connection's window is full
        let mut n = 0;
        while feed(&mut st, &wire).is_ok() {
            n += 1;
            assert!(n <= 1024);
        }
        assert_eq!(n, 768);
    }

    #[test]
    fn a_flood_ends() {
        let mut st = asked();
        feed(&mut st, &bytes(&[(SETTINGS, 0, 0, vec![])])).unwrap();
        let ping = bytes(&[(PING, 0, 0, vec![0; 8])]);
        let n = (0..100_000).take_while(|_| feed(&mut st, &ping).is_ok()).count();
        assert_eq!(n, usize::try_from(MOST_IDLE).unwrap() - 1);
    }

    /// A good conversation with one to eight bytes changed, cut or doubled: whatever comes, no panic, no unbounded
    /// memory, and an answer or a refusal.
    #[test]
    fn damaged_conversations() {
        let head = [0x88, 0x40, 3, b'x', b'-', b'a', 1, b'b', 0x0f, 0x0d, 1, b'6', 0x00, 0x82, 0xf1, 0xe3, 0x01, b'v'];
        let good = bytes(&[
            (SETTINGS, 0, 0, vec![0, 4, 0, 1, 0, 0, 0, 5, 0, 0, 0x40, 0]),
            (SETTINGS, ACK, 0, vec![]),
            (WINDOW_UPDATE, 0, 0, vec![0, 1, 0, 0]),
            (HEADERS, END_HEADERS, 1, vec![0x08, 3, b'1', b'0', b'3']),
            (HEADERS, 0, 1, head[..7].to_vec()),
            (CONTINUATION, END_HEADERS, 1, head[7..].to_vec()),
            (PUSH_PROMISE, END_HEADERS, 1, vec![0, 0, 0, 2, 0x82, 0xbe]),
            (DATA, PADDED, 1, vec![2, b'a', b'b', b'c', 0, 0]),
            (PING, 0, 0, vec![7; 8]),
            (DATA, 0, 1, b"def".to_vec()),
            (HEADERS, END_HEADERS | END_STREAM, 1, vec![0xbe]),
            (GOAWAY, 0, 0, vec![0, 0, 0, 1, 0, 0, 0, 0]),
        ]);
        let mut st = asked();
        feed(&mut st, &good).unwrap();
        assert!(st.s.ended && st.s.failed.is_none() && st.gone);
        assert_eq!((st.s.heads.len(), st.s.data.make_contiguous().concat(), st.s.trailers.len()), (2, b"abcdef".to_vec(), 1));

        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed >> 33).unwrap() % n
        };
        let mut seen = [0usize; 4];
        for _ in 0..400_000 {
            let mut w = good.clone();
            for _ in 0..=rnd(8) {
                let i = rnd(w.len());
                match rnd(6) {
                    0 => w.truncate(i.max(1)),
                    1 => {
                        w.remove(i);
                    }
                    2 => w.insert(i, u8::try_from(rnd(256)).unwrap()),
                    3 => {
                        let piece = w[i..(i + 1 + rnd(40)).min(w.len())].to_vec();
                        let to = rnd(w.len());
                        w.splice(to..to, piece);
                    }
                    4 => w[i] ^= 1 << rnd(8),
                    _ => w[i] = u8::try_from(rnd(256)).unwrap(),
                }
                if w.is_empty() {
                    w.push(0);
                }
            }
            let mut st = asked();
            let r = feed(&mut st, &w);
            seen[if r.is_err() { 0 } else if st.s.failed.is_some() { 1 } else if st.s.ended { 2 } else { 3 }] += 1;
        }
        // the damage reaches all four endings, so the runs are not all refused at the first frame
        assert!(seen.iter().all(|n| *n > 3000), "{seen:?}");
    }
}
