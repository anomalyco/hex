//! Silent HUD echo confirmation beside Hex's floating dictation indicator.
//!
//! Zero TTS, zero audio chimes: every executed Voice Remote command flashes a
//! compact 900 ms pill using rune-theme-opencode tokens and polite AccessKit
//! status semantics, then releases its GPU surface when hidden.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rune::{
    Anim, Cx, El, OverlayHandle, OverlayOptions, OverlayPlacement, OverlaySpec, ScreenEdge, row,
    text,
};

use super::grammar::ScrollDirection;
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::live_text::{Place, Spot};

/// Overlay bounds: wide enough for a compact session echo on one line.
/// Tall enough that the glass shell's shadow fades out inside the window.
pub(crate) const SIZE: (f32, f32) = (320.0, 72.0);
const PILL_H: f32 = 32.0;
const PAD: f32 = (SIZE.1 - PILL_H) / 2.0;
const ECHO_VISIBLE: Duration = Duration::from_millis(900);
const FADE: Duration = Duration::from_millis(150);

/// Semantic echo shown on the non-activating companion HUD pill.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum EchoKind {
    ScrollUp,
    ScrollDown,
    ScrollTop,
    ScrollBottom,
    SwitchedTo(String),
    SwitchedBack(String),
    NoPreviousSession,
    MultipleMatchingSessions,
    OpenCodeNotRunning,
}

impl EchoKind {
    pub(crate) const fn from_scroll(direction: ScrollDirection) -> Self {
        match direction {
            ScrollDirection::Up => Self::ScrollUp,
            ScrollDirection::Down => Self::ScrollDown,
            ScrollDirection::Top => Self::ScrollTop,
            ScrollDirection::Bottom => Self::ScrollBottom,
        }
    }

    /// Localized compact HUD text.
    pub(crate) fn text(&self) -> String {
        match self {
            Self::ScrollUp => tr("↑ Scroll").to_owned(),
            Self::ScrollDown => tr("↓ Scroll").to_owned(),
            Self::ScrollTop => tr("⇈ Top").to_owned(),
            Self::ScrollBottom => tr("⇊ Bottom").to_owned(),
            Self::SwitchedTo(session) => tr_fill("↳ {}", session),
            Self::SwitchedBack(session) => tr_fill("↶ {}", session),
            Self::NoPreviousSession => tr("No previous session").to_owned(),
            Self::MultipleMatchingSessions => tr("Multiple matching sessions").to_owned(),
            Self::OpenCodeNotRunning => tr("OpenCode isn't running").to_owned(),
        }
    }
}

#[derive(Default)]
pub(crate) struct EchoPlate {
    pub(crate) message: Option<String>,
    pub(crate) shown: bool,
}

#[derive(Default)]
struct ActiveEcho {
    expires_at: Option<Instant>,
}

impl ActiveEcho {
    fn arm(&mut self, now: Instant, visible: Duration) -> Instant {
        let deadline = now + visible;
        self.expires_at = Some(deadline);
        deadline
    }

    fn expire(&mut self, deadline: Instant, now: Instant) -> bool {
        if self.expires_at != Some(deadline) || now < deadline {
            return false;
        }
        self.expires_at = None;
        true
    }
}

static OVERLAY: OnceLock<OverlayHandle<EchoPlate>> = OnceLock::new();
static PLACE: OnceLock<Place> = OnceLock::new();
static ACTIVE: Mutex<ActiveEcho> = Mutex::new(ActiveEcho { expires_at: None });
static TIMER: OnceLock<Sender<Instant>> = OnceLock::new();

fn placement(spot: Spot) -> OverlayPlacement {
    match spot {
        Spot::Edge(edge, margin) => OverlayPlacement::Edge {
            edge,
            margin: margin - PAD,
            align: rune::Align::Center,
            inset: 0.0,
        },
        Spot::Global { x, y, below } => OverlayPlacement::Rect {
            x: x - SIZE.0 / 2.0,
            y: if below { y - PAD } else { y - SIZE.1 + PAD },
            width: SIZE.0,
            height: SIZE.1,
        },
    }
}

/// Installs the click-through echo pill overlay. While Labs › Voice remote is
/// off (default), prewarm is false and release_gpu_when_hidden holds no GPU
/// surface and spawns no timer thread.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn install<S: 'static>(app: &mut rune::App<S>, place: Place) {
    let spec = OverlaySpec::new("Hex voice remote echo", SIZE, view)
        .edge(ScreenEdge::Top)
        .margin(0.0)
        .align(rune::Align::Center)
        .inset(0.0)
        .interactive(false)
        .options(OverlayOptions {
            prewarm: crate::labs::voice_remote(),
            ..Default::default()
        })
        .frame_latency(1)
        .release_gpu_when_hidden();
    let handle = app.overlay(spec, EchoPlate::default());
    let _ = OVERLAY.set(handle);
    let _ = PLACE.set(place);
}

/// Displays echo beside the HUD for 900 ms.
pub(crate) fn show_echo(echo: &EchoKind) {
    let (Some(overlay), Some(place)) = (OVERLAY.get(), PLACE.get().copied()) else {
        return;
    };
    let message = echo.text();
    let deadline = ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .arm(Instant::now(), ECHO_VISIBLE);
    schedule(deadline);
    let handle = overlay.clone();
    overlay.update(move |plate, tx| {
        plate.message = Some(message);
        tx.instant();
        if !plate.shown {
            handle.set_placement(Some(placement(place())));
            handle.show();
            plate.shown = true;
        }
    });
}

fn schedule(deadline: Instant) {
    let sender = TIMER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("hex-voice-remote-echo".into())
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
    let expired = ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expire(deadline, Instant::now());
    if !expired {
        return;
    }
    let Some(overlay) = OVERLAY.get() else {
        return;
    };
    let handle = overlay.clone();
    overlay.update(move |plate, _| {
        if ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .expires_at
            .is_some()
        {
            return;
        }
        plate.message = None;
        if plate.shown {
            handle.fade_out(FADE);
            plate.shown = false;
        }
    });
}

pub(crate) fn view(plate: &EchoPlate, cx: &mut Cx<EchoPlate>) -> El {
    let glass = crate::rune_ui::glass::on();
    let kit = rune_theme_opencode::kit(cx.system_dark() || glass);
    let hair = 1.0 / cx.env().scale;
    let root = row()
        .key("voice-remote-echo")
        .w_full()
        .h_full()
        .center()
        .px(4.0)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    let Some(message) = &plate.message else {
        return root;
    };
    let pill = row()
        .key("echo-pill")
        .role("status")
        .label(message.clone())
        .h(PILL_H)
        .max_w(SIZE.0 - 8.0)
        .px(12.0)
        .center_y()
        .radius(PILL_H / 2.0);
    let pill = crate::rune_ui::glass::dress(pill, crate::rune_ui::glass::Lift::Pill, |pill| {
        pill.fill(kit.c.bg_base).border(hair, kit.c.border_base)
    });
    let pill = pill.child(
        text(message.clone())
            .key("echo-label")
            .truncate()
            .font(kit.ty.ui_medium)
            .color(kit.c.text_base)
            .a11y_hidden(),
    );
    root.child(pill)
}
