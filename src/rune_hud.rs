//! The dictation HUD on every OS: a click-through Rune overlay whose
//! compositor steps `dictation_indicator`'s model on Rune's frame clock (the
//! display's refresh on macOS) and draws Dot scope on the GPU with
//! `rune_hud.wgsl`. The overlay never takes
//! focus or a click: a nonactivating panel on macOS, a layer-shell surface on
//! Wayland, an override-redirect window on X11, and a topmost tool window
//! that never activates on Windows.
//!
//! Listeners report through [`HudSender`], which never waits: each event is
//! an overlay update, applied on the event thread before the next frame.
//!
//! The Sounds sheet draws its preview of the HUD with the same [`Painter`].

pub(crate) mod classic;
/// Where the HUD sits beside the meeting capsules and Annotate's surfaces.
mod dock;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod dot_scope;
mod hover_lock;
#[cfg(any(target_os = "macos", test))]
pub(crate) use hover_lock::pointer_over_hud;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod hud_placement;
mod painter;
pub(crate) use painter::Painter;
use painter::clear_pass;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::{activation_policy_changed, pointer_screen, screen_by_id, screen_number};
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod rehome;
pub(crate) mod spring;
/// Windows' first-frame watch and its failure backoff; see its module docs.
mod watch;
/// Windows' own HUD frame pacing; see its module docs.
#[cfg(any(target_os = "windows", test))]
mod windows_pacing;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::compose::{Compositor, Frame};
use rune::{OverlayHandle, OverlayOptions, OverlaySpec, ScreenEdge};

use crate::app_settings::IndicatorPosition;
use crate::dictation::indicator::{DictationIndicatorEvent, DotFrame, IndicatorModel};
use crate::rune_hud::dot_scope::MAX_DOTS;
use crate::rune_hud::hud_placement::{ISLAND_INSET, ISLAND_PAD, Island, Layout};
use crate::rune_ui::live_text::Spot;
#[cfg(target_os = "windows")]
use watch::{FirstFrameCheck, Watch};

#[cfg(target_os = "macos")]
pub(crate) use macos::DictationIndicatorUi;

pub(crate) type HudEvent = DictationIndicatorEvent;

/// The window's margin from the top or bottom edge on Linux and Windows.
#[cfg(not(target_os = "macos"))]
pub(crate) const TOP_OFFSET: f32 = 12.0;
#[cfg(not(target_os = "macos"))]
pub(crate) const BOTTOM_OFFSET: f32 = 24.0;
/// The HUD window: room for Dot scope's widest plate and drop shadow, and
/// on macOS for an island grown out of the widest notch.
#[cfg(target_os = "macos")]
pub(crate) const WINDOW: (f32, f32) = (320.0, 128.0);
#[cfg(not(target_os = "macos"))]
pub(crate) const WINDOW: (f32, f32) = (304.0, 80.0);
/// The notch's own bottom corner radius, which the island starts from.
const NOTCH_RADIUS: f32 = 8.0;
/// The open island's bottom corner radius.
const ISLAND_RADIUS: f32 = 18.0;
/// The notch indicator's bottom corner radius once its ears are out.
const EARS_RADIUS: f32 = 14.0;

/// The live text's gap from the HUD's plate.
const LIVE_TEXT_GAP: f32 = 6.0;

/// Where the live text starts, as of the HUD's last show.
static LIVE_TEXT: Mutex<Option<Spot>> = Mutex::new(None);

/// Where the live text plate starts: just past the HUD's plate, on its
/// screen; with the HUD hidden, where its plate would be.
pub(crate) fn live_text_place() -> Spot {
    let spot = *LIVE_TEXT.lock().unwrap_or_else(|error| error.into_inner());
    spot.unwrap_or(Spot::Edge(ScreenEdge::Top, 40.0))
}

fn set_live_text(spot: Spot) {
    *LIVE_TEXT.lock().unwrap_or_else(|error| error.into_inner()) = Some(spot);
}

pub(super) fn plate_height() -> f32 {
    if crate::labs::classic_indicator() {
        classic::CAPSULE_HEIGHT
    } else {
        dot_scope::PLATE_HEIGHT
    }
}

/// How a listener reports to the HUD; sending never waits.
#[derive(Clone)]
pub(crate) struct HudSender {
    overlay: OverlayHandle<Hud>,
    /// Whether a capture is active, so an older job's failure never covers
    /// a newer recording's live notice.
    recording: Arc<AtomicBool>,
    #[cfg(target_os = "macos")]
    animating: Arc<AtomicBool>,
    /// `Hud::shown`, so the pump can check the panel's Space without reading
    /// the overlay's state. It flips when a show or hide is requested, before
    /// Rune applies the queued one.
    #[cfg(target_os = "macos")]
    shown: Arc<AtomicBool>,
    #[cfg(target_os = "windows")]
    watch: Arc<Mutex<Watch>>,
}

