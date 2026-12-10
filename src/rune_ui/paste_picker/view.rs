//! The picker's card, a split inspector: a search bar over everything (what's
//! typed, the scopes, how many rows match), the rows down the left in day
//! groups, each two lines of its words over where and when, and the selected
//! row whole on the right, with Copy and Paste. The list scrolls through the
//! whole history, building only the rows it shows, its scroll bar always in
//! view. The card states what it draws; its owner decides what each [`Act`]
//! does, and the keys reach it through [`crate::paste::browse`].

use std::path::Path;

use rune::{El, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::desktop::i18n::{tr, tr_fill, tr_named};
use crate::paste::browse::{Scope, View};
use crate::paste::recent::Id;
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint};
use crate::rune_ui::glass;
use crate::rune_ui::list_detail::SEARCH_ICON;

mod inspector;
mod list;

pub(super) use inspector::PICTURE_W;
pub(super) use list::{LEAD, follow, reveal};
#[cfg(test)]
pub(super) use list::{RAIL, ROWS, Reveal, row_name};

pub(super) const CARD_W: f32 = 700.0;
/// The list's width; the inspector takes the rest.
const LIST_W: f32 = 300.0;
/// The search bar: a capsule banner's height.
const SEARCH_H: f32 = CAPSULE.banner_h;
/// The list and the inspector: the card is this tall whatever it holds, so
/// nothing moves as the selection does.
const BODY_H: f32 = 432.0;
/// The typing caret after the query.
const CARET: (f32, f32) = (1.5, 16.0);

/// A picture's size on the card.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Size {
    Lead,
    Preview,
}

impl Size {
    pub(super) fn width(self) -> f32 {
        match self {
            Self::Lead => LEAD.0,
            Self::Preview => PICTURE_W,
        }
    }
}

/// What a press on the card asks of its owner.
#[derive(Clone)]
pub(super) enum Act {
    /// A row was clicked.
    Select(Id),
    Paste(Id),
    /// Opens a capture in the editor.
    Open(Id),
    /// Copies the row at this index, as its preview shows it.
    Copy(usize),
    Dismiss,
    History,
    Scope(Scope),
    /// Shows a dictation's transcript before processing, or what was pasted.
    Raw(bool),
}

/// A picture source the list's rows can keep: they're built as they scroll
/// in, from the window's state.
pub(super) trait Pixels<S>:
    Fn(&S, &Path, Size) -> Option<rune::Pixels> + Copy + 'static
{
}
impl<S, F: Fn(&S, &Path, Size) -> Option<rune::Pixels> + Copy + 'static> Pixels<S> for F {}

/// What the card draws.
pub(super) struct Shown<'a> {
    pub view: &'a View,
    pub now: u64,
    /// Paste Last's keycaps.
    pub trigger: &'a [String],
}

impl Shown<'_> {
    /// Whether the rows are narrowed: something typed, or a scope picked.
    fn filtered(&self) -> bool {
        !self.view.query.is_empty() || self.view.scope != Scope::All
    }
}

/// The whole overlay: the card centred over a clear layer that closes the
/// picker when pressed outside it.
pub(super) fn stage<S: 'static>(
    shown: &Shown,
    s: &S,
    p: Paint,
    pixels: impl Pixels<S>,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    col()
        .key("paste-stage")
        .role("none")
        .w_full()
        .h_full()
        .center()
        .hit()
        .on_press_tx(move |s: &mut S, tx| act(s, Act::Dismiss, tx))
        .child(card(shown, s, p, pixels, act))
}

pub(super) fn card<S: 'static>(
    shown: &Shown,
    s: &S,
    p: Paint,
    pixels: impl Pixels<S>,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let c = &p.k.c;
    let look = |path: &Path, size| pixels(s, path, size);
    let rows = &shown.view.rows;
    let body = if rows.is_empty() {
        let message = if shown.view.total == 0 {
            tr("Nothing here yet")
        } else {
            tr("No matches")
        };
        row().key("paste-body").h(BODY_H).center().child(
            text(message)
                .key("paste-empty")
                .font(p.description())
                .color(p.muted()),
        )
    } else {
        row()
            .key("paste-body")
            .h(BODY_H)
            .child(list::list(shown, p, LIST_W, pixels, act))
            .child(el().w(p.hair).h_full().fill(c.border_weak))
            .child(inspector::inspector(shown, p, &look, act))
    };
    let hair = || el().w_full().h(p.hair).fill(c.border_weak);
    let mut panel = col()
        .key("paste-card")
        .role("dialog")
        .label(tr("Paste"))
        .w(CARD_W)
        .radius(CAPSULE.radius)
        // Children sit inside the border, so their fills never paint over it.
        .padding(p.hair)
        .clip_soft(0.0)
        .hover_motion_within(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .hit()
        // Presses inside the card stay inside.
        .on_press(|_: &mut S| {})
        .child(search(shown, p, act))
        .child(hair())
        .child(body)
        .child(hair())
        .child(footer(shown, p, act));
    if glass::on() {
        return glass::shell(panel, glass::Lift::Card);
    }
    panel = panel.fill(c.bg_base).border(p.hair, c.border_base);
    for shadow in &p.k.elevation.overlay {
        panel = panel.box_shadow(*shadow);
    }
    panel
}

