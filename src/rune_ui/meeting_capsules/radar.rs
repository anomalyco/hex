//! Labs › Meeting radar on the recording pill: the expanded pill's subtle
//! call-audio mute row and the quiet "tap on the shoulder" alert card.

use std::time::{Duration, Instant};

use rune::{Anim, Cursor, El, Spring, Transition, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant};

use super::super::controls::{CAPSULE, Paint, PushSize, status_dot};
use super::super::glass;
use super::metrics::{PANEL_PAD, PANEL_RADIUS, PANEL_WIDTH, ROW_GAP, ROW_HEIGHT};
use super::state::State;
use super::stay::Stay;
use super::{Capsule, ControllerCommand};
use crate::desktop::i18n::{tr, tr_fill, tr_named};
use crate::meeting::radar::RadarAlert;

/// Extra vertical room in `RECORDING_WINDOW` so an open pill and a Radar alert
/// card fit together in any corner without clipping.
pub(super) const WINDOW_EXTRA: f32 = 148.0;

/// How long an untouched Radar alert card stays before fading out.
pub(super) const ALERT_STAY: Duration = Duration::from_secs(20);

/// Smooth exit fade once dismissed or expired.
const EXIT_FADE: Duration = Duration::from_millis(180);

struct ActiveAlert {
    alert: RadarAlert,
    stay: Stay,
    hovered: bool,
    leaving_at: Option<Instant>,
}

/// Per-capsule state for the quiet Radar alert card.
#[derive(Default)]
pub(super) struct CardState {
    active: Option<ActiveAlert>,
}

impl CardState {
    pub(super) fn show(&mut self, alert: RadarAlert) {
        self.active = Some(ActiveAlert {
            alert,
            stay: Stay::new(ALERT_STAY),
            hovered: false,
            leaving_at: None,
        });
    }

    /// Updates the context snippet (and speaker if newly resolved) when the
    /// same watched term repeats within the 25 s cooldown, without re-opening
    /// a dismissed card or resetting the 20 s stay.
    pub(super) fn update_preview(
        &mut self,
        term: &str,
        speaker: Option<String>,
        context: String,
    ) -> bool {
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        if active.leaving_at.is_some() || !active.alert.term.eq_ignore_ascii_case(term) {
            return false;
        }
        if speaker.is_some() {
            active.alert.speaker = speaker;
        }
        if !context.is_empty() {
            active.alert.context = context;
        }
        true
    }

    pub(super) fn dismiss(&mut self) {
        if let Some(active) = self.active.as_mut()
            && active.leaving_at.is_none()
        {
            active.leaving_at = Some(Instant::now());
        }
    }

    pub(super) fn clear(&mut self) -> bool {
        self.active.take().is_some()
    }

    pub(super) fn set_hovered(&mut self, inside: bool) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        active.hovered = inside;
        if inside {
            active.stay.pause();
        } else {
            active.stay.resume();
        }
    }

    fn opacity(&self) -> f32 {
        let Some(active) = &self.active else {
            return 0.0;
        };
        let Some(since) = active.leaving_at else {
            return 1.0;
        };
        (1.0 - since.elapsed().as_secs_f32() / EXIT_FADE.as_secs_f32()).clamp(0.0, 1.0)
    }
}

/// Steps the alert card's 20 s hover-paused stay and 180 ms exit fade.
pub(super) fn poll(capsule: &mut Capsule, tx: &mut Tx) -> bool {
    if !crate::labs::meeting_radar() {
        return capsule.radar.clear();
    }
    let Some(active) = capsule.radar.active.as_mut() else {
        return false;
    };
    if let Some(since) = active.leaving_at {
        if since.elapsed() >= EXIT_FADE {
            capsule.radar.active = None;
            return true;
        }
        tx.wake_after(Duration::from_millis(16));
        return true;
    }
    if !active.hovered && active.stay.nearly_over() {
        active.leaving_at = Some(Instant::now());
        tx.wake_after(Duration::from_millis(16));
        return true;
    }
    if active.stay.running() {
        tx.wake_after(active.stay.left());
    }
    false
}

