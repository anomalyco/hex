//! Main-thread-only TIS observation. One observer runs for the app's life:
//! every change rebuilds the keyboard layout snapshot, and keyboard model
//! switching reads the selected source only while it is on.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::MainThreadMarker;
use objc2_core_foundation::CFString;

use crate::transcription::keyboard_model_switching::InputSource;

type Ref = *const c_void;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> Ref;
    fn TISCreateInputSourceList(properties: Ref, include_all_installed: u8) -> Ref;
    fn TISGetInputSourceProperty(source: Ref, key: Ref) -> Ref;
    static kTISPropertyInputSourceID: Ref;
    static kTISPropertyLocalizedName: Ref;
    static kTISPropertyInputSourceLanguages: Ref;
    static kTISPropertyInputSourceCategory: Ref;
    static kTISCategoryKeyboardInputSource: Ref;
    static kTISPropertyInputSourceType: Ref;
    static kTISTypeKeyboardLayout: Ref;
    static kTISPropertyInputSourceIsASCIICapable: Ref;
    static kTISPropertyInputSourceIsSelectCapable: Ref;
    static kTISNotifySelectedKeyboardInputSourceChanged: Ref;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: Ref);
    fn CFEqual(left: Ref, right: Ref) -> u8;
    fn CFBooleanGetValue(value: Ref) -> u8;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFNotificationCenterGetDistributedCenter() -> Ref;
    fn CFNotificationCenterAddObserver(
        center: Ref,
        observer: Ref,
        callback: unsafe extern "C" fn(Ref, *mut c_void, Ref, Ref, Ref),
        name: Ref,
        object: Ref,
        suspension_behavior: isize,
    );
    fn CFNotificationCenterRemoveObserver(center: Ref, observer: Ref, name: Ref, object: Ref);
}

/// Owns a +1 CF value. Property values remain borrowed until this drops.
struct Owned(Ref);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: only create/copy results are wrapped in Owned.
            unsafe { CFRelease(self.0) };
        }
    }
}

unsafe fn string_property(source: Ref, key: Ref) -> Option<String> {
    // SAFETY: the live TIS source owns a CFString for either string property.
    let value = unsafe { TISGetInputSourceProperty(source, key) };
    (!value.is_null()).then(|| unsafe { &*value.cast::<CFString>() }.to_string())
}

unsafe fn languages(source: Ref) -> Vec<String> {
    // SAFETY: the live TIS source owns this CFArray of CFStrings.
    unsafe {
        let array = TISGetInputSourceProperty(source, kTISPropertyInputSourceLanguages);
        if array.is_null() {
            return Vec::new();
        }
        (0..CFArrayGetCount(array))
            .map(|index| CFArrayGetValueAtIndex(array, index))
            .filter(|value| !value.is_null())
            .map(|value| (*value.cast::<CFString>()).to_string())
            .collect()
    }
}

/// Whether HUD shortcut labels may trust physical key identities right now:
/// the selected source must be a plain ASCII-capable keyboard layout, not an
/// input method/IME or non-ASCII layout. Fail closed until the main-thread
/// observer classifies a supported source, and immediately on any change
/// until the pump reclassifies it.
static SHORTCUT_LAYOUT_ELIGIBLE: AtomicBool = AtomicBool::new(false);
/// Whether the selected eligible layout is known to have no plain-layer dead
/// keys. Unknown/other ASCII layouts fail closed to "may compose": a plain
/// printable key still cannot enter effects output, and the key controller
/// conservatively suppresses the next ambiguous shortcut until the key
/// context settles.
static SHORTCUT_PLAIN_LAYOUT_SAFE: AtomicBool = AtomicBool::new(false);

pub(crate) fn shortcut_layout_eligible() -> bool {
    SHORTCUT_LAYOUT_ELIGIBLE.load(Ordering::Acquire)
}

pub(crate) fn shortcut_plain_layout_safe() -> bool {
    SHORTCUT_PLAIN_LAYOUT_SAFE.load(Ordering::Acquire)
}

fn layout_properties_eligible(is_keyboard_layout: bool, ascii_capable: Option<bool>) -> bool {
    is_keyboard_layout && ascii_capable == Some(true)
}

