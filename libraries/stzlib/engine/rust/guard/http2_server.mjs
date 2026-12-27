// http2_server.mjs -- the servers http_h2.haro asks, and the program that runs it.
//
//   node http2_server.mjs <haro> http_h2.haro        (STZ_HTTP_DLL names the library under test, STZ_OPENSSL openssl)
//
// It makes a certificate for 127.0.0.1 in a fresh folder, starts the servers on ports of the loopback, runs the guard
// with STZ_H2_PORTS="name=port,...", removes the folder and ends with the guard's code.
//
// `good`, `small` and `one` are Node's own HTTP/2 server, which is nghttp2: an implementation of the protocol that
// neither library under test shares. Every other port is a server that speaks the frames written below, byte by byte,
// one case to a port: what a broken or hostile server can send.
import http2 from 'node:http2';
import https from 'node:https';
import tls from 'node:tls';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { spawnSync, spawn } from 'node:child_process';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'stz_h2_'));
const certFile = path.join(dir, 'cert.pem'), keyFile = path.join(dir, 'key.pem');
const made = spawnSync(process.env.STZ_OPENSSL || 'openssl', ['req', '-x509', '-newkey', 'ec', '-pkeyopt',
  'ec_paramgen_curve:P-256', '-nodes', '-keyout', keyFile, '-out', certFile, '-days', '2', '-subj', '/CN=localhost',
  '-addext', 'subjectAltName=IP:127.0.0.1,DNS:localhost'], { stdio: 'ignore' });
if (made.status !== 0) { console.log('SERVER CANNOT RUN: openssl made no certificate'); process.exit(1); }
const pair = { cert: fs.readFileSync(certFile), key: fs.readFileSync(keyFile) };
fs.rmSync(dir, { recursive: true, force: true });

// ---- the good servers ------------------------------------------------------------------------------------------------
let sessions = 0;
const seen = new Map();
const times = (k) => { const n = (seen.get(k) || 0) + 1; seen.set(k, n); return n; };

function answer(req, res) {
  const h2 = req.httpVersion === '2.0';
  const p = req.url;
  const text = (s, code = 200, h = {}) => { res.writeHead(code, { 'content-type': 'text/plain', ...h }); res.end(s); };
  if (p === '/') return text('ok');
  if (p === '/version') return text(req.httpVersion);
  if (p === '/session') return text(String(h2 ? req.stream.session.stzNo : 0));
  if (p.startsWith('/echo')) {
    const parts = [];
    req.on('data', (d) => parts.push(d));
    req.on('end', () => {
      const lines = [];
      for (let i = 0; i < req.rawHeaders.length; i += 2) lines.push(req.rawHeaders[i] + ': ' + req.rawHeaders[i + 1]);
      text(lines.join('\n') + '\n\n' + Buffer.concat(parts).toString('latin1'));
    });
    return;
  }
  if (p === '/upload') {
    let n = 0, sum = 0;
    req.on('data', (d) => { n += d.length; for (const b of d) sum = (sum * 31 + b) % 1000003; });
    req.on('end', () => text(n + ':' + sum));
    return;
  }
  if (p.startsWith('/big/')) { res.writeHead(200, {}); res.end(Buffer.alloc(Number(p.slice(5)), 120)); return; }
  if (p.startsWith('/status/')) return text('s', Number(p.slice(8)));
  if (p === '/204') { res.writeHead(204); return res.end(); }
  if (p === '/to-root') return text('moved', 302, { location: '/' });
  if (p === '/see-echo') return text('moved', 303, { location: '/echo' });
  if (p === '/again') return text('moved', 307, { location: '/echo' });
  if (p === '/loop') return text('moved', 302, { location: '/loop' });
  if (p === '/cookies') return text('c', 200, { 'set-cookie': ['a=1', 'b=2'] });
  if (p === '/gzip') { res.writeHead(200, { 'content-encoding': 'gzip' }); return res.end(zlib.gzipSync('x'.repeat(100000))); }
  if (p === '/early') { if (h2) res.writeEarlyHints({ link: '</a.css>; rel=preload' }); return text('late'); }
  if (p === '/trailers') { res.writeHead(200, {}); res.write('body'); if (h2) res.addTrailers({ 'x-sum': '42' }); return res.end(); }
  if (p === '/many') { const h = {}; for (let i = 0; i < 300; i++) h['x-n' + i] = 'v' + i; return text('many', 200, h); }
  if (p === '/long') return text('long', 200, { 'x-long': 'q'.repeat(40000) });
  if (p === '/slow') { setTimeout(() => { try { text('slow'); } catch { /* gone */ } }, 4000); return; }
  if (p.startsWith('/refuse-first/')) {
    if (times(p) === 1) return req.stream.close(http2.constants.NGHTTP2_REFUSED_STREAM);
    return text('taken');
  }
  if (p === '/refuse') return req.stream.close(http2.constants.NGHTTP2_REFUSED_STREAM);
  if (p === '/old') {
    if (h2) return req.stream.close(http2.constants.NGHTTP2_HTTP_1_1_REQUIRED);
    return text('over ' + req.httpVersion);
  }
  if (p === '/reset') return req.stream.close(http2.constants.NGHTTP2_INTERNAL_ERROR);
  if (p === '/leave') { const s = req.stream.session; text('bye'); return res.on('finish', () => s.close()); }
  if (p === '/no-body-wanted') { text('stop', 413); return setTimeout(() => { try { req.stream.close(0); } catch { /* gone */ } }, 20); }
  text('none', 404);
}
function good(settings) {
  const s = http2.createSecureServer({ ...pair, allowHTTP1: true, settings }, answer);
  s.on('session', (x) => { x.stzNo = ++sessions; x.on('error', () => {}); });
  s.on('stream', (x) => x.on('error', () => {}));
  return s;
}

