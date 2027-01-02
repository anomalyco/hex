//! The `hex` commands a running Linux listener takes, and the queue they
//! reach it through.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use super::ShortcutCommand;

/// What the listener's command queue carries: a `hex` command, or a
/// printing stop with the reply only its own connection waits on.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ListenerCommand {
    Shortcut(ShortcutCommand),
    StopAndPrint(crate::control::PrintReply),
    /// Labs › Stop phrase: the listener heard its words twice and asks the
    /// state machine to finish the capture if it is still hands-free. Its
    /// words come back with the finish, so its job strips the right ones.
    FinishPhrase(String),
    FinishAtLimit,
}

impl From<ShortcutCommand> for ListenerCommand {
    fn from(command: ShortcutCommand) -> Self {
        Self::Shortcut(command)
    }
}

/// `hex` commands for whichever monitor runs now. The listener keeps one
/// queue while it registers its shortcuts again after a settings change.
#[derive(Clone)]
pub(crate) struct CommandQueue {
    pub(super) commands: Arc<Mutex<Receiver<ListenerCommand>>>,
    /// The listener's own requests into the same state machine (Labs › Stop
    /// phrase finishing a hands-free capture); nothing outside sends these.
    pub(super) self_sender: mpsc::Sender<ListenerCommand>,
    pub(super) self_commands: Arc<Mutex<Receiver<ListenerCommand>>>,
    /// Whether `hex` commands reach this listener: they go to the service,
    /// never to a foreground `hex dictate` process.
    connected: bool,
}

impl From<Receiver<ListenerCommand>> for CommandQueue {
    fn from(receiver: Receiver<ListenerCommand>) -> Self {
        let (self_sender, self_commands) = mpsc::channel();
        Self {
            commands: Arc::new(Mutex::new(receiver)),
            self_sender,
            self_commands: Arc::new(Mutex::new(self_commands)),
            connected: true,
        }
    }
}

impl CommandQueue {
    /// A queue nothing sends to: the foreground `hex dictate` listener.
    pub(crate) fn disconnected() -> Self {
        let (self_sender, self_commands) = mpsc::channel();
        Self {
            commands: Arc::new(Mutex::new(mpsc::channel().1)),
            self_sender,
            self_commands: Arc::new(Mutex::new(self_commands)),
            connected: false,
        }
    }

    /// Whether this listener's `hex` commands arrive through this queue.
    pub(crate) fn connected(&self) -> bool {
        self.connected
    }

    /// Labs › Stop phrase: this capture heard `phrase` and ends as its
    /// shortcut's finishing press would, if it still records hands-free.
    pub(crate) fn finish_hands_free(&self, phrase: String) {
        let _ = self.self_sender.send(ListenerCommand::FinishPhrase(phrase));
    }

    pub(crate) fn finish_at_limit(&self) {
        let _ = self.self_sender.send(ListenerCommand::FinishAtLimit);
    }
}
