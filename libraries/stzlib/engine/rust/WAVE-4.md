# Wave 4 of the switch

Prepared 2026-12-20 by the stzlib-rust desk. Step S3 of `SWITCH-PLAN.md`, fourth wave: the groups over large vendored
trees. It runs after waves 1 to 3 (`WAVE-1.md`, `WAVE-2.md`, `WAVE-3.md`), on the shared engine's build with Rust groups
(S2, `S2-BUILD-SPEC.md`, the Haro desk's).

## The groups (8, and stz_softanzuter), in three parts

    stz_gpu stz_image stz_testoor stz_ws stz_crypto stz_neural stz_http stz_reactor

stz_gpu and stz_neural build for `x86_64-pc-windows-gnullvm` (C++-backed); the other six for `x86_64-pc-windows-gnu`.
No group of the eight takes a handle another one makes: stz_gpu, stz_stats and stz_neural each compile the shared crates
stz_gpucore and stz_gpuops into themselves (GPUOPS-SHARED-01), and pass no object between them. So the wave can split.

stz_gpu registers 260 names since 2026-12-20: the two colour names stzlib d4868a85a added (stzenginecolordistance,
stzenginecolornearest, asked for by the graphics desk) are ported, the seam gate passes on 260, and the graphics desk's
guard `base/test/color/stzColorName_nearest.haro` gives the same 21 of 21 on both libraries
(`guard/results/color-nearest.txt`). A staging build of 4a takes stz_gpu from a commit at or after this one.

Three of the eight have a row open in `SWITCH-READY.md`, and S4 says a group whose row is not settled does not switch:

| Part | Groups | When |
|---|---|---|
| 4a | stz_gpu, stz_image, stz_testoor, stz_ws, stz_crypto | Ready now |
| 4b | stz_neural, stz_http, stz_reactor | Each when its own row is settled; they do not wait on each other. stz_reactor: settled 2026-12-27, in the build with 4a |
| 4c | stz_agentslots (stz_softanzuter, renamed) | Ready: the rename is done (below) |

The three rows:

- **stz_neural: SUBSTRATE-CPU-SPEED-01**, the substrate compass's, through Central. The Rust library is built at
  x86-64-v2, where the shared Zig is built above it: the same answers, and the model programs take longer (2,091 s
  against 1,195 s, measured at the S1 sweep). Its guard is green, heavy scene included.
- **stz_http: HTTP-GZIP-01**, open with the Haro desk. The Rust is HTTP/1.1 over the standard library where the Zig is
  libcurl with HTTP/2, so `network/71_http2` fails on Rust ("it is libcurl") by design; a body past 4 MiB is read where
  the Zig answers -2, so `network/73_http_loopback` fails its overflow assertion; and a gzip body comes back as it came
  with status 200, where the Zig's libcurl (built without zlib) answers -1, so `network/72_http_features` passes one more
  assertion on Rust and still fails the decoded-body one, as it does on Zig.
  **Corrected 2026-12-25:** the Zig's -1 was a fault, not a missing zlib. curl 8.24 had renamed the switch that turns
  its zlib on, and build.zig still set the old name; repaired in stzlib 39e662415. From there the Zig decodes a gzip
  body and the Rust does not, so decoding is owed by the Rust stz_http before part 4b switches it.
  **Paid the same day**, in the commit that adds this line: the Rust reads gzip and deflate as libcurl does, and
  `network/72_http_features` passes 13 of 13 on it (`guard/results/http-gzip.txt`). Take stz_http from that commit or a
  later one. What is left of the row: no HTTP/2 (`71_http2`), and a plain body past 4 MiB is read (`73_http_loopback`).
  http_guard's scene 11 needs a stz_testsrv from that commit or a later one, for its route /encoded/.
- **stz_reactor: the version text**, the library desk's, **settled 2026-12-27** (63e75dd3d: the two programs take either
  library's text). `reactive/55_reactor` and `reactive/57_reactor_async_tcp`
  check that the version looks like libuv 1.x; the Rust answers "stz_reactor 1 (Rust standard library ...)". The kill
  before the child starts answers -4, as reactor.zig documents; the Zig's -4083 is a Zig defect, not copied.

The rehearsal below finds exactly those five programs and nothing else against any of the eight groups.

**stz_wasm** is in the plan's wave-4 row and has no part here: it is built for the browser (wasm32), the shared engine
has no `stz_wasm.dll`, and so nothing switches in the shared folder. Its Zig source is deleted at S6 with the rest,
on the checks of its own crate.

**stz_softanzuter** was in no wave's row; it joins this wave as **part 4c**, renamed. SOFTANZUTER-NAME-01
(`RULINGS.md`) makes its switch a rename to agent slots, and the rename is done (2026-12-20):

- **The Rust group** is `stz_agentslots` (crate folder `agentslots/`, module `agentslots.rs`). It registers the Zig's 31
  names in the Zig's order, then the eleven `stzengineagentslot*` names for the same eleven functions; the
  `stzenginezuter*` names stay as their aliases for one release.
- **The seam gate** reads the Zig's 31 in place and the eleven as names the ruling adds (`tools/seam_gate.haro`,
  `STZ_SEAM_ADDED`): PASS; and FAIL without the list, or with one added name wrong.
- **The guards**: `softanzuter_guard`, frozen, runs the old spelling on the new library: 248 of 248.
  `agentslots_guard` (with its child `agentslots_refusal`) is the same scenes under the new names, made from the frozen
  pair by `make_agentslots_guard.py`, and scene 16 calls every old name once against the slots the new names reach:
  264 of 264. On the Zig library it fails, 58 failed and 201 not run, as it must.
- **The loader** is `engine/stz_agentslots.haro`: it takes `stz_agentslots` when the engine folder has it and the Zig
  `stz_softanzuter` otherwise, so the library runs on an engine built either way, and going back is deleting the Rust
  library. `engine/stz_softanzuter.haro` loads it, for one release. `base/common/stzRingLibs.haro` loads the new one.
- **The domain door** is "agentslots", and the old name is read as it in a manifest and in `DENIED`
  (`_stzDomainName`, `core/common/stkRingLibs.haro`). Measured: a manifest naming either spelling loads the library, a
  manifest naming neither skips it, and a `DENIED` line naming either refuses it.
