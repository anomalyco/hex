//! Platform keycaps and feature gates shared by the contextual shortcuts.

use crate::labs::Feature;
use crate::rune_ui::Ui;
use crate::rune_ui::platform::Os;

pub(super) fn is_mac(ui: &Ui) -> bool {
    ui.platform.caps.os == Os::Macos
}

pub(super) fn is_linux(ui: &Ui) -> bool {
    ui.platform.caps.os == Os::Linux
}

pub(super) fn parts(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

pub(super) fn primary(ui: &Ui, key: &str) -> Vec<String> {
    vec![
        if is_mac(ui) { "⌘" } else { "Ctrl" }.to_owned(),
        key.to_owned(),
    ]
}

pub(super) fn shift(ui: &Ui) -> &'static str {
    if is_mac(ui) { "⇧" } else { "Shift" }
}

pub(super) fn enter(ui: &Ui) -> &'static str {
    if is_mac(ui) { "Return" } else { "Enter" }
}

#[cfg(hex_capture)]
pub(super) fn annotate_on(ui: &Ui) -> bool {
    ui.settings.capture.enabled
        && !crate::policy::Policy::current().locks(crate::policy::Lock::Annotate)
}

#[cfg(not(hex_capture))]
pub(super) fn annotate_on(_: &Ui) -> bool {
    false
}

pub(super) fn annotate_keys(ui: &Ui) -> Vec<String> {
    #[cfg(hex_capture)]
    {
        ui.settings.capture.hotkey.keycaps()
    }
    #[cfg(not(hex_capture))]
    {
        let _ = ui;
        Vec::new()
    }
}

pub(super) fn lab_on(ui: &Ui, feature: Feature) -> bool {
    feature.on(&ui.settings) && feature.managed().is_none()
}

pub(super) fn meetings_available(ui: &Ui) -> bool {
    crate::rune_ui::meetings::available(ui)
}
