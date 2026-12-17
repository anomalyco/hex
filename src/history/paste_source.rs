//! The dictation owner's projection for Paste Last. Only an output that has
//! no retained entry needs a RAM slot. Row previews never authorize a paste.
#![allow(dead_code, reason = "staged until the mixed shortcut is enabled")]

use super::{HistoryKind, HistoryRetry, HistoryStore, PasteReuse, Recording};
use crate::dictation::modes::output::OutputTarget;
use crate::dictation::paste_last::LastDictation;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Id {
    Retained(u64),
    Session(u64),
}

pub(crate) struct Row {
    pub cancelled: bool,
    pub id: Id,
    pub ready_at: u64,
    pub preview: String,
}

/// What the picker's preview shows for a dictation. Display only: a paste
/// resolves the row's ID again.
pub(crate) struct Words {
    pub text: String,
    /// Dictated without processing.
    pub raw: bool,
    /// The transcript before processing, when it differs from `text`.
    pub raw_text: Option<String>,
    pub application: Option<String>,
    pub model: Option<String>,
    /// The dictation's audio, and how long it took to become text; 0 when
    /// History doesn't know.
    pub audio_ms: u64,
    pub total_ms: u64,
}

pub(super) struct Recovery {
    id: Id,
    ready_at: u64,
    last: LastDictation,
}

impl HistoryStore {
    pub(crate) fn recover_paste(&mut self, last: LastDictation, now: u64) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if !last.text().trim().is_empty() {
            self.recovery = Some(Recovery {
                id: Id::Session(NEXT.fetch_add(1, Ordering::Relaxed)),
                ready_at: now,
                last,
            });
        }
    }

    pub(crate) fn paste_rows(&self, count: usize, now: u64) -> Vec<Row> {
        let mut rows: Vec<_> = self
            .entries()
            .filter(|e| self.paste_reuse(e, now) != PasteReuse::None)
            .map(|e| {
                (
                    e.timestamp_ms,
                    Id::Retained(e.id),
                    e.final_text.as_str(),
                    e.cancelled,
                )
            })
            .collect();
        if let Some(r) = &self.recovery
            && self
                .retention
                .cutoff(now)
                .is_none_or(|cut| r.ready_at >= cut)
        {
            rows.push((r.ready_at, r.id, r.last.text(), false));
        }
        rows.sort_unstable_by_key(|(at, id, ..)| std::cmp::Reverse((*at, *id)));
        rows.into_iter()
            .take(count)
            .map(|(ready_at, id, text, cancelled)| Row {
                cancelled,
                ready_at,
                id,
                preview: text.chars().take(100).collect(),
            })
            .collect()
    }

    /// The unretained text a failed paste kept, while it is inside the
    /// current retention window.
    pub(super) fn recovered_paste(&self, now: u64) -> Option<LastDictation> {
        let recovery = self.recovery.as_ref()?;
        self.retention
            .cutoff(now)
            .is_none_or(|cut| recovery.ready_at >= cut)
            .then(|| recovery.last.clone())
    }

    pub(crate) fn resolve_paste(&self, id: Id, now: u64) -> Option<&str> {
        match id {
            Id::Session(_) => self
                .recovery
                .as_ref()
                .filter(|r| {
                    r.id == id
                        && self
                            .retention
                            .cutoff(now)
                            .is_none_or(|cut| r.ready_at >= cut)
                })
                .map(|r| r.last.text()),
            Id::Retained(id) => self
                .entries()
                .find(|e| e.id == id && self.paste_reuse(e, now) != PasteReuse::None)
                .map(|e| e.final_text.as_str()),
        }
    }

    /// The transcript before processing that the picker's Raw view
    /// pastes: a retained entry's raw text while it can be pasted, else
    /// what [`Self::resolve_paste`] gives (an unretained output keeps only
    /// its final text).
    pub(crate) fn resolve_raw_paste(&self, id: Id, now: u64) -> Option<&str> {
        let text = self.resolve_paste(id, now)?;
        let Id::Retained(id) = id else {
            return Some(text);
        };
        self.entries()
            .find(|e| e.id == id)
            .map(|e| e.raw_text.as_str())
            .filter(|raw| !raw.trim().is_empty())
            .or(Some(text))
    }

    /// The whole text and what History knows of it, for the picker's
    /// preview. An unretained output has its text alone.
    pub(crate) fn paste_words(&self, id: Id, now: u64) -> Option<Words> {
        let text = self.resolve_paste(id, now)?.to_owned();
        let entry = match id {
            Id::Retained(id) => self.entries().find(|e| e.id == id),
            Id::Session(_) => None,
        };
        let raw_text = entry
            .map(|e| e.raw_text.trim())
            .filter(|raw| !raw.is_empty() && *raw != text.trim())
            .map(str::to_owned);
        Some(Words {
            text,
            raw: entry.is_some_and(|e| matches!(e.kind, HistoryKind::Raw)),
            raw_text,
            application: entry.and_then(|e| e.application.clone()),
            model: entry.and_then(|e| e.model.clone()),
            audio_ms: entry.map_or(0, |e| e.audio_ms),
            total_ms: entry.map_or(0, |e| e.total_ms),
        })
    }
}

