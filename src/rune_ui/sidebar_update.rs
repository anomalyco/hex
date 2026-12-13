//! The sidebar's update: Restart to update, Download update, or a channel
//! switch, and under Restart to update what the staged dev build changed.

use super::controls::PushSize;
use super::sidebar::{FOOTER_LINE, SIDEBAR_PAD};
use super::*;

const SHOWN: usize = 3;

/// An available update, as a secondary button with a dot, as wide as the
/// sidebar's items.
pub(super) fn control(ui: &Ui, p: Paint) -> Option<El> {
    let offer = crate::updater::offer(&ui.view.as_ref()?.update_status)?;
    let action = offer.action;
    let label = offer.label.clone();
    let dot = p.accent();
    // An available update is a state, not the screen's main action.
    Some(
        rune_kit::Button::new(offer.label.clone())
            .variant(rune_kit::ButtonVariant::Neutral)
            .label_with(move |font, color| {
                row()
                    .key("sidebar-update-control")
                    .gap(8.0)
                    .center_y()
                    .child(controls::status_dot(dot))
                    .child(text(label).key("label").font(font).color(color))
            })
            .on_press(move |ui: &mut Ui| ui.send(Request::Desktop(action.clone())))
            .build_push(p.k)
            .key("sidebar-update"),
    )
}

/// Under Download update on Windows, why this Hex can't update itself and
/// what to do (#1352).
pub(super) fn blocked(ui: &Ui, p: Paint) -> Option<El> {
    let view = ui.view.as_ref()?;
    let why = view
        .update_blocked
        .filter(|_| view.update_status == DesktopUpdateStatus::Available)?;
    Some(
        text(tr(why))
            .key("sidebar-update-blocked")
            .font(p.k.ty.small)
            .color(p.faint())
            .wrap()
            .mt(4.0)
            .px(SIDEBAR_PAD),
    )
}

/// What the staged dev build changed, while Restart to update shows.
pub(super) fn notes(ui: &Ui, p: Paint) -> Option<El> {
    ui.view
        .as_ref()
        .filter(|view| view.update_status == DesktopUpdateStatus::ReadyToRestart)
        .and_then(|view| view.update_notes.as_ref())
        .and_then(|notes| list(p, notes))
}

/// The first few changes and the release notes for this staged build.
fn list(p: Paint, notes: &crate::desktop::host::UpdateNotes) -> Option<El> {
    if notes.items.is_empty() {
        return None;
    }
    let c = &p.k.c;
    let url = notes.url.clone();
    let link = row()
        .key("whats-new")
        .h(FOOTER_LINE)
        .px(SIDEBAR_PAD)
        .center_y()
        .self_start()
        .radius(p.k.radius.sm)
        .role("link")
        .label(tr("Release notes"))
        .hover(c.hover)
        .press(c.pressed)
        .focusable(true)
        .focus_ring(2.0, -2.0, c.border_focus)
        .on_press(move |ui: &mut Ui| {
            if ui.live()
                && let Err(error) = crate::desktop::opencode_catalog::open_url(&url)
            {
                ui.error = Some(format!("{error:#}"));
            }
        })
        .child(
            text(tr("Release notes"))
                .key("label")
                .font(p.k.ty.small)
                .color(c.text_muted)
                .truncate(),
        );
    let items = notes
        .items
        .iter()
        .take(SHOWN)
        .enumerate()
        .map(|(index, item)| {
            text(format!("· {item}"))
                .key(format!("item{index}"))
                .font(p.k.ty.small)
                .color(p.faint())
                .truncate()
                .px(SIDEBAR_PAD)
        });
    Some(
        col()
            .key("sidebar-update-notes")
            .mt(4.0)
            .gap(2.0)
            .child(link)
            .children(items),
    )
}
