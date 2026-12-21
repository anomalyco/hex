//! One live HUD take's audio state machine: per-channel enabled windows,
//! padded WAV tracks, independent real PCM meters, bounded notices, and the
//! final owner-only sidecar. The capture thread opens/stops real sources and
//! feeds this session; tests drive it with synthetic PCM.

use std::path::PathBuf;
use std::sync::Arc;

use crate::audio::CaptureInstant;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudError, HudInputChannel, HudLevelFrame, HudMeterChannel, HudStatus,
};

use super::manifest::write_manifest;
use super::meter::PeakMeter;
use super::model::{
    ERR_BUSY, ERR_MIC_FORMAT, ERR_NO_MIC, FinishedTrack, LEVEL_TICK_NS, LiveFlags, MIC_CHANNELS,
    MIC_FILE_NAME, MicSource, SIDECAR_NAME, SYSTEM_CHANNELS, SYSTEM_FILE_NAME,
};
use super::notice::NoticeSender;
use super::timeline::PaddedTrack;

pub(super) struct LiveSession {
    session_id: u64,
    generation: u64,
    bundle: PathBuf,
    anchor: CaptureInstant,
    mic_source: MicSource,
    notices: NoticeSender,
    flags: Arc<LiveFlags>,
    mic_track: PaddedTrack,
    system_track: PaddedTrack,
    mic_on: bool,
    system_on: bool,
    mic_closing: bool,
    system_closing: bool,
    mic_meter: Option<PeakMeter>,
    system_meter: Option<PeakMeter>,
    last_level_emit: Option<CaptureInstant>,
}

