//! Native CoreAudio property listeners for meeting system-audio capture.
//!
//! Replaces 2-second default-output polling with event-driven CoreAudio
//! notifications (`AudioObjectAddPropertyListenerBlock`). Listener blocks run
//! on CoreAudio's non-real-time notification thread (never the audio IOProc
//! thread), set atomic event bits, and wake the supervisor thread's condvar so
//! route switches trigger a 150 ms debounced in-place swap.
//!
//! Every listener holds its `RcBlock` and unregisters cleanly with
//! `AudioObjectRemovePropertyListenerBlock` on `Drop`. Because the block
//! captures only an `Arc<ListenerSignal>`, any in-flight CoreAudio callback
//! racing `Drop` remains memory-safe.

use std::ptr::NonNull;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use block2::RcBlock;
use objc2_core_audio::{
    AudioObjectAddPropertyListenerBlock, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectRemovePropertyListenerBlock, kAudioDevicePropertyDeviceIsAlive,
    kAudioDevicePropertyDeviceIsRunningSomewhere, kAudioDevicePropertyNominalSampleRate,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDevices,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
};

use super::tap_state::RouteEvents;

const BIT_DEFAULT_OUTPUT: u8 = 1 << 0;
const BIT_DEVICE_CHANGED: u8 = 1 << 1;
const BIT_DEVICES_LIST: u8 = 1 << 2;
const BIT_PLAYBACK_STATE: u8 = 1 << 3;

#[derive(Clone, Copy, Debug)]
pub(super) enum ListenerKind {
    DefaultOutput,
    DeviceChanged,
    DevicesList,
    PlaybackState,
}

impl ListenerKind {
    fn bit(self) -> u8 {
        match self {
            Self::DefaultOutput => BIT_DEFAULT_OUTPUT,
            Self::DeviceChanged => BIT_DEVICE_CHANGED,
            Self::DevicesList => BIT_DEVICES_LIST,
            Self::PlaybackState => BIT_PLAYBACK_STATE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct SignalBatch {
    pub(super) route: RouteEvents,
    pub(super) playback_state_changed: bool,
}

/// Atomic event bitset plus a condvar wake-up shared between CoreAudio's
/// property-listener callbacks and the supervisor thread. Never touched from
/// the real-time audio IOProc thread.
pub(super) struct ListenerSignal {
    bits: AtomicU8,
    wake_lock: Mutex<u64>,
    wake_cv: Condvar,
}

impl ListenerSignal {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU8::new(0),
            wake_lock: Mutex::new(0),
            wake_cv: Condvar::new(),
        })
    }

    pub(super) fn notify(&self, kind: ListenerKind) {
        self.bits.fetch_or(kind.bit(), Ordering::AcqRel);
        let mut generation = self
            .wake_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *generation = generation.wrapping_add(1);
        self.wake_cv.notify_one();
    }

    /// Atomically drains all pending listener notifications.
    pub(super) fn take(&self) -> SignalBatch {
        let bits = self.bits.swap(0, Ordering::AcqRel);
        SignalBatch {
            route: RouteEvents {
                default_output_changed: bits & BIT_DEFAULT_OUTPUT != 0,
                device_changed: bits & BIT_DEVICE_CHANGED != 0,
                devices_list_changed: bits & BIT_DEVICES_LIST != 0,
            },
            playback_state_changed: bits & BIT_PLAYBACK_STATE != 0,
        }
    }

    /// Waits up to `timeout` or until any CoreAudio property listener fires.
    pub(super) fn wait_timeout(&self, timeout: Duration) {
        if timeout.is_zero() || self.bits.load(Ordering::Acquire) != 0 {
            return;
        }
        let guard = self
            .wake_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.bits.load(Ordering::Acquire) != 0 {
            return;
        }
        let _ = self.wake_cv.wait_timeout(guard, timeout);
    }
}

/// RAII registration of one CoreAudio property listener block.
struct PropertyListener {
    object: AudioObjectID,
    address: AudioObjectPropertyAddress,
    block: RcBlock<dyn Fn(u32, NonNull<AudioObjectPropertyAddress>)>,
}

impl PropertyListener {
    fn register(
        object: AudioObjectID,
        selector: u32,
        signal: Arc<ListenerSignal>,
        kind: ListenerKind,
    ) -> Option<Self> {
        let address = AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        };
        let block = RcBlock::new(
            move |_count: u32, _addresses: NonNull<AudioObjectPropertyAddress>| {
                signal.notify(kind);
            },
        );
        // SAFETY: `address` is valid for the call, `None` dispatch queue
        // invokes the block directly on CoreAudio's notification thread, and
        // CoreAudio copies and retains `block` until removal completes.
        let status = unsafe {
            AudioObjectAddPropertyListenerBlock(
                object,
                NonNull::from(&address),
                None,
                RcBlock::as_ptr(&block),
            )
        };
        if status != 0 {
            tracing::debug!(
                object,
                selector,
                status,
                "could not register CoreAudio property listener"
            );
            return None;
        }
        Some(Self {
            object,
            address,
            block,
        })
    }
}

