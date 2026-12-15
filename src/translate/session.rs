use std::sync::{LazyLock, Mutex, MutexGuard};

use super::{ResultView, apple, label, speech};
use crate::app_settings::{AppSettings, transcription_selection};
use crate::control::{PrintReply, PrintedTranscript};
use crate::desktop::i18n::tr;
use crate::rune_ui::translate::refresh;
use crate::transcription::models::AUTO_LANGUAGE;

pub(crate) enum Failure {
    Missing,
    Unsupported,
    UnknownLanguage,
    SameLanguage,
    Failed,
}

impl Failure {
    fn message(self) -> &'static str {
        match self {
            Self::Missing => tr(
                "Download both languages in System Settings → General → Language & Region → Translation Languages.",
            ),
            Self::Unsupported => tr("This language pair isn’t supported."),
            Self::UnknownLanguage => tr("Couldn’t identify the spoken language."),
            Self::SameLanguage => tr("Already in the target language."),
            Self::Failed => tr("Translation failed. Try again."),
        }
    }
}

#[derive(Default)]
struct Session {
    target: String,
    autoplay: bool,
    generation: u64,
    released: bool,
    view: Option<ResultView>,
}

impl Session {
    fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.released = false;
        self.view = None;
    }

    fn accepts(&self, id: u64) -> bool {
        self.released && self.generation == id
    }

    fn cancel(&mut self) {
        if let Some(view) = &self.view {
            apple::cancel();
            if view.speaking {
                speech::stop();
            }
        }
        self.reset();
    }

    fn speak(&mut self) {
        let Some(view) = &mut self.view else { return };
        if view.translation.is_empty()
            || view.voice_unavailable
            || crate::audio::audio_output_disabled()
        {
            return;
        }
        // Each playback has its own generation, including replay of the same
        // sentence. A late delegate callback must not stop the next voice.
        self.generation = self.generation.wrapping_add(1);
        view.speaking = !view.speaking;
        if view.speaking {
            speech::play(self.generation, &view.translation, &self.target);
        } else {
            speech::stop();
        }
    }
}

fn state() -> MutexGuard<'static, Session> {
    static STATE: LazyLock<Mutex<Session>> = LazyLock::new(Default::default);
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn configure(settings: &AppSettings) {
    let mut session = state();
    let clear = !crate::labs::translate() || session.target != settings.translate_target;
    let visible = session.view.is_some();
    if clear {
        session.cancel();
    }
    session.target.clone_from(&settings.translate_target);
    session.autoplay = settings.translate_speak;
    drop(session);
    if clear && visible {
        refresh();
    }
}

pub(crate) fn snapshot() -> Option<ResultView> {
    state().view.clone()
}

pub(crate) fn wants_escape() -> bool {
    state().released
}

pub(crate) fn begin() -> PrintReply {
    let mut session = state();
    let visible = session.view.is_some();
    session.cancel();
    let id = session.generation;
    drop(session);
    if visible {
        refresh();
    }
    PrintReply::Translation(id)
}

pub(crate) fn released(id: u64) {
    let mut session = state();
    if id == session.generation && crate::labs::translate() {
        session.released = true;
    }
}

pub(crate) fn transcript(id: u64, transcript: PrintedTranscript) {
    let mut session = state();
    if !session.accepts(id) {
        return;
    }
    let PrintedTranscript::Text(text) = transcript else {
        session.reset();
        return;
    };
    let text = text.trim();
    if text.is_empty() || !crate::labs::translate() {
        session.reset();
        return;
    }
    let language = transcription_selection().1.language;
    let source = (language != AUTO_LANGUAGE && !language.is_empty()).then_some(language.as_str());
    session.view = Some(ResultView {
        source: label(&language),
        target: label(&session.target),
        original: text.to_owned(),
        message: tr("Translating…").into(),
        ..Default::default()
    });
    apple::start(id, text, source, &session.target);
    drop(session);
    refresh();
}

pub(crate) fn translated(id: u64, source: String, result: Result<String, Failure>) {
    let mut session = state();
    if !session.accepts(id) || !crate::labs::translate() {
        return;
    }
    let Some(view) = &mut session.view else {
        return;
    };
    view.source = label(&source);
    match result {
        Ok(text) => {
            view.translation = text;
            view.message.clear();
            if session.autoplay {
                session.speak();
            }
        }
        Err(error) => view.message = error.message().into(),
    }
    drop(session);
    refresh();
}

pub(crate) fn speech_finished(id: u64, success: bool) {
    let mut session = state();
    if !session.accepts(id) {
        return;
    }
    let Some(view) = &mut session.view else {
        return;
    };
    view.speaking = false;
    if !success {
        view.voice_unavailable = true;
        view.message = tr("No voice available for this language.").into();
    }
    drop(session);
    refresh();
}

pub(crate) fn toggle_speech() {
    state().speak();
    refresh();
}

pub(crate) fn dismiss_if_active() -> bool {
    let mut session = state();
    if !session.released {
        return false;
    }
    session.cancel();
    drop(session);
    refresh();
    true
}

pub(crate) fn dismiss() {
    dismiss_if_active();
}

pub(crate) fn interrupt() {
    dismiss();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_result_cannot_reopen_a_dismissed_or_replaced_translation() {
        if !super::super::available() || !crate::labs::Feature::Translate.shipped() {
            return;
        }
        let mut settings = AppSettings::default();
        settings.labs.translate = true;
        crate::labs::apply(&settings.labs);
        configure(&settings);
        let PrintReply::Translation(first) = begin() else {
            unreachable!()
        };
        released(first);
        assert!(dismiss_if_active());
        transcript(first, PrintedTranscript::Text("Too late".into()));
        assert!(snapshot().is_none());

        let PrintReply::Translation(second) = begin() else {
            unreachable!()
        };
        released(second);
        state().view = Some(ResultView {
            original: "Hello".into(),
            ..Default::default()
        });
        translated(first, "en".into(), Ok("Old result".into()));
        assert!(snapshot().unwrap().translation.is_empty());
        translated(second, "en".into(), Err(Failure::Missing));
        let view = snapshot().unwrap();
        assert_eq!(view.original, "Hello");
        assert_eq!(view.message, Failure::Missing.message());
        assert!(!view.speaking);
        state().reset();
        crate::labs::apply(&Default::default());
    }
}
