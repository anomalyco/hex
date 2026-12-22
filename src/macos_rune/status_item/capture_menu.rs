//! macOS menu bar Capture section (V5-A) and the active screen-recording
//! block hoisted to the top of the status menu.
//!
//! [`CaptureMenuState`] is the pure model (no AppKit) for every row's
//! visibility, title, shortcut, and icon; [`CaptureMenuItems`] owns the
//! AppKit items and refreshes them from that state.
//!
//! Phase 2 wires these selectors on `StatusItemTarget`:
//! - `takeScreenshot:` -> `crate::screenshots::begin()`
//! - `copyScreenText:` -> `crate::screenshots::open_text()`
//! - `recordScreen:` -> `crate::screenshots::record_from_menu()` (starts a
//!   recording, or stops the active one without the shortcut's debounce, so
//!   the hoisted Stop Screen Recording row reuses it)
//! - `captureArea:` -> `crate::screenshots::open_area()`
//! - `captureWindow:` -> `crate::screenshots::open_window()`
//! - `captureFullScreen:` -> `crate::screenshots::capture_screen()`
//! - `toggleScreenshotHistory:` -> `crate::screenshots::toggle_history()`
//! - `restoreCapture:` -> `crate::screenshots::restore_last()` (already
//!   exists; `validateMenuItem:` dims it unless `crate::screenshots::can_restore()`)
//! - `openScreenshotsFolder:` -> `crate::screenshots::open_folder()` (the
//!   hoisted plain-text Open Screenshots Folder / Open Recordings Folder rows)

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

use super::icons::{MenuIcon, apply_icon};
use super::{
    KeyEquivalent, StatusItemTarget, action_item, apply_key_equivalent, paste_last_key, plain_item,
};
use crate::app_settings::{AppSettings, HotkeyBinding};
use crate::desktop::i18n::{menu_label as label, tr, tr_fill};

/// One Capture row as the menu should show it right now.
pub(super) struct CaptureRow {
    pub(super) shown: bool,
    pub(super) title: String,
    pub(super) key: Option<KeyEquivalent>,
    pub(super) icon: Option<MenuIcon>,
}

impl CaptureRow {
    fn new(shown: bool, title: String, key: Option<KeyEquivalent>, icon: Option<MenuIcon>) -> Self {
        Self {
            shown,
            title,
            key,
            icon,
        }
    }
}

/// Every Capture menu row derived from the Labs switches, the active screen
/// clip, and the saved settings.
pub(super) struct CaptureMenuState {
    /// Hoisted top block: "Recording screen · mm:ss", shown while a
    /// Screenshots clip records.
    pub(super) active_status: Option<String>,
    pub(super) active_stop: CaptureRow,
    /// Button timer text while a clip records (`" mm:ss"`), else `None`.
    pub(super) button_timer: Option<String>,
    /// Divider and rows of the middle Capture section.
    pub(super) section_shown: bool,
    pub(super) take_screenshot: CaptureRow,
    pub(super) copy_text: CaptureRow,
    pub(super) record_screen: CaptureRow,
    pub(super) more_capture: CaptureRow,
    pub(super) area: CaptureRow,
    pub(super) window: CaptureRow,
    pub(super) screen: CaptureRow,
    pub(super) restore: CaptureRow,
    pub(super) history: CaptureRow,
    /// Divider between the direct capture modes and the rows below them in the
    /// More Capture submenu.
    pub(super) more_capture_separator_shown: bool,
    pub(super) open_folder: CaptureRow,
    pub(super) open_recordings_folder: CaptureRow,
}

