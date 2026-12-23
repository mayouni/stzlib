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

    python engine/build_engine.py --staging --build --rust=<waves 1 to 4>,stz_sound,stz_audiodev,stz_voice,stz_window,stz_gui,stz_a11y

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
two voices. **None of those five crates has changed since** (no commit touches window, gui, a11y, audiodev or voice
after 251b11666; stz_gui's copy of gpu_text.rs changed only in the glyph-outline numbers, which stz_gui never writes).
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

## A seventh group, owed: stz_camera (RUST-CAMERA-01, 2026-12-23)

stz_camera is new on main (stzlib 76eefea31, corrected at c2a9de769) and has no Rust. It belongs to this wave: it is a
device, and its last check is a person who looks at a picture from a real camera.

- **Size:** 979 lines of `src/camera.zig` and a bridge of 15 names. It vendors nothing: Media Foundation on Windows,
  V4L2 on Linux, and a test camera that needs no device.
- **Names:** `tools/names_check.haro` on main at c2a9de769 finds 3,199 names, 15 the Rust does not have. The 15 are this
  library's; nothing else is missing.
- **The switch until then:** stz_camera stays Zig in a mixed build, as every group not in `--rust=` does. Waves 1 to 4
  do not wait for it. The build from e3d77d24a, passed for part 3a, is older than stz_camera and does not hold it.
- **Its checks when ported:** a frozen guard on the test camera, run on the Zig and the Rust, with c2a9de769's case in it
  (turning a camera off never holds the program); then a frame from the real webcam, on the Principal's yes.
