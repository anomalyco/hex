//! One bounded writer for capture registration, opt-in private screenshot
//! originals/previews, and later editor words. No PNG encoding, store opening,
//! or fsync runs on the card's critical path.

use std::io;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};

use crate::history::captures::{
    self, ArchiveDraft, ArchiveEntry, CaptureDraft, CaptureKind, CaptureWord,
};

pub(super) struct Remembered<'a> {
    pub(super) kind: CaptureKind,
    pub(super) file: &'a std::path::Path,
    pub(super) size: [u32; 2],
    pub(super) duration_ms: u64,
    pub(super) timed: Vec<CaptureWord>,
}

enum Job {
    Remember(CaptureDraft, (u32, u32, Vec<u8>)),
    Archive(ArchiveDraft),
    Words(PathBuf, String),
}

impl Job {
    fn remember(capture: Remembered, (width, height, rgba): (u32, u32, &[u8])) -> Self {
        Self::Remember(
            CaptureDraft {
                kind: capture.kind,
                file: capture.file.to_owned(),
                size: capture.size,
                duration_ms: capture.duration_ms,
                words: String::new(),
                timed: capture.timed,
                thumbnail_png: Vec::new(),
            },
            (width, height, rgba.to_vec()),
        )
    }

    fn archive(draft: ArchiveDraft) -> Self {
        Self::Archive(draft)
    }

    fn run(
        self,
        record: impl FnOnce(CaptureDraft),
        archive: impl FnOnce(ArchiveDraft) -> io::Result<Option<ArchiveEntry>>,
        words: impl FnOnce(PathBuf, String),
    ) {
        match self {
            Self::Remember(mut draft, (width, height, rgba)) => {
                let (w, h, small) = super::shrink(width, height, &rgba, captures::THUMB_PX);
                match super::save::encode(w, h, &small, 1.0) {
                    Ok(png) => draft.thumbnail_png = png,
                    Err(error) => {
                        tracing::warn!(%error, "could not make the capture's thumbnail");
                        return;
                    }
                }
                draft.words = draft
                    .timed
                    .iter()
                    .map(|word| word.text.trim())
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                record(draft);
            }
            Self::Archive(draft) => {
                if let Err(error) = archive(draft) {
                    tracing::warn!(%error, "could not archive the screenshot for history");
                }
            }
            Self::Words(file, text) => words(file, text),
        }
    }
}

struct Work {
    job: Job,
    shown: Receiver<()>,
}

struct Writer(SyncSender<Work>);

impl Writer {
    fn start(mut run: impl FnMut(Job) + Send + 'static) -> std::io::Result<Self> {
        let (send, receive) = sync_channel::<Work>(32);
        std::thread::Builder::new()
            .name("hex-capture-history".into())
            .spawn(move || {
                for work in receive {
                    if work.shown.recv().is_ok() {
                        run(work.job);
                    }
                }
            })?;
        Ok(Self(send))
    }

    fn after(&self, job: Job, show: impl FnOnce()) {
        let (shown, wait) = channel();
        // Reserve FIFO order BEFORE exposing the card, but release the
        // worker only AFTER show returns. show prepares Rune images before
        // enqueueing the overlay; no UI append should wait on that work.
        let queued = self.0.try_send(Work { job, shown: wait });
        show();
        match queued {
            Ok(()) => {
                if let Err(error) = shown.send(()) {
                    tracing::warn!(%error, "capture history writer stopped");
                }
            }
            Err(error) => tracing::warn!(%error, "could not queue capture history update"),
        }
    }

    /// Queues work that has no card/show gate. Blocks only while the bounded
    /// queue is full, so private originals are not dropped under bursts.
    fn enqueue(&self, job: Job) -> io::Result<()> {
        let (permit, wait) = channel::<()>();
        permit.send(()).map_err(|_| {
            io::Error::new(io::ErrorKind::BrokenPipe, "capture history writer stopped")
        })?;
        self.0.send(Work { job, shown: wait }).map_err(|_| {
            io::Error::new(io::ErrorKind::BrokenPipe, "capture history writer stopped")
        })
    }
}

fn writer() -> Option<&'static Writer> {
    static WRITER: OnceLock<Option<Writer>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            Writer::start(|job| {
                job.run(captures::record, captures::archive_put, |file, text| {
                    captures::append_words(&file, &text)
                });
            })
            .inspect_err(|error| {
                tracing::warn!(%error, "could not start the capture history writer");
            })
            .ok()
        })
        .as_ref()
}

pub(super) fn remember(capture: Remembered, thumbnail: (u32, u32, &[u8])) {
    remember_after(capture, thumbnail, || {});
}

