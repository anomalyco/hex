//! Which adapter reads which call app.
//!
//! A call is known the way meeting detection knows it: a desktop app by its
//! canonical bundle id, a call on a web page by the page's host. Reading
//! another app is one line in [`ADAPTERS`]. Each app's adapter is written
//! against a live read of that app's own windows: Slack's desktop app, and
//! on Windows the installed Google Meet app (Labs › Google Meet speaker
//! names).

use super::adapter::CallAppAdapter;
use super::{meet, slack};

/// A call app, by the key meeting detection gives its calls.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CallApp<'a> {
    /// A desktop app, by its canonical bundle id (`us.zoom.xos`).
    Bundle(&'a str),
    /// A call on a web page, in whichever browser, by the page's host as a
    /// site key: lowercase, without `www.` (`meet.google.com`).
    Site(&'a str),
}

/// Every call app Hex can read. An app known by several keys, as a desktop
/// app and as a page, is listed under each.
const ADAPTERS: &[(CallApp<'static>, &dyn CallAppAdapter)] = &[
    (CallApp::Bundle(slack::BUNDLE_ID), &slack::ADAPTER),
    (CallApp::Site(meet::SITE), &meet::ADAPTER),
];

/// The adapter that reads `app`, when Hex can read it at all.
pub fn adapter_for(app: CallApp<'_>) -> Option<&'static dyn CallAppAdapter> {
    registered(ADAPTERS, app)
}

/// The Chromium browsers, by canonical bundle id, that install web apps such
/// as Google Meet in windows of their own.
const CHROMIUM_BROWSERS: &[&str] = &[
    "com.google.Chrome",
    "com.microsoft.edgemac",
    "com.brave.Browser",
];

/// The call app Hex reads while the app with canonical id `bundle_id` holds
/// the microphone, and its adapter: the app itself when Hex can read it, or
/// else, for a Chromium browser while `meet_app` is on, the Google Meet app it may
/// have installed. Nothing when neither can be read.
pub fn call_app_in(
    bundle_id: &'static str,
    meet_app: bool,
) -> Option<(CallApp<'static>, &'static dyn CallAppAdapter)> {
    let own = CallApp::Bundle(bundle_id);
    if let Some(adapter) = adapter_for(own) {
        return Some((own, adapter));
    }
    if !meet_app || !CHROMIUM_BROWSERS.contains(&bundle_id) {
        return None;
    }
    let installed = CallApp::Site(meet::SITE);
    Some((installed, adapter_for(installed)?))
}

/// Optional tile-root predicate enabling 100 ms cached leaf polling for `app`
/// (macOS, whose Accessibility client keeps element handles between looks).
#[cfg(target_os = "macos")]
pub fn tile_predicate(app: CallApp<'_>) -> Option<fn(&crate::accessibility::tree::Node) -> bool> {
    match app {
        CallApp::Bundle(slack::BUNDLE_ID) => Some(slack::is_tile_node),
        _ => None,
    }
}

/// How a Windows look finds `app`'s call tiles: by what their DOM ids
/// hold, for an app whose page is too big to read whole, or as the whole
/// small page of the windows that are the app's own. Nothing for an app no
/// Windows look can find tiles in.
#[cfg(target_os = "windows")]
pub fn uia_anchor(app: CallApp<'_>) -> Option<crate::accessibility::uia::Find> {
    use crate::accessibility::uia::Find;
    match app {
        CallApp::Bundle(slack::BUNDLE_ID) => Some(Find::DomId(slack::TILE_ID)),
        CallApp::Site(meet::SITE) => Some(Find::PageOfWindowsTitled(meet::is_app_window)),
        _ => None,
    }
}

fn registered<'a>(
    adapters: &[(CallApp<'_>, &'a dyn CallAppAdapter)],
    app: CallApp<'_>,
) -> Option<&'a dyn CallAppAdapter> {
    let (_, adapter) = adapters.iter().find(|(known, _)| *known == app)?;
    Some(*adapter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accessibility::tree::Snapshot;
    use crate::meeting::speakers::adapter::Observation;
    use crate::meeting::speakers::evidence::Untrusted;

    fn desktop(_: &Snapshot) -> Observation {
        Observation::NoCallWindow
    }

    fn page(_: &Snapshot) -> Observation {
        Observation::Untrusted(Untrusted::WindowHidden)
    }

    /// Two apps, as they would be listed: one on the desktop, one on two
    /// hosts.
    const TWO: &[(CallApp<'static>, &dyn CallAppAdapter)] = &[
        (CallApp::Bundle("com.example.calls"), &desktop),
        (CallApp::Site("calls.example.com"), &page),
        (CallApp::Site("calls.example.org"), &page),
    ];

    fn read_by(app: CallApp<'_>) -> Option<Observation> {
        registered(TWO, app).map(|adapter| adapter.observe(&Snapshot::default()))
    }

    #[test]
    fn an_app_is_read_by_the_adapter_listed_under_its_key() {
        assert_eq!(
            read_by(CallApp::Bundle("com.example.calls")),
            Some(desktop(&Snapshot::default()))
        );
        for host in ["calls.example.com", "calls.example.org"] {
            assert_eq!(
                read_by(CallApp::Site(host)),
                Some(page(&Snapshot::default())),
                "{host}"
            );
        }
    }

    #[test]
    fn an_app_nobody_listed_is_not_read() {
        for unlisted in [
            CallApp::Bundle("com.example.browser"),
            CallApp::Site("example.com"),
            // A bundle id is not a host, nor a host a bundle id, even when
            // the text is the same.
            CallApp::Site("com.example.calls"),
            CallApp::Bundle("calls.example.com"),
            // Keys are detection's own, compared as they are.
            CallApp::Bundle("com.example.Calls"),
            CallApp::Site("www.calls.example.com"),
        ] {
            assert_eq!(read_by(unlisted), None, "{unlisted:?}");
        }
        assert!(adapter_for(CallApp::Bundle("invalid.hex.no-such-call-app")).is_none());
        assert!(adapter_for(CallApp::Site("no-such-call-app.invalid")).is_none());
    }

    #[test]
    fn a_browser_is_read_as_the_meet_app_only_while_its_lab_is_on() {
        let slack = CallApp::Bundle(slack::BUNDLE_ID);
        for meet_app in [false, true] {
            let (app, _) = call_app_in(slack::BUNDLE_ID, meet_app).unwrap();
            assert_eq!(app, slack, "{meet_app}");
        }
        for &browser in CHROMIUM_BROWSERS {
            assert!(call_app_in(browser, false).is_none(), "{browser}");
            let (app, _) = call_app_in(browser, true).unwrap();
            assert_eq!(app, CallApp::Site(meet::SITE), "{browser}");
        }
        for other in [
            "us.zoom.xos",
            "org.mozilla.firefox",
            "com.apple.Safari",
            "invalid.hex.no-such-call-app",
            "",
        ] {
            assert!(call_app_in(other, true).is_none(), "{other}");
        }
    }

    #[test]
    fn no_app_is_listed_twice() {
        for (index, (app, _)) in ADAPTERS.iter().enumerate() {
            let earlier = ADAPTERS[..index].iter().any(|(known, _)| known == app);
            assert!(!earlier, "{app:?} is listed twice");
        }
    }
}
