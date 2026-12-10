//! SOUND-SPLIT-01 part (b): synthesis and instruments -- the earcon vocabulary and the plucked string (the second half
//! of `sounddsp.zig`, in [`dsp`]; its first half, the oscillators, the biquad and the envelope, is part (c)'s
//! `crate::part_c::dsp`), the instruments, notes, the formant voice, PSOLA retuning and pitch detection
//! (`soundinstr.zig`, in [`instr`]), and their faces in `sound.zig` (earconOf, pluckOf, noteOf, vowelOf, retuneOf,
//! pitchOf, measurePitchOf), here -- 22 names, ported from stzlib 9f08c4dec.
//!
//! A face renders into a fresh buffer and hands it to the shared table (`buffers::sound().adopt`), as sound.zig does; a
//! render that fails is a COUNTED refusal (`sound().refuse(reason)`: CTR_REFUSALS and lastError), answering 0, never a
//! raised error -- that is the Zig's contract. What is raised instead (an `Err`, which the seam refuses naming the
//! native) is only the place where the Zig's ReleaseSafe build would stop the host: a size or a period that a double
//! cannot convert (seconds, hold or a rate past every buffer, a pitch of 1e-300), which `dsp` and `instr` answer as
//! `HostStop`.
//!
//! The bridge's 1-based numbers (`instIdx`, a frame from 1): an instrument or vowel below 1 is no instrument
//! (u32::MAX), as the bridge reads it; one past u32 is no instrument too, as part (a) reads a channel past u32 (the
//! Zig's @intFromFloat would stop the host there); a frame below 1 is frame 0, as pitchof and measurepitch read it.
//!
//! Locks: a face never holds the buffer table and `instr::state()` together -- it reads a buffer's samples through a
//! `View` (a counted reference) and lets go of the table before it measures, as part (a) intends `View` to be used.
//!
//! Differences from the Zig column, in part (b)'s report: retuneOf allocates its output ZEROED (the Zig leaves the last
//! frame, which `retune` does not write, as whatever memory it got); the pitch marks of a retune are a list that grows
//! (`instr::retune`; the Zig stops marking when the face's frames / 16 + 64 scratch is full); the sines, exponentials
//! and powers come from Rust's libm, so a rendered sample can differ from the Zig's in its last bits.

// the pure crate stz_sounddsp's part (b), re-exported under these paths: stz.wasm reads the same files too
pub use stz_sounddsp::part_b::{dsp, instr};

use crate::buffers::{sound, zeros};
use crate::num::{f64_of_usize, usize_trunc};
use dsp::HostStop;

/// The refusal of a place where the Zig stops the host.
fn stop(h: HostStop) -> String {
    format!("the Zig engine stops the host here ({h}); refused")
}

/// The bridge's `instIdx`: a 1-based instrument (or vowel) as the engine's 0-based u32; below 1, or past u32, none.
fn inst_idx(v: i64) -> u32 {
    if v < 1 { u32::MAX } else { u32::try_from(v - 1).unwrap_or(u32::MAX) }
}

/// A frame from 1 as the engine's 0-based frame; below 1, frame 0.
fn from0(v: i64) -> usize {
    if v < 1 { 0 } else { usize::try_from(v - 1).unwrap_or(usize::MAX) }
}

/// The spec of an instrument from 1, when there is one.
fn spec(inst1: i64) -> Option<&'static instr::Spec> {
    let i = usize::try_from(inst_idx(inst1)).ok()?;
    instr::SPECS.get(i)
}

/// A rendered mono buffer into the table: its id, or 0 when the table is full (the reason in lastError).
fn adopt(data: Vec<f32>, frames: usize, rate: u32) -> i64 {
    sound().adopt(data, frames, 1, rate)
}