/// Apple keyboard layouts whose plain and Shift layers are ordinary keys
/// without dead-key composition. Option dead keys are tracked separately by
/// the shortcut guard on every layout. Any other or unknown layout is not
/// plain-safe and fails closed to the conservative guard.
fn plain_safe_layout_id(source_id: Option<&str>) -> bool {
    matches!(
        source_id,
        Some(
            "com.apple.keylayout.US"
                | "com.apple.keylayout.ABC"
                | "com.apple.keylayout.British"
                | "com.apple.keylayout.Australian"
                | "com.apple.keylayout.Canadian"
                | "com.apple.keylayout.Canadian-CSA"
                | "com.apple.keylayout.Irish"
                | "com.apple.keylayout.NewZealand"
                | "com.apple.keylayout.Dvorak"
                | "com.apple.keylayout.Dvorak-Left"
                | "com.apple.keylayout.Dvorak-Right"
                | "com.apple.keylayout.DVORAK-QWERTYCMD"
        )
    )
}

unsafe fn source_shortcut_eligible(source: Ref) -> bool {
    if source.is_null() {
        return false;
    }
    // SAFETY: `source` is a live TIS input source owned by the caller.
    let kind = unsafe { TISGetInputSourceProperty(source, kTISPropertyInputSourceType) };
    let is_keyboard_layout =
        !kind.is_null() && unsafe { CFEqual(kind, kTISTypeKeyboardLayout) } != 0;
    // SAFETY: as above; the ASCII-capable property is a CFBoolean when present.
    let ascii = unsafe { TISGetInputSourceProperty(source, kTISPropertyInputSourceIsASCIICapable) };
    let ascii_capable = (!ascii.is_null()).then(|| unsafe { CFBooleanGetValue(ascii) != 0 });
    layout_properties_eligible(is_keyboard_layout, ascii_capable)
}

fn refresh_shortcut_layout_eligible() {
    // SAFETY: main-thread TIS read; Owned releases the copied source.
    let (eligible, plain_safe) = unsafe {
        let source = Owned(TISCopyCurrentKeyboardInputSource());
        let eligible = source_shortcut_eligible(source.0);
        let id = eligible
            .then(|| string_property(source.0, kTISPropertyInputSourceID))
            .flatten();
        (eligible, plain_safe_layout_id(id.as_deref()))
    };
    SHORTCUT_LAYOUT_ELIGIBLE.store(eligible, Ordering::Release);
    SHORTCUT_PLAIN_LAYOUT_SAFE.store(plain_safe, Ordering::Release);
}

/// Every Mac has input sources.
pub(crate) fn available() -> bool {
    true
}

pub(crate) fn current(_mtm: MainThreadMarker) -> Option<String> {
    // SAFETY: TIS calls run on the UI main thread; the copy is released here.
    unsafe {
        let source = Owned(TISCopyCurrentKeyboardInputSource());
        if source.0.is_null() {
            return None;
        }
        string_property(source.0, kTISPropertyInputSourceID)
    }
}

/// Enabled selectable keyboard sources, not all installed sources or palettes.
pub(crate) fn enabled(_mtm: MainThreadMarker) -> Vec<InputSource> {
    // SAFETY: main-thread TIS access; the array retains its source objects.
    unsafe {
        let sources = Owned(TISCreateInputSourceList(ptr::null(), 0));
        if sources.0.is_null() {
            return Vec::new();
        }
        let mut result = Vec::new();
        for index in 0..CFArrayGetCount(sources.0) {
            let source = CFArrayGetValueAtIndex(sources.0, index);
            let category = TISGetInputSourceProperty(source, kTISPropertyInputSourceCategory);
            let selectable =
                TISGetInputSourceProperty(source, kTISPropertyInputSourceIsSelectCapable);
            if category.is_null()
                || CFEqual(category, kTISCategoryKeyboardInputSource) == 0
                || selectable.is_null()
                || CFBooleanGetValue(selectable) == 0
            {
                continue;
            }
            if let (Some(id), Some(name)) = (
                string_property(source, kTISPropertyInputSourceID),
                string_property(source, kTISPropertyLocalizedName),
            ) {
                result.push(InputSource {
                    id,
                    name,
                    languages: languages(source),
                });
            }
        }
        result.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        result.dedup_by(|a, b| a.id == b.id);
        result
    }
}

/// Distributed notifications only mark dirty; the app's main-loop pump reads TIS.
/// The marker also keeps this owner on the main thread through teardown.
struct Watcher {
    changes: Box<Changes>,
    /// Keyboard model switching wants the selected source.
    switching: bool,
    mtm: MainThreadMarker,
}

/// What the one observer marks on every change, each taken by its reader.
struct Changes {
    /// The keyboard layout snapshot must be rebuilt.
    layout: AtomicBool,
    /// Keyboard model switching has not yet seen the selected source.
    source: AtomicBool,
}

thread_local! {
    /// Present from GUI startup for the app's life.
    static WATCHER: RefCell<Option<Watcher>> = const { RefCell::new(None) };
}

