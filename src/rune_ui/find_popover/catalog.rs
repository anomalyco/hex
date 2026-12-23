//! The window's navigation registry. Entries contain public UI copy and a
//! stable row key, never a field's current value, action, or user text.
//! `scripts/check find_popover` fails when a settings row the window draws
//! has no entry here, or when its entry's title or section drifts.
use super::*;
use crate::app_settings::{MeetingSummaries, RecordingAudioBehavior};
use crate::calendar::CalendarAccess;
use crate::labs::Feature;

/// A feature that is off: its rows still show up, say so, and lead to its
/// setup screen, onto the row there when the setup screen has one.
#[derive(Clone, Copy)]
struct Off {
    note: &'static str,
    turn_on: &'static str,
    setup_row: fn(&str) -> Option<&'static str>,
}

#[derive(Default)]
struct Catalog {
    all: Vec<Entry>,
    off: Option<Off>,
}

impl Catalog {
    fn add(
        &mut self,
        pane: Pane,
        key: &'static str,
        section: Option<&'static str>,
        title: Words,
    ) -> &mut Entry {
        let (key, off) = match self.off {
            Some(off) => ((off.setup_row)(key).unwrap_or(off.turn_on), Some(off.note)),
            None => (key, None),
        };
        self.all.push(Entry {
            link: Link::Setting(pane, key),
            title: title.shown,
            english: title.english,
            keywords: "",
            about: Cow::Borrowed(""),
            section,
            off,
        });
        self.all.last_mut().expect("an entry was just added")
    }

    fn pane(&mut self, pane: Pane, keywords: &'static str) {
        self.all.push(Entry {
            link: Link::Pane(pane),
            title: pane.title(),
            english: pane.english(),
            keywords,
            about: Cow::Borrowed(""),
            section: None,
            off: None,
        });
    }
}

/// A title that is already translated, with no English source to add.
fn shown(title: &'static str) -> Words {
    Words {
        shown: title,
        english: "",
    }
}

pub(super) fn entries(ui: &Ui) -> Vec<Entry> {
    let mut c = Catalog::default();
    general(ui, &mut c);
    output(ui, &mut c);
    modes(ui, &mut c);
    meetings(ui, &mut c);
    #[cfg(hex_capture)]
    capture(ui, &mut c);
    if Pane::VoiceFilter.shown(ui) {
        let key = if ui.platform.caps.hex_microphone {
            "hex-mic-driver"
        } else {
            "hex-mic-source"
        };
        c.add(Pane::VoiceFilter, key, None, tr_both("Hex Microphone"))
            .keywords("virtual microphone driver voice filter effect call");
    }
    for pane in labs::main_panes(ui) {
        c.pane(
            pane,
            match pane {
                Pane::General => "settings preferences",
                Pane::Output => "processing cleanup rewrite format",
                Pane::History => "dictations transcripts past previous",
                Pane::Meetings => "calls recordings transcripts notes",
                Pane::Modes => "apps prompts",
                #[cfg(hex_capture)]
                Pane::Capture => "capture screenshots recordings annotate screen video",
                _ => "",
            },
        );
    }
    c.pane(Pane::WhatsNew, "changelog release notes updates new");
    // Labs › New settings window: General's rows by the lab's names and
    // groups, so a result reads as the row it lands on. The old title stays
    // as the English words it's found by.
    if general::rows_v2(ui) {
        for entry in &mut c.all {
            let Link::Setting(Pane::General, key) = entry.link else {
                continue;
            };
            if entry.off.is_some() {
                continue;
            }
            if let Some((key, title, about)) = general::search_copy(ui, key, entry.title) {
                entry.link = Link::Setting(Pane::General, key);
                entry.title = title.unwrap_or(entry.title);
                if let Some(about) = about {
                    entry.about = about.into();
                }
            }
            if let Link::Setting(_, key) = entry.link {
                entry.section = Some(general::search_group(key));
            }
        }
    }
    c.all.extend(labs::search_entries(ui).map(Entry::from));
    // With the dev pane off, the shortcuts lead to its Lab switch.
    #[cfg(all(target_os = "macos", hex_capture))]
    if crate::dev_build::is_dev_build()
        && !ui.settings.labs.screenshots
        && let Some(entry) = c
            .all
            .iter_mut()
            .find(|entry| entry.link == Link::Lab(labs::Lab::Feature(Feature::Screenshots)))
    {
        entry.about = format!(
            "{} open capture toolbar capture area region selection {} {}",
            entry.about,
            tr("Open capture toolbar"),
            tr("Capture area")
        )
        .into();
    }
    c.all
}

/// Match the live keycaps only in sidebar search. Keep bindings out of the
/// popover's cached index and preserve the pane's task order.
pub(super) fn shortcut_hits(ui: &Ui, query: &str) -> Vec<Entry> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let mut c = Catalog::default();
    for entry in shortcuts::entries(ui) {
        if shortcuts::matches(&entry, query) {
            c.add(
                Pane::Shortcuts,
                entry.id,
                Some(tr(entry.group)),
                tr_both(entry.action),
            );
        }
    }
    c.all
}