/// earconof(semantic value, rate) -> a buffer of the earcon: 0 danger, 1 warning, 2 info, 3 success; 0 for muted (4)
/// or a value with no motif, which is no refusal (silence is muted's rendering).
pub fn earcon_of(value: u32, rate: u32) -> Result<i64, String> {
    let need = dsp::motif_frames(value, rate);
    if need == 0 {
        return Ok(0);
    }
    let Some(mut data) = zeros(need) else {
        sound().set_err("out of memory allocating an earcon");
        return Ok(0);
    };
    if dsp::render_motif(value, rate, &mut data) == 0 {
        sound().refuse("earconOf: no motif for that semantic value");
        return Ok(0);
    }
    Ok(adopt(data, need, rate))
}

/// earconframes(semantic value, rate) -> the frames the motif would take: its notes times seconds x rate.
pub fn earcon_frames(value: u32, rate: u32) -> Result<f64, String> {
    Ok(f64_of_usize(dsp::motif_frames(value, rate)))
}

/// pluckof(hz, rate, seconds, decay) -> a buffer of a plucked string (Karplus-Strong), or 0 refused: seconds not
/// positive, or a pitch whose period does not fit 2 to 4096 samples.
pub fn pluck_of(hz: f64, rate: u32, seconds: f64, decay: f64) -> Result<i64, String> {
    let need = dsp::pluck_frames(rate, seconds).map_err(stop)?;
    if need == 0 {
        sound().refuse("pluckOf: seconds must be positive");
        return Ok(0);
    }
    let Some(mut data) = zeros(need) else {
        sound().set_err("out of memory allocating a pluck");
        return Ok(0);
    };
    if dsp::render_pluck(hz, rate, seconds, decay, &mut data).map_err(stop)? == 0 {
        sound().refuse("pluckOf: that pitch has no period that fits (too low, or not positive)");
        return Ok(0);
    }
    Ok(adopt(data, need, rate))
}

/// instrumentcount() -> how many instruments there are: 20.
pub fn instrument_count() -> Result<u32, String> {
    Ok(instr::count())
}

/// instrumentname(instrument from 1) -> its name; "" out of range.
pub fn instrument_name(inst1: i64) -> Result<Vec<u8>, String> {
    Ok(spec(inst1).map_or(Vec::new(), |s| s.name.to_vec()))
}

/// instrumenthonestname(instrument from 1) -> what it honestly is; "" out of range.
pub fn instrument_honest_name(inst1: i64) -> Result<Vec<u8>, String> {
    Ok(spec(inst1).map_or(Vec::new(), |s| s.honest.to_vec()))
}

/// instrumentengine(instrument from 1) -> 0 pluck, 1 bow, 2 wind, 3 FM, 4 membrane; -1 out of range.
pub fn instrument_engine(inst1: i64) -> Result<f64, String> {
    Ok(spec(inst1).map_or(-1.0, |s| f64::from(s.engine)))
}

/// instrumentpitchclass(instrument from 1) -> 0 harmonic, 1 inharmonic, 2 none; -1 out of range.
pub fn instrument_pitch_class(inst1: i64) -> Result<f64, String> {
    Ok(spec(inst1).map_or(-1.0, |s| f64::from(s.pitch)))
}

/// instrumentlow(instrument from 1) -> its lowest Hz; -1 out of range.
pub fn instrument_low(inst1: i64) -> Result<f64, String> {
    Ok(spec(inst1).map_or(-1.0, |s| s.lo))
}

/// instrumenthigh(instrument from 1) -> its highest Hz; -1 out of range.
pub fn instrument_high(inst1: i64) -> Result<f64, String> {
    Ok(spec(inst1).map_or(-1.0, |s| s.hi))
}

/// instrumentindex(name) -> its index from 1, the name compared without ASCII case; 0 for no such instrument.
pub fn instrument_index(name: &[u8]) -> Result<i64, String> {
    Ok(i64::from(instr::index_of(name)) + 1)
}

