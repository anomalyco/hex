use std::ffi::{c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use color_eyre::eyre::{Result, eyre};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSData, NSString};

use super::clipboard_restore::{
    CLIPBOARD_RESTORE_DELAY, ClipboardRestore as SharedClipboardRestore, RestoreDecision,
};
#[cfg(hex_capture)]
use super::recent;
use super::settle::PasteSettleGate;
use crate::continuation::{Continuation, InputActivity};
use crate::keyboard;

mod audio;
mod chromium;
mod promise;

pub(crate) fn audio_fits_wav_cap(sample_count: usize) -> bool {
    audio::fits_wav_cap(sample_count)
}

/// Every paste into another app since this process started, bumped before
/// the app is touched. A watch that outlives its paste compares it to tell a
/// reading taken before a newer paste from one a newer paste may have
/// replaced. Not gated by any lab: it only orders pastes.
static PASTE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// The newest paste's generation, read after a paste and again after every
/// read of a watched field.
pub(crate) fn paste_generation() -> u64 {
    PASTE_GENERATION.load(Ordering::Acquire)
}

/// Marks a paste into another app that goes around [`Paster::insert_text`]
/// (a capture's sheet and summary), so a running watch knows the field may
/// have changed under it.
pub(crate) fn note_paste() {
    PASTE_GENERATION.fetch_add(1, Ordering::AcqRel);
}

pub struct Paster {
    #[cfg_attr(not(hex_capture), allow(dead_code))]
    pub(super) clipboard: Retained<NSPasteboard>,
    pub(super) activity: InputActivity,
    pub(super) continuation: Continuation,
    pub(super) clipboard_restore: Arc<Mutex<ClipboardRestore>>,
    pub(super) prepared_clipboard: Option<PreparedClipboard>,
    /// When the last ⌘V went: the next paste waits out what is left of its
    /// settle window instead of every paste sleeping through it.
    pub(super) settle: PasteSettleGate,
}

#[derive(Clone, Copy)]
pub enum PasteMode {
    Continue,
    Standalone,
    /// Labs › Copy dictation only: the text goes to the clipboard as an
    /// ordinary entry and nothing is pasted, typed, or restored.
    CopyOnly,
    /// Labs › YOLO mode: pastes as `Continue` does, but what may be sent
    /// can't be continued. `Return` sends it.
    Send,
    /// Labs › YOLO mode: presses Return after a `Send` paste; the text is
    /// ignored.
    Return,
}

pub(super) struct PreparedClipboard {
    change_count: isize,
    snapshot: ClipboardSnapshot,
    capture_ms: u128,
}

/// How Hex inserts a dictation into an app that can't take a paste.
enum Typing {
    /// Type the text as fast as its events post: Chromium 155 and 156 can drop
    /// a ⌘V that races their own pasteboard change notification.
    Burst,
    /// Type one character at a time, paced: Microsoft's Windows App reads a
    /// synthetic shortcut as its bare key (#1048), so it gets typed text, as
    /// does Omnissa Horizon with Labs › Type into Omnissa Horizon on.
    Paced,
}

pub(super) type ClipboardRestore = SharedClipboardRestore<ClipboardSnapshot, isize>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ClipboardSnapshot {
    pub(super) items: Vec<Vec<ClipboardFlavor>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ClipboardFlavor {
    pub(super) data_type: String,
    pub(super) data: Vec<u8>,
    pub(super) flags: u32,
}

type PasteboardRef = *const c_void;
type PasteboardItemId = *mut c_void;
type CfTypeRef = *const c_void;
type CfStringRef = *const c_void;
type CfArrayRef = *const c_void;
type CfDataRef = *const c_void;

const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const BAD_PASTEBOARD_FLAVOR: i32 = -25133;
const DUPLICATE_PASTEBOARD_FLAVOR: i32 = -25134;
// Microsoft's Windows App (formerly Microsoft Remote Desktop) reads Hex's
// synthetic ⌘V as a bare "v" (#1048), so Hex types its dictation instead,
// one paced key at a time.
const REMOTE_DESKTOP_CLIENTS: &[&str] = &["com.microsoft.rdc.macos", "com.microsoft.windowsapp"];
// Omnissa Horizon deployments often disable clipboard redirection, so a paste
// inserts nothing (#3601). With Labs › Type into Omnissa Horizon on, Hex types
// into its client the same paced way.
const HORIZON_CLIENT: &str = "com.omnissa.horizon.client.mac";
const SYSTEM_TRANSLATED_FLAVOR: u32 = 1 << 8;
/// `kPasteboardFlavorPromised`: the owner provides the data only when asked.
const PROMISED_FLAVOR: u32 = 1 << 9;
/// File promises: asking for one makes the source app write the file, and a
/// restored copy can't be fulfilled, since Hex then owns the clipboard.
const FILE_PROMISE_FLAVORS: &[&str] = &[
    "com.apple.pasteboard.promised-file-url",
    "com.apple.pasteboard.promised-file-content-type",
    "com.apple.pasteboard.promised-suggested-file-name",
    "com.apple.NSFilePromiseItemMetaData",
];

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn PasteboardCreate(name: CfStringRef, pasteboard: *mut PasteboardRef) -> i32;
    fn PasteboardSynchronize(pasteboard: PasteboardRef) -> u32;
    fn PasteboardClear(pasteboard: PasteboardRef) -> i32;
    fn PasteboardGetItemCount(pasteboard: PasteboardRef, count: *mut usize) -> i32;
    fn PasteboardGetItemIdentifier(
        pasteboard: PasteboardRef,
        index: isize,
        item: *mut PasteboardItemId,
    ) -> i32;
    fn PasteboardCopyItemFlavors(
        pasteboard: PasteboardRef,
        item: PasteboardItemId,
        flavors: *mut CfArrayRef,
    ) -> i32;
    fn PasteboardGetItemFlavorFlags(
        pasteboard: PasteboardRef,
        item: PasteboardItemId,
        flavor: CfStringRef,
        flags: *mut u32,
    ) -> i32;
    fn PasteboardCopyItemFlavorData(
        pasteboard: PasteboardRef,
        item: PasteboardItemId,
        flavor: CfStringRef,
        data: *mut CfDataRef,
    ) -> i32;
    fn PasteboardPutItemFlavor(
        pasteboard: PasteboardRef,
        item: PasteboardItemId,
        flavor: CfStringRef,
        data: CfDataRef,
        flags: u32,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: CfArrayRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CfArrayRef, index: isize) -> *const c_void;
    fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize) -> CfDataRef;
    fn CFDataGetBytePtr(data: CfDataRef) -> *const u8;
    fn CFDataGetLength(data: CfDataRef) -> isize;
    fn CFStringGetLength(value: CfStringRef) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(
        value: CfStringRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFStringCreateWithBytes(
        allocator: *const c_void,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        is_external_representation: u8,
    ) -> CfStringRef;
    fn CFRelease(value: CfTypeRef);
}

