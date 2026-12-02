//! Labs › Dictate from menu bar: Start Dictation, or Stop Dictation while one
//! records. Choosing it drives the listener's own toggle, as the dictation
//! shortcut and `hex dictation toggle` do, so the dictation goes into the app
//! in front with the same sounds and indicator.

use objc2_foundation::NSString;

use super::STATUS_ITEM;
use crate::desktop::i18n::{menu_label as label, tr};

/// The row's title: Stop Dictation while a dictation records.
pub(super) fn title(recording: bool) -> String {
    if recording {
        label("Stop Dictation", tr("Stop dictation"))
    } else {
        label("Start Dictation", tr("Start dictation"))
    }
}

/// Shows the row while the lab is on, titled after the runtime's last
/// published dictation state, as the menu opens; hidden while it is off.
pub(super) fn refresh() {
    let on = crate::labs::dictation_menu();
    let recording = on
        && crate::macos_rune::runtime()
            .and_then(|runtime| runtime.published())
            .is_some_and(|published| published.dictating);
    let title = title(recording);
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        controller.dictate.setHidden(!on);
        if *controller.dictate_title.borrow() != title {
            controller.dictate.setTitle(&NSString::from_str(&title));
            controller.dictate_title.replace(title);
        }
    });
}

/// Dimmed while the listener can't take a dictation (Hex waits for setup,
/// or the listener stopped), as `hex dictation` refuses then.
pub(super) fn enabled() -> bool {
    crate::macos_rune::runtime()
        .and_then(|runtime| runtime.published())
        .is_some_and(|published| published.listener.running)
}
