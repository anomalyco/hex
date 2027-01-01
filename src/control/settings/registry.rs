//! The `hex settings` key registry: every key, its kind, the retired names,
//! and the capability each key needs.

use crate::app_settings::HotkeySlot;

mod capture;
mod compat;
mod screenshots;

pub(super) use capture::CAPTURE_KEYS;
#[cfg(test)]
pub(super) use compat::NEEDS;
pub(super) use compat::{RETIRED, needs};
pub(super) use screenshots::SCREENSHOT_KEYS;

#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    Bool,
    Number {
        min: f64,
        max: f64,
    },
    #[cfg_attr(not(hex_capture), allow(dead_code))]
    Integer {
        min: u64,
        max: u64,
    },
    Choice(&'static [&'static str]),
    /// A choice whose values are whole numbers in settings.json.
    NumberChoice(&'static [&'static str]),
    Text,
    Shortcut(HotkeySlot),
    Path,
    Json,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Number { .. } => "number",
            Self::Integer { .. } => "integer",
            Self::Choice(_) | Self::NumberChoice(_) => "choice",
            Self::Text => "text",
            Self::Shortcut(_) => "shortcut",
            Self::Path => "path",
            Self::Json => "json",
        }
    }
}

pub(super) struct Key {
    pub(super) key: &'static str,
    pub(super) kind: Kind,
    /// `none` clears it.
    pub(super) optional: bool,
    /// Why it can't be set here, if it can't.
    pub(super) read_only: Option<&'static str>,
    /// Takes effect only in dev builds: stable keeps the value but reports
    /// it unavailable and refuses writes.
    pub(super) dev_build: bool,
    pub(super) about: &'static str,
}

const fn key(key: &'static str, kind: Kind, about: &'static str) -> Key {
    Key {
        key,
        kind,
        optional: false,
        read_only: None,
        dev_build: false,
        about,
    }
}

const fn optional(name: &'static str, kind: Kind, about: &'static str) -> Key {
    Key {
        optional: true,
        ..key(name, kind, about)
    }
}

const fn read_only(name: &'static str, kind: Kind, about: &'static str, why: &'static str) -> Key {
    Key {
        read_only: Some(why),
        ..key(name, kind, about)
    }
}

const UNIT: Kind = Kind::Number { min: 0.0, max: 1.0 };
const MODEL_CHANGE: &str = "change the transcription model with `hex model use`";