struct PasteboardHandle(PasteboardRef);

impl Drop for PasteboardHandle {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

impl Paster {
    pub fn new(activity: InputActivity) -> Self {
        Self {
            clipboard: NSPasteboard::generalPasteboard(),
            activity,
            continuation: Continuation::default(),
            clipboard_restore: Arc::new(Mutex::new(ClipboardRestore::default())),
            prepared_clipboard: None,
            settle: PasteSettleGate::default(),
        }
    }

    pub fn prepare(&mut self) {
        let change_count = self.clipboard.changeCount();
        if self
            .prepared_clipboard
            .as_ref()
            .is_some_and(|prepared| prepared.change_count == change_count)
        {
            return;
        }
        self.prepared_clipboard = None;
        let restore = self
            .clipboard_restore
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        // The clipboard still holds Hex's last paste, whose pending restore
        // already keeps the user's own clipboard.
        if restore.holds(&change_count) {
            return;
        }
        let started = Instant::now();
        match capture_clipboard(&self.clipboard) {
            Ok(snapshot) => {
                self.prepared_clipboard = Some(PreparedClipboard {
                    change_count,
                    snapshot,
                    capture_ms: started.elapsed().as_millis(),
                });
            }
            Err(error) => tracing::debug!(%error, "eager clipboard capture failed"),
        }
    }

    /// Inserts `text` and returns exactly what reached the app: the
    /// continuation join's capitalization and leading space, or smart
    /// spacing, are part of what the app holds and so of what a watch
    /// compares. Copy-only returns an empty string, as nothing was inserted.
    pub fn paste(&mut self, text: &str, mode: PasteMode) -> Result<String> {
        self.paste_with_audio(text, mode, None)
    }

    /// Like [`Self::paste`], optionally attaching 16 kHz mono dictation audio
    /// when pasting through the clipboard into the OpenCode desktop app
    /// (Labs › Paste dictation audio). Every other mode and target ignores it.
    pub fn paste_with_audio(
        &mut self,
        text: &str,
        mode: PasteMode,
        audio: Option<&[f32]>,
    ) -> Result<String> {
        if matches!(mode, PasteMode::CopyOnly) {
            self.copy_only(text)?;
            return Ok(String::new());
        }
        if matches!(mode, PasteMode::Send) {
            let inserted = self.paste_with_audio(text, PasteMode::Continue, audio)?;
            self.continuation.clear();
            return Ok(inserted);
        }
        if matches!(mode, PasteMode::Return) {
            ensure_keystroke_access()?;
            self.settle.wait();
            let bundle_id = crate::dictation::context::frontmost_bundle_id();
            keyboard::post_return_paced(super::pacing::return_gap(bundle_id.as_deref()))?;
            return Ok(String::new());
        }
        self.insert_text(text, mode, None, audio)
    }

    /// A selected dictation is text only. The picker has no route, Return,
    /// or copy-only mode, and it never activates another app.
    #[cfg(hex_capture)]
    pub(super) fn insert_recent_text(&mut self, text: &str, target: &recent::Target) -> Result<()> {
        self.insert_text(
            text,
            PasteMode::Continue,
            Some(&|| target.unchanged()),
            None,
        )
        .map(drop)
    }

    fn insert_text(
        &mut self,
        text: &str,
        mode: PasteMode,
        target: Option<&dyn Fn() -> bool>,
        audio: Option<&[f32]>,
    ) -> Result<String> {
        // Before the clipboard is touched: macOS 27.3 drops ⌘V silently for a
        // process without the posting grant, which would otherwise look like
        // a paste that landed.
        ensure_keystroke_access()?;
        // The last paste keeps the clipboard until its window ends.
        self.settle.wait();
        // Before anything reaches the app: a watch still reading another
        // field may only learn from text taken before this paste.
        note_paste();
        let revision = self.activity.revision();
        let joinable = !matches!(mode, PasteMode::Standalone);
        let text = self
            .continuation
            .join(revision, joinable, text)
            .unwrap_or_else(|| {
                // Read as the paste commits, so the toggle applies at once.
                if crate::labs::smart_spacing() {
                    with_smart_spacing(text)
                } else {
                    text.to_string()
                }
            });
        // Paste Last rechecks the app and field it captured, so a new focus
        // never receives an older dictation or capture.
        let focused = || target.is_none_or(|check| check());
        let bundle_id = crate::dictation::context::frontmost_bundle_id();
        match typing_for_frontmost(bundle_id.as_deref()) {
            Some(_) if target.is_some() && text.contains(['\r', '\n']) => {
                return Err(eyre!(
                    "this app requires typing; Paste Last cannot type line breaks"
                ));
            }
            Some(typing) if focused() => {
                self.type_into_frontmost(&text, joinable, typing, focused)?
            }
            Some(_) => return Err(eyre!("paste target changed")),
            None => {
                self.paste_through_clipboard(&text, joinable, bundle_id.as_deref(), audio, focused)?
            }
        }
        self.continuation.record(revision, joinable, text.clone());
        Ok(text)
    }

    /// Inserts `text` as synthesized key events instead of a clipboard paste,
    /// for the apps [`typing_for_frontmost`] names. Nothing is captured for a
    /// restore; Labs › Keep dictation on clipboard still leaves the text on
    /// the clipboard after typing.
    fn type_into_frontmost(
        &mut self,
        text: &str,
        joinable: bool,
        typing: Typing,
        focused: impl Fn() -> bool,
    ) -> Result<()> {
        // Standalone text starts its own sentence, never a continuation of
        // the dictation before it.
        if !joinable {
            self.continuation.clear();
        }
        match typing {
            Typing::Burst => {
                tracing::debug!("typing instead of pasting into Chromium 155 or 156");
                keyboard::type_text(text)?;
            }
            Typing::Paced => {
                tracing::debug!("typing instead of pasting into a remote desktop client");
                // Typing a transcript takes seconds, so the app in front is
                // watched at each character: keys the user meant for another
                // app never land there, and stopping keeps the text for Paste
                // last dictation instead of pasting it a second time.
                keyboard::type_text_paced(text, || {
                    let in_front = remote_desktop_client_in_front() && focused();
                    if !in_front {
                        tracing::warn!(
                            "stopped typing into a remote desktop client: another app is in front"
                        );
                    }
                    in_front
                })?;
            }
        }
        if crate::labs::keep_on_clipboard() {
            self.clipboard_restore
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .keep();
            if let Err(error) = write_clipboard_text(&self.clipboard, text, false) {
                tracing::warn!(%error, "could not leave the dictation on the clipboard");
            }
        }
        Ok(())
    }

