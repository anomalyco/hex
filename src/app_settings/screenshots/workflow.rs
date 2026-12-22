//! New screenshot workflow preferences shared by the picker, quick-access
//! stack, history overlay and delivery: choices for toolbar position, stack
//! corner, automatic destination, and private-history retention.

use serde::{Deserialize, Serialize};

use super::super::{AppSettings, HotkeyBinding, HotkeySlot, RuntimeHotkey};
use std::sync::{OnceLock, RwLock};

/// Where the selection toolbar rests during capture.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotToolbar {
    #[default]
    Top,
    Bottom,
    Center,
    None,
}

impl ScreenshotToolbar {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 4] = [Self::Top, Self::Bottom, Self::Center, Self::None];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Center => "Center",
            Self::None => "None",
        }
    }

    /// The `hex settings` value, and the serde name saved in
    /// `settings.json`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Center => "center",
            Self::None => "none",
        }
    }
}

/// Which corner the quick-access stack rests in.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotCorner {
    #[default]
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
}

impl ScreenshotCorner {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 4] = [
        Self::BottomLeft,
        Self::BottomRight,
        Self::TopLeft,
        Self::TopRight,
    ];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::BottomLeft => "Bottom left",
            Self::BottomRight => "Bottom right",
            Self::TopLeft => "Top left",
            Self::TopRight => "Top right",
        }
    }

    /// The `hex settings` value, and the serde name saved in
    /// `settings.json`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::BottomLeft => "bottom_left",
            Self::BottomRight => "bottom_right",
            Self::TopLeft => "top_left",
            Self::TopRight => "top_right",
        }
    }
}

/// Which end of the quick-access stack the newest capture rests at.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotStackOrder {
    #[default]
    NewestFirst,
    OldestFirst,
}

impl ScreenshotStackOrder {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 2] = [Self::NewestFirst, Self::OldestFirst];

    /// The `hex settings` value, and the serde name saved in
    /// `settings.json`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::NewestFirst => "newest_first",
            Self::OldestFirst => "oldest_first",
        }
    }

    /// The label the Stack order row shows for the chosen corner: it
    /// always names where the newest capture sits.
    pub const fn label_for_corner(self, corner: ScreenshotCorner) -> &'static str {
        let top = matches!(
            corner,
            ScreenshotCorner::TopLeft | ScreenshotCorner::TopRight
        );
        match (top, self) {
            (true, Self::NewestFirst) | (false, Self::OldestFirst) => "Newest at top",
            (true, Self::OldestFirst) | (false, Self::NewestFirst) => "Newest at bottom",
        }
    }
}

/// Where a capture opens automatically after it is handled.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotDestination {
    #[default]
    None,
    Markup,
    Pin,
}

impl ScreenshotDestination {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 3] = [Self::None, Self::Markup, Self::Pin];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Markup => "Markup",
            Self::Pin => "Pin",
        }
    }

    /// The `hex settings` value, and the serde name saved in
    /// `settings.json`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Markup => "markup",
            Self::Pin => "pin",
        }
    }
}

/// How many days the private screenshot history may keep captures.
pub const SCREENSHOT_HISTORY_DAYS: [u32; 4] = [1, 3, 7, 30];

/// The retention a new screenshot history starts with, in days.
pub const DEFAULT_SCREENSHOT_HISTORY_DAYS: u32 = 7;

/// A saved history retention must be one of [`SCREENSHOT_HISTORY_DAYS`]; a
/// stale value saved by an older build falls back to the 7-day default.
pub(super) fn deserialize_history_days<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let days = u32::deserialize(deserializer)?;
    Ok(normalize_history_days(days))
}

/// `days` when it is an offered retention, else the 7-day default.
pub(super) fn normalize_history_days(days: u32) -> u32 {
    if SCREENSHOT_HISTORY_DAYS.contains(&days) {
        days
    } else {
        DEFAULT_SCREENSHOT_HISTORY_DAYS
    }
}

