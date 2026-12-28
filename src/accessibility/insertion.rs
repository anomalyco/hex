//! The text just around another app's insertion point, for Labs › Fit
//! dictation to the cursor: a little before the selection a paste replaces
//! and a little after it, read as the paste commits. Nothing here saves or
//! logs the text.

use super::{
    CfRange, copy_element, copy_number, copy_range, copy_text_for_range, foreign_application,
    is_secure_text_field,
};
use crate::dictation::caret_text::{CaretText, Keep};

/// How much text before and after the selection the fit reads, in UTF-16
/// units: enough to see how the sentence around the cursor ends and goes on.
const MAX_BEFORE: isize = 200;
const MAX_AFTER: isize = 40;

/// The text before and after the focused text element's selection. Unlike
/// [`super::text_around_caret`], an empty field reads as empty parts rather
/// than `None`, so `None` always means the app didn't say: no focused text
/// element, a secure field, no selection or length, or a part it named but
/// would not read. `selected` is always empty; the paste replaces it.
pub fn text_at_insertion(pid: i32) -> Option<CaretText> {
    let application = foreign_application(pid)?;
    let focused = copy_element(&application, c"AXFocusedUIElement")?;
    if is_secure_text_field(&focused) {
        return None;
    }
    let selection = copy_range(&focused, c"AXSelectedTextRange")?;
    if selection.location < 0 || selection.length < 0 {
        return None;
    }
    let total = copy_number(&focused, c"AXNumberOfCharacters")?;
    let selection_end = selection.location.checked_add(selection.length)?;
    if selection_end as i64 > total {
        return None;
    }
    let mut caret = CaretText::default();
    if selection.location > 0 {
        let location = selection.location.saturating_sub(MAX_BEFORE);
        caret.before = copy_text_for_range(
            &focused,
            CfRange {
                location,
                length: selection.location - location,
            },
            Keep::Tail,
        )?;
    }
    if total > selection_end as i64 {
        let length = (total - selection_end as i64).min(MAX_AFTER as i64) as isize;
        caret.after = copy_text_for_range(
            &focused,
            CfRange {
                location: selection_end,
                length,
            },
            Keep::Head,
        )?;
    }
    Some(caret)
}
