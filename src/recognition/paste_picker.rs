//! Listener side of the existing Paste Last binding. A library scan never
//! blocks a delivered shortcut edge. One bounded reader serves every hold.
use crate::app_settings::RuntimeHotkey;
use crate::audio::CaptureInstant;
use crate::history::History;
use crate::parakeet::DictationWorker;
use crate::paste::{
    browse::{self, Choice, Nav},
    gesture::{Effect, Gesture},
    recent::{self, Request, Target, Version},
};
use crate::suppression::InputEvent;
use crate::transcription::engine::TranscriptionEngine;
use std::sync::{
    Arc,
    mpsc::{self, SyncSender},
};
use std::time::{Duration, Instant};

/// The Paste Last picker, and Labs › Keep cancelled words, as the listener
/// holds them: the picker always, and the cancel path's word writer only
/// while Keep cancelled words is on. The picker reads what History already
/// keeps; it never asks for a cancelled dictation's words to be written.
/// `sync` runs on every listener pass, so the lab applies without a
/// restart, and turning it off drops the writer, so a cancel discards its
/// words again.
pub(super) struct Lab {
    history: Option<History>,
    engine: Option<Arc<TranscriptionEngine>>,
    picker: Picker,
    writer: Option<super::cancelled_words::Writer>,
    /// Whether Keep cancelled words is on.
    keep_cancelled: bool,
}

impl Lab {
    pub fn new(history: Option<History>, engine: Option<Arc<TranscriptionEngine>>) -> Self {
        Self {
            picker: Picker::new(history.clone()),
            history,
            engine,
            writer: None,
            keep_cancelled: false,
        }
    }
    pub fn sync(&mut self, keep_cancelled: bool) {
        self.keep_cancelled = keep_cancelled;
        if !keep_cancelled {
            self.writer = None;
        }
    }
    pub fn busy(&self) -> bool {
        self.picker.busy()
    }
    pub fn picker(&mut self) -> &mut Picker {
        &mut self.picker
    }
    /// Started on the first deliberate cancel after Keep cancelled words
    /// turns on, and never while it is off.
    pub fn writer(&mut self) -> Option<&super::cancelled_words::Writer> {
        if !self.keep_cancelled {
            return None;
        }
        if self.writer.is_none() {
            let history = self.history.clone()?;
            let engine = self.engine.clone()?;
            self.writer = super::cancelled_words::Writer::start(history, engine);
        }
        self.writer.as_ref()
    }
}

struct Invocation {
    epoch: u64,
    binding: RuntimeHotkey,
    target: Target,
    check: Instant,
    /// The rows are being read for this invocation.
    reading: bool,
}
pub(super) struct Picker {
    hold: Gesture,
    active: Option<Invocation>,
    history: Option<History>,
    reader: Option<SyncSender<u64>>,
}

