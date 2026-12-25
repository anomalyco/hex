//! Recent captures stack inward from the selected display corner.
//! Each stays until dismissed, or with auto-close on (on by default in dev
//! builds, Labs › Auto-close screenshot cards in stable), until it has sat
//! [`AUTO_CLOSE_S`] untouched. A click
//! opens one in the editor, a drag carries its file out, ✕ closes it, and
//! a right-click offers the rest. While the pointer is on a card, its keys work
//! (`screenshots::key` takes them in the session tap): ⌘C copies, ⌘S shows
//! the file in Finder, ⌘E opens the editor, ⌘W or Escape closes it, Return
//! keeps it and closes. A dictation while cards show pastes as usual; only
//! the open editor takes the words (`screenshots::narration`).
//!
//! A Screenshots recording lands here too, as its first frame with its
//! length; a click opens it in the editor to trim.
//!
//! The cards closed last are kept, so the menu bar's Restore Last Capture
//! brings the newest of them back ([`Thumbnail::restore`]).
//!
//! A shot never fades in: its card starts as the shot itself, exactly where
//! and as large as it was taken, flat and square, and flies into the
//! corner, growing its corner and shadow as it lifts off ([`flight`]). A
//! click flies it on into the editor, which flies it back on close.

mod card;
pub(crate) mod editor;
pub(crate) mod files;
mod flight;
#[cfg(target_os = "macos")]
mod mac_drop;
mod shutter;
mod stack;
mod stack_delete;
mod stack_host;
#[cfg(target_os = "macos")]
pub(crate) use stack_host::Thumbnail;
use stack_host::pin_display;
#[cfg(target_os = "macos")]
#[allow(unused_imports)]
pub(crate) use stack_host::reconcile_stack;
#[cfg(test)]
mod stack_tests;
mod swipe;
#[cfg(test)]
mod swipe_tests;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use rune::{KeyPolicy, OverlayHandle, OverlayPlacement, OverlaySpec, Spring, Tx};

use self::flight::Flight;
use self::shutter::Launch;

/// The overlay, before a shot gives it its display's size: a laptop's.
pub(crate) const NOMINAL: (f32, f32) = (1440.0, 900.0);
/// The display a fixture card rests on, small enough to read in a golden.
const PREVIEW: (f32, f32) = (400.0, 300.0);
const CARD_MAX: (f32, f32) = (204.0, 144.0);
/// From the visible work area's edges to the cards.
const INSET: f32 = rune::tok::space::S6;
/// Between stacked cards.
const GAP: f32 = 12.0;
const RADIUS: f32 = super::capture_capsule::surface::SHELL_RADIUS;
const FADE: Spring = Spring::new(0.15, 0.0);
/// Out past the display's edge: short, critically damped, no bounce.
const LEAVE: Spring = Spring::new(0.18, 0.0);
const REDUCED: Spring =
    super::capture_capsule::tuning::spring(crate::rune_hud::spring::REDUCED_FADE);
/// How far it leans back as it leaves, about its anchored corner.
const TRAVEL_SCALE: f32 = 0.94;
/// How long leaving takes, before the empty overlay hides.
const LEAVE_S: f64 = 0.26;
/// How long a note such as "Copied" shows on its card.
const NOTE_S: f64 = 1.6;
/// How long a resting card waits, with the pointer off it, no note on it and
/// not open in the editor, before it closes itself while auto-close is on:
/// long enough to come back to a shot, short enough that cards don't pile up
/// in the corner.
const AUTO_CLOSE_S: f64 = 30.0;

/// How many closed cards Restore Last Capture can bring back.
const RECENT: usize = 10;

/// Whether the pointer is on a card, for the session tap's thread.
static HOVERED: AtomicBool = AtomicBool::new(false);
/// Whether a closed card can come back, for the menu bar.
static RESTORABLE: AtomicBool = AtomicBool::new(false);
/// The cards' overlay, for the editor to hand a card back to.
static CARDS: OnceLock<OverlayHandle<Cards>> = OnceLock::new();
/// The card open in the editor and where it rests now, for the editor to
/// fly back to; none once it's gone.
#[cfg(not(test))]
static HOME: Mutex<Option<(u64, [f32; 4])>> = Mutex::new(None);
#[cfg(test)]
thread_local! {
    // Each test's cards and editor run on its own thread.
    static HOME: Mutex<Option<(u64, [f32; 4])>> = const { Mutex::new(None) };
}

