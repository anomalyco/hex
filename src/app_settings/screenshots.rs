//! Labs › Screenshots' settings (macOS): its shortcut and folder, how a
//! still is saved, and how a recording is encoded.

use super::*;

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

/// Where Labs › Screenshots saves, and the shortcut that starts one. The
/// Lab's switch is `labs.screenshots`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ScreenshotSettings {
    /// Starts a screenshot: Command-Shift-4 by default.
    pub hotkey: HotkeyBinding,
    /// Opens the recording toolbar: Command-Shift-5 by default.
    pub record_hotkey: Option<HotkeyBinding>,
    /// Copies the text on screen as text with OCR: Command-Shift-2 by
    /// default, dev builds of macOS with the Lab on. `None` turns it off.
    pub text_hotkey: Option<HotkeyBinding>,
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
    /// A recording keeps what the computer plays.
    pub record_system_audio: bool,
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

/// `seconds` when it is an offered timer delay, else the 2-second default.
fn normalize_timer_seconds(seconds: u32) -> u32 {
    if SCREENSHOT_TIMER_SECONDS.contains(&seconds) {
        seconds
    } else {
        DEFAULT_SCREENSHOT_TIMER_SECONDS
    }
}

impl Default for ScreenshotSettings {
    fn default() -> Self {
        Self {
            hotkey: HotkeyBinding::screenshot_default(),
            record_hotkey: Some(HotkeyBinding::screenshot_record_default()),
            text_hotkey: Some(HotkeyBinding::screenshot_text_default()),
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
            scale_to_1x: false,
            max_resolution: MaxResolution::Original,
            frame_rate: 60,
            quality: RecordingQuality::High,
            record_codec: RecordingCodec::H264,
            export_size: ExportSize::Original,
            export_folder: None,
            record_kind: RecordKind::Area,
            record_microphone: RECORD_MICROPHONE_DEFAULT.into(),
            record_system_audio: false,
        }
    }
}