impl Drop for PropertyListener {
    fn drop(&mut self) {
        // SAFETY: `self.block` is the exact block registered in `register`.
        // A non-zero OSStatus (for example when a hot-unplugged device object
        // is already gone) is harmless.
        let _ = unsafe {
            AudioObjectRemovePropertyListenerBlock(
                self.object,
                NonNull::from(&self.address),
                None,
                RcBlock::as_ptr(&self.block),
            )
        };
    }
}

/// Owns the system-level and active-device CoreAudio property listeners for
/// one `ProcessTapSource`. Dropping it unregisters every listener cleanly.
pub(super) struct RouteListeners {
    signal: Arc<ListenerSignal>,
    _system: Vec<PropertyListener>,
    watched_device: Option<AudioObjectID>,
    device: Vec<PropertyListener>,
}

impl RouteListeners {
    /// Registers system-level listeners (`DefaultOutputDevice` when
    /// `watch_default_output` is true, plus `Devices`) and optionally attaches
    /// per-device listeners to `initial_device`.
    pub(super) fn new(
        signal: Arc<ListenerSignal>,
        watch_default_output: bool,
        initial_device: Option<AudioObjectID>,
    ) -> Self {
        let system_object = kAudioObjectSystemObject as AudioObjectID;
        let mut system = Vec::new();
        if watch_default_output
            && let Some(listener) = PropertyListener::register(
                system_object,
                kAudioHardwarePropertyDefaultOutputDevice,
                Arc::clone(&signal),
                ListenerKind::DefaultOutput,
            )
        {
            system.push(listener);
        }
        if let Some(listener) = PropertyListener::register(
            system_object,
            kAudioHardwarePropertyDevices,
            Arc::clone(&signal),
            ListenerKind::DevicesList,
        ) {
            system.push(listener);
        }
        let mut listeners = Self {
            signal,
            _system: system,
            watched_device: None,
            device: Vec::new(),
        };
        listeners.watch_device(initial_device);
        listeners
    }

    pub(super) fn watched_device(&self) -> Option<AudioObjectID> {
        self.watched_device
    }

    /// Replaces the per-device listeners (`DeviceIsAlive`,
    /// `NominalSampleRate`, `DeviceIsRunningSomewhere`) to track `device`.
    /// Passing `None` unregisters all per-device listeners cleanly.
    pub(super) fn watch_device(&mut self, device: Option<AudioObjectID>) {
        if self.watched_device == device && (device.is_none() || !self.device.is_empty()) {
            return;
        }
        // Unregister old device listeners before registering new ones.
        self.device.clear();
        self.watched_device = device;
        let Some(device_id) = device else {
            return;
        };
        for (selector, kind) in [
            (
                kAudioDevicePropertyDeviceIsAlive,
                ListenerKind::DeviceChanged,
            ),
            (
                kAudioDevicePropertyNominalSampleRate,
                ListenerKind::DeviceChanged,
            ),
            (
                kAudioDevicePropertyDeviceIsRunningSomewhere,
                ListenerKind::PlaybackState,
            ),
        ] {
            if let Some(listener) =
                PropertyListener::register(device_id, selector, Arc::clone(&self.signal), kind)
            {
                self.device.push(listener);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use super::*;

    #[test]
    fn listener_signal_coalesces_events_and_wakes_waiter_immediately() {
        let signal = ListenerSignal::new();
        let notifier = Arc::clone(&signal);
        let started = Instant::now();
        let thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(15));
            notifier.notify(ListenerKind::DefaultOutput);
            notifier.notify(ListenerKind::PlaybackState);
        });
        signal.wait_timeout(Duration::from_secs(2));
        thread.join().expect("notifier thread panicked");
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "wait_timeout should wake promptly on listener notification"
        );
        let batch = signal.take();
        assert!(batch.route.default_output_changed);
        assert!(!batch.route.device_changed);
        assert!(batch.playback_state_changed);
        assert_eq!(signal.take(), SignalBatch::default());
    }

    #[test]
    fn route_listeners_register_and_drop_cleanly() {
        let signal = ListenerSignal::new();
        let mut listeners = RouteListeners::new(
            signal,
            true,
            crate::audio::output_route::default_output_device_id(),
        );
        listeners.watch_device(None);
        assert_eq!(listeners.watched_device(), None);
        drop(listeners);
    }
}
