# Wave 5 of the switch

Prepared 2026-12-20 by the stzlib-rust desk. Step S3 of `SWITCH-PLAN.md`, fifth and last wave: the devices, whose
last check is a person's ear and eye (CENTRAL-PERCEPTGATE-01). It runs after waves 1 to 4 (`WAVE-1.md` to `WAVE-4.md`),
on the shared engine's build with Rust groups (S2, `S2-BUILD-SPEC.md`, the Haro desk's).

## The groups (6)

    stz_sound stz_audiodev stz_voice stz_window stz_gui stz_a11y

All six build for `x86_64-pc-windows-gnu` except stz_gui (RmlUi, C++, `x86_64-pc-windows-gnullvm`). None has a row
open in `SWITCH-READY.md`. They switch together: audiodev plays the rings stz_sound fills, and a11y attaches to
stz_window's windows, so the same-wave rule (`WAVE-2.md`) keeps them in one build.

## A fault found building this wave: stz_gui did not build from 2026-12-16

stz_gui compiles stz_gpu's text pipeline (`gpu/src/gpu_text.rs`) a second time by path, as the Zig's gui_font.zig
compiles gpu_text.zig. On 2026-12-16 (3bde23da8) gpu_text.rs began to write glyph-outline numbers with
`crate::gpu_scene::zig_decimal`, which exists in stz_gpu and not in stz_gui, and stz_gui stopped compiling. Fixed by
moving the number format (`zig_decimal` and its three helpers, unchanged) into its own file, `gpu/src/zig_fmt.rs`,
which stz_gpu uses from gpu_scene.rs and gpu_text.rs and stz_gui compiles by path beside gpu_text.rs. stz_gpu's tests
of the format and of the SVG tier: 11 of 11; gpu_guard on the rebuilt stz_gpu: 1,800 of 1,800 (part 4a's library,
rebuilt from the moved file).

This is the second crate found not building at its wave (stk_string was the first, `WAVE-3.md`); both compile another
crate's files by path, so a change made in the crate that owns a file is never compiled where the file is borrowed.
Ten crates do this: audiodev, gui, natlang, pool, reactor, stk_datetime, stk_file, stk_locale, stk_string and wasm. All
ten build on 2026-12-20: nine in this rehearsal's waves, and stz_wasm for its own target (wasm32) the same day. From
now on, this desk builds the ten after any change to a file one of them borrows.

## The build, for the Haro desk

    python engine/build_engine.py --staging --build --rust=<waves 1 to 4>,stz_sound,stz_audiodev,stz_voice,stz_window,stz_gui,stz_a11y,stz_camera,stz_locale,stz_resilience,stz_timeline

The earlier waves' groups stay in the list.

## The checks after the build (this desk)

1. `BUILT.txt` reads `built rust <sha256>` for the six, each equal to this desk's own build of the same commit.
2. **The guards**, each on its library in the shared folder:

   | Guard | Library | Also needs |
   |---|---|---|
   | sound_guard (parts a to d) | stz_sound | |
   | audiodev_guard | stz_audiodev | `STZ_SOUND_DLL`, the folder's stz_sound; `STZ_GUARD_LISTENER`, the name of the person at the machine, for scenes 4 to 7, which play about ten seconds of tones and record the microphone for 1.5 s |
   | voice_guard | stz_voice | an installed voice and recogniser; it writes four WAV files and asks three questions (`ASK` lines) |
   | window_guard | stz_window | a Windows desktop |
   | gui_guard | stz_gui | it writes `gui-display-list.svg` and asks what it shows |
   | a11y_guard | stz_a11y | `STZ_WINDOW_DLL`, the folder's stz_window; the vendored AccessKit runtime |

3. **The library sweep**, the 784 programs as in the earlier waves, and the 51 device programs the sweep leaves out
   (38 sound, 11 gui, 1 graphics, 1 neural), each against the wave-4 run.
4. **What a person perceives** (below).

## What a person perceives, and what carries over

