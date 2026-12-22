//! When the recording dim shows ([`RecordingDim`]): once a recording of
//! the area or window the picker picked has started, until it stops or is
//! cancelled. A window recording follows the window, as ScreenCaptureKit's
//! window filter does, so the hole follows it too; an area stays put.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::capture_host::{CaptureSnapshot, CaptureTarget};
use crate::rune_ui::capture_capsule::picker::Kind;
use crate::rune_ui::capture_capsule::recording_dim::RecordingDim;

static DIM: OnceLock<RecordingDim> = OnceLock::new();
/// The pick owning the dim and whether its dim is shown, guarded so a
/// superseded watcher can neither show after the new pick nor hide its dim.
static PICKS: Mutex<PickState> = Mutex::new(PickState::new());

/// How long a pick waits for its recording to start.
const START_WITHIN: Duration = Duration::from_secs(10);
/// How often a window recording's hole looks for the window: about a
/// frame, so it keeps up with a drag.
const FOLLOW_EVERY: Duration = Duration::from_millis(16);
/// How often an area recording looks for its stop between changes.
const LOOK_EVERY: Duration = Duration::from_millis(250);

pub(super) fn install<S: 'static>(app: &mut rune::App<S>) {
    let _ = DIM.set(RecordingDim::install(app));
}

/// What a pick records, as the dim needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Recorded {
    /// A global rect in points.
    Area([f32; 4]),
    Window(u32),
}

impl Recorded {
    /// What the dim outlines for `target`; nothing for a whole display,
    /// which the dim would only darken.
    fn of(target: CaptureTarget) -> Option<Self> {
        match target {
            CaptureTarget::Area { rect } => Some(Self::Area(rect.map(|v| v as f32))),
            CaptureTarget::Window { id } => Some(Self::Window(id)),
            _ => None,
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Area(_) => Kind::Area,
            Self::Window(_) => Kind::Window,
        }
    }

    /// Where it is now, in global points; `None` once a window is gone.
    fn rect(self) -> Option<[f32; 4]> {
        match self {
            Self::Area(rect) => Some(rect),
            Self::Window(id) => {
                scrawl_capture::windows::window_bounds(id).map(|bounds| bounds.map(|v| v as f32))
            }
        }
    }
}

/// What the snapshot says of the recording a pick started.
#[derive(Debug, PartialEq)]
enum Seen {
    /// Not recording the screen yet.
    Waiting,
    Recording(PathBuf),
    /// It stopped, was cancelled, or another capture records instead.
    Over,
}

/// `snapshot` for a pick whose recording is `bundle`, once it started.
fn seen(snapshot: &CaptureSnapshot, bundle: Option<&Path>) -> Seen {
    match (&snapshot.recording, bundle) {
        (Some(recording), Some(bundle)) if recording.bundle == bundle => {
            Seen::Recording(recording.bundle.clone())
        }
        (_, Some(_)) => Seen::Over,
        (Some(recording), None) if !recording.clip => Seen::Over,
        (Some(recording), None) if recording.screen => Seen::Recording(recording.bundle.clone()),
        (_, None) => Seen::Waiting,
    }
}

/// Which pick owns the dim and whether it is on screen.
#[derive(Debug)]
struct PickState {
    pick: u64,
    visible: bool,
}

impl PickState {
    const fn new() -> Self {
        Self {
            pick: 0,
            visible: false,
        }
    }

    /// Starts a new pick, superseding any earlier one. Returns its number and
    /// whether the superseded pick's dim was shown and must be hidden.
    fn begin(&mut self) -> (u64, bool) {
        self.pick = self.pick.wrapping_add(1);
        (self.pick, std::mem::replace(&mut self.visible, false))
    }

    fn current(&self, pick: u64) -> bool {
        self.pick == pick
    }

    /// Marks `pick`'s dim shown; false if `pick` was superseded.
    fn show(&mut self, pick: u64) -> bool {
        if !self.current(pick) {
            return false;
        }
        self.visible = true;
        true
    }

    /// Marks `pick`'s dim hidden; false if superseded or already hidden.
    fn hide(&mut self, pick: u64) -> bool {
        if !self.current(pick) || !self.visible {
            return false;
        }
        self.visible = false;
        true
    }
}

fn picks() -> MutexGuard<'static, PickState> {
    PICKS.lock().unwrap_or_else(|error| error.into_inner())
}

/// Supersedes the current pick, hiding its dim if it was shown, and returns
/// the new pick.
fn supersede() -> u64 {
    let mut state = picks();
    let (pick, visible) = state.begin();
    if visible && let Some(dim) = DIM.get() {
        dim.hide();
    }
    pick
}

/// The picker picked `target` to record: the dim shows once its recording
/// has started, on its own thread. Safe from any thread.
pub(super) fn expect(target: CaptureTarget) {
    let recorded = Recorded::of(target);
    let pick = supersede();
    let (Some(dim), Some(recorded)) = (DIM.get().cloned(), recorded) else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("hex-recording-dim".into())
        .spawn(move || watch(&dim, recorded, pick));
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not watch the recording for its dim");
    }
}

/// Cancels a pending recording dim watcher when starting the recording failed.
pub(super) fn cancel() {
    supersede();
}

fn current(pick: u64) -> bool {
    picks().current(pick)
}