pub(super) const KEYS: &[Key] = &[
    key(
        "keyboard_model_switching.enabled",
        Kind::Bool,
        "Labs: switch the model when the keyboard input source changes (macOS, Windows, X11)",
    ),
    key(
        "keyboard_model_switching.mappings",
        Kind::Json,
        "Input-source IDs mapped to a model and language; absent sources don't switch (macOS, Windows, X11)",
    ),
    key(
        "labs.app_model_switching",
        Kind::Bool,
        "Saved opt-in: switch the speech model and language with the foreground application (macOS, Windows)",
    ),
    key(
        "release_microphone_while_idle",
        Kind::Bool,
        "Release the microphone between dictations",
    ),
    key(
        "sound_effects",
        Kind::Bool,
        "Play recording and error tones",
    ),
    key(
        "sound_effect_volume",
        UNIT,
        "Tone volume from 0 to 1; 0 turns tones off",
    ),
    key(
        "sound_theme",
        Kind::Choice(&[
            "classic",
            "signature",
            "click",
            "soft",
            "rise_and_fall",
            "wood",
            "analog",
            "thock",
        ]),
        "Which sounds play; classic (Classic keys) is the default, signature selects Kalimba, rise_and_fall plays only with labs.rise_and_fall_sounds on",
    ),
    optional(
        "microphone",
        Kind::Text,
        "Microphone by name; system-default (or none) follows the system's default input",
    ),
    key(
        "avoid_bluetooth_microphone",
        Kind::Bool,
        "System default records from the built-in or another wired microphone, not a Bluetooth headset's",
    ),
    key(
        "recording_audio_behavior",
        Kind::Choice(&["mute", "pause_media", "do_nothing", "duck"]),
        "What other audio does while you dictate",
    ),
    key(
        "recording_duck_volume",
        UNIT,
        "Fraction of original output volume while lowering audio, from 0 to 1",
    ),
    key(
        "pause_browser_media",
        Kind::Bool,
        "Labs: also pause a playing browser tab while dictating (macOS, with Pause media)",
    ),
    key(
        "double_tap_lock",
        Kind::Bool,
        "Double-tap the dictation shortcut to keep recording hands-free",
    ),
    key(
        "double_tap_only",
        Kind::Bool,
        "Only a double tap starts dictation (needs double_tap_lock and a key chord)",
    ),
    key(
        "shortcut_mode",
        Kind::Choice(&["hold", "toggle"]),
        "Hold the shortcut while speaking, or press once to start and again to finish",
    ),
    key(
        "dictation_hotkey",
        Kind::Shortcut(HotkeySlot::Dictation),
        "The dictation shortcut",
    ),
    optional(
        "paste_last_hotkey",
        Kind::Shortcut(HotkeySlot::PasteLast),
        "The paste-last-dictation shortcut; none turns it off",
    ),
    key(
        "cancel_hotkey",
        Kind::Shortcut(HotkeySlot::Cancel),
        "Toggle mode's cancel shortcut, Escape by default: discards the recording, \
         nothing pasted or saved. Hex takes the key only while a toggled recording runs, \
         and in every trigger mode with labs.cancel_any_mode on",
    ),
    optional(
        "raw_dictation_hotkey",
        Kind::Shortcut(HotkeySlot::RawDictation),
        "Dictate without processing: dictates and pastes the words as heard, skipping \
         the Output steps; none (the default) turns it off",
    ),
    optional(
        "second_dictation_hotkey",
        Kind::Shortcut(HotkeySlot::SecondDictation),
        "Labs: another shortcut that dictates like dictation_hotkey, such as a key on an \
         external keyboard (with labs.second_dictation_shortcut; Linux and Windows need a key); \
         none (the default) turns it off",
    ),
    optional(
        "model_switch_hotkey",
        Kind::Shortcut(HotkeySlot::ModelSwitch),
        "Labs: the shortcut that swaps dictation to the other speech model and language, \
         and back (with labs.model_switch_shortcut and model_switch_other); none (the \
         default) turns it off",
    ),
    optional(
        "model_switch_other",
        Kind::Json,
        "Labs: the model and language the model switch shortcut swaps to, as \
         {\"model\": ..., \"language\": ...}; none (the default) has no other model",
    ),
    key(
        "extra_dictation_hotkeys",
        Kind::Json,
        "Labs: up to four more dictation shortcuts as a JSON array of \
         {\"binding\": ..., \"mode\": ...} rows, each with its own activation mode \
         (macOS, with labs.more_dictation_shortcuts); an empty array (the default) has none",
    ),
    optional(
        "typed_text_hotkey",
        Kind::Shortcut(HotkeySlot::TypedText),
        "Labs: the shortcut that runs the focused app's Output steps on the text already \
         typed in the focused field and replaces it (Linux, with labs.typed_text); none \
         (the default) turns it off",
    ),
    optional(
        "translate_hotkey",
        Kind::Shortcut(HotkeySlot::Translate),
        "Labs: hold to speak and translate into translate_target (macOS, with labs.translate); \
         none (the default) turns it off",
    ),
    key(
        "translate_target",
        Kind::Choice(crate::app_settings::TRANSLATE_TARGETS),
        "Labs: the language Translate writes and speaks in; ja by default",
    ),
    key(
        "translate_speak",
        Kind::Bool,
        "Labs: speak each finished translation aloud; on by default",
    ),
    optional(
        "terminal_paste_hotkey",
        Kind::Shortcut(HotkeySlot::TerminalPaste),
        "Labs: another shortcut that dictates like dictation_hotkey and always pastes with \
         Ctrl+Shift+V (Windows, Linux, with labs.terminal_paste_shortcut); none (the default) \
         turns it off",
    ),
    key(
        "show_dock_icon",
        Kind::Bool,
        "Keep Hex in the Dock when Settings is closed (macOS)",
    ),
    read_only(
        "transcription.model",
        Kind::Text,
        "The dictation model",
        MODEL_CHANGE,
    ),
    read_only(
        "transcription.language",
        Kind::Text,
        "The dictation language",
        MODEL_CHANGE,
    ),
    key(
        "chinese_script",
        Kind::Choice(&["simplified", "traditional_tw", "traditional_hk"]),
        "How Chinese dictation writes characters: simplified (the default), \
         traditional_tw (Taiwan), or traditional_hk (Hong Kong)",
    ),
    key(
        "cjk_spacing",
        Kind::Bool,
        "Put a space between Chinese characters and English words or numbers; on by default",
    ),
    key(
        "clean_up_what_i_say",
        Kind::Bool,
        "Clean up English dictations on this computer: removes ums, repeats, and spoken self-corrections and writes spoken numbers, emails, and links as text; on by default",
    ),
    key(
        "screen_vocabulary",
        Kind::Bool,
        "Use names and terms visible in the focused window as temporary vocabulary for each dictation; on by default (macOS)",
    ),
    key(
        "learn_from_corrections",
        Kind::Bool,
        "Add names corrected in text Hex just pasted to Vocabulary, watching only that field for up to 5 minutes; on by default, nothing leaves this Mac (macOS)",
    ),
    read_only(
        "transcription_recents",
        Kind::Json,
        "Recently used models, each with its language",
        "Hex records these as you switch models",
    ),
    key(
        "remote_transcription.backend",
        Kind::Choice(&["console", "custom", "opencode", "opencode_remote"]),
        "The remote speech backend: OpenCode Console (the default), Custom API, local OpenCode, or remote OpenCode (with labs.remote_dictation)",
    ),
    key(
        "remote_transcription.use_for.dictation",
        Kind::Bool,
        "Use the selected remote backend for dictation instead of local speech (with labs.remote_dictation); off by default",
    ),
    key(
        "remote_transcription.use_for.annotate",
        Kind::Bool,
        "Use the selected remote backend for Annotate screen captures (with labs.remote_dictation); off by default",
    ),
    key(
        "remote_transcription.console.provider_key",
        Kind::Text,
        "The Console provider key selected in the Remote dictation dialog (with labs.remote_dictation); empty means no model is selected",
    ),
    key(
        "remote_transcription.console.model_id",
        Kind::Text,
        "The Console model ID selected in the Remote dictation dialog (with labs.remote_dictation); empty means no model is selected",
    ),
    key(
        "remote_transcription.console.variant",
        Kind::Text,
        "The Console reasoning variant for that model (with labs.remote_dictation); empty means the model's default",
    ),
    key(
        "remote_transcription.console.api",
        Kind::Choice(&["chat", "transcription"]),
        "The Console API the selected model uses (with labs.remote_dictation): chat or transcription",
    ),
    key(
        "remote_transcription.custom.protocol",
        Kind::Choice(&[
            "openai-chat",
            "openai-responses",
            "google-gemini",
            "openai-transcriptions",
            "google-transcriptions",
            "deepgram",
            "elevenlabs",
            "assemblyai",
        ]),
        "The Custom API protocol used by remote dictation (with labs.remote_dictation)",
    ),
    key(
        "remote_transcription.custom.base_url",
        Kind::Text,
        "The Custom API base URL; empty uses the protocol's default endpoint",
    ),
    key(
        "remote_transcription.custom.provider_id",
        Kind::Text,
        "The models.dev provider ID for Custom API key lookup and presets; empty or custom uses the manual API key slot",
    ),
    key(
        "remote_transcription.custom.model_id",
        Kind::Text,
        "The Custom API model ID sent on the wire; empty means no model is selected",
    ),
    key(
        "remote_transcription.custom.image_input",
        Kind::Bool,
        "Whether the Custom API chat model accepts screenshots; on by default, ignored for transcription protocols",
    ),
    key(
        "remote_transcription.custom.variant",
        Kind::Text,
        "The Custom API reasoning variant for chat protocols; empty means the model's default",
    ),
    key(
        "remote_transcription.custom.extra_body",
        Kind::Text,
        "Optional JSON object merged into the Custom API request body (not accepted by Deepgram)",
    ),
    key(
        "remote_transcription.opencode.provider_key",
        Kind::Text,
        "The local OpenCode provider key selected in the Remote dictation dialog (with labs.remote_dictation); empty means no model is selected",
    ),
    key(
        "remote_transcription.opencode.model_id",
        Kind::Text,
        "The local OpenCode model ID selected in the Remote dictation dialog (with labs.remote_dictation); empty means no model is selected",
    ),
    key(
        "remote_transcription.opencode.variant",
        Kind::Text,
        "The local OpenCode reasoning variant for that model (with labs.remote_dictation); empty means the model's default",
    ),
    key(
        "remote_transcription.opencode.api",
        Kind::Choice(&["chat", "transcription"]),
        "The local OpenCode API the selected model uses (with labs.remote_dictation): chat or transcription",
    ),
    key(
        "remote_transcription.opencode_remote.base_url",
        Kind::Text,
        "The remote OpenCode server base URL (http:// or https://) used by remote dictation (with labs.remote_dictation); empty means no server is configured",
    ),
    key(
        "remote_transcription.opencode_remote.provider_key",
        Kind::Text,
        "The remote OpenCode provider key selected in the Remote dictation dialog (with labs.remote_dictation); empty means no model is selected",
    ),
    key(
        "remote_transcription.opencode_remote.model_id",
        Kind::Text,
        "The remote OpenCode model ID selected in the Remote dictation dialog (with labs.remote_dictation); empty means no model is selected",
    ),
    key(
        "remote_transcription.opencode_remote.variant",
        Kind::Text,
        "The remote OpenCode reasoning variant for that model (with labs.remote_dictation); empty means the model's default",
    ),
    key(
        "remote_transcription.opencode_remote.api",
        Kind::Choice(&["chat", "transcription"]),
        "The remote OpenCode API the selected model uses (with labs.remote_dictation): chat or transcription",
    ),
    key(
        "remote_transcription.include_screenshot",
        Kind::Bool,
        "Allow a screenshot in a remote transcription request (with labs.remote_dictation); off by default",
    ),
    key(
        "vocabulary_boost",
        Kind::Choice(&["off", "light", "normal", "strong"]),
        "How readily transcription swaps heard words for a vocabulary term",
    ),
    key(
        "dictation_processing.default_mode",
        Kind::Json,
        "The Global mode: replacements, transformations, and rewriting",
    ),
    key(
        "dictation_processing.modes",
        Kind::Json,
        "Modes for specific apps and websites, as a JSON array",
    ),
    key(
        "history_retention",
        Kind::Choice(&["off", "day", "week", "month", "forever"]),
        "How long dictation history is kept",
    ),
    key(
        "typing_wpm",
        Kind::Integer { min: 10, max: 200 },
        "Words a minute you type, which Dictation stats compares against your dictations to show the time saved; 40 by default",
    ),
    key(
        "labs.live_text",
        Kind::Bool,
        "Labs: provisional words beside the HUD while dictating",
    ),
    key(
        "labs.faster_live_text",
        Kind::Bool,
        "Labs: live words with a shorter lookahead, so they appear sooner at a little more GPU work",
    ),
    key(
        "labs.compositor_shortcuts",
        Kind::Bool,
        "Labs: on Wayland, shortcuts bind through the compositor's xx-hotkey-v1 protocol where it offers it (Hyprland 0.57 and newer), else the shortcuts portal (Linux)",
    ),
    key(
        "labs.live_typing",
        Kind::Bool,
        "Labs: provisional words in the focused text field as an underlined input-method preedit, and the final text typed there instead of pasted (Linux Wayland)",
    ),
    key(
        "labs.meeting_api_status",
        Kind::Bool,
        "Labs: apps using Hex's local API can read a recording meeting's microphone and system \
         levels (GET /meetings/active/levels) and the final transcript's progress in status",
    ),
    key(
        "labs.stop_any_call_recording",
        Kind::Bool,
        "Labs: an offered or by-hand call recording stops 30 s after its call app leaves the \
         microphone and goes quiet, without Stop when the call ends, which keeps governing \
         Always record; on macOS a calendar reminder's recording stops too; a recording \
         started by hand watches the one call app on the microphone when it starts",
    ),
    key(
        "labs.vocabulary_files",
        Kind::Bool,
        "Labs: import vocabulary terms from a CSV file in the Vocabulary sheet, and export the list as one",
    ),
    key(
        "labs.vocabulary_spellings",
        Kind::Bool,
        "Labs: models that take no vocabulary (Cohere Transcribe 2, GigaAM, SenseVoice, \
         Apple Speech) write each vocabulary term in place of its \
         \"misheard as\" spellings after a whole-clip run; off, they ignore the vocabulary",
    ),
    key(
        "labs.sound_alike_vocabulary",
        Kind::Bool,
        "Labs: after a whole-clip run, names and split compounds a transcript spelled another way \
         that sounds the same take their Vocabulary spelling",
    ),
    key(
        "labs.new_settings_window",
        Kind::Bool,
        "Labs: every settings view in flat groups, with General grouped by job, plainer names \
         and one-click controls",
    ),
    key(
        "labs.new_settings_window_icons",
        Kind::Choice(&["all", "limited", "none"]),
        "Labs: which rows lead with an icon in New settings window: all, limited (only General's \
         Transcription, App and Agents) or none",
    ),
    key(
        "labs.new_settings_window_agents_done",
        Kind::Bool,
        "Labs: New settings window's agent setup on General is finished, so its steps fold \
         away",
    ),
    key(
        "labs.only_my_languages",
        Kind::Bool,
        "Labs: with Language on Auto, a dictation is transcribed only in the languages \
         labs.auto_languages lists that the model knows",
    ),
    key(
        "labs.auto_languages",
        Kind::Json,
        "Labs: the languages Only my languages limits Auto to, as a JSON list or a comma list \
         of language codes (en,es); empty leaves Auto as it is",
    ),
    key(
        "labs.remote_dictation",
        Kind::Bool,
        "Labs: OpenCode Console, Custom API, local OpenCode, and Remote OpenCode as speech sources \
         for dictation and annotated screen recordings; adds the Remote dictation row in General",
    ),
    key(
        "labs.vocabulary_menu",
        Kind::Bool,
        "Labs: the menu bar's Vocabulary submenu lists the last five saved terms and offers \
         Add term… and Open vocabulary… (macOS)",
    ),
    key(
        "labs.cursor_context",
        Kind::Bool,
        "Labs: the mode's OpenCode rewrite reads the text around the cursor, so names and terms match where the result lands (macOS); password fields are never read",
    ),
    key(
        "labs.mouse_shortcuts",
        Kind::Bool,
        "Labs: record mouse buttons as shortcuts (macOS)",
    ),
    key(
        "labs.unload_idle",
        Kind::Bool,
        "Labs: unload the speech model when idle, freeing its memory",
    ),
    key(
        "labs.unload_idle_minutes",
        Kind::NumberChoice(&["1", "5", "15", "30", "60"]),
        "Minutes unused before Labs › Free memory when idle unloads the model",
    ),
    key(
        "labs.keep_microphone_open",
        Kind::Bool,
        "Labs: with Release microphone while idle on, keep the microphone open for a while after each dictation so the next one starts at once",
    ),
    key(
        "labs.keep_microphone_open_seconds",
        Kind::NumberChoice(&["30", "60", "180", "300", "1800"]),
        "Seconds the microphone stays open after a dictation with Labs › Keep mic open after dictating on: 30 s, 1, 3, 5, or 30 minutes",
    ),
    key(
        "labs.keep_bluetooth_mic_warm",
        Kind::Bool,
        "Labs: keep a Bluetooth headset's microphone open between dictations so recording starts right away without Bluetooth profile switching; headset audio quality stays active while open (macOS)",
    ),
    key(
        "labs.dictation_mic",
        Kind::Bool,
        "Labs: `hex dictation start|toggle --mic <name>` records that dictation from the microphone \
         named, without changing the saved microphone (macOS)",
    ),
    key(
        "labs.backup_microphone",
        Kind::Bool,
        "Labs: when the saved microphone opens but delivers only silence, that dictation records \
         from labs.backup_microphone_device; the next dictation checks the saved one again (macOS)",
    ),
    optional(
        "labs.backup_microphone_device",
        Kind::Text,
        "Labs: the backup microphone by name; system-default (or none) uses the system's default \
         input, as does a backup that isn't connected",
    ),
    key(
        "labs.airpods_direct_capture",
        Kind::Bool,
        "Labs: capture dictation audio directly from connected AirPods over Bluetooth L2CAP/DoAP without switching stereo A2DP playback into hands-free call audio (Linux)",
    ),
    key(
        "labs.airpods_stereo",
        Kind::Bool,
        "Labs: keep supported AirPods in 48 kHz stereo with faster microphone startup while Hex uses them to dictate, instead of switching to call-quality mono (macOS)",
    ),
    key(
        "labs.keep_on_clipboard",
        Kind::Bool,
        "Labs: leave the dictation on the clipboard after pasting instead of restoring what was there",
    ),
    key(
        "labs.paste_dictation_audio",
        Kind::Bool,
        "Labs: paste the dictation's audio alongside the words when dictating into the OpenCode desktop app, without saving anything to disk (macOS)",
    ),
    key(
        "labs.copy_only",
        Kind::Bool,
        "Labs: put the dictation on the clipboard instead of pasting it (macOS and Windows)",
    ),
    key(
        "labs.return_to_app",
        Kind::Bool,
        "Labs: switch back to the app a dictation started in before pasting (macOS)",
    ),
    key(
        "labs.horizon_typing",
        Kind::Bool,
        "Labs: type dictations into Omnissa Horizon one key at a time instead of pasting, for sessions that block the clipboard (macOS)",
    ),
    key(
        "labs.spoken_formatting",
        Kind::Bool,
        "Labs: turn spoken \"new line\", \"new paragraph\", and \"open/close quote\" into line breaks and quotation marks",
    ),
    key(
        "labs.spoken_symbols",
        Kind::Bool,
        "Labs: turn spoken \"comma\", \"colon\", \"hashtag\", \"underscore\", and similar words into symbols joined to their words",
    ),
    key(
        "labs.filler_words",
        Kind::Bool,
        "Labs: remove filler words such as um and uh from dictations, without an AI model",
    ),
    key(
        "labs.tech_words",
        Kind::Bool,
        "Labs: write common tech terms the standard way in English, French, and Italian \
         dictations (spoken \"a p i\" becomes API, \"github\" becomes GitHub), without an AI model",
    ),
    key(
        "labs.italian_cleanup",
        Kind::Bool,
        "Labs: remove hesitations such as ehm and mmm from Italian dictations and respell accent and \
         apostrophe slips such as perchè and pò, without an AI model",
    ),
    key(
        "labs.clean_up_with_apple_intelligence",
        Kind::Bool,
        "Labs: fix clearly misheard words and spoken self-corrections in each dictation, on this Mac with Apple Intelligence",
    ),
    key(
        "labs.neutral_voice",
        Kind::Bool,
        "Labs: rewrite dictations in chosen modes into plain, neutral wording on this Mac, so your writing style doesn't show (macOS)",
    ),
    key(
        "labs.prompt_rewrite",
        Kind::Bool,
        "Labs: turn dictations in chosen modes into a short prompt for coding agents on this Mac: the goal, then constraints, done when, and open questions (macOS)",
    ),
    key(
        "labs.skip_short_rewrites",
        Kind::Bool,
        "Labs: paste dictations shorter than a mode's word cutoff without the OpenCode rewrite; set the cutoff for each mode in Modes",
    ),
    key(
        "labs.keep_long_dictations",
        Kind::Bool,
        "Labs: paste the corrected transcript when the OpenCode rewrite drops most of a long dictation; modes with their own prompt are never checked",
    ),
    key(
        "labs.second_dictation_shortcut",
        Kind::Bool,
        "Labs: second_dictation_hotkey dictates like the dictation shortcut",
    ),
    key(
        "labs.model_switch_shortcut",
        Kind::Bool,
        "Labs: model_switch_hotkey swaps the dictation model with model_switch_other, and back",
    ),
    key(
        "labs.more_dictation_shortcuts",
        Kind::Bool,
        "Labs: up to four more dictation shortcuts, each with its own binding and activation \
         mode (extra_dictation_hotkeys, macOS)",
    ),
    key(
        "labs.shortcut_picks_mode",
        Kind::Bool,
        "Labs: each extra dictation shortcut dictates with the mode it names, instead of the \
         one matching the app in front (extra_dictation_hotkeys, macOS)",
    ),
    key(
        "labs.history_actions",
        Kind::Bool,
        "Labs: History's detail compares a dictation with its original transcript and copies a \
         mode's transformed version of it without changing the stored entry",
    ),
    key(
        "labs.terminal_paste_shortcut",
        Kind::Bool,
        "Labs: terminal_paste_hotkey dictates like the dictation shortcut and always pastes \
         with Ctrl+Shift+V (Windows, Linux)",
    ),
    key(
        "labs.opencode_in_wsl",
        Kind::Bool,
        "Labs: use an OpenCode service running in the default WSL distribution for Modes \
         rewriting and the Modes model picker; looking for it can start WSL (Windows)",
    ),
    key(
        "labs.smart_spacing",
        Kind::Bool,
        "Labs: add a space before a dictation pasted right after a word (macOS)",
    ),
    key(
        "labs.space_after_dictation",
        Kind::Bool,
        "Labs: add a space after each pasted dictation",
    ),
    key(
        "labs.picker_sort_filter",
        Kind::Bool,
        "Labs: sort the Local transcription picker by recommendation, size, or name, and show only models for the saved language",
    ),
    key(
        "labs.sided_modifier_chords",
        Kind::Bool,
        "Labs: the shortcut recorder keeps which side each modifier of a modifier-only chord is on, such as Right Command + Right Option (macOS)",
    ),
    key(
        "labs.tap_or_hold",
        Kind::Bool,
        "Labs: in Toggle mode, a press held past the hold threshold dictates until it lifts; a short tap still starts and stops (macOS)",
    ),
    key(
        "labs.toggle_stop_immediately",
        Kind::Bool,
        "Labs: in Toggle mode, the press that stops dictation keeps audio only up to that press, so text appears sooner but a press made too early can cut off the last word (macOS)",
    ),
    key(
        "labs.double_tap_modifiers",
        Kind::Bool,
        "Labs: Double-tap shortcut mode accepts a shortcut without a key, one or more \
         modifiers such as Option, Globe, or ⌃⌥ (macOS)",
    ),
    key(
        "labs.hold_through_keys",
        Kind::Bool,
        "Labs: a key or click joining a held shortcut with no key a second or more after it \
         went down reaches the app in front and leaves the dictation recording, which the \
         release still finishes (macOS and Windows)",
    ),
    key(
        "labs.modes_editor",
        Kind::Bool,
        "Labs: a Modes pane in the main sidebar edits each mode's apps and websites, \
         corrections, OpenCode rewrite (on or off, and its model), and transformations; \
         Output stays the read-only view",
    ),
    key(
        "labs.benchmark_details",
        Kind::Bool,
        "Labs: the Local transcription picker shows each model's raw error rate (WER or CER), benchmark, source, and conditions",
    ),
    key(
        "labs.speech_engine_device",
        Kind::Bool,
        "Labs: with transcription_device set to auto, General's Speech engine row shows whether the loaded speech model runs on the GPU or the CPU (Linux, Windows)",
    ),
    key(
        "labs.parakeet_ultra",
        Kind::Bool,
        "Labs: Parakeet Ultra, Moondream's post-trained Parakeet v3, in the Local transcription picker; stays on while it is the dictation model",
    ),
    key(
        "labs.standalone_special_keys",
        Kind::Bool,
        "Labs: shortcuts may use Menu, Pause, or Scroll Lock, alone or with modifiers (Linux); off puts such a shortcut back to its default",
    ),
    key(
        "labs.section_key_alone",
        Kind::Bool,
        "Labs: a shortcut may be the key left of 1 on ISO keyboards, § or a dead key such as ^, \
         with no modifier (Linux, macOS); off puts such a shortcut back to its default",
    ),
    key(
        "labs.microphone_key",
        Kind::Bool,
        "Labs: a shortcut may be the microphone (dictation) key in a laptop keyboard's top row \
         with no modifier (macOS); off puts such a shortcut back to its default",
    ),
    key(
        "labs.keep_recordings",
        Kind::Bool,
        "Labs: dictations saved to History keep their audio, so History can transcribe them again with another model; off stops saving, clearing History deletes it",
    ),
    optional(
        "labs.dictation_audio_max_count",
        Kind::Integer {
            min: 1,
            max: 10_000,
        },
        "Labs: while keep recordings is on, only the newest this many dictations keep their audio; older ones keep their text, and entries without audio take no slot. none (the default) keeps audio up to the recordings' size cap",
    ),
    key(
        "labs.copy_dictation_audio",
        Kind::Bool,
        "Labs: History entries with a kept recording offer Copy audio, and the menu bar or tray offers Copy last dictation audio; copies the kept WAV as a file and stores no audio itself, so it needs Labs: keep recordings",
    ),
    key(
        "labs.history_stats",
        Kind::Bool,
        "Labs: a summary of retained dictations at the top of History, with a year-long heatmap and all-time totals from a daily rollup in usage.json (counts only, no text or app names) kept beyond History's retention. While off, the rollup is never written or read; hex history stats prints it too",
    ),
    key(
        "labs.history_stats_strip",
        Kind::Bool,
        "Labs: History draws the Dictation stats dialog's six headline numbers as one compact strip above its list; it needs Labs: history stats and changes nothing else, and off History is exactly as before",
    ),
    key(
        "labs.recent_dictations",
        Kind::Bool,
        "Labs: a Copy Recent Dictation submenu in the menu bar that copies one of the last five dictations (macOS)",
    ),
    key(
        "labs.hide_menu_bar_icon",
        Kind::Bool,
        "Labs: hide Hex's menu bar icon while nothing records; shortcuts keep working, and opening Hex again from Finder or Spotlight shows Settings (macOS)",
    ),
    key(
        "labs.start_in_menu_bar",
        Kind::Bool,
        "Labs: Hex starts with its window closed and opens it only from the menu bar icon, even          with the Dock icon shown (macOS)",
    ),
    key(
        "labs.caps_lock_dictation",
        Kind::Bool,
        "Labs: a Caps Lock press starts and stops dictation hands-free, and its light shows when Hex records and transcribes; Caps Lock stays off so typing is unchanged (macOS)",
    ),
    key(
        "labs.middle_mouse_dictation",
        Kind::Bool,
        "Labs: holding the middle mouse button for half a second starts a hands-free dictation and the next long press finishes it; clicks still reach the app, and Escape cancels a hands-free dictation and stays out of the app (macOS)",
    ),
    key(
        "labs.cancel_any_mode",
        Kind::Bool,
        "Labs: the cancel shortcut (cancel_hotkey) discards a recording in every trigger mode, including a held Hold capture and a double-tap lock, not only in Toggle",
    ),
    key(
        "labs.caps_lock_light",
        Kind::Choice(&["steady", "slow_blink"]),
        "Labs: whether the Caps Lock light stays solid or blinks slowly while recording (macOS)",
    ),
    key(
        "labs.appearance",
        Kind::Bool,
        "Labs: force the main window to light or dark instead of following the system appearance",
    ),
    key(
        "labs.appearance_theme",
        Kind::Choice(&["system", "light", "dark"]),
        "Labs: the appearance the main window uses while Labs › Appearance is on",
    ),
    key(
        "labs.notch_indicator",
        Kind::Bool,
        "Labs: on a screen with a notch, the recording indicator grows out of the notch at either visible position; Hidden still hides it, and flat screens keep the Top or Bottom setting (macOS)",
    ),
    key(
        "labs.hud_height",
        Kind::Bool,
        "Labs: with the HUD position Bottom, the plate sits labs.hud_bottom_gap points above the Dock or the screen's bottom edge, clamped so it stays under the menu bar or notch (macOS)",
    ),
    key(
        "labs.hud_bottom_gap",
        Kind::Integer {
            min: 0,
            max: crate::app_settings::HUD_BOTTOM_GAP_MAX as u64,
        },
        "Points the dictation HUD sits above the Dock or the screen's bottom edge at the Bottom position while Labs: HUD height is on; 24 by default, and 0 to 400 (macOS)",
    ),
    key(
        "labs.indicator_follows_mouse",
        Kind::Bool,
        "Labs: while a dictation records and processes, the recording indicator sits just below the mouse pointer, or above it near the screen's bottom, and stays inside the screen; Hidden still hides it, and turning it off restores the Top or Bottom position (macOS)",
    ),
    key(
        "labs.liquid_glass_hud",
        Kind::Bool,
        "Labs: give the dictation HUD and Hex's other floating panels one smoked Liquid Glass shell with a hairline edge, show the HUD at once when recording starts, and add a hover control that locks a held dictation hands-free and submits it once locked; processing stays stock (macOS)",
    ),
    key(
        "labs.classic_indicator",
        Kind::Bool,
        "Labs: draw the dictation indicator as Hex's classic slim red recording bar, morphing into a small blue or violet orb while transcribing and processing; off, Dot scope draws as usual",
    ),
    key(
        "labs.rise_and_fall_sounds",
        Kind::Bool,
        "Labs: list Rise and fall in Sounds and play it when chosen (a rising start and a lower, falling stop); off, a saved rise_and_fall plays classic",
    ),
    key(
        "labs.skip_pauses",
        Kind::Bool,
        "Labs: a dictation transcribed as a whole clip hears only the start and end of each long pause, so slow computers paste sooner (Linux and Windows)",
    ),
    key(
        "labs.voice_isolation",
        Kind::Bool,
        "Labs: dictation's microphone opens through Apple's voice processing, so Control Center's Mic Mode can offer Voice Isolation and background noise is reduced; meetings, captures, and the level meter stay on normal capture (macOS)",
    ),
    key(
        "labs.annotate_replay",
        Kind::Bool,
        "Labs: keep a rolling 15-second screen buffer so hex capture replay or capture.replay_hotkey saves what just happened; macOS shows the screen-recording dot the whole time it's on (macOS 27+)",
    ),
    key(
        "labs.copy_capture_zip",
        Kind::Bool,
        "Labs: a finished Annotate capture copies to the clipboard as one light zip file you can attach anywhere, without its video and audio (macOS, Linux, Windows)",
    ),
    key(
        "labs.annotate_agent_tools",
        Kind::Bool,
        "Labs: hex annotate inspect, zoom, frames, and skill read a capture bundle in the CLI process, for a coding agent (macOS, Linux, Windows)",
    ),
    key(
        "labs.annotate_agent_install",
        Kind::Bool,
        "Labs: Annotate gains an Agents section that writes the hex-annotate skill into Claude Code, Codex, OpenCode, or Pi, copies the npx skills add command, and on macOS links hex onto PATH without replacing another program's hex (macOS, Linux, Windows)",
    ),
    key(
        "labs.annotate_last_session",
        Kind::Bool,
        "Labs: a capture's suggestions lead with the session the last capture of the same site, terminal folder or app was sent to by hand in the past day; a suggestion only, never sent on its own, and saved rules still decide first (macOS, Linux, Windows)",
    ),
    key(
        "labs.annotate_repeat_send",
        Kind::Bool,
        "Labs: a capture made within five minutes of sending one of the same site, terminal folder or app to a session by hand is sent to that session after the Undo countdown, and each send keeps the run going; Undo ends the run, and saved rules still decide first (macOS, Linux, Windows)",
    ),
    key(
        "labs.annotate_arrow_suggestions",
        Kind::Bool,
        "Labs: a finished capture with sessions to offer opens its top five, most likely first; Up and Down move the highlight, Return sends to it (Shift-Return also saves a rule), and Escape or a click away folds the list and gives the keys back to the app in front (macOS)",
    ),
    key(
        "labs.recording_shift_ink",
        Kind::Bool,
        "Labs: holding Shift alone during a screen recording draws short-lived ink as the pointer moves over the recorded area, without clicking; the ink ends when Shift is released, and off, Shift ink needs a click and drag (macOS)",
    ),
    key(
        "labs.remember_redaction",
        Kind::Bool,
        "Labs: with labs.capture on, Redact in the screenshot editor starts with the style and strength last chosen there (screenshots.redaction_style and screenshots.redaction_strength); off, it starts at black for every screenshot (macOS)",
    ),
    key(
        "labs.step_markers",
        Kind::Bool,
        "Labs: with Capture on, the screenshot editor gains a Step marker tool that places the next number in a filled circle on each click; markers move, take the color and size controls, start from a number you set, and renumber when one is deleted (macOS)",
    ),
    key(
        "labs.copy_qr_codes",
        Kind::Bool,
        "Labs: with Capture on, Copy text copies what the QR codes in its selection contain, one per line, instead of the text; with no QR code it copies the text as before, and links are never opened (macOS)",
    ),
    key(
        "labs.annotate_shortcut_pastes",
        Kind::Bool,
        "Labs: pressing the Annotate shortcut while a finished capture's capsule shows Paste, with no list open, pastes it into the app in front as clicking Paste does; the next press records, and a capsule with a suggestion still opens the search (macOS and Windows)",
    ),
    key(
        "labs.gnome_clipboard_restore",
        Kind::Bool,
        "Labs: on Wayland desktops without data-control, such as GNOME, a paste restores the previous clipboard through XWayland while it is already running (Linux)",
    ),
    key(
        "labs.typed_text",
        Kind::Bool,
        "Labs: Output shows a Typed text section whose shortcut runs the focused app's Output steps on the text already typed in the focused field and replaces it (Linux)",
    ),
    key(
        "labs.gnome_meeting_capsules",
        Kind::Bool,
        "Labs: on Wayland desktops without layer-shell, such as GNOME, the meeting capsules float over the call through XWayland while it is already running (Linux)",
    ),
    key(
        "labs.gnome_annotate",
        Kind::Bool,
        "Labs: on Wayland desktops without layer-shell, such as GNOME, Annotate's capsule and ink float over the screen through XWayland while it is already running; Esc can't stop drawing there, so use the capsule's pen button or let go of a held Annotate key (Linux)",
    ),
    key(
        "labs.annotate_pointer_screen",
        Kind::Bool,
        "Labs: on Wayland, a screen capture records the monitor under the pointer, and each monitor keeps its own screen-cast choice (Linux)",
    ),
    key(
        "labs.capture",
        Kind::Bool,
        "Labs: turn on Capture (screenshots, text copy, and screen recording on macOS; screen recording on Windows and Linux), off by default",
    ),
    key(
        "labs.meeting_exclude_dictation",
        Kind::Bool,
        "Labs: while a meeting records, Hex's microphone goes silent in the recording while you dictate and comes back when the dictation ends; a microphone muted by hand stays muted, and the call's own audio keeps recording (macOS and Windows)",
    ),
    key(
        "labs.meeting_microphone_mute",
        Kind::Bool,
        "Labs: while a meeting records, Mute microphone leaves Hex's microphone out of the recording and Unmute microphone puts it back; the call's own audio keeps recording and transcribing (macOS)",
    ),
    key(
        "labs.meeting_pause",
        Kind::Bool,
        "Labs: while a meeting records, Pause in the recording capsule leaves both the microphone and the call's audio out of the recording until Resume, and the recording carries on as the same meeting (macOS)",
    ),
    key(
        "labs.meeting_radar",
        Kind::Bool,
        "Labs: mute call playback to your ears while Hex keeps recording and transcribing, and alert on watched names or topics in remote speech (macOS, developer builds)",
    ),
    key(
        "labs.meeting_radar_terms",
        Kind::Json,
        "Labs: watched names or topics for Meeting radar, as a JSON list of strings or comma-separated text (macOS, developer builds)",
    ),
    key(
        "labs.meet_app_speaker_names",
        Kind::Bool,
        "Labs: with meetings.speaker_names on, while a meeting records a call in the installed Google Meet app, Hex reads who the app's window shows speaking, through UI Automation, and names remote speakers in the transcript; browser tabs are never read (Windows)",
    ),
    key(
        "labs.hide_meeting_menu_bar_timer",
        Kind::Bool,
        "Labs: while a meeting records, hide the elapsed-time timer beside Hex's icon in the menu bar; the recording icon and the timer inside the menu stay (macOS)",
    ),
    key(
        "labs.output_fixes",
        Kind::Bool,
        "Labs: Output's Try card offers Vocabulary and Fix this, which copies an agent prompt naming the wrong result",
    ),
    key(
        "labs.model_in_place",
        Kind::Bool,
        "Labs: the speech model picker's Use model file where it is… adds a GGUF file without copying it, so several accounts can share one file",
    ),
    key(
        "labs.k_quant_models",
        Kind::Bool,
        "Labs: add your own speech model files that use Q6_K, Q5_K, or Q4_K weights (macOS); they are smaller than Q8_0 but Hex hasn't verified them",
    ),
    key(
        "labs.picker_downloaded",
        Kind::Bool,
        "Labs: the speech model picker's All speech models view offers Only downloaded models, with the space they take",
    ),
    key(
        "labs.windows_proxy_sign_in",
        Kind::Bool,
        "Labs: when a proxy asks for a sign-in (Negotiate or NTLM), Hex signs in to it with your Windows account, so model downloads get through; only the proxy sees the sign-in (Windows)",
    ),
    key(
        "labs.yolo_mode",
        Kind::Bool,
        "Labs: press Return after pasting a shortcut dictation, so the message sends itself",
    ),
    key(
        "labs.yolo_mode_apps",
        Kind::Json,
        "Labs: the apps YOLO mode presses Return in, as a JSON list of \
         application names as Modes match them; an empty list means every app",
    ),
    key(
        "labs.drop_transcribe",
        Kind::Bool,
        "Labs: a WAV, MP3, AAC, M4A, MP4, MOV, AIFF, CAF, FLAC, OGG, Opus, WebM, or MKV file \
         dropped on the Hex window is transcribed with the selected dictation model and saved \
         as a text file next to it",
    ),
    key(
        "labs.keep_cancelled_words",
        Kind::Bool,
        "Labs: a cancelled dictation keeps what was said in History, labeled Cancelled, instead of \
         discarding it (macOS)",
    ),
    key(
        "labs.api_processing",
        Kind::Bool,
        "Labs: apps using Hex's local API can ask for transcripts with Global mode's corrections, \
         rewrite, and transformations applied (process=global)",
    ),
    key(
        "labs.api_timestamps",
        Kind::Bool,
        "Labs: apps using Hex's local API can ask for each segment's or word's start and end times \
         in a transcript, as the speech model heard them (timestamps=segment|word)",
    ),
    key(
        "labs.speakers_only",
        Kind::Bool,
        "Labs: While dictating applies only while the default output is speakers; headphones are \
         left alone, and outputs Hex can't classify count as speakers",
    ),
    key(
        "labs.calendar_menu",
        Kind::Bool,
        "Labs: the menu bar lists the next calendar meetings, each a local start and end time and \
         title; choosing one that has a call link opens it, and that click doesn't start a \
         recording (macOS, with Meetings on and a calendar connected)",
    ),
    key(
        "labs.hide_unanswered_invites",
        Kind::Bool,
        "Labs: calendar invitations you haven't accepted, declined, or marked maybe stay out of \
         upcoming meetings, reminders, and call matching (macOS, with Meetings on and a calendar \
         connected)",
    ),
    key(
        "labs.meet_calendar_account",
        Kind::Bool,
        "Labs: Google Meet calls joined from a reminder or the menu bar open in the Google \
         account of the event's calendar, when the account names an address; otherwise the link \
         opens unchanged (macOS, with Meetings on and a calendar connected)",
    ),
    key(
        "labs.pause_menu",
        Kind::Bool,
        "Labs: the menu bar offers Pause Hex, which makes every capture shortcut inert until \
         Resume; a restart starts unpaused (macOS)",
    ),
    key(
        "labs.dictation_menu",
        Kind::Bool,
        "Labs: the menu bar offers Start Dictation, or Stop Dictation while one records, which \
         does what the dictation shortcut and `hex dictation toggle` do (macOS)",
    ),
    key(
        "labs.voice_remote",
        Kind::Bool,
        "Labs: short standalone spoken commands scroll and switch OpenCode sessions silently \
         with a brief HUD echo instead of pasting (macOS, developer builds)",
    ),
    key(
        "labs.voice_prompt",
        Kind::Bool,
        "Labs: a spoken phrase inside a dictation hands the mode's OpenCode model a one-off \
         instruction for that dictation",
    ),
    key(
        "labs.voice_prompt_phrase",
        Kind::Text,
        "Labs: the words that start a voice prompt, at least two words and six letters; \
         \"rewrite this\" by default",
    ),
    key(
        "labs.stop_phrase",
        Kind::Bool,
        "Labs: a spoken phrase at the end of a hands-free dictation finishes it, as if the \
         shortcut were pressed again",
    ),
    key(
        "labs.stop_phrase_text",
        Kind::Text,
        "Labs: the phrase that finishes a hands-free dictation, at least two words and six \
         letters; \"stop dictation\" by default",
    ),
    key(
        "labs.signature",
        Kind::Bool,
        "Labs: every normal dictation is signed with labs.signature_text at the end, before it is \
         pasted, kept in History, and remembered for Paste Last",
    ),
    key(
        "labs.signature_text",
        Kind::Text,
        "Labs: the line added to each normal dictation, one line of at most 200 characters; \
         \"Sent from Hex\" by default, and empty adds nothing",
    ),
    key(
        "labs.signature_same_line",
        Kind::Bool,
        "Labs: the signature ends the dictation's line (\"see you soon x\") instead of taking a \
         line of its own",
    ),
    key(
        "labs.clipboard_phrase",
        Kind::Bool,
        "Labs: labs.clipboard_phrase_text spoken in a normal dictation becomes the clipboard's \
         text in double quotes, before it is pasted, kept in History, and remembered for Paste \
         Last",
    ),
    key(
        "labs.clipboard_phrase_text",
        Kind::Text,
        "Labs: the words replaced with the clipboard, at least two words and six letters; \
         \"my clipboard\" by default",
    ),
    key(
        "labs.dictation_style",
        Kind::Bool,
        "Labs: every normal dictation is written as Polished, Casual, Notes, or Verbatim \
         (labs.dictation_style_choice), like the iPhone app, without an AI model",
    ),
    key(
        "labs.dictation_style_choice",
        Kind::Choice(&["polished", "casual", "notes", "verbatim"]),
        "Labs: the style every normal dictation is written as while Labs › Dictation style \
         is on; polished by default",
    ),
    key(
        "labs.meeting_audio_source",
        Kind::Bool,
        "Labs: a meeting's computer audio records one app or one output device instead of every output",
    ),
    key(
        "labs.meeting_audio_source_choice",
        Kind::Json,
        "Labs: which source labs.meeting_audio_source records, as \"all\", {\"app\":{id,name}}, or {\"output\":{id,name}}; all by default",
    ),
    key(
        "labs.meeting_shortcut",
        Kind::Bool,
        "Labs: meetings.hotkey starts a meeting recording when idle and stops the active one when recording",
    ),
    key(
        "labs.meeting_import_cli",
        Kind::Bool,
        "Labs: hex meetings import <file> hands an audio file to the running Hex, which transcribes, summarizes, and exports it as a meeting as Meetings › Import audio… does (macOS)",
    ),
    key(
        "labs.meeting_retranscribe",
        Kind::Bool,
        "Labs: a finished meeting's saved audio can be transcribed again in another language, keeping the old transcript to restore (hex meetings retranscribe)",
    ),
    key(
        "labs.meeting_lifecycle_events",
        Kind::Bool,
        "Labs: hex status and /control also name a transcribing meeting's id, and GET /meetings/events?events=lifecycle also streams meeting.starting, started, stopping, transcribing, discarded, and failed (ids only)",
    ),
    key(
        "labs.meeting_tags",
        Kind::Bool,
        "Labs: add and remove your own tags on finished meetings, filter the Recordings list by tag, and write tags to the exported Markdown's YAML frontmatter",
    ),
    key(
        "labs.speaker_diarization",
        Kind::Bool,
        "Labs: tell remote speakers apart by voice in any meeting or imported recording as Speaker 1, Speaker 2, and so on, using ephemeral in-memory voice embeddings that never touch disk",
    ),
    key(
        "labs.speaker_voice_names",
        Kind::Bool,
        "Labs: with Speaker names and Speaker diarization on, still cluster voices after the call app named someone, and give a voice's unnamed lines the name its call-app-named lines consistently carry; other voices stay Speaker 1, Speaker 2 (macOS and Windows, in-memory per meeting)",
    ),
    key(
        "labs.translate",
        Kind::Bool,
        "Labs: hold translate_hotkey to speak and translate into translate_target, then show and speak the result (macOS 26+)",
    ),
    key(
        "labs.local_ocr",
        Kind::Bool,
        "Labs: read text from the focused window screenshot locally and add it as dictation context",
    ),
    key(
        "labs.keyboard_shortcuts",
        Kind::Bool,
        "Labs: a read-only Shortcuts pane lists every available keyboard shortcut in one place (dev builds)",
    ),
    key(
        "labs.refined_navigation",
        Kind::Bool,
        "Labs: refined navigation and view switching (dev builds)",
    ),
    key(
        "meetings.enabled",
        Kind::Bool,
        "Meetings: call detection, recording, and transcripts",
    ),
    optional(
        "meetings.hotkey",
        Kind::Shortcut(HotkeySlot::Meeting),
        "Labs: shortcut to start or stop recording a meeting (with meetings.enabled and labs.meeting_shortcut); none (the default) leaves it unbound",
    ),
    optional(
        "meetings.output_folder",
        Kind::Path,
        "Folder for meeting Markdown; none uses ~/Documents/Hex Meetings",
    ),
    key(
        "meetings.summaries",
        SUMMARIES,
        "Who titles and summarizes meetings: off, mac (Apple Intelligence, nothing leaves this Mac), or opencode (sends the transcript to the OpenCode model)",
    ),
    optional(
        "meetings.opencode_model",
        Kind::Text,
        "The OpenCode provider/model meeting notes use when meetings.summaries is opencode; none uses OpenCode's default model",
    ),
    key(
        "meetings.show_recording_indicator",
        Kind::Bool,
        "Show the floating recording indicator during meetings",
    ),
    key(
        "meetings.recording_indicator_corner",
        Kind::Choice(&["top_right", "top_left", "bottom_right", "bottom_left"]),
        "Screen corner of the meeting recording indicator",
    ),
    optional(
        "meetings.recording_indicator_display",
        Kind::Text,
        "The display the meeting recording indicator rests on, named the way the OS names it; none is the primary display",
    ),
    optional(
        "meetings.retention",
        Kind::Choice(&["day", "week", "month", "forever"]),
        "How long finished meetings are kept before they move to the Trash; none keeps new meetings 7 days and older ones until you choose",
    ),
    optional(
        "meetings.audio_retention",
        Kind::Choice(&["day", "week", "month", "forever"]),
        "How long finished meetings keep their audio while their transcripts, notes, summary, and Markdown stay; none follows meetings.retention",
    ),
    key(
        "meetings.speaker_names",
        Kind::Bool,
        "Name remote speakers in meeting transcripts from Slack huddles, using ephemeral in-memory voiceprints that never touch disk; on by default (macOS and Windows)",
    ),
    key(
        "meetings.live_chapters",
        Kind::Bool,
        "Split a meeting's text into chapters while it records; on by default",
    ),
    key(
        "meetings.stop_when_call_ends",
        Kind::Bool,
        "A meeting recording Hex started on its own stops 30 s after its call app leaves the microphone and goes quiet, unless you keep recording",
    ),
    key(
        "meetings.export.descriptive_filenames",
        Kind::Bool,
        "An exported meeting's Markdown follows its title once notes or a rename provide one, keeping the date and time",
    ),
    key(
        "meetings.export.notes_file",
        Kind::Bool,
        "A meeting's notes are written to their own file beside the transcript, sharing its name and linking back to it",
    ),
    key(
        "meetings.providers",
        Kind::Json,
        "Per-app call choices, as a JSON array of {key, label, policy: ask|always_record|never_offer} (Ask each time, Always record, Don't offer)",
    ),
    key(
        "meetings.default_policy",
        Kind::Choice(&["ask", "always_record", "never_offer"]),
        "What to do when a call starts in a website or app with no entry in meetings.providers: ask (Ask each time), always_record (Always record), or never_offer (Don't offer)",
    ),
    read_only(
        "meetings.calendar.connected",
        Kind::Bool,
        "A calendar is connected for meeting reminders",
        "connect a calendar from Settings › Meetings, which asks macOS for access",
    ),
    key(
        "meetings.calendar.excluded_calendars",
        Kind::Json,
        "Calendars left out of reminders, as a JSON array of EventKit identifiers",
    ),
    key(
        "meetings.calendar.remind",
        Kind::Bool,
        "Remind before calendar meetings",
    ),
    key(
        "meetings.calendar.lead_minutes",
        Kind::NumberChoice(&["0", "1", "2", "5"]),
        "Minutes before a meeting its reminder shows",
    ),
    key(
        "experimental.hex_microphone",
        Kind::Bool,
        "Labs: the Voice Filter and its Hex Microphone virtual input",
    ),
    key(
        "experimental.hex_microphone_mode",
        Kind::Choice(&[
            "normal",
            "muffled",
            "quiet",
            "muted",
            "chipmunk",
            "robot",
            "walkie",
            "underwater",
            "far",
        ]),
        "What Hex Microphone does to your voice while you dictate",
    ),
    key(
        "experimental.hex_microphone_comfort_noise",
        Kind::Bool,
        "Hex Microphone fills silence with soft noise",
    ),
    key(
        "experimental.hex_microphone_strength",
        UNIT,
        "How strongly Hex Microphone applies its filter, from 0 to 1",
    ),
    key(
        "enable_on_launch",
        Kind::Bool,
        "Start listening when Hex opens (Windows and Linux)",
    ),
    key(
        "paste_with_shift",
        Kind::Bool,
        "Paste with Ctrl-Shift-V for terminals (Linux and Windows)",
    ),
    key(
        "gnome_keyboard_shortcuts",
        Kind::Bool,
        "Hex's own GNOME custom keyboard shortcuts, for GNOME without a shortcuts portal (Linux)",
    ),
    key(
        "share_dictation_shortcut",
        Kind::Bool,
        "Labs: let other apps see the dictation shortcut too (Windows)",
    ),
    optional(
        "ui_language",
        Kind::Choice(&[
            "en", "pl", "zh", "zh-Hant", "ja", "de", "es", "uk", "pt", "fr", "ru", "hu", "tr",
            "it", "nl",
        ]),
        "Interface language; none follows the system",
    ),
    key(
        "transcription_device",
        Kind::Choice(&["auto", "gpu", "cpu"]),
        "Where the speech model runs: auto (a GPU unless it failed before), gpu, or cpu (Linux and Windows)",
    ),
    key(
        "indicator_position",
        Kind::Choice(&["top", "bottom", "hidden"]),
        "Where the dictation HUD appears",
    ),
    optional(
        "updates.channel",
        Kind::Choice(&["stable", "dev"]),
        "Update channel; none follows the build (dev builds use dev, others stable)",
    ),
];

#[cfg(target_os = "macos")]
const SUMMARIES: Kind = Kind::Choice(&["off", "mac", "opencode"]);
#[cfg(not(target_os = "macos"))]
const SUMMARIES: Kind = Kind::Choice(&["off", "opencode"]);
