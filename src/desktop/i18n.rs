//! UI translations for the port shells, keyed by the English source
//! string. The language follows the system locale unless a persisted
//! interface-language choice overrides it; unknown locales and
//! untranslated strings fall back to English. Composite strings are `{}`
//! templates filled through [`tr_fill`].

use std::collections::HashMap;
use std::sync::OnceLock;

#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};
use strings::TRANSLATIONS;

mod agent_card;
mod agents;
mod airpods_direct;
mod airpods_stereo;
mod backup_microphone;
mod bluetooth_warm;
mod calls;
mod capture_intro;
mod capture_unification;
mod chinese_output;
mod classic_indicator;
mod cleanup;
mod cleanup_language;
mod clipboard_phrase;
mod clock;
mod cohere_v2;
mod compositor_shortcuts;
mod confirm_cancel;
mod copy_qr_codes;
mod dictation_menu;
mod dictation_mic;
mod dutch;
mod failures;
mod french;
mod hide_unanswered_invites;
mod history;
mod history_actions;
mod horizon_typing;
mod hud_height;
mod hungarian;
mod italian;
mod keep_long_dictations;
mod labs;
mod last_session;
mod local_ocr;
mod meet_app;
mod meet_calendar_account;
mod meeting_audio_source;
mod meeting_events;
mod meeting_exclude_dictation;
mod meeting_import_cli;
mod meeting_menu_bar_timer;
mod meeting_mute;
mod meeting_pause;
mod meeting_radar;
mod meeting_retranscribe;
mod meeting_shortcut;
mod meeting_tags;
mod meetings;
mod menu;
mod middle_mouse;
mod model_switch;
mod models_dev;
mod navigation;
pub(crate) mod numbers;
mod onboarding;
mod only_my_languages;
mod paste_dictation_audio;
mod paste_inspector;
mod portuguese;
mod recording_editor;
mod recording_hud;
mod recording_shift_ink;
mod remember_redaction;
mod remote_transcription;
mod rise_and_fall;
mod routing;
mod russian;
mod screenshot_arrows;
mod screenshot_copy_closes;
mod screenshot_workflow;
mod screenshots;
mod settings;
mod settings_rows;
mod settings_search;
mod shortcut_paste;
mod shortcut_picks_mode;
mod shortcut_screens;
mod shortcuts;
mod signature;
mod sound_alike_vocabulary;
mod sound_server;
mod space_after_dictation;
mod speaker_diarization;
mod speaker_names;
mod speaker_voice_names;
mod speech_engine_device;
mod start_in_menu_bar;
mod step_markers;
mod stills;
mod strings;
mod style;
mod text_language;
mod toggle_stop_immediately;
mod traditional_chinese;
mod transcript_edits;
mod translate_lab;
mod turkish;
mod unified_capture;
mod vocabulary_spellings;
mod voice_isolation;
mod voice_remote;
mod window_refresh;
mod windows_proxy_sign_in;

#[cfg(test)]
pub(crate) use clock::set_test_hour_cycle;
pub(crate) use clock::{clock_time, twelve_hour_clock, twenty_four_hour_clock};

/// A persisted interface-language code (`None` follows the system) and its
/// native name.
pub(crate) type LanguageChoice = (Option<&'static str>, &'static str);

/// The selectable interface languages: persisted code and native name. The
/// leading `None` entry follows the system display language. Português
/// (Brasil), Français, 繁體中文, Русский, Magyar, Türkçe, Italiano, and
/// Nederlands have not had a native speaker's review yet.
pub(crate) const LANGUAGE_CHOICES: &[LanguageChoice] = &[
    (None, "System"),
    (Some("en"), "English"),
    (Some("pl"), "Polski"),
    (Some("zh"), "简体中文"),
    (Some("zh-Hant"), "繁體中文"),
    (Some("ja"), "日本語"),
    (Some("de"), "Deutsch"),
    (Some("es"), "Español"),
    (Some("uk"), "Українська"),
    (Some("pt"), "Português (Brasil)"),
    (Some("fr"), "Français"),
    (Some("ru"), "Русский"),
    (Some("hu"), "Magyar"),
    (Some("tr"), "Türkçe"),
    (Some("it"), "Italiano"),
    (Some("nl"), "Nederlands"),
];

/// [`LANGUAGE_CHOICES`] in the order the select offers them: System first,
/// then every language by the name it displays.
pub(crate) fn language_menu_order() -> Vec<LanguageChoice> {
    let mut ordered = LANGUAGE_CHOICES.to_vec();
    ordered.sort_by_cached_key(|(code, name)| (code.is_some(), tr(name).to_lowercase()));
    ordered
}

/// Active language column into [`TRANSLATIONS`]; 255 means English.
#[cfg(not(test))]
static CURRENT: AtomicU8 = AtomicU8::new(255);

// Tests render scenes in different languages concurrently, so each test
// thread has its own language.
#[cfg(test)]
thread_local! {
    static CURRENT: std::cell::Cell<u8> = const { std::cell::Cell::new(ENGLISH) };
}

#[cfg(not(test))]
fn current() -> u8 {
    CURRENT.load(Ordering::Relaxed)
}

#[cfg(test)]
fn current() -> u8 {
    CURRENT.get()
}

#[cfg(not(test))]
fn set_current(code: u8) {
    CURRENT.store(code, Ordering::Relaxed);
}

#[cfg(test)]
fn set_current(code: u8) {
    CURRENT.set(code);
}

const ENGLISH: u8 = 255;
/// Brazilian Portuguese, kept in its own table ([`portuguese::TRANSLATIONS`]).
const PORTUGUESE_COLUMN: u8 = 6;
/// French, kept in its own table ([`french::TRANSLATIONS`]).
const FRENCH_COLUMN: u8 = 7;
/// Traditional Chinese, drawn from the Simplified column
/// ([`traditional_chinese::table`]).
const TRADITIONAL_CHINESE_COLUMN: u8 = 8;
/// Russian, kept in its own table ([`russian::TRANSLATIONS`]).
const RUSSIAN_COLUMN: u8 = 9;
/// Hungarian, kept in its own table ([`hungarian::TRANSLATIONS`]).
const HUNGARIAN_COLUMN: u8 = 10;
/// Turkish, kept in its own table ([`turkish::TRANSLATIONS`]).
const TURKISH_COLUMN: u8 = 11;
/// Italian, kept in its own tables ([`italian::table`]).
const ITALIAN_COLUMN: u8 = 12;
/// Dutch, kept in its own tables ([`dutch::table`]).
const DUTCH_COLUMN: u8 = 13;

