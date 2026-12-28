//! A saved backup keeps Restore available even if the user edits a binding.
use super::*;
use crate::app_settings::{self, AppSettings};
use crate::rune_ui::lists::{self, small_button};
use crate::rune_ui::{Service, settings};
use crate::screenshots::system_shortcut::replacement;
use anyhow::{Result, ensure};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Replace,
    Restore,
}

#[derive(Default)]
pub(super) struct State {
    backup: Option<bool>,
    confirming: Option<Action>,
    failed: bool,
}

fn available(ui: &Ui) -> bool {
    ui.settings.labs.capture && ui.pane == Pane::Capture && !ui.labs_open
}

pub(super) fn poll(ui: &mut Ui) -> bool {
    if cfg!(test) || !ui.live() {
        return refresh(ui, || false);
    }
    refresh(ui, replacement::has_backup)
}

fn refresh(ui: &mut Ui, has_backup: impl FnOnce() -> bool) -> bool {
    if !available(ui) {
        ui.screenshot_folder.system = State::default();
        return false;
    }
    if ui.screenshot_folder.system.backup.is_none() {
        ui.screenshot_folder.system.backup = Some(has_backup());
        return true;
    }
    false
}

fn validate(candidate: &AppSettings) -> Result<()> {
    let shots = &candidate.screenshots;
    for (target, binding) in [
        (ShortcutTarget::Screenshot, Some(&shots.hotkey)),
        (ShortcutTarget::ScreenshotArea, shots.area_hotkey.as_ref()),
        (
            ShortcutTarget::ScreenshotScreen,
            shots.screen_hotkey.as_ref(),
        ),
    ] {
        if let Some(binding) = binding {
            settings::validate(candidate, target, binding).map_err(anyhow::Error::msg)?;
        }
    }
    Ok(())
}

fn apply(ui: &mut Ui, action: Action) -> Result<()> {
    let Service::Live(host) = &mut ui.service else {
        anyhow::bail!("No live settings host");
    };
    ensure!(host.error().is_none());
    let path = app_settings::path().map_err(|e| anyhow::anyhow!("{e}"))?;
    let (current, issue) =
        AppSettings::load_checked_from(&path).map_err(|e| anyhow::anyhow!("{e}"))?;
    ensure!(issue.is_none() && (action == Action::Restore || current.labs.capture));
    ensure!(replacement::has_backup() == (action == Action::Restore));
    let mut saved = None;
    let save = |candidate: &AppSettings| {
        validate(candidate)?;
        saved = Some(
            host.save(&current, candidate)
                .map_err(|e| anyhow::anyhow!("{e}"))?,
        );
        Ok(())
    };
    let result = match action {
        Action::Replace => replacement::replace(&current, save),
        Action::Restore => replacement::restore(&current, save),
    };
    // A final system or backup operation can fail after Hex was saved.
    if let Some(settings) = saved {
        ui.adopt(settings);
    }
    result
}

fn confirm(ui: &mut Ui, action: Action) {
    confirm_with(ui, action, |ui| {
        // Offscreen scenes and interactive previews share this button with the app.
        if cfg!(test) || !ui.live() {
            return None;
        }
        let result = apply(ui, action);
        Some((result, replacement::has_backup()))
    });
}

fn confirm_with(
    ui: &mut Ui,
    action: Action,
    run: impl FnOnce(&mut Ui) -> Option<(Result<()>, bool)>,
) {
    if !available(ui) || ui.screenshot_folder.system.confirming.take() != Some(action) {
        return;
    }
    if let Some((result, backup)) = run(ui) {
        ui.screenshot_folder.system.backup = Some(backup);
        ui.screenshot_folder.system.failed = result.is_err();
    }
}

pub(in crate::rune_ui) fn has_backup(ui: &Ui) -> bool {
    ui.screenshot_folder.system.backup == Some(true)
}

pub(in crate::rune_ui) fn is_confirming(ui: &Ui) -> bool {
    ui.screenshot_folder.system.confirming.is_some()
}

