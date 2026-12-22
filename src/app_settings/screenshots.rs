//! Labs › Screenshots' settings: stills on macOS, and screen recordings on
//! macOS, Windows and Linux, with their shortcut, folder, encoding and
//! delivery choices.

use super::*;

#[cfg(test)]
mod camera_tests;
#[cfg(test)]
mod default_tests;
#[cfg(test)]
mod recording_hud_tests;
mod workflow;

/// Recording became its own Lab; legacy settings inherit it only when it was
/// actually available before (Labs › Screenshots and Annotate on).
pub(super) const SCREEN_RECORDING_LAB_MIGRATION: &str = "screen-recording-lab";

#[allow(unused_imports)]
#[cfg(test)]
pub use workflow::SCREENSHOT_HISTORY_DAYS;
pub use workflow::{
    DEFAULT_SCREENSHOT_HISTORY_DAYS, ScreenshotCorner, ScreenshotDestination, ScreenshotStackOrder,
    ScreenshotToolbar, screen_recording_on, screenshot_area_hotkey, screenshot_history_hotkey,
    screenshot_screen_hotkey, screenshot_window_hotkey,
};
use workflow::{apply_workflow_screenshots, deserialize_history_days};

/// What a still screenshot is saved as.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotFormat {
    #[default]
    Png,
    Jpeg,
}

impl ScreenshotFormat {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 2] = [Self::Png, Self::Jpeg];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
        }
    }

    /// The `hex settings` value, and the serde name saved in
    /// `settings.json`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }
}

/// The delays a still screenshot's timer offers, in seconds: Off (0), 2, 3,
/// 5, or 10.
pub const SCREENSHOT_TIMER_SECONDS: [u32; 5] = [0, 2, 3, 5, 10];

/// The timer delay new dev screenshots start with, in seconds.
pub const DEFAULT_SCREENSHOT_TIMER_SECONDS: u32 = 2;

/// Where Labs › Screenshots saves, and the shortcuts that open the capture
/// toolbar or capture directly. The Lab's switch is `labs.screenshots`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ScreenshotSettings {
    /// Opens the capture toolbar: Control-Option-Command-1 by default in
    /// macOS dev builds, Command-Shift-4 in stable macOS builds
    /// (Control-Shift-4 off macOS).
    pub hotkey: HotkeyBinding,
    /// Starts or stops a screen recording: Control-Option-Command-7 by
    /// default in macOS dev builds, Command-Shift-5 in stable macOS builds;
    /// unbound by default on Windows and Linux. `None` turns it off.
    pub record_hotkey: Option<HotkeyBinding>,
    /// Copies the text on screen as text with OCR: Control-Option-Command-3
    /// by default in macOS dev builds, Command-Shift-2 in stable macOS builds
    /// (Control-Shift-2 off macOS). `None` turns it off.
    pub text_hotkey: Option<HotkeyBinding>,
    /// Captures an area directly, without opening the capture toolbar:
    /// Control-Option-Command-2 by default in macOS dev builds, unbound
    /// otherwise. `None` turns it off.
    pub area_hotkey: Option<HotkeyBinding>,
    /// Opens a window picker: Control-Option-Command-4 by default in macOS
    /// dev builds, unbound otherwise. `None` turns it off.
    pub window_hotkey: Option<HotkeyBinding>,
    /// Captures the display under the pointer at once:
    /// Control-Option-Command-5 by default in macOS dev builds, unbound
    /// otherwise. `None` turns it off.
    pub screen_hotkey: Option<HotkeyBinding>,
    /// Toggles the private screenshot history overlay:
    /// Control-Option-Command-6 by default in macOS dev builds, unbound
    /// otherwise. `None` turns it off.
    pub history_hotkey: Option<HotkeyBinding>,
    /// Where screenshots are saved; `None` is `<Pictures>/Hex`
    /// (`~/Pictures/Hex` on macOS).
    pub folder: Option<PathBuf>,
    /// What a still screenshot is saved as: PNG by default.
    pub format: ScreenshotFormat,
    /// A JPEG screenshot's quality, 1 to 100; 90 by default.
    pub jpeg_quality: u32,
    /// The screen holds still while a still screenshot is chosen, so moving
    /// windows and video don't change it.
    pub freeze_screen: bool,
    /// Delay when the picker timer is armed. Zero hides the timer control.
    #[serde(deserialize_with = "deserialize_timer_seconds")]
    pub timer_seconds: u32,
    /// A window screenshot keeps the desktop wallpaper behind it.
    pub window_wallpaper: bool,
    /// Points of desktop kept around a window screenshot; 0 hugs the window.
    pub window_padding: u32,
    /// A window screenshot keeps the window's shadow.
    pub window_shadow: bool,
    /// Dev builds: a still screenshot goes only to the clipboard, without
    /// saving a file in `folder`.
    pub copy_only: bool,
    /// Dev builds: a still screenshot keeps one pixel a point, so a Retina
    /// display shoots at its size in points: a quarter of the pixels.
    /// Independent of `scale_to_1x`, which is for recordings.
    pub image_1x: bool,
    /// Keeps private screenshot originals and previews locally (opt-in).
    pub history_enabled: bool,
    /// How many days private screenshot history keeps captures (1, 3, 7, or
    /// 30; 7 by default).
    #[serde(deserialize_with = "deserialize_history_days")]
    pub history_days: u32,
    /// Shows pointer coordinates and selection dimensions while picking.
    pub cursor_info: bool,
    /// Excludes Finder desktop icons while capturing (opt-in).
    pub hide_desktop_icons: bool,
    /// Where the selection toolbar rests (top by default).
    pub toolbar_position: ScreenshotToolbar,
    /// Which corner the quick-access stack rests in (bottom left by default).
    pub stack_corner: ScreenshotCorner,
    /// Which end of the quick-access stack the newest capture rests at
    /// (newest near the corner by default).
    #[serde(default)]
    pub stack_order: ScreenshotStackOrder,
    /// Saves a still screenshot as a file in `folder`.
    pub save_file: bool,
    /// Copies a still screenshot to the clipboard when captured.
    pub copy_file: bool,
    /// Shows quick-access cards for still screenshots.
    pub quick_access: bool,
    /// A quick-access card left alone closes by itself after 30 seconds (on
    /// by default; macOS dev builds; stable builds read Labs › Auto-close
    /// screenshot cards instead).
    pub auto_close: bool,
    /// Asks before moving a quick-access card's file to Trash (off by default).
    pub confirm_delete: bool,
    /// Shows the one-time notice when a saved quick-access card is first
    /// dismissed (off until it has been shown).
    #[serde(default)]
    pub dismiss_hint_shown: bool,
    /// Where a still screenshot opens automatically (none by default).
    pub destination: ScreenshotDestination,
    /// A recording keeps one pixel a point, so a Retina display records at
    /// its size in points: a quarter of the pixels.
    pub scale_to_1x: bool,
    /// The largest a recording is.
    pub max_resolution: MaxResolution,
    /// A recording's frames a second: 60 or 30.
    pub frame_rate: u32,
    pub quality: RecordingQuality,
    /// What a recording is encoded as.
    pub record_codec: RecordingCodec,
    /// The size the editor last exported a recording at.
    pub export_size: ExportSize,
    /// The folder the editor's Save panel last saved to; `None` starts it
    /// in [`Self::folder`].
    pub export_folder: Option<PathBuf>,
    /// What the recording toolbar records, as last chosen.
    pub record_kind: RecordKind,
    /// The microphone a recording keeps: `none`, `default` (the one
    /// dictation uses), or an input device's name.
    pub record_microphone: String,
    /// The camera a recording uses: `default` (the system default camera) or
    /// a camera's stable ID. Selection only: whether the camera runs is a
    /// per-take choice, never persisted here.
    #[serde(deserialize_with = "deserialize_record_camera")]
    pub record_camera: String,
    /// The camera overlay's frame shape: `circle` (default), `square`, or
    /// `portrait`.
    #[serde(deserialize_with = "deserialize_record_camera_frame")]
    pub record_camera_frame: String,
    /// A recording keeps what the computer plays.
    pub record_system_audio: bool,
    /// Saves a recording as a movie file in `folder`.
    pub record_save_file: bool,
    /// Shows quick-access cards for recordings.
    pub record_quick_access: bool,
    /// Copies a recording's movie file when it finishes.
    pub record_copy_file: bool,
    /// Opens a finished recording in the video editor (off by default).
    pub record_open_editor: bool,
    /// Shows the Click highlights tile on the recording HUD. It only shows or
    /// hides the tile; clicks start off every take and are never turned on by
    /// this preference. On by default.
    pub show_clicks: bool,
    /// Shows the Keyboard shortcuts tile on the recording HUD. It only shows
    /// or hides the tile; keystrokes start off every take and are never turned
    /// on by this preference. On by default.
    pub show_shortcuts: bool,
}

/// A saved timer delay must be one of [`SCREENSHOT_TIMER_SECONDS`]; a stale
/// value saved by an older build falls back to the 2-second default. An
/// explicit 0 is Off and stays Off.
fn deserialize_timer_seconds<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let seconds = u32::deserialize(deserializer)?;
    Ok(normalize_timer_seconds(seconds))
}

/// A saved camera selection normalizes on load: a stale, empty, or malformed
/// value falls back to the default camera.
fn deserialize_record_camera<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let camera = String::deserialize(deserializer)?;
    Ok(normalize_record_camera(&camera))
}

/// A saved camera frame normalizes on load: an unknown value falls back to
/// the circular overlay.
fn deserialize_record_camera_frame<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let frame = String::deserialize(deserializer)?;
    Ok(normalize_record_camera_frame(&frame))
}

/// `seconds` when it is an offered timer delay, else the 2-second default.
fn normalize_timer_seconds(seconds: u32) -> u32 {
    if SCREENSHOT_TIMER_SECONDS.contains(&seconds) {
        seconds
    } else {
        DEFAULT_SCREENSHOT_TIMER_SECONDS
    }
}

