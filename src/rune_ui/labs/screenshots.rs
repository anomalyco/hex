//! Labs › Screenshots and Screen recording share a folder and quick access
//! corner. Dev builds group the still controls in the Capture pane.

mod actions;
mod audio;
mod history;
mod stills;
mod system;

pub(in crate::rune_ui) use super::recording::apply_chosen_folder;
use super::recording::{folder_controls, options};
use crate::desktop::file_dialog::Pending;
use actions::{Media, choice, corner, output_rows};
use history::history_rows as inner_history_rows;

use std::path::{Path, PathBuf};

use rune::{El, col, row, text};

use super::super::controls::{
    self, ButtonKind, DESCRIPTION, METRICS, Paint, button, clear_shortcut_button, folder_label,
    note, segmented, setting_row, toggle_row, value_button,
};
use super::super::general::keys_button;
use super::super::lists::{self, small_button};
use super::super::{Pane, ShortcutTarget, Ui};

use crate::desktop::i18n::{tr, tr_named};

/// The saves-folder chooser's answer and the last save's, polled from the
/// window: a picked folder is saved as `screenshots.folder` and applied
/// live, and a chooser, folder open, or settings save that fails says why
/// under the row.
#[derive(Default)]
pub(in crate::rune_ui) struct FolderChoice {
    /// The open dialog, while one is.
    pub(super) pending: Option<Pending>,
    shorter_history: Option<u32>,
    clear: history::Clear,
    system: system::State,
    output_error: Option<Media>,
    /// Why the last chooser, folder open, or settings save failed, until
    /// another is tried.
    pub(super) error: Option<String>,
    /// The save error's generation the card last drew, so a save that
    /// failed or worked on its own thread redraws the note.
    seen: u64,
    /// The folder the last Open folder press made and opened, for tests.
    #[cfg(test)]
    pub(in crate::rune_ui) opened: Option<PathBuf>,
}

pub(in crate::rune_ui) fn scene(ui: &mut Ui) {
    *ui = crate::rune_ui::mac_fixture();
    ui.platform.scrawl = Some(crate::rune_ui::platform::ScrawlView::preview());
    ui.settings.labs.screenshots = true;
    ui.settings.labs.new_settings_window = true;
    ui.pane = Pane::Capture;
    ui.captures.view = crate::rune_ui::scrawl::View::Settings;
}

pub(in crate::rune_ui) fn annotate_scene(ui: &mut Ui) {
    scene(ui);
    ui.pane = Pane::Capture;
    ui.captures.view = crate::rune_ui::scrawl::View::Settings;
}

pub(super) fn body(ui: &Ui, p: Paint) -> El {
    if crate::dev_build::is_dev_build() {
        // A row keeps the button its own width, as the card's other controls do.
        return row()
            .key("screenshots-settings-row")
            .items_start()
            .child(small_button(
                p,
                "open-screenshots-settings",
                tr("Open Capture settings"),
                |ui: &mut Ui, tx: &mut rune::Tx| ui.select_pane(Pane::Capture, tx),
            ));
    }
    stable_card(ui, p)
}

pub(in crate::rune_ui) fn shortcut_row(
    ui: &Ui,
    p: Paint,
    key: &str,
    title: &str,
    target: ShortcutTarget,
) -> El {
    actions::shortcut(ui, p, key, title, target)
}

pub(in crate::rune_ui) fn system_rows(ui: &Ui, p: Paint) -> Vec<El> {
    system::rows(ui, p)
}

pub(in crate::rune_ui) fn format_rows(ui: &Ui, p: Paint) -> Vec<El> {
    stills::format_rows(ui, p)
}

pub(in crate::rune_ui) fn picker_window_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let mut rows = stills::capture_rows(ui, p);
    rows.extend(actions::picker_rows(ui, p));
    rows.extend(stills::window_rows(ui, p));
    rows
}

pub(in crate::rune_ui) fn audio_rows(ui: &Ui, p: Paint) -> Vec<El> {
    audio::rows(ui, p)
}

pub(in crate::rune_ui) fn encoding_rows_without_1x(ui: &Ui, p: Paint) -> Vec<El> {
    use crate::app_settings::{MaxResolution, RecordingCodec, RecordingQuality};
    let s = &ui.settings.screenshots;
    let max_resolution = choice(
        p,
        "max-resolution",
        tr("Max resolution"),
        s.max_resolution,
        MaxResolution::ALL.map(|v| (v, v.id(), tr(v.name()))),
        |ui, v| {
            ui.update(|settings| settings.screenshots.max_resolution = v);
        },
    );
    let rates = [tr("30 fps"), tr("60 fps")];
    let rate = usize::from(s.fps() == 60);
    let qualities: Vec<&str> = RecordingQuality::ALL
        .iter()
        .map(|quality| tr(quality.name()))
        .collect();
    let quality = RecordingQuality::ALL
        .iter()
        .position(|quality| *quality == s.quality)
        .unwrap_or(0);
    let codecs = RecordingCodec::ALL.map(RecordingCodec::name);
    let codec = RecordingCodec::ALL
        .iter()
        .position(|codec| *codec == s.record_codec)
        .unwrap_or(0);
    vec![
        max_resolution,
        setting_row(
            p,
            "frame-rate",
            tr("Frame rate"),
            None,
            segmented(
                p,
                "frame-rate",
                tr("Frame rate"),
                &rates,
                rate,
                |ui, index| {
                    ui.update(|settings| {
                        settings.screenshots.frame_rate =
                            crate::app_settings::SCREENSHOT_FRAME_RATES[index];
                    });
                },
            ),
        ),
        setting_row(
            p,
            "codec",
            tr("Codec"),
            None,
            segmented(p, "codec", tr("Codec"), &codecs, codec, |ui, index| {
                let codec = RecordingCodec::ALL[index];
                ui.update(|settings| settings.screenshots.record_codec = codec);
            }),
        ),
        setting_row(
            p,
            "quality",
            tr("Quality"),
            None,
            segmented(
                p,
                "quality",
                tr("Quality"),
                &qualities,
                quality,
                |ui, index| {
                    let quality = RecordingQuality::ALL[index];
                    ui.update(|settings| settings.screenshots.quality = quality);
                },
            ),
        ),
    ]
}