/// The column for a persisted code; `pt` (any Portuguese system language)
/// is Brazilian Portuguese, `fr` any French one, `ru` any Russian one, `hu`
/// any Hungarian one, `tr` any Turkish one, `it` any Italian one, and `nl`
/// any Dutch one (Belgian Dutch included).
fn column_for_code(code: &str) -> u8 {
    match code {
        "pl" => 0,
        "zh" => 1,
        "zh-Hant" => TRADITIONAL_CHINESE_COLUMN,
        "ja" => 2,
        "de" => 3,
        "es" => 4,
        "uk" => 5,
        "pt" => PORTUGUESE_COLUMN,
        "fr" => FRENCH_COLUMN,
        "ru" => RUSSIAN_COLUMN,
        "hu" => HUNGARIAN_COLUMN,
        "tr" => TURKISH_COLUMN,
        "it" => ITALIAN_COLUMN,
        "nl" => DUTCH_COLUMN,
        _ => ENGLISH,
    }
}

/// Resolve and activate the persisted language choice; `None` follows the
/// system locale. Safe to call again whenever the setting changes.
pub(crate) fn apply(setting: Option<&str>) {
    let locale = preferred_locale();
    let code = match setting {
        Some(code) => column_for_code(code),
        None => column_for_language_tag(&locale),
    };
    set_current(code);
    // Tests keep a language per thread; Rune's is the process's.
    #[cfg(not(test))]
    rune::text::set_language(text_language::for_interface(code, &locale));
}

/// The column for a system locale such as `zh-Hans-CN`, `zh_TW.UTF-8`, or
/// `pl`; unknown or empty tags stay English. Chinese with the Hant script,
/// or the Taiwan, Hong Kong, or Macau region, is Traditional Chinese.
fn column_for_language_tag(tag: &str) -> u8 {
    // POSIX locales carry an encoding and modifier: `zh_TW.UTF-8@euro`.
    let tag = tag.split(['.', '@']).next().unwrap_or_default();
    match primary_subtag(tag).as_deref() {
        Some("zh") if is_traditional_chinese(tag) => TRADITIONAL_CHINESE_COLUMN,
        Some(code) => column_for_code(code),
        None => ENGLISH,
    }
}

/// Whether a Chinese locale's script or region asks for Traditional
/// characters. An explicit script wins over the region (`zh-Hans-HK`).
fn is_traditional_chinese(tag: &str) -> bool {
    for subtag in tag.split(['-', '_']).skip(1) {
        match subtag.trim().to_ascii_lowercase().as_str() {
            "hant" | "tw" | "hk" | "mo" => return true,
            "hans" => return false,
            _ => {}
        }
    }
    false
}

/// The person's first preferred OS UI language tag in full (such as
/// `zh-Hant-TW` or `en-US`), or empty when the OS reports none.
fn preferred_locale() -> String {
    rune::system_languages()
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// The person's first preferred OS UI language as its primary subtag (such as
/// `pl` or `zh`), for choosing a speech model; falls back to `en`.
pub(crate) fn preferred_language() -> String {
    primary_subtag(&preferred_locale()).unwrap_or_else(|| "en".into())
}

/// `pt-BR` and `zh-Hans-CN` yield `pt` and `zh`.
fn primary_subtag(tag: &str) -> Option<String> {
    let subtag = tag.split(['-', '_']).next()?.trim().to_ascii_lowercase();
    (!subtag.is_empty()).then_some(subtag)
}

/// Translate one UI string. Returns the input unchanged for English or for
/// strings missing from the table, so dynamic values pass through safely.
pub(crate) fn tr(english: &str) -> &str {
    let column = current();
    if column == ENGLISH {
        return english;
    }
    if column == TRADITIONAL_CHINESE_COLUMN {
        return match traditional_chinese::table().get(english) {
            Some(text) => text.as_str(),
            None => english,
        };
    }
    let table = match column {
        PORTUGUESE_COLUMN => portuguese::table(),
        FRENCH_COLUMN => french::table(),
        RUSSIAN_COLUMN => russian::table(),
        HUNGARIAN_COLUMN => hungarian::table(),
        TURKISH_COLUMN => turkish::table(),
        ITALIAN_COLUMN => italian::table(),
        DUTCH_COLUMN => dutch::table(),
        _ => &tables()[column as usize],
    };
    table.get(english).copied().unwrap_or(english)
}

/// A menu label in the interface language: macOS's title case in English
/// (`english_title`), else the window's sentence-case label translated, with
/// the title's trailing `…` kept.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn menu_label(english_title: &str, translated: &str) -> String {
    if current() == ENGLISH {
        return english_title.into();
    }
    match english_title.strip_suffix('…') {
        Some(_) if !translated.ends_with('…') => format!("{translated}…"),
        _ => translated.into(),
    }
}

/// Translate a `{}` template and substitute the dynamic value, keeping
/// language-specific word order intact.
pub(crate) fn tr_fill(template: &str, value: &str) -> String {
    tr(template).replace("{}", value)
}

