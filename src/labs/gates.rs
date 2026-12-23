//! The runtime gate of each Labs feature: whether this process has its
//! switch on, this build ships it, this OS has it, and no managed policy
//! locks it. All four checks are folded into the switch bank in `super`.

use super::*;

/// Live text: provisional words beside the HUD (read as each dictation starts).
pub fn live_text() -> bool {
    feature_on(Feature::LiveText)
}

/// A shorter lookahead for live text, so its words appear sooner (Parakeet
/// buffered streaming; read as each live stream opens).
pub fn faster_live_text() -> bool {
    feature_on(Feature::FasterLiveText)
}

/// Live typing: provisional words in the focused text field as an
/// input-method preedit on Wayland, and the final text typed there instead of
/// pasted (Linux; read as each hotkey capture starts).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn live_typing() -> bool {
    feature_on(Feature::LiveTyping)
}

/// Stop an offered, calendar, or by-hand call recording once its call app
/// leaves the microphone (read as each recording's start and every
/// controller pass while it runs).
pub fn stop_any_call_recording() -> bool {
    feature_on(Feature::StopAnyCallRecording)
}

/// The local API's `GET /meetings/active/levels` answers with a recording
/// meeting's per-source levels, and `/control` status adds the final
/// transcript's progress (read per request and as the final transcript
/// starts).
pub fn meeting_api_status() -> bool {
    feature_on(Feature::MeetingApiStatus)
}

/// A meeting recording can mute Hex's microphone without stopping: its
/// packets stay the same length and go silent, so the call's audio keeps
/// recording and no "You" line is produced (macOS; read as each microphone
/// packet reaches the track, so turning the lab off restores audio at once,
/// once per controller pass, which clears the switch, and where the pane and
/// menu bar offer the switch and the capsule shows its notice).
pub fn meeting_microphone_mute() -> bool {
    feature_on(Feature::MeetingMicrophoneMute)
}

/// A meeting recording can pause from its capsule without ending: both
/// tracks keep their packets' length and go silent until Resume (macOS; read
/// as each packet reaches its track, so turning the lab off resumes at once).
pub fn meeting_pause() -> bool {
    feature_on(Feature::MeetingPause)
}

/// `hex meetings import` hands an audio file to the running Hex (macOS; read
/// when the command arrives).
pub fn meeting_import_cli() -> bool {
    feature_on(Feature::MeetingImportCli)
}

/// While a meeting records, a dictation's capture leaves the microphone out
/// of the meeting's track (macOS and Windows; read as each microphone packet
/// reaches the track, so turning the lab off restores audio at once).
pub fn meeting_exclude_dictation() -> bool {
    feature_on(Feature::MeetingExcludeDictation)
}

/// Labs › Meeting shortcut: start or stop recording a meeting with
/// `meetings.hotkey` (every OS; read where the shortcut is activated and at
/// the meeting controller).
pub fn meeting_shortcut() -> bool {
    feature_on(Feature::MeetingShortcut)
}

/// Labs › Meeting events for other apps: `hex status` and `/control` name
/// the meeting being recorded or transcribed, and `GET /meetings/events?events=lifecycle`
/// also streams its start, stop, transcribing, discard, and failure (every
/// OS; read as each status answers, each subscriber connects, and each
/// recorder event passes).
pub fn meeting_lifecycle_events() -> bool {
    feature_on(Feature::MeetingLifecycleEvents)
}

/// Labs › Meeting tags: the Meetings pane edits and filters by a recording's
/// tags, and exports write them as YAML frontmatter (every OS; read as the
/// pane draws and each export is written).
pub fn meeting_tags() -> bool {
    feature_on(Feature::MeetingTags)
}

/// Labs › Transcribe meetings again: a finished meeting's saved audio runs
/// through the final pass again in a chosen language, keeping the old
/// transcript (every OS; read as each run or restore starts and where the
/// meeting's menu offers it).
pub fn meeting_retranscribe() -> bool {
    feature_on(Feature::MeetingRetranscribe)
}

/// Labs › Speaker diarization: cluster remote voices on `system.wav` into
/// ephemeral per-meeting `Speaker 1`, `Speaker 2`, … turns when no
/// higher-priority call-app adapter already named them (every OS; read at
/// meeting start, on live rolling naming passes, and at finalization).
pub fn speaker_diarization() -> bool {
    feature_on(Feature::SpeakerDiarization)
}

/// Labs › Meeting radar: mute call playback to your ears while Hex keeps
/// recording and transcribing, and show a quiet alert card on the recording
/// pill when remote speakers mention watched names or topics (macOS developer
/// builds; read at capture, the recording pill, and the watcher).
pub fn meeting_radar() -> bool {
    feature_on(Feature::MeetingRadar)
}

