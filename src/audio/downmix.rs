//! Folds a multichannel microphone stream to mono, weighting each channel by
//! its recent power.
//!
//! An audio interface lists every input whether or not anything is plugged
//! into it, so a plain average divides one live mic by the channel count: a
//! six-input interface loses about 16 dB and quiet speech falls under the
//! near-silence gate (#4429). Weighting each channel by its share of the total
//! power keeps a lone live input at its full level, while channels that carry
//! the same power (a stereo or array mic) still average exactly as before.
//! Weights sum to one, so the mix never exceeds the loudest input.

/// How long a falling channel level takes to close most (1 - 1/e) of the gap
/// to its new power, so a voice keeps its weight between words.
const RELEASE_SECONDS: f32 = 0.5;
/// About -120 dBFS of total power: below this every channel weighs the same.
const SILENT_POWER: f32 = 1e-12;

/// One stream's downmix state, sized when the stream opens so the audio
/// callback allocates nothing but the mono output it already returned.
pub(super) struct Downmix {
    channels: usize,
    sample_rate: f32,
    /// Each channel's power, rising at once and falling over `RELEASE_SECONDS`.
    levels: Vec<f32>,
    /// The weights the previous callback ended on.
    weights: Vec<f32>,
    /// This callback's measured powers, then its target weights.
    scratch: Vec<f32>,
}

impl Downmix {
    pub(super) fn new(channels: usize, sample_rate: u32) -> Self {
        let channels = channels.max(1);
        Self {
            channels,
            sample_rate: sample_rate.max(1) as f32,
            levels: vec![0.0; channels],
            weights: vec![1.0 / channels as f32; channels],
            scratch: vec![0.0; channels],
        }
    }

    #[cfg(any(target_os = "windows", test))]
    pub(super) fn channels(&self) -> usize {
        self.channels
    }

    /// Mixes interleaved `samples` to mono; a trailing partial frame is dropped.
    pub(super) fn mono<T>(&mut self, samples: &[T], convert: impl Fn(&T) -> f32) -> Vec<f32> {
        let channels = self.channels;
        self.mix(samples.len() / channels, |frame, channel| {
            convert(&samples[frame * channels + channel])
        })
    }

    /// Mixes `frames` frames, reading each value through `sample(frame, channel)`.
    pub(super) fn mix(&mut self, frames: usize, sample: impl Fn(usize, usize) -> f32) -> Vec<f32> {
        if self.channels == 1 {
            return (0..frames).map(|frame| sample(frame, 0)).collect();
        }
        if frames == 0 {
            return Vec::new();
        }
        self.measure(frames, &sample);
        // Glide from the previous callback's weights to the new ones across
        // the callback, so a changing weight never steps or clicks.
        let step = 1.0 / frames as f32;
        let mono = (0..frames)
            .map(|frame| {
                let along = (frame + 1) as f32 * step;
                self.weights
                    .iter()
                    .zip(&self.scratch)
                    .enumerate()
                    .map(|(channel, (from, to))| {
                        sample(frame, channel) * (from + (to - from) * along)
                    })
                    .sum()
            })
            .collect();
        std::mem::swap(&mut self.weights, &mut self.scratch);
        mono
    }

