//! The Speech Model menu's OpenCode Console row.
//!
//! General's Console card is a speech source without a `TranscriptionModelId`,
//! so the menu names and checks it on its own.

use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

use super::StatusItemTarget;
use super::add_item;
use crate::app_settings::AppSettings;
use crate::desktop::tray_menu::console_menu_entry;

/// The Speech Model menu's OpenCode Console row and the separator below it,
/// hidden together while Labs › OpenCode Console dictation is off so no
/// dangling separator sits at the top of the menu.
pub(super) struct ConsoleMenuItem {
    item: Retained<NSMenuItem>,
    separator: Retained<NSMenuItem>,
}

/// Adds the Console row and its separator above the local models, hidden until
/// an update sees Labs › OpenCode Console dictation on.
pub(super) fn install(
    menu: &NSMenu,
    target: &StatusItemTarget,
    mtm: MainThreadMarker,
) -> ConsoleMenuItem {
    let item = add_item(
        menu,
        target,
        "OpenCode Console",
        sel!(selectConsoleModel:),
        mtm,
    );
    let separator = NSMenuItem::separatorItem(mtm);
    menu.addItem(&separator);
    item.setHidden(true);
    separator.setHidden(true);
    ConsoleMenuItem { item, separator }
}

/// Names, checks, or hides the Console row and its separator for `settings`.
/// Checks the Lab before reading Console's session file.
pub(super) fn update(console_item: &ConsoleMenuItem, settings: &AppSettings) {
    if !crate::app_settings::console_dictation_available(settings) {
        console_item.item.setHidden(true);
        console_item.separator.setHidden(true);
        return;
    }
    let console = console_menu_entry(settings, console_signed_in());
    console_item.item.setHidden(false);
    console_item.separator.setHidden(false);
    console_item
        .item
        .setTitle(&NSString::from_str(&console.title));
    console_item
        .item
        .setState(if console.selected { 1 } else { 0 });
    console_item.item.setEnabled(console.enabled);
}

/// Whether a Console session is saved locally. Reads the session store only:
/// no token refresh and no network request.
fn console_signed_in() -> bool {
    crate::console::shared()
        .ok()
        .and_then(|console| console.session_info())
        .is_some()
}

/// Whether the menu bar's Console row can select Console directly. Checks the
/// Lab before reading Console's session file.
pub(in crate::macos_rune) fn console_menu_ready(settings: &AppSettings) -> bool {
    crate::app_settings::console_dictation_available(settings)
        && crate::desktop::tray_menu::console_menu_ready(settings, console_signed_in())
}

/// Names and checks the Speech Model menu's Console row, or hides it and its
/// separator while the Lab is off. Sign-in and the chosen Console model change
/// with settings, not with the local model menu, so this runs on every menu
/// tick rather than the entry-change guard.
pub(in crate::macos_rune) fn update_console(settings: &AppSettings) {
    super::STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        update(&controller.model_console, settings);
    });
}