- **The library** calls no `StzEngineZuter*` name (the agent host uses the loop's names, which do not change); one
  comment in `stzAgentHost.ring` named the old library and now names the new one.
- **The agentic programs**, all 14, on main's library with these files: the same output on the Zig engine folder and
  on the folder with `stz_agentslots` (roster fails on both, as it does on main).

The build asks for `stz_agentslots` in `--rust` (`S2-BUILD-SPEC.md` section 4 says why a renamed group needs no other
change). `engine/src/softanzuter.zig` and its bridges are deleted at S6, after haro.exe has run the replacement.

## The build, for the Haro desk

Part 4a as it was planned (the request of 2026-12-27 is at the end of this file):

    python engine/build_engine.py --staging --build --rust=<waves 1 to 3>,stz_gpu,stz_image,stz_testoor,stz_ws,stz_crypto

Part 4b, group by group as its row settles: the same line with that group added. The earlier waves' groups stay in the
list: a build without them would put their Zig back.

## The checks after the build (this desk)

1. `BUILT.txt` reads `built rust <sha256>` for the wave's groups, and each SHA-256 equals this desk's own build of
   the same commit.
2. **The guards**, each on its library in the shared folder:

   | Guard | Library | Also needs |
   |---|---|---|
   | crypto_guard | stz_crypto | Revision 2 (ISRG Root X2, below) |
   | crypto_es384 | stz_crypto | |
   | image_guard | stz_image | |
   | testoor_t1 to t5_guard | stz_testoor | |
   | ws_guard | stz_ws | `STZ_OPENSSL`, an openssl program, for its TLS scenes |
   | gpu_guard (parts a to j) | stz_gpu | `STZ_WGPU_DLL`, the folder's `wgpu_native.dll` |
   | http_guard | stz_http | `STZ_TESTSRV_DLL` (the loopback server, stz_testsrv), `STZ_TLSECHO_DLL` (a stz_ws library, the TLS server), `STZ_OPENSSL` |
   | reactor_guard | stz_reactor | `STZ_OPENSSL` |
   | neural_guard (11 parts) | stz_neural | `STZ_WGPU_DLL`; the model folders (`STZ_NEURAL_MODELS`, `STZ_VISION_MODELS`, `STZ_SPEECH_MODELS`, `STZ_NEURAL_OCR_MODELS`, `STZ_NEURAL_OCR_PAGES`, `STZ_NEURAL_OCR_PARITY`, `STZ_NEURAL_TINY_BERT`); `STZ_NEURAL_HEAVY=yes` for scene E7, which loads a 6.2 GB model |

   The gpu and neural guards run one at a time under the GPU lease, as every GPU program here does.
3. **The library sweep**, as in `WAVE-1.md` check 3, against the wave-3 run. The part passes when every difference is
   one already explained in `SWITCH-READY.md`, the earlier waves' documents, or a live measurement.

A failure in 2 or 3 that is not already explained sends the part back: one build without its groups.

## Who is told

The owning desks named in `PORT-MAP.md`: stzlib-gpu (stz_gpu), stzlib-intelligence (stz_image, stz_neural,
stz_softanzuter), stzlib-testoor (stz_testoor), stzlib-security (stz_http, stz_crypto). `PORT-MAP.md` names no desk for
stz_ws (`base/network/`) or stz_reactor (`base/reactive/`); Central routes those two. Central relays.

## The rehearsal

Run by this desk on 2026-12-20, in a folder of its own: the wave-3 folder (`WAVE-3.md`) with the eight Rust libraries,
built from stzlib b3ff961d9, put in place of the Zig ones. One cargo invocation per group under a memory cap of
6,000 MB: 115 s, peak committed 945 MB. One haro.exe for every side, as in the earlier waves. Another desk's haro job
(3.2 GB) was running for the whole of it.

**Check 2, the guards: 12 of 12 green, 5,273 assertions, none failed and none not run.** crypto 309, image 509,
testoor 176 + 174 + 61 + 70 + 130, ws 258, http 245, reactor 203, gpu 1,800, neural 1,338 (heavy scene included,
393 s, peak committed 6,451 MB). And for part 4c, on stz_agentslots: softanzuter_guard 248 of 248, agentslots_guard
264 of 264.

**Check 3, the sweep.** The 784 programs on the wave-4 folder, compared with the wave-3 run: **703 the same, 79
different, 2 with nothing to compare.** 69 of the 79 differed between waves 2 and 3 as well, and are explained in the
earlier documents (timer wording, timing measurements, GPU speed ratios). The other 10:

| programs | what differs | why |
|---|---|---|
| network/71_http2, network/73_http_loopback, network/72_http_features | "it is libcurl" and the overflow assertion fail; the gzip request answers 200 | the open row HTTP-GZIP-01; part 4b |
| reactive/55_reactor, reactive/57_reactor_async_tcp | "looks like a 1.x libuv version" fails | the open row on the version text; part 4b |
| testoor/testoor_core | 2 failures where wave 3 had 8 | the Rust testoor writes the current golden (`"reached"`), where the shared Zig was built before it changed and writes `"observed"`: six goldens the Zig fails and the Rust passes. The two left fail the same way on the Zig (a tick given as text; `_CoreRoutes` answering "") and are the Testoor desk's |
| number/numeric_variance_authority, number/numeric_umap_resident | a timing gate failed | see below: stz_list, fixed |
| gpu/gpu_sanitizer | the value comparison found 144 races of 300 where wave 3 found 145 | a race is what is being counted; the sanitizer named all 300 on both |
| neural/bert_parity | the largest difference from the reference, 1.2e-6 against 4.2e-6 | both inside the test's bound; one more instance of the Rust neural's own float order |
| math/motion, linguistic/ngram_lm_tier | timing wording | run to run |

### A finding of this wave, for wave 3b: the list marshal

`numeric_variance_authority` gates ten sample variances over a million integers at a tenth of a second. It failed on
wave 3 and wave 4 alike in a rerun, and passed on the Zig. Measured apart: the variances themselves cost the same on
both engines (0.02 to 0.04 s); **building the engine copy of the million-item list** (`StzEngineMarshalList`, the
first `_Engine()` of a stzList) cost 0.11 s on the Rust stz_list against 0.03 s on the Zig. The Rust read every item
into an intermediate list of values and then made a node of each; the Zig appends to a dense array.

Fixed in the Rust stz_list (RUST-LISTMARSHAL-SPEED-01): a list of numbers only is made in one pass, its nodes sized
once and its numbers kept for the first numeric pass, ending in the same storage mode and the same items as before.
0.07 s to 0.05 s at the same load (the Zig 0.02 s); the program now passes, three runs of three, and so does
`numeric_umap_resident`. list_guard 462 of 462, yielder_guard 132 of 132, the crates' tests 66 of 66, and the 108
programs of the list, number, stats, table and matrix topics the same as before but for six timing ratios. stz_list
is in part 3b, so this changes no switched group. The rest of the gap is one node per item, which the Rust list keeps so
an item can be shared; a dense store with nodes made on demand would close it, and is this desk's next measurement.

### Part 4a alone

Part 4a puts the Rust stz_gpu beside a Zig stz_neural, a pairing the eight-group run did not contain. So part 4a was
also rehearsed alone: the wave-3 folder with only its five Rust libraries (the same SHA-256 as above), and the 137
programs that touch it most, the gpu, neural, ocr and learning topics and the 79 programs above. **Against the wave-3
run: 66 the same and 71 different, every one of them among the 79 above or a timer's wording**
(`neural/semantic_pipeline`). The http and reactor programs return to their wave-3 answers, as the Zig is still behind
them. Exit codes that changed from wave 3: testoor_core (8 to 2, the goldens above), numeric_variance_authority (the
list marshal above; this folder has wave 3's stz_list), stzDate_defects and perf/profile (wave 3's run, explained in
`WAVE-3.md`), and reactive/stzReactor_defects, which ends with "Illegal instruction" inside the Zig stz_reactor.dll when
it destroys its reactor (on wave 3 it crashed at start, HARO-STARTUP-CRASH-01). With
the Rust stz_reactor it is green, 60 of 60, and so it goes with part 4b.

**Part 4a (stz_gpu, stz_image, stz_testoor, stz_ws, stz_crypto) is ready to switch: no program stands against it. Part
4b is ready on the guards and waits only on its three rows. Part 4c (stz_agentslots) is ready: its rename is done and
checked, and it can go in the same build as part 4a.**

Evidence: `guard/results/wave4-rehearsal-evidence.txt`.

### ES384 in stz_crypto (RUST-ES384-01, 2026-12-24)

The Zig gained ES384 at stzlib 64aeab3fc and d0b965b0c, after this group was ported and after the rehearsal above. The
Rust now has it: the three calls (`StzEngineCryptoEs384KeyPair`, `SignEs384`, `VerifyEs384`), and P-384 keys in
passkeys, SAML and certificates, where the length of the key decides the curve. ES256 and ES384 are one code over a
curve (`mbed.rs`, `Curve`), so the ES256 checks cover it too.

`guard/crypto_es384.haro`: 51 of 51 on both libraries, with values from RFC 6979, OpenSSL, a published certificate and
Python's integers. The change made one answer of `crypto_guard.haro` out of date (a P-384 certificate's
key was empty and is now read); revision 2 of that guard holds the new one, read from the certificate by OpenSSL: 309 of
309 on the Rust. A stz_crypto built before
this section lacks the three names: `tools/names_check.haro` says so.

