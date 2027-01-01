//! Exercise the real shared handle while the I/O lane is deliberately wedged.
use super::*;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

fn draft(text: &str, audio: bool) -> HistoryDraft {
    HistoryDraft {
        kind: HistoryKind::Dictation,
        raw_text: text.into(),
        final_text: text.into(),
        ocr_prompt: None,
        application: None,
        processing: None,
        audio_ms: 100,
        inference_ms: 1,
        total_ms: 2,
        recording: audio.then(|| Recording::from_samples(vec![0.25; 1600])),
        model: None,
    }
}

fn store(name: &str) -> HistoryStore {
    let path = std::env::temp_dir()
        .join(format!("hex-history-worker-{}-{name}", std::process::id()))
        .join("history.json");
    let _ = fs::remove_dir_all(path.parent().unwrap());
    HistoryStore::open(path, HistoryRetention::Forever, now_ms())
}

// A dropped pause always releases its hook, including an assertion's unwind.
struct Pause {
    arrived: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

impl Pause {
    fn new() -> (Self, Arc<dyn Fn() + Send + Sync>) {
        let (entered, arrived) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let resume = Mutex::new(resume);
        let once = std::sync::atomic::AtomicBool::new(false);
        let hook = Arc::new(move || {
            if !once.swap(true, std::sync::atomic::Ordering::SeqCst) {
                entered.send(()).unwrap();
                resume
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }
        });
        (Self { arrived, release }, hook)
    }

