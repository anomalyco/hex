//! The live text plate (Labs): one click-through line
//! beside the recording HUD with what the dictation has said so far, on
//! every OS. It shows while a recording has text and hides when the
//! recording ends ([`crate::dictation::live_text`]); `rune_hud` says where the HUD is,
//! so the plate sits just past it, on the HUD's screen. A failed dictation
//! reuses the same plate for a wrapped message saying why, for a few seconds
//! or until the next capture, and a long dictation's first cancel press for
//! the line asking for a second press.
//!
//! The overlay is prewarmed: macOS keeps it drawn while hidden and refreshes
//! it before a reveal, so it never reappears with the last dictation's
//! words for a frame.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rune::{
    Anim, Cx, El, OverlayHandle, OverlayOptions, OverlayPlacement, OverlaySpec, ScreenEdge, row,
    text,
};

use super::controls::Paint;
use crate::transcription::engine::Partial;

/// The overlay's size: room for about a dozen words on one line.
pub(crate) const SIZE: (f32, f32) = (560.0, 44.0);
/// The plate's height inside the overlay.
const PLATE_H: f32 = 32.0;
/// How long a single-line failure notice stays beside the HUD.
const FAILURE_VISIBLE: Duration = Duration::from_secs(6);
/// The longest a multi-line failure notice stays beside the HUD.
const FAILURE_MAX_VISIBLE: Duration = Duration::from_secs(12);
/// Each wrapped failure line after the first adds this much reading time.
const FAILURE_LINE_TIME: Duration = Duration::from_millis(1_500);
/// Failure notices wrap to at most this many lines, never filling the screen.
const FAILURE_MAX_LINES: usize = 6;
/// The tallest the failure overlay may grow, with a little slack for line height.
const FAILURE_MAX_HEIGHT: f32 = 168.0;
/// The room around the plate's content vertically, as the plate hugs it.
const PLATE_PAD_Y: f32 = 8.0;
/// The overlay's room around the plate, across its height. Live words keep
/// the original 44 pt window with a 32 pt plate centered inside it.
const PAD: f32 = (SIZE.1 - PLATE_H) / 2.0;
/// The horizontal inset between the overlay edge and the plate.
const ROOT_PAD_X: f32 = 4.0;
/// The plate's horizontal inset.
const PLATE_PAD_X: f32 = 14.0;
/// The width available to wrapped failure text inside the plate.
const FAILURE_TEXT_W: f32 = SIZE.0 - 2.0 * ROOT_PAD_X - 2.0 * PLATE_PAD_X;

#[derive(Default)]
pub(crate) struct Plate {
    stable: String,
    tentative: String,
    /// Why the last dictation failed, shown instead of the live words while
    /// it lasts.
    failure: Option<String>,
    /// Whether live words are being published (a recording is showing text).
    live: bool,
    /// Whether the overlay is on screen. Every change happens in an overlay
    /// update, in queue order, so a queued hide cannot race a newer notice.
    shown: bool,
}

impl Plate {
    fn set_words(&mut self, stable: String, tentative: String) {
        self.stable = stable;
        self.tentative = tentative;
        self.live = true;
    }

    /// The recording stopped publishing words. Its last words stay drawn
    /// while the plate fades.
    fn words_ended(&mut self) {
        self.live = false;
    }

    fn show_failure(&mut self, message: String) {
        self.failure = Some(message);
    }

    fn take_failure(&mut self) -> bool {
        self.failure.take().is_some()
    }

    fn mark_shown(&mut self, shown: bool) {
        self.shown = shown;
    }

    /// Nothing live or failed remains to justify the plate.
    fn should_hide(&self) -> bool {
        !self.live && self.failure.is_none()
    }
}

/// A failure notice's message and deadline, kept apart from the drawn plate
/// so a timer thread can dismiss it without the live text's state.
#[derive(Default)]
struct FailureNotice {
    message: Option<String>,
    expires_at: Option<Instant>,
}

