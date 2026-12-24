//! Labs › Free memory when idle: the worker's wait between commands and
//! unloading an idle model.

use super::*;

/// How often an idle engine looks again at Labs › Free memory when idle.
const IDLE_RECHECK: Duration = Duration::from_secs(30);
/// How often a pending park checks whether recording has ended.
const PARK_RECHECK: Duration = Duration::from_millis(100);

/// How long the idle worker waits before its next unload check. Once the
/// deadline has passed with the model still loaded (something records, or
/// Apple Speech, which never unloads), it rechecks at the idle pace instead
/// of every millisecond.
fn idle_wait(after: Duration, idle: Duration) -> Duration {
    match after.checked_sub(idle) {
        Some(left) if !left.is_zero() => left.clamp(Duration::from_millis(1), IDLE_RECHECK),
        _ => IDLE_RECHECK,
    }
}

impl Worker {
    /// The next command. With Labs › Free memory when idle on, it unloads
    /// the model once nothing has used it for the chosen time and nothing
    /// records (a dictation or a meeting); between commands no request runs.
    pub(super) fn wait(&mut self, commands: &Receiver<Command>) -> Option<Command> {
        loop {
            // A park requested while recording finishes as soon as recording
            // pauses, before any further idle or model work.
            if self.park_pending && !recording() {
                if self.slot.model().is_some() {
                    self.park();
                }
                self.park_pending = false;
            }
            // Nothing to refresh or unload: only a command can load a model,
            // so sleep until one arrives (or the engine shuts down).
            if self.slot.model().is_none() {
                return commands.recv().ok();
            }
            let Some(after) = crate::labs::unload_idle() else {
                // Settings may turn it on meanwhile.
                let wait = if self.park_pending {
                    PARK_RECHECK
                } else {
                    IDLE_RECHECK
                };
                match commands.recv_timeout(wait) {
                    Ok(command) => return Some(command),
                    Err(RecvTimeoutError::Timeout) => {
                        // An idle tick, so a toggle change while nothing
                        // records reaches the model before a capture opens.
                        if !recording() {
                            self.refresh_stream();
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return None,
                }
            };
            let wait = idle_wait(after, self.idle_since.elapsed());
            let wait = if self.park_pending {
                wait.min(PARK_RECHECK)
            } else {
                wait
            };
            match commands.recv_timeout(wait) {
                Ok(command) => return Some(command),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    if !recording() {
                        self.refresh_stream();
                        if self.idle_since.elapsed() >= after {
                            self.park();
                        }
                    }
                }
            }
        }
    }

    /// Unloads a loaded GGUF model, freeing its memory, and keeps its
    /// selection to reload. Apple Speech stays: it holds no model of Hex's.
    pub(super) fn park(&mut self) {
        let Some(parked) = self.slot.park() else {
            return;
        };
        let selection = if let Some(next) = self.parked_selection_override.take() {
            self.slot = ModelSlot::parked(next.clone());
            next
        } else {
            parked
        };
        tracing::info!(model = ?selection.model, "parked the speech model");
        // The device goes with the model: `hex status` must not keep naming it.
        self.publish_slot();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overdue_unload_never_spins_the_idle_worker() {
        let minute = Duration::from_secs(60);
        assert_eq!(
            idle_wait(minute, Duration::from_secs(50)),
            Duration::from_secs(10)
        );
        assert_eq!(idle_wait(minute * 10, Duration::ZERO), IDLE_RECHECK);
        assert_eq!(idle_wait(minute, minute), IDLE_RECHECK);
        assert_eq!(idle_wait(minute, Duration::from_secs(600)), IDLE_RECHECK);
    }
}
