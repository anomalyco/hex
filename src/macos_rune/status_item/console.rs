//! The Speech Model menu's Remote dictation row.
//!
//! A remote backend is a speech source without a `TranscriptionModelId`, so
//! the menu names its backend, model, and readiness on its own.

use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

use super::StatusItemTarget;
use super::add_item;
use crate::app_settings::AppSettings;
use crate::desktop::tray_menu::remote_menu_entry_for;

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
        "Remote dictation",
        sel!(selectConsoleModel:),
        mtm,
    );
    let separator = NSMenuItem::separatorItem(mtm);
    menu.addItem(&separator);
    item.setHidden(true);
    separator.setHidden(true);
    ConsoleMenuItem { item, separator }
}

/// Names, checks, or hides the Remote dictation row and its separator for
/// `settings`. Checks the Lab before reading Console's session file.
pub(super) fn update(console_item: &ConsoleMenuItem, settings: &AppSettings) {
    let Some(remote) = remote_menu_entry_for(settings) else {
        console_item.item.setHidden(true);
        console_item.separator.setHidden(true);
        return;
    };
    console_item.item.setHidden(false);
    console_item.separator.setHidden(false);
    console_item
        .item
        .setTitle(&NSString::from_str(&remote.title));
    console_item
        .item
        .setState(if remote.selected { 1 } else { 0 });
    console_item.item.setEnabled(remote.enabled);
}

/// Names and checks the Speech Model menu's Remote dictation row, or hides it
/// and its separator while the Lab is off. Sign-in, backend, model, and
/// readiness change with settings, not with the local model menu, so this runs
/// on every menu tick rather than the entry-change guard.
pub(in crate::macos_rune) fn update_console(settings: &AppSettings) {
    super::STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        update(&controller.model_console, settings);
    });
}
