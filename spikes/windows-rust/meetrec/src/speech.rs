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

/// The Silero detector, opened once when dictation starts (CPU, the
/// library's 4 threads).
pub struct Vad(WhisperVadContext);

impl Vad {
    pub fn open(path: &str) -> Result<Vad, String> {
        WhisperVadContext::new(path, WhisperVadContextParams::new()).map(Vad).map_err(|e| e.to_string())
    }

    /// The speech segments of 16 kHz mono `audio`, as (start, end) in
    /// centiseconds, whisper.cpp's unit.
    pub fn segments(&mut self, audio: &[f32]) -> Result<Vec<(f32, f32)>, String> {
        let found = self.0.segments_from_samples(params(), audio).map_err(|e| e.to_string())?;
        Ok(found.map(|s| (s.start, s.end)).collect())
    }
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
        // the word at 4 s of 10 s, over light hiss
        let mut clip = mix(&silence(10.0, 61), &hiss(10.0, 63, 0.003));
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
}
