//! The delay before a still screenshot: after the picker closes, a small
//! numbered countdown rests at the bottom of the display the shot will come
//! from, with a Cancel button beside it. Escape, opening the picker again, or
//! turning the Lab off cancels it. The countdown hides before the capture and
//! is never part of the shot, and the wait itself runs on its own thread, so
//! the session tap and the main thread never sleep.
//!
//! The countdown is one Rune overlay, placed on the target's display and
//! excluded from every capture. Only its Cancel button takes clicks; every
//! other point on the overlay passes through to what is underneath.

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use rune::{
    Align, Anim, Cursor, Cx, DisplayTarget, El, KeyPolicy, NativeDisplayId, OverlayHandle,
    OverlayInput, OverlayLevel, OverlayOptions, OverlaySpec, ScreenEdge, Tx, col, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::capture_host::CaptureTarget;
use crate::desktop::i18n::{tr, tr_fill};

/// The display counts down to one, even though the shortest preset is two.
const MAX_SECONDS: u32 = 10;

/// The overlay's window, with room for the shell's shadow all round.
const SIZE: (f32, f32) = (304.0, 64.0);
/// The countdown shell: the capture capsules' 14 pt shell, 40 pt island,
/// 12 pt text inset, and 8 pt gaps.
const SHELL_W: f32 = 296.0;
const SHELL_H: f32 = 40.0;
const SHELL_RADIUS: f32 = 14.0;
const SHELL_PX: f32 = 12.0;
const SHELL_GAP: f32 = 8.0;
const ICON: f32 = 16.0;
/// Wide enough for two tabular digits and their unit, so the label never
/// shifts as the number falls.
const COUNT_W: f32 = 36.0;
/// Clear of the Dock, where the recording toolbar rests too.
const BOTTOM_MARGIN: f32 = 64.0;

/// How often the waiting worker checks for cancellation, so Escape lands
/// within a couple of frames.
const TICK: Duration = Duration::from_millis(25);
/// How long the worker gives the overlay to disappear before the capture;
/// the shot excludes Hex's windows anyway, so a busy event loop never puts
/// the countdown in the picture.
const HIDE_WAIT: Duration = Duration::from_millis(500);

static TIMER: OnceLock<Timer> = OnceLock::new();
/// The one countdown in flight, and the epoch that retires older workers.
static SESSION: Mutex<Session> = Mutex::new(Session::new());

/// The countdown's overlay, as the app and the worker hold it.
struct Timer {
    overlay: OverlayHandle<TimerState>,
}

/// Whether a countdown is still waiting or its capture has been committed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stage {
    Counting,
    Firing,
}

#[derive(Clone, Copy, Debug)]
struct Countdown {
    epoch: u64,
    stage: Stage,
    deadline: Instant,
    seconds: u32,
}

/// The countdown across threads. A new start replaces the old entry and
/// retires its worker; `cancel` only wins while the countdown is still
/// waiting, so a shot that has already been committed runs once, while
/// `abort` also stops a committed shot before a new capture opens.
struct Session {
    next: u64,
    countdown: Option<Countdown>,
}

impl Session {
    const fn new() -> Self {
        Self {
            next: 1,
            countdown: None,
        }
    }

    /// Starts a countdown from `now`, clamped to the settings' range.
    fn begin(&mut self, now: Instant, seconds: u32) -> Countdown {
        let seconds = seconds.clamp(2, MAX_SECONDS);
        let epoch = self.next;
        self.next = self.next.wrapping_add(1);
        let countdown = Countdown {
            epoch,
            stage: Stage::Counting,
            deadline: now + Duration::from_secs(u64::from(seconds)),
            seconds,
        };
        self.countdown = Some(countdown);
        countdown
    }

    fn active(&self) -> bool {
        matches!(self.countdown, Some(countdown) if countdown.stage == Stage::Counting)
    }

    fn current(&self, epoch: u64) -> bool {
        matches!(self.countdown, Some(countdown) if countdown.epoch == epoch)
    }

