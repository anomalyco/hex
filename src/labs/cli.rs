//! `hex labs`: list the features, turn one on or off, and open its row.

use clap::Subcommand;
use color_eyre::Result;
use color_eyre::eyre::eyre;

use super::Feature;
use crate::app_settings::AppSettings;

impl Feature {
    /// Whether saved `settings` turn this on in this build, without applying
    /// them to this process's switches (`labs::apply`). A read-only command
    /// that never loads settings reads the saved file this way instead; the
    /// reader has already enforced any managed lock, and it is checked here
    /// as `encode` does.
    pub fn saved_on(self, settings: &AppSettings) -> bool {
        self.enabled_under(settings, crate::policy::Policy::current())
    }
}

#[derive(Debug, Subcommand)]
pub enum LabsCommand {
    /// List every Labs feature and whether it is on (the default).
    List,
    /// Turn a Labs feature on.
    On { feature: String },
    /// Turn a Labs feature off.
    Off { feature: String },
    /// Print the link that opens Hex's Labs page at a feature's row (macOS).
    #[cfg(target_os = "macos")]
    Link { feature: String },
}

/// `hex labs`: edits `settings.json`; a running Hex applies most changes
/// when it next starts.
pub fn run(command: Option<&LabsCommand>) -> Result<()> {
    #[cfg(target_os = "macos")]
    if let Some(LabsCommand::Link { feature }) = command {
        println!(
            "{}",
            crate::rune_ui::deep_link::labs_link(
                crate::rune_ui::deep_link::scheme(),
                resolve(feature, Feature::shipped)?
            )
        );
        return Ok(());
    }
    // Listing, or handing the change to a running Hex, never writes the file.
    let settings = AppSettings::read()?;
    let (name, on) = match command {
        None | Some(LabsCommand::List) => {
            print!("{}", list(&settings));
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        Some(LabsCommand::Link { .. }) => unreachable!("handled above"),
        Some(LabsCommand::On { feature }) => (feature, true),
        Some(LabsCommand::Off { feature }) => (feature, false),
    };
    if let Some((_, note)) = GRADUATED.iter().find(|(graduated, _)| *graduated == name) {
        println!("{note}");
        return Ok(());
    }
    let feature = resolve(name, Feature::shipped)?;
    if let Some(message) = dev_companion_redirect(feature) {
        println!("{message}");
        return Ok(());
    }
    if let Some(lock) = feature.managed() {
        return Err(eyre!(lock.refusal()));
    }
    if feature == Feature::VoiceFilter
        && !on
        && crate::audio::hex_microphone::driver_bundle_installed()
    {
        return Err(eyre!(
            "voice-filter stays on while the Hex Microphone driver is installed; uninstall the driver in its pane to turn it off"
        ));
    }
    if !on && let Some(why) = feature.off_refusal(&settings) {
        return Err(eyre!(why));
    }
    let state = if on { "on" } else { "off" };
    // A running Hex saves and applies it at once, as its Labs row would.
    if let Some(reply) = crate::control::cli::set_in_running_hex(
        feature.settings_key(),
        if on { "true" } else { "false" },
    ) {
        return match reply {
            crate::control::ControlReply::Error { message, .. } => Err(eyre!("{message}")),
            _ => {
                println!("Turned {} {state}.", feature.name());
                announce_note(feature, on);
                Ok(())
            }
        };
    }
    let mut settings = AppSettings::load()?;
    if feature.on(&settings) == on {
        println!("{} is already {state}.", feature.name());
        announce_note(feature, on);
        return Ok(());
    }
    let base = settings.clone();
    feature.set(&mut settings, on);
    base.update(&settings)?;
    println!("Turned {} {state}.", feature.name());
    announce_note(feature, on);
    Ok(())
}

/// Dev builds fold Unified capture and Auto-close screenshot cards into the
/// Screenshots card, so `hex labs on|off` points to where their settings live
/// instead of writing a switch the dev build ignores.
fn dev_companion_redirect(feature: Feature) -> Option<&'static str> {
    if feature.card_owner() != Feature::Screenshots {
        return None;
    }
    match feature {
        Feature::UnifiedCapture => Some(
            "Unified capture is built into Screenshots in dev builds. Use `hex labs on screenshots` or `hex labs off screenshots`.",
        ),
        Feature::ScreenshotAutoClose => Some(
            "Auto-close screenshot cards is inside Screenshots in dev builds. Use `hex settings set screenshots.auto_close true` or `hex settings set screenshots.auto_close false`.",
        ),
        _ => None,
    }
}

/// Says why a lab just turned on can't work in this session (Labs › Live
/// typing on a compositor that offers no input method).
fn announce_note(feature: Feature, on: bool) {
    if on
        && feature == Feature::LiveTyping
        && feature.managed().is_none()
        && let Some(note) = live_typing_note()
    {
        println!("Note: {note}.");
    }
}

