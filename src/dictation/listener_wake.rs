//! Wakes the dictation listener's idle wait when work arrives on any of its
//! queues.
//!
//! The listener sleeps once per pass waiting for recognition audio. While the
//! microphone is released no audio comes, so a shortcut press or a finished
//! job queued on its own channel waited out the rest of that sleep (up to
//! 20 ms) before the HUD heard it (#4021). Every producer now rings this
//! after it queues: the ring is a single flag, so pending rings coalesce, and
//! it is set under the same lock the sleeper checks, so a ring between the
//! listener's last empty check and its sleep is never lost.

use std::sync::mpsc::{self, SendError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
pub(crate) struct ListenerWake(Arc<(Mutex<bool>, Condvar)>);

impl ListenerWake {
    /// Wakes the listener, or makes its next wait return at once. Never
    /// blocks beyond the flag's lock.
    pub(crate) fn ring(&self) {
        let (rung, wake) = &*self.0;
        *rung.lock().unwrap_or_else(|error| error.into_inner()) = true;
        wake.notify_one();
    }

    /// Drops a pending ring, for a reader about to take the work it
    /// announced.
    pub(crate) fn clear(&self) {
        let (rung, _) = &*self.0;
        *rung.lock().unwrap_or_else(|error| error.into_inner()) = false;
    }

    /// Sleeps until a ring or `timeout`, consuming the ring. True when rung.
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        let (rung, wake) = &*self.0;
        let guard = rung.lock().unwrap_or_else(|error| error.into_inner());
        let (mut guard, _) = wake
            .wait_timeout_while(guard, timeout, |rung| !*rung)
            .unwrap_or_else(|error| error.into_inner());
        std::mem::take(&mut *guard)
    }
}

/// A channel sender that wakes the listener after each successful send.
pub(crate) struct WakingSender<T> {
    sender: mpsc::Sender<T>,
    wake: ListenerWake,
}

impl<T> Clone for WakingSender<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl<T> WakingSender<T> {
    pub(crate) fn new(sender: mpsc::Sender<T>, wake: ListenerWake) -> Self {
        Self { sender, wake }
    }

    pub(crate) fn send(&self, value: T) -> Result<(), SendError<T>> {
        self.sender.send(value)?;
        self.wake.ring();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Instant;

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn a_ring_before_the_wait_is_not_lost() {
        let wake = ListenerWake::default();
        wake.ring();
        let started = Instant::now();
        assert!(wake.wait(LONG));
        assert!(started.elapsed() < LONG);
    }

    #[test]
    fn rings_coalesce_into_one_wake() {
        let wake = ListenerWake::default();
        wake.ring();
        wake.ring();
        assert!(wake.wait(LONG));
        assert!(!wake.wait(Duration::ZERO));
    }

    #[test]
    fn clearing_drops_a_pending_ring() {
        let wake = ListenerWake::default();
        wake.ring();
        wake.clear();
        assert!(!wake.wait(Duration::ZERO));
    }

    #[test]
    fn a_send_wakes_a_parked_listener_before_its_timeout() {
        let wake = ListenerWake::default();
        let (sender, events) = mpsc::channel();
        let sender = WakingSender::new(sender, wake.clone());
        let parked = thread::spawn(move || {
            let woke = wake.wait(LONG);
            (woke, events.try_recv().ok())
        });
        sender.send(7).unwrap();
        let (woke, event) = parked.join().unwrap();
        assert!(woke);
        assert_eq!(event, Some(7));
    }

    #[test]
    fn a_failed_send_does_not_ring() {
        let wake = ListenerWake::default();
        let (sender, events) = mpsc::channel::<u8>();
        drop(events);
        let sender = WakingSender::new(sender, wake.clone());
        assert!(sender.send(1).is_err());
        assert!(!wake.wait(Duration::ZERO));
    }
}
