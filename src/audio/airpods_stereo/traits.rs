//! The Bluetooth surface Stereo HFP needs from CoreAudio, and the small value
//! types the state machine and the volume guard exchange. Kept free of
//! platform APIs so the whole decision layer runs and tests on every OS; the
//! macOS worker supplies [`BluetoothHal`] with `hal::CoreAudioHal`.

use std::time::Duration;

/// Which audio profile a headset's output is in. Stereo HFP is `'tsco'`; the
/// high-quality media profile is `'tacl'` (A2DP). Anything else is kept so
/// callers can tell a headset's own profile from a missing property.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioProfile {
    A2dp,
    Sco,
    Other(u32),
}

impl AudioProfile {
    /// `kBluetoothAudioDevicePropertyCurrentAudioProfile` values.
    pub const A2DP_FOURCC: u32 = u32::from_be_bytes(*b"tacl");
    pub const SCO_FOURCC: u32 = u32::from_be_bytes(*b"tsco");

    pub fn from_fourcc(code: u32) -> Self {
        match code {
            Self::A2DP_FOURCC => Self::A2dp,
            Self::SCO_FOURCC => Self::Sco,
            other => Self::Other(other),
        }
    }
}

/// A paired Bluetooth headset, resolved from the input Hex records with.
/// `output_id` is the device whose format, profile and volume the transitions
/// touch; `input_id` is the microphone the warm hold keeps open.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HeadsetTarget {
    pub output_id: u32,
    pub input_id: u32,
    pub input_uid: String,
    pub output_uid: String,
    /// `shsp == 1 && shen == 1` and `btfo` is settable: the headset can keep
    /// its high-quality output while its microphone records.
    pub stereo_hfp_capable: bool,
}

/// The CoreAudio reads and writes Stereo HFP performs. Every method is
/// synchronous and side-effect free apart from its documented write, so the
/// state machine is deterministic under a fake on any OS.
pub trait BluetoothHal {
    /// The headset whose input device is `input_uid`, or `None` when it is not
    /// a Bluetooth input or no paired output can be found.
    fn find_headset_for_input_uid(&self, input_uid: &str) -> Option<HeadsetTarget>;

    /// The output's current audio profile, `None` when the device does not
    /// report one.
    fn current_profile(&self, output_id: u32) -> Option<AudioProfile>;

    /// Switches the headset's output format: `true` for Stereo HFP, `false`
    /// for A2DP. Fails with the CoreAudio status when the write is rejected.
    fn set_stereo_hfp(&self, output_id: u32, enable: bool) -> Result<(), i32>;

    /// Whether the device is still present.
    fn is_alive(&self, output_id: u32) -> bool;

    /// Whether anything renders audio through the device right now.
    fn is_running_somewhere(&self, output_id: u32) -> bool;

    /// Input-only activity. Unified devices may still render music while no
    /// capture runs; an unreadable activity probe must conservatively be busy.
    fn input_running(&self, target: &HeadsetTarget) -> bool;

    /// macOS's virtual main volume, which it keeps balanced across channels.
    fn virtual_main_volume(&self, output_id: u32) -> Option<f32>;

    /// One channel's scalar volume, `1` for left and `2` for right.
    fn channel_volume(&self, output_id: u32, channel: u8) -> Option<f32>;

    fn set_virtual_main_volume(&self, output_id: u32, level: f32) -> bool;

    fn set_channel_volume(&self, output_id: u32, channel: u8, level: f32) -> bool;

    /// Writes separate left and right levels (and their average as the virtual
    /// main volume) only while the output is in `expected`, so a deliberate
    /// balance survives the profile switch.
    fn set_output_volume(
        &self,
        output_id: u32,
        left: f32,
        right: f32,
        expected: AudioProfile,
    ) -> bool;

    /// Whether the output is muted, when the device reports a mute property.
    fn output_muted(&self, output_id: u32) -> Option<bool>;

    /// Mutes or unmutes the output; `false` when the device has no mute
    /// property.
    fn set_output_muted(&self, output_id: u32, muted: bool) -> bool;

    /// The device's nominal sample rate, 24 kHz in call audio and 48 kHz in
    /// Stereo HFP on the headsets this serves.
    fn nominal_sample_rate(&self, device_id: u32) -> Option<u32>;

    /// Attaches a no-op device IOProc whose stream usage disables every stream,
    /// keeping the microphone open without pulling or storing audio.
    fn hold_warm_input(&mut self, input_id: u32) -> bool;

    /// Stops and destroys the warm IOProc for `input_id`.
    fn release_warm_input(&mut self, input_id: u32);
}

