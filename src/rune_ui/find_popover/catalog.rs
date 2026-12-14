//! The window's navigation registry. Entries contain public UI copy and a
//! stable row key, never a field's current value, action, or user text.
use super::*;
use crate::app_settings::RecordingAudioBehavior;
use crate::labs::Feature;

pub(super) fn entries(ui: &Ui) -> Vec<Entry> {
    let caps = ui.platform.caps;
    let mut all = Vec::new();
    let mut add = |pane: Pane, key, section: Option<&str>, title, about: &'static str| {
        all.push(Entry {
            link: Link::Setting(pane, key),
            title,
            about: about.into(),
            path: if let Some(section) = section {
                format!("{} › {}", pane.title(), section)
            } else {
                pane.title().into()
            },
        });
    };
    let g = Pane::General;
    if ui.records_shortcuts() {
        add(
            g,
            "dictation-shortcut",
            None,
            tr("Dictation shortcut"),
            tr("The keys you press to dictate"),
        );
        add(
            g,
            "shortcut-mode",
            None,
            tr("Shortcut mode"),
            tr("How the dictation shortcut starts and stops recording"),
        );
        if (ui.settings.shortcut_mode == crate::dictation::ShortcutMode::Toggle
            || ui.settings.cancel_in_any_mode())
            && !matches!(
                ui.shortcuts(),
                Some(crate::desktop::host::DesktopShortcuts::Portal(_))
            )
        {
            add(
                g,
                "cancel-shortcut",
                None,
                tr("Cancel"),
                tr("Discards the recording"),
            );
        }
        if Feature::SecondDictationShortcut.on(&ui.settings) {
            add(
                g,
                "second-dictation-shortcut",
                None,
                tr("Second dictation shortcut"),
                tr("Dictates like the shortcut above"),
            );
        }
        if Feature::ModelSwitchShortcut.on(&ui.settings) {
            add(
                g,
                "model-switch-shortcut",
                None,
                tr("Model switch shortcut"),
                tr("Swaps dictation to the other model, and back"),
            );
        }
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        if Feature::TerminalPasteShortcut.on(&ui.settings) {
            add(
                g,
                "terminal-paste-shortcut",
                None,
                tr("Terminal paste shortcut"),
                "",
            );
        }
        if platform_settings::picked_side(ui, ShortcutTarget::Dictation).is_some() {
            add(g, "dictation-side", None, tr("Shortcut side"), "");
        }
        add(
            g,
            "paste-last",
            Some(tr("Pasting")),
            tr("Paste last dictation"),
            tr("Shortcut to paste your last dictation again"),
        );
        add(
            Pane::Output,
            "raw-dictation",
            None,
            tr("Dictate without processing"),
            tr("Pastes your words as Hex heard them"),
        );
    }
    add(
        Pane::Output,
        "clean-up-what-i-say",
        None,
        tr("Clean up what I say"),
        tr("Removes ums and repeats, and writes numbers, emails, and links as text"),
    );
    add(g, "transcription-language", None, tr("Language"), "");
    if super::general::chinese::shown(ui) {
        add(
            g,
            "chinese-script",
            None,
            tr("Chinese script"),
            tr("Simplified or Traditional characters for Chinese dictation"),
        );
        add(
            Pane::Output,
            "cjk-spacing",
            None,
            tr("Space between Chinese and English"),
            tr("Adds a space between Chinese characters and English words or numbers"),
        );
    }
    if super::general::my_languages::shown(ui) {
        add(
            g,
            "auto-languages",
            None,
            tr("Your languages"),
            tr("Auto only picks from these"),
        );
    }
    add(g, "transcription", None, tr("Speech model"), "");
    add(g, "vocabulary", Some(tr("Dictation")), tr("Vocabulary"), "");
    add(g, "microphone", Some(tr("Audio")), tr("Microphone"), "");
    add(
        g,
        crate::rune_ui::agent_card::Prompt::ALL[0].key(),
        None,
        tr("Control with an agent"),
        tr("Copies a prompt for your agent"),
    );
    add(
        g,
        "microphone-mode",
        Some(tr("Audio")),
        tr("Turn off the mic when not dictating"),
        "",
    );
    if caps.launch_at_login && ui.platform.login_item.is_some() {
        add(
            g,
            "launch-at-login",
            Some(tr("Application")),
            tr("Launch at login"),
            "",
        );
    }
    add(
        g,
        "avoid-bluetooth-microphone",
        Some(tr("Audio")),
        if caps.os == platform::Os::Macos {
            tr("Use the Mac's microphone instead of Bluetooth")
        } else {
            tr("Use another microphone instead of Bluetooth")
        },
        tr("Keeps AirPods and other headsets out of call-quality audio"),
    );
    if caps.screen_vocabulary {
        add(
            g,
            "screen-vocabulary",
            Some(tr("Dictation")),
            tr("Words on screen"),
            tr("Names in the window you're dictating into help Hex spell them. Never saved"),
        );
    }
    if caps.learn_from_corrections {
        add(
            g,
            "learn-from-corrections",
            Some(tr("Dictation")),
            tr("Learn from corrections"),
            tr(
                "When you fix a name in text Hex just pasted, Hex adds the corrected spelling to Vocabulary",
            ),
        );
    }
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if caps.os != platform::Os::Macos {
        add(
            g,
            "speech-engine",
            Some(tr("Dictation")),
            tr("Speech engine"),
            "",
        );
    }
    add(
        g,
        "while-dictating",
        Some(tr("Audio")),
        tr("While dictating"),
        "",
    );
    if ui.settings.recording_audio_behavior == RecordingAudioBehavior::Duck {
        add(
            g,
            "recording-duck-volume",
            Some(tr("Audio")),
            tr("Lower to"),
            tr("Percent of the current output volume"),
        );
    }
    add(
        g,
        "indicator",
        Some(tr("Dictation")),
        tr("Recording indicator"),
        tr("Dictation HUD"),
    );
    if caps.terminal_paste {
        add(
            g,
            "terminal-paste",
            Some(tr("Pasting")),
            tr("Terminal paste"),
            tr("Paste with Ctrl+Shift+V so terminals accept it"),
        );
    }
    if caps.listener_control {
        add(
            g,
            "enable-on-launch",
            Some(tr("Application")),
            tr("Start listening when Hex opens"),
            tr("Enable on launch"),
        );
    }
    if caps.dock_icon {
        add(
            g,
            "dock-icon",
            Some(tr("Application")),
            tr("Show Dock icon"),
            "",
        );
    }
    add(
        g,
        "sound-set",
        Some(tr("Application")),
        tr("Sound volume"),
        "",
    );
    add(
        g,
        "sound-set",
        Some(tr("Application")),
        tr("Sounds"),
        tr("Preview the tones Hex plays when you dictate."),
    );
    add(
        g,
        "interface-language",
        Some(tr("Application")),
        tr("Interface language"),
        "",
    );
    if settings::updates_itself(ui) {
        add(
            g,
            "update-channel",
            Some(tr("Application")),
            tr("Update channel"),
            "",
        );
    }
    let history = Some(tr("History"));
    add(
        g,
        "history-retention-row",
        history,
        tr("History retention"),
        "",
    );
    if general::shows_keep_audio() {
        add(
            g,
            "history-keep-audio",
            history,
            tr("Keep recordings"),
            tr("Lets you transcribe a dictation again"),
        );
    }
    add(
        g,
        "history-clear-row",
        history,
        history::clear_labels(ui).0,
        "",
    );
    if ui.settings.labs.dictation_style {
        add(
            Pane::Output,
            "dictation-style-row",
            None,
            tr("Dictation style"),
            tr("After the rewrite"),
        );
    }
    if meetings::available(ui) && ui.settings.meetings.enabled {
        let m = Pane::Meetings;
        let section = Some(tr("Settings"));
        add(
            m,
            "meetings-enabled",
            section,
            tr("Meetings"),
            tr("Records your mic and call audio locally. No bots join your calls."),
        );
        add(m, "calls", section, tr("Calls"), tr("When a call starts"));
        add(
            m,
            "meeting-indicator",
            section,
            tr("Show recording indicator"),
            tr("Floating pill while a meeting records"),
        );
        if caps.os == platform::Os::Macos || !platform_settings::opencode_managed() {
            add(
                m,
                "meeting-summaries",
                section,
                tr("Summaries"),
                tr("After a meeting"),
            );
        }
        add(
            m,
            "meeting-retention",
            section,
            tr("Keep meetings"),
            tr("Retention"),
        );
        add(
            m,
            "meeting-audio-retention",
            section,
            tr("Keep audio"),
            tr("Retention"),
        );
        add(
            m,
            "meeting-folder",
            section,
            tr("Transcript folder"),
            tr("Finished meetings are saved here as Markdown"),
        );
        add(
            m,
            "meeting-descriptive-filenames",
            section,
            tr("Descriptive meeting file names"),
            tr("Rename exported Markdown to the meeting's title"),
        );
        add(
            m,
            "meeting-notes-file",
            section,
            tr("Separate notes file"),
            tr("Save notes in a separate file beside the transcript"),
        );
        if Feature::MeetingShortcut.on(&ui.settings) && ui.records_shortcuts() {
            add(
                m,
                "meeting-shortcut",
                section,
                tr("Meeting shortcut"),
                tr("Start or stop recording a meeting"),
            );
        }
        if Feature::MeetingAudioSource.on(&ui.settings) {
            add(m, "meeting-audio-source", section, tr("Computer audio"), "");
        }
        if caps.meeting_speaker_names {
            add(
                Pane::Meetings,
                "meeting-speaker-names",
                Some(tr("Settings")),
                tr("Speaker names"),
                tr(
                    "Read who is speaking from Slack huddles to name remote speakers in meeting transcripts",
                ),
            );
        }
        add(
            Pane::Meetings,
            "meeting-live-chapters",
            Some(tr("Settings")),
            tr("Live chapters"),
            tr("Split a meeting's text into chapters while it records"),
        );
    }
    #[cfg(hex_capture)]
    if Pane::Annotate.shown(ui)
        && ui.settings.capture.enabled
        && !crate::policy::Policy::current().locks(crate::policy::Lock::Annotate)
    {
        let a = Pane::Annotate;
        let section = Some(tr("Settings"));
        add(
            a,
            "capture-enabled",
            section,
            tr("Annotate"),
            tr("Record your screen, draw on it, and talk over it"),
        );
        if ui.records_shortcuts() {
            add(
                a,
                "capture-shortcut",
                section,
                tr("Shortcut"),
                tr("Hold while recording to draw"),
            );
        }
        add(
            a,
            "auto-send",
            section,
            tr("Auto-send rules"),
            tr("Send matching annotations automatically"),
        );
        add(a, "capture-retention", section, tr("Keep"), tr("Retention"));
        add(
            a,
            "capture-folder",
            section,
            tr("Folder"),
            tr("After an annotation"),
        );
        #[cfg(target_os = "macos")]
        {
            add(
                a,
                "capture-transcriber",
                section,
                tr("Transcriber"),
                tr("Dictation model"),
            );
            add(
                a,
                "capture-show-in-recordings",
                section,
                tr("Show Hex in screen recordings"),
                tr("Include the capsule, ink, and HUD"),
            );
            if Feature::AnnotateReplay.on_this_os() && Feature::AnnotateReplay.on(&ui.settings) {
                add(
                    a,
                    "capture-replay-shortcut",
                    section,
                    tr("Replay last 15 s"),
                    tr("Press to save. Hold to narrate."),
                );
            }
        }
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    if Pane::Screenshots.shown(ui) {
        let pane = Pane::Screenshots;
        for (key, label) in [
            ("screenshot-shortcut", "Screenshot"),
            ("screenshot-record-shortcut", "Record screen"),
            ("screenshot-text-shortcut", "Copy text"),
        ] {
            add(pane, key, Some(tr("Shortcuts")), tr(label), "");
        }
        for (key, label) in [
            ("screenshot-timer", "Timer delay"),
            ("screenshot-freeze-screen", "Freeze screen"),
        ] {
            add(pane, key, Some(tr("Capture")), tr(label), "");
        }
        let copy_only = ui.settings.screenshots.copy_only;
        add(
            pane,
            "screenshot-copy-only",
            Some(tr("After capture")),
            tr("Copy only"),
            if copy_only {
                tr("No file, History, or card")
            } else {
                ""
            },
        );
        if !copy_only {
            for (key, label) in [
                ("screenshot-folder", "Saves to"),
                ("screenshot-auto-close", "Auto-close screenshot cards"),
            ] {
                add(pane, key, Some(tr("After capture")), tr(label), "");
            }
        }
        add(
            pane,
            "screenshot-image-1x",
            Some(tr("Image")),
            tr("Scale Retina to 1x"),
            "",
        );
        add(
            pane,
            "screenshot-format",
            Some(tr("Image")),
            tr("Format"),
            "PNG, JPEG",
        );
        if ui.settings.screenshots.format == crate::app_settings::ScreenshotFormat::Jpeg {
            add(
                pane,
                "screenshot-jpeg-quality",
                Some(tr("Image")),
                tr("Quality"),
                "JPEG",
            );
        }
        for (key, label) in [
            ("screenshot-window-background", "Background"),
            ("screenshot-window-padding", "Padding"),
            ("screenshot-window-shadow", "Window shadow"),
        ] {
            add(pane, key, Some(tr("Window screenshots")), tr(label), "");
        }
        if ui.settings.capture_on() {
            for (key, label) in [
                ("scale-to-1x", "Scale Retina to 1x"),
                ("max-resolution", "Max resolution"),
                ("frame-rate", "Frame rate"),
                ("codec", "Codec"),
                ("quality", "Quality"),
            ] {
                add(pane, key, Some(tr("Recording")), tr(label), "");
            }
        }
    }
    // Labs › New settings layout: General's rows by the lab's names and
    // groups, so a result reads as the row it lands on.
    if general::rows_v2(ui) {
        for entry in &mut all {
            let Link::Setting(Pane::General, key) = entry.link else {
                continue;
            };
            if let Some((key, title, about)) = general::search_copy(ui, key, entry.title) {
                entry.link = Link::Setting(Pane::General, key);
                entry.title = title.unwrap_or(entry.title);
                if let Some(about) = about {
                    entry.about = about.into();
                }
            }
            entry.path = format!("{} › {}", Pane::General.title(), general::search_group(key));
        }
    }
    all.extend(
        labs::search_entries(ui).map(|(lab, title, about, group)| Entry {
            link: Link::Lab(lab),
            title,
            about,
            path: format!("{} › {}", tr("Labs"), group),
        }),
    );
    all
}