impl super::History {
    /// A clear (including an empty clear) or retention change invalidates
    /// a local inference result that has not yet reached the store.
    #[cfg(hex_capture)]
    pub(crate) fn cancel_generation(&self) -> Option<u64> {
        let store = self.synced();
        (!store.retention.is_off()).then_some(store.cancel_generation)
    }

    /// One cancellation entry with the recovered WAV and optional local
    /// words. The generation check and write share the store lock, so a
    /// Clear or retention change rejects a late transcription atomically.
    #[cfg(hex_capture)]
    pub(crate) fn record_cancelled_words(
        &self,
        generation: u64,
        target: OutputTarget,
        samples: Vec<f32>,
        text: Option<String>,
    ) -> std::io::Result<Option<u64>> {
        let mut store = self.synced();
        if generation != store.cancel_generation
            || store.retention.is_off()
            || crate::desktop::process_exit::quitting()
        {
            return Ok(None);
        }
        let Some(kind) = target.history_kind(false) else {
            return Ok(None);
        };
        let audio_ms = samples.len() as u64 * 1_000 / 16_000;
        let Some(recording) = Recording::recovery_owned(samples) else {
            return Ok(None);
        };
        store.record_cancelled(
            kind,
            audio_ms,
            recording,
            HistoryRetry::local(),
            text,
            super::now_ms(),
        )
    }

    /// Keeps cancelled words without audio or a retry target when Labs ›
    /// Replace and recover dictations is off; with it on,
    /// [`Self::record_cancelled_words`] records the retryable entry.
    #[cfg(hex_capture)]
    pub(crate) fn keep_cancelled_words(
        &self,
        generation: u64,
        text: String,
        audio_ms: u64,
    ) -> std::io::Result<Option<u64>> {
        let text = text.trim();
        let mut store = self.synced();
        if text.is_empty()
            || generation != store.cancel_generation
            || crate::desktop::process_exit::quitting()
        {
            return Ok(None);
        }
        store.record_result(
            super::HistoryDraft {
                kind: HistoryKind::Dictation,
                raw_text: text.into(),
                final_text: text.into(),
                ocr_prompt: None,
                application: None,
                processing: None,
                audio_ms,
                inference_ms: 0,
                total_ms: 0,
                recording: None,
                model: None,
            },
            super::now_ms(),
            true,
        )
    }
    pub(crate) fn paste_rows(&self, count: usize, now: u64) -> Vec<Row> {
        self.synced().paste_rows(count, now)
    }
    pub(crate) fn resolve_paste(&self, id: Id, now: u64) -> Option<String> {
        self.synced().resolve_paste(id, now).map(str::to_owned)
    }
    pub(crate) fn resolve_raw_paste(&self, id: Id, now: u64) -> Option<String> {
        self.synced().resolve_raw_paste(id, now).map(str::to_owned)
    }
    pub(crate) fn paste_words(&self, id: Id, now: u64) -> Option<Words> {
        self.synced().paste_words(id, now)
    }
    /// The ordered output worker hands its only unretained text to the same
    /// owner Clear and retention use. No file read or write to recover it.
    pub(crate) fn recover_output(&self, last: LastDictation) {
        self.lock_store().recover_paste(last, super::now_ms());
    }

    pub(crate) fn recovered_output(&self) -> Option<LastDictation> {
        self.lock_store().recovered_paste(super::now_ms())
    }
}