/// Normalized watch terms for Labs › Meeting radar.
pub fn meeting_radar_terms() -> Vec<String> {
    ensure_loaded();
    MEETING_RADAR_TERMS
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Labs › Google Meet speaker names: while a meeting records a
/// call in a browser, read the installed Google Meet app's window for who is
/// speaking (Windows; read where the speaker reader starts and at each of
/// its looks).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn meet_app_speaker_names() -> bool {
    feature_on(Feature::MeetAppSpeakerNames)
}

/// Labs › Hide meeting timer in menu bar: while a meeting records on macOS,
/// omit the elapsed-time text beside Hex's recording icon in the menu bar
/// (read on each status-item refresh, so toggling takes effect at once).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn hide_meeting_menu_bar_timer() -> bool {
    feature_on(Feature::HideMeetingMenuBarTimer)
}

/// Mouse buttons may be recorded as shortcuts (macOS).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn mouse_shortcuts() -> bool {
    feature_on(Feature::MouseShortcuts)
}

/// The microphone (dictation) key in a laptop keyboard's top row may be a
/// shortcut, alone or with modifiers (macOS; read as the session tap attaches
/// and by the tap on every press).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn microphone_key() -> bool {
    feature_on(Feature::MicrophoneKeyAlone)
}

/// The mode's OpenCode rewrite is given the text around the cursor as
/// context, read once as the capture becomes real (macOS; read by the
/// listener at its hold threshold, its control start, or the released
/// microphone opening).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn cursor_context() -> bool {
    feature_on(Feature::CursorContext)
}

/// A finished Annotate capture copies to the clipboard as one light zip file
/// rather than its image and summary (read where a written capture is copied).
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub fn copy_capture_zip() -> bool {
    feature_on(Feature::CopyCaptureZip)
}

/// Labs › Shortcut pastes a capture: pressing the Annotate shortcut while a
/// finished capsule shows Paste (and no list is open) pastes, as clicking
/// Paste does (macOS; read on every poll of the capsule).
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub fn annotate_shortcut_pastes() -> bool {
    feature_on(Feature::AnnotateShortcutPastes)
}

/// Labs › Suggest the last session: a hand pick is remembered per site,
/// terminal folder or app and leads the next capture's suggestions (read
/// where a capture's route is judged and where a pick is sent).
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub fn annotate_last_session() -> bool {
    feature_on(Feature::AnnotateLastSession)
}

/// Labs › Repeat the last send: a capture made minutes after a
/// hand pick for the same site, terminal folder or app is sent there after
/// the Undo countdown (read where a capture's route is judged and answered).
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub fn annotate_repeat_send() -> bool {
    feature_on(Feature::AnnotateRepeatSend)
}

/// Labs › Arrow keys pick a session: a finished capture opens its top
/// sessions and takes the arrow keys, Return and Escape for them (macOS;
/// read on every poll of the capsule).
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub fn annotate_arrow_suggestions() -> bool {
    feature_on(Feature::AnnotateArrowSuggestions)
}

/// A kept dictation recording may be copied from History and the menu bar or
/// tray as a file on the clipboard (read as each Copy audio runs and each
/// menu or tray opens). It needs Labs › Keep recordings, which owns every
/// file; this lab stores none of its own.
pub fn copy_dictation_audio() -> bool {
    feature_on(Feature::CopyDictationAudio) && keep_recordings()
}

/// Whether `settings` enable Labs › Copy dictation audio (both it and Keep
/// recordings on, shipped, available on this OS, and unlocked by policy).
/// Used by UI views and actions that inspect an explicit `AppSettings`
/// snapshot rather than the process switch bank.
pub fn copy_dictation_audio_enabled(settings: &AppSettings) -> bool {
    copy_dictation_audio_enabled_under(settings, crate::policy::Policy::current())
}

pub(crate) fn copy_dictation_audio_enabled_under(
    settings: &AppSettings,
    policy: crate::policy::Policy,
) -> bool {
    Feature::CopyDictationAudio.enabled_under(settings, policy)
        && Feature::KeepRecordings.enabled_under(settings, policy)
}

/// A pasted dictation stays on the clipboard rather than the previous
/// clipboard being restored (read as each paste commits).
pub fn keep_on_clipboard() -> bool {
    feature_on(Feature::KeepOnClipboard)
}

/// When dictating into the OpenCode desktop app, paste the dictation's audio
/// alongside the words without saving anything to disk (macOS; read as a
/// capture is submitted and again as its paste commits).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn paste_dictation_audio() -> bool {
    feature_on(Feature::PasteDictationAudio)
}

/// A dictation goes to the clipboard and is never pasted (macOS and
/// Windows; read as each dictation's output commits).
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub fn copy_only() -> bool {
    feature_on(Feature::CopyOnly)
}