Five of the six were perceived by the Principal on 2026-12-04, at the machine, on both libraries (stzlib cb6fdb111
and 251b11666): both windows seen; the gui display list seen with all five elements; the a11y window seen, and with
Narrator on, the window and the Save button heard announced; audiodev's tones heard at the same pitch at 22050 and
48000 Hz, three beeps whole and one rising run; the voice files heard clear, at normal speed, slowed by SSML, and in
two voices. **None of those five crates had changed by 2026-12-20** (no commit touched window, gui, a11y, audiodev or voice
after 251b11666; stz_gui's copy of gpu_text.rs changed only in the glyph-outline numbers, which stz_gui never writes).
**stz_voice has changed since**: on 2026-12-27 its listener got a speech profile of its own and stopped adapting
(41abe7499, both engines), so voice_guard and the four voice files are to be run again before this wave.
Re-measured on 2026-12-20 rather than assumed:

- the gui display list from the wave-5 stz_gui is **byte-identical** to the picture perceived on 12-04
  (`results/gui-display-list.svg`, SHA-256 4b369911...);
- the four voice WAV files are **byte-identical** between the Zig and the Rust stz_voice, as they were on 12-04.

**stz_sound was never perceived**: its guard (754 assertions) reads what an instrument can, and its instruments moved
onto stz_zmath on 2026-12-17 (d42d5f4d8). For it this desk wrote one file to hear, `results/wave5-listen.wav` (23.8 s,
mono, 44100 Hz), with `results/wave5-listen.txt` giving what plays when: the four earcons (danger, warning, info,
success), a plucked string at 200 Hz, and one note of each of the 20 instruments at the middle of its range. The
program is `tools/perceive_sound.haro`. **The Zig and the Rust stz_sound make that file byte for byte the same**
(SHA-256 23d64fcc...), so the switch changes nothing anyone can hear. That proves sameness, not rightness: whether
each sound is right is a person's to say. **Perceived by the Principal, 2026-12-20 13:37, at the machine, playing that file: "all right, every sound is correct"** (RUST-SOUNDLISTEN-01, closed): the four earcons, the pluck and the 20 instruments each sound like their names, none cut short, none at the wrong speed.

## The rehearsal

Run by this desk on 2026-12-20: the wave-4 folder (`WAVE-4.md`) with stz_agentslots (part 4c) and the six device
libraries, built from stzlib a5f0b8e19 plus the zig_fmt move, put in place of the Zig ones. One cargo invocation per
group under a memory cap of 6,000 MB, peak committed 935 MB. Nothing else heavy was running.

**Check 2, the guards: 6 of 6 green, 1,394 assertions, 0 failed.** sound 754, audiodev 73 (40 not run: scenes 4 to 7
need a listener, and were heard on 12-04 on this unchanged library), voice 143, window 89, gui 240, a11y 55. With them,
on the same folder: agentslots 264 and gpu 1,800.

**Check 3, the sweep.** The 784 programs on the wave-5 folder against the wave-4 run: **716 the same, 66 different,
2 with nothing to compare.** 64 of the 66 differed between waves 3 and 4 as well and are explained in `WAVE-4.md`; the
other two (`global/find_needle_first`, `system/secretstore`) differ in the timer's wording. Two programs changed their
exit code: `number/numeric_umap_resident` passes where wave 4's run failed its timing gate, and `perf/engine_senses`
failed two assertions once and passed when rerun, on the same library: a CPU reading under one 15.6 ms tick of the
Windows clock reads 0 (`WAVE-1.md`).

The 51 device programs on the wave-4 and the wave-5 folders: **44 the same, 7 different, every exit code the same.**
Six of the seven print a live measurement of a device or of time -- frames played (73,984 against 73,472), a captured
peak, blocks late (193 and 194 of 200), ring stalls, the synthesis's share of a phrase, and the loop cycle a change was
posted to in `sound_mu3`. The seventh, `sound_graph`, prints the library's own allocation counter: the Rust graph's
preparation makes 9 allocations where the Zig's makes 12, and the program's assertion, that 200 render blocks
allocate exactly nothing, holds on both. Five gui and window programs stop at the same statement on both engines, as
in `SWITCH-READY.md`.

**Wave 5 is ready to switch: the guards are green, no program stands against it, and every output a person perceives is
the same bytes as the one perceived on 12-04 or as the Zig's. stz_sound's listening file was heard by the
Principal and every sound is correct.**

Evidence: `guard/results/wave5-rehearsal-evidence.txt`.

## A seventh group: stz_camera (RUST-CAMERA-01, ported 2026-12-23)

stz_camera is new on main since the wave was prepared (stzlib 76eefea31, corrected at c2a9de769). Its Rust is `camera/`,
and it joins this wave: it is a device, and its last check is a person who looks at a picture from a real camera. The
build's list gains `stz_camera`. The build from e3d77d24a is older than the camera and does not hold it.

| Check | Zig | Rust |
|---|---|---|
| `guard/camera_guard.haro`, frozen before the Rust existed, 111 assertions on the test camera | 104 | 111 |
| the library's own `camera_narrated`, three runs each | 55 of 55 | 55 of 55 |
| the machine's list of cameras, names and ids | one camera | the same text |
| 200 cameras opened, read and closed | none left open | none left open |
| unit tests | 5 | 8 on Windows, 6 on Ubuntu |

The seven the Zig misses are the seam's input rule: a fraction, a text for a number, a wrong number of arguments.

- **How the camera is given back.** A device is shared by its slot and its reading thread, and `close` lets the slot's
  share go first, so the driver is always told on the thread that reads it. A driver that never answers holds that
  thread and not the program: `close` waits three seconds, as the Zig does since c2a9de769.
- **One difference.** Media Foundation's three libraries are loaded on first use, since the toolchain has no import
  library for them. On a Windows without them the Zig library does not load; this one loads, lists no camera, says why,
  and keeps the test camera.
- **What was written by hand** (vtable slots, structure offsets, ioctl numbers) was read from the headers by the two
  programs in `camera/check/`; the Linux sizes and offsets are asserted when the crate is compiled.
- **On a real webcam** (Windows, `camera_live.haro`, on the Principal's yes): 1280 by 720 at 30 a second, frames stamped
  by the camera, every exposure and gain asked for was held, and it turned off, on and off again. The run's one picture
  was kept on the machine and not published, since it shows a person. The Principal
  looked at it on 2026-12-23: "It looks right".
- **Not run:** a real camera on Linux.

Evidence: `guard/results/camera.txt`.

## Files that lie (RUST-READERFLAGS-01, 2026-12-25)

stz_sound, stz_audiodev and stz_gui are taken from the commit that adds this section or a later one: before it, a WAV
could end the program or never return. The record is `guard/results/readerflags.txt`.

## Brought up to date, with the last three groups (2026-12-30)

**The wave has ten groups now**: the six above, stz_camera, and stz_locale, stz_resilience and stz_timeline, which wave 2
left in Zig for three tests of the library. With them, no library of the shared folder comes from Zig any more, apart from
stz_softanzuter, the old name of stz_agentslots, kept beside it for one release.

**The three rows are settled in the library by this desk**, as stz_reactor's was:

- `reflect/engine_panics` and `security/stale_handle` take either engine's words for a refusal (RUST-SWITCHWORDS-01: the
  Rust keeps its own).
- `stzEngineTimeline.AddEvent` takes the whole part of a time itself, so 2.5 is 2, as its test says; the Rust refuses a
  fraction (STZLIB-REFUSEDARGS-01 c).

**The count, corrected.** `WAVE-4.md` says 89 of 97 groups ran in Rust in the shared engine on 2026-12-29. Read from the
files, 87 do: every library of the folder was searched for the marks a Rust build leaves. Nine groups are still Zig there,
and stz_wasm, the 97th, is Rust and built for the browser, not for this folder. stz_camera is in no list of 97 and is not in
the shared folder yet.

**Built** by this desk from stzlib bb53bdecf, whose Rust sources for these groups are main's of today:

| library | SHA-256 | its guard |
|---|---|---|
| stz_sound | 35cba9f315f82dc68e1bbfc230a4c8d691c6b1419fa5ff774129dafa6f557318 | 754 of 754 |
| stz_audiodev | 7fe8ca53218cf0ce5aecbf7e8b375ea1b3db13d91153b3b4a6c7bcfec64c9d05 | 73, and 40 that need a listener |
| stz_voice | 1c1a1e9263f8b45ffe0c55915505e6f10d9c4685302a2f7a272eee4f2c34c052 | 143 of 143 |
| stz_window | d87a0e64ec9354778bb3d89937e7432aa2db169be740ab0da04aa39c70a8a808 | needs a person |
| stz_gui | eec75fa93972b2e1557bcf850b91d341ca757a706d59b8895f5f5de858477825 | 240 of 240 |
| stz_a11y | dbd0049f86b52372e160c56ee9cd79ad9295b7c27788f45cedc43267f7b1298d | needs a person |
| stz_camera | f4089b19bc3f5c9b9ee9b1a2ff816fbe67cd0e2e7f4fac8256af88ae8da2ff32 | 111 of 111 |
| stz_locale | 82793962b1b95ce0996b75c3b196e6300e4b2edefa6242b9e5ac0c2e15a888b4 | 98 of 98 |
| stz_resilience | 0be7547e6beeb3eb048756d4a10938e88ce878a722ebefefae42ecb5aa0577a6 | 117 of 117 |
| stz_timeline | 336484537fb550c63020ee89382b3eb0993934806b7a3bb999fa9240805faa8f | 106 of 106 |

- **Unit tests**: 30 in the seven groups that make no sound and open no window.
- **Library programs**: 44 that make no sound and open no window, on the shared engine and on the same engine with the ten:
  every exit code and every line the same, apart from numbers such as times. (stz_camera, which the shared engine lacks, was
  compared with the staged Zig one.) `engine_panics` stops at the same early line on both, because the statistics class no
  longer lets a test read its engine handle; its locale part was run alone and passes on both.
- **What a person perceived carries over as bytes.** The sounds' file is the one heard on 2026-12-20 (23d64fcc...); the gui's
  picture is the one seen on 2026-12-04 (4b369911...); the four voice files are the same from the shared Zig, from this
  Rust and from the rehearsal of 2026-12-20, so the listener's change of 2026-12-27 moved no spoken sound.

**What is left before the switch:** with a person at the machine, window_guard, a11y_guard with Narrator on, scenes 4 to 7 of
audiodev_guard, and the 25 programs that play, speak, record or open a window; then the staging, the guards there, and the
copy. None of these was run at night without a word.

## stz_http refuses private addresses: reviewed (2026-12-30)

The security desk's change (stzlib 7c03267f4, RADAR-AGENTDOOR-01 (d)) was read and built by this desk from 493376cca:

| library | SHA-256 |
|---|---|
| stz_http | f81acaff8e90685192c27e21067083d5f808deaa0972af9233411b23b20c50bb |

- One function makes every connection of the client, and it judges the address it connects to; a kept connection is judged
  too, and a setting that cannot be read fails the request.
- **The ranges were compared with IANA's two special-purpose registries, read the same day.** Every range they mark as not
  globally reachable is refused, in IPv4 and in IPv6. A few small ones they mark reachable are refused too (192.0.0.9,
  192.0.0.10, and parts of 2001::/23): services no web page lives on.
- http_guard 283 of 283, http_h2 107 of 107, 28 unit tests, public_address_narrated 65 of 65.
- **Outside this change:** stzWebSocket.Connect asks none of the checks stzHttpClient asks (the shut door, a found
  credential, a private address). Reported to the security desk.

## Heard and seen on this build (2026-12-30)

The Principal was at the machine and ran the live checks on the ten libraries of the table above; the words and the measures
are in `guard/results/wave5-live-evidence.txt`.

| check | instruments | the Principal |
|---|---|---|
| window_guard | 89 of 89 | "Yes, all three" windows |
| a11y_guard, Narrator on | 55 of 55 | "Yes, both": the window and the button Save |
| audiodev_guard, the two tones | 113 of 113, twice | "Same" pitch and length |
| ...the three beeps | the same runs | "Three whole beeps" |
| ...the lines printed with the beeps, and the ten notes | the same runs | **not perceived yet**: "I don't remember", after a second playing |

**The 25 programs that play, speak, record or open a window** ran on the shared engine and on the same engine with the ten:
every exit code is 0 and every line is the same, apart from numbers such as times. With the 44 silent ones, 69 programs.
graphics/window_narrated took 47 s in its first run on the Rust against 18 s on the Zig; run again in turn, 8.9 and 7.4 s
on the Zig, 6.6 and 11.4 s on the Rust, so the first figure was the first run's.

Unit tests of the last three groups, same day: stz_gui 9 of 9; stz_window and stz_a11y have none of their own, as stz_audiodev and
stz_voice have none: their guards are their tests. With the 30 above, 39.

**Later the same day**, each scene was played alone. The ten notes: "Once, low to high", confirmed. The printed lines: "All at
the end", so the Principal saw them late. Timed with the volume at zero, the lines leave the program half a second apart, as
the beeps do, on the Rust and on the Zig alike (0.44, 0.90, 1.41 s against 0.59, 1.05, 1.55 s). The port changed nothing there.
The delay arises after the program, on the way to the screen; the app's terminal panel is suspected and not proven.
**P4 is therefore not confirmed by a person.**

**P4 confirmed, the same day**: in an ordinary PowerShell window the Principal saw each line "With the beeps". The lateness was
seen only in the desktop app's terminal panel. Every question of wave 5 for a person is now answered, and each answer is right.

## The staging folder, checked (2026-12-30)

The Haro desk built the thirteen from stzlib 9fb2cd3de. Eleven had the published sums. **Two did not, and the published ones
were wrong**: this desk's stz_audiodev was compiled on 2026-12-25 and its stz_camera on 2026-12-27, before the last changes of
the seam, and both were published as built on the 30th. Built again from nothing, both give the Haro desk's bytes; the table
above now holds those sums. **So the stz_audiodev the Principal heard was the older one**, with the same sound code and an
older seam.

| guard, on the staging folder | result |
|---|---|
| sound, gui, voice, camera | 754, 240, 143, 111: all passed |
| locale, resilience, timeline | 98, 117, 106: all passed |
| http_guard, http_h2 | 283, 107: all passed |
| neural_guard (heavy), neural_arithmetic, neural_nomemory | 1,338, 18, 87: all passed |
| matrix_guard | 471: all passed |
| audiodev_guard | 73 passed, 40 need a listener |
| window_guard, a11y_guard | open windows: not run there yet |

**neural_nomemory failed 8 of 87 at first, and the fault was in the guard.** A child fills the memory before it asks the
library; at the four lowest levels the filler itself was refused by stz_bytes, because a process used some megabytes more
than the day before. The filler is now asked for again a megabyte smaller until it is given, so the library is always
reached. On the shared stz_neural, not yet repaired, the same guard still fails 53 of the 81 of its cases 1, 2 and 4 to 7.

**44 silent library programs** give the same results as on the shared engine, with all thirteen and with the first seven
only.

**The verdict.** Cleared for the copy: stz_neural, stz_matrix, stz_http, stz_camera, stz_locale, stz_resilience and
stz_timeline. **Held together, for one short run with a person on the staged bytes**: stz_sound, stz_audiodev, stz_voice,
stz_window, stz_gui and stz_a11y.

## The last six are cleared (2026-12-30)

The Principal ran the live checks on the staged files themselves, haro v0.97.4, in an ordinary PowerShell window: window_guard
89 of 89, "All three"; a11y_guard 55 of 55; audiodev_guard 113 of 113, the tones "Same", the beeps "Whole, lines with them",
the ten notes "Once, low to high". Narrator was off in this run; stz_a11y is byte for byte the file it was heard on before.

**The 25 device programs, on the staged files**: 24 give the results of the night before. gui/gui_scene stops, on the shared
Zig engine too, and the engine is not the cause: the test defines a `Near` of four values, and `StzPlainNumber`
(list/stzListFunc.haro) calls Haro's built-in `Near` with three, so it reaches the test's. haro v0.97.3 hid this for a
library kept by `haro prefix`; v0.97.4 does not. With the test's helper renamed it gives last night's results. Any program
that defines a `Near` of its own meets this: reported to the desk that moves the library to Haro.

**Cleared for the copy, together**: stz_sound, stz_audiodev, stz_voice, stz_window, stz_gui and stz_a11y.
The seven of the first list are in the shared engine, compared the same day: the staged bytes.

## All thirteen are in the shared engine (2026-12-30, 19:11)

The Haro desk copied the last six at 19:11:37. This desk compared all thirteen shared files with the staged ones: the same
bytes. 93 of the 94 libraries there are built from Rust; the 94th is the old stz_softanzuter. The week of S5 runs from here.

## stz_voice says where each word falls (2026-12-31, VOICE-WORDS-SHARE-01)

One name more, stzenginevoicelastwords, written by the sound desk. **Cleared at stzlib dff53df75**:

    f9296dcec1e5d0ac93d0132a27921cd7461a06e2c6218d2cfbd689561ba57b28  stz_voice.dll  379,904 bytes

It takes the place of 1c1a1e92... in the shared engine. Built twice here, in two folders, with the same bytes.

- The first version, 6d6ee5a6f, was not cleared: a date could give two rows, its year inside it. The sound desk repaired it
  and put both orders of a date, a long number and a formula into the guard first.
- voice_words 32 of 32, voice_guard 143 of 143, seven unit tests; the seam gate: 37 names in place and 1 added.
- 28 sounds, 14 texts by the two voices of this machine: the same bytes as the library before. A text of 400 words takes as
  long as before.
- 42 written forms, 21 by each voice: no row begins inside another.
- Not run: cargo clippy and cargo fmt, absent from this toolchain.

The voices themselves report some neighbours as one word ("3,14 et" in French, "100 1000000" in English), and no Arabic word.

**On the staging folder, the same day**: the Haro desk's file has the published sum, voice_words 32 of 32 and voice_guard 143 of
143, haro v0.97.6. It may be copied.

It is in the shared engine since 16:53 the same day, the same bytes; sound_spoken_text_narrated passes there, 59 of 59.

## Five libraries that refuse too much at once (2026-12-31, READBOUND-SHARE-01)

The security desk gave each reader of outside bytes a limit (base/security/READ_LIMITS.md). Read here and **cleared at stzlib
5e0e5c82c**:

    abc56b98840650def202dc7f0faa171c1937cba09ce714a387ddeab20b097464  stz_http.dll  1,520,128 bytes
    c6b8301601a1be864e9f85703a5a21230f6c2cbe7bc5b816bd9fc2a3ac940a8a  stz_pool.dll  1,305,600 bytes
    3600658c7c5e59acfa030beefd6741a021b4e32434b89d884d16ae143243ab12  stz_reactor.dll  1,669,120 bytes
    b63ab7d208e839b3bc60ef464e794de43ab29abd1fb59cdaa168d0bf7e20cbdf  stz_ws.dll  1,475,584 bytes
    18b37f961d70de15608bb14716ab6f3ca537d0d6ec5e7cc2e4cede02a41d9e01  stz_image.dll  1,536,512 bytes

Built twice, the second time under another path, with the same bytes.

- Frozen guards: http 283, http_h2 107, pool 126, reactor 208, ws 258, image 558; 125 unit tests; read_bound_narrated 21 of
  21, where the shared engine fails 13.
- 733 pictures of this repository open to the same pixels. A web server answers eleven honest forms of request, 500 at once, a
  body of almost 8 MB, one byte at a time and 400 requests of a node client as before. It turns away a length written "+5"
  and a body in chunks, which the version before took for two requests.
- 137 library programs that use the network or pictures: no difference but times, ports and identifiers. Twelve or so fail on
  both engines alike, for reasons of their own or of the test copy, and show nothing.

**What a program can notice**: a web request of the pool ends at 16 MB or two minutes, where it had no limit; the web server
closes a request in chunks; a picture of more than 200 million dots is refused.

The reactor crate had not built since 7c03267f4, which this desk had read and passed on 2026-12-30: it had built stz_http alone.
A change to http/src is a change to stz_reactor, which compiles the same files.

The five are in the shared engine since 20:45 the same day, the same bytes; the guards are green on the staging folder too.

## Four libraries after them (2026-12-31, AGENTDOOR-READ-01 and the picture limits)

**Cleared at the commit that adds this section**:

    cca98aefe30b1dddb427de87bbd98f755447b0fe39b25d017c6d0c70b110993d  stz_reactor.dll  1,677,312 bytes
    7f8ca8b550e1dcab9374753163f5f29e5636f635b2ee97b02f72d2f50b26dbfb  stz_ws.dll  1,475,584 bytes
    064b0f122516a7086607962e3b9c5ee02f310d12b61fde6eb46ea464654f9ed0  stz_gpu.dll  3,633,664 bytes
    732f11bfc49a54f2e99366935506e04f5d29a2689e78c643b34d00d9a000e952  stz_neural.dll  4,803,072 bytes

Built twice, the second time under another path, with the same bytes.

- **stz_reactor and stz_ws** (stzlib 3e8ba948d, the security desk) replace the two of the section above. The reactor gives a
  caller's address with each event (stzenginereactorserverlastpeer, one name added, last), at most 64 MB wait over all the
  connections of one listener, and a WebSocket whose send was cut answers that it is not open. Guards: reactor 208, ws 258;
  64 unit tests; 115 library programs that use the network, no difference from the shared engine.
- **stz_gpu and stz_neural** take stz_image's two limits: more than 200 million dots are refused from the header, and stb_image
  has an allowance of memory from what the header declares. The wrapper that counts it is written once, by stz_cbuild. A refused
  texture is the empty list, as an unreadable file was; the text reader says "the image is too large". Guards: gpu 1,800,
  neural 1,338; 192 unit tests; 733 pictures open to the same pixels in stz_gpu; the five programs that read text from
  pictures give the same answers. A PNG of 400 KB that opens into 400 MB, and a BMP of 54 bytes that declares 210 million
  dots, are refused in 50 ms or less.

stz_gui opens no picture file.

The four are in the shared engine since 22:25 the same day, the same bytes, after their guards were green on the staging folder
(208, 258, 1,800 and 1,338). The S5 week does not start again: these files add limits and one name.

## stz_stats gains twelve complex functions (2027-01-01, MATH-TRIG-CUT-01)

**Cleared**, from stzlib 2f535aee4 (the code is 44d4b3865, by stzlib-math):

    d5ec95374a3b3d8981ef87072bbbc9064f1a0743326dfeee85b9365f79d29094  stz_stats.dll  1,584,640 bytes

Built twice, the second time under another path, with the same bytes, which are also those of stzlib-math's build.

- Twelve names added after the 217 of before, which keep their order: sin, cos, tan, sinh, cosh, tanh of a complex number and
  their six inverses. The Zig library never had them.
- Frozen guard 1,262 of 1,262, the graphics-card scene included; 185 unit tests; the four complex programs 37, 25, 12 and 13.
- 2,399 points, beside 1, -1, i and -i, on both sides of every cut, very small and very large, against values computed to 140
  digits or more without Python's cmath: the worst error of a result is 6.6e-16 of its size; no result is on the wrong side of
  a cut; 1,016 zero parts have cmath's sign; the refusals are those the exact values call for.

It is in the shared engine since 01:54 the same day, the same bytes, after the guard was green on the staging folder (1,262 of 1,262).