impl CaptureMenuState {
    pub(super) fn compute(
        screenshots_on: bool,
        recording_on: bool,
        dev_build: bool,
        history_on: bool,
        active_clip_elapsed_ms: Option<u64>,
        settings: &AppSettings,
    ) -> Self {
        let elapsed = active_clip_elapsed_ms.map(crate::meeting::format_duration);
        let active_shown = elapsed.is_some();
        let active_status = elapsed
            .as_deref()
            .map(|elapsed| tr_fill("Recording screen · {}", elapsed));
        let button_timer = elapsed.as_deref().map(|elapsed| format!(" {elapsed}"));

        let dev_stills = screenshots_on && dev_build;
        let copy_text_shown = dev_stills;
        let record_screen_shown = recording_on && !active_shown;
        let history_shown = dev_stills && history_on;
        let restore_shown = screenshots_on;
        let more_capture_shown = dev_stills || restore_shown || history_shown;
        let more_capture_separator_shown = dev_stills && (restore_shown || history_shown);
        let open_folder_shown = screenshots_on;
        let open_recordings_folder_shown = !screenshots_on && recording_on;
        let section_shown = screenshots_on || record_screen_shown || open_recordings_folder_shown;

        let record_key = settings.active_screenshot_record_hotkey();

        Self {
            active_status,
            active_stop: CaptureRow::new(
                active_shown,
                stop_screen_recording_title(),
                key_for(active_shown, record_key),
                Some(MenuIcon::StopScreenRecording),
            ),
            button_timer,
            section_shown,
            take_screenshot: CaptureRow::new(
                screenshots_on,
                take_screenshot_title(),
                key_for(screenshots_on, settings.active_screenshot_hotkey()),
                Some(MenuIcon::TakeScreenshot),
            ),
            copy_text: CaptureRow::new(
                copy_text_shown,
                copy_text_title(),
                key_for(copy_text_shown, settings.active_screenshot_text_hotkey()),
                Some(MenuIcon::CopyText),
            ),
            record_screen: CaptureRow::new(
                record_screen_shown,
                record_screen_title(),
                key_for(record_screen_shown, record_key),
                Some(MenuIcon::RecordScreen),
            ),
            more_capture: CaptureRow::new(more_capture_shown, more_capture_title(), None, None),
            area: CaptureRow::new(
                dev_stills,
                capture_area_title(),
                key_for(dev_stills, settings.active_screenshot_area_hotkey()),
                Some(MenuIcon::CaptureArea),
            ),
            window: CaptureRow::new(
                dev_stills,
                capture_window_title(),
                key_for(dev_stills, settings.active_screenshot_window_hotkey()),
                Some(MenuIcon::CaptureWindow),
            ),
            screen: CaptureRow::new(
                dev_stills,
                capture_full_screen_title(),
                key_for(dev_stills, settings.active_screenshot_screen_hotkey()),
                Some(MenuIcon::CaptureScreen),
            ),
            restore: CaptureRow::new(
                restore_shown,
                restore_capture_title(),
                None,
                Some(MenuIcon::RestoreCapture),
            ),
            history: CaptureRow::new(
                history_shown,
                screenshot_history_title(),
                key_for(history_shown, settings.active_screenshot_history_hotkey()),
                Some(MenuIcon::ScreenshotHistory),
            ),
            more_capture_separator_shown,
            open_folder: CaptureRow::new(
                open_folder_shown,
                open_screenshots_folder_title(),
                None,
                None,
            ),
            open_recordings_folder: CaptureRow::new(
                open_recordings_folder_shown,
                open_recordings_folder_title(),
                None,
                None,
            ),
        }
    }
}

fn key_for(shown: bool, binding: Option<&HotkeyBinding>) -> Option<KeyEquivalent> {
    if shown { paste_last_key(binding) } else { None }
}

fn take_screenshot_title() -> String {
    label("Take Screenshot", tr("Take screenshot"))
}

fn copy_text_title() -> String {
    label("Copy Text (OCR)", tr("Copy text (OCR)"))
}

fn record_screen_title() -> String {
    label("Record Screen", tr("Record screen"))
}

fn stop_screen_recording_title() -> String {
    label("Stop Screen Recording", tr("Stop screen recording"))
}

fn more_capture_title() -> String {
    label("More Capture", tr("More capture"))
}

fn capture_area_title() -> String {
    label("Capture Area", tr("Capture area"))
}

fn capture_window_title() -> String {
    label("Capture Window", tr("Capture window"))
}

fn capture_full_screen_title() -> String {
    label("Capture Full Screen", tr("Capture full screen"))
}

fn restore_capture_title() -> String {
    label("Restore Last Capture", tr("Restore last capture"))
}

fn screenshot_history_title() -> String {
    label("Screenshot History…", tr("Screenshot history"))
}

fn open_screenshots_folder_title() -> String {
    label("Open Screenshots Folder", tr("Open screenshots folder"))
}

