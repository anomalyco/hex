//! macOS Vision backend. Vision's first accurate request pays for loading its
//! models, so [`prewarm`] does a real recognition on a code-generated fixture
//! in the background. Real requests wait briefly for it rather than racing the
//! cold model load, then fall back after its cutoff; Vision calls are bounded so
//! a hung call cannot pile up unbounded native work or block future requests.

use std::ffi::{CStr, c_char};
use std::sync::{Condvar, Mutex, MutexGuard, Once};
use std::thread;
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn hex_vision_text(
        bytes: *const u8,
        count: usize,
        fallback_out: *mut i32,
        error_out: *mut *mut c_char,
    ) -> *mut c_char;
    fn hex_vision_qr_codes(
        bytes: *const u8,
        count: usize,
        error_out: *mut *mut c_char,
    ) -> *mut c_char;
    fn hex_vision_warm(error_out: *mut *mut c_char) -> i32;
}

/// Copies a nullable, NUL-terminated `strdup` allocation from the Swift bridge
/// and releases it with `libc::free`.
///
/// # Safety
///
/// `ptr` must be null or a uniquely owned, NUL-terminated C string allocated by
/// the system allocator.
unsafe fn take_c_string(ptr: *mut c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: The caller guarantees `ptr` is a valid, uniquely owned,
    // NUL-terminated allocation from the system allocator.
    unsafe {
        let text = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        libc::free(ptr.cast());
        Some(text)
    }
}

/// Why a screenshot did not produce recognized text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    /// The caller's deadline ran out while waiting for prewarm or a slot.
    TimedOut,
    /// Vision could not process the image.
    Vision,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut => formatter.write_str("text recognition timed out"),
            Self::Vision => formatter.write_str("Vision could not read the screenshot"),
        }
    }
}

impl std::error::Error for Error {}

/// At most three Vision calls run at once across prewarm and requests. A hung
/// prewarm holds one slot; after its cutoff, requests fall back to the other
/// two, and excess requests wait bounded by their own deadline.
const MAX_CONCURRENT: usize = 3;
/// Absolute cutoff from prewarm start, independent of each request's deadline.
const PREWARM_CUTOFF: Duration = Duration::from_secs(5);
/// How long Vision is treated as cold after prewarm begins if nothing has
/// finished yet, bounding the longer cold-start timeout when prewarm hangs.
const COLD_WINDOW: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Granted,
    Wait,
    TimedOut,
}

#[derive(Default)]
struct Gate {
    in_flight: usize,
    prewarm_started_at: Option<Instant>,
    prewarm_cutoff: Option<Instant>,
    prewarm_done: bool,
    any_finished: bool,
}

impl Gate {
    fn start_prewarm(&mut self, now: Instant) {
        self.prewarm_started_at = Some(now);
        self.prewarm_cutoff = Some(now + PREWARM_CUTOFF);
    }

    fn finish_prewarm(&mut self) {
        self.prewarm_done = true;
        self.any_finished = true;
    }

    fn mark_finished(&mut self) {
        self.any_finished = true;
    }

    fn is_cold(&self, now: Instant) -> bool {
        if self.any_finished {
            return false;
        }
        self.prewarm_started_at
            .is_none_or(|started| now.saturating_duration_since(started) < COLD_WINDOW)
    }

    fn prewarm_open(&self, now: Instant) -> bool {
        !self.prewarm_done && self.prewarm_cutoff.is_some_and(|cutoff| now < cutoff)
    }

    fn release(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
    }

    fn try_reserve(&mut self) -> bool {
        if self.in_flight >= MAX_CONCURRENT {
            return false;
        }
        self.in_flight += 1;
        true
    }

    fn try_grant(&mut self, now: Instant, deadline: Instant) -> Slot {
        if now >= deadline {
            return Slot::TimedOut;
        }
        if self.in_flight < MAX_CONCURRENT {
            self.in_flight += 1;
            return Slot::Granted;
        }
        Slot::Wait
    }

