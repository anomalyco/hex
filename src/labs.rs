//! Labs: features we're unsure about, especially ones people asked for,
//! each behind its own switch, off by default. There is no master switch:
//! Settings › Labs lists every feature as a card with a toggle, under its
//! group's collapsible header (`Feature::group`). A feature
//! with its own pane (Voice Filter, the Modes editor)
//! joins the sidebar as a normal item while on and is hidden while off; a
//! behaviour-only feature is just its toggle.
//!
//! Each feature has an audience (`Feature::audience`): `Everyone` ships in
//! every build; `Dev` exists only in dev builds (`dev_build::is_dev_build`:
//! debug, local, test, and dev-channel builds). A stable build never lists,
//! accepts, or runs a Dev feature, and keeps its saved setting untouched.
//!
//! Gate a feature where its work starts (the worker, thread, or capture
//! that does it), not only where its UI shows.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, RwLock};

use crate::app_settings::{
    AppSettings, AppearanceTheme, CapsLockLight, DictationStyle, HUD_BOTTOM_GAP_DEFAULT,
    HUD_BOTTOM_GAP_MAX, LabsSettings,
};

mod card;
mod cli;
mod description;
mod feature;
mod gates;
mod group;
#[cfg(test)]
mod web;

pub use self::cli::{LabsCommand, run, run_retired_experiments};
pub use self::feature::Feature;
pub use self::gates::*;
pub use self::group::Group;

/// Where people send feedback on Labs features.
pub const FEEDBACK_URL: &str = "https://github.com/anomalyco/hex/issues/new";

/// Who a Labs feature is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Audience {
    /// Ships in every build.
    Everyone,
    /// Only dev builds have it.
    Dev,
}

/// An OS Hex runs on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Os {
    Macos,
    Windows,
    Linux,
}

impl Os {
    /// The OS this build runs on.
    pub const CURRENT: Self = if cfg!(target_os = "macos") {
        Self::Macos
    } else if cfg!(target_os = "windows") {
        Self::Windows
    } else {
        Self::Linux
    };
}

impl Audience {
    /// Whether a build of this kind has features for it.
    pub const fn reaches(self, dev_build: bool) -> bool {
        match self {
            Self::Everyone => true,
            Self::Dev => dev_build,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Everyone => "everyone",
            Self::Dev => "dev",
        }
    }
}

impl Feature {
    /// The features this OS and build have.
    pub fn available() -> impl Iterator<Item = Self> {
        Self::available_where(Self::shipped)
    }

    /// The features on this OS that `reaches` admits.
    fn available_where(reaches: impl Fn(Self) -> bool) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(move |feature| feature.on_this_os() && reaches(*feature))
    }

    /// Whether this build has the feature: its audience reaches a dev or
    /// stable build.
    pub fn shipped(self) -> bool {
        self.audience().reaches(crate::dev_build::is_dev_build())
    }

    /// The managed lock that holds this feature off, if any.
    pub fn managed(self) -> Option<crate::policy::Lock> {
        crate::policy::Policy::current().labs_lock(self)
    }

    /// Whether `settings` turn this feature on in this build and OS under
    /// `policy`, without reading the process's runtime switch bank.
    pub(crate) fn enabled_under(
        self,
        settings: &AppSettings,
        policy: crate::policy::Policy,
    ) -> bool {
        self.on(settings) && self.shipped() && self.on_this_os() && policy.labs_lock(self).is_none()
    }
}

/// Number of 64-bit words needed to hold one bit per [`Feature`].
const BANK_WORDS: usize = Feature::ALL.len().div_ceil(64);

/// Encoded runtime switches: one bit per [`Feature`], indexed by
/// `feature as usize`, with build audience, OS availability, and managed
/// policy already applied.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct SwitchBank([u64; BANK_WORDS]);

impl SwitchBank {
    const fn bit(feature: Feature) -> (usize, u64) {
        let index = feature as usize;
        (index / 64, 1u64 << (index % 64))
    }

    fn set(&mut self, feature: Feature) {
        let (word, mask) = Self::bit(feature);
        self.0[word] |= mask;
    }

    #[cfg(test)]
    const fn is_on(self, feature: Feature) -> bool {
        let (word, mask) = Self::bit(feature);
        self.0[word] & mask != 0
    }
}

/// This process's runtime switch bank: one bit per [`Feature`], written by
/// [`apply`] or lazy-loaded from disk on first read.
static BANK: [AtomicU64; BANK_WORDS] = [const { AtomicU64::new(0) }; BANK_WORDS];

/// True once [`BANK`] and its companion payloads hold loaded or applied
/// settings.
static LOADED: AtomicBool = AtomicBool::new(false);

/// Serializes [`apply`] and the one-time lazy disk load so payloads and bank
/// words are published in order without racing each other. Hot-path reads
/// never take this lock.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Clamped minutes for Labs › Free memory when idle, paired with
/// `Feature::UnloadIdle` in [`BANK`].
static UNLOAD_IDLE_MINUTES: AtomicU64 = AtomicU64::new(15);

/// The seconds a capture's microphone keeps open after it ends, paired with
/// `Feature::KeepMicrophoneOpen` in [`BANK`]: 0 turns it off.
static MICROPHONE_LINGER_SECONDS: AtomicU64 = AtomicU64::new(0);

/// How many dictations keep their audio under Labs › Keep recordings,
/// paired with `Feature::KeepRecordings` in [`BANK`]: 0 has no count limit.
static DICTATION_AUDIO_MAX_COUNT: AtomicU64 = AtomicU64::new(0);

/// Labs › HUD height's gap in points above the Dock, paired with
/// `Feature::HudHeight` in [`BANK`].
static HUD_BOTTOM_GAP: AtomicU64 = AtomicU64::new(HUD_BOTTOM_GAP_DEFAULT as u64);

/// Whether Caps Lock dictation's recording light blinks slowly instead of
/// staying solid.
static CAPS_LOCK_SLOW_BLINK: AtomicBool = AtomicBool::new(false);

/// None while YOLO mode is off; an empty app list sends everywhere.
static YOLO_MODE_APPS: RwLock<Option<Vec<String>>> = RwLock::new(None);

/// None while Labs › Only my languages is off; otherwise the saved list.
static AUTO_LANGUAGES: RwLock<Option<Vec<String>>> = RwLock::new(None);

/// The words that start a voice prompt. An invalid saved phrase reads as the
/// default.
static VOICE_PROMPT_PHRASE: LazyLock<RwLock<String>> =
    LazyLock::new(|| RwLock::new(crate::dictation::voice_prompt::DEFAULT_PHRASE.to_owned()));

/// The words that finish a hands-free dictation. An invalid saved phrase reads
/// as the default.
static STOP_PHRASE_TEXT: LazyLock<RwLock<String>> =
    LazyLock::new(|| RwLock::new(crate::dictation::stop_phrase::DEFAULT_PHRASE.to_owned()));

