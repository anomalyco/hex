//! Recording HUD audio preview and switchable live capture.
//!
//! Two real, device-backed paths behind the HUD contract:
//! - [`PreviewAudio`]: setup-only meter-only mic + system audio, independent
//!   real five-bar levels, no samples saved, disabled inputs never opened,
//!   synchronous stop/release before a take starts.
//! - [`LiveAudio`]: mid-take mic/system toggles including initially disabled
//!   and initially on, separate real levels, bounded queues, synchronous ack
//!   after opening or fully releasing a source, fail-closed failures that
//!   revert a channel and notice the controller without ending the recording.
//!
//! Files are contiguous padded PCM16 WAVs anchored at the take's host-clock
//! `anchor`: native-rate mono `mic.wav` (only if the mic delivered audio) and
//! 48 kHz stereo `system.wav` (only if system audio delivered audio), plus an
//! owner-only `hud_audio.json` sidecar for discovery and offsets. Disabled
//! and open-latency spans are exact digital silence, never captured samples;
//! levels are computed only from real PCM received while the channel is on.

#![cfg(all(target_os = "macos", hex_capture))]

mod manifest;
mod meter;
mod model;
mod notice;
mod preview;
mod session;
mod system;
mod timeline;
mod worker;

#[cfg(test)]
mod tests;

pub(crate) use model::LiveAudioConfig;
pub(crate) use preview::PreviewAudio;
pub(crate) use worker::{LiveAudio, LiveAudioStop};