    /// Updates each channel's level and leaves the target weights in `scratch`.
    fn measure(&mut self, frames: usize, sample: &impl Fn(usize, usize) -> f32) {
        self.scratch.fill(0.0);
        for frame in 0..frames {
            for (channel, power) in self.scratch.iter_mut().enumerate() {
                let value = sample(frame, channel);
                *power += value * value;
            }
        }
        let release = 1.0 - (-(frames as f32) / (self.sample_rate * RELEASE_SECONDS)).exp();
        for (level, power) in self.levels.iter_mut().zip(&self.scratch) {
            let power = power / frames as f32;
            *level = if power >= *level {
                power
            } else {
                *level + release * (power - *level)
            };
        }
        let total: f32 = self.levels.iter().sum();
        let equal = 1.0 / self.channels as f32;
        for (weight, level) in self.scratch.iter_mut().zip(&self.levels) {
            *weight = if total > SILENT_POWER {
                level / total
            } else {
                equal
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// `frames` frames of `channels` channels: a square wave of `voice` on
    /// channel `live`, and `hiss` alternating in sign on every other channel.
    fn frames(channels: usize, frames: usize, live: usize, voice: f32, hiss: f32) -> Vec<f32> {
        (0..frames)
            .flat_map(|frame| {
                let sign = if frame % 2 == 0 { 1.0 } else { -1.0 };
                (0..channels).map(move |channel| {
                    if channel == live {
                        voice * sign
                    } else {
                        hiss * sign
                    }
                })
            })
            .collect()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn a_single_used_input_keeps_its_full_level() {
        let mut downmix = Downmix::new(6, RATE);
        let mut mono = Vec::new();
        for _ in 0..3 {
            mono = downmix.mono(&frames(6, 512, 2, 0.25, 0.0), |sample| *sample);
        }
        assert_eq!(mono.len(), 512);
        assert!(mono.iter().all(|sample| close(sample.abs(), 0.25)));
    }

    #[test]
    fn the_same_signal_on_both_sides_averages_exactly() {
        let mut downmix = Downmix::new(2, RATE);
        for _ in 0..4 {
            let samples: Vec<f32> = (0..256)
                .flat_map(|frame| {
                    let value = (frame as f32 * 0.1).sin() * 0.3;
                    [value, value]
                })
                .collect();
            let mono = downmix.mono(&samples, |sample| *sample);
            for (index, sample) in mono.iter().enumerate() {
                assert!(close(*sample, samples[index * 2]));
            }
        }
    }

    #[test]
    fn a_newly_loud_input_fades_in_without_a_step() {
        let mut downmix = Downmix::new(2, RATE);
        downmix.mono(&frames(2, 512, 0, 0.5, 0.0), |sample| *sample);
        // Channel 1 now carries a constant level, channel 0 nothing.
        let samples: Vec<f32> = (0..512).flat_map(|_| [0.0, 0.5]).collect();
        let mono = downmix.mono(&samples, |sample| *sample);
        assert!(mono.windows(2).all(|pair| pair[1] >= pair[0]));
        assert!(mono[0] < 0.01);
        // It ends on its new weight, now about half as channel 0's level decays.
        assert!(close(*mono.last().unwrap(), 0.5 * downmix.weights[1]));
        assert!(downmix.weights[1] > 0.5);
    }

    #[test]
    fn a_voice_keeps_its_weight_through_a_pause() {
        let mut downmix = Downmix::new(4, RATE);
        downmix.mono(&frames(4, 480, 0, 0.3, 0.0), |sample| *sample);
        // Half a second of equal hiss on every input.
        for _ in 0..50 {
            downmix.mono(&frames(4, 480, 0, 0.001, 0.001), |sample| *sample);
        }
        assert!(downmix.weights[0] > 0.9);
        let mono = downmix.mono(&frames(4, 480, 0, 0.3, 0.0), |sample| *sample);
        assert!(mono.iter().all(|sample| sample.abs() > 0.27));
    }

    #[test]
    fn silence_everywhere_averages() {
        let mut downmix = Downmix::new(3, RATE);
        let mono = downmix.mono(&[0.0_f32; 3 * 64], |sample| *sample);
        assert!(mono.iter().all(|sample| *sample == 0.0));
        assert!(
            downmix
                .weights
                .iter()
                .all(|weight| close(*weight, 1.0 / 3.0))
        );
    }

    #[test]
    fn mono_passes_through_and_a_partial_frame_is_dropped() {
        let mut downmix = Downmix::new(1, RATE);
        assert_eq!(downmix.mono(&[0.1_f32, -0.2], |s| *s), vec![0.1, -0.2]);
        let mut stereo = Downmix::new(2, RATE);
        assert!(stereo.mono(&[0.5_f32], |s| *s).is_empty());
        assert_eq!(stereo.mono(&[0.5_f32, 0.5, 0.5], |s| *s), vec![0.5]);
    }
}
