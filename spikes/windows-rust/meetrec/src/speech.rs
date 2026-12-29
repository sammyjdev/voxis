//! Speech or silence (plan windows-silencio): whisper.cpp's Silero VAD run on
//! its own, before Whisper.
//!
//! `state.full` never applies the VAD options of `FullParams`: whisper-rs
//! 0.16.0 calls `whisper_full_with_state`, and in whisper.cpp 1.8.3 only
//! `whisper_full` and `whisper_full_parallel` run the VAD. So the detector is
//! opened here once and asked directly.

use whisper_rs::{WhisperVadContext, WhisperVadContextParams, WhisperVadParams};

/// Silero's probability above which a frame counts as speech.
pub const THRESHOLD: f32 = 0.5;
/// Speech shorter than this is dropped. 100 ms keeps a quick "sim"; the
/// library's 250 ms lost 4 of 24 short words in the plan's VAD test.
pub const MIN_SPEECH_MS: i32 = 100;

/// The VAD settings the app runs with: the library defaults, except the
/// threshold and the minimum speech length above.
pub fn params() -> WhisperVadParams {
    let mut p = WhisperVadParams::new();
    p.set_threshold(THRESHOLD);
    p.set_min_speech_duration(MIN_SPEECH_MS);
    p
}

/// VAD threads. The library's 4 missed criterion 6 in CI (median 201 ms on
/// windows-latest); the plan's one correction is 1 thread.
pub const THREADS: i32 = 1;

/// How the detector opens: CPU, `THREADS` threads.
pub fn context_params() -> WhisperVadContextParams {
    let mut p = WhisperVadContextParams::new();
    p.set_n_threads(THREADS);
    p
}

/// The Silero detector, opened once when dictation starts.
pub struct Vad(WhisperVadContext);

impl Vad {
    pub fn open(path: &str) -> Result<Vad, String> {
        WhisperVadContext::new(path, context_params()).map(Vad).map_err(|e| e.to_string())
    }

    /// The speech segments of 16 kHz mono `audio`, as (start, end) in
    /// centiseconds, whisper.cpp's unit.
    pub fn segments(&mut self, audio: &[f32]) -> Result<Vec<(f32, f32)>, String> {
        let found = self.0.segments_from_samples(params(), audio).map_err(|e| e.to_string())?;
        Ok(found.map(|s| (s.start, s.end)).collect())
    }
}

/// The margin kept on each side of the speech Whisper receives.
pub const MARGIN_MS: usize = 500;

/// What Whisper gets from one recording.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// no speech: Whisper is not called
    Silence,
    /// one slice of the recording, in samples
    Slice(std::ops::Range<usize>),
    /// the VAD failed: the whole recording, as before this plan
    Whole(String),
}

/// The VAD's answer for a recording of `len` samples, as Whisper's input.
pub fn input(found: Result<Vec<(f32, f32)>, String>, len: usize) -> Input {
    let segments = match found {
        Err(e) => return Input::Whole(e),
        Ok(s) if s.is_empty() => return Input::Silence,
        Ok(s) => s,
    };
    let rate = super::RATE as usize;
    let at = |cs: f32| (cs.max(0.0) as f64 * rate as f64 / 100.0).round() as usize;
    let first = segments.iter().map(|s| s.0).fold(f32::INFINITY, f32::min);
    let last = segments.iter().map(|s| s.1).fold(f32::NEG_INFINITY, f32::max);
    let margin = MARGIN_MS * rate / 1000;
    let start = at(first).saturating_sub(margin).min(len);
    let end = (at(last) + margin).min(len).max(start);
    Input::Slice(start..end)
}

/// Test audio: synthetic noise made here from a fixed seed, and the three
/// CC0 words the CI downloads (plan Sources). Nothing is kept in the repo.
#[cfg(test)]
pub mod clips {
    pub const RATE: usize = 16_000;

    /// A small seeded generator: the same clips on every run.
    pub struct Noise(u64);