/// noteof(instrument from 1, hz, hz at the end (0: the same), hold, velocity, variant, rate) -> a buffer of the note,
/// self-tuned, or 0 refused with the instrument's reason in lastError.
#[allow(clippy::too_many_arguments)]
pub fn note_of(inst1: i64, hz: f64, hz_end: f64, hold: f64, vel: f64, variant: u32, rate: u32) -> Result<i64, String> {
    let inst = inst_idx(inst1);
    let need = instr::note_frames(inst, rate, hold).map_err(stop)?;
    if need == 0 {
        let r = if inst >= instr::count() { instr::R_UNKNOWN } else { instr::R_ARGS };
        sound().refuse(instr::reason_text(r));
        return Ok(0);
    }
    let Some(mut data) = zeros(need) else {
        sound().set_err("out of memory allocating a note");
        return Ok(0);
    };
    let Some(mut scr) = zeros(instr::scratch_frames(rate)) else {
        sound().set_err("out of memory allocating a note's tuning scratch");
        return Ok(0);
    };
    if instr::render_note(inst, hz, hz_end, hold, vel, variant, rate, &mut data, &mut scr).map_err(stop)? == 0 {
        let r = instr::state().last_reason;
        sound().refuse(instr::reason_text(r));
        return Ok(0);
    }
    Ok(adopt(data, need, rate))
}

/// noterawcents() -> the last note's tuning error before correction, in cents.
pub fn note_raw_cents() -> Result<f64, String> {
    Ok(instr::state().last_raw_cents)
}

/// notetuningcents() -> the correction the last note's self-tuning applied, in cents.
pub fn note_tuning_cents() -> Result<f64, String> {
    Ok(instr::state().last_tuning_cents)
}

/// The samples of a live MONO buffer and its rate, the table let go; None for a stale id (counted) or more channels.
fn mono(id: i64) -> Option<crate::buffers::View> {
    let v = sound().view(id)?;
    if v.channels != 1 { None } else { Some(v) }
}

/// measurepitch(buffer, frame from 1, hz guess, spectral: not 0) -> Hz by the harmonic pitch instrument (a normalised
/// period search near the guess), or with `spectral` by the spectral one (16384 frames, within 6 percent); 0 for a
/// stale or not mono buffer, or no such pitch.
pub fn measure_pitch(id: i64, from1: i64, hz_guess: f64, spectral: f64) -> Result<f64, String> {
    let Some(v) = mono(id) else { return Ok(0.0) };
    let x = &v.data[..v.frames];
    let from = from0(from1);
    if spectral != 0.0 {
        return instr::peak_hz(x, v.rate, from, 16384, hz_guess, 0.06).map_err(stop);
    }
    instr::measure_hz(x, v.rate, from, hz_guess).map_err(stop)
}

/// vowelof(vowel from 1: a e i o u, hz, hz at the end (0: the same), hold, velocity, breath, vibrato cents, rate) -> a
/// buffer of the sung vowel, or 0 refused with the reason in lastError.
#[allow(clippy::too_many_arguments)]
pub fn vowel_of(vowel1: i64, hz: f64, hz_end: f64, hold: f64, vel: f64, breath: f64, vibrato: f64, rate: u32) -> Result<i64, String> {
    let need = instr::vowel_frames(rate, hold);
    if need == 0 {
        sound().refuse(instr::reason_text(instr::R_ARGS));
        return Ok(0);
    }
    let Some(mut data) = zeros(need) else {
        sound().set_err("out of memory allocating a vowel");
        return Ok(0);
    };
    if instr::render_vowel(inst_idx(vowel1), hz, hz_end, hold, vel, breath, vibrato, rate, &mut data).map_err(stop)? == 0 {
        let r = instr::state().last_reason;
        sound().refuse(instr::reason_text(r));
        return Ok(0);
    }
    Ok(adopt(data, need, rate))
}

