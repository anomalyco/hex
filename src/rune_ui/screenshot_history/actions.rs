use std::io::Read;
use std::path::PathBuf;

use super::{PANEL, Panel, archive};
use crate::desktop::{file_dialog, i18n::tr};
use crate::rune_ui::{screenshot_pin, screenshot_thumbnail};
use crate::screenshots::save;

pub(super) enum Action {
    Copy,
    Annotate,
    Pin,
    Save(PathBuf),
    Remove,
}

impl Action {
    /// A successful handoff closes history. Copy and Save As leave it open.
    pub(super) fn run(self, id: u64) -> Option<&'static str> {
        if !crate::labs::screenshots()
            || !crate::app_settings::screenshot_settings().history_enabled
        {
            return Some(tr("Screenshot history is off"));
        }
        if matches!(self, Self::Remove) {
            return Some(if archive::remove(id).is_ok() {
                tr("Removed")
            } else {
                tr("Couldn't remove screenshot")
            });
        }
        let Some(path) = archive::original(id) else {
            return Some(tr("Couldn't open"));
        };
        if matches!(self, Self::Pin) {
            screenshot_pin::open(path);
            return None;
        }
        let Ok(file) = std::fs::File::open(path) else {
            return Some(tr("Couldn't open"));
        };
        const MAX_BYTES: u64 = 256 * 1024 * 1024;
        let mut bytes = Vec::new();
        if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > MAX_BYTES
            || !(bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(b"\xff\xd8\xff"))
        {
            return Some(tr("Couldn't open"));
        }
        if !crate::labs::screenshots()
            || !crate::app_settings::screenshot_settings().history_enabled
        {
            return Some(tr("Screenshot history is off"));
        }
        match self {
            // A private archive URL must never reach the pasteboard.
            Self::Copy => Some(if save::copy(&bytes, None).is_ok() {
                tr("Copied")
            } else {
                tr("Couldn't copy")
            }),
            Self::Save(path) => Some(if save::write_to(&path, &bytes).is_ok() {
                tr("Saved")
            } else {
                tr("Couldn't save")
            }),
            Self::Annotate => screenshot_thumbnail::editor::open_markup(&bytes)
                .err()
                .map(|_| tr("Couldn't open")),
            Self::Pin | Self::Remove => unreachable!(),
        }
    }
}

impl Panel {
    pub(super) fn dispatch(&mut self, action: Action) {
        let Some(id) = self.selected().map(|shot| shot.id) else {
            return;
        };
        if self.busy || self.saving.is_some() || self.confirm != matches!(action, Action::Remove) {
            return;
        }
        self.confirm = false;
        self.note = None;
        self.busy = self
            .actions
            .as_ref()
            .is_some_and(|queue| queue.try_send((id, action)).is_ok());
        if !self.busy {
            self.note = Some(tr("Couldn't open"));
        }
    }

    pub(super) fn save_as(&mut self) {
        if self.busy || self.confirm || self.saving.is_some() {
            return;
        }
        let (Some(shot), Some(handle)) = (self.selected(), PANEL.get()) else {
            return;
        };
        let id = shot.id;
        let extensions: &'static [&'static str] =
            match shot.original.extension().and_then(|e| e.to_str()) {
                Some("jpg" | "jpeg") => &["jpg", "jpeg"],
                _ => &["png"],
            };
        let local = crate::meeting::query::iso_local(shot.at_ms);
        let stamp = local
            .get(..19)
            .unwrap_or_default()
            .replace('T', " ")
            .replace(':', ".");
        let dialog = file_dialog::Dialog {
            title: tr("Save as…").into(),
            directory: Some(crate::app_settings::screenshot_settings().export_folder()),
            target: file_dialog::Target::Save {
                filters: vec![file_dialog::Filter {
                    label: tr("Screenshot").into(),
                    extensions,
                }],
                file_name: format!("{} {stamp}.{}", tr("Screenshot"), extensions[0]),
            },
        };
        let epoch = self.epoch;
        self.saving = Some((
            id,
            file_dialog::open_over_overlays(dialog, move || {
                handle.update(move |s, _| {
                    if s.epoch != epoch {
                        return;
                    }
                    let Some((pending_id, pending)) = &s.saving else {
                        return;
                    };
                    if *pending_id != id {
                        return;
                    }
                    let Some(answer) = pending.poll() else { return };
                    s.saving = None;
                    handle.request_keys();
                    match answer {
                        Ok(Some(path)) if s.selected().is_some_and(|shot| shot.id == id) => {
                            s.dispatch(Action::Save(path));
                        }
                        Err(_) => s.note = Some(tr("Couldn't save")),
                        _ => {}
                    }
                });
            }),
        ));
    }
}