/// A dictation pastes into the app its capture started in, bringing it back
/// to the front first if another app came forward while the person talked
/// (macOS; read as each capture starts and again before its paste).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn return_to_app() -> bool {
    feature_on(Feature::ReturnToApp)
}

/// Omnissa Horizon's Mac client gets each dictation typed one paced key at a
/// time instead of pasted, for deployments that block the clipboard (macOS;
/// read as each paste starts and at each typed character).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn horizon_typing() -> bool {
    feature_on(Feature::HorizonTyping)
}

/// Spoken formatting phrases become line breaks and quotation marks (read
/// as each dictation's processing starts).
pub fn spoken_formatting() -> bool {
    feature_on(Feature::SpokenFormatting)
}

/// Spoken punctuation and symbol words become characters joined to their
/// neighbours (read as each dictation's processing starts).
pub fn spoken_symbols() -> bool {
    feature_on(Feature::SpokenSymbols)
}

/// Filler words such as "um" and "uh" leave dictations (read as each
/// dictation's processing starts).
pub fn filler_words() -> bool {
    feature_on(Feature::FillerWords)
}

/// Labs › Tech terms: spoken letters ("a p i") and listed tech words
/// ("github") take their standard spelling in English dictations (read as
/// each dictation's processing starts).
pub fn tech_words() -> bool {
    feature_on(Feature::TechWords)
}

/// Labs › Clean up Italian: Italian dictations lose hesitations and get
/// accent and apostrophe slips respelled (read as each dictation's
/// processing starts).
pub fn italian_cleanup() -> bool {
    feature_on(Feature::ItalianCleanup)
}

/// Labs › Clean up with Apple Intelligence: one on-device pass over each
/// macOS dictation (read as each dictation's processing starts, and for the
/// HUD's processing stage).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn clean_up() -> bool {
    feature_on(Feature::CleanUpWithAppleIntelligence)
}

/// Labs › Neutral voice: a dictation in a mode that opts in is rewritten into
/// plain, neutral wording on this Mac, instead of the OpenCode rewrite and
/// the cleanup (read as each dictation's processing starts, and for the HUD's
/// processing stage).
pub fn neutral_voice() -> bool {
    feature_on(Feature::NeutralVoice)
}

/// Labs › Rewrite as a prompt: a dictation in a mode that opts in is
/// restructured into a short prompt for a coding agent on this Mac, instead
/// of the OpenCode rewrite and the cleanup (read as each dictation's
/// processing starts, and for the HUD's processing stage).
pub fn prompt_rewrite() -> bool {
    feature_on(Feature::PromptRewrite)
}

/// Labs › Paste short dictations fast: a dictation under its
/// mode's word cutoff pastes without the OpenCode rewrite (read as each
/// dictation's processing starts).
pub fn skip_short_rewrites() -> bool {
    feature_on(Feature::SkipShortRewrites)
}

/// A pasted dictation gets one leading space when the character before the
/// cursor asks for one (macOS; read as each paste commits).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn smart_spacing() -> bool {
    feature_on(Feature::SmartSpacing)
}

/// The shortcut recorder keeps each modifier's side in a modifier-only
/// chord of two or more keys (macOS; read as each recording starts).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn sided_modifier_chords() -> bool {
    feature_on(Feature::SidedChords)
}

/// In Toggle mode, a press held past the hold threshold finishes its capture
/// when it lifts instead of locking it (macOS reads it at each release;
/// Linux's listener reads the saved switch with its shortcut options).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn tap_or_hold() -> bool {
    feature_on(Feature::TapOrHold)
}

/// In Toggle mode, the press that stops a capture keeps audio only through
/// itself, without waiting for a release tail (macOS; read at each press
/// that stops a locked capture).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn toggle_stop_immediately() -> bool {
    feature_on(Feature::ToggleStopImmediately)
}

/// Double-tap shortcut mode accepts a shortcut without a key, such as
/// Option, Globe, or ⌃⌥ (macOS; read as each shortcut machine is
/// configured).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn double_tap_modifiers() -> bool {
    feature_on(Feature::DoubleTapModifiers)
}

/// A key or click joining a held modifier-only shortcut a second or more
/// after it went down is left to the app in front, so the release still
/// finishes the dictation (macOS and Windows; read by each OS's shortcut
/// machine as the key or click arrives).
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub fn hold_through_keys() -> bool {
    feature_on(Feature::HoldThroughKeys)
}

/// Parakeet Ultra joins the catalog (read wherever a model is listed,
/// chosen, or run).
pub fn parakeet_ultra() -> bool {
    feature_on(Feature::ParakeetUltra)
}

/// Labs › Dictation stats: History's summary of retained dictations, the
/// daily rollup that outlives retention, and `hex history stats` (read as
/// each entry is recorded, when the History pane reloads, and when the
/// command starts). Off, the rollup is never written or read.
pub fn history_stats() -> bool {
    feature_on(Feature::HistoryStats)
}