fn general(ui: &Ui, c: &mut Catalog) {
    let caps = ui.platform.caps;
    let g = Pane::General;
    if let Some(warnings) = platform_settings::permission_rows(ui) {
        for (key, name) in warnings {
            c.add(g, key, Some(tr("Permissions needed")), shown(name))
                .keywords("permission access allow privacy grant");
        }
    }
    if !ui.records_shortcuts() {
        let commands = Some(tr("Desktop shortcuts"));
        c.add(g, "hold", commands, tr_both("Hold to dictate"))
            .keywords("shortcut hotkey keybind command start stop");
        c.add(g, "toggle", commands, tr_both("Toggle dictation"))
            .keywords("shortcut hotkey keybind command");
        c.add(g, "paste-last", commands, tr_both("Paste last dictation"))
            .keywords("shortcut hotkey keybind command repaste again");
        c.add(
            g,
            "raw-dictation",
            commands,
            tr_both("Dictate without processing"),
        )
        .keywords("shortcut hotkey keybind command raw plain");
        #[cfg(hex_capture)]
        if ui.platform.scrawl.is_some() && ui.settings.capture.enabled {
            c.add(g, "annotate", commands, tr_both("Annotate"))
                .keywords("annotate shortcut hotkey keybind command capture screen");
        }
    }
    if ui.records_shortcuts() {
        c.add(g, "dictation-shortcut", None, tr_both("Dictation shortcut"))
            .about(tr("The keys you press to dictate"))
            .keywords("hotkey keybind keys record trigger");
        if platform_settings::picked_side(ui, ShortcutTarget::Dictation).is_some() {
            c.add(g, "dictation-side", None, tr_both("Shortcut side"))
                .keywords("left right modifier hotkey");
        }
        c.add(g, "shortcut-mode", None, tr_both("Shortcut mode"))
            .about(tr("How the dictation shortcut starts and stops recording"))
            .keywords("hold toggle double tap push to talk hotkey");
        if ui.settings.shortcut_mode == crate::dictation::ShortcutMode::Toggle
            || ui.settings.cancel_in_any_mode()
        {
            c.add(g, "cancel-shortcut", None, tr_both("Cancel"))
                .about(tr("Discards the recording"))
                .keywords("escape abort discard stop shortcut hotkey");
        }
        if Feature::SecondDictationShortcut.on(&ui.settings) {
            c.add(
                g,
                "second-dictation-shortcut",
                None,
                tr_both("Second dictation shortcut"),
            )
            .about(tr("Dictates like the shortcut above"))
            .keywords("hotkey keybind another extra");
        }
        if Feature::ModelSwitchShortcut.on(&ui.settings) {
            c.add(
                g,
                "model-switch-shortcut",
                None,
                tr_both("Model switch shortcut"),
            )
            .about(tr("Swaps dictation to the other model, and back"))
            .keywords("hotkey keybind speech model swap");
            c.add(g, "model-switch-other", None, tr_both("Other model"))
                .about(tr("The model and language the shortcut switches to"))
                .keywords("other model language switch swap");
        }
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        if Feature::TerminalPasteShortcut.on(&ui.settings) {
            c.add(
                g,
                "terminal-paste-shortcut",
                None,
                tr_both("Terminal paste shortcut"),
            )
            .keywords("hotkey keybind ctrl shift v console");
        }
        // Linux lists Annotate's shortcut beside dictation's.
        #[cfg(all(target_os = "linux", hex_capture))]
        if ui.platform.scrawl.is_some() && ui.settings.capture.enabled {
            c.add(g, "annotate-shortcut", None, tr_both("Annotate"))
                .keywords("annotate shortcut hotkey keybind capture screen f9");
        }
        let pasting = Some(tr("Pasting"));
        c.add(g, "paste-last", pasting, tr_both("Paste last dictation"))
            .about(tr("Shortcut to paste your last dictation again"))
            .keywords("repaste again previous hotkey keybind");
        c.add(
            Pane::Output,
            "raw-dictation",
            Some(tr("Without processing")),
            tr_both("Dictate without processing"),
        )
        .about(tr("Pastes your words as Hex heard them"))
        .keywords("raw plain verbatim hotkey keybind skip");
    }
    c.add(g, "transcription-language", None, tr_both("Language"))
        .keywords("spoken dictation transcription locale auto detect");
    if general::chinese::shown(ui) {
        c.add(g, "chinese-script", None, tr_both("Chinese script"))
            .about(tr(
                "Simplified or Traditional characters for Chinese dictation",
            ))
            .keywords("mandarin simplified traditional characters hanzi");
    }
    if general::my_languages::shown(ui) {
        c.add(g, "auto-languages", None, tr_both("Your languages"))
            .about(tr("Auto only picks from these"))
            .keywords("auto detect spoken languages limit");
    }
    c.add(g, "transcription", None, tr_both("Speech model"))
        .keywords("model whisper parakeet transcription engine download remote dictation console custom api opencode opencode remote remote opencode");
    if crate::app_settings::remote_dictation_available(&ui.settings) {
        let remote = &ui.settings.remote_transcription;
        c.add(g, "remote-dictation-row", None, tr_both("Remote dictation"))
            .keywords(
                "remote speech backend console custom api opencode remote opencode readiness",
            );
        let use_section = Some(tr("Use remote for"));
        let ready = crate::rune_ui::picker::remote::readiness(ui).is_ready();
        let any_on = remote.use_for.dictation || remote.use_for.annotate;
        if ready || any_on {
            c.add(g, "remote-use-dictation", use_section, tr_both("Dictation"))
                .about(tr(
                    "Use this remote model for dictation. Turn off to use your local model.",
                ))
                .keywords("remote dictation use route");
            if crate::rune_ui::picker::remote::show_annotate_toggle(ui) {
                c.add(g, "remote-use-annotate", use_section, tr_both("Annotate"))
                    .about(tr(
                        "Use this remote model for Annotate voice notes. Turn off to use your local model.",
                    ))
                    .keywords("remote annotate use route");
            }
            if remote.use_for.dictation
                && matches!(
                    crate::rune_ui::picker::remote::effective_caps(ui),
                    Some((_, true))
                )
                && ui.platform.caps.remote_screenshot
            {
                c.add(g, "remote-include-screenshot", use_section, tr_both("Screenshot"))
                    .about(tr("Use a window screenshot as context for better accuracy"))
                    .keywords("remote console custom api opencode opencode remote remote opencode context screenshot window image");
            }
        }
    }
    c.add(
        g,
        crate::rune_ui::agent_card::Prompt::ALL[0].key(),
        Some(tr("Control with an agent")),
        tr_both("Control with an agent"),
    )
    .about(tr("Copies a prompt for your agent"))
    .keywords("ai agent opencode claude codex skill prompt setup sheet");
    let audio = Some(tr("Audio"));
    c.add(g, "microphone", audio, tr_both("Microphone"))
        .keywords("mic input device audio source headset");
    c.add(
        g,
        "microphone-mode",
        audio,
        tr_both("Turn off the mic when not dictating"),
    )
    .keywords("mic release idle privacy orange dot keep open");
    c.add(
        g,
        "avoid-bluetooth-microphone",
        audio,
        if caps.os == platform::Os::Macos {
            tr_both("Use the Mac's microphone instead of Bluetooth")
        } else {
            tr_both("Use another microphone instead of Bluetooth")
        },
    )
    .about(tr(
        "Keeps AirPods and other headsets out of call-quality audio",
    ))
    .keywords("mic airpods headset bluetooth quality");
    c.add(g, "while-dictating", audio, tr_both("While dictating"))
        .keywords("pause media music mute duck lower volume audio playback");
    if ui.settings.recording_audio_behavior == RecordingAudioBehavior::Duck {
        c.add(g, "recording-duck-volume", audio, tr_both("Lower to"))
            .about(tr("Percent of the current output volume"))
            .keywords("duck volume quieter music");
    }
    if caps.os == platform::Os::Macos && ui.settings.pause_browser_media {
        c.add(
            g,
            "pause-browser-audio",
            audio,
            tr_both("Screen & System Audio Recording"),
        )
        .about(tr("Lets Hex hear whether a tab is playing"))
        .keywords("permission browser tab pause media system audio");
    }
    let dictation = Some(tr("Dictation"));
    c.add(g, "vocabulary", dictation, tr_both("Vocabulary"))
        .keywords("words names spelling dictionary custom terms replacements");
    if caps.keyboard_model_switching && ui.settings.keyboard_model_switching.enabled {
        c.add(
            g,
            "input-sources",
            dictation,
            tr_both("Switch model with keyboard language"),
        )
        .keywords("input source keyboard layout language model");
    }
    if caps.screen_vocabulary {
        c.add(
            g,
            "screen-vocabulary",
            dictation,
            tr_both("Words on screen"),
        )
        .about(tr(
            "Names in the window you're dictating into help Hex spell them. Never saved",
        ))
        .keywords("context names spelling window screen vocabulary");
    }
    if caps.learn_from_corrections {
        c.add(g, "learn-from-corrections", dictation, tr_both("Learn from corrections"))
            .about(tr("When you fix a name in text Hex just pasted, Hex adds the corrected spelling to Vocabulary"))
            .keywords("fix spelling vocabulary auto learn");
    }
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if caps.os != platform::Os::Macos {
        c.add(g, "speech-engine", dictation, tr_both("Speech engine"))
            .keywords("gpu cpu vulkan cuda acceleration backend");
    }
    c.add(g, "indicator", dictation, tr_both("Recording indicator"))
        .about(tr("Dictation HUD"))
        .keywords("hud overlay pill waveform position bottom top");
    if caps.terminal_paste {
        c.add(
            g,
            "terminal-paste",
            Some(tr("Pasting")),
            tr_both("Terminal paste"),
        )
        .about(tr("Paste with Ctrl+Shift+V so terminals accept it"))
        .keywords("terminal console ctrl shift v");
    }
    let history = Some(tr("History"));
    c.add(g, "history-retention-row", history, tr_both("Retention"))
        .keywords("history retention keep delete days forever how long dictations");
    if general::shows_keep_audio() {
        c.add(g, "history-keep-audio", history, tr_both("Keep recordings"))
            .about(tr("Lets you transcribe a dictation again"))
            .keywords("keep audio recordings save retranscribe");
    }
    c.add(
        g,
        "history-clear-row",
        history,
        shown(history::clear_labels(ui).0),
    )
    .keywords("clear delete erase remove history dictations wipe");
    let application = Some(tr("Application"));
    if caps.listener_control {
        c.add(
            g,
            "enable-on-launch",
            application,
            tr_both("Start listening when Hex opens"),
        )
        .about(tr("Enable on launch"))
        .keywords("startup launch listen enable");
    }
    if caps.launch_at_login {
        c.add(
            g,
            "launch-at-login",
            application,
            tr_both("Launch at login"),
        )
        .keywords("startup boot open automatically login item");
    }
    if caps.dock_icon {
        c.add(g, "dock-icon", application, tr_both("Show Dock icon"))
            .keywords("dock menu bar app icon hide");
    }
    c.add(g, "sound-set", application, tr_both("Sounds"))
        .about(tr("Preview the tones Hex plays when you dictate."))
        .keywords("sound volume tones beeps audio feedback chime");
    c.add(
        g,
        "interface-language",
        application,
        tr_both("Interface language"),
    )
    .keywords("ui language translation locale display");
    if settings::updates_itself(ui) {
        c.add(g, "update-channel", application, tr_both("Update channel"))
            .keywords("stable beta dev updates version release");
    }
}