/// The signature appended to each normal dictation. Empty appends nothing; an
/// invalid saved text reads as the default.
static SIGNATURE_TEXT: LazyLock<RwLock<String>> =
    LazyLock::new(|| RwLock::new(crate::dictation::signature::DEFAULT_TEXT.to_owned()));

/// Whether the signature ends the dictation's line ("see you soon x") instead
/// of taking a line of its own.
static SIGNATURE_SAME_LINE: AtomicBool = AtomicBool::new(false);

/// The words Labs › Clipboard phrase replaces with the clipboard. An invalid
/// saved phrase reads as the default.
static CLIPBOARD_PHRASE_TEXT: LazyLock<RwLock<String>> =
    LazyLock::new(|| RwLock::new(crate::dictation::clipboard_phrase::DEFAULT_PHRASE.to_owned()));

/// The style each normal dictation is written as, read only while
/// `Feature::DictationStyle` is on.
static DICTATION_STYLE_CHOICE: LazyLock<RwLock<DictationStyle>> =
    LazyLock::new(|| RwLock::new(DictationStyle::Polished));

/// The app or output a meeting's computer audio records, read only while
/// `Feature::MeetingAudioSource` is on.
static MEETING_AUDIO_SOURCE_CHOICE: LazyLock<RwLock<crate::meeting::audio_source::SourceChoice>> =
    LazyLock::new(|| RwLock::new(crate::meeting::audio_source::SourceChoice::All));

/// The microphone Labs › Backup microphone records from, or System default
/// while `None`.
static BACKUP_MICROPHONE_DEVICE: RwLock<Option<String>> = RwLock::new(None);

/// Normalized watched names or topics for Labs › Meeting radar.
static MEETING_RADAR_TERMS: LazyLock<RwLock<Vec<String>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

pub(super) fn ensure_loaded() {
    if LOADED.load(Ordering::Acquire) {
        return;
    }
    load_from_disk();
}

#[cold]
fn load_from_disk() {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    if LOADED.load(Ordering::Acquire) {
        return;
    }
    // A test starts from the defaults: this machine's saved switches must
    // not decide what a test draws or measures.
    let saved = if cfg!(test) {
        LabsSettings::default()
    } else {
        AppSettings::saved_labs()
    };
    store_all(&saved);
    LOADED.store(true, Ordering::Release);
}

pub(super) fn feature_on(feature: Feature) -> bool {
    ensure_loaded();
    let (word, mask) = SwitchBank::bit(feature);
    BANK[word].load(Ordering::Acquire) & mask != 0
}

/// The idle-unload minutes a saved setting names, clamped to 1..=1440.
fn unload_idle_minutes(settings: &LabsSettings) -> u64 {
    u64::from(settings.unload_idle_minutes.clamp(1, 24 * 60))
}

/// The HUD bottom gap a saved setting names, clamped to the offered range.
fn hud_gap_points(settings: &LabsSettings) -> u64 {
    u64::from(settings.hud_bottom_gap.min(HUD_BOTTOM_GAP_MAX))
}

/// The window a saved setting holds, in seconds; 0 when it's off.
fn linger_seconds(settings: &LabsSettings) -> u64 {
    settings
        .keep_microphone_open_for()
        .map_or(0, |window| window.as_secs())
}

/// Records the trigger phrase matching reads; an invalid value never turns
/// matching off.
fn store_voice_prompt_phrase(phrase: &str) {
    *VOICE_PROMPT_PHRASE
        .write()
        .unwrap_or_else(|error| error.into_inner()) =
        crate::dictation::voice_prompt::accepted_phrase(phrase);
}

/// Records the phrase that finishes a hands-free dictation; an invalid value
/// never turns matching off.
fn store_stop_phrase_text(phrase: &str) {
    *STOP_PHRASE_TEXT
        .write()
        .unwrap_or_else(|error| error.into_inner()) =
        crate::dictation::voice_prompt::accepted_phrase_or(
            phrase,
            crate::dictation::stop_phrase::DEFAULT_PHRASE,
        );
}

/// Records the signature each normal dictation gets; invalid text reads as
/// the default, and empty stays empty so it appends nothing.
fn store_signature_text(signature: &str) {
    let signature = signature.trim();
    let accepted = if crate::dictation::signature::text_problem(signature).is_none() {
        signature
    } else {
        crate::dictation::signature::DEFAULT_TEXT
    };
    *SIGNATURE_TEXT
        .write()
        .unwrap_or_else(|error| error.into_inner()) = accepted.to_owned();
}

/// Records the words replaced with the clipboard; an invalid value never
/// turns matching off.
fn store_clipboard_phrase_text(phrase: &str) {
    *CLIPBOARD_PHRASE_TEXT
        .write()
        .unwrap_or_else(|error| error.into_inner()) =
        crate::dictation::voice_prompt::accepted_phrase_or(
            phrase,
            crate::dictation::clipboard_phrase::DEFAULT_PHRASE,
        );
}

/// Records the style each normal dictation is written as. An unknown value
/// never reaches here (serde rejects it on load).
fn store_dictation_style_choice(style: DictationStyle) {
    *DICTATION_STYLE_CHOICE
        .write()
        .unwrap_or_else(|error| error.into_inner()) = style;
}

/// Records the app or output a meeting's computer audio records; a malformed
/// saved value never reaches here (it loads as all computer audio).
fn store_meeting_audio_source_choice(choice: crate::meeting::audio_source::SourceChoice) {
    *MEETING_AUDIO_SOURCE_CHOICE
        .write()
        .unwrap_or_else(|error| error.into_inner()) = choice;
}

/// Records normalized watch terms for Labs › Meeting radar.
fn store_meeting_radar_terms(terms: &[String]) {
    *MEETING_RADAR_TERMS
        .write()
        .unwrap_or_else(|error| error.into_inner()) = crate::meeting::radar::normalize_terms(terms);
}

