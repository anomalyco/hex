//! Kaldi-compatible 80-bin 16 kHz log-Mel filterbank features for 3D-Speaker
//! CAM++ inference.
//!
//! Matches `kaldi_native_fbank::OnlineFbank` with `samp_freq = 16_000`,
//! `frame_length_ms = 25` (400 samples), `frame_shift_ms = 10` (160 samples),
//! `dither = 0`, `remove_dc_offset = true`, `preemph_coeff = 0.97`, Povey
//! window, `num_bins = 80` (`20..8_000 Hz`), and per-utterance cepstral mean
//! subtraction (`feature_normalize_type = "global-mean"`).

use std::f64::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

pub(super) const SAMPLE_RATE: usize = 16_000;
pub(super) const MEL_BINS: usize = 80;
const FRAME_LEN: usize = 400;
const FRAME_SHIFT: usize = 160;
const FFT_LEN: usize = 512;
const NUM_FFT_BINS: usize = FFT_LEN / 2;
const PREEMPH: f32 = 0.97;
const LOW_FREQ: f32 = 20.0;
const HIGH_FREQ: f32 = 8_000.0;

struct MelBin {
    first_bin: usize,
    weights: Vec<f32>,
}

/// Reusable 16 kHz Kaldi 80-bin log-Mel extractor.
pub(super) struct FbankExtractor {
    fft: Arc<dyn Fft<f32>>,
    povey: [f32; FRAME_LEN],
    bins: Vec<MelBin>,
}

