//! Labs: the search and view switch stay in the toolbar. Discover leads
//! with the newest labs, then a group of settings per category. A filter
//! opens every matching group without changing the saved disclosures.

use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};

use super::super::Ui;
use super::super::controls::rail::{RailItem, RailSpec, underline_rail};
use super::super::controls::search::FilledSearch;
use super::super::controls::{self, DESCRIPTION, METRICS, Paint, PushSize, segmented_tx};
use super::super::list_detail::{FOLDED, UNFOLDED};
use super::super::lists::{Tone, tone_tag};
use super::{Row, Tab, extras, flip, group, row_key, shown};
use crate::desktop::i18n::tr;
use crate::labs::Group;
use crate::rune_ui::{Menu as OpenMenu, settings::toggle_menu};
use rune_kit::{Menu, MenuItem, Placement};

/// The search field at the title bar's end.
pub(in crate::rune_ui) fn search_field(ui: &Ui, p: Paint) -> El {
    let width = if p.viewport.0 > 0.0 {
        let panel_w = p.viewport.0 - super::super::sidebar::sidebar_width(p) - 8.0;
        if panel_w < 380.0 {
            SEARCH_WIDTH.min((panel_w - 2.0 * controls::page_edge(p)).max(120.0))
        } else {
            SEARCH_WIDTH.min((panel_w - 280.0).max(96.0))
        }
    } else {
        SEARCH_WIDTH
    };
    if p.refined {
        return FilledSearch::new(
            "labs-search",
            &ui.lab_store.search,
            tr("Search labs"),
            |ui| &mut ui.lab_store.search,
        )
        .width(Some(width))
        .min_w(72.0)
        .on_clear(|ui: &mut Ui, tx: &mut Tx| {
            tx.settle();
            ui.lab_store.search.clear();
            ui.lab_store.search.focused = true;
        })
        .build(p);
    }
    let mut field = TextInput::new(&ui.lab_store.search)
        .placeholder(tr("Search labs"))
        .width(Some(width))
        .leading_icon(p.k.glyph.search)
        .on_edit(|ui: &mut Ui| &mut ui.lab_store.search);
    if !ui.lab_store.search.text.is_empty() {
        field = field.clear_button().on_action(|ui: &mut Ui, tx: &mut Tx| {
            tx.settle();
            ui.lab_store.search.clear();
        });
    }
    field.build(p.k).key("labs-search").shrink().min_w(72.0)
}

const SEARCH_WIDTH: f32 = 220.0;

/// Discover and Enabled, beside the title as every pane's views are.
pub(in crate::rune_ui) fn tabs(ui: &Ui, p: Paint) -> El {
    let selected = match ui.lab_store.tab {
        Tab::Discover => 0,
        Tab::On => 1,
    };
    segmented_tx(
        p,
        "labs-tab",
        tr("View"),
        &[tr("Discover"), tr("Enabled")],
        selected,
        |ui: &mut Ui, index: usize, tx: &mut Tx| {
            tx.settle();
            ui.lab_store.tab = if index == 0 { Tab::Discover } else { Tab::On };
        },
    )
}

