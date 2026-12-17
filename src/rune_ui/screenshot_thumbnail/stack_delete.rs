//! One deletion path for the toolbar, menu and drag target. It either asks
//! for confirmation or starts moving the file to Trash at once, and never
//! assumes that a drag acceptance means a filesystem operation has succeeded.

use super::{Cards, INSET, files};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint, PushSize};
use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant};
use std::time::Duration;

#[derive(Clone, Copy)]
pub(super) struct Deletion {
    pub id: u64,
    pub pending: bool,
    /// The alertdialog is open, asking before moving the file.
    pub confirming: bool,
}

impl Cards {
    pub(super) fn ask_delete(&mut self, id: u64, tx: &mut Tx) {
        if self.deletion.is_some() || self.get(id).is_none() {
            return;
        }
        self.hover(None);
        if self.confirm_delete {
            self.deletion = Some(Deletion {
                id,
                pending: false,
                confirming: true,
            });
            if let Some(overlay) = &self.overlay {
                overlay.request_keys();
            }
            tx.focus("keep-file", tx.focus_visible());
        } else {
            self.deletion = Some(Deletion {
                id,
                pending: true,
                confirming: false,
            });
            self.start_delete(id, tx);
        }
        tx.wake_after(Duration::ZERO);
    }

    pub(super) fn cancel_delete(&mut self, tx: &mut Tx) {
        if let Some(d) = self.deletion.filter(|d| d.confirming && !d.pending) {
            self.deletion = None;
            tx.focus(format!("card-{}", d.id), tx.focus_visible());
            tx.wake_after(Duration::ZERO);
        }
    }

    pub(super) fn confirm_delete_file(&mut self, id: u64, tx: &mut Tx) {
        let Some(d) = self
            .deletion
            .as_mut()
            .filter(|d| d.id == id && d.confirming && !d.pending)
        else {
            return;
        };
        d.pending = true;
        self.start_delete(id, tx);
    }

    fn start_delete(&mut self, id: u64, tx: &mut Tx) {
        #[cfg(test)]
        if let Some(launch) = self.delete_with.as_mut() {
            let started = launch(id);
            if !started {
                self.deleted(id, false, tx);
            }
            return;
        }
        let started = self
            .get(id)
            .zip(self.overlay.clone())
            .is_some_and(|(card, overlay)| {
                files::delete(card.shot.path.clone(), card.identity, overlay, id)
            });
        if !started {
            self.deleted(id, false, tx);
        }
    }

    pub(super) fn deleted(&mut self, id: u64, ok: bool, tx: &mut Tx) {
        if !self.deletion.is_some_and(|d| d.id == id && d.pending) {
            return;
        }
        self.deletion = None;
        if ok {
            self.discard(id, tx);
        } else {
            // A failed drag-to-trash drop must put the card back on screen.
            if self.dragging == Some(id) {
                super::trash_zone::finish_swallow(id);
                self.drag_ended(id, tx);
            }
            self.trash.cancel_swallow(id);
            self.note(id, tr("Couldn’t move to Trash").to_owned(), tx);
            tx.focus(format!("card-{id}"), tx.focus_visible());
        }
    }

    pub(super) fn confirmation(&self, p: Paint) -> Option<El> {
        let d = self.deletion.filter(|d| d.confirming)?;
        let card = self.get(d.id)?;
        let title = tr("Move this file to Trash?");
        let [x, y, w, h] = self.area();
        let width = METRICS.list_w.min((w - 2. * INSET).max(1.));
        let left = if self.layout.left() {
            x + INSET
        } else {
            x + w - INSET - width
        };
        let keep = Button::new(tr("Cancel"))
            .variant(ButtonVariant::Neutral)
            .disabled(d.pending)
            .build_push(p.k)
            .key("keep-file")
            .grow(1.)
            .on_press(|s: &mut Cards, tx: &mut Tx| s.cancel_delete(tx));
        let delete = Button::new(tr("Move to Trash"))
            .variant(ButtonVariant::Danger)
            .disabled(d.pending)
            .build_push(p.k)
            .key("trash-file")
            .grow(1.)
            .on_press(move |s: &mut Cards, tx: &mut Tx| s.confirm_delete_file(d.id, tx));
        let mut panel = col()
            .key("confirm-file")
            .role("alertdialog")
            .label(title)
            .w(width)
            .gap(METRICS.label_gap)
            .px(METRICS.row_px)
            .py(METRICS.row_px)
            .radius(CAPSULE.radius)
            .fill(p.k.c.bg_base)
            .border(p.hair, p.k.c.border_base)
            .child(text(title).font(p.strong()).color(p.text()).wrap())
            .child(
                text(card.shot.path.display().to_string())
                    .font(p.description())
                    .color(p.muted())
                    .wrap(),
            )
            .child(
                text(tr("Any private history copy will be kept."))
                    .font(p.description())
                    .color(p.muted())
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .gap(METRICS.label_gap)
                    .child(keep)
                    .child(delete),
            )
            .hit()
            .modal_tx(true, |s: &mut Cards, tx: &mut Tx| s.cancel_delete(tx));
        for shadow in &p.k.elevation.overlay {
            panel = panel.box_shadow(*shadow);
        }
        let area = col().absolute(left, y + INSET).size(width, h - 2. * INSET);
        Some(
            if self.layout.top() {
                area
            } else {
                area.justify_end()
            }
            .child(panel),
        )
    }
}
