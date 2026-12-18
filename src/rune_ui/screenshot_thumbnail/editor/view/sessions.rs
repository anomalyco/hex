//! Session chooser shared by stills and the legacy recording editor.

use super::super::{Editor, Out, PAD, SendList, Sessions, matching};
use super::INNER_RADIUS;
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface::{self, CHIP_H, CHIP_PX, medium};
use crate::rune_ui::controls::Paint;
use rune::{El, Tx, el, row, text};

const LIST_W: f32 = 320.0;
const ROW_H: f32 = 32.0;

/// The open Send to… list: what's typed, then the sessions it matches.
pub(super) fn send_list(p: Paint, list: &SendList, w: f32) -> El {
    let k = p.k;
    let mut body = rune::col()
        .key("send-list")
        .absolute(w - PAD - LIST_W, PAD + CHIP_H + 4.0)
        .w(LIST_W)
        .padding(4.0)
        .radius(INNER_RADIUS + 4.0)
        .fill(k.c.bg_base)
        .border(p.hair, k.c.border_weak)
        .hit()
        .role("listbox")
        .label(tr("Send to…"));
    for shadow in &k.elevation.overlay {
        body = body.box_shadow(*shadow);
    }
    let caret = el().size(1.5, 16.0).radius(0.75).fill(p.accent());
    let field = if list.query.is_empty() {
        row()
            .center_y()
            .gap(1.0)
            .child(caret)
            .child(text(tr("Search sessions")).font(medium()).color(p.faint()))
    } else {
        row()
            .center_y()
            .gap(1.0)
            .child(
                text(&list.query)
                    .font(medium())
                    .color(p.text())
                    .single_line(),
            )
            .child(caret)
    };
    body = body.child(
        row()
            .h(ROW_H)
            .px(CHIP_PX - 4.0)
            .center_y()
            .child(field)
            .role("textbox"),
    );
    let quiet = |message: &str| {
        row()
            .h(ROW_H)
            .px(CHIP_PX - 4.0)
            .center_y()
            .child(text(message).font(medium()).color(p.faint()))
    };
    let dests = match &list.sessions {
        Sessions::Loading => return body.child(quiet(tr("Looking for sessions…"))),
        Sessions::Failed => return body.child(quiet(tr("Couldn't reach OpenCode"))),
        Sessions::Ready(dests) => matching(dests, &list.query),
    };
    if dests.is_empty() {
        return body.child(quiet(tr("No sessions")));
    }
    for (i, dest) in dests.into_iter().enumerate() {
        let dest = dest.clone();
        let mut entry = row()
            .h(ROW_H)
            .px(CHIP_PX - 4.0)
            .gap(8.0)
            .center_y()
            .radius(INNER_RADIUS)
            .hover(k.c.hover)
            .press(k.c.pressed)
            .role("option")
            .checked(i == list.selected)
            .label(dest.name.clone())
            .child(
                text(&dest.name)
                    .font(medium())
                    .color(p.text())
                    .single_line()
                    .truncate()
                    .grow(1.0),
            );
        if let Some(folder) = &dest.folder {
            entry = entry.child(
                text(folder)
                    .font(surface::small())
                    .color(p.faint())
                    .single_line()
                    .truncate()
                    .max_w(120.0),
            );
        }
        if i == list.selected {
            entry = entry.fill(k.c.hover);
        }
        body =
            body.child(entry.on_press(move |s: &mut Editor, tx: &mut Tx| {
                s.deliver(Out::Send(dest.clone()), tx)
            }));
    }
    body
}