/// The page under the title bar: the chips, then the scrolling cards.
pub(in crate::rune_ui) fn page(ui: &Ui, p: Paint, cx: &rune::Cx<Ui>, layer: &mut Vec<El>) -> El {
    let rows = shown(ui);
    let store = &ui.lab_store;
    let query = store.search.text.trim();
    let fold = search_fold();
    let newest = rows.iter().map(|row| row.lab.added()).max().unwrap_or(0);
    let is_new = |row: &Row| newest > 0 && row.lab.added() == newest;
    let mut content = controls::page(p, "content");
    let only_on = if p.refined {
        store.enabled_only
    } else {
        store.tab == Tab::On
    };
    let active_group = if p.refined && only_on {
        None
    } else {
        store.group
    };
    let searching = !query.is_empty();
    let browsing = !only_on && active_group.is_none() && !searching;
    // A featured lab only appears once.
    let mut featured_labs = Vec::new();
    if browsing {
        let mut featured: Vec<&Row> = rows.iter().filter(|row| is_new(row)).collect();
        featured.sort_by_key(|row| std::cmp::Reverse((row.lab.added(), row.lab.index())));
        featured.truncate(2);
        featured_labs = featured.iter().map(|row| row.lab).collect();
        if !featured.is_empty() {
            let title = heading(p, "new-heading", tr("New in Labs"));
            let title = if p.refined {
                title.py(4.0)
            } else if p.rows_v2 {
                title.mx(0.0)
            } else {
                title.mx(METRICS.row_px)
            };
            content = content.child(
                section(p, "new").child(title).child(controls::card(
                    p,
                    "featured",
                    featured
                        .into_iter()
                        .map(|row| lab_row(ui, p, row, true, true, layer))
                        .collect(),
                )),
            );
        }
    }
    let matching: Vec<&Row> = rows
        .iter()
        .filter(|row| !only_on || row.on)
        .filter(|row| active_group.is_none_or(|group| row.group == group))
        .filter(|row| matches(row, query, fold))
        .filter(|row| !featured_labs.contains(&row.lab))
        .collect();
    if matching.is_empty() {
        if p.refined {
            content =
                content.children(refined_empty(p, only_on, active_group.is_some(), searching));
        } else {
            let empty = if store.tab == Tab::On && !searching {
                tr("Nothing turned on yet")
            } else {
                tr("No labs match")
            };
            content = content.child(
                col().key("empty").py(48.0).center().child(
                    text(empty)
                        .key("empty-copy")
                        .font(p.k.ty.ui)
                        .color(p.muted()),
                ),
            );
        }
    } else {
        // A search or chip shows every match, whatever its group's fold.
        let filtering = searching || active_group.is_some();
        for group in Group::ALL {
            let members: Vec<&Row> = matching
                .iter()
                .copied()
                .filter(|row| row.group == group)
                .collect();
            if members.is_empty() {
                continue;
            }
            let open = filtering || group::open(ui, group, &rows);
            let mut section = section(p, &format!("section-{}", group.id()))
                .child(group_header(p, group, open, filtering));
            if open {
                let settings = members
                    .into_iter()
                    .map(|row| lab_row(ui, p, row, is_new(row), false, layer))
                    .collect();
                section = section.child(controls::card(p, "card", settings));
            }
            content = content.child(section);
        }
    }
    content = content.child(footer(p));
    let (bar, body) = if p.refined {
        let bar = (!store.enabled_only).then(|| category_rail(ui, p, &rows));
        let body = if store.enabled_only {
            super::super::settings_body(p, "scroll", content)
        } else {
            super::super::scroll_body(p.k, "scroll", content)
        };
        (bar, body)
    } else {
        let bar = Some(chips(
            ui,
            p,
            &rows,
            cx.layout_with("labs-store/chips", |r| r[2])
                .unwrap_or_default(),
            layer,
        ));
        let body = super::super::faded_body(p.k, "scroll", content, super::super::SHEET_FADE);
        (bar, body)
    };
    col()
        .key("labs-store")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .children(bar)
        .child(body)
}

fn refined_empty(p: Paint, enabled_only: bool, has_group: bool, searching: bool) -> Option<El> {
    let message = match (enabled_only, has_group, searching) {
        (true, _, false) => tr("No labs are enabled yet."),
        (true, _, true) => tr("No enabled labs match this search."),
        (false, true, true) => tr("No labs match these filters."),
        (false, true, false) => tr("No labs in this category."),
        (false, false, true) => tr("No labs match this search."),
        (false, false, false) => return None,
    };
    let clear = Button::new(tr("Clear filters"))
        .variant(ButtonVariant::Neutral)
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            tx.settle();
            ui.lab_store.enabled_only = false;
            ui.lab_store.group = None;
            ui.lab_store.search.clear();
        })
        .build_push(p.k)
        .key("labs-clear-filters");
    Some(
        col()
            .key("empty")
            .py(48.0)
            .gap(12.0)
            .center()
            .child(
                text(message)
                    .key("empty-copy")
                    .font(p.k.ty.ui)
                    .color(p.muted()),
            )
            .child(clear),
    )
}

fn search_fold() -> rune_kit::search::Fold {
    let tag = if tr("Language") == "Dil" { "tr" } else { "en" };
    rune_kit::search::Fold::for_language(tag)
}

/// Whether `row` matches a search query under Unicode and accent folding.
fn matches(row: &Row, query: &str, fold: rune_kit::search::Fold) -> bool {
    let note = row.note.as_deref().unwrap_or("");
    query.is_empty()
        || super::super::find_popover::matches_lab(super::SearchEntry::for_card(row), query)
        || fold.contains(note, query)
}

/// A heading over its cards, as far apart as a settings section's label
/// and card; sections sit `section_gap` apart.
fn section(p: Paint, key: &str) -> El {
    col().key(key).gap(controls::label_gap(p))
}

