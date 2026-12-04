//! Drag-to-Trash target beside the screenshot card stack (Labs › Unified
//! capture). Cross-platform view and shared drop-target state; macOS's
//! `NSDraggingDestination` lives in [`super::trash_drop`].

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rune::{El, SpringPair, Transition, col, el, icon, text};

use super::{CARD_MAX, Cards, FADE, GAP, INSET, LEAVE, RADIUS, REDUCED};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::Paint;
use crate::rune_ui::glass;

#[cfg_attr(not(test), allow(dead_code))]
pub(super) const WIDTH: f32 = 112.0;
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const HEIGHT: f32 = 96.0;
pub(super) const TEXT_PAD: f32 = 8.0;
const ICON_SIZE: f32 = 20.0;
const HOVER_SCALE: f32 = 1.04;

/// Active drag-to-Trash target and deduplicated hover flag while a card drags.
#[derive(Clone, Debug, Default, PartialEq)]
struct State {
    target: Option<Target>,
    hover: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Target {
    id: u64,
    path: PathBuf,
    rect: [f32; 4],
}

#[cfg(not(test))]
static STATE: Mutex<State> = Mutex::new(State {
    target: None,
    hover: false,
});
#[cfg(test)]
thread_local! {
    static STATE: Mutex<State> = const {
        Mutex::new(State {
            target: None,
            hover: false,
        })
    };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let lock = |state: &Mutex<_>| f(&mut state.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(not(test))]
    return lock(&STATE);
    #[cfg(test)]
    return STATE.with(lock);
}

/// The Trash zone's `[x, y, w, h]` rectangle on `screen`, left of the card
/// stack column and aligned to the display's bottom inset.
pub(super) fn rect(screen: (f32, f32)) -> [f32; 4] {
    let (sw, sh) = screen;
    let x = (sw - INSET - CARD_MAX.0 - GAP - WIDTH).max(INSET);
    let y = (sh - INSET - HEIGHT).max(INSET);
    [x, y, WIDTH, HEIGHT]
}

fn contains([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> bool {
    px >= x && px <= x + w && py >= y && py <= y + h
}

/// Publishes the active dragged card and its Trash hit rectangle, resetting
/// any previous hover state so a fresh drag cannot stay desynced.
pub(super) fn publish(id: u64, path: PathBuf, rect: [f32; 4]) {
    with_state(|state| {
        state.target = Some(Target { id, path, rect });
        state.hover = false;
    });
}

/// Clears any active Trash target and hover state.
pub(super) fn clear() {
    with_state(|state| {
        state.target = None;
        state.hover = false;
    });
}

/// Updates the deduplicated hover flag. Returns `true` when it changed.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn set_hover(over: bool) -> bool {
    with_state(|state| {
        if state.hover == over {
            false
        } else {
            state.hover = over;
            true
        }
    })
}

/// Whether `point` lies inside the active Trash zone for the dragged card's
/// `path`.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn over(point: [f32; 2], path: &Path) -> bool {
    with_state(|state| {
        state
            .target
            .as_ref()
            .is_some_and(|t| t.path == path && contains(t.rect, point))
    })
}

/// Atomically consumes the active Trash target if `point` lies inside its rect
/// and `path` matches the dragged card's exact path.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn take_if_over(point: [f32; 2], path: &Path) -> Option<u64> {
    with_state(|state| {
        let matches = state
            .target
            .as_ref()
            .is_some_and(|t| t.path == path && contains(t.rect, point));
        if matches {
            state.hover = false;
            state.target.take().map(|t| t.id)
        } else {
            None
        }
    })
}

/// Renders the frosted Trash zone beside the stack column while a card drags.
pub(super) fn view(p: Paint, s: &Cards, reduced: bool) -> El {
    view_labelled(p, s, reduced, tr("Move to Trash"))
}

pub(super) fn view_labelled(p: Paint, s: &Cards, reduced: bool, label: &str) -> El {
    let k = p.k;
    let d = &k.c.danger;
    let [x, y, w, h] = rect(s.screen);
    let over = s.trash_over;
    let ink = if over { d.fg } else { p.muted() };
    let transition = if reduced {
        Transition::opacity().springs(SpringPair::new(REDUCED, REDUCED))
    } else {
        Transition::scale(0.94)
            .combined(Transition::opacity())
            .springs(SpringPair::new(FADE, LEAVE))
    };

    let mut box_el = col()
        .key("trash-zone")
        .absolute(x, y)
        .size(w, h)
        .center()
        .gap(8.0)
        .radius(RADIUS);
    if glass::on() {
        box_el = glass::shell(box_el, glass::Lift::Card);
    } else {
        box_el = box_el.fill(k.c.bg_base).border(p.hair, k.c.border_weak);
        for shadow in &k.elevation.floating {
            box_el = box_el.box_shadow(*shadow);
        }
    }
    if over {
        box_el = box_el.child(
            el().absolute(0.0, 0.0)
                .size(w, h)
                .radius(RADIUS)
                .fill(k.alpha(d.fg, 0.14))
                .border(1.5, d.border),
        );
    }
    box_el
        .child(
            icon(&rune_theme_opencode::icons::TRASH, ICON_SIZE)
                .color(ink)
                .a11y_hidden(),
        )
        .child(
            text(label)
                .key("trash-label")
                .max_w(w - 2.0 * TEXT_PAD)
                .font(k.ty.small_medium)
                .color(ink)
                .align(rune::Align::Center)
                .wrap()
                .a11y_hidden(),
        )
        .scale(if over && !reduced { HOVER_SCALE } else { 1.0 })
        .scale_motion(FADE)
        .transition(transition)
        .role("group")
        .label(label.to_owned())
        .hit()
}