pub(in crate::rune_ui) fn corner_row(ui: &Ui, p: Paint) -> El {
    actions::corner(ui, p)
}

pub(in crate::rune_ui) fn stack_order_row(ui: &Ui, p: Paint) -> El {
    actions::stack_order(ui, p)
}

pub(in crate::rune_ui) fn auto_close_row(ui: &Ui, p: Paint) -> El {
    auto_close(ui, p)
}

pub(in crate::rune_ui) fn confirm_delete_row(ui: &Ui, p: Paint) -> El {
    confirm_delete(ui, p)
}

pub(in crate::rune_ui) fn history_rows(ui: &Ui, p: Paint) -> Vec<El> {
    inner_history_rows(ui, p)
}

pub(in crate::rune_ui) fn toggle_history(ui: &mut Ui) {
    if matches!(ui.screenshot_folder.clear, history::Clear::Busy(_)) {
        return;
    }
    if ui.update(|settings| settings.screenshots.history_enabled ^= true) {
        ui.screenshot_folder.shorter_history = None;
        ui.screenshot_folder.clear = history::Clear::Idle;
    }
}

pub(in crate::rune_ui) fn folder_section_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let folder = ui.settings.screenshots.folder();
    let mut rows = vec![folder_row(p, &folder_label(&folder), folder)];
    if let Some(error) = &ui.screenshot_folder.error {
        rows.push(note("screenshot-folder-error", error, p.danger()));
    } else if let Some((failed, error)) = crate::screenshots::save_error() {
        rows.push(save_error_note(&failed, &error, p));
    }
    rows
}

pub(in crate::rune_ui) fn set_still_output_error(ui: &mut Ui, on: bool) {
    actions::set_output_error(ui, Media::Still, on);
}

pub(in crate::rune_ui) fn output_error_still(ui: &Ui) -> bool {
    actions::has_output_error(ui, Media::Still)
}

pub(in crate::rune_ui) fn set_movie_output_error(ui: &mut Ui, on: bool) {
    actions::set_output_error(ui, Media::Movie, on);
}

pub(in crate::rune_ui) fn output_error_movie(ui: &Ui) -> bool {
    actions::has_output_error(ui, Media::Movie)
}

/// Stable builds keep the existing inline options.
fn stable_card(ui: &Ui, p: Paint) -> El {
    let folder = ui.settings.screenshots.folder();
    let label = folder_label(&folder);
    let open_at = folder;
    let rows = vec![
        fact(
            p,
            "screenshot-shortcut",
            tr("Shortcut"),
            capture_control(ui, p),
        ),
        folder_row_legacy(p, &label, open_at),
    ];
    let mut body = col().key("screenshots").gap(12.0).child(options(p, rows));
    if let Some(error) = &ui.screenshot_folder.error {
        body = body.child(note("screenshot-folder-error", error, p.danger()));
    } else if let Some((failed, error)) = crate::screenshots::save_error() {
        body = body.child(save_error_note(&failed, &error, p));
    }
    if crate::screenshots::system_takes_shortcut() {
        body = body.child(system_shortcut_notice(p, false));
    }
    body
}

pub(in crate::rune_ui) fn capture_control(ui: &Ui, p: Paint) -> El {
    let shortcut = keys_button(ui, p, ShortcutTarget::Screenshot);
    // Another Hex action may have claimed the chord while the Lab was off.
    if ui.settings.labs.screenshots && ui.settings.active_screenshot_hotkey().is_none() {
        row()
            .key("control")
            .gap(8.0)
            .center_y()
            .child(
                text(tr("Already in use"))
                    .key("screenshot-shortcut-conflict")
                    .font(DESCRIPTION)
                    .color(p.danger()),
            )
            .child(shortcut)
    } else {
        shortcut
    }
}

fn save_error_note(failed: &Path, error: &str, p: Paint) -> El {
    let failed = folder_label(failed);
    note(
        "screenshot-save-error",
        &tr_named(
            "Couldn't save to {folder}: {error}",
            &[("folder", failed.as_str()), ("error", error)],
        ),
        p.danger(),
    )
}

pub(in crate::rune_ui) fn system_shortcut_notice(p: Paint, inset: bool) -> El {
    let notice = col()
        .key("system-shortcut")
        .gap(8.0)
        .child(
            text(tr("macOS takes this shortcut first. Turn off its screenshot shortcuts in Keyboard Shortcuts › Screenshots, or choose another"))
                .key("copy")
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap(),
        )
        .child(row().key("actions").child(button(
            p,
            "open-keyboard-settings",
            tr("Open Keyboard Settings"),
            ButtonKind::Secondary,
            |_, _| open_keyboard_settings(),
        )));
    if inset {
        notice.px(METRICS.row_px).py(12.0)
    } else {
        notice
    }
}

