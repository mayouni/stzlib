# SOFTANZA VOICE PLAN — analysis and phased plan (VC0–VC6)

Status: PLAN OF RECORD, written 2026-08-13, **after VC0 and against its
numbers**. Sibling of `SOFTANZA_SOUND_PLAN.md` (SN0–SN6 closed, plus the SOUND
SEMANTICS section), and it inherits that plan's working discipline verbatim —
measure before believing anything including this document, kill criteria before
numbers, guards that assert the mechanism, a bounded record that counts what it
drops, engine-first, and CI that has no hardware.

---

## 0. The correction this plan begins with

`SOFTANZA_SOUND_PLAN.md` §4 rules speech out of scope: *"speech synthesis or
recognition (the last two would be NEURAL-tier work riding ggml, not this
plane's)."*

**That sentence is wrong as written, and this plan exists because it was
wrong.** It is true of NEURAL synthesis — a model, a download, a licence, a GPU
budget. It is not true of the synthesiser that every desktop operating system
already ships and has shipped for twenty years. Windows has SAPI; macOS has
AVSpeechSynthesizer and `say`; every modern browser has `speechSynthesis`.
A platform voice is an **OS service**, exactly like the audio device this plane
already vendors a library to reach — and the plane's own FACT 3 (a per-OS DLL
beside a portable one) is already the right shape for it.

The exclusion was not a measured decision. It was a category error: *speech*
was filed under *machine learning* because the state of the art in speech is
machine learning. VC0 measured what the platform gives away for free, and the
answer changed the scope.

**What stays out:** neural TTS and neural ASR (a model riding ggml, on the
NEURAL tier), voice cloning, speaker identification, and emotion inference.
Those are a different plane with a different owner, and §6.2 of
`stzzui/doc/THE-SECOND-FOUNDING.md` is right that voice-as-paradigm is not this
plane's to legislate. What this plan claims is narrower and concrete: **the
platform can speak and partly listen, and the sound plane can already hold what
it produces.**

---

## 1. The architecture, in one sentence

**Speech is not a new plane. It is two doors on the plane that exists** — because
a platform voice renders to a *buffer*, and a buffer is a `stzSound`.

That is the whole design, and VC0 proved it rather than assumed it. Once a
synthesised phrase is an ordinary sample buffer, every verb the sound plane
already owns applies to speech with no speech-awareness anywhere:

```ring
oSay = StzVoiceQ().ToSoundOf("The disk is nearly full")   # -> a stzSound

oSay.Loudness()                    # SN5's LUFS
oSay.LoudnessOfSupport()           # SS2's instrument
oSay.ToOnsets()                    # 31 events on a 5.4 s sentence
oG.AddSound(oSay)                  # a source node, like any other
oG.AddFilterOn(:voice, :LowPass, 1800, 0.9)      # a telephone
oP.DrawSpectrogram(oSay.ToSpectrogram(), 8000)   # the gallery's own plot
oTransport.Play()                                # SN6's clock
```

### 1.1 The four transforms, and the two that were missing

|  | transform | owner | status |
|---|---|---|---|
| text → sound | **synthesise** | platform (SAPI / AVSpeech / Web Speech) | **VC0: GO** |
| sound → text | **recognise** | platform, partial; neural beyond that | **VC0: partial, measured** |
| data → sound | sonify | this library (graph, earcons) | closed — SN0–SN6, SS1–SS2 |
| sound → data | analyse | this library (SN5 grids) | closed |

The symmetry is the point. **The plane already goes both ways for DATA; this
plan makes it go both ways for LANGUAGE.** And the four compose: a recognised
phrase is text, text is a meaning, a meaning renders to a colour and an earcon
and a phrase — which closes a loop that currently stops at the speaker.

### 1.2 The pieces, and why each is where it is

| piece | what it is | why there |
|---|---|---|
| `stz_voice.dll` | per-OS synthesis + recognition | FACT 3, exactly as `stz_audiodev.dll`. A voice is a per-OS service; the portable tier must not link it |
| `stzVoice` | text → `stzSound`, and text → speaker | the declarative face; `To...` returns DATA, so `ToSoundOf` is the primary verb and speaking is the convenience |
| `stzListener` | `stzSound` / microphone → text | the other door. Reuses `stzMicrophone` for capture rather than opening its own input |
| `stzEarcons` gains `Say` | a meaning renders to a phrase too | §4, and it is where "one world" pays |

**No new sink, no new clock, no new ring.** A voice plays through SN6's
transport and SN3's device path, because it is a sound.

---

## 2. VC0 RESULTS — measured 2026-08-13. VERDICT: GO on both criteria

`engine/tools/voice_spike.zig`, run with `zig build voice-spike`. Measurement
only; nothing links it.

### 2.1 Can the ENGINE speak, with no .NET and no helper process?

**Yes.** `CoCreateInstance(CLSID_SpVoice, IID_ISpVoice)` from Zig, through
`@cImport("sapi.h")` — Zig ships MinGW's SAPI headers, so there is nothing to
vendor. The only link dependency is **ole32**. No model, no download, no cloud,
no PowerShell, no child process.

This mattered more than it sounds. A face that shells out to PowerShell is not
an engine capability: every other binding of this library would be left without
it, and the plane's engine-first law exists precisely to prevent that.

The GUIDs are written out as literals rather than linked from `sapi.lib` —
MinGW's import libraries do not carry them consistently, and a spike that fails
to *link* teaches nothing about whether the platform can speak.

### 2.2 Does a voice render to a BUFFER, or only to a speaker?

**To a buffer** — `ISpStream::BindToFile` + `ISpVoice::SetOutput`. This is the
architectural question and the answer is what makes §1 true. A voice that
reached only the speaker would be bolted to the side of the plane forever.

Format: **22050 Hz, 16-bit, mono.**

### 2.3 What it costs

An 8-second sentence, five runs after the first:

| | time | × realtime |
|---|---|---|
| **cold** (first call, includes engine start-up) | 63.9 ms | 124× |
| **warm** (avg of 5) | 15.0 ms | ~530× |
| warm, best | 14.7 ms | |

**Cold costs 4.3× warm.** Same trap SN0 found in `ma_device_start` (500 ms, with
callbacks running ahead of real time during it): *a voice tier must warm up out
of band, or its first word is late by whatever that is.*

Short phrases, which is what a semantic layer actually speaks:

| phrase | synthesis |
|---|---|
| "yes" | 2.6 ms |
| "disk full" | 3.6 ms |
| "the deployment finished successfully" | 8.3 ms |

**Synthesis is effectively free.** The cost of speech is not computing it.

### 2.4 The recognition asymmetry, which is the real design problem

| direction | installed on this machine |
|---|---|
| synthesis | **2 voices** — Microsoft Zira (en-US), Microsoft Hortense (fr-FR) |
| recognition | **1 recognizer** — MS-1036-80-DESK (**fr-FR only**) |

**This machine can SPEAK English and cannot HEAR it.** That asymmetry is not a
quirk to be smoothed over; it is the shape of the problem. A voice architecture
must express capability **per language and per direction**, and refuse rather
than substitute. Speaking French to an operator who asked for English is worse
than saying nothing.

The round trip closes where both directions exist:

```
"bonjour le monde"  --speak-->  WAV  --recognise-->  "Bonjour le monde"
                     13 ms                  271 ms, confidence 0.585
```

Locally. No cloud, no model. **Confidence 0.585 is the honest headline**: a
desktop dictation recognizer is usable for commands from a closed grammar and
unreliable for free dictation, and the number must travel with the text.

### 2.5 Two findings that would have become bugs