    /// Leaves `text` on the clipboard for the user to paste: no ⌘V, no typed
    /// text, and no restore. A pending restore stands down and no earlier
    /// snapshot comes back, and the next paste starts a new continuation.
    fn copy_only(&mut self, text: &str) -> Result<()> {
        self.settle.wait();
        self.continuation.clear();
        self.prepared_clipboard = None;
        self.clipboard_restore
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .keep();
        write_clipboard_text(&self.clipboard, text, false)
    }

    fn paste_through_clipboard(
        &mut self,
        text: &str,
        joinable: bool,
        bundle_id: Option<&str>,
        audio: Option<&[f32]>,
        focused: impl Fn() -> bool,
    ) -> Result<()> {
        let generation = {
            let mut restore = self
                .clipboard_restore
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let previous_change_count = self.clipboard.changeCount();
            let prepared = self.prepared_clipboard.take();
            let previous = if restore.holds(&previous_change_count) {
                // A back-to-back paste: the clipboard holds Hex's last
                // transcript, and its pending restore keeps the original.
                tracing::debug!("kept the pending restore's clipboard without a snapshot");
                None
            } else if let Some(prepared) = prepared
                && prepared.change_count == previous_change_count
            {
                tracing::debug!(
                    clipboard_capture_ms = prepared.capture_ms,
                    "used eagerly captured clipboard"
                );
                Some(prepared.snapshot)
            } else {
                let started = Instant::now();
                let snapshot = capture_clipboard(&self.clipboard)?;
                tracing::debug!(
                    clipboard_capture_ms = started.elapsed().as_millis(),
                    "captured clipboard at paste time"
                );
                Some(snapshot)
            };
            if !focused() {
                return Err(eyre!("paste target changed"));
            }
            if self.clipboard.changeCount() != previous_change_count {
                return Err(eyre!("clipboard changed while Hex was preserving it"));
            }
            // Standalone text starts its own sentence, once the clipboard is
            // safely preserved; a failure before this leaves the continuation
            // alone, as it inserted nothing.
            if !joinable {
                self.continuation.clear();
            }
            // Read as the paste commits, so the toggle applies at once.
            let keep = crate::labs::keep_on_clipboard();
            let audio_wav = audio::prepare_for_paste(bundle_id, audio);
            // A restored paste is offered lazily whenever AppKit can serve the
            // read, so its restore can wait for the target to ask for it.
            // Audio+text pastes are always written eagerly.
            let written = if let Some(wav) = &audio_wav {
                audio::write_clipboard_audio_and_text(&self.clipboard, text, wav).map(|()| None)
            } else if !keep && promise::reads_can_be_served() {
                promise::offer_lazily(&self.clipboard, text).map(Some)
            } else {
                write_clipboard_text(&self.clipboard, text, !keep).map(|()| None)
            };
            let lazy = match written {
                Ok(lazy) => lazy,
                Err(error) => {
                    // Without a snapshot the clipboard held Hex's own transcript:
                    // the pending restore's original comes back now instead.
                    let previous = previous.or_else(|| restore.take_pending(|_| true));
                    if let Some(previous) = &previous
                        && let Err(restore_error) = restore_clipboard(&self.clipboard, previous)
                    {
                        tracing::error!(%restore_error, "could not recover the clipboard after a failed write");
                    }
                    return Err(error);
                }
            };
            if keep {
                restore.keep();
                if audio_wav.is_some() {
                    let inserted_change_count = self.clipboard.changeCount();
                    let text_only = audio::text_only_snapshot(text);
                    Some((
                        restore.register(
                            Some(text_only),
                            previous_change_count,
                            inserted_change_count,
                        ),
                        None,
                    ))
                } else {
                    None
                }
            } else {
                let inserted_change_count = self.clipboard.changeCount();
                // A lazy paste nobody reads is written out as the text itself,
                // so the restore thread keeps its own copy.
                Some((
                    restore.register(previous, previous_change_count, inserted_change_count),
                    lazy.map(|lazy| (lazy, text.to_owned())),
                ))
            }
        };

        let clipboard_restore = self.clipboard_restore.clone();
        let gap = super::pacing::shortcut_gap(bundle_id);
        complete_paste(
            &mut self.settle,
            || {
                if focused() {
                    keyboard::post_command_paced('v', gap)
                } else {
                    Err(eyre!("paste target changed"))
                }
            },
            move |posted| {
                let Some((generation, lazy)) = generation else {
                    return;
                };
                let deadline = Instant::now() + promise::PASTE_READ_DEADLINE;
                thread::spawn(move || {
                    thread::sleep(CLIPBOARD_RESTORE_DELAY);
                    let after = after_paste(posted, lazy.is_some(), || {
                        lazy.as_ref().is_some_and(|(paste, _)| {
                            promise::await_read(
                                &paste.asked,
                                deadline,
                                promise::reads_can_be_served,
                            )
                        })
                    });
                    let mut restore = clipboard_restore
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    let mut clipboard = None;
                    let decision = restore.decide_restore(generation, |&count| {
                        let pb = clipboard.get_or_insert_with(NSPasteboard::generalPasteboard);
                        pb.changeCount() == count
                    });
                    let ours_is_gone = match decision {
                        RestoreDecision::Restore(previous) => {
                            let pb = clipboard.unwrap_or_else(NSPasteboard::generalPasteboard);
                            match (after, &lazy) {
                                (AfterPaste::KeepDictation, Some((_, text))) => {
                                    // Written out, not left lazy: the text then
                                    // outlives Hex, and the next paste snapshots
                                    // it without asking Hex's main thread.
                                    tracing::warn!(
                                        "nothing read the paste; left the dictation on the clipboard"
                                    );
                                    if let Err(error) = write_clipboard_text(&pb, text, true) {
                                        tracing::warn!(%error, "could not leave the dictation on the clipboard");
                                    }
                                }
                                _ => {
                                    if let Err(error) = restore_clipboard(&pb, &previous) {
                                        tracing::warn!(%error, "could not restore clipboard after paste");
                                    }
                                }
                            }
                            true
                        }
                        RestoreDecision::ChangedExternally => true,
                        // A newer paste or capture owns the clipboard now; a
                        // newer lazy paste replaces this supplier itself.
                        RestoreDecision::Superseded | RestoreDecision::NothingToRestore => false,
                    };
                    if ours_is_gone && let Some((paste, _)) = &lazy {
                        paste.release();
                    }
                });
            },
        )
    }
}

/// How this paste inserts the text, or `None` for a clipboard paste. The
/// bundle identifier decides first, so a remote desktop client never pays for
/// the Chromium check; every other app keeps it.
fn typing_for_frontmost(bundle_id: Option<&str>) -> Option<Typing> {
    if bundle_id.is_some_and(|id| gets_typed_text(id, crate::labs::horizon_typing())) {
        return Some(Typing::Paced);
    }
    chromium::frontmost_has_clipboard_race().then_some(Typing::Burst)
}

/// Whether the app in front is a remote desktop client that gets typed text.
fn remote_desktop_client_in_front() -> bool {
    crate::dictation::context::frontmost_bundle_id()
        .as_deref()
        .is_some_and(|id| gets_typed_text(id, crate::labs::horizon_typing()))
}

/// Whether the app `bundle_id` names gets its dictation typed: a remote
/// desktop client always, and Omnissa Horizon's client while
/// `horizon_typing` (Labs › Type into Omnissa Horizon) is on.
fn gets_typed_text(bundle_id: &str, horizon_typing: bool) -> bool {
    is_remote_desktop_client(bundle_id)
        || (horizon_typing && HORIZON_CLIENT.eq_ignore_ascii_case(bundle_id))
}

fn is_remote_desktop_client(bundle_id: &str) -> bool {
    REMOTE_DESKTOP_CLIENTS
        .iter()
        .any(|client| client.eq_ignore_ascii_case(bundle_id))
}

/// Refuses to post a keystroke when macOS 27.3 has not granted posting, before
/// anything touches the clipboard. Below 27.3 the Accessibility grant covers
/// posting and a stale preflight must not block a paste, so nothing changes.
pub(super) fn ensure_keystroke_access() -> Result<()> {
    if super::keystroke_refused(
        crate::desktop::permission_guide::split_accessibility(),
        crate::desktop::permission_guide::post_event_access(),
    ) {
        return Err(eyre!(super::POST_EVENT_REFUSED));
    }
    Ok(())
}

/// What a paste's restore does once the paste is over.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AfterPaste {
    /// Put the user's previous clipboard back.
    Restore,
    /// Nothing read the dictation: keep it on the clipboard instead.
    KeepDictation,
}