Evidence: `guard/results/crypto-es384.txt`.

**Staged and checked, 2026-12-25** (2fc68d6d339bf89b, haro 0.96): the same bytes this desk had tested, 309 of 309 and
51 of 51, and of 62 library programs none is worse than on the shared engine; four that stop there pass whole. It may be
shared, on the Principal's word. It replaces a Zig stz_crypto, so it is the first group of part 4a to switch.

**RUST-D02, the Principal's ruling on HARO-ENGINEREFRESH-ES384-01, 2026-12-25 23:33.** Asked by this desk "Share the
checked crypto library, moving crypto to Rust?", the answer in chat was: **"Yes, share it"**. It covers this one file,
2fc68d6d339bf89b, and its move from Zig to Rust; no other group of wave 4. The Haro desk copies it and keeps the Zig
file, 8a2701ee530445c7, beside it.

### The corner fit in stz_image (c857ca2e3, 2026-12-25)

Part 4a takes stz_image as of the commit that adds this section, not of c857ca2e3 itself. c857ca2e3 brought the corner
fit (`image/src/codefit.rs`) and the fix for a picture that made `Codes()` write past a buffer
(HARNESS-CODES-WHOLEPICTURE-01), in the Zig and the Rust together, with no new name. Compared over 1,849 pictures, five
differed in a corner's last bits, because the Rust fit took its distances from the C runtime's `hypot`; it now takes
them from `stz_zmath::hypot`, the Zig's function, and every picture gives the same answer on both. `image_guard.haro`
has 515 assertions since that commit: 515 of 515 on the Rust.

Evidence: `guard/results/image-c857ca2e3.txt`.

### Files that lie, and the lens (RUST-READERFLAGS-01, 2026-12-25)

One odd picture, sound or font could end or hang the program that opened it; the Zig was repaired in 191627a86 and the
Rust in the commit that adds this section. Part 4a takes stz_gpu and stz_image, and part 4b stz_neural, from that commit
or a later one: an earlier one would bring the faults back. stz_image also holds the lens of aa6357013 there. The record
is `guard/results/readerflags.txt`; the check to add after the build is
`base/test/security/untrusted_media_narrated.haro` (17 assertions), run on the whole folder.

**The Zig side, staged and checked, 2026-12-26.** The Haro desk built the seven Zig libraries from b1df173d2. They are no
worse than the shared ones in any guard or in 124 library programs, and `untrusted_media` passes on them (17 of 17) where
the shared engine ends it. They may be shared together, on the Principal's word. The record is
`guard/results/staged-readers-zig.txt`.

**RUST-D03, the Principal's ruling on HARO-ENGINE-READERS-01, 2026-12-27 00:01.** Asked by this desk "Share the seven
checked Zig libraries?", the answer in chat was: **"Yes, share them"**. It covers the seven files named by hash in
`guard/results/staged-readers-zig.txt`, Zig for Zig; it moves no group to Rust. The Haro desk copies them together and
keeps the old ones beside them.

**HTTP-BODYLIMIT-01, settled 2026-12-27 (63e75dd3d).** Asked by the security desk the same day: the two libraries should
refuse an answer at the same size. The Zig refuses any body past 4 MiB, compressed or not; the Rust refused a decoded
body past 64 MiB and read a plain one whole. Both now stop at 4 MiB with -2, the size counted once decoded; one answer
of a parallel GET at 2 MiB, and all of them together at 4 MiB; a download has no limit, as before. http_guard, revision
4, holds it in scene 12: 18 of 18 on the Zig, and 283 of 283 in all on the Rust.