pub(in crate::rune_ui) fn text_shortcut(ui: &Ui, p: Paint) -> El {
    let mut control = row().key("control").gap(4.0).center_y();
    if ui.settings.screenshots.text_hotkey.is_some() {
        control = control.child(clear_shortcut_button(
            p,
            "clear-screenshot-text-shortcut",
            |ui: &mut Ui| {
                ui.update(|settings| settings.screenshots.text_hotkey = None);
            },
        ));
    }
    control = control.child(keys_button(ui, p, ShortcutTarget::ScreenshotText));
    let description = if ui.settings.screenshots.text_hotkey.is_some()
        && ui.settings.active_screenshot_text_hotkey().is_none()
    {
        tr("Already in use")
    } else {
        tr("Select an area to copy its text")
    };
    setting_row(
        p,
        "screenshot-text-shortcut",
        tr("Copy text"),
        Some(description),
        control,
    )
    .hover_group()
}

fn folder_row(p: Paint, label: &str, open_at: PathBuf) -> El {
    setting_row(
        p,
        "screenshot-folder",
        tr("Saves to"),
        None,
        folder_controls(p, label, open_at, true),
    )
}

fn folder_row_legacy(p: Paint, label: &str, open_at: PathBuf) -> El {
    fact(
        p,
        "screenshot-folder",
        tr("Saves to"),
        folder_controls(p, label, open_at, true),
    )
}

/// Screenshot auto-close, under Quick access in dev builds: a screenshot
/// card left alone closes by itself, on by default. It writes
/// `screenshots.auto_close`; stable keeps its own Labs card.
fn auto_close(ui: &Ui, p: Paint) -> El {
    toggle_row(
        p,
        "screenshot-auto-close",
        tr("Auto-close screenshot cards"),
        None,
        ui.settings.screenshots.auto_close,
        |ui| {
            ui.update(|settings| {
                settings.screenshots.auto_close = !settings.screenshots.auto_close;
            });
        },
    )
}

/// Screenshot card deletion, under Quick access in dev builds: ask before
/// moving a card's file to Trash (off by default).
fn confirm_delete(ui: &Ui, p: Paint) -> El {
    toggle_row(
        p,
        "screenshot-confirm-delete",
        tr("Confirm before deleting"),
        None,
        ui.settings.screenshots.confirm_delete,
        |ui| {
            ui.update(|settings| settings.screenshots.confirm_delete ^= true);
        },
    )
}

/// The chooser's answer and the last save's, polled from the window: a
/// picked folder is saved and applied live, a cancel changes nothing, a
/// chooser that couldn't open shows why, and a save that failed or worked
/// elsewhere redraws the note. True when the card shows something new.
pub(in crate::rune_ui) fn poll(ui: &mut Ui) -> bool {
    audio::refresh(ui);
    let mut changed = ui.screenshot_folder.clear.poll();
    changed |= system::poll(ui);
    if ui.pane != Pane::Capture || ui.labs_open || ui.settings.screenshots.copy_only {
        ui.screenshot_folder.shorter_history = None;
        if matches!(ui.screenshot_folder.clear, history::Clear::Confirm) {
            ui.screenshot_folder.clear = history::Clear::Idle;
        }
    }
    if let Some(choice) = ui
        .screenshot_folder
        .pending
        .as_ref()
        .and_then(Pending::poll)
    {
        ui.screenshot_folder.pending = None;
        changed |= apply_chosen_folder(ui, choice);
    }
    // A save records or clears its error on its own thread. The poll that
    // draws it has to say something changed: the window's tick alone
    // redraws nothing.
    let generation = crate::screenshots::save_error_generation();
    if generation != ui.screenshot_folder.seen {
        ui.screenshot_folder.seen = generation;
        changed = true;
    }
    changed
}

pub(super) fn recording_card(ui: &Ui, p: Paint, mut rows: Vec<El>) -> El {
    let s = &ui.settings.screenshots;
    if !ui.settings.labs.screenshots && crate::screenshots::system_takes_shortcut() {
        rows.push(system_shortcut_notice(p, true));
    }
    rows.extend(audio::rows(ui, p));
    rows.extend(recording_rows(ui, p));
    let dev = crate::dev_build::is_dev_build();
    let mut after = if dev {
        output_rows(ui, p, Media::Movie)
    } else {
        Vec::new()
    };
    // Stable always saves recordings, even when a dev build saved a different preference.
    if !dev || s.record_save_file {
        let folder = s.folder();
        after.push(setting_row(
            p,
            "record-folder",
            tr("Saves to"),
            None,
            folder_controls(p, &folder_label(&folder), folder, false),
        ));
        if let Some(error) = &ui.screenshot_folder.error {
            after.push(note("screenshot-folder-error", error, p.danger()));
        }
    }
    if !dev {
        rows.extend(after);
        return options(p, rows).key("recording");
    }
    if s.record_quick_access {
        after.push(corner(ui, p));
    }
    col()
        .key("recording")
        .gap(METRICS.label_gap)
        .child(options(p, rows).key("encoding"))
        .child(
            p.section_label(tr("After recording"))
                .key("after-recording"),
        )
        .child(options(p, after).key("delivery"))
}

/// How a recording is made: at one pixel a point, its largest size, its
/// frame rate, its codec, and its quality. Each applies from the next
/// recording.
fn recording_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let one_x = toggle_row(
        p,
        "scale-to-1x",
        tr("Scale Retina to 1x"),
        None,
        ui.settings.screenshots.scale_to_1x,
        toggle_scale_to_1x,
    );
    let mut rows = vec![one_x];
    rows.extend(encoding_rows_without_1x(ui, p));
    rows
}