// ---- frames by hand -----------------------------------------------------------------------------------------------------
const DATA = 0, HEADERS = 1, RST = 3, SETTINGS = 4, PUSH = 5, PING = 6, GOAWAY = 7, WINDOW = 8, CONT = 9;
const END_STREAM = 1, END_HEADERS = 4, PADDED = 8, PRIORITY = 32;
const frame = (type, flags, id, body = Buffer.alloc(0)) => {
  const h = Buffer.alloc(9);
  h.writeUIntBE(body.length, 0, 3); h[3] = type; h[4] = flags; h.writeUInt32BE(id, 5);
  return Buffer.concat([h, body]);
};
const u32 = (n) => { const b = Buffer.alloc(4); b.writeUInt32BE(n >>> 0); return b; };
const int = (first, bits, n) => {                       // an HPACK integer
  const top = (1 << bits) - 1;
  if (n < top) return Buffer.from([first | n]);
  const out = [first | top]; n -= top;
  while (n >= 128) { out.push((n & 127) | 128); n = Math.floor(n / 128); }
  out.push(n); return Buffer.from(out);
};
const str = (s) => { const b = Buffer.from(s, 'latin1'); return Buffer.concat([int(0, 7, b.length), b]); };
const field = (n, v) => Buffer.concat([Buffer.from([0]), str(n), str(v)]);      // literal, not kept
const kept = (n, v) => Buffer.concat([Buffer.from([0x40]), str(n), str(v)]);    // literal, kept in the table
const S200 = Buffer.from([0x88]);
const head = (flags, ...parts) => frame(HEADERS, flags | END_HEADERS, 1, Buffer.concat(parts));
const data = (s, flags = END_STREAM) => frame(DATA, flags, 1, Buffer.from(s));
const settings = frame(SETTINGS, 0, 0);
const ok = [head(0, S200), data('ok')];

