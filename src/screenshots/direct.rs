//! Direct window and display shortcuts, their permission-helper resumes, and
//! the history toggle. The picker's explicit timer is preserved through the
//! picker itself; a configured timer duration alone never delays a direct
//! display capture.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use super::OVERLAYS;
use super::picker::{self, Intent, Purpose};
use super::timer;
use crate::app_settings::RecordKind;
use crate::capture_host::{CaptureNeed, CaptureTarget};
use crate::rune_ui::capture_capsule::flow::Mode;

/// The newest direct full screen request, so an older permission check can
/// never fire after another shortcut or a cancel.
static SCREEN_REQUEST: AtomicU64 = AtomicU64::new(0);
/// A full screen shortcut refused for missing permission, to resume when the
/// permission helper returns through `open`.
static SCREEN_AFTER_PERMISSION: AtomicBool = AtomicBool::new(false);
/// The armed picker timer delay a refused full screen shortcut resumes with;
/// zero means immediate.
static SCREEN_AFTER_PERMISSION_DELAY: AtomicU32 = AtomicU32::new(0);
/// The latest picker request refused for missing permission, to resume with
/// its latest purpose and mode when the permission helper returns.
static PERMISSION_RESUME: Mutex<Option<Intent>> = Mutex::new(None);

/// Which picker request the permission helper is returning to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Resume {
    Screenshot,
    Recording,
    Text,
}

fn clear_permission_resume() {
    *PERMISSION_RESUME
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = None;
}

/// Invalidates any direct full screen permission check still in flight and
/// forgets a permission-helper resume for the previous shortcut.
pub(super) fn invalidate() {
    SCREEN_AFTER_PERMISSION.store(false, Ordering::Release);
    SCREEN_AFTER_PERMISSION_DELAY.store(0, Ordering::Release);
    clear_permission_resume();
    SCREEN_REQUEST.fetch_add(1, Ordering::AcqRel);
}

/// Starts a new direct full screen request and returns its token.
fn next_screen_request() -> u64 {
    SCREEN_AFTER_PERMISSION.store(false, Ordering::Release);
    SCREEN_AFTER_PERMISSION_DELAY.store(0, Ordering::Release);
    clear_permission_resume();
    SCREEN_REQUEST.fetch_add(1, Ordering::AcqRel) + 1
}

fn take_pending_delay() -> Option<u32> {
    let delay = SCREEN_AFTER_PERMISSION_DELAY.swap(0, Ordering::AcqRel);
    (delay > 0).then_some(delay)
}

/// Remembers the latest denied picker intent so the helper resume opens the
/// same purpose and mode rather than the initial request's stale values.
pub(super) fn await_permission(intent: Intent) {
    *PERMISSION_RESUME
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(intent);
}

fn resume_matches(resume: Resume, intent: Intent) -> bool {
    matches!(
        (resume, intent.purpose),
        (Resume::Screenshot, Purpose::Shot)
            | (Resume::Recording, Purpose::Record)
            | (Resume::Text, Purpose::Text)
    )
}

fn matching_resume(pending: Option<Intent>, resume: Resume) -> Option<Intent> {
    pending.filter(|intent| resume_matches(resume, *intent))
}

fn take_matching_resume(resume: Resume) -> Option<Intent> {
    let pending = PERMISSION_RESUME
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    matching_resume(pending, resume)
}

/// Resumes the shortcut that asked for missing Screen Recording permission
/// when the permission helper returns through `open`/`open_text`. `None` lets
/// the ordinary picker open. A request of another kind supersedes the pending
/// one and is never resumed later.
pub(super) fn resume_after_permission(resume: Resume) -> Option<bool> {
    if resume == Resume::Screenshot && SCREEN_AFTER_PERMISSION.swap(false, Ordering::AcqRel) {
        let delay = take_pending_delay();
        if crate::labs::screenshots() && scrawl_capture::capture::screen_capture_usable(false) {
            return Some(capture_screen_with_delay(delay));
        }
        return None;
    }
    let pending = take_matching_resume(resume)?;
    if !scrawl_capture::capture::screen_capture_usable(false) {
        return None;
    }
    match pending.purpose {
        Purpose::Record => {
            if !crate::app_settings::screen_recording_on()
                || crate::capture_host::snapshot().recording.is_some()
            {
                return None;
            }
        }
        Purpose::Shot | Purpose::Text => {
            if !crate::labs::screenshots() {
                return None;
            }
        }
    }
    Some(super::open_picker(pending.purpose, pending.mode, true))
}

/// Opens the highlighted window picker, or switches an open still picker to
/// a window. Safe from any thread; true when a window picker is pending or
/// showing.
pub(super) fn open_window() -> bool {
    if !crate::labs::screenshots() || OVERLAYS.get().is_none() {
        return false;
    }
    timer::cancel();
    invalidate();
    let mut state = super::front();
    match state.request_window() {
        Some(picker::WindowRequest::Asking) => true,
        Some(picker::WindowRequest::Ready {
            id,
            unified,
            purpose_changed,
        }) => {
            if purpose_changed
                && unified
                && let Some(overlays) = OVERLAYS.get()
            {
                overlays
                    .picker
                    .set_bar_purpose_if(id, Purpose::Shot, move || {
                        super::front().picker_current(id)
                    });
            }
            drop(state);
            super::show_mode(id, Mode::Window);
            true
        }
        None => {
            drop(state);
            super::open_picker(Purpose::Shot, RecordKind::Window, false)
        }
    }
}

