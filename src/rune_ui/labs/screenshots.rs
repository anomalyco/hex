//! Labs › Screenshots and Screen recording share a folder and quick access
//! corner. Dev builds group the still controls in the Capture pane.

mod actions;
mod audio;
mod history;
mod stills;

use actions::{Media, choice, corner, output_rows, picker_rows, shortcut};
use history::history_rows;

use std::path::{Path, PathBuf};

use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};

use super::super::controls::{
    self, ButtonKind, DESCRIPTION, METRICS, Paint, PushSize, button, folder_label, icon_button,
    note, segmented, setting_row, stack, toggle_row, value_button,
};
use super::super::general::keys_button;
use super::super::lists::{self, small_button};
use super::super::{Pane, ShortcutTarget, Ui};
use crate::desktop::file_dialog::{Choice, Dialog, Pending, Target};
use crate::desktop::i18n::{tr, tr_named};

/// The saves-folder chooser's answer and the last save's, polled from the
/// window: a picked folder is saved as `screenshots.folder` and applied
/// live, and a chooser, folder open, or settings save that fails says why
/// under the row.
#[derive(Default)]
pub(in crate::rune_ui) struct FolderChoice {
    /// The open dialog, while one is.
    pending: Option<Pending>,
    shorter_history: Option<u32>,
    clear: history::Clear,
    output_error: Option<Media>,
    /// Why the last chooser, folder open, or settings save failed, until
    /// another is tried.
    error: Option<String>,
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
    ui.pane = crate::rune_ui::Pane::Screenshots;
}

pub(in crate::rune_ui) fn annotate_scene(ui: &mut Ui) {
    scene(ui);
    ui.pane = Pane::Annotate;
    ui.captures.view = crate::rune_ui::scrawl::View::Settings;
}

pub(in crate::rune_ui) fn pane(ui: &Ui, p: Paint) -> El {
    crate::rune_ui::settings_body(p, "screenshots-scroll", dev_page(ui, p))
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
                tr("Open Screenshots settings"),
                |ui: &mut Ui, tx: &mut rune::Tx| ui.select_pane(Pane::Screenshots, tx),
            ));
    }
    stable_card(ui, p)
}

