use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use color_eyre::eyre::{Result, eyre};

#[cfg(test)]
use crate::app_settings::HotkeyBinding;
use crate::app_settings::{
    FUNCTION_KEY_MASK, HOTKEY_MODIFIERS_MASK, RuntimeHotkey, RuntimeHotkeys,
};
use crate::audio::CaptureInstant;
use crate::continuation::InputActivity;
use crate::dictation::listener_wake::ListenerWake;
use crate::dictation::{BOTH_SIDES_WINDOW, DOUBLE_TAP_WINDOW, MINIMUM_HOLD_DURATION};

pub(crate) mod dictation_key;
mod hotkey;
mod hotkey_action;
#[cfg(hex_capture)]
mod hud_effects;
pub(crate) mod physical_keys;
pub(crate) mod secure_input;
mod tap;
pub use hotkey::DictationHotkey;
pub use hotkey_action::HotkeyAction;
use tap::*;

const ESCAPE_KEY_CODE: u16 = 53;
/// Caps Lock's key code. CoreGraphics reports it as held for as long as it is
/// toggled on, so it never makes a keyboard non-neutral.
const CAPS_LOCK_KEY_CODE: u16 = 57;
/// The key code the Globe (Fn) key reports in its own key events.
const GLOBE_KEY_CODE: u16 = 179;
/// The key code a flags change carries when no key made it: macOS sends one
/// beside Mission Control (F3), sometimes with the Fn flag set mid-gesture.
const NO_KEY_CODE: u16 = 0;

const EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const EVENT_LEFT_MOUSE_UP: u32 = 2;
const EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
const EVENT_RIGHT_MOUSE_UP: u32 = 4;
const EVENT_KEY_DOWN: u32 = 10;
const EVENT_KEY_UP: u32 = 11;
const EVENT_FLAGS_CHANGED: u32 = 12;
const EVENT_OTHER_MOUSE_DOWN: u32 = 25;
const EVENT_OTHER_MOUSE_UP: u32 = 26;
const EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
const EVENT_RIGHT_MOUSE_DRAGGED: u32 = 7;
const EVENT_OTHER_MOUSE_DRAGGED: u32 = 27;
const MOUSE_EVENT_BUTTON_NUMBER: u32 = 3;
#[cfg(hex_capture)]
const EVENT_MOUSE_MOVED: u32 = 5;
#[cfg(hex_capture)]
const EVENT_SCROLL_WHEEL: u32 = 22;
const KEYBOARD_EVENT_AUTOREPEAT: u32 = 8;
#[cfg(hex_capture)]
const SCROLL_WHEEL_DELTA_AXIS_1: u32 = 11;
#[cfg(hex_capture)]
const SCROLL_WHEEL_DELTA_AXIS_2: u32 = 12;
const EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = u32::MAX - 1;
const EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = u32::MAX;
const KEYBOARD_EVENT_KEYCODE: u32 = 9;
#[cfg(hex_capture)]
const EVENT_SOURCE_UNIX_PROCESS_ID: u32 = 41;
const EVENT_SOURCE_USER_DATA: u32 = 42;

// Assistive keyboards inject downstream of HID; observe them alongside hardware input.
const ANNOTATED_SESSION_EVENT_TAP: u32 = 2;
// macOS's own symbolic hot keys are matched in the window server before the
// app and before an annotated-session tap; only a session tap still sees them.
const SESSION_EVENT_TAP: u32 = 1;
// Another app's global shortcut (Carbon hotkeys such as a window manager's
// Option-1) consumes its key before the session, so only HID sees that press.
const HID_EVENT_TAP: u32 = 0;
const HEAD_INSERT_EVENT_TAP: u32 = 0;
const DEFAULT_EVENT_TAP: u32 = 0;
const LISTEN_ONLY_EVENT_TAP: u32 = 1;
const HID_SYSTEM_STATE: u32 = 1;
const COMBINED_SESSION_STATE: u32 = 0;
const STALE_KEY_NEUTRAL_DURATION: Duration = Duration::from_millis(100);
/// A held key repeats well within this (macOS's slowest repeat setting is
/// under 2 s), so a tracked key with no key event for this long is not held,
/// even when both system key states still read it down (#1008).
const TRACKED_KEY_REPEAT_TIMEOUT: Duration = Duration::from_secs(5);
const PHYSICAL_KEY_DOWN_HISTORY: usize = 8;

type EventRef = *mut c_void;
type EventTapCallback = unsafe extern "C" fn(
    proxy: *mut c_void,
    event_type: u32,
    event: EventRef,
    user_info: *mut c_void,
) -> EventRef;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceFlagsState(state_id: u32) -> u64;
    fn CGEventSourceKeyState(state_id: u32, key: u16) -> bool;
    fn CGEventSourceButtonState(state_id: u32, button: u32) -> bool;
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: EventTapCallback,
        user_info: *mut c_void,
    ) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CGEventTapIsEnabled(tap: *mut c_void) -> bool;
    fn CGEventGetFlags(event: EventRef) -> u64;
    fn CGEventGetTimestamp(event: EventRef) -> u64;
    fn CGEventGetIntegerValueField(event: EventRef, field: u32) -> i64;
    fn CGEventGetLocation(event: EventRef) -> CgPoint;
    #[cfg(hex_capture)]
    fn CGEventKeyboardGetUnicodeString(
        event: EventRef,
        max_length: usize,
        actual_length: *mut usize,
        buffer: *mut u16,
    );
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CgPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFMachPortCreateRunLoopSource(
        allocator: *const c_void,
        port: *mut c_void,
        order: isize,
    ) -> *mut c_void;
    fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRemoveSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopRun();
    fn CFRunLoopStop(run_loop: *mut c_void);
    fn CFRunLoopTimerCreate(
        allocator: *const c_void,
        fire_date: f64,
        interval: f64,
        flags: usize,
        order: isize,
        callout: unsafe extern "C" fn(timer: *mut c_void, info: *mut c_void),
        context: *mut RunLoopTimerContext,
    ) -> *mut c_void;
    fn CFRunLoopAddTimer(run_loop: *mut c_void, timer: *mut c_void, mode: *const c_void);
    fn CFRunLoopTimerInvalidate(timer: *mut c_void);
    fn CFAbsoluteTimeGetCurrent() -> f64;
    fn CFMachPortIsValid(port: *mut c_void) -> u8;
    fn CFMachPortInvalidate(port: *mut c_void);
    fn CFRelease(value: *const c_void);
    static kCFRunLoopCommonModes: *const c_void;
}

