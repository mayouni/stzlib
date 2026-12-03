# U4 -- an input-output group: stz_tcp, blocking TCP, in Rust on haro.exe

The fifth unit of the stzlib-rust desk (COMPASS-RUSTMOVE-01 (b)): one group of the engine's input-output part, which
the October proof of concept could not reach. stz_tcp is a blocking TCP client and server: 244 production lines of
Zig over Zig's std.net, a 119-line bridge, 8 registered names, two kinds of object passed by handle, one process-wide
error text the library reads, and one native that takes two forms.

Read at stzlib **9f08c4dec**; runtime haro.exe from haro main 6152918; rustc 1.99.1.

## The guard

`guard/tcp_guard.haro`, 48 assertions, committed (1d140f987) before either library ran. Both ends run in one
process on 127.0.0.1: nothing leaves the machine and no name is resolved. It asks what the library reads: a round
trip both ways, recv answering at most what it asks, 60,000 bytes in pieces of at most 64 KB, the end of the stream,
accept with a timeout ("accept timed out"), the error texts stzTcpClient.ring and stzTcpServer.ring test, and in
child processes the handles and the input rule.

## The two columns

| measure | Zig | Rust |
|---|---|---|
| source | `tcp.zig` 244 production lines; its bridge 119; `dns.zig` 169 (a name cache) | `tcp.rs` 160 code lines over std::net; `poll.rs` 44 (the system's poll, which std lacks); `native.rs` 15; `seam.decl` 8 lines |
| the frozen guard on haro.exe | **38 of 48** | **48 of 48, on the first run** |
| registered names | 8 | 8, identical and in the same order (seam gate PASS); 7 generated, `accept` written by hand and registered through seam.decl |
| library bytes | 767,488 (ReleaseSafe, as shipped); 753,664 (x86-64-v2) | 307,200 |
| bench, both x86-64-v2, 5 rounds alternated | sections summed: 530 ms | **531 ms, 1.002 of Zig**; round trip 0.993, connect-accept-close 1.052, 60 KB transfer 1.078, the cheapest call 0.963; control 0.959; every check equal |
| unsafe code in the group | -- | 8 sites in 234 code lines: the two poll calls and their declarations, and the seam's exports; none in `tcp.rs` |

**The first bench found two costs, both fixed before the numbers above.** Each Rust recv allocated and zeroed a
64 KB buffer (the 60 KB transfer ran at 1.94 of Zig) where the Zig bridge reuses one static buffer; recv now keeps one
buffer per thread. And the seam stored even an empty text answer in thread-local storage (the cheapest call ran at
1.25); an empty text now needs no storage. The first run is kept, `bench/results/tcp-u4-x86-64-v2-first.txt`. One
later run measured the machine instead: after ten runs of a thousand connections, 12,000 sockets were waiting to
close and connections took up to 68 s on both libraries; the section now makes 200.

## What the Zig library does with the 10 cases it fails

| case | Zig | Rust |
|---|---|---|
| **a second listen on 127.0.0.1 on a port already listening** | **succeeds** and answers a handle | 0, "listen bind failed: AddressInUse" |
| send on a server's handle where a connection is wanted | reads the server as a connection and answers -1 | refused: a handle to another kind of object |
| connect to port 70000 or -1; recv of -1 bytes; accept with a timeout of -5 ms | **stops the host** (exit code 3) | refused |
| listen on port 40000.5 | listens on port 40000 | refused |
| accept(server, 100, 2) | ignores the third argument | refused: takes 1 or 2 arguments |
| send(connection, 42) | sends nothing and answers 0 | refused: a number where a text is wanted |

Both agree on the contract the library relies on: the error texts word for word ("connect failed:
ConnectionRefused", "empty host", "listen parse failed: InvalidIPAddressFormat", "accept timed out", an empty text
after a success), and the null handle 0 as "no connection" (-1 and "null handle").

## Findings

- **TCP-REUSEADDR-01**: tcp.zig listens with `reuse_address = true`, which sets SO_REUSEADDR. On Windows that lets a
  second socket bind a port another socket is listening on, so a second server -- of this process or of another --
  can share the port and take its connections. Measured: a second listen on a port in use succeeds. The Rust twin does
  not set it, as Rust's std does not on Windows (on Unix it does, where it means only the reuse of a port in
  TIME_WAIT). For stzlib-security, through Central: base/network has no desk in SCOPES.md.
- **A handle of the wrong kind is read without a check** in the Zig column: a server read as a connection. In this case
  it answered -1; it reads memory of another layout, so the answer is not guaranteed.
- **The input rule**: four out-of-range numbers stop the host (SUBSTRATE-INPUT-01).

## Differences from the Zig column, recorded

- Names are resolved without tcp.zig's DNS cache (`dns.zig`): the same answer, asked of the system each time. No guard
  case resolves a name; the cache is a cost, not a behaviour.
- A cause is named in Zig's words by a table of 12 error kinds; a kind outside the table is named by Rust's word for it.
- Closing a closed connection's handle releases nothing in Rust; the Zig bridge raises "This TCP client was
  destroyed" (getHandleOrRaise). No guard case does it.
- The SO_REUSEADDR difference above.

## How to run it again

```
STZ_RUST_TARGET=<folder> haro tools/build.haro stz_tcp
python <haro>/engine/build_engine.py --dst=<folder> --ref=9f08c4dec --build stz_tcp
cd guard;  STZ_TCP_DLL=<library> haro tcp_guard.haro
cd tools;  STZ_ZIG_DLL=<zig library> STZ_RUST_DLL=<rust library> haro seam_gate.haro
cd bench;  STZ_BENCH=tcp_bench.haro STZ_DLL_A=<zig> STZ_DLL_B=<rust> STZ_ROUNDS=5 haro run_bench.haro
```