- **SAPI's WAV is not the textbook 44-byte layout.** Its `fmt ` chunk is
  **18 bytes** (a `WAVEFORMATEX` carries `cbSize`), so `data` begins at 46 and
  its length is at 42 — not 36 and 40. Reading the canonical offset gave a
  length taken from the sample stream, which reported *"34611 seconds of
  speech"* and *"526293× realtime"* from an 8-second file. **Any WAV reader in
  this plane must walk the chunks.**
- **A voice is 22050 Hz and BS.1770 refuses anything but 48000.** So a voice
  must be resampled before it can be measured for loudness, and the plane's
  resampler is better than a speech engine's (SN1 measured it) — which is the
  argument for asking SAPI for its native rate and resampling ourselves rather
  than making SAPI resample.

### 2.6 The claim of §1, tested rather than asserted

A synthesised sentence, loaded through the ordinary `stzSound` face:

| | |
|---|---|
| loads | 119,484 frames, 1 ch, 22050 Hz, 5.42 s, peak 0.61 |
| integrated loudness | −22.19 LUFS |
| support loudness (SS2) | −23.57 |
| dominant frequency | 433.59 Hz |
| onsets | **31** on one sentence — syllable-scale events |
| as a graph source | low-passed to 1.8 kHz and echoed: 5.42 s, peak 0.45 |
| drawn | `stzSoundPlot` produced a speech spectrogram with visible formants, harmonic stacks in the voiced segments and broadband consonant bursts |

**Nothing in that list is speech-aware.** That is the deliverable of VC0: the
"one world" claim is a buffer handoff, not a slogan.

---

## 3. The laws speech needs that sound does not

The sound semantics section established three laws for a semantic sound. Speech
needs four more, and one of them *repairs* a limitation that section had to
accept.

1. **Speech is SERIAL where sound is parallel.** Two earcons can overlap and
   still both be heard; two sentences cannot — the result is neither. So the
   priority contract for speech is **a queue**, not a drop (§4).

2. **Speech carries WHICH.** An earcon says *something happened*; a phrase says
   *what*. This is why speech does not strain the redundancy law but satisfies
   it: it is the channel that can name the thing.

3. **Speech is language, therefore localisation, therefore refusal.** A voice
   has a culture. "No voice for this language" is a **counted refusal**, never a
   silent substitution into a language the operator cannot read. This is the
   sound plan's requirement 4 — *the library's multilingual identity does not
   stop at the speaker* — becoming load-bearing rather than aspirational.

4. **THE TEXT IS THE PERSISTENT FORM OF THE SPEECH.** The semantics section's
   third law says a sound is not persistent, so anything the operator has a
   *right* to know cannot be delivered by sound alone. A phrase repairs this:
   its text remains after the sound is gone, and is re-requestable and
   re-readable. **Voice is the first auditory channel that can satisfy the Right
   to Understand on its own** — and it does so by not being only auditory.

And one that constrains recognition rather than synthesis:

5. **Listening is a microphone, therefore a consent — and possibly a cloud,
   therefore a disclosure.** Local-only is the default. A recognizer that
   reaches a network must say so before it opens, every time, and must be
   refusable. Windows' online speech path is exactly this case.

---

## 4. The semantic contract: how a meaning gains a voice

Decided here, per the session's brief, and not built until VC4.

```ring
oEar.Fire(:Danger)                       # the earcon alone -- unchanged
oEar.Say(:Danger, "disk nearly full")    # the earcon, THEN the phrase
oEar.SetVoiceLanguage("en-US")
```

**The earcon precedes the phrase, always.** The earcon is the alerting signal
and it is fast (200 ms, and its synthesis is already done); the phrase is the
content and it is slow. That ordering *is* the "sound reports / speech explains"
split, and inverting it wastes the only fast channel on a slow message.

**Speech QUEUES where an earcon DROPS.** The semantics section decided that a
displaced cue is dropped rather than queued, because a cue arriving after its
event lies about when something happened. A phrase is different: dropping it
loses **the only statement of what occurred**, while delaying it merely makes it
late. So:

| | earcon | phrase |
|---|---|---|
| displaced by higher priority | **dropped**, counted | **queued**, counted |
| same value inside the refractory window | one event | one event |
| queue bound | n/a | **bounded, and overflow is counted** (discipline rule 4) |

**Higher priority CANCELS lower-priority speech; it never interleaves.** A
danger phrase stops a success phrase mid-word. Two half-sentences are worse than
one sentence and a counted drop — and a listener cannot un-hear the first half.

**`:Muted` has no earcon and no phrase.** Silence remains its rendering.

**Speech is never a Rule 18 acknowledgement, and this is now doubly true.**
Synthesis is nearly free (2.6–8.3 ms), but it lands *on top of* the plane's
output latency — ~419 ms native, ~10 ms in a browser (SN6) — and on top of
whatever the queue holds. The screen acknowledges; the earcon corroborates; the
phrase explains. Three channels, three jobs, one declaration.

---

## 5. Phases, each with a kill criterion written before the numbers

**VC0 — the spike. CLOSED, GO** (§2).

**VC1 — `stz_voice.dll`, Windows first. CLOSED, see VC1 STATUS below.** Synthesis to a sample buffer through
the plane's own handle table (gen-keyed, like `stz_sound.dll`), voice
enumeration with language tags, SSML prosody, and a counted refusal for every
absent capability. Cross-compile-checked for macOS and Linux; runtime-verified
on Windows only, and stated as such.
*Kill:* if a voice cannot be delivered as an in-memory buffer without a
temporary file, the seam is a file path rather than a sample handle, and §1's
claim weakens to "a voice is a file" — which would be worth knowing before a
face is designed around it.

**VC2 — `stzVoice`, the declarative face. CLOSED, see VC2 STATUS below.** `ToSoundOf(text)` as the primary
verb; `Say(text)` as the convenience that goes through SN6's transport. Language
selection, rate and pitch, and a warm-up call so the 4.3× cold cost is paid
before the first word rather than during it.
*Kill:* if a warmed voice cannot start a short phrase within the plane's own
output latency, speech cannot be interactive on this tier and the face must say
so in its own documentation rather than in a footnote.

**VC3 — `stzListener`, and the honest capability matrix. CLOSED, see VC3 STATUS below. The kill criterion FIRED: closed-grammar only.** Recognition from a
buffer and from `stzMicrophone`, a closed grammar as well as free dictation,
confidence returned WITH every result, and per-language/per-direction capability
reporting. Local-only by default; any network path disclosed and refusable.
*Kill:* if free dictation on the platform recognizer cannot beat a stated
confidence on a stated phrase set, `stzListener` ships **closed-grammar only** —
commands, not transcription — and free dictation is deferred to the neural tier
rather than shipped unreliable.

**VC4 — the semantic bridge.** §4's contract: `Say`, the queue, cancellation,
and a meaning rendering to colour + earcon + phrase from one declaration.
*Kill:* if a phrase and an earcon cannot be composed without the earcon being
masked or the phrase being clipped, the bridge is two systems sharing a speaker
and should be documented as such rather than presented as one.

**VC5 — the browser tier.** `speechSynthesis` and `SpeechRecognition` behind the
same faces, so a declaration moves between tiers unchanged. SN6 already proved
the browser is the lower-latency sink (10.0 ms against 419 ms).
*Kill:* if the browser's voice list cannot be reconciled with the native one
into a single capability model, the faces expose the tiers separately and the
"one world" claim is limited to the native tier in writing.

**VC6 — the convergence.** A spoken transport (say the position), a sonified +
spoken analysis, and the loop §1.1 names: recognised phrase → meaning → colour +
earcon + phrase.
*Kill:* if the loop needs a step outside these faces to close, it is a demo
rather than an architecture, and the missing step is named.

---

## 6. Risks, named now

- **Scope gravity is worse here than in sound.** Speech invites dialogue
  management, wake words, intent parsing, barge-in, and voice UI as a paradigm.
  OUT until asked, in writing: all of it. §6.2 of THE-SECOND-FOUNDING is right
  that voice-as-paradigm has a separate owner.