#[repr(C)]
struct RunLoopTimerContext {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
}

#[derive(Clone, Copy, Debug)]
pub enum InputEvent {
    Flags(u64),
    Key {
        code: u16,
        down: bool,
        flags: u64,
    },
    /// A key press seen at the HID level. It only signals a chord: the session
    /// `Key` events, when they arrive, remain the source of key state.
    PhysicalKeyDown {
        code: u16,
        timing: HidTiming,
    },
    MouseDown,
    TapDisabled,
}

/// How a HID-tap timestamp was read, kept only for diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HidTiming {
    pub raw: u64,
    pub clock: HidClock,
    /// When the tap callback ran.
    pub received_at: CaptureInstant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HidClock {
    MachTicks,
    Nanos,
    /// Neither reading was recent, so the event took its arrival time.
    Arrival,
}

impl HidClock {
    fn as_str(self) -> &'static str {
        match self {
            Self::MachTicks => "mach",
            Self::Nanos => "nanos",
            Self::Arrival => "arrival",
        }
    }
}

/// What ended a press as a chord before it became a dictation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscardCause {
    Key,
    HidKey,
    Mouse,
    ExtraModifier,
}

impl DiscardCause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::HidKey => "hid-key",
            Self::Mouse => "mouse",
            Self::ExtraModifier => "extra-modifier",
        }
    }
}

impl InputEvent {
    pub fn is_escape_down(self) -> bool {
        matches!(
            self,
            Self::Key {
                code: ESCAPE_KEY_CODE,
                down: true,
                ..
            }
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ObservedInputEvent {
    sequence: u64,
    pub event: InputEvent,
    pub capture_at: CaptureInstant,
}

#[derive(Clone, Default)]
pub struct PendingInputEvents(Arc<Mutex<VecDeque<(u64, CaptureInstant)>>>);

impl PendingInputEvents {
    #[cfg(test)]
    pub fn with_pending_for_test(at: CaptureInstant) -> (Self, impl FnOnce()) {
        let pending = Self::default();
        pending.push(0, at);
        let acknowledge = pending.clone();
        (pending, move || acknowledge.acknowledge(0))
    }

    pub fn oldest(&self) -> Option<CaptureInstant> {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .front()
            .map(|(_, at)| *at)
    }

    fn push(&self, sequence: u64, at: CaptureInstant) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back((sequence, at));
    }

    fn acknowledge(&self, sequence: u64) {
        let mut pending = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if pending.front().is_some_and(|(next, _)| *next == sequence) {
            pending.pop_front();
        }
    }
}

/// Extra keys the session tap keeps from the app in front besides Hex's
/// always-bound shortcuts. Published as one policy so Escape and Toggle's
/// cancel shortcut cannot disagree across a listener pass, and a programmatic
/// dictation claims neither.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TapPolicy {
    /// No extra keys claimed (idle, or a programmatic dictation owns input).
    #[default]
    None,
    /// Extra keys claimed by an active capture or dictation.
    Claim {
        /// Keep Escape from the app in front (held Hold dictation past the
        /// hold threshold, Annotate's pre-start shortcut / picker, a visible
        /// Translate result, or a YOLO mode Return that Escape would cancel).
        takes_escape: bool,
        /// Keep the recording machine's cancel shortcut from the app in front.
        cancel: Option<RuntimeHotkey>,
        /// Claim the cancel key by its key alone, with the trigger's own
        /// modifiers still down: a held capture under Labs › Cancel in any
        /// mode.
        cancel_by_key: bool,
    },
}

impl TapPolicy {
    /// The policy for one listener pass. While a programmatic dictation
    /// records, the listener ignores every key so Escape and cancel keys stay
    /// with the owner app. `yolo_return_pending` keeps an Escape meant to
    /// cancel Labs › YOLO mode's Return out of the app in front.
    /// `held_cancel` is the cancel key a held capture takes with the
    /// trigger's modifiers still down.
    pub fn for_listener(
        programmatic: bool,
        capture_escape: bool,
        held_dictation_escape: bool,
        yolo_return_pending: bool,
        recording_cancel: Option<RuntimeHotkey>,
        held_cancel: Option<RuntimeHotkey>,
    ) -> Self {
        if programmatic {
            return Self::None;
        }
        let takes_escape = capture_escape || held_dictation_escape || yolo_return_pending;
        if !takes_escape && recording_cancel.is_none() {
            Self::None
        } else {
            Self::Claim {
                takes_escape,
                cancel: recording_cancel,
                cancel_by_key: held_cancel.is_some(),
            }
        }
    }

    pub fn takes_escape(self) -> bool {
        matches!(
            self,
            Self::Claim {
                takes_escape: true,
                ..
            }
        )
    }

    pub fn cancel(self) -> Option<RuntimeHotkey> {
        match self {
            Self::None => None,
            Self::Claim { cancel, .. } => cancel,
        }
    }

    /// Whether the cancel key is claimed by its key alone: a held capture
    /// under Labs › Cancel in any mode.
    pub fn cancel_by_key(self) -> bool {
        match self {
            Self::None => false,
            Self::Claim { cancel_by_key, .. } => cancel_by_key,
        }
    }
}

pub struct InputMonitor {
    pub events: Receiver<ObservedInputEvent>,
    pub activity: InputActivity,
    pending: PendingInputEvents,
    policy: Arc<Mutex<TapPolicy>>,
    run_loop: Arc<AtomicPtr<c_void>>,
    worker: Option<JoinHandle<()>>,
    /// Held only so dropping the input monitor stops the HID tracker.
    _physical_keys: Option<physical_keys::PhysicalKeyMonitor>,
}

pub struct PendingInputAcknowledgement<'a> {
    pending: &'a PendingInputEvents,
    sequence: u64,
}

impl Drop for PendingInputAcknowledgement<'_> {
    fn drop(&mut self) {
        self.pending.acknowledge(self.sequence);
    }
}

impl InputActivity {
    fn observe(&self, input: InputEvent, suppressed: bool) {
        if !suppressed
            && matches!(
                input,
                InputEvent::Key { down: true, .. } | InputEvent::MouseDown
            )
        {
            self.invalidate();
        }
    }
}