pub(in crate::rune_ui) fn rows(ui: &Ui, p: Paint) -> Vec<El> {
    let state = &ui.screenshot_folder.system;
    let action = if state.backup == Some(true) {
        Action::Restore
    } else {
        Action::Replace
    };
    let review = match action {
        Action::Replace => tr("Set up…"),
        Action::Restore => tr("Restore…"),
    };
    let mut rows = vec![setting_row(
        p,
        "macos-screenshot-shortcuts",
        tr("Use macOS screenshot shortcuts"),
        None,
        if state.confirming.is_some() {
            small_button(p, "cancel-system-shortcuts", tr("Cancel"), |ui, tx| {
                ui.screenshot_folder.system.confirming = None;
                tx.focus("review-system-shortcuts", true);
            })
        } else {
            small_button(p, "review-system-shortcuts", review, move |ui, tx| {
                settings::cancel_capture(ui);
                ui.screenshot_folder.system.confirming = Some(action);
                tx.focus("cancel-system-shortcuts", true);
                tx.scroll_into_view("confirm-system-shortcuts");
            })
        },
    )];
    if let Some(action) = state.confirming {
        let (message, label) = match action {
            Action::Replace => (
                tr(
                    "Hex will use ⇧⌘3 for full screen, ⇧⌘4 for area selection and ⇧⌘5 for the toolbar. This turns off these macOS shortcuts system-wide, even after you quit Hex. You can restore both sets of shortcuts here anytime.",
                ),
                tr("Replace"),
            ),
            Action::Restore => (
                tr(
                    "Restore the previous Hex and macOS screenshot shortcuts, including shortcuts that were off?",
                ),
                tr("Restore"),
            ),
        };
        rows.push(note("system-shortcuts-warning", message, p.text()));
        rows.push(
            row()
                .key("system-shortcuts-actions")
                .px(crate::rune_ui::controls::row_px(p))
                .py(8.0)
                .child(lists::row_button(
                    p,
                    "confirm-system-shortcuts",
                    label,
                    ButtonKind::Danger,
                    move |ui, tx| {
                        confirm(ui, action);
                        tx.focus("review-system-shortcuts", true);
                    },
                )),
        );
    }
    if state.failed {
        rows.push(note(
            "system-shortcuts-error",
            tr("Couldn’t finish changing shortcuts. Check for conflicts in Hex and in System Settings → Keyboard → Keyboard Shortcuts → Screenshots, then try again."),
            p.danger(),
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_ui::accessibility_tests::node;

    #[test]
    fn system_shortcuts_require_the_capture_lab() {
        let mut rt = screenshots_pane_runtime();
        rt.update(|ui, _| {
            assert!(available(ui));
            ui.settings.labs.capture = false;
            assert!(!available(ui));
        });
    }

    #[test]
    fn review_and_confirm_are_inert_in_fixtures() {
        let mut rt = screenshots_pane_runtime();
        tap(&mut rt, "capture-direct-shortcuts-fold");
        let before = rt.state.settings.clone();
        let saved = rt.state.saved;
        assert_eq!(
            node(&rt, "macos-screenshot-shortcuts")["name"],
            tr("Use macOS screenshot shortcuts")
        );
        assert_eq!(node(&rt, "review-system-shortcuts")["name"], tr("Set up…"));
        assert!(rt.find("confirm-system-shortcuts").is_none());
        tap(&mut rt, "review-system-shortcuts");
        assert_eq!(node(&rt, "cancel-system-shortcuts")["name"], tr("Cancel"));
        assert_eq!(node(&rt, "confirm-system-shortcuts")["name"], tr("Replace"));
        let warning = rt.accessibility_json().to_string();
        for chord in ["⇧⌘3", "⇧⌘4", "⇧⌘5"] {
            assert!(warning.contains(chord), "{chord}");
        }
        tap(&mut rt, "cancel-system-shortcuts");
        assert!(rt.find("confirm-system-shortcuts").is_none());
        tap(&mut rt, "review-system-shortcuts");
        tap(&mut rt, "confirm-system-shortcuts");
        assert!(rt.find("system-shortcuts-warning").is_none());
        assert_eq!(node(&rt, "review-system-shortcuts")["name"], tr("Set up…"));
        assert!(before == rt.state.settings);
        assert_eq!(saved, rt.state.saved);
    }

    #[test]
    fn backup_survives_reopening_the_pane_and_a_failed_restore() {
        let mut rt = screenshots_pane_runtime();
        tap(&mut rt, "capture-direct-shortcuts-fold");
        let before = rt.state.settings.clone();
        rt.update(|ui, _| {
            ui.pane = crate::rune_ui::Pane::Annotate;
            poll(ui);
            ui.pane = crate::rune_ui::Pane::Capture;
            refresh(ui, || true);
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(node(&rt, "review-system-shortcuts")["name"], tr("Restore…"));
        tap(&mut rt, "review-system-shortcuts");
        assert_eq!(node(&rt, "confirm-system-shortcuts")["name"], tr("Restore"));
        tap(&mut rt, "confirm-system-shortcuts");
        assert!(before == rt.state.settings);
        tap(&mut rt, "review-system-shortcuts");
        rt.update(|ui, _| {
            confirm_with(ui, Action::Restore, |_| {
                Some((Err(anyhow::anyhow!("save failed")), true))
            });
            confirm_with(ui, Action::Restore, |_| {
                panic!("confirmation already consumed")
            });
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        assert!(rt.find("system-shortcuts-error").is_some());
        assert_eq!(node(&rt, "review-system-shortcuts")["name"], tr("Restore…"));
    }

    #[test]
    fn validation_accepts_off_and_rejects_conflicts() {
        let mut settings = screenshots_pane_runtime().state.settings.clone();
        settings.screenshots.area_hotkey = None;
        settings.screenshots.screen_hotkey = None;
        assert!(validate(&settings).is_ok());
        settings.screenshots.area_hotkey = Some(settings.screenshots.hotkey.clone());
        assert!(validate(&settings).is_err());
    }
}
