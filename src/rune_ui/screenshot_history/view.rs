use rune::{Align, Anim, Cx, El, Icon, PopupItem, PopupMenu, Tx, col, el, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, SegmentedControl,
};

use super::{
    Action, CaptureKey, Command, Filter, Identity, Listing, Panel, collection, inspector, removal,
    window,
};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint, PushSize};
use crate::rune_ui::screenshot_pin;

pub(super) fn key(key: CaptureKey) -> String {
    match key {
        CaptureKey::Screenshot(id) => format!("history-shot-{id}"),
        CaptureKey::Recording(id) => format!("history-recording-{id}"),
    }
}

pub(super) fn panel(s: &Panel, cx: &mut Cx<Panel>) -> El {
    if !s.open {
        return el();
    }
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    let k = p.k;
    let body = if s.rows.is_empty() {
        empty(s, p)
    } else if s.inspecting {
        inspector::body(s, p)
    } else {
        collection::body(s, p)
    };
    // Keep the overlay shadows outside the mask that clips sticky headings.
    let content = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .clip_rounded(CAPSULE.radius)
        .child(header(s, p))
        .child(el().h(p.hair).w_full().fill(k.c.border_muted))
        .children(
            (matches!(s.listing, Listing::RecordingsOnly(_)) && !s.rows.is_empty()).then(|| {
                text(tr("Couldn't load screenshots"))
                    .key("history-screenshot-error")
                    .role("status")
                    .font(p.description())
                    .color(p.muted())
                    .px(METRICS.row_px)
                    .py(METRICS.label_gap)
                    .wrap()
            }),
        )
        .child(body)
        .children(status(s, p));
    let mut shell = col()
        .key("screenshot-history")
        .role("dialog")
        .label(tr("Capture history"))
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .grow(1.)
        .h_full()
        .fill(k.c.bg_base)
        .radius(CAPSULE.radius)
        .border(p.hair, k.c.border_base)
        .child(content);
    for shadow in &k.elevation.overlay {
        shell = shell.box_shadow(*shadow);
    }
    let window = row().size(s.size.0, s.size.1).padding(CAPSULE.window_inset);
    if let Some(target) = &s.confirm {
        window.child(shell).child(
            col()
                .absolute(CAPSULE.window_inset, CAPSULE.window_inset)
                .size(
                    s.size.0 - 2. * CAPSULE.window_inset,
                    s.size.1 - 2. * CAPSULE.window_inset,
                )
                .radius(CAPSULE.radius)
                .fill(k.c.scrim)
                .center()
                .child(confirmation(s, p, target.clone())),
        )
    } else if s.blocked() {
        window.child(shell)
    } else {
        window.child(shell).children(window::edges(s.size))
    }
}

fn header(s: &Panel, p: Paint) -> El {
    let width = s.size.0 - 2. * CAPSULE.window_inset;
    let wrap = width <= 630.;
    let mut top = row()
        .h(METRICS.header_h)
        .w_full()
        .gap(METRICS.label_gap)
        .center_y()
        .child(
            text(tr("Capture history"))
                .font(p.display())
                .color(p.text())
                .grow(1.)
                .truncate(),
        );
    let mut header = col().w_full().px(METRICS.row_px);
    if !s.blocked() {
        header = header.window_drag();
    }
    let mut second = None;
    if !s.listing.rows().is_empty() {
        let filters = [Filter::All, Filter::Screenshots, Filter::Recordings];
        let labels = [tr("All"), tr("Screenshots"), tr("Recordings")];
        let selected = filters.iter().position(|filter| *filter == s.filter);
        let control = SegmentedControl::new(&labels, selected)
            .label(tr("Capture history"))
            .on_pick(move |s: &mut Panel, i, tx| s.set_filter(filters[i], tx));
        let control = if wrap {
            control.width(Some(width - 2. * METRICS.row_px))
        } else {
            control.fit()
        };
        let control = control
            .build(p.k)
            .key("history-filters")
            .role("segmented")
            .no_window_drag();
        let control = if s.blocked() {
            control.inert()
        } else {
            control
        };
        if wrap {
            second = Some(control);
            header = header.pb(METRICS.label_gap);
        } else {
            top = top.child(control);
        }
    }
    header
        .child(
            top.child(
                IconButton::new(p.k.glyph.close)
                    .variant(IconButtonVariant::GhostMuted)
                    .control_size(ControlSize::Large)
                    .label(tr("Close"))
                    .help(tr("Close"))
                    .shortcut("⌘W")
                    .on_press(|s: &mut Panel| s.close())
                    .build(p.k)
                    .key("history-close"),
            ),
        )
        .children(second)
}