impl InputMonitor {
    /// `wake` is rung after each event is queued, so the listener's idle
    /// wait never sits on a press.
    pub fn start(wake: ListenerWake) -> Result<Self> {
        let (sender, events) = mpsc::channel::<ObservedInputEvent>();
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let activity = InputActivity::default();
        let tap_activity = activity.clone();
        let run_loop = Arc::new(AtomicPtr::new(ptr::null_mut()));
        let tap_run_loop = run_loop.clone();
        let policy = Arc::new(Mutex::new(TapPolicy::None));
        let tap_policy = policy.clone();
        let pending = PendingInputEvents::default();
        let tap_pending = pending.clone();
        let worker = thread::spawn(move || {
            run_event_tap(
                sender,
                tap_activity,
                tap_policy,
                tap_pending,
                tap_run_loop,
                ready_sender,
                wake,
            )
        });
        ready_receiver
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| eyre!("timed out starting the keyboard event tap"))??;
        // Raw HID values sit below macOS's keyboard filter, which rewrites a
        // Caps Lock remapped to Control as Right Control. A failure only
        // leaves the tracker inactive; the tap keeps working.
        let physical_keys = physical_keys::PhysicalKeyMonitor::start();
        Ok(Self {
            events,
            activity,
            pending,
            policy,
            run_loop,
            worker: Some(worker),
            _physical_keys: physical_keys,
        })
    }

    /// Updates what extra keys (Escape, Toggle's cancel shortcut) the session
    /// tap keeps from the app in front.
    pub fn set_tap_policy(&self, policy: TapPolicy) {
        *self
            .policy
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = policy;
    }

    pub fn pending_events(&self) -> PendingInputEvents {
        self.pending.clone()
    }

    pub fn acknowledge_after(&self, event: ObservedInputEvent) -> PendingInputAcknowledgement<'_> {
        PendingInputAcknowledgement {
            pending: &self.pending,
            sequence: event.sequence,
        }
    }
}

impl Drop for InputMonitor {
    fn drop(&mut self) {
        let run_loop = self.run_loop.load(Ordering::Acquire);
        if !run_loop.is_null() {
            // SAFETY: Core Foundation run loops may be stopped from any thread.
            unsafe { CFRunLoopStop(run_loop) };
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// The current AlphaShift bit, used to seed Caps Lock dictation's tap state
/// when its lab turns on.
pub(crate) fn alpha_shift_now() -> bool {
    // SAFETY: a read-only CoreGraphics state query.
    (unsafe { CGEventSourceFlagsState(COMBINED_SESSION_STATE) }
        & crate::caps_lock_dictation::ALPHA_SHIFT_MASK)
        != 0
}

/// The modifier flags that keep a keyboard from reading neutral. Caps Lock's
/// alpha shift is a toggle rather than a hold, and arrow-key metadata can
/// leave SecondaryFn set after release, which `recover_stale_keys_with`
/// ignores too once its own modifier history says Fn is up. The pause has no
/// such history, so it ignores that bit whenever it is set.
const NEUTRAL_BLOCKING_MODIFIERS: u64 = HOTKEY_MODIFIERS_MASK
    & !crate::app_settings::FUNCTION_KEY_MASK
    & !crate::caps_lock_dictation::ALPHA_SHIFT_MASK;

/// The first keyboard key code that reads as held, Caps Lock aside.
fn held_key_with(mut key_down: impl FnMut(u16) -> bool) -> Option<u16> {
    (0..128u16).find(|&code| code != CAPS_LOCK_KEY_CODE && key_down(code))
}

/// Whether a keyboard reporting `flags` and `key_down` reads as neutral: no
/// modifier is down and no key is held. Split from the CoreGraphics reads so
/// the rule is testable without a keyboard.
fn neutral_with(mut flags: impl FnMut() -> u64, key_down: impl FnMut(u16) -> bool) -> bool {
    flags() & NEUTRAL_BLOCKING_MODIFIERS == 0 && held_key_with(key_down).is_none()
}

/// Whether no keyboard key or modifier reads as held, with the physical
/// keyboard's own state agreeing. Labs › Pause from menu bar waits for this
/// before its shortcuts go live again, so a key held while Resume is chosen
/// can never start a capture.
pub(crate) fn keyboard_is_neutral() -> bool {
    // SAFETY: a read-only CoreGraphics state query.
    neutral_with(
        || unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) },
        input_is_held,
    )
}

/// Whether the middle mouse button reads as held now (Labs › Middle mouse
/// dictation checks before a long press counts).
pub(crate) fn middle_button_down() -> bool {
    crate::app_settings::HotkeyKey::mouse_code(crate::middle_mouse_dictation::MIDDLE_BUTTON)
        .is_some_and(input_is_held)
}

/// The first key code that reads as held: what a pending resume is still
/// waiting for, for its one slow warning.
pub(crate) fn held_key_code() -> Option<u16> {
    held_key_with(input_is_held)
}

/// The listener's input channel. The taps' thread and, under Secure Event
/// Input, the main thread's Carbon hotkeys ([`secure_input`]) both send
/// through it; the lock keeps the pending queue in the channel's order.
struct InputSink {
    sender: Mutex<Sender<ObservedInputEvent>>,
    pending: PendingInputEvents,
    next_sequence: AtomicU64,
    /// Wakes the listener's idle wait once the event is queued (#4021).
    wake: ListenerWake,
}

impl InputSink {
    fn new(
        sender: Sender<ObservedInputEvent>,
        pending: PendingInputEvents,
        wake: ListenerWake,
    ) -> Self {
        Self {
            sender: Mutex::new(sender),
            pending,
            next_sequence: AtomicU64::new(0),
            wake,
        }
    }

