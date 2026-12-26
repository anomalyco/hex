//! Find a setting or lab in this window. Every result is a destination, never
//! an action. One index ([`catalog`]) and one ranking ([`rank`]) serve the
//! ⌘K popover and, while Labs › New settings window is on, the sidebar's
//! own field ([`sidebar`]).
use super::*;

use rune::KeyEvent;
use rune_kit::{TextInput, popover};
use std::borrow::Cow;
use std::cell::Cell;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Find {
    pub(super) open: bool,
    pub(super) clear_layer: Cell<bool>,
    field: TextEdit,
    highlight: controls::Highlight,
    entries: Vec<Entry>,
    /// The sidebar's field and its results (Labs › New settings window).
    pub(super) sidebar: sidebar::SidebarFind,
    /// The row a result opened, shaded until [`LANDING`] has passed.
    landing: Option<(&'static str, Instant)>,
    /// A result could not open because typing elsewhere wasn't saved yet.
    blocked: bool,
}

/// How long the row a result opens stays shaded before it fades.
const LANDING: Duration = Duration::from_millis(1800);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Link {
    Setting(Pane, &'static str), // pane and stable row key
    Pane(Pane),
    Lab(labs::Lab),
}

/// One thing search finds: public UI copy and where it leads, never a
/// setting's current value or anything a person typed.
#[derive(Clone)]
struct Entry {
    link: Link,
    title: &'static str,
    /// The title's English source, matched in every interface language.
    english: &'static str,
    /// English words people may search for instead, former titles included.
    keywords: &'static str,
    about: Cow<'static, str>,
    /// The heading the row sits under, when it has one.
    section: Option<&'static str>,
    /// Set while the feature the row belongs to is off ("Meetings is off"):
    /// the result then leads to where it turns on.
    off: Option<&'static str>,
}

impl From<labs::SearchEntry> for Entry {
    fn from(lab: labs::SearchEntry) -> Self {
        Self {
            link: Link::Lab(lab.lab),
            title: lab.title,
            english: lab.english,
            keywords: lab.english_about,
            about: lab.about,
            section: Some(lab.group),
            off: None,
        }
    }
}

pub(super) fn matches_lab(lab: labs::SearchEntry, query: &str) -> bool {
    rank::hit(&Entry::from(lab), query).is_some()
}

impl Entry {
    fn about(&mut self, about: impl Into<Cow<'static, str>>) -> &mut Self {
        self.about = about.into();
        self
    }

    fn keywords(&mut self, keywords: &'static str) -> &mut Self {
        self.keywords = keywords;
        self
    }

    /// The sidebar item it belongs to.
    fn area(&self) -> &'static str {
        match self.link {
            Link::Setting(pane, _) | Link::Pane(pane) => pane.title(),
            Link::Lab(_) => tr("Labs"),
        }
    }

    fn path(&self) -> String {
        match self.section {
            Some(section) => format!("{} › {}", self.area(), section),
            None => self.area().to_owned(),
        }
    }

    /// The line under its title: why it is off, else its section.
    fn detail(&self) -> Option<&'static str> {
        self.off.or(self.section)
    }
}

/// A title in the interface language with its English source.
#[derive(Clone, Copy)]
struct Words {
    shown: &'static str,
    english: &'static str,
}

/// Translates `english` and keeps it, so search matches both.
fn tr_both(english: &'static str) -> Words {
    Words {
        shown: tr(english),
        english,
    }
}

mod catalog;
mod palette;
mod rank;
pub(super) mod sidebar;
use catalog::entries;
use rank::rank;

#[cfg(test)]
mod tests;

impl Find {
    pub(super) fn local_find_allowed(&self, e: &KeyEvent) -> bool {
        e.is_command('f') && !e.mods.shift && !e.mods.alt && self.clear_layer.get()
    }
}

pub(super) fn open_key(ui: &mut Ui, e: &KeyEvent, tx: &mut Tx) -> bool {
    // ⌘K opens the pop-up. ⌘F finds where Labs has no search of its own:
    // the sidebar's field while Labs › New settings window is on, else
    // the pop-up from General.
    let local_find = !ui.labs_open && ui.find.local_find_allowed(e);
    let sidebar_find = local_find && sidebar::on(ui);
    let general_find = local_find && ui.pane == Pane::General;
    if !(e.is_command('k') || sidebar_find || general_find) || e.mods.shift || e.mods.alt || (cfg!(target_os="macos") && e.mods.ctrl)
        || !ui.find.clear_layer.get() || ui.tour.is_some() || ui.open.is_some()
        // Rune Kit's TextInput and TextArea focus their inner `input` element.
        || matches!(ui.capture, settings::Capture::Listening { .. } | settings::Capture::Saving { .. })
        || tx.focused() == Some("input") || tx.key_repeat()
    {
        return false;
    }
    if sidebar_find {
        sidebar::focus(ui);
    } else {
        open(ui);
    }
    true
}

const TRIGGER: &str = "find-settings";

fn shortcut_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘K"
    } else {
        "Ctrl+K"
    }
}

/// The sidebar field's shortcut, as OpenCode's Settings search uses.
fn find_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘F"
    } else {
        "Ctrl+F"
    }
}

