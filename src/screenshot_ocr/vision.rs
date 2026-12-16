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
    fn hex_vision_text(bytes: *const u8, count: usize) -> *mut c_char;
    fn hex_vision_warm() -> i32;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Granted,
    Wait,
    TimedOut,
}

#[derive(Default)]
struct Gate {
    in_flight: usize,
    prewarm_cutoff: Option<Instant>,
    prewarm_done: bool,
}

impl Gate {
    fn start_prewarm(&mut self, now: Instant) {
        self.prewarm_cutoff = Some(now + PREWARM_CUTOFF);
    }

    fn finish_prewarm(&mut self) {
        self.prewarm_done = true;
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
    prewarm_cutoff: None,
    prewarm_done: false,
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
                    // SAFETY: the bridge owns the synthetic image and returns no pointers.
                    let _ = unsafe { hex_vision_warm() };
                }
            });
        if spawned.is_err() {
            let mut gate = gate();
            gate.finish_prewarm();
            CHANGED.notify_all();
        }
    });
}

/// Recognizes text with a bounded wait for prewarm and a Vision slot. The
/// Vision call itself is synchronous and cannot be interrupted by this
/// deadline; callers bound its result separately.
pub(crate) fn recognize_until(png: &[u8], deadline: Instant) -> Result<String, Error> {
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
    let _lease = acquire(deadline)?;
    // SAFETY: Vision finishes before the slice expires. The bridge returns
    // either null on failure or an owned, NUL-terminated strdup allocation.
    let result = unsafe { hex_vision_text(png.as_ptr(), png.len()) };
    if result.is_null() {
        return Err(Error::Vision);
    }
    // SAFETY: Copy the UTF-8 text before releasing the allocation exactly once.
    let text = unsafe {
        let text = CStr::from_ptr(result).to_string_lossy().into_owned();
        libc::free(result.cast());
        text
    };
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
}
