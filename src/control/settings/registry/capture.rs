//! Capture settings, present only in builds with the `capture` build option.

use super::Key;
#[cfg(hex_capture)]
use super::{Kind, key, optional};
#[cfg(hex_capture)]
use crate::app_settings::HotkeySlot;

/// Captures exist only in builds with the `capture` build option.
#[cfg(hex_capture)]
pub const CAPTURE_KEYS: &[Key] = &[
    key(
        "capture.enabled",
        Kind::Bool,
        "Annotate: record the screen while you draw and talk (on by default)",
    ),
    key(
        "capture.hotkey",
        Kind::Shortcut(HotkeySlot::Capture),
        "The Annotate shortcut: press to start recording and again to finish",
    ),
    optional(
        "capture.replay_hotkey",
        Kind::Shortcut(HotkeySlot::CaptureReplay),
        "Labs: shortcut to export the last 15 s from Annotate's rolling replay buffer, or hold to narrate over it (macOS 27+, with labs.annotate_replay); none turns it off",
    ),
    key(
        "capture.transcriber",
        Kind::Choice(&["parakeet", "apple"]),
        "What transcribes a capture's narration: Hex's loaded model or Apple's",
    ),
    optional(
        "capture.folder",
        Kind::Path,
        "Folder for new captures; none uses the annotations folder in Hex's application data",
    ),
    optional(
        "capture.media_days",
        RETENTION_DAYS,
        "Days a capture keeps its video and audio; none keeps them",
    ),
    optional(
        "capture.bundle_days",
        RETENTION_DAYS,
        "Days a capture is kept; none keeps it",
    ),
    key(
        "capture.routing",
        Kind::Json,
        "Where captures go among OpenCode sessions: router settings (autoSend, sites, apps, smartRouting, …) as a JSON object",
    ),
    optional(
        "capture.routing.agent_host",
        Kind::Text,
        "SSH host running OpenCode when sessions live on another computer; none uses this computer",
    ),
    optional(
        "capture.routing.agent_opencode",
        Kind::Text,
        "The `opencode` command on `capture.routing.agent_host`; none uses direct HTTP over SSH (falling back to `opencode`)",
    ),
    key(
        "capture.show_overlays_in_recordings",
        Kind::Bool,
        "Let screen recordings, captures included, show Hex's capsules, ink, and HUD (for demos)",
    ),
];
#[cfg(not(hex_capture))]
pub const CAPTURE_KEYS: &[Key] = &[];
#[cfg(hex_capture)]
const RETENTION_DAYS: Kind = Kind::Integer { min: 1, max: 3650 };
