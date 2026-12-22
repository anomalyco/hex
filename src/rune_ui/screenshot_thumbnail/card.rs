//! How the stack draws: each card where its flight has it, heading for
//! its slot, the newest in the corner. Its flight places it every frame,
//! so the layout's own springs stay out of the way.

mod actions;
pub(super) mod drag;
mod glyphs;
mod menu;
mod metadata;
mod picture;

use rune::{Anim, Cursor, Cx, El, Spring, SpringPair, Transition, Tx, el};

use super::flight::{lifted, mix};
use super::swipe::HIDE_ACTIONS_EPS;
use super::{CardKey, Cards, Entry, FADE, LEAVE, Lent, RADIUS, REDUCED, TRAVEL_SCALE};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, Paint};
use crate::rune_ui::glass;

pub(crate) fn view(s: &Cards, cx: &mut Cx<Cards>) -> El {
    let p = glass::paint(cx.system_dark(), cx.env().scale);
    let (sw, sh) = s.screen;
    let reduced = cx.is_reduced_motion();
    let reduced_transparency = cx.system_reduced_transparency();
    s.reduced.set(reduced);
    let mut root = el()
        .key("screenshot-thumbnail")
        .size(sw, sh)
        .on_window_focus(|s: &mut Cards, on, tx| {
            if !on {
                s.focused = None;
                tx.blur();
                tx.wake_after(std::time::Duration::ZERO);
            }
        })
        .on_wheel(|s: &mut Cards, ev, _| s.wheel_root(ev))
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    for card in &s.cards {
        if s.swipe_active(card.id) && card.lent != Lent::Away {
            root = root.child(swipe_guard(card.id, card.flight.rect()));
        }
        root = root.child(entry(p, card, s, reduced, reduced_transparency));
    }
    // Above everything, over exactly what was shot.
    if let Some(flash) = s.flash.as_ref().filter(|_| !reduced) {
        root = root.child(super::shutter::view(p, flash));
    }
    if let Some(panel) = s.confirmation(p) {
        root = root.child(panel);
    }
    root
}

/// One card where its flight has it: flat and square as the shot it was
/// on the display, a card with its corner and shadow once it has lifted
/// off. Flying and editor-lent cards stay non-hit so clicks and
/// card shortcuts only act on settled, visible cards.
fn entry(p: Paint, card: &Entry, s: &Cards, reduced: bool, reduced_transparency: bool) -> El {
    let k = p.k;
    let id = card.id;
    let swiping = s.swipe_active(id);
    let swipe_offset = s.swipe_offset(id);
    let settled = card.flight.resting() && card.lent == Lent::No;
    let active = settled
        && !swiping
        && swipe_offset.abs() <= HIDE_ACTIONS_EPS
        && (s.hovered == Some(id) || s.focused == Some(id) || s.menu == Some(id))
        && s.file_drag.is_none()
        && s.deletion.is_none();
    card.drawn.set(true);
    let rect = card.flight.rect();
    let [x, y, w, h] = rect;
    let shifted = [x + swipe_offset, y, w, h];
    let lift = card.flight.lift();
    let away = card.lent == Lent::Away;
    let opacity = if away {
        0.0
    } else {
        s.swipe_opacity(swipe_offset, w)
    };
    let mut shell = el()
        .key(format!("card-{id}"))
        .absolute(shifted[0], shifted[1])
        .size(w, h)
        .radius(mix(0.0, RADIUS, lift))
        .fill(k.c.bg_base)
        .opacity(opacity)
        .opacity_motion(if reduced {
            Anim::from(REDUCED)
        } else {
            Anim::INSTANT
        });
    let glass = glass::on();
    if glass {
        for shadow in glass::shadows(glass::Lift::Card) {
            shell = shell.box_shadow(lifted(shadow, lift));
        }
    } else {
        for shadow in &k.elevation.floating {
            shell = shell.box_shadow(lifted(*shadow, lift));
        }
    }
    let edge = el()
        .absolute(0.0, 0.0)
        .size(w, h)
        .radius(mix(0.0, RADIUS, lift));
    let edge = if glass {
        glass::rim(edge)
    } else {
        edge.border(p.hair, k.c.border_weak)
    };
    let shell = picture::paint(shell, p, card, w, h, lift, active, reduced_transparency)
        .child(edge.opacity(lift))
        .motion(Spring::NONE)
        .transition(travel(shifted, reduced, s));
    if away {
        return shell.a11y_hidden();
    }
    let shell = if let Some(recording) = &card.shot.recording {
        let tw = card.flight.target()[2].max(1.0);
        let arrived = (2.0 - w / tw).clamp(0.0, 1.0);
        let opacity = if active { 0.0 } else { arrived };
        let motion = if reduced || !settled {
            Anim::INSTANT
        } else {
            Anim::from(FADE)
        };
        shell.child(
            metadata::badge(p, recording, w, h, id)
                .opacity(opacity)
                .opacity_motion(motion)
                .a11y_hidden(),
        )
    } else {
        shell
    };
    // Rune tells only the element a drag began on that it ended, so a
    // button's drag keeps the buttons mounted, unseen, until then.
    let dragged = s.file_drag == Some(id) && s.action_drag;
    let shell = if active || dragged {
        let actions = actions::view(
            p,
            card,
            w,
            h,
            s.confirm_delete,
            reduced_transparency,
            &s.save_folder,
        )
        .opacity(if dragged { 0.0 } else { 1.0 })
        .opacity_motion(Anim::INSTANT);
        shell.child(if dragged {
            actions.inert().a11y_hidden()
        } else {
            actions
        })
    } else {
        shell
    };
    if !settled {
        // A new capture can move the source card while its OS drag or swipe is live.
        let shell = drag::ended(shell, id);
        let shell = if swiping {
            shell
                .hit()
                .on_wheel(move |s: &mut Cards, ev, tx| s.wheel(id, ev, tx))
        } else {
            shell
        };
        return shell.a11y_hidden();
    }
    let a11y_name = match &card.shot.recording {
        Some(recording) => metadata::label(recording),
        None => tr("Screenshot").to_owned(),
    };
    let recording = card.shot.recording.is_some();
    let shell = shell
        .role("button")
        .label(a11y_name)
        .cursor(Cursor::Default)
        .focusable(true)
        .keyboard_focus_only()
        .on_focus_within_change(move |s: &mut Cards, on, tx| s.focus_card(id, on, tx))
        .on_key(move |s: &mut Cards, event, tx| {
            if s.hovered.is_some() {
                return false;
            } // handled by the session tap
            let action = if event.key == rune::Key::Escape || event.is_command('w') {
                CardKey::Close
            } else if event.is_command('c') {
                CardKey::Copy
            } else if event.is_command('e') {
                CardKey::Edit
            } else if event.is_command('s') {
                CardKey::Reveal
            } else {
                return false;
            };
            s.act(id, action, tx);
            true
        })
        .on_press(move |s: &mut Cards, tx: &mut Tx| s.act(id, CardKey::Edit, tx))
        // Rune also routes Shift+F10 and Menu here from focused child controls.
        .on_secondary_press(move |s: &mut Cards, press, tx| {
            if s.deletion.is_some() || s.busy(id) {
                return;
            }
            s.menu = Some(id);
            menu::full(id, recording, s.confirm_delete, press, tx)
        })
        .hit()
        .on_wheel(move |s: &mut Cards, ev, tx| s.wheel(id, ev, tx))
        .on_hover_change(move |s: &mut Cards, on, tx| {
            if on {
                s.hover(Some(id));
            } else if s.hovered == Some(id) {
                s.hover(None);
            }
            tx.animated();
            tx.wake_after(std::time::Duration::ZERO);
        });
    let shell = drag::source(shell, p, id, false, reduced_transparency);
    if let Some((text, _)) = &card.note
        && (!active || text != super::files::copied_note(recording))
    {
        return shell.child(note(p, text, w, h, active, recording));
    }
    shell
}

