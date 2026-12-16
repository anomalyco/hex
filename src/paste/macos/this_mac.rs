//! Universal Clipboard offers every ordinary clipboard write to the user's
//! nearby Apple devices (#4087). Hex's transient writes (the paste itself and
//! Annotate's sheet and summary) are claimed for this Mac only, so they never
//! reach another device. A restore puts a copy Universal Clipboard brought
//! from another device back for this Mac only too, so the Mac never offers
//! that device its own copy again. Everything else comes back as an ordinary
//! entry: when the clipboard is this-Mac-only and another device pastes what
//! this Mac last offered, macOS serves it nothing.

use color_eyre::eyre::{Result, eyre};
use objc2_app_kit::{NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem};
use objc2_foundation::{NSData, NSString};

use super::{ClipboardSnapshot, write_items};

/// The marker Universal Clipboard puts on a copy it brought from another
/// device.
pub(super) const REMOTE_CLIPBOARD_TYPE: &str = "com.apple.is-remote-clipboard";

/// Empties the clipboard so that what is written next stays on this Mac, and
/// returns Hex's new change count, as `clearContents` does.
pub(crate) fn claim(clipboard: &NSPasteboard) -> isize {
    clipboard.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly)
}

/// Whether `snapshot` is a copy Universal Clipboard brought from another
/// device.
pub(super) fn came_from_another_device(snapshot: &ClipboardSnapshot) -> bool {
    snapshot
        .items
        .iter()
        .flatten()
        .any(|flavor| flavor.data_type.eq_ignore_ascii_case(REMOTE_CLIPBOARD_TYPE))
}

/// Puts `snapshot` back on the clipboard: for this Mac only when it came from
/// another device, and as an ordinary entry otherwise.
pub(super) fn restore(clipboard: &NSPasteboard, snapshot: &ClipboardSnapshot) -> Result<()> {
    let mut items = Vec::with_capacity(snapshot.items.len());
    for flavors in &snapshot.items {
        let item = NSPasteboardItem::new();
        let mut written = 0_usize;
        for flavor in flavors {
            let data = NSData::with_bytes(&flavor.data);
            if item.setData_forType(&data, &NSString::from_str(&flavor.data_type)) {
                written += 1;
            } else {
                tracing::debug!(data_type = %flavor.data_type, "skipping a clipboard format AppKit refused");
            }
        }
        if written > 0 {
            items.push(item);
        } else if !flavors.is_empty() {
            return Err(eyre!("could not restore a clipboard item"));
        }
    }
    if came_from_another_device(snapshot) {
        claim(clipboard);
    } else {
        clipboard.clearContents();
    }
    if items.is_empty() {
        return Ok(());
    }
    write_items(clipboard, &items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paste::macos::tests::PASTEBOARD_TEST;
    use crate::paste::macos::{ClipboardFlavor, capture_clipboard};

    fn flavor(data_type: &str, data: &[u8]) -> ClipboardFlavor {
        ClipboardFlavor {
            data_type: data_type.to_string(),
            data: data.to_vec(),
        }
    }

    #[test]
    fn only_a_copy_marked_by_universal_clipboard_came_from_another_device() {
        let local = ClipboardSnapshot {
            items: vec![vec![flavor("public.utf8-plain-text", b"mac copy")]],
        };
        let remote = ClipboardSnapshot {
            items: vec![vec![
                flavor("public.utf8-plain-text", b"iphone copy"),
                flavor(REMOTE_CLIPBOARD_TYPE, b""),
            ]],
        };
        assert!(!came_from_another_device(&local));
        assert!(came_from_another_device(&remote));
        assert!(!came_from_another_device(&ClipboardSnapshot {
            items: vec![]
        }));
    }

    #[test]
    fn a_copy_from_another_device_comes_back_with_its_marker() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        let remote = ClipboardSnapshot {
            items: vec![vec![
                flavor("public.utf8-plain-text", b"iphone copy"),
                flavor(REMOTE_CLIPBOARD_TYPE, b""),
            ]],
        };
        restore(&clipboard, &remote).unwrap();
        let restored = capture_clipboard(&clipboard).unwrap();
        assert!(came_from_another_device(&restored));
        assert!(restored.items[0].contains(&flavor("public.utf8-plain-text", b"iphone copy")));
    }
}