impl super::ScreenshotSettings {
    /// New screenshot and recording options are developer-build features
    /// until graduated: stable keeps their saved values in the file but uses
    /// the defaults at capture time.
    pub(super) fn restore_dev_defaults(&self) -> Self {
        let defaults = Self::stable_defaults();
        let mut settings = self.clone();
        settings.area_hotkey = defaults.area_hotkey;
        settings.window_hotkey = defaults.window_hotkey;
        settings.screen_hotkey = defaults.screen_hotkey;
        settings.history_hotkey = defaults.history_hotkey;
        settings.history_enabled = defaults.history_enabled;
        settings.history_days = defaults.history_days;
        settings.cursor_info = defaults.cursor_info;
        settings.hide_desktop_icons = defaults.hide_desktop_icons;
        settings.toolbar_position = defaults.toolbar_position;
        settings.stack_corner = defaults.stack_corner;
        settings.stack_order = defaults.stack_order;
        settings.dismiss_hint_shown = defaults.dismiss_hint_shown;
        settings.save_file = defaults.save_file;
        settings.copy_file = defaults.copy_file;
        settings.quick_access = defaults.quick_access;
        settings.auto_close = defaults.auto_close;
        settings.confirm_delete = defaults.confirm_delete;
        settings.destination = defaults.destination;
        settings.record_save_file = defaults.record_save_file;
        settings.record_quick_access = defaults.record_quick_access;
        settings.record_copy_file = defaults.record_copy_file;
        settings.record_open_editor = defaults.record_open_editor;
        settings
    }

    /// Normalize the camera selection and frame shape without touching any
    /// per-take on/off state.
    fn normalized_camera(mut self) -> Self {
        self.record_camera = super::normalize_record_camera(&self.record_camera);
        self.record_camera_frame = super::normalize_record_camera_frame(&self.record_camera_frame);
        self
    }

    /// Options only macOS's capture backend honors: encoding, system audio,
    /// capture kind, quick-access cards, the video editor, the recording
    /// HUD's tile visibility, and camera selection/frame. Windows and Linux
    /// use their fixed backend output and save directly to `folder`, so read
    /// these defaults at capture time while keeping saved values on disk. The
    /// explicit save-file choice is preserved: an imported Save off
    /// preference must never turn into a silent save.
    pub(super) fn restore_unsupported_recording_defaults(&self) -> Self {
        if cfg!(target_os = "macos") {
            return self.clone().normalized_camera();
        }
        let defaults = Self::default();
        let mut settings = self.clone();
        settings.scale_to_1x = defaults.scale_to_1x;
        settings.max_resolution = defaults.max_resolution;
        settings.frame_rate = defaults.frame_rate;
        settings.quality = defaults.quality;
        settings.record_codec = defaults.record_codec;
        settings.record_system_audio = defaults.record_system_audio;
        settings.record_kind = defaults.record_kind;
        settings.record_quick_access = false;
        settings.export_size = defaults.export_size;
        settings.export_folder = defaults.export_folder;
        settings.record_open_editor = defaults.record_open_editor;
        settings.show_clicks = defaults.show_clicks;
        settings.show_shortcuts = defaults.show_shortcuts;
        settings.record_microphone = if self
            .record_microphone
            .trim()
            .eq_ignore_ascii_case(super::RECORD_MICROPHONE_NONE)
        {
            super::RECORD_MICROPHONE_NONE.into()
        } else {
            super::RECORD_MICROPHONE_DEFAULT.into()
        };
        settings.record_camera = defaults.record_camera.clone();
        settings.record_camera_frame = defaults.record_camera_frame.clone();
        settings
    }

    /// Apply dev-only choices at capture time without changing saved preferences.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn for_still(&self) -> Self {
        let still = if crate::dev_build::is_dev_build() {
            let mut still = self.clone();
            still.jpeg_quality = still.jpeg_quality.clamp(1, 100);
            still.timer_seconds = super::normalize_timer_seconds(still.timer_seconds);
            still.window_padding = still.window_padding.min(128);
            still.history_days = normalize_history_days(still.history_days);
            still
        } else {
            let defaults = Self::stable_defaults();
            let mut still = self.restore_dev_defaults();
            still.format = defaults.format;
            still.jpeg_quality = defaults.jpeg_quality;
            still.freeze_screen = defaults.freeze_screen;
            still.timer_seconds = 0;
            still.window_wallpaper = defaults.window_wallpaper;
            still.window_padding = defaults.window_padding;
            still.window_shadow = defaults.window_shadow;
            still.copy_only = defaults.copy_only;
            still.image_1x = defaults.image_1x;
            still
        };
        still.normalized_camera()
    }
}