/// Transparent sibling emitted behind a card while a swipe is actively held so
/// macOS keeps `ignoresMouseEvents == false` over the resting slot even after
/// the card slides out from under the stationary pointer.
fn swipe_guard(id: u64, [x, y, w, h]: [f32; 4]) -> El {
    el().key(format!("card-{id}-swipe-guard"))
        .absolute(x, y)
        .size(w, h)
        .hit()
        .on_wheel(move |s: &mut Cards, ev, tx| s.wheel(id, ev, tx))
        .transition(Transition::none())
        .a11y_hidden()
}

/// How a card comes and goes. It comes as its flight brings it, so it
/// shows whole from its first frame; it goes past the display's nearest
/// edge, leaning back about the corner it rests in. Reduce Motion only
/// fades.
fn travel(rect: [f32; 4], reduced: bool, s: &Cards) -> Transition {
    if reduced {
        Transition::opacity().springs(SpringPair::new(REDUCED, REDUCED))
    } else {
        let leave = Transition::offset(s.offscreen(rect), 0.0)
            .combined(Transition::scale_anchor(TRAVEL_SCALE, s.layout.anchor()));
        Transition::asymmetric(Transition::identity(), leave).springs(SpringPair::new(FADE, LEAVE))
    }
}

fn edit_label(recording: bool) -> &'static str {
    if recording {
        tr("Open video editor")
    } else {
        tr("Annotate")
    }
}

fn delete_label(confirm_delete: bool) -> &'static str {
    if confirm_delete {
        tr("Delete…")
    } else {
        tr("Delete")
    }
}

/// Short status feedback pill. While actions are visible it sits in the
/// upper band; at rest it sits at the bottom on screenshots, or at the top
/// on recordings so it clears the bottom-center facts badge.
fn note(p: Paint, text: &str, w: f32, h: f32, active: bool, recording: bool) -> El {
    let k = p.k;
    let height = CAPSULE.row_h - 2. * CAPSULE.chip_inset;
    let y = if active {
        CAPSULE.header_h
    } else if recording {
        CAPSULE.icon_gap
    } else {
        h - height - CAPSULE.icon_gap
    };
    let inset = if active {
        CAPSULE.banner_h + CAPSULE.row_gap
    } else {
        CAPSULE.icon_gap
    };
    let width = (w - 2. * inset).max(0.);
    let mut pill = rune::row()
        .max_w(width)
        .h(height)
        .px(CAPSULE.icon_gap)
        .center_y()
        .radius(k.radius.lg);
    if glass::on() {
        pill = glass::shell(pill, glass::Lift::Pill);
    } else {
        pill = pill.fill(k.c.bg_base);
        for shadow in &k.elevation.floating {
            pill = pill.box_shadow(*shadow);
        }
    }
    rune::row()
        .key("note")
        .absolute(inset, y)
        .size(width, height)
        .center()
        .role("status")
        .label(text.to_owned())
        .child(
            pill.child(
                rune::text(text.to_owned())
                    .font(crate::rune_ui::capture_capsule::surface::small())
                    .color(p.text())
                    .single_line()
                    .a11y_hidden(),
            ),
        )
}
