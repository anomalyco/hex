//! Output › Cleanup: Clean up what I say's switch, and a note under its card
//! saying why it can't run when it can't.

use rune::{El, row, text};

use super::super::Ui;
use super::super::controls::{DESCRIPTION, METRICS, Paint, icon_row, icon_toggle_row};
use super::super::icons::ERASER;
use super::labeled;
use crate::desktop::i18n::{tr, tr_fill};

/// Why Clean up what I say can't run on any dictation with these settings,
/// or `None` when it can.
///
/// The tagger reads only English. An English language (the dictation's, or
/// a mode's own) reaches it; so does Auto on a model that reports the
/// language it heard, for the dictations it heard as English.
fn blocked_reason(settings: &crate::app_settings::AppSettings) -> Option<String> {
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
/// (the saved value stays), and while the saved value is on, a note under the
/// card says why rather than letting the row read on over words it leaves as
/// heard.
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
        return labeled(
            p,
            "clean-up-output",
            tr("Cleanup"),
            None,
            vec![toggle.into()],
        );
    };
    let switch = rune_kit::Switch::new(false)
        .disabled(true)
        .build(p.k)
        .key("switch")
        .focusable(false)
        .a11y_hidden();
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
    // The note sits on the card's edge, where a row's icon does.
    let note = on.then(|| {
        row().key("clean-up-blocked").px(METRICS.row_px).child(
            text(reason)
                .key("copy")
                .font(DESCRIPTION)
                .color(p.warning())
                .wrap()
                .grow(1.0)
                .a11y_hidden(),
        )
    });
    labeled(
        p,
        "clean-up-output",
        tr("Cleanup"),
        None,
        vec![blocked.into()],
    )
    .children(note)
}