/// Labs › Stats on History: the Dictation stats dialog's six headline
/// numbers as one compact strip above History's list (read as the History
/// pane draws). It needs Labs › Dictation stats, which owns the numbers
/// and the rollup.
pub(crate) fn history_stats_strip_enabled(settings: &AppSettings) -> bool {
    history_stats_strip_enabled_under(settings, crate::policy::Policy::current())
}

pub(crate) fn history_stats_strip_enabled_under(
    settings: &AppSettings,
    policy: crate::policy::Policy,
) -> bool {
    Feature::HistoryStatsStrip.enabled_under(settings, policy)
        && Feature::HistoryStats.enabled_under(settings, policy)
}

/// The menu bar's Copy Recent Dictation submenu (macOS; read each time the
/// menu opens).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn recent_dictations() -> bool {
    feature_on(Feature::RecentDictations)
}

/// Labs › Misheard as for every model: a whole-clip run of a model that
/// takes no vocabulary writes each term in place of its listed "sounds like"
/// spellings afterwards (every OS; read as each run finishes and by the
/// Vocabulary sheet's notes).
pub fn vocabulary_spellings() -> bool {
    feature_on(Feature::VocabularySpellings)
}

/// Labs › Sound-alike vocabulary: after a whole-clip run, a name or split
/// compound spelled another way that sounds the same takes its Vocabulary
/// spelling (every OS; read as each run finishes).
pub fn sound_alike_vocabulary() -> bool {
    feature_on(Feature::SoundAlikeVocabulary)
}

/// The menu bar's Vocabulary submenu: Add term…, the last saved terms, and
/// Open vocabulary… (macOS; read each time the status item refreshes, as the
/// menu opens, and by the menu's actions).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn vocabulary_menu() -> bool {
    feature_on(Feature::VocabularyMenu)
}

/// A whole-clip dictation transcription hears only the head and tail of
/// each long pause (Linux and Windows; read as each whole-clip run starts).
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn skip_pauses() -> bool {
    feature_on(Feature::SkipPauses)
}

/// A dictation saved to History keeps its 16 kHz audio, and History offers
/// Transcribe again for it (read as each capture is handed to the engine;
/// the History pane reads the saved setting).
pub fn keep_recordings() -> bool {
    feature_on(Feature::KeepRecordings)
}

/// How many dictations keep their audio while Labs › Keep recordings is on
/// (`labs.dictation_audio_max_count`; read at each History prune). `None`
/// leaves only the recordings' byte cap.
pub fn dictation_audio_max_count() -> Option<usize> {
    if !keep_recordings() {
        return None;
    }
    match DICTATION_AUDIO_MAX_COUNT.load(Ordering::Acquire) {
        0 => None,
        count => usize::try_from(count).ok(),
    }
}

/// The menu-bar icon is hidden while nothing records (macOS; read each
/// time the status item refreshes, about twice a second).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn hide_menu_bar_icon() -> bool {
    feature_on(Feature::HideMenuBarIcon)
}

/// A launch leaves the window closed even with the Dock icon shown; the
/// menu bar icon opens it (macOS; read once, at launch).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn start_in_menu_bar() -> bool {
    feature_on(Feature::StartInMenuBar)
}

/// At either visible indicator position, the HUD grows out of the notch on
/// a screen that has one (macOS; read each time the HUD is placed).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn notch_indicator() -> bool {
    feature_on(Feature::NotchIndicator)
}

/// Labs › HUD height: with the HUD position Bottom, its plate keeps a chosen
/// gap above the Dock or the screen's edge (macOS; read each time the HUD is
/// placed).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn hud_height() -> bool {
    feature_on(Feature::HudHeight)
}

/// The plate's gap above the Dock or the screen's bottom edge at the Bottom
/// position: Labs › HUD height's saved points, or the fixed 24 pt while the
/// lab is off (macOS; read each time the HUD is placed).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn hud_bottom_gap() -> f64 {
    if hud_height() {
        HUD_BOTTOM_GAP.load(Ordering::Acquire) as f64
    } else {
        crate::rune_hud::hud_placement::BOTTOM_OFFSET
    }
}

/// Labs › Indicator follows mouse: a shown HUD sits beside the pointer
/// instead of at its Top or Bottom position (macOS; read each time the HUD is
/// placed, which is every frame while it shows).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn indicator_follows_mouse() -> bool {
    feature_on(Feature::IndicatorFollowsMouse)
}

/// Labs › Liquid Glass HUD: the smoked glass shell on the dictation HUD and
/// every floating surface (`rune_ui::glass`), a crisp recording start, and
/// hover Lock -> Submit on the dictation HUD (macOS; read at the listener,
/// pointer sync, compositor, and each surface's view).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn liquid_glass_hud() -> bool {
    feature_on(Feature::LiquidGlassHud)
}

