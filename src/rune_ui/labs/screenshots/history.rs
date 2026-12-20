//! Retention also limits which recordings appear. Clearing only deletes private copies.
use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub(super) enum Clear {
    #[default]
    Idle,
    Confirm,
    Busy(Receiver<bool>),
    Failed,
    Done,
}

impl Clear {
    pub(super) fn poll(&mut self) -> bool {
        let Self::Busy(done) = self else { return false };
        *self = match done.try_recv() {
            Ok(true) => Self::Done,
            Err(TryRecvError::Empty) => return false,
            _ => Self::Failed,
        };
        true
    }
}

fn clear(ui: &mut Ui) {
    if !matches!(ui.screenshot_folder.clear, Clear::Confirm)
        || ui.settings.screenshots.history_enabled
    {
        return;
    }
    // Fixtures never touch the real archive.
    if !ui.live() {
        ui.screenshot_folder.clear = Clear::Done;
        return;
    }
    let wake = ui.modes.waker.clone();
    let (send, done) = mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("clear-screenshot-history".into())
        .spawn(move || {
            use crate::history::captures;
            let ok = captures::archive_clear().is_ok();
            let _ = send.send(ok);
            if let Some(wake) = wake {
                wake();
            }
        });
    ui.screenshot_folder.clear = if worker.is_ok() {
        Clear::Busy(done)
    } else {
        Clear::Failed
    };
}

fn clear_controls(ui: &Ui, p: Paint) -> El {
    let mut actions = row().key("clear-history-actions").center_y().gap(8.0);
    let title = match ui.screenshot_folder.clear {
        Clear::Done => {
            return note(
                "history-cleared",
                tr("Screenshot history cleared"),
                p.muted(),
            );
        }
        Clear::Busy(_) => {
            return note(
                "history-clearing",
                tr("Clearing screenshot history…"),
                p.muted(),
            );
        }
        Clear::Confirm => {
            actions = actions
                .child(small_button(
                    p,
                    "cancel-clear-history",
                    tr("Cancel"),
                    |ui, _| ui.screenshot_folder.clear = Clear::Idle,
                ))
                .child(lists::row_button(
                    p,
                    "confirm-clear-history",
                    tr("Delete copies"),
                    ButtonKind::Danger,
                    |ui, _| clear(ui),
                ));
            tr(
                "Permanently delete private screenshots and separate microphone and system audio tracks? Saved files stay in place.",
            )
        }
        Clear::Idle | Clear::Failed => {
            actions = actions.child(small_button(
                p,
                "clear-screenshot-history",
                tr("Clear private copies…"),
                |ui, _| ui.screenshot_folder.clear = Clear::Confirm,
            ));
            if matches!(ui.screenshot_folder.clear, Clear::Failed) {
                tr("Couldn’t clear private copies")
            } else {
                tr("Saved files and recording listings stay in place")
            }
        }
    };
    row()
        .key("history-clear")
        .px(METRICS.row_px)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .child(
            text(title)
                .key("title")
                .font(DESCRIPTION)
                .color(p.muted())
                .grow(1.0)
                .wrap(),
        )
        .child(actions)
}

fn change_days(ui: &mut Ui, days: u32) {
    ui.screenshot_folder.shorter_history = None;
    if days < ui.settings.screenshots.history_days {
        ui.screenshot_folder.shorter_history = Some(days);
    } else {
        ui.update(|settings| settings.screenshots.history_days = days);
    }
}

pub(super) fn history_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let s = &ui.settings.screenshots;
    let mut rows = vec![toggle_row(
        p,
        "screenshot-history-enabled",
        tr("Keep capture history"),
        Some(tr(
            "Hex keeps up to 500 screenshots (512 MiB) and separate microphone and system audio tracks on this Mac for editing. Saved recordings stay listed even when Screen recording is off.",
        )),
        s.history_enabled,
        |ui| {
            if matches!(ui.screenshot_folder.clear, Clear::Busy(_)) {
                return;
            }
            if ui.update(|settings| settings.screenshots.history_enabled ^= true) {
                ui.screenshot_folder.shorter_history = None;
                ui.screenshot_folder.clear = Clear::Idle;
            }
        },
    )];
    if !s.history_enabled {
        rows.push(clear_controls(ui, p));
        return rows;
    }
    let days = [
        (1, "1", tr("1 day")),
        (3, "3", tr("3 days")),
        (7, "7", tr("7 days")),
        (30, "30", tr("30 days")),
    ];
    rows.push(choice(
        p,
        "screenshot-history-days",
        tr("Keep for"),
        s.history_days,
        days,
        change_days,
    ));
    if let Some((days, _, duration)) = ui
        .screenshot_folder
        .shorter_history
        .filter(|days| *days < s.history_days)
        .and_then(|selected| days.into_iter().find(|(value, _, _)| *value == selected))
    {
        let label = crate::desktop::i18n::tr_fill(
            "Shorten history to {}? Hex deletes older private copies and hides older recordings.",
            duration,
        );
        rows.push(
            row()
                .key("history-confirm")
                .px(METRICS.row_px)
                .py(8.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(label)
                        .key("question")
                        .font(DESCRIPTION)
                        .color(p.text())
                        .grow(1.0)
                        .wrap(),
                )
                .child(small_button(
                    p,
                    "cancel-history-days",
                    tr("Cancel"),
                    |ui, _| ui.screenshot_folder.shorter_history = None,
                ))
                .child(lists::row_button(
                    p,
                    "confirm-history-days",
                    tr("Confirm delete"),
                    ButtonKind::Danger,
                    move |ui, _| {
                        if ui.update(|settings| settings.screenshots.history_days = days) {
                            ui.screenshot_folder.shorter_history = None;
                        }
                    },
                )),
        );
    }
    rows
}