impl ScreenshotSettings {
    /// The defaults stable builds and non-Mac builds keep.
    pub(super) fn stable_defaults() -> Self {
        Self {
            hotkey: HotkeyBinding::screenshot_stable_default(),
            record_hotkey: if cfg!(target_os = "macos") {
                Some(HotkeyBinding::screenshot_record_stable_default())
            } else {
                None
            },
            text_hotkey: Some(HotkeyBinding::screenshot_text_stable_default()),
            area_hotkey: None,
            window_hotkey: None,
            screen_hotkey: None,
            history_hotkey: None,
            folder: None,
            format: ScreenshotFormat::Png,
            jpeg_quality: 90,
            freeze_screen: true,
            timer_seconds: DEFAULT_SCREENSHOT_TIMER_SECONDS,
            window_wallpaper: false,
            window_padding: 0,
            window_shadow: false,
            copy_only: false,
            image_1x: false,
            history_enabled: false,
            history_days: DEFAULT_SCREENSHOT_HISTORY_DAYS,
            cursor_info: false,
            hide_desktop_icons: false,
            toolbar_position: ScreenshotToolbar::Top,
            stack_corner: ScreenshotCorner::BottomLeft,
            stack_order: ScreenshotStackOrder::NewestFirst,
            save_file: true,
            copy_file: true,
            quick_access: true,
            auto_close: true,
            confirm_delete: false,
            dismiss_hint_shown: false,
            destination: ScreenshotDestination::None,
            scale_to_1x: false,
            max_resolution: MaxResolution::Original,
            frame_rate: 60,
            quality: RecordingQuality::High,
            record_codec: RecordingCodec::H264,
            export_size: ExportSize::Original,
            export_folder: None,
            record_kind: RecordKind::Area,
            record_microphone: RECORD_MICROPHONE_DEFAULT.into(),
            record_camera: RECORD_CAMERA_DEFAULT.into(),
            record_camera_frame: RECORD_CAMERA_FRAME_CIRCLE.into(),
            record_system_audio: false,
            record_save_file: true,
            record_quick_access: true,
            record_copy_file: false,
            record_open_editor: false,
            show_clicks: true,
            show_shortcuts: true,
        }
    }
}

impl Default for ScreenshotSettings {
    fn default() -> Self {
        if cfg!(target_os = "macos") && crate::dev_build::is_dev_build() {
            let mut settings = Self::stable_defaults();
            settings.hotkey = HotkeyBinding::screenshot_default();
            settings.record_hotkey = Some(HotkeyBinding::screenshot_record_default());
            settings.text_hotkey = Some(HotkeyBinding::screenshot_text_default());
            settings.area_hotkey = HotkeyBinding::screenshot_area_default();
            settings.window_hotkey = HotkeyBinding::screenshot_window_default();
            settings.screen_hotkey = HotkeyBinding::screenshot_screen_default();
            settings.history_hotkey = HotkeyBinding::screenshot_history_default();
            settings
        } else {
            Self::stable_defaults()
        }
    }
}

/// `record_microphone`'s value for no microphone.
pub const RECORD_MICROPHONE_NONE: &str = "none";
/// `record_microphone`'s value for the microphone dictation uses.
pub const RECORD_MICROPHONE_DEFAULT: &str = "default";

/// `record_camera`'s value for the system default camera.
pub const RECORD_CAMERA_DEFAULT: &str = "default";
/// The longest stable camera ID `record_camera` accepts, in bytes.
pub const MAX_RECORD_CAMERA_ID_LEN: usize = 256;
/// The camera overlay frames Settings and `hex settings` offer, in order.
pub const RECORD_CAMERA_FRAME_CHOICES: &[&str] = &[
    RECORD_CAMERA_FRAME_CIRCLE,
    RECORD_CAMERA_FRAME_SQUARE,
    RECORD_CAMERA_FRAME_PORTRAIT,
];
/// `record_camera_frame`'s default: the circular overlay.
pub const RECORD_CAMERA_FRAME_CIRCLE: &str = "circle";
/// The square camera overlay.
pub const RECORD_CAMERA_FRAME_SQUARE: &str = "square";
/// The tall portrait camera overlay.
pub const RECORD_CAMERA_FRAME_PORTRAIT: &str = "portrait";

/// Canonicalizes `record_camera`: `default` (in any case) or a trimmed,
/// non-empty stable camera ID up to [`MAX_RECORD_CAMERA_ID_LEN`] bytes with
/// no control characters. `none`, `on`, `off`, `true`, and `false` are not
/// camera selections: camera on/off is a per-take choice.
pub fn canonical_record_camera(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > MAX_RECORD_CAMERA_ID_LEN
        || value.chars().any(char::is_control)
    {
        return None;
    }
    if value.eq_ignore_ascii_case(RECORD_CAMERA_DEFAULT) {
        return Some(RECORD_CAMERA_DEFAULT.to_owned());
    }
    if ["none", "on", "off", "true", "false"]
        .iter()
        .any(|word| value.eq_ignore_ascii_case(word))
    {
        return None;
    }
    Some(value.to_owned())
}

/// Normalizes a saved `record_camera`: a valid value keeps its canonical
/// form; an empty, malformed, or over-long value falls back to the default
/// camera.
pub fn normalize_record_camera(value: &str) -> String {
    canonical_record_camera(value).unwrap_or_else(|| RECORD_CAMERA_DEFAULT.to_owned())
}

/// Canonicalizes `record_camera_frame`: `circle`, `square`, or `portrait`
/// (in any case).
pub fn canonical_record_camera_frame(value: &str) -> Option<&'static str> {
    let value = value.trim();
    RECORD_CAMERA_FRAME_CHOICES
        .iter()
        .copied()
        .find(|choice| choice.eq_ignore_ascii_case(value))
}

/// Normalizes a saved `record_camera_frame`: a valid frame becomes its
/// canonical lowercase value; anything else falls back to `circle`.
pub fn normalize_record_camera_frame(value: &str) -> String {
    canonical_record_camera_frame(value)
        .unwrap_or(RECORD_CAMERA_FRAME_CIRCLE)
        .to_owned()
}

/// What a recording takes: an area dragged out, a window, or a whole
/// display.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    #[default]
    Area,
    Window,
    Screen,
}

impl RecordKind {
    /// Every choice, in the order the toolbar shows them.
    pub const ALL: [Self; 3] = [Self::Area, Self::Window, Self::Screen];

    /// The English label the toolbar shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Area => "Area",
            Self::Window => "Window",
            Self::Screen => "Full screen",
        }
    }

    /// The `hex settings` value.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Area => "area",
            Self::Window => "window",
            Self::Screen => "screen",
        }
    }

    #[cfg(all(target_os = "macos", hex_capture))]
    pub(crate) const fn flipped(self) -> Self {
        match self {
            Self::Area => Self::Window,
            Self::Window | Self::Screen => Self::Area,
        }
    }

    /// The scope a repeated shortcut steps on to: an area, a window, the
    /// full screen, and round again.
    #[cfg(all(target_os = "macos", hex_capture))]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Area => Self::Window,
            Self::Window => Self::Screen,
            Self::Screen => Self::Area,
        }
    }

    #[cfg(all(target_os = "macos", hex_capture))]
    pub(crate) const fn into_mode(self) -> crate::rune_ui::capture_capsule::flow::Mode {
        use crate::rune_ui::capture_capsule::flow::Mode;
        match self {
            Self::Area => Mode::Area,
            Self::Window => Mode::Window,
            Self::Screen => Mode::Screen,
        }
    }

    #[cfg(all(target_os = "macos", hex_capture))]
    pub(crate) const fn from_mode(
        mode: crate::rune_ui::capture_capsule::flow::Mode,
    ) -> Option<Self> {
        use crate::rune_ui::capture_capsule::flow::Mode;
        match mode {
            Mode::Area => Some(Self::Area),
            Mode::Window => Some(Self::Window),
            Mode::Screen => Some(Self::Screen),
            Mode::Iphone => None,
        }
    }
}

/// The largest a Screenshots recording is, by its long edge.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum MaxResolution {
    #[default]
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "1440p")]
    P1440,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
}

impl MaxResolution {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 4] = [Self::Original, Self::P1440, Self::P1080, Self::P720];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::P1440 => "1440p",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
        }
    }

    /// The `hex settings` value.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::P1440 => "1440p",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
        }
    }

    /// The longest side in pixels, of a 16:9 picture that size; `None`
    /// keeps the source's.
    pub const fn long_edge(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P1440 => Some(2560),
            Self::P1080 => Some(1920),
            Self::P720 => Some(1280),
        }
    }
}

/// What a Screenshots recording is encoded as. Both are hardware encoded
/// with the same Rec. 709 tags, keyframes and rate ceiling.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingCodec {
    /// Plays in place wherever it is dropped: browsers, chat apps and
    /// every player. At most 4096 pixels a side, so a 5K or 6K display
    /// records at 4K.
    #[default]
    H264,
    /// Smaller for the same picture, and every pixel of a 5K or 6K
    /// display; some browsers and chat apps show it only as a download.
    Hevc,
}

impl RecordingCodec {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 2] = [Self::H264, Self::Hevc];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
        }
    }

    /// What the choice is for, beside its name.
    pub const fn hint(self) -> &'static str {
        match self {
            Self::H264 => "Most compatible",
            Self::Hevc => "Smaller, up to 5K",
        }
    }
}

/// How much detail a Screenshots recording keeps: the encoder's quality,
/// and with it the most bits a second a busy picture may take. Measured
/// at constant quality on a 46 s recording with nearly every pixel moving
/// (1920×1016, 30 fps), a worst case: High kept small changing digits
/// crisp (93 MB, 16 Mbit/s), Medium ghosted them while they changed, as a
/// 6 Mbit/s H.264 export does (35 MB, 6.1 Mbit/s), and Low smeared them
/// (21 MB, 3.7 Mbit/s). A mostly still screen takes far less.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingQuality {
    #[default]
    High,
    Medium,
    Low,
}

impl RecordingQuality {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 3] = [Self::High, Self::Medium, Self::Low];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
        }
    }

    /// The encoder's quality, in hundredths. High (0.70) matches
    /// `capture-core`'s measured Retina text knee (`HEVC_QUALITY`).
    pub const fn hundredths(self) -> u8 {
        match self {
            Self::High => 70,
            Self::Medium => 50,
            Self::Low => 30,
        }
    }

    /// Bits a pixel a second at 30 fps, measured on the recording above:
    /// close to the most a screen recording takes at this quality.
    pub const fn bits_per_pixel_second(self) -> f64 {
        match self {
            Self::High => 8.22,
            Self::Medium => 3.12,
            Self::Low => 1.90,
        }
    }
}

