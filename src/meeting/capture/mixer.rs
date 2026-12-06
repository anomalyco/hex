//! A shared sample clock for asynchronously delivered output streams.
use super::super::SAMPLE_RATE;
use std::time::{Duration, Instant};

pub(in crate::meeting) const MIX_HOLD: usize = SAMPLE_RATE as usize / 20;
const STALL: Duration = Duration::from_millis(250);

pub(crate) struct Mixer {
    started: Instant,
    advanced: Instant,
    emitted: usize,
}
impl Default for Mixer {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}
impl Mixer {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            advanced: now,
            emitted: 0,
        }
    }
    pub(crate) fn mix(&mut self, pending: &mut [&mut Vec<f32>], now: Instant) -> Vec<f32> {
        let available = pending.iter().map(|s| s.len()).min().unwrap_or(0);
        let length = if available > MIX_HOLD {
            available - MIX_HOLD
        } else if now.saturating_duration_since(self.advanced) >= STALL {
            pending
                .iter()
                .map(|s| s.len())
                .max()
                .unwrap_or(0)
                .saturating_sub(MIX_HOLD)
        } else {
            0
        };
        // Even staggered or bursty callbacks cannot emit more than one second
        // of mixed samples per second of the shared clock.
        let elapsed = (now.saturating_duration_since(self.started).as_micros()
            * u128::from(SAMPLE_RATE)
            / 1_000_000) as usize;
        let length = length.min(elapsed.saturating_sub(self.emitted));
        if length == 0 {
            return Vec::new();
        }
        self.emitted += length;
        self.advanced = now;
        drain(pending, length)
    }
}

fn drain(pending: &mut [&mut Vec<f32>], length: usize) -> Vec<f32> {
    let mut mixed = vec![0.0f32; length];
    for samples in pending {
        let take = samples.len().min(length);
        for (out, sample) in mixed.iter_mut().zip(samples.drain(..take)) {
            *out += sample;
        }
    }
    for sample in &mut mixed {
        *sample = sample.clamp(-1.0, 1.0);
    }
    mixed
}

/// Single-output hold; multi-output capture uses the clocked mixer above.
#[cfg(any(target_os = "windows", test))]
pub(in crate::meeting) fn mix(pending: &mut [&mut Vec<f32>], hold: usize) -> Vec<f32> {
    let length = pending
        .iter()
        .map(|s| s.len())
        .filter(|n| *n > 0)
        .min()
        .unwrap_or(0)
        .saturating_sub(hold);
    drain(pending, length)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staggered_streams_share_one_sample_clock() {
        let start = Instant::now();
        let mut mixer = Mixer::new(start);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        let mut emitted = 0;
        for tick in 1..=100 {
            a.extend(vec![0.25; 1600]);
            emitted += mixer
                .mix(
                    &mut [&mut a, &mut b],
                    start + Duration::from_millis(tick * 100),
                )
                .len();
            b.extend(vec![0.25; 1600]);
            emitted += mixer
                .mix(
                    &mut [&mut a, &mut b],
                    start + Duration::from_millis(tick * 100 + 60),
                )
                .len();
        }
        assert_eq!(emitted, 160_000 - MIX_HOLD);
    }
    #[test]
    fn idle_output_advances_only_after_wall_clock_timeout() {
        let start = Instant::now();
        let mut mixer = Mixer::new(start);
        let (mut a, mut b) = (vec![0.25; 4800], Vec::new());
        assert!(
            mixer
                .mix(&mut [&mut a, &mut b], start + Duration::from_millis(100))
                .is_empty()
        );
        assert_eq!(mixer.mix(&mut [&mut a, &mut b], start + STALL).len(), 4000);
    }
}
