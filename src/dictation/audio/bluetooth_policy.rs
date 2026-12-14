//! Bluetooth microphone lifecycle and media-aware teardown for macOS dictation.
//!
//! Opening a Bluetooth input on macOS switches the headset out of stereo A2DP
//! into bidirectional hands-free call audio: `bluetoothd` claims paired AirPods
//! L2CAP / DoAP / AACP channels exclusively in user space
//! (`IOBluetoothDevice.openL2CAPChannelSync` is refused on system-owned PSMs,
//! and CoreAudio exposes no macOS equivalent of iOS 26's
//! `bluetoothHighQualityRecording`). By default startup leaves a Bluetooth
//! input closed, paused or active media closes it at `0 s` before resuming, and
//! a quiet room holds a `20 s` burst window. With **Labs › Keep Bluetooth
//! microphone warm** (`labs.keep_bluetooth_mic_warm`) on, Hex keeps the
//! Bluetooth input open across dictations so every utterance starts in `<100 ms`
//! without profile switching or spatial recentering, at the cost of keeping
//! headset audio quality active while open.

#[cfg(test)]
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use super::FinishTail;
use crate::audio::recording_environment::RecordingEnvironmentSession;
use crate::audio::{CaptureInstant, RecoveringAudioInput};
use crate::dictation::Finish;
use crate::feedback;

/// Quiet post-dictation burst window for a Bluetooth microphone.
pub(super) const BLUETOOTH_BURST_WINDOW: Duration = Duration::from_secs(20);
const OUTPUT_POLL_INTERVAL: Duration = Duration::from_millis(500);

pub(super) struct BluetoothPolicy {
    deadline: Option<Instant>,
    last_output_check: Option<Instant>,
    stereo_enabled: Option<bool>,
    #[cfg(test)]
    keep_warm: Option<bool>,
    #[cfg(test)]
    probe: Option<Arc<dyn Fn() -> Option<bool> + Send + Sync>>,
}

impl Default for BluetoothPolicy {
    fn default() -> Self {
        Self {
            deadline: None,
            last_output_check: None,
            stereo_enabled: Some(crate::labs::airpods_stereo()),
            #[cfg(test)]
            keep_warm: None,
            #[cfg(test)]
            probe: None,
        }
    }
}

impl BluetoothPolicy {
    pub(super) fn clear(&mut self) {
        self.deadline = None;
        self.last_output_check = None;
    }

    pub(super) fn keeps_warm(&self) -> bool {
        #[cfg(test)]
        if let Some(keep_warm) = self.keep_warm {
            return keep_warm;
        }
        crate::labs::keep_bluetooth_mic_warm()
    }

    pub(super) fn other_output_running(&mut self, now: Instant) -> bool {
        self.last_output_check = Some(now);
        #[cfg(test)]
        if let Some(probe) = &self.probe {
            return probe() == Some(true);
        }
        crate::microphone_activity::any_other_process_running_output() == Some(true)
    }

    pub(super) fn arm(&mut self, now: Instant, window: Duration) {
        self.deadline = Some(now + window);
        self.last_output_check = Some(now);
    }

    pub(super) fn may_close_when_idle(&mut self, now: Instant, window: Duration) -> bool {
        if window.is_zero() {
            self.clear();
            return true;
        }
        let due_poll = self.deadline.is_none()
            || self
                .last_output_check
                .is_none_or(|at| now.saturating_duration_since(at) >= OUTPUT_POLL_INTERVAL);
        if due_poll && self.other_output_running(now) {
            self.clear();
            return true;
        }
        let deadline = (*self.deadline.get_or_insert(now + window)).min(now + window);
        self.deadline = Some(deadline);
        if now >= deadline {
            self.clear();
            return true;
        }
        false
    }

    #[cfg(test)]
    pub(super) fn set_keep_warm_for_test(&mut self, keep_warm: Option<bool>) {
        self.keep_warm = keep_warm;
    }

    #[cfg(test)]
    pub(super) fn set_output_probe_for_test(
        &mut self,
        probe: impl Fn() -> Option<bool> + Send + Sync + 'static,
    ) {
        self.probe = Some(Arc::new(probe));
    }
}

