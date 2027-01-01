# What each reader of outside bytes takes, at most

Whoever is at the other end of a connection chooses the bytes, the lengths they declare and the pace. Each reader below
has a limit of its own, set in the engine: past it the reader refuses, before it waits for the bytes or keeps them.
`base/test/security/read_bound_narrated.haro` reads this table and checks every limit against the source named beside it,
so a limit changed there and not here fails that guard. RADAR-READBOUND-01, 2026-12-31.

| Reader | At most | Source | The line that sets it | Shown by |
|---|---|---|---|---|
| Web client: the body, once inflated | 4 MB | `engine/rust/http/src/http.rs` | `const BODY_CAP: usize = 4 * 1024 * 1024;` | client.rs `a_plain_answer_stops_at_the_limit_too` |
| Web client: the body, several requests at once | 2 MB each | `engine/rust/http/src/http.rs` | `const PARALLEL_BODY_CAP: usize = 2 * 1024 * 1024;` | the same path |
| Web client: heads, interim answers, trailers | 300 KB a request | `engine/rust/http/src/client.rs` | `const MOST_HEAD: usize = 300 * 1024;` | client.rs `a_head_without_end_is_given_up` and three more |
| Web client: the line of a chunk's size | 16 KB | `engine/rust/http/src/client.rs` | `const MOST_CHUNK_LINE: usize = 16 * 1024;` | client.rs `a_chunk_size_without_end_is_given_up` |
| Web client: an HTTP/2 header block | 300 KB | `engine/rust/http/src/h2.rs` | `const MOST_BLOCK: usize = 300 * 1024;` | http_h2.haro |
| Web client of the reactor: the body, once inflated | 4 MB | `engine/rust/reactor/src/reactor.rs` | `const CURL_OUT_CAP: usize = 4 * 1024 * 1024;` | read_bound_narrated.haro, scene 2 |
| Web client of the pool: the body, once inflated | 16 MB | `engine/rust/pool/src/http.rs` | `const MOST_BODY: usize = 16 * 1024 * 1024;` | http.rs `a_small_body_that_inflates_past_the_limit_is_refused` and four more |
| Web client of the pool: heads and trailers | 64 KB each | `engine/rust/pool/src/http.rs` | `const MAX_HEAD: usize = 64 * 1024;` | http.rs `a_trailer_without_end_stops` |
| Web client of the pool: the whole request | 2 minutes | `engine/rust/pool/src/http.rs` | `const WHOLE_TIME: Duration = Duration::from_secs(120);` | http.rs `a_server_that_never_answers_is_left` |
| Web server: the head of a request | 64 KB | `engine/rust/reactor/src/framing.rs` | `const MOST_HEAD: usize = 64 * 1024;` | reactor.rs `a_head_without_end_is_turned_away` |
| Web server and cluster: a request or a frame, whole | 8 MB | `engine/rust/reactor/src/server.rs` | `const SRV_MAX_INBOX: usize = 8 * 1024 * 1024;` | reactor.rs `a_request_that_declares_too_much_is_turned_away_at_once`, `a_frame_that_declares_too_much_is_turned_away_at_once` |
| Any listener or channel: events nobody has taken | about 8 MB a connection, then the sender waits | `engine/rust/reactor/src/server.rs` | `self.waiting.load(Ordering::Acquire) > SRV_MAX_INBOX` | reactor.rs `what_nobody_reads_is_not_taken_without_end` |
| The same, over all the connections of one listener | about 64 MB, then every sender waits | `engine/rust/reactor/src/server.rs` | `const SRV_MOST_WAITING: usize = 64 * 1024 * 1024;` | server.rs `what_waits_is_counted_over_all_the_connections` |
| One request over TLS (TlsRequest) | 8 MB | `engine/rust/reactor/src/tls.rs` | `const MOST_ANSWER: usize = 8 * 1024 * 1024;` | read by eye |
| One request over TCP (SubmitTcp) | 16 MB | `engine/rust/reactor/src/reactor.rs` | `const TCP_MOST: usize = 16 * 1024 * 1024;` | reactor.rs `an_answer_over_tcp_without_end_stops_at_the_limit` |
| TCP client: one receive | 64 KB | `engine/rust/tcp/src/tcp.rs` | `const RECV_CAP: usize = 64 * 1024;` | tcp_guard.haro |
| WebSocket: a message, its pieces together, once inflated | 16 MB, or what the program sets | `engine/rust/ws/src/ws.rs` | `pub const DEFAULT_MAX_MESSAGE: u64 = 16 * 1024 * 1024;` | ws_guard.haro |
| WebSocket: the handshake | 16 KB | `engine/rust/ws/src/ws.rs` | `const MAX_HANDSHAKE: usize = 16 * 1024;` | ws_guard.haro |
| WebSocket: a receive kept busy by frames that make no message | its own wait, 50 ms at least | `engine/rust/ws/src/ws.rs` | `const MOST_HOLD_MS: i64 = 50;` | ws.rs `pings_without_end_do_not_hold_the_caller`, `a_frame_that_trickles_does_not_hold_the_caller` |
| WebSocket: a send to a peer that reads nothing | 30 seconds without progress | `engine/rust/ws/src/ws.rs` | `const STALL: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });` | ws.rs `a_peer_that_reads_nothing_is_let_go` |
| A picture file: the dots it declares | 200 million, the largest a telephone takes | `engine/rust/image/src/image.rs` | `pub(crate) const MOST_DOTS: u64 = 200_000_000;` | tests.rs `a_header_that_declares_too_many_dots_is_refused_at_once` |
| A picture file: what its data opens into | 64 MB and 48 bytes a declared dot, for all the decoder's steps | `engine/rust/image/src/image.rs` | `Budget::of((64 << 20) + dots * 4 * 12` | tests.rs `a_picture_of_one_dot_does_not_open_into_400_mb` |
| A picture the graphics library reads: the dots it declares | 200 million | `engine/rust/gpu/src/render_cpu.rs` | `const MOST_DOTS: u64 = 200_000_000;` | render_cpu.rs `a_header_that_declares_too_many_dots_is_refused_at_once` |
| A picture the graphics library reads: what its data opens into | 64 MB and 48 bytes a declared dot, for all the decoder's steps | `engine/rust/gpu/src/render_cpu.rs` | `Budget::of((64 << 20) + dots * 4 * 12` | render_cpu.rs `a_picture_of_one_dot_does_not_open_into_400_mb` |
| A picture the text reader reads: the dots it declares | 200 million | `engine/rust/neural/src/part_f2/image.rs` | `const MOST_DOTS: u64 = 200_000_000;` | image.rs `a_header_that_declares_too_many_dots_is_refused_at_once` |
| A picture the text reader reads: what its data opens into | 64 MB and 48 bytes a declared dot, for all the decoder's steps | `engine/rust/neural/src/part_f2/image.rs` | `Budget::of((64 << 20) + dots * 4 * 12` | image.rs `a_picture_of_one_dot_does_not_open_into_400_mb` |

A web server also turns away a request whose length is unsure: Content-Length given twice with two values, or not a plain
number, or a body in chunks, which it does not read. A proxy in front of it could count such a request otherwise, and one
of them would take a body for the next request. `framing.rs` `next_waits_answers_or_refuses` and scene 3 of the guard.

**What has no limit of its own:** the number of connections a listener accepts, the requests that have begun and not ended
over all of them together (8 MB is for each connection), and the time a request may take to arrive. A WebSocket peer that reads very
slowly, but reads, can hold a send longer than 30 seconds.
A public server stands behind a proxy that sets both, or sets `ServerSetInbox` and closes what stays silent.

A picture of 200 million dots still asks 800 MB for its pixels, and more while it is decoded: a program that takes
pictures from strangers on a small machine looks at the size of the file and of the picture first.