- **The platform is not uniform and cannot be made to look uniform.** Two voices
  and one recognizer on this machine, in two different languages. A face that
  hides that will produce an application that speaks the wrong language to the
  wrong operator. Capability is REPORTED, per language, per direction.
- **Confidence is not accuracy.** 0.585 on a clean synthesised phrase is a
  warning about free dictation, not a score to be displayed as a percentage.
- **Recognition is the privacy boundary of this whole library.** An always-open
  microphone is a different product from a library. Consent is per-session and
  explicit, and the microphone's state must be visible — which is Rule 82,
  visible state, in the one place where invisibility would be indefensible.
- **A voice is 22050 Hz.** Every measurement path must resample first, and every
  guard that forgets will read −1000 LUFS and blame the wrong thing.

---

## VC1 STATUS — 2026-08-13. The voice DLL stands, and the kill criterion cleared

`stz_voice.dll`, the plane's third DLL. `engine/src/voice.zig` +
`ring_bridge_voice.zig` + `stz_voice_entry.zig`, loaded by
`engine/stz_voice.ring`. Guard: `base/test/sound/sound_voice_narrated.ring`
(**49**), plus **8 Zig tests** in `voice.zig`.

### The kill criterion, cleared

> *if a voice cannot be delivered as an IN-MEMORY buffer without a temporary
> file, the seam is a file path rather than a sample handle, and §1's claim
> weakens from "a voice IS a stzSound" to "a voice is a file".*

**It is a buffer.** `CreateStreamOnHGlobal` gives an `IStream` in memory,
`ISpStream::SetBaseStream` points SAPI at it, `GetHGlobalFromStream` reads the
samples back. No path, no temporary, nothing to clean up, and nothing to fail on
a read-only volume. Measured end to end: a 52-character sentence became
**239,012 bytes in 81 ms**, crossed into the sample tier, and came back as a
`stzSound` of 119,484 frames at 22050 Hz, 5.42 s, peak 0.61 — which then
resampled, measured **−23.57** on SS2's support loudness, reported **31 onsets**,
went into a graph as a source, came out low-passed, and produced a spectrogram.
**Nothing in that chain is speech-aware.**

### How a voice crosses the DLL boundary

It cannot hand over a sample handle: the buffer table lives in `stz_sound.dll`
and a handle from one DLL is meaningless in another. Same constraint SN3 solved
for the ring, same answer — **bytes cross, a handle never does**:

```ring
nV = StzEngineVoiceOpen()
StzEngineVoiceSpeak(nV, "the disk is nearly full")
nBuf = StzEngineSoundLoadMemory(StzEngineVoiceLastBytes(nV))   # a stzSound
```

**The bytes cross as a RING STRING, and the first cut got this wrong.** It
returned the ADDRESS and the length and expected the caller to pass both to
`LoadMemory` — which takes a Ring string, not a pointer, so the call **crashed
the interpreter**. A Ring string is length-delimited and byte-safe, which makes
it the language's own carrier for a block of bytes, and it means no address ever
appears in a script. The address accessor survives as a diagnostic and is
documented as not the path to use.

**The WAV is emitted in the CANONICAL layout — `fmt ` at 16, `data` at 36** —
deliberately not the 18-byte `WAVEFORMATEX` form SAPI's own files use. VC0 lost
an afternoon to that: a reader trusting the textbook offsets took a data length
out of the sample stream and reported *34,611 seconds of speech* from an
8-second file. Emitting the canonical form makes every reader right, including
the naive one.

### A finding that became a feature: the platform does not validate SSML

Handed `<speak><prosody rate='fast'>unclosed`, SAPI produced **byte-for-byte the
same audio as the bare word "unclosed"** — it neither refused nor read the tags
aloud. It silently discarded the markup. Mercifully it does not speak the tags;
unhelpfully, a typo in an attribute means the prosody simply does not happen and
the caller is never told.

That is the same failure this tier already refuses to tolerate for an
out-of-range rate: **a setting that silently does nothing is worse than one that
is visibly limited.** So SSML is checked here — minimally, and stated as minimal
rather than sold as a validating parser — and a failure is a counted refusal with
the fault named ("a tag was left unclosed", "a closing tag that does not match",
"no `<speak>` root"). The guard's negative sibling is the one that matters: a
real document with a namespace, attributes and a self-closing `<break/>` is
ACCEPTED and counts no refusal, because a validator that rejects valid input is a
worse defect than the leniency it covers.

And prosody is asserted to *work*, not merely to be accepted: `rate="-20%"`
produced 97,252 bytes against 80,272 for the same words unmarked.

### What it reports rather than hides

- **The format**, so a caller never guesses and never parses a header:
  22050 Hz, 1 channel, 16-bit. The guard asserts it is **not** 48 kHz, because
  BS.1770 loudness refuses anything else and a voice must be resampled first.
- **The installed voices**, with a counted refusal for an index that does not
  exist. On this machine: *Microsoft Hortense Desktop – French* and *Microsoft
  Zira Desktop – English (United States)*.
- **Clamping**: SAPI takes rate −10..10 and volume 0..100 and ignores anything
  else. Out-of-range is clamped **and reported** ("rate 99 clamped to 10").
- **Gen-keyed handles**, as `sound.zig` does: freeing bumps the generation, and
  a stale id is refused by every entry point and COUNTED. Guarded both ways —
  four stale hits on a dead handle, zero on a live one.
- **Selecting a voice changes the samples.** Two voices, same words, 80,056
  against 75,422 bytes. If those matched, `SetVoice` did nothing and the failure
  was silent.

### Portability, measured rather than claimed

| target | `stz_voice` | for comparison, `stz_audiodev` |
|---|---|---|
| x86_64-windows | **OK**, runtime-verified | OK |
| x86_64-linux-gnu | **OK** (compiles) | OK |
| x86_64-macos | **OK** (compiles) | **FAIL** (CoreAudio headers) |
| aarch64-macos | **OK** (compiles) | **FAIL** |

**Better than the device tier**, and for a structural reason: the platform
dependency sits behind a `comptime` branch on the OS tag rather than in a
vendored C library, so a non-Windows build simply has no SAPI import and the tier
refuses at runtime with a message. **Runtime-verified on Windows only** —
AVSpeechSynthesizer and espeak-ng are unbuilt, and `isAvailable()` returns FALSE
rather than pretending.

It vendors **nothing**. SAPI ships with Windows and Zig already carries MinGW's
`sapi.h`, so the whole dependency is `ole32` for COM.

### What VC1 did NOT do

- **No face.** `stzVoice` is VC2. Everything above is reachable only through
  `StzEngineVoice*`, which is deliberate: the DLL earns its own guards before a
  face is designed on top of it.
- **No language selection by tag.** `selectVoice` takes an index, because that is
  what the platform reports. Asking for `"en-US"` and getting a counted refusal
  when it is absent is VC2's job, and it is the job that matters most — capability
  is per language and per direction.
- **No recognition.** VC3, and it is an order more COM surface: `ISpRecognizer`
  needs a recognizer, a context, a grammar and an event loop.
- **No warm-up call.** VC0 measured cold at **4.3×** warm, and VC2's kill
  criterion is about exactly that. The tier does not yet let a caller pay that
  cost out of band.

### Plane totals

**402 Ring assertions across twelve guards**; 8 Zig tests in `voice.zig`, plus
the sound plane's 108.

---

## VC2 STATUS — 2026-08-13. The face, and the kill criterion answers a better question

`base/sound/stzVoice.ring`, registered in `stzBase.ring`. Guard:
`base/test/sound/sound_voiceface_narrated.ring` (**44**), plus an audible demo,
`sound_voice_demo.ring`.

