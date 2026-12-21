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
