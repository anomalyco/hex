use std::borrow::Cow;

use rune::{
    Anim, Cursor, Cx, El, GrowthSpec, PopupItem, PopupMenu, ScrollSpec, SurfaceFit, Tx, col, el,
    row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, ScrollBar};

use super::{Action, Listing, Panel, RAIL, Shot};
use crate::desktop::i18n::{clock_time, tr};
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint, PushSize};
use crate::rune_ui::list_detail::{scroll_gutter, scroll_style};

const THUMB: (f32, f32) = (80., 48.);
const THUMB_LIMIT: usize = 24;

pub(super) fn key(id: u64) -> String {
    format!("history-shot-{id}")
}

pub(super) fn panel(s: &Panel, cx: &mut Cx<Panel>) -> El {
    if !s.open {
        return el();
    }
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    let k = p.k;
    let mut shell = col()
        .key("screenshot-history")
        .role("dialog")
        .label(tr("Screenshot history"))
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .grow(1.)
        .h_full()
        .fill(k.c.bg_base)
        .radius(CAPSULE.radius)
        .border(p.hair, k.c.border_base);
    for shadow in &k.elevation.overlay {
        shell = shell.box_shadow(*shadow);
    }
    let header = row()
        .h(METRICS.header_h)
        .w_full()
        .px(METRICS.row_px)
        .gap(METRICS.label_gap)
        .center_y()
        .child(
            text(tr("Screenshot history"))
                .font(p.display())
                .color(p.text())
                .truncate(),
        )
        .child(el().grow(1.))
        .children(
            s.note
                .map(|note| text(note).font(p.description()).color(p.muted()).truncate()),
        )
        .child(
            IconButton::new(k.glyph.close)
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Large)
                .label(tr("Close"))
                .help(tr("Close"))
                .shortcut("Esc")
                .on_press(|s: &mut Panel| s.close())
                .build(k)
                .key("history-close"),
        );
    let body = if s.selected().is_some() {
        row()
            .w_full()
            .grow(1.)
            .min_h(0.)
            .child(rail(s, p))
            .child(el().w(p.hair).h_full().fill(k.c.border_muted))
            .child(detail(s, p))
    } else {
        let label = match s.listing {
            Listing::Loading => tr("Loading screenshots…"),
            Listing::Failed => tr("Couldn't load screenshots"),
            Listing::Disabled => tr("Screenshot history is off"),
            Listing::Ready(_) => tr("No screenshots yet"),
        };
        col()
            .w_full()
            .grow(1.)
            .center()
            .child(text(label).font(p.title()).color(p.muted()))
    };
    row()
        .size(s.size.0, s.size.1)
        .padding(CAPSULE.window_inset)
        .child(
            shell
                .child(header)
                .child(el().h(p.hair).w_full().fill(k.c.border_muted))
                .child(body),
        )
}

fn rail(s: &Panel, p: Paint) -> El {
    let count = s.listing.rows().len();
    let width = CAPSULE.panel_w.min(s.size.0 / 3.);
    let step = METRICS.row_h_described + CAPSULE.row_gap;
    let list = col()
        .role("listbox")
        .label(tr("Screenshot history"))
        .w_full()
        .padding(CAPSULE.row_inset)
        .pr(scroll_gutter(p.k))
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            step,
            |s: &Panel, i| -> Cow<'_, str> {
                s.listing
                    .rows()
                    .get(i)
                    .map_or_else(|| Cow::Borrowed("expired"), |shot| key(shot.id).into())
            },
            move |s: &Panel, i| {
                let Some(shot) = s.listing.rows().get(i) else {
                    return el();
                };
                col()
                    .w_full()
                    .role("none")
                    .pb(CAPSULE.row_gap)
                    .child(line(s, shot, i, p).position_in_set(i + 1, count))
            },
        );
    col()
        .key(RAIL)
        .w(width)
        .h_full()
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar_styled(scroll_style(p.k))
        .w(width)
        .h_full()
        .min_h(0.)
}

fn line(s: &Panel, shot: &Shot, at: usize, p: Paint) -> El {
    let id = shot.id;
    let selected = at == s.cursor;
    let iso = crate::meeting::query::iso_local(shot.at_ms);
    let date = iso.get(..10).unwrap_or_default();
    let clock = clock_time(
        iso.get(11..13)
            .and_then(|v| v.parse().ok())
            .unwrap_or_default(),
        iso.get(14..16)
            .and_then(|v| v.parse().ok())
            .unwrap_or_default(),
    );
    let line = row()
        .role("option")
        .label(format!("{date} {clock}"))
        .a11y_selected(selected)
        .h(METRICS.row_h_described)
        .w_full()
        .px(CAPSULE.row_inset)
        .gap(METRICS.label_gap)
        .center_y()
        .radius(p.k.radius.lg)
        .child(thumb(s, shot, p))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(CAPSULE.row_gap)
                .child(
                    text(clock)
                        .font(p.tabular(p.item_title(selected)))
                        .color(p.text())
                        .truncate(),
                )
                .child(
                    text(date)
                        .font(p.tabular(p.meta()))
                        .color(p.muted())
                        .truncate(),
                ),
        )
        .hit()
        .cursor(Cursor::Pointer)
        .press_on_down()
        .on_press(move |s: &mut Panel, tx: &mut Tx| {
            if !s.busy
                && s.saving.is_none()
                && s.listing.rows().get(at).is_some_and(|row| row.id == id)
            {
                tx.instant();
                s.select(at);
            }
        });
    if selected {
        line.fill(p.selection())
    } else {
        line.hover(p.k.c.hover)
    }
}

