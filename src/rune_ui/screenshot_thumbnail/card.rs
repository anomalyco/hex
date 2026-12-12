//! How the stack draws: each card where its flight has it, heading for
//! its slot, the newest in the corner. Its flight places it every frame,
//! so the layout's own springs stay out of the way.

use rune::{Anim, Cursor, Cx, El, PopupItem, PopupMenu, Spring, SpringPair, Transition, Tx, el};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

use super::flight::{lifted, mix};
use super::{
    CLOSE_INSET, CLOSE_RADIUS, CardKey, Cards, Entry, FADE, INSET, LEAVE, Lent, PILL_H, RADIUS,
    REDUCED, TRAVEL_SCALE,
};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::Paint;
use crate::rune_ui::glass;

static CLOSE: &rune::Icon = &rune_theme_opencode::icons::CLOSE;

pub(crate) fn view(s: &Cards, cx: &mut Cx<Cards>) -> El {
    let p = glass::paint(cx.system_dark(), cx.env().scale);
    let (sw, sh) = s.screen;
    let reduced = cx.is_reduced_motion();
    s.reduced.set(reduced);
    let mut root = el()
        .key("screenshot-thumbnail")
        .size(sw, sh)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    let any_dragging = s.dragging.is_some();
    for card in &s.cards {
        root = root.child(entry(
            p,
            card,
            s.hovered == Some(card.id),
            s.dragging == Some(card.id),
            any_dragging,
            reduced,
        ));
    }
    if any_dragging || s.trash.swallowing() {
        root = root.child(super::trash_view::view(p, s, reduced));
    }
    root = root.children(super::trash_view::ghosts(p, s));
    // Above everything, over exactly what was shot.
    if let Some(flash) = s.flash.as_ref().filter(|_| !reduced) {
        root = root.child(super::shutter::view(p, flash));
    }
    root
}

/// One card where its flight has it: flat and square as the shot it was
/// on the display, a card with its corner and shadow once it has lifted
/// off. Flying, dragged, and editor-lent cards stay non-hit so clicks and
/// card shortcuts only act on settled, visible cards.
fn entry(
    p: Paint,
    card: &Entry,
    hovered: bool,
    dragged: bool,
    any_dragging: bool,
    reduced: bool,
) -> El {
    let k = p.k;
    let id = card.id;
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
        .transition(travel(rect, reduced));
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
            .absolute(CLOSE_INSET, h - CLOSE_INSET - PILL_H)
            .opacity(arrived)
            .a11y_hidden()
    });
    if !card.flight.resting() {
        let shell = match pill {
            Some(pill) => shell.child(pill),
            None => shell,
        };
        return shell.a11y_hidden();
    }
    let close = IconButton::new(CLOSE)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .label(tr("Close"))
        .on_press(move |s: &mut Cards, tx: &mut Tx| s.close(id, tx))
        .build(k)
        .key("close")
        .absolute(CLOSE_INSET, CLOSE_INSET)
        .opacity(if hovered && !any_dragging { 1.0 } else { 0.0 })
        .opacity_motion(FADE);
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
        .on_press(move |s: &mut Cards, tx: &mut Tx| s.open(id, tx))
        .on_secondary_press(move |_: &mut Cards, press, tx| menu(id, recording, press, tx))
        .drag_out(move |s: &Cards| {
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
        })
        .child(close);
    match pill {
        Some(pill) => shell.child(pill),
        None => shell,
    }
}

/// How a card comes and goes. It comes as its flight brings it, so it
/// shows whole from its first frame; it goes past the display's right
/// edge, leaning back about the corner it rests in. Reduce Motion only
/// fades.
fn travel([_, _, w, _]: [f32; 4], reduced: bool) -> Transition {
    if reduced {
        Transition::opacity().springs(SpringPair::new(REDUCED, REDUCED))
    } else {
        let leave = Transition::offset(w + INSET, 0.0).combined(Transition::scale_anchor(
            TRAVEL_SCALE,
            rune::Vec2::new(1.0, 1.0),
        ));
        Transition::asymmetric(Transition::identity(), leave).springs(SpringPair::new(FADE, LEAVE))
    }
}

/// The card's right-click menu.
fn menu(id: u64, recording: bool, press: rune::PointerPress, tx: &mut Tx) {
    let mut menu = PopupMenu::new().item(PopupItem::new("edit", tr("Open in Editor")));
    if !recording {
        menu = menu.item(PopupItem::new("preview", super::files::preview_label()));
    }
    let menu = menu
        .item(PopupItem::new("copy", tr("Copy")))
        .item(PopupItem::new("reveal", tr("Show in Finder")))
        .separator()
        .item(PopupItem::new("trash", tr("Move to Trash")))
        .item(PopupItem::new("close", tr("Close")));
    tx.popup_menu(menu, press, move |s: &mut Cards, picked, tx| {
        let key = match picked {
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
