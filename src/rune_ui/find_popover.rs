//! Find a setting or lab in this window. Every result is a destination, never an action.
use super::*;

use rune::KeyEvent;
use rune_kit::{Placement, TextInput, popover};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Find {
    pub(super) open: bool,
    clear_layer: Cell<bool>,
    field: TextEdit,
    highlight: controls::Highlight,
    entries: Vec<Entry>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Setting(Pane, &'static str), // pane and stable row key
    Lab(labs::Lab),
}

#[derive(Clone)]
struct Entry {
    link: Link,
    title: &'static str,
    about: std::borrow::Cow<'static, str>,
    path: String,
}

mod catalog;
use catalog::entries;

#[cfg(test)]
mod tests;

impl Find {
    pub(super) fn local_find_allowed(&self, e: &KeyEvent) -> bool {
        e.is_command('f') && !e.mods.shift && !e.mods.alt && self.clear_layer.get()
    }
}

pub(super) fn open_key(ui: &mut Ui, e: &KeyEvent, tx: &mut Tx) -> bool {
    let general_find = ui.pane == Pane::General && !ui.labs_open && ui.find.local_find_allowed(e);
    if !(e.is_command('k') || general_find) || e.mods.shift || e.mods.alt || (cfg!(target_os="macos") && e.mods.ctrl)
        || !ui.find.clear_layer.get() || ui.tour.is_some() || ui.open.is_some()
        // Rune Kit's TextInput and TextArea focus their inner `input` element.
        || matches!(ui.capture, settings::Capture::Listening { .. } | settings::Capture::Saving { .. })
        || tx.focused() == Some("input") || tx.key_repeat()
    {
        return false;
    }
    open(ui);
    true
}

const TRIGGER: &str = "find-settings";

/// Global search is available even on setup screens, where there is no pane header.
pub(super) fn trigger(ui: &Ui, p: Paint) -> El {
    let c = &p.k.c;
    let shortcut = if cfg!(target_os = "macos") {
        "⌘K"
    } else {
        "Ctrl+K"
    };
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
    ui.find.open = true;
}

/// A filled search for headless snapshots, with the same index and ranking.
pub(super) fn fixture(ui: &mut Ui, query: &str) {
    open(ui);
    ui.find.field = TextEdit::new(query.to_owned());
}

fn search_fold() -> rune_kit::search::Fold {
    let tag = if tr("Language") == "Dil" { "tr" } else { "en" };
    rune_kit::search::Fold::for_language(tag)
}

fn results(find: &Find) -> Vec<&Entry> {
    let q = find.field.text.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let fold = search_fold();
    let mut hits: Vec<_> = find
        .entries
        .iter()
        .filter_map(|e| {
            let matches = fold.find(e.title, q);
            let rank = if matches
                .first()
                .is_some_and(|r| r.start == 0 && r.end == e.title.len())
            {
                0
            } else if matches.first().is_some_and(|r| r.start == 0) {
                1
            } else if !matches.is_empty() {
                2
            } else if fold.contains(&e.about, q) || fold.contains(&e.path, q) {
                3
            } else {
                return None;
            };
            Some((rank, e))
        })
        .collect();
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter().map(|(_, e)| e).collect()
}

pub(super) fn close(ui: &mut Ui) {
    ui.find.open = false;
    ui.find.entries.clear();
}

fn reveal(ui: &mut Ui, tx: &mut Tx, link: Link) {
    close(ui);
    // A service update can remove a destination between opening and Return.
    // Never leave a draft by forcing its normal pane-change save.
    if !entries(ui).iter().any(|e| e.link == link) || ui.drafted() != ui.settings {
        return;
    }
    match link {
        Link::Lab(lab) => labs::reveal_card(ui, lab, tx),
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
        }
    }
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
        .on_change(|_: &mut Ui, tx: &mut Tx| tx.scroll_into_view(row_key(0)))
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
            Link::Setting(pane, ..) => pane.icon(),
        };
        let mut item = row()
            .key(row_key(i))
            .role("button")
            .label(format!("{}, {}", hit.title, hit.path))
            .min_h(METRICS.row_h)
            .px(12.0)
            .py(8.0)
            .gap(12.0)
            .center_y()
            .radius(p.k.radius.sm)
            .hover(p.k.c.hover)
            .press(p.k.c.pressed)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| reveal(ui, tx, link));
        if selected == Some(i) {
            item = item.fill(p.selection());
        }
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
                            .child(text(hit.path.clone()).font(p.k.ty.small).color(p.muted())),
                    )
                    .children((!hit.about.is_empty()).then(|| {
                        text(hit.about.clone())
                            .font(p.k.ty.small)
                            .color(p.muted())
                            .truncate()
                    })),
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
        .child(col().padding(8.0).child(field))
        .children(querying.then(|| rune::rule(p.hair, p.k.c.border_weak)))
        .children(querying.then(|| popover::fit_scroll(rows).max_h(202.0)));
    layer.push(popover::anchored(
        p.k,
        popover::raised(p.k, panel, p.k.radius.lg),
        TRIGGER,
        Placement::BottomStart,
        4.0,
    ));
}