/// A failed ⌘V or a plainly written paste restores on the timer, without
/// waiting for a read. A lazily offered paste whose ⌘V went restores only if
/// `read` hears the target ask for it, and otherwise keeps the dictation, so
/// a late reader never gets the old clipboard.
fn after_paste(posted: bool, lazy: bool, read: impl FnOnce() -> bool) -> AfterPaste {
    if !posted || !lazy || read() {
        AfterPaste::Restore
    } else {
        AfterPaste::KeepDictation
    }
}

/// Posts ⌘V and schedules the restore, returning as soon as the key went.
/// The settle window starts once the post returns, even a failed one, since a
/// key that went may still be read: the next paste waits out what is left.
/// `schedule_restore` learns whether the key went.
fn complete_paste(
    settle: &mut PasteSettleGate,
    post_paste: impl FnOnce() -> Result<()>,
    schedule_restore: impl FnOnce(bool),
) -> Result<()> {
    let posted = post_paste();
    settle.posted(Instant::now());
    schedule_restore(posted.is_ok());
    posted
}

pub(super) fn capture_clipboard(clipboard: &NSPasteboard) -> Result<ClipboardSnapshot> {
    let capture_started = Instant::now();
    let pasteboard = create_pasteboard(&clipboard.name())?;
    unsafe { PasteboardSynchronize(pasteboard.0) };
    let mut item_count = 0;
    check_status(
        unsafe { PasteboardGetItemCount(pasteboard.0, &mut item_count) },
        "count clipboard items",
    )?;
    let mut items = Vec::with_capacity(item_count);
    let mut promised = 0_usize;
    for index in 1..=item_count {
        let mut item = ptr::null_mut();
        check_status(
            unsafe { PasteboardGetItemIdentifier(pasteboard.0, index as isize, &mut item) },
            "identify a clipboard item",
        )?;
        let mut flavors = ptr::null();
        check_status(
            unsafe { PasteboardCopyItemFlavors(pasteboard.0, item, &mut flavors) },
            "list clipboard formats",
        )?;
        if flavors.is_null() {
            return Err(eyre!("could not list clipboard formats"));
        }
        let flavor_count = unsafe { CFArrayGetCount(flavors) };
        let result = (0..flavor_count)
            .map(|flavor_index| {
                let flavor = unsafe { CFArrayGetValueAtIndex(flavors, flavor_index) };
                if flavor.is_null() {
                    return Err(eyre!("clipboard format was unavailable"));
                }
                let mut flags = 0;
                check_status(
                    unsafe { PasteboardGetItemFlavorFlags(pasteboard.0, item, flavor, &mut flags) },
                    "inspect clipboard format",
                )?;
                Ok((flavor, flags))
            })
            .collect::<Result<Vec<_>>>()
            .and_then(|flavor_entries| {
                let has_authoritative_flavor = flavor_entries
                    .iter()
                    .any(|&(_, flags)| flags & SYSTEM_TRANSLATED_FLAVOR == 0);
                flavor_entries
                    .into_iter()
                    .map(|(flavor, flags)| {
                        let data_type = cf_string(flavor)?;
                        if !should_preserve_flavor(flags, has_authoritative_flavor) {
                            tracing::debug!(%data_type, "skipping synthesized clipboard format");
                            return Ok(None);
                        }
                        if is_unfulfilled_file_promise(flags, &data_type) {
                            tracing::debug!(%data_type, "skipping an unfulfilled file promise");
                            return Ok(None);
                        }
                        if flags & PROMISED_FLAVOR != 0 {
                            promised += 1;
                        }
                        let mut data = ptr::null();
                        let flavor_started = Instant::now();
                        let status = unsafe {
                            PasteboardCopyItemFlavorData(pasteboard.0, item, flavor, &mut data)
                        };
                        let flavor_ms = flavor_started.elapsed().as_millis();
                        if flavor_ms >= 100 {
                            tracing::warn!(
                                %data_type,
                                flavor_ms,
                                "clipboard format was slow to materialize"
                            );
                        }
                        if status == BAD_PASTEBOARD_FLAVOR {
                            tracing::debug!(%data_type, "skipping unavailable clipboard format");
                            return Ok(None);
                        }
                        check_status(status, "preserve clipboard format")?;
                        if data.is_null() {
                            return Err(eyre!("clipboard format data was unavailable"));
                        }
                        let bytes = cf_data(data);
                        unsafe { CFRelease(data) };
                        Ok(Some(ClipboardFlavor {
                            data_type,
                            data: bytes?,
                            flags: flags & 0x0f,
                        }))
                    })
                    .collect::<Result<Vec<_>>>()
            });
        unsafe { CFRelease(flavors) };
        items.push(result?.into_iter().flatten().collect());
    }
    let capture_ms = capture_started.elapsed().as_millis();
    if capture_ms >= 100 {
        tracing::warn!(
            capture_ms,
            item_count,
            promised,
            "clipboard snapshot was slow"
        );
    }
    Ok(ClipboardSnapshot { items })
}

