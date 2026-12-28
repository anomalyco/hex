use crate::desktop::activity::DesktopActivity;
use crate::transcription::models::{
    ModelPreparationStage, TranscriptionModelId, TranscriptionSelection,
};

/// The Linux service's snapshot; Windows and macOS publish their own
/// in-process.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DesktopSnapshot {
    pub(crate) activity: DesktopActivity,
    pub(crate) listener: DesktopListenerSnapshot,
    pub(crate) operation_error: Option<String>,
    pub(crate) transcription: DesktopTranscriptionSnapshot,
    pub(crate) update_status: DesktopUpdateStatus,
    /// What the staged dev build changed, while Restart to update shows.
    #[serde(default)]
    pub(crate) update_notes: Option<UpdateNotes>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DesktopTranscriptionSnapshot {
    pub(crate) downloaded_bytes: u64,
    pub(crate) error: Option<String>,
    pub(crate) preparation_stage: Option<ModelPreparationStage>,
    pub(crate) selection: TranscriptionSelection,
    pub(crate) preparing: Option<TranscriptionModelId>,
    /// Where the loaded model runs; `None` before a load and once it is
    /// unloaded, and on macOS, which `hex status` leaves out.
    #[serde(default)]
    pub(crate) backend: Option<crate::transcription::SpeechBackend>,
}

/// What the listener card and `hex status` say the listener is doing, on
/// every OS. Each name is translated, so a new status needs translations.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(into = "&'static str", try_from = "String")]
pub(crate) enum ListenerStatus {
    #[default]
    Disabled,
    Enabling,
    Enabled,
    Disabling,
    CouldNotEnable,
    ModelRequired,
    WaitingForSetup,
    Stopped,
    Sleeping,
    Recording,
    Transcribing,
}

impl ListenerStatus {
    pub(crate) const ALL: [Self; 11] = [
        Self::Disabled,
        Self::Enabling,
        Self::Enabled,
        Self::Disabling,
        Self::CouldNotEnable,
        Self::ModelRequired,
        Self::WaitingForSetup,
        Self::Stopped,
        Self::Sleeping,
        Self::Recording,
        Self::Transcribing,
    ];

    /// The English name, the key its translations are found by.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::Enabling => "Enabling…",
            Self::Enabled => "Enabled",
            Self::Disabling => "Disabling…",
            Self::CouldNotEnable => "Couldn't enable",
            Self::ModelRequired => "Model required",
            Self::WaitingForSetup => "Waiting for setup",
            Self::Stopped => "Stopped",
            Self::Sleeping => "Sleeping",
            Self::Recording => "Recording",
            Self::Transcribing => "Transcribing",
        }
    }
}

impl From<ListenerStatus> for &'static str {
    fn from(status: ListenerStatus) -> Self {
        status.name()
    }
}

impl TryFrom<String> for ListenerStatus {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|status| status.name() == name)
            .ok_or_else(|| format!("unknown listener status {name:?}"))
    }
}

impl std::fmt::Display for ListenerStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DesktopListenerSnapshot {
    pub(crate) running: bool,
    /// Running, but its model, microphone, or shortcuts aren't up yet, so the
    /// shortcut does nothing.
    #[serde(default)]
    pub(crate) warming: bool,
    pub(crate) status: ListenerStatus,
    /// Why the listener itself could not run (stopped, or its HUD could not
    /// show). `hex status` treats this as a stopped listener.
    #[serde(default)]
    pub(crate) warning: Option<String>,
    /// An environment notice while listening (e.g. a missing paste helper),
    /// never a dictation failure.
    #[serde(default)]
    pub(crate) notice: Option<String>,
    /// The newest failed dictation, for the listener card, after a later
    /// dictation completed. Never describes the listener itself.
    #[serde(default)]
    pub(crate) last_failure: Option<String>,
    #[serde(default)]
    pub(crate) shortcuts: DesktopShortcuts,
    /// The desktop can show its own dialog for Hex's shortcuts.
    #[serde(default)]
    pub(crate) shortcuts_configurable: bool,
}

/// How the running listener receives its shortcuts.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum DesktopShortcuts {
    /// No listener has registered its shortcuts yet: it is starting or stopped.
    #[default]
    Unregistered,
    /// Hex registers the shortcuts Settings records (X11).
    Registered,
    /// The desktop's shortcuts portal bound these, in request order.
    Portal(Vec<DesktopGrantedShortcut>),
    /// Nothing registers shortcuts: the desktop's keybindings run `hex` commands.
    Commands,
    /// The desktop's shortcuts portal is still waiting for the person to
    /// approve Hex's shortcuts in its dialog (#4568). `hex` commands drive
    /// dictation meanwhile, and Settings keeps recording shortcuts.
    AwaitingApproval,
}

