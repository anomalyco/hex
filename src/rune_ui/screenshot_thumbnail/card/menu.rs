//! Native menus share dispatch so dismissal always resumes the card's timer.

use rune::{PointerPress, PopupAnchor, PopupItem, PopupMenu, Tx};

use super::super::{CardKey, Cards, files};
use super::{delete_label, edit_label};
use crate::desktop::i18n::tr;

fn preview() -> PopupItem {
    PopupItem::new("preview", files::preview_label())
}

fn reveal() -> PopupItem {
    PopupItem::new("reveal", tr("Show in Finder"))
}

pub(super) fn more(id: u64, tx: &mut Tx) {
    let menu = PopupMenu::new().item(preview()).item(reveal());
    show(id, menu, format!("card-more-{id}"), tx);
}

pub(super) fn full(
    id: u64,
    recording: bool,
    confirm_delete: bool,
    press: PointerPress,
    tx: &mut Tx,
) {
    let mut menu = PopupMenu::new().item(PopupItem::new("edit", edit_label(recording)));
    if recording {
        menu = menu.item(PopupItem::new("play", tr("Play")));
    } else {
        menu = menu
            .item(PopupItem::new("pin", tr("Pin to screen")))
            .item(preview());
    }
    let menu = menu
        .item(PopupItem::new("copy", tr("Copy")))
        .item(reveal())
        .separator()
        .item(PopupItem::new("close", tr("Dismiss")))
        .item(PopupItem::new("trash", delete_label(confirm_delete)));
    show(id, menu, press, tx);
}

fn show(id: u64, menu: PopupMenu, anchor: impl Into<PopupAnchor>, tx: &mut Tx) {
    tx.popup_menu(menu, anchor, move |s: &mut Cards, picked, tx| {
        s.menu = None;
        tx.wake_after(std::time::Duration::ZERO);
        let action = match picked {
            Some("pin") => CardKey::Pin,
            Some("edit") => CardKey::Edit,
            Some("play") => CardKey::Play,
            Some("preview") => CardKey::Preview,
            Some("copy") => CardKey::Copy,
            Some("reveal") => CardKey::Reveal,
            Some("trash") => CardKey::Trash,
            Some("close") => CardKey::Close,
            _ => return,
        };
        s.act(id, action, tx);
    });
}