/// Labs › Classic indicator: the dictation HUD draws Hex's classic slim red
/// recording bar and processing orb instead of Dot scope (every OS; read at
/// HUD placement, hover-lock gating, event handling, and frame rendering).
pub fn classic_indicator() -> bool {
    feature_on(Feature::ClassicIndicator)
}

/// Labs › Rise and fall sounds: dictation plays a saved Rise and fall sound
/// set instead of Classic keys (every OS; read as each sound plays).
pub fn rise_and_fall_sounds() -> bool {
    feature_on(Feature::RiseAndFallSounds)
}

/// Labs › Voice remote: short standalone spoken commands scroll the
/// OpenCode or frontmost window and switch OpenCode sessions silently, with
/// a brief HUD echo and no paste (macOS developer builds; read only when a
/// shortcut capture starts or finishes, so nothing runs while the lab is off).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn voice_remote() -> bool {
    feature_on(Feature::VoiceRemote)
}

/// Dictation's microphone opens through Apple's voice processing, so Control
/// Center's Mic Mode can offer Voice Isolation (macOS; read as each dictation
/// stream opens, and when an idle one may be replaced).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn voice_isolation() -> bool {
    feature_on(Feature::VoiceIsolation)
}

/// Keep a Bluetooth dictation microphone warm across dictations on macOS
/// instead of closing it on media playback or after the 20 s burst window
/// (macOS; read at startup and on every owner reconcile pass).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn keep_bluetooth_mic_warm() -> bool {
    feature_on(Feature::KeepBluetoothMicWarm)
}

/// Labs › Pick the microphone from the CLI: `hex dictation --mic` records
/// one dictation from the microphone named (macOS; read by each control
/// request that names one).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn dictation_mic() -> bool {
    feature_on(Feature::DictationMic)
}

/// Labs › Backup microphone: a saved microphone that opens but delivers only
/// silence hands that dictation to [`backup_microphone_device`] (macOS; read
/// as each dictation stream opens).
pub fn backup_microphone() -> bool {
    feature_on(Feature::BackupMicrophone)
}

/// The backup by name, or System default while `None` (read with
/// [`backup_microphone`]).
pub fn backup_microphone_device() -> Option<String> {
    ensure_loaded();
    BACKUP_MICROPHONE_DEVICE
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Capture dictation audio directly from connected AirPods over Bluetooth
/// L2CAP/DoAP on Linux without switching stereo A2DP output into hands-free
/// call audio (Linux; read where `AirPodsService` starts and on each audio
/// open and device list).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn airpods_direct_capture() -> bool {
    feature_on(Feature::AirPodsDirectCapture)
}

/// Keep supported AirPods in 48 kHz stereo with faster microphone startup
/// while Hex uses them to dictate on macOS 26 or later, instead of switching
/// to call-quality mono (macOS; read where the AirPods audio session opens
/// and on each owner reconcile pass).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn airpods_stereo() -> bool {
    feature_on(Feature::AirpodsStereo)
}

/// A paste on a Wayland desktop without data-control (GNOME) snapshots and
/// restores the clipboard through an already running XWayland (Linux; read
/// as each paste starts).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn gnome_clipboard_restore() -> bool {
    feature_on(Feature::GnomeClipboardRestore)
}

/// A shortcut runs the focused app's Output steps on the text already typed
/// there and replaces it (Linux; read as each shortcut press starts and by
/// the Output pane's row).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn typed_text() -> bool {
    feature_on(Feature::TypedText)
}

/// On a Wayland desktop without layer-shell (GNOME), the meeting capsules
/// float on an already running XWayland (Linux; read as each capsule shows).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn gnome_meeting_capsules() -> bool {
    feature_on(Feature::GnomeMeetingCapsules)
}

/// On a Wayland desktop without layer-shell (GNOME), Annotate's capsule and
/// ink float on an already running XWayland (Linux; read as each overlay
/// shows).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn gnome_annotate() -> bool {
    feature_on(Feature::GnomeAnnotate)
}

/// On Wayland, a screen capture asks the desktop for the monitor under the
/// pointer, and each monitor keeps its own ScreenCast choice (Linux; read as
/// each screen capture starts).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn annotate_pointer_screen() -> bool {
    feature_on(Feature::AnnotatePointerScreen)
}

/// The capture toolbar shortcut opens capture, and the direct area/window
/// shortcuts capture at once (macOS; read by the session tap on each key
/// press, so nothing runs while it is off).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn screenshots() -> bool {
    feature_on(Feature::Screenshots)
}

/// Labs › Screen recording: independent screen recording, needing neither
/// Annotate nor Labs › Screenshots (macOS, Windows and Linux capture builds;
/// read where recording starts and stops, in the toolbar, and by settings
/// pages and shortcuts).
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub fn screen_recording() -> bool {
    feature_on(Feature::ScreenRecording)
}

