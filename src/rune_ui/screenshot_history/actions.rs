use std::io::Read;

use super::{Action, CaptureKey, PANEL, Panel, Shot, archive, recordings, removal};
use crate::desktop::{file_dialog, i18n::tr};
use crate::rune_ui::{screenshot_pin, screenshot_thumbnail};
use crate::screenshots::save;

const MAX_STILL_BYTES: u64 = 256 * 1024 * 1024;

fn history_on() -> bool {
    crate::labs::screenshots() && crate::app_settings::screenshot_settings().history_enabled
}

fn read_still(shot: &Shot) -> Option<Vec<u8>> {
    if shot.is_recording() {
        return None;
    }
    let file = std::fs::File::open(&shot.original).ok()?;
    let mut bytes = Vec::new();
    if file
        .take(MAX_STILL_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_STILL_BYTES
        || !(bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(b"\xff\xd8\xff"))
    {
        return None;
    }
    Some(bytes)
}

impl Action {
    /// Worker-only operation after re-resolving the exact snapshot identity.
    /// None closes history after a successful handoff; Some keeps it open with
    /// a localized outcome.
    pub(super) fn run(self, shot: Shot) -> Option<&'static str> {
        if !history_on() {
            return Some(tr("Screenshot history is off"));
        }
        let target = shot.identity();
        if removal::hidden(&target) {
            return Some(if matches!(&self, Self::Remove) {
                tr("Removed from history")
            } else {
                tr("Couldn't open")
            });
        }
        let Some(live) = archive::resolve(&target).filter(|row| row.matches(&target)) else {
            return Some(if matches!(&self, Self::Remove) {
                tr("Couldn't remove screenshot")
            } else {
                tr("Couldn't open")
            });
        };
        match self {
            Self::Remove => {
                if !history_on() {
                    return Some(tr("Screenshot history is off"));
                }
                Some(if removal::schedule(live.identity()) {
                    tr("Removed from history")
                } else {
                    tr("Couldn't remove screenshot")
                })
            }
            Self::Reveal => {
                if !live.is_recording() {
                    return Some(tr("Couldn't open"));
                }
                if !history_on() {
                    return Some(tr("Screenshot history is off"));
                }
                crate::meeting::reveal(&live.original);
                Some(tr("Reveal"))
            }
            Self::EditRecording => {
                if !live.is_recording() {
                    return Some(tr("Couldn't open"));
                }
                if !history_on() {
                    return Some(tr("Screenshot history is off"));
                }
                if recordings::edit(&live) {
                    None
                } else {
                    Some(tr("Couldn't open"))
                }
            }
            Self::Pin => {
                let CaptureKey::Screenshot(id) = live.key else {
                    return Some(tr("Couldn't open"));
                };
                if !history_on() {
                    return Some(tr("Screenshot history is off"));
                }
                match screenshot_pin::toggle_history(id, live.original.clone(), super::refresh_pins)
                {
                    Some(true) => Some(tr("Pin to screen")),
                    Some(false) => Some(tr("Unpin")),
                    None => Some(tr("Couldn't open")),
                }
            }
            Self::Copy => {
                if live.is_recording() {
                    if !live.original.is_file() {
                        return Some(tr("Couldn't copy"));
                    }
                    if !history_on() {
                        return Some(tr("Screenshot history is off"));
                    }
                    Some(if save::copy_saved(&live.original, true).is_ok() {
                        tr("Movie copied")
                    } else {
                        tr("Couldn't copy")
                    })
                } else {
                    let Some(bytes) = read_still(&live) else {
                        return Some(tr("Couldn't open"));
                    };
                    if !history_on() {
                        return Some(tr("Screenshot history is off"));
                    }
                    // A private archive URL must never reach the pasteboard.
                    Some(if save::copy(&bytes, None).is_ok() {
                        tr("Copied")
                    } else {
                        tr("Couldn't copy")
                    })
                }
            }
            Self::Save(path) => {
                if live.is_recording() {
                    return Some(tr("Couldn't save"));
                }
                let Some(bytes) = read_still(&live) else {
                    return Some(tr("Couldn't open"));
                };
                if path == live.original {
                    return Some(tr("Couldn't save"));
                }
                if !history_on() {
                    return Some(tr("Screenshot history is off"));
                }
                Some(if save::write_to(&path, &bytes).is_ok() {
                    tr("Saved")
                } else {
                    tr("Couldn't save")
                })
            }
            Self::Annotate => {
                let Some(bytes) = read_still(&live) else {
                    return Some(tr("Couldn't open"));
                };
                if !history_on() {
                    return Some(tr("Screenshot history is off"));
                }
                screenshot_thumbnail::editor::open_markup(&bytes)
                    .err()
                    .map(|_| tr("Couldn't open"))
            }
        }
    }
}

impl Panel {
    pub(super) fn dispatch(&mut self, action: Action) {
        if self.busy || self.saving.is_some() || self.menu.is_some() {
            return;
        }
        let Some(shot) = self.selected().cloned() else {
            return;
        };
        let target = shot.identity();
        let remove = matches!(&action, Action::Remove);
        if remove {
            if self.confirm.as_ref() != Some(&target) {
                return;
            }
        } else if self.confirm.is_some() {
            return;
        }
        let compatible = match &action {
            Action::Copy | Action::Remove => true,
            Action::Annotate | Action::Pin | Action::Save(_) => !shot.is_recording(),
            Action::EditRecording | Action::Reveal => shot.is_recording(),
        };
        if !compatible {
            return;
        }
        self.confirm = None;
        if removal::hidden(&target) {
            return;
        }
        self.note = None;
        self.busy = self
            .actions
            .as_ref()
            .is_some_and(|queue| queue.try_send((shot, action)).is_ok());
        if !self.busy {
            self.note = Some(tr("Couldn't open"));
        }
    }