/// Starts observing input-source changes for the app's life; later calls do
/// nothing. Hex rebuilds its keyboard layout snapshot on every change.
pub(crate) fn start(mtm: MainThreadMarker) {
    WATCHER.with(|slot| {
        slot.borrow_mut().get_or_insert_with(|| Watcher::new(mtm));
    });
    refresh_shortcut_layout_eligible();
}

/// Turns reporting the selected source to keyboard model switching on or
/// off. Turning it on reports the current source once, so the runtime learns
/// it when switching turns on.
pub(crate) fn observe(mtm: MainThreadMarker, on: bool) {
    start(mtm);
    WATCHER.with(|slot| {
        if let Some(watcher) = slot.borrow_mut().as_mut()
            && watcher.switching != on
        {
            watcher.switching = on;
            watcher.changes.source.store(on, Ordering::Release);
        }
    });
}

/// The current source when it changed since the last call, while keyboard
/// model switching is on.
pub(crate) fn take_change(_mtm: MainThreadMarker) -> Option<Option<String>> {
    WATCHER.with(|slot| slot.borrow().as_ref().and_then(Watcher::poll))
}

/// Whether the selected source changed since the last call, so the keyboard
/// layout snapshot must be rebuilt.
pub(crate) fn take_layout_change(_mtm: MainThreadMarker) -> bool {
    let changed = WATCHER.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|watcher| watcher.changes.layout.swap(false, Ordering::AcqRel))
    });
    if changed {
        refresh_shortcut_layout_eligible();
    }
    changed
}

impl Watcher {
    fn new(mtm: MainThreadMarker) -> Self {
        let watcher = Self {
            changes: Box::new(Changes {
                layout: AtomicBool::new(false),
                source: AtomicBool::new(false),
            }),
            switching: false,
            mtm,
        };
        // SAFETY: the boxed flags have a stable address and outlive registration.
        // 4 = DeliverImmediately, including when Hex is in the background.
        unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetDistributedCenter(),
                (&*watcher.changes as *const Changes).cast(),
                changed,
                kTISNotifySelectedKeyboardInputSourceChanged,
                ptr::null(),
                4,
            );
        }
        watcher
    }

    fn poll(&self) -> Option<Option<String>> {
        (self.switching && self.changes.source.swap(false, Ordering::AcqRel))
            .then(|| current(self.mtm))
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: unregister on the main thread before dropping the boxed flags.
        unsafe {
            CFNotificationCenterRemoveObserver(
                CFNotificationCenterGetDistributedCenter(),
                (&*self.changes as *const Changes).cast(),
                kTISNotifySelectedKeyboardInputSourceChanged,
                ptr::null(),
            );
        }
    }
}

unsafe extern "C" fn changed(_: Ref, observer: *mut c_void, _: Ref, _: Ref, _: Ref) {
    // SAFETY: observer is the flags registered by Watcher, removed before free.
    if let Some(changes) = unsafe { observer.cast::<Changes>().as_ref() } {
        // Fail closed until the main-thread pump reclassifies the new source.
        SHORTCUT_LAYOUT_ELIGIBLE.store(false, Ordering::Release);
        SHORTCUT_PLAIN_LAYOUT_SAFE.store(false, Ordering::Release);
        changes.layout.store(true, Ordering::Release);
        changes.source.store(true, Ordering::Release);
        // The pump idles between events; this wakes it to read the change.
        crate::macos_rune::wake_pump();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_layout_fails_closed_for_ime_non_ascii_and_unknown_sources() {
        assert!(layout_properties_eligible(true, Some(true)));
        assert!(!layout_properties_eligible(true, Some(false)));
        assert!(!layout_properties_eligible(true, None));
        assert!(!layout_properties_eligible(false, Some(true)));
        assert!(!layout_properties_eligible(false, Some(false)));
        assert!(!layout_properties_eligible(false, None));
    }

    #[test]
    fn plain_layer_dead_key_risk_is_safe_only_for_known_plain_layouts() {
        assert!(plain_safe_layout_id(Some("com.apple.keylayout.US")));
        assert!(plain_safe_layout_id(Some("com.apple.keylayout.ABC")));
        assert!(plain_safe_layout_id(Some("com.apple.keylayout.British")));
        // Option dead keys are tracked separately; plain-layer dead-key
        // layouts and unknown layouts take the conservative guard.
        assert!(!plain_safe_layout_id(Some(
            "com.apple.keylayout.USInternational-PC"
        )));
        assert!(!plain_safe_layout_id(Some("com.apple.keylayout.French")));
        assert!(!plain_safe_layout_id(Some("com.example.thirdparty")));
        assert!(!plain_safe_layout_id(None));
    }
}