fn open_recordings_folder_title() -> String {
    label("Open Recordings Folder", tr("Open recordings folder"))
}

/// AppKit items for the hoisted active screen-recording block.
pub(super) struct TopCaptureItems {
    pub(super) active_status: Retained<NSMenuItem>,
    pub(super) active_stop: Retained<NSMenuItem>,
    pub(super) active_separator: Retained<NSMenuItem>,
}

/// AppKit items for the middle Capture section and its More Capture submenu.
pub(super) struct SectionCaptureItems {
    pub(super) section_separator: Retained<NSMenuItem>,
    pub(super) take_screenshot: Retained<NSMenuItem>,
    pub(super) copy_text: Retained<NSMenuItem>,
    pub(super) record_screen: Retained<NSMenuItem>,
    pub(super) more_capture: Retained<NSMenuItem>,
    pub(super) more_capture_menu: Retained<NSMenu>,
    pub(super) area: Retained<NSMenuItem>,
    pub(super) window: Retained<NSMenuItem>,
    pub(super) screen: Retained<NSMenuItem>,
    pub(super) more_capture_separator: Retained<NSMenuItem>,
    pub(super) restore: Retained<NSMenuItem>,
    pub(super) history: Retained<NSMenuItem>,
    pub(super) open_folder: Retained<NSMenuItem>,
    pub(super) open_recordings_folder: Retained<NSMenuItem>,
}

/// Builds the hoisted active-clip block and inserts it at the top of `menu`
/// (indices 0..=2): status, Stop Screen Recording, separator.
pub(super) fn build_top(
    menu: &NSMenu,
    target: &StatusItemTarget,
    mtm: MainThreadMarker,
) -> TopCaptureItems {
    let active_status = plain_item("", mtm);
    let active_stop = action_item(
        target,
        &stop_screen_recording_title(),
        sel!(recordScreen:),
        mtm,
    );
    apply_icon(&active_stop, Some(MenuIcon::StopScreenRecording));
    let active_separator = NSMenuItem::separatorItem(mtm);
    for item in [&active_status, &active_stop, &active_separator] {
        item.setHidden(true);
    }
    menu.insertItem_atIndex(&active_status, 0);
    menu.insertItem_atIndex(&active_stop, 1);
    menu.insertItem_atIndex(&active_separator, 2);
    TopCaptureItems {
        active_status,
        active_stop,
        active_separator,
    }
}

/// Builds the Capture section and appends it to `menu` in display order,
/// ending with the hoisted plain-text folder rows (Open Screenshots Folder or
/// Open Recordings Folder). Call right after the Vocabulary row; Recent
/// Captures is then installed before `open_folder`.
pub(super) fn build_section(
    menu: &NSMenu,
    target: &StatusItemTarget,
    mtm: MainThreadMarker,
) -> SectionCaptureItems {
    let more_capture_menu = NSMenu::initWithTitle(
        NSMenu::alloc(mtm),
        &NSString::from_str(&more_capture_title()),
    );

    let area = action_item(target, &capture_area_title(), sel!(captureArea:), mtm);
    apply_icon(&area, Some(MenuIcon::CaptureArea));
    let window = action_item(target, &capture_window_title(), sel!(captureWindow:), mtm);
    apply_icon(&window, Some(MenuIcon::CaptureWindow));
    let screen = action_item(
        target,
        &capture_full_screen_title(),
        sel!(captureFullScreen:),
        mtm,
    );
    apply_icon(&screen, Some(MenuIcon::CaptureScreen));
    let restore = action_item(target, &restore_capture_title(), sel!(restoreCapture:), mtm);
    apply_icon(&restore, Some(MenuIcon::RestoreCapture));
    let history = action_item(
        target,
        &screenshot_history_title(),
        sel!(toggleScreenshotHistory:),
        mtm,
    );
    apply_icon(&history, Some(MenuIcon::ScreenshotHistory));

    let more_capture_separator = NSMenuItem::separatorItem(mtm);
    for item in [
        &area,
        &window,
        &screen,
        &more_capture_separator,
        &restore,
        &history,
    ] {
        item.setHidden(true);
    }
    more_capture_menu.addItem(&area);
    more_capture_menu.addItem(&window);
    more_capture_menu.addItem(&screen);
    more_capture_menu.addItem(&more_capture_separator);
    more_capture_menu.addItem(&restore);
    more_capture_menu.addItem(&history);

    let section_separator = NSMenuItem::separatorItem(mtm);
    let take_screenshot = action_item(target, &take_screenshot_title(), sel!(takeScreenshot:), mtm);
    apply_icon(&take_screenshot, Some(MenuIcon::TakeScreenshot));
    let copy_text = action_item(target, &copy_text_title(), sel!(copyScreenText:), mtm);
    apply_icon(&copy_text, Some(MenuIcon::CopyText));
    let record_screen = action_item(target, &record_screen_title(), sel!(recordScreen:), mtm);
    apply_icon(&record_screen, Some(MenuIcon::RecordScreen));
    let more_capture = plain_item(&more_capture_title(), mtm);
    apply_icon(&more_capture, None);
    more_capture.setSubmenu(Some(&more_capture_menu));
    let open_folder = action_item(
        target,
        &open_screenshots_folder_title(),
        sel!(openScreenshotsFolder:),
        mtm,
    );
    let open_recordings_folder = action_item(
        target,
        &open_recordings_folder_title(),
        sel!(openScreenshotsFolder:),
        mtm,
    );

    for item in [
        &section_separator,
        &take_screenshot,
        &copy_text,
        &record_screen,
        &more_capture,
        &open_folder,
        &open_recordings_folder,
    ] {
        item.setHidden(true);
        menu.addItem(item);
    }

    SectionCaptureItems {
        section_separator,
        take_screenshot,
        copy_text,
        record_screen,
        more_capture,
        more_capture_menu,
        area,
        window,
        screen,
        more_capture_separator,
        restore,
        history,
        open_folder,
        open_recordings_folder,
    }
}

