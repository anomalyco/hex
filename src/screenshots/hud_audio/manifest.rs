//! Owner-only `hud_audio.json` sidecar describing captured HUD audio files.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::rune_ui::capture_capsule::hud::contract::{HudError, HudMeterChannel};

use super::model::{ERR_IO, FinishedTrack, SIDECAR_NAME};

fn kind_name(channel: HudMeterChannel) -> &'static str {
    match channel {
        HudMeterChannel::Microphone => "mic",
        HudMeterChannel::SystemAudio => "system",
    }
}

fn duration_ms(frames: u64, sample_rate: u32) -> u64 {
    if sample_rate == 0 {
        return 0;
    }
    let millis = u128::from(frames) * 1_000 / u128::from(sample_rate);
    u64::try_from(millis).unwrap_or(u64::MAX)
}

/// Writes `bundle/hud_audio.json` from finalized tracks. Returns the sidecar
/// path, or `ERR_IO` when it could not be written; existing files are never
/// replaced (`write_private` uses create_new).
pub(super) fn write_manifest(
    bundle: &Path,
    anchor_ns: u64,
    tracks: &[FinishedTrack],
) -> Result<PathBuf, HudError> {
    let path = bundle.join(SIDECAR_NAME);
    let files: Vec<Value> = tracks
        .iter()
        .map(|track| {
            let gaps: Vec<Value> = track
                .gaps
                .iter()
                .map(|gap| json!({"start_ms": gap.start_ms, "end_ms": gap.end_ms}))
                .collect();
            json!({
                "name": track.name,
                "kind": kind_name(track.channel),
                "sample_rate": track.sample_rate,
                "channels": track.channels,
                "anchor_ns": track.anchor_ns,
                "frames": track.duration_frames,
                "duration_ms": duration_ms(track.duration_frames, track.sample_rate),
                "gaps_ms": gaps,
            })
        })
        .collect();
    let manifest = json!({
        "version": 1,
        "anchor_ns": anchor_ns,
        "files": files,
    });
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|_| ERR_IO.clone())?;
    super::super::save::write_private(&path, &bytes, false).map_err(|_| {
        tracing::warn!(
            code = "hud_audio_sidecar_failed",
            "could not write audio sidecar"
        );
        ERR_IO.clone()
    })?;
    Ok(path)
}
