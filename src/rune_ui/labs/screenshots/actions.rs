//! Direct shortcuts, picker preferences and independent still and movie outputs.
use super::*;
use crate::app_settings::{
    ScreenshotCorner, ScreenshotDestination, ScreenshotSettings, ScreenshotStackOrder,
    ScreenshotToolbar,
};
use crate::rune_ui::{settings, shortcut_rule};

pub(super) fn shortcut(ui: &Ui, p: Paint, key: &str, title: &str, target: ShortcutTarget) -> El {
    let slot = shortcut_rule::slot_of(target);
    let mut control = row().key("control").gap(4.0).center_y();
    let mut description = None;
    if let Some(binding) = slot.get(&ui.settings) {
        if ui.settings.hotkey_in_use(slot, binding) {
            description = Some(tr("Already in use"));
        }
        control = control.child(clear_shortcut_button(
            p,
            &format!("clear-{key}"),
            move |ui| settings::erase(ui, target),
        ));
    }
    control = control.child(keys_button(ui, p, target));
    setting_row(p, key, title, description, control).hover_group()
}

pub(super) fn choice<T: Copy + Eq + 'static, const N: usize>(
    p: Paint,
    key: &'static str,
    title: &str,
    current: T,
    choices: [(T, &'static str, &'static str); N],
    change: fn(&mut Ui, T),
) -> El {
    let (_, selected, label) = choices
        .iter()
        .copied()
        .find(|(value, _, _)| *value == current)
        .unwrap_or(choices[0]);
    let options: Vec<_> = choices
        .map(|(_, id, name)| (id.to_owned(), name.to_owned()))
        .into();
    let anchor = format!("{key}-control");
    let control = value_button(
        p,
        &anchor,
        title,
        label,
        &rune_theme_opencode::icons::CHEVRON_GRABBER_VERTICAL,
        |_: &mut Ui| {},
    )
    .on_press(move |_: &mut Ui, tx: &mut rune::Tx| {
        tx.popup_menu(
            rune::PopupMenu::picker(options.clone(), selected),
            anchor.as_str(),
            move |ui: &mut Ui, picked, _| {
                if let Some((value, _, _)) = choices.iter().find(|(_, id, _)| Some(*id) == picked)
                    && *value != current
                {
                    change(ui, *value);
                }
            },
        );
    });
    setting_row(p, key, title, None, control)
}

pub(super) fn picker_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let s = &ui.settings.screenshots;
    vec![
        choice(
            p,
            "screenshot-toolbar",
            tr("Toolbar position"),
            s.toolbar_position,
            ScreenshotToolbar::ALL.map(|v| (v, v.id(), tr(v.name()))),
            |ui, v| {
                ui.update(|settings| settings.screenshots.toolbar_position = v);
            },
        ),
        toggle_row(
            p,
            "screenshot-cursor-info",
            tr("Show cursor coordinates and selection size"),
            None,
            s.cursor_info,
            |ui| {
                ui.update(|settings| settings.screenshots.cursor_info ^= true);
            },
        ),
        toggle_row(
            p,
            "screenshot-hide-desktop-icons",
            tr("Hide desktop icons"),
            None,
            s.hide_desktop_icons,
            |ui| {
                ui.update(|settings| settings.screenshots.hide_desktop_icons ^= true);
            },
        ),
    ]
}

pub(super) fn corner(ui: &Ui, p: Paint) -> El {
    choice(
        p,
        "screenshot-corner",
        tr("Quick access corner"),
        ui.settings.screenshots.stack_corner,
        ScreenshotCorner::ALL.map(|v| (v, v.id(), tr(v.name()))),
        |ui, v| {
            ui.update(|settings| settings.screenshots.stack_corner = v);
        },
    )
}