    fn wait(&self) {
        self.arrived.recv_timeout(Duration::from_secs(5)).unwrap();
    }
}

impl Drop for Pause {
    fn drop(&mut self) {
        let _ = self.release.send(());
    }
}

#[test]
fn stalled_persist_does_not_block_records_or_reads_and_flushes_newer_revision() {
    let mut store = store("stalled-persist");
    let path = store.path.clone();
    let (pause, hook) = Pause::new();
    store.deferred.persist_hook = Some(hook);
    let history = History::new(store);
    history.record(draft("first", false)).unwrap();
    pause.wait();

    let flushing = history.clone();
    let flush = std::thread::spawn(move || flushing.flush());
    let other = history.clone();
    let (sent, result) = mpsc::channel();
    let task = std::thread::spawn(move || {
        let started = Instant::now();
        let id = other.record(draft("second", false)).unwrap().unwrap();
        let entries = other.search("");
        let recent = other.recent(2);
        sent.send((id, entries.len(), recent.len(), started.elapsed()))
            .unwrap();
    });
    // Release before assertions so the old locking bug fails rather than hanging Drop.
    let answer = result.recv_timeout(Duration::from_millis(50));
    drop(pause);
    task.join().unwrap();
    flush.join().unwrap();
    let (_, entries, recent, elapsed) = answer.expect("record/read waited for disk I/O");
    assert_eq!((entries, recent), (2, 2));
    assert!(elapsed < Duration::from_millis(50));
    history.flush();
    let entries = read_snapshot(&path).unwrap();
    assert_eq!(
        entries
            .iter()
            .map(|e| e.final_text.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert!(!history.store.lock().unwrap().unsaved);
}

#[test]
fn queued_audio_is_written_owner_only_and_json_is_durable_on_flush() {
    let mut store = store("queued-audio");
    let path = store.path.clone();
    let (pause, hook) = Pause::new();
    store.deferred.recording_hook = Some(hook);
    let history = History::new(store);
    let started = Instant::now();
    let id = history.record(draft("audio", true)).unwrap().unwrap();
    assert!(started.elapsed() < Duration::from_millis(50));
    pause.wait();
    let wav = recordings::path(&recordings::directory(&path), id);
    assert!(!wav.exists());
    assert!(history.saved_recording(id).is_none());
    assert!(history.recording_path(id).is_none());
    drop(pause);
    history.flush();

    let reader = hound::WavReader::open(&wav).unwrap();
    assert_eq!(reader.spec().sample_rate, 16000);
    assert_eq!(reader.spec().channels, 1);
    assert_eq!(reader.spec().bits_per_sample, 16);
    assert_eq!(reader.duration(), 1600);
    assert!(
        reader
            .into_samples::<i16>()
            .all(|sample| sample.unwrap() == 8192)
    );
    let entries = read_snapshot(&path).unwrap();
    assert_eq!(entries[0].recording_bytes, 3244);
    assert_eq!(
        entries[0].recording_bytes,
        fs::metadata(&wav).unwrap().len()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for file in [&path, &wav] {
            assert_eq!(
                fs::metadata(file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}

#[test]
fn delete_and_clear_cancel_queued_and_inflight_audio() {
    for clear in [false, true] {
        let mut store = store(if clear { "clear-audio" } else { "delete-audio" });
        let path = store.path.clone();
        let (pause, hook) = Pause::new();
        store.deferred.recording_hook = Some(hook);
        let history = History::new(store);
        let first = history.record(draft("in flight", true)).unwrap().unwrap();
        pause.wait();
        let second = history.record(draft("queued", true)).unwrap().unwrap();
        if clear {
            history.clear().unwrap();
        } else {
            assert!(history.delete(first).unwrap());
            assert!(history.delete(second).unwrap());
        }
        drop(pause);
        history.flush();
        assert!(read_snapshot(&path).unwrap().is_empty());
        for id in [first, second] {
            assert!(!recordings::path(&recordings::directory(&path), id).exists());
        }
    }
}

#[test]
fn audio_write_failure_preserves_text_and_zeroes_saved_bytes() {
    let store = store("failed-audio");
    let path = store.path.clone();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&store.recordings, b"not a directory").unwrap();
    let history = History::new(store);
    let id = history.record(draft("kept text", true)).unwrap().unwrap();
    history.flush();
    let entries = read_snapshot(&path).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, id);
    assert_eq!(entries[0].final_text, "kept text");
    assert_eq!(entries[0].recording_bytes, 0);
}

#[test]
fn pending_audio_is_bounded_without_dropping_text() {
    let mut store = store("bounded-audio");
    let path = store.path.clone();
    store.deferred.audio_cap = Some(6400); // One queued recording, plus one in flight.
    let (pause, hook) = Pause::new();
    store.deferred.recording_hook = Some(hook);
    let history = History::new(store);
    let first = history.record(draft("in flight", true)).unwrap().unwrap();
    pause.wait();
    let old = history.record(draft("old queued", true)).unwrap().unwrap();
    let new = history.record(draft("new queued", true)).unwrap().unwrap();
    drop(pause);
    history.flush();
    let entries = read_snapshot(&path).unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[1].id, old);
    assert_eq!(entries[1].recording_bytes, 0);
    assert!(!recordings::path(&recordings::directory(&path), old).exists());
    for id in [first, new] {
        assert!(history.saved_recording(id).is_some());
    }
}

#[test]
fn deferred_usage_seeds_once_and_clear_cancels_the_backlog() {
    let mut store = store("usage-backlog");
    let path = store.path.clone();
    let timestamp = now_ms();
    store.record(draft("seed words", false), timestamp).unwrap();
    // Exercise queueing directly, independent of the process-wide Labs toggle.
    store.defer_saves = true;
    store.queue_usage(timestamp, 3, 100);
    store.queue_usage(timestamp, 4, 200);
    assert!(!store.usage.exists());
    let history = History::new(store);
    history.flush();
    let usage = history.usage();
    assert_eq!(usage.dictations(), 3);
    assert_eq!(usage.words(), 9);

    {
        let mut store = history.store.lock().unwrap();
        store.queue_usage(timestamp, 5, 300);
    }
    history.clear().unwrap();
    history.flush();
    assert!(!usage::path(&path).exists());
}

#[test]
fn last_handle_drop_drains_queued_audio() {
    let store = store("drop-audio");
    let path = store.path.clone();
    let history = History::new(store);
    let id = history.record(draft("last", true)).unwrap().unwrap();
    drop(history);
    assert_eq!(read_snapshot(&path).unwrap().len(), 1);
    assert!(recordings::path(&recordings::directory(&path), id).exists());
}

#[test]
fn deferred_record_does_not_resurrect_an_external_deletion() {
    let mut original = store("external-delete");
    let path = original.path.clone();
    let old = original
        .record(draft("old", false), now_ms())
        .unwrap()
        .unwrap();
    let history = History::new(original);
    let mut other = HistoryStore::open(path.clone(), HistoryRetention::Forever, now_ms());
    other.delete(old).unwrap();
    let new = history.record(draft("new", false)).unwrap().unwrap();
    history.flush();
    let entries = read_snapshot(&path).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, new);
    assert_eq!(history.search("").len(), 1);
}

#[test]
fn shared_reads_pick_up_external_edits_when_idle() {
    let mut original = store("external-read");
    let path = original.path.clone();
    let old = original
        .record(draft("old", false), now_ms())
        .unwrap()
        .unwrap();
    let history = History::new(original);
    let mut other = HistoryStore::open(path, HistoryRetention::Forever, now_ms());
    other.delete(old).unwrap();
    assert!(history.recent(1).is_empty());
}

#[test]
fn pruning_cancels_queued_and_inflight_audio() {
    let mut original = store("prune-audio");
    let path = original.path.clone();
    let (pause, hook) = Pause::new();
    original.deferred.recording_hook = Some(hook);
    let history = History::new(original);
    let first = history.record(draft("in flight", true)).unwrap().unwrap();
    pause.wait();
    let second = history.record(draft("queued", true)).unwrap().unwrap();
    {
        let mut store = history.store.lock().unwrap();
        store
            .set_retention(HistoryRetention::Day, now_ms() + 86_400_001)
            .unwrap();
    }
    drop(pause);
    history.flush();
    assert!(read_snapshot(&path).unwrap().is_empty());
    for id in [first, second] {
        assert!(!recordings::path(&recordings::directory(&path), id).exists());
    }
}

#[test]
fn open_shares_entries_with_disk_snapshot_until_mutated() {
    let mut initial = store("cow-open");
    let path = initial.path.clone();
    let now = now_ms();
    initial.record(draft("first", false), now).unwrap();
    initial.record(draft("second", false), now + 1).unwrap();
    drop(initial);

    let mut reopened = HistoryStore::open(path, HistoryRetention::Forever, now + 2);
    assert!(
        Arc::ptr_eq(&reopened.entries, &reopened.disk_entries),
        "loading should share one Arc between entries and disk_entries"
    );
    assert!(!reopened.prune(now + 3));
    assert!(
        Arc::ptr_eq(&reopened.entries, &reopened.disk_entries),
        "no-op prune must not clone entries"
    );
    assert_eq!(reopened.delete_many(&[999]).unwrap(), 0);
    assert!(
        Arc::ptr_eq(&reopened.entries, &reopened.disk_entries),
        "no-op delete_many must not clone entries"
    );

    reopened.defer_saves = true;
    reopened.record(draft("third", false), now + 4).unwrap();
    assert!(!Arc::ptr_eq(&reopened.entries, &reopened.disk_entries));
    assert_eq!(reopened.disk_entries.len(), 2);
    assert_eq!(reopened.entries.len(), 3);
}

#[test]
fn recording_after_a_save_copies_no_earlier_entry_and_an_edit_copies_only_its_own() {
    let mut store = store("cow-entries");
    let now = now_ms();
    let first = store.record(draft("first", false), now).unwrap().unwrap();
    store.record(draft("second", false), now + 1).unwrap();
    assert!(Arc::ptr_eq(&store.entries, &store.disk_entries));

    store.defer_saves = true;
    store.record(draft("third", false), now + 2).unwrap();
    let shared = |store: &HistoryStore| -> Vec<bool> {
        store
            .entries
            .iter()
            .zip(store.disk_entries.iter())
            .map(|(live, disk)| Arc::ptr_eq(live, disk))
            .collect()
    };
    assert_eq!(shared(&store), [true, true]);

    store.entry_mut(0).final_text = "edited".into();
    assert_eq!(shared(&store), [false, true]);
    assert_eq!(store.entry(first).unwrap().final_text, "edited");
    assert_eq!(
        store.disk_entries[0].final_text, "first",
        "an edit must not reach the disk snapshot"
    );
}

#[test]
fn open_async_loads_off_thread_and_blocks_early_callers_without_losing_entries() {
    let base_now = now_ms();
    let day_ms = 86_400_000_u64;
    let mut seed = store("async-open");
    let path = seed.path.clone();
    seed.record(draft("expired", false), base_now.saturating_sub(2 * day_ms))
        .unwrap();
    let kept_id = seed
        .record(draft("existing", false), base_now.saturating_sub(1_000))
        .unwrap()
        .unwrap();
    drop(seed);

    let (pause, hook) = Pause::new();
    let history = History::open_async(
        path.clone(),
        HistoryRetention::Day,
        PRUNE_INTERVAL,
        move || {
            hook();
            base_now
        },
    );
    pause.wait();

    // Concurrent Paste Last / read and record join the in-flight load cleanly.
    let reader_history = history.clone();
    let reader = std::thread::spawn(move || reader_history.recent(5));
    let writer_history = history.clone();
    let writer = std::thread::spawn(move || writer_history.record(draft("fresh", false)).unwrap());

    drop(pause);

    let new_id = writer.join().unwrap().unwrap();
    let seen = reader.join().unwrap();
    assert!(
        new_id > kept_id,
        "new entry must not collide with loaded ids"
    );
    assert!(seen.iter().any(|entry| entry.final_text == "existing"));
    assert!(seen.iter().all(|entry| entry.final_text != "expired"));

    history.flush();
    let saved = read_snapshot(&path).unwrap();
    let texts: Vec<_> = saved
        .iter()
        .map(|entry| entry.final_text.as_str())
        .collect();
    assert_eq!(texts, ["existing", "fresh"]);
}