/// The size the editor exports a recording at: as recorded, or shrunk.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ExportSize {
    #[default]
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
}

impl ExportSize {
    /// Every choice, in the order the editor shows them.
    pub const ALL: [Self; 3] = [Self::Original, Self::P1080, Self::P720];

    /// The English label the editor shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
        }
    }

    /// The `hex settings` value.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
        }
    }

    /// The longest side in pixels; `None` copies the recording as it is.
    pub const fn long_edge(self) -> Option<u32> {
        match self {
            Self::Original => None,
            Self::P1080 => Some(1920),
            Self::P720 => Some(1280),
        }
    }
}

/// The frame rates Settings and `hex settings` offer for screen recordings.
pub const SCREENSHOT_FRAME_RATES: [u32; 2] = [30, 60];

impl ScreenshotSettings {
    /// The folder screenshots go to: the chosen folder, else
    /// `<Pictures>/Hex` (`~/Pictures/Hex` on macOS).
    pub fn folder(&self) -> PathBuf {
        self.folder
            .clone()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or_else(crate::app_paths::screenshots_dir)
    }

    /// Where the editor's Save panel starts: the folder it last saved to,
    /// while it's there, else [`Self::folder`].
    pub fn export_folder(&self) -> PathBuf {
        self.export_folder
            .clone()
            .filter(|folder| folder.is_dir())
            .unwrap_or_else(|| self.folder())
    }

    /// A recording's frames a second: 60 when asked for more than 45,
    /// else 30.
    pub fn fps(&self) -> u32 {
        if self.frame_rate > 45 { 60 } else { 30 }
    }

    /// How a recording's movie is made.
    #[cfg(hex_capture)]
    pub fn movie_size(&self) -> scrawl_capture::capture::MovieSize {
        scrawl_capture::capture::MovieSize {
            one_x: self.scale_to_1x,
            long_edge: self.max_resolution.long_edge(),
            fps: self.fps(),
            quality: self.quality.hundredths(),
            codec: match self.record_codec {
                RecordingCodec::H264 => scrawl_capture::capture::MovieCodec::H264,
                RecordingCodec::Hevc => scrawl_capture::capture::MovieCodec::Hevc,
            },
            system_audio: self.record_system_audio,
        }
    }
}

impl AppSettings {
    /// Apply the new still defaults once, keeping later choices on reload.
    pub(super) fn migrate_screenshot_defaults(&mut self) {
        // Earlier builds wrote false even when Freeze screen was never touched.
        // Move that default once, then respect later opt-outs.
        if cfg!(target_os = "macos") && !self.has_migration(SCREENSHOT_FREEZE_MIGRATION) {
            self.screenshots.freeze_screen = true;
            self.migrations.push(SCREENSHOT_FREEZE_MIGRATION.into());
        }
        if cfg!(target_os = "macos")
            && crate::dev_build::is_dev_build()
            && !self.has_migration(SCREENSHOT_TIMER_DEFAULT_MIGRATION)
        {
            if self.screenshots.timer_seconds == 0 {
                self.screenshots.timer_seconds = DEFAULT_SCREENSHOT_TIMER_SECONDS;
            }
            self.migrations
                .push(SCREENSHOT_TIMER_DEFAULT_MIGRATION.into());
        }
        // Recording used to be part of Labs › Screenshots and needed Annotate
        // on macOS. Only a Mac upgrade keeps recording active, with its
        // shortcut and preferences, and only when it was actually available
        // before; new settings never get this Lab enabled by default, and
        // other OSes never inherit it from the old shared screenshots switch.
        if cfg!(target_os = "macos") && !self.has_migration(SCREEN_RECORDING_LAB_MIGRATION) {
            #[cfg(hex_capture)]
            if self.labs.screenshots && self.capture.enabled {
                self.labs.screen_recording = true;
            }
            self.migrations.push(SCREEN_RECORDING_LAB_MIGRATION.into());
        }
    }

    /// A record shortcut that shares Annotate's capture or replay shortcut is
    /// cleared where that chord would start an Annotate capture instead of a
    /// recording: always on macOS, whose Annotate shortcuts aren't filtered at
    /// runtime the way the record one is, and on Windows and Linux while
    /// Annotate is on. On macOS with Labs › Screenshots on it is also cleared
    /// when it shares the capture toolbar or an active developer-build
    /// direct-screenshot shortcut, which would otherwise leave both shortcuts
    /// dead while Screen recording is on. The text shortcut never reserves a
    /// key against another shortcut, so a saved record shortcut keeps its
    /// chord and the text shortcut waits. Runs after every repair that can
    /// reset `capture.hotkey`, since a reset puts Annotate back on its default
    /// and the record shortcut may be saved there, and when Labs › Screen
    /// recording turns on while Annotate is on. With Annotate off on Windows
    /// and Linux, recording keeps its configured shortcut.
    #[cfg(hex_capture)]
    pub(crate) fn clear_record_shortcut_sharing_capture(&mut self) {
        let shared = self
            .screenshots
            .record_hotkey
            .as_ref()
            .is_some_and(|record| {
                let capture = record.overlaps(&self.capture.hotkey)
                    && (cfg!(target_os = "macos") || self.capture.enabled);
                let replay = cfg!(target_os = "macos")
                    && self
                        .capture
                        .replay_hotkey
                        .as_ref()
                        .is_some_and(|replay| record.overlaps(replay));
                let screenshot = cfg!(target_os = "macos")
                    && self.labs.screenshots
                    && (record.overlaps(&self.screenshots.hotkey)
                        || (crate::dev_build::is_dev_build()
                            && [
                                &self.screenshots.area_hotkey,
                                &self.screenshots.window_hotkey,
                                &self.screenshots.screen_hotkey,
                                &self.screenshots.history_hotkey,
                            ]
                            .into_iter()
                            .flatten()
                            .any(|shortcut| record.overlaps(shortcut))));
                capture || replay || screenshot
            });
        if shared {
            tracing::warn!(
                "cleared a record shortcut that shares Annotate's capture or Screenshots' shortcut"
            );
            self.screenshots.record_hotkey = None;
        }
    }

    /// The capture toolbar shortcut while it takes effect: macOS, the Lab on,
    /// and sharing no key with another active shortcut.
    pub fn active_screenshot_hotkey(&self) -> Option<&HotkeyBinding> {
        (cfg!(target_os = "macos") && self.labs.screenshots)
            .then_some(&self.screenshots.hotkey)
            .filter(|binding| !self.hotkey_in_use(HotkeySlot::Screenshot, binding))
    }

    /// The record shortcut while it takes effect: a capture build, Labs ›
    /// Screen recording on, bound, and sharing no key with another active
    /// shortcut. Independent of Annotate and Labs › Screenshots. On Windows
    /// and Linux Save file must be on, so an imported save-off preference
    /// keeps the shortcut inactive until the user turns Save file on; the Lab
    /// itself stays available for the window to offer that fix.
    pub fn active_screenshot_record_hotkey(&self) -> Option<&HotkeyBinding> {
        if !self.screenshot_recording_available() {
            return None;
        }
        if !cfg!(target_os = "macos") && !self.screenshots.record_save_file {
            return None;
        }
        self.screenshots
            .record_hotkey
            .as_ref()
            .filter(|binding| !self.hotkey_in_use(HotkeySlot::ScreenshotRecord, binding))
    }

    /// Labs › Unified capture's Annotate shortcut while it takes effect:
    /// ⌘⇧6, beside ⌘⇧4 and ⌘⇧5, with Annotate and Labs › Screenshots on, and
    /// a dev build's unified bar or a stable build's saved switch. It's never
    /// saved or chosen, so any shortcut of the user's on that chord keeps it,
    /// in use or not.
    pub fn active_screenshot_annotate_hotkey(&self) -> Option<HotkeyBinding> {
        #[cfg(hex_capture)]
        let capture = self.capture_on();
        #[cfg(not(hex_capture))]
        let capture = false;
        if !cfg!(target_os = "macos")
            || !self.labs.screenshots
            || !capture
            || !crate::labs::unified_picker(self.labs.unified_capture)
        {
            return None;
        }
        let binding = annotate_binding();
        let taken = HotkeySlot::all_in(self)
            .filter_map(|slot| slot.get(self))
            .any(|other| binding.overlaps(other));
        (!taken).then_some(binding)
    }
}

/// The saved screenshot settings, with every choice made but not saved yet.
pub fn screenshot_settings() -> ScreenshotSettings {
    // Held while reading, so a choice is either still pending or already in
    // what was saved and applied.
    let pending = lock_pending();
    let mut settings = SCREENSHOT_SETTINGS
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    for choice in pending.iter() {
        choice(&mut settings);
    }
    effective_screenshot_settings(settings, crate::dev_build::is_dev_build())
}

/// The effective screenshot settings for a capture: stable builds keep the
/// saved file and apply their dev defaults, while Windows and Linux preserve
/// an explicit Save off choice and ignore options their backend lacks.
fn effective_screenshot_settings(
    mut settings: ScreenshotSettings,
    dev_build: bool,
) -> ScreenshotSettings {
    let saved_save_file = settings.record_save_file;
    if !dev_build {
        settings = settings.restore_dev_defaults();
    }
    if !cfg!(target_os = "macos") {
        settings.record_save_file = saved_save_file;
    }
    settings.restore_unsupported_recording_defaults()
}

/// A change to the screenshot settings made before it's saved.
pub type ScreenshotChoice = Arc<dyn Fn(&mut ScreenshotSettings) + Send + Sync>;

static PENDING: std::sync::Mutex<Vec<ScreenshotChoice>> = std::sync::Mutex::new(Vec::new());

fn lock_pending() -> std::sync::MutexGuard<'static, Vec<ScreenshotChoice>> {
    PENDING.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(target_os = "macos")]
/// Shows `choice` in [`screenshot_settings`] at once, until it's saved.
pub fn queue_screenshot_choice(choice: ScreenshotChoice) {
    lock_pending().push(choice);
}