fn empty_photos(p: Paint) -> El {
    static LANDSCAPE: Icon = Icon {
        name: "hex-history-empty-landscape",
        view: 46.,
        body: r#"<path d="M1 32.5l12-12q2-2 4 0l9 9 5-5q2-2 4 0l10 9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round"/><circle cx="30" cy="15.5" r="3" fill="none" stroke="currentColor" stroke-width="1.6"/>"#,
    };
    let frame = || {
        el().size(46., 33.)
            .radius(p.k.radius.md)
            .border(1.6, p.muted())
    };
    el().size(74., 58.)
        .mb(10.)
        .a11y_hidden()
        .child(
            frame()
                .absolute(12., 9.)
                .rotate((-12_f32).to_radians())
                .fill(p.k.c.layer_02)
                .opacity(0.55),
        )
        .child(
            frame()
                .absolute(18., 14.)
                .rotate(6_f32.to_radians())
                .fill(p.k.c.bg_base)
                .child(icon(&LANDSCAPE, 46.).absolute(0., -6.5).color(p.muted())),
        )
}

fn empty(s: &Panel, p: Paint) -> El {
    let filtered = !s.listing.rows().is_empty();
    let title = match s.listing {
        Listing::Loading => tr("Loading screenshots…"),
        Listing::Failed | Listing::RecordingsOnly(_) => tr("Couldn't load screenshots"),
        Listing::Disabled => tr("Screenshot history is off"),
        Listing::Ready(_) if filtered && s.filter == Filter::Screenshots => {
            tr("No screenshots in history")
        }
        Listing::Ready(_) if filtered => tr("No recordings in history"),
        Listing::Ready(_) => tr("No captures yet"),
    };
    let mut body = col()
        .key("history-empty")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(METRICS.row_px)
        .center()
        .gap(METRICS.label_gap);
    if matches!(s.listing, Listing::Ready(_)) {
        body = body.child(empty_photos(p));
    }
    body = body.child(text(title).font(p.title()).color(p.text()).wrap());
    if filtered {
        body.child(
            Button::new(tr("Show all captures"))
                .on_press(|s: &mut Panel, tx: &mut Tx| s.set_filter(Filter::All, tx))
                .build_push(p.k)
                .key("history-show-all"),
        )
    } else if matches!(s.listing, Listing::Ready(_)) {
        body.child(
            text(tr(
                "Take a screenshot or record your screen to see it here.",
            ))
            .font(p.description())
            .color(p.muted())
            .max_w(176.)
            .align(Align::Center)
            .wrap(),
        )
    } else {
        body
    }
}