fn should_preserve_flavor(flags: u32, has_authoritative_flavor: bool) -> bool {
    !has_authoritative_flavor || flags & SYSTEM_TRANSLATED_FLAVOR == 0
}

/// A file promise the source app hasn't fulfilled yet. Reading it would make
/// that app write the file (a hang on a large Finder or design-tool copy),
/// and the copy Hex restored could never be fulfilled, so it is skipped.
/// Every other promised format is read and restored as data.
fn is_unfulfilled_file_promise(flags: u32, data_type: &str) -> bool {
    flags & PROMISED_FLAVOR != 0
        && FILE_PROMISE_FLAVORS
            .iter()
            .any(|promise| promise.eq_ignore_ascii_case(data_type))
}

/// nspasteboard.org markers asking clipboard managers not to record a write.
/// The transcript is only on the clipboard for the duration of the paste,
/// unless Labs › Keep dictation on clipboard leaves it there (`transient`
/// false), when it is an ordinary clipboard entry.
pub(super) const CLIPBOARD_MANAGER_MARKERS: [&str; 2] = [
    "org.nspasteboard.TransientType",
    "org.nspasteboard.AutoGeneratedType",
];

fn write_clipboard_text(clipboard: &NSPasteboard, text: &str, transient: bool) -> Result<()> {
    // One item carrying the text and its markers, published by a single write,
    // so a polling clipboard manager never observes the text without them.
    let item = NSPasteboardItem::new();
    let marker_data = NSData::new();
    let markers_written = !transient
        || CLIPBOARD_MANAGER_MARKERS
            .iter()
            .all(|marker| item.setData_forType(&marker_data, &NSString::from_str(marker)));
    let text_written =
        item.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    if !(markers_written && text_written) {
        return Err(eyre!("could not prepare the transcript for the clipboard"));
    }
    clipboard.clearContents();
    write_items(clipboard, &[item])
}

pub(super) fn restore_clipboard(
    clipboard: &NSPasteboard,
    snapshot: &ClipboardSnapshot,
) -> Result<()> {
    let pasteboard = create_pasteboard(&clipboard.name())?;
    unsafe { PasteboardSynchronize(pasteboard.0) };
    check_status(
        unsafe { PasteboardClear(pasteboard.0) },
        "clear the clipboard",
    )?;
    for (item_index, item) in snapshot.items.iter().enumerate() {
        let item_id = (item_index + 1) as PasteboardItemId;
        for flavor in item {
            let data_type = cf_string_create(&flavor.data_type)?;
            let data = unsafe {
                CFDataCreate(
                    ptr::null(),
                    flavor.data.as_ptr(),
                    flavor.data.len() as isize,
                )
            };
            if data.is_null() {
                unsafe { CFRelease(data_type) };
                return Err(eyre!("could not encode a clipboard format"));
            }
            let status = unsafe {
                PasteboardPutItemFlavor(pasteboard.0, item_id, data_type, data, flavor.flags)
            };
            unsafe {
                CFRelease(data);
                CFRelease(data_type);
            }
            if status == DUPLICATE_PASTEBOARD_FLAVOR {
                tracing::debug!(data_type = %flavor.data_type, "skipping synthesized clipboard format");
                continue;
            }
            check_status(status, "restore clipboard format")?;
        }
    }
    Ok(())
}

pub(super) fn write_items(
    clipboard: &NSPasteboard,
    items: &[Retained<NSPasteboardItem>],
) -> Result<()> {
    let objects = items
        .iter()
        .map(|item| ProtocolObject::from_ref(&**item))
        .collect::<Vec<&ProtocolObject<dyn NSPasteboardWriting>>>();
    let objects = NSArray::from_slice(&objects);
    clipboard
        .writeObjects(&objects)
        .then_some(())
        .ok_or_else(|| eyre!("could not write the clipboard"))
}

fn create_pasteboard(name: &NSString) -> Result<PasteboardHandle> {
    let mut pasteboard = ptr::null();
    check_status(
        unsafe { PasteboardCreate((name as *const NSString).cast(), &mut pasteboard) },
        "open the clipboard",
    )?;
    (!pasteboard.is_null())
        .then_some(PasteboardHandle(pasteboard))
        .ok_or_else(|| eyre!("could not open the clipboard"))
}

fn check_status(status: i32, action: &str) -> Result<()> {
    (status == 0)
        .then_some(())
        .ok_or_else(|| eyre!("could not {action} (status {status})"))
}

fn cf_string_create(value: &str) -> Result<CfStringRef> {
    let value = unsafe {
        CFStringCreateWithBytes(
            ptr::null(),
            value.as_ptr(),
            value.len() as isize,
            CF_STRING_ENCODING_UTF8,
            0,
        )
    };
    (!value.is_null())
        .then_some(value)
        .ok_or_else(|| eyre!("could not encode a clipboard format name"))
}

fn cf_string(value: CfStringRef) -> Result<String> {
    let length = unsafe { CFStringGetLength(value) };
    let capacity = unsafe { CFStringGetMaximumSizeForEncoding(length, CF_STRING_ENCODING_UTF8) }
        .saturating_add(1);
    let mut bytes = vec![0; capacity as usize];
    if !unsafe {
        CFStringGetCString(
            value,
            bytes.as_mut_ptr().cast(),
            capacity,
            CF_STRING_ENCODING_UTF8,
        )
    } {
        return Err(eyre!("could not decode a clipboard format name"));
    }
    let length = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    bytes.truncate(length);
    String::from_utf8(bytes).map_err(Into::into)
}

