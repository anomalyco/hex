//! The shots and recordings just taken, as cards stacked in the
//! bottom-right corner of the display under the pointer, as CleanShot's
//! Quick Access Overlay shows them: the newest nearest the corner, the older
//! ones above it. Each stays until it's closed, or with Labs › Auto-close
//! screenshot cards on, until it has sat [`AUTO_CLOSE_S`] untouched. A click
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
#[cfg(target_os = "macos")]
mod trash_drop;
mod trash_motion;
mod trash_view;
mod trash_zone;

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use rune::{OverlayHandle, OverlaySpec, ScreenEdge, Spring, Tx};

use self::flight::Flight;
use self::shutter::Launch;

/// The overlay, before a shot gives it its display's size: a laptop's.
pub(crate) const NOMINAL: (f32, f32) = (1440.0, 900.0);
/// The display a fixture card rests on, small enough to read in a golden.
const PREVIEW: (f32, f32) = (400.0, 300.0);
const CARD_MAX: (f32, f32) = (240.0, 168.0);
/// The corner the card's own corner follows. macOS gives no display's
/// corner radius (and a MacBook's bottom corners are square glass), so this
/// is a design constant: the card's corner is concentric with it.
const SCREEN_RADIUS: f32 = 30.0;
/// From the display's edges to the cards'.
const INSET: f32 = 16.0;
/// Between stacked cards.
const GAP: f32 = 12.0;
/// Concentric with [`SCREEN_RADIUS`], and so the capture capsule's shell.
const RADIUS: f32 = SCREEN_RADIUS - INSET;
/// ✕ sits inside the card's corner, its corner concentric with the card's.
const CLOSE_INSET: f32 = 6.0;
const CLOSE_RADIUS: f32 = RADIUS - CLOSE_INSET;
const FADE: Spring = Spring::new(0.15, 0.0);
/// Out past the display's edge: short, critically damped, no bounce.
const LEAVE: Spring = Spring::new(0.18, 0.0);
const REDUCED: Spring =
    super::capture_capsule::tuning::spring(crate::rune_hud::spring::REDUCED_FADE);
/// How far it leans back as it leaves, about its bottom-right corner.
const TRAVEL_SCALE: f32 = 0.94;
/// How long leaving takes, before the empty overlay hides.
const LEAVE_S: f64 = 0.26;
/// How long a note such as "Copied" shows on its card.
const NOTE_S: f64 = 1.6;
/// How long a resting card waits, with the pointer off it, no note on it and
/// not open in the editor, before it closes itself while Labs › Auto-close
/// screenshot cards is on: about as long as macOS's own floating thumbnail.
const AUTO_CLOSE_S: f64 = 5.0;
/// The recording pill's height, inside the card's bottom-left corner.
const PILL_H: f32 = 24.0;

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
    /// The PNG, or a recording's movie, both in the screenshots folder.
    pub(crate) path: PathBuf,
    pub(crate) image: rune::Image,
    /// Its thumbnail size in pixels (aspect ratio matches the full shot).
    pub(crate) size: [u32; 2],
    /// The full-resolution shot's pixel dimensions and pixels-per-point scale,
    /// so clicking a card opens the editor at its exact final layout without
    /// waiting for disk PNG decode.
    pub(crate) full_size: Option<[u32; 2]>,
    pub(crate) scale: f32,
    pub(crate) recording: Option<Recording>,
}

/// What a recording's card adds to its first frame.
#[derive(Clone, Debug)]
pub(crate) struct Recording {
    pub(crate) duration_ms: u64,
    /// The words said over it, for the editor.
    pub(crate) words: Vec<editor::clip::Word>,
}

/// One card in the stack.
struct Entry {
    id: u64,
    shot: Shot,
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
    /// a shot's editor reads its PNG at once, but a recording's takes a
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
    /// The PNG, or a recording's movie.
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
    /// The cards closed last, the newest last, at most [`RECENT`].
    closed: Vec<Entry>,
    /// The macOS display ID the stack is currently pinned to.
    display_id: Option<u32>,
    /// The display's size in points, where the cards rest in its corner.
    screen: (f32, f32),
    /// The card under the pointer.
    hovered: Option<u64>,
    /// The card being dragged out while Labs › Unified capture is on.
    dragging: Option<u64>,
    /// The Trash zone's motion while a card drags, and as it takes one.
    trash: trash_motion::Trash,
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
}