/// All Capture menu handles, refreshed together as the menu opens and while
/// a screen clip records.
pub(super) struct CaptureMenuItems {
    pub(super) top: TopCaptureItems,
    pub(super) section: SectionCaptureItems,
}

impl CaptureMenuItems {
    pub(super) fn new(top: TopCaptureItems, section: SectionCaptureItems) -> Self {
        Self { top, section }
    }

    /// Updates visibility, titles, icons (on first reveal), and key
    /// equivalents. Returns the button timer text (`" mm:ss"`) while a screen
    /// clip records, else `None`, for the red Hex logo and timer.
    pub(super) fn refresh(&self, settings: &AppSettings) -> Option<String> {
        let screenshots_on = crate::labs::screenshots();
        let recording_on = crate::app_settings::screen_recording_on();
        let dev_build = crate::dev_build::is_dev_build();
        let history_on = settings.screenshots.history_enabled;
        let state = CaptureMenuState::compute(
            screenshots_on,
            recording_on,
            dev_build,
            history_on,
            active_clip_elapsed_ms(),
            settings,
        );
        self.apply(&state);
        state.button_timer
    }

    fn apply(&self, state: &CaptureMenuState) {
        let top = &self.top;
        let active_shown = state.active_status.is_some();
        top.active_status.setHidden(!active_shown);
        if let Some(title) = &state.active_status
            && top.active_status.title().to_string() != *title
        {
            top.active_status.setTitle(&NSString::from_str(title));
        }
        apply_row(&top.active_stop, &state.active_stop);
        top.active_separator.setHidden(!active_shown);

        let section = &self.section;
        section.section_separator.setHidden(!state.section_shown);
        apply_row(&section.take_screenshot, &state.take_screenshot);
        apply_row(&section.copy_text, &state.copy_text);
        apply_row(&section.record_screen, &state.record_screen);
        apply_row(&section.more_capture, &state.more_capture);
        if section.more_capture_menu.title().to_string() != state.more_capture.title {
            section
                .more_capture_menu
                .setTitle(&NSString::from_str(&state.more_capture.title));
        }
        apply_row(&section.area, &state.area);
        apply_row(&section.window, &state.window);
        apply_row(&section.screen, &state.screen);
        section
            .more_capture_separator
            .setHidden(!state.more_capture_separator_shown);
        apply_row(&section.restore, &state.restore);
        apply_row(&section.history, &state.history);
        apply_row(&section.open_folder, &state.open_folder);
        apply_row(
            &section.open_recordings_folder,
            &state.open_recordings_folder,
        );
    }
}