impl HudSender {
    pub(crate) fn send(&self, event: HudEvent) {
        if matches!(&event, HudEvent::Started) {
            self.recording.store(true, Ordering::Release);
        } else if matches!(
            &event,
            HudEvent::Submitted { .. }
                | HudEvent::Discarded
                | HudEvent::Cancelled
                | HudEvent::Failed { .. }
                | HudEvent::Reset
        ) {
            self.recording.store(false, Ordering::Release);
        }
        match &event {
            HudEvent::Started => {
                crate::rune_ui::live_text::capture_started();
            }
            HudEvent::Failed {
                message: Some(message),
            } => crate::rune_ui::live_text::show_failure(message),
            HudEvent::JobFailed {
                message: Some(message),
                ..
            } if !self.recording.load(Ordering::Acquire) => {
                crate::rune_ui::live_text::show_failure(message)
            }
            _ => {}
        }
        // A Windows first-frame attempt opens where the HUD's `handle` runs, on
        // the overlay thread, not here: see `Hud::handle` (#1793).
        //
        // A Windows recording sends a meter with each audio chunk, about 100 a
        // second, and `update` asks for a frame for every one. While the HUD's
        // timer is armed it draws the next level itself and its view reads no
        // loudness, so the meter only updates it; a stalled timer draws from
        // the meter instead (`meter_update`).
        #[cfg(target_os = "windows")]
        if matches!(&event, HudEvent::Meter { .. }) {
            self.overlay
                .update_if(move |hud, _| windows_pacing::meter_update(hud, event));
            return;
        }
        // With Labs › Liquid Glass HUD on (macOS), 100 Hz audio meters and
        // hold-state flips drive the 120 Hz Metal compositor directly without
        // dirtying `view()`. With the lab off, run the exact stock path.
        #[cfg(target_os = "macos")]
        if crate::labs::liquid_glass_hud() {
            if matches!(&event, HudEvent::Meter { .. }) {
                self.overlay.update_if(move |hud, _| {
                    let was_animating = hud.animating.load(Ordering::Acquire);
                    hud.handle(event);
                    !was_animating
                });
                return;
            }
            if matches!(&event, HudEvent::Holding(_)) {
                self.overlay.update_if(move |hud, _| {
                    let was_can_hover = hud.can_hover_lock();
                    let had_hover =
                        hud.hover.hovered || hud.hover.input_mode != rune::OverlayInput::None;
                    hud.handle(event);
                    let now_can_hover = hud.can_hover_lock();
                    // Locked hands-free, hover stays armed and Lock becomes
                    // Submit; leaving recording disarms OverlayInput::Regions.
                    if now_can_hover {
                        hud.hover
                            .set_input(rune::OverlayInput::Regions, hud.this.as_ref());
                    } else if had_hover {
                        hud.hover.disarm(hud.this.as_ref());
                    }
                    if hud.hover.hovered || was_can_hover != now_can_hover {
                        hud.animating.store(true, Ordering::Release);
                        true
                    } else {
                        false
                    }
                });
                return;
            }
        }
        self.overlay.update(move |hud, _| hud.handle(event));
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn meter(&self, samples: &[f32]) {
        if let Some(event) = DictationIndicatorEvent::meter(samples) {
            self.send(event);
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn set_position(&self, position: IndicatorPosition) {
        #[cfg(target_os = "windows")]
        {
            self.watch
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .position = position;
        }
        self.overlay
            .update(move |hud, _| hud.set_position(position));
    }

    /// Why Windows could not show the HUD, for Settings: Rune's reason, or an
    /// attempt that presented no frame. Logged as an error the first time each
    /// reason is seen; what draws the HUD is logged once it exists.
    #[cfg(target_os = "windows")]
    pub(crate) fn failure(&self) -> Option<String> {
        let mut watch = self.watch.lock().unwrap_or_else(|error| error.into_inner());
        let surface = self.overlay.surface_description();
        if !watch.described
            && let Some(surface) = &surface
        {
            tracing::info!(%surface, "dictation HUD surface");
            watch.described = true;
        }
        let failure = self.overlay.failure();
        let FirstFrameCheck {
            reason,
            hide,
            backoff,
        } = watch.first_frame.poll(
            Instant::now(),
            self.overlay.surface_stats().totals.presents,
            failure.as_deref(),
            surface.as_deref(),
        );
        if let Some(cooldown) = backoff {
            // One line per failed attempt: the HUD stops showing, and is not
            // rebuilt, until the cooldown ends (#2175).
            tracing::warn!(
                cooldown_secs = cooldown.as_secs(),
                failures = watch.first_frame.failed_attempts(),
                "the dictation HUD is backing off after a show presented no frame"
            );
        }
        if let Some(reason) = &reason
            && watch.logged.as_deref() != Some(reason.as_str())
        {
            tracing::error!(%reason, "dictation HUD can't show");
            watch.logged = Some(reason.clone());
        }
        if let Some(hide) = hide {
            drop(watch);
            // Rune only gives a shown overlay up when a frame it draws fades it
            // out, and a HUD that never presents draws nothing: it would stay
            // shown until Hex restarts. Hide it at once instead (the immediate
            // hide, not the exit fade), on the overlay's own thread through
            // `update`, so the HUD's shown state clears, Rune releases its
            // window and GPU surface (a zero idle on Windows), and a re-ask or
            // the next start makes both again.
            let watch = self.watch.clone();
            let overlay = self.overlay.clone();
            self.overlay.update(move |hud, _| {
                let watch = watch.lock().unwrap_or_else(|error| error.into_inner());
                // A frame that presented since the poll, or a start that opened
                // a later attempt, owns the HUD now: this hide was decided for a
                // HUD that is up or on its way (#1793).
                if watch
                    .first_frame
                    .should_apply_hide(hide, overlay.surface_stats().totals.presents)
                {
                    drop(watch);
                    hud.hide();
                    // This hide is the one recovery a frame-less show gets, and
                    // the recording that asked for it gets no further show: a
                    // HUD that backs off must not be rebuilt by its own meters
                    // (#1793, #2175).
                    hud.reshown = true;
                    hud.last_drawn = Some(Instant::now());
                }
            });
        }
        let reason = reason?;
        Some(format!(
            "The recording HUD can't show ({reason}). Dictation still works."
        ))
    }

    /// The overlay, to ask whether the platform could show it.
    #[cfg(target_os = "linux")]
    pub(crate) fn availability(&self) -> rune::Availability {
        self.overlay.availability()
    }

    /// Why Rune could not open the overlay, when it says.
    #[cfg(target_os = "linux")]
    pub(crate) fn failure(&self) -> Option<String> {
        self.overlay.failure()
    }
}

/// Whether the HUD wants another frame: it is on screen and something still
/// moves, its own exit included. A hidden HUD draws nothing, so a timer there
/// would only turn the loop for nothing.
#[cfg(any(target_os = "windows", target_os = "macos", test))]
fn wants_frame(animating: bool, shown: bool) -> bool {
    animating && shown
}

/// What Hex last asked Rune for, together with the placement that only exists
/// while the overlay is up. Rune can still hide the overlay underneath Hex
/// (display unplug, GPU device loss), so each capture's start calls
/// `overlay.show()` again (`Hud::reveal`) instead of trusting `Shown`.
#[derive(Default)]
pub(super) enum HudPresence {
    #[default]
    Hidden,
    Shown {
        #[cfg(target_os = "macos")]
        placed: Option<crate::rune_hud::hud_placement::Placed>,
        /// The position and margin the overlay was last placed for, while it
        /// stays on that display; a capture's start or a hide picks the
        /// display again.
        #[cfg(not(target_os = "macos"))]
        edge_placed: Option<(IndicatorPosition, f32)>,
    },
}

impl HudPresence {
    fn shown() -> Self {
        Self::Shown {
            #[cfg(target_os = "macos")]
            placed: None,
            #[cfg(not(target_os = "macos"))]
            edge_placed: None,
        }
    }
}

/// The overlay's state: the model and what it last drew.
pub(crate) struct Hud {
    model: IndicatorModel,
    classic: classic::ClassicModel,
    in_classic: bool,
    #[cfg(target_os = "macos")]
    was_classic: bool,
    drawn: Option<DotFrame>,
    /// Where the plate sits in the window (macOS placements).
    layout: Layout,
    position: IndicatorPosition,
    /// The overlay itself, to show and hide it.
    this: Option<OverlayHandle<Hud>>,
    presence: HudPresence,
    /// Lock-free mirror of `presence` for the macOS main-thread pump's Space
    /// check. Updated only through `set_presence`; the pump also checks
    /// `panel.isVisible()` for the gap before Rune applies a queued show/hide.
    #[cfg(target_os = "macos")]
    shown: Arc<AtomicBool>,
    /// Hover Lock -> Submit spring, hover flag, and overlay input mode.
    hover: hover_lock::HoverState,
    /// Rune's Reduce Motion, as of the last frame.
    reduce: bool,
    /// Whether the HUD still moves. The compositor reads it everywhere but
    /// Windows, where the overlay's `poll` asks for the next frame instead.
    animating: Arc<AtomicBool>,
    /// The compositor's painter, so a hide that Rune never draws again still
    /// lets go of it (`release_painter`).
    #[cfg(not(target_os = "macos"))]
    gpu: Arc<Mutex<GpuSlot>>,
    /// Windows' first-frame watch, shared with [`HudSender`]: a start opens its
    /// attempt here, where the show is requested, and tags it so the watchdog's
    /// recovery hide can tell whether a later start took the HUD over (#1793).
    /// A failed attempt also backs shows off, so the HUD's window, swapchain
    /// and device are not rebuilt on every dictation (#2175).
    #[cfg(target_os = "windows")]
    watch: Arc<Mutex<Watch>>,
    /// When a frame last drew, or this recording's start opened the clock: a
    /// show Rune declined or Hex hid gets one more ask (with `reshown`), and a
    /// recovery hide restarts it (#1793). Windows' `poll` also arms its timer
    /// from it, so a show nothing draws stops asking.
    #[cfg(any(target_os = "windows", test))]
    last_drawn: Option<Instant>,
    /// Whether the last poll asked for another frame.
    #[cfg(any(target_os = "windows", test))]
    armed: bool,
    /// When the last poll ran: a frame drawn after it keeps the timer going
    /// even when it is older than `RESHOW_AFTER`, because a poll runs before
    /// its frame's render.
    #[cfg(any(target_os = "windows", test))]
    polled_at: Option<Instant>,
    /// When the model last stepped, for the next frame's step: set only by a
    /// frame that steps it, never by a show, and cleared by a hide.
    #[cfg(target_os = "windows")]
    stepped_at: Option<Instant>,
    #[cfg(target_os = "windows")]
    reshown: bool,
    /// When the HUD last checked which display the pointer is on.
    #[cfg(not(target_os = "macos"))]
    followed: Option<Instant>,
}

/// How often a shown HUD checks which display the pointer is on (#807).
#[cfg(not(target_os = "macos"))]
const FOLLOW_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// How long a recording's HUD may go without a frame before it asks Rune for its
/// show once more (#1793).
#[cfg(any(target_os = "windows", test))]
const RESHOW_AFTER: Duration = Duration::from_millis(250);

/// Whether a recording's HUD should ask Rune for its show again: no frame has
/// drawn for `RESHOW_AFTER`, and it has not asked already. Meters are a
/// recording's own events, so this is the one chance to recover a show Rune
/// dropped or Hex hid; a recovery hide re-arms it once, which keeps a HUD that
/// can never show from rebuilding its window and surface on every meter.
#[cfg(any(target_os = "windows", test))]
fn reshow_due(since_frame: Option<Duration>, already: bool) -> bool {
    !already && since_frame.is_some_and(|since| since >= RESHOW_AFTER)
}

/// Whether a blocked show (the HUD is backing off a failed show, or this
/// recording's own attempt already presented nothing) hides the HUD: always on
/// a fresh capture's start (tearing down what an older recording left, while
/// building nothing), otherwise only when none is up. A first frame that
/// arrives after its attempt resolved frame-less keeps its backoff for later
/// dictations, but must not take the HUD away from the recording watching it
/// (#2175).
#[cfg(any(target_os = "windows", test))]
fn blocked_show_hides(fresh_start: bool, shown: bool) -> bool {
    fresh_start || !shown
}

impl Hud {
    pub(super) fn is_shown(&self) -> bool {
        matches!(self.presence, HudPresence::Shown { .. })
    }

    fn set_presence(&mut self, presence: HudPresence) {
        #[cfg(target_os = "macos")]
        self.shown.store(
            matches!(presence, HudPresence::Shown { .. }),
            Ordering::Release,
        );
        self.presence = presence;
    }

    fn clear_placement(&mut self) {
        if self.is_shown() {
            self.presence = HudPresence::shown();
        }
    }

    /// While shown, every `FOLLOW_EVERY`: the HUD and the live text move to
    /// the display under the pointer when it moved to another, at once and
    /// without focus. Windows and X11; a layer-shell surface stays on the
    /// compositor's focused output, and GNOME's XWayland HUD on the primary.
    #[cfg(not(target_os = "macos"))]
    fn follow_pointer(&mut self, now: Instant) {
        if !self.is_shown() || self.followed.is_some_and(|at| now < at + FOLLOW_EVERY) {
            return;
        }
        self.followed = Some(now);
        if let Some(overlay) = &self.this {
            overlay.refollow_pointer();
        }
        // The dock's surfaces may have moved, shown, or hidden since.
        self.sync_placement();
        crate::rune_ui::live_text::refollow_pointer();
    }

    fn handle(&mut self, event: HudEvent) {
        let starts = matches!(&event, HudEvent::Started);
        let meter = matches!(&event, HudEvent::Meter { .. });
        // A capture's start (or dot-scope change) sends the display and
        // placement to Rune again, so a placement Rune resolved wrong on
        // another screen (#873) doesn't stick.
        #[cfg(target_os = "macos")]
        if matches!(&event, HudEvent::ConfigureDotScope(_) | HudEvent::Started) {
            self.clear_placement();
        }
        #[cfg(not(target_os = "macos"))]
        if starts {
            self.clear_placement();
        }
        // A start's own first frame has to arrive before a recovery re-ask can
        // call it late: the frame the previous dictation left is not this one's,
        // and one ask is all a recording gets (#1793). Windows' `poll` arms its
        // timer from this too, so the first frame after the show asks for the
        // next even though `last_drawn` only moves again once a frame draws.
        #[cfg(any(target_os = "windows", test))]
        if starts {
            self.last_drawn = Some(Instant::now());
            #[cfg(target_os = "windows")]
            {
                self.reshown = false;
            }
        }
        // The first-frame attempt opens here, where the show is requested, and
        // not where the listener sent the start. That takes the listener thread
        // and the event queue out of the budget, so it measures the show Rune
        // runs, not the wait in front of it. It does not make a slow show fast:
        // the construction Rune does per show is what a frame-less attempt
        // reports (#1793).
        #[cfg(target_os = "windows")]
        if starts && let Some(overlay) = &self.this {
            let presents = overlay.surface_stats().totals.presents;
            // A HUD whose GPU device was dropped while idle has no surface
            // yet: its first-frame clock waits for one (#3847).
            let surfaced = overlay.surface_description().is_some();
            let mut watch = self.watch.lock().unwrap_or_else(|error| error.into_inner());
            if watch.position != IndicatorPosition::Hidden {
                // Every start opens a fresh attempt: its own baseline, clock
                // and hide, even when the last one never resolved. A refused
                // start (the HUD is backing off) opens none, so there is no
                // first frame to wait for: its recording spends its one re-ask
                // up front, and the show below builds nothing (#2175).
                if !watch.first_frame.start(Instant::now(), presents, surfaced) {
                    self.reshown = true;
                }
            }
        }
        let now = Instant::now();
        let classic_on = crate::labs::classic_indicator();
        if classic_on {
            self.classic.handle(&event, now, self.reduce);
        } else if self.in_classic || self.classic.active() {
            self.in_classic = false;
            self.classic.reset();
        }
        self.model.handle(event, now, self.reduce);
        let active = if classic_on {
            self.classic.active()
        } else {
            self.model.active()
        };
        if (!crate::labs::liquid_glass_hud() && !classic_on) || active || self.hover.animating() {
            self.animating.store(true, Ordering::Release);
        }
        // A recording's own events are meters (the listener sends `Started`
        // once, then one per chunk), so a HUD lost after its start has nothing
        // left that would ask for it again. Ask once, after its frames stop:
        // that recovers a show that failed in setup or that Hex hid, and it
        // can't rebuild the window and surface on every meter for a HUD that
        // can never show (#1793).
        #[cfg(target_os = "windows")]
        let recording = if classic_on {
            self.classic.recording()
        } else {
            self.model.recording()
        };
        #[cfg(target_os = "windows")]
        if meter
            && recording
            && reshow_due(
                self.last_drawn
                    .map(|at| Instant::now().saturating_duration_since(at)),
                self.reshown,
            )
            && !self.show_blocked(Instant::now())
        {
            self.reshown = true;
            self.reveal(false);
        }
        if starts {
            self.reveal(true);
        } else if !meter {
            self.sync_placement();
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn set_position(&mut self, position: IndicatorPosition) {
        self.position = position;
        self.sync_placement();
    }

    /// Whether the HUD must not be shown: it is backing off a failed show, or
    /// this recording's own attempt already presented nothing. A show then only
    /// builds another window, swapchain and device for a HUD that never
    /// presents, on the thread that pumps Windows' messages (#2175).
    #[cfg(target_os = "windows")]
    fn show_blocked(&self, now: Instant) -> bool {
        let watch = self.watch.lock().unwrap_or_else(|error| error.into_inner());
        watch.first_frame.backing_off(now) || watch.first_frame.failed()
    }

    /// Resolves where the HUD should sit, or `None` when Hidden (after placing
    /// live text where the plate would be).
    fn visible_position(&mut self) -> Option<IndicatorPosition> {
        #[cfg(target_os = "macos")]
        {
            self.position = crate::app_settings::indicator_position();
        }
        // Its edge is the person's; the overlay dock moves it along that edge
        // past the meeting capsules and Annotate's surfaces (`dock`).
        let position = self.position;
        if position == IndicatorPosition::Hidden {
            #[cfg(target_os = "macos")]
            self.place_live_text_without_hud();
            #[cfg(not(target_os = "macos"))]
            {
                let plate_start = TOP_OFFSET + (WINDOW.1 - plate_height()) / 2.0;
                set_live_text(Spot::Edge(ScreenEdge::Top, plate_start));
            }
            return None;
        }
        #[cfg(target_os = "macos")]
        {
            self.position = position;
        }
        Some(position)
    }

    fn apply_placement(&mut self, overlay: &OverlayHandle<Hud>, position: IndicatorPosition) {
        #[cfg(target_os = "macos")]
        {
            let _ = position;
            self.place_on_pointer_screen(overlay);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let (edge, margin) = dock::edge_margin(position);
            // Placing picks the display again (`display`); while shown, the
            // HUD follows the pointer to another display at its own pace
            // (`follow_pointer`), and the dock's surfaces as they move.
            if let HudPresence::Shown { edge_placed } = &mut self.presence
                && *edge_placed != Some((position, margin))
            {
                overlay.place(edge, margin);
                *edge_placed = Some((position, margin));
            }
            // The plate sits in the middle of the window.
            let past_plate = margin + (WINDOW.1 + plate_height()) / 2.0 + LIVE_TEXT_GAP;
            set_live_text(Spot::Edge(edge, past_plate));
        }
    }

    /// Asks Rune to show the overlay where the HUD belongs, unless Hidden or
    /// blocked on Windows. Calls `overlay.show()` unconditionally instead of
    /// trusting `self.presence`: Rune can take the overlay away underneath Hex
    /// (display unplug, GPU device loss, #1663, #1793), and Rune's own `show()`
    /// is a no-op when already shown and cancels an exit fade.
    fn reveal(&mut self, fresh_start: bool) {
        let Some(overlay) = self.this.clone() else {
            return;
        };
        let Some(position) = self.visible_position() else {
            overlay.hide();
            self.hide();
            return;
        };
        #[cfg(target_os = "windows")]
        if self.show_blocked(Instant::now()) {
            // Blocked, the HUD makes nothing: no `overlay.show()`, and with it
            // no window, swapchain or device to build while a saturated GPU
            // keeps the last one from presenting (#2175).
            if blocked_show_hides(fresh_start, self.is_shown()) {
                overlay.hide();
                self.hide();
            }
            return;
        }
        if fresh_start || !self.is_shown() {
            self.set_presence(HudPresence::shown());
        }
        self.apply_placement(&overlay, position);
        overlay.show();
    }

    /// Updates a shown HUD's placement (or hides it if Settings switched to
    /// Hidden) without asking Rune to show again.
    pub(super) fn sync_placement(&mut self) {
        if !self.is_shown() {
            return;
        }
        let Some(overlay) = self.this.clone() else {
            return;
        };
        let Some(position) = self.visible_position() else {
            overlay.hide();
            self.hide();
            return;
        };
        self.apply_placement(&overlay, position);
    }

    /// Hides the overlay once its exit has settled, fading the window out
    /// on Windows (macOS hides at once, as before) so frames still queued
    /// for the screen reach it before the window and its GPU surface go
    /// (#1359).
    fn fade_out(&mut self) {
        self.dismiss(true);
    }

    fn hide(&mut self) {
        self.dismiss(false);
    }

    fn dismiss(&mut self, fade: bool) {
        #[cfg(target_os = "windows")]
        {
            // The next show starts a new step, not one from the frame before
            // the hide (`wall_dt`), and its timer arms afresh (`poll`).
            self.armed = false;
            self.polled_at = None;
            self.stepped_at = None;
        }
        self.hover.reset(self.this.as_ref());
        let was_shown = self.is_shown();
        self.set_presence(HudPresence::Hidden);
        self.animating.store(false, Ordering::Release);
        dock::release();
        if was_shown {
            if let Some(overlay) = &self.this {
                #[cfg(target_os = "windows")]
                if fade {
                    overlay.fade_out(EXIT_FADE);
                } else {
                    overlay.hide();
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = fade;
                    overlay.hide();
                }
            }
            #[cfg(not(target_os = "macos"))]
            release_painter(&self.gpu);
        }
    }
}

/// How long the Windows HUD's window fades after its exit settles.
#[cfg(target_os = "windows")]
const EXIT_FADE: Duration = Duration::from_millis(120);

/// How long the hidden HUD keeps its GPU surface: the device it holds costs
/// about 150 MB and the GPU driver's threads waking some 65 times a second.
/// Windows gives it back, window included, once the HUD's exit fade ends: a hidden
/// topmost window that presented with DXGI let NVIDIA's Instant Replay take
/// Hex for the running game (#1308). The device itself waits five minutes for
/// the next show either way, so dictations reuse one device (#1268). The
/// painter goes once Rune's parked device would also have gone, which is this
/// plus the five minutes Rune parks a device (`PAINTER_IDLE`, #1431). macOS
/// also gives the panel back as the HUD hides (Rune ignores any other delay
/// there and would keep one panel for good): a reused hidden panel can stay
/// tied to the Space it last showed on, so the next dictation on a full-screen
/// Space had no HUD (#2875, #4287). Each show gets a new panel on the active
/// Space, and the re-home in `macos.rs` still covers one that opens elsewhere.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const GPU_IDLE: Duration = Duration::from_secs(5 * 60);
#[cfg(any(target_os = "windows", target_os = "macos"))]
const GPU_IDLE: Duration = Duration::ZERO;

/// How long the hidden HUD keeps its painter on Windows and Linux, and with it
/// its own hold on the GPU device: Rune holds the surface for `GPU_IDLE` and
/// then parks the device for five more minutes, so the painter goes once that
/// parked device would also have gone and the device actually frees. A burst
/// of dictations within that time reuses one painter (#1431).
#[cfg(not(target_os = "macos"))]
const PAINTER_IDLE: Duration = Duration::from_secs(GPU_IDLE.as_secs() + 5 * 60);

/// The format the HUD draws in on Windows and Linux (Rune drops the
/// surface's sRGB suffix for `srgb_blend`).
const HUD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// A painter made ahead of the HUD's first frame on a device `prepare_gpu`
/// was given.
static PREBUILT: Mutex<Option<(wgpu::Device, Painter)>> = Mutex::new(None);

/// Makes the HUD's pipeline on `device` off the UI thread, for the HUD's next
/// first frame: compiling it there takes 75 to 115 ms on Windows. Unclaimed,
/// it goes after a while, since it keeps the device alive.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn prepare_gpu(device: &wgpu::Device) {
    let lock = || PREBUILT.lock().unwrap_or_else(|error| error.into_inner());
    if lock().as_ref().is_some_and(|(made, _)| made == device) {
        return;
    }
    let painter = Painter::with_color_space(device, HUD_FORMAT, false);
    *lock() = Some((device.clone(), painter));
    let device = device.clone();
    let _ = std::thread::Builder::new()
        .name("hud-prepared".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(70));
            let mut slot = lock();
            if slot.as_ref().is_some_and(|(made, _)| *made == device) {
                slot.take();
            }
        });
}

/// `prepare_gpu`'s painter, when it was made on `device` for `format` and `linear`.
fn prebuilt(device: &wgpu::Device, format: wgpu::TextureFormat, linear: bool) -> Option<Painter> {
    let mut slot = PREBUILT.lock().unwrap_or_else(|error| error.into_inner());
    slot.as_ref()
        .is_some_and(|(made, painter)| {
            made == device && painter.format == format && painter.linear == linear
        })
        .then(|| slot.take().map(|(_, painter)| painter))
        .flatten()
}

/// Adds the HUD's overlay to the app; send its events through the returned
/// sender.
pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) -> HudSender {
    let animating = Arc::new(AtomicBool::new(false));
    #[cfg(target_os = "macos")]
    let shown = Arc::new(AtomicBool::new(false));
    let now = Instant::now();
    let model = IndicatorModel::new(dot_scope::lab(), now);
    // The painter the compositor draws with and the HUD lets go of when it
    // hides.
    #[cfg(not(target_os = "macos"))]
    let gpu: Arc<Mutex<GpuSlot>> = Arc::default();
    // Windows' first-frame watch: the HUD's own state opens each attempt and
    // tags it, and the sender polls it from the runtime thread (#1793).
    #[cfg(target_os = "windows")]
    let watch: Arc<Mutex<Watch>> = Arc::default();
    let configured = OverlaySpec::new("hex-hud", WINDOW, hover_lock::view)
        .edge(ScreenEdge::Top)
        .margin(0.0)
        .align(rune::Align::Center)
        .inset(0.0)
        .interactive(false)
        .options(OverlayOptions {
            // Keeps the HUD's glyph and icon masks across hides. Windows
            // and macOS make the window and its GPU surface at each show,
            // the first included; Linux keeps its surface for `GPU_IDLE`.
            prewarm: true,
            #[cfg(not(target_os = "macos"))]
            display: display(),
            ..OverlayOptions::default()
        })
        // The shaders write display (sRGB-encoded) values.
        .srgb_blend(true)
        // On Linux a burst of dictations keeps the GPU surface, so each HUD
        // shows at once; a Hex at rest gives the GPU device back.
        .release_gpu_after(GPU_IDLE);
    // Windows' overlay has no display link: Hex caps the HUD at ~60 Hz on top
    // of Rune's swap-chain slot wait (`windows_pacing`).
    #[cfg(target_os = "windows")]
    let configured = configured.poll(windows_pacing::poll);
    let overlay = app.overlay(
        configured.compositor(HudCompositor {
            #[cfg(not(target_os = "macos"))]
            gpu: gpu.clone(),
            #[cfg(target_os = "macos")]
            gpu: None,
            #[cfg(not(target_os = "windows"))]
            animating: animating.clone(),
        }),
        Hud {
            model,
            classic: classic::ClassicModel::new(now),
            in_classic: false,
            #[cfg(target_os = "macos")]
            was_classic: false,
            drawn: None,
            layout: Layout::default(),
            position: IndicatorPosition::Top,
            this: None,
            presence: HudPresence::Hidden,
            #[cfg(target_os = "macos")]
            shown: shown.clone(),
            hover: hover_lock::HoverState::default(),
            reduce: false,
            animating: animating.clone(),
            #[cfg(not(target_os = "macos"))]
            followed: None,
            #[cfg(not(target_os = "macos"))]
            gpu,
            #[cfg(target_os = "windows")]
            watch: watch.clone(),
            #[cfg(any(target_os = "windows", test))]
            last_drawn: None,
            #[cfg(any(target_os = "windows", test))]
            armed: false,
            #[cfg(any(target_os = "windows", test))]
            polled_at: None,
            #[cfg(target_os = "windows")]
            stepped_at: None,
            #[cfg(target_os = "windows")]
            reshown: false,
        },
    );
    let this = overlay.clone();
    overlay.update(move |hud, _| hud.this = Some(this));
    HudSender {
        overlay,
        recording: Arc::default(),
        #[cfg(target_os = "macos")]
        animating,
        #[cfg(target_os = "macos")]
        shown,
        #[cfg(target_os = "windows")]
        watch,
    }
}

/// The display the HUD and live text appear on, picked at each capture's
/// start: the one under the pointer, as on macOS (#486). Windows and X11 read
/// the pointer and pick its monitor. Every Wayland session asks for the
/// primary display: on layer-shell that pins no output, so the compositor
/// puts the HUD on the focused one (#3828; Rune's `UnderPointer` would pin
/// the output where a Rune surface last saw the pointer, i.e. the window's).
/// GNOME's HUD runs on XWayland, blind to the pointer over Wayland windows,
/// and stays on the primary monitor; X11 sessions follow the pointer (#1200).
#[cfg(not(target_os = "macos"))]
pub(crate) fn display() -> rune::DisplayTarget {
    #[cfg(target_os = "linux")]
    if crate::linux::session::LinuxSession::detect().is_wayland() {
        return rune::DisplayTarget::Primary;
    }
    rune::DisplayTarget::UnderPointer
}

/// `DotUniforms` in `rune_hud.wgsl`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct DotUniforms {
    resolution: [f32; 2],
    backing_scale: f32,
    width: f32,
    height: f32,
    opacity: f32,
    scale: f32,
    softness: f32,
    pitch: f32,
    columns: f32,
    rows: f32,
    glow: f32,
    grid: f32,
    live: f32,
    cool: f32,
    dark: f32,
    base: [f32; 4],
    core: [f32; 4],
    plate: [f32; 4],
    rim: [f32; 4],
    shadow: [f32; 4],
    plate_layout: [f32; 4],
    island: [f32; 4],
    field: [f32; 4],
    /// The notch indicator's done and failed, 0 to 1, then how far right
    /// of the plate's middle the dots' middle sits, pt.
    ears: [f32; 4],
    /// The Liquid Glass capsule's rim, top glint, a spare, and shadow, 0–1
    /// (Labs › Liquid Glass HUD).
    glass: [f32; 4],
    /// A plate widened by hover Lock -> Submit: where the dots' own plate
    /// sits from the pill's middle (pt) and its half width; zero otherwise.
    wing: [f32; 4],
}