fn heading(p: Paint, key: &str, title: &str) -> El {
    p.section_label(title).key(key)
}

/// A group's header: its name. While browsing it is a button
/// with a chevron that folds the group (remembered); under a search or
/// chip it is a plain heading.
fn group_header(p: Paint, group: Group, open: bool, filtering: bool) -> El {
    let c = &p.k.c;
    let name = group::name(group);
    let mut header = row()
        .key(format!("group-{}", group.id()))
        .gap(4.0)
        .center_y()
        .child(heading(p, "label", name).a11y_hidden());
    if filtering {
        let header = header.role("heading").level(2).label(name);
        return if p.refined {
            header.py(4.0)
        } else if p.rows_v2 {
            header.mx(0.0)
        } else {
            header.mx(METRICS.row_px)
        };
    }
    header = header
        .child(
            rune::icon(if open { &UNFOLDED } else { &FOLDED }, 14.0)
                .key("chevron")
                .color(c.icon_muted)
                .a11y_hidden(),
        )
        .role("button")
        .label(name)
        .expanded(open)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .radius(p.k.radius.sm)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(move |ui: &mut Ui| group::fold(ui, group));
    if p.refined {
        // Bleed only the hover fill into the page edge so the label sits flush
        // with plain headings, and share their vertical padding.
        return row()
            .key(format!("group-{}-slot", group.id()))
            .role("none")
            .ml(-CHIP_PX)
            .child(header.px(CHIP_PX).py(4.0));
    }
    if p.rows_v2 {
        return row()
            .key(format!("group-{}-slot", group.id()))
            .role("none")
            .my(-4.0)
            .ml(-CHIP_PX)
            .child(header.px(CHIP_PX).py(4.0));
    }
    // As wide as its words, with the hover fill just past them; the fill's
    // overhang takes no room, so the label sits where a plain heading does.
    row()
        .key(format!("group-{}-slot", group.id()))
        .role("none")
        .my(-4.0)
        .ml(METRICS.row_px - CHIP_PX)
        .child(header.px(CHIP_PX).py(4.0))
}

fn category_rail(ui: &Ui, p: Paint, rows: &[Row]) -> El {
    let selected = ui.lab_store.group;
    let mut tabs = vec![None];
    for group in Group::ALL {
        if rows.iter().any(|row| row.group == group) || selected == Some(group) {
            tabs.push(Some(group));
        }
    }
    let items: Vec<RailItem<'_>> = tabs
        .iter()
        .map(|&choice| {
            let (key, label) = match choice {
                None => ("labs-tab-all", tr("All")),
                Some(group) => (group_tab_key(group), group::name(group)),
            };
            RailItem {
                key,
                label,
                count: None,
                selected: selected == choice,
                a11y_label: label.to_owned(),
            }
        })
        .collect();
    let spec = RailSpec {
        outer_key: "labs-rail",
        scroll_key: "labs-rail-scroll",
        list_key: "labs-tabs",
        a11y_label: tr("Category"),
        gap: 14.0,
        items: &items,
    };
    controls::content_column(
        p,
        col()
            .key("labs-rail-wrap")
            .w_full()
            .min_w(0.0)
            .px(controls::page_edge(p))
            .pt(8.0)
            .child(underline_rail(p, spec, move |ui, index, tx| {
                if let Some(&picked) = tabs.get(index) {
                    tx.settle();
                    ui.lab_store.group = picked;
                }
            })),
    )
}

fn group_tab_key(group: Group) -> &'static str {
    match group {
        Group::Dictation => "labs-tab-dictation",
        Group::Output => "labs-tab-output",
        Group::History => "labs-tab-history",
        Group::Meetings => "labs-tab-meetings",
        Group::Annotate => "labs-tab-annotate",
        Group::Shortcuts => "labs-tab-shortcuts",
        Group::Models => "labs-tab-models",
    }
}

const CHIP_PX: f32 = 8.0;
/// The text of the first chip lines up with the heading below it.
const CHIP_BAR_PX: f32 = METRICS.gutter - CHIP_PX;
const CHIP_GAP: f32 = 4.0;