#[cfg(target_os = "macos")]
/// The choices waiting to be saved, oldest first.
pub fn pending_screenshot_choices() -> Vec<ScreenshotChoice> {
    lock_pending().clone()
}

#[cfg(target_os = "macos")]
/// Forgets the oldest `count` pending choices, once they're saved (or
/// can't be).
pub fn settle_screenshot_choices(count: usize) {
    let mut pending = lock_pending();
    let count = count.min(pending.len());
    pending.drain(..count);
}

/// The capture toolbar shortcut the session tap takes, while the Lab is on.
pub fn screenshot_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
}

/// Command-Shift-6, the key after the stable screenshot and record
/// shortcuts' chords.
fn annotate_binding() -> HotkeyBinding {
    HotkeyBinding {
        key: Some(super::HotkeyKey {
            code: 22,
            label: "6".into(),
        }),
        ..HotkeyBinding::screenshot_stable_default()
    }
}

/// Labs › Unified capture's Annotate shortcut the session tap takes, while
/// it takes effect.
pub fn screenshot_annotate_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_ANNOTATE_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
}

/// The runtime record shortcut: the ordinary active binding, and the saved
/// binding kept for stopping a HUD recording after the Labs turn off.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RecordHotkey {
    active: Option<RuntimeHotkey>,
    stop_only: Option<RuntimeHotkey>,
}

impl RecordHotkey {
    fn for_settings(settings: &AppSettings) -> Self {
        let active = settings
            .active_screenshot_record_hotkey()
            .map(HotkeyBinding::runtime);
        let stop_only = if settings.screenshot_recording_available() {
            None
        } else {
            settings
                .screenshots
                .record_hotkey
                .as_ref()
                .filter(|binding| !settings.hotkey_in_use(HotkeySlot::ScreenshotRecord, binding))
                .map(HotkeyBinding::runtime)
        };
        Self { active, stop_only }
    }

    /// The ordinary active shortcut wins; the stop-only fallback exists only
    /// while a HUD recording is still running.
    fn selected(self, hud_recording: bool) -> Option<RuntimeHotkey> {
        self.active
            .or(if hud_recording { self.stop_only } else { None })
    }
}

fn recording_hud_recording_active() -> bool {
    #[cfg(all(target_os = "macos", hex_capture))]
    {
        crate::screenshots::hud::is_recording()
    }
    #[cfg(not(all(target_os = "macos", hex_capture)))]
    {
        false
    }
}

/// The record shortcut the session tap takes, while it takes effect. When
/// Labs turn off during an active HUD recording, the saved binding stays
/// available for stopping only; it is not returned once no HUD recording runs.
pub fn screenshot_record_hotkey() -> Option<RuntimeHotkey> {
    let runtime = *SCREENSHOT_RECORD_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner());
    if runtime.active.is_some() {
        return runtime.active;
    }
    runtime.stop_only?;
    runtime.selected(recording_hud_recording_active())
}

/// The text (OCR) shortcut the session tap takes, while it takes effect;
/// Labs › Screenshots' tap reads it beside the screenshot and record
/// shortcuts.
pub fn screenshot_text_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_TEXT_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
}