fn toggle_scale_to_1x(ui: &mut Ui) {
    ui.update(|settings| {
        settings.screenshots.scale_to_1x = !settings.screenshots.scale_to_1x;
    });
}

fn fact(p: Paint, key: &str, label: &str, value: El) -> El {
    if p.rows_v2 {
        return setting_row(p, key, label, None, value);
    }
    row()
        .key(key)
        .gap(8.0)
        .center_y()
        .child(
            text(label)
                .key("label")
                .font(DESCRIPTION)
                .color(p.muted())
                .grow(1.0),
        )
        .child(value)
}

fn open_keyboard_settings() {
    crate::screenshots::system_shortcut::open_settings();
}

#[cfg(test)]
fn screenshots_runtime() -> rune::Runtime<Ui> {
    screenshots_scene("mac-labs-screenshots")
}

#[cfg(test)]
fn screenshots_pane_runtime() -> rune::Runtime<Ui> {
    screenshots_scene("mac-screenshots")
}

#[cfg(test)]
fn screenshots_scene(name: &str) -> rune::Runtime<Ui> {
    use crate::rune_ui::{SCENES, mac_fixture, offscreen, view};

    let mut ui = mac_fixture();
    SCENES.iter().find(|(scene, _)| *scene == name).unwrap().1(&mut ui);
    let fonts =
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let mut rt = offscreen::runtime(ui, view, (980.0, 3200.0), rune::Env::new(true, 2.0), fonts);
    rt.settle_all();
    rt.frame(0.0);
    rt
}

#[cfg(test)]
fn tap(rt: &mut rune::Runtime<Ui>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    // Commit any new rows before settling their layout and hit targets.
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
}

#[test]
fn screenshot_sidebar_follows_the_lab_and_opens_its_settings() {
    use crate::rune_ui::Pane;
    let mut rt = screenshots_runtime();
    assert!(rt.find("nav-history").is_some());
    assert!(rt.find("nav-screenshots").is_none());
    assert!(rt.find("nav-annotate").is_none());
    tap(&mut rt, "nav-capture");
    assert_eq!(rt.state.pane, Pane::Capture);
    assert!(!rt.state.labs_open);
    assert!(rt.find("choose-screenshot-folder").is_some());
    assert!(rt.find("screenshot-shortcut").is_some());
    // macOS keeps the unified Capture settings on screen: no list/settings
    // or History/Screenshots/Annotate tab header above them.
    assert!(rt.find("capture-view").is_none());
    assert!(rt.find("annotate-view").is_none());
    rt.update(|ui, _| {
        ui.settings.capture.enabled = false;
        ui.settings.labs.screenshots = false;
        ui.platform.scrawl = None;
        assert!(crate::rune_ui::leave_hidden_pane(ui));
    });
    rt.frame(0.0);
    assert!(rt.find("nav-capture").is_none());
    assert!(rt.find("nav-annotate").is_none());
    assert_ne!(rt.state.pane, Pane::Capture);
    let _stable = crate::dev_build::pretend_stable();
    let stable = screenshots_runtime();
    assert!(stable.find("nav-capture").is_some());
    assert!(stable.find("nav-screenshots").is_none());
    assert!(stable.find("nav-annotate").is_none());
}

/// The still-image options and grouped pane live in dev builds only: the
/// Labs card gives way to a button that opens the pane, while a stable build
/// keeps the card's rows and the pane's old settings. The controls write the
/// saved choices.
#[test]
fn still_settings_are_on_the_dev_pane_only_and_write_their_choices() {
    use crate::app_settings::ScreenshotFormat;

    let labs = screenshots_runtime();
    assert!(
        labs.find("screenshot-format").is_none(),
        "the dev Labs card has no inline still controls"
    );
    assert!(labs.find("open-screenshots-settings").is_some());
    assert!(labs.find("choose-screenshot-folder").is_none());

    let mut rt = screenshots_pane_runtime();
    for key in [
        "shortcuts",
        "screenshots",
        "after-capture",
        "annotate",
        "screenshot-shortcut",
        "screenshot-text-shortcut",
        "screenshot-format",
        "capture-picker-window-fold",
        "matrix-still-save",
        "matrix-still-copy",
        "matrix-still-quick-access",
        "screenshot-history-enabled",
        "matrix-still-1x",
        "screenshot-folder",
        "screenshot-corner",
        "screenshot-stack-order",
        "screenshot-auto-close",
        "screenshot-confirm-delete",
        "capture-enabled",
    ] {
        assert!(rt.find(key).is_some(), "{key} on the pane");
    }
    assert!(
        rt.find("screenshot-jpeg-quality").is_none(),
        "quality waits for JPEG"
    );

    tap(&mut rt, "screenshot-format-control/segment1");
    assert_eq!(rt.state.settings.screenshots.format, ScreenshotFormat::Jpeg);
    assert!(rt.find("screenshot-jpeg-quality").is_some());
    tap(&mut rt, "screenshot-format-control/segment0");
    assert_eq!(rt.state.settings.screenshots.format, ScreenshotFormat::Png);
    assert!(rt.find("screenshot-jpeg-quality").is_none());

    tap(&mut rt, "matrix-still-1x");
    assert!(rt.state.settings.screenshots.image_1x);
    tap(&mut rt, "capture-picker-window-fold");
    for key in [
        "screenshot-timer",
        "screenshot-freeze-screen",
        "screenshot-toolbar",
        "screenshot-cursor-info",
        "screenshot-hide-desktop-icons",
        "screenshot-window-background",
        "screenshot-window-padding",
        "screenshot-window-shadow",
    ] {
        assert!(rt.find(key).is_some(), "{key} in the picker fold");
    }
    tap(&mut rt, "screenshot-window-wallpaper");
    assert!(rt.state.settings.screenshots.window_wallpaper);
    tap(&mut rt, "screenshot-window-transparent");
    assert!(!rt.state.settings.screenshots.window_wallpaper);

    assert!(rt.state.settings.screenshots.freeze_screen);
    tap(&mut rt, "screenshot-freeze-screen");
    assert!(!rt.state.settings.screenshots.freeze_screen);
    tap(&mut rt, "screenshot-window-shadow");
    assert!(rt.state.settings.screenshots.window_shadow);
}

