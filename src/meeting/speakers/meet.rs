//! Google Meet calls, as the installed Google Meet app shows them on Windows
//! (Labs › Google Meet speaker names).
//!
//! The app is Chrome showing `meet.google.com` in a window of its own, so
//! its call is a web page, and what UI Automation says of the page is the
//! page's own markup. Meet gives its elements no DOM ids, only class names
//! its build obfuscates, so everything here is read from those classes and
//! the page's shape:
//!
//! - Each remote person's tile is a group with the class [`TILE`], and
//!   [`REMOTE`] on it. The user's own tile is a group with [`OWN_TILE`] (or a
//!   tile with [`LOCAL`] on it), drawn in the corner in [`SELF_VIEW`].
//! - A tile's name is the text below its [`NAME`] group.
//! - While someone speaks, their tile or a group inside it carries
//!   [`SPEAKING`], and loses it soon after they stop.
//!
//! Meet shows nobody's account id, so a person is the name their tile shows:
//! two remote people with the same name are one person here. The user's own
//! tile is told by its place on the page, never its name, so a remote person
//! who shares the user's name stays someone else. A tile that is neither
//! plainly remote nor plainly the user's is no one, and a mark on it leaves
//! the floor nobody's: a Meet build that changes its classes names nobody
//! rather than the wrong person.
//!
//! The names go no further than an [`AppParticipantId`] and a cleaned
//! [`SpeakerName`]: neither is logged.

use super::SpeakerName;
use super::adapter::{AppParticipantId, Observation, ObservedParticipant};
use super::evidence::Untrusted;
use crate::accessibility::tree::{Node, Snapshot};

/// Google Meet, by the site key meeting detection gives its calls.
pub const SITE: &str = "meet.google.com";

/// Reads a call from the Google Meet app's windows.
pub const ADAPTER: fn(&Snapshot) -> Observation = observe;

/// The class of one person's tile on the call stage.
const TILE: &str = "dkjMxf";
/// The class of the user's own tile in the corner of the stage.
const OWN_TILE: &str = "Gt2yUd";
/// The class of the corner the user's own tile is drawn in.
const SELF_VIEW: &str = "aGWPv";
/// The class a remote person's tile, and the parts inside it, carry.
const REMOTE: &str = "iPFm3e";
/// The class the user's own tile, and the parts inside it, carry.
const LOCAL: &str = "eQJ1qd";
/// The class of the part of a tile that holds the person's name.
const NAME: &str = "XEazBc";
/// The class a tile, or a part inside it, carries while its person speaks.
const SPEAKING: &str = "kssMZb";
/// What the user's own tile is known by. Not text Meet could show for a
/// name: no display name holds a NUL.
const OWN_ID: &str = "\u{0}self";

/// Whether a Chrome window, by its title, is the Google Meet app's own
/// window rather than a browser window with Meet in a tab. The app's window
/// is titled with the app's name alone, in a call or not; a browser window
/// adds the browser's name ("Google Meet - Google Chrome"), and is never
/// read.
#[cfg_attr(
    not(any(test, target_os = "windows")),
    expect(dead_code, reason = "only a Windows look finds the Google Meet app")
)]
pub(super) fn is_app_window(title: &str) -> bool {
    title.trim() == "Google Meet"
}

/// One call is one window with tiles in it. Two such windows are two views
/// that may not agree, and neither is believed.
fn observe(snapshot: &Snapshot) -> Observation {
    let mut calls = snapshot
        .windows
        .iter()
        .map(tiles)
        .filter(|tiles| !tiles.is_empty());
    let Some(tiles) = calls.next() else {
        return Observation::NoCallWindow;
    };
    if calls.next().is_some() {
        return Observation::Untrusted(Untrusted::TwoWindows);
    }
    call(&tiles)
}

/// A tile, and whether the page puts it in the user's own corner.
struct Tile<'a> {
    node: &'a Node,
    in_self_view: bool,
}

