//! One outstanding command's correlation data, timeout deadline, and the
//! small amount of live-input state needed to ignore a late success after an
//! engine-side device failure already turned that input off.

use crate::rune_ui::capture_capsule::hud::contract::{
    HudCommand, HudCommandBody, HudCommandKind, HudInputChannel, HudPending,
};

/// Every accepted command has this long to receive its terminal ack before
/// the controller turns the silence into a visible error ack.
pub(crate) const COMMAND_TIMEOUT_NS: u64 = 8_000_000_000;
/// Explicit camera enable can wait on the macOS camera permission prompt. The
/// controller stays non-blocking while this longer deadline covers that wait.
const CAMERA_ENABLE_TIMEOUT_NS: u64 = 125_000_000_000;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingCommand {
    pub(crate) command: HudCommand,
    pub(crate) deadline_ns: u64,
    /// A worker status already made this input's requested state obsolete
    /// (for example, a device failure during an enable request). Its late ack
    /// is still consumed but may not re-enable the input.
    pub(crate) input_aborted_by_status: bool,
}

impl PendingCommand {
    pub(crate) fn new(command: HudCommand, now_ns: u64) -> Self {
        let timeout = match &command.body {
            HudCommandBody::SetInput {
                channel: HudInputChannel::Camera,
                on: true,
            } => CAMERA_ENABLE_TIMEOUT_NS,
            _ => COMMAND_TIMEOUT_NS,
        };
        Self {
            command,
            deadline_ns: now_ns.saturating_add(timeout),
            input_aborted_by_status: false,
        }
    }

    pub(crate) fn kind(&self) -> HudCommandKind {
        self.command.kind()
    }

    pub(crate) fn pending(&self) -> HudPending {
        self.command.pending()
    }

    pub(crate) fn is_preview(&self) -> bool {
        matches!(
            self.kind(),
            HudCommandKind::Preview | HudCommandKind::StopPreview
        )
    }

    pub(crate) fn is_due(&self, now_ns: u64) -> bool {
        now_ns >= self.deadline_ns
    }

    pub(crate) fn input(&self) -> Option<(HudInputChannel, bool)> {
        match &self.command.body {
            HudCommandBody::SetInput { channel, on } => Some((*channel, *on)),
            _ => None,
        }
    }
}
