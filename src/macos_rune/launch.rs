//! Whether the window opens when Hex starts. macOS tells a login-item launch
//! apart in the open-application Apple event, so Launch at login starts Hex
//! quietly in the menu bar even with the Dock icon shown (#1321).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::sel;
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};

use super::MenuTarget;

const OPEN_APPLICATION: u32 = u32::from_be_bytes(*b"oapp");
const PROP_DATA: u32 = u32::from_be_bytes(*b"prdt");
const LAUNCHED_AS_LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");

/// What the window does when Hex starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum LaunchWindow {
    /// Setup needs the user, or the menu bar can't bring the window back.
    Open,
    /// The Dock icon is shown: open, unless macOS started Hex at login.
    OpenUnlessLoginItem,
    /// Menu-bar only.
    Quiet,
}

impl LaunchWindow {
    /// `hidden` is `hex app --hidden`: menu-bar only, as on Linux and
    /// Windows, even before setup, since the menu bar opens the window.
    /// start_in_menu_bar is Labs > Start in the menu bar: a set-up launch
    /// stays windowless even with the Dock icon shown, and only the menu bar
    /// opens the window. Setup and the first-run tour still open it, since
    /// there would be nothing to open Hex from.
    pub(crate) fn decide(
        hidden: bool,
        start_in_menu_bar: bool,
        show_dock_icon: bool,
        setup_ready: bool,
        onboarding_completed: bool,
        status_item_available: bool,
    ) -> Self {
        if !status_item_available {
            Self::Open
        } else if hidden {
            Self::Quiet
        } else if !setup_ready || !onboarding_completed {
            Self::Open
        } else if start_in_menu_bar {
            Self::Quiet
        } else if show_dock_icon {
            Self::OpenUnlessLoginItem
        } else {
            Self::Quiet
        }
    }

    pub(crate) fn opens(self, launched_as_login_item: bool) -> bool {
        match self {
            Self::Open => true,
            Self::OpenUnlessLoginItem => !launched_as_login_item,
            Self::Quiet => false,
        }
    }
}

/// Set by a launch that didn't open the window, until Hex's first
/// activation, which macOS sends with the launch and must not open it (see
/// [`super::activation`]).
static LAUNCH_ACTIVATION_IGNORED: AtomicBool = AtomicBool::new(false);

/// What this launch decided for the window, so the launch's own
/// applicationDidFinishLaunching: handler (inside the loop) can act on it.
static AT_LAUNCH: AtomicU8 = AtomicU8::new(0);

/// Remembers the window's decision before the loop runs.
pub(super) fn remember(window: LaunchWindow) {
    AT_LAUNCH.store(window as u8, Ordering::Relaxed);
}

/// What this launch decided for the window.
pub(super) fn at_launch() -> LaunchWindow {
    match AT_LAUNCH.load(Ordering::Relaxed) {
        1 => LaunchWindow::OpenUnlessLoginItem,
        2 => LaunchWindow::Quiet,
        _ => LaunchWindow::Open,
    }
}

/// A launch that kept the window closed still gets one activation from
/// macOS; ignore it so the window stays closed until the person asks.
pub(super) fn ignore_launch_activation() {
    LAUNCH_ACTIVATION_IGNORED.store(true, Ordering::Relaxed);
}

/// Calls the target's `applicationDidFinishLaunching:` once AppKit has
/// started. Register before the loop runs.
pub(super) fn observe_launch(target: &MenuTarget) {
    // SAFETY: the target outlives the observer (kept in LAUNCH, then PUMP,
    // for the app's life), and the selector matches its method.
    unsafe {
        let _: () = msg_send![
            &*objc2_foundation::NSNotificationCenter::defaultCenter(),
            addObserver: target,
            selector: sel!(applicationDidFinishLaunching:),
            name: objc2_app_kit::NSApplicationDidFinishLaunchingNotification,
            object: std::ptr::null::<AnyObject>(),
        ];
    }
}

/// Whether macOS started Hex as a login item. Valid only while AppKit
/// finishes launching, inside the open-application Apple event.
pub(super) fn launched_as_login_item() -> bool {
    let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else {
        return false;
    };
    // SAFETY: `eventID` and `paramDescriptorForKeyword:` take and return
    // four-character codes and an optional descriptor, as declared here.
    let (event_id, data): (u32, Option<Retained<NSAppleEventDescriptor>>) = unsafe {
        (
            msg_send![&*event, eventID],
            msg_send![&*event, paramDescriptorForKeyword: PROP_DATA],
        )
    };
    let login_item = event_id == OPEN_APPLICATION
        && data.is_some_and(|data| data.enumCodeValue() == LAUNCHED_AS_LOGIN_ITEM);
    if login_item {
        ignore_launch_activation();
    }
    login_item
}

/// Whether this activation is the one the launch brought; true once.
pub(super) fn take_ignored_launch_activation() -> bool {
    LAUNCH_ACTIVATION_IGNORED.swap(false, Ordering::Relaxed)
}
