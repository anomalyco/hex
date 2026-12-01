use super::*;

/// Why a yielding stream ended without its text: dictation needed the engine.
pub(crate) const PREEMPTED: &str = "the stream gave way to dictation";

/// State shared between a yielding stream's owner and the engine worker.
pub(super) struct YieldingState {
    pub(super) open: AtomicBool,
    /// Samples the model has consumed.
    pub(super) consumed: AtomicUsize,
    pub(super) partials: Partials,
}

/// The engine worker's unique handle to a yielding stream. Dropping it always
/// marks the stream closed, so a feed error, cancel, preemption, refused
/// begin, or shutdown can never leave the owner waiting on a dead stream.
pub(crate) struct Yielding(pub(super) Arc<YieldingState>);

impl Yielding {
    pub(super) fn pair() -> (Self, Arc<YieldingState>) {
        let state = Arc::new(YieldingState {
            open: AtomicBool::new(true),
            consumed: AtomicUsize::default(),
            partials: Partials::default(),
        });
        (Self(state.clone()), state)
    }

    pub(super) fn record_consumed(&self, samples: usize, partial: Partial) {
        self.0.consumed.fetch_add(samples, Ordering::AcqRel);
        self.0.partials.publish(partial);
    }

    pub(super) fn close(self) {
        drop(self);
    }
}

impl Drop for Yielding {
    fn drop(&mut self) {
        self.0.open.store(false, Ordering::Release);
    }
}

/// A live stream that gives way to dictation (`/streams`). Unlike a
/// [`LiveStream`] it is not a dictation request: background work sent before
/// it still runs, and any dictation request closes it. Feed it 16 kHz audio,
/// then [`Self::finish`] it or drop it to cancel.
pub(crate) struct YieldingStream {
    pub(super) id: u64,
    pub(super) cancel: CancelToken,
    pub(super) state: Arc<YieldingState>,
    pub(super) sent: usize,
    pub(super) finished: bool,
    pub(super) commands: Sender<Command>,
}

impl YieldingStream {
    /// Whether the stream is still open on the engine. Once dictation closes
    /// it, its audio must be transcribed some other way.
    pub(crate) fn open(&self) -> bool {
        self.state.open.load(Ordering::Acquire)
    }

    pub(crate) fn feed(&mut self, samples: &[f32]) {
        if samples.is_empty() || !self.open() {
            return;
        }
        self.sent += samples.len();
        let _ = self.commands.send(Command::Feed {
            stream: self.id,
            samples: samples.to_vec(),
        });
    }

    /// Samples sent that the model has not consumed yet. Keeping this small
    /// keeps a dictation request from queueing behind a pile of feeds.
    pub(crate) fn in_flight(&self) -> usize {
        self.sent
            .saturating_sub(self.state.consumed.load(Ordering::Acquire))
    }

    /// The model's latest text for the audio fed so far.
    pub(crate) fn partial(&self) -> Option<Partial> {
        self.state.partials.latest()
    }

    /// Finalizes the stream within `deadline`. It fails with [`PREEMPTED`]
    /// when dictation closed it first, and is aborted when the engine does
    /// not reach it in time; either way nothing was lost but this text.
    pub(crate) fn finish(mut self, deadline: Duration) -> Result<String, String> {
        self.finished = true;
        if !self.open() {
            return Err(PREEMPTED.into());
        }
        let (reply, receiver) = mpsc::sync_channel(1);
        if self
            .commands
            .send(Command::FinishYielding {
                stream: self.id,
                reply,
            })
            .is_err()
        {
            return Err("transcription engine stopped".into());
        }
        match receiver.recv_timeout(deadline) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                self.cancel.cancel();
                Err("the stream missed its finish deadline".into())
            }
            Err(RecvTimeoutError::Disconnected) => Err("transcription engine stopped".into()),
        }
    }
}

impl Drop for YieldingStream {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.commands.send(Command::Cancel { stream: self.id });
        }
    }
}