fn output(ui: &Ui, c: &mut Catalog) {
    let o = Pane::Output;
    c.add(
        o,
        "clean-up-what-i-say",
        Some(tr("Cleanup")),
        tr_both("Clean up what I say"),
    )
    .about(tr(
        "Removes ums and repeats, and writes numbers, emails, and links as text",
    ))
    .keywords("filler words ums cleanup format numbers emails");
    if general::chinese::shown(ui) {
        c.add(
            o,
            "cjk-spacing",
            None,
            tr_both("Space between Chinese and English"),
        )
        .about(tr(
            "Adds a space between Chinese characters and English words or numbers",
        ))
        .keywords("cjk spacing chinese english mixed");
    }
    if ui.settings.labs.dictation_style {
        c.add(
            o,
            "dictation-style-row",
            Some(tr("Dictation style")),
            tr_both("Style"),
        )
        .about(tr("After the rewrite"))
        .keywords("dictation style tone casual formal rewrite");
    }
    #[cfg(target_os = "linux")]
    if ui.settings.labs.typed_text {
        c.add(
            o,
            "typed-text",
            Some(tr("Typed text")),
            tr_both("Transform typed text"),
        )
        .about(tr("Replaces what you typed where it is"))
        .keywords("typed text transform shortcut hotkey keybind rewrite selection");
    }
}