/// The search bar: what's typed (the picker never takes focus, so the keys
/// reach it from the session tap and it draws its own caret), how many rows
/// match, and the scopes.
fn search<S: 'static>(
    shown: &Shown,
    p: Paint,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let view = shown.view;
    let typed = !view.query.is_empty();
    let caret = el()
        .key("paste-caret")
        .size(CARET.0, CARET.1)
        .radius(CARET.0 / 2.0)
        .fill(p.accent())
        .a11y_hidden();
    let words = if typed {
        text(view.query.clone()).color(p.text())
    } else {
        text(tr("Type to filter")).color(p.faint())
    }
    .key("paste-query-text")
    .font(p.k.ty.body)
    .truncate()
    .shrink()
    .min_w(0.0)
    .a11y_hidden();
    // The caret sits after the words, or before the placeholder.
    let query = if typed {
        row().child(words).child(caret)
    } else {
        row().child(caret).child(words)
    };
    let count = if shown.filtered() {
        tr_named(
            "{shown} of {total}",
            &[
                ("shown", &view.rows.len().to_string()),
                ("total", &view.total.to_string()),
            ],
        )
    } else if view.total == 1 {
        tr("1 item").to_owned()
    } else {
        tr_fill("{} items", &view.total.to_string())
    };
    row()
        .key("paste-search")
        .h(SEARCH_H)
        .pl(METRICS.row_px)
        .pr(CAPSULE.button_inset)
        .gap(8.0)
        .center_y()
        .child(icon(SEARCH_ICON, METRICS.icon).color(p.faint()))
        .child(
            query
                .key("paste-query")
                .role("search-input")
                .label(tr("Search"))
                .description(view.query.clone())
                .gap(2.0)
                .center_y()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            text(count)
                .key("paste-count")
                .font(p.tabular(p.meta()))
                .color(p.faint()),
        )
        .child(scopes(view, p, act))
}

/// The scopes as small buttons, each as wide as its name, the one picked
/// raised: they share the bar with what's typed, so they take no more room
/// than they need.
fn scopes<S: 'static>(
    view: &View,
    p: Paint,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let mut chips = row()
        .key("paste-scopes")
        .role("radiogroup")
        .label(tr("Filter"))
        .gap(2.0)
        .center_y();
    for &scope in view.scopes.iter() {
        let on = scope == view.scope;
        let variant = if on {
            ButtonVariant::Neutral
        } else {
            ButtonVariant::GhostMuted
        };
        chips = chips.child(
            Button::new(scope_label(scope))
                .variant(variant)
                .control_size(ControlSize::Small)
                .on_press_tx(move |s: &mut S, tx| act(s, Act::Scope(scope), tx))
                .build(p.k)
                .key(format!("paste-scope-{scope:?}"))
                .role("radio")
                .checked(on),
        );
    }
    chips
}

pub(super) fn scope_label(scope: Scope) -> &'static str {
    match scope {
        Scope::All => tr("All"),
        Scope::Dictations => tr("Dictations"),
        Scope::Annotations => tr("Annotations"),
        Scope::Cancelled => tr("Cancelled"),
    }
}

/// The keys the card doesn't show on a button, then the way to everything
/// older.
fn footer<S: 'static>(
    shown: &Shown,
    p: Paint,
    act: impl Fn(&mut S, Act, &mut Tx) + Copy + 'static,
) -> El {
    let view = shown.view;
    let hint = |key: &'static str, keys: String, label: &str| {
        row()
            .key(key)
            .gap(4.0)
            .center_y()
            .child(text(keys).font(p.meta()).color(p.muted()))
            .child(text(label.to_owned()).font(p.meta()).color(p.faint()))
    };
    let raw = view
        .rows
        .get(view.cursor)
        .is_some_and(|entry| entry.detail.raw_text.is_some());
    let mut hints = row().key("paste-hints").gap(12.0).center_y().a11y_hidden();
    if view.query.is_empty() && !view.rows.is_empty() {
        let last = view.rows.len().min(9);
        let digits = if last == 1 {
            "1".into()
        } else {
            format!("1–{last}")
        };
        hints = hints.child(hint("hint-digits", digits, tr("Paste")));
    }
    if !shown.trigger.is_empty() && view.rows.len() > 1 {
        hints = hints.child(hint("hint-next", shown.trigger.concat(), tr("Next")));
    }
    if raw {
        hints = hints.child(hint("hint-raw", "⇥".into(), tr("Raw")));
    }
    let escape = if view.query.is_empty() {
        tr("Close")
    } else {
        tr("Clear")
    };
    hints = hints.child(hint("hint-close", "esc".into(), escape));
    // The button's label ends on the inspector's text edge.
    row()
        .key("paste-footer")
        .h(CAPSULE.header_h)
        .pl(METRICS.row_px)
        .pr(CAPSULE.button_inset)
        .center_y()
        .child(hints)
        .child(el().grow(1.0))
        .child(
            Button::new(tr("Show all History"))
                .variant(ButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .on_press_tx(move |s: &mut S, tx| act(s, Act::History, tx))
                .build(p.k)
                .key("paste-show-history"),
        )
}
