//! Lazily supplied paste text, so the clipboard restore can tell whether the
//! app that took ⌘V ever asked for the dictation (#3369).
//!
//! With a plain write, a fixed timer decides when the user's old clipboard
//! returns, and an app that reads late (a busy Mac, an app stalled as ⌘V
//! arrives) gets the old clipboard instead of the dictation. Here the
//! clipboard only advertises the text; the pasteboard server asks Hex for it
//! when an app reads, and that request is what releases the restore. When no
//! request comes, the dictation is left on the clipboard as ordinary data.
//!
//! The trade-off: AppKit hands those requests to Hex's main thread, and serves
//! them only from the main run loop's default mode. A paste is offered lazily
//! only when the main loop is in that mode at paste time, and the wait for a
//! read gives up early once it leaves it, writing the text out so later reads
//! never depend on Hex. A read that arrives while the main thread is stalled
//! or tracking a menu still waits for it (AppKit allows such a request about
//! 20 s), so a slow read can now hold up the target's paste rather than hand
//! it the wrong text. If Hex exits (`_exit`) or crashes inside the window,
//! nothing can supply the text and the clipboard reads as empty.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardItemDataProvider, NSPasteboardType,
    NSPasteboardTypeString,
};
use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
use objc2_foundation::{NSArray, NSData, NSObject, NSString};

use super::{CLIPBOARD_MANAGER_MARKERS, write_items};

/// How long after ⌘V Hex waits for the target to ask for lazily supplied
/// text before it writes the text out and keeps it on the clipboard.
pub(super) const PASTE_READ_DEADLINE: Duration = Duration::from_secs(2);

/// How often the wait for a read rechecks the main run loop's mode.
const MODE_POLL: Duration = Duration::from_millis(50);

/// The supplier behind the clipboard's lazy text, tagged with its paste so a
/// finished paste releases only its own. A newer lazy paste replaces it.
static SUPPLIER: Mutex<Option<(u64, Retained<LazyText>)>> = Mutex::new(None);

struct LazyTextState {
    dictation: String,
    asked: SyncSender<()>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[ivars = LazyTextState]
    struct LazyText;

    unsafe impl NSObjectProtocol for LazyText {}

    unsafe impl NSPasteboardItemDataProvider for LazyText {
        /// The pasteboard server wants the text because some app is reading
        /// the clipboard: supply it, then wake the waiting restore.
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn supply(
            &self,
            _pasteboard: Option<&NSPasteboard>,
            item: &NSPasteboardItem,
            requested: &NSPasteboardType,
        ) {
            let state = self.ivars();
            item.setString_forType(&NSString::from_str(&state.dictation), requested);
            // A full channel already holds the news; a dropped receiver no
            // longer cares.
            let _ = state.asked.try_send(());
        }
    }
);

// SAFETY: the state is an immutable `String` and a `SyncSender`, both
// `Send + Sync`, and the superclass is a plain `NSObject`.
unsafe impl Send for LazyText {}
// SAFETY: as above; `supply` only reads the state.
unsafe impl Sync for LazyText {}

impl LazyText {
    fn with(dictation: &str, asked: SyncSender<()>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(LazyTextState {
            dictation: dictation.to_owned(),
            asked,
        });
        unsafe { msg_send![super(this), init] }
    }
}

/// A paste offered lazily: `asked` fires when an app reads it, and `id`
/// releases its supplier once the paste is over.
pub(super) struct LazyPaste {
    pub(super) asked: Receiver<()>,
    id: u64,
}

impl LazyPaste {
    /// Drops this paste's supplier, unless a newer lazy paste replaced it.
    pub(super) fn release(&self) {
        let mut supplier = SUPPLIER.lock().unwrap_or_else(|error| error.into_inner());
        if supplier.as_ref().is_some_and(|(id, _)| *id == self.id) {
            *supplier = None;
        }
    }
}

/// Whether AppKit can serve a lazy clipboard read right now: Hex's main run
/// loop is running in its default mode, not tracking a menu or a modal.
pub(super) fn reads_can_be_served() -> bool {
    let Some(main) = CFRunLoop::main() else {
        return false;
    };
    // SAFETY: a CoreFoundation constant that lives for the whole process.
    let default = unsafe { kCFRunLoopDefaultMode };
    match (main.current_mode(), default) {
        (Some(current), Some(default)) => *current == *default,
        _ => false,
    }
}

/// Offers `dictation` on the clipboard without writing it, next to Hex's
/// transient markers, so the first read can be heard.
pub(super) fn offer_lazily(clipboard: &NSPasteboard, dictation: &str) -> Result<LazyPaste> {
    static NEXT_ID: Mutex<u64> = Mutex::new(0);
    let (asked_tx, asked) = sync_channel(1);
    let supplier = LazyText::with(dictation, asked_tx);
    let item = NSPasteboardItem::new();
    let empty = NSData::new();
    let mut ready = CLIPBOARD_MANAGER_MARKERS
        .into_iter()
        .all(|marker| item.setData_forType(&empty, &NSString::from_str(marker)));
    let text_type = NSArray::from_slice(&[unsafe { NSPasteboardTypeString }]);
    ready &= item.setDataProvider_forTypes(ProtocolObject::from_ref(&*supplier), &text_type);
    if !ready {
        return Err(eyre!("could not prepare the transcript for the clipboard"));
    }
    let id = {
        let mut next = NEXT_ID.lock().unwrap_or_else(|error| error.into_inner());
        *next = next.wrapping_add(1);
        *next
    };
    *SUPPLIER.lock().unwrap_or_else(|error| error.into_inner()) = Some((id, supplier));
    super::this_mac::claim(clipboard);
    write_items(clipboard, &[item])?;
    Ok(LazyPaste { asked, id })
}

/// Waits until `deadline` for an app to read the lazy paste, returning
/// whether one did. It stops early, as unread, once `servable` says the main
/// loop can no longer answer a read.
pub(super) fn await_read(
    asked: &Receiver<()>,
    deadline: Instant,
    servable: impl Fn() -> bool,
) -> bool {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match asked.recv_timeout(left.min(MODE_POLL)) {
            Ok(()) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) if left <= MODE_POLL || !servable() => return false,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_ends_the_wait_and_silence_or_a_busy_main_loop_does_not_count() {
        let (tx, asked) = sync_channel(1);
        tx.try_send(()).unwrap();
        let soon = Instant::now() + Duration::from_secs(5);
        assert!(await_read(&asked, soon, || true), "read");

        let started = Instant::now();
        assert!(!await_read(
            &asked,
            started + Duration::from_millis(120),
            || true
        ));
        assert!(
            started.elapsed() >= Duration::from_millis(100),
            "waited out"
        );

        let started = Instant::now();
        assert!(!await_read(
            &asked,
            started + Duration::from_secs(5),
            || false
        ));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "a main loop that can't answer ends the wait early"
        );

        drop(tx);
        assert!(!await_read(
            &asked,
            Instant::now() + Duration::from_secs(5),
            || true
        ));
    }
}