    pub(super) fn save_as(&mut self) {
        if !self.open
            || self.busy
            || self.confirm.is_some()
            || self.saving.is_some()
            || self.menu.is_some()
        {
            return;
        }
        let (Some(shot), Some(handle)) = (self.selected().cloned(), PANEL.get()) else {
            return;
        };
        if shot.is_recording() {
            return;
        }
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
        let target = shot.identity();
        let identity = target.clone();
        self.saving = Some((
            target,
            file_dialog::open_over_overlays(dialog, move || {
                let identity = identity.clone();
                handle.update(move |s, _| {
                    if s.epoch != epoch {
                        return;
                    }
                    let Some((pending, dialog)) = &s.saving else {
                        return;
                    };
                    if pending != &identity {
                        return;
                    }
                    let Some(answer) = dialog.poll() else { return };
                    s.saving = None;
                    handle.request_keys();
                    match answer {
                        Ok(Some(path))
                            if s.selected().is_some_and(|shot| shot.matches(&identity)) =>
                        {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_ui::screenshot_history::model::{CaptureKey, Listing};
    use std::path::PathBuf;
    use std::sync::mpsc::sync_channel;

    fn still(id: u64) -> Shot {
        Shot {
            key: CaptureKey::Screenshot(id),
            at_ms: 1_795_262_400_000 + id,
            original: PathBuf::from(format!("{id}.png")),
            thumbnail: PathBuf::from(format!("{id}-preview.png")),
            duration_ms: 0,
            has_audio: false,
            file: None,
        }
    }

    fn recording(id: u64) -> Shot {
        Shot {
            key: CaptureKey::Recording(id),
            at_ms: 1_795_262_400_000 + id,
            original: PathBuf::from(format!("{id}.mp4")),
            thumbnail: PathBuf::from(format!("{id}-preview.png")),
            duration_ms: 4_200,
            has_audio: true,
            file: None,
        }
    }

    fn panel(rows: Vec<Shot>) -> Panel {
        let mut s = Panel {
            open: true,
            ..Panel::default()
        };
        assert!(s.replace(0, Listing::Ready(rows)));
        s
    }

    #[test]
    fn confirmed_remove_is_bound_to_the_exact_selected_identity() {
        let mut s = panel(vec![still(2), still(1)]);
        let (send, receive) = sync_channel(2);
        s.actions = Some(send);
        let target = s.rows[0].identity();
        let stale = s.rows[1].identity();

        s.dispatch(Action::Remove);
        assert!(receive.try_recv().is_err());
        assert!(s.confirm.is_none() && !s.busy);

        s.confirm = Some(stale);
        s.dispatch(Action::Remove);
        assert!(receive.try_recv().is_err());
        assert_eq!(s.confirm.as_ref(), Some(&s.rows[1].identity()));
        assert!(!s.busy);

        s.confirm = Some(target.clone());
        let shot = s.rows[0].clone();
        s.dispatch(Action::Remove);
        assert_eq!(receive.try_recv().unwrap(), (shot, Action::Remove));
        assert!(s.confirm.is_none());
        assert!(s.busy);

        s.dispatch(Action::Copy);
        assert!(receive.try_recv().is_err());
    }

    #[test]
    fn typed_actions_reject_the_other_media_kind_and_open_menus() {
        let mut s = panel(vec![recording(1)]);
        let (send, receive) = sync_channel(2);
        s.actions = Some(send);
        s.dispatch(Action::Annotate);
        s.dispatch(Action::Pin);
        s.dispatch(Action::Save(PathBuf::from("out.png")));
        assert!(receive.try_recv().is_err());
        assert!(!s.busy);

        s.menu = Some(CaptureKey::Recording(1));
        s.dispatch(Action::Copy);
        s.dispatch(Action::Reveal);
        assert!(receive.try_recv().is_err());
        assert!(!s.busy);
        s.menu = None;

        s.dispatch(Action::Reveal);
        assert_eq!(
            receive.try_recv().unwrap(),
            (s.rows[0].clone(), Action::Reveal)
        );
        assert!(s.busy);

        let mut stills = panel(vec![still(1)]);
        let (still_send, still_receive) = sync_channel(1);
        stills.actions = Some(still_send);
        stills.dispatch(Action::EditRecording);
        stills.dispatch(Action::Reveal);
        assert!(still_receive.try_recv().is_err());
        assert!(!stills.busy);
    }

    #[test]
    fn save_as_never_opens_for_recordings_or_blocked_panels() {
        let mut s = panel(vec![recording(1)]);
        s.save_as();
        assert!(s.saving.is_none());

        let mut stills = panel(vec![still(1)]);
        let (send, _receive) = sync_channel(1);
        stills.actions = Some(send);
        stills.busy = true;
        stills.save_as();
        assert!(stills.saving.is_none());
        stills.busy = false;
        stills.confirm = Some(stills.rows[0].identity());
        stills.save_as();
        assert!(stills.saving.is_none());
    }
}
