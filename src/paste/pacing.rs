//! How far apart a posted shortcut's key events go, by the app in front.
//!
//! Remote desktop and VM clients track modifiers from their own event stream
//! and can read a shortcut posted in one instant as its bare key, typing "v"
//! instead of pasting (#1048). They keep [`REMOTE_GAP`] between events. A
//! local app reads the modifier flags every event carries, so it gets
//! [`LOCAL_GAP`], and the paste lands about 36 ms sooner. An app Hex can't
//! name gets the remote pace.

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
    fn the_local_pace_cuts_the_paste_shortcut_below_ten_milliseconds() {
        // ⌘ down, V down, V up, ⌘ up: three gaps.
        assert!(LOCAL_GAP * 3 < Duration::from_millis(10));
        assert_eq!(REMOTE_GAP * 3, Duration::from_millis(45));
    }
}