fn store_all(settings: &LabsSettings) {
    let policy = crate::policy::Policy::current();
    let reaches = |feature: Feature| {
        feature.shipped() && feature.on_this_os() && policy.labs_lock(feature).is_none()
    };
    let bank = encode_where(settings, reaches);
    // Publish payloads before bank bits so any reader observing a bit enabled
    // sees the matching companion value.
    UNLOAD_IDLE_MINUTES.store(unload_idle_minutes(settings), Ordering::Release);
    MICROPHONE_LINGER_SECONDS.store(linger_seconds(settings), Ordering::Release);
    HUD_BOTTOM_GAP.store(hud_gap_points(settings), Ordering::Release);
    DICTATION_AUDIO_MAX_COUNT.store(
        settings.dictation_audio_max_count.map_or(0, u64::from),
        Ordering::Release,
    );
    CAPS_LOCK_SLOW_BLINK.store(
        settings.caps_lock_light == CapsLockLight::SlowBlink && reaches(Feature::CapsLockDictation),
        Ordering::Release,
    );
    *YOLO_MODE_APPS
        .write()
        .unwrap_or_else(|error| error.into_inner()) =
        (settings.yolo_mode && reaches(Feature::YoloMode)).then(|| settings.yolo_mode_apps.clone());
    *AUTO_LANGUAGES
        .write()
        .unwrap_or_else(|error| error.into_inner()) = (settings.only_my_languages
        && reaches(Feature::OnlyMyLanguages))
    .then(|| settings.auto_languages.clone());
    store_voice_prompt_phrase(&settings.voice_prompt_phrase);
    store_stop_phrase_text(&settings.stop_phrase_text);
    store_signature_text(&settings.signature_text);
    SIGNATURE_SAME_LINE.store(settings.signature_same_line, Ordering::Release);
    store_clipboard_phrase_text(&settings.clipboard_phrase_text);
    store_dictation_style_choice(settings.dictation_style_choice);
    store_meeting_audio_source_choice(settings.meeting_audio_source_choice.clone());
    store_meeting_radar_terms(&settings.meeting_radar_terms);
    *BACKUP_MICROPHONE_DEVICE
        .write()
        .unwrap_or_else(|error| error.into_inner()) = settings.backup_microphone_device.clone();
    for (slot, word) in BANK.iter().zip(bank.0) {
        slot.store(word, Ordering::Release);
    }
}

/// Whether the main window draws dark: the OS's appearance, unless Labs ›
/// Appearance is on and names one. Resolved for each view, so System keeps
/// following the OS live. Overlay windows (the HUD, capsules, live text) keep
/// following the OS themselves.
pub fn window_dark(labs: &LabsSettings, system_dark: bool) -> bool {
    if !Feature::Appearance.shipped() || !labs.appearance {
        return system_dark;
    }
    match labs.appearance_theme {
        AppearanceTheme::System => system_dark,
        AppearanceTheme::Light => false,
        AppearanceTheme::Dark => true,
    }
}

/// Whether `labs` turn on Labs › Refined navigation: an underline rail in
/// Labs, drill-in Settings, and anchored split dividers. Read by the views it
/// restyles, so a stable build ignores a saved switch (and keeps it in
/// settings.json).
#[allow(dead_code)] // Used in PR 4 behind RefinedNavigation
pub(crate) fn refined_navigation(labs: &LabsSettings) -> bool {
    Feature::RefinedNavigation.shipped() && labs.refined_navigation
}

/// Records the switches the loaded or saved settings hold.
pub(crate) fn apply(settings: &LabsSettings) {
    {
        let _guard = WRITE_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        store_all(settings);
        LOADED.store(true, Ordering::Release);
    }
    // Labs › Pause from menu bar: turning it off resumes at once, without
    // waiting for the menu to refresh; the menu row hides itself there.
    crate::shortcut_pause::reconcile(pause_menu());
    // Labs › Meeting radar: turning it off immediately restores call audio.
    crate::meeting::radar::reconcile_lab(meeting_radar());
    #[cfg(target_os = "macos")]
    {
        crate::dictation::audio::notify_policy_changed();
        crate::audio::airpods_stereo::reconcile();
    }
    #[cfg(target_os = "linux")]
    if !airpods_direct_capture() {
        crate::linux::airpods::shutdown();
    }
}

#[cfg(test)]
fn encode(settings: &LabsSettings) -> SwitchBank {
    let policy = crate::policy::Policy::current();
    encode_where(settings, |feature| {
        feature.shipped() && feature.on_this_os() && policy.labs_lock(feature).is_none()
    })
}

/// The switches `settings` hold for the features `reaches` admits; the
/// rest read off while their saved setting stays as it is.
fn encode_where(settings: &LabsSettings, reaches: impl Fn(Feature) -> bool) -> SwitchBank {
    let mut bank = SwitchBank::default();
    for feature in Feature::ALL {
        if feature.on_labs(settings) && reaches(feature) {
            bank.set(feature);
        }
    }
    bank
}

/// The names of the features on, for `hex status`.
pub fn active_names(settings: &AppSettings) -> Vec<String> {
    Feature::available()
        .filter(|feature| feature.card_owner() == *feature && feature.on(settings))
        .map(|feature| feature.name().into())
        .collect()
}

/// Logs the switches to process.log; call once logging is up in a long-lived Hex.
pub fn log_launch() {
    tracing::info!(
        live_text = live_text(),
        live_typing = live_typing(),
        live_chapters = crate::app_settings::meeting_live_chapters(),
        speaker_names = crate::app_settings::meeting_speaker_names(),
        typed_text = typed_text(),
        clean_up_what_i_say = crate::app_settings::clean_up_what_i_say(),
        screen_vocabulary = crate::app_settings::screen_vocabulary(),
        learn_from_corrections = crate::app_settings::learn_from_corrections(),
        cursor_context = cursor_context(),
        screen_recording = screen_recording(),
        copy_dictation_audio = copy_dictation_audio(),
        hold_through_keys = hold_through_keys(),
        "labs"
    );
}

#[cfg(test)]
mod tests {
    use super::cli::resolve;
    use super::*;

    #[test]
    fn graduated_features_answer_by_name() {
        let error = resolve("meetings", |_| true).unwrap_err().to_string();
        assert!(error.contains("graduated"), "{error}");
        assert_eq!(Feature::from_name("meetings"), None);
        let error = resolve("custom-models", |_| true).unwrap_err().to_string();
        assert!(error.contains("graduated"), "{error}");
        assert_eq!(Feature::from_name("custom-models"), None);
        let error = resolve("meeting-platform-icons", |_| true)
            .unwrap_err()
            .to_string();
        assert!(error.contains("graduated"), "{error}");
        assert_eq!(Feature::from_name("meeting-platform-icons"), None);
        // Yearly stats is part of Dictation stats now.
        let error = resolve("yearly-stats", |_| true).unwrap_err().to_string();
        assert!(error.contains("history-stats"), "{error}");
        assert_eq!(Feature::from_name("yearly-stats"), None);
        for name in [
            "clean-up-what-i-say",
            "clean-up-what-i-say-v2",
            "screen-vocabulary",
            "learn-from-corrections",
            "speaker-names",
            "live-chapters",
            "transcript-edits",
            "meeting-import",
            "failure-notices",
            "confirm-long-cancels",
            "meeting-indicator-display",
            "calendar-select-all",
            "paste-last-picker",
            "new-settings-window",
            "sidebar-search",
            "settings-rows",
        ] {
            let error = resolve(name, |_| true).unwrap_err().to_string();
            assert!(error.contains("graduated"), "{name}: {error}");
            assert_eq!(Feature::from_name(name), None);
        }
    }

    #[test]
    fn every_feature_is_off_by_default_and_round_trips() {
        let mut settings = AppSettings::default();
        for feature in Feature::ALL {
            assert!(
                !feature.on(&settings),
                "{} is on by default",
                feature.name()
            );
            assert_eq!(Feature::from_name(feature.name()), Some(feature));
            feature.set(&mut settings, true);
            assert!(feature.on(&settings));
        }
    }