impl FailureNotice {
    /// Replaces any notice with `message` until `visible` from `now`;
    /// returns the new deadline.
    fn show(&mut self, message: String, now: Instant, visible: Duration) -> Instant {
        self.message = Some(message);
        let deadline = now + visible;
        self.expires_at = Some(deadline);
        deadline
    }

    /// A new capture dismisses the notice at once; whether one was showing.
    fn capture_started(&mut self) -> bool {
        self.expires_at = None;
        self.message.take().is_some()
    }

    /// Dismisses a notice whose own deadline is due; whether it was showing.
    fn expire(&mut self, deadline: Instant, now: Instant) -> bool {
        if self.expires_at != Some(deadline) || now < deadline {
            return false;
        }
        self.expires_at = None;
        self.message.take().is_some()
    }
}

/// Where the plate starts, just past the HUD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Spot {
    /// This far from the edge that the HUD is on, on the HUD's display
    /// (`rune_hud::display`).
    Edge(ScreenEdge, f32),
    /// At `y` in Rune's global space (points from the primary display's
    /// top-left, y down), centred on `x`; the plate hangs down from `y`
    /// when `below`, else rises from it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Global { x: f32, y: f32, below: bool },
}

/// A failure message's wrapped line count, text height, and overlay height.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FailureLayout {
    lines: usize,
    text_height: f32,
    window_height: f32,
}

fn failure_layout(message: &str) -> FailureLayout {
    let style = rune_theme_opencode::kit(false).ty.ui;
    let line_height = style.line_px();
    let (_, measured) = rune::text::measure(message, &[], style, Some(FAILURE_TEXT_W));
    let text_height = measured
        .min(line_height * FAILURE_MAX_LINES as f32)
        .max(line_height);
    let lines = ((text_height / line_height).ceil() as usize).clamp(1, FAILURE_MAX_LINES);
    let plate_height = (text_height + 2.0 * PLATE_PAD_Y).max(PLATE_H);
    FailureLayout {
        lines,
        text_height,
        window_height: (plate_height + 2.0 * PAD).min(FAILURE_MAX_HEIGHT),
    }
}

/// A failure notice's reading time grows with its wrapped lines, from six to
/// twelve seconds.
fn failure_visible(lines: usize) -> Duration {
    let extra = FAILURE_LINE_TIME * lines.saturating_sub(1).min(u32::MAX as usize) as u32;
    (FAILURE_VISIBLE + extra).min(FAILURE_MAX_VISIBLE)
}

impl Spot {
    /// The overlay's placement for a plate of `height` to start at this spot.
    fn placement(self, height: f32) -> OverlayPlacement {
        match self {
            Self::Edge(edge, margin) => OverlayPlacement::Edge {
                edge,
                margin: margin - PAD,
                align: rune::Align::Center,
                inset: 0.0,
            },
            Self::Global { x, y, below } => OverlayPlacement::Rect {
                x: x - SIZE.0 / 2.0,
                y: if below { y - PAD } else { y - height + PAD },
                width: SIZE.0,
                height,
            },
        }
    }

    /// Places `overlay` for a plate of `height` to start at this spot.
    fn apply(self, overlay: &OverlayHandle<Plate>, height: f32) {
        // Off macOS the HUD is placed with `place`, which picks the display
        // again and measures from the same edge of its work area (above the
        // Windows taskbar), so the plate is placed the same way and never
        // lands under the HUD (#797).
        #[cfg(not(target_os = "macos"))]
        if let Self::Edge(edge, margin) = self {
            overlay.place(edge, margin - PAD);
            return;
        }
        overlay.set_placement(Some(self.placement(height)));
    }
}

/// The plate's overlay, once installed.
static LIVE: std::sync::OnceLock<rune::OverlayHandle<Plate>> = std::sync::OnceLock::new();

/// Whether a non-blank partial has been queued since the last words-ended
/// update. It lets that update be skipped while nothing was ever shown,
/// without deciding visibility outside the overlay's queue.
static WORDS: AtomicBool = AtomicBool::new(false);

/// Where the plate goes, kept for a failure notice that appears after
/// installation.
static PLACE: OnceLock<Place> = OnceLock::new();