**SECURITY-XMLCOST-01: stz_crypto to be built again, from d2caf47ae or later (2026-12-27).** The security desk's repair:
an XML text made of "&#" cost the square of its size, before any signature is checked. This desk read it and built it:
sha256 2da8fbb1f104b2fc423c935c05139e46ea389c89595947d4cd3086cad205166f, 1,116,160 bytes. On haro 0.97, against the
shared 2fc68d6d:

- `security/xml_cost_narrated`: 14 of 14, where the shared library fails 5. The slowest case falls from 8.0 s to 8 ms.
- crypto_guard 309 of 309, crypto_es384 51 of 51.
- 71 programs that load the library: none worse. `security/domain_manifest` passed the 120 s limit on both, so it proves
  nothing; `system/payments_live_adapter` fails on both alike.

A test engine folder needs `data` and `src/mtls_certs` beside `zig-out/bin`: without the certificates three programs
fail, on either library. HARNESS-XMLSIZE-01, which adds calls to the same library, does not hold this up.

## The build request of 2026-12-27: six groups

**stz_gpu, stz_image, stz_testoor, stz_ws, stz_agentslots, stz_reactor**: parts 4a and 4c, and stz_reactor of 4b, whose
row is settled. stz_crypto of 4a is shared already. stz_http and stz_neural stay on the Zig for now:

- **stz_http** differs from the Zig in one thing left, HTTP/2 (`network/71_http2`, 6 of 6 on the Zig, 2 on the Rust).
- **stz_neural** differs in its speed only (SUBSTRATE-CPU-SPEED-01).

The build, from stzlib 6a6e00b0a or later, with the `--rust` list of the last staging build and these six added:

    python engine/build_engine.py --staging --build --rust=<that list>,stz_gpu,stz_image,stz_testoor,stz_ws,stz_agentslots,stz_reactor

This desk's own build of 6a6e00b0a, whose bytes are the ones tested below:

    e824429e8af708e200cf5978541b778e28c9eb61ecae1b8598aeef779e66d3fd  3630592  stz_gpu
    0f422da907fb00e027a0882162a13eaa9fe298f0f6327ae1bc651ec6be74870c  1533440  stz_image
    7b6bbb2bb7738236d32bbd3c3ed4adb8c28d7b39587011f932a9ee5ea055ea86   701440  stz_testoor
    4a06d1598b572b4c29ad7a9cc0ffc8b717ff5d87efb3c5abe9909097c5a7dbbf  1474560  stz_ws
    b86a7e244f53f07dd8d1aa2888b1c8d473de3d0833fde48cdb3e51731c4df746   376832  stz_agentslots
    7ee89728c0cf262f66c9517fa4dcc68ff1c24ccbcf1d9d5b4de8a007ad45b1e3  1617920  stz_reactor

**Checked before the request**, on haro 0.97, against the staging folder of 729d85b9a (the Zig of these groups):

- `tools/names_check.haro`: 3,209 names in the Zig bridges, 0 the Rust does not have.
- Guards: gpu 1,800, image 558, testoor 176 + 174 + 61 + 70 + 130, ws 258, reactor 208, agentslots 264, softanzuter 248,
  all green; and of the two groups not asked for, http 283 and neural 1,338 (heavy scene included), green.
- 581 library programs, on the Zig and on a folder with these six and stz_http, stz_neural and stz_camera in Rust: none is
  worse on the six groups, but for `gpu/gq1_merge_qkv`, a measuring script that calls StzEngineGpuMmVariantName with three
  arguments where it takes one; the Zig ignores the other two and the Rust refuses them, as ruled. `cluster/d0_message_plane`
  passes its 5 ms round trip on the Rust (0.09 ms) and fails it on the Zig (14.8 ms). 31 reached a time limit
  on one engine or both: six open a window and wait for a person, and the 25 others ran again with a longer one. Then
  `security/os_boundary_shared` ended on neither engine; `security/domain_manifest` and `security/os_boundary_install` ended
  well on the Rust and not on the Zig; and `image/image_codes` ended on both when run alone (18 of 18, 179 s and 198 s).
- `security/untrusted_media`: 17 of 17 on both. The 25 programs of the neural and ocr topics and
  `security/model_file_is_data`, with the real models, on exactly the six groups in Rust and the rest Zig: the same text
  as on the Zig, every one.

**After the build**, this desk compares the six hashes, runs the guards on the staged files, and then asks the Principal's
word to share them. Evidence: `guard/results/wave4-request.txt`.

**ZMATH-HYPOT-01 (9c2fbb48f).** Zig's std.math.hypot answers NaN past about 1e176 and below about 1e-179, and the port had
copied it. The shared crate stz_zmath now answers there, and keeps the Zig's bits wherever they were right. stz_image has
it in this build; stz_matrix, shared already, gets it at its next one.

## stz_http has HTTP/2: RUST-HTTP2-01 (2026-12-27)

The Principal was asked in chat "Should I port HTTP/2 to the Rust web library?" and answered: **"Port HTTP/2"**. It is
done, in the commit that adds this section, and it was the last thing the row of stz_http held open. An https server
that has HTTP/2 is spoken to in it, as the Zig's libcurl does; the others in HTTP/1.1.

**What was written.** `http/src/hpack.rs`, the header coding (RFC 7541), and `http/src/h2.rs`, the protocol (RFC 9113),
as a core that touches no socket and a part that carries its bytes. No library was added. A server names HTTP/2 in the
TLS handshake (ALPN), which stz_tls now offers when asked.

**The guard came first.** `guard/http_h2.haro` was committed (bc3c4345f) with the Zig library's own answers before the
Rust had any of it: 106 assertions, 107 since (below). Its servers are in `guard/http2_server.mjs`: Node's, which is
nghttp2, and 45 that write frames byte by byte, one case to a port, 33 of them wrong on purpose. The Rust gives the
Zig's status, body, headers and words in every one.

**A fault found and repaired.** The Rust kept a connection opened with `verifyssl=0` and gave it to a later request that
must check the certificate, over HTTP/1.1 as over HTTP/2. A kept connection now serves only a request that asks for the
same check and the same client certificate, as libcurl's does. The library was never shared, so no one was exposed. The
107th assertion holds it.

**Checked**, on haro 0.97, sha256 c698f2debb7fc7fafb0af317a8e42614ef1a3454d8091588e5b642f1c61ad72d:

- http_h2 107 of 107 and http_guard 283 of 283, on the Rust and, the first, on the shared Zig.
- 23 unit tests: the RFC's own examples of headers, plain and coded; the windows; a flood of frames; and 400,000 damaged
  conversations, with no panic and no memory past the window.
- 10 real sites, certificates checked, on both libraries: the same status, version and size (Google's page changes from
  one request to the next on either). 9 answer in HTTP/2, ziglang.org in HTTP/1.1.
- 23 library programs that use the web client: none worse than on the Zig. `network/71_http2` asked for the words
  "libcurl" and "nghttp2"; it now takes either library's text.
- Speed, on the loopback: 500 small pages in 113 to 150 ms, where the Zig takes 182 to 272; 20 pages of 4 MB in 503 to
  601 ms, where the Zig takes 192 to 320. The second is the encryption, Mbed TLS where the Zig has
  Windows' own: over HTTP/1.1 the same pages take the same time (560 to 624 ms against 205 to 225).

**stz_reactor compiles the same client**, so it has HTTP/2 too, as the Zig's does. a7bac61d9 left it unable to build; the
commit after it repairs that: reactor_guard 208 of 208, 34 library programs none worse, sha256
be4bf93ed1ce901428a6055f0e0bd5f47434389a86b2202c8691d34da3076c33. The one asked for in part 4a (from 6a6e00b0a) speaks
HTTP/1.1 and is right as it is: it never turns the certificate check off, so the fault above could not reach it. stz_ws
is byte for byte the one of 6a6e00b0a.

**What differs from the Zig**, by choice: pages asked together open a connection each, where HTTP/2 could carry them on
one; and the receive windows are 10 and 16 MiB from the first frame.

**Next**: stz_http is built and staged with the crypto and stats step that follows part 4a (from this commit or later);
this desk checks the file; sharing waits on the Principal's word. Of wave 4, stz_neural alone stays open, for its speed.
Evidence: `guard/results/http-h2.txt`.

## The staged build of 6a6e00b0a, checked (2026-12-28)

The Haro desk staged the six on 2026-12-28. stz_testoor and stz_agentslots are this desk's bytes. stz_gpu, stz_image,
stz_ws and stz_reactor were not, and **the staged ones are right**: this desk's build copy did not sit in a folder named
`engine`, so the source paths a C assert names were written `engine/../../vendor/...` where the shared build writes
`engine/rust/gpu/../../vendor/...` (RUST-REPRO-PATH-01). The code was the same, only those texts were not. The same commit
built again in a copy whose folder is named `engine` gives the staged bytes, all four. The sums above for those four are
replaced by:

    0b539c1ebe3a9222e8c72047416d3d834a1e80cbe513e2906e2ee53e29c21d7c  stz_gpu
    a87aa78e3b987047ba5e5626331d7c0b44171d831cb24149cb3a484560dfc54f  stz_image
    b3b1323d66925f9306485d11cce9722676ba998aaf7780af7864278ff14517d4  stz_ws
    21111e980b055ed579a9bb23c35fce1ee9042364e0d69a198a80538e357a98f3  stz_reactor

Guards on copies of the staged files, all green: gpu 1,800, image 558, testoor 176 + 174 + 61 + 70 + 130, ws 258,
reactor 208, agentslots 264, softanzuter 248. The library programs of the request were not run again: they ran on the
same code. 

**RUST-D05, the Principal's ruling on WAVE4-SHARE-01, 2026-12-28 15:16.** Asked by this desk "Share the six checked wave 4
libraries in the shared engine?", the Principal answered: **"Yes, share all six"**. The six are stz_gpu, stz_image,
stz_testoor, stz_ws, stz_agentslots and stz_reactor, with the staged bytes: the four sums above, and for the other two the
sums of the request. The copy is the Haro desk's; this desk then compares the shared files.
**Done, read 2026-12-28 17:12**: all six in the shared engine are the checked bytes. 85 of the 97 groups run in Rust.

## stz_neural is as fast as the Zig: SUBSTRATE-CPU-SPEED-01 (2026-12-28)

The Principal was asked "Should I work on the neural library's speed now?" and answered: **"Yes, speed it up"**.

**The arithmetic.** The whole gap in generation was the processor level. ggml's kernels built for x86-64-v2 took 16.2 s
to read a prompt of 327 tokens where the Zig, built for this machine, took 3.6 s. The library now holds the files of
`vendor/ggml/src/ggml-cpu` twice, for v2 and for v3 (AVX2, FMA, F16C), and `ggml/src/level.rs` chooses one at the first
graph by what the processor has. The minimum processor is what it was. The two copies cannot mix: ggml/build.rs gives every
name the v3 objects define the prefix `stz_v3_` (637 names), C++ templates included, so the linker cannot keep a v3
function for a v2 caller; no v3 object has start-up code; and only two functions are called across, ggml_graph_plan and
ggml_graph_compute. `STZ_NEURAL_CPU=v2` keeps the old copy, to compare or to repeat another machine's answer.
stz_matrix does not have the second level: its products keep their bits.

**The memory.** A short text embedded took 12 ms against the Zig's 3, at any level: the port wrote zeros over the 48 MB
work pool before each one. `ggml_mem::zeroed` asks the system for memory that is already zero, which costs nothing for the
part a graph does not use.

**Checked**, the final library, sha256 931e4bed7c77b0a8c1dfe8e199a65ad14edba418d65085ff4744b0500c7bac39, 4,681,728 bytes:

- neural_guard, heavy scene included: 1,338 of 1,338 at v3 and at v2; 107 unit tests.
- The 26 programs of the neural, ocr and model-file topics, with the real models: the same results, text and
  scores as the Zig, as printed, on every one; only times and ratios of times differ. They ran on the build just
  before the final one, which only shortened how six work buffers are asked for.
- Speed, the best of several runs, the Zig first: 90 generated words 1,853 and 1,849 ms (Qwen3 0.6B), 1,579 and 1,339
  (Granite 350M); a long prompt 1,290 and 1,294; a short embedding 4.9 to 5.3 ms on both. The machine was shared, and
  the time of one program moved by more than a factor of two between runs, so the totals over the 26 programs (636 s and
  768 s in the one round with every program compiled beforehand) measure neither; the repeated figures do.
- A third level with AVX-VNNI was measured and not kept: 15 per cent faster on one model at best, not on the
  other. It can be added the same way.

