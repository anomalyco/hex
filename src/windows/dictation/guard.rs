//! Small RAII guards for the Windows dictation listener loop.

use super::*;

/// This thread as the one [`wake`] unparks, until the listener returns.
pub(super) struct Woken(thread::ThreadId);

impl Woken {
    pub(super) fn register() -> Self {
        let current = thread::current();
        let id = current.id();
        *LISTENER.lock().unwrap_or_else(|error| error.into_inner()) = Some(current);
        Self(id)
    }
}

impl Drop for Woken {
    fn drop(&mut self) {
        let mut listener = LISTENER.lock().unwrap_or_else(|error| error.into_inner());
        if listener
            .as_ref()
            .is_some_and(|thread| thread.id() == self.0)
        {
            *listener = None;
        }
    }
}

pub(super) struct IndicatorGuard(pub(super) Option<crate::rune_hud::HudSender>);

impl Drop for IndicatorGuard {
    fn drop(&mut self) {
        if let Some(indicator) = &self.0 {
            indicator.send(crate::rune_hud::HudEvent::Reset);
        }
    }
}