    /// False once the listener is gone.
    fn send(&self, event: InputEvent, capture_at: CaptureInstant) -> bool {
        let sender = self
            .sender
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let sequence = self.next_sequence.fetch_add(1, Ordering::Relaxed);
        self.pending.push(sequence, capture_at);
        let sent = sender
            .send(ObservedInputEvent {
                sequence,
                event,
                capture_at,
            })
            .is_ok();
        if sent {
            self.wake.ring();
        } else {
            self.pending.acknowledge(sequence);
        }
        sent
    }
}

struct EventTapContext {
    sink: Arc<InputSink>,
    activity: InputActivity,
    policy: Arc<Mutex<TapPolicy>>,
    key_tap: AtomicPtr<c_void>,
    observation_tap: AtomicPtr<c_void>,
    physical_tap: AtomicPtr<c_void>,
    /// Labs › Microphone key alone's tap, present only while its lab is on.
    dictation_key_tap: AtomicPtr<c_void>,
    /// The microphone key's presses the session tap took, with their releases.
    microphone_key: Mutex<crate::app_settings::MicrophoneKey>,
    shortcut_suppression: Mutex<ShortcutSuppression>,
    /// Whether the session tap's last flags change held Fn.
    function_held: AtomicBool,
}

unsafe extern "C" fn physical_event_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: EventRef,
    user_info: *mut c_void,
) -> EventRef {
    if user_info.is_null() {
        return event;
    }
    // SAFETY: `user_info` points to the context allocated by `run_event_tap`.
    let context = unsafe { &*(user_info.cast::<EventTapContext>()) };
    if matches!(
        event_type,
        EVENT_TAP_DISABLED_BY_TIMEOUT | EVENT_TAP_DISABLED_BY_USER_INPUT
    ) {
        // Missing evidence only lets a chord count as a hold, so just resume.
        reenable_disabled_taps(context, event_type, TapKind::Physical.as_str());
        return event;
    }
    if event.is_null()
        || event_type != EVENT_KEY_DOWN
        || crate::app_settings::shortcuts_suspended()
        // SAFETY: CoreGraphics supplied a valid event to this callback.
        || unsafe { CGEventGetIntegerValueField(event, EVENT_SOURCE_USER_DATA) }
            == crate::keyboard::SYNTHETIC_EVENT_MARKER
    {
        return event;
    }
    // SAFETY: CoreGraphics supplied a valid keyboard event.
    let code = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) as u16 };
    // SAFETY: CoreGraphics supplied a valid event.
    let flags = unsafe { CGEventGetFlags(event) };
    let flags = crate::app_settings::normalized_modifier_flags(flags, physical_keys::snapshot());
    if !is_chord_evidence(code, flags, crate::app_settings::runtime_hotkeys()) {
        return event;
    }
    // SAFETY: CoreGraphics supplied a valid event.
    let raw = unsafe { CGEventGetTimestamp(event) };
    let received_at = CaptureInstant::now();
    let (at, clock) = physical_event_instant(raw, received_at);
    send_input(
        context,
        InputEvent::PhysicalKeyDown {
            code,
            timing: HidTiming {
                raw,
                clock,
                received_at,
            },
        },
        at,
    );
    event
}

/// Whether a HID key press can reveal a chord Hex would otherwise miss.
/// Escape ends no dictation, and Hex's own shortcuts act through their session events.
fn is_chord_evidence(code: u16, flags: u64, hotkeys: RuntimeHotkeys) -> bool {
    // The Globe key's own event is the shortcut itself for the dictation
    // shortcuts that can hold Fn: the main, second, raw, and extra ones. Any
    // other shortcut's Fn chord is still evidence of one.
    let own_globe_key = std::iter::once(hotkeys.dictation)
        .chain(hotkeys.second_dictation)
        .chain(hotkeys.raw_dictation)
        .chain(hotkeys.translate)
        .chain(hotkeys.extra_dictation.into_iter().flatten())
        .any(|binding| is_own_globe_key(code, binding));
    code != ESCAPE_KEY_CODE
        && !own_globe_key
        && !hotkeys
            .all()
            .iter()
            .flatten()
            .any(|hotkey| hotkey.matches_key_press(code, flags))
}

/// The Globe key's own key event, which some keyboards and remappers
/// (Karabiner-Elements) send beside the Fn modifier change. For a binding
/// that holds Fn, it is the shortcut itself, never a chord.
fn is_own_globe_key(code: u16, binding: RuntimeHotkey) -> bool {
    code == GLOBE_KEY_CODE && binding.modifiers.function && binding.key_code != Some(code)
}

/// A flags change no key made (Mission Control's, during a trackpad
/// gesture) keeps Fn as it was: it can neither press nor release it. Only
/// the Globe key's own flags change moves Fn.
fn keyless_function_kept(code: u16, flags: u64, function_held: bool) -> u64 {
    if code != NO_KEY_CODE {
        flags
    } else if function_held {
        flags | FUNCTION_KEY_MASK
    } else {
        flags & !FUNCTION_KEY_MASK
    }
}

/// HID-tap timestamps arrive as Mach ticks on Apple Silicon and as
/// nanoseconds on some events; keep whichever reading is recent, else `now`.
fn physical_event_instant(raw: u64, now: CaptureInstant) -> (CaptureInstant, HidClock) {
    const RECENT: Duration = Duration::from_secs(5);
    [
        (CaptureInstant::from_mach_ticks(raw), HidClock::MachTicks),
        (CaptureInstant::from_nanos(raw), HidClock::Nanos),
    ]
    .into_iter()
    .find(|(at, _)| {
        now.checked_duration_since(*at)
            .is_some_and(|age| age <= RECENT)
    })
    .unwrap_or((now, HidClock::Arrival))
}

/// Signed milliseconds from `from` to `to`.
fn signed_ms(to: CaptureInstant, from: CaptureInstant) -> f64 {
    (i128::from(to.as_nanos()) - i128::from(from.as_nanos())) as f64 / 1e6
}