/// `record_microphone`'s value for no microphone.
pub const RECORD_MICROPHONE_NONE: &str = "none";
/// `record_microphone`'s value for the microphone dictation uses.
pub const RECORD_MICROPHONE_DEFAULT: &str = "default";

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
    /// Apply dev-only choices at capture time without changing saved preferences.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn for_still(&self) -> Self {
        let mut still = self.clone();
        if crate::dev_build::is_dev_build() {
            still.jpeg_quality = still.jpeg_quality.clamp(1, 100);
            still.timer_seconds = normalize_timer_seconds(still.timer_seconds);
            still.window_padding = still.window_padding.min(128);
        } else {
            let defaults = Self::default();
            still.format = defaults.format;
            still.jpeg_quality = defaults.jpeg_quality;
            still.freeze_screen = defaults.freeze_screen;
            still.timer_seconds = 0;
            still.window_wallpaper = defaults.window_wallpaper;
            still.window_padding = defaults.window_padding;
            still.window_shadow = defaults.window_shadow;
            still.copy_only = defaults.copy_only;
            still.image_1x = defaults.image_1x;
        }
        still
    }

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
    }

    /// A record shortcut that shares Annotate's capture or replay shortcut is
    /// cleared: Annotate's shortcuts aren't filtered at runtime the way the
    /// record one is, so the chord would still start a whole-screen recording,
    /// and a record saved on the replay shortcut turned replay off with the
    /// Lab off. Runs after every repair that can reset `capture.hotkey`, since
    /// a reset puts Annotate back on its default and the record shortcut may
    /// be saved there, and when the Lab turns on, since with it off Annotate
    /// may take the record shortcut's key.
    #[cfg(hex_capture)]
    pub(crate) fn clear_record_shortcut_sharing_capture(&mut self) {
        let shared = self
            .screenshots
            .record_hotkey
            .as_ref()
            .is_some_and(|record| {
                record.overlaps(&self.capture.hotkey)
                    || self
                        .capture
                        .replay_hotkey
                        .as_ref()
                        .is_some_and(|replay| record.overlaps(replay))
            });
        if shared {
            tracing::warn!("cleared a record shortcut that shares Annotate's capture shortcut");
            self.screenshots.record_hotkey = None;
        }
    }

    /// The screenshot shortcut while it takes effect: macOS, the Lab on,
    /// and sharing no key with another active shortcut.
    pub fn active_screenshot_hotkey(&self) -> Option<&HotkeyBinding> {
        (cfg!(target_os = "macos") && self.labs.screenshots)
            .then_some(&self.screenshots.hotkey)
            .filter(|binding| !self.hotkey_in_use(HotkeySlot::Screenshot, binding))
    }

    /// The record shortcut while it takes effect: the screenshot shortcut's
    /// conditions, Annotate on (its recorder makes the movie), and bound.
    pub fn active_screenshot_record_hotkey(&self) -> Option<&HotkeyBinding> {
        if !self.screenshot_recording_available() {
            return None;
        }
        self.screenshots
            .record_hotkey
            .as_ref()
            .filter(|binding| !self.hotkey_in_use(HotkeySlot::ScreenshotRecord, binding))
    }

    /// The text shortcut while it takes effect: macOS, a dev build, the Lab
    /// on, bound, and sharing no key with another active shortcut. Annotate
    /// isn't needed: reading text needs no capture. A saved binding of
    /// another shortcut keeps its key, so the text shortcut waits for a
    /// free one.
    pub fn active_screenshot_text_hotkey(&self) -> Option<&HotkeyBinding> {
        if !cfg!(target_os = "macos") || !crate::dev_build::is_dev_build() || !self.labs.screenshots
        {
            return None;
        }
        self.screenshots
            .text_hotkey
            .as_ref()
            .filter(|binding| !self.hotkey_in_use(HotkeySlot::ScreenshotText, binding))
    }

    /// Labs › Unified capture's Annotate shortcut while it takes effect:
    /// ⌘⇧6, beside ⌘⇧4 and ⌘⇧5, with Annotate on and a dev build's
    /// Screenshots or a stable build's saved switch. It's never saved or
    /// chosen, so any shortcut of the user's on that chord keeps it, in use
    /// or not.
    pub fn active_screenshot_annotate_hotkey(&self) -> Option<HotkeyBinding> {
        if !self.screenshot_recording_available()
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

    /// Whether Labs › Screenshots can record: macOS, the Lab on, and
    /// Annotate on, since a recording is an Annotate capture.
    pub fn screenshot_recording_available(&self) -> bool {
        #[cfg(hex_capture)]
        let capture = self.capture_on();
        #[cfg(not(hex_capture))]
        let capture = false;
        cfg!(target_os = "macos") && self.labs.screenshots && capture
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
    settings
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

/// The screenshot shortcut the session tap takes, while the Lab is on.
pub fn screenshot_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
}

/// Command-Shift-6, the key after the screenshot and record shortcuts'.
fn annotate_binding() -> HotkeyBinding {
    HotkeyBinding {
        key: Some(super::HotkeyKey {
            code: 22,
            label: "6".into(),
        }),
        ..HotkeyBinding::screenshot_default()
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

/// The record shortcut the session tap takes, while it takes effect.
pub fn screenshot_record_hotkey() -> Option<RuntimeHotkey> {
    *SCREENSHOT_RECORD_HOTKEY
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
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

pub(super) fn apply_screenshots(settings: &AppSettings) {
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
        .unwrap_or_else(|error| error.into_inner()) = settings
        .active_screenshot_record_hotkey()
        .map(HotkeyBinding::runtime);
    *SCREENSHOT_TEXT_HOTKEY
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings
        .active_screenshot_text_hotkey()
        .map(HotkeyBinding::runtime);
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
}

static SCREENSHOT_SETTINGS: OnceLock<RwLock<ScreenshotSettings>> = OnceLock::new();
static SCREENSHOT_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
static SCREENSHOT_RECORD_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
static SCREENSHOT_TEXT_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();
static SCREENSHOT_ANNOTATE_HOTKEY: OnceLock<RwLock<Option<RuntimeHotkey>>> = OnceLock::new();

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(six.modifiers, HotkeyBinding::screenshot_default().modifiers);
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
    fn the_text_shortcut_defaults_to_command_shift_2_and_saved_files_keep_their_choice() {
        let defaults = ScreenshotSettings::default();
        let text = defaults
            .text_hotkey
            .clone()
            .expect("the text shortcut is on by default");
        assert_eq!(text, HotkeyBinding::screenshot_text_default());
        if cfg!(target_os = "macos") {
            assert_eq!(text.key.as_ref().map(|key| key.code), Some(19));
            assert!(text.modifiers.command.is_some());
            assert!(text.modifiers.shift.is_some());
        }
        // The three Screenshots shortcuts never share a key by default.
        assert!(!text.overlaps(&defaults.hotkey));
        assert!(!text.overlaps(defaults.record_hotkey.as_ref().unwrap()));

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
            scale_to_1x: true,
            frame_rate: 30,
            quality: RecordingQuality::Low,
            record_codec: RecordingCodec::Hevc,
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
}