// A whole number of 16-byte rows, as WGSL lays the struct out.
const _: () = assert!(std::mem::size_of::<DotUniforms>() == 240);
pub(super) const DOT_UNIFORM_BYTES: u32 = std::mem::size_of::<DotUniforms>() as u32;
pub(super) const DOT_BYTES: u64 = (MAX_DOTS * 4) as u64;
/// How `rune_hud.wgsl` declares `u` as a uniform buffer; with immediates it
/// is declared `var<immediate>` instead.
pub(super) const DOT_UNIFORM_BINDING: &str = "@group(0) @binding(0) var<uniform> u: DotUniforms;";

impl DotUniforms {
    #[cfg(test)]
    fn new(frame: &DotFrame, layout: Layout, target: Target) -> Self {
        Self::new_with_hud(frame, layout, target, false, 0.0)
    }

    pub(super) fn new_with_hud(
        frame: &DotFrame,
        layout: Layout,
        target: Target,
        glass_hud: bool,
        right_ext: f32,
    ) -> Self {
        let pose = &frame.pose;
        let tuning = &frame.tuning;
        // The HUD is always a dark surface, including inside a light preview.
        let mut colors = dot_scope::palette(true, pose, tuning.saturation);
        if layout.island.is_some() {
            for color in [&mut colors.plate, &mut colors.rim, &mut colors.shadow] {
                color[3] = 0.0;
            }
        } else if glass_hud {
            // The floating surfaces' smoked body (`rune_ui::glass::GLASS`).
            let [r, g, b] = crate::rune_ui::glass::GLASS.tint;
            colors.plate = [r, g, b, tuning.glass_tint.clamp(0.0, 1.0)];
        }
        let widened = glass_hud && right_ext > 1e-3;
        let pill_dx = if widened { right_ext * 0.5 } else { 0.0 };
        let scale = pose.scale.max(0.001) * layout.fit.max(0.01);
        let mut center = layout.center;
        if layout.anchor_left {
            center[0] += pose.width * layout.fit / 2.0;
        }
        if widened {
            center[0] += pill_dx * scale;
        }
        let rgba = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        Self {
            resolution: [target.viewport[2], target.viewport[3]],
            backing_scale: target.scale,
            width: if widened {
                pose.width + right_ext
            } else {
                pose.width
            },
            height: pose.height,
            opacity: pose.opacity,
            scale: pose.scale,
            softness: pose.softness,
            pitch: tuning.spacing,
            columns: frame.columns as f32,
            rows: frame.rows as f32,
            // Glass keeps its body one calm colour: no glow behind the dots.
            glow: if glass_hud { 0.0 } else { pose.glow },
            grid: pose.grid,
            live: pose.live,
            cool: pose.cool,
            dark: 1.0,
            base: rgba(colors.base),
            core: rgba(colors.core),
            plate: colors.plate,
            rim: colors.rim,
            shadow: colors.shadow,
            plate_layout: [
                center[0],
                center[1],
                layout.fit,
                if layout.island.is_some() { 1.0 } else { 0.0 },
            ],
            island: layout
                .island
                .map_or([0.0; 4], |island| island_shape(island, pose)),
            // The ears draw glyphs, not the field: the notch's half width,
            // the mode, the voice, and the stage's clock. Otherwise carry
            // the Liquid Glass capsule's gate in `w`, zero when off.
            field: match layout.island {
                Some(island) if island.ears => [island.notch[0] / 2.0, 1.0, pose.level, pose.clock],
                _ if glass_hud => [field_radius(layout, pose), 0.0, pose.level, 1.0],
                _ => [field_radius(layout, pose), 0.0, 0.0, 0.0],
            },
            ears: [pose.done, pose.fail, pose.shift - pill_dx, 0.0],
            glass: if glass_hud {
                [
                    tuning.glass_rim,
                    tuning.glass_glint,
                    0.0,
                    tuning.glass_shadow,
                ]
            } else {
                [0.0; 4]
            },
            wing: if widened {
                [-pill_dx, pose.width * 0.5, 0.0, 0.0]
            } else {
                [0.0; 4]
            },
        }
    }
}

