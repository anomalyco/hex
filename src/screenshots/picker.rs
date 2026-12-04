//! Unified state machine for which Screenshots overlay (picker or recording
//! toolbar) is asking for permission, loading, or shown on screen.
//!
//! Picker and toolbar are mutually exclusive, and every asynchronous
//! permission or device-enumeration step carries a monotonic token so a
//! cancelled or superseded open can never show or accept Return/Space/clicks.

use crate::app_settings::RecordKind;
use crate::rune_ui::capture_capsule::flow::Mode;
use crate::rune_ui::capture_capsule::picker::unified::BarPurpose;

/// Why the picker was opened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Purpose {
    Shot,
    Record,
}

impl From<BarPurpose> for Purpose {
    fn from(purpose: BarPurpose) -> Self {
        match purpose {
            BarPurpose::Shot => Self::Shot,
            BarPurpose::Record => Self::Record,
        }
    }
}

impl From<Purpose> for BarPurpose {
    fn from(purpose: Purpose) -> Self {
        match purpose {
            Purpose::Shot => Self::Shot,
            Purpose::Record => Self::Record,
        }
    }
}

/// Whether the picker is selecting an area, a window, or the full screen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PickMode {
    Area,
    Window,
    Screen,
}

impl From<RecordKind> for PickMode {
    fn from(kind: RecordKind) -> Self {
        match kind {
            RecordKind::Area => Self::Area,
            RecordKind::Window => Self::Window,
            RecordKind::Screen => Self::Screen,
        }
    }
}

impl From<PickMode> for RecordKind {
    fn from(mode: PickMode) -> Self {
        match mode {
            PickMode::Area => Self::Area,
            PickMode::Window => Self::Window,
            PickMode::Screen => Self::Screen,
        }
    }
}

impl PickMode {
    pub(super) fn flipped(self) -> Self {
        match self {
            Self::Area => Self::Window,
            Self::Window | Self::Screen => Self::Area,
        }
    }

    /// The scope a repeated shortcut steps on to: an area, a window, the
    /// full screen, and round again.
    pub(super) fn next(self) -> Self {
        match self {
            Self::Area => Self::Window,
            Self::Window => Self::Screen,
            Self::Screen => Self::Area,
        }
    }

    pub(super) fn into_mode(self) -> Mode {
        match self {
            Self::Area => Mode::Area,
            Self::Window => Mode::Window,
            Self::Screen => Mode::Screen,
        }
    }

    pub(super) fn from_mode(mode: Mode) -> Option<Self> {
        match mode {
            Mode::Area => Some(Self::Area),
            Mode::Window => Some(Self::Window),
            Mode::Screen => Some(Self::Screen),
            Mode::Iphone => None,
        }
    }
}

/// What a picker opening is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Intent {
    pub(super) purpose: Purpose,
    pub(super) mode: PickMode,
}

/// What ⌘⇧4 or ⌘⇧5 did to the unified picker `id`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Chord {
    /// It's for the shortcut's purpose now, aiming as it did.
    Purpose(u64),
    /// It was for that purpose already: it aims with the next scope.
    Scope(u64, PickMode),
}

/// Result of resolving Screen Recording permission for a pending picker open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PermissionOutcome {
    /// The picker was cancelled or replaced before permission returned.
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

/// What's open that takes keys in the session tap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Open {
    Nothing,
    /// Picker permission check is in flight; Escape cancels, Space passes.
    PickerAsking,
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
        id: u64,
        intent: Intent,
    },
    PickerReady {
        id: u64,
        intent: Intent,
        unified: bool,
        menu_open: bool,
    },
    ToolbarLoading {
        id: u64,
    },
    ToolbarShown,
}

/// The single owner of whether the picker or recording toolbar is open.
#[derive(Default)]
pub(super) struct Front {
    next: u64,
    state: State,
}

impl Front {
    pub(super) const fn new() -> Self {
        Self {
            next: 0,
            state: State::Closed,
        }
    }