/// [`HOME`], locked.
fn with_home<R>(f: impl FnOnce(&mut Option<(u64, [f32; 4])>) -> R) -> R {
    let lock = |home: &Mutex<_>| f(&mut home.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(not(test))]
    return lock(&HOME);
    #[cfg(test)]
    return HOME.with(lock);
}

/// Whether Restore Last Capture has a card to bring back. Safe from any
/// thread.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn restorable() -> bool {
    RESTORABLE.load(Ordering::Acquire)
}

/// Whether the pointer is on a card, so its keys go to it. Safe from any
/// thread.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn hovered() -> bool {
    HOVERED.load(Ordering::Acquire)
}

/// The shot a card shows.
pub(crate) struct Shot {
    /// The screenshot or movie in the screenshots folder.
    pub(crate) path: PathBuf,
    pub(crate) image: rune::Image,
    /// Its thumbnail size in pixels (aspect ratio matches the full shot).
    pub(crate) size: [u32; 2],
    /// The full-resolution shot's pixel dimensions and pixels-per-point scale,
    /// so clicking a card opens the editor at its exact final layout without
    /// waiting for the full image to decode.
    pub(crate) full_size: Option<[u32; 2]>,
    pub(crate) scale: f32,
    pub(crate) recording: Option<Recording>,
}

/// What a recording's card adds to its first frame.
#[derive(Clone, Debug)]
pub(crate) struct Recording {
    pub(crate) duration_ms: u64,
    pub(crate) bytes: Option<u64>,
    pub(crate) has_audio: bool,
    /// The words said over it, for the editor.
    pub(crate) words: Vec<editor::clip::Word>,
}

/// Whether `a` and `b` name the same recording file.
fn same_recording(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// A delivery-owned guard keeps temporary URLs alive across asynchronous handoffs.
type Lease = std::sync::Arc<dyn Send + Sync>;

/// One card in the stack.
struct Entry {
    id: u64,
    shot: Shot,
    identity: Option<files::Identity>,
    lease: Option<Lease>,
    /// True only for a durable card whose lease holds private sources instead
    /// of the movie file: closing releases that lease and still allows Restore.
    restorable_lease: bool,
    /// Where it is on the display, heading for its slot: from where it was
    /// taken, or in past the display's edge.
    flight: Flight,
    /// Its first moments: held where it started until it has been drawn
    /// there, so its flight is seen from the start.
    launch: Launch,
    /// The view drew it.
    drawn: Cell<bool>,
    /// The shot as sharp as it was taken, while the card is still larger
    /// than its own picture; dropped once it lands.
    sharp: Option<rune::Image>,
    /// A recording's first frame, as sharp, kept for the editor to open on:
    /// a shot's editor reads its image at once, but a recording's takes a
    /// second to read its movie, and would show the thumbnail until then.
    poster: Option<rune::Image>,
    /// A short note on it and the animation seconds it appeared.
    note: Option<(String, f64)>,
    lent: Lent,
    /// Animation seconds it last began waiting untouched, for Labs ›
    /// Auto-close screenshot cards; none while it can't close itself.
    idle: Option<f64>,
}

impl Entry {
    /// The sharpest picture of it in memory, which the editor opens on.
    fn opens_on(&self) -> &rune::Image {
        self.sharp
            .as_ref()
            .or(self.poster.as_ref())
            .unwrap_or(&self.shot.image)
    }

    /// Whether the capture is durably saved, so dismissing the card keeps a
    /// file (a lease only holds private sources on a durable movie card).
    fn saved(&self) -> bool {
        self.lease.is_none() || self.restorable_lease
    }

    /// The folder this capture is kept in, for dismissal copy.
    fn saved_folder(&self, fallback: &str) -> String {
        self.shot
            .path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .map(crate::rune_ui::controls::folder_label)
            .unwrap_or_else(|| fallback.to_owned())
    }

    /// The dismiss button's tooltip: whether closing keeps a file, and where.
    fn dismiss_help(&self, fallback_folder: &str) -> String {
        if self.saved() {
            crate::desktop::i18n::tr_fill(
                "Dismiss · Kept in {}",
                &self.saved_folder(fallback_folder),
            )
        } else {
            crate::desktop::i18n::tr("Dismiss · Not saved").to_owned()
        }
    }
}

/// A card open in the editor: the editor draws its shot from where the
/// card is, and the card waits, unseen, in its slot for the shot to fly
/// back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Lent {
    #[default]
    No,
    /// Asked for; the card shows until the editor draws it.
    Lending,
    /// The editor draws it.
    Away,
}