/// The island for this pose: the notch itself while hidden, grown to hold
/// the plate as it shows, bouncing with it.
fn island_shape(island: Island, pose: &dot_scope::Pose) -> [f32; 4] {
    let [notch_width, notch_height] = island.notch;
    if island.ears {
        // Grows from the housing's height to the menu bar's, widening to the
        // island's width; folded back, it is the notch itself again.
        let half_width = notch_width / 2.0;
        let grow = pose.reveal;
        let bar = if island.bar > 0.0 {
            island.bar
        } else {
            notch_height
        };
        let height = notch_height + (bar - notch_height) * grow.min(1.0);
        return [
            half_width + (island.width / 2.0 - half_width) * grow,
            height,
            island.top,
            (NOTCH_RADIUS + (EARS_RADIUS - NOTCH_RADIUS) * grow.min(1.0)).min(height / 2.0),
        ];
    }
    let pad = ISLAND_PAD as f32;
    let grow = pose.reveal;
    let half_width = notch_width / 2.0;
    let open_half_width = (pose.width / 2.0 + ISLAND_INSET as f32).max(half_width);
    let open_height = notch_height + 2.0 * pad + pose.height;
    let height = notch_height + (open_height - notch_height) * grow;
    [
        half_width + (open_half_width - half_width) * grow,
        height,
        island.top,
        (NOTCH_RADIUS + (ISLAND_RADIUS - NOTCH_RADIUS) * grow.min(1.0)).min(height / 2.0),
    ]
}