```ring
oV = StzVoiceQ()
oSay = oV.ToSoundOf("The disk is nearly full")   # -> a stzSound
oV.Say("The disk is nearly full")                # or just say it
oV.UseLanguage("fr-FR")                          # refused if absent
```

### `ToSoundOf` is the primary verb, and that ordering IS the architecture

`To...` returns DATA, per the house law — and the data is a `stzSound`, which is
what makes every verb this plane owns apply to speech. A face whose primary verb
were `Say` would make speech a dead end. Guarded: a synthesised sentence
resamples, measures **−21.24** on SS2's instrument, reports **21 onsets**, goes
into a graph, comes back low-passed and echoed, and draws a spectrogram —
**none of which knows it is speech.**

`Say` is the convenience (synchronous, one line for a script) and
`ToTransportOf` is the non-blocking path through SN6's transport.

### The kill criterion, and it answers a better question than it asked

> *if a warmed voice cannot start a short phrase within the plane's own output
> latency, speech cannot be interactive on this tier and the face must say so in
> its own documentation rather than in a footnote.*

Measured, warmed:

| | |
|---|---|
| synthesising "disk full" | **8 ms** |
| the plane's native output latency (S.5) | **~419 ms** |
| synthesis, as a share of it | **1.9%** |

A fresh voice: **23 ms** for the first phrase, **6 ms** for the second — the
4.3× cold cost VC0 measured, reproduced through the face, and `WarmUp()` exists
to pay it when the program starts rather than mid-sentence.

**So the criterion passes, and the passing is not the finding.** Synthesis is
under two percent of the delay: **speech is not late because it is computed, it
is late because the audio path is long — and that was true before a voice
existed.** The plan required this to be said in the face's own documentation
rather than a footnote, and it is, in `stzVoice.ring`'s header, together with
the consequence: the screen acknowledges inside Rule 18, the earcon
corroborates, the phrase explains. A caller who needs speech to feel immediate
belongs on the web tier, where SN6 measured 10 ms instead of 419.

The face also answers `SynthesisIsTheBottleneck()` — **FALSE** — so a caller can
read the conclusion without reading the plan.

### Language selection, which is the part that matters

The engine gained `installedLanguage`, and it uses **no lookup table**: SAPI keeps
a hex LCID on the voice token's `Attributes\Language`, and `LCIDToLocaleName` —
the OS, the authority — turns it into a BCP-47 tag. Verified: *Microsoft
Hortense Desktop – French* → **fr-FR**, *Microsoft Zira Desktop – English (United
States)* → **en-US**.

`UseLanguage` **refuses and counts** rather than substituting, and the refusal
names what the machine actually has:

```
no voice speaks 'ja-JP' -- this machine has: fr-FR, en-US
```

A caller can recover from that; it cannot recover from being handed French.
Asking for `"fr"` and getting `fr-FR` IS allowed — a widening inside one
language, not a substitution across two — and the distinction is guarded.

### A trap found by the demo, and fixed in the face

`ToTransportOf` first called the transport's `Play()`, which means *play until
stopped*. So the obvious loop —

```ring
while oT.IsPlaying()   oT.Tick()   end
```

