//! The text so far for a `/dictations` client that started with
//! `"partials": true`. The audio owner holds it for that one capture and
//! hands each change straight to the client's bounded channel, so a slow
//! reader never holds up the capture or grows a queue: a change it has no
//! room for is skipped, and the next one carries the newer text.

use std::sync::mpsc::{SyncSender, TrySendError};

use crate::dictation::live_text::{ClientDemand, client_demand};
use crate::transcription::engine::Partial;

pub(super) struct ClientPartials {
    sender: SyncSender<Partial>,
    /// Asks the capture's live stream to publish its text. Taken before the
    /// stream begins, which decides whether it publishes.
    _demand: ClientDemand,
}

impl ClientPartials {
    pub(super) fn new(sender: SyncSender<Partial>) -> Self {
        Self {
            sender,
            _demand: client_demand(),
        }
    }

    /// Offers the client the newest text. False once the client is gone, so
    /// the owner stops asking for its text.
    pub(super) fn offer(&self, partial: &Partial) -> bool {
        !matches!(
            self.sender.try_send(partial.clone()),
            Err(TrySendError::Disconnected(_))
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn said(stable: &str) -> Partial {
        Partial {
            stable: stable.to_owned(),
            ..Partial::default()
        }
    }

    #[test]
    fn a_full_reader_skips_a_change_and_a_gone_one_ends_the_offer() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let partials = ClientPartials::new(sender);
        assert!(partials.offer(&said("one")));
        assert!(partials.offer(&said("one two")), "a full queue skips");
        assert_eq!(receiver.try_recv().unwrap().stable, "one");
        assert!(receiver.try_recv().is_err());
        drop(receiver);
        assert!(!partials.offer(&said("one two three")));
    }
}
