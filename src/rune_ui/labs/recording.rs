//! Screen recording's state, shortcut row, and saves-folder chooser.
#[cfg(not(target_os = "macos"))]
use crate::desktop::file_dialog::Pending;
use crate::desktop::file_dialog::{Choice, Dialog, Target};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{
    Paint, PushSize, clear_shortcut_button, described_row, icon_described_row,
};
use crate::rune_ui::{Pane, ShortcutTarget, Ui, general::keys_button, settings};
use rune::{El, Icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct State {
    // Keep one coalescing subscription per window, including starts from a shortcut.
    changed: Option<Box<dyn Fn() -> Option<bool> + Send>>,
    active: bool,
    failed: bool,
    #[cfg(not(target_os = "macos"))]
    folder: FolderChoice,
}

pub(in crate::rune_ui) fn poll(ui: &mut Ui) -> bool {
    #[cfg(not(target_os = "macos"))]
    let chosen = if let Some(choice) = folder_state(ui).pending.as_ref().and_then(Pending::poll) {
        folder_state(ui).pending = None;
        apply_chosen_folder(ui, choice)
    } else {
        false
    };
    #[cfg(target_os = "macos")]
    let chosen = false;
    if !ui.live() || ui.pane != Pane::Capture || !ui.settings.screen_recording_on() {
        return chosen;
    }
    let state = &mut ui.lab_store.recording;
    let changed = state.changed.get_or_insert_with(|| {
        let watch = crate::capture_host::watch();
        Box::new(move || {
            watch
                .wait(std::time::Duration::ZERO)
                .map(|snapshot| snapshot.recording.is_some_and(|r| r.clip))
        })
    });
    if let Some(active) = changed()
        && active != state.active
    {
        state.active = active;
        state.failed = false;
        return true;
    }
    chosen
}

fn toggle(ui: &mut Ui) {
    if !ui.settings.screen_recording_on() {
        return;
    }
    if ui.is_fixture() {
        ui.lab_store.recording.active ^= true;
        return;
    }
    ui.lab_store.recording.failed = !crate::capture_host::toggle_screen_recording();
}

pub(in crate::rune_ui) fn toggle_recording(ui: &mut Ui) {
    toggle(ui);
}

pub(in crate::rune_ui) fn is_recording(ui: &Ui) -> bool {
    ui.lab_store.recording.active
}

pub(in crate::rune_ui) fn failed(ui: &Ui) -> bool {
    ui.lab_store.recording.failed
}

pub(in crate::rune_ui) fn record_shortcut_row(
    ui: &Ui,
    p: Paint,
    title: &str,
    icon: Option<&'static Icon>,
) -> Option<El> {
    if !ui.records_shortcuts() {
        return None;
    }
    let s = &ui.settings.screenshots;
    let needs_save = !ui.platform.caps.recording_options && !s.record_save_file;
    let conflict = !needs_save
        && s.record_hotkey.is_some()
        && ui.settings.active_screenshot_record_hotkey().is_none();
    let description = if conflict {
        Some((tr("Already in use").to_owned(), p.danger()))
    } else if s.record_hotkey.is_some() {
        settings::granted(ui, p, ShortcutTarget::ScreenshotRecord)
    } else {
        None
    };
    let control = record_control(ui, p);
    Some(
        match icon {
            Some(glyph) => icon_described_row(
                p,
                "screenshot-record-shortcut",
                glyph,
                title,
                description,
                control,
            ),
            None => described_row(p, "screenshot-record-shortcut", title, description, control),
        }
        .hover_group(),
    )
}

fn record_control(ui: &Ui, p: Paint) -> El {
    let saved = ui.settings.screenshots.record_hotkey.is_some();
    let mut control = row().key("control").gap(4.0).center_y();
    if saved {
        control = control.child(clear_record_shortcut(p));
    }
    control.child(keys_button(ui, p, ShortcutTarget::ScreenshotRecord))
}

/// Clears the saved recording shortcut.
fn clear_record_shortcut(p: Paint) -> El {
    clear_shortcut_button(p, "clear-screenshot-record-shortcut", |ui: &mut Ui| {
        ui.update(|settings| settings.screenshots.record_hotkey = None);
    })
}

#[cfg(not(target_os = "macos"))]
#[derive(Default)]
struct FolderChoice {
    pending: Option<Pending>,
    error: Option<String>,
    #[cfg(test)]
    opened: Option<PathBuf>,
}
#[cfg(not(target_os = "macos"))]
fn folder_state(ui: &mut Ui) -> &mut FolderChoice {
    &mut ui.lab_store.recording.folder
}
#[cfg(target_os = "macos")]
fn folder_state(ui: &mut Ui) -> &mut super::screenshots::FolderChoice {
    &mut ui.screenshot_folder
}

#[cfg(not(target_os = "macos"))]
pub(in crate::rune_ui) fn folder_error(ui: &Ui) -> Option<&str> {
    ui.lab_store.recording.folder.error.as_deref()
}

pub(in crate::rune_ui) fn folder_controls(
    p: Paint,
    label: &str,
    open_at: PathBuf,
    still: bool,
) -> El {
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
        .on_press(move |ui: &mut Ui| choose_folder(ui, still))
        .build_push(p.k)
        .key(if still {
            "choose-screenshot-folder"
        } else {
            "choose-recording-folder"
        })
        .shrink()
        .min_w(0.0);
    let open = IconButton::new(&rune_theme_opencode::icons::FOLDER)
        .variant(IconButtonVariant::Neutral)
        .control_size(ControlSize::Large)
        .label(tr("Open folder"))
        .help(tr("Open folder"))
        .on_press(move |ui: &mut Ui| open_folder(ui, &open_at))
        .build(p.k)
        .key(if still {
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

/// The saves-folder chooser, one at a time, starting where shots go now (or
/// its parent folder before the default `Pictures/Hex` folder has been made).
fn choose_folder(ui: &mut Ui, still: bool) {
    if !ui.live() || folder_state(ui).pending.is_some() {
        return;
    }
    folder_state(ui).error = None;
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
    folder_state(ui).pending = Some(crate::desktop::file_dialog::open(
        Dialog {
            title: if still {
                tr("Screenshots folder")
            } else {
                tr("Screen recordings")
            }
            .into(),
            target: Target::Folder,
            directory,
        },
        wake,
    ));
}

/// What a chooser's answer does to the card and its settings: a pick
/// redraws the card either way, while only a saved pick clears the last
/// save's note; a refused settings save reads as the card's danger note.
pub(in crate::rune_ui) fn apply_chosen_folder(ui: &mut Ui, choice: Choice) -> bool {
    match choice {
        Ok(Some(folder)) => {
            if ui.update(|settings| settings.screenshots.folder = Some(folder)) {
                folder_state(ui).error = None;
                // A save that failed into the old folder doesn't speak for
                // the new one.
                #[cfg(target_os = "macos")]
                crate::screenshots::clear_save_error();
            } else {
                folder_state(ui).error = ui.error.clone();
            }
            true
        }
        Ok(None) => false,
        Err(error) => {
            folder_state(ui).error = Some(error);
            true
        }
    }
}

/// Opens the saves folder in the file manager, making it first as a save would; a
/// failure reads on the card, as Meetings' and Annotate's folders' do.
fn open_folder(ui: &mut Ui, folder: &Path) {
    // A fixture replay must never create its synthetic output directory.
    #[cfg(not(test))]
    if !ui.live() {
        return;
    }
    match std::fs::create_dir_all(folder) {
        Ok(()) => {
            #[cfg(test)]
            {
                folder_state(ui).opened = Some(folder.to_path_buf());
            }
            if ui.live() {
                #[cfg(target_os = "macos")]
                crate::meeting::open_folder(folder);
                #[cfg(not(target_os = "macos"))]
                if let Err(error) = scrawl_capture::handoff::open_path(folder) {
                    folder_state(ui).error = Some(error.to_string());
                    return;
                }
            }
            folder_state(ui).error = None;
        }
        Err(error) => {
            tracing::warn!(%error, "could not make the capture folder");
            folder_state(ui).error = Some(error.to_string());
        }
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;
    use crate::app_settings::{HotkeySlot, RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
    use crate::desktop::host::DesktopShortcuts;
    use crate::rune_ui::accessibility_tests::node;
    use crate::rune_ui::platform::{Capabilities, Os, PlatformHost, PlatformState, ScrawlView};
    use crate::rune_ui::scenes::fixture;
    use crate::rune_ui::shortcut_rule::slot_of;

    fn tap(rt: &mut rune::Runtime<Ui>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
    }

    fn recording_ui(caps: Capabilities) -> Ui {
        let mut ui = fixture(DesktopShortcuts::Registered);
        ui.platform = PlatformState::preview(caps);
        ui.host = PlatformHost::Fixture(Vec::new());
        ui.settings.capture.enabled = false;
        ui.settings.labs.capture = true;
        ui.settings.screenshots.intro_seen = true;
        ui.settings.screenshots.record_hotkey = None;
        ui.settings.screenshots.folder = Some(
            if caps.os == Os::Windows {
                r"C:\Videos\Hex"
            } else {
                "/home/demo/Videos/Hex"
            }
            .into(),
        );
        ui.platform.scrawl = Some(ScrawlView::preview());
        ui.pane = Pane::Capture;
        ui
    }

    fn render(state: Ui) -> rune::Runtime<Ui> {
        let env = rune::Env {
            system_dark: true,
            scale: 2.0,
        };
        let font =
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = crate::rune_ui::offscreen::runtime(
            state,
            crate::rune_ui::view,
            (980.0, 1200.0),
            env,
            font,
        );
        rt.poll = Some(crate::rune_ui::poll);
        rt.on_key = Some(crate::rune_ui::on_key);
        rt.settle_all();
        rt.frame(0.0);
        rt
    }

    fn recording_runtime(caps: Capabilities) -> rune::Runtime<Ui> {
        render(recording_ui(caps))
    }

    #[test]
    fn portable_recording_is_independent_and_names_the_current_action() {
        for caps in [Capabilities::WINDOWS, Capabilities::LINUX] {
            let mut rt = recording_runtime(caps);
            for key in [
                "screenshot-record-hotkey",
                "choose-recording-folder",
                "open-recording-folder",
                "record-microphone-control",
            ] {
                assert!(rt.find(key).is_some(), "{key}");
            }
            for key in [
                "codec",
                "frame-rate",
                "scale-to-1x",
                "max-resolution",
                "quality",
                "record-system-audio",
                "record-copy-file",
                "after-recording",
                "screenshot-corner",
            ] {
                assert!(rt.find(key).is_none(), "{key}");
            }
            let action = "toggle-screen-recording";
            rt.update(|ui, _| ui.settings.screenshots.record_save_file = false);
            rt.frame(0.0);
            rt.settle_all();
            rt.frame(0.0);
            tap(&mut rt, "matrix-rec-save");
            assert!(rt.state.settings.screenshots.record_save_file);
            assert_eq!(node(&rt, action)["name"], tr("Start recording"));
            tap(&mut rt, action);
            assert_eq!(node(&rt, action)["name"], tr("Stop recording"));
            tap(&mut rt, action);
            assert_eq!(node(&rt, action)["name"], tr("Start recording"));
            tap(&mut rt, "record-microphone-control/segment0");
            assert_eq!(
                rt.state.settings.screenshots.record_microphone,
                RECORD_MICROPHONE_NONE
            );
            tap(&mut rt, "record-microphone-control/segment1");
            assert_eq!(
                rt.state.settings.screenshots.record_microphone,
                RECORD_MICROPHONE_DEFAULT
            );
            let target = ShortcutTarget::ScreenshotRecord;
            assert_eq!(slot_of(target), HotkeySlot::ScreenshotRecord);
            rt.update(|ui, _| {
                let binding = ui.settings.dictation_hotkey.clone();
                settings::set_binding(&mut ui.settings, target, binding);
            });
            rt.frame(0.0);
            rt.settle_all();
            rt.frame(0.0);
            tap(&mut rt, "clear-screenshot-record-shortcut");
            assert!(settings::binding(&rt.state.settings, target).is_none());
            assert!(!rt.state.settings.capture.enabled);
        }
    }

    #[test]
    fn portable_recording_copies_the_movie_and_keeps_start_without_a_portal() {
        let mut rt = recording_runtime(Capabilities::LINUX);
        rt.update(|ui, _| ui.settings.screenshots.record_save_file = false);
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        tap(&mut rt, "matrix-rec-save");
        assert!(rt.state.settings.screenshots.record_save_file);
        tap(&mut rt, "matrix-rec-copy");
        assert!(rt.state.settings.screenshots.record_copy_file);
        rt.update(|ui, _| {
            ui.view.as_mut().unwrap().listener.shortcuts = DesktopShortcuts::Commands
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        assert!(rt.find("screenshot-record-hotkey").is_none());
        assert!(rt.find("toggle-screen-recording").is_some());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn recording_shortcut_shows_the_portal_trigger() {
        use crate::desktop::host::DesktopGrantedShortcut;
        let mut rt = recording_runtime(Capabilities::LINUX);
        rt.update(|ui, _| {
            ui.view.as_mut().unwrap().listener.shortcuts =
                DesktopShortcuts::Portal(vec![DesktopGrantedShortcut {
                    name: "Screen recording".into(),
                    trigger: Some("Ctrl+Alt+R".into()),
                    unconfirmed: false,
                }]);
            ui.settings.screenshots.record_hotkey = Some(crate::app_settings::HotkeyBinding {
                key: Some(crate::app_settings::HotkeyKey::named("f9")),
                modifiers: Default::default(),
            });
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        assert!(rt.accessibility_json().to_string().contains("Ctrl+Alt+R"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn recording_folder_keeps_the_last_pick_on_cancel_or_failure() {
        let mut rt = recording_runtime(Capabilities::LINUX);
        let ui = &mut rt.state;
        let path = std::env::temp_dir();
        assert!(apply_chosen_folder(ui, Ok(Some(path.clone()))));
        assert!(!apply_chosen_folder(ui, Ok(None)));
        assert!(apply_chosen_folder(ui, Err("chooser unavailable".into())));
        assert_eq!(
            folder_state(ui).error.as_deref(),
            Some("chooser unavailable")
        );
        assert_eq!(ui.settings.screenshots.folder(), path);
        open_folder(ui, &path);
        assert_eq!(folder_state(ui).opened.as_ref(), Some(&path));
        assert!(folder_state(ui).error.is_none());
    }
}