/// Height added to the open pill's action block while Labs › Meeting radar is on.
pub(super) fn mute_row_height() -> f32 {
    if crate::labs::meeting_radar() {
        ROW_HEIGHT + ROW_GAP
    } else {
        0.0
    }
}

/// The subtle call-audio mute row on the expanded recording pill.
pub(super) fn mute_row(p: Paint, capsule: &Capsule, open: bool) -> Option<El> {
    if !crate::labs::meeting_radar() {
        return None;
    }
    let muted = crate::meeting::playback_muted();
    let glyph = if muted {
        &crate::rune_ui::icons::SPEAKER
    } else {
        &crate::rune_ui::icons::MUTE
    };
    let label = if muted {
        tr("Unmute call audio")
    } else {
        tr("Mute call audio")
    };
    let presence = capsule.action_presence(1).opacity;
    Some(super::panel::panel_row(
        p,
        "mute-playback",
        glyph,
        label,
        None,
        true,
        false,
        open,
        presence,
        toggle_playback_mute,
    ))
}

fn toggle_playback_mute(capsule: &mut Capsule, tx: &mut Tx) {
    let next = !crate::meeting::playback_muted();
    crate::meeting::radar::set_playback_muted(next);
    capsule.send(ControllerCommand::SetPlaybackMuted(next));
    capsule.stir(tx);
}

fn alert_header(alert: &RadarAlert) -> String {
    match alert.speaker.as_deref() {
        Some(speaker) if !speaker.is_empty() => tr_named(
            "{speaker} mentioned \"{term}\"",
            &[("speaker", speaker), ("term", &alert.term)],
        ),
        _ => tr_fill("Someone mentioned \"{}\"", &alert.term),
    }
}

fn action_button(
    p: Paint,
    key: &'static str,
    label: &str,
    primary: bool,
    on_press: impl Fn(&mut Capsule, &mut Tx) + 'static,
) -> El {
    Button::new(label)
        .variant(if primary {
            ButtonVariant::Contrast
        } else {
            ButtonVariant::Neutral
        })
        .build_small_push(p.k)
        .key(key)
        .radius(CAPSULE.inner(CAPSULE.button_inset))
        .cursor(Cursor::Pointer)
        .no_window_drag()
        .on_press_tx(on_press)
}

