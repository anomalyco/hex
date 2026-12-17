//! One serialized I/O lane, separate from the short-lived history lock.
//! Acquire the I/O lane before the store, never while holding the store;
//! serialization and filesystem calls run after releasing the store lock.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;

/// Blocks early callers until an async initial disk load finishes; once set,
/// every subsequent call takes a single acquire load with no lock.
struct ReadyGate {
    loaded: AtomicBool,
    state: Mutex<bool>,
    changed: Condvar,
}

impl ReadyGate {
    #[cfg_attr(not(test), allow(dead_code))]
    fn ready() -> Arc<Self> {
        Arc::new(Self {
            loaded: AtomicBool::new(true),
            state: Mutex::new(true),
            changed: Condvar::new(),
        })
    }

    fn pending() -> Arc<Self> {
        Arc::new(Self {
            loaded: AtomicBool::new(false),
            state: Mutex::new(false),
            changed: Condvar::new(),
        })
    }

    fn mark_ready(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *state = true;
        self.loaded.store(true, Ordering::Release);
        self.changed.notify_all();
    }

    fn wait(&self) {
        if self.loaded.load(Ordering::Acquire) {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !*state {
            state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Ensures waiters unblock even if the initial load ever panics.
struct ReadyOnDrop(Arc<ReadyGate>);

impl Drop for ReadyOnDrop {
    fn drop(&mut self) {
        self.0.mark_ready();
    }
}

/// Thread-safe shared handle over one history store. Its worker prunes
/// expired entries and saves records in the background, coalescing a burst
/// into one write. Runtime mutations take effect in memory immediately and
/// retry failed writes in the background; `flush` drains accepted work. Raw
/// `HistoryStore` users without a worker keep synchronous saves and errors.
#[derive(Clone)]
pub struct History {
    pub(super) store: Arc<Mutex<HistoryStore>>,
    ready: Arc<ReadyGate>,
    io: Arc<Mutex<()>>,
    /// Asks the worker to save a deferred record. Only handles own senders:
    /// dropping the last clone saves what is left and stops the worker.
    saves: mpsc::SyncSender<()>,
}

fn run_worker_loop(
    worker_store: Arc<Mutex<HistoryStore>>,
    worker_io: Arc<Mutex<()>>,
    requests: mpsc::Receiver<()>,
    interval: Duration,
    clock: impl Fn() -> u64,
    initial_save: bool,
) {
    use std::time::Instant;
    let mut backoff: Option<(Duration, Instant)> = None;
    if initial_save {
        step_save_backoff(&worker_store, &worker_io, interval, &mut backoff);
    }
    let mut next_prune = Instant::now() + interval;
    loop {
        let now = Instant::now();
        let mut wait = next_prune.saturating_duration_since(now);
        if let Some((_, retry_at)) = backoff {
            wait = wait.min(retry_at.saturating_duration_since(now));
        }
        match requests.recv_timeout(wait) {
            Ok(()) => {
                while requests.try_recv().is_ok() {}
                if backoff.is_none_or(|(_, retry_at)| Instant::now() >= retry_at) {
                    step_save_backoff(&worker_store, &worker_io, interval, &mut backoff);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                if backoff.is_some_and(|(_, retry_at)| now >= retry_at) {
                    step_save_backoff(&worker_store, &worker_io, interval, &mut backoff);
                }
                if now >= next_prune {
                    next_prune = now + interval;
                    let _io = worker_io.lock().unwrap_or_else(|e| e.into_inner());
                    persistence::refresh(&worker_store);
                    {
                        let mut store = worker_store.lock().unwrap_or_else(|e| e.into_inner());
                        store.prune(clock());
                    }
                    if backoff.is_none() && !save_locked(&worker_store) {
                        backoff = Some((interval, Instant::now() + interval));
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                save_unsaved(&worker_store, &worker_io);
                return;
            }
        }
    }
}

impl History {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(store: HistoryStore) -> Self {
        Self::with_clock(store, PRUNE_INTERVAL, now_ms)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn with_clock(
        store: HistoryStore,
        interval: Duration,
        clock: impl Fn() -> u64 + Send + 'static,
    ) -> Self {
        let store = Arc::new(Mutex::new(store));
        let ready = ReadyGate::ready();
        let (saves, requests) = mpsc::sync_channel(1);
        let io = Arc::new(Mutex::new(()));
        let worker_io = Arc::clone(&io);
        let worker_store = Arc::clone(&store);
        let spawned = thread::Builder::new()
            .name("history-retention".into())
            .spawn(move || {
                run_worker_loop(worker_store, worker_io, requests, interval, clock, false);
            });
        match spawned {
            Ok(_) => {
                store
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .defer_saves = true;
            }
            Err(error) => tracing::warn!(%error, "could not start history retention worker"),
        }
        Self {
            store,
            ready,
            saves,
            io,
        }
    }

    /// Loads `path` on the retention worker thread so desktop startup never
    /// blocks the main thread on `history.json`. Any access before load
    /// completes joins on `ready` with zero race or lost dictations.
    pub(super) fn open_async(
        path: PathBuf,
        retention: HistoryRetention,
        interval: Duration,
        clock: impl Fn() -> u64 + Send + 'static,
    ) -> Self {
        let store = Arc::new(Mutex::new(HistoryStore::empty(path.clone(), retention)));
        let ready = ReadyGate::pending();
        let (saves, requests) = mpsc::sync_channel(1);
        let io = Arc::new(Mutex::new(()));
        let worker_io = Arc::clone(&io);
        let worker_store = Arc::clone(&store);
        let worker_ready = Arc::clone(&ready);
        let worker_path = path.clone();
        let spawned = thread::Builder::new()
            .name("history-retention".into())
            .spawn(move || {
                let initial_save = {
                    let _signal = ReadyOnDrop(worker_ready);
                    let loaded = HistoryStore::open_deferred(worker_path, retention, clock());
                    let dirty = loaded.unsaved || loaded.prune_pending;
                    *worker_store.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
                    dirty
                };
                run_worker_loop(
                    worker_store,
                    worker_io,
                    requests,
                    interval,
                    clock,
                    initial_save,
                );
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start history retention worker");
            *store.lock().unwrap_or_else(|e| e.into_inner()) =
                HistoryStore::open(path, retention, now_ms());
            ready.mark_ready();
        }
        Self {
            store,
            ready,
            saves,
            io,
        }
    }

    /// Open the default store in Application Support, loading off-thread on
    /// the retention worker.
    pub fn open_default(retention: HistoryRetention) -> color_eyre::Result<Self> {
        let path = crate::app_paths::support_dir()?.join("history.json");
        Ok(Self::open_async(path, retention, PRUNE_INTERVAL, now_ms))
    }

    /// Records `draft` in memory at once; the worker saves it right after.
    pub fn record(&self, draft: HistoryDraft) -> io::Result<Option<u64>> {
        self.synced().record(draft, now_ms())
    }

    /// Records an accepted job that failed to transcribe, keeping its audio
    /// for a manual retry. History failures are logged by the callers.
    pub fn record_failure(
        &self,
        draft: HistoryDraft,
        error: String,
        retry: HistoryRetry,
    ) -> io::Result<Option<u64>> {
        self.synced().record_failure(draft, error, retry, now_ms())
    }

    /// Records a user cancellation, with words only when they were already
    /// available. Never pasted or resubmitted.
    pub fn record_cancelled(
        &self,
        kind: HistoryKind,
        audio_ms: u64,
        recording: Recording,
        retry: HistoryRetry,
        text: Option<String>,
    ) -> io::Result<Option<u64>> {
        self.synced()
            .record_cancelled(kind, audio_ms, recording, retry, text, now_ms())
    }

    /// A successful manual retry fills its empty placeholder in place.
    pub fn fill_recovery(
        &self,
        id: u64,
        transcript: Transcript,
        keep_audio: bool,
    ) -> io::Result<bool> {
        self.synced()
            .fill_recovery(id, transcript, keep_audio, now_ms())
    }

    /// Labs › YOLO mode: entry `id` was a send whose Return never went.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn mark_unsent(&self, id: u64) {
        if let Err(error) = self.synced().mark_unsent(id) {
            tracing::warn!(%error, "could not record an unsent YOLO dictation");
        }
    }

    /// Drains queued audio, usage, and history snapshots before the process
    /// ends, subject to the desktop host's existing exit deadline.
    #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
    pub fn flush(&self) {
        self.ready.wait();
        save_unsaved(&self.store, &self.io);
    }

    pub fn delete(&self, id: u64) -> io::Result<bool> {
        self.synced().delete(id)
    }

    /// Delete every entry in `ids` with one save ([`HistoryStore::delete_many`]).
    pub fn delete_many(&self, ids: &[u64]) -> io::Result<usize> {
        self.synced().delete_many(ids)
    }

    pub fn clear(&self) -> io::Result<()> {
        self.synced().clear()
    }

    pub fn replace_text(&self, id: u64, transcript: Transcript) -> io::Result<bool> {
        self.synced().replace_text(id, transcript, now_ms())
    }

    pub fn restore_version(&self, id: u64, index: usize) -> io::Result<bool> {
        self.synced().restore_version(id, index)
    }

    pub fn recording_path(&self, id: u64) -> Option<PathBuf> {
        self.synced_read().recording_path(id)
    }

    /// Labs › Dictation stats' daily rollup, read from disk (the caller
    /// gates it on the lab).
    pub fn usage(&self) -> usage::Usage {
        let path = {
            let store = self.synced_read();
            if store.deferred.usage_clear_pending() {
                return usage::Usage::default();
            }
            store.usage_path().to_path_buf()
        };
        usage::Usage::load(&path, stats::local_day(now_ms()))
    }

    /// Whether a Labs › Dictation stats rollup file exists, even with no
    /// retained entries.
    pub fn has_usage(&self) -> bool {
        let path = {
            let store = self.synced_read();
            if store.deferred.usage_clear_pending() {
                return false;
            }
            store.usage_path().to_path_buf()
        };
        path.exists()
    }

    /// Entry `id`'s kept recording once its queued write has finished.
    pub fn saved_recording(&self, id: u64) -> Option<PathBuf> {
        let path = self.synced_read().recording_path(id)?;
        path.is_file().then_some(path)
    }

    /// The newest entry's kept recording within `now_ms`'s retention,
    /// once its queued write has finished.
    pub fn newest_recording(&self, now_ms: u64) -> Option<PathBuf> {
        let paths: Vec<_> = {
            let store = self.synced_read();
            let cutoff = store.retention.cutoff(now_ms);
            store
                .entries()
                .filter(|entry| !entry.is_recovery())
                .filter(|entry| cutoff.is_none_or(|cutoff| entry.timestamp_ms >= cutoff))
                .filter(|entry| {
                    entry.has_recording() && !store.deferred.recording_pending(entry.id)
                })
                .map(|entry| recordings::path(&store.recordings, entry.id))
                .collect()
        };
        paths.into_iter().find(|path| path.is_file())
    }

    pub fn set_retention(&self, retention: HistoryRetention) -> io::Result<()> {
        self.synced().set_retention(retention, now_ms())
    }

    /// Bounded snapshot of matching entries, newest first.
    #[allow(dead_code)]
    pub fn search(&self, query: &str) -> Vec<HistoryEntry> {
        self.search_at(query).1
    }

    /// The store's revision ([`HistoryStore::revision`]), after picking up
    /// another process's write.
    pub fn revision(&self) -> u64 {
        self.synced_read().revision(now_ms())
    }

    /// [`History::search`] with the revision it was read at.
    pub fn search_at(&self, query: &str) -> (u64, Vec<HistoryEntry>) {
        let now = now_ms();
        let mut store = self.synced_read();
        let revision = store.revision(now);
        let entries = store.search(query, now).into_iter().cloned().collect();
        (revision, entries)
    }

    /// The newest `count` reusable entries, newest first
    /// ([`HistoryStore::recent`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn recent(&self, count: usize) -> Vec<HistoryEntry> {
        self.synced_read()
            .recent(count, now_ms())
            .into_iter()
            .cloned()
            .collect()
    }

    /// The text entry `id` inserted, if it is still reusable under retention.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn final_text(&self, id: u64) -> Option<String> {
        let now = now_ms();
        let store = self.synced_read();
        store
            .entries()
            .find(|entry| entry.id == id && store.paste_reuse(entry, now) == PasteReuse::Paste)
            .map(|entry| entry.final_text.clone())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn lock_store(&self) -> std::sync::MutexGuard<'_, HistoryStore> {
        self.ready.wait();
        self.store.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(super) fn synced(&self) -> StoreGuard<'_> {
        self.ready.wait();
        let mut store = self.store.lock().unwrap_or_else(|error| error.into_inner());
        store.sync();
        StoreGuard {
            store,
            saves: &self.saves,
        }
    }

    fn synced_read(&self) -> StoreGuard<'_> {
        self.ready.wait();
        // A slow writer never stalls readers. When idle, preserve immediate
        // cross-process refresh without holding the in-memory mutex during I/O.
        if let Ok(_io) = self.io.try_lock() {
            persistence::refresh(&self.store);
        }
        self.synced()
    }
}

impl Drop for History {
    /// The last handle saves what the worker hasn't yet, on every OS: a
    /// process that ends right after a record never loses it. Earlier clones
    /// leave it to the worker.
    fn drop(&mut self) {
        // This handle and the worker's.
        if Arc::strong_count(&self.store) <= 2 {
            self.ready.wait();
            save_unsaved(&self.store, &self.io);
        }
    }
}

/// Saves `store`'s deferred record, logging a failure: the entry stays in
/// memory and the next save writes it. Returns whether the store is clean.
fn save_unsaved(store: &Mutex<HistoryStore>, io: &Mutex<()>) -> bool {
    let _io = io.lock().unwrap_or_else(|e| e.into_inner());
    save_locked(store)
}

fn save_locked(store: &Mutex<HistoryStore>) -> bool {
    let started = std::time::Instant::now();
    match persistence::save(store) {
        Ok(()) => {
            tracing::trace!(
                history_save_ms = started.elapsed().as_millis(),
                "saved history"
            );
            true
        }
        Err(error) => {
            tracing::warn!(%error, "could not save history; will retry");
            false
        }
    }
}

fn step_save_backoff(
    store: &Mutex<HistoryStore>,
    io: &Mutex<()>,
    interval: Duration,
    backoff: &mut Option<(Duration, std::time::Instant)>,
) {
    if save_unsaved(store, io) {
        *backoff = None;
        return;
    }
    let initial = Duration::from_millis(500)
        .min(interval)
        .max(Duration::from_millis(5));
    let cap = Duration::from_secs(60).min(interval.max(initial));
    let delay = backoff.map_or(initial, |(prev, _)| prev.saturating_mul(2).min(cap));
    *backoff = Some((delay, std::time::Instant::now() + delay));
}

/// Every mutation path (including cancelled-word recovery) wakes the saver.
/// The bounded wake channel coalesces requests while the disk is stalled.
pub(super) struct StoreGuard<'a> {
    store: std::sync::MutexGuard<'a, HistoryStore>,
    saves: &'a mpsc::SyncSender<()>,
}

impl std::ops::Deref for StoreGuard<'_> {
    type Target = HistoryStore;
    fn deref(&self) -> &Self::Target {
        &self.store
    }
}

impl std::ops::DerefMut for StoreGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.store
    }
}

impl Drop for StoreGuard<'_> {
    fn drop(&mut self) {
        if self.store.unsaved || self.store.prune_pending {
            let _ = self.saves.try_send(());
        }
    }
}
