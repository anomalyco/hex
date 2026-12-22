//! macOS main-window presentation and clipboard-copy helpers for the Rune host.

use std::thread;

use color_eyre::eyre::Result;
use objc2_app_kit::NSApplication;
use objc2_foundation::MainThreadMarker;

use super::{Request, WINDOW, runtime, set_dock_icon_visible, wake_pump, with_window};
use crate::rune_ui::{Destination, Ui};

pub(super) fn window_visible() -> bool {
    WINDOW.get().is_some_and(rune::AppHandle::is_visible)
}

/// Opens the window at `destination`, in front of the app that was active.
pub(super) fn show(window: &rune::AppHandle<Ui>, destination: Destination) {
    window.update(move |ui, tx| crate::rune_ui::show(ui, destination, tx));
    bring_forward(window);
}

/// Opens the window on General with the Vocabulary sheet, adding a focused
/// term row when new_term says so (Labs › Vocabulary menu).
pub(super) fn show_vocabulary(window: &rune::AppHandle<Ui>, new_term: bool) {
    window.update(move |ui, tx| {
        crate::rune_ui::show(ui, Destination::Settings, tx);
        if new_term {
            crate::rune_ui::vocabulary::open_new_term(ui, tx);
        } else {
            crate::rune_ui::vocabulary::open(ui);
        }
    });
    bring_forward(window);
}

/// Opens the window where its footer shows the update check's outcome.
pub(super) fn show_update_check(window: &rune::AppHandle<Ui>) {
    window.update(|ui, _| crate::rune_ui::update_check_asked(ui));
    show(window, Destination::Settings);
}

/// Opens the window in front, from the main thread.
pub(crate) fn bring_window_forward() {
    with_window(bring_forward);
}

#[cfg(hex_capture)]
pub(crate) fn open_paste_history() {
    with_window(|window| {
        window.update(crate::rune_ui::show_all_history);
        bring_forward(window);
    });
}

#[cfg(hex_capture)]
pub(crate) fn open_routing_rules() {
    with_window(|window| show(window, Destination::RoutingRules));
}

pub(super) fn spawn_clipboard_copy(
    what: &'static str,
    render: impl FnOnce() -> Result<String> + Send + 'static,
) {
    let spawned = thread::Builder::new()
        .name("hex-meeting-copy".into())
        .spawn(move || {
            let copied = objc2::rc::autoreleasepool(|_| {
                let markdown = render()?;
                arboard::Clipboard::new()?.set_text(markdown)?;
                Ok::<(), color_eyre::Report>(())
            });
            if let Err(error) = copied {
                tracing::warn!(%error, "could not copy {what}");
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not spawn worker to copy {what}");
    }
}

pub(super) fn bring_forward(window: &rune::AppHandle<Ui>) {
    // An open window always shows the Dock icon: hiding it
    // would deactivate Hex and drop the window behind other apps.
    set_dock_icon_visible(true);
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        app.activate();
    }
    window.open();
    wake_pump();
    if let Some(runtime) = runtime() {
        let _ = runtime.send(Request::ReloadSettings);
    }
}

/// The main window's size and AppKit policy, applied to `app` before it
/// makes the window.
///
/// The window always opens on the active Space: a closed window is only
/// ordered out, and AppKit keeps it on the Space it was last shown on, so
/// reopening it from the menu bar would switch back there. Setting the
/// collection behavior replaces AppKit's own, so the resizable window names
/// `FullScreenPrimary` itself (green button, ⌃⌘F). The first-run tour
/// (`fixed`) keeps one size, which tiling window managers float, and its
/// `FullScreenNone` keeps it out of full screen.
///
/// Order matters: `window_options` resets Rune's `MacWindowOptions`, so it
/// runs before `macos_window`, or the tour would lose its collection
/// behavior.
pub(super) fn window_policy<S: 'static>(mut app: rune::App<S>, fixed: bool) -> rune::App<S> {
    if fixed {
        app = app.window_options(crate::rune_ui::fixed_window());
    }
    app.macos_window(
        rune::MacWindowOptions::default().collection_behavior(collection_behavior(fixed)),
    )
}

fn collection_behavior(fixed: bool) -> usize {
    use objc2_app_kit::NSWindowCollectionBehavior as Behavior;
    let full_screen = if fixed {
        Behavior::FullScreenNone
    } else {
        Behavior::FullScreenPrimary
    };
    Behavior::MoveToActiveSpace.0 | full_screen.0
}

#[cfg(test)]
mod tests {
    use objc2_app_kit::NSWindowCollectionBehavior as Behavior;

    use super::window_policy;

    /// The collection behavior and resizability the window would be made with.
    fn made_with(fixed: bool) -> (usize, bool) {
        let app = rune::App::new(rune::AppSpec::new(
            "test",
            (100.0, 100.0),
            || (),
            |_, _| rune::el(),
        ));
        let app = window_policy(app, fixed);
        let behavior = app.macos_window.window_collection_behavior().unwrap_or(0);
        (behavior, app.window_options.resizable)
    }

    #[test]
    fn the_window_goes_full_screen_but_the_first_run_tour_does_not() {
        let (window, resizable) = made_with(false);
        assert!(resizable);
        assert_ne!(window & Behavior::MoveToActiveSpace.0, 0);
        assert_ne!(window & Behavior::FullScreenPrimary.0, 0);
        assert_eq!(window & Behavior::FullScreenNone.0, 0);

        let (tour, resizable) = made_with(true);
        assert!(!resizable);
        assert_ne!(tour & Behavior::MoveToActiveSpace.0, 0);
        assert_ne!(tour & Behavior::FullScreenNone.0, 0);
        assert_eq!(tour & Behavior::FullScreenPrimary.0, 0);
    }
}