/// Renders the quiet "Tap on the Shoulder" alert card beside the recording pill.
pub(super) fn card(p: Paint, capsule: &Capsule) -> Option<El> {
    if !crate::labs::meeting_radar() {
        return None;
    }
    let active = capsule.radar.active.as_ref()?;
    let opacity = capsule.radar.opacity();
    if opacity <= 0.0 {
        return None;
    }
    let header = alert_header(&active.alert);
    let muted = crate::meeting::playback_muted();
    let primary = if muted {
        action_button(p, "radar-unmute", tr("Unmute"), true, |c, tx| {
            crate::meeting::radar::set_playback_muted(false);
            c.send(ControllerCommand::SetPlaybackMuted(false));
            c.radar.dismiss();
            c.stir(tx);
        })
    } else {
        action_button(p, "radar-open", tr("Open"), true, |c, tx| {
            if let (Some(open), Some(State::Recording { recording, .. })) =
                (&c.open_meeting, c.drawn())
            {
                open(recording.id.clone());
            }
            c.radar.dismiss();
            c.stir(tx);
        })
    };
    let dismiss = action_button(p, "radar-dismiss", tr("Dismiss"), false, |c, tx| {
        c.radar.dismiss();
        c.stir(tx);
    });

    let mut body = col()
        .key("radar-alert")
        .role("status")
        .label(&header)
        .w(PANEL_WIDTH)
        .padding(PANEL_PAD + 4.0)
        .gap(6.0)
        .radius(PANEL_RADIUS)
        .clip_rounded(PANEL_RADIUS)
        .opacity(opacity)
        .opacity_motion(Anim::INSTANT)
        .motion(Spring::NONE)
        .transition(Transition::none())
        .hit()
        .on_hover_change(|c: &mut Capsule, inside, tx| {
            c.radar.set_hovered(inside);
            c.stir(tx);
        })
        .child(
            row()
                .key("radar-header-row")
                .gap(8.0)
                .center_y()
                .child(status_dot(p.accent()))
                .child(
                    text(header)
                        .key("radar-header")
                        .font(p.k.ty.ui_medium)
                        .color(p.text())
                        .max_lines(2)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0)
                        .a11y_hidden(),
                ),
        );
    if !active.alert.context.is_empty() {
        body = body.child(
            text(active.alert.context.clone())
                .key("radar-context")
                .font(p.k.ty.text_small)
                .color(p.muted())
                .max_lines(2)
                .wrap(),
        );
    }
    body = body.child(
        row()
            .key("radar-actions")
            .pt(2.0)
            .gap(6.0)
            .justify_end()
            .child(dismiss)
            .child(primary),
    );
    Some(glass::dress(body, glass::Lift::Card, |mut body| {
        body = body.fill(p.k.c.bg_base).border(p.hair, p.k.c.border_base);
        for shadow in &p.k.elevation.overlay {
            body = body.box_shadow(*shadow);
        }
        body
    }))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::cell::Cell;
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    use rune::text::TextSystem;
    use rune::{Env, Runtime};

    use super::*;
    use crate::app_settings::{LabsSettings, MeetingIndicatorCorner};
    use crate::rune_ui::meeting_capsules::{
        Kind, Live, RECORDING_WINDOW, Recording, offer_surface, presence, screen, throw, view,
    };

    struct LabGuard;
    impl LabGuard {
        fn enable() -> Self {
            crate::meeting::radar::set_playback_muted(false);
            crate::labs::apply(&LabsSettings {
                meeting_radar: true,
                meeting_radar_terms: vec!["Alex".into(), "Phoenix".into()],
                ..LabsSettings::default()
            });
            Self
        }
    }
    impl Drop for LabGuard {
        fn drop(&mut self) {
            crate::meeting::radar::set_playback_muted(false);
            crate::labs::apply(&LabsSettings::default());
        }
    }

    fn pill_runtime() -> (
        Runtime<Capsule>,
        mpsc::Receiver<ControllerCommand>,
        Arc<Mutex<Vec<String>>>,
    ) {
        let (commands, received) = mpsc::sync_channel(8);
        let opened = Arc::new(Mutex::new(Vec::new()));
        let opened_sink = Arc::clone(&opened);
        let kind = Kind::Recording(Recording {
            id: "rec-radar".into(),
            title: "Architecture sync".into(),
            started: Instant::now(),
            automatic: false,
            warning: None,
        });
        let presentation = offer_surface::Presentation::for_kind(&kind, false);
        let capsule = Capsule {
            state: State::from_kind(kind, false, None),
            presentation,
            stage: Default::default(),
            surface: presence::Surface::shown(),
            live: Live::default(),
            radar: Default::default(),
            waveform: None,
            deadlines: Default::default(),
            commands,
            hide: None,
            show: None,
            keep_recording: None,
            open_meeting: Some(Arc::new(move |id| {
                opened_sink.lock().unwrap().push(id);
            })),
            resize: None,
            choose: Arc::new(|_| {}),
            corner: MeetingIndicatorCorner::TopRight,
            display: None,
            shift: None,
            retarget: None,
            throw: throw::Throw::default(),
            reduced: Cell::new(false),
            scale: Cell::new(2.0),
            screen: screen::primary_screen_size,
            displays: screen::displays,
            save_anchor: Arc::new(|_, _| {}),
            dock: None,
        };
        let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = crate::rune_ui::offscreen::runtime(
            capsule,
            view,
            RECORDING_WINDOW,
            Env {
                system_dark: true,
                scale: 2.0,
            },
            text,
        );
        rt.poll = Some(|c: &mut Capsule, now, tx: &mut Tx| {
            let mut changed = c.step_stage(now, tx);
            changed |= super::poll(c, tx);
            changed
        });
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        (rt, received, opened)
    }

    fn tap(rt: &mut Runtime<Capsule>, key: &str) {
        let (x, y) = rt
            .find(key)
            .unwrap_or_else(|| panic!("missing element {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn texts(rt: &Runtime<Capsule>) -> Vec<String> {
        rt.elements().into_iter().filter_map(|e| e.text).collect()
    }

    #[test]
    fn radar_pill_mute_and_alert_actions_work_end_to_end_and_stay_inert_when_lab_off() {
        // Lab off by default: neither mute-playback nor radar-alert renders.
        crate::labs::apply(&LabsSettings::default());
        let (mut rt_off, _, _) = pill_runtime();
        rt_off.update(|c, tx| {
            c.set_hovered(true);
            c.radar.show(RadarAlert {
                term: "Phoenix".into(),
                speaker: Some("Alex".into()),
                context: "Can Alex review the Phoenix rollout?".into(),
                via_jev: false,
            });
            tx.instant();
        });
        for _ in 0..40 {
            rt_off.frame(1.0 / 60.0);
        }
        assert!(rt_off.find("mute-playback").is_none());
        assert!(rt_off.find("radar-alert").is_none());

        // Enable Labs › Meeting radar.
        let _lab = LabGuard::enable();
        let (mut rt, received, opened) = pill_runtime();
        rt.update(|c, tx| {
            c.set_hovered(true);
            tx.instant();
        });
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("mute-playback").is_some());
        assert!(texts(&rt).iter().any(|t| t == "Mute call audio"));

        // Click Mute call audio -> mutes playback and sends SetPlaybackMuted(true).
        tap(&mut rt, "mute-playback");
        assert!(crate::meeting::playback_muted());
        assert!(matches!(
            received.try_recv().unwrap(),
            ControllerCommand::SetPlaybackMuted(true)
        ));
        assert!(texts(&rt).iter().any(|t| t == "Unmute call audio"));
        assert!(texts(&rt).iter().any(|t| t == "Call audio muted"));

        // Trigger a named-speaker Radar alert while muted -> shows Unmute + Dismiss.
        rt.update(|c, _| {
            c.set_hovered(false);
            c.radar.show(RadarAlert {
                term: "Phoenix".into(),
                speaker: Some("Alex".into()),
                context: "Alex asked whether Phoenix is ready to merge.".into(),
                via_jev: false,
            });
        });
        for _ in 0..20 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("radar-alert").is_some());
        assert!(rt.find("radar-unmute").is_some());
        assert!(rt.find("radar-dismiss").is_some());
        assert!(texts(&rt).iter().any(|t| t == "Alex mentioned \"Phoenix\""));
        assert!(
            texts(&rt)
                .iter()
                .any(|t| t == "Alex asked whether Phoenix is ready to merge.")
        );

        // Hover pauses the 20 s stay, and preview update refreshes context in place.
        rt.update(|c, _| {
            c.radar.set_hovered(true);
            assert!(c.radar.update_preview(
                "Phoenix",
                Some("Alex".into()),
                "Updated context line on Phoenix.".into(),
            ));
        });
        rt.frame(1.0 / 60.0);
        assert!(
            texts(&rt)
                .iter()
                .any(|t| t == "Updated context line on Phoenix.")
        );

        // Pressing Unmute restores call audio immediately and dismisses the card.
        tap(&mut rt, "radar-unmute");
        assert!(!crate::meeting::playback_muted());
        assert!(matches!(
            received.try_recv().unwrap(),
            ControllerCommand::SetPlaybackMuted(false)
        ));
        std::thread::sleep(Duration::from_millis(200));
        rt.frame(1.0 / 60.0);
        assert!(rt.find("radar-alert").is_none());
        // Preview update after dismiss never re-opens a dismissed alert.
        assert!(!rt.state.radar.update_preview(
            "Phoenix",
            None,
            "Ignored repeat inside cooldown.".into(),
        ));

        // Trigger an unnamed-speaker alert while unmuted -> shows Someone + Open + Dismiss.
        rt.update(|c, _| {
            c.radar.show(RadarAlert {
                term: "Sam".into(),
                speaker: None,
                context: "Did Sam sign off on the numbers?".into(),
                via_jev: true,
            });
        });
        rt.frame(1.0 / 60.0);
        assert!(texts(&rt).iter().any(|t| t == "Someone mentioned \"Sam\""));
        assert!(rt.find("radar-open").is_some());
        tap(&mut rt, "radar-open");
        assert_eq!(*opened.lock().unwrap(), vec!["rec-radar".to_owned()]);
    }
}