    /// Ends this countdown if it is still waiting, returning its epoch.
    /// None once it fired or another start replaced it.
    fn cancel(&mut self) -> Option<u64> {
        match self.countdown {
            Some(countdown) if countdown.stage == Stage::Counting => {
                self.countdown = None;
                Some(countdown.epoch)
            }
            _ => None,
        }
    }

    /// Ends any countdown, including a committed shot still waiting to fire,
    /// returning its epoch. Opening another capture uses this so the old shot
    /// cannot land on top of the new picker.
    fn abort(&mut self) -> Option<u64> {
        self.countdown.take().map(|countdown| countdown.epoch)
    }

    /// Commits this countdown's one shot. Only the waiting stage can fire,
    /// so a cancelled countdown or a second wake never captures.
    fn claim(&mut self, epoch: u64) -> bool {
        match self.countdown.as_mut() {
            Some(countdown) if countdown.epoch == epoch && countdown.stage == Stage::Counting => {
                countdown.stage = Stage::Firing;
                true
            }
            _ => false,
        }
    }

    fn retire(&mut self, epoch: u64) {
        if self.current(epoch) {
            self.countdown = None;
        }
    }
}

fn session() -> MutexGuard<'static, Session> {
    SESSION.lock().unwrap_or_else(|error| error.into_inner())
}

/// The countdown's view state. `epoch` 0 means no countdown is drawn.
#[derive(Default)]
struct TimerState {
    epoch: u64,
    deadline: Option<Instant>,
    remaining: u32,
}

impl TimerState {
    /// Stops the countdown. The last number stays on the retained frame
    /// until the overlay hides, so cancelling never flashes a blank pill.
    fn stop(&mut self) {
        self.deadline = None;
    }
}

/// Adds the countdown's overlay, hidden, holding no window until a countdown
/// starts. Only its Cancel button takes input, and no capture can include it.
pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) {
    let overlay = app.overlay(spec(), TimerState::default());
    let _ = TIMER.set(Timer { overlay });
}

fn spec() -> OverlaySpec<TimerState> {
    OverlaySpec::new("Hex screenshot countdown", SIZE, view)
        .edge(ScreenEdge::Bottom)
        .margin(BOTTOM_MARGIN)
        .align(Align::Center)
        .inset(0.0)
        .interactive(true)
        .options(OverlayOptions {
            display: DisplayTarget::Primary,
            level: OverlayLevel::AboveStatus,
            exclude_from_capture: true,
            input: OverlayInput::Regions,
            keys: KeyPolicy::None,
            ..Default::default()
        })
        .frame_latency(1)
        .release_gpu_when_hidden()
        .poll(poll)
}

/// Starts the countdown after the picker closed: `target` is shot on the
/// worker once `seconds` elapse, unless Escape, another picker, or the Lab
/// being turned off cancels it first. Safe from any thread; never waits.
pub(crate) fn start(target: CaptureTarget, seconds: u32) {
    if !crate::labs::screenshots() {
        return;
    }
    let Some(timer) = TIMER.get() else {
        tracing::warn!("screenshot countdown overlay is not installed");
        return;
    };
    let Some(display) = display_of(target) else {
        tracing::warn!("no display for the screenshot countdown");
        return;
    };
    let mut session = session();
    let countdown = session.begin(Instant::now(), seconds);
    let overlay = timer.overlay.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-countdown".into())
        .spawn(move || run(overlay, countdown, target));
    match spawned {
        Ok(_) => timer.begin(countdown, display),
        Err(error) => {
            tracing::warn!(%error, "could not start the screenshot countdown");
            let _ = session.cancel();
            timer.hide_any();
            drop(session);
        }
    }
}

/// Whether a countdown is still waiting, for the session tap's Escape and for
/// turning the Lab off. Safe from any thread.
pub(crate) fn active() -> bool {
    session().active()
}

/// Cancels a waiting countdown, hiding its overlay, and returns whether one
/// was cancelled. A committed shot cannot be taken back. Safe from any
/// thread.
pub(crate) fn cancel() -> bool {
    let Some(timer) = TIMER.get() else {
        return false;
    };
    let Some(epoch) = session().cancel() else {
        return false;
    };
    timer.hide(epoch);
    true
}