Wave 4 has no open row left. Evidence: `guard/results/neural-two-levels.txt`.

## The next staging build, and its expected bytes (2026-12-28)

Built by this desk in a folder named `engine`, from the commit that adds this section (and, but for stz_neural, the same
from 222570dd1):

    d8ea61b642f4cd340a94391c42d392c8327adc26db6c7e46348a59195d6af3c5  1154560  stz_crypto
    3b630f7b72efdb4685391518cd6e0074d28b04043394652c8955358f621152c5  1514496  stz_http
    931e4bed7c77b0a8c1dfe8e199a65ad14edba418d65085ff4744b0500c7bac39  4681728  stz_neural

stz_http was tested as c698f2de..., and the stz_reactor of the HTTP/2 section is named as be4bf93e...: both were built
outside such a folder, and differ from the shared build's bytes in the source paths of C asserts, as the four above did.
stz_stats is stzlib-math's (f1d871ae3), and stz_voice is a rebuild of the Zig (41abe7499).

## The arithmetic has a name: SUBSTRATE-CPULEVEL-RECORD-01 (2026-12-28)

Asked by the substrate compass through Central, and shaped by stzlib-security, whose record it is for: the two levels
round differently, so one model and one prompt can answer differently on two processors, and no record said which level
answered. **`stzengineneuralarithmetic()`**, no argument, answers for the last run:

| Answer | Meaning |
|---|---|
| `x86-64-v3`, `x86-64-v2` | the copy of ggml's arithmetic this process uses |
| the same with `+gpu` | the graphics card computed a part of the run: the text encoder, the picture tower, or single products |
| `system` | the run was the operating system's own reader (windows.media.ocr) |

- Before any run it answers the processor's. Asking settles the level for the process, as the first run does.
- An `x86-64-v2` answer is had again on any machine with STZ_NEURAL_CPU=v2; an `x86-64-v3` one where the processor has v3.
- The engine's own `model.run` record ends in `; arithmetic <name>`. It is written before the run, so it says the
  processor's name or `system`, and never `+gpu`.
- The name is this library's own, after the table's 204 (PORTING.md section 5). The Zig library and the stz_neural staged
  from 5a6884771 do not have it. (361e91da1 had a shorter one, stzengineneuralcpulevel; no staged library ever did.)

**Checked**, sha256 db0ed24c538c8ce3bc838e03c5e2861a3257598347a02ceac8dede23efaf9eda: neural_arithmetic 18 of 18, a new
guard; neural_guard with the heavy scene 1,338 of 1,338 at v3 and at v2, its count of names revised (part A0, revision 3)
to allow the Rust library's own; 107 unit tests; the seam gate, 204 names in place and one after. One sentence embedded
twice at each level gave -0.092033 at v3 and -0.091820 at v2 as its first number, the same both times.
These bytes replace 931e4bed... in the list above, for the next build of stz_neural.

## The staged build of 5a6884771, checked (2026-12-28 17:12)

All five staged files have the bytes expected: stz_crypto, stz_http and stz_neural this desk's, stz_stats stzlib-math's
(ae150d4d...), and stz_voice, the Zig one, holds the profile of its own that 41abe7499 gives the listener. The six of wave
4 were built again with the same bytes.

- Guards on copies: crypto 309 + 51 + 103 of all; stats 1,262 of 1,262; http 283 of 283 and HTTP/2 107 of 107; neural
  1,338 of 1,338 (the same bytes, checked before). voice: 133 of 143, and the ten are the looser input rule of the Zig, the
  same ten on the shared stz_voice; its listener program 21 of 21.
- 124 library programs (security, system, network, math, stats and others), each on the shared five and on the staged five,
  haro 0.97.1: 91 print the same text, 26 differ in numbers only, 7 in times, random identifiers, folder names or a note of
  the runtime; no program has another count of failures or another exit code. Every number that
  differs is a time or a port.
- stz_neural is better taken from the next build, which has the name of the arithmetic (the section above).

What is left is the Principal's word on stz_crypto, stz_stats, stz_http and stz_voice, and one more staging of stz_neural.

