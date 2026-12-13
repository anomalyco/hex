//! General's basics, then every other setting under its own section.
use super::*;
use crate::rune_ui::controls::section;
use crate::rune_ui::{platform_settings as os, scroll_body};

pub(in crate::rune_ui) fn pane(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let mut content = controls::page("content")
        .children(os::permissions_section(ui, p))
        .children(os::error_section(ui, p));
    if ui.platform.caps.listener_control {
        content = content.child(s::listener_card(ui, p).1);
    }
    if !ui.records_shortcuts() {
        content = content.child(s::desktop_commands(ui, p));
    }
    content = content
        .child(basics(ui, p, layer))
        .child(crate::rune_ui::agent_card::section(ui, p));
    for (key, title, rows) in [
        ("audio", tr("Audio"), audio(ui, p, layer)),
        ("more-dictation", tr("Dictation"), dictation(ui, p, layer)),
        ("output", tr("Pasting"), pasting(ui, p)),
    ] {
        if !rows.is_empty() {
            content = content.child(section(p, key, title, rows));
        }
    }
    content = content.child(history_section(ui, p, layer));
    let application = application(ui, p, layer);
    if !application.is_empty() {
        content = content.child(section(p, "application", tr("Application"), application));
    }
    scroll_body(p.k, "general-scroll", content)
}

pub(in crate::rune_ui) fn shows_keep_audio() -> bool {
    let feature = crate::labs::Feature::KeepRecordings;
    feature.audience().reaches(crate::dev_build::is_dev_build()) && feature.managed().is_none()
}

/// History's settings: how long dictations are kept, Labs › Keep recordings
/// where that lab shows, and Clear all, which asks before it clears.
fn history_section(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    use crate::history::HistoryRetention;
    use crate::rune_ui::history;
    use crate::rune_ui::lists::{Tone, tone_tag};
    let saved = ui.settings.history_retention;
    let selected = HistoryRetention::ALL
        .iter()
        .position(|retention| *retention == saved)
        .unwrap_or(0);
    let mut rows = vec![icon_row(
        p,
        "history-retention-row",
        &CLOCK,
        tr("Retention"),
        Some(if saved.is_off() {
            tr("Keeps no new dictations")
        } else {
            tr("Shortening this period immediately removes older dictations")
        }),
        pick_select(
            ui,
            p,
            "history-retention",
            tr("History retention"),
            HistoryRetention::ALL
                .iter()
                .map(|retention| tr(retention.label()))
                .collect(),
            selected,
            |ui: &mut Ui, index| history::set_retention(ui, HistoryRetention::ALL[index]),
            layer,
        ),
    )];
    if shows_keep_audio() {
        let keep_audio = crate::labs::Feature::KeepRecordings;
        let on = ui.settings.labs.keep_recordings;
        rows.push(
            controls::pressable_row(
                controls::icon_row_tagged(
                    p,
                    "history-keep-audio",
                    &crate::rune_ui::icons::SPEAKER,
                    tr("Keep recordings"),
                    Some(tone_tag(p, "lab", tr("Lab"), Tone::Accent)),
                    Some(tr("Lets you transcribe a dictation again")),
                    controls::row_switch(p, on),
                ),
                on,
            )
            .on_press(move |ui: &mut Ui| {
                ui.update(|settings| keep_audio.set(settings, !on));
            }),
        );
    }
    let (title, confirm) = history::clear_labels(ui);
    let control = if ui.history.clear_armed {
        row()
            .key("history-clear-asking")
            .gap(8.0)
            .center_y()
            .child(row_button(
                p,
                "history-cancel-clear",
                tr("Cancel"),
                ButtonKind::Secondary,
                |ui: &mut Ui, tx| {
                    ui.history.cancel_clear(tx);
                },
            ))
            .child(row_button(
                p,
                "history-confirm-clear",
                confirm,
                ButtonKind::Danger,
                |ui: &mut Ui, _| history::clear(ui),
            ))
    } else {
        row_button(
            p,
            "history-clear",
            tr("Clear…"),
            ButtonKind::Secondary,
            |ui: &mut Ui, tx| {
                history::clear(ui);
                tx.focus("history-cancel-clear", tx.focus_visible());
            },
        )
    };
    rows.push(icon_row(
        p,
        "history-clear-row",
        &rune_theme_opencode::icons::TRASH,
        title,
        None,
        control,
    ));
    section(p, "history", tr("History"), rows)
}

/// A cancel shortcut. In Toggle it discards the recording; Labs › Cancel in
/// any mode makes it do the same in Hold and double-tap. A shortcuts portal
/// would hold its key from every app for as long as Hex runs, so on Wayland
/// it says to bind `hex dictation cancel` in the desktop instead. Its
/// description comes back for search too.
pub(super) fn cancel_rows(ui: &Ui, p: Paint) -> (&'static str, Vec<CardRow>) {
    if matches!(
        ui.shortcuts(),
        Some(crate::desktop::host::DesktopShortcuts::Portal(_))
    ) {
        let description =
            tr("Bind hex dictation cancel to a key in your desktop's keyboard shortcuts");
        return (
            description,
            vec![
                icon_row(
                    p,
                    "cancel-shortcut",
                    &CIRCLE_X,
                    tr("Cancel"),
                    Some(description),
                    row().key("cancel-shortcut-control"),
                )
                .into(),
            ],
        );
    }
    let description = tr("Discards the recording");
    (
        description,
        shortcut_rows(
            ui,
            p,
            "cancel-shortcut",
            &CIRCLE_X,
            tr("Cancel"),
            ShortcutTarget::Cancel,
            Some(description),
        ),
    )
}