/// Ends any countdown, including a shot already committed and waiting to
/// fire, hiding its overlay before a new capture opens. Safe from any thread.
pub(crate) fn abort() -> bool {
    let Some(epoch) = session().abort() else {
        return false;
    };
    if let Some(timer) = TIMER.get() {
        timer.hide(epoch);
    }
    true
}

impl Timer {
    /// Shows the countdown on `display`, with the first number in place
    /// before the window appears.
    fn begin(&self, countdown: Countdown, display: u32) {
        let handle = self.overlay.clone();
        self.overlay.update(move |state, tx| {
            state.epoch = countdown.epoch;
            state.deadline = Some(countdown.deadline);
            state.remaining = countdown.seconds;
            handle.set_display(DisplayTarget::Native(NativeDisplayId::MacOS(display)));
            handle.show();
            tx.instant();
            tx.wake_after(Duration::ZERO);
        });
    }

    /// Hides the countdown only if `epoch` is still the one on screen. A
    /// newer start's update wins the race with an old cancel.
    fn hide(&self, epoch: u64) {
        hide_for(&self.overlay, epoch);
    }

    /// Hides whatever the overlay shows: a countdown whose worker could not
    /// start replaces any earlier one, so no old pill is left behind.
    fn hide_any(&self) {
        let handle = self.overlay.clone();
        self.overlay.update(move |state, tx| {
            state.stop();
            handle.hide();
            tx.instant();
        });
    }
}

fn hide_for(overlay: &OverlayHandle<TimerState>, epoch: u64) {
    let handle = overlay.clone();
    overlay.update(move |state, tx| {
        if state.epoch != epoch {
            return;
        }
        state.stop();
        handle.hide();
        tx.instant();
    });
}

/// The worker: waits without holding any lock or the main thread, then hides
/// the overlay and shoots the target it was given.
fn run(overlay: OverlayHandle<TimerState>, countdown: Countdown, target: CaptureTarget) {
    loop {
        if !session().current(countdown.epoch) {
            return;
        }
        let left = countdown.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(TICK));
    }
    if !session().claim(countdown.epoch) {
        return;
    }
    // Hide first, and wait for the window to leave the screen. The capture
    // excludes Hex's own windows as well, so a blocked event loop can only
    // delay the hide, never leak the countdown into the shot.
    let (hidden, woken) = std::sync::mpsc::sync_channel(1);
    overlay.after_hidden(move |_, _| {
        let _ = hidden.try_send(());
    });
    hide_for(&overlay, countdown.epoch);
    let _ = woken.recv_timeout(HIDE_WAIT);
    if !session().current(countdown.epoch) {
        return;
    }
    if crate::labs::screenshots() {
        super::shoot(target, Instant::now());
    }
    session().retire(countdown.epoch);
}

/// Which display holds the target: the display under the pointer for the
/// shortcut's target, the one holding an area's or window's centre, and the
/// point a display target names.
fn display_of(target: CaptureTarget) -> Option<u32> {
    let displays = scrawl_capture::screens::displays();
    let window = match target {
        CaptureTarget::Window { id } => scrawl_capture::windows::window_bounds(id),
        _ => None,
    };
    let at = point_for(target, scrawl_capture::screens::pointer(), window)?;
    screen_id(&displays, at)
}

/// Where `target` is, in global points; `window` is the live bounds of a
/// window target. An iPhone is never a still screenshot.
fn point_for(
    target: CaptureTarget,
    pointer: Option<[f64; 2]>,
    window: Option<[f64; 4]>,
) -> Option<[f64; 2]> {
    match target {
        CaptureTarget::Pointer => pointer,
        CaptureTarget::Display { at } => Some(at),
        CaptureTarget::Window { .. } => window.map(|[x, y, w, h]| [x + w * 0.5, y + h * 0.5]),
        CaptureTarget::Area { rect: [x, y, w, h] } => Some([x + w * 0.5, y + h * 0.5]),
        CaptureTarget::Phone => None,
    }
}