fn cf_data(value: CfDataRef) -> Result<Vec<u8>> {
    let length = unsafe { CFDataGetLength(value) };
    if length < 0 {
        return Err(eyre!("clipboard format had an invalid length"));
    }
    if length == 0 {
        return Ok(Vec::new());
    }
    let bytes = unsafe { CFDataGetBytePtr(value) };
    if bytes.is_null() {
        return Err(eyre!("clipboard format data was unavailable"));
    }
    Ok(unsafe { std::slice::from_raw_parts(bytes, length as usize) }.to_vec())
}

/// Labs › Smart spacing: one leading space when the character before the
/// focused app's cursor asks for it. A selection, or a cursor the app
/// doesn't expose through Accessibility, leaves the text unchanged.
fn with_smart_spacing(text: &str) -> String {
    let previous = crate::dictation::context::frontmost_pid()
        .and_then(crate::accessibility::char_before_caret);
    match previous {
        Some(previous) if needs_leading_space(previous, text) => format!(" {text}"),
        _ => text.to_string(),
    }
}

/// Whether `text` pasted right after `previous` needs a space between:
/// after a letter, digit, sentence punctuation, or closing bracket or
/// quote, never after whitespace, opening punctuation, or symbols such as
/// `@` and `$`, and never before text that starts with whitespace or
/// closing punctuation.
fn needs_leading_space(previous: char, text: &str) -> bool {
    let Some(first) = text.chars().next() else {
        return false;
    };
    if first.is_whitespace() || is_closing(first) {
        return false;
    }
    if let Some(space) = crate::transcription::cjk_spacing::cjk_join_space(
        previous,
        first,
        crate::app_settings::cjk_spacing(),
    ) {
        return space;
    }
    previous.is_alphanumeric()
        || matches!(
            previous,
            '.' | ',' | ';' | ':' | '!' | '?' | '…' | ')' | ']' | '}' | '”' | '’' | '»'
        )
}