/// The After capture matrix owns still delivery: turning off quick access
/// hides the corner and auto-close rows, turning off save hides the folder,
/// and removing the last usable action is refused until one is turned back on.
#[test]
fn screenshot_after_capture_matrix_hides_its_footer_rows_and_keeps_one_action() {
    let mut rt = screenshots_pane_runtime();
    assert!(rt.find("screenshot-folder").is_some());
    assert!(rt.find("screenshot-stack-order").is_some());
    assert!(rt.find("screenshot-auto-close").is_some());
    assert!(rt.find("screenshot-confirm-delete").is_some());

    tap(&mut rt, "matrix-still-quick-access");
    assert!(!rt.state.settings.screenshots.quick_access);
    assert!(rt.find("screenshot-auto-close").is_none());
    assert!(rt.find("screenshot-confirm-delete").is_none());
    assert!(rt.find("screenshot-corner").is_none());
    assert!(rt.find("screenshot-stack-order").is_none());
    assert!(rt.find("screenshot-folder").is_some());

    tap(&mut rt, "matrix-still-save");
    assert!(!rt.state.settings.screenshots.save_file);
    assert!(rt.find("screenshot-folder").is_none());
    assert!(rt.find("choose-screenshot-folder").is_none());
    assert!(rt.find("output-error").is_none());

    tap(&mut rt, "matrix-still-copy");
    assert!(rt.state.settings.screenshots.copy_file);
    assert!(rt.find("output-error").is_some());

    tap(&mut rt, "matrix-still-save");
    assert!(rt.state.settings.screenshots.save_file);
    assert!(rt.find("output-error").is_none());
    assert!(rt.find("screenshot-folder").is_some());
    tap(&mut rt, "matrix-still-quick-access");
    assert!(rt.state.settings.screenshots.quick_access);
    assert!(rt.find("screenshot-auto-close").is_some());
    assert!(rt.find("screenshot-confirm-delete").is_some());
}

#[test]
fn screenshot_shortcut_conflict_is_visible_until_the_chord_is_free() {
    let mut rt = screenshots_pane_runtime();
    let original = rt.state.settings.capture.hotkey.clone();
    rt.update(|ui, _| {
        ui.settings.capture.enabled = true;
        ui.settings.capture.hotkey = ui.settings.screenshots.hotkey.clone();
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.find("screenshot-shortcut-conflict").is_some());

    rt.update(|ui, _| ui.settings.capture.hotkey = original);
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.find("screenshot-shortcut-conflict").is_none());
    assert!(rt.find("screenshot-shortcut").is_some());
}

