//! Shift-to-Annotate guard for Labs › Unified capture (macOS).
//!
//! Runs on every modifier flags change while the lab is enabled so a Shift
//! held as part of the opening shortcut (`⌘⇧4` / `⌘⇧5`) sets `await_release`
//! and cannot fire Annotate until Shift is released and pressed alone again.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// `kCGEventFlagMaskShift`.
const SHIFT_MASK: u64 = 1 << 17;
/// Control, Option, and Command in CGEvent flags.
const OTHER_MODIFIERS_MASK: u64 = (1 << 18) | (1 << 19) | (1 << 20);

/// Whether an area drag is currently in progress in the unified picker.
static PICKER_DRAGGING: AtomicBool = AtomicBool::new(false);
static WATCH: Mutex<ShiftWatch> = Mutex::new(ShiftWatch::new());

pub(super) fn set_dragging(dragging: bool) {
    PICKER_DRAGGING.store(dragging, Ordering::Release);
}

pub(super) fn is_dragging() -> bool {
    PICKER_DRAGGING.load(Ordering::Acquire)
}

/// Seeds the guard when the unified picker opens so a Shift already held at
/// open time (for example from the opening shortcut or before the lab was
/// enabled) requires a full release before bare Shift can fire Annotate.
pub(super) fn arm(current_flags: u64) {
    WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .arm(current_flags);
}

/// Processes a CGEvent modifier flags update. Returns `true` when Shift alone
/// was freshly pressed while `ready` is true.
pub(super) fn watch_flags(flags: u64, ready: bool) -> bool {
    WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .update(flags, ready)
}

#[derive(Default)]
pub(super) struct ShiftWatch {
    await_release: bool,
    was_pure: bool,
}

impl ShiftWatch {
    pub(super) const fn new() -> Self {
        Self {
            await_release: false,
            was_pure: false,
        }
    }

    pub(super) fn arm(&mut self, current_flags: u64) {
        self.await_release = current_flags & SHIFT_MASK != 0;
        self.was_pure = false;
    }

    pub(super) fn update(&mut self, flags: u64, ready: bool) -> bool {
        let shift = flags & SHIFT_MASK != 0;
        let other = flags & OTHER_MODIFIERS_MASK != 0;
        let pure = scrawl_capture::capture::pure_shift_state(shift, other, &mut self.await_release);
        let rising = pure && !self.was_pure;
        self.was_pure = pure;
        if rising && ready {
            self.await_release = true;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: u64 = 1 << 20;
    const OPT: u64 = 1 << 19;

    #[test]
    fn opening_chord_shift_cannot_fire_until_released_and_pressed_alone() {
        let mut watch = ShiftWatch::new();
        // User presses Cmd+Shift+4 before picker opens.
        assert!(!watch.update(CMD, false));
        assert!(!watch.update(CMD | SHIFT_MASK, false));
        // Picker opens; user releases Cmd while still holding Shift.
        assert!(!watch.update(SHIFT_MASK, true));
        // User releases Shift.
        assert!(!watch.update(0, true));
        // Fresh pure Shift press fires Annotate.
        assert!(watch.update(SHIFT_MASK, true));
        // Still held does not fire twice.
        assert!(!watch.update(SHIFT_MASK, true));
    }

    #[test]
    fn shift_pressed_before_command_in_chord_still_blocks_release_tail() {
        let mut watch = ShiftWatch::new();
        // Shift down before Cmd while picker is closed.
        assert!(!watch.update(SHIFT_MASK, false));
        assert!(!watch.update(CMD | SHIFT_MASK, false));
        // Picker opens, Cmd lifts before Shift.
        assert!(!watch.update(SHIFT_MASK, true));
        assert!(!watch.update(0, true));
        assert!(watch.update(SHIFT_MASK, true));
    }

    #[test]
    fn shift_held_when_not_ready_or_during_drag_does_not_fire() {
        let mut watch = ShiftWatch::new();
        // Held while dragging (ready = false).
        assert!(!watch.update(SHIFT_MASK, false));
        // Drag ends (ready = true), redundant flags event while still held.
        assert!(!watch.update(SHIFT_MASK, true));
        // Released, then pressed cleanly.
        assert!(!watch.update(0, true));
        assert!(watch.update(SHIFT_MASK, true));
    }

    #[test]
    fn shift_with_another_modifier_never_fires() {
        let mut watch = ShiftWatch::new();
        assert!(!watch.update(OPT | SHIFT_MASK, true));
        assert!(!watch.update(SHIFT_MASK, true));
        assert!(!watch.update(0, true));
        assert!(watch.update(SHIFT_MASK, true));
    }

    #[test]
    fn arm_with_shift_already_held_blocks_until_released_and_pressed_alone() {
        // Picker opens while Shift alone was already held (no prior flags events seen).
        let mut watch = ShiftWatch::new();
        watch.arm(SHIFT_MASK);
        assert!(!watch.update(SHIFT_MASK, true));
        assert!(!watch.update(0, true));
        assert!(watch.update(SHIFT_MASK, true));

        // Picker opens while Cmd+Shift is held; Cmd lifts first, Shift stays held.
        let mut watch = ShiftWatch::new();
        watch.arm(CMD | SHIFT_MASK);
        assert!(!watch.update(SHIFT_MASK, true));
        assert!(!watch.update(0, true));
        assert!(watch.update(SHIFT_MASK, true));

        // Picker opens with no Shift held: a fresh bare Shift fires immediately.
        let mut watch = ShiftWatch::new();
        watch.arm(0);
        assert!(watch.update(SHIFT_MASK, true));
    }

    #[test]
    fn cancel_vs_open_race_cannot_leave_shift_firing() {
        use super::super::picker::{Front, PermissionOutcome, PickMode, Purpose};

        let mut front = Front::new();
        let mut watch = ShiftWatch::new();
        let id = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        // Cancel lands before permission finishes.
        assert_eq!(front.cancel_picker(), Some(id));
        assert_eq!(
            front.picker_permission(id, true, true),
            PermissionOutcome::Stale
        );
        // Front is Closed, so unified_ready is false and bare Shift cannot fire.
        assert!(!front.unified_ready(|| false));
        assert!(!watch.update(SHIFT_MASK, front.unified_ready(|| false)));
        assert!(!watch.update(0, front.unified_ready(|| false)));
        assert!(!watch.update(SHIFT_MASK, front.unified_ready(|| false)));

        // Open completes cleanly, then cancel closes it before Shift is pressed.
        let id2 = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        assert!(matches!(
            front.picker_permission(id2, true, true),
            PermissionOutcome::Allowed(_)
        ));
        watch.arm(0);
        assert!(front.unified_ready(|| false));
        assert_eq!(front.cancel_picker(), Some(id2));
        assert!(!front.unified_ready(|| false));
        assert!(!watch.update(SHIFT_MASK, front.unified_ready(|| false)));
    }
}