— never ended: the phrase finished, the transport went on rendering silence, and
`IsPlaying` stayed true. **It hung this face's own demo**, which is how it was
found. A spoken phrase has a KNOWN length, so the transport is given it via
`PlayFor(duration)`. Guarded both ways: the transport now ends by itself (47
ticks, well inside the guard's bail-out), and an explicit early `Stop` is still
obeyed.

That it took a *demo* to find a defect the guards missed is the argument for the
plane's rule that every phase ships something audible.

### What VC2 did NOT do

- **No pitch.** SAPI's rate and volume are exposed and clamped; pitch is only
  reachable through SSML markup, and the face does not pretend otherwise.
- **No recognition.** VC3.
- **No semantic bridge.** `oEar.Say(:Danger, "disk full")` is VC4, and §4 of
  this plan already decided its contract.
- **No browser tier.** VC5. SN6 proved the web path is 40× lower latency, which
  makes it the tier where speech can actually be interactive.

### Plane totals

**446 Ring assertions across thirteen guards**; 8 Zig tests in `voice.zig` and
108 across the sound modules.

---

## VC3 STATUS — 2026-08-13. The kill criterion fired, and shaped what was built

`engine/src/listen.zig` + `ring_bridge_listen.zig` (both inside
`stz_voice.dll`), and `base/sound/stzListener.ring`. Guard:
`base/test/sound/sound_listener_narrated.ring` (**21**), plus 5 Zig tests.

### The gate, and the measurement that ran into it

The bar was written before any number was taken: **free dictation ships as
transcription only at ≥80% exact AND ≥0.60 mean confidence** on a stated set;
**closed grammar ships at ≥90% exact.**

Nine phrases — six commands, three sentences — synthesised by this plane's own
fr-FR voice and fed straight back. **That is the cleanest audio recognition will
ever see**: no noise, no room, no accent, correct pronunciation. Three rounds,
identical every round:

| | exact | mean confidence | verdict |
|---|---|---|---|
| free dictation | **66.7%** (6/9) | 0.600 | **FAIL** |
| closed grammar | **100%** (6/6) | **0.898** | **PASS** |

So `stzListener` ships **closed-grammar only**. There is no `Transcribe()`, and
there will not be one until a better recognizer exists. Free dictation is
deferred to the neural tier, exactly as the criterion said.

### Why dictation failed is the useful part

**Every miss was a WRITTEN FORM, not a mishearing:**

```
"annuler"                           -> "annule"
"arreter"                           -> "arrete"
"il reste soixante deux gigaoctets" -> "il reste 60 de gigaoctet"
```

The recognizer heard the sounds correctly and chose a different spelling — a
verb ending, a numeral instead of words, a singular for a plural. **A closed
grammar cannot make that mistake**, because it maps the sound to the string the
caller DECLARED; there is no spelling left to get wrong. One measurement, two
verdicts, and that is the reason for the split.

### Cross-validated, which is why the numbers are trusted

The gate was measured through the platform (System.Speech). The engine
implementation was then measured independently on the same phrases:
**6/6 exact, mean confidence 0.897** against the platform's 0.898. Two
implementations, one answer.

### The round trip is the centrepiece, and it needs both directions

```ring
oV = StzVoiceQ()      oV.UseLanguage("fr-FR")
oL = StzListenerQ()   oL.Accept([ "ouvrir le fichier", "annuler", ... ])
oL.HearSound( oV.ToSoundOf("annuler") )
? oL.HeardText() + "  " + oL.Confidence()      # annuler  0.939
```

No microphone, no file, no hand-recorded fixture — a `stzSound` passed between
two faces. **That is what makes recognition testable at all on a machine with no
audio input**, and it is only possible because this library owns both
directions.

It required one supporting addition: **`stzSound.ToWavBytes()`**, the symmetric
half of `loadMemory`. Its absence was a real gap — a sound could be decoded FROM
bytes but not encoded back TO them, so handing a buffer to another tier meant a
temporary file. VC1 went to some trouble to keep a voice out of the filesystem;
without this, VC3 would have put it straight back.

### What it refuses, and what it merely reports

- **A phrase outside the grammar is a NO-MATCH, not a wrong answer** — and a
  no-match is a RESULT, not a refusal. "Somebody said something that is not a
  command" is information a control surface needs; the dangerous alternative is a
  confident wrong command. Guarded: `je voudrais un cafe au lait` returns empty
  text and increments no refusal counter.
- **An empty grammar is a counted refusal**, not a listener that silently hears
  nothing forever.
- **Confidence is a separate call** so it cannot be skipped by accident. One of
  the six commands scores **0.747** even on clean synthetic audio: even a closed
  grammar is not certain.

### Local only, and it is a promise rather than a default

The engine uses **`CLSID_SpInprocRecognizer`** — the in-process engine, running
here, reaching no network. The SHARED recognizer can be routed to Windows'
online speech service and is deliberately not used; choosing it would have to be
an explicit, disclosed act. A microphone is a consent boundary, and a microphone
that reaches a network is a different product. `HearMicrophoneFor` exists and its
documentation says the caller must make the listening state visible — Rule 82 in
the one place invisibility would be indefensible.

### Three findings from the COM surface, recorded so they are not re-paid

- **`SPWT_LEXICAL` is 1, not 0.** Zero is `SPWT_DISPLAY`, and a display-type word
  needs a pronunciation, so every `AddWordTransition` returned `E_INVALIDARG`
  (0x80070057) — for a single ordinary word. The error names the argument and
  the fault was the enum.
- **A grammar needs a LANGUAGE before it will accept a word.** `ResetGrammar`
  with the recognizer's LANGID, or SAPI has no lexicon to validate against.
- **`SPEVENT` cannot be imported.** Its first two fields are 16-bit C bitfields
  and Zig's translate-c yields `opaque {}`, which cannot be instantiated. It is
  declared by hand, and a guard asserts its size and every field offset — because
  a wrong layout would look like "nothing is ever recognised" rather than like a
  layout bug.

### What VC3 did NOT do

- **No transcription**, by measurement.
- **No microphone guard.** `HearMicrophoneFor` is implemented and reachable, but
  nothing asserts it: CI has no microphone, and a guard that needs someone to
  speak is not a guard. It is exercised by hand.
- **No per-language recognizer selection.** There is one recognizer here, so
  choosing among several is unexercised and therefore unbuilt.
- **No semantic bridge.** VC4.

### Plane totals

**467 Ring assertions across fourteen guards**; 13 Zig tests across `voice.zig`
and `listen.zig`, plus 108 in the sound modules.

---

## VC4 STATUS — 2026-08-14. The bridge holds, and it uncovered a use-after-free

`base/sound/stzEarcons.ring` gains `Say`, `ToSoundOfSaying`, the queue and its
counters; `engine/src/soundgraph.zig` and `engine/src/audiodev.zig` gain
address-stable tables. Guard: `base/test/sound/sound_saybridge_narrated.ring`
(**24**), plus 2 new Zig tests. Demo: `sound_saybridge_demo.ring`, six audible
scenes.

### The kill criterion, answered with numbers

> *if a phrase and an earcon cannot be composed without the earcon being masked
> or the phrase being clipped, the bridge is two systems sharing a speaker and
> should be documented as such rather than presented as one.*

They compose, and the reason is a design choice rather than luck: **the earcon
and the phrase are laid into ONE BUFFER**, sequentially, by `ToSoundOfSaying`.
Two independent players sharing a speaker can overlap — the phrase starting
under the earcon's tail — and where they overlap they sum and can clip. Laid out
in one buffer nothing overlaps by construction, so the peak is the LOUDER of the
two rather than their sum:

| | duration | peak |
|---|---|---|
| the earcon alone | 0.180 s | 0.267 |
| the composite | 4.854 s | **0.688** |
| the earcon's own span *inside* the composite | 0.180 s | **0.267** — unchanged |
| clipped samples in the composite | | **0** |

The earcon is neither masked nor ducked: its span measures **exactly** what it
measured alone. A separate scene plays cue, phrase, and composite back to back;
the composite's peak (0.60) equals the phrase's (0.60), which is the claim made
audible.

**The composite is DATA, not a playback.** It needs no device, which is what
lets the guard measure all of this on a machine that cannot play a sound.

### The one place speech parts company with earcons, and a correction

§4 decided that **a displaced cue is DROPPED and a displaced phrase is QUEUED**,
because dropping a phrase loses the only statement of what occurred while
delaying it merely makes it late.

The first cut of `Say` got this backwards in a way that read as correct: a
higher-priority phrase **cleared every queued phrase quieter than itself**. It
passed a naive reading of "higher priority cancels lower-priority speech" — but
that sentence is about the phrase being SPOKEN, not about the ones waiting.
Rewritten to insert by priority without clearing. Measured: `Say(:Success)`,
`Say(:Info)`, `Say(:Danger)` → **queued 3, drops 0**, danger at the head. A
danger jumps the queue; the success behind it is still spoken.

Cancellation of the phrase in progress is real and is COUNTED: a danger arriving
1.4 s into a long success sentence stops it mid-word, `SpeechDrops` goes to 1,
and the queue still drains. A program that cuts people off silently cannot be
told from one that never spoke.

`:Muted` enqueues nothing, and `LastReason()` says why — *"muted renders as
silence, in every channel."* The vocabulary is still exactly five.

### THE REAL FINDING: two devices killed the process, and it was not the voice

Scene 5 wants the earcon pool and a spoken phrase alive together. That crashed —
`integer does not fit in destination type`, from inside `stz_sound.dll`. It
reduces to six lines with no voice and no earcons in them at all:

```ring
t1 = new stzSoundTransport(g1)   t1.PlayFor(2.0)
t2 = new stzSoundTransport(g2)   t2.PlayFor(0.5)   # <- process dies
```

**Three tables had the same use-after-free**, in two DLLs:

| table | who holds a raw pointer into it | what growing it did |
|---|---|---|
| `soundgraph.streams` | the producer thread, for its whole life | freed the slot it was reading |
| `soundgraph.graphs` | the same producer thread | freed the graph it was rendering |
| `audiodev.sinks` | miniaudio, as `pUserData` **and** as `&sk.device` | freed the device under its own callback |

Every one is an `ArrayList` that reallocates on growth. So creating a second
graph, or opening a second stream, or opening a second device, freed memory a
live thread was reading — and the failure surfaced as an `@intCast` panic and
then a segfault, which read like bounds bugs and were nothing of the kind.
`audiodev.sinks` is the worst of the three: `ma_device` sits inline in the slot
and miniaudio keeps pointers back into it, so moving it is fatal even without
the concurrency.

The fix is the same in all three: **reserve the table to a cap once, and REFUSE
past it.** 64 graphs, 16 streams, 8 output devices, 8 inputs. Reserving makes
every address permanent for the life of the slot; the cap is what keeps the
guarantee from being conditional. All three tables already reuse dead slots
first, so the cap bounds LIVE objects rather than objects ever created — and a
counted refusal names the problem in a way a crash never does.

Two Zig tests hold it: a second stream must leave the first producing its own
signal bit-exact with **zero underruns**, and the table must refuse past its cap
rather than grow "just this once".

**This was reachable from ordinary code and had nothing to do with speech.** Two
`stzSoundTransport`s is a reasonable thing to write. VC4 found it only because a
spoken phrase and an earcon pool are two transports by nature.

### A guard bug worth recording, because it looked like a product bug

The gap assertion failed first, and the composite looked wrong. It was not: the
earcon renders at **48000** and the voice at **22050**, and the composite adopts
the phrase's rate. `oEar.Frames()` therefore names a *different instant* in each
buffer — 3969 frames of composite, not 8640 — so the measurement landed a third
of a second late, inside the speech. **Seconds are the only index two buffers
of different rates agree on.** Recorded because the first instinct was to
distrust the composite.

### A SECOND defect, found by the author listening to the demo

*"The voice generated is so quick I could not recognise what it says."*

Not the voice's rate setting. **Every sound was playing at the device's rate
instead of its own.** `playbackOpen` asked miniaudio for `sampleRate = 0` —
"let the device pick" — on the strength of a comment saying *the graph must
already match it*. Nothing enforced that, and nothing could: the ring carried
`channels` and `capacity` but **not its rate**, so the consumer had no way to
ask.

| | rate | outcome |
|---|---|---|
| earcons | 48000 | matched the device by luck — correct, and hid the bug |
| speech | **22050** | played at 44100: **exactly twice as fast** |

Measured before and after, on 10.604 s of synthesised speech:

| | wall clock |
|---|---|
| before | **5.59 s** |
| after | **11.26 s** (the excess is device start-up) |

**No counter could ever have seen this.** Not one frame was lost, so
`underruns` stayed at 0 and every guard passed. It is inaudible to
instrumentation and obvious to a listener — which is the entire argument for
shipping a hearable demo with every phase, and the reason this was caught by
the author's ears rather than by 526 assertions.

The fix: the **ring carries its own sample rate** (`sr.Ring.rate`, VERSION
bumped to 2 so a mismatched DLL pair is refused rather than misread), and both
`playbackOpen` and `captureOpen` open the device for it. Capture had the same
line and the same fault, in the other direction: a recogniser handed the wrong
rate mishears everything.

Guarded in `sound_transport_narrated.ring` by the only instrument that can see
it — **a wall clock**. A 22050 Hz buffer must take its own duration to play, not
half of it.

### A THIRD defect, also found by ear: the pool started mid-sentence

*"The very first vocal message starts by the last words in the sentence and
then starts again."*

`stzVoicePool.Start()` spends every voice before opening the device — a pool of
twelve slots would otherwise fire all twelve at once, because every envelope
begins at the top of its attack. It did that by rendering a **fixed three
seconds** and throwing the result away.

A **sound** voice has no envelope to turn down. It is silent because its source
has RUN OUT — so three seconds spends a 200 ms blip and leaves a **five-second
spoken announcement two seconds from its end**. The device then opened straight
into the tail: you heard the last words of the sentence, and heard the whole
sentence again when it was fired.

Three seconds was never a measurement. It was the length of the sounds the pool
was first built for, and it stopped being true the moment a spoken phrase became
one of its voices. The pool already records every voice's duration, so the
distance is known rather than assumed: it now renders **the longest voice's own
duration plus a block's margin**.

**No counter could see this either** — playing a voice nobody triggered is not a
dropped frame. Guarded in `sound_transport_narrated.ring` without a device,
since it is arithmetic: after 3 s a five-second voice still peaks at **0.500**;
after its own duration it peaks at **0**.

### And a fourth, which was not a bug at all

After the pool was fixed, Part One of the demo still did not line up. The
measurement said it should: rendering the pool's own graph offline returns the
composite **bit-exact** over the first second, peak 0.688 against the source's
0.688, zero underruns, and a clock that matched the wall.

Nothing was wrong. **A pool FIRES into a ring the producer has already
filled**, so a shot is heard about three quarters of a second after it is
fired — the same latency SN6 measured as `TriggerToEarMs` and the plane has
always reported. That is correct for a game, where the alternative is a
starved device, and wrong for a demo whose job is to let a listener match a
claim to a sound: every console line drifts a ring ahead of its own audio.

So the demo stopped using a pool. Part One is **one linear buffer** — the six
announcements laid end to end with their gaps, played by ONE transport, with
the console driven by the transport's **clock** rather than by sleeps hoping to
match it. No trigger, no ring latency, no drift. It also writes
`say_bridge_part_one.wav`, so a disagreement between the file and the live
playback localises a fault to the device path in one step instead of several.

**Confirmed correct by the author, both the file and the live version.**

The lesson is about instruments rather than about pools: three of these four
defects were invisible to every counter the plane has, because the counters
measure DELIVERY — frames lost, blocks late, devices refused — and each of
these was a delivery that succeeded and was wrong. The rate mismatch lost no
frame. The pool's early tail plays a voice nobody triggered. Trigger latency
is the design working. **Only a listener sees any of them**, which is the
standing rule for a hearable demo per phase, earning its keep four times in
one session.

### The device churn, removed where it can be

Ticking speaks one phrase per transport, and **a transport is a DEVICE**:
opened, played, closed, once per phrase. Three announcements meant three
open/close cycles, each costing about half a second of silence before its
phrase and risking the end of the one before it.

`SpeakQueueToEnd` no longer works that way. It **occupies the thread**, so
nothing can call `Say` while it runs: the queue it starts with is the queue it
finishes with, there is nothing left to cancel, and rendering the whole of it
into one buffer is a loss of churn rather than of behaviour. It synthesises
everything queued, lays the phrases end to end with a gap, and plays the lot
through **one transport**.

`TickSpeech` keeps the per-phrase transport, and that is the point of the
split: a program that ticks CAN be interrupted, and there the ability to stop
mid-sentence is exactly what is wanted.

Device count is not exposed, so the guard's instrument is a **clock** — the
cost this removes is real time, and real time is measurable. Three phrases,
6.868 s of audio and 0.480 s of gaps, drained in **8.167 s**: about 0.8 s of
overhead for one device open plus three syntheses, where three opens would have
cost roughly 2.4 s. The bound is 1.5 s, so the assertion discriminates rather
than merely passes, and a companion assertion catches the other way to pass it
— returning early without speaking.

### What VC4 did NOT do

- **No ducking.** Lowering a bed under a phrase needs a per-bus gain node; that
  is SS3, which was still open when this was written and closed on
  2026-08-20 — see the sound plan's SS3 STATUS. Nothing here overlaps, so nothing needs ducking
  yet.
- **No barge-in.** Speaking while listening (VC3) is untested; the two own
  different devices and the interaction is unmeasured.
- **No fix for exit-without-`Release`.** A process that exits with a device
  callback still live segfaults — **and it does so with a SINGLE transport**, so
  it predates this work and is independent of it. Every guard and demo releases.
  Recorded, not fixed: the safe fix is a teardown hook, and a wrong one runs
  inside the loader lock.
- **No speech in the Rule 18 path**, and §4 says why. Nothing here changes it.

### Plane totals

**535 Ring assertions across fifteen guards** (VC4 adds 24, plus the wall-clock
assertion above). **67 Zig tests**
across `sound.zig`, `soundgraph.zig`, `soundring.zig`, `sounddsp.zig`,
`soundanalysis.zig`, `soundwasm.zig` and `audiodev.zig`, plus **13** across
`voice.zig` and `listen.zig` — counted from those files, so a later reader can
reproduce the figure rather than inherit it.

---

## VC5 STATUS — 2026-08-14. The faces port. The voices do not, and cannot

`base/test/sound/webaudio/stz-voice.js` (the browser Voice and Listener),
`voice_spike.html` (measurement only), `voice_guard.html` (**29** assertions,
the browser analogue of a `*_narrated.ring` guard). Measured in Chromium 148.

### The kill criterion, and it needs a two-part answer

> *if the browser's voice list cannot be reconciled with the native one into a
> single capability model, the faces expose the tiers separately and the "one
> world" claim is limited to the native tier in writing.*

**The MODEL reconciles. The CONTENTS do not.** Both tiers report exactly the two
fields VC0 established — a BCP-47 language tag and whether the voice stays on
the machine — so one capability model describes both, and `useLanguage` refuses
rather than substitutes in both, with the same wording. That is a GO.

But the sets differ **on one machine**, and the reason is not a bug in either
tier:

| | native (`stz_voice.dll`, SAPI) | browser (Chromium) |
|---|---|---|
| voices | 2 | 3 |
| names | Zira, Hortense **Desktop** | Hortense, **Julie**, **Paul** |
| languages | **en-US**, fr-FR | **fr-FR only** |

Windows keeps **two voice registries**, and the tiers read different ones:

```
HKLM\SOFTWARE\Microsoft\Speech\Voices\Tokens           -> TTS_MS_EN-US_ZIRA_11.0
                                                          TTS_MS_FR-FR_HORTENSE_11.0
HKLM\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens   -> MSTTS_V110_frFR_HortenseM
                                                          MSTTS_V110_frFR_JulieM
                                                          MSTTS_V110_frFR_PaulM
```

SAPI reads the first; Chrome and Edge read the second. So **`en-US` is speakable
natively and not speakable in the browser, on this machine**, and no amount of
trying harder changes it.

**So the claim is narrowed in writing, as the criterion required: a DECLARATION
is portable; a VOICE is not.** `UseLanguage("en-US")` reads the same in both
tiers and may legitimately succeed in one and be refused in the other on one
machine. Capability is ASKED, never assumed — which is what the faces already
did, for a reason that turns out to be stronger than the one it was built on.

### The asymmetry that limits §1, and it is bigger than the voice list

**`speechSynthesis` speaks to the SPEAKER. There is no buffer.** Probed rather
than recalled: no `captureStream` on the utterance or on `speechSynthesis`, no
audio sink, no route into WebAudio.

§1 of this plan says *"a platform voice renders to a BUFFER, and a buffer is a
`stzSound`"*, and calls that the whole design. **That sentence is true of the
native tier and false of the browser.** So the primary verb INVERTS: natively
`ToSoundOf` returns data and speaking is a convenience built on it; in the
browser speaking is primitive and there is no data at all.

Everything the sound plane does to a spoken phrase is therefore unavailable to a
browser voice — LUFS, onsets, filters, spectrograms, saving a WAV. **Not because
a face is missing, but because the audio never exists.** `toSoundOf` is present
so it can REFUSE with that reason and be counted, rather than be absent and
crash portable code.

### And it costs VC4 its mechanism, which is worth stating plainly

VC4 answered its kill criterion by composing the earcon and the phrase into
**ONE buffer** — that is why nothing masks and nothing clips, and why the bridge
is one system rather than two sharing a speaker.

**In the browser that composition is impossible**, because one of the two has no
buffer. The best available is to sequence them: play the earcon through WebAudio,
wait for it to end, then speak. That is *exactly* the two-players arrangement
VC4's criterion named as the failure case, and it can mask or overlap where the
native composite cannot.

So VC4's guarantee does not port, and the honest form of the claim is: **the
DECLARATION `Say(:Danger, "disk full")` ports; the guarantee that the earcon is
not masked does not.** `speak()` resolving on the END of speech rather than on
submission is what makes even the sequencing possible, and the guard asserts it
(4245 ms for three words; a promise resolving on submission would return in
single digits).

### Listening: the same shape, and a privacy answer that is worse

Closed grammar only, exactly as VC3 ships, and for VC3's measured reason. There
is no `transcribe`, and the guard asserts its absence.

The privacy question is the one that got worse. VC3 chose
`CLSID_SpInprocRecognizer` natively and refused the shared recognizer, because
the shared one can be routed to a network service. In the browser:

| | this browser |
|---|---|
| `processLocally` exists | **yes** |
| `availableOnDevice()` exists | **no** |

The flag can be SET and cannot be VERIFIED. So `privacy()` reports
`onDeviceProvable: false` and says what follows from it: *assume audio may leave
the machine, and say so to the user.* A microphone is a consent boundary, and
one that cannot prove where the audio goes is a different product from one that
can.

### What VC5 did NOT do

- **No browser earcons.** The five motifs live in `stzEarcons.ring`; porting
  them is a second implementation of a vocabulary, and a second implementation
  drifts. `stz-sound.js` can already render the graph, so the honest route is
  the wasm tier rendering the same motifs, not JavaScript re-deriving them.
- **No microphone guard.** CI has no microphone and a guard that needs someone
  to speak is not a guard — the same line VC3 drew.
- **No cross-tier voice matching.** Two voices with the same name in the two
  registries (Hortense) are not proven to be the same voice, and nothing here
  claims they are.

### Plane totals

**535 Ring assertions across fifteen guards** and **29 browser assertions**;
67 Zig tests in the sound modules, 13 across `voice.zig` and `listen.zig`.

---

## VC6 STATUS — 2026-08-14. The loop closes, and one step had to be built for it

`base/sound/stzListener.ring` gains `AcceptMeanings` / `MeaningHeard`. Guard:
`base/test/sound/sound_convergence_narrated.ring` (**25**), and an audible
`sound_convergence_demo.ring`.

### The kill criterion, and the step it caught

> *if the loop needs a step outside these faces to close, it is a demo rather
> than an architecture, and the missing step is named.*

**One step was outside, and it is named: "text is a meaning."** Every other
link already existed. Without a face for that one, it is a `switch` in
application code — rewritten by every caller, and kept in agreement by hand
with a grammar declared somewhere else.

`AcceptMeanings` makes the grammar and the meanings **one declaration**:

```ring
oL.AcceptMeanings([
    [ "disque plein",         :Danger  ],
    [ "sauvegarde terminee",  :Success ]
])
```

**The author still declares the meaning.** Nothing infers one from the words —
*disque plein* is a danger because somebody said so, not because a classifier
guessed. The face carries the declaration; it does not make it. A **sixth**
value is refused where it is DECLARED rather than where it is spoken, because a
failure at the far end of the loop is the hardest kind to trace.

### The loop, measured

Four phrases spoken by this plane's own voice and heard by its own recognizer —
no microphone, no file, no fixture:

| said | heard | conf | meaning | colour |
|---|---|---|---|---|
| disque plein | disque plein | 0.576 | danger | `#ff0000` |
| le certificat expire | le certificat expire | 0.927 | warning | `#ffff00` |
| indexation en cours | indexation en cours | 0.918 | info | `#0000ff` |
| sauvegarde terminee | sauvegarde terminee | 0.917 | success | `#008000` |

**4/4 closed, mean confidence 0.834.** The negative sibling holds: *je voudrais
un cafe au lait* yields an empty meaning, and empty is a RESULT rather than a
refusal.

### The scene failed first, and the reason is the plan's own asymmetry

The first cut spoke **English** into a recognizer that hears **French**, and got
back an empty string and a confidence of 0.257. Nothing was broken: VC0 measured
in §2.4 that this machine SPEAKS en-US and fr-FR and HEARS fr-FR only.

**A loop that assumed one language would only close on the author's laptop.** So
the guard and the demo NEGOTIATE — intersect `stzVoice.Languages()` with
`stzListener.Languages()`, run in what is left, and say plainly when the
intersection is empty that the loop cannot close on this machine. That is a fact
about the machine, not a failure of the design, and it is the strongest
vindication so far of building capability per language AND per direction.

### Where the loop does NOT close, and why that is correct

The sound plane carries Rule 118's **five**; the colour face carries **six**,
and they are not the same six:

```
sound  : danger, warning, info, success, muted
colour : primary, success, warning, danger, info, neutral
```

**Four render in both channels. `:Muted` renders in neither**, and
`StzColorToNumber(:Muted)` refuses by name. That is coherent rather than broken:
muted means waiting is not an event, and its rendering is ABSENCE everywhere —
silence in sound, nothing painted, nothing said. A colour face that answered
`:Muted` with a paintable colour would be the bug. `:Primary` and `:Neutral`
have no earcon and should not: they are theme roles, not states.

**So the loop is claimed for the four STATES, in writing, and not for five.**

### The other two deliverables

- **A spoken transport.** Composition, not a new face: the transport already
  reports a position and the voice already speaks. `PositionInSeconds()` → a
  phrase → a `stzSound`, with nothing added to either face.
- **A sonified AND spoken analysis.** Two tones measured at −9.714 and −29.714
  LUFS, a gap of 20.000 dB. The **same number** becomes a spoken sentence and an
  earcon — measured once, rendered twice, which is what stops the two channels
  from disagreeing. The threshold that turns the gap into a meaning is the
  AUTHOR's, stated in the demo, not the library's.

### What VC6 did NOT do

- **No intent parsing, no dialogue, no wake word, no barge-in.** §6's scope
  gravity warning, held to. A closed grammar and a declared meaning is the whole
  of it.
- **No inferred meanings.** There is no path from words to a semantic value
  that the author did not write down.
- **No browser loop.** VC5 measured why: a browser voice has no buffer, so
  `ToSoundOf` cannot exist there and the phrase can never be fed back to a
  recognizer as data. The loop is native-tier, in writing.

### Plane totals

**560 Ring assertions across sixteen guards** and **29 browser assertions**;
67 Zig tests in the sound modules, 13 across `voice.zig` and `listen.zig`.
VC0–VC6 closed.

---

## Hearing on the vision bench — 2026-12-27. Four parts of HARNESS-REQS-01, on the Principal's word

**The ask.** The harness-vision desk needs messages in a language no speech engine speaks, and an operator whose
hands are on the wires must be able to answer by voice. The Principal opened the work: *"yes, start with the four
parts"*. No microphone was opened in it, and no person has been heard.

| part | requirement | what was built |
|---|---|---|
| recorded words joined into one message | REQ-08 item 1 | `stzPhrasePlayer` |
| "this was speech, and none of the list" | REQ-11 item 7 | `stzInstructionListener.Hear` answers `other` |
| meanings of the caller's own | REQ-11 item 8 | `Declare([ [ phrase, meaning ] ])`; the five semantic values stay five |
| an instruction said back before it counts | REQ-11 item 9 | `:Confirm`, `SaidBack`, and a yes by voice, button or pedal |

`stzSpokenPart` finds where the speech is inside a recording; both classes use it.

### How "none of the list" is decided

Three tests, and each can refuse: ordinary words of the language stand in the list beside the instructions; the
length spoken is compared with the length the phrase takes; and under a confidence limit the person is asked again.

The bar was set before any run: at least 95 % of the instructions kept, at most 10 % of the ordinary phrases taken.
All figures are the machine's own French voice, at three speeds for the instructions.

| | instructions kept | ordinary phrases taken |
|---|---|---|
| `stzListener` alone, harness-vision's phrases | 24 of 24 | 5 of 6 |
| `stzInstructionListener`, the same phrases, with "suis-moi" declared as an ordinary phrase | 24 of 24 | 0 of 6 |
| first judging set, fillers and length without the confidence limit | 30 of 30 | 4 of 30, the bar is missed |
| second judging set, written after the settings were fixed | 30 of 30 | 0 of 30, one asked again |

"Suis-moi" is taken for "suivant" at 80 % unless it is declared with `AddFillers`: a phrase that close to an
instruction has to be named, or the instruction chosen otherwise.

### Found: what the listener heard, Windows kept

One phrase scored 0.900, and later the same day 0.999 in the same program. By default the Windows recogniser adapts
to the speech it hears and keeps what it learned in the person's speech profile, after the program ends. The guards
of this plane train that profile on a synthetic voice each time they run. On the profile trained that way, 13 of the
30 instructions passed the limit, against 30 of 30.

`listen.zig` and `listen.rs` now give the listener a profile of its own (`HKCU\Software\Softanza\Speech`) and turn
adaptation off. The person's Windows profile is neither read nor changed. Twelve confidences read before and after
240 other phrases, in separate programs, are equal to four decimals, and equal between Zig and Rust.

**What it costs:** a profile somebody trained on their own voice no longer helps this listener.

### Guard

`sound_bench_hearing_narrated.haro`: 53 checks and two claims for a person. Eight deliberate faults were each caught:
silence left in a recording, no fade at a join, a missing word not named, no fillers, no confidence limit, no length
test, no yes asked for, silence taken as a yes.

### What this does NOT show

- **No person has been heard.** A person's confidence may be lower than a synthetic voice's; the limit of 0.7 and
  the lengths of 0.6 to 1.5 are settings, and the bench is where they are chosen.
- **French only.** English fillers are written and were not run: this machine does not hear English.
- **No hall noise, no Linux, no Tunisian speech**: REQ-11 items 2, 3 and 4 are not begun.

### Heard by a person — 2026-12-28

The Principal played `bench_01_joined.wav`, `bench_03_said_back.wav` and `bench_04_told_apart.wav`: *"I heared the three
wave files they are clear"*. `sound.phrase-player-understood` and `sound.instruction-said-back` are answered yes in
`base/perceptions.json`, and the four parts are done as stz-principal `LEDGER.md`, HARNESS-HEAR-START-01, asks: *"no
item of this work is reported DONE on instrumental evidence alone"*.

The verdict is about what the machine says. How well it understands a person is not measured yet: that needs a person
speaking at the bench. The sounds stay beside the guard, `base/test/sound/bench_01_joined.wav` to
`bench_04_told_apart.wav`, written by `sound_bench_hearing_demo.haro`.

---

## Where each word falls — 2026-12-31. RADAR-HEARDWORDS-01 (a) and (b), on the Principal's word

*"yes, build the word positions and publish them."* A program that speaks and is stopped must remember what the person
heard, and not all it had prepared to say.

| | asked by | what answers it |
|---|---|---|
| the place of each word, kept with the sound | item (a) | `StzEngineVoiceLastWords`, Rust only; `stzSpokenText.ToWordList` |
| the words heard up to a second, less the sound card's delay | item (b) | `stzSpokenText.TextHeardAt`, `WordsHeardAt`, `TextHeardFrom(transport)` |
| the rule for interrupting | item (c) | a rule only; nothing here listens while it speaks |

### How it is known

Windows reports each word as the voice begins it, also when the voice speaks into memory. The engine asks for those
reports, and the sound keeps the same bytes as without them. The trial, before any engine code: softanza,
`dashboard/word-events-2026-12-31.py`; every word reported, in French and English, at three speeds.

- **A word ends at its last audible sound**, looked for in steps of 5 ms, above one fiftieth of the sound's peak. The
  silence after a full stop belongs to no word.
- **A word is what is written.** "$25.50" is reported in three pieces, "25" several times at one place, and the year of
  "31/12/2026" a second time inside the date; each is one word here, heard when all of it was said. The date was found
  by the Rust desk's read of the change: the first version gave two rows.
- **A place is counted in bytes of the text**, as `SubStr` counts it, so accents and signs do not shift the words after
  them.

### The delay of the sound card

A transport's position counts the sound the device has taken. What remains until the ear is what S.5 of the sound plan
calls the pipeline: 0.09 seconds on the machine measured. `TextHeardFrom` takes 0.09 away, and not 0.42: the other 0.33
is sound waiting in the ring, which the position has not counted. `SetOutputDelay` changes it, for a wireless headset.

### Guards

`engine/rust/guard/voice_words.haro`, 32 assertions written before the code; `voice_guard.haro`, 143, unchanged and
green; `base/test/sound/sound_spoken_text_narrated.haro`, 59 assertions in English and French. On an engine whose
stz_voice is older than the call, that guard checks that the class says so, and that the sound is still there.

### What this does NOT show

- **No person has stopped it yet.** The delay is the one measured on the sound path, not at a person's ear.
- **A word's beginning is early when it starts with a closed mouth** (p, t, c): up to 0.12 seconds before its first
  sound, at the normal speed.
- **At volume 0 a silence cannot be told from a word**: each word then lasts until the next.
- **What a voice reports as one word is one word here**: Hortense gives "3,14 et" as one; "01 23 45 67 89" is one
  word with Hortense and five with Zira.
- **A word in a script the voice does not read has no place**: Arabic with either voice of this machine. It is counted
  as heard with the next word that has one, or at the end.
- **Windows voices only**, as for the whole plane; a voice that reports no word gives a sound and no places.
- **Marked-up text (SSML)** has its places in the engine, counted in the text with its markup; `stzSpokenText` takes
  plain text.