/// A shot or recording just taken, for its card.
pub(crate) struct Taken {
    /// The screenshot or movie.
    pub(crate) path: PathBuf,
    /// Its picture, already small, `width` × `height` pixels.
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
    /// The same picture larger, for the card's first frames, when it was
    /// taken larger than the small one.
    pub(crate) sharp: Option<(u32, u32, Vec<u8>)>,
    /// The full-resolution picture dimensions in pixels, if larger than the
    /// card's thumbnail.
    pub(crate) full_size: Option<[u32; 2]>,
    /// Pixels per point of the full-resolution shot (e.g. 2.0 on Retina).
    pub(crate) scale: f32,
    /// The macOS display ID where it was taken, so the overlay pins there.
    pub(crate) display_id: Option<u32>,
    /// The display's size in points.
    pub(crate) screen: (f32, f32),
    /// Where on that display it was taken from, in points: the card starts
    /// there.
    pub(crate) capture: Option<[f32; 4]>,
}

/// What a key or the menu does to a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardKey {
    /// ⌘C: the file (and a shot's picture) on the clipboard.
    Copy,
    /// ⌘S: the file, already saved, shown in Finder.
    Reveal,
    /// ⌘E: the editor.
    Edit,
    /// Right-click: Open in Preview (macOS) or the default viewer.
    Preview,
    /// Recording only: open the movie in the default player.
    Play,
    Pin,
    /// ⌘W or Escape.
    Close,
    /// Return: the file is already saved, so this closes it. Only the
    /// macOS session tap sends it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Keep,
    /// The menu's Move to Trash.
    Trash,
}

#[derive(Default)]
pub(crate) struct Cards {
    /// Oldest first; the last is nearest the corner.
    cards: Vec<Entry>,
    layout: stack::Layout,
    /// The corner and stack order the cards were last seated for, so a live
    /// layout change reflows an open stack.
    seated: Option<(
        crate::app_settings::ScreenshotCorner,
        crate::app_settings::ScreenshotStackOrder,
    )>,
    /// Ask before moving a card's file to Trash, synced from the saved
    /// screenshot settings whenever the stack is positioned or reconciled.
    confirm_delete: bool,
    /// The folder screenshots save to, for the dismiss tooltip when a card's
    /// path has no parent.
    save_folder: String,
    /// Whether the one-time dismiss notice has shown, synced from the saved
    /// screenshot settings.
    dismiss_hint_shown: bool,
    #[cfg(target_os = "macos")]
    observer: Option<stack_host::DisplayObserver>,
    // The open editor can outlive an overflowed card.
    editor_leases: std::collections::HashMap<u64, Lease>,
    focused: Option<u64>,
    menu: Option<u64>,
    file_drag: Option<u64>,
    /// The file drag began on one of the card's buttons.
    action_drag: bool,
    deletion: Option<stack_delete::Deletion>,
    swipe: swipe::Swipe,
    /// The cards closed last, the newest last, at most [`RECENT`].
    closed: Vec<Entry>,
    /// The macOS display ID the stack is currently pinned to.
    display_id: Option<u32>,
    /// The display's size in points, where the cards rest in its corner.
    screen: (f32, f32),
    /// The card under the pointer.
    hovered: Option<u64>,
    /// The shutter's flash over the area just shot.
    flash: Option<shutter::Flash>,
    next: u64,
    /// Animation seconds the last card left; the overlay hides once it's
    /// gone.
    leaving: Option<f64>,
    now: f64,
    /// When the cards' flights last stepped.
    stepped: Option<f64>,
    /// Whether Reduce Motion is on, as the view last saw it.
    reduced: Cell<bool>,
    overlay: Option<OverlayHandle<Cards>>,
    #[cfg(test)]
    /// Stands in for the filesystem worker in tests: true leaves the deletion
    /// pending for `deleted`, false fails to start it.
    delete_with: Option<Box<dyn FnMut(u64) -> bool + Send>>,
    /// Stands in for the installed live-text overlay in tests, capturing
    /// first-dismiss notices without touching the settings on disk.
    #[cfg(test)]
    hint_notice_ready: bool,
    #[cfg(test)]
    hint_notices: Vec<String>,
}