    pub(super) fn open(&self, toolbar_menu_open: impl FnOnce() -> bool) -> Open {
        match self.state {
            State::Closed => Open::Nothing,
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

    pub(super) fn begin_picker(&mut self, purpose: Purpose, mode: PickMode) -> Option<u64> {
        if self.state != State::Closed {
            return None;
        }
        self.next += 1;
        let id = self.next;
        self.state = State::PickerAsking {
            id,
            intent: Intent { purpose, mode },
        };
        Some(id)
    }

    pub(super) fn picker_permission(
        &mut self,
        id: u64,
        allowed: bool,
        unified: bool,
    ) -> PermissionOutcome {
        let State::PickerAsking {
            id: current,
            intent,
        } = self.state
        else {
            return PermissionOutcome::Stale;
        };
        if current != id {
            return PermissionOutcome::Stale;
        }
        if allowed {
            self.state = State::PickerReady {
                id,
                intent,
                unified,
                menu_open: false,
            };
            PermissionOutcome::Allowed(intent)
        } else {
            self.state = State::Closed;
            PermissionOutcome::Denied
        }
    }

    pub(super) fn is_unified(&self) -> bool {
        matches!(self.state, State::PickerReady { unified: true, .. })
    }

    pub(super) fn unified_ready(&self) -> bool {
        matches!(
            self.state,
            State::PickerReady {
                unified: true,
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

    pub(super) fn picker_toggle(&mut self) -> Option<(u64, PickMode)> {
        let State::PickerReady { id, intent, .. } = &mut self.state else {
            return None;
        };
        intent.mode = intent.mode.flipped();
        Some((*id, intent.mode))
    }

    pub(super) fn picker_set_mode(&mut self, mode: PickMode) -> Option<(u64, Purpose)> {
        let State::PickerReady { id, intent, .. } = &mut self.state else {
            return None;
        };
        intent.mode = mode;
        Some((*id, intent.purpose))
    }

    /// The picker is for `purpose` now: the open one's bar, or one still
    /// asking for permission, which then opens on it.
    pub(super) fn picker_set_purpose(&mut self, purpose: Purpose) -> Option<u64> {
        let (State::PickerReady { id, intent, .. } | State::PickerAsking { id, intent }) =
            &mut self.state
        else {
            return None;
        };
        intent.purpose = purpose;
        Some(*id)
    }

    /// Whether the picker open or opening is Labs › Unified capture's, whose
    /// bar takes ⌘⇧4, ⌘⇧5, ⌘⇧6 and Tab. An open one is what it opened as,
    /// whatever the Lab says since; one still asking opens as the Lab
    /// (`lab`) says.
    pub(super) fn takes_bar_keys(&self, lab: bool) -> bool {
        match self.state {
            State::PickerReady { unified, .. } => unified,
            _ => lab,
        }
    }

    /// ⌘⇧4 or ⌘⇧5, `purpose`'s own shortcut, with the unified picker open or
    /// still asking. The other purpose's shortcut switches the picker to
    /// this one and keeps its scope; this purpose's own steps an open
    /// picker's scope on ([`PickMode::next`]). One still asking only opens
    /// on the purpose: there's no scope to see change yet.
    pub(super) fn picker_chord(&mut self, purpose: Purpose) -> Option<Chord> {
        match &mut self.state {
            State::PickerAsking { id, intent } => {
                intent.purpose = purpose;
                Some(Chord::Purpose(*id))
            }
            State::PickerReady {
                id,
                intent,
                unified: true,
                menu_open: false,
            } => {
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

    /// Tab with the unified picker open and none of its menus: it's for the
    /// other purpose now, aiming as it did. Never for a recording while
    /// `record` is false (Annotate is off, or a capture records already).
    pub(super) fn picker_flip(&mut self, record: bool) -> Option<(u64, Purpose)> {
        let State::PickerReady {
            id,
            intent,
            unified: true,
            menu_open: false,
        } = &mut self.state
        else {
            return None;
        };
        intent.purpose = match intent.purpose {
            Purpose::Shot if record => Purpose::Record,
            Purpose::Shot => return None,
            Purpose::Record => Purpose::Shot,
        };
        Some((*id, intent.purpose))
    }

    /// Forces an open unified picker back to `Purpose::Shot` when recording
    /// becomes unavailable (`capture.enabled` turned off or a capture started).
    pub(super) fn picker_force_shot(&mut self) -> Option<u64> {
        let State::PickerReady {
            id,
            intent,
            unified: true,
            ..
        } = &mut self.state
        else {
            return None;
        };
        intent.purpose = Purpose::Shot;
        Some(*id)
    }

    /// Cancels a classic picker session that was opened for `Purpose::Record`.
    pub(super) fn cancel_record_picker(&mut self) -> Option<u64> {
        match self.state {
            State::PickerAsking {
                id,
                intent:
                    Intent {
                        purpose: Purpose::Record,
                        ..
                    },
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
                self.state = State::Closed;
                Some(id)
            }
            _ => None,
        }
    }

    pub(super) fn picker_take(&mut self) -> Option<(u64, Purpose)> {
        let State::PickerReady { id, intent, .. } = self.state else {
            return None;
        };
        self.state = State::Closed;
        Some((id, intent.purpose))
    }

    /// Takes an open unified picker (with no menu open) for Return's
    /// full-screen capture, transitioning atomically to `Closed`.
    pub(super) fn picker_take_unified(&mut self) -> Option<(u64, Purpose)> {
        let State::PickerReady {
            id,
            intent,
            unified: true,
            menu_open: false,
        } = self.state
        else {
            return None;
        };
        self.state = State::Closed;
        Some((id, intent.purpose))
    }

    pub(super) fn cancel_picker(&mut self) -> Option<u64> {
        match self.state {
            State::PickerAsking { id, .. } | State::PickerReady { id, .. } => {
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
    use super::*;

    #[test]
    fn cancelled_permission_never_reopens_or_changes_a_new_pick() {
        let mut front = Front::new();
        let old = front.begin_picker(Purpose::Record, PickMode::Area).unwrap();
        assert_eq!(front.cancel_picker(), Some(old));
        assert_eq!(
            front.picker_permission(old, true, false),
            PermissionOutcome::Stale
        );

        let new = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        assert_eq!(
            front.picker_permission(old, false, false),
            PermissionOutcome::Stale
        );
        assert_eq!(
            front.picker_permission(old, true, false),
            PermissionOutcome::Stale
        );
        assert_eq!(front.open(|| false), Open::PickerAsking);
        assert!(!front.picker_current(new));
        assert!(!front.picker_toggle().is_some());
        assert_eq!(front.picker_take(), None);

        assert_eq!(
            front.picker_permission(new, true, false),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: PickMode::Area,
            })
        );
        assert!(front.picker_current(new));
        assert!(!front.is_unified());
        assert!(!front.unified_ready());
        assert_eq!(front.open(|| false), Open::Picker);
        assert_eq!(front.picker_toggle(), Some((new, PickMode::Window)));
        assert_eq!(front.picker_take(), Some((new, Purpose::Shot)));
        assert_eq!(front.open(|| false), Open::Nothing);
    }

    #[test]
    fn a_picker_changes_purpose_while_open_or_still_asking_and_never_closed() {
        let mut front = Front::new();
        assert_eq!(front.picker_set_purpose(Purpose::Record), None);

        // Still asking for permission: it opens on the purpose asked last.
        let id = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        assert_eq!(front.picker_set_purpose(Purpose::Record), Some(id));
        assert_eq!(
            front.picker_permission(id, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Record,
                mode: PickMode::Area,
            })
        );
        // Open: back and forth, the mode it aims with untouched.
        assert_eq!(front.picker_set_purpose(Purpose::Shot), Some(id));
        assert_eq!(front.picker_set_purpose(Purpose::Record), Some(id));
        assert_eq!(front.picker_take(), Some((id, Purpose::Record)));
        assert_eq!(front.picker_set_purpose(Purpose::Shot), None);
    }

    #[test]
    fn a_repeated_shortcut_steps_the_scope_and_the_other_switches_purpose() {
        assert_eq!(PickMode::Area.next(), PickMode::Window);
        assert_eq!(PickMode::Window.next(), PickMode::Screen);
        assert_eq!(PickMode::Screen.next(), PickMode::Area);

        let mut front = Front::new();
        assert_eq!(front.picker_chord(Purpose::Shot), None);
        // Still asking: it opens on the purpose asked last, on the scope it
        // was opened with, however often its own shortcut is pressed.
        let id = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        assert_eq!(front.picker_chord(Purpose::Shot), Some(Chord::Purpose(id)));
        assert_eq!(
            front.picker_permission(id, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: PickMode::Area,
            })
        );

        // ⌘⇧4 on a screenshot: Area → Window → Full screen → Area.
        for scope in [PickMode::Window, PickMode::Screen, PickMode::Area] {
            assert_eq!(
                front.picker_chord(Purpose::Shot),
                Some(Chord::Scope(id, scope))
            );
        }
        // ⌘⇧5 on a screenshot switches to Record and keeps the scope.
        assert_eq!(
            front.picker_chord(Purpose::Shot),
            Some(Chord::Scope(id, PickMode::Window))
        );
        assert_eq!(
            front.picker_chord(Purpose::Record),
            Some(Chord::Purpose(id))
        );
        // ⌘⇧5 on a recording: Window → Full screen → Area → Window.
        for scope in [PickMode::Screen, PickMode::Area, PickMode::Window] {
            assert_eq!(
                front.picker_chord(Purpose::Record),
                Some(Chord::Scope(id, scope))
            );
        }
        // ⌘⇧4 on a recording switches back, the scope kept again.
        assert_eq!(front.picker_chord(Purpose::Shot), Some(Chord::Purpose(id)));
        assert_eq!(
            front.picker_chord(Purpose::Shot),
            Some(Chord::Scope(id, PickMode::Screen))
        );
        // Space still goes between an area and a window.
        assert_eq!(front.picker_toggle(), Some((id, PickMode::Area)));
        // A menu open on the bar keeps the shortcuts off it.
        front.set_picker_menu(true);
        assert_eq!(front.picker_chord(Purpose::Shot), None);
        assert_eq!(front.picker_chord(Purpose::Record), None);
        front.set_picker_menu(false);
        assert_eq!(front.picker_take(), Some((id, Purpose::Shot)));

        // The classic picker has no bar to step.
        let classic = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        front.picker_permission(classic, true, false);
        assert_eq!(front.picker_chord(Purpose::Shot), None);
        assert_eq!(front.picker_chord(Purpose::Record), None);
        assert_eq!(front.picker_take(), Some((classic, Purpose::Shot)));
    }

    #[test]
    fn tab_flips_the_open_unified_pickers_purpose_and_keeps_its_scope() {
        let mut front = Front::new();
        assert_eq!(front.picker_flip(true), None);
        assert!(front.takes_bar_keys(true) && !front.takes_bar_keys(false));

        // Still asking: nothing to flip yet, and it opens as the Lab says.
        let id = front.begin_picker(Purpose::Shot, PickMode::Window).unwrap();
        assert_eq!(front.picker_flip(true), None);
        assert!(front.takes_bar_keys(true) && !front.takes_bar_keys(false));
        front.picker_permission(id, true, true);
        // Open, it's unified whatever the Lab says since.
        assert!(front.takes_bar_keys(false));

        assert_eq!(front.picker_flip(true), Some((id, Purpose::Record)));
        assert_eq!(front.picker_flip(true), Some((id, Purpose::Shot)));
        // Annotate off, or a capture recording: no Record to flip to, but a
        // picker left on Record still flips back.
        assert_eq!(front.picker_flip(false), None);
        assert_eq!(front.picker_flip(true), Some((id, Purpose::Record)));
        assert_eq!(front.picker_flip(false), Some((id, Purpose::Shot)));
        // A menu open on the bar takes Tab itself.
        front.set_picker_menu(true);
        assert_eq!(front.picker_flip(true), None);
        front.set_picker_menu(false);
        // The scope it aims with never moved.
        assert_eq!(
            front.picker_set_mode(PickMode::Window),
            Some((id, Purpose::Shot))
        );
        assert_eq!(front.picker_take(), Some((id, Purpose::Shot)));

        // The classic picker never flips, with the Lab on or off.
        let classic = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        front.picker_permission(classic, true, false);
        assert!(!front.takes_bar_keys(true));
        assert_eq!(front.picker_flip(true), None);
    }

    #[test]
    fn toolbar_is_not_open_before_permission_and_show_succeed() {
        let mut front = Front::new();
        let first = front.begin_toolbar().unwrap();

        // While permission and devices are loading, toolbar_shown() is false
        // and Open reports ToolbarLoading (never Toolbar or ToolbarMenu).
        assert!(!front.toolbar_shown());
        assert_eq!(front.open(|| true), Open::ToolbarLoading);
        assert!(front.begin_picker(Purpose::Shot, PickMode::Area).is_none());

        // Cancelling before permission finishes invalidates the token.
        assert_eq!(front.close_toolbar(), ToolbarClose::CancelledLoading);
        assert_eq!(front.open(|| false), Open::Nothing);
        assert!(!front.toolbar_show(first));
        assert!(!front.toolbar_permission_denied(first));

        // Permission denial resets to Closed so another open can proceed.
        let denied = front.begin_toolbar().unwrap();
        assert!(front.toolbar_permission_denied(denied));
        assert!(!front.toolbar_shown());
        assert_eq!(front.open(|| false), Open::Nothing);

        // Only after toolbar_show succeeds does toolbar_shown() become true.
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
        assert_eq!(PickMode::Screen.into_mode(), Mode::Screen);
        assert_eq!(PickMode::Screen.flipped(), PickMode::Area);
        assert_eq!(PickMode::from_mode(Mode::Area), Some(PickMode::Area));
        assert_eq!(PickMode::from_mode(Mode::Window), Some(PickMode::Window));
        assert_eq!(PickMode::from_mode(Mode::Screen), Some(PickMode::Screen));
        assert_eq!(PickMode::from_mode(Mode::Iphone), None);
        assert_eq!(
            RecordKind::from(PickMode::from(RecordKind::Window)),
            RecordKind::Window
        );
        assert_eq!(
            Purpose::from(BarPurpose::from(Purpose::Record)),
            Purpose::Record
        );

        let mut front = Front::new();
        assert_eq!(front.picker_set_mode(PickMode::Screen), None);
        assert_eq!(front.picker_set_purpose(Purpose::Record), None);

        let id = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        assert_eq!(front.picker_set_mode(PickMode::Screen), None);
        assert_eq!(
            front.picker_permission(id, true, true),
            PermissionOutcome::Allowed(Intent {
                purpose: Purpose::Shot,
                mode: PickMode::Area,
            })
        );
        assert!(front.is_unified());
        assert!(front.unified_ready());
        // Toolbar's global menu flag does not affect unified picker menu state.
        assert_eq!(front.open(|| true), Open::Picker);
        front.set_picker_menu(true);
        assert!(!front.unified_ready());
        assert_eq!(front.open(|| false), Open::PickerMenu);
        front.set_picker_menu(false);
        assert!(front.unified_ready());

        assert_eq!(
            front.picker_set_mode(PickMode::Screen),
            Some((id, Purpose::Shot))
        );
        assert_eq!(front.picker_toggle(), Some((id, PickMode::Area)));
        assert_eq!(front.picker_set_purpose(Purpose::Record), Some(id));
        assert_eq!(
            front.picker_set_mode(PickMode::Window),
            Some((id, Purpose::Record))
        );
        // Forcing shot downgrades unified Record -> Shot in place without closing.
        assert_eq!(front.picker_force_shot(), Some(id));
        assert_eq!(front.picker_take(), Some((id, Purpose::Shot)));
        assert!(!front.is_unified());
        assert!(!front.unified_ready());

        // Classic record picker cancels cleanly when capture is disabled.
        let rec_id = front.begin_picker(Purpose::Record, PickMode::Area).unwrap();
        assert_eq!(front.cancel_record_picker(), Some(rec_id));
        assert_eq!(front.open(|| false), Open::Nothing);

        // Return's full-screen take succeeds only on an open unified picker with no menu open.
        assert_eq!(front.picker_take_unified(), None);
        let asking = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        assert_eq!(front.picker_take_unified(), None);
        front.picker_permission(asking, true, false);
        assert_eq!(front.picker_take_unified(), None);
        assert_eq!(front.picker_take(), Some((asking, Purpose::Shot)));

        let uni = front
            .begin_picker(Purpose::Record, PickMode::Window)
            .unwrap();
        front.picker_permission(uni, true, true);
        front.set_picker_menu(true);
        assert_eq!(front.picker_take_unified(), None);
        front.set_picker_menu(false);
        assert_eq!(front.picker_take_unified(), Some((uni, Purpose::Record)));
        assert_eq!(front.open(|| false), Open::Nothing);
    }
}