fn apply_row(item: &NSMenuItem, row: &CaptureRow) {
    let hidden = !row.shown;
    if item.isHidden() != hidden {
        item.setHidden(hidden);
        if let Some(icon) = row.icon {
            apply_icon(item, Some(icon));
        }
    }
    if item.title().to_string() != row.title {
        item.setTitle(&NSString::from_str(&row.title));
    }
    apply_key_equivalent(item, row.key.as_ref());
}

/// The active screen clip's elapsed time formatted as `mm:ss`, or `None`.
pub(super) fn active_clip_elapsed() -> Option<String> {
    active_clip_elapsed_ms().map(crate::meeting::format_duration)
}

fn active_clip_elapsed_ms() -> Option<u64> {
    #[cfg(hex_capture)]
    {
        let recording = crate::capture_host::snapshot().recording?;
        if !recording.clip {
            return None;
        }
        let elapsed = crate::audio::CaptureInstant::now().duration_since(recording.since);
        Some(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
    }
    #[cfg(not(hex_capture))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::paste_last_key;
    use super::*;

    fn row_rows(state: &CaptureMenuState) -> Vec<&CaptureRow> {
        vec![
            &state.take_screenshot,
            &state.copy_text,
            &state.record_screen,
            &state.more_capture,
            &state.area,
            &state.window,
            &state.screen,
            &state.restore,
            &state.history,
            &state.open_folder,
            &state.open_recordings_folder,
        ]
    }

    fn enabled_settings(screenshots: bool, screen_recording: bool) -> AppSettings {
        let mut settings = AppSettings::default();
        settings.labs.screenshots = screenshots;
        settings.labs.screen_recording = screen_recording;
        settings
    }

    #[test]
    fn neither_lab_shows_no_capture_section() {
        let settings = enabled_settings(false, false);
        let state = CaptureMenuState::compute(false, false, true, false, None, &settings);
        assert!(!state.section_shown);
        assert!(!state.more_capture_separator_shown);
        assert!(state.active_status.is_none());
        assert!(!state.active_stop.shown);
        assert!(state.button_timer.is_none());
        for row in row_rows(&state) {
            assert!(!row.shown, "unexpected shown row: {}", row.title);
        }
    }

    #[test]
    fn screenshots_only_shows_stills_and_more_capture() {
        let settings = enabled_settings(true, false);
        let state = CaptureMenuState::compute(true, false, true, true, None, &settings);
        assert!(state.section_shown);
        assert!(state.active_status.is_none());
        assert!(!state.active_stop.shown);
        assert!(state.take_screenshot.shown);
        assert_eq!(state.take_screenshot.title, "Take Screenshot");
        assert_eq!(
            state.take_screenshot.key,
            paste_last_key(settings.active_screenshot_hotkey())
        );
        assert!(matches!(
            state.take_screenshot.icon,
            Some(MenuIcon::TakeScreenshot)
        ));
        assert!(state.copy_text.shown);
        assert_eq!(state.copy_text.title, "Copy Text (OCR)");
        assert!(matches!(state.copy_text.icon, Some(MenuIcon::CopyText)));
        assert!(!state.record_screen.shown);
        assert!(state.more_capture.shown);
        assert_eq!(state.more_capture.title, "More Capture");
        assert!(state.more_capture.icon.is_none());
        assert!(state.more_capture_separator_shown);
        assert!(state.area.shown && state.window.shown && state.screen.shown);
        assert_eq!(state.area.title, "Capture Area");
        assert_eq!(state.window.title, "Capture Window");
        assert_eq!(state.screen.title, "Capture Full Screen");
        assert_eq!(
            state.area.key,
            paste_last_key(settings.active_screenshot_area_hotkey())
        );
        assert_eq!(
            state.screen.key,
            paste_last_key(settings.active_screenshot_screen_hotkey())
        );
        assert!(matches!(state.area.icon, Some(MenuIcon::CaptureArea)));
        assert!(matches!(state.window.icon, Some(MenuIcon::CaptureWindow)));
        assert!(matches!(state.screen.icon, Some(MenuIcon::CaptureScreen)));
        assert!(state.restore.shown);
        assert_eq!(state.restore.title, "Restore Last Capture");
        assert!(state.restore.key.is_none());
        assert!(matches!(state.restore.icon, Some(MenuIcon::RestoreCapture)));
        assert!(state.history.shown);
        assert_eq!(state.history.title, "Screenshot History…");
        assert_eq!(
            state.history.key,
            paste_last_key(settings.active_screenshot_history_hotkey())
        );
        assert!(matches!(
            state.history.icon,
            Some(MenuIcon::ScreenshotHistory)
        ));
        assert!(state.open_folder.shown);
        assert_eq!(state.open_folder.title, "Open Screenshots Folder");
        assert!(state.open_folder.key.is_none());
        assert!(state.open_folder.icon.is_none());
        assert!(!state.open_recordings_folder.shown);
    }

    #[test]
    fn screen_recording_only_shows_record_and_recordings_folder() {
        let settings = enabled_settings(false, true);
        let state = CaptureMenuState::compute(false, true, true, false, None, &settings);
        assert!(state.section_shown);
        assert!(!state.take_screenshot.shown);
        assert!(!state.copy_text.shown);
        assert!(state.record_screen.shown);
        assert_eq!(state.record_screen.title, "Record Screen");
        assert_eq!(
            state.record_screen.key,
            paste_last_key(settings.active_screenshot_record_hotkey())
        );
        assert!(matches!(
            state.record_screen.icon,
            Some(MenuIcon::RecordScreen)
        ));
        assert!(!state.more_capture.shown);
        assert!(!state.more_capture_separator_shown);
        assert!(!state.area.shown && !state.window.shown && !state.screen.shown);
        assert!(!state.restore.shown && !state.history.shown && !state.open_folder.shown);
        assert!(state.open_recordings_folder.shown);
        assert_eq!(state.open_recordings_folder.title, "Open Recordings Folder");
        assert!(state.open_recordings_folder.key.is_none());
        assert!(state.open_recordings_folder.icon.is_none());
        assert!(state.active_status.is_none());
        assert!(state.button_timer.is_none());
    }

    #[test]
    fn both_labs_show_all_rows_without_recordings_folder() {
        let settings = enabled_settings(true, true);
        let state = CaptureMenuState::compute(true, true, true, true, None, &settings);
        assert!(state.section_shown);
        assert!(state.take_screenshot.shown);
        assert!(state.copy_text.shown);
        assert!(state.record_screen.shown);
        assert!(state.more_capture.shown);
        assert!(state.history.shown);
        assert!(!state.open_recordings_folder.shown);
        assert!(state.active_status.is_none());
        assert!(!state.active_stop.shown);
        assert!(state.button_timer.is_none());

        // Stable builds hide dev-only direct screenshot modes, OCR, and history
        // while keeping Take Screenshot, Record Screen, Restore, and the
        // hoisted plain-text Open Screenshots Folder row.
        let stable = CaptureMenuState::compute(true, true, false, true, None, &settings);
        assert!(!stable.copy_text.shown);
        assert!(!stable.area.shown && !stable.window.shown && !stable.screen.shown);
        assert!(!stable.history.shown);
        assert!(stable.take_screenshot.shown);
        assert!(stable.record_screen.shown);
        assert!(stable.more_capture.shown);
        assert!(!stable.more_capture_separator_shown);
        assert!(stable.restore.shown && stable.open_folder.shown);
        assert!(stable.open_folder.icon.is_none());

        // History off hides Screenshot History only.
        let no_history = CaptureMenuState::compute(true, true, true, false, None, &settings);
        assert!(!no_history.history.shown);
        assert!(no_history.area.shown && no_history.restore.shown);
        assert!(no_history.more_capture_separator_shown);
        assert!(no_history.open_folder.shown);
    }

    #[test]
    fn folder_rows_are_plain_text_and_more_capture_has_no_dangling_divider() {
        let settings = enabled_settings(true, true);

        // Dev stills plus Restore keep the divider between them, and the
        // hoisted folder row has neither an icon nor a shortcut.
        let dev = CaptureMenuState::compute(true, true, true, false, None, &settings);
        assert!(dev.more_capture.shown);
        assert!(dev.more_capture_separator_shown);
        assert!(dev.open_folder.shown);
        assert!(dev.open_folder.icon.is_none());
        assert!(dev.open_folder.key.is_none());
        assert_eq!(dev.open_folder.title, "Open Screenshots Folder");
        assert!(!dev.open_recordings_folder.shown);

        // Without direct modes, the divider above Restore disappears while
        // Restore still keeps More Capture reachable.
        let stable = CaptureMenuState::compute(true, true, false, false, None, &settings);
        assert!(stable.more_capture.shown);
        assert!(stable.restore.shown);
        assert!(!stable.more_capture_separator_shown);
        assert!(stable.open_folder.shown);
        assert!(stable.open_folder.icon.is_none());
        assert!(!stable.open_recordings_folder.shown);

        // Screen recording alone shows the plain-text recordings folder row,
        // not the screenshots one or an empty More Capture submenu.
        let recording_only = CaptureMenuState::compute(false, true, false, true, None, &settings);
        assert!(recording_only.section_shown);
        assert!(recording_only.record_screen.shown);
        assert!(!recording_only.more_capture.shown);
        assert!(!recording_only.more_capture_separator_shown);
        assert!(!recording_only.open_folder.shown);
        assert!(recording_only.open_recordings_folder.shown);
        assert!(recording_only.open_recordings_folder.icon.is_none());
        assert!(recording_only.open_recordings_folder.key.is_none());
        assert_eq!(
            recording_only.open_recordings_folder.title,
            "Open Recordings Folder"
        );

        // Neither lab leaves the section, both folder rows, and More Capture
        // hidden.
        let off = enabled_settings(false, false);
        let neither = CaptureMenuState::compute(false, false, true, true, None, &off);
        assert!(!neither.section_shown);
        assert!(!neither.more_capture.shown);
        assert!(!neither.more_capture_separator_shown);
        assert!(!neither.open_folder.shown);
        assert!(!neither.open_recordings_folder.shown);
    }

    #[test]
    fn clashing_shortcuts_are_not_advertised() {
        let mut settings = enabled_settings(true, true);
        settings.paste_last_hotkey = Some(settings.screenshots.hotkey.clone());
        let state = CaptureMenuState::compute(true, true, true, true, None, &settings);
        assert!(state.take_screenshot.shown);
        assert!(state.take_screenshot.key.is_none());
    }

    #[test]
    fn active_screen_recording_hoists_status_and_stop() {
        let settings = enabled_settings(true, true);
        let state = CaptureMenuState::compute(true, true, true, true, Some(754_000), &settings);
        assert_eq!(
            state.active_status.as_deref(),
            Some("Recording screen · 12:34")
        );
        assert!(state.active_stop.shown);
        assert_eq!(state.active_stop.title, "Stop Screen Recording");
        assert_eq!(
            state.active_stop.key,
            paste_last_key(settings.active_screenshot_record_hotkey())
        );
        assert!(matches!(
            state.active_stop.icon,
            Some(MenuIcon::StopScreenRecording)
        ));
        assert_eq!(state.button_timer.as_deref(), Some(" 12:34"));
        assert!(state.section_shown);
        assert!(!state.record_screen.shown);
        assert!(state.take_screenshot.shown);
        assert!(state.copy_text.shown);
        assert!(state.more_capture.shown);

        // With both Labs turned off while a clip is still running, the hoisted
        // stop block shows at the top and the empty middle section stays hidden
        // (no stray duplicate divider).
        let off = enabled_settings(false, false);
        let alone = CaptureMenuState::compute(false, false, true, false, Some(500), &off);
        assert!(!alone.section_shown);
        assert_eq!(
            alone.active_status.as_deref(),
            Some("Recording screen · 00:00")
        );
        assert!(alone.active_stop.shown);
        assert_eq!(alone.button_timer.as_deref(), Some(" 00:00"));
        assert!(!alone.record_screen.shown);
        assert!(!alone.take_screenshot.shown);
        assert!(!alone.more_capture.shown);

        // With recording only, the idle start row gives way to the hoisted stop row.
        let rec_only = enabled_settings(false, true);
        let recording_only =
            CaptureMenuState::compute(false, true, true, false, Some(61_000), &rec_only);
        assert!(recording_only.section_shown);
        assert!(!recording_only.record_screen.shown);
        assert!(recording_only.open_recordings_folder.shown);
        assert_eq!(recording_only.button_timer.as_deref(), Some(" 01:01"));
    }
}
