//! How the stack draws: each card where its flight has it, heading for
//! its slot, the newest in the corner. Its flight places it every frame,
//! so the layout's own springs stay out of the way.

use rune::{Anim, Cursor, Cx, El, PopupItem, PopupMenu, Spring, SpringPair, Transition, Tx, el};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

use super::flight::{lifted, mix};
use super::{
    CLOSE_INSET, CLOSE_RADIUS, CardKey, Cards, Entry, FADE, LEAVE, Lent, PILL_H, RADIUS, REDUCED,
    TRAVEL_SCALE,
};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, Paint};
use crate::rune_ui::glass;
use rune_theme_opencode::icons;

static PIN: rune::Icon = rune::Icon {
    name: "hex-pin",
    view: 16.,
    body: r#"<path d="M9 1.5 14.5 7M10 2.5 6 6.5 3.5 6 2 7.5 8.5 14 10 12.5 9.5 10 13.5 6M5.25 10.75 1.5 14.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(crate) fn view(s: &Cards, cx: &mut Cx<Cards>) -> El {
    let p = glass::paint(cx.system_dark(), cx.env().scale);
    let (sw, sh) = s.screen;
    let reduced = cx.is_reduced_motion();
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
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    let any_dragging = s.dragging.is_some();
    for card in &s.cards {
        root = root.child(entry(p, card, s, reduced));
    }
    if any_dragging || s.trash.swallowing() {
        root = root.child(super::trash_view::view(p, s, reduced));
    }
    root = root.children(super::trash_view::ghosts(p, s));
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
/// off. Flying, dragged, and editor-lent cards stay non-hit so clicks and
/// card shortcuts only act on settled, visible cards.
fn entry(p: Paint, card: &Entry, s: &Cards, reduced: bool) -> El {
    let k = p.k;
    let id = card.id;
    let dragged = s.dragging == Some(id);
    let active = (s.hovered == Some(id) || s.focused == Some(id) || s.menu == Some(id))
        && s.dragging.is_none()
        && s.file_drag.is_none()
        && s.deletion.is_none();
    card.drawn.set(true);
    let rect = card.flight.rect();
    let [x, y, w, h] = rect;
    let lift = card.flight.lift();
    let away = card.lent == Lent::Away;
    let mut shell = el()
        .key(format!("card-{id}"))
        .absolute(x, y)
        .size(w, h)
        .radius(mix(0.0, RADIUS, lift))
        .fill(k.c.bg_base)
        .opacity(if away || dragged { 0.0 } else { 1.0 })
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
    let image = card.sharp.as_ref().unwrap_or(&card.shot.image);
    let shell = shell
        .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
        .child(edge.opacity(lift))
        .motion(Spring::NONE)
        .transition(travel(rect, reduced, s));
    if away {
        return shell.a11y_hidden();
    }
    if dragged {
        // Keep `on_drag_end` attached on the dragged node so Rune dispatches
        // the OS drag session's completion without keeping a hit region.
        return shell
            .on_drag_end(move |s: &mut Cards, _, tx| s.drag_ended(id, tx))
            .a11y_hidden();
    }
    let tw = card.flight.target()[2].max(1.0);
    let arrived = (2.0 - w / tw).clamp(0.0, 1.0);
    // A note ("Copied") stands in for a recording's length while it shows.
    let pill = match (&card.note, &card.shot.recording) {
        (Some((note, _)), _) => Some(label(p, note.clone())),
        (None, Some(recording)) => Some(label(
            p,
            super::editor::clip::duration_label(recording.duration_ms),
        )),
        (None, None) => None,
    }
    .map(|pill| {
        pill.key("pill")
            .max_w(w - 2. * CLOSE_INSET)
            .absolute(
                CLOSE_INSET,
                if active {
                    CLOSE_INSET
                } else {
                    h - CLOSE_INSET - PILL_H
                },
            )
            .opacity(arrived)
            .a11y_hidden()
    });
    if !card.flight.resting() || card.lent != Lent::No {
        let shell = match pill {
            Some(pill) => shell.child(pill),
            None => shell,
        };
        return shell.a11y_hidden();
    }
    let a11y_name = match &card.shot.recording {
        Some(recording) => format!(
            "{} · {}",
            tr("Recording"),
            super::editor::clip::duration_label(recording.duration_ms)
        ),
        None => tr("Screenshot").to_owned(),
    };
    let recording = card.shot.recording.is_some();
    let shell = shell
        .role("button")
        .label(a11y_name)
        .cursor(Cursor::Pointer)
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
        .on_secondary_press(move |s: &mut Cards, press, tx| {
            s.menu = Some(id);
            menu(id, recording, s.confirm_delete, press, tx)
        })
        .drag_out(move |s: &Cards| {
            if s.deletion.is_some() {
                return None;
            }
            s.get(id).filter(|card| card.lent == Lent::No).map(|card| {
                rune::DragItem::new()
                    .file(card.shot.path.clone())
                    .within_app()
            })
        })
        .on_drag_start(move |s: &mut Cards, tx| s.drag_began(id, tx))
        .on_drag_end(move |s: &mut Cards, _, tx| s.drag_ended(id, tx))
        .hit()
        .on_hover_change(move |s: &mut Cards, on, tx| {
            if on {
                s.hover(Some(id));
            } else if s.hovered == Some(id) {
                s.hover(None);
            }
            tx.animated();
            tx.wake_after(std::time::Duration::ZERO);
        });
    let shell = if active && (card.note.is_none() || h >= 2. * CAPSULE.row_h) {
        shell.child(actions(p, id, recording, w, h, s.confirm_delete))
    } else {
        shell
    };
    match pill {
        Some(pill) if !active || card.note.is_some() => shell.child(pill),
        _ => shell,
    }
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

fn actions(p: Paint, id: u64, recording: bool, w: f32, h: f32, confirm_delete: bool) -> El {
    let delete = delete_label(confirm_delete);
    let side = CAPSULE.close;
    let pad = CAPSULE.chip_inset;
    let width = side * if recording { 4. } else { 5. } + 2. * pad;
    let height = side + 2. * pad;
    let mut bar = rune::row()
        .key(format!("actions-{id}"))
        .absolute((w - width) * 0.5, h - height - pad)
        .size(width, height)
        .center()
        .radius(p.k.radius.xl)
        .fill(p.k.c.bg_base)
        .border(p.hair, p.k.c.border_base);
    for shadow in &p.k.elevation.floating {
        bar = bar.box_shadow(*shadow);
    }
    for (key, label, icon, action) in [
        ("copy", tr("Copy"), &icons::COPY, CardKey::Copy),
        ("delete", delete, &icons::TRASH, CardKey::Trash),
        ("dismiss", tr("Dismiss"), &icons::CLOSE, CardKey::Close),
        ("edit", edit_label(recording), &icons::EDIT, CardKey::Edit),
        ("pin", tr("Pin to screen"), &PIN, CardKey::Pin),
    ] {
        if recording && action == CardKey::Pin {
            continue;
        }
        let button = IconButton::new(icon)
            .variant(if action == CardKey::Trash {
                IconButtonVariant::GhostDanger
            } else {
                IconButtonVariant::Ghost
            })
            .control_size(ControlSize::Small)
            .side(side)
            .label(label)
            .help(label)
            .on_press(move |s: &mut Cards, tx: &mut Tx| s.act(id, action, tx))
            .build(p.k)
            .key(format!("card-{id}-{key}"));
        bar = bar.child(button);
    }
    bar
}

/// The card's right-click menu.
fn menu(id: u64, recording: bool, confirm_delete: bool, press: rune::PointerPress, tx: &mut Tx) {
    let mut menu = PopupMenu::new().item(PopupItem::new("edit", edit_label(recording)));
    if !recording {
        menu = menu
            .item(PopupItem::new("pin", tr("Pin to screen")))
            .item(PopupItem::new("preview", super::files::preview_label()));
    }
    let menu = menu
        .item(PopupItem::new("copy", tr("Copy")))
        .item(PopupItem::new("reveal", tr("Show in Finder")))
        .separator()
        .item(PopupItem::new("close", tr("Dismiss")))
        .item(PopupItem::new("trash", delete_label(confirm_delete)));
    tx.popup_menu(menu, press, move |s: &mut Cards, picked, tx| {
        s.menu = None;
        tx.wake_after(std::time::Duration::ZERO);
        let key = match picked {
            Some("pin") => CardKey::Pin,
            Some("edit") => CardKey::Edit,
            Some("preview") => CardKey::Preview,
            Some("copy") => CardKey::Copy,
            Some("reveal") => CardKey::Reveal,
            Some("trash") => CardKey::Trash,
            Some("close") => CardKey::Close,
            _ => return,
        };
        s.act(id, key, tx);
    });
}

/// A short label in the card's bottom-left corner: a recording's length,
/// or a note.
fn label(p: Paint, text: String) -> El {
    let k = p.k;
    let mut pill = rune::row()
        .h(PILL_H)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(CLOSE_RADIUS);
    if glass::on() {
        pill = glass::shell(pill, glass::Lift::Pill);
    } else {
        pill = pill.fill(k.c.bg_base);
        for shadow in &k.elevation.floating {
            pill = pill.box_shadow(*shadow);
        }
    }
    pill.child(
        rune::text(text)
            .font(crate::rune_ui::capture_capsule::surface::small())
            .color(p.text())
            .single_line(),
    )
}