/// Why Labs › Live typing can't work here, on this Wayland compositor: it
/// offers no input method Hex can use (GNOME). `None` when it can work, off
/// Wayland, and on every other OS.
#[cfg(target_os = "linux")]
fn live_typing_note() -> Option<&'static str> {
    if !crate::linux::session::LinuxSession::detect().is_wayland() {
        return None;
    }
    (!crate::linux::paste::wayland_offers("zwp_input_method_manager_v2")).then_some(
        "This desktop doesn't offer the input method Live typing needs (GNOME doesn't), so dictations paste normally",
    )
}

#[cfg(not(target_os = "linux"))]
fn live_typing_note() -> Option<&'static str> {
    None
}

/// The feature `name` names, if this OS has it and `reaches` admits it.
/// Features that left Labs: `hex labs` still knows their names.
const GRADUATED: [(&str, &str); 43] = [
    (
        "meetings",
        "meetings graduated: turn on Meetings in the Meetings pane, or hex settings set meetings.enabled true",
    ),
    (
        "custom-models",
        "custom-models graduated: adding a model file and models found on this computer are always on now",
    ),
    (
        "meeting-platform-icons",
        "meeting-platform-icons graduated: the Meetings list always shows each recording's call app icon now",
    ),
    (
        "transcribe-files",
        "transcribe-files graduated: hex transcribe <file> is always available now",
    ),
    (
        "restore-shortcut-default",
        "restore-shortcut-default graduated: Paste last dictation's shortcut always offers Reset when it isn't the default now",
    ),
    (
        "follow-live-transcript",
        "follow-live-transcript graduated: a recording meeting's transcript always follows the newest line now",
    ),
    (
        "more-call-apps",
        "more-call-apps graduated: Hex always offers to record calls in every call app and website it knows now",
    ),
    (
        "meeting-notes-vocabulary",
        "meeting-notes-vocabulary graduated: meeting titles and summaries always read your vocabulary now",
    ),
    (
        "meeting-finished-event",
        "meeting-finished-event graduated: the local API's GET /meetings/events is always available now",
    ),
    (
        "subtitle-export",
        "subtitle-export graduated: hex meetings show --srt and --vtt are always available now",
    ),
    (
        "movable-meeting-capsules",
        "movable-meeting-capsules graduated: every meeting capsule can be thrown to another corner now",
    ),
    (
        "expire-meeting-audio",
        "expire-meeting-audio moved: set Keep audio in Meetings › Settings › After a meeting, or hex settings set meetings.audio_retention",
    ),
    (
        "stop-when-call-ends",
        "stop-when-call-ends moved: turn on Stop when the call ends in Meetings › Settings › Calls, or hex settings set meetings.stop_when_call_ends true",
    ),
    (
        "meeting-descriptive-filenames",
        "meeting-descriptive-filenames moved: turn on Descriptive meeting file names in Meetings › Settings › Export, or hex settings set meetings.export.descriptive_filenames true",
    ),
    (
        "meeting-notes-file",
        "meeting-notes-file moved: turn on Separate notes file in Meetings › Settings › Export, or hex settings set meetings.export.notes_file true",
    ),
    (
        "yearly-stats",
        "yearly-stats moved: turn on Dictation stats in Settings › Labs, or hex labs on history-stats (it includes the year heatmap and all-time totals now)",
    ),
    (
        "shell-completions",
        "shell-completions graduated: hex completions <shell> always prints a completion script",
    ),
    (
        "print-start",
        "print-start graduated: hex dictation start --print works on macOS without a switch",
    ),
    (
        "vocabulary-biasing",
        "vocabulary-biasing graduated: Parakeet uses your vocabulary unless the boost is Off",
    ),
    (
        "history-multi-select",
        "history-multi-select graduated: select, copy, or delete several dictations in History",
    ),
    (
        "picker-active-first",
        "picker-active-first graduated: the speech model in use comes first in the picker",
    ),
    (
        "release-notes-link",
        "release-notes-link graduated: select the version in the sidebar to read a published build's notes",
    ),
    (
        "app-model-switching",
        "app-model-switching left Labs: saved mode choices and the existing opt-in still work",
    ),
    (
        "quit-closes-window",
        "quit-closes-window was removed: ⌘Q quits Hex",
    ),
    (
        "api-browser-access",
        "api-browser-access was removed: the local API no longer allows cross-origin browser requests",
    ),
    (
        "dictate-while-annotating",
        "dictate-while-annotating graduated: the dictation shortcut always dictates while an Annotate capture records now",
    ),
    (
        "playground",
        "playground was removed: use `hex app -- --list-scenes` and `--snap` for headless scene renders",
    ),
    (
        "clean-up-what-i-say",
        "clean-up-what-i-say graduated: Clean up what I say is on by default in Output, or hex settings set clean_up_what_i_say false",
    ),
    (
        "clean-up-what-i-say-v2",
        "clean-up-what-i-say-v2 graduated: Clean up what I say is on by default in Output, or hex settings set clean_up_what_i_say false",
    ),
    (
        "screen-vocabulary",
        "screen-vocabulary graduated: Words on screen is on by default in General › Advanced › Dictation on macOS, or hex settings set screen_vocabulary false",
    ),
    (
        "learn-from-corrections",
        "learn-from-corrections graduated: Learn from corrections is on by default in General › Advanced › Dictation on macOS, or hex settings set learn_from_corrections false",
    ),
    (
        "speaker-names",
        "speaker-names graduated: Speaker names is on by default in Meetings › Settings on macOS and Windows, or hex settings set meetings.speaker_names false",
    ),
    (
        "live-chapters",
        "live-chapters graduated: Live chapters is on by default in Meetings › Settings, or hex settings set meetings.live_chapters false",
    ),
    (
        "transcript-edits",
        "transcript-edits graduated: Select lines is always available on finished transcripts in Meetings now",
    ),
    (
        "meeting-import",
        "meeting-import graduated: Import audio… is always available in Meetings on macOS now",
    ),
    (
        "failure-notices",
        "failure-notices graduated: Failure notices are always on now, and a failed dictation says why beside the HUD",
    ),
    (
        "confirm-long-cancels",
        "confirm-long-cancels graduated: once a dictation has recorded for 5 seconds, cancelling takes two presses",
    ),
    (
        "meeting-indicator-display",
        "meeting-indicator-display graduated: a meeting capsule can be thrown to any display on macOS and Windows",
    ),
    (
        "calendar-select-all",
        "calendar-select-all graduated: Select all and Deselect all are in the Calendars menu in Meetings › Settings on macOS",
    ),
    (
        "paste-last-picker",
        "paste-last-picker graduated: on macOS, tap Paste Last for the newest dictation or annotation, or hold it to pick another",
    ),
    (
        "new-settings-window",
        "new-settings-window graduated: flat groups, plainer names and one-click controls are in every settings view now",
    ),
    (
        "sidebar-search",
        "sidebar-search graduated: the sidebar's search field is always available now",
    ),
    (
        "settings-rows",
        "settings-rows graduated: flat groups, plainer names and one-click controls are in every settings view now",
    ),
];