/// All and the selected category always stay on the row. Measure the translated
/// labels with the same font and insets the pills use to draw.
fn chips(ui: &Ui, p: Paint, rows: &[Row], width: f32, layer: &mut Vec<El>) -> El {
    let selected = ui.lab_store.group;
    let more = format!("{}…", tr("More"));
    let frame = 2.0 * CHIP_PX;
    let label_width = |s: &str| rune::text::measure(s, &[], p.k.ty.ui, None).0;
    let pill_width = |s: &str| frame + label_width(s);
    let all = tr("All");
    let bar_px = if p.rows_v2 {
        (controls::page_edge(p) - CHIP_PX).max(0.0)
    } else {
        CHIP_BAR_PX
    };
    let mut bar = controls::content_column(
        p,
        row()
            .key("chips")
            .role("radiogroup")
            .label(tr("Category"))
            .px(bar_px)
            .pt(tune!(p, title_gap, controls::title_gap(p)))
            .pb(super::super::list_detail::BODY_TOP)
            .gap(CHIP_GAP)
            .child(chip(p, "chip-all", all, selected.is_none(), None)),
    );
    let mut groups = Vec::new();
    for group in Group::ALL {
        let count = rows.iter().filter(|row| row.group == group).count();
        if count > 0 || selected == Some(group) {
            groups.push((group, CHIP_GAP + pill_width(group::name(group))));
        }
    }
    let mut room = width - 2.0 * bar_px - pill_width(all);
    let overflow = groups.iter().map(|g| g.1).sum::<f32>() > room;
    if overflow {
        room -= CHIP_GAP + frame + label_width(&more);
    }
    if let Some(g) = groups.iter().find(|g| Some(g.0) == selected) {
        room -= g.1;
    }
    // Keep a stable prefix as the window narrows. A later short name
    // must not jump past a category that moved to More. The selected
    // category already has its space reserved above.
    let mut hidden = Vec::new();
    for (group, cost) in groups {
        let chosen = Some(group) == selected;
        if overflow && !chosen && (!hidden.is_empty() || cost > room) {
            hidden.push(group);
            continue;
        }
        if !chosen {
            room -= cost;
        }
        bar = bar.child(chip(
            p,
            &format!("chip-{}", group.id()),
            group::name(group),
            chosen,
            Some(group),
        ));
    }
    if hidden.is_empty() {
        return bar;
    }
    const MENU: OpenMenu = OpenMenu::Pick("labs-more");
    let open = ui.open == Some(MENU);
    let trigger = chip_frame(p, false)
        .key("chip-more")
        .role("button")
        .label(&more)
        .expanded(open)
        .child(text(more).key("label").font(p.k.ty.ui).color(p.muted()))
        .on_press(|ui: &mut Ui| toggle_menu(ui, MENU));
    let mut menu = Menu::new("labs-more")
        .trigger(trigger)
        .placement(Placement::BottomEnd)
        .gutter(4.0)
        .open(open)
        .on_close(|ui: &mut Ui| ui.open = None);
    for group in hidden {
        menu = menu.item(
            MenuItem::new(group::name(group)).on_select_tx(move |ui: &mut Ui, tx| {
                tx.settle();
                ui.open = None;
                ui.lab_store.group = Some(group);
            }),
        );
    }
    bar.child(menu.build(p.k, layer))
}

fn chip(p: Paint, key: &str, label: &str, selected: bool, group: Option<Group>) -> El {
    chip_frame(p, selected)
        .key(key)
        .role("radio")
        .label(label)
        .checked(selected)
        .child(text(label).key("label").font(p.k.ty.ui).color(if selected {
            p.text()
        } else {
            p.muted()
        }))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            tx.settle();
            ui.lab_store.group = group;
        })
}

fn chip_frame(p: Paint, selected: bool) -> El {
    let c = &p.k.c;
    let chip = row()
        .h(METRICS.row_h_compact)
        .px(CHIP_PX)
        .center_y()
        .radius(p.k.radius.md)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .hover(c.hover)
        .press(c.pressed);
    if selected {
        chip.fill(p.selection())
    } else {
        chip
    }
}