/// Translate a template with named `{name}` placeholders and fill them, so
/// each language can order the values as its grammar needs.
pub(crate) fn tr_named(template: &str, values: &[(&str, &str)]) -> String {
    values
        .iter()
        .fold(tr(template).to_string(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
}

/// A compact, translated age label for an event timestamp.
pub(crate) fn event_age(timestamp_ms: u64) -> String {
    event_age_at(timestamp_ms, crate::history::now_ms())
}

pub(crate) fn event_age_at(timestamp_ms: u64, now: u64) -> String {
    let seconds = now.saturating_sub(timestamp_ms) / 1_000;
    let (template, value) = match seconds {
        0..=59 => ("{}s ago", seconds),
        60..=3_599 => ("{}m ago", seconds / 60),
        3_600..=86_399 => ("{}h ago", seconds / 3_600),
        _ => ("{}d ago", seconds / 86_400),
    };
    tr_fill(template, &value.to_string())
}

fn tables() -> &'static [HashMap<&'static str, &'static str>; 6] {
    static TABLES: OnceLock<[HashMap<&'static str, &'static str>; 6]> = OnceLock::new();
    TABLES.get_or_init(|| {
        std::array::from_fn(|column| {
            all_translations()
                .map(|(english, translated)| (*english, translated[column]))
                .collect()
        })
    })
}

/// Every translated string: the main, Meetings, Labs, microphone mute,
/// Dictation style, failure, first-run, menu bar, History, Screenshots, and
/// Annotate Agents rows.
pub(super) fn all_translations() -> impl Iterator<Item = &'static (&'static str, [&'static str; 6])>
{
    // One flat list of tables: a `.chain` per table nests an iterator type
    // per table, which overflows the compiler's query depth.
    const TABLES: &[&[(&str, [&str; 6])]] = &[
        TRANSLATIONS,
        meetings::TRANSLATIONS,
        labs::TRANSLATIONS,
        meeting_audio_source::TRANSLATIONS,
        meeting_menu_bar_timer::TRANSLATIONS,
        dictation_menu::TRANSLATIONS,
        meeting_mute::TRANSLATIONS,
        meeting_pause::TRANSLATIONS,
        meeting_import_cli::TRANSLATIONS,
        meeting_exclude_dictation::TRANSLATIONS,
        windows_proxy_sign_in::TRANSLATIONS,
        meeting_radar::TRANSLATIONS,
        meeting_shortcut::TRANSLATIONS,
        confirm_cancel::TRANSLATIONS,
        middle_mouse::TRANSLATIONS,
        shortcut_paste::TRANSLATIONS,
        paste_inspector::TRANSLATIONS,
        last_session::TRANSLATIONS,
        speaker_names::TRANSLATIONS,
        style::TRANSLATIONS,
        signature::TRANSLATIONS,
        clipboard_phrase::TRANSLATIONS,
        agents::TRANSLATIONS,
        agent_card::TRANSLATIONS,
        failures::TRANSLATIONS,
        onboarding::TRANSLATIONS,
        menu::TRANSLATIONS,
        history::TRANSLATIONS,
        screenshot_workflow::TRANSLATIONS,
        recording_editor::TRANSLATIONS,
        screenshots::TRANSLATIONS,
        stills::TRANSLATIONS,
        capture_intro::TRANSLATIONS,
        capture_unification::TRANSLATIONS,
        unified_capture::TRANSLATIONS,
        routing::TRANSLATIONS,
        chinese_output::TRANSLATIONS,
        cohere_v2::TRANSLATIONS,
        classic_indicator::TRANSLATIONS,
        meet_app::TRANSLATIONS,
        bluetooth_warm::TRANSLATIONS,
        dictation_mic::TRANSLATIONS,
        backup_microphone::TRANSLATIONS,
        airpods_direct::TRANSLATIONS,
        airpods_stereo::TRANSLATIONS,
        meeting_events::TRANSLATIONS,
        meeting_tags::TRANSLATIONS,
        meeting_retranscribe::TRANSLATIONS,
        rise_and_fall::TRANSLATIONS,
        voice_remote::TRANSLATIONS,
        window_refresh::TRANSLATIONS,
        horizon_typing::TRANSLATIONS,
        space_after_dictation::TRANSLATIONS,
        paste_dictation_audio::TRANSLATIONS,
        vocabulary_spellings::TRANSLATIONS,
        sound_alike_vocabulary::TRANSLATIONS,
        only_my_languages::TRANSLATIONS,
        settings_rows::TRANSLATIONS,
        shortcut_picks_mode::TRANSLATIONS,
        shortcut_screens::TRANSLATIONS,
        navigation::TRANSLATIONS,
        screenshot_arrows::TRANSLATIONS,
        screenshot_copy_closes::TRANSLATIONS,
        recording_shift_ink::TRANSLATIONS,
        remember_redaction::TRANSLATIONS,
        step_markers::TRANSLATIONS,
        copy_qr_codes::TRANSLATIONS,
        keep_long_dictations::TRANSLATIONS,
        speech_engine_device::TRANSLATIONS,
        shortcuts::TRANSLATIONS,
        compositor_shortcuts::TRANSLATIONS,
        history_actions::TRANSLATIONS,
        start_in_menu_bar::TRANSLATIONS,
        speaker_diarization::TRANSLATIONS,
        speaker_voice_names::TRANSLATIONS,
        cleanup_language::TRANSLATIONS,
        settings::TRANSLATIONS,
        settings_search::TRANSLATIONS,
        sound_server::TRANSLATIONS,
        toggle_stop_immediately::TRANSLATIONS,
        hide_unanswered_invites::TRANSLATIONS,
        meet_calendar_account::TRANSLATIONS,
        translate_lab::TRANSLATIONS,
        local_ocr::TRANSLATIONS,
        recording_hud::TRANSLATIONS,
        remote_transcription::TRANSLATIONS,
        models_dev::TRANSLATIONS,
    ];
    TABLES.iter().flat_map(|table| table.iter())
}

#[cfg(test)]
mod tests {
    use super::all_translations;
    use super::primary_subtag;

    #[test]
    fn system_language_tags_choose_their_interface_column() {
        use super::{
            ENGLISH, LANGUAGE_CHOICES, PORTUGUESE_COLUMN, column_for_code, column_for_language_tag,
        };
        assert_eq!(column_for_language_tag("zh-Hans-CN"), column_for_code("zh"));
        assert_eq!(column_for_language_tag("zh"), column_for_code("zh"));
        assert_eq!(column_for_language_tag("pl"), column_for_code("pl"));
        assert_eq!(column_for_language_tag("pt-BR"), PORTUGUESE_COLUMN);
        assert_eq!(column_for_language_tag("pt_PT"), PORTUGUESE_COLUMN);
        assert_eq!(column_for_code("pt"), PORTUGUESE_COLUMN);
        assert_eq!(column_for_language_tag(""), ENGLISH);
        assert!(LANGUAGE_CHOICES.contains(&(Some("pt"), "Português (Brasil)")));
        assert_eq!(column_for_language_tag("fr-FR"), super::FRENCH_COLUMN);
        assert_eq!(column_for_language_tag("fr_CA"), super::FRENCH_COLUMN);
        assert_eq!(column_for_code("fr"), super::FRENCH_COLUMN);
        assert!(LANGUAGE_CHOICES.contains(&(Some("fr"), "Français")));
        assert_eq!(column_for_language_tag("ru-RU"), super::RUSSIAN_COLUMN);
        assert_eq!(
            column_for_language_tag("ru_RU.UTF-8"),
            super::RUSSIAN_COLUMN
        );
        assert_eq!(column_for_code("ru"), super::RUSSIAN_COLUMN);
        assert!(LANGUAGE_CHOICES.contains(&(Some("ru"), "Русский")));
        assert_eq!(column_for_language_tag("hu-HU"), super::HUNGARIAN_COLUMN);
        assert_eq!(
            column_for_language_tag("hu_HU.UTF-8"),
            super::HUNGARIAN_COLUMN
        );
        assert_eq!(column_for_code("hu"), super::HUNGARIAN_COLUMN);
        assert!(LANGUAGE_CHOICES.contains(&(Some("hu"), "Magyar")));
        assert_eq!(column_for_language_tag("tr-TR"), super::TURKISH_COLUMN);
        assert_eq!(
            column_for_language_tag("tr_TR.UTF-8"),
            super::TURKISH_COLUMN
        );
        assert_eq!(column_for_code("tr"), super::TURKISH_COLUMN);
        assert!(LANGUAGE_CHOICES.contains(&(Some("tr"), "Türkçe")));
        assert_eq!(column_for_language_tag("it-IT"), super::ITALIAN_COLUMN);
        assert_eq!(
            column_for_language_tag("it_CH.UTF-8"),
            super::ITALIAN_COLUMN
        );
        assert_eq!(column_for_code("it"), super::ITALIAN_COLUMN);
        assert!(LANGUAGE_CHOICES.contains(&(Some("it"), "Italiano")));
        assert_eq!(column_for_language_tag("nl-NL"), super::DUTCH_COLUMN);
        assert_eq!(column_for_language_tag("nl_BE.UTF-8"), super::DUTCH_COLUMN);
        assert_eq!(column_for_code("nl"), super::DUTCH_COLUMN);
        assert!(LANGUAGE_CHOICES.contains(&(Some("nl"), "Nederlands")));
    }

    #[test]
    fn the_interface_language_menu_is_system_first_then_alphabetical() {
        use super::{LANGUAGE_CHOICES, language_menu_order, tr};
        let ordered = language_menu_order();
        assert_eq!(ordered[0], (None, "System"), "System stays first");
        let labels: Vec<&str> = ordered[1..].iter().map(|(_, name)| tr(name)).collect();
        assert!(
            labels
                .windows(2)
                .all(|pair| pair[0].to_lowercase() <= pair[1].to_lowercase()),
            "{labels:?}"
        );
        let mut codes: Vec<Option<&str>> = ordered.iter().map(|(code, _)| *code).collect();
        codes.sort();
        let mut wanted: Vec<Option<&str>> =
            LANGUAGE_CHOICES.iter().map(|(code, _)| *code).collect();
        wanted.sort();
        assert_eq!(codes, wanted, "every language is still offered once");
    }

    #[test]
    fn traditional_chinese_locales_choose_traditional_and_others_simplified() {
        use super::{
            LANGUAGE_CHOICES, TRADITIONAL_CHINESE_COLUMN, column_for_code, column_for_language_tag,
        };
        for tag in [
            "zh-Hant-TW",
            "zh-Hant",
            "zh-TW",
            "zh_HK.UTF-8",
            "zh-MO",
            "zh-Hant-CN",
        ] {
            assert_eq!(
                column_for_language_tag(tag),
                TRADITIONAL_CHINESE_COLUMN,
                "{tag}"
            );
        }
        for tag in [
            "zh-Hans-CN",
            "zh-CN",
            "zh-SG",
            "zh-Hans-HK",
            "zh_CN.UTF-8",
            "zh",
        ] {
            assert_eq!(column_for_language_tag(tag), column_for_code("zh"), "{tag}");
        }
        assert_eq!(column_for_code("zh-Hant"), TRADITIONAL_CHINESE_COLUMN);
        assert!(LANGUAGE_CHOICES.contains(&(Some("zh"), "简体中文")));
        assert!(LANGUAGE_CHOICES.contains(&(Some("zh-Hant"), "繁體中文")));
    }

    #[test]
    fn traditional_chinese_translates_with_its_column() {
        super::set_current(super::TRADITIONAL_CHINESE_COLUMN);
        assert_eq!(super::tr("Don't switch"), "不切換");
        assert_eq!(super::tr("Not installed"), "未安裝");
        assert_eq!(super::tr_fill("Remove {}?", "x"), "移除 x？");
        super::set_current(super::ENGLISH);
        assert_eq!(super::tr("Don't switch"), "Don't switch");
    }

    #[test]
    fn french_translates_with_its_column() {
        super::set_current(super::FRENCH_COLUMN);
        assert_eq!(super::tr("Don't switch"), "Ne pas changer");
        assert_eq!(super::tr_fill("Remove {}?", "x"), "Supprimer x ?");
        super::set_current(super::ENGLISH);
        assert_eq!(super::tr("Don't switch"), "Don't switch");
    }

    #[test]
    fn russian_translates_with_its_column() {
        super::set_current(super::RUSSIAN_COLUMN);
        assert_eq!(super::tr("Don't switch"), "Не переключать");
        assert_eq!(super::tr_fill("Remove {}?", "x"), "Удалить x?");
        super::set_current(super::ENGLISH);
        assert_eq!(super::tr("Don't switch"), "Don't switch");
    }

    #[test]
    fn hungarian_translates_with_its_column() {
        super::set_current(super::HUNGARIAN_COLUMN);
        assert_eq!(super::tr("Don't switch"), "Ne váltson");
        assert_eq!(super::tr_fill("Remove {}?", "x"), "Eltávolítja ezt: x?");
        super::set_current(super::ENGLISH);
        assert_eq!(super::tr("Don't switch"), "Don't switch");
    }

    #[test]
    fn turkish_translates_with_its_column() {
        super::set_current(super::TURKISH_COLUMN);
        assert_eq!(super::tr("Don't switch"), "Değiştirme");
        assert_eq!(super::tr_fill("Remove {}?", "x"), "x kaldırılsın mı?");
        super::set_current(super::ENGLISH);
        assert_eq!(super::tr("Don't switch"), "Don't switch");
    }

    #[test]
    fn italian_translates_with_its_column() {
        super::set_current(super::ITALIAN_COLUMN);
        assert_eq!(super::tr("Don't switch"), "Non cambiare");
        assert_eq!(super::tr_fill("Remove {}?", "x"), "Rimuovere x?");
        super::set_current(super::ENGLISH);
        assert_eq!(super::tr("Don't switch"), "Don't switch");
    }

    #[test]
    fn dutch_translates_with_its_column() {
        super::set_current(super::DUTCH_COLUMN);
        assert_eq!(super::tr("Don't switch"), "Niet wisselen");
        assert_eq!(super::tr_fill("Remove {}?", "x"), "x verwijderen?");
        super::set_current(super::ENGLISH);
        assert_eq!(super::tr("Don't switch"), "Don't switch");
    }

    #[test]
    fn portuguese_translates_with_its_column() {
        super::set_current(super::PORTUGUESE_COLUMN);
        assert_eq!(super::tr("Labs"), "Labs");
        assert_eq!(super::tr("Don't switch"), "Não trocar");
        assert_eq!(super::tr_fill("Remove {}?", "x"), "Remover x?");
        super::set_current(super::ENGLISH);
        assert_eq!(super::tr("Don't switch"), "Don't switch");
    }

    #[test]
    fn clock_times_are_twelve_hour_in_english_and_twenty_four_hour_elsewhere() {
        super::set_test_hour_cycle(None);
        super::apply(Some("en"));
        assert_eq!(super::clock_time(13, 5), "1:05 PM");
        assert_eq!(super::clock_time(1, 5), "1:05 AM");
        assert_eq!(super::clock_time(0, 5), "12:05 AM");
        assert_eq!(super::clock_time(12, 0), "12:00 PM");
        assert_eq!(super::twelve_hour_clock(14, 30), "2:30 PM");
        assert_eq!(super::twenty_four_hour_clock(14, 30), "14:30");
        super::apply(Some("de"));
        assert_eq!(super::clock_time(13, 5), "13:05");
        assert_eq!(super::clock_time(1, 5), "01:05");
        assert_eq!(super::clock_time(0, 5), "00:05");
        assert_eq!(super::clock_time(12, 0), "12:00");
        // Reading a title written in English works in any language.
        assert_eq!(super::twelve_hour_clock(14, 30), "2:30 PM");
        super::apply(Some("en"));
    }

    #[test]
    fn clock_times_follow_explicit_os_hour_cycle_independent_of_language() {
        super::apply(Some("en"));
        super::set_test_hour_cycle(Some(rune::HourCycle::H24));
        assert_eq!(super::clock_time(13, 5), "13:05");
        assert_eq!(super::clock_time(0, 5), "00:05");
        assert_eq!(super::clock_time(12, 0), "12:00");

        super::apply(Some("de"));
        super::set_test_hour_cycle(Some(rune::HourCycle::H12));
        assert_eq!(super::clock_time(13, 5), "1:05 PM");
        assert_eq!(super::clock_time(0, 5), "12:05 AM");
        assert_eq!(super::clock_time(12, 0), "12:00 PM");

        super::set_test_hour_cycle(None);
        super::apply(Some("en"));
    }

    #[test]
    fn preferred_language_tags_reduce_to_their_primary_subtag() {
        assert_eq!(primary_subtag("pt-BR").as_deref(), Some("pt"));
        assert_eq!(primary_subtag("zh-Hans-CN").as_deref(), Some("zh"));
        assert_eq!(primary_subtag("en").as_deref(), Some("en"));
        assert_eq!(primary_subtag(""), None);
    }

    fn extra_language_tables() -> [(
        &'static str,
        &'static std::collections::HashMap<&'static str, &'static str>,
    ); 7] {
        [
            ("French", super::french::table()),
            ("Portuguese", super::portuguese::table()),
            ("Russian", super::russian::table()),
            ("Hungarian", super::hungarian::table()),
            ("Turkish", super::turkish::table()),
            ("Italian", super::italian::table()),
            ("Dutch", super::dutch::table()),
        ]
    }

    fn extra_language_entries() -> [(&'static str, Vec<(&'static str, &'static str)>); 7] {
        [
            ("French", super::french::entries().collect()),
            ("Portuguese", super::portuguese::entries().collect()),
            ("Russian", super::russian::entries().collect()),
            ("Hungarian", super::hungarian::entries().collect()),
            ("Turkish", super::turkish::entries().collect()),
            ("Italian", super::italian::entries().collect()),
            ("Dutch", super::dutch::entries().collect()),
        ]
    }

    /// Asserts that `english` has a non-empty translation in every supported
    /// non-English language: the 6-column table, French, Portuguese, Russian,
    /// Hungarian, Turkish, Italian, Dutch, and Traditional Chinese.
    fn assert_every_language(
        six_column: &std::collections::HashMap<&'static str, [&'static str; 6]>,
        english: &str,
    ) {
        let translations = six_column
            .get(english)
            .unwrap_or_else(|| panic!("{english:?} has no translations"));
        assert!(
            translations
                .iter()
                .all(|translation| !translation.is_empty()),
            "{english:?} is missing a language"
        );
        for (language, table) in extra_language_tables() {
            assert!(
                table.get(english).is_some_and(|text| !text.is_empty()),
                "{language} has no translation for {english:?}"
            );
        }
        assert!(
            super::traditional_chinese::table()
                .get(english)
                .is_some_and(|text| !text.is_empty()),
            "Traditional Chinese has no translation for {english:?}"
        );
    }

    #[test]
    fn templates_keep_their_placeholder_in_every_language() {
        for (english, translated) in all_translations() {
            if english.contains("{}") {
                for translation in translated {
                    assert!(
                        translation.contains("{}"),
                        "translation of {english:?} lost its placeholder: {translation:?}"
                    );
                }
            }
        }
        for (language, entries) in extra_language_entries() {
            for (english, translation) in entries {
                if english.contains("{}") {
                    assert!(
                        translation.contains("{}"),
                        "{language} translation of {english:?} lost its placeholder: {translation:?}"
                    );
                }
            }
        }
        for (english, translation) in super::traditional_chinese::table() {
            if english.contains("{}") {
                assert!(
                    translation.contains("{}"),
                    "Traditional Chinese translation of {english:?} lost its placeholder: {translation:?}"
                );
            }
        }
    }

    /// Every source that translates, on every OS.
    const SOURCES: &[&str] = &[
        include_str!("activity.rs"),
        include_str!("opencode_catalog.rs"),
        include_str!("../recognition.rs"),
        include_str!("../rune_ui.rs"),
        include_str!("../rune_ui/activity.rs"),
        include_str!("../rune_ui/agent_card.rs"),
        include_str!("../rune_ui/agent_card/sheet.rs"),
        include_str!("../rune_ui/agent_card/tutorial.rs"),
        include_str!("../rune_ui/drop_transcribe.rs"),
        include_str!("../rune_ui/meetings/again.rs"),
        include_str!("../rune_ui/explainer.rs"),
        include_str!("../rune_ui/fun.rs"),
        include_str!("../rune_ui/general.rs"),
        include_str!("../rune_ui/general/chinese.rs"),
        include_str!("../rune_ui/general/extra_shortcuts.rs"),
        include_str!("../rune_ui/general/page.rs"),
        include_str!("../rune_ui/general/page_v2.rs"),
        include_str!("../rune_ui/general/shortcuts.rs"),
        include_str!("../rune_ui/find_popover.rs"),
        include_str!("../rune_ui/find_popover/catalog.rs"),
        include_str!("../rune_ui/find_popover/rank.rs"),
        include_str!("../rune_ui/find_popover/sidebar.rs"),
        include_str!("../rune_ui/history.rs"),
        include_str!("../rune_ui/history/heatmap.rs"),
        include_str!("../rune_ui/history/stats.rs"),
        include_str!("../rune_ui/history/selection.rs"),
        include_str!("../rune_ui/hud_lab.rs"),
        include_str!("../rune_ui/labs.rs"),
        include_str!("../rune_ui/labs/group.rs"),
        include_str!("../rune_ui/labs/clipboard_phrase.rs"),
        include_str!("../rune_ui/picker/remote/mod.rs"),
        include_str!("../rune_ui/picker/remote/card.rs"),
        include_str!("../rune_ui/picker/remote/console.rs"),
        include_str!("../rune_ui/picker/remote/custom.rs"),
        include_str!("../rune_ui/picker/remote/custom/rows.rs"),
        include_str!("../rune_ui/picker/remote/opencode.rs"),
        include_str!("../rune_ui/picker/remote/opencode_remote.rs"),
        include_str!("../rune_ui/picker/remote/selection.rs"),
        include_str!("../rune_ui/picker/remote/console_rows.rs"),
        include_str!("../rune_ui/picker/remote/custom_fields.rs"),
        include_str!("../rune_ui/picker/remote/model_rows.rs"),
        include_str!("../rune_ui/picker/remote/search_picker.rs"),
        include_str!("../rune_ui/labs/hud_height.rs"),
        include_str!("../rune_ui/labs/live_text.rs"),
        include_str!("../rune_ui/labs/screenshots.rs"),
        include_str!("../rune_ui/labs/recording.rs"),
        include_str!("../rune_ui/labs/screenshots/actions.rs"),
        include_str!("../rune_ui/labs/screenshots/history.rs"),
        include_str!("../rune_ui/labs/screenshots/stills.rs"),
        include_str!("../rune_ui/labs/signature.rs"),
        include_str!("../rune_ui/labs/store.rs"),
        include_str!("../rune_ui/labs/stop_phrase.rs"),
        include_str!("../rune_ui/labs/translate.rs"),
        include_str!("../rune_ui/translate.rs"),
        include_str!("../rune_ui/translate/view.rs"),
        include_str!("../translate/session.rs"),
        include_str!("../rune_ui/labs/voice_prompt.rs"),
        include_str!("../rune_ui/linux_host.rs"),
        include_str!("../rune_ui/list_detail.rs"),
        include_str!("../rune_ui/lists.rs"),
        include_str!("../rune_ui/macos_host.rs"),
        include_str!("../rune_ui/meeting_capsules.rs"),
        include_str!("../rune_ui/meeting_capsules/call_ended.rs"),
        include_str!("../rune_ui/meeting_capsules/panel.rs"),
        include_str!("../rune_ui/meeting_capsules/radar.rs"),
        include_str!("../rune_ui/meetings.rs"),
        include_str!("../rune_ui/meetings/detail.rs"),
        include_str!("../rune_ui/meetings/radar_terms.rs"),
        include_str!("../rune_ui/meetings/selection.rs"),
        include_str!("../rune_ui/meetings/setup.rs"),
        include_str!("../rune_ui/meetings/tags.rs"),
        include_str!("../rune_ui/models.rs"),
        include_str!("../rune_ui/found.rs"),
        include_str!("../rune_ui/found_choice.rs"),
        include_str!("../rune_ui/model_details.rs"),
        include_str!("../rune_ui/model_import.rs"),
        include_str!("../rune_ui/modes.rs"),
        include_str!("../rune_ui/modes/neutral_voice.rs"),
        include_str!("../rune_ui/modes/prompt_rewrite.rs"),
        include_str!("../rune_ui/modes/short_rewrite.rs"),
        include_str!("../rune_ui/onboarding_kit/first_run.rs"),
        include_str!("../rune_ui/onboarding_kit/flows.rs"),
        include_str!("../rune_ui/onboarding_kit/game.rs"),
        include_str!("../rune_ui/onboarding_kit/game/certificate.rs"),
        include_str!("../rune_ui/onboarding_kit/landing.rs"),
        include_str!("../rune_ui/onboarding_kit/live.rs"),
        include_str!("../rune_ui/onboarding_kit/permissions.rs"),
        include_str!("../rune_ui/onboarding_kit/pill.rs"),
        include_str!("../rune_ui/onboarding_kit/stories.rs"),
        include_str!("../rune_ui/onboarding_kit/versus.rs"),
        include_str!("../rune_ui/output.rs"),
        include_str!("../rune_ui/output/cleanup.rs"),
        include_str!("../rune_ui/screenshot_history.rs"),
        include_str!("../rune_ui/screenshot_history/actions.rs"),
        include_str!("../rune_ui/screenshot_history/view.rs"),
        include_str!("../rune_ui/screenshot_pin.rs"),
        include_str!("../rune_ui/screenshot_thumbnail.rs"),
        include_str!("../rune_ui/screenshot_thumbnail/files.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/stack_delete.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/card.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/card/actions.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/card/menu.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/card/metadata.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/captures.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/editor.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/editor/layers.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/editor/view.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/editor/recording/shell.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/editor/recording/shell/transport.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/editor/recording/timeline.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/editor/recording/panels.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/screenshot_thumbnail/editor/recording/render.rs"),
        include_str!("../screenshots.rs"),
        include_str!("../screenshots/ocr.rs"),
        #[cfg(hex_capture)]
        include_str!("../screenshots/toolbar.rs"),
        #[cfg(hex_capture)]
        include_str!("../screenshots/unified.rs"),
        include_str!("../rune_ui/picker.rs"),
        include_str!("../rune_ui/picker/compare.rs"),
        include_str!("../rune_ui/picker/facts.rs"),
        include_str!("../rune_ui/picker/list.rs"),
        include_str!("../rune_ui/platform_settings.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/scrawl.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture/mod.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture/shortcuts.rs"),
        #[cfg(all(target_os = "macos", hex_capture))]
        include_str!("../rune_ui/capture/screenshots.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture/recording.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture/after_capture.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture/annotate.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture/intro.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/mod.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/flow.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/flow/step.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/list_view.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/flow/routes.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/flow/done.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/flow/press.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/flow/words.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/surface.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/undo_ring.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/view.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/picker.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/picker/unified.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/picker/badge_layout.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/picker/unified_bar.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/picker/unified_options.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/toolbar.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/contract.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/host.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/host/bridge.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/host/drawing.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/host/effects.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/icons.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/live.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/live_view.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/menus.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/mod.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/options.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/selection.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/selection/indicators.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/selection/readout.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/setup.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/setup/metrics.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/setup_view.rs"),
        #[cfg(hex_capture)]
        include_str!("../rune_ui/capture_capsule/hud/tooltip.rs"),
        include_str!("../rune_ui/settings.rs"),
        include_str!("../rune_ui/settings/grants.rs"),
        include_str!("../rune_ui/sidebar.rs"),
        include_str!("../rune_ui/sidebar_update.rs"),
        include_str!("../rune_ui/shortcut_mode.rs"),
        include_str!("../rune_ui/sound_sets.rs"),
        include_str!("../rune_ui/calls.rs"),
        include_str!("../rune_ui/meeting_capsules/offer.rs"),
        include_str!("../rune_ui/speech_model.rs"),
        include_str!("../rune_ui/vocabulary.rs"),
        include_str!("../rune_ui/windows_host.rs"),
        include_str!("tray_menu.rs"),
        include_str!("../updater/presentation.rs"),
        include_str!("../calendar_menu.rs"),
        include_str!("../macos_rune/status_item.rs"),
        include_str!("../rune_ui/history/unified.rs"),
        include_str!("../rune_ui/onboarding_kit/first_screen.rs"),
        include_str!("../rune_ui/onboarding_kit/login.rs"),
        include_str!("../rune_ui/onboarding_kit/versus/stage_fx.rs"),
        include_str!("../rune_ui/meetings_host.rs"),
        include_str!("../windows/app.rs"),
        include_str!("../windows/rune.rs"),
        include_str!("../rune_hud.rs"),
        include_str!("../rune_hud/hover_lock.rs"),
        include_str!("../voice_remote/hud.rs"),
    ];

    /// The string literals passed to `tr`, `tr_fill`, `tr_named`, and
    /// `tr_both`.
    fn translated_literals(source: &str) -> Vec<String> {
        let mut literals = Vec::new();
        for call in ["tr(", "tr_fill(", "tr_named(", "tr_both("] {
            for (start, _) in source.match_indices(call) {
                let preceded_by_ident = source[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|character| character.is_alphanumeric() || character == '_');
                if preceded_by_ident {
                    continue;
                }
                let rest = source[start + call.len()..].trim_start();
                let Some(rest) = rest.strip_prefix('"') else {
                    continue;
                };
                let mut literal = String::new();
                let mut characters = rest.chars();
                while let Some(character) = characters.next() {
                    match character {
                        '"' => break,
                        '\\' => literal.extend(characters.next()),
                        other => literal.push(other),
                    }
                }
                literals.push(literal);
            }
        }
        literals
    }

    #[test]
    fn every_interface_string_has_every_language_table() {
        let keys: std::collections::HashSet<&str> =
            all_translations().map(|(english, _)| *english).collect();
        for (language, table) in extra_language_tables() {
            let missing: Vec<&str> = keys
                .iter()
                .copied()
                .filter(|english| table.get(english).is_none_or(|text| text.is_empty()))
                .collect();
            assert!(missing.is_empty(), "no {language} for {missing:?}");
            let stale: Vec<&str> = table
                .keys()
                .copied()
                .filter(|english| !keys.contains(english))
                .collect();
            assert!(stale.is_empty(), "stale {language} keys: {stale:?}");
        }
        let traditional = super::traditional_chinese::table();
        let missing: Vec<&str> = keys
            .iter()
            .copied()
            .filter(|english| traditional.get(english).is_none_or(String::is_empty))
            .collect();
        assert!(missing.is_empty(), "no Traditional Chinese for {missing:?}");
    }

    #[test]
    fn every_translated_string_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        let mut checked = 0;
        for source in SOURCES {
            for literal in translated_literals(source) {
                assert_every_language(&table, literal.as_str());
                checked += 1;
            }
        }
        assert!(checked > 300, "only {checked} translated strings found");
    }

    /// The screenshot editor's arrow style picker strings live outside
    /// `SOURCES` and include enum-backed names, so check them directly.
    #[test]
    fn every_arrow_style_string_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in [
            "Arrow style",
            "Style",
            "Straight",
            "Curved",
            "Elbow",
            "Start cap",
            "End cap",
            "None",
            "Chevron",
            "Triangle",
            "Dot",
        ] {
            assert_every_language(&table, english);
        }
    }

    /// The refused-paste notice is looked up through a constant, not a `tr`
    /// literal at its call site, so its table entry is checked here.
    #[test]
    fn the_refused_paste_notice_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        assert_every_language(&table, crate::paste::POST_EVENT_REFUSED);
    }

    /// The blocked Windows paste notice is looked up through a constant too.
    #[test]
    fn the_blocked_windows_paste_notice_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        assert_every_language(&table, crate::paste::WINDOWS_PASTE_BLOCKED);
    }

    /// Labs › Confirm long cancels' notice is looked up through a constant
    /// too.
    #[test]
    fn the_confirm_cancel_notice_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        assert_every_language(&table, crate::dictation::cancel_confirm::NOTICE);
        assert_every_language(&table, crate::dictation::cancel_confirm::KEPT_NOTICE);
    }

    /// The sound picker translates each set's name and character, which are
    /// not literals at the call.
    #[test]
    fn every_sound_set_string_has_every_language() {
        use crate::feedback::SoundSet;
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        let strings = SoundSet::ALL
            .into_iter()
            .flat_map(|set| [set.name(), set.character()]);
        for english in strings {
            assert_every_language(&table, english);
        }
    }

    /// Each Labs card translates its feature's title and line, and each
    /// group header its title (`labs::Feature::title`, `summary`,
    /// `labs::Group::title`), which are not literals at the
    /// call.
    #[test]
    fn every_lab_card_string_has_every_language() {
        use crate::labs::Feature;
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        let strings = Feature::ALL
            .into_iter()
            .flat_map(|feature| [feature.title(), feature.summary()])
            .chain(crate::labs::Group::ALL.map(crate::labs::Group::title));
        for english in strings {
            assert_every_language(&table, english);
        }
    }

    /// The special-keys lab names one OS's keys in its summary, so a given
    /// build's `Feature::summary` is only one of the two sentences. Both are
    /// shown to someone, and both need every language on every OS.
    #[test]
    fn both_special_key_summaries_have_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in [
            "Use Menu, Pause, or Scroll Lock as a shortcut by itself, such as Caps Lock remapped to Menu",
            "Use Insert, Home, End, Page Up, or Page Down as a shortcut by itself",
        ] {
            assert_every_language(&table, english);
        }
    }

    /// The listener card translates the status each OS's host publishes,
    /// which is not a literal at the call.
    #[test]
    fn every_listener_status_has_every_language() {
        use crate::desktop::host::ListenerStatus;
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in ListenerStatus::ALL.into_iter().map(ListenerStatus::name) {
            assert_every_language(&table, english);
        }
    }

    /// The Appearance lab's theme picker translates each choice's name, which
    /// is not a literal at the call.
    #[test]
    fn every_appearance_theme_string_has_every_language() {
        use crate::app_settings::AppearanceTheme;
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in AppearanceTheme::ALL.into_iter().map(AppearanceTheme::name) {
            assert_every_language(&table, english);
        }
    }

    /// The Dictation style lab translates each choice's name and hint, which
    /// are not literals at the call.
    #[test]
    fn every_dictation_style_string_has_every_language() {
        use crate::app_settings::DictationStyle;
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in DictationStyle::ALL
            .into_iter()
            .flat_map(|style| [style.name(), style.hint()])
        {
            assert_every_language(&table, english);
        }
    }

    /// The Screenshots panes translate each capture choice's name and codec
    /// hint, which are not literals at the call. Format and codec names such
    /// as PNG and H.264 stay as they are.
    #[test]
    fn every_screenshot_choice_has_every_language() {
        use crate::app_settings::{
            ExportSize, MaxResolution, RecordKind, RecordingCodec, RecordingQuality,
            ScreenshotCorner, ScreenshotDestination, ScreenshotToolbar,
        };
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        let strings = ScreenshotToolbar::ALL
            .into_iter()
            .map(ScreenshotToolbar::name)
            .chain(
                ScreenshotCorner::ALL
                    .into_iter()
                    .map(ScreenshotCorner::name),
            )
            .chain(
                ScreenshotDestination::ALL
                    .into_iter()
                    .map(ScreenshotDestination::name),
            )
            .chain(RecordKind::ALL.into_iter().map(RecordKind::name))
            .chain(MaxResolution::ALL.into_iter().map(MaxResolution::name))
            .chain(
                RecordingQuality::ALL
                    .into_iter()
                    .map(RecordingQuality::name),
            )
            .chain(ExportSize::ALL.into_iter().map(ExportSize::name))
            .chain(RecordingCodec::ALL.into_iter().map(RecordingCodec::hint));
        for english in strings {
            assert_every_language(&table, english);
        }
    }

    /// Screenshot OCR looks up each result message through Message::render,
    /// which is not a literal at the call.
    #[test]
    fn every_ocr_message_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in [
            "Preparing text recognition…",
            "Reading text…",
            "Text copied",
            "No text found",
            "Couldn't read text. Try again.",
            "Text not copied. Press {} to copy it.",
            "Text not copied. Use {} in the menu bar.",
            "Copy text (OCR)",
        ] {
            assert_every_language(&table, english);
        }
    }

    /// HUD status and error notices are looked up through `HudError::message_key`
    /// constants in `screenshots/hud/state.rs`, `screenshots/hud_audio/model.rs`,
    /// and the HUD host, which are not literals at a `tr` call.
    #[test]
    fn every_hud_error_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in [
            "No microphone is selected",
            "The microphone couldn't start",
            "The microphone disconnected",
            "The microphone format changed",
            "Computer audio couldn't start",
            "Computer audio stopped",
            "The audio format changed",
            "The audio couldn't be saved",
            "The recording input is busy",
            "The recording input did not respond",
            "The recording input stopped",
            "That input is not audio",
            "Choose a valid area to record",
            "Choose a valid window to record",
            "The display is not available to record",
            "The previous selection is no longer available",
            "The camera is not available",
            "The camera disconnected",
            "Camera access denied",
            "System audio is not available",
            "The recording did not respond",
            "Using another microphone",
            "Using another camera",
            "Using another audio source",
            "Could not update recording controls",
        ] {
            assert_every_language(&table, english);
        }
    }

    /// The recording HUD's camera controls, frame names, and notices,
    /// including names returned through `HudCameraFrame::name` and copy
    /// constants rather than direct `tr` literals.
    #[test]
    fn every_camera_hud_string_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in [
            "Camera",
            "Choose camera",
            "Camera frame",
            "Circle",
            "Square",
            "Portrait",
            "Default camera",
            "Turn camera on",
            "Turn camera off",
            "Camera unavailable",
            "Camera off",
            "Camera access denied",
            "The camera disconnected",
            "The camera is not available",
            "Camera: {}",
            "Applies to the camera overlay. Its size adapts to the selected area.",
        ] {
            assert_every_language(&table, english);
        }
    }

    /// The recording editor's layer switches translate each layer's title
    /// through `Layer::title`, which is not a literal at the call.
    #[test]
    fn every_recording_layer_has_every_language() {
        let table: std::collections::HashMap<_, _> = all_translations().copied().collect();
        for english in ["Camera", "Drawing", "Clicks", "Shortcuts"] {
            assert_every_language(&table, english);
        }
    }

    #[test]
    fn named_placeholders_survive_translation() {
        let assert_named = |language: &str, english: &str, translation: &str| {
            let names = english
                .split('{')
                .skip(1)
                .filter_map(|part| part.split_once('}'))
                .map(|(name, _)| name)
                .filter(|name| !name.is_empty());
            for name in names {
                assert!(
                    translation.contains(&format!("{{{name}}}")),
                    "{language} translation of {english:?} lost {{{name}}}: {translation:?}"
                );
            }
        };
        for (english, translated) in all_translations() {
            for translation in translated {
                assert_named("six-column", english, translation);
            }
        }
        for (language, entries) in extra_language_entries() {
            for (english, translation) in entries {
                assert_named(language, english, translation);
            }
        }
        for (english, translation) in super::traditional_chinese::table() {
            assert_named("Traditional Chinese", english, translation);
        }
    }

    #[test]
    fn keys_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (english, _) in all_translations() {
            assert!(
                seen.insert(english),
                "duplicate translation key {english:?}"
            );
        }
        for (language, entries) in extra_language_entries() {
            let mut seen = std::collections::HashSet::new();
            for (english, _) in entries {
                assert!(
                    seen.insert(english),
                    "duplicate {language} translation key {english:?}"
                );
            }
        }
    }
}
