//! The English one-line description of each Labs feature, split from
//! [`super::Feature`] to keep its catalog readable.

use super::Feature;

impl Feature {
    /// The English one-line description the CLI prints; the window shows
    /// its translated row.
    pub const fn description(self) -> &'static str {
        match self {
            Self::VoiceFilter => {
                "A Hex Microphone other apps can pick, with live voice filters (its own pane)"
            }
            Self::LiveText => {
                "Show your words next to the small recording indicator (Dictation HUD) as you dictate, before the text is pasted"
            }
            Self::FasterLiveText => {
                "Show live words sooner, and paste the text from the same shorter lookahead, at a little more GPU work"
            }
            Self::CompositorShortcuts => {
                "On Wayland, shortcuts bind through the compositor's xx-hotkey-v1 protocol where it offers it (Hyprland 0.57 and newer), else the shortcuts portal"
            }
            Self::LiveTyping => {
                "On Wayland, show your words in the text box as you speak, then Hex types the text there"
            }
            Self::TerminalPaste => "Paste with Ctrl+Shift+V, for apps that ignore Ctrl+V",
            Self::KeyboardModelSwitching => {
                "Changing the keyboard language switches to the speech model you picked for it"
            }
            Self::MouseShortcuts => "Use a mouse button, such as a side button, as a shortcut",
            Self::CancelAnyMode => {
                "Cancel discards a dictation in every trigger mode (cancel_hotkey), including a double-tap lock, not only in Toggle"
            }
            Self::PauseBrowser => "Also pause the browser while dictating, with Pause media",
            Self::ShareShortcut => "Let apps such as Discord see the dictation shortcut too",
            Self::UnloadIdle => {
                "Free the speech model's memory after a while unused (labs.unload_idle_minutes); the next dictation reloads it"
            }
            Self::KeepMicrophoneOpen => {
                "With Turn off the mic when not dictating on, keep the microphone open for a while after each dictation (labs.keep_microphone_open_seconds), so the next one starts at once"
            }
            Self::KeepOnClipboard => {
                "Leave the dictation on the clipboard after pasting instead of restoring what was there"
            }
            Self::PasteDictationAudio => {
                "When you dictate into the OpenCode desktop app, paste the dictation's audio alongside the words. OpenCode uses the audio when its model can listen, and the words otherwise; nothing is saved to disk (macOS)"
            }
            Self::CopyOnly => "Put the dictation on the clipboard instead of pasting it",
            Self::ReturnToApp => {
                "If another app comes to the front while you dictate, switch back to the app you started in before pasting"
            }
            Self::SpokenFormatting => {
                "Turn spoken \"new line\", \"new paragraph\", and \"open/close quote\" into line breaks and quotation marks"
            }
            Self::FillerWords => {
                "Remove filler words such as um and uh from dictations, without an AI model"
            }
            Self::TechWords => {
                "Write common tech terms the standard way in English, French, and Italian dictations, without an AI model: spoken letters such as \"a p i\" become API, \"prs\" becomes PRs, and \"github\" becomes GitHub. Your vocabulary's spellings win"
            }
            Self::ItalianCleanup => {
                "Remove hesitations such as ehm and mmm from Italian dictations and fix accent and apostrophe slips such as perchè, pò, and qual'è, without an AI model"
            }
            Self::CleanUpWithAppleIntelligence => {
                "Fix clearly misheard words and things you correct out loud in each dictation, using Apple Intelligence on this Mac"
            }
            Self::NeutralVoice => {
                "Rewrite dictations in chosen modes into plain, neutral wording on this Mac, so your writing style doesn't show"
            }
            Self::PromptRewrite => {
                "Turn dictations in chosen modes into a short prompt for coding agents on this Mac with Apple Intelligence: the goal first, then constraints, done when, and open questions as lists; short dictations and failed rewrites paste as heard (macOS)"
            }
            Self::ModelSwitchShortcut => {
                "One shortcut that swaps dictation to another model and language (model_switch_other), and back"
            }
            Self::SecondDictationShortcut => {
                "Another shortcut that dictates like the main one (second_dictation_hotkey), such as a key on an external keyboard"
            }
            Self::MoreDictationShortcuts => {
                "Up to four more shortcuts that dictate like the main one, each with its own binding and activation mode (extra_dictation_hotkeys)"
            }
            Self::TerminalPasteShortcut => {
                "Another dictation shortcut that always pastes with Ctrl+Shift+V (terminal_paste_hotkey)"
            }
            Self::SmartSpacing => "Add a space before a dictation pasted right after a word",
            Self::SpaceAfterDictation => {
                "Add a space after each pasted dictation, except one YOLO mode sends or one that ends with your signature. History keeps the text without it"
            }
            Self::SpokenSymbols => {
                "Turn spoken \"comma\", \"colon\", \"hashtag\", \"underscore\", and similar words into symbols joined to their words"
            }
            Self::PickerSortFilter => {
                "Sort the speech model list by size or name and show only models for your language"
            }
            Self::SidedChords => {
                "Tell left and right Option, Command, Shift, and Control apart, so Right Command + Right Option doesn't trigger from the left keys"
            }
            Self::TapOrHold => {
                "In Toggle mode, hold the shortcut to dictate until you let go. A short tap still starts and stops."
            }
            Self::DoubleTapModifiers => {
                "Double-tap mode also accepts a shortcut made only of Option, Command, Shift, Control, or Globe, with no letter or number key: tap it twice to dictate"
            }
            Self::BenchmarkDetails => {
                "Show each speech model's error rate, language, and how it was tested, in the speech model list"
            }
            Self::ParakeetUltra => {
                "Offer Parakeet Ultra, a tuned Parakeet v3 from Moondream, in the speech model list"
            }
            Self::StandaloneSpecialKeys if cfg!(target_os = "windows") => {
                "Use Insert, Home, End, Page Up, or Page Down as a shortcut by itself"
            }
            Self::StandaloneSpecialKeys => {
                "Use Menu, Pause, or Scroll Lock as a shortcut by itself, such as Caps Lock remapped to Menu"
            }
            Self::HistoryStats => {
                "Add a Stats button to History that summarizes the dictations you kept, with time saved against a typing speed, the local hour you dictate most, a year-long heatmap, and all-time totals from a daily rollup in usage.json (counts only, no text or app names) that outlives History's retention; off, the rollup is never written or read; the hex history stats command prints it too"
            }
            Self::HistoryStatsStrip => {
                "Show the six headline numbers the Dictation stats dialog summarizes as one compact strip above History's list; it needs Dictation stats and reads its numbers"
            }
            Self::RecentDictations => {
                "Copy one of your last five dictations from the menu bar, under Paste Last Dictation"
            }
            Self::SkipPauses => {
                "Shorten long pauses before the recording is turned into text, so slow computers paste sooner"
            }
            Self::OutputFixes => {
                "Offer Vocabulary and Fix this beside Output's Try result, to correct a wrong result"
            }
            Self::ModelInPlace => {
                "Add a speech model file and use it where it is, without copying it, so several accounts can share one file"
            }
            Self::KQuantModels => {
                "Add your own speech model files saved in smaller formats (Q6_K, Q5_K, or Q4_K). They take less space, but Hex hasn't checked them, so accuracy may vary."
            }
            Self::PickerDownloaded => {
                "Show only downloaded speech models in the list, with the space they take"
            }
            Self::SectionKeyAlone => {
                "Use the key left of 1 on ISO keyboards, § or a dead key such as ^, alone as a shortcut. Hex takes it from every app while it's bound."
            }
            Self::MicrophoneKeyAlone => {
                "Use the mic key in F5's spot on a Mac laptop keyboard as a shortcut; once set, Hex takes the key from other apps. If macOS's own Dictation still opens, change macOS's dictation shortcut in System Settings › Keyboard › Dictation."
            }
            Self::KeepRecordings => {
                "Keep the audio of your dictations in History, so you can turn them into text again with another speech model"
            }
            Self::Appearance => "Use light or dark for the main window instead of the system's",
            Self::HideMenuBarIcon => {
                "Hide Hex's menu bar icon; shortcuts keep working, and opening Hex again shows Settings"
            }
            Self::StartInMenuBar => {
                "Open Hex's window only from the menu bar icon: a launch, from the Finder or at login, keeps the window closed even with the Dock icon shown. Setup and the first-run tour still open it (macOS)"
            }
            Self::GnomeClipboardRestore => {
                "Put the previous clipboard back after a paste on GNOME Wayland, through the XWayland clipboard while XWayland is running"
            }
            Self::TypedText => {
                "Run the focused app's Output steps on the text already typed in the focused field and replace it (typed_text_hotkey)"
            }
            Self::NotchIndicator => {
                "On a screen with a notch, the recording indicator grows out of the notch instead of sitting below the menu bar"
            }
            Self::GnomeMeetingCapsules => {
                "On GNOME, float the recording offer and the small recording indicator over your call, through XWayland while XWayland is running"
            }
            Self::AnnotatePointerScreen => {
                "On Wayland, a screen capture records the monitor the pointer is on, and each monitor keeps its own ScreenCast choice (Linux)"
            }
            Self::GnomeAnnotate => {
                "On GNOME, show Annotate's recording controls and drawing over your screen, through XWayland while XWayland is running; Esc can't stop drawing there, so use the pen button or let go of a held Annotate key"
            }
            Self::Capture => {
                "Turn on Capture: screenshots, OCR text copy, and screen recording with the unified capture bar and 30-second auto-close cards on macOS; screen recording on Windows and Linux (labs.capture)"
            }
            Self::CopyCaptureZip => {
                "A finished Annotate capture copies as one zip file, without the video or audio."
            }
            Self::AnnotateReplay => {
                "Save the last 15 seconds of your screen with hex capture replay or capture.replay_hotkey; macOS shows the screen-recording dot the whole time it's on (macOS 27+)"
            }
            Self::CapsLockDictation => {
                "Press Caps Lock to start and stop dictation; its light shows when Hex records and writes the text"
            }
            Self::OpenCodeInWsl => {
                "Use an OpenCode service running in your default WSL distribution for Modes rewriting and the Modes model picker; looking for it can start WSL"
            }
            Self::DropTranscribe => {
                "Drop a WAV, MP3, AAC, M4A, MP4, MOV, AIFF, CAF, FLAC, OGG, Opus, WebM, or MKV file on the Hex window to save its transcript as a text file next to it"
            }
            Self::KeepCancelledWords => {
                "Keep what you said in History, labeled Cancelled, when you cancel a dictation instead of discarding it (macOS)"
            }
            Self::ApiProcessing => {
                "Let apps using Hex's local API ask for text with Global mode's replacements, corrections, rewriting, and transformations applied"
            }
            Self::ApiTimestamps => {
                "Let apps using Hex's local API ask when each word or phrase starts and ends, as the speech model heard them"
            }
            Self::SpeakersOnly => {
                "Apply \"While dictating\" only when sound plays through speakers; headphones are left alone"
            }
            Self::PauseMenu => {
                "Add Pause Hex to the menu bar. While paused, Hex ignores its shortcuts so other apps get the keys"
            }
            Self::CalendarMenu => {
                "Show your next calendar meetings in the menu bar menu. Choosing one with a call link opens it; that click doesn't start a recording (macOS, with Meetings on and a calendar connected)"
            }
            Self::HideUnansweredInvites => {
                "Calendar invitations you were sent but haven't accepted, declined, or marked maybe no longer count as meetings: they leave the upcoming list, the menu bar, reminders, and call matching. Meetings you organize, ones you accepted or marked maybe, and ones whose calendar doesn't report an answer either way are unchanged (macOS, with Meetings on and a calendar connected)"
            }
            Self::MeetCalendarAccount => {
                "Join and Join & record on a reminder, and the menu bar's upcoming meetings, open a Google Meet call in the Google account of the event's calendar, so a browser signed in to several accounts picks the right one. It only chooses among accounts signed in to the same browser profile. When Hex can't tell the account's address, or for other call services, the link opens unchanged (macOS, with Meetings on and a calendar connected)"
            }
            Self::VoicePrompt => {
                "Say \"rewrite this\" and then what you want. Hex redoes the text with the mode's AI model."
            }
            Self::CursorContext => {
                "The mode's OpenCode rewrite uses the text around the cursor to spell names and terms right and fit where it pastes. That text goes to the mode's model, which may be a cloud provider; password fields are never read"
            }
            Self::YoloMode => {
                "Press Return after a dictation is pasted, so the message sends itself"
            }
            Self::CopyDictationAudio => {
                "History entries with a kept recording gain Copy audio, and the menu bar or tray gains Copy last dictation audio: one file on the clipboard, ready to attach. Needs Keep recordings, and copies the kept audio without storing any itself"
            }
            Self::StopPhrase => {
                "Say a phrase at the end of a hands-free dictation to finish it; the phrase never reaches the pasted text"
            }
            Self::HoldThroughKeys if cfg!(target_os = "windows") => {
                "If a shortcut is made only of Ctrl, Alt, Shift, or the Windows key, with no letter or number key, pressing another key or clicking after the first second no longer ends the dictation; let go to finish. Before that first second a chord still ends it, and a shortcut with a key is unchanged"
            }
            Self::HoldThroughKeys => {
                "If a shortcut is made only of Option, Command, Shift, Control, or Globe, with no letter or number key, pressing another key or clicking after the first second no longer ends the dictation; let go to finish. Before that first second a chord still ends it, and a shortcut with a key is unchanged"
            }
            Self::ModesEditor => {
                "Edit each mode's apps and websites, corrections, OpenCode rewrite (on or off, and its model), and transformations in a Modes pane; Output stays the read-only view"
            }
            Self::KeepLongDictations => {
                "When the OpenCode rewrite drops most of a dictation of 60 words or more, paste the corrected transcript instead; History says why. Words taken back with \"scratch that\" may go, and only modes using Hex's starting prompt are checked"
            }
            Self::SkipShortRewrites => {
                "Paste dictations shorter than a word count you choose for each mode in the Modes pane right away, with your corrections but without the OpenCode rewrite; longer dictations rewrite as before, and a mode left at Off always rewrites"
            }
            Self::VocabularyFiles => {
                "Import terms from a CSV file into the vocabulary sheet, merging them into the list, and export the list as a CSV file"
            }
            Self::ModeVocabulary => {
                "Local transcription of a shortcut dictation hears the vocabulary of the mode matching the app in front when you press, ahead of the shared list, in models that read vocabulary. A mode matched only by website is not seen at the press, so it adds none; the rewrite still uses its terms (Windows and Linux; macOS always does this)"
            }
            Self::VocabularyMenu => {
                "Add a Vocabulary submenu to the menu bar, right under Speech Model: add a term or open the Vocabulary sheet, with the last five saved terms listed (macOS)"
            }
            Self::AnnotateAgentTools => {
                "Adds hex annotate zoom, inspect, frames, and skill so coding agents can read a capture closely"
            }
            Self::AnnotateAgentInstall => {
                "Adds an Agents section to the Annotate pane: one checked row per coding agent writes the hex-annotate skill into its own skills folder, a row copies the npx skills add command, and on macOS the Command-line tool row links hex onto PATH (/opt/homebrew/bin, /usr/local/bin, else ~/.local/bin) without replacing a hex another program owns"
            }
            Self::AnnotateShortcutPastes => {
                "While a finished capture's capsule shows Paste (no suggestion, no sessions, or OpenCode not running) and no list is open, the Annotate shortcut pastes the capture into the app in front as clicking Paste does; the next press records, and a capsule with a suggestion still opens the search (macOS and Windows)"
            }
            Self::AnnotateLastSession => {
                "When you pick a session for a capture, Hex remembers it for that site, terminal folder, or app, and the next capture of the same one within a day lists that session first as a suggestion. Nothing is sent on its own, a saved rule still decides first, and Undo forgets the pick. The picks stay on this computer in Hex's data folder"
            }
            Self::AnnotateRepeatSend => {
                "After you pick a session for a capture, the next capture of the same site, terminal folder, or app within five minutes is sent to that session when the Undo countdown ends, marked Same as last. Each send keeps the run going for another five minutes. Undo takes the capture back and ends the run, and a saved rule still decides first. The picks stay on this computer in Hex's data folder"
            }
            Self::AnnotateArrowSuggestions => {
                "When a capture finishes and Hex has sessions to offer, the capsule opens with up to five of them, most likely first and the best one highlighted. Up and Down move the highlight, Return sends the capture there, Shift-Return also saves a rule, and Escape or a click elsewhere folds the list. While the list is open those keys go to Hex and not to the app in front; everything else you type still reaches the app (macOS)"
            }
            Self::Signature => {
                "Each normal dictation pastes with your signature on its own line at the end, and Paste Last and History keep the same text; not added to raw, printed, or API output"
            }
            Self::DictationStyle => {
                "Write each dictation as Polished, Casual, Notes, or Verbatim after the corrections and rewrite and before transformations; Dictate without processing, Voice Action, meetings, and the local API are left alone"
            }
            Self::HudHeight => {
                "Choose how high the dictation HUD sits above the Dock or the screen's bottom edge when its position is Bottom (labs.hud_bottom_gap, macOS)"
            }
            Self::IndicatorFollowsMouse => {
                "While a dictation records and processes, the recording indicator follows the mouse pointer: just below it, above it near the screen's bottom, kept inside the screen's visible area, with live text beside it; Hidden still hides it, and turning it off restores the Top or Bottom position (macOS)"
            }
            Self::VoiceIsolation => {
                "Open dictation's microphone through Apple's voice processing, so Control Center's Mic Mode can offer Voice Isolation and background noise is reduced (macOS; falls back to normal capture when voice processing won't start, and may lower other audio)"
            }
            Self::StopAnyCallRecording if !cfg!(target_os = "macos") => {
                "An offered or by-hand call recording stops on its own 30 s after its call app leaves the microphone, as Always record's Stop when the call ends does, which still governs Always record; a recording started by hand watches the one call app holding the microphone when it starts"
            }
            Self::StopAnyCallRecording => {
                "An offered, calendar, or by-hand call recording stops on its own 30 s after its call app leaves the microphone, as Always record's Stop when the call ends does, which still governs Always record; a recording started by hand watches the one call app holding the microphone when it starts"
            }
            Self::MeetingApiStatus => {
                "Let apps using Hex's local API read a recording meeting's microphone and system audio levels and when it started, and how much of the recording the final transcript has covered after you stop; no audio or transcript text is shared"
            }
            Self::ClipboardPhrase => {
                "Each time you say the phrase in a normal dictation (\"my clipboard\" by default, at least two words), Hex puts the clipboard's text there in double quotes after processing and before it pastes, and Paste Last and History keep the same text. An empty clipboard leaves the words as spoken; raw and API output are left alone"
            }
            Self::MeetingMicrophoneMute => {
                "Mute Hex's microphone while a meeting records, from the recording capsule, the Meetings pane, or the menu bar: the call's audio keeps recording and transcribing, and the microphone's packets stay in place as silence until you unmute (macOS)"
            }
            Self::MeetingImportCli => {
                "hex meetings import <file> hands a WAV, M4A, MP3, AIFF, or CAF file to the running Hex, which imports it exactly as Meetings › Import audio… does: transcribed locally with your speech model, then summarized and exported like any meeting. --title names the meeting, --started-at places it in the list (the file's creation time by default), and --json prints the new meeting's id. Off, only the Import audio… button imports (macOS)"
            }
            Self::MeetingPause => {
                "Pause a meeting recording from its capsule without ending it: until Resume, both the microphone and the call's audio stay in place as silence, so nothing said reaches the transcript, and the recording carries on as one meeting with one transcript (macOS)"
            }
            Self::MeetingAudioSource => {
                "Record one app or one output device in a meeting instead of all computer audio (labs.meeting_audio_source_choice); a chosen source that isn't playing records silence until it returns"
            }
            Self::MiddleMouseDictation => {
                "Hold the middle mouse button for half a second to start a hands-free dictation and long-press again to finish; the dictation shortcut can finish it too, and a long press finishes a hands-free dictation the shortcut started. Clicks still reach the app, and Escape cancels a hands-free dictation and stays out of the app (macOS)"
            }
            Self::RecordingShiftInk => {
                "With Screenshots on, holding Shift by itself during a screen recording draws short-lived ink wherever the pointer moves over the recorded area, as Annotate does, with no click needed. Releasing Shift ends the line, which fades shortly after. Shift with a click and drag and the Draw button work as before. Off, Shift ink needs a click and drag (macOS)"
            }
            Self::RememberRedaction => {
                "With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose there, for the next screenshot and after a restart (screenshots.redaction_style, screenshots.redaction_strength). It starts at Black Out until you choose another. Off, every screenshot starts at Black Out (macOS)"
            }
            Self::StepMarkers => {
                "With Capture on, the screenshot editor gains a Step marker tool (N): each click places the next number in a filled circle, dragging a marker moves it, and deleting one renumbers the rest. Markers use the color and size controls, and First number sets where they start (macOS)"
            }
            Self::CopyQrCodes => {
                "With Capture on, Copy text also looks for QR codes in the selected area. When it finds any, it copies what they contain, one per line, instead of the text around them; with none, it copies the text as before. Codes are read on this Mac, and links are never opened (macOS)"
            }
            Self::HideMeetingMenuBarTimer => {
                "Show only Hex's recording icon in the menu bar while a meeting records, without the elapsed time beside it; the menu still shows the elapsed time (macOS)"
            }
            Self::DictationMenu => {
                "Add Start Dictation to the menu bar, which reads Stop Dictation while a dictation records. It does what the dictation shortcut and hex dictation toggle do, into the app that was in front, with the same sounds and indicator (macOS)"
            }
            Self::LiquidGlassHud => {
                "Give the dictation HUD and Hex's other floating panels (the meeting capsules, Annotate's capsule and session list, the Paste Last picker, the screenshot card, and the voice remote echo) one smoked Liquid Glass shell with a hairline edge. The HUD appears at once when recording starts, and a hover control locks a held dictation hands-free and finishes it once locked; processing stays stock (macOS)"
            }
            Self::VoiceRemote => {
                "Run short standalone spoken commands such as \"scroll down\", \"scroll to bottom\", \"go to <session>\", and \"go back\" silently without touching the clipboard or moving the pointer, with a brief HUD echo (macOS, developer builds)"
            }
            Self::MeetingRadar => {
                "Mute a call's playback to your ears from the recording indicator while Hex keeps recording and transcribing, and show a quiet alert card when remote speakers mention your watched names or topics (labs.meeting_radar_terms, macOS, developer builds)"
            }
            Self::MeetingShortcut => {
                "Start a meeting recording when idle, or stop and transcribe the active one, with a keyboard shortcut (meetings.hotkey)"
            }
            Self::MeetAppSpeakerNames => {
                "With Speaker names on, a meeting recorded while Chrome, Edge or Brave holds the microphone reads the installed Google Meet app's own window (never a browser tab) through UI Automation every half second, and names remote speakers from who it marks as speaking, as Speaker names does for Slack huddles. Meet shows no account ids, so two remote people with the same name count as one. Off, no Meet window is read (Windows)"
            }
            Self::RiseAndFallSounds => {
                "General › Sounds lists Rise and fall: Soft tone's rising start, a stop falling from A4 to E4 an octave under Soft tone's, and Classic keys' cancel and error, with no done sound. Turning it on changes no sounds until you choose the set; off, a saved Rise and fall plays Classic keys and stays chosen for when it is back on"
            }
            Self::ClassicIndicator => {
                "Draw the dictation indicator as Hex's classic slim red recording bar, morphing into a small blue or violet orb while transcribing and processing; off, the dot indicator draws as usual"
            }
            Self::KeepBluetoothMicWarm => {
                "Keep a Bluetooth headset's microphone open between dictations on macOS so recording starts right away without profile switching; headset audio quality stays active while the microphone is open"
            }
            Self::BackupMicrophone => {
                "When the saved microphone opens but delivers only digital silence (a wireless receiver whose transmitter is off), that dictation records from the backup (labs.backup_microphone_device, System default by default) with no audio lost; every dictation checks the saved microphone again (macOS)"
            }
            Self::DictationMic => {
                "Let `hex dictation start --mic <name>` and `toggle --mic <name>` record that one dictation from a connected microphone, for a foot pedal or a script, without changing the saved microphone (macOS)"
            }
            Self::AirPodsDirectCapture => {
                "Capture dictation audio directly from connected AirPods over Bluetooth L2CAP/DoAP on Linux, keeping stereo A2DP playback active, preserving pre-press speech from AirPods hardware memory, and restoring stem media controls after release; off, zero background sockets or threads run (Linux)"
            }
            Self::AirpodsStereo => {
                "On macOS 26 or later, with supported AirPods that expose Stereo HFP, keep them in 48 kHz stereo while Hex uses their microphone to dictate instead of switching output to call-quality mono, and hold the microphone transport warm so recording starts sooner. Activation is capability-gated and also attempted while audio is playing. Hex verifies a settled 48 kHz link before opening the microphone; if the headset cannot provide it, Hex releases the upgrade and uses the default profile. macOS's orange microphone indicator shows while the warm transport is held. Output volume and balance carry across each switch, and Hex returns the AirPods to standard playback when dictation goes idle, on sleep, or on quit. With \"avoid Bluetooth microphone\" on (the default) it activates only when AirPods are the chosen or resolved microphone, for example with the lid closed. Spatial Audio is off while the lab is active, and squeezing a single stem acts as mute. Off, Hex behaves as before (macOS)"
            }
            Self::MeetingLifecycleEvents => {
                "For apps using Hex's local API: hex status and /control also name a transcribing meeting by its id (a recording or stopping one is always named), and GET /meetings/events?events=lifecycle also sends meeting.starting, meeting.started, meeting.stopping, meeting.transcribing, meeting.discarded, and meeting.failed beside meeting.finished. Only ids leave Hex, never a title, path, transcript, error, or audio. Off, status and the events stream are as before"
            }
            Self::MeetingTags => {
                "Add, change, or remove your own tags on any finished recording from its detail, older meetings included. Typing suggests tags you used before, and a tag that doesn't exist yet is added right there. The Recordings list gains a tag filter beside search, and search matches tags too. Tags are also written to the exported Markdown as YAML frontmatter (tags:), while Hex still owns the file or merges only that key into one you edited. Off, the pane and new exports are as before, and tags already saved stay in each recording"
            }
            Self::MeetingRetranscribe => {
                "Meetings › ⋯ › Transcribe again runs a meeting's saved audio through your speech model once more, in a language you pick, for a meeting recorded with the wrong language, or as the retry for a meeting whose transcription failed, which then gets its transcript and is marked finished. The model already loaded for dictation does the work between dictations, so dictation keeps priority. The transcript it replaces, with its summary and chapters, is kept as Previous until the meeting expires, and Restore previous transcript swaps them back. The new transcript rebuilds speaker names, clears the summary and chapters it no longer matches (a summary is written again when meetings are summarized automatically), and updates the exported Markdown unless you edited it. Only while the meeting's audio is still kept. Also hex meetings retranscribe. Off, meetings are transcribed once as before"
            }
            Self::HorizonTyping => {
                "In Omnissa Horizon's Mac client, type each dictation into the remote session one paced key at a time instead of pasting it, so it lands even where the deployment turns off clipboard redirection. Typing is slower than a paste, and a character your Mac's keyboard layout can't type may arrive differently in the session. Off, Horizon gets a clipboard paste as before (macOS)"
            }
            Self::HistoryActions => {
                "Compare a dictation with the transcript it started from, and copy an old dictation rewritten by one of your modes, without changing what History stored"
            }
            Self::VocabularySpellings => {
                "After a whole-clip run of a model that takes no vocabulary (Cohere Transcribe 2 and 2 Nano, GigaAM, SenseVoice, Granite CTC, or Apple Speech on a Mac), replace each Misheard as spelling in your Vocabulary with its term, matching whole words and ignoring case, as Whisper and Qwen3-ASR runs already do. These models take no prompt or term list, so a name without a Misheard as spelling still comes out as the model hears it, live text is left as heard, and Vocabulary boost Off turns the replacement off. Off, these models ignore the vocabulary as before"
            }
            Self::SoundAlikeVocabulary => {
                "After a whole-clip run of any model, write a Vocabulary term where the transcript spelled it another way: a name the model capitalized mid-sentence that is spelled the same once accents and interchangeable spellings are evened out (Zofie as Žofie, Stacy as Stacey), or in English sounds the same and is at most two letters away (Jeff as Geoff), and a compound such as OpenCode, TypeGPU or kubectl split into two or three words (hive mind as HiveMind, cube cuttle as kubectl). Words in URLs, paths and identifiers, words another term spells, and words two terms fit equally are left as heard. Text can't hear the audio, so a lowercase ordinary word is never changed. Vocabulary boost Off turns it off, and live text is left as heard"
            }
            Self::ShortcutPicksMode => {
                "Give each extra dictation shortcut its own mode, so its dictations use that mode's vocabulary, replacements, and rewrite instead of the ones matching the app in front"
            }
            Self::SpeakerVoiceNames => {
                "With Speaker names and Labs › Speaker diarization both on, Hex still tells voices apart after the call app named someone. When the lines the call app named in one voice are almost all the same person, that voice's other lines take their name instead of Them. A voice whose named lines disagree gets no name, other voices show as Speaker 1, Speaker 2, and so on, overlapping speech stays Them, and lines the call app named keep that name. Voices are matched in memory within one meeting and never saved. Off, a meeting where the call app named anyone is not split by voice (macOS and Windows)"
            }
            Self::SpeakerDiarization => {
                "Tell remote speakers apart by voice in any recorded call or imported audio as Speaker 1, Speaker 2, and so on, using local voice clustering on this device. Voices are matched strictly in memory within one meeting and discarded when done; no voiceprints are saved or reused. Named call-app speakers still take priority when available. Off, unattributed remote turns stay Them"
            }
            Self::OnlyMyLanguages => {
                "With Language on Auto, choose the languages you speak under General › Language, and dictations come out only in those. Whisper, Qwen3-ASR and Cohere Transcribe 2 guess among your languages alone and say which one they heard; a clip too short or unclear to tell keeps the language the model last heard. Parakeet v3, Nemotron 3.5, Granite and the other models that don't say which language they heard block alphabets none of your languages use instead, such as Cyrillic or Chinese characters when you speak English and Spanish; Latin letters, digits and punctuation are never blocked. The list is shared by every model, and each uses the languages it knows. Only dictation is limited: meetings, Annotate and transcribed files keep plain Auto. Also hex model use <model> --language en,es. Off, or with none of your languages on the model, Auto guesses among every language the model knows, as before"
            }
            Self::NewSettingsWindow => {
                "Draw every settings view in flat groups with headings on the rows' text edge, roomier iconless rows (with optional row icons), and compact flat shortcut keys. General is regrouped to follow a dictation: Shortcut, Microphone, Transcription, Spelling, While dictating, History, App, then Agents. Rows get plainer names and subtitles, the update channel becomes a Get Dev builds switch, and an optional shortcut's recorder has a ⌫ key that turns it off. The sidebar gets a Search field whose results replace its items until it's cleared (Command-F or Ctrl+F focuses it, Command-K or Ctrl+K still opens the search pop-up), taller items with plain outline icons, Labs last, and a quieter footer with a compact Restart to update button"
            }
            Self::MeetingExcludeDictation => {
                "While a meeting records, the microphone's packets go silent in place from the moment a dictation starts recording until its clip is submitted or cancelled, so dictated words stay out of the meeting's transcript; the call's audio keeps recording, the timeline stays aligned, and a microphone muted by hand stays muted after the dictation (macOS and Windows)"
            }
            Self::ToggleStopImmediately => {
                "In Toggle mode, the press that stops a dictation keeps the audio up to that press and starts transcribing at once, instead of listening a moment longer (up to 0.6 s while speech continues) for a last word. Text can appear sooner, but a press made while still speaking cuts off the end. Holding the shortcut under Tap or hold, Hold mode, the stop phrase, and meetings are unchanged (macOS)"
            }
            Self::Translate => "Translate your speech into another language.",
            Self::WindowsProxySignIn => {
                "When an HTTP proxy answers a model download, update check, or transformation fetch with 407 and offers Negotiate or NTLM, Hex signs in to that proxy as the signed-in Windows user (Kerberos or NTLM, as Windows chooses) and retries the CONNECT, like a browser or PowerShell's -ProxyUseDefaultCredentials. Only the proxy receives the sign-in, never the destination; nothing is stored or logged, and certificate checks are unchanged. A proxy URL with its own user name, an HTTPS proxy, and a proxy that doesn't ask are handled as before (Windows)"
            }
            Self::LocalOcr => {
                "Read text from the focused window screenshot with local OCR and add it as dictation context. On Linux this works on X11, Sway 1.12+ or compatible wlroots, and KDE; GNOME, Hyprland, Niri, and unknown desktops are unsupported. On macOS, this requires Screen Recording permission"
            }
            Self::KeyboardShortcuts => "List available shortcuts. Requires New settings window.",
            Self::RefinedNavigation => {
                "Underline rail in Labs, drill-in Settings, and anchored split dividers (developer builds)"
            }
            Self::RemoteDictation => {
                "Add a remote speech backend option in General: OpenCode Console, a Custom API, local OpenCode, or a remote OpenCode server (every OS). Choose separately under remote_transcription.use_for whether Dictation and Annotate use it; Meetings, live streams, and file transcription stay local. Turning the lab off returns Dictation and Annotate to local speech without erasing your saved backend choice or sign-in; turning it back on restores it"
            }
        }
    }
}
