//! The focus a Paste Last or Annotate paste was asked for, checked again
//! before each keystroke reaches the app.
//!
//! Unlike [`super::PasteFocus`], which needs a readable field for Labs ›
//! Learn from corrections, this reads the focused window and field apart:
//! Electron and Chromium apps name their focused window but no focused field
//! until an assistive app turns their web tree on, and still take a normal
//! paste (#4294). Identity only, never a title or a value.

use super::{CFEqual, CfObject, copy_element, foreign_application};

pub(crate) struct PasteTarget {
    application: CfObject,
    window: Option<CfObject>,
    field: Option<CfObject>,
}

// SAFETY: these immutable Core Foundation references are owned by one target
// token. Moving it transfers ownership to the output worker; no AppKit object
// or thread-affine UI state is used, and it isn't Sync.
unsafe impl Send for PasteTarget {}

impl PasteTarget {
    /// `None` for Hex itself or an app with no Accessibility element.
    pub(crate) fn capture(pid: i32) -> Option<Self> {
        let application = foreign_application(pid)?;
        Some(Self {
            window: copy_element(&application, c"AXFocusedWindow"),
            field: copy_element(&application, c"AXFocusedUIElement"),
            application,
        })
    }

    /// Whether every focused element named at capture is still the one in
    /// focus. One the app didn't name then stays unchecked, so a field that
    /// appears later (another reader turning a Chromium tree on) doesn't
    /// cancel the paste.
    pub(crate) fn unchanged(&self) -> bool {
        [
            (c"AXFocusedWindow", &self.window),
            (c"AXFocusedUIElement", &self.field),
        ]
        .into_iter()
        .all(|(attribute, before)| {
            still_focused(
                before.as_ref(),
                || copy_element(&self.application, attribute),
                // SAFETY: both references are retained AXUIElements.
                |now, before| unsafe { CFEqual(now.0, before.0) != 0 },
            )
        })
    }
}

/// An element named at capture must still be focused and equal; one that
/// wasn't named is not checked.
fn still_focused<T>(
    before: Option<&T>,
    now: impl FnOnce() -> Option<T>,
    same: impl FnOnce(&T, &T) -> bool,
) -> bool {
    before.is_none_or(|before| now().is_some_and(|now| same(&now, before)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(before: Option<i32>, now: Option<i32>) -> bool {
        still_focused(before.as_ref(), || now, |a, b| a == b)
    }

    #[test]
    fn a_named_window_must_stay_the_focused_one() {
        assert!(holds(Some(1), Some(1)));
        assert!(!holds(Some(1), Some(2)), "another window of the same app");
        assert!(!holds(Some(1), None), "the window closed");
    }

    #[test]
    fn a_field_the_app_did_not_name_is_not_checked() {
        assert!(holds(None, None));
        assert!(holds(None, Some(7)), "a field that appears later");
    }

    #[test]
    fn hex_is_never_a_paste_target() {
        assert!(PasteTarget::capture(std::process::id() as i32).is_none());
    }
}
