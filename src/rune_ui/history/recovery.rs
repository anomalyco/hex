//! One manual retry of a failed or cancelled dictation: the entry's saved
//! audio goes to the backend pinned at capture time, and a non-empty answer
//! fills the same entry in place. Nothing is pasted or resubmitted
//! automatically.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rune::{El, col, text};

use super::HistoryPane;
use crate::console::RemoteModelApi;
use crate::desktop::i18n::{tr, tr_fill};
use crate::history::recordings;
use crate::history::{HistoryEntry, HistoryKind, HistoryRecovery, HistoryRetry, Transcript};
use crate::rune_ui::Ui;
use crate::rune_ui::controls::{ButtonKind, DESCRIPTION, Paint, button_enabled};
use crate::rune_ui::lists::section_label;

/// The latest retry, for one entry.
pub(crate) struct Retry {
    pub(super) id: u64,
    /// The model recorded on the entry after a successful retry.
    model: String,
    /// What the spinner names while the retry runs.
    label: String,
    /// The language chosen for a local run; `None` when the model chose.
    language: Option<String>,
    worker: Option<Receiver<Result<String, String>>>,
    pub(super) result: Option<Result<String, String>>,
}

impl Retry {
    /// A finished run, as if its worker had answered.
    // Its only caller is the window test suite, which runs on Linux alone.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn finished(id: u64, model: &str, result: Result<String, String>) -> Self {
        // A worker that already answered: poll takes it exactly as it takes a
        // real one.
        let (sender, receiver) = std::sync::mpsc::channel();
        let _ = sender.send(result);
        drop(sender);
        Self {
            id,
            model: model.into(),
            label: model.into(),
            language: None,
            worker: Some(receiver),
            result: None,
        }
    }
}

/// A row's title: its words, or the recording a failed or cancelled
/// dictation kept for Retry.
pub(crate) fn row_title(entry: &HistoryEntry) -> String {
    if entry.final_text.trim().is_empty() && entry.recovery.is_some() {
        tr("Saved recording").to_string()
    } else {
        entry.final_text.replace('\n', " ")
    }
}

/// A row's kind and status or application.
pub(crate) fn row_meta(entry: &HistoryEntry) -> String {
    let mut meta = tr(entry.kind.label()).to_string();
    if entry
        .recovery
        .as_ref()
        .is_some_and(|recovery| recovery.error.is_some())
    {
        meta.push_str(" · ");
        meta.push_str(tr("Failed"));
    } else if entry.recovery.is_some() || entry.cancelled {
        meta.push_str(" · ");
        meta.push_str(tr("Cancelled"));
    } else if let Some(application) = &entry.application {
        meta.push_str(" · ");
        meta.push_str(application);
    }
    meta
}

/// Whether a row has text to copy; a recovery placeholder does not.
pub(crate) fn row_copyable(entry: &HistoryEntry) -> bool {
    !entry.final_text.trim().is_empty()
}

/// The pinned Console model, or the current Console card selection when the
/// capture had no model. Never Local.
fn resolve_console(ui: &Ui, retry: &HistoryRetry) -> Result<HistoryRetry, String> {
    let pinned = retry
        .provider
        .as_deref()
        .is_some_and(|provider| !provider.trim().is_empty())
        && retry
            .model
            .as_deref()
            .is_some_and(|model| !model.trim().is_empty());
    if pinned {
        return Ok(retry.clone());
    }
    let selection = &ui.settings.remote_transcription.console;
    if selection.provider_key.trim().is_empty() || selection.model_id.trim().is_empty() {
        return Err("Choose a Console model before dictating.".to_string());
    }
    let api = selection.api;
    let variant = (api == RemoteModelApi::Chat && !selection.variant.trim().is_empty())
        .then_some(selection.variant.as_str());
    let mut retry = HistoryRetry::console(&selection.provider_key, &selection.model_id, variant);
    retry.api = Some(api);
    Ok(retry)
}

fn console_label(retry: &HistoryRetry) -> String {
    match (
        retry
            .provider
            .as_deref()
            .filter(|provider| !provider.trim().is_empty()),
        retry
            .model
            .as_deref()
            .filter(|model| !model.trim().is_empty()),
    ) {
        (Some(provider), Some(model)) => format!("{provider}/{model}"),
        _ => retry.model.clone().unwrap_or_default(),
    }
}