pub(super) fn stack_order(ui: &Ui, p: Paint) -> El {
    let s = &ui.settings.screenshots;
    choice(
        p,
        "screenshot-stack-order",
        tr("Stack order"),
        s.stack_order,
        ScreenshotStackOrder::ALL.map(|v| (v, v.id(), tr(v.label_for_corner(s.stack_corner)))),
        |ui, v| {
            ui.update(|settings| settings.screenshots.stack_order = v);
        },
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Media {
    Still,
    Movie,
}

/// A switch or a menu can remove the last usable action. Reject the edit
/// before saving so the control keeps showing the working configuration.
fn output(ui: &mut Ui, media: Media, change: impl FnOnce(&mut ScreenshotSettings)) {
    let mut s = ui.settings.screenshots.clone();
    change(&mut s);
    let usable = match media {
        Media::Still => {
            s.save_file
                || s.copy_file
                || s.quick_access
                || s.destination != ScreenshotDestination::None
        }
        Media::Movie => {
            s.record_save_file
                || s.record_copy_file
                || s.record_quick_access
                || s.record_open_editor
        }
    };
    if !usable {
        ui.screenshot_folder.output_error = Some(media);
        return;
    }
    ui.screenshot_folder.output_error = None;
    ui.update(|settings| settings.screenshots = s);
}

pub(super) fn set_output_error(ui: &mut Ui, media: Media, on: bool) {
    if on {
        ui.screenshot_folder.output_error = Some(media);
    } else if ui.screenshot_folder.output_error == Some(media) {
        ui.screenshot_folder.output_error = None;
    }
}

pub(super) fn has_output_error(ui: &Ui, media: Media) -> bool {
    ui.screenshot_folder.output_error == Some(media)
}

pub(super) fn output_rows(ui: &Ui, p: Paint, media: Media) -> Vec<El> {
    let s = &ui.settings.screenshots;
    let mut rows = match media {
        Media::Still => vec![
            toggle_row(
                p,
                "screenshot-save-file",
                tr("Save file"),
                None,
                s.save_file,
                |ui| output(ui, Media::Still, |s| s.save_file ^= true),
            ),
            toggle_row(
                p,
                "screenshot-copy-file",
                tr("Copy file"),
                None,
                s.copy_file,
                |ui| output(ui, Media::Still, |s| s.copy_file ^= true),
            ),
            toggle_row(
                p,
                "screenshot-quick-access",
                tr("Show quick access"),
                None,
                s.quick_access,
                |ui| output(ui, Media::Still, |s| s.quick_access ^= true),
            ),
            choice(
                p,
                "screenshot-destination",
                tr("Open automatically"),
                s.destination,
                ScreenshotDestination::ALL.map(|v| (v, v.id(), tr(v.name()))),
                |ui, v| output(ui, Media::Still, |s| s.destination = v),
            ),
        ],
        Media::Movie => vec![
            toggle_row(
                p,
                "record-save-file",
                tr("Save file"),
                None,
                s.record_save_file,
                |ui| output(ui, Media::Movie, |s| s.record_save_file ^= true),
            ),
            toggle_row(
                p,
                "record-copy-file",
                tr("Copy file"),
                None,
                s.record_copy_file,
                |ui| output(ui, Media::Movie, |s| s.record_copy_file ^= true),
            ),
            toggle_row(
                p,
                "record-quick-access",
                tr("Show quick access"),
                None,
                s.record_quick_access,
                |ui| output(ui, Media::Movie, |s| s.record_quick_access ^= true),
            ),
            toggle_row(
                p,
                "record-open-editor",
                tr("Open video editor"),
                None,
                s.record_open_editor,
                |ui| output(ui, Media::Movie, |s| s.record_open_editor ^= true),
            ),
        ],
    };
    if ui.screenshot_folder.output_error == Some(media) {
        rows.push(note(
            "output-error",
            tr("Keep at least one action enabled"),
            p.danger(),
        ));
    }
    rows
}

#[test]
fn editing_a_screenshot_shortcut_keeps_the_following_row_in_place() {
    use crate::rune_ui::settings::{Capture, cancel_capture};

    let mut rt = screenshots_pane_runtime();
    tap(&mut rt, "capture-direct-shortcuts-fold");
    let window = rt.state.settings.screenshots.window_hotkey.clone().unwrap();
    rt.update(|ui, _| ui.settings.screenshots.window_hotkey = None);
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    let bounds = |rt: &rune::Runtime<Ui>| {
        let row = rt.presented("screenshot-window-shortcut").unwrap().0;
        let next = rt.presented("screenshot-screen-shortcut").unwrap().0;
        (row[3], next[1])
    };
    let off = bounds(&rt);
    tap(&mut rt, "screenshot-window-hotkey");
    assert!(matches!(rt.state.capture, Capture::Listening { .. }));
    let listening = bounds(&rt);
    tap(&mut rt, "screenshot-window-hotkey");
    assert!(matches!(rt.state.capture, Capture::Idle));
    let cancelled = bounds(&rt);

    rt.update(|ui, _| {
        ui.settings.screenshots.window_hotkey = Some(window);
        ui.capture = Capture::Saved {
            target: ShortcutTarget::ScreenshotWindow,
            until: None,
        };
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    let saved = bounds(&rt);
    rt.update(|ui, _| cancel_capture(ui));
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    let assigned = bounds(&rt);
    tap(&mut rt, "clear-screenshot-window-shortcut");
    assert!(rt.state.settings.screenshots.window_hotkey.is_none());
    let cleared = bounds(&rt);
    assert_eq!([listening, cancelled, saved, assigned, cleared], [off; 5]);
}