/// The current failure notice, which a timer thread dismisses.
static NOTICE: Mutex<FailureNotice> = Mutex::new(FailureNotice {
    message: None,
    expires_at: None,
});

/// The timer thread's queue: each newer notice's deadline supersedes the
/// one before it.
static TIMER: OnceLock<Sender<Instant>> = OnceLock::new();

fn notice() -> std::sync::MutexGuard<'static, FailureNotice> {
    NOTICE.lock().unwrap_or_else(|error| error.into_inner())
}

/// Moves a shown plate to the display under the pointer when it changed
/// (`rune_hud`'s follow, #807).
#[cfg(not(target_os = "macos"))]
pub(crate) fn refollow_pointer() {
    if let Some(overlay) = LIVE.get() {
        overlay.refollow_pointer();
    }
}

/// Where the plate goes. Called on the app's thread each time the plate
/// appears, so it may read the screen.
pub(crate) type Place = fn() -> Spot;

/// Adds the plate to the app. It shows while a dictation publishes its text
/// (Labs › Live text) or while a failure notice explains a failed dictation,
/// applied at once. It's always prewarmed, since Labs › Live text may be
/// turned on after launch and an unprewarmed plate reappears for a frame with
/// the last dictation's words (#1075).
pub(crate) fn install<S: 'static>(app: &mut rune::App<S>, place: Place) {
    let spec = OverlaySpec::new("Hex live text", SIZE, view)
        // Live words stay 560 x 44; failure plates grow to fit wrapped text.
        .fit_content_height()
        .max_size((SIZE.0, FAILURE_MAX_HEIGHT))
        // Placed for real each time it appears.
        .edge(ScreenEdge::Top)
        .margin(0.0)
        .align(rune::Align::Center)
        .inset(0.0)
        .interactive(false)
        .options(OverlayOptions {
            prewarm: true,
            #[cfg(not(target_os = "macos"))]
            display: crate::rune_hud::display(),
            ..Default::default()
        })
        // Hidden, it holds no GPU surface (nor, on Windows, a window), so it
        // never passes for a game to capture tools (#1308).
        .frame_latency(1)
        .release_gpu_when_hidden();
    let overlay = app.overlay(spec, Plate::default());
    let _ = LIVE.set(overlay.clone());
    let _ = PLACE.set(place);
    crate::dictation::live_text::watch(move |partial| {
        let partial = partial.filter(|partial| !is_blank(partial));
        let Some(Partial { stable, tentative }) = partial.cloned() else {
            // Nothing was published since the last end and no notice is up:
            // this is a no-op, and skipping it keeps a dictation that never
            // showed text off the update queue.
            let words = WORDS.swap(false, Ordering::AcqRel);
            let notice_up = notice().message.is_some();
            if !words && !notice_up {
                return;
            }
            let handle = overlay.clone();
            overlay.update(move |plate, _| {
                plate.words_ended();
                if plate.should_hide() && plate.shown {
                    // Hidden from the same queue that shows it, so a recording
                    // that ends as its plate appears never leaves it showing.
                    // Its last words stay while it fades (macOS and Windows);
                    // the next appearance replaces them first.
                    handle.fade_out(FADE);
                    plate.mark_shown(false);
                }
            });
            return;
        };
        WORDS.store(true, Ordering::Release);
        let handle = overlay.clone();
        overlay.update(move |plate, tx| {
            plate.set_words(stable, tentative);
            tx.instant();
            if plate.failure.is_none() && !plate.shown {
                // Placed and shown after the new words, so it appears
                // where it belongs with them already drawn.
                place().apply(&handle, SIZE.1);
                handle.show();
                plate.mark_shown(true);
            }
        });
    });
}

/// Shows `message` as a wrapped notice beside the HUD for a reading time
/// based on its line count, replacing any live words until it leaves or a new
/// capture starts.
pub(crate) fn show_failure(message: &str) {
    let message = crate::desktop::activity::failure_explanation(message);
    let layout = failure_layout(&message);
    show_for(
        &message,
        failure_visible(layout.lines),
        layout.window_height,
    );
}