    impl Noise {
        pub fn new(seed: u64) -> Self {
            Noise(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
        }
        /// uniform in [-1, 1)
        pub fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 40) as f32 / (1u64 << 23) as f32) - 1.0
        }
    }

    fn samples(secs: f32) -> usize {
        (secs * RATE as f32) as usize
    }

    /// a quiet room: dither far below speech
    pub fn silence(secs: f32, seed: u64) -> Vec<f32> {
        let mut n = Noise::new(seed);
        (0..samples(secs)).map(|_| n.next() * 0.0005).collect()
    }

    /// broadband hiss, like a cheap preamp
    pub fn hiss(secs: f32, seed: u64, level: f32) -> Vec<f32> {
        let mut n = Noise::new(seed);
        (0..samples(secs)).map(|_| n.next() * level).collect()
    }

    /// a fan: low rumble (leaky-integrated noise) and a 120 Hz hum
    pub fn fan(secs: f32, seed: u64) -> Vec<f32> {
        let mut n = Noise::new(seed);
        let mut low = 0.0f32;
        (0..samples(secs))
            .map(|i| {
                low = low * 0.995 + n.next() * 0.02;
                let hum = (i as f32 * 2.0 * std::f32::consts::PI * 120.0 / RATE as f32).sin() * 0.01;
                low * 0.5 + hum + n.next() * 0.003
            })
            .collect()
    }

    /// typing: decaying clicks 80 to 250 ms apart over a quiet room
    pub fn keyboard(secs: f32, seed: u64) -> Vec<f32> {
        let mut n = Noise::new(seed);
        let mut out = silence(secs, seed ^ 0xABCD);
        let mut at = 0usize;
        loop {
            at += samples(0.08 + (n.next() + 1.0) * 0.085);
            if at >= out.len() {
                return out;
            }
            let peak = 0.2 + (n.next() + 1.0) * 0.1;
            let len = samples(0.005 + (n.next() + 1.0) * 0.005);
            for k in 0..len.min(out.len() - at) {
                out[at + k] += n.next() * peak * (-(k as f32) / (len as f32 / 4.0)).exp();
            }
        }
    }

    /// `clip` scaled so its peak is `peak`
    pub fn at_peak(clip: &[f32], peak: f32) -> Vec<f32> {
        let max = clip.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-9);
        clip.iter().map(|s| s * peak / max).collect()
    }

    /// `under` with `over` added sample by sample (`over` may be shorter)
    pub fn mix(under: &[f32], over: &[f32]) -> Vec<f32> {
        let mut out = under.to_vec();
        for (o, s) in out.iter_mut().zip(over) {
            *o += s;
        }
        out
    }

    pub fn concat(parts: &[&[f32]]) -> Vec<f32> {
        parts.iter().flat_map(|p| p.iter().copied()).collect()
    }

    /// The folder `VOXIS_TEST_CLIPS` names. An audio test never skips: a
    /// missing folder or file fails it.
    pub fn dir() -> std::path::PathBuf {
        std::env::var_os("VOXIS_TEST_CLIPS")
            .map(Into::into)
            .expect("VOXIS_TEST_CLIPS must name the folder with sim-a.wav, sim-b.wav and oi.wav")
    }

    /// The three CC0 words: (name, 16 kHz mono).
    pub fn words() -> Vec<(&'static str, Vec<f32>)> {
        ["sim-a", "sim-b", "oi"].iter().map(|name| (*name, word(name))).collect()
    }

    pub fn word(name: &str) -> Vec<f32> {
        let path = dir().join(format!("{name}.wav"));
        let mut r = hound::WavReader::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let spec = r.spec();
        assert_eq!((spec.sample_format, spec.bits_per_sample), (hound::SampleFormat::Int, 16), "{name}: 16-bit PCM");
        let ch = spec.channels as usize;
        let raw: Vec<f32> = r.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let mono: Vec<f32> = raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
        super::super::to_16k(mono, spec.sample_rate)
    }

    /// The 8 clips with no speech: silence, hiss, fan and keyboard, 10 s and 30 s.
    pub fn no_speech() -> Vec<(String, Vec<f32>)> {
        let mut v = Vec::new();
        for (secs, seed) in [(10.0, 11), (30.0, 12)] {
            v.push((format!("silence_{secs}s"), silence(secs, seed)));
            v.push((format!("hiss_{secs}s"), hiss(secs, seed + 10, 0.01)));
            v.push((format!("fan_{secs}s"), fan(secs, seed + 20)));
            v.push((format!("keyboard_{secs}s"), keyboard(secs, seed + 30)));
        }
        v
    }

    pub const NORMAL: f32 = 0.5;
    pub const LOW: f32 = 0.125; // -12 dB
    pub const VERY_LOW: f32 = 0.03; // about -24 dB

    /// The 24 clips with speech: each word at normal, low and very low
    /// volume, alone and over light hiss, then at normal volume after 35 s
    /// of silence and after 35 s of typing. (name, audio, word span in
    /// samples).
    pub fn with_speech() -> Vec<(String, Vec<f32>, std::ops::Range<usize>)> {
        let mut v = Vec::new();
        for (w, (name, word)) in words().into_iter().enumerate() {
            let seed = 100 + w as u64 * 10;
            for (level, peak) in [("normal", NORMAL), ("low", LOW), ("very_low", VERY_LOW)] {
                let w = at_peak(&word, peak);
                for noisy in [false, true] {
                    let pad = silence(1.0, seed + 1);
                    let quiet = concat(&[&pad, &w, &pad]);
                    let clip = if noisy { mix(&quiet, &hiss(quiet.len() as f32 / RATE as f32, seed + 2, 0.003)) } else { quiet };
                    let tag = if noisy { "light_noise" } else { "alone" };
                    v.push((format!("{name}_{level}_{tag}"), clip, pad.len()..pad.len() + w.len()));
                }
            }
            let w = at_peak(&word, NORMAL);
            let tail = silence(1.0, seed + 3);
            for (tag, before) in [("after_35s_silence", silence(35.0, seed + 4)), ("after_35s_keyboard", keyboard(35.0, seed + 5))] {
                v.push((format!("{name}_normal_{tag}"), concat(&[&before, &w, &tail]), before.len()..before.len() + w.len()));
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::clips::*;
    use super::*;

    /// The detector the app opens, from `VOXIS_MODELS` (the folder
    /// `meetrec models fetch` fills). Missing means the test fails.
    pub fn vad() -> Vad {
        let dir = std::env::var_os("VOXIS_MODELS").map(std::path::PathBuf::from).expect("VOXIS_MODELS must hold the Silero model");
        let path = dir.join("ggml-silero-v5.1.2.bin");
        Vad::open(&path.to_string_lossy()).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    #[test]
    fn the_app_vad_runs_at_threshold_0_5_with_100_ms_minimum_speech() {
        let p = format!("{:?}", params());
        assert!(p.contains("threshold: 0.5,"), "{p}");
        assert!(p.contains("min_speech_duration_ms: 100,"), "{p}");
    }

    #[test]
    fn the_app_vad_opens_on_the_cpu_with_1_thread() {
        let p = format!("{:?}", context_params());
        assert!(p.contains("n_threads: 1,"), "{p}");
        assert!(p.contains("use_gpu: false,"), "{p}");
    }

    #[test]
    fn the_synthetic_clips_are_the_same_on_every_run_and_never_silent_noise() {
        assert_eq!(keyboard(2.0, 7), keyboard(2.0, 7));
        assert_ne!(keyboard(2.0, 7), keyboard(2.0, 8));
        let rms = |c: &[f32]| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt();
        assert!(rms(&fan(1.0, 1)) > 0.005 && rms(&keyboard(1.0, 1)) > rms(&silence(1.0, 1)));
    }

    // ---- criterion 5: no speech in the 8 noise clips, speech in all 24 word clips

    #[test]
    #[ignore = "audio: needs VOXIS_MODELS and VOXIS_TEST_CLIPS (CI meetrec-windows)"]
    fn audio_c5_the_app_vad_finds_nothing_in_8_noise_clips_and_speech_in_24_word_clips() {
        let mut vad = vad();
        let mut wrong = Vec::new();
        for (name, clip) in no_speech() {
            let n = vad.segments(&clip).unwrap().len();
            println!("c5 {name} segments={n}");
            if n != 0 {
                wrong.push(name);
            }
        }
        let speech = with_speech();
        assert_eq!(speech.len(), 24);
        for (name, clip, _) in speech {
            let n = vad.segments(&clip).unwrap().len();
            println!("c5 {name} segments={n}");
            if n == 0 {
                wrong.push(name);
            }
        }
        assert!(wrong.is_empty(), "wrong verdict on: {wrong:?}");
    }

    // ---- criterion 6: the VAD's cost on a 10 s clip

    #[test]
    #[ignore = "audio: needs VOXIS_MODELS and VOXIS_TEST_CLIPS (CI meetrec-windows)"]
    fn audio_c6_the_vad_takes_at_most_200_ms_median_on_a_10_s_clip() {
        let mut vad = vad();
        let word = at_peak(&word("sim-a"), NORMAL);
        // the word at 4 s of 10 s, over light hiss; the noise seeds are new
        // for the run after the 1-thread correction (plan: one correction)
        let mut clip = mix(&silence(10.0, 161), &hiss(10.0, 163, 0.003));
        for (i, s) in word.iter().enumerate() {
            clip[4 * RATE + i] += s;
        }
        assert_eq!(clip.len(), 10 * RATE);
        let mut ms: Vec<u128> = (0..5)
            .map(|_| {
                let t = std::time::Instant::now();
                vad.segments(&clip).unwrap();
                t.elapsed().as_millis()
            })
            .collect();
        println!("c6 vad_ms={ms:?}");
        ms.sort();
        assert!(ms[2] <= 200, "median {} ms", ms[2]);
    }

    // ---- criterion 9 and the S2 rule: what Whisper gets

    const S: usize = RATE; // one second, in samples

    #[test]
    fn no_speech_means_whisper_is_not_called() {
        assert_eq!(input(Ok(vec![]), 10 * S), Input::Silence);
    }

    #[test]
    fn a_vad_error_sends_the_whole_recording() {
        assert_eq!(input(Err("boom".into()), 10 * S), Input::Whole("boom".into()));
    }

    #[test]
    fn whisper_gets_500_ms_before_the_first_segment_to_500_ms_after_the_last() {
        // segments in centiseconds: 1.0-1.8 s and 6.8-7.5 s, in 10 s
        let got = input(Ok(vec![(100.0, 180.0), (680.0, 750.0)]), 10 * S);
        assert_eq!(got, Input::Slice(S / 2..8 * S));
    }

    #[test]
    fn a_word_after_35_s_of_silence_gets_a_slice_of_at_most_3_s() {
        let got = input(Ok(vec![(3500.0, 3580.0)]), 37 * S);
        assert_eq!(got, Input::Slice(34 * S + S / 2..36 * S + S * 3 / 10));
    }

    #[test]
    fn the_slice_never_leaves_the_recording() {
        assert_eq!(input(Ok(vec![(10.0, 60.0)]), S * 8 / 10), Input::Slice(0..S * 8 / 10));
        assert_eq!(input(Ok(vec![(20.0, 95.0)]), S), Input::Slice(0..S));
    }

    #[test]
    #[ignore = "audio: needs VOXIS_MODELS and VOXIS_TEST_CLIPS (CI meetrec-windows)"]
    fn audio_c9_the_slice_holds_the_speech_and_drops_long_silence() {
        let mut vad = vad();
        let sim = at_peak(&word("sim-a"), NORMAL);
        let oi = at_peak(&word("oi"), NORMAL);

        let before = silence(35.0, 91);
        let late = concat(&[&before, &sim, &silence(1.0, 92)]);
        let Input::Slice(r) = input(vad.segments(&late), late.len()) else { panic!("no slice after 35 s of silence") };
        println!("c9 after_35s_silence slice_ms={}", r.len() * 1000 / RATE);
        assert!(r.len() <= 3 * RATE, "slice of {} samples", r.len());
        assert!(r.start <= before.len() && r.end >= before.len() + sim.len(), "{r:?} misses the word");

        let pad = silence(1.0, 93);
        let pause = silence(5.0, 94);
        let two = concat(&[&pad, &sim, &pause, &oi, &pad]);
        let Input::Slice(r) = input(vad.segments(&two), two.len()) else { panic!("no slice for sim + oi") };
        let (sim_at, oi_end) = (pad.len(), pad.len() + sim.len() + pause.len() + oi.len());
        println!("c9 sim_pause_oi slice_ms={}", r.len() * 1000 / RATE);
        assert!(r.start <= sim_at && r.end >= oi_end, "{r:?} misses a word or the pause");
    }
}