unsafe extern "C" fn event_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: EventRef,
    user_info: *mut c_void,
) -> EventRef {
    if user_info.is_null() {
        return event;
    }
    // SAFETY: `user_info` points to the context allocated by `run_event_tap`.
    let context = unsafe { &*(user_info.cast::<EventTapContext>()) };
    if matches!(
        event_type,
        EVENT_TAP_DISABLED_BY_TIMEOUT | EVENT_TAP_DISABLED_BY_USER_INPUT
    ) {
        // The key and modifier taps share this callback.
        reenable_disabled_taps(context, event_type, "session");
        // A middle-button or screenshot release may have gone missing with the tap.
        crate::middle_mouse_dictation::reset();
        #[cfg(hex_capture)]
        crate::screenshots::reset_tap();
        send_input(context, InputEvent::TapDisabled, CaptureInstant::ZERO);
        return event;
    }
    if event.is_null() {
        return event;
    }
    // SAFETY: CoreGraphics supplied a valid event to this callback.
    if unsafe { CGEventGetIntegerValueField(event, EVENT_SOURCE_USER_DATA) }
        == crate::keyboard::SYNTHETIC_EVENT_MARKER
    {
        // The chord breaker has already passed the HID and session taps and
        // global monitors that watch for modifier taps; the focused app would
        // only beep at it.
        let chord_breaker = matches!(event_type, EVENT_KEY_DOWN | EVENT_KEY_UP)
            // SAFETY: CoreGraphics supplied a valid keyboard event.
            && unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) }
                == i64::from(crate::keyboard::CHORD_BREAKER_KEY_CODE);
        return if chord_breaker {
            ptr::null_mut()
        } else {
            event
        };
    }
    #[cfg(hex_capture)]
    {
        hud_effects::observe_mouse(event_type, event);
        hud_effects::observe_key_release(event_type, event);
    }
    // Labs › Middle mouse dictation: the gesture only watches the middle
    // button, whose press, drag, and release still reach the app below. A
    // middle button bound as a shortcut is that shortcut's alone.
    // A press that drags (panning, autoscroll) is the app's, never a long
    // press.
    if matches!(
        event_type,
        EVENT_OTHER_MOUSE_DOWN | EVENT_OTHER_MOUSE_UP | EVENT_OTHER_MOUSE_DRAGGED
    ) && crate::labs::middle_mouse_dictation()
        // SAFETY: CoreGraphics supplied a valid mouse event.
        && unsafe { CGEventGetIntegerValueField(event, MOUSE_EVENT_BUTTON_NUMBER) }
            == i64::from(crate::middle_mouse_dictation::MIDDLE_BUTTON)
        && !middle_button_bound(crate::app_settings::runtime_hotkeys())
    {
        // SAFETY: CoreGraphics supplied a valid mouse event.
        let CgPoint { x, y } = unsafe { CGEventGetLocation(event) };
        match event_type {
            EVENT_OTHER_MOUSE_DOWN => {
                crate::middle_mouse_dictation::press(CaptureInstant::now(), (x, y));
            }
            EVENT_OTHER_MOUSE_DRAGGED => crate::middle_mouse_dictation::drag((x, y)),
            _ => crate::middle_mouse_dictation::reset(),
        }
    }
    // Labs › Caps Lock dictation: every AlphaShift change, including Hex's
    // own lock reset, reaches the gate; no IOKit runs on this thread.
    if event_type == EVENT_FLAGS_CHANGED {
        // SAFETY: CoreGraphics supplied a valid event to this callback.
        let flags = unsafe { CGEventGetFlags(event) };
        let shift = flags & crate::caps_lock_dictation::ALPHA_SHIFT_MASK != 0;
        if crate::caps_lock_dictation::alpha_shift_changed(shift) {
            // SAFETY: CoreGraphics supplied a valid event.
            let at = CaptureInstant::from_nanos(unsafe { CGEventGetTimestamp(event) });
            crate::caps_lock_dictation::alpha_shift(shift, at);
        }
    }
    #[cfg(hex_capture)]
    let screenshot_swallows = match screenshot_tap(event_type, event) {
        crate::screenshots::Take::No => false,
        crate::screenshots::Take::Only => return ptr::null_mut(),
        crate::screenshots::Take::AfterListener => true,
    };
    #[cfg(hex_capture)]
    let list_swallows = screenshot_swallows
        || match list_tap(event_type, event) {
            ListSwallow::No => false,
            ListSwallow::Only => return ptr::null_mut(),
            ListSwallow::AfterListener => true,
        };
    #[cfg(not(hex_capture))]
    let list_swallows = false;
    #[cfg(hex_capture)]
    let capture_key = if crate::capture_host::wants_input() {
        match report_capture_input(event_type, event) {
            CaptureTap::Only => return event,
            CaptureTap::Shared => None,
            CaptureTap::Key(key) => Some(key),
        }
    } else {
        None
    };
    // A press anywhere while the list or suggestions are open may fold it; the click still
    // goes to the app and to the listener as chord evidence.
    #[cfg(hex_capture)]
    if matches!(
        event_type,
        EVENT_LEFT_MOUSE_DOWN | EVENT_RIGHT_MOUSE_DOWN | EVENT_OTHER_MOUSE_DOWN
    ) && (crate::capture_host::list_open()
        || crate::capture_host::suggesting()
        || crate::capture_host::popover_open())
    {
        crate::capture_host::capsule_key(crate::capture_host::CapsuleKey::Press);
    }
    if matches!(
        event_type,
        EVENT_LEFT_MOUSE_DRAGGED | EVENT_RIGHT_MOUSE_DRAGGED | EVENT_OTHER_MOUSE_DRAGGED
    ) {
        // A swallowed press must not leak a drag into the foreground app.
        // SAFETY: CoreGraphics supplied a valid mouse event.
        let button = unsafe { CGEventGetIntegerValueField(event, MOUSE_EVENT_BUTTON_NUMBER) };
        let suppress = !crate::app_settings::shortcuts_suspended()
            && u16::try_from(button).ok().is_some_and(|button| {
                context
                    .shortcut_suppression
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .suppresses_mouse_drag(button)
            });
        return if suppress { ptr::null_mut() } else { event };
    }
    let input = match event_type {
        EVENT_FLAGS_CHANGED => {
            // SAFETY: CoreGraphics supplied a valid event to this callback.
            let (flags, code) = unsafe {
                (
                    CGEventGetFlags(event),
                    CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) as u16,
                )
            };
            let held = context.function_held.load(Ordering::Relaxed);
            let flags = keyless_function_kept(code, flags, held);
            context
                .function_held
                .store(flags & FUNCTION_KEY_MASK != 0, Ordering::Relaxed);
            InputEvent::Flags(crate::app_settings::normalized_modifier_flags(
                flags,
                physical_keys::snapshot(),
            ))
        }
        EVENT_KEY_DOWN | EVENT_KEY_UP => InputEvent::Key {
            // SAFETY: CoreGraphics supplied a valid keyboard event.
            code: unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) as u16 },
            down: event_type == EVENT_KEY_DOWN,
            // SAFETY: CoreGraphics supplied a valid event.
            flags: crate::app_settings::normalized_modifier_flags(
                unsafe { CGEventGetFlags(event) },
                physical_keys::snapshot(),
            ),
        },
        EVENT_LEFT_MOUSE_DOWN
        | EVENT_RIGHT_MOUSE_DOWN
        | EVENT_OTHER_MOUSE_DOWN
        | EVENT_LEFT_MOUSE_UP
        | EVENT_RIGHT_MOUSE_UP
        | EVENT_OTHER_MOUSE_UP => {
            // SAFETY: CoreGraphics supplied a valid mouse event.
            let button = unsafe { CGEventGetIntegerValueField(event, MOUSE_EVENT_BUTTON_NUMBER) };
            let Ok(button) = u16::try_from(button) else {
                return event;
            };
            let down = matches!(
                event_type,
                EVENT_LEFT_MOUSE_DOWN | EVENT_RIGHT_MOUSE_DOWN | EVENT_OTHER_MOUSE_DOWN
            );
            // SAFETY: CoreGraphics supplied a valid event.
            let flags = unsafe { CGEventGetFlags(event) };
            let input = mouse_input(button, down, flags, crate::app_settings::runtime_hotkeys())
                .or_else(|| {
                    // A settings change can remove the binding before release.
                    // Finish the original press's bookkeeping and suppression.
                    (!down)
                        .then(|| {
                            context
                                .shortcut_suppression
                                .lock()
                                .unwrap_or_else(|error| error.into_inner())
                                .tracked_mouse_release(button, flags)
                        })
                        .flatten()
                });
            let Some(input) = input else {
                return event;
            };
            input
        }
        _ => return event,
    };
    // Both taps are annotated-session taps: their timestamps are nanoseconds.
    // Physical HID events used raw Mach ticks on the tested Apple Silicon system.
    // SAFETY: CoreGraphics supplied a valid event to this callback.
    let capture_at = CaptureInstant::from_nanos(unsafe { CGEventGetTimestamp(event) });
    if crate::app_settings::shortcuts_suspended() {
        #[cfg(hex_capture)]
        hud_effects::observe_key(event_type, event, true);
        context.activity.observe(input, false);
        context
            .shortcut_suppression
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .reset();
        return event;
    }
    let delivered = send_input(context, input, capture_at);
    let mut suppression = context
        .shortcut_suppression
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut hotkeys = crate::app_settings::runtime_hotkeys();
    let policy = *context
        .policy
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    hotkeys.cancel = policy.cancel();
    hotkeys.cancel_any_mode = policy.cancel_by_key();
    let suppress = suppression.process_all(input, hotkeys, delivered, policy.takes_escape());
    drop(suppression);
    context.activity.observe(input, suppress);
    // A key Hex consumed (its shortcuts, Escape) was never the app's chord.
    #[cfg(hex_capture)]
    {
        hud_effects::observe_key(event_type, event, suppress || list_swallows);
        if let Some(key) = capture_key
            && !suppress
            && !list_swallows
        {
            crate::capture_host::report_input(capture_at, key);
        }
    }
    if suppress || list_swallows {
        ptr::null_mut()
    } else {
        event
    }
}