/// Shows `message` on the same plate for `visible`, so a first cancel press
/// says the next one discards the dictation.
pub(crate) fn show_notice(message: String, visible: Duration) {
    let height = failure_layout(&message).window_height;
    show_for(&message, visible, height);
}

fn show_for(message: &str, visible: Duration, height: f32) {
    let (Some(overlay), Some(place)) = (LIVE.get(), PLACE.get().copied()) else {
        return;
    };
    let message = message.to_owned();
    let deadline = notice().show(message.clone(), Instant::now(), visible);
    schedule(deadline);
    let handle = overlay.clone();
    overlay.update(move |plate, tx| {
        plate.show_failure(message);
        tx.instant();
        place().apply(&handle, height);
        if !plate.shown {
            handle.show();
            plate.mark_shown(true);
        }
    });
}

/// Hides a failure notice at once when a new capture starts; live words
/// already on the plate stay.
pub(crate) fn capture_started() {
    dismiss_notice();
}

/// Hides a failure notice at once, as a confirmed cancel does.
pub(crate) fn dismiss_failure() {
    dismiss_notice();
}

fn dismiss_notice() {
    let cleared = { notice().capture_started() };
    if !cleared {
        return;
    }
    let Some(overlay) = LIVE.get() else {
        return;
    };
    let handle = overlay.clone();
    overlay.update(move |plate, tx| {
        // A failure that arrived after this dismissal keeps its notice.
        if notice().message.is_some() {
            return;
        }
        if plate.take_failure() {
            tx.instant();
            if plate.shown
                && let Some(place) = PLACE.get().copied()
            {
                place().apply(&handle, SIZE.1);
            }
        }
        if plate.should_hide() && plate.shown {
            handle.fade_out(FADE);
            plate.mark_shown(false);
        }
    });
}

/// Queues `deadline` to the timer thread, starting it on the first notice so
/// a Hex with the lab off runs no notice thread.
fn schedule(deadline: Instant) {
    let sender = TIMER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("hex-failure-notice".into())
            .spawn(move || run_timer(receiver));
        sender
    });
    let _ = sender.send(deadline);
}