impl Cards {
    /// `shots` showing at rest on a fixture display `screen` points large,
    /// the first oldest, with the pointer on the one `hovered` names.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn still(shots: Vec<Shot>, screen: (f32, f32), hovered: Option<usize>) -> Self {
        let mut cards = Self {
            screen,
            // Preserve the original right-aligned fixture coordinates.
            layout: stack::Layout {
                corner: crate::app_settings::ScreenshotCorner::BottomRight,
                order: crate::app_settings::ScreenshotStackOrder::NewestFirst,
                area: None,
            },
            ..Self::default()
        };
        for shot in shots {
            cards.push(shot, None, None);
        }
        cards.land();
        cards.hovered = hovered.and_then(|i| cards.cards.get(i)).map(|card| card.id);
        cards
    }

    /// One `shot` showing, as a still on the preview display.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn one(shot: Shot, hovered: bool) -> Self {
        Self::still(vec![shot], PREVIEW, hovered.then_some(0))
    }

    /// Adds `shot` nearest the corner, flying in from `capture`, where it
    /// was taken on the display, or else past the display's edge. The
    /// oldest cards that no longer fit on the display close.
    fn push(&mut self, shot: Shot, capture: Option<[f32; 4]>, sharp: Option<rune::Image>) -> u64 {
        let identity = files::Identity::read(&shot.path);
        self.insert(shot, capture, sharp, identity, None)
    }

    fn insert(
        &mut self,
        shot: Shot,
        capture: Option<[f32; 4]>,
        sharp: Option<rune::Image>,
        identity: Option<files::Identity>,
        lease: Option<Lease>,
    ) -> u64 {
        self.insert_with(shot, capture, sharp, identity, lease, false)
    }

    fn insert_with(
        &mut self,
        shot: Shot,
        capture: Option<[f32; 4]>,
        sharp: Option<rune::Image>,
        identity: Option<files::Identity>,
        lease: Option<Lease>,
        restorable_lease: bool,
    ) -> u64 {
        self.next += 1;
        let id = self.next;
        let poster = sharp.clone().filter(|_| shot.recording.is_some());
        self.cards.push(Entry {
            id,
            shot,
            identity,
            lease,
            restorable_lease,
            flight: Flight::at([0.0; 4], 1.0),
            launch: Launch::new(capture.is_some()),
            drawn: Cell::new(false),
            sharp,
            poster,
            note: None,
            lent: Lent::No,
            idle: None,
        });
        self.leaving = None;
        self.trim();
        if let Some((_, slot)) = self.slots().last().filter(|(at, _)| *at == id).copied() {
            let [x, y, w, h] = slot;
            let start = [x + self.offscreen(slot), y, w, h];
            let card = self.cards.last_mut().expect("newest slot");
            card.flight = match capture {
                Some(rect) => Flight::from_to(rect, 0., slot, 1.),
                None => Flight::from_to(start, 1., slot, 1.),
            };
        }
        self.publish_home();
        id
    }

    /// Every card in its slot at once, as a still shows them.
    fn land(&mut self) {
        let slots = self.slots();
        for (card, (_, slot)) in self.cards.iter_mut().zip(slots) {
            card.flight.jump(slot, 1.0);
            card.launch = Launch::Flying;
            card.sharp = None;
        }
    }

    /// Brings the card closed last back, nearest the corner, unless its
    /// file is gone; false when there's none.
    fn restore(&mut self) -> bool {
        while let Some(card) = self.closed.pop() {
            if card.identity.is_some() && files::Identity::read(&card.shot.path) == card.identity {
                self.insert(card.shot, None, None, card.identity, card.lease);
                self.restorable();
                return true;
            }
        }
        self.restorable();
        false
    }

    fn restorable(&self) {
        RESTORABLE.store(!self.closed.is_empty(), Ordering::Release);
    }

    /// Takes card `id` out of the stack, keeping it for Restore.
    fn retire(&mut self, id: u64) {
        if let Some(mut card) = self.remove(id) {
            card.note = None;
            card.sharp = None;
            card.poster = None;
            if card.lent != Lent::No
                && let Some(guard) = card.lease.take()
            {
                self.editor_leases.insert(id, guard);
                return;
            }
            card.lent = Lent::No;
            card.idle = None;
            // Restore is for durable files. A dismissed temporary card
            // must release its claim on the backing file. A durable card whose
            // lease only holds private sources is restorable once closed:
            // release that source lease now and restore the movie without it.
            if card.lease.is_some() && !card.restorable_lease {
                return;
            }
            card.lease = None;
            card.restorable_lease = false;
            self.closed.push(card);
            if self.closed.len() > RECENT {
                self.closed.remove(0);
            }
            self.restorable();
        }
    }

    fn get(&self, id: u64) -> Option<&Entry> {
        self.cards.iter().find(|card| card.id == id)
    }

    /// Takes card `id` out of the stack; the ones above it close the gap.
    fn remove(&mut self, id: u64) -> Option<Entry> {
        let at = self.cards.iter().position(|card| card.id == id)?;
        if self.hovered == Some(id) {
            self.hover(None);
        }
        with_home(|home| {
            if home.is_some_and(|(lent, _)| lent == id) {
                *home = None;
            }
        });
        if self.focused == Some(id) {
            self.focused = None;
        }
        self.swipe.clear_card(id);
        let card = self.cards.remove(at);
        self.publish_home();
        Some(card)
    }

    fn hover(&mut self, id: Option<u64>) {
        self.hovered = id;
        HOVERED.store(id.is_some(), Ordering::Release);
    }

    fn drag_began(&mut self, id: u64, tx: &mut Tx) {
        self.swipe.clear_card(id);
        self.file_drag = Some(id);
        tx.wake_after(Duration::ZERO);
    }

    fn drag_ended(&mut self, id: u64, tx: &mut Tx) {
        if self.file_drag == Some(id) {
            self.file_drag = None;
            tx.wake_after(Duration::ZERO);
        }
    }

    /// Shows the one-time notice when a saved card is first dismissed by
    /// hand, and remembers that it showed.
    fn dismiss_hint(&mut self, id: u64) -> Option<String> {
        if self.dismiss_hint_shown {
            return None;
        }
        #[cfg(not(test))]
        self.overlay.as_ref()?;
        #[cfg(test)]
        if self.overlay.is_none() && !self.hint_notice_ready {
            return None;
        }
        let card = self.get(id)?;
        if !card.saved() {
            return None;
        }
        let message = crate::desktop::i18n::tr_fill(
            "Saved in {} · also in History",
            &card.saved_folder(&self.save_folder),
        );
        self.dismiss_hint_shown = true;
        #[cfg(all(target_os = "macos", not(test)))]
        crate::rune_ui::capture_capsule::toolbar::remember("dismiss hint", |settings| {
            settings.dismiss_hint_shown = true;
        });
        Some(message)
    }

    /// Closes card `id`: it leaves, and the cards above it move down.
    /// Restore Last Capture can bring it back.
    fn close(&mut self, id: u64, tx: &mut Tx) {
        if self.get(id).is_some() && !self.busy(id) {
            if let Some(message) = self.dismiss_hint(id) {
                #[cfg(test)]
                self.hint_notices.push(message.clone());
                crate::rune_ui::live_text::show_notice(message, Duration::from_secs(2));
            }
            self.retire(id);
            tx.animated();
            tx.wake_after(Duration::ZERO);
        }
    }

    /// Only after the worker has moved the file to Trash.
    fn discard(&mut self, id: u64, tx: &mut Tx) {
        if self.remove(id).is_some() {
            tx.animated();
            tx.wake_after(Duration::ZERO);
        }
    }

    fn note(&mut self, id: u64, note: String, tx: &mut Tx) {
        let now = self.now;
        if let Some(card) = self.cards.iter_mut().find(|card| card.id == id) {
            card.note = Some((note, now));
            tx.animated();
            tx.wake_after(Duration::from_secs_f64(NOTE_S));
        }
    }

    /// What `key` does to card `id`.
    fn act(&mut self, id: u64, key: CardKey, tx: &mut Tx) {
        if self.deletion.is_some() || self.busy(id) {
            return;
        }
        let Some(card) = self.get(id).filter(|card| card.lent == Lent::No) else {
            return;
        };
        let path = card.shot.path.clone();
        let recording = card.shot.recording.is_some();
        match key {
            CardKey::Edit => self.open(id, tx),
            CardKey::Preview => files::open_in_preview(path),
            CardKey::Play if recording => files::open_in_player(path),
            CardKey::Play => {}
            CardKey::Close | CardKey::Keep => self.close(id, tx),
            CardKey::Copy => files::copy(
                path,
                recording,
                self.overlay.clone(),
                id,
                card.lease.clone(),
            ),
            CardKey::Reveal => files::reveal(&path),
            CardKey::Trash => self.ask_delete(id, tx),
            #[cfg(target_os = "macos")]
            CardKey::Pin if !recording => {
                crate::rune_ui::screenshot_pin::open(path);
            }
            CardKey::Pin => {}
        }
    }

    /// Opens card `id` in the editor, which flies its shot up from the
    /// card; the card waits, unseen, for it to fly back.
    fn open(&mut self, id: u64, tx: &mut Tx) {
        let Some(from) = self.lend_out(id) else {
            return;
        };
        let Some(card) = self.get(id) else {
            return;
        };
        let path = card.shot.path.clone();
        let preview = editor::CardPreview {
            image: card.opens_on().clone(),
            size: card.shot.full_size.unwrap_or(card.shot.size),
            scale: card.shot.scale.max(1.0),
            display_id: self.display_id,
            screen: [self.screen.0, self.screen.1],
        };
        match &card.shot.recording {
            Some(recording) => {
                editor::open_recording_from_card(
                    path,
                    recording.duration_ms,
                    recording.words.clone(),
                    preview,
                    from,
                    card.lease.clone(),
                );
            }
            None => editor::open_from_card(path, preview, from),
        }
        tx.wake_after(Duration::ZERO);
    }

    /// Updates the words on every recording card backed by `movie`.
    fn update_recording_words(&mut self, movie: &Path, words: Vec<editor::clip::Word>) -> bool {
        let mut changed = false;
        for card in self.cards.iter_mut().chain(self.closed.iter_mut()) {
            if let Some(recording) = &mut card.shot.recording
                && same_recording(&card.shot.path, movie)
            {
                recording.words = words.clone();
                changed = true;
            }
        }
        changed
    }

    /// Card `id` lent to the editor, still showing until the editor draws
    /// it: where it is now, for the editor's shot to start from.
    fn lend_out(&mut self, id: u64) -> Option<editor::From> {
        let reduced = self.reduced.get();
        let card = self
            .cards
            .iter_mut()
            .find(|card| card.id == id && card.lent == Lent::No)?;
        card.lent = Lent::Lending;
        let from = editor::From {
            card: id,
            rect: card.flight.rect(),
            reduced,
        };
        let target = card.flight.target();
        if self.focused == Some(id) {
            self.focused = None;
        }
        with_home(|home| *home = Some((id, target)));
        if self.hovered == Some(id) {
            self.hover(None);
        }
        self.swipe.clear_card(id);
        Some(from)
    }

    /// The editor draws card `id` now, or hands it back.
    fn lend(&mut self, id: u64, lent: Lent, tx: &mut Tx) {
        if lent == Lent::No {
            self.editor_leases.remove(&id);
        }
        if let Some(card) = self.cards.iter_mut().find(|card| card.id == id) {
            card.lent = lent;
            if lent == Lent::No {
                with_home(|home| {
                    if home.is_some_and(|(at, _)| at == id) {
                        *home = None;
                    }
                });
            }
            if self.reduced.get() {
                tx.animated();
            }
            tx.wake_after(Duration::ZERO);
        }
    }

    /// Where the card open in the editor rests now, for the editor.
    fn publish_home(&self) {
        with_home(|home| {
            if let Some((id, _)) = *home {
                *home = self
                    .cards
                    .iter()
                    .zip(self.slots())
                    .find(|(card, _)| card.id == id && card.lent != Lent::No)
                    .map(|(_, slot)| slot);
            }
        });
    }
}