    fn wait_for_prewarm(&self, now: Instant, deadline: Instant) -> Result<Option<Instant>, Error> {
        if now >= deadline {
            return Err(Error::TimedOut);
        }
        if self.prewarm_done {
            return Ok(None);
        }
        let Some(cutoff) = self.prewarm_cutoff else {
            return Ok(None);
        };
        if now >= cutoff {
            return Ok(None);
        }
        Ok(Some(deadline.min(cutoff)))
    }
}

static GATE: Mutex<Gate> = Mutex::new(Gate {
    in_flight: 0,
    prewarm_started_at: None,
    prewarm_cutoff: None,
    prewarm_done: false,
    any_finished: false,
});
static CHANGED: Condvar = Condvar::new();
static START: Once = Once::new();

fn gate() -> MutexGuard<'static, Gate> {
    GATE.lock().unwrap_or_else(|error| error.into_inner())
}

fn wait(gate: MutexGuard<'static, Gate>, timeout: Duration) -> MutexGuard<'static, Gate> {
    match CHANGED.wait_timeout(gate, timeout) {
        Ok((gate, _)) => gate,
        Err(poisoned) => poisoned.into_inner().0,
    }
}

/// One in-flight Vision call. Dropping it releases the bounded slot.
struct Lease;

impl Drop for Lease {
    fn drop(&mut self) {
        let mut gate = gate();
        gate.release();
        CHANGED.notify_all();
    }
}

/// Marks the one-time prewarm finished even if its thread unwinds.
struct WarmDone;

impl Drop for WarmDone {
    fn drop(&mut self) {
        let mut gate = gate();
        gate.finish_prewarm();
        CHANGED.notify_all();
    }
}

fn try_lease() -> Option<Lease> {
    let mut gate = gate();
    if !gate.try_reserve() {
        return None;
    }
    drop(gate);
    Some(Lease)
}

fn acquire(deadline: Instant) -> Result<Lease, Error> {
    let mut gate = gate();
    loop {
        let now = Instant::now();
        match gate.try_grant(now, deadline) {
            Slot::Granted => return Ok(Lease),
            Slot::TimedOut => return Err(Error::TimedOut),
            Slot::Wait => gate = wait(gate, deadline - now),
        }
    }
}

/// Whether Vision has not yet finished a prewarm or recognition and is still
/// within [`COLD_WINDOW`] of prewarm starting.
pub(crate) fn is_cold() -> bool {
    gate().is_cold(Instant::now())
}

/// Starts one background warmup if no recognition has warmed Vision yet.
/// Returns immediately; requests wait at most until its cutoff (or their own
/// deadline if sooner), then fall back to the remaining Vision slots.
pub(crate) fn prewarm() {
    START.call_once(|| {
        gate().start_prewarm(Instant::now());
        let spawned = thread::Builder::new()
            .name("hex-vision-prewarm".into())
            .spawn(|| {
                let _done = WarmDone;
                if gate().prewarm_open(Instant::now())
                    && let Some(_lease) = try_lease()
                {
                    let started = Instant::now();
                    let mut error_out: *mut c_char = std::ptr::null_mut();
                    // SAFETY: the bridge owns the synthetic image and writes
                    // either null or an owned, NUL-terminated strdup allocation
                    // into `error_out`.
                    let ok = unsafe { hex_vision_warm(&mut error_out) };
                    // SAFETY: `error_out` is null or a uniquely owned strdup
                    // allocation returned by `hex_vision_warm`.
                    let error = unsafe { take_c_string(error_out) };
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    if ok == 1 {
                        tracing::info!(
                            target: "hex::screenshots",
                            elapsed_ms,
                            "Vision OCR prewarm finished"
                        );
                    } else {
                        tracing::warn!(
                            target: "hex::screenshots",
                            elapsed_ms,
                            error = error.as_deref().unwrap_or("unknown"),
                            "Vision OCR prewarm failed"
                        );
                    }
                }
            });
        if spawned.is_err() {
            let mut gate = gate();
            gate.finish_prewarm();
            CHANGED.notify_all();
        }
    });
}

/// Waits for prewarm and then a Vision slot, both bounded by `deadline`.
fn acquire_warm(deadline: Instant) -> Result<Lease, Error> {
    {
        let mut gate = gate();
        loop {
            let now = Instant::now();
            match gate.wait_for_prewarm(now, deadline) {
                Ok(None) => break,
                Ok(Some(until)) => gate = wait(gate, until - now),
                Err(error) => return Err(error),
            }
        }
    }
    acquire(deadline)
}

/// Recognizes text with a bounded wait for prewarm and a Vision slot. The
/// Vision call itself is synchronous and cannot be interrupted by this
/// deadline; callers bound its result separately.
pub(crate) fn recognize_until(png: &[u8], deadline: Instant) -> Result<String, Error> {
    let _lease = acquire_warm(deadline)?;
    recognize_text(png)
}

/// Reads the QR codes in the image, one payload per line, or its text when it
/// has none. Waits and bounds are [`recognize_until`]'s.
pub(crate) fn recognize_qr_codes_or_text_until(
    png: &[u8],
    deadline: Instant,
) -> Result<String, Error> {
    let _lease = acquire_warm(deadline)?;
    match qr_codes(png) {
        Some(codes) => Ok(codes),
        None => recognize_text(png),
    }
}

/// The image's QR payloads, or `None` without any. A failed detection only
/// logs, so the text can still be read.
fn qr_codes(png: &[u8]) -> Option<String> {
    let mut error_out: *mut c_char = std::ptr::null_mut();
    // SAFETY: Vision finishes before the slice expires. The bridge
    // returns/writes either null or owned, NUL-terminated strdup allocations
    // for the result and `error_out`.
    let result = unsafe { hex_vision_qr_codes(png.as_ptr(), png.len(), &mut error_out) };
    // SAFETY: Both pointers are null or uniquely owned strdup allocations
    // returned by `hex_vision_qr_codes`.
    let (codes, error) = unsafe { (take_c_string(result), take_c_string(error_out)) };
    if let Some(error) = error {
        tracing::warn!(
            target: "hex::screenshots",
            error,
            "Vision QR code detection failed"
        );
    }
    codes.filter(|codes| !codes.trim().is_empty())
}

/// One text recognition; the caller holds a [`Lease`].
fn recognize_text(png: &[u8]) -> Result<String, Error> {
    let mut fallback: i32 = 0;
    let mut error_out: *mut c_char = std::ptr::null_mut();
    // SAFETY: Vision finishes before the slice expires. The bridge writes a
    // fallback code into `fallback`, and returns/writes either null or owned,
    // NUL-terminated strdup allocations for the result and `error_out`.
    let result = unsafe { hex_vision_text(png.as_ptr(), png.len(), &mut fallback, &mut error_out) };
    // SAFETY: Both pointers are null or uniquely owned strdup allocations
    // returned by `hex_vision_text`.
    let (text, error) = unsafe { (take_c_string(result), take_c_string(error_out)) };
    if error.as_deref() != Some("invalid-image") {
        gate().mark_finished();
    }
    let Some(text) = text else {
        tracing::warn!(
            target: "hex::screenshots",
            error = error.as_deref().unwrap_or("unknown"),
            "Vision OCR failed"
        );
        return Err(Error::Vision);
    };
    if fallback != 0 {
        let device = match fallback {
            1 => "gpu",
            2 => "cpu",
            _ => "unknown",
        };
        tracing::warn!(
            target: "hex::screenshots",
            fallback = device,
            error = error.as_deref().unwrap_or("unknown"),
            "Vision OCR recovered on fallback compute device"
        );
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hung_prewarm_falls_back_after_absolute_cutoff() {
        let start = Instant::now();
        let mut gate = Gate::default();
        gate.start_prewarm(start);
        assert!(gate.prewarm_open(start + Duration::from_secs(1)));
        assert!(
            gate.try_reserve(),
            "prewarm takes one slot and never finishes"
        );

        let long_deadline = start + Duration::from_secs(60);
        assert_eq!(
            gate.wait_for_prewarm(start + Duration::from_secs(1), long_deadline),
            Ok(Some(start + PREWARM_CUTOFF)),
            "wait stops at the absolute cutoff, not the request deadline"
        );
        assert_eq!(
            gate.wait_for_prewarm(
                start + Duration::from_secs(1),
                start + Duration::from_secs(3)
            ),
            Ok(Some(start + Duration::from_secs(3))),
            "a shorter request deadline still wins"
        );
        assert_eq!(
            gate.wait_for_prewarm(start + PREWARM_CUTOFF, long_deadline),
            Ok(None),
            "fallback proceeds once the cutoff passes"
        );
        assert!(!gate.prewarm_open(start + PREWARM_CUTOFF));

        assert_eq!(
            gate.try_grant(start + PREWARM_CUTOFF, long_deadline),
            Slot::Granted
        );
        assert_eq!(
            gate.try_grant(start + PREWARM_CUTOFF, long_deadline),
            Slot::Granted
        );
        assert_eq!(gate.in_flight, MAX_CONCURRENT);

        let later = start + PREWARM_CUTOFF + Duration::from_secs(1);
        assert_eq!(
            gate.wait_for_prewarm(later, later + Duration::from_secs(30)),
            Ok(None)
        );
        assert_eq!(
            gate.try_grant(later, later + Duration::from_secs(30)),
            Slot::Wait,
            "full capacity waits instead of granting"
        );
        let expired = later + Duration::from_secs(30);
        assert_eq!(
            gate.try_grant(expired, expired),
            Slot::TimedOut,
            "deadline is checked before granting"
        );

        gate.release();
        assert_eq!(gate.in_flight, MAX_CONCURRENT - 1);
        assert_eq!(
            gate.try_grant(expired, later + Duration::from_secs(30)),
            Slot::TimedOut
        );
        assert_eq!(
            gate.try_grant(later, later + Duration::from_secs(30)),
            Slot::Granted
        );
        assert_eq!(gate.in_flight, MAX_CONCURRENT);
    }

    #[test]
    fn is_cold_tracks_prewarm_window_and_completion() {
        let start = Instant::now();
        let mut gate = Gate::default();
        assert!(gate.is_cold(start), "cold before prewarm starts");

        gate.start_prewarm(start);
        assert!(gate.is_cold(start), "cold when prewarm begins");
        assert!(
            gate.is_cold(start + COLD_WINDOW - Duration::from_millis(1)),
            "cold while prewarm runs within COLD_WINDOW"
        );
        assert!(
            !gate.is_cold(start + COLD_WINDOW),
            "no longer cold once COLD_WINDOW elapses on a hung prewarm"
        );
        assert!(
            !gate.is_cold(start + COLD_WINDOW + Duration::from_secs(1)),
            "stays warm past COLD_WINDOW"
        );

        let mut finished_prewarm = Gate::default();
        finished_prewarm.start_prewarm(start);
        finished_prewarm.finish_prewarm();
        assert!(finished_prewarm.prewarm_done);
        assert!(
            !finished_prewarm.is_cold(start + Duration::from_secs(1)),
            "warm after finish_prewarm"
        );

        let mut finished_request = Gate::default();
        finished_request.start_prewarm(start);
        finished_request.mark_finished();
        assert!(
            !finished_request.prewarm_done,
            "mark_finished leaves prewarm_done untouched while prewarm runs"
        );
        assert!(
            !finished_request.is_cold(start + Duration::from_secs(1)),
            "warm after mark_finished"
        );
    }
}