pub(super) fn open_initial_input(
    device_override: Option<&str>,
    selection_revision: u64,
    selected_device: Option<&str>,
    release_while_idle: bool,
    bluetooth_lookup: impl FnOnce(Option<&str>, Option<&str>) -> Option<String>,
) -> (RecoveringAudioInput, Option<String>) {
    // The opener coordinates with the stereo worker before creating a stream.
    let keep_bluetooth_warm = crate::labs::keep_bluetooth_mic_warm();
    open_initial_input_with(
        device_override,
        selection_revision,
        selected_device,
        release_while_idle,
        keep_bluetooth_warm,
        bluetooth_lookup,
    )
}

pub(super) fn open_initial_input_with(
    device_override: Option<&str>,
    selection_revision: u64,
    selected_device: Option<&str>,
    release_while_idle: bool,
    keep_bluetooth_warm: bool,
    bluetooth_lookup: impl FnOnce(Option<&str>, Option<&str>) -> Option<String>,
) -> (RecoveringAudioInput, Option<String>) {
    if release_while_idle {
        return (
            RecoveringAudioInput::closed(device_override, selection_revision, selected_device),
            None,
        );
    }
    if !keep_bluetooth_warm && let Some(name) = bluetooth_lookup(device_override, selected_device) {
        let input = RecoveringAudioInput::closed_for_bluetooth(
            device_override,
            selection_revision,
            selected_device,
        );
        return (input, Some(name));
    }
    (
        RecoveringAudioInput::open(device_override, selection_revision, selected_device),
        None,
    )
}

#[cfg(target_os = "macos")]
fn stereo_hfp_engaged(input: &RecoveringAudioInput) -> bool {
    input
        .device_uid()
        .is_some_and(crate::audio::airpods_stereo::is_engaged_for_uid)
}

#[cfg(not(target_os = "macos"))]
fn stereo_hfp_engaged(_input: &RecoveringAudioInput) -> bool {
    false
}

impl super::Owner {
    pub(super) fn closes_for_bluetooth(&self) -> bool {
        self.is_bluetooth() && !self.bluetooth_policy.keeps_warm()
    }

    /// Whether ending or cancelling a capture on a Bluetooth microphone must
    /// sequence stream close / burst window before resuming paused media.
    /// While Stereo HFP holds the headset, closing Hex's stream would not
    /// return it to A2DP anyway, so keep the stop tone and skip the burst.
    pub(super) fn teardowns_bluetooth(&self) -> bool {
        if stereo_hfp_engaged(&self.input) {
            return false;
        }
        self.is_bluetooth()
            && (!self.bluetooth_policy.keeps_warm() || self.release_while_idle || self.away)
    }

    pub(super) fn on_open_failed(&mut self, error: &str) {
        if !self.input.is_active() && (self.capture_sink_open() || !self.releases_while_idle()) {
            self.input.back_off_open_failure(error);
            self.state.recovering.store(true, Ordering::Release);
        }
        self.reconcile_input();
    }

    pub(super) fn after_selecting_microphone(&mut self, was_bluetooth: bool, device: Option<&str>) {
        if was_bluetooth
            && !self.release_while_idle
            && !self.away
            && self.input_idle()
            && !self.input.is_active()
        {
            if !self.bluetooth_policy.keeps_warm()
                && let Some(name) = crate::audio::bluetooth_idle_device(None, device)
            {
                *self
                    .state
                    .device_name
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = name;
            } else {
                self.input.request_open();
            }
        }
    }

    fn bluetooth_idle_window(&self) -> Duration {
        if self.away {
            return Duration::ZERO;
        }
        if !self.release_while_idle {
            return BLUETOOTH_BURST_WINDOW;
        }
        if self.bluetooth_policy.keeps_warm() {
            return self.linger.configured_window().unwrap_or(Duration::ZERO);
        }
        self.linger
            .configured_window()
            .map_or(Duration::ZERO, |window| window.min(BLUETOOTH_BURST_WINDOW))
    }