/// Shows the card before releasing history work, preserving registration-before-
/// words ordering even if another thread acts on the card immediately.
pub(super) fn remember_after(
    capture: Remembered,
    thumbnail: (u32, u32, &[u8]),
    show: impl FnOnce(),
) {
    let job = Job::remember(capture, thumbnail);
    if let Some(writer) = writer() {
        writer.after(job, show);
    } else {
        show();
    }
}

pub(crate) fn append_words(file: PathBuf, words: String) {
    if let Some(writer) = writer() {
        writer.after(Job::Words(file, words), || {});
    }
}

/// Queues encoded screenshot bytes for the opt-in private archive without
/// waiting for a card or quick access to be shown. The opt-in policy is
/// checked at enqueue and again by the worker; disabling stops collection
/// immediately. Failures are logged and never block capture delivery.
pub(crate) fn enqueue_private(draft: ArchiveDraft) {
    if !captures::archive_enabled() {
        return;
    }
    if let Some(writer) = writer() {
        if let Err(error) = writer.enqueue(Job::archive(draft)) {
            tracing::warn!(%error, "could not queue private screenshot history");
        }
    } else if let Err(error) = captures::archive_put(draft) {
        tracing::warn!(%error, "could not archive the screenshot for history");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn history_waits_for_show_and_immediate_editor_words_follow_registration_fifo() {
        let folder = std::env::temp_dir().join(format!("hex-history-fifo-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("shot.png");
        std::fs::write(&file, b"saved").unwrap();
        let store = Arc::new(Mutex::new(captures::CaptureStore::open(
            folder.join("index"),
        )));
        let worker_store = store.clone();
        let (finished, done) = channel();
        let (release, wait) = channel();
        let mut first = true;
        let writer = Arc::new(
            Writer::start(move |job| {
                if first {
                    // Simulate slow history I/O: showing the card must not wait.
                    wait.recv().unwrap();
                    first = false;
                }
                job.run(
                    |draft| {
                        worker_store.lock().unwrap().record(draft, 1).unwrap();
                    },
                    |_| Ok(None),
                    |file, words| {
                        assert!(
                            worker_store
                                .lock()
                                .unwrap()
                                .append_words(&file, &words)
                                .unwrap()
                        );
                    },
                );
                finished.send(()).unwrap();
            })
            .unwrap(),
        );
        let job = Job::remember(
            Remembered {
                kind: CaptureKind::Shot,
                file: &file,
                size: [1, 1],
                duration_ms: 0,
                timed: Vec::new(),
            },
            (1, 1, &[10, 20, 30, 255]),
        );
        let (attempted, attempt) = channel();
        let mut append = None;
        writer.after(job, || {
            assert!(done.try_recv().is_err(), "nothing runs before show");
            let writer = writer.clone();
            let file = file.clone();
            append = Some(std::thread::spawn(move || {
                writer.after(Job::Words(file.clone(), "first".into()), || {});
                writer.after(Job::Words(file, "second".into()), || {});
                attempted.send(()).unwrap();
            }));
            attempt.recv().unwrap();
        });
        release.send(()).unwrap();
        append.unwrap().join().unwrap();
        for _ in 0..3 {
            done.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
        }
        let entries = store.lock().unwrap().list("", 1);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].words, "first second");
        assert!(store.lock().unwrap().thumbnail(entries[0].id).exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn private_archive_jobs_run_without_a_card_gate_and_store_original_and_preview() {
        let folder =
            std::env::temp_dir().join(format!("hex-history-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let store = Arc::new(Mutex::new(captures::ArchiveStore::open(
            folder.join("private"),
        )));
        let worker_store = store.clone();
        let (finished, done) = channel();
        let writer = Arc::new(
            Writer::start(move |job| {
                job.run(
                    |_| panic!("no legacy capture job"),
                    |draft| {
                        worker_store
                            .lock()
                            .unwrap()
                            .put(draft, 10, captures::ArchiveRetention::Week)
                            .map(Some)
                    },
                    |_, _| panic!("no word job"),
                );
                finished.send(()).unwrap();
            })
            .unwrap(),
        );
        let draft = ArchiveDraft {
            capture_id: "private-1".into(),
            at_ms: 10,
            format: captures::ArchiveFormat::Png,
            original: b"original-png-bytes".to_vec(),
            preview_png: b"preview-png-bytes".to_vec(),
        };
        // No remember_after/show gate: the archive job is released immediately.
        writer.enqueue(Job::archive(draft)).unwrap();
        done.recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let entries = store
            .lock()
            .unwrap()
            .list(10, captures::ArchiveRetention::Week);
        assert_eq!(entries.len(), 1);
        assert_eq!(
            std::fs::read(&entries[0].original).unwrap(),
            b"original-png-bytes"
        );
        assert_eq!(
            std::fs::read(&entries[0].thumbnail).unwrap(),
            b"preview-png-bytes"
        );
        let _ = std::fs::remove_dir_all(folder);
    }
}