/// Global search is available even on setup screens, where there is no pane header.
pub(super) fn trigger(ui: &Ui, p: Paint) -> El {
    if sidebar::on(ui) {
        return sidebar::field(ui, p);
    }
    let c = &p.k.c;
    let shortcut = shortcut_hint();
    row()
        .key(TRIGGER)
        .role("button")
        .label(tr("Find a setting or lab"))
        .description(shortcut)
        .expanded(ui.find.open)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .h(tune!(p, search_h, METRICS.nav_h))
        .px(METRICS.label_gap)
        .gap(8.0)
        .center_y()
        .radius(tune!(p, search_radius, corner, p.k.radius.md))
        .fill(tune!(p, search_fill, surface, c.bg_base))
        .border(
            p.hair,
            if ui.find.open {
                c.border_focus
            } else {
                c.border_base
            },
        )
        .hover(c.hover)
        .press(c.pressed)
        .on_press(|ui: &mut Ui| {
            if ui.find.clear_layer.get() && ui.tour.is_none() && ui.open.is_none() {
                settings::cancel_capture(ui);
                open(ui);
            }
        })
        .child(
            icon(p.k.glyph.search, METRICS.icon)
                .color(c.icon_muted)
                .a11y_hidden(),
        )
        .child(
            text(tr("Search settings"))
                .font(p.row_title())
                .color(p.muted())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .a11y_hidden(),
        )
        .child(text(shortcut).font(p.meta()).color(p.muted()).a11y_hidden())
}

fn open(ui: &mut Ui) {
    ui.find.entries = entries(ui);
    ui.find.highlight = Default::default();
    ui.find.field = Default::default();
    ui.find.blocked = false;
    ui.find.open = true;
}

/// A filled search for headless snapshots, with the same index and ranking.
pub(super) fn fixture(ui: &mut Ui, query: &str) {
    open(ui);
    ui.find.field = TextEdit::new(query.to_owned());
}

fn results(find: &Find) -> Vec<&Entry> {
    rank(&find.entries, &find.field.text)
}

pub(super) fn close(ui: &mut Ui) {
    ui.find.open = false;
    ui.find.entries.clear();
}

/// The row a result opened, while it is still shaded.
pub(super) fn landing(ui: &Ui) -> Option<&'static str> {
    ui.find
        .landing
        .filter(|(_, at)| at.elapsed() < LANDING)
        .map(|(key, _)| key)
}

/// Opens `link`: false, and nothing changes, when it no longer exists or
/// typing elsewhere is still waiting to be saved.
fn reveal(ui: &mut Ui, tx: &mut Tx, link: Link) -> bool {
    // A service update can remove a destination between opening and Return.
    let exists = match link {
        Link::Setting(Pane::Shortcuts, key) => shortcuts::entries(ui).iter().any(|e| e.id == key),
        _ => entries(ui).iter().any(|e| e.link == link),
    };
    if !exists {
        close(ui);
        return false;
    }
    // Never leave a draft by forcing its normal pane-change save: say why
    // nothing opened, and let the draft save as typing pauses.
    if ui.drafted() != ui.settings {
        ui.find.blocked = true;
        return false;
    }
    ui.find.blocked = false;
    close(ui);
    match link {
        Link::Lab(lab) => labs::reveal_card(ui, lab, tx),
        Link::Pane(pane) => {
            ui.select_pane(pane, tx);
            tx.focus(pane.key(), true);
        }
        Link::Setting(pane, key) => {
            ui.select_pane(pane, tx);
            match pane {
                // Clear both the local filter and its field before scrolling.
                Pane::Shortcuts => ui.shortcuts = Default::default(),
                Pane::Meetings => meetings::select_view(ui, meetings::View::Settings, tx),
                #[cfg(hex_capture)]
                Pane::Annotate => capture::open_fold_for_key(ui, key),
                #[cfg(hex_capture)]
                Pane::Capture => {
                    capture::dismiss_intro(ui);
                    capture::open_fold_for_key(ui, key);
                }
                _ => {}
            }
            tx.scroll_into_view(key);
            tx.focus(focus_key(key), true); // Focus the row’s control, never press it.
            ui.find.landing = Some((key, Instant::now()));
            tx.wake_after(LANDING);
        }
    }
    true
}

/// Focuses a shortcut row's recorder rather than a preceding Clear button.
fn focus_key(key: &'static str) -> &'static str {
    match key {
        "screenshot-area-shortcut" => "screenshot-area-hotkey",
        "screenshot-window-shortcut" => "screenshot-window-hotkey",
        "screenshot-screen-shortcut" => "screenshot-screen-hotkey",
        "screenshot-history-shortcut" => "screenshot-history-hotkey",
        "screenshot-text-shortcut" => "screenshot-text-hotkey",
        "screenshot-record-shortcut" => "screenshot-record-hotkey",
        "capture-replay-shortcut" => "capture-replay-hotkey",
        _ => key,
    }
}

/// Why a result didn't open, while typing elsewhere waits to be saved.
fn blocked_note(p: Paint) -> El {
    text(tr(
        "Hex is still saving what you typed. Try again in a moment.",
    ))
    .key("find-blocked")
    .font(p.k.ty.small)
    .color(p.muted())
    .wrap()
}

fn row_key(i: usize) -> String {
    format!("find-result-{i}")
}

/// The ⌘K palette over the window: see [`palette`].
pub(super) fn layer(ui: &Ui, p: Paint, window: Option<[f32; 2]>, layer: &mut Vec<El>) {
    // Includes the pane's menus, model/app pickers, sheets and onboarding. Do
    // not keep a second (incomplete) list of which overlay is active.
    ui.find.clear_layer.set(layer.is_empty());
    if !ui.find.open || !layer.is_empty() {
        return;
    }
    layer.extend(palette::view(ui, p, window));
}
