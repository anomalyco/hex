//! Output › Cleanup: Clean up what I say's switch, and a note under its card
//! saying why it can't run when it can't.

use rune::{El, row, text};

use super::super::Ui;
use super::super::controls::{
    self, DESCRIPTION, METRICS, Paint, disabled_row_switch, icon_row, icon_toggle_row,
};
use super::super::icons::ERASER;
use super::section;
use crate::desktop::i18n::{tr, tr_fill};

/// Why Clean up what I say can't run on any dictation with these settings,
/// or `None` when it can.
///
/// The tagger reads only English. An English language (the dictation's, or
/// a mode's own) reaches it; so does Auto on a model that reports the
/// language it heard, for the dictations it heard as English.
fn blocked_reason(settings: &crate::app_settings::AppSettings) -> Option<String> {
    if crate::app_settings::remote_transcription_enabled(settings) {
        return Some(tr("Clean up what I say only runs with local dictation").to_owned());
    }
    if crate::app_settings::clean_up_may_run(settings) {
        return None;
    }
    let language = settings.transcription.language.trim();
    Some(
        if language.eq_ignore_ascii_case(crate::transcription::models::AUTO_LANGUAGE) {
            tr("Your model doesn't say which language it heard. Set Language to English to use it")
                .to_owned()
        } else {
            tr_fill(
                "Only works in English. Your language is {}",
                crate::transcription::models::language_name(language),
            )
        },
    )
}

/// On-device English cleanup tagger: removes disfluencies and formats spoken
/// numbers, emails, and links; anyone who wants verbatim output can switch it
/// off here.
///
/// When it can't run on any dictation, the switch shows off and is disabled
/// (the saved value stays). Explain the unavailable switch even when its
/// saved value is off.
pub(super) fn clean_up_what_i_say(ui: &Ui, p: Paint) -> El {
    let on = ui.settings.clean_up_what_i_say;
    let title = tr("Clean up what I say");
    let description = tr("Removes ums and repeats, and writes numbers, emails, and links as text");
    let Some(reason) = blocked_reason(&ui.settings) else {
        let toggle = icon_toggle_row(
            p,
            "clean-up-what-i-say",
            &ERASER,
            title,
            description,
            on,
            |ui: &mut Ui| {
                let on = !ui.settings.clean_up_what_i_say;
                ui.update(|settings| settings.clean_up_what_i_say = on);
            },
        );
        return section(p, "clean-up-output", tr("Cleanup"), vec![toggle]);
    };
    let switch = disabled_row_switch(p);
    let blocked = icon_row(
        p,
        "clean-up-what-i-say",
        &ERASER,
        title,
        Some(description),
        switch,
    )
    .description(format!("{description}. {reason}"))
    .role("switch")
    .checked(false)
    .disabled(true);
    section(p, "clean-up-output", tr("Cleanup"), vec![blocked]).child(
        row()
            .key("clean-up-blocked")
            .pl(controls::row_px(p) + if p.icons { METRICS.icon_lead } else { 0.0 })
            .pr(controls::row_px(p))
            .child(
                text(reason)
                    .key("copy")
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .wrap()
                    .grow(1.0)
                    .a11y_hidden(),
            ),
    )
}