/// What the session tap does with a key while the capture capsule's list
/// is open (`capture_host::list_open`).
#[cfg(hex_capture)]
enum ListSwallow {
    /// Not the list's.
    No,
    /// The list's Escape: kept from the app and from the listener, so it
    /// cancels nothing else.
    Only,
    /// The list's, or the release of a key it took: kept from the app, but
    /// the listener still sees it, so a held ⌥ typing a character stays a
    /// chord rather than a dictation.
    AfterListener,
}

/// Whether the capsule's list or suggestions may take a key press: only
/// while captures are on, something is open, and shortcuts are live (no
/// binding is being recorded and Hex isn't paused). With captures turned
/// off, a capsule left open takes nothing.
#[cfg(hex_capture)]
fn list_takes_keys(capture_on: bool, open: bool, suspended: bool) -> bool {
    capture_on && open && !suspended
}

/// Hands Labs › Screenshots its keys (`screenshots::key`): its shortcut,
/// and Escape and Space while its picker shows.
#[cfg(hex_capture)]
fn screenshot_tap(event_type: u32, event: EventRef) -> crate::screenshots::Take {
    if event_type == EVENT_FLAGS_CHANGED {
        // SAFETY: CoreGraphics supplied a valid flags-changed event.
        let flags = crate::app_settings::normalized_modifier_flags(
            unsafe { CGEventGetFlags(event) },
            physical_keys::snapshot(),
        );
        crate::screenshots::modifiers(flags);
        return crate::screenshots::Take::No;
    }
    if !matches!(event_type, EVENT_KEY_DOWN | EVENT_KEY_UP) {
        return crate::screenshots::Take::No;
    }
    // SAFETY: CoreGraphics supplied a valid keyboard event.
    let (code, repeat, raw_flags) = unsafe {
        (
            CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) as u16,
            CGEventGetIntegerValueField(event, KEYBOARD_EVENT_AUTOREPEAT) != 0,
            CGEventGetFlags(event),
        )
    };
    let flags =
        crate::app_settings::normalized_modifier_flags(raw_flags, physical_keys::snapshot());
    crate::screenshots::key(crate::screenshots::Key {
        code,
        down: event_type == EVENT_KEY_DOWN,
        repeat,
        flags,
    })
}

/// Hands the open list its keys (`capture_host::list_key`) on the tap's
/// thread; their releases stay with it even after it closes.
#[cfg(hex_capture)]
/// What a key press types in the active layout.
fn typed_text(event: EventRef) -> String {
    let mut typed = [0u16; 8];
    let mut length = 0usize;
    // SAFETY: CoreGraphics supplied a valid event, and the buffer holds
    // `typed.len()` UTF-16 units; it writes at most that many and reports
    // how many in `length`.
    unsafe { CGEventKeyboardGetUnicodeString(event, typed.len(), &mut length, typed.as_mut_ptr()) };
    String::from_utf16_lossy(&typed[..length.min(typed.len())])
}