impl LiveSession {
    #[allow(
        clippy::too_many_arguments,
        reason = "one take's complete session state"
    )]
    pub(super) fn new(
        session_id: u64,
        generation: u64,
        bundle: PathBuf,
        anchor: CaptureInstant,
        mic_source: MicSource,
        flags: Arc<LiveFlags>,
        notices: NoticeSender,
    ) -> Self {
        let mic_track = PaddedTrack::new(
            bundle.join(MIC_FILE_NAME),
            MIC_FILE_NAME,
            HudMeterChannel::Microphone,
            MIC_CHANNELS,
            anchor,
        );
        let system_track = PaddedTrack::new(
            bundle.join(SYSTEM_FILE_NAME),
            SYSTEM_FILE_NAME,
            HudMeterChannel::SystemAudio,
            SYSTEM_CHANNELS,
            anchor,
        );
        Self {
            session_id,
            generation,
            bundle,
            anchor,
            mic_source,
            notices,
            flags,
            mic_track,
            system_track,
            mic_on: false,
            system_on: false,
            mic_closing: false,
            system_closing: false,
            mic_meter: None,
            system_meter: None,
            last_level_emit: None,
        }
    }

    pub(super) fn mic_source(&self) -> &MicSource {
        &self.mic_source
    }

    pub(super) fn mic_enabled(&self) -> bool {
        self.mic_on
    }

    pub(super) fn system_enabled(&self) -> bool {
        self.system_on
    }

    pub(super) fn enabled(&self, channel: HudMeterChannel) -> bool {
        match channel {
            HudMeterChannel::Microphone => self.mic_on,
            HudMeterChannel::SystemAudio => self.system_on,
        }
    }

    pub(super) fn mic_closing(&self) -> bool {
        self.mic_closing
    }

    pub(super) fn system_closing(&self) -> bool {
        self.system_closing
    }

    pub(super) fn mic_locked_rate(&self) -> Option<u32> {
        self.mic_track.locked_rate()
    }

    pub(super) fn flush_notices(&mut self) {
        self.notices.flush_pending();
    }

    /// Bounds both tracks to the listener's exact stop instant even when the
    /// shared sink closes or events arrive while the worker is mid-drain.
    pub(super) fn sync_stop(&mut self) -> Option<CaptureInstant> {
        let at = self.flags.stop_at_instant()?;
        if self.mic_on && !self.mic_closing {
            self.begin_microphone_close(at);
        }
        if self.system_on && !self.system_closing {
            self.begin_system_close(at);
        }
        Some(at)
    }

    // ── Microphone ──────────────────────────────────────────────────────────

    pub(super) fn begin_microphone(&mut self, at: CaptureInstant) -> Result<(), HudError> {
        if self.mic_on {
            return Err(ERR_BUSY.clone());
        }
        if matches!(self.mic_source, MicSource::None) {
            return Err(ERR_NO_MIC.clone());
        }
        self.mic_track.begin(at)?;
        self.mic_on = true;
        self.mic_closing = false;
        self.mic_meter = None;
        self.flags.set(HudMeterChannel::Microphone, true);
        Ok(())
    }

    /// Bounds already-queued/arriving microphone chunks to `at` before the
    /// capture thread sends the disable ack; clears live levels immediately.
    pub(super) fn begin_microphone_close(&mut self, at: CaptureInstant) {
        if !self.mic_on {
            return;
        }
        self.mic_closing = true;
        self.mic_track.begin_close(at);
        self.mic_meter = None;
    }

    pub(super) fn push_microphone(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        captured_through: CaptureInstant,
    ) -> Result<(), HudError> {
        if !self.mic_on {
            return Ok(());
        }
        let _ = self.sync_stop();
        if let Some(previous) = self.mic_track.locked_rate()
            && previous != sample_rate
        {
            return Err(ERR_MIC_FORMAT.clone());
        }
        self.mic_track
            .push(samples, sample_rate, captured_through)?;
        if !self.mic_closing {
            let meter = self
                .mic_meter
                .get_or_insert_with(|| PeakMeter::new(sample_rate));
            meter.push_mono(samples, sample_rate, captured_through.as_nanos());
        }
        Ok(())
    }

    pub(super) fn end_microphone(&mut self, at: CaptureInstant) -> Result<(), HudError> {
        if !self.mic_on {
            return Ok(());
        }
        let result = self.mic_track.end(at);
        self.mic_on = false;
        self.mic_closing = false;
        self.mic_meter = None;
        self.flags.set(HudMeterChannel::Microphone, false);
        if let Err(error) = &result {
            self.notices.push_status(HudStatus::Input {
                session_id: self.session_id,
                generation: self.generation,
                channel: HudInputChannel::Microphone,
                on: false,
                reason: Some(error.clone()),
            });
        }
        result
    }

    /// A mid-take device/stream failure turns the channel off, pads the file
    /// through `at`, and carries a visible status; the take keeps recording.
    pub(super) fn fail_microphone(&mut self, at: CaptureInstant, error: HudError) -> bool {
        let was_on = self.mic_on;
        if was_on {
            self.mic_closing = true;
            self.mic_track.begin_close(at);
            let _ = self.mic_track.end(at);
            self.mic_on = false;
            self.mic_closing = false;
            self.mic_meter = None;
            self.flags.set(HudMeterChannel::Microphone, false);
        }
        self.notices.push_status(HudStatus::Input {
            session_id: self.session_id,
            generation: self.generation,
            channel: HudInputChannel::Microphone,
            on: false,
            reason: Some(error),
        });
        was_on
    }

    // ── System audio ────────────────────────────────────────────────────────

    pub(super) fn begin_system(&mut self, at: CaptureInstant) -> Result<(), HudError> {
        if self.system_on {
            return Err(ERR_BUSY.clone());
        }
        self.system_track.begin(at)?;
        self.system_on = true;
        self.system_closing = false;
        self.system_meter = None;
        self.flags.set(HudMeterChannel::SystemAudio, true);
        Ok(())
    }

    pub(super) fn begin_system_close(&mut self, at: CaptureInstant) {
        if !self.system_on {
            return;
        }
        self.system_closing = true;
        self.system_track.begin_close(at);
        self.system_meter = None;
    }

    pub(super) fn push_system(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        captured_through: CaptureInstant,
    ) -> Result<(), HudError> {
        if !self.system_on {
            return Ok(());
        }
        let _ = self.sync_stop();
        self.system_track
            .push(samples, sample_rate, captured_through)?;
        if !self.system_closing {
            let meter = self
                .system_meter
                .get_or_insert_with(|| PeakMeter::new(sample_rate));
            meter.push_stereo(samples, sample_rate, captured_through.as_nanos());
        }
        Ok(())
    }

    pub(super) fn end_system(&mut self, at: CaptureInstant) -> Result<(), HudError> {
        if !self.system_on {
            return Ok(());
        }
        let result = self.system_track.end(at);
        self.system_on = false;
        self.system_closing = false;
        self.system_meter = None;
        self.flags.set(HudMeterChannel::SystemAudio, false);
        if let Err(error) = &result {
            self.notices.push_status(HudStatus::Input {
                session_id: self.session_id,
                generation: self.generation,
                channel: HudInputChannel::SystemAudio,
                on: false,
                reason: Some(error.clone()),
            });
        }
        result
    }

    pub(super) fn fail_system(&mut self, at: CaptureInstant, error: HudError) -> bool {
        let was_on = self.system_on;
        if was_on {
            self.system_closing = true;
            self.system_track.begin_close(at);
            let _ = self.system_track.end(at);
            self.system_on = false;
            self.system_closing = false;
            self.system_meter = None;
            self.flags.set(HudMeterChannel::SystemAudio, false);
        }
        self.notices.push_status(HudStatus::Input {
            session_id: self.session_id,
            generation: self.generation,
            channel: HudInputChannel::SystemAudio,
            on: false,
            reason: Some(error),
        });
        was_on
    }

    // ── Levels, finish, discard ─────────────────────────────────────────────

    /// Emits one real level frame per enabled, open channel at each 140 ms
    /// host-clock tick. Disabled channels emit nothing; stale PCM meters
    /// decay to zero after 250 ms without samples.
    pub(super) fn emit_levels(&mut self, now: CaptureInstant) {
        if let Some(last) = self.last_level_emit
            && now.as_nanos().saturating_sub(last.as_nanos()) < LEVEL_TICK_NS
        {
            return;
        }
        self.last_level_emit = Some(now);
        let host_ns = now.as_nanos();
        if self.mic_on
            && !self.mic_closing
            && let Some(meter) = &self.mic_meter
        {
            self.notices.push_level(HudLevelFrame {
                session_id: self.session_id,
                generation: self.generation,
                channel: HudMeterChannel::Microphone,
                peaks: meter.peaks(host_ns),
                host_ns,
            });
        }
        if self.system_on
            && !self.system_closing
            && let Some(meter) = &self.system_meter
        {
            self.notices.push_level(HudLevelFrame {
                session_id: self.session_id,
                generation: self.generation,
                channel: HudMeterChannel::SystemAudio,
                peaks: meter.peaks(host_ns),
                host_ns,
            });
        }
    }

    /// Ends both channels at `stop_at`, finalizes written tracks, and writes
    /// the owner-only sidecar when at least one track exists.
    pub(super) fn finish(&mut self, stop_at: CaptureInstant) -> Result<(), HudError> {
        if self.mic_on {
            let _ = self.end_microphone(stop_at);
        }
        if self.system_on {
            let _ = self.end_system(stop_at);
        }
        let mic = self.mic_track.finish(stop_at);
        let system = self.system_track.finish(stop_at);
        let mut error = None;
        let mut tracks: Vec<FinishedTrack> = Vec::new();
        match mic {
            Ok(Some(track)) => tracks.push(track),
            Ok(None) => {}
            Err(failure) => {
                if error.is_none() {
                    error = Some(failure);
                }
            }
        }
        match system {
            Ok(Some(track)) => tracks.push(track),
            Ok(None) => {}
            Err(failure) => {
                if error.is_none() {
                    error = Some(failure);
                }
            }
        }
        if !tracks.is_empty()
            && let Err(failure) = write_manifest(&self.bundle, self.anchor.as_nanos(), &tracks)
            && error.is_none()
        {
            error = Some(failure);
        }
        match error {
            Some(failure) => Err(failure),
            None => Ok(()),
        }
    }

    pub(super) fn discard(&mut self) {
        self.mic_track.discard();
        self.system_track.discard();
        let _ = std::fs::remove_file(self.bundle.join(SIDECAR_NAME));
        self.mic_on = false;
        self.system_on = false;
        self.mic_closing = false;
        self.system_closing = false;
        self.mic_meter = None;
        self.system_meter = None;
        self.flags.set(HudMeterChannel::Microphone, false);
        self.flags.set(HudMeterChannel::SystemAudio, false);
    }
}