/// A quiet pause that the zero-delay test timing skips entirely.
pub fn pause(duration: Duration) {
    if !duration.is_zero() {
        std::thread::sleep(duration);
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A deterministic [`BluetoothHal`] for the state and volume suites.

    use std::cell::RefCell;
    use std::rc::Rc;

    use super::{AudioProfile, BluetoothHal, HeadsetTarget};

    pub(crate) const OUTPUT_ID: u32 = 55;
    pub(crate) const INPUT_ID: u32 = 44;
    pub(crate) const INPUT_UID: &str = "AA:BB:CC:DD:EE:FF:input";
    pub(crate) const OUTPUT_UID: &str = "AA:BB:CC:DD:EE:FF:output";

    #[derive(Debug)]
    pub(crate) struct FakeState {
        pub(crate) input_uid: String,
        pub(crate) output_id: u32,
        pub(crate) input_id: u32,
        pub(crate) capable: bool,
        pub(crate) alive: bool,
        pub(crate) output_running: bool,
        pub(crate) input_running: bool,
        pub(crate) profile: AudioProfile,
        pub(crate) main: f32,
        pub(crate) left: f32,
        pub(crate) right: f32,
        pub(crate) muted: bool,
        pub(crate) channels_settable: bool,
        pub(crate) sample_rate: u32,
        pub(crate) engaged_rate: u32,
        pub(crate) rate_missing: bool,
        pub(crate) warm_rate: Option<u32>,
        pub(crate) fail_after_enable: bool,
        pub(crate) ignore_enable: bool,
        pub(crate) ignore_disable: bool,
        pub(crate) fail_disable: bool,
        pub(crate) warm_fails: bool,
        pub(crate) a2dp_levels: Option<(f32, f32)>,
        pub(crate) warm_input: Option<u32>,
        pub(crate) warm_starts: usize,
        pub(crate) warm_stops: usize,
        pub(crate) stereo_calls: Vec<bool>,
        pub(crate) fail_stereo: bool,
        pub(crate) sco_entry_volume: Option<f32>,
        pub(crate) writes: Vec<(u8, f32)>,
        pub(crate) centered_writes: Vec<f32>,
        pub(crate) rejected_centered_writes: usize,
    }

    impl Default for FakeState {
        fn default() -> Self {
            Self {
                input_uid: INPUT_UID.to_owned(),
                output_id: OUTPUT_ID,
                input_id: INPUT_ID,
                capable: false,
                alive: true,
                output_running: false,
                input_running: false,
                profile: AudioProfile::A2dp,
                main: 0.5,
                left: 0.5,
                right: 0.5,
                muted: false,
                channels_settable: true,
                sample_rate: 44_100,
                engaged_rate: 48_000,
                rate_missing: false,
                warm_rate: None,
                fail_after_enable: false,
                ignore_enable: false,
                ignore_disable: false,
                fail_disable: false,
                warm_fails: false,
                a2dp_levels: None,
                warm_input: None,
                warm_starts: 0,
                warm_stops: 0,
                stereo_calls: Vec::new(),
                fail_stereo: false,
                sco_entry_volume: None,
                writes: Vec::new(),
                centered_writes: Vec::new(),
                rejected_centered_writes: 0,
            }
        }
    }

    #[derive(Default, Clone)]
    pub(crate) struct FakeHal {
        state: Rc<RefCell<FakeState>>,
    }

    impl FakeHal {
        pub(crate) fn new(capable: bool) -> Self {
            let hal = Self::default();
            hal.configure(|state| state.capable = capable);
            hal
        }

        pub(crate) fn configure(&self, edit: impl FnOnce(&mut FakeState)) {
            edit(&mut self.state.borrow_mut());
        }

        pub(crate) fn read<R>(&self, read: impl FnOnce(&FakeState) -> R) -> R {
            read(&self.state.borrow())
        }

        pub(crate) fn main(&self) -> f32 {
            self.read(|state| state.main)
        }

        pub(crate) fn channels(&self) -> (f32, f32) {
            self.read(|state| (state.left, state.right))
        }

        pub(crate) fn profile(&self) -> AudioProfile {
            self.read(|state| state.profile)
        }

        pub(crate) fn stereo_calls(&self) -> Vec<bool> {
            self.read(|state| state.stereo_calls.clone())
        }

        pub(crate) fn warm_input(&self) -> Option<u32> {
            self.read(|state| state.warm_input)
        }

        pub(crate) fn centered_writes(&self) -> Vec<f32> {
            self.read(|state| state.centered_writes.clone())
        }

        fn target(state: &FakeState) -> HeadsetTarget {
            HeadsetTarget {
                output_id: state.output_id,
                input_id: state.input_id,
                input_uid: state.input_uid.clone(),
                output_uid: OUTPUT_UID.to_owned(),
                stereo_hfp_capable: state.capable,
            }
        }
    }

    impl BluetoothHal for FakeHal {
        fn find_headset_for_input_uid(&self, input_uid: &str) -> Option<HeadsetTarget> {
            let state = self.state.borrow();
            (input_uid == state.input_uid).then(|| Self::target(&state))
        }

        fn current_profile(&self, _output_id: u32) -> Option<AudioProfile> {
            Some(self.state.borrow().profile)
        }

        fn set_stereo_hfp(&self, _output_id: u32, enable: bool) -> Result<(), i32> {
            let mut state = self.state.borrow_mut();
            state.stereo_calls.push(enable);
            if state.fail_stereo || (!enable && state.fail_disable) {
                return Err(-1);
            }
            if (enable && state.ignore_enable) || (!enable && state.ignore_disable) {
                return Ok(());
            }
            if enable {
                state.profile = AudioProfile::Sco;
                state.sample_rate = state.engaged_rate;
                if let Some(level) = state.sco_entry_volume.take() {
                    state.main = level;
                    state.left = level;
                    state.right = level;
                }
            } else {
                state.profile = AudioProfile::A2dp;
                state.sample_rate = 44_100;
                if let Some((left, right)) = state.a2dp_levels {
                    state.left = left;
                    state.right = right;
                    state.main = (left + right) / 2.0;
                }
            }
            if enable && state.fail_after_enable {
                return Err(-2);
            }
            Ok(())
        }

        fn is_alive(&self, _output_id: u32) -> bool {
            self.state.borrow().alive
        }

        fn is_running_somewhere(&self, device_id: u32) -> bool {
            let state = self.state.borrow();
            if device_id == state.output_id {
                state.output_running
            } else if device_id == state.input_id {
                state.input_running
            } else {
                false
            }
        }

        fn input_running(&self, _target: &HeadsetTarget) -> bool {
            self.read(|state| state.input_running)
        }

        fn virtual_main_volume(&self, _output_id: u32) -> Option<f32> {
            Some(self.state.borrow().main)
        }

        fn channel_volume(&self, _output_id: u32, channel: u8) -> Option<f32> {
            let state = self.state.borrow();
            if !state.channels_settable {
                return None;
            }
            match channel {
                1 => Some(state.left),
                2 => Some(state.right),
                _ => None,
            }
        }

        fn set_virtual_main_volume(&self, _output_id: u32, level: f32) -> bool {
            let mut state = self.state.borrow_mut();
            state.main = level;
            state.writes.push((0, level));
            true
        }

        fn set_channel_volume(&self, _output_id: u32, channel: u8, level: f32) -> bool {
            let mut state = self.state.borrow_mut();
            if !state.channels_settable || !matches!(channel, 1 | 2) {
                return false;
            }
            if channel == 1 {
                state.left = level;
            } else {
                state.right = level;
            }
            state.writes.push((channel, level));
            true
        }

        fn set_output_volume(
            &self,
            _output_id: u32,
            left: f32,
            right: f32,
            expected: AudioProfile,
        ) -> bool {
            let mut state = self.state.borrow_mut();
            if state.profile != expected {
                state.rejected_centered_writes += 1;
                return false;
            }
            let main = (left + right) / 2.0;
            state.main = main;
            state.writes.push((0, main));
            if state.channels_settable {
                state.left = left;
                state.right = right;
                state.writes.push((1, left));
                state.writes.push((2, right));
            }
            state.centered_writes.push(main);
            true
        }

        fn output_muted(&self, _output_id: u32) -> Option<bool> {
            Some(self.state.borrow().muted)
        }

        fn set_output_muted(&self, _output_id: u32, muted: bool) -> bool {
            self.state.borrow_mut().muted = muted;
            true
        }

        fn nominal_sample_rate(&self, _device_id: u32) -> Option<u32> {
            self.read(|state| (!state.rate_missing).then_some(state.sample_rate))
        }

        fn hold_warm_input(&mut self, input_id: u32) -> bool {
            if self.read(|state| state.warm_fails) {
                return false;
            }
            let mut state = self.state.borrow_mut();
            if let Some(rate) = state.warm_rate {
                state.sample_rate = rate;
            }
            state.warm_input = Some(input_id);
            state.warm_starts += 1;
            state.input_running = true;
            true
        }

        fn release_warm_input(&mut self, input_id: u32) {
            let mut state = self.state.borrow_mut();
            if state.warm_input == Some(input_id) {
                state.warm_input = None;
                state.warm_stops += 1;
                state.input_running = false;
            }
        }
    }
}