impl AppSettings {
    /// A developer-build screenshot shortcut while it takes effect: macOS,
    /// Labs › Screenshots on, bound, and sharing no key with another active
    /// shortcut.
    fn active_dev_screenshot_hotkey<'a>(
        &self,
        slot: HotkeySlot,
        binding: Option<&'a HotkeyBinding>,
    ) -> Option<&'a HotkeyBinding> {
        if !cfg!(target_os = "macos") || !crate::dev_build::is_dev_build() || !self.labs.screenshots
        {
            return None;
        }
        binding.filter(|binding| !self.hotkey_in_use(slot, binding))
    }

    /// Captures an area directly, without opening the capture toolbar
    /// (developer builds, macOS, with Labs › Screenshots on).
    pub fn active_screenshot_area_hotkey(&self) -> Option<&HotkeyBinding> {
        self.active_dev_screenshot_hotkey(
            HotkeySlot::ScreenshotArea,
            self.screenshots.area_hotkey.as_ref(),
        )
    }

    /// Opens a highlighted window picker (developer builds, macOS, with Labs ›
    /// Screenshots on).
    pub fn active_screenshot_window_hotkey(&self) -> Option<&HotkeyBinding> {
        self.active_dev_screenshot_hotkey(
            HotkeySlot::ScreenshotWindow,
            self.screenshots.window_hotkey.as_ref(),
        )
    }

    /// Captures the display under the pointer at once (developer builds,
    /// macOS, with Labs › Screenshots on).
    pub fn active_screenshot_screen_hotkey(&self) -> Option<&HotkeyBinding> {
        self.active_dev_screenshot_hotkey(
            HotkeySlot::ScreenshotScreen,
            self.screenshots.screen_hotkey.as_ref(),
        )
    }

    /// Toggles the private screenshot history overlay (developer builds,
    /// macOS, with Labs › Screenshots on). Works while history itself is off so
    /// the overlay can show its disabled state.
    pub fn active_screenshot_history_hotkey(&self) -> Option<&HotkeyBinding> {
        self.active_dev_screenshot_hotkey(
            HotkeySlot::ScreenshotHistory,
            self.screenshots.history_hotkey.as_ref(),
        )
    }

    /// The text shortcut while it takes effect: macOS, a dev build, the Lab
    /// on, bound, and sharing no key with another active shortcut. Annotate
    /// isn't needed: reading text needs no capture. A saved binding of
    /// another shortcut keeps its key, so the text shortcut waits for a
    /// free one.
    pub fn active_screenshot_text_hotkey(&self) -> Option<&HotkeyBinding> {
        self.active_dev_screenshot_hotkey(
            HotkeySlot::ScreenshotText,
            self.screenshots.text_hotkey.as_ref(),
        )
    }

    /// Whether Labs › Screen recording can record: a capture build and its
    /// own Lab on, independent of Annotate and Labs › Screenshots.
    pub fn screenshot_recording_available(&self) -> bool {
        self.screen_recording_on()
    }

    /// Whether Labs › Screen recording is on: its own Lab switch on a capture
    /// build (macOS, Windows or Linux), never inherited from Annotate or Labs
    /// › Screenshots.
    pub fn screen_recording_on(&self) -> bool {
        crate::labs::Feature::ScreenRecording.saved_on(self)
    }
}

/// The direct area shortcut while Labs › Screenshots takes it (macOS,
/// developer builds).
pub fn screenshot_area_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_AREA_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
}

/// The window-picker shortcut while Labs › Screenshots takes it (macOS,
/// developer builds).
pub fn screenshot_window_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_WINDOW_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
}

/// The direct full-screen shortcut while Labs › Screenshots takes it (macOS,
/// developer builds).
pub fn screenshot_screen_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_SCREEN_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
}

/// The private history overlay shortcut while Labs › Screenshots takes it
/// (macOS, developer builds).
pub fn screenshot_history_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_HISTORY_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
}

/// Whether Labs › Screen recording is on in the running app: its own runtime
/// gate on a capture build (macOS, Windows or Linux), independent of Annotate
/// and Labs › Screenshots.
pub fn screen_recording_on() -> bool {
    cfg!(hex_capture) && crate::labs::screen_recording()
}

pub(super) fn apply_workflow_screenshots(settings: &AppSettings) {
    *SCREENSHOT_AREA_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings
        .active_screenshot_area_hotkey()
        .map(HotkeyBinding::runtime);
    *SCREENSHOT_WINDOW_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings
        .active_screenshot_window_hotkey()
        .map(HotkeyBinding::runtime);
    *SCREENSHOT_SCREEN_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings
        .active_screenshot_screen_hotkey()
        .map(HotkeyBinding::runtime);
    *SCREENSHOT_HISTORY_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings
        .active_screenshot_history_hotkey()
        .map(HotkeyBinding::runtime);
}

static SCREENSHOT_AREA_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
static SCREENSHOT_WINDOW_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
static SCREENSHOT_SCREEN_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
static SCREENSHOT_HISTORY_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
