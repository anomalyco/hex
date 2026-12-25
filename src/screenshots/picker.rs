//! Unified state machine for which Screenshots overlay (picker or recording
//! toolbar) is asking for permission, loading, or shown on screen.
//!
//! Picker and toolbar are mutually exclusive, and every asynchronous
//! permission, screenshot or device-enumeration step carries a monotonic token so a
//! cancelled or superseded open can never show or accept Return/Space/clicks.

use crate::app_settings::RecordKind;
pub(super) use crate::rune_ui::capture_capsule::picker::unified::Purpose;
use crate::rune_ui::capture_capsule::picker::{FrozenDisplay, PickerDisplay};

/// What a picker opening is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Intent {
    pub(super) purpose: Purpose,
    pub(super) mode: RecordKind,
}

/// How a picker session was opened: the capture-toolbar shortcut shows the
/// toolbar according to the saved preference; direct capture shortcuts hide it
/// for that session only.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Launch {
    #[default]
    Toolbar,
    Direct,
}

impl Launch {
    pub(super) fn shows_toolbar(self) -> bool {
        matches!(self, Self::Toolbar)
    }
}

/// The picker snapshots its preferences at open. Arming is session-local,
/// never a change to the saved delay.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Options {
    delay: u32,
    armed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Timing {
    Live,
    Frozen,
    Delayed(u32),
}

/// What ⌘⇧4 or ⌘⇧5 did to the unified picker `id`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Chord {
    /// It's for the shortcut's purpose now, aiming as it did.
    Purpose(u64),
    /// It was for that purpose already: it aims with the next scope.
    Scope(u64, RecordKind),
}

/// Result of resolving Screen Recording permission for a pending picker open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PermissionOutcome {
    /// The picker was cancelled or replaced, or recording became unavailable
    /// for a classic record picker before opening completed.
    Stale,
    /// Permission was refused for the active open; state is now closed.
    Denied,
    /// Permission succeeded; the picker is now ready on screen.
    Allowed(Intent),
}

/// Result of closing the recording toolbar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ToolbarClose {
    /// Neither loading nor shown.
    NotOpen,
    /// Cancelled while permission/devices were still loading; overlay was not shown.
    CancelledLoading,
    /// Closed a visible toolbar; caller must hide the overlay.
    ClosedShown,
}

/// What a direct capture shortcut did to the state machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DirectRequest {
    /// The picker is still waiting for permission or its frozen frame; its
    /// staged session will open with the latest direct intent when ready.
    Asking,
    /// The picker is ready on screen and now aims at the direct request.
    Ready {
        id: u64,
        unified: bool,
        purpose_changed: bool,
    },
}

/// What's open that takes keys in the session tap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Open {
    Nothing,
    /// Waiting for permission; Escape cancels, Space passes.
    PickerAsking,
    /// Permission granted. Keep picker keys out of the underlying app.
    Freezing,
    /// Picker is visible on screen.
    Picker,
    /// A menu on the unified picker bar is open; Escape and Space belong to it.
    PickerMenu,
    /// Recording toolbar permission/devices are loading; Return is refused.
    ToolbarLoading,
    /// Recording toolbar is populated and visible on screen.
    Toolbar,
    /// A menu on the visible toolbar is open; Escape and Return belong to it.
    ToolbarMenu,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum State {
    #[default]
    Closed,
    PickerAsking {
        freezing: bool,
        id: u64,
        intent: Intent,
        launch: Launch,
    },
    PickerReady {
        id: u64,
        intent: Intent,
        options: Options,
        unified: bool,
        annotate: bool,
        menu_open: bool,
        launch: Launch,
    },
    ToolbarLoading {
        id: u64,
    },
    ToolbarShown,
}

/// Whether recording is available independently of stills and Annotate.
fn recording_available() -> bool {
    crate::app_settings::screen_recording_on()
        && crate::capture_host::snapshot().recording.is_none()
}

/// The single owner of whether the picker or recording toolbar is open.
#[derive(Default)]
pub(super) struct Front {
    next: u64,
    state: State,
    desktop: Option<super::freeze::Desktop>,
}

impl Front {
    pub(super) const fn new() -> Self {
        Self {
            next: 0,
            state: State::Closed,
            desktop: None,
        }
    }

