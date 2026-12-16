//! Host callbacks and Hex's own-window policy for screen capture.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use super::Event;

#[derive(Clone, Debug, Default)]
pub struct OwnWindows {
    /// Window IDs excluded from ScreenCaptureKit / Windows.Graphics.Capture recordings.
    pub excluded: Vec<u32>,
    /// Window IDs excluded even while `recorded` shows the host's own windows
    /// (pinned screenshots). Shared so changes apply to active recordings.
    pub always_excluded: Arc<Mutex<Vec<u32>>>,
    /// Click-through window IDs (such as the ink overlay) ignored when checking whether a click
    /// landed on the host's own UI.
    pub passthrough: Vec<u32>,
    /// Set, the recording shows the host's own windows.
    pub recorded: Arc<AtomicBool>,
}

/// What the host provides. Every method has a default except `emit`; `emit` and `log` must return
/// without blocking.
pub trait Host: Send + Sync + 'static {
    fn emit(&self, event: Event);
    fn log(&self, line: &str) {
        crate::log::scrawl_log(line);
    }
    fn metric(&self, name: &str, ms: f64) {
        crate::log::record_metric(name, ms);
    }
    fn clipboard(&self) -> Option<&dyn crate::handoff::Clipboard> {
        None
    }
    fn own_windows(&self) -> OwnWindows {
        OwnWindows::default()
    }
}

pub struct ChannelHost {
    sender: flume::Sender<Event>,
}

impl ChannelHost {
    pub fn new(sender: flume::Sender<Event>) -> Self {
        Self { sender }
    }
}

impl Host for ChannelHost {
    fn emit(&self, event: Event) {
        let _ = self.sender.try_send(event);
    }
}