#[cfg(test)]
mod fold_tests {
    use super::*;

    struct RestoreLanguage;

    impl Drop for RestoreLanguage {
        fn drop(&mut self) {
            crate::desktop::i18n::apply(Some("en"));
        }
    }

    fn entry(title: &'static str, about: &'static str, path: &str) -> Entry {
        Entry {
            link: Link::Setting(Pane::General, "entry"),
            title,
            about: std::borrow::Cow::Borrowed(about),
            path: path.to_owned(),
        }
    }

    fn titles(entries: Vec<Entry>, query: &str) -> Vec<&'static str> {
        let find = Find {
            field: TextEdit::new(query),
            entries,
            ..Find::default()
        };
        results(&find).into_iter().map(|e| e.title).collect()
    }

    #[test]
    fn folds_accents_and_preserves_four_tier_ranking() {
        let entries = vec![
            entry("About match", "Contains Słownik here", "General"),
            entry("Mój słownik", "In title", "General"),
            entry("Słownik wyrazów", "Prefix match", "General"),
            entry("Słownik", "Exact match", "General"),
            entry("Slownik", "Plain ASCII", "General"),
        ];
        assert_eq!(
            titles(entries.clone(), "slownik"),
            vec![
                "Słownik",
                "Slownik",
                "Słownik wyrazów",
                "Mój słownik",
                "About match",
            ]
        );
        // Asymmetric accents: an accented query skips plain ASCII text.
        assert_eq!(
            titles(entries, "słownik"),
            vec!["Słownik", "Słownik wyrazów", "Mój słownik", "About match"]
        );
    }

    #[test]
    fn folds_german_sharp_s() {
        let entries = vec![
            entry("Größe", "Schriftgröße", "Darstellung"),
            entry("Sprache", "System", "Allgemein"),
        ];
        assert_eq!(titles(entries.clone(), "grosse"), vec!["Größe"]);
        assert_eq!(titles(entries, "ss"), vec!["Größe"]);
    }

    #[test]
    fn respects_turkish_dotted_and_dotless_i() {
        let _restore = RestoreLanguage;
        crate::desktop::i18n::apply(Some("tr"));
        let entries = vec![
            entry("Işık", "Parlaklık", "Genel"),
            entry("İstanbul", "Saat dilimi", "Genel"),
            entry("Hız", "Hız ayarı", "Genel"),
        ];
        // In Turkish, uppercase I folds to dotless ı, never matching İstanbul.
        assert_eq!(titles(entries.clone(), "I"), vec!["Işık", "Hız"]);
        // Dotted İ and lowercase i fold together, matching İstanbul and skipping Işık/Hız.
        assert_eq!(titles(entries.clone(), "İ"), vec!["İstanbul"]);
        assert_eq!(titles(entries, "i"), vec!["İstanbul"]);
    }
}