fn thumb(s: &Panel, shot: &Shot, p: Paint) -> El {
    let tile = el()
        .size(THUMB.0, THUMB.1)
        .fill(p.k.c.layer_02)
        .radius(p.k.radius.md);
    let Some(cache) = &s.images else { return tile };
    let mut thumbs = s.thumbs.borrow_mut();
    let image = if let Some(i) = thumbs.iter().position(|(id, _)| *id == shot.id) {
        thumbs.remove(i).unwrap().1
    } else {
        cache.file_scaled_with_limits(
            &shot.thumbnail,
            THUMB.0,
            2.,
            rune::ImageLimits::new()
                .with_max_side(512)
                .with_first_frame_only(true),
        )
    };
    let tile = if image.is_ready() && image.error().is_none() {
        tile.pixels_fit(image.pixels(), SurfaceFit::Fit)
    } else {
        tile
    };
    thumbs.push_front((shot.id, image));
    thumbs.truncate(THUMB_LIMIT);
    tile
}

fn detail(s: &Panel, p: Paint) -> El {
    let preview = el()
        .grow(1.)
        .w_full()
        .min_h(0.)
        .center()
        .role("img")
        .label(tr("Screenshot"))
        .fill(p.k.c.layer_02)
        .radius(p.k.radius.lg);
    let preview = match &s.preview {
        Some(image) if image.error().is_some() => preview.child(
            text(tr("Couldn't open"))
                .font(p.description())
                .color(p.muted()),
        ),
        Some(image) if image.is_ready() => preview.pixels_fit(image.pixels(), SurfaceFit::Fit),
        _ => preview.child(
            text(tr("Loading screenshots…"))
                .font(p.description())
                .color(p.muted()),
        ),
    };
    col()
        .grow(1.)
        .min_w(0.)
        .h_full()
        .padding(METRICS.row_px)
        .gap(METRICS.row_px)
        .child(preview)
        .child(footer(s, p))
}

fn footer(s: &Panel, p: Paint) -> El {
    let bar = row().w_full().center_y().gap(METRICS.label_gap);
    let selected = s.selected().map(|shot| shot.id);
    let unchanged = move |s: &Panel| s.selected().map(|shot| shot.id) == selected;
    if s.confirm {
        return bar
            .child(
                text(tr("Remove from history?"))
                    .font(p.strong())
                    .color(p.text())
                    .grow(1.)
                    .truncate(),
            )
            .child(
                Button::new(tr("Cancel"))
                    .on_press(|s: &mut Panel| s.confirm = false)
                    .build_push(p.k)
                    .key("history-cancel"),
            )
            .child(
                Button::new(tr("Remove"))
                    .variant(ButtonVariant::Danger)
                    .on_press(move |s: &mut Panel| {
                        if unchanged(s) {
                            s.dispatch(Action::Remove);
                        }
                    })
                    .build_push(p.k)
                    .key("history-remove"),
            );
    }
    let disabled = s.busy || s.saving.is_some();
    bar.child(
        Button::new(tr("More"))
            .disabled(disabled)
            .on_press(move |_: &mut Panel, tx: &mut Tx| {
                let menu = PopupMenu::new()
                    .item(PopupItem::new("pin", tr("Pin to screen")))
                    .item(PopupItem::new("save", tr("Save as…")))
                    .separator()
                    .item(PopupItem::new("remove", tr("Remove from history…")));
                tx.popup_menu(menu, "history-more", move |s: &mut Panel, picked, _| {
                    if !unchanged(s) {
                        return;
                    }
                    match picked {
                        Some("pin") => s.dispatch(Action::Pin),
                        Some("save") => s.save_as(),
                        Some("remove") => s.confirm = true,
                        _ => {}
                    }
                });
            })
            .build_push(p.k)
            .key("history-more"),
    )
    .child(el().grow(1.))
    .child(
        Button::new(tr("Copy"))
            .disabled(disabled)
            .on_press(move |s: &mut Panel| {
                if unchanged(s) {
                    s.dispatch(Action::Copy);
                }
            })
            .build_push(p.k)
            .key("history-copy"),
    )
    .child(
        Button::new(tr("Annotate"))
            .variant(ButtonVariant::Contrast)
            .disabled(disabled)
            .on_press(move |s: &mut Panel| {
                if unchanged(s) {
                    s.dispatch(Action::Annotate);
                }
            })
            .build_push(p.k)
            .key("history-annotate"),
    )
}
