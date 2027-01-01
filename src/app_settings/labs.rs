//! The persisted `labs` switches (`crate::labs`).

use super::*;

/// How the Caps Lock light shows while a capture records (Labs › Caps Lock
/// dictation, macOS).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapsLockLight {
    /// On for the whole recording.
    #[default]
    Steady,
    /// On and off every 700 ms while recording, slower than the
    /// transcribing blink.
    SlowBlink,
}

impl CapsLockLight {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 2] = [Self::Steady, Self::SlowBlink];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Steady => "Steady",
            Self::SlowBlink => "Slow blink",
        }
    }
}

/// Which rows lead with an icon under Labs › New settings window.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsRowsIcons {
    /// Every row that has an icon shows it.
    All,
    /// Only General's groups of unlike rows (Transcription, App, Agents) keep
    /// theirs; the rest read by their heading.
    Limited,
    /// No row shows an icon.
    #[default]
    None,
}

impl SettingsRowsIcons {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 3] = [Self::All, Self::Limited, Self::None];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Limited => "Limited",
            Self::None => "None",
        }
    }
}

/// How a normal dictation's text is written (Labs › Dictation style): the
/// iPhone app's four styles. Every choice is punctuation and case rules
/// only, with no model.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationStyle {
    /// Full sentences: fillers trimmed, each sentence capitalized and
    /// ended, and informal English contractions written out.
    #[default]
    Polished,
    /// Texting: sentences may start lowercase, "I" is "i", an opening
    /// interjection loses its comma, and a short message its final period.
    Casual,
    /// Concise lines, with a list when several items are said.
    Notes,
    /// Exactly as the speech model wrote it.
    Verbatim,
}

impl DictationStyle {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 4] = [Self::Polished, Self::Casual, Self::Notes, Self::Verbatim];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Polished => "Polished",
            Self::Casual => "Casual",
            Self::Notes => "Notes",
            Self::Verbatim => "Verbatim",
        }
    }

    /// What the choice does, in one line under the label.
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Polished => "Full sentences, fillers trimmed",
            Self::Casual => "Texting: lowercase start, no final period",
            Self::Notes => "Short lines, a list for several items",
            Self::Verbatim => "Exact words from the model",
        }
    }
}

/// The main window's appearance: the OS's, or one forced on it (Labs ›
/// Appearance).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceTheme {
    /// Follow the OS.
    #[default]
    System,
    /// Always light, whatever the OS shows.
    Light,
    /// Always dark, whatever the OS shows.
    Dark,
}

impl AppearanceTheme {
    /// Every choice, in the order the window shows them.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// The English label the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light mode",
            Self::Dark => "Dark mode",
        }
    }
}