impl Cards {
    /// `shots` showing at rest on a fixture display `screen` points large,
    /// the first oldest, with the pointer on the one `hovered` names.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn still(shots: Vec<Shot>, screen: (f32, f32), hovered: Option<usize>) -> Self {
        let mut cards = Self {
            screen,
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
        self.next += 1;
        let id = self.next;
        let poster = sharp.clone().filter(|_| shot.recording.is_some());
        self.cards.push(Entry {
            id,
            shot,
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
        let room = self.screen.1 - 2.0 * INSET;
        while self.cards.len() > 1 && self.stack_height() > room {
            let oldest = self.cards[0].id;
            self.retire(oldest);
        }
        if let Some((_, slot)) = self.slots().into_iter().find(|(at, _)| *at == id)
            && let Some(card) = self.cards.iter_mut().find(|card| card.id == id)
        {
            let [x, y, w, h] = slot;
            card.flight = match capture {
                // As the shot itself, flat on the display it was part of.
                Some(rect) => Flight::from_to(rect, 0.0, slot, 1.0),
                None => Flight::from_to([x + w + INSET, y, w, h], 1.0, slot, 1.0),
            };
        }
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
            if card.shot.path.exists() {
                self.push(card.shot, None, None);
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
            card.lent = Lent::No;
            card.idle = None;
            self.closed.push(card);
            if self.closed.len() > RECENT {
                self.closed.remove(0);
            }
            self.restorable();
        }
    }

    /// The stack's height, cards and gaps.
    fn stack_height(&self) -> f32 {
        let heights: f32 = self.cards.iter().map(|card| card_size(&card.shot).1).sum();
        heights + GAP * self.cards.len().saturating_sub(1) as f32
    }

    /// Each card's id and rectangle on the display, oldest first: the newest
    /// in the corner, each older one above the one after it.
    fn slots(&self) -> Vec<(u64, [f32; 4])> {
        let (sw, sh) = self.screen;
        let mut bottom = sh - INSET;
        let mut slots: Vec<(u64, [f32; 4])> = self
            .cards
            .iter()
            .rev()
            .map(|card| {
                let (w, h) = card_size(&card.shot);
                let y = bottom - h;
                bottom = y - GAP;
                (card.id, [sw - INSET - w, y, w, h])
            })
            .collect();
        slots.reverse();
        slots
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
        if self.dragging == Some(id) {
            self.dragging = None;
            trash_zone::clear();
        }
        with_home(|home| {
            if home.is_some_and(|(lent, _)| lent == id) {
                *home = None;
            }
        });
        Some(self.cards.remove(at))
    }

    /// The stack follows the newest shot to its display, `screen` points
    /// large, anchoring resting cards in the new corner and updating Trash.
    fn move_to(&mut self, screen: (f32, f32)) {
        if self.screen != screen {
            self.screen = screen;
            let slots = self.slots();
            for (card, (_, slot)) in self.cards.iter_mut().zip(slots) {
                if card.flight.resting() {
                    card.flight.jump(slot, 1.0);
                }
            }
            self.republish_trash();
        }
    }

    fn hover(&mut self, id: Option<u64>) {
        self.hovered = id;
        HOVERED.store(id.is_some(), Ordering::Release);
    }

    /// Closes card `id`: it leaves, and the cards above it move down.
    /// Restore Last Capture can bring it back.
    fn close(&mut self, id: u64, tx: &mut Tx) {
        if self.get(id).is_some() {
            self.retire(id);
            tx.animated();
            tx.wake_after(Duration::ZERO);
        }
    }

    /// Takes card `id` away for good, its file going to the Trash.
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
        let Some(card) = self.get(id).filter(|card| card.lent == Lent::No) else {
            return;
        };
        let path = card.shot.path.clone();
        let recording = card.shot.recording.is_some();
        match key {
            CardKey::Edit => self.open(id, tx),
            CardKey::Preview => files::open_in_preview(path),
            CardKey::Close | CardKey::Keep => self.close(id, tx),
            CardKey::Copy => files::copy(path, recording, self.overlay.clone(), id),
            CardKey::Reveal => files::reveal(&path),
            CardKey::Trash => {
                self.discard(id, tx);
                files::trash(path);
            }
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
                );
            }
            None => editor::open_from_card(path, preview, from),
        }
        tx.wake_after(Duration::ZERO);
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
        with_home(|home| *home = Some((id, target)));
        if self.hovered == Some(id) {
            self.hover(None);
        }
        Some(from)
    }

    /// The editor draws card `id` now, or hands it back.
    fn lend(&mut self, id: u64, lent: Lent, tx: &mut Tx) {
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

/// Follows `capture.show_overlays_in_recordings` on the thumbnail cards overlay.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn show_in_recordings(shown: bool) {
    if let Some(cards) = CARDS.get() {
        cards.set_exclude_from_capture(!shown);
    }
}