/// What `hex status` adds to the listener while the desktop's shortcut
/// dialog waits for approval.
pub(crate) const AWAITING_APPROVAL: &str =
    "approve Hex's shortcuts in your desktop's dialog; hex dictation commands work meanwhile";

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DesktopGrantedShortcut {
    pub(crate) name: String,
    /// The trigger the desktop granted; `None` when it refused, or, with
    /// `unconfirmed`, when it names none.
    pub(crate) trigger: Option<String>,
    /// The desktop assigns the key in its own configuration and its portal
    /// describes no trigger (Hyprland), so a missing trigger is not a
    /// refusal: Hex cannot confirm which key, if any, runs it.
    #[serde(default)]
    pub(crate) unconfirmed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum DesktopUpdateStatus {
    /// A test build, which never updates.
    Unavailable,
    /// An administrator turned updates off (`DisableUpdates`).
    Managed,
    Checking,
    Current,
    Failed,
    Downloading,
    /// Another release exists that this install cannot apply itself; the
    /// window links to its download.
    Available,
    ReadyToRestart,
    /// The Update channel setting names another channel; its current
    /// release installs only once the user confirms ("Switch to Stable
    /// 2.3.1").
    SwitchAvailable {
        channel: String,
        version: String,
    },
    /// Installed from a source checkout, which updates it; the release
    /// service never replaces it.
    SourceBuild,
    /// Installed by a package manager (pacman, Nix), which updates it.
    PackageManager,
    /// The package manager that installed Hex serves another version.
    PackageUpdate {
        command: String,
    },
}

/// What changed between the running build and a staged dev build: the
/// titles of the PRs merged in between, and the dev changelog's entry.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct UpdateNotes {
    pub(crate) items: Vec<String>,
    pub(crate) url: String,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DesktopShortcut {
    pub(crate) alt: bool,
    pub(crate) control: bool,
    pub(crate) function: bool,
    pub(crate) key: String,
    pub(crate) platform: bool,
    pub(crate) shift: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum DesktopAction {
    /// Checks for an update now ("Check for updates").
    CheckForUpdates,
    ClearError,
    /// Opens the download an install cannot apply itself.
    OpenUpdate,
    RestartIntoUpdate,
    /// Installs the other channel's release the Update channel setting chose.
    ConfirmUpdateSwitch,
    /// The window opened or gained focus; the Dev channel checks then.
    WindowFocused,
    SetDictationShortcut(DesktopShortcut),
    /// Opens the desktop's dialog for the shortcuts its portal bound.
    ConfigureShortcuts,
    StartListening,
    StopListening,
}

impl DesktopAction {
    /// A meeting can start after the button was drawn or during the final
    /// update check. Both refusals belong in the sidebar, not in saved errors.
    pub(crate) fn is_meeting_hold(&self, error: &color_eyre::Report) -> bool {
        matches!(self, Self::RestartIntoUpdate)
            && crate::updater::offer_hold(&DesktopUpdateStatus::ReadyToRestart, true)
                .is_some_and(|hold| format!("{error:#}") == hold)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_restart_hold_is_handled_by_the_sidebar() {
        let hold = crate::updater::offer_hold(&DesktopUpdateStatus::ReadyToRestart, true).unwrap();
        let restart = DesktopAction::RestartIntoUpdate;
        // The immediate refusal borrows the reason; the worker returns an owned one.
        for error in [
            color_eyre::eyre::eyre!(hold),
            color_eyre::eyre::eyre!(hold.to_owned()),
        ] {
            assert!(restart.is_meeting_hold(&error));
            assert!(!DesktopAction::OpenUpdate.is_meeting_hold(&error));
            assert!(!restart.is_meeting_hold(&error.wrap_err("install failed")));
        }
        assert!(!restart.is_meeting_hold(&color_eyre::eyre::eyre!("missing staged update")));
    }

    #[test]
    fn older_listener_snapshots_have_no_warning_or_shortcuts() {
        let snapshot: DesktopListenerSnapshot =
            serde_json::from_str(r#"{"running":true,"status":"Enabled"}"#).unwrap();
        assert!(snapshot.running);
        assert!(!snapshot.warming);
        assert_eq!(snapshot.status, ListenerStatus::Enabled);
        assert!(snapshot.warning.is_none());
        assert!(snapshot.notice.is_none());
        assert_eq!(snapshot.shortcuts, DesktopShortcuts::Unregistered);
    }
}