/// The field's corner radius: a pill on a plate, and in an island its
/// corners follow the island's, the same distance in all round.
fn field_radius(layout: Layout, pose: &dot_scope::Pose) -> f32 {
    let half_height = pose.height / 2.0;
    match layout.island {
        Some(_) => (ISLAND_RADIUS - ISLAND_PAD as f32).min(half_height),
        None => half_height,
    }
}

pub(super) fn bytes<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: `T` is a `repr(C)` struct of `f32`s with no padding, so every
    // byte is initialized.
    unsafe { std::slice::from_raw_parts((value as *const T).cast(), std::mem::size_of::<T>()) }
}

pub(super) fn packed_dots(frame: &DotFrame) -> Vec<u8> {
    frame
        .dots
        .iter()
        .take(MAX_DOTS)
        .flat_map(|[power, fresh]| [power.to_le_bytes(), fresh.to_le_bytes()])
        .flatten()
        .collect()
}

/// What a frame draws into.
#[derive(Clone, Copy)]
pub(crate) struct Target {
    /// The HUD's window in the target, x, y, width and height in device
    /// pixels.
    pub(crate) viewport: [f32; 4],
    /// The pixels it may touch, x, y, width and height, inside the target.
    pub(crate) clip: [u32; 4],
    /// Device pixels per point.
    pub(crate) scale: f32,
}