fn list_tap(event_type: u32, event: EventRef) -> ListSwallow {
    use crate::capture_host::{CapsuleKey, ListTap, capsule_key, list_key, list_open, suggesting};
    static TAKEN: Mutex<u128> = Mutex::new(0);
    // Shift is followed always, so a release while nothing showed never
    // leaves it stuck down; the list or suggestions hear each change.
    static SHIFT: AtomicBool = AtomicBool::new(false);
    if event_type == EVENT_FLAGS_CHANGED {
        const SHIFT_MASK: u64 = 1 << 17;
        // SAFETY: CoreGraphics supplied a valid event.
        let down = unsafe { CGEventGetFlags(event) } & SHIFT_MASK != 0;
        if SHIFT.swap(down, Ordering::Relaxed) != down
            && list_takes_keys(
                crate::app_settings::capture_on(),
                list_open() || suggesting(),
                crate::app_settings::shortcuts_suspended(),
            )
        {
            capsule_key(CapsuleKey::Shift(down));
        }
        return ListSwallow::No;
    }
    if !matches!(event_type, EVENT_KEY_DOWN | EVENT_KEY_UP) {
        return ListSwallow::No;
    }
    // SAFETY: CoreGraphics supplied a valid keyboard event.
    let code = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) } as u16;
    let Some(bit) = 1u128.checked_shl(u32::from(code)) else {
        return ListSwallow::No;
    };
    let mut taken = TAKEN.lock().unwrap_or_else(|error| error.into_inner());
    if event_type == EVENT_KEY_UP {
        let ours = *taken & bit != 0;
        *taken &= !bit;
        return if ours {
            ListSwallow::AfterListener
        } else {
            ListSwallow::No
        };
    }
    if *taken & bit != 0 {
        if !crate::paste::browse::active()
            && list_takes_keys(
                crate::app_settings::capture_on(),
                list_open(),
                crate::app_settings::shortcuts_suspended(),
            )
        {
            // SAFETY: CoreGraphics supplied a valid event.
            let flags = unsafe { CGEventGetFlags(event) };
            if let ListTap::Key(key) = list_key(code, flags, &typed_text(event))
                && key.repeats_in_search()
            {
                drop(taken);
                capsule_key(key);
            }
        }
        return ListSwallow::Only;
    }
    if crate::paste::browse::active() && !crate::app_settings::shortcuts_suspended() {
        use crate::paste::browse::{self, Key, KeyUse, Nav};
        // SAFETY: CoreGraphics supplied a valid keyboard event.
        let (flags, repeat) = unsafe {
            (
                CGEventGetFlags(event),
                CGEventGetIntegerValueField(event, KEYBOARD_EVENT_AUTOREPEAT) != 0,
            )
        };
        let bindings = crate::app_settings::runtime_hotkeys();
        let paste_last = bindings.paste_last;
        let trigger = paste_last.is_some_and(|key| key.matches_key_press(code, flags));
        let other_shortcut = !trigger
            && bindings
                .all()
                .iter()
                .flatten()
                .any(|key| key.matches_key_press(code, flags));
        let typed = typed_text(event);
        let key = Key {
            code,
            repeat,
            trigger,
            trigger_key: paste_last.is_some_and(|key| key.key_code == Some(code)),
            other_shortcut,
            copy: Key::copies(code, flags, &typed),
            typed: Key::types(flags, &typed),
        };
        match browse::key_use(key, browse::open()) {
            KeyUse::Nav(nav) if browse::nav(nav) => {
                *taken |= bit;
                return ListSwallow::Only;
            }
            KeyUse::Swallow => {
                *taken |= bit;
                return ListSwallow::Only;
            }
            KeyUse::Pass => {}
            KeyUse::Nav(_) | KeyUse::Close => {
                browse::nav(Nav::Cancel);
            }
        }
    }
    let suggesting = suggesting();
    if !list_takes_keys(
        crate::app_settings::capture_on(),
        list_open() || suggesting,
        crate::app_settings::shortcuts_suspended(),
    ) {
        return ListSwallow::No;
    }
    // SAFETY: CoreGraphics supplied a valid event.
    let flags = unsafe { CGEventGetFlags(event) };
    if crate::app_settings::runtime_hotkeys()
        .all()
        .iter()
        .flatten()
        .any(|hotkey| hotkey.matches_key_press(code, flags))
    {
        return ListSwallow::No;
    }
    let typed = typed_text(event);
    match list_key(code, flags, &typed) {
        // The suggestions take only what their keys say (the toast's Return
        // and Tab, and text once the pointer moved onto them); the rest goes
        // on (the capture shortcut reaches them through the listener).
        ListTap::Key(key) if suggesting => {
            *taken |= bit;
            drop(taken);
            if capsule_key(key) {
                ListSwallow::AfterListener
            } else {
                *TAKEN.lock().unwrap_or_else(|error| error.into_inner()) &= !bit;
                ListSwallow::No
            }
        }
        _ if suggesting => ListSwallow::No,
        ListTap::Pass => ListSwallow::No,
        ListTap::Swallow => {
            *taken |= bit;
            ListSwallow::AfterListener
        }
        ListTap::Key(key) => {
            *taken |= bit;
            drop(taken);
            let escape = key == CapsuleKey::Escape;
            capsule_key(key);
            if escape {
                ListSwallow::Only
            } else {
                ListSwallow::AfterListener
            }
        }
    }
}

/// What the session tap does with an event while a capture records.
#[cfg(hex_capture)]
enum CaptureTap {
    /// Reported; only a capture wants it, so the listener never sees it.
    Only,
    /// Reported, and it goes on to the listener too (mouse downs, modifier
    /// changes) or isn't a capture's (key ups, other buttons).
    Shared,
    /// A fresh key press: reported after suppression, only if it reaches
    /// the app, and never while a shortcut is being recorded.
    Key(crate::capture_host::Tapped),
}

/// Reports a pointer or modifier event to a recording capture
/// (`capture_host::report_input`) and says what else happens to the event.
#[cfg(hex_capture)]
fn report_capture_input(event_type: u32, event: EventRef) -> CaptureTap {
    use crate::capture_host::{Tapped, modifiers, report_input};
    use scrawl_capture::hosted_input::HostInput;
    // SAFETY: CoreGraphics supplied a valid event to this callback.
    let at = CaptureInstant::from_nanos(unsafe { CGEventGetTimestamp(event) });
    // SAFETY: CoreGraphics supplied a valid event.
    let flags = unsafe { CGEventGetFlags(event) };
    // SAFETY: CoreGraphics supplied a valid event; every event has a location.
    let CgPoint { x, y } = unsafe { CGEventGetLocation(event) };
    let held = modifiers(flags);
    let (input, capture_only) = match event_type {
        EVENT_LEFT_MOUSE_DOWN
        | EVENT_RIGHT_MOUSE_DOWN
        | EVENT_LEFT_MOUSE_UP
        | EVENT_RIGHT_MOUSE_UP => (
            Tapped::Pointer(HostInput::Button {
                down: matches!(event_type, EVENT_LEFT_MOUSE_DOWN | EVENT_RIGHT_MOUSE_DOWN),
                right: matches!(event_type, EVENT_RIGHT_MOUSE_DOWN | EVENT_RIGHT_MOUSE_UP),
                x,
                y,
                modifiers: held,
            }),
            !matches!(event_type, EVENT_LEFT_MOUSE_DOWN | EVENT_RIGHT_MOUSE_DOWN),
        ),
        EVENT_MOUSE_MOVED
        | EVENT_LEFT_MOUSE_DRAGGED
        | EVENT_RIGHT_MOUSE_DRAGGED
        | EVENT_OTHER_MOUSE_DRAGGED => (
            Tapped::Pointer(HostInput::Moved {
                x,
                y,
                modifiers: held,
            }),
            true,
        ),
        EVENT_SCROLL_WHEEL => (
            Tapped::Pointer(HostInput::Scroll {
                x,
                y,
                // SAFETY: CoreGraphics supplied a valid scroll event.
                dx: unsafe { CGEventGetIntegerValueField(event, SCROLL_WHEEL_DELTA_AXIS_2) } as f64,
                // SAFETY: CoreGraphics supplied a valid scroll event.
                dy: unsafe { CGEventGetIntegerValueField(event, SCROLL_WHEEL_DELTA_AXIS_1) } as f64,
            }),
            true,
        ),
        EVENT_FLAGS_CHANGED => (
            Tapped::Pointer(HostInput::ModifiersChanged {
                x,
                y,
                modifiers: held,
            }),
            false,
        ),
        // SAFETY: CoreGraphics supplied a valid keyboard event.
        EVENT_KEY_DOWN
            if unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_AUTOREPEAT) } == 0 =>
        {
            return CaptureTap::Key(Tapped::Key {
                // SAFETY: CoreGraphics supplied a valid keyboard event.
                code: unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) as u16 },
                flags,
            });
        }
        EVENT_OTHER_MOUSE_DOWN | EVENT_KEY_DOWN | EVENT_KEY_UP => return CaptureTap::Shared,
        _ => return CaptureTap::Only,
    };
    report_input(at, input);
    if capture_only {
        CaptureTap::Only
    } else {
        CaptureTap::Shared
    }
}