fn confirmation(s: &Panel, p: Paint, target: Identity) -> El {
    let title = tr("Remove from history?");
    let description = if target.key.is_recording() {
        tr(
            "This removes the recording from both histories and deletes its separate audio tracks. The saved file stays in place.",
        )
    } else {
        tr("This permanently deletes the private screenshot copy. Saved files stay in place.")
    };
    let epoch = s.epoch;
    let cancel = target.clone();
    let dismiss = target.clone();
    let mut dialog = col()
        .key("history-confirm")
        .role("alertdialog")
        .label(title)
        .modal_tx(false, move |s: &mut Panel, tx| {
            if s.epoch == epoch && s.confirm.as_ref() == Some(&dismiss) {
                s.cancel(tx);
            }
        })
        .w((s.size.0 - 2. * METRICS.row_px).clamp(1., 400.))
        .padding(METRICS.row_px)
        .gap(METRICS.label_gap)
        .fill(p.k.c.bg_base)
        .radius(CAPSULE.radius)
        .border(p.hair, p.k.c.border_base)
        .child(text(title).font(p.strong()).color(p.text()).wrap())
        .child(
            text(description)
                .font(p.description())
                .color(p.muted())
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .gap(METRICS.label_gap)
                .child(el().grow(1.))
                .child(
                    Button::new(tr("Cancel"))
                        .on_press(move |s: &mut Panel, tx: &mut Tx| {
                            if s.epoch == epoch && s.confirm.as_ref() == Some(&cancel) {
                                s.cancel(tx);
                            }
                        })
                        .build_push(p.k)
                        .key("history-cancel"),
                )
                .child(
                    Button::new(tr("Remove"))
                        .variant(ButtonVariant::Danger)
                        .on_press(move |s: &mut Panel| {
                            if s.open
                                && s.epoch == epoch
                                && s.confirm.as_ref() == Some(&target)
                                && s.selected().is_some_and(|shot| shot.matches(&target))
                            {
                                s.dispatch(Action::Remove);
                            }
                        })
                        .build_push(p.k)
                        .key("history-remove"),
                ),
        );
    for shadow in &p.k.elevation.overlay {
        dialog = dialog.box_shadow(*shadow);
    }
    dialog
}

fn status(s: &Panel, p: Paint) -> Option<El> {
    let bar = row()
        .key("history-status")
        .role("status")
        .w_full()
        .center_y()
        .px(METRICS.row_px)
        .py(METRICS.label_gap)
        .gap(METRICS.label_gap)
        .fill(p.k.c.layer_02);
    if let Some(target) = s
        .undo
        .as_ref()
        .filter(|target| removal::undoable(target))
        .cloned()
    {
        let epoch = s.epoch;
        return Some(
            bar.child(
                text(tr("Removed from history"))
                    .font(p.strong())
                    .color(p.text())
                    .grow(1.)
                    .truncate(),
            )
            .child(
                Button::new(tr("Undo"))
                    .disabled(s.blocked())
                    .on_press(move |s: &mut Panel| {
                        if s.epoch == epoch {
                            s.restore(&target);
                        }
                    })
                    .build_push(p.k)
                    .key("history-undo"),
            ),
        );
    }
    s.note
        .map(|note| bar.child(text(note).font(p.description()).color(p.text()).truncate()))
}

pub(super) fn menu(s: &mut Panel, target: Identity, tx: &mut Tx) {
    let epoch = s.epoch;
    let anchor = if !s.inspecting {
        key(target.key)
    } else if target.key.is_recording() {
        "history-reveal".into()
    } else {
        "history-more".into()
    };
    let mut menu = PopupMenu::new();
    match target.key {
        CaptureKey::Screenshot(id) => {
            if !s.inspecting {
                menu = menu.item(PopupItem::new("inspect", tr("Inspect")));
            }
            let pin = if screenshot_pin::history_pinned(id) {
                tr("Unpin")
            } else {
                tr("Pin to screen")
            };
            menu = menu
                .item(PopupItem::new("copy", tr("Copy")))
                .item(PopupItem::new("annotate", tr("Annotate")))
                .item(PopupItem::new("pin", pin))
                .item(PopupItem::new("save", tr("Save as…")));
        }
        CaptureKey::Recording(_) => {
            menu = menu
                .item(PopupItem::new("edit", tr("Edit recording")))
                .item(PopupItem::new("copy", tr("Copy")))
                .item(PopupItem::new("reveal", tr("Show in Finder")));
        }
    }
    let menu = menu
        .separator()
        .item(PopupItem::new("remove", tr("Remove from history…")));
    s.menu = Some(target.key);
    tx.popup_menu(menu, anchor, move |s: &mut Panel, picked, tx| {
        if epoch != s.epoch || s.menu != Some(target.key) {
            return;
        }
        s.menu = None;
        let command = match picked {
            Some("inspect") => Command::Inspect,
            Some("copy") => Command::Copy,
            Some("annotate") => Command::Annotate,
            Some("pin") => Command::Pin,
            Some("save") => Command::SaveAs,
            Some("edit") => Command::EditRecording,
            Some("reveal") => Command::Reveal,
            Some("remove") => Command::Remove,
            _ => return,
        };
        s.command(&target, command, tx);
    });
}