fn run_timer(receiver: Receiver<Instant>) {
    while let Ok(mut deadline) = receiver.recv() {
        loop {
            let now = Instant::now();
            if now >= deadline {
                hide_expired(deadline);
                break;
            }
            match receiver.recv_timeout(deadline - now) {
                Ok(newer) => deadline = newer,
                Err(RecvTimeoutError::Timeout) => {
                    hide_expired(deadline);
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

fn hide_expired(deadline: Instant) {
    let expired = { notice().expire(deadline, Instant::now()) };
    if !expired {
        return;
    }
    let Some(overlay) = LIVE.get() else {
        return;
    };
    let handle = overlay.clone();
    overlay.update(move |plate, tx| {
        // A failure that arrived after this deadline keeps its notice.
        if notice().message.is_some() {
            return;
        }
        if plate.take_failure() {
            tx.instant();
            if plate.shown
                && let Some(place) = PLACE.get().copied()
            {
                place().apply(&handle, SIZE.1);
            }
        }
        if plate.should_hide() && plate.shown {
            handle.fade_out(FADE);
            plate.mark_shown(false);
        }
    });
}

/// How long the plate fades out once a dictation stops publishing.
const FADE: Duration = Duration::from_millis(150);

/// The model's first update often has no words yet.
fn is_blank(partial: &Partial) -> bool {
    partial.stable.trim().is_empty() && partial.tentative.trim().is_empty()
}

/// About one space of the plate's font, between right-to-left stable and
/// tentative words.
const RTL_SPACE: f32 = 4.0;

/// Whether the line's first strong letter is right-to-left (Hebrew, Arabic,
/// Persian, Syriac, Thaana, N'Ko, and their presentation forms).
fn is_right_to_left(stable: &str, tentative: &str) -> bool {
    stable
        .chars()
        .chain(tentative.chars())
        .find(|c| c.is_alphabetic() || is_rtl_letter(*c))
        .is_some_and(is_rtl_letter)
}

fn is_rtl_letter(c: char) -> bool {
    matches!(
        c,
        '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
    )
}

fn plate(p: &Paint, line: El) -> El {
    let c = &p.k.c;
    row()
        .key("plate")
        .h(PLATE_H)
        .max_w(SIZE.0 - 2.0 * ROOT_PAD_X)
        .px(PLATE_PAD_X)
        .center_y()
        .radius(PLATE_H / 2.0)
        .fill(c.bg_base)
        .border(p.hair, c.border_base)
        .child(line)
}

fn failure_plate(p: &Paint, message: &str) -> El {
    let c = &p.k.c;
    row()
        .key("plate")
        .min_h(PLATE_H)
        .max_w(SIZE.0 - 2.0 * ROOT_PAD_X)
        .px(PLATE_PAD_X)
        .py(PLATE_PAD_Y)
        .center_y()
        .radius(PLATE_H / 2.0)
        .fill(c.bg_base)
        .border(p.hair, c.border_base)
        .child(
            text(message.to_owned())
                .key("failure")
                .max_w(FAILURE_TEXT_W)
                .min_w(0.0)
                .wrap()
                .max_lines(FAILURE_MAX_LINES)
                .font(p.k.ty.ui)
                .color(p.danger()),
        )
}

fn view(plate_state: &Plate, cx: &mut Cx<Plate>) -> El {
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    let root = row()
        .key("live-text")
        .w_full()
        .py(PAD)
        .center()
        .px(ROOT_PAD_X)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    if let Some(failure) = &plate_state.failure {
        return root.child(failure_plate(&p, failure));
    }
    if plate_state.stable.trim().is_empty() && plate_state.tentative.trim().is_empty() {
        return root;
    }
    // The newest words stay in view: the start gives way with "…".
    let stable = text(plate_state.stable.trim().to_owned())
        .key("stable")
        .truncate_head()
        .font(p.k.ty.ui)
        .color(p.text());
    let rtl = is_right_to_left(&plate_state.stable, &plate_state.tentative);
    let tentative = (!plate_state.tentative.trim().is_empty()).then(|| {
        let words = text(if rtl {
            // A leading space would sit on the right-to-left line's far
            // (right) side; the gap goes between the words instead.
            plate_state.tentative.trim().to_owned()
        } else {
            plate_state.tentative.clone()
        })
        .key("tentative")
        .truncate()
        .font(p.k.ty.ui)
        .color(p.faint());
        let spaced = rtl
            && !plate_state.stable.trim().is_empty()
            && plate_state.tentative.starts_with(char::is_whitespace);
        if spaced { words.mr(RTL_SPACE) } else { words }
    });
    let line = row().key("line").min_w(0.0).shrink();
    // Right-to-left, the newer (tentative) words read after the stable ones,
    // so they sit to their left.
    let line = if rtl {
        line.children(tentative).child(stable)
    } else {
        line.child(stable).children(tentative)
    };
    root.child(plate(&p, line))
}

#[cfg(test)]
mod tests {
    use rune::Runtime;
    use rune::text::TextSystem;

    use super::*;

    const SHORT: &str = "So the plan for today";
    const LONG: &str = "So the plan for today is to finish the release notes, then check the \
        streaming numbers on the M4, and after lunch we can review the onboarding flow together";
    const HEBREW: &str = "אז התוכנית להיום";

    #[test]
    fn a_failure_notice_lasts_six_seconds() {
        let start = Instant::now();
        let mut notice = FailureNotice::default();
        let deadline = notice.show(
            "No microphone is available. Connect a microphone.".into(),
            start,
            FAILURE_VISIBLE,
        );
        assert_eq!(
            notice.message.as_deref(),
            Some("No microphone is available. Connect a microphone.")
        );
        assert!(!notice.expire(deadline, start + FAILURE_VISIBLE - Duration::from_millis(1)));
        assert!(notice.expire(deadline, start + FAILURE_VISIBLE));
        assert_eq!(notice.message, None);
    }

    #[test]
    fn a_new_capture_dismisses_a_failure_notice_at_once() {
        let start = Instant::now();
        let mut notice = FailureNotice::default();
        let deadline = notice.show("Could not open microphone".into(), start, FAILURE_VISIBLE);
        assert!(notice.capture_started());
        assert_eq!(notice.message, None);
        assert!(!notice.capture_started());
        assert!(
            !notice.expire(deadline, start + FAILURE_VISIBLE),
            "the old deadline cannot dismiss a later notice"
        );
    }

    #[test]
    fn only_a_notices_own_deadline_dismisses_it() {
        let start = Instant::now();
        let mut notice = FailureNotice::default();
        let older = notice.show("first".into(), start, FAILURE_VISIBLE);
        let newer = notice.show(
            "second".into(),
            start + Duration::from_secs(1),
            FAILURE_VISIBLE,
        );
        assert!(!notice.expire(older, start + FAILURE_VISIBLE));
        assert_eq!(notice.message.as_deref(), Some("second"));
        assert!(notice.expire(newer, start + Duration::from_secs(1) + FAILURE_VISIBLE));
        assert_eq!(notice.message, None);
    }

    fn runtime(stable: &str, tentative: &str, dark: bool) -> Runtime<Plate> {
        runtime_plate(
            Plate {
                stable: stable.into(),
                tentative: tentative.into(),
                ..Plate::default()
            },
            dark,
        )
    }

    fn runtime_plate(plate: Plate, dark: bool) -> Runtime<Plate> {
        let size = plate.failure.as_deref().map_or(SIZE, |message| {
            (SIZE.0, failure_layout(message).window_height)
        });
        let mut rt = crate::rune_ui::offscreen::runtime(
            plate,
            view,
            size,
            rune::Env {
                system_dark: dark,
                scale: 2.0,
            },
            TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.settle_all();
        rt.frame(0.0);
        rt
    }

    fn rect(rt: &Runtime<Plate>, key: &str) -> Option<[f32; 4]> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    }

    #[test]
    fn a_short_line_hugs_its_words_in_the_middle() {
        let rt = runtime(SHORT, "", false);
        let [x, y, w, h] = rect(&rt, "plate").expect("the plate draws");
        assert!(w < SIZE.0 / 2.0, "the plate hugs a short line: {w}");
        assert!((x + w / 2.0 - SIZE.0 / 2.0).abs() < 1.0, "centred: {x} {w}");
        assert!((y + h / 2.0 - SIZE.1 / 2.0).abs() < 1.0, "centred: {y} {h}");
        assert!(rect(&rt, "tentative").is_none());
    }

    #[test]
    fn a_long_line_stays_inside_the_overlay_on_one_line() {
        for tentative in ["", " together with the team"] {
            let rt = runtime(LONG, tentative, true);
            let [x, _, w, h] = rect(&rt, "plate").unwrap();
            assert!(x >= 0.0 && x + w <= SIZE.0, "inside: {x} {w}");
            assert_eq!(h, PLATE_H);
            let [line_x, _, line_w, _] = rect(&rt, "line").unwrap();
            assert!(
                line_x + line_w <= x + w,
                "the words fit the plate: {line_x} {line_w}"
            );
            let [_, _, _, line] = rect(&rt, "stable").unwrap();
            assert!(line < PLATE_H, "one line: {line}");
            assert_eq!(rect(&rt, "tentative").is_some(), !tentative.is_empty());
        }
    }

    #[test]
    fn tentative_words_follow_the_stable_ones_in_reading_order() {
        let rt = runtime(SHORT, " is to finish", false);
        let [sx, _, sw, _] = rect(&rt, "stable").unwrap();
        let [tx, _, _, _] = rect(&rt, "tentative").unwrap();
        assert!(tx >= sx + sw - 0.5, "left to right: {sx} {sw} {tx}");

        let rt = runtime(HEBREW, " והיום", false);
        let [sx, _, _, _] = rect(&rt, "stable").unwrap();
        let [tx, _, tw, _] = rect(&rt, "tentative").unwrap();
        assert!(tx + tw < sx, "right to left, after a space: {tx} {tw} {sx}");

        assert!(is_right_to_left(HEBREW, ""));
        assert!(is_right_to_left("  ", " مرحبا"));
        assert!(!is_right_to_left(SHORT, " שלום"));
        assert!(!is_right_to_left("", ""));
    }

    #[test]
    fn a_spot_places_the_plate_just_past_the_hud() {
        assert_eq!(
            Spot::Edge(ScreenEdge::Bottom, 50.0).placement(SIZE.1),
            OverlayPlacement::Edge {
                edge: ScreenEdge::Bottom,
                margin: 50.0 - PAD,
                align: rune::Align::Center,
                inset: 0.0,
            }
        );
        let rect = |below, height| match (Spot::Global {
            x: 700.0,
            y: 100.0,
            below,
        })
        .placement(height)
        {
            OverlayPlacement::Rect { x, y, width, .. } => (x, y, width),
            other => panic!("{other:?}"),
        };
        // Centred on the HUD; the plate's top edge at the spot when hanging
        // below it, its bottom edge at the spot when rising above it.
        assert_eq!(
            rect(true, SIZE.1),
            (700.0 - SIZE.0 / 2.0, 100.0 - PAD, SIZE.0)
        );
        let one_line = PLATE_H + 2.0 * PLATE_PAD_Y + 2.0 * PAD;
        assert_eq!(
            rect(false, one_line),
            (700.0 - SIZE.0 / 2.0, 100.0 - one_line + PAD, SIZE.0)
        );
        let rect_live = |below| match (Spot::Global {
            x: 700.0,
            y: 100.0,
            below,
        })
        .placement(SIZE.1)
        {
            OverlayPlacement::Rect { x, y, width, .. } => (x, y, width),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            rect_live(false),
            (700.0 - SIZE.0 / 2.0, 100.0 - PAD - PLATE_H, SIZE.0)
        );
        let multi = failure_layout("Remote transcription: one\ntwo\nthree\nfour\nfive\nsix");
        assert!(multi.window_height > SIZE.1);
        assert_eq!(
            rect(false, multi.window_height),
            (
                700.0 - SIZE.0 / 2.0,
                100.0 - multi.window_height + PAD,
                SIZE.0
            )
        );
    }

    #[test]
    fn a_failure_arriving_after_a_queued_words_end_stays_visible() {
        let mut plate = Plate::default();
        plate.set_words("old words".into(), String::new());
        plate.mark_shown(true);

        // A queued words-ended update runs first and would hide an empty
        // plate, but the failure queued behind it brings the plate back.
        plate.words_ended();
        assert!(plate.should_hide());
        plate.show_failure("No microphone is available.".into());
        assert!(!plate.should_hide());
        assert_eq!(plate.stable, "old words", "the old words stay for the fade");

        // Once the notice is up, a later words end cannot hide it.
        plate.words_ended();
        assert!(!plate.should_hide());
        assert!(plate.take_failure());
        assert!(plate.should_hide());
        plate.mark_shown(false);
    }

    #[test]
    fn a_failure_notice_takes_the_plate_from_the_live_words() {
        let rt = runtime_plate(
            Plate {
                stable: SHORT.into(),
                tentative: " and then".into(),
                failure: Some("No microphone is available. Connect a microphone.".into()),
                ..Plate::default()
            },
            false,
        );
        assert!(rect(&rt, "plate").is_some());
        assert!(rect(&rt, "failure").is_some());
        assert!(rect(&rt, "stable").is_none());
        assert!(rect(&rt, "tentative").is_none());
    }

    #[test]
    fn a_long_failure_wraps_inside_its_plate_and_a_plate_hugs_its_lines() {
        let message = "Remote transcription: OpenCode does not support /api/experimental/generate/transcription (HTTP 404). Update OpenCode or check the server URL, then try the dictation again. If the server is behind a proxy, make sure it forwards POST requests and allows the configured host.";
        let layout = failure_layout(message);
        assert!(
            layout.lines > 1 && layout.lines <= FAILURE_MAX_LINES,
            "{layout:?}"
        );
        let rt = runtime_plate(
            Plate {
                failure: Some(message.into()),
                ..Plate::default()
            },
            false,
        );
        let [px, _, pw, ph] = rect(&rt, "plate").unwrap();
        let [fx, _, fw, fh] = rect(&rt, "failure").unwrap();
        assert!(
            pw <= SIZE.0 - 2.0 * ROOT_PAD_X + 0.5,
            "plate fits the overlay: {pw}"
        );
        assert!(
            fx >= px && fx + fw <= px + pw + 0.5,
            "text inside the plate: plate=({px},{pw}) failure=({fx},{fw})"
        );
        assert!(ph > PLATE_H, "plate hugs wrapped lines: {ph}");
        assert!(
            ph <= layout.window_height - 2.0 * PAD + 1.0,
            "plate height {ph} vs window {}",
            layout.window_height
        );
        let line = rune_theme_opencode::kit(false).ty.ui.line_px();
        assert!(fh >= line * 1.9, "more than one line of text: {fh}");
        assert!(
            fh <= line * FAILURE_MAX_LINES as f32 + 1.0,
            "capped at six lines: {fh}"
        );
        assert!((ph - layout.window_height).abs() <= 2.0 * PAD + 1.0);

        let enormous = format!("{message} {message} {message} {message}");
        let capped = runtime_plate(
            Plate {
                failure: Some(enormous.clone()),
                ..Plate::default()
            },
            false,
        );
        let [_, _, _, ch] = rect(&capped, "failure").unwrap();
        assert!(
            ch <= line * FAILURE_MAX_LINES as f32 + 1.0,
            "max_lines caps the text: {ch}"
        );
        let [_, _, _, ph] = rect(&capped, "plate").unwrap();
        assert!(
            ph <= FAILURE_MAX_HEIGHT,
            "overlay never fills the screen: {ph}"
        );
    }

    #[test]
    fn no_words_draw_nothing() {
        let rt = runtime("  ", "", false);
        assert!(rect(&rt, "plate").is_none());
        let blank = |stable: &str, tentative: &str| {
            is_blank(&Partial {
                stable: stable.into(),
                tentative: tentative.into(),
            })
        };
        assert!(blank("", ""));
        assert!(blank("  ", " "));
        assert!(!blank("", " so"));
        assert!(!blank("so", ""));
    }

    /// Renders the plate to `HEX_LIVE_TEXT_SNAPS/live-text-*.png` in both
    /// appearances, to look at.
    #[test]
    #[ignore = "set HEX_LIVE_TEXT_SNAPS to a folder; needs a GPU"]
    fn snapshots() {
        let folder = std::path::PathBuf::from(std::env::var("HEX_LIVE_TEXT_SNAPS").unwrap());
        let gpu = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None).unwrap();
        for (name, stable, tentative) in [
            ("short", SHORT, ""),
            ("long", LONG, ""),
            ("tentative", SHORT, " is to finish"),
            ("rtl", HEBREW, " והיום"),
        ] {
            for dark in [false, true] {
                let mut rt = runtime(stable, tentative, dark);
                let (w, h) = ((SIZE.0 * 2.0) as u32, (SIZE.1 * 2.0) as u32);
                let mut renderer = crate::rune_ui::offscreen::renderer(&gpu.device);
                let target = crate::rune_ui::offscreen::target(&gpu.device, w, h);
                renderer.upload_images(&gpu.device, &gpu.queue, &mut rt.images);
                renderer.prepare(
                    &gpu.device,
                    &gpu.queue,
                    &mut rt.text.atlas,
                    &rt.instances,
                    (w, h),
                );
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                // A desktop grey behind the clear overlay.
                let backdrop = if dark { 0.08 } else { 0.62 };
                renderer.draw(
                    &mut encoder,
                    &target.view,
                    [backdrop, backdrop, backdrop, 1.0],
                );
                target.copy(&mut encoder);
                gpu.queue.submit([encoder.finish()]);
                let theme = if dark { "dark" } else { "light" };
                let path = folder.join(format!("live-text-{name}-{theme}.png"));
                rune::render::write_png(&path, w, h, &target.read(&gpu.device)).unwrap();
            }
        }
    }
}