fn send_input(context: &EventTapContext, event: InputEvent, capture_at: CaptureInstant) -> bool {
    #[cfg(hex_capture)]
    if matches!(event, InputEvent::TapDisabled) {
        hud_effects::tap_disabled();
    }
    let sent = context.sink.send(event, capture_at);
    if !sent {
        // SAFETY: The callback runs on the event-tap thread's run loop.
        unsafe { CFRunLoopStop(CFRunLoopGetCurrent()) };
    }
    sent
}

#[derive(Default)]
struct ShortcutSuppression {
    // Repeats and releases keep the original press's suppression decision.
    key_presses: HashMap<u16, bool>,
}

impl ShortcutSuppression {
    fn tracked_mouse_release(&self, button: u16, flags: u64) -> Option<InputEvent> {
        let code = crate::app_settings::HotkeyKey::mouse_code(button)?;
        self.key_presses
            .contains_key(&code)
            .then_some(InputEvent::Key {
                code,
                down: false,
                flags,
            })
    }

    fn suppresses_mouse_drag(&self, button: u16) -> bool {
        crate::app_settings::HotkeyKey::mouse_code(button)
            .and_then(|code| self.key_presses.get(&code))
            .copied()
            .unwrap_or(false)
    }

    fn reset(&mut self) {
        self.key_presses.clear();
    }

    /// Whether the tap keeps `input` from the app in front: Hex's shortcuts,
    /// Escape while Hex takes it, and `hotkeys.cancel`, which the caller
    /// leaves set only while a recording runs. `hotkeys.cancel_any_mode` also
    /// claims the cancel key by its key alone, for a held capture whose
    /// trigger's modifiers are still down.
    fn process_all(
        &mut self,
        input: InputEvent,
        hotkeys: RuntimeHotkeys,
        delivered: bool,
        takes_escape: bool,
    ) -> bool {
        let bindings = hotkeys.all();
        match input {
            InputEvent::Key {
                code,
                down: true,
                flags,
            } => *self.key_presses.entry(code).or_insert_with(|| {
                delivered
                    && ((code == ESCAPE_KEY_CODE && takes_escape)
                        || bindings
                            .iter()
                            .flatten()
                            .chain(hotkeys.cancel.iter())
                            .any(|hotkey| hotkey.matches_key_press(code, flags))
                        || (hotkeys.cancel_any_mode
                            && hotkeys
                                .cancel
                                .is_some_and(|cancel| cancel.key_code == Some(code))))
            }),
            InputEvent::Key {
                code, down: false, ..
            } => self.key_presses.remove(&code).unwrap_or(false),
            _ => false,
        }
    }

    #[cfg(test)]
    fn process(
        &mut self,
        input: InputEvent,
        paste_key_code: u16,
        hotkey: RuntimeHotkey,
        delivered: bool,
    ) -> bool {
        let mut paste_last = HotkeyBinding::paste_last_default().runtime();
        paste_last.key_code = Some(paste_key_code);
        self.process_all(
            input,
            RuntimeHotkeys {
                dictation: hotkey,
                paste_last: Some(paste_last),
                ..RuntimeHotkeys::default()
            },
            delivered,
            false,
        )
    }
}

fn paste_action(input: InputEvent, hotkeys: RuntimeHotkeys) -> Option<HotkeyAction> {
    let InputEvent::Key {
        code,
        down: true,
        flags,
    } = input
    else {
        return None;
    };
    hotkeys
        .paste_last
        .filter(|binding| binding.matches_key_press(code, flags))
        .map(|_| HotkeyAction::PasteLast)
}

/// Labs › Model switch shortcut, matched like Paste Last: its press is Hex's
/// and nothing else acts on it.
fn model_switch_action(input: InputEvent, hotkeys: RuntimeHotkeys) -> Option<HotkeyAction> {
    let InputEvent::Key {
        code,
        down: true,
        flags,
    } = input
    else {
        return None;
    };
    hotkeys
        .model_switch
        .filter(|binding| binding.matches_key_press(code, flags))
        .map(|_| HotkeyAction::ModelSwitch)
}

/// Labs › Meeting shortcut, matched like Paste Last: its press is Hex's and
/// toggles meeting recording.
fn meeting_action(input: InputEvent, hotkeys: RuntimeHotkeys) -> Option<HotkeyAction> {
    let InputEvent::Key {
        code,
        down: true,
        flags,
    } = input
    else {
        return None;
    };
    hotkeys
        .meeting
        .filter(|binding| binding.matches_key_press(code, flags))
        .map(|_| HotkeyAction::Meeting)
}

#[cfg(test)]
fn paste_action_on(input: InputEvent, paste_key_code: u16) -> Option<HotkeyAction> {
    let mut hotkeys = RuntimeHotkeys::default();
    if let Some(binding) = &mut hotkeys.paste_last {
        binding.key_code = Some(paste_key_code);
    }
    paste_action(input, hotkeys)
}
