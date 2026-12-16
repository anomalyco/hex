//! Stopping the engine: abort the active run, then wait a bounded time for the
//! thread that owns the model.

use std::thread;
use std::time::{Duration, Instant};

use super::{Command, TranscriptionEngine};

impl TranscriptionEngine {
    /// Stops accepting work and aborts the active run without waiting for the
    /// owned worker. Dropping the engine applies the same bounded shutdown.
    pub fn stop(&self) {
        self.running.stop();
        let _ = self.commands.send(Command::Shutdown);
    }
}

impl Drop for TranscriptionEngine {
    fn drop(&mut self) {
        self.stop();
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = Instant::now() + self.deadlines.shutdown;
        while !thread.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        } else {
            tracing::error!("transcription engine did not stop in time; leaving it running");
        }
    }
}
