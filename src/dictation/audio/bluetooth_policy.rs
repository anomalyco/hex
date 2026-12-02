//! Bluetooth microphone lifecycle and media-aware teardown for macOS dictation.
//!
//! Opening a Bluetooth input switches the headset out of stereo A2DP into mono
//! call audio: startup leaves it closed, paused or active media closes it at
//! `0 s` before resuming, and a quiet room holds a `20 s` burst window.

#[cfg(test)]
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use crate::audio::recording_environment::RecordingEnvironmentSession;
use crate::audio::{CaptureInstant, RecoveringAudioInput};
use crate::dictation::Finish;
use crate::feedback;

/// Quiet post-dictation burst window for a Bluetooth microphone.
pub(super) const BLUETOOTH_BURST_WINDOW: Duration = Duration::from_secs(20);
const OUTPUT_POLL_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct BluetoothPolicy {
    deadline: Option<Instant>,
    last_output_check: Option<Instant>,
    #[cfg(test)]
    probe: Option<Arc<dyn Fn() -> Option<bool> + Send + Sync>>,
}

impl BluetoothPolicy {
    pub(super) fn clear(&mut self) {
        self.deadline = None;
        self.last_output_check = None;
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
    if release_while_idle {
        return (
            RecoveringAudioInput::closed(device_override, selection_revision, selected_device),
            None,
        );
    }
    if let Some(name) = bluetooth_lookup(device_override, selected_device) {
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

impl super::Owner {
    fn bluetooth_idle_window(&self) -> Duration {
        if !self.release_while_idle {
            return BLUETOOTH_BURST_WINDOW;
        }
        self.linger
            .configured_window()
            .map_or(Duration::ZERO, |window| window.min(BLUETOOTH_BURST_WINDOW))
    }

    pub(super) fn finish_capture(
        &mut self,
        at: CaptureInstant,
        tail: Duration,
        reply: SyncSender<Finish>,
    ) {
        self.capture.limit_stream_to(at, tail);
        self.drain_through(at);
        let bluetooth = self.is_bluetooth();
        let announced = matches!(self.slot, super::CaptureSlot::Recording { .. })
            && !tail.is_zero()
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
        let (tail, deferred) = if announced {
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
            || self.bluetooth_policy.other_output_running(now);
        if !self.capture_sink_open() {
            if close_now {
                self.linger.clear();
                self.bluetooth_policy.clear();
                if self.input.is_active() {
                    self.close_input();
                }
            } else if self.input.is_open() {
                self.bluetooth_policy.arm(now, window);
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
        self.input
            .request_voice_isolation(crate::labs::voice_isolation(), self.input_idle());
        if self.capture_sink_open() || (!self.is_bluetooth() && !self.release_while_idle) {
            if self.release_while_idle {
                self.linger.may_close(now, true);
            }
            self.bluetooth_policy.clear();
            if !self.input.is_active() {
                self.input.request_recovery();
                self.state.recovering.store(true, Ordering::Release);
            }
            self.note_open();
            return;
        }
        let busy = !self.capture_idle();
        if !self.is_bluetooth() {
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
            if self.away || self.bluetooth_policy.may_close_when_idle(now, window) {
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