/// Dev's Modes pane (Labs › Modes editor): its settings rows.
fn modes(ui: &Ui, c: &mut Catalog) {
    if !Pane::Modes.shown(ui) {
        return;
    }
    let m = Pane::Modes;
    c.add(m, "global", None, tr_both("Global"))
        .about(tr("Used unless a more specific mode matches."))
        .keywords("modes global default fallback app application");
    c.add(
        m,
        "processing-enabled",
        Some(tr("Processing")),
        tr_both("Rewrite with OpenCode"),
    )
    .about(tr("Sends the transcript to your OpenCode model"))
    .keywords("modes processing rewrite opencode post processing");
}

/// Meetings › Settings, or the setup screen's rows while Meetings is off.
fn meetings(ui: &Ui, c: &mut Catalog) {
    if !Pane::Meetings.shown(ui) {
        return;
    }
    let on = meetings::available(ui) && ui.settings.meetings.enabled;
    let caps = ui.platform.caps;
    let m = Pane::Meetings;
    c.off = if on {
        None
    } else if meetings::setup_shown(ui) {
        Some(Off {
            note: tr("Meetings is off"),
            turn_on: "meetings-turn-on",
            setup_row: |key| match key {
                "calls" => Some("setup-call-start"),
                "meeting-system-audio" => Some("setup-system-audio"),
                "calendar-connect" => Some("setup-calendar"),
                "calendar-remind" => Some("setup-calendar-remind"),
                _ => None,
            },
        })
    } else {
        // Developer builds keep Meetings › Settings while it is off: its
        // switch turns it on.
        Some(Off {
            note: tr("Meetings is off"),
            turn_on: "meetings-enabled",
            setup_row: |_| None,
        })
    };
    let calls = Some(tr("When a call starts"));
    let recording = Some(tr("Recording"));
    let after = Some(tr("After a meeting"));
    let export = Some(tr("Export"));
    c.add(m, "meetings-enabled", None, tr_both("Meetings"))
        .about(tr(
            "Records your mic and call audio locally. No bots join your calls.",
        ))
        .keywords("turn on enable meetings record calls transcribe");
    if caps.permissions {
        let permitted = ui.platform.system_audio
            && !ui
                .platform
                .asked(crate::desktop::onboarding::PermissionKind::SystemAudio);
        let section = if permitted && on { recording } else { None };
        c.add(
            m,
            "meeting-system-audio",
            section,
            tr_both("Screen & System Audio Recording"),
        )
        .keywords("system audio permission participants call audio hear others");
    }
    c.add(m, "calls", calls, tr_both("Calls"))
        .about(tr("When a call starts"))
        .keywords("zoom meet teams slack call start automatic record ask");
    if caps.calendar {
        let view = &ui.platform.calendar;
        let calendar = &ui.settings.meetings.calendar;
        if !on {
            c.add(m, "calendar-connect", None, tr_both("Calendar"))
                .keywords("calendar connect events meeting names attendees");
            if calendar.connected && view.access == CalendarAccess::FullAccess {
                c.add(
                    m,
                    "calendar-remind",
                    None,
                    tr_both("Remind me before meetings"),
                )
                .keywords("calendar reminder notification alert upcoming");
            }
        } else if view.access.blocked() {
            c.add(
                m,
                "calendar-blocked",
                calls,
                tr_both("Calendar access is off"),
            )
            .keywords("calendar permission privacy access");
        } else if !calendar.connected || view.access != CalendarAccess::FullAccess {
            c.add(m, "calendar-connect", calls, tr_both("Calendar"))
                .keywords("calendar connect events meeting names attendees");
        } else {
            c.add(
                m,
                "calendar-remind",
                calls,
                tr_both("Remind me before meetings"),
            )
            .keywords("calendar reminder notification alert upcoming");
            if calendar.remind {
                c.add(m, "calendar-lead", calls, tr_both("Remind me"))
                    .keywords("calendar reminder minutes before lead time");
            }
            c.add(m, "calendar-calendars", calls, tr_both("Calendars"))
                .keywords("calendar accounts which calendars include");
        }
    }
    if Feature::MeetingAudioSource.on(&ui.settings) {
        c.add(
            m,
            "meeting-audio-source",
            recording,
            tr_both("Computer audio"),
        )
        .keywords("system audio source capture");
    }
    c.add(
        m,
        "meeting-indicator",
        recording,
        tr_both("Show recording indicator"),
    )
    .about(tr("Floating pill while a meeting records"))
    .keywords("pill hud overlay floating recording");
    if caps.meeting_speaker_names {
        c.add(m, "meeting-speaker-names", recording, tr_both("Speaker names"))
            .about(tr("Read who is speaking from Slack huddles to name remote speakers in meeting transcripts"))
            .keywords("speakers names diarization who slack huddle");
    }
    c.add(
        m,
        "meeting-live-chapters",
        recording,
        tr_both("Live chapters"),
    )
    .about(tr("Split a meeting's text into chapters while it records"))
    .keywords("chapters sections topics live");
    if Feature::MeetingShortcut.on(&ui.settings) && ui.records_shortcuts() {
        c.add(m, "meeting-shortcut", None, tr_both("Shortcut"))
            .about(tr("Start or stop recording a meeting"))
            .keywords("meeting shortcut hotkey keybind record");
    }
    if caps.os == platform::Os::Macos || !platform_settings::opencode_managed() {
        c.add(m, "meeting-summaries", after, tr_both("Summaries"))
            .about(tr("After a meeting"))
            .keywords("summary notes ai opencode apple intelligence titles");
    }
    if on
        && ui.settings.meetings.summaries == MeetingSummaries::OpenCode
        && !platform_settings::opencode_managed()
    {
        c.add(m, "meeting-summary-model", after, tr_both("Model"))
            .keywords("summary model opencode ai llm");
    }
    c.add(m, "meeting-retention", after, tr_both("Keep meetings"))
        .about(tr("Retention"))
        .keywords("retention delete days trash how long");
    c.add(m, "meeting-audio-retention", after, tr_both("Keep audio"))
        .about(tr("Retention"))
        .keywords("retention audio recordings delete trash");
    c.add(m, "meeting-folder", export, tr_both("Transcript folder"))
        .about(tr("Finished meetings are saved here as Markdown"))
        .keywords("folder directory location markdown export save obsidian");
    c.add(
        m,
        "meeting-descriptive-filenames",
        export,
        tr_both("Descriptive meeting file names"),
    )
    .about(tr("Rename exported Markdown to the meeting's title"))
    .keywords("file names rename title markdown");
    c.add(
        m,
        "meeting-notes-file",
        export,
        tr_both("Separate notes file"),
    )
    .about(tr("Save notes in a separate file beside the transcript"))
    .keywords("notes file markdown separate");
    c.off = None;
}

