//! How far apart a posted shortcut's key events go, by the app in front.
//!
//! Remote desktop and VM clients track modifiers from their own event stream
//! and can read a shortcut posted in one instant as its bare key, typing "v"
//! instead of pasting (#1048). They keep [`REMOTE_GAP`] between events. A
//! local app reads the modifier flags every event carries, so it gets
//! [`LOCAL_GAP`], and the paste lands about 36 ms sooner. An app Hex can't
//! name gets the remote pace.
//!
//! Clients that sync the clipboard to a remote session in the background
//! also wait before ⌘V and restore the clipboard later ([`paste_timing`]).

use std::time::Duration;

/// The pause between a shortcut's events for a remote desktop or VM client.
pub(crate) const REMOTE_GAP: Duration = Duration::from_millis(15);

/// The pause between a shortcut's events for a local app: enough for the
/// window server to stamp each event in order.
pub(crate) const LOCAL_GAP: Duration = Duration::from_millis(3);

/// The pause between Return's down and up for a local app. Return carries no
/// modifier a client could lose track of.
pub(crate) const LOCAL_RETURN_GAP: Duration = Duration::from_millis(2);

/// Clients known to forward keys from their own event stream: remote desktop,
/// screen sharing, and virtual machine windows.
const REMOTE_CONTROL_CLIENTS: &[&str] = &[
    "com.microsoft.rdc.macos",
    "com.microsoft.windowsapp",
    "com.apple.ScreenSharing",
    "com.philandro.anydesk",
    "com.amazon.workspaces",
];

/// Vendor families whose viewer, console, and VM window apps all forward
/// keys that way.
const REMOTE_CONTROL_FAMILIES: &[&str] = &[
    "com.vmware.",
    "com.omnissa.",
    "com.parallels.",
    "com.utmapp.",
    "org.virtualbox.",
    "com.citrix.",
    "com.p5sys.jump.",
    "com.edovia.screens",
    "com.realvnc.",
    "com.teamviewer.",
    "tv.parsec.",
    "com.lemonmojo.royaltsx",
    "com.devolutions.",
    "com.splashtop.",
    "com.moonlight-stream.",
];

/// Whether `bundle_id` names a remote desktop, screen sharing, or VM client.
pub(crate) fn is_remote_control_client(bundle_id: &str) -> bool {
    REMOTE_CONTROL_CLIENTS
        .iter()
        .any(|client| client.eq_ignore_ascii_case(bundle_id))
        || REMOTE_CONTROL_FAMILIES.iter().any(|family| {
            bundle_id
                .get(..family.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(family))
        })
}

/// The gap between ⌘V's events for the app `bundle_id` names.
pub(crate) fn shortcut_gap(bundle_id: Option<&str>) -> Duration {
    if bundle_id.is_some_and(|id| !is_remote_control_client(id)) {
        LOCAL_GAP
    } else {
        REMOTE_GAP
    }
}

/// Omnissa Horizon's client (formerly VMware Horizon) copies a clipboard
/// change to the remote session in the background, while keys go at once: a
/// ⌘V posted right after the write pastes the session's previous clipboard
/// (#4304). Windows waits the same way for it (#4202).
const CLIPBOARD_SYNCING_FAMILIES: &[&str] = &["com.omnissa.horizon", "com.vmware.horizon"];

/// How long a clipboard-syncing client gets between the clipboard write and
/// ⌘V.
pub(crate) const SYNC_PASTE_DELAY: Duration = Duration::from_millis(400);

/// How long a clipboard-syncing client keeps the dictation on the clipboard
/// before the previous clipboard comes back, so the session never fetches
/// the restored one instead.
pub(crate) const SYNC_RESTORE_DELAY: Duration = Duration::from_secs(3);

/// Whether `bundle_id` names a client that syncs the clipboard to a remote
/// session in the background.
fn syncs_clipboard(bundle_id: &str) -> bool {
    CLIPBOARD_SYNCING_FAMILIES.iter().any(|family| {
        bundle_id
            .get(..family.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(family))
    })
}

/// How a clipboard paste into one app is timed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PasteTiming {
    /// The pause between ⌘V's events.
    pub(crate) gap: Duration,
    /// The wait between writing the clipboard and posting ⌘V: none, unless
    /// the app syncs the clipboard to a remote session.
    pub(crate) wait: Duration,
    /// How long after ⌘V the previous clipboard comes back.
    pub(crate) restore: Duration,
}