/// The `labs` switches (`crate::labs`), each off by default; older Labs features keep their own keys, and retired switches (`labs.enabled`, `labs.playground`, `labs.collapsible_meeting_sections`, `labs.meeting_platform_icons`, `labs.transcribe_files`, `labs.restore_shortcut_default`, `labs.yearly_stats`, `labs.dictate_while_annotating`, `labs.cleanup_tagger`, `labs.cleanup_tagger_v2`, `labs.screen_vocabulary`, `labs.learn_from_corrections`, `labs.live_chapters`, `labs.meeting_import`, `labs.transcript_edits`, `labs.meeting_speaker_names`, `labs.failure_notices`, `labs.confirm_long_cancels`, `labs.meeting_indicator_display`, `labs.calendar_bulk_select`, `labs.paste_last_picker`, `labs.screenshots` and `labs.screen_recording` (migrated once into `labs.capture`), `labs.screenshot_auto_close`, `labs.screenshot_copy_closes`, `labs.unified_capture`, and the earlier graduated meeting labs) are ignored.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct LabsSettings {
    /// Live text beside the HUD while dictating.
    pub live_text: bool,
    /// Live text with a shorter lookahead, so its words appear sooner at a
    /// little more GPU work (Parakeet buffered streaming).
    pub faster_live_text: bool,
    /// Provisional words in the focused text field as a Wayland input-method
    /// preedit, with the final text committed there (Linux Wayland).
    pub live_typing: bool,
    /// On Wayland, shortcuts bind through the compositor's `xx-hotkey-v1`
    /// protocol where it offers it, else the shortcuts portal (Linux; Labs ›
    /// Compositor shortcuts).
    pub compositor_shortcuts: bool,
    /// The mode's OpenCode rewrite reads the text around the cursor as
    /// context (macOS); password fields are never read.
    pub cursor_context: bool,
    /// Mouse buttons may be recorded as shortcuts (macOS, issue 209).
    pub mouse_shortcuts: bool,
    /// `cancel_hotkey` discards a recording in every trigger mode, not only
    /// in Toggle: a held Hold capture and a double-tap lock take it too
    /// (every OS; Labs › Cancel in any mode).
    pub cancel_any_mode: bool,
    /// The engine unloads the speech model after `unload_idle_minutes` (1, 5, 15 default, 30, 60) unused (issue 442).
    pub unload_idle: bool,
    pub unload_idle_minutes: u32,
    /// With Release microphone while idle on, the microphone stays open for
    /// `keep_microphone_open_seconds` after a capture, so the next one starts
    /// at once.
    pub keep_microphone_open: bool,
    /// One of [`KEEP_MICROPHONE_OPEN_SECONDS`]; another value loads the
    /// default.
    #[serde(deserialize_with = "deserialize_keep_microphone_open_seconds")]
    pub keep_microphone_open_seconds: u32,
    /// Keep a Bluetooth dictation microphone open between dictations on macOS
    /// instead of closing it on media playback or after the 20 s burst window;
    /// headset audio stays in call quality while the microphone is open.
    pub keep_bluetooth_mic_warm: bool,
    /// `hex dictation start|toggle --mic <name>` records that dictation from
    /// the microphone named, leaving the saved one as it is (macOS; Labs ›
    /// Pick the microphone from the CLI).
    pub dictation_mic: bool,
    /// When the saved microphone opens but delivers only silence, such as a
    /// wireless receiver whose transmitter is off, that dictation records
    /// from `backup_microphone_device` instead (macOS; Labs › Backup
    /// microphone).
    pub backup_microphone: bool,
    /// The backup by name, or System default while `None`. One that isn't
    /// connected falls back to System default.
    pub backup_microphone_device: Option<String>,
    /// Capture dictation audio directly from connected AirPods over Bluetooth
    /// L2CAP/DoAP on Linux, keeping stereo A2DP playback active without
    /// switching into hands-free call audio (Linux; Labs › AirPods direct
    /// microphone).
    pub airpods_direct_capture: bool,
    /// Keep supported AirPods in 48 kHz stereo with faster microphone startup
    /// while Hex uses them to dictate on macOS 26 or later, instead of
    /// switching to call-quality mono (Labs › Keep AirPods in stereo).
    pub airpods_stereo: bool,
    /// A pasted dictation stays on the clipboard, not the previous one (macOS and Windows, issue 200).
    pub keep_on_clipboard: bool,
    /// When dictating into the OpenCode desktop app, paste the dictation's
    /// audio alongside the words without saving anything to disk (macOS;
    /// Labs › Paste dictation audio).
    pub paste_dictation_audio: bool,
    /// A dictation is put on the clipboard and never pasted (macOS and Windows, issue 629).
    pub copy_only: bool,
    /// A dictation pastes into the app its capture started in, bringing it
    /// back to the front if another app came forward meanwhile (macOS).
    pub return_to_app: bool,
    /// Omnissa Horizon's client gets dictations typed one paced key at a
    /// time instead of pasted (macOS, issue 3601; Labs › Type into Omnissa
    /// Horizon).
    pub horizon_typing: bool,
    /// Spoken "new line", "new paragraph", and "open/close quote" become line breaks and quotes (issue 630).
    pub spoken_formatting: bool,
    /// Filler words such as "um" and "uh" are removed from dictations (issue 631).
    pub filler_words: bool,
    /// Spoken letters and common tech words take their standard spelling in
    /// English dictations ("a p i" -> "API", "github" -> "GitHub"; Labs ›
    /// Tech terms).
    pub tech_words: bool,
    /// Italian dictations lose hesitations such as "ehm" and get accent and
    /// apostrophe slips such as "perchè" respelled (Labs › Clean up Italian).
    pub italian_cleanup: bool,
    pub clean_up_with_apple_intelligence: bool,
    /// A dictation in a mode that opts in is rewritten into plain, neutral
    /// wording on this Mac instead of the OpenCode rewrite and the cleanup
    /// (macOS).
    pub neutral_voice: bool,
    /// A dictation in a mode that opts in is restructured into a short prompt
    /// for a coding agent on this Mac instead of the OpenCode rewrite and the
    /// cleanup (macOS).
    pub prompt_rewrite: bool,
    /// A dictation shorter than its mode's word cutoff pastes without the
    /// OpenCode rewrite (Labs › Paste short dictations fast).
    pub skip_short_rewrites: bool,
    /// A rewrite that lost most of a long dictation gives way to the
    /// corrected transcript (issue 5071).
    pub keep_long_dictations: bool,
    /// `second_dictation_hotkey` dictates like the dictation shortcut (issue 627).
    pub second_dictation_shortcut: bool,
    /// Up to four more dictation shortcuts, each with its own activation
    /// mode (`extra_dictation_hotkeys`, macOS).
    pub more_dictation_shortcuts: bool,
    /// Each extra dictation shortcut names the mode its dictations use, in
    /// place of the mode matching the app in front (`extra_dictation_hotkeys`,
    /// macOS).
    pub shortcut_picks_mode: bool,
    /// `terminal_paste_hotkey` dictates like the dictation shortcut and always pastes
    /// with Ctrl+Shift+V (Windows, Linux).
    pub terminal_paste_shortcut: bool,
    /// A paste gets a leading space when the character before the cursor wants one (macOS, issue 632).
    pub smart_spacing: bool,
    /// A pasted dictation ends with one space (issue 4930).
    pub space_after_dictation: bool,
    /// Spoken symbol words ("comma", "hashtag", "underscore") become characters joined to their words (issue 678).
    pub spoken_symbols: bool,
    /// The Local transcription picker offers a sort and a "Supports the saved language" toggle (issue 645).
    pub picker_sort_filter: bool,
    /// The recorder keeps each modifier's side in a modifier-only chord, such as Right ⌘ + Right ⌥ (macOS, issue 710).
    pub sided_modifier_chords: bool,
    /// In Toggle mode, a press held past the hold threshold dictates until it lifts (macOS, issue 711).
    pub tap_or_hold: bool,
    /// In Toggle mode, the press that stops a capture keeps audio only
    /// through itself instead of listening a little longer (macOS, issue 4023).
    pub toggle_stop_immediately: bool,
    /// Double-tap-only accepts a dictation shortcut without a key: one or
    /// more modifiers, such as Option, Globe, or ⌃⌥ (macOS).
    pub double_tap_modifiers: bool,
    /// The picker shows each model's raw error rate, benchmark, source, and conditions (issue 647).
    pub benchmark_details: bool,
    /// Parakeet Ultra joins the Local transcription picker (issue 648).
    pub parakeet_ultra: bool,
    /// Menu, Pause, and Scroll Lock may be shortcut keys (Linux, issue 767).
    pub standalone_special_keys: bool,
    pub history_stats: bool,
    /// History draws the Dictation stats dialog's headline numbers as one
    /// compact strip above its list; it needs `history_stats` too.
    pub history_stats_strip: bool,
    /// History's detail card compares a dictation's cleaned text with its
    /// original transcript, and copies a mode's transformed version of it
    /// without touching the stored entry (Labs › History actions).
    pub history_actions: bool,
    pub recent_dictations: bool,
    pub skip_pauses: bool,
    /// Output's Try card offers Vocabulary and Fix this beside its result (issue 989).
    pub output_fixes: bool,
    /// The picker's "Use model file where it is…" adds a GGUF file without copying it (issue 941).
    pub model_in_place: bool,
    /// An import may use Q6_K, Q5_K, or Q4_K weights, which Metal runs and
    /// Hex hasn't verified (macOS).
    pub k_quant_models: bool,
    /// The picker's All speech models view offers "Only downloaded models" (issue 1018).
    pub picker_downloaded: bool,
    /// A proxy that asks for a Windows sign-in (Negotiate or NTLM) gets the
    /// signed-in user's, so model downloads get through (Windows; Labs ›
    /// Sign in to proxies with Windows, issue 4131).
    pub windows_proxy_sign_in: bool,
    /// The ISO section key, left of 1, may be a shortcut on its own (Linux
    /// and macOS, issue 1050).
    pub section_key_alone: bool,
    /// The microphone (dictation) key in a laptop keyboard's top row may be
    /// a shortcut on its own (macOS, issue 181).
    pub microphone_key: bool,
    /// Dictations saved to History keep their audio, for Transcribe again (issue 1032).
    pub keep_recordings: bool,
    /// While Keep recordings is on, only the newest this many dictations
    /// keep their audio; older ones keep their text. `None` (the default)
    /// leaves only the recordings' byte cap (issue 4271).
    pub dictation_audio_max_count: Option<u32>,
    /// A kept recording may be copied from History and the menu bar or tray
    /// as a file on the clipboard; it stores no audio itself.
    pub copy_dictation_audio: bool,
    pub hide_menu_bar_icon: bool,
    /// A manual launch leaves the window closed even with the Dock icon
    /// shown; the menu bar icon opens it (Labs > Start in the menu bar).
    pub start_in_menu_bar: bool,
    /// A Caps Lock press starts and stops dictation, and its light follows
    /// Hex's recording and processing (macOS).
    pub caps_lock_dictation: bool,
    /// Whether that light stays solid or blinks slowly while recording
    /// (macOS).
    pub caps_lock_light: CapsLockLight,
    /// Holding the middle mouse button for half a second starts a hands-free
    /// dictation and the next long press finishes it; clicks still reach the
    /// app, and Escape cancels any hands-free dictation (macOS).
    pub middle_mouse_dictation: bool,
    /// The main window is forced light or dark instead of following the OS
    /// (Labs › Appearance).
    pub appearance: bool,
    /// Which appearance the window shows while `appearance` is on.
    pub appearance_theme: AppearanceTheme,
    /// A paste restores the clipboard through a running XWayland on Wayland desktops without data-control, such as GNOME (Linux, issue 1111).
    pub gnome_clipboard_restore: bool,
    /// A shortcut runs the focused app's Output steps on the text already
    /// typed there and replaces it (`typed_text_hotkey`, unbound by default).
    pub typed_text: bool,
    /// At either visible indicator position, the HUD grows out of the notch on a screen with one (macOS).
    pub notch_indicator: bool,
    /// With the HUD position Bottom, the plate sits `hud_bottom_gap` points
    /// above the Dock or the screen's bottom edge (macOS, Labs › HUD height).
    pub hud_height: bool,
    /// The gap in points above the Dock while `hud_height` is on; a saved
    /// value above [`HUD_BOTTOM_GAP_MAX`] is clamped at placement.
    pub hud_bottom_gap: u16,
    /// While a dictation records and processes, the HUD sits just below the
    /// pointer (above it near the screen's bottom), on the pointer's screen
    /// and inside its visible frame, instead of at the Top or Bottom position;
    /// Hidden still hides it (macOS, Labs › Indicator follows mouse).
    pub indicator_follows_mouse: bool,
    /// The dictation HUD draws a subtle smoked Liquid Glass capsule, wakes
    /// from the middle out as a dictation starts, and reveals a hover Lock
    /// button while holding to talk that becomes Submit once hands-free;
    /// processing stays stock (macOS, Labs › Liquid Glass HUD).
    pub liquid_glass_hud: bool,
    /// The dictation HUD draws Hex's classic slim red recording bar and
    /// processing orb instead of Dot scope (Labs › Classic indicator).
    pub classic_indicator: bool,
    /// General › Sounds lists Rise and fall, and a saved choice of it plays
    /// (Labs › Rise and fall sounds); off, it plays Classic keys.
    pub rise_and_fall_sounds: bool,
    /// Dictation's microphone opens through Apple's voice processing, so
    /// Control Center's Mic Mode can offer Voice Isolation (macOS, Labs ›
    /// Voice isolation).
    pub voice_isolation: bool,
    /// Short standalone spoken commands scroll and switch OpenCode sessions
    /// silently with a brief HUD echo instead of pasting (macOS developer
    /// builds, Labs › Voice remote).
    pub voice_remote: bool,
    /// The meeting capsules float on a running XWayland on Wayland desktops without layer-shell, such as GNOME (Linux, issue 1274).
    pub gnome_meeting_capsules: bool,
    /// Annotate's capsule and ink float on a running XWayland on Wayland desktops without layer-shell, such as GNOME (Linux).
    pub gnome_annotate: bool,
    /// On Wayland, a screen capture asks the desktop for the monitor under the
    /// pointer, and each monitor keeps its own ScreenCast choice (Linux).
    pub annotate_pointer_screen: bool,
    /// Turn on Capture: screenshots, OCR text copy, and screen recording with
    /// the unified capture bar and 30-second auto-close cards on macOS; screen
    /// recording on Windows and Linux (Labs › Capture, off by default).
    pub capture: bool,
    /// A written Annotate capture copies as one light zip file (macOS,
    /// Linux, and Windows).
    pub copy_capture_zip: bool,
    /// Meetings stops an offered or by-hand call recording (and a calendar
    /// reminder's on macOS) 30 s after its call app leaves the microphone, as
    /// Always record's Stop when the call ends does.
    pub stop_any_call_recording: bool,
    /// The local API reports a recording meeting's levels and its final
    /// transcript's progress (Labs › Meeting status in the API).
    pub meeting_api_status: bool,
    /// A meeting recording can leave the microphone out of its track while
    /// the call's own audio keeps recording and transcribing (macOS; Labs ›
    /// Mute the microphone while recording).
    pub meeting_microphone_mute: bool,
    /// A meeting recording can pause from its capsule: both tracks go silent
    /// in place until Resume, so the meeting keeps one transcript (macOS;
    /// Labs › Pause meeting recordings, issue 4161).
    pub meeting_pause: bool,
    /// `hex meetings import <file>` hands an audio file to the running Hex,
    /// which imports it as Meetings › Import audio… does (macOS; Labs ›
    /// Import audio from the command line, issue 4169).
    pub meeting_import_cli: bool,
    /// While a meeting records, a dictation's capture leaves the microphone
    /// out of the meeting's track; the call's audio keeps recording (macOS and
    /// Windows; Labs › Leave dictation out of meetings, issues 4036 and 4106).
    pub meeting_exclude_dictation: bool,
    /// Hide the elapsed-time timer beside Hex's icon in the menu bar while a
    /// meeting records; the recording icon and the timer inside the menu stay
    /// (macOS; Labs › Hide meeting timer in menu bar).
    pub hide_meeting_menu_bar_timer: bool,
    /// While a meeting records a call in the installed Google Meet app, Hex
    /// reads who the app's window shows speaking, as Speaker names does for
    /// Slack, and names remote speakers (Windows; Labs › Google Meet
    /// speaker names).
    pub meet_app_speaker_names: bool,
    /// The local API names the meeting being recorded in `hex status` and
    /// streams its start, stop, transcribing, discard, and failure on
    /// `GET /meetings/events?events=lifecycle` (every OS; Labs › Meeting
    /// events for other apps).
    pub meeting_lifecycle_events: bool,
    /// Tags on recordings: add or remove your own labels on any finished
    /// meeting, filter the Recordings list by one, and keep them in the
    /// exported Markdown's YAML frontmatter (every OS; Labs › Meeting tags).
    pub meeting_tags: bool,
    /// A finished meeting's saved audio can be transcribed again in another
    /// language, keeping the old transcript (every OS; Labs › Transcribe
    /// meetings again).
    pub meeting_retranscribe: bool,
    /// Cluster remote speakers by voice in meeting transcripts and imported
    /// audio as Speaker 1, Speaker 2, and so on, using ephemeral in-RAM
    /// embeddings that never touch disk (every OS; Labs › Speaker diarization).
    pub speaker_diarization: bool,
    /// With Speaker names and Speaker diarization on, voice clusters still
    /// run after the call app named someone, and a cluster whose clean named
    /// speech is consistently one person names that person's other lines
    /// (macOS and Windows; Labs › Name voices from call apps, issue 4473).
    pub speaker_voice_names: bool,
    /// A meeting's computer audio records one app or one output device
    /// instead of every output (every OS; Labs › Choose meeting audio).
    pub meeting_audio_source: bool,
    /// Which app or output that is while `meeting_audio_source` is on. A
    /// malformed saved value is dropped by the settings loader, so this
    /// reads as all computer audio.
    pub meeting_audio_source_choice: crate::meeting::audio_source::SourceChoice,
    /// Mute call playback to your ears while Hex keeps recording and
    /// transcribing, and alert on watched names or topics in remote speech
    /// (macOS developer builds; Labs › Meeting radar).
    pub meeting_radar: bool,
    /// Watched names or topics for Labs › Meeting radar.
    pub meeting_radar_terms: Vec<String>,
    /// `meetings.hotkey` starts a meeting recording when idle and stops the
    /// active one when recording (every OS; Labs › Meeting shortcut).
    pub meeting_shortcut: bool,
    /// With `labs.annotate_replay` on, keeps a rolling 15 s display buffer via `SCClipBufferingOutput` (macOS 27+).
    pub annotate_replay: bool,
    /// An OpenCode service running in the default WSL distribution is used
    /// for Modes rewriting and the Modes model picker ahead of a Windows one
    /// when it answers; Windows answers when WSL answers nothing (Windows).
    pub opencode_in_wsl: bool,
    /// Press Return after pasting a shortcut dictation.
    pub yolo_mode: bool,
    /// The apps Labs › YOLO mode sends in, by the names
    /// Modes match; empty means every app.
    pub yolo_mode_apps: Vec<String>,
    /// A WAV, MP3, AAC, M4A, MP4, MOV, AIFF, CAF, FLAC, OGG, Opus, WebM, or
    /// MKV file dropped on the window is transcribed and saved as a text file
    /// beside it.
    pub drop_transcribe: bool,
    /// A cancelled dictation keeps what was said in History, labeled
    /// Cancelled, instead of discarding it (macOS; Labs › Keep cancelled
    /// words).
    pub keep_cancelled_words: bool,
    /// The Vocabulary sheet imports terms from a CSV file and exports the
    /// list as one (Labs › Vocabulary files).
    pub vocabulary_files: bool,
    /// A shortcut dictation's local transcription hears with the focused
    /// app's mode's own vocabulary ahead of the shared list (Windows and
    /// Linux, issue 5127).
    pub mode_vocabulary: bool,
    /// The menu bar's Vocabulary submenu adds a term or opens the sheet, and
    /// lists the last five saved terms (macOS; Labs › Vocabulary menu).
    pub vocabulary_menu: bool,
    /// A model that takes no vocabulary (Cohere Transcribe 2, GigaAM,
    /// SenseVoice, Apple Speech, CTC heads) writes each vocabulary term in
    /// place of its listed "sounds like" spellings after a whole-clip run, as
    /// Whisper and Qwen3-ASR runs do (issue 3676; Labs › Misheard as for
    /// every model). Also read from the key this lab first shipped under.
    #[serde(alias = "cohere_spellings")]
    pub vocabulary_spellings: bool,
    /// After a whole-clip run, names and split compounds a transcript spelled
    /// another way take their Vocabulary spelling (Labs › Sound-alike
    /// vocabulary).
    pub sound_alike_vocabulary: bool,
    /// Auto picks only among `auto_languages` on a model that can be
    /// limited (Labs › Only my languages).
    pub only_my_languages: bool,
    /// Every settings view in flat groups, with General grouped by job, plainer
    /// names and one-click controls (Labs › New settings window).
    /// Also read from the key this lab first shipped under.
    #[serde(alias = "settings_rows")]
    pub new_settings_window: bool,
    /// Labs › New settings window: which rows lead with an icon.
    #[serde(alias = "settings_rows_icons")]
    pub new_settings_window_icons: SettingsRowsIcons,
    /// Labs › New settings window: the agent setup on General is finished
    /// (a prompt was copied), so its steps fold away.
    #[serde(alias = "settings_rows_agents_done")]
    pub new_settings_window_agents_done: bool,
    /// Labs › Translate: hold `translate_hotkey` to translate a dictation
    /// into `translate_target` (macOS, with Translate available).
    pub translate: bool,
    /// A dictation reads text from the focused window screenshot with local
    /// OCR and adds it as dictation context (every OS; Labs › Read text from screen).
    pub local_ocr: bool,
    /// A read-only Shortcuts pane lists every available keyboard shortcut in
    /// one place (every OS, dev builds; Labs › Keyboard shortcuts).
    pub keyboard_shortcuts: bool,
    /// The window uses the refined navigation layout: an underline rail in
    /// Labs, drill-in Settings, and anchored split dividers (every OS, dev
    /// builds; Labs › Refined navigation).
    pub refined_navigation: bool,
    /// The languages Labs › Only my languages limits Auto to, as language
    /// codes, for every model; each model reads the ones it supports, and
    /// none of them leaves Auto as it was.
    pub auto_languages: Vec<String>,
    /// General's speech model picker offers Remote Dictation sources
    /// (OpenCode Console, Custom API, local OpenCode), listener dictations
    /// may use the selected remote backend, and full Annotate screen captures
    /// may use it too (every OS; Labs › Remote dictation).
    pub remote_dictation: bool,
    /// `hex annotate inspect`, `zoom`, `frames`, and `skill` read a capture
    /// bundle for a coding agent (Labs › Agent tools for captures).
    pub annotate_agent_tools: bool,
    /// The Annotate pane's Agents section writes the hex-annotate skill into
    /// coding agents' own folders and, on macOS, links `hex` onto PATH
    /// (Labs › Install agent skill from Annotate).
    pub annotate_agent_install: bool,
    /// Pressing the Annotate shortcut while a finished capsule shows Paste,
    /// with no list open, pastes as clicking Paste does (macOS and Windows;
    /// Labs › Shortcut pastes a capture).
    pub annotate_shortcut_pastes: bool,
    /// A capture's suggestions lead with the session the last capture of the
    /// same site, terminal folder or app was sent to by hand (Labs › Suggest
    /// the last session).
    pub annotate_last_session: bool,
    /// A capture made within five minutes of a hand pick for the same site,
    /// terminal folder or app is sent to that session after the Undo
    /// countdown (Labs › Repeat the last send).
    pub annotate_repeat_send: bool,
    /// A finished capture opens its top five sessions, best first, and the
    /// arrow keys, Return and Escape work them (macOS; Labs › Arrow keys
    /// pick a session).
    pub annotate_arrow_suggestions: bool,
    /// Holding Shift alone while a screen recording runs draws short-lived
    /// ink as the pointer moves over the recorded area, without a click
    /// (macOS; Labs › Draw with Shift alone).
    pub recording_shift_ink: bool,
    /// Redact in the screenshot editor starts with the style and strength
    /// last chosen, kept in `screenshots.redaction_style` and
    /// `screenshots.redaction_strength` (macOS; Labs › Remember redaction
    /// style).
    pub remember_redaction: bool,
    /// The screenshot editor offers a tool that places numbered markers
    /// (macOS; Labs › Numbered step markers).
    pub step_markers: bool,
    /// Copy text copies what a QR code in the selection contains instead of
    /// the text around it (macOS; Labs › Copy QR codes).
    pub copy_qr_codes: bool,
    /// The local API's `process=global` returns transcripts after Global
    /// mode's output processing.
    pub api_processing: bool,
    /// The local API's `timestamps=segment|word` returns the speech model's
    /// own segment and word times.
    pub api_timestamps: bool,
    /// "While dictating" applies only while the default output is speakers;
    /// headphones are left alone.
    pub speakers_only: bool,
    /// A dictation mode's speech model and language follow the foreground
    /// application (macOS and Windows).
    pub app_model_switching: bool,
    /// `model_switch_hotkey` swaps the dictation selection with the saved
    /// other model and language, and back.
    pub model_switch_shortcut: bool,
    /// The menu bar lists the next calendar meetings, each a local start and
    /// end time and title; choosing one with a call link opens it (macOS,
    /// with Meetings on and a calendar connected).
    pub calendar_menu: bool,
    /// Calendar invitations the user hasn't answered stay out of upcoming
    /// meetings, reminders, and call matching (macOS, issue 4026).
    pub hide_unanswered_invites: bool,
    /// Google Meet calls joined from Hex open in the event calendar's
    /// Google account (`authuser`), when it names one (macOS, issue 4444).
    pub meet_calendar_account: bool,
    /// The menu bar offers Pause Hex, which makes every capture shortcut
    /// inert until Resume (macOS).
    pub pause_menu: bool,
    /// The menu bar offers Start Dictation (Stop Dictation while one
    /// records), as the shortcut would (macOS; Labs › Dictate from menu bar).
    pub dictation_menu: bool,
    /// A spoken trigger phrase inside a dictation hands the mode's OpenCode
    /// model a one-off instruction for that dictation.
    pub voice_prompt: bool,
    /// The words that start a voice prompt: at least two words and six
    /// letters, or the default. Another value fails to load, so the field
    /// returns to its default.
    #[serde(deserialize_with = "deserialize_phrase")]
    pub voice_prompt_phrase: String,
    /// Every normal dictation is written in `dictation_style_choice`'s
    /// style, after corrections and any rewrite and before transformations.
    pub dictation_style: bool,
    /// Which of the four styles it is written as while `dictation_style` is
    /// on.
    pub dictation_style_choice: DictationStyle,
    /// A spoken phrase at the end of a hands-free dictation finishes it as if
    /// the shortcut were pressed again, and never reaches the pasted text.
    pub stop_phrase: bool,
    /// The phrase that finishes a hands-free dictation: at least two words
    /// and six letters, or the default. Another value fails to load, so the
    /// field returns to its default.
    #[serde(deserialize_with = "deserialize_phrase")]
    pub stop_phrase_text: String,
    /// Every normal dictation is signed with `signature_text` on its own line
    /// at the end (every OS).
    pub signature: bool,
    /// The line appended while `signature` is on: one line of at most 200
    /// characters, empty appending nothing. Another value fails to load, so
    /// the field returns to its default.
    #[serde(deserialize_with = "deserialize_signature")]
    pub signature_text: String,
    /// Ends the dictation's line with the signature ("see you soon x") instead
    /// of putting it on a line of its own.
    pub signature_same_line: bool,
    /// A spoken phrase inside a normal dictation becomes the clipboard's
    /// text in double quotes before it is pasted (every OS).
    pub clipboard_phrase: bool,
    /// The words replaced while `clipboard_phrase` is on: at least two words
    /// and six letters, or the default. Another value fails to load, so the
    /// field returns to its default.
    #[serde(deserialize_with = "deserialize_phrase")]
    pub clipboard_phrase_text: String,
    /// A key or click joining a held modifier-only shortcut a second or more
    /// after it went down reaches the app in front and leaves the dictation
    /// recording, which the release still finishes (macOS and Windows).
    pub hold_through_keys: bool,
    /// The Modes editor joins the sidebar: every mode's apps, corrections,
    /// OpenCode rewrite, and transformations.
    pub modes_editor: bool,
    /// Settings › Labs' groups opened or closed by hand, by `labs::Group`
    /// id; a group not here is open while it holds a lab that's on.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub groups: std::collections::BTreeMap<String, bool>,
    /// Retired switches the `meeting-labs-settings` migration reads into
    /// `meetings.*` once: `meetings.stop_when_call_ends`,
    /// `meetings.export.descriptive_filenames`, `meetings.export.notes_file`,
    /// and whether `meetings.audio_retention` stays. Never written.
    #[serde(skip_serializing)]
    pub stop_when_call_ends: Option<bool>,
    #[serde(skip_serializing)]
    pub meeting_descriptive_filenames: Option<bool>,
    #[serde(skip_serializing)]
    pub meeting_notes_file: Option<bool>,
    #[serde(skip_serializing)]
    pub expire_meeting_audio: Option<bool>,
    /// Retired: `labs.yearly_stats`, read into `history_stats` once by the
    /// `yearly-stats-merge` migration, since the daily rollup and the year
    /// heatmap are part of Dictation stats now. Never written.
    #[serde(skip_serializing)]
    pub yearly_stats: Option<bool>,
    /// Retired: `labs.sidebar_search`, read into `new_settings_window` once by the
    /// `sidebar-search-merge` migration, since the inline sidebar search is
    /// part of New settings window now. Never written.
    #[serde(skip_serializing)]
    pub sidebar_search: Option<bool>,
    /// Retired: `labs.screenshots`, read into `capture` once by the
    /// `capture-lab-merge` migration, since screenshots and recording are one
    /// Capture lab now. Never written.
    #[serde(skip_serializing)]
    pub screenshots: Option<bool>,
    /// Retired: `labs.screen_recording`, read into `capture` once by the
    /// `capture-lab-merge` migration, since screenshots and recording are one
    /// Capture lab now. Never written.
    #[serde(skip_serializing)]
    pub screen_recording: Option<bool>,
}

