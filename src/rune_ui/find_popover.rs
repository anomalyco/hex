//! Find a setting or lab in this window. Every result is a destination, never
//! an action. One index ([`catalog`]) and one ranking ([`rank`]) serve the
//! ⌘K popover and, while Labs › Search in the sidebar is on, the sidebar's
//! own field ([`sidebar`]).
use super::*;

use rune::KeyEvent;
use rune_kit::{Placement, TextInput, popover};
use std::borrow::Cow;
use std::cell::Cell;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Find {
    pub(super) open: bool,
    clear_layer: Cell<bool>,
    field: TextEdit,
    highlight: controls::Highlight,
    entries: Vec<Entry>,
    /// The sidebar's field and its results (Labs › Search in the sidebar).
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
    // the sidebar's field while Labs › Search in the sidebar is on, else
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
        .h(METRICS.nav_h)
        .px(METRICS.label_gap)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(c.bg_base)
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
    if !entries(ui).iter().any(|e| e.link == link) {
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
                Pane::Meetings => meetings::select_view(ui, meetings::View::Settings, tx),
                #[cfg(hex_capture)]
                Pane::Annotate => scrawl::select_view(ui, scrawl::View::Settings, tx),
                _ => {}
            }
            tx.scroll_into_view(key);
            tx.focus(key, true); // Focus the row’s control, never press it.
            ui.find.landing = Some((key, Instant::now()));
            tx.wake_after(LANDING);
        }
    }
    true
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

pub(super) fn layer(ui: &Ui, p: Paint, layer: &mut Vec<El>) {
    // Includes the pane's menus, model/app pickers, sheets and onboarding. Do
    // not keep a second (incomplete) list of which overlay is active.
    ui.find.clear_layer.set(layer.is_empty());
    if !ui.find.open || !layer.is_empty() {
        return;
    }
    let field = TextInput::new(&ui.find.field)
        .placeholder(tr("Find a setting or lab"))
        .leading_icon(p.k.glyph.search)
        .width(None)
        .on_edit(|ui: &mut Ui| &mut ui.find.field)
        .on_change(|ui: &mut Ui, tx: &mut Tx| {
            ui.find.blocked = false;
            tx.scroll_into_view(row_key(0));
        })
        .on_key(|ui: &mut Ui, e: &KeyEvent, tx: &mut Tx| {
            let n = results(&ui.find).len();
            let q = &ui.find.field.text;
            if !ui.find.highlight.key(&e.key, q, n) {
                return false;
            }
            if let Some(i) = ui.find.highlight.index(q, n) {
                tx.scroll_into_view(row_key(i));
            }
            true
        })
        .on_submit(|ui: &mut Ui, tx: &mut Tx| {
            let hits = results(&ui.find);
            if let Some(i) = ui.find.highlight.index(&ui.find.field.text, hits.len()) {
                let link = hits[i].link;
                reveal(ui, tx, link);
            }
        })
        .build(p.k)
        .key("find-field");
    let hits = results(&ui.find);
    let selected = ui.find.highlight.index(&ui.find.field.text, hits.len());
    let mut rows = col().key("find-results").padding(4.0);
    let querying = !ui.find.field.text.trim().is_empty();
    if querying && hits.is_empty() {
        rows = rows.child(
            text(tr("No matching settings or labs"))
                .padding(12.0)
                .font(p.k.ty.ui)
                .color(p.muted()),
        );
    }
    for (i, hit) in hits.into_iter().enumerate() {
        let link = hit.link;
        let glyph = match link {
            Link::Lab(_) => &labs::LABS_ICON,
            Link::Setting(pane, ..) | Link::Pane(pane) => pane.icon(),
        };
        let path = hit.path();
        let mut item = row()
            .key(row_key(i))
            .role("button")
            .label(format!("{}, {}", hit.title, path))
            .min_h(METRICS.row_h)
            .px(12.0)
            .py(8.0)
            .gap(12.0)
            .center_y()
            .radius(p.k.radius.sm)
            .hover(p.k.c.hover)
            .press(p.k.c.pressed)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                reveal(ui, tx, link);
            });
        if selected == Some(i) {
            item = item.fill(p.selection());
        }
        let about = match hit.off {
            Some(off) => Cow::Borrowed(off),
            None => hit.about.clone(),
        };
        rows = rows.child(
            item.child(
                icon(glyph, METRICS.icon)
                    .color(if selected == Some(i) {
                        p.k.c.icon_accent
                    } else {
                        p.muted()
                    })
                    .a11y_hidden(),
            )
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(2.0)
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(
                                text(hit.title)
                                    .font(p.item_title(selected == Some(i)))
                                    .color(p.text())
                                    .grow(1.0)
                                    .shrink()
                                    .truncate(),
                            )
                            .child(text(path).font(p.k.ty.small).color(p.muted())),
                    )
                    .children(
                        (!about.is_empty())
                            .then(|| text(about).font(p.k.ty.small).color(p.muted()).truncate()),
                    ),
            ),
        );
    }
    let panel = col()
        .key("find-popover")
        .role("dialog")
        .label(tr("Find a setting or lab"))
        .modal(true, close)
        .w(448.0)
        .min_h(0.0)
        .shrink()
        .child(
            col()
                .padding(8.0)
                .gap(8.0)
                .child(field)
                .children(ui.find.blocked.then(|| blocked_note(p).px(4.0))),
        )
        .children(querying.then(|| rune::rule(p.hair, p.k.c.border_weak)))
        .children(querying.then(|| popover::fit_scroll(rows).max_h(202.0)));
    layer.push(popover::anchored(
        p.k,
        popover::raised(p.k, panel, p.k.radius.lg),
        // The sidebar's field takes the button's place while its lab is on.
        if sidebar::on(ui) {
            sidebar::FIELD
        } else {
            TRIGGER
        },
        Placement::BottomStart,
        4.0,
    ));
}