/// Keep the lab switch as the only activation target. Settings on a second
/// line belong to the same row, but own their clicks and keyboard focus.
fn lab_row(ui: &Ui, p: Paint, entry: &Row, new: bool, featured: bool, layer: &mut Vec<El>) -> El {
    let lab = entry.lab;
    let mut tags = Vec::new();
    if new && !featured {
        tags.push(tone_tag(p, "new-tag", tr("New"), Tone::Accent));
    }
    if lab.audience() == crate::labs::Audience::Dev {
        tags.push(tone_tag(p, "dev-tag", tr("Dev"), Tone::Neutral));
    }
    let tags = (!tags.is_empty()).then(|| row().key("tags").gap(4.0).children(tags));
    let key = if featured {
        format!("lab-featured-{}", lab.id())
    } else {
        format!("lab-card-{}", lab.id())
    };
    let switch = controls::switch(entry.on)
        .label(entry.title)
        .hide_label()
        .disabled(entry.locked)
        .on_toggle(move |ui: &mut Ui| flip(ui, lab))
        .build(p.k)
        .key(row_key(lab))
        .size(METRICS.row_h, METRICS.row_h_compact)
        .justify_end();
    let mut group =
        col()
            .key(key)
            .role("group")
            .label(entry.title)
            .child(controls::icon_row_tagged(
                p,
                "setting",
                entry.icon,
                entry.title,
                tags,
                Some(&entry.about),
                switch,
            ));
    if flashing(ui, lab.id()) {
        group = group
            .radius(p.k.radius.lg)
            .border(p.hair, p.k.c.border_focus);
    }
    let extra = extras(ui, p, entry, layer);
    if entry.note.is_some() || extra.is_some() {
        group = group.child(
            col()
                .key("options")
                .pl(controls::row_px(p) + if p.icons { METRICS.icon_lead } else { 0.0 })
                .pr(controls::row_px(p))
                .pb(12.0)
                .gap(8.0)
                .children(entry.note.as_ref().map(|note| {
                    text(note.clone())
                        .key("note")
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .wrap()
                }))
                .children(extra),
        );
    }
    group
}

fn flashing(ui: &Ui, id: &str) -> bool {
    ui.lab_store
        .flash
        .is_some_and(|(linked, at)| linked == id && at.elapsed() < super::FLASH)
}

/// What Labs is, Run setup again, and Send feedback.
fn footer(p: Paint) -> El {
    let run = Button::new(tr("Run setup again"))
        .variant(ButtonVariant::Ghost)
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            if let Err(error) = super::super::onboarding_kit::live::restart(ui, tx) {
                ui.error = Some(error);
            }
        })
        .build_small_push(p.k)
        .key("restart-onboarding");
    row()
        .key("footer")
        .mx(if p.rows_v2 { 0.0 } else { controls::row_px(p) })
        .gap(8.0)
        .center_y()
        .child(
            text(tr("Unfinished features. They may change or break."))
                .key("lede")
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap()
                .grow(1.0)
                .shrink(),
        )
        .child(run)
        .child(feedback_button(p, "send-feedback", ButtonVariant::Neutral))
}