/// The editor draws card `id`'s shot now, or hands it back to the stack.
/// Safe from any thread.
fn lend(id: u64, lent: Lent) {
    if let Some(cards) = CARDS.get() {
        cards.update(move |s, tx| s.lend(id, lent, tx));
    }
    #[cfg(test)]
    tests::LENT.with(|lent_now| lent_now.borrow_mut().push((id, lent)));
}

/// Card `id`, open in the editor, is closed as its ✕ would close it, then
/// handed back so a temporary file's claim is released (Labs › Close editor
/// after copy). Safe from any thread.
fn dismiss_lent(id: u64) {
    if let Some(cards) = CARDS.get() {
        cards.update(move |s, tx| {
            s.close(id, tx);
            s.lend(id, Lent::No, tx);
        });
    }
    #[cfg(test)]
    tests::DISMISSED.with(|dismissed| dismissed.borrow_mut().push(id));
}

/// Pushes late-arriving words to a matching recording card and the open editor.
#[allow(dead_code)]
pub(crate) fn update_recording_words(movie: &Path, words: Vec<editor::clip::Word>) {
    if let Some(cards) = CARDS.get() {
        let movie_for_cards = movie.to_path_buf();
        let words_for_cards = words.clone();
        cards.update(move |s, tx| {
            if s.update_recording_words(&movie_for_cards, words_for_cards) {
                tx.wake_after(Duration::ZERO);
            }
        });
    }
    editor::update_recording_words(movie, words);
}