fn is_closing(character: char) -> bool {
    matches!(
        character,
        ',' | '.' | '?' | '!' | ';' | ':' | ')' | ']' | '}'
    )
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use super::super::settle::PASTE_SETTLE;
    use super::*;

    static PASTEBOARD_TEST: Mutex<()> = Mutex::new(());

    fn continuation_of(revision: u64, inserted: &str) -> Continuation {
        let mut continuation = Continuation::default();
        continuation.record(revision, true, inserted.into());
        continuation
    }

    #[test]
    fn smart_spacing_handles_cjk_and_keeps_english_unchanged() {
        assert!(needs_leading_space('a', "world"));
        assert!(needs_leading_space('.', "Next"));
        assert!(!needs_leading_space('a', ", world"));
        assert!(!needs_leading_space('看', "这个问题"));
        assert!(!needs_leading_space('。', "Next"));
        assert!(!needs_leading_space('，', "然后"));
        assert!(needs_leading_space('看', "PR"));
        assert!(needs_leading_space('R', "一下"));
    }

    #[test]
    fn a_lone_paste_returns_once_its_key_went_and_the_next_one_settles_first() {
        let mut settle = PasteSettleGate::default();
        let clipboard = Cell::new("");
        let consumed = RefCell::new(Vec::new());
        let steps = RefCell::new(Vec::new());
        let mut paste = |text| {
            let mut waited = Duration::ZERO;
            settle.wait_with(Instant::now(), |delay| {
                waited = delay;
                steps.borrow_mut().push("settle");
            });
            clipboard.set(text);
            complete_paste(
                &mut settle,
                || {
                    consumed.borrow_mut().push(clipboard.get());
                    steps.borrow_mut().push("post");
                    Ok(())
                },
                |posted| {
                    assert!(posted, "the ⌘V went");
                    steps.borrow_mut().push("restore");
                },
            )
            .map(|()| waited)
        };

        assert_eq!(paste("first").unwrap(), Duration::ZERO, "nothing to settle");
        let waited = paste("second").unwrap();
        assert!(
            waited > PASTE_SETTLE - Duration::from_millis(50) && waited <= PASTE_SETTLE,
            "the second paste waits out the first one's window: {waited:?}"
        );
        assert_eq!(*consumed.borrow(), ["first", "second"]);
        assert_eq!(
            steps.into_inner(),
            ["post", "restore", "settle", "post", "restore"]
        );
    }

    #[test]
    fn only_a_posted_lazy_paste_nothing_read_keeps_the_dictation() {
        assert_eq!(
            after_paste(true, true, || true),
            AfterPaste::Restore,
            "read"
        );
        assert_eq!(
            after_paste(true, true, || false),
            AfterPaste::KeepDictation,
            "unread"
        );
        for (posted, lazy) in [(false, true), (true, false), (false, false)] {
            assert_eq!(
                after_paste(posted, lazy, || panic!("no read to wait for")),
                AfterPaste::Restore,
                "posted {posted}, lazy {lazy}"
            );
        }
    }

    #[test]
    fn restoration_is_scheduled_after_a_stalled_post_completes() {
        let mut settle = PasteSettleGate::default();
        let posted = Cell::new(false);
        let restore_after_post = Cell::new(false);

        complete_paste(
            &mut settle,
            || {
                posted.set(true);
                Ok(())
            },
            |went| restore_after_post.set(went && posted.get()),
        )
        .unwrap();

        assert!(restore_after_post.get());
        assert!(!settle.remaining(Instant::now()).is_zero());
    }

    #[test]
    fn failed_paste_still_schedules_restore_and_settles_before_the_next() {
        let mut settle = PasteSettleGate::default();
        let steps = RefCell::new(Vec::new());
        let result = complete_paste(
            &mut settle,
            || {
                steps.borrow_mut().push("post");
                Err(eyre!("post failed"))
            },
            |posted| {
                assert!(!posted, "a failed ⌘V is reported as not posted");
                steps.borrow_mut().push("restore");
            },
        );

        assert_eq!(result.unwrap_err().to_string(), "post failed");
        assert_eq!(steps.into_inner(), ["post", "restore"]);
        assert!(
            !settle.remaining(Instant::now()).is_zero(),
            "a key that went may still be read"
        );
    }

    #[test]
    fn only_an_unfulfilled_file_promise_is_skipped() {
        for promise in FILE_PROMISE_FLAVORS {
            assert!(
                is_unfulfilled_file_promise(PROMISED_FLAVOR, promise),
                "{promise}"
            );
            assert!(
                !is_unfulfilled_file_promise(0, promise),
                "fulfilled {promise}"
            );
        }
        for data in ["public.png", "public.utf8-plain-text", "com.figma.layers"] {
            assert!(
                !is_unfulfilled_file_promise(PROMISED_FLAVOR, data),
                "{data}"
            );
        }
    }

    #[test]
    fn a_clipboard_holding_hexs_own_paste_is_not_snapshotted_again() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        write_clipboard_text(&clipboard, "first dictation", true).unwrap();
        let mut paster = Paster {
            clipboard: clipboard.clone(),
            activity: InputActivity::default(),
            continuation: Continuation::default(),
            clipboard_restore: Arc::new(Mutex::new(ClipboardRestore::default())),
            prepared_clipboard: None,
            settle: PasteSettleGate::default(),
        };
        let original = ClipboardSnapshot {
            items: vec![vec![ClipboardFlavor {
                data_type: "public.utf8-plain-text".into(),
                data: b"the user's copy".to_vec(),
                flags: 0,
            }]],
        };
        let held = clipboard.changeCount();
        paster
            .clipboard_restore
            .lock()
            .unwrap()
            .register(Some(original.clone()), held - 1, held);

        paster.prepare();
        assert!(
            paster.prepared_clipboard.is_none(),
            "the pending restore already keeps the user's clipboard"
        );

        // Once the user copies something new, it is snapshotted as usual.
        write_clipboard_text(&clipboard, "a new copy", false).unwrap();
        paster.prepare();
        assert!(paster.prepared_clipboard.is_some());
        assert_eq!(
            paster
                .clipboard_restore
                .lock()
                .unwrap()
                .decide_restore(1, |&count| { count == clipboard.changeCount() }),
            RestoreDecision::ChangedExternally,
            "the user's new copy is never clobbered"
        );
    }

    /// Microsoft's Windows App and the Remote Desktop client it replaced are
    /// the apps whose dictation is typed instead of pasted (#1048).
    #[test]
    fn recognises_the_remote_desktop_clients_by_bundle_identifier() {
        assert!(is_remote_desktop_client("com.microsoft.rdc.macos"));
        assert!(is_remote_desktop_client("com.microsoft.windowsapp"));
        assert!(is_remote_desktop_client("COM.MICROSOFT.WINDOWSAPP"));
        for other in [
            "com.apple.Safari",
            "com.microsoft.Word",
            "com.microsoft.rdc.macos.beta",
        ] {
            assert!(!is_remote_desktop_client(other), "{other}");
        }
    }

    /// Omnissa Horizon's client gets typed text only while Labs › Type into
    /// Omnissa Horizon is on (#3601); off, it keeps the clipboard paste.
    #[test]
    fn types_into_omnissa_horizon_only_with_its_lab_on() {
        assert!(!gets_typed_text("com.omnissa.horizon.client.mac", false));
        assert!(gets_typed_text("com.omnissa.horizon.client.mac", true));
        assert!(gets_typed_text("COM.OMNISSA.HORIZON.CLIENT.MAC", true));
        for client in ["com.microsoft.rdc.macos", "com.microsoft.windowsapp"] {
            assert!(gets_typed_text(client, false), "{client}");
            assert!(gets_typed_text(client, true), "{client}");
        }
        for other in ["com.apple.Safari", "com.apple.TextEdit"] {
            assert!(!gets_typed_text(other, true), "{other}");
        }
    }

    #[test]
    fn smart_spacing_adds_a_space_only_where_one_belongs() {
        for previous in ['a', 'Z', '7', '.', '?', ')', '”'] {
            assert!(needs_leading_space(previous, "in progress"), "{previous:?}");
        }
        for previous in ['@', '$', '#', '/', '-', '(', '“', ' ', '\n', '\t'] {
            assert!(
                !needs_leading_space(previous, "in progress"),
                "{previous:?}"
            );
        }
        assert!(!needs_leading_space('a', ""));
        assert!(!needs_leading_space('a', " already spaced"));
        assert!(!needs_leading_space('a', ", then more"));
    }

    #[test]
    fn rapid_pastes_keep_the_original_clipboard_for_the_latest_restore() {
        let mut restore = ClipboardRestore::default();
        let original = ClipboardSnapshot {
            items: vec![vec![ClipboardFlavor {
                data_type: "public.png".into(),
                data: vec![1, 2, 3],
                flags: 0,
            }]],
        };
        let first_insert = ClipboardSnapshot {
            items: vec![vec![ClipboardFlavor {
                data_type: "public.utf8-plain-text".into(),
                data: b"first".to_vec(),
                flags: 0,
            }]],
        };

        let first = restore.register(Some(original.clone()), 10, 12);
        let second = restore.register(Some(first_insert), 12, 14);

        assert_ne!(first, second);
        assert_eq!(
            restore.decide_restore(first, |_| true),
            RestoreDecision::Superseded
        );
        assert_eq!(
            restore.decide_restore(second, |&count| count == 14),
            RestoreDecision::Restore(original)
        );
    }

    #[test]
    fn a_kept_paste_leaves_nothing_to_restore() {
        let mut restore = ClipboardRestore::default();
        let original = ClipboardSnapshot {
            items: vec![vec![ClipboardFlavor {
                data_type: "public.utf8-plain-text".into(),
                data: b"before".to_vec(),
                flags: 0,
            }]],
        };
        let pending = restore.register(Some(original), 10, 12);

        restore.keep();

        assert_eq!(
            restore.decide_restore(pending, |_| true),
            RestoreDecision::Superseded,
            "the pending restore stands down"
        );
        // A later restoring paste snapshots what is there now, not `original`.
        let now = ClipboardSnapshot {
            items: vec![vec![ClipboardFlavor {
                data_type: "public.utf8-plain-text".into(),
                data: b"kept dictation".to_vec(),
                flags: 0,
            }]],
        };
        let next = restore.register(Some(now.clone()), 12, 14);
        assert_eq!(
            restore.decide_restore(next, |&count| count == 14),
            RestoreDecision::Restore(now)
        );
    }

    #[test]
    fn a_kept_transcript_is_an_ordinary_clipboard_entry() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();

        write_clipboard_text(&clipboard, "kept text", false).unwrap();

        let snapshot = capture_clipboard(&clipboard).unwrap();
        let types = snapshot.items[0]
            .iter()
            .map(|flavor| flavor.data_type.as_str())
            .collect::<Vec<_>>();
        for marker in CLIPBOARD_MANAGER_MARKERS {
            assert!(!types.contains(&marker), "{marker} in {types:?}");
        }
        assert_eq!(
            clipboard
                .stringForType(unsafe { NSPasteboardTypeString })
                .unwrap()
                .to_string(),
            "kept text"
        );
    }

    #[test]
    fn a_promised_transcript_is_marked_transient_and_reports_its_read() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();

        let lazy = promise::offer_lazily(&clipboard, "the dictation").unwrap();

        let types = clipboard
            .types()
            .unwrap()
            .iter()
            .map(|data_type| data_type.to_string())
            .collect::<Vec<_>>();
        for marker in CLIPBOARD_MANAGER_MARKERS {
            assert!(types.iter().any(|t| t == marker), "{marker} in {types:?}");
        }
        assert!(lazy.asked.try_recv().is_err(), "nothing has read it yet");

        assert_eq!(
            clipboard
                .stringForType(unsafe { NSPasteboardTypeString })
                .unwrap()
                .to_string(),
            "the dictation"
        );
        assert!(promise::await_read(
            &lazy.asked,
            Instant::now() + Duration::from_secs(1),
            || true
        ));
        lazy.release();
    }

    #[test]
    fn a_copy_only_dictation_is_left_on_the_clipboard_with_nothing_to_restore() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        write_clipboard_text(&clipboard, "before", false).unwrap();
        let mut paster = Paster {
            clipboard: clipboard.clone(),
            activity: InputActivity::default(),
            continuation: continuation_of(0, "earlier"),
            clipboard_restore: Arc::new(Mutex::new(ClipboardRestore::default())),
            prepared_clipboard: None,
            settle: PasteSettleGate::default(),
        };
        let pending = paster.clipboard_restore.lock().unwrap().register(
            Some(capture_clipboard(&clipboard).unwrap()),
            1,
            2,
        );

        // Returns without posting ⌘V or typing: only the clipboard changes.
        paster.paste("dictated text", PasteMode::CopyOnly).unwrap();

        assert_eq!(
            clipboard
                .stringForType(unsafe { NSPasteboardTypeString })
                .unwrap()
                .to_string(),
            "dictated text",
            "the transcript is not joined to an earlier paste"
        );
        let snapshot = capture_clipboard(&clipboard).unwrap();
        let types = snapshot.items[0]
            .iter()
            .map(|flavor| flavor.data_type.as_str())
            .collect::<Vec<_>>();
        for marker in CLIPBOARD_MANAGER_MARKERS {
            assert!(!types.contains(&marker), "{marker} in {types:?}");
        }
        let mut restore = paster.clipboard_restore.lock().unwrap();
        assert_eq!(
            restore.decide_restore(pending, |_| true),
            RestoreDecision::Superseded,
            "the pending restore stands down"
        );
        drop(restore);
        assert_eq!(paster.continuation.join(0, true, "next"), None);
    }

    #[test]
    fn clipboard_snapshot_preserves_multiple_items_and_formats() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        let expected = [
            vec![
                ("com.hex.fixture.text", b"text".to_vec()),
                ("com.hex.fixture.rich", b"rich text".to_vec()),
            ],
            vec![("com.hex.fixture.image", vec![1, 2, 3, 4])],
        ];
        let items = expected
            .iter()
            .map(|types| {
                let item = NSPasteboardItem::new();
                for (data_type, bytes) in types {
                    assert!(item.setData_forType(
                        &NSData::with_bytes(bytes),
                        &NSString::from_str(data_type)
                    ));
                }
                item
            })
            .collect::<Vec<_>>();
        write_items(&clipboard, &items).unwrap();
        let snapshot = capture_clipboard(&clipboard).unwrap();

        clipboard.clearContents();
        restore_clipboard(&clipboard, &snapshot).unwrap();

        assert_eq!(capture_clipboard(&clipboard).unwrap(), snapshot);
    }

    #[test]
    fn eager_clipboard_capture_refreshes_a_stale_snapshot() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        let item = NSPasteboardItem::new();
        assert!(item.setData_forType(
            &NSData::with_bytes(b"first"),
            &NSString::from_str("com.hex.fixture.first")
        ));
        clipboard.clearContents();
        write_items(&clipboard, &[item]).unwrap();
        let mut paster = Paster {
            clipboard: clipboard.clone(),
            activity: InputActivity::default(),
            continuation: Continuation::default(),
            clipboard_restore: Arc::new(Mutex::new(ClipboardRestore::default())),
            prepared_clipboard: None,
            settle: PasteSettleGate::default(),
        };
        paster.prepare();
        let first_change_count = paster.prepared_clipboard.as_ref().unwrap().change_count;

        let item = NSPasteboardItem::new();
        assert!(item.setData_forType(
            &NSData::with_bytes(b"second"),
            &NSString::from_str("com.hex.fixture.second")
        ));
        clipboard.clearContents();
        write_items(&clipboard, &[item]).unwrap();
        paster.prepare();
        let prepared = paster.prepared_clipboard.as_ref().unwrap();

        assert_ne!(prepared.change_count, first_change_count);
        assert_eq!(prepared.snapshot, capture_clipboard(&clipboard).unwrap());
    }

    #[test]
    fn transcript_write_is_marked_for_clipboard_managers() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();

        write_clipboard_text(&clipboard, "dictated text", true).unwrap();

        let snapshot = capture_clipboard(&clipboard).unwrap();
        assert_eq!(snapshot.items.len(), 1);
        let types = snapshot.items[0]
            .iter()
            .map(|flavor| flavor.data_type.as_str())
            .collect::<Vec<_>>();
        for marker in CLIPBOARD_MANAGER_MARKERS {
            assert!(types.contains(&marker), "{marker} missing from {types:?}");
        }
        assert_eq!(
            clipboard
                .stringForType(unsafe { NSPasteboardTypeString })
                .unwrap()
                .to_string(),
            "dictated text"
        );
    }

    #[test]
    fn skips_regenerable_system_translations() {
        assert!(!should_preserve_flavor(SYSTEM_TRANSLATED_FLAVOR, true));
        assert!(should_preserve_flavor(0, true));
        assert!(should_preserve_flavor(SYSTEM_TRANSLATED_FLAVOR, false));
    }

    #[test]
    fn image_snapshot_keeps_its_authoritative_format() {
        let _test = PASTEBOARD_TEST.lock().unwrap();
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        let item = NSPasteboardItem::new();
        assert!(item.setData_forType(
            &NSData::with_bytes(include_bytes!("../../app/AppIcon.icon/Assets/Image.png")),
            &NSString::from_str("public.png")
        ));
        clipboard.clearContents();
        write_items(&clipboard, &[item]).unwrap();

        let snapshot = capture_clipboard(&clipboard).unwrap();
        assert_eq!(
            snapshot
                .items
                .iter()
                .flatten()
                .map(|flavor| flavor.data_type.as_str())
                .collect::<Vec<_>>(),
            vec!["public.png"]
        );
        clipboard.clearContents();
        restore_clipboard(&clipboard, &snapshot).unwrap();
        assert_eq!(capture_clipboard(&clipboard).unwrap(), snapshot);
    }
}