/// Capture's settings: screenshots, recording, and Annotate in one pane.
#[cfg(hex_capture)]
fn capture(ui: &Ui, c: &mut Catalog) {
    if !Pane::Capture.shown(ui) {
        return;
    }
    let a = Pane::Capture;
    let s = &ui.settings.screenshots;
    let rec_on = ui.settings.screen_recording_on();
    let dev = crate::dev_build::is_dev_build();
    c.off = crate::rune_ui::capture::setup_shown(ui).then(|| Off {
        note: tr("Annotate is off"),
        turn_on: "capture-turn-on",
        setup_row: |key| (key == "capture-shortcut").then_some("capture-shortcut"),
    });

    #[cfg(target_os = "macos")]
    if ui.settings.capture.enabled {
        if ui
            .platform
            .scrawl
            .as_ref()
            .is_some_and(|view| view.screen_needs_restart || !view.screen_recording)
        {
            c.add(a, "screen-recording", None, tr_both("Screen Recording"))
                .keywords("permission screen capture privacy allow");
        }
    } else if ui.settings.labs.screenshots || rec_on {
        c.add(
            a,
            "capture-screen-recording",
            None,
            tr_both("Screen Recording"),
        )
        .keywords("permission screen capture privacy allow");
    }

    let shortcuts = Some(tr("Shortcuts"));
    #[cfg(target_os = "macos")]
    if ui.settings.labs.screenshots {
        c.add(
            a,
            "screenshot-shortcut",
            shortcuts,
            tr_both("Open capture toolbar"),
        )
        .keywords("screenshot capture hotkey keybind screen");
    }
    if rec_on && ui.records_shortcuts() {
        c.add(
            a,
            "screenshot-record-shortcut",
            shortcuts,
            tr_both("Record screen"),
        )
        .keywords("recording screen movie video hotkey keybind");
    }
    if ui.settings.capture.enabled {
        if ui.records_shortcuts() {
            c.add(a, "capture-shortcut", shortcuts, tr_both("Annotate"))
                .about(tr("Hold while recording to draw"))
                .keywords("annotate hotkey keybind capture");
        } else {
            c.add(a, "capture-command", shortcuts, tr_both("Annotate"))
                .about(tr("Start and stop an annotation"))
                .keywords("annotate shortcut hotkey keybind command desktop");
        }
    } else if crate::rune_ui::capture::setup_shown(ui) && ui.records_shortcuts() {
        c.add(a, "capture-shortcut", shortcuts, tr_both("Shortcut"))
            .keywords("annotate hotkey keybind capture");
    }
    #[cfg(target_os = "macos")]
    if ui.settings.labs.screenshots && dev {
        c.add(
            a,
            "screenshot-text-shortcut",
            shortcuts,
            tr_both("Copy text"),
        )
        .about(tr("Select an area to copy its text"))
        .keywords("ocr copy text select area screen hotkey keybind");
        c.add(
            a,
            "screenshot-area-shortcut",
            shortcuts,
            tr_both("Capture area"),
        )
        .keywords("region selection partial screenshot hotkey keybind");
        c.add(
            a,
            "screenshot-window-shortcut",
            shortcuts,
            tr_both("Capture window"),
        )
        .keywords("window screenshot hotkey keybind");
        c.add(
            a,
            "screenshot-screen-shortcut",
            shortcuts,
            tr_both("Capture full screen"),
        )
        .keywords("display screenshot monitor hotkey keybind");
        c.add(
            a,
            "screenshot-history-shortcut",
            shortcuts,
            tr_both("Show screenshot history"),
        )
        .keywords("archive overlay hotkey keybind");
        c.add(
            a,
            "macos-screenshot-shortcuts",
            shortcuts,
            tr_both("Use macOS screenshot shortcuts"),
        )
        .keywords("system shortcuts macos replace restore");
    }
    #[cfg(target_os = "macos")]
    if ui.settings.capture.enabled
        && Feature::AnnotateReplay.on_this_os()
        && Feature::AnnotateReplay.on(&ui.settings)
    {
        c.add(
            a,
            "capture-replay-shortcut",
            shortcuts,
            tr_both("Replay last 15 s"),
        )
        .about(tr("Press to save. Hold to narrate."))
        .keywords("replay buffer hotkey keybind seconds");
    }

    #[cfg(target_os = "macos")]
    if ui.settings.labs.screenshots && dev {
        let section = Some(tr("Screenshots"));
        c.add(a, "screenshot-format", section, tr_both("Format"))
            .about("PNG, JPEG")
            .keywords("png jpeg jpg file type");
        if s.format == crate::app_settings::ScreenshotFormat::Jpeg {
            c.add(a, "screenshot-jpeg-quality", section, tr_both("Quality"))
                .about("JPEG")
                .keywords("jpeg compression quality slider");
        }
        c.add(a, "screenshot-timer", section, tr_both("Timer delay"))
            .about(tr("Optional in the capture picker; Off hides the button"))
            .keywords("timer countdown delay seconds capture picker");
        c.add(
            a,
            "screenshot-freeze-screen",
            section,
            tr_both("Freeze screen"),
        )
        .keywords("freeze pause still display");
        c.add(
            a,
            "screenshot-toolbar",
            section,
            tr_both("Toolbar position"),
        )
        .keywords("picker top bottom center hide");
        c.add(
            a,
            "screenshot-cursor-info",
            section,
            tr_both("Show cursor coordinates and selection size"),
        )
        .keywords("pointer dimensions width height");
        c.add(
            a,
            "screenshot-hide-desktop-icons",
            section,
            tr_both("Hide desktop icons"),
        )
        .keywords("finder wallpaper");
        c.add(
            a,
            "screenshot-window-background",
            section,
            tr_both("Background"),
        )
        .keywords("wallpaper transparent window background");
        c.add(a, "screenshot-window-padding", section, tr_both("Padding"))
            .keywords("space margin around window padding");
        c.add(
            a,
            "screenshot-window-shadow",
            section,
            tr_both("Window shadow"),
        )
        .keywords("shadow drop window");
    }

    if rec_on {
        let section = Some(tr("Screen recording"));
        c.add(a, "screen-recording-action", section, tr_both("Record now"))
            .keywords("record screen movie video start stop");
        c.add(a, "record-microphone", section, tr_both("Microphone"))
            .about(tr(
                "If audio can’t be added to the video, Hex saves it as a separate WAV file",
            ))
            .keywords("mic input audio sound");
        #[cfg(target_os = "macos")]
        if ui.platform.caps.recording_options {
            c.add(
                a,
                "record-system-audio",
                section,
                tr_both("Record computer audio"),
            )
            .keywords("system audio sound computer");
            if s.record_system_audio && !ui.platform.system_audio {
                c.add(
                    a,
                    "record-audio-permission",
                    section,
                    tr_both("Screen & System Audio Recording"),
                )
                .keywords("permission system audio privacy allow");
            }
            c.add(a, "max-resolution", section, tr_both("Max resolution"))
                .keywords("resolution size 720p 1080p 1440p");
            c.add(a, "frame-rate", section, tr_both("Frame rate"))
                .keywords("recording fps 30 60 frames");
            c.add(a, "codec", section, tr_both("Codec"))
                .keywords("recording h.264 hevc avc1 codec");
            c.add(a, "quality", section, tr_both("Quality"))
                .keywords("recording quality high medium low");
        }
    }

    #[cfg(target_os = "macos")]
    {
        let section = Some(tr("After capture"));
        let cols_still = ui.settings.labs.screenshots && dev;
        let cols_rec = rec_on && dev;
        let mac_rec = cols_rec && ui.platform.caps.recording_options;
        let has_matrix = cols_still || cols_rec;
        if has_matrix {
            if cols_still || mac_rec {
                c.add(
                    a,
                    "matrix-quick-access",
                    section,
                    tr_both("Show quick-access card"),
                )
                .keywords("quick access thumbnail card preview screenshot recording");
                if cols_still {
                    c.add(a, "matrix-markup", section, tr_both("Open Markup"))
                        .keywords("screenshot destination markup annotate");
                }
                if mac_rec {
                    c.add(a, "matrix-editor", section, tr_both("Open video editor"))
                        .keywords("recording destination editor open");
                }
                if cols_still {
                    c.add(a, "matrix-pin", section, tr_both("Pin to the screen"))
                        .keywords("screenshot destination pin screen");
                }
            }
            c.add(a, "matrix-copy", section, tr_both("Copy file"))
                .keywords("clipboard paste screenshot recording image");
            c.add(a, "matrix-save", section, tr_both("Save file"))
                .keywords("screenshot recording export folder");
            if cols_still || mac_rec {
                c.add(a, "matrix-1x", section, tr_both("Scale Retina to 1x"))
                    .about(tr("Quarter the pixels on Retina displays"))
                    .keywords("retina resolution pixels scale quarter");
            }
        }
        if !dev && !ui.platform.caps.recording_options && rec_on && !s.record_save_file {
            c.add(a, "record-save-file", section, tr_both("Save file"))
                .keywords("recording export folder");
        }
        let show_folder = (ui.settings.labs.screenshots && (!dev || (!s.copy_only && s.save_file)))
            || (rec_on && (!dev || !ui.platform.caps.recording_options || s.record_save_file));
        if show_folder {
            c.add(a, "screenshot-folder", section, tr_both("Saves to"))
                .keywords("folder destination directory location");
        }
        if dev
            && ((ui.settings.labs.screenshots && !s.copy_only && s.quick_access)
                || (mac_rec && s.record_quick_access))
        {
            c.add(
                a,
                "screenshot-corner",
                section,
                tr_both("Quick access corner"),
            )
            .keywords("screenshot thumbnail stack left right bottom top");
            c.add(a, "screenshot-stack-order", section, tr_both("Stack order"))
                .keywords("screenshot thumbnail stack newest oldest order top bottom");
            c.add(
                a,
                "screenshot-auto-close",
                section,
                tr_both("Auto-close screenshot cards"),
            )
            .keywords("dismiss close thumbnail auto close quick access");
            c.add(
                a,
                "screenshot-confirm-delete",
                section,
                tr_both("Confirm before deleting"),
            )
            .keywords("trash delete confirmation quick access");
        }
        if dev && ui.settings.labs.screenshots {
            c.add(
                a,
                "screenshot-history-enabled",
                section,
                tr_both("Keep capture history"),
            )
            .about(tr("Keep screenshot history"))
            .keywords(
                "keep capture history keep screenshot history recordings local private archive retention days clear delete remove",
            );
            if s.history_enabled {
                c.add(a, "screenshot-history-days", section, tr_both("Keep for"))
                    .keywords("screenshot retention expiry days");
            }
        }
        if ui.settings.capture.enabled || ui.settings.labs.screenshots || rec_on {
            c.add(
                a,
                "capture-show-in-recordings",
                section,
                tr_both("Show Hex in screen recordings"),
            )
            .about(tr("Include the capsule, ink, and HUD"))
            .keywords("screen recording capsule ink hud visible");
        }
    }
    #[cfg(not(target_os = "macos"))]
    if rec_on {
        let section = Some(tr("After capture"));
        let cols_rec = dev;
        if cols_rec {
            c.add(a, "matrix-copy", section, tr_both("Copy file"))
                .keywords("clipboard paste recording image");
            c.add(a, "matrix-save", section, tr_both("Save file"))
                .keywords("recording export folder");
        }
        if !dev && !s.record_save_file {
            c.add(a, "record-save-file", section, tr_both("Save file"))
                .keywords("recording export folder");
        }
        c.add(a, "record-folder", section, tr_both("Saves to"))
            .keywords("folder destination directory location");
    }

    let annotate = Some(tr("Annotate"));
    c.add(a, "capture-enabled", annotate, tr_both("Annotate"))
        .about(tr("Record your screen, draw on it, and talk over it"))
        .keywords("turn on enable annotate screen recording draw capture");
    if ui.settings.capture.enabled {
        c.add(a, "auto-send", annotate, tr_both("Auto-send rules"))
            .about(tr("Send matching annotations automatically"))
            .keywords("send rules automatic agent route");
        c.add(a, "capture-retention", annotate, tr_both("Keep"))
            .about(tr("Retention"))
            .keywords("retention delete days trash how long annotations");
        c.add(a, "capture-folder", annotate, tr_both("Folder"))
            .keywords("folder directory location save annotations");
        #[cfg(target_os = "macos")]
        c.add(a, "capture-transcriber", annotate, tr_both("Transcriber"))
            .about(tr("Dictation model"))
            .keywords("speech model apple transcription");
        if ui.settings.labs.annotate_agent_install {
            let agents = Some(tr("Agents"));
            c.add(
                a,
                "agents-skill-command",
                agents,
                tr_both("Install with the skills CLI"),
            )
            .keywords("agent skill install hex-annotate");
            #[cfg(target_os = "macos")]
            c.add(a, "agents-cli", agents, tr_both("Command-line tool"))
                .keywords("cli terminal command path");
        }
    }
    c.off = None;
}

