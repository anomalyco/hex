//! Translate is a private destination for one hold capture. The native services
//! run independently of dictation; only the current request may publish or speak.
#[cfg(target_os = "macos")]
mod apple;
#[cfg(target_os = "macos")]
mod session;
#[cfg(target_os = "macos")]
mod speech;
#[cfg(target_os = "macos")]
pub(crate) use session::*;

pub(crate) fn label(code: &str) -> String {
    use crate::desktop::i18n::tr;
    use crate::transcription::models::{AUTO_LANGUAGE, language_name};
    match code {
        "" | AUTO_LANGUAGE => tr("Spoken language"),
        "zh-Hans" => tr("Simplified Chinese"),
        _ => tr(language_name(code)),
    }
    .to_owned()
}

pub(crate) fn available() -> bool {
    #[cfg(target_os = "macos")]
    {
        apple::available()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[derive(Clone, Default)]
pub(crate) struct ResultView {
    pub source: String,
    pub target: String,
    pub original: String,
    pub translation: String,
    pub message: String,
    pub speaking: bool,
    pub voice_unavailable: bool,
}
