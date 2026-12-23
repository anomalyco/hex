use super::{
    PARAKEET_SAMPLE_RATE, SILENCE_LEVEL_FLOOR_DBFS, SILENCE_RELATIVE_FLOOR_DBFS,
    SILENCE_RELATIVE_MARGIN_DB, SILENCE_SUSTAINED, SILENCE_THRESHOLD_DBFS, SILENCE_WINDOW_SAMPLES,
};

/// The level gate over one release: the fixed cutoff is met outright, or the
/// clip carries a contiguous run of sustained energy above its own noise
/// floor to be worth the speech detector's attention.
#[derive(Clone, Copy, Debug)]
pub(super) struct LevelGate {
    /// The loudest 30 ms window's DC-removed RMS level.
    pub(super) loudest_dbfs: f32,
    /// The clip's own noise floor: its 10th-percentile window level, ignoring
    /// windows at the level floor. `None` when every window sits there.
    pub(super) noise_floor_dbfs: Option<f32>,
    /// The level a window must reach to count as speech over that floor.
    relative_threshold_dbfs: Option<f32>,
    /// The longest run of windows at `relative_threshold_dbfs`. One quiet
    /// window between loud ones is bridged but doesn't count toward its
    /// length; two in a row end the run.
    pub(super) sustained_run_windows: usize,
}

/// One 30 ms window in milliseconds at 16 kHz.
fn silence_window_ms() -> u64 {
    SILENCE_WINDOW_SAMPLES as u64 * 1_000 / u64::from(PARAKEET_SAMPLE_RATE)
}

impl LevelGate {
    /// How many 30 ms windows [`SILENCE_SUSTAINED`] spans: six, 180 ms.
    pub(super) fn sustained_windows_needed() -> usize {
        (SILENCE_SUSTAINED.as_millis() as u64).div_ceil(silence_window_ms()) as usize
    }

    pub(super) fn measure(samples: &[f32]) -> Self {
        let levels: Vec<f32> = window_levels_dbfs(samples).collect();
        let loudest_dbfs = levels
            .iter()
            .copied()
            .fold(SILENCE_LEVEL_FLOOR_DBFS, f32::max);
        let noise_floor_dbfs = noise_floor_dbfs(&levels);
        let relative_threshold_dbfs = noise_floor_dbfs
            .map(|floor| (floor + SILENCE_RELATIVE_MARGIN_DB).max(SILENCE_RELATIVE_FLOOR_DBFS));
        let sustained_run_windows =
            relative_threshold_dbfs.map_or(0, |threshold| longest_run_windows(&levels, threshold));
        Self {
            loudest_dbfs,
            noise_floor_dbfs,
            relative_threshold_dbfs,
            sustained_run_windows,
        }
    }

    /// Whether the clip meets the fixed cutoff, so it needs no detector to be
    /// transcribed.
    pub(super) fn reaches_fixed_threshold(&self) -> bool {
        self.loudest_dbfs >= SILENCE_THRESHOLD_DBFS
    }

    pub(super) fn passes(&self) -> bool {
        self.reaches_fixed_threshold()
            || self.sustained_run_windows >= Self::sustained_windows_needed()
    }

    /// The longest run's above-threshold span in milliseconds.
    pub(super) fn sustained_ms(&self) -> u64 {
        self.sustained_run_windows as u64 * silence_window_ms()
    }

    /// The floor and relative threshold as plain numbers for logs. With no
    /// noise floor (only digital silence or a constant offset), both report
    /// the level floor.
    pub(super) fn logged_levels(&self) -> (f32, f32) {
        (
            self.noise_floor_dbfs.unwrap_or(SILENCE_LEVEL_FLOOR_DBFS),
            self.relative_threshold_dbfs
                .unwrap_or(SILENCE_LEVEL_FLOOR_DBFS),
        )
    }
}

/// The most above-threshold windows in one contiguous run. A single quiet
/// window between loud ones is bridged but not counted; two in a row end the
/// run, and leading quiet windows don't consume the bridge.
pub(super) fn longest_run_windows(levels: &[f32], threshold: f32) -> usize {
    let (mut run, mut longest, mut bridged) = (0, 0, false);
    for &level in levels {
        if level >= threshold {
            run += 1;
            longest = longest.max(run);
            bridged = false;
        } else if run == 0 {
            // A leading quiet window doesn't consume the next gap's bridge.
            bridged = false;
        } else if bridged {
            // Two quiet windows in a row end the run.
            run = 0;
            bridged = false;
        } else {
            bridged = true;
        }
    }
    longest
}

/// The 10th-percentile 30 ms window level, the clip's own noise floor.
/// Windows at the level floor (digital silence or a constant offset, such as a
/// device warming up) don't define a floor, so audio with no other windows has
/// none.
fn noise_floor_dbfs(levels: &[f32]) -> Option<f32> {
    let mut audible: Vec<f32> = levels
        .iter()
        .copied()
        .filter(|&level| level > SILENCE_LEVEL_FLOOR_DBFS)
        .collect();
    if audible.is_empty() {
        return None;
    }
    audible.sort_by(f32::total_cmp);
    Some(audible[(audible.len() - 1) / 10])
}

/// The DC-removed RMS level of each 30 ms window of 16 kHz `samples`; a short
/// final window is measured on the samples it has.
fn window_levels_dbfs(samples: &[f32]) -> impl Iterator<Item = f32> + '_ {
    samples.chunks(SILENCE_WINDOW_SAMPLES).map(|window| {
        let count = window.len() as f64;
        let mean = window.iter().map(|&sample| f64::from(sample)).sum::<f64>() / count;
        let variance = window
            .iter()
            .map(|&sample| (f64::from(sample) - mean).powi(2))
            .sum::<f64>()
            / count;
        ((20.0 * variance.sqrt().max(1e-6).log10()) as f32).max(SILENCE_LEVEL_FLOOR_DBFS)
    })
}

pub(super) fn loudest_window_dbfs(samples: &[f32]) -> f32 {
    window_levels_dbfs(samples).fold(SILENCE_LEVEL_FLOOR_DBFS, f32::max)
}