/// retune(buffer, hz, hold, vibrato cents) -> a new buffer at the source's rate: the mono syllable retuned by PSOLA onto
/// `hz`, held `hold` seconds, (hold + 0.05) x rate + 1 frames; 0 refused with the reason in lastError.
pub fn retune(id: i64, hz: f64, hold: f64, vibrato: f64) -> Result<i64, String> {
    let Some(v) = sound().view(id) else { return Ok(0) };
    if v.channels != 1 {
        sound().refuse("retuneOf: the syllable must be mono -- ToMono first");
        return Ok(0);
    }
    let total = usize_trunc((hold + 0.05) * f64::from(v.rate) + 1.0)
        .ok_or_else(|| stop(HostStop("retuneOf: @intFromFloat((hold + 0.05) * rate + 1)")))?;
    let Some(mut data) = zeros(total) else {
        sound().set_err("out of memory allocating a retuned note");
        return Ok(0);
    };
    let got = instr::retune(&v.data[..v.frames], v.rate, hz, hold, vibrato, &mut data).map_err(stop)?;
    if got == 0 {
        let r = instr::state().last_reason;
        let why = if r == instr::R_SILENT { "retuneOf: no voiced syllable found to retune" } else { instr::reason_text(r) };
        sound().refuse(why);
        return Ok(0);
    }
    Ok(adopt(data, total, v.rate))
}

/// pitchof(buffer, frame from 1, window, fmin, fmax) -> Hz with no guess, anywhere in fmin..fmax, by the normalised
/// square difference over `win` frames; 0 when there is none, or for a stale or not mono buffer. How periodic the window
/// was is left for pitchclarity.
pub fn pitch_of(id: i64, from1: i64, win: usize, fmin: f64, fmax: f64) -> Result<f64, String> {
    let Some(v) = mono(id) else { return Ok(0.0) };
    instr::detect_pitch(&v.data[..v.frames], v.rate, from0(from1), win, fmin, fmax).map_err(stop)
}

/// pitchclarity() -> how periodic the last pitchof window was (0..1).
pub fn pitch_clarity() -> Result<f64, String> {
    Ok(instr::state().last_clarity)
}

/// retunemarks() -> how many periods the last retune found.
pub fn retune_marks() -> Result<usize, String> {
    Ok(instr::state().last_retune_marks)
}

/// retunefromhz() -> the last retuned syllable's own pitch, at its voiced middle.
pub fn retune_from_hz() -> Result<f64, String> {
    Ok(instr::state().last_retune_from_hz)
}

/// vowelformant(vowel from 1, hz, which: 1 for F1, 2 for F2) -> that formant in Hz, from the tenor table below 330 Hz
/// and the soprano one from it; 0 for another `which` or a vowel that is not one.
pub fn vowel_formant(vowel1: i64, hz: f64, which: f64) -> Result<f64, String> {
    let f = instr::vowel_formants(inst_idx(vowel1), hz);
    Ok(if which == 1.0 {
        f[0]
    } else if which == 2.0 {
        f[1]
    } else {
        0.0
    })
}