pub(super) fn resolve(name: &str, reaches: impl Fn(Feature) -> bool + Copy) -> Result<Feature> {
    if let Some((_, note)) = GRADUATED.iter().find(|(graduated, _)| *graduated == name) {
        return Err(eyre!("{note}"));
    }
    Feature::from_name(name)
        .filter(|feature| feature.on_this_os() && reaches(*feature))
        .ok_or_else(|| {
            eyre!(
                "unknown Labs feature {name:?}; this Hex has: {}",
                Feature::available_where(reaches)
                    .filter(|feature| feature.card_owner() == *feature)
                    .map(Feature::name)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

fn list(settings: &AppSettings) -> String {
    let cards = || Feature::available().filter(|feature| feature.card_owner() == *feature);
    let width = cards()
        .map(|feature| feature.name().len())
        .max()
        .unwrap_or_default();
    let mut out = String::new();
    for feature in cards() {
        let on = feature.on(settings)
            || (feature == Feature::VoiceFilter
                && crate::audio::hex_microphone::driver_bundle_installed());
        let note = (feature == Feature::LiveTyping && feature.managed().is_none())
            .then(live_typing_note)
            .flatten()
            .map(|note| format!(" ({note})"))
            .unwrap_or_default();
        out.push_str(&format!(
            "{:<width$}  {:<7}  {:<8}  {}{note} (hex settings {})\n",
            feature.name(),
            if feature.managed().is_some() {
                "managed"
            } else if on {
                "on"
            } else {
                "off"
            },
            feature.audience().name(),
            if feature == Feature::Screenshots && Feature::UnifiedCapture.card_owner() == feature {
                "Use unified capture for screenshots and recordings. Cards close after 30 seconds; set screenshots.auto_close off to keep them"
            } else {
                feature.description()
            },
            feature.settings_key(),
        ));
    }
    out
}

/// `hex experiments …`, from before Labs.
pub fn run_retired_experiments() -> Result<()> {
    println!("Experiments are now Labs: hex labs, hex labs on|off <feature>");
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn companion_screenshot_labs_redirect_in_dev_and_use_their_own_switch_in_stable() {
    assert!(dev_companion_redirect(Feature::Screenshots).is_none());
    assert!(
        dev_companion_redirect(Feature::ScreenshotAutoClose)
            .is_some_and(|message| message.contains("screenshots.auto_close"))
    );
    assert!(dev_companion_redirect(Feature::UnifiedCapture).is_some());
    {
        let _stable = crate::dev_build::pretend_stable();
        assert!(dev_companion_redirect(Feature::ScreenshotAutoClose).is_none());
        assert!(dev_companion_redirect(Feature::UnifiedCapture).is_none());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn only_dev_lists_screenshot_controls_as_one_lab() {
    let settings = AppSettings::default();
    let dev = list(&settings);
    let _stable = crate::dev_build::pretend_stable();
    let stable = list(&settings);
    for feature in [
        Feature::Screenshots,
        Feature::UnifiedCapture,
        Feature::ScreenshotAutoClose,
    ] {
        let listed = |text: &str| {
            text.lines()
                .any(|line| line.split_whitespace().next() == Some(feature.name()))
        };
        assert!(listed(&stable), "{}", feature.name());
        assert_eq!(listed(&dev), feature == Feature::Screenshots);
    }
}