fn watch(dim: &RecordingDim, recorded: Recorded, pick: u64) {
    let changes = crate::capture_host::watch();
    let deadline = Instant::now() + START_WITHIN;
    let bundle = loop {
        if !current(pick) {
            return;
        }
        match seen(&crate::capture_host::snapshot(), None) {
            Seen::Recording(bundle) => break bundle,
            Seen::Over => return,
            Seen::Waiting => {}
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return;
        };
        changes.wait(left.min(LOOK_EVERY));
    };
    let Some(mut rect) = recorded.rect() else {
        return;
    };
    let shown = {
        let mut state = picks();
        if state.show(pick) {
            dim.show(&displays(), recorded.kind(), rect);
            true
        } else {
            false
        }
    };
    if !shown {
        return;
    }
    let mut shown_in_recordings = crate::capture_host::own_windows_recorded();
    let every = match recorded {
        Recorded::Area(_) => LOOK_EVERY,
        Recorded::Window(_) => FOLLOW_EVERY,
    };
    loop {
        if !current(pick) {
            return;
        }
        if seen(&crate::capture_host::snapshot(), Some(&bundle)) == Seen::Over {
            let mut state = picks();
            if state.hide(pick) {
                dim.hide();
            }
            return;
        }
        match recorded.rect() {
            Some(now) => {
                let mut state = picks();
                if !state.current(pick) {
                    return;
                }
                if !state.visible {
                    rect = now;
                    if state.show(pick) {
                        dim.show(&displays(), recorded.kind(), rect);
                    }
                } else if now != rect {
                    rect = now;
                    dim.follow(rect);
                }
            }
            None => {
                // Window closed or minimized: clear the stale cutout instead
                // of leaving a frozen hole on screen.
                let mut state = picks();
                if state.hide(pick) {
                    dim.hide();
                }
            }
        }
        let recorded_now = crate::capture_host::own_windows_recorded();
        if recorded_now != shown_in_recordings {
            let state = picks();
            if !state.current(pick) {
                return;
            }
            shown_in_recordings = recorded_now;
            dim.show_in_recordings(recorded_now);
        }
        changes.wait(every);
    }
}

/// Every display's global frame, in points.
fn displays() -> Vec<[f32; 4]> {
    scrawl_capture::screens::displays()
        .iter()
        .map(|display| display.frame.map(|v| v as f32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::CaptureInstant;
    use crate::capture_host::{RecordingCapture, TargetKind};

    fn recording(bundle: &str, clip: bool, screen: bool) -> CaptureSnapshot {
        CaptureSnapshot {
            recording: Some(RecordingCapture {
                bundle: PathBuf::from(bundle),
                since: CaptureInstant::from_nanos(0),
                screen,
                target: TargetKind::Area,
                worked: false,
                clip,
            }),
            ..CaptureSnapshot::default()
        }
    }

    #[test]
    fn the_dim_waits_for_the_screen_and_ends_with_its_recording() {
        let idle = CaptureSnapshot::default();
        assert_eq!(seen(&idle, None), Seen::Waiting, "not started yet");
        assert_eq!(
            seen(&recording("a", true, false), None),
            Seen::Waiting,
            "starting, the screen not yet recorded"
        );
        assert_eq!(
            seen(&recording("a", true, true), None),
            Seen::Recording(PathBuf::from("a"))
        );
        assert_eq!(
            seen(&recording("a", false, true), None),
            Seen::Over,
            "an Annotate capture is never dimmed"
        );
        let a = Path::new("a");
        assert_eq!(
            seen(&recording("a", true, true), Some(a)),
            Seen::Recording(PathBuf::from("a"))
        );
        assert_eq!(seen(&idle, Some(a)), Seen::Over, "stopped or cancelled");
        assert_eq!(
            seen(&recording("b", true, true), Some(a)),
            Seen::Over,
            "another recording"
        );
    }

    #[test]
    fn a_superseding_pick_hides_the_old_dim_and_retires_its_watcher() {
        let mut state = PickState::new();
        let (old, visible) = state.begin();
        assert!(!visible);
        assert!(state.show(old));

        // cancel(): supersedes and reports the shown dim must be hidden.
        let (_, visible) = state.begin();
        assert!(visible, "cancel hides the shown dim");
        assert!(!state.current(old));
        assert!(!state.show(old), "a superseded watcher cannot show again");
        assert!(!state.hide(old), "nor hide a newer pick's dim");

        // expect(Area) supersedes the old watcher; the new pick shows when
        // its recording starts and can hide normally afterwards.
        let (first, _) = state.begin();
        assert!(state.show(first));
        let (second, visible) = state.begin();
        assert!(visible);
        assert!(!state.current(first));
        assert!(!state.hide(first), "old watcher cannot hide the new dim");
        assert!(state.show(second));
        assert!(state.hide(second));
        assert!(!state.hide(second), "hiding twice is a no-op");

        // expect(Display) spawns no watcher: superseding hides the old dim
        // and the retired watcher can never bring it back.
        let (old, _) = state.begin();
        assert!(state.show(old));
        let (_, visible) = state.begin();
        assert!(visible);
        assert!(!state.visible, "a display pick never shows the dim");
        assert!(!state.current(old));
        assert!(!state.show(old));
        assert!(!state.hide(old));
    }

    #[test]
    fn only_an_area_or_a_window_is_dimmed() {
        assert_eq!(
            Recorded::of(CaptureTarget::Area {
                rect: [10.0, 20.0, 300.0, 200.0]
            }),
            Some(Recorded::Area([10.0, 20.0, 300.0, 200.0]))
        );
        assert_eq!(
            Recorded::of(CaptureTarget::Window { id: 7 }),
            Some(Recorded::Window(7))
        );
        assert_eq!(
            Recorded::of(CaptureTarget::Display { at: [0.0, 0.0] }),
            None,
            "a full-screen recording keeps the screen as it is"
        );
    }
}