/// The full screen shortcut: captures the display under the pointer at once,
/// with no picker or selection toolbar. Only a picker timer the person
/// explicitly armed delays it. Safe from any thread; true when capture or
/// its permission check starts.
pub(super) fn capture_screen() -> bool {
    let delay = {
        let state = super::front();
        state.armed_timer_delay()
    };
    capture_screen_with_delay(delay)
}

fn capture_screen_with_delay(delay: Option<u32>) -> bool {
    if !crate::labs::screenshots() || OVERLAYS.get().is_none() {
        return false;
    }
    timer::cancel();
    let _ = super::cancel_active();
    let request = next_screen_request();
    let at = scrawl_capture::screens::pointer().unwrap_or_default();
    let target = CaptureTarget::Display { at };
    let complete = move |allowed: bool, _fast_path: bool| {
        if SCREEN_REQUEST.load(Ordering::Acquire) != request || !crate::labs::screenshots() {
            return;
        }
        if !allowed {
            tracing::info!("screenshot needs Screen Recording");
            SCREEN_AFTER_PERMISSION_DELAY.store(delay.unwrap_or(0), Ordering::Release);
            SCREEN_AFTER_PERMISSION.store(true, Ordering::Release);
            crate::capture_host::report_screenshot_permission(CaptureNeed::ScreenRecording, false);
            return;
        }
        shoot_screen(target, delay);
    };
    let opened = super::permission::open(
        false,
        || scrawl_capture::capture::screen_capture_usable(false),
        complete,
        move |complete| {
            // Only the fresh permission check may block, never the tap.
            std::thread::Builder::new()
                .name("hex-screenshot-screen-open".into())
                .spawn(move || {
                    let allowed =
                        crate::capture_host::permission_state(CaptureNeed::ScreenRecording, true)
                            .is_none();
                    complete(allowed);
                })
                .is_ok()
        },
    );
    if !opened {
        invalidate();
    }
    opened
}

/// Shoots a direct full screen target immediately, or after an explicitly
/// armed picker timer's delay. Never derives activation from settings.
fn shoot_screen(target: CaptureTarget, delay: Option<u32>) {
    if let Some(delay) = delay.filter(|delay| *delay > 0) {
        timer::start(target, delay);
    } else {
        super::spawn_shoot(target, std::time::Instant::now(), None);
    }
}

/// Toggles the screenshot history overlay, closing any picker first.
pub(super) fn toggle_history() {
    if !crate::labs::screenshots() {
        return;
    }
    timer::cancel();
    invalidate();
    let _ = super::cancel_active();
    crate::rune_ui::screenshot_history::toggle();
}

#[cfg(test)]
mod tests {
    use super::super::picker::{Front, Intent, Purpose, Timing};
    use super::{Resume, matching_resume};
    use crate::app_settings::RecordKind;
    use crate::app_settings::ScreenshotSettings;

    #[test]
    fn direct_display_is_immediate_unless_a_picker_timer_was_armed() {
        let configured = ScreenshotSettings::default().timer_seconds;
        assert_eq!(
            configured, 2,
            "the default configured duration must not activate a direct display timer"
        );
        let mut front = Front::new();
        assert_eq!(front.armed_timer_delay(), None);
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        let _ = front.picker_permission(id, true, true, true);
        front.configure_still(configured, None);
        assert_eq!(
            front.armed_timer_delay(),
            None,
            "a configured timer duration alone is not activation"
        );
        assert_eq!(front.timing(), Timing::Live);
        front.arm_timer(true);
        assert_eq!(front.armed_timer_delay(), Some(configured));
        assert_eq!(front.timing(), Timing::Delayed(configured));
        front.arm_timer(false);
        assert_eq!(front.armed_timer_delay(), None);
        assert_eq!(front.timing(), Timing::Live);
        assert_eq!(front.picker_take(), Some((id, Purpose::Shot)));

        // A recording picker's timer never becomes a still display delay.
        let record = front
            .begin_picker(Purpose::Record, RecordKind::Area)
            .unwrap();
        let _ = front.picker_permission(record, true, true, true);
        front.configure_still(configured, None);
        front.arm_timer(true);
        assert_eq!(front.armed_timer_delay(), None);
    }

    #[test]
    fn permission_resume_requires_the_latest_purpose_and_mode_kind() {
        let window = Intent {
            purpose: Purpose::Shot,
            mode: RecordKind::Window,
        };
        let record = Intent {
            purpose: Purpose::Record,
            mode: RecordKind::Window,
        };
        let text = Intent {
            purpose: Purpose::Text,
            mode: RecordKind::Area,
        };
        assert_eq!(
            matching_resume(Some(window), Resume::Screenshot),
            Some(window)
        );
        assert_eq!(matching_resume(Some(window), Resume::Recording), None);
        assert_eq!(
            matching_resume(Some(record), Resume::Recording),
            Some(record)
        );
        assert_eq!(matching_resume(Some(record), Resume::Screenshot), None);
        assert_eq!(matching_resume(Some(text), Resume::Text), Some(text));
        assert_eq!(matching_resume(Some(text), Resume::Screenshot), None);
    }
}