impl Target {
    /// All of a target `size` device pixels big.
    fn whole(size: (u32, u32), scale: f32) -> Self {
        Self {
            viewport: [0.0, 0.0, size.0 as f32, size.1 as f32],
            clip: [0, 0, size.0, size.1],
            scale,
        }
    }
}

struct HudCompositor {
    /// The painter and the device its buffers live on: an overlay shown
    /// again can draw on another device (#982). Keyed by Rune's device key,
    /// since wgpu compares a new Rune GPU's device equal to the old one.
    ///
    /// Windows and Linux let go of it once the HUD has been hidden for
    /// `PAINTER_IDLE`, and with it the GPU device its buffers hold; macOS
    /// keeps it (#1431).
    #[cfg(not(target_os = "macos"))]
    gpu: Arc<Mutex<GpuSlot>>,
    #[cfg(target_os = "macos")]
    gpu: Option<(rune::compose::DeviceKey, Painter)>,
    /// Whether the HUD moves. Windows doesn't read it: the overlay asks for one
    /// frame at a time there (`poll`), and `Hud` holds the same flag.
    #[cfg(not(target_os = "windows"))]
    animating: Arc<AtomicBool>,
}

/// What the HUD draws with, shared so it can be let go of while the HUD is
/// hidden (#1431).
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
struct GpuSlot {
    painter: Option<(rune::compose::DeviceKey, Painter)>,
    /// Bumped by every frame the painter draws, so a release thread drops it
    /// only when the HUD drew nothing since it started.
    generation: u64,
    /// The generation a release thread already waits on.
    releasing: Option<u64>,
}

