//! Live text notes for the Labs cards.

use crate::desktop::i18n::{tr, tr_fill, tr_named};
use crate::rune_ui::Ui;

/// The Live text card's line when it can't show words: the selected model's
/// own catalog flag, or a Linux speech engine explicitly set to the CPU
/// (which never streams). `None` when nothing known would stop it, and for an
/// imported model, whose streaming is only known once it loads.
pub(super) fn live_text_note(ui: &Ui) -> Option<String> {
    if let Some(note) = remote_stream_note(ui) {
        return Some(note);
    }
    let cpu_engine = ui.platform.caps.os == crate::rune_ui::platform::Os::Linux
        && ui.settings.transcription_device == crate::app_settings::TranscriptionDevice::Cpu;
    live_text_note_for(
        ui.settings.transcription.model,
        &ui.settings.transcription.language,
        cpu_engine,
    )
}

pub(super) fn remote_stream_note(ui: &Ui) -> Option<String> {
    crate::app_settings::remote_transcription_enabled(&ui.settings).then(|| {
        tr("Remote dictations finish as one clip; live words and Stop phrase need Local transcription")
            .to_owned()
    })
}

/// [`live_text_note`] over the model, language, and engine choice, so its
/// copy is tested without a window.
pub(super) fn live_text_note_for(
    model: crate::transcription::models::TranscriptionModelId,
    language: &str,
    cpu_engine: bool,
) -> Option<String> {
    use crate::transcription::models::{MODELS, TranscriptionModelId, definition};
    // An imported model's catalog entry says it can't stream, but its GGUF is
    // only checked when it loads.
    if matches!(model, TranscriptionModelId::Custom(_)) {
        return None;
    }
    if definition(model).streams {
        return cpu_engine
            .then(|| tr("Live words need the GPU, and Speech engine is set to CPU").to_owned());
    }
    let streaming: Vec<&str> = MODELS
        .iter()
        .filter(|model| model.streams && model.available() && model.supports_language(language))
        .map(|model| model.name.as_ref())
        .collect();
    match streaming.as_slice() {
        [first, second, ..] => Some(tr_named(
            "This speech model doesn't show live words. Pick {first} or {second}.",
            &[("first", first), ("second", second)],
        )),
        [only] => Some(tr_fill(
            "This speech model doesn't show live words. Pick {}.",
            only,
        )),
        [] => Some(tr("The selected speech model doesn't show live words").to_owned()),
    }
}
