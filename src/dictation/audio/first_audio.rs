//! When a capture pressed while the microphone was released may sound its
//! start tone.
//!
//! The tone waits for the reopened stream's first audio (`ReadyIntentional`):
//! opening the tone's output while the microphone starts held back the
//! microphone's first audio on macOS (#3127). A Bluetooth headset switching
//! into hands-free call audio delivers near-digital silence for up to ~1.5 s
//! before its microphone carries sound, so for a Bluetooth input the tone
//! waits for the first chunk above that silence, or `BLUETOOTH_SETTLE_CAP`
//! after the stream reopened in a room that quiet (#3521).

use std::time::{Duration, Instant};

/// RMS level below which a Bluetooth chunk still counts as the silence of a
/// headset that is switching profiles (measured near −86 dBFS); a live
/// microphone's room noise sits well above it.
const BLUETOOTH_SILENCE_DBFS: f32 = -70.0;
/// The longest a Bluetooth capture's tone waits for real audio.
pub(super) const BLUETOOTH_SETTLE_CAP: Duration = Duration::from_millis(2_500);

/// Whether a capture pressed cold still waits for its stream's first audio,
/// and whether it became intentional meanwhile and so owes `ReadyIntentional`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct FirstAudio {
    awaiting: bool,
    ready_owed: bool,
    /// Set for a Bluetooth input: when its stream reopened.
    bluetooth_since: Option<Instant>,
}

impl FirstAudio {
    /// The stream reopened for a pending capture: its tone waits for audio.
    pub(super) fn await_audio(&mut self, bluetooth: bool, now: Instant) {
        *self = Self {
            awaiting: true,
            ready_owed: false,
            bluetooth_since: bluetooth.then_some(now),
        };
    }

    /// A capture that just became intentional reports it now, or, still
    /// waiting for audio, once that audio arrives.
    pub(super) fn became_intentional(&mut self, became: bool) -> bool {
        if became && self.awaiting {
            self.ready_owed = true;
            return false;
        }
        became
    }

    /// The stream delivered `samples`: true when the capture owes its
    /// `ReadyIntentional` now.
    pub(super) fn arrived(&mut self, samples: &[f32], now: Instant) -> bool {
        if !self.awaiting {
            return false;
        }
        if let Some(since) = self.bluetooth_since
            && now.duration_since(since) < BLUETOOTH_SETTLE_CAP
            && rms_dbfs(samples) < BLUETOOTH_SILENCE_DBFS
        {
            return false;
        }
        let owed = self.ready_owed;
        *self = Self::default();
        owed
    }
}

fn rms_dbfs(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return f32::NEG_INFINITY;
    }
    let mean = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    10.0 * mean.max(f32::MIN_POSITIVE).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENT: [f32; 1_600] = [0.00005; 1_600];
    const ROOM: [f32; 1_600] = [0.003; 1_600];

    fn owed(bluetooth: bool, now: Instant) -> FirstAudio {
        let mut first = FirstAudio::default();
        first.await_audio(bluetooth, now);
        assert!(!first.became_intentional(true));
        first
    }

    #[test]
    fn a_wired_microphone_reports_with_its_first_chunk_even_if_silent() {
        let now = Instant::now();
        let mut first = owed(false, now);
        assert!(first.arrived(&SILENT, now));
        assert!(!first.arrived(&ROOM, now), "reported once");
    }

    /// A Bluetooth headset's first ~1.5 s is near-digital silence while it
    /// switches profiles; the tone waits for real audio (#3521).
    #[test]
    fn a_bluetooth_microphone_reports_once_it_carries_sound() {
        let now = Instant::now();
        let mut first = owed(true, now);
        assert!(!first.arrived(&SILENT, now + Duration::from_millis(500)));
        assert!(!first.arrived(&SILENT, now + Duration::from_millis(1_500)));
        assert!(first.arrived(&ROOM, now + Duration::from_millis(1_600)));
        assert!(!first.arrived(&ROOM, now + Duration::from_millis(1_700)));
    }

    #[test]
    fn a_silent_bluetooth_microphone_still_reports_after_the_cap() {
        let now = Instant::now();
        let mut first = owed(true, now);
        assert!(!first.arrived(&SILENT, now + Duration::from_millis(100)));
        assert!(first.arrived(&SILENT, now + BLUETOOTH_SETTLE_CAP));
    }
}
