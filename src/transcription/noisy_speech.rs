//! Speech the speech detector misses in steady background noise (#4284).
//!
//! The detector can hear nothing in speech only a few dB above a fan or
//! heater, and the pause segmenter's 12 dB speech margin over its adaptive
//! floor never reaches either. Such audio was skipped (a pause chunk or
//! release tail) or discarded whole, though the decoder transcribes it.
//!
//! This check applies only to audio with a raised steady background: its
//! floor (the quietest tenth of 100 ms windows) sits at or above
//! [`RAISED_FLOOR_DB`]. A quiet room keeps the existing checks, so typing or
//! a brief knock there never counts (#4097). Over a raised floor, a voiced
//! run is 300 ms of windows clearly above it in which most 20 ms frames are
//! themselves above it, so a burst of key clicks one window average can lift
//! does not count either. Audio this check alone lets through is decoded
//! with the detector's "heard nothing" verdict, so a stock phrase the model
//! invents for it is dropped ([`Hearing::keeps`]).

use std::time::{Duration, Instant};

use crate::transcription::pause_segmenter::{FRAME_SAMPLES, SpeechFrames};

/// Frames averaged into one window (100 ms), so the frame-to-frame flutter
/// of noise averages out before it is compared with the floor.
const WINDOW_FRAMES: usize = 5;
/// How far a window and its frames must sit over the steady floor.
const MARGIN_DB: f32 = 4.0;
/// The steady floor this check needs: well above a quiet room (about -60
/// dBFS), below the reported fan at -27 dBFS.
const RAISED_FLOOR_DB: f32 = -45.0;
/// Consecutive voiced windows (300 ms) that make one voiced run.
const RUN_FRAMES: usize = 15;
/// Share of a run's frames that must themselves sit over the threshold. A
/// 40 ms click every 100 ms lifts every window but fills at most 60% of the
/// frames.
const LOUD_FRAME_SHARE: f32 = 0.75;
/// The floor is this fraction of the way up the sorted window levels.
const FLOOR_PERCENTILE: f32 = 0.1;

/// Voiced audio a pause chunk or release tail needs to be decoded.
pub(crate) const PIECE: Duration = Duration::from_millis(300);
/// Voiced audio a whole clip, or one chunk of a long clip, needs to be kept.
pub(crate) const CLIP: Duration = Duration::from_secs(1);

/// How audio reaches the model once the speech detector has had its say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hearing {
    /// The detector heard speech, or there is no detector to ask.
    Speech,
    /// The detector heard nothing, but the audio is voiced over a raised
    /// steady background: decode it, then drop a stock phrase.
    OverNoise,
    /// Nothing to decode.
    Silence,
}

impl Hearing {
    /// `detector_heard_nothing` is the speech detector's verdict for
    /// `samples`; `at_least` is the voiced audio that overrules it.
    pub(crate) fn of(detector_heard_nothing: bool, samples: &[f32], at_least: Duration) -> Self {
        if !detector_heard_nothing {
            Self::Speech
        } else if voiced(samples, at_least) {
            Self::OverNoise
        } else {
            Self::Silence
        }
    }

    /// Whether a decode of this audio is kept: a decode the detector heard
    /// nothing in is dropped when it is only a stock phrase models invent
    /// for noise ("Thank you.", #3573).
    pub(crate) fn keeps(self, text: &str) -> bool {
        self != Self::OverNoise || !crate::transcription::subtitle_credits::is_silence_phrase(text)
    }
}

/// Whether a whole dictation the detector heard nothing in is kept anyway:
/// it holds [`CLIP`] of speech over a raised steady background. Logs the
/// decision; never the audio.
pub(crate) fn keeps_clip(samples: &[f32], level_dbfs: f32, started: Instant) -> bool {
    let kept = voiced(samples, CLIP);
    if kept {
        tracing::info!(
            level_dbfs,
            audio_ms = samples.len() / 16,
            vad_ms = started.elapsed().as_millis() as u64,
            "kept dictation the speech detector heard no speech in: voiced over steady noise"
        );
    }
    kept
}

/// Whether 16 kHz `samples` hold at least `at_least` of voiced runs over a
/// raised steady floor.
pub(crate) fn voiced(samples: &[f32], at_least: Duration) -> bool {
    voiced_frames(samples) * 20 >= at_least.as_millis() as usize
}