/// The painter that draws `f`, made on its device, format, and blend space
/// when `gpu` has none for them.
fn painter<'a>(
    gpu: &'a mut Option<(rune::compose::DeviceKey, Painter)>,
    f: &Frame<'_, Hud>,
) -> &'a Painter {
    let linear = !f.srgb_blend();
    if gpu.as_ref().is_none_or(|(device, painter)| {
        *device != f.device_key() || painter.format != f.format || painter.linear != linear
    }) {
        tracing::info!(gpu = %rune::describe_gpu(f.device), "HUD draws");
        let painter = prebuilt(f.device, f.format, linear)
            .unwrap_or_else(|| Painter::with_color_space(f.device, f.format, linear));
        *gpu = Some((f.device_key(), painter));
    }
    &gpu.as_ref().expect("created above").1
}

impl HudCompositor {
    /// Writes and draws the frame's dots; the lock keeps a pending release
    /// from dropping the painter mid-frame.
    #[cfg(not(target_os = "macos"))]
    fn draw(&self, f: &mut Frame<'_, Hud>, drawn: &DotFrame, layout: Layout, target: Target) {
        let mut gpu = self.gpu.lock().unwrap_or_else(|error| error.into_inner());
        gpu.generation = gpu.generation.wrapping_add(1);
        let painter = painter(&mut gpu.painter, f);
        paint(painter, f, drawn, layout, target);
    }
}

/// Lets go of the painter, and with its buffers, bind group and pipeline the
/// GPU device they hold (#1431): Windows and Linux keep it for `PAINTER_IDLE`
/// hidden, so the device frees once Rune's parked device also goes and a burst
/// of dictations within that time reuses one painter. Both the compositor when
/// the HUD stops drawing and a hide Rune never draws again call it.
#[cfg(not(target_os = "macos"))]
fn release_painter(gpu: &Arc<Mutex<GpuSlot>>) {
    let mut slot = gpu.lock().unwrap_or_else(|error| error.into_inner());
    let generation = slot.generation;
    if slot.painter.is_none() || slot.releasing == Some(generation) {
        return;
    }
    slot.releasing = Some(generation);
    drop(slot);
    let slot = gpu.clone();
    let _ = std::thread::Builder::new()
        .name("hud-release".into())
        .spawn(move || {
            std::thread::sleep(PAINTER_IDLE);
            let mut slot = slot.lock().unwrap_or_else(|error| error.into_inner());
            if slot.generation == generation {
                slot.painter = None;
            }
            if slot.releasing == Some(generation) {
                slot.releasing = None;
            }
        });
}

/// Writes the frame's dots through `painter` and draws them.
fn paint(
    painter: &Painter,
    f: &mut Frame<'_, Hud>,
    drawn: &DotFrame,
    layout: Layout,
    target: Target,
) {
    let uniforms = painter.write(drawn, layout, target, |buffer, data| {
        f.write_buffer(buffer, 0, data)
    });
    painter.draw(f.encoder, f.target, &uniforms);
}

impl Compositor<Hud> for HudCompositor {
    fn features(&self) -> wgpu::Features {
        Painter::FEATURES
    }