**stz_reactor, staged as a sixth file from the same commit**: sha256 082c69ebc9857efab6f937e58bde42a192ef802ceda30645ad7d53c1d9eb7b3b,
the bytes this desk's build gives; reactor_guard 208 of 208; 34 library programs as on the shared one. It brings back
HTTP/2, which the shared one lost when wave 4 was shared (the Zig's had it). What the loss costs meanwhile, read in the
code: the client's one user in the library is base/reactive/stzReactor.ring (SubmitHttp, HttpGet, HttpPost). A server
speaks HTTP/1.1 to a client that does not offer HTTP/2; connections are kept and used again in both versions, and pages
asked together open one each in both. The same client measured the same time in either (the HTTP/2 section above). Only a
server that refuses HTTP/1.1 would fail.

**RUST-D06, the Principal's ruling on NEXT5-SHARE-01, 2026-12-28 17:45.** Asked by this desk "Share the staged crypto,
maths, web, reactor and voice libraries in the shared engine?", the Principal answered: **"Yes, share all five"**. The five
are stz_crypto, stz_stats, stz_http, stz_reactor and stz_voice (Zig), with the bytes staged from 5a6884771, read again at
the ruling. stz_neural is not in it. The copy is the Haro desk's; this desk then compares the shared files.

## Text from outside, and requests too large: ten libraries repaired, one rebuilt (2026-12-28)

stzlib-security's audit of the engine boundary found calls that a page, a JSON text or a number from outside could make
freeze or end a program. It repaired five sources (55627f17d, 0242890d4); this desk read those repairs, and settled the
four questions left to it (2cd60d0ed):

1. **A request larger than the memory** (SECURITY-HUGEASK-01). A width or a count whose answer has no memory ended the
   program (0xC0000409), which no `try` catches. `stz_seam::room(bytes)` asks for the memory and answers a refusal; the
   padding, centring, repeating and indenting of string, stk_string and stringart, the bars and rulers of display, the fill
   and resize of bytes, and the regular-expression replacement use it. A refused fill or resize leaves the buffer as it was.
   A new function whose answer has a length its caller names uses `room`, not `Vec::with_capacity`.
2. **`Args::release` does not ask whether the object is lent.** Nothing to repair: every function that releases an argument
   takes that argument alone, so no other argument can be reading the object (28 seam.decl files and the written ones read),
   and a destroy function may read its own argument first. A function that would release one argument and read another needs
   the check first.
3. **A text answer past 4,294,967,295 bytes was cut without a word** (SECURITY-CUTTEXT-01). It is refused, in the seam and
   in the yielder's lists.
4. **Broken source code** (SECURITY-PARSECOST-01). The slowness was in the walk over the tree, not in tree-sitter: each
   child of a node was counted again from the first. Read in one pass, 60,000 bytes of brackets never closed take 34 ms,
   where they took 8 s. Some other broken sources are slow inside tree-sitter (60,000 quotes read as JavaScript, 15 s): past
   5 seconds and 5 microseconds a byte, about fifty times what working code takes, the call is refused.

The Zig twins are not repaired: no new Zig (the ruling of 2026-12-28).

**The bytes a build of 2cd60d0ed gives.** The seam changed, so every library's bytes change at its next build; the ones
whose behaviour changes are these ten, and stz_neural, which waits for a staging that names its arithmetic:

    780bc7c261f31bb5a1b33b61bb2dba2c7a8303c8a06b510146c66c641e32802b    332800  stz_html
    e755b961d56cd8cd6733efb37218009b5c1156ab10a1b1bf1aa68a67140e85ee   1127936  stz_list
    9d230d418a6132f093465e4498018022a35a7a6f749cd123baacc03f2f881740    336896  stz_yielder
    d8020d49d8ee14a138a64814a5a7623aa0b640a83e288cad940f638f9d707ebb  22464512  stz_string
    e0ff4d3138a9676053103fb923bbbfb0c8cf483846c2bdd935e118fc9ba59b27  22465024  stk_string
    b68c459f91163035911417992bf23b2040b0eb9a6809389b92da95c83cc4814b   1557504  stz_stats
    9f73d39da0e3083452d629e14f86b7878111d5c1ee006f77228ef113bf12b075    300032  stz_stringart
    949567c227e323c415951c0ef81b649370cd3736e2c2da76aea96860549617b0    307712  stz_display
    1def37857612203569947033eef79ce0b863abb991521c0f163b159af81134dd    332288  stz_bytes
    d73e4587dd47081483daa0bba78002b2091c84d23cf0075c6f6a5f7ef9ce2d47   1331200  stz_polyglot
    978ae95265af2d3b077ab1a64d777252a724d151b1e5853f308a30465c7fa5f3   4684800  stz_neural

**Order.** The five of RUST-D06 are copied first, from the staging of 5a6884771 the Principal approved; only then is a new
staging made. This stz_stats replaces the one of RUST-D06 when the Principal approves it. db0ed24c... above is what
stz_neural gives from cdf2e3225, before the seam changed.

**Checked** on haro v0.97.2: the frozen guards on these bytes, html 145, list 462, yielder 132, string 2,588 on stz_string
and on stk_string, stats 1,262, stringart 82, display 116, bytes 173, polyglot 50, all of all; memory_refusals.haro 58 of 58
on both string libraries (28 of 58 before) and polyglot_time.haro 7 of 7, new guards
([results](guard/results/memory-and-time.txt)); neural 1,338 of 1,338 at v3 and at v2 and neural_arithmetic 18 of 18; the
same names in the same order as before in the ten; names_check 0 missing.

527 library programs ran on the staged libraries and on these ten: 506 gave the same output but for numbers such as times.
The other 21 were read one by one. outside_text_narrated.haro is 18 of 18 where the staged fail 10; os_boundary_shared
passed here, and failed 7 on the staged in its one run, on a busy machine; the rest are times, folder names, random values,
or programs that needed longer than the first limit and then agreed, among them four checks of claim_narrated and five of
builder_narrated that fail on both. Not run on these bytes: the 26 programs that load a model, owed when stz_neural is
staged, and the graphics-card, sound, window and network programs.

## RUST-D06 is in the shared engine, and the staged stz_neural is checked (2026-12-28 19:50)

The five of RUST-D06 are in the shared engine with the bytes approved: stz_crypto, stz_stats, stz_http, stz_reactor and
stz_voice (Zig). 88 of 97 groups run in Rust there.

The staging now names cdf2e3225, and its stz_neural is db0ed24c..., the bytes checked above. The 26 programs that load a
model ran on it, two at a time: 25 gave the results the Zig gave, but for times and small differences of rounding, among
them two programs with failures (2 and 3) that the Zig has too. decoder_gemma4 lost one check of 4, its 826-token prompt
answering nothing: that program alone needs 11.2 GB, and the run was capped at 12 GB. Alone it passed 4 of 4, twice. What is
left for stz_neural is the Principal's word.

## stz_csv, to stage with the ten (CSVBREAK-STAGE-01, 2026-12-29 01:57)

b281a261b lets a quoted cell run over line breaks. **The staged stz_csv.dll does not have it**, although the staging names
cdf2e3225, which does: the file was written the day before that commit, and its bytes (b6e9e892...) are what the source of
5a6884771 gives. A build of d442766c2, the commit the ten are staged from, gives

    a268d0632b8cc667958ad038305818ce729e9ef70ebf642c357d006fdf69d767    301568  stz_csv

Checked on those bytes: csv_guard 105 of 105; 4 unit tests; the same 8 names in the same order as the shared one;
csv_breaks_narrated.haro 12 of 12, which says NOT RUN on the shared stz_csv; and 17 library programs that name CSV, with
the library of main, on the shared stz_csv and on this one: that guard is the only one whose result differs.

## stz_testsrv, to stage with the ten (TESTSRV-SHARE-01, 2026-12-29 02:12)

Found by the Haro desk: http_guard fails 21 of 283 when it asks the shared stz_testsrv, which is older than 56fb19494 and
sends no compressed page. The shared stz_http is right; the test server is old. Only tests use this library. A build of
d442766c2 gives

    ea560afd9749a631a5a8ac09d5a34e17eefd20fe7be15f62e6b2538c5c0c0a07    392192  stz_testsrv

Checked on those bytes: testsrv_guard 74 of 74; http_guard 283 of 283 with the shared stz_http, 262 with the shared test
server; 2 unit tests; the same 4 names in the same order; and the 7 library programs that use it, the same results on both
(faculty/release_narrated fails 10 on both, for want of the model folders in the copy it ran in).

So thirteen files are staged from d442766c2: the ten, stz_neural, stz_csv and stz_testsrv.

## RUST-D07: stz_neural is approved for the shared engine (2026-12-29 02:43)

The Principal was asked "Share the staged neural library in the shared engine?" (NEURAL-SHARE-01), the file named as the one
the 26 model programs ran on, and answered: **"Yes, share it"**. The file is

    db0ed24c538c8ce3bc838e03c5e2861a3257598347a02ceac8dede23efaf9eda  stz_neural, from cdf2e3225

The staging folder already holds the later build of d442766c2 (978ae952...). The ruling does not cover that one: it is asked
with the other twelve. This desk keeps the approved bytes for the copy, which is the Haro desk's.

## RUST-D07 is in the shared engine, and the thirteen are checked (2026-12-29 13:37)

stz_neural db0ed24c... is in the shared engine since 2026-12-29 04:25:22, the bytes approved: 89 of 97 groups run in Rust.
(Corrected 2026-12-30: 87, read from the files; `WAVE-5.md`.)

The thirteen staged from d442766c2 have the sums expected. They ran on a copy of today's shared engine with only these
thirteen changed, on haro v0.97.2:

- 136 library programs, a quarter of the earlier list and all that name csv, html, polyglot, the yielder and stringart: no
  result differs from the earlier run of the repaired libraries.
- The 26 programs that load a model, on stz_neural 978ae952...: the results of db0ed24c..., the same two programs failing (2
  and 3), as on the Zig. Two were repeated. decode_cache compares two speeds and failed that check on a machine at 100 %,
  then passed. prefix_cache ended abruptly when three programs shared a 9 GB cap, then passed 24 of 24 three times alone.

**NEURAL-NOMEMORY-01** (repaired the same day, in the last section). That abrupt end is ggml's own `GGML_ASSERT(ctx->mem_buffer != NULL)`: when Windows gives no
memory for a run's working space, the program ends, and no `try` catches it. The code is vendored and the Zig library
compiles the same, so it is not new with these files. It is to be a refusal, as in the ten.

What is left for the thirteen is the Principal's word (THIRTEEN-SHARE-01). The count stays 89 of 97: all are in Rust already.

## The thirteen are in the shared engine (2026-12-29 16:49)

Copied by the Haro desk on 2026-12-29 at 13:57:45, under the standing terms (SHARE-TERMS-01, LEDGER 585; the Principal's
"Yes, on those terms", LEDGER 591). THIRTEEN-SHARE-01 is closed by it. This desk compared the thirteen shared files with the
sums above: all thirteen agree. The replaced files are kept, named in REPLACED.txt.

Guards on the staging folder, run by this desk, haro v0.97.2, all green: string 2,588 on stz_string and on stk_string, stats
1,262, list 462, http 283 with the staged stz_testsrv, bytes 173, html 145, yielder 132, display 116, csv 105, stringart 82,
testsrv 74, polyglot 50, memory_refusals 58 on both string libraries, polyglot_time 7; neural 1,338, heavy scene included,
and neural_arithmetic 18.

**When they ran.** The light guards ran on 2026-12-29 at 13:37 and 13:38, before the copy of 13:57:45. This desk's
neural_guard and neural_arithmetic ran at 16:39 to 16:42, after it. Before the copy, stz_neural had on the staging folder
the Haro desk's own run (neural_guard 1,319 passed, 0 failed, 19 not run; neural_arithmetic 18), and here 1,338 of 1,338 on
the same bytes in this desk's build. The Principal has since been asked in the Haro desk's chat, and answered "Keep them".

## No memory is a refusal, not the end of the program (2026-12-29, NEURAL-NOMEMORY-01)

The Principal's "Yes, repair it", 2026-12-29. A program that asked stz_neural for more than the machine could give was
ended, and no `try` catches that. The program now meets an error it can catch, `stzengineneuralgenerate: there is not
enough memory for this call`, and the same question gets its right answer once memory is free again.

**What was measured on the shared stz_neural (978ae952...).** The same small program under a memory limit, 315 limits from
16 to 330 MB. Writing a text: 180 runs ended, 85 answered an empty text without a word, 48 answered. Making a text's
vector: 58 ended and 47 answered 0. So the quiet wrong answers were half as many as the ends, and are refused too.

**What was repaired.**

- In the vendored ggml, five files, described in its NOTICE: a request without memory is answered as a failure and
  counted, where an assertion ended the process or a C++ error reached Rust.
- In stz_neural, src/memory.rs: 16 MB are kept in reserve, from which small requests are served when the system has nothing
  left, so the work goes on to a request that can fail. Every native runs through one door, which refuses the call when any
  request failed during it. Five calls did not read ggml's own answer "the computation failed"; they do now.
- In stz_matrix, the product through ggml answers 0, as for its other failures, where it would have read a result that was
  not computed.

**The guard**, guard/neural_nomemory.haro: 87 assertions over seven kinds of work (text, vector, words and picture for
search, a page of text, a picture for reading, speech), each with less and less memory. A refused call is asked again in
the same process with the memory given back, and must give the right answer. The repaired library passes 87 of 87. Of
the 81 assertions put to the library shared today, 52 fail.

**What it does not cover.** Below about 20 MB haro itself cannot start or load a library of this size: that is not in
this library's hands. A table built of small pieces asks for its room first; memory another program takes in between can
still end the program. The Zig library gets the part in ggml only.

**Checks on the final bytes, by this desk.** neural_guard 1,338 of 1,338, heavy scene included; neural_arithmetic 18;
matrix_guard 471; unit tests 111 in neural and 4 in matrix. The 26 programs that load a model give the results they gave on
the shared library, apart from numbers such as times; the same two fail (2 and 3), as on the Zig. Speed, old and new in
turns: no difference beyond the spread of the runs, for a text of 60 tokens and for 300 vectors.

| library | SHA-256 | replaces in the shared engine |
|---|---|---|
| stz_neural.dll | a3448727a3ff5e717ca7d8d31c5c2639deb301c24a85242cb151899c83798f5e | 978ae952... |
| stz_matrix.dll | 1ed08f2846808e5136204901f09fe357ce75f002ba2e27131af6641ca8ec974e | 24a58cce... |

One of the 26, neural_semantic_gpu_seam, measures the processor against the graphics card and prints one of two verdicts by
how busy the machine is; all its checks pass on both. The six programs on matrices, smoothing and the estimator agree too.

stz_matrix also carries the hypot repair that waited for its next build (ZMATH-HYPOT-01), and offers the same calls as the
shared one. What is left is to stage the two, run the guards there, and copy them under SHARE-TERMS-01.