/// The idle times Labs › Free memory when idle offers, in minutes.
pub const UNLOAD_IDLE_MINUTES: [u32; 5] = [1, 5, 15, 30, 60];

/// The gap above the Dock or the screen's bottom edge the dictation HUD
/// keeps while Labs › HUD height is off, in points.
pub const HUD_BOTTOM_GAP_DEFAULT: u16 = 24;

/// The highest gap Labs › HUD height offers, in points. Placement clamps it
/// further so the plate stays inside the visible frame.
pub const HUD_BOTTOM_GAP_MAX: u16 = 400;

/// The times Labs › Keep mic open after dictating offers, in seconds:
/// 30 s, 1, 3, 5, and 30 minutes.
pub const KEEP_MICROPHONE_OPEN_SECONDS: [u32; 5] = [30, 60, 180, 300, 1_800];

/// The retired Yearly stats lab merged into Dictation stats: its daily
/// rollup and year heatmap are part of the one lab now.
pub(super) const YEARLY_STATS_MERGE_MIGRATION: &str = "yearly-stats-merge";

/// The retired Inline settings search lab merged into New settings window:
/// its sidebar field is part of the one lab now.
pub(super) const SIDEBAR_SEARCH_MERGE_MIGRATION: &str = "sidebar-search-merge";