/// Starts one manual retry. Local uses the saved local model; Console uses
/// the provider, model, and variant stored on the entry, audio only, or the
/// current Console selection when the capture had no model.
pub(super) fn start(ui: &mut Ui, id: u64) {
    if ui
        .history
        .retry
        .as_ref()
        .is_some_and(|retry| retry.worker.is_some())
    {
        return;
    }
    if !crate::labs::dictation_recovery_enabled(&ui.settings) {
        return;
    }
    let Some(entry) = ui.history.entry(id) else {
        return;
    };
    let Some(retry) = entry
        .recovery
        .as_ref()
        .and_then(|recovery| recovery.retry.clone())
    else {
        return;
    };
    if !entry.has_recording() || !(retry.is_local() || retry.is_console()) {
        return;
    }
    if retry.is_console() && !crate::app_settings::console_dictation_available(&ui.settings) {
        return;
    }
    let retry = if retry.is_console() {
        match resolve_console(ui, &retry) {
            Ok(retry) => retry,
            Err(error) => {
                ui.history.retry = Some(Retry {
                    id,
                    model: retry.model.clone().unwrap_or_default(),
                    label: console_label(&retry),
                    language: None,
                    worker: None,
                    result: Some(Err(error)),
                });
                return;
            }
        }
    } else {
        retry
    };
    let path = ui
        .history
        .store
        .as_ref()
        .and_then(|store| store.recording_path(id));
    let (model, label, language, local) = if retry.is_console() {
        let model = retry.model.clone().unwrap_or_default();
        (model.clone(), console_label(&retry), None, None)
    } else {
        let selection = ui.settings.transcription.clone();
        let name = crate::transcription::models::definition(selection.model)
            .name
            .to_string();
        let language = (selection.language != crate::transcription::models::AUTO_LANGUAGE)
            .then(|| selection.language.clone());
        (name.clone(), name, language, Some(selection))
    };
    let Some(path) = path else {
        ui.history.retry = Some(Retry {
            id,
            model,
            label,
            language,
            worker: None,
            result: Some(Err(tr("The recording is gone.").to_string())),
        });
        return;
    };
    let (sender, receiver) = channel();
    let waker = ui.modes.waker.clone();
    let started = std::thread::Builder::new()
        .name("hex-history-retry".into())
        .spawn(move || {
            let result = match local {
                Some(selection) => recordings::retry_local(&path, selection),
                None => recordings::retry_remote(&path, &retry),
            };
            let _ = sender.send(result);
            if let Some(waker) = &waker {
                waker();
            }
        });
    ui.history.retry = Some(Retry {
        id,
        model,
        label,
        language,
        worker: started.is_ok().then_some(receiver),
        result: started.err().map(|error| Err(error.to_string())),
    });
}

/// Takes a retry's answer. A non-empty success fills the original entry, and
/// a deleted entry is never resurrected; empty or failed answers leave the
/// entry retryable.
pub(super) fn poll(pane: &mut HistoryPane, keep_audio: bool) -> bool {
    // A finished outcome belongs to the entry that was open; leaving it
    // clears the stale error.
    if pane
        .retry
        .as_ref()
        .is_some_and(|retry| retry.worker.is_none() && pane.selected != Some(retry.id))
    {
        pane.retry = None;
    }
    let Some(mut retry) = pane.retry.take() else {
        return false;
    };
    let result = match retry.worker.as_ref().map(Receiver::try_recv) {
        Some(Ok(result)) => result,
        Some(Err(TryRecvError::Disconnected)) => Err(tr("Transcription stopped.").to_string()),
        Some(Err(TryRecvError::Empty)) | None => {
            pane.retry = Some(retry);
            return false;
        }
    };
    retry.worker = None;
    match result {
        Ok(text) if !text.trim().is_empty() => {
            let transcript = Transcript {
                text,
                model: Some(retry.model.clone()),
                language: retry.language.clone(),
            };
            let filled = pane
                .store
                .as_ref()
                .map(|store| store.fill_recovery(retry.id, transcript, keep_audio));
            match filled {
                Some(Ok(true)) => {}
                Some(Ok(false)) | None => {}
                Some(Err(error)) => {
                    retry.result = Some(Err(error.to_string()));
                    pane.retry = Some(retry);
                }
            }
            true
        }
        result => {
            retry.result = Some(result);
            pane.retry = Some(retry);
            true
        }
    }
}