/// How a clipboard paste into the app `bundle_id` names is timed, restoring
/// after `default_restore` unless the app syncs the clipboard to a remote
/// session.
pub(crate) fn paste_timing(bundle_id: Option<&str>, default_restore: Duration) -> PasteTiming {
    let syncs = bundle_id.is_some_and(syncs_clipboard);
    PasteTiming {
        gap: shortcut_gap(bundle_id),
        wait: if syncs {
            SYNC_PASTE_DELAY
        } else {
            Duration::ZERO
        },
        restore: if syncs {
            SYNC_RESTORE_DELAY
        } else {
            default_restore
        },
    }
}

/// The gap between Return's events for the app `bundle_id` names.
pub(crate) fn return_gap(bundle_id: Option<&str>) -> Duration {
    if bundle_id.is_some_and(|id| !is_remote_control_client(id)) {
        LOCAL_RETURN_GAP
    } else {
        REMOTE_GAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_desktop_and_vm_clients_keep_the_slow_pace() {
        for client in [
            "com.microsoft.rdc.macos",
            "COM.MICROSOFT.WINDOWSAPP",
            "com.apple.ScreenSharing",
            "com.vmware.fusion",
            "com.vmware.horizon",
            "com.parallels.desktop.console",
            "com.utmapp.UTM",
            "org.virtualbox.app.VirtualBoxVM",
            "com.citrix.receiver.icaviewer.mac",
            "com.p5sys.jump.mac.viewer",
            "com.edovia.screens5.mac",
            "com.teamviewer.TeamViewer",
            "com.philandro.anydesk",
            "tv.parsec.www",
        ] {
            assert!(is_remote_control_client(client), "{client}");
            assert_eq!(shortcut_gap(Some(client)), REMOTE_GAP, "{client}");
            assert_eq!(return_gap(Some(client)), REMOTE_GAP, "{client}");
        }
    }

    #[test]
    fn local_apps_get_the_fast_pace() {
        for app in [
            "com.apple.Safari",
            "com.apple.Terminal",
            "com.microsoft.VSCode",
            "com.microsoft.Word",
            "com.microsoft.rdc.macos.beta",
            "com.tinyspeck.slackmacgap",
            "com.google.Chrome",
            "dev.zed.Zed",
            "com.mitchellh.ghostty",
        ] {
            assert!(!is_remote_control_client(app), "{app}");
            assert_eq!(shortcut_gap(Some(app)), LOCAL_GAP, "{app}");
            assert_eq!(return_gap(Some(app)), LOCAL_RETURN_GAP, "{app}");
        }
    }

    #[test]
    fn an_unnamed_app_gets_the_slow_pace() {
        assert_eq!(shortcut_gap(None), REMOTE_GAP);
        assert_eq!(return_gap(None), REMOTE_GAP);
    }

    #[test]
    fn horizon_waits_for_its_clipboard_sync() {
        let default = Duration::from_millis(500);
        for client in [
            "com.omnissa.horizon.client.mac",
            "COM.OMNISSA.HORIZON.CLIENT.MAC",
            "com.vmware.horizon",
        ] {
            let timing = paste_timing(Some(client), default);
            assert_eq!(timing.gap, REMOTE_GAP, "{client}");
            assert_eq!(timing.wait, SYNC_PASTE_DELAY, "{client}");
            assert_eq!(timing.restore, SYNC_RESTORE_DELAY, "{client}");
        }
        for app in [
            None,
            Some("com.apple.Safari"),
            Some("com.vmware.fusion"),
            Some("com.omnissa"),
        ] {
            let timing = paste_timing(app, default);
            assert_eq!(timing.gap, shortcut_gap(app), "{app:?}");
            assert_eq!(timing.wait, Duration::ZERO, "{app:?}");
            assert_eq!(timing.restore, default, "{app:?}");
        }
    }

    #[test]
    fn the_local_pace_cuts_the_paste_shortcut_below_ten_milliseconds() {
        // ⌘ down, V down, V up, ⌘ up: three gaps.
        assert!(LOCAL_GAP * 3 < Duration::from_millis(10));
        assert_eq!(REMOTE_GAP * 3, Duration::from_millis(45));
    }
}