    #[test]
    fn labs_lock_holds_every_feature_and_app_model_switching_off() {
        let mut settings = AppSettings::default();
        for feature in Feature::ALL {
            feature.set_field(&mut settings, true);
            assert!(feature.on(&settings), "{} has no switch", feature.name());
        }
        settings.labs.app_model_switching = true;
        crate::policy::Policy::default()
            .with(crate::policy::Lock::Labs)
            .enforce(&mut settings);
        for feature in Feature::ALL {
            assert!(
                !feature.on(&settings),
                "{} escaped Lock::Labs",
                feature.name()
            );
        }
        assert!(!settings.labs.app_model_switching);
    }

    #[test]
    fn copy_dictation_audio_requires_both_switches_and_no_policy_lock() {
        let none = crate::policy::Policy::default();
        let locked = none.with(crate::policy::Lock::Labs);
        for (keep, copy) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut settings = AppSettings::default();
            settings.labs.keep_recordings = keep;
            settings.labs.copy_dictation_audio = copy;
            let expected = keep && copy;
            assert_eq!(
                copy_dictation_audio_enabled_under(&settings, none),
                expected,
                "keep={keep}, copy={copy}"
            );
            assert!(
                !copy_dictation_audio_enabled_under(&settings, locked),
                "Lock::Labs must hold copy_dictation_audio off"
            );
            let bank = encode(&settings.labs);
            assert_eq!(
                bank.is_on(Feature::CopyDictationAudio) && bank.is_on(Feature::KeepRecordings),
                expected
            );
        }
    }

    #[test]
    fn history_stats_strip_requires_dictation_stats_and_no_policy_lock() {
        let none = crate::policy::Policy::default();
        let locked = none.with(crate::policy::Lock::Labs);
        for (stats, strip) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut settings = AppSettings::default();
            settings.labs.history_stats = stats;
            settings.labs.history_stats_strip = strip;
            let expected = stats && strip;
            assert_eq!(
                history_stats_strip_enabled_under(&settings, none),
                expected,
                "stats={stats}, strip={strip}"
            );
            assert!(
                !history_stats_strip_enabled_under(&settings, locked),
                "Lock::Labs must hold the strip off"
            );
        }
    }

    #[test]
    fn an_audience_reaches_the_builds_it_names() {
        assert!(Audience::Everyone.reaches(false));
        assert!(Audience::Everyone.reaches(true));
        assert!(Audience::Dev.reaches(true));
        assert!(!Audience::Dev.reaches(false));
    }

    #[test]
    fn the_developer_tools_are_dev_only() {
        for feature in [
            Feature::VoiceFilter,
            Feature::VoiceRemote,
            Feature::Translate,
        ] {
            assert_eq!(feature.audience(), Audience::Dev, "{}", feature.name());
            assert!(resolve(feature.name(), |f| f.audience().reaches(false)).is_err());
        }
        let labs = LabsSettings {
            voice_remote: true,
            translate: true,
            ..LabsSettings::default()
        };
        let stable = encode_where(&labs, |f| f.audience().reaches(false));
        assert!(!stable.is_on(Feature::VoiceRemote));
        assert!(!stable.is_on(Feature::Translate));
    }

    #[test]
    fn translate_is_a_dev_macos_lab_off_by_default() {
        let feature = Feature::Translate;
        assert_eq!(feature.name(), "translate");
        assert_eq!(feature.settings_key(), "labs.translate");
        assert_eq!(feature.group(), Group::Output);
        assert_eq!(feature.audience(), Audience::Dev);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261214);
        assert_eq!(feature.title(), "Translate");
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(Feature::from_name("translate"), Some(feature));
        assert_eq!(Feature::for_settings_key("labs.translate"), Some(feature));
    }

    /// Stands in for a Dev feature in a stable build.
    fn stable(feature: Feature) -> bool {
        feature != Feature::LiveText
    }

    #[test]
    fn a_dev_feature_in_a_stable_build_is_unlisted_refused_and_off() {
        assert!(Feature::available_where(stable).all(|feature| feature != Feature::LiveText));
        assert!(Feature::available_where(|_| true).any(|feature| feature == Feature::LiveText));
        assert!(resolve("live-text", stable).is_err());
        assert!(resolve("filler-words", stable).is_ok());
        let labs = LabsSettings {
            live_text: true,
            filler_words: true,
            ..LabsSettings::default()
        };
        let bank = encode_where(&labs, stable);
        assert!(!bank.is_on(Feature::LiveText));
        assert!(bank.is_on(Feature::FillerWords));
        assert!(encode_where(&labs, |_| true).is_on(Feature::LiveText));
        assert!(labs.live_text, "the saved setting is kept");
    }

    #[test]
    fn settings_keys_name_their_feature() {
        for feature in Feature::ALL {
            assert_eq!(
                Feature::for_settings_key(feature.settings_key()),
                Some(feature)
            );
            for extra in feature.extra_settings_keys() {
                assert_eq!(Feature::for_settings_key(extra), Some(feature));
            }
        }
        assert_eq!(Feature::for_settings_key("dictation_hotkey"), None);
    }

    #[test]
    fn the_vocabulary_menu_is_a_macos_dictation_lab_off_by_default() {
        let feature = Feature::VocabularyMenu;
        assert_eq!(feature.name(), "vocabulary-menu");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261123);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("vocabulary-menu"), Some(feature));
    }

    #[test]
    fn tech_words_is_an_output_lab_for_everyone_off_by_default() {
        let feature = Feature::TechWords;
        assert_eq!(feature.name(), "tech-words");
        assert_eq!(feature.settings_key(), "labs.tech_words");
        assert_eq!(feature.group(), Group::Output);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.added(), 20261210);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.title(), "Tech terms");
        assert_eq!(Feature::from_name("tech-words"), Some(feature));
        assert_eq!(Feature::for_settings_key("labs.tech_words"), Some(feature));
    }

    #[test]
    fn clean_up_italian_is_an_output_lab_for_everyone_off_by_default() {
        let feature = Feature::ItalianCleanup;
        assert_eq!(feature.name(), "italian-cleanup");
        assert_eq!(feature.settings_key(), "labs.italian_cleanup");
        assert_eq!(feature.group(), Group::Output);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert_eq!(feature.added(), 20261210);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.title(), "Clean up Italian");
        assert_eq!(Feature::from_name("italian-cleanup"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.italian_cleanup"),
            Some(feature)
        );
    }

    #[test]
    fn meeting_retranscribe_is_a_meetings_lab_for_everyone_off_by_default() {
        let feature = Feature::MeetingRetranscribe;
        assert_eq!(feature.name(), "meeting-retranscribe");
        assert_eq!(feature.settings_key(), "labs.meeting_retranscribe");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.title(), "Transcribe meetings again");
        assert_eq!(
            Feature::for_settings_key("labs.meeting_retranscribe"),
            Some(feature)
        );
    }

    #[test]
    fn speaker_diarization_is_a_meetings_lab_for_everyone_on_every_os_off_by_default() {
        let feature = Feature::SpeakerDiarization;
        assert_eq!(feature.name(), "speaker-diarization");
        assert_eq!(feature.settings_key(), "labs.speaker_diarization");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert_eq!(feature.added(), 20261210);
        assert!(!feature.on(&AppSettings::default()));
        assert!(feature.on_this_os());
        assert_eq!(feature.title(), "Speaker diarization");
        assert_eq!(Feature::from_name("speaker-diarization"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.speaker_diarization"),
            Some(feature)
        );
    }

    #[test]
    fn keep_cancelled_words_is_a_macos_history_lab_for_everyone_off_by_default() {
        let feature = Feature::KeepCancelledWords;
        assert_eq!(feature.name(), "keep-cancelled-words");
        assert_eq!(feature.settings_key(), "labs.keep_cancelled_words");
        assert_eq!(feature.group(), Group::History);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261209);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.title(), "Keep cancelled words");
        assert_eq!(Feature::from_name("keep-cancelled-words"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.keep_cancelled_words"),
            Some(feature)
        );
    }

    #[test]
    fn the_middle_mouse_dictation_lab_is_a_macos_shortcuts_lab_off_by_default() {
        let feature = Feature::MiddleMouseDictation;
        assert_eq!(feature.name(), "middle-mouse-dictation");
        assert_eq!(feature.group(), Group::Shortcuts);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261125);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("middle-mouse-dictation"), Some(feature));
    }

    #[test]
    fn the_hide_meeting_menu_bar_timer_lab_is_a_macos_meetings_lab_off_by_default() {
        let feature = Feature::HideMeetingMenuBarTimer;
        assert_eq!(feature.name(), "hide-meeting-menu-bar-timer");
        assert_eq!(feature.settings_key(), "labs.hide_meeting_menu_bar_timer");
        assert_eq!(feature.title(), "Hide meeting timer in menu bar");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261130);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(
            Feature::from_name("hide-meeting-menu-bar-timer"),
            Some(feature)
        );
    }

    #[test]
    fn the_dictation_menu_is_a_macos_shortcuts_lab_off_by_default() {
        let feature = Feature::DictationMenu;
        assert_eq!(feature.name(), "dictation-menu");
        assert_eq!(feature.settings_key(), "labs.dictation_menu");
        assert_eq!(feature.title(), "Dictate from menu bar");
        assert_eq!(feature.group(), Group::Shortcuts);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261130);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("dictation-menu"), Some(feature));
    }

    #[test]
    fn the_liquid_glass_hud_lab_is_a_macos_dictation_lab_off_by_default() {
        let feature = Feature::LiquidGlassHud;
        assert_eq!(feature.name(), "liquid-glass-hud");
        assert_eq!(feature.settings_key(), "labs.liquid_glass_hud");
        assert_eq!(feature.title(), "Liquid Glass HUD");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261130);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("liquid-glass-hud"), Some(feature));
    }

    #[test]
    fn the_meeting_radar_lab_is_a_dev_macos_meetings_lab_off_by_default() {
        let feature = Feature::MeetingRadar;
        assert_eq!(feature.name(), "meeting-radar");
        assert_eq!(feature.settings_key(), "labs.meeting_radar");
        assert_eq!(feature.extra_settings_keys(), &["labs.meeting_radar_terms"]);
        assert_eq!(feature.title(), "Meeting radar");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Dev);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261201);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert!(resolve(feature.name(), |f| f.audience().reaches(false)).is_err());
        assert_eq!(Feature::from_name("meeting-radar"), Some(feature));
    }

    #[test]
    fn the_voice_remote_lab_is_a_dev_macos_dictation_lab_off_by_default() {
        let feature = Feature::VoiceRemote;
        assert_eq!(feature.name(), "voice-remote");
        assert_eq!(feature.settings_key(), "labs.voice_remote");
        assert_eq!(feature.title(), "Voice remote");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Dev);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261201);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert!(resolve(feature.name(), |f| f.audience().reaches(false)).is_err());
        assert_eq!(Feature::from_name("voice-remote"), Some(feature));
    }

    #[test]
    fn the_meeting_microphone_mute_lab_is_a_macos_meetings_lab_off_by_default() {
        let feature = Feature::MeetingMicrophoneMute;
        assert_eq!(feature.name(), "meeting-microphone-mute");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261124);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("meeting-microphone-mute"), Some(feature));
    }

    #[test]
    fn the_choose_meeting_audio_lab_ships_on_every_os_and_is_off_by_default() {
        let feature = Feature::MeetingAudioSource;
        assert_eq!(feature.name(), "meeting-audio-source");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert_eq!(feature.added(), 20261124);
        assert!(!feature.on(&AppSettings::default()));
        assert!(feature.on_this_os());
        assert_eq!(
            Feature::from_name("meeting-audio-source"),
            Some(feature),
            "hex labs on meeting-audio-source takes its CLI name"
        );
        assert_eq!(
            feature.extra_settings_keys(),
            ["labs.meeting_audio_source_choice"]
        );
    }

    #[test]
    fn the_stop_any_call_recording_lab_ships_on_every_os_and_is_off_by_default() {
        let feature = Feature::StopAnyCallRecording;
        assert_eq!(feature.name(), "stop-any-call-recording");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert!(!feature.on(&AppSettings::default()));
        assert!(feature.on_this_os());
        assert_eq!(Feature::from_name("stop-any-call-recording"), Some(feature));
    }

    #[test]
    fn the_dictation_mic_lab_is_a_macos_dictation_lab_off_by_default() {
        let feature = Feature::DictationMic;
        assert_eq!(feature.name(), "dictation-mic");
        assert_eq!(feature.settings_key(), "labs.dictation_mic");
        assert_eq!(feature.title(), "Pick the microphone from the CLI");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261210);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(Feature::from_name("dictation-mic"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.dictation_mic"),
            Some(feature)
        );
    }

    #[test]
    fn the_backup_microphone_lab_is_a_macos_dictation_lab_off_by_default() {
        let feature = Feature::BackupMicrophone;
        assert_eq!(feature.name(), "backup-microphone");
        assert_eq!(feature.settings_key(), "labs.backup_microphone");
        assert_eq!(feature.title(), "Backup microphone");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(AppSettings::default().labs.backup_microphone_device, None);
        assert_eq!(
            Feature::for_settings_key("labs.backup_microphone_device"),
            Some(feature)
        );
    }

    #[test]
    fn the_keep_bluetooth_mic_warm_lab_is_a_macos_dictation_lab_off_by_default() {
        let feature = Feature::KeepBluetoothMicWarm;
        assert_eq!(feature.name(), "keep-bluetooth-mic-warm");
        assert_eq!(feature.settings_key(), "labs.keep_bluetooth_mic_warm");
        assert_eq!(feature.title(), "Keep Bluetooth microphone warm");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261203);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("keep-bluetooth-mic-warm"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.keep_bluetooth_mic_warm"),
            Some(feature)
        );
    }

    #[test]
    fn the_airpods_stereo_lab_is_a_macos_dictation_lab_off_by_default() {
        let feature = Feature::AirpodsStereo;
        assert_eq!(feature.name(), "airpods-stereo");
        assert_eq!(feature.settings_key(), "labs.airpods_stereo");
        assert_eq!(feature.title(), "Keep AirPods in stereo");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261204);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("airpods-stereo"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.airpods_stereo"),
            Some(feature)
        );
    }

    #[test]
    fn the_paste_dictation_audio_lab_is_a_macos_output_lab_off_by_default() {
        let feature = Feature::PasteDictationAudio;
        assert_eq!(feature.name(), "paste-dictation-audio");
        assert_eq!(feature.settings_key(), "labs.paste_dictation_audio");
        assert_eq!(feature.title(), "Paste dictation audio");
        assert_eq!(feature.group(), Group::Output);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261212);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("paste-dictation-audio"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.paste_dictation_audio"),
            Some(feature)
        );
    }

    #[test]
    fn the_horizon_typing_lab_is_a_macos_output_lab_off_by_default() {
        let feature = Feature::HorizonTyping;
        assert_eq!(feature.name(), "horizon-typing");
        assert_eq!(feature.settings_key(), "labs.horizon_typing");
        assert_eq!(feature.title(), "Type into Omnissa Horizon");
        assert_eq!(feature.group(), Group::Output);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos]);
        assert_eq!(feature.added(), 20261208);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "macos"));
        assert_eq!(Feature::from_name("horizon-typing"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.horizon_typing"),
            Some(feature)
        );
    }

    #[test]
    fn the_vocabulary_spellings_lab_is_a_dictation_lab_on_every_os_off_by_default() {
        let feature = Feature::VocabularySpellings;
        assert_eq!(feature.name(), "vocabulary-spellings");
        assert_eq!(feature.settings_key(), "labs.vocabulary_spellings");
        assert_eq!(feature.title(), "Misheard as for every model");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert!(!feature.on(&AppSettings::default()));
        assert!(feature.on_this_os());
        assert_eq!(
            Feature::for_settings_key("labs.vocabulary_spellings"),
            Some(feature)
        );
        // Saved under the key it first shipped as, it still loads on.
        let saved: crate::app_settings::LabsSettings =
            serde_json::from_str(r#"{"cohere_spellings": true}"#).unwrap();
        assert!(saved.vocabulary_spellings);
    }

    #[test]
    fn the_sound_alike_vocabulary_lab_is_a_dictation_lab_on_every_os_off_by_default() {
        let feature = Feature::SoundAlikeVocabulary;
        assert_eq!(feature.name(), "sound-alike-vocabulary");
        assert_eq!(feature.settings_key(), "labs.sound_alike_vocabulary");
        assert_eq!(feature.title(), "Sound-alike vocabulary");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(
            Feature::for_settings_key("labs.sound_alike_vocabulary"),
            Some(feature)
        );
    }

    #[test]
    fn the_only_my_languages_lab_is_a_models_lab_on_every_os_off_by_default() {
        let feature = Feature::OnlyMyLanguages;
        assert_eq!(feature.name(), "only-my-languages");
        assert_eq!(feature.settings_key(), "labs.only_my_languages");
        assert_eq!(feature.title(), "Only my languages");
        assert_eq!(feature.group(), Group::Models);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        let settings = AppSettings::default();
        assert!(!feature.on(&settings));
        assert!(settings.labs.auto_languages.is_empty());
        assert_eq!(
            Feature::for_settings_key("labs.auto_languages"),
            Some(feature)
        );
    }

    #[test]
    fn the_meeting_lifecycle_events_lab_is_a_meetings_lab_on_every_os_off_by_default() {
        let feature = Feature::MeetingLifecycleEvents;
        assert_eq!(feature.name(), "meeting-lifecycle-events");
        assert_eq!(feature.settings_key(), "labs.meeting_lifecycle_events");
        assert_eq!(feature.title(), "Meeting events for other apps");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(
            Feature::from_name("meeting-lifecycle-events"),
            Some(feature)
        );
    }

    #[test]
    fn the_meet_app_speaker_names_lab_is_a_windows_meetings_lab_off_by_default() {
        let feature = Feature::MeetAppSpeakerNames;
        assert_eq!(feature.name(), "meet-app-speaker-names");
        assert_eq!(feature.settings_key(), "labs.meet_app_speaker_names");
        assert_eq!(feature.title(), "Google Meet speaker names");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Windows]);
        assert_eq!(feature.added(), 20261203);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(target_os = "windows"));
        assert_eq!(Feature::from_name("meet-app-speaker-names"), Some(feature));
    }

    #[test]
    fn the_classic_indicator_lab_ships_on_every_os_and_is_off_by_default() {
        let feature = Feature::ClassicIndicator;
        assert_eq!(feature.settings_key(), "labs.classic_indicator");
        assert_eq!(feature.name(), "classic-indicator");
        assert_eq!(feature.title(), "Classic indicator");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert_eq!(feature.added(), 20261202);
        assert!(!feature.on(&AppSettings::default()));
        assert!(feature.on_this_os());
        assert_eq!(Feature::from_name("classic-indicator"), Some(feature));
        assert_eq!(
            Feature::for_settings_key("labs.classic_indicator"),
            Some(feature)
        );
    }

    #[test]
    fn the_meeting_shortcut_lab_ships_on_every_os_and_owns_meetings_hotkey() {
        let feature = Feature::MeetingShortcut;
        assert_eq!(feature.settings_key(), "labs.meeting_shortcut");
        assert_eq!(feature.name(), "meeting-shortcut");
        assert_eq!(feature.group(), Group::Meetings);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert_eq!(feature.added(), 20261202);
        assert_eq!(feature.extra_settings_keys(), ["meetings.hotkey"]);
        assert!(!feature.on(&AppSettings::default()));
        assert!(feature.on_this_os());
        assert_eq!(Feature::from_name("meeting-shortcut"), Some(feature));
        assert_eq!(Feature::for_settings_key("meetings.hotkey"), Some(feature));
    }

    #[test]
    fn every_labs_feature_encodes_independently_in_the_switch_bank() {
        let default_bank = encode_where(&LabsSettings::default(), |_| true);
        for feature in Feature::ALL {
            assert!(
                !default_bank.is_on(feature),
                "{} is set in the default bank",
                feature.name()
            );
        }

        for feature in Feature::ALL {
            let mut settings = AppSettings::default();
            feature.set(&mut settings, true);
            let stored_in_labs = feature.on_labs(&settings.labs);
            let unrestricted = encode_where(&settings.labs, |_| true);
            for other in Feature::ALL {
                let expected = stored_in_labs && other == feature;
                assert_eq!(
                    unrestricted.is_on(other),
                    expected,
                    "toggling {} unexpectedly changed {} in the bank",
                    feature.name(),
                    other.name()
                );
            }
            let encoded = encode(&settings.labs);
            let expected_live = stored_in_labs
                && feature.shipped()
                && feature.on_this_os()
                && feature.managed().is_none();
            assert_eq!(
                encoded.is_on(feature),
                expected_live,
                "encode() disagreed with shipped/on_this_os/managed for {}",
                feature.name()
            );
        }
    }

    #[test]
    fn encode_blocks_features_from_other_oses() {
        let labs = LabsSettings {
            notch_indicator: true,
            opencode_in_wsl: true,
            typed_text: true,
            live_text: true,
            screen_recording: true,
            ..LabsSettings::default()
        };
        let bank = encode(&labs);
        assert!(bank.is_on(Feature::LiveText));
        assert_eq!(
            bank.is_on(Feature::NotchIndicator),
            cfg!(target_os = "macos")
        );
        assert_eq!(
            bank.is_on(Feature::OpenCodeInWsl),
            cfg!(target_os = "windows")
        );
        assert_eq!(bank.is_on(Feature::TypedText), cfg!(target_os = "linux"));
        assert_eq!(bank.is_on(Feature::ScreenRecording), cfg!(hex_capture));
    }

    #[test]
    fn unload_idle_clamps_its_minutes() {
        let mut labs = LabsSettings::default();
        assert_eq!(labs.unload_idle_minutes, 15);
        assert_eq!(unload_idle_minutes(&labs), 15);
        labs.unload_idle_minutes = 0;
        assert_eq!(unload_idle_minutes(&labs), 1);
        labs.unload_idle_minutes = 30;
        assert_eq!(unload_idle_minutes(&labs), 30);
        labs.unload_idle_minutes = 10_000;
        assert_eq!(unload_idle_minutes(&labs), 24 * 60);
    }

    #[test]
    fn keep_microphone_open_carries_its_window_and_rejects_unknown_choices() {
        let mut labs = LabsSettings::default();
        assert_eq!(
            labs.keep_microphone_open_seconds,
            LabsSettings::DEFAULT_KEEP_MICROPHONE_OPEN_SECONDS
        );
        assert_eq!(labs.keep_microphone_open_for(), None);
        assert_eq!(linger_seconds(&labs), 0);

        labs.keep_microphone_open = true;
        labs.keep_microphone_open_seconds = 180;
        assert_eq!(
            labs.keep_microphone_open_for(),
            Some(std::time::Duration::from_secs(180))
        );
        assert_eq!(linger_seconds(&labs), 180);

        labs.keep_microphone_open_seconds = 45;
        assert_eq!(labs.keep_microphone_open_for(), None);
        assert_eq!(linger_seconds(&labs), 0);
    }

    #[test]
    fn hud_gap_clamps_to_offered_maximum() {
        let mut labs = LabsSettings::default();
        assert_eq!(labs.hud_bottom_gap, HUD_BOTTOM_GAP_DEFAULT);
        assert_eq!(hud_gap_points(&labs), u64::from(HUD_BOTTOM_GAP_DEFAULT));
        labs.hud_bottom_gap = HUD_BOTTOM_GAP_MAX + 120;
        assert_eq!(hud_gap_points(&labs), u64::from(HUD_BOTTOM_GAP_MAX));
    }

    #[test]
    fn the_window_follows_the_os_unless_appearance_forces_it() {
        let labs = LabsSettings::default();
        assert!(window_dark(&labs, true));
        assert!(!window_dark(&labs, false));
        let appearance = |theme| LabsSettings {
            appearance: true,
            appearance_theme: theme,
            ..LabsSettings::default()
        };
        assert!(window_dark(&appearance(AppearanceTheme::System), true));
        assert!(!window_dark(&appearance(AppearanceTheme::System), false));
        assert!(!window_dark(&appearance(AppearanceTheme::Light), true));
        assert!(window_dark(&appearance(AppearanceTheme::Dark), false));
    }

    #[test]
    fn companion_defaults_match_their_domains() {
        let labs = LabsSettings::default();
        assert_eq!(labs.caps_lock_light, CapsLockLight::Steady);
        assert_eq!(labs.dictation_style_choice, DictationStyle::Polished);
        assert_eq!(
            labs.voice_prompt_phrase,
            crate::dictation::voice_prompt::DEFAULT_PHRASE
        );
        assert_eq!(
            labs.stop_phrase_text,
            crate::dictation::stop_phrase::DEFAULT_PHRASE
        );
        assert_eq!(
            labs.signature_text,
            crate::dictation::signature::DEFAULT_TEXT
        );
        assert_eq!(
            labs.clipboard_phrase_text,
            crate::dictation::clipboard_phrase::DEFAULT_PHRASE
        );
    }

    #[test]
    fn unified_capture_requires_screenshots_and_screenshots_declares_companion_keys() {
        let unified = Feature::UnifiedCapture;
        assert_eq!(unified.name(), "unified-capture");
        assert_eq!(unified.settings_key(), "labs.unified_capture");
        assert_eq!(unified.group(), Group::Annotate);
        assert_eq!(unified.audience(), Audience::Everyone);
        assert_eq!(unified.oses(), &[Os::Macos]);
        assert!(!unified.on(&AppSettings::default()));

        let base = LabsSettings::default();
        // Turning on unified_capture without screenshots leaves the runtime gate false.
        apply(&LabsSettings {
            unified_capture: true,
            screenshots: false,
            ..base.clone()
        });
        assert!(!unified_capture());

        // With both enabled on macOS, unified_capture() matches screenshots().
        apply(&LabsSettings {
            unified_capture: true,
            screenshots: true,
            ..base.clone()
        });
        assert_eq!(unified_capture(), screenshots());

        // A dev build carries it with Screenshots alone.
        #[cfg(target_os = "macos")]
        {
            apply(&LabsSettings {
                unified_capture: false,
                screenshots: true,
                ..base.clone()
            });
            assert!(screenshots());
            assert!(unified_capture());
            let _stable = crate::dev_build::pretend_stable();
            assert!(!unified_capture());
        }
        apply(&base);

        for key in [
            "screenshots.hotkey",
            "screenshots.area_hotkey",
            "screenshots.window_hotkey",
            "screenshots.screen_hotkey",
            "screenshots.history_hotkey",
            "screenshots.text_hotkey",
            "screenshots.folder",
            "screenshots.format",
            "screenshots.jpeg_quality",
            "screenshots.freeze_screen",
            "screenshots.timer_seconds",
            "screenshots.window_wallpaper",
            "screenshots.window_padding",
            "screenshots.window_shadow",
            "screenshots.copy_only",
            "screenshots.image_1x",
            "screenshots.history_enabled",
            "screenshots.history_days",
            "screenshots.cursor_info",
            "screenshots.hide_desktop_icons",
            "screenshots.toolbar_position",
            "screenshots.stack_corner",
            "screenshots.stack_order",
            "screenshots.save_file",
            "screenshots.copy_file",
            "screenshots.quick_access",
            "screenshots.auto_close",
            "screenshots.confirm_delete",
            "screenshots.dismiss_hint_shown",
            "screenshots.destination",
        ] {
            assert_eq!(Feature::for_settings_key(key), Some(Feature::Screenshots));
        }
        for key in [
            "screenshots.record_hotkey",
            "screenshots.scale_to_1x",
            "screenshots.max_resolution",
            "screenshots.frame_rate",
            "screenshots.quality",
            "screenshots.record_codec",
            "screenshots.export_size",
            "screenshots.export_folder",
            "screenshots.record_kind",
            "screenshots.record_microphone",
            "screenshots.record_system_audio",
            "screenshots.record_save_file",
            "screenshots.record_quick_access",
            "screenshots.record_copy_file",
            "screenshots.record_open_editor",
        ] {
            assert_eq!(
                Feature::for_settings_key(key),
                Some(Feature::ScreenRecording)
            );
        }
    }

    #[test]
    fn screen_recording_is_independent_of_screenshots_and_annotate() {
        let feature = Feature::ScreenRecording;
        assert_eq!(feature.name(), "screen-recording");
        assert_eq!(feature.settings_key(), "labs.screen_recording");
        assert_eq!(feature.group(), Group::Annotate);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert!(!feature.on(&AppSettings::default()));
        assert_eq!(feature.on_this_os(), cfg!(hex_capture));
        assert_eq!(feature.added(), 20261215);
        assert_eq!(
            feature.extra_settings_keys().len(),
            15,
            "recording keys belong to the independent Recording Lab"
        );

        let base = LabsSettings::default();
        apply(&LabsSettings {
            screen_recording: true,
            screenshots: false,
            ..base.clone()
        });
        assert_eq!(screen_recording(), cfg!(hex_capture));
        assert!(!screenshots());
        apply(&base);
        assert!(!screen_recording());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn status_hides_companion_screenshot_labs_in_dev_and_lists_them_in_stable() {
        let mut settings = AppSettings::default();
        settings.labs.screenshots = true;
        settings.labs.unified_capture = true;
        settings.labs.screenshot_auto_close = true;
        let dev = active_names(&settings);
        assert!(dev.contains(&"screenshots".to_owned()));
        assert!(!dev.contains(&"unified-capture".to_owned()));
        assert!(!dev.contains(&"screenshot-auto-close".to_owned()));
        {
            let _stable = crate::dev_build::pretend_stable();
            let stable = active_names(&settings);
            assert!(stable.contains(&"screenshots".to_owned()));
            assert!(stable.contains(&"unified-capture".to_owned()));
            assert!(stable.contains(&"screenshot-auto-close".to_owned()));
        }
        assert!(
            settings.labs.unified_capture,
            "the saved switch is untouched"
        );
        assert!(settings.labs.screenshot_auto_close);
    }

    #[test]
    fn local_ocr_is_a_dictation_lab_on_every_os_off_by_default() {
        let feature = Feature::LocalOcr;
        assert_eq!(feature.name(), "local-ocr");
        assert_eq!(feature.settings_key(), "labs.local_ocr");
        assert_eq!(feature.title(), "Read text from screen");
        assert_eq!(feature.group(), Group::Dictation);
        assert_eq!(feature.audience(), Audience::Everyone);
        assert_eq!(feature.oses(), &[Os::Macos, Os::Windows, Os::Linux]);
        assert_eq!(feature.added(), 20261218);
        assert!(!feature.on(&AppSettings::default()));
        assert!(feature.on_this_os());
        assert_eq!(Feature::from_name("local-ocr"), Some(feature));
        assert_eq!(Feature::for_settings_key("labs.local_ocr"), Some(feature));
        assert!(!local_ocr());
    }

    #[test]
    fn keyboard_shortcuts_is_opt_in_and_ignored_in_stable_builds() {
        let feature = Feature::KeyboardShortcuts;
        let mut settings = AppSettings::default();
        assert!(!feature.on(&settings));
        feature.set(&mut settings, true);
        assert!(feature.saved_on(&settings));
        let _stable = crate::dev_build::pretend_stable();
        assert!(!feature.saved_on(&settings));
        assert!(!encode(&settings.labs).is_on(feature));
        assert!(resolve("keyboard-shortcuts", Feature::shipped).is_err());
        assert!(feature.on(&settings));
    }

    #[test]
    fn the_labs_lock_holds_keyboard_shortcuts_off_and_keeps_its_switch_saved() {
        let feature = Feature::KeyboardShortcuts;
        let policy = crate::policy::Policy::default().with(crate::policy::Lock::Labs);
        assert_eq!(policy.labs_lock(feature), Some(crate::policy::Lock::Labs));
        assert_eq!(
            policy.setting_lock("labs.keyboard_shortcuts"),
            Some(crate::policy::Lock::Labs)
        );
        let mut saved = AppSettings::default();
        saved.labs.keyboard_shortcuts = true;
        assert!(!feature.enabled_under(&saved, policy));
        let mut loaded = saved.clone();
        policy.enforce(&mut loaded);
        assert!(!loaded.labs.keyboard_shortcuts);
        let mut written = loaded.clone();
        policy.keep_saved(&mut written, &saved);
        assert!(written.labs.keyboard_shortcuts);
    }

    #[test]
    fn refined_navigation_is_opt_in_and_ignored_in_stable_builds() {
        let feature = Feature::RefinedNavigation;
        let mut settings = AppSettings::default();
        assert!(!feature.on(&settings));
        assert!(!refined_navigation(&settings.labs));
        feature.set(&mut settings, true);
        assert!(feature.saved_on(&settings));
        assert!(refined_navigation(&settings.labs));
        let _stable = crate::dev_build::pretend_stable();
        assert!(!feature.saved_on(&settings));
        assert!(!refined_navigation(&settings.labs));
        assert!(!encode(&settings.labs).is_on(feature));
        assert!(resolve("refined-navigation", Feature::shipped).is_err());
        assert!(feature.on(&settings));
    }

    #[test]
    fn the_labs_lock_holds_refined_navigation_off_and_keeps_its_switch_saved() {
        let feature = Feature::RefinedNavigation;
        let policy = crate::policy::Policy::default().with(crate::policy::Lock::Labs);
        assert_eq!(policy.labs_lock(feature), Some(crate::policy::Lock::Labs));
        assert_eq!(
            policy.setting_lock("labs.refined_navigation"),
            Some(crate::policy::Lock::Labs)
        );
        let mut saved = AppSettings::default();
        saved.labs.refined_navigation = true;
        assert!(!feature.enabled_under(&saved, policy));
        let mut loaded = saved.clone();
        policy.enforce(&mut loaded);
        assert!(!loaded.labs.refined_navigation);
        let mut written = loaded.clone();
        policy.keep_saved(&mut written, &saved);
        assert!(written.labs.refined_navigation);
    }
}