/// The retired Screenshots and Screen recording labs merged into Capture:
/// screenshots, OCR text copy, and screen recording are one lab now.
pub(super) const CAPTURE_LAB_MERGE_MIGRATION: &str = "capture-lab-merge";

impl AppSettings {
    /// A saved `labs.screenshots` or `labs.screen_recording` reads into
    /// `labs.capture` once, so someone who had either on keeps Capture without
    /// a second switch. A later choice sticks.
    pub(super) fn migrate_capture_lab(&mut self) {
        if !self.has_migration(CAPTURE_LAB_MERGE_MIGRATION) {
            self.labs.capture |=
                self.labs.screenshots == Some(true) || self.labs.screen_recording == Some(true);
            self.migrations.push(CAPTURE_LAB_MERGE_MIGRATION.into());
        }
        self.labs.screenshots = None;
        self.labs.screen_recording = None;
    }

    /// A saved `labs.sidebar_search` reads into `labs.new_settings_window` once, so
    /// someone who had the inline search on keeps it without a second
    /// switch. A later choice sticks.
    pub(super) fn migrate_sidebar_search_lab(&mut self) {
        if !self.has_migration(SIDEBAR_SEARCH_MERGE_MIGRATION) {
            self.labs.new_settings_window |= self.labs.sidebar_search == Some(true);
            self.migrations.push(SIDEBAR_SEARCH_MERGE_MIGRATION.into());
        }
        self.labs.sidebar_search = None;
    }