/// Whether a screenshot card left alone closes by itself (macOS; read on
/// every poll of the cards, so turning it off keeps every card from then
/// on). Dev builds fold it into Labs › Screenshots as
/// `screenshots.auto_close`, on by default; stable keeps Labs › Auto-close
/// screenshot cards, off by default like every lab.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn screenshot_auto_close() -> bool {
    if Feature::ScreenshotAutoClose.card_owner() == Feature::Screenshots {
        crate::app_settings::screenshot_settings().auto_close
    } else {
        feature_on(Feature::ScreenshotAutoClose)
    }
}

/// Labs › Close editor after copy: a successful Copy in the still
/// screenshot editor closes it and dismisses its card (macOS; read as each
/// copy lands). Needs Labs › Screenshots, which owns the editor and cards.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn screenshot_copy_closes() -> bool {
    screenshots() && feature_on(Feature::ScreenshotCopyCloses)
}

/// Labs › Draw with Shift alone: holding Shift alone during a HUD screen
/// recording draws timed ink as the pointer moves, without a click (macOS;
/// read as the recording overlay publishes each scene). Needs Labs ›
/// Screenshots, which owns the recording HUD.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn recording_shift_ink() -> bool {
    screenshots() && feature_on(Feature::RecordingShiftInk)
}

/// Labs › Unified capture: one capture bar for screenshots and recordings,
/// a finer crosshair, and Shift to annotate (macOS).
/// Needs Labs › Screenshots, which owns the picker, shortcuts, and cards; a
/// dev build carries it with Screenshots alone, while a stable build keeps its
/// saved switch independent.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn unified_capture() -> bool {
    screenshots() && unified_picker(feature_on(Feature::UnifiedCapture))
}

/// The picker and its shortcut must agree without changing the stable preference.
pub(crate) fn unified_picker(saved: bool) -> bool {
    saved || crate::dev_build::is_dev_build()
}

/// Annotate's rolling 15 s display replay buffer (`SCClipBufferingOutput`,
/// macOS 27+; read where the replay worker starts and on each `hex capture
/// replay`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn annotate_replay() -> bool {
    feature_on(Feature::AnnotateReplay)
}

/// "While dictating" applies only while the default output is speakers
/// (read as each dictation or screen capture starts: by the recording
/// environment on macOS, and by the audio-control worker on Linux and
/// Windows).
pub fn speakers_only() -> bool {
    feature_on(Feature::SpeakersOnly)
}

/// The menu bar offers Pause Hex, and every capture shortcut is inert while
/// it is paused (macOS; read each time the status item refreshes, as each
/// shortcut's suspension is read, and when settings change so turning the
/// lab off resumes).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn pause_menu() -> bool {
    feature_on(Feature::PauseMenu)
}

/// The menu bar offers Start Dictation, or Stop Dictation while one records
/// (macOS; read each time the status item refreshes, as the menu opens, by
/// the runtime as it publishes, and by the row's action).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn dictation_menu() -> bool {
    feature_on(Feature::DictationMenu)
}

/// The menu bar lists the next calendar meetings, and choosing one with a
/// call link joins it (macOS; read each time the status item refreshes and
/// as the menu opens, and by the meeting controller before it reads its
/// calendar).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn calendar_menu() -> bool {
    feature_on(Feature::CalendarMenu)
}

/// Calendar invitations the user hasn't answered don't count as meetings
/// (macOS; read at each calendar read).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn hide_unanswered_invites() -> bool {
    feature_on(Feature::HideUnansweredInvites)
}

/// A physical Caps Lock press starts and stops dictation, and its light
/// follows Hex's recording and processing (macOS; read by the listener on
/// every pass and by the event tap and HID tracker through their own flag).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn caps_lock_dictation() -> bool {
    feature_on(Feature::CapsLockDictation)
}

/// Each extra dictation shortcut dictates with the mode it names, in place
/// of the mode matching the app in front (macOS; read as each capture starts
/// and when the row's picker shows).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn shortcut_picks_mode() -> bool {
    feature_on(Feature::ShortcutPicksMode)
}

/// History's detail card compares the cleaned text with the original
/// transcript and copies a mode's transformed version of an entry without
/// touching what History stored (read as the card draws).
pub fn history_actions() -> bool {
    feature_on(Feature::HistoryActions)
}

/// The languages Labs › Only my languages limits a dictation's Auto to,
/// as saved (empty: none chosen), or None while off (every OS; read as each
/// dictation's whole-clip run starts).
pub fn auto_languages() -> Option<Vec<String>> {
    ensure_loaded();
    AUTO_LANGUAGES
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// A half-second middle-button press starts or finishes a hands-free
/// dictation, and Escape cancels any hands-free dictation (macOS; read by the
/// event tap at each middle-button edge and by the listener on every pass).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn middle_mouse_dictation() -> bool {
    feature_on(Feature::MiddleMouseDictation)
}