/// Opens Labs' feedback form.
fn feedback_button(p: Paint, key: &str, variant: ButtonVariant) -> El {
    Button::new(tr("Send feedback"))
        .variant(variant)
        .on_press(|ui: &mut Ui| {
            if ui.live()
                && let Err(error) =
                    crate::desktop::opencode_catalog::open_url(crate::labs::FEEDBACK_URL)
            {
                ui.error = Some(format!("{error:#}"));
            }
        })
        .build_small_push(p.k)
        .key(key)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::rune_ui::{AppSettings, SCENES, Service, deep_link, offscreen, view};
    use rune::text::TextSystem;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    #[test]
    fn a_link_to_an_overflow_category_puts_it_on_the_single_chip_row() {
        let mut ui = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
        SCENES
            .iter()
            .find(|(name, _)| *name == "mac-labs")
            .unwrap()
            .1(&mut ui);
        let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        // Narrow enough that the chips overflow into More.
        let mut rt = offscreen::runtime(ui, view, (700.0, 560.0), Env::new(true, 2.0), text);
        settle(&mut rt);
        assert!(rt.find("chip-more").is_some());
        assert!(rt.find("chip-models").is_none());
        let target = deep_link::parse("hex://labs?category=models&tab=on&search=model", "hex")
            .unwrap()
            .unwrap();
        rt.update(|ui, tx| deep_link::open(ui, target, tx));
        settle(&mut rt);
        assert_eq!(rt.state.lab_store.group, Some(Group::Models));
        assert_eq!(rt.state.lab_store.tab, Tab::On);
        assert_eq!(rt.state.lab_store.search.text, "model");
        let (_, y) = rt.find("chip-all").unwrap();
        assert_eq!(rt.find("chip-models").unwrap().1, y);
        assert_eq!(rt.find("chip-more").unwrap().1, y);
    }

    #[test]
    fn labs_search_clears_across_the_titlebar_button_and_keeps_typing() {
        // Unlike the Linux golden suite, this runs on macOS too, with the
        // real pane_header's window_drag region. The native band overlaps
        // the upper half of the search button.
        for dark in [false, true] {
            for fraction in [0.05, 0.5, 0.95] {
                for from_link in [false, true] {
                    let mut ui = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
                    SCENES
                        .iter()
                        .find(|(name, _)| *name == "mac-labs")
                        .unwrap()
                        .1(&mut ui);
                    for group in crate::labs::Group::ALL {
                        ui.settings.labs.groups.insert(group.id().to_string(), true);
                    }
                    let text =
                        TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
                    let mut rt =
                        offscreen::runtime(ui, view, (980.0, 4000.0), Env::new(dark, 2.0), text);
                    rt.set_native_titlebar_band(28.0);
                    settle(&mut rt);
                    if from_link {
                        let target = deep_link::parse("hex://labs?search=live%20text", "hex")
                            .unwrap()
                            .unwrap();
                        rt.update(|ui, tx| deep_link::open(ui, target, tx));
                        settle(&mut rt);
                    }
                    let (x, y) = rt.find("labs-search/value/input").unwrap();
                    rt.pointer_down(x, y);
                    rt.pointer_up(x, y);
                    if !from_link {
                        rt.key(KeyEvent {
                            key: Key::Text("live text".into()),
                            mods: Mods::default(),
                        });
                    }
                    settle(&mut rt);
                    assert_eq!(rt.state.lab_store.search.text, "live text");
                    assert!(rt.find("lab-card-live-text").is_some());
                    assert!(rt.find("lab-card-mouse-shortcuts").is_none());
                    let button = rt
                        .elements()
                        .into_iter()
                        .find(|e| e.path.ends_with("labs-search/action"))
                        .unwrap()
                        .rect;
                    assert!(button[1] < 28.0 && button[1] + button[3] > 28.0);
                    let (x, y) = (
                        button[0] + button[2] / 2.0,
                        button[1] + button[3] * fraction,
                    );
                    rt.pointer_down(x, y);
                    assert!(
                        rt.take_titlebar_action().is_none(),
                        "clear must not drag at y={y}"
                    );
                    rt.pointer_up(x, y);
                    settle(&mut rt);
                    assert!(
                        rt.state.lab_store.search.text.is_empty(),
                        "clear at y={y}, dark={dark}, link={from_link}"
                    );
                    assert!(rt.find("lab-card-mouse-shortcuts").is_some());
                    assert!(rt.state.lab_store.search.focused);
                    rt.key(KeyEvent {
                        key: Key::Text("mouse".into()),
                        mods: Mods::default(),
                    });
                    settle(&mut rt);
                    assert_eq!(rt.state.lab_store.search.text, "mouse");
                    assert!(rt.find("lab-card-live-text").is_none());
                    assert!(rt.find("lab-card-mouse-shortcuts").is_some());
                }
            }
        }
    }

    fn settle(rt: &mut Runtime<Ui>) {
        rt.settle_all();
        rt.frame(0.0);
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    struct RestoreLanguage;

    impl Drop for RestoreLanguage {
        fn drop(&mut self) {
            crate::desktop::i18n::apply(Some("en"));
        }
    }

    fn row(title: &'static str, about: &'static str, note: Option<&str>) -> Row {
        Row {
            lab: super::super::Lab::Feature(crate::labs::Feature::LiveText),
            icon: &rune_theme_opencode::icons::CHECK,
            title,
            about: std::borrow::Cow::Borrowed(about),
            note: note.map(str::to_owned),
            on: false,
            locked: false,
            group: Group::Models,
        }
    }

    #[test]
    fn matches_accents_sharp_s_and_turkish_i() {
        let card = row("Słownik", "Dictée au café", Some("Schriftgröße"));
        let fold = search_fold();
        assert!(matches(&card, "slownik", fold));
        assert!(matches(&card, "cafe", fold));
        assert!(matches(&card, "ss", fold));
        assert!(!matches(&card, "słowniki", fold));

        let _restore = RestoreLanguage;
        crate::desktop::i18n::apply(Some("tr"));
        let tr_fold = search_fold();
        let tr_dotless = row("Işık", "Parlaklık", None);
        let tr_dotted = row("İstanbul", "Saat dilimi", None);
        assert!(matches(&tr_dotless, "I", tr_fold));
        assert!(!matches(&tr_dotted, "I", tr_fold));
        assert!(matches(&tr_dotted, "İ", tr_fold));
        assert!(matches(&tr_dotted, "i", tr_fold));
    }
}