/// Where card `id`, open in the editor, rests now; none once it's gone.
fn home(id: u64) -> Option<[f32; 4]> {
    with_home(|home| home.filter(|(at, _)| *at == id).map(|(_, rect)| rect))
}

/// A card's size: its shot fitted into [`CARD_MAX`].
fn card_size(shot: &Shot) -> (f32, f32) {
    let [w, h] = shot.size;
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let fit = (CARD_MAX.0 / w).min(CARD_MAX.1 / h);
    ((w * fit).round().max(48.0), (h * fit).round().max(32.0))
}

fn poll(s: &mut Cards, now: f64, tx: &mut Tx) -> bool {
    step(s, now, tx, crate::labs::screenshot_auto_close())
}

/// One poll of the cards at `now`; `auto_close` is Labs › Auto-close
/// screenshot cards, read each poll so turning it off keeps every card.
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
    let (trash_changed, trash_wake) = s.step_trash(now, dt, reduced);
    if trash_changed {
        changed = true;
    }
    if let Some(wake) = trash_wake {
        soonest(wake);
        if wake <= now {
            flying = true;
        }
    }
    let hovered = s.hovered;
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
            if let Some(look_again) = card.launch.step(card.drawn.get(), now) {
                // Still where it started, until it has been seen there.
                soonest(look_again);
            } else if card.flight.step(slot, 1.0, dt) {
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
            && hovered != Some(card.id)
            && s.dragging != Some(card.id)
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
    if s.cards.is_empty() && s.flash.is_none() && !s.trash.swallowing() {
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

/// The cards' overlay, as the screenshot thread holds it.
#[derive(Clone)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct Thumbnail {
    overlay: OverlayHandle<Cards>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Thumbnail {
    /// Adds the overlay, hidden, made the first time it shows.
    pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) -> Self {
        let spec = OverlaySpec::new("Hex screenshot", NOMINAL, card::view)
            .edge(ScreenEdge::Bottom)
            .margin(0.0)
            .align(rune::Align::End)
            .inset(0.0)
            .interactive(true)
            .options(rune::OverlayOptions {
                display: rune::DisplayTarget::UnderPointer,
                exclude_from_capture: !crate::capture_host::own_windows_recorded(),
                input: rune::OverlayInput::Regions,
                ..Default::default()
            })
            .frame_latency(1)
            .release_gpu_when_hidden()
            .poll(poll)
            .on_created(|created| {
                #[cfg(target_os = "macos")]
                trash_drop::attach(created.window_number);
                #[cfg(not(target_os = "macos"))]
                let _ = created;
            });
        let overlay = app.overlay(spec, Cards::default());
        let handle = overlay.clone();
        overlay.update(move |s, _| s.overlay = Some(handle));
        let _ = CARDS.set(overlay.clone());
        Self { overlay }
    }

    /// Shows the shot `taken` nearest the corner of its display, above any
    /// before it, flying in from where it was taken. Safe from any thread;
    /// waits for the decode.
    pub(crate) fn show(&self, taken: Taken) {
        self.present(taken, None);
    }

    /// Shows the recording `taken`, from its first frame, as [`Self::show`]
    /// does a shot. Nothing talks over it: it already has its words.
    pub(crate) fn show_recording(&self, taken: Taken, recording: Recording) {
        self.present(taken, Some(recording));
    }

    /// Brings back the card closed last, nearest the corner of the display
    /// the cards were last on. Safe from any thread.
    pub(crate) fn restore(&self) {
        let handle = self.overlay.clone();
        self.overlay.update(move |s, tx| {
            if s.restore() {
                handle.show();
                tx.animated();
                tx.wake_after(Duration::ZERO);
            }
        });
    }

    /// What `key` does to the card under the pointer, if any. Safe from
    /// any thread.
    pub(crate) fn key(&self, key: CardKey) {
        self.overlay.update(move |s, tx| {
            if let Some(id) = s.hovered {
                s.act(id, key, tx);
            }
        });
    }

    /// The shutter: a flash over `rect` of the display `display_id` (`screen`
    /// points large), just shot. Skipped under Reduce Motion so an empty
    /// overlay window is never shown. Safe from any thread.
    pub(crate) fn flash(&self, display_id: Option<u32>, screen: (f32, f32), rect: [f32; 4]) {
        let handle = self.overlay.clone();
        self.overlay.update(move |s, tx| {
            if s.reduced.get() || system_reduced_motion() {
                return;
            }
            s.leaving = None;
            s.display_id = display_id;
            s.move_to(screen);
            s.flash = Some(shutter::Flash::over(rect, screen));
            pin_display(&handle, display_id);
            handle.resize(screen);
            handle.show();
            tx.animated();
            tx.wake_after(Duration::ZERO);
        });
    }

    /// Dismisses an in-flight shutter flash when encoding or saving its shot
    /// fails, hiding the overlay immediately if no cards are showing.
    pub(crate) fn cancel_flash(&self) {
        let handle = self.overlay.clone();
        self.overlay.update(move |s, tx| {
            if s.flash.take().is_some() {
                if s.cards.is_empty() && !s.trash.swallowing() {
                    s.leaving = None;
                    handle.hide();
                } else {
                    tx.wake_after(Duration::ZERO);
                }
            }
        });
    }

    fn present(&self, taken: Taken, recording: Option<Recording>) {
        let Taken {
            path,
            width,
            height,
            rgba,
            sharp,
            full_size,
            scale,
            display_id,
            screen,
            capture,
        } = taken;
        let images = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let image = images.rgba(width, height, rgba);
        let sharp = sharp.map(|(w, h, rgba)| images.rgba(w, h, rgba));
        if image.wait().is_err() {
            return;
        }
        let sharp = sharp.filter(|sharp| sharp.wait().is_ok());
        let handle = self.overlay.clone();
        self.overlay.update(move |s, tx| {
            s.display_id = display_id;
            s.move_to(screen);
            let shot = Shot {
                path,
                image,
                size: [width, height],
                full_size,
                scale: scale.max(1.0),
                recording,
            };
            s.push(shot, capture, sharp);
            pin_display(&handle, display_id);
            handle.resize(screen);
            handle.show();
            tx.animated();
            tx.wake_after(Duration::ZERO);
        });
    }
}

fn pin_display(overlay: &OverlayHandle<Cards>, display_id: Option<u32>) {
    #[cfg(target_os = "macos")]
    let target = display_id.map_or(rune::DisplayTarget::UnderPointer, |id| {
        rune::DisplayTarget::Native(rune::NativeDisplayId::MacOS(id))
    });
    #[cfg(not(target_os = "macos"))]
    let target = {
        let _ = display_id;
        rune::DisplayTarget::UnderPointer
    };
    overlay.set_display(target);
}

#[cfg(target_os = "macos")]
fn system_reduced_motion() -> bool {
    unsafe {
        use objc2::{class, msg_send};
        let workspace: *mut objc2::runtime::AnyObject =
            msg_send![class!(NSWorkspace), sharedWorkspace];
        let reduced: objc2::runtime::Bool =
            msg_send![workspace, accessibilityDisplayShouldReduceMotion];
        reduced.as_bool()
    }
}

#[cfg(not(target_os = "macos"))]
fn system_reduced_motion() -> bool {
    false
}

#[cfg(test)]
mod tests;