impl Picker {
    pub fn new(history: Option<History>) -> Self {
        Self {
            hold: Default::default(),
            active: None,
            history,
            reader: None,
        }
    }
    pub fn busy(&self) -> bool {
        self.active.is_some()
    }
    pub fn press(
        &mut self,
        binding: RuntimeHotkey,
        at: CaptureInstant,
        worker: &DictationWorker,
    ) -> Result<(), &'static str> {
        if self.busy() {
            return Ok(());
        }
        let target = Target::capture().ok_or("could not confirm the paste target")?;
        let can_hold = browse::available()
            && !crate::suppression::secure_input::enabled()
            && binding.key_code.is_some();
        if !can_hold {
            return worker.paste_recent(Request {
                id: None,
                version: Version::Cleaned,
                target,
            });
        }
        let epoch = browse::begin();
        // Read the rows while the key is held, so the picker opens the
        // moment the hold passes; a tap leaves them unread.
        let reading = self.read(epoch).is_ok();
        self.active = Some(Invocation {
            epoch,
            binding,
            target,
            check: Instant::now(),
            reading,
        });
        self.hold.press(binding, at, true);
        Ok(())
    }
    pub fn edge(
        &mut self,
        event: InputEvent,
        at: CaptureInstant,
        worker: &DictationWorker,
    ) -> Result<(), &'static str> {
        if self.active.is_none() {
            return Ok(());
        }
        // Open, the picker outlives the keys: the session tap's keys, a
        // click on a row, or a click outside it end it.
        if browse::open() {
            if matches!(event, InputEvent::TapDisabled) {
                self.cancel();
            }
            return Ok(());
        }
        let effect = self.hold.edge(event, at);
        self.apply(effect, worker)
    }
    pub fn tick(&mut self, paused: bool, worker: &DictationWorker) -> Result<(), &'static str> {
        let Some(inv) = self.active.as_mut() else {
            return Ok(());
        };
        if paused
            || crate::suppression::secure_input::enabled()
            || crate::app_settings::runtime_hotkeys().paste_last != Some(inv.binding)
        {
            self.cancel();
            return Ok(());
        }
        if Instant::now() >= inv.check {
            inv.check = Instant::now() + Duration::from_millis(120);
            if !inv.target.unchanged() {
                self.cancel();
                return Ok(());
            }
        }
        if let Some(choice) = browse::take(inv.epoch) {
            let inv = self.active.take().unwrap();
            self.hold.cancel();
            return match choice {
                Choice::Cancel => Ok(()),
                Choice::Item(id, version) => worker.paste_recent(Request {
                    id: Some(id),
                    version,
                    target: inv.target,
                }),
                Choice::Open(id) => {
                    if let Some(bundle) = recent::capture_bundle(&id) {
                        crate::rune_ui::paste_picker::open_in_editor(&bundle);
                    }
                    Ok(())
                }
            };
        }
        let effect = self.hold.tick(CaptureInstant::now());
        self.apply(effect, worker)
    }
    fn apply(&mut self, effect: Effect, worker: &DictationWorker) -> Result<(), &'static str> {
        match effect {
            Effect::Wait => Ok(()),
            Effect::Cancel => {
                self.cancel();
                Ok(())
            }
            Effect::PasteLatest => {
                let inv = self.active.take().unwrap();
                if !browse::tap(inv.epoch) {
                    return Ok(());
                }
                worker.paste_recent(Request {
                    id: None,
                    version: Version::Cleaned,
                    target: inv.target,
                })
            }
            Effect::Browse => {
                let inv = self.active.as_ref().unwrap();
                let (epoch, reading) = (inv.epoch, inv.reading);
                browse::reveal(epoch);
                if !reading && let Err(error) = self.read(epoch) {
                    self.cancel();
                    return Err(error);
                }
                Ok(())
            }
        }
    }
    /// Asks the one bounded reader for this invocation's rows.
    fn read(&mut self, epoch: u64) -> Result<(), &'static str> {
        if self.reader.is_none() {
            let (tx, rx) = mpsc::sync_channel(4);
            let history = self.history.clone();
            std::thread::Builder::new()
                .name("paste-choices".into())
                .spawn(move || {
                    while let Ok(mut epoch) = rx.recv() {
                        // Only the newest press can still be current.
                        while let Ok(newer) = rx.try_recv() {
                            epoch = newer;
                        }
                        let Some(history) = history.as_ref() else {
                            browse::show(epoch, Vec::new());
                            continue;
                        };
                        // The first rows open the picker at once; the deep
                        // list follows, unless a tap or a choice came first.
                        browse::show(epoch, recent::current_rows(history, recent::FIRST));
                        if browse::wants(epoch) {
                            browse::extend(epoch, recent::current_rows(history, recent::DEEP));
                        }
                    }
                })
                .map_err(|_| "paste list is unavailable")?;
            self.reader = Some(tx);
        }
        self.reader
            .as_ref()
            .unwrap()
            .try_send(epoch)
            .map_err(|_| "paste list is busy")
    }
    pub fn cancel(&mut self) {
        if self.active.take().is_some() {
            browse::nav(Nav::Cancel);
        }
        self.hold.cancel();
    }
}
impl Drop for Picker {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paste::gesture::Effect;

    /// Paste Last runs the same gesture over an Annotate capture or a
    /// meeting as anywhere else (the capture never takes the shortcut): a
    /// tap pastes, a hold opens the picker.
    #[test]
    fn paste_last_taps_and_holds_while_annotate_records() {
        use crate::app_settings::{HotkeyBinding, OPTION_KEY_MASK, SHIFT_KEY_MASK};
        let binding = HotkeyBinding::paste_last_default().runtime();
        let v = binding.key_code.expect("Paste Last binds a key");
        let key = |code, down, flags| InputEvent::Key { code, down, flags };
        let held = OPTION_KEY_MASK | SHIFT_KEY_MASK;
        let at = |ms| CaptureInstant::from_nanos(ms * 1_000_000u64);
        let mut lab = Lab::new(None, None);
        lab.sync(false);
        let picker = lab.picker();
        assert_eq!(picker.hold.press(binding, at(0), true), Effect::Wait);
        let up = key(v, false, held);
        assert_eq!(picker.hold.edge(up, at(90)), Effect::PasteLatest);
        assert_eq!(picker.hold.press(binding, at(1_000), true), Effect::Wait);
        assert_eq!(picker.hold.tick(at(1_400)), Effect::Browse);
    }

    /// The picker is there from the listener's first pass, with no lab:
    /// a hold browses.
    #[test]
    fn holding_paste_last_browses_without_a_lab() {
        let binding = RuntimeHotkey {
            modifiers: Default::default(),
            key_code: Some(9),
        };
        let at = |ms| CaptureInstant::from_nanos(ms * 1_000_000u64);
        let mut lab = Lab::new(None, None);
        lab.sync(false);
        let picker = lab.picker();
        assert_eq!(picker.hold.press(binding, at(0), true), Effect::Wait);
        assert_eq!(picker.hold.tick(at(400)), Effect::Browse);
    }

    /// The picker on for everyone never keeps a cancelled dictation's
    /// words: only Keep cancelled words asks for its writer, and turning it
    /// off drops the writer again.
    #[test]
    fn only_keep_cancelled_words_keeps_cancelled_words() {
        let mut lab = Lab::new(None, None);
        lab.sync(false);
        assert!(!lab.keep_cancelled && lab.writer().is_none());
        lab.sync(true);
        assert!(lab.keep_cancelled, "the lab asks for the words");
        lab.sync(false);
        assert!(
            !lab.keep_cancelled && lab.writer().is_none(),
            "off, a cancel discards its words"
        );
    }
}
