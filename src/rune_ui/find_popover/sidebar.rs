//! Labs › New settings window: the find field sits at the top of the
//! sidebar, and its results take the navigation's place, grouped by sidebar
//! item, until the field is cleared. A result opens its row and the results
//! stay, so the next one is a click away. ⌘K (Ctrl+K) focuses the field.
use super::*;
use crate::labs::Feature;
use crate::rune_ui::sidebar::SIDEBAR_PAD;
use rune::{Key, LiveRegion};

#[derive(Default)]
pub(in crate::rune_ui) struct SidebarFind {
    pub(super) field: TextEdit,
    /// The highlighted result's place, for the query the arrows moved it in.
    highlight: Option<(String, usize)>,
    /// The result opened last, marked while the results show.
    pub(super) picked: Option<(Link, &'static str)>,
}

/// Labs show at most this many before "Show all N labs".
const LAB_CAP: usize = 3;

pub(super) const FIELD: &str = "sidebar-search";

pub(in crate::rune_ui) fn on(ui: &Ui) -> bool {
    Feature::NewSettingsWindow.on(&ui.settings)
}

/// Whether results show in place of the navigation.
pub(in crate::rune_ui) fn active(ui: &Ui) -> bool {
    on(ui) && !query(ui).is_empty()
}

fn query(ui: &Ui) -> &str {
    ui.find.sidebar.field.text.trim()
}

pub(super) fn focus(ui: &mut Ui) {
    let field = &mut ui.find.sidebar.field;
    field.focused = true;
    let end = field.text.len();
    field.set_selection(0, end);
}

/// The sidebar search's snapshot scenes, by the name after
/// `mac-sidebar-search-` ("results" for `mac-sidebar-search` itself): results in place of the
/// navigation, one letter, none found, a result opened, Meetings off, and a
/// long German query.
pub(in crate::rune_ui) fn scene(ui: &mut Ui, name: &str) {
    *ui = crate::rune_ui::scenes::mac_fixture();
    let typed = match name {
        "idle" => "",
        "letter" => "s",
        "empty" => "xylophone",
        "meetings-off" => {
            ui.settings.meetings.enabled = false;
            "summar"
        }
        "german" => {
            ui.settings.ui_language = Some("de".into());
            crate::desktop::i18n::apply(Some("de"));
            "Aufnahmeanzeige"
        }
        _ => "mic",
    };
    ui.settings.labs.new_settings_window = true;
    ui.find.sidebar.field = TextEdit::new(typed.to_owned());
    if name == "picked" {
        let entry = entries(ui)
            .into_iter()
            .find(|entry| entry.title == "Microphone")
            .expect("Microphone is indexed");
        if let Link::Setting(pane, _) = entry.link {
            ui.pane = pane;
        }
        ui.find.sidebar.picked = Some((entry.link, entry.title));
    }
}

fn clear(ui: &mut Ui) {
    let find = &mut ui.find.sidebar;
    find.field.clear();
    find.highlight = None;
    find.picked = None;
    ui.find.blocked = false;
}

#[derive(Clone)]
enum Row {
    Hit(Entry),
    AllLabs(usize),
}

/// The results, grouped by the sidebar item each belongs to, groups in the
/// order of their best result. Labs stop at [`LAB_CAP`].
fn shown(ui: &Ui) -> Vec<(&'static str, Vec<Row>)> {
    let all = entries(ui);
    let mut groups: Vec<(&'static str, Vec<Row>)> = Vec::new();
    let mut labs = 0;
    let shortcuts = catalog::shortcut_hits(ui, query(ui));
    for entry in rank(&all, query(ui)).into_iter().chain(&shortcuts) {
        if matches!(entry.link, Link::Lab(_)) {
            labs += 1;
            if labs > LAB_CAP {
                continue;
            }
        }
        let area = entry.area();
        match groups.iter_mut().find(|(name, _)| *name == area) {
            Some((_, rows)) => rows.push(Row::Hit(entry.clone())),
            None => groups.push((area, vec![Row::Hit(entry.clone())])),
        }
    }
    if labs > LAB_CAP
        && let Some((_, rows)) = groups.iter_mut().find(|(name, _)| *name == tr("Labs"))
    {
        rows.push(Row::AllLabs(labs));
    }
    groups
}

fn flat(groups: Vec<(&'static str, Vec<Row>)>) -> Vec<Row> {
    groups.into_iter().flat_map(|(_, rows)| rows).collect()
}

/// The highlighted result: the first until the arrows move it.
fn highlighted(ui: &Ui, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match &ui.find.sidebar.highlight {
        Some((typed, at)) if typed == query(ui) => Some((*at).min(count - 1)),
        _ => Some(0),
    }
}

fn row_key(i: usize) -> String {
    format!("sidebar-result-{i}")
}

fn on_key(ui: &mut Ui, e: &KeyEvent, tx: &mut Tx) -> bool {
    if e.key == Key::Escape {
        // The first Escape clears the search, the next leaves the field.
        if ui.find.sidebar.field.text.is_empty() {
            ui.find.sidebar.field.focused = false;
        } else {
            clear(ui);
        }
        return true;
    }
    if !active(ui) || e.mods.shift || e.mods.alt || e.mods.cmd || e.mods.ctrl {
        return false;
    }
    let count = flat(shown(ui)).len();
    let Some(at) = highlighted(ui, count) else {
        return false;
    };
    let next = match e.key {
        Key::Down => (at + 1) % count,
        Key::Up => (at + count - 1) % count,
        Key::Home => 0,
        Key::End => count - 1,
        _ => return false,
    };
    ui.find.sidebar.highlight = Some((query(ui).to_owned(), next));
    tx.scroll_into_view(row_key(next));
    true
}

fn changed(ui: &mut Ui, tx: &mut Tx) {
    ui.find.sidebar.highlight = None;
    ui.find.blocked = false;
    if query(ui).is_empty() {
        return;
    }
    let found = rank(&entries(ui), query(ui)).len() + catalog::shortcut_hits(ui, query(ui)).len();
    let said = match found {
        0 => tr("No matching settings or labs").to_owned(),
        1 => tr("1 result").to_owned(),
        n => tr_fill("{} results", &n.to_string()),
    };
    tx.announce(said, LiveRegion::Polite);
}

/// Opens the result at `index`, keeping the results.
fn activate(ui: &mut Ui, tx: &mut Tx, index: usize) {
    if ui.drafted() != ui.settings {
        ui.find.blocked = true;
        return;
    }
    ui.find.blocked = false;
    let typed = query(ui).to_owned();
    ui.find.sidebar.highlight = Some((typed.clone(), index));
    match flat(shown(ui)).get(index) {
        Some(Row::Hit(entry)) => {
            let (link, title) = (entry.link, entry.title);
            if reveal(ui, tx, link) {
                ui.find.sidebar.picked = Some((link, title));
            }
        }
        Some(Row::AllLabs(_)) => {
            ui.find.sidebar.picked = None;
            labs::reveal(
                ui,
                &labs::LabsLink {
                    search: Some(typed),
                    ..Default::default()
                },
                tx,
            );
        }
        None => {}
    }
}

/// The field at the top of the sidebar, where the Search settings button
/// sits while the lab is off.
pub(super) fn field(ui: &Ui, p: Paint) -> El {
    let find = &ui.find.sidebar;
    let lit = if find.field.focused && active(ui) {
        highlighted(ui, flat(shown(ui)).len())
    } else {
        None
    };
    let height = tune!(p, search_h, sidebar_v2::SEARCH_H);
    let mut input = TextInput::new(&find.field)
        .plain()
        .placeholder(tr("Search"))
        .label(tr("Search settings"))
        // The plain field sets its lead 8 pt in and the words 6 pt after it;
        // the design's glyph sits 10 pt in and its word 12 pt after it.
        .leading(
            row()
                .pl(2.0)
                .pr(6.0)
                .child(sidebar_v2::search_icon(p))
                .a11y_hidden(),
        )
        .width(None)
        .height(height)
        .auto_complete(rune::AutoComplete::List)
        .active_descendant(lit.map(row_key))
        .on_edit(|ui: &mut Ui| &mut ui.find.sidebar.field)
        .on_change(changed)
        .on_key(on_key)
        .on_submit(|ui: &mut Ui, tx: &mut Tx| {
            let count = flat(shown(ui)).len();
            if let Some(index) = highlighted(ui, count) {
                activate(ui, tx, index);
            }
        });
    if !find.field.text.is_empty() {
        input = input.clear_button().on_action(|ui: &mut Ui, tx: &mut Tx| {
            tx.settle();
            clear(ui);
            ui.find.sidebar.field.focused = true;
        });
    } else if !find.field.focused {
        // The shortcut shows only while the pointer is over the field.
        input = input.trailing(
            text(find_hint())
                .key("hint")
                .font(p.meta())
                .color(p.muted())
                .group_opacity(0.7, 1.0)
                .a11y_hidden(),
        );
    }
    // A filled field as tall as the items under it; dark mode takes the
    // lower layer, so it sits quieter on the near-black sidebar.
    let c = &p.k.c;
    let input = input.build(p.k).key("input-shell").grow(1.0);
    let shell = row()
        .key(FIELD)
        .w_full()
        .h(height)
        .center_y()
        .radius(tune!(p, search_radius, corner, sidebar_v2::RADIUS))
        .fill(tune!(
            p,
            search_fill,
            surface,
            if p.k.dark { c.layer_01 } else { c.layer_02 }
        ))
        .hover(c.hover)
        .hover_group()
        .child(input);
    if find.field.focused {
        shell.border(p.hair.max(1.0), c.border_focus)
    } else {
        shell
    }
}

/// The gap between the field and the results: tighter than the field's gap
/// to the navigation, so the results read as the field's.
pub(in crate::rune_ui) const RESULTS_GAP: f32 = 4.0;

/// The results, in place of the navigation while the field has a query.
pub(in crate::rune_ui) fn results(ui: &Ui, p: Paint) -> El {
    let c = &p.k.c;
    let groups = shown(ui);
    let typed = query(ui).to_owned();
    let find = &ui.find.sidebar;
    let count = groups.iter().map(|(_, rows)| rows.len()).sum();
    let lit = if find.field.focused {
        highlighted(ui, count)
    } else {
        None
    };
    let mut list = col()
        .key("sidebar-results")
        .role("listbox")
        .label(tr("Search settings"))
        .w_full()
        .pb(SIDEBAR_PAD)
        .children(
            ui.find
                .blocked
                .then(|| blocked_note(p).px(SIDEBAR_PAD).pb(8.0)),
        );
    if groups.is_empty() {
        list = list.child(
            text(tr("No matching settings or labs"))
                .key("sidebar-results-empty")
                .font(p.k.ty.small)
                .color(p.muted())
                .wrap()
                .px(SIDEBAR_PAD)
                .py(8.0),
        );
    }
    let mut index = 0;
    for (n, (area, rows)) in groups.into_iter().enumerate() {
        let mut group = col()
            .key(format!("group-{n}"))
            .role("group")
            .label(area)
            .gap(2.0)
            .child(
                text(area)
                    .key("heading")
                    .font(p.k.ty.small_medium)
                    .color(p.muted())
                    .px(SIDEBAR_PAD)
                    .pt(if n == 0 { 0.0 } else { 12.0 })
                    .pb(2.0)
                    .truncate()
                    .a11y_hidden(),
            );
        for item in rows {
            let at = index;
            let row = match &item {
                Row::Hit(entry) => hit_row(ui, p, entry, &typed, lit == Some(at)),
                Row::AllLabs(total) => {
                    let words = tr_fill("Show all {} labs", &total.to_string());
                    let row = result_row(p, lit == Some(at), false).label(words.clone());
                    row.child(
                        text(words)
                            .key("label")
                            .font(p.row_title())
                            .color(c.text_muted)
                            .truncate()
                            .a11y_hidden(),
                    )
                }
            };
            group = group.child(
                row.key(row_key(at))
                    .on_press(move |ui: &mut Ui, tx: &mut Tx| activate(ui, tx, at)),
            );
            index += 1;
        }
        list = list.child(group);
    }
    crate::rune_ui::faded_body(
        p.k,
        "sidebar-results-scroll",
        list,
        (RESULTS_GAP, crate::rune_ui::SCROLL_FADE.1),
    )
}

fn result_row(p: Paint, lit: bool, picked: bool) -> El {
    let c = &p.k.c;
    let row = row()
        .role("option")
        .checked(picked)
        .min_h(METRICS.nav_h)
        .px(SIDEBAR_PAD)
        .py(4.0)
        .center_y()
        .radius(sidebar_v2::RADIUS)
        .hover(c.hover)
        .press(c.pressed);
    if picked {
        row.fill(c.pressed)
    } else if lit {
        row.fill(c.hover)
    } else {
        row
    }
}

fn hit_row(ui: &Ui, p: Paint, entry: &Entry, typed: &str, lit: bool) -> El {
    let picked = ui.find.sidebar.picked == Some((entry.link, entry.title));
    let detail = entry.detail();
    let spans = rank::highlights(entry.title, typed)
        .into_iter()
        .map(|range| rune::Span::new(range.start, range.end).color(p.accent()))
        .collect::<Vec<_>>();
    let label = match detail {
        Some(detail) => format!("{}, {}", entry.title, detail),
        None => entry.title.to_owned(),
    };
    result_row(p, lit, picked).label(label).child(
        col()
            .key("copy")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(1.0)
            .child(
                text(entry.title)
                    .key("label")
                    .font(p.item_title(picked))
                    .color(p.text())
                    .spans(spans)
                    .truncate()
                    .a11y_hidden(),
            )
            .children(detail.map(|detail| {
                text(detail)
                    .key("detail")
                    .font(p.k.ty.small)
                    .color(p.muted())
                    .truncate()
                    .a11y_hidden()
            })),
    )
}
/// How many results the sidebar shows, for tests.
#[cfg(test)]
pub(super) fn tests_count(ui: &Ui) -> usize {
    flat(shown(ui)).len()
}

/// The highlighted result's place, for tests.
#[cfg(test)]
pub(super) fn tests_highlight(ui: &Ui) -> Option<usize> {
    highlighted(ui, tests_count(ui))
}