#[cfg(all(test, target_os = "macos", hex_capture))]
#[test]
fn capture_search_tracks_visible_controls_and_independent_recording() {
    let mut ui = crate::rune_ui::mac_fixture();
    labs::screenshots::scene(&mut ui);
    ui.settings.capture.enabled = false;
    let has = |ui: &Ui, key: &'static str| {
        entries(ui)
            .iter()
            .any(|entry| entry.link == Link::Setting(Pane::Capture, key))
    };
    assert!(has(&ui, "screenshot-window-shortcut"));
    assert!(has(&ui, "screenshot-confirm-delete"));
    assert!(has(&ui, "matrix-copy"));
    assert!(!has(&ui, "screenshot-history-days"));
    ui.settings.screenshots.history_enabled = true;
    assert!(has(&ui, "screenshot-history-days"));
    for query in ["keep capture history", "keep screenshot history"] {
        assert!(
            entries(&ui).iter().any(|entry| entry.link
                == Link::Setting(Pane::Capture, "screenshot-history-enabled")
                && rank::hit(entry, query).is_some()),
            "{query}"
        );
    }
    ui.settings.screenshots.copy_only = true;
    assert!(!has(&ui, "screenshot-confirm-delete"));
    assert!(!has(&ui, "screenshot-corner"));
    assert!(!has(&ui, "screenshot-folder"));
    ui.settings.labs.screenshots = false;
    assert!(!has(&ui, "screenshot-area-shortcut"));
    for query in [
        "open capture toolbar",
        "capture area",
        "keep capture history",
        "keep screenshot history",
    ] {
        assert!(
            entries(&ui).iter().any(|entry| entry.link
                == Link::Lab(labs::Lab::Feature(Feature::Screenshots))
                && rank::hit(entry, query).is_some()),
            "{query}"
        );
    }
    assert!(!has(&ui, "screenshot-window-shortcut"));
    let link = Link::Lab(labs::Lab::Feature(Feature::ScreenRecording));
    for query in [
        "record screen",
        "video editor",
        "recording codec",
        "recording shortcut",
    ] {
        assert!(
            entries(&ui)
                .iter()
                .any(|entry| entry.link == link && rank::hit(entry, query).is_some()),
            "{query}"
        );
    }
    ui.settings.labs.screenshots = true;
    let _stable = crate::dev_build::pretend_stable();
    assert!(has(&ui, "screenshot-shortcut"));
    assert!(!has(&ui, "screenshot-area-shortcut"));
    assert!(!has(&ui, "screenshot-text-shortcut"));
    assert!(!has(&ui, "screenshot-toolbar"));
    assert_eq!(
        entries(&ui).iter().any(|entry| entry.link == link),
        Feature::ScreenRecording.audience().reaches(false)
    );
}

#[cfg(all(test, hex_capture))]
#[test]
fn portable_recording_search_only_names_supported_controls() {
    use crate::rune_ui::accessibility_tests::runtime;
    let link = Link::Lab(labs::Lab::Feature(Feature::ScreenRecording));
    for scene in ["linux-labs-recording", "windows-labs-recording"] {
        let mut rt = runtime(scene);
        for enabled in [false, true] {
            rt.state.settings.labs.screen_recording = enabled;
            let all = entries(&rt.state);
            let entry = all
                .iter()
                .find(|entry| entry.link == link)
                .expect("recording card");
            for query in [
                "record screen",
                "recording shortcut",
                "recording folder",
                "recording microphone",
                "stop recording",
            ] {
                assert!(rank::hit(entry, query).is_some(), "{scene}: {query}");
            }
            for query in ["codec", "video editor", "retina"] {
                assert!(rank::hit(entry, query).is_none(), "{scene}: {query}");
            }
        }
    }
}