/// A spoken trigger phrase inside a dictation turns what follows it into a
/// one-off instruction for the mode's OpenCode model (read as each
/// dictation's processing starts). An organization's
/// DisableOpenCodeProcessing lock reads as off.
pub fn voice_prompt() -> bool {
    voice_prompt_under(crate::policy::Policy::current())
}

/// [`voice_prompt`] under an explicit policy, so its managed lock is read
/// where the gate is tested.
pub(crate) fn voice_prompt_under(policy: crate::policy::Policy) -> bool {
    feature_on(Feature::VoicePrompt) && !policy.locks(crate::policy::Lock::OpenCodeProcessing)
}

/// The words that start a voice prompt (read as each dictation's processing
/// starts, only while [`voice_prompt`] is on).
pub fn voice_prompt_phrase() -> String {
    ensure_loaded();
    VOICE_PROMPT_PHRASE
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Labs › Stop phrase: a spoken phrase at the end of a hands-free dictation
/// finishes it as if the shortcut were pressed again (read as each hands-free
/// capture starts). The partials it matches are produced while this or Live
/// text is on; the HUD's live-text line still needs [`live_text`].
pub fn stop_phrase() -> bool {
    feature_on(Feature::StopPhrase)
}

/// The phrase that finishes a hands-free dictation (read where each OS's
/// listener matches it, and once more when it fires so its job strips exactly
/// the words it heard).
pub fn stop_phrase_text() -> String {
    ensure_loaded();
    STOP_PHRASE_TEXT
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Labs › Signature: a normal dictation's final text carries the saved
/// signature on its own line at the end, before it is pasted, kept in
/// History, and remembered for Paste Last (every OS; read as each output
/// commits).
pub fn signature() -> bool {
    feature_on(Feature::Signature)
}

/// The signature line appended while [`signature`] is on (read as each
/// output commits, only while the gate is on). Empty appends nothing.
pub fn signature_text() -> String {
    ensure_loaded();
    SIGNATURE_TEXT
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Whether the signature ends the dictation's line ("see you soon x") instead
/// of taking a line of its own while [`signature`] is on (read as each output
/// commits).
pub fn signature_same_line() -> bool {
    ensure_loaded();
    SIGNATURE_SAME_LINE.load(Ordering::Acquire)
}

/// Labs › Translate: whether the translate gate is on for this process
/// (macOS, where Translate is available; read by the translation runtime and
/// shortcut capture).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn translate() -> bool {
    feature_on(Feature::Translate)
}

/// Labs › Clipboard phrase: a spoken phrase inside a normal dictation becomes
/// the clipboard's text in double quotes before it is pasted, kept in
/// History, and remembered for Paste Last (every OS; read as each output
/// commits).
pub fn clipboard_phrase() -> bool {
    feature_on(Feature::ClipboardPhrase)
}

/// The words replaced with the clipboard while [`clipboard_phrase`] is on
/// (read as each output commits, only while the gate is on).
pub fn clipboard_phrase_text() -> String {
    ensure_loaded();
    CLIPBOARD_PHRASE_TEXT
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Labs › Choose meeting audio: the app or output a meeting's computer
/// audio records, or None while the lab is off (every OS; read by each
/// system capture source as it opens and on its route check).
pub fn meeting_audio_source() -> Option<crate::meeting::audio_source::SourceChoice> {
    feature_on(Feature::MeetingAudioSource).then(|| {
        MEETING_AUDIO_SOURCE_CHOICE
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    })
}

/// Labs › Dictation style: the style each normal dictation is written as,
/// or None while the lab is off (every OS; read once as each dictation's
/// processing starts).
pub fn dictation_style() -> Option<crate::app_settings::DictationStyle> {
    feature_on(Feature::DictationStyle).then(|| {
        *DICTATION_STYLE_CHOICE
            .read()
            .unwrap_or_else(|error| error.into_inner())
    })
}

/// Whether the Caps Lock light blinks slowly while recording instead of
/// staying solid (macOS; read by the light model for each pattern).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn caps_lock_slow_blink() -> bool {
    ensure_loaded();
    CAPS_LOCK_SLOW_BLINK.load(Ordering::Acquire)
}

/// Labs › Read text from screen: read text from the focused window
/// screenshot locally and add it as dictation context (every OS; read as each
/// dictation capture starts).
pub fn local_ocr() -> bool {
    feature_on(Feature::LocalOcr)
}

/// Turning Launch at login off also disables a `hex.service` the user
/// enabled by hand, never a declarative one (Linux; read at each change).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn launch_at_login_service() -> bool {
    feature_on(Feature::LaunchAtLoginService)
}

/// A proxy that answers 407 with Negotiate or NTLM gets the signed-in
/// Windows user's sign-in (Windows; read as each proxy connection opens).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn windows_proxy_sign_in() -> bool {
    feature_on(Feature::WindowsProxySignIn)
}