// ── tests: the faces, on the cases sound_guard_b.haro asserts (its values are the Zig's and hand arithmetic; these
// prove the Rust reaches them). They read no counter and no last_* reader: other tests share the table and the state.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::part_a::{free, new_silent, set};

    fn samples(id: i64) -> Vec<f32> {
        let v = sound().view(id).expect("a live buffer");
        v.data[..v.frames * usize::try_from(v.channels).unwrap_or(1)].to_vec()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn sine(hz: f64, frames: usize, amp: f64) -> i64 {
        let id = new_silent(frames, 1, 48000);
        for i in 0..frames {
            let v = amp * (2.0 * 3.141592653589793 * hz * f64_of_usize(i) / 48000.0).sin();
            set(id, i64::try_from(i + 1).unwrap_or(0), 1, v);
        }
        id
    }

    /// The Zig test's falling syllable: 26460 frames at 22050 Hz, 0.1 s of silence, then impulses falling 180 -> 140 Hz
    /// through two resonances.
    fn syllable() -> i64 {
        let ratef = 22050.0f64;
        let id = new_silent(26460, 1, 22050);
        let (mut ph, mut y1a, mut y2a, mut y1b, mut y2b) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let ra = (-std::f64::consts::PI * 100.0 / ratef).exp();
        let rb = (-std::f64::consts::PI * 120.0 / ratef).exp();
        let ta = 2.0 * std::f64::consts::PI * 700.0 / ratef;
        let tb = 2.0 * std::f64::consts::PI * 1200.0 / ratef;
        for n in 2205..26460usize {
            let t = f64_of_usize(n - 2205) / ratef;
            let f = 180.0 * (140.0f64 / 180.0).powf(t / 1.1);
            ph += f / ratef;
            let mut e = 0.0;
            if ph >= 1.0 {
                ph -= 1.0;
                e = 1.0;
            }
            let ya = e - (-2.0 * ra * ta.cos()) * y1a - ra * ra * y2a;
            y2a = y1a;
            y1a = ya;
            let yb = e - (-2.0 * rb * tb.cos()) * y1b - rb * rb * y2b;
            y2b = y1b;
            y1b = yb;
            set(id, i64::try_from(n + 1).unwrap_or(0), 1, 0.02 * ya + 0.01 * yb);
        }
        id
    }

    #[test]
    fn the_earcons_and_the_pluck_answer_the_guards_values() {
        assert_eq!(Ok(8640.0), earcon_frames(0, 48000));
        assert_eq!(Ok(8640.0), earcon_frames(1, 48000));
        assert_eq!(Ok(4800.0), earcon_frames(2, 48000));
        assert_eq!(Ok(7680.0), earcon_frames(3, 48000));
        assert_eq!(Ok(0.0), earcon_frames(4, 48000));
        assert_eq!(Ok(7938.0), earcon_frames(0, 44100));
        assert_eq!(Ok(0), earcon_of(4, 48000));
        let info = earcon_of(2, 48000).expect("no stop");
        let x = samples(info);
        assert_eq!(4800, x.len());
        assert_eq!(0.0f32, x[0]);
        assert!((f64::from(x[300]) + 0.29564145040361176).abs() < 1e-7, "{}", x[300]);
        assert_eq!(0.32f32, peak(&x));
        let danger = earcon_of(0, 48000).expect("no stop");
        let d = samples(danger);
        assert_eq!((8640, 0.0f32, 0.0f32), (d.len(), d[2880], d[5760]));

        let pl = pluck_of(200.0, 48000, 0.5, 0.996).expect("no stop");
        let p = samples(pl);
        assert_eq!(24000, p.len());
        assert_eq!(1_615_305.0 / 2_097_152.0, f64::from(p[0]));
        assert_eq!(107_351.0 / 1_048_576.0, f64::from(p[1]));
        assert_eq!(1_822_687.0 / 4_194_304.0, f64::from(p[240]));
        assert_eq!(Ok(0), pluck_of(5.0, 48000, 0.5, 0.996));
        assert_eq!(Ok(0), pluck_of(200.0, 48000, 0.0, 0.996));
        assert!(pluck_of(200.0, 48000, 1e300, 0.996).is_err());
        for id in [info, danger, pl] {
            free(id);
        }
    }

    #[test]
    fn the_instruments_answer_the_guards_values() {
        assert_eq!(Ok(20), instrument_count());
        assert_eq!(Ok(b"piano".to_vec()), instrument_name(1));
        assert_eq!(Ok(b"kalangu".to_vec()), instrument_name(20));
        assert_eq!(Ok(Vec::new()), instrument_name(21));
        assert_eq!(Ok(Vec::new()), instrument_name(0));
        assert_eq!(Ok(Vec::new()), instrument_name(4_294_967_297));
        assert_eq!(Ok(b"twinreedpipe".to_vec()), instrument_honest_name(13));
        assert_eq!((Ok(3.0), Ok(1.0)), (instrument_engine(4), instrument_pitch_class(4)));
        assert_eq!((Ok(4.0), Ok(2.0)), (instrument_engine(12), instrument_pitch_class(12)));
        assert_eq!((Ok(250.0), Ok(2000.0)), (instrument_low(7), instrument_high(7)));
        assert_eq!((Ok(-1.0), Ok(-1.0), Ok(-1.0), Ok(-1.0)), (instrument_low(99), instrument_high(0), instrument_engine(21), instrument_pitch_class(-3)));
        assert_eq!((Ok(8), Ok(8), Ok(0)), (instrument_index(b"Oud"), instrument_index(b"OUD"), instrument_index(b"violin")));
        assert_eq!((Ok(650.0), Ok(1080.0), Ok(800.0), Ok(0.0), Ok(0.0)), (vowel_formant(1, 220.0, 1.0), vowel_formant(1, 220.0, 2.0), vowel_formant(1, 440.0, 1.0), vowel_formant(1, 220.0, 3.0), vowel_formant(6, 220.0, 1.0)));
        assert_eq!((Ok(290.0), Ok(2140.0)), (vowel_formant(3, 329.0, 1.0), vowel_formant(3, 330.0, 2.0)));
    }

    #[test]
    fn notes_vowels_pitch_and_retune_answer_the_guards_values() {
        let piano = note_of(1, 324.961_536_185_438_43, 0.0, 1.2, 0.8, 0, 48000).expect("no stop");
        eprintln!("after the piano: raw {:?} tuning {:?}", note_raw_cents(), note_tuning_cents());
        assert_eq!(76800, samples(piano).len());
        let m = measure_pitch(piano, 12001, 324.961_536_185_438_43, 0.0).expect("no stop");
        assert!((m - 324.961_536_185_438_43).abs() <= 0.3751, "piano {m}");
        let guitar = note_of(2, 303.578_655_376_164_4, 0.0, 1.2, 0.8, 0, 48000).expect("no stop");
        assert_eq!(69600, samples(guitar).len());
        let m = measure_pitch(guitar, 12001, 303.578_655_376_164_4, 0.0).expect("no stop");
        assert!((m - 303.578_655_376_164_4).abs() <= 0.3505, "guitar {m}");
        let darb = note_of(15, 175.271_218_401_653_16, 0.0, 1.2, 0.8, 0, 48000).expect("no stop");
        eprintln!("after the darbouka: raw {:?} tuning {:?}", note_raw_cents(), note_tuning_cents());
        assert_eq!(57600, samples(darb).len());
        let m = measure_pitch(darb, 481, 175.271_218_401_653_16, 1.0).expect("no stop");
        assert!((m - 175.271_218_401_653_16).abs() <= 0.2023, "darbouka {m}");
        assert_eq!(Ok(0), note_of(21, 440.0, 0.0, 1.0, 0.8, 0, 48000));
        assert_eq!(Ok(0), note_of(1, 440.0, 0.0, 0.0, 0.8, 0, 48000));
        assert_eq!(Ok(0), note_of(1, 3000.0, 0.0, 1.0, 0.8, 0, 48000));
        assert_eq!(Ok(0), note_of(2, 196.0, 300.0, 1.0, 0.8, 0, 48000));
        assert_eq!(Ok(0), note_of(1, 440.0, 0.0, 1.0, 0.8, 1, 48000));
        assert_eq!(Ok(0), note_of(1, 440.0, 0.0, 61.0, 0.8, 0, 48000));

        let g196 = note_of(2, 196.0, 0.0, 1.0, 0.8, 0, 48000).expect("no stop");
        assert_eq!(60000, samples(g196).len());
        let r = pitch_of(g196, 4801, 2048, 50.0, 2000.0).expect("no stop");
        assert!((r - 196.0).abs() <= 0.2262, "pitchof {r}");
        eprintln!("pitchof guitar 196: {r} clarity {:?}", pitch_clarity());
        assert_eq!(Ok(0.0), pitch_of(g196, 59001, 2048, 50.0, 2000.0));
        assert_eq!(Ok(0.0), pitch_of(g196, 4801, 2048, 2000.0, 50.0));
        assert!(pitch_of(g196, 4801, 2048, 1e-300, 2000.0).is_err());

        let v = vowel_of(1, 220.0, 0.0, 2.0, 0.8, 0.2, 0.0, 48000).expect("no stop");
        assert_eq!(103_200, samples(v).len());
        let m = measure_pitch(v, 24001, 220.0, 0.0).expect("no stop");
        assert!((m - 220.0).abs() <= 0.2540, "vowel {m}");
        assert_eq!(Ok(0), vowel_of(6, 220.0, 0.0, 1.0, 0.8, 0.2, 25.0, 48000));
        assert_eq!(Ok(0), vowel_of(1, 50.0, 0.0, 1.0, 0.8, 0.2, 25.0, 48000));
        assert_eq!(Ok(0), vowel_of(1, 220.0, 0.0, 0.0, 0.8, 0.2, 25.0, 48000));

        let s = sine(293.6648, 16384, 0.5);
        let m = measure_pitch(s, 1001, 293.6648, 0.0).expect("no stop");
        assert!((m - 293.6648).abs() <= 0.001_696_2, "sine {m}");
        let s440 = sine(440.0, 16384, 1.0);
        assert_eq!(Ok(0.0), measure_pitch(s440, 1001, 220.0, 0.0));
        let quiet = new_silent(16384, 1, 48000);
        assert_eq!(Ok(0.0), measure_pitch(quiet, 1001, 220.0, 0.0));

        let syl = syllable();
        let rt = retune(syl, 220.0, 1.2, 0.0).expect("no stop");
        eprintln!("after the retune: marks {:?} from {:?}", retune_marks(), retune_from_hz());
        let out = samples(rt);
        assert_eq!(27563, out.len());
        assert_eq!(0.0f32, out[27562]);
        for from1 in [5513i64, 12128, 18743] {
            let m = measure_pitch(rt, from1, 220.0, 0.0).expect("no stop");
            assert!((m - 220.0).abs() <= 0.2540, "retuned at {from1}: {m}");
        }
        let q8 = new_silent(8000, 1, 22050);
        assert_eq!(Ok(0), retune(q8, 220.0, 1.0, 0.0));
        assert_eq!(Ok(0), retune(syl, 220.0, 0.05, 0.0));
        assert!(retune(syl, 220.0, -1.0, 0.0).is_err());
        for id in [piano, guitar, darb, g196, v, s, s440, quiet, syl, rt, q8] {
            free(id);
        }
    }

    #[test]
    fn the_rest_of_the_guards_answers() {
        // b1, b2
        assert_eq!(Ok(4410.0), earcon_frames(2, 44100));
        assert_eq!(Ok(0), earcon_of(5, 48000));
        let low = pluck_of(12.0, 48000, 0.5, 0.996).expect("no stop");
        let lx = samples(low);
        assert_eq!((24000, 1_615_305.0 / 2_097_152.0), (lx.len(), f64::from(lx[0])));
        for hz in [11.7, 30000.0, 0.0, -200.0] {
            assert_eq!(Ok(0), pluck_of(hz, 48000, 0.5, 0.996), "{hz}");
        }
        assert_eq!(Ok(0), pluck_of(200.0, 48000, -1.0, 0.996));
        assert_eq!(22050, samples(pluck_of(200.0, 44100, 0.5, 0.996).expect("no stop")).len());
        assert!(pluck_of(1e-300, 48000, 0.5, 0.996).is_err());
        assert!(pluck_of(f64::NAN, 48000, 0.5, 0.996).is_err());
        // b3
        assert_eq!(Ok(b"oud".to_vec()), instrument_name(8));
        assert_eq!(Ok(b"synthkit".to_vec()), instrument_honest_name(12));
        assert_eq!((Ok(2.0), Ok(1.0)), (instrument_engine(7), instrument_engine(19)));
        assert_eq!((Ok(60.0), Ok(400.0)), (instrument_low(17), instrument_high(17)));
        assert_eq!((Ok(20), Ok(0), Ok(0)), (instrument_index(b"kalangu"), instrument_index(b""), instrument_index(b"oud ")));
        assert_eq!((Ok(1150.0), Ok(600.0), Ok(0.0)), (vowel_formant(1, 440.0, 2.0), vowel_formant(5, 220.0, 2.0), vowel_formant(0, 220.0, 1.0)));
        // b4
        let flute = note_of(7, 400.0, 500.0, 0.5, 0.8, 0, 48000).expect("no stop");
        assert_eq!(31200, samples(flute).len());
        let kit = note_of(12, 100.0, 0.0, 1.0, 0.8, 8, 48000).expect("no stop");
        assert_eq!(48000, samples(kit).len());
        assert_eq!(Ok(0), note_of(0, 440.0, 0.0, 1.0, 0.8, 0, 48000));
        assert_eq!(Ok(0), note_of(1, 440.0, 0.0, 1.0, 0.0, 0, 48000));
        assert_eq!(Ok(0), note_of(1, 440.0, 0.0, 1.0, 0.8, 0, 4000));
        assert_eq!(Ok(0), note_of(12, 100.0, 0.0, 1.0, 0.8, 9, 48000));
        assert_eq!(Ok(0), note_of(4_294_967_297, 440.0, 0.0, 1.0, 0.8, 0, 48000));
        // b5
        let u = vowel_of(5, 440.0, 0.0, 2.0, 0.8, 0.2, 0.0, 48000).expect("no stop");
        let m = measure_pitch(u, 24001, 440.0, 0.0).expect("no stop");
        assert!((m - 440.0).abs() <= 0.5080, "u {m}");
        let e = vowel_of(2, 147.0, 0.0, 1.0, 0.8, 0.2, 0.0, 48000).expect("no stop");
        assert_eq!(55199, samples(e).len());
        assert_eq!(Ok(0), vowel_of(0, 220.0, 0.0, 1.0, 0.8, 0.2, 25.0, 48000));
        assert_eq!(Ok(0), vowel_of(1, 220.0, 1200.0, 1.0, 0.8, 0.2, 25.0, 48000));
        assert_eq!(Ok(0), vowel_of(1, 220.0, 0.0, 61.0, 0.8, 0.2, 25.0, 48000));
        assert_eq!(Ok(0), vowel_of(1, 220.0, 0.0, 1.0, 0.8, 2.0, 25.0, 48000));
        assert_eq!(Ok(0), vowel_of(1, 220.0, 0.0, 1.0, 0.8, 0.2, 101.0, 48000));
        // b6
        let s = sine(293.6648, 16384, 0.5);
        assert_eq!(Ok(0.0), measure_pitch(s, 13001, 293.6648, 0.0));
        assert_eq!(Ok(0.0), measure_pitch(s, 2, 293.6648, 1.0));
        assert_eq!(Ok(0.0), measure_pitch(s, 1001, -1.0, 0.0));
        let st = new_silent(16384, 2, 48000);
        assert_eq!((Ok(0.0), Ok(0.0)), (measure_pitch(st, 1001, 220.0, 0.0), pitch_of(st, 1, 2048, 50.0, 2000.0)));
        let g = note_of(2, 196.0, 0.0, 1.0, 0.8, 0, 48000).expect("no stop");
        assert_eq!(Ok(0.0), pitch_of(g, 4801, 2048, 10.0, 2000.0));
        assert_eq!(Ok(0.0), pitch_of(g, 4801, 2048, 0.0, 2000.0));
        let noise = new_silent(60000, 1, 48000);
        let mut seed: u32 = 0x2545_F491;
        for i in 0..60000usize {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            set(noise, i64::try_from(i + 1).unwrap_or(0), 1, (f64::from(seed >> 8) / 8_388_608.0 - 1.0) * 0.5);
        }
        let r = pitch_of(noise, 4801, 2048, 50.0, 2000.0).expect("no stop");
        eprintln!("noise: {r}");
        // b7
        let st22 = new_silent(8000, 2, 22050);
        assert_eq!(Ok(0), retune(st22, 220.0, 1.0, 0.0));
        let short = new_silent(4095, 1, 22050);
        set(short, 100, 1, 0.5);
        assert_eq!(Ok(0), retune(short, 220.0, 1.0, 0.0));
        let one = new_silent(64, 1, 48000);
        assert!(retune(one, 220.0, -1.0, 0.0).is_err());
        assert!(pitch_of(one, 1, 2048, 1e-300, 2000.0).is_err());
        for id in [low, flute, kit, u, e, s, st, g, noise, st22, short, one] {
            free(id);
        }
    }
}