/// Who the tiles of one window show, and who they mark as speaking.
///
/// The user's microphone is its own track, so the user speaking beside one
/// remote speaker leaves that remote speaker the floor, while
/// `local_speaking` keeps the user's own mark for calibration. With two
/// remote people marked at once, or a mark on a tile that is no one, the
/// floor is nobody's.
fn call(tiles: &[Tile<'_>]) -> Observation {
    let mut roster: Vec<ObservedParticipant> = Vec::new();
    let mut remote_speakers: Vec<AppParticipantId> = Vec::new();
    let mut local_speaking = false;
    let mut unknown_speaker = false;
    for tile in tiles {
        let marked = below(tile.node).any(|node| has_class(node, SPEAKING));
        let name = name(tile.node);
        let Some((id, is_local)) = person(tile, name.as_ref()) else {
            unknown_speaker |= marked;
            continue;
        };
        if marked {
            if is_local {
                local_speaking = true;
            } else if !remote_speakers.contains(&id) {
                remote_speakers.push(id.clone());
            }
        }
        match roster.iter_mut().find(|known| known.id == id) {
            Some(known) if known.name.is_none() => known.name = name,
            Some(_) => {}
            None => roster.push(ObservedParticipant { id, name, is_local }),
        }
    }
    let local = roster.iter().find(|person| person.is_local);
    let floor = if unknown_speaker {
        None
    } else {
        match remote_speakers.as_slice() {
            [only] => Some(only.clone()),
            [] if local_speaking => local.map(|person| person.id.clone()),
            _ => None,
        }
    };
    Observation::Active {
        roster,
        floor,
        local_speaking,
    }
}

/// Whose tile this is, and whether it is the user's own: the user's by the
/// tile's place, anyone else by the name it shows. Nobody for a tile whose
/// classes say both or neither, or a remote tile with no name.
fn person(tile: &Tile<'_>, name: Option<&SpeakerName>) -> Option<(AppParticipantId, bool)> {
    let local = tile.in_self_view || has_class(tile.node, OWN_TILE) || has_class(tile.node, LOCAL);
    let remote = has_class(tile.node, REMOTE);
    match (local, remote) {
        (true, false) => Some((AppParticipantId::parse(OWN_ID)?, true)),
        (false, true) => Some((AppParticipantId::parse(name?.as_str())?, false)),
        _ => None,
    }
}

/// What a tile calls its person: the first text in its name part.
fn name(tile: &Node) -> Option<SpeakerName> {
    below(tile)
        .filter(|node| has_class(node, NAME))
        .flat_map(below)
        .find_map(|node| {
            let text =
                (node.role.as_deref() == Some("AXStaticText")).then_some(node.value.as_deref());
            text.flatten().and_then(SpeakerName::parse)
        })
}

/// The tiles in one window, in the order the page has them. A tile is not
/// looked into for more tiles.
fn tiles(window: &Node) -> Vec<Tile<'_>> {
    let mut found = Vec::new();
    let mut stack = vec![(window, false)];
    while let Some((node, in_self_view)) = stack.pop() {
        let in_self_view = in_self_view || has_class(node, SELF_VIEW);
        if has_class(node, TILE) || has_class(node, OWN_TILE) {
            found.push(Tile { node, in_self_view });
        } else {
            stack.extend(
                node.children
                    .iter()
                    .rev()
                    .map(|child| (child, in_self_view)),
            );
        }
    }
    found
}

/// `node` and everything below it, in the order the page has them.
fn below(node: &Node) -> impl Iterator<Item = &Node> {
    let mut stack = vec![node];
    std::iter::from_fn(move || {
        let node = stack.pop()?;
        stack.extend(node.children.iter().rev());
        Some(node)
    })
}

fn has_class(node: &Node, class: &str) -> bool {
    node.dom_classes.iter().any(|own| own == class)
}

#[cfg(test)]
mod tests;