#[test]
fn screenshot_settings_rows_toggle_from_the_label_without_icons() {
    let mut rt = screenshots_pane_runtime();
    rt.update(|ui, _| {
        ui.settings.labs.new_settings_window = true;
        ui.settings.labs.new_settings_window_icons = crate::app_settings::SettingsRowsIcons::None;
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    let (x, y) = rt.find("screenshot-auto-close/copy/label").unwrap();
    let before = rt.state.settings.screenshots.auto_close;
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_ne!(rt.state.settings.screenshots.auto_close, before);
}

/// The dev Labs card shows only a button that opens the Screenshots pane;
/// the pane's auto-close switch, on by default, writes
/// `screenshots.auto_close`, and a stable build keeps its old card rows and
/// separate companion cards.
#[test]
fn dev_lab_opens_the_screenshots_pane_and_auto_close_lives_there() {
    use crate::labs::Group;
    use crate::rune_ui::Pane;
    use crate::rune_ui::deep_link;

    let mut dev = screenshots_runtime();
    assert!(dev.find("lab-card-screenshots").is_some());
    assert!(
        dev.find("lab-card-screenshot-auto-close").is_none(),
        "auto-close folds into Screenshots in dev"
    );
    assert!(
        dev.find("lab-card-unified-capture").is_none(),
        "unified capture folds into Screenshots in dev"
    );
    assert!(dev.find("screenshot-auto-close").is_none());
    assert!(dev.find("choose-screenshot-folder").is_none());
    assert!(dev.find("screenshot-shortcut").is_none());
    assert!(dev.find("open-screenshots-settings").is_some());

    tap(&mut dev, "open-screenshots-settings");
    assert_eq!(dev.state.pane, Pane::Capture);
    assert!(!dev.state.labs_open);
    assert!(dev.state.settings.screenshots.auto_close, "on by default");
    tap(&mut dev, "screenshot-auto-close/copy/label");
    assert!(
        !dev.state.settings.screenshots.auto_close,
        "the switch writes screenshots.auto_close"
    );
    assert!(
        !dev.state.settings.labs.screenshot_auto_close,
        "the stable lab's switch is untouched"
    );

    // A link made before the cards were folded still lands on their owner.
    for name in ["screenshot-auto-close", "unified-capture"] {
        let link = deep_link::parse(&format!("hex://labs/{name}"), "hex")
            .unwrap()
            .unwrap();
        dev.update(|ui, tx| deep_link::open(ui, link, tx));
        assert_eq!(
            dev.state.lab_store.flash.map(|(id, _)| id),
            Some("screenshots"),
            "the old {name} link lands on the Screenshots card"
        );
    }
    assert_eq!(dev.state.lab_store.group, Some(Group::Annotate));

    let _stable = crate::dev_build::pretend_stable();
    let stable = screenshots_runtime();
    assert!(stable.find("lab-card-screenshots").is_some());
    assert!(stable.find("lab-card-screenshot-auto-close").is_some());
    assert!(stable.find("lab-card-unified-capture").is_some());
    assert!(
        stable.find("open-screenshots-settings").is_none(),
        "stable keeps its inline card rows"
    );
    assert!(stable.find("choose-screenshot-folder").is_some());
    assert!(stable.find("screenshot-hotkey").is_some());
    assert!(stable.find("screenshot-area-shortcut").is_none());
    assert!(stable.find("macos-screenshot-shortcuts").is_none());
    assert!(
        stable.find("screenshot-auto-close").is_none(),
        "stable keeps the auto-close setting on its own card"
    );
}

#[cfg(test)]
fn pick(rt: &mut rune::Runtime<Ui>, key: &str, id: &str) {
    tap(rt, key);
    rt.resolve_popup(Some(id)).unwrap();
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
}

#[test]
fn fresh_capture_shortcuts_show_their_numbered_keycaps() {
    let mut rt = screenshots_pane_runtime();
    assert_capture_keys(&rt, "screenshot-hotkey", "1");
    assert_capture_keys(&rt, "screenshot-text-hotkey", "3");
    tap(&mut rt, "capture-direct-shortcuts-fold");
    for (key, digit) in [
        ("screenshot-area-hotkey", "2"),
        ("screenshot-window-hotkey", "4"),
        ("screenshot-screen-hotkey", "5"),
        ("screenshot-history-hotkey", "6"),
    ] {
        assert_capture_keys(&rt, key, digit);
    }
}

#[cfg(test)]
fn assert_capture_keys(rt: &rune::Runtime<Ui>, key: &str, digit: &str) {
    let caps: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| e.path.split('/').any(|part| part == key))
        .filter_map(|e| e.text)
        .collect();
    assert_eq!(caps, ["⌃", "⌥", "⌘", digit], "{key}");
}

#[test]
fn capture_area_is_optional_and_independent_of_the_toolbar() {
    use crate::app_settings::HotkeyKey;
    use crate::rune_ui::{accessibility_tests::node, settings};

    let mut rt = screenshots_pane_runtime();
    tap(&mut rt, "capture-direct-shortcuts-fold");
    let toolbar = rt.state.settings.screenshots.hotkey.clone();
    let window = rt.state.settings.screenshots.window_hotkey.clone().unwrap();
    let target = ShortcutTarget::ScreenshotArea;
    let clear = "clear-screenshot-area-shortcut";
    assert_eq!(
        node(&rt, "screenshot-shortcut")["name"],
        tr("Open capture toolbar")
    );
    assert_eq!(
        node(&rt, "screenshot-area-shortcut")["name"],
        tr("Capture area")
    );
    let y = |key: &str| rt.presented(key).unwrap().0[1];
    assert!(y("screenshot-shortcut") < y("screenshot-area-shortcut"));
    assert!(y("screenshot-area-shortcut") < y("screenshot-window-shortcut"));
    assert!(rt.state.settings.active_screenshot_area_hotkey().is_some());
    assert_eq!(node(&rt, clear)["name"], tr("Clear shortcut"));
    tap(&mut rt, clear);
    assert!(rt.state.settings.screenshots.area_hotkey.is_none());
    assert!(rt.find("screenshot-area-hotkey/content/face/off").is_some());
    assert!(rt.find(clear).is_none());
    assert!(settings::can_turn_off(target));
    tap(&mut rt, "screenshot-hotkey");
    assert!(matches!(
        rt.state.capture,
        settings::Capture::Listening {
            target: ShortcutTarget::Screenshot,
            ..
        }
    ));
    tap(&mut rt, "screenshot-area-hotkey");
    assert!(matches!(
        rt.state.capture,
        settings::Capture::Listening {
            target: ShortcutTarget::ScreenshotArea,
            ..
        }
    ));
    assert_eq!(
        settings::validate(&rt.state.settings, target, &toolbar),
        Err(tr("Already in use"))
    );
    assert_eq!(
        settings::validate(&rt.state.settings, target, &window),
        Err(tr("Already in use"))
    );
    let mut area = toolbar.clone();
    area.key = Some(HotkeyKey {
        code: 28,
        label: "8".into(),
    });
    rt.update(|ui, _| settings::restore_default(ui, target, area.clone()));
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert_eq!(
        rt.state.settings.active_screenshot_area_hotkey(),
        Some(&area)
    );
    assert_eq!(node(&rt, clear)["name"], tr("Clear shortcut"));
    tap(&mut rt, clear);
    assert!(rt.state.settings.screenshots.area_hotkey.is_none());
    assert!(rt.state.settings.active_screenshot_area_hotkey().is_none());
    assert!(rt.find(clear).is_none());
    assert_eq!(rt.state.settings.screenshots.hotkey, toolbar);
    assert_eq!(
        rt.state.settings.active_screenshot_window_hotkey(),
        Some(&window)
    );
}

#[test]
fn screenshot_outputs_and_picker_preferences_are_independent() {
    use crate::app_settings::{
        ScreenshotCorner, ScreenshotDestination, ScreenshotStackOrder, ScreenshotToolbar,
    };
    let mut rt = screenshots_pane_runtime();
    tap(&mut rt, "capture-direct-shortcuts-fold");
    for key in [
        "screenshot-window-shortcut",
        "screenshot-screen-shortcut",
        "screenshot-history-shortcut",
    ] {
        assert!(rt.find(key).is_some(), "{key}");
    }
    tap(&mut rt, "capture-picker-window-fold");
    tap(&mut rt, "screenshot-cursor-info");
    tap(&mut rt, "screenshot-hide-desktop-icons");
    assert!(!rt.state.settings.screenshots.confirm_delete);
    tap(&mut rt, "screenshot-confirm-delete");
    assert!(rt.state.settings.screenshots.confirm_delete);
    pick(
        &mut rt,
        "screenshot-toolbar-control",
        ScreenshotToolbar::None.id(),
    );
    pick(
        &mut rt,
        "screenshot-corner-control",
        ScreenshotCorner::TopRight.id(),
    );
    pick(
        &mut rt,
        "screenshot-stack-order-control",
        ScreenshotStackOrder::OldestFirst.id(),
    );
    let s = &rt.state.settings.screenshots;
    assert!(s.cursor_info && s.hide_desktop_icons);
    assert_eq!(s.toolbar_position, ScreenshotToolbar::None);
    assert_eq!(s.stack_corner, ScreenshotCorner::TopRight);
    assert_eq!(s.stack_order, ScreenshotStackOrder::OldestFirst);
    tap(&mut rt, "matrix-still-save");
    assert!(rt.find("screenshot-folder").is_none());
    tap(&mut rt, "matrix-still-copy");
    tap(&mut rt, "matrix-still-quick-access");
    assert!(rt.state.settings.screenshots.quick_access);
    assert!(rt.find("output-error").is_some());
    tap(&mut rt, "matrix-still-pin");
    tap(&mut rt, "matrix-still-quick-access");
    assert!(rt.find("output-error").is_none());
    assert!(rt.find("screenshot-corner").is_none());
    assert!(rt.find("screenshot-stack-order").is_none());
    assert_eq!(
        rt.state.settings.screenshots.destination,
        ScreenshotDestination::Pin
    );
    tap(&mut rt, "matrix-still-pin");
    assert_eq!(
        rt.state.settings.screenshots.destination,
        ScreenshotDestination::Pin
    );
    assert!(rt.find("output-error").is_some());
    assert!(!rt.state.settings.screenshots.save_file);
    assert!(rt.state.settings.screenshots.record_save_file);
}

#[test]
fn history_is_opt_in_and_shorter_retention_requires_confirmation() {
    let mut rt = screenshots_pane_runtime();
    assert!(rt.find("screenshot-history-days").is_none());
    tap(&mut rt, "screenshot-history-enabled");
    assert!(rt.state.settings.screenshots.history_enabled);
    assert_eq!(rt.state.settings.screenshots.history_days, 7);
    pick(&mut rt, "screenshot-history-days-control", "1");
    tap(&mut rt, "cancel-history-days");
    assert_eq!(rt.state.settings.screenshots.history_days, 7);
    pick(&mut rt, "screenshot-history-days-control", "3");
    assert_eq!(rt.state.settings.screenshots.history_days, 7);
    tap(&mut rt, "confirm-history-days");
    assert_eq!(rt.state.settings.screenshots.history_days, 3);
    pick(&mut rt, "screenshot-history-days-control", "30");
    assert_eq!(rt.state.settings.screenshots.history_days, 30);
    tap(&mut rt, "screenshot-history-enabled");
    assert!(!rt.state.settings.screenshots.history_enabled);
    tap(&mut rt, "clear-screenshot-history");
    tap(&mut rt, "cancel-clear-history");
    assert!(rt.find("history-cleared").is_none());
    tap(&mut rt, "clear-screenshot-history");
    tap(&mut rt, "confirm-clear-history");
    assert!(rt.find("history-cleared").is_some());
}

#[test]
fn recording_card_works_without_screenshots_or_annotate() {
    let mut rt = screenshots_runtime();
    rt.update(|ui, _| {
        ui.settings.labs.screenshots = false;
        ui.settings.capture.enabled = false;
        ui.lab_store.group = Some(crate::labs::Feature::ScreenRecording.group());
    });
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.find("screenshot-record-shortcut").is_none());
    tap(&mut rt, "lab-screen-recording");
    assert!(rt.state.settings.labs.screen_recording);
    assert!(rt.find("open-recording-settings").is_some());
    tap(&mut rt, "open-recording-settings");
    assert_eq!(rt.state.pane, Pane::Capture);
    assert!(!rt.state.labs_open);
    assert_capture_keys(&rt, "screenshot-record-hotkey", "7");
    for key in [
        "toggle-screen-recording",
        "screenshot-record-shortcut",
        "max-resolution",
        "frame-rate",
        "codec",
        "quality",
        "choose-screenshot-folder",
        "screenshot-corner",
    ] {
        assert!(rt.find(key).is_some(), "{key}");
    }
    let replay = rt.state.settings.labs.annotate_replay;
    let saves = rt.state.saved;
    tap(&mut rt, "clear-screenshot-record-shortcut");
    assert_eq!(rt.state.settings.labs.annotate_replay, replay);
    assert_eq!(rt.state.saved, saves + 1);
    assert!(rt.state.settings.screenshots.record_hotkey.is_none());
    assert!(rt.find("clear-screenshot-record-shortcut").is_none());
    tap(&mut rt, "matrix-rec-save");
    tap(&mut rt, "matrix-rec-quick-access");
    assert!(rt.state.settings.screenshots.record_quick_access);
    assert!(rt.find("output-error").is_some());
    tap(&mut rt, "matrix-rec-editor");
    tap(&mut rt, "matrix-rec-quick-access");
    tap(&mut rt, "matrix-rec-copy");
    let s = &rt.state.settings.screenshots;
    assert!(!s.record_quick_access && !s.record_save_file);
    assert!(s.record_open_editor && s.record_copy_file);
    assert!(s.quick_access && s.save_file);
    assert!(!rt.state.settings.labs.screenshots && !rt.state.settings.capture.enabled);
    rt.update(|ui, _| {
        crate::labs::Feature::ScreenRecording.set(&mut ui.settings, false);
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(!rt.state.settings.labs.screen_recording);
    assert!(rt.find("toggle-screen-recording").is_none());
}

#[test]
fn a_saved_record_shortcut_works_and_clears_with_annotate_and_screenshots_off() {
    let mut rt = screenshots_scene("mac-labs");
    rt.update(|ui, _| {
        ui.settings.labs.screenshots = false;
        ui.settings.capture.enabled = false;
        ui.settings.labs.screen_recording = true;
        // The disabled Screenshots Lab must release its area chord.
        ui.settings.screenshots.record_hotkey = ui.settings.screenshots.area_hotkey.clone();
        ui.lab_store.group = Some(crate::labs::Feature::ScreenRecording.group());
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.find("needs-annotate").is_none());
    assert!(rt.find("open-recording-settings").is_some());
    tap(&mut rt, "open-recording-settings");
    assert_eq!(rt.state.pane, Pane::Capture);
    assert!(!rt.state.labs_open);
    assert!(rt.find("screenshot-record-shortcut").is_some());
    assert!(rt.find("screenshot-shortcut").is_none());
    assert!(
        rt.state
            .settings
            .active_screenshot_record_hotkey()
            .is_some()
    );
    assert!(
        rt.find("clear-screenshot-record-shortcut").is_some(),
        "the key it holds stays visible and can be freed"
    );
    tap(&mut rt, "clear-screenshot-record-shortcut");
    assert_eq!(rt.state.settings.screenshots.record_hotkey, None);
    assert!(
        rt.state
            .settings
            .active_screenshot_record_hotkey()
            .is_none()
    );
    assert!(rt.find("clear-screenshot-record-shortcut").is_none());
    assert!(rt.find("screenshot-record-shortcut").is_some());

    let defaults = &rt.state.settings.screenshots;
    assert!(defaults.record_save_file && defaults.record_quick_access);
    assert!(!defaults.record_copy_file && !defaults.record_open_editor);
    assert!(rt.find("choose-screenshot-folder").is_some());
    tap(&mut rt, "matrix-rec-copy");
    tap(&mut rt, "matrix-rec-save");
    assert!(rt.find("choose-screenshot-folder").is_none());
    tap(&mut rt, "matrix-rec-editor");
    tap(&mut rt, "matrix-rec-quick-access");
    assert!(rt.find("screenshot-corner").is_none());
    let settings = &rt.state.settings;
    let shots = &settings.screenshots;
    assert!(shots.record_copy_file && shots.record_open_editor);
    assert!(!shots.record_save_file && !shots.record_quick_access);
    assert!(shots.save_file && shots.quick_access);
    assert!(settings.labs.screen_recording);
    assert!(!settings.labs.screenshots && !settings.capture.enabled);

    rt.update(|ui, _| {
        crate::labs::Feature::ScreenRecording.set(&mut ui.settings, false);
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(!rt.state.settings.labs.screen_recording);
    assert!(rt.find("screenshot-record-shortcut").is_none());
    rt.update(|ui, _| {
        crate::labs::Feature::ScreenRecording.set(&mut ui.settings, true);
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.state.settings.labs.screen_recording);
    assert!(rt.find("screenshot-record-shortcut").is_some());
    assert!(rt.find("clear-screenshot-record-shortcut").is_none());
    assert!(rt.state.settings.screenshots.record_hotkey.is_none());
}

#[test]
fn clear_shortcut_sits_left_of_keycaps_and_shows_on_row_hover() {
    let mut rt = screenshots_pane_runtime();
    tap(&mut rt, "capture-direct-shortcuts-fold");
    let clear_key = "clear-screenshot-area-shortcut";
    let clear = rt.presented(clear_key).unwrap().0;
    let area_keys = rt.presented("screenshot-area-hotkey").unwrap().0;
    let toolbar_keys = rt.presented("screenshot-hotkey").unwrap().0;
    assert!(
        clear[0] + clear[2] <= area_keys[0],
        "clear button sits to the left of the shortcut keycaps: {clear:?} vs {area_keys:?}"
    );
    assert!(
        ((area_keys[0] + area_keys[2]) - (toolbar_keys[0] + toolbar_keys[2])).abs() < 0.5,
        "shortcut keycaps align on the same right edge with or without Clear: {area_keys:?} vs {toolbar_keys:?}"
    );
    let opacity = |rt: &rune::Runtime<Ui>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(clear_key))
            .unwrap()
            .opacity
    };
    assert_eq!(opacity(&rt), 0.0, "hidden at rest");
    let (rx, ry) = rt.find("screenshot-area-shortcut/copy/label").unwrap();
    rt.pointer_move(rx, ry);
    rt.frame(1.0 / 60.0);
    assert_eq!(opacity(&rt), 1.0, "shown when hovering the row");
    tap(&mut rt, clear_key);
    assert!(rt.state.settings.screenshots.area_hotkey.is_none());
    assert!(rt.find(clear_key).is_none());
}