/// The formatted text (OCR) shortcut label for notices, while the shortcut
/// takes effect.
pub fn screenshot_text_hotkey_label() -> Option<String> {
    SCREENSHOT_TEXT_HOTKEY_LABEL
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

pub(super) fn apply_screenshots(settings: &AppSettings) {
    let record_hotkey = RecordHotkey::for_settings(settings);
    *SCREENSHOT_ANNOTATE_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings
        .active_screenshot_annotate_hotkey()
        .as_ref()
        .map(HotkeyBinding::runtime);
    *SCREENSHOT_RECORD_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = record_hotkey;
    let text_hotkey = settings.active_screenshot_text_hotkey();
    *SCREENSHOT_TEXT_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = text_hotkey.map(HotkeyBinding::runtime);
    let separator = if cfg!(target_os = "macos") { "" } else { "+" };
    *SCREENSHOT_TEXT_HOTKEY_LABEL
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = text_hotkey
        .map(|binding| binding.keycaps().join(separator))
        .filter(|label| !label.is_empty());
    apply_workflow_screenshots(settings);
    *SCREENSHOT_SETTINGS
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings.screenshots.clone();
    *SCREENSHOT_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings
        .active_screenshot_hotkey()
        .map(HotkeyBinding::runtime);
    // Private screenshot history is mac + capture only, dev-only until
    // graduated, and needs Labs › Screenshots on. The saved retention is
    // always applied so turning history off or running stable keeps the
    // user's saved days ready for when collection is available.
    #[cfg(all(target_os = "macos", hex_capture))]
    crate::history::captures::archive_configure(
        crate::labs::screenshots()
            && crate::dev_build::is_dev_build()
            && settings.screenshots.history_enabled,
        settings.screenshots.history_days,
    );
}

static SCREENSHOT_SETTINGS: OnceLock<RwLock<ScreenshotSettings>> = OnceLock::new();
static SCREENSHOT_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
static SCREENSHOT_RECORD_HOTKEY: OnceLock<RwLock<RecordHotkey>> = OnceLock::new();
static SCREENSHOT_TEXT_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
static SCREENSHOT_TEXT_HOTKEY_LABEL: OnceLock<RwLock<Option<String>>> = OnceLock::new();
static SCREENSHOT_ANNOTATE_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();

#[cfg(test)]
mod tests {
    use super::*;

    fn dev_mac_defaults() -> bool {
        cfg!(target_os = "macos") && crate::dev_build::is_dev_build()
    }

    #[test]
    #[cfg(all(target_os = "macos", hex_capture))]
    fn unified_captures_annotate_shortcut_follows_screenshots_on_dev_and_its_switch_on_stable() {
        let mut settings = AppSettings::default();
        settings.labs.screenshots = true;
        settings.capture.enabled = true;
        // A dev build carries ⌘⇧6 with Screenshots, without writing its switch.
        assert!(!settings.labs.unified_capture);
        let six = settings
            .active_screenshot_annotate_hotkey()
            .expect("⌘⇧6 while Screenshots and Annotate are on");
        assert_eq!(six.key.as_ref().map(|key| key.code), Some(22));
        assert_eq!(
            six.modifiers,
            HotkeyModifiers {
                command: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..HotkeyModifiers::default()
            }
        );
        assert!(!six.overlaps(&settings.screenshots.hotkey));
        assert!(!six.overlaps(settings.screenshots.record_hotkey.as_ref().unwrap()));
        assert!(
            !settings.labs.unified_capture,
            "the saved switch is untouched"
        );

        // A stable build keeps Labs › Unified capture's own switch.
        {
            let _stable = crate::dev_build::pretend_stable();
            assert_eq!(settings.active_screenshot_annotate_hotkey(), None);
            let mut stable_on = AppSettings::default();
            stable_on.labs.screenshots = true;
            stable_on.labs.unified_capture = true;
            stable_on.capture.enabled = true;
            assert_eq!(
                stable_on.active_screenshot_annotate_hotkey(),
                Some(six.clone())
            );
            assert!(
                stable_on.labs.unified_capture,
                "the saved switch is untouched"
            );
        }

        // A recording is an Annotate capture, and so is this.
        settings.capture.enabled = false;
        assert_eq!(settings.active_screenshot_annotate_hotkey(), None);
        settings.capture.enabled = true;

        // The user's own shortcut on that chord keeps it.
        settings.screenshots.record_hotkey = Some(six);
        assert_eq!(settings.active_screenshot_annotate_hotkey(), None);
    }

    #[test]
    fn the_text_shortcut_uses_the_build_default_and_saved_files_keep_their_choice() {
        let defaults = ScreenshotSettings::default();
        let text = defaults
            .text_hotkey
            .clone()
            .expect("the text shortcut is on by default");
        assert_eq!(text, HotkeyBinding::screenshot_text_default());
        if cfg!(target_os = "macos") && crate::dev_build::is_dev_build() {
            assert_eq!(text.key.as_ref().map(|key| key.code), Some(20));
            assert!(text.modifiers.control.is_some());
            assert!(text.modifiers.option.is_some());
            assert!(text.modifiers.command.is_some());
            assert!(text.modifiers.shift.is_none());
        } else if cfg!(target_os = "macos") {
            assert_eq!(text.key.as_ref().map(|key| key.code), Some(19));
            assert!(text.modifiers.command.is_some());
            assert!(text.modifiers.shift.is_some());
        }
        // The three Screenshots shortcuts never share a key by default.
        assert!(!text.overlaps(&defaults.hotkey));
        assert_eq!(
            defaults.record_hotkey,
            if cfg!(target_os = "macos") {
                Some(HotkeyBinding::screenshot_record_default())
            } else {
                None
            }
        );
        if let Some(record) = defaults.record_hotkey.as_ref() {
            assert!(!text.overlaps(record));
        }

        // A file saved before the text shortcut existed takes the default;
        // one that turned it off stays off.
        let saved: ScreenshotSettings = serde_json::from_str(r#"{"quality":"low"}"#).unwrap();
        assert_eq!(
            saved.text_hotkey,
            Some(HotkeyBinding::screenshot_text_default())
        );
        let off = ScreenshotSettings {
            text_hotkey: None,
            ..ScreenshotSettings::default()
        };
        let json = serde_json::to_value(&off).unwrap();
        assert_eq!(json["text_hotkey"], serde_json::Value::Null);
        let reloaded: ScreenshotSettings = serde_json::from_value(json).unwrap();
        assert_eq!(reloaded.text_hotkey, None);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_text_shortcut_needs_a_dev_build_and_the_lab_and_reads_text_without_annotate() {
        let mut settings = AppSettings::default();
        assert_eq!(
            settings.active_screenshot_text_hotkey(),
            None,
            "the Lab is off"
        );
        settings.labs.screenshots = true;
        let text = settings
            .screenshots
            .text_hotkey
            .clone()
            .expect("bound by default");
        assert_eq!(settings.active_screenshot_text_hotkey(), Some(&text));

        // Turned off, nothing matches it.
        settings.screenshots.text_hotkey = None;
        assert_eq!(settings.active_screenshot_text_hotkey(), None);
        settings.screenshots.text_hotkey = Some(text.clone());

        // A stable build keeps the saved shortcut but never runs it.
        {
            let _stable = crate::dev_build::pretend_stable();
            assert_eq!(settings.active_screenshot_text_hotkey(), None);
        }

        // With the Lab off, the saved shortcut waits.
        settings.labs.screenshots = false;
        assert_eq!(settings.active_screenshot_text_hotkey(), None);
        assert_eq!(settings.screenshots.text_hotkey, Some(text));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn an_existing_saved_shortcut_keeps_its_key_over_the_text_shortcut() {
        let mut settings = AppSettings::default();
        settings.labs.screenshots = true;
        let text = settings
            .screenshots
            .text_hotkey
            .clone()
            .expect("bound by default");
        assert_eq!(settings.active_screenshot_text_hotkey(), Some(&text));

        // The user's own shortcut on the text chord wins, and the text
        // shortcut stays saved for when the key frees up.
        settings.raw_dictation_hotkey = Some(text.clone());
        assert_eq!(settings.active_screenshot_text_hotkey(), None);
        assert_eq!(settings.screenshots.text_hotkey, Some(text.clone()));

        settings.raw_dictation_hotkey = None;
        assert_eq!(settings.active_screenshot_text_hotkey(), Some(&text));

        // The text shortcut is the lower priority: it never makes another
        // shortcut's chord in use.
        assert!(!settings.hotkey_in_use(HotkeySlot::RawDictation, &text));
        assert!(!settings.hotkey_in_use(HotkeySlot::Dictation, &text));
    }

    #[test]
    fn a_recording_defaults_to_60_fps_h264_and_saved_choices_load_as_they_were() {
        let defaults = ScreenshotSettings::default();
        assert_eq!((defaults.frame_rate, defaults.fps()), (60, 60));
        assert_eq!(defaults.record_codec, RecordingCodec::H264);
        assert!(!defaults.scale_to_1x);

        // A file saved before the codec could be chosen, at the old 30 fps default: its frame
        // rate is the user's, and the codec is the new default.
        let saved: ScreenshotSettings =
            serde_json::from_str(r#"{"frame_rate":30,"scale_to_1x":true,"quality":"medium"}"#)
                .unwrap();
        assert_eq!((saved.frame_rate, saved.scale_to_1x), (30, true));
        assert_eq!(saved.quality, RecordingQuality::Medium);
        assert_eq!(saved.record_codec, RecordingCodec::H264);
        // One with neither takes both defaults.
        let empty: ScreenshotSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(
            (empty.frame_rate, empty.record_codec),
            (60, RecordingCodec::H264)
        );

        let hevc = ScreenshotSettings {
            record_codec: RecordingCodec::Hevc,
            ..defaults
        };
        let json = serde_json::to_value(&hevc).unwrap();
        assert_eq!(json["record_codec"], "hevc");
        assert_eq!(
            serde_json::from_value::<ScreenshotSettings>(json).unwrap(),
            hevc
        );
        assert_eq!(
            RecordingCodec::ALL.map(|codec| serde_json::to_value(codec).unwrap()),
            ["h264", "hevc"],
            "the values `hex settings` takes are the saved names"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn screenshot_freeze_migrates_the_old_default_only_once() {
        let mut settings = AppSettings::default();
        settings
            .migrations
            .retain(|id| id != SCREENSHOT_FREEZE_MIGRATION);
        settings.screenshots.freeze_screen = false;
        settings.migrate_screenshot_defaults();
        assert!(settings.screenshots.freeze_screen);
        settings.screenshots.freeze_screen = false;
        settings.migrate_screenshot_defaults();
        assert!(!settings.screenshots.freeze_screen);
    }

    #[test]
    fn a_still_screenshot_defaults_to_png_and_saved_files_without_the_options_still_load() {
        let defaults = ScreenshotSettings::default();
        assert_eq!(defaults.format, ScreenshotFormat::Png);
        assert_eq!(defaults.jpeg_quality, 90);
        assert!(defaults.freeze_screen);
        assert_eq!(defaults.timer_seconds, 2);
        assert!(!defaults.window_wallpaper);
        assert_eq!(defaults.window_padding, 0);
        assert!(!defaults.window_shadow);
        assert!(!defaults.copy_only);
        assert!(!defaults.image_1x);

        // A file saved before these options could be chosen loads their
        // defaults and keeps what it had.
        let saved: ScreenshotSettings = serde_json::from_str(r#"{"quality":"low"}"#).unwrap();
        assert_eq!(saved.timer_seconds, 2);
        assert_eq!(saved.quality, RecordingQuality::Low);
        assert_eq!(saved.format, ScreenshotFormat::Png);
        assert_eq!(saved.jpeg_quality, 90);
        assert!(saved.freeze_screen);
        assert!(!saved.window_wallpaper);
        assert_eq!(saved.window_padding, 0);
        assert!(!saved.window_shadow);
        assert!(!saved.copy_only);
        assert!(!saved.image_1x);

        let jpeg = ScreenshotSettings {
            format: ScreenshotFormat::Jpeg,
            jpeg_quality: 72,
            ..defaults
        };
        let json = serde_json::to_value(&jpeg).unwrap();
        assert_eq!(json["format"], "jpeg");
        assert_eq!(json["jpeg_quality"], 72);
        assert_eq!(
            serde_json::from_value::<ScreenshotSettings>(json).unwrap(),
            jpeg
        );
        assert_eq!(
            ScreenshotFormat::ALL.map(|format| serde_json::to_value(format).unwrap()),
            ["png", "jpeg"],
            "the values `hex settings` takes are the saved names"
        );
        assert_eq!(
            ScreenshotFormat::ALL.map(ScreenshotFormat::id),
            ["png", "jpeg"]
        );
        assert_eq!(
            ScreenshotFormat::ALL.map(ScreenshotFormat::name),
            ["PNG", "JPEG"]
        );
    }

    #[test]
    fn saved_timer_delays_keep_off_and_supported_values_and_normalize_stale_ones() {
        for seconds in SCREENSHOT_TIMER_SECONDS {
            let saved: ScreenshotSettings =
                serde_json::from_str(&format!(r#"{{"timer_seconds":{seconds}}}"#)).unwrap();
            assert_eq!(saved.timer_seconds, seconds);
        }
        // Stale delays from an older build fall back to the 2-second default,
        // and a file without the field takes the new default too.
        for stale in [1, 4, 6, 7, 20, 30, 60, 61] {
            let saved: ScreenshotSettings =
                serde_json::from_str(&format!(r#"{{"timer_seconds":{stale}}}"#)).unwrap();
            assert_eq!(saved.timer_seconds, 2, "{stale}");
        }
        let missing: ScreenshotSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.timer_seconds, 2);
    }

    #[test]
    fn for_still_keeps_the_new_options_in_a_dev_build_and_defaults_only_them_in_a_stable_one() {
        let saved = ScreenshotSettings {
            folder: Some(std::env::temp_dir().join("for-still")),
            format: ScreenshotFormat::Jpeg,
            jpeg_quality: 55,
            freeze_screen: false,
            timer_seconds: 10,
            window_wallpaper: true,
            window_padding: 24,
            window_shadow: true,
            copy_only: true,
            image_1x: true,
            history_enabled: true,
            history_days: 30,
            cursor_info: true,
            hide_desktop_icons: true,
            toolbar_position: ScreenshotToolbar::None,
            stack_corner: ScreenshotCorner::TopRight,
            save_file: false,
            copy_file: false,
            quick_access: false,
            destination: ScreenshotDestination::Pin,
            area_hotkey: Some(HotkeyBinding::screenshot_default()),
            scale_to_1x: true,
            frame_rate: 30,
            quality: RecordingQuality::Low,
            record_codec: RecordingCodec::Hevc,
            record_save_file: false,
            record_quick_access: false,
            record_copy_file: true,
            record_open_editor: true,
            ..ScreenshotSettings::default()
        };
        assert_eq!(
            saved.for_still(),
            saved,
            "a dev build takes the new options as saved"
        );
        let off = ScreenshotSettings {
            timer_seconds: 0,
            ..ScreenshotSettings::default()
        };
        assert_eq!(
            off.for_still().timer_seconds,
            0,
            "an explicit Off stays off in a dev build"
        );
        let stale = ScreenshotSettings {
            timer_seconds: 60,
            ..ScreenshotSettings::default()
        };
        assert_eq!(
            stale.for_still().timer_seconds,
            2,
            "a stale delay takes the new default"
        );

        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let _stable = crate::dev_build::pretend_stable();
            let still = saved.for_still();
            assert_eq!(still.format, ScreenshotFormat::Png);
            assert_eq!(still.jpeg_quality, 90);
            assert!(still.freeze_screen);
            assert_eq!(still.timer_seconds, 0);
            assert!(!still.window_wallpaper);
            assert_eq!(still.window_padding, 0);
            assert!(!still.window_shadow);
            assert!(!still.copy_only);
            assert!(!still.image_1x);
            assert!(!still.history_enabled);
            assert_eq!(still.history_days, 7);
            assert!(!still.cursor_info);
            assert!(!still.hide_desktop_icons);
            assert_eq!(still.toolbar_position, ScreenshotToolbar::Top);
            assert_eq!(still.stack_corner, ScreenshotCorner::BottomLeft);
            assert!(still.save_file && still.copy_file && still.quick_access);
            assert_eq!(still.destination, ScreenshotDestination::None);
            assert!(still.record_save_file && still.record_quick_access);
            assert!(!still.record_copy_file && !still.record_open_editor);
            assert!(still.area_hotkey.is_none());
            assert!(still.window_hotkey.is_none());
            assert!(still.screen_hotkey.is_none());
            assert!(still.history_hotkey.is_none());

            // Every preference stable had before these options is kept.
            assert_eq!(still.folder, saved.folder);
            assert_eq!(still.scale_to_1x, saved.scale_to_1x);
            assert_eq!(still.frame_rate, saved.frame_rate);
            assert_eq!(still.quality, saved.quality);
            assert_eq!(still.record_codec, saved.record_codec);
            assert_eq!(still.hotkey, saved.hotkey);
            assert_eq!(still.record_hotkey, saved.record_hotkey);
            assert_eq!(still.text_hotkey, saved.text_hotkey);
            assert_eq!(still.record_microphone, saved.record_microphone);
            assert_eq!(still.record_system_audio, saved.record_system_audio);
        }
    }

    #[test]
    fn copy_only_and_image_1x_are_still_options_independent_of_recording_scale_to_1x() {
        let defaults = ScreenshotSettings::default();
        assert!(!defaults.copy_only);
        assert!(!defaults.image_1x);
        assert!(!defaults.scale_to_1x);

        let saved: ScreenshotSettings =
            serde_json::from_str(r#"{"copy_only":true,"image_1x":true,"scale_to_1x":true}"#)
                .unwrap();
        assert!(saved.copy_only);
        assert!(saved.image_1x);
        assert!(saved.scale_to_1x);
        let json = serde_json::to_value(&saved).unwrap();
        assert_eq!(json["copy_only"], true);
        assert_eq!(json["image_1x"], true);
        assert_eq!(
            serde_json::from_value::<ScreenshotSettings>(json).unwrap(),
            saved
        );

        // The recording's 1x choice never turns on a still's.
        let recording_only: ScreenshotSettings =
            serde_json::from_str(r#"{"scale_to_1x":true}"#).unwrap();
        assert!(!recording_only.copy_only);
        assert!(!recording_only.image_1x);
        assert!(recording_only.scale_to_1x);

        // A still's 1x choice never changes the recording's.
        let still_only = ScreenshotSettings {
            image_1x: true,
            ..ScreenshotSettings::default()
        };
        assert!(still_only.image_1x);
        assert!(!still_only.scale_to_1x);

        let dev = saved.for_still();
        assert!(dev.copy_only);
        assert!(dev.image_1x);
        assert!(dev.scale_to_1x);

        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let _stable = crate::dev_build::pretend_stable();
            let still = saved.for_still();
            assert!(!still.copy_only);
            assert!(!still.image_1x);
            assert!(still.scale_to_1x, "stable keeps the recording option");
        }
    }

    #[test]
    fn default_folder_resolves_to_pictures_hex_and_custom_folder_overrides() {
        let mut settings = ScreenshotSettings::default();
        assert_eq!(settings.folder, None);
        let default_folder = settings.folder();
        assert_eq!(default_folder, crate::app_paths::screenshots_dir());
        assert_eq!(
            default_folder.file_name().and_then(|n| n.to_str()),
            Some("Hex")
        );
        assert_eq!(
            default_folder
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            crate::app_paths::pictures_dir()
                .file_name()
                .and_then(|n| n.to_str())
        );
        assert_ne!(
            default_folder.file_name().and_then(|n| n.to_str()),
            Some("Desktop")
        );
        assert_eq!(settings.export_folder(), default_folder);

        // An empty path in JSON falls back to the default folder rather than cwd.
        settings.folder = Some(PathBuf::new());
        assert_eq!(settings.folder(), default_folder);

        // An explicit custom folder is preserved untouched across serde round-trips.
        let custom = std::env::temp_dir().join("custom-screenshots-folder");
        settings.folder = Some(custom.clone());
        assert_eq!(settings.folder(), custom);
        let json = serde_json::to_string(&settings).unwrap();
        let reloaded: ScreenshotSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(reloaded.folder, Some(custom.clone()));
        assert_eq!(reloaded.folder(), custom);
    }

    #[test]
    fn new_screenshot_options_default_round_trip_and_normalize_history_days() {
        let defaults = ScreenshotSettings::default();
        if dev_mac_defaults() {
            assert!(defaults.area_hotkey.is_some());
            assert!(defaults.window_hotkey.is_some());
            assert!(defaults.screen_hotkey.is_some());
            assert!(defaults.history_hotkey.is_some());
        } else {
            assert!(defaults.area_hotkey.is_none());
            assert!(defaults.window_hotkey.is_none());
            assert!(defaults.screen_hotkey.is_none());
            assert!(defaults.history_hotkey.is_none());
        }
        assert!(!defaults.history_enabled);
        assert_eq!(defaults.history_days, 7);
        assert!(!defaults.cursor_info);
        assert!(!defaults.hide_desktop_icons);
        assert_eq!(defaults.toolbar_position, ScreenshotToolbar::Top);
        assert_eq!(defaults.stack_corner, ScreenshotCorner::BottomLeft);
        assert!(defaults.save_file && defaults.copy_file && defaults.quick_access);
        assert_eq!(defaults.destination, ScreenshotDestination::None);
        assert!(!defaults.confirm_delete);
        assert!(defaults.record_save_file && defaults.record_quick_access);
        assert!(!defaults.record_copy_file && !defaults.record_open_editor);

        assert_eq!(
            ScreenshotToolbar::ALL,
            [
                ScreenshotToolbar::Top,
                ScreenshotToolbar::Bottom,
                ScreenshotToolbar::Center,
                ScreenshotToolbar::None,
            ]
        );
        assert_eq!(
            ScreenshotToolbar::ALL.map(ScreenshotToolbar::id),
            ["top", "bottom", "center", "none"]
        );
        assert_eq!(
            ScreenshotToolbar::ALL.map(ScreenshotToolbar::name),
            ["Top", "Bottom", "Center", "None"]
        );
        assert_eq!(
            ScreenshotToolbar::ALL.map(|toolbar| serde_json::to_value(toolbar).unwrap()),
            ["top", "bottom", "center", "none"]
        );

        assert_eq!(
            ScreenshotCorner::ALL,
            [
                ScreenshotCorner::BottomLeft,
                ScreenshotCorner::BottomRight,
                ScreenshotCorner::TopLeft,
                ScreenshotCorner::TopRight,
            ]
        );
        assert_eq!(
            ScreenshotCorner::ALL.map(ScreenshotCorner::id),
            ["bottom_left", "bottom_right", "top_left", "top_right"]
        );
        assert_eq!(
            ScreenshotCorner::ALL.map(ScreenshotCorner::name),
            ["Bottom left", "Bottom right", "Top left", "Top right"]
        );
        assert_eq!(
            ScreenshotCorner::ALL.map(|corner| serde_json::to_value(corner).unwrap()),
            ["bottom_left", "bottom_right", "top_left", "top_right"]
        );

        assert_eq!(
            ScreenshotDestination::ALL,
            [
                ScreenshotDestination::None,
                ScreenshotDestination::Markup,
                ScreenshotDestination::Pin,
            ]
        );
        assert_eq!(
            ScreenshotDestination::ALL.map(ScreenshotDestination::id),
            ["none", "markup", "pin"]
        );
        assert_eq!(
            ScreenshotDestination::ALL.map(ScreenshotDestination::name),
            ["None", "Markup", "Pin"]
        );
        assert_eq!(
            ScreenshotDestination::ALL
                .map(|destination| serde_json::to_value(destination).unwrap()),
            ["none", "markup", "pin"]
        );

        for days in SCREENSHOT_HISTORY_DAYS {
            let saved: ScreenshotSettings =
                serde_json::from_str(&format!(r#"{{"history_days":{days}}}"#)).unwrap();
            assert_eq!(saved.history_days, days);
        }
        for stale in [0, 2, 5, 14, 31, 60] {
            let saved: ScreenshotSettings =
                serde_json::from_str(&format!(r#"{{"history_days":{stale}}}"#)).unwrap();
            assert_eq!(saved.history_days, 7, "{stale}");
        }
        let missing: ScreenshotSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.history_days, 7);

        let custom = ScreenshotSettings {
            area_hotkey: Some(HotkeyBinding::screenshot_text_default()),
            window_hotkey: Some(HotkeyBinding::screenshot_default()),
            screen_hotkey: None,
            history_hotkey: Some(HotkeyBinding::screenshot_text_default()),
            history_enabled: true,
            history_days: 30,
            cursor_info: true,
            hide_desktop_icons: true,
            toolbar_position: ScreenshotToolbar::Center,
            stack_corner: ScreenshotCorner::TopLeft,
            save_file: false,
            copy_file: false,
            quick_access: false,
            confirm_delete: true,
            destination: ScreenshotDestination::Markup,
            record_save_file: false,
            record_quick_access: false,
            record_copy_file: true,
            record_open_editor: true,
            ..ScreenshotSettings::default()
        };
        let json = serde_json::to_value(&custom).unwrap();
        assert_eq!(json["screen_hotkey"], serde_json::Value::Null);
        assert_eq!(json["toolbar_position"], "center");
        assert_eq!(json["stack_corner"], "top_left");
        assert_eq!(json["confirm_delete"], true);
        assert_eq!(json["destination"], "markup");
        assert_eq!(
            serde_json::from_value::<ScreenshotSettings>(json).unwrap(),
            custom
        );

        // Files saved before these options load their defaults, and explicit
        // null shortcuts stay off.
        let legacy: ScreenshotSettings = serde_json::from_str(
            r#"{"quality":"low","area_hotkey":null,"window_hotkey":null,"screen_hotkey":null,"history_hotkey":null}"#,
        )
        .unwrap();
        assert_eq!(legacy.quality, RecordingQuality::Low);
        assert_eq!(legacy.toolbar_position, ScreenshotToolbar::Top);
        assert_eq!(legacy.stack_corner, ScreenshotCorner::BottomLeft);
        assert_eq!(legacy.destination, ScreenshotDestination::None);
        assert!(!legacy.confirm_delete);
        assert_eq!(legacy.history_days, 7);
        assert!(legacy.save_file && legacy.copy_file && legacy.quick_access);
        assert!(legacy.auto_close, "cards auto-close unless turned off");
        assert!(legacy.record_save_file && legacy.record_quick_access);
        assert!(!legacy.record_copy_file && !legacy.record_open_editor);
        assert!(legacy.area_hotkey.is_none());
        assert!(legacy.window_hotkey.is_none());
        assert!(legacy.screen_hotkey.is_none());
        assert!(legacy.history_hotkey.is_none());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn new_screenshot_shortcuts_require_a_dev_build_the_lab_and_a_free_chord() {
        let chord = |code, label: &str| HotkeyBinding {
            modifiers: HotkeyModifiers {
                command: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..HotkeyModifiers::default()
            },
            key: Some(HotkeyKey {
                code,
                label: label.into(),
            }),
        };
        let area = chord(29, "0");
        let window = chord(26, "7");
        let screen = chord(28, "8");
        let history = chord(25, "9");
        let mut settings = AppSettings::default();
        assert!(settings.active_screenshot_area_hotkey().is_none());
        assert!(settings.active_screenshot_window_hotkey().is_none());
        assert!(settings.active_screenshot_screen_hotkey().is_none());
        assert!(settings.active_screenshot_history_hotkey().is_none());

        settings.labs.screenshots = true;
        settings.screenshots.area_hotkey = Some(area.clone());
        settings.screenshots.window_hotkey = Some(window.clone());
        settings.screenshots.screen_hotkey = Some(screen.clone());
        settings.screenshots.history_hotkey = Some(history.clone());
        assert_eq!(settings.active_screenshot_area_hotkey(), Some(&area));
        assert_eq!(settings.active_screenshot_window_hotkey(), Some(&window));
        assert_eq!(settings.active_screenshot_screen_hotkey(), Some(&screen));
        assert_eq!(settings.active_screenshot_history_hotkey(), Some(&history));
        assert!(!settings.screenshots.history_enabled);

        // The history shortcut opens the overlay even while history is off.
        assert_eq!(settings.active_screenshot_history_hotkey(), Some(&history));
        settings.screenshots.history_enabled = true;
        assert_eq!(settings.active_screenshot_history_hotkey(), Some(&history));

        // A chord already held by another active shortcut waits until free.
        settings.screenshots.area_hotkey = Some(settings.dictation_hotkey.clone());
        assert!(settings.active_screenshot_area_hotkey().is_none());
        settings.screenshots.area_hotkey = Some(area.clone());
        settings.screenshots.window_hotkey = Some(settings.dictation_hotkey.clone());
        assert!(settings.active_screenshot_window_hotkey().is_none());
        assert!(settings.hotkey_in_use(HotkeySlot::Dictation, &settings.dictation_hotkey));

        // With the Lab off, saved bindings wait.
        settings.labs.screenshots = false;
        assert!(settings.active_screenshot_area_hotkey().is_none());
        assert!(settings.active_screenshot_screen_hotkey().is_none());
        assert!(settings.active_screenshot_history_hotkey().is_none());

        // Stable builds keep saved bindings but never run them.
        settings.labs.screenshots = true;
        {
            let _stable = crate::dev_build::pretend_stable();
            assert!(settings.active_screenshot_area_hotkey().is_none());
            assert!(settings.active_screenshot_window_hotkey().is_none());
            assert!(settings.active_screenshot_screen_hotkey().is_none());
            assert!(settings.active_screenshot_history_hotkey().is_none());
            assert!(!settings.hotkey_in_use(HotkeySlot::Dictation, &settings.dictation_hotkey));
        }
        assert_eq!(settings.active_screenshot_area_hotkey(), Some(&area));
        assert_eq!(settings.active_screenshot_screen_hotkey(), Some(&screen));
    }

    #[test]
    #[cfg(all(target_os = "macos", hex_capture))]
    fn enabling_screen_recording_clears_a_record_shortcut_shared_with_screenshots() {
        let mut settings = AppSettings::default();
        settings.labs.screenshots = true;
        let record = settings.screenshots.record_hotkey.clone().unwrap();
        settings.screenshots.hotkey = record.clone();
        assert_eq!(settings.active_screenshot_hotkey(), Some(&record));
        crate::labs::Feature::ScreenRecording.set(&mut settings, true);
        assert_eq!(settings.screenshots.record_hotkey, None);
        assert_eq!(settings.active_screenshot_hotkey(), Some(&record));
        assert!(settings.active_screenshot_record_hotkey().is_none());

        // A developer-build direct screenshot shortcut wins the same chord.
        if crate::dev_build::is_dev_build() {
            let area = settings.screenshots.area_hotkey.clone().unwrap();
            let mut direct = AppSettings::default();
            direct.labs.screenshots = true;
            direct.screenshots.record_hotkey = Some(area.clone());
            crate::labs::Feature::ScreenRecording.set(&mut direct, true);
            assert_eq!(direct.screenshots.record_hotkey, None);
            assert_eq!(direct.active_screenshot_area_hotkey(), Some(&area));
        }

        // The text shortcut never holds a key against a saved record shortcut.
        let text = settings.screenshots.text_hotkey.clone().unwrap();
        let mut with_text = AppSettings::default();
        with_text.labs.screenshots = true;
        with_text.screenshots.record_hotkey = Some(text.clone());
        crate::labs::Feature::ScreenRecording.set(&mut with_text, true);
        assert_eq!(with_text.screenshots.record_hotkey, Some(text));

        // A recording shortcut on its own chord stays saved.
        let mut other = AppSettings::default();
        other.labs.screenshots = true;
        let unique = HotkeyBinding {
            modifiers: HotkeyModifiers {
                command: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..HotkeyModifiers::default()
            },
            key: Some(HotkeyKey {
                code: 25,
                label: "9".into(),
            }),
        };
        other.screenshots.record_hotkey = Some(unique.clone());
        crate::labs::Feature::ScreenRecording.set(&mut other, true);
        assert_eq!(other.screenshots.record_hotkey, Some(unique));
    }

    #[test]
    #[cfg(hex_capture)]
    fn screen_recording_is_independent_of_annotate_and_screenshots() {
        let mut settings = AppSettings::default();
        let record = HotkeyBinding::screenshot_record_default();
        assert!(!settings.labs.screen_recording);
        assert!(!settings.screen_recording_on());
        assert!(!settings.screenshot_recording_available());
        assert!(settings.active_screenshot_record_hotkey().is_none());
        if cfg!(target_os = "macos") {
            assert_eq!(settings.screenshots.record_hotkey, Some(record.clone()));
        } else {
            assert_eq!(settings.screenshots.record_hotkey, None);
        }

        settings.labs.screenshots = false;
        settings.capture.enabled = false;
        settings.labs.screen_recording = true;
        assert!(settings.screen_recording_on());
        assert!(settings.screenshot_recording_available());
        if cfg!(target_os = "macos") {
            assert_eq!(
                settings.active_screenshot_record_hotkey(),
                settings.screenshots.record_hotkey.as_ref()
            );
        } else {
            assert!(settings.active_screenshot_record_hotkey().is_none());
            settings.screenshots.record_hotkey = Some(record.clone());
            assert_eq!(settings.active_screenshot_record_hotkey(), Some(&record));
        }
        assert!(settings.active_screenshot_annotate_hotkey().is_none());
        assert!(settings.active_screenshot_hotkey().is_none());

        settings.screenshots.record_hotkey = None;
        assert!(settings.active_screenshot_record_hotkey().is_none());
        settings.screenshots.record_hotkey = Some(record);
        settings.labs.screen_recording = false;
        settings.labs.screenshots = true;
        settings.capture.enabled = true;
        assert!(!settings.screen_recording_on());
        assert!(settings.active_screenshot_record_hotkey().is_none());
    }

    #[test]
    #[cfg(all(target_os = "macos", hex_capture))]
    fn record_hotkey_runtime_keeps_a_stop_only_binding_when_labs_turn_off() {
        let record = HotkeyBinding::screenshot_record_default();
        let mut on = AppSettings::default();
        on.labs.screenshots = true;
        on.labs.screen_recording = true;
        let active = RecordHotkey::for_settings(&on);
        assert_eq!(active.active, Some(record.runtime()));
        assert_eq!(active.stop_only, None);
        assert_eq!(active.selected(false), Some(record.runtime()));

        apply_screenshots(&on);
        assert_eq!(screenshot_record_hotkey(), Some(record.runtime()));

        let mut off = on.clone();
        off.labs.screenshots = false;
        off.labs.screen_recording = false;
        assert!(off.active_screenshot_record_hotkey().is_none());
        let runtime = RecordHotkey::for_settings(&off);
        assert_eq!(runtime.active, None);
        assert_eq!(runtime.stop_only, Some(record.runtime()));
        assert_eq!(
            runtime.selected(false),
            None,
            "off with no HUD recording must not start or swallow the record chord"
        );
        assert_eq!(
            runtime.selected(true),
            Some(record.runtime()),
            "an active HUD take keeps its stop-only chord"
        );

        // Turning Labs off must keep the fallback in the runtime state instead
        // of overwriting it with None; the getter still returns None here
        // because no HUD recording runs in this test process.
        apply_screenshots(&off);
        let stored = *SCREENSHOT_RECORD_HOTKEY
            .get_or_init(Default::default)
            .read()
            .unwrap_or_else(|error| error.into_inner());
        assert_eq!(stored, runtime);
        assert_eq!(screenshot_record_hotkey(), None);

        // Turning only Screen recording off drops the ordinary shortcut and
        // keeps the stop-only fallback; turning only Screenshots off leaves
        // the independent Screen recording shortcut active.
        let mut no_recording = on.clone();
        no_recording.labs.screen_recording = false;
        let runtime = RecordHotkey::for_settings(&no_recording);
        assert_eq!(runtime.active, None);
        assert_eq!(runtime.stop_only, Some(record.runtime()));
        let mut no_screenshots = on.clone();
        no_screenshots.labs.screenshots = false;
        let runtime = RecordHotkey::for_settings(&no_screenshots);
        assert_eq!(runtime.active, Some(record.runtime()));
        assert_eq!(runtime.stop_only, None);

        // A saved binding that conflicts with another shortcut is not revived
        // as stop-only either.
        let mut conflicted = off.clone();
        conflicted.dictation_hotkey = record.clone();
        conflicted.screenshots.record_hotkey = Some(record.clone());
        assert_eq!(RecordHotkey::for_settings(&conflicted).stop_only, None);

        apply_screenshots(&AppSettings::default());
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn non_mac_record_shortcut_defaults_unbound_and_configured_choice_runs() {
        let defaults = ScreenshotSettings::default();
        assert_eq!(defaults.record_hotkey, None);
        let missing: ScreenshotSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.record_hotkey, None);

        let configured = HotkeyBinding {
            modifiers: HotkeyModifiers {
                control: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..HotkeyModifiers::default()
            },
            key: Some(HotkeyKey::named("r")),
        };
        let binding = serde_json::to_value(&configured).unwrap();
        let saved: ScreenshotSettings = serde_json::from_value(serde_json::json!({
            "record_hotkey": binding,
        }))
        .unwrap();
        assert_eq!(saved.record_hotkey, Some(configured.clone()));

        let mut settings = AppSettings::default();
        settings.screenshots.record_hotkey = Some(configured.clone());
        settings.labs.screenshots = false;
        settings.labs.screen_recording = true;
        assert!(settings.screen_recording_on());
        assert_eq!(
            settings.active_screenshot_record_hotkey(),
            Some(&configured)
        );
    }

    #[test]
    fn unsupported_recording_options_restore_defaults_without_touching_saved_values() {
        let saved = ScreenshotSettings {
            scale_to_1x: true,
            max_resolution: MaxResolution::P1080,
            frame_rate: 30,
            quality: RecordingQuality::Low,
            record_codec: RecordingCodec::Hevc,
            record_system_audio: true,
            record_kind: RecordKind::Window,
            export_size: ExportSize::P720,
            export_folder: Some(std::env::temp_dir().join("export")),
            record_open_editor: true,
            record_microphone: "USB Mic".into(),
            record_save_file: false,
            record_quick_access: true,
            record_copy_file: true,
            ..ScreenshotSettings::default()
        };
        let effective = saved.restore_unsupported_recording_defaults();
        if cfg!(target_os = "macos") {
            assert_eq!(effective, saved);
        } else {
            assert!(!effective.scale_to_1x);
            assert_eq!(effective.max_resolution, MaxResolution::Original);
            assert_eq!(effective.frame_rate, 60);
            assert_eq!(effective.quality, RecordingQuality::High);
            assert_eq!(effective.record_codec, RecordingCodec::H264);
            assert!(!effective.record_system_audio);
            assert_eq!(effective.record_kind, RecordKind::Area);
            assert_eq!(effective.export_size, ExportSize::Original);
            assert_eq!(effective.export_folder, None);
            assert!(!effective.record_open_editor);
            assert_eq!(effective.record_microphone, RECORD_MICROPHONE_DEFAULT);
            assert!(!effective.record_save_file);
            assert!(effective.record_copy_file);
            assert!(!effective.record_quick_access);
        }
        let silent = ScreenshotSettings {
            record_microphone: RECORD_MICROPHONE_NONE.into(),
            ..ScreenshotSettings::default()
        };
        assert_eq!(
            silent
                .restore_unsupported_recording_defaults()
                .record_microphone,
            RECORD_MICROPHONE_NONE
        );
    }

    #[test]
    fn effective_screenshot_settings_preserves_portable_save_off_and_clears_quick_access() {
        let saved = ScreenshotSettings {
            area_hotkey: Some(HotkeyBinding::screenshot_default()),
            confirm_delete: true,
            record_save_file: false,
            record_quick_access: true,
            record_copy_file: true,
            ..ScreenshotSettings::default()
        };
        let stable = effective_screenshot_settings(saved.clone(), false);
        let dev = effective_screenshot_settings(saved, true);
        assert!(stable.area_hotkey.is_none());
        assert!(dev.area_hotkey.is_some());
        assert!(!stable.confirm_delete);
        assert!(dev.confirm_delete);
        if cfg!(target_os = "macos") {
            assert!(stable.record_save_file);
            assert!(stable.record_quick_access);
            assert!(!stable.record_copy_file);
            assert!(!dev.record_save_file);
            assert!(dev.record_quick_access);
            assert!(dev.record_copy_file);
        } else {
            assert!(
                !stable.record_save_file,
                "an imported Save off preference never becomes Save on"
            );
            assert!(!stable.record_quick_access);
            assert!(!stable.record_copy_file);
            assert!(!dev.record_save_file);
            assert!(!dev.record_quick_access);
            assert!(dev.record_copy_file);
        }
    }

    #[test]
    #[cfg(all(not(target_os = "macos"), hex_capture))]
    fn non_mac_recording_shortcut_waits_until_save_is_turned_on() {
        let configured = HotkeyBinding {
            modifiers: HotkeyModifiers {
                control: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..HotkeyModifiers::default()
            },
            key: Some(HotkeyKey::named("r")),
        };
        let mut settings = AppSettings::default();
        settings.labs.screenshots = false;
        settings.labs.screen_recording = true;
        settings.capture.enabled = false;
        settings.screenshots.record_hotkey = Some(configured.clone());
        settings.screenshots.record_save_file = false;
        assert!(settings.screen_recording_on(), "the Lab stays visible");
        assert!(
            settings.screenshot_recording_available(),
            "the Lab stays available for the window to offer the fix"
        );
        assert!(settings.active_screenshot_record_hotkey().is_none());
        settings.screenshots.record_copy_file = true;
        assert!(
            settings.active_screenshot_record_hotkey().is_none(),
            "Copy file does not make a save-off shortcut runnable"
        );
        settings.screenshots.record_save_file = true;
        assert_eq!(
            settings.active_screenshot_record_hotkey(),
            Some(&configured)
        );
    }

    #[test]
    #[cfg(hex_capture)]
    fn screen_recording_lab_inherits_legacy_recording_activation_once_on_macos_only() {
        let custom = HotkeyBinding {
            modifiers: HotkeyModifiers {
                command: Some(ModifierSide::Either),
                shift: Some(ModifierSide::Either),
                ..HotkeyModifiers::default()
            },
            key: Some(HotkeyKey {
                code: 25,
                label: "9".into(),
            }),
        };
        let legacy = |screenshots: bool, capture: bool, record: Option<HotkeyBinding>| {
            let mut settings = AppSettings::default();
            settings
                .migrations
                .retain(|id| id != SCREEN_RECORDING_LAB_MIGRATION);
            settings.labs.screenshots = screenshots;
            settings.capture.enabled = capture;
            settings.labs.screen_recording = false;
            settings.screenshots.record_hotkey = record;
            settings.migrate_screenshot_defaults();
            settings
        };

        let active = legacy(true, true, Some(custom.clone()));
        let no_annotate = legacy(true, false, None);
        let no_screenshots = legacy(false, true, None);
        let explicit_null = legacy(true, true, None);
        if cfg!(target_os = "macos") {
            assert!(active.labs.screen_recording);
            assert_eq!(active.screenshots.record_hotkey, Some(custom));
            assert!(
                active
                    .migrations
                    .iter()
                    .any(|id| id == SCREEN_RECORDING_LAB_MIGRATION)
            );
            let mut opted_out = active;
            opted_out.labs.screen_recording = false;
            opted_out.migrate_screenshot_defaults();
            assert!(
                !opted_out.labs.screen_recording,
                "a later opt-out sticks once the migration ran"
            );

            assert!(!no_annotate.labs.screen_recording);
            assert!(no_annotate.screenshots.record_hotkey.is_none());
            assert!(
                no_annotate
                    .migrations
                    .iter()
                    .any(|id| id == SCREEN_RECORDING_LAB_MIGRATION)
            );
            assert!(!no_screenshots.labs.screen_recording);
            assert!(explicit_null.labs.screen_recording);
            assert!(explicit_null.screenshots.record_hotkey.is_none());
        } else {
            assert!(!active.labs.screen_recording);
            assert_eq!(active.screenshots.record_hotkey, Some(custom));
            assert!(
                !active
                    .migrations
                    .iter()
                    .any(|id| id == SCREEN_RECORDING_LAB_MIGRATION),
                "other OSes never run macOS's legacy recording migration"
            );
            assert!(!no_annotate.labs.screen_recording);
            assert!(!no_screenshots.labs.screen_recording);
            assert!(!explicit_null.labs.screen_recording);
        }

        let defaults = AppSettings::default();
        assert!(!defaults.labs.screen_recording);
        assert!(
            defaults
                .migrations
                .iter()
                .any(|id| id == SCREEN_RECORDING_LAB_MIGRATION)
        );
    }

    #[test]
    fn stack_order_defaults_newest_near_corner_and_labels_name_where_newest_sits() {
        let defaults = ScreenshotSettings::default();
        assert_eq!(defaults.stack_order, ScreenshotStackOrder::NewestFirst);
        assert!(!defaults.dismiss_hint_shown);
        assert_eq!(
            ScreenshotStackOrder::ALL,
            [
                ScreenshotStackOrder::NewestFirst,
                ScreenshotStackOrder::OldestFirst,
            ]
        );
        assert_eq!(
            ScreenshotStackOrder::ALL.map(ScreenshotStackOrder::id),
            ["newest_first", "oldest_first"]
        );
        assert_eq!(
            ScreenshotStackOrder::ALL.map(|order| serde_json::to_value(order).unwrap()),
            ["newest_first", "oldest_first"]
        );
        for corner in [
            ScreenshotCorner::BottomLeft,
            ScreenshotCorner::BottomRight,
            ScreenshotCorner::TopLeft,
            ScreenshotCorner::TopRight,
        ] {
            let top = matches!(
                corner,
                ScreenshotCorner::TopLeft | ScreenshotCorner::TopRight
            );
            assert_eq!(
                ScreenshotStackOrder::NewestFirst.label_for_corner(corner),
                if top {
                    "Newest at top"
                } else {
                    "Newest at bottom"
                }
            );
            assert_eq!(
                ScreenshotStackOrder::OldestFirst.label_for_corner(corner),
                if top {
                    "Newest at bottom"
                } else {
                    "Newest at top"
                }
            );
        }
        let saved: ScreenshotSettings =
            serde_json::from_str(r#"{"stack_order":"oldest_first","dismiss_hint_shown":true}"#)
                .unwrap();
        assert_eq!(saved.stack_order, ScreenshotStackOrder::OldestFirst);
        assert!(saved.dismiss_hint_shown);
        let legacy: ScreenshotSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.stack_order, ScreenshotStackOrder::NewestFirst);
        assert!(!legacy.dismiss_hint_shown);
        let stable = effective_screenshot_settings(saved, false);
        assert_eq!(stable.stack_order, ScreenshotStackOrder::NewestFirst);
        assert!(!stable.dismiss_hint_shown);
    }
}