/// Frames of `samples` in voiced runs.
fn voiced_frames(samples: &[f32]) -> usize {
    let levels: Vec<f32> = samples
        .as_chunks::<FRAME_SAMPLES>()
        .0
        .iter()
        .map(|frame| SpeechFrames::level_db(frame))
        .collect();
    if levels.len() < RUN_FRAMES + WINDOW_FRAMES {
        return 0;
    }
    let windows: Vec<f32> = levels
        .windows(WINDOW_FRAMES)
        .map(|window| {
            let energy = window.iter().map(|db| 10f32.powf(db / 10.0)).sum::<f32>();
            10.0 * (energy / WINDOW_FRAMES as f32).log10()
        })
        .collect();
    let mut sorted = windows.clone();
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[((sorted.len() - 1) as f32 * FLOOR_PERCENTILE) as usize];
    if floor < RAISED_FLOOR_DB {
        return 0;
    }
    let threshold = floor + MARGIN_DB;
    let mut total = 0;
    let mut start = 0;
    for (index, level) in windows
        .iter()
        .chain(std::iter::once(&f32::NEG_INFINITY))
        .enumerate()
    {
        if *level >= threshold {
            continue;
        }
        let run = index - start;
        if run >= RUN_FRAMES {
            let frames = &levels[start..index + WINDOW_FRAMES - 1];
            let loud = frames.iter().filter(|db| **db >= threshold).count();
            if loud as f32 >= frames.len() as f32 * LOUD_FRAME_SHARE {
                total += run;
            }
        }
        start = index + 1;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::pause_segmenter::tests::noise;

    /// A fan at -27 dBFS with a phrase 5 dB over it.
    fn phrase_over_fan(seed: &mut u32) -> Vec<f32> {
        let mut audio = noise(1_000, -27.0, seed);
        for _ in 0..3 {
            audio.extend(noise(400, -22.0, seed));
            audio.extend(noise(80, -27.0, seed));
        }
        audio.extend(noise(1_500, -27.0, seed));
        audio
    }

    /// `count` 40 ms clicks at -10 dBFS, `every_ms` apart, over `floor_db`.
    fn clicks(floor_db: f32, every_ms: usize, count: usize, seed: &mut u32) -> Vec<f32> {
        let mut audio = noise(500, floor_db, seed);
        for _ in 0..count {
            audio.extend(noise(40, -10.0, seed));
            audio.extend(noise(every_ms - 40, floor_db, seed));
        }
        audio.extend(noise(500, floor_db, seed));
        audio
    }

    #[test]
    fn steady_noise_alone_is_not_voiced() {
        let mut seed = 3;
        assert!(!voiced(&noise(60_000, -27.0, &mut seed), PIECE));
        assert!(!voiced(&noise(5_000, -60.0, &mut seed), PIECE));
    }

    #[test]
    fn speech_a_few_db_over_steady_noise_is_voiced() {
        let mut seed = 11;
        let audio = phrase_over_fan(&mut seed);
        assert!(voiced(&audio, PIECE));
        assert!(voiced(&audio, CLIP));
        assert_eq!(Hearing::of(true, &audio, CLIP), Hearing::OverNoise);
        assert_eq!(Hearing::of(false, &audio, CLIP), Hearing::Speech);
    }

    #[test]
    fn dense_key_clicks_are_not_voiced_in_a_noisy_or_a_quiet_room() {
        let mut seed = 5;
        for every_ms in [100, 120, 150] {
            for floor_db in [-27.0, -60.0] {
                let audio = clicks(floor_db, every_ms, 30, &mut seed);
                assert!(!voiced(&audio, PIECE), "{every_ms} ms over {floor_db}");
                assert_eq!(Hearing::of(true, &audio, CLIP), Hearing::Silence);
            }
        }
    }

    #[test]
    fn brief_loud_sounds_in_a_quiet_room_are_left_to_the_other_checks() {
        let mut seed = 13;
        // A knock and a loud word-length sound: the room's floor is not
        // raised, so this check never overrules the detector there.
        let mut audio = noise(1_000, -62.0, &mut seed);
        audio.extend(noise(150, -15.0, &mut seed));
        audio.extend(noise(800, -62.0, &mut seed));
        audio.extend(noise(600, -20.0, &mut seed));
        audio.extend(noise(1_000, -62.0, &mut seed));
        assert!(!voiced(&audio, PIECE));
    }

    #[test]
    fn a_stock_phrase_is_dropped_only_from_audio_the_detector_heard_nothing_in() {
        assert!(!Hearing::OverNoise.keeps(" Thank you."));
        assert!(Hearing::OverNoise.keeps("or the left"));
        assert!(Hearing::Speech.keeps("Thank you."));
    }
}
