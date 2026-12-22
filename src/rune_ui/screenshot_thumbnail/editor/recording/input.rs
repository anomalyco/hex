//! Keep the editor's transport shortcuts out of native fields and modal panels.

use rune::{Curve, Easing, Key, KeyEvent, Mods, TextEdit, Tx};

use super::super::{Editor, Out};
use super::panels::{self, Action as Panel};
use super::shell::Action;
use super::timeline::Target;
use super::visibility::Layer;

impl Editor {
    pub(in super::super) fn recording_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(r) = &self.recording else {
            return false;
        };
        if self.saving.is_some() || r.rename.editing() {
            return false;
        }
        if r.open.is_some() {
            if key.key == Key::Escape && !r.resolution_open {
                // Rune normally routes Escape to the IME before on_key.
                // Leave cancellation to it while the field still has marked text.
                if r.open == Some(Action::Send) && r.search.focused && r.search.is_composing() {
                    return false;
                }
                self.dismiss_recording_menu(tx);
                return true;
            }
            return false;
        }
        if tx.text_focused() || r.drag.is_some() {
            return false;
        }
        if key.key == Key::Escape {
            self.recording_action(Action::Close, tx);
            return true;
        }
        if key.is_command('s') || key.is_command('c') {
            if !tx.key_repeat() {
                self.recording_action(
                    if key.is_command('s') {
                        Action::Export
                    } else {
                        Action::Copy
                    },
                    tx,
                );
            }
            return true;
        }
        if key.mods != Mods::NONE && key.mods != Mods::SHIFT {
            return false;
        }
        let text = match &key.key {
            Key::Text(text) => text.to_ascii_lowercase(),
            Key::Left => "left".into(),
            Key::Right => "right".into(),
            _ => return false,
        };
        let action = match text.as_str() {
            " " if tx.focus_visible() && tx.focused().is_some() => return false,
            " " => Action::PlayPause,
            "l" => Action::Loop,
            "p" => Action::Precision,
            "r" => Action::Reset,
            "?" => Action::Shortcuts,
            "i" | "o" => {
                self.mark_boundary(text == "i", tx);
                return true;
            }
            "left" | "," | "<" | "right" | "." | ">" => {
                let target = match (text.as_str(), tx.focused()) {
                    ("left" | "right", Some("recording-trim-start")) => Target::Start,
                    ("left" | "right", Some("recording-trim-end")) => Target::End,
                    ("left" | "right", Some("recording-zoom")) => return false,
                    _ => Target::Playhead,
                };
                self.recording_step(
                    target,
                    matches!(text.as_str(), "right" | "." | ">"),
                    key.mods.shift,
                    tx,
                );
                return true;
            }
            _ => return false,
        };
        if !tx.key_repeat() {
            self.recording_action(action, tx);
            tx.instant();
        }
        true
    }

    pub(super) fn dismiss_recording_menu(&mut self, tx: &mut Tx) {
        let Some(r) = &mut self.recording else { return };
        let trigger = match r.open.take() {
            Some(Action::Audio) => "recording-audio-button",
            Some(Action::Layers) => "recording-layers-button",
            Some(Action::Shortcuts) => "recording-shortcuts-button",
            Some(Action::Send) => "recording-send-button",
            Some(Action::Export) => "recording-export-button",
            _ => return,
        };
        self.send = None;
        r.resolution_open = false;
        tx.focus_when_shown(trigger, tx.focus_visible());
        tx.animated();
    }

    pub(super) fn recording_action(&mut self, action: Action, tx: &mut Tx) {
        let busy = self.export_busy();
        let Some(r) = &mut self.recording else { return };
        if !self.on || self.saving.is_some() || r.drag.is_some() {
            return;
        }
        if busy
            && matches!(
                action,
                Action::Close | Action::Export | Action::Send | Action::Copy | Action::Layers
            )
        {
            return;
        }
        tx.instant();
        match action {
            Action::Close => {
                r.rename = Default::default();
                tx.blur();
                self.close(tx);
            }
            Action::Previous | Action::Next => {
                self.recording_step(Target::Playhead, action == Action::Next, false, tx)
            }
            Action::Copy => self.deliver(Out::Copy, tx),
            Action::Send | Action::Export | Action::Audio | Action::Layers | Action::Shortcuts => {
                if r.open.is_some() {
                    self.dismiss_recording_menu(tx);
                    return;
                }
                r.hover = None;
                r.open = Some(action.clone());
                match action {
                    Action::Send => {
                        r.search = TextEdit::new(String::new());
                        r.search.focused = true;
                        self.open_send();
                        tx.focus_when_shown(panels::SEARCH_KEY, false);
                    }
                    Action::Export => {
                        r.begin_export();
                        tx.focus_when_shown("recording-export-confirm", tx.focus_visible());
                    }
                    Action::Audio => {
                        if let Some(first) = r.tracks().first() {
                            tx.focus_when_shown(
                                format!("monitor-{:?}", first.source),
                                tx.focus_visible(),
                            );
                        }
                    }
                    Action::Layers => {
                        let target = r
                            .edit
                            .layers
                            .first_available()
                            .map_or("recording-layers", Layer::key);
                        tx.focus_when_shown(target, tx.focus_visible());
                    }
                    _ => tx.focus_when_shown("recording-shortcuts", tx.focus_visible()),
                }
                tx.animated();
            }
            Action::Precision => {
                let [x, y, ..] = self.layout().panel;
                self.pos = Some([x, y]);
                let Some(r) = &mut self.recording else { return };
                r.edit.toggle_precision();
                let opening = r.edit.precision();
                tx.animated();
                tx.motion_curve(Curve::tween(
                    if opening { 0.20 } else { 0.15 },
                    Easing::cubic(0.23, 1.0, 0.32, 1.0),
                ));
            }
            _ => self.transport_action(action, tx),
        }
    }

    pub(super) fn recording_panel(&mut self, action: Panel, tx: &mut Tx) {
        let Some(r) = &mut self.recording else { return };
        if !self.on || r.open.is_none() {
            return;
        }
        match action {
            Panel::Dismiss | Panel::Cancel => self.dismiss_recording_menu(tx),
            Panel::Layer(layer) => {
                if r.open == Some(Action::Layers) && r.edit.layers.toggle(layer) {
                    if let Some(clip) = &mut self.clip
                        && clip.playing
                    {
                        // Keep the selected frame while the new picture is prepared.
                        r.sync_playhead(clip);
                        clip.pause();
                        r.mirror(clip);
                    }
                    r.invalidate_picture(tx);
                }
            }
            Panel::Highlight(index) => {
                if let Some(list) = &mut self.send {
                    list.selected = index
                }
            }
            Panel::Send(dest) => {
                self.dismiss_recording_menu(tx);
                self.deliver(Out::Send(dest), tx);
            }
            Panel::ResolutionOpen(open) => r.resolution_open = open,
            Panel::Resolution(index) => {
                r.resolution_open = false;
                r.pick_resolution(index);
            }
            Panel::Quality(quality) => r.pick_quality(quality),
            Panel::Include(source) => r.include(source),
            Panel::Confirm => {
                if r.open != Some(Action::Export) || r.resolution_open {
                    return;
                }
                self.dismiss_recording_menu(tx);
                self.choose_save(tx);
            }
            Panel::Volume(..) | Panel::Toggle(_) => self.monitor(action, tx),
        }
    }
}
