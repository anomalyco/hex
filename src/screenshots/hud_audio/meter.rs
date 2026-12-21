//! Real PCM level meter: five peak bars over the last 140 ms of received
//! samples, each measured around its bucket mean (DC offset never reads as a
//! level). Samples older than 250 ms read as silence; no samples are saved.

use std::collections::VecDeque;

use super::model::{LEVEL_FRESH_NS, LEVEL_TICK_NS};

#[derive(Clone, Debug)]
pub(super) struct PeakMeter {
    rate: u32,
    capacity: usize,
    ring: VecDeque<f32>,
    last_push_ns: Option<u64>,
}

impl PeakMeter {
    pub(super) fn new(rate: u32) -> Self {
        Self {
            rate,
            capacity: window_frames(rate),
            ring: VecDeque::with_capacity(capacity_hint(rate)),
            last_push_ns: None,
        }
    }

    fn ensure_rate(&mut self, rate: u32) {
        if rate == self.rate {
            return;
        }
        self.rate = rate;
        self.capacity = window_frames(rate);
        self.ring = VecDeque::with_capacity(capacity_hint(rate));
        self.last_push_ns = None;
    }

    fn push_sample(&mut self, sample: f32) {
        if self.ring.len() >= self.capacity {
            self.ring.pop_front();
        }
        self.ring
            .push_back(if sample.is_finite() { sample } else { 0.0 });
    }

    /// Feeds mono PCM the worker actually captured while enabled.
    pub(super) fn push_mono(&mut self, samples: &[f32], rate: u32, captured_through_ns: u64) {
        if rate == 0 || samples.is_empty() {
            return;
        }
        self.ensure_rate(rate);
        for &sample in samples {
            self.push_sample(sample);
        }
        self.last_push_ns = Some(captured_through_ns);
    }

    /// Feeds interleaved stereo PCM, averaging channels per frame for the meter.
    pub(super) fn push_stereo(&mut self, samples: &[f32], rate: u32, captured_through_ns: u64) {
        if rate == 0 || samples.len() < 2 {
            return;
        }
        self.ensure_rate(rate);
        let mut pushed = false;
        for pair in samples.as_chunks::<2>().0 {
            self.push_sample((pair[0] + pair[1]) * 0.5);
            pushed = true;
        }
        if pushed {
            self.last_push_ns = Some(captured_through_ns);
        }
    }

    #[cfg(test)]
    pub(super) fn rate(&self) -> u32 {
        self.rate
    }

    /// Five real peak bars in 0..=1 for the controller tick at `now_host_ns`.
    /// Zero bars are returned when no real samples arrived in the last
    /// 250 ms, never stale peaks from before a gap.
    pub(super) fn peaks(&self, now_host_ns: u64) -> [f32; 5] {
        let Some(last) = self.last_push_ns else {
            return [0.0; 5];
        };
        if now_host_ns.saturating_sub(last) > LEVEL_FRESH_NS {
            return [0.0; 5];
        }
        five_peaks(&self.ring)
    }
}

fn window_frames(rate: u32) -> usize {
    let frames = u128::from(rate) * u128::from(LEVEL_TICK_NS) / 1_000_000_000;
    usize::try_from(frames.max(1)).unwrap_or(1)
}

fn capacity_hint(rate: u32) -> usize {
    window_frames(rate)
}

/// Five equal buckets of the buffered window; each bucket is its peak
/// deviation from the bucket mean, clamped to 0..=1.
fn five_peaks(samples: &VecDeque<f32>) -> [f32; 5] {
    let mut peaks = [0.0_f32; 5];
    let len = samples.len();
    if len < 5 {
        return peaks;
    }
    for (bucket, slot) in peaks.iter_mut().enumerate() {
        let start = bucket * len / 5;
        let end = (bucket + 1) * len / 5;
        if end <= start {
            continue;
        }
        let count = (end - start) as f32;
        let mean = (start..end).map(|i| samples[i]).sum::<f32>() / count;
        let peak = (start..end)
            .map(|i| (samples[i] - mean).abs())
            .fold(0.0_f32, f32::max);
        *slot = peak.clamp(0.0, 1.0);
    }
    peaks
}
