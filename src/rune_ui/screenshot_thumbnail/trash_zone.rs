//! Drag-to-Trash target beside the screenshot card stack (Labs › Unified
//! capture): where it rests, how near the dragged card is to it, when it
//! has the card (the lock), and the frame the card's drag picture shrinks to
//! as it comes. All of it is geometry on the pointer, so the same answer
//! serves the overlay's poll, macOS's `NSDraggingDestination`
//! ([`super::trash_drop`]) and the tests. [`super::trash_motion`] springs
//! toward it and [`super::trash_view`] draws it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::flight::mix;
use super::{CARD_MAX, INSET};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface;

/// The zone at rest; [`rect`] widens it for a longer label.
pub(super) const WIDTH: f32 = 128.0;
pub(super) const HEIGHT: f32 = 104.0;
/// From the zone's edge to its label's.
pub(super) const PAD: f32 = 16.0;
/// The icon's size, its gap to the label, and the label's line: the bin's
/// middle sits [`MOUTH_RISE`] above the zone's.
pub(super) const ICON: f32 = 24.0;
pub(super) const ICON_GAP: f32 = 8.0;
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) const LABEL_LINE: f32 = 12.0;
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
const MOUTH_RISE: f32 = (ICON_GAP + LABEL_LINE) * 0.5;
/// Between the zone and the stack: room for its halo, clear of every card.
const CLEARANCE: f32 = 24.0;
/// From this far off the zone notices the card coming.
pub(super) const APPROACH: f32 = 240.0;
/// Round the zone, where the card's drag picture shrinks as it closes in
/// (and where macOS reports the drag to the overlay).
pub(super) const FIELD: f32 = 48.0;
/// The zone takes the card this far outside its edge, and keeps it until
/// it's this far out, so the lock never flickers along the edge.
const LOCK_IN: f32 = 6.0;
const LOCK_OUT: f32 = 20.0;
/// How small the drag picture gets over the zone, so the zone shows round
/// it.
pub(super) const PROXY_SCALE: f32 = 0.36;
/// How far a locked picture leaves the pointer for the zone's middle.
const MAGNET: f32 = 0.5;

/// What the dragged card's place asks of the zone and of its drag picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pull {
    /// 0 far off, 1 at the zone.
    pub(super) near: f32,
    /// The zone has it: a release here trashes it.
    pub(super) locked: bool,
    /// Where the drag picture shows, on the display.
    pub(super) frame: [f32; 4],
    /// Whether the picture is any smaller than the card.
    pub(super) shrunk: bool,
    /// Where the pointer is.
    pub(super) pointer: [f32; 2],
}

/// The card being dragged and what's known of its drag.
#[derive(Clone, Debug, PartialEq)]
struct Target {
    id: u64,
    path: PathBuf,
    zone: [f32; 4],
    /// The card where it was picked up.
    card: [f32; 4],
    /// From the pointer to the card's middle when it was picked up.
    grab: Option<[f32; 2]>,
    pull: Option<Pull>,
}

#[cfg(not(test))]
static STATE: Mutex<Option<Target>> = Mutex::new(None);
#[cfg(test)]
thread_local! {
    static STATE: Mutex<Option<Target>> = const { Mutex::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut Option<Target>) -> R) -> R {
    let lock = |state: &Mutex<_>| f(&mut state.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(not(test))]
    return lock(&STATE);
    #[cfg(test)]
    return STATE.with(lock);
}

/// The Trash zone's `[x, y, w, h]` rectangle on `screen`, left of the card
/// stack column and aligned to the display's bottom inset.
pub(super) fn rect(screen: (f32, f32)) -> [f32; 4] {
    let (sw, sh) = screen;
    let label = surface::measure(tr("Move to Trash"), surface::small());
    let w = (label + 2.0 * PAD).ceil().max(WIDTH);
    let x = (sw - INSET - CARD_MAX.0 - CLEARANCE - w).max(INSET);
    let y = (sh - INSET - HEIGHT).max(INSET);
    [x, y, w, HEIGHT]
}

/// `zone` grown by [`FIELD`] and kept on `screen`: the overlay's hit region
/// while a card drags.
pub(super) fn field([x, y, w, h]: [f32; 4], screen: (f32, f32)) -> [f32; 4] {
    let (l, t) = ((x - FIELD).max(0.0), (y - FIELD).max(0.0));
    let (r, b) = ((x + w + FIELD).min(screen.0), (y + h + FIELD).min(screen.1));
    [l, t, (r - l).max(0.0), (b - t).max(0.0)]
}