/// The card's status, saved-recording note, Retry button, and outcome.
pub(super) fn section(ui: &Ui, p: Paint, id: u64, entry: &HistoryEntry) -> El {
    let Some(recovery) = &entry.recovery else {
        return col().key("history-recovery");
    };
    let mut section = col().key("history-recovery").gap(6.0);
    let status = if recovery.error.is_some() {
        tr("Failed")
    } else {
        tr("Cancelled")
    };
    section = section.child(section_label(p, "recovery-status", status));
    if let Some(error) = recovery.error.as_deref() {
        section = section.child(
            text(error)
                .key("recovery-error")
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap(),
        );
    }
    let any_running = ui
        .history
        .retry
        .as_ref()
        .is_some_and(|retry| retry.worker.is_some());
    let running = any_running
        && ui
            .history
            .retry
            .as_ref()
            .is_some_and(|retry| retry.id == id);
    let is_console = recovery
        .retry
        .as_ref()
        .is_some_and(HistoryRetry::is_console);
    let recovery_available = crate::labs::dictation_recovery_enabled(&ui.settings);
    let console_available =
        !is_console || crate::app_settings::console_dictation_available(&ui.settings);
    let can_retry = entry.has_recording()
        && recovery
            .retry
            .as_ref()
            .is_some_and(|retry| retry.is_local() || retry.is_console());
    if can_retry {
        let label = match ui.history.retry.as_ref().filter(|retry| retry.id == id) {
            Some(retry) if running => tr_fill("Transcribing with {}…", &retry.label),
            _ => tr("Retry").to_string(),
        };
        section = section.child(button_enabled(
            p,
            "history-retry",
            &label,
            ButtonKind::Secondary,
            !any_running && recovery_available && console_available,
            move |ui: &mut Ui, _| start(ui, id),
        ));
        let note = if !recovery_available {
            Some(tr(
                "Turn on Labs › Replace and recover dictations to retry this recording.",
            ))
        } else if is_console {
            Some(if console_available {
                tr("Retry uses the saved audio only. The clipboard and screenshot weren't saved.")
            } else {
                tr("Turn on Labs › OpenCode Console to retry this recording.")
            })
        } else {
            None
        };
        if let Some(note) = note {
            section = section.child(
                text(note)
                    .key("recovery-note")
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
            );
        }
    }
    if let Some(result) = ui
        .history
        .retry
        .as_ref()
        .filter(|retry| retry.id == id)
        .and_then(|retry| retry.result.as_ref())
    {
        match result {
            Err(error) => {
                section = section.child(
                    text(tr_fill("Could not retry: {}", tr(error)))
                        .key("recovery-retry-error")
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .wrap(),
                );
            }
            Ok(empty) if empty.trim().is_empty() => {
                section = section.child(
                    text(tr("No speech was found."))
                        .key("recovery-retry-empty")
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .wrap(),
                );
            }
            Ok(_) => {}
        }
    }
    section
}

/// A failed Console dictation with its saved recording, selected so the card
/// shows Retry and the audio-only note.
pub(super) fn fixture() -> HistoryPane {
    let now = crate::history::now_ms();
    let entry = HistoryEntry {
        cancelled: true,
        recovery: Some(HistoryRecovery {
            error: Some("Remote transcription: remote transcription failed".into()),
            retry: Some(HistoryRetry::console(
                "opencode",
                "gemini-4-hydrogen",
                Some("high"),
            )),
        }),
        id: 1,
        timestamp_ms: now - 60_000,
        kind: HistoryKind::Dictation,
        raw_text: String::new(),
        final_text: String::new(),
        ocr_prompt: None,
        application: None,
        processing: None,
        audio_ms: 8_400,
        inference_ms: 0,
        total_ms: 0,
        recording_bytes: 268_844,
        model: Some("gemini-4-hydrogen".into()),
        language: None,
        text_ms: None,
        versions: Vec::new(),
    };
    HistoryPane {
        entries: vec![entry],
        selected: Some(1),
        typing_wpm: crate::app_settings::DEFAULT_TYPING_WPM,
        ..HistoryPane::default()
    }
}
