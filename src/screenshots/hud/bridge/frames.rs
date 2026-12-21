//! Single memory-only latest camera preview frame shared by the setup camera
//! preview worker, the live capture engine, and the Rune host. Frames are
//! fenced by `(session_id, generation)` and host time; a newer epoch or older
//! timestamp never overwrites a newer frame. Each real change schedules the
//! controller wake so the host can publish and poll immediately.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use scrawl_capture::capture::hud_camera::CameraPreviewFrame;

struct Stored {
    session_id: u64,
    generation: u64,
    frame: CameraPreviewFrame,
}

static FRAME: Mutex<Option<Stored>> = Mutex::new(None);
static CHANGED: AtomicBool = AtomicBool::new(false);

fn mark_changed() {
    CHANGED.store(true, Ordering::Release);
    super::transport::wake();
}

/// Publish or clear the latest preview frame for one fenced HUD epoch.
/// `Some(frame)` replaces only a same-epoch older frame or a strictly older
/// epoch; `None` clears only the exact matching epoch so a stale stop callback
/// cannot wipe a newer capture. Real changes wake the controller/host loop.
pub(crate) fn publish_camera_frame(
    session_id: u64,
    generation: u64,
    frame: Option<CameraPreviewFrame>,
) {
    let changed = {
        let mut slot = FRAME.lock().unwrap_or_else(|error| error.into_inner());
        match frame {
            None => match slot.as_ref() {
                Some(stored)
                    if stored.session_id == session_id && stored.generation == generation =>
                {
                    *slot = None;
                    true
                }
                _ => false,
            },
            Some(frame) => {
                let epoch = (session_id, generation);
                match slot.as_ref() {
                    Some(stored)
                        if (stored.session_id, stored.generation) > (session_id, generation) =>
                    {
                        false
                    }
                    Some(stored)
                        if (stored.session_id, stored.generation) == epoch
                            && frame.host_ns <= stored.frame.host_ns =>
                    {
                        false
                    }
                    _ => {
                        *slot = Some(Stored {
                            session_id,
                            generation,
                            frame,
                        });
                        true
                    }
                }
            }
        }
    };
    if changed {
        mark_changed();
    }
}

/// Latest frame for exactly this HUD epoch, if any.
pub(crate) fn camera_frame(session_id: u64, generation: u64) -> Option<CameraPreviewFrame> {
    let slot = FRAME.lock().unwrap_or_else(|error| error.into_inner());
    slot.as_ref()
        .filter(|stored| stored.session_id == session_id && stored.generation == generation)
        .map(|stored| stored.frame.clone())
}

/// Clear every generation of one session when it stops or hides.
pub(super) fn clear_session(session_id: u64) {
    let changed = {
        let mut slot = FRAME.lock().unwrap_or_else(|error| error.into_inner());
        if slot
            .as_ref()
            .is_some_and(|stored| stored.session_id == session_id)
        {
            *slot = None;
            true
        } else {
            false
        }
    };
    if changed {
        mark_changed();
    }
}

/// Clear the single preview slot on global stop/hide/cleanup.
pub(super) fn clear_all() {
    let changed = {
        let mut slot = FRAME.lock().unwrap_or_else(|error| error.into_inner());
        slot.take().is_some()
    };
    if changed {
        mark_changed();
    }
}

/// Drain whether the preview frame changed since the last host publication.
pub(super) fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::AcqRel)
}