pub(super) fn center([x, y, w, h]: [f32; 4]) -> [f32; 2] {
    [x + w * 0.5, y + h * 0.5]
}

/// The bin's middle, where a swallowed card ends: the zone's icon, above
/// its label.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn mouth(zone: [f32; 4]) -> [f32; 2] {
    let [x, y] = center(zone);
    [x, y - MOUTH_RISE]
}

/// How far `point` is outside `rect`: 0 on it.
fn distance([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> f32 {
    let dx = (x - px).max(px - (x + w)).max(0.0);
    let dy = (y - py).max(py - (y + h)).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What a pointer at `pointer` asks, dragging `card` by `grab` (from the
/// pointer to its middle) toward `zone`; `held` is whether the zone had it
/// already.
pub(super) fn pull_at(
    zone: [f32; 4],
    card: [f32; 4],
    grab: [f32; 2],
    pointer: [f32; 2],
    held: bool,
) -> Pull {
    let away = distance(zone, pointer);
    let locked = away <= if held { LOCK_OUT } else { LOCK_IN };
    // The picture shrinks about the pointer over the field, so the way in
    // and the way back out are the same picture at the same place.
    let closing = smooth(1.0 - away / FIELD);
    let scale = mix(1.0, PROXY_SCALE, closing);
    let (w, h) = (card[2] * scale, card[3] * scale);
    let mut middle = [pointer[0] + grab[0] * scale, pointer[1] + grab[1] * scale];
    if locked {
        let [zx, zy] = center(zone);
        middle = [mix(middle[0], zx, MAGNET), mix(middle[1], zy, MAGNET)];
    }
    Pull {
        near: smooth(1.0 - away / APPROACH),
        locked,
        frame: [middle[0] - w * 0.5, middle[1] - h * 0.5, w, h],
        shrunk: closing > 0.001,
        pointer,
    }
}

/// Publishes the dragged card `id`, its file, the zone, and where the card
/// was picked up, forgetting any drag before it.
pub(super) fn publish(id: u64, path: PathBuf, zone: [f32; 4], card: [f32; 4]) {
    with_state(|state| {
        *state = Some(Target {
            id,
            path,
            zone,
            card,
            grab: None,
            pull: None,
        });
    });
}

/// Forgets the dragged card.
pub(super) fn clear() {
    with_state(|state| *state = None);
}

impl Target {
    fn track(&mut self, pointer: [f32; 2]) -> Pull {
        let [cx, cy] = center(self.card);
        // The first reading is where it was picked up, on the card.
        let grab = *self.grab.get_or_insert([
            (cx - pointer[0]).clamp(-self.card[2] * 0.5, self.card[2] * 0.5),
            (cy - pointer[1]).clamp(-self.card[3] * 0.5, self.card[3] * 0.5),
        ]);
        let held = self.pull.is_some_and(|pull| pull.locked);
        let pull = pull_at(self.zone, self.card, grab, pointer, held);
        self.pull = Some(pull);
        pull
    }
}

/// The pointer is at `pointer` while a card drags: what that asks, or none
/// with no card dragging.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn track(pointer: [f32; 2]) -> Option<Pull> {
    with_state(|state| state.as_mut().map(|target| target.track(pointer)))
}

/// [`track`] for a drag macOS reports carrying `path`: none unless it's the
/// dragged card's own file.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn track_file(pointer: [f32; 2], path: &Path) -> Option<Pull> {
    with_state(|state| {
        state
            .as_mut()
            .filter(|target| target.path == path)
            .map(|target| target.track(pointer))
    })
}

/// What the drag last asked.
pub(super) fn pull() -> Option<Pull> {
    with_state(|state| state.as_ref().and_then(|target| target.pull))
}

/// A drag carrying `path` was let go at `pointer`: the dragged card and
/// where its picture was, taken once, when the zone has it.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn take(pointer: [f32; 2], path: &Path) -> Option<(u64, [f32; 4])> {
    with_state(|state| {
        let target = state.as_mut().filter(|target| target.path == path)?;
        let pull = target.track(pointer);
        if !pull.locked {
            return None;
        }
        state.take().map(|target| (target.id, pull.frame))
    })
}