    pub(super) fn finish_capture(
        &mut self,
        at: CaptureInstant,
        finish_tail: FinishTail,
        reply: SyncSender<Finish>,
    ) {
        crate::audio::airpods_stereo::note_dictation_activity();
        // Labs › Stop immediately in Toggle mode keeps a late buffer that
        // holds the press, then nothing after it: no tail, and no wait for one.
        let (tail, waits) = match finish_tail {
            FinishTail::After(tail) => (tail, !tail.is_zero()),
            FinishTail::Immediate => (Duration::ZERO, false),
        };
        self.capture.limit_stream_to(at, tail);
        self.drain_through(at);
        let bluetooth = self.teardowns_bluetooth();
        let announced = matches!(self.slot, super::CaptureSlot::Recording { .. })
            && (waits || finish_tail == FinishTail::Immediate)
            && self.capture.would_transcribe(at);
        if !bluetooth && announced {
            self.capture
                .end_recording_environment_then(feedback::deferred_stop());
        }
        let tone = if bluetooth {
            Duration::ZERO
        } else {
            feedback::stop_tone_length()
        };
        let (tail, deferred) = if announced && waits {
            self.drain_tail(at, tone)
        } else {
            (tail, None)
        };
        self.capture.apply_suppression_report();
        let environment = bluetooth
            .then(|| self.capture.take_recording_environment())
            .flatten();
        let mut finish = match self.slot {
            super::CaptureSlot::Pending(_) => {
                if !self.capture_sink_open() {
                    self.input.cancel_open();
                }
                Finish::Discard
            }
            super::CaptureSlot::Recording { .. } => self.capture.finish_with_tail(at, tail),
            super::CaptureSlot::Idle => Finish::Discard,
        };
        crate::audio::airpods_stereo::note_dictation_finished();
        self.leave();
        if bluetooth {
            self.teardown_bluetooth_environment(environment, announced);
        }
        if let Finish::Transcribe(clip) = &mut finish {
            clip.set_source(self.clip_source());
            if clip.is_digital_silence() {
                self.reopen_silent_stream();
            }
        }
        let _ = reply.send(finish);
        if let Some(event) = deferred {
            self.handle_input(event);
        }
    }

    pub(super) fn teardown_bluetooth_environment(
        &mut self,
        environment: Option<RecordingEnvironmentSession>,
        announced: bool,
    ) {
        let now = Instant::now();
        let paused_media = environment
            .as_ref()
            .is_some_and(RecordingEnvironmentSession::paused_media);
        let window = self.bluetooth_idle_window();
        let close_now = paused_media
            || self.away
            || window.is_zero()
            || (!self.bluetooth_policy.keeps_warm()
                && self.bluetooth_policy.other_output_running(now));
        if !self.capture_sink_open() {
            if close_now {
                self.linger.clear();
                self.bluetooth_policy.clear();
                if self.input.is_active() {
                    self.close_input();
                }
            } else if self.input.is_open() {
                if self.closes_for_bluetooth() {
                    self.bluetooth_policy.arm(now, window);
                } else {
                    let _ = self.linger.may_close(now, false);
                }
            }
        }
        match (environment, announced) {
            (Some(session), true) => session.end_then(feedback::deferred_stop()),
            (None, true) => feedback::deferred_stop()(),
            (Some(session), false) => drop(session),
            (None, false) => {}
        }
    }

    pub(super) fn reconcile_input_at(&mut self, now: Instant) {
        let stereo = crate::labs::airpods_stereo();
        if self.input_idle() {
            let changed = self
                .bluetooth_policy
                .stereo_enabled
                .replace(stereo)
                .is_some_and(|previous| previous != stereo);
            // Release the stream admission before changing profiles. An active
            // dictation keeps its stream until its normal finish path.
            if changed && self.is_bluetooth() && self.input.is_active() {
                self.close_input();
            }
        }
        let keep_bluetooth_warm = self.bluetooth_policy.keeps_warm();
        self.input
            .request_voice_isolation(crate::labs::voice_isolation(), self.input_idle());
        if self.capture_sink_open()
            || (!self.closes_for_bluetooth() && !self.release_while_idle && !self.away)
        {
            if self.release_while_idle || self.away {
                self.linger.may_close(now, true);
            }
            self.bluetooth_policy.clear();
            if !self.input.is_active() {
                if self.is_bluetooth() && keep_bluetooth_warm && !self.capture_sink_open() {
                    self.input.request_open();
                } else {
                    self.input.request_recovery();
                    self.state.recovering.store(true, Ordering::Release);
                }
            }
            self.note_open();
            return;
        }
        let busy = !self.capture_idle();
        if !self.closes_for_bluetooth() {
            if self.input.is_active() && ((self.away && !busy) || self.linger.may_close(now, busy))
            {
                self.linger.clear();
                self.close_input();
            }
        } else if busy {
            self.linger.may_close(now, true);
            self.bluetooth_policy.clear();
        } else if self.input.is_active() {
            let window = self.bluetooth_idle_window();
            if !self.input.is_open()
                || self.away
                || self.bluetooth_policy.may_close_when_idle(now, window)
            {
                self.linger.clear();
                self.bluetooth_policy.clear();
                self.close_input();
            }
        }
        self.note_open();
    }
}

#[cfg(test)]
mod tests;