    /// A saved `labs.yearly_stats` reads into `labs.history_stats` once, so
    /// someone who had Yearly stats on keeps their heatmap and all-time
    /// totals without a second switch. A later choice sticks.
    pub(super) fn migrate_yearly_stats_lab(&mut self) {
        if !self.has_migration(YEARLY_STATS_MERGE_MIGRATION) {
            self.labs.history_stats |= self.labs.yearly_stats == Some(true);
            self.migrations.push(YEARLY_STATS_MERGE_MIGRATION.into());
        }
        self.labs.yearly_stats = None;
    }
}

impl LabsSettings {
    /// The default [`KEEP_MICROPHONE_OPEN_SECONDS`] choice.
    pub const DEFAULT_KEEP_MICROPHONE_OPEN_SECONDS: u32 = 60;

    /// How long a capture's microphone keeps open once it ends, while Labs ›
    /// Keep mic open after dictating is on. `None` turns it off, and
    /// a choice outside [`KEEP_MICROPHONE_OPEN_SECONDS`] (a hand-edited file)
    /// also reads as off rather than guessing.
    pub fn keep_microphone_open_for(&self) -> Option<std::time::Duration> {
        let seconds = self.keep_microphone_open_seconds;
        (self.keep_microphone_open && KEEP_MICROPHONE_OPEN_SECONDS.contains(&seconds))
            .then(|| std::time::Duration::from_secs(u64::from(seconds)))
    }
}