/// A service running in the default WSL distribution is used ahead of a
/// Windows one when it answers; the Windows registration is the fallback when
/// WSL answers nothing (Windows; read as each service search starts).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn opencode_in_wsl() -> bool {
    feature_on(Feature::OpenCodeInWsl)
}

/// The local API's `POST /transcriptions` and `POST /streams/{id}/finish`
/// accept `process=global` (read where each request's route starts and by
/// the capabilities answer).
pub fn api_processing() -> bool {
    feature_on(Feature::ApiProcessing)
}

/// The local API's `POST /transcriptions` accepts `timestamps=segment|word`
/// and returns the model's own times (read where each request's route starts).
pub fn api_timestamps() -> bool {
    feature_on(Feature::ApiTimestamps)
}

/// Labs › Smaller model files: your own speech model imports may use Q6_K,
/// Q5_K, or Q4_K weights (read where an import's header is checked and where
/// a saved selection loads). On Linux and Windows only while Speech engine is
/// CPU ([`k_quants_run_on`]).
pub fn k_quant_models() -> bool {
    feature_on(Feature::KQuantModels) && k_quants_run_here()
}

/// Labs › Smaller model files is on, but these files can't run until Speech
/// engine is CPU (Linux and Windows), for the note that says so.
pub fn k_quants_need_cpu() -> bool {
    feature_on(Feature::KQuantModels) && !k_quants_run_here()
}

/// [`k_quants_run_on`] this process's Speech engine; macOS never reads it.
fn k_quants_run_here() -> bool {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        k_quants_run_on(crate::transcription::local_transcriber::chosen_device())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        true
    }
}

/// Whether K-quant weights run with Speech engine set to `device`: Metal has
/// their kernels on macOS, while the Linux and Windows Vulkan builds embed
/// shaders only for the catalog's types, so there only the CPU runs them
/// (#3590).
pub fn k_quants_run_on(device: crate::app_settings::TranscriptionDevice) -> bool {
    cfg!(target_os = "macos") || device == crate::app_settings::TranscriptionDevice::Cpu
}

/// The apps YOLO mode sends in (empty: everywhere), or None while off.
pub fn yolo_mode_apps() -> Option<Vec<String>> {
    ensure_loaded();
    YOLO_MODE_APPS
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Labs › Keep cancelled words: a cancelled dictation's words still go to
/// History, labeled Cancelled, instead of being discarded (macOS; read as
/// each deliberate cancel decides, and when the confirm notice says what a
/// second press does).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn keep_cancelled_words() -> bool {
    feature_on(Feature::KeepCancelledWords)
}

/// Labs › Agent tools for captures: `hex annotate inspect`, `zoom`, `frames`,
/// and `skill` read a capture bundle in the CLI process (read by each of those
/// commands, in a process that never applied settings). An Annotate lock holds
/// it off even with its saved switch on.
pub fn annotate_agent_tools() -> bool {
    annotate_agent_tools_under(crate::policy::Policy::current())
}

/// [`annotate_agent_tools`] under an explicit policy, so its managed lock is
/// read where the gate is tested.
pub(crate) fn annotate_agent_tools_under(policy: crate::policy::Policy) -> bool {
    feature_on(Feature::AnnotateAgentTools)
        && policy.labs_lock(Feature::AnnotateAgentTools).is_none()
}

/// Labs › Transcribe dropped audio: a file with one of this build's
/// extensions, dropped on the window, is transcribed in this process and saved
/// as a text file beside it (read as each drop starts, and by the window's
/// drop target).
pub fn drop_transcribe() -> bool {
    feature_on(Feature::DropTranscribe)
}

/// How long the speech model may sit unused before the engine unloads it,
/// while Labs › Free memory when idle is on.
pub fn unload_idle() -> Option<std::time::Duration> {
    feature_on(Feature::UnloadIdle)
        .then(|| std::time::Duration::from_secs(UNLOAD_IDLE_MINUTES.load(Ordering::Acquire) * 60))
}

/// How long a capture's microphone keeps open after it ends, while Labs ›
/// Keep mic open after dictating is on: read as each capture ends and
/// on every pass that would release the microphone, so turning the lab off
/// releases it. `None` leaves Release microphone while idle exactly as it was.
pub fn microphone_linger() -> Option<std::time::Duration> {
    if !feature_on(Feature::KeepMicrophoneOpen) {
        return None;
    }
    match MICROPHONE_LINGER_SECONDS.load(Ordering::Acquire) {
        0 => None,
        seconds => Some(std::time::Duration::from_secs(seconds)),
    }
}