/// Follows `capture.show_overlays_in_recordings` on the thumbnail cards overlay.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn show_in_recordings(shown: bool) {
    if let Some(cards) = CARDS.get() {
        cards.set_exclude_from_capture(!shown);
    }
}

/// Where card `id`, open in the editor, rests now; none once it's gone.
#[cfg(test)]
fn home(id: u64) -> Option<[f32; 4]> {
    with_home(|home| home.filter(|(at, _)| *at == id).map(|(_, rect)| rect))
}

/// Every card uses the same fixed size before the stack clamps it to the work area.
fn card_size(_shot: &Shot) -> (f32, f32) {
    CARD_MAX
}

fn poll(s: &mut Cards, now: f64, tx: &mut Tx) -> bool {
    step(
        s,
        now,
        tx,
        crate::labs::capture() && crate::app_settings::screenshot_settings().auto_close,
    )
}

/// One poll of the cards at `now`; `auto_close` is
/// `screenshot_settings().auto_close`, read each poll so turning it off keeps
/// every card.
fn step(s: &mut Cards, now: f64, tx: &mut Tx, auto_close: bool) -> bool {
    s.now = now;
    let dt = flight::tick(&mut s.stepped, now);
    let mut changed = false;
    let mut next: Option<f64> = None;
    let mut soonest = |at: f64| next = Some(next.map_or(at, |n: f64| n.min(at)));
    let reduced = s.reduced.get();
    let mut flying = false;
    if let Some(flash) = &mut s.flash {
        match flash.step(now, dt, reduced, s.cards.is_empty()) {
            shutter::Phase::Gone => {
                s.flash = None;
                changed = true;
            }
            shutter::Phase::Fading => {
                soonest(now);
                flying = true;
                changed = true;
            }
            shutter::Phase::Waiting(until) => soonest(until),
        }
    }
    match s.swipe.step(dt, reduced) {
        swipe::Step::Idle => {}
        swipe::Step::Moving => {
            soonest(now);
            flying = true;
            changed = true;
        }
        swipe::Step::Landed => {
            changed = true;
        }
    }
    let hovered = s.hovered;
    let deleting = s.deletion.map(|d| d.id);
    let swipe = &s.swipe;
    let mut expired = Vec::new();
    let slots = s.slots();
    for (card, (_, slot)) in s.cards.iter_mut().zip(slots) {
        // A card the editor draws holds still in its slot for the shot to
        // fly back to.
        if reduced || card.lent == Lent::Away {
            if !card.flight.resting() || card.flight.rect() != slot || card.flight.lift() < 1.0 {
                card.flight.jump(slot, 1.0);
                changed = true;
            }
            card.launch = Launch::Flying;
        } else if card.lent == Lent::No {
            let was_resting = card.flight.resting();
            // The stack's clock may already be running for a shutter or
            // an older card. The new flight starts with zero elapsed time.
            let elapsed = if card.launch == Launch::Flying {
                dt
            } else {
                0.
            };
            if let Some(look_again) = card.launch.step(card.drawn.get(), now) {
                // Still where it started, until it has been seen there.
                soonest(look_again);
            } else if card.flight.step(slot, 1.0, elapsed) {
                soonest(now);
                flying = true;
                changed = true;
            } else if !was_resting || card.flight.rect() != slot {
                // The landing frame snaps the flight to its slot and returns
                // false from Flight::step; mark changed so card::view rebuilds
                // with .hit(), hover, drag, and the Close button attached.
                changed = true;
            }
        }
        if card.flight.resting() && card.sharp.take().is_some() {
            changed = true;
        }
        if let Some((_, at)) = &card.note {
            if now - at >= NOTE_S {
                card.note = None;
                changed = true;
            } else {
                soonest(at + NOTE_S);
            }
        }
        // Only a card left alone counts down: resting in its slot, the
        // pointer off it, no note on it, and not open in the editor.
        let waiting = auto_close
            && card.lent == Lent::No
            && card.saved()
            && hovered != Some(card.id)
            && s.focused != Some(card.id)
            && deleting != Some(card.id)
            && s.menu != Some(card.id)
            && s.file_drag != Some(card.id)
            && !swipe.active(card.id)
            && swipe.offset(card.id).abs() == 0.0
            && card.note.is_none()
            && card.flight.resting();
        if waiting {
            let since = *card.idle.get_or_insert(now);
            if now - since >= AUTO_CLOSE_S {
                expired.push(card.id);
            } else {
                soonest(since + AUTO_CLOSE_S);
            }
        } else {
            card.idle = None;
        }
    }
    if !expired.is_empty() {
        // Each leaves as ✕ would close it, so Restore Last Capture can
        // bring it back.
        for id in expired {
            s.retire(id);
        }
        tx.animated();
        soonest(now);
        changed = true;
    }
    if s.cards.is_empty() && s.flash.is_none() {
        let at = *s.leaving.get_or_insert(now);
        if now - at >= LEAVE_S {
            s.leaving = None;
            if let Some(overlay) = &s.overlay {
                overlay.hide();
            }
            return true;
        }
        soonest(at + LEAVE_S);
    }
    // A flight that starts later starts from its first frame, not from
    // this one.
    if !flying {
        s.stepped = None;
    }
    s.publish_home();
    if let Some(at) = next {
        tx.wake_after(Duration::from_secs_f64((at - now).max(0.0)));
    }
    changed
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod source_lease_tests {
    use super::*;
    use std::sync::{Arc, Weak};

    fn durable_recording(name: &str) -> (Shot, files::Identity) {
        let folder =
            std::env::temp_dir().join(format!("hex-source-card-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("movie.mp4");
        std::fs::write(&path, b"movie").unwrap();
        let identity = files::Identity::read(&path).unwrap();
        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(1, 1, vec![255; 4]);
        (
            Shot {
                path,
                image,
                size: [1, 1],
                full_size: Some([1, 1]),
                scale: 1.0,
                recording: Some(Recording {
                    duration_ms: 100,
                    bytes: None,
                    has_audio: false,
                    words: Vec::new(),
                }),
            },
            identity,
        )
    }

    fn guard() -> (Lease, Weak<()>) {
        let concrete = Arc::new(());
        let weak = Arc::downgrade(&concrete);
        let lease: Lease = concrete;
        (lease, weak)
    }

    #[test]
    fn durable_source_lease_card_is_restorable_after_releasing_sources() {
        let (shot, identity) = durable_recording("restorable");
        let path = shot.path.clone();
        let mut cards = Cards {
            screen: (800.0, 600.0),
            ..Cards::default()
        };
        let (lease, weak) = guard();
        let id = cards.insert_with(shot, None, None, Some(identity), Some(lease), true);
        assert!(cards.get(id).unwrap().lease.is_some());

        cards.retire(id);
        assert!(cards.get(id).is_none());
        assert!(
            weak.upgrade().is_none(),
            "closing the durable card releases its source lease"
        );
        assert!(
            cards
                .closed
                .iter()
                .any(|card| card.id == id && card.lease.is_none())
        );
        assert!(cards.restore());
        let restored = cards.cards.last().unwrap();
        assert_eq!(restored.shot.path, path);
        assert!(restored.lease.is_none());
        assert!(!restored.restorable_lease);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn temporary_movie_lease_cards_are_still_not_restorable() {
        let (shot, identity) = durable_recording("temporary");
        let path = shot.path.clone();
        let mut cards = Cards {
            screen: (800.0, 600.0),
            ..Cards::default()
        };
        let (lease, weak) = guard();
        let id = cards.insert_with(shot, None, None, Some(identity), Some(lease), false);
        cards.retire(id);
        assert!(weak.upgrade().is_none());
        assert!(cards.closed.is_empty());
        assert!(!cards.restore());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