/// The grouped still controls are exclusive to dev builds.
fn dev_page(ui: &Ui, p: Paint) -> El {
    let mut shortcuts = vec![
        setting_row(
            p,
            "screenshot-shortcut",
            tr("Screenshot"),
            None,
            capture_control(ui, p),
        ),
        shortcut(
            ui,
            p,
            "screenshot-window-shortcut",
            tr("Capture window"),
            ShortcutTarget::ScreenshotWindow,
        ),
        shortcut(
            ui,
            p,
            "screenshot-screen-shortcut",
            tr("Capture full screen"),
            ShortcutTarget::ScreenshotScreen,
        ),
        shortcut(
            ui,
            p,
            "screenshot-history-shortcut",
            tr("Show screenshot history"),
            ShortcutTarget::ScreenshotHistory,
        ),
        text_shortcut(ui, p),
    ];
    if crate::screenshots::system_takes_shortcut() {
        shortcuts.push(system_shortcut_notice(p, true));
    }
    let mut capture = stills::capture_rows(ui, p);
    capture.extend(picker_rows(ui, p));
    let mut page = controls::page(p, "screenshots")
        .child(controls::section(
            p,
            "shortcuts",
            tr("Shortcuts"),
            shortcuts,
        ))
        .child(controls::section(p, "capture", tr("Capture"), capture))
        .child(controls::section(
            p,
            "after-capture",
            tr("After capture"),
            after_capture_rows(ui, p),
        ));
    if !ui.settings.screenshots.copy_only {
        if ui.settings.screenshots.quick_access {
            page = page.child(controls::section(
                p,
                "quick-access",
                tr("Quick access"),
                vec![corner(ui, p), auto_close(ui, p)],
            ));
        }
        page = page.child(controls::section(
            p,
            "screenshot-history",
            tr("History"),
            history_rows(ui, p),
        ));
    }
    page.child(controls::section(
        p,
        "image",
        tr("Image"),
        stills::image_rows(ui, p),
    ))
    .child(controls::section(
        p,
        "window-screenshots",
        tr("Window screenshots"),
        stills::window_rows(ui, p),
    ))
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

fn capture_control(ui: &Ui, p: Paint) -> El {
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

fn after_capture_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let copy_only = ui.settings.screenshots.copy_only;
    let description = copy_only.then(|| tr("No file, History, or card"));
    let mut rows = vec![toggle_row(
        p,
        "screenshot-copy-only",
        tr("Copy only"),
        description,
        copy_only,
        |ui| {
            ui.update(|settings| {
                settings.screenshots.copy_only = !settings.screenshots.copy_only;
            });
        },
    )];
    if copy_only {
        return rows;
    }
    rows.extend(output_rows(ui, p, Media::Still));
    if ui.settings.screenshots.save_file {
        let folder = ui.settings.screenshots.folder();
        rows.push(folder_row(p, &folder_label(&folder), folder));
    }
    if let Some(error) = &ui.screenshot_folder.error {
        rows.push(note("screenshot-folder-error", error, p.danger()));
    } else if let Some((failed, error)) = crate::screenshots::save_error() {
        // The folder the save meant, which the setting may have left since.
        rows.push(save_error_note(&failed, &error, p));
    }

    rows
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

fn system_shortcut_notice(p: Paint, inset: bool) -> El {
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

fn text_shortcut(ui: &Ui, p: Paint) -> El {
    let mut control = row().key("control").gap(4.0).center_y().child(keys_button(
        ui,
        p,
        ShortcutTarget::ScreenshotText,
    ));
    if ui.settings.screenshots.text_hotkey.is_some() {
        control = control.child(icon_button(
            p,
            "clear-screenshot-text-shortcut",
            &rune_theme_opencode::icons::TRASH,
            tr("Clear shortcut"),
            |ui: &mut Ui| {
                ui.update(|settings| settings.screenshots.text_hotkey = None);
            },
        ));
    }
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
}

fn folder_controls(p: Paint, label: &str, open_at: PathBuf, media: Media) -> El {
    let shown = label.to_owned();
    let chooser = Button::new(label)
        .variant(ButtonVariant::Neutral)
        .label_with(move |font, ink| {
            text(shown)
                .key("label")
                .font(font)
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0)
        })
        .on_press(|ui: &mut Ui| choose_folder(ui))
        .build_push(p.k)
        .key(if media == Media::Still {
            "choose-screenshot-folder"
        } else {
            "choose-recording-folder"
        })
        .shrink()
        .min_w(0.0);
    let open = IconButton::new(&rune_theme_opencode::icons::FOLDER)
        .variant(IconButtonVariant::Neutral)
        .control_size(ControlSize::Large)
        .help(tr("Open folder"))
        .on_press(move |ui: &mut Ui| open_folder(ui, &open_at))
        .build(p.k)
        .key(if media == Media::Still {
            "open-screenshot-folder"
        } else {
            "open-recording-folder"
        });
    row()
        .key("controls")
        .min_w(0.0)
        .shrink()
        .gap(4.0)
        .center_y()
        .child(chooser)
        .child(open)
}

fn folder_row(p: Paint, label: &str, open_at: PathBuf) -> El {
    setting_row(
        p,
        "screenshot-folder",
        tr("Saves to"),
        None,
        folder_controls(p, label, open_at, Media::Still),
    )
}

fn folder_row_legacy(p: Paint, label: &str, open_at: PathBuf) -> El {
    fact(
        p,
        "screenshot-folder",
        tr("Saves to"),
        folder_controls(p, label, open_at, Media::Still),
    )
}

/// Screenshot auto-close, under Quick access in dev builds: a screenshot
/// card left alone closes by itself, as macOS's own thumbnail does. It reads
/// and writes the same saved preference the standalone stable card did.
fn auto_close(ui: &Ui, p: Paint) -> El {
    toggle_row(
        p,
        "screenshot-auto-close",
        tr("Auto-close screenshot cards"),
        None,
        ui.settings.labs.screenshot_auto_close,
        |ui| {
            ui.update(|settings| {
                settings.labs.screenshot_auto_close = !settings.labs.screenshot_auto_close;
            });
        },
    )
}

/// The saves-folder chooser, one at a time, starting where shots go now (or
/// its parent folder before the default `Pictures/Hex` folder has been made).
fn choose_folder(ui: &mut Ui) {
    if ui.screenshot_folder.pending.is_some() {
        return;
    }
    ui.screenshot_folder.error = None;
    let waker = ui.modes.waker.clone();
    let wake = move || {
        if let Some(waker) = &waker {
            waker();
        }
    };
    let folder = ui.settings.screenshots.folder();
    let directory = if folder.is_dir() {
        Some(folder)
    } else {
        folder.parent().map(Path::to_path_buf)
    };
    ui.screenshot_folder.pending = Some(crate::desktop::file_dialog::open(
        Dialog {
            title: tr("Screenshots folder").into(),
            target: Target::Folder,
            directory,
        },
        wake,
    ));
}

/// The chooser's answer and the last save's, polled from the window: a
/// picked folder is saved and applied live, a cancel changes nothing, a
/// chooser that couldn't open shows why, and a save that failed or worked
/// elsewhere redraws the note. True when the card shows something new.
pub(in crate::rune_ui) fn poll(ui: &mut Ui) -> bool {
    audio::refresh(ui);
    let mut changed = ui.screenshot_folder.clear.poll();
    if ui.pane != Pane::Screenshots || ui.labs_open || ui.settings.screenshots.copy_only {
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
        changed = apply_chosen_folder(ui, choice);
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

/// What a chooser's answer does to the card and its settings: a pick
/// redraws the card either way, while only a saved pick clears the last
/// save's note; a refused settings save reads as the card's danger note.
pub(in crate::rune_ui) fn apply_chosen_folder(ui: &mut Ui, choice: Choice) -> bool {
    match choice {
        Ok(Some(folder)) => {
            if ui.update(|settings| settings.screenshots.folder = Some(folder)) {
                ui.screenshot_folder.error = None;
                // A save that failed into the old folder doesn't speak for
                // the new one.
                crate::screenshots::clear_save_error();
            } else {
                ui.screenshot_folder.error = ui.error.clone();
            }
            true
        }
        Ok(None) => false,
        Err(error) => {
            ui.screenshot_folder.error = Some(error);
            true
        }
    }
}

/// Opens the saves folder in Finder, making it first as a save would; a
/// failure reads on the card, as Meetings' and Annotate's folders' do.
fn open_folder(ui: &mut Ui, folder: &Path) {
    match std::fs::create_dir_all(folder) {
        Ok(()) => {
            #[cfg(test)]
            {
                ui.screenshot_folder.opened = Some(folder.to_path_buf());
            }
            if ui.live() {
                crate::meeting::open_folder(folder);
            }
            ui.screenshot_folder.error = None;
        }
        Err(error) => {
            tracing::warn!(%error, folder = %folder.display(), "could not make the screenshots folder");
            ui.screenshot_folder.error = Some(error.to_string());
        }
    }
}

/// Both the sidebar and Labs search lead to the independent recording card.
pub(super) fn recording_terms(mut terms: String) -> String {
    let mut add = |term: &str| {
        terms.push(' ');
        terms.push_str(term);
    };
    add(
        "record screen recording shortcut hotkey keybind video movie frame rate fps codec quality resolution scale retina folder microphone mic input computer system audio sound",
    );
    for term in [
        tr("Record screen"),
        tr("Microphone"),
        tr("Same as dictation"),
        tr("Record computer audio"),
        tr("Screen & System Audio Recording"),
        tr("Scale Retina to 1x"),
        tr("Max resolution"),
        tr("Frame rate"),
        tr("Codec"),
        tr("Quality"),
        tr("Saves to"),
    ] {
        add(term);
    }
    if crate::dev_build::is_dev_build() {
        add("save file copy clipboard quick access corner editor");
        for term in [
            tr("After recording"),
            tr("Save file"),
            tr("Copy file"),
            tr("Show quick access"),
            tr("Quick access corner"),
            tr("Open video editor"),
        ] {
            add(term);
        }
    }
    terms
}

pub(super) fn recording_card(ui: &Ui, p: Paint) -> El {
    let s = &ui.settings.screenshots;
    let mut rows = vec![setting_row(
        p,
        "screenshot-record-shortcut",
        tr("Record screen"),
        (s.record_hotkey.is_some() && ui.settings.active_screenshot_record_hotkey().is_none())
            .then(|| tr("Already in use")),
        record_control(ui, p),
    )];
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
            folder_controls(p, &folder_label(&folder), folder, Media::Movie),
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

fn record_control(ui: &Ui, p: Paint) -> El {
    let saved = ui.settings.screenshots.record_hotkey.is_some();
    let mut control = row().key("control").gap(4.0).center_y().child(keys_button(
        ui,
        p,
        ShortcutTarget::ScreenshotRecord,
    ));
    if saved {
        control = control.child(clear_record_shortcut(p));
    }
    control
}

/// Clears the saved recording shortcut.
fn clear_record_shortcut(p: Paint) -> El {
    icon_button(
        p,
        "clear-screenshot-record-shortcut",
        &rune_theme_opencode::icons::TRASH,
        tr("Clear shortcut"),
        |ui: &mut Ui| {
            ui.update(|settings| settings.screenshots.record_hotkey = None);
        },
    )
}

/// How a recording is made: at one pixel a point, its largest size, its
/// frame rate, its codec, and its quality. Each applies from the next
/// recording.
fn recording_rows(ui: &Ui, p: Paint) -> Vec<El> {
    use crate::app_settings::{MaxResolution, RecordingCodec, RecordingQuality};
    let s = &ui.settings.screenshots;
    let one_x = toggle_row(
        p,
        "scale-to-1x",
        tr("Scale Retina to 1x"),
        None,
        s.scale_to_1x,
        toggle_scale_to_1x,
    );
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
        one_x,
        max_resolution,
        setting_row(
            p,
            "frame-rate",
            tr("Frame rate"),
            None,
            segmented(p, "frame-rate", &rates, rate, |ui, index| {
                ui.update(|settings| {
                    settings.screenshots.frame_rate =
                        crate::app_settings::SCREENSHOT_FRAME_RATES[index];
                });
            }),
        ),
        setting_row(
            p,
            "codec",
            tr("Codec"),
            None,
            segmented(p, "codec", &codecs, codec, |ui, index| {
                let codec = RecordingCodec::ALL[index];
                ui.update(|settings| settings.screenshots.record_codec = codec);
            }),
        ),
        setting_row(
            p,
            "quality",
            tr("Quality"),
            None,
            segmented(p, "quality", &qualities, quality, |ui, index| {
                let quality = RecordingQuality::ALL[index];
                ui.update(|settings| settings.screenshots.quality = quality);
            }),
        ),
    ]
}

fn toggle_scale_to_1x(ui: &mut Ui) {
    ui.update(|settings| {
        settings.screenshots.scale_to_1x = !settings.screenshots.scale_to_1x;
    });
}

fn options(p: Paint, rows: Vec<El>) -> El {
    let group = col().key("rows");
    if !p.rows_v2 {
        return group.gap(12.0).children(rows);
    }
    // The Lab already insets its options. Align the shared rows to that rail.
    group
        .mx(-METRICS.row_px)
        .children(stack(p, rows.into_iter().map(Into::into).collect()))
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
    assert_eq!(rt.state.pane, Pane::Annotate);
    tap(&mut rt, "capture-view/segment1");
    assert_eq!(rt.state.pane, Pane::Screenshots);
    assert!(!rt.state.labs_open);
    assert!(rt.find("choose-screenshot-folder").is_some());
    assert!(rt.find("screenshot-shortcut").is_some());
    tap(&mut rt, "capture-view/segment2");
    assert_eq!(
        rt.state.captures.view,
        crate::rune_ui::scrawl::View::Settings
    );
    assert!(rt.find("annotate-settings-scroll").is_some());
    tap(&mut rt, "capture-view/segment0");
    assert_eq!(
        rt.state.captures.view,
        crate::rune_ui::scrawl::View::Annotations
    );
    tap(&mut rt, "capture-view/segment1");
    rt.update(|ui, _| {
        ui.settings.capture.enabled = false;
        assert!(Pane::Screenshots.shown(ui));
        ui.settings.labs.screenshots = false;
        assert!(crate::rune_ui::leave_hidden_pane(ui));
    });
    rt.frame(0.0);
    assert!(rt.find("nav-screenshots").is_none());
    assert!(rt.find("nav-capture").is_none());
    assert!(rt.find("nav-annotate").is_some());
    assert_eq!(rt.state.pane, Pane::Annotate);
    let _stable = crate::dev_build::pretend_stable();
    let stable = screenshots_runtime();
    assert!(stable.find("nav-annotate").is_some());
    assert!(stable.find("nav-capture").is_none());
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
        "capture",
        "after-capture",
        "image",
        "window-screenshots",
        "screenshot-shortcut",
        "screenshot-text-shortcut",
        "screenshot-format",
        "screenshot-image-1x",
        "screenshot-copy-only",
        "screenshot-timer",
        "screenshot-freeze-screen",
        "screenshot-window-background",
        "screenshot-window-padding",
        "screenshot-window-shadow",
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

    tap(&mut rt, "screenshot-image-1x");
    assert!(rt.state.settings.screenshots.image_1x);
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

/// Copy only puts a shot on the clipboard alone: the save folder and
/// auto-close disappear, and the row says there is no file, History entry,
/// or card; turning it off brings them back.
#[test]
fn screenshot_copy_only_hides_the_folder_and_auto_close() {
    let mut rt = screenshots_pane_runtime();
    assert!(rt.find("screenshot-folder").is_some());
    assert!(rt.find("screenshot-auto-close").is_some());
    assert!(!rt.state.settings.screenshots.copy_only);

    tap(&mut rt, "screenshot-copy-only");
    assert!(rt.state.settings.screenshots.copy_only);
    assert!(rt.find("screenshot-folder").is_none());
    assert!(rt.find("choose-screenshot-folder").is_none());
    assert!(rt.find("screenshot-auto-close").is_none());
    assert!(
        rt.find("screenshot-copy-only/copy/description").is_some(),
        "Copy only explains there is no file, History entry, or card"
    );

    tap(&mut rt, "screenshot-copy-only");
    assert!(!rt.state.settings.screenshots.copy_only);
    assert!(rt.find("screenshot-folder").is_some());
    assert!(rt.find("choose-screenshot-folder").is_some());
    assert!(rt.find("screenshot-auto-close").is_some());
    assert!(rt.find("screenshot-copy-only/copy/description").is_none());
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
    let before = rt.state.settings.labs.screenshot_auto_close;
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_ne!(rt.state.settings.labs.screenshot_auto_close, before);
}

/// The dev Labs card shows only a button that opens the Screenshots pane;
/// the pane's auto-close switch writes the existing saved preference, and a
/// stable build keeps its old card rows and separate companion cards.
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
    assert_eq!(dev.state.pane, Pane::Screenshots);
    assert!(!dev.state.labs_open);
    assert!(!dev.state.settings.labs.screenshot_auto_close);
    tap(&mut dev, "screenshot-auto-close/copy/label");
    assert!(
        dev.state.settings.labs.screenshot_auto_close,
        "the switch writes the existing preference"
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
fn screenshot_outputs_and_picker_preferences_are_independent() {
    use crate::app_settings::{ScreenshotCorner, ScreenshotDestination, ScreenshotToolbar};
    let mut rt = screenshots_pane_runtime();
    for key in [
        "screenshot-window-shortcut",
        "screenshot-screen-shortcut",
        "screenshot-history-shortcut",
    ] {
        assert!(rt.find(key).is_some(), "{key}");
    }
    tap(&mut rt, "screenshot-cursor-info");
    tap(&mut rt, "screenshot-hide-desktop-icons");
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
    let s = &rt.state.settings.screenshots;
    assert!(s.cursor_info && s.hide_desktop_icons);
    assert_eq!(s.toolbar_position, ScreenshotToolbar::None);
    assert_eq!(s.stack_corner, ScreenshotCorner::TopRight);
    tap(&mut rt, "screenshot-save-file");
    assert!(rt.find("screenshot-folder").is_none());
    tap(&mut rt, "screenshot-copy-file");
    tap(&mut rt, "screenshot-quick-access");
    assert!(rt.state.settings.screenshots.quick_access);
    assert!(rt.find("output-error").is_some());
    pick(
        &mut rt,
        "screenshot-destination-control",
        ScreenshotDestination::Pin.id(),
    );
    tap(&mut rt, "screenshot-quick-access");
    assert!(rt.find("output-error").is_none());
    assert!(rt.find("screenshot-corner").is_none());
    assert_eq!(
        rt.state.settings.screenshots.destination,
        ScreenshotDestination::Pin
    );
    pick(
        &mut rt,
        "screenshot-destination-control",
        ScreenshotDestination::None.id(),
    );
    assert_eq!(
        rt.state.settings.screenshots.destination,
        ScreenshotDestination::Pin
    );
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
    for key in [
        "screenshot-record-shortcut",
        "max-resolution",
        "frame-rate",
        "codec",
        "quality",
        "choose-recording-folder",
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
    tap(&mut rt, "record-save-file");
    tap(&mut rt, "record-quick-access");
    assert!(rt.state.settings.screenshots.record_quick_access);
    tap(&mut rt, "record-open-editor");
    tap(&mut rt, "record-quick-access");
    tap(&mut rt, "record-copy-file");
    let s = &rt.state.settings.screenshots;
    assert!(!s.record_quick_access && !s.record_save_file);
    assert!(s.record_open_editor && s.record_copy_file);
    assert!(s.quick_access && s.save_file);
    assert!(!rt.state.settings.labs.screenshots && !rt.state.settings.capture.enabled);
    assert!(!Pane::Screenshots.shown(&rt.state));
    tap(&mut rt, "lab-screen-recording");
    assert!(rt.find("record-open-editor").is_none());
}

#[test]
fn a_saved_record_shortcut_works_and_clears_with_annotate_and_screenshots_off() {
    let mut rt = screenshots_scene("mac-labs");
    rt.update(|ui, _| {
        ui.settings.labs.screenshots = false;
        ui.settings.capture.enabled = false;
        ui.settings.labs.screen_recording = true;
        // Reuse the area chord: the disabled Screenshots Lab must release it.
        ui.settings.screenshots.record_hotkey =
            Some(crate::app_settings::HotkeyBinding::screenshot_default());
        ui.lab_store.group = Some(crate::labs::Feature::ScreenRecording.group());
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.find("needs-annotate").is_none());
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
    assert!(rt.find("choose-recording-folder").is_some());
    tap(&mut rt, "record-copy-file");
    tap(&mut rt, "record-save-file");
    assert!(rt.find("choose-recording-folder").is_none());
    tap(&mut rt, "record-open-editor");
    tap(&mut rt, "record-quick-access");
    assert!(rt.find("screenshot-corner").is_none());
    let settings = &rt.state.settings;
    let shots = &settings.screenshots;
    assert!(shots.record_copy_file && shots.record_open_editor);
    assert!(!shots.record_save_file && !shots.record_quick_access);
    assert!(shots.save_file && shots.quick_access);
    assert!(settings.labs.screen_recording);
    assert!(!settings.labs.screenshots && !settings.capture.enabled);

    tap(&mut rt, "lab-screen-recording");
    assert!(rt.find("screenshot-record-shortcut").is_none());
    tap(&mut rt, "lab-screen-recording");
    assert!(rt.find("screenshot-record-shortcut").is_some());
    assert!(rt.find("clear-screenshot-record-shortcut").is_none());
    assert!(rt.state.settings.screenshots.record_hotkey.is_none());
}