    fn animating(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            // No display link paces a Windows overlay, so reporting `true`
            // would keep the loop at `ControlFlow::Poll`; Rune #985 bounds
            // frames in flight, and the HUD's `poll` caps it at a fixed ~60 Hz
            // timer, not the display's refresh.
            false
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.animating.load(Ordering::Acquire)
        }
    }

    fn render(&mut self, f: &mut Frame<'_, Hud>) {
        let reduce = f.rt.reduced_motion();
        let target = Target::whole(f.size, f.rt.env().scale);
        if crate::labs::classic_indicator() {
            #[cfg(target_os = "macos")]
            if f.rt.state.hover.zone_mounted()
                || f.rt.state.hover.input_mode != rune::OverlayInput::None
            {
                let hud = &mut f.rt.state;
                hud.hover.reset(hud.this.as_ref());
                f.rt.invalidate();
            }
            classic::render(self, f, target);
            return;
        }
        if f.rt.state.in_classic || f.rt.state.classic.active() {
            f.rt.state.in_classic = false;
            f.rt.state.classic.reset();
        }

        #[cfg(target_os = "macos")]
        {
            let glass_hud = crate::labs::liquid_glass_hud();
            if !glass_hud
                && !f.rt.state.hover.ui_visible()
                && !f.rt.state.hover.ui_built()
                && !f.rt.state.hover.zone_mounted()
                && f.rt.state.hover.input_mode == rune::OverlayInput::None
            {
                // Exact stock macOS path while Labs › Liquid Glass HUD is off.
                let hud = &mut f.rt.state;
                hud.reduce = reduce;
                let now = Instant::now();
                if hud.model.active() {
                    hud.drawn = Some(hud.model.step(now, f.dt as f32, reduce));
                }
                let active = hud.model.active();
                hud.animating.store(active, Ordering::Release);
                if !active {
                    hud.fade_out();
                    drop(clear_pass(f.encoder, f.target));
                    return;
                }
                let (Some(drawn), layout) = (hud.drawn.take(), hud.layout) else {
                    drop(clear_pass(f.encoder, f.target));
                    return;
                };
                paint(painter(&mut self.gpu, f), f, &drawn, layout, target);
                f.rt.state.drawn = Some(drawn);
                return;
            }

            let hud = &mut f.rt.state;
            hud.reduce = reduce;
            let now = Instant::now();
            let dt = f.dt as f32;
            if hud.model.active() {
                hud.drawn = Some(hud.model.step_with_start(now, dt, reduce, glass_hud));
            }
            let can_hover = hud.can_hover_lock();
            let was_hovered = hud.hover.hovered;
            let hover_was_active = hud.hover.ui_visible();
            let hover_step_changed =
                hud.hover
                    .step_spring(can_hover, dt, reduce, hud.this.as_ref());
            let hover_is_active = hud.hover.ui_visible();
            let active = hud.model.active() || hud.hover.animating();
            hud.animating.store(active, Ordering::Release);
            if !active {
                let stale_ui = hud.hover.ui_built() || hud.hover.zone_mounted();
                hud.fade_out();
                if stale_ui {
                    f.rt.invalidate();
                }
                drop(clear_pass(f.encoder, f.target));
                return;
            }
            let (Some(drawn), layout, hover_progress, hovered, ui_built, zone_mounted) = (
                hud.drawn.take(),
                hud.layout,
                hud.hover.progress(),
                hud.hover.hovered,
                hud.hover.ui_built(),
                hud.hover.zone_mounted(),
            ) else {
                let stale = hud.hover.ui_built() || hud.hover.zone_mounted();
                if stale {
                    f.rt.invalidate();
                }
                drop(clear_pass(f.encoder, f.target));
                return;
            };
            let submit_stale = hud.hover.view_submit_stale(hud.model.is_hands_free());
            let geom =
                hover_lock::WingGeom::compute(&drawn, layout, glass_hud, hover_progress, hovered);
            let want_zone = glass_hud && can_hover && drawn.pose.opacity > 0.005;
            let sensor_moved =
                want_zone && zone_mounted && hud.hover.sensor_moved(geom.hover_sensor);
            let uniforms = {
                let p = painter(&mut self.gpu, f);
                p.write_with_hud(
                    &drawn,
                    layout,
                    target,
                    glass_hud,
                    geom.right_ext,
                    |buffer, data| f.write_buffer(buffer, 0, data),
                )
            };
            // Draw the pill (dots and the Liquid Glass capsule, widened for
            // hover) directly into the drawable, then composite Lock / Submit
            // over it when present.
            if let Some((_, p)) = &self.gpu {
                p.draw(f.encoder, f.target, &uniforms);
            }
            if ui_built {
                f.ui.set_fade_stops(f.rt.fade_stops());
                f.ui.prepare(
                    f.device,
                    f.queue,
                    &mut f.rt.text.atlas,
                    &f.rt.instances,
                    f.size,
                );
                f.ui.encode_layers(f.encoder);
                let count = f.rt.instances.len() as u32;
                f.ui.draw_target_range_with(
                    f.encoder,
                    f.target,
                    f.format,
                    wgpu::LoadOp::Load,
                    0..count,
                    &mut |_, _| {},
                );
            }
            let view_dirty = hover_step_changed
                || hover_was_active != hover_is_active
                || was_hovered != hovered
                || zone_mounted != want_zone
                || sensor_moved
                || submit_stale
                || (!glass_hud && ui_built);
            f.rt.state.drawn = Some(drawn);
            if view_dirty {
                f.rt.invalidate();
            }
        }

        #[cfg(not(target_os = "macos"))]
        {
            let hud = &mut f.rt.state;
            hud.reduce = reduce;
            let now = Instant::now();
            if hud.model.active() {
                // Windows paces the HUD with its own timer, and Rune caps the `dt`
                // it hands a compositor at one resume step, so `f.dt` is not the
                // real gap there (`wall_dt`).
                #[cfg(target_os = "windows")]
                let dt = windows_pacing::wall_dt(hud.stepped_at, now, f.dt as f32);
                #[cfg(not(target_os = "windows"))]
                let dt = f.dt as f32;
                hud.drawn = Some(hud.model.step(now, dt, reduce));
                #[cfg(target_os = "windows")]
                {
                    hud.stepped_at = Some(now);
                }
            }
            let active = hud.model.active();
            hud.animating.store(active, Ordering::Release);
            if active {
                hud.follow_pointer(Instant::now());
            }
            if !active {
                hud.fade_out();
                drop(clear_pass(f.encoder, f.target));
                return;
            }
            let (Some(drawn), layout) = (hud.drawn.take(), hud.layout) else {
                drop(clear_pass(f.encoder, f.target));
                return;
            };
            // The frame clock a recording's HUD is judged by: see `reshow_due`, and
            // the reference Windows' `poll` arms its timer from. `wall_dt` measures
            // from `stepped_at`, which only a stepping frame sets.
            #[cfg(target_os = "windows")]
            {
                hud.last_drawn = Some(now);
            }
            self.draw(f, &drawn, layout, target);
            f.rt.state.drawn = Some(drawn);
        }
    }
}

#[cfg(test)]
mod tests;