    pub(super) fn open(&self, toolbar_menu_open: impl FnOnce() -> bool) -> Open {
        match self.state {
            State::Closed => Open::Nothing,
            State::PickerAsking { freezing: true, .. } => Open::Freezing,
            State::PickerAsking { .. } => Open::PickerAsking,
            State::PickerReady { menu_open, .. } => {
                if menu_open {
                    Open::PickerMenu
                } else {
                    Open::Picker
                }
            }
            State::ToolbarLoading { .. } => Open::ToolbarLoading,
            State::ToolbarShown => {
                if toolbar_menu_open() {
                    Open::ToolbarMenu
                } else {
                    Open::Toolbar
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn begin_picker(&mut self, purpose: Purpose, mode: RecordKind) -> Option<u64> {
        self.begin_picker_with(purpose, mode, Launch::Toolbar)
    }

    pub(super) fn begin_picker_with(
        &mut self,
        purpose: Purpose,
        mode: RecordKind,
        launch: Launch,
    ) -> Option<u64> {
        if self.state != State::Closed {
            return None;
        }
        self.next += 1;
        let id = self.next;
        self.state = State::PickerAsking {
            freezing: false,
            id,
            intent: Intent { purpose, mode },
            launch,
        };
        Some(id)
    }

    pub(super) fn begin_freeze(&mut self, id: u64) -> bool {
        let State::PickerAsking {
            id: current,
            freezing,
            ..
        } = &mut self.state
        else {
            return false;
        };
        *current == id && !std::mem::replace(freezing, true)
    }

    /// A failed freeze can only open a recording-only picker. Decide from
    /// the latest intent, including chords received while pixels were pending.
    pub(super) fn stage_picker(
        &mut self,
        id: u64,
        unified: bool,
        annotate: bool,
        delay: u32,
        opening: super::freeze::Opening,
    ) -> PermissionOutcome {
        use super::freeze::Opening;
        let (unified, desktop) = match opening {
            Opening::Live => (unified, None),
            Opening::Frozen(desktop) => (unified, Some(desktop)),
            Opening::Failed => {
                if !(annotate || recording_available())
                    || !matches!(
                        self.state,
                        State::PickerAsking {
                            intent: Intent {
                                purpose: Purpose::Record,
                                ..
                            },
                            ..
                        }
                    )
                {
                    return self.picker_permission(id, false, false, false);
                }
                (false, None)
            }
        };
        let outcome = self.picker_permission(id, true, unified, annotate);
        if matches!(outcome, PermissionOutcome::Allowed(_)) {
            self.configure_still(delay, desktop);
        }
        outcome
    }

    pub(super) fn picker_waiting(&self, id: u64) -> bool {
        matches!(self.state, State::PickerAsking { id: current, .. } if current == id)
    }

    /// The latest purpose and mode of pending session `id`, if it is still
    /// waiting for permission. A superseded or cancelled session has none.
    pub(super) fn picker_asking_intent(&self, id: u64) -> Option<Intent> {
        match self.state {
            State::PickerAsking {
                id: current,
                intent,
                ..
            } if current == id => Some(intent),
            _ => None,
        }
    }

    /// Refuses pending session `id`, returning its latest intent and launch
    /// before clearing the asking state. `None` when it was already cancelled
    /// or superseded, so stale completions never report or resume.
    pub(super) fn deny_picker_with(&mut self, id: u64) -> Option<(Intent, Launch)> {
        let intent = self.picker_asking_intent(id)?;
        let launch = self.picker_launch()?;
        self.state = State::Closed;
        Some((intent, launch))
    }

    /// Refuses pending session `id`, returning its latest purpose and mode.
    #[cfg(test)]
    pub(super) fn deny_picker(&mut self, id: u64) -> Option<Intent> {
        self.deny_picker_with(id).map(|(intent, _)| intent)
    }

    /// Whether the open or asking picker session shows the toolbar: the
    /// capture-toolbar shortcut honors the saved preference, direct capture
    /// shortcuts hide it for their own session.
    pub(super) fn picker_launch(&self) -> Option<Launch> {
        match self.state {
            State::PickerAsking { launch, .. } | State::PickerReady { launch, .. } => Some(launch),
            _ => None,
        }
    }

    /// Changes the current session's launch style, returning its id and
    /// whether it changed. `None` with no picker open or asking.
    pub(super) fn picker_set_launch(&mut self, launch: Launch) -> Option<(u64, bool)> {
        match &mut self.state {
            State::PickerAsking {
                id,
                launch: current,
                ..
            }
            | State::PickerReady {
                id,
                launch: current,
                ..
            } => {
                let changed = *current != launch;
                *current = launch;
                Some((*id, changed))
            }
            _ => None,
        }
    }

    pub(super) fn picker_permission(
        &mut self,
        id: u64,
        allowed: bool,
        unified: bool,
        annotate: bool,
    ) -> PermissionOutcome {
        let State::PickerAsking {
            id: current,
            mut intent,
            launch,
            ..
        } = self.state
        else {
            return PermissionOutcome::Stale;
        };
        if current != id {
            return PermissionOutcome::Stale;
        }
        if !allowed {
            self.state = State::Closed;
            return PermissionOutcome::Denied;
        }
        if intent.purpose == Purpose::Record && !annotate && !recording_available() {
            if unified {
                intent.purpose = Purpose::Shot;
            } else {
                self.state = State::Closed;
                return PermissionOutcome::Stale;
            }
        }
        self.state = State::PickerReady {
            id,
            intent,
            options: Options::default(),
            unified,
            annotate: unified && annotate,
            menu_open: false,
            launch,
        };
        PermissionOutcome::Allowed(intent)
    }

    pub(super) fn configure_still(&mut self, delay: u32, desktop: Option<super::freeze::Desktop>) {
        if let State::PickerReady { options, .. } = &mut self.state {
            *options = Options {
                delay,
                armed: false,
            };
            self.desktop = desktop;
        }
    }

    pub(super) fn arm_timer(&mut self, armed: bool) {
        if let State::PickerReady {
            unified: true,
            options,
            ..
        } = &mut self.state
        {
            options.armed = armed && options.delay != 0;
        }
    }

    pub(super) fn timing(&self) -> Timing {
        let State::PickerReady {
            intent, options, ..
        } = self.state
        else {
            return Timing::Live;
        };
        match intent.purpose {
            Purpose::Shot if options.armed => Timing::Delayed(options.delay),
            Purpose::Shot | Purpose::Text if self.desktop.is_some() => Timing::Frozen,
            _ => Timing::Live,
        }
    }

    /// The delay of a picker timer the person explicitly armed for a still
    /// shot. A configured duration alone is never activation.
    pub(super) fn armed_timer_delay(&self) -> Option<u32> {
        let State::PickerReady {
            intent, options, ..
        } = self.state
        else {
            return None;
        };
        (intent.purpose == Purpose::Shot && options.armed && options.delay > 0)
            .then_some(options.delay)
    }

    pub(super) fn is_unified(&self) -> bool {
        matches!(self.state, State::PickerReady { unified: true, .. })
    }

    #[cfg(test)]
    pub(super) fn unified_ready(&self) -> bool {
        matches!(
            self.state,
            State::PickerReady {
                unified: true,
                annotate: true,
                menu_open: false,
                ..
            }
        )
    }

    pub(super) fn set_picker_menu(&mut self, open: bool) {
        if let State::PickerReady {
            unified: true,
            menu_open,
            ..
        } = &mut self.state
        {
            *menu_open = open;
        }
    }

    pub(super) fn picker_current(&self, id: u64) -> bool {
        matches!(self.state, State::PickerReady { id: current, .. } if current == id)
    }

    /// The mode of the open picker session, if any.
    pub(super) fn picker_mode(&self) -> Option<RecordKind> {
        match self.state {
            State::PickerAsking { intent, .. } | State::PickerReady { intent, .. } => {
                Some(intent.mode)
            }
            _ => None,
        }
    }

    pub(super) fn picker_toggle(&mut self) -> Option<(u64, RecordKind)> {
        let State::PickerReady { id, intent, .. } = &mut self.state else {
            return None;
        };
        intent.mode = intent.mode.flipped();
        Some((*id, intent.mode))
    }

    pub(super) fn picker_set_mode(&mut self, mode: RecordKind) -> Option<(u64, Purpose)> {
        let State::PickerReady { id, intent, .. } = &mut self.state else {
            return None;
        };
        intent.mode = mode;
        Some((*id, intent.purpose))
    }

    /// Sets `purpose` from a click on the open unified bar.
    pub(super) fn picker_set_purpose(&mut self, purpose: Purpose) -> Option<u64> {
        if !crate::labs::capture() {
            return None;
        }
        let State::PickerReady {
            id,
            intent,
            unified: true,
            annotate,
            ..
        } = &mut self.state
        else {
            return None;
        };
        if purpose == Purpose::Record && !*annotate && !recording_available() {
            return None;
        }
        intent.purpose = purpose;
        Some(*id)
    }

    /// Whether the picker open or opening is Labs › Unified capture's, whose
    /// bar takes ⌘⇧4, ⌘⇧5, ⌘⇧6 and Tab.
    pub(super) fn takes_bar_keys(&self, lab: bool) -> bool {
        if !crate::labs::capture() {
            return false;
        }
        match self.state {
            State::PickerReady { unified, .. } => unified,
            _ => lab,
        }
    }

    /// ⌘⇧4 or ⌘⇧5, `purpose`'s own shortcut, with the unified picker open or
    /// still asking. Gates `Record` on the session's `annotate` availability
    /// (`can_record` while still asking).
    pub(super) fn picker_chord(&mut self, purpose: Purpose, can_record: bool) -> Option<Chord> {
        match &mut self.state {
            State::PickerAsking { id, intent, .. } => {
                if purpose == Purpose::Record && !can_record && !recording_available() {
                    return None;
                }
                intent.purpose = purpose;
                Some(Chord::Purpose(*id))
            }
            State::PickerReady {
                id,
                intent,
                unified: true,
                annotate,
                menu_open: false,
                ..
            } => {
                if purpose == Purpose::Record && !*annotate && !recording_available() {
                    return None;
                }
                if intent.purpose == purpose {
                    intent.mode = intent.mode.next();
                    Some(Chord::Scope(*id, intent.mode))
                } else {
                    intent.purpose = purpose;
                    Some(Chord::Purpose(*id))
                }
            }
            _ => None,
        }
    }

    /// Tab with the unified picker open and none of its menus: flips between
    /// Screenshot and Record when `annotate` is available on this session.
    pub(super) fn picker_flip(&mut self) -> Option<(u64, Purpose)> {
        let State::PickerReady {
            id,
            intent,
            unified: true,
            annotate,
            menu_open: false,
            ..
        } = &mut self.state
        else {
            return None;
        };
        let record_allowed = *annotate || recording_available();
        intent.purpose = match intent.purpose {
            Purpose::Shot if record_allowed => Purpose::Record,
            Purpose::Shot | Purpose::Record => Purpose::Text,
            Purpose::Text => Purpose::Shot,
        };
        Some((*id, intent.purpose))
    }

    /// Updates an open unified picker's recording availability when settings or
    /// recording state change; downgrades `Record -> Shot` when false. Does
    /// nothing while Labs › Capture is off.
    pub(super) fn reconcile_unified_annotate(&mut self, available: bool) -> Option<u64> {
        if !crate::labs::capture() {
            return None;
        }
        let State::PickerReady {
            id,
            intent,
            unified: true,
            annotate,
            ..
        } = &mut self.state
        else {
            return None;
        };
        if *annotate == available
            && (available || intent.purpose != Purpose::Record || recording_available())
        {
            return None;
        }
        *annotate = available;
        if !available && !recording_available() && intent.purpose == Purpose::Record {
            intent.purpose = Purpose::Shot;
        }
        Some(*id)
    }

    /// A direct capture shortcut: switches an open still picker (classic or
    /// unified), or a unified recording picker when stills are available, to
    /// `purpose` and optional `mode`, hiding the toolbar for this session
    /// without discarding a pending permission or frozen frame.
    pub(super) fn request_direct(
        &mut self,
        purpose: Purpose,
        mode: Option<RecordKind>,
    ) -> Option<DirectRequest> {
        match &mut self.state {
            State::PickerAsking { intent, launch, .. } => {
                let still = matches!(intent.purpose, Purpose::Shot | Purpose::Text);
                let unified_record = intent.purpose == Purpose::Record && crate::labs::capture();
                if !still && !unified_record {
                    return None;
                }
                intent.purpose = purpose;
                if let Some(mode) = mode {
                    intent.mode = mode;
                }
                *launch = Launch::Direct;
                Some(DirectRequest::Asking)
            }
            State::PickerReady {
                id,
                intent,
                unified,
                menu_open: false,
                launch,
                ..
            } => {
                let was_purpose = intent.purpose;
                let was_still = matches!(was_purpose, Purpose::Shot | Purpose::Text);
                if !was_still && (!*unified || !crate::labs::capture()) {
                    return None;
                }
                intent.purpose = purpose;
                if let Some(mode) = mode {
                    intent.mode = mode;
                }
                *launch = Launch::Direct;
                Some(DirectRequest::Ready {
                    id: *id,
                    unified: *unified,
                    purpose_changed: was_purpose != purpose,
                })
            }
            _ => None,
        }
    }

    /// The dedicated window shortcut: opens or switches to the window picker.
    #[cfg(test)]
    pub(super) fn request_window(&mut self) -> Option<DirectRequest> {
        self.request_direct(Purpose::Shot, Some(RecordKind::Window))
    }

    /// Cancels an open still picker (shot or text) without touching a
    /// recording picker.
    pub(super) fn cancel_still_picker(&mut self) -> Option<u64> {
        match self.state {
            State::PickerAsking { id, intent, .. } if intent.purpose != Purpose::Record => {
                self.desktop = None;
                self.state = State::Closed;
                Some(id)
            }
            State::PickerReady { id, intent, .. } if intent.purpose != Purpose::Record => {
                self.desktop = None;
                self.state = State::Closed;
                Some(id)
            }
            _ => None,
        }
    }

    /// Cancels a classic picker session that was opened for `Purpose::Record`.
    pub(super) fn cancel_record_picker(&mut self) -> Option<u64> {
        match self.state {
            State::PickerAsking {
                freezing: _,
                id,
                intent:
                    Intent {
                        purpose: Purpose::Record,
                        ..
                    },
                ..
            }
            | State::PickerReady {
                id,
                intent:
                    Intent {
                        purpose: Purpose::Record,
                        ..
                    },
                unified: false,
                ..
            } => {
                self.desktop = None;
                self.state = State::Closed;
                Some(id)
            }
            _ => None,
        }
    }

    pub(super) fn frozen_pick(
        &self,
        target: crate::capture_host::CaptureTarget,
        display: Option<PickerDisplay>,
    ) -> Option<FrozenDisplay> {
        use crate::capture_host::CaptureTarget;
        // A window is an isolated source. Cropping the desktop in its place
        // could expose another app, including through transparent corners.
        if self.timing() == Timing::Frozen
            && matches!(
                target,
                CaptureTarget::Area { .. } | CaptureTarget::Display { .. }
            )
        {
            self.desktop.as_ref()?.select(display?)
        } else {
            None
        }
    }

    pub(super) fn picker_take(&mut self) -> Option<(u64, Purpose)> {
        let State::PickerReady { id, intent, .. } = self.state else {
            return None;
        };
        self.desktop = None;
        self.state = State::Closed;
        Some((id, intent.purpose))
    }

    /// Takes an open unified picker (with no menu open) for Return's
    /// full-screen capture or Annotate handoff, transitioning atomically to `Closed`.
    pub(super) fn picker_take_unified(&mut self) -> Option<(u64, Purpose)> {
        let State::PickerReady {
            id,
            intent,
            unified: true,
            menu_open: false,
            ..
        } = self.state
        else {
            return None;
        };
        self.desktop = None;
        self.state = State::Closed;
        Some((id, intent.purpose))
    }

    pub(super) fn cancel_picker(&mut self) -> Option<u64> {
        match self.state {
            State::PickerAsking { id, .. } | State::PickerReady { id, .. } => {
                self.desktop = None;
                self.state = State::Closed;
                Some(id)
            }
            _ => None,
        }
    }

    pub(super) fn begin_toolbar(&mut self) -> Option<u64> {
        if self.state != State::Closed {
            return None;
        }
        self.next += 1;
        let id = self.next;
        self.state = State::ToolbarLoading { id };
        Some(id)
    }

    /// Permission check failed or thread spawn failed while loading `id`.
    /// Returns `true` only if `id` was still the active loading open.
    pub(super) fn toolbar_permission_denied(&mut self, id: u64) -> bool {
        if matches!(self.state, State::ToolbarLoading { id: current } if current == id) {
            self.state = State::Closed;
            true
        } else {
            false
        }
    }

    /// Marks the toolbar shown on the main thread once populated. Returns
    /// `false` if this open was cancelled while loading.
    pub(super) fn toolbar_show(&mut self, id: u64) -> bool {
        if matches!(self.state, State::ToolbarLoading { id: current } if current == id) {
            self.state = State::ToolbarShown;
            true
        } else {
            false
        }
    }

    /// True only once the toolbar has passed permission, been populated, and
    /// is shown on screen.
    pub(super) fn toolbar_shown(&self) -> bool {
        matches!(self.state, State::ToolbarShown)
    }

    pub(super) fn close_toolbar(&mut self) -> ToolbarClose {
        match self.state {
            State::ToolbarLoading { .. } => {
                self.state = State::Closed;
                ToolbarClose::CancelledLoading
            }
            State::ToolbarShown => {
                self.state = State::Closed;
                ToolbarClose::ClosedShown
            }
            _ => ToolbarClose::NotOpen,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::freeze::Desktop;
    use super::*;
    use crate::rune_ui::capture_capsule::flow::Mode;

    static CAPTURE_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct CaptureLab;

    impl Drop for CaptureLab {
        fn drop(&mut self) {
            crate::labs::apply(&crate::app_settings::LabsSettings::default());
        }
    }

    fn capture_on() -> (std::sync::MutexGuard<'static, ()>, CaptureLab) {
        let lock = CAPTURE_TESTS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        crate::labs::apply(&crate::app_settings::LabsSettings {
            capture: true,
            ..Default::default()
        });
        (lock, CaptureLab)
    }

    #[test]
    fn cancelled_permission_never_reopens_or_changes_a_new_pick() {
        let mut front = Front::new();
        let old = front
            .begin_picker(Purpose::Record, RecordKind::Area)
            .unwrap();
        assert_eq!(front.cancel_picker(), Some(old));
        assert_eq!(
            front.picker_permission(old, true, false, true),
            PermissionOutcome::Stale
        );

        let new = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(
            front.picker_permission(old, false, false, true),
            PermissionOutcome::Stale
        );
        assert_eq!(
            front.picker_permission(old, true, false, true),
            PermissionOutcome::Stale
        );
        assert_eq!(front.open(|| false), Open::PickerAsking);
        assert!(!front.picker_current(new));
        assert!(front.picker_toggle().is_none());
        assert_eq!(front.picker_take(), None);

        assert_eq!(
            front.picker_permission(new, true, false, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Area,
            })
        );
        assert!(front.picker_current(new));
        assert!(!front.is_unified());
        assert!(!front.unified_ready());
        assert_eq!(front.open(|| false), Open::Picker);
        assert_eq!(front.picker_toggle(), Some((new, RecordKind::Window)));
        assert_eq!(front.picker_take(), Some((new, Purpose::Shot)));
        assert_eq!(front.open(|| false), Open::Nothing);
    }

    #[test]
    fn bar_purpose_click_requires_open_unified_picker_with_annotate_available() {
        let _capture = capture_on();
        let mut front = Front::new();
        assert_eq!(front.picker_set_purpose(Purpose::Record), None);

        // Still asking: bar isn't visible yet; shortcuts use `picker_chord`.
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(front.picker_set_purpose(Purpose::Record), None);
        assert_eq!(
            front.picker_chord(Purpose::Record, true),
            Some(Chord::Purpose(id))
        );
        assert_eq!(
            front.picker_permission(id, true, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Record,
                mode: RecordKind::Area,
            })
        );
        // Open unified with annotate: switches cleanly; recording stays
        // available even when annotate is reconciled off.
        assert_eq!(front.picker_set_purpose(Purpose::Shot), Some(id));
        assert_eq!(front.picker_set_purpose(Purpose::Record), Some(id));
        assert_eq!(front.reconcile_unified_annotate(false), Some(id));
        assert_eq!(front.picker_set_purpose(Purpose::Record), Some(id));
        assert_eq!(front.reconcile_unified_annotate(true), Some(id));
        assert_eq!(front.picker_set_purpose(Purpose::Record), Some(id));
        assert_eq!(front.picker_take(), Some((id, Purpose::Record)));
        assert_eq!(front.picker_set_purpose(Purpose::Shot), None);
    }

    #[test]
    fn classic_and_unified_stills_use_the_opening_frame_by_default() {
        let still = crate::app_settings::ScreenshotSettings::default().for_still();
        for unified in [false, true] {
            let mut front = Front::new();
            let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
            front.picker_permission(id, true, unified, true);
            front.configure_still(
                still.timer_seconds,
                still.freeze_screen.then(|| Desktop(Vec::new())),
            );
            assert_eq!(front.timing(), Timing::Frozen, "unified={unified}");
        }
    }

    #[test]
    fn a_window_never_receives_another_apps_desktop_pixels() {
        use crate::capture_host::CaptureTarget;
        let _capture = capture_on();
        let mut front = Front::new();
        let id = front
            .begin_picker(Purpose::Shot, RecordKind::Window)
            .unwrap();
        front.picker_permission(id, true, true, true);
        let fallback = CaptureTarget::Display { at: [10., 10.] };
        let bounds = [0., 0., 20., 20.];
        let display = Some(PickerDisplay {
            id: 1,
            bounds,
            target: fallback,
        });
        let frame = FrozenDisplay::new(1, bounds.map(f64::from), rune::Pixels::default());
        front.configure_still(2, Some(Desktop(vec![frame])));
        assert!(
            front
                .frozen_pick(CaptureTarget::Window { id: 9 }, display)
                .is_none()
        );
        assert!(front.frozen_pick(fallback, None).is_none());
        assert!(front.frozen_pick(fallback, display).is_some());
        front.arm_timer(true);
        assert!(front.frozen_pick(fallback, display).is_none());
        front.arm_timer(false);
        front.picker_set_purpose(Purpose::Record);
        assert!(front.frozen_pick(fallback, display).is_none());
        front.picker_set_purpose(Purpose::Text);
        assert!(front.frozen_pick(fallback, display).is_some());
        front.cancel_picker();
        assert!(front.desktop.is_none());
    }

    #[test]
    fn a_timer_preference_never_delays_a_normal_pick_or_survives_cancel() {
        let mut front = Front::new();
        let first = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        front.picker_permission(first, true, true, false);
        front.configure_still(2, None);
        assert_eq!(front.timing(), Timing::Live);
        front.arm_timer(true);
        assert_eq!(front.timing(), Timing::Delayed(2));
        assert_eq!(front.cancel_picker(), Some(first));
        let second = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        front.picker_permission(second, true, true, false);
        front.configure_still(2, None);
        assert_eq!(front.timing(), Timing::Live);
        assert_eq!(front.picker_take(), Some((second, Purpose::Shot)));
    }

    #[test]
    fn timer_is_opt_in_for_one_shot_and_never_delays_text_or_record() {
        let _capture = capture_on();
        let mut front = Front::new();
        for seconds in [2, 3, 5, 10, 0] {
            let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
            front.picker_permission(id, true, true, true);
            front.configure_still(seconds, Some(Desktop(Vec::new())));
            assert_eq!(front.timing(), Timing::Frozen);
            front.arm_timer(true);
            let expected = if seconds == 0 {
                Timing::Frozen
            } else {
                Timing::Delayed(seconds)
            };
            assert_eq!(front.timing(), expected);
            front.picker_set_mode(RecordKind::Window);
            assert_eq!(front.timing(), expected);
            front.picker_set_purpose(Purpose::Record);
            assert_eq!(front.timing(), Timing::Live);
            front.picker_set_purpose(Purpose::Text);
            assert_eq!(front.timing(), Timing::Frozen);
            front.picker_set_purpose(Purpose::Shot);
            assert_eq!(front.timing(), expected);
            front.arm_timer(false);
            assert_eq!(front.timing(), Timing::Frozen);
            front.arm_timer(true);
            assert_eq!(front.picker_take_unified(), Some((id, Purpose::Shot)));
            assert_eq!(front.timing(), Timing::Live);
        }
    }

    #[test]
    fn a_repeated_shortcut_steps_the_scope_and_the_other_switches_purpose() {
        assert_eq!(RecordKind::Area.next(), RecordKind::Window);
        assert_eq!(RecordKind::Window.next(), RecordKind::Screen);
        assert_eq!(RecordKind::Screen.next(), RecordKind::Area);

        let mut front = Front::new();
        assert_eq!(front.picker_chord(Purpose::Shot, true), None);
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(
            front.picker_chord(Purpose::Shot, true),
            Some(Chord::Purpose(id))
        );
        assert_eq!(
            front.picker_permission(id, true, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Area,
            })
        );

        for scope in [RecordKind::Window, RecordKind::Screen, RecordKind::Area] {
            assert_eq!(
                front.picker_chord(Purpose::Shot, true),
                Some(Chord::Scope(id, scope))
            );
        }
        assert_eq!(
            front.picker_chord(Purpose::Shot, true),
            Some(Chord::Scope(id, RecordKind::Window))
        );
        assert_eq!(
            front.picker_chord(Purpose::Record, true),
            Some(Chord::Purpose(id))
        );
        for scope in [RecordKind::Screen, RecordKind::Area, RecordKind::Window] {
            assert_eq!(
                front.picker_chord(Purpose::Record, true),
                Some(Chord::Scope(id, scope))
            );
        }
        assert_eq!(
            front.picker_chord(Purpose::Shot, true),
            Some(Chord::Purpose(id))
        );
        assert_eq!(
            front.picker_chord(Purpose::Shot, true),
            Some(Chord::Scope(id, RecordKind::Screen))
        );
        assert_eq!(front.picker_toggle(), Some((id, RecordKind::Area)));
        front.set_picker_menu(true);
        assert_eq!(front.picker_chord(Purpose::Shot, true), None);
        assert_eq!(front.picker_chord(Purpose::Record, true), None);
        front.set_picker_menu(false);
        assert_eq!(front.picker_take(), Some((id, Purpose::Shot)));

        let classic = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        front.picker_permission(classic, true, false, true);
        assert_eq!(front.picker_chord(Purpose::Shot, true), None);
        assert_eq!(front.picker_chord(Purpose::Record, true), None);
        assert_eq!(front.picker_take(), Some((classic, Purpose::Shot)));
    }

    #[test]
    fn tab_flips_the_open_unified_pickers_purpose_and_keeps_its_scope() {
        let _capture = capture_on();
        let mut front = Front::new();
        assert_eq!(front.picker_flip(), None);
        assert!(front.takes_bar_keys(true) && !front.takes_bar_keys(false));

        let id = front
            .begin_picker(Purpose::Shot, RecordKind::Window)
            .unwrap();
        assert_eq!(front.picker_flip(), None);
        assert!(front.takes_bar_keys(true) && !front.takes_bar_keys(false));
        front.picker_permission(id, true, true, true);
        assert!(front.takes_bar_keys(false));

        assert_eq!(front.picker_flip(), Some((id, Purpose::Record)));
        assert_eq!(front.picker_flip(), Some((id, Purpose::Text)));
        assert_eq!(front.picker_flip(), Some((id, Purpose::Shot)));
        // Recording remains available when annotate is reconciled off.
        assert_eq!(front.reconcile_unified_annotate(false), Some(id));
        assert_eq!(front.picker_flip(), Some((id, Purpose::Record)));
        assert_eq!(front.reconcile_unified_annotate(false), None);
        assert_eq!(front.picker_flip(), Some((id, Purpose::Text)));
        assert_eq!(front.picker_flip(), Some((id, Purpose::Shot)));
        assert_eq!(front.reconcile_unified_annotate(true), Some(id));
        assert_eq!(front.picker_flip(), Some((id, Purpose::Record)));
        assert_eq!(front.picker_flip(), Some((id, Purpose::Text)));
        assert_eq!(front.picker_flip(), Some((id, Purpose::Shot)));
        front.set_picker_menu(true);
        assert_eq!(front.picker_flip(), None);
        front.set_picker_menu(false);
        assert_eq!(
            front.picker_set_mode(RecordKind::Window),
            Some((id, Purpose::Shot))
        );
        assert_eq!(front.picker_take(), Some((id, Purpose::Shot)));

        let classic = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        front.picker_permission(classic, true, false, true);
        assert!(!front.takes_bar_keys(true));
        assert_eq!(front.picker_flip(), None);
    }

    #[test]
    fn toolbar_is_not_open_before_permission_and_show_succeed() {
        let mut front = Front::new();
        let first = front.begin_toolbar().unwrap();

        assert!(!front.toolbar_shown());
        assert_eq!(front.open(|| true), Open::ToolbarLoading);
        assert!(
            front
                .begin_picker(Purpose::Shot, RecordKind::Area)
                .is_none()
        );

        assert_eq!(front.close_toolbar(), ToolbarClose::CancelledLoading);
        assert_eq!(front.open(|| false), Open::Nothing);
        assert!(!front.toolbar_show(first));
        assert!(!front.toolbar_permission_denied(first));

        let denied = front.begin_toolbar().unwrap();
        assert!(front.toolbar_permission_denied(denied));
        assert!(!front.toolbar_shown());
        assert_eq!(front.open(|| false), Open::Nothing);

        let live = front.begin_toolbar().unwrap();
        assert!(front.toolbar_show(live));
        assert!(front.toolbar_shown());
        assert_eq!(front.open(|| false), Open::Toolbar);
        assert_eq!(front.open(|| true), Open::ToolbarMenu);
        assert_eq!(front.close_toolbar(), ToolbarClose::ClosedShown);
        assert!(!front.toolbar_shown());
        assert_eq!(front.open(|| false), Open::Nothing);
    }

    #[test]
    fn unified_picker_modes_purpose_reconcile_and_menu_state() {
        let _capture = capture_on();
        assert_eq!(RecordKind::Screen.into_mode(), Mode::Screen);
        assert_eq!(RecordKind::Screen.flipped(), RecordKind::Area);
        assert_eq!(RecordKind::from_mode(Mode::Area), Some(RecordKind::Area));
        assert_eq!(
            RecordKind::from_mode(Mode::Window),
            Some(RecordKind::Window)
        );
        assert_eq!(
            RecordKind::from_mode(Mode::Screen),
            Some(RecordKind::Screen)
        );
        assert_eq!(RecordKind::from_mode(Mode::Iphone), None);

        let mut front = Front::new();
        assert_eq!(front.picker_set_mode(RecordKind::Screen), None);
        assert_eq!(front.picker_set_purpose(Purpose::Record), None);

        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(front.picker_set_mode(RecordKind::Screen), None);
        assert_eq!(
            front.picker_permission(id, true, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Area,
            })
        );
        assert!(front.is_unified());
        assert!(front.unified_ready());
        assert_eq!(front.open(|| true), Open::Picker);
        front.set_picker_menu(true);
        assert!(!front.unified_ready());
        assert_eq!(front.open(|| false), Open::PickerMenu);
        front.set_picker_menu(false);
        assert!(front.unified_ready());

        assert_eq!(
            front.picker_set_mode(RecordKind::Screen),
            Some((id, Purpose::Shot))
        );
        assert_eq!(front.picker_toggle(), Some((id, RecordKind::Area)));
        assert_eq!(front.picker_set_purpose(Purpose::Record), Some(id));
        assert_eq!(
            front.picker_set_mode(RecordKind::Window),
            Some((id, Purpose::Record))
        );
        // Reconciling annotate=false keeps unified Record in place without closing.
        assert_eq!(front.reconcile_unified_annotate(false), Some(id));
        assert!(!front.unified_ready());
        assert_eq!(front.reconcile_unified_annotate(false), None);
        assert_eq!(front.picker_take(), Some((id, Purpose::Record)));
        assert!(!front.is_unified());
        assert!(!front.unified_ready());

        let rec_id = front
            .begin_picker(Purpose::Record, RecordKind::Area)
            .unwrap();
        assert_eq!(front.cancel_record_picker(), Some(rec_id));
        assert_eq!(front.open(|| false), Open::Nothing);

        assert_eq!(front.picker_take_unified(), None);
        let asking = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(front.picker_take_unified(), None);
        front.picker_permission(asking, true, false, true);
        assert_eq!(front.picker_take_unified(), None);
        assert_eq!(front.picker_take(), Some((asking, Purpose::Shot)));

        let uni = front
            .begin_picker(Purpose::Record, RecordKind::Window)
            .unwrap();
        front.picker_permission(uni, true, true, true);
        front.set_picker_menu(true);
        assert_eq!(front.picker_take_unified(), None);
        front.set_picker_menu(false);
        assert_eq!(front.picker_take_unified(), Some((uni, Purpose::Record)));
        assert_eq!(front.open(|| false), Open::Nothing);
    }

    #[test]
    fn window_shortcut_switches_an_asking_and_ready_picker_without_a_second_session() {
        let mut front = Front::new();
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(front.request_window(), Some(DirectRequest::Asking));
        assert_eq!(front.picker_launch(), Some(Launch::Direct));
        // Still the same permission wait: no new session replaced it.
        assert_eq!(front.open(|| false), Open::PickerAsking);
        assert_eq!(
            front.picker_permission(id, true, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Window,
            })
        );
        assert_eq!(front.open(|| false), Open::Picker);
        assert_eq!(
            front.request_window(),
            Some(DirectRequest::Ready {
                id,
                unified: true,
                purpose_changed: false,
            })
        );
        // An immediate click commits the ready window picker.
        assert_eq!(front.picker_take(), Some((id, Purpose::Shot)));
        assert_eq!(front.open(|| false), Open::Nothing);
    }

    #[test]
    fn window_shortcut_during_freeze_keeps_its_session_and_cancel_invalidates_it() {
        let mut front = Front::new();
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert!(front.begin_freeze(id));
        assert_eq!(front.open(|| false), Open::Freezing);
        assert_eq!(front.request_window(), Some(DirectRequest::Asking));
        assert_eq!(front.open(|| false), Open::Freezing);
        assert_eq!(
            front.picker_permission(id, true, false, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Window,
            })
        );
        assert_eq!(front.cancel_picker(), Some(id));
        assert_eq!(
            front.picker_permission(id, true, false, true),
            PermissionOutcome::Stale,
            "a frozen stage after cancel cannot open"
        );
        // A second shortcut while a permission is pending is a fresh session,
        // and the old completion is stale.
        let first = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(front.cancel_picker(), Some(first));
        let second = front
            .begin_picker(Purpose::Shot, RecordKind::Window)
            .unwrap();
        assert_eq!(
            front.picker_permission(first, true, true, true),
            PermissionOutcome::Stale
        );
        assert_eq!(
            front.picker_permission(second, true, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Window,
            })
        );
        assert_eq!(front.picker_take(), Some((second, Purpose::Shot)));
    }

    #[test]
    fn cancel_still_picker_leaves_a_recording_picker_alone() {
        let mut front = Front::new();
        let record = front
            .begin_picker(Purpose::Record, RecordKind::Area)
            .unwrap();
        assert_eq!(front.cancel_still_picker(), None);
        assert_eq!(
            front.picker_permission(record, true, false, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Record,
                mode: RecordKind::Area,
            })
        );
        // The dedicated window shortcut never hijacks a classic recording picker.
        assert_eq!(front.request_window(), None);
        assert_eq!(front.cancel_still_picker(), None);
        assert_eq!(front.picker_take(), Some((record, Purpose::Record)));
        let shot = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(front.cancel_still_picker(), Some(shot));
        assert_eq!(front.open(|| false), Open::Nothing);
        assert_eq!(
            front.picker_permission(shot, true, true, true),
            PermissionOutcome::Stale
        );
    }

    #[test]
    fn asking_intent_follows_latest_request_and_superseded_denials_do_not_resume() {
        let mut front = Front::new();
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(
            front.picker_asking_intent(id),
            Some(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Area,
            })
        );
        // Window request while waiting switches purpose/mode for reporting/resume.
        assert_eq!(front.request_window(), Some(DirectRequest::Asking));
        assert_eq!(
            front.picker_asking_intent(id),
            Some(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Window,
            })
        );
        // Record request while waiting preserves the current mode.
        assert_eq!(
            front.picker_chord(Purpose::Record, true),
            Some(Chord::Purpose(id))
        );
        assert_eq!(
            front.picker_asking_intent(id),
            Some(Intent {
                purpose: Purpose::Record,
                mode: RecordKind::Window,
            })
        );
        assert_eq!(
            front.deny_picker(id),
            Some(Intent {
                purpose: Purpose::Record,
                mode: RecordKind::Window,
            })
        );
        assert_eq!(front.deny_picker(id), None);

        // An OCR request can be superseded by the window shortcut while asking.
        let mut front = Front::new();
        let ocr = front.begin_picker(Purpose::Text, RecordKind::Area).unwrap();
        assert_eq!(front.request_window(), Some(DirectRequest::Asking));
        assert_eq!(
            front.picker_asking_intent(ocr),
            Some(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Window,
            })
        );
        // A request that switched to OCR shares the asking state too.
        let id = front.cancel_picker().unwrap();
        let shot = front
            .begin_picker(Purpose::Shot, RecordKind::Window)
            .unwrap();
        assert_eq!(
            front.picker_chord(Purpose::Text, true),
            Some(Chord::Purpose(shot))
        );
        assert_eq!(
            front.picker_asking_intent(shot),
            Some(Intent {
                purpose: Purpose::Text,
                mode: RecordKind::Window,
            })
        );
        assert_eq!(front.picker_asking_intent(id), None);

        // A cancelled session's late denial cannot report or resume, and the
        // replacement owns its own latest intent.
        assert_eq!(front.cancel_picker(), Some(shot));
        let next = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        assert_eq!(front.deny_picker(shot), None);
        assert_eq!(
            front.deny_picker(next),
            Some(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Area,
            })
        );
        assert_eq!(front.deny_picker(next), None);
    }

    #[test]
    fn direct_idle_launch_keeps_direct_through_permission() {
        let mut front = Front::new();
        let id = front
            .begin_picker_with(Purpose::Shot, RecordKind::Area, Launch::Direct)
            .unwrap();
        assert_eq!(front.picker_launch(), Some(Launch::Direct));
        assert_eq!(
            front.picker_permission(id, true, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: RecordKind::Area,
            })
        );
        assert_eq!(front.picker_launch(), Some(Launch::Direct));

        // A refused direct open remembers Direct for the permission helper's
        // return, so it does not turn into a toolbar picker.
        let mut refused = Front::new();
        let id = refused
            .begin_picker_with(Purpose::Text, RecordKind::Area, Launch::Direct)
            .unwrap();
        assert_eq!(
            refused.deny_picker_with(id),
            Some((
                Intent {
                    purpose: Purpose::Text,
                    mode: RecordKind::Area,
                },
                Launch::Direct,
            ))
        );
        assert_eq!(refused.picker_launch(), None);
    }

    #[test]
    fn direct_shortcuts_switch_the_picker_and_regular_launch_restores_toolbar() {
        let _capture = capture_on();
        let mut front = Front::new();
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        front.picker_permission(id, true, true, true);
        assert_eq!(front.picker_launch(), Some(Launch::Toolbar));

        // Direct shortcuts hide the toolbar on the existing session.
        assert_eq!(
            front.request_direct(Purpose::Shot, Some(RecordKind::Area)),
            Some(DirectRequest::Ready {
                id,
                unified: true,
                purpose_changed: false,
            })
        );
        assert_eq!(front.picker_launch(), Some(Launch::Direct));
        assert_eq!(
            front.request_direct(Purpose::Shot, Some(RecordKind::Window)),
            Some(DirectRequest::Ready {
                id,
                unified: true,
                purpose_changed: false,
            })
        );
        assert_eq!(front.picker_launch(), Some(Launch::Direct));
        assert_eq!(front.picker_toggle(), Some((id, RecordKind::Area)));
        assert_eq!(front.picker_toggle(), Some((id, RecordKind::Window)));

        // Direct text keeps the current scope and changes purpose.
        assert_eq!(
            front.request_direct(Purpose::Text, None),
            Some(DirectRequest::Ready {
                id,
                unified: true,
                purpose_changed: true,
            })
        );
        assert_eq!(front.picker_launch(), Some(Launch::Direct));
        assert_eq!(front.picker_toggle(), Some((id, RecordKind::Area)));

        // The regular capture-toolbar shortcut shows the toolbar again on the
        // same session, honoring the saved preference rather than a new one.
        assert_eq!(front.picker_set_launch(Launch::Toolbar), Some((id, true)));
        assert_eq!(front.picker_launch(), Some(Launch::Toolbar));
        assert_eq!(front.picker_set_launch(Launch::Toolbar), Some((id, false)));
        assert_eq!(front.picker_take(), Some((id, Purpose::Text)));

        // A unified recording picker can become a direct stills picker.
        let mut record = Front::new();
        let id = record
            .begin_picker(Purpose::Record, RecordKind::Window)
            .unwrap();
        record.picker_permission(id, true, true, true);
        assert_eq!(
            record.request_direct(Purpose::Shot, Some(RecordKind::Area)),
            Some(DirectRequest::Ready {
                id,
                unified: true,
                purpose_changed: true,
            })
        );
        assert_eq!(record.picker_launch(), Some(Launch::Direct));
    }
}