/// A saved `keep_microphone_open_seconds` must name one of
/// [`KEEP_MICROPHONE_OPEN_SECONDS`]; another value fails to load, so the
/// field returns to its default with the usual launch note.
fn deserialize_keep_microphone_open_seconds<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let seconds = u32::deserialize(deserializer)?;
    if KEEP_MICROPHONE_OPEN_SECONDS.contains(&seconds) {
        Ok(seconds)
    } else {
        Err(serde::de::Error::custom(format!(
            "expected one of {}",
            KEEP_MICROPHONE_OPEN_SECONDS
                .map(|seconds| seconds.to_string())
                .join(", ")
        )))
    }
}

/// A saved phrase (`voice_prompt_phrase`, `stop_phrase_text`,
/// `clipboard_phrase_text`) must pass
/// [`crate::dictation::voice_prompt::phrase_problem`]; another value fails to
/// load, so the field returns to the default with the usual launch note.
fn deserialize_phrase<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let phrase = String::deserialize(deserializer)?;
    let phrase = phrase.trim();
    match crate::dictation::voice_prompt::phrase_problem(phrase) {
        Some(problem) => Err(serde::de::Error::custom(problem.message())),
        None => Ok(phrase.to_owned()),
    }
}

/// A saved `signature_text` must pass
/// [`crate::dictation::signature::text_problem`]; another value fails to
/// load, so the field returns to the default with the usual launch note.
fn deserialize_signature<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let signature = String::deserialize(deserializer)?;
    let signature = signature.trim();
    match crate::dictation::signature::text_problem(signature) {
        Some(problem) => Err(serde::de::Error::custom(problem)),
        None => Ok(signature.to_owned()),
    }
}