impl FbankExtractor {
    pub(super) fn new() -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_LEN);

        let mut povey = [0.0_f32; FRAME_LEN];
        let denom = (FRAME_LEN - 1) as f64;
        for (i, slot) in povey.iter_mut().enumerate() {
            let hann = 0.5 - 0.5 * (2.0 * PI * (i as f64) / denom).cos();
            *slot = hann.powf(0.85) as f32;
        }

        let mel = |hz: f32| 1_127.0_f32 * (1.0 + hz / 700.0).ln();
        let mel_low = mel(LOW_FREQ);
        let mel_high = mel(HIGH_FREQ);
        let mel_delta = (mel_high - mel_low) / (MEL_BINS + 1) as f32;
        let fft_bin_width = SAMPLE_RATE as f32 / FFT_LEN as f32;

        let mut bins = Vec::with_capacity(MEL_BINS);
        for bin in 0..MEL_BINS {
            let left = mel_low + bin as f32 * mel_delta;
            let center = mel_low + (bin + 1) as f32 * mel_delta;
            let right = mel_low + (bin + 2) as f32 * mel_delta;
            let mut first_bin = None;
            let mut weights = Vec::new();
            for k in 0..NUM_FFT_BINS {
                let m = mel(k as f32 * fft_bin_width);
                let up = (m - left) / (center - left);
                let down = (right - m) / (right - center);
                let w = up.min(down);
                if w > 0.0 {
                    if first_bin.is_none() {
                        first_bin = Some(k);
                    }
                    weights.push(w);
                } else if first_bin.is_some() {
                    break;
                }
            }
            bins.push(MelBin {
                first_bin: first_bin.unwrap_or(0),
                weights,
            });
        }

        Self { fft, povey, bins }
    }

    /// Extracts CMN-normalized `(num_frames, 80)` features flattened row-major.
    /// Returns `None` when `samples` is shorter than one 25 ms frame.
    pub(super) fn extract(&self, samples: &[f32]) -> Option<(usize, Vec<f32>)> {
        if samples.len() < FRAME_LEN {
            return None;
        }
        let num_frames = 1 + (samples.len() - FRAME_LEN) / FRAME_SHIFT;
        let mut features = vec![0.0_f32; num_frames * MEL_BINS];
        let mut frame = [0.0_f32; FRAME_LEN];
        let mut spectrum = [Complex {
            re: 0.0_f32,
            im: 0.0_f32,
        }; FFT_LEN];
        let mut power = [0.0_f32; NUM_FFT_BINS + 1];

        for t in 0..num_frames {
            let offset = t * FRAME_SHIFT;
            frame.copy_from_slice(&samples[offset..offset + FRAME_LEN]);

            let mean = frame.iter().copied().sum::<f32>() / FRAME_LEN as f32;
            for x in &mut frame {
                *x -= mean;
            }
            for i in (1..FRAME_LEN).rev() {
                frame[i] -= PREEMPH * frame[i - 1];
            }
            frame[0] -= PREEMPH * frame[0];

            for i in 0..FRAME_LEN {
                spectrum[i] = Complex {
                    re: frame[i] * self.povey[i],
                    im: 0.0,
                };
            }
            for slot in &mut spectrum[FRAME_LEN..] {
                *slot = Complex { re: 0.0, im: 0.0 };
            }

            self.fft.process(&mut spectrum);
            for k in 0..=NUM_FFT_BINS {
                let c = spectrum[k];
                power[k] = c.re * c.re + c.im * c.im;
            }

            let row = &mut features[t * MEL_BINS..(t + 1) * MEL_BINS];
            for (b, bin) in self.bins.iter().enumerate() {
                let mut energy = 0.0_f32;
                let slice = &power[bin.first_bin..bin.first_bin + bin.weights.len()];
                for (&w, &p) in bin.weights.iter().zip(slice) {
                    energy += w * p;
                }
                row[b] = energy.max(f32::EPSILON).ln();
            }
        }

        // Cepstral mean subtraction across time (`global-mean`).
        let inv_t = 1.0 / num_frames as f32;
        for b in 0..MEL_BINS {
            let mut sum = 0.0_f32;
            for t in 0..num_frames {
                sum += features[t * MEL_BINS + b];
            }
            let mean = sum * inv_t;
            for t in 0..num_frames {
                features[t * MEL_BINS + b] -= mean;
            }
        }

        Some((num_frames, features))
    }

    /// Volume-invariant voiced frame ratio (frames within 17 dB of the clip's
    /// 90th-percentile frame power, above a -80 dBFS digital-silence floor),
    /// alongside clip RMS and peak amplitude.
    pub(super) fn signal_stats(samples: &[f32]) -> SignalStats {
        if samples.len() < FRAME_LEN {
            return SignalStats::default();
        }
        let num_frames = 1 + (samples.len() - FRAME_LEN) / FRAME_SHIFT;
        let mut total_sq = 0.0_f64;
        let mut peak = 0.0_f32;
        for &s in samples {
            let a = s.abs();
            if a > peak {
                peak = a;
            }
            total_sq += (s as f64) * (s as f64);
        }
        let rms = (total_sq / samples.len() as f64).sqrt() as f32;
        if rms < 1e-4 {
            return SignalStats {
                voiced_ratio: 0.0,
                rms,
                peak,
            };
        }
        let mut frame_sqs = Vec::with_capacity(num_frames);
        for t in 0..num_frames {
            let slice = &samples[t * FRAME_SHIFT..t * FRAME_SHIFT + FRAME_LEN];
            frame_sqs.push(slice.iter().map(|s| s * s).sum::<f32>() / FRAME_LEN as f32);
        }
        let mut sorted = frame_sqs.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p90 = sorted[(num_frames * 9 / 10).min(num_frames - 1)];
        let thresh = (0.02 * p90).max(1e-8);
        let voiced = frame_sqs.into_iter().filter(|&sq| sq >= thresh).count();
        SignalStats {
            voiced_ratio: voiced as f32 / num_frames as f32,
            rms,
            peak,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SignalStats {
    pub(super) voiced_ratio: f32,
    pub(super) rms: f32,
    pub(super) peak: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_zero_mean_eighty_bin_features_on_two_second_tone() {
        let extractor = FbankExtractor::new();
        let samples = (0..32_000)
            .map(|i| 0.2 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / 16_000.0).sin())
            .collect::<Vec<_>>();
        let (frames, feats) = extractor.extract(&samples).unwrap();
        assert_eq!(frames, 198);
        assert_eq!(feats.len(), 198 * 80);
        for b in 0..MEL_BINS {
            let mean = (0..frames).map(|t| feats[t * MEL_BINS + b]).sum::<f32>() / frames as f32;
            assert!(mean.abs() < 1e-4, "bin {b} mean={mean}");
        }
        let stats = FbankExtractor::signal_stats(&samples);
        assert!(stats.voiced_ratio > 0.99);
        assert!(stats.peak <= 0.21);
    }
}