fn screen_id(displays: &[scrawl_capture::screens::Screen], at: [f64; 2]) -> Option<u32> {
    scrawl_capture::screens::index_at(displays, at).map(|index| displays[index].id)
}

fn poll(state: &mut TimerState, _now: f64, tx: &mut Tx) -> bool {
    let Some(deadline) = state.deadline else {
        return false;
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return false;
    }
    let remaining = seconds_left(left);
    let changed = remaining != state.remaining;
    state.remaining = remaining;
    tx.wake_after(until_next_tick(left));
    changed
}

/// The number a countdown shows with `left` to go: the next whole second,
/// and never 0 while it still shows.
fn seconds_left(left: Duration) -> u32 {
    let millis = left.as_millis().max(1);
    u32::try_from(millis.div_ceil(1000))
        .unwrap_or(u32::MAX)
        .clamp(1, MAX_SECONDS)
}

/// How long until the displayed number falls, at the next whole second.
fn until_next_tick(left: Duration) -> Duration {
    let millis = left.as_millis();
    let into = millis % 1000;
    Duration::from_millis(u64::try_from(if into == 0 { 1000 } else { into }).unwrap_or(1000))
}

fn view(state: &TimerState, cx: &mut Cx<TimerState>) -> El {
    let (w, h) = SIZE;
    if state.epoch == 0 {
        return col().key("idle").size(w, h);
    }
    let dark = cx.system_dark();
    let glassed = crate::rune_ui::glass::on();
    let k = rune_theme_opencode::kit(dark || glassed);
    let hair = 1.0 / cx.env().scale;
    let shell = row()
        .key("pill")
        .size(SHELL_W, SHELL_H)
        .px(SHELL_PX)
        .gap(SHELL_GAP)
        .center_y()
        .radius(SHELL_RADIUS);
    let shell = crate::rune_ui::glass::dress(shell, crate::rune_ui::glass::Lift::Pill, |shell| {
        let mut shell = shell.fill(k.c.bg_base).border(hair, k.c.border_weak);
        for shadow in &k.elevation.overlay {
            shell = shell.box_shadow(*shadow);
        }
        shell
    });
    let count_label = tr_fill("{}s", &state.remaining.to_string());
    let count = text(count_label.clone())
        .key("count")
        .w(COUNT_W)
        .align(Align::Center)
        .font(k.ty.ui_medium.features("'tnum' 1"))
        .color(k.c.text_base)
        .a11y_hidden();
    let cancel_button = Button::new(tr("Cancel"))
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .on_press(|_: &mut TimerState, _: &mut Tx| {
            cancel();
        })
        .build(k)
        .key("cancel")
        .hit()
        .cursor(Cursor::Pointer)
        .no_window_drag();
    let status = row()
        .key("status")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(SHELL_GAP)
        .center_y()
        .child(
            rune::icon(&rune_theme_opencode::icons::PHOTO, ICON)
                .color(k.c.icon_muted)
                .a11y_hidden(),
        )
        .child(
            text(tr("Screenshot"))
                .key("label")
                .font(k.ty.text_xsmall)
                .color(k.c.text_muted)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .a11y_hidden(),
        )
        .child(count)
        .role("timer")
        .label(format!("{} {}", tr("Screenshot"), count_label));
    col()
        .key("countdown")
        .size(w, h)
        .center()
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .child(shell.child(status).child(cancel_button))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::accesskit::Action;
    use rune::text::TextSystem;
    use rune::{Env, Runtime};

    #[test]
    fn the_number_falls_at_each_second_and_never_shows_zero() {
        assert_eq!(seconds_left(Duration::from_secs(5)), 5);
        assert_eq!(seconds_left(Duration::from_millis(4_999)), 5);
        assert_eq!(seconds_left(Duration::from_millis(4_000)), 4);
        assert_eq!(seconds_left(Duration::from_millis(1)), 1);
        assert_eq!(seconds_left(Duration::ZERO), 1, "never 0 while it shows");

        assert_eq!(
            until_next_tick(Duration::from_secs(5)),
            Duration::from_secs(1)
        );
        assert_eq!(
            until_next_tick(Duration::from_millis(4_999)),
            Duration::from_millis(999)
        );
        assert_eq!(
            until_next_tick(Duration::from_millis(1)),
            Duration::from_millis(1)
        );
        for millis in [1, 999, 1_000, 1_999, 4_001, 59_999] {
            let wait = until_next_tick(Duration::from_millis(millis));
            assert!(
                wait >= Duration::from_millis(1) && wait <= Duration::from_secs(1),
                "{millis} ms waits {wait:?}"
            );
        }
    }

    #[test]
    fn the_view_redraws_only_when_its_number_changes_and_stops_at_deadline() {
        let mut state = TimerState {
            epoch: 1,
            deadline: Some(Instant::now() + Duration::from_secs(5)),
            remaining: 5,
        };
        let mut tx = Tx::default();
        assert!(!poll(&mut state, 0.0, &mut tx));
        assert_eq!(state.remaining, 5);

        state.remaining = 2;
        assert!(poll(&mut state, 0.0, &mut tx), "a new number redraws");
        assert_eq!(state.remaining, 5);

        state.deadline = Some(Instant::now() - Duration::from_millis(1));
        state.remaining = 1;
        assert!(!poll(&mut state, 0.0, &mut tx));
        assert_eq!(state.remaining, 1, "the last frame keeps its one");
    }

    #[test]
    fn a_countdown_cancels_once_and_only_before_its_shot_is_committed() {
        let now = Instant::now();
        let mut session = Session::new();
        let first = session.begin(now, 5);
        assert!(session.active());
        assert!(session.current(first.epoch));
        assert_eq!(session.cancel(), Some(first.epoch));
        assert!(!session.active());
        assert!(!session.current(first.epoch));
        assert_eq!(
            session.cancel(),
            None,
            "a cancelled countdown has nothing left to cancel"
        );
        assert!(
            !session.claim(first.epoch),
            "a cancelled countdown never fires"
        );

        let second = session.begin(now, 3);
        assert!(session.claim(second.epoch), "the first wake fires");
        assert!(!session.active(), "the shot is committed, not waiting");
        assert_eq!(
            session.cancel(),
            None,
            "Escape cannot take back a committed shot"
        );
        assert!(!session.claim(second.epoch), "one shot per countdown");
        session.retire(second.epoch);
        assert!(!session.current(second.epoch));
    }

    #[test]
    fn aborting_a_committed_shot_stops_it_before_it_fires() {
        let now = Instant::now();
        let mut session = Session::new();
        let countdown = session.begin(now, 5);
        assert!(session.claim(countdown.epoch));
        assert_eq!(
            session.cancel(),
            None,
            "Escape still cannot take back a committed shot"
        );
        assert_eq!(session.abort(), Some(countdown.epoch));
        assert!(
            !session.current(countdown.epoch),
            "the worker sees its shot was aborted and skips the capture"
        );
        assert!(!session.claim(countdown.epoch));
        assert_eq!(session.abort(), None);

        let waiting = session.begin(now, 5);
        assert_eq!(session.abort(), Some(waiting.epoch));
        assert!(!session.current(waiting.epoch));
    }

    #[test]
    fn a_new_countdown_retires_the_previous_worker() {
        let now = Instant::now();
        let mut session = Session::new();
        let first = session.begin(now, 30);
        let second = session.begin(now, 5);
        assert!(!session.current(first.epoch));
        assert!(session.current(second.epoch));
        assert!(!session.claim(first.epoch));
        assert!(session.claim(second.epoch));
        session.retire(first.epoch);
        assert!(
            session.current(second.epoch),
            "an older worker cannot retire the new countdown"
        );
    }

    #[test]
    fn the_countdown_stays_between_two_and_ten_seconds() {
        let now = Instant::now();
        for (asked, shown) in [(0, 2), (2, 2), (3, 3), (5, 5), (10, 10), (60, 10)] {
            let countdown = Session::new().begin(now, asked);
            assert_eq!(countdown.seconds, shown, "asked for {asked}");
            assert_eq!(
                countdown.deadline,
                now + Duration::from_secs(u64::from(shown))
            );
        }
    }

    fn screen(id: u32, frame: [f64; 4]) -> scrawl_capture::screens::Screen {
        scrawl_capture::screens::Screen {
            id,
            frame,
            visible: frame,
            scale: 2.0,
            safe_top: 0.0,
        }
    }

    #[test]
    fn the_countdown_rests_on_the_display_the_shot_comes_from() {
        let displays = [
            screen(1, [0.0, 0.0, 1_440.0, 900.0]),
            screen(2, [1_440.0, 0.0, 1_920.0, 1_080.0]),
        ];
        let area = CaptureTarget::Area {
            rect: [1_500.0, 100.0, 200.0, 100.0],
        };
        assert_eq!(point_for(area, None, None), Some([1_600.0, 150.0]));
        assert_eq!(screen_id(&displays, [1_600.0, 150.0]), Some(2));

        let window = CaptureTarget::Window { id: 7 };
        assert_eq!(
            point_for(window, None, Some([100.0, 100.0, 300.0, 200.0])),
            Some([250.0, 200.0]),
            "a window counts by its centre"
        );
        assert_eq!(screen_id(&displays, [250.0, 200.0]), Some(1));
        assert_eq!(
            point_for(window, None, None),
            None,
            "a window that closed has no display"
        );

        assert_eq!(
            point_for(CaptureTarget::Display { at: [10.0, 20.0] }, None, None),
            Some([10.0, 20.0])
        );
        assert_eq!(
            point_for(CaptureTarget::Pointer, Some([1_500.0, 50.0]), None),
            Some([1_500.0, 50.0])
        );
        assert_eq!(
            point_for(CaptureTarget::Phone, Some([1.0, 1.0]), None),
            None,
            "a screenshot is never of an iPhone"
        );
        assert_eq!(point_for(CaptureTarget::Pointer, None, None), None);
    }

    #[test]
    fn the_countdown_passes_clicks_through_but_for_cancel_and_stays_out_of_captures() {
        let spec = spec();
        assert_eq!(spec.size, SIZE);
        assert!(spec.interactive);
        assert_eq!(spec.edge, ScreenEdge::Bottom);
        assert_eq!(spec.margin, BOTTOM_MARGIN);
        assert_eq!(spec.align, Align::Center);
        assert!(
            spec.options.exclude_from_capture,
            "the countdown is never in the shot"
        );
        assert_eq!(spec.options.input, OverlayInput::Regions);
        assert_eq!(spec.options.keys, KeyPolicy::None);
        assert_eq!(spec.options.level, OverlayLevel::AboveStatus);
    }

    fn node<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if value.get("key").and_then(serde_json::Value::as_str) == Some(key) {
            return Some(value);
        }
        value
            .get("children")
            .and_then(serde_json::Value::as_array)
            .and_then(|children| children.iter().find_map(|child| node(child, key)))
    }

    #[test]
    fn the_cancel_button_and_the_number_are_named_for_screen_readers() {
        let state = TimerState {
            epoch: 1,
            deadline: Some(Instant::now() + Duration::from_secs(5)),
            remaining: 5,
        };
        let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = Runtime::with_text(state, view, SIZE, Env::new(true, 2.0), text);
        rt.settle_all();
        rt.frame(0.0);
        let tree = rt.accessibility_json();

        let timer = node(&tree, "status").expect("the countdown is in the tree");
        assert_eq!(timer["role"].as_str(), Some("timer"));
        assert!(
            timer["name"].as_str().unwrap_or_default().contains('5'),
            "the countdown names its number: {timer}"
        );

        let cancel = node(&tree, "cancel").expect("Cancel is in the tree");
        assert_eq!(cancel["role"].as_str(), Some("button"));
        assert!(
            !cancel["name"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .is_empty(),
            "the cancel button has a name: {cancel}"
        );
        assert!(
            rt.accessibility_action("cancel", Action::Click, None),
            "assistive technology can cancel the countdown"
        );
    }
}