impl Default for LabsSettings {
    fn default() -> Self {
        Self {
            live_text: false,
            faster_live_text: false,
            live_typing: false,
            compositor_shortcuts: false,
            cursor_context: false,
            mouse_shortcuts: false,
            cancel_any_mode: false,
            unload_idle: false,
            unload_idle_minutes: 15,
            keep_microphone_open: false,
            keep_microphone_open_seconds: Self::DEFAULT_KEEP_MICROPHONE_OPEN_SECONDS,
            keep_bluetooth_mic_warm: false,
            dictation_mic: false,
            backup_microphone: false,
            backup_microphone_device: None,
            airpods_direct_capture: false,
            airpods_stereo: false,
            keep_on_clipboard: false,
            paste_dictation_audio: false,
            copy_only: false,
            return_to_app: false,
            horizon_typing: false,
            spoken_formatting: false,
            filler_words: false,
            tech_words: false,
            italian_cleanup: false,
            clean_up_with_apple_intelligence: false,
            neutral_voice: false,
            prompt_rewrite: false,
            skip_short_rewrites: false,
            keep_long_dictations: false,
            second_dictation_shortcut: false,
            more_dictation_shortcuts: false,
            shortcut_picks_mode: false,
            terminal_paste_shortcut: false,
            smart_spacing: false,
            space_after_dictation: false,
            spoken_symbols: false,
            picker_sort_filter: false,
            sided_modifier_chords: false,
            tap_or_hold: false,
            toggle_stop_immediately: false,
            double_tap_modifiers: false,
            benchmark_details: false,
            parakeet_ultra: false,
            standalone_special_keys: false,
            history_stats: false,
            history_stats_strip: false,
            history_actions: false,
            recent_dictations: false,
            skip_pauses: false,
            output_fixes: false,
            model_in_place: false,
            k_quant_models: false,
            picker_downloaded: false,
            windows_proxy_sign_in: false,
            section_key_alone: false,
            microphone_key: false,
            keep_recordings: false,
            dictation_audio_max_count: None,
            copy_dictation_audio: false,
            hide_menu_bar_icon: false,
            start_in_menu_bar: false,
            caps_lock_dictation: false,
            caps_lock_light: CapsLockLight::Steady,
            middle_mouse_dictation: false,
            appearance: false,
            appearance_theme: AppearanceTheme::System,
            gnome_clipboard_restore: false,
            typed_text: false,
            notch_indicator: false,
            hud_height: false,
            hud_bottom_gap: HUD_BOTTOM_GAP_DEFAULT,
            indicator_follows_mouse: false,
            liquid_glass_hud: false,
            classic_indicator: false,
            rise_and_fall_sounds: false,
            voice_isolation: false,
            voice_remote: false,
            annotate_replay: false,
            opencode_in_wsl: false,
            yolo_mode: false,
            yolo_mode_apps: Vec::new(),
            drop_transcribe: false,
            keep_cancelled_words: false,
            vocabulary_files: false,
            mode_vocabulary: false,
            vocabulary_menu: false,
            vocabulary_spellings: false,
            sound_alike_vocabulary: false,
            only_my_languages: false,
            new_settings_window: false,
            new_settings_window_icons: SettingsRowsIcons::None,
            new_settings_window_agents_done: false,
            translate: false,
            local_ocr: false,
            keyboard_shortcuts: false,
            refined_navigation: false,
            auto_languages: Vec::new(),
            remote_dictation: false,
            annotate_agent_tools: false,
            annotate_agent_install: false,
            annotate_shortcut_pastes: false,
            annotate_last_session: false,
            annotate_repeat_send: false,
            annotate_arrow_suggestions: false,
            recording_shift_ink: false,
            remember_redaction: false,
            step_markers: false,
            copy_qr_codes: false,
            api_processing: false,
            api_timestamps: false,
            speakers_only: false,
            app_model_switching: false,
            model_switch_shortcut: false,
            calendar_menu: false,
            hide_unanswered_invites: false,
            meet_calendar_account: false,
            pause_menu: false,
            dictation_menu: false,
            voice_prompt: false,
            voice_prompt_phrase: crate::dictation::voice_prompt::DEFAULT_PHRASE.to_owned(),
            dictation_style: false,
            dictation_style_choice: DictationStyle::Polished,
            stop_phrase: false,
            stop_phrase_text: crate::dictation::stop_phrase::DEFAULT_PHRASE.to_owned(),
            signature: false,
            signature_text: crate::dictation::signature::DEFAULT_TEXT.to_owned(),
            signature_same_line: false,
            clipboard_phrase: false,
            clipboard_phrase_text: crate::dictation::clipboard_phrase::DEFAULT_PHRASE.to_owned(),
            hold_through_keys: false,
            modes_editor: false,
            gnome_meeting_capsules: false,
            gnome_annotate: false,
            annotate_pointer_screen: false,
            capture: false,
            copy_capture_zip: false,
            stop_any_call_recording: false,
            meeting_api_status: false,
            meeting_microphone_mute: false,
            meeting_pause: false,
            meeting_import_cli: false,
            meeting_exclude_dictation: false,
            hide_meeting_menu_bar_timer: false,
            meet_app_speaker_names: false,
            meeting_lifecycle_events: false,
            meeting_tags: false,
            meeting_retranscribe: false,
            speaker_diarization: false,
            speaker_voice_names: false,
            meeting_audio_source: false,
            meeting_audio_source_choice: crate::meeting::audio_source::SourceChoice::All,
            meeting_radar: false,
            meeting_radar_terms: Vec::new(),
            meeting_shortcut: false,
            groups: std::collections::BTreeMap::new(),
            stop_when_call_ends: None,
            meeting_descriptive_filenames: None,
            meeting_notes_file: None,
            expire_meeting_audio: None,
            yearly_stats: None,
            sidebar_search: None,
            screenshots: None,
            screen_recording: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An older settings file has no `hud_bottom_gap`, and the struct's
    /// default supplies the fixed 24 pt.
    #[test]
    fn a_saved_file_without_the_hud_gap_keeps_the_fixed_default() {
        let labs: LabsSettings = serde_json::from_str(r#"{"notch_indicator":true}"#).unwrap();
        assert_eq!(labs.hud_bottom_gap, HUD_BOTTOM_GAP_DEFAULT);
        assert!(!labs.hud_height);
    }
}
