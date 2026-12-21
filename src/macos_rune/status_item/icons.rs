//! Selective SF Symbol icons for Hex's macOS menu bar (`NSMenuItem`) and
//! red-tinted Hex logo styling while screen recording is active.
//!
//! Only rows that carry a meaningful visual cue get a symbol. `More Capture`,
//! `View History`, `Settings…`, `Check for Updates…` and `Quit Hex`
//! intentionally have none: they stay plain text like most items in macOS's
//! own menus, so the few icons that do appear stand out.

use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSImage, NSImageSymbolConfiguration, NSMenuItem, NSStatusBarButton};
use objc2_foundation::NSString;

/// An SF Symbol for a menu bar action item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MenuIcon {
    RecordMeeting,
    StopMeeting,
    MuteMicrophone,
    UnmuteMicrophone,
    CopySection,
    Dictate,
    PauseHex,
    ResumeHex,
    Annotate,
    PasteLast,
    CopyAudio,
    CopyRecent,
    CopyTranscript,
    SpeechModel,
    Vocabulary,
    TakeScreenshot,
    CaptureArea,
    CaptureWindow,
    CaptureScreen,
    CopyText,
    RecordScreen,
    StopScreenRecording,
    RestoreCapture,
    ScreenshotHistory,
    OpenFolder,
}

impl MenuIcon {
    /// The SF Symbols name for this item.
    pub(super) fn symbol_name(self) -> &'static str {
        match self {
            Self::RecordMeeting => "mic",
            Self::StopMeeting => "stop.circle",
            Self::MuteMicrophone => "mic.slash",
            Self::UnmuteMicrophone => "mic",
            Self::CopySection => "list.bullet",
            Self::Dictate => "waveform",
            Self::PauseHex => "pause.circle",
            Self::ResumeHex => "play.circle",
            Self::Annotate => "pencil.tip.crop.circle",
            Self::PasteLast => "doc.on.clipboard",
            Self::CopyAudio => "waveform.circle",
            Self::CopyRecent => "clock.arrow.circlepath",
            Self::CopyTranscript => "text.alignleft",
            Self::SpeechModel => "waveform.badge.mic",
            Self::Vocabulary => "text.book.closed",
            Self::TakeScreenshot => "viewfinder",
            Self::CaptureArea => "rectangle.dashed",
            Self::CaptureWindow => "macwindow",
            Self::CaptureScreen => "display",
            Self::CopyText => "text.viewfinder",
            Self::RecordScreen => "video",
            Self::StopScreenRecording => "stop.circle.fill",
            Self::RestoreCapture => "arrow.uturn.backward.square",
            Self::ScreenshotHistory => "clock.arrow.circlepath",
            Self::OpenFolder => "folder",
        }
    }
}

/// Creates the symbol image for `icon`, or `None` when macOS lacks the
/// symbol (or the symbol catalog is unavailable). Never panics.
///
/// Every icon is a template image so AppKit tints it for the menu's
/// appearance. `StopScreenRecording` instead takes a red hierarchical tint
/// when supported, falling back to a plain template symbol.
pub(super) fn image(icon: MenuIcon) -> Option<Retained<NSImage>> {
    let name = NSString::from_str(icon.symbol_name());
    let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, None)?;
    if icon == MenuIcon::StopScreenRecording
        && let Some(tinted) = symbol.imageWithSymbolConfiguration(
            &NSImageSymbolConfiguration::configurationWithHierarchicalColor(
                &NSColor::systemRedColor(),
            ),
        )
    {
        tinted.setTemplate(false);
        return Some(tinted);
    }
    symbol.setTemplate(true);
    Some(symbol)
}

/// Sets `item`'s image to `icon`'s symbol, or clears it when `icon` is `None`
/// or unavailable.
pub(super) fn apply_icon(item: &NSMenuItem, icon: Option<MenuIcon>) {
    item.setImage(icon.and_then(image).as_deref());
}

/// Tints the menu bar's idle Hex template logo red while screen recording is
/// active, and restores the normal menu bar tint otherwise. Only template
/// images respond to the content tint, so no extra indicator is drawn.
pub(super) fn apply_recording_tint(button: &NSStatusBarButton, red: bool) {
    button.setContentTintColor(red.then(NSColor::systemRedColor).as_deref());
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY_ICON: [MenuIcon; 25] = [
        MenuIcon::RecordMeeting,
        MenuIcon::StopMeeting,
        MenuIcon::MuteMicrophone,
        MenuIcon::UnmuteMicrophone,
        MenuIcon::CopySection,
        MenuIcon::Dictate,
        MenuIcon::PauseHex,
        MenuIcon::ResumeHex,
        MenuIcon::Annotate,
        MenuIcon::PasteLast,
        MenuIcon::CopyAudio,
        MenuIcon::CopyRecent,
        MenuIcon::CopyTranscript,
        MenuIcon::SpeechModel,
        MenuIcon::Vocabulary,
        MenuIcon::TakeScreenshot,
        MenuIcon::CaptureArea,
        MenuIcon::CaptureWindow,
        MenuIcon::CaptureScreen,
        MenuIcon::CopyText,
        MenuIcon::RecordScreen,
        MenuIcon::StopScreenRecording,
        MenuIcon::RestoreCapture,
        MenuIcon::ScreenshotHistory,
        MenuIcon::OpenFolder,
    ];

    #[test]
    fn every_variant_names_a_symbol() {
        for icon in EVERY_ICON {
            let name = icon.symbol_name();
            assert!(!name.is_empty(), "{icon:?} has no symbol name");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.'),
                "{icon:?} symbol name {name:?} is not a valid SF Symbol identifier"
            );
        }
    }

    #[test]
    fn every_symbol_resolves_to_a_valid_image() {
        for icon in EVERY_ICON {
            let symbol = image(icon)
                .unwrap_or_else(|| panic!("{icon:?} ({}) did not resolve", icon.symbol_name()));
            assert!(
                symbol.isValid(),
                "{icon:?} ({}) resolved to an invalid image",
                icon.symbol_name()
            );
        }
    }
}