const wrong = {
  // a server that is right in unusual ways: every one of these must be read
  padded: () => [settings, frame(HEADERS, END_HEADERS | PADDED | PRIORITY, 1, Buffer.concat([Buffer.from([3]), u32(0), Buffer.from([15]), S200, Buffer.alloc(3)])),
    frame(DATA, PADDED, 1, Buffer.concat([Buffer.from([4]), Buffer.from('pad'), Buffer.alloc(4)])), data('ded')],
  unknown: () => [frame(SETTINGS, 0, 0, Buffer.concat([Buffer.from([0x7f, 0x01]), u32(5)])), frame(0x55, 7, 0, Buffer.from('what')), frame(0x55, 7, 1, Buffer.from('what')), ...ok],
  pings: () => [settings, ...Array.from({ length: 500 }, () => frame(PING, 0, 0, Buffer.from('12345678'))), ...ok],
  pieces: () => { const h = Buffer.concat([S200, field('x-a', 'b')]); return [settings, frame(HEADERS, 0, 1, h.subarray(0, 3)), frame(CONT, 0, 1, h.subarray(3, 4)), frame(CONT, END_HEADERS, 1, h.subarray(4)), data('ok')]; },
  tiny: () => [settings, head(0, S200), ...[...'letters'].map((c) => data(c, 0)), data('', 0), data('')],
  huffman: () => [settings, head(0, S200, Buffer.from([0x00]), str('x-h'), Buffer.from([0x8c, 0xf1, 0xe3, 0xc2, 0xe5, 0xf2, 0x3a, 0x6b, 0xa0, 0xab, 0x90, 0xf4, 0xff])), data('ok')],
  resize: () => [settings, head(0, Buffer.from([0x20]), int(0x20, 5, 4096), S200, kept('x-k', 'v'), Buffer.from([0x80 | 62])), data('ok')],
  // answers that break a rule
  noanswer: () => null,
  notframes: () => [Buffer.from('HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok')],
  upper: () => [settings, head(0, S200, field('X-Upper', '1')), data('ok')],
  nostatus: () => [settings, head(0, field('x-a', '1')), data('ok')],
  twostatus: () => [settings, head(0, S200, S200), data('ok')],
  latestatus: () => [settings, head(0, field('x-a', '1'), S200), data('ok')],
  badstatus: () => [settings, head(0, field(':status', '2x0')), data('ok')],
  connection: () => [settings, head(0, S200, field('connection', 'close')), data('ok')],
  chunked: () => [settings, head(0, S200, field('transfer-encoding', 'chunked')), data('ok')],
  short: () => [settings, head(0, S200, field('content-length', '10')), data('ok')],
  over: () => [settings, head(0, S200, field('content-length', '1')), data('ok')],
  twolengths: () => [settings, head(0, S200, field('content-length', '2'), field('content-length', '3')), data('ok')],
  newline: () => [settings, head(0, S200, field('x-a', '1\r\nx-injected: yes'), field('x-b', '2')), data('ok')],
  badindex: () => [settings, head(0, S200, Buffer.from([0x80 | 100])), data('ok')],
  zeroindex: () => [settings, head(0, S200, Buffer.from([0x80])), data('ok')],
  hugeint: () => [settings, head(0, S200, Buffer.from([0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f])), data('ok')],
  badhuffman: () => [settings, head(0, S200, Buffer.from([0x00]), str('x-h'), Buffer.from([0x84, 0xff, 0xff, 0xff, 0xff])), data('ok')],
  bigtable: () => [settings, head(0, int(0x20, 5, 1 << 20), S200), data('ok')],
  bigframe: () => [settings, head(0, S200), frame(DATA, END_STREAM, 1, Buffer.alloc(16385, 120))],
  datafirst: () => [settings, data('ok')],
  datazero: () => [settings, head(0, S200), frame(DATA, 0, 0, Buffer.from('ok'))],
  zerowindow: () => [settings, frame(WINDOW, 0, 0, u32(0)), ...ok],
  overwindow: () => [settings, frame(WINDOW, 0, 0, u32(0x7fffffff)), ...ok],
  push: () => [settings, frame(PUSH, END_HEADERS, 1, Buffer.concat([u32(2), Buffer.from([0x82, 0x87, 0x84]), field(':authority', 'a')])), ...ok],
  badpad: () => [settings, head(0, S200), frame(DATA, PADDED | END_STREAM, 1, Buffer.from([200, 1, 2]))],
  mixed: () => [settings, frame(HEADERS, 0, 1, S200), data('ok')],
  badsettings: () => [frame(SETTINGS, 0, 0, Buffer.alloc(5)), ...ok],
  otherstream: () => [settings, frame(HEADERS, END_HEADERS, 7, S200), ...ok],
  cut: () => [settings, head(0, S200), data('half', 0), null],
  resetlate: () => [settings, head(0, S200), data('half', 0), frame(RST, 0, 1, u32(2))],
  resetzero: () => [settings, head(0, S200, field('content-length', '10')), data('half', 0), frame(RST, 0, 1, u32(0))],
  resetfull: () => [settings, head(0, S200), data('full'), frame(RST, 0, 1, u32(0))],
  cutlength: () => [settings, head(0, S200, field('content-length', '10')), data('half', 0), null],
  leaves: () => [settings, null],
  shutdown: () => [settings, frame(GOAWAY, 0, 0, Buffer.concat([u32(0), u32(11)])), null],
  // the server leaves before reading the first request, and takes the second
  leftonce: () => (times('leftonce') === 1 ? [settings, frame(GOAWAY, 0, 0, Buffer.concat([u32(0), u32(0)])), null] : [settings, ...ok]),
  // the size of what a small message can ask for
  bomb: () => [settings, head(0, S200, kept('x-b', 'b'.repeat(4000)), Buffer.alloc(12000, 0x80 | 62)), data('ok')],
  endless: 'endless',
};
function scripted(name) {
  const s = tls.createServer({ ...pair, ALPNProtocols: ['h2'] }, (sock) => {
    sock.on('error', () => {});
    let got = Buffer.alloc(0), sent = false;
    sock.on('data', (d) => {
      if (sent) return;
      got = Buffer.concat([got, d]);
      let at = 24;                                       // after the client's preface
      while (at + 9 <= got.length) {
        const len = got.readUIntBE(at, 3);
        if (at + 9 + len > got.length) break;
        if (got[at + 3] === HEADERS) { sent = true; break; }
        at += 9 + len;
      }
      if (!sent) return;
      if (wrong[name] === 'endless') {
        sock.write(Buffer.concat([settings, frame(HEADERS, 0, 1, S200)]));
        const piece = Buffer.concat(Array.from({ length: 50 }, () => frame(CONT, 0, 1, field('x-e', 'e'.repeat(1000)))));
        const more = () => { while (!sock.destroyed && sock.write(piece)); };
        sock.on('drain', more); return more();
      }
      const out = wrong[name]();
      if (out === null) return sock.destroy();
      const bytes = Buffer.concat(out.filter((x) => x !== null));
      if (out.includes(null)) sock.end(bytes); else sock.write(bytes);
    });
  });
  return s;
}

const servers = {
  good: good({}),
  small: good({ initialWindowSize: 100, headerTableSize: 0 }),
  one: https.createServer({ ...pair, ALPNProtocols: ['http/1.1'] }, answer),
  none: tls.createServer({ ...pair }, (sock) => { sock.on('error', () => {}); sock.once('data', () => sock.end('HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nplain')); }),
};
for (const n of Object.keys(wrong)) servers[n] = scripted(n);

const ports = await Promise.all(Object.entries(servers).map(([n, s]) => new Promise((go) => {
  s.on('tlsClientError', () => {});
  s.listen(0, '127.0.0.1', () => go(n + '=' + s.address().port));
})));
if (process.argv.length < 4) { console.log(ports.join(',')); } else {
  const run = spawn(process.argv[2], process.argv.slice(3), { stdio: 'inherit', env: { ...process.env, STZ_H2_PORTS: ports.join(',') } });
  run.on('exit', (code) => process.exit(code ?? 1));
}
